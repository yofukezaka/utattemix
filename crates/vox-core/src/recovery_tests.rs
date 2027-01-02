//! 異常終了で残った自動保存の検出と復旧のテスト (feature doc f007 の `## テスト` の A のうち、vox-core の部分)。
//! 期待値は feature doc の表の literal。 時刻はテストから整数のナノ秒で与える。 止められる偽のファイル操作は、
//! 自動保存の側が `ScriptAutosaveFs`、開くジョブの側が `ScriptFs`。 同期は、チャンネルと条件変数 (`StopHandle`) と、
//! 状態の変化を待つ `poll` で取り、時間では待たない。 画面の文を読むテストは vox-app が持つ。
//!
//! 「残ったセッション」は、`Writer` が自動保存した `project.json`・`history.bin`・`session.json` を、`session.lock` を
//! 開かないフォルダにコピーしたものとする (feature doc の `## テスト` の前文)。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use serde_json::{Value, json};
use vox_io::RealFileOps;
use vox_io::autosave_files::{AutosaveFs, RealAutosaveFs};
use vox_io::project::read_project;

use crate::autosave::{AutosaveSession, AutosaveStatus};
use crate::autosave_tests::{AutosaveRig, PID, entries, lock_is_free, ms, s};
use crate::clock::Clock;
use crate::project_tests::f030::{
    F, G, analysis_names, bytes_of, frames_of, hash_of, load_f_and_g, name_of, sorted,
};
use crate::project_tests::f033::{corrupt_last_byte, path_of};
use crate::project_tests::{
    Rig, RigOptions, generated_mark, generated_mark_json, hand_match_versions, history_header,
    match_by_hand, match_rows, newer_than_default_migrations, read_json, registered_generated_mark,
    rewrite_json, saved_generated_mark, song_project, song_results, write_generated_mark,
};
use crate::test_doubles::autosave_fs::{Op, ScriptAutosaveFs};
use crate::test_doubles::clock::FakeClock;
use crate::test_doubles::project_fs::{Op as FsOp, ScriptFs};
use crate::test_doubles::stop::StopHandle;
use crate::test_support::{
    Capture, TempDir, WAIT_LIMIT, cancelling_hook, l1_wav, load_and_wait, panicking_hook, wait_idle,
};
use crate::{
    Command, FrameOffset, JobId, JobKind, LeftoverSession, Migrations, ProjectOpenFailure, Session,
    SessionEvent, TrackId, TrackRole, ViewSettings,
};
use vox_testkit::wav_f32;

// ---- 残ったセッションを作る側 ----

/// 「A8 と同じ内容」を自動保存した書き手。 トラック 2 つ (`sine`、`sine2`) と音量の変更 2 回 (-3.0、-6.0)。
/// 音源の WAV は書き手の一時フォルダにあるため、復旧するテストが終わるまで残す。
pub(crate) struct Writer {
    rig: AutosaveRig,
}

impl Writer {
    pub(crate) fn new() -> Writer {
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
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        Writer { rig }
    }

    /// 自動保存を済ませた `rig` を書き手にする。
    pub(crate) fn from_rig(rig: AutosaveRig) -> Writer {
        Writer { rig }
    }

    /// `files` (ファイル名と WAV のバイト列) のトラックを順に持つドキュメントを自動保存した書き手。
    fn with_files(files: &[(&str, Vec<u8>)]) -> Writer {
        let mut rig = AutosaveRig::new();
        for (name, bytes) in files {
            rig.rig.add_file(name, bytes);
        }
        assert!(rig.session().apply(Command::SetVolume {
            track: TrackId(1),
            db: -3.0
        }));
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        Writer { rig }
    }

    /// 版 0 が解析結果 F、版 1 が解析結果 G を参照する編集履歴 (トラック 1 つ) を自動保存した書き手。
    /// 自動保存のセッションのフォルダの `analysis\` に F と G のファイルがある。
    fn with_analysis() -> Writer {
        let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
        // 自動保存を組み込んだ後に編集履歴を作る (自動保存から見て変更がある)
        load_f_and_g(&mut rig.rig);
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        Writer { rig }
    }

    /// 自動保存のフォルダ `root` の下に、残ったセッションのフォルダ `name` を作る。 `session.json` は
    /// `saved_at` と `project_path` で書き直し、`session.lock` は空のファイルで、開かない。 `analysis\` と `sources\` が
    /// あれば、中のファイルもコピーする。
    pub(crate) fn leftover(
        &mut self,
        root: &Path,
        name: &str,
        saved_at: i64,
        project_path: Option<&Path>,
    ) -> PathBuf {
        let from = self.rig.folder();
        let to = root.join(name);
        std::fs::create_dir_all(&to).unwrap();
        for file in ["project.json", "history.bin"] {
            std::fs::copy(from.join(file), to.join(file)).unwrap();
        }
        for files_dir in ["analysis", "sources"] {
            if from.join(files_dir).is_dir() {
                std::fs::create_dir_all(to.join(files_dir)).unwrap();
                for entry in std::fs::read_dir(from.join(files_dir)).unwrap() {
                    let name = entry.unwrap().file_name();
                    std::fs::copy(
                        from.join(files_dir).join(&name),
                        to.join(files_dir).join(&name),
                    )
                    .unwrap();
                }
            }
        }
        std::fs::write(to.join("session.lock"), b"").unwrap();
        put_session_json(
            &to,
            &json!({
                "project_path": project_path.map(|path| path.to_string_lossy().into_owned()),
                "saved_at": saved_at,
            }),
        );
        to
    }

    /// 音量の変更をもう 1 回 (計 3 回。 3 回目は 1 つ目のトラックの音量を -9.0 にする) して自動保存し、
    /// そのときの `history.bin` のバイト列を返す。
    fn history_after_a_third_edit(&mut self) -> Vec<u8> {
        assert!(self.rig.session().apply(Command::SetVolume {
            track: TrackId(1),
            db: -9.0
        }));
        self.rig.tick_at(s(120));
        assert_eq!(self.rig.count(), 2);
        std::fs::read(self.rig.folder().join("history.bin")).unwrap()
    }
}

fn put_session_json(folder: &Path, value: &Value) {
    std::fs::write(
        folder.join("session.json"),
        serde_json::to_vec(value).unwrap(),
    )
    .unwrap();
}

/// フォルダの直下のファイルの、名前と全バイト。 サブフォルダ (`analysis\`) の中のファイルは、
/// `<フォルダ名>\<ファイル名>` の名前で加える。
fn snapshot(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            for (inner, bytes) in snapshot(&entry.path()) {
                files.insert(format!("{name}\\{inner}"), bytes);
            }
        } else {
            files.insert(name, std::fs::read(entry.path()).unwrap());
        }
    }
    files
}

// ---- 復旧するアプリ ----

/// 残ったセッションがある自動保存のフォルダで起動したアプリ。 フィールドは、セッション (ロックを持つ) が
/// 一時フォルダより先に捨てられる順に並べる。
pub(crate) struct App {
    pub(crate) rig: AutosaveRig,
    /// 起動時に調べた、提案する順の残ったセッション。
    leftovers: Vec<LeftoverSession>,
    _writers: Vec<Writer>,
    /// 自動保存のフォルダ (`autosave`) を置く一時フォルダ。
    _base: TempDir,
}

impl App {
    pub(crate) fn start(base: TempDir, writers: Vec<Writer>) -> App {
        App::start_with(
            base,
            writers,
            ScriptAutosaveFs::new(),
            RigOptions::default(),
        )
    }

    pub(crate) fn start_with(
        base: TempDir,
        writers: Vec<Writer>,
        fs: Arc<ScriptAutosaveFs>,
        options: RigOptions,
    ) -> App {
        let root = base.path().join("autosave");
        let mut rig = Rig::with(options);
        let clock = FakeClock::new(0);
        let mut autosave = AutosaveSession::start(
            root.clone(),
            Arc::clone(&clock) as Arc<dyn Clock>,
            fs as Arc<dyn AutosaveFs>,
            PID,
        );
        let leftovers = autosave.scan_leftovers();
        rig.session.attach_autosave(autosave);
        App {
            rig: AutosaveRig { rig, clock, root },
            leftovers,
            _writers: writers,
            _base: base,
        }
    }

    pub(crate) fn session(&mut self) -> &mut Session {
        &mut self.rig.rig.session
    }

    fn root(&self) -> PathBuf {
        self.rig.root.clone()
    }

    /// 残ったセッションがちょうど 1 つあるとして、それを返す。
    pub(crate) fn only(&self) -> LeftoverSession {
        assert_eq!(
            self.leftovers.len(),
            1,
            "残ったセッションが 1 つ: {:?}",
            self.leftovers
        );
        self.leftovers[0].clone()
    }

    /// 提案する順の `index` 番目の残ったセッション。
    fn leftover(&self, index: usize) -> LeftoverSession {
        assert!(
            self.leftovers.len() > index,
            "残ったセッションが {} 個以上ある: {:?}",
            index + 1,
            self.leftovers
        );
        self.leftovers[index].clone()
    }

    /// 復旧を始める。
    pub(crate) fn recover(&mut self, leftover: &LeftoverSession) -> JobId {
        let job = self.session().recover(leftover);
        assert!(job.is_some(), "復旧の開くジョブを始められる");
        job.unwrap()
    }

    /// 条件が成り立つまで `poll` を繰り返し、その間の出来事を返す。
    pub(crate) fn poll_until(
        &mut self,
        what: &str,
        mut done: impl FnMut(&mut Session) -> bool,
    ) -> Vec<SessionEvent> {
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut events = Vec::new();
        loop {
            events.extend(self.session().poll());
            if done(self.session()) {
                return events;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::yield_now();
        }
    }

    /// 開くジョブと復旧 (強制の自動保存と、元のフォルダの扱い) と、フォルダを消すワーカーが終わるまで待つ。
    pub(crate) fn settle(&mut self) -> Vec<SessionEvent> {
        self.poll_until("復旧が終わらない", |session| {
            !(session.is_opening()
                || session.recovery_in_progress()
                || session.leftover_cleanup_running()
                || session.autosave_in_flight()
                || !session.source_cleanups_idle_for_test())
        })
    }

    fn track_count(&mut self) -> usize {
        self.session().document().tracks().len()
    }

    fn volumes(&mut self) -> Vec<f64> {
        self.session()
            .document()
            .tracks()
            .iter()
            .map(|track| track.volume_db)
            .collect()
    }
}

/// 「A8 と同じ内容」の残ったセッションが 1 つある状態で起動したアプリ。
pub(crate) fn app_with_leftover() -> App {
    let base = TempDir::new("recovery");
    let mut writer = Writer::new();
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    App::start(base, vec![writer])
}

#[test]
fn karaoke_analysis_j11_recovery_does_not_start_it_but_it_can_be_started_by_hand() {
    let base = TempDir::new("karaoke-recovery");
    let mut rig = AutosaveRig::new();
    let path = rig.rig.tmp.write("karaoke.wav", &l1_wav());
    load_and_wait(&mut rig.rig.session, TrackRole::Karaoke, &path);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let gate = crate::test_estimator::GatedKaraokeAnalyzer::new(
        crate::TempoAnalysis::Undetectable,
        crate::KeyAnalysis::Undetectable,
    );
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            karaoke_analyzer: Some(gate.clone()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert_eq!(app.track_count(), 1);
    assert_eq!(
        app.session()
            .started_job_count_for_test(JobKind::AnalyzeKaraoke),
        0
    );
    assert!(app.session().can_start_karaoke_analysis());
    assert!(app.session().start_karaoke_analysis().is_some());
    gate.release();
}

/// 復旧に関する出来事だけ。
pub(crate) fn recovery_events(events: &[SessionEvent]) -> Vec<SessionEvent> {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                SessionEvent::ProjectRecovered { .. }
                    | SessionEvent::ProjectOpenFailed { .. }
                    | SessionEvent::ProjectOpenedWithoutHistory
            )
        })
        .cloned()
        .collect()
}

pub(crate) fn recovered(project_path: Option<&Path>) -> SessionEvent {
    SessionEvent::ProjectRecovered {
        project_path: project_path.map(Path::to_path_buf),
        view: ViewSettings::default(),
    }
}

fn leftover_of(folder: &Path, saved_at: i64, project_path: Option<&Path>) -> LeftoverSession {
    LeftoverSession {
        folder: folder.to_path_buf(),
        saved_at,
        project_path: project_path.map(Path::to_path_buf),
    }
}

/// A8 と同じ残ったセッション 1 つ (`1000-42`、`saved_at` 1000、`project_path` は一時フォルダの `song.voxproj`) で
/// 起動する前の用意。 `(一時フォルダ, 書き手, 残ったセッションのフォルダ, song.voxproj)`。
fn a8_setup() -> (TempDir, Writer, PathBuf, PathBuf) {
    let base = TempDir::new("recovery");
    let song = base.path().join("song.voxproj");
    let mut writer = Writer::new();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, Some(&song));
    (base, writer, folder, song)
}

/// 排他で開く (開いている間は、アプリが `session.lock` を開けない)。
fn hold_exclusively(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(path)
        .expect("排他で開ける")
}

// ---- A7: 起動時の検出 ----

#[test]
fn a7a_proposes_a_leftover_session_and_keeps_its_lock_open() {
    let (base, writer, folder, song) = a8_setup();
    let mut app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, vec![leftover_of(&folder, 1000, Some(&song))]);
    assert_eq!(
        app.session().pending_leftover(),
        Some(leftover_of(&folder, 1000, Some(&song)))
    );
    assert!(
        !lock_is_free(&folder.join("session.lock")),
        "扱いが決まるまで lock を開いたまま"
    );
}

#[test]
fn a7b_leaves_a_session_whose_lock_another_process_holds() {
    let base = TempDir::new("a7b");
    let mut writer = Writer::new();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let before = snapshot(&folder);
    let held = hold_exclusively(&folder.join("session.lock"));

    let mut app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    assert_eq!(app.session().pending_leftover(), None);
    // 開いている lock は、ほかのプロセスが開いている間は読めない。 閉じてから、フォルダが変わっていないか確かめる
    drop(held);
    assert_eq!(snapshot(&folder), before);
}

#[test]
fn a7c_no_session_folder_means_no_proposal() {
    let mut app = App::start(TempDir::new("a7c"), Vec::new());

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    assert_eq!(app.session().pending_leftover(), None);
}

#[test]
fn a7d_deletes_a_leftover_session_without_project_json_and_proposes_nothing() {
    let base = TempDir::new("a7d");
    let mut writer = Writer::new();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    std::fs::remove_file(folder.join("project.json")).unwrap();

    let app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    assert!(!folder.exists(), "project.json のないフォルダは消える");
}

#[test]
fn a7e_ignores_a_folder_without_a_lock_and_does_not_create_one() {
    let base = TempDir::new("a7e");
    let mut writer = Writer::new();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    std::fs::remove_file(folder.join("session.lock")).unwrap();
    let before = snapshot(&folder);

    let app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    assert_eq!(snapshot(&folder), before);
    assert!(!folder.join("session.lock").exists());
}

#[test]
fn a7fgjkop_ignores_a_session_json_that_is_missing_or_invalid_and_closes_the_lock() {
    let base = TempDir::new("a7-invalid");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let song = base.path().join("song.voxproj");
    // 名前 → session.json の中身 (None は session.json を置かない)
    let cases: Vec<(&str, Option<&str>)> = vec![
        ("1000-1", None),
        ("1000-2", Some("{")),
        ("1000-3", Some(r#"{"project_path": null, "saved_at": "x"}"#)),
        ("1000-4", Some(r#"{"project_path": null, "saved_at": 1.5}"#)),
        (
            "1000-5",
            Some(r#"{"project_path": null, "saved_at": 1000.0}"#),
        ),
        ("1000-6", Some(r#"{"project_path": null, "saved_at": 1e3}"#)),
        ("1000-7", Some(r#"{"project_path": 1, "saved_at": 1000}"#)),
        ("1000-8", Some(r#"{"saved_at": 1000}"#)),
        ("1000-9", Some(r#"{"project_path": "", "saved_at": 1000}"#)),
        (
            "1000-10",
            Some(r#"{"project_path": "song.voxproj", "saved_at": 1000}"#),
        ),
        ("1000-11", Some(r#"{"project_path": null}"#)),
        ("1000-12", Some("[]")),
        (
            "1000-13",
            Some(r#"{"project_path": null, "saved_at": null}"#),
        ),
        (
            "1000-14",
            Some(r#"{"project_path": "\\song.voxproj", "saved_at": 1000}"#),
        ),
    ];
    let mut folders = Vec::new();
    for (name, content) in &cases {
        let folder = writer.leftover(&root, name, 1000, Some(&song));
        match content {
            Some(content) => std::fs::write(folder.join("session.json"), content).unwrap(),
            None => std::fs::remove_file(folder.join("session.json")).unwrap(),
        }
        folders.push((folder.clone(), snapshot(&folder)));
    }

    let app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    for (folder, before) in &folders {
        assert_eq!(&snapshot(folder), before, "{}", folder.display());
        assert!(
            lock_is_free(&folder.join("session.lock")),
            "アプリが閉じている: {}",
            folder.display()
        );
    }
}

#[test]
fn a7hi_mn_ignores_names_that_do_not_match_and_files_in_the_autosave_folder() {
    let base = TempDir::new("a7-names");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let mut before = Vec::new();
    for name in ["backup", "1000-42-2-3", "1000-x", "x-1000", "1000", "-1-2"] {
        let folder = writer.leftover(&root, name, 1000, None);
        before.push((folder.clone(), snapshot(&folder)));
    }
    std::fs::write(root.join("note.txt"), b"memo").unwrap();

    let app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    for (folder, snapshot_before) in &before {
        assert_eq!(&snapshot(folder), snapshot_before, "{}", folder.display());
        assert!(lock_is_free(&folder.join("session.lock")));
    }
    assert_eq!(std::fs::read(root.join("note.txt")).unwrap(), b"memo");
}

#[test]
fn a7l_proposes_a_session_whose_name_has_a_collision_number() {
    let base = TempDir::new("a7l");
    let mut writer = Writer::new();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42-2", 1000, None);

    let app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, vec![leftover_of(&folder, 1000, None)]);
}

#[test]
fn a7_a_file_named_like_a_session_is_not_a_session() {
    let base = TempDir::new("a7-file");
    let root = base.path().join("autosave");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("1000-42"), b"not a folder").unwrap();

    let app = App::start(base, Vec::new());

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    assert_eq!(
        std::fs::read(root.join("1000-42")).unwrap(),
        b"not a folder"
    );
}

#[test]
fn a7_does_not_treat_its_own_session_folder_as_a_leftover() {
    let app = App::start(TempDir::new("a7-own"), Vec::new());

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    assert_eq!(entries(&app.root()), vec![format!("0-{PID}")]);
}

// ---- A34: 並べ替えと saved_at の範囲 ----

#[test]
fn a34_orders_by_saved_at_descending_then_folder_name_descending() {
    let base = TempDir::new("a34-order");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let a = writer.leftover(&root, "5000-1", 1000, None);
    let b = writer.leftover(&root, "6000-1", 1000, None);
    let c = writer.leftover(&root, "1000-42", 3000, None);
    let d = writer.leftover(&root, "7000-1", 2000, None);
    let mut app = App::start(base, vec![writer]);

    assert_eq!(
        app.leftovers,
        vec![
            leftover_of(&c, 3000, None),
            leftover_of(&d, 2000, None),
            leftover_of(&b, 1000, None),
            leftover_of(&a, 1000, None),
        ]
    );
    assert_eq!(
        app.session().pending_leftover(),
        Some(leftover_of(&c, 3000, None))
    );
}

#[test]
fn a34_discarding_the_first_proposes_the_next_in_the_same_order() {
    let base = TempDir::new("a34-discard");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let five = writer.leftover(&root, "5000-1", 1000, None);
    let six = writer.leftover(&root, "6000-1", 1000, None);
    let mut app = App::start(base, vec![writer]);
    let first = app.leftover(0);
    assert_eq!(first, leftover_of(&six, 1000, None));

    app.session().discard_leftover(&first);
    app.settle();

    assert!(!six.exists(), "6000-1 が消える");
    assert!(five.exists(), "5000-1 が残る");
    assert_eq!(
        app.session().pending_leftover(),
        Some(leftover_of(&five, 1000, None))
    );
}

#[test]
fn a34_proposes_saved_at_0_but_ignores_minus_1() {
    let base = TempDir::new("a34-low");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let zero = writer.leftover(&root, "1000-1", 0, None);
    let minus = writer.leftover(&root, "1000-2", -1, None);
    let before = snapshot(&minus);

    let app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, vec![leftover_of(&zero, 0, None)]);
    assert_eq!(snapshot(&minus), before);
    assert!(lock_is_free(&minus.join("session.lock")));
}

#[test]
fn a34_proposes_saved_at_253402300799_but_ignores_253402300800() {
    let base = TempDir::new("a34-high");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let max = writer.leftover(&root, "1000-1", 253_402_300_799, None);
    let over = writer.leftover(&root, "1000-2", 253_402_300_800, None);
    let before = snapshot(&over);

    let app = App::start(base, vec![writer]);

    assert_eq!(
        app.leftovers,
        vec![leftover_of(&max, 253_402_300_799, None)]
    );
    assert_eq!(snapshot(&over), before);
    assert!(lock_is_free(&over.join("session.lock")));
}

// ---- A8、A8b: 復旧 ----

#[test]
fn a8_recovers_the_document_binds_the_project_path_and_force_autosaves() {
    let (base, writer, folder, song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(Some(&song))]);
    assert_eq!(app.track_count(), 2);
    assert_eq!(app.volumes(), vec![-3.0, -6.0]);
    assert_eq!(app.session().project_path(), Some(song.as_path()));
    assert!(app.session().is_dirty());
    // 時刻を進めずに、今回のセッションに 1 回自動保存する
    assert_eq!(app.rig.count(), 1);
    assert_eq!(app.session().autosave_attempts(), 1);
    let own = app.rig.folder();
    assert!(own.join("project.json").is_file());
    let session_json: Value =
        serde_json::from_slice(&std::fs::read(own.join("session.json")).unwrap()).unwrap();
    assert_eq!(
        session_json["project_path"],
        Value::String(song.to_string_lossy().into_owned())
    );
    // その後に、元のセッションのフォルダが消える
    assert!(!folder.exists());
    // 編集履歴ごと復旧している: Undo を 2 回すると音量が 0.0 に戻る
    assert!(app.session().undo());
    assert!(app.session().undo());
    assert_eq!(app.volumes(), vec![0.0, 0.0]);
    assert_eq!(app.session().pending_leftover(), None);
}

#[test]
fn p1_a_recovery_does_not_add_to_the_recent_projects_but_a_save_afterwards_does() {
    let (base, writer, _folder, song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(Some(&song))]);
    assert_eq!(app.session().recent_projects(), &[] as &[PathBuf]);

    let saved_at = app.rig.rig.dir("after.voxproj");
    let saved_events = app.rig.rig.save(&app.rig.rig.dir("after"));
    assert_eq!(
        saved_events,
        vec![SessionEvent::ProjectSaved {
            path: saved_at.clone()
        }]
    );
    assert_eq!(app.session().recent_projects(), [saved_at]);
}

#[test]
fn l9_recovery_clears_the_loop_range_and_keeps_the_loop_setting() {
    let (base, writer, _folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    assert!(
        app.session()
            .set_loop_range(Some((crate::Seconds(1.0), crate::Seconds(2.0))))
    );
    app.session().set_loop(true);

    app.recover(&leftover);
    app.settle();

    assert_eq!(app.session().loop_range(), None);
    assert!(app.session().is_looping());
}

/// 版 5 で自動保存したフォルダ `dir` の `project.json` の `document` と `history.bin` の `versions[]` から、版 5 で加わった
/// `key` と `auto_pitch` のキーを除く。 `schema_version` とヘッダーの版は変えない。
fn remove_key_and_auto_pitch(dir: &Path) {
    rewrite_json(dir, "project.json", |project| {
        let document = project["document"].as_object_mut().unwrap();
        assert!(document.remove("key").is_some());
        assert!(document.remove("auto_pitch").is_some());
    });
    rewrite_json(dir, "history.bin", |history| {
        for version in history["versions"].as_array_mut().unwrap() {
            let version = version.as_object_mut().unwrap();
            assert!(version.remove("key").is_some());
            assert!(version.remove("auto_pitch").is_some());
        }
    });
}

/// 版 5 で自動保存したフォルダ `dir` の `project.json` と `history.bin` を版 4 の形にする (`key` と `auto_pitch` のキーを除き、
/// `schema_version` とヘッダーの版を 4 にする)。 リポジトリには版 4 のファイルを置かないため、版 4 のセッションはこの関数で作る。
pub(crate) fn downgrade_to_v4(dir: &Path) {
    remove_key_and_auto_pitch(dir);
    rewrite_json(dir, "project.json", |project| {
        project["schema_version"] = json!(4);
    });
    let path = dir.join("history.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[8..12].copy_from_slice(&4u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
}

/// 版 3 で自動保存したフォルダ `dir` の `project.json` と `history.bin` を版 1 の形にする (トラックの `analysis` と
/// `pitch_marks` のキーと `history.bin` の `phrases` を除き、`schema_version` とヘッダーの版を 1 にする)。 解析結果を持たない
/// ドキュメントでだけ使う。 リポジトリには版 1 のファイルを置かないため、版 1 のセッションはこの関数で作る。
pub(crate) fn downgrade_to_v1(dir: &Path) {
    remove_key_and_auto_pitch(dir);
    rewrite_json(dir, "project.json", |project| {
        project["schema_version"] = json!(1);
        // 版 3 で加わった `pitch_marks` も除く (版 1 にはない)
        project.as_object_mut().unwrap().remove("pitch_marks");
        for track in project["document"]["tracks"].as_array_mut().unwrap() {
            assert_eq!(track["analysis"], Value::Null, "解析結果を持たない");
            assert!(track.as_object_mut().unwrap().remove("analysis").is_some());
        }
    });
    rewrite_json(dir, "history.bin", |history| {
        assert_eq!(history["phrases"], json!({}), "フレーズを持たない");
        assert!(history.as_object_mut().unwrap().remove("phrases").is_some());
        for track in history["tracks"].as_object_mut().unwrap().values_mut() {
            assert_eq!(track["analysis"], Value::Null, "解析結果を持たない");
            assert!(track.as_object_mut().unwrap().remove("analysis").is_some());
        }
    });
    let path = dir.join("history.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
}

/// 版 3 で保存・自動保存したフォルダ `dir` の `project.json` と `history.bin` を版 2 の形にする (`project.json` の
/// `pitch_marks` のキーを除き、`schema_version` とヘッダーの版を 2 にする)。 `history.bin` の JSON は版 3 と同じ。
/// リポジトリには版 2 のファイルを置かないため、版 2 のプロジェクトとセッションはこの関数で作る。
pub(crate) fn downgrade_to_v2(dir: &Path) {
    rewrite_json(dir, "project.json", |project| {
        project["schema_version"] = json!(2);
        assert!(
            project
                .as_object_mut()
                .unwrap()
                .remove("pitch_marks")
                .is_some(),
            "版 3 のファイルは pitch_marks を持つ"
        );
    });
    let path = dir.join("history.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
}

#[test]
fn a_v1_autosave_session_recovers_like_a_v1_project() {
    let base = TempDir::new("v9");
    let mut writer = Writer::new();
    downgrade_to_v1(&writer.rig.folder());
    // 前提: 残ったセッションは版 1 の形になっている
    let source = writer.rig.folder();
    assert_eq!(read_json(&source, "project.json")["schema_version"], 1);
    assert!(
        read_json(&source, "project.json")["document"]["tracks"][0]
            .get("analysis")
            .is_none()
    );
    assert_eq!(
        history_header(&source),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 1, 0, 0, 0]
    );
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと開く (「編集履歴を読み込めなかった」にならない)
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(app.track_count(), 2);
    assert!(
        app.session()
            .document()
            .tracks()
            .iter()
            .all(|track| track.analysis.is_none()),
        "すべてのトラックが解析結果なし"
    );
    assert_eq!(app.volumes(), vec![-3.0, -6.0]);
    // キーなし、補正の記録なし (編集履歴のすべての版でも)
    for version in app.session().history_parts().0 {
        assert_eq!(version.key(), None);
        assert_eq!(version.auto_pitch(), None);
    }
    // 復旧の強制の自動保存は版 14 で書く
    let own = app.rig.folder();
    assert_eq!(read_json(&own, "project.json")["schema_version"], 14);
    // Undo で前の版 (2 つ目のトラックの音量の変更の前) に戻る
    assert!(app.session().undo());
    assert_eq!(app.volumes(), vec![-3.0, 0.0]);
    // もう 1 回の Undo で、音量の変更の前 (トラック 2 つ) に戻る。 さらに 2 回で、トラックを加える前 (空) に戻り、
    // それより前はない
    assert!(app.session().undo());
    assert_eq!(app.volumes(), vec![0.0, 0.0]);
    assert!(app.session().can_undo());
    assert!(app.session().undo());
    assert_eq!(app.track_count(), 1);
    assert!(app.session().undo());
    assert_eq!(app.track_count(), 0);
    assert!(!app.session().can_undo());
}

#[test]
fn t7_recovery_drops_sources_only_the_old_document_used() {
    let base = TempDir::new("recovery");
    let song = base.path().join("song.voxproj");
    let mut writer = Writer::with_files(&[
        ("a.wav", wav_f32(1, 48000, &[0.25; 4])),
        ("b.wav", wav_f32(1, 48000, &[0.5; 4])),
    ]);
    let a = writer.rig.rig.session.document().tracks()[0].source;
    let b = writer.rig.rig.session.document().tracks()[1].source;
    assert_ne!(a, b);
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, Some(&song));
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    // 復旧の前のセッション: B と C のトラックを持つ
    app.rig.rig.add_file("b.wav", &wav_f32(1, 48000, &[0.5; 4]));
    app.rig
        .rig
        .add_file("c.wav", &wav_f32(1, 48000, &[0.75; 4]));
    let c = app.session().document().tracks()[1].source;
    assert_eq!(app.session().document().tracks()[0].source, b);
    assert_eq!(app.session().cached_render_sources(), HashSet::from([b, c]));
    let rendered_before = app.session().render_count();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(Some(&song))]);
    assert_eq!(app.session().cached_render_sources(), HashSet::from([a, b]));
    assert_eq!(app.session().render_count(), rendered_before + 1);
}

#[test]
fn t11_hand_matches_are_recovered_from_the_autosave_with_their_history() {
    let mut rig = AutosaveRig::new();
    match_by_hand(&mut rig.rig);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let base = TempDir::new("recovery-matches");
    let mut writer = Writer::from_rig(rig);
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    let versions = hand_match_versions();
    assert_eq!(match_rows(app.session()), versions[3]);
    for expected in versions[..3].iter().rev() {
        assert!(app.session().undo());
        assert_eq!(&match_rows(app.session()), expected);
    }
}

#[test]
fn a8b_keeps_the_original_and_closes_its_lock_when_the_forced_autosave_fails() {
    let (base, writer, folder, _song) = a8_setup();
    let fs = ScriptAutosaveFs::new();
    fs.fail(Op::WriteFile, "");
    let mut app = App::start_with(base, vec![writer], fs, RigOptions::default());
    let leftover = app.only();
    let root = app.root();

    app.recover(&leftover);
    app.settle();

    assert_eq!(app.track_count(), 2);
    assert!(folder.exists(), "元のセッションのフォルダは残る");
    assert!(lock_is_free(&folder.join("session.lock")));
    assert_eq!(
        app.session().autosave_status(),
        AutosaveStatus::WriteFailed { dir: root }
    );
    assert_eq!(app.rig.count(), 0);
    assert_eq!(app.session().autosave_attempts(), 1);
    assert_eq!(app.session().pending_leftover(), None);
}

#[test]
fn a8_the_forced_autosave_does_not_wait_for_the_interval() {
    let (base, writer, folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.rig.clock.set(ms(1));

    app.recover(&leftover);
    app.settle();

    assert_eq!(app.rig.count(), 1);
    assert!(!folder.exists());
}

// ---- A9: 破棄 ----

#[test]
fn a9a_discard_deletes_the_folder_and_keeps_the_document_empty() {
    let (base, writer, folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    assert!(
        !lock_is_free(&folder.join("session.lock")),
        "提案が出ている間は開けない"
    );

    app.session().discard_leftover(&leftover);
    app.settle();

    assert!(!folder.exists());
    assert_eq!(app.track_count(), 0);
    assert_eq!(app.session().pending_leftover(), None);
}

fn two_leftovers() -> (TempDir, Writer, PathBuf, PathBuf) {
    let base = TempDir::new("a9-two");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let older = writer.leftover(&root, "1000-42", 1000, None);
    let newer = writer.leftover(&root, "2000-42", 2000, None);
    (base, writer, older, newer)
}

#[test]
fn a9b_discard_then_recover_leaves_neither_folder() {
    let (base, writer, older, newer) = two_leftovers();
    let mut app = App::start(base, vec![writer]);
    let first = app.leftover(0);
    assert_eq!(
        first,
        leftover_of(&newer, 2000, None),
        "最初は saved_at 2000"
    );

    app.session().discard_leftover(&first);
    let second = app.session().pending_leftover();
    assert_eq!(second, Some(leftover_of(&older, 1000, None)));
    app.recover(&second.unwrap());
    app.settle();

    assert_eq!(app.track_count(), 2);
    assert!(!newer.exists());
    assert!(!older.exists());
}

#[test]
fn a9c_recovering_the_first_closes_the_rest_and_keeps_their_folders() {
    let (base, writer, older, newer) = two_leftovers();
    let mut app = App::start(base, vec![writer]);
    let first = app.leftover(0);
    assert_eq!(first, leftover_of(&newer, 2000, None));

    app.recover(&first);
    app.settle();

    assert_eq!(app.track_count(), 2);
    assert!(!newer.exists(), "復旧した 2000 のフォルダは消える");
    assert!(older.exists(), "1000 のフォルダは残る");
    assert!(lock_is_free(&older.join("session.lock")));
    assert_eq!(app.session().pending_leftover(), None);
}

#[test]
fn close_leftovers_closes_every_lock_and_keeps_the_folders() {
    let (base, writer, older, newer) = two_leftovers();
    let mut app = App::start(base, vec![writer]);
    assert!(!lock_is_free(&older.join("session.lock")));
    assert!(!lock_is_free(&newer.join("session.lock")));

    app.session().close_leftovers();

    assert!(older.join("project.json").is_file());
    assert!(newer.join("project.json").is_file());
    assert!(lock_is_free(&older.join("session.lock")));
    assert!(lock_is_free(&newer.join("session.lock")));
    assert_eq!(app.session().pending_leftover(), None);
}

#[test]
fn recover_refuses_a_session_that_is_not_a_proposal() {
    let (base, writer, _folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let real = app.only();
    let unknown = leftover_of(&app.root().join("9999-9"), 5, None);

    assert_eq!(app.session().recover(&unknown), None);
    app.recover(&real);
    // 復旧の最中は、もう 1 つは始めない
    assert_eq!(app.session().recover(&real), None);
    app.settle();
}

// ---- A12、A17、A23: 失敗 ----

#[test]
fn a12_a_broken_project_json_is_reported_as_broken_and_the_folder_is_deleted() {
    let (base, writer, folder, _song) = a8_setup();
    std::fs::write(folder.join("project.json"), b"broken").unwrap();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(
        recovery_events(&events),
        vec![SessionEvent::ProjectOpenFailed {
            path: folder.clone(),
            failure: ProjectOpenFailure::RecoveryBroken
        }]
    );
    assert!(!folder.exists(), "復旧できなかったフォルダは消える");
    assert_eq!(app.track_count(), 0);
    assert!(!app.session().is_dirty());
    assert_eq!(app.session().pending_leftover(), None);
}

#[test]
fn a17_a_newer_version_keeps_the_folder_and_proposes_the_next() {
    let base = TempDir::new("a17");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let older = writer.leftover(&root, "1000-42", 1000, None);
    let newer = writer.leftover(&root, "2000-42", 2000, None);
    rewrite_json(&newer, "project.json", |value| {
        value["schema_version"] = json!(15);
    });
    let before = snapshot(&newer);
    let mut app = App::start(base, vec![writer]);
    let first = app.leftover(0);
    assert_eq!(first, leftover_of(&newer, 2000, None));

    app.recover(&first);
    let events = app.settle();

    assert_eq!(
        recovery_events(&events),
        vec![SessionEvent::ProjectOpenFailed {
            path: newer.clone(),
            failure: ProjectOpenFailure::NewerVersion
        }]
    );
    assert_eq!(
        snapshot(&newer),
        before,
        "新しい版のフォルダは消さず、変えない"
    );
    assert!(lock_is_free(&newer.join("session.lock")));
    assert_eq!(
        app.session().pending_leftover(),
        Some(leftover_of(&older, 1000, None)),
        "続けて saved_at 1000 のものを提案する"
    );
    assert_eq!(app.track_count(), 0);
}

#[test]
fn a23_an_edit_during_the_open_job_stops_the_remaining_proposals_after_a_failure() {
    let base = TempDir::new("a23");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let older = writer.leftover(&root, "1000-1", 1000, None);
    let broken = writer.leftover(&root, "2000-1", 2000, None);
    std::fs::write(broken.join("project.json"), b"broken").unwrap();
    let fs = ScriptFs::new();
    let stopped = fs.stop(FsOp::OpenRead, r"2000-1\project.json");
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    let first = app.leftover(0);
    assert_eq!(first, leftover_of(&broken, 2000, None));

    app.recover(&first);
    stopped.wait_arrived();
    assert_eq!(
        app.session().pending_leftover(),
        None,
        "開くジョブの最中は、次のセッションを提案しない"
    );
    // 開くジョブの最中に、L1 の WAV を読み込む
    let wav = app.rig.rig.tmp.write("edit.wav", &l1_wav());
    app.session().start_load(TrackRole::Karaoke, wav);
    app.rig.rig.wait_loads();
    assert_eq!(app.track_count(), 1);
    stopped.release();
    let events = app.settle();

    assert_eq!(
        recovery_events(&events),
        vec![SessionEvent::ProjectOpenFailed {
            path: broken.clone(),
            failure: ProjectOpenFailure::RecoveryBroken
        }]
    );
    assert_eq!(app.track_count(), 1, "読み込んだトラックが残る");
    assert_eq!(app.session().pending_leftover(), None, "2 つ目は提案しない");
    assert!(!broken.exists());
    assert!(older.exists());
    assert!(lock_is_free(&older.join("session.lock")));
}

// ---- A16、A37: 開くジョブの最中 ----

/// A8 と同じ残ったセッションで、ソース `sine.wav` の最初の読み取りで止まる偽のファイル操作を使って起動する。
fn stopped_open_app(project_path: Option<bool>) -> (App, PathBuf, Arc<StopHandle>) {
    let base = TempDir::new("stopped-open");
    let root = base.path().join("autosave");
    let song = base.path().join("song.voxproj");
    let mut writer = Writer::new();
    let folder = writer.leftover(
        &root,
        "1000-42",
        1000,
        project_path.unwrap_or(true).then_some(song.as_path()),
    );
    let fs = ScriptFs::new();
    let stopped = fs.stop(FsOp::OpenRead, "sine.wav");
    let app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    (app, folder, stopped)
}

#[test]
fn a16a_cancelling_the_open_job_keeps_the_document_and_the_folder_and_closes_the_rest() {
    let (mut app, folder, stopped) = stopped_open_app(None);
    let leftover = app.only();

    let job = app.recover(&leftover);
    stopped.wait_arrived();
    let jobs = app.session().jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id, job);
    assert_eq!(jobs[0].kind, JobKind::OpenProject);
    assert_eq!(jobs[0].file_name, "song.voxproj");
    app.session().cancel_job(job);
    stopped.release();
    let events = app.settle();

    assert_eq!(recovery_events(&events), Vec::<SessionEvent>::new());
    assert_eq!(app.track_count(), 0);
    assert_eq!(app.session().project_path(), None);
    assert!(!app.session().is_dirty());
    assert!(folder.exists(), "元のセッションのフォルダは残る");
    assert!(lock_is_free(&folder.join("session.lock")));
    assert_eq!(app.rig.count(), 0);
    assert_eq!(app.session().autosave_attempts(), 0);
    assert_eq!(app.session().pending_leftover(), None);
}

#[test]
fn a16b_an_edit_during_the_open_job_stays_after_the_cancel() {
    let (mut app, folder, stopped) = stopped_open_app(None);
    let leftover = app.only();

    let job = app.recover(&leftover);
    stopped.wait_arrived();
    let wav = app.rig.rig.tmp.write("extra.wav", &l1_wav());
    app.session().start_load(TrackRole::Karaoke, wav);
    app.rig.rig.wait_loads();
    assert_eq!(app.track_count(), 1);
    app.session().cancel_job(job);
    stopped.release();
    app.settle();

    assert_eq!(app.track_count(), 1, "読み込んだトラックが残る");
    assert!(app.session().is_dirty());
    assert_eq!(app.session().project_path(), None);
    assert!(folder.exists());
    assert!(lock_is_free(&folder.join("session.lock")));
}

#[test]
fn a37_the_open_job_row_is_named_untitled_when_the_project_path_is_null() {
    let (mut app, _folder, stopped) = stopped_open_app(Some(false));
    let leftover = app.only();
    assert_eq!(leftover.project_path, None);

    let job = app.recover(&leftover);
    stopped.wait_arrived();
    let jobs = app.session().jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].kind, JobKind::OpenProject);
    assert_eq!(jobs[0].file_name, "無題");
    app.session().cancel_job(job);
    stopped.release();
    app.settle();
}

// ---- A28: 編集履歴を読み込めない ----

#[test]
fn a28_a_history_written_after_the_project_opens_without_history() {
    let base = TempDir::new("a28");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let folder = writer.leftover(&root, "1000-42", 1000, None);
    // 2 回目の自動保存で `history.bin` と `session.json` を書いた後、`project.json` を書く前に落ちた状態
    let history = writer.history_after_a_third_edit();
    std::fs::write(folder.join("history.bin"), history).unwrap();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(
        recovery_events(&events),
        vec![recovered(None), SessionEvent::ProjectOpenedWithoutHistory]
    );
    assert_eq!(app.track_count(), 2);
    assert!(app.session().opened_without_history());
    assert!(!app.session().can_undo());
}

// ---- A32、A36、A43: 復旧した後の状態 ----

#[test]
fn a32_a_recovery_without_a_project_path_is_untitled_and_unsaved() {
    let base = TempDir::new("a32");
    let mut writer = Writer::new();
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert_eq!(app.track_count(), 2);
    assert_eq!(app.session().project_path(), None);
    assert!(app.session().is_dirty());
    assert!(!app.session().opened_without_history());
}

#[test]
fn a36_a_recovered_session_is_dirty_for_every_version_until_it_is_saved() {
    let (base, writer, _folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.recover(&leftover);
    app.settle();
    assert!(app.session().is_dirty());

    // Undo を 2 回、Redo を 2 回: 復旧した直後の版に戻っても、未保存の変更あり
    assert!(app.session().undo());
    assert!(app.session().undo());
    assert!(app.session().is_dirty());
    assert!(app.session().redo());
    assert!(app.session().redo());
    assert!(app.session().is_dirty(), "復旧した直後の版に戻っても");

    // プロジェクトの保存に成功すると終わる
    let target = app.rig.rig.dir("saved");
    let events = app.rig.rig.save(&target);
    assert_eq!(
        events,
        vec![SessionEvent::ProjectSaved {
            path: app.rig.rig.dir("saved.voxproj")
        }]
    );
    assert!(!app.session().is_dirty());
}

#[test]
fn a43a_a_new_project_ends_the_state_without_a_saved_version() {
    let (base, writer, _folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.recover(&leftover);
    app.settle();
    assert!(app.session().is_dirty());

    assert!(app.session().new_project());

    assert!(!app.session().is_dirty());
    assert_eq!(app.session().project_path(), None);
}

#[test]
fn a43b_opening_a_project_ends_the_state_without_a_saved_version() {
    let mut s4_writer = Rig::new();
    let s4 = s4_writer.s4_project();
    let (base, writer, _folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.recover(&leftover);
    app.settle();
    assert!(app.session().is_dirty());

    assert!(app.session().open_project(s4.clone()).is_some());
    app.settle();

    assert!(!app.session().is_dirty());
    assert_eq!(app.session().project_path(), Some(s4.as_path()));
}

// ---- A44: 強制の自動保存と基準時刻 ----

#[test]
fn a44_the_base_time_is_when_the_forced_autosave_started() {
    let (base, writer, _folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.rig.clock.set(s(10));
    app.recover(&leftover);
    app.settle();
    assert_eq!(app.rig.count(), 1);
    app.rig.clock.set(s(20));
    app.rig.set_volume(-9.0);

    app.rig.tick_at(ms(69_999));
    assert_eq!(app.rig.count(), 1);

    app.rig.tick_at(ms(70_000));
    assert_eq!(app.rig.count(), 2);
}

// ---- A31、A38: 通常の自動保存の書き込み中の復旧と終了 ----

/// A31 の途中まで: A8 と同じ残ったセッションで、10 秒に復旧を始めて開くジョブのソースの読み取りを止め、20 秒に L1 の
/// WAV を読み込み、80 秒の判定で通常の自動保存を始めてその書き込みを止める。 続けて開くジョブを再開し、完了
/// (ドキュメントの差し替え) まで進める。
struct WaitingForForced {
    app: App,
    original: PathBuf,
    before: BTreeMap<String, Vec<u8>>,
    write_stop: Arc<StopHandle>,
}

fn waiting_for_the_forced_autosave() -> WaitingForForced {
    let base = TempDir::new("a31");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let original = writer.leftover(&root, "1000-42", 1000, None);
    let before = snapshot(&original);
    let open_fs = ScriptFs::new();
    let open_stop = open_fs.stop(FsOp::OpenRead, "sine.wav");
    let write_fs = ScriptAutosaveFs::new();
    let write_stop = write_fs.stop(Op::WriteFile, "history.bin.tmp");
    let mut app = App::start_with(
        base,
        vec![writer],
        write_fs,
        RigOptions {
            fs: Some(open_fs.clone()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();
    app.rig.clock.set(s(10));
    app.recover(&leftover);
    open_stop.wait_arrived();
    // 起動直後のドキュメントへの変更になる
    app.rig.clock.set(s(20));
    let wav = app.rig.rig.tmp.write("edit.wav", &l1_wav());
    app.session().start_load(TrackRole::Karaoke, wav);
    app.rig.rig.wait_loads();
    assert_eq!(app.track_count(), 1);
    // 80 秒の判定で、通常の自動保存を始めて止める
    app.rig.tick_without_waiting(s(80));
    write_stop.wait_arrived();
    assert_eq!(app.session().autosave_attempts(), 1);
    // 開くジョブを再開して、完了させる
    open_stop.release();
    app.poll_until("開くジョブが終わらない", |session| {
        !session.is_opening()
    });
    WaitingForForced {
        app,
        original,
        before,
        write_stop,
    }
}

#[test]
fn a31_the_forced_autosave_waits_for_the_normal_write_in_flight() {
    let WaitingForForced {
        mut app,
        original,
        write_stop,
        ..
    } = waiting_for_the_forced_autosave();

    // 通常の自動保存の書き込みが止まっている間: 強制の自動保存はまだ始まらない
    assert_eq!(
        app.track_count(),
        2,
        "復旧したドキュメントに差し替わっている"
    );
    assert_eq!(app.rig.count(), 0);
    assert_eq!(app.session().autosave_attempts(), 1);
    assert!(app.session().autosave_in_flight());
    assert!(app.session().recovery_in_progress());
    assert!(original.exists(), "元のセッションのフォルダは残る");

    // 通常の自動保存の再開の後: 通常の自動保存が終わってから強制の自動保存が行われる
    write_stop.release();
    app.settle();

    assert_eq!(app.rig.count(), 2);
    assert_eq!(app.session().autosave_attempts(), 2);
    assert_eq!(app.rig.read_project().project.document.tracks().len(), 2);
    assert!(
        !original.exists(),
        "強制の自動保存の後に元のフォルダが消える"
    );
}

#[test]
fn a38_closing_while_waiting_for_the_forced_autosave_does_not_start_it_and_keeps_the_original() {
    let WaitingForForced {
        mut app,
        original,
        before,
        write_stop,
    } = waiting_for_the_forced_autosave();
    let own = app.rig.folder();
    assert!(app.session().autosave_in_flight(), "書き込みの完了を待つ");
    assert!(original.exists());

    // ウィンドウを閉じる操作の 1 段目: 待たずに戻る
    app.session().cancel_all_and_wait();
    app.session().begin_shutdown_autosave();
    assert!(
        app.session().autosave_in_flight(),
        "通常の書き込みはまだ最中"
    );
    assert!(
        original.exists(),
        "再開の前は、元のセッションのフォルダが残っている"
    );
    assert_eq!(app.session().autosave_attempts(), 1);
    // 通常の書き込みを再開させ、アプリの描画ループと同じに、終わるまで poll する
    write_stop.release();
    app.poll_until("通常の書き込みが終わらない", |session| {
        !session.autosave_in_flight()
    });
    assert_eq!(
        app.session().autosave_attempts(),
        1,
        "強制の自動保存は始めない"
    );
    // 2 段目
    app.session().shutdown_autosave();

    assert_eq!(app.session().autosave_attempts(), 1);
    assert!(!own.exists(), "このセッションのフォルダは消える");
    assert_eq!(
        snapshot(&original),
        before,
        "元のフォルダのファイルは起動前と同じ"
    );
    assert!(lock_is_free(&original.join("session.lock")));
    assert!(!app.session().recovery_in_progress());
}

#[test]
fn begin_shutdown_stops_the_normal_autosave_from_starting() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.rig.session.begin_shutdown_autosave();
    rig.tick_without_waiting(s(60));

    assert_eq!(rig.rig.session.autosave_attempts(), 0);
    assert!(!rig.rig.session.autosave_in_flight());
    assert_eq!(rig.count(), 0);
}

#[test]
fn a_normal_autosave_starts_at_60_seconds_without_begin_shutdown() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(s(60));

    assert_eq!(rig.rig.session.autosave_attempts(), 1);
    assert_eq!(rig.count(), 1);
}

// ---- 復旧を開くのをやめる: abandon_opening ----

#[test]
fn abandon_opening_keeps_the_folder_of_a_running_recovery() {
    let (base, writer, older, newer) = two_leftovers();
    let before = snapshot(&newer);
    let fs = ScriptFs::new();
    let stopped = fs.stop(FsOp::OpenRead, "sine.wav");
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    let first = app.leftover(0);
    assert_eq!(first, leftover_of(&newer, 2000, None));
    app.recover(&first);
    stopped.wait_arrived();

    app.session().abandon_opening();
    stopped.release();
    let events = app.settle();

    assert_eq!(events, vec![]);
    assert!(newer.exists(), "元のセッションのフォルダは残る");
    assert_eq!(snapshot(&newer), before, "元のフォルダの中身は変わらない");
    assert!(lock_is_free(&newer.join("session.lock")));
    assert!(!app.session().recovery_in_progress());
    assert_eq!(app.session().pending_leftover(), None);
    assert!(lock_is_free(&older.join("session.lock")));
    assert_eq!(app.track_count(), 0);
}

#[test]
fn abandon_opening_keeps_the_folder_of_a_recovery_waiting_to_replace() {
    let (base, writer, older, newer) = two_leftovers();
    let before = snapshot(&newer);
    let mut app = App::start(base, vec![writer]);
    let first = app.leftover(0);
    assert_eq!(first, leftover_of(&newer, 2000, None));
    app.session().hold_replacement(true);
    app.recover(&first);
    app.poll_until("復旧の開くジョブが終わらない", |session| {
        session.has_pending_replacement()
    });

    app.session().abandon_opening();
    app.session().hold_replacement(false);
    let events = app.settle();

    assert_eq!(events, vec![]);
    assert!(newer.exists(), "元のセッションのフォルダは残る");
    assert_eq!(snapshot(&newer), before, "元のフォルダの中身は変わらない");
    assert!(lock_is_free(&newer.join("session.lock")));
    assert!(!app.session().recovery_in_progress());
    assert_eq!(app.session().pending_leftover(), None);
    assert!(lock_is_free(&older.join("session.lock")));
    assert_eq!(app.track_count(), 0);
}

#[test]
fn abandon_opening_leaves_a_replaced_recovery_waiting_for_the_forced_autosave() {
    let WaitingForForced {
        mut app,
        original,
        write_stop,
        ..
    } = waiting_for_the_forced_autosave();
    assert!(app.session().recovery_in_progress(), "前提");
    assert!(original.exists(), "前提");

    app.session().abandon_opening();
    write_stop.release();
    app.settle();

    assert!(
        !original.exists(),
        "強制の自動保存の後に元のフォルダが消える"
    );
    assert_eq!(app.session().autosave_attempts(), 2);
    assert_eq!(app.track_count(), 2);
}

#[test]
fn abandon_opening_leaves_a_replaced_recovery_during_the_forced_write() {
    let (mut app, original, _before, stopped) = forced_write_in_flight(false);
    assert!(app.session().recovery_in_progress(), "前提");
    assert!(original.exists(), "前提");

    app.session().abandon_opening();
    stopped.release();
    app.settle();

    assert!(
        !original.exists(),
        "強制の自動保存の後に元のフォルダが消える"
    );
    assert_eq!(app.session().autosave_attempts(), 1);
}

// ---- A46、終了の途中の扱い ----

#[test]
fn a46_closing_during_the_open_job_keeps_the_original_and_closes_the_locks() {
    let base = TempDir::new("a46");
    let root = base.path().join("autosave");
    let mut writer = Writer::new();
    let older = writer.leftover(&root, "1000-42", 1000, None);
    let newer = writer.leftover(&root, "2000-42", 2000, None);
    let before_older = snapshot(&older);
    let before_newer = snapshot(&newer);
    let fs = ScriptFs::new();
    let stopped = fs.stop(FsOp::OpenRead, "sine.wav");
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    let first = app.leftover(0);
    assert_eq!(first, leftover_of(&newer, 2000, None));
    let own = app.rig.folder();

    let job = app.recover(&first);
    stopped.wait_arrived();
    // ウィンドウを閉じる操作: ジョブを止めて終わるのを待ち、終了処理をする
    app.session().cancel_job(job);
    stopped.release();
    app.session().cancel_all_and_wait();
    app.session().shutdown_autosave();

    assert_eq!(
        snapshot(&newer),
        before_newer,
        "復旧中のフォルダは残り、変わらない"
    );
    assert_eq!(
        snapshot(&older),
        before_older,
        "まだ提案していないフォルダも残る"
    );
    assert!(lock_is_free(&newer.join("session.lock")));
    assert!(lock_is_free(&older.join("session.lock")));
    assert!(!own.exists(), "このセッションのフォルダは残っていない");
    assert!(!app.session().recovery_in_progress());
}

#[test]
fn closing_while_a_proposal_is_shown_keeps_every_folder_and_closes_the_locks() {
    let (base, writer, older, newer) = two_leftovers();
    let before_older = snapshot(&older);
    let before_newer = snapshot(&newer);
    let mut app = App::start(base, vec![writer]);
    let own = app.rig.folder();

    app.session().shutdown_autosave();

    assert_eq!(snapshot(&older), before_older);
    assert_eq!(snapshot(&newer), before_newer);
    assert!(lock_is_free(&older.join("session.lock")));
    assert!(lock_is_free(&newer.join("session.lock")));
    assert!(!own.exists());
}

/// 強制の自動保存の書き込みが止まっている状態 (書き込みの最中) まで進める。
fn forced_write_in_flight(
    fail_the_write: bool,
) -> (App, PathBuf, BTreeMap<String, Vec<u8>>, Arc<StopHandle>) {
    let (base, writer, original, _song) = a8_setup();
    let before = snapshot(&original);
    let fs = ScriptAutosaveFs::new();
    let stopped = fs.stop(Op::WriteFile, "history.bin.tmp");
    if fail_the_write {
        fs.fail(Op::WriteFile, "history.bin.tmp");
    }
    let mut app = App::start_with(base, vec![writer], fs, RigOptions::default());
    let leftover = app.only();
    app.recover(&leftover);
    app.poll_until("強制の自動保存が始まらない", |session| {
        session.autosave_in_flight()
    });
    stopped.wait_arrived();
    (app, original, before, stopped)
}

#[test]
fn closing_during_the_forced_write_removes_the_original_when_it_succeeds() {
    let (mut app, original, _before, stopped) = forced_write_in_flight(false);
    let own = app.rig.folder();

    app.session().cancel_all_and_wait();
    app.session().begin_shutdown_autosave();
    assert!(app.session().autosave_in_flight());
    assert!(
        original.exists(),
        "書き込みが終わるまで、元のフォルダは残っている"
    );
    stopped.release();
    app.poll_until("強制の書き込みが終わらない", |session| {
        !session.autosave_in_flight()
    });
    app.session().shutdown_autosave();

    assert_eq!(app.session().autosave_attempts(), 1);
    assert!(!original.exists(), "成功していれば元のフォルダを消す");
    assert!(!own.exists());
}

#[test]
fn closing_during_the_forced_write_keeps_the_original_when_it_fails() {
    let (mut app, original, before, stopped) = forced_write_in_flight(true);
    let own = app.rig.folder();

    app.session().cancel_all_and_wait();
    app.session().begin_shutdown_autosave();
    stopped.release();
    app.poll_until("強制の書き込みが終わらない", |session| {
        !session.autosave_in_flight()
    });
    app.session().shutdown_autosave();

    assert_eq!(app.session().autosave_attempts(), 1);
    assert_eq!(snapshot(&original), before, "失敗していれば残す");
    assert!(lock_is_free(&original.join("session.lock")));
    assert!(!own.exists());
}

#[test]
fn shutdown_alone_still_waits_for_the_forced_write_and_removes_the_original() {
    let (mut app, original, _before, stopped) = forced_write_in_flight(false);
    let own = app.rig.folder();

    let still_there = std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let still_there = original.exists();
            stopped.release();
            still_there
        });
        app.session().cancel_all_and_wait();
        app.session().shutdown_autosave();
        waiter.join().unwrap()
    });

    assert!(still_there);
    assert!(!original.exists());
    assert!(!own.exists());
}

// ---- 開くジョブの panic ----

#[test]
fn a_panic_in_the_open_job_keeps_the_original_and_is_not_reported_as_broken() {
    let (base, writer, folder, _song) = a8_setup();
    let before = snapshot(&folder);
    // 開くジョブのワーカーが、進捗の通知で panic する
    let (hook, armed) = panicking_hook(false);
    armed.store(true, Ordering::SeqCst);
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            hook: Some(hook),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(
        recovery_events(&events),
        vec![SessionEvent::ProjectOpenFailed {
            path: folder.clone(),
            failure: ProjectOpenFailure::CannotOpen
        }]
    );
    assert_eq!(snapshot(&folder), before, "元のフォルダは残り、変わらない");
    assert!(lock_is_free(&folder.join("session.lock")));
    assert_eq!(app.track_count(), 0);
    assert!(!app.session().recovery_in_progress());
}

// ---- 自分のフォルダを提案しない ----

/// `session.lock` を、開いたままにしない (作って閉じる) 偽のファイル操作。 自分のフォルダの lock を、検査が
/// 開けてしまう状態を作る。
struct ClosedLockFs;

struct NoLock;
impl vox_io::autosave_files::LockHandle for NoLock {}

impl AutosaveFs for ClosedLockFs {
    fn create_lock(
        &self,
        path: &Path,
    ) -> std::io::Result<Box<dyn vox_io::autosave_files::LockHandle>> {
        std::fs::File::create_new(path)?;
        Ok(Box::new(NoLock))
    }
}

#[test]
fn a7_the_own_session_folder_is_not_scanned_even_when_its_lock_can_be_opened() {
    let base = TempDir::new("a7-own-open");
    let root = base.path().join("autosave");
    let mut autosave = AutosaveSession::start(
        root.clone(),
        FakeClock::new(0) as Arc<dyn Clock>,
        Arc::new(ClosedLockFs) as Arc<dyn AutosaveFs>,
        PID,
    );
    let own = root.join(format!("0-{PID}"));
    assert!(
        lock_is_free(&own.join("session.lock")),
        "前提: lock を開ける"
    );

    let found = autosave.scan_leftovers();

    assert_eq!(found, Vec::<LeftoverSession>::new());
    assert!(own.is_dir(), "自分のフォルダは消さない");
    assert!(own.join("session.lock").is_file());
}

// ---- A41: 終了の削除の最中に起動した別のアプリ ----

#[test]
fn a41_another_app_does_not_touch_a_session_folder_that_is_being_deleted() {
    let fs = ScriptAutosaveFs::new();
    let mut app1 = AutosaveRigFor::new(Arc::clone(&fs));
    let folder = app1.rig.folder();
    let root = app1.rig.root.clone();
    // `project.json` を消した直後 (`history.bin` を消そうとするところ) で止める
    let stopped = fs.stop(Op::RemoveFile, "history.bin");

    let (found, lock_was_free, existed) = std::thread::scope(|scope| {
        let second = scope.spawn(|| {
            stopped.wait_arrived();
            let mut next = AutosaveSession::start(
                root.clone(),
                FakeClock::new(1000) as Arc<dyn Clock>,
                Arc::new(RealAutosaveFs) as Arc<dyn AutosaveFs>,
                PID,
            );
            let found = next.scan_leftovers();
            let lock_was_free = lock_is_free(&folder.join("session.lock"));
            let existed = folder.exists();
            stopped.release();
            (found, lock_was_free, existed)
        });
        app1.rig.session().shutdown_autosave();
        second.join().unwrap()
    });

    assert_eq!(found, Vec::<LeftoverSession>::new(), "提案は出ない");
    assert!(!lock_was_free, "アプリ 1 の lock を開けない");
    assert!(existed, "止めている間、フォルダに触らない");
    assert!(!folder.exists(), "再開の後、アプリ 1 のフォルダが消える");
}

/// アプリ 1: 10 秒に音量を変えて 60 秒に自動保存した状態。
struct AutosaveRigFor {
    rig: AutosaveRig,
}

impl AutosaveRigFor {
    fn new(fs: Arc<ScriptAutosaveFs>) -> AutosaveRigFor {
        let mut rig = AutosaveRig::with_fs(fs);
        rig.rig.add_track(&[0.25; 4]);
        rig.set_volume(-3.0);
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        AutosaveRigFor { rig }
    }
}

// ---- 残ったセッションを復旧した後の内容 ----

#[test]
fn the_recovered_autosave_is_readable_as_a_project_in_the_f006_format() {
    let (base, writer, _folder, _song) = a8_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.recover(&leftover);
    app.settle();

    let opened = read_project(&app.rig.folder(), &RealFileOps, &Migrations::default()).unwrap();

    assert_eq!(opened.project.document.tracks().len(), 2);
    assert_eq!(opened.history.expect("編集履歴を読める").versions.len(), 5);
}

#[test]
fn p2_the_forced_autosave_carries_the_version_of_the_session_migrations() {
    let (base, writer, _folder, _song) = a8_setup();
    let options = RigOptions {
        migrations: Some(newer_than_default_migrations()),
        ..RigOptions::default()
    };
    let mut app = App::start_with(base, vec![writer], ScriptAutosaveFs::new(), options);
    let leftover = app.only();

    app.recover(&leftover);
    app.settle();

    // 強制の自動保存が 1 回書かれている (残ったセッションは版 1 で、移行を通ってから書き直される)
    assert_eq!(app.rig.count(), 1);
    let own = app.rig.folder();
    assert_eq!(read_json(&own, "project.json")["schema_version"], 15);
    assert_eq!(
        history_header(&own),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 15, 0, 0, 0]
    );
}

// ---- 開くジョブがスレッドを作れなかった場合・自分でキャンセルを返した場合 (f016 の J4) ----

#[test]
fn j4_a_spawn_failure_of_the_recovery_open_job_keeps_the_original() {
    let capture = Capture::start();
    let (base, writer, folder, _song) = a8_setup();
    let before = snapshot(&folder);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();
    app.session().job_host().fail_next_spawn();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(
        recovery_events(&events),
        vec![SessionEvent::ProjectOpenFailed {
            path: folder.clone(),
            failure: ProjectOpenFailure::CannotOpen
        }]
    );
    assert_eq!(snapshot(&folder), before, "元のフォルダは残り、変わらない");
    assert!(lock_is_free(&folder.join("session.lock")));
    assert_eq!(app.track_count(), 0);
    assert!(!app.session().recovery_in_progress());
    assert_eq!(capture.lines("panic caught").len(), 0);
    assert_eq!(capture.lines("job failed").len(), 1);
}

#[test]
fn a_job_that_returns_cancelled_by_itself_during_recovery_is_only_logged() {
    let capture = Capture::start();
    let (base, writer, folder, _song) = a8_setup();
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            hook: Some(cancelling_hook()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    // 本体は、キャンセルの旗が立っていないのに、進捗の通知を受けてキャンセルの結果を返す
    let events = app.poll_until("開くジョブが終わらない", |session| {
        !session.is_opening()
    });

    assert_eq!(recovery_events(&events), Vec::<SessionEvent>::new());
    assert_eq!(capture.lines("job cancelled").len(), 1);
    assert_eq!(capture.lines("job failed").len(), 0);
    // 元のフォルダは消されていない (`session.lock` を開いたままなので、中身は読まない)
    assert!(folder.join("project.json").is_file());
    assert!(folder.join("history.bin").is_file());
    assert_eq!(app.track_count(), 0);
    // 旗を立てたキャンセルではないので、復旧のキャンセルの扱いはしない (復旧の最中のまま。 今の挙動)
    assert!(app.session().recovery_in_progress());
}

// ---- 解析結果のファイル (f030): A10 の復旧の段、A14 の残ったセッションのフォルダ ----

/// 現在の版の 1 つ目のトラックが参照する解析結果のハッシュ。
fn current_analysis(session: &Session) -> Option<vox_model::AnalysisHash> {
    session.document().tracks()[0]
        .analysis
        .as_ref()
        .map(|analysis| analysis.frames)
}

#[test]
fn f030_a10_recovery_restores_the_analysis_and_the_forced_autosave_writes_it_into_the_own_folder() {
    let base = TempDir::new("f030-recovery");
    let mut writer = Writer::with_analysis();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 残ったセッションの `analysis\` に F と G のファイルがある
    assert_eq!(
        analysis_names(&folder),
        sorted(vec![name_of(F), name_of(G)])
    );
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと復旧する (「編集履歴を読み込めなかった」にならない)
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    // 解析をやり直さずに、現在の版 (G) の解析結果が戻る (解析のジョブはまだない)
    assert_eq!(current_analysis(app.session()), Some(hash_of(G)));
    assert_eq!(
        app.session().analysis_frames(&hash_of(G)).as_deref(),
        Some(&frames_of(G))
    );
    // 自分のフォルダの `analysis\` に、2 つのファイルが書き直されている
    let own = app.rig.folder();
    assert_eq!(analysis_names(&own), sorted(vec![name_of(F), name_of(G)]));
    assert_eq!(
        std::fs::read(own.join("analysis").join(name_of(F))).unwrap(),
        bytes_of(F)
    );
    assert_eq!(
        std::fs::read(own.join("analysis").join(name_of(G))).unwrap(),
        bytes_of(G)
    );
    // その後に、元のフォルダが (`analysis\` ごと) 消える
    assert!(!folder.exists());
    // Undo で、F を参照する版に戻れ、F を引ける
    assert!(app.session().undo());
    assert_eq!(current_analysis(app.session()), Some(hash_of(F)));
    assert_eq!(
        app.session().analysis_frames(&hash_of(F)).as_deref(),
        Some(&frames_of(F))
    );
}

/// 描いたカーブ (区間 1 つと 2 つ) と境界の印を持つ 2 つの音符 (別のフレーズ) の解析結果。 解析結果のファイルは F。
fn curve_analysis() -> vox_model::VocalAnalysis {
    use vox_model::{Cents, CurveOverride, CurveSpan, Phrase, SourceFrame};
    let span = |points: &[(u64, f64)]| {
        CurveSpan::new(
            points
                .iter()
                .map(|&(frame, cents)| (SourceFrame(frame), Cents(cents)))
                .collect(),
        )
        .expect("区間を作れる")
    };
    let example = crate::test_support::example_analysis();
    let mut first = example.phrases[0].notes()[0].clone();
    first.curve_override = Some(
        CurveOverride::new(
            vec![span(&[(4900, 0.0), (5500, -12.5), (9599, 30.0)])],
            first.src,
        )
        .expect("描いたカーブを作れる"),
    );
    first.boundaries_edited = true;
    let mut second = example.phrases[1].notes()[0].clone();
    second.curve_override = Some(
        CurveOverride::new(
            vec![
                span(&[(14500, 5.5), (15000, -5.5)]),
                span(&[(16000, 0.0), (19199, 100.0)]),
            ],
            second.src,
        )
        .expect("描いたカーブを作れる"),
    );
    second.boundaries_edited = true;
    vox_model::VocalAnalysis {
        frames: hash_of(F),
        phrases: vec![
            Arc::new(Phrase::new(vec![first]).expect("音符が 1 つ")),
            Arc::new(Phrase::new(vec![second]).expect("音符が 1 つ")),
        ],
        next_note_id: example.next_note_id,
    }
}

#[test]
fn ns15_recovering_an_autosave_keeps_the_curve_and_the_mark() {
    let base = TempDir::new("ns15-recovery");
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    let (_, id) = rig
        .rig
        .add_file("ns15.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    let document = (**rig.rig.session.document()).clone();
    rig.rig.session.insert_analysis_frames(frames_of(F));
    let document = document
        .with_track_analysis(id, Some(curve_analysis()))
        .expect("トラックがある");
    rig.rig.session.reset_for_test(document);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 自動保存したファイルの版が 13 で、音符が描いたカーブと境界の印を持つ
    assert_eq!(read_json(&folder, "project.json")["schema_version"], 14);
    assert_eq!(
        history_header(&folder),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 14, 0, 0, 0]
    );
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと復旧し、音符の描いたカーブと境界の印が同じ値で戻る
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(
        app.session().document().tracks()[0].analysis,
        Some(curve_analysis())
    );
    // 強制の自動保存が書き直した自分のフォルダにも、同じ値が版 14 の形で書かれている
    let own = app.rig.folder();
    let project = read_json(&own, "project.json");
    assert_eq!(project["schema_version"], 14);
    let phrases = &project["document"]["tracks"][0]["analysis"]["phrases"];
    assert_eq!(
        phrases[0]["notes"][0]["curve_override"],
        json!([[[4900, 0.0], [5500, -12.5], [9599, 30.0]]])
    );
    assert_eq!(phrases[0]["notes"][0]["boundaries_edited"], json!(true));
    assert_eq!(
        phrases[1]["notes"][0]["curve_override"],
        json!([
            [[14500, 5.5], [15000, -5.5]],
            [[16000, 0.0], [19199, 100.0]]
        ])
    );
    assert_eq!(phrases[1]["notes"][0]["boundaries_edited"], json!(true));
}

/// `curve_analysis` の最初の音符に `center.auto` (6950) を加え、補正の保留の印を `held` にした解析結果。
/// 最初の音符は描いたカーブを持つので、印を付けられる (手で直した音符で、`center.manual` を持たない)。
fn held_analysis(held: bool) -> vox_model::VocalAnalysis {
    use vox_model::{Cents, Phrase};
    let mut analysis = curve_analysis();
    let mut note = analysis.phrases[0].notes()[0].clone();
    note.center.auto = Some(Cents(6950.0));
    note.pitch_correction_held = held;
    analysis.phrases[0] = Arc::new(Phrase::new(vec![note]).expect("音符が 1 つ"));
    analysis
}

#[test]
fn p1_recovering_an_autosave_keeps_the_pitch_correction_hold_in_every_history_version() {
    let base = TempDir::new("f080-recovery");
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    let (_, id) = rig
        .rig
        .add_file("f080.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    let document = (**rig.rig.session.document()).clone();
    rig.rig.session.insert_analysis_frames(frames_of(F));
    let with_analysis = |held: bool| {
        document
            .with_track_analysis(id, Some(held_analysis(held)))
            .expect("トラックがある")
    };
    // 版 0 は印なし、版 1 (現在の版) は印あり
    rig.rig.session.reset_for_test(with_analysis(false));
    rig.rig.session.push_version_for_test(with_analysis(true));
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    let expected_history = writer.rig.session().history_parts();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 自動保存したファイルの `project.json` が、印のキーを真で持つ
    let written = read_json(&folder, "project.json");
    assert_eq!(
        written["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]["pitch_correction_held"],
        json!(true)
    );
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと復旧し、現在の版と、Undo で戻る版の印が同じ値で戻る
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(app.session().history_parts(), expected_history);
    assert_eq!(
        app.session().document().tracks()[0].analysis,
        Some(held_analysis(true))
    );
    assert!(app.session().undo());
    assert_eq!(
        app.session().document().tracks()[0].analysis,
        Some(held_analysis(false))
    );
    assert!(app.session().redo());
    assert_eq!(
        app.session().document().tracks()[0].analysis,
        Some(held_analysis(true))
    );
    // 強制の自動保存が書き直した自分のフォルダにも、印が書かれている
    let own = app.rig.folder();
    let project = read_json(&own, "project.json");
    assert_eq!(
        project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]["pitch_correction_held"],
        json!(true)
    );
}

/// `curve_analysis` の最初の音符に、`center.base` (6900) より 1200 セント高い `center.auto` を加えた解析結果。
fn center_auto_analysis() -> vox_model::VocalAnalysis {
    use vox_model::{Cents, Phrase};
    let mut analysis = curve_analysis();
    let mut note = analysis.phrases[0].notes()[0].clone();
    assert_eq!(note.center.base, Cents(6900.0));
    note.center.auto = Some(Cents(8100.0));
    analysis.phrases[0] = Arc::new(Phrase::new(vec![note]).expect("音符が 1 つ"));
    analysis
}

#[test]
fn recovery_restores_key_auto_pitch_and_center_auto() {
    use vox_model::{AutoPitchRecord, Cents, KeyMode, MusicalKey, TrackCorrection};
    let b_minor = MusicalKey::new(11, KeyMode::Minor).expect("B minor");
    let base = TempDir::new("f060-recovery");
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    let (_, id) = rig
        .rig
        .add_file("f060.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    let record = AutoPitchRecord {
        tracks: [(
            id,
            TrackCorrection {
                key: None,
                timing: None,
            },
        )]
        .into(),
        reanalyzed: true,
    };
    let document = (**rig.rig.session.document()).clone();
    rig.rig.session.insert_analysis_frames(frames_of(F));
    let document = document
        .with_track_analysis(id, Some(center_auto_analysis()))
        .expect("トラックがある")
        .with_auto_pitch(Some(record.clone()));
    rig.rig.session.reset_for_test(document);
    // キーを選ぶ (編集履歴に 2 つ目の版ができる)
    assert!(
        rig.rig
            .session
            .apply(Command::SetKey { key: Some(b_minor) })
    );
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    let expected_history = writer.rig.session().history_parts();
    assert_eq!(expected_history.0.len(), 2);
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 自動保存したファイルに、キーと補正の記録と `center.auto` が書かれている
    let project = read_json(&folder, "project.json");
    assert_eq!(project["schema_version"], 14);
    assert_eq!(
        project["document"]["key"],
        json!({ "detected": null, "manual": { "key": { "tonic": 11, "mode": "minor" } } })
    );
    assert_eq!(
        project["document"]["auto_pitch"],
        json!({ "keys": [{ "track": 1, "key": null, "timing": null }], "reanalyzed": true })
    );
    assert_eq!(
        project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0]["center"]["auto"],
        json!(8100.0)
    );
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと復旧し、キー・補正の記録・`center.auto` が同じ値で戻る
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(app.session().document().key(), Some(b_minor));
    assert_eq!(app.session().document().auto_pitch(), Some(&record));
    let analysis = app.session().document().tracks()[0]
        .analysis
        .clone()
        .expect("解析結果がある");
    assert_eq!(
        analysis.phrases[0].notes()[0].center.auto,
        Some(Cents(8100.0))
    );
    assert_eq!(app.session().history_parts(), expected_history);
    // Undo でキーだけが戻る (補正の記録と `center.auto` はそのまま)
    assert!(app.session().undo());
    assert_eq!(app.session().document().key(), None);
    assert_eq!(app.session().document().auto_pitch(), Some(&record));
    // 強制の自動保存が書き直した自分のフォルダにも、同じ値が書かれている
    let own = app.rig.folder();
    let project = read_json(&own, "project.json");
    assert_eq!(project["schema_version"], 14);
    assert_eq!(
        project["document"]["key"],
        json!({ "detected": null, "manual": { "key": { "tonic": 11, "mode": "minor" } } })
    );
}

#[test]
fn a_v4_autosave_session_recovers_with_no_key_and_no_auto_pitch() {
    let base = TempDir::new("f060-recovery-v4");
    let mut writer = Writer::with_analysis();
    let expected_history = writer.rig.session().history_parts();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    downgrade_to_v4(&folder);
    // 前提: 版 4 の形になっている
    let project = read_json(&folder, "project.json");
    assert_eq!(project["schema_version"], json!(4));
    assert!(project["document"].get("key").is_none());
    assert!(project["document"].get("auto_pitch").is_none());
    assert_eq!(&history_header(&folder)[8..], &[4, 0, 0, 0]);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと復旧し、版の数が変わらず、キーなし・補正の記録なし
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(app.session().history_parts(), expected_history);
    assert_eq!(expected_history.0.len(), 2);
    for version in app.session().history_parts().0 {
        assert_eq!(version.key(), None);
        assert_eq!(version.auto_pitch(), None);
    }
    // 強制の自動保存は版 14 で書く
    assert_eq!(
        read_json(&app.rig.folder(), "project.json")["schema_version"],
        json!(14)
    );
}

#[test]
fn f030_a14_a_leftover_session_with_the_analysis_folder_is_proposed_and_discarding_it_deletes_it() {
    let base = TempDir::new("f030-discard");
    let mut writer = Writer::with_analysis();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    assert_eq!(
        analysis_names(&folder),
        sorted(vec![name_of(F), name_of(G)])
    );
    let mut app = App::start(base, vec![writer]);

    // `analysis\` があっても提案される
    let leftover = app.only();
    assert_eq!(leftover, leftover_of(&folder, 1000, None));
    assert!(folder.join("analysis").is_dir());

    app.session().discard_leftover(&leftover);
    app.settle();

    assert!(!folder.exists());
    assert_eq!(app.track_count(), 0);
}

#[test]
fn f030_a14_a_leftover_session_without_project_json_but_with_the_analysis_folder_is_deleted() {
    let base = TempDir::new("f030-no-project");
    let mut writer = Writer::with_analysis();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    std::fs::remove_file(folder.join("project.json")).unwrap();
    assert!(folder.join("analysis").is_dir());

    let app = App::start(base, vec![writer]);

    assert_eq!(app.leftovers, Vec::<LeftoverSession>::new());
    assert!(!folder.exists(), "project.json のないフォルダは消える");
}

#[test]
fn j7_recovery_of_a_session_missing_its_analysis_file_starts_analysis() {
    let base = TempDir::new("f032-recovery");
    let mut writer = Writer::with_analysis();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // f030 の A9 (a) と同じ状態: 現在の版の解析結果のファイルが欠けている
    std::fs::remove_file(folder.join("analysis").join(name_of(G))).unwrap();
    let gate = crate::test_estimator::GatedEstimator::new(crate::Pyin::new());
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            analysis_estimator: Some(gate.clone()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(
        recovery_events(&events),
        vec![recovered(None), SessionEvent::ProjectOpenedWithoutHistory]
    );
    assert!(app.session().document().tracks()[0].analysis.is_none());
    let rows: Vec<_> = app
        .session()
        .jobs()
        .iter()
        .map(|job| (job.kind, job.file_name.clone()))
        .collect();
    assert_eq!(rows, vec![(JobKind::Analyze, "f030".to_string())]);
    gate.release();
    app.poll_until("解析が終わらない", |session| {
        !session.has_running_jobs()
    });
    assert!(app.session().document().tracks()[0].analysis.is_some());
}

// ---- 名前と中身の合わない解析結果のファイル (f033): B8 ----

/// 破棄されるときに、解析の推定器の止めるのをやめる。 解析のジョブが誤って始まって止まったまま、テストの失敗で
/// セッションが捨てられるときに、ワーカーを待って固まるのを避ける。
struct ReleaseOnDrop(Arc<crate::test_estimator::GatedEstimator>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// 版 0 が F、版 1 が G を参照する編集履歴を、`auto_analyze: false` のセッションで自動保存した書き手。 1 回目の自動保存の後に
/// `spec` のファイルの 1 バイトを書き換え、変更を作って 2 回目の自動保存を書く (置き換わっていなければ、ここで失敗する)。
fn writer_that_replaced_a_broken_analysis_file(spec: crate::project_tests::f030::Spec) -> Writer {
    let mut writer = Writer::with_analysis();
    let own = writer.rig.folder();
    corrupt_last_byte(&path_of(&own, spec));
    assert_ne!(
        std::fs::read(path_of(&own, spec)).unwrap(),
        bytes_of(spec),
        "前提: 名前と中身が合わない"
    );
    assert!(writer.rig.session().apply(Command::SetVolume {
        track: TrackId(1),
        db: -3.0
    }));
    writer.rig.tick_at(s(120));
    assert_eq!(writer.rig.count(), 2);
    assert_eq!(
        std::fs::read(path_of(&own, spec)).unwrap(),
        bytes_of(spec),
        "2 回目の自動保存が置き換える"
    );
    writer
}

/// `spec` のファイルを置き換えた自動保存のフォルダから、`auto_analyze: true` とゲートで止めた推定器のセッションで復旧し、
/// 解析のジョブが始まらず、F・G を引け、Undo で前の版に戻ってその版の解析結果を引けることを確かめる。
fn assert_recovery_restores_without_analysis(spec: crate::project_tests::f030::Spec) {
    let base = TempDir::new("f033-recovery");
    let mut writer = writer_that_replaced_a_broken_analysis_file(spec);
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    assert_eq!(
        analysis_names(&folder),
        sorted(vec![name_of(F), name_of(G)])
    );
    let gate = crate::test_estimator::GatedEstimator::new(crate::Pyin::new());
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            analysis_estimator: Some(gate.clone()),
            ..RigOptions::default()
        },
    );
    let _release = ReleaseOnDrop(gate);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと復旧する
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    // 解析のジョブは始まっていない (始まっていれば、ゲートで止まったまま動いている)
    let track = app.session().document().tracks()[0].id;
    assert!(!app.session().analysis_running(track));
    let analyze_rows = app
        .session()
        .jobs()
        .iter()
        .filter(|job| job.kind == JobKind::Analyze)
        .count();
    assert_eq!(analyze_rows, 0);
    // F・G の両方を引ける
    assert_eq!(
        app.session().analysis_frames(&hash_of(F)).as_deref(),
        Some(&frames_of(F))
    );
    assert_eq!(
        app.session().analysis_frames(&hash_of(G)).as_deref(),
        Some(&frames_of(G))
    );
    // Undo で前の版 (音量を変える前の、G を参照する版) に戻る
    assert!(app.session().undo());
    assert_eq!(current_analysis(app.session()), Some(hash_of(G)));
    assert_eq!(
        app.session().analysis_frames(&hash_of(G)).as_deref(),
        Some(&frames_of(G))
    );
    // さらに Undo で、F を参照する版に戻り、F を引ける
    assert!(app.session().undo());
    assert_eq!(current_analysis(app.session()), Some(hash_of(F)));
    assert_eq!(
        app.session().analysis_frames(&hash_of(F)).as_deref(),
        Some(&frames_of(F))
    );
}

#[test]
fn b8_recovery_after_the_autosave_replaced_a_broken_file_of_the_current_version_starts_no_analysis()
{
    assert_recovery_restores_without_analysis(G);
}

#[test]
fn b8_recovery_after_the_autosave_replaced_a_broken_file_of_an_old_version_starts_no_analysis() {
    assert_recovery_restores_without_analysis(F);
}

// ---- ピッチマークのファイル (f046): P11 の後半、復旧の前に加えた組 ----

/// 解析 `spec` の組 (音源は `source`) の、48000 Hz・求め方の版 2 のピッチマーク。
fn pitch_marks_for(
    source: vox_model::SourceHash,
    spec: crate::project_tests::f030::Spec,
    values: &[u64],
) -> vox_model::PitchMarks {
    pitch_marks_for_version(source, spec, 2, values)
}

/// `pitch_marks_for` の、求め方の版も選べる形。
fn pitch_marks_for_version(
    source: vox_model::SourceHash,
    spec: crate::project_tests::f030::Spec,
    method_version: u32,
    values: &[u64],
) -> vox_model::PitchMarks {
    let marks = vox_model::PitchMarks::new(
        source,
        hash_of(spec),
        48000,
        method_version,
        values
            .iter()
            .map(|&value| vox_model::SourceFrame(value))
            .collect(),
    );
    assert!(marks.is_some(), "狭義に増える列");
    marks.unwrap()
}

impl Writer {
    /// `with_analysis` と同じ編集履歴で、F の組と G の組のピッチマークも持つドキュメントを自動保存した書き手。
    /// F の組のマークは `[100, 209, 318]`、G の組のマークは `[7, 8]`。
    fn with_analysis_and_pitch_marks() -> Writer {
        Writer::with_analysis_and_pitch_marks_of_version(2)
    }

    /// `with_analysis_and_pitch_marks` の、F の組のピッチマークの求め方の版を選べる形 (G の組は版 2)。
    fn with_analysis_and_pitch_marks_of_version(f_method_version: u32) -> Writer {
        let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
        load_f_and_g(&mut rig.rig);
        let source = rig.session().document().tracks()[0].source;
        rig.session().insert_pitch_marks(pitch_marks_for_version(
            source,
            F,
            f_method_version,
            &[100, 209, 318],
        ));
        rig.session()
            .insert_pitch_marks(pitch_marks_for(source, G, &[7, 8]));
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        Writer { rig }
    }

    /// 自動保存したドキュメントのトラックの音源。
    fn source(&mut self) -> vox_model::SourceHash {
        self.rig.session().document().tracks()[0].source
    }
}

#[test]
fn f046_p11_recovery_restores_the_pitch_marks_without_a_job_and_the_forced_autosave_writes_them() {
    let base = TempDir::new("f046-recovery");
    let mut writer = Writer::with_analysis_and_pitch_marks();
    let source = writer.source();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 残ったセッションの `project.json` の `pitch_marks` に 2 つ並び、`analysis\` に 4 つのファイルがある
    assert_eq!(
        read_json(&folder, "project.json")["pitch_marks"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(analysis_names(&folder).len(), 4);
    // ピッチマークだけを求めるジョブを自動で始める設定。 始めるべき組がなければ、ジョブは 1 つも始まらない
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    // 現在の版 (G) の組も、Undo で戻る版 (F) の組も引ける。 ピッチマークだけを求めるジョブは始まらない
    let found_g = app.session().pitch_marks(&source, &hash_of(G));
    assert!(found_g.is_some());
    assert_eq!(*found_g.unwrap().0, pitch_marks_for(source, G, &[7, 8]));
    let found_f = app.session().pitch_marks(&source, &hash_of(F));
    assert!(found_f.is_some());
    assert_eq!(
        *found_f.unwrap().0,
        pitch_marks_for(source, F, &[100, 209, 318])
    );
    assert_eq!(
        app.session()
            .started_job_count_for_test(JobKind::PitchMarks),
        0
    );
    assert!(app.session().jobs().is_empty());
    // 自分のフォルダにも書き直されている
    let own = app.rig.folder();
    assert_eq!(analysis_names(&own).len(), 4);
    assert_eq!(
        read_json(&own, "project.json")["pitch_marks"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert!(!folder.exists(), "元のフォルダは消える");
}

/// F の組のピッチマークを求め直すジョブが、一定の音 (0.25 を 48000 フレーム) から求める列。 F は 440 Hz (周期 109、
/// 探索幅 ±27) で、一定の音はどの候補も相関が 1.0 になり同じ値は先頭を採るため、間隔は 109 − 27 = 82 で、
/// 区間 (フレーム 0 だけが有声、ホップ 480) の終わり 480 より前の 6 つ。 `pitch_marks_tests.rs` の `JOB_MARKS_F` と同じ値。
const RECOMPUTED_MARKS_F: [u64; 6] = [0, 82, 164, 246, 328, 410];

#[test]
fn m7_recovering_from_an_autosave_folder_recomputes_a_method_version_1_file() {
    let base = TempDir::new("f066-recovery-v1");
    let mut writer = Writer::with_analysis_and_pitch_marks_of_version(1);
    let source = writer.source();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 残ったセッションの `analysis\` に、F の組の版 1 のファイル (ヘッダーのオフセット 16 の u32 が 1) がある
    assert_eq!(
        read_json(&folder, "project.json")["pitch_marks"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    let versions: Vec<[u8; 4]> = {
        let mut versions = Vec::new();
        for name in analysis_names(&folder) {
            let bytes = std::fs::read(folder.join("analysis").join(&name)).unwrap();
            if bytes.starts_with(b"VOXPMRK1") {
                versions.push(bytes[16..20].try_into().unwrap());
            }
        }
        versions.sort();
        versions
    };
    assert_eq!(versions, vec![1u32.to_le_bytes(), 2u32.to_le_bytes()]);
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    // F の組のジョブが 1 つだけ始まる (G の組は版 2 なので求め直さない)
    assert_eq!(
        app.session()
            .started_job_count_for_test(JobKind::PitchMarks),
        1
    );
    wait_idle(app.session());
    let found_f = app.session().pitch_marks(&source, &hash_of(F));
    assert!(found_f.is_some(), "求め直した F の組を引ける");
    let (marks_f, _) = found_f.unwrap();
    assert_eq!(marks_f.method_version(), 2);
    let values: Vec<u64> = marks_f.marks().iter().map(|mark| mark.0).collect();
    assert_eq!(values, RECOMPUTED_MARKS_F);
    let found_g = app.session().pitch_marks(&source, &hash_of(G));
    assert!(found_g.is_some());
    assert_eq!(*found_g.unwrap().0, pitch_marks_for(source, G, &[7, 8]));
    assert_eq!(
        app.session()
            .started_job_count_for_test(JobKind::PitchMarks),
        1,
        "G の組は求め直さない"
    );
    assert!(app.session().jobs().is_empty());
}

#[test]
fn f046_a_pair_inserted_before_a_recovery_cannot_be_looked_up_after_it() {
    let base = TempDir::new("f046-recovery-replaces");
    let mut writer = Writer::with_analysis();
    let source = writer.source();
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let mut app = App::start(base, vec![writer]);
    // 復旧の前に、復旧するドキュメントが参照する組のピッチマークを加える (復旧元のプロジェクトにはない)
    app.session()
        .insert_pitch_marks(pitch_marks_for(source, G, &[7, 8]));
    assert!(app.session().pitch_marks(&source, &hash_of(G)).is_some());
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert_eq!(current_analysis(app.session()), Some(hash_of(G)));
    assert!(app.session().pitch_marks(&source, &hash_of(G)).is_none());
}

#[test]
fn f046_p9_recovering_a_v2_autosave_session_starts_one_pitch_mark_job_per_pair() {
    let base = TempDir::new("f046-recovery-v2");
    let mut writer = Writer::with_analysis();
    let source = writer.source();
    let expected_history = writer.rig.session().history_parts();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // round 1 のアプリが残した版 2 のセッションにする (ピッチマークの並びもファイルもない)
    downgrade_to_v2(&folder);
    let project = read_json(&folder, "project.json");
    assert_eq!(project["schema_version"], json!(2));
    assert!(project.get("pitch_marks").is_none());
    assert_eq!(&history_header(&folder)[8..], &[2, 0, 0, 0]);
    assert_eq!(
        analysis_names(&folder),
        sorted(vec![name_of(F), name_of(G)])
    );
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 版 3 に移行して開け、編集履歴ごと復旧する。 組 (F、G) ごとに 1 つのジョブが始まる
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(
        app.session()
            .started_job_count_for_test(JobKind::PitchMarks),
        2
    );
    assert_eq!(app.session().history_parts(), expected_history);
    assert!(app.session().is_dirty(), "復旧した後は未保存の変更あり");

    let events = crate::test_support::wait_idle(app.session());

    // 完了しても、画面に出る出来事はなく、版・Undo の段・「未保存の変更あり」は変わらない
    assert_eq!(events, Vec::<SessionEvent>::new());
    let found_f = app.session().pitch_marks(&source, &hash_of(F));
    assert!(found_f.is_some());
    assert_eq!(
        found_f
            .unwrap()
            .0
            .marks()
            .iter()
            .map(|mark| mark.0)
            .collect::<Vec<u64>>(),
        vec![0, 82, 164, 246, 328, 410]
    );
    let found_g = app.session().pitch_marks(&source, &hash_of(G));
    assert!(found_g.is_some());
    assert_eq!(
        found_g
            .unwrap()
            .0
            .marks()
            .iter()
            .map(|mark| mark.0)
            .collect::<Vec<u64>>(),
        vec![0, 78, 156, 234, 312, 390]
    );
    assert_eq!(app.session().history_parts(), expected_history);
    assert!(app.session().can_undo());
    assert!(app.session().is_dirty());
    assert_eq!(
        app.session()
            .started_job_count_for_test(JobKind::PitchMarks),
        2
    );
    // 自動保存は版 14 で書く
    assert_eq!(
        read_json(&app.rig.folder(), "project.json")["schema_version"],
        json!(14)
    );
}

// ---- f067: 揺れとドリフトの倍率の解析値 (`base`) を読み込みで 1.0 にそろえる ----

#[test]
fn b6_recovering_from_an_autosave_session_normalizes_scale_bases() {
    use crate::project_tests::f067::{assert_unit_bases, set_non_unit_scale_bases};

    let base = TempDir::new("f067-recovery");
    let mut writer = Writer::with_analysis();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    set_non_unit_scale_bases(&folder);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    // 編集履歴ごと復旧する (「編集履歴を読み込めなかった」にならない)
    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(current_analysis(app.session()), Some(hash_of(G)));
    assert_unit_bases(app.session().document(), "復旧した現在の版 (G)");
    // Undo で戻る版 (F) も 1.0
    assert!(app.session().undo());
    assert_eq!(current_analysis(app.session()), Some(hash_of(F)));
    assert_unit_bases(app.session().document(), "Undo で戻った版 (F)");
    // 復旧の強制の自動保存が自分のフォルダに書くファイルも 1.0 で書かれる
    let own = app.rig.folder();
    let project = read_json(&own, "project.json");
    for phrase in project["document"]["tracks"][0]["analysis"]["phrases"]
        .as_array()
        .expect("phrases は配列")
    {
        for note in phrase["notes"].as_array().expect("notes は配列") {
            assert_eq!(note["modulation_scale"]["base"], json!(1.0));
            assert_eq!(note["drift_scale"]["base"], json!(1.0));
        }
    }
}

// ---- f096: 版 6 の自動保存の復旧は、音符の時刻から開始位置補正を引く ----
// 期待値は feature doc (f096) の T12 の literal。 自動保存したフォルダを版 6 の形にしてから復旧する。

/// 今の版の形で保存したフォルダ `dir` の `project.json` と `history.bin` の JSON を、版 7 の形にする (版の番号は
/// 変えない)。 版 5〜版 7 からの移行は版 8 の項目を上書きするとは限らないので、版 10 の形のままでは版 5〜版 7 のファイルに
/// ならない。
pub(crate) fn reshape_to_v7(dir: &Path) {
    let strip_track = |track: &mut Value| {
        let track = track.as_object_mut().unwrap();
        assert!(track.remove("offset_by_hand").is_some());
        assert!(track.remove("key").is_some());
    };
    let reshape_version = |version: &mut Value| {
        let manual = version["key"]["manual"].clone();
        version["key"] = if manual.is_null() {
            Value::Null
        } else {
            manual["key"].clone()
        };
        let version = version.as_object_mut().unwrap();
        assert!(version.remove("tempo").is_some());
        assert!(version.remove("analyzed_karaoke").is_some());
        if let Some(record) = version["auto_pitch"].as_object_mut() {
            let keys = record.remove("keys").unwrap();
            let key = keys
                .get(0)
                .map_or(Value::Null, |entry| entry["key"].clone());
            record.insert("key".to_string(), key);
        }
    };
    rewrite_json(dir, "project.json", |project| {
        assert!(
            project
                .as_object_mut()
                .unwrap()
                .remove("vocal_alignments")
                .is_some()
        );
        reshape_version(&mut project["document"]);
        for track in project["document"]["tracks"].as_array_mut().unwrap() {
            strip_track(track);
        }
    });
    rewrite_json(dir, "history.bin", |history| {
        history["tracks"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .for_each(strip_track);
        history["versions"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .for_each(reshape_version);
    });
}

/// 自動保存したフォルダ `dir` の `project.json` と `history.bin` を版 6 の形にする (版 7 の形にして、`schema_version`
/// とヘッダーの版を 6 にする)。 版 6 と版 7 の JSON の形は同じで、違いは音符の時刻の意味だけ (版 6 は開始位置補正を
/// 足した値)。
fn downgrade_to_v6(dir: &Path) {
    reshape_to_v7(dir);
    rewrite_json(dir, "project.json", |project| {
        project["schema_version"] = json!(6);
    });
    let path = dir.join("history.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[8..12].copy_from_slice(&6u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
}

/// `curve_analysis` の元になる `example_analysis` の 2 つの音符 (別のフレーズ) の `timing` を、`timing.base.start` が
/// `first`、`second_base`、`timing.manual.start` が `second_manual` に差し替えた解析結果。 解析結果のファイルは F。
fn example_analysis_with_starts(
    first: i64,
    second_base: i64,
    second_manual: i64,
) -> vox_model::VocalAnalysis {
    use vox_model::{FrameCount, OutputSpan, Phrase, TrackFrame};
    let example = crate::test_support::example_analysis();
    let mut one = example.phrases[0].notes()[0].clone();
    one.timing.base = OutputSpan {
        start: TrackFrame(first),
        len: FrameCount(4800),
    };
    let mut two = example.phrases[1].notes()[0].clone();
    two.timing.base = OutputSpan {
        start: TrackFrame(second_base),
        len: FrameCount(4800),
    };
    two.timing.manual = Some(OutputSpan {
        start: TrackFrame(second_manual),
        len: FrameCount(5000),
    });
    vox_model::VocalAnalysis {
        frames: hash_of(F),
        phrases: vec![
            Arc::new(Phrase::new(vec![one]).expect("音符が 1 つ")),
            Arc::new(Phrase::new(vec![two]).expect("音符が 1 つ")),
        ],
        next_note_id: example.next_note_id,
    }
}

/// 開始位置補正が 0 → 1000 → -300 の 3 つの版 (どの版の音符も、ファイルの値は 4800・14400・14000) を自動保存し、
/// 版 6 の形にした残ったセッション 1 つで起動する前の用意。 `(一時フォルダ, 書き手, 残ったセッションのフォルダ)`。
fn f096_v6_setup() -> (TempDir, Writer, PathBuf) {
    use vox_model::{FrameOffset, Track};
    let base = TempDir::new("f096-recovery");
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    let (_, id) = rig
        .rig
        .add_file("f096.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    let document = (**rig.rig.session.document()).clone();
    rig.rig.session.insert_analysis_frames(frames_of(F));
    let with_offset = |offset: i64| {
        let track = Track {
            offset: FrameOffset(offset),
            ..(*document.tracks()[0]).clone()
        };
        document
            .with_track_replaced(track)
            .expect("トラックがある")
            .with_track_analysis(id, Some(example_analysis_with_starts(4800, 14400, 14000)))
            .expect("トラックがある")
    };
    rig.rig.session.reset_for_test(with_offset(0));
    rig.rig.session.push_version_for_test(with_offset(1000));
    rig.rig.session.push_version_for_test(with_offset(-300));
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    downgrade_to_v6(&folder);
    // 前提: 版 6 のファイルで、ファイルの音符の時刻は元の値のまま
    let project = read_json(&folder, "project.json");
    assert_eq!(project["schema_version"], 6);
    assert_eq!(
        history_header(&folder),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 6, 0, 0, 0]
    );
    let notes = &project["document"]["tracks"][0]["analysis"]["phrases"];
    assert_eq!(notes[0]["notes"][0]["timing"]["base"]["start"], 4800);
    assert_eq!(project["document"]["tracks"][0]["offset"], -300);
    (base, writer, folder)
}

/// 復旧した編集履歴の版 `index` の、開始位置補正と、解析結果の最初の音符と 2 番目の音符の
/// `timing.base.start`・`timing.manual.start`。
fn f096_timing_of(session: &mut Session, index: usize) -> (i64, i64, i64, Option<i64>) {
    let versions = session.history_parts().0;
    let track = &versions[index].tracks()[0];
    let analysis = track.analysis.as_ref().expect("解析結果がある");
    let first = &analysis.phrases[0].notes()[0];
    let second = &analysis.phrases[1].notes()[0];
    (
        track.offset.0,
        first.timing.base.start.0,
        second.timing.base.start.0,
        second.timing.manual.map(|manual| manual.start.0),
    )
}

#[test]
fn f096_t12_recovering_a_v6_autosave_subtracts_the_offset_of_each_history_version() {
    let (base, writer, _folder) = f096_v6_setup();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(app.session().history_parts().0.len(), 3);
    assert_eq!(app.session().history_parts().1, 2);
    // (開始位置補正, 音符 1 の base.start, 音符 2 の base.start, 音符 2 の manual.start)
    assert_eq!(
        f096_timing_of(app.session(), 0),
        (0, 4800, 14400, Some(14000))
    );
    assert_eq!(
        f096_timing_of(app.session(), 1),
        (1000, 3800, 13400, Some(13000))
    );
    assert_eq!(
        f096_timing_of(app.session(), 2),
        (-300, 5100, 14700, Some(14300))
    );
    assert_eq!(
        app.session().document().tracks()[0].analysis,
        Some(example_analysis_with_starts(5100, 14700, 14300))
    );
    // 強制の自動保存が書き直した自分のフォルダは、版 14 で、読み替えた値を書く
    let own = app.rig.folder();
    let project = read_json(&own, "project.json");
    assert_eq!(project["schema_version"], 14);
    let phrases = &project["document"]["tracks"][0]["analysis"]["phrases"];
    assert_eq!(phrases[0]["notes"][0]["timing"]["base"]["start"], 5100);
    assert_eq!(phrases[1]["notes"][0]["timing"]["base"]["start"], 14700);
    assert_eq!(phrases[1]["notes"][0]["timing"]["manual"]["start"], 14300);
}

#[test]
fn f096_t12_recovering_a_v6_autosave_leaves_the_original_files_byte_for_byte() {
    let (base, writer, folder) = f096_v6_setup();
    // 強制の自動保存が失敗すると、元のフォルダは消えずに残る (A8b)。 復旧自体は成功する
    let fs = ScriptAutosaveFs::new();
    fs.fail(Op::WriteFile, "");
    let before = snapshot(&folder);
    let mut app = App::start_with(base, vec![writer], fs, RigOptions::default());
    let leftover = app.only();

    app.recover(&leftover);
    app.settle();

    assert!(folder.exists(), "元のセッションのフォルダは残る");
    assert_eq!(snapshot(&folder), before, "元のフォルダは変わらない");
    assert_eq!(
        f096_timing_of(app.session(), 2),
        (-300, 5100, 14700, Some(14300))
    );
}

// ---- f124: 自動保存と復旧の往復 ----

/// 版 8 の新しい項目のすべてに既定でない値を置いた版。 1 つ目のトラックをカラオケに、2 つ目を手の印と独自のキーを持つ
/// 歌ってみたボーカルにする。
fn f124_document(base: &vox_model::Document) -> vox_model::Document {
    use vox_model::{
        AutoPitchRecord, Estimated, FrameOffset, KeyChoice, KeyMode, MusicalKey, Seconds, SongKey,
        SongTempo, TempoOrigin, TempoSection, TempoSections, TimeSignature, Track, TrackCorrection,
        TrackKey,
    };
    let key = |tonic, mode| MusicalKey::new(tonic, mode).expect("キー");
    let section = |start: Option<f64>, bpm, bar_start, on_detected_beats| TempoSection {
        start: start.map(Seconds),
        bpm,
        bar_start: Seconds(bar_start),
        on_detected_beats,
    };
    let sections = |list| TempoSections::new(list).expect("区切り");
    let karaoke = Track {
        role: TrackRole::Karaoke,
        offset: FrameOffset(2),
        ..(*base.tracks()[0]).clone()
    };
    let vocal = Track {
        offset_by_hand: true,
        follows_original: false,
        key: TrackKey::Own(KeyChoice::NoKey),
        ..(*base.tracks()[1]).clone()
    };
    let vocal_id = vocal.id;
    vox_model::Document::from_parts(
        vec![Arc::new(karaoke), Arc::new(vocal)],
        base.next_track_id(),
    )
    .with_song_key(SongKey {
        detected: Some([
            key(4, KeyMode::Major),
            key(1, KeyMode::Minor),
            key(11, KeyMode::Major),
        ]),
        manual: Some(KeyChoice::Key(key(9, KeyMode::Minor))),
    })
    .with_tempo(SongTempo {
        origin: TempoOrigin::Track(base.tracks()[0].id),
        layers: Estimated {
            detected: Some(sections(vec![
                section(None, 113.98765432109876, 0.5, true),
                section(Some(10.0), 90.5, 10.25, false),
            ])),
            manual: Some(sections(vec![section(None, 228.0, -0.25, false)])),
        },
        time_signature: TimeSignature::SixEight,
    })
    .with_analyzed_karaoke(Some(base.tracks()[0].id))
    .with_auto_pitch(Some(AutoPitchRecord {
        tracks: [(
            vocal_id,
            TrackCorrection {
                key: Some(key(7, KeyMode::Major)),
                timing: None,
            },
        )]
        .into(),
        reanalyzed: true,
    }))
}

#[test]
fn m12_recovery_restores_every_tempo_key_and_hand_mark_value() {
    let base = TempDir::new("f124-recovery");
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    rig.rig.add_file("karaoke.wav", &l1_wav());
    rig.rig.add_file("vocal.wav", &l1_wav());
    let document = f124_document(rig.rig.session.document());
    rig.rig.session.reset_for_test(document.clone());
    // 2 つ目の版は、曲のキーが手で選んだ「キーなし」
    rig.rig
        .session
        .push_version_for_test(document.with_key(None));
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    let expected_history = writer.rig.session().history_parts();
    assert_eq!(expected_history.0.len(), 2);
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 自動保存したファイルに値が書かれている
    let project = read_json(&folder, "project.json");
    assert_eq!(
        project["document"]["tempo"]["detected"][0]["bpm"],
        json!(113.98765432109876)
    );
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(app.session().history_parts(), expected_history);
    assert_eq!(*app.session().document(), expected_history.0[1]);
    assert!(app.session().undo());
    assert_eq!(*app.session().document(), Arc::new(document));
}

// ---- f233: 組の開始位置、連動、曲の時間の対応、試した結果の、自動保存と復旧の往復 ----

#[test]
fn t11_recovery_restores_the_song_results_the_offsets_and_the_maps() {
    let base = TempDir::new("song-recovery");
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    let (before, after, records) = song_project(&mut rig.rig);
    rig.rig.session.reset_for_test(before.clone());
    rig.rig.session.push_version_for_test(after.clone());
    for record in &records {
        rig.rig.session.set_song_alignment(record.clone());
    }
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 自動保存したファイルに、版にある 2 曲の結果が書かれている
    let written = |dir: &Path| {
        read_json(dir, "project.json")["song_alignments"]
            .as_array()
            .map(Vec::len)
    };
    assert_eq!(written(&folder), Some(2));
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    let stored = [Some(records[0].clone()), Some(records[1].clone()), None];
    assert_eq!(**app.session().document(), after);
    assert_eq!(song_results(app.session(), &records), stored);
    // 復旧の強制の自動保存にも書く
    assert_eq!(written(&app.rig.folder()), Some(2));
    assert!(app.session().undo());
    assert_eq!(**app.session().document(), before);
    assert_eq!(song_results(app.session(), &records), stored);
}

// ---- f137: 自動の値とタイミングの記録の、自動保存と復旧の往復 ----

#[test]
fn n12_recovery_restores_quantizes_and_timing_records() {
    use vox_model::{
        AutoPitchRecord, BeatResolution, FrameCount, OutputSpan, Phrase, Seconds, TempoSection,
        TempoSections, TimingRecord, TrackCorrection, TrackFrame,
    };
    let base = TempDir::new("f137-recovery");
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    let (_, id) = rig
        .rig
        .add_file("f137.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    rig.rig.session.insert_analysis_frames(frames_of(F));
    let mut analysis = example_analysis_with_starts(4800, 14400, 14000);
    let mut note = analysis.phrases[0].notes()[0].clone();
    note.timing.quantize = Some(OutputSpan {
        start: TrackFrame(5000),
        len: FrameCount(4000),
    });
    analysis.phrases[0] = Arc::new(Phrase::new(vec![note]).expect("音符が 1 つ"));
    let section = TempoSection {
        start: None,
        bpm: 113.98765432109876,
        bar_start: Seconds(-0.25),
        on_detected_beats: false,
    };
    let timing = TimingRecord::new(
        TempoSections::new(vec![section]).expect("区切り"),
        BeatResolution::EighthTriplet,
    );
    let document = rig
        .rig
        .session
        .document()
        .with_track_analysis(id, Some(analysis))
        .expect("トラックがある")
        .with_auto_pitch(Some(AutoPitchRecord {
            tracks: [(
                id,
                TrackCorrection {
                    key: None,
                    timing: Some(timing),
                },
            )]
            .into(),
            reanalyzed: false,
        }));
    rig.rig.session.reset_for_test(document.clone());
    rig.rig
        .session
        .push_version_for_test(document.with_auto_pitch(None));
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    let expected_history = writer.rig.session().history_parts();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    // 前提: 自動保存は版 14 で書く
    assert_eq!(read_json(&folder, "project.json")["schema_version"], 14);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(app.session().history_parts(), expected_history);
    assert!(app.session().undo());
    assert_eq!(*app.session().document(), Arc::new(document));
}

// ---- f135: 歌い出しを試した結果 (R13) ----

#[test]
fn vocal_alignment_results_survive_autosave_and_recovery() {
    let base = TempDir::new("alignment-recovery");
    let mut rig = AutosaveRig::new();
    let (_, id) = rig.rig.add_file("vocal.wav", &l1_wav());
    let result = crate::VocalAlignment {
        track: id,
        source: rig.session().document().tracks()[0].source,
        karaoke: TrackId(9),
        karaoke_source: crate::SourceHash([9; 32]),
        original: crate::Seconds(0.5),
        outcome: crate::AlignmentOutcome::Found {
            best: crate::Seconds(-0.25),
            others: vec![crate::Seconds(0.1)],
        },
    };
    rig.session().set_vocal_alignment(result.clone());
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer { rig };
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    app.settle();

    assert_eq!(
        app.session().stored_vocal_alignment(id, result.source),
        Some(&result)
    );
    // 復旧した後の強制の自動保存にも残る
    assert_eq!(
        app.rig.read_project().project.vocal_alignments,
        vec![result]
    );
}

// ---- f222: 版 9 の自動保存と、分離した音源の印 ----

/// オリジナル音源とオリジナルボーカルを、ミュート OFF で、音量と開始位置を変えて自動保存した書き手。
fn writer_with_unmuted_originals() -> Writer {
    let mut rig = AutosaveRig::new();
    for (name, role, sample) in [
        ("mix.wav", TrackRole::OriginalMix, 0.5),
        ("vocal.wav", TrackRole::OriginalVocal, 0.25),
    ] {
        let path = rig.rig.tmp.write(name, &wav_f32(1, 48000, &[sample; 4]));
        load_and_wait(rig.session(), role, &path);
    }
    // 2 本の開始位置を別々の値にするので、ボーカルの連動を外す (オンのままだと、組として一緒に動く)
    assert!(rig.session().apply(Command::SetFollowsOriginal {
        track: TrackId(2),
        on: false
    }));
    for (id, db, offset) in [(1, -3.0, 1200), (2, -6.0, -2400)] {
        let track = TrackId(id);
        // オリジナルはミュートして加わるので外す
        assert!(rig.session().apply(Command::SetMute { track, on: false }));
        assert!(rig.session().apply(Command::SetVolume { track, db }));
        assert!(rig.session().apply(Command::SetOffset {
            track,
            samples: FrameOffset(offset)
        }));
    }
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    Writer { rig }
}

/// (役割、ミュート、音量、開始位置)。
fn track_settings(session: &Session) -> Vec<(TrackRole, bool, f64, i64)> {
    session
        .document()
        .tracks()
        .iter()
        .map(|track| (track.role, track.mute, track.volume_db, track.offset.0))
        .collect()
}

/// 今の版で自動保存したフォルダを版 9 の本当の形にする (`sources[]` から `generated` の鍵、ドキュメントの版から
/// `transpose_semitones` の鍵を除き、版の番号を 9 にする)。
pub(crate) fn downgrade_to_v9(dir: &Path) {
    rewrite_json(dir, "history.bin", |history| {
        for version in history["versions"].as_array_mut().unwrap() {
            let version = version.as_object_mut().unwrap();
            assert!(version.remove("transpose_semitones").is_some());
        }
    });
    rewrite_json(dir, "project.json", |project| {
        project["schema_version"] = json!(9);
        let document = project["document"].as_object_mut().unwrap();
        assert!(document.remove("transpose_semitones").is_some());
        for source in project["sources"].as_array_mut().unwrap() {
            assert!(
                source
                    .as_object_mut()
                    .unwrap()
                    .remove("generated")
                    .is_some()
            );
        }
    });
    let path = dir.join("history.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[8..12].copy_from_slice(&9u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
}

#[test]
fn a_v9_autosave_without_generated_marks_recovers_with_the_originals_still_unmuted() {
    let base = TempDir::new("recovery-v9-originals");
    let mut writer = writer_with_unmuted_originals();
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    downgrade_to_v9(&folder);
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert!(!app.session().opened_without_history());
    assert_eq!(
        track_settings(app.session()),
        vec![
            (TrackRole::OriginalMix, false, -3.0, 1200),
            (TrackRole::OriginalVocal, false, -6.0, -2400),
        ]
    );
    // 強制の自動保存は版 14 で書き、印のない音源は `null` にする
    let project = read_json(&app.rig.folder(), "project.json");
    assert_eq!(project["schema_version"], json!(14));
    assert_eq!(project["sources"][0]["generated"], Value::Null);
    assert_eq!(project["sources"][1]["generated"], Value::Null);
    // 「元に戻す」も使える (最後の操作は 2 本目の開始位置)
    assert!(app.session().undo());
    assert_eq!(
        track_settings(app.session())[1],
        (TrackRole::OriginalVocal, false, -6.0, 0)
    );
}

#[test]
fn a_generated_mark_survives_the_recovery_of_an_autosave() {
    let base = TempDir::new("recovery-mark");
    let mut writer = writer_with_unmuted_originals();
    let hash = writer.rig.session().document().tracks()[1].source;
    let folder = writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    write_generated_mark(&folder, &hash);
    // 印のある音源は `sources\` から読む。 中身は `writer_with_unmuted_originals` の `vocal.wav`
    let sources = folder.join("sources");
    std::fs::create_dir_all(&sources).unwrap();
    let vocal = wav_f32(1, 48000, &[0.25; 4]);
    std::fs::write(sources.join(format!("{hash}.wav")), vocal).unwrap();
    let mut app = App::start(base, vec![writer]);
    let leftover = app.only();

    app.recover(&leftover);
    app.settle();

    assert_eq!(app.session().registry().missing(&hash), None);
    // 強制の自動保存は、中に置く音源のパスを相対で書く
    assert_eq!(
        read_json(&app.rig.folder(), "project.json")["sources"][1]["path"],
        json!(format!("sources\\{hash}.wav"))
    );
    assert_eq!(
        registered_generated_mark(&app.rig.rig, &hash),
        Some(generated_mark())
    );
    assert_eq!(
        saved_generated_mark(&app.rig.folder(), &hash),
        generated_mark_json()
    );
}
