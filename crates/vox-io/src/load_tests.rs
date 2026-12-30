//! `load_source` とハッシュ・キャッシュの置き場所のテスト。 期待値は feature doc の表の literal。
//! `<ハッシュ>` の期待値は、テストの中で blake3 を直接呼んで求める (vox-io のハッシュの関数は使わない)。

// feature doc の表の値 (例: 0.999969482421875) をそのまま literal で書き、f32 で正確に表せることを読み手が確かめられるようにする
#![allow(clippy::excessive_precision)]

use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use vox_model::{FrameCount, Source, SourceHash};

use crate::cache::{FRAMES_OFFSET, PcmMap};
use crate::decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, ReadSeek};
use crate::error::{DecodeError, LoadError};
use crate::fs_ops::{FileOps, FileStamp, RealFileOps};
use crate::load::{
    LoadEnv, LoadOutcome, LoadRequest, cache_dir_under, default_cache_dir, hash_file, hash_reader,
    load_source, load_source_expecting,
};
use crate::pins::PcmPins;
use crate::progress::{Flow, LoadObserver, Stage};
use crate::test_flac::{FlacSpec, build_flac, corrupt_frame};
use crate::test_ogg::{
    byte_between_pages_stream, leading_bytes_and_missing_page, skipped_sequence_stream,
};
use crate::test_support::{L14_BYTES, TempDir};
use crate::test_wav::{fmt_plain, le_f32, le_i16, le_i32, riff, wav};

const L1_EXPECTED: [f32; 4] = [0.0, 0.5, -1.0, 0.999969482421875];

/// L1: 16 bit 整数 PCM、モノラル、44100 Hz、サンプル `[0, 16384, -32768, 32767]` の WAV。
fn l1_wav() -> Vec<u8> {
    wav(
        fmt_plain(1, 1, 44100, 16),
        le_i16(&[0, 16384, -32768, 32767]),
    )
}

fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

// ---- 偽の通知・デコーダー・ファイル操作 ----

/// 呼び出しを記録する通知。 `cancel_at` の段階で割合がその値以上になった最初の呼び出しで `Cancel` を返す。
struct Recorder {
    calls: Mutex<Vec<(Stage, f64)>>,
    cancel_at: Option<(Stage, f64)>,
}

impl Recorder {
    fn new() -> Recorder {
        Recorder {
            calls: Mutex::new(Vec::new()),
            cancel_at: None,
        }
    }

    fn cancel_at(stage: Stage, fraction: f64) -> Recorder {
        Recorder {
            calls: Mutex::new(Vec::new()),
            cancel_at: Some((stage, fraction)),
        }
    }

    fn calls(&self) -> Vec<(Stage, f64)> {
        self.calls.lock().unwrap().clone()
    }

    fn fractions(&self, stage: Stage) -> Vec<f64> {
        self.calls()
            .into_iter()
            .filter(|(s, _)| *s == stage)
            .map(|(_, f)| f)
            .collect()
    }
}

impl LoadObserver for Recorder {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        self.calls.lock().unwrap().push((stage, fraction));
        match self.cancel_at {
            Some((s, f)) if s == stage && fraction >= f => Flow::Cancel,
            _ => Flow::Continue,
        }
    }
}

/// クロージャで動く偽のデコーダー。
struct FnDecoder<F>(F);

impl<F> Decoder for FnDecoder<F>
where
    F: Fn(&mut dyn DecodeSink) -> Result<AudioFormat, DecodeError> + Send + Sync,
{
    fn decode(
        &self,
        _src: &mut dyn ReadSeek,
        _len: u64,
        sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError> {
        (self.0)(sink)
    }
}

/// 呼ばれた回数を数える `DefaultDecoder`。
struct CountingDecoder {
    count: AtomicUsize,
}

impl CountingDecoder {
    fn new() -> Arc<CountingDecoder> {
        Arc::new(CountingDecoder {
            count: AtomicUsize::new(0),
        })
    }

    fn count(&self) -> usize {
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
        DefaultDecoder.decode(src, len, sink)
    }
}

/// 指定したバイト数を読んだ後は、指定した種類のエラーを返す入力。
struct FailingReader {
    inner: Box<dyn ReadSeek + Send>,
    remaining: u64,
    kind: io::ErrorKind,
}

impl Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Err(io::Error::from(self.kind));
        }
        let limit = buf.len().min(self.remaining as usize);
        let read = self.inner.read(&mut buf[..limit])?;
        self.remaining -= read as u64;
        Ok(read)
    }
}

impl Seek for FailingReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// `fail_on` 回目の `write` を、ディスクの空き不足のエラーにする出力。
struct FailingWriter {
    inner: Box<dyn Write + Send>,
    writes: usize,
    fail_on: usize,
}

impl Write for FailingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if self.writes == self.fail_on {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

type StampHook = Box<dyn Fn(usize) -> Option<io::Result<FileStamp>> + Send + Sync>;
type RenameHook = Box<dyn Fn(usize, &Path, &Path) -> io::Result<()> + Send + Sync>;
type MapHook = Box<dyn Fn(usize, &Path) + Send + Sync>;
type ExistsHook = Box<dyn Fn(&Path) + Send + Sync>;
type MapErrorHook = Box<dyn Fn(usize, &Path) -> Option<io::Error> + Send + Sync>;
type OpenHook = Box<dyn Fn(&Path) -> Option<io::Error> + Send + Sync>;
type MetadataHook = Box<dyn Fn(&Path) -> Option<io::Result<FileStamp>> + Send + Sync>;
type RemoveHook = Box<dyn Fn(&Path) -> Option<io::Result<()>> + Send + Sync>;

/// 個々の操作だけを差し替えられる偽のファイル操作 (差し替えていない操作は実際のファイルシステム)。
#[derive(Default)]
struct TestFs {
    /// `metadata` の 0 始まりの呼び出し番号を受け取り、`Some` なら結果を差し替える。
    stamp_hook: Option<StampHook>,
    open_error: Option<io::ErrorKind>,
    /// (読める最大のバイト数、その後に返すエラーの種類)
    read_fail_after: Option<(u64, io::ErrorKind)>,
    create_dir_error: bool,
    /// 一時ファイルへの `write` の呼び出しのうち、この番号 (1 始まり) のものを失敗させる。
    fail_write_number: Option<usize>,
    /// `rename` の 0 始まりの呼び出し番号と引数を受け取り、結果を返す。
    rename_hook: Option<RenameHook>,
    remove_error: bool,
    map_error: bool,
    /// `map` の本物の処理の前に、0 始まりの呼び出し番号とパスで呼ぶ。
    map_hook: Option<MapHook>,
    /// `map` の 0 始まりの呼び出し番号とパスを受け取り、`Some` ならそのエラーを返す (`map_hook` の後)。
    map_error_hook: Option<MapErrorHook>,
    /// `open_read` のパスを受け取り、`Some` ならそのエラーを返す。
    open_hook: Option<OpenHook>,
    /// `metadata` のパスを受け取り、`Some` ならその結果を返す (`stamp_hook` の前)。
    metadata_hook: Option<MetadataHook>,
    /// `remove_file` のパスを受け取り、`Some` ならその結果を返す (本物の処理はしない)。
    remove_hook: Option<RemoveHook>,
    /// `exists` の本物の処理の前に、パスで呼ぶ。
    exists_hook: Option<ExistsHook>,
    /// `set_modified` を常に失敗させる。
    set_modified_error: bool,
    map_calls: AtomicUsize,
    /// `map` と `rename` の呼び出しの順 (`map:<ファイル名>`、`rename:<元のファイル名>`)。
    events: Mutex<Vec<String>>,
    metadata_calls: AtomicUsize,
    rename_calls: AtomicUsize,
    tmp_paths: Mutex<Vec<PathBuf>>,
}

impl FileOps for TestFs {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        if let Some(hook) = &self.open_hook
            && let Some(error) = hook(path)
        {
            return Err(error);
        }
        if let Some(kind) = self.open_error {
            return Err(io::Error::from(kind));
        }
        let real = RealFileOps.open_read(path)?;
        match self.read_fail_after {
            Some((remaining, kind)) => Ok(Box::new(FailingReader {
                inner: real,
                remaining,
                kind,
            })),
            None => Ok(real),
        }
    }

    fn metadata(&self, path: &Path) -> io::Result<FileStamp> {
        if let Some(hook) = &self.metadata_hook
            && let Some(result) = hook(path)
        {
            return result;
        }
        let index = self.metadata_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = &self.stamp_hook
            && let Some(result) = hook(index)
        {
            return result;
        }
        RealFileOps.metadata(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if self.create_dir_error {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.create_dir_all(path)
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        self.tmp_paths.lock().unwrap().push(path.to_path_buf());
        let real = RealFileOps.create_new(path)?;
        match self.fail_write_number {
            Some(fail_on) => Ok(Box::new(FailingWriter {
                inner: real,
                writes: 0,
                fail_on,
            })),
            None => Ok(real),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.events
            .lock()
            .unwrap()
            .push(format!("rename:{}", file_name_text(from)));
        let index = self.rename_calls.fetch_add(1, Ordering::SeqCst);
        match &self.rename_hook {
            Some(hook) => hook(index, from, to),
            None => RealFileOps.rename(from, to),
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        if let Some(hook) = &self.remove_hook
            && let Some(result) = hook(path)
        {
            return result;
        }
        if self.remove_error {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.remove_file(path)
    }

    fn map(&self, path: &Path) -> io::Result<PcmMap> {
        let index = self.map_calls.fetch_add(1, Ordering::SeqCst);
        self.events
            .lock()
            .unwrap()
            .push(format!("map:{}", file_name_text(path)));
        if let Some(hook) = &self.map_hook {
            hook(index, path);
        }
        if let Some(hook) = &self.map_error_hook
            && let Some(error) = hook(index, path)
        {
            return Err(error);
        }
        if self.map_error {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.map(path)
    }

    fn exists(&self, path: &Path) -> bool {
        if let Some(hook) = &self.exists_hook {
            hook(path);
        }
        RealFileOps.exists(path)
    }

    fn set_modified(&self, path: &Path, time: SystemTime) -> io::Result<()> {
        if self.set_modified_error {
            return Err(denied());
        }
        RealFileOps.set_modified(path, time)
    }
}

fn file_name_text(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

// ---- 場面の準備 ----

/// 元ファイルを置く `src` と、キャッシュフォルダ `cache` (最初は存在しない) を持つ一時フォルダ。
struct Fixture {
    tmp: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Fixture {
        let fixture = Fixture {
            tmp: TempDir::new(label),
        };
        std::fs::create_dir_all(fixture.src_dir()).unwrap();
        fixture
    }

    fn src_dir(&self) -> PathBuf {
        self.tmp.path().join("src")
    }

    fn cache_dir(&self) -> PathBuf {
        self.tmp.path().join("cache")
    }

    fn pcm_dir(&self) -> PathBuf {
        self.cache_dir().join("pcm")
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.src_dir().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn request(&self, path: &Path, job_id: u64) -> LoadRequest {
        LoadRequest {
            path: path.to_path_buf(),
            cache_dir: self.cache_dir(),
            job_id,
            pcm_created: Arc::new(AtomicBool::new(false)),
        }
    }

    /// `pcm` フォルダにあるファイル名 (昇順)。 フォルダがなければ空。
    fn pcm_files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.pcm_dir()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn tmp_files(&self) -> Vec<String> {
        self.pcm_files()
            .into_iter()
            .filter(|n| n.ends_with(".pcm.tmp"))
            .collect()
    }

    /// `pcm\<ハッシュ>.pcm` に `bytes` を置く。
    fn place_pcm(&self, hash_hex: &str, bytes: &[u8]) {
        std::fs::create_dir_all(self.pcm_dir()).unwrap();
        std::fs::write(self.pcm_dir().join(format!("{hash_hex}.pcm")), bytes).unwrap();
    }

    fn read_pcm(&self, hash_hex: &str) -> Vec<u8> {
        std::fs::read(self.pcm_dir().join(format!("{hash_hex}.pcm"))).unwrap()
    }
}

fn real_env() -> LoadEnv {
    LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    }
}

fn env_with_fs(fs: Arc<TestFs>) -> LoadEnv {
    LoadEnv {
        fs,
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    }
}

fn env_with_decoder(decoder: Arc<dyn Decoder>) -> LoadEnv {
    LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder,
        pins: Arc::new(PcmPins::new()),
    }
}

fn load(fx: &Fixture, path: &Path, env: &LoadEnv) -> Result<LoadOutcome, LoadError> {
    load_source(&fx.request(path, 1), env, &Recorder::new())
}

struct Loaded {
    info: Source,
    pcm: PcmMap,
    decoded: bool,
    touch_failed: bool,
}

fn expect_loaded(result: Result<LoadOutcome, LoadError>) -> Loaded {
    assert!(
        matches!(result, Ok(LoadOutcome::Loaded { .. })),
        "Loaded を期待したが {result:?}"
    );
    match result {
        Ok(LoadOutcome::Loaded {
            info,
            pcm,
            decoded,
            touch_failed,
        }) => Loaded {
            info,
            pcm,
            decoded,
            touch_failed,
        },
        _ => unreachable!("直前の assert で Loaded と確かめた"),
    }
}

fn error_of(result: &Result<LoadOutcome, LoadError>) -> Option<&LoadError> {
    result.as_ref().err()
}

fn is_cancelled(result: &Result<LoadOutcome, LoadError>) -> bool {
    matches!(result, Ok(LoadOutcome::Cancelled))
}

fn decode_failed(file_name: &str) -> LoadError {
    LoadError::DecodeFailed {
        file_name: file_name.to_string(),
    }
}

/// 末尾に `\` を付けた、キャッシュフォルダの下の `pcm` フォルダ。
fn pcm_dir_for_error(fx: &Fixture) -> PathBuf {
    PathBuf::from(format!("{}\\pcm\\", fx.cache_dir().display()))
}

fn cache_write_failed(fx: &Fixture, file_name: &str) -> LoadError {
    LoadError::CacheWriteFailed {
        file_name: file_name.to_string(),
        pcm_dir: pcm_dir_for_error(fx),
    }
}

/// 手で組み立てた有効な `.pcm` (モノラル、44100 Hz、サンプル `[0.25]`)。 L14 とは別の内容。
fn other_valid_pcm() -> Vec<u8> {
    let mut bytes = b"VOXPCM02".to_vec();
    bytes.extend_from_slice(&44100u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(&0.25f32.to_le_bytes());
    bytes
}

/// L23 (a): 先頭 8 バイトを、古い版でも新しい版でもない `VOXPCM00` にした L14 のバイト列。
fn broken_pcm() -> Vec<u8> {
    let mut bytes = L14_BYTES.to_vec();
    bytes[7] = b'0';
    bytes
}

// ---- L10・L11・L14 ----

#[test]
fn l10_loading_does_not_change_the_source_file() {
    let fx = Fixture::new("l10");
    let path = fx.write("sine.wav", &l1_wav());
    let bytes_before = std::fs::read(&path).unwrap();
    let modified_before = std::fs::metadata(&path).unwrap().modified().unwrap();

    let result = load(&fx, &path, &real_env());
    assert!(
        matches!(result, Ok(LoadOutcome::Loaded { .. })),
        "{result:?}"
    );

    assert_eq!(std::fs::read(&path).unwrap(), bytes_before);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified_before
    );
}

#[test]
fn l11_hash_of_zero_bytes_is_the_known_blake3_value() {
    let hash = hash_reader(&mut Cursor::new(Vec::<u8>::new()), 0, &Recorder::new())
        .unwrap()
        .unwrap();
    assert_eq!(
        hash.to_string(),
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    );
}

#[test]
fn l11_hash_of_a_zero_length_stream_reports_finite_progress_ending_at_1() {
    let recorder = Recorder::new();
    hash_reader(&mut Cursor::new(Vec::<u8>::new()), 0, &recorder)
        .unwrap()
        .unwrap();
    let fractions = recorder.fractions(Stage::Hash);
    assert!(!fractions.is_empty());
    assert!(fractions.iter().all(|f| f.is_finite()));
    assert_eq!(fractions.first(), Some(&0.0));
    assert_eq!(fractions.last(), Some(&1.0));
}

#[test]
fn hash_matches_blake3_over_several_chunks_and_progress_never_decreases() {
    let data: Vec<u8> = (0..600_000u32).map(|i| (i % 251) as u8).collect();
    let recorder = Recorder::new();
    let hash = hash_reader(&mut Cursor::new(data.clone()), data.len() as u64, &recorder)
        .unwrap()
        .unwrap();
    assert_eq!(hash.to_string(), blake3_hex(&data));

    let fractions = recorder.fractions(Stage::Hash);
    assert!(fractions.len() >= 3, "{fractions:?}");
    assert_eq!(fractions.first(), Some(&0.0));
    assert_eq!(fractions.last(), Some(&1.0));
    assert!(fractions.windows(2).all(|w| w[0] <= w[1]), "{fractions:?}");
    assert!(fractions.iter().all(|f| (0.0..=1.0).contains(f)));
}

#[test]
fn hash_stops_with_none_when_the_observer_cancels() {
    let data = vec![7u8; 600_000];
    let recorder = Recorder::cancel_at(Stage::Hash, 0.4);
    let result = hash_reader(&mut Cursor::new(data.clone()), data.len() as u64, &recorder).unwrap();
    assert_eq!(result, None);
    // 最後の通知 (1.0) まで進んでいない
    assert_eq!(
        recorder.fractions(Stage::Hash).last().map(|f| *f < 1.0),
        Some(true)
    );
}

#[test]
fn l14_loaded_file_is_written_to_pcm_dir_with_the_documented_bytes() {
    let fx = Fixture::new("l14");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let expected_hash = blake3_hex(&l1);

    let loaded = expect_loaded(load(&fx, &path, &real_env()));

    assert_eq!(fx.pcm_files(), [format!("{expected_hash}.pcm")]);
    assert_eq!(fx.read_pcm(&expected_hash), L14_BYTES);
    assert_eq!(loaded.info.hash.to_string(), expected_hash);
    assert_eq!(loaded.info.path, path);
    assert_eq!(loaded.info.sample_rate, 44100);
    assert_eq!(loaded.info.channels, 1);
    assert_eq!(loaded.info.frames, FrameCount(4));
    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert_eq!(loaded.pcm.sample_rate(), 44100);
    assert_eq!(loaded.pcm.channels(), 1);
    assert_eq!(loaded.pcm.frames(), FrameCount(4));
}

#[test]
fn l14_header_frame_count_is_patched_after_decoding_many_chunks() {
    let fx = Fixture::new("l14-many");
    let samples: Vec<i16> = (0..10_000).map(|i| (i % 2000) as i16).collect();
    let bytes = wav(fmt_plain(1, 1, 44100, 16), le_i16(&samples));
    let path = fx.write("long.wav", &bytes);
    let hash = blake3_hex(&bytes);

    let loaded = expect_loaded(load(&fx, &path, &real_env()));

    let cache = fx.read_pcm(&hash);
    assert_eq!(cache.len(), 32 + 10_000 * 4);
    // フレーム数 10000 = 0x2710 (u64 のリトルエンディアン)
    assert_eq!(&cache[16..24], &[0x10, 0x27, 0, 0, 0, 0, 0, 0]);
    assert_eq!(loaded.info.frames, FrameCount(10_000));
    assert_eq!(loaded.pcm.samples().len(), 10_000);
    // 16 bit の 1999 は 1999 ÷ 32768
    assert_eq!(loaded.pcm.samples()[1999], 0.061004638671875);
    assert_eq!(loaded.pcm.samples()[2000], 0.0);
}

#[test]
fn stereo_samples_are_interleaved_and_the_frame_count_is_per_channel() {
    let fx = Fixture::new("stereo");
    let bytes = wav(
        fmt_plain(1, 2, 48000, 16),
        le_i16(&[16384, -16384, 8192, 0]),
    );
    let path = fx.write("st.wav", &bytes);

    let loaded = expect_loaded(load(&fx, &path, &real_env()));

    assert_eq!(loaded.info.channels, 2);
    assert_eq!(loaded.info.frames, FrameCount(2));
    assert_eq!(loaded.pcm.samples(), [0.5, -0.5, 0.25, 0.0]);
    assert_eq!(fx.read_pcm(&blake3_hex(&bytes)).len(), 32 + 2 * 2 * 4);
}

// ---- 読み込めない入力 (エラーの種類と優先順位) ----

#[test]
fn l30_zero_byte_file_is_decode_failed_without_panic_and_leaves_no_temp_file() {
    let fx = Fixture::new("l30");
    let path = fx.write("zero.wav", &[]);
    let recorder = Recorder::new();

    let result = load_source(&fx.request(&path, 1), &real_env(), &recorder);

    assert_eq!(error_of(&result), Some(&decode_failed("zero.wav")));
    assert!(fx.tmp_files().is_empty());
    // 0 バイトでも進捗は有限の値で、0 で割らない
    assert!(recorder.calls().iter().all(|(_, f)| f.is_finite()));
}

#[test]
fn not_found_file_is_not_found_with_the_given_path() {
    let fx = Fixture::new("not-found");
    let path = fx.src_dir().join("missing.wav");

    let result = load(&fx, &path, &real_env());

    assert_eq!(error_of(&result), Some(&LoadError::NotFound { path }));
    assert!(fx.pcm_files().is_empty());
}

#[test]
fn unreadable_file_is_read_failed_when_opening_fails() {
    let fx = Fixture::new("open-denied");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        open_error: Some(io::ErrorKind::PermissionDenied),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(error_of(&result), Some(&LoadError::ReadFailed { path }));
}

#[test]
fn open_not_found_is_not_found_even_if_the_file_existed_a_moment_ago() {
    let fx = Fixture::new("open-notfound");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        open_error: Some(io::ErrorKind::NotFound),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(error_of(&result), Some(&LoadError::NotFound { path }));
}

#[test]
fn reading_the_stamp_before_hashing_fails_with_read_failed_or_not_found() {
    let fx = Fixture::new("stamp-first");
    let path = fx.write("sine.wav", &l1_wav());
    let denied = Arc::new(TestFs {
        stamp_hook: Some(Box::new(|_| {
            Some(Err(io::Error::from(io::ErrorKind::PermissionDenied)))
        })),
        ..TestFs::default()
    });
    let result = load(&fx, &path, &env_with_fs(denied));
    assert_eq!(
        error_of(&result),
        Some(&LoadError::ReadFailed { path: path.clone() })
    );

    let gone = Arc::new(TestFs {
        stamp_hook: Some(Box::new(|_| {
            Some(Err(io::Error::from(io::ErrorKind::NotFound)))
        })),
        ..TestFs::default()
    });
    let result = load(&fx, &path, &env_with_fs(gone));
    assert_eq!(error_of(&result), Some(&LoadError::NotFound { path }));
}

#[test]
fn read_error_in_the_middle_of_hashing_is_read_failed_or_not_found() {
    let fx = Fixture::new("hash-read-error");
    let path = fx.write("sine.wav", &l1_wav());
    let denied = Arc::new(TestFs {
        read_fail_after: Some((10, io::ErrorKind::PermissionDenied)),
        ..TestFs::default()
    });
    let result = load(&fx, &path, &env_with_fs(denied));
    assert_eq!(
        error_of(&result),
        Some(&LoadError::ReadFailed { path: path.clone() })
    );
    assert!(fx.pcm_files().is_empty());

    let gone = Arc::new(TestFs {
        read_fail_after: Some((10, io::ErrorKind::NotFound)),
        ..TestFs::default()
    });
    let result = load(&fx, &path, &env_with_fs(gone));
    assert_eq!(error_of(&result), Some(&LoadError::NotFound { path }));
}

#[test]
fn l5_and_l7_sample_rate_boundaries_are_checked_on_both_sides() {
    let fx = Fixture::new("rate-bounds");
    let rates: [(u32, Option<u32>); 4] = [
        (7999, Some(7999)),
        (8000, None),
        (384000, None),
        (384001, Some(384001)),
    ];
    for (rate, rejected) in rates {
        let path = fx.write("r.wav", &wav(fmt_plain(1, 1, rate, 16), le_i16(&[1])));
        let result = load(&fx, &path, &real_env());
        match rejected {
            Some(sample_rate) => assert_eq!(
                error_of(&result),
                Some(&LoadError::UnsupportedSampleRate {
                    file_name: "r.wav".to_string(),
                    sample_rate
                }),
                "rate {rate}"
            ),
            None => {
                let loaded = expect_loaded(result);
                assert_eq!(loaded.info.sample_rate, rate);
            }
        }
    }
}

#[test]
fn l8_and_l9_stereo_loads_and_three_channels_are_rejected() {
    let fx = Fixture::new("channels");
    let stereo = fx.write("st.wav", &wav(fmt_plain(1, 2, 44100, 16), le_i16(&[1, 2])));
    assert_eq!(
        expect_loaded(load(&fx, &stereo, &real_env())).info.channels,
        2
    );

    let tri = fx.write(
        "tri.wav",
        &wav(fmt_plain(1, 3, 44100, 16), le_i16(&[1, 2, 3])),
    );
    let result = load(&fx, &tri, &real_env());
    assert_eq!(
        error_of(&result),
        Some(&LoadError::UnsupportedChannels {
            file_name: "tri.wav".to_string(),
            channels: 3
        })
    );
}

#[test]
fn l19_zero_frames_is_decode_failed_and_one_frame_loads() {
    let fx = Fixture::new("l19");
    let empty = fx.write("empty.wav", &wav(fmt_plain(1, 1, 44100, 16), Vec::new()));
    let result = load(&fx, &empty, &real_env());
    assert_eq!(error_of(&result), Some(&decode_failed("empty.wav")));
    assert!(fx.tmp_files().is_empty());
    assert!(!fx.pcm_files().iter().any(|n| n.ends_with(".pcm")));

    let one = fx.write("one.wav", &wav(fmt_plain(1, 1, 8000, 16), le_i16(&[1])));
    assert_eq!(
        expect_loaded(load(&fx, &one, &real_env())).info.frames,
        FrameCount(1)
    );
}

#[test]
fn l20_unsupported_sample_formats_are_decode_failed() {
    let fx = Fixture::new("l20");
    let cases: [(&str, Vec<u8>); 3] = [
        ("u8.wav", wav(fmt_plain(1, 1, 44100, 8), vec![0x80])),
        ("i32.wav", wav(fmt_plain(1, 1, 44100, 32), le_i32(&[1]))),
        (
            "f64.wav",
            wav(fmt_plain(3, 1, 44100, 64), 1.0f64.to_le_bytes().to_vec()),
        ),
    ];
    for (name, bytes) in cases {
        let path = fx.write(name, &bytes);
        let result = load(&fx, &path, &real_env());
        assert_eq!(error_of(&result), Some(&decode_failed(name)), "{name}");
    }
}

#[test]
fn l31_error_priority_between_format_channels_rate_and_frame_count() {
    let fx = Fixture::new("l31");
    let cases: Vec<(&str, Vec<u8>, LoadError)> = vec![
        (
            "ch0.wav",
            wav(fmt_plain(1, 0, 44100, 16), le_i16(&[1])),
            decode_failed("ch0.wav"),
        ),
        (
            "tri7999.wav",
            wav(fmt_plain(1, 3, 7999, 16), le_i16(&[0, 0, 0])),
            LoadError::UnsupportedChannels {
                file_name: "tri7999.wav".to_string(),
                channels: 3,
            },
        ),
        (
            "tri0.wav",
            wav(fmt_plain(1, 3, 44100, 16), Vec::new()),
            LoadError::UnsupportedChannels {
                file_name: "tri0.wav".to_string(),
                channels: 3,
            },
        ),
        (
            "st7999.wav",
            wav(fmt_plain(1, 2, 7999, 16), le_i16(&[0, 0])),
            LoadError::UnsupportedSampleRate {
                file_name: "st7999.wav".to_string(),
                sample_rate: 7999,
            },
        ),
        (
            "u8tri.wav",
            wav(fmt_plain(1, 3, 44100, 8), vec![0x80; 3]),
            decode_failed("u8tri.wav"),
        ),
        (
            "st7999e.wav",
            wav(fmt_plain(1, 2, 7999, 16), Vec::new()),
            LoadError::UnsupportedSampleRate {
                file_name: "st7999e.wav".to_string(),
                sample_rate: 7999,
            },
        ),
    ];
    for (name, bytes, expected) in cases {
        let path = fx.write(name, &bytes);
        let result = load(&fx, &path, &real_env());
        assert_eq!(error_of(&result), Some(&expected), "{name}");
        assert!(fx.tmp_files().is_empty(), "{name}");
    }
}

#[test]
fn format_errors_take_priority_over_a_cache_folder_that_cannot_be_created() {
    let fx = Fixture::new("priority-folder");
    let path = fx.write(
        "st7999.wav",
        &wav(fmt_plain(1, 2, 7999, 16), le_i16(&[0, 0])),
    );
    let fs = Arc::new(TestFs {
        create_dir_error: true,
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(
        error_of(&result),
        Some(&LoadError::UnsupportedSampleRate {
            file_name: "st7999.wav".to_string(),
            sample_rate: 7999
        })
    );
}

// ---- デコードの途中のエラー ----

#[test]
fn l25_decoder_error_on_the_second_packet_is_decode_failed_and_leaves_no_files() {
    let fx = Fixture::new("l25");
    let path = fx.write("bad.wav", &l1_wav());
    let decoder = FnDecoder(|sink: &mut dyn DecodeSink| {
        sink.format(AudioFormat {
            sample_rate: 44100,
            channels: 1,
        })?;
        sink.samples(&[0.0, 0.5], 46)?;
        Err(DecodeError::Corrupt)
    });

    let result = load(&fx, &path, &env_with_decoder(Arc::new(decoder)));

    assert_eq!(error_of(&result), Some(&decode_failed("bad.wav")));
    let files = fx.pcm_files();
    assert!(
        !files
            .iter()
            .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
        "{files:?}"
    );
}

#[test]
fn read_errors_and_unsupported_formats_during_decoding_are_decode_failed() {
    let fx = Fixture::new("decode-errors");
    let path = fx.write("x.wav", &l1_wav());
    let io_error = FnDecoder(|_sink: &mut dyn DecodeSink| {
        Err(DecodeError::Io(io::Error::from(
            io::ErrorKind::PermissionDenied,
        )))
    });
    let result = load(&fx, &path, &env_with_decoder(Arc::new(io_error)));
    assert_eq!(error_of(&result), Some(&decode_failed("x.wav")));

    let unsupported = FnDecoder(|_sink: &mut dyn DecodeSink| Err(DecodeError::Unsupported));
    let result = load(&fx, &path, &env_with_decoder(Arc::new(unsupported)));
    assert_eq!(error_of(&result), Some(&decode_failed("x.wav")));
    assert!(fx.tmp_files().is_empty());
}

#[test]
fn an_error_recorded_by_the_sink_wins_over_the_decoders_own_error() {
    let fx = Fixture::new("sink-wins");
    let path = fx.write("x.wav", &l1_wav());
    // デコーダーが sink のエラーを握りつぶして別のエラーを返しても、最初に起きた形式のエラーを出す
    let decoder = FnDecoder(|sink: &mut dyn DecodeSink| {
        let _ = sink.format(AudioFormat {
            sample_rate: 7999,
            channels: 1,
        });
        Err(DecodeError::Corrupt)
    });

    let result = load(&fx, &path, &env_with_decoder(Arc::new(decoder)));

    assert_eq!(
        error_of(&result),
        Some(&LoadError::UnsupportedSampleRate {
            file_name: "x.wav".to_string(),
            sample_rate: 7999
        })
    );
}

#[test]
fn a_sample_count_that_is_not_a_multiple_of_the_channel_count_is_decode_failed() {
    let fx = Fixture::new("odd-samples");
    let path = fx.write("odd.wav", &l1_wav());
    let decoder = FnDecoder(|sink: &mut dyn DecodeSink| {
        let format = AudioFormat {
            sample_rate: 44100,
            channels: 2,
        };
        sink.format(format)?;
        sink.samples(&[0.0, 0.1, 0.2], 46)?;
        Ok(format)
    });

    let result = load(&fx, &path, &env_with_decoder(Arc::new(decoder)));

    assert_eq!(error_of(&result), Some(&decode_failed("odd.wav")));
    assert!(fx.tmp_files().is_empty());
}

// ---- L26・L34: キャッシュファイルを書けない ----

#[test]
fn l26_failure_of_the_second_write_is_cache_write_failed_and_leaves_no_files() {
    let fx = Fixture::new("l26");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        fail_write_number: Some(2),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    let files = fx.pcm_files();
    assert!(
        !files
            .iter()
            .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
        "{files:?}"
    );
}

#[test]
fn l26_failure_of_the_first_write_which_is_the_header_is_also_cache_write_failed() {
    let fx = Fixture::new("l26-first");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        fail_write_number: Some(1),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    assert!(fx.tmp_files().is_empty());
}

#[test]
fn l26_header_is_the_first_write_and_the_samples_follow_in_the_second() {
    // 3 回目の書き込みを失敗させても、L1 は書き込みが 2 回だけなので成功する (境界の反対側)
    let fx = Fixture::new("l26-third");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        fail_write_number: Some(3),
        ..TestFs::default()
    });

    let loaded = expect_loaded(load(&fx, &path, &env_with_fs(fs)));

    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
}

#[test]
fn l34_pcm_folder_creation_failure_is_cache_write_failed() {
    let fx = Fixture::new("l34a");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        create_dir_error: true,
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    assert!(fx.tmp_files().is_empty());
}

#[test]
fn l34_memory_map_failure_is_cache_write_failed_and_keeps_the_renamed_pcm() {
    let fx = Fixture::new("l34b");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let fs = Arc::new(TestFs {
        map_error: true,
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    assert!(fx.tmp_files().is_empty());
    // リネーム済みの .pcm は消さない
    assert_eq!(fx.pcm_files(), [format!("{}.pcm", blake3_hex(&l1))]);
}

#[test]
fn nested_cache_folders_are_created_when_missing() {
    let fx = Fixture::new("nested-cache");
    let path = fx.write("sine.wav", &l1_wav());
    let nested = fx.tmp.path().join("a").join("b").join("cache");
    let request = LoadRequest {
        path,
        cache_dir: nested.clone(),
        job_id: 1,
        pcm_created: Arc::new(AtomicBool::new(false)),
    };

    let result = load_source(&request, &real_env(), &Recorder::new());

    assert!(
        matches!(result, Ok(LoadOutcome::Loaded { .. })),
        "{result:?}"
    );
    assert!(
        nested
            .join("pcm")
            .join(format!("{}.pcm", blake3_hex(&l1_wav())))
            .is_file()
    );
}

#[test]
fn the_error_value_pcm_dir_is_absolute_and_ends_with_a_backslash() {
    let fx = Fixture::new("abs-pcm-dir");
    let path = fx.write("sine.wav", &l1_wav());
    // 相対パスのキャッシュフォルダでも、エラーに持たせるフォルダは絶対パス
    let relative = PathBuf::from("utattemix-relative-cache-test");
    let fs = Arc::new(TestFs {
        create_dir_error: true,
        ..TestFs::default()
    });
    let request = LoadRequest {
        path,
        cache_dir: relative.clone(),
        job_id: 1,
        pcm_created: Arc::new(AtomicBool::new(false)),
    };

    let result = load_source(&request, &env_with_fs(fs), &Recorder::new());

    let Some(LoadError::CacheWriteFailed { pcm_dir, .. }) = error_of(&result) else {
        panic!("CacheWriteFailed を期待したが {result:?}");
    };
    assert!(pcm_dir.is_absolute(), "{pcm_dir:?}");
    assert!(
        pcm_dir.to_string_lossy().ends_with("\\pcm\\"),
        "{pcm_dir:?}"
    );
    assert!(
        pcm_dir
            .to_string_lossy()
            .contains("utattemix-relative-cache-test"),
        "{pcm_dir:?}"
    );
}

// ---- L35: 読み込みの間に元ファイルが変わった ----

fn stamp_with(path: &Path, change: fn(FileStamp) -> FileStamp) -> Arc<TestFs> {
    let real = RealFileOps.metadata(path).unwrap();
    Arc::new(TestFs {
        stamp_hook: Some(Box::new(move |index| {
            (index == 1).then(|| Ok(change(real)))
        })),
        ..TestFs::default()
    })
}

#[test]
fn l35_a_changed_modified_time_after_decoding_is_read_failed() {
    let fx = Fixture::new("l35a");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = stamp_with(&path, |s| FileStamp {
        modified: s.modified + Duration::from_secs(1),
        ..s
    });

    let result = load(&fx, &path, &env_with_fs(fs.clone()));

    assert_eq!(error_of(&result), Some(&LoadError::ReadFailed { path }));
    assert_eq!(fs.metadata_calls.load(Ordering::SeqCst), 2);
    let files = fx.pcm_files();
    assert!(
        !files
            .iter()
            .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
        "{files:?}"
    );
}

#[test]
fn l35_a_changed_length_after_decoding_is_read_failed() {
    let fx = Fixture::new("l35b");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = stamp_with(&path, |s| FileStamp {
        len: s.len + 1,
        ..s
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(error_of(&result), Some(&LoadError::ReadFailed { path }));
    let files = fx.pcm_files();
    assert!(
        !files
            .iter()
            .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
        "{files:?}"
    );
}

#[test]
fn l35_an_unchanged_stamp_loads_and_reads_it_exactly_twice() {
    let fx = Fixture::new("l35c");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = stamp_with(&path, |s| s);

    let loaded = expect_loaded(load(&fx, &path, &env_with_fs(fs.clone())));

    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert_eq!(fs.metadata_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn l35_failing_to_read_the_stamp_after_decoding_is_read_failed() {
    let fx = Fixture::new("l35d");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        stamp_hook: Some(Box::new(|index| {
            (index == 1).then(|| Err(io::Error::from(io::ErrorKind::NotFound)))
        })),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    // 「読めなければ」は NotFound でも「ファイルを読み取れない」
    assert_eq!(error_of(&result), Some(&LoadError::ReadFailed { path }));
    assert!(fx.tmp_files().is_empty());
}

// ---- 既存の .pcm (L23・L27) ----

#[test]
fn l23_a_valid_existing_pcm_is_used_without_decoding() {
    let fx = Fixture::new("l23c");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    fx.place_pcm(&hash, &L14_BYTES);
    let decoder = CountingDecoder::new();
    let fs = Arc::new(TestFs::default());
    let env = LoadEnv {
        fs: fs.clone(),
        decoder: decoder.clone(),
        pins: Arc::new(PcmPins::new()),
    };
    let recorder = Recorder::new();

    let loaded = expect_loaded(load_source(&fx.request(&path, 1), &env, &recorder));

    assert_eq!(decoder.count(), 0);
    assert!(!loaded.decoded);
    assert_eq!(loaded.info.hash.to_string(), hash);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert_eq!(fx.read_pcm(&hash), L14_BYTES);
    assert!(fx.tmp_files().is_empty());
    // 元ファイルの変更の確かめはデコードしたときだけ
    assert_eq!(fs.metadata_calls.load(Ordering::SeqCst), 1);
    // デコードを飛ばした時点でデコードの段階は 1
    assert_eq!(recorder.fractions(Stage::Decode), [1.0]);
}

#[test]
fn l23_a_wrong_version_or_a_truncated_pcm_is_replaced_by_decoding_again() {
    let truncated: Vec<u8> = L14_BYTES[..44].to_vec();
    for (label, existing) in [("a", broken_pcm()), ("b", truncated)] {
        let fx = Fixture::new(&format!("l23-{label}"));
        let l1 = l1_wav();
        let path = fx.write("sine.wav", &l1);
        let hash = blake3_hex(&l1);
        fx.place_pcm(&hash, &existing);
        let decoder = CountingDecoder::new();
        let env = env_with_decoder(decoder.clone());

        let loaded = expect_loaded(load(&fx, &path, &env));

        assert_eq!(decoder.count(), 1, "{label}");
        assert!(loaded.decoded, "{label}");
        assert_eq!(fx.read_pcm(&hash), L14_BYTES, "{label}");
        assert!(fx.tmp_files().is_empty(), "{label}");
    }
}

#[test]
fn l23_d_a_broken_pcm_that_cannot_be_removed_is_cache_write_failed() {
    let fx = Fixture::new("l23d");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    fx.place_pcm(&blake3_hex(&l1), &broken_pcm());
    let fs = Arc::new(TestFs {
        remove_error: true,
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    assert!(fx.tmp_files().is_empty());
}

/// L14 のバイト列を `change` で書き換え、`len` があればその長さに切り詰める。
fn l27_pcm(change: impl FnOnce(&mut Vec<u8>), len: Option<usize>) -> Vec<u8> {
    let mut bytes = L14_BYTES.to_vec();
    change(&mut bytes);
    if let Some(len) = len {
        bytes.truncate(len);
    }
    bytes
}

#[test]
fn l27_broken_existing_pcm_files_are_deleted_and_decoded_again() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("a channels 3", l27_pcm(|b| b[12] = 3, None)),
        ("b channels 0", l27_pcm(|b| b[12] = 0, None)),
        (
            "c rate 7999",
            l27_pcm(|b| b[8..12].copy_from_slice(&7999u32.to_le_bytes()), None),
        ),
        (
            "d rate 384001",
            l27_pcm(|b| b[8..12].copy_from_slice(&384001u32.to_le_bytes()), None),
        ),
        ("e frames 0", l27_pcm(|b| b[16] = 0, Some(32))),
        ("f position 14", l27_pcm(|b| b[14] = 1, None)),
        ("g position 31", l27_pcm(|b| b[31] = 1, None)),
    ];
    for (label, existing) in cases {
        let fx = Fixture::new("l27-broken");
        let l1 = l1_wav();
        let path = fx.write("sine.wav", &l1);
        let hash = blake3_hex(&l1);
        fx.place_pcm(&hash, &existing);
        let decoder = CountingDecoder::new();

        let loaded = expect_loaded(load(&fx, &path, &env_with_decoder(decoder.clone())));

        assert_eq!(decoder.count(), 1, "{label}");
        assert!(loaded.decoded, "{label}");
        assert_eq!(fx.read_pcm(&hash), L14_BYTES, "{label}");
    }
}

#[test]
fn l27_valid_existing_pcm_files_are_used_with_their_header_values() {
    // (ラベル、既存の内容、サンプルレート、チャンネル数、フレーム数)
    let cases: Vec<(&str, Vec<u8>, u32, u16, u64)> = vec![
        (
            "h rate 8000",
            l27_pcm(|b| b[8..12].copy_from_slice(&8000u32.to_le_bytes()), None),
            8000,
            1,
            4,
        ),
        (
            "i rate 384000",
            l27_pcm(|b| b[8..12].copy_from_slice(&384000u32.to_le_bytes()), None),
            384000,
            1,
            4,
        ),
        (
            "j stereo 2 frames",
            l27_pcm(
                |b| {
                    b[12] = 2;
                    b[16] = 2;
                },
                None,
            ),
            44100,
            2,
            2,
        ),
        ("k 1 frame", l27_pcm(|b| b[16] = 1, Some(36)), 44100, 1, 1),
    ];
    for (label, existing, sample_rate, channels, frames) in cases {
        let fx = Fixture::new("l27-valid");
        let l1 = l1_wav();
        let path = fx.write("sine.wav", &l1);
        let hash = blake3_hex(&l1);
        fx.place_pcm(&hash, &existing);
        let decoder = CountingDecoder::new();

        let loaded = expect_loaded(load(&fx, &path, &env_with_decoder(decoder.clone())));

        assert_eq!(decoder.count(), 0, "{label}");
        assert!(!loaded.decoded, "{label}");
        assert_eq!(loaded.info.sample_rate, sample_rate, "{label}");
        assert_eq!(loaded.info.channels, channels, "{label}");
        assert_eq!(loaded.info.frames, FrameCount(frames), "{label}");
        assert_eq!(fx.read_pcm(&hash), existing, "{label}");
    }
}

// ---- L18: リネームの失敗 ----

/// 一時ファイル名が `<ハッシュ>.<このプロセスの ID>-<ジョブ ID>.pcm.tmp` の形であること。
fn assert_tmp_name(fs: &TestFs, hash: &str, job_id: u64) {
    let paths = fs.tmp_paths.lock().unwrap();
    assert_eq!(paths.len(), 1, "{paths:?}");
    let expected = format!("{hash}.{}-{job_id}.pcm.tmp", std::process::id());
    assert_eq!(
        paths[0].file_name().unwrap().to_string_lossy(),
        expected.as_str()
    );
}

fn denied() -> io::Error {
    io::Error::from(io::ErrorKind::PermissionDenied)
}

#[test]
fn l18_a_rename_failure_with_a_valid_existing_pcm_uses_the_existing_one() {
    let fx = Fixture::new("l18a");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let placed = other_valid_pcm();
    let placed_in_hook = placed.clone();
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(move |_, _, _| {
            std::fs::write(&pcm_file, &placed_in_hook)?;
            Err(denied())
        })),
        ..TestFs::default()
    });

    let loaded = expect_loaded(load_source(
        &fx.request(&path, 7),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert_tmp_name(&fs, &hash, 7);
    assert!(fx.tmp_files().is_empty());
    assert_eq!(fx.read_pcm(&hash), placed);
    assert_eq!(loaded.pcm.samples(), [0.25]);
    assert_eq!(loaded.info.frames, FrameCount(1));
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn l18_b_a_rename_failure_without_an_existing_pcm_is_cache_write_failed() {
    let fx = Fixture::new("l18b");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(|_, _, _| Err(denied()))),
        ..TestFs::default()
    });

    let result = load_source(
        &fx.request(&path, 7),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    );

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    assert_tmp_name(&fs, &blake3_hex(&l1), 7);
    assert!(fx.pcm_files().is_empty());
}

#[test]
fn l18_b3_another_kind_of_rename_failure_without_an_existing_pcm_is_cache_write_failed() {
    let fx = Fixture::new("l18b3");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(|_, _, _| Err(io::Error::other("失敗 (テスト)")))),
        ..TestFs::default()
    });

    let result = load_source(
        &fx.request(&path, 7),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    );

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    assert_tmp_name(&fs, &blake3_hex(&l1), 7);
    assert!(fx.pcm_files().is_empty());
    // 種類が `NotFound` でも `PermissionDenied` でもないので、やり直さない
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn l18_c_a_broken_existing_pcm_is_removed_and_the_rename_is_retried_once() {
    let fx = Fixture::new("l18c");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(move |index, from, to| {
            if index == 0 {
                std::fs::write(&pcm_file, broken_pcm())?;
                Err(denied())
            } else {
                std::fs::rename(from, to)
            }
        })),
        ..TestFs::default()
    });

    let loaded = expect_loaded(load_source(
        &fx.request(&path, 7),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert_tmp_name(&fs, &hash, 7);
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fx.read_pcm(&hash), L14_BYTES);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(loaded.decoded);
    assert!(fx.tmp_files().is_empty());
}

#[test]
fn l18_d_the_retried_rename_failing_too_is_cache_write_failed() {
    let fx = Fixture::new("l18d");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(move |index, _, _| {
            if index == 0 {
                std::fs::write(&pcm_file, broken_pcm())?;
            }
            Err(denied())
        })),
        ..TestFs::default()
    });

    let result = load_source(
        &fx.request(&path, 7),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    );

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    // やり直しは 1 回だけ
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2);
    assert!(fx.tmp_files().is_empty());
}

#[test]
fn l18_e_a_broken_existing_pcm_that_cannot_be_removed_after_a_rename_failure_is_cache_write_failed()
{
    let fx = Fixture::new("l18e");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let pcm_file = fx.pcm_dir().join(format!("{}.pcm", blake3_hex(&l1)));
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(move |_, _, _| {
            std::fs::write(&pcm_file, broken_pcm())?;
            Err(denied())
        })),
        remove_error: true,
        ..TestFs::default()
    });

    let result = load_source(
        &fx.request(&path, 7),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    );

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    // 消せないのでやり直さない
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn the_temp_file_name_uses_the_process_id_and_the_job_id() {
    let fx = Fixture::new("tmp-name");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let fs = Arc::new(TestFs::default());

    expect_loaded(load_source(
        &fx.request(&path, 123),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert_tmp_name(&fs, &blake3_hex(&l1), 123);
    assert!(fx.tmp_files().is_empty());
}

// ---- キャンセルと進捗の通知 ----

#[test]
fn cancelling_at_the_start_of_each_stage_leaves_no_files() {
    for (label, stage) in [("hash", Stage::Hash), ("decode", Stage::Decode)] {
        let fx = Fixture::new(&format!("cancel-{label}"));
        let path = fx.write("sine.wav", &l1_wav());
        let recorder = Recorder::cancel_at(stage, 0.0);

        let result = load_source(&fx.request(&path, 1), &real_env(), &recorder);

        assert!(is_cancelled(&result), "{label}: {result:?}");
        let files = fx.pcm_files();
        assert!(
            !files
                .iter()
                .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
            "{label}: {files:?}"
        );
    }
}

#[test]
fn cancelling_in_the_middle_of_decoding_removes_the_temp_file() {
    let fx = Fixture::new("cancel-mid");
    let samples: Vec<i16> = vec![100; 10_000];
    let path = fx.write(
        "long.wav",
        &wav(fmt_plain(1, 1, 44100, 16), le_i16(&samples)),
    );
    // 最初のサンプルの通知は 8236 ÷ 20044 = 0.41… なので 0.3 で止まる
    let recorder = Recorder::cancel_at(Stage::Decode, 0.3);

    let result = load_source(&fx.request(&path, 1), &real_env(), &recorder);

    assert!(is_cancelled(&result), "{result:?}");
    let files = fx.pcm_files();
    assert!(
        !files
            .iter()
            .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
        "{files:?}"
    );
}

#[test]
fn cancelling_at_the_end_of_decoding_keeps_the_renamed_pcm_and_leaves_no_temp_file() {
    let fx = Fixture::new("cancel-end");
    // データの後にチャンクを置き、データの途中の通知は 1 未満、最後の通知だけが 1 になるようにする
    let bytes = riff(&[
        (b"fmt ", fmt_plain(1, 1, 44100, 16)),
        (b"data", le_i16(&[0, 16384, -32768, 32767])),
        (b"LIST", vec![0u8; 100]),
    ]);
    let path = fx.write("sine.wav", &bytes);
    let recorder = Recorder::cancel_at(Stage::Decode, 1.0);

    let result = load_source(&fx.request(&path, 1), &real_env(), &recorder);

    assert!(is_cancelled(&result), "{result:?}");
    assert_eq!(fx.pcm_files(), [format!("{}.pcm", blake3_hex(&bytes))]);
}

#[test]
fn cancelling_when_an_existing_pcm_is_used_keeps_it() {
    let fx = Fixture::new("cancel-existing");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    fx.place_pcm(&hash, &L14_BYTES);
    let recorder = Recorder::cancel_at(Stage::Decode, 1.0);

    let result = load_source(&fx.request(&path, 1), &real_env(), &recorder);

    assert!(is_cancelled(&result), "{result:?}");
    assert_eq!(fx.read_pcm(&hash), L14_BYTES);
}

#[test]
fn progress_is_reported_in_stage_order_and_never_decreases() {
    let fx = Fixture::new("progress-order");
    let samples: Vec<i16> = vec![100; 10_000];
    let path = fx.write(
        "long.wav",
        &wav(fmt_plain(1, 1, 44100, 16), le_i16(&samples)),
    );
    let recorder = Recorder::new();

    expect_loaded(load_source(&fx.request(&path, 1), &real_env(), &recorder));

    let calls = recorder.calls();
    assert_eq!(calls.first(), Some(&(Stage::Hash, 0.0)));
    assert_eq!(calls.last(), Some(&(Stage::Decode, 1.0)));
    assert!(calls.iter().all(|(s, _)| *s != Stage::Peaks));
    // ハッシュの通知がすべてデコードの通知より前にある
    let first_decode = calls.iter().position(|(s, _)| *s == Stage::Decode).unwrap();
    assert!(calls[..first_decode].iter().all(|(s, _)| *s == Stage::Hash));
    assert!(
        calls[first_decode..]
            .iter()
            .all(|(s, _)| *s == Stage::Decode)
    );
    assert_eq!(calls[first_decode], (Stage::Decode, 0.0));
    for stage in [Stage::Hash, Stage::Decode] {
        let fractions = recorder.fractions(stage);
        assert!(fractions.windows(2).all(|w| w[0] <= w[1]), "{stage:?}");
        assert!(
            fractions.iter().all(|f| (0.0..=1.0).contains(f)),
            "{stage:?}"
        );
        assert_eq!(fractions.last(), Some(&1.0), "{stage:?}");
    }
    // 4096 フレームずつ 3 回 (4096、8192、10000)。 ハッシュの 1.0 と最初の 0.0 のほかに途中の通知がある
    assert!(recorder.fractions(Stage::Decode).len() >= 5);
}

#[test]
fn decode_progress_stays_below_1_until_done_when_a_chunk_follows_the_data() {
    let fx = Fixture::new("progress-trailing");
    let samples: Vec<i16> = vec![100; 10_000];
    let bytes = riff(&[
        (b"fmt ", fmt_plain(1, 1, 44100, 16)),
        (b"data", le_i16(&samples)),
        (b"LIST", vec![0u8; 100]),
    ]);
    let path = fx.write("tagged.wav", &bytes);
    let recorder = Recorder::new();

    expect_loaded(load_source(&fx.request(&path, 1), &real_env(), &recorder));

    let fractions = recorder.fractions(Stage::Decode);
    let (last, before) = fractions.split_last().unwrap();
    assert_eq!(*last, 1.0);
    // データの終わりの位置は 20044 でファイルの長さは 20152。 20044 ÷ 20152 は 1 未満
    assert!(before.iter().all(|f| *f < 1.0), "{fractions:?}");
    assert!(before.iter().any(|f| *f > 0.99), "{fractions:?}");
}

// ---- default_cache_dir ----

#[test]
fn cache_dir_is_utattemix_cache_under_local_app_data() {
    let dir = cache_dir_under(Some("C:\\Test\\Local".into()));
    assert_eq!(dir, PathBuf::from("C:\\Test\\Local\\Utattemix\\cache"));
}

#[test]
fn cache_dir_falls_back_to_the_temp_folder_when_local_app_data_is_missing_or_empty() {
    let expected = std::env::temp_dir().join("Utattemix").join("cache");
    assert_eq!(cache_dir_under(None), expected);
    assert_eq!(cache_dir_under(Some("".into())), expected);
}

#[test]
fn default_cache_dir_reads_local_app_data() {
    let expected = match std::env::var_os("LOCALAPPDATA") {
        Some(value) if !value.is_empty() => PathBuf::from(value).join("Utattemix").join("cache"),
        _ => std::env::temp_dir().join("Utattemix").join("cache"),
    };
    assert_eq!(default_cache_dir(), expected);
}

// ---- 一時ファイルの共存 ----

#[test]
fn other_jobs_temp_files_are_left_alone() {
    let fx = Fixture::new("other-tmp");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    std::fs::create_dir_all(fx.pcm_dir()).unwrap();
    let other = format!("{hash}.99999-99.pcm.tmp");
    std::fs::write(fx.pcm_dir().join(&other), b"someone else").unwrap();

    expect_loaded(load(&fx, &path, &real_env()));
    assert!(fx.tmp_files().contains(&other));

    // 失敗でも触らない (別の内容のファイルをデコードの失敗にする)
    let bad = fx.write("bad.wav", &wav(fmt_plain(1, 1, 44100, 16), le_i16(&[5])));
    let result = load(
        &fx,
        &bad,
        &env_with_decoder(Arc::new(FnDecoder(|_: &mut dyn DecodeSink| {
            Err(DecodeError::Corrupt)
        }))),
    );
    assert_eq!(error_of(&result), Some(&decode_failed("bad.wav")));
    assert!(fx.tmp_files().contains(&other));
    assert_eq!(
        std::fs::read(fx.pcm_dir().join(&other)).unwrap(),
        b"someone else"
    );
}

#[test]
fn l3_float_wav_values_are_written_to_the_cache_unchanged() {
    // 32 bit 浮動小数点の WAV も同じ経路でキャッシュに書かれ、値が変わらない (L3)
    let fx = Fixture::new("float");
    let bytes = wav(fmt_plain(3, 1, 96000, 32), le_f32(&[0.25, -0.75, 1.5]));
    let path = fx.write("f.wav", &bytes);

    let loaded = expect_loaded(load(&fx, &path, &real_env()));

    assert_eq!(loaded.pcm.samples(), [0.25, -0.75, 1.5]);
    assert_eq!(loaded.info.sample_rate, 96000);
}

// ---- 有限でないサンプルは 0 にして書く (f081) ----

const QUIET_NAN: u32 = 0x7FC0_0000;
const SIGNALING_NAN: u32 = 0x7F80_0001;
const NEGATIVE_NAN_WITH_PAYLOAD: u32 = 0xFFC1_2345;
const POS_INF: u32 = 0x7F80_0000;
const NEG_INF: u32 = 0xFF80_0000;
/// 有限の特別な値 (正の 0、-0.0、最小の非正規化数、負の最大の非正規化数、最小の正規化数、`f32::MAX`、`-f32::MAX`、0.25)。
const FINITE_SPECIAL_BITS: [u32; 8] = [
    0x0000_0000,
    0x8000_0000,
    0x0000_0001,
    0x807F_FFFF,
    0x0080_0000,
    0x7F7F_FFFF,
    0xFF7F_FFFF,
    0x3E80_0000,
];
/// `.pcm` のヘッダーのバイト数。 サンプルはその後ろに並ぶ。
const PCM_HEADER_LEN: usize = 32;

fn floats_from_bits(bits: &[u32]) -> Vec<f32> {
    bits.iter().map(|b| f32::from_bits(*b)).collect()
}

fn bits_of(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

/// `.pcm` のバイト列のうち、ヘッダーより後ろのサンプルのビット列。
/// ヘッダーより後ろの長さが 4 の倍数でない (半端なバイトが残る) と `None`。
fn try_pcm_sample_bits(pcm: &[u8]) -> Option<Vec<u32>> {
    let (chunks, remainder) = pcm[PCM_HEADER_LEN..].as_chunks::<4>();
    remainder
        .is_empty()
        .then(|| chunks.iter().map(|c| u32::from_le_bytes(*c)).collect())
}

/// `try_pcm_sample_bits` が `None` なら失敗する。
fn pcm_sample_bits(pcm: &[u8]) -> Vec<u32> {
    try_pcm_sample_bits(pcm).unwrap_or_else(|| {
        panic!(
            "ヘッダーより後ろの長さが 4 の倍数でない (ヘッダーより後ろは {} バイト)",
            pcm.len() - PCM_HEADER_LEN
        )
    })
}

/// `.pcm` のヘッダーに書かれたフレーム数 (位置 16 の u64)。
fn pcm_header_frames(pcm: &[u8]) -> u64 {
    let start = FRAMES_OFFSET as usize;
    u64::from_le_bytes(pcm[start..start + 8].try_into().unwrap())
}

#[test]
fn try_pcm_sample_bits_is_none_on_a_partial_sample() {
    let with_tail = |tail_len: usize| {
        let mut pcm = vec![0u8; PCM_HEADER_LEN];
        pcm.extend_from_slice(&0x3E80_0000u32.to_le_bytes());
        pcm.extend_from_slice(&0x7F7F_FFFFu32.to_le_bytes());
        pcm.extend(std::iter::repeat_n(0xAAu8, tail_len));
        pcm
    };

    // 4 の倍数ならビット列を返す
    assert_eq!(
        try_pcm_sample_bits(&with_tail(0)),
        Some(vec![0x3E80_0000, 0x7F7F_FFFF])
    );
    // 余りが 1〜3 バイトなら `None`
    for tail_len in 1..=3 {
        assert_eq!(
            try_pcm_sample_bits(&with_tail(tail_len)),
            None,
            "ヘッダーより後ろの余りが {tail_len} バイト"
        );
    }
}

#[test]
fn z1_non_finite_float_wav_samples_are_written_as_positive_zero() {
    let fx = Fixture::new("z1-mono");
    let input = floats_from_bits(&[
        0x7F7F_FFFF,
        QUIET_NAN,
        SIGNALING_NAN,
        NEGATIVE_NAN_WITH_PAYLOAD,
        POS_INF,
        NEG_INF,
        0xFF7F_FFFF,
    ]);
    let path = fx.write("nan.wav", &wav(fmt_plain(3, 1, 48000, 32), le_f32(&input)));
    let expected = [0x7F7F_FFFF, 0, 0, 0, 0, 0, 0xFF7F_FFFF];

    let loaded = expect_loaded(load(&fx, &path, &real_env()));

    assert!(loaded.decoded);
    assert_eq!(bits_of(loaded.pcm.samples()), expected);
    let hash = loaded.info.hash.to_string();
    let pcm = fx.read_pcm(&hash);
    assert_eq!(pcm.len(), PCM_HEADER_LEN + 7 * 4);
    assert_eq!(pcm_header_frames(&pcm), expected.len() as u64);
    assert_eq!(pcm_sample_bits(&pcm), expected);

    // 同じファイルをもう一度読み込む (デコードしない) ときも、0 になった値を読む
    let again = expect_loaded(load(&fx, &path, &real_env()));
    assert!(!again.decoded);
    assert_eq!(bits_of(again.pcm.samples()), expected);
}

#[test]
fn z1_stereo_keeps_the_other_channel_when_one_channel_is_non_finite() {
    let fx = Fixture::new("z1-stereo");
    let input = floats_from_bits(&[
        POS_INF,
        0x3E80_0000,
        0x3E80_0000,
        QUIET_NAN,
        NEG_INF,
        SIGNALING_NAN,
    ]);
    let path = fx.write(
        "stereo.wav",
        &wav(fmt_plain(3, 2, 48000, 32), le_f32(&input)),
    );

    let loaded = expect_loaded(load(&fx, &path, &real_env()));

    let hash = loaded.info.hash.to_string();
    let pcm = fx.read_pcm(&hash);
    let expected = [0, 0x3E80_0000, 0x3E80_0000, 0, 0, 0];
    assert_eq!(pcm_header_frames(&pcm), (expected.len() / 2) as u64);
    assert_eq!(pcm_sample_bits(&pcm), expected);
}

/// `FnDecoder` で、1 チャンネルの 48000 Hz の形式のあと、`calls` の各列を順に `samples` に渡す。
fn decoder_passing(calls: Vec<Vec<f32>>) -> Arc<dyn Decoder> {
    Arc::new(FnDecoder(move |sink: &mut dyn DecodeSink| {
        let format = AudioFormat {
            sample_rate: 48000,
            channels: 1,
        };
        sink.format(format)?;
        for call in &calls {
            sink.samples(call, 0)?;
        }
        Ok(format)
    }))
}

#[test]
fn z2_non_finite_samples_from_a_decoder_are_written_as_positive_zero() {
    let fx = Fixture::new("z2");
    let path = fx.write("x.wav", &l1_wav());
    let env = env_with_decoder(decoder_passing(vec![
        floats_from_bits(&[POS_INF, 0x3E80_0000, QUIET_NAN, 0x7F7F_FFFF]),
        floats_from_bits(&[NEGATIVE_NAN_WITH_PAYLOAD, 0x8000_0000, NEG_INF]),
    ]));

    let loaded = expect_loaded(load(&fx, &path, &env));

    let expected = [0, 0x3E80_0000, 0, 0x7F7F_FFFF, 0, 0x8000_0000, 0];
    assert_eq!(bits_of(loaded.pcm.samples()), expected);
    let pcm = fx.read_pcm(&loaded.info.hash.to_string());
    assert_eq!(pcm.len(), PCM_HEADER_LEN + 7 * 4);
    assert_eq!(pcm_header_frames(&pcm), expected.len() as u64);
    assert_eq!(pcm_sample_bits(&pcm), expected);
}

#[test]
fn z3_finite_special_values_are_written_bit_for_bit() {
    let input = floats_from_bits(&FINITE_SPECIAL_BITS);

    // float の WAV
    let fx = Fixture::new("z3-wav");
    let path = fx.write("f.wav", &wav(fmt_plain(3, 1, 48000, 32), le_f32(&input)));
    let loaded = expect_loaded(load(&fx, &path, &real_env()));
    assert_eq!(bits_of(loaded.pcm.samples()), FINITE_SPECIAL_BITS);
    assert_eq!(
        pcm_sample_bits(&fx.read_pcm(&loaded.info.hash.to_string())),
        FINITE_SPECIAL_BITS
    );

    // 差し替えのデコーダー
    let fx = Fixture::new("z3-decoder");
    let path = fx.write("x.wav", &l1_wav());
    let env = env_with_decoder(decoder_passing(vec![input]));
    let loaded = expect_loaded(load(&fx, &path, &env));
    assert_eq!(bits_of(loaded.pcm.samples()), FINITE_SPECIAL_BITS);
    assert_eq!(
        pcm_sample_bits(&fx.read_pcm(&loaded.info.hash.to_string())),
        FINITE_SPECIAL_BITS
    );
}

// ---- 期待するハッシュを指定した読み込み (プロジェクトを開く f006) ----

#[test]
fn expecting_a_different_hash_reports_a_mismatch_without_decoding_or_writing_the_cache() {
    let fx = Fixture::new("expect-mismatch");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let decoder = CountingDecoder::new();
    let env = env_with_decoder(decoder.clone());
    // 期待するハッシュは、内容のハッシュの先頭の 1 ビットだけ違う
    let mut expected = *blake3::hash(&l1).as_bytes();
    expected[0] ^= 1;

    let result = load_source_expecting(
        &fx.request(&path, 1),
        &env,
        &Recorder::new(),
        Some(SourceHash(expected)),
    );

    assert!(
        matches!(result, Ok(LoadOutcome::HashMismatch { .. })),
        "HashMismatch を期待したが {result:?}"
    );
    if let Ok(LoadOutcome::HashMismatch { actual }) = result {
        assert_eq!(actual.to_string(), blake3_hex(&l1));
    }
    assert_eq!(decoder.count(), 0);
    assert!(fx.pcm_files().is_empty(), "{:?}", fx.pcm_files());
}

#[test]
fn expecting_the_same_hash_loads_like_load_source() {
    let fx = Fixture::new("expect-match");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let decoder = CountingDecoder::new();
    let env = env_with_decoder(decoder.clone());

    let result = load_source_expecting(
        &fx.request(&path, 1),
        &env,
        &Recorder::new(),
        Some(SourceHash(*blake3::hash(&l1).as_bytes())),
    );

    let loaded = expect_loaded(result);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(loaded.decoded);
    assert_eq!(decoder.count(), 1);
    assert_eq!(fx.pcm_files(), vec![format!("{}.pcm", blake3_hex(&l1))]);
}

#[test]
fn f2_corrupt_flac_load_leaves_no_cache_files() {
    let fx = Fixture::new("f2-corrupt-flac");
    let built = build_flac(
        &FlacSpec {
            channels: 1,
            block_size: 16,
            frames: 4,
            total_samples_in_header: 64,
        },
        &[],
    );
    let mut bytes = built.bytes.clone();
    corrupt_frame(&mut bytes, &built, 1);
    let path = fx.write("broken.flac", &bytes);

    let result = load(&fx, &path, &real_env());

    assert_eq!(error_of(&result), Some(&decode_failed("broken.flac")));
    let files = fx.pcm_files();
    assert!(
        !files
            .iter()
            .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
        "{files:?}"
    );
}

/// `bytes` を `file_name` で書いて読み込み、`DecodeFailed` になり、`.pcm` と `.pcm.tmp` が残らないことを確かめる。
fn assert_corrupt_ogg_load_fails_cleanly(fixture_name: &str, file_name: &str, bytes: &[u8]) {
    let fx = Fixture::new(fixture_name);
    let path = fx.write(file_name, bytes);

    let result = load(&fx, &path, &real_env());

    assert_eq!(error_of(&result), Some(&decode_failed(file_name)));
    let files = fx.pcm_files();
    assert!(
        !files
            .iter()
            .any(|n| n.ends_with(".pcm") || n.ends_with(".pcm.tmp")),
        "{files:?}"
    );
}

#[test]
fn w1_corrupt_ogg_load_leaves_no_cache_files() {
    // O3: 2 つ目と 3 つ目のページの間で sequence を飛ばした Ogg
    assert_corrupt_ogg_load_fails_cleanly(
        "w1-skipped-sequence",
        "broken.ogg",
        &skipped_sequence_stream(),
    );
    // O7: 1 つ目と 2 つ目のページの間に 1 バイトある Ogg
    assert_corrupt_ogg_load_fails_cleanly(
        "w1-byte-between-pages",
        "broken.ogg",
        &byte_between_pages_stream(),
    );
}

#[test]
fn w4_leading_bytes_and_missing_page_load_is_decode_failed() {
    // O11: 先頭の 5 バイトの後に、4 ページのうち 2 つ目を欠いた列
    assert_corrupt_ogg_load_fails_cleanly(
        "w4-leading-bytes-ogg",
        "leading.ogg",
        &leading_bytes_and_missing_page(),
    );
}

// ---- f057: 更新時刻の書き換えと、消された .pcm の扱い ----

fn modified_of(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

fn two_days_ago() -> SystemTime {
    SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60)
}

/// 一時ファイルのファイル名 (ジョブ ID は 1)。
fn tmp_name(hash: &str) -> String {
    format!("{hash}.{}-1.pcm.tmp", std::process::id())
}

#[test]
fn windows_keeps_a_mapping_across_a_rename_and_a_delete() {
    let fx = Fixture::new("f057-mapping-premise");
    std::fs::create_dir_all(fx.pcm_dir()).unwrap();
    let tmp_file = fx.pcm_dir().join("a.1-1.pcm.tmp");
    let final_file = fx.pcm_dir().join("a.pcm");
    std::fs::write(&tmp_file, L14_BYTES).unwrap();

    let map = RealFileOps.map(&tmp_file).unwrap();
    assert_eq!(map.samples(), L1_EXPECTED);

    // マップ中のファイルはリネームできて、リネームの後もマップの中身が同じ
    RealFileOps.rename(&tmp_file, &final_file).unwrap();
    assert!(final_file.exists());
    assert!(!tmp_file.exists());
    assert_eq!(map.samples(), L1_EXPECTED);

    // マップ中のファイルを消しても、マップの中身が同じ (Rust の標準ライブラリの削除は、この前提で消せる)
    RealFileOps.remove_file(&final_file).unwrap();
    assert!(!final_file.exists());
    assert_eq!(map.samples(), L1_EXPECTED);
}

#[test]
fn c4_a_created_pcm_gets_a_new_modified_time() {
    let fx = Fixture::new("c4-created");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    // リネームの直後の更新時刻を 2 日前にして、読み込みが書き換えることを確かめる
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(|_, from, to| {
            RealFileOps.rename(from, to)?;
            RealFileOps.set_modified(to, two_days_ago())
        })),
        ..TestFs::default()
    });
    let before = SystemTime::now();

    let loaded = expect_loaded(load(&fx, &path, &env_with_fs(fs)));

    assert!(loaded.decoded);
    assert!(!loaded.touch_failed);
    assert!(modified_of(&fx.pcm_dir().join(format!("{hash}.pcm"))) >= before);
}

#[test]
fn c4_a_reused_pcm_gets_a_new_modified_time() {
    let fx = Fixture::new("c4-reused");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    fx.place_pcm(&hash, &L14_BYTES);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    RealFileOps.set_modified(&pcm_file, two_days_ago()).unwrap();
    let before = SystemTime::now();
    // 境界の反対側: 読み込みの前は 2 日前
    assert!(modified_of(&pcm_file) < before - Duration::from_secs(24 * 60 * 60));

    let loaded = expect_loaded(load(&fx, &path, &real_env()));

    assert!(!loaded.decoded);
    assert!(!loaded.touch_failed);
    assert!(modified_of(&pcm_file) >= before);
}

#[test]
fn c4_a_rename_failure_that_uses_the_existing_pcm_updates_its_time() {
    let fx = Fixture::new("c4-rename-failure");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let pcm_in_hook = pcm_file.clone();
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(move |_, _, _| {
            std::fs::write(&pcm_in_hook, other_valid_pcm())?;
            RealFileOps.set_modified(&pcm_in_hook, two_days_ago())?;
            Err(denied())
        })),
        ..TestFs::default()
    });
    let before = SystemTime::now();

    let loaded = expect_loaded(load(&fx, &path, &env_with_fs(fs)));

    assert!(loaded.decoded);
    assert!(!loaded.touch_failed);
    assert_eq!(loaded.pcm.samples(), [0.25]);
    assert!(modified_of(&pcm_file) >= before);
}

#[test]
fn c4_a_failing_time_update_does_not_fail_the_load() {
    // 作ったとき
    let fx = Fixture::new("c4-touch-failed-created");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        set_modified_error: true,
        ..TestFs::default()
    });
    let loaded = expect_loaded(load(&fx, &path, &env_with_fs(fs)));
    assert!(loaded.decoded);
    assert!(loaded.touch_failed);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);

    // 使い回したとき
    let fx = Fixture::new("c4-touch-failed-reused");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    fx.place_pcm(&blake3_hex(&l1), &L14_BYTES);
    let fs = Arc::new(TestFs {
        set_modified_error: true,
        ..TestFs::default()
    });
    let loaded = expect_loaded(load(&fx, &path, &env_with_fs(fs)));
    assert!(!loaded.decoded);
    assert!(loaded.touch_failed);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);

    // 成功するときは false
    let fx = Fixture::new("c4-touch-ok");
    let path = fx.write("sine.wav", &l1_wav());
    let loaded = expect_loaded(load(&fx, &path, &real_env()));
    assert!(!loaded.touch_failed);
}

/// リネームの後 (`pcm_created` が真になった後) の `Decode` の 1.0 で `Cancel` を返す通知。
struct CancelAfterCreated(Arc<AtomicBool>);

impl LoadObserver for CancelAfterCreated {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage == Stage::Decode && fraction >= 1.0 && self.0.load(Ordering::SeqCst) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

#[test]
fn pcm_created_is_set_only_by_a_successful_rename() {
    // デコードしてリネームした: 真
    let fx = Fixture::new("created-rename");
    let path = fx.write("sine.wav", &l1_wav());
    let request = fx.request(&path, 1);
    expect_loaded(load_source(&request, &real_env(), &Recorder::new()));
    assert!(request.pcm_created.load(Ordering::SeqCst));

    // 使い回した: 偽
    let request = fx.request(&path, 2);
    let loaded = expect_loaded(load_source(&request, &real_env(), &Recorder::new()));
    assert!(!loaded.decoded);
    assert!(!request.pcm_created.load(Ordering::SeqCst));

    // リネームに失敗して既存のものを使った: 偽
    let fx = Fixture::new("created-existing");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let pcm_file = fx.pcm_dir().join(format!("{}.pcm", blake3_hex(&l1)));
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(move |_, _, _| {
            std::fs::write(&pcm_file, other_valid_pcm())?;
            Err(denied())
        })),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);
    let loaded = expect_loaded(load_source(&request, &env_with_fs(fs), &Recorder::new()));
    assert!(loaded.decoded);
    assert!(!request.pcm_created.load(Ordering::SeqCst));

    // リネームの前にキャンセルした: 偽
    let fx = Fixture::new("created-cancel-before");
    let path = fx.write("sine.wav", &l1_wav());
    let request = fx.request(&path, 1);
    let result = load_source(
        &request,
        &real_env(),
        &Recorder::cancel_at(Stage::Decode, 0.0),
    );
    assert!(is_cancelled(&result));
    assert!(!request.pcm_created.load(Ordering::SeqCst));

    // リネームの後にキャンセルした: 真で、結果は Cancelled
    let fx = Fixture::new("created-cancel-after");
    let path = fx.write("sine.wav", &l1_wav());
    let request = fx.request(&path, 1);
    let observer = CancelAfterCreated(request.pcm_created.clone());
    let result = load_source(&request, &real_env(), &observer);
    assert!(is_cancelled(&result));
    assert!(request.pcm_created.load(Ordering::SeqCst));
}

#[test]
fn c11_a_pcm_deleted_between_the_check_and_the_map_is_decoded_again() {
    let fx = Fixture::new("c11-deleted-before-map");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    fx.place_pcm(&hash, &L14_BYTES);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    // 1 回目の map (使い回しの map) の前に消す。 別のプロセスの掃除を模す
    let fs = Arc::new(TestFs {
        map_hook: Some(Box::new(move |index, _| {
            if index == 0 {
                std::fs::remove_file(&pcm_file).unwrap();
            }
        })),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(&request, &env_with_fs(fs), &Recorder::new()));

    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(request.pcm_created.load(Ordering::SeqCst));
    assert_eq!(fx.read_pcm(&hash), L14_BYTES);
    assert!(fx.tmp_files().is_empty());
}

#[test]
fn c11_a_mapping_is_taken_before_the_rename() {
    let fx = Fixture::new("c11-map-before-rename");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let fs = Arc::new(TestFs::default());

    let loaded = expect_loaded(load_source(
        &fx.request(&path, 1),
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    let tmp = tmp_name(&hash);
    assert_eq!(
        *fs.events.lock().unwrap(),
        [format!("map:{tmp}"), format!("rename:{tmp}")]
    );
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
}

#[test]
fn c11_an_existing_pcm_that_vanishes_after_a_rename_failure_is_replaced() {
    let fx = Fixture::new("c11-vanish-after-failure");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let pcm_in_rename = pcm_file.clone();
    let pcm_in_map = pcm_file.clone();
    let fs = Arc::new(TestFs {
        // 1 回目のリネームは、正しい .pcm を置いて失敗する。 2 回目は成功する
        rename_hook: Some(Box::new(move |index, from, to| {
            if index == 0 {
                std::fs::write(&pcm_in_rename, other_valid_pcm())?;
                Err(denied())
            } else {
                RealFileOps.rename(from, to)
            }
        })),
        // その .pcm の map の前に、.pcm が消える
        map_hook: Some(Box::new(move |_, path| {
            if path == pcm_in_map {
                std::fs::remove_file(path).unwrap();
            }
        })),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(
        &request,
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(request.pcm_created.load(Ordering::SeqCst));
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fx.read_pcm(&hash), L14_BYTES);
    assert!(fx.tmp_files().is_empty());
}

#[test]
fn c11_when_every_rename_fails_the_mapped_tmp_is_used() {
    let fx = Fixture::new("c11-every-rename-fails");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let pcm_in_map = pcm_file.clone();
    let fs = Arc::new(TestFs {
        // リネームは常に失敗する。 1 回目は、正しい .pcm を置いてから失敗する
        rename_hook: Some(Box::new(move |index, _, _| {
            if index == 0 {
                std::fs::write(&pcm_file, other_valid_pcm())?;
            }
            Err(denied())
        })),
        // その .pcm は map の前に消される (別のプロセスの掃除を模す)
        map_hook: Some(Box::new(move |_, path| {
            if path == pcm_in_map {
                std::fs::remove_file(path).unwrap();
            }
        })),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(
        &request,
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(!request.pcm_created.load(Ordering::SeqCst));
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2);
    // 一時ファイルは残る (24 時間後の掃除が消す)
    assert_eq!(fx.pcm_files(), [tmp_name(&hash)]);
}

/// 旗が立った後の `Decode` の 1.0 で `Cancel` を返す通知。
struct CancelAfterFlag(Arc<AtomicBool>);

impl LoadObserver for CancelAfterFlag {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage == Stage::Decode && fraction >= 1.0 && self.0.load(Ordering::SeqCst) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

#[test]
fn a_load_cancelled_after_using_only_the_tmp_removes_the_tmp() {
    let fx = Fixture::new("tmp-only-cancelled");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let pcm_in_map = pcm_file.clone();
    // 2 回目のリネームが失敗して一時ファイルのマップを使うことになった後に、旗を立てる
    let tmp_only = Arc::new(AtomicBool::new(false));
    let tmp_only_in_hook = tmp_only.clone();
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(move |index, _, _| {
            if index == 0 {
                std::fs::write(&pcm_file, other_valid_pcm())?;
            } else {
                tmp_only_in_hook.store(true, Ordering::SeqCst);
            }
            Err(denied())
        })),
        map_hook: Some(Box::new(move |_, path| {
            if path == pcm_in_map {
                std::fs::remove_file(path).unwrap();
            }
        })),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let result = load_source(
        &request,
        &env_with_fs(fs),
        &CancelAfterFlag(tmp_only.clone()),
    );

    assert!(tmp_only.load(Ordering::SeqCst));
    assert!(is_cancelled(&result));
    assert!(!request.pcm_created.load(Ordering::SeqCst));
    assert_eq!(fx.pcm_files(), Vec::<String>::new());
}

#[test]
fn the_load_holds_a_pin_from_hashing_on() {
    let fx = Fixture::new("pin-held");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let pins = Arc::new(PcmPins::new());
    let pinned_at_exists = Arc::new(AtomicBool::new(false));
    let fs = Arc::new(TestFs {
        exists_hook: Some(Box::new({
            let pins = pins.clone();
            let pinned_at_exists = pinned_at_exists.clone();
            let pcm_file = pcm_file.clone();
            move |path| {
                if path == pcm_file {
                    pinned_at_exists.store(pins.is_pinned(path), Ordering::SeqCst);
                }
            }
        })),
        ..TestFs::default()
    });
    let env = LoadEnv {
        fs,
        decoder: Arc::new(DefaultDecoder),
        pins: pins.clone(),
    };

    let loaded = expect_loaded(load(&fx, &path, &env));

    assert!(pinned_at_exists.load(Ordering::SeqCst));
    assert!(pins.is_pinned(&pcm_file));
    drop(loaded);
    assert!(!pins.is_pinned(&pcm_file));

    // キャンセルで終わった読み込みは、保護を残さない
    let fx = Fixture::new("pin-released-on-cancel");
    let path = fx.write("sine.wav", &l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let result = load_source(
        &fx.request(&path, 1),
        &env,
        &Recorder::cancel_at(Stage::Decode, 0.0),
    );
    assert!(is_cancelled(&result));
    assert!(!pins.is_pinned(&pcm_file));
}

// ---- 削除中の .pcm (Windows の delete-pending) ----
//
// 別のプロセスが消している最中のファイルは、開く・マップする・リネームの行き先にする操作が `PermissionDenied`
// になる。 その間も、ディレクトリのエントリは残っていて、`exists`・`metadata` は成功することがある。
// 偽の fs は、実ファイルを残したまま `PermissionDenied` を返して、これを表す。

fn is_pcm(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "pcm")
}

fn is_tmp(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "tmp")
}

#[test]
fn pending_delete_an_unopenable_reused_pcm_is_not_removed_and_is_decoded_again() {
    let fx = Fixture::new("pending-open");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    fx.place_pcm(&hash, &L14_BYTES);
    let removed = Arc::new(AtomicUsize::new(0));
    let removed_in_hook = removed.clone();
    let fs = Arc::new(TestFs {
        open_hook: Some(Box::new(|path| is_pcm(path).then(denied))),
        remove_hook: Some(Box::new(move |path| {
            if is_pcm(path) {
                removed_in_hook.fetch_add(1, Ordering::SeqCst);
            }
            None
        })),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(&request, &env_with_fs(fs), &Recorder::new()));

    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    // 開けないだけで、壊れているとは限らないので、消さない
    assert_eq!(removed.load(Ordering::SeqCst), 0);
}

#[test]
fn pending_delete_a_denied_map_of_the_reused_pcm_decodes_again_even_though_the_file_is_there() {
    let fx = Fixture::new("pending-map");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    fx.place_pcm(&blake3_hex(&l1), &L14_BYTES);
    let fs = Arc::new(TestFs {
        map_error_hook: Some(Box::new(|_, path| is_pcm(path).then(denied))),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(&request, &env_with_fs(fs), &Recorder::new()));

    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
}

#[test]
fn a_broken_reused_pcm_that_cannot_be_removed_is_still_cache_write_failed() {
    let fx = Fixture::new("broken-denied-remove");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    fx.place_pcm(&blake3_hex(&l1), &broken_pcm());
    let fs = Arc::new(TestFs {
        remove_hook: Some(Box::new(|path| is_pcm(path).then(|| Err(denied())))),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
}

/// リネームが 1 回目に、`.pcm` を置いて失敗する偽の fs。 `place` が真なら、正しい `.pcm` を置く。
fn rename_fails_after_placing(pcm_file: PathBuf, place: bool) -> RenameHook {
    Box::new(move |_, _, _| {
        if place {
            std::fs::write(&pcm_file, other_valid_pcm())?;
        }
        Err(denied())
    })
}

#[test]
fn pending_delete_an_unopenable_destination_after_a_rename_failure_uses_the_mapped_tmp() {
    let fx = Fixture::new("pending-dest-open");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let fs = Arc::new(TestFs {
        rename_hook: Some(rename_fails_after_placing(pcm_file, true)),
        open_hook: Some(Box::new(|path| is_pcm(path).then(denied))),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(
        &request,
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(!request.pcm_created.load(Ordering::SeqCst));
    // やり直さない。 一時ファイルは残る (24 時間後の掃除が消す)
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 1);
    assert!(fx.tmp_files().contains(&tmp_name(&hash)));
}

#[test]
fn pending_delete_a_denied_map_of_the_destination_after_a_rename_failure_uses_the_mapped_tmp() {
    let fx = Fixture::new("pending-dest-map");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
    let fs = Arc::new(TestFs {
        rename_hook: Some(rename_fails_after_placing(pcm_file, true)),
        map_error_hook: Some(Box::new(|_, path| is_pcm(path).then(denied))),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(
        &request,
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(!request.pcm_created.load(Ordering::SeqCst));
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 1);
    assert!(fx.tmp_files().contains(&tmp_name(&hash)));
}

#[test]
fn pending_delete_a_denied_metadata_of_the_destination_after_a_rename_failure_uses_the_mapped_tmp()
{
    let fx = Fixture::new("pending-dest-metadata");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let fs = Arc::new(TestFs {
        rename_hook: Some(rename_fails_after_placing(PathBuf::new(), false)),
        metadata_hook: Some(Box::new(|path| is_pcm(path).then(|| Err(denied())))),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(
        &request,
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(!request.pcm_created.load(Ordering::SeqCst));
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fx.pcm_files(), [tmp_name(&hash)]);
}

#[test]
fn a_destination_deleted_just_after_a_denied_rename_is_renamed_again() {
    let fx = Fixture::new("pending-finished");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);
    let fs = Arc::new(TestFs {
        // 1 回目は削除待ちの行き先に拒まれ、確かめるときには消え終わっている。 2 回目は成功する
        rename_hook: Some(Box::new(|index, from, to| {
            if index == 0 {
                Err(denied())
            } else {
                RealFileOps.rename(from, to)
            }
        })),
        ..TestFs::default()
    });
    let request = fx.request(&path, 1);

    let loaded = expect_loaded(load_source(
        &request,
        &env_with_fs(fs.clone()),
        &Recorder::new(),
    ));

    assert!(loaded.decoded);
    assert_eq!(loaded.pcm.samples(), L1_EXPECTED);
    assert!(request.pcm_created.load(Ordering::SeqCst));
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fx.pcm_files(), [format!("{hash}.pcm")]);
}

#[test]
fn a_denied_rename_without_a_mapped_tmp_is_cache_write_failed_even_when_the_destination_is_pending()
{
    let fx = Fixture::new("pending-no-tmp-map");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let fs = Arc::new(TestFs {
        rename_hook: Some(rename_fails_after_placing(PathBuf::new(), false)),
        metadata_hook: Some(Box::new(|path| is_pcm(path).then(|| Err(denied())))),
        // 一時ファイルをメモリマップできない
        map_error_hook: Some(Box::new(|_, path| is_tmp(path).then(denied))),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs.clone()));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 1);
    assert!(fx.pcm_files().is_empty());
}

#[test]
fn a_denied_rename_failing_again_after_the_destination_vanished_is_cache_write_failed() {
    let fx = Fixture::new("pending-retry-denied");
    let path = fx.write("sine.wav", &l1_wav());
    let fs = Arc::new(TestFs {
        rename_hook: Some(Box::new(|_, _, _| Err(denied()))),
        ..TestFs::default()
    });

    let result = load(&fx, &path, &env_with_fs(fs.clone()));

    assert_eq!(
        error_of(&result),
        Some(&cache_write_failed(&fx, "sine.wav"))
    );
    // やり直しは 1 回だけ
    assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2);
    assert!(fx.pcm_files().is_empty());
}

// ---- .pcm の版の印 (C1〜C4) ----

/// 古い版 (`VOXPCM01`) の `.pcm` の 3 通り (ラベル、内容)。 ほかの欄が正しいもの (L14 とは別のサンプル) と、長さが合わないもの、
/// 印の 8 バイトだけでヘッダーの 32 バイトに満たないもの。
fn outdated_pcms() -> Vec<(&'static str, Vec<u8>)> {
    let mut valid_fields = other_valid_pcm();
    valid_fields[..8].copy_from_slice(b"VOXPCM01");
    let mut wrong_length = L14_BYTES[..44].to_vec();
    wrong_length[..8].copy_from_slice(b"VOXPCM01");
    vec![
        ("valid fields", valid_fields),
        ("wrong length", wrong_length),
        ("magic only", b"VOXPCM01".to_vec()),
    ]
}

#[test]
fn c1_the_pcm_header_starts_with_voxpcm02() {
    let fx = Fixture::new("c1");
    let l1 = l1_wav();
    let path = fx.write("sine.wav", &l1);
    let hash = blake3_hex(&l1);

    expect_loaded(load(&fx, &path, &real_env()));

    let bytes = fx.read_pcm(&hash);
    assert_eq!(&bytes[0..8], b"VOXPCM02");
    assert_eq!(&bytes[8..12], &44100u32.to_le_bytes());
    assert_eq!(&bytes[12..14], &1u16.to_le_bytes());
    assert_eq!(&bytes[14..16], &[0, 0]);
    assert_eq!(&bytes[16..24], &4u64.to_le_bytes());
    assert_eq!(&bytes[24..32], &[0; 8]);
    assert_eq!(bytes.len(), 32 + 4 * 4);
}

#[test]
fn c2_an_outdated_pcm_is_decoded_again_and_replaced() {
    for (label, outdated) in outdated_pcms() {
        for via_expecting in [false, true] {
            let fx = Fixture::new("c2");
            let l1 = l1_wav();
            let path = fx.write("sine.wav", &l1);
            let hash = blake3_hex(&l1);
            fx.place_pcm(&hash, &outdated);
            let removed = Arc::new(AtomicUsize::new(0));
            let removed_in_hook = removed.clone();
            let fs = Arc::new(TestFs {
                remove_hook: Some(Box::new(move |_| {
                    removed_in_hook.fetch_add(1, Ordering::SeqCst);
                    None
                })),
                ..TestFs::default()
            });
            let request = fx.request(&path, 1);
            let env = env_with_fs(fs);

            let result = if via_expecting {
                load_source_expecting(
                    &request,
                    &env,
                    &Recorder::new(),
                    Some(SourceHash(*blake3::hash(&l1).as_bytes())),
                )
            } else {
                load_source(&request, &env, &Recorder::new())
            };
            let loaded = expect_loaded(result);

            let context = format!("{label} via_expecting={via_expecting}");
            assert!(loaded.decoded, "{context}");
            assert!(request.pcm_created.load(Ordering::SeqCst), "{context}");
            assert_eq!(loaded.pcm.samples(), L1_EXPECTED, "{context}");
            assert_eq!(&fx.read_pcm(&hash)[0..8], b"VOXPCM02", "{context}");
            assert_eq!(fx.read_pcm(&hash), L14_BYTES, "{context}");
            assert!(fx.tmp_files().is_empty(), "{context}");
            // 古い版は消さずに、リネームで置き換える
            assert_eq!(removed.load(Ordering::SeqCst), 0, "{context}");
        }
    }
}

#[test]
fn c3_an_outdated_pcm_that_cannot_be_removed_is_still_replaced_by_the_rename() {
    for (label, outdated) in outdated_pcms() {
        let fx = Fixture::new("c3-replace");
        let l1 = l1_wav();
        let path = fx.write("sine.wav", &l1);
        let hash = blake3_hex(&l1);
        fx.place_pcm(&hash, &outdated);
        let fs = Arc::new(TestFs {
            remove_error: true,
            ..TestFs::default()
        });
        let request = fx.request(&path, 1);

        let loaded = expect_loaded(load_source(&request, &env_with_fs(fs), &Recorder::new()));

        assert!(loaded.decoded, "{label}");
        assert!(request.pcm_created.load(Ordering::SeqCst), "{label}");
        assert_eq!(loaded.pcm.samples(), L1_EXPECTED, "{label}");
        assert_eq!(fx.read_pcm(&hash), L14_BYTES, "{label}");
    }
}

#[test]
fn c3_an_outdated_pcm_that_cannot_be_replaced_falls_back_to_the_tmp_map() {
    for (label, outdated) in outdated_pcms() {
        let fx = Fixture::new("c3-tmp");
        let l1 = l1_wav();
        let path = fx.write("sine.wav", &l1);
        let hash = blake3_hex(&l1);
        fx.place_pcm(&hash, &outdated);
        let fs = Arc::new(TestFs {
            rename_hook: Some(Box::new(|_, _, _| Err(denied()))),
            remove_error: true,
            ..TestFs::default()
        });
        let request = fx.request(&path, 1);

        let loaded = expect_loaded(load_source(
            &request,
            &env_with_fs(fs.clone()),
            &Recorder::new(),
        ));

        assert!(loaded.decoded, "{label}");
        assert_eq!(loaded.pcm.samples(), L1_EXPECTED, "{label}");
        assert!(!request.pcm_created.load(Ordering::SeqCst), "{label}");
        // 古い版は置き換わらずに残り、一時ファイルも残る (24 時間後の掃除が消す)
        assert_eq!(fx.read_pcm(&hash), outdated, "{label}");
        assert!(fx.tmp_files().contains(&tmp_name(&hash)), "{label}");
        // やり直しは 1 回だけ
        assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2, "{label}");
    }
}

#[test]
fn c3_a_rename_failure_with_an_outdated_destination_retries_once_and_then_uses_the_tmp_map() {
    let outdated = outdated_pcms().remove(0).1;
    for remove_fails in [false, true] {
        for retry_succeeds in [false, true] {
            let context = format!("remove_fails={remove_fails} retry_succeeds={retry_succeeds}");
            let fx = Fixture::new("c3-recover");
            let l1 = l1_wav();
            let path = fx.write("sine.wav", &l1);
            let hash = blake3_hex(&l1);
            let pcm_file = fx.pcm_dir().join(format!("{hash}.pcm"));
            let placed = outdated.clone();
            let fs = Arc::new(TestFs {
                rename_hook: Some(Box::new(move |index, from, to| {
                    if index == 0 {
                        std::fs::write(&pcm_file, &placed)?;
                        Err(denied())
                    } else if retry_succeeds {
                        std::fs::rename(from, to)
                    } else {
                        Err(denied())
                    }
                })),
                remove_error: remove_fails,
                ..TestFs::default()
            });
            let request = fx.request(&path, 1);

            let loaded = expect_loaded(load_source(
                &request,
                &env_with_fs(fs.clone()),
                &Recorder::new(),
            ));

            assert!(loaded.decoded, "{context}");
            assert_eq!(loaded.pcm.samples(), L1_EXPECTED, "{context}");
            assert_eq!(fs.rename_calls.load(Ordering::SeqCst), 2, "{context}");
            assert_eq!(
                request.pcm_created.load(Ordering::SeqCst),
                retry_succeeds,
                "{context}"
            );
            if retry_succeeds {
                assert_eq!(fx.read_pcm(&hash), L14_BYTES, "{context}");
                assert!(fx.tmp_files().is_empty(), "{context}");
            } else {
                assert!(fx.tmp_files().contains(&tmp_name(&hash)), "{context}");
                // 古い版は、消せたなら消えたまま (消そうとしたことの証拠)、消せないなら残る
                let pcm_name = format!("{hash}.pcm");
                assert_eq!(
                    fx.pcm_files().contains(&pcm_name),
                    remove_fails,
                    "{context}"
                );
            }
        }
    }
}

#[test]
fn c4_other_bad_headers_are_still_broken() {
    // 古い版でも新しい版でもない印 (VOXPCM00)、古い版の印に 1 バイト足りないもの (VOXPCM0、7 バイト)、
    // 新しい版の印で長さの合わないもの
    let cases = [
        ("magic 00", broken_pcm()),
        // 古い版の印に 1 バイト足りない (ヘッダーより短い) ものは、古い版ではなく壊れたもの
        ("old magic cut short", b"VOXPCM0".to_vec()),
        ("current magic wrong length", L14_BYTES[..44].to_vec()),
    ];
    for (label, existing) in cases {
        // 消されて、デコードし直される
        let fx = Fixture::new("c4-removed");
        let l1 = l1_wav();
        let path = fx.write("sine.wav", &l1);
        let hash = blake3_hex(&l1);
        fx.place_pcm(&hash, &existing);
        let decoder = CountingDecoder::new();

        let loaded = expect_loaded(load(&fx, &path, &env_with_decoder(decoder.clone())));

        assert_eq!(decoder.count(), 1, "{label}");
        assert!(loaded.decoded, "{label}");
        assert_eq!(fx.read_pcm(&hash), L14_BYTES, "{label}");

        // 消せないときは、古い版と違って CacheWriteFailed
        let fx = Fixture::new("c4-denied");
        let path = fx.write("sine.wav", &l1);
        fx.place_pcm(&hash, &existing);
        let fs = Arc::new(TestFs {
            remove_error: true,
            ..TestFs::default()
        });

        let result = load(&fx, &path, &env_with_fs(fs));

        assert_eq!(
            error_of(&result),
            Some(&cache_write_failed(&fx, "sine.wav")),
            "{label}"
        );
    }
}

// ---- ファイルのハッシュ (f223) ----

#[test]
fn f223_the_hash_of_a_file_is_the_blake3_of_its_bytes_and_reports_the_hash_stage() {
    let fx = Fixture::new("hash-file");
    let bytes = l1_wav();
    let path = fx.write("a.wav", &bytes);
    let recorder = Recorder::new();

    let found = hash_file(&RealFileOps, &path, &recorder);

    assert_eq!(
        found
            .map_err(|error| error.kind())
            .map(|hash| hash.map(|hash| hash.to_string())),
        Ok(Some(blake3_hex(&bytes)))
    );
    assert_eq!(recorder.fractions(Stage::Hash).last(), Some(&1.0));
    assert_eq!(recorder.fractions(Stage::Decode), Vec::<f64>::new());
}

#[test]
fn f223_hashing_a_file_stops_on_cancel_and_fails_when_the_file_is_missing() {
    let fx = Fixture::new("hash-file-stop");
    let path = fx.write("a.wav", &l1_wav());

    let cancelled = hash_file(&RealFileOps, &path, &Recorder::cancel_at(Stage::Hash, 1.0));
    let missing = hash_file(
        &RealFileOps,
        &path.with_file_name("none.wav"),
        &Recorder::new(),
    );

    assert_eq!(cancelled.map_err(|error| error.kind()), Ok(None));
    assert_eq!(
        missing.map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound)
    );
}
