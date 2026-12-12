//! ピッチマークだけを求めるジョブの定義 (f046)。 音源のデコード済み PCM をモノラルにし、保持の場所の解析のフレームの値から
//! `estimate_pitch_marks` をワーカープール (rayon の `ThreadPool`) の中で動かす。 ジョブの本体は、ほかのジョブと同じく
//! 1 ジョブ 1 スレッドで動き、計算だけがプールのスレッドで動く。 ステータス表示に行を出さず (`Session::jobs` が除く)、
//! 失敗はログに残すだけで `SessionEvent` にしない。 結果は UI スレッドで `Session::complete_pitch_marks` が反映する。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::ThreadPool;
use vox_analysis::estimate_pitch_marks;
use vox_io::PcmMap;
use vox_model::{AnalysisFrames, AnalysisHash, SourceFrame, SourceHash};

use crate::analyze_job::{JobProgress, to_mono};
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome, file_name_of};
use crate::session::{Session, SessionEvent};

/// ジョブの本体の始めに、ジョブのスレッドで呼ぶ処理 (テストが、その時点で止める・panic させるために差し込む)。
#[cfg(test)]
pub(crate) type PitchMarkJobHook = Arc<dyn Fn() + Send + Sync>;

/// ピッチマークだけを求めるジョブの結果。
pub(crate) enum PitchMarkOutput {
    /// 求めた (マークは 0 個でもよい)。
    Marked(Vec<SourceFrame>),
    /// 失敗した (PCM を読めない、プールを作れない、本体の panic、スレッドを作れなかった場合)。
    Failed,
    /// キャンセルで止まった。
    Cancelled,
}

/// (音源、解析のフレームの値) の組 1 つのピッチマークを求めるジョブ。
pub(crate) struct PitchMarkJob {
    source: SourceHash,
    analysis: AnalysisHash,
    source_path: PathBuf,
    sample_rate: u32,
    channels: u16,
    /// 音源のデコード済み PCM。 読めなければ `None` (本体は `Failed` を返す)。
    pcm: Option<Arc<PcmMap>>,
    frames: Arc<AnalysisFrames>,
    /// ワーカープール。 作れなければ `None` (本体は `Failed` を返す)。
    pool: Option<Arc<ThreadPool>>,
    #[cfg(test)]
    hook: Option<PitchMarkJobHook>,
}

impl PitchMarkJob {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        source: SourceHash,
        analysis: AnalysisHash,
        source_path: PathBuf,
        sample_rate: u32,
        channels: u16,
        pcm: Option<Arc<PcmMap>>,
        frames: Arc<AnalysisFrames>,
        pool: Option<Arc<ThreadPool>>,
    ) -> PitchMarkJob {
        PitchMarkJob {
            source,
            analysis,
            source_path,
            sample_rate,
            channels,
            pcm,
            frames,
            pool,
            #[cfg(test)]
            hook: None,
        }
    }

    /// 本体の始めに `hook` を呼ぶようにする (テスト用)。
    #[cfg(test)]
    pub(crate) fn with_hook(mut self, hook: Option<PitchMarkJobHook>) -> Self {
        self.hook = hook;
        self
    }

    /// 求める組 (音源、解析のフレームの値)。
    pub(crate) fn pair(&self) -> (SourceHash, AnalysisHash) {
        (self.source, self.analysis)
    }
}

impl JobDefinition for PitchMarkJob {
    type Output = PitchMarkOutput;

    fn kind(&self) -> JobKind {
        JobKind::PitchMarks
    }

    fn row_name(&self) -> String {
        file_name_of(&self.source_path)
    }

    fn log_path(&self) -> &Path {
        &self.source_path
    }

    fn thread_prefix(&self) -> &'static str {
        "pitch-mark-job"
    }

    fn stages(&self) -> Vec<f64> {
        vec![1.0]
    }

    /// モノラルにした PCM から、プールの中でピッチマークを求める。 PCM かプールがなければ `Failed`。 キャンセルで止まれば
    /// `Cancelled`。 終わったら進捗を 100 にする。 音源のサンプルレートは解析のフレームの値と等しい (開くときに確かめ済み)。
    fn run(&self, ctx: &JobContext) -> PitchMarkOutput {
        #[cfg(test)]
        if let Some(hook) = &self.hook {
            hook();
        }
        let (Some(pcm), Some(pool)) = (&self.pcm, &self.pool) else {
            return PitchMarkOutput::Failed;
        };
        if ctx.is_cancelled() {
            return PitchMarkOutput::Cancelled;
        }
        let mono = to_mono(pcm.samples(), self.channels);
        let marks = pool.install(|| {
            estimate_pitch_marks(
                &mono,
                self.sample_rate,
                &self.frames,
                &JobProgress { ctx, stage: 0 },
            )
        });
        match marks {
            Some(marks) => {
                ctx.finish();
                PitchMarkOutput::Marked(marks)
            }
            None => PitchMarkOutput::Cancelled,
        }
    }

    fn on_panic(&self) -> PitchMarkOutput {
        PitchMarkOutput::Failed
    }

    fn on_spawn_failed(&self) -> PitchMarkOutput {
        PitchMarkOutput::Failed
    }

    fn outcome(&self, output: &PitchMarkOutput) -> JobOutcome {
        match output {
            PitchMarkOutput::Marked(_) => JobOutcome::Completed,
            PitchMarkOutput::Failed => JobOutcome::Failed("PitchMarksFailed".to_string()),
            PitchMarkOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: PitchMarkOutput,
        session: &mut Session,
        _events: &mut Vec<SessionEvent>,
    ) {
        match output {
            PitchMarkOutput::Marked(marks) => {
                session.complete_pitch_marks(self.source, self.analysis, self.sample_rate, marks);
            }
            PitchMarkOutput::Failed => {
                session.record_pitch_marks_failure(self.source, self.analysis)
            }
            PitchMarkOutput::Cancelled => {}
        }
    }
}
