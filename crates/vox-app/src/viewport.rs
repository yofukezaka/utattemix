//! タイムラインの座標変換 (`Viewport`)、スクロールバーの計算、縦スクロールの制限、振幅から y への変換。
//!
//! egui の型を持たない純粋なロジック。 時刻は出力時刻 (秒)、x は表示幅の左端を 0 とする px。
//! 表示開始時刻の制限 (`clamp`) は、表示開始時刻を動かす操作のたびにかける。
//! そのため、動かす操作はプロジェクトの長さ (`project_len_sec`) を受け取る。

use vox_core::Seconds;

/// 拡大率の下限 (1 秒あたりの px)。
pub const MIN_PIXELS_PER_SECOND: f64 = 0.5;
/// 拡大率の上限 (1 秒あたりの px)。
pub const MAX_PIXELS_PER_SECOND: f64 = 65536.0;
/// 拡大率の既定値 (1 秒あたりの px)。
pub const DEFAULT_PIXELS_PER_SECOND: f64 = 100.0;
/// レーン (トラックごとの波形の段) の高さ (px)。
pub const LANE_HEIGHT: f64 = 80.0;
/// 時間ルーラーの高さ (px)。
pub const RULER_HEIGHT: f64 = 24.0;
/// 横スクロールバーの高さ (px)。
pub const SCROLLBAR_HEIGHT: f64 = 16.0;
/// スクロールバーのつまみの最小の長さ (px)。
pub const MIN_THUMB_LENGTH: f64 = 16.0;
/// 縦スクロールの 1 段 (1 ノッチ) の量 (px)。
pub const VERTICAL_SCROLL_STEP_PX: f64 = 40.0;
/// 横スクロール (Shift+ホイール) の 1 段で動かす割合 (表示している時間に対する)。
const HORIZONTAL_SCROLL_STEP_RATIO: f64 = 0.1;
/// 「拡大」「縮小」の倍率。
const ZOOM_FACTOR: f64 = 2.0;

/// 表示開始時刻と拡大率と表示幅。 x = (時刻 − 表示開始時刻) × 拡大率。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// 表示開始時刻 (秒、出力時刻)。
    pub start_sec: Seconds,
    /// 拡大率 (1 秒あたりの px)。
    pub pixels_per_second: f64,
    /// タイムラインの表示幅 (px)。
    pub width_px: f64,
}

impl Viewport {
    /// 表示開始時刻 0、既定の拡大率の `Viewport`。
    pub fn new(width_px: f64) -> Self {
        Self {
            start_sec: Seconds(0.0),
            pixels_per_second: DEFAULT_PIXELS_PER_SECOND,
            width_px,
        }
    }

    /// 時刻から x 座標を求める。
    pub fn time_to_x(&self, time_sec: Seconds) -> f64 {
        (time_sec.0 - self.start_sec.0) * self.pixels_per_second
    }

    /// x 座標から時刻を求める。
    pub fn x_to_time(&self, x: f64) -> Seconds {
        Seconds(self.start_sec.0 + x / self.pixels_per_second)
    }

    /// 表示している時間 (秒) = 表示幅 ÷ 拡大率。
    pub fn view_sec(&self) -> Seconds {
        Seconds(self.width_px / self.pixels_per_second)
    }

    /// 表示幅の中央の x。
    pub fn center_x(&self) -> f64 {
        self.width_px / 2.0
    }

    /// 表示開始時刻の上限 M = `max(0, 長さ − 表示している時間)`。
    fn max_start_sec(&self, project_len_sec: Seconds) -> Seconds {
        Seconds(project_len_sec.0 - self.view_sec().0).max(Seconds(0.0))
    }

    /// 表示開始時刻の不変条件。 0 以上、`max(0, 長さ − 表示幅 ÷ 拡大率)` 以下にする。
    pub fn clamp(&mut self, project_len_sec: Seconds) {
        let upper = self.max_start_sec(project_len_sec);
        self.start_sec = self.start_sec.max(Seconds(0.0)).min(upper);
    }

    /// 拡大率を `factor` 倍 (範囲の端で止める) にし、x の時刻を同じ x に保つ。 その後に制限をかける。
    fn zoom_at(&mut self, x: f64, factor: f64, project_len_sec: Seconds) {
        let new_scale =
            (self.pixels_per_second * factor).clamp(MIN_PIXELS_PER_SECOND, MAX_PIXELS_PER_SECOND);
        if new_scale != self.pixels_per_second {
            let fixed_time = self.x_to_time(x);
            self.pixels_per_second = new_scale;
            self.start_sec = Seconds(fixed_time.0 - x / new_scale);
        }
        self.clamp(project_len_sec);
    }

    /// 拡大 (2 倍)。 x の時刻を同じ x に保つ。 その後に表示開始時刻の制限をかける。
    pub fn zoom_in_at(&mut self, x: f64, project_len_sec: Seconds) {
        self.zoom_at(x, ZOOM_FACTOR, project_len_sec);
    }

    /// 縮小 (1/2 倍)。 x の時刻を同じ x に保つ。 その後に表示開始時刻の制限をかける。
    pub fn zoom_out_at(&mut self, x: f64, project_len_sec: Seconds) {
        self.zoom_at(x, 1.0 / ZOOM_FACTOR, project_len_sec);
    }

    /// 「拡大」ボタン。 表示幅の中央を固定する。
    pub fn zoom_in(&mut self, project_len_sec: Seconds) {
        self.zoom_in_at(self.center_x(), project_len_sec);
    }

    /// 「縮小」ボタン。 表示幅の中央を固定する。
    pub fn zoom_out(&mut self, project_len_sec: Seconds) {
        self.zoom_out_at(self.center_x(), project_len_sec);
    }

    /// Ctrl+ホイール。 `notches` は手前 (下) が正。 負なら拡大、正なら縮小を `|notches|` 回行う。
    /// 1 段ごとに、拡大率を変え、固定点の計算をし、表示開始時刻の制限をかける。
    /// 2 段目以降の固定点の時刻は、1 つ前の段の後の表示で同じ x の時刻になる。
    pub fn zoom_by_notches_at(&mut self, x: f64, notches: i32, project_len_sec: Seconds) {
        for _ in 0..notches.unsigned_abs() {
            if notches < 0 {
                self.zoom_in_at(x, project_len_sec);
            } else {
                self.zoom_out_at(x, project_len_sec);
            }
        }
    }

    /// 「全体を表示」。 長さが 0 以下なら何もしない (拡大率と表示開始時刻を変えない)。
    pub fn fit_all(&mut self, project_len_sec: Seconds) {
        if project_len_sec.0 <= 0.0 {
            return;
        }
        self.start_sec = Seconds(0.0);
        self.pixels_per_second =
            (self.width_px / project_len_sec.0).clamp(MIN_PIXELS_PER_SECOND, MAX_PIXELS_PER_SECOND);
        self.clamp(project_len_sec);
    }

    /// 表示開始時刻を `sec` 秒動かす。 その後に制限をかける。
    pub fn scroll_by(&mut self, sec: Seconds, project_len_sec: Seconds) {
        self.start_sec = Seconds(self.start_sec.0 + sec.0);
        self.clamp(project_len_sec);
    }

    /// Shift+ホイール。 `notches` は手前 (下) が正 (後ろへ動かす)。
    /// 1 段で `表示幅 ÷ 拡大率 × 0.1` 秒動かす。
    pub fn scroll_by_notches(&mut self, notches: i32, project_len_sec: Seconds) {
        let step = self.view_sec().0 * HORIZONTAL_SCROLL_STEP_RATIO;
        self.scroll_by(Seconds(f64::from(notches) * step), project_len_sec);
    }

    /// つまみの長さ T。 `W × V ÷ L` を 16 px 以上 W 以下にする (L が 0 以下なら W)。
    fn thumb_length(&self, project_len_sec: Seconds) -> f64 {
        if project_len_sec.0 <= 0.0 {
            return self.width_px;
        }
        let length = self.width_px * self.view_sec().0 / project_len_sec.0;
        length.max(MIN_THUMB_LENGTH).min(self.width_px)
    }

    /// つまみの `(左端の x, 長さ)`。
    pub fn thumb(&self, project_len_sec: Seconds) -> (f64, f64) {
        let length = self.thumb_length(project_len_sec);
        let max_start = self.max_start_sec(project_len_sec);
        let travel = self.width_px - length;
        let left = if max_start.0 <= 0.0 || travel <= 0.0 {
            0.0
        } else {
            travel * self.start_sec.0 / max_start.0
        };
        (left, length)
    }

    /// つまみのドラッグ。 押した時点の表示開始時刻に、水平方向の移動量の累計 `delta_px` から求めた秒数を足す。
    /// `delta_px × M ÷ (W − T)` を求めるときは、先に `delta_px × M` を計算してから割る。
    /// M が 0 以下、または W − T が 0 以下の場合は動かさない。
    pub fn drag_thumb(&mut self, start_at_press: Seconds, delta_px: f64, project_len_sec: Seconds) {
        let length = self.thumb_length(project_len_sec);
        let max_start = self.max_start_sec(project_len_sec);
        let travel = self.width_px - length;
        if max_start.0 <= 0.0 || travel <= 0.0 {
            return;
        }
        self.start_sec = Seconds(start_at_press.0 + delta_px * max_start.0 / travel);
        self.clamp(project_len_sec);
    }

    /// つまみの外 (溝) のクリック。 表示している時間だけ、クリックした側へ 1 回動かす。
    pub fn click_groove(&mut self, x: f64, project_len_sec: Seconds) {
        let (left, length) = self.thumb(project_len_sec);
        let view_sec = self.view_sec();
        if x < left {
            self.scroll_by(Seconds(-view_sec.0), project_len_sec);
        } else if x > left + length {
            self.scroll_by(view_sec, project_len_sec);
        }
    }
}

/// 縦スクロール量の不変条件。 0 以上、`max(0, レーンの高さの合計 − 表示の高さ)` 以下にする。
pub fn vertical_scroll_clamp(offset: f64, lanes: usize, view_height: f64) -> f64 {
    let upper = (lanes as f64 * LANE_HEIGHT - view_height).max(0.0);
    offset.max(0.0).min(upper)
}

/// 縦スクロール量を `notches` 段 (手前 (下) が正) 動かし、制限をかけた値を返す。
pub fn vertical_scroll_by_notches(
    offset: f64,
    notches: i32,
    lanes: usize,
    view_height: f64,
) -> f64 {
    vertical_scroll_clamp(
        offset + f64::from(notches) * VERTICAL_SCROLL_STEP_PX,
        lanes,
        view_height,
    )
}

/// 振幅からレーン内の y 座標を求める。 +1.0 が `top`、-1.0 が `top + height`。 ±1 を超える振幅は切り詰める。
pub fn amplitude_to_y(amp: f32, top: f32, height: f32) -> f32 {
    let amp = if amp.is_nan() {
        0.0
    } else {
        amp.clamp(-1.0, 1.0)
    };
    top + (1.0 - amp) * 0.5 * height
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport(start_sec: f64, pixels_per_second: f64, width_px: f64) -> Viewport {
        Viewport {
            start_sec: Seconds(start_sec),
            pixels_per_second,
            width_px,
        }
    }

    #[test]
    fn v1_time_and_x_conversion() {
        let vp = viewport(0.0, 100.0, 1000.0);
        assert_eq!(vp.time_to_x(Seconds(2.5)), 250.0);
        assert_eq!(vp.x_to_time(250.0), Seconds(2.5));
    }

    #[test]
    fn v2_time_to_x_at_start_upper_limit() {
        let vp = viewport(10.0, 100.0, 1000.0);
        assert_eq!(vp.time_to_x(Seconds(12.5)), 250.0);
    }

    #[test]
    fn v8_coordinates_are_consistent() {
        let a = viewport(0.0, 100.0, 1000.0);
        assert_eq!(a.time_to_x(Seconds(2.0)), 200.0);
        let b = viewport(1.25, 200.0, 1000.0);
        assert_eq!(b.time_to_x(Seconds(2.0)), 150.0);
    }

    #[test]
    fn v3_zoom_in_keeps_fixed_point() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.zoom_in_at(250.0, Seconds(20.0));
        assert_eq!(vp.pixels_per_second, 200.0);
        assert_eq!(vp.start_sec, Seconds(1.25));
        assert_eq!(vp.time_to_x(Seconds(2.5)), 250.0);
    }

    #[test]
    fn v16_zoom_in_button_keeps_center() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.zoom_in(Seconds(20.0));
        assert_eq!(vp.pixels_per_second, 200.0);
        assert_eq!(vp.start_sec, Seconds(2.5));
    }

    #[test]
    fn v14_zoom_out_clamps_lower_bound() {
        let mut a = viewport(5.0, 100.0, 1000.0);
        a.zoom_out(Seconds(40.0));
        assert_eq!(a.pixels_per_second, 50.0);
        assert_eq!(a.start_sec, Seconds(0.0));
        let mut b = viewport(4.5, 100.0, 1000.0);
        b.zoom_out(Seconds(40.0));
        assert_eq!(b.pixels_per_second, 50.0);
        assert_eq!(b.start_sec, Seconds(0.0));
    }

    #[test]
    fn v15_zoom_out_clamps_upper_bound() {
        let mut a = viewport(25.0, 100.0, 1000.0);
        a.zoom_out(Seconds(40.0));
        assert_eq!(a.pixels_per_second, 50.0);
        assert_eq!(a.start_sec, Seconds(20.0));
        let mut b = viewport(25.5, 100.0, 1000.0);
        b.zoom_out(Seconds(40.0));
        assert_eq!(b.pixels_per_second, 50.0);
        assert_eq!(b.start_sec, Seconds(20.0));
    }

    #[test]
    fn v17_width_change_clamps_start() {
        let mut a = viewport(9.0, 100.0, 1000.0);
        a.width_px = 1100.0;
        a.clamp(Seconds(20.0));
        assert_eq!(a.start_sec, Seconds(9.0));
        let mut b = viewport(9.5, 100.0, 1000.0);
        b.width_px = 1100.0;
        b.clamp(Seconds(20.0));
        assert_eq!(b.start_sec, Seconds(9.0));
    }

    #[test]
    fn v18_scroll_clamps_with_project_length() {
        let mut a = viewport(0.0, 100.0, 1000.0);
        a.scroll_by(Seconds(5.0), Seconds(0.0));
        assert_eq!(a.start_sec, Seconds(0.0));
        let mut b = viewport(0.0, 100.0, 1000.0);
        b.scroll_by(Seconds(5.0), Seconds(20.0));
        assert_eq!(b.start_sec, Seconds(5.0));
    }

    #[test]
    fn v6_scroll_clamps_both_ends() {
        let mut a = viewport(0.0, 100.0, 1000.0);
        a.scroll_by(Seconds(10.5), Seconds(20.0));
        assert_eq!(a.start_sec, Seconds(10.0));
        let mut b = viewport(0.0, 100.0, 1000.0);
        b.scroll_by(Seconds(-0.5), Seconds(20.0));
        assert_eq!(b.start_sec, Seconds(0.0));
        let mut c = viewport(0.0, 100.0, 1000.0);
        c.scroll_by(Seconds(9.5), Seconds(20.0));
        assert_eq!(c.start_sec, Seconds(9.5));
    }

    #[test]
    fn v4_zoom_in_clamps_upper_limit() {
        let mut a = viewport(0.0, 32768.0, 1000.0);
        a.zoom_in(Seconds(20.0));
        assert_eq!(a.pixels_per_second, 65536.0);
        let mut b = viewport(0.0, 65536.0, 1000.0);
        b.zoom_in(Seconds(20.0));
        assert_eq!(b.pixels_per_second, 65536.0);
    }

    #[test]
    fn v5_zoom_out_clamps_lower_limit() {
        let mut a = viewport(0.0, 1.0, 1000.0);
        a.zoom_out(Seconds(20.0));
        assert_eq!(a.pixels_per_second, 0.5);
        let mut b = viewport(0.0, 0.5, 1000.0);
        b.zoom_out(Seconds(20.0));
        assert_eq!(b.pixels_per_second, 0.5);
    }

    #[test]
    fn v7_fit_all_clamps_pixels_per_second() {
        for (len, expected) in [(20.0, 50.0), (2000.0, 0.5), (2500.0, 0.5)] {
            let mut vp = viewport(3.0, 100.0, 1000.0);
            vp.fit_all(Seconds(len));
            assert_eq!(vp.pixels_per_second, expected, "len {len}");
            assert_eq!(vp.start_sec, Seconds(0.0), "len {len}");
        }
    }

    #[test]
    fn v19_fit_all_upper_limit_and_noop() {
        let mut a = viewport(0.0, 100.0, 1000.0);
        a.fit_all(Seconds(441.0 / 44100.0));
        assert_eq!(a.pixels_per_second, 65536.0);
        let mut b = viewport(0.0, 100.0, 1000.0);
        b.fit_all(Seconds(1000.0 / 65536.0));
        assert_eq!(b.pixels_per_second, 65536.0);
        let mut c = viewport(0.0, 100.0, 1000.0);
        c.fit_all(Seconds(0.0));
        assert_eq!(c.pixels_per_second, 100.0);
        assert_eq!(c.start_sec, Seconds(0.0));
    }

    #[test]
    fn v19_fit_all_noop_keeps_start_and_scale() {
        let mut vp = viewport(7.0, 123.0, 1000.0);
        vp.fit_all(Seconds(0.0));
        assert_eq!(vp, viewport(7.0, 123.0, 1000.0));
    }

    #[test]
    fn u20_ctrl_wheel_multiple_notches_chain_fixed_points() {
        // 奥 (上) に 2 段 = notches -2。 1 段目 200・1.25、2 段目 400・1.875。
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.zoom_by_notches_at(250.0, -2, Seconds(20.0));
        assert_eq!(vp.pixels_per_second, 400.0);
        assert_eq!(vp.start_sec, Seconds(1.875));
    }

    #[test]
    fn u20_ctrl_wheel_stays_at_upper_limit() {
        let mut vp = viewport(0.0, 32768.0, 1000.0);
        vp.zoom_by_notches_at(250.0, -2, Seconds(20.0));
        assert_eq!(vp.pixels_per_second, 65536.0);
    }

    #[test]
    fn u9_ctrl_wheel_zoom_out_clamps_start() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.zoom_by_notches_at(250.0, 1, Seconds(20.0));
        assert_eq!(vp.pixels_per_second, 50.0);
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u9_ctrl_wheel_zoom_in_keeps_pointer_time() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.zoom_by_notches_at(250.0, -1, Seconds(20.0));
        assert_eq!(vp.pixels_per_second, 200.0);
        assert_eq!(vp.start_sec, Seconds(1.25));
    }

    #[test]
    fn u12_shift_wheel_scrolls_by_a_tenth_of_view() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.scroll_by_notches(1, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(1.0));
        vp.scroll_by_notches(-2, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
        assert_eq!(vp.pixels_per_second, 100.0);
    }

    #[test]
    fn u17_a_thumb_length() {
        let vp = viewport(0.0, 100.0, 1000.0);
        for (len, expected) in [
            (20.0, 500.0),
            (625.0, 16.0),
            (700.0, 16.0),
            (5.0, 1000.0),
            (0.0, 1000.0),
        ] {
            assert_eq!(vp.thumb(Seconds(len)).1, expected, "len {len}");
        }
    }

    #[test]
    fn u17_b_click_groove_moves_one_view() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.click_groove(800.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(10.0));
        vp.click_groove(100.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_b_click_on_thumb_does_nothing() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.click_groove(499.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
        vp.click_groove(500.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
        vp.start_sec = Seconds(10.0);
        vp.click_groove(500.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(10.0));
        vp.click_groove(1000.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(10.0));
    }

    #[test]
    fn u17_c_wide_thumb_fits_in_scrollbar_and_drag_left() {
        let mut vp = viewport(690.0, 100.0, 1000.0);
        let (left, length) = vp.thumb(Seconds(700.0));
        assert_eq!(left, 984.0);
        assert_eq!(left + length, 1000.0);
        let start_at_press = vp.start_sec;
        vp.drag_thumb(start_at_press, -984.0, Seconds(700.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_d_zero_upper_limit_does_not_divide_by_zero() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        let (left, _) = vp.thumb(Seconds(10.0));
        assert_eq!(left, 0.0);
        vp.drag_thumb(Seconds(0.0), 100.0, Seconds(10.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_d_full_width_thumb_does_not_divide_by_zero() {
        // 長さ 5 秒: つまみが表示幅いっぱい (W − T = 0)。
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.drag_thumb(Seconds(0.0), 100.0, Seconds(5.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_narrow_scrollbar_does_not_divide_by_zero() {
        // 表示幅 10 px では、つまみを 16 px に広げても W に切り詰めるため W − T = 0 (表示開始時刻の上限は 0 より大きい)。
        let mut vp = viewport(5.0, 100.0, 10.0);
        assert_eq!(vp.thumb(Seconds(20.0)), (0.0, 10.0));
        vp.drag_thumb(Seconds(5.0), 100.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(5.0));
    }

    #[test]
    fn u13_thumb_drag_and_clamp() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.drag_thumb(Seconds(0.0), 100.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(2.0));
        let start_at_press = vp.start_sec;
        vp.drag_thumb(start_at_press, 1000.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(10.0));
    }

    #[test]
    fn u17_thumb_left_is_proportional() {
        let vp = viewport(5.0, 100.0, 1000.0);
        // T = 500、M = 10、左端 = 500 × 5 ÷ 10。
        assert_eq!(vp.thumb(Seconds(20.0)), (250.0, 500.0));
    }

    #[test]
    fn u11_vertical_scroll_clamp_bounds() {
        // 10 レーン = 800 px、表示の高さ 400 px → 上限 400。
        assert_eq!(vertical_scroll_clamp(400.0, 10, 400.0), 400.0);
        assert_eq!(vertical_scroll_clamp(401.0, 10, 400.0), 400.0);
        assert_eq!(vertical_scroll_clamp(-1.0, 10, 400.0), 0.0);
        assert_eq!(vertical_scroll_clamp(0.0, 10, 400.0), 0.0);
        // (d) 表示の高さ 600 → 上限 200。 (e) 200 のまま。
        assert_eq!(vertical_scroll_clamp(400.0, 10, 600.0), 200.0);
        assert_eq!(vertical_scroll_clamp(200.0, 10, 600.0), 200.0);
        // レーンが表示に収まるなら 0。
        assert_eq!(vertical_scroll_clamp(50.0, 1, 400.0), 0.0);
        assert_eq!(vertical_scroll_clamp(50.0, 0, 400.0), 0.0);
    }

    #[test]
    fn u11_vertical_scroll_by_notches() {
        assert_eq!(vertical_scroll_by_notches(0.0, 4, 10, 400.0), 160.0);
        assert_eq!(vertical_scroll_by_notches(0.0, 10, 10, 400.0), 400.0);
        assert_eq!(vertical_scroll_by_notches(0.0, 30, 10, 400.0), 400.0);
        assert_eq!(vertical_scroll_by_notches(400.0, -30, 10, 400.0), 0.0);
    }

    #[test]
    fn w9_amplitude_to_y_mono() {
        let ys: Vec<f32> = [1.0, 0.5, 0.0, -1.0, 1.5, -1.5]
            .iter()
            .map(|amp| amplitude_to_y(*amp, 0.0, 80.0))
            .collect();
        assert_eq!(ys, vec![0.0, 20.0, 40.0, 80.0, 0.0, 80.0]);
    }

    #[test]
    fn w9_amplitude_to_y_stereo_left() {
        let ys: Vec<f32> = [1.0, 0.0, -1.0]
            .iter()
            .map(|amp| amplitude_to_y(*amp, 0.0, 40.0))
            .collect();
        assert_eq!(ys, vec![0.0, 20.0, 40.0]);
    }

    #[test]
    fn w9_amplitude_to_y_respects_top() {
        assert_eq!(amplitude_to_y(0.0, 100.0, 80.0), 140.0);
    }
}
