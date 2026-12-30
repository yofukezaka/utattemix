//! プロジェクトや自動保存のセッションのフォルダの中の `sources\` に置く音源のファイル操作 (f223)。
//! ファイルの名前と、確かめながらの写しを持つ。 ユーザー向けの文は持たない。

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use vox_model::SourceHash;

use crate::fs_ops::FileOps;

/// プロジェクトとセッションのフォルダの中の、アプリが作った音源を置くフォルダの名前。
pub const SOURCES_DIR: &str = "sources";

/// 中に置く音源のファイルの名前 (`<64 桁の小文字の 16 進>.wav`)。
pub fn source_file_name(hash: &SourceHash) -> String {
    format!("{hash}.wav")
}

/// `dir` の中に置く音源の場所 (`dir\sources\<64 桁>.wav`)。
pub fn source_file_path(dir: &Path, hash: &SourceHash) -> PathBuf {
    dir.join(SOURCES_DIR).join(source_file_name(hash))
}

/// `<64 桁の小文字の 16 進>.wav` か、その後ろに `.tmp` が付く名前のハッシュ。 ほかは `None`。
pub fn source_hash_in_file_name(name: &str) -> Option<SourceHash> {
    name.strip_suffix(".wav.tmp")
        .or_else(|| name.strip_suffix(".wav"))
        .and_then(SourceHash::from_hex)
}

/// 分離の一時ファイルの名前 (`separation-<番号>.wav`)。
pub fn separation_file_name(number: u64) -> String {
    format!("separation-{number}.wav")
}

/// `separation_file_name` の形の名前か。
pub fn is_separation_file_name(name: &str) -> bool {
    name.strip_prefix("separation-")
        .and_then(|rest| rest.strip_suffix(".wav"))
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// 絶対パスにして、大文字・小文字を区別せずに同じ場所か。 ファイル操作はしない。
pub fn is_same_place(a: &Path, b: &Path) -> bool {
    place_key(a) == place_key(b)
}

/// 場所を比べるための文字列。 絶対パスにして小文字にする。 `is_same_place` と同じ規則で、ファイル操作はしない。
pub fn place_key(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    // 区切り文字の書き方と末尾の区切りの違いをなくす
    let normalized: PathBuf = absolute.components().collect();
    normalized.to_string_lossy().to_lowercase()
}

/// 写す音源。 `path` は読む場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub hash: SourceHash,
    pub path: PathBuf,
}

/// `copy_source_file` の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied,
    /// `from` がないか、読めないか、内容のハッシュが違う。 何も置いていない。
    Unusable,
}

/// 写すときに 1 回で読むバイト数。
const COPY_BUFFER_LEN: usize = 64 * 1024;

/// `from` を `folder` の `<ハッシュ>.wav` に写す (すでにあれば置き換える)。 `<同じ名前>.tmp` に流しながら書き、
/// 書いた内容のハッシュが `hash` と一致することを確かめ、ディスクに書き出してから、リネームで置く。
/// `Err` は書く側の失敗だけ。 どの場合も `.tmp` を残さない。 `folder` は、`from` を開けた後に (なければ) 作る。
pub fn copy_source_file(
    fs: &dyn FileOps,
    from: &Path,
    folder: &Path,
    hash: &SourceHash,
) -> io::Result<CopyOutcome> {
    let Ok(reader) = fs.open_read(from) else {
        return Ok(CopyOutcome::Unusable);
    };
    fs.create_dir_all(folder)?;
    let target = folder.join(source_file_name(hash));
    let tmp = folder.join(format!("{}.tmp", source_file_name(hash)));
    let result = write_and_place(fs, reader, &tmp, &target, hash);
    if !matches!(result, Ok(CopyOutcome::Copied)) && fs.exists(&tmp) {
        let _ = fs.remove_file(&tmp);
    }
    result
}

/// `reader` の内容を `tmp` に書き、ハッシュが合えば `target` にリネームする。 失敗したときの `tmp` の削除は呼び出し側が行う。
fn write_and_place(
    fs: &dyn FileOps,
    mut reader: impl Read,
    tmp: &Path,
    target: &Path,
    hash: &SourceHash,
) -> io::Result<CopyOutcome> {
    // 前の写しが落ちて残った同名のファイルは消す
    if fs.exists(tmp) {
        fs.remove_file(tmp)?;
    }
    let mut writer = fs.create_new(tmp)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; COPY_BUFFER_LEN];
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(CopyOutcome::Unusable),
        };
        hasher.update(&buffer[..read]);
        writer.write_all(&buffer[..read])?;
    }
    // 置き換える前に閉じる (`from` が置き先と同じファイルのこともある)
    drop(reader);
    writer.flush()?;
    drop(writer);
    if hasher.finalize().as_bytes() != &hash.0 {
        return Ok(CopyOutcome::Unusable);
    }
    fs.sync_all(tmp)?;
    fs.rename(tmp, target)?;
    Ok(CopyOutcome::Copied)
}
