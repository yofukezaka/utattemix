//! フォルマントを持つ母音の合成信号。 スペクトル包絡が既知なので、音質の回帰テストの正解になる。

use crate::signal::frequency_of;
use std::f64::consts::PI;

/// `formant_voice` の結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormantVoice {
    /// モノラルのサンプル。
    pub samples: Vec<f32>,
    /// 基本の位相が 2π の倍数を越えたサンプルの位置 (ピッチマークの正解)。
    pub cycle_starts: Vec<usize>,
}

/// 母音の 3 つのフォルマント (中心の周波数 Hz、帯域 Hz)。
const FORMANTS: [(f64, f64); 3] = [(700.0, 130.0), (1220.0, 70.0), (2600.0, 160.0)];
/// 倍音を入れる上限 (ナイキスト周波数に対する比)。
const NYQUIST_LIMIT: f64 = 0.9;
/// 信号全体の最大の絶対値。
const PEAK: f64 = 0.3;

/// 3 つの 2 極の共振の振幅応答の積 `Π F^2 / sqrt((F^2 − f^2)^2 + (B f)^2)`。
fn formant_amplitude(frequency: f64) -> f64 {
    FORMANTS.iter().fold(1.0, |product, (center, bandwidth)| {
        let square = center * center;
        product * square
            / ((square - frequency * frequency).powi(2) + (bandwidth * frequency).powi(2)).sqrt()
    })
}

/// 母音のスペクトル包絡 (dB)。
///
/// 3 つの 2 極の共振 (F1 = 700 Hz・帯域 130 Hz、F2 = 1220 Hz・帯域 70 Hz、F3 = 2600 Hz・帯域 160 Hz) の
/// 振幅応答 `F^2 / sqrt((F^2 − f^2)^2 + (B f)^2)` の積の dB。
pub fn formant_envelope_db(frequency: f64) -> f64 {
    20.0 * formant_amplitude(frequency).log10()
}

/// フォルマントを持つ母音。
///
/// サンプル i の基本周波数は `pitch_cents(i)` の周波数 (セントは MIDI ノート番号 × 100)、位相は基本周波数を
/// サンプルごとに足し合わせる (`voice` と同じ前進の足し方。 サンプル 0 の位相は 0)。 ナイキスト周波数の 0.9 倍
/// 以下の各倍音 k を、振幅 `amplitude(i) × 10^(formant_envelope_db(k × 基本周波数) / 20)`、位相は基本周波数の
/// 位相の k 倍の正弦波で足す。 全体は最大の絶対値が 0.3 になるように 1 つの係数で定数倍する
/// (時刻によらない係数なので、包絡の形は変わらない。 `amplitude` が常に 0 なら無音)。
///
/// `cycle_starts` は、基本の位相が 2π の倍数を越えたサンプル (サンプル 0 を含む)。 テストが与える
/// ピッチマークの正解である。
pub fn formant_voice(
    sample_rate: u32,
    frames: usize,
    pitch_cents: impl Fn(usize) -> f64,
    amplitude: impl Fn(usize) -> f64,
) -> FormantVoice {
    let rate = f64::from(sample_rate);
    let limit = NYQUIST_LIMIT * rate / 2.0;
    let mut phase = 0.0_f64;
    let mut cycles = 0.0_f64;
    let mut cycle_starts = Vec::new();
    let mut raw = Vec::with_capacity(frames);
    for i in 0..frames {
        let frequency = frequency_of(pitch_cents(i));
        let turns = (phase / (2.0 * PI)).floor();
        if i == 0 || turns > cycles {
            cycle_starts.push(i);
        }
        cycles = turns;
        let gain = amplitude(i);
        let mut sum = 0.0_f64;
        let mut k = 1.0_f64;
        while k * frequency <= limit {
            sum += gain * formant_amplitude(k * frequency) * (k * phase).sin();
            k += 1.0;
        }
        raw.push(sum);
        phase += 2.0 * PI * frequency / rate;
    }
    let largest = raw.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let scale = if largest > 0.0 { PEAK / largest } else { 0.0 };
    FormantVoice {
        samples: raw.iter().map(|x| (x * scale) as f32).collect(),
        cycle_starts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// 周波数 (Hz) の音高 (セント。 MIDI ノート番号 × 100)。
    fn cents_of(frequency: f64) -> f64 {
        6900.0 + 1200.0 * (frequency / 440.0).log2()
    }

    /// `samples` の周波数 `frequency` の成分の振幅 (サンプル数が周期の整数倍のとき正確)。
    fn component(samples: &[f32], sample_rate: u32, frequency: f64) -> f64 {
        let (mut re, mut im) = (0.0_f64, 0.0_f64);
        for (i, x) in samples.iter().enumerate() {
            let angle = 2.0 * PI * frequency * i as f64 / f64::from(sample_rate);
            re += f64::from(*x) * angle.cos();
            im -= f64::from(*x) * angle.sin();
        }
        2.0 * (re * re + im * im).sqrt() / samples.len() as f64
    }

    #[test]
    fn the_envelope_peaks_at_the_three_formants() {
        for formant in [700.0, 1220.0, 2600.0] {
            let at = formant_envelope_db(formant);
            for other in [
                formant - 100.0,
                formant - 50.0,
                formant + 50.0,
                formant + 100.0,
            ] {
                assert!(
                    at > formant_envelope_db(other),
                    "{formant} Hz ({at}) <= {other} Hz ({})",
                    formant_envelope_db(other)
                );
            }
        }
    }

    #[test]
    fn the_envelope_has_known_values() {
        for (frequency, expected) in [
            (100.0, 0.2472),
            (700.0, 18.7331),
            (1220.0, 20.6890),
            (2600.0, -8.9266),
            (4000.0, -52.5300),
        ] {
            let actual = formant_envelope_db(frequency);
            assert!(
                (actual - expected).abs() < 1e-3,
                "{frequency} Hz: {actual} != {expected}"
            );
        }
    }

    #[test]
    fn cycle_starts_of_a_constant_200_hz_are_240_apart() {
        let cents = cents_of(200.0);
        let voice = formant_voice(48000, 4800, |_| cents, |_| 1.0);
        assert_eq!(voice.samples.len(), 4800);
        assert_eq!(voice.cycle_starts.len(), 20, "{:?}", voice.cycle_starts);
        assert_eq!(voice.cycle_starts[0], 0);
        for pair in voice.cycle_starts.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((239..=241).contains(&gap), "gap {gap}");
        }
    }

    #[test]
    fn the_peak_is_normalized_to_0_3() {
        let cents = cents_of(200.0);
        let voice = formant_voice(48000, 4800, |_| cents, |_| 1.0);
        let peak = voice.samples.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!((peak - 0.3).abs() < 1e-6, "peak = {peak}");
        // 振幅を後半だけ半分にすれば、全体の最大は変わらず、後半の最大は半分
        let shaped = formant_voice(48000, 4800, |_| cents, |i| if i < 2400 { 1.0 } else { 0.5 });
        let whole = shaped.samples.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        let second = shaped.samples[2400..]
            .iter()
            .fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!((whole - 0.3).abs() < 1e-6, "whole = {whole}");
        assert!((second - 0.15).abs() < 1e-3, "second = {second}");
    }

    #[test]
    fn harmonics_follow_the_envelope() {
        let cents = cents_of(200.0);
        let voice = formant_voice(48000, 4800, |_| cents, |_| 1.0);
        let level = |k: f64| 20.0 * component(&voice.samples, 48000, 200.0 * k).log10();
        for (low, high) in [(3.0, 6.0), (1.0, 12.0), (6.0, 13.0)] {
            let measured = level(low) - level(high);
            let expected = formant_envelope_db(200.0 * low) - formant_envelope_db(200.0 * high);
            assert!(
                (measured - expected).abs() < 0.05,
                "{low} / {high}: {measured} != {expected}"
            );
        }
    }

    #[test]
    fn harmonics_above_0_9_of_nyquist_are_left_out() {
        // 8000 Hz のナイキスト周波数の 0.9 倍は 3600 Hz。 1000 Hz の 3 倍音 (3000 Hz) まで入る
        let cents = cents_of(1000.0);
        let voice = formant_voice(8000, 80, |_| cents, |_| 1.0);
        assert_eq!(voice.samples.len(), 80);
        assert!(component(&voice.samples, 8000, 3000.0) > 0.001);
        assert!(component(&voice.samples, 8000, 4000.0) < 1e-6);
        let measured = 20.0
            * (component(&voice.samples, 8000, 3000.0) / component(&voice.samples, 8000, 2000.0))
                .log10();
        let expected = formant_envelope_db(3000.0) - formant_envelope_db(2000.0);
        assert!(
            (measured - expected).abs() < 0.05,
            "{measured} != {expected}"
        );
    }

    #[test]
    fn a_zero_amplitude_gives_silence() {
        let voice = formant_voice(48000, 480, |_| 6900.0, |_| 0.0);
        assert_eq!(voice.samples.len(), 480);
        assert!(voice.samples.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn vibrato_cycle_starts_follow_the_accumulated_phase() {
        let center = cents_of(220.0);
        let voice = formant_voice(
            48000,
            48000,
            |i| center + 50.0 * (2.0 * PI * 5.5 * i as f64 / 48000.0).sin(),
            |_| 1.0,
        );
        // 1 秒で約 220 周期。 間隔は 1 周期 (約 218 サンプル) ± ビブラートの分
        assert!(
            (219..=221).contains(&voice.cycle_starts.len()),
            "{}",
            voice.cycle_starts.len()
        );
        for pair in voice.cycle_starts.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((205..=232).contains(&gap), "gap {gap}");
        }
    }
}
