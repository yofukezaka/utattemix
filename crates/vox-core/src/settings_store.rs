//! `settings.json` の読み書き。
//!
//! 読み込みは起動時に 1 回、UI スレッドで行ってよい。 書き込みは `SettingsWriter` のワーカースレッドで
//! 選んだ順に行い、UI を止めない。 書くときは一時ファイル `settings.json.<プロセス ID>.<連番>.tmp` に
//! 書いてからリネームして置き換える (`write_file_atomically`)。

use std::fmt;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use serde::Serialize;
use serde_json::Value;

use crate::audio_settings::{
    AudioSettings, BUFFER_CHOICES, BufferChoice, DeviceChoice, RATE_CHOICES, RateChoice,
};
use crate::cache_limit::{CACHE_LIMIT_DEFAULT_GB, CACHE_LIMIT_MAX_GB, CACHE_LIMIT_MIN_GB};
use crate::logging;

/// 設定のファイル名。
pub const SETTINGS_FILE_NAME: &str = "settings.json";

/// `sample_rate` の「ボーカル音源に合わせる」を表す語。
const KEYWORD_MATCH_COVER_VOCAL: &str = "match_cover_vocal";

/// `buffer_size` の「デバイスの既定値」を表す語。
const KEYWORD_DEVICE_DEFAULT: &str = "device_default";

/// 設定の読み書きが使うファイル操作。 テストが個々の操作だけを差し替えられるように、各メソッドは既定で
/// `RealSettingsFs` に委ねる。
pub trait SettingsFs: Send + Sync {
    /// ファイルの中身を全部読む。
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        RealSettingsFs.read(path)
    }

    /// フォルダを (親も含めて) 作る。 すでにあればそのまま成功する。
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        RealSettingsFs.create_dir_all(path)
    }

    /// 新しいファイルを書き込み用に作る。 すでにあれば失敗する。
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        RealSettingsFs.create_new(path)
    }

    /// `to` があれば置き換える。
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealSettingsFs.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealSettingsFs.remove_file(path)
    }
}

/// OS のファイルシステムに対する実装。
pub struct RealSettingsFs;

impl SettingsFs for RealSettingsFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        Ok(Box::new(file))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

/// `settings.json` を読んだ結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsLoad {
    /// ファイルがない。 既定値を使う。
    Missing,
    /// 読めた。
    Loaded(AudioSettings),
    /// 読めない (形式が違う、キーがない、選択肢にない値、読み出しの失敗)。 既定値を使い、知らせる。
    Invalid,
}

/// `settings.json` を読む。
///
/// ファイルがなければ `Missing`。 読み出しに失敗したとき、JSON として読めないとき、3 つのキー
/// (`output_device`、`sample_rate`、`buffer_size`) のどれかがないとき、値が決まった形・選択肢にないときは
/// `Invalid`。 3 つのほかのキーは無視する。
pub fn read_settings(dir: &Path, fs: &dyn SettingsFs) -> SettingsLoad {
    read_stored_settings(dir, fs).0
}

/// `settings.json` に保存する値 (オーディオ設定とキャッシュの上限)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSettings {
    pub audio: AudioSettings,
    /// キャッシュの上限 (GB)。
    pub cache_limit_gb: u32,
}

/// 書き込みの依頼の種類。 結果に付けて返し、どの知らせを出す・消すかの振り分けに使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsWriteKind {
    /// オーディオ設定を変えたことによる書き込み。
    Audio,
    /// キャッシュの上限を変えたことによる書き込み。
    CacheLimit,
}

/// `settings.json` を読み、オーディオ設定の結果とキャッシュの上限 (GB) を返す。
///
/// オーディオ設定の結果は `read_settings` と同じ。 上限は、同じバイト列から、オーディオ設定の結果とは独立に
/// 求める。 JSON のオブジェクトの `cache_limit_gb` が整数 (`as_u64` が値を返す数。 `1.0` と `1e3` は
/// 整数でない) で 1 から 1000 のときだけその値、ほかはすべて既定値 (10)。 ファイルがない、読み出せない、
/// JSON として読めないときも既定値。
pub fn read_stored_settings(dir: &Path, fs: &dyn SettingsFs) -> (SettingsLoad, u32) {
    let bytes = match fs.read(&dir.join(SETTINGS_FILE_NAME)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return (SettingsLoad::Missing, CACHE_LIMIT_DEFAULT_GB);
        }
        Err(_) => return (SettingsLoad::Invalid, CACHE_LIMIT_DEFAULT_GB),
    };
    let load = match parse_settings(&bytes) {
        Some(settings) => SettingsLoad::Loaded(settings),
        None => SettingsLoad::Invalid,
    };
    (load, parse_cache_limit_gb(&bytes))
}

/// `cache_limit_gb` を読む。 範囲内の整数でなければ既定値。
fn parse_cache_limit_gb(bytes: &[u8]) -> u32 {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return CACHE_LIMIT_DEFAULT_GB;
    };
    value
        .get("cache_limit_gb")
        .and_then(Value::as_u64)
        .and_then(|gb| u32::try_from(gb).ok())
        .filter(|gb| (CACHE_LIMIT_MIN_GB..=CACHE_LIMIT_MAX_GB).contains(gb))
        .unwrap_or(CACHE_LIMIT_DEFAULT_GB)
}

fn parse_settings(bytes: &[u8]) -> Option<AudioSettings> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let object = value.as_object()?;

    let device = match object.get("output_device")? {
        Value::Null => DeviceChoice::SystemDefault,
        Value::String(name) => DeviceChoice::Named(name.clone()),
        _ => return None,
    };
    let rate = match object.get("sample_rate")? {
        Value::String(keyword) if keyword == KEYWORD_MATCH_COVER_VOCAL => {
            RateChoice::MatchCoverVocal
        }
        Value::Number(number) => RateChoice::Fixed(choice_value(number, &RATE_CHOICES)?),
        _ => return None,
    };
    let buffer = match object.get("buffer_size")? {
        Value::String(keyword) if keyword == KEYWORD_DEVICE_DEFAULT => BufferChoice::DeviceDefault,
        Value::Number(number) => BufferChoice::Fixed(choice_value(number, &BUFFER_CHOICES)?),
        _ => return None,
    };
    Some(AudioSettings {
        device,
        rate,
        buffer,
    })
}

/// 整数 (小数点のない非負の数) で、選択肢の値のどれかのとき、その値。
fn choice_value(number: &serde_json::Number, choices: &[u32]) -> Option<u32> {
    let value = u32::try_from(number.as_u64()?).ok()?;
    choices.contains(&value).then_some(value)
}

/// 書くときの形。 フィールドの順が、ファイルのキーの順になる。
#[derive(Serialize)]
struct StoredSettingsJson<'a> {
    output_device: Option<&'a str>,
    sample_rate: StoredChoice,
    buffer_size: StoredChoice,
    cache_limit_gb: u32,
}

/// 決まった語か整数。
#[derive(Serialize)]
#[serde(untagged)]
enum StoredChoice {
    Keyword(&'static str),
    Number(u32),
}

fn encode_settings(values: &StoredSettings) -> Result<Vec<u8>, serde_json::Error> {
    let settings = &values.audio;
    let stored = StoredSettingsJson {
        output_device: match &settings.device {
            DeviceChoice::SystemDefault => None,
            DeviceChoice::Named(name) => Some(name.as_str()),
        },
        sample_rate: match settings.rate {
            RateChoice::MatchCoverVocal => StoredChoice::Keyword(KEYWORD_MATCH_COVER_VOCAL),
            RateChoice::Fixed(hz) => StoredChoice::Number(hz),
        },
        buffer_size: match settings.buffer {
            BufferChoice::DeviceDefault => StoredChoice::Keyword(KEYWORD_DEVICE_DEFAULT),
            BufferChoice::Fixed(frames) => StoredChoice::Number(frames),
        },
        cache_limit_gb: values.cache_limit_gb,
    };
    let mut bytes = serde_json::to_vec_pretty(&stored)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// `settings.json` を書けなかったこと。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsWriteError {
    /// 設定フォルダの絶対パス。 末尾に `\` を付けてある (ステータス表示の文にそのまま入れる)。
    pub dir: PathBuf,
}

impl fmt::Display for SettingsWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot write settings.json in {}", self.dir.display())
    }
}

impl std::error::Error for SettingsWriteError {}

impl SettingsWriteError {
    fn for_dir(dir: &Path) -> SettingsWriteError {
        let mut absolute = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        // 空の要素を足すと、末尾の区切りが 1 つだけになる (すでにあれば足さない)
        absolute.push("");
        SettingsWriteError { dir: absolute }
    }
}

/// `settings.json` を書く (呼んだスレッドで)。
///
/// 設定フォルダ (途中のフォルダを含む) がなければ作る。 一時ファイル `settings.json.<プロセス ID>.<連番>.tmp`
/// に書いてから `settings.json` にリネームして置き換える。 途中で失敗したら一時ファイルを消し (消せなければ
/// 残す)、`settings.json` は書く前のままにして、`SettingsWriteError` を返す。
pub fn write_settings(
    dir: &Path,
    values: &StoredSettings,
    fs: &dyn SettingsFs,
) -> Result<(), SettingsWriteError> {
    let error = || SettingsWriteError::for_dir(dir);
    let bytes = encode_settings(values).map_err(|_| error())?;
    write_file_atomically(fs, dir, SETTINGS_FILE_NAME, &bytes).map_err(|_| error())
}

/// 一時ファイル名に付ける連番。 プロセスの中で重ならないので、同じフォルダに同じプロセスから書く書き手が
/// 何人いても、一時ファイルが衝突しない。
static TMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// `dir` の `file_name` を `bytes` で置き換える (呼んだスレッドで)。
///
/// `dir` (途中のフォルダを含む) がなければ作る。 一時ファイル `<file_name>.<プロセス ID>.<連番>.tmp` に
/// 書いてから `file_name` にリネームして置き換える。 途中で失敗したら一時ファイルを消し (消せなければ残す)、
/// `file_name` は書く前のままにして、失敗の原因を返す。
pub(crate) fn write_file_atomically(
    fs: &dyn SettingsFs,
    dir: &Path,
    file_name: &str,
    bytes: &[u8],
) -> io::Result<()> {
    fs.create_dir_all(dir)?;

    let final_path = dir.join(file_name);
    let sequence = TMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!("{file_name}.{}.{sequence}.tmp", std::process::id()));
    let result =
        write_tmp_file(fs, &tmp_path, bytes).and_then(|()| fs.rename(&tmp_path, &final_path));
    if result.is_err() {
        // 消せなければ残したまま
        let _ = fs.remove_file(&tmp_path);
    }
    result
}

/// 一時ファイルを作って書き、閉じる。 同じ名前の一時ファイルが前回の異常終了で残っていれば消して作り直す
/// (プロセス ID が再使われたとき)。
fn write_tmp_file(fs: &dyn SettingsFs, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = match fs.create_new(path) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            fs.remove_file(path)?;
            fs.create_new(path)?
        }
        other => other?,
    };
    file.write_all(bytes)?;
    file.flush()?;
    // リネームの前に閉じる (Windows では開いたままのファイルをリネームできない)
    drop(file);
    Ok(())
}

/// 書き込みを待っている件数と、それが 0 になったことの通知。
pub(crate) type Pending = Arc<(Mutex<usize>, Condvar)>;

/// `wait_idle` が待つ上限。 止まったテストを失敗させるためだけの値。
pub(crate) const WAIT_IDLE_LIMIT: Duration = Duration::from_secs(30);

/// 書き込み 1 件の結果。 依頼の種類を付ける。
type WriteResult = (SettingsWriteKind, Result<(), SettingsWriteError>);

/// `settings.json` をワーカースレッドで、`write` を呼んだ順に書く。
///
/// 一時ファイル名にプロセスの中の連番が入るので、同じフォルダに 2 つ作っても一時ファイルは衝突しない。
pub struct SettingsWriter {
    requests: Option<Sender<(SettingsWriteKind, StoredSettings)>>,
    results_tx: Sender<WriteResult>,
    results: Receiver<WriteResult>,
    pending: Pending,
    dir: PathBuf,
    worker: Option<JoinHandle<()>>,
}

impl SettingsWriter {
    /// `dir` を設定フォルダとして、書き込みのワーカースレッドを始める。
    pub fn new(dir: PathBuf, fs: Arc<dyn SettingsFs>) -> SettingsWriter {
        let (requests_tx, requests_rx) =
            crossbeam_channel::unbounded::<(SettingsWriteKind, StoredSettings)>();
        let (results_tx, results) = crossbeam_channel::unbounded();
        let pending: Pending = Arc::new((Mutex::new(0), Condvar::new()));

        let worker_dir = dir.clone();
        let worker_results = results_tx.clone();
        let worker_pending = Arc::clone(&pending);
        let worker = std::thread::Builder::new()
            .name("settings-writer".to_string())
            .spawn(logging::inherit(move || {
                for (kind, settings) in requests_rx {
                    // ワーカーのパニックは失敗として報告し、次の書き込みを続ける
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        write_settings(&worker_dir, &settings, fs.as_ref())
                    }))
                    .unwrap_or_else(|payload| {
                        logging::log_panic("settings_write", payload.as_ref());
                        Err(SettingsWriteError::for_dir(&worker_dir))
                    });
                    let _ = worker_results.send((kind, result));
                    finish_one(&worker_pending);
                }
            }))
            .ok();

        SettingsWriter {
            requests: worker.as_ref().map(|_| requests_tx),
            results_tx,
            results,
            pending,
            dir,
            worker,
        }
    }

    /// 書く設定を渡す。 待たずに戻る。
    pub fn write(&self, kind: SettingsWriteKind, values: StoredSettings) {
        let Some(requests) = &self.requests else {
            // ワーカーを始められなかった。 書けなかったことにする
            let _ = self
                .results_tx
                .send((kind, Err(SettingsWriteError::for_dir(&self.dir))));
            return;
        };
        *lock(&self.pending.0) += 1;
        if requests.send((kind, values)).is_err() {
            finish_one(&self.pending);
            let _ = self
                .results_tx
                .send((kind, Err(SettingsWriteError::for_dir(&self.dir))));
        }
    }

    /// 書き込みの結果を、依頼の種類を付けて 1 件取り出す (書いた順)。 なければ `None`。
    pub fn try_recv_result(&self) -> Option<WriteResult> {
        self.results.try_recv().ok()
    }

    /// 渡した設定の書き込みがすべて終わるまで待つ (テスト用)。 30 秒で打ち切り、終わっていなければ `false`。
    #[must_use]
    pub fn wait_idle(&self) -> bool {
        self.wait_idle_for(WAIT_IDLE_LIMIT)
    }

    /// `wait_idle` の待つ上限を指定する版。
    #[must_use]
    pub(crate) fn wait_idle_for(&self, limit: Duration) -> bool {
        let (count, idle) = &*self.pending;
        let guard = lock(count);
        let (guard, _) = idle
            .wait_timeout_while(guard, limit, |count| *count > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *guard == 0
    }
}

impl Drop for SettingsWriter {
    /// 待っている書き込みを終えてから戻る。
    fn drop(&mut self) {
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 書き込み 1 件の終わりを数える。
pub(crate) fn finish_one(pending: &Pending) {
    let (count, idle) = &**pending;
    let mut guard = lock(count);
    *guard = guard.saturating_sub(1);
    if *guard == 0 {
        idle.notify_all();
    }
}
