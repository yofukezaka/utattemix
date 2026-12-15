//! マウスホイールの段 (ノッチ) の数え方。
//!
//! 修飾キーの状態 (なし、Shift、Ctrl (Ctrl と Shift・Alt の同時押しを含む)、Alt (Shift の同時押しを含む)) ごとに、
//! 符号付きの段数の端数を別々に持つ。 Alt は、ボーカル編集の中身の領域の上でだけ別の状態にする (呼び出す側が決める)。
//! 変化量は手前 (下) を正とする。 egui のホイールのイベントの向きとは符号が逆になる場合があるため、
//! 呼び出す側が手前を正にそろえて渡す。 垂直成分は `feed` (Ctrl の拡大・縮小は端数を持たず、`WheelDelta::notches` の
//! 実数の段数をそのまま使う)、水平成分は修飾キーに依らない別の端数 `feed_horizontal` で数える
//! (後ろの時刻へ動かす向きを正にそろえて渡す)。

/// ピクセル単位で報告されるイベントを 1 段に換算する px 数。
pub const PIXELS_PER_NOTCH: f64 = 40.0;

/// ホイールのイベントの修飾キーの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelModifiers {
    None,
    Shift,
    Ctrl,
    Alt,
}

impl WheelModifiers {
    /// Ctrl が押されていれば `Ctrl` (Shift・Alt の同時押しを含む)、Ctrl を押さずに Alt が押されていれば `Alt`
    /// (Shift の同時押しを含む)、Shift だけなら `Shift`、どれもなければ `None`。
    pub fn from_flags(ctrl: bool, shift: bool, alt: bool) -> Self {
        if ctrl {
            Self::Ctrl
        } else if alt {
            Self::Alt
        } else if shift {
            Self::Shift
        } else {
            Self::None
        }
    }
}

/// ホイールのイベントの垂直成分の変化量 (手前 (下) が正)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelDelta {
    /// 行単位。 1.0 が 1 段。
    Lines(f64),
    /// ピクセル単位。 `PIXELS_PER_NOTCH` が 1 段。
    Pixels(f64),
}

impl WheelDelta {
    /// 段数 (実数)。 行単位は 1.0 が 1 段、ピクセル単位は `PIXELS_PER_NOTCH` が 1 段。
    pub fn notches(self) -> f64 {
        match self {
            Self::Lines(lines) => lines,
            Self::Pixels(pixels) => pixels / PIXELS_PER_NOTCH,
        }
    }
}

/// 修飾キーの状態ごとの、段数の端数。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WheelAccumulator {
    none: f64,
    shift: f64,
    ctrl: f64,
    alt: f64,
    /// 横ホイールの端数 (修飾キーに依らず 1 つ)。 後ろの時刻へ動かす向きが正。
    horizontal: f64,
}

impl WheelAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// イベントを足し、操作を行う段数 (手前 (下) が正、奥 (上) が負) を返す。
    /// 整数部 (0 の方向へ切り捨て) を返し、残りをその修飾キーの状態の端数として持ち越す。
    pub fn feed(&mut self, modifiers: WheelModifiers, delta: WheelDelta) -> i32 {
        let fraction = match modifiers {
            WheelModifiers::None => &mut self.none,
            WheelModifiers::Shift => &mut self.shift,
            WheelModifiers::Ctrl => &mut self.ctrl,
            WheelModifiers::Alt => &mut self.alt,
        };
        take_whole_notches(fraction, delta.notches())
    }

    /// 横ホイールのイベントを足し、横のスクロールの段数 (後ろの時刻へ動かす向きが正) を返す。
    /// 整数部 (0 の方向へ切り捨て) を返し、残りを横の端数として持ち越す。 縦の端数 (`feed`) とは独立。
    pub fn feed_horizontal(&mut self, delta: WheelDelta) -> i32 {
        take_whole_notches(&mut self.horizontal, delta.notches())
    }
}

/// 端数 `fraction` に `notches` を足し、整数部 (0 の方向へ切り捨て) を返して、残りを `fraction` に戻す。
fn take_whole_notches(fraction: &mut f64, notches: f64) -> i32 {
    let total = *fraction + notches;
    let whole = total.trunc();
    *fraction = total - whole;
    whole as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u18_a_one_line_is_one_notch() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Lines(1.0)), 1);
    }

    #[test]
    fn u18_b_c_pixels_carry_over() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(20.0)), 0);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(20.0)), 1);
    }

    #[test]
    fn u18_d_fractional_lines_carry_over() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Lines(0.5)), 0);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Lines(0.5)), 1);
    }

    #[test]
    fn u18_e_fractions_are_separate_per_modifier() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::Shift, WheelDelta::Pixels(20.0)), 0);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(20.0)), 0);
        assert_eq!(acc.feed(WheelModifiers::Ctrl, WheelDelta::Pixels(20.0)), 0);
        // 各状態の端数は 0.5 のまま。 同じ状態でもう 1 回足すと 1 段になる。
        assert_eq!(acc.feed(WheelModifiers::Shift, WheelDelta::Pixels(20.0)), 1);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(20.0)), 1);
        assert_eq!(acc.feed(WheelModifiers::Ctrl, WheelDelta::Pixels(20.0)), 1);
    }

    #[test]
    fn u18_f_signed_accumulation() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(20.0)), 0);
        assert_eq!(acc.none, 0.5);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(-20.0)), 0);
        assert_eq!(acc.none, 0.0);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(20.0)), 0);
        assert_eq!(acc.none, 0.5);
    }

    #[test]
    fn u18_g_zero_vertical_component_gives_no_notch() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(0.0)), 0);
        assert_eq!(acc.feed(WheelModifiers::Shift, WheelDelta::Lines(0.0)), 0);
        assert_eq!(acc, WheelAccumulator::new());
    }

    #[test]
    fn negative_fraction_truncates_toward_zero() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Lines(-1.5)), -1);
        assert_eq!(acc.none, -0.5);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Lines(-0.5)), -1);
        assert_eq!(acc.none, 0.0);
    }

    #[test]
    fn u20_e_two_lines_in_one_event_is_two_notches() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::Ctrl, WheelDelta::Lines(-2.0)), -2);
    }

    #[test]
    fn pixels_below_one_notch_boundary() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(39.0)), 0);
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(1.0)), 1);
        assert_eq!(acc.none, 0.0);
    }

    #[test]
    fn w1_horizontal_pixels_below_one_notch_boundary() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed_horizontal(WheelDelta::Pixels(39.0)), 0);
        assert_eq!(acc.feed_horizontal(WheelDelta::Pixels(1.0)), 1);
        assert_eq!(acc.horizontal, 0.0);
    }

    #[test]
    fn w1_horizontal_lines_and_signed_fraction() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed_horizontal(WheelDelta::Lines(1.0)), 1);
        assert_eq!(acc.feed_horizontal(WheelDelta::Lines(-2.5)), -2);
        assert_eq!(acc.horizontal, -0.5);
        assert_eq!(acc.feed_horizontal(WheelDelta::Lines(-0.5)), -1);
        assert_eq!(acc.horizontal, 0.0);
    }

    #[test]
    fn w1_horizontal_fraction_is_independent_of_the_vertical_ones() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(39.0)), 0);
        assert_eq!(acc.feed_horizontal(WheelDelta::Pixels(1.0)), 0);
        assert_eq!(acc.horizontal, 0.025);
        assert_eq!(acc.none, 0.975);
        // 縦の端数も横に巻き込まれない
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(1.0)), 1);
    }

    #[test]
    fn modifiers_from_flags() {
        // 第 3 引数 (Alt) を足した。 Alt を押さない組み合わせの期待値は変えない
        assert_eq!(
            WheelModifiers::from_flags(false, false, false),
            WheelModifiers::None
        );
        assert_eq!(
            WheelModifiers::from_flags(false, true, false),
            WheelModifiers::Shift
        );
        assert_eq!(
            WheelModifiers::from_flags(true, false, false),
            WheelModifiers::Ctrl
        );
        assert_eq!(
            WheelModifiers::from_flags(true, true, false),
            WheelModifiers::Ctrl
        );
    }

    #[test]
    fn modifiers_from_flags_with_alt_prefers_ctrl_then_alt_then_shift() {
        assert_eq!(
            WheelModifiers::from_flags(false, false, true),
            WheelModifiers::Alt
        );
        // Alt と Shift の同時押しは Alt
        assert_eq!(
            WheelModifiers::from_flags(false, true, true),
            WheelModifiers::Alt
        );
        // Ctrl があれば、Alt・Shift の同時押しを含めて Ctrl
        assert_eq!(
            WheelModifiers::from_flags(true, false, true),
            WheelModifiers::Ctrl
        );
        assert_eq!(
            WheelModifiers::from_flags(true, true, true),
            WheelModifiers::Ctrl
        );
    }

    #[test]
    fn alt_has_its_own_fraction() {
        let mut acc = WheelAccumulator::new();
        assert_eq!(acc.feed(WheelModifiers::Alt, WheelDelta::Pixels(20.0)), 0);
        // 修飾キーなしの端数は 0 のまま。 20 px を足しても 1 段にならない
        assert_eq!(acc.feed(WheelModifiers::None, WheelDelta::Pixels(20.0)), 0);
        assert_eq!(acc.none, 0.5);
        assert_eq!(acc.alt, 0.5);
        // Alt の端数は 0.5 のまま。 もう 1 回足すと 1 段になる
        assert_eq!(acc.feed(WheelModifiers::Alt, WheelDelta::Pixels(20.0)), 1);
        assert_eq!(acc.alt, 0.0);
        assert_eq!(acc.none, 0.5);
    }
}
