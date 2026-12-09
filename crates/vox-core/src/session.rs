//! 編集セッション。 ドキュメント、ソースの登録簿、読み込みのジョブを持つ。

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
use vox_io::{
    Decoder, DefaultDecoder, FileOps, LoadEnv, LoadError, LoadObserver, LoadRequest, RealFileOps,
};
use vox_model::{Document, SourceHash, TrackId, TrackRole, track_name_from_file_name};

use crate::command::Command;
use crate::job::{JobEntry, JobId, JobMessage, JobObserver, JobResult, JobStatus, run_job};
use crate::peaks::WaveformPeaks;
use crate::registry::SourceRegistry;

/// `poll` が UI スレッドに返す出来事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// 読み込みが完了し、トラックを加えた。
    TrackAdded(TrackId),
    /// 読み込みが失敗した (キャンセルは含まない)。
    LoadFailed(LoadError),
}

/// ジョブごとに、テストが止まる偽の処理を差し込む口。 ジョブの開始時に `start_load` を呼んだスレッドで呼ばれ、
/// 返した受け手がジョブの進捗の通知のたびに呼ばれる。
pub type ObserverHook = Arc<dyn Fn(JobId) -> Arc<dyn LoadObserver> + Send + Sync>;

/// セッションの設定。
pub struct SessionConfig {
    pub cache_dir: PathBuf,
    pub fs: Arc<dyn FileOps>,
    pub decoder: Arc<dyn Decoder>,
    pub observer_hook: Option<ObserverHook>,
}

impl Default for SessionConfig {
    fn default() -> Self {
        SessionConfig {
            cache_dir: vox_io::default_cache_dir(),
            fs: Arc::new(RealFileOps),
            decoder: Arc::new(DefaultDecoder),
            observer_hook: None,
        }
    }
}

/// ジョブの識別子の採番。 アプリの実行中で一意にする (一時ファイル名に使うため、セッションをまたいで重ならない)。
static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);

/// 編集セッション。 UI スレッドから使う。
///
/// ドキュメントは不変の値で、`apply` が新しい版を作って差し替える。 ソースの登録簿はドキュメントの版に入れない。
/// 読み込みのジョブはワーカースレッドで動き、終わると結果をチャンネルで送る。 `poll` が終わった順に受け取って反映する。
pub struct Session {
    config: SessionConfig,
    document: Arc<Document>,
    registry: SourceRegistry,
    /// 実行中のジョブ (始めた順)。 終わったジョブは `poll` が結果を受け取るときに外す。
    jobs: Vec<JobEntry>,
    sender: Sender<JobMessage>,
    receiver: Receiver<JobMessage>,
}

impl Session {
    pub fn new(config: SessionConfig) -> Session {
        let (sender, receiver) = crossbeam_channel::unbounded();
        Session {
            config,
            document: Arc::new(Document::new()),
            registry: SourceRegistry::new(),
            jobs: Vec::new(),
            sender,
            receiver,
        }
    }

    pub fn document(&self) -> &Arc<Document> {
        &self.document
    }

    pub fn registry(&self) -> &SourceRegistry {
        &self.registry
    }

    /// コマンドを適用して、新しい版のドキュメントに差し替える。
    pub fn apply(&mut self, cmd: Command) {
        self.document = Arc::new(cmd.apply_to(&self.document));
    }

    /// 読み込みのジョブを始める。 ハッシュの計算、デコード、ピークの作成はワーカースレッドで動く。
    /// 完了すると、`poll` がトラックを加える。
    pub fn start_load(&mut self, role: TrackRole, path: PathBuf) -> JobId {
        let id = JobId(NEXT_JOB_ID.fetch_add(1, Ordering::SeqCst));
        let file_name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        let percent = Arc::new(AtomicU8::new(0));
        // テストの偽の処理はジョブを始めたスレッドで作るため、ジョブを始めた順に作られる
        let extra = self.config.observer_hook.as_ref().map(|hook| hook(id));
        let observer = JobObserver::new(Arc::clone(&cancel), Arc::clone(&percent), extra);
        let request = LoadRequest {
            path,
            cache_dir: self.config.cache_dir.clone(),
            job_id: id.0,
        };
        let env = LoadEnv {
            fs: Arc::clone(&self.config.fs),
            decoder: Arc::clone(&self.config.decoder),
        };
        let sender = self.sender.clone();
        let name_for_panic = file_name.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("load-job-{}", id.0))
            .spawn(move || {
                // ワーカーの panic は、そのジョブの失敗として報告する (アプリは落とさない)
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    run_job(&request, &env, &observer)
                }))
                .unwrap_or_else(|_| {
                    JobResult::Failed(LoadError::DecodeFailed {
                        file_name: name_for_panic,
                    })
                });
                let _ = sender.send(JobMessage { id, result });
            });
        let handle = match spawned {
            Ok(handle) => Some(handle),
            Err(_) => {
                // スレッドを作れなかったジョブも、失敗として `poll` に知らせる
                let _ = self.sender.send(JobMessage {
                    id,
                    result: JobResult::Failed(LoadError::DecodeFailed {
                        file_name: file_name.clone(),
                    }),
                });
                None
            }
        };
        self.jobs.push(JobEntry {
            id,
            role,
            file_name,
            cancel,
            percent,
            handle,
        });
        id
    }

    /// 終わったジョブを、終わった順に反映する。 UI スレッドから毎フレーム呼ぶ。 待たない。
    ///
    /// 完了したジョブはソースを登録し、トラックの追加のコマンドを適用する (`TrackAdded`)。 失敗は `LoadFailed`。
    /// キャンセルを要求したジョブは、トラックを加えず、出来事にもしない。 終わったジョブの行は消える。
    pub fn poll(&mut self) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        while let Ok(message) = self.receiver.try_recv() {
            let Some(position) = self.jobs.iter().position(|job| job.id == message.id) else {
                continue;
            };
            let entry = self.jobs.remove(position);
            if let Some(handle) = entry.handle {
                // 結果を送った後のスレッドは、すぐ終わる
                let _ = handle.join();
            }
            if entry.cancel.load(Ordering::SeqCst) {
                continue;
            }
            match message.result {
                JobResult::Loaded { source, pcm, peaks } => {
                    let hash = source.hash;
                    self.registry.register(source, pcm, peaks);
                    let track_id = self.document.next_track_id();
                    self.apply(Command::AddTrack {
                        role: entry.role,
                        source: hash,
                        name: track_name_from_file_name(&entry.file_name),
                    });
                    events.push(SessionEvent::TrackAdded(track_id));
                }
                JobResult::Failed(error) => events.push(SessionEvent::LoadFailed(error)),
                JobResult::Cancelled => {}
            }
        }
        events
    }

    /// 実行中のジョブの状態 (始めた順)。
    pub fn jobs(&self) -> Vec<JobStatus> {
        self.jobs
            .iter()
            .map(|job| JobStatus {
                id: job.id,
                file_name: job.file_name.clone(),
                percent: job.percent.load(Ordering::SeqCst),
            })
            .collect()
    }

    /// ジョブが 1 つ以上実行中か (終わったジョブも、`poll` が結果を受け取るまでは実行中に数える)。
    pub fn has_running_jobs(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// ジョブのキャンセルを要求する。 ジョブは次の通知の区切りで止まり、トラックを加えない。
    pub fn cancel_job(&mut self, id: JobId) {
        if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
            job.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// すべてのジョブをキャンセルし、終わる (一時ファイルの削除まで) のを待つ。 ウィンドウを閉じるときに使う。
    /// 結果は捨てる (トラックは加えない)。
    pub fn cancel_all_and_wait(&mut self) {
        for job in &self.jobs {
            job.cancel.store(true, Ordering::SeqCst);
        }
        for job in self.jobs.drain(..) {
            if let Some(handle) = job.handle {
                let _ = handle.join();
            }
        }
        while self.receiver.try_recv().is_ok() {}
    }

    /// ソースのサンプル (チャンネルを交互に並べた 32-bit float)。 キャッシュファイルのメモリマップを読む。
    pub fn source_samples(&self, hash: &SourceHash) -> Option<&[f32]> {
        self.registry.samples(hash)
    }

    pub fn peaks(&self, hash: &SourceHash) -> Option<&WaveformPeaks> {
        self.registry.peaks(hash)
    }
}

impl Drop for Session {
    /// 実行中のジョブにキャンセルを要求する (待たない)。
    fn drop(&mut self) {
        for job in &self.jobs {
            job.cancel.store(true, Ordering::SeqCst);
        }
    }
}
