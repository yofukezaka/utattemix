//! 発音の強さの曲線の周期。 拍の速さと、8 分音符の位置を求める。

use std::f64::consts::TAU;
use std::ops::Range;

use vox_dsp::{hann, real_magnitudes};

use super::tuning::{
    BEAT_HARMONICS, COARSE_FFT_FACTOR, HALF_RATIO_MIN, HALF_SEARCH_BINS, MAX_BPM, MIN_BPM,
    ONSET_PEAK_MIN, ONSET_PEAK_RATIO, PHASE_GRID_POINTS, REFINE_POINTS, REFINE_TOLERANCE,
    SALIENCE_MIN, SECTION_WINDOW_FRAMES,
};
use crate::OnsetEnvelope;

/// 曲線の範囲に当てはめた拍。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BeatFit {
    /// 拍の速さ (Hz)。
    pub(crate) frequency: f64,
    /// 8 分音符の 1 つの時刻 (秒)。 0 以上、8 分音符の長さ未満。
    pub(crate) eighth_time: f64,
    /// 拍の周期の際立ち (最も高い値 ÷ 中央値)。
    pub(crate) salience: f64,
    /// 8 分音符の位置のそろい方 (0 以上 1 以下)。
    pub(crate) coherence: f64,
    /// 半分の速さの点数 ÷ 拍の速さに選んだビンの点数。
    pub(crate) half_ratio: f64,
}

/// 曲線の `range` (フレームの範囲) に拍を当てはめる。 鳴り始めがないか、周期が際立たなければ `None`。
///
/// 和はすべてフレームの順に 1 スレッドで足す。
pub(crate) fn fit_beat(envelope: &OnsetEnvelope, range: Range<usize>) -> Option<BeatFit> {
    // 無音と、弱い揺れだけの一定の音は判定できない
    if !has_clear_onsets(&envelope.values()[range.clone()]) {
        return None;
    }
    fit_periodicity(envelope, range)
}

/// 区切りの前後の範囲に拍を当てはめる。 `fit_beat` と違い、鳴り始めの割合が範囲全体で足りなくても、範囲の中の
/// どこか 20 秒で足りれば当てはめる (静かな部分が長い側は、拍がはっきりしていても割合が下がるため)。
pub(crate) fn fit_side_beat(envelope: &OnsetEnvelope, range: Range<usize>) -> Option<BeatFit> {
    let values = &envelope.values()[range.clone()];
    if !has_clear_onsets(values) && !has_strong_stretch(values) {
        return None;
    }
    fit_periodicity(envelope, range)
}

/// 鳴り始めの条件を満たした範囲に、拍の周期を当てはめる。 周期が際立たなければ `None`。
fn fit_periodicity(envelope: &OnsetEnvelope, range: Range<usize>) -> Option<BeatFit> {
    let curve = CenteredCurve::new(envelope, range);
    let (coarse, bin_hz, salience, half_ratio) = coarse_frequency(&curve.values)?;
    if salience < SALIENCE_MIN {
        return None;
    }

    let power = |frequency: f64| {
        BEAT_HARMONICS
            .iter()
            .map(|&(multiple, weight)| {
                let (re, im) = curve.transform(multiple as f64 * frequency);
                weight * weight * (re * re + im * im)
            })
            .sum::<f64>()
    };
    let (min_hz, max_hz) = (MIN_BPM / 60.0, MAX_BPM / 60.0);
    let frequency = refine(
        &power,
        (coarse - bin_hz).max(min_hz),
        (coarse + bin_hz).min(max_hz),
        REFINE_TOLERANCE * coarse,
    );

    let (eighth_time, coherence) = curve.eighth_notes(frequency);
    Some(BeatFit {
        frequency,
        eighth_time,
        salience,
        coherence,
        half_ratio,
    })
}

/// 半分の速さのほうが合うとみなせるとき、`fit` を半分の速さに直した当てはめ。 直さないなら `None`。
/// `range` は `fit` を当てはめた範囲。 際立ちと点数の比は、直す前の値のまま。
pub(crate) fn halved(
    envelope: &OnsetEnvelope,
    range: Range<usize>,
    fit: &BeatFit,
) -> Option<BeatFit> {
    if !supports_half(fit.half_ratio, fit.frequency) {
        return None;
    }
    let frequency = fit.frequency / 2.0;
    // 8 分音符の間隔が 2 倍になり、元の位置は新しい 8 分音符の裏に当たりうるので、求め直す
    let (eighth_time, coherence) = CenteredCurve::new(envelope, range).eighth_notes(frequency);
    Some(BeatFit {
        frequency,
        eighth_time,
        coherence,
        ..*fit
    })
}

/// 点数の比が `half_ratio` の、速さ `frequency` (Hz) の当てはめを半分に直すか。 直した BPM が判定する
/// 範囲の下限を下回るなら直さない。
fn supports_half(half_ratio: f64, frequency: f64) -> bool {
    half_ratio >= HALF_RATIO_MIN && 60.0 * (frequency / 2.0) >= MIN_BPM
}

/// 平均を引いた、曲線の範囲。
struct CenteredCurve {
    values: Vec<f64>,
    /// 平均を引く前の値の和。
    sum: f64,
    /// 最初の値の時刻 (秒)。
    start: f64,
}

impl CenteredCurve {
    fn new(envelope: &OnsetEnvelope, range: Range<usize>) -> Self {
        // 曲線の時刻は `time_of` が決める (時刻の補正はその中だけで行う)。
        let start = envelope.time_of(range.start).0;
        let values = &envelope.values()[range];
        let sum: f64 = values.iter().sum();
        let mean = sum / values.len() as f64;
        Self {
            values: values.iter().map(|value| value - mean).collect(),
            sum,
            start,
        }
    }

    /// `Σ e[n]·exp(−2πi·f·t_n)` (窓なし)。 (実部, 虚部)。 `t_n` は `start` から `FRAME_SECONDS` ごと。
    fn transform(&self, frequency: f64) -> (f64, f64) {
        self.values
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (n, value)| {
                let time = self.start + n as f64 * OnsetEnvelope::FRAME_SECONDS;
                let (sin, cos) = (TAU * frequency * time).sin_cos();
                (re + value * cos, im - value * sin)
            })
    }

    /// 拍の速さ `frequency` の (8 分音符の 1 つの時刻, 8 分音符の位置のそろい方)。
    fn eighth_notes(&self, frequency: f64) -> (f64, f64) {
        let eighth_time = eighth_phase(&|harmonic| self.transform(harmonic), frequency);
        let (re, im) = self.transform(2.0 * frequency);
        (eighth_time, (re.hypot(im) / self.sum).min(1.0))
    }
}

/// 値が `ONSET_PEAK_MIN` 以上のフレームが、曲線が 0 でない最初から最後までのフレーム数の
/// `ONSET_PEAK_RATIO` 以上あるか。 前後の無音は数えないが、数えないのは値がちょうど 0 の所だけで、ごく小さい
/// 雑音が残る無音は数える。 すべて 0 なら偽。
fn has_clear_onsets(values: &[f64]) -> bool {
    let sounding = |value: &f64| *value != 0.0;
    let (Some(first), Some(last)) = (
        values.iter().position(sounding),
        values.iter().rposition(sounding),
    ) else {
        return false;
    };
    let strong = values.iter().filter(|&&value| value >= ONSET_PEAK_MIN);
    strong.count() as f64 >= ONSET_PEAK_RATIO * (last - first + 1) as f64
}

/// 値が `ONSET_PEAK_MIN` 以上のフレームが `ONSET_PEAK_RATIO` × `SECTION_WINDOW_FRAMES` 個以上ある、
/// `SECTION_WINDOW_FRAMES` フレームの区間があるか。 割合の分母は、区間の中の無音の長さによらない。
fn has_strong_stretch(values: &[f64]) -> bool {
    let strong: Vec<usize> = values
        .iter()
        .enumerate()
        .filter(|&(_, &value)| value >= ONSET_PEAK_MIN)
        .map(|(frame, _)| frame)
        .collect();
    let needed = (ONSET_PEAK_RATIO * SECTION_WINDOW_FRAMES as f64).ceil() as usize;
    strong
        .windows(needed)
        .any(|run| run[needed - 1] - run[0] < SECTION_WINDOW_FRAMES)
}

/// 曲線の周波数の成分から、拍の速さの粗い値を選ぶ。 (速さ (Hz), FFT のビンの幅 (Hz), 際立ち, 点数の比)。
/// 点数の比は、半分の速さの点数 ÷ 選んだ速さの点数。 半分の速さの点数は、そのビンと前後
/// `HALF_SEARCH_BINS` ビンの点数の最大で、`MIN_BPM` を下回るビンも数える。
/// 範囲にビンがないか、成分がなければ `None`。 同じ値なら遅いほう。
fn coarse_frequency(centered: &[f64]) -> Option<(f64, f64, f64, f64)> {
    let windowed: Vec<f64> = centered
        .iter()
        .zip(hann(centered.len()))
        .map(|(value, weight)| value * weight)
        .collect();
    let fft_len = (COARSE_FFT_FACTOR * centered.len()).next_power_of_two();
    let magnitudes = real_magnitudes(&windowed, fft_len);
    let bin_hz = 1.0 / (OnsetEnvelope::FRAME_SECONDS * fft_len as f64);
    let first = (MIN_BPM / 60.0 / bin_hz).ceil() as usize;
    let last = (MAX_BPM / 60.0 / bin_hz).floor() as usize;
    let score_of = |bin: usize| {
        BEAT_HARMONICS
            .iter()
            .map(|&(multiple, weight)| weight * magnitudes[multiple * bin])
            .sum::<f64>()
    };
    let scores: Vec<f64> = (first..=last).map(score_of).collect();
    let (best, score) = first_maximum(scores.iter().copied())?;
    if score <= 0.0 {
        return None;
    }
    let mut sorted = scores;
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let half = (first + best).div_ceil(2);
    // 短い範囲では、半分のビンが `HALF_SEARCH_BINS` より小さいことがある
    let half_score = (half.saturating_sub(HALF_SEARCH_BINS)..=half + HALF_SEARCH_BINS)
        .map(score_of)
        .fold(0.0, f64::max);
    Some((
        (first + best) as f64 * bin_hz,
        bin_hz,
        score / median,
        half_score / score,
    ))
}

/// 拍の速さ `frequency` の 8 分音符の 1 つの時刻 (0 以上、8 分音符の長さ未満)。
fn eighth_phase(transform: &impl Fn(f64) -> (f64, f64), frequency: f64) -> f64 {
    let harmonics: Vec<(f64, f64, f64, f64)> = BEAT_HARMONICS[1..]
        .iter()
        .map(|&(multiple, weight)| {
            let harmonic = multiple as f64 * frequency;
            let (re, im) = transform(harmonic);
            (harmonic, weight, re, im)
        })
        .collect();
    // `Re[Z·exp(2πi·f·τ)]` の重みつきの和
    let agreement = |time: f64| {
        harmonics
            .iter()
            .map(|&(harmonic, weight, re, im)| {
                let (sin, cos) = (TAU * harmonic * time).sin_cos();
                weight * (re * cos - im * sin)
            })
            .sum::<f64>()
    };
    let eighth = 0.5 / frequency;
    let step = eighth / PHASE_GRID_POINTS as f64;
    let coarse = first_maximum((0..PHASE_GRID_POINTS).map(|i| agreement(i as f64 * step)))
        .map_or(0.0, |(index, _)| index as f64 * step);
    let time = refine(
        &agreement,
        coarse - step,
        coarse + step,
        REFINE_TOLERANCE * eighth,
    )
    .rem_euclid(eighth);
    // 0 よりわずかに小さい値の剰余は、丸めで `eighth` になることがある
    if time < eighth { time } else { 0.0 }
}

/// `low` 以上 `high` 以下で `objective` が最大の点。 `REFINE_POINTS` 点の格子の最大の点の両隣の間に
/// 狭めることを、幅が `tolerance` を下回るまで繰り返す。 同じ値なら小さいほう。
fn refine(objective: &impl Fn(f64) -> f64, mut low: f64, mut high: f64, tolerance: f64) -> f64 {
    loop {
        let step = (high - low) / (REFINE_POINTS - 1) as f64;
        // 端の点は、丸めで範囲を超えないように `high` そのものにする
        let point = |i: usize| {
            if i == REFINE_POINTS - 1 {
                high
            } else {
                low + i as f64 * step
            }
        };
        let best = first_maximum((0..REFINE_POINTS).map(|i| objective(point(i))))
            .map_or(0, |(index, _)| index);
        if high - low < tolerance {
            return point(best);
        }
        (low, high) = (
            point(best.saturating_sub(1)),
            point((best + 1).min(REFINE_POINTS - 1)),
        );
    }
}

/// 最も大きい値の (番号, 値)。 同じ値なら先のもの。 空なら `None`。
pub(super) fn first_maximum(values: impl Iterator<Item = f64>) -> Option<(usize, f64)> {
    values
        .enumerate()
        .reduce(|best, item| if item.1 > best.1 { item } else { best })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 長さ `frames` の曲線。 `offset` から `period` フレームごとの山の高さは、`weights` を順に繰り返す。
    fn pulses(frames: usize, offset: usize, period: usize, weights: &[f64]) -> Vec<f64> {
        let mut values = vec![0.0; frames];
        for (k, frame) in (offset..frames).step_by(period).enumerate() {
            values[frame] = weights[k % weights.len()];
        }
        values
    }

    // 速さの許容差は 1e-4 Hz。 平均を引いた分の漏れで、山の列の正しい速さから少し偏る
    fn fit(values: Vec<f64>, range: Range<usize>) -> BeatFit {
        let found = fit_beat(&OnsetEnvelope::from_values(values), range);
        assert!(found.is_some(), "判定できる");
        found.expect("直前で確かめた")
    }

    /// `time` と、当てはめた 8 分音符の格子の最も近い点との差 (秒)。
    fn off_grid(found: &BeatFit, time: f64) -> f64 {
        let eighth = 0.5 / found.frequency;
        let steps = ((time - found.eighth_time) / eighth).round();
        (time - found.eighth_time - steps * eighth).abs()
    }

    #[test]
    fn the_frequency_and_the_phase_of_a_pulse_train_are_found() {
        // 60 フレーム (0.24 秒) ごとの 8 分音符で 125 BPM。 最初の山は 10 フレーム目 (0.048 秒)
        let found = fit(pulses(7500, 10, 60, &[2.0, 1.0]), 0..7500);
        assert!(
            (found.frequency - 125.0 / 60.0).abs() < 1e-4,
            "{}",
            found.frequency
        );
        // 曲の中央 (フレーム 3730 = 14.928 秒) の山は、格子の上にある
        assert!(off_grid(&found, 14.928) < 1e-4, "{}", found.eighth_time);
        // 8 分音符の 1 つの時刻は、0 秒の側の最初の山 (時刻の補正は 1 回)
        assert!(
            (found.eighth_time - 0.048).abs() < 1e-3,
            "{}",
            found.eighth_time
        );
        assert!(found.coherence > 0.99, "{}", found.coherence);
        assert!(found.salience > 3.0, "{}", found.salience);
    }

    #[test]
    fn the_phase_of_a_later_range_is_measured_from_the_start_of_the_song() {
        // 後ろの半分 (7500 フレームから) だけ、山が 30 フレーム遅い: 40 フレーム目 = 0.168 秒 (周期 0.24 秒)
        let mut values = pulses(15_000, 10, 60, &[2.0, 1.0]);
        values[7500..].copy_from_slice(&pulses(7500, 40, 60, &[2.0, 1.0]));
        let found = fit(values, 7500..15_000);
        assert!(
            (found.frequency - 125.0 / 60.0).abs() < 1e-4,
            "{}",
            found.frequency
        );
        // 範囲の中央 (フレーム 11260 = 45.048 秒) の山は、格子の上にある
        assert!(off_grid(&found, 45.048) < 1e-4, "{}", found.eighth_time);
        assert!(
            (found.eighth_time - 0.168).abs() < 1e-3,
            "{}",
            found.eighth_time
        );
    }

    #[test]
    fn coherence_is_the_share_of_the_onsets_that_agree_with_the_eighth_notes() {
        // 8 分音符に 3、その真ん中に 1: (3 − 1) ÷ (3 + 1) = 0.5
        let found = fit(pulses(7500, 10, 30, &[3.0, 1.0]), 0..7500);
        assert!(
            (found.frequency - 125.0 / 60.0).abs() < 1e-4,
            "{}",
            found.frequency
        );
        assert!((found.coherence - 0.5).abs() < 0.01, "{}", found.coherence);
    }

    #[test]
    fn the_frequency_stays_within_200_bpm() {
        // 200.4 BPM の 8 分音符の山 (37.425 フレームごと。 拍の山は 4、裏の山は 1)
        let mut values = vec![0.0; 7500];
        for k in 0.. {
            let frame = (f64::from(k) * 37.425).round() as usize;
            if frame >= values.len() {
                break;
            }
            values[frame] = if k % 2 == 0 { 4.0 } else { 1.0 };
        }
        let found = fit(values, 0..7500);
        assert!(
            (found.frequency - 200.0 / 60.0).abs() < 1e-6,
            "{}",
            found.frequency
        );
    }

    /// `bpm` の拍の山 (高さ 4) と 8 分の裏の山 (高さ 1) の 30 秒の曲線。 山は幅 (標準偏差) 60 ms。 鋭い山では
    /// 倍音の成分が強く、60 BPM の近くでは 2 倍の速さが選ばれる。
    fn accented(bpm: f64) -> Vec<f64> {
        // 8 分音符の長さ (フレーム)
        let eighth = 60.0 / bpm / 2.0 / 0.004;
        let mut values = vec![0.0_f64; 7500];
        for k in 0.. {
            let center = f64::from(k) * eighth;
            if center >= 7500.0 {
                break;
            }
            let height = if k % 2 == 0 { 4.0 } else { 1.0 };
            for (frame, value) in values.iter_mut().enumerate() {
                let distance = (frame as f64 - center) / 15.0;
                *value += height * (-distance * distance / 2.0).exp();
            }
        }
        values
    }

    #[test]
    fn the_frequency_stays_at_60_bpm_or_above() {
        // 60 の少し上は、そのまま返す
        let found = fit(accented(60.4), 0..7500);
        assert!(
            (found.frequency - 60.4 / 60.0).abs() < 1e-4,
            "{}",
            found.frequency
        );
        // 60 の少し下は、60 にする
        let found = fit(accented(59.8), 0..7500);
        assert!((found.frequency - 1.0).abs() < 1e-6, "{}", found.frequency);
    }

    #[test]
    fn the_half_is_supported_from_a_ratio_of_0_8_and_60_bpm() {
        let below = |value: f64| f64::from_bits(value.to_bits() - 1);
        for (ratio, frequency, expected) in [
            (0.8, 3.0, true),
            (below(0.8), 3.0, false),
            (0.9, 2.0, true), // 120 BPM の半分は 60 ちょうど
            (0.9, below(2.0), false),
        ] {
            assert_eq!(
                supports_half(ratio, frequency),
                expected,
                "{ratio}, {frequency}"
            );
        }
    }

    /// 50 フレーム目から `period` フレームごとに、高さが `weights` を繰り返す山がある 30 秒の曲線への
    /// 当てはめと、それを半分の速さに直した当てはめ。
    ///
    /// 山の高さが 1 つおきに `1 : h` のとき、点数の比は `(2.5 + 0.5h) ÷ (2.5 × (1 + h))` になる (山が鋭く、
    /// 成分の大きさがそろうため)。
    ///
    /// 最初の山は、直す前の 8 分音符の長さ (周期 80 なら 40 フレーム) より後に置く。 直す前の 8 分音符の位置を
    /// 使い続けると、半分に直した後の 8 分音符が山から外れるようにするため。
    fn fit_and_halve(period: usize, weights: &[f64]) -> (BeatFit, Option<BeatFit>) {
        let values = pulses(7500, 50, period, weights);
        let found = fit(values.clone(), 0..7500);
        let halved = halved(&OnsetEnvelope::from_values(values), 0..7500, &found);
        (found, halved)
    }

    #[test]
    fn a_strong_half_replaces_the_speed() {
        // 80 フレーム (0.32 秒) ごとの山は 187.5 BPM。 比は理論の値で 0.84。 FFT のビンの位置で、実際の値は
        // 0.02 近くずれる (0.857)
        let (found, halved) = fit_and_halve(80, &[4.0, 1.0]);
        assert!(
            (found.frequency - 187.5 / 60.0).abs() < 1e-4,
            "{}",
            found.frequency
        );
        assert!(
            (found.half_ratio - 0.84).abs() < 0.02,
            "{}",
            found.half_ratio
        );
        assert!(halved.is_some(), "半分に直す: {found:?}");
        let halved = halved.expect("直前で確かめた");
        assert_eq!(
            halved.frequency.to_bits(),
            (found.frequency / 2.0).to_bits()
        );
        // 山の時刻は、フレーム 50 が 0.208 秒、フレーム 130 が 0.528 秒
        for time in [0.208, 0.528] {
            assert!(off_grid(&halved, time) < 0.002, "{}", halved.eighth_time);
        }
    }

    #[test]
    fn a_weak_half_keeps_the_speed() {
        // 比は理論の値で 0.733。 FFT のビンの位置で、実際の値は 0.02 近くずれる (0.747)
        let (found, halved) = fit_and_halve(80, &[2.0, 1.0]);
        assert!(
            (found.frequency - 187.5 / 60.0).abs() < 1e-4,
            "{}",
            found.frequency
        );
        assert!(
            (found.half_ratio - 0.733).abs() < 0.02,
            "{}",
            found.half_ratio
        );
        assert_eq!(halved, None);
    }

    #[test]
    fn a_half_below_60_bpm_is_not_used() {
        // 124 フレームごとの山は約 120.97 BPM で、半分は約 60.48 BPM
        let (found, halved) = fit_and_halve(124, &[4.0, 1.0]);
        assert!(
            halved.is_some_and(|fit| (60.0 * fit.frequency - 60.48).abs() < 0.05),
            "{found:?} {halved:?}"
        );
        // 126 フレームごとの山は約 119.05 BPM で、半分は 60 に届かない
        let (found, halved) = fit_and_halve(126, &[4.0, 1.0]);
        assert!(found.half_ratio >= 0.8, "{}", found.half_ratio);
        assert_eq!(halved, None);
    }

    #[test]
    fn a_curve_without_any_onset_cannot_be_judged() {
        let envelope = OnsetEnvelope::from_values(vec![0.0; 7500]);
        assert_eq!(fit_beat(&envelope, 0..7500), None);
        assert_eq!(fit_beat(&envelope, 100..100), None);
    }

    #[test]
    fn a_curve_whose_onsets_are_all_weak_cannot_be_judged() {
        // 鳴り始めとみなすのは 0.8 以上の値
        let weak = OnsetEnvelope::from_values(pulses(7500, 10, 60, &[0.79]));
        assert_eq!(fit_beat(&weak, 0..7500), None);
        let found = fit(pulses(7500, 10, 60, &[0.81]), 0..7500);
        assert!(
            (found.frequency - 125.0 / 60.0).abs() < 1e-4,
            "{}",
            found.frequency
        );
    }

    /// 0 でない範囲が 10000 フレームの曲線。 8 分音符の山のうち、先頭の `strong` 個が 10 で、ほかは 0.5。
    fn mostly_weak(strong: usize) -> Vec<f64> {
        let mut values = pulses(10_000, 0, 60, &[0.5]);
        for k in 0..strong {
            values[60 * k] = 10.0;
        }
        values[9999] = 0.5;
        values
    }

    #[test]
    fn strong_frames_must_be_at_least_0_64_percent_of_the_sounding_frames() {
        // 10000 フレームの 0.64% は 64 フレーム
        let few = OnsetEnvelope::from_values(mostly_weak(63));
        assert_eq!(fit_beat(&few, 0..10_000), None);
        let _ = fit(mostly_weak(64), 0..10_000);
    }

    #[test]
    fn the_silence_around_the_sound_is_not_counted_for_the_share_of_strong_frames() {
        // 前後に 50000 フレームの 0 を足しても、割合を測る範囲は 10000 フレームのまま
        let mut values = vec![0.0; 50_000];
        values.extend(mostly_weak(64));
        values.extend(vec![0.0; 50_000]);
        let _ = fit(values, 0..110_000);
    }

    /// 8 分音符の弱い山 (0.5) が続く 20000 フレームの曲線で、`strong` のフレームだけが 10。
    fn weak_with_strong(strong: impl IntoIterator<Item = usize>) -> OnsetEnvelope {
        let mut values = pulses(20_000, 0, 60, &[0.5]);
        for frame in strong {
            values[frame] = 10.0;
        }
        OnsetEnvelope::from_values(values)
    }

    #[test]
    fn a_side_of_a_split_is_judged_by_32_strong_frames_within_5000_frames() {
        // 8 分音符の山 31 個と、`last` フレーム目の 1 個
        let strong = |last: usize| weak_with_strong((0..31).map(|k| 60 * k).chain([last]));
        // 最初の強いフレームは 0 なので、4999 は同じ 5000 フレームの区間に入り、5000 は入らない
        let found = fit_side_beat(&strong(4999), 0..20_000);
        assert!(
            found.is_some_and(|fit| (fit.frequency - 125.0 / 60.0).abs() < 1e-4),
            "{found:?}"
        );
        assert_eq!(fit_side_beat(&strong(5000), 0..20_000), None);
        // 区間が曲線の途中にあっても数える
        let middle = weak_with_strong((0..32).map(|k| 9000 + 60 * k));
        assert!(fit_side_beat(&middle, 0..20_000).is_some());
        // 80 個あっても、240 フレームおきなら 5000 フレームに 21 個
        let spread = weak_with_strong((0..80).map(|k| 240 * k));
        assert_eq!(fit_side_beat(&spread, 0..20_000), None);
        // 曲全体と 20 秒の窓に使う当てはめは、範囲全体に対する割合 (32 / 20000) で退ける
        assert_eq!(fit_beat(&strong(4999), 0..20_000), None);
    }

    #[test]
    fn a_side_of_a_split_with_a_short_onset_after_a_silence_is_not_judged() {
        // 6000 フレームの 0 の後に、強い 10 フレーム、その後は弱い周期的な揺れ
        let mut values = pulses(20_000, 0, 60, &[0.5]);
        values[..6000].fill(0.0);
        for k in 0..10 {
            values[6000 + 60 * k] = 10.0;
        }
        let envelope = OnsetEnvelope::from_values(values);
        assert_eq!(fit_side_beat(&envelope, 0..20_000), None);
    }

    /// 一様な乱数 (0 以上 2 以下) に、60 フレーム (125 BPM の 8 分音符) ごとの山 `height` を足した
    /// 20 秒の曲線。
    fn noisy_pulses(height: f64) -> Vec<f64> {
        let mut values: Vec<f64> = vox_testkit::noise(1, 1.0, 5000)
            .into_iter()
            .map(|x| 2.0 * f64::from(x.abs()))
            .collect();
        for frame in (10..values.len()).step_by(60) {
            values[frame] += height;
        }
        values
    }

    #[test]
    fn a_curve_is_judged_when_its_salience_reaches_4() {
        // 際立ちは、山の高さ 2.9 で約 3.91、3.0 で約 4.03
        let faint = OnsetEnvelope::from_values(noisy_pulses(2.9));
        assert_eq!(fit_beat(&faint, 0..5000), None);
        let found = fit(noisy_pulses(3.0), 0..5000);
        assert!((4.0..4.1).contains(&found.salience), "{}", found.salience);
    }
}
