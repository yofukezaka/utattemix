//! レーンの縦の位置の計算 (`LaneAxis`)。
//!
//! 縦スクロール量の制限とホイールの 1 段、押した y のレーンの番号、レーンの上端の y を 1 か所に集める。
//! 波形のレーンとトラック一覧の行は同じ y に並ぶので、どちらもここで位置を求める。
//! egui の型を持たない純粋なロジック。

/// レーン (トラックごとの波形の段) の高さ (px)。
pub const LANE_HEIGHT: f64 = 80.0;
/// 縦スクロールの 1 段 (1 ノッチ) の量 (px)。
pub const VERTICAL_SCROLL_STEP_PX: f64 = 40.0;

/// 縦スクロール量と表示の高さ。 レーンの y = 領域の上端 − 縦スクロール量 + 番号 × `LANE_HEIGHT`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaneAxis {
    /// 縦スクロール量 (px)。 0 以上。
    pub vertical_scroll: f64,
    /// レーンの表示領域の高さ (px)。
    pub view_height: f64,
}

impl LaneAxis {
    /// 縦スクロール量 0、表示の高さ 0 の `LaneAxis`。
    pub fn new() -> Self {
        Self {
            vertical_scroll: 0.0,
            view_height: 0.0,
        }
    }

    /// 縦スクロール量の不変条件。 0 以上、`max(0, レーンの高さの合計 − 表示の高さ)` 以下にする。
    pub fn clamp(&mut self, lanes: usize) {
        let upper = (lanes as f64 * LANE_HEIGHT - self.view_height).max(0.0);
        self.vertical_scroll = self.vertical_scroll.max(0.0).min(upper);
    }

    /// 縦スクロール量を `notches` 段 (手前 (下) が正) 動かし、制限をかける。
    pub fn scroll_by_notches(&mut self, notches: i32, lanes: usize) {
        self.vertical_scroll += f64::from(notches) * VERTICAL_SCROLL_STEP_PX;
        self.clamp(lanes);
    }

    /// レーンの領域の上端からの距離 `y_from_top` (縦スクロールの前) にあるレーンの番号。
    /// 先頭のレーンの上端 (縦スクロールを足した後の位置が負) より上は `None`。
    /// 最後のレーンより下の番号も返す (呼ぶ側が `track_ids.get` で確かめる)。
    pub fn lane_index_at(&self, y_from_top: f64) -> Option<usize> {
        let from_top = y_from_top + self.vertical_scroll;
        let index = (from_top / LANE_HEIGHT).floor();
        if index >= 0.0 {
            Some(index as usize)
        } else {
            None
        }
    }

    /// `index` 番目のレーンの上端の y。 `area_top` はレーンの領域の上端。
    pub fn lane_top(&self, index: usize, area_top: f32) -> f32 {
        area_top - self.vertical_scroll as f32 + index as f32 * LANE_HEIGHT as f32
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

    fn axis(vertical_scroll: f64, view_height: f64) -> LaneAxis {
        LaneAxis {
            vertical_scroll,
            view_height,
        }
    }

    #[test]
    fn lane_index_at_splits_at_the_lane_height() {
        let a = axis(0.0, 400.0);
        assert_eq!(a.lane_index_at(-0.5), None);
        assert_eq!(a.lane_index_at(0.0), Some(0));
        assert_eq!(a.lane_index_at(79.5), Some(0));
        assert_eq!(a.lane_index_at(80.0), Some(1));
    }

    #[test]
    fn lane_index_at_adds_the_vertical_scroll() {
        let a = axis(40.0, 400.0);
        assert_eq!(a.lane_index_at(39.5), Some(0));
        assert_eq!(a.lane_index_at(40.0), Some(1));
    }

    #[test]
    fn lane_index_at_is_none_for_nan() {
        assert_eq!(axis(0.0, 400.0).lane_index_at(f64::NAN), None);
    }

    #[test]
    fn lane_top_is_area_top_minus_scroll_plus_index_times_height() {
        let a = axis(0.0, 400.0);
        assert_eq!(a.lane_top(0, 24.0), 24.0);
        assert_eq!(a.lane_top(2, 24.0), 184.0);
        let scrolled = axis(40.0, 400.0);
        assert_eq!(scrolled.lane_top(0, 24.0), -16.0);
    }

    #[test]
    fn clamp_keeps_the_scroll_between_zero_and_the_overflow() {
        // 10 レーン = 800 px、表示の高さ 400 px → 上限 400。
        let mut a = axis(500.0, 400.0);
        a.clamp(10);
        assert_eq!(a.vertical_scroll, 400.0);
        let mut b = axis(-1.0, 400.0);
        b.clamp(10);
        assert_eq!(b.vertical_scroll, 0.0);
        // レーンが表示に収まる (3 レーン = 240 px) なら 0。
        let mut c = axis(50.0, 400.0);
        c.clamp(3);
        assert_eq!(c.vertical_scroll, 0.0);
    }

    #[test]
    fn u11_vertical_scroll_clamp_bounds() {
        // 10 レーン = 800 px、表示の高さ 400 px → 上限 400。
        for (offset, lanes, view_height, expected) in [
            (400.0, 10, 400.0, 400.0),
            (401.0, 10, 400.0, 400.0),
            (-1.0, 10, 400.0, 0.0),
            (0.0, 10, 400.0, 0.0),
            // (d) 表示の高さ 600 → 上限 200。 (e) 200 のまま。
            (400.0, 10, 600.0, 200.0),
            (200.0, 10, 600.0, 200.0),
            // レーンが表示に収まるなら 0。
            (50.0, 1, 400.0, 0.0),
            (50.0, 0, 400.0, 0.0),
        ] {
            let mut a = axis(offset, view_height);
            a.clamp(lanes);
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
            (0.0, 10, 400.0),
            (0.0, 30, 400.0),
            (400.0, -30, 0.0),
        ] {
            let mut a = axis(offset, 400.0);
            a.scroll_by_notches(notches, 10);
            assert_eq!(
                a.vertical_scroll, expected,
                "offset {offset}, notches {notches}"
            );
        }
    }
}
