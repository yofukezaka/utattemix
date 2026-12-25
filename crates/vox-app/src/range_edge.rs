//! 範囲の端 (ループ範囲と範囲選択) の種類、線の位置、当たり判定。 egui の型を持たない計算。
//!
//! x は表示幅の左端を 0 とする px。

use vox_core::Seconds;

use crate::time_axis::TimeAxis;

/// 端をつかめる距離 (px)。 端の位置から左右にこの距離まで (ちょうどを含む)。
pub const EDGE_GRAB_PX: f64 = 5.0;

/// 表示の左端・右端ちょうどの端を落とさないために、浮動小数点数の誤差として許す大きさ (px)。
const VIEW_TOLERANCE_PX: f64 = 1e-6;

/// 範囲の端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeEdge {
    Start,
    End,
}

/// 端の線の x。 表示の外 (x が 0 未満か表示幅より右) の端は `None`。
pub fn edge_line_x(vp: &TimeAxis, time: Seconds) -> Option<f64> {
    let x = vp.time_to_x(time);
    (-VIEW_TOLERANCE_PX..=vp.width_px + VIEW_TOLERANCE_PX)
        .contains(&x)
        .then(|| x.clamp(0.0, vp.width_px))
}

/// x でつかめる端。 近い方、同じ距離なら終わり。 `tolerance` は距離の比較で許す誤差 (px)。
pub fn edge_at(
    range: (Seconds, Seconds),
    vp: &TimeAxis,
    x: f64,
    tolerance: f64,
) -> Option<RangeEdge> {
    let distance = |time| {
        edge_line_x(vp, time)
            .map(|line| (line - x).abs())
            .filter(|&distance| distance <= EDGE_GRAB_PX + tolerance)
    };
    match (distance(range.0), distance(range.1)) {
        (Some(start), Some(end)) if start + tolerance < end => Some(RangeEdge::Start),
        (_, Some(_)) => Some(RangeEdge::End),
        (Some(_), None) => Some(RangeEdge::Start),
        (None, None) => None,
    }
}
