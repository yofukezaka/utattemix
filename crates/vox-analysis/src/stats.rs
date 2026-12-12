//! 逐次の統計 (スレッドの数で結果が変わらないように、並列の和は使わない)。

/// 値の中央値。 偶数個なら中央の 2 つの平均。 空なら 0.0。
pub(crate) fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    }
}

/// `milliseconds` 以内のフレームの間隔の数 (切り捨て。 整数で数えるので境界が浮動小数点の誤差で動かない)。
pub(crate) fn frames_within(milliseconds: u64, hop: usize, sample_rate: u32) -> usize {
    let count = milliseconds * u64::from(sample_rate) / (1000 * hop as u64);
    usize::try_from(count).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_of_odd_count_is_the_middle_value() {
        assert_eq!(median(&[5.0, 1.0, 3.0]), 3.0);
        assert_eq!(median(&[7.0]), 7.0);
    }

    #[test]
    fn median_of_even_count_is_the_mean_of_the_middle_two() {
        assert_eq!(median(&[4.0, 1.0, 2.0, 10.0]), 3.0);
        assert_eq!(median(&[-1.0, 1.0]), 0.0);
    }

    #[test]
    fn median_of_nothing_is_zero() {
        assert_eq!(median(&[]), 0.0);
    }

    #[test]
    fn frames_within_rounds_down() {
        assert_eq!(frames_within(250, 240, 48000), 50);
        assert_eq!(frames_within(300, 240, 48000), 60);
        // 44100 Hz・hop 220: 250 ms は 50.11 フレーム。
        assert_eq!(frames_within(250, 220, 44100), 50);
        assert_eq!(frames_within(300, 441, 44100), 30);
        // フレームの間隔が 250 ms より長いと 0。
        assert_eq!(frames_within(250, 24000, 48000), 0);
    }
}
