//! お手本の歌声の解析の入口 `analyze_reference_vocal`。
//!
//! 処理の順は、中央を残す「弱」とモノラル化 (`center_focus`)、`analyze_vocal` と同じ解析の 2 つ。 解析の後に音符は
//! まとめない。

use vox_model::SAMPLE_RATE_RANGE;

use crate::center_focus::{CenterFocus, MAX_DROP_DB, focus_center};
use crate::progress::{OverallProgress, StageProgress};
use crate::vocal::{Tuning, VocalAnalysisOutput, analyze_with_tuning};
use crate::{AnalysisProgress, F0Estimator};

/// お手本の解析の手法の版。 お手本の解析の結果が変わる変更をするたびに 1 増やす。 ボーカルの版
/// (`METHOD_VERSION`) と重ならないように、1,000,001 から数える。 `METHOD_VERSION` を上げる変更がお手本の結果も
/// 変えるなら、両方を上げる。
pub const REFERENCE_METHOD_VERSION: u32 = 1_000_001;

/// 進捗の重み: 前処理は 0.0 以上 `PREPROCESS_END` 以下。 残り (1.0 まで) が解析。
const PREPROCESS_END: f64 = 0.10;

/// お手本の解析の数値。 `Default` は製品の値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReferenceSettings {
    /// 「弱」をかけた後の曲全体の RMS が `(L+R)/2` より小さくても、かける上限 (dB)。
    pub max_drop_db: f64,
}

impl Default for ReferenceSettings {
    fn default() -> Self {
        Self {
            max_drop_db: MAX_DROP_DB,
        }
    }
}

/// お手本の解析の結果と内訳。 測定の道具が使う。
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceDetails {
    /// 解析の結果。
    pub output: VocalAnalysisOutput,
    /// 「弱」をかけたかどうか。
    pub center: CenterFocus,
}

/// お手本の歌声を解析して、解析のフレームの値と音符を返す。
///
/// `samples` はチャンネルを交互に並べた 32-bit float の PCM (チャンネル数で割り切れない端数は捨てる)。 ステレオは
/// 中央を残す「弱」をかけてモノラルにし (かけた後の曲全体の RMS が `(L+R)/2` より 10 dB を超えて小さくなる
/// ときと、ステレオでないときは、全チャンネルの平均)、`analyze_vocal` と同じ解析をする。
///
/// 結果の型は `analyze_vocal` と同じで、次が違う。
///
/// - 解析の手法の版は `REFERENCE_METHOD_VERSION`
/// - 解析のフレームの値は、「弱」をかけたときは、かけた後の音の値
///
/// 時刻は `samples` の先頭からのフレーム番号で、出力のフレーム数は入力と同じ。 有限でないサンプルは 0 とみなし、
/// `samples` は変えない。 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。
///
/// 進捗は全体の処理済みの割合 (0.0 以上 1.0 以下、減らない) を `progress` に報告する。 最初に 0.0、最後に 1.0 を
/// 報告し、前処理が 0.0 から 0.10、解析が 0.10 から 1.0。 キャンセルは段の前と、段の中の区切りごとに確かめ、
/// 要求されていたら `None` を返す (部分的な結果は返さない)。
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
    assert!(
        SAMPLE_RATE_RANGE.contains(&sample_rate),
        "sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"
    );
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
        end: 1.0,
    };
    let output = analyze_with_tuning(
        &pcm,
        sample_rate,
        estimator,
        &analysis_stage,
        Tuning::Estimate,
        REFERENCE_METHOD_VERSION,
    )?;
    Some(ReferenceDetails { output, center })
}
