//! カラオケのテンポ・拍・小節の頭の判定。

use vox_model::{SAMPLE_RATE_RANGE, TempoSections};

use crate::AnalysisProgress;
use crate::karaoke::resample_karaoke;
use crate::karaoke_tuning::MIN_SECONDS;
use crate::onset_envelope::{OnsetEnvelope, envelope_of};
use crate::progress::{OverallProgress, StageProgress};

use periodicity::{fit_beat, halved};
use sections::find_sections;

mod downbeat;
mod periodicity;
mod sections;
mod tuning;

/// `analyze_tempo` の進捗の重み: 12 kHz への変換は 0.0 以上 `RESAMPLE_END` 以下、発音の強さは
/// `ENVELOPE_END` まで、テンポは 1.0 まで。
const RESAMPLE_END: f64 = 0.35;
const ENVELOPE_END: f64 = 0.80;
/// 拍を当てはめた後の進捗 (区切りを探す前)。
const BEAT_FIT_END: f64 = 0.90;

/// 発音の強さの曲線全体に拍を当てはめた、1 拍の秒。 拍が分からなければ `None`。
///
/// 遅い曲は 2 倍の速さが選ばれることがあるので、半分の速さのほうが合うなら直す (`halved`)。
pub(crate) fn beat_seconds(envelope: &OnsetEnvelope) -> Option<f64> {
    let frames = 0..envelope.values().len();
    let fit = fit_beat(envelope, frames.clone())?;
    let fit = halved(envelope, frames, &fit).unwrap_or(fit);
    Some(fit.frequency.recip())
}

/// テンポの判定の結果。
#[derive(Debug, Clone, PartialEq)]
pub enum TempoAnalysis {
    /// 判定できた。 区切りの列を持つ。
    Detected(TempoSections),
    /// 判定できない (短すぎる、無音、拍の周期が際立たない)。 誤りではない。
    Undetectable,
}

/// モノラルの PCM (カラオケ) から、テンポの区切りの列を求める。 キャンセルなら `None`。
///
/// 有限でないサンプルは 0、大きさが 65536 を超えるサンプルは ±65536 として扱う。 区切りの時刻は、
/// `pcm` の先頭を 0 とする秒。
/// 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。 進捗は 0.0 から 1.0 を報告する。
///
/// # Panics
///
/// `sample_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき。
pub fn analyze_tempo(
    pcm: &[f32],
    sample_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<TempoAnalysis> {
    assert!(
        SAMPLE_RATE_RANGE.contains(&sample_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
    let overall = OverallProgress::new(progress);
    overall.report(0.0);
    if overall.is_cancelled() {
        return None;
    }
    // 長さは、変換する前の元のサンプルで比べる
    if (pcm.len() as u64) < MIN_SECONDS * u64::from(sample_rate) {
        overall.report(1.0);
        return Some(TempoAnalysis::Undetectable);
    }
    let resample_stage = StageProgress {
        overall: &overall,
        start: 0.0,
        end: RESAMPLE_END,
    };
    let pcm_12k = resample_karaoke(pcm, sample_rate, &resample_stage)?;
    let envelope_stage = StageProgress {
        overall: &overall,
        start: RESAMPLE_END,
        end: ENVELOPE_END,
    };
    let envelope = envelope_of(&pcm_12k, &envelope_stage)?;
    if overall.is_cancelled() {
        return None;
    }
    let frames = 0..envelope.values().len();
    let Some(fit) = fit_beat(&envelope, frames) else {
        overall.report(1.0);
        return Some(TempoAnalysis::Undetectable);
    };
    overall.report(BEAT_FIT_END);
    if overall.is_cancelled() {
        return None;
    }
    let section_stage = StageProgress {
        overall: &overall,
        start: BEAT_FIT_END,
        end: 1.0,
    };
    let found = find_sections(&envelope, &pcm_12k, &fit, &section_stage)?;
    // 区切りを探すのは数秒かかることがあるので、最後に区切りを調べた間の要求もここで受ける
    if overall.is_cancelled() {
        return None;
    }
    overall.report(1.0);
    let sections = TempoSections::new(found)
        .expect("最初の区切りだけ始まりがなく、始まりは増える順で、BPM は 60〜200、時刻は有限");
    Some(TempoAnalysis::Detected(sections))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::test_support::NoProgress;
    use vox_testkit::{AccompanimentSpec, accompaniment};

    #[test]
    fn a_beat_of_120_bpm_is_half_a_second_and_silence_has_no_beat() {
        let beat_of = |pcm: &[f32]| {
            envelope_of(pcm, &NoProgress).and_then(|envelope| beat_seconds(&envelope))
        };
        let pcm = accompaniment(&AccompanimentSpec::new(12_000, 30.0, 120.0)).pcm;
        let found = beat_of(&pcm);
        assert!(
            found.is_some_and(|beat| (beat - 0.5).abs() <= 0.005),
            "{found:?}"
        );
        assert_eq!(beat_of(&vec![0.0; 360_000]), None);
    }

    #[test]
    fn a_beat_of_80_bpm_is_not_taken_as_half_of_it() {
        // 8 分音符のハイハットがある遅い曲は、2 倍の速さが一番強く出る
        let pcm = accompaniment(&AccompanimentSpec::new(12_000, 30.0, 80.0)).pcm;
        let found = envelope_of(&pcm, &NoProgress).and_then(|envelope| beat_seconds(&envelope));
        assert!(
            found.is_some_and(|beat| (beat - 0.75).abs() <= 0.005),
            "{found:?}"
        );
    }
}
