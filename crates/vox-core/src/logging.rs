//! ログをファイルに残す。 tracing の購読者 (`Dispatch`) と、ファイルを書く専用のスレッドを作る。
//!
//! ログの行は、容量つきのキューで専用のスレッドに渡す。 満杯なら行を捨て、渡す側は待たない。 フォルダの作成・
//! 古いファイルの削除・ファイルの作成・書き込み・サイズの上限は、すべて専用のスレッドが行う。 どの段階が失敗
//! しても、以後の行を捨て続け、アプリのほかの処理には影響しない。 オーディオコールバックからは使わない
//! (ただし、コールバックが panic したときの記録だけは `panic_log` のフックが書く)。

use std::any::Any;
use std::ffi::OsString;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};
use tracing::{Dispatch, Level};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;

use crate::clock::Clock;

/// ログファイルを置く個数の上限 (今回のファイルを含む)。
pub const MAX_LOG_FILES: usize = 10;

/// 1 つのログファイルの大きさの上限 (バイト)。 10 MiB。
pub const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;

/// 専用のスレッドに渡す行のキューの容量。 満杯なら行を捨てる。
const QUEUE_CAPACITY: usize = 1024;

/// `LogGuard` が drop されたときに、渡した行を書き終えるのを待つ上限。
pub(crate) const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// 専用のスレッドの名前。
const THREAD_NAME: &str = "vox-log";

/// ログのフォルダを `local_app_data` (`%LOCALAPPDATA%` の値) と一時フォルダから決める。 値があり空でなければ
/// `<値>\Utattemix\logs`、それ以外は `<一時フォルダ>\Utattemix\logs`。
pub fn log_dir_under(local_app_data: Option<OsString>, temp_dir: &Path) -> PathBuf {
    let base = match local_app_data {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => temp_dir.to_path_buf(),
    };
    base.join("Utattemix").join("logs")
}

/// 既定のログのフォルダ `%LOCALAPPDATA%\Utattemix\logs\`。 値がなければ一時フォルダの下にする。
pub fn default_log_dir() -> PathBuf {
    log_dir_under(std::env::var_os("LOCALAPPDATA"), &std::env::temp_dir())
}

/// ログのスレッドが使うファイル操作。 テストが差し替えられるように、トレイトの裏に置く。
pub trait LogFs: Send + Sync {
    /// フォルダを (親も含めて) 作る。 すでにあればそのまま成功する。
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;

    /// フォルダの中の名前と、それがファイルかどうかを列挙する。
    fn list(&self, dir: &Path) -> io::Result<Vec<(String, bool)>>;

    /// ファイルを消す。
    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// ファイルの大きさ (バイト)。
    fn file_len(&self, path: &Path) -> io::Result<u64>;

    /// ファイルを追記で開く (なければ作る)。
    fn open_append(&self, path: &Path) -> io::Result<Box<dyn Write + Send>>;
}

/// OS のファイルシステムに対する実装。
pub struct RealLogFs;

impl LogFs for RealLogFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<(String, bool)>> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let Ok(entry) = entry else {
                continue;
            };
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            entries.push((entry.file_name().to_string_lossy().into_owned(), is_file));
        }
        Ok(entries)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn file_len(&self, path: &Path) -> io::Result<u64> {
        Ok(std::fs::metadata(path)?.len())
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        Ok(Box::new(file))
    }
}

/// 行を渡した数と、専用のスレッドが処理し終えた数 (書いた行も、捨てた行も数える)。
#[derive(Default)]
struct Counts {
    submitted: u64,
    processed: u64,
}

#[derive(Default)]
struct Progress {
    counts: Mutex<Counts>,
    changed: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Progress {
    /// 呼んだ時点で渡し済みの行を、すべて処理し終えるまで `timeout` を上限に待つ。 終えたら `true`。
    fn wait_processed(&self, timeout: Duration) -> bool {
        let guard = lock(&self.counts);
        let target = guard.submitted;
        let (guard, _) = self
            .changed
            .wait_timeout_while(guard, timeout, |counts| counts.processed < target)
            .unwrap_or_else(PoisonError::into_inner);
        guard.processed >= target
    }

    fn mark_processed(&self) {
        lock(&self.counts).processed += 1;
        self.changed.notify_all();
    }
}

/// 専用のスレッドへ行を渡す口。
#[derive(Clone)]
struct Queue {
    sender: Sender<Vec<u8>>,
    progress: Arc<Progress>,
}

impl Queue {
    /// 行を渡す。 待たない。 キューが満杯か、スレッドがなければ捨てる。
    fn push(&self, line: Vec<u8>) {
        // 渡した数の更新と送信を同じ錠の中で行い、処理済みの数が渡した数を超えないようにする
        let mut counts = lock(&self.progress.counts);
        if self.sender.try_send(line).is_ok() {
            counts.submitted += 1;
        }
    }
}

/// tracing の `fmt` が 1 つの出来事ごとに作る書き込み先。 書かれた内容を、drop でまとめて 1 行としてキューへ渡す。
struct QueueWriter {
    queue: Queue,
}

impl<'a> MakeWriter<'a> for QueueWriter {
    type Writer = LineBuffer<'a>;

    fn make_writer(&'a self) -> LineBuffer<'a> {
        LineBuffer {
            queue: &self.queue,
            bytes: Vec::new(),
        }
    }
}

struct LineBuffer<'a> {
    queue: &'a Queue,
    bytes: Vec<u8>,
}

impl Write for LineBuffer<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for LineBuffer<'_> {
    fn drop(&mut self) {
        if !self.bytes.is_empty() {
            self.queue.push(std::mem::take(&mut self.bytes));
        }
    }
}

/// 始めたログ。 購読者 (`dispatch`) を取り出し、書き終えるのを待てる。
pub struct Logging {
    dispatch: Dispatch,
    queue: Queue,
    file_name: String,
}

/// 渡し済みの行を書き終えるのを待つ口。 `Logging` から取り出して、別のスレッドへ渡せる (panic のフックが使う)。
#[derive(Clone)]
pub struct LogFlusher {
    progress: Arc<Progress>,
}

impl LogFlusher {
    /// 渡し済みの行を書き終えるまで `timeout` を上限に待つ。 書き終えたら `true`、時間切れなら `false`。
    pub fn flush(&self, timeout: Duration) -> bool {
        self.progress.wait_processed(timeout)
    }
}

/// drop で、渡し済みの行を書き終えるのを最大 2 秒待つ。 アプリの終了のときに使う。
pub struct LogGuard {
    progress: Arc<Progress>,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        let _ = self.progress.wait_processed(SHUTDOWN_WAIT);
    }
}

impl Logging {
    /// この `Logging` の行を書く購読者。
    pub fn dispatch(&self) -> Dispatch {
        self.dispatch.clone()
    }

    /// 渡し済みの行を書き終えるまで `timeout` を上限に待つ。 書き終えたら `true`、時間切れなら `false`。
    pub fn flush(&self, timeout: Duration) -> bool {
        self.flusher().flush(timeout)
    }

    /// 書き終えるのを待つ口。 `Logging` を `into_guard` で使い切る前に取り出す。
    pub fn flusher(&self) -> LogFlusher {
        LogFlusher {
            progress: Arc::clone(&self.queue.progress),
        }
    }

    /// 今回のログファイルの名前 (フォルダは含まない)。
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// 終了のときに待つ `LogGuard` にする。
    pub fn into_guard(self) -> LogGuard {
        LogGuard {
            progress: Arc::clone(&self.queue.progress),
        }
    }

    /// 生の行をキューに渡す (テスト用)。
    #[cfg(test)]
    pub(crate) fn send_line(&self, line: Vec<u8>) {
        self.queue.push(line);
    }
}

/// ログを始める。 失敗しない。 呼んだスレッドではファイルの I/O をしない。
///
/// 専用のスレッドが、フォルダを作る → 規則に合う古いファイルを消して今回を含めて `MAX_LOG_FILES` 個にする →
/// 今回のファイル `<起動時刻の Unix ミリ秒>-<プロセス ID>.log` を追記で開く → キューの行を書く、の順に行う。
/// スレッドを作れなかったときや、どの段階かが失敗したときは、行を捨てる。
pub fn start(dir: PathBuf, clock: &dyn Clock, pid: u32, fs: Arc<dyn LogFs>) -> Logging {
    let millis = clock.wall_ns().div_euclid(1_000_000).max(0);
    let file_name = format!("{millis}-{pid}.log");

    let (sender, receiver) = bounded(QUEUE_CAPACITY);
    let queue = Queue {
        sender,
        progress: Arc::new(Progress::default()),
    };

    let worker_progress = Arc::clone(&queue.progress);
    let worker_file_name = file_name.clone();
    // 作れなかったときは、クロージャ (と受信側) が捨てられて、送信はすべて失敗する
    let _ = std::thread::Builder::new()
        .name(THREAD_NAME.to_string())
        .spawn(move || {
            run_writer(
                &dir,
                &worker_file_name,
                fs.as_ref(),
                receiver,
                &worker_progress,
            )
        });

    // 書くのは vox-core と vox-app の INFO 以上の出来事だけ。 winit など依存が出す出来事は書かない。
    // vox-app の bin のクレート名は `utattemix` で、出来事のターゲットの先頭になる。 `vox_app` は、vox-core のログのテスト (`logging_tests.rs`) が `vox_app::...` のターゲットで絞り込みを確かめているため残す (テストの literal を変えない)
    let app_targets = Targets::new()
        .with_target("vox_core", Level::INFO)
        .with_target("vox_app", Level::INFO)
        .with_target("utattemix", Level::INFO);
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(QueueWriter {
                queue: queue.clone(),
            })
            .with_filter(app_targets),
    );
    Logging {
        dispatch: Dispatch::new(subscriber),
        queue,
        file_name,
    }
}

/// 呼んだスレッドの今の `Dispatch` を取り、返したクロージャの実行の間だけ、それを既定の `Dispatch` にする。
/// ワーカースレッドに渡すクロージャを包んで、ワーカーの出来事を、スレッドを作った側と同じ購読者に届ける。
pub fn inherit<T>(f: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let dispatch = tracing::dispatcher::get_default(Dispatch::clone);
    move || tracing::dispatcher::with_default(&dispatch, f)
}

/// panic の内容 (`catch_unwind` の `Err`) が `&str` か `String` のときだけ、その文字列。
pub fn panic_message(payload: &(dyn Any + Send)) -> Option<&str> {
    if let Some(message) = payload.downcast_ref::<&'static str>() {
        Some(message)
    } else {
        payload.downcast_ref::<String>().map(String::as_str)
    }
}

/// ワーカーが panic を捕まえたことを書く (`task` は処理の名前)。 panic の内容が `&str` か `String` のときだけ、その文字列を
/// `panic_message` として付ける。 `message` は tracing の本文の名前と重なり、行が壊れるため使わない。
pub(crate) fn log_panic(task: &'static str, payload: &(dyn Any + Send)) {
    match panic_message(payload) {
        Some(text) => tracing::error!(task = %task, panic_message = %text, "panic caught"),
        None => tracing::error!(task = %task, "panic caught"),
    }
}

/// 今回のファイルと、書いたバイト数。
struct Sink {
    file: Box<dyn Write + Send>,
    written: u64,
}

impl Sink {
    /// 1 行を書いてフラッシュする。 書けなかったか、書くと上限を超えるなら `false` (以後は書かない)。
    fn write_line(&mut self, line: &[u8]) -> bool {
        let length = line.len() as u64;
        if self.written.saturating_add(length) > MAX_LOG_BYTES {
            return false;
        }
        if self.file.write_all(line).is_err() || self.file.flush().is_err() {
            return false;
        }
        self.written += length;
        true
    }
}

/// 専用のスレッドの本体。
fn run_writer(
    dir: &Path,
    file_name: &str,
    fs: &dyn LogFs,
    lines: Receiver<Vec<u8>>,
    progress: &Progress,
) {
    let mut sink = catch_unwind(AssertUnwindSafe(|| prepare(dir, file_name, fs))).unwrap_or(None);
    for line in lines {
        if let Some(open) = sink.as_mut() {
            let written = catch_unwind(AssertUnwindSafe(|| open.write_line(&line)));
            if !written.unwrap_or(false) {
                sink = None;
            }
        }
        progress.mark_processed();
    }
}

/// フォルダを作り、古いファイルを消し、今回のファイルを開く。 どれかが失敗したら `None`。
fn prepare(dir: &Path, file_name: &str, fs: &dyn LogFs) -> Option<Sink> {
    fs.create_dir_all(dir).ok()?;
    prune(dir, file_name, fs);
    let path = dir.join(file_name);
    // ファイルがまだなければ 0。 それ以外の理由で大きさが分からなければ、上限を守れないので書かない
    let existing = match fs.file_len(&path) {
        Ok(length) => length,
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(_) => return None,
    };
    let file = fs.open_append(&path).ok()?;
    Some(Sink {
        file,
        written: existing,
    })
}

/// 名前が規則に合うファイルが、今回を含めて `MAX_LOG_FILES` 個になるように、古いものから消す。
/// 規則に合わない名前とフォルダは、消さず、数えない。 消せなかったファイルは残して先へ進む。
fn prune(dir: &Path, current: &str, fs: &dyn LogFs) {
    let Ok(entries) = fs.list(dir) else {
        return;
    };
    let mut others: Vec<(u128, u128, String)> = entries
        .into_iter()
        .filter(|(name, is_file)| *is_file && name != current)
        .filter_map(|(name, _)| parse_log_name(&name).map(|(millis, pid)| (millis, pid, name)))
        .collect();
    others.sort();
    let excess = others.len().saturating_sub(MAX_LOG_FILES - 1);
    for (_, _, name) in others.into_iter().take(excess) {
        let _ = fs.remove_file(&dir.join(name));
    }
}

/// `^[0-9]+-[0-9]+\.log$` に当たる名前の、Unix ミリ秒とプロセス ID。 数が `u128` に収まらなければ `None`。
fn parse_log_name(name: &str) -> Option<(u128, u128)> {
    let (millis, pid) = name.strip_suffix(".log")?.split_once('-')?;
    Some((parse_digits(millis)?, parse_digits(pid)?))
}

fn parse_digits(text: &str) -> Option<u128> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}
