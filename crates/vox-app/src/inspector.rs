//! インスペクター。 トラック一覧で選んだトラックの設定を表示・編集するパネル。

use std::sync::Arc;

use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::{
    self, Align, Color32, EventFilter, Id, Layout, Pos2, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, WidgetInfo, vec2,
};
use vox_core::{
    Command, FrameOffset, PAN_MAX, PAN_MIN, Session, Source, SourceHash, Track, TrackId, TrackRole,
    VOLUME_DB_MAX, VOLUME_DB_MIN,
};

use crate::edit_tool::{CancelKind, EditTool, ToolEvent, ToolMachine};
use crate::interaction::DRAG_THRESHOLD_PX;
use crate::messages::NO_TRACK_SELECTED;
use crate::number_input::{
    clamp_to_samples, format_millis, format_pan, format_volume, millis_to_samples_clamped,
    parse_number,
};
use crate::{theme, toolbar};

/// 文字列の入力欄。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Volume,
    FadeIn,
    FadeOut,
    OffsetMillis,
    OffsetSamples,
}

/// 入力欄に、フォーカスを得たときに出す表示。
pub fn display_text(field: Field, track: &Track, source: &Source) -> String {
    let rate = source.sample_rate;
    match field {
        Field::Name => track.name.clone(),
        Field::Volume => format_volume(track.volume_db),
        Field::FadeIn => format_millis(saturating_i64(track.fade_in.0), rate),
        Field::FadeOut => format_millis(saturating_i64(track.fade_out.0), rate),
        Field::OffsetMillis => format_millis(track.offset.0, rate),
        Field::OffsetSamples => track.offset.0.to_string(),
    }
}

/// 入力欄の文字列 `text` を、`track` へのコマンドにする。 数として読めなければ `None`。
/// 範囲の外の値は、`f64` のまま範囲の端にしてから整数にする (有限の値だけを渡す)。
pub fn command_for(field: Field, text: &str, track: &Track, source: &Source) -> Option<Command> {
    let id = track.id;
    let rate = source.sample_rate;
    let fade_max = saturating_i64(source.frames.0);
    let offset_limit = FrameOffset::limit(rate).0;
    match field {
        // 名前は文字列のまま渡す (空の名前は vox-core が拒否する)
        Field::Name => Some(Command::SetName {
            track: id,
            name: text.to_string(),
        }),
        Field::Volume => parse_number(text).map(|value| Command::SetVolume {
            track: id,
            db: value.clamp(VOLUME_DB_MIN, VOLUME_DB_MAX),
        }),
        Field::FadeIn => parse_number(text).map(|value| Command::SetFadeIn {
            track: id,
            samples: millis_to_samples_clamped(value, rate, 0, fade_max),
        }),
        Field::FadeOut => parse_number(text).map(|value| Command::SetFadeOut {
            track: id,
            samples: millis_to_samples_clamped(value, rate, 0, fade_max),
        }),
        Field::OffsetMillis => parse_number(text).map(|value| Command::SetOffset {
            track: id,
            samples: FrameOffset(millis_to_samples_clamped(
                value,
                rate,
                -offset_limit,
                offset_limit,
            )),
        }),
        Field::OffsetSamples => parse_number(text).map(|value| Command::SetOffset {
            track: id,
            samples: FrameOffset(clamp_to_samples(value, -offset_limit, offset_limit)),
        }),
    }
}

/// 入力を確定するときのコマンド。 文字列がフォーカスを得たときの表示 `shown` から変わっていなければ `None`。
pub fn commit_command(
    field: Field,
    shown: &str,
    text: &str,
    track: &Track,
    source: &Source,
) -> Option<Command> {
    if text == shown {
        return None;
    }
    command_for(field, text, track, source)
}

/// `u64` を `i64` にする (大きすぎれば `i64::MAX`)。
fn saturating_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// スライダーの値が動く範囲 `x0`〜`x1` に対する `x` の位置の割合 (0.0〜1.0。 範囲の外は端)。
pub fn slider_ratio(x: f32, x0: f32, x1: f32) -> f64 {
    let width = f64::from(x1) - f64::from(x0);
    if width <= 0.0 {
        return 0.0;
    }
    ((f64::from(x) - f64::from(x0)) / width).clamp(0.0, 1.0)
}

/// 割合 `ratio` (0.0〜1.0) の音量 (dB)。 -60.0 + 66.0 × r。
pub fn volume_at(ratio: f64) -> f64 {
    VOLUME_DB_MIN + (VOLUME_DB_MAX - VOLUME_DB_MIN) * ratio
}

/// 割合 `ratio` (0.0〜1.0) のパン。 -1.0 + 2.0 × r。
pub fn pan_at(ratio: f64) -> f64 {
    PAN_MIN + (PAN_MAX - PAN_MIN) * ratio
}

/// 音量 (dB) の、スライダー上の割合 (`volume_at` の逆)。
pub fn ratio_of_volume(db: f64) -> f64 {
    ((db - VOLUME_DB_MIN) / (VOLUME_DB_MAX - VOLUME_DB_MIN)).clamp(0.0, 1.0)
}

/// パンの、スライダー上の割合 (`pan_at` の逆)。
pub fn ratio_of_pan(pan: f64) -> f64 {
    ((pan - PAN_MIN) / (PAN_MAX - PAN_MIN)).clamp(0.0, 1.0)
}

/// 直近の描画で置いたスライダーの位置。 入力の当たり判定と、テストが読む値に使う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderLayout {
    /// 押す位置の当たり判定の領域。
    pub rect: Rect,
    /// 値が最小になる x (値が動く範囲の左端)。
    pub x0: f32,
    /// 値が最大になる x (値が動く範囲の右端)。
    pub x1: f32,
    /// スライダーのウィジェットの識別子 (押したときにフォーカスを渡す先)。
    pub id: Id,
}

// ---- 画面 ----

const BACKGROUND: Color32 = theme::PANEL_BACKGROUND;
const RAIL: Color32 = Color32::from_gray(90);
const RAIL_FILLED: Color32 = Color32::from_rgb(90, 140, 200);
const KNOB: Color32 = Color32::from_gray(210);
/// パネルの内側の余白 (px)。
const PADDING: f32 = 8.0;
/// スライダーの高さ (px)。
pub(crate) const SLIDER_HEIGHT: f32 = 22.0;
/// スライダーのつまみの半径 (px)。 値が動く範囲は、左右の端からこの分だけ内側。
const KNOB_RADIUS: f32 = 7.0;
/// 数値の入力欄の幅 (px)。
const NUMBER_FIELD_WIDTH: f32 = 72.0;

/// 数値のスライダーの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    Volume,
    Pan,
}

impl SliderKind {
    /// スライダーの x に当たる値のコマンド。
    fn command(self, track: TrackId, x: f32, x0: f32, x1: f32) -> Command {
        let ratio = slider_ratio(x, x0, x1);
        match self {
            SliderKind::Volume => Command::SetVolume {
                track,
                db: volume_at(ratio),
            },
            SliderKind::Pan => Command::SetPan {
                track,
                pan: pan_at(ratio),
            },
        }
    }
}

/// 入力中の欄。 フォーカスを得たときの表示と、そのときに選んでいたトラックを覚える。
#[derive(Debug, Clone)]
struct FieldEdit {
    field: Field,
    track: TrackId,
    /// フォーカスを得たときの表示。
    shown: String,
    /// 欄の今の文字列。
    text: String,
}

/// スライダーを押す操作。 クリックは押した x の値にする 1 つのコマンド、水平に 4 px 以上動かしたドラッグは、
/// トランザクションで動くたびに値を仮の版に反映する。 押すスライダーは、押す前に `arm` で渡す。
pub struct SliderTool {
    kind: SliderKind,
    track: TrackId,
    x0: f32,
    x1: f32,
    /// ドラッグを始めようとしたか (始められなかったときに、動くたびに始め直さない)。
    tried: bool,
}

impl SliderTool {
    fn new() -> Self {
        Self {
            kind: SliderKind::Volume,
            track: TrackId(0),
            x0: 0.0,
            x1: 0.0,
            tried: false,
        }
    }

    /// 次に押すスライダーを渡す (`Press` を渡す前に呼ぶ)。
    fn arm(&mut self, kind: SliderKind, track: TrackId, x0: f32, x1: f32) {
        self.kind = kind;
        self.track = track;
        self.x0 = x0;
        self.x1 = x1;
        self.tried = false;
    }

    /// x の値を表すコマンド。
    fn command_at(&self, x: f32) -> Command {
        self.kind.command(self.track, x, self.x0, self.x1)
    }
}

impl EditTool for SliderTool {
    type Env<'a> = ();

    fn threshold(&self) -> f64 {
        DRAG_THRESHOLD_PX
    }

    /// スライダーは、画面上の x (絶対位置) の差だけで測る。
    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        (f64::from(now.x) - f64::from(press.x)).abs()
    }

    fn uses_transaction(&self) -> bool {
        true
    }

    /// 始めるのは 1 回だけ試す。 押してから動くまでに対象のトラックが消えていたら (Ctrl+Z など)、始めない。
    /// 始められなかったら、そのあとの動きでも始め直さない。
    fn can_begin(&mut self, session: &Session, _env: &()) -> bool {
        if self.tried {
            return false;
        }
        self.tried = true;
        session
            .document()
            .tracks()
            .iter()
            .any(|track| track.id == self.track)
    }

    /// ドラッグ中の x の値を、トランザクションの仮の版に反映する。
    fn on_drag(&mut self, session: &mut Session, _env: &mut (), _press: Pos2, now: Pos2) {
        session.update_transaction(self.command_at(now.x));
    }

    /// クリックは、押した x の値にする 1 つのコマンド。
    fn on_click(&mut self, session: &mut Session, _env: &mut (), press: Pos2) {
        session.apply(self.command_at(press.x));
    }
}

/// インスペクターの UI 状態 (ドキュメントに入れない)。
pub struct InspectorState {
    edit: Option<FieldEdit>,
    slider: ToolMachine<SliderTool>,
    /// 直近の描画で設定を出したトラック。 変わったら、縦のスクロールを上端に戻す。
    shown_track: Option<TrackId>,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            edit: None,
            slider: ToolMachine::new(SliderTool::new()),
            shown_track: None,
        }
    }
}

/// 直近の描画で置いた 2 つのスライダー。
#[derive(Debug, Default, Clone, Copy)]
pub struct SliderLayouts {
    pub volume: Option<SliderLayout>,
    pub pan: Option<SliderLayout>,
    /// 「再リンク」ボタンが押された、参照切れのソース。
    pub relink: Option<SourceHash>,
}

impl InspectorState {
    /// 入力中の欄があれば確定する。 文字列が変わっていなければコマンドにしない。 読めなければ何もしない
    /// (欄の表示は、次の描画でドキュメントの値から作り直す)。
    pub fn commit_pending(&mut self, session: &mut Session) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        let document = Arc::clone(session.document());
        let Some(track) = document
            .tracks()
            .iter()
            .find(|track| track.id == edit.track)
        else {
            return;
        };
        let Some(source) = session.registry().get(&track.source).cloned() else {
            return;
        };
        if let Some(command) = commit_command(edit.field, &edit.shown, &edit.text, track, &source) {
            session.apply(command);
        }
    }

    /// 入力中の欄を、コマンドにせずに捨てる (ドキュメントの差し替えのとき)。
    pub fn discard_edit(&mut self) {
        self.edit = None;
    }

    /// 押している最中のスライダーの操作を取り消す (押していなければ何も起こらない)。 `Commit` はドラッグを
    /// その時点の値で確定し (離すイベントが来ないままドラッグが終わったとき、ウィンドウを閉じるとき)、
    /// `Discard` は確定せずに捨てる (ドキュメントの差し替えのとき)。
    pub fn cancel_slider(&mut self, session: &mut Session, kind: CancelKind) {
        self.slider
            .handle(session, &mut (), ToolEvent::Cancel(kind));
    }

    /// スライダーの上で押した。 押したスライダーがあればその識別子 (フォーカスを渡す先) を返す。
    /// 残っている前の押しは、新しい押しで置き換える (その時点の値で確定する)。
    pub fn press(
        &mut self,
        pos: Pos2,
        sliders: &SliderLayouts,
        selected: Option<TrackId>,
        session: &mut Session,
    ) -> Option<Id> {
        let track = selected?;
        let hit = [
            (SliderKind::Volume, sliders.volume),
            (SliderKind::Pan, sliders.pan),
        ]
        .into_iter()
        .find_map(|(kind, slider)| {
            slider
                .filter(|slider| slider.rect.contains(pos))
                .map(|slider| (kind, slider))
        });
        let (kind, slider) = hit?;
        self.commit_pending(session);
        self.cancel_slider(session, CancelKind::Commit);
        self.slider
            .tool_mut()
            .arm(kind, track, slider.x0, slider.x1);
        self.slider.handle(session, &mut (), ToolEvent::Press(pos));
        Some(slider.id)
    }

    /// 押したまま動いた。 4 px 以上動いたらドラッグとして、トランザクションを始めて値を仮の版に反映する。
    pub fn move_to(&mut self, pos: Pos2, session: &mut Session) {
        self.slider.handle(session, &mut (), ToolEvent::Move(pos));
    }

    /// 離した。 クリックなら押した x の値にする 1 つのコマンド、ドラッグなら離した位置まで動かして
    /// トランザクションを確定する。
    pub fn release(&mut self, pos: Pos2, session: &mut Session) {
        self.slider
            .handle(session, &mut (), ToolEvent::Release(pos));
    }
}

/// 1 フレーム分の、選んだトラックの設定の描画に使う値。
struct Panel<'a> {
    session: &'a mut Session,
    state: &'a mut InspectorState,
    track: Arc<Track>,
    source: Source,
    /// このフレームでフォーカスのある入力欄。
    focused: Option<(Field, TrackId)>,
}

/// インスペクターを `rect` に描く。 `selected` のトラックの設定を表示・編集する。
/// 中身が `rect` に入らなければ縦にスクロールする (ホイールとスクロールバーで動かす。 中身のドラッグでは動かない)。
/// 別のトラックの設定に変わったら、上端に戻す。 描いたスライダーの位置を、`rect` に見えている部分に切って返す。
/// トラックを選んでいなければ文を出し、入力中の欄は確定する。
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    session: &mut Session,
    selected: Option<TrackId>,
    state: &mut InspectorState,
) -> SliderLayouts {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, BACKGROUND);
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt("inspector")
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(6.0, 6.0);

    let document = Arc::clone(session.document());
    let track = selected.and_then(|id| document.tracks().iter().find(|track| track.id == id));
    let source = track.and_then(|track| session.registry().get(&track.source).cloned());
    let (Some(track), Some(source)) = (track, source) else {
        egui::Frame::NONE
            .inner_margin(PADDING)
            .show(&mut child, |ui| ui.label(NO_TRACK_SELECTED));
        state.shown_track = None;
        state.commit_pending(session);
        return SliderLayouts::default();
    };

    // 余白は中身の側に持たせる (中身が入る高さのときの位置を、スクロールしない置き方と同じにする)
    let mut scroll = ScrollArea::vertical()
        .id_salt("inspector_scroll")
        .auto_shrink([false, false])
        .min_scrolled_height(0.0)
        .content_margin(PADDING)
        .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL);
    if state.shown_track.replace(track.id) != Some(track.id) {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    let mut panel = Panel {
        session,
        state,
        track: Arc::clone(track),
        source,
        focused: None,
    };
    let mut sliders = scroll.show(&mut child, |ui| panel.show(ui)).inner;
    // スクロールして隠れた部分は、押す位置の当たり判定にしない (下に重なる「音符」の欄の部品を押せるように)
    for slider in [&mut sliders.volume, &mut sliders.pan]
        .into_iter()
        .flatten()
    {
        slider.rect = slider.rect.intersect(rect);
    }
    // フォーカスが入力中の欄から外れていたら (Enter、ほかの場所のクリックなど) 確定する
    let editing_focused = panel
        .state
        .edit
        .as_ref()
        .is_some_and(|edit| panel.focused == Some((edit.field, edit.track)));
    if !editing_focused {
        panel.state.commit_pending(panel.session);
    }
    sliders
}

impl Panel<'_> {
    fn show(&mut self, ui: &mut Ui) -> SliderLayouts {
        let width = ui.available_width();
        let id = self.track.id;

        let label = ui.label("名前");
        self.text_field(ui, Field::Name, label.id, width);

        // 参照切れのソースのトラックには「再リンク」ボタンを出す。 同じソースの再リンクの最中は押せない
        let mut relink = None;
        if self.session.missing_source(&self.track.source).is_some() {
            let running = self.session.relink_running(&self.track.source);
            if ui
                .add_enabled(!running, egui::Button::new("再リンク"))
                .clicked()
            {
                relink = Some(self.track.source);
            }
        }

        let label = ui.label("音量");
        let mut sliders = SliderLayouts::default();
        ui.horizontal(|ui| {
            let slider_width = (width - NUMBER_FIELD_WIDTH - 40.0).max(40.0);
            sliders.volume = Some(draw_slider(
                ui,
                slider_width,
                ratio_of_volume(self.track.volume_db),
                self.track.volume_db,
                "音量スライダー",
                false,
            ));
            self.text_field(ui, Field::Volume, label.id, NUMBER_FIELD_WIDTH);
            ui.label("dB");
        });

        ui.label("パン");
        ui.horizontal(|ui| {
            let slider_width = (width - 48.0).max(40.0);
            sliders.pan = Some(draw_slider(
                ui,
                slider_width,
                ratio_of_pan(self.track.pan),
                self.track.pan,
                "パンスライダー",
                true,
            ));
            ui.label(format_pan(self.track.pan));
        });

        let label = ui.label("フェードイン");
        ui.horizontal(|ui| {
            self.text_field(ui, Field::FadeIn, label.id, NUMBER_FIELD_WIDTH);
            ui.label("ms");
        });
        let label = ui.label("フェードアウト");
        ui.horizontal(|ui| {
            self.text_field(ui, Field::FadeOut, label.id, NUMBER_FIELD_WIDTH);
            ui.label("ms");
        });

        ui.horizontal_wrapped(|ui| {
            let mut mute = self.track.mute;
            if theme::checkbox(ui, &mut mute, "ミュート", true).clicked() {
                self.apply(Command::SetMute {
                    track: id,
                    on: mute,
                });
            }
            let mut solo = self.track.solo;
            if theme::checkbox(ui, &mut solo, "ソロ", true).clicked() {
                self.apply(Command::SetSolo {
                    track: id,
                    on: solo,
                });
            }
            let mut visible = self.track.visible;
            if theme::checkbox(ui, &mut visible, "表示", true).clicked() {
                self.apply(Command::SetVisible { track: id, visible });
            }
        });

        // 歌ってみたボーカルには、トラックのキーの選択を出す
        if self.track.role == TrackRole::CoverVocal {
            // 選択の識別子は、ツールバー・ガイドの選択と重ならず、トラックごとに分かれる
            ui.push_id(id.0, |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label("キー");
                    if let Some(key) = toolbar::track_key_select(ui, self.track.key, label.id) {
                        self.apply(Command::SetTrackKey { track: id, key });
                    }
                });
            });
        }

        let label = ui.label("開始位置");
        ui.horizontal(|ui| {
            self.text_field(ui, Field::OffsetMillis, label.id, NUMBER_FIELD_WIDTH);
            ui.label("ms");
        });
        ui.horizontal(|ui| {
            let label = ui.label("サンプル数");
            self.text_field(
                ui,
                Field::OffsetSamples,
                label.id,
                NUMBER_FIELD_WIDTH + 24.0,
            );
        });
        sliders.relink = relink;
        sliders
    }

    /// 入力中の欄を先に確定してから、コマンドを適用する。
    fn apply(&mut self, command: Command) {
        self.state.commit_pending(self.session);
        self.session.apply(command);
    }

    /// 文字列の入力欄 1 つ。 入力中でなければ、ドキュメントの値から作った表示を出す。
    /// フォーカスを得たときの表示と、そのときに選んでいたトラックを覚える。
    fn text_field(&mut self, ui: &mut Ui, field: Field, label: Id, width: f32) {
        let track_id = self.track.id;
        let display = display_text(field, &self.track, &self.source);
        let editing = self
            .state
            .edit
            .as_ref()
            .filter(|edit| edit.field == field && edit.track == track_id);
        let mine = editing.is_some();
        let mut text = editing.map_or_else(|| display.clone(), |edit| edit.text.clone());
        let id = Id::unique(("inspector_field", field, track_id.0));
        let response = ui
            .add(theme::text_field(&mut text).id(id).desired_width(width))
            .labelled_by(label);
        let focused = response.has_focus();
        if focused {
            self.focused = Some((field, track_id));
        }
        if !(focused || response.lost_focus()) {
            return;
        }
        if mine {
            if let Some(edit) = &mut self.state.edit {
                edit.text = text;
            }
        } else if focused {
            // 別の欄が入力中だったら、先に確定する。 その確定でこの欄の値が変わっていれば、表示を合わせる
            self.state.commit_pending(self.session);
            let fresh = self.fresh_display(field, &display);
            let text = if text == display { fresh.clone() } else { text };
            self.state.edit = Some(FieldEdit {
                field,
                track: track_id,
                shown: fresh,
                text,
            });
        }
    }

    /// ドキュメントの今の値から作った、欄の表示。 トラックが見つからなければ `fallback`。
    fn fresh_display(&self, field: Field, fallback: &str) -> String {
        let document = self.session.document();
        let Some(track) = document.tracks().iter().find(|t| t.id == self.track.id) else {
            return fallback.to_string();
        };
        display_text(field, track, &self.source)
    }
}

/// 横向きのスライダーを描く。 左端が最小、右端が最大。 描いた位置を返す。
/// 値の割り当ては呼び出し側が決める (音量・パンは x に対して線形。 「音符」の欄のスライダーは、100% の位置だけ物理画素に合わせる)。 クリックとドラッグは `InspectorState` が、押したイベントから扱う
/// (「音符」の欄のスライダーは `scale_slider::NoteScaleTool`)。
pub(crate) fn draw_slider(
    ui: &mut Ui,
    width: f32,
    ratio: f64,
    value: f64,
    accessible_label: &str,
    with_center_mark: bool,
) -> SliderLayout {
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, SLIDER_HEIGHT), Sense::click_and_drag());
    let x0 = rect.left() + KNOB_RADIUS;
    let x1 = rect.right() - KNOB_RADIUS;
    let y = rect.center().y;
    let knob_x = x0 + (x1 - x0) * ratio as f32;
    let painter = ui.painter().with_clip_rect(rect);
    painter.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(3.0, RAIL));
    painter.line_segment(
        [Pos2::new(x0, y), Pos2::new(knob_x, y)],
        Stroke::new(3.0, RAIL_FILLED),
    );
    if with_center_mark {
        let center = (x0 + x1) / 2.0;
        painter.line_segment(
            [Pos2::new(center, y - 6.0), Pos2::new(center, y + 6.0)],
            Stroke::new(1.0, RAIL),
        );
    }
    painter.circle_filled(Pos2::new(knob_x, y), KNOB_RADIUS, KNOB);
    // キー操作では値を変えない。 読み上げのためだけにスライダーの情報を付ける
    response.widget_info(|| WidgetInfo::slider(true, value, accessible_label));
    if response.has_focus() {
        // 矢印キーでフォーカスを隣の欄へ移さない (スライダーは、キー操作では値を変えない)
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..EventFilter::default()
                },
            );
        });
    }
    SliderLayout {
        rect,
        x0,
        x1,
        id: response.id,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use vox_core::{FrameCount, SourceHash, TrackId, TrackKey, TrackRole};

    use super::*;

    const T1: TrackId = TrackId(1);

    fn track() -> Track {
        Track {
            id: T1,
            role: TrackRole::CoverVocal,
            source: SourceHash([1; 32]),
            name: "sine".to_string(),
            volume_db: -6.0,
            pan: 0.0,
            fade_in: FrameCount(0),
            fade_out: FrameCount(0),
            mute: false,
            solo: false,
            visible: true,
            offset: FrameOffset(0),
            offset_by_hand: false,
            key: TrackKey::default(),
            analysis: None,
        }
    }

    fn source(sample_rate: u32, frames: u64) -> Source {
        Source {
            hash: SourceHash([1; 32]),
            path: PathBuf::from("sine.wav"),
            sample_rate,
            channels: 1,
            frames: FrameCount(frames),
        }
    }

    /// `command_for` の結果 (`None` ならアサーションで落とす)。
    fn command(field: Field, text: &str, rate: u32, frames: u64) -> Command {
        let result = command_for(field, text, &track(), &source(rate, frames));
        assert!(
            result.is_some(),
            "{field:?} に {text:?} を入れるとコマンドになる"
        );
        result.unwrap_or(Command::SetMute {
            track: T1,
            on: false,
        })
    }

    // ---- スライダーの値 (U11) ----

    #[test]
    fn the_ratio_is_zero_at_the_left_end_and_one_at_the_right_end() {
        assert_eq!(slider_ratio(100.0, 100.0, 200.0), 0.0);
        assert_eq!(slider_ratio(200.0, 100.0, 200.0), 1.0);
        assert_eq!(slider_ratio(150.0, 100.0, 200.0), 0.5);
        assert_eq!(slider_ratio(125.0, 100.0, 200.0), 0.25);
    }

    #[test]
    fn the_ratio_is_clamped_just_outside_the_range() {
        assert_eq!(slider_ratio(99.0, 100.0, 200.0), 0.0);
        assert_eq!(slider_ratio(201.0, 100.0, 200.0), 1.0);
        assert_eq!(slider_ratio(-1000.0, 100.0, 200.0), 0.0);
        assert_eq!(slider_ratio(1000.0, 100.0, 200.0), 1.0);
    }

    #[test]
    fn the_volume_is_linear_in_the_ratio_from_minus_60_to_6() {
        assert_eq!(volume_at(0.0), -60.0);
        assert_eq!(volume_at(1.0), 6.0);
        assert_eq!(volume_at(0.5), -27.0);
        assert_eq!(volume_at(0.25), -43.5);
    }

    #[test]
    fn the_pan_is_linear_in_the_ratio_from_minus_1_to_1() {
        assert_eq!(pan_at(0.0), -1.0);
        assert_eq!(pan_at(1.0), 1.0);
        assert_eq!(pan_at(0.5), 0.0);
        assert_eq!(pan_at(0.25), -0.5);
    }

    #[test]
    fn the_inverse_ratios_return_the_end_points() {
        assert_eq!(ratio_of_volume(-60.0), 0.0);
        assert_eq!(ratio_of_volume(6.0), 1.0);
        assert_eq!(ratio_of_volume(-27.0), 0.5);
        assert_eq!(ratio_of_pan(-1.0), 0.0);
        assert_eq!(ratio_of_pan(1.0), 1.0);
        assert_eq!(ratio_of_pan(-0.5), 0.25);
    }

    // ---- 入力欄の表示 (U9、U10) ----

    #[test]
    fn display_of_each_field() {
        let mut track = track();
        track.fade_in = FrameCount(4);
        track.fade_out = FrameCount(8);
        track.offset = FrameOffset(-441);
        let source = source(8000, 10);
        assert_eq!(display_text(Field::Name, &track, &source), "sine");
        assert_eq!(display_text(Field::Volume, &track, &source), "-6.0");
        assert_eq!(display_text(Field::FadeIn, &track, &source), "0.500");
        assert_eq!(display_text(Field::FadeOut, &track, &source), "1.000");
        assert_eq!(
            display_text(Field::OffsetMillis, &track, &source),
            "-55.125"
        );
        assert_eq!(display_text(Field::OffsetSamples, &track, &source), "-441");
    }

    // ---- 入力欄の文字列からコマンド (O1、O3、G6、H15) ----

    #[test]
    fn a_name_is_passed_on_as_it_is() {
        assert_eq!(
            command(Field::Name, "a", 48000, 100),
            Command::SetName {
                track: T1,
                name: "a".to_string()
            }
        );
    }

    #[test]
    fn a_volume_in_range_and_just_outside() {
        assert_eq!(
            command(Field::Volume, "-6.1", 48000, 100),
            Command::SetVolume {
                track: T1,
                db: -6.1
            }
        );
        assert_eq!(
            command(Field::Volume, "6", 48000, 100),
            Command::SetVolume { track: T1, db: 6.0 }
        );
        assert_eq!(
            command(Field::Volume, "6.1", 48000, 100),
            Command::SetVolume { track: T1, db: 6.0 }
        );
        assert_eq!(
            command(Field::Volume, "-60", 48000, 100),
            Command::SetVolume {
                track: T1,
                db: -60.0
            }
        );
        assert_eq!(
            command(Field::Volume, "-60.1", 48000, 100),
            Command::SetVolume {
                track: T1,
                db: -60.0
            }
        );
    }

    #[test]
    fn an_infinite_volume_becomes_a_finite_end_of_the_range() {
        let long = format!("1{}", "0".repeat(400));
        assert_eq!(
            command(Field::Volume, &long, 48000, 100),
            Command::SetVolume { track: T1, db: 6.0 }
        );
        let negative = format!("-1{}", "0".repeat(400));
        assert_eq!(
            command(Field::Volume, &negative, 48000, 100),
            Command::SetVolume {
                track: T1,
                db: -60.0
            }
        );
    }

    #[test]
    fn a_volume_that_cannot_be_read_is_not_a_command() {
        for text in ["abc", "1e3", "１０", "1,000", "NaN", "inf", "-Infinity", ""] {
            assert_eq!(
                command_for(Field::Volume, text, &track(), &source(48000, 100)),
                None,
                "{text:?}"
            );
        }
    }

    #[test]
    fn fade_milliseconds_become_samples_within_the_track_length() {
        // 8000 Hz、10 サンプル
        let cases = [
            ("0.0625", 1),
            ("0.06", 0),
            ("1.25", 10),
            ("1.375", 10),
            ("2.0", 10),
            ("-0.125", 0),
        ];
        for (text, samples) in cases {
            assert_eq!(
                command(Field::FadeIn, text, 8000, 10),
                Command::SetFadeIn { track: T1, samples },
                "{text}"
            );
            assert_eq!(
                command(Field::FadeOut, text, 8000, 10),
                Command::SetFadeOut { track: T1, samples },
                "{text}"
            );
        }
    }

    #[test]
    fn offset_milliseconds_become_samples_within_the_limit() {
        // 44100 Hz: 上限は 3600 秒 × 44100 = 158760000
        assert_eq!(
            command(Field::OffsetMillis, "10.000", 44100, 100),
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(441)
            }
        );
        assert_eq!(
            command(Field::OffsetMillis, "-10.000", 44100, 100),
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(-441)
            }
        );
        let huge = format!("1{}", "0".repeat(305));
        assert_eq!(
            command(Field::OffsetMillis, &huge, 44100, 100),
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(158_760_000)
            }
        );
        let negative = format!("-{}", "9".repeat(400));
        assert_eq!(
            command(Field::OffsetMillis, &negative, 44100, 100),
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(-158_760_000)
            }
        );
    }

    #[test]
    fn offset_samples_are_rounded_and_limited() {
        let cases = [
            ("441.5", 442),
            ("441.4", 441),
            ("-441.5", -442),
            ("99999999999999999999999", 158_760_000),
            ("158760000", 158_760_000),
            ("158760001", 158_760_000),
            ("-158760000", -158_760_000),
            ("-158760001", -158_760_000),
        ];
        for (text, samples) in cases {
            assert_eq!(
                command(Field::OffsetSamples, text, 44100, 100),
                Command::SetOffset {
                    track: T1,
                    samples: FrameOffset(samples),
                },
                "{text}"
            );
        }
    }

    // ---- 確定: 変わっていない文字列はコマンドにしない (H14) ----

    #[test]
    fn an_unchanged_text_is_not_committed() {
        let source = source(48000, 100);
        assert_eq!(
            commit_command(Field::Volume, "-6.0", "-6.0", &track(), &source),
            None
        );
    }

    #[test]
    fn a_changed_text_is_committed_even_when_it_reads_as_the_same_value() {
        // ` -6 ` は表示 `-6.0` と文字列が違うため確定する (コマンドにする。 値が同じなら vox-core が積まない)
        let source = source(48000, 100);
        assert_eq!(
            commit_command(Field::Volume, "-6.0", " -6 ", &track(), &source),
            Some(Command::SetVolume {
                track: T1,
                db: -6.0
            })
        );
    }

    #[test]
    fn a_text_that_cannot_be_read_is_not_committed() {
        let source = source(48000, 100);
        assert_eq!(
            commit_command(Field::Volume, "-6.0", "abc", &track(), &source),
            None
        );
    }
}
