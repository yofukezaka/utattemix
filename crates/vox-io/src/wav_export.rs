//! WAV のファイルの書き込み。 一時ファイルに書いてから置き換える安全な書き込みと、渡されたパスに直接書く書き込み。

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::fs_ops::{FileOps, RealFileOps};
use crate::wav_write::{WavChunk, WavSpec, WavWriteStopped, WavWriter};

/// 一時ファイルの名前がすでに使われているとき、名前を変えて試す回数 (最初の 1 回を含む)。
const TMP_ATTEMPTS: u32 = 16;

/// `export_wav` と `write_wav` の `body` の失敗。
#[derive(Debug)]
pub enum WavBodyError<E> {
    /// 呼ぶ側がやめた。
    Stopped(E),
    /// 書き込みが失敗した。
    Write(WavWriteStopped),
}

impl<E> From<WavWriteStopped> for WavBodyError<E> {
    fn from(stopped: WavWriteStopped) -> Self {
        WavBodyError::Write(stopped)
    }
}

/// `export_wav` と `write_wav` の失敗。
#[derive(Debug)]
pub enum WavExportError<E> {
    /// 呼ぶ側がやめた。
    Stopped(E),
    /// ファイル (`export_wav` では一時ファイル) の作成・書き込み・同期の失敗。
    Write(io::Error),
    /// 置き換え (リネーム) の失敗。
    Replace(io::Error),
    /// 渡されたフレームの数が、先に受け取った数と違う。
    FrameCount { expected: u64, actual: u64 },
    /// 大きさが上限を超える。
    TooLarge,
}

/// `dest` に WAV を書く。 書き出し先と同じフォルダの一時ファイルに書き、同期してから、リネームで置き換える。
///
/// 順は、大きさの検査 → 一時ファイルを作る → 見出し → `body` → フレームの数の検査 → 詰め物 → flush → 閉じる
/// → 同期 → `before_replace` → リネーム。 大きさの検査で断るときは、ファイルを作らない。
///
/// - `body` は、`WavWriter::write` にサンプルを順に渡す。 途中でやめるときは `WavBodyError::Stopped` を返す。
/// - `before_replace` は、書き終えて同期した後、置き換える前に 1 回だけ呼ぶ。 `Err` を返すと置き換えない。
/// - 失敗、やめたとき、panic では、一時ファイルを消し、`dest` を変えない。 消せなかったときは、一時ファイルの
///   パスとエラーを `on_leftover` に渡す (このクレートはログを持たないので、ログに書くのは呼ぶ側)。
///   `on_leftover` は panic しないこと (後始末の途中で呼ぶため)。
/// - 一時ファイルの消し方も呼ぶ側で決めるときは、`export_wav_with_remover` を使う (書き出しのジョブはこちら)。
///
/// # Errors
///
/// `WavExportError` の各項目のとおり。 `body` が成功を返しても、やめても、書き込みに失敗していれば `Write` を返す。
///
/// # Panics
///
/// 呼ぶ側の誤りのとき。 `spec.channels` が 0、1 フレームや 1 秒のバイト数が見出しの欄に収まらない、
/// `WavWriter::write` の誤った使い方。 `body` と `before_replace` の panic は、そのまま呼ぶ側に伝わる。
pub fn export_wav<E>(
    fs: &dyn FileOps,
    dest: &Path,
    spec: &WavSpec,
    body: impl FnOnce(&mut WavWriter<'_>) -> Result<(), WavBodyError<E>>,
    before_replace: impl FnOnce() -> Result<(), E>,
    on_leftover: &dyn Fn(&Path, &io::Error),
) -> Result<(), WavExportError<E>> {
    let remove_tmp = |path: &Path| {
        if let Err(error) = fs.remove_file(path) {
            on_leftover(path, &error);
        }
    };
    export_wav_with_remover(fs, dest, spec, body, before_replace, &remove_tmp)
}

/// `export_wav` と同じ順で書き、一時ファイルを消すことだけを呼ぶ側に任せる。 応答しない書き出し先では
/// 削除も止まるので、呼ぶ側が消し方を決める。
///
/// `remove_tmp` は、置き換えに成功しないまま抜けるとき (失敗、やめたとき、panic) に、一時ファイルのパスで
/// 1 回だけ呼ぶ。 呼ぶ時点で、書き込み口は閉じている。 一時ファイルを作れなかったときは呼ばない。
/// この関数自身は一時ファイルを消さない。 `remove_tmp` は panic しないこと (後始末の途中で呼ぶため)。
///
/// # Errors
///
/// `export_wav` と同じ。
///
/// # Panics
///
/// `export_wav` と同じ。
pub fn export_wav_with_remover<E>(
    fs: &dyn FileOps,
    dest: &Path,
    spec: &WavSpec,
    body: impl FnOnce(&mut WavWriter<'_>) -> Result<(), WavBodyError<E>>,
    before_replace: impl FnOnce() -> Result<(), E>,
    remove_tmp: &dyn Fn(&Path),
) -> Result<(), WavExportError<E>> {
    assert!(spec.channels > 0, "チャンネル数は 1 以上");
    let file_size = spec.file_size().ok_or(WavExportError::TooLarge)?;

    let (path, out) = create_tmp(fs, dest).map_err(WavExportError::Write)?;
    // ここから、置き換えに成功するまでは、どこで抜けても (panic を含む) 一時ファイルを `remove_tmp` に渡す
    let mut tmp = TmpFile {
        path,
        remove_tmp,
        renamed: false,
    };
    // 出力は `write_contents` の中で閉じるので、`tmp` が消すときには閉じている
    write_contents(out, spec, file_size, None, body)?;
    fs.sync_all(&tmp.path).map_err(WavExportError::Write)?;
    before_replace().map_err(WavExportError::Stopped)?;
    fs.rename(&tmp.path, dest)
        .map_err(WavExportError::Replace)?;
    tmp.renamed = true;
    Ok(())
}

/// `path` に WAV を直接書く (あれば上書きする)。 `chunk` は `data` の前に置き、奇数の長さには詰め物を足す。
/// 書き終えたら同期する。
///
/// 一時ファイルを使わないので、失敗したときは途中のファイルが残る。 消すのは呼ぶ側。 `export_wav` と違って、
/// 呼ぶ側が名前を知らないファイルは残らない。
///
/// # Errors
///
/// `WavExportError` の各項目のとおり。 `Replace` は返さない。 大きさの上限はチャンクも含めて数え、
/// `TooLarge` で断るときはファイルに触れない。
///
/// # Panics
///
/// `export_wav` と同じ。
pub fn write_wav<E>(
    path: &Path,
    spec: &WavSpec,
    chunk: Option<&WavChunk<'_>>,
    body: impl FnOnce(&mut WavWriter<'_>) -> Result<(), WavBodyError<E>>,
) -> Result<(), WavExportError<E>> {
    assert!(spec.channels > 0, "チャンネル数は 1 以上");
    let file_size = spec.file_size_with(chunk).ok_or(WavExportError::TooLarge)?;

    let out = File::create(path).map_err(WavExportError::Write)?;
    write_contents(Box::new(out), spec, file_size, chunk, body)?;
    RealFileOps.sync_all(path).map_err(WavExportError::Write)
}

/// 見出し、`body` のサンプル、詰め物を `out` に書いて、閉じる。
fn write_contents<E>(
    mut out: Box<dyn Write + Send>,
    spec: &WavSpec,
    file_size: u64,
    chunk: Option<&WavChunk<'_>>,
    body: impl FnOnce(&mut WavWriter<'_>) -> Result<(), WavBodyError<E>>,
) -> Result<(), WavExportError<E>> {
    let mut writer = WavWriter::new(out.as_mut(), spec, file_size, chunk);
    let outcome = body(&mut writer);
    // `body` の戻り値より、覚えた失敗を優先する (呼ぶ側が失敗を捨てても、置き換えない)
    if let Some(error) = writer.take_failure() {
        return Err(WavExportError::Write(error));
    }
    match outcome {
        Ok(()) => {}
        Err(WavBodyError::Stopped(reason)) => return Err(WavExportError::Stopped(reason)),
        // この書き込み口は失敗していない (別の書き込みの `WavWriteStopped` を返した)
        Err(WavBodyError::Write(_)) => {
            return Err(WavExportError::Write(io::Error::other(
                "書き込みが失敗した",
            )));
        }
    }
    if writer.frames() != spec.frames {
        return Err(WavExportError::FrameCount {
            expected: spec.frames,
            actual: writer.frames(),
        });
    }
    writer.finish().map_err(WavExportError::Write)
}

/// `dest` と同じフォルダに、一時ファイルを新しく作る。 すでにあるファイルは使わず、消しもしない。
/// 名前は、書き出し先の名前の長さに左右されないように、書き出し先の名前を含めない。
fn create_tmp(fs: &dyn FileOps, dest: &Path) -> io::Result<(PathBuf, Box<dyn Write + Send>)> {
    let folder = dest.parent().unwrap_or(dest);
    let mut attempt = 1;
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path = folder.join(format!(
            "utattemix-export-{}-{nanos}-{attempt}.tmp",
            std::process::id()
        ));
        match fs.create_new(&path) {
            Ok(out) => return Ok((path, out)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < TMP_ATTEMPTS => {
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// 作った一時ファイル。 破棄するとき、置き換えていなければ `remove_tmp` に渡す。
struct TmpFile<'a> {
    path: PathBuf,
    remove_tmp: &'a dyn Fn(&Path),
    renamed: bool,
}

impl Drop for TmpFile<'_> {
    fn drop(&mut self) {
        if !self.renamed {
            (self.remove_tmp)(&self.path);
        }
    }
}
