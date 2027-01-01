//! 自動保存のセッション (f007)。 変更があれば 60 秒ごとに、ドキュメントと編集履歴を自動保存のフォルダの下の
//! 自分のセッションのフォルダに書く。 書き込みはワーカースレッドで行い、UI を止めない。
//! ユーザー向けの文は持たず、状態の種類だけを返す (文は vox-app が組み立てる)。

use std::collections::HashSet;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};
use vox_io::FileOps;
use vox_io::autosave_files::{AutosaveFiles, AutosaveFs, SessionDir, session_json};
use vox_io::project::{serialize_history, serialize_project};
use vox_io::source_files::{
    CopyOutcome, SOURCES_DIR, SourceFile, copy_source_file, source_file_path,
};
use vox_model::{
    AnalysisFrames, Document, PitchMarks, PitchMarksHash, SongAlignmentRecord, Source, SourceHash,
    ViewSettings, VocalAlignment,
};

use crate::analysis_store::referenced_hashes;
use crate::clock::Clock;
use crate::history::VersionId;
use crate::logging;
use crate::project_session::{
    build_project_data, folder_key, lock_folder, referenced_source_hashes, same_folder,
};
use crate::recovery::{self, Held, LeftoverSession};

/// 自動保存の間隔 (ナノ秒)。
pub const AUTOSAVE_INTERVAL_NS: u64 = 60_000_000_000;

/// 自動保存の状態。 失敗の文は vox-app が持つ。 `dir` は自動保存のフォルダ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutosaveStatus {
    /// 失敗していない。
    Ok,
    /// セッションのフォルダと `session.lock` はあるが、3 つのファイルを書けなかった。
    WriteFailed { dir: PathBuf },
    /// セッションのフォルダか `session.lock` を作れなかった。
    PrepareFailed { dir: PathBuf },
}

/// 既定の自動保存のフォルダ `<local_app_data>\Utattemix\autosave`。
pub fn default_autosave_dir(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Utattemix").join("autosave")
}

/// `saved_at` (Unix 秒) を、時差 `offset_seconds` (UTC からの秒) のローカル時刻の `YYYY-MM-DD HH:MM:SS` にする。
/// 年は 4 桁で、10000 年以降は桁数をそのまま増やす。
pub fn format_saved_at(saved_at: i64, offset_seconds: i32) -> String {
    const SECONDS_PER_DAY: i64 = 86_400;
    let local = saved_at.saturating_add(i64::from(offset_seconds));
    let days = local.div_euclid(SECONDS_PER_DAY);
    let seconds_of_day = local.rem_euclid(SECONDS_PER_DAY);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        seconds_of_day / 3600,
        seconds_of_day % 3600 / 60,
        seconds_of_day % 60
    )
}

/// 1970-01-01 からの日数を、グレゴリオ暦の (年, 月, 日) にする。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// 自動保存を始めた時点の写し。 ワーカーに渡す。
pub(crate) struct AutosaveSnapshot {
    /// 始めた時点の現在の版 (最後に commit した版) の識別子。
    pub(crate) version: VersionId,
    /// 始めた時点の、完了した再リンクの回数。
    pub(crate) relink_count: u64,
    /// 編集履歴のすべての版 (古い順) と、現在の版の位置。
    pub(crate) versions: Vec<Arc<Document>>,
    pub(crate) position: usize,
    /// 編集履歴のどれかの版が参照する解析結果 (保持の場所が持つものだけ。 `Arc` の複製で、エンコードはワーカーが行う)。
    pub(crate) analysis: Vec<Arc<AnalysisFrames>>,
    /// 編集履歴のどれかの版が参照する組のピッチマーク (保持の場所が持つものだけ。 `Arc` の複製で、エンコードはワーカーが行う。
    /// `PitchMarksHash` の昇順)。
    pub(crate) pitch_marks: Vec<(Arc<PitchMarks>, PitchMarksHash)>,
    /// 編集履歴のどれかの版にある組の、歌い出しを試した結果。
    pub(crate) vocal_alignments: Vec<VocalAlignment>,
    /// 編集履歴のどれかの版にある曲の、位置合わせを試した結果。
    pub(crate) song_alignments: Vec<SongAlignmentRecord>,
    /// ソースの登録簿の全ソースの写し。
    pub(crate) registry_sources: Vec<Source>,
    /// 中に置く音源 (`generated_sources`。 復旧の強制の自動保存は、版が参照しなくても、元のセッションから読んでいる
    /// ものも含む)。 読む場所がプロジェクトにも自分のセッションにもないものを、セッションに写す。
    pub(crate) sources: Vec<SourceFile>,
    /// `sources\` のファイル操作。
    pub(crate) source_fs: Arc<dyn FileOps>,
    /// 強制の自動保存で、消す予定の元のセッションのフォルダ。
    pub(crate) origin: Option<PathBuf>,
    pub(crate) view: ViewSettings,
    /// 元のプロジェクトのフォルダ。 一度も保存していなければ `None`。
    pub(crate) project_path: Option<PathBuf>,
    /// 相対パスを絶対パスにする基準のフォルダ。
    pub(crate) base_dir: PathBuf,
    /// 始めた時点の壁時計の時刻 (Unix 秒。 1 秒未満は切り捨て)。
    pub(crate) saved_at: i64,
    /// 書くスキーマバージョン (`Migrations::current_version`)。
    pub(crate) schema_version: u32,
}

/// 成功した自動保存 1 回の内容。 掃除が、残すものを決めるのに使う。
pub(crate) struct AutosavedSources {
    /// その自動保存が `session.json` に書いた、プロジェクトのフォルダ。
    pub(crate) project_path: Option<PathBuf>,
    /// 始めた時点の、中に置く音源の読む場所。
    pub(crate) places: Vec<SourceFile>,
    /// 書いた編集履歴の版が参照するすべての音源 (印の有無、参照切れによらない)。
    pub(crate) referenced: HashSet<SourceHash>,
}

/// ワーカーの結果の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteResult {
    Written,
    WriteFailed,
    PrepareFailed,
}

/// ワーカーが送る結果。 成功したときに、書いた版を基準にするため、写しの版と再リンクの回数を持つ。
struct WriteOutcome {
    result: WriteResult,
    version: VersionId,
    relink_count: u64,
    /// 復旧の強制の自動保存か。
    forced: bool,
    /// セッションの `sources\` に写し終えた音源と、写した元の場所。 書き込みに失敗しても入る。
    copied: Vec<SourceFile>,
    /// 元のセッションのフォルダ (`origin`) の下から読んでいて、写せなかった音源があるか。
    left_in_origin: bool,
}

/// 自動保存のセッション。 UI スレッドから使う。
pub struct AutosaveSession {
    root: PathBuf,
    clock: Arc<dyn Clock>,
    fs: Arc<dyn AutosaveFs>,
    /// セッションのフォルダの名前 (衝突の番号を付ける前)。 起動時刻の Unix ミリ秒とプロセス ID。
    folder_name: String,
    /// 自分のセッションのフォルダと `session.lock`。 書き込みの最中はワーカーが持つ。
    dir: Arc<Mutex<SessionDir>>,
    /// 判定の基準時刻 (単調な時刻のナノ秒)。
    base_ns: u64,
    status: AutosaveStatus,
    /// 最後に成功した自動保存で書いた版の識別子と、その自動保存を始めた時点の再リンクの回数。
    last_version: Option<VersionId>,
    last_relink_count: u64,
    count: u64,
    attempts: u64,
    prepare_retries: u64,
    /// `session.lock` を開いているか (書き込みの最中でないときの写し)。
    ready: bool,
    folder: Option<PathBuf>,
    in_flight: Option<JoinHandle<()>>,
    sender: Sender<WriteOutcome>,
    receiver: Receiver<WriteOutcome>,
    /// 正常な終了の後か。 以後は何も始めない。
    finished: bool,
    /// 提案する残ったセッション (提案する順) と、開いたままの `session.lock`。
    queue: Vec<Held>,
    /// 残ったセッションを調べたか (起動時に 1 回だけ調べる)。
    scanned: bool,
    /// 残ったセッションのフォルダを消すワーカー。
    cleanups: Vec<JoinHandle<()>>,
    /// 終了の 1 段目の後か。 以後、通常の自動保存も復旧の強制の自動保存も新しく始めない。
    closing: bool,
    /// 復旧の強制の自動保存の結果 (成功か)。 `poll` が結果を受け取ったときに入る。
    forced_result: Option<bool>,
    /// 写し終えた音源のうち、`Session` がまだ受け取っていないもの。
    copied_sources: Vec<SourceFile>,
    /// 書いている途中の自動保存の内容。 成功したら `last_sources` にする。
    writing_sources: Option<AutosavedSources>,
    /// 最後に成功した自動保存の内容。 復旧の直後は、元のセッションの内容。
    last_sources: Option<AutosavedSources>,
    /// 自動保存が成功したことを、`Session` がまだ受け取っていないか。
    written: bool,
}

impl AutosaveSession {
    /// 自動保存のフォルダ `dir` の下に、このセッションのフォルダと `session.lock` を作る。 作れなくても返す
    /// (状態が `PrepareFailed` になり、以後の自動保存の試みのたびに作り直す)。
    pub fn start(
        dir: PathBuf,
        clock: Arc<dyn Clock>,
        fs: Arc<dyn AutosaveFs>,
        pid: u32,
    ) -> AutosaveSession {
        let (sender, receiver) = crossbeam_channel::unbounded();
        let base_ns = clock.monotonic_ns();
        // フォルダ名のミリ秒は、壁時計の時刻の 1 ミリ秒未満を切り捨てた整数
        let started_ms = clock.wall_ns().div_euclid(1_000_000).max(0);
        let folder_name = format!("{started_ms}-{pid}");
        let mut session_dir = SessionDir::new();
        let prepared = session_dir.prepare(fs.as_ref(), &dir, &folder_name);
        let status = if prepared.is_ok() {
            AutosaveStatus::Ok
        } else {
            log_autosave_failed(&dir, WriteResult::PrepareFailed);
            AutosaveStatus::PrepareFailed { dir: dir.clone() }
        };
        let mut session = AutosaveSession {
            root: dir,
            clock,
            fs,
            folder_name,
            dir: Arc::new(Mutex::new(session_dir)),
            base_ns,
            status,
            last_version: None,
            last_relink_count: 0,
            count: 0,
            attempts: 0,
            prepare_retries: 0,
            ready: false,
            folder: None,
            in_flight: None,
            sender,
            receiver,
            finished: false,
            queue: Vec::new(),
            scanned: false,
            cleanups: Vec::new(),
            closing: false,
            forced_result: None,
            copied_sources: Vec::new(),
            writing_sources: None,
            last_sources: None,
            written: false,
        };
        session.mirror_dir();
        session
    }

    /// 自動保存のフォルダの下の、異常終了で残った自分以外のセッションを調べる (起動時に 1 回、UI スレッドで)。
    /// 提案する順 (`saved_at` の新しい順、同じならフォルダ名の降順) に返す。
    pub fn scan_leftovers(&mut self) -> Vec<LeftoverSession> {
        if !self.scanned {
            self.scanned = true;
            let own_folder = lock(&self.dir).folder().map(Path::to_path_buf);
            self.queue = recovery::scan(self.fs.as_ref(), &self.root, own_folder.as_deref());
        }
        self.queue
            .iter()
            .map(|held| held.leftover.clone())
            .collect()
    }

    /// いま提案するセッション (提案する順の先頭)。 なければ `None`。
    pub(crate) fn pending_leftover(&self) -> Option<LeftoverSession> {
        self.queue.first().map(|held| held.leftover.clone())
    }

    /// 終了の 1 段目: 以後は何も新しく始めず、まだ決めていない残りのセッションの `session.lock` を閉じる。
    /// 書き込みの最中のものはそのまま続く。 待たずに戻る。
    pub(crate) fn begin_shutdown(&mut self) {
        self.closing = true;
        self.queue.clear();
    }

    /// 提案するセッションから `folder` のものを外して、`session.lock` ごと渡す。
    pub(crate) fn take_leftover(&mut self, folder: &Path) -> Option<Held> {
        let position = self
            .queue
            .iter()
            .position(|held| held.leftover.folder == folder)?;
        Some(self.queue.remove(position))
    }

    /// まだ提案していない残りのセッションの `session.lock` を閉じる (フォルダは残す)。
    pub(crate) fn close_leftovers(&mut self) {
        self.queue.clear();
    }

    /// 残ったセッションのフォルダを、ワーカーで消す (`session.lock` を開いたまま、決めた順序で)。
    /// ワーカーを作れなければ、消さずに `session.lock` を閉じてフォルダを残す (次回の起動で扱われる)。
    pub(crate) fn spawn_cleanup(&mut self, mut dir: SessionDir) {
        let fs = Arc::clone(&self.fs);
        let spawned = std::thread::Builder::new()
            .name("autosave-cleanup".to_string())
            .spawn(logging::inherit(move || {
                // ワーカーの panic は、消せなかったものとして扱う (アプリは落とさない)
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    dir.remove(fs.as_ref());
                }));
                if let Err(payload) = result {
                    logging::log_panic("autosave_cleanup", payload.as_ref());
                }
            }));
        if let Ok(handle) = spawned {
            self.cleanups.push(handle);
        }
    }

    /// 終了の 1 段目の後か。
    pub(crate) fn is_closing(&self) -> bool {
        self.closing
    }

    /// 前に呼んだ後に、自動保存が成功したか。
    pub(crate) fn take_written(&mut self) -> bool {
        std::mem::take(&mut self.written)
    }

    /// 残ったセッションのフォルダを消すワーカーが動いているか。
    pub(crate) fn cleanup_running(&self) -> bool {
        self.cleanups.iter().any(|handle| !handle.is_finished())
    }

    /// 残ったセッションのフォルダを、いま (UI スレッドで) 消す。 終了処理だけが使う。
    pub(crate) fn remove_now(&self, dir: &mut SessionDir) {
        dir.remove(self.fs.as_ref());
    }

    /// 写し終えた音源 (ハッシュ、写した元の場所) を取り出す。
    pub(crate) fn take_copied_sources(&mut self) -> Vec<SourceFile> {
        std::mem::take(&mut self.copied_sources)
    }

    /// 復旧の強制の自動保存の結果を取り出す。 書き込みに成功し、元のセッションの下から読んでいた音源をすべて写せたときだけ
    /// `true`。 まだ終わっていなければ `None`。
    pub(crate) fn take_forced_result(&mut self) -> Option<bool> {
        self.forced_result.take()
    }

    /// 変更の判定の基準を、いまの版と再リンクの回数にする (セッションに組み込んだ時点)。
    pub(crate) fn set_baseline(&mut self, version: VersionId, relink_count: u64) {
        self.last_version = Some(version);
        self.last_relink_count = relink_count;
    }

    pub fn status(&self) -> &AutosaveStatus {
        &self.status
    }

    /// 自動保存の回数 (セッションのフォルダに `project.json` を書いた回数)。
    pub fn count(&self) -> u64 {
        self.count
    }

    /// 書き込みの試みの回数 (失敗を含む。 最中の判定は数えない)。
    pub fn attempts(&self) -> u64 {
        self.attempts
    }

    /// 起動の後に、セッションのフォルダか `session.lock` の作成を試み直した回数。
    pub fn prepare_retries(&self) -> u64 {
        self.prepare_retries
    }

    /// 最後に成功した自動保存。
    pub(crate) fn last_sources(&self) -> Option<&AutosavedSources> {
        self.last_sources.as_ref()
    }

    /// 書いている途中の自動保存が参照するもの。
    pub(crate) fn in_flight_sources(&self) -> HashSet<SourceHash> {
        self.writing_sources
            .as_ref()
            .map(|writing| writing.referenced.clone())
            .unwrap_or_default()
    }

    /// 復旧の直後に、元のセッションの内容を入れる。 書いている途中の自動保存は差し替える前の内容なので、成功しても
    /// 元のセッションの参照が残るように、その自動保存の参照に足す。
    pub(crate) fn set_last_sources(&mut self, sources: AutosavedSources) {
        if let Some(writing) = &mut self.writing_sources {
            writing.referenced.extend(&sources.referenced);
        }
        self.last_sources = Some(sources);
    }

    /// 書き込みの最中か (終わった書き込みも、`poll` が結果を受け取るまでは最中に数える)。
    pub fn in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    /// 自分のセッションのフォルダ。 まだ作っていなければ `None`。
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// `session.lock` を開いている自分のセッションのフォルダ。 なければ `None`。 書き込みの最中でも読める写し。
    pub(crate) fn locked_folder(&self) -> Option<&Path> {
        self.folder().filter(|_| self.ready)
    }

    /// ワーカーの結果を受け取って反映する。 待たない。
    pub(crate) fn poll(&mut self) {
        while let Ok(outcome) = self.receiver.try_recv() {
            if let Some(handle) = self.in_flight.take() {
                // 結果を送った後のスレッドは、すぐ終わる
                let _ = handle.join();
            }
            if outcome.forced {
                self.forced_result =
                    Some(outcome.result == WriteResult::Written && !outcome.left_in_origin);
            }
            self.copied_sources.extend(outcome.copied);
            let writing = self.writing_sources.take();
            match outcome.result {
                WriteResult::Written => {
                    self.last_sources = writing;
                    self.written = true;
                    self.count += 1;
                    self.last_version = Some(outcome.version);
                    self.last_relink_count = outcome.relink_count;
                    self.status = AutosaveStatus::Ok;
                }
                WriteResult::WriteFailed => {
                    log_autosave_failed(&self.root, WriteResult::WriteFailed);
                    self.status = AutosaveStatus::WriteFailed {
                        dir: self.root.clone(),
                    };
                }
                WriteResult::PrepareFailed => {
                    log_autosave_failed(&self.root, WriteResult::PrepareFailed);
                    self.status = AutosaveStatus::PrepareFailed {
                        dir: self.root.clone(),
                    };
                }
            }
            self.mirror_dir();
        }
        // 終わった、フォルダを消すワーカーを片付ける
        let (finished, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.cleanups)
            .into_iter()
            .partition(JoinHandle::is_finished);
        self.cleanups = running;
        for handle in finished {
            let _ = handle.join();
        }
    }

    /// 判定する。 基準時刻から 60 秒以上たっていて、変更があり、書き込みの最中でなければ、始めた時点の壁時計の
    /// 時刻 (Unix 秒) で `make_snapshot` に写しを作らせ、ワーカーに書かせる。 始めたら基準時刻をいまにする。
    pub(crate) fn try_start(
        &mut self,
        version: VersionId,
        relink_count: u64,
        make_snapshot: impl FnOnce(i64) -> AutosaveSnapshot,
    ) {
        if self.finished || self.closing || self.in_flight.is_some() {
            return;
        }
        let now = self.clock.monotonic_ns();
        if now.saturating_sub(self.base_ns) < AUTOSAVE_INTERVAL_NS {
            return;
        }
        let changed = self.last_version != Some(version) || self.last_relink_count != relink_count;
        if !changed {
            return;
        }
        self.begin(false, make_snapshot);
    }

    /// 復旧の強制の自動保存を始める。 間隔と変更の有無によらず、書き込みの最中でなければ始める。
    /// 始めたら基準時刻をいまにして `true`。 最中なら何もせず `false` (通常の書き込みの完了を待つ)。
    pub(crate) fn start_forced(
        &mut self,
        make_snapshot: impl FnOnce(i64) -> AutosaveSnapshot,
    ) -> bool {
        if self.finished || self.closing || self.in_flight.is_some() {
            return false;
        }
        self.begin(true, make_snapshot);
        true
    }

    /// 書き込みを始める (基準時刻をいまにし、試みを数え、ワーカーに写しを渡す)。
    fn begin(&mut self, forced: bool, make_snapshot: impl FnOnce(i64) -> AutosaveSnapshot) {
        self.base_ns = self.clock.monotonic_ns();
        self.attempts += 1;
        if !self.ready {
            self.prepare_retries += 1;
        }
        let saved_at =
            i64::try_from(self.clock.wall_ns().div_euclid(1_000_000_000)).unwrap_or(i64::MAX);
        let snapshot = make_snapshot(saved_at);
        self.spawn_write(snapshot, forced);
    }

    /// 書き込みのワーカーを始める。 スレッドを作れなければ、書き込みの失敗として扱う。
    fn spawn_write(&mut self, snapshot: AutosaveSnapshot, forced: bool) {
        let dir = Arc::clone(&self.dir);
        let fs = Arc::clone(&self.fs);
        let root = self.root.clone();
        let folder_name = self.folder_name.clone();
        let sender = self.sender.clone();
        let version = snapshot.version;
        let relink_count = snapshot.relink_count;
        self.writing_sources = Some(AutosavedSources {
            project_path: snapshot.project_path.clone(),
            places: snapshot.sources.clone(),
            referenced: referenced_source_hashes(&snapshot.versions)
                .into_iter()
                .collect(),
        });
        let spawned = std::thread::Builder::new()
            .name("autosave-write".to_string())
            .spawn(logging::inherit(move || {
                let mut session_dir = std::mem::take(&mut *lock(&dir));
                // 途中で panic しても、写し終えた音源は伝える
                let mut copied = Vec::new();
                // ワーカーの panic は、書き込みの失敗として報告する (アプリは落とさない)
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    write_once(
                        &mut session_dir,
                        fs.as_ref(),
                        &root,
                        &folder_name,
                        &snapshot,
                        &mut copied,
                    )
                }))
                .unwrap_or_else(|payload| {
                    logging::log_panic("autosave_write", payload.as_ref());
                    WriteResult::WriteFailed
                });
                *lock(&dir) = session_dir;
                let left_in_origin = snapshot.origin.as_deref().is_some_and(|origin| {
                    snapshot
                        .sources
                        .iter()
                        .any(|source| is_under(&source.path, origin) && !copied.contains(source))
                });
                let _ = sender.send(WriteOutcome {
                    result,
                    version,
                    relink_count,
                    forced,
                    copied,
                    left_in_origin,
                });
            }));
        match spawned {
            Ok(handle) => self.in_flight = Some(handle),
            Err(_) => {
                let _ = self.sender.send(WriteOutcome {
                    result: WriteResult::WriteFailed,
                    version,
                    relink_count,
                    forced,
                    copied: Vec::new(),
                    left_in_origin: false,
                });
            }
        }
    }

    /// セッションのフォルダと `session.lock` の状態を、ワーカーの外から読める写しにする (書き込みの最中でないとき)。
    fn mirror_dir(&mut self) {
        let dir = lock(&self.dir);
        self.ready = dir.has_lock();
        self.folder = dir.folder().map(Path::to_path_buf);
    }

    /// 正常な終了: 書き込みの最中ならその完了を待ってから、自分のセッションのフォルダを消す。 失敗しても知らせない。
    pub(crate) fn shutdown(&mut self) {
        if self.finished {
            return;
        }
        if let Some(handle) = self.in_flight.take() {
            let _ = handle.join();
        }
        self.poll();
        // 残ったセッションのフォルダを消すワーカーの終わりを待つ
        for handle in std::mem::take(&mut self.cleanups) {
            let _ = handle.join();
        }
        self.finished = true;
        // 扱いを決めていない残ったセッションは、`session.lock` を閉じてフォルダを残す
        self.queue.clear();
        lock(&self.dir).remove(self.fs.as_ref());
        self.mirror_dir();
    }
}

/// 自動保存の失敗 (`WriteFailed` か `PrepareFailed`) を書く。 `dir` は自動保存のフォルダ。
fn log_autosave_failed(dir: &Path, error: WriteResult) {
    tracing::warn!(path = %dir.display(), error = ?error, "autosave failed");
}

fn lock(dir: &Mutex<SessionDir>) -> MutexGuard<'_, SessionDir> {
    dir.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 書き込み 1 回ぶん (ワーカースレッドで動く)。 セッションのフォルダか `session.lock` がなければ作ってから、
/// 中に置く音源 (`copied` に写し終えたものを足す)、解析結果のファイル、続けて 3 つのファイルを書き、どの版も参照しない
/// 解析結果のファイルを消す。
fn write_once(
    dir: &mut SessionDir,
    fs: &dyn AutosaveFs,
    root: &Path,
    folder_name: &str,
    snapshot: &AutosaveSnapshot,
    copied: &mut Vec<SourceFile>,
) -> WriteResult {
    if !dir.has_lock() && dir.prepare(fs, root, folder_name).is_err() {
        return WriteResult::PrepareFailed;
    }
    if let Some(folder) = dir.folder() {
        copy_sources(folder, snapshot, copied);
    }
    let Some(files) = build_files(snapshot) else {
        return WriteResult::WriteFailed;
    };
    let referenced = referenced_hashes(&snapshot.versions);
    match dir.write_with_analysis(
        fs,
        &files,
        &snapshot.analysis,
        &referenced,
        &snapshot.pitch_marks,
    ) {
        Ok(()) => WriteResult::Written,
        Err(_) => WriteResult::WriteFailed,
    }
}

/// 中に置く音源のうち、読む場所が保存済みのプロジェクトの `sources\` でも `session` の `sources\` でもないものを、
/// `session` の `sources\` に写す。 写し終えたものを `copied` に足す。 写せないものがあっても続ける。
fn copy_sources(session: &Path, snapshot: &AutosaveSnapshot, copied: &mut Vec<SourceFile>) {
    let is_in = |source: &SourceFile, dir: &Path| {
        same_folder(&source.path, &source_file_path(dir, &source.hash))
    };
    let elsewhere: Vec<&SourceFile> = snapshot
        .sources
        .iter()
        .filter(|source| {
            let in_project = snapshot
                .project_path
                .as_deref()
                .is_some_and(|project| is_in(source, project));
            !in_project && !is_in(source, session)
        })
        .collect();
    if elsewhere.is_empty() {
        return;
    }
    let folder = session.join(SOURCES_DIR);
    let _guard = lock_folder(&folder);
    let mut failed = 0;
    for source in elsewhere {
        let outcome = copy_source_file(
            snapshot.source_fs.as_ref(),
            &source.path,
            &folder,
            &source.hash,
        );
        if matches!(outcome, Ok(CopyOutcome::Copied)) {
            copied.push(source.clone());
        } else {
            failed += 1;
        }
    }
    if failed > 0 {
        tracing::warn!(
            path = %session.display(), count = failed, "autosave could not copy sources"
        );
    }
}

/// `path` が `dir` の下にあるか (`same_folder` と同じ規則で比べる)。
pub(crate) fn is_under(path: &Path, dir: &Path) -> bool {
    Path::new(&folder_key(path)).starts_with(folder_key(dir))
}

/// 写しから 3 つのファイルの中身を作る。 `project.json` と `history.bin` は f006 の保存と共用の関数で作る。
fn build_files(snapshot: &AutosaveSnapshot) -> Option<AutosaveFiles> {
    let (data, history) = build_project_data(
        &snapshot.versions,
        snapshot.position,
        &snapshot.registry_sources,
        &snapshot.pitch_marks,
        &snapshot.vocal_alignments,
        &snapshot.song_alignments,
        snapshot.view,
        &snapshot.base_dir,
    );
    Some(AutosaveFiles {
        project: serialize_project(&data, snapshot.schema_version)?,
        history: serialize_history(&history, snapshot.schema_version)?,
        session: session_json(snapshot.project_path.as_deref(), snapshot.saved_at),
    })
}
