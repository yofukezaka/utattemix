//! 編集セッション。 ドキュメント、ソースの登録簿、読み込みのジョブを持つ。

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
#[cfg(test)]
use vox_engine::EngineHandle;
use vox_engine::{AudioOutput, CpalOutput, DeviceInfo, EngineConfig};
use vox_io::{
    Decoder, DefaultDecoder, FileOps, LoadEnv, LoadError, LoadObserver, LoadRequest, RealFileOps,
};
use vox_model::{Document, SourceHash, TrackId, TrackRole, track_name_from_file_name};

use crate::audio_settings::{AudioSettings, BufferChoice, DeviceChoice, RateChoice};
use crate::command::Command;
use crate::job::{JobEntry, JobId, JobMessage, JobObserver, JobResult, JobStatus, run_job};
use crate::peaks::WaveformPeaks;
use crate::playback::{Notice, Playback};
use crate::registry::SourceRegistry;
use crate::settings_store::{RealSettingsFs, SettingsFs};

/// `poll` が UI スレッドに返す出来事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// 読み込みが完了し、トラックを加えた。
    TrackAdded(TrackId),
    /// 読み込みが失敗した (キャンセルは含まない)。
    LoadFailed(LoadError),
    /// 出力デバイスが 1 つもなく、ストリームを開けない。
    NoOutputDevice,
    /// デバイス `name` で、ストリームを開けない、または開いていたストリームがエラーになった。
    OutputUnusable { name: String },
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
    /// オーディオ出力 (既定は cpal の WASAPI)。 テストは偽のデバイスを与える。
    pub output: Arc<dyn AudioOutput>,
    /// 設定フォルダ (既定は `%LOCALAPPDATA%\Utattemix\`)。 `settings.json` を置く。
    pub settings_dir: PathBuf,
    /// 設定フォルダのファイル操作 (テストは偽の操作を与える)。
    pub settings_fs: Arc<dyn SettingsFs>,
    pub engine_config: EngineConfig,
}

/// 既定の設定フォルダ `%LOCALAPPDATA%\Utattemix\`。 値がなければ一時フォルダの下にする。
pub fn default_settings_dir() -> PathBuf {
    let base = match std::env::var_os("LOCALAPPDATA") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => std::env::temp_dir(),
    };
    base.join("Utattemix")
}

impl Default for SessionConfig {
    fn default() -> Self {
        SessionConfig {
            cache_dir: vox_io::default_cache_dir(),
            fs: Arc::new(RealFileOps),
            decoder: Arc::new(DefaultDecoder),
            observer_hook: None,
            output: Arc::new(CpalOutput::new()),
            settings_dir: default_settings_dir(),
            settings_fs: Arc::new(RealSettingsFs),
            engine_config: EngineConfig::default(),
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
    playback: Playback,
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
        let playback = Playback::new(&config);
        Session {
            config,
            playback,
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
                    self.playback
                        .track_added(&self.document, &self.registry, track_id);
                    events.push(SessionEvent::TrackAdded(track_id));
                }
                JobResult::Failed(error) => events.push(SessionEvent::LoadFailed(error)),
                JobResult::Cancelled => {}
            }
        }
        events.extend(self.playback.poll());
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

    // ---- 再生 ----

    /// 再生を始める。 範囲選択があればその範囲を、なければ再生位置から (終端なら先頭から) 再生する。
    pub fn play(&mut self) {
        self.playback.play();
    }

    pub fn pause(&mut self) {
        self.playback.pause();
    }

    pub fn stop(&mut self) {
        self.playback.stop();
    }

    /// 再生位置を秒で指定して動かす。
    pub fn seek(&mut self, seconds: f64) {
        self.playback.seek_seconds(seconds);
    }

    pub fn set_loop(&mut self, looping: bool) {
        self.playback.set_loop(looping);
    }

    /// 範囲選択 (秒)。 範囲指定再生に使う。 なければ `None`。
    pub fn set_selection(&mut self, selection: Option<(f64, f64)>) {
        self.playback.set_selection(selection);
    }

    /// 再生位置 (出力のフレーム番号)。
    pub fn playhead_frames(&self) -> u64 {
        self.playback.playhead_frames()
    }

    /// 再生位置 (秒)。
    pub fn playhead_seconds(&self) -> f64 {
        self.playback.playhead_frames() as f64 / f64::from(self.playback.output_rate())
    }

    pub fn is_playing(&self) -> bool {
        self.playback.is_playing()
    }

    pub fn is_looping(&self) -> bool {
        self.playback.is_looping()
    }

    /// 出力のサンプルレート (Hz)。
    pub fn output_rate(&self) -> u32 {
        self.playback.output_rate()
    }

    /// 出力のストリームを開いているか。
    pub fn output_open(&self) -> bool {
        self.playback.stream_open()
    }

    // ---- オーディオ設定 ----

    pub fn audio_settings(&self) -> &AudioSettings {
        self.playback.audio_settings()
    }

    pub fn output_devices(&self) -> &[DeviceInfo] {
        self.playback.device_list()
    }

    pub fn set_output_device(&mut self, device: DeviceChoice) {
        self.playback.set_device(device);
    }

    pub fn set_sample_rate(&mut self, rate: RateChoice) {
        self.playback.set_rate(rate);
    }

    pub fn set_buffer_size(&mut self, buffer: BufferChoice) {
        self.playback.set_buffer(buffer);
    }

    /// 出力デバイスの一覧を取り直す (設定画面を開いたとき)。
    pub fn refresh_output_devices(&mut self) {
        self.playback.refresh_devices();
    }

    /// ステータス表示に出す知らせ (種類と値)。
    pub fn status_notices(&self) -> Vec<Notice> {
        self.playback.status_notices()
    }

    // ---- テスト・診断用 ----

    /// ストリームを開く試みの回数。
    pub fn output_open_attempts(&self) -> usize {
        self.playback.open_attempts()
    }

    /// 送ったすべてのオーディオの要求の結果と、設定の書き込みが終わるまで待つ。
    ///
    /// テスト専用 (vox-app のテストが使うため公開している)。 30 秒待っても終わらなければ、パニックする。
    /// 画面の処理の中では呼ばない。
    #[doc(hidden)]
    pub fn wait_audio_idle(&mut self) {
        self.playback.wait_audio_idle();
    }

    /// 再生用スナップショットを作ったレンダリングの回数。
    pub fn render_count(&self) -> u64 {
        self.playback.render_count()
    }

    /// エンジンの操作口 (vox-core のテスト用)。 送ったメッセージの数え方や異常の検出を崩すため、
    /// テスト以外には公開しない。
    #[cfg(test)]
    pub fn engine_handle(&self) -> &EngineHandle {
        self.playback.engine_handle()
    }

    #[cfg(test)]
    pub(crate) fn playback(&self) -> &Playback {
        &self.playback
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
