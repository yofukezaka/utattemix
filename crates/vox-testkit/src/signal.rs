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

/// `two_peak_wave` の結果。 `phase[i]` はサンプル i の位相 (周期の数。 0 から増える小数)。
#[derive(Debug, Clone, PartialEq)]
pub struct TwoPeakWave {
    pub pcm: Vec<f32>,
    pub phase: Vec<f64>,
}

impl TwoPeakWave {
    /// 位相が `phase[start]` から 1 進むまでのサンプル数 (小数。 隣り合うサンプルの位相を線形に補間する)。
    /// PCM の中で 1 進まなければ `None`。
    pub fn period_from(&self, start: usize) -> Option<f64> {
        let target = *self.phase.get(start)? + 1.0;
        let reached = (start + 1..self.phase.len()).find(|&index| self.phase[index] >= target)?;
        let before = self.phase[reached - 1];
        let after = self.phase[reached];
        let fraction = (target - before) / (after - before);
        Some((reached - 1 - start) as f64 + fraction)
    }
}

/// 1 周期に 2 つの正の山を持つ波形。 山は位相 0.0 と 0.2 を中心にした、幅が周期の 0.06 のハン窓の形。
///
/// 山の高さは、時刻 t 秒で位相 0.0 の山が `1 + 0.2·sin(2π·3t)`、位相 0.2 の山が `1 − 0.2·sin(2π·3t)` (毎秒 6 回
/// 高さが入れ替わる)。 全体の振幅は 0.5 倍。 周期 k (位相が k 以上 k + 1 未満) の長さは
/// `sample_rate / frequency × (1 + δ_k)`。 δ_k は `jitter` が 0 なら 0、そうでなければ `seed` から SplitMix64
/// (`noise` と同じ混ぜ方) で決まる `-jitter` 以上 `jitter` 以下の一様な値で、最初の周期の δ も `seed` から引く。
/// サンプル i の位相 (`phase[i]`) を記録してから、1 / 周期の長さを足して進める。 位相の整数部が増えたら、次の
/// サンプルから次の周期の δ を使う。 サンプル 0 の位相は 0。
pub fn two_peak_wave(
    sample_rate: u32,
    frequency: f64,
    jitter: f64,
    seed: u64,
    frames: usize,
) -> TwoPeakWave {
    const PEAK_WIDTH: f64 = 0.06;
    let mean_period = f64::from(sample_rate) / frequency;
    let mut state = seed;
    let mut draw_delta = || {
        if jitter == 0.0 {
            return 0.0;
        }
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let unit = (z >> 40) as f64 / 16_777_216.0;
        (unit * 2.0 - 1.0) * jitter
    };
    // 山の中心からの位相の差 (-0.5 以上 0.5 未満) の位置のハン窓。
    let peak = |distance: f64| {
        let wrapped = distance - distance.round();
        if wrapped.abs() < PEAK_WIDTH / 2.0 {
            0.5 * (1.0 + (PI * wrapped / (PEAK_WIDTH / 2.0)).cos())
        } else {
            0.0
        }
    };
    let mut pcm = Vec::with_capacity(frames);
    let mut phase_values = Vec::with_capacity(frames);
    let mut phase = 0.0_f64;
    let mut delta = draw_delta();
    for i in 0..frames {
        phase_values.push(phase);
        let seconds = i as f64 / f64::from(sample_rate);
        let swing = 0.2 * (2.0 * PI * 3.0 * seconds).sin();
        let value = (1.0 + swing) * peak(phase) + (1.0 - swing) * peak(phase - 0.2);
        pcm.push((0.5 * value) as f32);
        let next = phase + 1.0 / (mean_period * (1.0 + delta));
        if next.floor() > phase.floor() {
            delta = draw_delta();
        }
        phase = next;
    }
    TwoPeakWave {
        pcm,
        phase: phase_values,
    }
}

/// 音高 (セント) の周波数 (Hz)。 `cents_of` の逆。
pub(crate) fn frequency_of(cents: f64) -> f64 {
    440.0 * 2f64.powf((cents - 6900.0) / 1200.0)
}

/// サンプルごとの音高 (セント) と振幅で決まる、倍音を持つ音。
///
/// サンプル i の基本周波数は `pitch_cents(i)` の周波数で、位相は基本周波数をサンプルごとに足し合わせる
/// (`vibrato` と同じ前進の足し方。 サンプル 0 の位相は 0)。 k 倍音は振幅 `amplitude(i) / k` で、
/// 位相は基本周波数の位相の k 倍。 周波数 `k × 基本周波数` がナイキスト周波数 (`sample_rate / 2`) 以上になる
/// 倍音は、そのサンプルに入れない。 f64 で足し合わせて、最後に `as f32` にする。
pub fn voice(
    sample_rate: u32,
    frames: usize,
    harmonics: usize,
    pitch_cents: impl Fn(usize) -> f64,
    amplitude: impl Fn(usize) -> f64,
) -> Vec<f32> {
    let mut phase = 0.0_f64;
    (0..frames)
        .map(|i| {
            let frequency = frequency_of(pitch_cents(i));
            let sample = harmonic_sample(sample_rate, frequency, harmonics, amplitude(i), phase);
            phase += 2.0 * PI * frequency / f64::from(sample_rate);
            sample as f32
        })
        .collect()
}

/// 基本周波数の位相が `phase` のときの、倍音の和 (k 倍音は振幅 `amplitude / k`、ナイキスト以上は入れない)。
fn harmonic_sample(
    sample_rate: u32,
    frequency: f64,
    harmonics: usize,
    amplitude: f64,
    phase: f64,
) -> f64 {
    let nyquist = f64::from(sample_rate) / 2.0;
    let mut sum = 0.0_f64;
    for k in 1..=harmonics {
        if k as f64 * frequency >= nyquist {
            break;
        }
        sum += amplitude / k as f64 * (k as f64 * phase).sin();
    }
    sum
}

/// `note_sequence` に並べる音符 1 つ。 時刻は秒。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SynthNote {
    /// 始まり (秒)。
    pub start: f64,
    /// 終わり (秒)。 始まりより大きい。
    pub end: f64,
    /// 音高 (セント)。
    pub cents: f64,
}

/// `note_sequence` の振幅 (1 倍音の振幅)。
const NOTE_AMPLITUDE: f64 = 0.3;
/// `note_sequence` の倍音の数。
const NOTE_HARMONICS: usize = 8;
/// `note_sequence` の上げ下げの長さ (秒)。
const NOTE_RAMP_SECONDS: f64 = 0.005;

/// 音符の列を、8 倍音の音 (1 倍音の振幅 0.3) で並べた信号。 音符の外は 0。
///
/// 長さは `round(total_seconds × sample_rate)` サンプル。 音符 `n` のサンプル範囲は
/// `[round(start × sample_rate), round(end × sample_rate))` で、音符の始まりの位相は 0。
/// 始まりに `round(0.005 × sample_rate)` サンプルかけて、終わりの手前の同じ長さで、余弦の形
/// (`0.5 × (1 − cos(π × j / 長さ))`) で振幅を上げ下げする。 上げは始まりのサンプルが `j = 0`、
/// 下げは音符の最後のサンプルが `j = 1` (終わりのサンプル番号から数えて何番目か) になる。
/// 音符が上げ下げの長さの 2 倍より短いときは、上げと下げの積になる。
///
/// 前の音符の `end` が次の音符の `start` と等しい (接する) ときは、その境界に上げ下げを入れず、
/// 位相も前の音符から続けて、音高だけを変える。
///
/// # Panics
///
/// 音符が `start < end` でない、始まりの順に並んでいない、重なっている、`[0, total_seconds]` の外にあるとき。
pub fn note_sequence(sample_rate: u32, total_seconds: f64, notes: &[SynthNote]) -> Vec<f32> {
    let rate = f64::from(sample_rate);
    let total = (total_seconds * rate).round() as usize;
    let ramp = (NOTE_RAMP_SECONDS * rate).round() as usize;
    let mut out = vec![0.0_f32; total];
    let mut phase = 0.0_f64;
    for (index, note) in notes.iter().enumerate() {
        assert!(
            0.0 <= note.start && note.start < note.end && note.end <= total_seconds,
            "音符は 0 <= start < end <= total_seconds にしてください: {note:?}"
        );
        if index > 0 {
            assert!(
                notes[index - 1].end <= note.start,
                "音符は始まりの順で重ならないようにしてください: {:?} の後に {note:?}",
                notes[index - 1]
            );
        }
        let touches_previous = index > 0 && notes[index - 1].end == note.start;
        let touches_next = index + 1 < notes.len() && notes[index + 1].start == note.end;
        if !touches_previous {
            phase = 0.0;
        }
        let start = (note.start * rate).round() as usize;
        let end = ((note.end * rate).round() as usize).min(total);
        let frequency = frequency_of(note.cents);
        let step = 2.0 * PI * frequency / rate;
        for (up, slot) in out[start..end].iter_mut().enumerate() {
            let down = end - start - up;
            let mut envelope = 1.0;
            if !touches_previous && up < ramp {
                envelope *= 0.5 * (1.0 - (PI * up as f64 / ramp as f64).cos());
            }
            if !touches_next && down <= ramp {
                envelope *= 0.5 * (1.0 - (PI * down as f64 / ramp as f64).cos());
            }
            let sample = harmonic_sample(
                sample_rate,
                frequency,
                NOTE_HARMONICS,
                NOTE_AMPLITUDE * envelope,
                phase,
            );
            *slot = sample as f32;
            phase += step;
        }
    }
    out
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

    #[test]
    fn voice_with_constant_pitch_matches_harmonic() {
        let v = voice(48000, 4800, 8, |_| 6900.0, |_| 0.3);
        let h = harmonic(48000, 440.0, 8, 0.3, 4800);
        assert_eq!(v.len(), 4800);
        for i in 0..4800 {
            assert!((v[i] - h[i]).abs() <= 1e-6, "[{i}]: {} != {}", v[i], h[i]);
        }
        // 非自明な値を持つ (全 0 では通らない)。
        assert!(v.iter().any(|x| x.abs() > 0.3));
    }

    #[test]
    fn voice_follows_the_pitch_and_amplitude_per_sample() {
        // 振幅 0 のサンプルは 0、半分のサンプルは半分の大きさ。
        let full = voice(48000, 480, 4, |_| 7200.0, |_| 0.4);
        let shaped = voice(
            48000,
            480,
            4,
            |_| 7200.0,
            |i| if i < 240 { 0.0 } else { 0.2 },
        );
        assert_eq!(shaped.len(), 480);
        assert!(shaped[..240].iter().all(|x| *x == 0.0));
        for i in 240..480 {
            assert!(
                (shaped[i] - full[i] / 2.0).abs() <= 1e-6,
                "[{i}]: {} != {}",
                shaped[i],
                full[i] / 2.0
            );
        }
        // 音高が 1200 セント上がると基本周波数が 2 倍になり、1 周期の長さが半分になる。
        let octave = voice(48000, 480, 1, |_| 8400.0, |_| 1.0);
        let base = voice(48000, 480, 1, |_| 7200.0, |_| 1.0);
        assert_eq!(octave.len(), 480);
        for i in 0..240 {
            assert!(
                (octave[i] - base[2 * i]).abs() <= 1e-5,
                "[{i}]: {} != {}",
                octave[i],
                base[2 * i]
            );
        }
    }

    #[test]
    fn voice_skips_harmonics_at_or_above_nyquist() {
        // 8000 Hz のナイキスト周波数は 4000 Hz。 1000 Hz の 4 倍音 (4000 Hz) 以上は入れない。
        let cents = 6900.0 + 1200.0 * (1000.0_f64 / 440.0).log2();
        let v = voice(8000, 8, 5, |_| cents, |_| 1.0);
        let h = harmonic(8000, 1000.0, 5, 1.0, 8);
        assert_eq!(v.len(), 8);
        for i in 0..8 {
            assert!((v[i] - h[i]).abs() <= 1e-5, "[{i}]: {} != {}", v[i], h[i]);
        }
    }

    fn assert_close_slice(actual: &[f32], expected: &[f32], tolerance: f32, what: &str) {
        assert_eq!(actual.len(), expected.len(), "{what}: length");
        for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
            assert!((a - e).abs() <= tolerance, "{what}[{i}]: {a} != {e}");
        }
    }

    fn ramp(index: usize) -> f64 {
        0.5 * (1.0 - (PI * index as f64 / 240.0).cos())
    }

    #[test]
    fn note_sequence_is_silent_outside_notes_and_ramps_in_5_ms() {
        let notes = [SynthNote {
            start: 0.10,
            end: 0.50,
            cents: 6900.0,
        }];
        let s = note_sequence(48000, 0.60, &notes);
        assert_eq!(s.len(), 28800);
        // 0.0-0.10 s と 0.50 s 以降は 0。
        assert!(s[..4800].iter().all(|x| *x == 0.0));
        assert!(s[24000..].iter().all(|x| *x == 0.0));
        // 0.10 s (サンプル 4800) から 240 サンプルで余弦の形に上がり、その後は一定の振幅。
        let steady = harmonic(48000, 440.0, 8, 0.3, 19200);
        for j in 0..960 {
            let envelope = if j < 240 { ramp(j) } else { 1.0 };
            let expected = steady[j] * envelope as f32;
            assert!(
                (s[4800 + j] - expected).abs() <= 1e-6,
                "up [{j}]: {} != {expected}",
                s[4800 + j]
            );
        }
        // 終わりの 240 サンプルで下がる。 サンプル 24000 - k (k = 1..=240) の大きさは余弦の形。
        for k in 1..=240_usize {
            let index = 24000 - k;
            let expected = steady[index - 4800] * ramp(k) as f32;
            assert!(
                (s[index] - expected).abs() <= 1e-6,
                "down [{k}]: {} != {expected}",
                s[index]
            );
        }
        // 上がり始めは小さく、上がり終わりは大きい (一定の値のスタブでは通らない)。
        let early = s[4800..4848].iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        let late = s[5000..5040].iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!(early < 0.05, "early = {early}");
        assert!(late > 0.3, "late = {late}");
    }

    #[test]
    fn touching_notes_have_no_ramp_between_them() {
        // 同じ音高で接する 2 つの音符は、1 つの長い音符と同じ (上げ下げも位相の飛びもない)。
        let touching = note_sequence(
            48000,
            0.60,
            &[
                SynthNote {
                    start: 0.10,
                    end: 0.30,
                    cents: 6900.0,
                },
                SynthNote {
                    start: 0.30,
                    end: 0.50,
                    cents: 6900.0,
                },
            ],
        );
        let single = note_sequence(
            48000,
            0.60,
            &[SynthNote {
                start: 0.10,
                end: 0.50,
                cents: 6900.0,
            }],
        );
        assert_close_slice(&touching, &single, 1e-6, "touching");
        // 音高が違っても、境界 (サンプル 14400) のまわりで音量が落ちない。
        let legato = note_sequence(
            48000,
            0.60,
            &[
                SynthNote {
                    start: 0.10,
                    end: 0.30,
                    cents: 6900.0,
                },
                SynthNote {
                    start: 0.30,
                    end: 0.50,
                    cents: 7200.0,
                },
            ],
        );
        assert_eq!(legato.len(), 28800);
        let rms = |window: &[f32]| {
            (window.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / window.len() as f64).sqrt()
        };
        let boundary = rms(&legato[14352..14448]);
        let steady = rms(&legato[9600..9696]);
        assert!(boundary > 0.9 * steady, "{boundary} vs {steady}");
        // 隙間のある 2 つの音符 (0.30 s で終わり 0.31 s で始まる) は、境界で音量が落ちて上がり直す。
        let gap = note_sequence(
            48000,
            0.60,
            &[
                SynthNote {
                    start: 0.10,
                    end: 0.30,
                    cents: 6900.0,
                },
                SynthNote {
                    start: 0.31,
                    end: 0.50,
                    cents: 6900.0,
                },
            ],
        );
        assert_eq!(gap.len(), 28800);
        assert!(gap[14400..14880].iter().all(|x| *x == 0.0));
    }

    #[test]
    fn two_peak_wave_has_the_period_of_the_frequency_without_jitter() {
        let wave = two_peak_wave(48000, 600.0, 0.0, 7, 4800);
        assert_eq!(wave.pcm.len(), 4800);
        assert_eq!(wave.phase.len(), 4800);
        let period = wave.period_from(0);
        assert!(period.is_some(), "1 周期進む");
        assert_close_f64(period.unwrap_or(f64::NAN), 80.0, "600 Hz の周期");
        let wave = two_peak_wave(48000, 440.0, 0.0, 7, 4800);
        let period = wave.period_from(0);
        assert!(period.is_some(), "1 周期進む");
        assert_close_f64(
            period.unwrap_or(f64::NAN),
            109.090_909_090_909_1,
            "440 Hz の周期",
        );
        assert_eq!(wave.phase[0], 0.0);
    }

    #[test]
    fn two_peak_wave_period_from_is_none_when_the_phase_does_not_advance_by_1() {
        let wave = two_peak_wave(48000, 600.0, 0.0, 7, 100);
        // 位相は 100 サンプルで 1.25 進む。 サンプル 30 から 1 進むのは 110 > 99。
        assert!(wave.period_from(0).is_some());
        assert_eq!(wave.period_from(30), None);
    }

    #[test]
    fn two_peak_wave_jitter_keeps_every_period_within_2_percent_and_is_deterministic() {
        let wave = two_peak_wave(48000, 440.0, 0.02, 7, 48000);
        let mean = 48000.0 / 440.0;
        let mut shortest = f64::INFINITY;
        let mut longest = 0.0_f64;
        for start in 0..40000 {
            let period = wave.period_from(start);
            assert!(period.is_some(), "start {start}: 1 周期進む");
            let period = period.unwrap_or(f64::NAN);
            assert!(
                period >= mean * 0.98 - 1e-9 && period <= mean * 1.02 + 1e-9,
                "start {start}: 周期 {period}"
            );
            shortest = shortest.min(period);
            longest = longest.max(period);
        }
        // 揺らぎがある (一定ではない)。
        assert!(longest - shortest > mean * 0.01, "{shortest} {longest}");
        assert_eq!(wave, two_peak_wave(48000, 440.0, 0.02, 7, 48000));
        assert_ne!(wave.pcm, two_peak_wave(48000, 440.0, 0.02, 8, 48000).pcm);
    }

    #[test]
    fn two_peak_wave_has_two_positive_peaks_per_period_that_trade_places() {
        // 100 Hz (周期 480)。 山は位相 0.0 (サンプル 0) と 0.2 (サンプル 96) の中心。 サンプル 0 (t = 0) の高さは 1、
        // サンプル 96 (t = 0.002 秒。 sin(2π·3t) = 0.0376902) の高さは 1 − 0.2·0.0376902。 どちらも 0.5 倍。
        let wave = two_peak_wave(48000, 100.0, 0.0, 7, 4800);
        assert_eq!(wave.pcm.len(), 4800);
        assert_close(wave.pcm[0], 0.5, "位相 0.0 の山の頂点");
        assert_close(wave.pcm[96], 0.496_231, "位相 0.2 の山の頂点");
        assert_close(wave.pcm[48], 0.0, "山の間");
        assert_close(wave.pcm[300], 0.0, "山の外");
        assert!(wave.pcm.iter().all(|sample| *sample >= 0.0));
        // サンプル 3840 (t = 0.08 秒。 sin(2π·3t) = 0.9980267) は周期 8 の始まり。 位相 0.0 の山は 1 + 0.2·0.9980267 の
        // 高さ、位相 0.2 の山 (サンプル 3936。 sin(2π·3t) = 0.9996842) は 1 − 0.2·0.9996842 の高さ。 どちらも 0.5 倍。
        assert_close(wave.pcm[3840], 0.599_802_7, "位相 0.0 の山は高い");
        assert_close(wave.pcm[3936], 0.400_031_6, "位相 0.2 の山は低い");
    }

    #[test]
    #[should_panic(expected = "重ならない")]
    fn note_sequence_rejects_overlapping_notes() {
        let notes = [
            SynthNote {
                start: 0.1,
                end: 0.3,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.2,
                end: 0.4,
                cents: 6900.0,
            },
        ];
        let _ = note_sequence(48000, 0.5, &notes);
    }
}
