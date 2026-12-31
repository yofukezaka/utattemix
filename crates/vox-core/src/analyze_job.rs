//! ボーカルの解析のジョブの定義。 トラックのソースのデコード済み PCM を、役割で選ぶ計算に渡し (歌ってみたボーカルは
//! モノラルにして `analyze_vocal`、オリジナルボーカルは PCM のまま `analyze_reference_vocal`)、ワーカープール
//! (rayon の `ThreadPool`) の中で動かす。 ジョブの本体は、ほかのジョブと同じく 1 ジョブ 1 スレッドで動き、
//! フレームの計算だけがプールのスレッドで並列に動く。 結果は UI スレッドで `Session::complete_analysis` が反映する。

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::ThreadPool;
use vox_analysis::{
    AnalysisProgress, F0Estimator, Pyin, VocalAnalysisOutput, analyze_reference_vocal,
    analyze_vocal, estimate_pitch_marks,
};
use vox_io::PcmMap;
use vox_model::{SAMPLE_RATE_RANGE, SourceFrame, SourceHash, TrackId, TrackRole};

use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome};
use crate::session::{Session, SessionEvent};

/// 解析が失敗した原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisFailure {
    /// 音源の PCM を読めない。
    SourceUnreadable,
    /// 音源のサンプルレートが、解析できる範囲 (8000〜384000 Hz) の外。
    UnsupportedSampleRate { sample_rate: u32 },
    /// それ以外 (本体の panic、スレッドを作れない、ワーカープールがない、ピッチマークの計算の途中の失敗)。
    Internal,
}

/// 解析の相手。 追加を元に戻すと同じ識別子が別の音源や別の役割のトラックに使われるので、3 つがすべて同じトラックだけを
/// 相手とする。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AnalysisSubject {
    pub(crate) track: TrackId,
    pub(crate) source: SourceHash,
    pub(crate) role: TrackRole,
}

/// 解析のジョブの結果。
pub(crate) enum AnalyzeOutput {
    /// 解析が完了した。 `marks` は、結果の解析のフレームの値から求めたピッチマーク。 求めない役割 (オリジナルボーカル) は
    /// `None`。
    Analyzed {
        output: VocalAnalysisOutput,
        marks: Option<Vec<SourceFrame>>,
    },
    /// 失敗した。 原因は `AnalysisFailure`。
    Failed(AnalysisFailure),
    /// キャンセルで止まった。
    Cancelled,
}

/// トラック 1 つのボーカルを解析するジョブ。
pub(crate) struct AnalyzeJob {
    subject: AnalysisSubject,
    /// ジョブを始めた時点のトラックの名前 (ステータス表示の行と、失敗の知らせに使う)。
    track_name: String,
    source_path: PathBuf,
    sample_rate: u32,
    channels: u16,
    /// ソースのデコード済み PCM。 読めなければ `None` (本体は `SourceUnreadable` で失敗する)。
    pcm: Option<Arc<PcmMap>>,
    /// ワーカープール。 作れなければ `None` (本体は `Internal` で失敗する)。
    pool: Option<Arc<ThreadPool>>,
    /// 差し込んだ推定器。 `None` なら `Pyin`。
    estimator: Option<Arc<dyn F0Estimator + Send + Sync>>,
    /// ピッチマークの段の始めに、ジョブのスレッドで呼ぶ (テストが、その時点で止めるために差し込む)。
    #[cfg(test)]
    pitch_mark_stage_hook: Option<PitchMarkStageHook>,
}

/// ピッチマークの段の始めに呼ぶ、テストが差し込む処理。
#[cfg(test)]
pub(crate) type PitchMarkStageHook = Arc<dyn Fn() + Send + Sync>;

/// ジョブの口を、解析の進捗の口につなぐ。 `stage` は、報告を受けるジョブの段階の番号。
pub(crate) struct JobProgress<'a> {
    pub(crate) ctx: &'a JobContext,
    pub(crate) stage: usize,
}

impl AnalysisProgress for JobProgress<'_> {
    fn report(&self, fraction: f64) {
        self.ctx.report(self.stage, fraction);
    }

    fn is_cancelled(&self) -> bool {
        self.ctx.is_cancelled()
    }
}

/// チャンネルを交互に並べたサンプルを、モノラルにする。 モノラルはそのまま、ステレオは 2 チャンネルの平均
/// `(l + r) * 0.5`。
pub(crate) fn to_mono(samples: &[f32], channels: u16) -> Cow<'_, [f32]> {
    if channels <= 1 {
        return Cow::Borrowed(samples);
    }
    let count = usize::from(channels);
    Cow::Owned(
        samples
            .chunks_exact(count)
            .map(|frame| frame.iter().sum::<f32>() / count as f32)
            .collect(),
    )
}

impl AnalyzeJob {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        track: TrackId,
        source: SourceHash,
        role: TrackRole,
        track_name: String,
        source_path: PathBuf,
        sample_rate: u32,
        channels: u16,
        pcm: Option<Arc<PcmMap>>,
        pool: Option<Arc<ThreadPool>>,
        estimator: Option<Arc<dyn F0Estimator + Send + Sync>>,
    ) -> AnalyzeJob {
        AnalyzeJob {
            subject: AnalysisSubject {
                track,
                source,
                role,
            },
            track_name,
            source_path,
            sample_rate,
            channels,
            pcm,
            pool,
            estimator,
            #[cfg(test)]
            pitch_mark_stage_hook: None,
        }
    }

    /// ピッチマークの段の始めに `hook` を呼ぶようにする (テスト用)。
    #[cfg(test)]
    pub(crate) fn with_pitch_mark_stage_hook(mut self, hook: Option<PitchMarkStageHook>) -> Self {
        self.pitch_mark_stage_hook = hook;
        self
    }

    /// 解析の相手。
    pub(crate) fn subject(&self) -> AnalysisSubject {
        self.subject
    }
}

impl JobDefinition for AnalyzeJob {
    type Output = AnalyzeOutput;

    fn kind(&self) -> JobKind {
        JobKind::Analyze
    }

    fn row_name(&self) -> String {
        self.track_name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.source_path
    }

    fn thread_prefix(&self) -> &'static str {
        "analysis-job"
    }

    /// 歌ってみたボーカルは、解析の進捗が 2 つの段階。 音符 (重み 0.99) とピッチマーク (重み 0.01)。 ピッチマークの段は
    /// 短いので、音符の段が終わった後の進捗の整数は 99 で、ピッチマークの段が終わると 100 になる。 オリジナルボーカルは
    /// ピッチマークを求めないので、1 つの段階。
    fn stages(&self) -> Vec<f64> {
        if self.subject.role == TrackRole::OriginalVocal {
            vec![1.0]
        } else {
            vec![0.99, 0.01]
        }
    }

    /// 歌ってみたボーカルは、モノラルにした PCM をプールの中で解析し (音符の段)、その解析のフレームの値からピッチマークを
    /// 求める (ピッチマークの段)。 オリジナルボーカルは、PCM のまま `analyze_reference_vocal` に渡す。 PCM がなければ `SourceUnreadable`、サンプルレートが範囲の外なら `UnsupportedSampleRate`、プールがなければ `Internal` で `Failed` (この順に確かめ、その後でキャンセルを確かめる)。
    /// キャンセルで止まれば `Cancelled`。 終わったら進捗を 100 にする。
    fn run(&self, ctx: &JobContext) -> AnalyzeOutput {
        let Some(pcm) = &self.pcm else {
            return AnalyzeOutput::Failed(AnalysisFailure::SourceUnreadable);
        };
        if !SAMPLE_RATE_RANGE.contains(&self.sample_rate) {
            return AnalyzeOutput::Failed(AnalysisFailure::UnsupportedSampleRate {
                sample_rate: self.sample_rate,
            });
        }
        let Some(pool) = &self.pool else {
            return AnalyzeOutput::Failed(AnalysisFailure::Internal);
        };
        if ctx.is_cancelled() {
            return AnalyzeOutput::Cancelled;
        }
        let default_estimator = Pyin::new();
        let estimator: &(dyn F0Estimator + Send + Sync) = match &self.estimator {
            Some(estimator) => estimator.as_ref(),
            None => &default_estimator,
        };
        let sample_rate = self.sample_rate;
        let progress = JobProgress { ctx, stage: 0 };
        // 推定器 (フレームごとの計算) は、プールのスレッドで動く。 panic はここから呼び出し元に伝わり、共通の部品が捕らえる
        let output = pool.install(|| {
            if self.subject.role == TrackRole::OriginalVocal {
                let analyzed = analyze_reference_vocal(
                    pcm.samples(),
                    self.channels,
                    sample_rate,
                    estimator,
                    &progress,
                )?;
                return Some((analyzed, None));
            }
            let mono = to_mono(pcm.samples(), self.channels);
            let analyzed = analyze_vocal(&mono, sample_rate, estimator, &progress)?;
            #[cfg(test)]
            if let Some(hook) = &self.pitch_mark_stage_hook {
                hook();
            }
            let marks = estimate_pitch_marks(
                &mono,
                sample_rate,
                &analyzed.frames,
                &JobProgress { ctx, stage: 1 },
            )?;
            Some((analyzed, Some(marks)))
        });
        match output {
            Some((output, marks)) => {
                ctx.finish();
                AnalyzeOutput::Analyzed { output, marks }
            }
            None => AnalyzeOutput::Cancelled,
        }
    }

    fn on_panic(&self) -> AnalyzeOutput {
        AnalyzeOutput::Failed(AnalysisFailure::Internal)
    }

    fn on_spawn_failed(&self) -> AnalyzeOutput {
        AnalyzeOutput::Failed(AnalysisFailure::Internal)
    }

    fn outcome(&self, output: &AnalyzeOutput) -> JobOutcome {
        match output {
            AnalyzeOutput::Analyzed { .. } => JobOutcome::Completed,
            AnalyzeOutput::Failed(_) => JobOutcome::Failed("AnalysisFailed".to_string()),
            AnalyzeOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: AnalyzeOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        match output {
            AnalyzeOutput::Analyzed { output, marks } => {
                session.complete_analysis(self.subject, output, marks);
            }
            AnalyzeOutput::Failed(failure) => {
                session.analysis_failed(self.subject, &self.track_name, failure, events);
            }
            AnalyzeOutput::Cancelled => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::to_mono;

    #[test]
    fn a_stereo_pair_becomes_the_mean_of_left_and_right() {
        // フレーム (1.0, 0.0) と (0.25, 0.75) の平均は、どちらも 0.5
        assert_eq!(to_mono(&[1.0, 0.0, 0.25, 0.75], 2).as_ref(), [0.5, 0.5]);
        // 符号が逆なら 0.0、同じ値ならその値
        assert_eq!(to_mono(&[1.0, -1.0, -0.5, -0.5], 2).as_ref(), [0.0, -0.5]);
    }

    #[test]
    fn a_mono_input_is_returned_unchanged_without_copying() {
        let samples = [0.125, -0.25, 0.5];
        let mono = to_mono(&samples, 1);
        assert!(matches!(mono, Cow::Borrowed(_)));
        assert_eq!(mono.as_ref(), [0.125, -0.25, 0.5]);
    }
}
