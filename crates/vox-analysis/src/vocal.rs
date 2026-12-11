//! ボーカルの解析の入口 `analyze_vocal`。

use std::cell::Cell;
use std::collections::BTreeSet;

use vox_model::{AnalysisFrames, Cents, ExpressionTag, SourceFrame, SourceRange};

use crate::expression::decompose;
use crate::loudness::{classify, frame_loudness_db};
use crate::onset::onset_strength;
use crate::segment::{FrameRange, segment_notes};
use crate::{AnalysisProgress, F0Estimator};

/// 解析の手法の版。 解析の結果が変わる変更をするたびに 1 増やす。
pub const METHOD_VERSION: u32 = 1;

/// `analyze_vocal` が受け付けるサンプルレートの下限 (Hz)。 `F0Estimator` と同じ。
const MIN_SAMPLE_RATE: u32 = 8000;
/// `analyze_vocal` が受け付けるサンプルレートの上限 (Hz)。 `F0Estimator` と同じ。
const MAX_SAMPLE_RATE: u32 = 384_000;

/// 進捗の重み: F0 推定は 0.0 以上 `F0_END` 以下。
const F0_END: f64 = 0.80;
/// 進捗の重み: 音量は `F0_END` 以上 `LOUDNESS_END` 以下。
const LOUDNESS_END: f64 = 0.82;
/// 進捗の重み: 発音の強さは `LOUDNESS_END` 以上 `ONSET_END` 以下。
const ONSET_END: f64 = 0.90;
/// 進捗の重み: 音符の HMM は `ONSET_END` 以上 `SEGMENT_END` 以下。 残り (`SEGMENT_END` から 1.0) は、
/// 音符とフレームの値の組み立て。
const SEGMENT_END: f64 = 0.95;

/// 解析した音符。
///
/// 値の範囲: `src` は 1 つ以上の `Voiced` のフレームを含み (`start < end`)、`end` は渡した PCM のフレーム数以下。
/// `center` は有限。 `confidence` は 0.0 以上 1.0 以下 (NaN でない)。
#[derive(Debug, Clone, PartialEq)]
pub struct AnalyzedNote {
    /// 元音源上の範囲 (音源のサンプルレートで数えたフレーム)。
    pub src: SourceRange,
    /// 中心音高 (セントの絶対値)。
    pub center: Cents,
    /// 信頼度。 音符の範囲の解析のフレームの有声確率の平均。
    pub confidence: f64,
    /// 表現のタグ。
    pub tags: BTreeSet<ExpressionTag>,
}

/// `analyze_vocal` の結果。
///
/// `notes` は元音源時刻の順で重ならない。 値の範囲は feature doc (f028) の `### 値の範囲` のとおりで、
/// f029 の型の契約 (有限の値と範囲) を満たす。
#[derive(Debug, Clone, PartialEq)]
pub struct VocalAnalysisOutput {
    /// 解析のフレームごとの値。
    pub frames: AnalysisFrames,
    /// 音符の列。
    pub notes: Vec<AnalyzedNote>,
}

/// 進捗を全体の割合に集める口。 報告は 0.0 以上 1.0 以下に収め、減らさない。
struct OverallProgress<'a> {
    inner: &'a dyn AnalysisProgress,
    last: Cell<f64>,
}

impl OverallProgress<'_> {
    fn report(&self, fraction: f64) {
        // NaN は直前の値の報告になる (`max` は NaN を無視するので、`last` は NaN にならない)。
        let fraction = fraction.clamp(0.0, 1.0).max(self.last.get());
        self.last.set(fraction);
        self.inner.report(fraction);
    }

    fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
}

/// 全体の割合の `start` 以上 `end` 以下に、段の中の割合 (0.0 以上 1.0 以下) を写して報告する口。
struct StageProgress<'a> {
    overall: &'a OverallProgress<'a>,
    start: f64,
    end: f64,
}

impl AnalysisProgress for StageProgress<'_> {
    fn report(&self, fraction: f64) {
        self.overall
            .report(self.start + (self.end - self.start) * fraction.clamp(0.0, 1.0));
    }

    fn is_cancelled(&self) -> bool {
        self.overall.is_cancelled()
    }
}

/// モノラルの PCM (32-bit float) を解析して、解析のフレームの値と音符を返す。
///
/// F0 は `estimator` が推定する (`Pyin` 以外の推定器も渡せる)。 フレームごとの音量 (dBFS) と区別
/// (`FrameClass`) は、F0 推定の結果と PCM から求める。 音符は、発音の強さと HMM (ビタビ) で有声のフレームを
/// 分け、境界の規則 (しゃくり・フォールの結合、短い音符) を適用して作る。 ドリフトは音符の中のフレームだけが持つ。
/// 有限でない (NaN・無限大の) サンプルは、音量と発音の強さの計算では 0 として扱う。 F0 の推定は推定器に従う
/// (`Pyin` は 0 として扱う)。 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。
///
/// 進捗は全体の処理済みの割合 (0.0 以上 1.0 以下、減らない) を `progress` に報告する。 最初に 0.0、最後に 1.0 を
/// 報告し、F0 推定が 0.0 から 0.80、音量が 0.80 から 0.82、発音の強さが 0.82 から 0.90、音符の HMM が 0.90 から
/// 0.95、残りが音符とフレームの値の組み立て。 キャンセルは各段の前と、段の中の区切りごとに
/// 確かめ、要求されていたら `None` を返す (部分的な結果は返さない)。
///
/// # Panics
///
/// - `sample_rate` が 8000 Hz 未満、または 384000 Hz を超えるとき
/// - 推定器が `F0Track` の値の範囲の契約 (F0 は有声のフレームだけが持ち有限、有声確率は 0.0 以上 1.0 以下)
///   を破ったとき、または `F0Track` のホップが `u32` に入らないとき (`Pyin` のホップは `sample_rate / 200` で入る)
pub fn analyze_vocal(
    pcm: &[f32],
    sample_rate: u32,
    estimator: &dyn F0Estimator,
    progress: &dyn AnalysisProgress,
) -> Option<VocalAnalysisOutput> {
    assert!(
        (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
    let overall = OverallProgress {
        inner: progress,
        last: Cell::new(0.0),
    };
    overall.report(0.0);
    if overall.is_cancelled() {
        return None;
    }

    let f0_stage = StageProgress {
        overall: &overall,
        start: 0.0,
        end: F0_END,
    };
    let track = estimator.estimate(pcm, sample_rate, &f0_stage)?;
    overall.report(F0_END);
    if overall.is_cancelled() {
        return None;
    }

    let hop = u32::try_from(track.hop().0).expect("F0Track のホップは u32 に入る");
    let hop_samples = hop as usize;
    let loudness_db = frame_loudness_db(pcm, hop_samples, track.len(), &mut |done| {
        overall.report(F0_END + (LOUDNESS_END - F0_END) * done);
        overall.is_cancelled()
    })?;
    overall.report(LOUDNESS_END);

    let voiced_probability: Vec<f32> = track
        .frames()
        .iter()
        .map(|frame| frame.voiced_probability as f32)
        .collect();
    let onset = onset_strength(
        pcm,
        sample_rate,
        hop_samples,
        &loudness_db,
        &voiced_probability,
        &mut |done| {
            overall.report(LOUDNESS_END + (ONSET_END - LOUDNESS_END) * done);
            overall.is_cancelled()
        },
    )?;
    overall.report(ONSET_END);

    let f0: Vec<Option<Cents>> = track.frames().iter().map(|frame| frame.f0).collect();
    let ranges = segment_notes(
        &f0,
        &loudness_db,
        &onset,
        hop_samples,
        sample_rate,
        &mut |done| {
            overall.report(ONSET_END + (SEGMENT_END - ONSET_END) * done);
            overall.is_cancelled()
        },
    )?;
    overall.report(SEGMENT_END);
    if overall.is_cancelled() {
        return None;
    }

    let class = track
        .frames()
        .iter()
        .zip(&loudness_db)
        .map(|(frame, loudness)| classify(frame.is_voiced(), *loudness))
        .collect();
    let (notes, drift) = build_notes(
        &ranges,
        &f0,
        &voiced_probability,
        hop_samples,
        sample_rate,
        pcm.len(),
    );
    let frames = AnalysisFrames::new(
        sample_rate,
        hop,
        METHOD_VERSION,
        f0,
        drift,
        voiced_probability,
        loudness_db,
        class,
    )
    .expect("F0Track の値の範囲の契約を満たす列から作るので、AnalysisFrames の条件を満たす");

    overall.report(1.0);
    Some(VocalAnalysisOutput { frames, notes })
}

/// 音符のフレームの範囲から、音符とフレームごとのドリフトを作る。
///
/// 範囲は `src.start` = 最初のフレーム × hop、`src.end` = min((最後のフレーム + 1) × hop, PCM のフレーム数)。
/// 範囲が空になる音符 (最初のフレームが PCM の外) は作らない。
/// 中心音高・ドリフト・タグ・信頼度は `expression::decompose` で求める (音符のフレームの F0 と、保存する
/// `f32` の有声確率から)。
fn build_notes(
    ranges: &[FrameRange],
    f0: &[Option<Cents>],
    voiced_probability: &[f32],
    hop: usize,
    sample_rate: u32,
    pcm_len: usize,
) -> (Vec<AnalyzedNote>, Vec<Option<Cents>>) {
    let mut notes = Vec::with_capacity(ranges.len());
    let mut drift = vec![None; f0.len()];
    for range in ranges {
        let start = range.first * hop;
        let end = ((range.last + 1) * hop).min(pcm_len);
        if start >= end {
            continue;
        }
        let last_exclusive = end.div_ceil(hop);
        let values: Vec<f64> = f0[range.first..last_exclusive]
            .iter()
            .map(|frame| frame.expect("音符のフレームは有声").0)
            .collect();
        let decomposed = decompose(
            &values,
            &voiced_probability[range.first..last_exclusive],
            hop,
            sample_rate,
        );
        for (slot, value) in drift[range.first..last_exclusive]
            .iter_mut()
            .zip(&decomposed.drift)
        {
            *slot = Some(Cents(*value));
        }
        notes.push(AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(start as u64),
                end: SourceFrame(end as u64),
            },
            center: Cents(decomposed.center),
            confidence: decomposed.confidence,
            tags: decomposed.tags,
        });
    }
    (notes, drift)
}

/// 音符の `frame` 番目のフレームのモジュレーション (F0 − 中心音高 − ドリフト)。 保存しない値で、
/// ボーカル編集の表示と、モジュレーションのテストが使う。
///
/// フレームが範囲の外、F0 がない、またはドリフトがない (音符の外のフレーム) ときは `None`。
/// `note.src` の範囲は確かめない。
pub fn modulation(frames: &AnalysisFrames, note: &AnalyzedNote, frame: usize) -> Option<Cents> {
    let f0 = (*frames.f0().get(frame)?)?;
    let drift = (*frames.drift().get(frame)?)?;
    Some(Cents(f0.0 - note.center.0 - drift.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_model::{FrameClass, SourceFrame};

    fn note(center: f64) -> AnalyzedNote {
        AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(0),
                end: SourceFrame(30),
            },
            center: Cents(center),
            confidence: 1.0,
            tags: BTreeSet::new(),
        }
    }

    /// 3 フレーム: 0 はドリフトあり、1 はドリフトなし (音符の外)、2 は有声でない。
    fn frames() -> AnalysisFrames {
        let result = AnalysisFrames::new(
            48000,
            10,
            METHOD_VERSION,
            vec![Some(Cents(7000.0)), Some(Cents(6950.0)), None],
            vec![Some(Cents(30.0)), None, None],
            vec![1.0, 0.5, 0.0],
            vec![-20.0, -20.0, -80.0],
            vec![FrameClass::Voiced, FrameClass::Voiced, FrameClass::Silence],
        );
        assert!(result.is_some(), "値の範囲を満たす");
        result.expect("値の範囲を満たす")
    }

    #[test]
    fn modulation_is_f0_minus_center_minus_drift() {
        // 7000 - 6900 - 30 = 70
        assert_eq!(modulation(&frames(), &note(6900.0), 0), Some(Cents(70.0)));
        assert_eq!(modulation(&frames(), &note(7000.0), 0), Some(Cents(-30.0)));
    }

    #[test]
    fn modulation_is_none_without_f0_or_drift_or_frame() {
        // ドリフトがない (音符の外)。
        assert_eq!(modulation(&frames(), &note(6900.0), 1), None);
        // F0 がない。
        assert_eq!(modulation(&frames(), &note(6900.0), 2), None);
        // フレームがない。
        assert_eq!(modulation(&frames(), &note(6900.0), 3), None);
    }

    #[test]
    fn method_version_is_1() {
        assert_eq!(METHOD_VERSION, 1);
    }
}
