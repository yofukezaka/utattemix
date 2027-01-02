//! ボーカル編集の描画 (音高の目盛り、音高のドラッグ中の鍵盤の枠、段の背景、無声区間、お手本の音符、ほかの歌ってみたボーカルの
//! 半透明の音符、音符、手で直した線、目標の高さに合った音符のチェック、ピッチカーブ、再生位置、範囲のドラッグの四角、下端の声の大きさのグラフの欄) と、
//! 音符へのホバーの文。
//!
//! 横軸は `TimeAxis` (タイムラインと共有)、縦軸は `PitchAxis`。 表示範囲の外は描かない。
//! 左の列は、段の塗り・線・音名のあとに鍵盤の枠 (音高のドラッグの間だけ) を描く。
//! 音符の領域の描く順は、段の背景、無声区間、小節と拍の線、お手本の音符 (音符ごとに、塗り、輪郭)、半透明の音符 (表示対象でない歌ってみたボーカルのトラックごと・音符ごとに、塗り、輪郭)、
//! (表示対象の音符ごとに) 塗り、手で直した線、輪郭、チェック (補正をかけた後のトラックの、目標の高さに合った音符)、
//! ピッチカーブ、音符の始まりの縦線 (「発音位置を直す」が効いている間だけ)、再生位置、範囲のドラッグの四角。 欄は、背景、
//! グラフ、上端の線、再生位置の順。

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use eframe::egui::epaint::{PathShape, RectShape};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Shape};
use eframe::egui::{Stroke, StrokeKind};
use eframe::emath::GuiRounding as _;
use vox_core::{
    AnalysisFrames, Cents, FrameClass, FrameCount, FrameWindow, Note, NoteId, OutputSpan, Phrase,
    Seconds, SourceFrame, SourceRange, TrackId, TrackRole, VocalAnalysis, phrase_render_ranges,
    target_pitch_curve_window,
};

use crate::grid_lines::{GridLine, paint_lines};
use crate::onset_line::{ONSET_LINE_WIDTH_PX, onset_line};
use crate::reference_overlay::ReferenceOverlay;
use crate::theme;
use crate::time_axis::TimeAxis;
use crate::track_time::TrackTime;
use crate::vocal_editor::{PitchAxis, thin_curve};

/// 段の範囲 (MIDI ノート番号。 21 = A0 から 108 = C8)。
const FIRST_MIDI: i32 = 21;
const LAST_MIDI: i32 = 108;
/// 黒鍵の音高クラス (MIDI ノート番号を 12 で割った余り)。
const BLACK_PITCH_CLASSES: [i32; 5] = [1, 3, 6, 8, 10];

/// 左の列 (目盛り)。 白鍵の段、黒鍵の段、段の下端の線 (C の段とほか)、音名の文字。
const KEY_WHITE: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const KEY_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const KEY_LINE_C: Color32 = Color32::from_rgb(0x5A, 0x62, 0x74);
const KEY_LINE: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
const KEY_TEXT: Color32 = Color32::from_rgb(0xD5, 0xD9, 0xE3);
/// 音名の文字の大きさ (px)、左の列の右端からの内側の余白、段の上端から文字の上端までの距離。
const KEY_TEXT_SIZE: f32 = 10.0;
const KEY_TEXT_PADDING_RIGHT: f32 = 6.0;
const KEY_TEXT_PADDING_TOP: f32 = 2.0;

/// 声の大きさのグラフの欄の高さ (px)。 縦の拡大率に依らない。
pub(crate) const LOUDNESS_GRAPH_HEIGHT: f32 = 57.0;
/// 声の大きさのグラフの欄の背景。 左の列の部分と右の領域の部分の両方に塗る。
pub(crate) const LOUDNESS_GRAPH_BACKGROUND: Color32 = Color32::from_rgb(0x0E, 0x10, 0x14);
/// 欄の上端の線の太さ (px)。 欄の縦の範囲は、この線のすぐ下から。
const GRAPH_TOP_LINE_WIDTH: f32 = 1.0;
/// 左の列の欄の部分に書く文字。
const LOUDNESS_GRAPH_LABEL: &str = "音量";

/// 右の領域の段の背景。
const ROW_WHITE: Color32 = Color32::from_rgb(0x19, 0x1C, 0x22);
const ROW_BLACK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const ROW_LINE_C: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const ROW_LINE: Color32 = Color32::from_rgb(0x1E, 0x21, 0x29);

/// 音符の帯。 高さ 16 px、角の丸み 3 px、輪郭 1 px の `#FF9F45`、塗りは不透明度 0.62 (信頼度 0.5 未満は 0.2)。
const NOTE_HEIGHT: f32 = 16.0;
const NOTE_RADIUS: u8 = 3;
/// 選んでいない音符の輪郭 (実線・破線・無音の灰色) の太さ (px)。
const NOTE_OUTLINE_WIDTH: f32 = 1.0;
const NOTE_COLOR: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
/// 不透明度 0.62 と 0.2 の α (255 × 0.62 = 158.1 → 158、255 × 0.2 = 51)。
const NOTE_FILL_ALPHA: u8 = 158;
const WEAK_NOTE_FILL_ALPHA: u8 = 51;
/// この値より小さい信頼度の音符は、薄い塗りと破線の輪郭にする。
const WEAK_CONFIDENCE: f64 = 0.5;
/// 選んだ音符の輪郭。 2 px の実線 (信頼度の低い音符も破線をやめる)。 色は、音符の橙 (`#FF9F45`) と対になる
/// 明るい青 (`#5BB8FF`) で、音符の塗り・信頼度の低い音符の輪郭・ピッチカーブの薄い橙のどれとも見分けられる。
pub const SELECTED_NOTE_STROKE: Color32 = Color32::from_rgb(0x5B, 0xB8, 0xFF);
const SELECTED_NOTE_STROKE_WIDTH: f32 = 2.0;
/// 音高のドラッグ中に左の列へ描く枠の線の太さ (px)。 色は `SELECTED_NOTE_STROKE`。
const KEY_FRAME_STROKE_WIDTH: f32 = 2.0;

/// 音符の始まり (発音位置) の縦線の色。
const ONSET_LINE_COLOR: Color32 = Color32::from_rgb(0xFF, 0xE1, 0x4D);

/// 半透明の音符 (表示対象でない歌ってみたボーカルのトラックの音符) の色の RGB。
const OVERLAY_NOTE_RGB: [u8; 3] = [0xB4, 0xBC, 0xCC];
/// 半透明の音符の塗りの不透明度。
const OVERLAY_NOTE_FILL_ALPHA: u8 = 56;
/// 半透明の音符の輪郭 (1 px) の不透明度。
const OVERLAY_NOTE_OUTLINE_ALPHA: u8 = 110;
/// 無音にした音符。 塗りは灰色 `#8A8A8A` の不透明度 0.35 (255 × 0.35 = 89.25 → 89)、輪郭は同じ灰色の 1 px の実線
/// (選んだときは、ほかの音符と同じ選択色の 2 px の実線)。 信頼度の低い音符 (橙の薄い塗りと破線の輪郭) とは、
/// 色と輪郭の形の両方で見分けられる。 信頼度が低くても、無音の音符は実線にする。
const MUTED_NOTE_COLOR: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
const MUTED_NOTE_FILL_ALPHA: u8 = 89;
/// 範囲のドラッグの四角。 1 px の選択色の輪郭と、同じ色の alpha 40 の塗り。
const BAND_STROKE_WIDTH: f32 = 1.0;
const BAND_FILL_ALPHA: u8 = 40;
/// 破線の輪郭の線と間の長さ (px)。
const DASH_LENGTH: f32 = 4.0;
const DASH_GAP: f32 = 3.0;
/// 領域の左右の外にはみ出す音符・無声区間の帯を、領域の端からこの距離で止める (端の輪郭は見えず、
/// 極端に長い図形を作らない)。
const EDGE_MARGIN: f32 = 8.0;

/// ピッチカーブ。
const CURVE_COLOR: Color32 = Color32::from_rgb(0xFF, 0xE2, 0xC2);
const CURVE_WIDTH: f32 = 1.25;
/// 無音の音符の範囲の区間のカーブの不透明度 0.3 (255 × 0.3 = 76.5 → 77)。 色は `CURVE_COLOR` と同じ。
const MUTED_CURVE_ALPHA: u8 = 77;

/// 声の大きさのグラフ。 縦は、`LOUDNESS_MIN_DB` (dBFS) を欄の下端、`LOUDNESS_MAX_DB` を欄の上端の線のすぐ下とし、その間は dB に線形。
/// 色は音符の橙 (無音の音符の範囲は灰色) の不透明度 158 (255 × 0.62 = 158.1 → 158)。
pub(crate) const LOUDNESS_MIN_DB: f32 = -60.0;
pub(crate) const LOUDNESS_MAX_DB: f32 = 0.0;
const LOUDNESS_GRAPH_ALPHA: u8 = 158;

/// 手で直した音符の線。 高さ `MANUAL_LINE_HEIGHT` px の白の不透明度 0.6 (255 × 0.6 = 153) の台形 (4 頂点の凸多角形) で、
/// 横は本体の左端から右端まで。 本体の下端の内側に引き、線の下端は、本体の下端からその音符に描く枠線の太さだけ上
/// (選んでいない音符は `NOTE_OUTLINE_WIDTH`、選んだ音符は `SELECTED_NOTE_STROKE_WIDTH`)。 線が枠・破線・輪郭の下辺に重ならず、
/// すき間もなく接する。 下の左右の角は、本体の角の丸み (`NOTE_RADIUS`) の弧の内側へ寄せる (`manual_line_points`)。
const MANUAL_LINE_COLOR: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 153);
const MANUAL_LINE_HEIGHT: f32 = 2.0;

/// 目標の高さに合った音符の左端のチェック。 色は `theme::DONE_GREEN` の開いた折れ線 3 点で、線の太さ 2 px、幅 9 px・高さ 7 px。
/// 本体の左端から `CHECK_PADDING_LEFT` の余白をあけ、本体の縦の中央にそろえる。 表示だけで、当たり判定には入れない。
const CHECK_PADDING_LEFT: f32 = 3.0;
const CHECK_WIDTH: f32 = 9.0;
const CHECK_HEIGHT: f32 = 7.0;
const CHECK_STROKE_WIDTH: f32 = 2.0;
/// チェックの折れ曲がる点 (下の点) の、左端の点からの距離 (x)。
const CHECK_FOOT_OFFSET: f32 = 3.5;

/// 無声区間の帯。 領域の下端から 4 px 上に、高さ 12 px、角の丸み 3 px、斜線は 2 px の線と 3 px の間。
const BAND_BOTTOM_MARGIN: f32 = 4.0;
const BAND_HEIGHT: f32 = 12.0;
const BAND_RADIUS: u8 = 3;
const HATCH_COLOR: Color32 = Color32::from_rgb(0x6B, 0x72, 0x85);
const HATCH_WIDTH: f32 = 2.0;
/// 斜線の間隔 (線の中心から次の線の中心まで、線に垂直に測った px。 線 2 px + 間 3 px)。
const HATCH_PERIOD: f32 = 5.0;
const BAND_OUTLINE_COLOR: Color32 = Color32::from_rgb(0x4A, 0x50, 0x62);

/// 横のドラッグが吸い付いている線の色 (黄) と太さ (px)。
const SNAP_LINE_COLOR: Color32 = Color32::from_rgb(0xFF, 0xE1, 0x4D);
const SNAP_LINE_WIDTH_PX: f32 = 2.0;

/// 再生位置。
const PLAYHEAD_COLOR: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
const PLAYHEAD_WIDTH: f32 = 1.0;

/// 表示対象のトラックの解析結果と、その時刻の変換。
pub struct AnalysisView<'a> {
    /// トラックの開始位置補正と時間マップ。
    pub time: TrackTime,
    /// 音源の長さ (フレーム)。 レンダリングの範囲 (`phrase_render_ranges`) を求めるのに使う。
    pub source_frames: FrameCount,
    pub analysis: &'a VocalAnalysis,
    /// セッションが持つフレームの値。 持たないとき (読み込みの途中など) は `None`。
    pub frames: Option<&'a AnalysisFrames>,
}

/// 半透明の音符として重ねる、表示対象でない歌ってみたボーカルのトラック。 位置は、そのトラック自身の時間の対応で決める。
pub struct OverlayTrack<'a> {
    /// トラックの識別子 (半透明の音符のクリックの当たり判定が読む)。
    pub id: TrackId,
    /// そのトラックの開始位置補正と時間マップ。
    pub time: TrackTime,
    pub analysis: &'a VocalAnalysis,
}

/// 描画に渡すもの。
pub struct VocalEditorView<'a> {
    /// 左の列 (目盛り。 音符の領域の高さの部分)。 幅が 0 のときは `None`。
    pub keys: Option<Rect>,
    /// 右の領域のうち、音符の領域 (声の大きさのグラフの欄を除く)。 x の範囲はタイムラインと同じ。
    pub area: Rect,
    /// 声の大きさのグラフの欄 (右の領域の部分)。 出していないときは `None`。
    pub graph: Option<Rect>,
    /// 声の大きさのグラフの欄の左の列の部分。 欄がないとき、左の列の幅が 0 のときは `None`。
    pub graph_keys: Option<Rect>,
    pub axis: &'a PitchAxis,
    pub time: &'a TimeAxis,
    pub playhead: Seconds,
    pub show_curve: bool,
    /// 小節と拍の線。 タイムラインと同じ列 (x は右の領域の左端から)。
    pub grid_lines: &'a [GridLine],
    /// 表示対象の解析結果。 表示対象がないか未解析なら `None` (自分の音符、カーブ、声の大きさのグラフを描かない)。
    pub analysis: Option<AnalysisView<'a>>,
    /// 選んでいる音符の識別子 (表示対象のトラックのもの)。
    pub selected: &'a BTreeSet<NoteId>,
    /// 範囲のドラッグの四角 (画面の座標。 ドラッグの最中だけ `Some`)。 右の領域で切って描く。
    pub band: Option<Rect>,
    /// 補正の済みなら `Some(チェックを付ける音符の識別子)` (`correction_result::checked_notes`。 表示対象のトラックのもの)。
    /// その音符の左端にチェックを描く。 補正の済みでないなら `None` (チェックを描かない)。
    pub checked: Option<&'a HashSet<NoteId>>,
    /// 半透明の音符として重ねるトラック。 描く順 (後のものが前面)。 表示対象がないときは空。
    pub overlays: &'a [OverlayTrack<'a>],
    /// 重ねるお手本。 重ねる条件を満たさなければ `None`。
    pub reference: Option<&'a ReferenceOverlay<'a>>,
    /// 音高のドラッグの間、掴んだ音符の今の版の有効な中心音高。 左の列にこの音高を中心とする枠を描く。 ドラッグでないときは `None`。
    pub key_frame: Option<Cents>,
    /// 表示対象の音符の始まりに縦線 (`onset_line`) を描くか。 「発音位置を直す」が効いている間だけ真。
    pub onset_lines: bool,
    /// 横のドラッグが吸い付いている線の出力時刻。 表示対象を動かして吸い付いている間だけ `Some`。
    pub snap_line: Option<Seconds>,
}

impl<'a> VocalEditorView<'a> {
    /// 音符の位置を求めるための、右の領域と軸。
    pub fn geometry(&self) -> NoteGeometry<'a> {
        NoteGeometry {
            area: self.area,
            time: self.time,
            axis: self.axis,
        }
    }
}

/// 音符の画面の位置を求めるのに要るもの (右の領域、横軸、縦軸)。
#[derive(Clone, Copy)]
pub struct NoteGeometry<'a> {
    pub area: Rect,
    pub time: &'a TimeAxis,
    pub axis: &'a PitchAxis,
}

impl NoteGeometry<'_> {
    /// 時刻 `seconds` の画面の x。
    fn x(&self, seconds: Seconds) -> f32 {
        self.area.left() + self.time.time_to_x(seconds) as f32
    }
}

/// ボーカル編集を描く。 表示対象か、重ねるお手本があるときに呼ぶ。
pub fn paint(ui: &egui::Ui, view: &VocalEditorView<'_>) {
    if let Some(keys) = view.keys {
        let painter = ui.painter().with_clip_rect(keys);
        paint_keys(&painter, keys, view.axis);
        if let Some(cents) = view.key_frame {
            paint_key_frame(&painter, keys, view.axis, cents);
        }
    }
    let painter = ui.painter().with_clip_rect(view.area);
    paint_rows(&painter, view);
    // 表示に入るフレームの位置は 1 回だけ求め、無声区間の帯、ピッチカーブ、声の大きさのグラフで共有する
    let visible = view
        .analysis
        .as_ref()
        .and_then(|analysis| VisibleFrames::new(view, analysis));
    if let Some(visible) = &visible {
        paint_unvoiced_bands(&painter, view.area, visible);
    }
    paint_lines(&painter, view.area, view.grid_lines);
    paint_reference_notes(&painter, view);
    paint_overlay_notes(&painter, view);
    if let Some(analysis) = &view.analysis {
        paint_notes(&painter, view, analysis);
        if view.show_curve
            && let Some(visible) = &visible
        {
            paint_curve(&painter, view, analysis, visible);
        }
        if view.onset_lines {
            paint_onset_lines(&painter, view, analysis);
        }
    }
    if let Some(line) = view.snap_line {
        paint_snap_line(&painter, view, line);
    }
    paint_playhead(&painter, view, view.area);
    if let Some(band) = view.band {
        paint_band_rect(&painter, band);
    }
    if let Some(graph) = view.graph {
        let painter = ui.painter().with_clip_rect(graph);
        paint_graph_area(&painter, view, graph, visible.as_ref());
    }
    if let Some(graph_keys) = view.graph_keys {
        paint_graph_keys(&ui.painter().with_clip_rect(graph_keys), graph_keys);
    }
}

/// 声の大きさのグラフの欄の右の領域の部分: 背景、グラフ (解析のフレームがあるとき)、上端の 1 px の線 (`ROW_LINE_C`)、
/// 再生位置の順。
fn paint_graph_area(
    painter: &Painter,
    view: &VocalEditorView<'_>,
    graph: Rect,
    visible: Option<&VisibleFrames<'_>>,
) {
    painter.rect_filled(graph, 0.0, LOUDNESS_GRAPH_BACKGROUND);
    if let Some(analysis) = &view.analysis
        && let Some(visible) = visible
    {
        paint_loudness_graph(painter, analysis, visible, graph);
    }
    paint_graph_top_line(
        painter,
        graph.left(),
        graph.right(),
        graph.top(),
        ROW_LINE_C,
    );
    paint_playhead(painter, view, graph);
}

/// 声の大きさのグラフの欄の左の列の部分: 背景、上端の 1 px の線 (`KEY_LINE_C`)、「音量」の文字。
/// 文字は左の列の音名と同じ大きさ・色・寄せ方で、上端は欄の上端の線の 1 px の下から `KEY_TEXT_PADDING_TOP` px 下。
fn paint_graph_keys(painter: &Painter, keys: Rect) {
    let top = keys.top();
    painter.rect_filled(keys, 0.0, LOUDNESS_GRAPH_BACKGROUND);
    paint_graph_top_line(painter, keys.left(), keys.right(), top, KEY_LINE_C);
    painter.text(
        Pos2::new(
            keys.right() - KEY_TEXT_PADDING_RIGHT,
            top + GRAPH_TOP_LINE_WIDTH + KEY_TEXT_PADDING_TOP,
        ),
        Align2::RIGHT_TOP,
        LOUDNESS_GRAPH_LABEL,
        FontId::proportional(KEY_TEXT_SIZE),
        KEY_TEXT,
    );
}

/// 声の大きさのグラフの欄の上端 (`top` から下へ 1 px) の線。
fn paint_graph_top_line(painter: &Painter, left: f32, right: f32, top: f32, color: Color32) {
    painter.line_segment(
        [
            Pos2::new(left, top + GRAPH_TOP_LINE_WIDTH / 2.0),
            Pos2::new(right, top + GRAPH_TOP_LINE_WIDTH / 2.0),
        ],
        Stroke::new(GRAPH_TOP_LINE_WIDTH, color),
    );
}

/// 黒鍵の段か。
fn is_black_key(midi: i32) -> bool {
    BLACK_PITCH_CLASSES.contains(&midi.rem_euclid(12))
}

/// C の段の音名。 C 以外は `None`。 MIDI ノート番号 60 が `C4`。
fn octave_name(midi: i32) -> Option<String> {
    (midi.rem_euclid(12) == 0).then(|| format!("C{}", midi.div_euclid(12) - 1))
}

/// 段 `midi` の上端と下端の y (`area_top` を原点にした画面の y)。
fn row_span(axis: &PitchAxis, area_top: f32, midi: i32) -> (f32, f32) {
    let center = f64::from(midi) * 100.0;
    (
        area_top + axis.cents_to_y(Cents(center + 50.0)) as f32,
        area_top + axis.cents_to_y(Cents(center - 50.0)) as f32,
    )
}

/// 縦の位置 `top`〜`bottom` が、`clip` の高さの範囲と重なるか (接するだけは重ならない)。
fn overlaps_vertically(clip: Rect, top: f32, bottom: f32) -> bool {
    bottom > clip.top() && top < clip.bottom()
}

/// 左の列: 段の塗り、下端の線、C の段の音名。
fn paint_keys(painter: &Painter, keys: Rect, axis: &PitchAxis) {
    for midi in FIRST_MIDI..=LAST_MIDI {
        let (top, bottom) = row_span(axis, keys.top(), midi);
        if !overlaps_vertically(keys, top, bottom) {
            continue;
        }
        let fill = if is_black_key(midi) {
            KEY_BLACK
        } else {
            KEY_WHITE
        };
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(keys.left(), top), Pos2::new(keys.right(), bottom)),
            0.0,
            fill,
        );
        let line = if octave_name(midi).is_some() {
            KEY_LINE_C
        } else {
            KEY_LINE
        };
        painter.line_segment(
            [
                Pos2::new(keys.left(), bottom - 0.5),
                Pos2::new(keys.right(), bottom - 0.5),
            ],
            Stroke::new(1.0, line),
        );
        if let Some(name) = octave_name(midi) {
            painter.text(
                Pos2::new(
                    keys.right() - KEY_TEXT_PADDING_RIGHT,
                    top + KEY_TEXT_PADDING_TOP,
                ),
                Align2::RIGHT_TOP,
                name,
                FontId::proportional(KEY_TEXT_SIZE),
                KEY_TEXT,
            );
        }
    }
}

/// 音高のドラッグ中の、左の列の枠: 掴んだ音符の有効な中心音高 `cents` の y を中心とする高さ `NOTE_HEIGHT` の四角を、左の列の幅いっぱいに、
/// 線 `KEY_FRAME_STROKE_WIDTH` の `SELECTED_NOTE_STROKE` (`StrokeKind::Inside`、角の丸みなし、塗りなし) で描く。 音名の文字の後に描く。
fn paint_key_frame(painter: &Painter, keys: Rect, axis: &PitchAxis, cents: Cents) {
    let center = keys.top() + axis.cents_to_y(cents) as f32;
    let frame = Rect::from_min_max(
        Pos2::new(keys.left(), center - NOTE_HEIGHT / 2.0),
        Pos2::new(keys.right(), center + NOTE_HEIGHT / 2.0),
    );
    painter.add(Shape::Rect(RectShape::stroke(
        frame,
        CornerRadius::ZERO,
        Stroke::new(KEY_FRAME_STROKE_WIDTH, SELECTED_NOTE_STROKE),
        StrokeKind::Inside,
    )));
}

/// 右の領域: 段の塗りと下端の線。
fn paint_rows(painter: &Painter, view: &VocalEditorView<'_>) {
    let area = view.area;
    for midi in FIRST_MIDI..=LAST_MIDI {
        let (top, bottom) = row_span(view.axis, area.top(), midi);
        if !overlaps_vertically(area, top, bottom) {
            continue;
        }
        let fill = if is_black_key(midi) {
            ROW_BLACK
        } else {
            ROW_WHITE
        };
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(area.left(), top), Pos2::new(area.right(), bottom)),
            0.0,
            fill,
        );
        let line = if octave_name(midi).is_some() {
            ROW_LINE_C
        } else {
            ROW_LINE
        };
        painter.line_segment(
            [
                Pos2::new(area.left(), bottom - 0.5),
                Pos2::new(area.right(), bottom - 0.5),
            ],
            Stroke::new(1.0, line),
        );
    }
}

/// `left`〜`right` (画面の x) が領域と重なるなら、領域の左右の外 `EDGE_MARGIN` までに収めた範囲を返す。
fn clamp_x_range(area: Rect, left: f32, right: f32) -> Option<(f32, f32)> {
    (right > area.left() && left < area.right()).then(|| {
        (
            left.max(area.left() - EDGE_MARGIN),
            right.min(area.right() + EDGE_MARGIN),
        )
    })
}

/// フレームの声の大きさ `db` (dBFS) のグラフの高さ (px)。 `LOUDNESS_MIN_DB` 以下で 0 (描かない)、`LOUDNESS_MAX_DB` 以上で
/// 欄の上端の線の下から下端までの高さ (`LOUDNESS_GRAPH_HEIGHT` − 線の 1 px = 56 px)、その間は線形。 −∞・NaN は 0。
pub(crate) fn loudness_graph_height(db: f32) -> f32 {
    let fraction = (db - LOUDNESS_MIN_DB) / (LOUDNESS_MAX_DB - LOUDNESS_MIN_DB);
    if fraction.is_nan() {
        return 0.0;
    }
    fraction.clamp(0.0, 1.0) * (LOUDNESS_GRAPH_HEIGHT - GRAPH_TOP_LINE_WIDTH)
}

/// 1 px の列にまとめた声の大きさのグラフの矩形の元 (`paint_loudness_graph`)。
struct GraphColumn {
    /// 列の番号 (右の領域の左端から測った、列の最初のフレームの x の整数部)。
    index: f32,
    /// 列の最初のフレームの左端と、最後のフレームの右端 (画面の x)。
    left: f32,
    right: f32,
    /// 列のフレームの声の大きさ (dBFS) の最大と、その値を持つフレームが無音の音符の範囲にあるか。
    /// 同じ値のフレームが複数あるとき、1 つでも無音の範囲の外にあれば `false` (橙)。
    db: f32,
    muted: bool,
}

/// 声の大きさのグラフ: 欄 `graph` の下端から上へ、フレームの声の大きさに応じた高さの矩形を、橙と灰色の `Mesh` 1 つずつに並べる
/// (矩形のない色の `Mesh` は作らない)。 矩形は、フレームが覆う元音源時刻 [n·hop, (n+1)·hop) を写した x の整数部が同じ 1 px の列ごとに、
/// 連続するフレームをまとめたもの (本番のホップは約 5 ms で、既定の拡大率では 1 フレームが 1 px 未満なので、フレームごとに描くと、
/// `Mesh` にアンチエイリアスがかからず、拾うフレームが入れ替わってちらつく)。 高さは列のフレームの声の大きさの最大で、
/// 横は列の最初のフレームの左端から最後のフレームの右端まで (領域の左右の外 `EDGE_MARGIN` で止める)。 高さが 0 の列は矩形を
/// 作らない。 1 フレームが 1 px 以上の拡大率では、フレームごとの矩形になる。 色は、列の最大の値を持つフレームが無音の音符の
/// 範囲 (`muted_frames`) にあれば灰色、そうでなければ橙 (同じ値が混ざるときは橙)。 走査するのは表示範囲のフレームだけで、
/// 音符の有無に依らない。 表示だけで、当たり判定には入れない。 `painter` は欄で切ったもの。
fn paint_loudness_graph(
    painter: &Painter,
    analysis: &AnalysisView<'_>,
    visible: &VisibleFrames<'_>,
    graph: Rect,
) {
    let VisibleFrames {
        frames,
        first,
        last,
        ..
    } = *visible;
    let loudness = frames.loudness_db();
    let muted = muted_frames(analysis, frames, first, last);
    let orange = {
        let [red, green, blue, _] = NOTE_COLOR.to_array();
        Color32::from_rgba_unmultiplied(red, green, blue, LOUDNESS_GRAPH_ALPHA)
    };
    let gray = {
        let [red, green, blue, _] = MUTED_NOTE_COLOR.to_array();
        Color32::from_rgba_unmultiplied(red, green, blue, LOUDNESS_GRAPH_ALPHA)
    };
    let mut orange_mesh = Mesh::default();
    let mut gray_mesh = Mesh::default();
    let mut add_column = |column: &GraphColumn| {
        let height = loudness_graph_height(column.db);
        if height <= 0.0 {
            return;
        }
        let Some((left, right)) = clamp_x_range(graph, column.left, column.right) else {
            return;
        };
        let rect = Rect::from_min_max(
            Pos2::new(left, graph.bottom() - height),
            Pos2::new(right, graph.bottom()),
        );
        if column.muted {
            gray_mesh.add_colored_rect(rect, gray);
        } else {
            orange_mesh.add_colored_rect(rect, orange);
        }
    };
    let mut column: Option<GraphColumn> = None;
    for index in first..=last {
        // NaN は、どの値より小さいものとして扱う (`AnalysisFrames` は有限でない値を持たないので、念のため)
        let db = if loudness[index].is_nan() {
            f32::NEG_INFINITY
        } else {
            loudness[index]
        };
        let is_muted = muted[index - first];
        let frame_left = visible.x(index);
        let frame_right = visible.x(index + 1);
        // 列は、領域の左端を足す前の x で決める (左端が小数でも、境のフレームの列が変わらない)
        let column_index = visible.offset_x(index).floor();
        match &mut column {
            Some(current) if current.index == column_index => {
                current.right = frame_right;
                if db > current.db {
                    current.db = db;
                    current.muted = is_muted;
                } else if db == current.db && !is_muted {
                    current.muted = false;
                }
            }
            _ => {
                if let Some(finished) = column.take() {
                    add_column(&finished);
                }
                column = Some(GraphColumn {
                    index: column_index,
                    left: frame_left,
                    right: frame_right,
                    db,
                    muted: is_muted,
                });
            }
        }
    }
    if let Some(finished) = column {
        add_column(&finished);
    }
    if !orange_mesh.is_empty() {
        painter.add(Shape::mesh(orange_mesh));
    }
    if !gray_mesh.is_empty() {
        painter.add(Shape::mesh(gray_mesh));
    }
}

/// お手本の音符 (`view.reference`): 音符ごとに、オリジナルボーカルの役割の色の塗り (不透明度 0.62) と、同じ色の 1 px の
/// 輪郭。 使わない (`muted`) 音符は描かない。 信頼度の低さと手で直したことは描き分けず、手で直した線・破線・チェックは
/// 描かない。
fn paint_reference_notes(painter: &Painter, view: &VocalEditorView<'_>) {
    let Some(reference) = view.reference else {
        return;
    };
    let color = theme::role_color(TrackRole::OriginalVocal);
    let [red, green, blue, _] = color.to_array();
    let fill = Color32::from_rgba_unmultiplied(red, green, blue, NOTE_FILL_ALPHA);
    let outline = Stroke::new(NOTE_OUTLINE_WIDTH, color);
    for (_, body) in reference.visible_bodies(&view.geometry()) {
        if let Some(rect) = clip_body(view.area, body) {
            paint_plain_note(painter, rect, fill, outline);
        }
    }
}

/// 飾りのない音符の帯: 塗り (輪郭なし) と、その上の輪郭 (`StrokeKind::Inside`)。
fn paint_plain_note(painter: &Painter, rect: Rect, fill: Color32, outline: Stroke) {
    let radius = CornerRadius::same(NOTE_RADIUS);
    painter.add(Shape::Rect(RectShape::filled(rect, radius, fill)));
    painter.add(Shape::Rect(RectShape::stroke(
        rect,
        radius,
        outline,
        StrokeKind::Inside,
    )));
}

/// 半透明の音符 (`view.overlays`): 描く順に、トラックごと、音符ごとに、塗り (輪郭なし)、1 px の輪郭 (`StrokeKind::Inside`) の順。
/// 本体の形と位置は表示対象の音符と同じ (`note_rect`。 そのトラック自身の `TrackTime` と有効な中心音高)。 無音・信頼度の低さは描き分けず、
/// 手で直した線・選択の枠・破線・チェックは描かない。
fn paint_overlay_notes(painter: &Painter, view: &VocalEditorView<'_>) {
    let [red, green, blue] = OVERLAY_NOTE_RGB;
    let fill = Color32::from_rgba_unmultiplied(red, green, blue, OVERLAY_NOTE_FILL_ALPHA);
    let outline = Stroke::new(
        NOTE_OUTLINE_WIDTH,
        Color32::from_rgba_unmultiplied(red, green, blue, OVERLAY_NOTE_OUTLINE_ALPHA),
    );
    for overlay in view.overlays {
        for (note, resolved) in overlay.time.placed_notes(overlay.analysis) {
            let Some(rect) = note_rect(view, &overlay.time, note, resolved.span) else {
                continue;
            };
            paint_plain_note(painter, rect, fill, outline);
        }
    }
}

/// 音符: 解決した後の開始位置と長さの x の範囲、有効な中心音高の y を中心にした高さ 16 px の角の丸い四角。
/// 音符ごとに、塗り (輪郭なし)、手で直した線 (`paint_manual_line`)、輪郭、目標の高さに合った音符のチェック (`paint_check`) の順に描く。 輪郭は、選んだ音符なら 2 px の選択色の実線
/// (信頼度の低い音符も破線をやめる)、無音の音符なら灰色の 1 px の実線、信頼度の低い音符なら破線、それ以外は 1 px の実線。
/// 無音の音符は、灰色の塗りと灰色の実線の輪郭で描く。
fn paint_notes(painter: &Painter, view: &VocalEditorView<'_>, analysis: &AnalysisView<'_>) {
    let time = &analysis.time;
    let radius = CornerRadius::same(NOTE_RADIUS);
    let outline = Stroke::new(NOTE_OUTLINE_WIDTH, NOTE_COLOR);
    let muted_outline = Stroke::new(NOTE_OUTLINE_WIDTH, MUTED_NOTE_COLOR);
    let selected_outline = Stroke::new(SELECTED_NOTE_STROKE_WIDTH, SELECTED_NOTE_STROKE);
    for (note, resolved) in time.placed_notes(analysis.analysis) {
        // 領域で切らない本体 (手で直した線とチェックの位置を決める)
        let body = note_body_rect(&view.geometry(), time, note, resolved.span);
        let Some(rect) = clip_body(view.area, body) else {
            continue;
        };
        let weak = note.confidence < WEAK_CONFIDENCE;
        let fill = if note.muted {
            let [red, green, blue, _] = MUTED_NOTE_COLOR.to_array();
            Color32::from_rgba_unmultiplied(red, green, blue, MUTED_NOTE_FILL_ALPHA)
        } else {
            let fill_alpha = if weak {
                WEAK_NOTE_FILL_ALPHA
            } else {
                NOTE_FILL_ALPHA
            };
            Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, fill_alpha)
        };
        painter.add(Shape::Rect(RectShape::filled(rect, radius, fill)));
        let selected = view.selected.contains(&note.id);
        if note.has_manual_edit() {
            paint_manual_line(painter, view, body, selected);
        }
        if selected {
            painter.add(Shape::Rect(RectShape::stroke(
                rect,
                radius,
                selected_outline,
                StrokeKind::Inside,
            )));
        } else if note.muted {
            painter.add(Shape::Rect(RectShape::stroke(
                rect,
                radius,
                muted_outline,
                StrokeKind::Inside,
            )));
        } else if !weak {
            painter.add(Shape::Rect(RectShape::stroke(
                rect,
                radius,
                outline,
                StrokeKind::Inside,
            )));
        } else {
            // 輪郭は、四角の 0.5 px 内側 (実線の `StrokeKind::Inside` と同じ位置) に、角を丸めずに引く
            let inner = rect.shrink(NOTE_OUTLINE_WIDTH / 2.0);
            if inner.width() > 0.0 && inner.height() > 0.0 {
                let path = [
                    inner.left_top(),
                    inner.right_top(),
                    inner.right_bottom(),
                    inner.left_bottom(),
                    inner.left_top(),
                ];
                painter.extend(Shape::dashed_line(&path, outline, DASH_LENGTH, DASH_GAP));
            }
        }
        if view
            .checked
            .is_some_and(|checked| checked.contains(&note.id))
        {
            paint_check(painter, body);
        }
    }
}

/// 表示対象の音符の始まり (時間マップで写した本体の左端) に、縦線を描く。 すべての音符とピッチカーブの上に重ねる。
/// 形は `onset_line`。 領域の外にはみ出す部分は `painter` の切る範囲で切る。
fn paint_onset_lines(painter: &Painter, view: &VocalEditorView<'_>, analysis: &AnalysisView<'_>) {
    let time = &analysis.time;
    let stroke = Stroke::new(ONSET_LINE_WIDTH_PX, ONSET_LINE_COLOR);
    for (note, resolved) in time.placed_notes(analysis.analysis) {
        let body = note_body_rect(&view.geometry(), time, note, resolved.span);
        let (x, y) = onset_line(body);
        painter.line_segment([Pos2::new(x, y.min), Pos2::new(x, y.max)], stroke);
    }
}

/// 吸い付いている線を、音符の領域の上端から下端まで、音符とピッチカーブの上に重ねて描く。 「小節と拍の線」の表示に依らない。
fn paint_snap_line(painter: &Painter, view: &VocalEditorView<'_>, line: Seconds) {
    let x = view.geometry().x(line);
    painter.line_segment(
        [
            Pos2::new(x, view.area.top()),
            Pos2::new(x, view.area.bottom()),
        ],
        Stroke::new(SNAP_LINE_WIDTH_PX, SNAP_LINE_COLOR),
    );
}

/// 目標の高さに合った音符の左端に、チェックを描く (`view.checked` が `Some` で、識別子を含む音符)。 本体 (`note_body_rect`。
/// 領域で切らない) の範囲に、`painter` の切る範囲 (音符の領域) との共通部分で切って描く。 切る範囲が空 (幅や高さが 0 以下) なら描かない。
/// 点は、本体の左端 L・縦の中央 C から `(L+3, C)`、`(L+6.5, C+3.5)`、`(L+12, C−3.5)`。
fn paint_check(painter: &Painter, body: Rect) {
    let clip = body.intersect(painter.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let left = body.left() + CHECK_PADDING_LEFT;
    let center_y = body.center().y;
    let foot = Pos2::new(left + CHECK_FOOT_OFFSET, center_y + CHECK_HEIGHT / 2.0);
    let points = vec![
        Pos2::new(left, center_y),
        foot,
        Pos2::new(left + CHECK_WIDTH, center_y - CHECK_HEIGHT / 2.0),
    ];
    painter.with_clip_rect(clip).add(PathShape::line(
        points,
        Stroke::new(CHECK_STROKE_WIDTH, theme::DONE_GREEN),
    ));
}

/// 手で直した音符 (`Note::has_manual_edit`) の本体の下端の内側に、白い半透明の線を描く。 塗りのあと、輪郭の前に描く。
/// `selected` は、その音符を選んでいるか (選んでいると、2 px の青い枠を描くので、線は 1 px 上に引く)。
/// 位置と幅は、領域で切らない本体 (`note_body_rect`。 画素の境に丸める) から求め (領域の左右の外にはみ出した音符で、切った本体から求めると、
/// 線の長さが変わる)、はみ出す部分は `painter` の切る範囲 (音符の領域) で切る。 線が領域と縦に重ならない (接するだけを含む) ときは
/// 描かない (本体の下の部分だけが領域の上端にかかるときや、本体が領域の下端にかかり、線が下端の外 = 欄の中になるとき)。
/// egui は、高さ 2 px の塗りだけの四角を線分として描き、角の丸みを無視するので、4 頂点の凸多角形で描く。
/// 表示だけで、当たり判定には入れない。
fn paint_manual_line(painter: &Painter, view: &VocalEditorView<'_>, body: Rect, selected: bool) {
    // egui は本体の塗りと輪郭を画素の境に丸めて描くが、`PathShape` は丸めないので、線も同じように丸めた本体から求める
    // (丸めないと、線が枠線から離れたり重なったりしてぼける)
    let body = body.round_to_pixels(painter.pixels_per_point());
    let points = manual_line_points(body, selected);
    if !overlaps_vertically(view.area, points[0].y, points[2].y) {
        return;
    }
    painter.add(Shape::Path(PathShape::convex_polygon(
        points.to_vec(),
        MANUAL_LINE_COLOR,
        Stroke::NONE,
    )));
}

/// 手で直した線の 4 頂点 (左上、右上、右下、左下の時計回り)。 `body` は領域で切らない本体の四角、`selected` はその音符を選んでいるか。
///
/// 線の下端は、本体の下端からその音符に描く枠線の太さ (`selected` なら `SELECTED_NOTE_STROKE_WIDTH`、でなければ
/// `NOTE_OUTLINE_WIDTH`) だけ上、上端はそこから `MANUAL_LINE_HEIGHT` 上。 上の 2 頂点は本体の左右の端に置く。 下の 2 頂点は、
/// 本体の角の丸み (実効値は `NOTE_RADIUS`、本体の幅の半分、高さの半分の最小。 egui が角の丸みを本体の大きさで止めるのと同じ)
/// の弧の内側へ寄せ、線が輪郭の外へはみ出さないようにする。 弧は凸なので、上下の頂点を結ぶ辺も弧の内側にある。
fn manual_line_points(body: Rect, selected: bool) -> [Pos2; 4] {
    let bottom_height = if selected {
        SELECTED_NOTE_STROKE_WIDTH
    } else {
        NOTE_OUTLINE_WIDTH
    };
    let top_height = bottom_height + MANUAL_LINE_HEIGHT;
    let radius = f32::from(NOTE_RADIUS)
        .min(body.width() / 2.0)
        .min(body.height() / 2.0)
        .max(0.0);
    // 本体の下端から `height` 上での、角の弧の内側への寄せ幅 (弧の始まりより上なら 0)
    let inset = |height: f32| {
        if height >= radius {
            0.0
        } else {
            radius - (radius * radius - (radius - height) * (radius - height)).sqrt()
        }
    };
    let (top_y, bottom_y) = (body.bottom() - top_height, body.bottom() - bottom_height);
    let (top_inset, bottom_inset) = (inset(top_height), inset(bottom_height));
    [
        Pos2::new(body.left() + top_inset, top_y),
        Pos2::new(body.right() - top_inset, top_y),
        Pos2::new(body.right() - bottom_inset, bottom_y),
        Pos2::new(body.left() + bottom_inset, bottom_y),
    ]
}

/// 範囲のドラッグの四角: 1 px の選択色の輪郭と、同じ色の alpha 40 の塗り。 `painter` の切る範囲で切られる。
fn paint_band_rect(painter: &Painter, band: Rect) {
    let [red, green, blue, _] = SELECTED_NOTE_STROKE.to_array();
    painter.add(Shape::Rect(RectShape::new(
        band,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(red, green, blue, BAND_FILL_ALPHA),
        Stroke::new(BAND_STROKE_WIDTH, SELECTED_NOTE_STROKE),
        StrokeKind::Inside,
    )));
}

/// ホバーの文の背景の角の丸み。
const HOVER_TEXT_RADIUS: u8 = 4;
/// ホバーの文の背景の内側の余白 (横・縦)。
const HOVER_TEXT_PADDING: egui::Vec2 = egui::vec2(6.0, 4.0);
/// ホバーの文の文字の大きさ。
const HOVER_TEXT_FONT_SIZE: f32 = 13.0;
/// ホバーの文の背景の左上の、ポインターからのずれ。
const HOVER_TEXT_OFFSET: egui::Vec2 = egui::vec2(14.0, 18.0);

/// ホバーの文の背景の左上。 ポインター + (14, 18) px。 `bounds` (ウィンドウの内容の四角) の右端・下端からはみ出すときは、
/// 背景 (大きさ `size`) が収まるよう左・上へずらし、左端・上端の外 (ドラッグ中はポインターがウィンドウの外へ出る) には
/// 出さない。 背景が `bounds` より大きいときは、左端・上端に合わせる。
pub fn hover_text_origin(pointer: Pos2, size: egui::Vec2, bounds: Rect) -> Pos2 {
    let origin = pointer + HOVER_TEXT_OFFSET;
    Pos2::new(
        origin.x.min(bounds.right() - size.x).max(bounds.left()),
        origin.y.min(bounds.bottom() - size.y).max(bounds.top()),
    )
}

/// 後ろ (後に描いた方) から探して、`pos` を (端を含めて) 含む最初の本体の音符。 クリックの当たり判定と同じ規則。
pub fn hovered_note(rects: &[(NoteId, Rect)], pos: Pos2) -> Option<NoteId> {
    rects
        .iter()
        .rev()
        .find(|(_, rect)| rect.contains(pos))
        .map(|(id, _)| *id)
}

/// ドラッグの文を折り返す、文字の幅の上限 (px)。
const DRAG_TEXT_MAX_WIDTH: f32 = 420.0;

/// ホバーの文を、ポインター `pointer` の近くに描く。 層は Tooltip の順位で、待ち時間はない。 背景は `window_fill` と
/// `window_stroke` (角の丸み 4 px、内側の余白 横 6 px 縦 4 px)、文字は `FontId::proportional(13.0)` と `text_color()`。
/// 改行のほかでは折り返さない。
pub fn paint_hover_text(ctx: &egui::Context, pointer: Pos2, text: &str) {
    paint_pointer_text(ctx, pointer, text, f32::INFINITY);
}

/// 左右と右端のドラッグの文を描く。 見た目と位置は `paint_hover_text` と同じで、文字の幅が `DRAG_TEXT_MAX_WIDTH`
/// (ウィンドウの内容の幅から左右の余白を引いた方が小さければそれ) を超える行は折り返す。
pub fn paint_wrapped_hover_text(ctx: &egui::Context, pointer: Pos2, text: &str) {
    let room = ctx.content_rect().width() - HOVER_TEXT_PADDING.x * 2.0;
    paint_pointer_text(ctx, pointer, text, DRAG_TEXT_MAX_WIDTH.min(room));
}

/// ポインターの近くの文を、幅 `wrap_width` で折り返して描く。
fn paint_pointer_text(ctx: &egui::Context, pointer: Pos2, text: &str, wrap_width: f32) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("vocal_editor_hover_text"),
    ));
    let visuals = ctx.global_style().visuals.clone();
    let galley = painter.layout(
        text.to_owned(),
        FontId::proportional(HOVER_TEXT_FONT_SIZE),
        visuals.text_color(),
        wrap_width,
    );
    let size = galley.size() + HOVER_TEXT_PADDING * 2.0;
    let origin = hover_text_origin(pointer, size, ctx.content_rect());
    painter.add(RectShape::new(
        Rect::from_min_size(origin, size),
        CornerRadius::same(HOVER_TEXT_RADIUS),
        visuals.window_fill,
        visuals.window_stroke,
        StrokeKind::Inside,
    ));
    painter.galley(origin + HOVER_TEXT_PADDING, galley, visuals.text_color());
}

/// 音符の本体の四角。 横は解決した後の開始位置と長さ `span` (`ResolvedNote::span`。 `timing.manual` の値そのものではない)、
/// 縦は有効な中心音高を中心にした 16 px。 領域では切らない (クリックの当たり判定と範囲の交差が使う)。
///
/// `span` は開始位置補正を足す前の時刻なので、`time` の開始位置補正を足した位置に置く。
pub fn note_body_rect(
    geometry: &NoteGeometry<'_>,
    time: &TrackTime,
    note: &Note,
    span: OutputSpan,
) -> Rect {
    let (start, end) = time.span_seconds(span);
    body_rect(geometry, start, end, note.effective_center())
}

/// 画面の秒の `start`〜`end` と、中心の高さ `center` の、音符の本体の四角 (高さ 16 px)。 領域では切らない。
pub fn body_rect(geometry: &NoteGeometry<'_>, start: Seconds, end: Seconds, center: Cents) -> Rect {
    let left = geometry.x(start);
    let right = geometry.x(end);
    let center_y = geometry.area.top() + geometry.axis.cents_to_y(center) as f32;
    Rect::from_min_max(
        Pos2::new(left, center_y - NOTE_HEIGHT / 2.0),
        Pos2::new(right, center_y + NOTE_HEIGHT / 2.0),
    )
}

/// 音符の本体 `body` (`note_body_rect`) の、領域 `area` に描く四角。 領域の外 (縦・横) なら `None`。 横は領域の左右の外
/// `EDGE_MARGIN` までに収める。
fn clip_body(area: Rect, body: Rect) -> Option<Rect> {
    let (left, right) = clamp_x_range(area, body.left(), body.right())?;
    overlaps_vertically(area, body.top(), body.bottom())
        .then(|| Rect::from_min_max(Pos2::new(left, body.top()), Pos2::new(right, body.bottom())))
}

/// 音符の四角。 領域の外 (縦・横) なら `None`。 横は領域の左右の外 `EDGE_MARGIN` までに収める。
fn note_rect(
    view: &VocalEditorView<'_>,
    time: &TrackTime,
    note: &Note,
    span: OutputSpan,
) -> Option<Rect> {
    clip_body(
        view.area,
        note_body_rect(&view.geometry(), time, note, span),
    )
}

/// 表示範囲に入るフレームの番号の範囲 (前後に 1 つずつ余分に含める。 線が領域の端まで届くようにする)。
fn visible_frames(
    view: &VocalEditorView<'_>,
    time: &TrackTime,
    frames: &AnalysisFrames,
) -> Option<(usize, usize)> {
    frames_in_x_range(view, time, frames, 0.0, f64::from(view.area.width()))
}

/// 右の領域の左端から `left`〜`right` (px) に入るフレームの番号の範囲 (前後に 1 つずつ余分に含める)。 両端の x は画面の秒を
/// 経て元音源時刻に逆に写す。 写しは単調なので、範囲の外のフレームは画面の外にある。
fn frames_in_x_range(
    view: &VocalEditorView<'_>,
    time: &TrackTime,
    frames: &AnalysisFrames,
    left: f64,
    right: f64,
) -> Option<(usize, usize)> {
    let frame_count = frames.len();
    if frame_count == 0 {
        return None;
    }
    let to_frame =
        |x: f64| time.source_position_at(view.time.x_to_time(x)) / f64::from(frames.hop());
    let first = (to_frame(left).floor() - 1.0).max(0.0);
    let last = (to_frame(right).ceil() + 1.0).min(frame_count as f64 - 1.0);
    (first <= last).then_some((first as usize, last as usize))
}

/// 表示に入るフレームと、その画面の位置。 1 回の描画で 1 回だけ求め、無声区間の帯、ピッチカーブ、声の大きさのグラフが
/// 共有する。
struct VisibleFrames<'a> {
    frames: &'a AnalysisFrames,
    /// 表示に入る最初と最後のフレームの番号 (`visible_frames`)。
    first: usize,
    last: usize,
    /// フレーム `first..=last + 1` (最後のフレームの右端まで) の元音源時刻の、右の領域の左端から測った x。
    offsets: Vec<f32>,
    /// 右の領域の左端の画面の x。
    area_left: f32,
}

impl<'a> VisibleFrames<'a> {
    /// 解析のフレームがないときと、表示に入るフレームがないときは `None`。
    fn new(view: &VocalEditorView<'_>, analysis: &AnalysisView<'a>) -> Option<Self> {
        let frames = analysis.frames?;
        let (first, last) = visible_frames(view, &analysis.time, frames)?;
        let hop = u64::from(frames.hop());
        let sources = (first..=last + 1).map(|index| SourceFrame(index as u64 * hop));
        let offsets = analysis
            .time
            .seconds_at_sources(sources)
            .map(|seconds| view.time.time_to_x(seconds) as f32)
            .collect();
        Some(Self {
            frames,
            first,
            last,
            offsets,
            area_left: view.area.left(),
        })
    }

    /// フレーム `index` (`first..=last + 1`) の、右の領域の左端から測った x。
    fn offset_x(&self, index: usize) -> f32 {
        self.offsets[index - self.first]
    }

    /// フレーム `index` (`first..=last + 1`) の画面の x。
    fn x(&self, index: usize) -> f32 {
        self.area_left + self.offset_x(index)
    }
}

/// 無声区間: `Unvoiced` のフレームが続く区間ごとに、領域の下端から 4 px 上に斜線の帯を描く。
/// 区間は、最初のフレームの時刻から、最後のフレームの次のフレームの時刻まで。
fn paint_unvoiced_bands(painter: &Painter, area: Rect, visible: &VisibleFrames<'_>) {
    let VisibleFrames {
        frames,
        first,
        last,
        ..
    } = *visible;
    let classes = frames.class();
    let mut index = first;
    while index <= last {
        if classes[index] != FrameClass::Unvoiced {
            index += 1;
            continue;
        }
        let run_start = index;
        while index <= last && classes[index] == FrameClass::Unvoiced {
            index += 1;
        }
        // `index` は区間の最後のフレームの次。 その時刻が帯の右端
        let left = visible.x(run_start);
        let right = visible.x(index);
        if let Some((left, right)) = clamp_x_range(area, left, right) {
            paint_band(painter, area, left, right);
        }
    }
}

/// 無声区間の帯 1 つ (斜線と輪郭)。
fn paint_band(painter: &Painter, area: Rect, left: f32, right: f32) {
    let bottom = area.bottom() - BAND_BOTTOM_MARGIN;
    let rect = Rect::from_min_max(
        Pos2::new(left, bottom - BAND_HEIGHT),
        Pos2::new(right, bottom),
    );
    painter.extend(hatch_lines(rect));
    painter.add(Shape::Rect(RectShape::new(
        rect,
        CornerRadius::same(BAND_RADIUS),
        Color32::TRANSPARENT,
        Stroke::new(1.0, BAND_OUTLINE_COLOR),
        StrokeKind::Inside,
    )));
}

/// `rect` の中の 135 度の斜線 (左下から右上へ上がる線)。 線 2 px、線の中心の間隔は線に垂直に 5 px (線 2 px + 間 3 px)。
/// 左上の角から数えて、1 本目の中心線は線に垂直に 1 px の位置 (x + y = √2 × (1 + 5 × 番号))。
///
/// 線の幅 2 px の四角 (端は線に垂直) が、角の丸み 3 px の帯の中に収まるよう、中心線の端点を切る。 中心線は、
/// `rect` を 1 px 内側にした四角の中に、さらに 4 つの角を、円弧の両端 (角から 3 px) を結ぶ弦で斜めに切った八角形の中に
/// 収める (八角形は、`rect` を 1 px 内側にして角の丸みを 2 px にした図形の中に入る。 線の端の角は中心線の端点から
/// 1 px 以内なので、帯の角丸の中に入る)。 左上と右下の角の弦は斜線と平行なので、その外の線は描かない。
fn hatch_lines(rect: Rect) -> Vec<Shape> {
    // 線の半分の太さ (四角を内側にする量) と、角を切る弦の位置。 1 px 内側にした角丸 (丸み 2 px) の円弧の両端は、
    // 角から 1 px + 2 px と 1 px の位置にある。 その 2 点を結ぶ弦は、角から (x + y) で 4 px 内側 (= 1 + 3)
    const INSET: f32 = HATCH_WIDTH / 2.0;
    const CHORD: f32 = INSET + BAND_RADIUS as f32;
    let (width, height) = (rect.width(), rect.height());
    let stroke = Stroke::new(HATCH_WIDTH, HATCH_COLOR);
    let mut lines = Vec::new();
    for index in 0u16.. {
        // 左上の角からの (x + y) = √2 × (線に垂直な距離)
        let sum = std::f32::consts::SQRT_2 * (1.0 + HATCH_PERIOD * f32::from(index));
        if sum > width + height - CHORD {
            break;
        }
        if sum < CHORD {
            continue;
        }
        // 中心線上の点は (sum − y, y)。 y の範囲は、1 px 内側の四角と、右上・左下の角の弦で決まる
        let top_y = INSET
            .max(sum - (width - INSET))
            .max((sum - width + CHORD) / 2.0);
        let bottom_y = (height - INSET)
            .min(sum - INSET)
            .min((sum + height - CHORD) / 2.0);
        if bottom_y - top_y < 1e-3 {
            continue;
        }
        lines.push(Shape::line_segment(
            [
                Pos2::new(rect.left() + sum - bottom_y, rect.top() + bottom_y),
                Pos2::new(rect.left() + sum - top_y, rect.top() + top_y),
            ],
            stroke,
        ));
    }
    lines
}

/// 表示するフレーム `first..=last` の、ピッチカーブの音高 (有声でないフレームも F0 のまま `None` を持つ)。
/// 編集値を持つ音符 (`Note::has_render_edit`) を含むフレーズの範囲は、F0 でなく目標のピッチカーブの値にする。
/// 目標は、レンダリングと同じ範囲 (`phrase_render_ranges`。 1 回の描画で 1 回だけまとめて求める) のフレーム
/// (音符の外ののりしろを含む) を表示に写す (範囲の端のつなぎの規則も、のりしろの中のつなぎも、再生と同じになる)。
/// 目標を計算するのは、範囲が表示に入るフレーズだけで、その範囲の長さの窓 (`target_pitch_curve_window`) で計算する。
/// ほかのフレームは F0。 フレーズは `analysis.analysis` (ドラッグの間は仮の版) から読む。
fn curve_cents(
    analysis: &AnalysisView<'_>,
    frames: &AnalysisFrames,
    first: usize,
    last: usize,
) -> Vec<Option<Cents>> {
    curve_cents_with(
        analysis,
        frames,
        first,
        last,
        phrase_render_ranges,
        |phrase, range| target_pitch_curve_window(phrase, frames, range),
    )
}

/// `curve_cents` の計算。 レンダリングの範囲の列を求める `ranges` は 1 回だけ呼び (`FnOnce`)、目標を計算する
/// `compute` は、`ranges` が返すフレーズのうち、範囲が表示 `first..=last` に入るものだけに呼ぶ。
fn curve_cents_with(
    analysis: &AnalysisView<'_>,
    frames: &AnalysisFrames,
    first: usize,
    last: usize,
    ranges: impl FnOnce(&[Arc<Phrase>], FrameCount, u32) -> Vec<(usize, SourceRange)>,
    mut compute: impl FnMut(&Phrase, SourceRange) -> FrameWindow<Option<Cents>>,
) -> Vec<Option<Cents>> {
    let mut cents = frames.f0()[first..=last].to_vec();
    let hop = u64::from(frames.hop());
    let to_frame =
        |source: SourceFrame| usize::try_from(source.0.div_ceil(hop)).unwrap_or(usize::MAX);
    let phrases = &analysis.analysis.phrases;
    for (index, range) in ranges(phrases, analysis.source_frames, analysis.time.sample_rate()) {
        let phrase = &phrases[index];
        // 表示に写すフレームの範囲 (`first_frame..end_frame`)。 レンダリングの範囲 (のりしろを含む) と同じ範囲で、
        // フレーズの音符の外ののりしろでも、レンダリングと同じつなぎを表示する
        let (first_frame, end_frame) = (to_frame(range.start), to_frame(range.end));
        if end_frame <= first || first_frame > last {
            continue;
        }
        let target = compute(phrase, range);
        let target_end = target.first + target.values.len();
        let (from, to) = (target.first.max(first), target_end.min(last + 1));
        if from < to {
            cents[from - first..to - first]
                .copy_from_slice(&target.values[from - target.first..to - target.first]);
        }
    }
    cents
}

/// フレーム `first`〜`last` (両端を含む) のうち、無音の音符の範囲にあるもの。 音符の範囲は元音源の範囲
/// `src.start..src.end` で、レンダラーが無音にする範囲と同じ (フレームの開始位置が範囲の中なら中)。
fn muted_frames(
    analysis: &AnalysisView<'_>,
    frames: &AnalysisFrames,
    first: usize,
    last: usize,
) -> Vec<bool> {
    let mut muted = vec![false; last - first + 1];
    let hop = u64::from(frames.hop());
    let to_frame =
        |source: SourceFrame| usize::try_from(source.0.div_ceil(hop)).unwrap_or(usize::MAX);
    for note in analysis
        .analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .filter(|note| note.muted)
    {
        let (from, to) = (to_frame(note.src.start), to_frame(note.src.end));
        // `from..to` と `first..=last` の重なり
        for index in from.max(first)..to.min(last.saturating_add(1)) {
            muted[index - first] = true;
        }
    }
    muted
}

/// ピッチカーブ: `Voiced` のフレームの音高を結んだ折れ線。 音高は、編集値を持つフレーズでは目標のピッチカーブ、
/// ほかは F0 (`curve_cents`)。 `Voiced` でないフレームで切る。 1 px の列ごとに点を間引く。
/// 無音の音符の範囲のフレームは薄い色 (`MUTED_CURVE_ALPHA`) で描き、通常の色との境で折れ線を分ける
/// (境の線分は、その手前のフレームの色。 分けた 2 本は境のフレームの点を共有して、つながって見える)。
fn paint_curve(
    painter: &Painter,
    view: &VocalEditorView<'_>,
    analysis: &AnalysisView<'_>,
    visible: &VisibleFrames<'_>,
) {
    let VisibleFrames {
        frames,
        first,
        last,
        ..
    } = *visible;
    let area = view.area;
    let [red, green, blue, _] = CURVE_COLOR.to_array();
    let faint_color = Color32::from_rgba_unmultiplied(red, green, blue, MUTED_CURVE_ALPHA);
    let mut run: Vec<(f64, f64)> = Vec::new();
    let flush = |run: &mut Vec<(f64, f64)>, color: Color32| {
        let thinned = thin_curve(run);
        run.clear();
        if thinned.len() >= 2 {
            let points = thinned
                .into_iter()
                .map(|(x, y)| Pos2::new(area.left() + x as f32, area.top() + y as f32))
                .collect();
            painter.add(Shape::line(points, Stroke::new(CURVE_WIDTH, color)));
        }
    };
    let cents = curve_cents(analysis, frames, first, last);
    let muted = muted_frames(analysis, frames, first, last);
    let color_of = |faint: bool| if faint { faint_color } else { CURVE_COLOR };
    // 今の折れ線の色が薄い色か。 折れ線が空のときは意味を持たない
    let mut run_faint = false;
    for index in first..=last {
        match (frames.class()[index], cents[index - first]) {
            (FrameClass::Voiced, Some(pitch)) => {
                let faint = muted[index - first];
                let x = f64::from(visible.x(index) - area.left());
                let point = (x, view.axis.cents_to_y(pitch));
                if !run.is_empty() && faint != run_faint {
                    // 色が変わるフレーム: 境の線分は手前のフレームの色なので、この点を今の折れ線に足して閉じ、
                    // 新しい折れ線を同じ点から始める
                    run.push(point);
                    flush(&mut run, color_of(run_faint));
                }
                run_faint = faint;
                run.push(point);
            }
            _ => flush(&mut run, color_of(run_faint)),
        }
    }
    flush(&mut run, color_of(run_faint));
}

/// 再生位置: タイムラインの再生位置と同じ時刻の 1 px の白い縦線を、`span` (右の領域の部分: 音符の領域か欄) の上端から
/// 下端まで引く。 表示範囲の外と、高さのない `span` には描かない。
fn paint_playhead(painter: &Painter, view: &VocalEditorView<'_>, span: Rect) {
    let x = view.time.time_to_x(view.playhead);
    if (0.0..=view.time.width_px).contains(&x) && span.height() > 0.0 {
        let x = span.left() + x as f32;
        painter.line_segment(
            [Pos2::new(x, span.top()), Pos2::new(x, span.bottom())],
            Stroke::new(PLAYHEAD_WIDTH, PLAYHEAD_COLOR),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use vox_core::{
        AnalysisHash, CurveOverride, CurveSpan, FrameOffset, Layered, OutputSpan, Phrase,
        SourceRange, TimeMapInput, TimeMapParams, TrackFrame, TrackTimebase, VocalAnalysis,
        phrase_render_ranges, resolve_time_map, target_pitch_curve_window,
    };

    use super::*;
    use crate::test_notes::base_note;

    /// 48000 Hz で開始位置補正 `offset` の、時間の編集がないトラックの対応。
    fn plain_time(offset: i64) -> TrackTime {
        let map = resolve_time_map(&TimeMapInput {
            phrases: &[],
            frames: None,
            source_len: FrameCount(28_800_000),
            sample_rate: 48000,
            params: &TimeMapParams::default(),
        });
        TrackTime::new(
            TrackTimebase::new(48000, FrameOffset(offset)),
            Arc::new(map),
        )
    }

    fn span(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    /// 識別子 1、出力の `start` から `len` フレーム (48000 Hz。 元音源の範囲も同じ)、中心 `center` セントの音符。
    fn note_at(start: i64, len: u64, center: f64) -> Note {
        let basic = base_note(1, start as u64, len);
        Note {
            center: Layered {
                base: Cents(center),
                ..basic.center
            },
            ..basic
        }
    }

    /// 領域は左上が (100, 50)、幅 1000、高さ 400。 横は 100 px/秒で表示開始 0 秒、縦は 19 px/半音で上端から。
    fn body_rect_of(note: &Note) -> Rect {
        body_rect_with_offset(note, 0)
    }

    /// `body_rect_of` と同じ領域に、開始位置補正 `offset` (サンプル) のトラックの音符を置いた四角。 解決した後の範囲は、
    /// 音符の値のとおり。
    fn body_rect_with_offset(note: &Note, offset: i64) -> Rect {
        body_rect_at(note, note.timing.effective(), offset)
    }

    /// `body_rect_of` と同じ領域に、解決した後の範囲が `span` の音符を置いた四角。
    fn body_rect_at(note: &Note, span: OutputSpan, offset: i64) -> Rect {
        let time = TimeAxis {
            start_sec: Seconds(0.0),
            pixels_per_second: 100.0,
            width_px: 1000.0,
        };
        let axis = PitchAxis::new();
        let geometry = NoteGeometry {
            area: Rect::from_min_size(Pos2::new(100.0, 50.0), egui::vec2(1000.0, 400.0)),
            time: &time,
            axis: &axis,
        };
        note_body_rect(&geometry, &plain_time(offset), note, span)
    }

    #[test]
    fn note_body_rect_is_the_resolved_span_by_16_px_around_the_center_pitch() {
        // 1.0〜1.5 秒 = 領域の左端 100 から x 100〜150 (画面の x 200〜250)、中心 6000 セント = y (10850 − 6000) ÷ 100 × 19 = 921.5
        let note = note_at(48000, 24000, 6000.0);
        let rect_at = |left: f32, right: f32| {
            Rect::from_min_max(
                Pos2::new(left, 50.0 + 921.5 - 8.0),
                Pos2::new(right, 50.0 + 921.5 + 8.0),
            )
        };
        assert_eq!(body_rect_of(&note), rect_at(200.0, 250.0));
        // 解決した後の範囲が音符の値と違えば、解決した後の範囲に置く (1.2〜1.4 秒)
        assert_eq!(
            body_rect_at(&note, span(57600, 9600), 0),
            rect_at(220.0, 240.0)
        );
    }

    #[test]
    fn note_body_rect_adds_the_track_offset_to_the_note_time() {
        // 音符は 1.0〜1.5 秒 (時刻 48000、長さ 24000)。 100 px/秒で、補正 0 の x は 200〜250
        let note = note_at(48000, 24000, 6000.0);
        let y = (50.0 + 921.5 - 8.0, 50.0 + 921.5 + 8.0);
        let rect_at =
            |left: f32, right: f32| Rect::from_min_max(Pos2::new(left, y.0), Pos2::new(right, y.1));
        // 補正が 0 でないと、補正の分 (4800 サンプル = 0.1 秒 = 10 px) だけ横へずれ、長さは変わらない
        assert_eq!(body_rect_with_offset(&note, 0), rect_at(200.0, 250.0));
        assert_eq!(body_rect_with_offset(&note, 4800), rect_at(210.0, 260.0));
        assert_eq!(body_rect_with_offset(&note, -4800), rect_at(190.0, 240.0));
        // 1500 サンプル = 3.125 px
        assert_eq!(
            body_rect_with_offset(&note, 1500),
            rect_at(203.125, 253.125)
        );
        // 補正で、音符の時刻が 0 より小さい位置に来ても、補正を足した位置に置く
        let early = note_at(2400, 24000, 6000.0);
        assert_eq!(body_rect_with_offset(&early, 0), rect_at(105.0, 155.0));
        assert_eq!(body_rect_with_offset(&early, -4800), rect_at(95.0, 145.0));
        assert_eq!(body_rect_with_offset(&early, -7200), rect_at(90.0, 140.0));
    }

    #[test]
    fn note_body_rect_adds_the_track_offset_to_the_resolved_span() {
        let mut note = note_at(48000, 24000, 6000.0);
        note.timing.manual = Some(span(52800, 12000));
        // 手の値 1.1〜1.35 秒が限界で 1.05〜1.3 秒 (x 205〜230) に解決した音符に、補正 4800 サンプル (10 px) を足す
        let rect = body_rect_at(&note, span(50400, 12000), 4800);
        assert_eq!(rect.left(), 215.0);
        assert_eq!(rect.right(), 240.0);
    }

    #[test]
    fn e3_note_body_rect_of_a_held_note_sits_at_the_analyzed_pitch() {
        let plain = body_rect_of(&note_at(48000, 24000, 6000.0));
        let mut held = note_at(48000, 24000, 6000.0);
        held.muted = true;
        held.center.auto = Some(Cents(5900.0));
        held.pitch_correction_held = true;
        assert_eq!(body_rect_of(&held), plain);
        // 印がなければ auto の位置 (19 px 下)
        held.pitch_correction_held = false;
        assert_eq!(body_rect_of(&held).center().y, plain.center().y + 19.0);
    }
    #[test]
    fn note_body_rect_is_not_cut_at_the_area() {
        // 100 秒 = x 10000 (領域の右端 1100 の遥か外)。 縦も領域の外 (y 971.5 は領域の下端 450 より下)。 切らずにそのまま返す
        let rect = body_rect_of(&note_at(4_800_000, 48000, 6000.0));
        assert_eq!(rect.left(), 10100.0);
        assert_eq!(rect.right(), 10200.0);
        assert_eq!(rect.height(), 16.0);
        assert_eq!(rect.center().y, 971.5);
    }

    /// 4 頂点が `expected` と 1e-4 以内で一致するか。
    fn assert_points_near(actual: [Pos2; 4], expected: [(f32, f32); 4], what: &str) {
        for (index, (point, (x, y))) in actual.iter().zip(expected).enumerate() {
            assert!(
                (point.x - x).abs() < 1e-4 && (point.y - y).abs() < 1e-4,
                "{what}: 頂点 {index} は ({x}, {y}) のはずが {point:?} (全体 {actual:?})"
            );
        }
    }

    #[test]
    fn manual_line_points_of_an_unselected_note_sit_3_to_1_px_above_the_bottom() {
        // 本体 x 100〜200、y 40〜56 (r = 3)。 線は y 53〜55。 下の左右は角の弧の内側へ寄る (inset(1) = 3 − √5)
        let body = Rect::from_min_max(Pos2::new(100.0, 40.0), Pos2::new(200.0, 56.0));
        assert_points_near(
            manual_line_points(body, false),
            [
                (100.0, 53.0),
                (200.0, 53.0),
                (199.236_07, 55.0),
                (100.763_93, 55.0),
            ],
            "選んでいない音符",
        );
    }

    #[test]
    fn manual_line_points_of_a_selected_note_sit_4_to_2_px_above_the_bottom() {
        // 線は y 52〜54。 inset(2) = 3 − √8
        let body = Rect::from_min_max(Pos2::new(100.0, 40.0), Pos2::new(200.0, 56.0));
        assert_points_near(
            manual_line_points(body, true),
            [
                (100.0, 52.0),
                (200.0, 52.0),
                (199.828_43, 54.0),
                (100.171_57, 54.0),
            ],
            "選んだ音符",
        );
    }

    #[test]
    fn manual_line_points_of_a_1_px_wide_body_stay_on_the_body_edges() {
        // 幅 1 px の本体は、角の丸みの実効値 r = 0.5。 頂点が左右で交差せず、4 点とも本体の左右の端に乗る
        let body = Rect::from_min_max(Pos2::new(100.0, 40.0), Pos2::new(101.0, 56.0));
        assert_points_near(
            manual_line_points(body, false),
            [(100.0, 53.0), (101.0, 53.0), (101.0, 55.0), (100.0, 55.0)],
            "幅 1 px",
        );
    }

    #[test]
    fn loudness_graph_height_is_linear_between_minus_60_and_0_db() {
        // 境の両側: −60 は 0、−59 は 56 ÷ 60 = 0.93333、0 は 56、+6 も 56 (上端で止める)
        let cases: [(f32, f32); 6] = [
            (-60.0, 0.0),
            (-59.0, 0.93333),
            (-30.0, 28.0),
            (0.0, 56.0),
            (6.0, 56.0),
            (-120.0, 0.0),
        ];
        for (db, expected) in cases {
            let actual = loudness_graph_height(db);
            assert!(
                (actual - expected).abs() < 1e-4,
                "{db} dB の高さ {actual} は {expected} のはず"
            );
        }
    }

    #[test]
    fn loudness_graph_height_is_zero_for_non_finite_values() {
        assert_eq!(loudness_graph_height(f32::NEG_INFINITY), 0.0);
        assert_eq!(loudness_graph_height(f32::NAN), 0.0);
    }

    #[test]
    fn black_keys_are_the_pitch_classes_1_3_6_8_10() {
        let black: Vec<i32> = (60..72).filter(|midi| is_black_key(*midi)).collect();
        assert_eq!(black, [61, 63, 66, 68, 70]);
        // 範囲の端 (21 = A0 は白鍵、22 = A#0 は黒鍵、108 = C8 は白鍵)
        assert!(!is_black_key(21));
        assert!(is_black_key(22));
        assert!(!is_black_key(108));
    }

    #[test]
    fn only_c_rows_have_an_octave_name_with_midi_60_as_c4() {
        assert_eq!(octave_name(60), Some("C4".to_string()));
        assert_eq!(octave_name(48), Some("C3".to_string()));
        assert_eq!(octave_name(24), Some("C1".to_string()));
        assert_eq!(octave_name(108), Some("C8".to_string()));
        assert_eq!(octave_name(61), None);
        assert_eq!(octave_name(59), None);
        assert_eq!(octave_name(21), None);
    }

    #[test]
    fn hover_text_origin_is_the_pointer_plus_14_18_when_it_fits() {
        let bounds = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 800.0));
        let size = egui::vec2(100.0, 21.0);
        assert_eq!(
            hover_text_origin(Pos2::new(200.0, 300.0), size, bounds),
            Pos2::new(214.0, 318.0)
        );
        // 右端・下端にちょうど収まる (886 + 14 + 100 = 1000、761 + 18 + 21 = 800)
        assert_eq!(
            hover_text_origin(Pos2::new(886.0, 761.0), size, bounds),
            Pos2::new(900.0, 779.0)
        );
    }

    #[test]
    fn hover_text_origin_shifts_left_and_up_to_stay_inside_the_bounds() {
        let bounds = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 800.0));
        let size = egui::vec2(100.0, 21.0);
        // 右端を 1 px 超える (887 + 14 + 100 = 1001) → x は 900。 下端を 1 px 超える (762 + 18 + 21 = 801) → y は 779
        assert_eq!(
            hover_text_origin(Pos2::new(887.0, 300.0), size, bounds),
            Pos2::new(900.0, 318.0)
        );
        assert_eq!(
            hover_text_origin(Pos2::new(200.0, 762.0), size, bounds),
            Pos2::new(214.0, 779.0)
        );
        // 隅
        assert_eq!(
            hover_text_origin(Pos2::new(999.0, 799.0), size, bounds),
            Pos2::new(900.0, 779.0)
        );
        // 内容の四角が原点でないとき
        let moved = Rect::from_min_max(Pos2::new(50.0, 60.0), Pos2::new(550.0, 460.0));
        assert_eq!(
            hover_text_origin(Pos2::new(540.0, 450.0), size, moved),
            Pos2::new(450.0, 439.0)
        );
    }

    #[test]
    fn hover_text_origin_does_not_leave_the_bounds_on_the_left_or_top() {
        let bounds = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 800.0));
        let size = egui::vec2(100.0, 21.0);
        // 左端・上端にちょうど収まる (-14 + 14 = 0、-18 + 18 = 0)
        assert_eq!(
            hover_text_origin(Pos2::new(-14.0, -18.0), size, bounds),
            Pos2::new(0.0, 0.0)
        );
        assert_eq!(
            hover_text_origin(Pos2::new(-15.0, 300.0), size, bounds),
            Pos2::new(0.0, 318.0)
        );
        assert_eq!(
            hover_text_origin(Pos2::new(200.0, -19.0), size, bounds),
            Pos2::new(214.0, 0.0)
        );
        // 内容の四角が原点でないとき
        let moved = Rect::from_min_max(Pos2::new(50.0, 60.0), Pos2::new(550.0, 460.0));
        assert_eq!(
            hover_text_origin(Pos2::new(-500.0, -500.0), size, moved),
            Pos2::new(50.0, 60.0)
        );
    }

    /// 大きさ `screen` のウィンドウに `text` のドラッグの文を描き、(背景の四角, 文字の図形) を返す。
    fn wrapped_hover_shapes(
        screen: egui::Vec2,
        text: &str,
    ) -> Option<(Rect, egui::epaint::TextShape)> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint_wrapped_hover_text(ui.ctx(), Pos2::new(10.0, 10.0), text);
        });
        // 描画の器がないので、フォントのテクスチャの差分は使わずに捨てる
        output.textures_delta.clear();
        let shapes = std::mem::take(&mut output.shapes);
        let drawn = shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Text(shape) if shape.galley.text() == text => Some(shape.clone()),
            _ => None,
        })?;
        let background = shapes.iter().find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if shape.rect.contains(drawn.pos) => Some(shape.rect),
            _ => None,
        })?;
        Some((background, drawn))
    }

    /// 理由 9 の文 (長い 1 行)。
    const LONG_REASON: &str = "曲の頭との間が足りないため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。";

    #[test]
    fn a_long_drag_text_wraps_at_420_px_and_stays_whole() {
        // ここの egui には日本語の字形がなく、代わりの字形は細い。 420 px を必ず超えるように 3 回つなぐ
        let text = LONG_REASON.repeat(3);
        let found = wrapped_hover_shapes(egui::vec2(1400.0, 800.0), &text);
        assert!(found.is_some(), "文と背景を描く");
        let Some((background, drawn)) = found else {
            return;
        };
        let width = drawn.galley.size().x;
        // 折り返した行は 420 px の近くまで詰まる
        assert!((380.0..=420.0).contains(&width), "幅 {width}");
        assert!(drawn.galley.rows.len() >= 2, "折り返す");
        assert!(!drawn.galley.elided, "省略しない");
        let joined: String = drawn.galley.rows.iter().map(|row| row.text()).collect();
        assert_eq!(joined, text, "全文が出る");
        // 背景は文字の外側に 横 6 px・縦 4 px
        assert_eq!(
            background.size(),
            drawn.galley.size() + egui::vec2(12.0, 8.0)
        );
    }

    #[test]
    fn a_long_drag_text_fits_a_narrow_window() {
        let screen = egui::vec2(200.0, 400.0);
        let found = wrapped_hover_shapes(screen, LONG_REASON);
        assert!(found.is_some(), "文と背景を描く");
        let Some((background, drawn)) = found else {
            return;
        };
        // ウィンドウの内容の幅 200 から左右の余白 12 を引いた 188 px で折り返す
        let width = drawn.galley.size().x;
        assert!((150.0..=188.0).contains(&width), "幅 {width}");
        assert!(
            background.left() >= 0.0 && background.right() <= screen.x,
            "背景 {background:?} はウィンドウの中"
        );
        let joined: String = drawn.galley.rows.iter().map(|row| row.text()).collect();
        assert_eq!(joined, LONG_REASON, "全文が出る");
    }

    #[test]
    fn hovered_note_picks_the_last_drawn_body_that_contains_the_point_edges_included() {
        let rects = [
            (
                NoteId(1),
                Rect::from_min_max(Pos2::new(100.0, 30.0), Pos2::new(150.0, 46.0)),
            ),
            (
                NoteId(2),
                Rect::from_min_max(Pos2::new(120.0, 36.0), Pos2::new(170.0, 52.0)),
            ),
        ];
        // 重なり: 後ろの 2
        assert_eq!(
            hovered_note(&rects, Pos2::new(130.0, 40.0)),
            Some(NoteId(2))
        );
        // 1 だけ
        assert_eq!(
            hovered_note(&rects, Pos2::new(110.0, 32.0)),
            Some(NoteId(1))
        );
        // 端を含む (1 の左上、2 の右下)
        assert_eq!(
            hovered_note(&rects, Pos2::new(100.0, 30.0)),
            Some(NoteId(1))
        );
        assert_eq!(
            hovered_note(&rects, Pos2::new(170.0, 52.0)),
            Some(NoteId(2))
        );
        // 外
        assert_eq!(hovered_note(&rects, Pos2::new(99.0, 30.0)), None);
        assert_eq!(hovered_note(&rects, Pos2::new(171.0, 52.0)), None);
        assert_eq!(hovered_note(&rects, Pos2::new(170.0, 53.0)), None);
        assert_eq!(hovered_note(&[], Pos2::new(130.0, 40.0)), None);
    }

    /// 48000 Hz、ホップ 240、`len` フレームの全フレーム有声の解析のフレーム。 F0 は `f0_of(フレーム番号)` セント、ドリフトは 0。
    fn voiced_frames(len: usize, f0_of: impl Fn(usize) -> f64) -> AnalysisFrames {
        AnalysisFrames::new(
            48000,
            240,
            1,
            (0..len).map(|index| Some(Cents(f0_of(index)))).collect(),
            vec![Some(Cents(0.0)); len],
            vec![1.0; len],
            vec![-20.0; len],
            vec![FrameClass::Voiced; len],
        )
        .unwrap()
    }

    /// 元音源の `start..end` にある、中心音高の手動値 (6100 セント、解析値は 6000) を持つ音符。
    fn edited_note(id: u64, start: u64, end: u64) -> Note {
        let mut note = note_at(0, end - start, 6000.0);
        note.id = NoteId(id);
        note.src = SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        };
        note.center.manual = Some(Cents(6100.0));
        note
    }

    fn phrase_of(notes: Vec<Note>) -> Arc<Phrase> {
        Arc::new(Phrase::new(notes).unwrap())
    }

    fn analysis_of(phrases: Vec<Arc<Phrase>>) -> VocalAnalysis {
        VocalAnalysis {
            frames: AnalysisHash([0; 32]),
            phrases,
            next_note_id: NoteId(1_000_000),
        }
    }

    /// 表示 `first = 1000`、`last = 1999` (ホップ 240、のりしろ 960 サンプル = 4 フレーム) で、`notes` だけを持つ曲の
    /// `curve_cents_with` が目標を計算したフレーズの範囲の列と、`ranges` を呼んだ回数。
    fn computed_ranges(phrases: Vec<Arc<Phrase>>) -> (Vec<(u64, u64)>, usize) {
        let frames = voiced_frames(3200, |_| 6000.0);
        let analysis = analysis_of(phrases);
        let view = AnalysisView {
            time: plain_time(0),
            source_frames: FrameCount(3200 * 240),
            analysis: &analysis,
            frames: Some(&frames),
        };
        let mut ranges_calls = 0;
        let mut computed = Vec::new();
        let cents = curve_cents_with(
            &view,
            &frames,
            1000,
            1999,
            |phrases, source_frames, sample_rate| {
                ranges_calls += 1;
                phrase_render_ranges(phrases, source_frames, sample_rate)
            },
            |phrase, range| {
                computed.push((range.start.0, range.end.0));
                target_pitch_curve_window(phrase, &frames, range)
            },
        );
        assert_eq!(cents.len(), 1000);
        (computed, ranges_calls)
    }

    #[test]
    fn curve_cents_computes_only_visible_phrases() {
        // 表示のフレーム 1000..=1999 は、サンプルの 240000..480000。 範囲は音符の前後 960 サンプル (4 フレーム) ずつ。
        struct Case {
            label: &'static str,
            /// 音符の始まりと終わり (サンプル)
            note: (u64, u64),
            /// 期待する計算した範囲 (なければ空)
            expected: &'static [(u64, u64)],
        }
        let cases = [
            // 範囲の最後のフレーム (end_frame - 1) が 999: 範囲の終わり 240000 = フレーム 1000 の始まり
            Case {
                label: "最後のフレームが 999",
                note: (236_640, 239_040),
                expected: &[],
            },
            // 最後のフレームが 1000: 範囲の終わり 240240
            Case {
                label: "最後のフレームが 1000",
                note: (236_880, 239_280),
                expected: &[(235_920, 240_240)],
            },
            // 範囲の最初のフレームが 2000: 範囲の始まり 480000
            Case {
                label: "最初のフレームが 2000",
                note: (480_960, 483_360),
                expected: &[],
            },
            // 最初のフレームが 1999: 範囲の始まり 479760
            Case {
                label: "最初のフレームが 1999",
                note: (480_720, 483_120),
                expected: &[(479_760, 484_080)],
            },
            // のりしろだけが表示に入る: 音符は表示の外 (前) で、のりしろが表示の最初のフレーム (1000) に掛かる
            Case {
                label: "のりしろだけが表示に入る",
                note: (230_000, 239_280),
                expected: &[(229_040, 240_240)],
            },
        ];
        for Case {
            label,
            note: (start, end),
            expected,
        } in cases
        {
            let (computed, ranges_calls) =
                computed_ranges(vec![phrase_of(vec![edited_note(1, start, end)])]);
            assert_eq!(computed, expected, "{label}");
            assert_eq!(ranges_calls, 1, "{label}: 範囲は 1 回だけ求める");
        }
    }

    #[test]
    fn curve_cents_does_not_compute_phrases_outside_the_range_list() {
        // 範囲の列に入らないフレーズ (手で直した値は持つが、音を作り直す編集値のない、開始位置だけを直したフレーズ) は、
        // 表示に入っても計算しない
        let mut timing_only = edited_note(1, 300_000, 310_000);
        timing_only.center.manual = None;
        timing_only.timing.manual = Some(OutputSpan {
            start: TrackFrame(300_000),
            len: FrameCount(10_000),
        });
        let edited = edited_note(2, 400_000, 410_000);
        let (computed, ranges_calls) =
            computed_ranges(vec![phrase_of(vec![timing_only]), phrase_of(vec![edited])]);
        assert_eq!(computed, vec![(399_040, 410_960)]);
        assert_eq!(ranges_calls, 1);
    }

    /// 変更の前の `curve_cents` と同じ計算 (フレーズごとに `phrase_render_range` と全体の長さの目標を求める)。
    /// 本番の 2 つの経路 (フレーズごとの範囲と全体の長さ / 範囲の列と窓) の差分を確かめるための比較対象で、
    /// 範囲の規則と核の退行は vox-render の `plan.rs`・`target.rs` のテストが確かめる。
    fn reference_curve_cents(
        analysis: &AnalysisView<'_>,
        frames: &AnalysisFrames,
        first: usize,
        last: usize,
    ) -> Vec<Option<Cents>> {
        let mut cents = frames.f0()[first..=last].to_vec();
        let hop = u64::from(frames.hop());
        let to_frame = |source: SourceFrame| source.0.div_ceil(hop) as usize;
        for (index, phrase) in analysis.analysis.phrases.iter().enumerate() {
            if !phrase.notes().iter().any(Note::has_render_edit) {
                continue;
            }
            let range = vox_core::phrase_render_range(
                &analysis.analysis.phrases,
                index,
                analysis.source_frames,
                analysis.time.sample_rate(),
            );
            let (first_frame, end_frame) = (to_frame(range.start), to_frame(range.end));
            if end_frame <= first || first_frame > last {
                continue;
            }
            let target = vox_core::target_pitch_curve_in(phrase, frames, range);
            let (from, to) = (first_frame.max(first), end_frame.min(last + 1));
            cents[from - first..to - first].copy_from_slice(&target[from..to]);
        }
        cents
    }

    #[test]
    fn curve_cents_matches_the_whole_length_computation_for_every_visible_range() {
        // 描いたカーブを持つフレーズ、近い 2 つのフレーズ (のりしろが縮む)、音源の終わりで切られるフレーズ、音符だけの手動値
        let frames = voiced_frames(3200, |index| 6000.0 + 7.0 * (index as f64 * 0.31).sin());
        let mut drawn = edited_note(1, 100_000, 140_000);
        let points = [(110_000, 40.0), (120_000, -30.0), (130_000, 20.0)]
            .map(|(time, relative)| (SourceFrame(time), Cents(relative)))
            .to_vec();
        drawn.curve_override = CurveOverride::new(
            vec![CurveSpan::new(points).unwrap()],
            SourceRange {
                start: SourceFrame(100_000),
                end: SourceFrame(140_000),
            },
        );
        let analysis = analysis_of(vec![
            phrase_of(vec![drawn]),
            phrase_of(vec![edited_note(2, 141_000, 200_000)]),
            phrase_of(vec![edited_note(3, 400_000, 450_000)]),
            phrase_of(vec![edited_note(4, 760_000, 790_000)]),
        ]);
        let view = AnalysisView {
            time: plain_time(0),
            source_frames: FrameCount(3200 * 240),
            analysis: &analysis,
            frames: Some(&frames),
        };
        for (first, last) in [
            (0, 3199),
            (400, 410),
            (410, 420),
            (580, 590),
            (1000, 1999),
            (1660, 1670),
            (1665, 1667),
            (3190, 3199),
        ] {
            let actual = curve_cents(&view, &frames, first, last);
            let expected = reference_curve_cents(&view, &frames, first, last);
            assert_eq!(actual.len(), expected.len());
            for (offset, (actual, expected)) in actual.iter().zip(&expected).enumerate() {
                assert_eq!(
                    actual.map(|cents| cents.0.to_bits()),
                    expected.map(|cents| cents.0.to_bits()),
                    "表示 {first}..={last} のフレーム {}",
                    first + offset
                );
            }
        }
    }

    /// 10 分の曲 (120_000 フレーム) の、手で直した 120 個のフレーズ (どれも 2 つの音符。 1 つ目に描いたカーブ) で、
    /// 全体 (`first = 0`、`last = 119_999`) を表示する `curve_cents` の計算を、21 回測った中央値・最大・最小。
    fn measure_curve_cents_of_a_10_minute_song() -> (Duration, Duration, Duration) {
        let frames = voiced_frames(120_000, |index| 6000.0 + 3.0 * (index as f64 * 0.05).sin());
        let phrases: Vec<Arc<Phrase>> = (0..120u64)
            .map(|k| {
                let base = 240_000 * k;
                let mut first = edited_note(2 * k + 1, base, base + 96_000);
                let src = first.src;
                let points = [(24_000, 50.0), (48_000, -50.0), (72_000, 50.0)]
                    .map(|(offset, relative)| (SourceFrame(base + offset), Cents(relative)))
                    .to_vec();
                first.curve_override =
                    CurveOverride::new(vec![CurveSpan::new(points).unwrap()], src);
                assert!(first.curve_override.is_some());
                let second = edited_note(2 * k + 2, base + 96_000, base + 192_000);
                phrase_of(vec![first, second])
            })
            .collect();
        let analysis = analysis_of(phrases);
        let view = AnalysisView {
            time: plain_time(0),
            source_frames: FrameCount(28_800_000),
            analysis: &analysis,
            frames: Some(&frames),
        };
        // 予熱
        std::hint::black_box(curve_cents(&view, &frames, 0, 119_999));
        let mut times: Vec<Duration> = (0..21)
            .map(|_| {
                let started = Instant::now();
                std::hint::black_box(curve_cents(&view, &frames, 0, 119_999));
                started.elapsed()
            })
            .collect();
        times.sort();
        (times[10], times[20], times[0])
    }

    /// 計測のテスト (release で実行する): `cargo test -p vox-app --release -- --ignored v5_curve_cents`。
    /// 表示に入るフレーズだけを範囲の長さで計算するので、曲の長さに依らず中央値が 4 ms 以下になる。
    #[test]
    #[ignore = "計測のテスト。 release で `-- --ignored` を付けて実行する"]
    fn v5_curve_cents_of_a_10_minute_song_with_120_edited_phrases() {
        let (median, max, min) = measure_curve_cents_of_a_10_minute_song();
        println!("V5: 中央値 {median:?}、最大 {max:?}、最小 {min:?}");
        assert!(
            median <= Duration::from_millis(4),
            "中央値 {median:?} (最大 {max:?}、最小 {min:?}) が 4 ms を超えた"
        );
    }

    /// 10 分の曲 (48000 Hz、ホップ 240、120_000 フレーム) に 3000 個の音符を置き、全部に音符ごとに違う手の値を持たせた場面。
    fn timed_10_minute_song() -> (AnalysisFrames, VocalAnalysis, TrackTime) {
        // 40 フレーム (9600 サンプル) の繰り返し: 有声 30 (音符)、無声 2、無音 8
        let class: Vec<FrameClass> = (0..120_000)
            .map(|index| match index % 40 {
                0..30 => FrameClass::Voiced,
                30..32 => FrameClass::Unvoiced,
                _ => FrameClass::Silence,
            })
            .collect();
        let frames = AnalysisFrames::new(
            48000,
            240,
            1,
            class
                .iter()
                .enumerate()
                .map(|(index, class)| {
                    (*class == FrameClass::Voiced)
                        .then(|| Cents(6000.0 + 30.0 * (index as f64 * 0.05).sin()))
                })
                .collect(),
            vec![Some(Cents(0.0)); 120_000],
            vec![1.0; 120_000],
            class
                .iter()
                .map(|class| match class {
                    FrameClass::Voiced => -20.0,
                    FrameClass::Unvoiced => -35.0,
                    FrameClass::Silence => -80.0,
                })
                .collect(),
            class.clone(),
        )
        .unwrap();
        let notes: Vec<Note> = (0..3000u64)
            .map(|k| {
                let start = 9600 * k;
                let mut note = note_at(start as i64, 7200, 6000.0);
                note.id = NoteId(k + 1);
                note.timing.manual = Some(OutputSpan {
                    start: TrackFrame(start as i64 + (k * 37 % 1201) as i64 - 600),
                    len: FrameCount(7200 - k * 11 % 401),
                });
                note
            })
            .collect();
        let analysis = analysis_of(
            notes
                .chunks(10)
                .map(|chunk| phrase_of(chunk.to_vec()))
                .collect(),
        );
        let map = resolve_time_map(&TimeMapInput {
            phrases: &analysis.phrases,
            frames: Some(&frames),
            source_len: FrameCount(28_800_000),
            sample_rate: 48000,
            params: &TimeMapParams::default(),
        });
        let time = TrackTime::new(TrackTimebase::new(48000, FrameOffset(0)), Arc::new(map));
        (frames, analysis, time)
    }

    /// `run` を 21 回測った中央値。 1 回目の前に予熱する。
    fn median_of_21(mut run: impl FnMut() -> Duration) -> Duration {
        run();
        let mut times: Vec<Duration> = (0..21).map(|_| run()).collect();
        times.sort();
        times[10]
    }

    /// `timed_10_minute_song` を、左端が `start_sec` 秒、拡大率 `pixels_per_second`、幅 1600 px で表示する場面を `run` に渡す。
    /// `with_frames` が偽なら、解析のフレームがない (カーブ・グラフ・無声区間の帯を描かない) 場面。
    fn with_timed_song_view(
        start_sec: f64,
        pixels_per_second: f64,
        with_frames: bool,
        run: impl FnOnce(&VocalEditorView<'_>),
    ) {
        let (frames, analysis, time) = timed_10_minute_song();
        // 左端を小数にして、領域の左端を足す前と後の x が丸めで違う場面にする
        let area = Rect::from_min_size(Pos2::new(100.3, 50.0), egui::vec2(1600.0, 400.0));
        let graph = Rect::from_min_size(
            Pos2::new(100.3, 450.0),
            egui::vec2(1600.0, LOUDNESS_GRAPH_HEIGHT),
        );
        let axis_time = TimeAxis {
            start_sec: Seconds(start_sec),
            pixels_per_second,
            width_px: 1600.0,
        };
        let mut axis = PitchAxis::new();
        axis.set_view_height(400.0);
        axis.center_on(Cents(6000.0), 400.0);
        let selected = BTreeSet::new();
        run(&VocalEditorView {
            keys: None,
            area,
            graph: Some(graph),
            graph_keys: None,
            axis: &axis,
            time: &axis_time,
            playhead: Seconds(0.0),
            show_curve: true,
            grid_lines: &[],
            analysis: Some(AnalysisView {
                time,
                source_frames: FrameCount(28_800_000),
                analysis: &analysis,
                frames: with_frames.then_some(&frames),
            }),
            selected: &selected,
            band: None,
            checked: None,
            overlays: &[],
            reference: None,
            key_frame: None,
            onset_lines: false,
            snap_line: None,
        });
    }

    #[test]
    fn visible_frames_keep_the_same_positions_as_the_one_by_one_conversion() {
        // 途中の拡大した表示、全体の表示 (最後のフレームの次まで持つ)
        for (start_sec, pixels_per_second) in [(123.45, 100.0), (0.0, 1600.0 / 600.0)] {
            with_timed_song_view(start_sec, pixels_per_second, true, |view| {
                let analysis = view.analysis.as_ref().unwrap();
                let frames = analysis.frames.unwrap();
                let visible = VisibleFrames::new(view, analysis).unwrap();
                assert_eq!(
                    (visible.first, visible.last),
                    visible_frames(view, &analysis.time, frames).unwrap()
                );
                for index in visible.first..=visible.last + 1 {
                    let source = SourceFrame(index as u64 * u64::from(frames.hop()));
                    let seconds = analysis.time.seconds_at_source(source);
                    assert_eq!(
                        visible.offset_x(index).to_bits(),
                        (view.time.time_to_x(seconds) as f32).to_bits(),
                        "フレーム {index}"
                    );
                    assert_eq!(
                        visible.x(index).to_bits(),
                        view.geometry().x(seconds).to_bits(),
                        "フレーム {index}"
                    );
                }
            });
        }
    }

    /// 全体の表示の `paint` の時間の中央値。
    fn measure_paint_of_timed_song(with_frames: bool) -> Duration {
        let mut median = Duration::ZERO;
        with_timed_song_view(0.0, 1600.0 / 600.0, with_frames, |view| {
            let ctx = egui::Context::default();
            median = median_of_21(|| {
                let mut elapsed = Duration::ZERO;
                let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let started = Instant::now();
                    paint(ui, view);
                    elapsed = started.elapsed();
                });
                elapsed
            });
        });
        median
    }

    /// 計測のテスト (release で実行する): `cargo test -p vox-app --release -- --ignored v5_frame_positions --nocapture`。
    /// 全音符に手の値がある 10 分の曲の全体を表示しても、フレームの位置は時間マップの 1 回の走査で求まるので、中央値が
    /// 4 ms 以下になる (フレームごとに区分を二分探索していたときは、描画 1 回の写す計算が約 39 ms)。
    #[test]
    #[ignore = "計測のテスト。 release で `-- --ignored` を付けて実行する"]
    fn v5_frame_positions_of_a_10_minute_song_with_3000_timed_notes() {
        let mut median = Duration::ZERO;
        with_timed_song_view(0.0, 1600.0 / 600.0, true, |view| {
            let analysis = view.analysis.as_ref().unwrap();
            median = median_of_21(|| {
                let started = Instant::now();
                std::hint::black_box(VisibleFrames::new(view, analysis).map(|v| v.offsets));
                started.elapsed()
            });
        });
        println!("フレームの位置: 中央値 {median:?}");
        println!(
            "paint (フレームあり): 中央値 {:?}",
            measure_paint_of_timed_song(true)
        );
        println!(
            "paint (フレームなし): 中央値 {:?}",
            measure_paint_of_timed_song(false)
        );
        assert!(
            median <= Duration::from_millis(4),
            "中央値 {median:?} が 4 ms を超えた"
        );
    }
}
