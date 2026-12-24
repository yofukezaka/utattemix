//! 参照切れのソースの再リンクのジョブの定義。 選んだファイルの内容のハッシュを計算してソースのハッシュと比べ、
//! 一致すれば f003 の読み込みと同じ仕組みでサンプルと波形ピークを用意する。

use std::path::{Path, PathBuf};

use vox_io::{
    Flow, LoadEnv, LoadObserver, LoadOutcome, LoadRequest, PcmMap, Stage, load_source_expecting,
};
use vox_model::{Source, SourceHash};

use crate::files_in_use::{FilesInUse, ReadingGuard};
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome, file_name_of};
use crate::peaks::WaveformPeaks;
use crate::session::{Session, SessionEvent};

/// 再リンクのジョブの結果。
// `PcmMap` が保護を持つようになって大きくなった。 結果は 1 つのジョブにつき 1 回だけ受け渡すので、箱にはしない
#[allow(clippy::large_enum_variant)]
pub(crate) enum RelinkOutput {
    /// ハッシュが一致し、サンプルを用意できた。
    Relinked {
        source: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
    },
    /// 選んだファイルの内容のハッシュが、ソースのハッシュと違う。
    HashMismatch,
    /// 選んだファイルを読めない (I/O エラー) か、サンプルを用意できない (panic とスレッドを作れなかった場合を含む)。
    Unreadable,
    /// キャンセルで止まった。
    Cancelled,
}

/// 参照切れのソース `hash` を、`path` のファイルに再リンクするジョブ。
pub(crate) struct RelinkJob {
    hash: SourceHash,
    path: PathBuf,
    cache_dir: PathBuf,
    env: LoadEnv,
    file_name: String,
    /// 読むファイルを使用中にする印。 定義が持つので、結果の反映が済むまで残る。
    _reading: ReadingGuard,
}

impl RelinkJob {
    pub(crate) fn new(
        hash: SourceHash,
        path: PathBuf,
        cache_dir: PathBuf,
        env: LoadEnv,
        files_in_use: &FilesInUse,
    ) -> RelinkJob {
        let file_name = file_name_of(&path);
        let reading = files_in_use.reading(&path);
        RelinkJob {
            hash,
            path,
            cache_dir,
            env,
            file_name,
            _reading: reading,
        }
    }

    /// 再リンクするソースのハッシュ。
    pub(crate) fn hash(&self) -> SourceHash {
        self.hash
    }
}

impl JobDefinition for RelinkJob {
    type Output = RelinkOutput;

    fn kind(&self) -> JobKind {
        JobKind::Relink
    }

    fn row_name(&self) -> String {
        self.file_name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.path
    }

    fn thread_prefix(&self) -> &'static str {
        "relink-job"
    }

    /// ハッシュ、デコード、ピーク (重み 1 ずつ)。
    fn stages(&self) -> Vec<f64> {
        vec![1.0, 1.0, 1.0]
    }

    /// ハッシュの計算の後で一致しなければ、その時点でジョブを終える (デコードもキャッシュファイルの書き込みも
    /// しない)。 ファイルを読めない (I/O エラー)、サンプルを用意できない場合は `Unreadable`。
    fn run(&self, ctx: &JobContext) -> RelinkOutput {
        let request = LoadRequest {
            path: self.path.clone(),
            cache_dir: self.cache_dir.clone(),
            job_id: ctx.id().0,
            pcm_created: ctx.cache_grew(),
        };
        let observer = ctx.observer(0);
        match load_source_expecting(&request, &self.env, &observer, Some(self.hash)) {
            Err(_) => RelinkOutput::Unreadable,
            Ok(LoadOutcome::Cancelled) => RelinkOutput::Cancelled,
            Ok(LoadOutcome::HashMismatch { .. }) => RelinkOutput::HashMismatch,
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
                    return RelinkOutput::Cancelled;
                }
                match WaveformPeaks::build(pcm.samples(), info.channels, &observer) {
                    Some(peaks) => RelinkOutput::Relinked {
                        source: info,
                        pcm,
                        peaks,
                    },
                    None => RelinkOutput::Cancelled,
                }
            }
        }
    }

    fn on_panic(&self) -> RelinkOutput {
        RelinkOutput::Unreadable
    }

    fn on_spawn_failed(&self) -> RelinkOutput {
        RelinkOutput::Unreadable
    }

    fn outcome(&self, output: &RelinkOutput) -> JobOutcome {
        match output {
            RelinkOutput::Relinked { .. } => JobOutcome::Completed,
            RelinkOutput::HashMismatch => JobOutcome::Failed("RelinkHashMismatch".to_string()),
            RelinkOutput::Unreadable => JobOutcome::Failed("RelinkUnreadable".to_string()),
            RelinkOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        _id: JobId,
        output: RelinkOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        let hash = self.hash;
        let path = self.path.clone();
        match output {
            RelinkOutput::Relinked { source, pcm, peaks } => {
                session.complete_relink(source, pcm, peaks, events);
            }
            // 解消済みのソースには、失敗を知らせない
            RelinkOutput::HashMismatch | RelinkOutput::Unreadable
                if session.registry().missing(&hash).is_none() => {}
            RelinkOutput::HashMismatch => {
                events.push(SessionEvent::RelinkHashMismatch { hash, path });
            }
            RelinkOutput::Unreadable => {
                events.push(SessionEvent::RelinkUnreadable { hash, path });
            }
            RelinkOutput::Cancelled => {}
        }
    }
}
