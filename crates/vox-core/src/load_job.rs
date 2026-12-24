//! 読み込みのジョブの定義。 ハッシュの計算、デコードとキャッシュファイルの書き込み、波形ピークの作成を、
//! 1 つのバックグラウンドのジョブとして実行する。 進捗・キャンセル・panic の捕捉・結果の受け渡しは、共通の部品
//! (`JobDefinition`・`JobContext`) が行う。

use std::path::{Path, PathBuf};

use vox_io::{
    Flow, LoadEnv, LoadError, LoadObserver, LoadOutcome, LoadRequest, PcmMap, Stage, load_source,
};
use vox_model::{Source, TrackRole};

use crate::files_in_use::{FilesInUse, ReadingGuard};
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome, file_name_of};
use crate::peaks::WaveformPeaks;
use crate::session::{Session, SessionEvent};

/// 読み込みのジョブの結果。
pub(crate) enum LoadOutput {
    /// 読み込みが完了した。
    Loaded {
        source: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
    },
    /// 失敗した (panic とスレッドを作れなかった場合を含む)。
    Failed(LoadError),
    /// キャンセルで止まった。
    Cancelled,
}

/// 読み込みのジョブ。 完了したら、`role` のトラックを加える。
pub(crate) struct LoadJob {
    role: TrackRole,
    path: PathBuf,
    cache_dir: PathBuf,
    env: LoadEnv,
    file_name: String,
    /// 読むファイルを使用中にする印。 定義が持つので、結果の反映が済むまで残る。
    _reading: ReadingGuard,
}

impl LoadJob {
    pub(crate) fn new(
        role: TrackRole,
        path: PathBuf,
        cache_dir: PathBuf,
        env: LoadEnv,
        files_in_use: &FilesInUse,
    ) -> LoadJob {
        let file_name = file_name_of(&path);
        let reading = files_in_use.reading(&path);
        LoadJob {
            role,
            path,
            cache_dir,
            env,
            file_name,
            _reading: reading,
        }
    }

    fn failed(&self) -> LoadOutput {
        LoadOutput::Failed(LoadError::DecodeFailed {
            file_name: self.file_name.clone(),
        })
    }
}

impl JobDefinition for LoadJob {
    type Output = LoadOutput;

    fn kind(&self) -> JobKind {
        JobKind::Load
    }

    fn row_name(&self) -> String {
        self.file_name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.path
    }

    fn thread_prefix(&self) -> &'static str {
        "load-job"
    }

    /// ハッシュ、デコード、ピーク (重み 1 ずつ)。
    fn stages(&self) -> Vec<f64> {
        vec![1.0, 1.0, 1.0]
    }

    /// ハッシュの計算とデコード (`load_source`) の後、波形ピークを作る。
    fn run(&self, ctx: &JobContext) -> LoadOutput {
        let request = LoadRequest {
            path: self.path.clone(),
            cache_dir: self.cache_dir.clone(),
            job_id: ctx.id().0,
            pcm_created: ctx.cache_grew(),
        };
        let observer = ctx.observer(0);
        match load_source(&request, &self.env, &observer) {
            Err(error) => LoadOutput::Failed(error),
            Ok(LoadOutcome::Cancelled) => LoadOutput::Cancelled,
            // 期待するハッシュを渡さない読み込みでは起きない
            Ok(LoadOutcome::HashMismatch { .. }) => LoadOutput::Cancelled,
            Ok(LoadOutcome::Loaded {
                info,
                pcm,
                touch_failed,
                ..
            }) => {
                if touch_failed {
                    tracing::warn!(path = %self.path.display(), "cache file time not updated");
                }
                // ピークの段階の開始を通知する (ここで止められる)
                if observer.progress(Stage::Peaks, 0.0) == Flow::Cancel {
                    return LoadOutput::Cancelled;
                }
                match WaveformPeaks::build(pcm.samples(), info.channels, &observer) {
                    Some(peaks) => LoadOutput::Loaded {
                        source: info,
                        pcm,
                        peaks,
                    },
                    None => LoadOutput::Cancelled,
                }
            }
        }
    }

    fn on_panic(&self) -> LoadOutput {
        self.failed()
    }

    fn on_spawn_failed(&self) -> LoadOutput {
        self.failed()
    }

    fn outcome(&self, output: &LoadOutput) -> JobOutcome {
        match output {
            LoadOutput::Loaded { .. } => JobOutcome::Completed,
            LoadOutput::Failed(error) => JobOutcome::Failed(format!("{error:?}")),
            LoadOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: LoadOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        match output {
            LoadOutput::Loaded { source, pcm, peaks } => {
                session.complete_load(self.role, &self.file_name, source, pcm, peaks, events);
            }
            LoadOutput::Failed(error) => events.push(SessionEvent::LoadFailed(error)),
            LoadOutput::Cancelled => {}
        }
    }
}
