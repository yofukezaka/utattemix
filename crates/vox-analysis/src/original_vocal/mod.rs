//! 頭合わせ。 別に用意したボーカルが原曲のどこに当たるかを、相互相関で求める。
//!
//! 原曲の声が加工されていると、一番高い山がはっきりしない。 そのときは、低い帯域と高い帯域の二乗和が
//! 同じ位置を指すことを確かめ、区間ごとの包絡のずれの中央値を位置にする。

mod energy;
mod envelope;

use vox_dsp::{CorrelationBand, CrossCorrelation, whitened_cross_correlation};
use vox_model::{SAMPLE_RATE_RANGE, Seconds};

use crate::AnalysisProgress;
use crate::karaoke::{KARAOKE_SAMPLE_RATE, resample_karaoke, resample_to};
use crate::progress::{OverallProgress, StageProgress};
use crate::stats::median;
use energy::{EnergyPeaks, high_band_energies, low_band_energies};
use envelope::{band_envelope, section_lags};

/// どちらかの音がこの秒数に満たなければ「合わない」とする。 f232 の初期値。
const MIN_SECONDS: u64 = 5;
/// 相互相関に残す、声の帯域。 f232 の初期値。
const VOICE_BAND: CorrelationBand = CorrelationBand {
    low_hertz: 200.0,
    high_hertz: 4000.0,
};
/// 2 番目の山は、一番高い山からこのサンプル数 (12 kHz で 20 ms) 以上離れた値とする。 f232 の初期値。
const SECOND_PEAK_DISTANCE_SAMPLES: usize = 240;
/// 一番高い山が 2 番目の山のこの倍数に満たなければ「合わない」とする。 f232 の初期値。
const CLEAR_PEAK_RATIO: f64 = 1.5;
/// 低い帯域の一番大きい二乗和が、2 番目の和のこの倍数に満たなければ「合わない」とする。 f252 の初期値。
const LOW_BAND_CLEAR_RATIO: f64 = 1.8;
/// 2 つの帯域のずれを 96 kHz にそろえた差が、この値 (150 ms) 未満なら同じ位置とする。 f252 の初期値。
const BANDS_AGREE_LIMIT: i64 = 14_400;
/// 使える区間がこの数に満たなければ「合わない」とする。 f252 の初期値。
const MIN_SECTIONS: usize = 5;
/// 高い帯域を比べる音のサンプルレート。 元の音がこれに満たなければ、区間ごとの包絡の計算を試さない。 f252 の初期値。
const HIGH_BAND_SAMPLE_RATE: u32 = 32_000;
/// 高い帯域の相互相関に残す帯域。 f252 の初期値。
const HIGH_BAND: CorrelationBand = CorrelationBand {
    low_hertz: 5000.0,
    high_hertz: 15_900.0,
};
/// 進捗の重み。 値はそれぞれの段の終わりで、区間ごとのずれは 1.0 まで。 波形の山で決まれば 1.0 へ飛ぶ。
const RESAMPLE_END: f64 = 0.10;
const CORRELATION_END: f64 = 0.20;
const HIGH_RESAMPLE_END: f64 = 0.50;
const HIGH_CORRELATION_END: f64 = 0.80;
const ENVELOPE_END: f64 = 0.95;

/// 頭合わせの結果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VocalPlacement {
    /// 合った。 値は「ボーカルの開始位置 − 組の開始位置」の秒。
    Placed(Seconds),
    /// 合わない (理由は `VocalMismatch`)。 誤りではない。
    NotPlaced,
}

/// 合ったときの計算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementMethod {
    /// 波形の相互相関の一番高い山。
    Waveform,
    /// 区間ごとの包絡のずれの中央値。
    Sections,
}

/// 「合わない」の理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VocalMismatch {
    /// 音が短いか無音。
    TooShortOrSilent,
    /// どちらかの音のサンプルレートが 32000 Hz に満たず、高い帯域を比べられない。
    LowSampleRate,
    /// 低い帯域の位置がはっきりしない。
    UnclearLowBand,
    /// 低い帯域と高い帯域の位置が合わない。
    BandsDisagree,
    /// 使える区間が 5 つに満たない。
    FewSections,
}

/// 測定用の内訳。 行わなかった段の値は `None`。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VocalPlacementDetails {
    /// 一番高い山の位置。 一番高い山の高さが 0 なら `None`。
    pub best: Option<Seconds>,
    /// 一番高い山から離れた所の、2 番目の山の位置。 2 番目の山の高さが 0 なら `None`。
    pub second: Option<Seconds>,
    /// 一番高い山 ÷ 2 番目の山。 2 番目の山の高さが 0 なら `None`。
    pub ratio: Option<f64>,
    /// 合ったときの計算。 合わなければ `None`。
    pub method: Option<PlacementMethod>,
    /// 「合わない」の理由。 合えば `None`。
    pub reason: Option<VocalMismatch>,
    /// 低い帯域の位置 (二乗和が一番大きい所)。 和が 0 なら `None`。
    pub low_band: Option<Seconds>,
    /// 低い帯域の一番大きい和 ÷ 2 番目の和。 2 番目の和が 0 なら `None`。
    pub low_band_ratio: Option<f64>,
    /// 高い帯域の位置。 和が 0 なら `None`。
    pub high_band: Option<Seconds>,
    /// 使えた区間の数。 区間まで進んだときだけ `Some`。
    pub section_count: Option<usize>,
}

/// 2 つの山。 位置は値の番号、高さは絶対値。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Peaks {
    best: usize,
    best_height: f64,
    second: usize,
    second_height: f64,
}

/// モノラルの PCM (原曲と、別に用意したボーカル) から、ボーカルが原曲のどこに当たるかを求める。
/// キャンセルなら `None`。
///
/// まず相互相関の一番高い山を使う。 はっきりしなければ、二乗和と区間ごとの包絡で求める (両方の音が
/// 32000 Hz 以上のとき)。
///
/// どちらかの音が 5 秒に満たないか無音なら「合わない」。 有限でないサンプルは 0、大きさが 65536 を
/// 超えるサンプルは ±65536 として扱う。 同じ入力からは、スレッドの数によらずビット単位で同じ結果を
/// 返す。 進捗は 0.0 から 1.0 を報告する。
///
/// # Panics
///
/// `song_rate` か `vocal_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき。
pub fn align_original_vocal(
    song: &[f32],
    song_rate: u32,
    vocal: &[f32],
    vocal_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<VocalPlacement> {
    align_original_vocal_with_details(song, song_rate, vocal, vocal_rate, progress)
        .map(|(placement, _)| placement)
}

/// `align_original_vocal` の結果と、測定用の内訳を返す。
///
/// # Panics
///
/// `align_original_vocal` と同じ。
pub fn align_original_vocal_with_details(
    song: &[f32],
    song_rate: u32,
    vocal: &[f32],
    vocal_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<(VocalPlacement, VocalPlacementDetails)> {
    assert!(
        SAMPLE_RATE_RANGE.contains(&song_rate) && SAMPLE_RATE_RANGE.contains(&vocal_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
    let overall = OverallProgress::new(progress);
    overall.report(0.0);
    if overall.is_cancelled() {
        return None;
    }
    let rejected = || {
        overall.report(1.0);
        let details = VocalPlacementDetails {
            reason: Some(VocalMismatch::TooShortOrSilent),
            ..VocalPlacementDetails::default()
        };
        Some((VocalPlacement::NotPlaced, details))
    };
    // 長さは、変換する前の元のサンプルで比べる
    let is_short = |pcm: &[f32], rate: u32| (pcm.len() as u64) < MIN_SECONDS * u64::from(rate);
    if is_short(song, song_rate) || is_short(vocal, vocal_rate) {
        return rejected();
    }

    let song_stage = StageProgress {
        overall: &overall,
        start: 0.0,
        end: RESAMPLE_END / 2.0,
    };
    let song_12k = resample_karaoke(song, song_rate, &song_stage)?;
    let vocal_stage = StageProgress {
        overall: &overall,
        start: RESAMPLE_END / 2.0,
        end: RESAMPLE_END,
    };
    let vocal_12k = resample_karaoke(vocal, vocal_rate, &vocal_stage)?;
    let is_silent = |pcm: &[f32]| pcm.iter().all(|&sample| sample == 0.0);
    if is_silent(&song_12k) || is_silent(&vocal_12k) {
        return rejected();
    }

    let correlation_stage = StageProgress {
        overall: &overall,
        start: RESAMPLE_END,
        end: CORRELATION_END,
    };
    let correlation = correlate(
        &song_12k,
        &vocal_12k,
        KARAOKE_SAMPLE_RATE,
        VOICE_BAND,
        &correlation_stage,
    )?;

    let peaks = strongest_peaks(correlation.values());
    let position = |index: usize| position_of(correlation.lag_of(index), KARAOKE_SAMPLE_RATE);
    let mut details = VocalPlacementDetails {
        best: (peaks.best_height > 0.0).then(|| position(peaks.best)),
        second: (peaks.second_height > 0.0).then(|| position(peaks.second)),
        ratio: (peaks.second_height > 0.0).then(|| peaks.best_height / peaks.second_height),
        ..VocalPlacementDetails::default()
    };
    let found = if waveform_peak_is_clear(&peaks) {
        details.method = Some(PlacementMethod::Waveform);
        Ok(position(peaks.best))
    } else {
        let found = align_processed(
            (song, song_rate),
            (vocal, vocal_rate),
            (song_12k, vocal_12k),
            correlation,
            &mut details,
            &overall,
        )?;
        if found.is_ok() {
            details.method = Some(PlacementMethod::Sections);
        }
        found
    };
    let placement = match found {
        Ok(at) => VocalPlacement::Placed(at),
        Err(reason) => {
            details.reason = Some(reason);
            VocalPlacement::NotPlaced
        }
    };
    overall.report(1.0);
    Some((placement, details))
}

/// 原曲の声が加工されているときの計算。 `song` と `vocal` は元の音とサンプルレート、`correlation` は
/// 12 kHz の相互相関。 行った段の内訳を `details` に入れる。 キャンセルなら `None`。
fn align_processed(
    song: (&[f32], u32),
    vocal: (&[f32], u32),
    (song_12k, vocal_12k): (Vec<f32>, Vec<f32>),
    correlation: CrossCorrelation,
    details: &mut VocalPlacementDetails,
    overall: &OverallProgress<'_>,
) -> Option<Result<Seconds, VocalMismatch>> {
    let stage = |start, end| StageProgress {
        overall,
        start,
        end,
    };
    let not_cancelled = || (!overall.is_cancelled()).then_some(());
    if song.1 < HIGH_BAND_SAMPLE_RATE || vocal.1 < HIGH_BAND_SAMPLE_RATE {
        return Some(Err(VocalMismatch::LowSampleRate));
    }

    not_cancelled()?;
    let low = low_band_energies(correlation.values());
    let low_lag = correlation.lag_of(low.best);
    drop(correlation);
    not_cancelled()?;
    details.low_band = (low.best_energy > 0.0).then(|| position_of(low_lag, KARAOKE_SAMPLE_RATE));
    details.low_band_ratio = (low.second_energy > 0.0).then(|| low.best_energy / low.second_energy);
    if !low_band_is_clear(&low) {
        return Some(Err(VocalMismatch::UnclearLowBand));
    }

    let high_correlation = {
        // 32 kHz の音は、相互相関の後にすぐ手放す
        let middle = (CORRELATION_END + HIGH_RESAMPLE_END) / 2.0;
        let song_32k = resample_to(
            song.0,
            song.1,
            HIGH_BAND_SAMPLE_RATE,
            &stage(CORRELATION_END, middle),
        )?;
        let vocal_32k = resample_to(
            vocal.0,
            vocal.1,
            HIGH_BAND_SAMPLE_RATE,
            &stage(middle, HIGH_RESAMPLE_END),
        )?;
        correlate(
            &song_32k,
            &vocal_32k,
            HIGH_BAND_SAMPLE_RATE,
            HIGH_BAND,
            &stage(HIGH_RESAMPLE_END, HIGH_CORRELATION_END),
        )?
    };
    not_cancelled()?;
    let high = high_band_energies(high_correlation.values());
    let high_lag = high_correlation.lag_of(high.best);
    drop(high_correlation);
    not_cancelled()?;
    details.high_band =
        (high.best_energy > 0.0).then(|| position_of(high_lag, HIGH_BAND_SAMPLE_RATE));
    if !high_band_agrees(&high, low_lag, high_lag) {
        return Some(Err(VocalMismatch::BandsDisagree));
    }

    let middle = (HIGH_CORRELATION_END + ENVELOPE_END) / 2.0;
    let song_envelope = band_envelope(&song_12k, &stage(HIGH_CORRELATION_END, middle))?;
    drop(song_12k);
    let vocal_envelope = band_envelope(&vocal_12k, &stage(middle, ENVELOPE_END))?;
    drop(vocal_12k);
    // 低い帯域の位置を、包絡のフレーム (2 ms) に四捨五入する
    let center = (low_lag as f64 / envelope::HOP_SAMPLES as f64).round() as i64;
    let lags = section_lags(
        &song_envelope,
        &vocal_envelope,
        center,
        &stage(ENVELOPE_END, 1.0),
    )?;
    details.section_count = Some(lags.len());
    Some(median_position(&lags).ok_or(VocalMismatch::FewSections))
}

/// 周波数ごとの強さをそろえた相互相関。 ずれは、ボーカルの頭が原曲の何サンプル目に当たるか。
fn correlate(
    song: &[f32],
    vocal: &[f32],
    sample_rate: u32,
    band: CorrelationBand,
    progress: &dyn AnalysisProgress,
) -> Option<CrossCorrelation> {
    whitened_cross_correlation(song, vocal, sample_rate, band, &mut |done| {
        progress.report(done);
        !progress.is_cancelled()
    })
}

/// `sample_rate` のサンプル数のずれを秒にする。
fn position_of(lag: i64, sample_rate: u32) -> Seconds {
    Seconds(lag as f64 / f64::from(sample_rate))
}

/// 絶対値が一番高い山と、そこから `SECOND_PEAK_DISTANCE_SAMPLES` 以上離れた中で一番高い山。
/// 同じ高さなら番号の小さいほう。 相互相関の極性が逆でも合うように、絶対値で比べる。
fn strongest_peaks(values: &[f32]) -> Peaks {
    let highest = |excluded: Option<usize>| {
        values
            .iter()
            .enumerate()
            .filter(|&(index, _)| {
                excluded.is_none_or(|best| index.abs_diff(best) >= SECOND_PEAK_DISTANCE_SAMPLES)
            })
            .fold((0, 0.0_f64), |top, (index, &value)| {
                let height = f64::from(value.abs());
                if height > top.1 { (index, height) } else { top }
            })
    };
    let (best, best_height) = highest(None);
    let (second, second_height) = highest(Some(best));
    Peaks {
        best,
        best_height,
        second,
        second_height,
    }
}

/// 一番大きい値 `best` が、2 番目の値 `second` の `ratio` 倍以上で、はっきりしているか。
fn is_clear(best: f64, second: f64, ratio: f64) -> bool {
    best > 0.0 && best >= ratio * second
}

/// 波形の相互相関の一番高い山が、はっきりしているか。
fn waveform_peak_is_clear(peaks: &Peaks) -> bool {
    is_clear(peaks.best_height, peaks.second_height, CLEAR_PEAK_RATIO)
}

/// 低い帯域の一番大きい二乗和が、はっきりしているか。
fn low_band_is_clear(peaks: &EnergyPeaks) -> bool {
    is_clear(peaks.best_energy, peaks.second_energy, LOW_BAND_CLEAR_RATIO)
}

/// 高い帯域の二乗和が、低い帯域と同じ位置を指すか。 和が 0 なら指さない。
fn high_band_agrees(high: &EnergyPeaks, low_lag_12k: i64, high_lag_32k: i64) -> bool {
    high.best_energy > 0.0 && bands_agree(low_lag_12k, high_lag_32k)
}

/// 低い帯域 (12 kHz) と高い帯域 (32 kHz) のずれが、同じ位置を指すか。
fn bands_agree(low_lag_12k: i64, high_lag_32k: i64) -> bool {
    // 浮動小数点で比べないように、両方を 96 kHz のサンプル数にする
    (low_lag_12k * 8 - high_lag_32k * 3).abs() < BANDS_AGREE_LIMIT
}

/// 使える区間のずれ (フレーム) の中央値の秒。 区間が足りなければ `None`。
fn median_position(lags: &[i64]) -> Option<Seconds> {
    if lags.len() < MIN_SECTIONS {
        return None;
    }
    let lags: Vec<f64> = lags.iter().map(|&lag| lag as f64).collect();
    let frame_seconds = envelope::HOP_SAMPLES as f64 / f64::from(KARAOKE_SAMPLE_RATE);
    Some(Seconds(median(&lags) * frame_seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_one_and_a_half_times_the_second_is_clear() {
        let clear = |best_height, second_height| {
            waveform_peak_is_clear(&Peaks {
                best_height,
                second_height,
                ..Peaks::default()
            })
        };
        assert!(clear(1.5, 1.0));
        assert!(!clear(1.4999, 1.0));
        assert!(clear(1.0, 0.0));
        assert!(!clear(0.0, 0.0));
    }

    /// 一番大きい和と 2 番目の和だけを持つ二乗和。
    fn energies(best_energy: f64, second_energy: f64) -> EnergyPeaks {
        EnergyPeaks {
            best_energy,
            second_energy,
            ..EnergyPeaks::default()
        }
    }

    #[test]
    fn the_low_band_needs_a_sum_one_point_eight_times_the_second() {
        assert!(low_band_is_clear(&energies(1.8, 1.0)));
        assert!(!low_band_is_clear(&energies(1.7999, 1.0)));
        assert!(low_band_is_clear(&energies(1.0, 0.0)));
        assert!(!low_band_is_clear(&energies(0.0, 0.0)));
    }

    #[test]
    fn a_high_band_with_no_energy_does_not_agree() {
        // 和が 0 なら、位置が同じに見えても指さない
        assert!(!high_band_agrees(&energies(0.0, 0.0), 0, 0));
        assert!(high_band_agrees(&energies(1.0, 0.0), 0, 0));
        assert!(!high_band_agrees(&energies(1.0, 0.0), 0, 4800));
    }

    #[test]
    fn the_two_bands_agree_within_one_hundred_and_fifty_milliseconds() {
        // 96 kHz にそろえた差 (低い帯域 × 8 と高い帯域 × 3) が 14400 未満
        assert!(bands_agree(0, 0));
        assert!(bands_agree(0, 4799));
        assert!(!bands_agree(0, 4800));
        assert!(bands_agree(0, -4799));
        assert!(!bands_agree(0, -4800));
        // 差がちょうど 14399
        assert!(bands_agree(1, -4797));
        assert!(bands_agree(1799, 0));
        assert!(!bands_agree(1800, 0));
        assert!(!bands_agree(-1800, 0));
    }

    #[test]
    fn the_position_is_the_median_of_at_least_five_sections() {
        let assert_at = |lags: &[i64], seconds: f64| {
            let found = median_position(lags);
            assert!(
                matches!(found, Some(at) if (at.0 - seconds).abs() < 1e-12),
                "{lags:?}: {found:?}"
            );
        };
        assert_eq!(median_position(&[]), None);
        assert_eq!(median_position(&[3, 3, 3, 3]), None);
        // フレームは 2 ms。 5 つなら真ん中、6 つなら中央の 2 つの平均
        assert_at(&[9, -3, 2, 5, 1], 0.004);
        assert_at(&[0, 1, 2, 5, 9, 9], 0.007);
        assert_at(&[-9, -9, -5, -2, -1, 0], -0.007);
    }

    /// 長さ 1000 の、`spikes` の番号だけに値がある列。
    fn spiked(spikes: &[(usize, f32)]) -> Vec<f32> {
        let mut values = vec![0.0; 1000];
        for &(index, value) in spikes {
            values[index] = value;
        }
        values
    }

    #[test]
    fn the_second_peak_is_at_least_twenty_milliseconds_away() {
        // 12 kHz の 20 ms は 240 サンプル。 後ろの側は、239 離れた値は数えず、240 離れた値は数える
        let after = strongest_peaks(&spiked(&[(500, 1.0), (739, 0.875), (740, 0.5)]));
        assert_eq!(
            after,
            Peaks {
                best: 500,
                best_height: 1.0,
                second: 740,
                second_height: 0.5,
            }
        );
        // 前の側も同じ
        let before = strongest_peaks(&spiked(&[(500, 1.0), (261, 0.875), (260, 0.5)]));
        assert_eq!((before.second, before.second_height), (260, 0.5));
    }

    #[test]
    fn peaks_are_measured_by_absolute_value() {
        // 極性が逆の声は、負の山になる
        let peaks = strongest_peaks(&spiked(&[(100, 0.5), (500, -1.0), (900, -0.75)]));
        assert_eq!(
            peaks,
            Peaks {
                best: 500,
                best_height: 1.0,
                second: 900,
                second_height: 0.75,
            }
        );
    }
}
