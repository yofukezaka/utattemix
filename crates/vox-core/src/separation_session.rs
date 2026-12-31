//! `Session` の分離の操作 (f226)。 始める、状態、結果の反映、やめる条件。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vox_model::{Document, SourceHash, TrackId, TrackRole};

use crate::analyze_job::{AnalysisSubject, AnalyzeJob};
use crate::command::Command;
use crate::job::JobId;
use crate::separation_choice::ActiveModel;
use crate::separation_job::{
    HeldSeparation, SeparationFailure, SeparationJob, SeparationOutput, SeparationStatus,
    SeparationStop, SeparationTarget, input_failure,
};
use crate::separation_result::{SeparatedVocal, VocalChange, separated_vocals};
use crate::session::{Session, SessionEvent};

impl Session {
    /// 動いている分離。
    pub fn separation_status(&self) -> Option<SeparationStatus> {
        if let Some(held) = &self.held_separation {
            return Some(SeparationStatus {
                track: held.target.track,
                source: held.target.source,
                percent: 100,
                on_cpu_after_gpu: held.on_cpu_after_gpu,
            });
        }
        let (_, (track, source, on_cpu_after_gpu)) =
            self.host.pick_active_of::<SeparationJob, _>(|job| {
                Some((
                    job.target.track,
                    job.target.source,
                    job.on_cpu_after_gpu.load(Ordering::SeqCst),
                ))
            })?;
        let percent = self.host.active_percent_of::<SeparationJob>(|_| true)?;
        Some(SeparationStatus {
            track,
            source,
            percent,
            on_cpu_after_gpu,
        })
    }

    /// 最後に commit した版の、オリジナル音源 `track` の分離を、今使うモデルで始める。 分離が動いているか、
    /// そのトラックがないか、GPU を調べ終わっていなければ始めない。 始める前に分かる失敗は `SeparationFailed` で知らせる。
    /// モデルがダウンロード済みかは見ないので、呼ぶ側が `separation_model_is_downloaded` で確かめる。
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
        let track_name = target.track_name.clone();
        match self.separation_job(target, active) {
            Ok(job) => Some(self.start_job(job)),
            Err(failure) => {
                self.deferred_events.push(SessionEvent::SeparationFailed {
                    track_name,
                    failure,
                });
                None
            }
        }
    }

    /// 分離のジョブを組み立てる。 プロセスを始めずに分かる失敗は、ここで返す。
    fn separation_job(
        &mut self,
        target: SeparationTarget,
        active: ActiveModel,
    ) -> Result<SeparationJob, SeparationFailure> {
        let registry = self.registry();
        let (Some(pcm), Some(info)) = (registry.pcm(&target.source), registry.get(&target.source))
        else {
            return Err(SeparationFailure::SourceUnreadable);
        };
        let (path, sample_rate, channels) = (info.path.clone(), info.sample_rate, info.channels);
        if let Some(failure) = input_failure(pcm.samples().len(), sample_rate, channels) {
            return Err(failure);
        }
        let intake = self
            .generated_intake()
            .ok_or(SeparationFailure::WriteFailed)?;
        Ok(SeparationJob {
            model: active.model,
            device: active.device,
            files: self.separation_model_files(),
            separator: Arc::clone(&self.config.vocal_separator),
            intake,
            order: Arc::clone(&self.separation_order),
            path,
            pcm,
            sample_rate,
            channels,
            on_cpu_after_gpu: AtomicBool::new(false),
            _model_use: self.hold_separation_model(active.model),
            target,
        })
    }

    /// 分離のジョブが順番を待って空振りした回数の累計 (テスト用)。
    #[cfg(test)]
    pub(crate) fn separation_waiting_for_test(&self) -> usize {
        self.separation_order.blocked.load(Ordering::SeqCst)
    }

    /// 自動で解析や分離を始める設定か。
    pub fn auto_analyzes(&self) -> bool {
        self.config.auto_analyze
    }

    /// 分離の終わりを反映する。 ドラッグの最中の結果は、確定するまで置いた音源を持ったまま待つ。 失敗は、
    /// 対象が最後に commit した版にあるときだけ知らせる。
    pub(crate) fn complete_separation(
        &mut self,
        target: &SeparationTarget,
        on_cpu_after_gpu: bool,
        output: SeparationOutput,
        events: &mut Vec<SessionEvent>,
    ) {
        match output {
            Ok(sources) => {
                let held = HeldSeparation {
                    target: target.clone(),
                    sources,
                    on_cpu_after_gpu,
                };
                if self.in_transaction() {
                    self.held_separation = Some(held);
                } else {
                    self.apply_separated(held);
                }
            }
            Err(SeparationStop::Failed(failure)) => {
                if has_target(self.committed_document(), target) {
                    events.push(SessionEvent::SeparationFailed {
                        track_name: target.track_name.clone(),
                        failure,
                    });
                }
            }
            // モデルの知らせは、ジョブの反映が出す
            Err(SeparationStop::Cancelled | SeparationStop::ModelBroken(_)) => {}
        }
    }

    /// ドラッグの終わりを待っていた結果を反映する (commit の後)。
    pub(crate) fn flush_held_separation(&mut self) {
        if let Some(held) = self.held_separation.take() {
            self.apply_separated(held);
        }
    }

    /// 最後に commit した版に対象がなければ、動いている分離をキャンセルする (版を積むたびに呼ぶ)。 版を積むと
    /// やり直す側が消えるので、結果を入れる先がなくなる。
    pub(crate) fn cancel_unreachable_separation(&self) {
        let document = self.committed_document();
        self.host
            .cancel_of::<SeparationJob>(|job| !has_target(document, &job.target));
    }

    /// 対象が最後に commit した版にあれば、2 つの結果を登録して、1 回の操作でトラックにし、そのボーカルを使う
    /// オリジナルボーカルの解析を始める (`analyze_separated_vocals`)。 なければ捨てる。
    fn apply_separated(&mut self, held: HeldSeparation) {
        let HeldSeparation {
            target, sources, ..
        } = held;
        if !has_target(self.committed_document(), &target) {
            return;
        }
        let vocals = self.accept_placed(sources.vocals);
        let instrumental = self.accept_placed(sources.instrumental);
        // 登録がなくなるのは差し替えだけで、差し替えはジョブも保留した結果も捨てる
        let (Some(vocals), Some(instrumental)) = (vocals, instrumental) else {
            tracing::warn!("a separated source is not registered");
            return;
        };
        let before = Arc::clone(self.committed_document());
        self.apply_now(&Command::ApplySeparation {
            track: target.track,
            source: target.source,
            vocals: vocals.source.hash,
            instrumental: instrumental.source.hash,
        });
        self.analyze_separated_vocals(&before, &vocals.source.hash);
    }

    /// 分離の反映の後、音源が `vocals` のオリジナルボーカルの解析を整える。 `before` は反映の前の版。 音源が替わった
    /// トラックは、前の音源の解析をやめる (自動の解析の設定によらない)。 設定 `auto_analyze` が有効なら、加わった
    /// トラックと音源が替わったトラックは解析済みでも、変わらないトラックは未解析のときだけ、解析を始める (参照切れと、
    /// 同じ組の解析が動いているトラックは `launch_analysis` が始めない)。 待ちの確認は呼び出し元がする。
    fn analyze_separated_vocals(&mut self, before: &Document, vocals: &SourceHash) {
        let found = separated_vocals(before, self.committed_document(), vocals);
        for &SeparatedVocal { track, change } in &found {
            if let VocalChange::Replaced { from } = change {
                let replaced = AnalysisSubject {
                    track,
                    source: from,
                    role: TrackRole::OriginalVocal,
                };
                self.host
                    .cancel_of::<AnalyzeJob>(|job| job.subject() == replaced);
            }
        }
        if !self.config.auto_analyze {
            return;
        }
        let mut started = false;
        for SeparatedVocal { track, change } in found {
            let analyzed = self
                .committed_document()
                .tracks()
                .iter()
                .any(|found| found.id == track && found.analysis.is_some());
            if change != VocalChange::Unchanged || !analyzed {
                started |= self.launch_analysis(track).is_some();
            }
        }
        if started {
            self.cancel_unreachable_analyses();
        }
    }
}

/// 版 `document` に、分離の対象のトラックと音源の組があるか。
fn has_target(document: &Document, target: &SeparationTarget) -> bool {
    document.tracks().iter().any(|track| {
        track.id == target.track
            && track.source == target.source
            && track.role == TrackRole::OriginalMix
    })
}
