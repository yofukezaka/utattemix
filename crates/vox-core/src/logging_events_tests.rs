//! vox-core が書く出来事 (feature doc f013 の E2〜E5・E7) のテスト。 ログのフォルダはテストごとの一時フォルダで、
//! `%LOCALAPPDATA%` に書かない。 全体の購読者は設定せず、テストのスレッドだけの購読者 (`set_default`) を使う。
//! 期待値は literal。 確かめるのは、メッセージの literal を含む行の数・重要度の語・`key=value` の部分文字列。
//! ワーカーのスレッドの出来事は、スレッドを作った側の購読者を引き継いで同じファイルに届く。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tracing::dispatcher::DefaultGuard;
use vox_io::{Flow, LoadObserver, Stage};

use crate::autosave::AutosaveSession;
use crate::autosave_tests::{AutosaveRig, FakeClock, Op as AutosaveOp, ScriptAutosaveFs, s};
use crate::clock::Clock;
use crate::logging::{Logging, RealLogFs, start};
use crate::project_test_support::{Op as FileOp, ScriptFs};
use crate::project_tests::{Rig, RigOptions, device, missing_project};
use crate::test_support::{
    CountingDecoder, FakeFs, FakeSettingsFs, TempDir, WAIT_LIMIT, config, l1_wav, load_and_wait,
    settings_dir_beside, stopping_hook, wait_idle,
};
use crate::{
    AutosaveFs, BufferChoice, JobId, JobKind, ObserverHook, RateChoice, RealAutosaveFs, Session,
    SettingsFs, TrackRole,
};
use vox_testkit::wav_pcm16;

const FLUSH_LIMIT: Duration = Duration::from_secs(10);

/// 一時フォルダにログを書く購読者を、このテストのスレッドの既定にする。 ログを読む側。
///
/// フィールドは、購読者の設定の解除、ログ、一時フォルダの順に捨てる。 このテストの `Session` などは、これより後に
/// 作る (先に捨てられる)。
struct Capture {
    _guard: DefaultGuard,
    logging: Logging,
    dir: TempDir,
}

impl Capture {
    fn start() -> Capture {
        let dir = TempDir::new("log-events");
        let clock = FakeClock::new(1_000_000_000);
        let logging = start(dir.path().join("logs"), &*clock, 1, Arc::new(RealLogFs));
        let guard = tracing::dispatcher::set_default(&logging.dispatch());
        Capture {
            _guard: guard,
            logging,
            dir,
        }
    }

    /// 渡し済みの行を書き終えるのを待ち、`message` を含む行を書かれた順に返す。
    fn lines(&self, message: &str) -> Vec<String> {
        assert!(self.logging.flush(FLUSH_LIMIT), "ログを書き終えない");
        let path = self.dir.path().join("logs").join(self.logging.file_name());
        let text = std::fs::read_to_string(path).unwrap_or_default();
        text.lines()
            .filter(|line| line.contains(message))
            .map(str::to_string)
            .collect()
    }
}

/// `line` が `needles` をすべて含むことを確かめる (失敗したときに行を出す)。
fn assert_line_has(line: &str, needles: &[&str]) {
    for needle in needles {
        assert!(line.contains(needle), "{needle:?} がない: {line}");
    }
}

// ---- 進捗の通知で panic する偽の処理 ----

/// `armed` が立っている間、進捗の通知で、`payload` の内容で panic する。
struct Boom {
    armed: Arc<AtomicBool>,
    non_string: bool,
}

impl LoadObserver for Boom {
    fn progress(&self, _stage: Stage, _fraction: f64) -> Flow {
        if self.armed.load(Ordering::SeqCst) {
            if self.non_string {
                std::panic::panic_any(7_u32);
            }
            panic!("boom in worker");
        }
        Flow::Continue
    }
}

/// ジョブの進捗の通知で panic する偽の処理を差し込む口と、その旗 (立てるまで panic しない)。
fn panicking_hook(non_string: bool) -> (ObserverHook, Arc<AtomicBool>) {
    let armed = Arc::new(AtomicBool::new(false));
    let shared = Arc::clone(&armed);
    let hook: ObserverHook = Arc::new(move |_id: JobId| {
        Arc::new(Boom {
            armed: Arc::clone(&shared),
            non_string,
        }) as Arc<dyn LoadObserver>
    });
    (hook, armed)
}

/// 再リンクのジョブがなくなるまで `poll` を繰り返す。
fn wait_relink(rig: &mut Rig) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig
        .session
        .jobs()
        .iter()
        .any(|job| job.kind == JobKind::Relink)
    {
        rig.session.poll();
        assert!(Instant::now() < deadline, "再リンクが終わらない");
        std::thread::yield_now();
    }
    rig.session.poll();
}

/// `a.wav` を消して参照切れにしたプロジェクトを `writer` が保存した状態から、`options` でセッションを作って開く。
/// `(開いた治具, a.wav のハッシュ)`。
fn open_missing_project(
    writer: &mut Rig,
    options: RigOptions,
) -> (Rig, vox_model::SourceHash, PathBuf) {
    let (a_path, hash) = missing_project(writer);
    std::fs::remove_file(&a_path).unwrap();
    let mut rig = Rig::with(options);
    rig.open(&writer.dir("m.voxproj"));
    (rig, hash, writer.dir("m.voxproj"))
}

// ---- E2: ジョブ ----

#[test]
fn e2_a_load_job_logs_started_and_completed_once_each() {
    let capture = Capture::start();
    let mut rig = Rig::new();

    let (path, _) = rig.add_file("song.wav", &l1_wav());

    let path_value = format!("path={}", path.display());
    let started = capture.lines("job started");
    assert_eq!(started.len(), 1, "{started:?}");
    assert_line_has(&started[0], &[" INFO ", "kind=load", "job=", &path_value]);
    let completed = capture.lines("job completed");
    assert_eq!(completed.len(), 1, "{completed:?}");
    assert_line_has(&completed[0], &[" INFO ", "kind=load", "job=", &path_value]);
    assert_eq!(capture.lines("job failed").len(), 0);
    assert_eq!(capture.lines("job cancelled").len(), 0);
}

#[test]
fn e2_a_failed_load_logs_job_failed_with_the_error_kind() {
    let capture = Capture::start();
    let mut rig = Rig::new();
    let missing = rig.tmp.path().join("missing.wav");

    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &missing);

    let failed = capture.lines("job failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(
        &failed[0],
        &[
            " WARN ",
            "kind=load",
            "job=",
            &format!("path={}", missing.display()),
            "error=NotFound",
        ],
    );
    assert_eq!(capture.lines("panic caught").len(), 0);
    assert_eq!(capture.lines("job completed").len(), 0);
}

#[test]
fn e2_a_cancelled_load_logs_job_cancelled() {
    let capture = Capture::start();
    let (hook, handles) = stopping_hook(Stage::Decode, 0.5);
    let mut rig = Rig::with(RigOptions {
        decoder: Some(CountingDecoder::halfway()),
        hook: Some(hook),
        ..RigOptions::default()
    });
    let path = rig.tmp.write("a.wav", &l1_wav());

    let id = rig.session.start_load(TrackRole::CoverVocal, path.clone());
    let stop = handles.lock().unwrap()[0].clone();
    stop.wait_arrived();
    rig.session.cancel_job(id);
    stop.release();
    wait_idle(&mut rig.session);

    let cancelled = capture.lines("job cancelled");
    assert_eq!(cancelled.len(), 1, "{cancelled:?}");
    assert_line_has(
        &cancelled[0],
        &[
            " INFO ",
            "kind=load",
            &format!("job={}", id.0),
            &format!("path={}", path.display()),
        ],
    );
    assert_eq!(capture.lines("job completed").len(), 0);
    assert_eq!(capture.lines("job failed").len(), 0);
}

#[test]
fn e2_closing_the_window_logs_job_cancelled_once_for_each_running_job() {
    let capture = Capture::start();
    let (hook, handles) = stopping_hook(Stage::Decode, 0.5);
    let mut rig = Rig::with(RigOptions {
        decoder: Some(CountingDecoder::halfway()),
        hook: Some(hook),
        ..RigOptions::default()
    });
    let path = rig.tmp.write("a.wav", &l1_wav());
    let first = rig.session.start_load(TrackRole::CoverVocal, path.clone());
    let second = rig.session.start_load(TrackRole::CoverVocal, path.clone());
    let stops = handles.lock().unwrap().clone();
    assert_eq!(stops.len(), 2);
    stops[0].wait_arrived();
    stops[1].wait_arrived();
    // 1 つ目は、閉じる前にキャンセルを要求済み。 2 つ目は要求していない
    rig.session.cancel_job(first);

    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            for stop in &stops {
                stop.release();
            }
        });
        rig.session.cancel_all_and_wait();
    });
    // 閉じた後の `poll` は、同じジョブをもう一度ログに書かない
    rig.session.poll();

    let cancelled = capture.lines("job cancelled");
    assert_eq!(cancelled.len(), 2, "{cancelled:?}");
    let path_value = format!("path={}", path.display());
    assert_line_has(
        &cancelled[0],
        &[
            " INFO ",
            "kind=load",
            &format!("job={}", first.0),
            &path_value,
        ],
    );
    assert_line_has(
        &cancelled[1],
        &[
            " INFO ",
            "kind=load",
            &format!("job={}", second.0),
            &path_value,
        ],
    );
    assert_eq!(capture.lines("job completed").len(), 0);
    assert_eq!(capture.lines("job failed").len(), 0);
}

#[test]
fn e2_open_project_and_relink_log_their_kind_and_path() {
    let mut writer = Rig::new();
    let capture = Capture::start();
    let (mut rig, hash, project) = open_missing_project(&mut writer, RigOptions::default());
    let other = rig
        .tmp
        .write("other/b.wav", &wav_pcm16(1, 44100, &[0, 1, 2, 3]));
    let copy = rig.tmp.write("other/a-copy.wav", &l1_wav());

    // 内容の違うファイルへの再リンクは失敗し、同じ内容のファイルへの再リンクは完了する
    assert!(rig.session.start_relink(hash, other.clone()).is_some());
    wait_relink(&mut rig);
    assert!(rig.session.start_relink(hash, copy.clone()).is_some());
    wait_relink(&mut rig);

    let open_started: Vec<String> = capture
        .lines("job started")
        .into_iter()
        .filter(|line| line.contains("kind=open_project"))
        .collect();
    assert_eq!(open_started.len(), 1, "{open_started:?}");
    assert_line_has(
        &open_started[0],
        &[" INFO ", &format!("path={}", project.display())],
    );
    let open_completed: Vec<String> = capture
        .lines("job completed")
        .into_iter()
        .filter(|line| line.contains("kind=open_project"))
        .collect();
    assert_eq!(open_completed.len(), 1, "{open_completed:?}");
    assert_line_has(
        &open_completed[0],
        &[" INFO ", &format!("path={}", project.display())],
    );

    let relink_started: Vec<String> = capture
        .lines("job started")
        .into_iter()
        .filter(|line| line.contains("kind=relink"))
        .collect();
    assert_eq!(relink_started.len(), 2, "{relink_started:?}");
    assert_line_has(&relink_started[0], &[&format!("path={}", other.display())]);
    assert_line_has(&relink_started[1], &[&format!("path={}", copy.display())]);
    let relink_failed = capture.lines("job failed");
    assert_eq!(relink_failed.len(), 1, "{relink_failed:?}");
    assert_line_has(
        &relink_failed[0],
        &[
            " WARN ",
            "kind=relink",
            &format!("path={}", other.display()),
            "error=RelinkHashMismatch",
        ],
    );
    let relink_completed: Vec<String> = capture
        .lines("job completed")
        .into_iter()
        .filter(|line| line.contains("kind=relink"))
        .collect();
    assert_eq!(relink_completed.len(), 1, "{relink_completed:?}");
    assert_line_has(
        &relink_completed[0],
        &[" INFO ", &format!("path={}", copy.display())],
    );
}

#[test]
fn e2_a_project_that_cannot_be_opened_logs_job_failed_with_cannot_open() {
    let capture = Capture::start();
    let mut rig = Rig::new();
    let missing = rig.dir("nothing-here.voxproj");

    rig.open(&missing);

    let failed = capture.lines("job failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(
        &failed[0],
        &[
            " WARN ",
            "kind=open_project",
            &format!("path={}", missing.display()),
            "error=CannotOpen",
        ],
    );
    assert_eq!(capture.lines("job completed").len(), 0);
}

// ---- E3: panic の捕捉 (7 か所) ----

/// `panic caught` の行が 1 つあり、`task` と panic の内容を持つことを確かめる。
fn assert_one_panic_line(capture: &Capture, task: &str) {
    let caught = capture.lines("panic caught");
    assert_eq!(caught.len(), 1, "{caught:?}");
    assert_line_has(
        &caught[0],
        &[
            "ERROR ",
            &format!("task={task}"),
            "panic_message=boom in worker",
        ],
    );
}

#[test]
fn e3_a_panicking_load_job_logs_panic_caught() {
    let capture = Capture::start();
    let (hook, armed) = panicking_hook(false);
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    let path = rig.tmp.write("a.wav", &l1_wav());
    armed.store(true, Ordering::SeqCst);

    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &path);

    assert_one_panic_line(&capture, "load");
    let failed = capture.lines("job failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(&failed[0], &[" WARN ", "kind=load"]);
}

#[test]
fn e3_a_panicking_open_job_logs_panic_caught() {
    let mut writer = Rig::new();
    let project = writer.p0();
    let capture = Capture::start();
    let (hook, armed) = panicking_hook(false);
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    armed.store(true, Ordering::SeqCst);

    rig.open(&project);

    assert_one_panic_line(&capture, "open_project");
    let failed = capture.lines("job failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(&failed[0], &[" WARN ", "kind=open_project"]);
}

#[test]
fn e3_a_panicking_relink_job_logs_panic_caught() {
    let mut writer = Rig::new();
    let capture = Capture::start();
    let (hook, armed) = panicking_hook(false);
    let (mut rig, hash, _project) = open_missing_project(
        &mut writer,
        RigOptions {
            hook: Some(hook),
            ..RigOptions::default()
        },
    );
    let copy = rig.tmp.write("other/a-copy.wav", &l1_wav());
    armed.store(true, Ordering::SeqCst);

    assert!(rig.session.start_relink(hash, copy).is_some());
    wait_relink(&mut rig);

    assert_one_panic_line(&capture, "relink");
    let failed = capture.lines("job failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(&failed[0], &[" WARN ", "kind=relink"]);
}

#[test]
fn e3_a_panicking_save_logs_panic_caught() {
    let capture = Capture::start();
    let armed = Arc::new(AtomicBool::new(false));
    let shared = Arc::clone(&armed);
    let fs = FakeFs {
        rename: Some(Box::new(move |from: &Path, to: &Path| {
            if shared.load(Ordering::SeqCst) {
                panic!("boom in worker");
            }
            std::fs::rename(from, to)
        })),
        ..FakeFs::default()
    };
    let mut rig = Rig::with(RigOptions {
        fs: Some(Arc::new(fs)),
        ..RigOptions::default()
    });
    rig.add_file("a.wav", &l1_wav());
    armed.store(true, Ordering::SeqCst);

    rig.save(&rig.dir("song"));

    assert_one_panic_line(&capture, "save");
    let failed = capture.lines("project save failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(capture.lines("project saved").len(), 0);
}

/// 書き込み・削除の操作で panic し、そのほかは実ファイルに委ねる自動保存のファイル操作。
struct PanickingAutosaveFs {
    on_write: bool,
    on_remove: bool,
}

impl AutosaveFs for PanickingAutosaveFs {
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        assert!(!self.on_write, "boom in worker");
        RealAutosaveFs.write_file(path, bytes)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        assert!(!self.on_remove, "boom in worker");
        RealAutosaveFs.remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        assert!(!self.on_remove, "boom in worker");
        RealAutosaveFs.remove_dir(path)
    }
}

#[test]
fn e3_a_panicking_autosave_write_logs_panic_caught() {
    let capture = Capture::start();
    let mut rig = Rig::new();
    let clock = FakeClock::new(0);
    let autosave = AutosaveSession::start(
        rig.dir("autosave"),
        Arc::clone(&clock) as Arc<dyn Clock>,
        Arc::new(PanickingAutosaveFs {
            on_write: true,
            on_remove: false,
        }),
        4242,
    );
    rig.session.attach_autosave(autosave);
    rig.add_file("a.wav", &l1_wav());
    rig.set_volume(-3.0);

    clock.set(s(60));
    rig.session.autosave_tick();
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig.session.autosave_in_flight() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "自動保存の書き込みが終わらない");
        std::thread::yield_now();
    }
    rig.session.poll();

    assert_one_panic_line(&capture, "autosave_write");
    let failed = capture.lines("autosave failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(&failed[0], &[" WARN ", "error=WriteFailed"]);
}

#[test]
fn e3_a_panicking_autosave_cleanup_logs_panic_caught() {
    // 残ったセッションのフォルダを、別のセッションが自動保存した 3 つのファイルのコピーで作る
    let mut writer = AutosaveRig::new();
    writer.rig.add_file("a.wav", &l1_wav());
    writer.set_volume(-3.0);
    writer.tick_at(s(60));
    let written = writer.folder();
    let capture = Capture::start();
    let mut rig = Rig::new();
    let root = rig.dir("leftovers");
    let leftover_dir = root.join("9-1");
    std::fs::create_dir_all(&leftover_dir).unwrap();
    for name in ["project.json", "history.bin", "session.json"] {
        std::fs::copy(written.join(name), leftover_dir.join(name)).unwrap();
    }
    std::fs::write(leftover_dir.join("session.lock"), b"").unwrap();
    let clock = FakeClock::new(0);
    let mut autosave = AutosaveSession::start(
        root,
        Arc::clone(&clock) as Arc<dyn Clock>,
        Arc::new(PanickingAutosaveFs {
            on_write: false,
            on_remove: true,
        }),
        4242,
    );
    let found = autosave.scan_leftovers();
    assert_eq!(found.len(), 1, "残ったセッションを 1 つ見つける");
    rig.session.attach_autosave(autosave);

    rig.session.discard_leftover(&found[0]);
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig.session.leftover_cleanup_running() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "後始末が終わらない");
        std::thread::yield_now();
    }
    rig.session.poll();

    assert_one_panic_line(&capture, "autosave_cleanup");
}

/// フォルダを作る操作で panic し、そのほかは実ファイルに委ねる設定ファイルの操作。
struct PanickingSettingsFs;

impl SettingsFs for PanickingSettingsFs {
    fn create_dir_all(&self, _path: &Path) -> io::Result<()> {
        panic!("boom in worker");
    }
}

#[test]
fn e3_a_panicking_settings_write_logs_panic_caught() {
    let capture = Capture::start();
    let tmp = TempDir::new("log-settings-panic");
    let mut cfg = config(tmp.cache_dir());
    cfg.settings_fs = Arc::new(PanickingSettingsFs);
    let mut session = Session::new(cfg);

    session.set_buffer_size(BufferChoice::Fixed(512));
    session.wait_audio_idle();

    assert_one_panic_line(&capture, "settings_write");
    let not_saved = capture.lines("settings not saved");
    assert_eq!(not_saved.len(), 1, "{not_saved:?}");
}

#[test]
fn e3_a_non_string_panic_payload_logs_no_message_field() {
    let capture = Capture::start();
    let (hook, armed) = panicking_hook(true);
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    let path = rig.tmp.write("a.wav", &l1_wav());
    armed.store(true, Ordering::SeqCst);

    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &path);

    let caught = capture.lines("panic caught");
    assert_eq!(caught.len(), 1, "{caught:?}");
    assert_line_has(&caught[0], &["ERROR ", "task=load"]);
    assert!(!caught[0].contains("message="), "{}", caught[0]);
}

// ---- E4: 保存と自動保存 ----

#[test]
fn e4_saving_logs_project_saved_with_the_path() {
    let capture = Capture::start();
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());
    let saved_to = rig.dir("song.voxproj");

    rig.save(&rig.dir("song"));

    let saved = capture.lines("project saved");
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_line_has(
        &saved[0],
        &[" INFO ", &format!("path={}", saved_to.display())],
    );
    assert_eq!(capture.lines("project save failed").len(), 0);
}

#[test]
fn e4_a_failed_save_logs_the_error_kind() {
    let capture = Capture::start();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    rig.add_file("a.wav", &l1_wav());
    fs.fail(
        FileOp::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    let target = rig.dir("song.voxproj");

    rig.save(&rig.dir("song"));

    let failed = capture.lines("project save failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(
        &failed[0],
        &[
            " WARN ",
            &format!("path={}", target.display()),
            "error=WriteFailed",
        ],
    );
    assert_eq!(capture.lines("project saved").len(), 0);
    assert_eq!(capture.lines("panic caught").len(), 0);
}

#[test]
fn e4_a_failed_autosave_write_logs_autosave_failed() {
    let capture = Capture::start();
    let fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&fs));
    rig.rig.add_file("a.wav", &l1_wav());
    rig.set_volume(-3.0);
    fs.fail(AutosaveOp::WriteFile, "");

    rig.tick_at(s(60));

    let failed = capture.lines("autosave failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(
        &failed[0],
        &[
            " WARN ",
            "error=WriteFailed",
            &format!("path={}", rig.root.display()),
        ],
    );
}

#[test]
fn e4_a_failed_autosave_prepare_logs_autosave_failed() {
    let capture = Capture::start();
    let fs = ScriptAutosaveFs::new();
    fs.fail(AutosaveOp::CreateDirAll, "");
    fs.fail(AutosaveOp::CreateDir, "");

    let rig = AutosaveRig::with_fs(Arc::clone(&fs));

    let failed = capture.lines("autosave failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(
        &failed[0],
        &[
            " WARN ",
            "error=PrepareFailed",
            &format!("path={}", rig.root.display()),
        ],
    );
}

// ---- E5: 出力のストリーム ----

#[test]
fn e5_opening_the_stream_logs_device_rate_and_buffer() {
    let capture = Capture::start();
    let _rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[44100, 48000])]),
        ..RigOptions::default()
    });

    let opened = capture.lines("output stream opened");
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert_line_has(
        &opened[0],
        &[
            " INFO ",
            "device=Speakers (Test)",
            "rate=48000",
            "buffer=default",
        ],
    );
    assert_eq!(capture.lines("output stream open failed").len(), 0);
}

#[test]
fn e5_no_device_logs_open_failed() {
    let capture = Capture::start();
    let _rig = Rig::with(RigOptions {
        devices: Some(Vec::new()),
        ..RigOptions::default()
    });

    let failed = capture.lines("output stream open failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_line_has(
        &failed[0],
        &[
            " WARN ",
            "error=NoDevice",
            "rate=MatchCoverVocal",
            "buffer=DeviceDefault",
        ],
    );
    assert_eq!(capture.lines("output stream opened").len(), 0);
}

#[test]
fn e5_open_failed_logs_the_choices_that_were_tried_even_if_the_settings_change_meanwhile() {
    let capture = Capture::start();
    let mut rig = Rig::with(RigOptions {
        devices: Some(Vec::new()),
        ..RigOptions::default()
    });

    // 開き直しの結果を受け取る前に、設定を続けて 2 回変える (結果は `wait_audio_idle` の中で受け取る)
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.session.wait_audio_idle();

    let failed = capture.lines("output stream open failed");
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert_line_has(
        &failed[0],
        &["rate=MatchCoverVocal", "buffer=DeviceDefault"],
    );
    assert_line_has(&failed[1], &["rate=Fixed(44100)", "buffer=DeviceDefault"]);
    assert_line_has(&failed[2], &["rate=Fixed(44100)", "buffer=Fixed(512)"]);
}

#[test]
fn e5_a_stream_error_logs_output_stream_error() {
    let capture = Capture::start();
    let mut rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[44100, 48000])]),
        ..RigOptions::default()
    });

    assert!(rig.fake.report_error());
    rig.session.poll();
    rig.session.wait_audio_idle();

    let errors = capture.lines("output stream error");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_line_has(
        &errors[0],
        &[
            " WARN ",
            "device=Speakers (Test)",
            "rate=48000",
            "buffer=default",
        ],
    );
}

// ---- E7: 設定ファイル ----

#[test]
fn e7_an_unreadable_settings_file_logs_settings_unreadable() {
    let capture = Capture::start();
    let tmp = TempDir::new("log-settings-unreadable");
    let cfg = config(tmp.cache_dir());
    std::fs::create_dir_all(&cfg.settings_dir).unwrap();
    std::fs::write(cfg.settings_dir.join("settings.json"), b"{ not json").unwrap();
    let settings_dir = cfg.settings_dir.clone();

    let _session = Session::new(cfg);

    let unreadable = capture.lines("settings unreadable");
    assert_eq!(unreadable.len(), 1, "{unreadable:?}");
    assert_line_has(
        &unreadable[0],
        &[
            " WARN ",
            "error=Invalid",
            &format!("path={}", settings_dir.display()),
        ],
    );
}

#[test]
fn e7_a_missing_settings_file_logs_nothing() {
    let capture = Capture::start();
    let tmp = TempDir::new("log-settings-missing");

    let _session = Session::new(config(tmp.cache_dir()));

    assert_eq!(capture.lines("settings unreadable").len(), 0);
}

#[test]
fn e7_a_failed_settings_write_logs_settings_not_saved() {
    let capture = Capture::start();
    let tmp = TempDir::new("log-settings-write");
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);
    let mut cfg = config(tmp.cache_dir());
    cfg.settings_fs = Arc::clone(&fs) as Arc<dyn SettingsFs>;
    let mut session = Session::new(cfg);

    session.set_buffer_size(BufferChoice::Fixed(512));
    session.wait_audio_idle();

    let not_saved = capture.lines("settings not saved");
    assert_eq!(not_saved.len(), 1, "{not_saved:?}");
    assert_line_has(
        &not_saved[0],
        &[
            " WARN ",
            &format!("path={}", settings_dir_beside(&tmp.cache_dir()).display()),
        ],
    );
    assert_eq!(capture.lines("panic caught").len(), 0);
}
