//! FFT による YIN の差分関数。

use std::sync::Arc;

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use rustfft::num_complex::Complex;

/// YIN の差分関数 `d(τ) = Σ_{j<W} (x_j − x_{j+τ})²` を、FFT で `τ = 0..=max_lag` について求める。
///
/// `d(τ) = E0 + E(τ) − 2 r(τ)`。 `E0 = Σ_{j<W} x_j²`、`E(τ) = Σ_{j=τ}^{τ+W−1} x_j²`
/// (f64 の累積和)、`r(τ) = Σ_{j<W} x_j x_{j+τ}` (相互相関。 realfft で求める)。
/// FFT の長さは `frame の長さ + W` 以上の 2 のべきで、相互相関が巻き込みを起こさない。
pub struct YinDifference {
    window: usize,
    max_lag: usize,
    fft_len: usize,
    forward: Arc<dyn RealToComplex<f64>>,
    inverse: Arc<dyn ComplexToReal<f64>>,
    head: Vec<f64>,
    whole: Vec<f64>,
    head_spectrum: Vec<Complex<f64>>,
    whole_spectrum: Vec<Complex<f64>>,
    correlation: Vec<f64>,
    scratch: Vec<Complex<f64>>,
    cumulative_energy: Vec<f64>,
}

impl YinDifference {
    /// 積分の長さ `window` (`W`。 1 以上) と最大の遅れ `max_lag` で作る。
    ///
    /// # Panics
    ///
    /// `window` が 0 のとき。
    pub fn new(window: usize, max_lag: usize) -> YinDifference {
        assert!(window > 0, "window must be at least 1");
        let frame_len = window + max_lag + 1;
        let fft_len = (frame_len + window).next_power_of_two();
        let mut planner = RealFftPlanner::<f64>::new();
        let forward = planner.plan_fft_forward(fft_len);
        let inverse = planner.plan_fft_inverse(fft_len);
        let scratch_len = forward.get_scratch_len().max(inverse.get_scratch_len());
        YinDifference {
            window,
            max_lag,
            fft_len,
            head: forward.make_input_vec(),
            whole: forward.make_input_vec(),
            head_spectrum: forward.make_output_vec(),
            whole_spectrum: forward.make_output_vec(),
            correlation: inverse.make_output_vec(),
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            cumulative_energy: vec![0.0; frame_len + 1],
            forward,
            inverse,
        }
    }

    /// フレームの長さ (`window + max_lag + 1`)。
    pub fn frame_len(&self) -> usize {
        self.window + self.max_lag + 1
    }

    /// 差分関数 `d(0..=max_lag)` を `out` に書く。 丸めで負になった値は 0 にする。
    ///
    /// `frame` の値はすべて有限でなければならない (NaN や ±∞ を含むと、realfft がエラーを返し panic する)。
    ///
    /// # Panics
    ///
    /// `frame` の長さが `window + max_lag + 1` でない、または `out` の長さが `max_lag + 1` でないとき。
    /// `frame` に有限でない値を含むとき。
    pub fn compute(&mut self, frame: &[f32], out: &mut [f64]) {
        assert_eq!(
            frame.len(),
            self.frame_len(),
            "frame must hold window + max_lag + 1 samples"
        );
        assert_eq!(
            out.len(),
            self.max_lag + 1,
            "out must hold max_lag + 1 values"
        );

        self.whole.fill(0.0);
        self.head.fill(0.0);
        self.cumulative_energy[0] = 0.0;
        for (index, &sample) in frame.iter().enumerate() {
            let value = f64::from(sample);
            self.whole[index] = value;
            if index < self.window {
                self.head[index] = value;
            }
            self.cumulative_energy[index + 1] = self.cumulative_energy[index] + value * value;
        }

        // r(τ) = IFFT(conj(FFT(head)) · FFT(whole))[τ]
        self.forward
            .process_with_scratch(&mut self.head, &mut self.head_spectrum, &mut self.scratch)
            .expect("FFT buffers are planned and frame samples are finite");
        self.forward
            .process_with_scratch(&mut self.whole, &mut self.whole_spectrum, &mut self.scratch)
            .expect("FFT buffers are planned and frame samples are finite");
        for (product, head) in self.whole_spectrum.iter_mut().zip(&self.head_spectrum) {
            *product *= head.conj();
        }
        self.inverse
            .process_with_scratch(
                &mut self.whole_spectrum,
                &mut self.correlation,
                &mut self.scratch,
            )
            .expect("FFT buffers are planned and frame samples are finite");

        // realfft の逆変換は 1/fft_len を掛けない
        let scale = 1.0 / self.fft_len as f64;
        let energy_head = self.cumulative_energy[self.window];
        for (lag, slot) in out.iter_mut().enumerate() {
            let energy_lag =
                self.cumulative_energy[lag + self.window] - self.cumulative_energy[lag];
            let difference = energy_head + energy_lag - 2.0 * self.correlation[lag] * scale;
            *slot = difference.max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difference_matches_hand_computed_values() {
        let frame = [1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 1.0];
        let mut yin = YinDifference::new(4, 4);
        let mut out = [0.0; 5];
        yin.compute(&frame, &mut out);
        for (got, want) in out.iter().zip([0.0, 4.0, 8.0, 4.0, 0.0]) {
            assert!((got - want).abs() < 1e-9, "{got} != {want}");
        }
    }

    #[test]
    fn fft_result_matches_the_direct_sum_at_realistic_sizes() {
        // 窓 100、最大の遅れ 60 (フレームは 161 サンプル、FFT の長さは 161 + 100 以上の 2 のべきで 512)。 定義 Σ (x_j − x_{j+τ})² を直接足した値と比べる
        let frame = vox_testkit::sine(8000, 440.0, 0.5, 100 + 60 + 1);
        let mut yin = YinDifference::new(100, 60);
        let mut out = vec![0.0; 61];
        yin.compute(&frame, &mut out);
        for (lag, got) in out.iter().enumerate() {
            let want: f64 = (0..100)
                .map(|j| {
                    let difference = f64::from(frame[j]) - f64::from(frame[j + lag]);
                    difference * difference
                })
                .sum();
            assert!((got - want).abs() < 1e-9, "lag {lag}: {got} != {want}");
        }
    }

    #[test]
    fn zero_frame_gives_zero_difference() {
        let frame = [0.0_f32; 9];
        let mut yin = YinDifference::new(4, 4);
        let mut out = [1.0; 5];
        yin.compute(&frame, &mut out);
        assert_eq!(out, [0.0; 5]);
    }

    #[test]
    fn repeated_calls_do_not_carry_state() {
        let frame_a = [1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 1.0];
        let frame_b = [0.5_f32; 9];
        let mut yin = YinDifference::new(4, 4);
        let mut out = [0.0; 5];
        yin.compute(&frame_a, &mut out);
        yin.compute(&frame_b, &mut out);
        // 定数の信号はどの遅れでも差が 0
        for value in out {
            assert!(value.abs() < 1e-9, "{value}");
        }
    }

    #[test]
    #[should_panic(expected = "window")]
    fn new_rejects_zero_window() {
        let _ = YinDifference::new(0, 4);
    }

    #[test]
    fn smallest_valid_sizes_work() {
        // window 1、max_lag 0。 d(0) = (x_0 − x_0)² = 0
        let mut yin = YinDifference::new(1, 0);
        assert_eq!(yin.frame_len(), 2);
        let mut out = [1.0];
        yin.compute(&[1.0, 1.0], &mut out);
        assert_eq!(out, [0.0]);
    }

    #[test]
    #[should_panic(expected = "frame must hold")]
    fn compute_rejects_a_frame_of_the_wrong_length() {
        let mut yin = YinDifference::new(4, 4);
        let mut out = [0.0; 5];
        yin.compute(&[0.0; 8], &mut out);
    }
}
