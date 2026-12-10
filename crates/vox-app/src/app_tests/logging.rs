//! ログのテスト (feature doc f013 の L6 のうち vox-app が書く E1・E6 と、vox-app から vox-core の出来事まで 1 本の
//! ファイルに届くこと、L9)。
//!
//! 期待値は literal。 ログのフォルダは一時フォルダで、`%LOCALAPPDATA%` には書かない。 全体の購読者は設定せず、テストの
//! スレッドだけの購読者 (`tracing::dispatcher::set_default`) を使う。

use vox_core::SystemClock;
use vox_core::logging::Logging;

use super::*;
use crate::startup;

/// 行を書き終えるのを待つ上限。 止まったテストを失敗させるためだけに使う。
const FLUSH_LIMIT: Duration = Duration::from_secs(10);

/// 一時フォルダ `dir` をログのフォルダにしてログを始める。
fn start_in(dir: &Path, pid: u32) -> Logging {
    startup::start_logging(dir.to_path_buf(), &SystemClock::new(), pid)
}

/// 行を書き終えるのを待ち、今回のログファイルの中身を返す。 ファイルがなければ空の文字列。
fn written(logging: &Logging, dir: &Path) -> String {
    assert!(logging.flush(FLUSH_LIMIT), "行を書き終える");
    std::fs::read_to_string(dir.join(logging.file_name())).unwrap_or_default()
}

/// 本文に `message` を含む行。
fn lines_with<'a>(text: &'a str, message: &str) -> Vec<&'a str> {
    text.lines().filter(|line| line.contains(message)).collect()
}

/// 画面に描かれたすべての文 (並べ替えて、同じ時点どうしを比べられるようにする)。
fn sorted_texts(fixture: &Fixture) -> Vec<String> {
    let mut texts = fixture.painted_texts();
    texts.sort();
    texts
}

#[test]
fn e1_started_and_exited_lines_carry_the_version_and_pid() {
    let dir = TempDir::new("log-e1");
    // まだないフォルダをログのフォルダにする (L1: フォルダが作られ、ファイルが 1 つでき、起動の行が書かれる)
    let log_dir = dir.path().join("logs");
    assert!(!log_dir.exists());
    let logging = start_in(&log_dir, 4242);
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    startup::log_started(4242);
    startup::log_exited(4242);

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
    assert!(started[0].contains("version=0.1.0"), "{}", started[0]);
    assert!(started[0].contains("pid=4242"), "{}", started[0]);
    let exited = lines_with(&text, "app exited");
    assert_eq!(exited.len(), 1, "終了の行は 1 行: {text}");
    assert!(exited[0].contains(" INFO "), "{}", exited[0]);
    assert!(exited[0].contains("version=0.1.0"), "{}", exited[0]);
    assert!(exited[0].contains("pid=4242"), "{}", exited[0]);
}

#[test]
fn e6_a_message_in_the_error_window_is_logged_once() {
    let dir = TempDir::new("log-e6");
    let logging = start_in(dir.path(), 4242);
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    let mut fixture = Fixture::new("log-e6-app");
    let path = broken_wav(&fixture);
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs();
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
