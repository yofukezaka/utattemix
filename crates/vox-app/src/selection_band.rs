//! 範囲選択のドラッグ (新しく選ぶ・端を動かす) の状態と、範囲選択の帯と縦線の描画 (feature doc f180)。
//!
//! x は表示幅の左端を 0 とする px。 端の当たり判定と、ドラッグの途中の範囲は egui の型を持たない計算で、
//! 描画はここに 1 つだけ置く。

use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use vox_core::Seconds;

use crate::interaction::{
    Gesture, POINTER_TOLERANCE_PX, Surface, TimeSelection, TimelineEdit, clamped_time_at,
    resolve_gesture,
};
use crate::range_edge::{RangeEdge, edge_at, edge_line_x};
use crate::time_axis::TimeAxis;

/// 範囲選択の帯の色 (強調の色の半透明)。
const SELECTION_FILL: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0x9F, 0x45, 40);
/// ドラッグ中の縦線の色 (帯と同じ色で、帯より濃い)。
const SELECTION_LINE: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0x9F, 0x45, 230);
/// ドラッグ中の縦線の太さ (px)。
const LINE_WIDTH: f32 = 1.5;

/// x でつかめる範囲選択の端。 近い方、同じ距離なら終わり。
pub fn selection_edge_at(selection: TimeSelection, vp: &TimeAxis, x: f64) -> Option<RangeEdge> {
    edge_at(
        (selection.start_sec, selection.end_sec),
        vp,
        x,
        POINTER_TOLERANCE_PX,
    )
}

/// 端のドラッグでつかんだ端。
#[derive(Debug, Clone, Copy)]
struct GrabbedEdge {
    /// 押した時点の範囲選択。
    pressed: TimeSelection,
    /// つかんだ端の元の時刻。
    time: Seconds,
}

/// 範囲選択のドラッグを押してから離すまでの状態。 離すまで範囲選択の値は変えず、描く範囲と離したときの値は、
/// ポインターの位置と今の表示から、そのつど同じ計算 (`resolve_gesture` のドラッグの分岐) で求める。
#[derive(Debug, Clone, Copy)]
pub struct SelectionDrag {
    /// 動かない側の時刻。 新しく選ぶときは押した位置の時刻、端のドラッグは反対の端の元の値。
    fixed: Seconds,
    /// 動かす側の x − ポインターの x。 端のドラッグでは、押した瞬間に端が飛ばないように保つ。
    grab_offset: f64,
    /// 端のドラッグのときだけ、つかんだ端。 新しく選ぶドラッグは `None`。
    edge: Option<GrabbedEdge>,
    /// ドラッグ中のポインターの x。 ドラッグになる前は `None`。
    pointer_x: Option<f64>,
}

impl SelectionDrag {
    /// x で端をつかむ。 つかめる端がなければ `None`。
    pub fn press_edge(selection: TimeSelection, vp: &TimeAxis, x: f64) -> Option<Self> {
        let (time, fixed) = match selection_edge_at(selection, vp, x)? {
            RangeEdge::Start => (selection.start_sec, selection.end_sec),
            RangeEdge::End => (selection.end_sec, selection.start_sec),
        };
        Some(Self {
            fixed,
            grab_offset: vp.time_to_x(time) - x,
            edge: Some(GrabbedEdge {
                pressed: selection,
                time,
            }),
            pointer_x: None,
        })
    }

    /// x で押して、新しく選ぶ。 動かない側は、今の表示での x の時刻。
    pub fn press_new(vp: &TimeAxis, x: f64) -> Self {
        Self {
            fixed: clamped_time_at(vp, x),
            grab_offset: 0.0,
            edge: None,
            pointer_x: None,
        }
    }

    /// ドラッグでポインターが x へ動いた。
    pub fn move_to(&mut self, x: f64) {
        self.pointer_x = Some(x);
    }

    /// 端をつかんでいるか。
    pub fn holds_edge(&self) -> bool {
        self.edge.is_some()
    }

    /// 離したときの結果。 `current` は今の範囲選択。 端のドラッグで、`current` が押した時点と違えば何もしない
    /// (途中で消えた・替わった)。
    pub fn release(&self, current: Option<TimeSelection>, vp: &TimeAxis) -> TimelineEdit {
        match self.pointer_x {
            Some(pointer_x) if !self.is_stale(current) => self.resolve(pointer_x, vp),
            _ => TimelineEdit::None,
        }
    }

    /// 今描くもの。 ドラッグになる前と、端のドラッグで `current` が押した時点と違うときは、`current` をそのまま。
    pub fn shown(&self, current: Option<TimeSelection>, vp: &TimeAxis) -> Option<ShownSelection> {
        let Some(pointer_x) = self.pointer_x.filter(|_| !self.is_stale(current)) else {
            return current.map(ShownSelection::resting);
        };
        let range = match self.resolve(pointer_x, vp) {
            TimelineEdit::Select(range) => range,
            // 長さ 0。 帯はなく、2 本の縦線が動かない側に重なる
            _ => TimeSelection {
                start_sec: self.fixed,
                end_sec: self.fixed,
            },
        };
        Some(ShownSelection {
            range,
            dragging: true,
        })
    }

    /// 端のドラッグで、元の範囲選択が消えたか替わったか。
    fn is_stale(&self, current: Option<TimeSelection>) -> bool {
        self.edge.is_some_and(|edge| current != Some(edge.pressed))
    }

    /// ポインターが `pointer_x` にあるときの結果 (`Select` か `ClearSelection`)。
    fn resolve(&self, pointer_x: f64, vp: &TimeAxis) -> TimelineEdit {
        let to = pointer_x + self.grab_offset;
        let gesture = Gesture::Drag {
            fixed: self.fixed,
            to,
        };
        let edit = resolve_gesture(Surface::Ruler, gesture, vp);
        match (edit, self.edge) {
            // つかんだ端を元の位置に戻したら、換算の誤差を入れずに押した時点の値を返す
            (TimelineEdit::Select(_), Some(edge))
                if (to.clamp(0.0, vp.width_px) - vp.time_to_x(edge.time)).abs()
                    <= POINTER_TOLERANCE_PX =>
            {
                TimelineEdit::Select(edge.pressed)
            }
            _ => edit,
        }
    }
}

/// 画面に出す範囲選択。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShownSelection {
    /// 描く範囲。 長さ 0 のドラッグ中は、始め = 終わり = 動かない側。
    pub range: TimeSelection,
    /// ドラッグ中か (時間ルーラーの中の縦線を出すか)。
    pub dragging: bool,
}

impl ShownSelection {
    /// ドラッグ中でない範囲選択。
    pub fn resting(range: TimeSelection) -> Self {
        Self {
            range,
            dragging: false,
        }
    }
}

/// 範囲選択の帯と、ドラッグ中なら時間ルーラーの中の縦線を描く。 `ruler` と `lanes` の左端が表示幅の x = 0。
/// 帯は時間ルーラーの上端からレーンの下端まで、表示の中の部分だけを塗る。 縦線は表示の中にある端だけに引く。
pub fn paint_selection_band(
    painter: &egui::Painter,
    ruler: Rect,
    lanes: Rect,
    vp: &TimeAxis,
    shown: &ShownSelection,
) {
    let painter = painter.with_clip_rect(Rect::from_min_max(
        ruler.min,
        Pos2::new(ruler.right(), lanes.bottom()),
    ));
    let x_on_screen = |x: f64| ruler.left() + x as f32;
    let range = shown.range;

    let start = vp.time_to_x(range.start_sec).clamp(0.0, vp.width_px);
    let end = vp.time_to_x(range.end_sec).clamp(0.0, vp.width_px);
    if end > start {
        let band = Rect::from_min_max(
            Pos2::new(x_on_screen(start), ruler.top()),
            Pos2::new(x_on_screen(end), lanes.bottom()),
        );
        painter.rect_filled(band, 0.0, SELECTION_FILL);
    }
    if !shown.dragging {
        return;
    }
    for x in [range.start_sec, range.end_sec]
        .into_iter()
        .filter_map(|time| edge_line_x(vp, time))
    {
        let x = x_on_screen(x);
        painter.line_segment(
            [Pos2::new(x, ruler.top()), Pos2::new(x, ruler.bottom())],
            Stroke::new(LINE_WIDTH, SELECTION_LINE),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表示は開始 0 秒、100 px/秒、幅 1000 px。
    fn view() -> TimeAxis {
        TimeAxis {
            start_sec: Seconds(0.0),
            pixels_per_second: 100.0,
            width_px: 1000.0,
        }
    }

    fn selection(start_sec: f64, end_sec: f64) -> TimeSelection {
        TimeSelection {
            start_sec: Seconds(start_sec),
            end_sec: Seconds(end_sec),
        }
    }

    /// 端をつかむ。 つかめなければ失敗する。
    #[track_caller]
    fn grab(range: TimeSelection, vp: &TimeAxis, x: f64) -> SelectionDrag {
        let drag = SelectionDrag::press_edge(range, vp, x);
        assert!(drag.is_some(), "x {x} で端をつかめる");
        drag.unwrap()
    }

    #[track_caller]
    fn assert_selects(edit: TimelineEdit, start: f64, end: f64) {
        assert!(
            matches!(edit, TimelineEdit::Select(range)
                if (range.start_sec.0 - start).abs() < 1e-9 && (range.end_sec.0 - end).abs() < 1e-9),
            "actual {edit:?}, expected Select({start}, {end})"
        );
    }

    #[test]
    fn u3_an_edge_is_grabbed_up_to_five_pixels() {
        // 端は x = 200 と 400
        for (x, expected) in [
            (194.9, None),
            (195.0, Some(RangeEdge::Start)),
            (194.9995, Some(RangeEdge::Start)),
            (205.0, Some(RangeEdge::Start)),
            (205.0005, Some(RangeEdge::Start)),
            (205.1, None),
            (395.0, Some(RangeEdge::End)),
        ] {
            assert_eq!(
                selection_edge_at(selection(2.0, 4.0), &view(), x),
                expected,
                "x {x}"
            );
        }
    }

    #[test]
    fn u3_the_nearer_edge_wins_and_the_end_wins_a_tie() {
        // 50 px/秒で、端は x = 100 と 105
        let mut vp = view();
        vp.pixels_per_second = 50.0;
        for (x, expected) in [
            (102.0, RangeEdge::Start),
            (102.5, RangeEdge::End),
            (103.0, RangeEdge::End),
        ] {
            assert_eq!(
                selection_edge_at(selection(2.0, 2.1), &vp, x),
                Some(expected),
                "x {x}"
            );
        }
    }

    #[test]
    fn u3_an_edge_outside_the_view_is_not_grabbed() {
        let mut vp = view();
        vp.start_sec = Seconds(2.0);
        // 始めが左の外 (x = -2) と、左端ちょうど (x = 0)
        assert_eq!(selection_edge_at(selection(1.98, 5.0), &vp, 1.0), None);
        assert_eq!(
            selection_edge_at(selection(2.0, 5.0), &vp, 1.0),
            Some(RangeEdge::Start)
        );
        // 終わりが右の外 (x = 1002) と、右端ちょうど (x = 1000)
        assert_eq!(selection_edge_at(selection(3.0, 12.02), &vp, 999.0), None);
        assert_eq!(
            selection_edge_at(selection(3.0, 12.0), &vp, 999.0),
            Some(RangeEdge::End)
        );
    }

    #[test]
    fn u11_an_edge_put_back_where_it_was_keeps_the_pressed_values_bit_for_bit() {
        // 2 進数で割り切れない値。 始めの端は x = 201.3456789
        let range = selection(2.013_456_789, 4.1);
        let press = f64::from(201.3_f32);
        let mut drag = grab(range, &view(), press);
        drag.move_to(500.0);
        drag.move_to(press);
        let edit = drag.release(Some(range), &view());
        assert!(
            matches!(edit, TimelineEdit::Select(kept)
                if kept.start_sec.0.to_bits() == 2.013_456_789_f64.to_bits()
                    && kept.end_sec.0.to_bits() == 4.1_f64.to_bits()),
            "{edit:?}"
        );
    }

    #[test]
    fn u5_edges_that_share_almost_one_x_stay_ordered_and_clear_when_put_back() {
        // 0.5 px/秒で、端は x = 1.0 と 1.00005
        let mut vp = view();
        vp.pixels_per_second = 0.5;
        let range = selection(2.0, 2.0001);
        let mut drag = grab(range, &vp, 1.0);
        drag.move_to(11.0);
        assert_selects(drag.release(Some(range), &vp), 2.0, 22.0001);
        drag.move_to(1.0);
        assert_eq!(drag.release(Some(range), &vp), TimelineEdit::ClearSelection);
    }

    #[test]
    fn u11_an_edge_drag_does_nothing_once_the_selection_is_gone_or_replaced() {
        let range = selection(2.0, 4.0);
        let mut drag = grab(range, &view(), 200.0);
        drag.move_to(300.0);
        for current in [None, Some(selection(6.0, 8.0))] {
            assert_eq!(
                drag.release(current, &view()),
                TimelineEdit::None,
                "{current:?}"
            );
            assert_eq!(
                drag.shown(current, &view()),
                current.map(|range| ShownSelection {
                    range,
                    dragging: false
                }),
                "{current:?}"
            );
        }
    }
}
