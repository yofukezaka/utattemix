//! 分離のジョブ (f226)。 本体は、モデルの検証、一時ファイルの登録、分離、結果の配置の順に進める。 結果は UI スレッドで
//! `Session::complete_separation` が反映する。

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use vox_io::{Flow, ModelCheck, ModelFiles, PcmMap};
use vox_model::{GeneratedFrom, SeparationModel, SourceHash, TrackId};

use crate::analyze_job::JobProgress;
use crate::generated_intake::{GeneratedIntake, PlacedSource, SeparationFile};
use crate::job::{
    JobContext, JobDefinition, JobId, JobKind, JobOutcome, StageProgress, default_percent,
};
use crate::separation_models::ModelUse;
use crate::session::{Session, SessionEvent};
use crate::vocal_separator::{SeparationDevice, SeparationRequest, VocalSeparator};

/// 進み具合の段階の番号。 配置は `GeneratedIntake::place` の 3 段ずつ。
const CHECK_STAGE: usize = 0;
const SEPARATE_STAGE: usize = 1;
const VOCALS_STAGE: usize = 2;
const INSTRUMENTAL_STAGE: usize = 5;

/// 順番を待つ間に、キャンセルを見る間隔。
const ORDER_POLL: Duration = Duration::from_millis(10);

/// 分離が失敗した理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeparationFailure {
    ProgramMissing,
    SourceUnreadable,
    TooLong,
    WriteFailed,
    /// CPU でやり直せないモデルの失敗。
    GpuOnlyModel,
    Other,
}

/// 動いている分離 (キャンセルを要求したものは除く。 ドラッグの終わりを待つ結果は含む)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeparationStatus {
    pub track: TrackId,
    pub source: SourceHash,
    pub percent: u8,
    pub on_cpu_after_gpu: bool,
}

/// 分離のプロセスを同時に 1 つにする順番の錠。 `Session` が持ち、ジョブが共有する。
#[derive(Default)]
pub(crate) struct SeparationOrder {
    running: Mutex<()>,
    /// 順番が空かずに待った回数 (テスト用)。
    #[cfg(test)]
    pub(crate) blocked: AtomicUsize,
}

impl SeparationOrder {
    /// 順番が来るまで待つ。 待つ間もキャンセルを見て、要求されたら `None`。
    fn wait(&self, is_cancelled: impl Fn() -> bool) -> Option<MutexGuard<'_, ()>> {
        while !is_cancelled() {
            match self.running.try_lock() {
                Ok(turn) => return Some(turn),
                // 前のジョブが panic しても、錠で守る値はないので続ける
                Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    #[cfg(test)]
                    self.blocked.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(ORDER_POLL);
                }
            }
        }
        None
    }
}

/// 分離の入力と出力の一時ファイル。 捨てると、消してから返す (成功、失敗、キャンセル、panic のどれも同じ)。
struct TemporaryFiles<'a> {
    intake: &'a GeneratedIntake,
    input: SeparationFile,
    vocals: SeparationFile,
    instrumental: SeparationFile,
}

impl<'a> TemporaryFiles<'a> {
    /// 場所を登録する。 ファイルは作らない。
    fn register(intake: &'a GeneratedIntake) -> TemporaryFiles<'a> {
        TemporaryFiles {
            intake,
            input: intake.separation_file(),
            vocals: intake.separation_file(),
            instrumental: intake.separation_file(),
        }
    }
}

impl Drop for TemporaryFiles<'_> {
    fn drop(&mut self) {
        for file in [&self.input, &self.vocals, &self.instrumental] {
            self.intake.remove_separation_file(file);
        }
    }
}

/// 分離するオリジナル音源。 名前は始めた時点のもの。
#[derive(Debug, Clone)]
pub(crate) struct SeparationTarget {
    pub(crate) track: TrackId,
    pub(crate) source: SourceHash,
    pub(crate) track_name: String,
}

/// ボーカルとカラオケの、`sources\` に置いた結果。
pub(crate) struct SeparatedSources {
    pub(crate) vocals: PlacedSource,
    pub(crate) instrumental: PlacedSource,
}

/// 結果を出さずに終わった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeparationStop {
    Cancelled,
    Failed(SeparationFailure),
}

/// ドラッグの終わりを待つ結果。
pub(crate) struct HeldSeparation {
    pub(crate) target: SeparationTarget,
    pub(crate) sources: Box<SeparatedSources>,
}

pub(crate) type SeparationOutput = Result<Box<SeparatedSources>, SeparationStop>;

/// オリジナル音源 1 つの分離のジョブ。
pub(crate) struct SeparationJob {
    pub(crate) target: SeparationTarget,
    pub(crate) model: &'static SeparationModel,
    pub(crate) device: SeparationDevice,
    pub(crate) files: ModelFiles,
    pub(crate) separator: Arc<dyn VocalSeparator>,
    pub(crate) intake: GeneratedIntake,
    pub(crate) order: Arc<SeparationOrder>,
    /// 音源のファイル (ログ用)。
    pub(crate) path: PathBuf,
    pub(crate) pcm: Arc<PcmMap>,
    pub(crate) sample_rate: u32,
    pub(crate) channels: u16,
    /// ジョブがある間、モデルを消させない。
    pub(crate) _model_use: ModelUse,
}

impl SeparationJob {
    /// 使う直前の検証。
    fn check_model(&self, ctx: &JobContext) -> Result<(), SeparationStop> {
        let total: u64 = self.model.files.iter().map(|file| file.bytes).sum();
        let check = self.files.check_before_use(self.model, &mut |done| {
            ctx.report(CHECK_STAGE, done as f64 / total as f64);
            if ctx.is_cancelled() {
                Flow::Cancel
            } else {
                Flow::Continue
            }
        });
        match check {
            ModelCheck::Valid => Ok(()),
            ModelCheck::Cancelled => Err(SeparationStop::Cancelled),
            ModelCheck::Removed | ModelCheck::RemoveFailed | ModelCheck::Unreadable => {
                Err(SeparationStop::Failed(SeparationFailure::Other))
            }
        }
    }

    fn separate(&self, ctx: &JobContext) -> SeparationOutput {
        let Some(_turn) = self.order.wait(|| ctx.is_cancelled()) else {
            return Err(SeparationStop::Cancelled);
        };
        self.check_model(ctx)?;
        let files = TemporaryFiles::register(&self.intake);
        let failed = SeparationStop::Failed(SeparationFailure::Other);
        self.intake.create_folder().map_err(|_| failed)?;
        let model_dir = self.files.model_dir(self.model);
        let request = SeparationRequest {
            samples: self.pcm.samples(),
            sample_rate: self.sample_rate,
            channels: self.channels,
            origin: self.target.source,
            model: self.model,
            model_dir: &model_dir,
            device: self.device,
            input: files.input.path(),
            vocals: files.vocals.path(),
            instrumental: files.instrumental.path(),
        };
        let progress = JobProgress {
            ctx,
            stage: SEPARATE_STAGE,
        };
        self.separator
            .separate(&request, &progress)
            .map_err(|_| failed)?;
        Ok(Box::new(SeparatedSources {
            vocals: self.place(ctx, VOCALS_STAGE, &files.vocals)?,
            instrumental: self.place(ctx, INSTRUMENTAL_STAGE, &files.instrumental)?,
        }))
    }

    /// 出力の WAV を `sources\` に置く。
    fn place(
        &self,
        ctx: &JobContext,
        first_stage: usize,
        output: &SeparationFile,
    ) -> Result<PlacedSource, SeparationStop> {
        let mark = GeneratedFrom {
            from: self.target.source,
            model: self.model.id.to_string(),
        };
        self.intake
            .place(ctx, first_stage, output.path(), mark)
            .map_err(|_| SeparationStop::Failed(SeparationFailure::Other))
    }
}

impl JobDefinition for SeparationJob {
    type Output = SeparationOutput;

    fn kind(&self) -> JobKind {
        JobKind::SeparateVocals
    }

    fn row_name(&self) -> String {
        self.target.track_name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.path
    }

    fn thread_prefix(&self) -> &'static str {
        "separation-job"
    }

    /// モデルの検証、分離、ボーカルの配置、カラオケの配置。
    fn stages(&self) -> Vec<f64> {
        vec![2.0, 92.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]
    }

    /// 100 は `finish` だけ。
    fn percent(&self, stages: &[StageProgress]) -> u8 {
        default_percent(stages).min(99)
    }

    fn run(&self, ctx: &JobContext) -> SeparationOutput {
        let output = self.separate(ctx);
        if output.is_ok() {
            ctx.finish();
        }
        output
    }

    fn on_panic(&self) -> SeparationOutput {
        Err(SeparationStop::Failed(SeparationFailure::Other))
    }

    fn on_spawn_failed(&self) -> SeparationOutput {
        Err(SeparationStop::Failed(SeparationFailure::Other))
    }

    fn outcome(&self, output: &SeparationOutput) -> JobOutcome {
        match output {
            Ok(_) => JobOutcome::Completed,
            Err(SeparationStop::Cancelled) => JobOutcome::Cancelled,
            Err(SeparationStop::Failed(failure)) => JobOutcome::Failed(format!("{failure:?}")),
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: SeparationOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        session.complete_separation(&self.target, output, events);
    }
}
