//! お手本の歌声の解析の入口 `analyze_reference_vocal`。
//!
//! 処理の順は、中央を残す「弱」とモノラル化 (`center_focus`)、`analyze_vocal` と同じ解析、細切れの音符のまとめ
//! (`note_merge`) の 3 つ。

use crate::center_focus::{CenterFocus, MAX_DROP_DB, focus_center};
use crate::note_merge::{MergeRules, has_onset_at_boundary, merge_fragments};
use crate::progress::{OverallProgress, StageProgress};
use crate::segment::FrameRange;
use crate::vocal::{AnalyzedNote, Tuning, VocalAnalysisOutput, analyze_frames, assert_sample_rate};
use crate::{AnalysisProgress, F0Estimator};

/// お手本の解析の手法の版。 お手本の解析の結果が変わる変更をするたびに 1 増やす。 ボーカルの版
/// (`METHOD_VERSION`) と重ならないように、1,000,001 から数える。 `METHOD_VERSION` を上げる変更がお手本の結果も
/// 変えるなら、両方を上げる。
pub const REFERENCE_METHOD_VERSION: u32 = 1_000_001;

/// 進捗の重み: 前処理は 0.0 以上 `PREPROCESS_END` 以下。
const PREPROCESS_END: f64 = 0.10;
/// 進捗の重み: 解析は `PREPROCESS_END` 以上 `ANALYSIS_END` 以下。
const ANALYSIS_END: f64 = 0.98;
/// 進捗の重み: まとめは `ANALYSIS_END` 以上 `MERGE_END` 以下。 残りは音符とフレームの値の組み立て。
const MERGE_END: f64 = 0.99;

/// お手本の解析の数値。 `Default` は製品の値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReferenceSettings {
    /// 細切れの音符をまとめる条件。
    pub merge: MergeRules,
    /// 「弱」をかけた後の曲全体の RMS が `(L+R)/2` より小さくても、かける上限 (dB)。
    pub max_drop_db: f64,
}

impl Default for ReferenceSettings {
    fn default() -> Self {
        Self {
            merge: MergeRules::default(),
            max_drop_db: MAX_DROP_DB,
        }
    }
}

/// お手本の解析の結果と内訳。 測定の道具が使う。
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceDetails {
    /// 解析の結果。
    pub output: VocalAnalysisOutput,
    /// まとめる前の音符。
    pub unmerged: Vec<AnalyzedNote>,
    /// 「弱」をかけたかどうか。
    pub center: CenterFocus,
    /// 解析のフレームごとの、発音位置の候補の強さ (候補でなければ 0.0)。
    onset: Vec<f64>,
    /// 解析のフレームの間隔 (音源のサンプルレートで数えたフレーム)。
    hop: u32,
    /// つながない発音位置の候補の強さの下限。
    min_onset_strength: f64,
}

impl ReferenceDetails {
    /// 音符 `previous` と、その後ろの音符 `next` の境目に、発音位置の候補があるか。
    ///
    /// 強さの下限と境目の前後の幅は、まとめの規則と同じ。 2 つの音符は、この結果の `output` か `unmerged` の
    /// ものを渡す。
    pub fn has_onset_between(&self, previous: &AnalyzedNote, next: &AnalyzedNote) -> bool {
        let hop = u64::from(self.hop);
        let frames = |note: &AnalyzedNote| FrameRange {
            first: (note.src.start.0 / hop) as usize,
            last: (note.src.end.0.div_ceil(hop) as usize).saturating_sub(1),
        };
        has_onset_at_boundary(
            &self.onset,
            frames(previous),
            frames(next),
            self.min_onset_strength,
        )
    }
}

/// お手本の歌声を解析して、解析のフレームの値と音符を返す。
///
/// `samples` はチャンネルを交互に並べた 32-bit float の PCM (チャンネル数で割り切れない端数は捨てる)。 ステレオは
/// 中央を残す「弱」をかけてモノラルにし (かけた後の曲全体の RMS が `(L+R)/2` より 10 dB を超えて小さくなる
/// ときと、ステレオでないときは、全チャンネルの平均)、`analyze_vocal` と同じ解析をして、細切れの音符をまとめる
/// (`MergeRules` の初期値)。
///
/// 結果の型は `analyze_vocal` と同じで、次が違う。
///
/// - 解析の手法の版は `REFERENCE_METHOD_VERSION`
/// - 解析のフレームの値は、「弱」をかけたときは、かけた後の音の値
/// - 音符の範囲は、有声でないフレームを含むことがある。 そのフレームは F0 もドリフトも持たない
///
/// 時刻は `samples` の先頭からのフレーム番号で、出力のフレーム数は入力と同じ。 有限でないサンプルは 0 とみなし、
/// `samples` は変えない。 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。
///
/// 進捗は全体の処理済みの割合 (0.0 以上 1.0 以下、減らない) を `progress` に報告する。 最初に 0.0、最後に 1.0 を
/// 報告し、前処理が 0.0 から 0.10、解析が 0.10 から 0.98、残りがまとめと組み立て。 キャンセルは段の前と、段の中の
/// 区切りごとに確かめ、要求されていたら `None` を返す (部分的な結果は返さない)。
///
/// # Panics
///
/// - `channels` が 0 のとき
/// - `analyze_vocal` が panic する条件 (サンプルレートの範囲の外、推定器の契約の違反)
pub fn analyze_reference_vocal(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    estimator: &dyn F0Estimator,
    progress: &dyn AnalysisProgress,
) -> Option<VocalAnalysisOutput> {
    analyze_reference_vocal_with(
        samples,
        channels,
        sample_rate,
        estimator,
        &ReferenceSettings::default(),
        progress,
    )
    .map(|details| details.output)
}

/// 数値を `settings` で指定する `analyze_reference_vocal`。 内訳も返す (測定用)。
///
/// # Panics
///
/// `analyze_reference_vocal` と同じ。
pub fn analyze_reference_vocal_with(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    estimator: &dyn F0Estimator,
    settings: &ReferenceSettings,
    progress: &dyn AnalysisProgress,
) -> Option<ReferenceDetails> {
    // 前処理の窓の長さはサンプルレートから決まるので、前処理の前に確かめる。
    assert_sample_rate(sample_rate);
    let overall = OverallProgress::new(progress);
    overall.report(0.0);
    if overall.is_cancelled() {
        return None;
    }

    let (pcm, center) = focus_center(
        samples,
        channels,
        sample_rate,
        settings.max_drop_db,
        &mut |done| {
            overall.report(PREPROCESS_END * done);
            overall.is_cancelled()
        },
    )?;
    overall.report(PREPROCESS_END);
    // `focus_center` はステレオでないときと 0 フレームで `stop` を呼ばないので、ここで確かめる。
    if overall.is_cancelled() {
        return None;
    }

    let analysis_stage = StageProgress {
        overall: &overall,
        start: PREPROCESS_END,
        end: ANALYSIS_END,
    };
    let analysis = analyze_frames(
        &pcm,
        sample_rate,
        estimator,
        &OverallProgress::new(&analysis_stage),
        Tuning::Estimate,
    )?;
    overall.report(ANALYSIS_END);
    if overall.is_cancelled() {
        return None;
    }

    let ranges = merge_fragments(
        &analysis.ranges,
        &analysis.f0,
        &analysis.onset,
        analysis.hop as usize,
        sample_rate,
        &settings.merge,
        &mut || overall.is_cancelled(),
    )?;
    overall.report(MERGE_END);
    if overall.is_cancelled() {
        return None;
    }

    let to_output = |ranges: &[FrameRange]| {
        analysis.to_output(ranges, REFERENCE_METHOD_VERSION, sample_rate, pcm.len())
    };
    let output = to_output(&ranges);
    let unmerged = to_output(&analysis.ranges).notes;
    overall.report(1.0);
    Some(ReferenceDetails {
        output,
        unmerged,
        center,
        onset: analysis.onset,
        hop: analysis.hop,
        min_onset_strength: settings.merge.min_onset_strength,
    })
}
