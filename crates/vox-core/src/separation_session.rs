//! `Session` の分離の操作 (f226)。 始める、状態、結果の反映、やめる条件。

use std::sync::Arc;

use vox_model::{TrackId, TrackRole};

use crate::command::Command;
use crate::job::JobId;
use crate::separation_job::{
    SeparatedSources, SeparationJob, SeparationOutput, SeparationStatus, SeparationStop,
    SeparationTarget,
};
use crate::session::{Session, SessionEvent};

impl Session {
    /// 動いている分離。
    pub fn separation_status(&self) -> Option<SeparationStatus> {
        let (_, job) = self.host.pick_active_of::<SeparationJob, _>(|job| {
            Some((job.target.track, job.target.source))
        })?;
        let percent = self.host.active_percent_of::<SeparationJob>(|_| true)?;
        Some(SeparationStatus {
            track: job.0,
            source: job.1,
            percent,
            on_cpu_after_gpu: false,
        })
    }

    /// 最後に commit した版の、オリジナル音源 `track` の分離を、今使うモデルで始める。 分離が動いているか、
    /// そのトラックがないか、GPU を調べ終わっていなければ始めない。
    pub fn start_separation(&mut self, track: TrackId) -> Option<JobId> {
        if self.separation_status().is_some() {
            return None;
        }
        let found = self
            .committed_document()
            .tracks()
            .iter()
            .find(|found| found.id == track && found.role == TrackRole::OriginalMix)?;
        let target = SeparationTarget {
            track,
            source: found.source,
            track_name: found.name.clone(),
        };
        let active = self.active_separation_model()?;
        let registry = self.registry();
        let pcm = registry.pcm(&target.source)?;
        let info = registry.get(&target.source)?;
        let (path, sample_rate, channels) = (info.path.clone(), info.sample_rate, info.channels);
        let job = SeparationJob {
            model: active.model,
            device: active.device,
            files: self.separation_model_files(),
            separator: Arc::clone(&self.config.vocal_separator),
            intake: self.generated_intake()?,
            order: Arc::clone(&self.separation_order),
            path,
            pcm,
            sample_rate,
            channels,
            _model_use: self.hold_separation_model(active.model),
            target,
        };
        Some(self.start_job(job))
    }

    /// 順番を待っている分離のジョブの数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn separation_waiting_for_test(&self) -> usize {
        self.separation_order
            .blocked
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 自動で解析や分離を始める設定か。
    pub fn auto_analyzes(&self) -> bool {
        self.config.auto_analyze
    }

    /// 分離の終わりを反映する。
    pub(crate) fn complete_separation(
        &mut self,
        target: &SeparationTarget,
        output: SeparationOutput,
        events: &mut Vec<SessionEvent>,
    ) {
        match output {
            Ok(sources) => self.apply_separated(target, *sources),
            Err(SeparationStop::Failed(failure)) => events.push(SessionEvent::SeparationFailed {
                track_name: target.track_name.clone(),
                failure,
            }),
            Err(SeparationStop::Cancelled) => {}
        }
    }

    /// 2 つの結果を登録して、1 回の操作でトラックにする。
    fn apply_separated(&mut self, target: &SeparationTarget, sources: SeparatedSources) {
        let vocals = self.accept_placed(sources.vocals);
        let instrumental = self.accept_placed(sources.instrumental);
        // 登録がなくなるのは差し替えだけで、差し替えはジョブも保留した結果も捨てる
        let (Some(vocals), Some(instrumental)) = (vocals, instrumental) else {
            tracing::warn!("a separated source is not registered");
            return;
        };
        self.apply(Command::ApplySeparation {
            track: target.track,
            source: target.source,
            vocals: vocals.source.hash,
            instrumental: instrumental.source.hash,
        });
    }
}
