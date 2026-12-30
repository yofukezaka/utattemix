//! 複素数の短時間フーリエ変換と逆変換、端の反射の足し方。

use std::sync::Arc;

pub use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::window::hann_periodic;

/// 重ね足した窓の 2 乗の和の下限。 窓がどこも掛からないサンプルで 0 で割らないため。
const MIN_WINDOW_SUM: f32 = 1e-8;

/// 複素数のスペクトルを返す STFT と、その逆変換。 窓は周期のハン窓。
pub struct ComplexStft {
    frame_len: usize,
    hop: usize,
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
}

impl ComplexStft {
    /// 枠の長さ `frame_len` (2 以上の偶数) とホップ `hop` (1 以上) で作る。
    ///
    /// # Panics
    ///
    /// `frame_len` が 2 未満か奇数、または `hop` が 0 のとき。
    pub fn new(frame_len: usize, hop: usize) -> ComplexStft {
        assert!(
            frame_len >= 2 && frame_len.is_multiple_of(2),
            "frame_len must be an even number of at least 2"
        );
        assert!(hop > 0, "hop must be at least 1");
        let mut planner = RealFftPlanner::<f32>::new();
        ComplexStft {
            frame_len,
            hop,
            window: hann_periodic(frame_len)
                .into_iter()
                .map(|weight| weight as f32)
                .collect(),
            forward: planner.plan_fft_forward(frame_len),
            inverse: planner.plan_fft_inverse(frame_len),
        }
    }

    /// 1 枠のビンの数 (`frame_len / 2 + 1`)。
    pub fn bin_count(&self) -> usize {
        self.frame_len / 2 + 1
    }

    /// 枠 t は `signal` の t × hop から始まる。 信号の外は 0。 正規化はしない。 並びは [枠][周波数]。
    pub fn analyze(&self, signal: &[f32], frames: usize) -> Vec<Complex32> {
        let mut spectrum = vec![Complex32::default(); frames * self.bin_count()];
        let mut input = self.forward.make_input_vec();
        let mut scratch = self.forward.make_scratch_vec();
        for (frame, output) in spectrum.chunks_exact_mut(self.bin_count()).enumerate() {
            let rest = signal.get(frame * self.hop..).unwrap_or_default();
            input.fill(0.0);
            for ((slot, sample), weight) in input.iter_mut().zip(rest).zip(&self.window) {
                *slot = sample * weight;
            }
            self.forward
                .process_with_scratch(&mut input, output, &mut scratch)
                .expect("buffer lengths come from the planned FFT");
        }
        spectrum
    }

    /// 逆変換 (1/N) に同じ窓を掛けて重ね足し、窓の 2 乗の和で割って、先頭から `len` サンプルを返す。
    /// 直流とナイキストの虚部は、実数の信号にならないので捨てる。 `spectrum` は作業に使い、中身が変わる。
    ///
    /// # Panics
    ///
    /// `spectrum` の長さが `bin_count()` の倍数でないとき。
    pub fn synthesize(&self, spectrum: &mut [Complex32], len: usize) -> Vec<f32> {
        let bins = self.bin_count();
        assert!(
            spectrum.len().is_multiple_of(bins),
            "spectrum must hold whole frames"
        );
        let mut signal = vec![0.0_f32; len];
        let mut window_sum = vec![0.0_f32; len];
        let mut output = self.inverse.make_output_vec();
        let mut scratch = self.inverse.make_scratch_vec();
        let scale = 1.0 / self.frame_len as f32;
        for (frame, input) in spectrum.chunks_exact_mut(bins).enumerate() {
            let start = frame * self.hop;
            if start >= len {
                break;
            }
            input[0].im = 0.0;
            input[bins - 1].im = 0.0;
            self.inverse
                .process_with_scratch(input, &mut output, &mut scratch)
                .expect("buffer lengths come from the planned FFT");
            let targets = signal[start..].iter_mut().zip(&mut window_sum[start..]);
            for ((target, sum), (value, weight)) in targets.zip(output.iter().zip(&self.window)) {
                *target += value * scale * weight;
                *sum += weight * weight;
            }
        }
        for (value, sum) in signal.iter_mut().zip(window_sum) {
            *value /= sum.max(MIN_WINDOW_SUM);
        }
        signal
    }
}

/// `signal` の前後に `pad` サンプルを、端を繰り返さない反射で足した列の `position` 番目。 `pad` が信号より
/// 長ければ反射を繰り返す。 1 サンプルの音は反射できないので、足す分は無音。 列の後ろと、空の音も無音。
pub fn reflected_sample(signal: &[f32], pad: usize, position: usize) -> f32 {
    let len = signal.len();
    if position >= len + 2 * pad {
        return 0.0;
    }
    match len {
        0 => 0.0,
        1 if position == pad => signal[0],
        1 => 0.0,
        _ => {
            // 端から端まで行って戻るまでが 1 周期
            let period = 2 * (len - 1);
            let phase = (position as i64 - pad as i64).rem_euclid(period as i64) as usize;
            signal[phase.min(period - phase)]
        }
    }
}

/// `signal` の前後に `pad` サンプルを反射で足した列 (`reflected_sample`)。
pub fn reflect_pad(signal: &[f32], pad: usize) -> Vec<f32> {
    (0..signal.len() + 2 * pad)
        .map(|position| reflected_sample(signal, pad, position))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::panic::catch_unwind;

    use super::*;

    /// 2 つの正弦波の和。
    fn wave(len: usize) -> Vec<f32> {
        (0..len)
            .map(|n| {
                let t = n as f64 / 44100.0;
                let tau = 2.0 * std::f64::consts::PI;
                (0.4 * (tau * 440.0 * t).sin() + 0.3 * (tau * 1234.5 * t).sin()) as f32
            })
            .collect()
    }

    #[test]
    fn analyze_of_a_unit_impulse_at_the_window_peak_is_flat() {
        let stft = ComplexStft::new(8, 8);
        let mut signal = [0.0_f32; 8];
        signal[4] = 1.0;

        let spectrum = stft.analyze(&signal, 1);

        assert_eq!(stft.bin_count(), 5);
        assert_eq!(spectrum.len(), 5);
        for (k, bin) in spectrum.iter().enumerate() {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            assert!((bin.re - sign).abs() < 1e-6, "bin {k}: {bin}");
            assert!(bin.im.abs() < 1e-6, "bin {k}: {bin}");
        }
    }

    #[test]
    fn frame_t_starts_at_t_times_hop_with_zeros_outside_the_signal() {
        // 長さ 8 のハン窓の位置 6 は 0.5、位置 4 は 1、位置 2 は 0.5
        let stft = ComplexStft::new(8, 2);
        let mut signal = [0.0_f32; 7];
        signal[6] = 1.0;

        let spectrum = stft.analyze(&signal, 5);

        assert_eq!(spectrum.len(), 5 * 5);
        // 直流のビンは、その枠に入ったインパルスの窓の値
        let dc: Vec<f32> = spectrum.chunks(5).map(|frame| frame[0].re).collect();
        for (actual, expected) in dc.iter().zip([0.5, 1.0, 0.5, 0.0, 0.0]) {
            assert!((actual - expected).abs() < 1e-6, "{dc:?}");
        }
    }

    #[test]
    fn the_bin_of_a_cosine_has_half_the_window_sum() {
        let stft = ComplexStft::new(16, 16);
        let signal: Vec<f32> = (0..16)
            .map(|n| (2.0 * std::f64::consts::PI * 3.0 * n as f64 / 16.0).cos() as f32)
            .collect();

        let spectrum = stft.analyze(&signal, 1);

        assert_eq!(spectrum.len(), 9);
        assert!((spectrum[3].re - 4.0).abs() < 1e-5, "{}", spectrum[3]);
        assert!(spectrum[3].im.abs() < 1e-5, "{}", spectrum[3]);
    }

    #[test]
    fn synthesize_restores_the_signal() {
        for (frame_len, hop) in [(2048, 441), (4096, 1024)] {
            let stft = ComplexStft::new(frame_len, hop);
            let signal = wave(10_000);
            let pad = frame_len / 2;
            let padded = reflect_pad(&signal, pad);
            let frames = 1 + signal.len() / hop;

            let mut spectrum = stft.analyze(&padded, frames);
            let restored = stft.synthesize(&mut spectrum, padded.len());

            assert_eq!(restored.len(), 10_000 + frame_len);
            let worst = restored[pad..pad + signal.len()]
                .iter()
                .zip(&signal)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            assert!(worst <= 1e-5, "{frame_len}/{hop}: {worst}");
        }
    }

    #[test]
    fn imaginary_dc_and_nyquist_are_ignored() {
        let stft = ComplexStft::new(16, 4);
        let spectrum = stft.analyze(&wave(64), 13);
        let mut clean = spectrum.clone();
        let mut dirty = spectrum;
        for frame in dirty.chunks_mut(9) {
            frame[0].im = 3.0;
            frame[8].im = -2.0;
        }

        let expected = stft.synthesize(&mut clean, 64);
        let actual = stft.synthesize(&mut dirty, 64);

        assert_eq!(expected.len(), 64);
        assert!(expected.iter().any(|&value| value.abs() > 0.1));
        assert_eq!(actual, expected);
    }

    #[test]
    fn new_and_synthesize_reject_wrong_sizes() {
        assert!(catch_unwind(|| ComplexStft::new(2, 1)).is_ok());
        assert!(catch_unwind(|| ComplexStft::new(0, 1)).is_err());
        assert!(catch_unwind(|| ComplexStft::new(3, 1)).is_err());
        assert!(catch_unwind(|| ComplexStft::new(4, 0)).is_err());
        let partial_frame =
            catch_unwind(|| ComplexStft::new(4, 2).synthesize(&mut [Complex32::default(); 4], 4));
        assert!(partial_frame.is_err());
    }

    #[test]
    fn reflected_sample_reads_the_padded_signal_and_silence_after_it() {
        let at = |signal: &[f32], count| {
            (0..count)
                .map(|position| reflected_sample(signal, 2, position))
                .collect::<Vec<f32>>()
        };
        assert_eq!(
            at(&[1.0, 2.0, 3.0], 9),
            [3.0, 2.0, 1.0, 2.0, 3.0, 2.0, 1.0, 0.0, 0.0]
        );
        // 1 サンプルの音は反射できない
        assert_eq!(at(&[5.0], 6), [0.0, 0.0, 5.0, 0.0, 0.0, 0.0]);
        assert_eq!(at(&[], 5), [0.0; 5]);
    }

    #[test]
    fn reflect_pad_does_not_repeat_the_ends() {
        assert_eq!(
            reflect_pad(&[1.0, 2.0, 3.0], 2),
            [3.0, 2.0, 1.0, 2.0, 3.0, 2.0, 1.0]
        );
    }

    #[test]
    fn reflect_pad_repeats_the_reflection_when_the_pad_is_longer_than_the_signal() {
        assert_eq!(
            reflect_pad(&[1.0, 2.0], 3),
            [2.0, 1.0, 2.0, 1.0, 2.0, 1.0, 2.0, 1.0]
        );
    }

    #[test]
    fn reflect_pad_fills_silence_around_a_single_sample() {
        assert_eq!(reflect_pad(&[5.0], 2), [0.0, 0.0, 5.0, 0.0, 0.0]);
    }

    #[test]
    fn reflect_pad_of_nothing_is_silence() {
        assert_eq!(reflect_pad(&[], 2), [0.0; 4]);
    }
}
