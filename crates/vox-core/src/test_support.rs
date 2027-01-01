//! テストの補助。 一時フォルダ、WAV の作成、読み込みの待ち、止まる偽の処理、差し替えられるファイル操作、デコード回数を数える
//! デコーダー。
//! vox-io の内部のテスト補助は使わず、vox-io の公開 API だけで作る。

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use vox_io::{
    AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, FileOps, Flow, LoadObserver,
    PcmMap, ReadSeek, RealFileOps, Stage,
};

use vox_engine::{EngineConfig, FakeOutput, fake_device};
use vox_model::{
    AnalysisHash, Cents, ExpressionTag, FrameCount, GeneratedFrom, Layered, Note, NoteId,
    OutputSpan, Phrase, SEPARATION_MODELS, Source, SourceFrame, SourceHash, SourceRange,
    TimingLayers, TrackFrame, VocalAnalysis,
};
use vox_testkit::wav_pcm16;

use tracing::dispatcher::DefaultGuard;

use crate::logging::{Logging, RealLogFs, start};
use crate::peaks::WaveformPeaks;
use crate::registry::SourceRegistry;
use crate::test_doubles::clock::FakeClock;
use crate::test_doubles::model_transport::FakeTransport;
use crate::test_doubles::stop::{StopHandle, StopPoint, StopSignal};
use crate::{
    JobId, KeyMode, MusicalKey, ObserverHook, ProcessSeparator, RealSettingsFs, Session,
    SessionConfig, SessionEvent, SettingsFs, TrackId, TrackRole,
};

/// 待ちの上限。 同期はチャンネルと条件変数で取り、この時間は止まったテストを失敗させるためだけに使う。
pub(crate) const WAIT_LIMIT: Duration = Duration::from_secs(30);

/// テストごとの一時フォルダ (`vox_testkit::TempDir`) に、キャッシュとファイルを扱う関数を足したもの。
pub(crate) struct TempDir {
    dir: vox_testkit::TempDir,
}

impl TempDir {
    #[track_caller]
    pub(crate) fn new(label: &str) -> TempDir {
        TempDir {
            dir: vox_testkit::TempDir::new(label),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }

    /// キャッシュフォルダ (この下の `pcm` に `.pcm` ができる)。
    pub(crate) fn cache_dir(&self) -> PathBuf {
        self.path().join("cache")
    }

    /// `pcm` フォルダ。
    pub(crate) fn pcm_dir(&self) -> PathBuf {
        self.cache_dir().join("pcm")
    }

    /// 一時フォルダの下にファイルを書いてパスを返す (親のフォルダは作る)。
    #[track_caller]
    pub(crate) fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path().join(relative);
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

/// feature doc L1: 16 bit、モノラル、44100 Hz、サンプル `[0, 16384, -32768, 32767]`。
pub(crate) fn l1_wav() -> Vec<u8> {
    vox_testkit::wav_pcm16(1, 44100, &[0, 16384, -32768, 32767])
}

/// L1 の WAV を読み込んだ結果のサンプル。
// feature doc の表の値 (0.999969482421875) をそのまま literal で書く。 f32 で正確に表せる値である
#[allow(clippy::excessive_precision)]
pub(crate) const L1_SAMPLES: [f32; 4] = [0.0, 0.5, -1.0, 0.999969482421875];

/// feature doc L14 のキャッシュファイルの全 48 バイト (L1 の WAV を読み込んだ結果)。
pub(crate) const L14_BYTES: [u8; 48] = [
    0x56, 0x4F, 0x58, 0x50, 0x43, 0x4D, 0x30, 0x32, // VOXPCM02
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

/// ピークの作成の途中 (処理済みの割合 0.5) で止められる WAV: 131072 フレーム (段 8 のブロック 512 個)。
pub(crate) fn long_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &vec![0i16; 131072])
}

/// `pcm\<ハッシュ>.pcm` の位置。
pub(crate) fn pcm_file(tmp: &TempDir, hash_hex: &str) -> PathBuf {
    tmp.pcm_dir().join(format!("{hash_hex}.pcm"))
}

/// テストが事前に `.pcm` を置く (`pcm` フォルダを作る)。
pub(crate) fn place_pcm(tmp: &TempDir, hash_hex: &str, bytes: &[u8]) {
    std::fs::create_dir_all(tmp.pcm_dir()).unwrap();
    std::fs::write(pcm_file(tmp, hash_hex), bytes).unwrap();
}

/// キャッシュフォルダの隣の設定フォルダ (テストで `settings.json` を置く)。
pub(crate) fn settings_dir_beside(cache_dir: &Path) -> PathBuf {
    cache_dir
        .parent()
        .unwrap_or(cache_dir)
        .join("settings-for-test")
}

/// 既定のファイル操作とデコーダーで、`cache_dir` をキャッシュフォルダにした設定。
pub(crate) fn config(cache_dir: PathBuf) -> SessionConfig {
    let settings_dir = settings_dir_beside(&cache_dir);
    // 本物の `%LOCALAPPDATA%` を見ないように、キャッシュフォルダの隣にする
    let models_dir = cache_dir
        .parent()
        .unwrap_or(&cache_dir)
        .join("models-for-test");
    SessionConfig {
        cache_dir,
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        observer_hook: None,
        output: Arc::new(FakeOutput::new(vec![fake_device("既定のデバイス", true)])),
        settings_dir,
        settings_fs: Arc::new(RealSettingsFs),
        cache_cleanup_fs: Arc::new(RealFileOps),
        engine_config: EngineConfig::default(),
        migrations: vox_io::project::Migrations::default(),
        // 解析を扱わない既存のテストは、解析のジョブを自動で始めない
        auto_analyze: false,
        analysis_estimator: None,
        karaoke_analyzer: None,
        vocal_aligner: None,
        // 分離を扱わないテストが、実行ファイルを起動しないようにする
        vocal_separator: Arc::new(ProcessSeparator::new(PathBuf::new())),
        separation_models: SEPARATION_MODELS,
        models_dir,
        models_fs: Arc::new(RealFileOps),
        model_transport: FakeTransport::new(),
    }
}

// ---- ソースの登録簿 ----

/// 何も止めず、何も記録しない受け手。
pub(crate) struct Silent;

impl LoadObserver for Silent {
    fn progress(&self, _stage: Stage, _fraction: f64) -> Flow {
        Flow::Continue
    }
}

/// コールバックの中の確保・解放の検出 (`assert_no_alloc`) の違反の回数。 検出は debug のときだけ有効 (lib.rs の `ALLOCATOR`)。
/// release のテストのビルド (編集履歴の計測 `history_growth` を release で走らせる) でも、このクレートのテストがコンパイルできるよう、
/// release では常に 0 を返す。
pub(crate) fn alloc_violation_count() -> u32 {
    #[cfg(debug_assertions)]
    {
        assert_no_alloc::violation_count()
    }
    #[cfg(not(debug_assertions))]
    {
        0
    }
}

/// テスト用のソースの登録簿。 登録簿のメモリマップが一時フォルダのファイルを指すため、
/// 一時フォルダより先に登録簿を解放するよう、登録簿を先のフィールドに置く。
pub(crate) struct TestRegistry {
    pub(crate) registry: SourceRegistry,
    _tmp: TempDir,
}

/// ハッシュ `[byte; 32]`、モノラル、すべて 0.0 の、分離の印のないソースと、登録に要るサンプルとピーク。
/// サンプルのファイルは `tmp` に書く。
pub(crate) fn silent_source(
    tmp: &TempDir,
    byte: u8,
    sample_rate: u32,
    frames: u64,
) -> (Source, PcmMap, WaveformPeaks) {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"VOXPCM02");
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&frames.to_le_bytes());
    bytes.extend_from_slice(&[0; 8]);
    bytes.resize(32 + frames as usize * 4, 0);
    let path = tmp.write(&format!("source-{byte}.pcm"), &bytes);
    let pcm = PcmMap::open(&path).expect("PCM のキャッシュファイルを開ける");
    let peaks = WaveformPeaks::build(pcm.samples(), 1, &Silent).expect("ピークを作れる");
    let source = Source {
        hash: SourceHash([byte; 32]),
        path,
        sample_rate,
        channels: 1,
        frames: FrameCount(frames),
        generated: None,
    };
    (source, pcm, peaks)
}

/// 登録済みの音源 `byte` に、分離の印を直に付ける (版は変えない)。 分離元は、登録していない音源 99。
pub(crate) fn mark_source(registry: &mut SourceRegistry, byte: u8) {
    mark_source_from(registry, byte, 99);
}

/// `mark_source` の、分離元の曲を `[from; 32]` にする形。
pub(crate) fn mark_source_from(registry: &mut SourceRegistry, byte: u8, from: u8) {
    mark_hash_from(registry, SourceHash([byte; 32]), SourceHash([from; 32]));
}

/// `mark_source_from` の、ハッシュを直に指定する形 (読み込んだ音源に印を付ける)。
pub(crate) fn mark_hash_from(registry: &mut SourceRegistry, hash: SourceHash, from: SourceHash) {
    let mut source = registry.get(&hash).expect("登録済み").clone();
    assert!(
        registry.missing(&hash).is_none(),
        "参照切れの音源には付けない"
    );
    // 読めている音源には印だけが取り込まれ、渡すサンプルは捨てられるので、仮のものでよい
    let tmp = TempDir::new("mark-source");
    let (_, pcm, peaks) = silent_source(&tmp, 0, 48000, 1);
    source.generated = Some(GeneratedFrom {
        from,
        model: "test-model".to_string(),
    });
    registry.adopt_generated(source, pcm, peaks);
}

/// ハッシュ `[byte; 32]`、モノラル、すべて 0.0 のソースを登録した登録簿。
/// `sources` の各要素は `(ハッシュの値, サンプルレート, フレーム数)`。
pub(crate) fn registry_with(label: &str, sources: &[(u8, u32, u64)]) -> TestRegistry {
    let tmp = TempDir::new(label);
    let mut registry = SourceRegistry::new();
    for &(byte, sample_rate, frames) in sources {
        let (source, pcm, peaks) = silent_source(&tmp, byte, sample_rate, frames);
        registry.register(source, pcm, peaks);
    }
    TestRegistry {
        registry,
        _tmp: tmp,
    }
}

// ---- 解析結果 ----

fn layered(base: f64) -> Layered<f64> {
    Layered {
        base,
        auto: None,
        manual: None,
    }
}

/// 基本の音符。 テストの音符は、これとの差分で書く。 中心 6000 セント、信頼度 1.0、タグなし。
/// `src` と `timing.base` は `start..end`。 手で直した値、自動の値、描いたカーブはなく、無音でもない。
pub(crate) fn base_note(id: u64, start: u64, end: u64) -> Note {
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Layered {
            base: Cents(6000.0),
            auto: None,
            manual: None,
        },
        modulation_scale: layered(1.0),
        drift_scale: layered(1.0),
        gain_db: layered(0.0),
        confidence: 1.0,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(end - start),
            },
            quantize: None,
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

/// 音符 1 (feature doc f029 の「テストで使う値」)。 id 1、`src` 4800..9600、`timing.base` start 4800・len 4800、
/// 手動値なし。
fn example_note1() -> Note {
    let basic = base_note(1, 4800, 9600);
    Note {
        center: Layered {
            base: Cents(6900.0),
            ..basic.center
        },
        confidence: 0.75,
        tags: BTreeSet::from([ExpressionTag::Vibrato]),
        ..basic
    }
}

/// 音符 2。 id 2、`src` 14400..19200、`timing.base` start 14400・len 4800、`timing.manual` start 14000・len 5000。
fn example_note2() -> Note {
    Note {
        id: NoteId(2),
        src: SourceRange {
            start: SourceFrame(14400),
            end: SourceFrame(19200),
        },
        center: Layered {
            base: Cents(7100.0),
            auto: None,
            manual: Some(Cents(7000.0)),
        },
        confidence: 0.5,
        tags: BTreeSet::from([ExpressionTag::Scoop, ExpressionTag::Fall]),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(14400),
                len: FrameCount(4800),
            },
            quantize: None,
            manual: Some(OutputSpan {
                start: TrackFrame(14000),
                len: FrameCount(5000),
            }),
        },
        ..example_note1()
    }
}

/// 2 つの音符 (別のフレーズ) を持つ解析結果 (ソースは 48000 Hz・48000 フレームを想定)。
pub(crate) fn example_analysis() -> VocalAnalysis {
    let first = Phrase::new(vec![example_note1()]);
    let second = Phrase::new(vec![example_note2()]);
    assert!(first.is_some() && second.is_some());
    VocalAnalysis {
        frames: AnalysisHash([0xab; 32]),
        phrases: vec![Arc::new(first.unwrap()), Arc::new(second.unwrap())],
        next_note_id: NoteId(3),
    }
}

/// 主音 (0〜11) と調から `MusicalKey` を作る。 作れなければテストを失敗させる。
pub(crate) fn key_of(tonic: u8, mode: KeyMode) -> MusicalKey {
    let key = MusicalKey::new(tonic, mode);
    assert!(key.is_some());
    key.unwrap()
}

// ---- ログの取り込み ----

const FLUSH_LIMIT: Duration = Duration::from_secs(10);

static KEEP_INTEREST_DISPATCH: OnceLock<tracing::Dispatch> = OnceLock::new();
static KEEP_INTEREST_CREATED: AtomicUsize = AtomicUsize::new(0);

/// 購読者のない `Dispatch` を 1 つ作り、捨てずに持ち続ける。 ログを読むテストは、スレッドだけの購読者を設定する
/// 前に呼ぶ。 テストの購読者の `Dispatch` が生きている間は、生きている `Dispatch` が 2 つ以上になり、tracing-core の
/// callsite の interest は全 `Dispatch` を合わせて決まる (never と always の `and` は sometimes)。 購読者のない別の
/// スレッドが先に出力箇所を通っても、interest が never にキャッシュされず、行を取りこぼさない (f026)。
pub(crate) fn keep_interest_dispatch() -> &'static tracing::Dispatch {
    KEEP_INTEREST_DISPATCH.get_or_init(|| {
        KEEP_INTEREST_CREATED.fetch_add(1, Ordering::SeqCst);
        tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new())
    })
}

/// `keep_interest_dispatch` が `Dispatch` を作った回数 (テスト用)。
pub(crate) fn keep_interest_created() -> usize {
    KEEP_INTEREST_CREATED.load(Ordering::SeqCst)
}

/// 一時フォルダにログを書く購読者を、このテストのスレッドの既定にする。 ログを読む側。
///
/// 購読者を設定する前に `keep_interest_dispatch` を呼ぶ。 購読者のない別のスレッドが先に出力箇所を通ったときに、
/// callsite の interest が never にキャッシュされて行を取りこぼさないためである (f026)。
///
/// フィールドは、購読者の設定の解除、ログ、一時フォルダの順に捨てる。 このテストの `Session` などは、これより後に
/// 作る (先に捨てられる)。
pub(crate) struct Capture {
    _guard: DefaultGuard,
    logging: Logging,
    dir: TempDir,
}

impl Capture {
    pub(crate) fn start() -> Capture {
        let dir = TempDir::new("log-events");
        let clock = FakeClock::new(1_000_000_000);
        let logging = start(dir.path().join("logs"), &*clock, 1, Arc::new(RealLogFs));
        keep_interest_dispatch();
        let guard = tracing::dispatcher::set_default(&logging.dispatch());
        Capture {
            _guard: guard,
            logging,
            dir,
        }
    }

    /// 渡し済みの行を書き終えるのを待ち、`message` を含む行を書かれた順に返す。
    pub(crate) fn lines(&self, message: &str) -> Vec<String> {
        assert!(self.logging.flush(FLUSH_LIMIT), "ログを書き終えない");
        let path = self.dir.path().join("logs").join(self.logging.file_name());
        let text = std::fs::read_to_string(path).unwrap_or_default();
        text.lines()
            .filter(|line| line.contains(message))
            .map(str::to_string)
            .collect()
    }
}

/// `link` を、`target` のフォルダを指すジャンクションにする。 ジャンクションは、管理者でなくても作れる。
pub(crate) fn junction(link: &Path, target: &Path) {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("mklink を実行できる");
    assert!(status.success(), "ジャンクションを作れる");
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

/// `bytes` を `tmp` の下の `name` に書いて `role` で読み込み、`TrackAdded` を返すまで `poll` して、そのトラックの識別子を
/// 返す。 ほかのジョブ (解析、判定、探索) の終わりは待たない。
#[track_caller]
pub(crate) fn load_track(
    session: &mut Session,
    tmp: &TempDir,
    role: TrackRole,
    name: &str,
    bytes: &[u8],
) -> TrackId {
    let path = tmp.write(name, bytes);
    session.start_load(role, path);
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        for event in session.poll() {
            if let SessionEvent::TrackAdded(id) = event {
                return id;
            }
        }
        assert!(Instant::now() < deadline, "読み込みが終わらない");
        std::thread::yield_now();
    }
}

// ---- 止まる偽の処理 ----

/// 指定した段階で処理済みの割合が指定の値以上になった最初の通知で、テストが再開させるまで止まる。
struct Stopper {
    stage: Stage,
    at: f64,
    signal: Arc<StopSignal>,
}

impl LoadObserver for Stopper {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage == self.stage && fraction >= self.at {
            self.signal.fire();
        }
        Flow::Continue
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
        let (signal, handle) = StopSignal::new();
        pushed.lock().unwrap().push(handle);
        Arc::new(Stopper { stage, at, signal }) as Arc<dyn LoadObserver>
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

/// `inner` の口を、ジョブを始めた順の `index` 番目 (0 始まり) のジョブにだけ使い、ほかのジョブには何もしない
/// 受け手を渡す口。 開くジョブの後に始める再リンクのジョブだけを止めたいときなどに使う。
pub(crate) fn only_for_job(index: usize, inner: ObserverHook) -> ObserverHook {
    let started = AtomicUsize::new(0);
    Arc::new(move |id: JobId| {
        if started.fetch_add(1, Ordering::SeqCst) == index {
            inner(id)
        } else {
            Arc::new(Silent) as Arc<dyn LoadObserver>
        }
    })
}

/// 進捗の通知で panic する偽の処理。 `armed` が立っている間だけ panic する。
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
/// `non_string` が真のときは、文字列でない内容で panic する。
pub(crate) fn panicking_hook(non_string: bool) -> (ObserverHook, Arc<AtomicBool>) {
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

/// 進捗の通知で、いつも `Flow::Cancel` を返す偽の処理 (キャンセルの旗は立てない)。
struct CancelNow;

impl LoadObserver for CancelNow {
    fn progress(&self, _stage: Stage, _fraction: f64) -> Flow {
        Flow::Cancel
    }
}

/// ジョブの進捗の通知で、いつも `Flow::Cancel` を返す偽の処理を差し込む口。 ジョブの本体は、キャンセルの旗が
/// 立っていないのに、自分でキャンセルの結果を返す。
pub(crate) fn cancelling_hook() -> ObserverHook {
    Arc::new(|_id: JobId| Arc::new(CancelNow) as Arc<dyn LoadObserver>)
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

// ---- 設定ファイルの操作 ----

/// 書き込みの途中で必ず失敗する `Write`。
struct FailingWriter;

impl io::Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("書き込みの失敗 (テスト)"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 個々の操作だけを差し替えられる設定ファイルの操作。 差し替えない操作は実ファイルに委ねる。
/// 差し替えは原子変数なので、動いているワーカーに対してもテストがいつでも切り替えられる。
#[derive(Default)]
pub(crate) struct FakeSettingsFs {
    /// `Some` なら、`read` がこの種類のエラーを返す。
    pub(crate) read_error: Mutex<Option<io::ErrorKind>>,
    pub(crate) fail_create_dir_all: AtomicBool,
    /// 一時ファイルを作る操作そのものを失敗させる。
    pub(crate) fail_create_new: AtomicBool,
    /// 一時ファイルは実際に作るが、書き込みの呼び出しを失敗させる。
    pub(crate) fail_write: AtomicBool,
    pub(crate) fail_rename: AtomicBool,
    pub(crate) fail_remove_file: AtomicBool,
    /// `rename` を呼んだ回数 (失敗させた呼び出しを含む)。 設定の書き込み 1 回につき 1 回。
    pub(crate) renames: AtomicUsize,
    /// `create_new` が受けたパス (受けた順)。
    pub(crate) created: Mutex<Vec<PathBuf>>,
    /// `Some` なら、`create_new` に入った時点で到着を知らせ、門が開くまで止まる。
    block: Mutex<Option<StopPoint>>,
}

impl FakeSettingsFs {
    pub(crate) fn new() -> Arc<FakeSettingsFs> {
        Arc::new(FakeSettingsFs::default())
    }

    /// 以後の `create_new` を、テストが `release` するまで止める。 止まったことは `wait_arrived` で待てる。
    pub(crate) fn block_create_new(&self) -> StopHandle {
        let (point, handle) = StopPoint::new();
        *self.block.lock().unwrap() = Some(point);
        handle
    }

    fn set(flag: &AtomicBool, value: bool) {
        flag.store(value, Ordering::SeqCst);
    }

    pub(crate) fn set_fail_create_dir_all(&self, value: bool) {
        Self::set(&self.fail_create_dir_all, value);
    }

    pub(crate) fn set_fail_create_new(&self, value: bool) {
        Self::set(&self.fail_create_new, value);
    }

    pub(crate) fn set_fail_write(&self, value: bool) {
        Self::set(&self.fail_write, value);
    }

    pub(crate) fn set_fail_rename(&self, value: bool) {
        Self::set(&self.fail_rename, value);
    }

    pub(crate) fn set_fail_remove_file(&self, value: bool) {
        Self::set(&self.fail_remove_file, value);
    }

    fn failing(flag: &AtomicBool, what: &str) -> io::Result<()> {
        if flag.load(Ordering::SeqCst) {
            Err(io::Error::other(format!("{what}の失敗 (テスト)")))
        } else {
            Ok(())
        }
    }
}

impl SettingsFs for FakeSettingsFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if let Some(kind) = *self.read_error.lock().unwrap() {
            return Err(io::Error::from(kind));
        }
        RealSettingsFs.read(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        Self::failing(&self.fail_create_dir_all, "フォルダの作成")?;
        RealSettingsFs.create_dir_all(path)
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        self.created.lock().unwrap().push(path.to_path_buf());
        let block = self.block.lock().unwrap().clone();
        if let Some(point) = block {
            point.stop();
        }
        Self::failing(&self.fail_create_new, "ファイルの作成")?;
        let file = RealSettingsFs.create_new(path)?;
        if self.fail_write.load(Ordering::SeqCst) {
            Ok(Box::new(FailingWriter))
        } else {
            Ok(file)
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.renames.fetch_add(1, Ordering::SeqCst);
        Self::failing(&self.fail_rename, "リネーム")?;
        RealSettingsFs.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        Self::failing(&self.fail_remove_file, "ファイルの削除")?;
        RealSettingsFs.remove_file(path)
    }
}

/// フォルダを作る操作を呼んだスレッドの名前を控える `SettingsFs`。 ほかの操作は実際のファイル操作。
#[derive(Default)]
pub(crate) struct ThreadNameFs {
    name: Mutex<Option<String>>,
}

impl ThreadNameFs {
    /// 最後にフォルダを作る操作を呼んだスレッドの名前。 呼ばれていないか、名前のないスレッドなら `None`。
    pub(crate) fn name(&self) -> Option<String> {
        self.name.lock().unwrap().clone()
    }
}

impl SettingsFs for ThreadNameFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        *self.name.lock().unwrap() = std::thread::current().name().map(str::to_string);
        RealSettingsFs.create_dir_all(path)
    }
}
