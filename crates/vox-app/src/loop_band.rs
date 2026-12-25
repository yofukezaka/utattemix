//! ループ範囲の帯と、両端の線 (feature doc f148)。
//!
//! x は表示幅の左端を 0 とする px。 端の当たり判定と止まる所は egui の型を持たない計算で、描画はここに 1 つだけ置く。

use vox_core::{MIN_LOOP_RANGE_SECONDS, Seconds};

use crate::time_axis::TimeAxis;

/// 端の線をつかめる距離 (px)。 線から左右にこの距離まで (ちょうどを含む)。
pub const LOOP_EDGE_GRAB_PX: f64 = 5.0;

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
