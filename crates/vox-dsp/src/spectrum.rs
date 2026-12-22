//! 長い実数列の振幅スペクトル。

use realfft::RealFftPlanner;

/// 実数列の後ろに 0 を足して長さ `fft_len` にし、FFT の振幅 (`fft_len / 2 + 1` 個) を返す。
///
/// # Panics
///
/// `fft_len` が 2 未満、または `signal.len()` 未満のとき。
#[must_use]
pub fn real_magnitudes(signal: &[f64], fft_len: usize) -> Vec<f64> {
    assert!(fft_len >= 2, "fft_len must be at least 2");
    assert!(
        fft_len >= signal.len(),
        "fft_len must be at least the length of the signal"
    );
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(fft_len);
    let mut input = fft.make_input_vec();
    input[..signal.len()].copy_from_slice(signal);
    let mut spectrum = fft.make_output_vec();
    fft.process(&mut input, &mut spectrum)
        .expect("buffer lengths come from the planned FFT");
    spectrum.iter().map(|bin| bin.norm()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// `cos(2π · cycles · i / len)` の列。
    fn cosine(len: usize, cycles: usize) -> Vec<f64> {
        (0..len)
            .map(|i| (2.0 * PI * (cycles * i) as f64 / len as f64).cos())
            .collect()
    }

    fn assert_single_peak(magnitudes: &[f64], bin: usize, height: f64) {
        for (k, value) in magnitudes.iter().enumerate() {
            let expected = if k == bin { height } else { 0.0 };
            assert!(
                (value - expected).abs() < 1e-6,
                "bin {k}: {value} != {expected}"
            );
        }
    }

    #[test]
    fn cosine_of_period_ten_has_a_single_peak_of_half_the_length() {
        // 長さ 1000、周期 10 → ビン 100 が 1000 ÷ 2 = 500
        let magnitudes = real_magnitudes(&cosine(1000, 100), 1000);
        assert_eq!(magnitudes.len(), 501);
        assert_single_peak(&magnitudes, 100, 500.0);
    }

    #[test]
    fn odd_length_has_half_length_plus_one_bins() {
        let magnitudes = real_magnitudes(&cosine(1001, 7), 1001);
        assert_eq!(magnitudes.len(), 501);
        assert_single_peak(&magnitudes, 7, 500.5);
    }

    #[test]
    fn zero_padding_keeps_the_sum_in_the_dc_bin() {
        // [1, 2, 3] を長さ 8 にする。 直流はもとの値の和 6、ビンは 8 ÷ 2 + 1 = 5 個
        let magnitudes = real_magnitudes(&[1.0, 2.0, 3.0], 8);
        assert_eq!(magnitudes.len(), 5);
        assert!((magnitudes[0] - 6.0).abs() < 1e-12, "{}", magnitudes[0]);
        // ナイキストのビンは符号を交互にした和 1 − 2 + 3 = 2
        assert!((magnitudes[4] - 2.0).abs() < 1e-12, "{}", magnitudes[4]);
    }

    #[test]
    fn shortest_length_accepts_an_empty_signal() {
        assert_eq!(real_magnitudes(&[], 2), vec![0.0, 0.0]);
    }

    #[test]
    #[should_panic(expected = "fft_len")]
    fn rejects_a_length_below_two() {
        let _ = real_magnitudes(&[1.0], 1);
    }

    #[test]
    #[should_panic(expected = "fft_len")]
    fn rejects_a_length_shorter_than_the_signal() {
        let _ = real_magnitudes(&[1.0, 1.0, 1.0, 1.0], 3);
    }
}
