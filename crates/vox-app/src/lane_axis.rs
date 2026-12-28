//! レーンの縦の位置の計算 (`LaneAxis`)。
//!
//! 縦スクロール量の制限とホイールの 1 段、押した y のレーンの番号、レーンの上端の y と高さを 1 か所に集める。
//! 波形のレーンとトラック一覧の行は同じ y に並ぶので、どちらもここで位置を求める。
//! egui の型を持たない純粋なロジック。

/// 展開したレーン (トラックごとの波形の段) の高さ (px)。
pub const LANE_HEIGHT: f64 = 96.0;
/// 縮小したレーンの高さ (px)。
pub const COLLAPSED_LANE_HEIGHT: f64 = 44.0;
/// 縦スクロールの 1 段 (1 ノッチ) の量 (px)。
pub const VERTICAL_SCROLL_STEP_PX: f64 = 40.0;

/// 縦スクロール量、表示の高さ、レーンの高さの並び。
/// レーンの y = 領域の上端 − 縦スクロール量 + それより上のレーンの高さの合計。
#[derive(Debug, Clone, PartialEq)]
pub struct LaneAxis {
    /// 縦スクロール量 (px)。 0 以上。
    pub vertical_scroll: f64,
    /// レーンの表示領域の高さ (px)。
    pub view_height: f64,
    /// 各レーンの下の境の位置 (先頭のレーンの上端からの距離、px)。 表示の順で、後ろほど大きい。
    bottoms: Vec<f64>,
}

impl LaneAxis {
    /// 縦スクロール量 0、表示の高さ 0 で、レーンがない `LaneAxis`。
    pub fn new() -> Self {
        Self {
            vertical_scroll: 0.0,
            view_height: 0.0,
            bottoms: Vec::new(),
        }
    }

    /// レーンの並びを置き換える。 `collapsed` は表示の順の、各レーンを縮小しているかどうか。
    /// 縦スクロール量の制限はかけない (`clamp`)。
    pub fn set_lanes(&mut self, collapsed: impl IntoIterator<Item = bool>) {
        self.bottoms.clear();
        let mut bottom = 0.0;
        for collapsed in collapsed {
            bottom += if collapsed {
                COLLAPSED_LANE_HEIGHT
            } else {
                LANE_HEIGHT
            };
            self.bottoms.push(bottom);
        }
    }

    /// レーンをすべてなくす。
    pub fn clear_lanes(&mut self) {
        self.bottoms.clear();
    }

    /// 縦スクロール量の不変条件。 0 以上、`max(0, レーンの高さの合計 − 表示の高さ)` 以下にする。
    pub fn clamp(&mut self) {
        let total = self.bottoms.last().copied().unwrap_or(0.0);
        let upper = (total - self.view_height).max(0.0);
        self.vertical_scroll = self.vertical_scroll.max(0.0).min(upper);
    }

    /// 縦スクロール量を `notches` 段 (手前 (下) が正) 動かし、制限をかける。
    pub fn scroll_by_notches(&mut self, notches: i32) {
        self.vertical_scroll += f64::from(notches) * VERTICAL_SCROLL_STEP_PX;
        self.clamp();
    }

    /// レーンの領域の上端からの距離 `y_from_top` (縦スクロールの前) にあるレーンの番号。
    /// 先頭のレーンの上端 (縦スクロールを足した後の位置が負) より上と、最後のレーンの下は `None`。
    pub fn lane_index_at(&self, y_from_top: f64) -> Option<usize> {
        let from_top = y_from_top + self.vertical_scroll;
        if from_top.is_nan() || from_top < 0.0 {
            return None;
        }
        let index = self.bottoms.partition_point(|&bottom| bottom <= from_top);
        (index < self.bottoms.len()).then_some(index)
    }

    /// `index` 番目のレーンの上端の y。 `area_top` はレーンの領域の上端。
    pub fn lane_top(&self, index: usize, area_top: f32) -> f32 {
        area_top - self.vertical_scroll as f32 + self.offset(index) as f32
    }

    /// `index` 番目のレーンの高さ (px)。 レーンがない番号では 0。
    pub fn lane_height(&self, index: usize) -> f32 {
        self.bottoms
            .get(index)
            .map_or(0.0, |bottom| (bottom - self.offset(index)) as f32)
    }

    /// 先頭のレーンの上端から、`index` 番目のレーンの上端までの距離 (px)。
    fn offset(&self, index: usize) -> f64 {
        index
            .checked_sub(1)
            .and_then(|above| self.bottoms.get(above))
            .copied()
            .unwrap_or(0.0)
    }
}

impl Default for LaneAxis {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `collapsed` の順の高さのレーンを持つ `LaneAxis`。
    fn axis_with(
        collapsed: impl IntoIterator<Item = bool>,
        vertical_scroll: f64,
        view_height: f64,
    ) -> LaneAxis {
        let mut axis = LaneAxis::new();
        axis.vertical_scroll = vertical_scroll;
        axis.view_height = view_height;
        axis.set_lanes(collapsed);
        axis
    }

    /// 展開 (96 px)、縮小 (44 px)、展開 (96 px) の 3 本。 合計 236 px。
    fn mixed(vertical_scroll: f64, view_height: f64) -> LaneAxis {
        axis_with([false, true, false], vertical_scroll, view_height)
    }

    /// 展開した (96 px の) レーン `count` 本。
    fn expanded(count: usize, vertical_scroll: f64, view_height: f64) -> LaneAxis {
        axis_with(
            std::iter::repeat_n(false, count),
            vertical_scroll,
            view_height,
        )
    }

    #[test]
    fn lanes_of_mixed_heights_start_below_the_ones_above() {
        let a = mixed(0.0, 400.0);
        assert_eq!(
            [a.lane_top(0, 0.0), a.lane_top(1, 0.0), a.lane_top(2, 0.0)],
            [0.0, 96.0, 140.0]
        );
        assert_eq!(
            [a.lane_height(0), a.lane_height(1), a.lane_height(2)],
            [96.0, 44.0, 96.0]
        );
    }

    #[test]
    fn lane_index_at_splits_at_each_lane_bottom_and_ends_below_the_last_lane() {
        let a = mixed(0.0, 400.0);
        for (y, expected) in [
            (-0.5, None),
            (0.0, Some(0)),
            (95.5, Some(0)),
            (96.0, Some(1)),
            (139.5, Some(1)),
            (140.0, Some(2)),
            (235.5, Some(2)),
            (236.0, None),
        ] {
            assert_eq!(a.lane_index_at(y), expected, "y {y}");
        }
    }

    #[test]
    fn lane_index_at_adds_the_vertical_scroll() {
        let a = mixed(40.0, 100.0);
        for (y, expected) in [
            (55.5, Some(0)),
            (56.0, Some(1)),
            (99.5, Some(1)),
            (100.0, Some(2)),
            (195.5, Some(2)),
            (196.0, None),
        ] {
            assert_eq!(a.lane_index_at(y), expected, "y {y}");
        }
    }

    #[test]
    fn lane_index_at_is_none_for_nan() {
        assert_eq!(mixed(0.0, 400.0).lane_index_at(f64::NAN), None);
    }

    #[test]
    fn lane_top_is_area_top_minus_scroll_plus_the_heights_above() {
        let a = mixed(0.0, 400.0);
        assert_eq!(a.lane_top(0, 24.0), 24.0);
        assert_eq!(a.lane_top(2, 24.0), 164.0);
        let scrolled = mixed(40.0, 100.0);
        assert_eq!(scrolled.lane_top(0, 24.0), -16.0);
        assert_eq!(scrolled.lane_top(2, 24.0), 124.0);
    }

    #[test]
    fn clamp_keeps_the_scroll_between_zero_and_the_overflow_of_mixed_lanes() {
        // 合計 236 px、表示の高さ 100 px → 上限 136。
        for (offset, view_height, expected) in [
            (136.0, 100.0, 136.0),
            (137.0, 100.0, 136.0),
            (-1.0, 100.0, 0.0),
            // レーンが表示に収まるなら 0。
            (50.0, 400.0, 0.0),
        ] {
            let mut a = mixed(offset, view_height);
            a.clamp();
            assert_eq!(
                a.vertical_scroll, expected,
                "offset {offset}, view {view_height}"
            );
        }
    }

    #[test]
    fn clear_lanes_leaves_no_lane_and_no_overflow() {
        let mut a = mixed(50.0, 100.0);
        a.clear_lanes();
        assert_eq!(a.lane_index_at(0.0), None);
        a.clamp();
        assert_eq!(a.vertical_scroll, 0.0);
    }

    #[test]
    fn u11_vertical_scroll_clamp_bounds() {
        // 10 レーン = 960 px、表示の高さ 400 px → 上限 560。
        for (offset, lanes, view_height, expected) in [
            (560.0, 10, 400.0, 560.0),
            (561.0, 10, 400.0, 560.0),
            (-1.0, 10, 400.0, 0.0),
            (0.0, 10, 400.0, 0.0),
            // (d) 表示の高さ 600 → 上限 360。 (e) 360 のまま。
            (560.0, 10, 600.0, 360.0),
            (360.0, 10, 600.0, 360.0),
            // レーンが表示に収まるなら 0。
            (50.0, 1, 400.0, 0.0),
            (50.0, 0, 400.0, 0.0),
        ] {
            let mut a = expanded(lanes, offset, view_height);
            a.clamp();
            assert_eq!(
                a.vertical_scroll, expected,
                "offset {offset}, lanes {lanes}, view {view_height}"
            );
        }
    }

    #[test]
    fn u11_vertical_scroll_by_notches() {
        for (offset, notches, expected) in [
            (0.0, 4, 160.0),
            (0.0, 14, 560.0),
            (0.0, 30, 560.0),
            (560.0, -30, 0.0),
        ] {
            let mut a = expanded(10, offset, 400.0);
            a.scroll_by_notches(notches);
            assert_eq!(
                a.vertical_scroll, expected,
                "offset {offset}, notches {notches}"
            );
        }
    }
}
