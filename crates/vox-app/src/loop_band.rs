//! ループ範囲の帯と、両端の線 (feature doc f148)。
//!
//! x は表示幅の左端を 0 とする px。 端の当たり判定、止まる所、端のドラッグの途中の範囲は egui の型を持たない計算で、
//! 描画はここに 1 つだけ置く。

use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use vox_core::{MIN_LOOP_RANGE_SECONDS, Seconds};

use crate::theme;
use crate::time_axis::TimeAxis;

/// 端の線をつかめる距離 (px)。 線から左右にこの距離まで (ちょうどを含む)。
pub const LOOP_EDGE_GRAB_PX: f64 = 5.0;
/// 帯の塗りの不透明度 (0〜255。 ループ再生がオン、オフ)。
const BAND_ALPHA_LOOPING: u8 = 48;
const BAND_ALPHA_NOT_LOOPING: u8 = 20;
/// 端の線の不透明度 (0〜255。 ループ再生がオン、オフ)。
const LINE_ALPHA_LOOPING: u8 = 230;
const LINE_ALPHA_NOT_LOOPING: u8 = 90;
/// 端の線の太さ (px)。
const LINE_WIDTH: f32 = 1.5;

/// ループ範囲の端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopEdge {
    Start,
    End,
}

/// 線の位置と距離の比較で、浮動小数点数の誤差として許す大きさ (px)。 表示の端ちょうどの線と、5 px ちょうど・
/// 同じ距離の判定を落とさないために使う。
const PX_TOLERANCE: f64 = 1e-6;
/// 止まる所の下限が上限をこの大きさ (秒) まで超えても、動ける所があるとする。 ループ範囲の長さの下限の判定
/// (vox-core) が許す 1e-9 秒より小さい。
const STOP_TOLERANCE_SEC: f64 = 5e-10;

/// 端の線の x。 表示の外 (x が 0 未満か表示幅より右) の線は `None`。
fn edge_line_x(vp: &TimeAxis, time: Seconds) -> Option<f64> {
    let x = vp.time_to_x(time);
    (-PX_TOLERANCE..=vp.width_px + PX_TOLERANCE)
        .contains(&x)
        .then(|| x.clamp(0.0, vp.width_px))
}

/// つかめる端。 近い方、同じ距離なら終わり。
pub fn loop_edge_at(range: (Seconds, Seconds), vp: &TimeAxis, x: f64) -> Option<LoopEdge> {
    let distance = |time| {
        edge_line_x(vp, time)
            .map(|line| (line - x).abs())
            .filter(|&distance| distance <= LOOP_EDGE_GRAB_PX + PX_TOLERANCE)
    };
    match (distance(range.0), distance(range.1)) {
        (Some(start), Some(end)) if start + PX_TOLERANCE < end => Some(LoopEdge::Start),
        (_, Some(_)) => Some(LoopEdge::End),
        (Some(_), None) => Some(LoopEdge::Start),
        (None, None) => None,
    }
}

/// `edge` を `time` へ動かした範囲。 止まる所に収める。 動ける所がなければ `range` のまま。
pub fn move_loop_edge(
    range: (Seconds, Seconds),
    edge: LoopEdge,
    time: Seconds,
    project_len: Seconds,
) -> (Seconds, Seconds) {
    let (start, end) = range;
    let (lower, upper) = match edge {
        LoopEdge::Start => (0.0, (end.0 - MIN_LOOP_RANGE_SECONDS).min(project_len.0)),
        LoopEdge::End => (start.0 + MIN_LOOP_RANGE_SECONDS, project_len.0),
    };
    if lower - upper > STOP_TOLERANCE_SEC {
        return range;
    }
    // 誤差の分だけ下限が上限を超えるときは、上限 (曲の終わりか、反対の端の 0.1 秒の所) にする
    let moved = Seconds(time.0.max(lower).min(upper));
    match edge {
        LoopEdge::Start => (moved, end),
        LoopEdge::End => (start, moved),
    }
}

/// ループ範囲の端を押してから離すまでの状態。 離すまで `Session` のループ範囲は変えず、動かした後の範囲は
/// ポインターの位置と今の表示から、そのつど求める (途中の拡大・スクロールの後も、端はポインターに付く)。
#[derive(Debug, Clone, Copy)]
pub struct LoopEdgeDrag {
    /// 押した時点の範囲。
    range: (Seconds, Seconds),
    edge: LoopEdge,
    /// 押した時点の、端の線の x − ポインターの x。 押した瞬間に端が飛ばないように、保って動かす。
    grab_offset: f64,
    /// ドラッグ中のポインターの x。 ドラッグになる前は `None`。
    pointer_x: Option<f64>,
}

impl LoopEdgeDrag {
    /// x で押した。 つかめる端がなければ `None`。
    pub fn press(range: (Seconds, Seconds), vp: &TimeAxis, x: f64) -> Option<Self> {
        let edge = loop_edge_at(range, vp, x)?;
        let time = match edge {
            LoopEdge::Start => range.0,
            LoopEdge::End => range.1,
        };
        Some(Self {
            range,
            edge,
            grab_offset: vp.time_to_x(time) - x,
            pointer_x: None,
        })
    }

    /// ドラッグでポインターが x へ動いた。
    pub fn move_to(&mut self, x: f64) {
        self.pointer_x = Some(x);
    }

    /// 押した時点の範囲。
    pub fn pressed_range(&self) -> (Seconds, Seconds) {
        self.range
    }

    /// 今の表示とポインターでの範囲。 ドラッグになる前は押した時点の範囲。
    pub fn range(&self, vp: &TimeAxis, project_len: Seconds) -> (Seconds, Seconds) {
        let Some(pointer_x) = self.pointer_x else {
            return self.range;
        };
        let x = (pointer_x + self.grab_offset).clamp(0.0, vp.width_px);
        move_loop_edge(self.range, self.edge, vp.x_to_time(x), project_len)
    }
}

/// ループ範囲の帯と両端の線を描く。 `area` は時間ルーラーの上端からレーンの下端まで (左端が表示幅の x = 0)。
/// 帯は表示の中の部分だけ、線は表示の中にある端だけを描く。 ループ再生がオフ (`looping` が偽) の間は薄くする。
pub fn paint_loop_band(
    painter: &egui::Painter,
    area: Rect,
    vp: &TimeAxis,
    range: (Seconds, Seconds),
    looping: bool,
) {
    let (band_alpha, line_alpha) = if looping {
        (BAND_ALPHA_LOOPING, LINE_ALPHA_LOOPING)
    } else {
        (BAND_ALPHA_NOT_LOOPING, LINE_ALPHA_NOT_LOOPING)
    };
    let color = |alpha| {
        let base = theme::LOOP_RANGE;
        Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha)
    };
    let painter = painter.with_clip_rect(area);
    let x_on_screen = |x: f64| area.left() + x as f32;

    let start = vp.time_to_x(range.0).clamp(0.0, vp.width_px);
    let end = vp.time_to_x(range.1).clamp(0.0, vp.width_px);
    if end > start {
        let band = Rect::from_min_max(
            Pos2::new(x_on_screen(start), area.top()),
            Pos2::new(x_on_screen(end), area.bottom()),
        );
        painter.rect_filled(band, 0.0, color(band_alpha));
    }
    for x in [range.0, range.1]
        .into_iter()
        .filter_map(|time| edge_line_x(vp, time))
    {
        let x = x_on_screen(x);
        painter.line_segment(
            [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
            Stroke::new(LINE_WIDTH, color(line_alpha)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表示は開始 0 秒、100 px/秒、幅 1000 px。
    fn view() -> TimeAxis {
        TimeAxis::new(1000.0)
    }

    fn range(start: f64, end: f64) -> (Seconds, Seconds) {
        (Seconds(start), Seconds(end))
    }

    #[track_caller]
    fn assert_range(actual: (Seconds, Seconds), start: f64, end: f64) {
        assert!(
            (actual.0.0 - start).abs() < 1e-9 && (actual.1.0 - end).abs() < 1e-9,
            "actual ({}, {}), expected ({start}, {end})",
            actual.0.0,
            actual.1.0
        );
    }

    #[test]
    fn u3_grab_width() {
        // 線は x = 200 と 400
        for (x, expected) in [
            (194.9, None),
            (195.0, Some(LoopEdge::Start)),
            (205.0, Some(LoopEdge::Start)),
            (205.1, None),
            (395.0, Some(LoopEdge::End)),
            (300.0, None),
        ] {
            assert_eq!(loop_edge_at(range(2.0, 4.0), &view(), x), expected, "x {x}");
        }
    }

    #[test]
    fn u3_nearest_edge_and_tie() {
        // 50 px/秒で、線は x = 100 と 105
        let mut vp = view();
        vp.pixels_per_second = 50.0;
        for (x, expected) in [
            (102.0, LoopEdge::Start),
            (102.5, LoopEdge::End),
            (103.0, LoopEdge::End),
        ] {
            assert_eq!(
                loop_edge_at(range(2.0, 2.1), &vp, x),
                Some(expected),
                "x {x}"
            );
        }
    }

    #[test]
    fn hidden_edges_are_not_grabbed() {
        let mut vp = view();
        vp.start_sec = Seconds(2.0);
        // 始めの線が左の外 (x = -2) と、左端ちょうど (x = 0)
        assert_eq!(loop_edge_at(range(1.98, 5.0), &vp, 1.0), None);
        assert_eq!(
            loop_edge_at(range(2.0, 5.0), &vp, 1.0),
            Some(LoopEdge::Start)
        );
        // 終わりの線が右の外 (x = 1002) と、右端ちょうど (x = 1000)
        assert_eq!(loop_edge_at(range(3.0, 12.02), &vp, 999.0), None);
        assert_eq!(
            loop_edge_at(range(3.0, 12.0), &vp, 999.0),
            Some(LoopEdge::End)
        );
    }

    #[test]
    fn u4_start_stops() {
        for (time, expected) in [
            (-1.0, 0.0),
            (0.0, 0.0),
            (2.5, 2.5),
            (2.9, 2.9),
            (2.95, 2.9),
            (5.0, 2.9),
        ] {
            let moved = move_loop_edge(
                range(1.0, 3.0),
                LoopEdge::Start,
                Seconds(time),
                Seconds(10.0),
            );
            assert_range(moved, expected, 3.0);
        }
    }

    #[test]
    fn u4_end_stops() {
        for (time, expected) in [
            (0.0, 1.1),
            (1.1, 1.1),
            (1.05, 1.1),
            (9.99, 9.99),
            (10.0, 10.0),
            (11.0, 10.0),
        ] {
            let moved =
                move_loop_edge(range(1.0, 3.0), LoopEdge::End, Seconds(time), Seconds(10.0));
            assert_range(moved, 1.0, expected);
        }
    }

    #[test]
    fn u4_song_end_before_the_range_end() {
        let len = Seconds(3.0);
        let start = move_loop_edge(range(1.0, 5.0), LoopEdge::Start, Seconds(4.0), len);
        assert_range(start, 3.0, 5.0);
        let end = move_loop_edge(range(1.0, 5.0), LoopEdge::End, Seconds(4.5), len);
        assert_range(end, 1.0, 3.0);
    }

    #[test]
    fn u4_no_room_does_not_move() {
        let len = Seconds(3.0);
        for (from, edge, time, expected) in [
            ((2.95, 5.0), LoopEdge::End, 4.0, (2.95, 5.0)),
            ((2.9, 5.0), LoopEdge::End, 4.0, (2.9, 3.0)),
            ((4.0, 5.0), LoopEdge::End, 2.0, (4.0, 5.0)),
            ((4.0, 5.0), LoopEdge::Start, 4.5, (3.0, 5.0)),
        ] {
            let moved = move_loop_edge(range(from.0, from.1), edge, Seconds(time), len);
            assert_range(moved, expected.0, expected.1);
        }
    }

    #[test]
    fn rounding_keeps_exactly_a_tenth() {
        // 0.2 + 0.1 は浮動小数点数では 0.3 よりわずかに大きい。 ちょうど 0.1 秒の所は落とさない
        let moved = move_loop_edge(range(0.2, 1.0), LoopEdge::End, Seconds(1.0), Seconds(0.3));
        assert_range(moved, 0.2, 0.3);
    }

    #[test]
    fn empty_project() {
        let len = Seconds(0.0);
        let end = move_loop_edge(range(1.0, 2.0), LoopEdge::End, Seconds(0.5), len);
        assert_range(end, 1.0, 2.0);
        let start = move_loop_edge(range(1.0, 2.0), LoopEdge::Start, Seconds(0.5), len);
        assert_range(start, 0.0, 2.0);
    }
}
