//! テストの補助。 一時フォルダ、WAV の作成、止まる偽の処理、差し替えられるファイル操作、デコード回数を数えるデコーダー。
//! vox-io の内部のテスト補助は使わず、vox-io の公開 API だけで作る。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded};
use vox_io::{
    AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, FileOps, Flow, LoadObserver,
    PcmMap, ReadSeek, RealFileOps, Stage,
};

use crate::{JobId, ObserverHook, Session, SessionConfig, SessionEvent, TrackRole};

/// 待ちの上限。 同期はチャンネルと条件変数で取り、この時間は止まったテストを失敗させるためだけに使う。
pub(crate) const WAIT_LIMIT: Duration = Duration::from_secs(30);

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// テストごとの一時フォルダ。 `Drop` で中身ごと消す。
pub(crate) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub(crate) fn new(label: &str) -> TempDir {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "utattemix-vox-core-{}-{}-{}",
            std::process::id(),
            n,
            label
        ));
        std::fs::create_dir_all(&path).expect("一時フォルダを作れる");
        TempDir { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// キャッシュフォルダ (この下の `pcm` に `.pcm` ができる)。
    pub(crate) fn cache_dir(&self) -> PathBuf {
        self.path.join("cache")
    }

    /// `pcm` フォルダ。
    pub(crate) fn pcm_dir(&self) -> PathBuf {
        self.cache_dir().join("pcm")
    }

    /// 一時フォルダの下にファイルを書いてパスを返す (親のフォルダは作る)。
    pub(crate) fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// `pcm` フォルダのファイル名 (並べ替え済み)。 フォルダがなければ空。
    pub(crate) fn pcm_files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.pcm_dir()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// `pcm` フォルダの `.pcm.tmp` で終わるファイル名。
    pub(crate) fn tmp_files(&self) -> Vec<String> {
        self.pcm_files()
            .into_iter()
            .filter(|name| name.ends_with(".pcm.tmp"))
            .collect()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 16 bit 整数 PCM の WAV。
pub(crate) fn wav_pcm16(channels: u16, sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

/// feature doc L1: 16 bit、モノラル、44100 Hz、サンプル `[0, 16384, -32768, 32767]`。
pub(crate) fn l1_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &[0, 16384, -32768, 32767])
}

/// L1 の WAV を読み込んだ結果のサンプル。
// feature doc の表の値 (0.999969482421875) をそのまま literal で書く。 f32 で正確に表せる値である
#[allow(clippy::excessive_precision)]
pub(crate) const L1_SAMPLES: [f32; 4] = [0.0, 0.5, -1.0, 0.999969482421875];

/// feature doc L14 のキャッシュファイルの全 48 バイト (L1 の WAV を読み込んだ結果)。
pub(crate) const L14_BYTES: [u8; 48] = [
    0x56, 0x4F, 0x58, 0x50, 0x43, 0x4D, 0x30, 0x31, // VOXPCM01
    0x44, 0xAC, 0x00, 0x00, // 44100
    0x01, 0x00, // チャンネル数 1
    0x00, 0x00, // 0
    0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // フレーム数 4
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 0
    0x00, 0x00, 0x00, 0x00, // 0.0
    0x00, 0x00, 0x00, 0x3F, // 0.5
    0x00, 0x00, 0x80, 0xBF, // -1.0
    0x00, 0xFE, 0x7F, 0x3F, // 0.999969482421875
];

/// ファイルの全バイトの blake3 ハッシュ (64 桁の小文字 16 進数)。 blake3 を直接呼んで求める。
pub(crate) fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// 既定のファイル操作とデコーダーで、`cache_dir` をキャッシュフォルダにした設定。
pub(crate) fn config(cache_dir: PathBuf) -> SessionConfig {
    SessionConfig {
        cache_dir,
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        observer_hook: None,
    }
}

// ---- 待ち ----

/// 実行中のジョブがなくなるまで `poll` を繰り返し、その間の出来事を集める。
pub(crate) fn wait_idle(session: &mut Session) -> Vec<SessionEvent> {
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while session.has_running_jobs() {
        events.extend(session.poll());
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    events.extend(session.poll());
    events
}

/// 出来事が `count` 件になるまで `poll` を繰り返す。
pub(crate) fn wait_events(session: &mut Session, count: usize) -> Vec<SessionEvent> {
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while events.len() < count {
        events.extend(session.poll());
        assert!(Instant::now() < deadline, "出来事が {count} 件に届かない");
        std::thread::yield_now();
    }
    events
}

/// 読み込みを始めて、ジョブが終わるのを待つ。
pub(crate) fn load_and_wait(
    session: &mut Session,
    role: TrackRole,
    path: &Path,
) -> (JobId, Vec<SessionEvent>) {
    let id = session.start_load(role, path.to_path_buf());
    (id, wait_idle(session))
}

// ---- 止まる偽の処理 ----

/// 開くまで止める門。 一度開いたら開いたままにする。
pub(crate) struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn new() -> Arc<Gate> {
        Arc::new(Gate {
            open: Mutex::new(false),
            changed: Condvar::new(),
        })
    }

    fn wait_open(&self) {
        let guard = self.open.lock().unwrap();
        let (guard, timeout) = self
            .changed
            .wait_timeout_while(guard, WAIT_LIMIT, |open| !*open)
            .unwrap();
        assert!(!timeout.timed_out(), "止まった処理が再開されない");
        drop(guard);
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

/// 指定した段階で処理済みの割合が指定の値以上になった最初の通知で、テストが再開させるまで止まる。
struct Stopper {
    stage: Stage,
    at: f64,
    arrived: Sender<()>,
    gate: Arc<Gate>,
    fired: AtomicBool,
}

impl LoadObserver for Stopper {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage == self.stage && fraction >= self.at && !self.fired.swap(true, Ordering::SeqCst) {
            let _ = self.arrived.send(());
            self.gate.wait_open();
        }
        Flow::Continue
    }
}

/// テストから、止まる偽の処理を見る・再開させる手。
pub(crate) struct StopHandle {
    arrived: Receiver<()>,
    gate: Arc<Gate>,
}

impl StopHandle {
    /// ジョブが止まる位置に届くまで待つ。
    pub(crate) fn wait_arrived(&self) {
        let message = self.arrived.recv_timeout(WAIT_LIMIT);
        assert!(message.is_ok(), "ジョブが止まる位置に届く: {message:?}");
    }

    /// 再開させる。
    pub(crate) fn release(&self) {
        self.gate.open();
    }
}

/// 開始したジョブごとに、指定した段階の指定した割合で止まる偽の処理を差し込む口。
/// 返す `Vec` には、ジョブを始めた順に手が入る。
pub(crate) fn stopping_hook(
    stage: Stage,
    at: f64,
) -> (ObserverHook, Arc<Mutex<Vec<Arc<StopHandle>>>>) {
    let handles: Arc<Mutex<Vec<Arc<StopHandle>>>> = Arc::new(Mutex::new(Vec::new()));
    let pushed = Arc::clone(&handles);
    let hook: ObserverHook = Arc::new(move |_id: JobId| {
        let (arrived_tx, arrived_rx) = bounded(1);
        let gate = Gate::new();
        pushed.lock().unwrap().push(Arc::new(StopHandle {
            arrived: arrived_rx,
            gate: Arc::clone(&gate),
        }));
        Arc::new(Stopper {
            stage,
            at,
            arrived: arrived_tx,
            gate,
            fired: AtomicBool::new(false),
        }) as Arc<dyn LoadObserver>
    });
    (hook, handles)
}

/// 通知のたびに止まり、テストが 1 回ずつ進める受け手。 通知の直後の進捗を、テストが読める。
struct Stepper {
    arrived: Sender<(Stage, f64)>,
    go: Receiver<()>,
}

impl LoadObserver for Stepper {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        let _ = self.arrived.send((stage, fraction));
        let _ = self.go.recv_timeout(WAIT_LIMIT);
        Flow::Continue
    }
}

/// 通知のたびに止まる偽の処理。 `(通知の段階と割合を受ける側, 進める合図を送る側)` を返す。
pub(crate) fn stepping_hook() -> (ObserverHook, Receiver<(Stage, f64)>, Sender<()>) {
    let (arrived_tx, arrived_rx) = crossbeam_channel::unbounded();
    let (go_tx, go_rx) = crossbeam_channel::unbounded();
    let hook: ObserverHook = Arc::new(move |_id: JobId| {
        Arc::new(Stepper {
            arrived: arrived_tx.clone(),
            go: go_rx.clone(),
        }) as Arc<dyn LoadObserver>
    });
    (hook, arrived_rx, go_tx)
}

// ---- デコーダー ----

/// 呼ばれた回数を数えるデコーダー。 `halfway` が真のときは、元ファイルを読まずに L1 の WAV と同じ
/// サンプルを、読み終えたバイト位置が `len` の半分と `len` の 2 回に分けて渡す
/// (デコードの処理済みの割合 0.5 の通知を作る)。
pub(crate) struct CountingDecoder {
    count: AtomicUsize,
    halfway: bool,
}

impl CountingDecoder {
    pub(crate) fn new() -> Arc<CountingDecoder> {
        Arc::new(CountingDecoder {
            count: AtomicUsize::new(0),
            halfway: false,
        })
    }

    pub(crate) fn halfway() -> Arc<CountingDecoder> {
        Arc::new(CountingDecoder {
            count: AtomicUsize::new(0),
            halfway: true,
        })
    }

    pub(crate) fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }
}

impl Decoder for CountingDecoder {
    fn decode(
        &self,
        src: &mut dyn ReadSeek,
        len: u64,
        sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError> {
        self.count.fetch_add(1, Ordering::SeqCst);
        if !self.halfway {
            return DefaultDecoder.decode(src, len, sink);
        }
        let format = AudioFormat {
            sample_rate: 44100,
            channels: 1,
        };
        sink.format(format)?;
        sink.samples(&L1_SAMPLES[..2], len / 2)?;
        sink.samples(&L1_SAMPLES[2..], len)?;
        Ok(format)
    }
}

// ---- ファイル操作 ----

type RenameFn = Box<dyn Fn(&Path, &Path) -> io::Result<()> + Send + Sync>;
type PathFn = Box<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// 個々の操作だけを差し替えられるファイル操作。 差し替えない操作は実ファイルに委ねる。
#[derive(Default)]
pub(crate) struct FakeFs {
    pub(crate) create_dir_all: Option<PathFn>,
    pub(crate) rename: Option<RenameFn>,
    pub(crate) remove_file: Option<PathFn>,
    pub(crate) map_fails: bool,
}

impl FileOps for FakeFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        match &self.create_dir_all {
            Some(f) => f(path),
            None => RealFileOps.create_dir_all(path),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        match &self.rename {
            Some(f) => f(from, to),
            None => RealFileOps.rename(from, to),
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        match &self.remove_file {
            Some(f) => f(path),
            None => RealFileOps.remove_file(path),
        }
    }

    fn map(&self, path: &Path) -> io::Result<PcmMap> {
        if self.map_fails {
            Err(io::Error::other("メモリマップの作成の失敗 (テスト)"))
        } else {
            RealFileOps.map(path)
        }
    }
}
