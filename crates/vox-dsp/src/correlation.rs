//! 区切った相互相関。 長い 2 本の列を一定の長さに区切って FFT し、周波数ごとの強さをそろえてから重ねる。
//!
//! ブロックの番号の差が同じ組のスペクトルの積を足してから 1 回だけ逆変換し、その差に当たるずれの範囲に
//! 足し込む。 列の長さによらず、FFT の長さは一定になる。

use std::ops::Range;

use realfft::{RealFftPlanner, RealToComplex};
use rustfft::num_complex::Complex;

/// 1 ブロックのサンプル数。 f232 の初期値。
const BLOCK_LEN: usize = 1 << 19;
/// FFT の長さ。 ブロックの 2 倍にして、ブロックどうしの相関が折り返さないようにする。
const FFT_LEN: usize = 2 * BLOCK_LEN;
/// 帯域の両端で、余弦でならす幅 (Hz)。 帯域の内側に取る。 f232 の初期値。
const TAPER_HERTZ: f64 = 50.0;
/// ファイルの周波数ごとの強さをならす、前後の幅 (Hz)。 f232 の初期値。
const SMOOTHING_HERTZ: f64 = 25.0;
/// 周波数ごとの強さをそろえるときに、分母に足すファイルの強さの割合。 小さい音の雑音を持ち上げすぎない。
/// f232 の初期値。
const MAGNITUDE_FLOOR: f64 = 0.3;

/// 相互相関に残す帯域。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CorrelationBand {
    pub low_hertz: f64,
    pub high_hertz: f64,
}

/// `whitened_cross_correlation` の結果。
#[derive(Debug, Clone, PartialEq)]
pub struct CrossCorrelation {
    values: Vec<f32>,
    first_lag: i64,
}

impl CrossCorrelation {
    /// ずれの小さい順の相関の値。
    #[must_use]
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// `values()[index]` のずれ。
    #[must_use]
    pub fn lag_of(&self, index: usize) -> i64 {
        self.first_lag + index as i64
    }
}

/// `reference` と `other` の、周波数ごとの強さをそろえた相互相関を求める。
///
/// ずれ `L` は `reference[n + L]` と `other[n]` を重ねる向き (`other` が `reference` の `L` サンプル目から
/// 始まる)。 ずれの範囲は `-(other.len() - 1)` から `reference.len() - 1` のすべて。 残すのは `band` の
/// 帯域だけで、両端の 50 Hz は余弦でならす。 どちらかが空か、すべて 0 なら、値はすべて 0。
///
/// サンプルはすべて有限でなければならない。
///
/// `keep_going` には済んだ割合 (減らない。 最後は 1.0) を渡し、`false` が返ったら `None` を返す。
pub fn whitened_cross_correlation(
    reference: &[f32],
    other: &[f32],
    sample_rate: u32,
    band: CorrelationBand,
    keep_going: &mut dyn FnMut(f64) -> bool,
) -> Option<CrossCorrelation> {
    let mut result = CrossCorrelation {
        values: vec![0.0; (reference.len() + other.len()).saturating_sub(1)],
        first_lag: 1 - other.len() as i64,
    };
    if reference.is_empty() || other.is_empty() {
        return keep_going(1.0).then_some(result);
    }

    let reference_blocks = reference.len().div_ceil(BLOCK_LEN);
    let other_blocks = other.len().div_ceil(BLOCK_LEN);
    // ブロックの FFT が 1 つと、ブロックの番号の差 1 つを、それぞれ 1 歩と数える
    let steps = 2 * (reference_blocks + other_blocks) - 1;
    let mut done = 0;
    let mut step = || {
        done += 1;
        keep_going(done as f64 / steps as f64)
    };

    let bin_hertz = f64::from(sample_rate) / FFT_LEN as f64;
    let weights: Vec<f32> = (0..=FFT_LEN / 2)
        .map(|bin| band_weight(bin as f64 * bin_hertz, band))
        .collect();
    // 帯域の外は積が 0 になるので、スペクトルは帯域のビンだけを持つ
    let start = weights.iter().position(|&w| w > 0.0).unwrap_or(0);
    let end = weights
        .iter()
        .rposition(|&w| w > 0.0)
        .map_or(0, |bin| bin + 1);
    let kept = start..end;
    let half_width = (SMOOTHING_HERTZ / bin_hertz) as usize;

    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(FFT_LEN);
    let inverse = planner.plan_fft_inverse(FFT_LEN);
    let reference_spectra = whitened_spectra(
        reference,
        forward.as_ref(),
        kept.clone(),
        half_width,
        &mut step,
    )?;
    let other_spectra =
        whitened_spectra(other, forward.as_ref(), kept.clone(), half_width, &mut step)?;

    let mut spectrum = inverse.make_input_vec();
    let mut correlation = inverse.make_output_vec();
    let mut scratch = inverse.make_scratch_vec();
    let mut sum = vec![Complex::new(0.0_f32, 0.0); kept.len()];
    let last_lag = reference.len() as i64 - 1;
    // realfft の逆変換は 1/FFT_LEN を掛けない
    let scale = 1.0 / FFT_LEN as f32;
    for difference in 1 - other_blocks as i64..reference_blocks as i64 {
        sum.fill(Complex::new(0.0, 0.0));
        for (other_block, other_spectrum) in other_spectra.iter().enumerate() {
            let Some(reference_spectrum) = usize::try_from(other_block as i64 + difference)
                .ok()
                .and_then(|block| reference_spectra.get(block))
            else {
                continue;
            };
            for ((sum, r), o) in sum.iter_mut().zip(reference_spectrum).zip(other_spectrum) {
                *sum += r * o.conj();
            }
        }
        spectrum.fill(Complex::new(0.0, 0.0));
        for ((slot, value), weight) in spectrum[kept.clone()]
            .iter_mut()
            .zip(&sum)
            .zip(&weights[kept.clone()])
        {
            *slot = value * *weight;
        }
        inverse
            .process_with_scratch(&mut spectrum, &mut correlation, &mut scratch)
            .expect("FFT buffers are planned and samples are finite");

        // この差の組が受け持つずれは、offset の前後 BLOCK_LEN 未満
        let offset = difference * BLOCK_LEN as i64;
        let reach = BLOCK_LEN as i64 - 1;
        let low = (-reach).max(result.first_lag - offset);
        let high = reach.min(last_lag - offset);
        for lag in low..=high {
            let index = (offset + lag - result.first_lag) as usize;
            // 負のずれは、逆変換の結果の後ろ側にある
            result.values[index] += correlation[lag.rem_euclid(FFT_LEN as i64) as usize] * scale;
        }
        if !step() {
            return None;
        }
    }
    Some(result)
}

/// 周波数 `hertz` に掛ける重み。 帯域の外は 0、両端の `TAPER_HERTZ` は余弦で 0 から 1 にする。
fn band_weight(hertz: f64, band: CorrelationBand) -> f32 {
    let inside = (hertz - band.low_hertz).min(band.high_hertz - hertz);
    if inside <= 0.0 {
        0.0
    } else if inside >= TAPER_HERTZ {
        1.0
    } else {
        (0.5 - 0.5 * (std::f64::consts::PI * inside / TAPER_HERTZ).cos()) as f32
    }
}

/// `signal` をブロックに分けて FFT し、周波数ごとの強さをそろえたスペクトルの `kept` のビンを返す。
///
/// ブロックのスペクトル `X` を `|X| + MAGNITUDE_FLOOR * M` で割る。 `M` は全ブロックの二乗平均の平方根を
/// 前後 `half_width` ビンでならしたもの。 分母が 0 のビンは 0。
fn whitened_spectra(
    signal: &[f32],
    forward: &dyn RealToComplex<f32>,
    kept: Range<usize>,
    half_width: usize,
    step: &mut dyn FnMut() -> bool,
) -> Option<Vec<Vec<Complex<f32>>>> {
    let mut input = forward.make_input_vec();
    let mut output = forward.make_output_vec();
    let mut scratch = forward.make_scratch_vec();
    let mut power = vec![0.0_f64; output.len()];
    let mut spectra = Vec::new();
    for block in signal.chunks(BLOCK_LEN) {
        input.fill(0.0);
        input[..block.len()].copy_from_slice(block);
        forward
            .process_with_scratch(&mut input, &mut output, &mut scratch)
            .expect("FFT buffers are planned");
        for (power, bin) in power.iter_mut().zip(&output) {
            *power += f64::from(bin.re).powi(2) + f64::from(bin.im).powi(2);
        }
        spectra.push(output[kept.clone()].to_vec());
        if !step() {
            return None;
        }
    }

    // ならすのは累積和で行う。 cumulative[k] は、ビン 0..k の二乗平均の平方根の和
    let mut cumulative = Vec::with_capacity(power.len() + 1);
    cumulative.push(0.0);
    let mut total = 0.0;
    for &power in &power {
        total += (power / spectra.len() as f64).sqrt();
        cumulative.push(total);
    }
    let floors: Vec<f32> = kept
        .map(|bin| {
            let low = bin.saturating_sub(half_width);
            let high = bin.saturating_add(half_width + 1).min(power.len());
            let mean = (cumulative[high] - cumulative[low]) / (high - low) as f64;
            (MAGNITUDE_FLOOR * mean.max(0.0)) as f32
        })
        .collect();
    for spectrum in &mut spectra {
        for (bin, &floor) in spectrum.iter_mut().zip(&floors) {
            let denominator = bin.norm() + floor;
            *bin = if denominator > 0.0 {
                *bin / denominator
            } else {
                Complex::new(0.0, 0.0)
            };
        }
    }
    Some(spectra)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_testkit::{noise, pulse_train, sine};

    /// テストで使うサンプルレート。
    const RATE: u32 = 12_000;
    /// 1 ブロックのサンプル数 (2^19)。
    const BLOCK: usize = 524_288;

    fn correlate_in(
        reference: &[f32],
        other: &[f32],
        low_hertz: f64,
        high_hertz: f64,
    ) -> CrossCorrelation {
        let band = CorrelationBand {
            low_hertz,
            high_hertz,
        };
        let result = whitened_cross_correlation(reference, other, RATE, band, &mut |_| true);
        assert!(result.is_some(), "止めていないので結果がある");
        result.unwrap()
    }

    fn correlate(reference: &[f32], other: &[f32]) -> CrossCorrelation {
        correlate_in(reference, other, 200.0, 4000.0)
    }

    /// 長さ `len` の無音の、`at` サンプル目から `signal` を置いた列。
    fn placed(signal: &[f32], at: usize, len: usize) -> Vec<f32> {
        let mut out = vec![0.0; len];
        out[at..at + signal.len()].copy_from_slice(signal);
        out
    }

    /// 絶対値が最大のずれと、その値。
    fn peak(correlation: &CrossCorrelation) -> (i64, f32) {
        let mut best = (0, 0.0_f32);
        for (index, &value) in correlation.values().iter().enumerate() {
            if value.abs() > best.1.abs() {
                best = (correlation.lag_of(index), value);
            }
        }
        best
    }

    /// ずれ `lag` の値。
    fn value_at(correlation: &CrossCorrelation, lag: i64) -> f32 {
        let index = usize::try_from(lag - correlation.lag_of(0)).unwrap_or(usize::MAX);
        let value = correlation.values().get(index);
        assert!(value.is_some(), "ずれ {lag} が範囲にある");
        value.copied().unwrap_or_default()
    }

    #[test]
    fn a_shifted_copy_peaks_at_its_lag() {
        let other = noise(1, 0.5, 12_000);
        let reference = placed(&other, 3000, 20_000);
        assert_eq!(peak(&correlate(&reference, &other)).0, 3000);
    }

    #[test]
    fn a_copy_that_starts_before_the_reference_peaks_at_a_negative_lag() {
        let other = noise(1, 0.5, 12_000);
        let reference = other[5000..].to_vec();
        assert_eq!(peak(&correlate(&reference, &other)).0, -5000);
    }

    #[test]
    fn a_lag_beyond_one_block_is_found() {
        let other = noise(1, 0.5, 12_000);
        let reference = placed(&other, 1_200_000, 1_300_000);
        assert_eq!(peak(&correlate(&reference, &other)).0, 1_200_000);
    }

    #[test]
    fn a_negative_lag_beyond_one_block_is_found() {
        let other = noise(1, 0.5, 1_300_000);
        let reference = other[1_200_000..].to_vec();
        assert_eq!(peak(&correlate(&reference, &other)).0, -1_200_000);
    }

    #[test]
    fn a_long_other_spanning_blocks_adds_up_at_one_lag() {
        let other = noise(1, 0.5, 700_000);
        let reference = placed(&other, 30_000, 800_000);
        assert_eq!(peak(&correlate(&reference, &other)).0, 30_000);
    }

    #[test]
    fn pairs_with_the_same_block_difference_are_summed() {
        // ブロック 0 どうしと 1 どうしは差が同じ。 後半の符号を逆にすると、ずれ 0 で打ち消し合う
        let other = noise(1, 0.5, 2 * BLOCK);
        let mut reference = other.clone();
        let full = value_at(&correlate(&reference, &other), 0);
        for sample in &mut reference[BLOCK..] {
            *sample = -*sample;
        }
        let cancelled = value_at(&correlate(&reference, &other), 0);
        assert!(full > 0.0, "{full}");
        assert!(cancelled.abs() < 0.1 * full, "{cancelled} / {full}");
    }

    #[test]
    fn different_block_differences_add_up_at_one_lag() {
        // other の前半は reference のブロック 0 に、後半はブロック 1 に当たる (ブロックの番号の差は 0 と 1)
        let other = noise(1, 0.5, BLOCK);
        let lag = 262_144;
        let mut reference = placed(&other, lag, lag + BLOCK);
        let full = value_at(&correlate(&reference, &other), 262_144);
        for sample in &mut reference[BLOCK..] {
            *sample = -*sample;
        }
        let cancelled = value_at(&correlate(&reference, &other), 262_144);
        assert!(full > 0.0, "{full}");
        assert!(cancelled.abs() < 0.1 * full, "{cancelled} / {full}");
    }

    #[test]
    fn an_inverted_copy_has_a_negative_peak() {
        let other = noise(1, 0.5, 12_000);
        let inverted: Vec<f32> = other.iter().map(|&sample| -sample).collect();
        let reference = placed(&inverted, 3000, 20_000);
        let (lag, value) = peak(&correlate(&reference, &other));
        assert_eq!(lag, 3000);
        assert!(value < 0.0, "{value}");
    }

    #[test]
    fn sound_outside_the_band_does_not_move_the_peak() {
        let other = noise(1, 0.5, 12_000);
        let mut reference = placed(&other, 3000, 20_000);
        for (sample, hum) in reference.iter_mut().zip(sine(RATE, 100.0, 10.0, 20_000)) {
            *sample += hum;
        }
        assert_eq!(peak(&correlate(&reference, &other)).0, 3000);
    }

    #[test]
    fn the_band_weight_rises_and_falls_inside_the_band() {
        let band = CorrelationBand {
            low_hertz: 200.0,
            high_hertz: 4000.0,
        };
        for (hertz, expected) in [
            (199.9, 0.0),
            (200.0, 0.0),
            // (1 - cos(π / 4)) / 2
            (212.5, 0.146_446_6),
            (225.0, 0.5),
            (250.0, 1.0),
            (3950.0, 1.0),
            (4000.0, 0.0),
            (4000.1, 0.0),
        ] {
            let weight = band_weight(hertz, band);
            assert!(
                (weight - expected).abs() < 1e-6,
                "{hertz} Hz: {weight} != {expected}"
            );
        }
    }

    #[test]
    fn the_band_edges_are_tapered_by_a_cosine() {
        // 両端 50 Hz を余弦でならすと、実質の幅は 100 Hz の帯域で 50 Hz、200 Hz の帯域で 150 Hz になる
        let signal = noise(1, 0.5, 500_000);
        let narrow = value_at(&correlate_in(&signal, &signal, 1000.0, 1100.0), 0);
        let wide = value_at(&correlate_in(&signal, &signal, 1000.0, 1200.0), 0);
        let ratio = wide / narrow;
        assert!((2.8..3.2).contains(&ratio), "{wide} / {narrow}");
    }

    #[test]
    fn the_level_of_a_file_does_not_change_the_values() {
        let other = noise(1, 0.5, 12_000);
        let faint: Vec<f32> = other.iter().map(|&sample| sample * 0.01).collect();
        let reference = placed(&other, 3000, 20_000);
        let loud = value_at(&correlate(&reference, &other), 3000);
        let quiet = value_at(&correlate(&reference, &faint), 3000);
        let ratio = quiet / loud;
        assert!((0.99..1.01).contains(&ratio), "{quiet} / {loud}");
    }

    #[test]
    fn a_faint_block_is_not_raised_to_the_level_of_the_file() {
        // 1 ブロック目は大きい別の音。 2 ブロック目の写しを 1/1000 にしたら、相関の値も小さいまま
        let other = noise(1, 0.5, 12_000);
        let mut reference = noise(2, 0.5, BLOCK);
        reference.resize(BLOCK + 20_000, 0.0);
        reference[BLOCK + 1000..BLOCK + 13_000].copy_from_slice(&other);
        let loud = value_at(&correlate(&reference, &other), 525_288);
        for sample in &mut reference[BLOCK..] {
            *sample *= 0.001;
        }
        let faint = value_at(&correlate(&reference, &other), 525_288);
        assert!(loud > 0.0, "{loud}");
        assert!(faint.abs() < 0.05 * loud, "{faint} / {loud}");
    }

    #[test]
    fn a_faint_sound_between_strong_lines_is_not_raised() {
        // 40 Hz おきの強い線 (周期 300 のパルス列) の間の小さい音は、前後 25 Hz でならした強さと比べて
        // 小さいので、持ち上がらない。 ならさないと、ビンごとの自分の強さで割って線と同じ大きさになる
        let other = noise(1, 0.5, 12_000);
        let faint: Vec<f32> = other.iter().map(|&sample| sample * 0.001).collect();
        let mut reference = placed(&faint, 3000, 20_000);
        let alone = value_at(&correlate(&reference, &other), 3000);
        // 両端の切れ目が線の間に漏れないように、パルス列は余弦の山の形で立ち上げて下げる
        let envelope = crate::hann(20_000);
        let pulses = pulse_train(300, 1.0, 20_000);
        for ((sample, pulse), gain) in reference.iter_mut().zip(pulses).zip(envelope) {
            *sample += pulse * gain as f32;
        }
        let between = value_at(&correlate(&reference, &other), 3000);
        assert!(alone > 0.0, "{alone}");
        assert!(between.abs() < 0.3 * alone, "{between} / {alone}");
    }

    #[test]
    fn values_cover_every_lag_once() {
        let correlation = correlate(&noise(1, 0.5, 5), &noise(2, 0.5, 3));
        assert_eq!(correlation.values().len(), 7);
        assert_eq!(correlation.lag_of(0), -2);
        assert_eq!(correlation.lag_of(6), 4);
    }

    #[test]
    fn empty_or_silent_input_is_all_zero() {
        let sound = noise(1, 0.5, 100);
        let silent = vec![0.0; 100];
        for (reference, other, len) in [
            (&[][..], &sound[..], 99),
            (&sound[..], &[][..], 99),
            (&[][..], &[][..], 0),
            (&silent[..], &sound[..], 199),
            (&sound[..], &silent[..], 199),
            (&silent[..], &silent[..], 199),
        ] {
            let correlation = correlate(reference, other);
            assert_eq!(correlation.values().len(), len);
            assert!(correlation.values().iter().all(|&value| value == 0.0));
        }
    }

    #[test]
    fn progress_does_not_decrease_and_stopping_returns_none() {
        let reference = noise(1, 0.5, BLOCK + 100);
        let other = noise(2, 0.5, 100);
        let band = CorrelationBand {
            low_hertz: 200.0,
            high_hertz: 4000.0,
        };

        let mut reports = Vec::new();
        let finished = whitened_cross_correlation(&reference, &other, RATE, band, &mut |done| {
            reports.push(done);
            true
        });
        assert!(finished.is_some());
        assert!(reports.len() >= 3, "{reports:?}");
        assert!(
            reports.windows(2).all(|pair| pair[0] <= pair[1]),
            "{reports:?}"
        );
        assert!(
            reports.iter().all(|done| (0.0..=1.0).contains(done)),
            "{reports:?}"
        );
        assert_eq!(reports.last(), Some(&1.0));

        // どの呼び出しで止めても None で、その後は呼ばない
        for stop_at in 1..=reports.len() {
            let mut calls = 0;
            let stopped = whitened_cross_correlation(&reference, &other, RATE, band, &mut |_| {
                calls += 1;
                calls < stop_at
            });
            assert_eq!(stopped, None);
            assert_eq!(calls, stop_at);
        }

        // 空の入力でも進み具合は 1.0 で終わり、止められる
        let mut reports = Vec::new();
        let empty = whitened_cross_correlation(&[], &other, RATE, band, &mut |done| {
            reports.push(done);
            true
        });
        assert!(empty.is_some());
        assert_eq!(reports, vec![1.0]);
        assert_eq!(
            whitened_cross_correlation(&[], &other, RATE, band, &mut |_| false),
            None
        );
    }
}
