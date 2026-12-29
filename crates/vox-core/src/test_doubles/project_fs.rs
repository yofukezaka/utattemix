//! プロジェクトの保存・開くのファイル操作の偽物。 テストが再開するまで止める・指定した操作を失敗か panic させる。
//! vox-io のテスト補助は使わず、vox-io の公開 API だけで作る。

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use vox_io::{FileOps, FileStamp, ReadSeek, RealFileOps};

use crate::test_doubles::stop::{StopHandle, StopSignal};

/// 差し替えられるファイル操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// 読み取りのために開く。
    OpenRead,
    /// 新しいファイルを書き込み用に作る。
    CreateNew,
    /// 書き込み口を閉じたファイルをディスクに書き出す (名前はファイルの名前で照合する)。
    SyncAll,
    /// リネーム (名前は元の名前で照合する)。
    Rename,
    RemoveFile,
    /// ファイルがあるかの確認 (失敗の規則は効かず、止める規則と panic の規則が効く)。
    Exists,
    /// 調べられないときに失敗する、ファイルがあるかの確認。
    TryExists,
    /// リンクをたどった先の場所の問い合わせ。
    Canonicalize,
}

/// 照合するパス。 区切り文字を含まなければファイル名の一致、含めばパスの末尾の一致。 `*` を 1 つ含めば、
/// ファイル名の前と後ろの一致 (名前が決まらない一時ファイル用)。
fn path_matches(path: &Path, pattern: &str) -> bool {
    if let Some((head, tail)) = pattern.split_once('*') {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(head) && name.ends_with(tail))
    } else if pattern.contains(['\\', '/']) {
        path.to_string_lossy().ends_with(pattern)
    } else {
        path.file_name().is_some_and(|name| name == pattern)
    }
}

enum Action {
    /// 指定した種類のエラーで失敗する。
    Fail(io::ErrorKind),
    /// 最初の 1 回だけ、止まる。
    Stop(Arc<StopSignal>),
    /// 呼ばれるたびに panic する。
    Panic,
}

struct Rule {
    op: Op,
    pattern: String,
    action: Action,
    /// 残りの回数 (失敗の規則だけ。 `u64::MAX` は常に)。
    remaining: AtomicU64,
}

/// 読み取りの途中 (読み終えたバイト数が `after_bytes` になった時点) で止まる規則。
struct ReadStop {
    pattern: String,
    after_bytes: u64,
    signal: Arc<StopSignal>,
}

/// 書き込みの途中 (書いたバイト数が `after_bytes` を超える時点) で失敗する規則。
struct WriteFailure {
    pattern: String,
    after_bytes: u64,
    kind: io::ErrorKind,
}

/// 呼ばれた操作 1 回分の記録。
struct Call {
    op: Op,
    path: PathBuf,
    thread: ThreadId,
}

/// 規則に従って、止まる・失敗する・panic する偽のファイル操作。 規則のない操作は実ファイルに委ねる。
/// 相対パスは `base` の下のパスとして読む (登録簿に相対パスのソースを作るため)。
/// 同じ操作とパスに合う規則は先に足した 1 つだけが効き、停止の規則は一度止まった後も後ろの規則を隠すので、
/// テストは場合ごとに作り直す。
pub struct ScriptFs {
    rules: Mutex<Vec<Rule>>,
    read_stops: Mutex<Vec<Arc<ReadStop>>>,
    write_failures: Mutex<Vec<WriteFailure>>,
    calls: Mutex<Vec<Call>>,
    base: Option<PathBuf>,
}

impl ScriptFs {
    pub fn new() -> Arc<ScriptFs> {
        Arc::new(ScriptFs {
            rules: Mutex::new(Vec::new()),
            read_stops: Mutex::new(Vec::new()),
            write_failures: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
            base: None,
        })
    }

    /// 相対パスを `base` の下のパスとして読む偽のファイル操作。
    pub fn with_base(base: PathBuf) -> Arc<ScriptFs> {
        Arc::new(ScriptFs {
            rules: Mutex::new(Vec::new()),
            read_stops: Mutex::new(Vec::new()),
            write_failures: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
            base: Some(base),
        })
    }

    /// `op` で `pattern` に合うパスの操作を、`times` 回 (`u64::MAX` なら常に) `kind` のエラーで失敗させる。
    pub fn fail(&self, op: Op, pattern: &str, kind: io::ErrorKind, times: u64) {
        self.rules.lock().unwrap().push(Rule {
            op,
            pattern: pattern.to_string(),
            action: Action::Fail(kind),
            remaining: AtomicU64::new(times),
        });
    }

    /// `op` で `pattern` に合うパスの最初の操作を、テストが再開させるまで止める。
    pub fn stop(&self, op: Op, pattern: &str) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.rules.lock().unwrap().push(Rule {
            op,
            pattern: pattern.to_string(),
            action: Action::Stop(signal),
            remaining: AtomicU64::new(u64::MAX),
        });
        handle
    }

    /// `op` で `pattern` に合うパスの操作を、呼ばれるたびに panic させる。
    pub fn panic(&self, op: Op, pattern: &str) {
        self.rules.lock().unwrap().push(Rule {
            op,
            pattern: pattern.to_string(),
            action: Action::Panic,
            remaining: AtomicU64::new(u64::MAX),
        });
    }

    /// `pattern` に合うファイルの最初の読み取りを、`bytes` バイト読んだ後で止める。
    pub fn stop_read_after(&self, pattern: &str, bytes: u64) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.read_stops.lock().unwrap().push(Arc::new(ReadStop {
            pattern: pattern.to_string(),
            after_bytes: bytes,
            signal,
        }));
        handle
    }

    /// `pattern` に合うパスに次に作るファイルの書き込みを、`bytes` バイトを超える時点で `kind` のエラーで失敗させる。
    pub fn fail_write_after(&self, pattern: &str, bytes: u64, kind: io::ErrorKind) {
        self.write_failures.lock().unwrap().push(WriteFailure {
            pattern: pattern.to_string(),
            after_bytes: bytes,
            kind,
        });
    }

    /// `op` で `pattern` に合うパスの操作が呼ばれた回数 (規則で失敗・停止・panic したものを含む)。
    pub fn count(&self, op: Op, pattern: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.op == op && path_matches(&call.path, pattern))
            .count()
    }

    /// `op` で `pattern` に合うパスの操作を呼んだスレッドを、呼ばれた順に返す (呼び出し 1 回につき 1 つ)。
    pub fn called_from(&self, op: Op, pattern: &str) -> Vec<ThreadId> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.op == op && path_matches(&call.path, pattern))
            .map(|call| call.thread)
            .collect()
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        match &self.base {
            Some(base) if path.is_relative() => base.join(path),
            _ => path.to_path_buf(),
        }
    }

    /// 操作を記録し、規則があれば失敗させるか、止めるか、panic させる。
    #[track_caller]
    fn apply(&self, op: Op, path: &Path) -> io::Result<()> {
        self.calls.lock().unwrap().push(Call {
            op,
            path: path.to_path_buf(),
            thread: std::thread::current().id(),
        });
        let mut stop = None;
        let mut failure = None;
        let mut panics = false;
        {
            let rules = self.rules.lock().unwrap();
            for rule in rules.iter() {
                if rule.op != op || !path_matches(path, &rule.pattern) {
                    continue;
                }
                match &rule.action {
                    Action::Fail(kind) => {
                        let left = rule.remaining.load(Ordering::SeqCst);
                        if left == 0 {
                            continue;
                        }
                        if left != u64::MAX {
                            rule.remaining.fetch_sub(1, Ordering::SeqCst);
                        }
                        failure = Some(*kind);
                    }
                    Action::Stop(signal) => stop = Some(Arc::clone(signal)),
                    Action::Panic => panics = true,
                }
                break;
            }
        }
        // 規則の表のロックを持ったまま panic すると、ほかの操作も使えなくなる
        assert!(!panics, "偽のファイル操作の panic (テスト): {op:?}");
        // 止まる間は、規則の表のロックを持たない
        if let Some(signal) = stop {
            signal.fire();
        }
        match failure {
            Some(kind) => Err(io::Error::new(kind, "偽のファイル操作の失敗 (テスト)")),
            None => Ok(()),
        }
    }
}

/// 読み終えたバイト数が指定の値になったら止まる入力。
struct StoppingReader {
    inner: Box<dyn ReadSeek + Send>,
    served: u64,
    stop: Arc<ReadStop>,
}

impl Read for StoppingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.served >= self.stop.after_bytes {
            self.stop.signal.fire();
            let read = self.inner.read(buf)?;
            self.served += read as u64;
            return Ok(read);
        }
        let room = usize::try_from(self.stop.after_bytes - self.served).unwrap_or(usize::MAX);
        let limit = buf.len().min(room);
        let read = self.inner.read(&mut buf[..limit])?;
        self.served += read as u64;
        Ok(read)
    }
}

impl Seek for StoppingReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// 書いたバイト数が指定の値を超える書き込みが失敗する出力。
struct FailingWriter {
    inner: Box<dyn io::Write + Send>,
    written: u64,
    after_bytes: u64,
    kind: io::ErrorKind,
}

impl io::Write for FailingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.written + buf.len() as u64 > self.after_bytes {
            return Err(io::Error::new(self.kind, "偽の書き込みの失敗 (テスト)"));
        }
        let written = self.inner.write(buf)?;
        self.written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl FileOps for ScriptFs {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        self.apply(Op::OpenRead, path)?;
        let real = RealFileOps.open_read(&self.resolve(path))?;
        let stop = self
            .read_stops
            .lock()
            .unwrap()
            .iter()
            .find(|stop| path_matches(path, &stop.pattern))
            .cloned();
        match stop {
            Some(stop) => Ok(Box::new(StoppingReader {
                inner: real,
                served: 0,
                stop,
            })),
            None => Ok(real),
        }
    }

    fn metadata(&self, path: &Path) -> io::Result<FileStamp> {
        RealFileOps.metadata(&self.resolve(path))
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        self.apply(Op::CreateNew, path)?;
        let real = RealFileOps.create_new(path)?;
        let mut failures = self.write_failures.lock().unwrap();
        let found = failures
            .iter()
            .position(|failure| path_matches(path, &failure.pattern));
        match found.map(|index| failures.remove(index)) {
            Some(failure) => Ok(Box::new(FailingWriter {
                inner: real,
                written: 0,
                after_bytes: failure.after_bytes,
                kind: failure.kind,
            })),
            None => Ok(real),
        }
    }

    fn sync_all(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::SyncAll, path)?;
        RealFileOps.sync_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.apply(Op::Rename, from)?;
        RealFileOps.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.apply(Op::RemoveFile, path)?;
        RealFileOps.remove_file(path)
    }

    fn exists(&self, path: &Path) -> bool {
        // 有無は失敗にできないので、結果は捨てる
        let _ = self.apply(Op::Exists, path);
        RealFileOps.exists(path)
    }

    fn try_exists(&self, path: &Path) -> io::Result<bool> {
        self.apply(Op::TryExists, path)?;
        RealFileOps.try_exists(&self.resolve(path))
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.apply(Op::Canonicalize, path)?;
        RealFileOps.canonicalize(&self.resolve(path))
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use vox_testkit::TempDir;

    use super::*;

    const BYTES: &[u8] = b"0123456789";

    /// 10 バイトの `a.bin` を置いた一時フォルダ。
    fn folder_with_a_file(label: &str) -> (TempDir, PathBuf) {
        let tmp = TempDir::new(label);
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, BYTES).unwrap();
        (tmp, path)
    }

    #[test]
    fn a_failure_rule_works_the_given_number_of_times() {
        let (_tmp, path) = folder_with_a_file("script-fs-times");
        let fs = ScriptFs::new();
        fs.fail(Op::OpenRead, "a.bin", io::ErrorKind::PermissionDenied, 2);
        let results: Vec<Option<io::ErrorKind>> = (0..3)
            .map(|_| fs.open_read(&path).err().map(|error| error.kind()))
            .collect();
        let denied = Some(io::ErrorKind::PermissionDenied);
        assert_eq!(results, [denied, denied, None]);
        assert_eq!(fs.count(Op::OpenRead, "a.bin"), 3);
    }

    #[test]
    fn a_read_stop_fires_after_the_given_bytes() {
        let (_tmp, path) = folder_with_a_file("script-fs-read-stop");
        let fs = ScriptFs::new();
        let stop = fs.stop_read_after("a.bin", 4);
        let mut reader = fs.open_read(&path).unwrap();
        let (chunk_tx, chunk_rx) = channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16];
            loop {
                let read = reader.read(&mut buf).unwrap();
                if read == 0 {
                    break;
                }
                chunk_tx.send(buf[..read].to_vec()).unwrap();
            }
        });
        stop.wait_arrived();
        let before: Vec<u8> = chunk_rx.try_iter().flatten().collect();
        assert_eq!(before, b"0123");
        stop.release();
        let after: Vec<u8> = chunk_rx.iter().flatten().collect();
        assert_eq!(after, b"456789");
    }

    #[test]
    fn a_write_failure_starts_above_the_given_bytes() {
        let tmp = TempDir::new("script-fs-write-failure");
        let path = tmp.path().join("w.bin");
        let fs = ScriptFs::new();
        fs.fail_write_after("w.bin", 4, io::ErrorKind::StorageFull);
        let mut writer = fs.create_new(&path).unwrap();
        assert_eq!(writer.write(b"0123").map_err(|error| error.kind()), Ok(4));
        assert_eq!(
            writer.write(b"4").map_err(|error| error.kind()),
            Err(io::ErrorKind::StorageFull)
        );
    }

    #[test]
    fn exists_is_recorded_and_can_stop_but_never_fails() {
        let (tmp, path) = folder_with_a_file("script-fs-exists");
        let fs = ScriptFs::new();
        fs.fail(
            Op::Exists,
            "*.bin",
            io::ErrorKind::PermissionDenied,
            u64::MAX,
        );
        assert!(fs.exists(&path), "あるファイル");
        assert!(!fs.exists(&tmp.path().join("none.bin")), "ないファイル");
        assert_eq!(fs.count(Op::Exists, "*.bin"), 2);

        let fs = ScriptFs::new();
        let stop = fs.stop(Op::Exists, "a.bin");
        let (done_tx, done_rx) = channel();
        std::thread::spawn(move || done_tx.send(fs.exists(&path)));
        assert!(
            done_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "再開の前に終わった"
        );
        stop.wait_arrived();
        stop.release();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(30)), Ok(true));
    }

    /// `canonicalize` の結果の、ファイル名かエラーの種類。
    fn resolved_name(fs: &ScriptFs, path: &Path) -> Result<String, io::ErrorKind> {
        fs.canonicalize(path)
            .map(|resolved| {
                resolved
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
            })
            .map_err(|error| error.kind())
    }

    #[test]
    fn canonicalize_and_try_exists_fail_by_rule_and_are_counted() {
        let (tmp, path) = folder_with_a_file("script-fs-query-fail");
        let fs = ScriptFs::new();
        fs.fail(
            Op::Canonicalize,
            "a.bin",
            io::ErrorKind::PermissionDenied,
            1,
        );
        fs.fail(Op::TryExists, "a.bin", io::ErrorKind::TimedOut, 1);

        assert_eq!(
            resolved_name(&fs, &path),
            Err(io::ErrorKind::PermissionDenied)
        );
        assert_eq!(resolved_name(&fs, &path), Ok("a.bin".to_string()));
        assert_eq!(
            fs.try_exists(&path).map_err(|error| error.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        assert_eq!(fs.try_exists(&path).map_err(|error| error.kind()), Ok(true));
        assert_eq!(
            fs.try_exists(&tmp.path().join("none.bin"))
                .map_err(|error| error.kind()),
            Ok(false)
        );
        assert_eq!(fs.count(Op::Canonicalize, "a.bin"), 2);
        assert_eq!(fs.count(Op::TryExists, "*.bin"), 3);
    }

    #[test]
    fn canonicalize_and_try_exists_can_stop() {
        let (_tmp, path) = folder_with_a_file("script-fs-query-stop");
        for op in [Op::Canonicalize, Op::TryExists] {
            let fs = ScriptFs::new();
            let stop = fs.stop(op, "a.bin");
            let (done_tx, done_rx) = channel();
            let asked = path.clone();
            std::thread::spawn(move || {
                let found = match op {
                    Op::Canonicalize => fs.canonicalize(&asked).is_ok(),
                    _ => fs.try_exists(&asked).is_ok_and(|exists| exists),
                };
                done_tx.send(found)
            });
            assert!(
                done_rx.recv_timeout(Duration::from_millis(50)).is_err(),
                "{op:?}: 再開の前に終わった"
            );
            stop.wait_arrived();
            stop.release();
            assert_eq!(
                done_rx.recv_timeout(Duration::from_secs(30)),
                Ok(true),
                "{op:?}"
            );
        }
    }

    #[test]
    fn canonicalize_and_try_exists_can_panic() {
        let (_tmp, path) = folder_with_a_file("script-fs-query-panic");
        for op in [Op::Canonicalize, Op::TryExists] {
            let fs = ScriptFs::new();
            fs.panic(op, "a.bin");
            let ask = || match op {
                Op::Canonicalize => fs.canonicalize(&path).is_ok(),
                _ => fs.try_exists(&path).is_ok(),
            };
            // 1 回だけでなく、呼ばれるたびに panic する
            for _ in 0..2 {
                let outcome = catch_unwind(AssertUnwindSafe(&ask));
                assert!(outcome.is_err(), "{op:?}: panic しない: {outcome:?}");
            }
            assert_eq!(fs.count(op, "a.bin"), 2, "{op:?}");
            // panic の後も、ほかの操作は使える
            assert!(fs.open_read(&path).is_ok(), "{op:?}");
        }
    }

    #[test]
    fn called_from_lists_the_thread_of_every_call() {
        let (_tmp, path) = folder_with_a_file("script-fs-called-from");
        let fs = ScriptFs::new();
        let here = std::thread::current().id();
        let _ = fs.canonicalize(&path);
        let there = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _ = fs.canonicalize(&path);
                    std::thread::current().id()
                })
                .join()
                .unwrap()
        });
        let _ = fs.try_exists(&path);
        assert_eq!(fs.called_from(Op::Canonicalize, "a.bin"), [here, there]);
        assert_eq!(fs.called_from(Op::TryExists, "a.bin"), [here]);
        assert_eq!(fs.called_from(Op::Canonicalize, "b.bin"), []);
    }

    #[test]
    fn patterns_match_a_name_a_path_end_or_a_wildcard() {
        let path = Path::new("root\\dir\\a.bin");
        assert!(path_matches(path, "a.bin"), "名前");
        assert!(path_matches(path, "dir\\a.bin"), "パスの末尾");
        assert!(path_matches(path, "a*.bin"), "前と後ろ");
        assert!(!path_matches(path, "b.bin"), "別の名前");
    }

    #[test]
    fn relative_paths_are_read_under_the_base() {
        let (tmp, _path) = folder_with_a_file("script-fs-base");
        let fs = ScriptFs::with_base(tmp.path().to_path_buf());
        let mut read = Vec::new();
        let result = fs
            .open_read(Path::new("a.bin"))
            .and_then(|mut reader| reader.read_to_end(&mut read));
        assert_eq!(result.map_err(|error| error.kind()), Ok(BYTES.len()));
        assert_eq!(read, BYTES);
        assert_eq!(
            resolved_name(&fs, Path::new("a.bin")),
            Ok("a.bin".to_string())
        );
        assert_eq!(
            fs.try_exists(Path::new("a.bin"))
                .map_err(|error| error.kind()),
            Ok(true)
        );
    }
}
