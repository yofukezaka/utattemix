//! ログのテスト (feature doc f013 の L6 のうち vox-app が書く E1・E6 と、vox-app から vox-core の出来事まで 1 本の
//! ファイルに届くこと、L9)。
//!
//! 期待値は literal。 ログのフォルダは一時フォルダで、`%LOCALAPPDATA%` には書かない。 全体の購読者は設定せず、テストの
//! スレッドだけの購読者 (`tracing::dispatcher::set_default`) を使う。
//! 購読者を設定する前に `keep_interest_dispatch` を呼び、購読者のない Dispatch を生かし続ける。
//! 購読者のない別のスレッドが先に出力箇所を通ったときに、callsite の interest が never にキャッシュされて
//! 行を取りこぼさないためである (f026)。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use vox_core::SystemClock;
use vox_core::logging::Logging;

use super::*;
use crate::log_bridge::EframeStorageLog;
use crate::startup;

/// 行を書き終えるのを待つ上限。 止まったテストを失敗させるためだけに使う。
const FLUSH_LIMIT: Duration = Duration::from_secs(10);

/// 一時フォルダ `dir` をログのフォルダにしてログを始める。
pub(super) fn start_in(dir: &Path, pid: u32) -> Logging {
    startup::start_logging(dir.to_path_buf(), &SystemClock::new(), pid)
}

/// 行を書き終えるのを待ち、今回のログファイルの中身を返す。 ファイルがなければ空の文字列。
pub(super) fn written(logging: &Logging, dir: &Path) -> String {
    assert!(logging.flush(FLUSH_LIMIT), "行を書き終える");
    std::fs::read_to_string(dir.join(logging.file_name())).unwrap_or_default()
}

/// 本文に `message` を含む行。
pub(super) fn lines_with<'a>(text: &'a str, message: &str) -> Vec<&'a str> {
    text.lines().filter(|line| line.contains(message)).collect()
}

/// 画面に描かれたすべての文 (並べ替えて、同じ時点どうしを比べられるようにする)。
fn sorted_texts(fixture: &Fixture) -> Vec<String> {
    let mut texts = fixture.painted_texts();
    texts.sort();
    texts
}

// ---- f026: 購読者のない別のスレッドが先に通った出力箇所 ----

static KEEP_INTEREST_DISPATCH: OnceLock<tracing::Dispatch> = OnceLock::new();
static KEEP_INTEREST_CREATED: AtomicUsize = AtomicUsize::new(0);

/// 購読者のない `Dispatch` を 1 つ作り、捨てずに持ち続ける。 ログを読むテストは、スレッドだけの購読者を設定する
/// 前に呼ぶ。 テストの購読者の `Dispatch` が生きている間は、生きている `Dispatch` が 2 つ以上になり、tracing-core の
/// callsite の interest は全 `Dispatch` を合わせて決まる (never と always の `and` は sometimes)。 購読者のない別の
/// スレッドが先に出力箇所を通っても、interest が never にキャッシュされず、行を取りこぼさない (f026)。
pub(super) fn keep_interest_dispatch() -> &'static tracing::Dispatch {
    KEEP_INTEREST_DISPATCH.get_or_init(|| {
        KEEP_INTEREST_CREATED.fetch_add(1, Ordering::SeqCst);
        tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new())
    })
}

/// `keep_interest_dispatch` が `Dispatch` を作った回数 (テスト用)。
fn keep_interest_created() -> usize {
    KEEP_INTEREST_CREATED.load(Ordering::SeqCst)
}

fn interest_probe(n: u32) {
    tracing::info!(n, "f026 interest probe app");
}

#[test]
fn f026_a_line_first_passed_by_a_thread_without_a_subscriber_is_still_read_in_the_app() {
    let dir = TempDir::new("log-f026");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());

    // 購読者のない別のスレッドが、出力箇所を先に通って終わる
    std::thread::spawn(|| interest_probe(0)).join().unwrap();
    for n in 1..=3 {
        interest_probe(n);
    }
    let text = written(&logging, dir.path());
    drop(guard);

    let lines = lines_with(&text, "f026 interest probe app");
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].contains("n=1"), "{}", lines[0]);
    assert!(lines[1].contains("n=2"), "{}", lines[1]);
    assert!(lines[2].contains("n=3"), "{}", lines[2]);
}

#[test]
fn f026_keep_interest_dispatch_creates_one_dispatch_in_the_app() {
    let first = keep_interest_dispatch();
    let second = keep_interest_dispatch();

    assert!(std::ptr::eq(first, second));
    assert_eq!(keep_interest_created(), 1);
}

#[test]
fn e1_started_and_exited_lines_carry_the_version_and_pid() {
    let dir = TempDir::new("log-e1");
    // まだないフォルダをログのフォルダにする (L1: フォルダが作られ、ファイルが 1 つでき、起動の行が書かれる)
    let log_dir = dir.path().join("logs");
    assert!(!log_dir.exists());
    let logging = start_in(&log_dir, 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    startup::log_started(4242);
    startup::log_exited(4242);

    // 版は literal の例外。 版を上げるたびに落ちないよう、`tests/exe_properties.rs` と同じくパッケージの版と比べる
    let version_field = concat!("version=", env!("CARGO_PKG_VERSION"));
    let text = written(&logging, &log_dir);
    assert!(log_dir.is_dir(), "ログのフォルダが作られる");
    let files: Vec<String> = std::fs::read_dir(&log_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.len(), 1, "ファイルはちょうど 1 つ: {files:?}");
    assert!(files[0].ends_with("-4242.log"), "{}", files[0]);
    let started = lines_with(&text, "app started");
    assert_eq!(started.len(), 1, "起動の行は 1 行: {text}");
    assert!(started[0].contains(" INFO "), "{}", started[0]);
    assert!(started[0].contains(version_field), "{}", started[0]);
    assert!(started[0].contains("pid=4242"), "{}", started[0]);
    assert!(started[0].contains("utattemix::startup"), "{}", started[0]);
    let exited = lines_with(&text, "app exited");
    assert_eq!(exited.len(), 1, "終了の行は 1 行: {text}");
    assert!(exited[0].contains(" INFO "), "{}", exited[0]);
    assert!(exited[0].contains(version_field), "{}", exited[0]);
    assert!(exited[0].contains("pid=4242"), "{}", exited[0]);
}

#[test]
fn e6_a_message_in_the_error_window_is_logged_once() {
    let dir = TempDir::new("log-e6");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    let mut fixture = Fixture::new("log-e6-app");
    let path = broken_wav(&fixture);
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.error_messages(), vec![E1_MESSAGE.to_string()]);

    let text = written(&logging, dir.path());
    let shown = lines_with(&text, "error shown");
    assert_eq!(
        shown.len(),
        1,
        "「エラー」ウィンドウの文の行は 1 行: {text}"
    );
    assert!(shown[0].contains(" WARN "), "{}", shown[0]);
    assert!(shown[0].contains(E1_MESSAGE), "{}", shown[0]);
}

#[test]
fn l9_the_app_runs_when_the_log_folder_cannot_be_created() {
    // ログなしの同じ時点の画面 (全体の購読者も、このスレッドの購読者もない)
    let mut baseline = Fixture::new("log-l9-baseline");
    for _ in 0..3 {
        baseline.harness.step();
    }
    let expected = sorted_texts(&baseline);

    // ファイルと同名の場所をログのフォルダにする (フォルダを作れない)
    let blocked_parent = TempDir::new("log-l9");
    let blocked = blocked_parent.write("blocked", b"not a folder");
    let logging = start_in(&blocked, 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    let mut fixture = Fixture::new("log-l9-app");
    for _ in 0..3 {
        fixture.harness.step();
    }
    assert!(fixture.error_messages().is_empty());
    assert!(!fixture.has_label("エラー"));
    assert_eq!(sorted_texts(&fixture), expected);

    // ログが書けなくても、ほかの処理の結果は変わらない
    let good = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.load(&good);
    assert_eq!(fixture.track_count(), 1);
    assert!(fixture.error_messages().is_empty());

    // 行はすべて捨てられ、フォルダの場所のファイルは変わらない
    assert!(logging.flush(FLUSH_LIMIT));
    assert_eq!(std::fs::read(&blocked).unwrap(), b"not a folder");
}

#[test]
fn l9_the_screen_is_the_same_when_the_log_folder_can_be_created() {
    // ログなしの同じ時点の画面 (全体の購読者も、このスレッドの購読者もない)
    let mut baseline = Fixture::new("log-l9-ok-baseline");
    for _ in 0..3 {
        baseline.harness.step();
    }
    let expected = sorted_texts(&baseline);

    // 作れるフォルダをログのフォルダにする
    let parent = TempDir::new("log-l9-ok");
    let log_dir = parent.path().join("logs");
    let logging = start_in(&log_dir, 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    let mut fixture = Fixture::new("log-l9-ok-app");
    for _ in 0..3 {
        fixture.harness.step();
    }
    assert!(fixture.error_messages().is_empty());
    assert!(!fixture.has_label("エラー"));
    assert_eq!(sorted_texts(&fixture), expected);

    // ログのフォルダは本当に作られている (作れない側との差)
    assert!(logging.flush(FLUSH_LIMIT));
    assert!(log_dir.is_dir(), "ログのフォルダが作られる");
}

#[test]
fn l6_one_session_writes_the_core_events_into_the_same_file() {
    let dir = TempDir::new("log-l6");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    let mut fixture = Fixture::new("log-l6-app");
    let good = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.load(&good);
    assert_eq!(fixture.track_count(), 1);

    let text = written(&logging, dir.path());
    assert_eq!(lines_with(&text, "job started").len(), 1, "{text}");
    assert_eq!(lines_with(&text, "job completed").len(), 1, "{text}");
    // 読み込んだ音源のサンプルレートに合わせて、出力のストリームは開き直されることがある (1 行以上)
    let opened = lines_with(&text, "output stream opened");
    assert!(!opened.is_empty(), "{text}");
    assert!(
        opened[0].contains("device=Speakers (Test)"),
        "{}",
        opened[0]
    );
}

// ---- f153: 起動の失敗と panic のログ ----

/// ログを始めて購読者を設定し、`finish` を呼ぶ。 書かれたすべての行と、`finish` の戻り値を返す。
fn finish_with(
    result: eframe::Result,
    pid: u32,
    log_started: bool,
) -> (Vec<String>, eframe::Result) {
    let dir = TempDir::new("log-f153");
    let logging = start_in(dir.path(), pid);
    let file_name = logging.file_name().to_string();
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    if log_started {
        startup::log_started(pid);
    }
    // 画面が出る前の失敗のメッセージは、`irreversible_hints.rs` で確かめる。 ここでは本物の画面を出さない
    let returned = startup::finish(
        startup::FinishedRun {
            result,
            app_created: false,
        },
        pid,
        logging.into_guard(),
        &dir.path().join(&file_name),
        |_, _| {},
    );
    drop(guard);
    let text = std::fs::read_to_string(dir.path().join(file_name)).unwrap_or_default();
    (text.lines().map(str::to_string).collect(), returned)
}

#[test]
fn a_startup_failure_writes_the_error_and_keeps_the_failing_result() {
    let failure = eframe::Error::AppCreation("no window could be made".into());

    let (lines, returned) = finish_with(Err(failure), 4242, true);

    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].contains("app started"), "{}", lines[0]);
    assert!(lines[1].contains(" ERROR "), "{}", lines[1]);
    assert!(lines[1].contains("app failed to start"), "{}", lines[1]);
    assert!(
        lines[1].contains("app creation error: no window could be made"),
        "{}",
        lines[1]
    );
    assert!(lines[2].contains("app exited"), "{}", lines[2]);
    assert!(
        matches!(&returned, Err(eframe::Error::AppCreation(error)) if error.to_string() == "no window could be made"),
        "{returned:?}"
    );
}

/// 本番と同じフック (`panic_log::install`) を、プロセスで 1 回だけ入れる。 待ちの対象には、このテスト用に作ったログの `flusher` を渡す。
fn install_panic_hook_once() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        let dir = TempDir::new("log-f153-hook");
        let logging = start_in(dir.path(), 1);
        vox_core::panic_log::install(logging.flusher());
    });
}

#[test]
fn normal_use_writes_no_extra_lines() {
    install_panic_hook_once();

    let (lines, returned) = finish_with(Ok(()), 4242, true);

    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("app started"), "{}", lines[0]);
    assert!(lines[1].contains("app exited"), "{}", lines[1]);
    assert!(returned.is_ok());
}

// ---- f174: eframe の保存の失敗の受け渡し (L1、L3) ----

/// `log` の記録を 1 つ作り、受け手の `log` を直接呼ぶ。 全体の受け手はプロセス全体で 1 つなので、設定しない。
fn send_record(target: &str, level: log::Level, message: &str) {
    log::Log::log(
        &EframeStorageLog,
        &log::Record::builder()
            .target(target)
            .level(level)
            .args(format_args!("{message}"))
            .build(),
    );
}

#[test]
fn l1_warnings_and_errors_of_the_eframe_storage_are_written_with_their_level_and_text() {
    let dir = TempDir::new("log-f174-l1");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    send_record(
        "eframe::native::file_storage",
        log::Level::Warn,
        "Failed to parse RON: 1:1: Expected opening `{`",
    );
    send_record(
        "eframe::native::file_storage",
        log::Level::Error,
        "Failed to create file window_layout.ron: access denied",
    );

    let text = written(&logging, dir.path());
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].contains(" WARN "), "{}", lines[0]);
    assert!(
        lines[0].contains("Failed to parse RON: 1:1: Expected opening `{`"),
        "{}",
        lines[0]
    );
    assert!(lines[1].contains(" ERROR "), "{}", lines[1]);
    assert!(
        lines[1].contains("Failed to create file window_layout.ron: access denied"),
        "{}",
        lines[1]
    );
}

/// 受け手は、eframe の非公開のモジュールの名前をターゲットとして待つ。 `storage_dir` はそのモジュールの関数の再公開
/// なので、eframe の版を上げてモジュールが移ると、ここで分かる。
#[test]
fn l1_the_eframe_storage_module_is_where_the_bridge_expects_it() {
    assert_eq!(
        std::any::type_name_of_val(&eframe::storage_dir),
        "eframe::native::file_storage::storage_dir"
    );
}

#[test]
fn l3_lower_levels_and_other_targets_are_not_written() {
    let dir = TempDir::new("log-f174-l3");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    for level in [log::Level::Info, log::Level::Debug, log::Level::Trace] {
        send_record("eframe::native::file_storage", level, "lower level");
    }
    for target in [
        "eframe",
        "eframe::native",
        "eframe::native::file_storage::x",
        "winit",
        "wgpu_core",
    ] {
        for level in [log::Level::Error, log::Level::Warn] {
            send_record(target, level, "other target");
        }
    }
    tracing::warn!("sentinel");

    let text = written(&logging, dir.path());
    // ログが書かれていることを確かめたうえで、ほかの行がないことを確かめる
    assert_eq!(lines_with(&text, "sentinel").len(), 1, "{text}");
    assert_eq!(text.lines().count(), 1, "{text}");
}
