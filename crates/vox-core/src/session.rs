//! 編集セッション。 ドキュメント、ソースの登録簿、読み込みのジョブを持つ。

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
#[cfg(test)]
use vox_engine::EngineHandle;
use vox_engine::{AudioOutput, CpalOutput, DeviceInfo, EngineConfig};
use vox_io::autosave_files::SessionDir;
use vox_io::project::{
    HistoryData, Migrations, SaveError, ensure_voxproj_suffix, has_voxproj_suffix,
};
use vox_io::{
    Decoder, DefaultDecoder, FileOps, LoadEnv, LoadError, LoadObserver, LoadRequest, RealFileOps,
};
use vox_model::{
    Document, Seconds, SourceFrame, SourceHash, TrackId, TrackRole, TrackTimebase, ViewSettings,
    track_name_from_file_name,
};

use crate::audio_settings::{AudioSettings, BufferChoice, DeviceChoice, RateChoice};
use crate::autosave::{AutosaveSession, AutosaveSnapshot, AutosaveStatus};
use crate::command::Command;
use crate::history::{History, VersionId};
use crate::job::{
    EntryKind, JobEntry, JobId, JobKind, JobMessage, JobObserver, JobResult, JobStatus, run_job,
};
use crate::logging;
use crate::peaks::WaveformPeaks;
use crate::playback::{Notice, Playback};
use crate::project_session::{
    OpenProgress, OpenRequest, OpenedBundle, ProjectOpenFailure, SaveJob, SaveOutcome, run_open,
    run_save,
};
use crate::recovery::LeftoverSession;
use crate::registry::{MissingKind, SourceRegistry};
use crate::relink::run_relink;
use crate::settings_store::{RealSettingsFs, SettingsFs};

/// `poll` が UI スレッドに返す出来事。
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// トラックの追加を適用した (読み込みの完了と、`apply` の `Command::AddTrack`。 保留した追加は commit の後)。
    TrackAdded(TrackId),
    /// 読み込みが失敗した (キャンセルは含まない)。
    LoadFailed(LoadError),
    /// 出力デバイスが 1 つもなく、ストリームを開けない。
    NoOutputDevice,
    /// デバイス `name` で、ストリームを開けない、または開いていたストリームがエラーになった。
    OutputUnusable { name: String },
    /// `path` (プロジェクトのフォルダ) への保存が成功した。
    ProjectSaved { path: PathBuf },
    /// `path` (プロジェクトのフォルダ) への保存が失敗した。 前回保存した内容は変わっていない。
    ProjectSaveFailed { path: PathBuf, error: SaveError },
    /// 保存先 `path` に別のプロジェクトがある。 何も書いていない。 UI が確認し、「上書きする」なら
    /// `save_project` を `confirm_overwrite: true` でもう一度呼ぶ。
    ProjectOverwriteConfirmNeeded { path: PathBuf },
    /// 開くジョブが完了し、ドキュメントなどを差し替えた。 `view` は開いたプロジェクトの表示設定
    /// (範囲の端に切り詰めた後の値)。
    ProjectOpened { path: PathBuf, view: ViewSettings },
    /// プロジェクトを開けなかった。 ドキュメントは変わっていない。
    ProjectOpenFailed {
        path: PathBuf,
        failure: ProjectOpenFailure,
    },
    /// 編集履歴を読み込めなかったため、編集履歴なしで開いた (`ProjectOpened` の直後に出る)。
    ProjectOpenedWithoutHistory,
    /// 復旧の開くジョブが完了し、ドキュメントなどを差し替えた。 `project_path` は元のプロジェクトのパス
    /// (一度も保存していなければ `None`)。 `view` は復旧した表示設定 (範囲の端に切り詰めた後の値)。
    ProjectRecovered {
        project_path: Option<PathBuf>,
        view: ViewSettings,
    },
    /// 再リンクが完了した (ソース `hash` のパスを `path` に変え、参照切れでなくなった)。
    RelinkCompleted { hash: SourceHash, path: PathBuf },
    /// 選んだファイル `path` の内容のハッシュがソース `hash` と違うため、再リンクしなかった。
    RelinkHashMismatch { hash: SourceHash, path: PathBuf },
    /// 選んだファイル `path` を読めない (I/O エラー) か、サンプルを用意できないため、再リンクしなかった。
    RelinkUnreadable { hash: SourceHash, path: PathBuf },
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
    /// プロジェクトのスキーマバージョンの移行関数の列 (既定は空。 現在の版は 1)。 テストが与える。
    pub migrations: Migrations,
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
            migrations: Migrations::default(),
        }
    }
}

/// プロジェクトのパスを持たない (一度も保存していない) ときの、ジョブの行の名前。
const UNTITLED_NAME: &str = "無題";

/// 自動保存を始めた時点の写し (最後に commit した版、編集履歴、登録簿のパス、表示設定)。
fn autosave_snapshot(
    history: &History,
    registry: &SourceRegistry,
    view: ViewSettings,
    project_path: Option<&Path>,
    relink_count: u64,
    saved_at: i64,
    schema_version: u32,
) -> AutosaveSnapshot {
    AutosaveSnapshot {
        version: history.current_id(),
        relink_count,
        versions: history.versions().to_vec(),
        position: history.position(),
        registry_sources: registry.all_sources(),
        view,
        project_path: project_path
            .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())),
        base_dir: std::env::current_dir().unwrap_or_default(),
        saved_at,
        schema_version,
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
    /// プロジェクトのパス。 一度も保存していない (開いてもいない) なら `None` (無題)。
    project_path: Option<PathBuf>,
    /// 最後に保存した (または開いた) ときの版の識別子。 現在の版の識別子と違えば未保存の変更あり。
    last_saved: VersionId,
    /// 実行中の保存 (同時に 1 つだけ)。
    saving: Option<Saving>,
    save_sender: Sender<SaveOutcome>,
    save_receiver: Receiver<SaveOutcome>,
    /// 開くジョブが完了したが、保存の最中か確認のダイアログの表示中のため、まだ差し替えていない中身。
    pending_replacement: Option<PendingReplacement>,
    /// 確認のダイアログの表示中 (`hold_replacement(true)`) は、差し替えを保留する。
    hold: bool,
    /// 編集履歴を読み込めなかったため、編集履歴なしで開いた状態か。
    history_lost: bool,
    /// 完了した再リンク (登録簿のパスの変更。 「音声を読み込む」による再リンクを含む) の回数。 差し替えでは戻さない。
    relink_count: u64,
    /// 最後に成功した保存を始めた時点 (開いた後・新規の後は差し替えた時点) の `relink_count`。
    /// 現在の値と違えば、その後に再リンクが完了しているので、未保存の変更あり。
    saved_relink_count: u64,
    /// 自動保存のセッション (f007)。 組み込んでいなければ自動保存しない。
    autosave: Option<AutosaveSession>,
    /// 自動保存が `project.json` に書く表示設定。 UI が変えるたびに `set_autosave_view` で知らせる。
    autosave_view: ViewSettings,
    /// 復旧の最中の状態 (開くジョブから、元のセッションのフォルダの扱いが決まるまで)。
    recovery: Option<Recovery>,
    /// 復旧した後で「最後に保存した版」を持たない状態か。 この間は、どの版でも未保存の変更あり。 次にプロジェクトの
    /// 保存に成功したとき、または開くジョブ (復旧を除く) の完了か新規プロジェクトで差し替えたときに終わる。
    recovered_dirty: bool,
}

/// 復旧の進み具合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecoveryPhase {
    /// 復旧の開くジョブの最中 (完了して、差し替えを保留している間を含む)。
    Opening,
    /// 開けた。 通常の自動保存の書き込みが終わるのを待って、強制の自動保存を始める。
    WaitingForForcedAutosave,
    /// 強制の自動保存の書き込みの最中。
    ForcedAutosaveInFlight,
}

/// 復旧の最中のセッション。 `dir` は元のセッションのフォルダと、開いたままの `session.lock`。
struct Recovery {
    job: JobId,
    leftover: LeftoverSession,
    dir: SessionDir,
    phase: RecoveryPhase,
}

/// 完了した開くジョブの中身と、開いたフォルダ。
struct PendingReplacement {
    bundle: Box<OpenedBundle>,
    dir: PathBuf,
    /// 復旧の開くジョブの完了か。 そうなら、元のプロジェクトのパス (一度も保存していなければ `None`)。
    recovered: Option<Option<PathBuf>>,
}

/// 実行中の保存。 `version` は保存を始めた時点の版 (最後に commit した版) の識別子、`relink_count` はそのときの
/// 完了した再リンクの回数。
struct Saving {
    dir: PathBuf,
    version: VersionId,
    relink_count: u64,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    pub fn new(config: SessionConfig) -> Session {
        let (sender, receiver) = crossbeam_channel::unbounded();
        let (save_sender, save_receiver) = crossbeam_channel::unbounded();
        let playback = Playback::new(&config);
        let history = History::new(Arc::new(Document::new()));
        // 起動時のトラックのない最初の版は、「最後に保存した版」と同じに扱う (未保存の変更なし)
        let last_saved = history.current_id();
        Session {
            config,
            playback,
            history,
            transaction: None,
            pending_commands: Vec::new(),
            deferred_events: Vec::new(),
            registry: SourceRegistry::new(),
            jobs: Vec::new(),
            sender,
            receiver,
            project_path: None,
            last_saved,
            saving: None,
            save_sender,
            save_receiver,
            pending_replacement: None,
            hold: false,
            history_lost: false,
            relink_count: 0,
            saved_relink_count: 0,
            autosave: None,
            autosave_view: ViewSettings::default(),
            recovery: None,
            recovered_dirty: false,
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
    pub fn project_seconds(&self) -> Seconds {
        self.document()
            .tracks()
            .iter()
            .filter_map(|track| {
                let source = self.registry.get(&track.source)?;
                // 64 bit 整数の和が桁あふれしないよう、`seconds_at_source` が 128 bit で足してから浮動小数点数にする
                Some(
                    TrackTimebase::new(source.sample_rate, track.offset)
                        .seconds_at_source(SourceFrame(source.frames.0)),
                )
            })
            .fold(Seconds(0.0), Seconds::max)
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
        self.last_saved = self.history.current_id();
    }

    /// 読み込みのジョブを始める。 ハッシュの計算、デコード、ピークの作成はワーカースレッドで動く。
    /// 完了すると、`poll` がトラックを加える。
    pub fn start_load(&mut self, role: TrackRole, path: PathBuf) -> JobId {
        let id = JobId(NEXT_JOB_ID.fetch_add(1, Ordering::SeqCst));
        tracing::info!(kind = %"load", job = id.0, path = %path.display(), "job started");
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
            path: path.clone(),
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
            .spawn(logging::inherit(move || {
                // ワーカーの panic は、そのジョブの失敗として報告する (アプリは落とさない)
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    run_job(&request, &env, &observer)
                }))
                .unwrap_or_else(|payload| {
                    logging::log_panic("load", payload.as_ref());
                    JobResult::Failed(LoadError::DecodeFailed {
                        file_name: name_for_panic,
                    })
                });
                let _ = sender.send(JobMessage { id, result });
            }));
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
            kind: EntryKind::Load { role, path },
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
        self.poll_saves(&mut events);
        self.pump_autosave();
        while let Ok(message) = self.receiver.try_recv() {
            let Some(position) = self.jobs.iter().position(|job| job.id == message.id) else {
                continue;
            };
            let entry = self.jobs.remove(position);
            if let Some(handle) = entry.handle {
                // 結果を送った後のスレッドは、すぐ終わる
                let _ = handle.join();
            }
            let kind = entry.kind.name();
            let job = message.id.0;
            let job_path = entry.kind.path().to_path_buf();
            if entry.cancel.load(Ordering::SeqCst) {
                tracing::info!(kind = %kind, job, path = %job_path.display(), "job cancelled");
                if self.is_recovery_job(message.id) {
                    self.recovery_cancelled();
                }
                continue;
            }
            match message.result {
                JobResult::Loaded { source, pcm, peaks } => {
                    tracing::info!(kind = %kind, job, path = %job_path.display(), "job completed");
                    let EntryKind::Load { role, .. } = entry.kind else {
                        continue;
                    };
                    let hash = source.hash;
                    // 参照切れのソースと同じハッシュなら、再リンクと同じ扱い (パスを変え、共有するトラックを鳴らす)
                    if self.registry.register_or_relink(source, pcm, peaks) {
                        self.source_relinked();
                    }
                    let add = Command::AddTrack {
                        role,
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
                JobResult::Failed(error) => {
                    tracing::warn!(
                        kind = %kind, job, path = %job_path.display(), error = ?error, "job failed"
                    );
                    events.push(SessionEvent::LoadFailed(error));
                }
                JobResult::Cancelled => {
                    tracing::info!(kind = %kind, job, path = %job_path.display(), "job cancelled");
                }
                JobResult::Relinked { source, pcm, peaks } => {
                    tracing::info!(kind = %kind, job, path = %job_path.display(), "job completed");
                    let hash = source.hash;
                    let path = source.path.clone();
                    // 「音声を読み込む」でこのソースの参照切れが解消済みなら、パスを変えない
                    if self.registry.relink(source, pcm, peaks) {
                        self.source_relinked();
                        events.push(SessionEvent::RelinkCompleted { hash, path });
                    }
                }
                JobResult::RelinkHashMismatch | JobResult::RelinkUnreadable => {
                    let error = match message.result {
                        JobResult::RelinkHashMismatch => "RelinkHashMismatch",
                        _ => "RelinkUnreadable",
                    };
                    tracing::warn!(
                        kind = %kind, job, path = %job_path.display(), error = %error, "job failed"
                    );
                    let EntryKind::Relink { hash, path } = entry.kind else {
                        continue;
                    };
                    // 解消済みのソースには、失敗を知らせない
                    if self.registry.missing(&hash).is_none() {
                        continue;
                    }
                    events.push(match message.result {
                        JobResult::RelinkHashMismatch => {
                            SessionEvent::RelinkHashMismatch { hash, path }
                        }
                        _ => SessionEvent::RelinkUnreadable { hash, path },
                    });
                }
                JobResult::ProjectOpened(bundle) => {
                    tracing::info!(kind = %kind, job, path = %job_path.display(), "job completed");
                    let EntryKind::OpenProject { dir } = entry.kind else {
                        continue;
                    };
                    let recovered = self
                        .recovery
                        .as_ref()
                        .filter(|recovery| recovery.job == message.id)
                        .map(|recovery| recovery.leftover.project_path.clone());
                    self.pending_replacement = Some(PendingReplacement {
                        bundle,
                        dir,
                        recovered,
                    });
                }
                JobResult::ProjectFailed(failure) => {
                    tracing::warn!(
                        kind = %kind, job, path = %job_path.display(), error = ?failure, "job failed"
                    );
                    let EntryKind::OpenProject { dir } = entry.kind else {
                        continue;
                    };
                    if self.is_recovery_job(message.id) {
                        let keep = failure == ProjectOpenFailure::NewerVersion;
                        self.recovery_failed(failure, dir, keep, &mut events);
                    } else {
                        events.push(SessionEvent::ProjectOpenFailed { path: dir, failure });
                    }
                }
                JobResult::ProjectAborted => {
                    tracing::warn!(
                        kind = %kind, job, path = %job_path.display(), error = %"ProjectAborted",
                        "job failed"
                    );
                    let EntryKind::OpenProject { dir } = entry.kind else {
                        continue;
                    };
                    let failure = ProjectOpenFailure::CannotOpen;
                    if self.is_recovery_job(message.id) {
                        // 読み取りの失敗ではないので、元のセッションのフォルダは消さずに残す
                        self.recovery_failed(failure, dir, true, &mut events);
                    } else {
                        events.push(SessionEvent::ProjectOpenFailed { path: dir, failure });
                    }
                }
            }
        }
        self.apply_pending_replacement(&mut events);
        // 復旧の開くジョブが完了して差し替えたなら、通常の自動保存の書き込みの最中でなければ強制の自動保存を始める
        self.advance_recovery();
        events.extend(self.playback.poll());
        events
    }

    /// 実行中のジョブの状態 (始めた順)。
    pub fn jobs(&self) -> Vec<JobStatus> {
        self.jobs
            .iter()
            .map(|job| JobStatus {
                id: job.id,
                kind: match job.kind {
                    EntryKind::Load { .. } => JobKind::Load,
                    EntryKind::OpenProject { .. } => JobKind::OpenProject,
                    EntryKind::Relink { .. } => JobKind::Relink,
                },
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
            // 結果は捨てるので、`poll` は書かない。 キャンセルして捨てたジョブとして、ここで 1 行ずつ書く
            tracing::info!(
                kind = %job.kind.name(),
                job = job.id.0,
                path = %job.kind.path().display(),
                "job cancelled"
            );
        }
        while self.receiver.try_recv().is_ok() {}
        self.pending_replacement = None;
        // 保存の最中なら、終わるのを待つ (結果は捨てる。 終了するときだけ使う)
        if let Some(saving) = self.saving.take()
            && let Some(handle) = saving.handle
        {
            let _ = handle.join();
        }
        while self.save_receiver.try_recv().is_ok() {}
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
    pub fn seek(&mut self, seconds: Seconds) {
        self.playback.seek_seconds(seconds);
    }

    pub fn set_loop(&mut self, looping: bool) {
        self.playback.set_loop(looping);
    }

    /// 範囲選択 (秒)。 範囲指定再生に使う。 なければ `None`。
    pub fn set_selection(&mut self, selection: Option<(Seconds, Seconds)>) {
        self.playback.set_selection(selection);
    }

    /// 再生位置 (出力のフレーム番号)。
    pub fn playhead_frames(&self) -> u64 {
        self.playback.playhead_frames()
    }

    /// 再生位置 (秒)。
    pub fn playhead_seconds(&self) -> Seconds {
        Seconds(self.playback.playhead_frames() as f64 / f64::from(self.playback.output_rate()))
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

    // ---- プロジェクト (保存・開く・新規) ----

    /// 保存を始める。 `dir` の名前が `.voxproj` で終わらなければ付ける。 保存の最中は何もせず `false`。
    ///
    /// 保存するのは、始めた時点の最後に commit した版 (トランザクションの仮の版を含めない)・編集履歴・
    /// 表示設定 `view`・ソースの登録簿の写しで、ワーカースレッドで書く。 保存先に別のプロジェクトがあり
    /// `confirm_overwrite` が `false` なら、何も書かずに `ProjectOverwriteConfirmNeeded` を返す。
    /// `base_dir` は、登録簿の相対パスを絶対パスにする基準のフォルダ。
    pub fn save_project(
        &mut self,
        dir: PathBuf,
        view: ViewSettings,
        base_dir: PathBuf,
        confirm_overwrite: bool,
    ) -> bool {
        if self.saving.is_some() {
            return false;
        }
        let dir = ensure_voxproj_suffix(&dir);
        let version = self.history.current_id();
        let job = SaveJob {
            dir: dir.clone(),
            current_project: self.project_path.clone(),
            confirm_overwrite,
            versions: self.history.versions().to_vec(),
            position: self.history.position(),
            registry_sources: self.registry.all_sources(),
            view,
            base_dir,
            fs: Arc::clone(&self.config.fs),
            schema_version: self.config.migrations.current_version(),
        };
        let sender = self.save_sender.clone();
        let panic_sender = self.save_sender.clone();
        let spawned = std::thread::Builder::new()
            .name("save-job".to_string())
            .spawn(logging::inherit(move || {
                // ワーカーの panic は、保存の失敗として報告する (アプリは落とさない)
                let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| run_save(job)))
                    .unwrap_or_else(|payload| {
                        logging::log_panic("save", payload.as_ref());
                        SaveOutcome::Failed(SaveError::WriteFailed)
                    });
                let _ = sender.send(outcome);
            }));
        let handle = match spawned {
            Ok(handle) => Some(handle),
            Err(_) => {
                let _ = panic_sender.send(SaveOutcome::Failed(SaveError::WriteFailed));
                None
            }
        };
        self.saving = Some(Saving {
            dir,
            version,
            relink_count: self.relink_count,
            handle,
        });
        true
    }

    /// 保存の最中か (終わった保存も、`poll` が結果を受け取るまでは最中に数える)。
    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// 保存の最中の保存先 (`.voxproj` を付けた後のパス)。
    pub fn saving_path(&self) -> Option<&Path> {
        self.saving.as_ref().map(|saving| saving.dir.as_path())
    }

    /// プロジェクトのパス。 一度も保存していない (開いてもいない) なら `None` (無題)。
    pub fn project_path(&self) -> Option<&Path> {
        self.project_path.as_deref()
    }

    /// 未保存の変更があるか。 最後に保存した (または開いた) ときの版の識別子と、現在の版の識別子が違えば `true`。
    /// 内容の等価では比べない (値を手で元に戻しただけなら別の版)。 Undo/Redo で保存したときの版そのものに戻れば `false`。
    /// 最後に成功した保存を始めた時点 (開いた後・新規の後は差し替えた時点) より後に再リンクが完了していれば `true`
    /// (保存の最中に完了した再リンクは、その保存の `sources` に含まれないため、保存の後も `true`)。
    pub fn is_dirty(&self) -> bool {
        self.recovered_dirty
            || self.history.current_id() != self.last_saved
            || self.relink_count != self.saved_relink_count
    }

    /// 保存のワーカーの結果を受け取って反映する。
    fn poll_saves(&mut self, events: &mut Vec<SessionEvent>) {
        while let Ok(outcome) = self.save_receiver.try_recv() {
            let Some(saving) = self.saving.take() else {
                continue;
            };
            if let Some(handle) = saving.handle {
                let _ = handle.join();
            }
            match outcome {
                SaveOutcome::Saved => {
                    // 保存を始めた時点の版を「最後に保存した版」にし、保存先を新しいプロジェクトのパスにする
                    self.last_saved = saving.version;
                    self.saved_relink_count = saving.relink_count;
                    self.project_path = Some(saving.dir.clone());
                    self.history_lost = false;
                    self.recovered_dirty = false;
                    tracing::info!(path = %saving.dir.display(), "project saved");
                    events.push(SessionEvent::ProjectSaved { path: saving.dir });
                }
                SaveOutcome::Failed(error) => {
                    tracing::warn!(
                        path = %saving.dir.display(), error = ?error, "project save failed"
                    );
                    events.push(SessionEvent::ProjectSaveFailed {
                        path: saving.dir,
                        error,
                    });
                }
                SaveOutcome::NeedsConfirmation => {
                    events.push(SessionEvent::ProjectOverwriteConfirmNeeded { path: saving.dir });
                }
            }
        }
    }

    /// 現在の版 (最後に commit した版) の識別子。
    pub fn current_version_id(&self) -> VersionId {
        self.history.current_id()
    }

    /// プロジェクトを開くジョブを始める。 保存の最中、開くジョブの最中、フォルダの名前が `.voxproj` で終わらない
    /// 場合は始めず `None` (名前が違う場合は `ProjectOpenFailed` を次の `poll` が返す)。
    pub fn open_project(&mut self, dir: PathBuf) -> Option<JobId> {
        if self.is_saving() || self.is_opening() {
            return None;
        }
        // 名前の確認は、この経路だけで行う (開くジョブ自体は名前を確かめない)
        if !has_voxproj_suffix(&dir) {
            self.deferred_events.push(SessionEvent::ProjectOpenFailed {
                path: dir,
                failure: ProjectOpenFailure::NotProjectFolderName,
            });
            return None;
        }
        Some(self.start_open(dir))
    }

    /// 開くジョブを始める (名前の確認なし)。
    fn start_open(&mut self, dir: PathBuf) -> JobId {
        let name = dir
            .file_name()
            .unwrap_or(dir.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.start_open_named(dir, name)
    }

    /// `dir` を開くジョブを、ステータス表示の行の名前 `name` で始める (f007 の復旧もこれを使う)。
    fn start_open_named(&mut self, dir: PathBuf, name: String) -> JobId {
        let id = JobId(NEXT_JOB_ID.fetch_add(1, Ordering::SeqCst));
        tracing::info!(kind = %"open_project", job = id.0, path = %dir.display(), "job started");
        let cancel = Arc::new(AtomicBool::new(false));
        let percent = Arc::new(AtomicU8::new(0));
        let extra = self.config.observer_hook.as_ref().map(|hook| hook(id));
        let progress = OpenProgress::new(Arc::clone(&cancel), Arc::clone(&percent), extra);
        let request = OpenRequest {
            dir: dir.clone(),
            cache_dir: self.config.cache_dir.clone(),
            job_id: id.0,
            env: LoadEnv {
                fs: Arc::clone(&self.config.fs),
                decoder: Arc::clone(&self.config.decoder),
            },
            migrations: self.config.migrations.clone(),
        };
        let sender = self.sender.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("open-job-{}", id.0))
            .spawn(logging::inherit(move || {
                // ワーカーの panic は、そのジョブの失敗として報告する (アプリは落とさない)
                let result =
                    std::panic::catch_unwind(AssertUnwindSafe(|| run_open(&request, &progress)))
                        .unwrap_or_else(|payload| {
                            logging::log_panic("open_project", payload.as_ref());
                            JobResult::ProjectAborted
                        });
                let _ = sender.send(JobMessage { id, result });
            }));
        let handle = match spawned {
            Ok(handle) => Some(handle),
            Err(_) => {
                let _ = self.sender.send(JobMessage {
                    id,
                    result: JobResult::ProjectAborted,
                });
                None
            }
        };
        self.jobs.push(JobEntry {
            id,
            kind: EntryKind::OpenProject { dir },
            file_name: name,
            cancel,
            percent,
            handle,
        });
        id
    }

    /// 開くジョブの最中か (完了して、差し替えを保留している間を含む)。
    pub fn is_opening(&self) -> bool {
        self.pending_replacement.is_some()
            || self
                .jobs
                .iter()
                .any(|job| matches!(job.kind, EntryKind::OpenProject { .. }))
    }

    /// 開くジョブが完了し、差し替えを保留している (保存の最中か、確認のダイアログの表示中) か。
    pub fn has_pending_replacement(&self) -> bool {
        self.pending_replacement.is_some()
    }

    /// 新規プロジェクト: トラックのないドキュメントと空の編集履歴に差し替える。 保存の最中と、開くジョブの最中は
    /// 何もせず `false`。
    pub fn new_project(&mut self) -> bool {
        if self.is_saving() || self.is_opening() {
            return false;
        }
        self.install(Document::new(), None, false, SourceRegistry::new(), None);
        true
    }

    /// 開くジョブの完了による差し替えを保留する (`true`) か、保留をやめる (`false`)。 確認のダイアログの表示中に使う。
    /// 保留をやめると、次の `poll` が (保存の最中でなければ) 差し替える。
    pub fn hold_replacement(&mut self, hold: bool) {
        self.hold = hold;
    }

    /// 保留している差し替えを、適用せずに捨てる (ウィンドウを閉じる操作を続けるとき)。
    pub fn discard_pending_replacement(&mut self) {
        self.pending_replacement = None;
    }

    /// 編集履歴を読み込めなかったため、編集履歴なしで開いた状態か。 次にプロジェクトの保存に成功したとき、
    /// 新規プロジェクトに差し替えたとき、開くジョブで差し替えたときに消える。
    pub fn opened_without_history(&self) -> bool {
        self.history_lost
    }

    /// 保留している差し替えを、保留をやめていて、保存の最中でもなければ適用する。
    fn apply_pending_replacement(&mut self, events: &mut Vec<SessionEvent>) {
        if self.hold || self.saving.is_some() {
            return;
        }
        let Some(PendingReplacement {
            bundle,
            dir,
            recovered,
        }) = self.pending_replacement.take()
        else {
            return;
        };
        let OpenedBundle {
            document,
            history,
            view,
            registry,
        } = *bundle;
        let lost = history.is_none();
        match recovered {
            Some(project_path) => {
                // 復旧: 元のプロジェクトに結び付け (セッションのフォルダのパスは使わない)、「最後に保存した版」を持たない
                self.install(document, history, lost, registry, project_path.clone());
                self.recovered_dirty = true;
                self.recovery_opened();
                events.push(SessionEvent::ProjectRecovered { project_path, view });
            }
            None => {
                self.install(document, history, lost, registry, Some(dir.clone()));
                events.push(SessionEvent::ProjectOpened { path: dir, view });
            }
        }
        if lost {
            events.push(SessionEvent::ProjectOpenedWithoutHistory);
        }
    }

    /// ドキュメント・編集履歴・ソースの登録簿・プロジェクトのパスを、まとめて差し替える (開く、新規プロジェクト)。
    ///
    /// 読み込みのジョブはキャンセルし、トランザクションと保留したコマンドは捨てる。 再生は止めて位置を 0 に戻し、
    /// 全トラックに新しい入力の版番号を振る。 差し替えた直後は未保存の変更なし。
    fn install(
        &mut self,
        document: Document,
        history: Option<HistoryData>,
        history_lost: bool,
        registry: SourceRegistry,
        project_path: Option<PathBuf>,
    ) {
        // 読み込みと再リンクのジョブはキャンセルする (差し替えた後のドキュメントにトラックを加えたり、パスを変えたりしない)
        for job in &self.jobs {
            if matches!(job.kind, EntryKind::Load { .. } | EntryKind::Relink { .. }) {
                job.cancel.store(true, Ordering::SeqCst);
            }
        }
        self.transaction = None;
        self.pending_commands.clear();
        // 差し替える前のドキュメントのトラックの識別子を持つ出来事は捨てる (開けなかった知らせは残す)
        self.deferred_events
            .retain(|event| matches!(event, SessionEvent::ProjectOpenFailed { .. }));
        self.history_lost = history_lost;
        // 差し替えた後の版を基準にする。 復旧の差し替えは、呼び出し側が直後に立てる
        self.recovered_dirty = false;
        self.history = match history {
            Some(data) => History::from_parts(
                data.versions.into_iter().map(Arc::new).collect(),
                data.current,
            ),
            None => History::new(Arc::new(document)),
        };
        self.registry = registry;
        self.project_path = project_path;
        self.last_saved = self.history.current_id();
        // 再リンクによる未保存の変更の判定の起点も、差し替えた時点にする
        self.saved_relink_count = self.relink_count;
        let current = Arc::clone(self.history.current());
        self.playback.document_replaced(&current, &self.registry);
    }

    // ---- 自動保存 (f007) ----

    /// 自動保存のセッションを組み込む。 変更の判定の基準は、組み込んだ時点の現在の版と再リンクの回数にする。
    pub fn attach_autosave(&mut self, mut autosave: AutosaveSession) {
        autosave.set_baseline(self.history.current_id(), self.relink_count);
        self.autosave = Some(autosave);
    }

    /// 自動保存が `project.json` に書く表示設定を知らせる。
    pub fn set_autosave_view(&mut self, view: ViewSettings) {
        self.autosave_view = view;
    }

    /// 自動保存の判定。 UI の描画のたびに (`poll` と同じ場所から) 呼ぶ。 書き込みの結果を受け取り、基準時刻から
    /// 60 秒以上たっていて変更があり、書き込みの最中でなければ、書き込みをワーカーで始める。
    pub fn autosave_tick(&mut self) {
        self.pump_autosave();
        let schema_version = self.config.migrations.current_version();
        let Session {
            autosave,
            history,
            registry,
            project_path,
            autosave_view,
            relink_count,
            ..
        } = self;
        let Some(autosave) = autosave else {
            return;
        };
        let version = history.current_id();
        let relinks = *relink_count;
        autosave.try_start(version, relinks, |saved_at| {
            autosave_snapshot(
                history,
                registry,
                *autosave_view,
                project_path.as_deref(),
                relinks,
                saved_at,
                schema_version,
            )
        });
    }

    /// 自動保存のワーカーの結果を受け取る。 復旧の強制の自動保存が終わっていれば、元のセッションのフォルダの
    /// 扱いを決め、まだ始めていなければ強制の自動保存を始める。
    fn pump_autosave(&mut self) {
        let forced = match &mut self.autosave {
            Some(autosave) => {
                autosave.poll();
                autosave.take_forced_result()
            }
            None => return,
        };
        if let Some(succeeded) = forced {
            self.finish_forced_autosave(succeeded);
        }
        self.advance_recovery();
    }

    /// 自動保存の状態。 自動保存を組み込んでいなければ `Ok`。
    pub fn autosave_status(&self) -> AutosaveStatus {
        self.autosave
            .as_ref()
            .map_or(AutosaveStatus::Ok, |autosave| autosave.status().clone())
    }

    /// 自動保存の回数 (セッションのフォルダに `project.json` を書いた回数)。
    pub fn autosave_count(&self) -> u64 {
        self.autosave.as_ref().map_or(0, AutosaveSession::count)
    }

    /// 自動保存の書き込みの試みの回数 (失敗を含む。 最中の判定は数えない)。
    pub fn autosave_attempts(&self) -> u64 {
        self.autosave.as_ref().map_or(0, AutosaveSession::attempts)
    }

    /// 起動の後に、セッションのフォルダか `session.lock` の作成を試み直した回数。
    pub fn autosave_prepare_retries(&self) -> u64 {
        self.autosave
            .as_ref()
            .map_or(0, AutosaveSession::prepare_retries)
    }

    /// 自動保存の書き込みの最中か (終わった書き込みも、`poll` が結果を受け取るまでは最中に数える)。
    pub fn autosave_in_flight(&self) -> bool {
        self.autosave
            .as_ref()
            .is_some_and(AutosaveSession::in_flight)
    }

    /// 自分のセッションのフォルダ。 まだ作っていなければ `None`。
    pub fn autosave_folder(&self) -> Option<PathBuf> {
        self.autosave
            .as_ref()
            .and_then(|autosave| autosave.folder().map(Path::to_path_buf))
    }

    /// 終了の 1 段目 (待たずに戻る)。 以後、通常の自動保存も復旧の強制の自動保存も新しく始めない。
    /// まだ決めていない残りのセッションと、復旧の開くジョブの最中・強制の自動保存を待っている間の元のセッションは、
    /// `session.lock` を閉じてフォルダを残す (開くジョブはキャンセルする)。 書き込みの最中のもの (通常の書き込みと、
    /// 強制の自動保存の書き込み) は続き、強制の自動保存が成功していれば、結果を受け取った `poll` が元のセッションの
    /// フォルダを消し、失敗していれば残す。
    pub fn begin_shutdown_autosave(&mut self) {
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        autosave.begin_shutdown();
        let in_flight = self
            .recovery
            .as_ref()
            .is_some_and(|recovery| recovery.phase == RecoveryPhase::ForcedAutosaveInFlight);
        if in_flight {
            return;
        }
        if let Some(recovery) = self.recovery.take() {
            // 開くジョブの最中なら、完了しても差し替えない
            self.cancel_job(recovery.job);
            if self
                .pending_replacement
                .as_ref()
                .is_some_and(|pending| pending.recovered.is_some())
            {
                self.pending_replacement = None;
            }
        }
    }

    /// 正常な終了の 2 段目: 自動保存の書き込みの最中ならその完了を待ってから、自分のセッションのフォルダを消す。
    /// 消せなくても知らせない。 以後、自動保存は何も始めない。 書き込みの最中に呼ぶと UI スレッドが止まる。
    ///
    /// アプリは、ジョブをキャンセルして終わるのを待ち、`begin_shutdown_autosave` を呼んでから、`autosave_in_flight` が
    /// `false` になるまで `poll` を続け、そのあとで本メソッドを呼ぶ。 1 段目を呼ばずに呼んでも、1 段目を先に行う。
    /// 強制の自動保存の書き込みの最中なら、終わるのを待ち、成功していれば元のセッションのフォルダを消し、失敗して
    /// いれば残す。
    pub fn shutdown_autosave(&mut self) {
        self.begin_shutdown_autosave();
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        let writing = self.recovery.take();
        autosave.shutdown();
        if let Some(mut recovery) = writing
            && autosave.take_forced_result() == Some(true)
        {
            autosave.remove_now(&mut recovery.dir);
        }
    }

    // ---- 異常終了で残った自動保存の復旧 (f007) ----

    /// いま提案するセッション。 復旧の最中、または提案するものがなければ `None`。
    pub fn pending_leftover(&self) -> Option<LeftoverSession> {
        if self.recovery.is_some() {
            return None;
        }
        self.autosave.as_ref()?.pending_leftover()
    }

    /// 提案したセッションを復旧する。 `leftover` の `project.json` と `history.bin` を、プロジェクトを開く
    /// (f006) のと同じ開くジョブで開く。 ジョブの行の名前は、`project_path` のフォルダ名 (`None` なら `無題`)。
    /// 開けたら、`project_path` のプロジェクトに結び付け (`None` ならプロジェクトのパスを持たず)、「最後に保存した版」を
    /// 持たない状態 (未保存の変更あり) にして `ProjectRecovered` を返し、直後に強制の自動保存をする。 強制の自動保存が
    /// 成功したら元のセッションのフォルダを消し、失敗したら残して `session.lock` を閉じる。
    ///
    /// 保存の最中、開くジョブの最中、復旧の最中、`leftover` が提案するセッションにない場合は始めず `None`。
    pub fn recover(&mut self, leftover: &LeftoverSession) -> Option<JobId> {
        if self.recovery.is_some() || self.is_saving() || self.is_opening() {
            return None;
        }
        let held = self.autosave.as_mut()?.take_leftover(&leftover.folder)?;
        let name = held
            .leftover
            .project_path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(
                || UNTITLED_NAME.to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
        let job = self.start_open_named(held.leftover.folder.clone(), name);
        self.recovery = Some(Recovery {
            job,
            leftover: held.leftover,
            dir: held.dir,
            phase: RecoveryPhase::Opening,
        });
        Some(job)
    }

    /// 提案したセッションを破棄する (フォルダをワーカーで消す)。 次の提案は `pending_leftover` で得る。
    pub fn discard_leftover(&mut self, leftover: &LeftoverSession) {
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        if let Some(held) = autosave.take_leftover(&leftover.folder) {
            autosave.spawn_cleanup(held.dir);
        }
    }

    /// まだ提案していない残りのセッションの `session.lock` を閉じる (フォルダは残す)。
    pub fn close_leftovers(&mut self) {
        if let Some(autosave) = &mut self.autosave {
            autosave.close_leftovers();
        }
    }

    /// 復旧の最中か (開くジョブから、元のセッションのフォルダの扱いが決まるまで)。
    pub fn recovery_in_progress(&self) -> bool {
        self.recovery.is_some()
    }

    /// 残ったセッションのフォルダを消すワーカーが動いているか。
    pub fn leftover_cleanup_running(&self) -> bool {
        self.autosave
            .as_ref()
            .is_some_and(AutosaveSession::cleanup_running)
    }

    fn is_recovery_job(&self, id: JobId) -> bool {
        self.recovery
            .as_ref()
            .is_some_and(|recovery| recovery.job == id)
    }

    /// 復旧の開くジョブをキャンセルした: ドキュメントは変えず、元のセッションのフォルダを残して `session.lock` を閉じ、
    /// 残りの提案もこの起動では出さない (それらの `session.lock` も閉じる)。
    fn recovery_cancelled(&mut self) {
        self.recovery = None;
        self.close_leftovers();
    }

    /// 復旧の開くジョブが失敗した。 `keep_folder` なら (アプリより新しい版、または読み取り以外の失敗: ワーカーの
    /// panic やスレッドを作れなかった場合) 元のセッションのフォルダを残して `session.lock` を閉じ、`failure` を知らせる。
    /// そうでなければ (`project.json` を読めない) `RecoveryBroken` を知らせ、フォルダを消す。 ドキュメントは変えない。
    /// 未保存の変更があれば (ジョブの最中に編集した場合)、その編集を確認なしに捨てないよう、残りの提案はこの起動では
    /// 出さない。
    fn recovery_failed(
        &mut self,
        failure: ProjectOpenFailure,
        folder: PathBuf,
        keep_folder: bool,
        events: &mut Vec<SessionEvent>,
    ) {
        let Some(recovery) = self.recovery.take() else {
            return;
        };
        if keep_folder {
            events.push(SessionEvent::ProjectOpenFailed {
                path: folder,
                failure,
            });
            // `recovery` を捨てて `session.lock` を閉じ、フォルダを残す
        } else {
            events.push(SessionEvent::ProjectOpenFailed {
                path: folder,
                failure: ProjectOpenFailure::RecoveryBroken,
            });
            if let Some(autosave) = &mut self.autosave {
                autosave.spawn_cleanup(recovery.dir);
            }
        }
        if self.is_dirty() {
            self.close_leftovers();
        }
    }

    /// 復旧の開くジョブの完了で差し替えた。 残りの提案はこの起動では出さない (それらの `session.lock` は閉じる)。
    fn recovery_opened(&mut self) {
        if let Some(recovery) = &mut self.recovery {
            recovery.phase = RecoveryPhase::WaitingForForcedAutosave;
        }
        self.close_leftovers();
    }

    /// 開けた後、通常の自動保存の書き込みが終わっていれば、強制の自動保存を始める (終わるまでは始めない)。
    fn advance_recovery(&mut self) {
        let schema_version = self.config.migrations.current_version();
        let Session {
            autosave,
            recovery,
            history,
            registry,
            project_path,
            autosave_view,
            relink_count,
            ..
        } = self;
        let (Some(autosave), Some(recovery)) = (autosave.as_mut(), recovery.as_mut()) else {
            return;
        };
        if recovery.phase != RecoveryPhase::WaitingForForcedAutosave {
            return;
        }
        let started = autosave.start_forced(|saved_at| {
            autosave_snapshot(
                history,
                registry,
                *autosave_view,
                project_path.as_deref(),
                *relink_count,
                saved_at,
                schema_version,
            )
        });
        if started {
            recovery.phase = RecoveryPhase::ForcedAutosaveInFlight;
        }
    }

    /// 強制の自動保存が終わった。 成功したら元のセッションのフォルダをワーカーで消し、失敗したら残して
    /// `session.lock` を閉じる (次回の起動で再び提案される)。
    fn finish_forced_autosave(&mut self, succeeded: bool) {
        let Some(recovery) = self.recovery.take() else {
            return;
        };
        if succeeded && let Some(autosave) = &mut self.autosave {
            autosave.spawn_cleanup(recovery.dir);
        }
    }

    // ---- 参照切れと再リンク ----

    /// 参照切れのソースの状態。 参照切れでない (サンプルを用意できた) か、登録していなければ `None`。
    pub fn missing_source(&self, hash: &SourceHash) -> Option<MissingKind> {
        self.registry.missing(hash).cloned()
    }

    /// 参照切れのソース `hash` を、`path` のファイルに再リンクするジョブを始める。 ファイルの内容のハッシュを
    /// 計算して `hash` と比べ、一致すれば f003 の読み込みと同じ仕組みでサンプルを用意する。 一致しなければ、その時点で
    /// ジョブを終える。 参照切れでないソース (登録していないものを含む) と、すでに同じソースの再リンクのジョブが
    /// 実行中のソースは、始めず `None`。
    ///
    /// 完了すると `poll` が、ソースのパスを `path` に変え (Undo/Redo の対象外)、そのソースを使うすべてのトラックを
    /// 鳴らし、`RelinkCompleted` を返す。 以後は未保存の変更あり。 キャンセルしたジョブは何も変えない。
    pub fn start_relink(&mut self, hash: SourceHash, path: PathBuf) -> Option<JobId> {
        if self.registry.missing(&hash).is_none() || self.relink_running(&hash) {
            return None;
        }
        let id = JobId(NEXT_JOB_ID.fetch_add(1, Ordering::SeqCst));
        tracing::info!(kind = %"relink", job = id.0, path = %path.display(), "job started");
        let file_name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        let percent = Arc::new(AtomicU8::new(0));
        let extra = self.config.observer_hook.as_ref().map(|hook| hook(id));
        let observer = JobObserver::new(Arc::clone(&cancel), Arc::clone(&percent), extra);
        let request = LoadRequest {
            path: path.clone(),
            cache_dir: self.config.cache_dir.clone(),
            job_id: id.0,
        };
        let env = LoadEnv {
            fs: Arc::clone(&self.config.fs),
            decoder: Arc::clone(&self.config.decoder),
        };
        let sender = self.sender.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("relink-job-{}", id.0))
            .spawn(logging::inherit(move || {
                // ワーカーの panic は、そのジョブの失敗 (読めない) として報告する (アプリは落とさない)
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    run_relink(&request, &env, &observer, hash)
                }))
                .unwrap_or_else(|payload| {
                    logging::log_panic("relink", payload.as_ref());
                    JobResult::RelinkUnreadable
                });
                let _ = sender.send(JobMessage { id, result });
            }));
        let handle = match spawned {
            Ok(handle) => Some(handle),
            Err(_) => {
                let _ = self.sender.send(JobMessage {
                    id,
                    result: JobResult::RelinkUnreadable,
                });
                None
            }
        };
        self.jobs.push(JobEntry {
            id,
            kind: EntryKind::Relink { hash, path },
            file_name,
            cancel,
            percent,
            handle,
        });
        Some(id)
    }

    /// ソース `hash` の再リンクのジョブが実行中か (終わったジョブも、`poll` が結果を受け取るまでは実行中に数える)。
    pub fn relink_running(&self, hash: &SourceHash) -> bool {
        self.jobs.iter().any(
            |job| matches!(&job.kind, EntryKind::Relink { hash: target, .. } if target == hash),
        )
    }

    /// 参照切れのソースのパスを変えて、サンプルを用意できた (再リンクが完了した) ときの後始末。 再リンクの回数を
    /// 数え (未保存の変更の判定)、そのソースを使うトラックが鳴るよう、再生用スナップショットを作り直す。
    fn source_relinked(&mut self) {
        self.relink_count += 1;
        // 版は変わらない。 参照切れで再生用の入力を持たなかったトラックだけが、新しく入力を持つ
        let document = Arc::clone(self.document());
        self.playback
            .document_changed(&document, &document, &self.registry);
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

    /// レンダリングキャッシュにセグメントがあるソースの集合 (vox-core のテスト用)。
    #[cfg(test)]
    pub(crate) fn cached_render_sources(&self) -> std::collections::HashSet<vox_model::SourceHash> {
        self.playback.cached_render_sources()
    }

    /// エンジンの操作口 (vox-core のテスト用)。 送ったメッセージの数え方や異常の検出を崩すため、
    /// テスト以外には公開しない。
    #[cfg(test)]
    pub fn engine_handle(&self) -> &EngineHandle {
        self.playback.engine_handle()
    }

    /// 編集履歴のすべての版 (古い順) と、現在の版の位置 (テスト用)。
    #[cfg(test)]
    pub(crate) fn history_parts(&self) -> (Vec<Arc<Document>>, usize) {
        (self.history.versions().to_vec(), self.history.position())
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
