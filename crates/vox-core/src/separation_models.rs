//! 分離のモデルの、セッションの側の状態と操作。 画面と、分離のジョブ (f226) が使う。
//! GPU の調べのジョブもここに置く。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Weak};

use vox_io::{ModelCheck, ModelFiles};
use vox_model::SeparationModel;

use crate::analyze_job::JobProgress;
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome};
use crate::model_download_job::{ModelDownload, ModelDownloadJob};
use crate::separation_choice::{
    ActiveModel, GpuState, ModelUsability, active_model, model_usability, shown_model,
};
use crate::session::{Session, SessionEvent};
use crate::vocal_separator::{GpuAdapter, SeparationError, VocalSeparator};

/// 持っている間、そのモデルを消させない印。
#[must_use]
pub struct ModelUse {
    _token: Arc<()>,
}

/// モデルを消せなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveModelError {
    InUse,
    Failed,
}

/// `Session` が持つ、分離のモデルの状態。 モデルは識別子で引く。
#[derive(Default)]
pub(crate) struct SeparationState {
    gpu: GpuState,
    probe_started: bool,
    /// 最後にディスクを見たときに、ダウンロード済みだったモデル。
    downloaded: HashSet<&'static str>,
    /// 使っている間の印 (`ModelUse`)。
    uses: HashMap<&'static str, Weak<()>>,
}

impl Session {
    pub fn separation_models(&self) -> &'static [SeparationModel] {
        self.config.separation_models
    }

    /// 使う GPU を裏で調べる。 2 回目からは何もしない。
    pub fn start_gpu_probe(&mut self) {
        if std::mem::replace(&mut self.separation.probe_started, true) {
            return;
        }
        self.start_job(GpuProbeJob {
            separator: Arc::clone(&self.config.vocal_separator),
        });
    }

    pub fn gpu_state(&self) -> &GpuState {
        &self.separation.gpu
    }

    /// ラジオボタンの印が付くモデル。
    pub fn shown_separation_model(&self) -> &'static SeparationModel {
        shown_model(
            self.config.separation_models,
            self.playback.separation_model(),
            &self.separation.gpu,
        )
    }

    /// 今使うモデルと、動かす先。 GPU を調べ終わるまで `None`。
    pub fn active_separation_model(&self) -> Option<ActiveModel> {
        active_model(
            self.config.separation_models,
            self.playback.separation_model(),
            &self.separation.gpu,
        )
    }

    /// `model` を選んで保存する。 選べないモデルなら何もしない。
    pub fn select_separation_model(&mut self, model: &'static SeparationModel) {
        if model_usability(model, &self.separation.gpu) != ModelUsability::Usable {
            return;
        }
        if model.setting_name != self.playback.separation_model() {
            self.playback.set_separation_model(model.setting_name);
        }
        self.refresh_separation_models();
    }

    pub fn separation_model_files(&self) -> ModelFiles {
        ModelFiles::new(
            self.config.models_dir.clone(),
            Arc::clone(&self.config.models_fs),
        )
    }

    /// 最後にディスクを見たときに、ダウンロード済みだったか。
    pub fn separation_model_is_downloaded(&self, model: &SeparationModel) -> bool {
        self.separation.downloaded.contains(model.id)
    }

    /// ディスクを見て、ダウンロード済みのモデルを覚え直す。
    pub fn refresh_separation_models(&mut self) {
        let files = self.separation_model_files();
        self.separation.downloaded = self
            .config
            .separation_models
            .iter()
            .filter(|model| files.is_complete(model))
            .map(|model| model.id)
            .collect();
    }

    /// `model` のダウンロードを始める。 動いているダウンロードがあるか、ダウンロード済みなら始めない。
    pub fn start_model_download(&mut self, model: &'static SeparationModel) -> Option<JobId> {
        // 別のアプリが置いたり消したりしていることがあるので、ディスクを見直す
        self.refresh_separation_models();
        if self.model_download().is_some() || self.separation_model_is_downloaded(model) {
            return None;
        }
        let job = ModelDownloadJob::new(
            model,
            self.separation_model_files(),
            Arc::clone(&self.config.model_transport),
        );
        Some(self.start_job(job))
    }

    /// 動いているダウンロード。 キャンセルを要求したものも、終わるまで含める。
    pub fn model_download(&self) -> Option<ModelDownload> {
        let (job, running, percent) = self.first_job_of::<ModelDownloadJob>()?;
        Some(ModelDownload {
            job,
            model: running.model,
            percent,
        })
    }

    /// 返す印を捨てるまで、`model` を消させない。
    pub fn hold_separation_model(&mut self, model: &SeparationModel) -> ModelUse {
        let held = self.separation.uses.entry(model.id).or_default();
        let token = held.upgrade().unwrap_or_else(|| {
            let token = Arc::new(());
            *held = Arc::downgrade(&token);
            token
        });
        ModelUse { _token: token }
    }

    pub fn separation_model_is_in_use(&self, model: &SeparationModel) -> bool {
        self.separation
            .uses
            .get(model.id)
            .is_some_and(|held| held.strong_count() > 0)
    }

    /// `model` のファイルを消す。 選択は変えない。
    pub fn remove_separation_model(
        &mut self,
        model: &'static SeparationModel,
    ) -> Result<(), RemoveModelError> {
        if self.separation_model_is_in_use(model) {
            return Err(RemoveModelError::InUse);
        }
        let removed = self.separation_model_files().remove(model);
        self.refresh_separation_models();
        removed.map_err(|error| {
            tracing::warn!(model = %model.id, error = %error, "model not removed");
            RemoveModelError::Failed
        })
    }

    /// f226 が、使う直前の検証で `Removed` か `RemoveFailed` になったときに呼ぶ。 覚え直し、出来事を出す。
    /// ほかの結果では何もしない。
    pub fn report_unusable_model(&mut self, model: &'static SeparationModel, check: ModelCheck) {
        let removed = match check {
            ModelCheck::Removed => true,
            ModelCheck::RemoveFailed => false,
            ModelCheck::Valid | ModelCheck::Cancelled | ModelCheck::Unreadable => return,
        };
        self.refresh_separation_models();
        self.deferred_events
            .push(SessionEvent::SeparationModelBroken { model, removed });
    }
}

/// GPU の調べ。 ステータス表示に行を出さず、失敗は「使える GPU がない」とする。
struct GpuProbeJob {
    separator: Arc<dyn VocalSeparator>,
}

impl JobDefinition for GpuProbeJob {
    type Output = Result<Option<GpuAdapter>, SeparationError>;

    fn kind(&self) -> JobKind {
        JobKind::ProbeGpu
    }

    fn row_name(&self) -> String {
        String::new()
    }

    fn log_path(&self) -> &Path {
        Path::new("")
    }

    fn thread_prefix(&self) -> &'static str {
        "gpu-probe"
    }

    fn stages(&self) -> Vec<f64> {
        vec![1.0]
    }

    fn run(&self, ctx: &JobContext) -> Self::Output {
        self.separator.probe(&JobProgress { ctx, stage: 0 })
    }

    fn on_panic(&self) -> Self::Output {
        Err(SeparationError::Other)
    }

    fn on_spawn_failed(&self) -> Self::Output {
        Err(SeparationError::Other)
    }

    fn outcome(&self, output: &Self::Output) -> JobOutcome {
        // こちらがキャンセルした結果はここに来ないので、`Cancelled` も失敗として反映する
        match output {
            Ok(_) => JobOutcome::Completed,
            Err(error) => JobOutcome::Failed(format!("{error:?}")),
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: Self::Output,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        session.separation.gpu = GpuState::Known(output.ok().flatten());
        events.push(SessionEvent::GpuProbeFinished);
    }
}
