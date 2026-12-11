//! 合成信号。 式は `docs/superpowers/plans/2026-12-11-test-infrastructure.md` の Task 1 の定義のとおり。
//! `i` はフレームの番号で、計算は f64、最後に `as f32` にする。

use std::f64::consts::PI;

/// 正弦波。 `(amplitude * sin(2π · frequency · i / sample_rate)) as f32`。
pub fn sine(sample_rate: u32, frequency: f64, amplitude: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| {
            let phase = 2.0 * PI * frequency * i as f64 / f64::from(sample_rate);
            (amplitude * phase.sin()) as f32
        })
        .collect()
}

/// 初期位相 `phase` (ラジアン) つきの正弦波。
pub fn sine_with_phase(
    sample_rate: u32,
    frequency: f64,
    phase: f64,
    amplitude: f64,
    frames: usize,
) -> Vec<f32> {
    (0..frames)
        .map(|i| {
            let angle = 2.0 * PI * frequency * i as f64 / f64::from(sample_rate) + phase;
            (amplitude * angle.sin()) as f32
        })
        .collect()
}

/// 16 bit 整数の正弦波。 `(amplitude * 32768.0 * sin(...)).round() as i16`。
pub fn sine_pcm16(sample_rate: u32, frequency: f64, amplitude: f64, frames: usize) -> Vec<i16> {
    (0..frames)
        .map(|i| {
            let phase = 2.0 * PI * frequency * i as f64 / f64::from(sample_rate);
            (amplitude * 32768.0 * phase.sin()).round() as i16
        })
        .collect()
}

/// 基本周波数 `frequency` の倍音を持つ音。 1 倍音 (基本周波数) から `harmonics` 倍音までを足し合わせる。
///
/// k 倍音は振幅 `amplitude / k` の正弦波 (`sine` と同じ式)。 周波数 `k × frequency` がナイキスト周波数
/// (`sample_rate / 2`) 以上になる倍音は入れない。 f64 で足し合わせて、最後に `as f32` にする。
pub fn harmonic(
    sample_rate: u32,
    frequency: f64,
    harmonics: usize,
    amplitude: f64,
    frames: usize,
) -> Vec<f32> {
    let nyquist = f64::from(sample_rate) / 2.0;
    (0..frames)
        .map(|i| {
            let mut sum = 0.0_f64;
            for k in 1..=harmonics {
                let partial = k as f64 * frequency;
                if partial >= nyquist {
                    break;
                }
                let phase = 2.0 * PI * partial * i as f64 / f64::from(sample_rate);
                sum += amplitude / k as f64 * phase.sin();
            }
            sum as f32
        })
        .collect()
}

/// 周波数 (Hz) の音高 (セント。 MIDI ノート番号 × 100)。
fn cents_of(frequency: f64) -> f64 {
    6900.0 + 1200.0 * (frequency / 440.0).log2()
}

/// 瞬時周波数の列から、位相を足し合わせて正弦波を作る。
fn integrate(
    sample_rate: u32,
    amplitude: f64,
    frames: usize,
    frequency_at: impl Fn(usize) -> f64,
) -> Vec<f32> {
    let mut phase = 0.0_f64;
    (0..frames)
        .map(|i| {
            let sample = (amplitude * phase.sin()) as f32;
            phase += 2.0 * PI * frequency_at(i) / f64::from(sample_rate);
            sample
        })
        .collect()
}

fn glide_frequency(start_frequency: f64, end_frequency: f64, frames: usize, index: usize) -> f64 {
    start_frequency * (end_frequency / start_frequency).powf(index as f64 / frames as f64)
}

/// 周波数が `start_frequency` から `end_frequency` へ、音高 (セント) で直線的に変わる音。
///
/// 瞬時周波数 `f_i` は、フレーム i から i+1 への位相の進み (前進の足し方) を表す。 サンプルから推定した
/// 瞬時の音高とは約半フレームずれるので、解析の精度のテストが正解として使うときは、その分を許容する。
pub fn glide(
    sample_rate: u32,
    start_frequency: f64,
    end_frequency: f64,
    amplitude: f64,
    frames: usize,
) -> Vec<f32> {
    integrate(sample_rate, amplitude, frames, |i| {
        glide_frequency(start_frequency, end_frequency, frames, i)
    })
}

/// `glide` のフレーム `index` の瞬時の音高 (セント)。 `index == frames` で終わりの周波数のセント。
///
/// `glide` の瞬時周波数 `f_index` のセントで、フレーム `index` から `index + 1` への位相の進みを表す。
/// サンプルから推定した瞬時の音高とは約半フレームずれる。
pub fn glide_cents(start_frequency: f64, end_frequency: f64, frames: usize, index: usize) -> f64 {
    cents_of(glide_frequency(
        start_frequency,
        end_frequency,
        frames,
        index,
    ))
}

fn vibrato_swing(sample_rate: u32, depth_cents: f64, rate_hz: f64, index: usize) -> f64 {
    depth_cents * (2.0 * PI * rate_hz * index as f64 / f64::from(sample_rate)).sin()
}

/// 中心周波数のまわりを、振れ幅 `depth_cents` (セント)、速さ `rate_hz` (Hz) で揺れる音。
///
/// 瞬時周波数 `f_i` は、フレーム i から i+1 への位相の進み (前進の足し方) を表す。 サンプルから推定した
/// 瞬時の音高とは約半フレームずれるので、解析の精度のテストが正解として使うときは、その分を許容する。
pub fn vibrato(
    sample_rate: u32,
    center_frequency: f64,
    depth_cents: f64,
    rate_hz: f64,
    amplitude: f64,
    frames: usize,
) -> Vec<f32> {
    integrate(sample_rate, amplitude, frames, |i| {
        center_frequency * 2f64.powf(vibrato_swing(sample_rate, depth_cents, rate_hz, i) / 1200.0)
    })
}

/// `vibrato` のフレーム `index` の瞬時の音高 (セント)。
///
/// `vibrato` の瞬時周波数 `f_index` のセントで、フレーム `index` から `index + 1` への位相の進みを表す。
/// サンプルから推定した瞬時の音高とは約半フレームずれる。
pub fn vibrato_cents(
    sample_rate: u32,
    center_frequency: f64,
    depth_cents: f64,
    rate_hz: f64,
    index: usize,
) -> f64 {
    cents_of(center_frequency) + vibrato_swing(sample_rate, depth_cents, rate_hz, index)
}

/// `period` フレームおきに `amplitude` の 1 フレームのパルスが立つ列 (フレーム 0 から)。
///
/// # Panics
///
/// `period == 0` のとき。
pub fn pulse_train(period: usize, amplitude: f64, frames: usize) -> Vec<f32> {
    assert!(period > 0, "period は 1 以上にしてください");
    (0..frames)
        .map(|i| {
            if i % period == 0 {
                amplitude as f32
            } else {
                0.0
            }
        })
        .collect()
}

/// 種で決まる乱数波形 (SplitMix64)。 f32 に丸める前の値の範囲は `-amplitude` 以上、`amplitude` 未満。
/// f32 に丸めた後は、`amplitude` に等しい値が出うる (`amplitude` の直下の値が丸めで `amplitude` になる)。
pub fn noise(seed: u64, amplitude: f64, frames: usize) -> Vec<f32> {
    let mut state = seed;
    (0..frames)
        .map(|_| {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let unit = (z >> 40) as f64 / 16_777_216.0;
            ((unit * 2.0 - 1.0) * amplitude) as f32
        })
        .collect()
}

/// すべて +0.0 の無音。
pub fn silence(frames: usize) -> Vec<f32> {
    vec![0.0; frames]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn assert_close(actual: f32, expected: f32, what: &str) {
        assert!(
            (actual - expected).abs() <= 1e-6,
            "{what}: {actual} != {expected}"
        );
    }

    fn assert_close_f64(actual: f64, expected: f64, what: &str) {
        assert!(
            (actual - expected).abs() <= 1e-9,
            "{what}: {actual} != {expected}"
        );
    }

    fn assert_samples(samples: &[f32], expected: &[(usize, f32)], len: usize) {
        assert_eq!(samples.len(), len);
        for (index, value) in expected {
            assert_close(samples[*index], *value, &format!("[{index}]"));
        }
    }

    #[test]
    fn k1_sine_known_samples() {
        let s = sine(48000, 1000.0, 0.5, 48);
        assert_samples(
            &s,
            &[
                (0, 0.0),
                (4, 0.25),
                (12, 0.5),
                (36, -0.5),
                (47, -0.06526309),
            ],
            48,
        );
    }

    #[test]
    fn k1_sine_with_phase() {
        let s = sine_with_phase(48000, 1000.0, PI / 2.0, 0.5, 48);
        assert_samples(&s, &[(0, 0.5), (12, 0.0), (47, 0.49572244)], 48);
    }

    #[test]
    fn k1_sine_pcm16() {
        let s = sine_pcm16(48000, 1000.0, 0.5, 48);
        assert_eq!(s.len(), 48);
        assert_eq!(s[0], 0);
        assert_eq!(s[4], 8192);
        assert_eq!(s[12], 16384);
        assert_eq!(s[36], -16384);
    }

    #[test]
    fn k1_glide_pitch_at_the_ends() {
        for (index, expected) in [(0, 6900.0), (1, 6901.0), (1199, 8099.0), (1200, 8100.0)] {
            assert_close_f64(
                glide_cents(440.0, 880.0, 1200, index),
                expected,
                &format!("index {index}"),
            );
        }
    }

    #[test]
    fn k1_glide_known_samples() {
        let s = glide(48000, 440.0, 880.0, 0.5, 1200);
        assert_samples(
            &s,
            &[
                (0, 0.0),
                (1, 0.028782014),
                (600, -0.21721217),
                (1199, -0.41044343),
            ],
            1200,
        );
    }

    #[test]
    fn k1_vibrato_swing() {
        for (index, expected) in [(0, 6900.0), (2400, 6950.0), (4800, 6900.0), (7200, 6850.0)] {
            assert_close_f64(
                vibrato_cents(48000, 440.0, 50.0, 5.0, index),
                expected,
                &format!("index {index}"),
            );
        }
    }

    #[test]
    fn k1_vibrato_known_samples() {
        let s = vibrato(48000, 440.0, 50.0, 5.0, 0.5, 9600);
        assert_samples(
            &s,
            &[
                (0, 0.0),
                (1, 0.028782014),
                (2400, 0.27058792),
                (9599, 0.028839825),
            ],
            9600,
        );
    }

    #[test]
    fn k1_harmonic_sums_sines_below_nyquist() {
        // 8000 Hz のナイキスト周波数は 4000 Hz。 4 倍音 (4000 Hz) 以上は入れないので、3 倍音までの和になる。
        let h = harmonic(8000, 1000.0, 5, 1.0, 8);
        let a = sine(8000, 1000.0, 1.0, 8);
        let b = sine(8000, 2000.0, 0.5, 8);
        let c = sine(8000, 3000.0, 1.0 / 3.0, 8);
        assert_eq!(h.len(), 8);
        for i in 0..8 {
            assert_close(h[i], a[i] + b[i] + c[i], &format!("[{i}]"));
        }
        // 非自明な値を持つ (全 0 のスタブでは通らない)。 1 サンプル目 (i = 1) は
        // sin(π/4) + 0.5 sin(π/2) + sin(3π/4)/3 = 0.70710678 + 0.5 + 0.23570226 = 1.44280904。
        assert_close(h[1], 1.442_809, "[1]");
    }

    #[test]
    fn k1_harmonic_single_harmonic_is_a_sine() {
        let h = harmonic(48000, 1000.0, 1, 0.5, 48);
        let s = sine(48000, 1000.0, 0.5, 48);
        assert_eq!(h.len(), 48);
        for i in 0..48 {
            assert_close(h[i], s[i], &format!("[{i}]"));
        }
        assert_close(h[12], 0.5, "[12]");
    }

    #[test]
    fn k1_harmonic_with_no_harmonics_is_silence() {
        let h = harmonic(48000, 1000.0, 0, 0.5, 4);
        assert_eq!(h, vec![0.0; 4]);
    }

    #[test]
    fn k1_pulse_train() {
        assert_eq!(
            pulse_train(4, 0.5, 10),
            vec![0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5, 0.0]
        );
        assert_eq!(pulse_train(1, 1.0, 3), vec![1.0, 1.0, 1.0]);
    }

    #[test]
    #[should_panic(expected = "period は 1 以上にしてください")]
    fn k1_pulse_train_rejects_a_zero_period() {
        let _ = pulse_train(0, 0.5, 4);
    }

    #[test]
    fn k1_silence() {
        let s = silence(5);
        assert_eq!(s.len(), 5);
        assert!(s.iter().all(|v| v.to_bits() == 0));
    }

    #[test]
    fn k2_noise_is_decided_by_the_seed() {
        let a = noise(1, 0.5, 4);
        assert_samples(
            &a,
            &[
                (0, 0.06656152),
                (1, 0.24578172),
                (2, 0.4710027),
                (3, -0.055640817),
            ],
            4,
        );
        assert_close(noise(2, 0.5, 4)[0], 0.09118968, "seed 2");
        assert_close(noise(0, 0.5, 4)[0], 0.3833108, "seed 0");
        let b = noise(1, 0.5, 4);
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        let c = noise(2, 0.5, 4);
        assert!(a.iter().zip(&c).any(|(x, y)| x.to_bits() != y.to_bits()));
    }

    #[test]
    fn k2_noise_stays_in_range() {
        let s = noise(1, 0.5, 100000);
        assert_eq!(s.len(), 100000);
        assert!(s.iter().all(|v| -0.5 <= *v && *v < 0.5));
        let min = s.iter().copied().fold(f32::INFINITY, f32::min);
        let max = s.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(min < -0.49, "min = {min}");
        assert!(max > 0.49, "max = {max}");
        let zero = noise(1, 0.0, 8);
        assert_eq!(zero.len(), 8);
        assert!(zero.iter().all(|v| *v == 0.0));
    }
}
