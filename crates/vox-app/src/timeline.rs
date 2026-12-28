//! タイムラインの状態・入力・描画。
//!
//! 横方向の座標の変換は `TimeAxis`、縦方向のレーンの位置は `LaneAxis` に任せる。 x は表示幅の左端を 0 とする px。
//! ホイールは egui の型を持たずに状態を変え、押す・動かす・離す (時間ルーラー・レーン・スクロールバー) は
//! `EditTool` の状態機械 (`TimelineTools`) が動かす。 描画は状態を読むだけにする。

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2, vec2};
use vox_core::{
    Command, FrameOffset, PeakSource, Seconds, Session, Source, SourceFrame, TimeMap, Track,
    TrackId, TrackTimebase, WaveformPeaks, ZOOMED_LEVEL, select_zoomed_source, visible_range,
};

use crate::edit_tool::{CancelKind, EditTool, ToolEvent, ToolMachine, ToolState};
use crate::grid_lines::{GridLine, paint_lines};
use crate::interaction::{
    DRAG_THRESHOLD_PX, Gesture, Surface, TimeSelection, TimelineEdit, offset_delta_samples,
    resolve_gesture,
};
use crate::lane_axis::LaneAxis;
use crate::loop_band::{LoopEdgeDrag, paint_loop_band};
use crate::playback_paging::PlaybackPaging;
use crate::ruler::visible_ticks;
use crate::selection_band::{SelectionDrag, ShownSelection, paint_selection_band};
use crate::theme;
use crate::time_axis::{
    RULER_HEIGHT, RULER_TIME_ROW_HEIGHT, SCROLLBAR_HEIGHT, TimeAxis, ZOOM_BUTTONS_WIDTH,
    amplitude_to_y,
};
use crate::wheel::{WheelAccumulator, WheelDelta, WheelModifiers};

/// 再生位置の縦線の色。
pub const PLAYHEAD_COLOR: Color32 = theme::PLAYHEAD;
/// 時間ルーラーの目盛りの色。
pub const TICK_COLOR: Color32 = theme::WEAK_TEXT;

const RULER_BACKGROUND: Color32 = theme::PANEL_BACKGROUND;
const LANE_BACKGROUND: Color32 = theme::LANE_BACKGROUND;
const LANE_BACKGROUND_ALT: Color32 = Color32::from_rgb(0x15, 0x17, 0x1D);
const LANE_SEPARATOR: Color32 = theme::BORDER;
/// 参照切れの理由の文を出す位置の余白 (px) と色。
const LANE_NOTE_PADDING: f32 = 8.0;
const LANE_NOTE_COLOR: Color32 = Color32::from_rgb(230, 120, 100);
const SCROLLBAR_GROOVE: Color32 = theme::LANE_BACKGROUND;
const SCROLLBAR_THUMB: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const TICK_LABEL_COLOR: Color32 = theme::WEAK_TEXT;
/// 波形の 1 本の線の最小の長さ (px)。 振幅が 0 のところも線にして見えるようにする。
const MIN_WAVEFORM_LINE: f32 = 1.0;

/// `再生位置へ戻る` のボタンと、レーンの表示領域の下端との間隔 (px)。 左右と上にも、この余白が要る。
const RETURN_BUTTON_MARGIN: f32 = 8.0;

/// 押した場所 (領域)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineRegion {
    Ruler,
    /// レーン、およびレーンのない領域。
    Lanes,
    Scrollbar,
}

/// タイムラインの各領域。 すべて画面上の座標。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineRects {
    pub timeline: Rect,
    pub ruler: Rect,
    pub lanes: Rect,
    pub scrollbar: Rect,
    /// スクロールバーの行の右端の、拡大・縮小のボタンの領域。
    pub zoom_buttons: Rect,
    /// レーンに重ねて描いた `再生位置へ戻る` のボタン。 描いていなければ `None`。
    pub return_button: Option<Rect>,
}

impl TimelineRects {
    /// タイムライン全体の領域を、上から時間ルーラー (30 px)、レーンの表示領域、横スクロールバーの行 (16 px) に分ける。
    /// 行は左から、スクロールバー (幅 S = 幅 − 96 px)、拡大・縮小のボタンの領域 (幅 96 px) に分ける。
    pub fn new(timeline: Rect) -> Self {
        let ruler_bottom = (timeline.top() + RULER_HEIGHT as f32).min(timeline.bottom());
        let lanes_bottom = (timeline.bottom() - SCROLLBAR_HEIGHT as f32).max(ruler_bottom);
        let scrollbar_right = (timeline.right() - ZOOM_BUTTONS_WIDTH as f32).max(timeline.left());
        Self {
            timeline,
            ruler: Rect::from_min_max(timeline.min, Pos2::new(timeline.right(), ruler_bottom)),
            lanes: Rect::from_min_max(
                Pos2::new(timeline.left(), ruler_bottom),
                Pos2::new(timeline.right(), lanes_bottom),
            ),
            scrollbar: Rect::from_min_max(
                Pos2::new(timeline.left(), lanes_bottom),
                Pos2::new(scrollbar_right, timeline.bottom()),
            ),
            zoom_buttons: Rect::from_min_max(
                Pos2::new(scrollbar_right, lanes_bottom),
                timeline.max,
            ),
            return_button: None,
        }
    }

    /// 大きさ `size` の `再生位置へ戻る` のボタンを置く四角。 レーンの表示領域の下端の中央で、下端から
    /// `RETURN_BUTTON_MARGIN` 空ける。 上下左右に同じ余白を足した大きさがレーンの表示領域に入らなければ `None`。
    pub fn return_button_rect(&self, size: Vec2) -> Option<Rect> {
        let needed = size + Vec2::splat(2.0 * RETURN_BUTTON_MARGIN);
        if self.lanes.width() < needed.x || self.lanes.height() < needed.y {
            return None;
        }
        let min = Pos2::new(
            self.lanes.center().x - size.x / 2.0,
            self.lanes.bottom() - RETURN_BUTTON_MARGIN - size.y,
        );
        Some(Rect::from_min_size(min, size))
    }

    /// レーンの表示領域の高さ (表示の高さ)。
    pub fn view_height(&self) -> f64 {
        f64::from(self.lanes.height())
    }

    /// 画面上の位置 `pos` を、タイムラインの左端を 0 とした x の位置にする。 時間ルーラー・レーン・
    /// スクロールバーの操作はこの位置を受け取る (4 px の判定は、この x の差で行う)。
    pub fn local_pos(&self, pos: Pos2) -> Pos2 {
        Pos2::new(pos.x - self.timeline.left(), pos.y)
    }

    /// `pos` が、時間ルーラー・レーン・スクロールバーのどこかを調べる。 どれでもなければ `None`。
    /// 拡大・縮小のボタンの領域の上は、スクロールバーの操作にしないため `None` を返す。 `再生位置へ戻る` の
    /// ボタンの上も、下のレーンの操作にしないため `None` を返す。
    pub fn region_at(&self, pos: Pos2) -> Option<TimelineRegion> {
        if self.return_button.is_some_and(|rect| rect.contains(pos)) {
            None
        } else if self.ruler.contains(pos) {
            Some(TimelineRegion::Ruler)
        } else if self.lanes.contains(pos) {
            Some(TimelineRegion::Lanes)
        } else if self.zoom_buttons.contains(pos) {
            None
        } else if self.scrollbar.contains(pos) {
            Some(TimelineRegion::Scrollbar)
        } else {
            None
        }
    }
}

/// 拡大・縮小のボタン (スクロールバーの右端) の操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomAction {
    ZoomIn,
    ZoomOut,
    FitAll,
}

/// タイムラインの UI 状態。 ドキュメントには入れない。
pub struct TimelineState {
    pub viewport: TimeAxis,
    pub lane_axis: LaneAxis,
    pub playhead: Seconds,
    /// 再生中のページ送り。
    pub paging: PlaybackPaging,
    /// 行とレーンを縮小しているトラック。 保存せず、「元に戻す」の対象にもしない。
    collapsed: HashSet<TrackId>,
    wheel: WheelAccumulator,
}

impl TimelineState {
    pub fn new() -> Self {
        Self {
            viewport: TimeAxis::new(0.0),
            lane_axis: LaneAxis::new(),
            playhead: Seconds(0.0),
            paging: PlaybackPaging::default(),
            collapsed: HashSet::new(),
            wheel: WheelAccumulator::new(),
        }
    }

    /// トラックの行とレーンを縮小しているか。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "画面の操作は f209 の次のタスクで足す")
    )]
    pub fn is_collapsed(&self, track: TrackId) -> bool {
        self.collapsed.contains(&track)
    }

    /// トラックの行とレーンの、縮小と展開を切り替える。 高さは、次の `set_lanes` で反映する。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "画面の操作は f209 の次のタスクで足す")
    )]
    pub fn toggle_collapsed(&mut self, track: TrackId) {
        if !self.collapsed.remove(&track) {
            self.collapsed.insert(track);
        }
    }

    /// 表示の順のトラックの高さを `lane_axis` に渡す。 `tracks` にないトラックの縮小の状態は捨てる
    /// (同じ識別子が後で別のトラックに使われても、展開で始まる)。
    pub fn set_lanes(&mut self, tracks: &[Arc<Track>]) {
        self.collapsed
            .retain(|id| tracks.iter().any(|track| track.id == *id));
        let collapsed = &self.collapsed;
        self.lane_axis
            .set_lanes(tracks.iter().map(|track| collapsed.contains(&track.id)));
    }

    /// ドキュメントの差し替えで、縮小の状態とレーンの並びを空にする。
    pub fn reset_lanes(&mut self) {
        self.collapsed.clear();
        self.lane_axis.clear_lanes();
    }

    /// 表示幅と表示の高さを更新し、表示開始時刻と縦スクロール量の不変条件をかける。
    pub fn set_geometry(&mut self, width: f64, view_height: f64, project_len_sec: Seconds) {
        self.viewport.width_px = width;
        self.lane_axis.view_height = view_height;
        self.clamp(project_len_sec);
    }

    /// 表示開始時刻と縦スクロール量の不変条件をかける。
    pub fn clamp(&mut self, project_len_sec: Seconds) {
        self.viewport.clamp(project_len_sec);
        self.lane_axis.clamp();
    }

    /// 横軸を手の操作で動かす。 手のスクロールと拡大・縮小は、すべてここを通す。 表示開始時刻か拡大率が変わったら、
    /// ページ送りに知らせる。 曲の長さの変化などで制限がかかるだけの分と、端で止まった操作は、数えない。
    pub fn move_view_by_hand(
        &mut self,
        project_len_sec: Seconds,
        change: impl FnOnce(&mut TimeAxis),
    ) {
        let mut before = self.viewport;
        before.clamp(project_len_sec);
        change(&mut self.viewport);
        // `change` が何もせずに戻ると、制限の前の表示のままなので、操作の後の値も制限をかけた写しで比べる
        let mut after = self.viewport;
        after.clamp(project_len_sec);
        if after != before {
            self.paging.note_moved_by_hand();
        }
    }

    /// 拡大・縮小のボタンの操作を、表示の拡大率と表示開始時刻に反映する。
    pub fn apply_zoom(&mut self, action: ZoomAction, project_len_sec: Seconds) {
        self.move_view_by_hand(project_len_sec, |viewport| match action {
            ZoomAction::ZoomIn => viewport.zoom_in(project_len_sec),
            ZoomAction::ZoomOut => viewport.zoom_out(project_len_sec),
            ZoomAction::FitAll => viewport.fit_all(project_len_sec),
        });
    }

    /// ホイールの段数を数える。 手前 (下) が正。 修飾キーの状態ごとの端数は、タイムラインとトラック一覧の上と、
    /// 「ボーカル編集」の中身の上で共有する (1 つの `WheelAccumulator`)。
    pub fn feed_wheel(&mut self, modifiers: WheelModifiers, delta: WheelDelta) -> i32 {
        self.wheel.feed(modifiers, delta)
    }

    /// 横のスクロールの 1 段 (表示している時間の 10%)。 `notches` は後ろの時刻へ動かす向きが正。
    pub fn scroll_time_by_notches(&mut self, notches: i32, project_len_sec: Seconds) {
        self.move_view_by_hand(project_len_sec, |viewport| {
            viewport.scroll_by_notches(notches, project_len_sec);
        });
    }

    /// 横ホイール (水平成分) のイベント。 `delta` は後ろの時刻へ動かす向きが正。 修飾キーに依らず、横にスクロールする。
    /// 端数は縦とは別に持ち越す。
    pub fn on_horizontal_wheel(&mut self, delta: WheelDelta, project_len_sec: Seconds) {
        let notches = self.wheel.feed_horizontal(delta);
        if notches != 0 {
            self.scroll_time_by_notches(notches, project_len_sec);
        }
    }

    /// Ctrl+ホイール。 `delta` は手前 (下) が正で、奥へ回すと拡大する。 端数は持ち越さず、実数の段数
    /// (`WheelDelta::notches`) でそのまま拡大・縮小する (`TimeAxis::zoom_by_steps_at`)。 `pointer_x` はポインターの位置の
    /// タイムラインの左端からの x。 `None` なら表示幅の中央を固定点にする。
    pub fn zoom_by_wheel(
        &mut self,
        delta: WheelDelta,
        pointer_x: Option<f64>,
        project_len_sec: Seconds,
    ) {
        let x = pointer_x.unwrap_or_else(|| self.viewport.center_x());
        self.move_view_by_hand(project_len_sec, |viewport| {
            viewport.zoom_by_steps_at(x, delta.notches(), project_len_sec);
        });
    }

    /// タイムラインとトラック一覧の上のホイールのイベント。 `toward_user` は手前 (下) を正にした変化量。
    /// `pointer_x` はポインターがタイムラインの上にあるときのタイムラインの左端からの x (トラック一覧の上などでは
    /// `None`)。 `modifiers` に `Alt` は来ない (呼ぶ側が Alt を落とす)。 `Ctrl` は端数を数えずに拡大・縮小する。
    pub fn on_wheel(
        &mut self,
        modifiers: WheelModifiers,
        delta: WheelDelta,
        pointer_x: Option<f64>,
        project_len_sec: Seconds,
    ) {
        if modifiers == WheelModifiers::Ctrl {
            self.zoom_by_wheel(delta, pointer_x, project_len_sec);
            return;
        }
        let notches = self.feed_wheel(modifiers, delta);
        if notches == 0 {
            return;
        }
        match modifiers {
            WheelModifiers::None => self.lane_axis.scroll_by_notches(notches),
            WheelModifiers::Shift => self.scroll_time_by_notches(notches, project_len_sec),
            // Ctrl は上で早く return し、Alt はタイムラインへ渡されない (`WheelKeys::for_timeline`) ので来ない
            WheelModifiers::Ctrl | WheelModifiers::Alt => {}
        }
    }

    /// `pos` にあるレーンのトラック。 レーンのない領域 (最後のレーンより下) では `None`。
    /// 番号でなく識別子で返す (押してから動くまでに並びが変わっても、押したトラックを指す)。
    pub fn track_at(
        &self,
        rects: &TimelineRects,
        pos: Pos2,
        track_ids: &[TrackId],
    ) -> Option<TrackId> {
        self.lane_axis
            .lane_index_at(f64::from(pos.y - rects.lanes.top()))
            .and_then(|index| track_ids.get(index).copied())
    }
}

/// タイムラインの操作 (時間ルーラー・レーン・スクロールバー) が触る状態。
pub struct TimelineEnv<'a> {
    pub timeline: &'a mut TimelineState,
    /// 範囲選択 (`SelectionState::time`)。
    pub time_selection: &'a mut Option<TimeSelection>,
    /// このフレームのはじめに求めたプロジェクトの長さ。
    pub project_len: Seconds,
}

/// 時間ルーラー・レーン・スクロールバーが受け取る位置は、タイムラインの左端を 0 とした x (`Pos2` の x)。
/// 水平の距離を、2 つの x を `f64` にしてから引いて求める。
fn horizontal_distance(press: Pos2, now: Pos2) -> f64 {
    (f64::from(now.x) - f64::from(press.x)).abs()
}

/// 再生位置を `time_sec` に移し、範囲選択を消す。 時間ルーラーのクリックと、ツールバーの「先頭へ」が行う。
pub fn seek(
    session: &mut Session,
    timeline: &mut TimelineState,
    time_selection: &mut Option<TimeSelection>,
    time_sec: Seconds,
) {
    timeline.playhead = time_sec;
    timeline.paging.note_seek();
    *time_selection = None;
    session.set_selection(None);
    session.seek(time_sec);
}

/// 再生位置を、`x` (タイムラインの左端を 0 とした px) の時刻に移し、範囲選択を消す。 レーンのクリックと同じ結果
/// (`Surface::LaneArea` のクリック)。 中クリックが使う。
pub fn seek_at_x(session: &mut Session, env: &mut TimelineEnv<'_>, x: f64) {
    let edit = resolve_gesture(Surface::LaneArea, Gesture::Click(x), &env.timeline.viewport);
    apply_timeline_edit(session, env.timeline, env.time_selection, edit);
}

/// 範囲選択をループ範囲へ反映して (`Session::loop_selection`)、画面とセッションの両方から消す。 ループ範囲に
/// できないときは、範囲選択を消すだけで `false`。
pub fn loop_time_selection(
    session: &mut Session,
    time_selection: &mut Option<TimeSelection>,
) -> bool {
    let looped = session.loop_selection();
    *time_selection = None;
    session.set_selection(None);
    looped
}

/// 時間ルーラー・レーンの操作の結果を、タイムラインの表示と再生の制御 (セッション) に写す。 クリックは
/// 再生位置の移動 (範囲選択は消える)、ルーラーのドラッグは範囲選択 (範囲指定再生の範囲になる。 ループ再生が
/// オンならループ範囲になる)。
fn apply_timeline_edit(
    session: &mut Session,
    timeline: &mut TimelineState,
    time_selection: &mut Option<TimeSelection>,
    edit: TimelineEdit,
) {
    match edit {
        TimelineEdit::None => {}
        TimelineEdit::Seek { time_sec } => seek(session, timeline, time_selection, time_sec),
        TimelineEdit::Select(selection) => {
            *time_selection = Some(selection);
            session.set_selection(Some((selection.start_sec, selection.end_sec)));
            if session.loop_requested() {
                loop_time_selection(session, time_selection);
            }
        }
        TimelineEdit::ClearSelection => {
            *time_selection = None;
            session.set_selection(None);
        }
    }
}

/// 時間ルーラーを押して始めた操作。
enum RulerPress {
    /// ループ範囲の端をつかんだ。
    LoopEdge(LoopEdgeDrag),
    /// 範囲選択の端をつかんだか、新しく選ぶ。
    Selection(SelectionDrag),
}

/// 時間ルーラーを押す操作。 クリックは再生位置の移動、ドラッグは範囲選択を新しく作るか、つかんだ端を動かす。
/// どの端をつかむかは押した時点で決め、ループ範囲の端を範囲選択の端より先にする。 範囲選択もループ範囲も、
/// 値を変えるのは離したときの 1 回だけ。
pub struct RulerTool {
    /// 押してから離すまでの操作。
    pressed: Option<RulerPress>,
}

impl RulerTool {
    pub fn new() -> Self {
        Self { pressed: None }
    }
}

impl EditTool for RulerTool {
    type Env<'a> = TimelineEnv<'a>;

    fn threshold(&self) -> f64 {
        DRAG_THRESHOLD_PX
    }

    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        horizontal_distance(press, now)
    }

    fn uses_transaction(&self) -> bool {
        false
    }

    /// 端の上で押したら、その端をつかむ。 ほかは、新しく選ぶ操作にする。
    fn on_press(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>, press: Pos2) {
        let x = f64::from(press.x);
        let vp = &env.timeline.viewport;
        let loop_edge = session
            .loop_range()
            .and_then(|range| LoopEdgeDrag::press(range, vp, x));
        self.pressed = Some(match loop_edge {
            Some(drag) => RulerPress::LoopEdge(drag),
            None => RulerPress::Selection(
                env.time_selection
                    .and_then(|selection| SelectionDrag::press_edge(selection, vp, x))
                    .unwrap_or_else(|| SelectionDrag::press_new(vp, x)),
            ),
        });
    }

    /// ドラッグの最中は、ポインターの位置を覚えるだけ (離したときに反映する)。
    fn on_drag(
        &mut self,
        _session: &mut Session,
        _env: &mut TimelineEnv<'_>,
        _press: Pos2,
        now: Pos2,
    ) {
        let x = f64::from(now.x);
        match &mut self.pressed {
            Some(RulerPress::LoopEdge(drag)) => drag.move_to(x),
            Some(RulerPress::Selection(drag)) => drag.move_to(x),
            None => {}
        }
    }

    fn on_click(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>, press: Pos2) {
        self.pressed = None;
        let edit = resolve_gesture(
            Surface::Ruler,
            Gesture::Click(f64::from(press.x)),
            &env.timeline.viewport,
        );
        apply_timeline_edit(session, env.timeline, env.time_selection, edit);
    }

    fn on_drag_end(
        &mut self,
        session: &mut Session,
        env: &mut TimelineEnv<'_>,
        _press: Pos2,
        _release: Pos2,
    ) {
        match self.pressed.take() {
            Some(RulerPress::LoopEdge(drag)) => {
                let pressed = drag.pressed_range();
                let moved = drag.range(&env.timeline.viewport, env.project_len);
                // 途中で範囲が消えた・替わったとき (新規プロジェクトなど) と、動かなかったときは何もしない
                if session.loop_range() == Some(pressed) && moved != pressed {
                    session.set_loop_range(Some(moved));
                }
            }
            Some(RulerPress::Selection(drag)) => {
                let edit = drag.release(*env.time_selection, &env.timeline.viewport);
                apply_timeline_edit(session, env.timeline, env.time_selection, edit);
            }
            None => {}
        }
    }

    /// 取りやめたら、押して始めた操作を捨てる (ループ範囲も範囲選択も元のまま)。
    fn on_cancel(
        &mut self,
        _session: &mut Session,
        _env: &mut TimelineEnv<'_>,
        _was: ToolState,
        _kind: CancelKind,
    ) {
        self.pressed = None;
    }
}

/// スクロールバーで押した場所。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grab {
    /// つまみ。 押した時点の表示開始時刻を持つ。
    Thumb { start_sec: Seconds },
    /// つまみの外 (溝)。
    Groove,
}

/// スクロールバーを押す操作。 つまみのドラッグは表示開始時刻を動かし、溝のクリックは 1 画面ぶん動かす
/// (溝で押してドラッグになった操作は何もしない)。
pub struct ScrollbarTool {
    grab: Grab,
}

impl ScrollbarTool {
    pub fn new() -> Self {
        Self { grab: Grab::Groove }
    }
}

impl EditTool for ScrollbarTool {
    type Env<'a> = TimelineEnv<'a>;

    fn threshold(&self) -> f64 {
        DRAG_THRESHOLD_PX
    }

    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        horizontal_distance(press, now)
    }

    fn uses_transaction(&self) -> bool {
        false
    }

    /// つまみの上で押したか、溝で押したか。 つまみの上なら、押した時点の表示開始時刻を取っておく。
    fn on_press(&mut self, _session: &mut Session, env: &mut TimelineEnv<'_>, press: Pos2) {
        let x = f64::from(press.x);
        let (left, length) = env.timeline.viewport.thumb(env.project_len);
        self.grab = if x >= left && x <= left + length {
            Grab::Thumb {
                start_sec: env.timeline.viewport.start_sec,
            }
        } else {
            Grab::Groove
        };
    }

    fn on_drag(
        &mut self,
        _session: &mut Session,
        env: &mut TimelineEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        if let Grab::Thumb { start_sec } = self.grab {
            let delta_px = f64::from(now.x) - f64::from(press.x);
            let project_len = env.project_len;
            env.timeline.move_view_by_hand(project_len, |viewport| {
                viewport.drag_thumb(start_sec, delta_px, project_len);
            });
        }
    }

    fn on_click(&mut self, _session: &mut Session, env: &mut TimelineEnv<'_>, press: Pos2) {
        if self.grab == Grab::Groove {
            let project_len = env.project_len;
            env.timeline.move_view_by_hand(project_len, |viewport| {
                viewport.click_groove(f64::from(press.x), project_len);
            });
        }
    }
}

/// レーンを押す操作。 クリックは再生位置の移動と、押したトラックを選ぶ依頼 (`TimelineTools::take_clicked_track`)、
/// 水平に動かしたドラッグは、押したトラックの開始位置補正をトランザクションで変える。
pub struct LaneTool {
    /// 押したレーンのトラック (レーンのない領域では `None`)。 押す前に `arm` で渡す。
    pressed: Option<TrackId>,
    /// クリックで押したトラック。 呼ぶ側が `take` で取り出すまで残る (取り出して、選ぶ手順に渡す)。
    clicked: Option<TrackId>,
    /// ドラッグを始めた時点の、開始位置補正を変えるトラックの値。
    begun: Option<LaneBegun>,
}

/// ドラッグを始めた時点のトラックの値。
#[derive(Debug, Clone, Copy)]
struct LaneBegun {
    track: TrackId,
    base_offset: FrameOffset,
    sample_rate: u32,
}

impl LaneTool {
    pub fn new() -> Self {
        Self {
            pressed: None,
            clicked: None,
            begun: None,
        }
    }

    /// 次に押すレーンのトラックを渡す (`Press` を渡す前に呼ぶ)。
    pub fn arm(&mut self, track: Option<TrackId>) {
        self.pressed = track;
        self.clicked = None;
        self.begun = None;
    }
}

impl EditTool for LaneTool {
    type Env<'a> = TimelineEnv<'a>;

    fn threshold(&self) -> f64 {
        DRAG_THRESHOLD_PX
    }

    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        horizontal_distance(press, now)
    }

    fn uses_transaction(&self) -> bool {
        true
    }

    /// 押したトラックがドキュメントにあり、そのソースが登録簿にあるときだけ始める (押してから動くまでに
    /// 消えていたら、何もしない)。 始める時点の開始位置補正とサンプルレートを取っておく。
    fn can_begin(&mut self, session: &Session, _env: &TimelineEnv<'_>) -> bool {
        let Some(id) = self.pressed else {
            return false;
        };
        let Some(track) = session
            .document()
            .tracks()
            .iter()
            .find(|track| track.id == id)
        else {
            return false;
        };
        let Some(source) = session.registry().get(&track.source) else {
            return false;
        };
        self.begun = Some(LaneBegun {
            track: track.id,
            base_offset: track.offset,
            sample_rate: source.sample_rate,
        });
        true
    }

    /// 押した位置からの移動量を、始めたときの開始位置補正に足した値を仮の版にする。 再生位置は変えない。
    /// 仮の版は始めたときの版から作り直すので、元の位置に戻せば手の印も残らない。
    fn on_drag(
        &mut self,
        session: &mut Session,
        env: &mut TimelineEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        let Some(begun) = self.begun else {
            return;
        };
        let delta = offset_delta_samples(
            f64::from(now.x) - f64::from(press.x),
            env.timeline.viewport.pixels_per_second,
            begun.sample_rate,
        );
        session.update_transaction_from_base(Command::SetOffset {
            track: begun.track,
            samples: begun.base_offset.saturating_add(delta),
        });
    }

    fn on_click(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>, press: Pos2) {
        seek_at_x(session, env, f64::from(press.x));
        self.clicked = self.pressed;
    }
}

/// レーンで開始位置を動かしているドラッグの値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaneDrag {
    pub track: TrackId,
    /// ドラッグを始めた時点の開始位置補正。
    pub base_offset: FrameOffset,
    pub sample_rate: u32,
    /// ポインターの画面上の位置。
    pub pointer: Pos2,
}

/// タイムラインの 3 つの操作 (時間ルーラー・レーン・スクロールバー)。 同時に押しているのは高々 1 つ。
pub struct TimelineTools {
    ruler: ToolMachine<RulerTool>,
    lane: ToolMachine<LaneTool>,
    scrollbar: ToolMachine<ScrollbarTool>,
    /// 最後に知らされたポインターの画面上の位置 (`track_pointer`)。 レーンの量の文の位置に使う。
    pointer: Pos2,
}

impl TimelineTools {
    pub fn new() -> Self {
        Self {
            ruler: ToolMachine::new(RulerTool::new()),
            lane: ToolMachine::new(LaneTool::new()),
            scrollbar: ToolMachine::new(ScrollbarTool::new()),
            pointer: Pos2::ZERO,
        }
    }

    /// ポインターの画面上の位置を覚える。 `move_to` が受け取る位置はタイムラインの左端を 0 とした x なので、別に受け取る。
    pub fn track_pointer(&mut self, pos: Pos2) {
        self.pointer = pos;
    }

    /// 開始位置を動かしているドラッグ (4 px 動いた後だけ)。
    pub fn lane_drag(&self) -> Option<LaneDrag> {
        if !matches!(self.lane.state(), ToolState::Dragging { .. }) {
            return None;
        }
        self.lane.tool().begun.map(|begun| LaneDrag {
            track: begun.track,
            base_offset: begun.base_offset,
            sample_rate: begun.sample_rate,
            pointer: self.pointer,
        })
    }

    /// 動かせるレーンを押しているか (ドラッグになる前も含む)。
    pub fn holds_lane(&self) -> bool {
        self.lane.state() != ToolState::Idle && self.lane.tool().pressed.is_some()
    }

    /// 新しい押しの前に、レーンの操作を終える。 離されずに残っていたレーンのドラッグは確定し、ドラッグになる
    /// 前の押下は何も適用せずに捨てて、待機に戻す。
    pub fn finish_lane_drag(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>) {
        self.lane
            .handle(session, env, ToolEvent::Cancel(CancelKind::Commit));
    }

    /// ループ範囲か範囲選択の端をつかんでいるか (押してから離すまで)。
    pub fn holds_edge(&self) -> bool {
        match &self.ruler.tool().pressed {
            Some(RulerPress::LoopEdge(_)) => true,
            Some(RulerPress::Selection(drag)) => drag.holds_edge(),
            None => false,
        }
    }

    /// 描くループ範囲。 端のドラッグの最中は動かした範囲、ほかは `Session::loop_range`。
    pub fn shown_loop_range(
        &self,
        session: &Session,
        vp: &TimeAxis,
        project_len: Seconds,
    ) -> Option<(Seconds, Seconds)> {
        let range = session.loop_range()?;
        match &self.ruler.tool().pressed {
            Some(RulerPress::LoopEdge(drag)) if drag.pressed_range() == range => {
                Some(drag.range(vp, project_len))
            }
            _ => Some(range),
        }
    }

    /// 描く範囲選択。 ドラッグの最中は動かした範囲、ほかは `current` (`SelectionState::time`)。
    pub fn shown_selection(
        &self,
        current: Option<TimeSelection>,
        vp: &TimeAxis,
    ) -> Option<ShownSelection> {
        match &self.ruler.tool().pressed {
            Some(RulerPress::Selection(drag)) => drag.shown(current, vp),
            _ => current.map(ShownSelection::resting),
        }
    }

    /// `region` で押した。 残っている押しは、新しい押しで置き換える (その時点の値で確定してから押し始める)。
    /// `pos` はタイムラインの左端を 0 とした x の位置、`track` は押したレーンのトラック。
    pub fn press(
        &mut self,
        session: &mut Session,
        env: &mut TimelineEnv<'_>,
        region: TimelineRegion,
        pos: Pos2,
        track: Option<TrackId>,
    ) {
        self.cancel(session, env, CancelKind::Commit);
        match region {
            TimelineRegion::Ruler => self.ruler.handle(session, env, ToolEvent::Press(pos)),
            TimelineRegion::Lanes => {
                self.lane.tool_mut().arm(track);
                self.lane.handle(session, env, ToolEvent::Press(pos));
            }
            TimelineRegion::Scrollbar => self.scrollbar.handle(session, env, ToolEvent::Press(pos)),
        }
    }

    /// レーンをクリックして (動き 4 px 未満で) 離したときの、押したトラック。 取り出すと空になる。
    /// レーンのない領域のクリックと、レーンのドラッグでは `None`。
    pub fn take_clicked_track(&mut self) -> Option<TrackId> {
        self.lane.tool_mut().clicked.take()
    }

    /// 動いた。 `pos` はタイムラインの左端を 0 とした x の位置。
    pub fn move_to(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>, pos: Pos2) {
        self.send(session, env, ToolEvent::Move(pos));
    }

    /// 離した。 離した位置まで動かしてから離す。
    pub fn release(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>, pos: Pos2) {
        self.send(session, env, ToolEvent::Release(pos));
    }

    /// 押している操作を取り消す。
    pub fn cancel(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>, kind: CancelKind) {
        self.send(session, env, ToolEvent::Cancel(kind));
    }

    fn send(&mut self, session: &mut Session, env: &mut TimelineEnv<'_>, event: ToolEvent) {
        self.ruler.handle(session, env, event);
        self.lane.handle(session, env, event);
        self.scrollbar.handle(session, env, event);
    }
}

/// 開始位置を動かした量の文。 `+0.120 秒`・`-0.120 秒` の形 (秒の小数 3 桁に四捨五入する)。 丸めて 0 になる量は、
/// 符号なしの `0.000 秒`。
pub fn lane_offset_text(samples: i64, sample_rate: u32) -> String {
    let rate = u128::from(sample_rate);
    // ミリ秒の四捨五入を整数で行う (ちょうど 0.5 ms を、浮動小数の誤差で切り捨てない)
    let millis = (u128::from(samples.unsigned_abs()) * 2000 + rate) / (2 * rate);
    let sign = match millis {
        0 => "",
        _ if samples < 0 => "-",
        _ => "+",
    };
    format!("{sign}{}.{:03} 秒", millis / 1000, millis % 1000)
}

/// 1 本のレーンが描くソース。
pub struct LaneSource<'a> {
    pub source: &'a Source,
    /// トラックの開始位置補正 (ソースのサンプルレートでのサンプル数)。 サンプル k は出力時刻 (k + offset) ÷ レート。
    pub offset: FrameOffset,
    pub samples: &'a [f32],
    pub peaks: &'a WaveformPeaks,
    /// 波形の色 (トラックの役割の色)。
    pub color: Color32,
    /// 時間の編集がある歌ってみたボーカルの時間マップ。 ほかのレーンは `None`。
    pub time_map: Option<Arc<TimeMap>>,
}

/// 波形の縦線 1 本。 `x` は表示幅の左端から数えた px の列 (整数)。 `min`・`max` は振幅。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub x: f64,
    pub min: f32,
    pub max: f32,
}

/// チャンネル `channel` の、表示範囲の波形の縦線。 描く範囲のブロック (またはサンプル) だけを読む。
pub fn waveform_columns(vp: &TimeAxis, lane: &LaneSource<'_>, channel: usize) -> Vec<Column> {
    waveform_columns_counted(vp, lane, channel).0
}

/// `waveform_columns` と、読んだサンプルとブロックの数 (1 つ読むごとに 1)。
pub(crate) fn waveform_columns_counted(
    vp: &TimeAxis,
    lane: &LaneSource<'_>,
    channel: usize,
) -> (Vec<Column>, usize) {
    if let Some(map) = &lane.time_map {
        return timed_waveform_columns_counted(vp, lane, map, channel);
    }
    let source = lane.source;
    let channels = usize::from(source.channels);
    let max_level = *lane.peaks.levels().end();
    // 1 px あたり 32〜256 サンプル未満は、32 サンプルの段 (`ZOOMED_LEVEL`) を読む
    let kind = select_zoomed_source(source.sample_rate, vp.pixels_per_second, max_level);
    // サンプル k は出力時刻 (k + offset) ÷ レート。 表示範囲のサンプルは、表示開始時刻を offset ÷ レートだけ
    // 前にした範囲として求める
    let timebase = TrackTimebase::new(source.sample_rate, lane.offset);
    let frame_time = |frame: u64| timebase.seconds_at_source(SourceFrame(frame));
    // 見えているサンプルの範囲を 1 回だけ求め、ブロックの範囲はそこから導く
    let samples = visible_range(
        Seconds(vp.start_sec.0 - timebase.offset_seconds().0),
        vp.width_px,
        vp.pixels_per_second,
        source.sample_rate,
        source.frames,
        PeakSource::Samples,
    );
    let range = match kind {
        PeakSource::Samples => samples.clone(),
        PeakSource::Level(_) if samples.is_empty() => samples.start..samples.start,
        PeakSource::Level(level) => (samples.start >> level)..(((samples.end - 1) >> level) + 1),
    };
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
    let mut reads = 0_usize;
    match kind {
        PeakSource::Samples => {
            let mut previous: Option<f32> = None;
            for frame in range {
                reads += 1;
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
        PeakSource::Level(ZOOMED_LEVEL) if vp.width_px == 1.0 => {
            // 表示の幅がちょうど 1 px のときだけ、読む数を 32 以下にする別の読み方にする
            // 見えている最後のサンプルの x。 表示の開始の位置が整数のサンプル位置の直後 (1e-6 未満) のとき、
            // そのサンプルは見えている扱いだが x がわずかに負で、今の描き方では列 −1 に入る
            let last_x = vp.time_to_x(frame_time(samples.end.saturating_sub(1)));
            return zoomed_columns_one_pixel(lane, channel, &samples, range, last_x);
        }
        PeakSource::Level(ZOOMED_LEVEL) => {
            // 32 サンプルのブロックは、先頭の時刻の列にまとめる。 見えている範囲 (サンプル) の外に
            // はみ出す最後のブロックは、見えているサンプルだけを読み直す (32 未満)。 はみ出しを含めると、
            // 今の描き方に無いサンプルが列に混ざる
            let last_x = vp.time_to_x(frame_time(samples.end.saturating_sub(1)));
            let mut last: Option<(f32, f32)> = None;
            for block in range {
                let first_frame = block << ZOOMED_LEVEL;
                let (min, max) = if (block + 1) << ZOOMED_LEVEL > samples.end {
                    let frames = first_frame.max(samples.start)..samples.end;
                    reads += frames.clone().count();
                    frames
                        .map(|frame| lane.samples[frame as usize * channels + channel])
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), value| {
                            (min.min(value), max.max(value))
                        })
                } else {
                    reads += 1;
                    lane.peaks.block(channel as u16, ZOOMED_LEVEL, block)
                };
                add(vp.time_to_x(frame_time(first_frame)), min, max);
                last = Some((min, max));
            }
            // 表示の右端か音源の終わりの列には、先頭がその列に入るブロックがないことがある。
            // 見えている最後のサンプルの列にも最後のブロックを足し、縦線を描く列の集合を今と同じにする
            if let Some((min, max)) = last {
                add(last_x, min, max);
            }
            fill_empty_columns(&mut columns);
        }
        PeakSource::Level(level) => {
            for block in range {
                reads += 1;
                let (min, max) = lane.peaks.block(channel as u16, level, block);
                let x = vp.time_to_x(frame_time(block << level));
                add(x, min, max);
            }
        }
    }
    (columns, reads)
}

/// 整数との差が 1e-6 未満なら、その整数とみなす (`visible_range` と同じ丸め)。
fn snap_to_frame(position: f64) -> f64 {
    let nearest = position.round();
    if (position - nearest).abs() < 1e-6 {
        nearest
    } else {
        position
    }
}

/// 時間の編集があるレーンの縦線の列と、読んだ数。
///
/// 画面の 1 px の列を先に決め、列の左右の端を時間マップで元音源時刻に写して、その範囲の最小と最大を読む。 時間マップは
/// 隙間のない単調な写しなので、1 つの列が読むのは元音源のひと続きの範囲になる。
///
/// 列は前の列が読み終えた所から読む。 列に入るサンプルが 32 以上なら、終わりを 32 の倍数に切り下げ (音源の終わりは
/// 切り下げない)、残りは次の列が読む。 32 の倍数でない始まりの端数はサンプルを直接読み、そこから先は範囲に完全に入る
/// ブロックだけで覆う。 列の終わりを越えて読まないので、後ろの音が早く出ることはなく、どのサンプルもちょうど 1 つの列に
/// 入って、遅れても次の列までになる (線をつなぐ 1 サンプルを除く)。 読む数は 1 列 96 以下、1 回の描画で表示の幅 × 33 + 64
/// 以下。
fn timed_waveform_columns_counted(
    vp: &TimeAxis,
    lane: &LaneSource<'_>,
    map: &TimeMap,
    channel: usize,
) -> (Vec<Column>, usize) {
    let source = lane.source;
    let frames = source.frames.0;
    let channels = usize::from(source.channels);
    let rate = f64::from(source.sample_rate);
    let (min_level, max_level) = lane.peaks.levels().into_inner();
    // 列 `column` の左端の出力時刻 (開始位置補正を足す前のフレーム)。 出力は [0, N) なので、外は端に寄せる
    let output_at = |column: usize| {
        let seconds = vp.start_sec.0 + column as f64 / vp.pixels_per_second;
        snap_to_frame(seconds * rate - lane.offset.0 as f64).clamp(0.0, frames as f64)
    };
    // 出力時刻を写した元音源時刻以降の、最初のサンプルの番号
    let source_at = |output: f64| (snap_to_frame(map.source_at(output)).ceil() as u64).min(frames);
    let mut reads = 0_usize;
    let mut columns: Vec<Column> = Vec::new();
    // 列の右端は次の列の左端なので、写すのは 1 列に 1 回
    let mut left = output_at(0);
    let mut first = source_at(left);
    // ここより前のサンプルは、前の列までに読んである。 `first` との差が、前の列から送られた残り (32 未満)
    let mut covered = first;
    for column in 0..vp.width_px.ceil() as usize {
        let right = output_at(column + 1);
        // [0, N) と重ならない列は作らない
        if right <= left {
            continue;
        }
        let end = source_at(right);
        let count = end.saturating_sub(first);
        let mut range = (f32::INFINITY, f32::NEG_INFINITY);
        let mut merge = |(min, max): (f32, f32)| {
            reads += 1;
            range = (range.0.min(min), range.1.max(max));
        };
        let sample = |frame: u64| {
            let value = lane.samples[frame as usize * channels + channel];
            (value, value)
        };
        if count < 1 << ZOOMED_LEVEL {
            // 1 つ前のサンプルも入れて、前の列と線をつなげる。 列にサンプルがなければ、前後の 1 つずつを読む
            let stop = if count == 0 {
                (first + 1).min(frames)
            } else {
                end
            };
            for frame in covered.saturating_sub(1)..stop {
                merge(sample(frame));
            }
            covered = end;
        } else {
            let stop = if end == frames {
                end
            } else {
                end >> ZOOMED_LEVEL << ZOOMED_LEVEL
            };
            let mut position = covered.next_multiple_of(1 << ZOOMED_LEVEL).min(stop);
            for frame in covered..position {
                merge(sample(frame));
            }
            while position < stop {
                // 位置がそろい、残りに収まる最大の段。 音源の終わりは、欠けたブロックで残りを覆ってよい
                let rest = stop - position;
                let rest_level = if stop == frames {
                    rest.next_power_of_two().ilog2()
                } else {
                    rest.ilog2()
                };
                let fit = position.trailing_zeros().min(rest_level);
                // 段 6・7 は持たないので段 5 にする
                let level = if fit < min_level {
                    ZOOMED_LEVEL
                } else {
                    fit.min(max_level)
                };
                let block = position >> level;
                merge(lane.peaks.block(channel as u16, level, block));
                position = (block + 1) << level;
            }
            covered = stop;
        }
        columns.push(Column {
            x: column as f64,
            min: range.0,
            max: range.1,
        });
        left = right;
        first = end;
    }
    (columns, reads)
}

/// 表示の幅がちょうど 1 px で、32 サンプルのブロック (`ZOOMED_LEVEL`) を読むときの縦線の列と、読んだ数。
/// 表示の中の列は列 0 だけで、`samples` は見えているサンプルの範囲、`blocks` はそれに掛かるブロックの範囲。
///
/// 1 px あたり 32 サンプル以上なので、1 つのブロックは 1 px 未満で、表示の左端と右端の両方にはみ出さない。
/// `last_x` は見えている最後のサンプルの x (px)。 負の列に入る (列 0 に見えているサンプルがない) ときは、
/// 列 0 に置く値を列 −1 にまとめ、縦線を描く表示の中の列の集合を今の描き方と同じにする。
/// 表示に掛かるブロックは次の 3 種で、それぞれ 1 回だけ読む。 見えないサンプルを含む値は、表示の外の列にだけ置く。
/// - 左のブロック (先頭が表示の左端より前): 列 −1
/// - 右のブロック (音源の中のサンプルが表示の右端より後にある): 列 1
/// - 全部見えるブロック (音源の終わりで切れたものを含む): 列 0
///
/// 全部見えるブロックがなく、見えているサンプルがあるときは、見えている最初のサンプルを 1 つ読んで列 0 に置く。
/// 列は 3 つ以内で隣り合うので、`fill_empty_columns` は要らない。 列 0 は、見えているサンプルがあれば値を持つ。
/// ただし、`last_x` が負の列に入るときは、列 0 に置く値を列 −1 にまとめるので、値を持たない。 そのときも
/// `fill_empty_columns` は要らない。 音源が表示の中で終わっていて列 1 がなく、残るのが列 −1 だけになるためである。
/// 列 0 の値はすべて見えているサンプルだけから作るので、今の描き方の列 0 の ±1 列に収まる。
/// 読む数は 11 以下で、32 を超えない。
fn zoomed_columns_one_pixel(
    lane: &LaneSource<'_>,
    channel: usize,
    samples: &Range<u64>,
    blocks: Range<u64>,
    last_x: f64,
) -> (Vec<Column>, usize) {
    let frames = lane.source.frames.0;
    let mut reads = 0_usize;
    let mut outside_left: Option<(f32, f32)> = None;
    let mut inside: Option<(f32, f32)> = None;
    let mut outside_right: Option<(f32, f32)> = None;
    let merge = |slot: &mut Option<(f32, f32)>, (min, max): (f32, f32)| {
        *slot = Some(match *slot {
            Some((lo, hi)) => (lo.min(min), hi.max(max)),
            None => (min, max),
        });
    };
    for block in blocks {
        let first_frame = block << ZOOMED_LEVEL;
        let end_frame = ((block + 1) << ZOOMED_LEVEL).min(frames);
        let starts_before = first_frame < samples.start;
        let ends_after = end_frame > samples.end;
        // 表示の両側に音源のサンプルがあるときは、幅 1 px で見えているサンプルが 31 以上ある。 音源の端では、
        // 端の側にはみ出すブロックがない。 どちらも 1 つのブロックが両端にはみ出さない
        debug_assert!(
            !(starts_before && ends_after),
            "1 つのブロックが表示の両端にはみ出す"
        );
        reads += 1;
        let value = lane.peaks.block(channel as u16, ZOOMED_LEVEL, block);
        let slot = if starts_before {
            &mut outside_left
        } else if ends_after {
            &mut outside_right
        } else {
            &mut inside
        };
        merge(slot, value);
    }
    if inside.is_none() && !samples.is_empty() {
        let channels = usize::from(lane.source.channels);
        let value = lane.samples[samples.start as usize * channels + channel];
        reads += 1;
        inside = Some((value, value));
    }
    if last_x.floor() < 0.0
        && let Some(value) = inside.take()
    {
        merge(&mut outside_left, value);
    }
    let columns = [(-1.0, outside_left), (0.0, inside), (1.0, outside_right)]
        .into_iter()
        .filter_map(|(x, value)| value.map(|(min, max)| Column { x, min, max }))
        .collect();
    (columns, reads)
}

/// 隣り合う 2 つの列の間が空いているとき、空いた列を前の列の値で埋める。
/// 1 px あたり 32 サンプルちょうどのとき、ブロックの先頭が列の境にぴったり来て、浮動小数点数の誤差で
/// 先頭が入らない列ができることがある。 そのサンプルは前のブロックの末尾に入っている。
///
/// ここでの列 x は、埋める (空いた) 列の番号である。 呼び出し側 `waveform_columns_counted` の `x`
/// (縦線の時刻の位置) とは別のもの。 埋めても ±1 列の包含は保たれる。 ブロックの 32 サンプルは先頭の
/// 列から右へ 1 px 未満しか広がらないので、前の列 (x − 1) の値は、今の描き方の列 (x − 1) と列 x の範囲を
/// 合わせた範囲に収まる。 埋めるのは、次の列 (x + 1) のつなぐ値 (列 x の最後のサンプル) を含めるためにも
/// 必要。
fn fill_empty_columns(columns: &mut Vec<Column>) {
    let mut filled: Vec<Column> = Vec::with_capacity(columns.len());
    for column in columns.iter() {
        if let Some(previous) = filled.last().copied() {
            let mut x = previous.x + 1.0;
            while x < column.x {
                filled.push(Column { x, ..previous });
                x += 1.0;
            }
        }
        filled.push(*column);
    }
    *columns = filled;
}

/// 時間ルーラー・レーン・ループ範囲・範囲選択・再生位置・スクロールバーを描く。
/// `selection` は描く範囲選択 (`TimelineTools::shown_selection`)。 `loop_range` は描くループ範囲、`looping` はループ再生の
/// オン・オフ (帯の濃さ)。
/// `grid_lines` は小節と拍の線 (波形の後ろに引く)、`bar_numbers` はルーラーの下の段に出す小節番号の (x, 番号)。
/// `lane_tops` に、描いた各レーンの上端の y を入れる (表示の外のレーンも含む)。
#[allow(clippy::too_many_arguments)]
pub fn paint(
    ui: &egui::Ui,
    rects: &TimelineRects,
    state: &TimelineState,
    selection: Option<ShownSelection>,
    loop_range: Option<(Seconds, Seconds)>,
    looping: bool,
    project_len_sec: Seconds,
    lanes: &[Option<LaneSource<'_>>],
    notes: &[Option<String>],
    lane_tops: &mut Vec<f32>,
    grid_lines: &[GridLine],
    bar_numbers: &[(f64, u32)],
) {
    let painter = ui.painter();
    let vp = &state.viewport;
    let left = rects.timeline.left();

    // 時間ルーラーの背景。 帯 (ループ範囲と範囲選択) が上に出るように、はじめに塗る
    let ruler_painter = painter.with_clip_rect(rects.ruler);
    ruler_painter.rect_filled(rects.ruler, 0.0, RULER_BACKGROUND);

    // レーン
    let lanes_painter = painter.with_clip_rect(rects.lanes);
    lanes_painter.rect_filled(rects.lanes, 0.0, LANE_BACKGROUND);
    // 表示の中のレーンの (番号, 矩形)
    let mut visible_lanes: Vec<(usize, Rect)> = Vec::new();
    for index in 0..lanes.len() {
        let top = state.lane_axis.lane_top(index, rects.lanes.top());
        let lane_height = state.lane_axis.lane_height(index);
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
        visible_lanes.push((index, lane_rect));
    }
    // ループ範囲は、時間ルーラーとレーンの背景の上、中身の下。 範囲選択と同じく、レーンのない下の部分にも出る
    if let Some(range) = loop_range {
        let area = Rect::from_min_max(
            rects.ruler.min,
            Pos2::new(rects.timeline.right(), rects.lanes.bottom()),
        );
        paint_loop_band(painter, area, vp, range, looping);
    }
    // 小節と拍の線は、すべてのレーンの背景と区切り線の上、波形の下。 レーンのない下の部分にも引く
    paint_lines(&lanes_painter, rects.lanes, grid_lines);
    for (index, lane_rect) in visible_lanes {
        if let Some(Some(lane)) = lanes.get(index) {
            paint_waveform(&lanes_painter, lane_rect, vp, lane);
        }
        // 参照切れのソースのトラックは、波形の代わりに理由の文を出す
        if let Some(Some(note)) = notes.get(index) {
            lanes_painter.text(
                Pos2::new(
                    left + LANE_NOTE_PADDING,
                    lane_rect.top() + LANE_NOTE_PADDING,
                ),
                egui::Align2::LEFT_TOP,
                note,
                egui::FontId::proportional(13.0),
                LANE_NOTE_COLOR,
            );
        }
    }

    // 範囲選択 (時間ルーラーとレーンに帯で表示する)
    if let Some(selection) = selection {
        paint_selection_band(painter, rects.ruler, rects.lanes, vp, &selection);
    }

    // 時間ルーラーの目盛りと小節番号。 帯より上に描く。 目盛りの縦線は上の段の上端から下端まで引き、
    // 時刻の文字は縦線の 4 px 右に、行の箱の上端を上の段の上端の 1 px 上に合わせて置く (はみ出して切れる 1 px は
    // 書体の余白で、数字の形は切れない)
    let time_row_bottom = rects.ruler.top() + RULER_TIME_ROW_HEIGHT as f32;
    for (x, label) in visible_ticks(vp) {
        let x = left + x as f32;
        ruler_painter.line_segment(
            [
                Pos2::new(x, rects.ruler.top()),
                Pos2::new(x, time_row_bottom),
            ],
            Stroke::new(1.0, TICK_COLOR),
        );
        ruler_painter.text(
            Pos2::new(x + 4.0, rects.ruler.top() - 1.0),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::proportional(11.0),
            TICK_LABEL_COLOR,
        );
    }
    for &(x, number) in bar_numbers {
        ruler_painter.text(
            Pos2::new(left + x as f32 + 3.0, time_row_bottom + 1.0),
            egui::Align2::LEFT_TOP,
            number.to_string(),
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
fn paint_waveform(painter: &egui::Painter, lane_rect: Rect, vp: &TimeAxis, lane: &LaneSource<'_>) {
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
                    Stroke::new(1.0, lane.color),
                )
            })
            .collect();
        painter.extend(shapes);
    }
}

#[cfg(test)]
mod tests {
    use vox_core::{FrameCount, SourceHash, TrackKey, TrackRole};

    use super::*;

    fn track(id: u64) -> Arc<Track> {
        Arc::new(Track {
            id: TrackId(id),
            role: TrackRole::CoverVocal,
            source: SourceHash([0; 32]),
            name: String::new(),
            volume_db: 0.0,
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
        })
    }

    #[test]
    fn toggle_collapsed_twice_returns_to_expanded() {
        let mut timeline = TimelineState::new();
        assert!(!timeline.is_collapsed(TrackId(1)));
        timeline.toggle_collapsed(TrackId(1));
        assert!(timeline.is_collapsed(TrackId(1)));
        assert!(!timeline.is_collapsed(TrackId(2)));
        timeline.toggle_collapsed(TrackId(1));
        assert!(!timeline.is_collapsed(TrackId(1)));
    }

    #[test]
    fn set_lanes_forgets_the_state_of_a_missing_track() {
        let mut timeline = TimelineState::new();
        timeline.toggle_collapsed(TrackId(1));
        timeline.toggle_collapsed(TrackId(2));
        timeline.set_lanes(&[track(1), track(2)]);
        assert!(timeline.is_collapsed(TrackId(2)));
        assert_eq!(timeline.lane_axis.lane_height(1), 44.0);

        timeline.set_lanes(&[track(1)]);
        assert!(!timeline.is_collapsed(TrackId(2)));
        // 同じ識別子が後で現れても展開。 残ったトラックの状態は変わらない
        timeline.set_lanes(&[track(1), track(2)]);
        assert!(!timeline.is_collapsed(TrackId(2)));
        assert_eq!(timeline.lane_axis.lane_height(1), 96.0);
        assert!(timeline.is_collapsed(TrackId(1)));
        assert_eq!(timeline.lane_axis.lane_height(0), 44.0);
    }

    #[test]
    fn reset_lanes_expands_every_track_and_drops_the_lane_heights() {
        let mut timeline = TimelineState::new();
        timeline.toggle_collapsed(TrackId(1));
        timeline.set_lanes(&[track(1)]);
        assert!(timeline.is_collapsed(TrackId(1)));

        timeline.reset_lanes();
        assert!(!timeline.is_collapsed(TrackId(1)));
        assert_eq!(timeline.lane_axis.lane_index_at(0.0), None);
    }

    /// 左端 200、上端 50、幅 1000、高さ 400 のタイムライン。
    fn rects() -> TimelineRects {
        TimelineRects::new(Rect::from_min_max(
            Pos2::new(200.0, 50.0),
            Pos2::new(1200.0, 450.0),
        ))
    }

    /// 左端 200、上端 50、幅 `width`、レーンの領域の高さ `lanes_height` のタイムライン。
    fn sized(width: f32, lanes_height: f32) -> TimelineRects {
        TimelineRects::new(Rect::from_min_size(
            Pos2::new(200.0, 50.0),
            vec2(width, 30.0 + lanes_height + 16.0),
        ))
    }

    #[test]
    fn lane_offset_text_rounds_to_three_decimals_and_drops_the_sign_of_zero() {
        for (samples, expected) in [
            (5760, "+0.120 秒"),
            (-5760, "-0.120 秒"),
            (0, "0.000 秒"),
            (23, "0.000 秒"),
            (-23, "0.000 秒"),
            (24, "+0.001 秒"),
            (-24, "-0.001 秒"),
            (172_800_000, "+3600.000 秒"),
        ] {
            assert_eq!(lane_offset_text(samples, 48000), expected, "{samples}");
        }
    }

    #[test]
    fn the_ruler_ends_30px_below_the_top() {
        // 上端は 50
        let rects = rects();
        assert_eq!(
            rects.region_at(Pos2::new(700.0, 79.5)),
            Some(TimelineRegion::Ruler)
        );
        assert_eq!(
            rects.region_at(Pos2::new(700.0, 80.5)),
            Some(TimelineRegion::Lanes)
        );
        assert_eq!((rects.lanes.top(), rects.lanes.bottom()), (80.0, 434.0));
    }

    #[test]
    fn the_return_button_sits_8px_above_the_bottom_center_of_the_lanes() {
        // レーンの領域は x 200〜1200、y 80〜434
        assert_eq!(
            rects().return_button_rect(vec2(120.0, 32.0)),
            Some(Rect::from_min_max(
                Pos2::new(640.0, 394.0),
                Pos2::new(760.0, 426.0),
            ))
        );
    }

    #[test]
    fn the_return_button_needs_8px_on_every_side_in_the_lanes() {
        // 大きさ 120×32 は、136×48 の領域にちょうど入る
        for (width, lanes_height, fits) in [
            (136.0, 48.0, true),
            (135.0, 48.0, false),
            (136.0, 47.0, false),
        ] {
            let rects = sized(width, lanes_height);
            assert_eq!(
                rects.return_button_rect(vec2(120.0, 32.0)).is_some(),
                fits,
                "幅 {width}、高さ {lanes_height}"
            );
        }
    }

    fn column(x: f64, min: f32, max: f32) -> Column {
        Column { x, min, max }
    }

    #[test]
    fn fill_empty_columns_copies_the_previous_column_into_the_gap() {
        let mut columns = vec![
            column(3.0, -0.25, 0.5),
            column(4.0, -0.5, 0.75),
            column(7.0, -0.125, 0.25),
        ];
        fill_empty_columns(&mut columns);
        assert_eq!(
            columns,
            vec![
                column(3.0, -0.25, 0.5),
                column(4.0, -0.5, 0.75),
                column(5.0, -0.5, 0.75),
                column(6.0, -0.5, 0.75),
                column(7.0, -0.125, 0.25),
            ]
        );
    }

    #[test]
    fn fill_empty_columns_keeps_columns_without_a_gap_and_empty_input() {
        let mut columns = vec![
            column(-1.0, -0.25, 0.5),
            column(0.0, -0.5, 0.75),
            column(1.0, -0.125, 0.25),
        ];
        let expected = columns.clone();
        fill_empty_columns(&mut columns);
        assert_eq!(columns, expected);
        let mut none: Vec<Column> = Vec::new();
        fill_empty_columns(&mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn b7_scrollbar_row_is_split_into_the_scrollbar_and_the_zoom_buttons() {
        // 下端の 16 px (y 434..450) の行。 右端の 96 px (x 1104..1200) が拡大・縮小のボタン、残り (幅 904) がスクロールバー
        let rects = rects();
        assert_eq!(
            rects.scrollbar,
            Rect::from_min_max(Pos2::new(200.0, 434.0), Pos2::new(1104.0, 450.0))
        );
        assert_eq!(
            rects.zoom_buttons,
            Rect::from_min_max(Pos2::new(1104.0, 434.0), Pos2::new(1200.0, 450.0))
        );
    }

    #[test]
    fn b7_region_at_zoom_buttons_is_none_and_just_left_of_them_is_the_scrollbar() {
        let rects = rects();
        // 境界 x = 1104: 左 (1103.5) はスクロールバー、境界とその右はボタンの領域でどの領域でもない
        assert_eq!(
            rects.region_at(Pos2::new(1103.5, 442.0)),
            Some(TimelineRegion::Scrollbar)
        );
        for x in [1104.0, 1105.0, 1152.0, 1199.0, 1200.0] {
            assert_eq!(rects.region_at(Pos2::new(x, 442.0)), None, "x {x}");
        }
        // スクロールバーの左端と、時間ルーラー・レーンは変わらない
        assert_eq!(
            rects.region_at(Pos2::new(200.0, 442.0)),
            Some(TimelineRegion::Scrollbar)
        );
        assert_eq!(
            rects.region_at(Pos2::new(700.0, 60.0)),
            Some(TimelineRegion::Ruler)
        );
        assert_eq!(
            rects.region_at(Pos2::new(1190.0, 200.0)),
            Some(TimelineRegion::Lanes)
        );
    }

    #[test]
    fn b8_a_timeline_narrower_than_the_buttons_has_an_empty_scrollbar() {
        // 幅 50 px: スクロールバーは幅 0、ボタンの領域はタイムライン全体 (50 px)
        let rects = TimelineRects::new(Rect::from_min_max(
            Pos2::new(0.0, 0.0),
            Pos2::new(50.0, 100.0),
        ));
        assert_eq!(rects.scrollbar.width(), 0.0);
        assert_eq!(rects.zoom_buttons.left(), 0.0);
        assert_eq!(rects.zoom_buttons.right(), 50.0);
    }

    /// 曲が短くなった直後で、まだ制限をかけていない表示に、何も動かさない操作をしても、手の操作に数えない。
    #[test]
    fn an_operation_that_moves_nothing_is_not_a_hand_move_before_the_view_is_clamped() {
        let input = |playhead: f64, project_len: f64| crate::playback_paging::PagingInput {
            playhead: Seconds(playhead),
            playing: true,
            looping: true,
            reopening: false,
            button_down: false,
            project_len: Seconds(project_len),
        };
        for click_in_thumb in [false, true] {
            // 曲 40 秒の 10〜20 秒を表示して再生し、曲が 15 秒になる (表示開始時刻の上限は 5 秒)
            let mut timeline = TimelineState::new();
            timeline.viewport.width_px = 1000.0;
            timeline.viewport.start_sec = Seconds(10.0);
            timeline
                .paging
                .update(&mut timeline.viewport, input(12.0, 40.0));
            timeline.move_view_by_hand(Seconds(15.0), |viewport| {
                if click_in_thumb {
                    let (left, _) = viewport.thumb(Seconds(15.0));
                    viewport.click_groove(left + 1.0, Seconds(15.0));
                }
            });
            // 制限をかけた後に、再生位置が 2 秒へ折り返す。 休んでいなければ、そこが左端になる
            timeline.viewport.clamp(Seconds(15.0));
            timeline
                .paging
                .update(&mut timeline.viewport, input(2.0, 15.0));
            assert_eq!(
                timeline.viewport.start_sec,
                Seconds(2.0),
                "つまみの中のクリック {click_in_thumb}"
            );
        }
    }
}
