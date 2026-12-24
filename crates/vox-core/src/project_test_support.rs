//! プロジェクトの保存・開くのテストの補助。 テストが再開するまで止められる・指定した操作を失敗させられる偽の
//! ファイル操作 (`ScriptFs`)。 vox-io のテスト補助は使わず、vox-io の公開 API だけで作る。

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crossbeam_channel::{Sender, bounded};
use vox_io::{FileOps, FileStamp, Flow, LoadObserver, ReadSeek, RealFileOps, Stage};

use crate::test_support::{Gate, StopHandle, only_for_job};
use crate::{JobId, ObserverHook};

/// 差し替えられるファイル操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// 読み取りのために開く。
    OpenRead,
    /// 新しいファイルを書き込み用に作る。
    CreateNew,
    /// 書き込み口を閉じたファイルをディスクに書き出す (名前はファイルの名前で照合する)。
    SyncAll,
    /// リネーム (名前は元の名前で照合する)。
    Rename,
    RemoveFile,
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

/// 最初の 1 回だけ、テストが再開させるまで止まる。
pub(crate) struct StopSignal {
    arrived: Sender<()>,
    gate: Arc<Gate>,
    fired: AtomicBool,
}

impl StopSignal {
    pub(crate) fn new() -> (Arc<StopSignal>, Arc<StopHandle>) {
        let (arrived_tx, arrived_rx) = bounded(1);
        let gate = Gate::new();
        let handle = Arc::new(StopHandle::new(arrived_rx, Arc::clone(&gate)));
        let signal = Arc::new(StopSignal {
            arrived: arrived_tx,
            gate,
            fired: AtomicBool::new(false),
        });
        (signal, handle)
    }

    pub(crate) fn fire(&self) {
        if !self.fired.swap(true, Ordering::SeqCst) {
            let _ = self.arrived.send(());
            self.gate.wait_open();
        }
    }
}

enum Action {
    /// 指定した種類のエラーで失敗する。
    Fail(io::ErrorKind),
    /// 最初の 1 回だけ、止まる。
    Stop(Arc<StopSignal>),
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

/// 規則に従って、止まる・失敗する偽のファイル操作。 規則のない操作は実ファイルに委ねる。
/// 相対パスは `base` の下のパスとして読む (登録簿に相対パスのソースを作るため)。
pub(crate) struct ScriptFs {
    rules: Mutex<Vec<Rule>>,
    read_stops: Mutex<Vec<Arc<ReadStop>>>,
    write_failures: Mutex<Vec<WriteFailure>>,
    calls: Mutex<Vec<(Op, PathBuf)>>,
    base: Option<PathBuf>,
}

impl ScriptFs {
    pub(crate) fn new() -> Arc<ScriptFs> {
        Arc::new(ScriptFs {
            rules: Mutex::new(Vec::new()),
            read_stops: Mutex::new(Vec::new()),
            write_failures: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
            base: None,
        })
    }

    /// 相対パスを `base` の下のパスとして読む偽のファイル操作。
    pub(crate) fn with_base(base: PathBuf) -> Arc<ScriptFs> {
        Arc::new(ScriptFs {
            rules: Mutex::new(Vec::new()),
            read_stops: Mutex::new(Vec::new()),
            write_failures: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
            base: Some(base),
        })
    }

    /// `op` で `pattern` に合うパスの操作を、`times` 回 (`u64::MAX` なら常に) `kind` のエラーで失敗させる。
    pub(crate) fn fail(&self, op: Op, pattern: &str, kind: io::ErrorKind, times: u64) {
        self.rules.lock().unwrap().push(Rule {
            op,
            pattern: pattern.to_string(),
            action: Action::Fail(kind),
            remaining: AtomicU64::new(times),
        });
    }

    /// `op` で `pattern` に合うパスの最初の操作を、テストが再開させるまで止める。
    pub(crate) fn stop(&self, op: Op, pattern: &str) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.rules.lock().unwrap().push(Rule {
            op,
            pattern: pattern.to_string(),
            action: Action::Stop(signal),
            remaining: AtomicU64::new(u64::MAX),
        });
        handle
    }

    /// `pattern` に合うファイルの最初の読み取りを、`bytes` バイト読んだ後で止める。
    pub(crate) fn stop_read_after(&self, pattern: &str, bytes: u64) -> Arc<StopHandle> {
        let (signal, handle) = StopSignal::new();
        self.read_stops.lock().unwrap().push(Arc::new(ReadStop {
            pattern: pattern.to_string(),
            after_bytes: bytes,
            signal,
        }));
        handle
    }

    /// `pattern` に合うパスに次に作るファイルの書き込みを、`bytes` バイトを超える時点で `kind` のエラーで失敗させる。
    pub(crate) fn fail_write_after(&self, pattern: &str, bytes: u64, kind: io::ErrorKind) {
        self.write_failures.lock().unwrap().push(WriteFailure {
            pattern: pattern.to_string(),
            after_bytes: bytes,
            kind,
        });
    }

    /// `op` で `pattern` に合うパスの操作が呼ばれた回数 (規則で失敗・停止したものを含む)。
    pub(crate) fn count(&self, op: Op, pattern: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(called, path)| *called == op && path_matches(path, pattern))
            .count()
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        match &self.base {
            Some(base) if path.is_relative() => base.join(path),
            _ => path.to_path_buf(),
        }
    }

    /// 操作を記録し、規則があれば失敗させるか止める。
    fn apply(&self, op: Op, path: &Path) -> io::Result<()> {
        self.calls.lock().unwrap().push((op, path.to_path_buf()));
        let mut stop = None;
        let mut failure = None;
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
                }
                break;
            }
        }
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
}

/// ジョブを始めた順に数え、`index` 番目 (0 始まり) のジョブだけ、`stage` の最初の通知で、テストが再開させるまで
/// 止まる偽の処理を差し込む口。
pub(crate) fn stop_job_hook(index: usize, stage: Stage) -> (ObserverHook, Arc<StopHandle>) {
    struct StopAt {
        stage: Stage,
        signal: Arc<StopSignal>,
    }
    impl LoadObserver for StopAt {
        fn progress(&self, stage: Stage, _fraction: f64) -> Flow {
            if stage == self.stage {
                self.signal.fire();
            }
            Flow::Continue
        }
    }
    let (signal, handle) = StopSignal::new();
    let inner: ObserverHook = Arc::new(move |_id: JobId| {
        Arc::new(StopAt {
            stage,
            signal: Arc::clone(&signal),
        }) as Arc<dyn LoadObserver>
    });
    (only_for_job(index, inner), handle)
}
