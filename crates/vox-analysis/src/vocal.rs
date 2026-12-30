//! ボーカルの解析の入口 `analyze_vocal`。

use std::collections::BTreeSet;

use vox_model::{
    AnalysisFrames, Cents, ExpressionTag, FrameClass, SAMPLE_RATE_RANGE, SourceFrame, SourceRange,
};

use crate::expression::decompose;
use crate::loudness::{classify, frame_loudness_db};
use crate::onset::onset_strength;
use crate::progress::{OverallProgress, StageProgress};
use crate::segment::{FrameRange, segment_notes};
use crate::tuning::estimate_tuning_offset;
use crate::{AnalysisProgress, F0Estimator};

/// 解析の手法の版。 解析の結果が変わる変更をするたびに 1 増やす。
pub const METHOD_VERSION: u32 = 1;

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
    /// 信頼度。 音符の範囲の有声のフレームの有声確率の平均。
    pub confidence: f64,
    /// 表現のタグ。
    pub tags: BTreeSet<ExpressionTag>,
}

/// `analyze_vocal` と `analyze_reference_vocal` の結果。
///
/// 音符の範囲に有声でないフレームが入りうるのは、`analyze_reference_vocal` の結果だけである。
/// `notes` は元音源時刻の順で重ならない。 値の範囲は feature doc (f028) の `### 値の範囲` のとおりで、
/// f029 の型の契約 (有限の値と範囲) を満たす。
#[derive(Debug, Clone, PartialEq)]
pub struct VocalAnalysisOutput {
    /// 解析のフレームごとの値。
    pub frames: AnalysisFrames,
    /// 音符の列。
    pub notes: Vec<AnalyzedNote>,
}

/// モノラルの PCM (32-bit float) を解析して、解析のフレームの値と音符を返す。
///
/// F0 は `estimator` が推定する (`Pyin` 以外の推定器も渡せる)。 フレームごとの音量 (dBFS) と区別
/// (`FrameClass`) は、F0 推定の結果と PCM から求める。 音符は、発音の強さと HMM (ビタビ) で有声のフレームを
/// 分け、境界の規則 (しゃくり・フォールの結合、短い音符) を適用して作る。 HMM の音高の状態は、F0 から推定した
/// トラックの音程の半音からのずれだけずらす (ずれは分割の内部だけで使い、返さない。 中心音高・ドリフト・
/// `AnalysisFrames` の F0 はずらさない)。 ドリフトは音符の中のフレームだけが持つ。
/// 有限でない (NaN・無限大の) サンプルは、音量と発音の強さの計算では 0 として扱う。 F0 の推定は推定器に従う
/// (`Pyin` は 0 として扱う)。 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。
///
/// 進捗は全体の処理済みの割合 (0.0 以上 1.0 以下、減らない) を `progress` に報告する。 最初に 0.0、最後に 1.0 を
/// 報告し、F0 推定が 0.0 から 0.80、音量が 0.80 から 0.82、発音の強さが 0.82 から 0.90、音符の HMM が 0.90 から
/// 0.95 (音程のずれの推定は、この段の初めに行う)、残りが音符とフレームの値の組み立て。 キャンセルは各段の前と、
/// 段の中の区切りごとに確かめ、要求されていたら `None` を返す (部分的な結果は返さない)。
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
    analyze_with_tuning(pcm, sample_rate, estimator, progress, Tuning::Estimate)
}

/// 音符分割の HMM に使う音程のずれ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Tuning {
    /// F0 から推定する (`analyze_vocal` が使う)。
    Estimate,
    /// 決めた値 (セント) を使う。 テストが、ずれを 0 にして分けた場合と比べるために使う。
    #[cfg_attr(not(test), allow(dead_code))]
    Fixed(f64),
}

/// `analyze_vocal` の本体。 HMM に使う音程のずれを `tuning` で決める。
fn analyze_with_tuning(
    pcm: &[f32],
    sample_rate: u32,
    estimator: &dyn F0Estimator,
    progress: &dyn AnalysisProgress,
    tuning: Tuning,
) -> Option<VocalAnalysisOutput> {
    let overall = OverallProgress::new(progress);
    let analysis = analyze_frames(pcm, sample_rate, estimator, &overall, tuning)?;
    let output = analysis.to_output(&analysis.ranges, METHOD_VERSION, sample_rate, pcm.len());
    overall.report(1.0);
    Some(output)
}

/// サンプルレートが解析の扱う範囲 (8000 Hz 以上 384000 Hz 以下) にあることを確かめる。
///
/// # Panics
///
/// 範囲の外のとき。
pub(crate) fn assert_sample_rate(sample_rate: u32) {
    assert!(
        SAMPLE_RATE_RANGE.contains(&sample_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
}

/// フレームごとの値と、音符のフレームの範囲。 `analyze_vocal` の、音符を組み立てる前までの結果。
///
/// `f0`・`voiced_probability`・`loudness_db`・`onset`・`class` は同じ長さ (解析のフレームの数)。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FrameAnalysis {
    /// 解析のフレームの間隔 (音源のサンプルレートで数えたフレーム)。
    pub hop: u32,
    /// F0 (有声のフレームだけが持つ)。
    pub f0: Vec<Option<Cents>>,
    /// 有声確率。
    pub voiced_probability: Vec<f32>,
    /// 音量 (dBFS)。
    pub loudness_db: Vec<f32>,
    /// 発音位置の候補の強さ (候補でなければ 0.0)。
    pub onset: Vec<f64>,
    /// フレームの区別。
    pub class: Vec<FrameClass>,
    /// 音符のフレームの範囲。
    pub ranges: Vec<FrameRange>,
}

/// フレームごとの値と、音符のフレームの範囲を求める。
///
/// 進捗は `overall` の 0.0 から `SEGMENT_END` まで。 キャンセルされたら `None` を返す。
///
/// # Panics
///
/// `analyze_vocal` と同じ。
pub(crate) fn analyze_frames(
    pcm: &[f32],
    sample_rate: u32,
    estimator: &dyn F0Estimator,
    overall: &OverallProgress,
    tuning: Tuning,
) -> Option<FrameAnalysis> {
    assert_sample_rate(sample_rate);
    overall.report(0.0);
    if overall.is_cancelled() {
        return None;
    }

    let f0_stage = StageProgress {
        overall,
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
    let class = track
        .frames()
        .iter()
        .zip(&loudness_db)
        .map(|(frame, loudness)| classify(frame.is_voiced(), *loudness))
        .collect();
    let mut analysis = FrameAnalysis {
        hop,
        f0,
        voiced_probability,
        loudness_db,
        onset,
        class,
        ranges: Vec::new(),
    };
    let tuning_offset = match tuning {
        Tuning::Estimate => estimate_tuning_offset(&analysis.f0, hop_samples, sample_rate),
        Tuning::Fixed(offset) => offset,
    };
    analysis.ranges = segment_notes(
        &analysis.f0,
        &analysis.loudness_db,
        &analysis.onset,
        hop_samples,
        sample_rate,
        tuning_offset,
        &mut |done| {
            overall.report(ONSET_END + (SEGMENT_END - ONSET_END) * done);
            overall.is_cancelled()
        },
    )?;
    overall.report(SEGMENT_END);
    if overall.is_cancelled() {
        return None;
    }
    Some(analysis)
}

impl FrameAnalysis {
    /// 音符のフレームの範囲 `ranges` (`self.ranges` でなくてもよい) から、結果を組み立てる。
    ///
    /// `pcm_len` は解析した PCM のフレーム数。 `ranges` の条件は `build_notes` のとおり。
    pub(crate) fn to_output(
        &self,
        ranges: &[FrameRange],
        method_version: u32,
        sample_rate: u32,
        pcm_len: usize,
    ) -> VocalAnalysisOutput {
        let (notes, drift) = build_notes(
            ranges,
            &self.f0,
            &self.voiced_probability,
            self.hop as usize,
            sample_rate,
            pcm_len,
        );
        let frames = AnalysisFrames::new(
            sample_rate,
            self.hop,
            method_version,
            self.f0.clone(),
            drift,
            self.voiced_probability.clone(),
            self.loudness_db.clone(),
            self.class.clone(),
        )
        .expect("F0Track の値の範囲の契約を満たす列から作るので、AnalysisFrames の条件を満たす");
        VocalAnalysisOutput { frames, notes }
    }
}

/// 音符のフレームの範囲から、音符とフレームごとのドリフトを作る。
///
/// 範囲は `src.start` = 最初のフレーム × hop、`src.end` = min((最後のフレーム + 1) × hop, PCM のフレーム数)。
/// 範囲が空になる音符 (最初のフレームが PCM の外) は作らない。
/// 中心音高・ドリフト・タグ・信頼度は `expression::decompose` で求める (音符のフレームの F0 と、保存する
/// `f32` の有声確率から)。 ドリフトは、音符の中の有声のフレームだけに書く。
///
/// `ranges` は順に並んで重ならず、各範囲の最初のフレームは有声にする (途中に有声でないフレームがあってよい)。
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
        debug_assert!(
            f0[range.first].is_some(),
            "音符の範囲の最初のフレームは有声にする"
        );
        let start = range.first * hop;
        let end = ((range.last + 1) * hop).min(pcm_len);
        if start >= end {
            continue;
        }
        let last_exclusive = end.div_ceil(hop);
        let note_f0 = &f0[range.first..last_exclusive];
        let decomposed = decompose(
            note_f0,
            &voiced_probability[range.first..last_exclusive],
            hop,
            sample_rate,
        );
        for ((slot, value), f0) in drift[range.first..last_exclusive]
            .iter_mut()
            .zip(&decomposed.drift)
            .zip(note_f0)
        {
            *slot = f0.map(|_| Cents(*value));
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
    use crate::F0Frame;
    use crate::F0Track;
    use crate::progress::test_support::NoProgress;
    use vox_model::{FrameCount, SourceFrame};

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
    fn to_output_writes_no_drift_to_unvoiced_frames_in_a_note() {
        let unvoiced = |k: usize| k == 5 || k == 6;
        let analysis = FrameAnalysis {
            hop: 240,
            f0: (0..12)
                .map(|k| (!unvoiced(k)).then_some(Cents(6900.0)))
                .collect(),
            voiced_probability: (0..12)
                .map(|k| if unvoiced(k) { 0.1 } else { 0.9 })
                .collect(),
            loudness_db: vec![-20.0; 12],
            onset: vec![0.0; 12],
            class: (0..12)
                .map(|k| {
                    if unvoiced(k) {
                        FrameClass::Silence
                    } else {
                        FrameClass::Voiced
                    }
                })
                .collect(),
            ranges: Vec::new(),
        };
        let range = FrameRange { first: 0, last: 11 };
        let output = analysis.to_output(&[range], 7, 48000, 12 * 240);
        let drift = output.frames.drift();
        for (k, value) in drift.iter().enumerate() {
            assert_eq!(value.is_some(), !unvoiced(k), "フレーム {k}: {value:?}");
        }
        assert_eq!(output.frames.method_version(), 7);
        assert_eq!(output.notes.len(), 1);
        assert_eq!(output.notes[0].src.start, SourceFrame(0));
        assert_eq!(output.notes[0].src.end, SourceFrame(2880));
        assert_eq!(output.notes[0].center, Cents(6900.0));
        assert!((output.notes[0].confidence - 0.9).abs() < 1e-6);
    }

    #[test]
    #[cfg(debug_assertions)]
    fn a_note_range_starting_without_voice_is_rejected_in_debug_builds() {
        let result = std::panic::catch_unwind(|| {
            build_notes(
                &[FrameRange { first: 0, last: 3 }],
                &[
                    None,
                    Some(Cents(6900.0)),
                    Some(Cents(6900.0)),
                    Some(Cents(6900.0)),
                ],
                &[0.9; 4],
                240,
                48000,
                960,
            )
        });
        assert!(result.is_err(), "最初のフレームが有声でない範囲を通した");
    }

    #[test]
    fn method_version_is_1() {
        assert_eq!(METHOD_VERSION, 1);
    }

    // ----- T2: 音程のずれたビブラートの音 -----

    const SAMPLE_RATE: u32 = 48000;
    const HOP: usize = 240;

    /// 決まった F0 を返す推定器 (PCM は見ない)。
    struct FixedEstimator {
        frames: Vec<F0Frame>,
    }

    impl F0Estimator for FixedEstimator {
        fn estimate(
            &self,
            _pcm: &[f32],
            _sample_rate: u32,
            _progress: &dyn AnalysisProgress,
        ) -> Option<F0Track> {
            Some(F0Track::new(FrameCount(HOP as u64), self.frames.clone()))
        }
    }

    /// 時刻 `t` (秒) の振幅の包絡。 `start` 以上 `end` 未満で 1.0、両端に 5 ms の余弦の上げ下げ。
    fn gate(t: f64, start: f64, end: f64) -> f64 {
        if t < start || t >= end {
            return 0.0;
        }
        let fade = |x: f64| 0.5 * (1.0 - (std::f64::consts::PI * x.clamp(0.0, 1.0)).cos());
        fade((t - start) / 0.005) * fade((end - t) / 0.005)
    }

    /// 0.1〜1.3 s に 6900 + `offset` セントを中心とする 5.5 Hz のビブラート (半振幅 `amplitude`) の音がある
    /// 1.4 s の入力 (PCM と、同じ F0 を返す推定器) を、ずれ `tuning` で解析した音符。
    fn analyzed_notes(offset: f64, amplitude: f64, tuning: Tuning) -> Vec<AnalyzedNote> {
        let pitch = |t: f64| {
            6900.0 + offset + amplitude * (2.0 * std::f64::consts::PI * 5.5 * (t - 0.1)).sin()
        };
        let len = (1.4 * f64::from(SAMPLE_RATE)) as usize;
        let pcm = vox_testkit::voice(
            SAMPLE_RATE,
            len,
            8,
            |i| pitch(i as f64 / f64::from(SAMPLE_RATE)),
            |i| 0.3 * gate(i as f64 / f64::from(SAMPLE_RATE), 0.1, 1.3),
        );
        let frames = (0..len.div_ceil(HOP))
            .map(|i| {
                let t = (i * HOP) as f64 / f64::from(SAMPLE_RATE);
                let voiced = gate(t, 0.1, 1.3) > 0.0;
                F0Frame {
                    f0: voiced.then(|| Cents(pitch(t))),
                    voiced_probability: if voiced { 1.0 } else { 0.0 },
                }
            })
            .collect();
        let output = analyze_with_tuning(
            &pcm,
            SAMPLE_RATE,
            &FixedEstimator { frames },
            &NoProgress,
            tuning,
        );
        assert!(output.is_some(), "キャンセルされない解析は結果を返す");
        output.expect("キャンセルされない解析は結果を返す").notes
    }

    /// 音符が 1 つで、その中心音高が `6900 + offset` に 10.0 セント以内であること (T4)。
    fn assert_one_note_at(notes: &[AnalyzedNote], offset: f64, label: &str) {
        assert_eq!(notes.len(), 1, "{label}");
        let center = notes[0].center.0;
        assert!(
            (center - (6900.0 + offset)).abs() <= 10.0,
            "{label}: 中心音高 {center}、正解 {}",
            6900.0 + offset
        );
    }

    #[test]
    fn t2_an_offset_vibrato_is_one_note_with_the_estimate() {
        // 振れ幅 80・90・98 セントで、ずれが +50 (状態の境目) と +49。
        for (offset, amplitude) in [(50.0, 40.0), (49.0, 40.0), (50.0, 45.0), (50.0, 49.0)] {
            // ずれを 0 として分けると、入力が問題を再現して複数の音符に分かれる。
            let unshifted = analyzed_notes(offset, amplitude, Tuning::Fixed(0.0)).len();
            assert!(
                unshifted >= 2,
                "d = {offset}, A = {amplitude}: ずれ 0 で {unshifted} 音"
            );
            let estimated = analyzed_notes(offset, amplitude, Tuning::Estimate);
            assert_one_note_at(
                &estimated,
                offset,
                &format!("d = {offset}, A = {amplitude}"),
            );
        }
    }

    #[test]
    fn t2_a_wide_vibrato_without_offset_stays_one_note() {
        for amplitude in [40.0, 45.0, 49.0] {
            let estimated = analyzed_notes(0.0, amplitude, Tuning::Estimate);
            assert_one_note_at(&estimated, 0.0, &format!("d = 0, A = {amplitude}"));
        }
    }

    #[test]
    fn t2_a_narrow_vibrato_does_not_reproduce_the_split() {
        // 振れ幅 60 セントは、分割を再現する下限 (80 セント) の外側。 ずれ 0 でも 1 音。
        assert_eq!(analyzed_notes(50.0, 30.0, Tuning::Fixed(0.0)).len(), 1);
    }
}
