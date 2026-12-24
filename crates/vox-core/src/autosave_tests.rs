//! 自動保存のセッションのテスト (feature doc f007 の `## テスト` の A のうち、vox-core の部分)。
//! 期待値は feature doc の表の literal。 時刻はテストから整数のナノ秒で与える (「N 秒」は単調な時刻で、
//! 壁時計は別に書かない限り同じ値)。 止められる偽のファイル操作は `ScriptAutosaveFs`。
//! 同期は、チャンネルと条件変数 (`StopHandle`) と、状態の変化を待つ `poll` で取り、時間では待たない。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use vox_io::RealFileOps;
use vox_io::autosave_files::{AutosaveFs, LockHandle, RealAutosaveFs};
use vox_io::project::{OpenedProject, read_project};

use crate::autosave::{AutosaveSession, AutosaveStatus, default_autosave_dir, format_saved_at};
use crate::clock::Clock;
use crate::project_test_support::StopSignal;
use crate::project_tests::{
    Rig, RigOptions, history_header, missing_project, newer_than_default_migrations, read_json,
};
use crate::test_support::{StopHandle, TempDir, WAIT_LIMIT, config, l1_wav, wait_idle};
use crate::{Command, Migrations, Session, TrackId, ViewSettings};

/// テストのプロセス ID (セッションのフォルダ名に入る)。
pub(crate) const PID: u32 = 4242;

/// 秒をナノ秒にする。
pub(crate) fn s(seconds: u64) -> u64 {
    seconds * 1_000_000_000
}

/// ミリ秒をナノ秒にする。
pub(crate) fn ms(milliseconds: u64) -> u64 {
    milliseconds * 1_000_000
}

// ---- 偽の時刻 ----

/// テストから与える時刻。 単調な時刻と壁時計の時刻を別々に動かせる。
pub(crate) struct FakeClock {
    monotonic: AtomicU64,
    wall: Mutex<i128>,
}

impl FakeClock {
    pub(crate) fn new(wall_ns: i128) -> Arc<FakeClock> {
        Arc::new(FakeClock {
            monotonic: AtomicU64::new(0),
            wall: Mutex::new(wall_ns),
        })
    }

    /// 単調な時刻と壁時計の時刻を同じ値にする。
    pub(crate) fn set(&self, ns: u64) {
        self.set_both(ns, i128::from(ns));
    }

    pub(crate) fn set_both(&self, monotonic_ns: u64, wall_ns: i128) {
        self.monotonic.store(monotonic_ns, Ordering::SeqCst);
        *self.wall.lock().unwrap() = wall_ns;
    }
}

impl Clock for FakeClock {
    fn monotonic_ns(&self) -> u64 {
        self.monotonic.load(Ordering::SeqCst)
    }

    fn wall_ns(&self) -> i128 {
        *self.wall.lock().unwrap()
    }
}

// ---- 偽のファイル操作 ----

/// 差し替えられる自動保存のファイル操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    CreateDirAll,
    CreateDir,
    CreateLock,
    WriteFile,
    /// 書き込んだ一時ファイルをディスクに書き出す。
    SyncFile,
    /// 名前は移動先で照合する。
    Rename,
    RemoveFile,
    RemoveDir,
}

/// 操作を記録し、指定した操作を失敗させる・止める偽のファイル操作。 規則のない操作は実ファイルに委ねる。
/// 規則のファイル名 `pattern` は、空なら任意のパスに合う。
pub(crate) struct ScriptAutosaveFs {
    calls: Mutex<Vec<(Op, PathBuf)>>,
    failing: Mutex<Vec<(Op, String)>>,
    stops: Mutex<Vec<(Op, &'static str, Arc<StopSignal>)>>,
    /// 読み取り (`read_file`) に失敗させるファイル名。 操作の記録 (`calls`) には載せない。
    unreadable: Mutex<Vec<String>>,
}

impl ScriptAutosaveFs {
    pub(crate) fn new() -> Arc<ScriptAutosaveFs> {
        Arc::new(ScriptAutosaveFs {
            calls: Mutex::new(Vec::new()),
            failing: Mutex::new(Vec::new()),
            stops: Mutex::new(Vec::new()),
            unreadable: Mutex::new(Vec::new()),
        })
    }

    /// ファイル名が `name` のファイルの `read_file` を、`allow` を呼ぶまで失敗させる (操作の記録には載せない)。
    pub(crate) fn make_unreadable(&self, name: &str) {
        self.unreadable.lock().unwrap().push(name.to_string());
    }

    /// `op` で `pattern` に合うパスの操作を、`allow` を呼ぶまで失敗させる。
    pub(crate) fn fail(&self, op: Op, pattern: &str) {
        self.failing.lock().unwrap().push((op, pattern.to_string()));
    }

    /// 失敗させる規則 (`fail` と `make_unreadable`) をすべて外す。
    pub(crate) fn allow(&self) {
        self.failing.lock().unwrap().clear();
        self.unreadable.lock().unwrap().clear();
    }

    /// `op` で `pattern` に合うパスの最初の操作を、テストが再開させるまで止める。
    pub(crate) fn stop(&self, op: Op, pattern: &'static str) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.stops.lock().unwrap().push((op, pattern, signal));
        handle
    }

    /// `op` を呼んだ順に、パスのファイル名 (フォルダ名)。
    pub(crate) fn names(&self, op: Op) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(called, _)| *called == op)
            .map(|(_, path)| file_name(path))
            .collect()
    }

    fn apply(&self, op: Op, path: &Path) -> io::Result<()> {
        self.calls.lock().unwrap().push((op, path.to_path_buf()));
        let name = file_name(path);
        let matches =
            |rule_op: Op, pattern: &str| rule_op == op && (pattern.is_empty() || pattern == name);
        let stop = self
            .stops
            .lock()
            .unwrap()
            .iter()
            .find(|(rule_op, pattern, _)| matches(*rule_op, pattern))
            .map(|(_, _, signal)| Arc::clone(signal));
        // 止まる間は、規則の表のロックを持たない
        if let Some(signal) = stop {
            signal.fire();
        }
        let failing = self
            .failing
            .lock()
            .unwrap()
            .iter()
            .any(|(rule_op, pattern)| matches(*rule_op, pattern));
        if failing {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "偽のファイル操作の失敗 (テスト)",
            ))
        } else {
            Ok(())
        }
    }
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl AutosaveFs for ScriptAutosaveFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::CreateDirAll, path)?;
        RealAutosaveFs.create_dir_all(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::CreateDir, path)?;
        RealAutosaveFs.create_dir(path)
    }

    fn create_lock(&self, path: &Path) -> io::Result<Box<dyn LockHandle>> {
        self.apply(Op::CreateLock, path)?;
        RealAutosaveFs.create_lock(path)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.apply(Op::WriteFile, path)?;
        RealAutosaveFs.write_file(path, bytes)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::SyncFile, path)?;
        RealAutosaveFs.sync_file(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.apply(Op::Rename, to)?;
        RealAutosaveFs.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::RemoveFile, path)?;
        RealAutosaveFs.remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::RemoveDir, path)?;
        RealAutosaveFs.remove_dir(path)
    }

    /// 操作の記録には載せない (既存の操作の記録の期待値を変えない)。
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        if self.unreadable.lock().unwrap().contains(&file_name(path)) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "偽の読み取りの失敗 (テスト)",
            ));
        }
        RealAutosaveFs.read_file(path)
    }
}

// ---- 治具 ----

/// 自動保存を組み込んだセッションと、偽の時刻・偽のファイル操作。
pub(crate) struct AutosaveRig {
    pub(crate) rig: Rig,
    pub(crate) clock: Arc<FakeClock>,
    /// 自動保存のフォルダ。
    pub(crate) root: PathBuf,
}

impl AutosaveRig {
    pub(crate) fn new() -> AutosaveRig {
        AutosaveRig::with_fs(ScriptAutosaveFs::new())
    }

    pub(crate) fn with_fs(fs: Arc<ScriptAutosaveFs>) -> AutosaveRig {
        AutosaveRig::start(Rig::new(), fs, 0, "autosave")
    }

    /// `rig` に、壁時計 `wall_ns` で起動した自動保存のセッションを組み込む。 自動保存のフォルダは一時フォルダの
    /// 下の `root_name`。
    pub(crate) fn start(
        rig: Rig,
        fs: Arc<ScriptAutosaveFs>,
        wall_ns: i128,
        root_name: &str,
    ) -> AutosaveRig {
        let clock = FakeClock::new(wall_ns);
        let root = rig.tmp.path().join(root_name);
        let mut rig = rig;
        let autosave = AutosaveSession::start(
            root.clone(),
            Arc::clone(&clock) as Arc<dyn Clock>,
            Arc::clone(&fs) as Arc<dyn AutosaveFs>,
            PID,
        );
        rig.session.attach_autosave(autosave);
        AutosaveRig { rig, clock, root }
    }

    pub(crate) fn session(&mut self) -> &mut Session {
        &mut self.rig.session
    }

    /// 時刻を `ns` にして判定し、始まった書き込みの完了を待つ。
    pub(crate) fn tick_at(&mut self, ns: u64) {
        self.tick_without_waiting(ns);
        self.settle();
    }

    /// 時刻を `ns` にして判定する (書き込みの完了は待たない)。
    pub(crate) fn tick_without_waiting(&mut self, ns: u64) {
        self.clock.set(ns);
        self.rig.session.autosave_tick();
    }

    /// 書き込みが終わるまで `poll` を繰り返す (判定はしない)。 止めている書き込みがあれば終わらない。
    pub(crate) fn settle(&mut self) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.rig.session.autosave_in_flight() {
            self.rig.session.poll();
            assert!(Instant::now() < deadline, "自動保存の書き込みが終わらない");
            std::thread::yield_now();
        }
        self.rig.session.poll();
    }

    pub(crate) fn set_volume(&mut self, db: f64) {
        self.rig.set_volume(db);
    }

    pub(crate) fn folder(&mut self) -> PathBuf {
        self.rig
            .session
            .autosave_folder()
            .expect("セッションのフォルダがある")
    }

    /// 自分のセッションのフォルダの `project.json` と `history.bin` を f006 の手順で読む。
    pub(crate) fn read_project(&mut self) -> OpenedProject {
        let folder = self.folder();
        read_project(&folder, &RealFileOps, &Migrations::default()).expect("開ける")
    }

    /// 読んだ `project.json` の 1 つ目のトラックの音量。
    fn written_volume(&mut self) -> f64 {
        self.read_project().project.document.tracks()[0].volume_db
    }

    pub(crate) fn count(&mut self) -> u64 {
        self.rig.session.autosave_count()
    }

    /// 異常終了を模す: セッションを捨てる (`session.lock` は閉じるが、フォルダは消さない)。
    fn crash(&mut self) {
        let fresh = Session::new(config(self.rig.tmp.cache_dir()));
        self.rig.session = fresh;
    }
}

/// フォルダの直下の名前の一覧 (並べ替え済み)。
pub(crate) fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// `session.lock` を排他で開けるか (開けるなら、どのプロセスも開いていない)。
pub(crate) fn lock_is_free(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(path)
        .is_ok()
}

// ---- A1〜A3: 間隔と変更 ----

#[test]
fn a1_autosaves_when_60_seconds_have_passed_since_the_start_and_not_before() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(ms(59_999));
    assert_eq!(rig.count(), 0);

    rig.tick_at(ms(60_000));
    assert_eq!(rig.count(), 1);
}

#[test]
fn a2_the_next_autosave_is_due_60_seconds_after_the_previous_one_started() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);

    rig.set_volume(-6.0);
    rig.tick_at(ms(119_999));
    assert_eq!(rig.count(), 1);

    rig.tick_at(ms(120_000));
    assert_eq!(rig.count(), 2);
}

#[test]
fn a3_does_not_autosave_without_a_change() {
    // 一度も変更していない
    let mut untouched = AutosaveRig::new();
    untouched.tick_at(s(600));
    assert_eq!(untouched.count(), 0);
    assert_eq!(untouched.rig.session.autosave_attempts(), 0);

    // 自動保存した後に変更していない
    let mut saved = AutosaveRig::new();
    saved.rig.add_track(&[0.25; 4]);
    saved.set_volume(-3.0);
    saved.tick_at(s(60));
    assert_eq!(saved.count(), 1);
    saved.tick_at(s(600));
    assert_eq!(saved.count(), 1);
    assert_eq!(saved.rig.session.autosave_attempts(), 1);
}

// ---- A4、A5: 書く内容 ----

#[test]
fn a4_writes_the_document_the_history_and_the_view_in_the_f006_format() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_file("sine.wav", &l1_wav());
    rig.rig.add_file("sine2.wav", &l1_wav());
    assert!(rig.session().apply(Command::SetVolume {
        track: TrackId(1),
        db: -3.0
    }));
    assert!(rig.session().apply(Command::SetVolume {
        track: TrackId(2),
        db: -6.0
    }));
    rig.session().set_autosave_view(ViewSettings {
        pixels_per_second: 200.0,
        ..ViewSettings::default()
    });

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 1);
    let opened = rig.read_project();
    let tracks = opened.project.document.tracks();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].name, "sine");
    assert_eq!(tracks[1].name, "sine2");
    assert_eq!(tracks[0].volume_db, -3.0);
    assert_eq!(tracks[1].volume_db, -6.0);
    assert_eq!(opened.project.view.pixels_per_second, 200.0);
    let history = opened.history.expect("編集履歴を読める");
    assert_eq!(history.versions.len(), 5);
    assert_eq!(history.current, 4);
}

#[test]
fn a5_session_json_has_the_project_path_and_an_integer_saved_at() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.tick_at(s(60));
    let folder = rig.folder();
    let first = read_json(&folder, "session.json");

    // 70 秒にプロジェクトを保存し (f006)、80 秒に音量を変えて 120 秒に自動保存する
    rig.clock.set(s(70));
    let song = rig.rig.dir("song.voxproj");
    rig.rig.save(&rig.rig.dir("song"));
    rig.clock.set(s(80));
    rig.set_volume(-6.0);
    rig.tick_at(s(120));
    let second = read_json(&folder, "session.json");

    assert_eq!(rig.count(), 2);
    assert!(first["project_path"].is_null());
    assert_eq!(first["saved_at"], 60);
    assert!(first["saved_at"].is_i64());
    assert_eq!(
        second["project_path"],
        serde_json::Value::String(song.to_string_lossy().into_owned())
    );
    assert_eq!(second["saved_at"], 120);
    assert!(second["saved_at"].is_i64());
}

// ---- A11、A14: 失敗 ----

#[test]
fn a11_a_failed_write_is_reported_and_retried_at_the_next_interval() {
    let fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    fs.fail(Op::WriteFile, "");
    // 起動時は、準備の失敗の状態ではない
    assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);

    rig.tick_at(s(60));
    assert_eq!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::WriteFailed {
            dir: rig.root.clone()
        }
    );
    assert_eq!(rig.rig.session.autosave_attempts(), 1);
    assert_eq!(rig.count(), 0);
    // 失敗の後も編集できる
    rig.set_volume(-6.0);

    rig.tick_at(ms(119_999));
    assert_eq!(rig.rig.session.autosave_attempts(), 1);

    rig.tick_at(ms(120_000));
    assert_eq!(rig.rig.session.autosave_attempts(), 2);
    assert_eq!(rig.count(), 0);
    assert_eq!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::WriteFailed {
            dir: rig.root.clone()
        }
    );

    fs.allow();
    rig.tick_at(s(180));
    assert_eq!(rig.count(), 1);
    assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
    assert_eq!(rig.written_volume(), -6.0);
}

#[test]
fn p11_a_failed_autosave_sync_is_reported_as_a_write_failure() {
    let fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    fs.fail(Op::SyncFile, "");

    rig.tick_at(s(60));

    assert_eq!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::WriteFailed {
            dir: rig.root.clone()
        }
    );
    assert_eq!(rig.count(), 0);
    assert_eq!(fs.names(Op::SyncFile), vec!["history.bin.tmp"]);
    assert!(fs.names(Op::Rename).is_empty());
    assert_eq!(
        entries(&rig.root.join(format!("0-{PID}"))),
        vec!["session.lock"]
    );

    fs.allow();
    rig.tick_at(s(120));
    assert_eq!(rig.count(), 1);
    assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
}

#[test]
fn a14_a_missing_session_folder_is_retried_at_each_attempt_without_a_write_failure() {
    let fs = ScriptAutosaveFs::new();
    fs.fail(Op::CreateDirAll, "");
    fs.fail(Op::CreateDir, "");
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    let root = rig.root.clone();
    // 起動時: パニックせず、準備の失敗の状態になる
    assert_eq!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::PrepareFailed { dir: root.clone() }
    );
    assert_eq!(rig.rig.session.autosave_folder(), None);
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    // 60 秒: 作成を試み、失敗する
    rig.tick_at(s(60));
    assert_eq!(rig.rig.session.autosave_prepare_retries(), 1);
    assert_eq!(rig.count(), 0);
    assert_eq!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::PrepareFailed { dir: root.clone() }
    );

    // 119.999 秒: 試みない (基準時刻は 60 秒に更新されている)
    fs.allow();
    rig.tick_at(ms(119_999));
    assert_eq!(rig.rig.session.autosave_prepare_retries(), 1);
    assert_eq!(rig.count(), 0);
    assert_eq!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::PrepareFailed { dir: root.clone() }
    );

    // 120 秒: フォルダと `session.lock` ができ、自動保存する
    rig.tick_at(s(120));
    assert_eq!(rig.count(), 1);
    assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
    let folder = rig.folder();
    assert_eq!(folder, root.join(format!("0-{PID}")));
    assert!(folder.join("session.lock").is_file());
    assert!(folder.join("project.json").is_file());
}

#[test]
fn a42_reuses_the_folder_made_before_when_only_the_lock_could_not_be_made() {
    let fs = ScriptAutosaveFs::new();
    fs.fail(Op::CreateLock, "");
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    let root = rig.root.clone();
    assert_eq!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::PrepareFailed { dir: root.clone() }
    );
    assert_eq!(entries(&root), vec![format!("0-{PID}")]);
    fs.allow();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(s(60));

    assert_eq!(entries(&root), vec![format!("0-{PID}")]);
    assert_eq!(
        entries(&root.join(format!("0-{PID}"))),
        vec![
            "history.bin",
            "project.json",
            "session.json",
            "session.lock"
        ]
    );
    assert_eq!(rig.count(), 1);
    assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
}

#[test]
fn a30_makes_the_missing_autosave_folder_and_its_parents() {
    let tmp = Rig::new();
    let root = tmp.tmp.path().join("x").join("y");
    let clock = FakeClock::new(0);
    let autosave = AutosaveSession::start(
        root.clone(),
        clock as Arc<dyn Clock>,
        ScriptAutosaveFs::new() as Arc<dyn AutosaveFs>,
        PID,
    );

    assert_eq!(*autosave.status(), AutosaveStatus::Ok);
    let folder = root.join(format!("0-{PID}"));
    assert_eq!(autosave.folder(), Some(folder.as_path()));
    assert!(folder.join("session.lock").is_file());
}

// ---- A13、A45: 書式と既定のフォルダ ----

#[test]
fn a13_formats_saved_at_in_the_local_time_with_a_4_digit_or_longer_year() {
    const HOUR: i32 = 3600;
    assert_eq!(format_saved_at(0, 9 * HOUR), "1970-01-01 09:00:00");
    assert_eq!(format_saved_at(0, 0), "1970-01-01 00:00:00");
    assert_eq!(format_saved_at(1_767_225_599, 0), "2025-12-31 23:59:59");
    assert_eq!(format_saved_at(1_767_225_600, 0), "2026-01-01 00:00:00");
    assert_eq!(format_saved_at(0, -9 * HOUR), "1969-12-31 15:00:00");
    assert_eq!(format_saved_at(253_402_300_799, 0), "9999-12-31 23:59:59");
    assert_eq!(
        format_saved_at(253_402_300_799, 9 * HOUR),
        "10000-01-01 08:59:59"
    );
}

#[test]
fn a13_handles_leap_days_and_the_boundary_of_a_leap_year() {
    // 2024-02-29 12:34:56 UTC と、その前後の日
    assert_eq!(format_saved_at(1_709_210_096, 0), "2024-02-29 12:34:56");
    assert_eq!(
        format_saved_at(1_709_210_096 - 86_400, 0),
        "2024-02-28 12:34:56"
    );
    assert_eq!(
        format_saved_at(1_709_210_096 + 86_400, 0),
        "2024-03-01 12:34:56"
    );
    // 2000-01-01 00:00:00 UTC (400 年周期の起点)
    assert_eq!(format_saved_at(946_684_800, 0), "2000-01-01 00:00:00");
    assert_eq!(format_saved_at(946_684_799, 0), "1999-12-31 23:59:59");
}

#[test]
fn a45_the_default_autosave_folder_is_under_the_given_local_app_data() {
    assert_eq!(
        default_autosave_dir(Path::new(r"C:\L")),
        PathBuf::from(r"C:\L\Utattemix\autosave")
    );
}

// ---- A15: 版の同一性 ----

#[test]
fn a15_a_different_version_with_the_same_content_is_still_a_change() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);

    // 音量を 3.0 にして、新しいコマンドで 0.0 (自動保存した時点と同じ内容) に戻す
    rig.set_volume(3.0);
    rig.set_volume(0.0);
    rig.tick_at(s(120));

    assert_eq!(rig.count(), 2);
}

// ---- A18: 最中の判定 ----

#[test]
fn a18_a_second_write_is_not_started_while_one_is_in_flight() {
    let fs = ScriptAutosaveFs::new();
    let stopped = fs.stop(Op::WriteFile, "history.bin.tmp");
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_without_waiting(s(60));
    stopped.wait_arrived();
    assert!(rig.rig.session.autosave_in_flight());
    rig.set_volume(-6.0);
    rig.tick_without_waiting(s(120));

    // 最中の判定は試みに数えない
    assert_eq!(rig.rig.session.autosave_attempts(), 1);
    assert_eq!(rig.count(), 0);

    // 書き込みを再開し、判定をせずに完了を待つ
    stopped.release();
    rig.settle();
    assert_eq!(rig.count(), 1);
    assert_eq!(rig.written_volume(), -3.0);

    // 基準時刻は 60 秒のまま (最中の 120 秒の判定で 120 秒に動かない): 121 秒の判定で書く。
    // 基準時刻が 120 秒に動いていれば、121 秒では書かない
    rig.tick_at(s(121));
    assert_eq!(rig.count(), 2);
    assert_eq!(rig.rig.session.autosave_attempts(), 2);
    assert_eq!(rig.written_volume(), -6.0);
}

// ---- A20: 書く順序と途中の失敗 ----

#[test]
fn a20_renames_history_then_session_then_project() {
    let fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(s(60));

    assert_eq!(
        fs.names(Op::Rename),
        vec!["history.bin", "session.json", "project.json"]
    );
}

#[test]
fn a20_a_failure_before_project_json_leaves_no_project_json_and_the_next_start_avoids_the_name() {
    let fs = ScriptAutosaveFs::new();
    fs.fail(Op::Rename, "project.json");
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(s(60));

    let folder = rig.root.join(format!("0-{PID}"));
    assert_eq!(rig.count(), 0);
    assert_eq!(
        entries(&folder),
        vec!["history.bin", "session.json", "session.lock"]
    );

    // 異常終了して、次のアプリを同じ時刻 (壁時計 0 秒) で起動する
    rig.crash();
    let next = AutosaveSession::start(
        rig.root.clone(),
        FakeClock::new(0) as Arc<dyn Clock>,
        Arc::new(RealAutosaveFs) as Arc<dyn AutosaveFs>,
        PID,
    );

    assert_eq!(
        next.folder(),
        Some(rig.root.join(format!("0-{PID}-2")).as_path())
    );
    assert_eq!(
        entries(&rig.root),
        vec![format!("0-{PID}"), format!("0-{PID}-2")]
    );
    assert!(
        lock_is_free(&folder.join("session.lock")),
        "残ったフォルダの lock は閉じている"
    );
}

// ---- A26、A35: 再リンク ----

/// 「S14 のプロジェクト」を保存して `a.wav` を削除し、自動保存を組み込んだセッションで開いた状態。
struct MissingFixture {
    rig: AutosaveRig,
    a_path: PathBuf,
    hash: vox_model::SourceHash,
    /// 保存したプロジェクトの置き場。 自動保存のセッションより後に捨てる。
    _writer: Rig,
}

impl MissingFixture {
    fn open(fs: Arc<ScriptAutosaveFs>) -> MissingFixture {
        let mut writer = Rig::new();
        let (a_path, hash) = missing_project(&mut writer);
        std::fs::remove_file(&a_path).unwrap();
        let mut rig = AutosaveRig::start(Rig::new(), fs, 0, "autosave");
        rig.rig.open(&writer.dir("m.voxproj"));
        assert!(rig.rig.session.missing_source(&hash).is_some());
        MissingFixture {
            rig,
            a_path,
            hash,
            _writer: writer,
        }
    }

    /// `a-copy.wav` で再リンクを完了させ、そのパスを返す。
    fn relink(&mut self) -> PathBuf {
        let copy = self.rig.rig.tmp.write("other/a-copy.wav", &l1_wav());
        let started = self.rig.session().start_relink(self.hash, copy.clone());
        assert!(started.is_some(), "再リンクのジョブを始められる");
        wait_idle(self.rig.session());
        assert_eq!(self.rig.session().missing_source(&self.hash), None);
        copy
    }

    /// 自分のセッションのフォルダの `project.json` に書かれた、このソースのパス。
    fn written_source_path(&mut self) -> PathBuf {
        let hash = self.hash;
        let opened = self.rig.read_project();
        opened
            .project
            .sources
            .iter()
            .find(|source| source.hash == hash)
            .expect("ソースを書いている")
            .path
            .clone()
    }
}

#[test]
fn a26_a_completed_relink_is_a_change_even_though_the_version_did_not_change() {
    let mut fx = MissingFixture::open(ScriptAutosaveFs::new());
    fx.rig.tick_at(s(60));
    assert_eq!(fx.rig.count(), 1);
    assert_eq!(fx.written_source_path(), fx.a_path);

    let copy = fx.relink();
    fx.rig.tick_at(s(120));

    assert_eq!(fx.rig.count(), 2);
    assert_eq!(fx.written_source_path(), copy);
}

#[test]
fn a26_without_a_relink_the_next_interval_does_not_autosave() {
    let mut fx = MissingFixture::open(ScriptAutosaveFs::new());
    fx.rig.tick_at(s(60));
    assert_eq!(fx.rig.count(), 1);

    fx.rig.tick_at(s(120));

    assert_eq!(fx.rig.count(), 1);
}

#[test]
fn a35_a_relink_completed_during_a_write_is_not_in_that_write_and_is_a_change_afterwards() {
    let fs = ScriptAutosaveFs::new();
    let stopped = fs.stop(Op::WriteFile, "history.bin.tmp");
    let mut fx = MissingFixture::open(Arc::clone(&fs));
    fx.rig.tick_without_waiting(s(60));
    stopped.wait_arrived();

    let copy = fx.relink();
    stopped.release();
    fx.rig.settle();

    // 書き込みを始めた時点に写し取ったパス
    assert_eq!(fx.rig.count(), 1);
    assert_eq!(fx.written_source_path(), fx.a_path);

    fx.rig.tick_at(s(120));
    assert_eq!(fx.rig.count(), 2);
    assert_eq!(fx.written_source_path(), copy);
}

// ---- A27: プロジェクトの保存 ----

#[test]
fn a27_saving_the_project_does_not_change_the_base_time_or_the_change_judgement() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.clock.set(s(30));
    rig.rig.save(&rig.rig.dir("song"));

    rig.tick_at(ms(59_999));
    assert_eq!(rig.count(), 0);

    rig.tick_at(ms(60_000));
    assert_eq!(rig.count(), 1);
}

// ---- A29、A33: 壁時計 ----

#[test]
fn a29_saved_at_is_the_wall_clock_in_whole_seconds_truncated() {
    for (wall_ns, expected) in [(60_999_000_000_i128, 60), (61_000_000_000, 61)] {
        let mut rig = AutosaveRig::new();
        rig.rig.add_track(&[0.25; 4]);
        rig.set_volume(-3.0);
        rig.clock.set_both(s(60), wall_ns);
        rig.session().autosave_tick();
        rig.settle();

        assert_eq!(rig.count(), 1);
        let folder = rig.folder();
        assert_eq!(read_json(&folder, "session.json")["saved_at"], expected);
    }
}

#[test]
fn a29_the_folder_name_is_the_wall_clock_in_whole_milliseconds_truncated() {
    for (wall_ns, expected) in [(1_000_900_000_i128, "1000"), (1_001_000_000, "1001")] {
        let rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), wall_ns, "autosave");

        let folder = rig.rig.session.autosave_folder().expect("フォルダがある");

        assert_eq!(file_name(&folder), format!("{expected}-{PID}"));
    }
}

#[test]
fn a33_the_interval_ignores_a_wall_clock_that_went_back() {
    // 起動時は 1767225600 秒。 単調な時刻の 30 秒の時点で、壁時計は 3600 秒戻って 1767222030 秒になる
    let mut rig = AutosaveRig::start(
        Rig::new(),
        ScriptAutosaveFs::new(),
        1_767_225_600_000_000_000,
        "autosave",
    );
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.clock.set_both(s(30), 1_767_222_030_000_000_000);

    rig.clock.set_both(s(60), 1_767_222_060_000_000_000);
    rig.session().autosave_tick();
    rig.settle();

    assert_eq!(rig.count(), 1);
    let folder = rig.folder();
    assert_eq!(
        read_json(&folder, "session.json")["saved_at"],
        1_767_222_060
    );
}

// ---- A6、A40、A47: 終了 ----

#[test]
fn a6_a_normal_shutdown_removes_the_session_folder() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let folder = rig.folder();
    assert!(!lock_is_free(&folder.join("session.lock")));

    rig.session().shutdown_autosave();

    assert!(!folder.exists());
    assert_eq!(entries(&rig.root), Vec::<String>::new());
}

#[test]
fn a6_shutdown_waits_for_a_write_in_flight_and_then_removes_the_folder() {
    let fs = ScriptAutosaveFs::new();
    let stopped = fs.stop(Op::WriteFile, "history.bin.tmp");
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.tick_without_waiting(s(60));
    stopped.wait_arrived();
    // 書き込みが止まっている間は、フォルダが残っている
    assert_eq!(entries(&rig.root), vec![format!("0-{PID}")]);

    // 別のスレッドから再開させる。 終了は書き込みの完了を待ってから消す
    std::thread::scope(|scope| {
        scope.spawn(|| stopped.release());
        rig.session().shutdown_autosave();
    });

    assert_eq!(entries(&rig.root), Vec::<String>::new());
    assert!(!rig.rig.session.autosave_in_flight());
}

#[test]
fn a40_a_failed_project_json_removal_keeps_every_file_and_closes_the_lock() {
    let fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.tick_at(s(60));
    let folder = rig.folder();
    fs.fail(Op::RemoveFile, "project.json");

    rig.session().shutdown_autosave();

    assert_eq!(fs.names(Op::RemoveFile), vec!["project.json"]);
    assert_eq!(
        entries(&folder),
        vec![
            "history.bin",
            "project.json",
            "session.json",
            "session.lock"
        ]
    );
    assert!(lock_is_free(&folder.join("session.lock")));
}

#[test]
fn a40_a_failed_removal_after_project_json_keeps_the_failed_file_and_the_lock() {
    let fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);
    rig.tick_at(s(60));
    let folder = rig.folder();
    fs.fail(Op::RemoveFile, "session.json");

    rig.session().shutdown_autosave();

    assert_eq!(fs.names(Op::RemoveFile)[0], "project.json");
    assert_eq!(entries(&folder), vec!["session.json", "session.lock"]);
    assert!(lock_is_free(&folder.join("session.lock")));
}

#[test]
fn a47_a_shutdown_without_a_lock_leaves_no_session_folder() {
    let fs = ScriptAutosaveFs::new();
    fs.fail(Op::CreateLock, "");
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    assert_eq!(entries(&rig.root), vec![format!("0-{PID}")]);

    rig.session().shutdown_autosave();

    assert_eq!(entries(&rig.root), Vec::<String>::new());
}

#[test]
fn a47_a_shutdown_before_the_folder_could_be_made_does_not_panic() {
    let fs = ScriptAutosaveFs::new();
    fs.fail(Op::CreateDirAll, "");
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));

    rig.session().shutdown_autosave();

    assert!(!rig.root.exists());
}

// ---- 組み込んでいない場合 ----

#[test]
fn without_an_autosave_session_the_tick_does_nothing() {
    let tmp = TempDir::new("autosave-none");
    let mut session = Session::new(config(tmp.cache_dir()));

    session.autosave_tick();
    session.shutdown_autosave();

    assert_eq!(session.autosave_status(), AutosaveStatus::Ok);
    assert_eq!(session.autosave_count(), 0);
    assert_eq!(session.autosave_attempts(), 0);
    assert!(!session.autosave_in_flight());
    assert_eq!(session.autosave_folder(), None);
}

// ---- スキーマバージョンの正本: P1、P2 (f014) ----

#[test]
fn p1_the_autosave_files_carry_schema_version_9() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 1);
    let folder = rig.folder();
    assert_eq!(read_json(&folder, "project.json")["schema_version"], 9);
    assert_eq!(
        history_header(&folder),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 9, 0, 0, 0]
    );
}

#[test]
fn p2_the_autosave_files_carry_the_version_of_the_session_migrations() {
    let rig = Rig::with(RigOptions {
        migrations: Some(newer_than_default_migrations()),
        ..RigOptions::default()
    });
    let mut rig = AutosaveRig::start(rig, ScriptAutosaveFs::new(), 0, "autosave");
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 1);
    let folder = rig.folder();
    assert_eq!(read_json(&folder, "project.json")["schema_version"], 10);
    assert_eq!(
        history_header(&folder),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 10, 0, 0, 0]
    );
}

// ---- 解析結果のファイル (f030): A10 の自動保存の段、A11、A14 の自分のセッションのフォルダ ----

mod analysis_files {
    use super::*;
    use crate::project_tests::f030::{
        F, G, H, analysis_names, bytes_of, document_with, frames_of, load_f_and_g, name_of, sorted,
    };
    use crate::project_tests::f033::{corrupt_last_byte, path_of};

    /// 版 0 が F、版 1 が G を参照する編集履歴のセッションに、自動保存を組み込んだもの。
    fn autosaving_f_and_g(fs: &Arc<ScriptAutosaveFs>) -> AutosaveRig {
        let mut rig = AutosaveRig::start(Rig::new(), Arc::clone(fs), 0, "autosave");
        // 自動保存を組み込んだ後に編集履歴を作る (自動保存から見て変更がある)
        load_f_and_g(&mut rig.rig);
        rig
    }

    fn tmp_name_of(spec: crate::project_tests::f030::Spec) -> String {
        format!("{}.tmp", name_of(spec))
    }

    #[test]
    fn a10_autosave_writes_both_analysis_files_before_the_three_files() {
        let fs = ScriptAutosaveFs::new();
        let mut rig = autosaving_f_and_g(&fs);
        // H は保持の場所にあるが、どの版も参照しないので書かない
        rig.session().insert_analysis_frames(frames_of(H));
        rig.tick_at(s(60));
        rig.tick_at(s(60));

        assert_eq!(rig.count(), 1);
        let folder = rig.folder();
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );
        assert_eq!(
            std::fs::read(folder.join("analysis").join(name_of(F))).unwrap(),
            bytes_of(F)
        );
        assert_eq!(
            std::fs::read(folder.join("analysis").join(name_of(G))).unwrap(),
            bytes_of(G)
        );
        // 解析結果のファイルが先、続けて history.bin → session.json → project.json
        assert_eq!(
            fs.names(Op::Rename),
            vec![
                name_of(F),
                name_of(G),
                "history.bin".to_string(),
                "session.json".to_string(),
                "project.json".to_string()
            ]
        );
    }

    #[test]
    fn autosave_without_analysis_does_not_make_the_analysis_folder() {
        let mut rig = AutosaveRig::new();
        rig.rig.add_track(&[0.25; 4]);
        rig.set_volume(-3.0);

        rig.tick_at(s(60));

        assert_eq!(rig.count(), 1);
        assert_eq!(
            entries(&rig.folder()),
            vec![
                "history.bin",
                "project.json",
                "session.json",
                "session.lock"
            ]
        );
    }

    #[test]
    fn the_next_autosave_does_not_rewrite_the_files_and_removes_the_one_no_version_references() {
        let fs = ScriptAutosaveFs::new();
        let mut rig = autosaving_f_and_g(&fs);
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        // Undo して新しい版を作ると、Redo の先 (G を参照する版) が捨てられる
        assert!(rig.session().undo());
        rig.set_volume(-3.0);

        rig.tick_at(s(120));

        assert_eq!(rig.count(), 2);
        let folder = rig.folder();
        assert_eq!(analysis_names(&folder), vec![name_of(F)]);
        // F は 1 回目に書いたきりで、書き直さない
        let rewritten: Vec<String> = fs
            .names(Op::Rename)
            .into_iter()
            .filter(|name| *name == name_of(F))
            .collect();
        assert_eq!(rewritten, vec![name_of(F)]);
        // 保持の場所は手放さない
        assert!(
            rig.session()
                .analysis_frames(&crate::project_tests::f030::hash_of(G))
                .is_some()
        );
    }

    #[test]
    fn a11_a_failed_analysis_write_is_a_write_failure_and_writes_none_of_the_three_files() {
        let fs = ScriptAutosaveFs::new();
        let mut rig = autosaving_f_and_g(&fs);
        // 2 つ目 (G) の `.tmp` の書き込みを失敗させる
        fs.fail(Op::WriteFile, &tmp_name_of(G));

        rig.tick_at(s(60));

        assert_eq!(
            rig.rig.session.autosave_status(),
            AutosaveStatus::WriteFailed {
                dir: rig.root.clone()
            }
        );
        assert_eq!(rig.count(), 0);
        let folder = rig.folder();
        assert_eq!(entries(&folder), vec!["analysis", "session.lock"]);
        // 書けた F は残り、失敗した G の `.tmp` は残らない
        assert_eq!(analysis_names(&folder), vec![name_of(F)]);

        // 失敗を外すと、次の間隔で書ける。 F は書き直さない
        fs.allow();
        rig.tick_at(s(120));

        assert_eq!(rig.count(), 1);
        assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );
        assert!(folder.join("project.json").is_file());
        let tmp_writes: Vec<String> = fs
            .names(Op::WriteFile)
            .into_iter()
            .filter(|name| *name == tmp_name_of(F))
            .collect();
        assert_eq!(tmp_writes, vec![tmp_name_of(F)]);
    }

    #[test]
    fn a11_a_failure_at_each_step_of_the_first_analysis_file_writes_none_of_the_three_files() {
        for (op, name) in [
            (Op::WriteFile, tmp_name_of(F)),
            (Op::SyncFile, tmp_name_of(F)),
            (Op::Rename, name_of(F)),
        ] {
            let fs = ScriptAutosaveFs::new();
            let mut rig = autosaving_f_and_g(&fs);
            fs.fail(op, &name);

            rig.tick_at(s(60));

            assert_eq!(
                rig.rig.session.autosave_status(),
                AutosaveStatus::WriteFailed {
                    dir: rig.root.clone()
                },
                "{op:?}"
            );
            let folder = rig.folder();
            assert_eq!(entries(&folder), vec!["analysis", "session.lock"], "{op:?}");
            assert_eq!(analysis_names(&folder), Vec::<String>::new(), "{op:?}");
        }
    }

    #[test]
    fn a14_a_normal_shutdown_removes_the_session_folder_that_has_the_analysis_folder() {
        let fs = ScriptAutosaveFs::new();
        let mut rig = autosaving_f_and_g(&fs);
        rig.tick_at(s(60));
        let folder = rig.folder();
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );

        rig.session().shutdown_autosave();

        assert!(!folder.exists());
        assert_eq!(entries(&rig.root), Vec::<String>::new());
        let mut removed_files = vec!["project.json".to_string()];
        removed_files.extend(sorted(vec![name_of(F), name_of(G)]));
        removed_files.extend(["history.bin", "session.json", "session.lock"].map(String::from));
        assert_eq!(fs.names(Op::RemoveFile), removed_files);
        assert_eq!(
            fs.names(Op::RemoveDir),
            vec!["analysis".to_string(), format!("0-{PID}")]
        );
    }

    #[test]
    fn a14_a_failed_removal_of_an_analysis_file_keeps_the_folder_and_the_lock_closed() {
        let fs = ScriptAutosaveFs::new();
        let mut rig = autosaving_f_and_g(&fs);
        rig.tick_at(s(60));
        let folder = rig.folder();
        fs.fail(Op::RemoveFile, &name_of(F));

        rig.session().shutdown_autosave();

        // 残りは消し、F と `analysis\` と `session.lock` が残る
        assert!(folder.exists(), "消せなかったので、フォルダは残る");
        assert_eq!(entries(&folder), vec!["analysis", "session.lock"]);
        assert_eq!(analysis_names(&folder), vec![name_of(F)]);
        assert!(lock_is_free(&folder.join("session.lock")));
    }

    // ---- f033: 名前と中身の合わないファイルの書き直し ----

    /// 1 回自動保存した後、F のファイルを 1 バイト化けさせる。 `(自動保存の治具, セッションのフォルダ, 化けた F のバイト列)`。
    fn autosaved_once_with_broken_f(fs: &Arc<ScriptAutosaveFs>) -> (AutosaveRig, PathBuf, Vec<u8>) {
        let mut rig = autosaving_f_and_g(fs);
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        let folder = rig.folder();
        corrupt_last_byte(&path_of(&folder, F));
        let broken = std::fs::read(path_of(&folder, F)).unwrap();
        assert_ne!(broken, bytes_of(F));
        (rig, folder, broken)
    }

    #[test]
    fn b4_an_unreadable_existing_file_is_left_alone_and_the_autosave_is_not_a_failure() {
        let fs = ScriptAutosaveFs::new();
        let (mut rig, folder, broken) = autosaved_once_with_broken_f(&fs);
        let project_before = std::fs::read(folder.join("project.json")).unwrap();
        fs.make_unreadable(&name_of(F));
        rig.set_volume(-3.0);

        rig.tick_at(s(120));

        assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
        assert_eq!(rig.count(), 2);
        // F は化けたまま、その `.tmp` は書かない (書いたのは 1 回目の自動保存だけ)
        assert_eq!(std::fs::read(path_of(&folder, F)).unwrap(), broken);
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );
        let tmp_writes: Vec<String> = fs
            .names(Op::WriteFile)
            .into_iter()
            .filter(|name| *name == tmp_name_of(F))
            .collect();
        assert_eq!(tmp_writes, vec![tmp_name_of(F)]);
        // 3 つのファイルは書き直した (音量の変更が入る)
        assert_ne!(
            std::fs::read(folder.join("project.json")).unwrap(),
            project_before
        );
    }

    #[test]
    fn b5_a_failed_replacement_write_is_a_write_failure_and_leaves_the_broken_file_and_the_three_files()
     {
        let fs = ScriptAutosaveFs::new();
        let (mut rig, folder, broken) = autosaved_once_with_broken_f(&fs);
        let project_before = std::fs::read(folder.join("project.json")).unwrap();
        fs.fail(Op::WriteFile, &tmp_name_of(F));
        rig.set_volume(-3.0);

        rig.tick_at(s(120));

        assert_eq!(
            rig.rig.session.autosave_status(),
            AutosaveStatus::WriteFailed {
                dir: rig.root.clone()
            }
        );
        assert_eq!(rig.count(), 1);
        assert_eq!(std::fs::read(path_of(&folder, F)).unwrap(), broken);
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );
        assert_eq!(
            std::fs::read(folder.join("project.json")).unwrap(),
            project_before
        );
    }

    #[test]
    fn b5_a_failed_replacement_rename_is_a_write_failure_and_leaves_the_broken_file_and_no_tmp() {
        let fs = ScriptAutosaveFs::new();
        let (mut rig, folder, broken) = autosaved_once_with_broken_f(&fs);
        let project_before = std::fs::read(folder.join("project.json")).unwrap();
        fs.fail(Op::Rename, &name_of(F));
        rig.set_volume(-3.0);

        rig.tick_at(s(120));

        assert_eq!(
            rig.rig.session.autosave_status(),
            AutosaveStatus::WriteFailed {
                dir: rig.root.clone()
            }
        );
        assert_eq!(rig.count(), 1);
        assert_eq!(std::fs::read(path_of(&folder, F)).unwrap(), broken);
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );
        assert_eq!(
            std::fs::read(folder.join("project.json")).unwrap(),
            project_before
        );
    }

    #[test]
    fn b6_a_failure_after_replacing_the_broken_file_keeps_the_replaced_file() {
        let fs = ScriptAutosaveFs::new();
        let (mut rig, folder, _) = autosaved_once_with_broken_f(&fs);
        let project_before = std::fs::read(folder.join("project.json")).unwrap();
        // H (新たに参照させた版) の `.tmp` を書けない。 F は H より先に置き換える
        let base = (**rig.rig.session.document()).clone();
        let id = base.tracks()[0].id;
        rig.session().insert_analysis_frames(frames_of(H));
        rig.session()
            .push_version_for_test(document_with(&base, id, H));
        fs.fail(Op::WriteFile, &tmp_name_of(H));

        rig.tick_at(s(120));

        assert_eq!(
            rig.rig.session.autosave_status(),
            AutosaveStatus::WriteFailed {
                dir: rig.root.clone()
            }
        );
        assert_eq!(rig.count(), 1);
        // 置き換えた F は正しいバイト列のまま残り、H のファイルも `.tmp` も残らない
        assert_eq!(std::fs::read(path_of(&folder, F)).unwrap(), bytes_of(F));
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );
        assert_eq!(
            std::fs::read(folder.join("project.json")).unwrap(),
            project_before
        );

        // 失敗を外すと、次の間隔で書ける。 F は書き直さない
        let f_tmp_writes_before = fs
            .names(Op::WriteFile)
            .iter()
            .filter(|name| **name == tmp_name_of(F))
            .count();
        fs.allow();
        rig.tick_at(s(180));

        assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
        assert_eq!(rig.count(), 2);
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G), name_of(H)])
        );
        assert_eq!(std::fs::read(path_of(&folder, F)).unwrap(), bytes_of(F));
        let f_tmp_writes_after = fs
            .names(Op::WriteFile)
            .iter()
            .filter(|name| **name == tmp_name_of(F))
            .count();
        assert_eq!(f_tmp_writes_after, f_tmp_writes_before, "F は書き直さない");
    }
}
