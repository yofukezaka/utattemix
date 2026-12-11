//! 短時間フーリエ変換。

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};
use rustfft::num_complex::Complex;

use crate::window::hann;

/// 窓をずらしながら FFT をかけ、フレームごとの振幅スペクトルを返す。
///
/// フレーム `f` の中央は信号の `f × hop` サンプルに当たり、信号の外は 0 で埋める。
/// 全フレームを一度に返さない (10 分の音源で 12 万フレームほどになり大きいため)。
/// 呼び出し側が 1 フレームずつ `magnitudes` で取り出す。
pub struct Stft {
    frame_len: usize,
    hop: usize,
    window: Vec<f64>,
    fft: Arc<dyn RealToComplex<f64>>,
    input: Vec<f64>,
    spectrum: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
}

impl Stft {
    /// フレームの長さ `frame_len` (2 以上) とホップ `hop` (1 以上。 サンプル数) で作る。
    ///
    /// # Panics
    ///
    /// `frame_len` が 2 未満、または `hop` が 0 のとき。
    pub fn new(frame_len: usize, hop: usize) -> Stft {
        assert!(frame_len >= 2, "frame_len must be at least 2");
        assert!(hop > 0, "hop must be at least 1");
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(frame_len);
        let input = fft.make_input_vec();
        let spectrum = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        Stft {
            frame_len,
            hop,
            window: hann(frame_len),
            fft,
            input,
            spectrum,
            scratch,
        }
    }

    /// フレームの長さ (サンプル数)。
    pub fn frame_len(&self) -> usize {
        self.frame_len
    }

    /// ホップ (サンプル数)。
    pub fn hop(&self) -> usize {
        self.hop
    }

    /// 振幅スペクトルのビンの数 (`frame_len / 2 + 1`)。
    pub fn bin_count(&self) -> usize {
        self.frame_len / 2 + 1
    }

    /// 長さ `signal_len` の信号のフレームの数。 空なら 0、そうでなければ `ceil(signal_len / hop)`。
    pub fn frame_count(&self, signal_len: usize) -> usize {
        signal_len.div_ceil(self.hop)
    }

    /// フレーム `frame` の振幅スペクトルを `out` (長さ `bin_count()`) に書く。
    ///
    /// フレームの中央を信号の `frame × hop` サンプルに置く (窓の始まりは `frame × hop − frame_len / 2`。
    /// 割り算は整数)。 信号の外は 0 で埋め、`hann(frame_len)` を掛けてから FFT をかける。
    ///
    /// # Panics
    ///
    /// `out` の長さが `bin_count()` でないとき。
    pub fn magnitudes(&mut self, signal: &[f32], frame: usize, out: &mut [f64]) {
        assert_eq!(
            out.len(),
            self.bin_count(),
            "out must hold bin_count() values"
        );
        let start = (frame * self.hop) as i64 - (self.frame_len / 2) as i64;
        for (offset, (slot, weight)) in self.input.iter_mut().zip(&self.window).enumerate() {
            let index = start + offset as i64;
            let sample = if index >= 0 && (index as usize) < signal.len() {
                f64::from(signal[index as usize])
            } else {
                0.0
            };
            *slot = sample * weight;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.spectrum, &mut self.scratch)
            .expect("buffer lengths come from the planned FFT");
        for (magnitude, bin) in out.iter_mut().zip(&self.spectrum) {
            *magnitude = bin.norm();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_peak_is_in_the_bin_of_its_frequency() {
        // 8000 Hz で 1000 Hz、frame_len 256 → ビンの幅 31.25 Hz、1000 Hz はビン 32
        let signal = vox_testkit::sine(8000, 1000.0, 0.5, 4000);
        let mut stft = Stft::new(256, 64);
        let mut out = vec![0.0; stft.bin_count()];
        stft.magnitudes(&signal, 10, &mut out);
        let peak = out
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(bin, _)| bin);
        assert_eq!(peak, Some(32));
    }

    #[test]
    fn frame_is_centered_on_frame_times_hop_with_zero_padding() {
        // frame_len 4 のハン窓は [0, 0.75, 0.75, 0]。 定数 1.0 の信号の直流のビンは窓を掛けた和
        let signal = [1.0_f32; 8];
        let mut stft = Stft::new(4, 2);
        let mut out = vec![0.0; stft.bin_count()];
        // フレーム 0: 窓の始まりは 0 − 2 = −2。 [0, 0, 1, 1] → 0.75
        stft.magnitudes(&signal, 0, &mut out);
        assert!((out[0] - 0.75).abs() < 1e-12, "{}", out[0]);
        // フレーム 1: 窓の始まりは 0。 [1, 1, 1, 1] → 1.5
        stft.magnitudes(&signal, 1, &mut out);
        assert!((out[0] - 1.5).abs() < 1e-12, "{}", out[0]);
        // 範囲外のフレーム 4 (frame_count(8) = 4 なので有効なのは 0〜3): 窓の始まりは 6。 [1, 1, 0, 0] → 0.75
        stft.magnitudes(&signal, 4, &mut out);
        assert!((out[0] - 0.75).abs() < 1e-12, "{}", out[0]);
        // 信号がすべて外のフレームは 0
        stft.magnitudes(&signal, 100, &mut out);
        assert!(out.iter().all(|&value| value == 0.0));
    }

    #[test]
    fn last_valid_frame_overhanging_the_signal_end_is_zero_padded() {
        // frame_len 5 のハン窓は [0, 0.5, 1, 0.5, 0]。 長さ 7、hop 3 → frame_count = 3 で、最後の有効なフレームは 2
        let signal = [1.0_f32; 7];
        let mut stft = Stft::new(5, 3);
        assert_eq!(stft.frame_count(signal.len()), 3);
        let mut out = vec![0.0; stft.bin_count()];
        // フレーム 2: 中央は 6、窓の始まりは 6 − 2 = 4。 [1, 1, 1, 0, 0] → 0.5 + 1.0 = 1.5 (窓の中に収まれば 2.0)
        stft.magnitudes(&signal, 2, &mut out);
        assert!((out[0] - 1.5).abs() < 1e-12, "{}", out[0]);
    }

    #[test]
    fn smallest_valid_size_constructs() {
        let stft = Stft::new(2, 1);
        assert_eq!(stft.frame_len(), 2);
        assert_eq!(stft.hop(), 1);
        assert_eq!(stft.bin_count(), 2);
    }

    #[test]
    #[should_panic(expected = "frame_len")]
    fn new_rejects_frame_len_below_two() {
        let _ = Stft::new(1, 1);
    }

    #[test]
    #[should_panic(expected = "hop")]
    fn new_rejects_zero_hop() {
        let _ = Stft::new(4, 0);
    }

    #[test]
    fn frame_count_is_ceil_of_length_over_hop() {
        let stft = Stft::new(256, 64);
        assert_eq!(stft.frame_count(0), 0);
        assert_eq!(stft.frame_count(64), 1);
        assert_eq!(stft.frame_count(65), 2);
        assert_eq!(stft.bin_count(), 129);
    }
}
