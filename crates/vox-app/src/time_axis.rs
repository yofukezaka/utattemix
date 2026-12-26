//! タイムラインの横軸 (`TimeAxis`。 時刻と x の変換)、スクロールバーの計算、振幅から y への変換。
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
/// 時間ルーラーの高さ (px)。 上の段が時刻の目盛り、下の段が小節番号。
pub const RULER_HEIGHT: f64 = 40.0;
/// 時間ルーラーの上の段 (時刻の目盛り) の高さ (px)。
pub const RULER_TIME_ROW_HEIGHT: f64 = 24.0;
/// 横スクロールバーの高さ (px)。
pub const SCROLLBAR_HEIGHT: f64 = 16.0;
/// スクロールバーのつまみの最小の長さ (px)。
pub const MIN_THUMB_LENGTH: f64 = 16.0;
/// スクロールバーの行の右端に置く、拡大・縮小のボタン 3 つ (24 px ずつ) の領域の幅 (px)。
pub const ZOOM_BUTTONS_WIDTH: f64 = 96.0;
/// 横スクロール (Shift+ホイール) の 1 段で動かす割合 (表示している時間に対する)。
const HORIZONTAL_SCROLL_STEP_RATIO: f64 = 0.1;
/// 「拡大」「縮小」の倍率。
const ZOOM_FACTOR: f64 = 2.0;

/// 表示開始時刻と拡大率と表示幅。 x = (時刻 − 表示開始時刻) × 拡大率。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeAxis {
    /// 表示開始時刻 (秒、出力時刻)。
    pub start_sec: Seconds,
    /// 拡大率 (1 秒あたりの px)。
    pub pixels_per_second: f64,
    /// タイムラインの表示幅 (px)。
    pub width_px: f64,
}

impl TimeAxis {
    /// 表示開始時刻 0、既定の拡大率の `TimeAxis`。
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

    /// スクロールバー (つまみと溝) の全長 S (px)。 表示幅から拡大・縮小のボタンの領域の幅を除いた長さ (0 以上)。
    pub fn scrollbar_px(&self) -> f64 {
        (self.width_px - ZOOM_BUTTONS_WIDTH).max(0.0)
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

    /// Ctrl+ホイール。 `steps` は手前 (下) が正の実数の段数。 倍率は `2^(−steps/4)` (負なら拡大、正なら縮小)。
    /// 拡大率を範囲の端で止め、x の時刻を同じ x に保ち、表示開始時刻の制限をかける。 `steps` が 0 なら何もしない。
    pub fn zoom_by_steps_at(&mut self, x: f64, steps: f64, project_len_sec: Seconds) {
        if steps == 0.0 {
            return;
        }
        self.zoom_at(x, 2f64.powf(-steps / 4.0), project_len_sec);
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

    /// つまみの長さ T。 `S × V ÷ L` を 16 px 以上 S 以下にする (L が 0 以下なら S)。 S はスクロールバーの全長
    /// (`scrollbar_px`)、V は表示している時間、L はプロジェクトの長さ。
    fn thumb_length(&self, project_len_sec: Seconds) -> f64 {
        let scrollbar = self.scrollbar_px();
        if project_len_sec.0 <= 0.0 {
            return scrollbar;
        }
        let length = scrollbar * self.view_sec().0 / project_len_sec.0;
        length.max(MIN_THUMB_LENGTH).min(scrollbar)
    }

    /// つまみの `(左端の x, 長さ)`。
    pub fn thumb(&self, project_len_sec: Seconds) -> (f64, f64) {
        let length = self.thumb_length(project_len_sec);
        let max_start = self.max_start_sec(project_len_sec);
        let travel = self.scrollbar_px() - length;
        let left = if max_start.0 <= 0.0 || travel <= 0.0 {
            0.0
        } else {
            travel * self.start_sec.0 / max_start.0
        };
        (left, length)
    }

    /// つまみのドラッグ。 押した時点の表示開始時刻に、水平方向の移動量の累計 `delta_px` から求めた秒数を足す。
    /// `delta_px × M ÷ (S − T)` を求めるときは、先に `delta_px × M` を計算してから割る。
    /// M が 0 以下、または S − T が 0 以下の場合は動かさない。
    pub fn drag_thumb(&mut self, start_at_press: Seconds, delta_px: f64, project_len_sec: Seconds) {
        let length = self.thumb_length(project_len_sec);
        let max_start = self.max_start_sec(project_len_sec);
        let travel = self.scrollbar_px() - length;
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

    fn viewport(start_sec: f64, pixels_per_second: f64, width_px: f64) -> TimeAxis {
        TimeAxis {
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

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "actual {actual}, expected {expected}"
        );
    }

    #[test]
    fn z1_steps_zoom_by_a_quarter_octave_per_step_and_keep_the_fixed_point() {
        let mut vp = viewport(0.0, 100.0, 1000.0);
        vp.zoom_by_steps_at(500.0, -1.0, Seconds(100.0));
        assert_close(vp.pixels_per_second, 118.9207115002721);
        assert_close(vp.x_to_time(500.0).0, 5.0);
        assert_close(vp.time_to_x(Seconds(5.0)), 500.0);
    }

    #[test]
    fn z1_steps_literal_scales() {
        for (steps, expected) in [
            (-4.0, 200.0),
            (1.0, 84.08964152537145),
            (-0.5, 109.05077326652577),
            (0.5, 91.70040432046711),
            (4.0, 50.0),
        ] {
            let mut vp = viewport(0.0, 100.0, 1000.0);
            vp.zoom_by_steps_at(500.0, steps, Seconds(100.0));
            assert_close(vp.pixels_per_second, expected);
        }
    }

    #[test]
    fn z1_zero_steps_change_nothing() {
        let mut vp = viewport(3.0, 123.0, 1000.0);
        vp.zoom_by_steps_at(250.0, 0.0, Seconds(100.0));
        assert_eq!(vp, viewport(3.0, 123.0, 1000.0));
    }

    #[test]
    fn z2_steps_stop_at_the_limits_without_moving_the_start() {
        let mut upper = viewport(0.0, 65536.0, 1000.0);
        upper.zoom_by_steps_at(250.0, -1.0, Seconds(100.0));
        assert_eq!(upper.pixels_per_second, 65536.0);
        assert_eq!(upper.start_sec, Seconds(0.0));
        let mut lower = viewport(0.0, 0.5, 1000.0);
        lower.zoom_by_steps_at(250.0, 1.0, Seconds(100.0));
        assert_eq!(lower.pixels_per_second, 0.5);
        assert_eq!(lower.start_sec, Seconds(0.0));
        // 上限のすぐ手前から 1 段で上限に止まり、固定点の計算は止めた拡大率で行う
        let mut near = viewport(0.0, 60000.0, 1000.0);
        near.zoom_by_steps_at(0.0, -1.0, Seconds(100.0));
        assert_eq!(near.pixels_per_second, 65536.0);
        // 反対側は止まらずに 1 段進む
        let mut away = viewport(0.0, 65536.0, 1000.0);
        away.zoom_by_steps_at(0.0, 1.0, Seconds(100.0));
        assert_close(away.pixels_per_second, 65536.0 * 2f64.powf(-0.25));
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

    // ---- スクロールバー (B7・B8)。 f003 の U13・U17 を S で計算し直した値 ----
    //
    // 以下は表示幅 W = 1100 px、拡大率 100 (V = 11 秒)、S = 1100 − 96 = 1004 px の場合の手計算。
    //   プロジェクトの長さ L = 22 秒: M = 22 − 11 = 11、T = 1004 × 11 ÷ 22 = 502、S − T = 502
    //   プロジェクトの長さ L = 44 秒: M = 33、T = 1004 × 11 ÷ 44 = 251、S − T = 753

    #[test]
    fn b8_scrollbar_px_is_width_minus_96_and_never_negative() {
        for (width, expected) in [
            (1100.0, 1004.0),
            (1000.0, 904.0),
            (97.0, 1.0),
            (96.0, 0.0),
            (50.0, 0.0),
            (0.0, 0.0),
        ] {
            assert_eq!(
                viewport(0.0, 100.0, width).scrollbar_px(),
                expected,
                "width {width}"
            );
        }
    }

    #[test]
    fn u17_a_thumb_length() {
        let vp = viewport(0.0, 100.0, 1100.0);
        // L = 22: 1004 × 11 ÷ 22 = 502。 L = 44: 1004 × 11 ÷ 44 = 251
        for (len, expected) in [(22.0, 502.0), (44.0, 251.0)] {
            assert_eq!(vp.thumb(Seconds(len)).1, expected, "len {len}");
        }
    }

    #[test]
    fn b8_thumb_length_is_clamped_between_16_and_s() {
        let vp = viewport(0.0, 100.0, 1100.0);
        // 下限 16: 1004 × 11 ÷ L = 16 となる L は 690.25。
        //   L = 688 は 11044 ÷ 688 = 16.05... (下限の内側)、L = 690.25 はちょうど 16、
        //   L = 691 は 15.98... (16 に切り上げ)、L = 2000 は 5.522 (16 に切り上げ)
        for (len, expected) in [
            (688.0, 11044.0 / 688.0),
            (690.25, 16.0),
            (691.0, 16.0),
            (2000.0, 16.0),
        ] {
            assert_eq!(vp.thumb(Seconds(len)).1, expected, "len {len}");
        }
        // 上限 S = 1004: L = 11 (V と同じ) は 1004 × 11 ÷ 11 = 1004 でちょうど S。
        //   L = 5 は 2208.8 (S に切り詰め)、L = 10.9 は 1013.2... (S に切り詰め)。 L = 0 以下は S
        for (len, expected) in [
            (11.0, 1004.0),
            (5.0, 1004.0),
            (10.9, 1004.0),
            (0.0, 1004.0),
            (-1.0, 1004.0),
        ] {
            assert_eq!(vp.thumb(Seconds(len)).1, expected, "len {len}");
        }
    }

    #[test]
    fn b7_zero_length_project_thumb_is_s() {
        assert_eq!(
            viewport(0.0, 100.0, 1100.0).thumb(Seconds(0.0)),
            (0.0, 1004.0)
        );
        // 表示幅が 96 px 以下なら S = 0 で、つまみの長さも 0
        assert_eq!(viewport(0.0, 100.0, 96.0).thumb(Seconds(0.0)), (0.0, 0.0));
    }

    #[test]
    fn b8_thumb_right_edge_reaches_s_at_the_upper_limit() {
        // 表示開始時刻が上限 M のとき、つまみの左端 + 長さ = S = 1004
        //   L = 22 (M = 11): T = 502、左端 = (1004 − 502) × 11 ÷ 11 = 502
        //   L = 44 (M = 33): T = 251、左端 = (1004 − 251) × 33 ÷ 33 = 753
        //   L = 800 (M = 789): T = 16 (下限)、左端 = (1004 − 16) × 789 ÷ 789 = 988
        for (len, upper, left, length) in [
            (22.0, 11.0, 502.0, 502.0),
            (44.0, 33.0, 753.0, 251.0),
            (800.0, 789.0, 988.0, 16.0),
        ] {
            let vp = viewport(upper, 100.0, 1100.0);
            let (thumb_left, thumb_length) = vp.thumb(Seconds(len));
            assert_eq!((thumb_left, thumb_length), (left, length), "len {len}");
            assert_eq!(thumb_left + thumb_length, 1004.0, "len {len}");
        }
    }

    #[test]
    fn u17_b_click_groove_moves_one_view() {
        // L = 22: つまみは 0..502、1 画面 = 11 秒
        let mut vp = viewport(0.0, 100.0, 1100.0);
        vp.click_groove(800.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(11.0));
        // start = 11 (M) ではつまみは 502..1004。 その左の 100 は溝
        vp.click_groove(100.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_b_click_on_thumb_does_nothing() {
        // L = 22: start = 0 でつまみは 0..502。 両端 (502 を含む) は何もしない。 503 は溝で 1 画面ぶん動く
        let mut vp = viewport(0.0, 100.0, 1100.0);
        vp.click_groove(501.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
        vp.click_groove(502.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
        vp.click_groove(503.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(11.0));
        // start = 11 (M) でつまみは 502..1004。 両端 (502 を含む、1004 を含む) は何もしない。 501 は溝
        vp.click_groove(502.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(11.0));
        vp.click_groove(1004.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(11.0));
        vp.click_groove(501.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_c_wide_thumb_fits_in_scrollbar_and_drag_left() {
        // L = 800: M = 789、T = 16 (下限)。 上限ではつまみは 988..1004
        let mut vp = viewport(789.0, 100.0, 1100.0);
        let (left, length) = vp.thumb(Seconds(800.0));
        assert_eq!(left, 988.0);
        assert_eq!(left + length, 1004.0);
        // 988 px 左へ: 789 − 988 × 789 ÷ 988 = 0
        let start_at_press = vp.start_sec;
        vp.drag_thumb(start_at_press, -988.0, Seconds(800.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_d_zero_upper_limit_does_not_divide_by_zero() {
        // L = 11 = V: M = 0
        let mut vp = viewport(0.0, 100.0, 1100.0);
        let (left, _) = vp.thumb(Seconds(11.0));
        assert_eq!(left, 0.0);
        vp.drag_thumb(Seconds(0.0), 100.0, Seconds(11.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_d_full_width_thumb_does_not_divide_by_zero() {
        // 長さ 5 秒: つまみが S いっぱい (S − T = 0)。
        let mut vp = viewport(0.0, 100.0, 1100.0);
        vp.drag_thumb(Seconds(0.0), 100.0, Seconds(5.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_narrow_scrollbar_does_not_divide_by_zero() {
        // 表示幅 104 px では S = 8。 つまみを 16 px に広げても S に切り詰めるため S − T = 0
        // (V = 1.04、L = 20 で M = 18.96 > 0)
        let mut vp = viewport(5.0, 100.0, 104.0);
        assert_eq!(vp.thumb(Seconds(20.0)), (0.0, 8.0));
        vp.drag_thumb(Seconds(5.0), 100.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(5.0));
        // 表示幅 96 px 以下では S = 0 で、つまみの長さも 0
        let mut vp = viewport(5.0, 100.0, 96.0);
        assert_eq!(vp.thumb(Seconds(20.0)), (0.0, 0.0));
        vp.drag_thumb(Seconds(5.0), 100.0, Seconds(20.0));
        assert_eq!(vp.start_sec, Seconds(5.0));
    }

    #[test]
    fn u13_thumb_drag_and_clamp() {
        // L = 22: S − T = 502、M = 11。 251 px 動かすと 251 × 11 ÷ 502 = 5.5 秒
        let mut vp = viewport(0.0, 100.0, 1100.0);
        vp.drag_thumb(Seconds(0.0), 251.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(5.5));
        // 押した時点の 5.5 から 1000 px 右へは 5.5 + 21.4... = 26.9... で、上限 11 に切り詰める
        let start_at_press = vp.start_sec;
        vp.drag_thumb(start_at_press, 1000.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(11.0));
        // 左へは 5.5 − 21.4... で、下限 0 に切り詰める
        vp.drag_thumb(start_at_press, -1000.0, Seconds(22.0));
        assert_eq!(vp.start_sec, Seconds(0.0));
    }

    #[test]
    fn u17_thumb_left_is_proportional() {
        let vp = viewport(5.5, 100.0, 1100.0);
        // T = 502、M = 11、左端 = (1004 − 502) × 5.5 ÷ 11 = 251。
        assert_eq!(vp.thumb(Seconds(22.0)), (251.0, 502.0));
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
