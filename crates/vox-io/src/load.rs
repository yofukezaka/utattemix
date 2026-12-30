//! 音声ファイルの読み込み。 ハッシュの計算、デコード、キャッシュファイル (`.pcm`) の書き込みとメモリマップ。

use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use vox_model::{Source, SourceHash};

use crate::app_data::app_data_base_from;
use crate::cache::{
    FRAMES_OFFSET, HEADER_LEN, PcmHeader, PcmMap, is_outdated_version, pcm_path, tmp_path,
};
use crate::decode::{AudioFormat, DecodeSink, Decoder, ReadSeek, check_format};
use crate::error::{DecodeError, LoadError, SinkError};
use crate::fs_ops::{FileOps, FileStamp};
use crate::pins::{PcmPin, PcmPins};
use crate::progress::{Flow, LoadObserver, Stage};

/// ハッシュの計算で一度に読むバイト数。 区切りごとに進捗を通知する。
const HASH_CHUNK_BYTES: usize = 256 * 1024;

/// 読み込みの依頼。
#[derive(Debug, Clone)]
pub struct LoadRequest {
    /// 読み込む元ファイル。
    pub path: PathBuf,
    /// キャッシュフォルダ (この下の `pcm` フォルダに `.pcm` を置く)。
    pub cache_dir: PathBuf,
    /// アプリの実行中で一意のジョブ ID (一時ファイル名に使う)。
    pub job_id: u64,
    /// 読み込みが一時ファイルを `.pcm` にリネームできたとき (リネームのやり直しで成功したときを含む) に真にする。
    /// 既存の `.pcm` を使ったときと、一時ファイルのマップをそのまま使ったときは変えない。
    pub pcm_created: Arc<AtomicBool>,
}

/// 読み込みが使うファイル操作とデコーダー。
#[derive(Clone)]
pub struct LoadEnv {
    pub fs: Arc<dyn FileOps>,
    pub decoder: Arc<dyn Decoder>,
    /// `.pcm` の保護。 読み込みはハッシュを求めた直後に保護を取る。
    pub pins: Arc<PcmPins>,
}

/// 読み込みの結果。
// `PcmMap` が保護を持つので大きい。 結果は音源 1 つにつき 1 回だけ受け渡すので、箱にはしない
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum LoadOutcome {
    /// 読み込めた。 `decoded` はデコードを実行したか。 デコードの前に既存の `.pcm` を使った場合だけ `false`。
    /// デコードを実行した場合は `true` (リネームに失敗したあと既存の `.pcm` を使った場合を含む)。
    Loaded {
        info: Source,
        pcm: PcmMap,
        decoded: bool,
        /// `.pcm` の更新時刻を書き換えられなかった (読み込みは成功している)。
        touch_failed: bool,
    },
    /// 通知の戻り値 `Cancel` で止めた。 自分の一時ファイルは消してある。
    Cancelled,
    /// 期待したハッシュと内容のハッシュが違う (`load_source_expecting` だけが返す)。 デコードもキャッシュファイルの
    /// 書き込みもしていない。 `actual` は実際の内容のハッシュ。
    HashMismatch { actual: SourceHash },
}

/// 読み込みを行う。
///
/// 手順: 元ファイルの長さと最終更新時刻を読む → blake3 でハッシュを求める → `.pcm` の保護を取る
/// → 同じハッシュの正しい `.pcm` があればメモリマップして使う (マップの前に消されていたらデコードする。
/// 先頭 8 バイトが古い版の印 `VOXPCM01` のものは、ほかの欄や長さによらず使わずにデコードする)
/// → デコードして一時ファイルに書く (ヘッダーを 1 回目、サンプルを 2 回目以降の書き込みで書く)
/// → 元ファイルが変わっていないか確かめる → 一時ファイルをメモリマップする (できなければリネームの後にマップする)
/// → `.pcm` にリネームする。 リネームに失敗したら、既存の正しい `.pcm` を使うか、リネームを 1 回だけやり直す。
/// 既存の `.pcm` が消えている、または古い版で、やり直しも失敗したときは、一時ファイルのマップをそのまま使い、
/// 一時ファイルを残す (その後にキャンセルで終わったときは、マップを捨ててから消す)。
/// 使った `.pcm` の更新時刻は今に書き換える (書き換えに失敗しても読み込みは続ける)。
/// 成功以外で終わるときは、自分の一時ファイルを必ず消す。
pub fn load_source(
    req: &LoadRequest,
    env: &LoadEnv,
    obs: &dyn LoadObserver,
) -> Result<LoadOutcome, LoadError> {
    load_source_expecting(req, env, obs, None)
}

/// `load_source` と同じ手順で、ハッシュの計算の後に `expected` と比べる。 違えばデコードせずに
/// `LoadOutcome::HashMismatch` を返す (プロジェクトを開くときの、保存時と同じ内容かの確かめに使う)。
/// `expected` が `None` なら `load_source` と同じ。
pub fn load_source_expecting(
    req: &LoadRequest,
    env: &LoadEnv,
    obs: &dyn LoadObserver,
    expected: Option<SourceHash>,
) -> Result<LoadOutcome, LoadError> {
    let job = Job::new(req, env, obs);

    // エラーの優先順位 1: 元ファイルを開けない・長さと最終更新時刻を読めない・ハッシュの途中で読めない
    let stamp = job.fs.metadata(&req.path).map_err(|e| job.read_error(&e))?;
    let mut reader = job
        .fs
        .open_read(&req.path)
        .map_err(|e| job.read_error(&e))?;
    let Some(hash) = hash_reader(&mut reader, stamp.len, obs).map_err(|e| job.read_error(&e))?
    else {
        return Ok(LoadOutcome::Cancelled);
    };
    if expected.is_some_and(|expected| expected != hash) {
        return Ok(LoadOutcome::HashMismatch { actual: hash });
    }
    let hash_hex = hash.to_string();
    let pcm_file = pcm_path(&job.pcm_dir, &hash_hex);

    // `.pcm` の有無を見る前に保護を取る。 返す `PcmMap` が持ち続けるので、掃除は使用中の `.pcm` を消さない
    let pin = env.pins.pin(&req.cache_dir, hash);

    // 同じハッシュの正しい .pcm があれば、デコードせずに使う。 壊れたものは消して、デコードし直す。
    // 古い版 (印が `VOXPCM01`) と、開けない・マップできない (別のプロセスが消した、または消している最中) ものは、
    // 消さずにデコードし直す (古い版は、書き終えた一時ファイルのリネームで置き換える)
    if job.fs.exists(&pcm_file) {
        match check_existing(job.fs, &pcm_file) {
            Existing::Valid => match job.fs.map(&pcm_file) {
                Ok(pcm) => {
                    let touch_failed = job.touch(&pcm_file);
                    return job.finish(hash, pcm, pin, false, touch_failed);
                }
                Err(e) if is_unavailable(&e) => {}
                Err(_) => return Err(job.cache_error()),
            },
            Existing::Broken => {
                remove_if_present(job.fs, &pcm_file).map_err(|_| job.cache_error())?;
            }
            Existing::Outdated | Existing::Unavailable { .. } => {}
        }
    }

    job.decode_and_store(hash, &hash_hex, &pcm_file, pin, stamp, &mut reader)
}

/// リネームの失敗からの回復の結果。
enum Recovered {
    /// 正しい既存の `.pcm` をメモリマップした。 一時ファイルは消してある。
    Existing(PcmMap),
    /// リネームのやり直しが成功した。
    Renamed,
    /// 行き先の `.pcm` を使えない・置き換えられない。 一時ファイルのマップをそのまま使い、一時ファイルは
    /// 残す (24 時間後の掃除が消す)。 次の場合がある。
    /// - 行き先の `.pcm` が消えている最中 (開けない・マップできない・`metadata` が `PermissionDenied`)
    /// - 行き先の `.pcm` が消えていて、やり直したリネームも失敗した
    /// - 行き先の `.pcm` が古い版で、やり直したリネームも失敗した
    TmpOnly,
}

/// 1 回の読み込みで共有する値。
struct Job<'a> {
    req: &'a LoadRequest,
    env: &'a LoadEnv,
    fs: &'a dyn FileOps,
    obs: &'a dyn LoadObserver,
    file_name: String,
    pcm_dir: PathBuf,
    /// エラーに持たせる、末尾に `\` を付けた絶対パスの `pcm` フォルダ。
    pcm_dir_for_error: PathBuf,
}

impl<'a> Job<'a> {
    fn new(req: &'a LoadRequest, env: &'a LoadEnv, obs: &'a dyn LoadObserver) -> Job<'a> {
        let pcm_dir = req.cache_dir.join("pcm");
        let absolute = std::path::absolute(&pcm_dir).unwrap_or_else(|_| pcm_dir.clone());
        let mut with_separator = absolute.into_os_string();
        with_separator.push(MAIN_SEPARATOR_STR);
        Job {
            req,
            env,
            fs: env.fs.as_ref(),
            obs,
            file_name: file_name_of(&req.path),
            pcm_dir,
            pcm_dir_for_error: PathBuf::from(with_separator),
        }
    }

    fn decode_failed(&self) -> LoadError {
        LoadError::DecodeFailed {
            file_name: self.file_name.clone(),
        }
    }

    fn cache_error(&self) -> LoadError {
        LoadError::CacheWriteFailed {
            file_name: self.file_name.clone(),
            pcm_dir: self.pcm_dir_for_error.clone(),
        }
    }

    /// 元ファイルの開く・読む操作のエラー。 ファイルがなければ `NotFound`、それ以外は `ReadFailed`。
    fn read_error(&self, error: &io::Error) -> LoadError {
        if error.kind() == io::ErrorKind::NotFound {
            LoadError::NotFound {
                path: self.req.path.clone(),
            }
        } else {
            LoadError::ReadFailed {
                path: self.req.path.clone(),
            }
        }
    }

    /// `.pcm` の更新時刻を今にする (掃除が「最後に使った時刻」の古いものから消すため)。
    /// 書き換えられなかったら `true`。 読み込みは失敗させない。
    fn touch(&self, pcm_file: &Path) -> bool {
        self.fs.set_modified(pcm_file, SystemTime::now()).is_err()
    }

    /// メモリマップした `pcm` を結果にする。 デコードの段階をここで完了とする。
    fn finish(
        &self,
        hash: SourceHash,
        pcm: PcmMap,
        pin: PcmPin,
        decoded: bool,
        touch_failed: bool,
    ) -> Result<LoadOutcome, LoadError> {
        if self.obs.progress(Stage::Decode, 1.0) == Flow::Cancel {
            return Ok(LoadOutcome::Cancelled);
        }
        let info = Source {
            hash,
            path: self.req.path.clone(),
            sample_rate: pcm.sample_rate(),
            channels: pcm.channels(),
            frames: pcm.frames(),
            generated: None,
        };
        Ok(LoadOutcome::Loaded {
            info,
            pcm: pcm.with_pin(pin),
            decoded,
            touch_failed,
        })
    }

    fn decode_and_store(
        &self,
        hash: SourceHash,
        hash_hex: &str,
        pcm_file: &Path,
        pin: PcmPin,
        stamp: FileStamp,
        reader: &mut Box<dyn ReadSeek + Send>,
    ) -> Result<LoadOutcome, LoadError> {
        if self.obs.progress(Stage::Decode, 0.0) == Flow::Cancel {
            return Ok(LoadOutcome::Cancelled);
        }
        reader
            .seek(SeekFrom::Start(0))
            .map_err(|e| self.read_error(&e))?;

        let tmp_file = tmp_path(&self.pcm_dir, hash_hex, std::process::id(), self.req.job_id);
        let mut sink = CacheSink::new(self, &tmp_file, stamp.len);
        let result = self.env.decoder.decode(&mut **reader, stamp.len, &mut sink);

        // 優先順位 2〜5: 先に起きたものを出す。 受け手が記録したエラーを、デコーダーが返したエラーより優先する
        if sink.cancelled {
            return Ok(LoadOutcome::Cancelled);
        }
        if let Some(failure) = sink.failure.take() {
            return Err(failure);
        }
        match result {
            Ok(_) => {}
            Err(DecodeError::Sink(SinkError::Cancelled)) => return Ok(LoadOutcome::Cancelled),
            Err(DecodeError::Sink(SinkError::Load(error))) => return Err(error),
            Err(DecodeError::Unsupported | DecodeError::Corrupt | DecodeError::Io(_)) => {
                return Err(self.decode_failed());
            }
        }

        // フレーム数 0 (と、サンプル数がチャンネル数で割り切れない) はデコードできないとする
        let channels = u64::from(sink.channels);
        let Some(mut writer) = sink.writer.take() else {
            return Err(self.decode_failed());
        };
        if channels == 0 || sink.total_samples == 0 || !sink.total_samples.is_multiple_of(channels)
        {
            return Err(self.decode_failed());
        }
        let frames = sink.total_samples / channels;
        writer.flush().map_err(|_| self.cache_error())?;
        drop(writer);

        // 元ファイルの長さと最終更新時刻が、ハッシュの計算を始める前と同じことを確かめる
        match self.fs.metadata(&self.req.path) {
            Ok(after) if after == stamp => {}
            _ => {
                return Err(LoadError::ReadFailed {
                    path: self.req.path.clone(),
                });
            }
        }

        // ヘッダーのフレーム数を書き込む (デコードが終わるまで分からないため、1 回目の書き込みでは 0 にしてある)
        self.fs
            .write_at(&tmp_file, FRAMES_OFFSET, &frames.to_le_bytes())
            .map_err(|_| self.cache_error())?;

        // リネームの前に一時ファイルをメモリマップする。 マップは、元のファイルがリネームされても消されても
        // 中身を持ち続けるので、リネームの後に別のプロセスの掃除が `.pcm` を消しても読み込みは失敗しない。
        // マップできなかったら、リネームの後にマップする。
        let mut tmp_map = self.fs.map(&tmp_file).ok();

        let mut tmp_only = false;
        let (pcm, touch_failed) = match self.fs.rename(&tmp_file, pcm_file) {
            Ok(()) => {
                sink.tmp_pending = false;
                self.req.pcm_created.store(true, Ordering::SeqCst);
                self.after_rename(&mut tmp_map, pcm_file)?
            }
            Err(rename_error) => {
                match self.recover_from_rename_failure(
                    &rename_error,
                    &mut sink,
                    &tmp_file,
                    pcm_file,
                    &mut tmp_map,
                )? {
                    Recovered::Existing(existing) => {
                        let touch_failed = self.touch(pcm_file);
                        (existing, touch_failed)
                    }
                    Recovered::Renamed => self.after_rename(&mut tmp_map, pcm_file)?,
                    Recovered::TmpOnly => match tmp_map.take() {
                        Some(pcm) => {
                            tmp_only = true;
                            (pcm, false)
                        }
                        None => return Err(self.cache_error()),
                    },
                }
            }
        };
        let outcome = self.finish(hash, pcm, pin, true, touch_failed);
        // キャンセルで終わったら、使われない一時ファイルを消す。 `finish` が返るときにマップは捨てられている
        if tmp_only && matches!(outcome, Ok(LoadOutcome::Cancelled)) {
            let _ = self.fs.remove_file(&tmp_file);
        }
        outcome
    }

    /// リネームが成功した後。 `.pcm` の更新時刻を書き換え、使うマップを返す。
    fn after_rename(
        &self,
        tmp_map: &mut Option<PcmMap>,
        pcm_file: &Path,
    ) -> Result<(PcmMap, bool), LoadError> {
        let touch_failed = self.touch(pcm_file);
        let pcm = match tmp_map.take() {
            Some(pcm) => pcm,
            None => self.fs.map(pcm_file).map_err(|_| self.cache_error())?,
        };
        Ok((pcm, touch_failed))
    }

    /// リネームが失敗したとき。 行き先の `.pcm` の `metadata` で場合を分ける。
    /// - 成功 (ある): 正しければそれを使う。 壊れていれば消して、リネームを 1 回だけやり直す。 古い版なら、消そうとして
    ///   (消せなくても失敗にしない)、リネームを 1 回だけやり直し、やり直しも失敗したら、一時ファイルのマップを
    ///   そのまま使う。 開けない・マップできない理由が `PermissionDenied` なら、別のプロセスが消している最中なので、
    ///   やり直さず、一時ファイルのマップをそのまま使う。 `NotFound` なら、消えたところなので、やり直す。
    ///   やり直しも失敗したら、一時ファイルのマップをそのまま使う。
    /// - `PermissionDenied`: 消している最中。 やり直さず、一時ファイルのマップをそのまま使う。
    /// - `NotFound`: 消え終わったところかもしれない。 リネームの失敗が `NotFound` か `PermissionDenied` なら、
    ///   1 回だけやり直す。 ほかの種類の失敗なら、やり直さない。 やり直しの失敗は、`CacheWriteFailed`。
    ///
    /// 一時ファイルのマップがないときは、一時ファイルのマップをそのまま使えないので、`CacheWriteFailed`。
    fn recover_from_rename_failure(
        &self,
        rename_error: &io::Error,
        sink: &mut CacheSink<'_>,
        tmp_file: &Path,
        pcm_file: &Path,
        tmp_map: &mut Option<PcmMap>,
    ) -> Result<Recovered, LoadError> {
        let mut vanished = false;
        let mut outdated = false;
        match self.fs.metadata(pcm_file) {
            Ok(_) => match check_existing(self.fs, pcm_file) {
                Existing::Valid => match self.fs.map(pcm_file) {
                    Ok(existing) => {
                        // 一時ファイルのマップを捨ててから消す
                        *tmp_map = None;
                        sink.discard_tmp();
                        return Ok(Recovered::Existing(existing));
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => vanished = true,
                    Err(e) if is_unavailable(&e) => return self.use_tmp_only(sink, tmp_map),
                    Err(_) => return Err(self.cache_error()),
                },
                Existing::Broken => {
                    remove_if_present(self.fs, pcm_file).map_err(|_| self.cache_error())?;
                }
                Existing::Outdated => {
                    // 消せなくても読み込みは失敗させない。 リネームのやり直しが置き換えられればそれでよく、
                    // 置き換えられなければ一時ファイルのマップを使う
                    let _ = remove_if_present(self.fs, pcm_file);
                    outdated = true;
                }
                Existing::Unavailable { gone: true } => vanished = true,
                Existing::Unavailable { gone: false } => return self.use_tmp_only(sink, tmp_map),
            },
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                return self.use_tmp_only(sink, tmp_map);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && is_unavailable(rename_error) => {}
            Err(_) => return Err(self.cache_error()),
        }
        match self.fs.rename(tmp_file, pcm_file) {
            Ok(()) => {
                sink.tmp_pending = false;
                self.req.pcm_created.store(true, Ordering::SeqCst);
                Ok(Recovered::Renamed)
            }
            Err(_) if vanished || outdated => self.use_tmp_only(sink, tmp_map),
            Err(_) => Err(self.cache_error()),
        }
    }

    /// 一時ファイルのマップをそのまま使う。 マップがなければ `CacheWriteFailed`。
    fn use_tmp_only(
        &self,
        sink: &mut CacheSink<'_>,
        tmp_map: &Option<PcmMap>,
    ) -> Result<Recovered, LoadError> {
        if tmp_map.is_none() {
            return Err(self.cache_error());
        }
        // 一時ファイルは残す (24 時間後の掃除が消す)
        sink.tmp_pending = false;
        Ok(Recovered::TmpOnly)
    }
}

/// 有限でない値 (NaN、+∞、-∞) は正の 0 にし、有限の値 (-0.0 と非正規化数を含む) はビット単位でそのまま返す。
fn finite_or_zero(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

/// 一時ファイルに書く `DecodeSink`。 受け取ったサンプルのうち、有限でない値 (NaN、±∞) は正の 0 にし、
/// 有限の値はそのまま書く。 ヒープには溜めない。
/// 破棄するとき、リネームしていない一時ファイルを消す。
struct CacheSink<'a> {
    job: &'a Job<'a>,
    tmp_file: &'a Path,
    src_len: u64,
    writer: Option<Box<dyn Write + Send>>,
    /// 一時ファイルを作ってあり、まだリネームしていない。
    tmp_pending: bool,
    channels: u16,
    total_samples: u64,
    last_fraction: f64,
    bytes: Vec<u8>,
    /// 最初に起きたエラー。
    failure: Option<LoadError>,
    cancelled: bool,
}

impl<'a> CacheSink<'a> {
    fn new(job: &'a Job<'a>, tmp_file: &'a Path, src_len: u64) -> CacheSink<'a> {
        CacheSink {
            job,
            tmp_file,
            src_len,
            writer: None,
            tmp_pending: false,
            channels: 0,
            total_samples: 0,
            last_fraction: 0.0,
            bytes: Vec::new(),
            failure: None,
            cancelled: false,
        }
    }

    /// 最初のエラーを記録して `SinkError` にする。
    fn fail(&mut self, error: LoadError) -> SinkError {
        let first = self.failure.get_or_insert(error);
        SinkError::Load(first.clone())
    }

    fn fail_cache(&mut self) -> SinkError {
        let error = self.job.cache_error();
        self.fail(error)
    }

    /// 一時ファイルを消す。 書き込み用に開いたままなら閉じてから消す。
    fn discard_tmp(&mut self) {
        self.writer = None;
        if self.tmp_pending {
            let _ = self.job.fs.remove_file(self.tmp_file);
            self.tmp_pending = false;
        }
    }

    /// 一時ファイルを新しく作る。 同じ名前が残っていれば (異常終了の跡。 名前はこのジョブだけのもの) 消して作り直す。
    fn create_tmp(&self) -> io::Result<Box<dyn Write + Send>> {
        match self.job.fs.create_new(self.tmp_file) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                self.job.fs.remove_file(self.tmp_file)?;
                self.job.fs.create_new(self.tmp_file)
            }
            other => other,
        }
    }
}

impl Drop for CacheSink<'_> {
    fn drop(&mut self) {
        self.discard_tmp();
    }
}

impl DecodeSink for CacheSink<'_> {
    fn format(&mut self, f: AudioFormat) -> Result<(), SinkError> {
        // 優先順位 2〜4 (形式、チャンネル数、サンプルレート) は、キャッシュのエラー (5) より先に確かめる
        if let Err(error) = check_format(&self.job.file_name, &f) {
            return Err(self.fail(error));
        }
        if self.writer.is_some() {
            let error = self.job.decode_failed();
            return Err(self.fail(error));
        }
        // pcm フォルダはサンプルを書く前に作る
        if self.job.fs.create_dir_all(&self.job.pcm_dir).is_err() {
            return Err(self.fail_cache());
        }
        let Ok(mut writer) = self.create_tmp() else {
            return Err(self.fail_cache());
        };
        self.tmp_pending = true;
        // 1 回目の書き込み: ヘッダーの 32 バイト。 フレーム数はデコードが終わってから書く
        let header = PcmHeader {
            sample_rate: f.sample_rate,
            channels: f.channels,
            frames: 0,
        };
        if writer.write_all(&header.to_bytes()).is_err() {
            return Err(self.fail_cache());
        }
        self.writer = Some(writer);
        self.channels = f.channels;
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], bytes_read: u64) -> Result<(), SinkError> {
        self.bytes.clear();
        for sample in interleaved {
            self.bytes
                .extend_from_slice(&finite_or_zero(*sample).to_le_bytes());
        }
        let Some(writer) = self.writer.as_mut() else {
            // 形式の通知より前のサンプルは、デコーダーの契約違反
            let error = self.job.decode_failed();
            return Err(self.fail(error));
        };
        if writer.write_all(&self.bytes).is_err() {
            return Err(self.fail_cache());
        }
        self.total_samples += interleaved.len() as u64;

        let fraction = fraction_of(bytes_read, self.src_len).max(self.last_fraction);
        self.last_fraction = fraction;
        if self.job.obs.progress(Stage::Decode, fraction) == Flow::Cancel {
            self.cancelled = true;
            return Err(SinkError::Cancelled);
        }
        Ok(())
    }

    /// これまでに通知したデコードの段階の最後の割合 (走査の間は 0) で通知し、`Cancel` ならキャンセルの印を付ける。
    fn check_cancel(&mut self) -> Result<(), SinkError> {
        if self.job.obs.progress(Stage::Decode, self.last_fraction) == Flow::Cancel {
            self.cancelled = true;
            return Err(SinkError::Cancelled);
        }
        Ok(())
    }
}

/// すでにある同じハッシュの `.pcm` の状態。
enum Existing {
    /// ヘッダーと長さが正しい。
    Valid,
    /// 開けない・読めない理由が `NotFound`・`PermissionDenied` 以外のもの、または開けたが中身が正しくないもの
    /// (古い版の印のものを除く)。
    Broken,
    /// 開けない (`NotFound` か `PermissionDenied`)。 別のプロセスが消した、または消している最中かもしれず、
    /// 壊れているとは限らない。 `gone` は、`NotFound` (消えた) か。 偽なら `PermissionDenied` (消している最中)。
    Unavailable { gone: bool },
    /// 先頭 8 バイトが古い版の印 (`VOXPCM01`)。 ほかの欄や長さによらず、使わない。 壊れたものではないので、
    /// 消せないことを理由に読み込みを失敗させず、デコードして一時ファイルのリネームで置き換える。
    Outdated,
}

/// 同じハッシュの `.pcm` がすでにあるとき、使ってよいか。 ヘッダーとファイルの長さだけを読む。
fn check_existing(fs: &dyn FileOps, pcm_file: &Path) -> Existing {
    let mut file = match fs.open_read(pcm_file) {
        Ok(file) => file,
        Err(e) if is_unavailable(&e) => return unavailable(&e),
        Err(_) => return Existing::Broken,
    };
    let mut head = [0u8; HEADER_LEN];
    let mut filled = 0;
    while filled < head.len() {
        match file.read(&mut head[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if is_unavailable(&e) => return unavailable(&e),
            Err(_) => return Existing::Broken,
        }
    }
    if is_outdated_version(&head[..filled]) {
        return Existing::Outdated;
    }
    let Ok(len) = file.seek(SeekFrom::End(0)) else {
        return Existing::Broken;
    };
    if PcmHeader::parse(&head[..filled], len).is_some() {
        Existing::Valid
    } else {
        Existing::Broken
    }
}

fn unavailable(error: &io::Error) -> Existing {
    Existing::Unavailable {
        gone: error.kind() == io::ErrorKind::NotFound,
    }
}

/// ファイルを消す。 すでにないなら成功とする。
fn remove_if_present(fs: &dyn FileOps, path: &Path) -> io::Result<()> {
    match fs.remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// 開く・マップする操作の失敗が、別のプロセスが消した (`NotFound`)、または消している最中 (Windows の
/// `PermissionDenied`) のときのものか。 消している最中のファイルは、ディレクトリのエントリが残っていて、
/// `exists` や `metadata` が成功することがあるので、ここでは使わない。
fn is_unavailable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    )
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// `done` ÷ `total` (0 以上 1 以下)。 `total` が 0 なら 0 で割らずに 0。
fn fraction_of(done: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        (done as f64 / total as f64).min(1.0)
    }
}

/// `path` のファイル全体のハッシュを、`load_source` のハッシュの段階と同じ通知を出しながら求める。
/// 通知の戻り値 `Cancel` で止めたら `None`。
pub fn hash_file(
    fs: &dyn FileOps,
    path: &Path,
    obs: &dyn LoadObserver,
) -> io::Result<Option<SourceHash>> {
    let len = fs.metadata(path)?.len;
    hash_reader(&mut fs.open_read(path)?, len, obs)
}

/// `src` の内容全体の blake3 ハッシュを求める。 `len` は進捗の分母 (0 なら 0 で割らない)。
/// 区切りごとに進捗を通知し、`Cancel` が返ったら `None`。
pub(crate) fn hash_reader(
    src: &mut dyn Read,
    len: u64,
    obs: &dyn LoadObserver,
) -> io::Result<Option<SourceHash>> {
    if obs.progress(Stage::Hash, 0.0) == Flow::Cancel {
        return Ok(None);
    }
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; HASH_CHUNK_BYTES];
    let mut done = 0u64;
    let mut last_fraction = 0.0f64;
    loop {
        let read = match src.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buffer[..read]);
        done += read as u64;
        last_fraction = fraction_of(done, len).max(last_fraction);
        if obs.progress(Stage::Hash, last_fraction) == Flow::Cancel {
            return Ok(None);
        }
    }
    // 読み終えた時点で 1 (ファイルの長さが読んでいる間に変わった場合も 1 にする)
    if obs.progress(Stage::Hash, 1.0) == Flow::Cancel {
        return Ok(None);
    }
    Ok(Some(SourceHash(*hasher.finalize().as_bytes())))
}

/// キャッシュフォルダの既定: `%LOCALAPPDATA%\Utattemix\cache`。
pub fn default_cache_dir() -> PathBuf {
    cache_dir_under(std::env::var_os("LOCALAPPDATA"))
}

/// `%LOCALAPPDATA%` の値からキャッシュフォルダを決める。 値がない (空を含む) ときは一時フォルダの下にする。
pub(crate) fn cache_dir_under(local_app_data: Option<OsString>) -> PathBuf {
    app_data_base_from(local_app_data, &std::env::temp_dir())
        .join("Utattemix")
        .join("cache")
}
