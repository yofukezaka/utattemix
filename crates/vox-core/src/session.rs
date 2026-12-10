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
use crate::history::History;
use crate::job::{JobEntry, JobId, JobMessage, JobObserver, JobResult, JobStatus, run_job};
use crate::peaks::WaveformPeaks;
use crate::playback::{Notice, Playback};
use crate::registry::SourceRegistry;
use crate::settings_store::{RealSettingsFs, SettingsFs};

/// `poll` が UI スレッドに返す出来事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// トラックの追加を適用した (読み込みの完了と、`apply` の `Command::AddTrack`。 保留した追加は commit の後)。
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

/// 進行中のトランザクション。 `base` は始めたときの版 (履歴の現在の版と同じ)、`draft` は表示と再生に使う仮の版。
struct Transaction {
    track: TrackId,
    base: Arc<Document>,
    draft: Arc<Document>,
}

/// 編集セッション。 UI スレッドから使う。
///
/// ドキュメントは不変の値で、`apply` が新しい版を作って履歴に積む。 ソースの登録簿はドキュメントの版に入れない。
/// 読み込みのジョブはワーカースレッドで動き、終わると結果をチャンネルで送る。 `poll` が終わった順に受け取って反映する。
pub struct Session {
    config: SessionConfig,
    playback: Playback,
    /// 編集履歴。 現在の版が、最後に commit した版 (`committed_document`)。
    history: History,
    /// 進行中のトランザクション (ドラッグ)。
    transaction: Option<Transaction>,
    /// トランザクションの最中に受けたコマンドと、最中に完了した読み込みのトラックの追加 (受けた順)。
    /// commit の後に適用する。 破棄では捨てる。
    pending_commands: Vec<Command>,
    /// 保留していた追加を適用した結果の出来事。 次の `poll` が返す。
    deferred_events: Vec<SessionEvent>,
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
            history: History::new(Arc::new(Document::new())),
            transaction: None,
            pending_commands: Vec::new(),
            deferred_events: Vec::new(),
            registry: SourceRegistry::new(),
            jobs: Vec::new(),
            sender,
            receiver,
        }
    }

    /// 表示と再生に使う版。 トランザクションの最中は仮の版。
    pub fn document(&self) -> &Arc<Document> {
        match &self.transaction {
            Some(transaction) => &transaction.draft,
            None => self.history.current(),
        }
    }

    /// プロジェクトの長さ (秒)。 表示と再生に使う版 (`document`) の各トラックの終端の出力時刻
    /// (トラックのフレーム数 + 開始位置補正) ÷ トラックのサンプルレートの最大値。 最大値が 0 未満なら 0。
    /// トラックがなければ 0。
    pub fn project_seconds(&self) -> f64 {
        self.document()
            .tracks()
            .iter()
            .filter_map(|track| {
                let source = self.registry.get(&track.source)?;
                // 64 bit 整数の和が桁あふれしないよう 128 bit で足してから、浮動小数点数にする
                let end = i128::from(source.frames) + i128::from(track.offset);
                Some(end as f64 / f64::from(source.sample_rate))
            })
            .fold(0.0, f64::max)
    }

    /// 最後に commit した版 (仮の版を含めない)。 保存・自動保存・未保存の変更の判定はこの版を対象にする。
    pub fn committed_document(&self) -> &Arc<Document> {
        self.history.current()
    }

    pub fn registry(&self) -> &SourceRegistry {
        &self.registry
    }

    /// コマンドを適用して、新しい版を履歴に積む。 ドキュメントが変わらなければ (拒んだ場合と、同じ値の設定)
    /// 版を変えず `false` を返す。 新しいコマンドを積むと、Redo の履歴は捨てる。
    ///
    /// トランザクションの最中は、コマンドを適用せずに保留して `false` を返す (戻り値は保留したことを示し、
    /// ドキュメントが変わらなかったことを意味しない)。 保留したコマンドは、読み込みの完了によるトラックの追加と
    /// 合わせて、受けた順に commit の後に適用する (履歴はドラッグの commit → 保留した順)。 破棄では捨てる。
    pub fn apply(&mut self, cmd: Command) -> bool {
        if self.transaction.is_some() {
            self.pending_commands.push(cmd);
            return false;
        }
        self.apply_now(&cmd)
    }

    /// トランザクションの最中でないときに、コマンドを適用して履歴に積む。 版が変わったら再生に知らせる。
    ///
    /// トラックの追加は、読み込みの完了・保留した追加の適用・`apply` の直接の呼び出しのどれでも、同じに
    /// 再生へ知らせ、`TrackAdded` を次の `poll` が返す出来事に積む。
    fn apply_now(&mut self, cmd: &Command) -> bool {
        let old = Arc::clone(self.history.current());
        let Some(next) = cmd.apply_to(&old, &self.registry) else {
            return false;
        };
        let new = Arc::new(next);
        self.history.push(Arc::clone(&new));
        self.playback.document_changed(&old, &new, &self.registry);
        if matches!(cmd, Command::AddTrack { .. }) {
            self.deferred_events
                .push(SessionEvent::TrackAdded(old.next_track_id()));
        }
        true
    }

    // ---- Undo/Redo ----

    /// 1 つ前の版に戻す。 戻せなければ、トランザクションの最中は何もせず `false`。
    pub fn undo(&mut self) -> bool {
        self.move_in_history(History::undo)
    }

    /// 1 つ先の版に進める。 進められなければ、トランザクションの最中は何もせず `false`。
    pub fn redo(&mut self) -> bool {
        self.move_in_history(History::redo)
    }

    /// 履歴の現在の位置を `step` で動かし、版が変わったら再生に知らせる (トランザクションの最中は何もしない)。
    fn move_in_history(&mut self, step: fn(&mut History) -> bool) -> bool {
        if self.transaction.is_some() {
            return false;
        }
        let old = Arc::clone(self.history.current());
        if !step(&mut self.history) {
            return false;
        }
        let new = Arc::clone(self.history.current());
        self.playback.document_changed(&old, &new, &self.registry);
        true
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// 履歴の件数 (現在の版から Undo できる回数。 Redo の側を含めない)。
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    // ---- トランザクション (ドラッグ) ----

    /// `track` の設定を連続して変えるトランザクションを始める。 すでに最中、またはドキュメントにないトラックなら
    /// 始めずに `false`。
    pub fn begin_transaction(&mut self, track: TrackId) -> bool {
        let base = Arc::clone(self.history.current());
        if self.transaction.is_some() || !base.tracks().iter().any(|t| t.id == track) {
            return false;
        }
        self.transaction = Some(Transaction {
            track,
            draft: Arc::clone(&base),
            base,
        });
        true
    }

    /// トランザクションの最中に、対象のトラックの設定を変えるコマンドを適用して仮の版を作る。
    /// 最中でないとき、ほかのトラックへのコマンド、トラックの追加・削除は何もしない。
    pub fn update_transaction(&mut self, cmd: Command) {
        let Some(transaction) = &mut self.transaction else {
            return;
        };
        if cmd.setting_target() != Some(transaction.track) {
            return;
        }
        if let Some(next) = cmd.apply_to(&transaction.draft, &self.registry) {
            let old = std::mem::replace(&mut transaction.draft, Arc::new(next));
            self.playback
                .document_changed(&old, &transaction.draft, &self.registry);
        }
    }

    /// トランザクションを確定し、仮の版を 1 つの履歴として積む。 始めたときと同じ版なら積まず `false`。
    /// そのあと、保留していたコマンドを受けた順に適用する。 最中でなければ何もせず `false`。
    ///
    /// 確定で、表示と再生に使う版は変わらない (仮の版が履歴の現在の版になる) ため、確定そのものは再生に
    /// 知らせない。 保留していたコマンドの適用が、それぞれ知らせる。
    pub fn commit_transaction(&mut self) -> bool {
        let Some(transaction) = self.transaction.take() else {
            return false;
        };
        let changed = *transaction.draft != *transaction.base;
        if changed {
            self.history.push(transaction.draft);
        }
        self.flush_pending_commands();
        changed
    }

    /// トランザクションを commit せずに捨てる。 ドキュメントの差し替え (f006・f007) 専用。
    /// 保留したトラックの追加とコマンドも、適用せずに捨てる。 まだ `poll` が返していない
    /// 追加の出来事も捨てる。
    ///
    /// 表示と再生に使う版は仮の版から履歴の現在の版に戻るため、変わっていれば再生に知らせる。
    pub fn discard_transaction(&mut self) {
        let transaction = self.transaction.take();
        self.pending_commands.clear();
        self.deferred_events.clear();
        if let Some(transaction) = transaction
            && *transaction.draft != **self.history.current()
        {
            let current = Arc::clone(self.history.current());
            self.playback
                .document_changed(&transaction.draft, &current, &self.registry);
        }
    }

    pub fn in_transaction(&self) -> bool {
        self.transaction.is_some()
    }

    /// 保留していたコマンドを、受けた順に適用する。 履歴は 1 つずつ積む。
    fn flush_pending_commands(&mut self) {
        for cmd in std::mem::take(&mut self.pending_commands) {
            self.apply_now(&cmd);
        }
    }

    /// ドキュメントを `document` に、履歴を空にして差し替える (テスト用。 f006 の差し替えの代わり)。
    #[cfg(test)]
    pub(crate) fn reset_for_test(&mut self, document: Document) {
        self.transaction = None;
        self.pending_commands.clear();
        self.deferred_events.clear();
        self.history = History::new(Arc::new(document));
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
        let mut events = std::mem::take(&mut self.deferred_events);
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
                    let add = Command::AddTrack {
                        role: entry.role,
                        source: hash,
                        name: track_name_from_file_name(&entry.file_name),
                    };
                    if self.transaction.is_some() {
                        // ドラッグの最中は、ソースの登録だけを済ませ、追加は commit の後に適用する
                        self.pending_commands.push(add);
                        continue;
                    }
                    let added = self.apply_now(&add);
                    // 読み込みのファイル名から作る名前は空にならず、ソースは登録したばかりのため、追加は必ず成功する
                    debug_assert!(added, "読み込みの完了によるトラックの追加は必ず成功する");
                    // 追加の出来事 (`apply_now` が積む) を、ほかのジョブの結果との順番を保って返す
                    events.append(&mut self.deferred_events);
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
