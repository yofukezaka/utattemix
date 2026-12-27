//! ログの専用のスレッドと購読者のテスト (feature doc f013 の L1〜L5・L7 と、失敗しても止まらないこと)。
//! 期待値は literal。 ファイルを書くテストは、テストごとの一時フォルダを使い `%LOCALAPPDATA%` に書かない。
//! 全体の購読者は設定せず、テストのスレッドだけの購読者 (`set_default`) を使う。
//! 購読者を設定する前に `keep_interest_dispatch` を呼び、購読者のない Dispatch を生かし続ける。
//! 購読者のない別のスレッドが先に出力箇所を通ったときに、callsite の interest が never にキャッシュされて
//! 行を取りこぼさないためである (f026)。

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::logging::{LogFs, Logging, RealLogFs, inherit, log_dir_under, panic_message, start};
use crate::test_doubles::clock::FakeClock;
use crate::test_support::{TempDir, keep_interest_created, keep_interest_dispatch};

const FLUSH_LIMIT: Duration = Duration::from_secs(10);

/// 壁時計が `wall_ns`、プロセス ID が `pid` のときに、実際のファイル操作でログを始める。
fn start_real(dir: &Path, wall_ns: i128, pid: u32) -> Logging {
    let clock = FakeClock::new(wall_ns);
    start(dir.to_path_buf(), &*clock, pid, Arc::new(RealLogFs))
}

/// ログのフォルダの下の名前 (文字列順)。 フォルダがなければ空。
fn names_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// ログファイルの中身。 なければ空の文字列。
fn text_of(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_default()
}

/// ログファイルの大きさ。 なければ 0。
fn len_of(dir: &Path, name: &str) -> u64 {
    std::fs::metadata(dir.join(name)).map_or(0, |metadata| metadata.len())
}

/// `1000-1.log`、`1001-1.log`、… (名前の Unix ミリ秒が 1 ずつ大きい) を `count` 個作る。
fn seed_numbered_files(dir: &Path, count: u32) {
    std::fs::create_dir_all(dir).unwrap();
    for index in 0..count {
        std::fs::write(dir.join(format!("{}-1.log", 1000 + index)), b"old\n").unwrap();
    }
}

fn line_count(text: &str) -> usize {
    text.lines().count()
}

// ---- f026: 購読者のない別のスレッドが先に通った出力箇所 ----

fn interest_probe(n: u32) {
    tracing::info!(n, "f026 interest probe core");
}

#[test]
fn f026_a_line_first_passed_by_a_thread_without_a_subscriber_is_still_read() {
    let temp = TempDir::new("log-f026");
    let dir = temp.path().join("logs");
    let logging = start_real(&dir, 1_700_000_000_000_000_000, 4242);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());

    // 購読者のない別のスレッドが、出力箇所を先に通って終わる
    std::thread::spawn(|| interest_probe(0)).join().unwrap();
    for n in 1..=3 {
        interest_probe(n);
    }
    let flushed = logging.flush(FLUSH_LIMIT);
    drop(guard);

    assert!(flushed);
    let text = text_of(&dir, logging.file_name());
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("f026 interest probe core"))
        .collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].contains("n=1"), "{}", lines[0]);
    assert!(lines[1].contains("n=2"), "{}", lines[1]);
    assert!(lines[2].contains("n=3"), "{}", lines[2]);
}

#[test]
fn f026_keep_interest_dispatch_creates_one_dispatch_however_many_times_it_is_called() {
    let first = keep_interest_dispatch();
    let second = keep_interest_dispatch();

    assert!(std::ptr::eq(first, second));
    assert_eq!(keep_interest_created(), 1);
}

// ---- L2: 既定のログのフォルダ ----

#[test]
fn l2_log_dir_uses_local_app_data_when_it_has_a_value() {
    let dir = log_dir_under(Some(OsString::from("X:\\data")), Path::new("T:\\tmp"));

    assert_eq!(dir, PathBuf::from("X:\\data\\Utattemix\\logs"));
}

#[test]
fn l2_log_dir_falls_back_to_the_temp_dir_when_the_value_is_empty_or_missing() {
    let empty = log_dir_under(Some(OsString::new()), Path::new("T:\\tmp"));
    let missing = log_dir_under(None, Path::new("T:\\tmp"));

    assert_eq!(empty, PathBuf::from("T:\\tmp\\Utattemix\\logs"));
    assert_eq!(missing, PathBuf::from("T:\\tmp\\Utattemix\\logs"));
}

// ---- L1: フォルダの作成とファイル名 ----

#[test]
fn l1_start_creates_the_folder_and_one_log_file() {
    let temp = TempDir::new("log-l1");
    let dir = temp.path().join("logs");
    assert!(!dir.exists(), "始める前はフォルダがない");

    let logging = start_real(&dir, 1_700_000_000_123_456_789, 4242);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    let flushed = logging.flush(FLUSH_LIMIT);
    drop(guard);

    assert!(flushed);
    assert_eq!(logging.file_name(), "1700000000123-4242.log");
    assert_eq!(names_in(&dir), vec!["1700000000123-4242.log".to_string()]);
    let text = text_of(&dir, "1700000000123-4242.log");
    assert!(text.contains(" INFO "), "{text}");
    assert!(text.contains("hello"), "{text}");
    assert_eq!(line_count(&text), 1, "{text}");
}

#[test]
fn l1_start_uses_an_existing_folder() {
    let temp = TempDir::new("log-l1-existing");
    let dir = temp.path().join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("keep.txt"), b"kept").unwrap();

    let logging = start_real(&dir, 1_700_000_000_123_456_789, 4242);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    let flushed = logging.flush(FLUSH_LIMIT);
    drop(guard);

    assert!(flushed);
    assert_eq!(
        names_in(&dir),
        vec!["1700000000123-4242.log".to_string(), "keep.txt".to_string()]
    );
    assert_eq!(text_of(&dir, "keep.txt"), "kept");
    assert!(text_of(&dir, "1700000000123-4242.log").contains("hello"));
}

// ---- L3: 件数の上限 ----

/// 今回 (`9000-7.log`) を始めて 1 行書き、書き終えた後のフォルダの名前を返す。
fn names_after_start_with(existing: u32) -> Vec<String> {
    let temp = TempDir::new("log-l3");
    let dir = temp.path().join("logs");
    seed_numbered_files(&dir, existing);

    let logging = start_real(&dir, 9_000_000_000, 7);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    assert!(logging.flush(FLUSH_LIMIT));
    drop(guard);

    names_in(&dir)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_string()).collect()
}

#[test]
fn l3_pruning_keeps_ten_files_including_the_new_one() {
    // 8 個: 今回を含めて 9 個。 何も消えない
    assert_eq!(
        names_after_start_with(8),
        names(&[
            "1000-1.log",
            "1001-1.log",
            "1002-1.log",
            "1003-1.log",
            "1004-1.log",
            "1005-1.log",
            "1006-1.log",
            "1007-1.log",
            "9000-7.log",
        ])
    );
    // 9 個: 今回を含めて 10 個。 何も消えない
    assert_eq!(
        names_after_start_with(9),
        names(&[
            "1000-1.log",
            "1001-1.log",
            "1002-1.log",
            "1003-1.log",
            "1004-1.log",
            "1005-1.log",
            "1006-1.log",
            "1007-1.log",
            "1008-1.log",
            "9000-7.log",
        ])
    );
    // 10 個: 今回を含めて 10 個。 "1000-1.log" だけ消える
    assert_eq!(
        names_after_start_with(10),
        names(&[
            "1001-1.log",
            "1002-1.log",
            "1003-1.log",
            "1004-1.log",
            "1005-1.log",
            "1006-1.log",
            "1007-1.log",
            "1008-1.log",
            "1009-1.log",
            "9000-7.log",
        ])
    );
    // 11 個: 今回を含めて 10 個。 "1000-1.log" と "1001-1.log" が消える
    assert_eq!(
        names_after_start_with(11),
        names(&[
            "1002-1.log",
            "1003-1.log",
            "1004-1.log",
            "1005-1.log",
            "1006-1.log",
            "1007-1.log",
            "1008-1.log",
            "1009-1.log",
            "1010-1.log",
            "9000-7.log",
        ])
    );
}

#[test]
fn l3_pruning_orders_by_the_number_not_by_the_text() {
    let temp = TempDir::new("log-l3-order");
    let dir = temp.path().join("logs");
    // 文字列順では "999-1.log" が最も新しい。 数の順では最も古い
    seed_numbered_files(&dir, 9);
    std::fs::write(dir.join("999-1.log"), b"old\n").unwrap();

    let logging = start_real(&dir, 9_000_000_000, 7);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    assert!(logging.flush(FLUSH_LIMIT));
    drop(guard);

    assert_eq!(
        names_in(&dir),
        names(&[
            "1000-1.log",
            "1001-1.log",
            "1002-1.log",
            "1003-1.log",
            "1004-1.log",
            "1005-1.log",
            "1006-1.log",
            "1007-1.log",
            "1008-1.log",
            "9000-7.log",
        ])
    );
}

// ---- L4: 規則に合わない名前 ----

#[test]
fn l4_names_outside_the_rule_are_neither_removed_nor_counted() {
    let temp = TempDir::new("log-l4");
    let dir = temp.path().join("logs");
    seed_numbered_files(&dir, 10);
    for outside in ["1-1.log.bak", "abc-1.log", "123.log", "1-2-3.log", "-1.log"] {
        std::fs::write(dir.join(outside), b"other\n").unwrap();
    }
    std::fs::create_dir(dir.join("2000-5.log")).unwrap();

    let logging = start_real(&dir, 9_000_000_000, 7);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    assert!(logging.flush(FLUSH_LIMIT));
    drop(guard);

    // 規則に合うファイルは今回を含めて 10 個 ("1000-1.log" だけが消える)。 合わない 6 つは残る
    assert_eq!(
        names_in(&dir),
        names(&[
            "-1.log",
            "1-1.log.bak",
            "1-2-3.log",
            "1001-1.log",
            "1002-1.log",
            "1003-1.log",
            "1004-1.log",
            "1005-1.log",
            "1006-1.log",
            "1007-1.log",
            "1008-1.log",
            "1009-1.log",
            "123.log",
            "2000-5.log",
            "9000-7.log",
            "abc-1.log",
        ])
    );
    assert!(dir.join("2000-5.log").is_dir());
}

// ---- L5: サイズの上限 ----

const LIMIT: usize = 10_485_760;

/// 今回のファイルを始めて、生の行を順に渡し、書き終えるのを待って、ファイルの大きさを返す。
fn size_after_sending(lines: &[usize]) -> u64 {
    let temp = TempDir::new("log-l5");
    let dir = temp.path().join("logs");
    let logging = start_real(&dir, 5_000_000_000, 1);
    for length in lines {
        logging.send_line(vec![b'a'; *length]);
    }
    assert!(logging.flush(FLUSH_LIMIT));
    len_of(&dir, "5000-1.log")
}

#[test]
fn l5_a_line_that_reaches_the_limit_exactly_is_written() {
    // 10485750 + 10 = 10485760 ちょうど: 書かれる
    assert_eq!(size_after_sending(&[LIMIT - 10, 10]), 10_485_760);
    // 上限ちょうどの後の 1 バイトは超える: 書かれない
    assert_eq!(size_after_sending(&[LIMIT - 10, 10, 1]), 10_485_760);
}

#[test]
fn l5_a_line_over_the_limit_and_every_later_line_are_dropped() {
    // 10485750 + 11 は超える。 続く 1 バイト (単独なら収まる) も書かれない
    assert_eq!(size_after_sending(&[LIMIT - 10, 11, 1]), 10_485_750);
}

/// 今回と同じ名前 (`5000-1.log`) のファイルを `existing` バイトで先に作り、生の行を順に渡して、書き終えた後の
/// ファイルの大きさを返す。
fn size_after_sending_into_existing(existing: usize, lines: &[usize]) -> u64 {
    let temp = TempDir::new("log-l5-existing");
    let dir = temp.path().join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("5000-1.log"), vec![b'o'; existing]).unwrap();
    let logging = start_real(&dir, 5_000_000_000, 1);
    for length in lines {
        logging.send_line(vec![b'a'; *length]);
    }
    assert!(logging.flush(FLUSH_LIMIT));
    len_of(&dir, "5000-1.log")
}

#[test]
fn l5_the_size_of_an_existing_file_of_the_same_name_counts_toward_the_limit() {
    // 10485750 バイトの中身 + 10 + 1 = 10485761。 10 バイトまでは収まり、1 バイトは超える
    assert_eq!(
        size_after_sending_into_existing(LIMIT - 10, &[10, 1]),
        10_485_760
    );
    // 10485751 バイトの中身 + 10 = 10485761 は超える。 書かれず、続く 1 バイトも書かれない
    assert_eq!(
        size_after_sending_into_existing(LIMIT - 9, &[10, 1]),
        10_485_751
    );
}

/// 実ファイルに委ね、ファイルの大きさを調べる操作だけが `kind` で失敗する。
struct FailingLenFs {
    kind: io::ErrorKind,
}

impl LogFs for FailingLenFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        RealLogFs.create_dir_all(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<(String, bool)>> {
        RealLogFs.list(dir)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealLogFs.remove_file(path)
    }

    fn file_len(&self, _path: &Path) -> io::Result<u64> {
        Err(io::Error::from(self.kind))
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        RealLogFs.open_append(path)
    }
}

/// `file_len` が `kind` で失敗する `LogFs` でログを始めて 1 行出し、書き終えた後のログファイルの中身を返す。
fn text_when_file_len_fails_with(kind: io::ErrorKind) -> String {
    let temp = TempDir::new("log-len-error");
    let dir = temp.path().join("logs");
    let clock = FakeClock::new(6_000_000_000);
    let logging = start(dir.clone(), &*clock, 1, Arc::new(FailingLenFs { kind }));
    keep_interest_dispatch();
    let subscription = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    let flushed = logging.flush(FLUSH_LIMIT);
    drop(subscription);
    assert!(flushed);
    text_of(&dir, "6000-1.log")
}

#[test]
fn l5_a_file_that_is_not_there_yet_counts_as_empty() {
    let text = text_when_file_len_fails_with(io::ErrorKind::NotFound);

    assert!(text.contains("hello"), "{text}");
}

#[test]
fn l5_a_size_that_cannot_be_read_drops_every_line() {
    let text = text_when_file_len_fails_with(io::ErrorKind::PermissionDenied);

    assert_eq!(text, "");
}

// ---- L7: 書き込みが止まっていても、行を渡す側は戻る ----

/// 開けるまで書き込みを止める門。
pub(crate) struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub(crate) fn new() -> Arc<Gate> {
        Arc::new(Gate {
            open: Mutex::new(false),
            changed: Condvar::new(),
        })
    }

    pub(crate) fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn wait_open(&self) {
        let guard = self.open.lock().unwrap();
        let _open = self.changed.wait_while(guard, |open| !*open).unwrap();
    }
}

/// `write` が門で止まるファイル。
struct GatedFile {
    inner: Box<dyn Write + Send>,
    gate: Arc<Gate>,
}

impl Write for GatedFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.gate.wait_open();
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// 実ファイルに委ね、ファイルへの書き込みだけを門で止める。
pub(crate) struct GatedFs {
    pub(crate) gate: Arc<Gate>,
}

impl LogFs for GatedFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        RealLogFs.create_dir_all(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<(String, bool)>> {
        RealLogFs.list(dir)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealLogFs.remove_file(path)
    }

    fn file_len(&self, path: &Path) -> io::Result<u64> {
        RealLogFs.file_len(path)
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        Ok(Box::new(GatedFile {
            inner: RealLogFs.open_append(path)?,
            gate: Arc::clone(&self.gate),
        }))
    }
}

#[test]
fn l7_emitting_does_not_wait_for_a_blocked_writer() {
    let temp = TempDir::new("log-l7");
    let dir = temp.path().join("logs");
    let gate = Gate::new();
    let clock = FakeClock::new(7_000_000_000);
    let logging = start(
        dir.clone(),
        &*clock,
        1,
        Arc::new(GatedFs {
            gate: Arc::clone(&gate),
        }),
    );

    // 行を渡す側が戻らなければ、ここでテストを失敗させる (止まったままにしない)
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    let (returned_tx, returned_rx) = crossbeam_channel::bounded(1);
    std::thread::spawn(inherit(move || {
        for index in 0..3000 {
            tracing::info!(index, "burst");
        }
        let _ = returned_tx.send(());
    }));
    let returned = returned_rx.recv_timeout(FLUSH_LIMIT).is_ok();
    drop(guard);
    assert!(returned, "3000 行を渡しても戻らない");

    // 書き込みが止まっている間は、渡した行を書き終えられない
    assert!(!logging.flush(Duration::from_millis(100)));
    gate.open();
    assert!(logging.flush(FLUSH_LIMIT));

    let written = line_count(&text_of(&dir, "7000-1.log"));
    assert!((1..=3000).contains(&written), "{written}");
}

// ---- 失敗しても止まらない ----

#[test]
fn a_folder_that_cannot_be_created_drops_every_line_without_panicking() {
    let temp = TempDir::new("log-no-folder");
    // ログのフォルダに、同じ名前のファイルを指定する
    let blocker = temp.write("logs", b"not a folder");

    let logging = start_real(&blocker, 1_000_000_000, 1);
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    let flushed = logging.flush(FLUSH_LIMIT);
    drop(guard);

    assert!(flushed);
    assert_eq!(std::fs::read(&blocker).unwrap(), b"not a folder");
}

/// 実ファイルに委ね、ファイルを消す操作だけを失敗させる。
struct UnremovableFs {
    attempts: AtomicUsize,
}

impl LogFs for UnremovableFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        RealLogFs.create_dir_all(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<(String, bool)>> {
        RealLogFs.list(dir)
    }

    fn remove_file(&self, _path: &Path) -> io::Result<()> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    }

    fn file_len(&self, path: &Path) -> io::Result<u64> {
        RealLogFs.file_len(path)
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        RealLogFs.open_append(path)
    }
}

#[test]
fn a_file_that_cannot_be_removed_is_left_and_logging_goes_on() {
    let temp = TempDir::new("log-unremovable");
    let dir = temp.path().join("logs");
    seed_numbered_files(&dir, 10);
    let clock = FakeClock::new(9_000_000_000);
    let fs = Arc::new(UnremovableFs {
        attempts: AtomicUsize::new(0),
    });

    let logging = start(dir.clone(), &*clock, 7, fs.clone());
    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("hello");
    let flushed = logging.flush(FLUSH_LIMIT);
    drop(guard);

    assert!(flushed);
    assert!(text_of(&dir, "9000-7.log").contains("hello"));
    // 既存の 10 個は消えずに残り、今回のファイルが 11 個目になる
    assert_eq!(
        names_in(&dir),
        names(&[
            "1000-1.log",
            "1001-1.log",
            "1002-1.log",
            "1003-1.log",
            "1004-1.log",
            "1005-1.log",
            "1006-1.log",
            "1007-1.log",
            "1008-1.log",
            "1009-1.log",
            "9000-7.log",
        ])
    );
    assert_eq!(fs.attempts.load(Ordering::SeqCst), 1);
}

// ---- 終了のときの待ち ----

/// 約 200 ms 後に門を開ける別のスレッドを始める。
fn open_gate_after_a_short_wait(gate: &Arc<Gate>) {
    let gate = Arc::clone(gate);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        gate.open();
    });
}

#[test]
fn a_guard_waits_for_the_queued_lines_when_it_is_dropped() {
    let temp = TempDir::new("log-guard");
    let dir = temp.path().join("logs");
    let gate = Gate::new();
    let clock = FakeClock::new(3_000_000_000);
    let logging = start(
        dir.clone(),
        &*clock,
        1,
        Arc::new(GatedFs {
            gate: Arc::clone(&gate),
        }),
    );
    keep_interest_dispatch();
    let subscription = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("last words");
    drop(subscription);
    // 書き込みは門で止まっている。 待たない guard なら、ここで中身はまだ空である
    open_gate_after_a_short_wait(&gate);

    drop(logging.into_guard());

    let text = text_of(&dir, "3000-1.log");
    assert!(text.contains("last words"), "{text}");
}

#[test]
fn a_guard_gives_up_waiting_after_a_limit_when_the_writer_is_blocked() {
    let temp = TempDir::new("log-guard-blocked");
    let dir = temp.path().join("logs");
    let gate = Gate::new();
    let clock = FakeClock::new(4_000_000_000);
    let logging = start(
        dir.clone(),
        &*clock,
        1,
        Arc::new(GatedFs {
            gate: Arc::clone(&gate),
        }),
    );
    keep_interest_dispatch();
    let subscription = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!("never written");
    drop(subscription);

    // 門を開けないまま drop する。 書き込みが止まったままなので、上限 (2 秒) まで待って戻る
    let guard = logging.into_guard();
    let (done_tx, done_rx) = crossbeam_channel::bounded(1);
    std::thread::spawn(move || {
        let began = Instant::now();
        drop(guard);
        let _ = done_tx.send(began.elapsed());
    });
    let waited = done_rx.recv_timeout(Duration::from_secs(10));
    gate.open();

    assert!(
        waited.is_ok(),
        "門が閉じたままでも 10 秒のうちに戻る: {waited:?}"
    );
    let waited = waited.unwrap();
    assert!(
        waited >= Duration::from_millis(1900),
        "上限 (2 秒) まで待つ: {waited:?}"
    );
    assert!(
        waited < Duration::from_secs(4),
        "上限 (2 秒) を大きく超えては待たない: {waited:?}"
    );
}

// ---- 引き継ぎと panic の内容 ----

#[test]
fn inherit_carries_the_dispatch_into_another_thread() {
    let temp = TempDir::new("log-inherit");
    let dir = temp.path().join("logs");
    let logging = start_real(&dir, 2_000_000_000, 1);

    keep_interest_dispatch();
    let guard = tracing::dispatcher::set_default(&logging.dispatch());
    let task = inherit(|| tracing::info!("from worker"));
    std::thread::spawn(task).join().unwrap();
    drop(guard);

    assert!(logging.flush(FLUSH_LIMIT));
    let text = text_of(&dir, "2000-1.log");
    assert!(text.contains("from worker"), "{text}");
    assert_eq!(line_count(&text), 1, "{text}");
}

#[test]
fn panic_message_reads_str_and_string_payloads_only() {
    let literal = std::panic::catch_unwind(|| panic!("boom")).unwrap_err();
    let formatted = std::panic::catch_unwind(|| panic!("{}", String::from("x1"))).unwrap_err();
    let other = std::panic::catch_unwind(|| std::panic::panic_any(7_u32)).unwrap_err();

    assert_eq!(panic_message(&*literal), Some("boom"));
    assert_eq!(panic_message(&*formatted), Some("x1"));
    assert_eq!(panic_message(&*other), None);
}

// ---- 書く出来事のターゲットと重要度 ----

#[test]
fn only_vox_core_and_vox_app_events_at_info_or_above_are_written() {
    let temp = TempDir::new("log-targets");
    let dir = temp.path().join("logs");
    let logging = start_real(&dir, 8_000_000_000, 1);

    keep_interest_dispatch();
    let subscription = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!(target: "vox_core::job", "kept core info");
    tracing::warn!(target: "vox_core::job", "kept core warn");
    tracing::error!(target: "vox_app::startup", "kept app error");
    tracing::info!(target: "winit::platform_impl", "dropped winit info");
    tracing::warn!(target: "eframe", "dropped eframe warn");
    tracing::debug!(target: "vox_core::job", "dropped core debug");
    tracing::trace!(target: "vox_app::startup", "dropped app trace");
    drop(subscription);

    assert!(logging.flush(FLUSH_LIMIT));
    let text = text_of(&dir, "8000-1.log");
    assert!(text.contains("kept core info"), "{text}");
    assert!(text.contains("kept core warn"), "{text}");
    assert!(text.contains("kept app error"), "{text}");
    assert!(!text.contains("dropped"), "{text}");
    assert_eq!(line_count(&text), 3, "{text}");
}

#[test]
fn utattemix_targets_are_written_at_info_and_above() {
    let temp = TempDir::new("log-targets-bin");
    let dir = temp.path().join("logs");
    let logging = start_real(&dir, 8_000_000_000, 1);

    keep_interest_dispatch();
    let subscription = tracing::dispatcher::set_default(&logging.dispatch());
    tracing::info!(target: "utattemix::startup", "kept bin info");
    tracing::error!(target: "utattemix::startup", "kept bin error");
    tracing::debug!(target: "utattemix::startup", "dropped bin debug");
    tracing::trace!(target: "utattemix::startup", "dropped bin trace");
    tracing::error!(target: "winit::window", "dropped winit error");
    drop(subscription);

    assert!(logging.flush(FLUSH_LIMIT));
    let text = text_of(&dir, "8000-1.log");
    assert!(text.contains("kept bin info"), "{text}");
    assert!(text.contains("kept bin error"), "{text}");
    assert!(text.contains("utattemix::startup"), "{text}");
    assert!(!text.contains("dropped"), "{text}");
    assert_eq!(line_count(&text), 2, "{text}");
}
