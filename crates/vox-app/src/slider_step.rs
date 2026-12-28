//! スライダーの ← / → の 1 回で動かす先の値 (feature doc f212 の `### スライダーのフォーカスとキー`)。
//!
//! 音量は 0.5 dB の倍数、パンは 0.05 の倍数、揺れ・ふらつき・補正率・タイミングの強さは 1% で、範囲の端で止める。
//! 刻みの間の値は、押した向きの次の刻みへ動かす。 矢印キーは吸い付かない。

use vox_core::{PAN_MAX, PAN_MIN, VOLUME_DB_MAX, VOLUME_DB_MIN};

/// 音量の刻みの、1 dB あたりの数 (0.5 dB ごと)。
const VOLUME_STEPS_PER_DB: f64 = 2.0;
/// パンの刻みの、1.0 あたりの数 (0.05 ごと)。
const PAN_STEPS_PER_UNIT: f64 = 20.0;
/// 刻みの位置 (値 × 1 あたりの刻みの数) が整数とみなせる、計算の誤差の幅。
const ON_STEP_TOLERANCE: f64 = 1e-9;

/// 音量を 1 回動かした値 (dB)。
pub(crate) fn step_volume(db: f64, increase: bool) -> f64 {
    step_on_grid(db, increase, VOLUME_STEPS_PER_DB).clamp(VOLUME_DB_MIN, VOLUME_DB_MAX)
}

/// パンを 1 回動かした値。
pub(crate) fn step_pan(pan: f64, increase: bool) -> f64 {
    step_on_grid(pan, increase, PAN_STEPS_PER_UNIT).clamp(PAN_MIN, PAN_MAX)
}

/// 整数の % の値を 1 回動かした値。 0〜`max` に収める。
pub(crate) fn step_percent(percent: u32, increase: bool, max: u32) -> u32 {
    let next = if increase {
        percent.saturating_add(1)
    } else {
        percent.saturating_sub(1)
    };
    next.min(max)
}

/// `value` を、1.0 を `steps_per_unit` 等分した刻みの、押した向きの次の値にする。 刻みの上 (計算の誤差の幅を含む) なら
/// 1 つ隣へ、間なら押した向きの刻みへ動かす。
///
/// 刻みの番号 (整数) を割って値を作るので、何度動かしても誤差がたまらず、0 はちょうど `0.0` (`-0.0` でもない) になる。
fn step_on_grid(value: f64, increase: bool, steps_per_unit: f64) -> f64 {
    let position = value * steps_per_unit;
    let nearest = position.round();
    // 値は範囲の中なので、整数にしても収まる
    let index = if (position - nearest).abs() <= ON_STEP_TOLERANCE {
        nearest as i64 + if increase { 1 } else { -1 }
    } else if increase {
        position.ceil() as i64
    } else {
        position.floor() as i64
    };
    index as f64 / steps_per_unit
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.0 とはビットまで同じ (`-0.0` でもない)。
    #[track_caller]
    fn assert_positive_zero(value: f64) {
        assert_eq!(value.to_bits(), 0.0f64.to_bits(), "{value}");
    }

    #[test]
    fn k8_volume_moves_to_the_next_multiple_of_half_a_db() {
        for (from, increase, expected) in [
            (-3.2, true, -3.0),
            (-3.2, false, -3.5),
            (-3.0, true, -2.5),
            (-3.0, false, -3.5),
            (5.8, true, 6.0),
            // 刻みとの差が計算の誤差だけなら、刻みの上
            (-3.0 + 1e-13, true, -2.5),
            (-3.0 + 1e-13, false, -3.5),
            (-3.001, true, -3.0),
            (-2.999, false, -3.0),
        ] {
            assert_eq!(step_volume(from, increase), expected, "{from} {increase}");
        }
    }

    #[test]
    fn k8_volume_returns_to_exactly_positive_zero() {
        assert_positive_zero(step_volume(-0.5, true));
        assert_positive_zero(step_volume(0.5, false));
        assert_positive_zero(step_volume(-0.2, true));
    }

    #[test]
    fn k10_volume_stops_at_the_ends_and_moves_back() {
        assert_eq!(step_volume(6.0, true), 6.0);
        assert_eq!(step_volume(6.0, false), 5.5);
        assert_eq!(step_volume(-60.0, false), -60.0);
        assert_eq!(step_volume(-60.0, true), -59.5);
    }

    #[test]
    fn k8_pan_moves_to_the_next_multiple_of_005() {
        for (from, increase, expected) in [
            (0.0, true, 0.05),
            (0.0, false, -0.05),
            (0.07, true, 0.1),
            (0.07, false, 0.05),
        ] {
            assert_eq!(step_pan(from, increase), expected, "{from} {increase}");
        }
    }

    #[test]
    fn k8_pan_returns_to_exactly_zero_after_round_trips() {
        let mut pan = 0.3;
        for _ in 0..6 {
            pan = step_pan(pan, false);
        }
        assert_positive_zero(pan);
        for _ in 0..20 {
            pan = step_pan(pan, true);
        }
        assert_eq!(pan, 1.0);
        for _ in 0..20 {
            pan = step_pan(pan, false);
        }
        assert_positive_zero(pan);
    }

    #[test]
    fn k10_pan_stops_at_the_ends_and_moves_back() {
        assert_eq!(step_pan(1.0, true), 1.0);
        assert_eq!(step_pan(1.0, false), 0.95);
        assert_eq!(step_pan(-1.0, false), -1.0);
        assert_eq!(step_pan(-1.0, true), -0.95);
    }

    #[test]
    fn k9_percent_moves_by_one_and_stops_at_the_ends() {
        for (from, increase, max, expected) in [
            (49, true, 100, 50),
            (50, true, 100, 51),
            (99, true, 100, 100),
            (100, true, 100, 100),
            (1, false, 100, 0),
            (0, false, 100, 0),
            (199, true, 200, 200),
            (200, true, 200, 200),
            (100, false, 200, 99),
        ] {
            assert_eq!(
                step_percent(from, increase, max),
                expected,
                "{from} {increase} {max}"
            );
        }
    }
}
