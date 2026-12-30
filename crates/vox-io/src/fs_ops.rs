//! ファイル操作の口。 テストが個々の操作だけを差し替えられるように、`FileOps` の各メソッドは
//! 既定で `RealFileOps` に委ねる。

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::cache::PcmMap;
use crate::decode::ReadSeek;

/// ファイルの長さと最終更新時刻。 元ファイルが読み込みの途中で書き換わっていないかの確かめに使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified: SystemTime,
}

/// `inspect` が返すエントリの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    /// 再解析ポイント (Windows のジャンクションやシンボリックリンク)。 たどらない。
    Reparse,
}

/// `inspect` が返すエントリの情報。 リンクをたどらずに読む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryInfo {
    pub kind: EntryKind,
    pub len: u64,
    pub modified: SystemTime,
}

/// `probe_lock` の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockProbe {
    /// 試しにロックが取れた (取ってすぐ外した)。 どのアプリも持っていない。
    Free,
    /// ほかのハンドルがロックを持っている。
    Held,
    /// 開くときにファイルがなかった (列挙の後に消えた)。
    Gone,
}

/// 読み込みが使うファイル操作。
pub trait FileOps: Send + Sync {
    /// 読み取り専用で開く。
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        RealFileOps.open_read(path)
    }

    /// 読み取り専用で開く。 閉じるまで、ほかからの読み書きは許し、削除と名前の変更は許さない
    /// (Windows の `share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)`)。
    fn open_read_deny_delete(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        RealFileOps.open_read_deny_delete(path)
    }

    /// ファイルの全バイトを読む。 ファイルがなければ `NotFound`、フォルダなどは読めずに失敗する。
    fn read_all(&self, path: &Path) -> io::Result<Vec<u8>> {
        RealFileOps.read_all(path)
    }

    /// 長さと最終更新時刻を読む。
    fn metadata(&self, path: &Path) -> io::Result<FileStamp> {
        RealFileOps.metadata(path)
    }

    /// フォルダを (親も含めて) 作る。 すでにあればそのまま成功する。
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        RealFileOps.create_dir_all(path)
    }

    /// 新しいファイルを書き込み用に作る。 すでにあれば失敗する。
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        RealFileOps.create_new(path)
    }

    /// 新しいファイルを、閉じるまでほかから開けず消せない形で作る (Windows の `share_mode(0)`)。 すでにあれば失敗する。
    fn create_exclusive(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        RealFileOps.create_exclusive(path)
    }

    /// すでにあるファイルの `offset` から `data` を上書きする (長さは変えない)。
    fn write_at(&self, path: &Path, offset: u64, data: &[u8]) -> io::Result<()> {
        RealFileOps.write_at(path, offset, data)
    }

    /// すでにあるファイルの内容をディスクに書き出す (`File::sync_all`)。 ファイルがなければ失敗する。
    /// 書き込み口を閉じた後、リネームの前に呼ぶ。
    fn sync_all(&self, path: &Path) -> io::Result<()> {
        RealFileOps.sync_all(path)
    }

    /// `to` にファイルがあれば置き換える。 Windows ではほかのプロセスがメモリマップしていると失敗する。
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealFileOps.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealFileOps.remove_file(path)
    }

    /// 空のフォルダを消す。 中身があれば失敗する。
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        RealFileOps.remove_dir(path)
    }

    fn exists(&self, path: &Path) -> bool {
        RealFileOps.exists(path)
    }

    /// ファイルかフォルダがあるかを調べる。 `exists` と違い、調べられなければ `Err` を返す。
    fn try_exists(&self, path: &Path) -> io::Result<bool> {
        RealFileOps.try_exists(path)
    }

    /// リンクやジャンクションをたどった先の場所を返す (`std::fs::canonicalize`。 Windows では `\\?\` が付く)。
    /// ファイルもフォルダもなければ `NotFound`。 ネットワークの場所では、応答が遅いことがある。
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        RealFileOps.canonicalize(path)
    }

    /// フォルダの直下のエントリ (ファイルとフォルダ) のパスを、順序を決めずに返す。
    /// フォルダがなければ `NotFound`、フォルダでなければそれ以外のエラーで失敗する。
    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        RealFileOps.list_dir(path)
    }

    /// `.pcm` をメモリマップして開く。
    fn map(&self, path: &Path) -> io::Result<PcmMap> {
        RealFileOps.map(path)
    }

    /// 最終更新時刻を `time` にする。 メモリマップ中のファイルでも書き換えられる。
    /// ファイルがなければ `NotFound`。
    fn set_modified(&self, path: &Path, time: SystemTime) -> io::Result<()> {
        RealFileOps.set_modified(path, time)
    }

    /// リンクをたどらずに、エントリの種類・長さ・最終更新時刻を読む。 なければ `NotFound`。
    fn inspect(&self, path: &Path) -> io::Result<EntryInfo> {
        RealFileOps.inspect(path)
    }

    /// すでにあるファイルを、作らずに開いて排他のロックを試す。 取れたらすぐ外す。
    /// ほかのハンドルが持っていれば `Held`、開くときにファイルがなければ `Gone`、それ以外の失敗は `Err`。
    fn probe_lock(&self, path: &Path) -> io::Result<LockProbe> {
        RealFileOps.probe_lock(path)
    }
}

/// OS のファイルシステムに対する実装。
pub struct RealFileOps;

impl FileOps for RealFileOps {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        Ok(Box::new(File::open(path)?))
    }

    fn open_read_deny_delete(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ | FILE_SHARE_WRITE
            options.share_mode(0x1 | 0x2);
        }
        Ok(Box::new(options.open(path)?))
    }

    fn read_all(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn metadata(&self, path: &Path) -> io::Result<FileStamp> {
        let metadata = std::fs::metadata(path)?;
        Ok(FileStamp {
            len: metadata.len(),
            modified: metadata.modified()?,
        })
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        Ok(Box::new(file))
    }

    fn create_exclusive(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        Ok(Box::new(options.open(path)?))
    }

    fn write_at(&self, path: &Path, offset: u64, data: &[u8]) -> io::Result<()> {
        // 新しく作らず、すでにあるファイルだけを開く
        let mut file = OpenOptions::new().write(true).open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(data)?;
        file.flush()
    }

    fn sync_all(&self, path: &Path) -> io::Result<()> {
        // 書き込みで開き直す (Windows では、読み取り専用で開いたファイルの書き出しは失敗する)。 新しくは作らない
        OpenOptions::new().write(true).open(path)?.sync_all()
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn try_exists(&self, path: &Path) -> io::Result<bool> {
        path.try_exists()
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        std::fs::read_dir(path)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect()
    }

    fn map(&self, path: &Path) -> io::Result<PcmMap> {
        PcmMap::open(path)
    }

    fn set_modified(&self, path: &Path, time: SystemTime) -> io::Result<()> {
        // 書き込みの権限では開かない。 メモリマップ中のファイルでも、属性の書き換えの権限だけで開ける
        let mut options = OpenOptions::new();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES
            options.access_mode(0x100);
        }
        #[cfg(not(windows))]
        options.write(true);
        options.open(path)?.set_modified(time)
    }

    fn inspect(&self, path: &Path) -> io::Result<EntryInfo> {
        let metadata = std::fs::symlink_metadata(path)?;
        #[cfg(windows)]
        let is_reparse = {
            use std::os::windows::fs::MetadataExt;
            // FILE_ATTRIBUTE_REPARSE_POINT
            metadata.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let is_reparse = metadata.file_type().is_symlink();
        let kind = if is_reparse {
            EntryKind::Reparse
        } else if metadata.is_dir() {
            EntryKind::Dir
        } else {
            EntryKind::File
        };
        Ok(EntryInfo {
            kind,
            len: metadata.len(),
            modified: metadata.modified()?,
        })
    }

    fn probe_lock(&self, path: &Path) -> io::Result<LockProbe> {
        // 作らずに、すでにあるファイルだけを開く
        let file = match OpenOptions::new().read(true).write(true).open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(LockProbe::Gone),
            Err(error) => return Err(error),
        };
        match file.try_lock() {
            Ok(()) => {
                // 外し忘れると、動いているアプリの `File::lock` がずっと待つ。 失敗してもハンドルを閉じれば外れる
                let _ = file.unlock();
                Ok(LockProbe::Free)
            }
            Err(TryLockError::WouldBlock) => Ok(LockProbe::Held),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    #[cfg(windows)]
    use crate::test_support::make_junction;
    use std::io::Read;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn open_read_reads_the_file_and_reports_not_found() {
        let tmp = TempDir::new("fsops-open");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [1u8, 2, 3]).unwrap();

        let mut bytes = Vec::new();
        RealFileOps
            .open_read(&path)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, [1, 2, 3]);

        let missing = RealFileOps.open_read(&tmp.path().join("missing.bin"));
        assert_eq!(
            missing.err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn read_all_reads_every_byte_and_reports_not_found() {
        let tmp = TempDir::new("fsops-read-all");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [1u8, 2, 3, 0, 255]).unwrap();
        assert_eq!(RealFileOps.read_all(&path).unwrap(), [1, 2, 3, 0, 255]);

        let missing = RealFileOps.read_all(&tmp.path().join("missing.bin"));
        assert_eq!(
            missing.err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn metadata_returns_the_length_and_the_modified_time() {
        let tmp = TempDir::new("fsops-meta");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [0u8; 5]).unwrap();

        let stamp = RealFileOps.metadata(&path).unwrap();
        assert_eq!(stamp.len, 5);
        assert_eq!(
            stamp.modified,
            std::fs::metadata(&path).unwrap().modified().unwrap()
        );
        assert_eq!(
            RealFileOps
                .metadata(&tmp.path().join("missing.bin"))
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn create_dir_all_makes_nested_folders_and_accepts_existing_ones() {
        let tmp = TempDir::new("fsops-dir");
        let nested = tmp.path().join("a").join("b");
        RealFileOps.create_dir_all(&nested).unwrap();
        assert!(nested.is_dir());
        RealFileOps.create_dir_all(&nested).unwrap();
    }

    #[test]
    fn create_new_writes_and_refuses_an_existing_file() {
        let tmp = TempDir::new("fsops-create");
        let path = tmp.path().join("a.bin");
        let mut writer = RealFileOps.create_new(&path).unwrap();
        writer.write_all(&[9, 8, 7]).unwrap();
        drop(writer);
        assert!(path.exists());
        assert_eq!(std::fs::read(&path).unwrap(), [9, 8, 7]);

        let again = RealFileOps.create_new(&path);
        assert_eq!(
            again.err().map(|e| e.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );
    }

    #[test]
    fn create_exclusive_writes_a_new_file_and_refuses_an_existing_one() {
        let tmp = TempDir::new("fsops-create-exclusive");
        let path = tmp.path().join("a.part");
        let mut writer = NothingOverridden.create_exclusive(&path).unwrap();
        writer.write_all(&[9, 8, 7]).unwrap();
        drop(writer);
        assert_eq!(std::fs::read(&path).ok(), Some(vec![9, 8, 7]));

        let again = RealFileOps.create_exclusive(&path);
        assert_eq!(
            again.err().map(|e| e.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_file_made_exclusive_cannot_be_opened_or_removed_until_it_is_closed() {
        let tmp = TempDir::new("fsops-exclusive-held");
        let path = tmp.path().join("a.part");
        let writer = RealFileOps.create_exclusive(&path).unwrap();
        // 32 は ERROR_SHARING_VIOLATION
        let opened = File::open(&path).err().and_then(|e| e.raw_os_error());
        assert_eq!(opened, Some(32));
        let removed = std::fs::remove_file(&path)
            .err()
            .and_then(|e| e.raw_os_error());
        assert_eq!(removed, Some(32));

        drop(writer);
        assert!(File::open(&path).is_ok());
        assert!(std::fs::remove_file(&path).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_read_with_delete_denied_cannot_be_removed_until_it_is_closed() {
        let tmp = TempDir::new("fsops-deny-delete");
        let path = tmp.path().join("a.part");
        std::fs::write(&path, [1u8, 2, 3]).unwrap();

        let mut reader = NothingOverridden.open_read_deny_delete(&path).unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, [1, 2, 3]);
        // ほかからも読めて、書き込みで開き直す `sync_all` も通る
        assert!(File::open(&path).is_ok());
        let synced = RealFileOps.sync_all(&path);
        assert!(synced.is_ok(), "{synced:?}");
        // 32 は ERROR_SHARING_VIOLATION
        let removed = std::fs::remove_file(&path)
            .err()
            .and_then(|e| e.raw_os_error());
        assert_eq!(removed, Some(32));

        drop(reader);
        assert!(std::fs::remove_file(&path).is_ok());
    }

    #[test]
    fn write_at_overwrites_in_place_without_changing_the_length() {
        let tmp = TempDir::new("fsops-write-at");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [0u8; 6]).unwrap();
        RealFileOps.write_at(&path, 2, &[7, 8]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [0, 0, 7, 8, 0, 0]);

        let missing = RealFileOps.write_at(&tmp.path().join("missing.bin"), 0, &[1]);
        assert_eq!(
            missing.err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
        assert!(!tmp.path().join("missing.bin").exists());
    }

    #[test]
    fn sync_all_succeeds_on_an_existing_file_and_fails_on_a_missing_one_without_creating_it() {
        let tmp = TempDir::new("fsops-sync-all");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [1u8, 2, 3]).unwrap();
        assert!(RealFileOps.sync_all(&path).is_ok());
        assert_eq!(std::fs::read(&path).unwrap(), [1, 2, 3]);

        let missing = tmp.path().join("missing.bin");
        assert_eq!(
            RealFileOps.sync_all(&missing).err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
        assert!(!missing.exists());
    }

    #[test]
    fn rename_remove_and_exists_work_on_real_files() {
        let tmp = TempDir::new("fsops-rename");
        let from = tmp.path().join("from.bin");
        let to = tmp.path().join("to.bin");
        std::fs::write(&from, [1u8]).unwrap();
        assert!(RealFileOps.exists(&from));
        assert!(!RealFileOps.exists(&to));

        RealFileOps.rename(&from, &to).unwrap();
        assert!(!RealFileOps.exists(&from));
        assert!(RealFileOps.exists(&to));

        RealFileOps.remove_file(&to).unwrap();
        assert!(!RealFileOps.exists(&to));
        assert_eq!(
            RealFileOps.remove_file(&to).err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn rename_replaces_an_existing_file() {
        let tmp = TempDir::new("fsops-rename-replace");
        let from = tmp.path().join("from.bin");
        let to = tmp.path().join("to.bin");
        std::fs::write(&to, b"old").unwrap();
        std::fs::write(&from, b"new").unwrap();

        let result = RealFileOps.rename(&from, &to);
        assert!(result.is_ok(), "置き換えられる: {result:?}");
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
    }

    #[test]
    fn remove_dir_removes_an_empty_folder_and_refuses_a_folder_with_contents_or_a_missing_one() {
        let tmp = TempDir::new("fsops-remove-dir");
        let empty = tmp.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        RealFileOps.remove_dir(&empty).unwrap();
        assert!(!empty.exists());

        let full = tmp.path().join("full");
        std::fs::create_dir(&full).unwrap();
        std::fs::write(full.join("a.txt"), [1u8]).unwrap();
        assert!(RealFileOps.remove_dir(&full).is_err());
        assert!(full.join("a.txt").exists(), "中身は消えない");

        assert_eq!(
            RealFileOps
                .remove_dir(&tmp.path().join("missing"))
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn list_dir_returns_the_entries_and_reports_a_missing_folder_and_a_file() {
        let tmp = TempDir::new("fsops-list");
        let empty = tmp.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert_eq!(RealFileOps.list_dir(&empty).unwrap(), Vec::<PathBuf>::new());

        let full = tmp.path().join("full");
        std::fs::create_dir(&full).unwrap();
        std::fs::write(full.join("a.txt"), [1u8]).unwrap();
        std::fs::create_dir(full.join("sub")).unwrap();
        let mut entries = RealFileOps.list_dir(&full).unwrap();
        entries.sort();
        assert_eq!(entries, vec![full.join("a.txt"), full.join("sub")]);

        assert_eq!(
            RealFileOps
                .list_dir(&tmp.path().join("missing"))
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
        let on_file = RealFileOps.list_dir(&full.join("a.txt"));
        assert!(on_file.is_err(), "ファイルはフォルダとして一覧できない");
        assert_ne!(
            on_file.err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn set_modified_sets_the_time_of_a_real_file() {
        let tmp = TempDir::new("fsops-set-modified");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [1u8, 2, 3]).unwrap();
        let time = UNIX_EPOCH + Duration::from_secs(1_700_000_000);

        RealFileOps.set_modified(&path, time).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), time);
        assert_eq!(std::fs::read(&path).unwrap(), [1, 2, 3], "中身は変わらない");

        let missing = tmp.path().join("missing.bin");
        assert_eq!(
            RealFileOps
                .set_modified(&missing, time)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
        assert!(!missing.exists());
    }

    #[test]
    fn set_modified_works_on_a_memory_mapped_file() {
        let tmp = TempDir::new("fsops-set-modified-mapped");
        let path = tmp.path().join("x.pcm");
        std::fs::write(&path, crate::test_support::L14_BYTES).unwrap();
        let map = PcmMap::open(&path).unwrap();
        let time = UNIX_EPOCH + Duration::from_secs(1_600_000_000);

        let result = RealFileOps.set_modified(&path, time);
        assert!(result.is_ok(), "マップ中でも書き換えられる: {result:?}");
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), time);
        assert_eq!(map.samples()[1], 0.5, "マップの中身は変わらない");
    }

    #[test]
    fn inspect_tells_files_folders_and_lengths() {
        let tmp = TempDir::new("fsops-inspect");
        let file = tmp.path().join("a.bin");
        std::fs::write(&file, [1u8, 2, 3]).unwrap();
        let folder = tmp.path().join("folder");
        std::fs::create_dir(&folder).unwrap();

        let file_info = RealFileOps.inspect(&file).unwrap();
        assert_eq!(file_info.kind, EntryKind::File);
        assert_eq!(file_info.len, 3);
        assert_eq!(
            file_info.modified,
            std::fs::metadata(&file).unwrap().modified().unwrap()
        );
        assert_eq!(RealFileOps.inspect(&folder).unwrap().kind, EntryKind::Dir);
        assert_eq!(
            RealFileOps
                .inspect(&tmp.path().join("missing"))
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[cfg(windows)]
    #[test]
    fn inspect_reports_a_reparse_point_as_reparse() {
        let tmp = TempDir::new("fsops-reparse");
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let link = tmp.path().join("link");
        assert!(
            make_junction(&link, &target),
            "ジャンクションを作れない: {link:?} -> {target:?}"
        );
        assert_eq!(RealFileOps.inspect(&link).unwrap().kind, EntryKind::Reparse);
        assert_eq!(RealFileOps.inspect(&target).unwrap().kind, EntryKind::Dir);
        // 後始末: ジャンクションだけを消す (ターゲットの中身には触れない)
        std::fs::remove_dir(&link).unwrap();
        assert!(target.exists());
    }

    #[test]
    fn probe_lock_tells_free_held_and_gone_and_releases_the_probe() {
        let tmp = TempDir::new("fsops-probe-lock");
        let path = tmp.path().join("a.lock");
        std::fs::write(&path, b"").unwrap();

        assert_eq!(RealFileOps.probe_lock(&path).unwrap(), LockProbe::Free);
        // 試しのロックは外れている (別のハンドルで取れる)
        let holder = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        assert!(holder.try_lock().is_ok(), "試しのロックが外れている");
        assert_eq!(RealFileOps.probe_lock(&path).unwrap(), LockProbe::Held);
        drop(holder);
        assert_eq!(RealFileOps.probe_lock(&path).unwrap(), LockProbe::Free);

        let missing = tmp.path().join("missing.lock");
        assert_eq!(RealFileOps.probe_lock(&missing).unwrap(), LockProbe::Gone);
        assert!(!missing.exists(), "作らない");
    }

    #[test]
    fn probe_lock_fails_on_a_folder() {
        let tmp = TempDir::new("fsops-probe-lock-dir");
        assert!(RealFileOps.probe_lock(tmp.path()).is_err());
    }

    /// 何も差し替えない実装。 既定のメソッドだけが動く。
    struct NothingOverridden;
    impl FileOps for NothingOverridden {}

    #[cfg(windows)]
    #[test]
    fn canonicalize_follows_links_and_reports_not_found() {
        let tmp = TempDir::new("fsops-canonicalize");
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("a.bin"), [6u8]).unwrap();
        let link = tmp.path().join("link");
        assert!(make_junction(&link, &target), "ジャンクションを作れる");

        let resolved = NothingOverridden.canonicalize(&link.join("a.bin")).unwrap();
        let folder_name = resolved.parent().and_then(Path::file_name);
        assert_eq!(folder_name.and_then(|name| name.to_str()), Some("target"));
        assert_eq!(
            resolved.file_name().and_then(|name| name.to_str()),
            Some("a.bin")
        );

        assert_eq!(
            NothingOverridden
                .canonicalize(&tmp.path().join("missing.bin"))
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn try_exists_tells_present_missing_and_unknown_apart() {
        let tmp = TempDir::new("fsops-try-exists");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [1u8]).unwrap();
        let ops = NothingOverridden;
        assert_eq!(ops.try_exists(&path).ok(), Some(true), "あるファイル");
        assert_eq!(ops.try_exists(tmp.path()).ok(), Some(true), "あるフォルダ");
        assert_eq!(
            ops.try_exists(&tmp.path().join("missing.bin")).ok(),
            Some(false),
            "ないファイル"
        );
        // NUL を含むパスは、有無を調べられない
        assert!(ops.try_exists(Path::new("a\0b")).is_err());
    }

    /// 既定のメソッドが `RealFileOps` に委ねる (差し替えた操作だけが変わる)。
    #[test]
    fn default_methods_delegate_to_the_real_file_system() {
        struct OnlyExistsOverridden;
        impl FileOps for OnlyExistsOverridden {
            fn exists(&self, _path: &Path) -> bool {
                true
            }
        }
        let tmp = TempDir::new("fsops-default");
        let path = tmp.path().join("a.bin");
        std::fs::write(&path, [4u8, 5]).unwrap();

        let ops = OnlyExistsOverridden;
        assert!(ops.exists(&tmp.path().join("missing.bin")));
        assert_eq!(ops.metadata(&path).unwrap().len, 2);
        let folder = tmp.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        ops.remove_dir(&folder).unwrap();
        assert!(!folder.exists(), "remove_dir も RealFileOps に委ねる");
    }
}
