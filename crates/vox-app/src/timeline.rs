//! タイムラインの状態・入力・描画。
//!
//! 座標の変換はすべて `Viewport` に任せる。 x は表示幅の左端を 0 とする px。
//! 入力 (ホイール・押す・動かす・離す) は egui の型を持たずに状態を変え、描画は状態を読むだけにする。

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, vec2};
use vox_core::{
    FrameOffset, PeakSource, Seconds, Source, SourceFrame, TrackId, TrackTimebase, WaveformPeaks,
    select_level, visible_range,
};

use crate::interaction::{
    DragTracker, Gesture, Surface, TimeSelection, TimelineEdit, resolve_gesture,
};
use crate::ruler::visible_ticks;
use crate::viewport::{
    LANE_HEIGHT, RULER_HEIGHT, SCROLLBAR_HEIGHT, Viewport, amplitude_to_y,
    vertical_scroll_by_notches, vertical_scroll_clamp,
};
use crate::wheel::{WheelAccumulator, WheelDelta, WheelModifiers};

/// 波形の色。
pub const WAVEFORM_COLOR: Color32 = Color32::from_rgb(110, 190, 240);
/// 再生位置の縦線の色。
pub const PLAYHEAD_COLOR: Color32 = Color32::from_rgb(240, 80, 80);
/// 時間ルーラーの目盛りの色。
pub const TICK_COLOR: Color32 = Color32::from_rgb(170, 170, 120);

const RULER_BACKGROUND: Color32 = Color32::from_gray(38);
const LANE_BACKGROUND: Color32 = Color32::from_gray(24);
const LANE_BACKGROUND_ALT: Color32 = Color32::from_gray(30);
const LANE_SEPARATOR: Color32 = Color32::from_gray(50);
/// 参照切れの理由の文を出す位置の余白 (px) と色。
const LANE_NOTE_PADDING: f32 = 8.0;
const LANE_NOTE_COLOR: Color32 = Color32::from_rgb(230, 120, 100);
const SCROLLBAR_GROOVE: Color32 = Color32::from_gray(34);
const SCROLLBAR_THUMB: Color32 = Color32::from_gray(110);
const SELECTION_FILL: Color32 = Color32::from_rgba_premultiplied(40, 70, 110, 90);
const TICK_LABEL_COLOR: Color32 = Color32::from_gray(200);
/// 目盛りの線の長さ (px)。
const TICK_LENGTH: f32 = 8.0;
/// 波形の 1 本の線の最小の長さ (px)。 振幅が 0 のところも線にして見えるようにする。
const MIN_WAVEFORM_LINE: f32 = 1.0;

/// タイムラインの各領域。 すべて画面上の座標。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineRects {
    pub timeline: Rect,
    pub ruler: Rect,
    pub lanes: Rect,
    pub scrollbar: Rect,
}

impl TimelineRects {
    /// タイムライン全体の領域を、上から時間ルーラー (24 px)、レーンの表示領域、横スクロールバー (16 px) に分ける。
    pub fn new(timeline: Rect) -> Self {
        let ruler_bottom = (timeline.top() + RULER_HEIGHT as f32).min(timeline.bottom());
        let lanes_bottom = (timeline.bottom() - SCROLLBAR_HEIGHT as f32).max(ruler_bottom);
        Self {
            timeline,
            ruler: Rect::from_min_max(timeline.min, Pos2::new(timeline.right(), ruler_bottom)),
            lanes: Rect::from_min_max(
                Pos2::new(timeline.left(), ruler_bottom),
                Pos2::new(timeline.right(), lanes_bottom),
            ),
            scrollbar: Rect::from_min_max(Pos2::new(timeline.left(), lanes_bottom), timeline.max),
        }
    }

    /// レーンの表示領域の高さ (表示の高さ)。
    pub fn view_height(&self) -> f64 {
        f64::from(self.lanes.height())
    }
}

/// 押した場所。
#[derive(Debug, Clone, Copy, PartialEq)]
enum PressTarget {
    Ruler,
    /// レーン、およびレーンのない領域。 `track` は押したレーンのトラック (レーンのない領域では `None`)。
    /// 番号でなく識別子で持つ (押してから動くまでに並びが変わっても、押したトラックを指す)。
    Lane {
        track: Option<TrackId>,
    },
    /// スクロールバーのつまみ。 押した時点の表示開始時刻を持つ。
    Thumb {
        start_sec: Seconds,
    },
    /// スクロールバーのつまみの外 (溝)。
    Groove,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    target: PressTarget,
    tracker: DragTracker,
}

/// レーンを押して水平に 4 px 以上動かしたドラッグの、押した位置からの移動量。
/// 開始位置補正の対象は押したレーンのトラック。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaneDrag {
    /// 押したレーンのトラック (押した時点の識別子)。
    pub track: TrackId,
    /// 押した位置から現在の位置までの水平の移動量 (px。 右へが正)。 タイムラインの外に出ても切り詰めない。
    pub delta_px: f64,
}

/// ツールバーのボタンの操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    ZoomIn,
    ZoomOut,
    FitAll,
}

/// タイムラインの UI 状態。 ドキュメントには入れない。
pub struct TimelineState {
    pub viewport: Viewport,
    pub vertical_scroll: f64,
    pub view_height: f64,
    pub playhead: Seconds,
    pub selection: Option<TimeSelection>,
    wheel: WheelAccumulator,
    press: Option<Press>,
}

impl TimelineState {
    pub fn new() -> Self {
        Self {
            viewport: Viewport::new(0.0),
            vertical_scroll: 0.0,
            view_height: 0.0,
            playhead: Seconds(0.0),
            selection: None,
            wheel: WheelAccumulator::new(),
            press: None,
        }
    }

    /// 表示幅と表示の高さを更新し、表示開始時刻と縦スクロール量の不変条件をかける。
    pub fn set_geometry(
        &mut self,
        width: f64,
        view_height: f64,
        lanes: usize,
        project_len_sec: Seconds,
    ) {
        self.viewport.width_px = width;
        self.view_height = view_height;
        self.clamp(lanes, project_len_sec);
    }

    /// 表示開始時刻と縦スクロール量の不変条件をかける。
    pub fn clamp(&mut self, lanes: usize, project_len_sec: Seconds) {
        self.viewport.clamp(project_len_sec);
        self.vertical_scroll = vertical_scroll_clamp(self.vertical_scroll, lanes, self.view_height);
    }

    pub fn apply_toolbar(&mut self, action: ToolbarAction, project_len_sec: Seconds) {
        match action {
            ToolbarAction::ZoomIn => self.viewport.zoom_in(project_len_sec),
            ToolbarAction::ZoomOut => self.viewport.zoom_out(project_len_sec),
            ToolbarAction::FitAll => self.viewport.fit_all(project_len_sec),
        }
    }

    /// ホイールのイベント。 `toward_user` は手前 (下) を正にした変化量。 `pointer_x` はポインターがタイムラインの上に
    /// あるときのタイムラインの左端からの x (トラック一覧の上などでは `None`)。
    pub fn on_wheel(
        &mut self,
        modifiers: WheelModifiers,
        delta: WheelDelta,
        pointer_x: Option<f64>,
        lanes: usize,
        project_len_sec: Seconds,
    ) {
        let notches = self.wheel.feed(modifiers, delta);
        if notches == 0 {
            return;
        }
        match modifiers {
            WheelModifiers::None => {
                self.vertical_scroll = vertical_scroll_by_notches(
                    self.vertical_scroll,
                    notches,
                    lanes,
                    self.view_height,
                );
            }
            WheelModifiers::Shift => self.viewport.scroll_by_notches(notches, project_len_sec),
            WheelModifiers::Ctrl => {
                let x = pointer_x.unwrap_or_else(|| self.viewport.center_x());
                self.viewport
                    .zoom_by_notches_at(x, notches, project_len_sec);
            }
        }
    }

    /// 押した位置 `x` (タイムラインの左端から) が、時間ルーラー・レーン・スクロールバーのどこかを調べて押し始める。
    /// どれでもなければ何もしない。 `lanes` はレーン (トラック) の数。
    pub fn on_press(
        &mut self,
        rects: &TimelineRects,
        pos: Pos2,
        track_ids: &[TrackId],
        project_len_sec: Seconds,
    ) {
        let x = f64::from(pos.x - rects.timeline.left());
        let target = if rects.ruler.contains(pos) {
            PressTarget::Ruler
        } else if rects.lanes.contains(pos) {
            let from_top = f64::from(pos.y - rects.lanes.top()) + self.vertical_scroll;
            let index = (from_top / LANE_HEIGHT).floor();
            let track = if index >= 0.0 {
                track_ids.get(index as usize).copied()
            } else {
                None
            };
            PressTarget::Lane { track }
        } else if rects.scrollbar.contains(pos) {
            let (left, length) = self.viewport.thumb(project_len_sec);
            if x >= left && x <= left + length {
                PressTarget::Thumb {
                    start_sec: self.viewport.start_sec,
                }
            } else {
                PressTarget::Groove
            }
        } else {
            return;
        };
        let mut tracker = DragTracker::new();
        tracker.press(x);
        self.press = Some(Press { target, tracker });
    }

    /// 押している操作を捨てる (離すイベントが来ないままウィンドウがフォーカスを失ったとき)。
    pub fn cancel_press(&mut self) {
        self.press = None;
    }

    /// 押したまま動いた。 つまみの上で押した操作は、ドラッグになった時点からつまみのドラッグにする。
    /// トラックのレーンの上で押した操作は、ドラッグになった時点から、押した位置からの移動量を返す
    /// (呼び出し側が開始位置補正に写す)。
    pub fn on_move(&mut self, x: f64, project_len_sec: Seconds) -> Option<LaneDrag> {
        let press = self.press.as_mut()?;
        press.tracker.move_to(x);
        if !press.tracker.is_dragging() {
            return None;
        }
        let press_x = press.tracker.press_x()?;
        match press.target {
            PressTarget::Thumb { start_sec } => {
                self.viewport
                    .drag_thumb(start_sec, x - press_x, project_len_sec);
                None
            }
            PressTarget::Lane { track: Some(track) } => Some(LaneDrag {
                track,
                delta_px: x - press_x,
            }),
            _ => None,
        }
    }

    /// 離した。 押していなければ何もしない。 範囲選択を変えた・再生位置を動かした操作を返す
    /// (呼び出し側が、再生の制御 (セッション) に写す)。
    pub fn on_release(&mut self, x: f64, project_len_sec: Seconds) -> TimelineEdit {
        let Some(mut press) = self.press.take() else {
            return TimelineEdit::None;
        };
        let Some(gesture) = press.tracker.release(x) else {
            return TimelineEdit::None;
        };
        match press.target {
            PressTarget::Ruler => {
                self.apply_edit(resolve_gesture(Surface::Ruler, gesture, &self.viewport))
            }
            // レーンのドラッグは、動かしている間の `on_move` が開始位置補正にしている (ここでは何もしない)
            PressTarget::Lane { .. } => {
                self.apply_edit(resolve_gesture(Surface::LaneArea, gesture, &self.viewport))
            }
            PressTarget::Thumb { start_sec } => {
                // クリックで終わった場合は何もしない。 ドラッグは離した位置まで動かす
                if let Gesture::Drag { from, to } = gesture {
                    self.viewport
                        .drag_thumb(start_sec, to - from, project_len_sec);
                }
                TimelineEdit::None
            }
            PressTarget::Groove => {
                // 溝で押してドラッグになった操作は何もしない
                if let Gesture::Click(x) = gesture {
                    self.viewport.click_groove(x, project_len_sec);
                }
                TimelineEdit::None
            }
        }
    }

    fn apply_edit(&mut self, edit: TimelineEdit) -> TimelineEdit {
        match edit {
            TimelineEdit::None => {}
            TimelineEdit::Seek { time_sec } => {
                self.playhead = time_sec;
                self.selection = None;
            }
            TimelineEdit::Select(selection) => self.selection = Some(selection),
            TimelineEdit::ClearSelection => self.selection = None,
        }
        edit
    }
}

/// 1 本のレーンが描くソース。
pub struct LaneSource<'a> {
    pub source: &'a Source,
    /// トラックの開始位置補正 (ソースのサンプルレートでのサンプル数)。 サンプル k は出力時刻 (k + offset) ÷ レート。
    pub offset: FrameOffset,
    pub samples: &'a [f32],
    pub peaks: &'a WaveformPeaks,
}

/// 波形の縦線 1 本。 `x` は表示幅の左端から数えた px の列 (整数)。 `min`・`max` は振幅。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub x: f64,
    pub min: f32,
    pub max: f32,
}

/// チャンネル `channel` の、表示範囲の波形の縦線。 描く範囲のブロック (またはサンプル) だけを読む。
pub fn waveform_columns(vp: &Viewport, lane: &LaneSource<'_>, channel: usize) -> Vec<Column> {
    let source = lane.source;
    let channels = usize::from(source.channels);
    let max_level = *lane.peaks.levels().end();
    let kind = select_level(source.sample_rate, vp.pixels_per_second, max_level);
    // サンプル k は出力時刻 (k + offset) ÷ レート。 表示範囲のサンプルは、表示開始時刻を offset ÷ レートだけ
    // 前にした範囲として求める
    let timebase = TrackTimebase::new(source.sample_rate, lane.offset);
    let frame_time = |frame: u64| timebase.seconds_at_source(SourceFrame(frame));
    let range = visible_range(
        Seconds(vp.start_sec.0 - timebase.offset_seconds().0),
        vp.width_px,
        vp.pixels_per_second,
        source.sample_rate,
        source.frames,
        kind,
    );
    let mut columns: Vec<Column> = Vec::new();
    let mut add = |x: f64, min: f32, max: f32| {
        let column = x.floor();
        match columns.last_mut() {
            Some(last) if last.x == column => {
                last.min = last.min.min(min);
                last.max = last.max.max(max);
            }
            _ => columns.push(Column {
                x: column,
                min,
                max,
            }),
        }
    };
    match kind {
        PeakSource::Samples => {
            let mut previous: Option<f32> = None;
            for frame in range {
                let value = lane.samples[frame as usize * channels + channel];
                let x = vp.time_to_x(frame_time(frame));
                // 前のサンプルとつなげて、拡大したときも線が途切れないようにする
                if let Some(prev) = previous {
                    add(x, prev.min(value), prev.max(value));
                }
                add(x, value, value);
                previous = Some(value);
            }
        }
        PeakSource::Level(level) => {
            for block in range {
                let (min, max) = lane.peaks.block(channel as u16, level, block);
                let x = vp.time_to_x(frame_time(block << level));
                add(x, min, max);
            }
        }
    }
    columns
}

/// 時間ルーラー・レーン・範囲選択・再生位置・スクロールバーを描く。
/// `lane_tops` に、描いた各レーンの上端の y を入れる (表示の外のレーンも含む)。
pub fn paint(
    ui: &egui::Ui,
    rects: &TimelineRects,
    state: &TimelineState,
    project_len_sec: Seconds,
    lanes: &[Option<LaneSource<'_>>],
    notes: &[Option<String>],
    lane_tops: &mut Vec<f32>,
) {
    let painter = ui.painter();
    let vp = &state.viewport;
    let left = rects.timeline.left();

    // レーン
    let lanes_painter = painter.with_clip_rect(rects.lanes);
    lanes_painter.rect_filled(rects.lanes, 0.0, LANE_BACKGROUND);
    let lane_height = LANE_HEIGHT as f32;
    for (index, lane) in lanes.iter().enumerate() {
        let top = rects.lanes.top() - state.vertical_scroll as f32 + index as f32 * lane_height;
        lane_tops.push(top);
        let lane_rect = Rect::from_min_size(
            Pos2::new(left, top),
            vec2(rects.timeline.width(), lane_height),
        );
        if lane_rect.bottom() < rects.lanes.top() || lane_rect.top() > rects.lanes.bottom() {
            continue;
        }
        if index % 2 == 1 {
            lanes_painter.rect_filled(lane_rect, 0.0, LANE_BACKGROUND_ALT);
        }
        lanes_painter.line_segment(
            [lane_rect.left_bottom(), lane_rect.right_bottom()],
            Stroke::new(1.0, LANE_SEPARATOR),
        );
        if let Some(lane) = lane {
            paint_waveform(&lanes_painter, lane_rect, vp, lane);
        }
        // 参照切れのソースのトラックは、波形の代わりに理由の文を出す
        if let Some(Some(note)) = notes.get(index) {
            lanes_painter.text(
                Pos2::new(left + LANE_NOTE_PADDING, top + LANE_NOTE_PADDING),
                egui::Align2::LEFT_TOP,
                note,
                egui::FontId::proportional(13.0),
                LANE_NOTE_COLOR,
            );
        }
    }

    // 範囲選択 (時間ルーラーとレーンに帯で表示する)
    if let Some(selection) = &state.selection {
        let start = vp.time_to_x(selection.start_sec).clamp(0.0, vp.width_px) as f32;
        let end = vp.time_to_x(selection.end_sec).clamp(0.0, vp.width_px) as f32;
        if end > start {
            let band = Rect::from_min_max(
                Pos2::new(left + start, rects.ruler.top()),
                Pos2::new(left + end, rects.lanes.bottom()),
            );
            painter
                .with_clip_rect(rects.timeline)
                .rect_filled(band, 0.0, SELECTION_FILL);
        }
    }

    // 時間ルーラー
    let ruler_painter = painter.with_clip_rect(rects.ruler);
    ruler_painter.rect_filled(rects.ruler, 0.0, RULER_BACKGROUND);
    for (x, label) in visible_ticks(vp) {
        let x = left + x as f32;
        ruler_painter.line_segment(
            [
                Pos2::new(x, rects.ruler.bottom() - TICK_LENGTH),
                Pos2::new(x, rects.ruler.bottom()),
            ],
            Stroke::new(1.0, TICK_COLOR),
        );
        ruler_painter.text(
            Pos2::new(x + 3.0, rects.ruler.top() + 2.0),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::proportional(11.0),
            TICK_LABEL_COLOR,
        );
    }

    // 再生位置
    let playhead_x = vp.time_to_x(state.playhead);
    if (0.0..=vp.width_px).contains(&playhead_x) {
        let x = left + playhead_x as f32;
        painter.with_clip_rect(rects.timeline).line_segment(
            [
                Pos2::new(x, rects.ruler.top()),
                Pos2::new(x, rects.lanes.bottom()),
            ],
            Stroke::new(1.5, PLAYHEAD_COLOR),
        );
    }

    // 横スクロールバー
    painter.rect_filled(rects.scrollbar, 0.0, SCROLLBAR_GROOVE);
    let (thumb_left, thumb_length) = vp.thumb(project_len_sec);
    let thumb = Rect::from_min_size(
        Pos2::new(left + thumb_left as f32, rects.scrollbar.top() + 2.0),
        vec2(thumb_length as f32, rects.scrollbar.height() - 4.0),
    );
    painter.rect_filled(thumb, 3.0, SCROLLBAR_THUMB);
}

/// 1 本のレーンの波形。 ステレオは上下に分けて左右のチャンネルを描く。
fn paint_waveform(painter: &egui::Painter, lane_rect: Rect, vp: &Viewport, lane: &LaneSource<'_>) {
    let channels = usize::from(lane.source.channels);
    for channel in 0..channels {
        let region = if channels == 2 {
            let half = lane_rect.height() / 2.0;
            Rect::from_min_size(
                Pos2::new(lane_rect.left(), lane_rect.top() + half * channel as f32),
                vec2(lane_rect.width(), half),
            )
        } else {
            lane_rect
        };
        let shapes: Vec<Shape> = waveform_columns(vp, lane, channel)
            .into_iter()
            .map(|column| {
                let x = lane_rect.left() + column.x as f32;
                let top = amplitude_to_y(column.max, region.top(), region.height());
                let bottom = amplitude_to_y(column.min, region.top(), region.height())
                    .max(top + MIN_WAVEFORM_LINE);
                Shape::line_segment(
                    [Pos2::new(x, top), Pos2::new(x, bottom)],
                    Stroke::new(1.0, WAVEFORM_COLOR),
                )
            })
            .collect();
        painter.extend(shapes);
    }
}
