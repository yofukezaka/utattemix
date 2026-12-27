//! `recent_projects` のテスト。 ID は feature doc f150 の `## テスト` (P2、P3、P8〜P11)。
//! 期待値は literal で書く。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;

use crate::recent_projects::*;
use crate::settings_store::{RealSettingsFs, SettingsFs};
use crate::test_support::{FakeSettingsFs, TempDir};

fn path(name: &str) -> PathBuf {
    PathBuf::from(format!("C:\\proj\\{name}.voxproj"))
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(|name| path(name)).collect()
}

fn real() -> RealSettingsFs {
    RealSettingsFs
}

fn list_of(names: &[&str]) -> RecentProjects {
    let mut list = RecentProjects::default();
    for name in names {
        list.add(&path(name));
    }
    list
}

/// `recent_projects.json` を JSON として読む。
fn read_json(dir: &Path) -> serde_json::Value {
    let bytes = std::fs::read(dir.join(RECENT_PROJECTS_FILE)).expect("recent_projects.json がある");
    serde_json::from_slice(&bytes).expect("recent_projects.json は JSON")
}

/// 設定フォルダに書いてあるファイルから読んだ一覧。
fn stored_entries(dir: &Path) -> Vec<PathBuf> {
    read_recent_projects(dir, &real()).entries().to_vec()
}

/// フォルダの `.tmp` で終わるファイル名。
fn tmp_files(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect()
}

fn writer_for(dir: &Path, fs: &Arc<FakeSettingsFs>) -> RecentProjectsWriter {
    RecentProjectsWriter::new(
        dir.to_path_buf(),
        Arc::clone(fs) as Arc<dyn SettingsFs>,
        RecentProjects::default(),
    )
}

/// 次の結果を、書けた一覧として取り出す。
fn next_list(writer: &RecentProjectsWriter) -> RecentProjects {
    let result = writer.try_recv_result();
    assert!(result.is_some(), "結果がまだない");
    let list = result.unwrap();
    assert!(list.is_ok(), "書けなかった");
    list.unwrap_or_default()
}

// ---- 一覧のモデル ----

#[test]
fn add_puts_the_newest_first() {
    let list = list_of(&["a", "b", "c"]);
    assert_eq!(list.entries(), paths(&["c", "b", "a"]));
    assert!(list.writable());
}

#[test]
fn the_eleventh_drops_the_oldest() {
    let mut list = list_of(&["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
    assert_eq!(
        list.entries(),
        paths(&["10", "9", "8", "7", "6", "5", "4", "3", "2", "1"])
    );

    list.add(&path("11"));
    assert_eq!(
        list.entries(),
        paths(&["11", "10", "9", "8", "7", "6", "5", "4", "3", "2"])
    );
}

#[test]
fn adding_again_moves_to_the_front_and_keeps_the_new_path() {
    let mut list = RecentProjects::default();
    list.add(Path::new("C:\\X\\Song.voxproj"));
    list.add(Path::new("C:\\Y\\b.voxproj"));
    list.add(Path::new("c:\\x\\song.voxproj"));

    assert_eq!(
        list.entries(),
        [
            PathBuf::from("c:\\x\\song.voxproj"),
            PathBuf::from("C:\\Y\\b.voxproj")
        ]
    );
}

#[test]
fn remove_and_clear() {
    let mut list = list_of(&["a", "b", "c"]);
    list.remove(&path("b"));
    assert_eq!(list.entries(), paths(&["c", "a"]));

    // 一覧にないものを消しても何も起きない
    list.remove(&path("z"));
    assert_eq!(list.entries(), paths(&["c", "a"]));

    list.clear();
    assert_eq!(list.entries().len(), 0);
}

#[test]
fn an_operation_applies_to_the_list() {
    let mut list = RecentProjects::default();
    RecentOp::Add(path("a")).apply(&mut list);
    RecentOp::Add(path("b")).apply(&mut list);
    assert_eq!(list.entries(), paths(&["b", "a"]));
    RecentOp::Remove(path("b")).apply(&mut list);
    assert_eq!(list.entries(), paths(&["a"]));
    RecentOp::Clear.apply(&mut list);
    assert_eq!(list.entries().len(), 0);
}

// ---- ファイルの形 ----

#[test]
fn encode_writes_the_version_and_the_paths_newest_first() {
    let list = list_of(&["a", "b"]);
    let value: serde_json::Value =
        serde_json::from_slice(&encode_recent_projects(&list)).unwrap_or_default();
    assert_eq!(
        value,
        json!({
            "version": 1,
            "projects": [
                {"path": "C:\\proj\\b.voxproj"},
                {"path": "C:\\proj\\a.voxproj"}
            ]
        })
    );
}

#[test]
fn read_round_trips() {
    let tmp = TempDir::new("recent-roundtrip");
    let list = list_of(&["a", "b", "c"]);
    tmp.write(RECENT_PROJECTS_FILE, &encode_recent_projects(&list));

    let read = read_recent_projects(tmp.path(), &real());
    assert_eq!(read.entries(), paths(&["c", "b", "a"]));
    assert!(read.writable());
}

#[test]
fn read_ignores_unknown_keys() {
    let tmp = TempDir::new("recent-unknown");
    tmp.write(
        RECENT_PROJECTS_FILE,
        br#"{"version":1,"projects":[{"path":"C:\\a.voxproj","pinned":true}],"extra":1}"#,
    );

    let read = read_recent_projects(tmp.path(), &real());
    assert_eq!(read.entries(), [PathBuf::from("C:\\a.voxproj")]);
    assert!(read.writable());
}

#[test]
fn read_falls_back_to_empty() {
    // 要素が 1 件ある形でも、`version` か `projects` が決まった形でなければ読まない
    let bad_files: [(&str, Option<&[u8]>); 8] = [
        ("missing", None),
        ("broken", Some(b"{")),
        (
            "no-version",
            Some(br#"{"projects":[{"path":"C:\\a.voxproj"}]}"#),
        ),
        ("no-projects", Some(br#"{"version":1}"#)),
        (
            "version-0",
            Some(br#"{"version":0,"projects":[{"path":"C:\\a.voxproj"}]}"#),
        ),
        (
            "version-1-5",
            Some(br#"{"version":1.5,"projects":[{"path":"C:\\a.voxproj"}]}"#),
        ),
        (
            "version-str",
            Some(br#"{"version":"1","projects":[{"path":"C:\\a.voxproj"}]}"#),
        ),
        (
            "projects-object",
            Some(br#"{"version":1,"projects":{"path":"C:\\a.voxproj"}}"#),
        ),
    ];
    for (label, bytes) in bad_files {
        let tmp = TempDir::new(&format!("recent-bad-{label}"));
        if let Some(bytes) = bytes {
            tmp.write(RECENT_PROJECTS_FILE, bytes);
        }
        let read = read_recent_projects(tmp.path(), &real());
        assert_eq!(read.entries().len(), 0, "{label}");
        assert!(read.writable(), "{label}");
    }
}

#[test]
fn read_falls_back_to_empty_when_the_file_cannot_be_read() {
    let tmp = TempDir::new("recent-readerr");
    tmp.write(
        RECENT_PROJECTS_FILE,
        &encode_recent_projects(&list_of(&["a"])),
    );
    let fs = FakeSettingsFs::new();
    *fs.read_error.lock().unwrap() = Some(io::ErrorKind::PermissionDenied);

    let read = read_recent_projects(tmp.path(), fs.as_ref());
    assert_eq!(read.entries().len(), 0);
    assert!(read.writable());
}

#[test]
fn read_skips_bad_elements_and_extra_entries() {
    let tmp = TempDir::new("recent-skip");
    tmp.write(
        RECENT_PROJECTS_FILE,
        br#"{"version":1,"projects":[{"path":1},"x",{},{"path":"C:\\ok1.voxproj"},{"path":"C:\\ok2.voxproj"}]}"#,
    );
    assert_eq!(
        stored_entries(tmp.path()),
        [
            PathBuf::from("C:\\ok1.voxproj"),
            PathBuf::from("C:\\ok2.voxproj")
        ]
    );

    let twelve: Vec<serde_json::Value> = (1..=12)
        .map(|n| json!({"path": format!("C:\\p{n}.voxproj")}))
        .collect();
    let tmp = TempDir::new("recent-twelve");
    tmp.write(
        RECENT_PROJECTS_FILE,
        json!({"version": 1, "projects": twelve})
            .to_string()
            .as_bytes(),
    );
    let read = read_recent_projects(tmp.path(), &real());
    let expected: Vec<PathBuf> = (1..=10)
        .map(|n| PathBuf::from(format!("C:\\p{n}.voxproj")))
        .collect();
    assert_eq!(read.entries(), expected);
}

#[test]
fn a_newer_version_is_read_as_empty_and_not_writable() {
    let tmp = TempDir::new("recent-newer-read");
    tmp.write(
        RECENT_PROJECTS_FILE,
        br#"{"version":2,"projects":[{"path":"C:\\a.voxproj"}]}"#,
    );
    let read = read_recent_projects(tmp.path(), &real());
    assert_eq!(read.entries().len(), 0);
    assert!(!read.writable());
}

// ---- 書き込みのワーカー ----

#[test]
fn the_writer_applies_operations_and_returns_the_list_it_wrote() {
    let tmp = TempDir::new("recent-writer");
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);
    assert_eq!(writer.try_recv_result(), None);

    writer.submit(RecentOp::Add(path("a")));
    writer.submit(RecentOp::Add(path("b")));
    writer.submit(RecentOp::Remove(path("a")));
    writer.wait_idle();

    let first = next_list(&writer);
    assert_eq!(first.entries(), paths(&["a"]));
    let second = next_list(&writer);
    assert_eq!(second.entries(), paths(&["b", "a"]));
    let third = next_list(&writer);
    assert_eq!(third.entries(), paths(&["b"]));
    assert_eq!(writer.try_recv_result(), None);

    assert_eq!(
        read_json(tmp.path()),
        json!({"version": 1, "projects": [{"path": "C:\\proj\\b.voxproj"}]})
    );
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn the_writer_creates_the_settings_folder() {
    let tmp = TempDir::new("recent-mkdir");
    let dir = tmp.path().join("nested").join("settings");
    let fs = FakeSettingsFs::new();
    let writer = writer_for(&dir, &fs);

    writer.submit(RecentOp::Add(path("a")));
    writer.wait_idle();

    assert_eq!(stored_entries(&dir), paths(&["a"]));
}

#[test]
fn a_newer_version_is_not_read_or_written() {
    let tmp = TempDir::new("recent-newer-write");
    let original: &[u8] = br#"{"version":2,"projects":[{"path":"C:\\a.voxproj"}]}"#;
    tmp.write(RECENT_PROJECTS_FILE, original);
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);

    writer.submit(RecentOp::Add(path("x")));
    writer.submit(RecentOp::Add(path("y")));
    writer.submit(RecentOp::Clear);
    writer.wait_idle();

    // 結果の一覧は、メモリの中の操作を当てたもの
    let added = next_list(&writer);
    assert_eq!(added.entries(), paths(&["x"]));
    assert!(!added.writable());
    let added_again = next_list(&writer);
    assert_eq!(added_again.entries(), paths(&["y", "x"]));
    let cleared = next_list(&writer);
    assert_eq!(cleared.entries().len(), 0);
    assert!(!cleared.writable());

    assert_eq!(
        std::fs::read(tmp.path().join(RECENT_PROJECTS_FILE)).unwrap(),
        original
    );
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn two_writers_keep_both_entries() {
    let tmp = TempDir::new("recent-two-writers");
    let first = writer_for(tmp.path(), &FakeSettingsFs::new());
    let second = writer_for(tmp.path(), &FakeSettingsFs::new());

    first.submit(RecentOp::Add(path("a")));
    first.wait_idle();
    second.submit(RecentOp::Add(path("b")));
    second.wait_idle();

    assert_eq!(stored_entries(tmp.path()), paths(&["b", "a"]));
    // 2 つ目の結果は、読み直した内容を合わせた一覧
    let result = next_list(&second);
    assert_eq!(result.entries(), paths(&["b", "a"]));
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn a_write_failure_returns_err_and_leaves_no_tmp_file() {
    let tmp = TempDir::new("recent-failure");
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);

    fs.set_fail_rename(true);
    writer.submit(RecentOp::Add(path("a")));
    writer.wait_idle();
    assert_eq!(writer.try_recv_result(), Some(Err(RecentWriteError)));
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
    assert!(!tmp.path().join(RECENT_PROJECTS_FILE).exists());

    fs.set_fail_rename(false);
    fs.set_fail_create_dir_all(true);
    writer.submit(RecentOp::Add(path("b")));
    writer.wait_idle();
    assert_eq!(writer.try_recv_result(), Some(Err(RecentWriteError)));
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
    assert!(!tmp.path().join(RECENT_PROJECTS_FILE).exists());

    // 書けるようになれば、次の操作は書ける
    fs.set_fail_create_dir_all(false);
    writer.submit(RecentOp::Add(path("c")));
    writer.wait_idle();
    // 書けなかった操作は、書けるようになった次の書き込みに含まれる
    let result = next_list(&writer);
    assert_eq!(result.entries(), paths(&["c", "b", "a"]));
    assert_eq!(stored_entries(tmp.path()), paths(&["c", "b", "a"]));
}

#[test]
fn a_failed_write_keeps_the_existing_file() {
    let tmp = TempDir::new("recent-keep-file");
    let original = encode_recent_projects(&list_of(&["a"]));
    tmp.write(RECENT_PROJECTS_FILE, &original);
    let fs = FakeSettingsFs::new();
    fs.set_fail_write(true);
    let writer = writer_for(tmp.path(), &fs);

    writer.submit(RecentOp::Add(path("b")));
    writer.wait_idle();

    assert_eq!(writer.try_recv_result(), Some(Err(RecentWriteError)));
    assert_eq!(
        std::fs::read(tmp.path().join(RECENT_PROJECTS_FILE)).unwrap(),
        original
    );
    assert_eq!(tmp_files(tmp.path()), Vec::<String>::new());
}

#[test]
fn writing_does_not_touch_settings_json() {
    let tmp = TempDir::new("recent-settings-json");
    let settings: &[u8] = b"{\"output_device\": null}\n";
    tmp.write("settings.json", settings);
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);

    writer.submit(RecentOp::Add(path("a")));
    writer.submit(RecentOp::Remove(path("a")));
    writer.submit(RecentOp::Clear);
    writer.wait_idle();

    assert_eq!(
        std::fs::read(tmp.path().join("settings.json")).unwrap(),
        settings
    );
}

#[test]
fn dropping_the_writer_finishes_the_queued_operations() {
    let tmp = TempDir::new("recent-drop");
    let writer = writer_for(tmp.path(), &FakeSettingsFs::new());
    writer.submit(RecentOp::Add(path("a")));
    writer.submit(RecentOp::Add(path("b")));
    drop(writer);
    assert_eq!(stored_entries(tmp.path()), paths(&["b", "a"]));
}

/// 初めの `create_dir_all` だけパニックするファイル操作。
struct PanicOnce {
    armed: AtomicBool,
}

impl SettingsFs for PanicOnce {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if self.armed.swap(false, Ordering::SeqCst) {
            panic!("偽の操作のパニック (テスト)");
        }
        RealSettingsFs.create_dir_all(path)
    }
}

#[test]
fn a_panicking_file_operation_is_reported_as_a_failure_and_the_worker_goes_on() {
    let tmp = TempDir::new("recent-panic");
    let fs = Arc::new(PanicOnce {
        armed: AtomicBool::new(true),
    });
    let writer = RecentProjectsWriter::new(tmp.path().to_path_buf(), fs, RecentProjects::default());

    writer.submit(RecentOp::Add(path("a")));
    writer.wait_idle();
    assert_eq!(writer.try_recv_result(), Some(Err(RecentWriteError)));

    writer.submit(RecentOp::Add(path("b")));
    writer.wait_idle();
    // パニックした操作も残り、次の書き込みに含まれる
    let result = next_list(&writer);
    assert_eq!(result.entries(), paths(&["b", "a"]));
}

#[test]
fn a_panicking_file_operation_is_applied_to_the_memory_list() {
    let tmp = TempDir::new("recent-panic-memory");
    let fs = Arc::new(PanicOnce {
        armed: AtomicBool::new(true),
    });
    let writer = RecentProjectsWriter::new(tmp.path().to_path_buf(), fs, RecentProjects::default());

    writer.submit(RecentOp::Add(path("a")));
    writer.wait_idle();
    assert_eq!(writer.try_recv_result(), Some(Err(RecentWriteError)));

    // 新しい版のファイルに切り替えると、書かずにメモリの一覧を返す。 パニックした操作もそこに入っている
    tmp.write(
        RECENT_PROJECTS_FILE,
        br#"{"version":2,"projects":[{"path":"C:\\x.voxproj"}]}"#,
    );
    writer.submit(RecentOp::Add(path("b")));
    writer.wait_idle();
    let result = next_list(&writer);
    assert_eq!(result.entries(), paths(&["b", "a"]));
    assert!(!result.writable());
}

#[test]
fn the_writer_runs_on_the_recent_projects_writer_thread() {
    /// フォルダを作る操作を呼んだスレッドの名前を控える。
    #[derive(Default)]
    struct ThreadNameFs {
        name: std::sync::Mutex<Option<String>>,
    }
    impl SettingsFs for ThreadNameFs {
        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            *self.name.lock().unwrap() = std::thread::current().name().map(str::to_string);
            RealSettingsFs.create_dir_all(path)
        }
    }

    let tmp = TempDir::new("recent-thread-name");
    let fs = Arc::new(ThreadNameFs::default());
    let writer = RecentProjectsWriter::new(
        tmp.path().to_path_buf(),
        Arc::clone(&fs) as Arc<dyn SettingsFs>,
        RecentProjects::default(),
    );

    writer.submit(RecentOp::Add(path("a")));
    writer.wait_idle();

    assert_eq!(
        fs.name.lock().unwrap().as_deref(),
        Some("recent-projects-writer")
    );
}

#[test]
fn operations_that_could_not_be_written_are_kept_for_the_next_write() {
    let tmp = TempDir::new("recent-unsaved");
    tmp.write(
        RECENT_PROJECTS_FILE,
        &encode_recent_projects(&list_of(&["b", "a"])),
    );
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);

    fs.set_fail_rename(true);
    writer.submit(RecentOp::Add(path("c")));
    writer.submit(RecentOp::Add(path("d")));
    writer.wait_idle();
    assert_eq!(writer.try_recv_result(), Some(Err(RecentWriteError)));
    assert_eq!(writer.try_recv_result(), Some(Err(RecentWriteError)));
    assert_eq!(stored_entries(tmp.path()), paths(&["a", "b"]));

    fs.set_fail_rename(false);
    writer.submit(RecentOp::Add(path("e")));
    writer.wait_idle();
    let result = next_list(&writer);
    assert_eq!(result.entries(), paths(&["e", "d", "c", "a", "b"]));
    assert_eq!(
        stored_entries(tmp.path()),
        paths(&["e", "d", "c", "a", "b"])
    );

    // 書けた後は、残していた操作を二度と当てない
    writer.submit(RecentOp::Remove(path("d")));
    writer.wait_idle();
    assert_eq!(next_list(&writer).entries(), paths(&["e", "c", "a", "b"]));
}

#[test]
fn the_worker_starts_from_the_list_it_is_given() {
    let tmp = TempDir::new("recent-initial");
    tmp.write(
        RECENT_PROJECTS_FILE,
        br#"{"version":2,"projects":[{"path":"C:\\x.voxproj"}]}"#,
    );
    let writer = RecentProjectsWriter::new(
        tmp.path().to_path_buf(),
        FakeSettingsFs::new(),
        list_of(&["a"]),
    );

    writer.submit(RecentOp::Add(path("b")));
    writer.wait_idle();

    assert_eq!(next_list(&writer).entries(), paths(&["b", "a"]));
}

#[test]
fn read_drops_duplicates_and_empty_paths_before_counting_the_limit() {
    let tmp = TempDir::new("recent-dedupe");
    tmp.write(
        RECENT_PROJECTS_FILE,
        br#"{"version":1,"projects":[
            {"path":"C:\\X\\Song.voxproj"},
            {"path":""},
            {"path":"c:\\x\\song.voxproj"},
            {"path":"C:\\y.voxproj"}
        ]}"#,
    );
    assert_eq!(
        stored_entries(tmp.path()),
        [
            PathBuf::from("C:\\X\\Song.voxproj"),
            PathBuf::from("C:\\y.voxproj")
        ]
    );

    // 重複を除いた後で 10 件を数える
    let mut elements: Vec<serde_json::Value> = vec![json!({"path": "C:\\p1.voxproj"})];
    elements.push(json!({"path": "c:\\P1.voxproj"}));
    elements.extend((2..=11).map(|n| json!({"path": format!("C:\\p{n}.voxproj")})));
    let tmp = TempDir::new("recent-dedupe-limit");
    tmp.write(
        RECENT_PROJECTS_FILE,
        json!({"version": 1, "projects": elements})
            .to_string()
            .as_bytes(),
    );
    let read = stored_entries(tmp.path());
    assert_eq!(read.len(), 10);
    assert_eq!(read[9], PathBuf::from("C:\\p10.voxproj"));
}

// ---- 読めないときに上書きしない (feature doc f171。 ID は `## 検証項目`) ----

/// `b`、`a` の順の一覧のファイルを持つ設定フォルダ。
fn dir_with_b_a(label: &str) -> TempDir {
    let tmp = TempDir::new(label);
    tmp.write(
        RECENT_PROJECTS_FILE,
        &encode_recent_projects(&list_of(&["a", "b"])),
    );
    tmp
}

/// 以後の読み出しを `kind` で失敗させる。 `None` なら読めるようにする。
fn set_read_error(fs: &FakeSettingsFs, kind: Option<io::ErrorKind>) {
    *fs.read_error.lock().unwrap() = kind;
}

fn file_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join(RECENT_PROJECTS_FILE)).expect("recent_projects.json がある")
}

/// 操作を 1 件渡し、終わるまで待って結果を取り出す。
fn run(writer: &RecentProjectsWriter, op: RecentOp) -> Option<RecentWriteResult> {
    writer.submit(op);
    writer.wait_idle();
    writer.try_recv_result()
}

/// 操作を 1 件渡し、書けた一覧を取り出す。
fn run_written(writer: &RecentProjectsWriter, op: RecentOp) -> RecentProjects {
    writer.submit(op);
    writer.wait_idle();
    next_list(writer)
}

#[test]
fn an_unreadable_file_is_not_overwritten_by_any_operation() {
    let cases = [
        ("add", RecentOp::Add(path("c"))),
        ("remove", RecentOp::Remove(path("a"))),
        ("clear", RecentOp::Clear),
    ];
    for (label, op) in cases {
        let tmp = dir_with_b_a(&format!("recent-unreadable-{label}"));
        let original = file_bytes(tmp.path());
        let fs = FakeSettingsFs::new();
        set_read_error(&fs, Some(io::ErrorKind::PermissionDenied));
        let writer = writer_for(tmp.path(), &fs);

        let result = run(&writer, op);

        assert_eq!(result, Some(Err(RecentWriteError)), "{label}");
        assert_eq!(file_bytes(tmp.path()), original, "{label}");
        assert_eq!(tmp_files(tmp.path()), Vec::<String>::new(), "{label}");
        assert_eq!(
            *fs.created.lock().unwrap(),
            Vec::<PathBuf>::new(),
            "{label}"
        );
        assert_eq!(fs.renames.load(Ordering::SeqCst), 0, "{label}");
    }
}

#[test]
fn operations_during_an_unreadable_file_are_kept_for_the_next_write() {
    // (場合, 読めない間に加えるもの, 読めた後の `Add(e)` の一覧, 続く操作, その後の一覧)
    type Case<'a> = (
        &'a str,
        &'a [&'a str],
        &'a [&'a str],
        RecentOp,
        &'a [&'a str],
    );
    let cases: [Case; 2] = [
        (
            "one",
            &["c"],
            &["e", "c", "b", "a"],
            RecentOp::Add(path("f")),
            &["f", "e", "c", "b", "a"],
        ),
        (
            "two",
            &["c", "d"],
            &["e", "d", "c", "b", "a"],
            RecentOp::Remove(path("c")),
            &["e", "d", "b", "a"],
        ),
    ];
    for (label, kept, written, next_op, next) in cases {
        let tmp = dir_with_b_a(&format!("recent-unreadable-kept-{label}"));
        let fs = FakeSettingsFs::new();
        let writer = writer_for(tmp.path(), &fs);

        set_read_error(&fs, Some(io::ErrorKind::PermissionDenied));
        for name in kept {
            let result = run(&writer, RecentOp::Add(path(name)));
            assert_eq!(result, Some(Err(RecentWriteError)), "{label}");
        }
        set_read_error(&fs, None);
        let list = run_written(&writer, RecentOp::Add(path("e")));

        assert_eq!(list.entries(), paths(written), "{label}");
        assert_eq!(stored_entries(tmp.path()), paths(written), "{label}");

        // 残した操作は、二度と当てない
        let list = run_written(&writer, next_op);
        assert_eq!(list.entries(), paths(next), "{label}");
        assert_eq!(stored_entries(tmp.path()), paths(next), "{label}");
    }
}

#[test]
fn a_kept_remove_or_clear_is_applied_at_the_next_write() {
    // (場合, 読めない間の操作, 読めた後の `Add(e)` の一覧, 続く操作, その後の一覧)
    type Case<'a> = (
        &'a str,
        Vec<RecentOp>,
        &'a [&'a str],
        Vec<RecentOp>,
        &'a [&'a str],
    );
    let cases: [Case; 2] = [
        (
            "remove",
            vec![RecentOp::Remove(path("a"))],
            &["e", "b"],
            // 消した `a` をもう一度加える。 残した「消す」を二度当てると `a` が消える
            vec![RecentOp::Add(path("a")), RecentOp::Add(path("f"))],
            &["f", "a", "e", "b"],
        ),
        (
            "clear",
            vec![RecentOp::Clear, RecentOp::Add(path("c"))],
            &["e", "c"],
            vec![RecentOp::Add(path("f"))],
            &["f", "e", "c"],
        ),
    ];
    for (label, kept, written, next_ops, next) in cases {
        let tmp = dir_with_b_a(&format!("recent-unreadable-{label}-kept"));
        let fs = FakeSettingsFs::new();
        let writer = writer_for(tmp.path(), &fs);

        set_read_error(&fs, Some(io::ErrorKind::PermissionDenied));
        for op in kept {
            let result = run(&writer, op);
            assert_eq!(result, Some(Err(RecentWriteError)), "{label}");
        }
        set_read_error(&fs, None);
        let list = run_written(&writer, RecentOp::Add(path("e")));

        assert_eq!(list.entries(), paths(written), "{label}");
        assert_eq!(stored_entries(tmp.path()), paths(written), "{label}");

        // 残した操作は、二度と当てない
        let mut list = list;
        for op in next_ops {
            list = run_written(&writer, op);
        }
        assert_eq!(list.entries(), paths(next), "{label}");
        assert_eq!(stored_entries(tmp.path()), paths(next), "{label}");
    }
}

#[test]
fn entries_written_by_another_writer_during_an_unreadable_file_are_kept() {
    let tmp = dir_with_b_a("recent-unreadable-other-writer");
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);

    set_read_error(&fs, Some(io::ErrorKind::PermissionDenied));
    let result = run(&writer, RecentOp::Add(path("c")));
    assert_eq!(result, Some(Err(RecentWriteError)));
    let other = writer_for(tmp.path(), &FakeSettingsFs::new());
    run_written(&other, RecentOp::Add(path("x")));

    set_read_error(&fs, None);
    let list = run_written(&writer, RecentOp::Add(path("e")));

    assert_eq!(list.entries(), paths(&["e", "c", "x", "b", "a"]));
    assert_eq!(
        stored_entries(tmp.path()),
        paths(&["e", "c", "x", "b", "a"])
    );
}

#[test]
fn a_missing_or_broken_file_is_rewritten_with_the_kept_operations() {
    // `None` はファイルを消す
    let cases: [(&str, Option<&[u8]>); 3] = [
        ("missing", None),
        ("broken", Some(b"{")),
        ("empty", Some(b"")),
    ];
    for (label, bytes) in cases {
        let tmp = dir_with_b_a(&format!("recent-unreadable-then-{label}"));
        let fs = FakeSettingsFs::new();
        let writer = writer_for(tmp.path(), &fs);

        set_read_error(&fs, Some(io::ErrorKind::PermissionDenied));
        let result = run(&writer, RecentOp::Add(path("c")));
        assert_eq!(result, Some(Err(RecentWriteError)), "{label}");
        match bytes {
            Some(bytes) => {
                tmp.write(RECENT_PROJECTS_FILE, bytes);
            }
            None => std::fs::remove_file(tmp.path().join(RECENT_PROJECTS_FILE)).unwrap(),
        }
        set_read_error(&fs, None);
        let list = run_written(&writer, RecentOp::Add(path("e")));

        assert_eq!(list.entries(), paths(&["e", "c"]), "{label}");
        assert_eq!(stored_entries(tmp.path()), paths(&["e", "c"]), "{label}");
    }
}

#[test]
fn a_not_found_read_is_rewritten_at_once() {
    let tmp = dir_with_b_a("recent-unreadable-not-found");
    let fs = FakeSettingsFs::new();
    set_read_error(&fs, Some(io::ErrorKind::NotFound));
    let writer = writer_for(tmp.path(), &fs);

    let list = run_written(&writer, RecentOp::Add(path("c")));

    assert_eq!(list.entries(), paths(&["c"]));
    assert_eq!(stored_entries(tmp.path()), paths(&["c"]));
}

#[test]
fn a_newer_version_after_an_unreadable_file_is_not_written() {
    // (場合, 読めるようになったときのファイル, 書くか, `Add(e)` の結果の一覧)
    type Case<'a> = (&'a str, &'a [u8], bool, &'a [&'a str]);
    let cases: [Case; 2] = [
        (
            "version-1",
            br#"{"version":1,"projects":[{"path":"C:\\proj\\x.voxproj"}]}"#,
            true,
            &["e", "c", "x"],
        ),
        (
            "version-2",
            br#"{"version":2,"projects":[{"path":"C:\\proj\\x.voxproj"}]}"#,
            false,
            &["e", "c"],
        ),
    ];
    for (label, bytes, writes, expected) in cases {
        let tmp = dir_with_b_a(&format!("recent-unreadable-{label}"));
        let fs = FakeSettingsFs::new();
        let writer = writer_for(tmp.path(), &fs);

        set_read_error(&fs, Some(io::ErrorKind::PermissionDenied));
        let result = run(&writer, RecentOp::Add(path("c")));
        assert_eq!(result, Some(Err(RecentWriteError)), "{label}");
        tmp.write(RECENT_PROJECTS_FILE, bytes);
        set_read_error(&fs, None);
        let list = run_written(&writer, RecentOp::Add(path("e")));

        assert_eq!(list.entries(), paths(expected), "{label}");
        assert_eq!(list.writable(), writes, "{label}");
        if writes {
            assert_eq!(stored_entries(tmp.path()), paths(expected), "{label}");
        } else {
            assert_eq!(file_bytes(tmp.path()), bytes, "{label}");
        }
        assert_eq!(tmp_files(tmp.path()), Vec::<String>::new(), "{label}");
    }
}

#[test]
fn an_unreadable_file_and_a_failed_write_keep_the_order() {
    let tmp = dir_with_b_a("recent-unreadable-order");
    let fs = FakeSettingsFs::new();
    let writer = writer_for(tmp.path(), &fs);

    set_read_error(&fs, Some(io::ErrorKind::PermissionDenied));
    let result = run(&writer, RecentOp::Add(path("c")));
    assert_eq!(result, Some(Err(RecentWriteError)));
    set_read_error(&fs, None);
    fs.set_fail_rename(true);
    let result = run(&writer, RecentOp::Add(path("d")));
    assert_eq!(result, Some(Err(RecentWriteError)));
    fs.set_fail_rename(false);
    let list = run_written(&writer, RecentOp::Add(path("e")));

    assert_eq!(list.entries(), paths(&["e", "d", "c", "b", "a"]));
    assert_eq!(
        stored_entries(tmp.path()),
        paths(&["e", "d", "c", "b", "a"])
    );
}
