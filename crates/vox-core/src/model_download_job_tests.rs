//! `model_download_job` のテスト。 通信は偽物で、本物のモデルは使わない。

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use vox_io::autosave_files::AutosaveFs;
use vox_io::{FileOps, ReadSeek, RealFileOps};
use vox_model::{SEPARATION_MODELS, SeparationModel};

use crate::autosave::AutosaveSession;
use crate::autosave_tests::PID;
use crate::clock::Clock;
use crate::model_download_job::file_url;
use crate::recovery_tests::Writer;
use crate::test_doubles::autosave_fs::ScriptAutosaveFs;
use crate::test_doubles::clock::FakeClock;
use crate::test_doubles::model_transport::{FakeTransport, Reply, Step};
use crate::test_doubles::separation::{
    FakeSeparator, SMALL_MODELS, place_small_model, small_content,
};
use crate::test_doubles::stop::{StopHandle, StopPoint};
use crate::test_support::{TempDir, WAIT_LIMIT, config, wait_idle};
use crate::{
    JobKind, ModelCheck, ModelDownloadFailure, ModelDownloadResult, Session, SessionConfig,
    SessionEvent, TransportError, ViewSettings,
};

const DISTILLED: &SeparationModel = &SMALL_MODELS[0];
const FULL: &SeparationModel = &SMALL_MODELS[1];

/// キャンセルと終了が戻るまでの上限。
const STOP_LIMIT: Duration = Duration::from_secs(5);

const CORE_URL: &str = "https://huggingface.co/test/small-distilled/resolve/r1/core.onnx";
const DATA_URL: &str = "https://huggingface.co/test/small-distilled/resolve/r1/core.onnx.data";

/// 決めた所で止まるか失敗する、モデルのファイル操作。
#[derive(Default)]
struct HookFs {
    /// 名前がこれで始まる `.part` を、検証のために開く所で止まる。
    stop_reading_part: Option<(&'static str, StopPoint)>,
    /// この名前の正式なファイルを、検証のために開く所で止まる。
    stop_reading_file: Option<(&'static str, StopPoint)>,
    /// この名前の正式なファイルに名前を変えた直後に止まる。
    stop_after_rename: Option<(&'static str, StopPoint)>,
    fail_create: bool,
    fail_write: bool,
}

struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("書き込みの失敗 (テスト)"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn name_of(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

impl FileOps for HookFs {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        let name = name_of(path);
        if let Some((prefix, point)) = &self.stop_reading_part
            && name.starts_with(prefix)
            && name.ends_with(".part")
        {
            point.stop();
        }
        if let Some((file, point)) = &self.stop_reading_file
            && name == *file
        {
            point.stop();
        }
        RealFileOps.open_read(path)
    }

    fn create_exclusive(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        if self.fail_create {
            return Err(io::Error::other("作成の失敗 (テスト)"));
        }
        let file = RealFileOps.create_exclusive(path)?;
        if self.fail_write {
            return Ok(Box::new(FailingWriter));
        }
        Ok(file)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealFileOps.rename(from, to)?;
        if let Some((file, point)) = &self.stop_after_rename
            && name_of(to) == *file
        {
            point.stop();
        }
        Ok(())
    }
}

fn download_config(tmp: &TempDir, transport: &Arc<FakeTransport>) -> SessionConfig {
    let mut config = config(tmp.cache_dir());
    config.separation_models = SMALL_MODELS;
    config.models_dir = tmp.path().join("models");
    config.vocal_separator = FakeSeparator::with_gpu(6_000_000_000);
    config.model_transport = transport.clone();
    config
}

fn session(tmp: &TempDir, transport: &Arc<FakeTransport>) -> Session {
    Session::new(download_config(tmp, transport))
}

fn session_with_fs(tmp: &TempDir, transport: &Arc<FakeTransport>, fs: HookFs) -> Session {
    let mut config = download_config(tmp, transport);
    config.models_fs = Arc::new(fs);
    Session::new(config)
}

fn model_dir(tmp: &TempDir, model: &SeparationModel) -> PathBuf {
    tmp.path().join("models").join(model.id)
}

/// `model` のフォルダにある受け取りかけのファイルの数。
fn part_count(tmp: &TempDir, model: &SeparationModel) -> usize {
    let Ok(entries) = std::fs::read_dir(model_dir(tmp, model)) else {
        return 0;
    };
    entries
        .filter(|entry| name_of(&entry.as_ref().unwrap().path()).ends_with(".part"))
        .count()
}

/// ダウンロードの終わりの出来事だけ。
fn finished(events: Vec<SessionEvent>) -> Vec<(&'static str, ModelDownloadResult)> {
    events
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::ModelDownloadFinished { model, result } => {
                Some((model.display_name, result))
            }
            _ => None,
        })
        .collect()
}

#[track_caller]
fn start(session: &mut Session, model: &'static SeparationModel) {
    assert!(
        session.start_model_download(model).is_some(),
        "ダウンロードが始まる"
    );
}

/// 進み具合が `expected` になるまで待つ。 その間に減らないことも確かめる。
#[track_caller]
fn wait_percent(session: &mut Session, seen: &mut u8, expected: u8) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        session.poll();
        let percent = session.model_download().map(|download| download.percent);
        let percent = percent.expect("ダウンロードが動いている");
        assert!(
            percent >= *seen,
            "進み具合が {seen} から {percent} に減った"
        );
        *seen = percent;
        if percent >= expected {
            assert_eq!(percent, expected);
            return;
        }
        assert!(
            Instant::now() < deadline,
            "進み具合が {percent} から {expected} にならない"
        );
        std::thread::yield_now();
    }
}

/// `core.onnx` の半分を受け取った所で、読み込みが止まる返事。
fn stalled_core(transport: &FakeTransport) -> StopHandle {
    let (point, handle) = StopPoint::new();
    transport.reply(
        "core.onnx",
        Reply::steps(
            14,
            vec![
                Step::Data(b"distill".to_vec()),
                Step::Stop(point),
                Step::Data(b"ed core".to_vec()),
            ],
        ),
    );
    handle
}

/// キャンセルの後で、もう一度ダウンロードできる。
#[track_caller]
fn assert_downloads_again(
    session: &mut Session,
    transport: &FakeTransport,
    model: &'static SeparationModel,
) {
    transport.reset();
    start(session, model);
    assert_eq!(
        finished(wait_idle(session)),
        [(model.display_name, ModelDownloadResult::Completed)]
    );
    assert!(session.separation_model_is_downloaded(model));
}

// ---- 通信する場面と接続先 ----

#[test]
fn model_download_is_the_only_time_the_network_is_used() {
    let tmp = TempDir::new("download-network");
    let transport = FakeTransport::new();
    let mut session = session(&tmp, &transport);
    session.start_gpu_probe();
    wait_idle(&mut session);
    session.select_separation_model(FULL);
    session.select_separation_model(DISTILLED);
    place_small_model(&model_dir(&tmp, FULL), FULL);
    session.refresh_separation_models();
    assert_eq!(session.remove_separation_model(FULL), Ok(()));
    wait_idle(&mut session);
    assert_eq!(transport.requests(), Vec::<String>::new());

    start(&mut session, DISTILLED);
    wait_idle(&mut session);
    assert_eq!(transport.requests(), [CORE_URL, DATA_URL]);
}

#[test]
fn model_download_urls_of_the_real_models() {
    let urls: Vec<String> = SEPARATION_MODELS
        .iter()
        .flat_map(|model| model.files.iter().map(move |file| file_url(model, file)))
        .collect();
    assert_eq!(
        urls,
        [
            "https://huggingface.co/musetric/mel-band-roformer-duality-student-onnx/resolve/741b477ba585290d0a5ca6310ad44230be544c62/duality_student_core_t1100.onnx",
            "https://huggingface.co/musetric/mel-band-roformer-duality-student-onnx/resolve/741b477ba585290d0a5ca6310ad44230be544c62/duality_student_core_t1100.onnx.data",
            "https://huggingface.co/audiojs/mel-roformer/resolve/c1aba02c00a0bee852d6754fe6ede8164f90a4b3/mel-roformer.fp16.onnx",
        ]
    );
}

// ---- 進み具合と完了 ----

#[test]
fn model_download_completes_and_progress_does_not_decrease() {
    let tmp = TempDir::new("download-progress");
    let transport = FakeTransport::new();
    let first = stalled_core(&transport);
    let (point, second) = StopPoint::new();
    transport.reply(
        "core.onnx.data",
        Reply::steps(
            19,
            vec![
                Step::Data(b"distilled ".to_vec()),
                Step::Stop(point),
                Step::Data(b"core data".to_vec()),
            ],
        ),
    );
    let (point, verifying) = StopPoint::new();
    let fs = HookFs {
        stop_reading_part: Some(("core.onnx.data.", point)),
        ..HookFs::default()
    };
    let mut session = session_with_fs(&tmp, &transport, fs);
    let mut seen = 0;

    start(&mut session, DISTILLED);
    let rows: Vec<(JobKind, String)> = session
        .jobs()
        .into_iter()
        .map(|job| (job.kind, job.file_name))
        .collect();
    assert_eq!(rows, [(JobKind::DownloadModel, "蒸留版".to_string())]);

    first.wait_arrived();
    // 33 バイトのうち 7 バイト
    wait_percent(&mut session, &mut seen, 21);
    first.release();

    second.wait_arrived();
    // 14 + 10 バイト
    wait_percent(&mut session, &mut seen, 72);
    assert!(model_dir(&tmp, DISTILLED).join("core.onnx").exists());
    session.refresh_separation_models();
    assert!(!session.separation_model_is_downloaded(DISTILLED));
    second.release();

    verifying.wait_arrived();
    // すべて受け取っても、検証が終わるまでは 99
    wait_percent(&mut session, &mut seen, 99);
    assert_eq!(session.jobs().iter().map(|job| job.percent).max(), Some(99));
    verifying.release();

    assert_eq!(
        finished(wait_idle(&mut session)),
        [("蒸留版", ModelDownloadResult::Completed)]
    );
    assert!(session.separation_model_is_downloaded(DISTILLED));
    assert_eq!(session.model_download(), None);
    for name in ["core.onnx", "core.onnx.data"] {
        assert_eq!(
            std::fs::read(model_dir(&tmp, DISTILLED).join(name)).unwrap(),
            small_content(name)
        );
    }
    assert_eq!(part_count(&tmp, DISTILLED), 0);
}

#[test]
fn model_download_starts_only_one_at_a_time() {
    let tmp = TempDir::new("download-one");
    let transport = FakeTransport::new();
    let (point, waiting) = StopPoint::new();
    transport.hold_response("core.onnx", point);
    let mut session = session(&tmp, &transport);
    session.start_gpu_probe();
    wait_idle(&mut session);

    let job = session.start_model_download(DISTILLED);
    assert!(job.is_some());
    waiting.wait_arrived();
    assert_eq!(session.start_model_download(DISTILLED), None);
    assert_eq!(session.start_model_download(FULL), None);
    session.select_separation_model(FULL);
    let download = session.model_download().map(|d| (Some(d.job), d.model.id));
    assert_eq!(download, Some((job, "small-distilled")));
    waiting.release();

    assert_eq!(
        finished(wait_idle(&mut session)),
        [("蒸留版", ModelDownloadResult::Completed)]
    );
    assert_eq!(transport.requests(), [CORE_URL, DATA_URL]);
    assert!(!session.separation_model_is_downloaded(FULL));
    // ダウンロード済みは始めない
    assert_eq!(session.start_model_download(DISTILLED), None);
    start(&mut session, FULL);
    wait_idle(&mut session);
}

#[test]
fn model_download_looks_at_the_disk_before_starting() {
    let tmp = TempDir::new("download-disk");
    let transport = FakeTransport::new();
    let mut session = session(&tmp, &transport);
    // 別のアプリが置いた
    place_small_model(&model_dir(&tmp, FULL), FULL);
    assert_eq!(session.start_model_download(FULL), None);
    assert!(session.separation_model_is_downloaded(FULL));
    assert!(!session.has_running_jobs());
    // 別のアプリが消した
    std::fs::remove_file(model_dir(&tmp, FULL).join("full.onnx")).unwrap();
    start(&mut session, FULL);
    wait_idle(&mut session);
    assert!(session.separation_model_is_downloaded(FULL));
}

#[test]
fn model_download_removes_the_leftovers_of_an_earlier_run() {
    let tmp = TempDir::new("download-leftovers");
    let transport = FakeTransport::new();
    let dir = model_dir(&tmp, FULL);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("full.onnx.999.0.part"), b"half").unwrap();
    let mut session = session(&tmp, &transport);
    start(&mut session, FULL);
    wait_idle(&mut session);
    assert!(session.separation_model_is_downloaded(FULL));
    assert_eq!(part_count(&tmp, FULL), 0);
}

// ---- キャンセル ----

#[test]
fn model_download_can_be_cancelled_while_waiting_for_the_response() {
    let tmp = TempDir::new("download-cancel-response");
    let transport = FakeTransport::new();
    let (point, waiting) = StopPoint::new();
    transport.hold_response("full.onnx", point);
    let mut session = session(&tmp, &transport);
    start(&mut session, FULL);
    waiting.wait_arrived();

    let started = Instant::now();
    session.cancel_job(session.model_download().unwrap().job);
    let events = wait_idle(&mut session);
    assert!(started.elapsed() < STOP_LIMIT, "{:?}", started.elapsed());
    assert_eq!(
        finished(events),
        [("本家版", ModelDownloadResult::Cancelled)]
    );
    assert_eq!(part_count(&tmp, FULL), 0);
    assert!(!session.separation_model_is_downloaded(FULL));
    assert_downloads_again(&mut session, &transport, FULL);
    waiting.release();
}

#[test]
fn model_download_can_be_cancelled_while_the_body_is_stalled() {
    let tmp = TempDir::new("download-cancel-body");
    let transport = FakeTransport::new();
    let stalled = stalled_core(&transport);
    let mut session = session(&tmp, &transport);
    start(&mut session, DISTILLED);
    stalled.wait_arrived();
    wait_percent(&mut session, &mut 0, 21);
    assert_eq!(part_count(&tmp, DISTILLED), 1);

    let started = Instant::now();
    session.cancel_job(session.model_download().unwrap().job);
    let events = wait_idle(&mut session);
    assert!(started.elapsed() < STOP_LIMIT, "{:?}", started.elapsed());
    assert_eq!(
        finished(events),
        [("蒸留版", ModelDownloadResult::Cancelled)]
    );
    assert_eq!(part_count(&tmp, DISTILLED), 0);
    assert!(!session.separation_model_is_downloaded(DISTILLED));
    assert_downloads_again(&mut session, &transport, DISTILLED);
    stalled.release();
}

#[test]
fn model_download_stops_when_the_app_closes_while_the_body_is_stalled() {
    let tmp = TempDir::new("download-close");
    let transport = FakeTransport::new();
    let stalled = stalled_core(&transport);
    let mut session = session(&tmp, &transport);
    start(&mut session, DISTILLED);
    stalled.wait_arrived();
    wait_percent(&mut session, &mut 0, 21);

    let started = Instant::now();
    session.cancel_all_and_wait();
    assert!(started.elapsed() < STOP_LIMIT, "{:?}", started.elapsed());
    assert!(!session.has_running_jobs());
    assert_eq!(part_count(&tmp, DISTILLED), 0);
    stalled.release();
}

#[test]
fn model_download_can_be_cancelled_during_the_verification() {
    let tmp = TempDir::new("download-cancel-verify");
    let transport = FakeTransport::new();
    let (point, verifying) = StopPoint::new();
    let fs = HookFs {
        stop_reading_part: Some(("core.onnx.data.", point)),
        ..HookFs::default()
    };
    let mut session = session_with_fs(&tmp, &transport, fs);
    start(&mut session, DISTILLED);
    verifying.wait_arrived();
    session.cancel_job(session.model_download().unwrap().job);
    verifying.release();
    assert_eq!(
        finished(wait_idle(&mut session)),
        [("蒸留版", ModelDownloadResult::Cancelled)]
    );
    assert_eq!(part_count(&tmp, DISTILLED), 0);
    assert!(!model_dir(&tmp, DISTILLED).join("core.onnx.data").exists());
    assert!(!session.separation_model_is_downloaded(DISTILLED));
    assert_downloads_again(&mut session, &transport, DISTILLED);
}

#[test]
fn model_download_can_be_cancelled_while_checking_a_file_it_already_has() {
    let tmp = TempDir::new("download-cancel-check");
    let transport = FakeTransport::new();
    let dir = model_dir(&tmp, DISTILLED);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("core.onnx"), small_content("core.onnx")).unwrap();
    let (point, checking) = StopPoint::new();
    let fs = HookFs {
        stop_reading_file: Some(("core.onnx", point)),
        ..HookFs::default()
    };
    let mut session = session_with_fs(&tmp, &transport, fs);
    start(&mut session, DISTILLED);
    checking.wait_arrived();
    session.cancel_job(session.model_download().unwrap().job);
    checking.release();
    assert_eq!(
        finished(wait_idle(&mut session)),
        [("蒸留版", ModelDownloadResult::Cancelled)]
    );
    assert_eq!(transport.requests(), Vec::<String>::new());
    assert!(dir.join("core.onnx").exists());
}

#[test]
fn model_download_cancelled_after_the_file_is_in_place_is_completed() {
    let tmp = TempDir::new("download-cancel-late");
    let transport = FakeTransport::new();
    let (point, renamed) = StopPoint::new();
    let fs = HookFs {
        stop_after_rename: Some(("full.onnx", point)),
        ..HookFs::default()
    };
    let mut session = session_with_fs(&tmp, &transport, fs);
    start(&mut session, FULL);
    renamed.wait_arrived();
    session.cancel_job(session.model_download().unwrap().job);
    renamed.release();
    assert_eq!(
        finished(wait_idle(&mut session)),
        [("本家版", ModelDownloadResult::Completed)]
    );
    assert!(session.separation_model_is_downloaded(FULL));
}

// ---- 失敗 ----

/// `FULL` のダウンロードが `expected` で終わり、何も残らない。
#[track_caller]
fn assert_fails(label: &str, tmp: &TempDir, session: &mut Session, expected: ModelDownloadFailure) {
    assert!(session.start_model_download(FULL).is_some(), "{label}");
    assert_eq!(
        finished(wait_idle(session)),
        [("本家版", ModelDownloadResult::Failed(expected))],
        "{label}"
    );
    assert_eq!(part_count(tmp, FULL), 0, "{label}");
    assert!(!model_dir(tmp, FULL).join("full.onnx").exists(), "{label}");
    assert!(!session.separation_model_is_downloaded(FULL), "{label}");
    assert_eq!(session.model_download(), None, "{label}");
}

#[test]
fn model_download_failures_from_the_transport() {
    use ModelDownloadFailure::{BadResponse, Connection, Corrupted, NotFound};

    let half = || Step::Data(b"full ".to_vec());
    let cases = [
        (
            "unreachable",
            Reply::Fail(TransportError::Connection),
            Connection,
        ),
        ("no file", Reply::Fail(TransportError::NotFound), NotFound),
        (
            "other response",
            Reply::Fail(TransportError::BadResponse),
            BadResponse,
        ),
        (
            "cut off",
            Reply::steps(10, vec![half(), Step::Break]),
            Connection,
        ),
        (
            "shorter than announced",
            Reply::steps(10, vec![half()]),
            Connection,
        ),
        ("one byte short", Reply::ok(b"full mode"), Corrupted),
        ("one byte long", Reply::ok(b"full model!"), Corrupted),
        (
            "short without a length",
            Reply::Body {
                content_length: None,
                steps: vec![half()],
            },
            Corrupted,
        ),
        ("other content", Reply::ok(b"FULL MODEL"), Corrupted),
        ("panic", Reply::Panic, BadResponse),
    ];
    for (label, reply, expected) in cases {
        let tmp = TempDir::new("download-fail");
        let transport = FakeTransport::new();
        transport.reply("full.onnx", reply);
        let mut session = session(&tmp, &transport);
        assert_fails(label, &tmp, &mut session, expected);
    }
}

#[test]
fn model_download_failures_while_writing() {
    let cases = [
        (
            "create",
            HookFs {
                fail_create: true,
                ..HookFs::default()
            },
        ),
        (
            "write",
            HookFs {
                fail_write: true,
                ..HookFs::default()
            },
        ),
    ];
    for (label, fs) in cases {
        let tmp = TempDir::new("download-fail-write");
        let mut session = session_with_fs(&tmp, &FakeTransport::new(), fs);
        assert_fails(label, &tmp, &mut session, ModelDownloadFailure::Write);
    }
}

#[test]
fn model_download_reports_a_job_thread_that_cannot_start() {
    let tmp = TempDir::new("download-fail-spawn");
    let mut session = session(&tmp, &FakeTransport::new());
    session.job_host().fail_next_spawn();
    assert_fails(
        "spawn",
        &tmp,
        &mut session,
        ModelDownloadFailure::BadResponse,
    );
}

#[test]
fn model_download_again_takes_only_the_files_that_are_not_right() {
    for (label, corrupt_first, requested, resumed_percent) in [
        // 1 つ目の 14 バイトは済んでいる
        ("second only", false, vec![DATA_URL], 42),
        ("both", true, vec![CORE_URL, DATA_URL], 0),
    ] {
        let tmp = TempDir::new("download-retry");
        let transport = FakeTransport::new();
        transport.reply("core.onnx.data", Reply::Fail(TransportError::Connection));
        let mut session = session(&tmp, &transport);
        start(&mut session, DISTILLED);
        wait_idle(&mut session);
        let core = model_dir(&tmp, DISTILLED).join("core.onnx");
        assert!(core.exists(), "{label}");
        if corrupt_first {
            // 大きさは同じで、中身が違う
            std::fs::write(&core, b"DISTILLED CORE").unwrap();
        }

        transport.reset();
        let (point, waiting) = StopPoint::new();
        transport.hold_response(
            if corrupt_first {
                "core.onnx"
            } else {
                "core.onnx.data"
            },
            point,
        );
        let before = transport.requests().len();
        start(&mut session, DISTILLED);
        waiting.wait_arrived();
        wait_percent(&mut session, &mut 0, resumed_percent);
        waiting.release();
        assert_eq!(
            finished(wait_idle(&mut session)),
            [("蒸留版", ModelDownloadResult::Completed)],
            "{label}"
        );
        assert_eq!(transport.requests()[before..], requested, "{label}");
    }
}

// ---- プロジェクトの差し替え ----

/// `done` が成り立つまで `poll` し、出来事を `events` に足す。
#[track_caller]
fn poll_until(
    session: &mut Session,
    events: &mut Vec<SessionEvent>,
    done: impl Fn(&Session, &[SessionEvent]) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        events.extend(session.poll());
        if done(session, events) {
            return;
        }
        assert!(Instant::now() < deadline, "差し替えが終わらない");
        std::thread::yield_now();
    }
}

#[test]
fn model_download_continues_across_a_new_project() {
    let tmp = TempDir::new("download-new-project");
    let transport = FakeTransport::new();
    let (point, waiting) = StopPoint::new();
    transport.hold_response("full.onnx", point);
    let mut session = session(&tmp, &transport);
    start(&mut session, FULL);
    waiting.wait_arrived();
    assert!(session.new_project());
    waiting.release();
    assert_eq!(
        finished(wait_idle(&mut session)),
        [("本家版", ModelDownloadResult::Completed)]
    );
    assert!(session.separation_model_is_downloaded(FULL));
}

#[test]
fn model_download_continues_when_a_project_is_opened() {
    let tmp = TempDir::new("download-open");
    let transport = FakeTransport::new();
    let (point, waiting) = StopPoint::new();
    transport.hold_response("full.onnx", point);
    let mut session = session(&tmp, &transport);
    let project = tmp.path().join("p.voxproj");
    assert!(session.save_project(
        project.clone(),
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false
    ));
    let mut events = Vec::new();
    poll_until(&mut session, &mut events, |session, _| !session.is_saving());

    start(&mut session, FULL);
    waiting.wait_arrived();
    assert!(session.open_project(project).is_some());
    poll_until(&mut session, &mut events, |_, events| {
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::ProjectOpened { .. }))
    });
    waiting.release();
    events.extend(wait_idle(&mut session));
    assert_eq!(
        finished(events),
        [("本家版", ModelDownloadResult::Completed)]
    );
    assert!(session.separation_model_is_downloaded(FULL));
}

#[test]
fn model_download_continues_across_a_recovery() {
    let tmp = TempDir::new("download-recover");
    let root = tmp.path().join("autosave");
    // 音源は書き手の一時フォルダにあるので、書き手は最後まで持つ
    let mut writer = Writer::new();
    writer.leftover(&root, "1000-42", 1000, None);
    let transport = FakeTransport::new();
    let (point, waiting) = StopPoint::new();
    transport.hold_response("full.onnx", point);
    let mut session = session(&tmp, &transport);
    let mut autosave = AutosaveSession::start(
        root,
        FakeClock::new(0) as Arc<dyn Clock>,
        ScriptAutosaveFs::new() as Arc<dyn AutosaveFs>,
        PID,
    );
    let leftovers = autosave.scan_leftovers();
    session.attach_autosave(autosave);

    start(&mut session, FULL);
    waiting.wait_arrived();
    assert!(session.recover(&leftovers[0]).is_some());
    let mut events = Vec::new();
    poll_until(&mut session, &mut events, |session, events| {
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::ProjectRecovered { .. }))
            && !session.recovery_in_progress()
            && !session.leftover_cleanup_running()
            && !session.autosave_in_flight()
    });
    assert_eq!(session.document().tracks().len(), 2);
    waiting.release();
    events.extend(wait_idle(&mut session));
    assert_eq!(
        finished(events),
        [("本家版", ModelDownloadResult::Completed)]
    );
    assert!(session.separation_model_is_downloaded(FULL));
}

#[test]
fn model_download_events_are_not_lost_when_a_held_project_replaces() {
    let tmp = TempDir::new("download-held-open");
    let transport = FakeTransport::new();
    let (point, waiting) = StopPoint::new();
    transport.hold_response("full.onnx", point);
    let mut session = session(&tmp, &transport);
    let project = tmp.path().join("p.voxproj");
    assert!(session.save_project(
        project.clone(),
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false
    ));
    let mut events = Vec::new();
    poll_until(&mut session, &mut events, |session, _| !session.is_saving());
    // アプリと同じく、差し替えを保留して `replace_now` で切り替える
    session.hold_replacement(true);
    assert!(session.open_project(project).is_some());
    poll_until(&mut session, &mut events, |session, _| {
        session.has_pending_replacement()
    });

    start(&mut session, FULL);
    waiting.wait_arrived();
    session.cancel_job(session.model_download().unwrap().job);
    events.clear();
    poll_until(&mut session, &mut events, |session, _| {
        !session.has_running_jobs()
    });
    session.report_unusable_model(DISTILLED, ModelCheck::Removed);
    assert_eq!(finished(events), [], "終わりの出来事は持ち越されている");
    let replaced = session.replace_now();
    assert!(
        replaced
            .iter()
            .any(|event| matches!(event, SessionEvent::ProjectOpened { .. }))
    );
    let next = session.poll();
    assert!(next.contains(&SessionEvent::SeparationModelBroken {
        model: DISTILLED,
        removed: true
    }));
    assert_eq!(finished(next), [("本家版", ModelDownloadResult::Cancelled)]);
    waiting.release();
}

#[test]
fn model_download_cancellation_is_not_lost_by_a_new_project() {
    let tmp = TempDir::new("download-cancel-new-project");
    let transport = FakeTransport::new();
    let (point, waiting) = StopPoint::new();
    transport.hold_response("full.onnx", point);
    let mut session = session(&tmp, &transport);
    start(&mut session, FULL);
    waiting.wait_arrived();
    session.cancel_job(session.model_download().unwrap().job);
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while session.has_running_jobs() {
        events.extend(session.poll());
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    // 終わりの出来事は、次の `poll` まで持ち越されている
    assert_eq!(finished(events), []);
    assert!(session.new_project());
    assert_eq!(
        finished(session.poll()),
        [("本家版", ModelDownloadResult::Cancelled)]
    );
    waiting.release();
}
