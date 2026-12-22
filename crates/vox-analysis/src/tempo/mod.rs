//! カラオケのテンポ・拍・小節の頭の判定。

use vox_model::{Seconds, TempoSection, TempoSections};

use crate::karaoke::resample_karaoke;
use crate::onset_envelope::envelope_of;
use crate::progress::{OverallProgress, StageProgress};
use crate::{AnalysisProgress, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};

use downbeat::find_bar_start;
use periodicity::fit_beat;
use tuning::MIN_SECONDS;

mod downbeat;
mod periodicity;
pub(crate) mod tuning;

/// `analyze_tempo` の進捗の重み: 12 kHz への変換は 0.0 以上 `RESAMPLE_END` 以下、発音の強さは
/// `ENVELOPE_END` まで、テンポは 1.0 まで。
const RESAMPLE_END: f64 = 0.35;
const ENVELOPE_END: f64 = 0.80;
/// 拍を当てはめた後の進捗 (小節の頭を選ぶ前)。
const BEAT_FIT_END: f64 = 0.90;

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
/// 有限でないサンプルは 0 として扱う。 区切りの時刻は、`pcm` の先頭を 0 とする秒。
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
        (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate),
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
    let Some(fit) = fit_beat(&envelope, frames.clone()) else {
        overall.report(1.0);
        return Some(TempoAnalysis::Undetectable);
    };
    overall.report(BEAT_FIT_END);
    if overall.is_cancelled() {
        return None;
    }
    let bar_start = find_bar_start(&envelope, &pcm_12k, frames, &fit);
    overall.report(1.0);
    let section = TempoSection {
        start: None,
        bpm: 60.0 * fit.frequency,
        bar_start: Seconds(bar_start),
        on_detected_beats: true,
    };
    let sections = TempoSections::new(vec![section])
        .expect("区切りは 1 つで始まりがなく、BPM は 60〜200、小節の頭は有限");
    Some(TempoAnalysis::Detected(sections))
}
