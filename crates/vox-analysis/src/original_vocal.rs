//! 頭合わせ。 別に用意したボーカルが原曲のどこに当たるかを、相互相関で求める。

use vox_dsp::{CorrelationBand, whitened_cross_correlation};
use vox_model::{SAMPLE_RATE_RANGE, Seconds};

use crate::AnalysisProgress;
use crate::karaoke::{KARAOKE_SAMPLE_RATE, resample_karaoke};
use crate::progress::{OverallProgress, StageProgress};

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
/// 進捗の重み: 12 kHz への変換は 0.0 以上 `RESAMPLE_END` 以下。 f232 の初期値。
const RESAMPLE_END: f64 = 0.30;
/// 進捗の重み: 相互相関は `RESAMPLE_END` 以上 `CORRELATION_END` 以下、残りは 1.0 まで。 f232 の初期値。
const CORRELATION_END: f64 = 0.95;

/// 頭合わせの結果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VocalPlacement {
    /// 合った。 値は「ボーカルの開始位置 − 組の開始位置」の秒。
    Placed(Seconds),
    /// 合わない (短すぎる、無音、一番高い山がはっきりしない)。 誤りではない。
    NotPlaced,
}

/// 測定用の内訳。 比べる前に「合わない」と決まれば、すべて `None`。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VocalPlacementDetails {
    /// 一番高い山の位置。 一番高い山の高さが 0 なら `None`。
    pub best: Option<Seconds>,
    /// 一番高い山から離れた所の、2 番目の山の位置。 2 番目の山の高さが 0 なら `None`。
    pub second: Option<Seconds>,
    /// 一番高い山 ÷ 2 番目の山。 2 番目の山の高さが 0 なら `None`。
    pub ratio: Option<f64>,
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
        Some((VocalPlacement::NotPlaced, VocalPlacementDetails::default()))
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
    // ずれは、ボーカルの頭が原曲の何サンプル目に当たるか
    let correlation = whitened_cross_correlation(
        &song_12k,
        &vocal_12k,
        KARAOKE_SAMPLE_RATE,
        VOICE_BAND,
        &mut |done| {
            correlation_stage.report(done);
            !correlation_stage.is_cancelled()
        },
    )?;

    let peaks = strongest_peaks(correlation.values());
    let position =
        |index: usize| Seconds(correlation.lag_of(index) as f64 / f64::from(KARAOKE_SAMPLE_RATE));
    let details = VocalPlacementDetails {
        best: (peaks.best_height > 0.0).then(|| position(peaks.best)),
        second: (peaks.second_height > 0.0).then(|| position(peaks.second)),
        ratio: (peaks.second_height > 0.0).then(|| peaks.best_height / peaks.second_height),
    };
    let placement = if is_clear(peaks.best_height, peaks.second_height) {
        VocalPlacement::Placed(position(peaks.best))
    } else {
        VocalPlacement::NotPlaced
    };
    overall.report(1.0);
    Some((placement, details))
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

/// 一番高い山 `best` が、2 番目の山 `second` と比べてはっきりしているか。
fn is_clear(best: f64, second: f64) -> bool {
    best > 0.0 && best >= CLEAR_PEAK_RATIO * second
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_one_and_a_half_times_the_second_is_clear() {
        assert!(is_clear(1.5, 1.0));
        assert!(!is_clear(1.4999, 1.0));
        assert!(is_clear(1.0, 0.0));
        assert!(!is_clear(0.0, 0.0));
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
