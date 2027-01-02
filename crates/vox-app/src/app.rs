//! アプリのルート。 画面の骨組み (メニュー、ツールバー、トラック一覧、タイムライン、ステータス表示) を組み立てる。

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::emath::GuiRounding as _;
use eframe::egui::{self, Color32, NUM_POINTER_BUTTONS, PointerButton, Pos2, Rect};
use vox_core::{
    BeatResolution, Command, Document, JobKind, MergeDecision, MissingKind, Note, NoteId,
    NoteScaleKind, PitchStrength, Seconds, Session, SessionEvent, SourceFrame, TimeMap,
    TimingSettings, Track, TrackId, TrackRole, TrackTimebase, VocalAnalysis,
    pitch_correction_counts, used_reference_vocal,
};

mod availability;
mod dialogs;
mod export_flow;
mod input;
mod key_difference;
mod menu;
mod note_ops;
mod percent_press;
mod project_flow;
mod separation_flow;
mod slider_focus;
mod timing_nudge;

use export_flow::ExportFlow;
#[cfg(test)]
pub(crate) use menu::AnalysisAction;
use menu::EditAction;
use percent_press::PercentPress;
use project_flow::{Env, Flow};
use slider_focus::{KeyedSlider, ShownSlider, SliderFocus};

use crate::audio_settings_window::AudioSettingsWindow;
use crate::auto_correction::{
    self, CorrectionRequest, CorrectionResult, CorrectionStrength, PitchCounts, TimingOffMemo,
    TimingStrength,
};
use crate::auto_correction_section;
use crate::availability::Availability;
use crate::border_press;
use crate::cache_settings_window::CacheSettingsWindow;
use crate::confirm_dialog::ManualOverwriteTarget;
use crate::correction_result::{
    checked_notes, correction_applied, hover_text, reference_hover_text,
};
use crate::drop_hint;
use crate::drop_queue::DropQueue;
use crate::edit_tool::{self, CancelKind, ToolMachine};
use crate::error_window::ErrorWindow;
use crate::file_dialog::{FileDialog, RfdFileDialog};
use crate::grid_lines::{GridLine, visible_bar_numbers, visible_grid_lines};
use crate::guide::{self, GuideStage};
use crate::inspector::{self, InspectorState, SliderPlace};
use crate::interaction::{DEFAULT_PANEL_WIDTH, MAX_PANEL_WIDTH, MIN_PANEL_WIDTH};
use crate::layout_memory::{self, PaneSizes, WindowMemory};
use crate::license_window::LicenseWindow;
use crate::local_offset::{LocalOffset, SystemLocalOffset};
use crate::lower_pane::{self, LowerBorderTool, LowerRects, LowerTab, UpperPaneHeight};
use crate::menu_style;
use crate::messages::{
    load_error_message, missing_lane_text, no_output_device_message, onset_stop_message,
    output_unusable_message,
};
use crate::named_button;
use crate::note_menu::{self, NoteMenuAction, NoteMenuState};
use crate::note_section::{self, NOTE_SECTION_HEIGHT, ScaleView};
use crate::note_select_tool::{NoteSelectTool, reference_note, selected_notes};
use crate::os_features::{OsFeatures, SystemOsFeatures};
use crate::panels::{self, Edge, PanelBorderTool, PanelToggle, ResizableWidth};
use crate::playback_paging::PagingInput;
use crate::reference_overlay::{ReferenceOverlay, reference_overlay};
use crate::return_button_guard::ReturnButtonGuard;
use crate::scale_slider::{NoteScaleTool, percent_of_scale};
use crate::selection::SelectionState;
use crate::separation_models_window::SeparationModelsWindow;
use crate::separation_support::supports_separation;
use crate::shortcut_window::ShortcutWindow;
use crate::side_pane::{self, SidePaneMode, SidePaneRects};
use crate::slider::SliderLayout;
use crate::status;
use crate::tempo_window::TempoWindow;
use crate::theme;
use crate::time_axis::ZOOM_BUTTONS_WIDTH;
use crate::timeline::{self, LaneSource, TimelineRects, TimelineState, TimelineTools, ZoomAction};
use crate::timing_drag::drag_text;
use crate::toolbar::{self, ToolbarCommand, ToolbarState};
use crate::track_list::{self, TrackListAction, TrackListView, TrackVolumeSlider};
use crate::track_time::TrackTime;
use crate::usage_window::UsageWindow;
use crate::version_window::VersionWindow;
use crate::vocal_editor::{NotesToFit, VocalEditorState, vocal_editor_target};
use crate::vocal_editor_view::{
    self, AnalysisView, LOUDNESS_GRAPH_HEIGHT, NoteGeometry, OverlayTrack, VocalEditorView,
};
use crate::volume_text;

/// 停止中 (再生もジョブもない間) に、次の描画を要求する間隔。 入力がなくても、オーディオ出力のワーカーの結果
/// (開き直しの成否、デバイスのエラー、設定の保存の失敗、デバイスの一覧の取り直し) が画面に出るようにする。
/// オーディオコールバックからは描画を要求しない。 100 ms より長い (f003 の U14)。
const IDLE_REPAINT_INTERVAL: Duration = Duration::from_millis(250);

/// 右ペインの幅 (px)。 既定、下限、上限 (Phase 1 のインスペクターの幅と同じ)。
const SIDE_PANE_DEFAULT_WIDTH: f32 = 280.0;
const SIDE_PANE_MIN_WIDTH: f32 = 200.0;
const SIDE_PANE_MAX_WIDTH: f32 = 480.0;

/// 拡大・縮小のボタン 1 つの幅 (px)。 3 つで `time_axis::ZOOM_BUTTONS_WIDTH` (96 px) になる (1 か所で定義した値から導く)。
const ZOOM_BUTTON_WIDTH: f32 = ZOOM_BUTTONS_WIDTH as f32 / 3.0;
/// 拡大・縮小のボタンの記号の文字の大きさ。
const ZOOM_BUTTON_FONT_SIZE: f32 = 12.0;

/// 「テンポと拍子」の画面を最初に開く位置の、時間ルーラーの下の間 (px)。
const TEMPO_WINDOW_GAP: f32 = 8.0;

/// ジョブの実行中に画面を更新する間隔の上限。
const JOB_REPAINT_INTERVAL: Duration = Duration::from_millis(100);

/// 直近の描画で置いた画面の部品の位置。 入力の当たり判定と、テストが読む値に使う。
#[derive(Debug, Default, Clone)]
pub struct Layout {
    pub toolbar: Option<Rect>,
    pub status: Option<Rect>,
    /// 左の列の上段 (トラック一覧とタイムライン)。
    pub upper: Option<Rect>,
    /// 左の列の下段 (タブの見出しの行と中身)。
    pub lower: Option<Rect>,
    /// 上段との境界をつかむ場所 (下段の上端の内側)。
    pub lower_handle: Option<Rect>,
    /// 下段のタブの見出しの行。
    pub lower_tabs: Option<Rect>,
    /// 「ボーカル編集」の中身の右の領域のうち、音符の領域 (声の大きさのグラフの欄を除く。 x の範囲はタイムラインと同じ)。
    /// 「ミキサー」のときは `None`。
    pub vocal_editor_area: Option<Rect>,
    /// 「ボーカル編集」の中身の左の列 (音高の目盛り。 トラック一覧と同じ幅) のうち、音符の領域の分 (高さは
    /// `vocal_editor_area` と同じ)。 「ミキサー」のときと、トラック一覧を隠していて幅が 0 のときは `None`。
    pub vocal_editor_keys: Option<Rect>,
    /// 声の大きさのグラフの欄 (右の領域の下端。 x の範囲は `vocal_editor_area` と同じ)。 隠しているとき、
    /// 「ミキサー」のとき、中身の高さが 0 のときは `None`。
    pub loudness_graph: Option<Rect>,
    /// 声の大きさのグラフの欄の左の列の部分。 欄がないときと、左の列の幅が 0 のときは `None`
    /// (中身の高さが 0 のときも、欄がないので `None`)。
    pub loudness_graph_keys: Option<Rect>,
    /// 右ペイン全体。 隠したら `None`。
    pub side_pane: Option<Rect>,
    pub track_list: Option<Rect>,
    pub resize_handle: Option<Rect>,
    pub timeline: Option<Rect>,
    pub ruler: Option<Rect>,
    pub lanes: Option<Rect>,
    pub scrollbar: Option<Rect>,
    /// スクロールバーの行の右端の、拡大・縮小のボタンの領域。
    pub zoom_buttons: Option<Rect>,
    /// 「詳細」のときの、切り替えの行より下の領域 (インスペクターと「音符」の欄を合わせた全体)。 「ガイド」のときは `None`。
    pub inspector: Option<Rect>,
    /// 「詳細」のときの、下端の「自動補正」の欄。 「ガイド」のときと、右ペインを隠しているときは `None`。
    pub auto_correction_section: Option<Rect>,
    /// 右ペインの切り替えの行。
    pub side_pane_tabs: Option<Rect>,
    /// 右ペインの境界をつかむ場所。
    pub side_pane_handle: Option<Rect>,
    /// 「ガイド」のときの、切り替えの行より下の領域。
    pub guide: Option<Rect>,
    pub volume_slider: Option<SliderLayout>,
    pub pan_slider: Option<SliderLayout>,
    /// トラック一覧の音量スライダー。 一覧を隠しているときは空。
    pub track_volume_sliders: Vec<TrackVolumeSlider>,
    /// 「音符」の欄の揺れのスライダー (欄の見えている部分に切った当たり判定。 見えなければ `None`)。
    pub modulation_slider: Option<SliderLayout>,
    /// 「音符」の欄のふらつきのスライダー (揺れのスライダーと同じ)。
    pub drift_slider: Option<SliderLayout>,
    /// 直近の描画で置いたすべてのスライダー (全部が隠れているものと無効のものも含む)。 枠と ← / → の対象。
    pub(crate) sliders: Vec<ShownSlider>,
    /// トラック一覧の各行 (トラックの識別子と、背景を強調表示したか)。
    pub track_rows: Vec<(TrackId, bool)>,
    pub track_list_row_tops: Vec<f32>,
    /// トラック一覧の各行の左端の役割の色の帯 (表示の順。 表示の外の行も含む)。
    pub track_strips: Vec<(TrackId, Color32)>,
    pub lane_tops: Vec<f32>,
    /// 描いたレーンのトラック (表示の順。 表示の外のレーンも含む)。
    pub lane_tracks: Vec<TrackId>,
    /// レーンに重ねた `再生位置へ戻る` のボタン。 描いていなければ `None`。
    pub return_button: Option<Rect>,
}

impl Layout {
    /// `pos` が、音符の領域の上か (欄の上を含めない)。 `Rect::contains` は下端を含むので、欄があるときは、
    /// 欄の上端ちょうど (音符の領域の下端) を除く。
    pub fn over_note_area(&self, pos: Pos2) -> bool {
        self.vocal_editor_area.is_some_and(|area| {
            area.contains(pos) && (self.loudness_graph.is_none() || pos.y < area.bottom())
        })
    }
}

/// 「ボーカル編集」の中身の矩形 (`show_vocal_editor` に渡す)。
struct VocalEditorRects {
    /// 左の列 (音符の領域の高さの部分)。
    keys: Option<Rect>,
    /// 右の領域のうち、音符の領域 (欄を除く)。
    area: Rect,
    /// 声の大きさのグラフの欄 (右の領域の部分)。
    graph: Option<Rect>,
    /// 声の大きさのグラフの欄の左の列の部分。
    graph_keys: Option<Rect>,
}

/// 開いている音符のメニュー。
#[derive(Debug, Clone, Copy)]
struct NoteMenuOpen {
    /// 開いた位置 (右クリックした位置)。
    pos: Pos2,
    /// 開いた (開き直した) フレームか。 `show_note_menu` が egui に「開き直す」を渡したら下ろす (開いたまま別の音符を
    /// 右クリックしたとき、離したときに閉じないよう、egui の規則で開き直す)。
    reopened: bool,
    /// 開いた位置で分割する (トラック、音符、元音源時刻)。 開く (開き直す) ときに 1 回だけ決める。 開いたあとに表示が
    /// スクロール・ズームされても、「ここで分割」が別の時刻・別の音符を分割しないようにするため。 分割できない位置は `None`。
    split: Option<(TrackId, NoteId, SourceFrame)>,
}

/// 音符のメニューのポップアップの識別子 (固定。 egui は識別子ごとの状態を捨てないため、開くたびに変えない)。
fn note_menu_id() -> egui::Id {
    egui::Id::unique("note_menu")
}

/// レーンの波形を写す時間マップ。 時間の編集がある歌ってみたボーカルだけが持つ。
pub(crate) fn lane_time_map(session: &Session, track: &Track) -> Option<Arc<TimeMap>> {
    if track.role != TrackRole::CoverVocal {
        return None;
    }
    session.time_map(track.id).filter(|map| map.has_time_edit())
}

pub struct VoxApp {
    session: Session,
    dialog: Box<dyn FileDialog>,
    timeline: TimelineState,
    track_list_width: ResizableWidth,
    /// トラック一覧の境界を押して幅を変える操作。
    track_list_border: ToolMachine<PanelBorderTool>,
    track_list_toggle: PanelToggle,
    side_pane_width: ResizableWidth,
    /// 右ペインの境界を押して幅を変える操作。
    side_pane_border: ToolMachine<PanelBorderTool>,
    side_pane_toggle: PanelToggle,
    /// 右ペインの表示 (「ガイド」か「詳細」)。 UI 状態で、保存しない。
    side_pane_mode: SidePaneMode,
    /// ガイドで開いている段階。 UI 状態で、保存しない。
    guide_stage: GuideStage,
    /// ガイドの手順 1 の `読み込む…` (役割はカラオケ音源) か、手順 2 の `読み込む…`・`＋ 追加` (役割は歌ってみたボーカル) が
    /// 押されたときの役割。 そのフレームの最後に、メニューの項目と同じ経路 (`show_dialogs`) で読み込みを始め、`None` に戻す。
    /// UI 状態で、保存しない。
    guide_load_requested: Option<TrackRole>,
    /// ウィンドウにドロップした音声ファイルの待ち行列。 並びの順に、1 つずつ歌ってみたボーカルとして読み込む。
    /// UI 状態で、保存しない。
    drop_queue: DropQueue,
    /// ガイドの ① の手順 3 で選んでいる補正の強さ。 UI 状態で、プロジェクトにもアプリの設定にも保存しない。
    /// ドキュメントの差し替えでは変えない。 「詳細」の補正率 (`correction_percent`) とは別の値。
    correction_strength: CorrectionStrength,
    /// ① の手順 3 で選んでいるタイミングの強さ。 `correction_strength` とは別の設定で、UI 状態。 保存せず、
    /// ドキュメントの差し替えでは変えない。
    timing_strength: TimingStrength,
    /// 自動補正がタイミングを合わせる拍の細かさ。 吸い付きの `合わせる単位` とは別の設定で、UI 状態。 保存せず、
    /// ドキュメントの差し替えでは変えない。
    correction_resolution: BeatResolution,
    /// 「詳細」の補正率のスライダーの値 (0〜100 の整数。 %)。 UI 状態で、保存しない。 ドキュメントの差し替えでは変えない。
    correction_percent: u8,
    /// 「詳細」のタイミングの強さのスライダーの値 (0〜100 の整数。 %)。 ①-3 の `timing_strength` とは別の値。 UI 状態で、
    /// 保存しない。 ドキュメントの差し替えでは変えない。
    timing_percent: u8,
    /// ① の手順 3 のボタンか「補正」メニューの全体の補正・取り消し・全体の上書きを押した後に出す結果の文。 UI 状態で、保存しない。
    /// Undo・Redo (履歴が動いたとき) とドキュメントの差し替えで消す。 もう一度押したら新しい結果に替える。
    correction_result: Option<CorrectionResult>,
    /// 補正したタイミングが線とずれたかの判定の結果。 最後に commit した版が替わったときだけ判定し直す。
    timing_off_memo: TimingOffMemo,
    /// 小節と拍の線と小節番号を出すか。 UI 状態で、プロジェクトにもアプリの設定にも保存しない。 ドキュメントの差し替えでは変えない。
    show_grid_lines: bool,
    /// 下段で選んでいるタブ。 UI 状態で、保存しない。
    lower_tab: LowerTab,
    /// 上段の元の高さ。 下段の高さは、左の列の高さから画面の上段を引いた残り。 UI 状態で、履歴にもプロジェクトにも入れない。
    upper_height: UpperPaneHeight,
    /// ボーカル編集の縦軸とピッチカーブの表示。 UI 状態で、保存しない。
    vocal_editor: VocalEditorState,
    /// 上段と下段の境界を押して上段と下段の高さを変える操作。
    lower_border: ToolMachine<LowerBorderTool>,
    /// ボーカル編集の右の領域で音符を選ぶ操作 (クリック、範囲のドラッグ)。
    note_select: ToolMachine<NoteSelectTool>,
    /// 開いている音符の右クリックのメニュー。 UI 状態で、保存しない。 閉じていれば `None`。
    note_menu: Option<NoteMenuOpen>,
    /// 最後に作った分割の計画と結合の計画。 メニューを開いている間、毎フレーム作り直さないために覚える。
    split_plan: note_ops::PlanMemo<(NoteId, SourceFrame), Option<Command>>,
    merge_plan: note_ops::PlanMemo<BTreeSet<NoteId>, Option<MergeDecision>>,
    /// 最後に作った「音符を解析値に戻す」のコマンド。 分割と結合の計画と同じく、毎フレーム作り直さないために覚える。
    reset_plan: note_ops::PlanMemo<BTreeSet<NoteId>, Option<Command>>,
    /// ステータス表示に出す、直前の操作の理由か結果の文。 UI 状態で、保存しない。 出していなければ `None`。
    operation_notice: Option<timing_nudge::OperationNotice>,
    /// 選んでいるトラック、時間の範囲、選んでいる音符。 UI 状態で、ドキュメントにも履歴にも入れず、保存しない。
    selection: SelectionState,
    /// 選んでいる音符を最後に改めたときの版 (トランザクションの仮の版を含む)。 版が変わったかを `Arc::ptr_eq` で比べる。
    note_selection_document: Option<Arc<Document>>,
    /// 前のフレームの終わりに、文字の入力欄にフォーカスがあったか。 Esc は、フォーカスのある入力欄の入力を終えるキーで、
    /// egui がフレームの先頭 (ショートカットの処理の前) に入力欄のフォーカスを外す。 そのため、ボーカル編集の
    /// Esc は、前のフレームの終わりの状態も見る (入力欄の Esc で、音符の選択を解除しない)。
    text_edit_was_focused: bool,
    inspector: InspectorState,
    /// 枠 (キーボードのフォーカス) のあるスライダー。 なければ `None`。
    slider_focus: Option<SliderFocus>,
    /// 補正率かタイミングの強さを、左のボタンで押している間の状態。 押していなければ `None`。
    percent_press: Option<PercentPress>,
    /// ← / → で出したトラック一覧の音量の吹き出し (トラックと、消す時刻。 `InputState::time` の秒)。 出していなければ
    /// `None`。
    track_volume_key: Option<(TrackId, f64)>,
    /// 「音符」の欄の揺れ・ふらつきのスライダーを押す操作 (f054)。
    scale_slider: ToolMachine<NoteScaleTool>,
    errors: ErrorWindow,
    audio_settings: AudioSettingsWindow,
    cache_settings: CacheSettingsWindow,
    separation_models: SeparationModelsWindow,
    /// モデルか GPU の調べを待っている分離。
    separation_wait: Option<separation_flow::SeparationWait>,
    tempo_window: TempoWindow,
    license_window: LicenseWindow,
    usage_window: UsageWindow,
    shortcut_window: ShortcutWindow,
    version_window: VersionWindow,
    /// 書き出しの設定画面と、書き出しの流れの UI 状態。 ドキュメントの差し替えでは、結果だけを消す。 保存しない。
    export: ExportFlow,
    layout: Layout,
    repaint_after: Option<Duration>,
    /// 時間ルーラー・レーン・スクロールバーを押す操作。
    timeline_tools: TimelineTools,
    /// 中ボタンを押した位置 (中クリックが効く場所で押したときだけ)。 離したときの位置との距離が 4 px 未満なら、
    /// 押した位置の時刻へ再生位置を移す。 左ボタンの押下とフォーカスの喪失で忘れる。 `ReturnButtonGuard` が受け止めた
    /// 押しは覚えない。
    middle_press: Option<Pos2>,
    /// `再生位置へ戻る` を押して離した直後の、ボタンがあった所の押しを受け止める状態。
    return_button_guard: ReturnButtonGuard,
    /// 左ボタンを押しているか (`Press` で真、`Release` と `FocusLost` で偽)。 押している間の中ボタンは無視する。
    primary_held: bool,
    /// ウィンドウがフォーカスを失い、その後押し直していないボタン (添字は `PointerButton as usize`)。 egui はボタンごとの
    /// 押した印をフォーカスを失っても消さないので、ページ送りとスライダーの ← / → は、これらのボタンを離したとみなす。
    abandoned_buttons: [bool; NUM_POINTER_BUTTONS],
    /// プロジェクトの保存・開く・新規・閉じるの流れ (確認のダイアログを含む)。
    flow: Flow,
    /// 復旧の提案の日時を書式にする、ローカル時刻の時差の取得元 (提案を出す時点の時差を得る)。
    local_offset: Arc<dyn LocalOffset>,
    /// フォルダとリンクを開くなどの OS の機能。
    os_features: Box<dyn OsFeatures>,
    /// ダーク基調の配色を egui に設定したか。 最初の `logic_pass` で 1 回だけ設定する。
    theme_applied: bool,
    /// ウィンドウの位置・大きさ・最大化の写し。 保存のときに、eframe が書いた値をこれで置き換える。
    window_memory: WindowMemory,
}

/// 解析結果が音符を 1 つ以上持つか。 解析結果がなければ偽。
fn has_notes(analysis: Option<&VocalAnalysis>) -> bool {
    analysis.is_some_and(|analysis| {
        analysis
            .phrases
            .iter()
            .any(|phrase| !phrase.notes().is_empty())
    })
}

impl VoxApp {
    /// `session` は、ウィンドウを出す前の起動処理 (設定の読み込みと出力のストリームを開く) を済ませたもの。
    /// `panes` は読んだペインの大きさ、`window_memory` はウィンドウの最初の写しを取ったもの (`layout_memory`)。
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        session: Session,
        panes: PaneSizes,
        window_memory: WindowMemory,
    ) -> Self {
        // 起動直後の最初のフレームから、ダーク基調にする (`logic_pass` でも 1 回適用する)
        theme::apply(&cc.egui_ctx);
        let mut app = Self::with_parts(session, Box::new(RfdFileDialog));
        app.restore_panes(panes);
        app.window_memory = window_memory;
        app
    }

    /// 覚えた値をペインに当てる。 ない値は、今のままにする。 範囲の外の値は、範囲の端に丸める
    /// (上段の高さは、下限だけを丸め、大きすぎる値は表示のときに縮める)。 最初の描画の前に呼ぶ。
    pub fn restore_panes(&mut self, panes: PaneSizes) {
        if let Some(height) = panes.upper_height {
            self.upper_height.set_preferred(height);
        }
        if let Some(width) = panes.track_list_width {
            self.track_list_width.set_width(width);
        }
        if let Some(width) = panes.side_pane_width {
            self.side_pane_width.set_width(width);
        }
    }

    /// 今のペインの大きさ。 隠しているペインの幅も含む。 上段の高さは、画面で縮んでいるときも元の高さ。
    fn pane_sizes(&self) -> PaneSizes {
        PaneSizes {
            upper_height: self.upper_height.preferred(),
            track_list_width: Some(self.track_list_width.width()),
            side_pane_width: Some(self.side_pane_width.width()),
        }
    }

    pub fn with_parts(mut session: Session, dialog: Box<dyn FileDialog>) -> Self {
        // 開き終えても `poll` には差し替えさせない。 残った変更を確かめてから切り替える (`advance_switch`)
        session.hold_replacement(true);
        Self {
            session,
            dialog,
            timeline: TimelineState::new(),
            track_list_width: ResizableWidth::new(
                Edge::Right,
                DEFAULT_PANEL_WIDTH,
                MIN_PANEL_WIDTH,
                MAX_PANEL_WIDTH,
            ),
            track_list_border: ToolMachine::new(PanelBorderTool),
            track_list_toggle: PanelToggle::shown("トラック一覧"),
            side_pane_width: ResizableWidth::new(
                Edge::Left,
                SIDE_PANE_DEFAULT_WIDTH,
                SIDE_PANE_MIN_WIDTH,
                SIDE_PANE_MAX_WIDTH,
            ),
            side_pane_border: ToolMachine::new(PanelBorderTool),
            side_pane_toggle: PanelToggle::shown("右ペイン"),
            side_pane_mode: SidePaneMode::default(),
            guide_stage: GuideStage::default(),
            guide_load_requested: None,
            drop_queue: DropQueue::default(),
            correction_strength: CorrectionStrength::default(),
            timing_strength: TimingStrength::default(),
            correction_resolution: BeatResolution::Auto,
            correction_percent: auto_correction::default_percent(),
            timing_percent: 50,
            correction_result: None,
            timing_off_memo: TimingOffMemo::default(),
            show_grid_lines: true,
            lower_tab: LowerTab::default(),
            upper_height: UpperPaneHeight::new(),
            vocal_editor: VocalEditorState::new(),
            lower_border: ToolMachine::new(LowerBorderTool::default()),
            note_select: ToolMachine::new(NoteSelectTool::default()),
            note_menu: None,
            split_plan: Default::default(),
            merge_plan: Default::default(),
            reset_plan: Default::default(),
            operation_notice: None,
            selection: SelectionState::default(),
            note_selection_document: None,
            text_edit_was_focused: false,
            inspector: InspectorState::default(),
            slider_focus: None,
            percent_press: None,
            track_volume_key: None,
            scale_slider: ToolMachine::new(NoteScaleTool::new()),
            errors: ErrorWindow::default(),
            audio_settings: AudioSettingsWindow::default(),
            cache_settings: CacheSettingsWindow::default(),
            separation_models: SeparationModelsWindow::default(),
            separation_wait: None,
            tempo_window: TempoWindow::default(),
            license_window: LicenseWindow::default(),
            usage_window: UsageWindow::default(),
            shortcut_window: ShortcutWindow::default(),
            version_window: VersionWindow::default(),
            export: ExportFlow::default(),
            layout: Layout::default(),
            repaint_after: None,
            timeline_tools: TimelineTools::new(),
            middle_press: None,
            return_button_guard: ReturnButtonGuard::default(),
            primary_held: false,
            abandoned_buttons: [false; NUM_POINTER_BUTTONS],
            flow: Flow::default(),
            local_offset: Arc::new(SystemLocalOffset),
            os_features: Box::new(SystemOsFeatures),
            theme_applied: false,
            window_memory: WindowMemory::new(None),
        }
    }

    /// 時差の取得元を差し替える (テストが時差を与える)。
    #[cfg(test)]
    pub fn with_local_offset(mut self, local_offset: Arc<dyn LocalOffset>) -> Self {
        self.local_offset = local_offset;
        self
    }

    /// OS の機能を差し替える (テストが OS の呼び出しを偽の実装で受ける)。
    #[cfg(test)]
    pub fn with_os_features(mut self, os_features: Box<dyn OsFeatures>) -> Self {
        self.os_features = os_features;
        self
    }

    /// 動いている Windows が分離に対応するか。 覚えずに、呼ぶたびに版を読む。
    pub(super) fn separation_supported(&self) -> bool {
        supports_separation(self.os_features.windows_version())
    }

    /// 描画の前に毎回行う処理 (出来事の処理、自動保存の判定、描画の要求)。 `eframe::App::logic` と `show` が呼ぶ。
    /// ウィンドウが最小化・非表示のときは `App::ui` が呼ばれず、これだけが呼ばれる。 自動保存の判定と終了の処理は
    /// ここで行い、描画に頼らない。
    pub fn logic_pass(&mut self, ctx: &egui::Context, frame: Option<&eframe::Frame>) {
        if !self.theme_applied {
            theme::apply(ctx);
            self.theme_applied = true;
        }
        // ウィンドウを閉じる要求: 未保存の変更があれば確認し、保存の最中なら終わるのを待つ。 そのまま閉じてよいときは、
        // 実行中のジョブをキャンセルして終わるのを待ち、自動保存の書き込みが終わるまで待ってから閉じる操作を通す
        let passing = self.handle_close_request(ctx);

        // 描画のたびに呼ぶ。 読み込みの完了、出力のワーカーの結果、デバイスのエラーを受け取り、
        // UI からエンジンへのキューが満杯で送れなかった操作を送り直す (vox-core の `poll` の中で行う)。
        // 出来事は届いた順に処理する (ドキュメントの差し替えより前に、差し替える前のドキュメントのトラックの
        // 追加が届くことがあるが、差し替えで選択を外すため、選択は残らない)
        let env = Env { ctx, frame };
        for event in self.session.poll() {
            match event {
                SessionEvent::LoadFailed(error) => self.errors.push(load_error_message(&error)),
                SessionEvent::NoOutputDevice => self.errors.push(no_output_device_message()),
                SessionEvent::OutputUnusable { name } => {
                    self.errors.push(output_unusable_message(&name));
                }
                SessionEvent::TrackAdded(track) => self.separate_loaded_track(track),
                other => self.on_project_event(other, env),
            }
        }
        self.after_poll(env);
        self.advance_shutdown(ctx);

        // 自動保存の判定。 表示設定を知らせてから判定する。 閉じる途中は新しく始めない
        if !self.shutting_down() {
            self.session.set_autosave_view(self.view_settings());
            self.session.autosave_tick();
        }
        self.flow.closing = passing || self.shutting_down();
        self.advance_separation_wait();
        self.run_drop_queue(ctx);
        // ← / → で出した吹き出しの残り時間は使わない。 描画しない間は egui の時刻が進まず、吹き出しを消す処理も
        // 動かないので、残り時間で縮めると短い間隔が続く
        self.schedule_repaint(ctx, self.repaint_interval());
    }

    /// ドロップしたファイルを待ち行列に積み、待ち行列を 1 つ進める。 ドロップは、ウィンドウのどこでも、歌ってみたボーカルの
    /// 読み込みになる (メニューの「歌ってみたボーカルを読み込む…」と同じ `Session::start_load`。 ファイルの選択は開かない)。
    /// `Session::poll` は終わったジョブを終わった順に反映するため、前のファイルのジョブが終わってから次を始め、並びの順を保つ。
    /// ドロップは読むと同時に取り出す。 描画なしの処理 (`update_logic_only`、最小化中など) は `InputState::raw` を替えないため、
    /// 取り出さないと、同じドロップを描画のたびに読み直してしまう。
    /// 閉じる処理の最中は、ドロップと待っているファイルを捨てる (エラーも出さない)。 モーダルのダイアログの間は、新しいドロップを
    /// 捨て、待っているファイルは止めて (始めず、捨てず)、ダイアログが閉じたら続ける。 ドキュメントの差し替えでも捨てる
    /// (`reset_for_replacement`)。
    fn run_drop_queue(&mut self, ctx: &egui::Context) {
        let dropped: Vec<_> = ctx
            .input_mut(|input| std::mem::take(&mut input.raw.dropped_files))
            .iter()
            .map(|file| file.path().to_path_buf())
            .collect();
        if self.flow.closing {
            self.drop_queue.clear();
            return;
        }
        if self.modal_open() {
            return;
        }
        // 待っている間に書き出し先に選ばれないように、積むときに使用中の印を付ける
        let session = &self.session;
        self.drop_queue.push(dropped.into_iter().map(|path| {
            let hold = session.hold_source_file(&path);
            (path, hold)
        }));
        let running: Vec<_> = self.session.jobs().iter().map(|job| job.id).collect();
        let session = &mut self.session;
        self.drop_queue.advance(&running, |path| {
            session.start_load(TrackRole::CoverVocal, path)
        });
    }

    /// ドロップしたファイルを読み込むか。 閉じる処理の最中とモーダルのダイアログの間は、`run_drop_queue` が捨てる。
    fn accepts_drops(&self) -> bool {
        !self.flow.closing && !self.modal_open()
    }

    /// 次の描画を要求する間隔。 再生中は入力がなくても、描画のたびに間隔 0 で次の描画を要求し、再生位置の表示を
    /// 更新し続ける。 ジョブ・保存・自動保存の書き込み・復旧・終了の待ちの間は短い間隔、それ以外は長い間隔で要求し、
    /// 入力がなくても自動保存の判定と出来事の処理が進むようにする。
    fn repaint_interval(&self) -> Duration {
        let session = &self.session;
        if session.is_playing() {
            Duration::ZERO
        } else if session.has_running_jobs()
            || session.is_saving()
            || session.autosave_in_flight()
            || session.recovery_in_progress()
            || session.leftover_cleanup_running()
            || self.shutting_down()
        {
            JOB_REPAINT_INTERVAL
        } else {
            IDLE_REPAINT_INTERVAL
        }
    }

    /// `interval` 後の次の描画を要求する。
    fn schedule_repaint(&mut self, ctx: &egui::Context, interval: Duration) {
        ctx.request_repaint_after(interval);
        self.repaint_after = Some(interval);
    }

    /// プロジェクトの長さ (秒)。 各トラックの終端の出力時刻 (フレーム数 + 開始位置補正) ÷ サンプルレートの最大
    /// (0 未満なら 0)。 ドラッグの最中は仮の版で数える。
    fn project_len_sec(&self) -> Seconds {
        self.session.project_seconds()
    }

    /// 1 フレーム分の処理 (`logic_pass` と `draw`)。 テストが使う。 実アプリでは eframe が `App::logic` と `App::ui` を
    /// 順に呼ぶ。 `frame` はファイル選択ダイアログの親ウィンドウ (テストでは `None`)。
    #[cfg(test)]
    pub fn show(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        let ctx = ui.ctx().clone();
        self.logic_pass(&ctx, frame);
        self.draw(ui, frame);
    }

    /// 1 フレーム分の描画。 `eframe::App::ui` が呼ぶ。 出来事の処理と自動保存の判定は `logic_pass` で済んでいる。
    fn draw(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        let ctx = ui.ctx().clone();
        let closing = self.flow.closing;
        let env = Env { ctx: &ctx, frame };

        self.clear_stale_selection();
        if self.shutting_down() {
            // 終了の待ちの間は、確認なしで編集を捨てないよう、入力を受け付けない (メニュー・パネルの部品も操作できない)
            ui.disable();
        } else {
            self.handle_input(&ctx);
        }
        // 入力処理は、この描画の出来事より前の状態を読むので、その後に更新する
        self.update_abandoned_buttons(&ctx);

        let menu = self.menu_bar(ui);
        self.run_menu_outcome(&menu, closing, env);
        self.show_note_menu(ui);

        // ツールバーは常に表示する。 押されたボタンは、パネルを描いた後に実行する
        let toolbar_state = self.toolbar_state();
        let response = egui::Panel::top("toolbar").show(ui, |ui| toolbar::show(ui, &toolbar_state));
        let toolbar_rect = response.response.rect;
        self.layout.toolbar = Some(toolbar_rect);
        let bpm_left = response.inner.bpm_left;
        if let Some(command) = response.inner.command {
            self.run_toolbar_command(command);
        }

        // 元に戻す・やり直すでプロジェクトの長さが変わるため、ツールバーの操作の後に求める
        let project_len = self.project_len_sec();

        // ステータス表示は常に表示する (起動直後・トラックのない状態を含む)
        let jobs = self.session.jobs();
        // ④-1 の進み具合も同じ一覧の値を使う (読み直すと、ステータス表示の行と違う値になることがある)
        let export_percent = jobs
            .iter()
            .find(|job| job.kind == JobKind::Export)
            .map(|job| job.percent);
        let notices = self.session.status_notices();
        let project = self.project_status();
        let column_bottom_without_status = ui.available_rect_before_wrap().bottom();
        // メニューとツールバーの操作の後に比べて、古くなった操作の文は出さずに捨てる
        self.drop_stale_operation_notice();
        let operation_notice = self
            .operation_notice
            .as_ref()
            .map(|notice| notice.text.as_str());
        let reports = self.session.alignment_reports();
        let export_result = self.export_result_text();
        // egui は、前のフレームの記録がないパネルの高さを、部品の最小の高さと枠の余白にする。 上段の元の高さは最初の
        // フレームの列の高さで決まるので、文字だけの行の高さにして、部品の高さの分だけ列を低くしない
        let response = theme::with_style(
            ui,
            |style| style.spacing.interact_size.y = theme::TEXT_ROW_HEIGHT,
            |ui| {
                egui::Panel::bottom("status").show(ui, |ui| {
                    status::show(
                        ui,
                        &notices,
                        &jobs,
                        &project,
                        operation_notice,
                        reports,
                        export_result.as_deref(),
                    )
                })
            },
        );
        self.layout.status = Some(response.response.rect);
        // ステータス表示がプロジェクトの名前の行だけのときの、中央の下端。 ボーカル編集の縦位置はこの高さで合わせる。
        // このフレームのパネルは前のフレームの高さで置かれるため、今の中央の高さからは求めない。 丸めはパネルの矩形と同じ
        let status_height_name_only =
            response.response.rect.height() - response.inner.extra_rows_height;
        let column_bottom_name_only =
            (column_bottom_without_status - status_height_name_only).round_ui();
        for id in response.inner.cancelled {
            self.session.cancel_job(id);
        }

        // タイムラインの再生位置の縦線は、セッションの再生位置 (出力のフレーム番号 ÷ 出力のサンプルレート) に従う
        self.timeline.playhead = self.session.playhead_seconds();
        self.show_central(ui, project_len, column_bottom_name_only, export_percent);

        // ガイドの読み込みのボタンが押されていれば、メニューで選んだ読み込みがないときに、その役割の読み込みをする
        let guide_role = self.guide_load_requested.take();
        // 「テンポと拍子」の画面は、BPM のボタンの下で、開いたまま線を見られるように時間ルーラーの下に開く
        let above = self.layout.ruler.unwrap_or(toolbar_rect);
        let tempo_window_pos = Pos2::new(bpm_left, above.bottom() + TEMPO_WINDOW_GAP);
        self.show_dialogs(
            env,
            menu.pending_role().or(guide_role),
            closing,
            tempo_window_pos,
        );

        // 確認の画面などを開いた後の状態で決めるので、ダイアログの後に描く
        if self.accepts_drops() {
            drop_hint::show(&ctx);
        }

        // 下段のタブと表示対象に依らず出すので、下段の描画とは別に呼ぶ
        self.show_lane_drag_text(&ctx);
        // パネルをすべて描いた後に、最前面に描く
        self.show_track_volume_text(&ctx);

        // この描画で置いたスライダーを見て、枠を残すかと、押している操作を続けるかを決める
        self.review_slider_focus(&ctx);
        self.review_percent_press();
        // 描画の中で始めたジョブ (読み込みなど) も数えて、次の描画の間隔を決め直す。 ← / → で出した吹き出しがあれば、
        // 消す時刻までに描くように、間隔を残りの時間以下にする (同じ回の要求は短い方が残るので、`logic_pass` の要求が
        // 長くても効く)
        let mut interval = self.repaint_interval();
        if let Some((_, until)) = self.track_volume_key {
            let left = (until - ctx.input(|input| input.time)).max(0.0);
            interval = interval.min(Duration::from_secs_f64(left));
        }
        self.schedule_repaint(&ctx, interval);
        self.text_edit_was_focused = ctx.text_edit_focused();
    }

    /// このフレームの出来事を届いた順に見て、`abandoned_buttons` を更新する。
    fn update_abandoned_buttons(&mut self, ctx: &egui::Context) {
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    egui::Event::WindowFocused(false) => {
                        self.abandoned_buttons = [true; NUM_POINTER_BUTTONS];
                    }
                    egui::Event::PointerButton {
                        button,
                        pressed: true,
                        ..
                    } => self.abandoned_buttons[*button as usize] = false,
                    _ => {}
                }
            }
        });
    }

    /// どれかのマウスのボタンを押しているか。 egui の印が真で、離したとみなしていないボタンがあるかで決める
    /// (egui の印と合わせるので、描画しない間に離して出来事がなくても直る)。
    fn any_button_held(&self, ctx: &egui::Context) -> bool {
        ctx.input(|input| {
            [
                PointerButton::Primary,
                PointerButton::Secondary,
                PointerButton::Middle,
                PointerButton::Extra1,
                PointerButton::Extra2,
            ]
            .into_iter()
            .any(|button| {
                !self.abandoned_buttons[button as usize] && input.pointer.button_down(button)
            })
        })
    }

    /// ツールバーが描くために読む、再生と履歴の状態。 再生位置は、描画のたびに読み直す。
    fn toolbar_state(&self) -> ToolbarState {
        // 格子は 1 回の描画で 1 回だけ作り、小節と拍と BPM を同じ版の同じ再生位置から読む。 線を消していても出す
        let grid = self.session.grid();
        let playhead = self.session.playhead_seconds();
        let tempo = self.session.document().tempo();
        ToolbarState {
            undo: self.undo_availability(),
            redo: self.redo_availability(),
            playing: self.session.is_playing(),
            looping: self.session.is_looping(),
            position: toolbar::format_position(
                self.session.playhead_frames(),
                self.session.output_rate(),
            ),
            bar_beat: toolbar::format_bar_beat(
                grid.as_ref().map(|grid| grid.position_at(playhead)),
            ),
            bpm: toolbar::format_bpm(
                grid.as_ref().map(|grid| grid.bpm_at(playhead)),
                tempo.layers.is_estimated(),
            ),
            time_signature: tempo.time_signature.name(),
            tempo_window_open: self.tempo_window.is_open(),
            key: *self.session.document().song_key(),
            compare_target: self.session.compare_target(),
            split_compare: self.session.split_compare(),
        }
    }

    /// ツールバーで押されたボタンを実行する。 元に戻す・やり直すは「編集」メニューと同じ操作 (入力中の欄の確定を含む)、
    /// 先頭へは時間ルーラーの時刻 0 のクリックと同じ操作、再生・一時停止は Space と同じ操作である。
    /// キーの選択は、入力中の欄を確定してからキーを変える。
    pub(crate) fn run_toolbar_command(&mut self, command: ToolbarCommand) {
        match command {
            ToolbarCommand::Undo => self.run_edit_action(EditAction::Undo),
            ToolbarCommand::Redo => self.run_edit_action(EditAction::Redo),
            ToolbarCommand::ToStart => {
                timeline::seek(
                    &mut self.session,
                    &mut self.timeline,
                    &mut self.selection.time,
                    Seconds(0.0),
                );
            }
            ToolbarCommand::Stop => self.session.stop(),
            ToolbarCommand::PlayPause => self.toggle_play_pause(),
            // オンにするときは、範囲選択をループ範囲にする (できればオンにもなる)
            ToolbarCommand::SetLoop(true) => {
                if !timeline::loop_time_selection(&mut self.session, &mut self.selection.time) {
                    self.session.set_loop(true);
                }
            }
            ToolbarCommand::SetLoop(false) => self.session.set_loop(false),
            // 範囲選択は画面が持つので、ループ範囲にできたときだけここで外す
            ToolbarCommand::LoopSelection => {
                if self.session.loop_selection() {
                    self.selection.time = None;
                    self.session.set_selection(None);
                }
            }
            // ループ再生のオン・オフは変えない
            ToolbarCommand::ClearLoopRange => {
                self.session.set_loop_range(None);
            }
            // 比較の設定は UI の状態で、ドキュメントにも履歴にも入れない
            ToolbarCommand::SetCompareTarget(target) => self.session.set_compare_target(target),
            ToolbarCommand::SetSplitCompare(split) => self.session.set_split_compare(split),
            // 閉じるときは、画面の入力中の欄を確定する
            ToolbarCommand::ToggleTempoWindow => self.tempo_window.toggle(&mut self.session),
            // 入力中の欄があれば先に確定して、欄の値とキーの変更を別々の履歴にする
            ToolbarCommand::SetKey(key) => {
                self.commit_pending_input();
                self.session.apply(Command::SetKey { key });
            }
            ToolbarCommand::ResetKey => {
                self.commit_pending_input();
                self.session.apply(Command::ResetKey);
            }
        }
    }

    /// 全体の補正か取り消しを実行し、結果の文を置く。 ①-3 のボタンと「補正」メニューが同じ操作を通る。
    /// トランザクション (ドラッグ) の最中は何もしない。 最中に押されると、数える版 (最後に commit した版) と適用される版
    /// (ドラッグの仮の版) がずれるため。 `set_selected_notes_muted` などの音符の操作と同じである。 処理の順は次のとおり。
    /// 1. 入力中の欄があれば確定する
    /// 2. 最後に commit した版で、補正の数を数える (有効の条件もこの数と、2 つの強さで決める。 押せない状態なら何もしない)
    /// 3. 全体の補正の計画 (`Session::plan_correction`。 選んでいる `補正の強さ` と、`タイミングの強さ`・細かさ) の
    ///    コマンドか、`ClearPitchCorrection` を適用する。 タイミングの結果の文は、適用する前の版から作る
    /// 4. 結果の文を、新しい結果に替える (ドキュメントが変わらず履歴が増えなくても出す)。 ステータス表示の文は、版が
    ///    変わらないときも残らないように消す
    pub(crate) fn run_correction(&mut self, request: CorrectionRequest) {
        if self.session.in_transaction() {
            return;
        }
        self.commit_pending_input();
        let counts = pitch_correction_counts(self.session.committed_document());
        let (result, command) = match request {
            CorrectionRequest::Apply => {
                if !auto_correction::can_apply(counts) || self.all_strengths_off() {
                    return;
                }
                let (pitch, timing) = self.whole_correction_settings();
                let Some(plan) = self.session.plan_correction(pitch, timing) else {
                    return;
                };
                let document = self.session.committed_document();
                (
                    CorrectionResult::Applied {
                        pitch: PitchCounts::of(pitch, counts),
                        timing: auto_correction::timing_outcome(document, &plan.tracks),
                    },
                    plan.command,
                )
            }
            CorrectionRequest::Clear => {
                if !auto_correction::can_clear(counts, self.session.committed_document()) {
                    return;
                }
                (
                    CorrectionResult::Cleared {
                        cleared: counts.clearable,
                        kept: counts.clearable_kept,
                    },
                    Command::ClearPitchCorrection,
                )
            }
        };
        self.session.apply(command);
        self.correction_result = Some(result);
        self.set_operation_notice(None);
    }

    /// 補正の強さとタイミングの強さが、両方とも `しない` か。 このときは、全体の補正も上書きもしない。
    fn all_strengths_off(&self) -> bool {
        self.correction_strength == CorrectionStrength::Off
            && self.timing_strength == TimingStrength::Off
    }

    /// 全体の補正に使う (音の高さの扱い, タイミングのかけ方)。 ①-3 で選んでいる 2 つの強さと、共通の細かさ。
    fn whole_correction_settings(&self) -> (PitchStrength, TimingSettings) {
        let timing = TimingSettings {
            strength: self.timing_strength.amount(),
            resolution: self.correction_resolution,
        };
        let pitch = self.correction_strength.pitch();
        (pitch, timing)
    }

    /// 手で直した値を消して、`target` の音符を補正し直す。 消すことと補正は 1 つの履歴になる。 結果はふつうの補正と同じ所に
    /// 出し、数と文は手の値を消した後の版 (`OverwritePlan::cleared`) から作る。 `すべての音符` は ①-3 の強さで補正して
    /// 結果の文を置き (ステータス表示の文は消す)、`選んだ音符` は「詳細」の値で補正してステータス表示に出す (結果の文は
    /// 変えない)。 計画を作れないとき (トランザクションの最中、選んだ音符がない) と、`すべての音符` で両方の強さが `しない` の
    /// ときは何もしない。
    fn overwrite_manual_edits(&mut self, target: ManualOverwriteTarget) {
        match target {
            ManualOverwriteTarget::AllNotes => {
                if self.all_strengths_off() {
                    return;
                }
                let (pitch, timing) = self.whole_correction_settings();
                let Some(plan) = self.session.plan_overwrite(pitch, timing) else {
                    return;
                };
                let counts = pitch_correction_counts(&plan.cleared);
                let result = CorrectionResult::Applied {
                    pitch: PitchCounts::of(pitch, counts),
                    timing: auto_correction::timing_outcome(&plan.cleared, &plan.correction.tracks),
                };
                self.session.apply(plan.correction.command);
                self.correction_result = Some(result);
                self.set_operation_notice(None);
            }
            ManualOverwriteTarget::SelectedNotes => {
                let Some((track, notes)) = self.selected_notes_of_target() else {
                    return;
                };
                let (amount, timing) = self.selected_correction_settings();
                let Some(plan) = self
                    .session
                    .plan_overwrite_of_notes(track, &notes, amount, timing)
                else {
                    return;
                };
                let sentences =
                    auto_correction::timing_sentences(&plan.cleared, &plan.correction.tracks);
                self.session.apply(plan.correction.command);
                // 適用した後の版といっしょに持つ (この操作自身の版の変化では消えない)
                self.set_operation_notice((!sentences.is_empty()).then(|| sentences.join("\n")));
            }
        }
    }

    /// (補正するものがあるか、`補正を取り消す` を押せるか)。 最後に commit した版から求める。 `補正する` と「補正」メニューの
    /// `ボーカルを自動補正` は、これに加えて 2 つの強さも見る (`apply_correction_availability`。 両方が `しない` なら無効)。
    pub(crate) fn correction_enabled(&self) -> (bool, bool) {
        let document = self.session.committed_document();
        let counts = pitch_correction_counts(document);
        (
            auto_correction::can_apply(counts),
            auto_correction::can_clear(counts, document),
        )
    }

    /// 中央の領域を、左の列 (上段と下段) と右ペインに分けて描く。 上段にトラック一覧とタイムライン、
    /// 下段にタブの見出しと中身を置く。 右ペインは上段の上端から下段の下端まで置く。 `column_bottom_name_only` は、
    /// ステータス表示がプロジェクトの名前の行だけのときの列の下端 (ボーカル編集の縦位置を合わせる高さに使う)。
    fn show_central(
        &mut self,
        ui: &mut egui::Ui,
        project_len: Seconds,
        column_bottom_name_only: f32,
        export_percent: Option<u8>,
    ) {
        let track_list_visible = self.track_list_toggle.visible;
        let side_pane_visible = self.side_pane_toggle.visible;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::WINDOW_BACKGROUND))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let list_width = if track_list_visible {
                    self.track_list_width.width().min(rect.width())
                } else {
                    0.0
                };
                let list_right = rect.left() + list_width;
                let side_pane_rect = Rect::from_min_max(
                    Pos2::new(
                        (rect.right() - self.side_pane_width.width()).max(list_right),
                        rect.top(),
                    ),
                    rect.max,
                );
                // 左の列: 右ペインの左までを、上段と下段に分ける
                let column_right = if side_pane_visible {
                    side_pane_rect.left()
                } else {
                    rect.right()
                };
                let upper_height = self.upper_height.resolve(rect.height());
                let split_y = rect.top() + upper_height;
                let upper_rect = Rect::from_min_max(rect.min, Pos2::new(column_right, split_y));
                let lower_rect = Rect::from_min_max(
                    Pos2::new(rect.left(), split_y),
                    Pos2::new(column_right, rect.bottom()),
                );
                // 列の高さを 1 行のときのものに置き換えた下段。 上段の元の高さは、上の `resolve` が決めた値を使う
                let bottom_name_only = column_bottom_name_only.max(rect.top());
                let split_y_name_only =
                    rect.top() + self.upper_height.planned(bottom_name_only - rect.top());
                let lower_rect_name_only = Rect::from_min_max(
                    Pos2::new(rect.left(), split_y_name_only),
                    Pos2::new(column_right, bottom_name_only),
                );
                let list_rect =
                    Rect::from_min_max(upper_rect.min, Pos2::new(list_right, upper_rect.bottom()));
                let timeline_rect =
                    Rect::from_min_max(Pos2::new(list_right, upper_rect.top()), upper_rect.max);
                self.layout.upper = Some(upper_rect);
                self.layout.lower = Some(lower_rect);
                self.layout.lower_handle = Some(lower_pane::handle_rect(lower_rect));
                let rects = TimelineRects::new(timeline_rect);
                // 表示の順 (カラオケ音源、歌ってみたボーカル、オリジナルの順)。 行・レーン・参照切れの表示は、この順で作る
                let tracks = track_list::display_order(self.session.document().tracks());
                // 一覧の最上段が押されていれば、高さを決める前に切り替えて、行とレーンを同じ描画で変える
                if track_list_visible && let Some(id) = track_list::toggled_track(ui, &tracks) {
                    self.timeline.toggle_collapsed(id);
                }
                // 行とレーンの高さを表示の順に渡す。 なくなったトラックの縮小の状態は、ここで捨てる
                self.timeline.set_lanes(&tracks);
                self.timeline.set_geometry(
                    f64::from(timeline_rect.width()),
                    rects.view_height(),
                    project_len,
                );
                // 拡大・縮小のボタン。 表示の前に置き、押した結果を同じフレームの表示に反映する
                self.show_zoom_buttons(ui, rects.zoom_buttons, project_len);
                // 再生中のページ送り。 このフレームの表示幅と手の操作が決まった後で、線と波形を求める前に行う
                self.page_during_playback(ui, project_len);

                // 参照切れのソースを使うトラック (一覧の `参照切れ` と、レーンの理由の文)
                let missing: Vec<Option<MissingKind>> = tracks
                    .iter()
                    .map(|track| self.session.missing_source(&track.source))
                    .collect();
                let missing_hints: Vec<Option<&'static str>> = tracks
                    .iter()
                    .zip(&missing)
                    .map(|(track, kind)| kind.as_ref().map(|_| self.missing_hint(&track.source)))
                    .collect();
                let notes: Vec<Option<String>> = missing
                    .iter()
                    .map(|kind| kind.as_ref().map(missing_lane_text))
                    .collect();

                self.layout.track_list_row_tops.clear();
                self.layout.track_strips.clear();
                self.layout.track_rows.clear();
                self.layout.track_volume_sliders.clear();
                self.layout.sliders.clear();
                self.layout.lane_tops.clear();
                self.layout.lane_tracks.clear();
                self.layout.track_list = None;
                self.layout.resize_handle = None;
                if track_list_visible {
                    let view = TrackListView {
                        tracks: &tracks,
                        lane_axis: &self.timeline.lane_axis,
                        selected: self.selection.track,
                        missing: &missing_hints,
                    };
                    let output = track_list::show(ui, list_rect, &view);
                    self.layout.track_list_row_tops = output.row_tops;
                    self.layout.track_rows = output.rows;
                    self.layout.track_strips = output.strips;
                    self.layout
                        .sliders
                        .extend(output.volume_sliders.iter().map(|shown| {
                            let target = KeyedSlider::Volume {
                                track: shown.track,
                                place: SliderPlace::TrackList,
                            };
                            ShownSlider::new(target, shown.slider)
                        }));
                    self.layout.track_volume_sliders = output.volume_sliders;
                    if let Some(action) = output.action {
                        self.run_track_list_action(action);
                    }
                    self.layout.track_list = Some(list_rect);
                    self.layout.resize_handle = Some(panels::handle_rect(list_rect, Edge::Right));
                }

                let lanes: Vec<Option<LaneSource<'_>>> = tracks
                    .iter()
                    .map(|track| {
                        // 非表示のトラックは、レーンの段を残して波形だけ描かない
                        if !track.visible {
                            return None;
                        }
                        let source = self.session.registry().get(&track.source)?;
                        Some(LaneSource {
                            source,
                            offset: track.offset,
                            samples: self.session.source_samples(&track.source)?,
                            peaks: self.session.peaks(&track.source)?,
                            color: theme::role_color(track.role),
                            time_map: lane_time_map(&self.session, track),
                        })
                    })
                    .collect();
                // 小節と拍の線は 1 フレームに 1 回だけ求め、タイムラインとボーカル編集で同じ列を使う
                let grid = self.show_grid_lines.then(|| self.session.grid()).flatten();
                let grid_lines = grid
                    .as_ref()
                    .map(|grid| visible_grid_lines(grid, &self.timeline.viewport))
                    .unwrap_or_default();
                let bar_numbers = grid
                    .as_ref()
                    .map(|grid| visible_bar_numbers(grid, &self.timeline.viewport))
                    .unwrap_or_default();
                timeline::paint(
                    ui,
                    &rects,
                    &self.timeline,
                    self.timeline_tools
                        .shown_selection(self.selection.time, &self.timeline.viewport),
                    self.timeline_tools.shown_loop_range(
                        &self.session,
                        &self.timeline.viewport,
                        project_len,
                    ),
                    self.session.is_looping(),
                    project_len,
                    &lanes,
                    &notes,
                    &mut self.layout.lane_tops,
                    &grid_lines,
                    &bar_numbers,
                );
                self.layout
                    .lane_tracks
                    .extend(tracks.iter().map(|track| track.id));
                self.layout.timeline = Some(rects.timeline);
                self.layout.ruler = Some(rects.ruler);
                self.layout.lanes = Some(rects.lanes);
                self.layout.scrollbar = Some(rects.scrollbar);
                self.layout.zoom_buttons = Some(rects.zoom_buttons);

                self.show_lower_pane(
                    ui,
                    lower_rect,
                    lower_rect_name_only,
                    timeline_rect,
                    &grid_lines,
                );

                self.show_side_pane(
                    ui,
                    side_pane_visible.then_some(side_pane_rect),
                    export_percent,
                );

                // レーンの描画の上に置く。 押して表示が動くのを、このフレームの描画がすべて済んだ後にする
                self.show_return_button(ui, &rects, project_len);

                // 境界の押しを受け止める部品は、ほかの部品の後に置く
                border_press::show(
                    ui,
                    [
                        self.layout.side_pane_handle,
                        self.layout.lower_handle,
                        self.layout.resize_handle,
                    ],
                );
            });
    }

    /// 再生中に再生位置が表示の外へ出ていれば、表示をページ送りする。 再生位置は `draw` が読んだ値を使い、再生中かは
    /// その後に読む (自動で止まる瞬間に、止まった後の再生位置を再生中と読み違えにくくする)。
    fn page_during_playback(&mut self, ui: &egui::Ui, project_len: Seconds) {
        let input = PagingInput {
            playhead: self.timeline.playhead,
            playing: self.session.is_playing(),
            looping: self.session.is_looping(),
            reopening: self.session.is_output_reopening(),
            button_down: self.any_button_held(ui.ctx()),
            project_len,
        };
        self.timeline
            .paging
            .update(&mut self.timeline.viewport, input);
    }

    /// ページ送りが休んでいる間、`再生位置へ戻る` のボタンをレーンに重ねて置く。 押すと、再生位置が左端に来るように
    /// 表示を動かして、ページ送りを再開する。
    fn show_return_button(
        &mut self,
        ui: &mut egui::Ui,
        rects: &TimelineRects,
        project_len: Seconds,
    ) {
        const LABEL: &str = "再生位置へ戻る";
        self.layout.return_button = None;
        if !self.timeline.paging.is_resting() {
            return;
        }
        let text = egui::WidgetText::from(LABEL).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        );
        let spacing = ui.spacing();
        let padded = text.size() + 2.0 * spacing.button_padding;
        let size = egui::vec2(padded.x, padded.y.max(spacing.interact_size.y));
        let Some(rect) = rects.return_button_rect(size) else {
            return;
        };
        self.layout.return_button = Some(rect);
        // egui は、直接当たる部品のない位置を、`interact_radius` までの近くの部品の上とみなす。 ボタンのすぐ外は
        // レーンの操作なので、ボタンより先に受け止める部品を置いて、ボタンが重ねた見た目になったり押されたりしないようにする
        ui.interact(
            rect.expand(ui.style().interaction.interact_radius),
            ui.scope_id().with("return_button_margin"),
            egui::Sense::CLICK,
        );
        // 子の `Ui` に置いて、親の配置のカーソルを動かさない
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(
            egui::Layout::centered_and_justified(egui::Direction::TopDown),
        ));
        let button = egui::Button::new(LABEL).wrap_mode(egui::TextWrapMode::Extend);
        if child.add(button).clicked() {
            self.timeline.paging.return_to_playhead(
                &mut self.timeline.viewport,
                self.timeline.playhead,
                project_len,
            );
        }
    }

    /// 右ペイン (`side_pane_rect`。 隠していれば `None`) に、切り替えの行と、その下の領域を描く。 「詳細」のときだけ
    /// インスペクターを出し、「ガイド」のときはガイドの枠を出す。 左端の区切り線は、どちらも右ペインの全体の高さに引く。
    fn show_side_pane(
        &mut self,
        ui: &mut egui::Ui,
        side_pane_rect: Option<Rect>,
        export_percent: Option<u8>,
    ) {
        self.layout.side_pane = None;
        self.layout.side_pane_tabs = None;
        self.layout.side_pane_handle = None;
        self.layout.inspector = None;
        self.layout.auto_correction_section = None;
        self.layout.guide = None;
        self.layout.volume_slider = None;
        self.layout.pan_slider = None;
        self.layout.modulation_slider = None;
        self.layout.drift_slider = None;
        let Some(side_pane_rect) = side_pane_rect else {
            // 隠したら、入力中の欄は確定する
            self.inspector.commit_pending(&mut self.session);
            return;
        };
        let rects = SidePaneRects::new(side_pane_rect);
        side_pane::show_mode_row(ui, &rects, &mut self.side_pane_mode);
        self.layout.side_pane = Some(side_pane_rect);
        self.layout.side_pane_tabs = Some(rects.tabs);
        self.layout.side_pane_handle = Some(panels::handle_rect(side_pane_rect, Edge::Left));
        match self.side_pane_mode {
            SidePaneMode::Detail => {
                self.clear_stale_selection();
                // 下から「自動補正」の欄、「音符」の欄を置き、残りにインスペクターを描く (どれも全体に背景を塗る)。
                // 2 つの欄の高さの和は、中身の高さまでに抑える。 残りに入らないインスペクターは、縦にスクロールする。
                // 「自動補正」の欄の高さは、ボタンが 1 行に入る幅かで変わる
                let auto_height =
                    auto_correction_section::section_height(ui, rects.content.width())
                        .min(rects.content.height());
                let section_height = NOTE_SECTION_HEIGHT.min(rects.content.height() - auto_height);
                let inspector_rect = Rect::from_min_max(
                    rects.content.min,
                    Pos2::new(
                        rects.content.right(),
                        rects.content.bottom() - auto_height - section_height,
                    ),
                );
                let section_rect = Rect::from_min_max(
                    Pos2::new(rects.content.left(), inspector_rect.bottom()),
                    Pos2::new(rects.content.right(), rects.content.bottom() - auto_height),
                );
                let auto_rect = Rect::from_min_max(
                    Pos2::new(rects.content.left(), section_rect.bottom()),
                    rects.content.max,
                );
                let sliders = inspector::show(
                    ui,
                    inspector_rect,
                    &mut self.session,
                    self.selection.track,
                    &mut self.inspector,
                );
                let scales = self.scale_view();
                let draw_curve_availability = self.draw_curve_availability();
                let edit_onsets_availability = self.edit_onsets_availability();
                let scale_sliders = note_section::show(
                    ui,
                    section_rect,
                    &mut self.vocal_editor.snap_to_semitone,
                    &mut self.vocal_editor.snap_to_beat,
                    &mut self.vocal_editor.snap_unit,
                    &mut self.vocal_editor.draw_curve,
                    draw_curve_availability,
                    &mut self.vocal_editor.edit_onsets,
                    edit_onsets_availability,
                    &scales,
                );
                let apply_availability = self.apply_to_selection_availability();
                let clear_availability = self.clear_selection_correction_availability();
                let correction = auto_correction_section::show(
                    ui,
                    auto_rect,
                    &mut self.correction_percent,
                    &mut self.correction_resolution,
                    &mut self.timing_percent,
                    apply_availability,
                    clear_availability,
                );
                // 選んだ音符への操作は、結果の文を変えない (結果の文は、全体の補正と取り消しだけが置く)
                if correction.apply {
                    self.apply_correction_to_selected_notes();
                }
                if correction.clear {
                    self.clear_correction_of_selected_notes();
                }
                self.layout.inspector = Some(rects.content);
                self.layout.auto_correction_section = Some(auto_rect);
                self.layout.volume_slider = sliders.volume;
                self.layout.pan_slider = sliders.pan;
                if let Some(track) = self.selection.track {
                    let volume = KeyedSlider::Volume {
                        track,
                        place: SliderPlace::Detail,
                    };
                    self.add_shown_slider(volume, sliders.volume);
                    self.add_shown_slider(KeyedSlider::Pan { track }, sliders.pan);
                }
                self.add_shown_slider(
                    KeyedSlider::Scale(NoteScaleKind::Modulation),
                    Some(scale_sliders.modulation),
                );
                self.add_shown_slider(
                    KeyedSlider::Scale(NoteScaleKind::Drift),
                    Some(scale_sliders.drift),
                );
                if let Some([percent, timing]) = correction.sliders {
                    self.add_shown_slider(KeyedSlider::CorrectionPercent, Some(percent));
                    self.add_shown_slider(KeyedSlider::TimingPercent, Some(timing));
                }
                self.layout.modulation_slider = scale_sliders.modulation.visible();
                self.layout.drift_slider = scale_sliders.drift.visible();
                if sliders.relink.is_some() {
                    self.flow.relink = sliders.relink;
                }
            }
            SidePaneMode::Guide => {
                // 「詳細」から「ガイド」に切り替えたら、入力中の欄は確定する
                self.inspector.commit_pending(&mut self.session);
                // 見えない「カーブを描く」「発音位置を直す」を残さない。 右ペインの「ガイド」への切り替え (見出しと「表示」メニュー。
                // どちらも右ペインを出す) は、すべてこの腕を通る
                self.vocal_editor.draw_curve = false;
                self.vocal_editor.edit_onsets = false;
                let cover = guide::cover_vocal_step(&self.session, self.selection.track);
                // ①-1・①-3 の済みも、①-2 と同じく最後に commit した版から求める
                let karaoke = guide::karaoke_step(&self.session);
                let correction_done =
                    guide::correction_step_done(self.session.committed_document());
                // 閉じる処理の最中は、「トラック」>「歌ってみたボーカルを読み込む…」と同じく読み込みを始めない
                let load_enabled = !self.flow.closing;
                let scales = self.scale_view();
                // ①-1・①-2 のボタンは「解析」メニューの項目と、①-3 の 2 つは「補正」メニューの項目と同じ条件と理由。
                // 閉じる処理の最中は `draw` が画面全体を無効にする (`ui.disable()`)。 `closing` の項はそれに重ねた防御
                let karaoke_analysis = self.karaoke_analysis_availability();
                let notes_analysis = self.reanalyze_notes_availability().and_quiet(load_enabled);
                let apply = self
                    .apply_correction_availability()
                    .and_quiet(!self.flow.closing);
                let clear = self
                    .clear_correction_availability()
                    .and_quiet(!self.flow.closing);
                // 線とずれたかも、知らせのほかの条件と同じく最後に commit した版で決める
                let committed = self.session.committed_document();
                let timing_off = self
                    .timing_off_memo
                    .get(committed, || self.session.timing_is_off_the_lines());
                let notices = auto_correction::notices(committed, timing_off);
                // ①-2 の歌い出しの行と、そのボタンと候補が操作するトラック
                let alignment = guide::alignment_step(&self.session, self.selection.track);
                let alignment_target = alignment.target;
                let alignment_availability = self.vocal_alignment_availability(alignment_target);
                let export = guide::ExportStep {
                    percent: export_percent,
                    result: self.export_result_summary(),
                    enabled: !self.flow.closing,
                };
                let original = self.original_step();
                let output = guide::show(
                    ui,
                    rects.content,
                    &mut self.guide_stage,
                    guide::GuideView {
                        cover,
                        karaoke,
                        karaoke_analysis,
                        notes_analysis,
                        alignment,
                        alignment_availability,
                        correction_done,
                        load_enabled,
                        snap_to_semitone: &mut self.vocal_editor.snap_to_semitone,
                        snap_to_beat: &mut self.vocal_editor.snap_to_beat,
                        snap_unit: &mut self.vocal_editor.snap_unit,
                        scale: &scales,
                        export,
                        original,
                        correction: guide::CorrectionView {
                            strength: &mut self.correction_strength,
                            apply,
                            clear,
                            timing_strength: &mut self.timing_strength,
                            result: self.correction_result.as_ref(),
                            notices,
                        },
                    },
                );
                // 閉じる処理の最中は、「ファイル」>「MIX 音源を書き出す…」と同じく開かない
                if output.export_requested && !self.flow.closing {
                    self.open_export_window(ui.ctx());
                }
                if output.open_export_folder {
                    self.open_export_folder();
                }
                // 「解析」>「音符を解析し直す」と同じ操作を、表示対象に行う。 閉じる処理の最中は始めない
                if output.notes_analysis_requested
                    && !self.flow.closing
                    && let Some(track) =
                        vocal_editor_target(self.selection.track, self.session.committed_document())
                {
                    self.session.start_analysis(track);
                }
                if let Some(request) = output.correction.filter(|_| !self.flow.closing) {
                    self.run_correction(request);
                }
                // 終了の途中は `draw` が画面全体を無効にする (`ui.disable()`) ため、`テンポとキーを判定する` は押せない
                if output.karaoke_analysis_requested {
                    self.session.start_karaoke_analysis();
                }
                // 閉じる処理の最中は、探索を始めず、位置も動かさない
                if let Some(track) = alignment_target.filter(|_| !self.flow.closing) {
                    if output.alignment_requested {
                        self.session.start_vocal_alignment(track);
                    }
                    if let Some(samples) = output.position_choice {
                        // 入力中の値は、候補の位置とは別の履歴にして先に確定する
                        self.commit_pending_input();
                        self.session.apply(Command::SetOffset { track, samples });
                    }
                }
                // ファイル選択は、メニューの項目と同じ `show_dialogs` の経路で、このフレームの最後に開く。 同じフレームに
                // 複数押されたら、①-1 (カラオケ音源)、①-2、②-1 の順に優先する
                if output.karaoke_load_requested {
                    self.guide_load_requested = Some(TrackRole::Karaoke);
                } else if output.load_requested {
                    self.guide_load_requested = Some(TrackRole::CoverVocal);
                } else if output.original_load_requested {
                    self.guide_load_requested = Some(TrackRole::OriginalMix);
                }
                // 「解析」>「ボーカルを分離し直す」と同じ操作。 閉じる処理の最中は始まらない
                if output.separation_requested {
                    self.separate_by_hand();
                }
                if let Some(press) = output.key_difference {
                    self.press_key_difference(press);
                }
                // ②-1 の `音符に分ける` は、選んでいるトラックでなく使うお手本を解析する。 閉じる処理の最中は始めない
                if output.reference_analysis_requested
                    && !self.flow.closing
                    && let Some(track) = used_reference_vocal(
                        self.session.committed_document(),
                        self.session.registry(),
                    )
                    .map(|track| track.id)
                {
                    self.session.start_analysis(track);
                }
                self.layout.modulation_slider =
                    output.modulation_slider.and_then(SliderLayout::visible);
                self.add_shown_slider(
                    KeyedSlider::Scale(NoteScaleKind::Modulation),
                    output.modulation_slider,
                );
                self.layout.guide = Some(rects.content);
            }
        }
        side_pane::paint_left_separator(ui, side_pane_rect);
    }

    /// 描いたスライダー `slider` があれば、`Layout::sliders` に足す。
    fn add_shown_slider(&mut self, target: KeyedSlider, slider: Option<SliderLayout>) {
        self.layout
            .sliders
            .extend(slider.map(|slider| ShownSlider::new(target, slider)));
    }

    /// 「音符」の欄の揺れ・ふらつきのスライダーに出す値。 基準の音符 (起点が選ばれていれば起点、なければ選んだ音符のうち
    /// 元音源時刻が最も早い音符) の倍率の有効値を、整数の % にする。 選んだ音符がなければ無効で、どちらも 100%。
    fn scale_view(&self) -> ScaleView {
        let document = self.session.document();
        let notes = vocal_editor_target(self.selection.track, document)
            .map(|target| selected_notes(document, &self.selection.notes, target))
            .unwrap_or_default();
        let reference = reference_note(&notes, self.selection.notes.anchor());
        let availability = self.scale_availability(reference.is_some());
        match reference {
            Some(note) => ScaleView {
                availability,
                modulation_percent: percent_of_scale(note.modulation_scale),
                drift_percent: percent_of_scale(note.drift_scale),
            },
            None => ScaleView {
                availability,
                modulation_percent: 100,
                drift_percent: 100,
            },
        }
    }

    /// 下段 (`lower_rect`) に、タブの見出しの行と、中身を描く。 「ボーカル編集」の右の領域は、タイムライン
    /// (`timeline_rect`) と同じ x の範囲にし、左の列 (トラック一覧と同じ幅。 隠していれば幅 0) と合わせて、
    /// 表示対象か重ねるお手本があれば目盛り・音符などを描く (`show_vocal_editor`。 ピッチカーブなど、表示対象のものは、
    /// 表示対象があるときだけ)。 `lower_rect_name_only` は、
    /// ステータス表示がプロジェクトの名前の行だけのときの下段の領域。
    fn show_lower_pane(
        &mut self,
        ui: &mut egui::Ui,
        lower_rect: Rect,
        lower_rect_name_only: Rect,
        timeline_rect: Rect,
        grid_lines: &[GridLine],
    ) {
        // 見出しの行は、欄の高さによらない
        let tab_rects = LowerRects::new(lower_rect, 0.0);
        let tabs = [LowerTab::VocalEditor, LowerTab::MixerTab].map(|tab| (tab, tab.label()));
        lower_pane::show_tab_row(
            ui,
            tab_rects.tabs,
            tab_rects.tab_buttons,
            &tabs,
            &mut self.lower_tab,
        );
        // 中身 (`rects.content`) の下端から `LOUDNESS_GRAPH_HEIGHT` px を、声の大きさのグラフの欄にする (「ボーカル編集」で、
        // 「表示」>「声の大きさ」が表示のとき)。 中身が欄より低いときは、中身全体が欄で、音符の領域の高さは 0
        // (`LowerRects::new`)
        let on_vocal_editor = self.lower_tab == LowerTab::VocalEditor;
        let graph_height = if on_vocal_editor && self.vocal_editor.show_loudness {
            LOUDNESS_GRAPH_HEIGHT
        } else {
            0.0
        };
        let rects = LowerRects::new(lower_rect, graph_height);
        let centering_height = LowerRects::new(lower_rect_name_only, graph_height)
            .notes
            .height();
        let vocal_editor_area = on_vocal_editor.then(|| {
            Rect::from_min_max(
                Pos2::new(timeline_rect.left(), rects.notes.top()),
                Pos2::new(timeline_rect.right(), rects.notes.bottom()),
            )
        });
        let vocal_editor_keys = vocal_editor_area
            .map(|area| {
                Rect::from_min_max(
                    Pos2::new(rects.content.left(), area.top()),
                    Pos2::new(area.left(), area.bottom()),
                )
            })
            .filter(|keys| keys.width() > 0.0);
        let loudness_graph = vocal_editor_area
            .filter(|_| rects.graph.height() > 0.0)
            .map(|area| {
                Rect::from_min_max(
                    Pos2::new(area.left(), rects.graph.top()),
                    Pos2::new(area.right(), rects.graph.bottom()),
                )
            });
        let loudness_graph_keys = loudness_graph
            .zip(vocal_editor_area)
            .map(|(graph, area)| {
                Rect::from_min_max(
                    Pos2::new(rects.content.left(), graph.top()),
                    Pos2::new(area.left(), graph.bottom()),
                )
            })
            .filter(|keys| keys.width() > 0.0);
        // 右の領域の背景は、音符の領域と欄の分まで 1 枚で塗る (表示対象も重ねるお手本もないときは、欄の分もこの背景のまま)
        let vocal_editor_region =
            vocal_editor_area.map(|area| loudness_graph.map_or(area, |graph| area.union(graph)));
        lower_pane::paint_content(ui, rects.content, vocal_editor_region);
        if let Some(area) = vocal_editor_area {
            self.show_vocal_editor(
                ui,
                VocalEditorRects {
                    keys: vocal_editor_keys,
                    area,
                    graph: loudness_graph,
                    graph_keys: loudness_graph_keys,
                },
                centering_height,
                grid_lines,
            );
        }
        self.layout.lower_tabs = Some(rects.tabs);
        self.layout.vocal_editor_area = vocal_editor_area;
        self.layout.vocal_editor_keys = vocal_editor_keys;
        self.layout.loudness_graph = loudness_graph;
        self.layout.loudness_graph_keys = loudness_graph_keys;
    }

    /// 「ボーカル編集」の中身を描く。 表示対象 (`vocal_editor_target`) の音符の後ろに、重ねる条件を満たすお手本
    /// (`reference_overlay`) の音符を重ねる。 表示対象もお手本もなければ、背景だけ (描かない)。 表示対象がなくてお手本が
    /// あれば、左の列、段、小節と拍の線、お手本、再生位置、空の声の大きさの欄を描く。
    /// 描く前に、縦の表示の高さ (音符の領域の高さ) を設定し、縦の表示位置を置き直すか判定する
    /// (`VocalEditorState::prepare`。 置き直すのは、差し替えの後と、自分の歌かお手本の最初の音符だけ)。 置き直すときは
    /// `centering_height` (ステータス表示がプロジェクトの名前の行だけのときの音符の領域の高さ) で合わせる。
    fn show_vocal_editor(
        &mut self,
        ui: &egui::Ui,
        rects: VocalEditorRects,
        centering_height: f32,
        grid_lines: &[GridLine],
    ) {
        let VocalEditorRects {
            keys,
            area,
            graph,
            graph_keys,
        } = rects;
        let document = Arc::clone(self.session.document());
        let target = vocal_editor_target(self.selection.track, &document);
        let track = target.and_then(|id| document.tracks().iter().find(|track| track.id == id));
        let analysis = track.and_then(|track| track.analysis.as_ref());
        let notes = || {
            analysis
                .into_iter()
                .flat_map(|analysis| analysis.phrases.iter())
                .flat_map(|phrase| phrase.notes())
        };
        let reference =
            reference_overlay(&self.session, &document, self.vocal_editor.show_reference);
        self.vocal_editor.prepare(
            target,
            f64::from(area.height()),
            f64::from(centering_height),
            NotesToFit {
                count: notes().count(),
                centers: || notes().map(Note::effective_center).collect(),
            },
            NotesToFit {
                count: reference
                    .as_ref()
                    .map_or(0, |reference| reference.notes().count()),
                centers: || {
                    reference
                        .as_ref()
                        .map(ReferenceOverlay::centers)
                        .unwrap_or_default()
                },
            },
        );
        if track.is_none() && reference.is_none() {
            return;
        }
        let band = self.note_select.tool_mut().band();
        // 補正の済み (チェックを描くか。 ホバーの文の補正後の形も同じ値を使う)。 描くフレームごとに 1 回求める
        let applied = track.is_some_and(|track| correction_applied(&document, track.id));
        // 音符の位置を秒にするには、ソースのサンプルレートがいる。 ソースがなければ、音符もカーブも描かない
        let source = track.and_then(|track| self.session.registry().get(&track.source));
        let frames = analysis.and_then(|analysis| self.session.analysis_frames(&analysis.frames));
        let analysis_view = analysis
            .zip(source)
            .zip(track.and_then(|track| self.track_time(track)))
            .map(|((analysis, source), time)| AnalysisView {
                time,
                source_frames: source.frames,
                analysis,
                frames: frames.as_deref(),
            });
        let hover = analysis_view
            .as_ref()
            .map(|view| (view.analysis, view.time.clone()));
        let overlays = self.overlay_tracks(&document);
        // チェックを付ける音符。 補正の済みのときだけ、描くフレームごとに 1 回、目標の高さを求めて決める。
        // サンプルレートとキーは、補正のコマンドと同じく、音源の登録簿の値とトラックの有効なキー
        let checked = track.zip(analysis).zip(source).filter(|_| applied).map(
            |((track, analysis), source)| {
                checked_notes(
                    analysis,
                    source.sample_rate,
                    track.key.effective(document.key()),
                )
            },
        );
        // 音高のドラッグの間だけ、掴んだ音符の今の版の有効な中心音高 (左の列の枠)
        let key_frame = self
            .note_select
            .tool()
            .grabbed_note()
            .filter(|(grabbed_track, _)| Some(*grabbed_track) == target)
            .and_then(|(_, grabbed)| notes().find(|note| note.id == grabbed))
            .map(Note::effective_center);
        vocal_editor_view::paint(
            ui,
            &VocalEditorView {
                keys,
                area,
                graph,
                graph_keys,
                axis: &self.vocal_editor.axis,
                time: &self.timeline.viewport,
                playhead: self.timeline.playhead,
                show_curve: self.vocal_editor.show_curve,
                grid_lines,
                analysis: analysis_view,
                selected: self.selection.notes.ids(),
                band,
                checked: checked.as_ref(),
                overlays: &overlays,
                reference: reference.as_ref(),
                key_frame,
                onset_lines: self.onset_edit_active(),
                snap_line: self
                    .note_select
                    .tool()
                    .timing_drag()
                    .filter(|drag| Some(drag.track) == target)
                    .and_then(|drag| drag.snap_line),
            },
        );
        let hover = hover.as_ref().map(|(analysis, time)| (*analysis, time));
        self.show_hover_text(ui, area, hover, reference.as_ref(), applied);
        self.show_drag_text(ui.ctx());
    }

    /// 左右と右端のドラッグの間、量、止まった理由、警告をポインターの近くに出す (`timing_drag::drag_text`)。
    /// 始まりの線のドラッグの間は、止まった理由があるときだけ、その文を出す (量は出さない)。
    /// どちらも、ポインターが右の領域やウィンドウの外へ出ても出し続ける。
    fn show_drag_text(&self, ctx: &egui::Context) {
        if let Some(drag) = self.note_select.tool().onset_drag() {
            if let Some(stop) = drag.stop {
                vocal_editor_view::paint_wrapped_hover_text(
                    ctx,
                    drag.pointer,
                    onset_stop_message(stop),
                );
            }
            return;
        }
        let Some(drag) = self.note_select.tool().timing_drag() else {
            return;
        };
        let (Some(sample_rate), Some(now)) = (
            self.sample_rate_of(drag.track),
            self.session.time_map(drag.track),
        ) else {
            return;
        };
        vocal_editor_view::paint_wrapped_hover_text(
            ctx,
            drag.pointer,
            &drag_text(drag, &now, sample_rate),
        );
    }

    /// レーンで開始位置を動かしている間、動かした量をポインターの近くに出す。 量は、今の仮の版の開始位置 (限度に
    /// 収めた後の値) と、ドラッグを始めた時点の開始位置の差。 トラックが版になければ出さない。
    fn show_lane_drag_text(&self, ctx: &egui::Context) {
        let Some(drag) = self.timeline_tools.lane_drag() else {
            return;
        };
        let tracks = self.session.document().tracks();
        let Some(track) = tracks.iter().find(|track| track.id == drag.track) else {
            return;
        };
        let samples = track.offset.0.saturating_sub(drag.base_offset.0);
        vocal_editor_view::paint_wrapped_hover_text(
            ctx,
            drag.pointer,
            &timeline::lane_offset_text(samples, drag.sample_rate),
        );
    }

    /// トラックの時刻と画面の秒の対応 (開始位置補正と、今の版の時間マップ)。 音源の登録か解析結果がなければ `None`。
    /// ボーカル編集の描画と当たり判定は、すべてこれで位置を求める。
    fn track_time(&self, track: &Track) -> Option<TrackTime> {
        let source = self.session.registry().get(&track.source)?;
        let map = self.session.time_map(track.id)?;
        Some(TrackTime::new(
            TrackTimebase::new(source.sample_rate, track.offset),
            map,
        ))
    }

    /// 半透明の音符として重ねるトラックを、描く順 (`track_list::display_order`。 後のトラックが前面) に返す。 対象は、表示対象
    /// (`vocal_editor_target`) でない歌ってみたボーカルで、解析結果を持ち、表示 (`visible`) で、ソースが登録済みのもの。 ミュート・
    /// ソロは見ない。 表示対象がなければ空。 描画 (`show_vocal_editor`) と当たり判定が同じ列を使う。
    fn overlay_tracks<'d>(&self, document: &'d Document) -> Vec<OverlayTrack<'d>> {
        let Some(target) = vocal_editor_target(self.selection.track, document) else {
            return Vec::new();
        };
        track_list::display_order(document.tracks())
            .iter()
            .filter(|ordered| ordered.role == TrackRole::CoverVocal && ordered.id != target)
            .filter_map(|ordered| {
                let track = document
                    .tracks()
                    .iter()
                    .find(|track| track.id == ordered.id)?;
                if !track.visible {
                    return None;
                }
                let analysis = track.analysis.as_ref()?;
                Some(OverlayTrack {
                    id: track.id,
                    time: self.track_time(track)?,
                    analysis,
                })
            })
            .collect()
    }

    /// 音符へのホバーの文を出す (描くフレームごとに、描いたあと。 待ち時間なし)。 出す条件は、右の領域 (`area`) の中にポインターが
    /// あり、ほかの層 (音符のメニューなど) に隠れていないこと、どのボタンも押していないこと、このフレームの幾何で求めた
    /// 音符の本体の四角にポインターが当たること (重なるときは後に描いた音符)。 表示対象の音符 (`target` は解析結果と時刻の
    /// 変換。 未解析なら `None`) に当たればその文を、当たらなければ、当たるお手本の音符の文を出す。 表示対象の文は
    /// `applied` (補正の済み) と手で決めた高さの有無で形が決まり、手で直した音符、タイミングの自動の値で開始が動いた音符、
    /// 伸縮比が判定の範囲を外れた音符は行が増える (すべて当てはまれば 4 行)。
    fn show_hover_text(
        &self,
        ui: &egui::Ui,
        area: Rect,
        target: Option<(&VocalAnalysis, &TrackTime)>,
        reference: Option<&ReferenceOverlay<'_>>,
        applied: bool,
    ) {
        let ctx = ui.ctx();
        let Some(pointer) = ctx.input(|input| {
            if input.pointer.any_down() {
                None
            } else {
                input.pointer.interact_pos()
            }
        }) else {
            return;
        };
        if !ctx.rect_contains_pointer(ui.layer_id(), area) {
            return;
        }
        let geometry = NoteGeometry {
            area,
            time: &self.timeline.viewport,
            axis: &self.vocal_editor.axis,
        };
        let target_text = target.and_then(|(analysis, time)| {
            let rects: Vec<(NoteId, Rect)> = time
                .placed_notes(analysis)
                .map(|(note, resolved)| {
                    (
                        note.id,
                        vocal_editor_view::note_body_rect(&geometry, time, note, resolved.span),
                    )
                })
                .collect();
            let hovered = vocal_editor_view::hovered_note(&rects, pointer)?;
            let (note, resolved) = time
                .placed_notes(analysis)
                .find(|(note, _)| note.id == hovered)?;
            let stretch_warning = resolved.stretch.is_some_and(|stretch| stretch.out_of_range);
            Some(hover_text(
                note,
                applied,
                time.sample_rate(),
                stretch_warning,
            ))
        });
        let text = target_text.or_else(|| {
            let reference = reference?;
            let (note, _) = reference
                .visible_bodies(&geometry)
                .into_iter()
                .rev()
                .find(|(_, body)| body.contains(pointer))?;
            Some(reference_hover_text(note, |cents| {
                reference.placement.shifted(cents)
            }))
        });
        if let Some(text) = text {
            vocal_editor_view::paint_hover_text(ctx, pointer, &text);
        }
    }

    /// 音符のメニューを開く (右クリックした音符の本体の上)。 すでに別のメニューが開いていれば閉じて、これだけにする。
    fn open_note_menu(&mut self, pos: Pos2) {
        self.note_menu = Some(NoteMenuOpen {
            pos,
            reopened: true,
            split: self.split_target_at(pos),
        });
    }

    /// 開いている音符のメニューを描く。 閉じていれば (Esc、外のクリック、項目を押した) 開いた記録を捨てる。 選んでいる
    /// 音符がなくなった (ドキュメントの差し替え、表示対象が変わった) とき、音符を動かす操作の最中 (トランザクションの最中、
    /// 左ボタンで押している最中。 キーボードで項目を実行すると、離したあとに余計な履歴の段が積まれる)、終了を待つ間は閉じる。
    /// 項目が押されたら実行する。
    /// 開いている間の Esc は、egui のポップアップが受けて閉じる (`handle_shortcuts` は、ポップアップが開いている間
    /// 音符の選択を解除する Esc を、ポップアップに譲る)。
    fn show_note_menu(&mut self, ui: &egui::Ui) {
        let Some(open) = self.note_menu else {
            return;
        };
        let ctx = ui.ctx();
        let id = note_menu_id();
        if self.session.in_transaction() || self.note_select_pressed() || self.shutting_down() {
            egui::Popup::close_id(ctx, id);
            self.note_menu = None;
            return;
        }
        let document = Arc::clone(self.session.document());
        let target = vocal_editor_target(self.selection.track, &document);
        let notes = target
            .map(|target| selected_notes(&document, &self.selection.notes, target))
            .unwrap_or_default();
        // 開き直したフレームは、egui の記憶にまだない (このフレームの `show` で開く)
        if (!open.reopened && !egui::Popup::is_id_open(ctx, id)) || notes.is_empty() {
            egui::Popup::close_id(ctx, id);
            self.note_menu = None;
            return;
        }
        let can_reset_pitch = notes.iter().any(|note| note.has_manual);
        // 「ここで分割」は、開いたときに決めた分割の計画が、今の版でコマンドを返すときだけ有効 (表示が動いても変わらない。
        // Undo などで文書が変わると無効になる)
        let state = NoteMenuState {
            select_connected: self.select_connected_availability(),
            reset_timing: self.reset_timing_availability(),
            reset_pitch: self.reset_pitch_availability(can_reset_pitch),
            clear_curves: self.clear_curves_availability(),
            split: self.split_availability(open.split),
            merge: self.merge_availability(),
            mute: self.mute_availability(),
            unmute: self.unmute_availability(),
        };
        // 開き直すときは `Bool(true)` を渡す (egui が「開いたばかり」とみなし、右クリックを離したときに閉じない)
        let set_open = open.reopened.then_some(egui::SetOpenCommand::Bool(true));
        self.note_menu = Some(NoteMenuOpen {
            reopened: false,
            ..open
        });
        let shown = egui::Popup::new(id, ctx.clone(), open.pos, ui.layer_id())
            .kind(egui::PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(menu_style::popup_style)
            .open_memory(set_open)
            .show(|ui| note_menu::show(ui, state));
        let Some(action) = shown.and_then(|shown| shown.inner) else {
            return;
        };
        match action {
            NoteMenuAction::SelectConnected => {
                self.selection.notes.extend_connected(&document);
            }
            NoteMenuAction::ResetTiming => {
                self.reset_selected_timings();
            }
            NoteMenuAction::ResetPitch => {
                if let Some(target) = target {
                    self.session.apply(Command::ResetNoteCenters {
                        track: target,
                        notes: notes.iter().map(|note| note.id).collect(),
                    });
                }
            }
            NoteMenuAction::ClearCurves => {
                self.clear_selected_curves();
            }
            NoteMenuAction::SplitHere => {
                if let Some((track, note, at)) = open.split {
                    self.split_note(track, note, at);
                }
            }
            NoteMenuAction::Merge => {
                self.merge_selected_notes();
            }
            NoteMenuAction::Mute => {
                self.set_selected_notes_muted(true);
            }
            NoteMenuAction::Unmute => {
                self.set_selected_notes_muted(false);
            }
        }
    }

    /// スクロールバーの行の右端 (`zoom_rect`) に、左から縮小・全体を表示・拡大のボタンを 32 px ずつ置く。
    /// 名前の文字は描かず、記号の文字だけを描く (名前は読み上げとツールチップで出す)。
    fn show_zoom_buttons(&mut self, ui: &mut egui::Ui, zoom_rect: Rect, project_len: Seconds) {
        const BUTTONS: [(&str, &str, ZoomAction); 3] = [
            ("−", "縮小", ZoomAction::ZoomOut),
            ("全体", "全体を表示", ZoomAction::FitAll),
            ("＋", "拡大", ZoomAction::ZoomIn),
        ];
        for (index, (symbol, name, action)) in BUTTONS.into_iter().enumerate() {
            let slot = Rect::from_min_size(
                Pos2::new(
                    zoom_rect.left() + ZOOM_BUTTON_WIDTH * index as f32,
                    zoom_rect.top(),
                ),
                egui::vec2(ZOOM_BUTTON_WIDTH, zoom_rect.height()),
            )
            .intersect(zoom_rect);
            if !slot.is_positive() {
                continue;
            }
            let response = named_button::show(
                ui,
                slot,
                name,
                name,
                Availability::ENABLED,
                |painter, rect, color, _| {
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        symbol,
                        egui::FontId::proportional(ZOOM_BUTTON_FONT_SIZE),
                        color,
                    );
                },
            );
            if response.clicked() {
                self.timeline.apply_zoom(action, project_len);
            }
        }
    }

    /// 入力中の欄があれば、フォーカスを得たときに選んでいたトラックに確定する。
    fn commit_pending_input(&mut self) {
        self.inspector.commit_pending(&mut self.session);
        self.tempo_window.commit_pending(&mut self.session);
    }

    /// 入力の途中の値とドラッグの途中の操作を、その時点の値で確定し、押している操作を終える。 曲の内容を変えない
    /// ドラッグのうち、範囲選択、ループ範囲の端、音符を囲む四角は、取りやめて元のままにする。 ドラッグの間に反映を
    /// 待っていた結果も、ここで反映される。
    fn commit_work_in_progress(&mut self) {
        self.commit_pending_input();
        self.cancel_tools(CancelKind::Commit);
        edit_tool::commit_open_transaction(&mut self.session);
    }

    /// トラック一覧の操作を実行する。 `MUTE` と `SOLO` は、入力中の欄を先に確定してから 1 つのコマンドにする
    /// (1 回のクリックが「元に戻す」の 1 回になる)。 選択と表示対象は変えない。
    fn run_track_list_action(&mut self, action: TrackListAction) {
        let command = match action {
            TrackListAction::Select(id) => return self.select_track(id),
            TrackListAction::SetMute(track, on) => Command::SetMute { track, on },
            TrackListAction::SetSolo(track, on) => Command::SetSolo { track, on },
        };
        self.inspector.commit_pending(&mut self.session);
        self.session.apply(command);
    }

    /// トラック一覧の音量の吹き出し。 押している間と、← / → を押してから 1 秒の間に出す。 そのトラックの行がない
    /// (一覧を隠した、トラックが消えた) ときと、つまみの全部が一覧の表示の外にあるときは出さない。
    ///
    /// ← / → で出した分は、時間が過ぎるか、そのスライダーの枠がなくなったら (行の縮小を含む) 捨てる。 押している間は、
    /// 押しているスライダーの分だけを出す。
    fn show_track_volume_text(&mut self, ctx: &egui::Context) {
        if let Some((_, until)) = self.track_volume_key
            && ctx.input(|input| input.time) >= until
        {
            self.track_volume_key = None;
        }
        self.drop_track_volume_key_unless_on(self.focused_slider(ctx));
        let by_key = self.track_volume_key.map(|(track, _)| track);
        let Some(id) = self.inspector.pressed_track_volume().or(by_key) else {
            return;
        };
        let shown = self
            .layout
            .track_volume_sliders
            .iter()
            .find(|shown| shown.track == id && shown.knob_visible);
        let track = self
            .session
            .document()
            .tracks()
            .iter()
            .find(|track| track.id == id);
        if let (Some(shown), Some(track)) = (shown, track) {
            volume_text::paint(ctx, &shown.slider, shown.part, track.volume_db);
        }
    }

    /// トラック `id` を選ぶ。 トラック一覧の行のクリックと、レーンのクリック (`select_track_from_lane`) の手順。
    /// 入力中の欄は、フォーカスを得たときに選んでいたトラックに確定してから選ぶ。 表示対象が変わるなら、
    /// このフレームのボーカル編集を描く前に、選んでいる音符を改める。 縦の表示位置は、表示対象の切り替えだけでは
    /// 置き直さない (まだ一度も音符に合わせていなければ、描くときに切り替え先の音符に合わせる)。
    fn select_track(&mut self, id: TrackId) {
        self.commit_pending_input();
        self.selection.track = Some(id);
        self.refresh_note_selection();
    }

    /// レーンをクリックして離したとき、そのトラックを選ぶ。 押してから離すまでにトラックが消えていたら (Undo など) 選ばない。
    /// 非表示のトラックも選ぶ。
    fn select_track_from_lane(&mut self, id: TrackId) {
        if self
            .session
            .document()
            .tracks()
            .iter()
            .any(|track| track.id == id)
        {
            self.select_track(id);
        }
    }

    /// 半透明の音符をクリックして離したとき、そのトラックを選ぶ。 選び方はトラック一覧の行のクリックと同じ (`select_track`) だが、
    /// まだ音符に合わせていなくても、縦の表示位置 (縦のスクロール量と拡大率) は置き直さない (`keep_position`。
    /// クリックした音符が同じ位置に見え続ける)。 離した時点で、
    /// そのトラックが半透明の音符でなくなっていたら (トラックが消えた・非表示になった・解析結果をなくした・役割が変わった・
    /// 表示対象になった。 Undo など) 選ばない。
    fn select_track_from_overlay(&mut self, id: TrackId) {
        let still_overlay = self
            .overlay_tracks(self.session.document())
            .iter()
            .any(|overlay| overlay.id == id);
        if still_overlay {
            self.select_track(id);
            self.vocal_editor.keep_position();
        }
    }

    /// 半透明の音符の本体の四角 (画面の座標) を、トラックごと・描く順 (`overlay_tracks` の順。 後のトラックが前面) に返す。
    /// 音符の本体の四角と同じ式 (`note_body_rect`) で、右の領域は前のフレームで置いたもの。 右の領域がなければ空。
    /// 選ぶ操作の当たり判定が使う。
    fn overlay_body_rects(&self) -> Vec<(TrackId, Rect)> {
        let Some(area) = self.layout.vocal_editor_area else {
            return Vec::new();
        };
        let geometry = NoteGeometry {
            area,
            time: &self.timeline.viewport,
            axis: &self.vocal_editor.axis,
        };
        self.overlay_tracks(self.session.document())
            .iter()
            .flat_map(|overlay| {
                let geometry = &geometry;
                overlay
                    .time
                    .placed_notes(overlay.analysis)
                    .map(move |(note, resolved)| {
                        (
                            overlay.id,
                            vocal_editor_view::note_body_rect(
                                geometry,
                                &overlay.time,
                                note,
                                resolved.span,
                            ),
                        )
                    })
            })
            .collect()
    }

    /// 選んでいるトラックが版から消えていたら (削除、Undo/Redo) 選択を外す。 続けて、選んでいる音符を改める
    /// (`refresh_note_selection`)。 歌ってみたボーカルが 1 本もなければ、ボーカル編集の縦の表示位置を、次に音符が
    /// 表示されたときに合わせ直す状態にする (`note_no_vocal`。 お手本の音符がその時点で出ていれば、お手本には合わせ直さない)。
    /// あれば、あったことを知らせる (`note_vocal`)。 描画の初めと、元に戻す・やり直すとトラックの削除の
    /// 直後に呼ぶので、「ミキサー」のタブを出している間も、1 回の描画の中で 0 本を経て戻った場合も見逃さない。
    /// 歌ってみたボーカルが消える操作を足すときは、その直後にも呼ぶ。
    fn clear_stale_selection(&mut self) {
        let document = self.session.document();
        if vocal_editor_target(None, document).is_none() {
            let reference_shown =
                reference_overlay(&self.session, document, self.vocal_editor.show_reference)
                    .is_some_and(|reference| reference.notes().next().is_some());
            self.vocal_editor.note_no_vocal(reference_shown);
        } else {
            self.vocal_editor.note_vocal();
        }
        if let Some(id) = self.selection.track
            && !self
                .session
                .document()
                .tracks()
                .iter()
                .any(|track| track.id == id)
        {
            self.selection.track = None;
        }
        self.refresh_note_selection();
    }

    /// 右の領域の音符の本体の四角 (画面の座標) を、描く順に返す。 表示対象と、その解析結果とソースがなければ空。
    /// 選ぶ操作の当たり判定と範囲の交差に使う。 右の領域は前のフレームで置いたもの。
    fn note_body_rects(&self) -> (Option<TrackId>, Vec<(vox_core::NoteId, Rect)>) {
        let document = self.session.document();
        let Some(area) = self.layout.vocal_editor_area else {
            return (None, Vec::new());
        };
        let Some(target) = vocal_editor_target(self.selection.track, document) else {
            return (None, Vec::new());
        };
        let rects = document
            .tracks()
            .iter()
            .find(|track| track.id == target)
            .and_then(|track| {
                let analysis = track.analysis.as_ref()?;
                let time = self.track_time(track)?;
                let geometry = NoteGeometry {
                    area,
                    time: &self.timeline.viewport,
                    axis: &self.vocal_editor.axis,
                };
                Some(
                    time.placed_notes(analysis)
                        .map(|(note, resolved)| {
                            (
                                note.id,
                                vocal_editor_view::note_body_rect(
                                    &geometry,
                                    &time,
                                    note,
                                    resolved.span,
                                ),
                            )
                        })
                        .collect(),
                )
            })
            .unwrap_or_default();
        (Some(target), rects)
    }

    /// 選んでいる音符を改める。 表示対象 (`vocal_editor_target`) が変わっていたら空にし (起点もなくす)、版が変わって
    /// いたら (`Arc::ptr_eq`。 トランザクションの仮の版を含む)、表示対象のトラックにない識別子を外す
    /// (起点がなくなっていれば起点もなくす)。 どちらも変わっていなければ何もしない。
    fn refresh_note_selection(&mut self) {
        let document = Arc::clone(self.session.document());
        let target = vocal_editor_target(self.selection.track, &document);
        let unchanged_version = self
            .note_selection_document
            .as_ref()
            .is_some_and(|seen| Arc::ptr_eq(seen, &document));
        if unchanged_version && target == self.selection.notes.target() {
            return;
        }
        self.selection.notes.refresh(&document, target);
        self.note_selection_document = Some(document);
    }

    /// 表示対象のトラックが、音符を 1 つ以上持つか (今の版 = トランザクションの最中は仮の版で見る)。
    /// 「すべての音符を選択」を有効にする条件。 実行する `select_all_notes` と Ctrl+A の判定も同じ版を読む。
    pub(crate) fn target_has_notes(&self) -> bool {
        has_notes(self.target_analysis())
    }

    /// 表示対象のトラックの解析結果 (今の版)。 表示対象がないか、解析結果がなければ `None`。
    fn target_analysis(&self) -> Option<&VocalAnalysis> {
        let document = self.session.document();
        vocal_editor_target(self.selection.track, document)
            .and_then(|target| document.tracks().iter().find(|track| track.id == target))
            .and_then(|track| track.analysis.as_ref())
    }

    /// 「発音位置を直す」を選べるか。 表示対象に音符が 1 つ以上あり、解析のフレームの値があるとき真 (今の版で見る)。
    fn onset_edit_available(&self) -> bool {
        self.target_has_notes()
            && self
                .target_analysis()
                .is_some_and(|analysis| self.session.analysis_frames(&analysis.frames).is_some())
    }

    /// 「発音位置を直す」が効いているか。 ON で、かつ選べるとき真。 選べない間も `edit_onsets` の値は変えない。
    /// 縦線の表示と、ポインターと操作は、すべてこれで決める。
    fn onset_edit_active(&self) -> bool {
        self.vocal_editor.edit_onsets && self.onset_edit_available()
    }

    /// 表示対象のトラックの音符をすべて (無音化したものを含めて) 選ぶ。 起点は変えない。 表示対象がなければ何もしない。
    /// Ctrl+A と「編集」メニューの「すべての音符を選択」が呼ぶ。 ドキュメントは変えず、履歴を積まない。
    fn select_all_notes(&mut self) {
        let document = Arc::clone(self.session.document());
        if let Some(target) = vocal_editor_target(self.selection.track, &document) {
            self.selection.notes.select_all(target, &document);
        }
    }

    /// 音符の選択を解除する (起点もなくす)。 Esc が呼ぶ。
    fn clear_note_selection(&mut self) {
        self.selection.notes.clear();
    }

    /// テストが、画面の操作を通さずに表示開始時刻を置く。
    #[cfg(test)]
    pub fn set_view_start(&mut self, start_sec: Seconds) {
        self.timeline.viewport.start_sec = start_sec;
    }

    #[cfg(test)]
    pub fn session(&self) -> &Session {
        &self.session
    }

    #[cfg(test)]
    pub fn license_window(&self) -> &LicenseWindow {
        &self.license_window
    }

    /// 終了の途中か。
    #[cfg(test)]
    pub fn shutting_down_for_test(&self) -> bool {
        self.shutting_down()
    }

    /// テストが、セッションの出来事を直接渡す (ファイル操作の偽の実装では起こせない原因を確かめる)。
    #[cfg(test)]
    pub fn handle_event_for_test(&mut self, ctx: &egui::Context, event: SessionEvent) {
        self.on_project_event(event, Env { ctx, frame: None });
    }

    /// テストが、トラック `index` が分離を待っているかを確かめる。
    #[cfg(test)]
    pub fn waits_for_model_for_test(&self, index: usize) -> bool {
        self.session
            .document()
            .tracks()
            .get(index)
            .is_some_and(|track| self.waits_for_model(track))
    }

    /// テストが、`track` が読み込みで加わったとして扱う (閉じる途中の追加は、画面の操作では起こせない)。
    #[cfg(test)]
    pub fn separate_loaded_track_for_test(&mut self, track: TrackId) {
        self.separate_loaded_track(track);
    }

    /// テストが、画面の操作を通さずにセッションを操作する (偽のデバイスの待ちなど)。
    #[cfg(test)]
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    #[cfg(test)]
    pub fn viewport(&self) -> crate::time_axis::TimeAxis {
        self.timeline.viewport
    }

    /// テストが、画面の操作を通さずにトラックの縦のスクロール量を置く (次の描画で上限に収める)。
    #[cfg(test)]
    pub fn set_vertical_scroll_for_test(&mut self, scroll: f64) {
        self.timeline.lane_axis.vertical_scroll = scroll;
    }

    /// テストが、画面の操作を通さずにトラックの縮小と展開を切り替える。
    #[cfg(test)]
    pub fn toggle_collapsed_for_test(&mut self, id: TrackId) {
        self.timeline.toggle_collapsed(id);
    }

    #[cfg(test)]
    pub fn vertical_scroll(&self) -> f64 {
        self.timeline.lane_axis.vertical_scroll
    }

    #[cfg(test)]
    pub fn timeline_width(&self) -> f64 {
        self.timeline.viewport.width_px
    }

    #[cfg(test)]
    pub fn lanes_view_height(&self) -> f64 {
        self.timeline.lane_axis.view_height
    }

    /// トラック一覧の幅 (px)。 隠しているときは 0。
    #[cfg(test)]
    pub fn track_list_width(&self) -> f64 {
        if self.track_list_toggle.visible {
            f64::from(self.track_list_width.width())
        } else {
            0.0
        }
    }

    /// 直近の描画で要求した再描画の間隔。 要求していなければ `None`。
    #[cfg(test)]
    pub fn requested_repaint_after(&self) -> Option<Duration> {
        self.repaint_after
    }

    #[cfg(test)]
    pub fn playhead(&self) -> Seconds {
        self.timeline.playhead
    }

    #[cfg(test)]
    pub fn selection(&self) -> Option<(Seconds, Seconds)> {
        self.selection
            .time
            .map(|selection| (selection.start_sec, selection.end_sec))
    }

    /// テストが、画面の操作を通さずに範囲選択を置く (`Session` の範囲選択にも同じ値を入れる)。
    #[cfg(test)]
    pub fn put_selection_for_test(&mut self, start_sec: Seconds, end_sec: Seconds) {
        self.selection.time = Some(crate::interaction::TimeSelection { start_sec, end_sec });
        self.session.set_selection(Some((start_sec, end_sec)));
    }

    /// ボーカル編集の UI 状態。
    #[cfg(test)]
    pub fn vocal_editor(&self) -> &VocalEditorState {
        &self.vocal_editor
    }

    /// テストが、画面の操作を通さずにボーカル編集の縦の表示位置などを置く。
    #[cfg(test)]
    pub fn vocal_editor_mut(&mut self) -> &mut VocalEditorState {
        &mut self.vocal_editor
    }

    #[cfg(test)]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    #[cfg(test)]
    pub fn error_messages(&self) -> &[String] {
        self.errors.messages()
    }

    /// 選んでいるトラック。
    #[cfg(test)]
    pub fn selected_track(&self) -> Option<TrackId> {
        self.selection.track
    }

    /// テストが、ポインターを使わずに (左ボタンを押したまま) 選んでいるトラックを替える。
    #[cfg(test)]
    pub fn select_track_for_test(&mut self, id: TrackId) {
        self.selection.track = Some(id);
    }

    /// 選んでいるトラック、時間の範囲、選んでいる音符。
    #[cfg(test)]
    pub fn selection_state(&self) -> &SelectionState {
        &self.selection
    }

    /// テストが、画面の操作を通さずに選んでいる音符を置く。
    #[cfg(test)]
    pub fn note_selection_mut(&mut self) -> &mut crate::selection::NoteSelection {
        &mut self.selection.notes
    }

    /// トラック一覧で、そのトラックの行の背景を強調表示しているか。
    #[cfg(test)]
    pub fn track_row_highlighted(&self, id: TrackId) -> bool {
        self.layout
            .track_rows
            .iter()
            .any(|(row, highlighted)| *row == id && *highlighted)
    }

    /// 音量のスライダーの、値が動く範囲の左端と右端の x。
    #[cfg(test)]
    pub fn volume_slider_range(&self) -> (f32, f32) {
        self.layout
            .volume_slider
            .map_or((0.0, 0.0), |slider| (slider.x0, slider.x1))
    }

    /// パンのスライダーの、値が動く範囲の左端と右端の x。
    #[cfg(test)]
    pub fn pan_slider_range(&self) -> (f32, f32) {
        self.layout
            .pan_slider
            .map_or((0.0, 0.0), |slider| (slider.x0, slider.x1))
    }

    /// 右ペインの表示。
    #[cfg(test)]
    pub fn side_pane_mode(&self) -> SidePaneMode {
        self.side_pane_mode
    }

    /// ① の手順 3 で選んでいる補正の強さ。
    #[cfg(test)]
    pub fn correction_strength(&self) -> CorrectionStrength {
        self.correction_strength
    }

    /// ① の手順 3 で選んでいるタイミングの強さ。
    #[cfg(test)]
    pub fn timing_strength(&self) -> TimingStrength {
        self.timing_strength
    }

    /// 自動補正の細かさを、画面の部品を通さずに置く (部品は「詳細」にあり、ガイドを出したまま変えるテストが使う)。
    #[cfg(test)]
    pub fn set_correction_resolution_for_test(&mut self, resolution: BeatResolution) {
        self.correction_resolution = resolution;
    }

    /// ①-3 のタイミングの強さと「詳細」のタイミングの強さを、画面の部品を通さずに置く (復旧の提案のダイアログの表示中は
    /// 部品を操作できないため)。
    #[cfg(test)]
    pub fn set_timing_strengths_for_test(&mut self, strength: TimingStrength, percent: u8) {
        self.timing_strength = strength;
        self.timing_percent = percent;
    }

    /// ①-3 の補正の強さを、画面の部品を通さずに置く (復旧の提案のダイアログの表示中は部品を操作できないため)。
    #[cfg(test)]
    pub fn set_correction_strength_for_test(&mut self, strength: CorrectionStrength) {
        self.correction_strength = strength;
    }

    /// `すべての音符` の上書きを、確認の画面を通さずに実行する (両方の強さが `しない` のときは、画面からは押せないため)。
    #[cfg(test)]
    pub fn overwrite_all_notes_for_test(&mut self) {
        self.overwrite_manual_edits(ManualOverwriteTarget::AllNotes);
    }

    /// 線とずれたかを判定した回数。
    #[cfg(test)]
    pub fn timing_off_checks(&self) -> usize {
        self.timing_off_memo.checks()
    }

    /// 「詳細」の補正率のスライダーの値 (%)。
    #[cfg(test)]
    pub fn correction_percent(&self) -> u8 {
        self.correction_percent
    }

    /// 「詳細」のタイミングの強さのスライダーの値 (%)。
    #[cfg(test)]
    pub fn timing_percent(&self) -> u8 {
        self.timing_percent
    }

    /// 自動補正の細かさ。
    #[cfg(test)]
    pub fn correction_resolution(&self) -> BeatResolution {
        self.correction_resolution
    }

    /// 結果の文を、`run_correction` を通さずに置く。
    #[cfg(test)]
    pub fn set_correction_result_for_test(&mut self, result: Option<CorrectionResult>) {
        self.correction_result = result;
    }

    /// 結果の文と直し方の文 (改行でつなぐ)。 出していなければ `None`。
    #[cfg(test)]
    pub fn correction_result_text(&self) -> Option<String> {
        self.correction_result.as_ref().map(|result| {
            result
                .summary()
                .into_iter()
                .chain(result.fixes().iter().cloned())
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// 結果の文のホバー。 出していないか、ホバーがなければ `None`。
    #[cfg(test)]
    pub fn correction_result_hint(&self) -> Option<String> {
        self.correction_result
            .as_ref()
            .and_then(CorrectionResult::kept_hint)
    }

    /// ガイドで開いている段階。
    #[cfg(test)]
    pub fn guide_stage(&self) -> GuideStage {
        self.guide_stage
    }

    /// 右ペインの幅 (px)。 隠しているときは 0。
    #[cfg(test)]
    pub fn side_pane_width(&self) -> f64 {
        if self.side_pane_toggle.visible {
            f64::from(self.side_pane_width.width())
        } else {
            0.0
        }
    }

    /// 2 つのペインの幅を与える (境界を操作できない、ダイアログの表示中の準備に使う)。
    #[cfg(test)]
    pub fn set_pane_widths(&mut self, track_list: f32, side_pane: f32) {
        self.track_list_width.set_width(track_list);
        self.side_pane_width.set_width(side_pane);
    }

    /// テストが、ウィンドウなしでウィンドウの写しを取る。
    #[cfg(test)]
    pub fn window_memory_mut(&mut self) -> &mut WindowMemory {
        &mut self.window_memory
    }

    /// 下段で選んでいるタブ。
    #[cfg(test)]
    pub fn lower_tab(&self) -> LowerTab {
        self.lower_tab
    }

    /// 下段の高さ (px。 タブの見出しを含む)。 直近の描画で置いた下段の高さ。
    #[cfg(test)]
    pub fn lower_height(&self) -> f32 {
        self.layout.lower.map_or(0.0, |lower| lower.height())
    }

    /// 上段の元の高さ。 まだ決まっていなければ `None`。
    #[cfg(test)]
    pub fn preferred_upper_height(&self) -> Option<f32> {
        self.upper_height.preferred()
    }

    /// 上段の元の高さを与える。
    #[cfg(test)]
    pub fn set_preferred_upper_height(&mut self, height: f32) {
        self.upper_height.set_preferred(height);
    }

    /// 横スクロールバーのつまみの (左端の x, 長さ)。
    #[cfg(test)]
    pub fn scrollbar_thumb(&self) -> (f64, f64) {
        self.timeline.viewport.thumb(self.project_len_sec())
    }
}

impl eframe::App for VoxApp {
    /// 描画の前に、出来事の処理・自動保存の判定・終了の処理をする。 ウィンドウが最小化されて `ui` が呼ばれない間も、
    /// 次の描画の要求で呼ばれる。
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // 窓を動かしただけでは、描画が起きず、この `logic` も呼ばれない。 停止中も `IDLE_REPAINT_INTERVAL` (250 ms) ごとに
        // 呼ばれるので、そのときに写しを取る
        if let Some(window) = frame.winit_window() {
            self.window_memory.observe_window(window);
        }
        self.logic_pass(ctx, Some(frame));
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.draw(ui, Some(frame));
    }

    /// 終了するとき。 閉じる要求を経ない終了でも、実行中のジョブをキャンセルして一時ファイルを消し、自動保存の
    /// セッションのフォルダを片付ける (閉じる要求を経ていれば、済んでいる)。
    fn on_exit(&mut self) {
        self.finish_shutdown();
    }

    /// 配置の記憶を書く。 eframe が `window` を書いた後、ファイルへの書き込みの前に呼ばれる。 終了の途中は、値が
    /// 前の保存と同じでも書く (アプリを 2 つ開いていたとき、後に終了した方の配置を残す)。
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        layout_memory::save(
            storage,
            self.window_memory.latest(),
            self.pane_sizes(),
            self.shutting_down(),
        );
    }

    /// egui の状態 (浮いたウィンドウの位置、スクロールなど) は覚えない
    fn persist_egui_memory(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use vox_core::Session;

    use super::*;
    use crate::app_tests::FakeOs;
    use crate::file_dialog::FileDialog;

    struct NoDialog;

    impl FileDialog for NoDialog {
        fn pick_audio(&mut self, _title: &str) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_save_project(&mut self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_project_folder(&mut self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_export_file(&mut self, _default_name: &str) -> Option<std::path::PathBuf> {
            None
        }
    }

    #[test]
    fn g1_app_renders_three_frames() {
        let dir = std::env::temp_dir().join(format!("utattemix-g1-{}", std::process::id()));
        // 偽のデバイスと一時フォルダの設定で動かす (実デバイスと利用者の設定には触れない)
        let config = vox_core::SessionConfig {
            cache_dir: dir.clone(),
            output: std::sync::Arc::new(vox_core::FakeOutput::new(vec![vox_core::fake_device(
                "Speakers (Test)",
                true,
            )])),
            settings_dir: dir.join("settings"),
            models_dir: dir.join("models"),
            model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
            auto_analyze: false,
            ..Default::default()
        };
        let mut app = VoxApp::with_parts(Session::new(config), Box::new(NoDialog))
            .with_os_features(Box::new(FakeOs::default()));
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 600.0))
            .allow_missing_glyphs()
            .build_ui(|ui| app.show(ui, None));
        harness.run_steps(3);
        let used = harness.ctx.globally_used_rect();
        assert_eq!(used.size(), egui::vec2(800.0, 600.0));
        let _ = std::fs::remove_dir_all(dir);
    }
}
