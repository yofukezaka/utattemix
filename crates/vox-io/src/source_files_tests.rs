//! `sources\` のファイルの名前と写し (f223) のテスト。 保存の手順への組み込みは `project_tests.rs`。

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use vox_model::SourceHash;

use crate::decode::ReadSeek;
use crate::fs_ops::{FileOps, RealFileOps};
use crate::source_files::{
    CopyOutcome, SOURCES_DIR, copy_source_file, is_same_place, is_separation_file_name,
    separation_file_name, source_file_name, source_file_path, source_hash_in_file_name,
};
use crate::test_support::TempDir;

/// 64 桁の `ab` の繰り返し。
const HEX_AB: &str = "abababababababababababababababababababababababababababababababab";

/// 写しの読み取りの 1 回分より大きい長さ。
const LEN: usize = 300_000;

fn content() -> Vec<u8> {
    (0..LEN).map(|i| (i % 251) as u8).collect()
}

fn hash_of(bytes: &[u8]) -> SourceHash {
    SourceHash(*blake3::hash(bytes).as_bytes())
}

fn wav_name(bytes: &[u8]) -> String {
    format!("{}.wav", blake3::hash(bytes).to_hex())
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// 指定した操作だけを失敗させるファイル操作。
#[derive(Default)]
struct CopyFs {
    fail_open_read: bool,
    /// このバイト数を読んだ後の読み取りが失敗する。
    fail_read_after: Option<usize>,
    fail_create_dir_all: bool,
    fail_create_new: bool,
    /// このバイト数を超える書き込みが失敗する。
    fail_write_after: Option<usize>,
    fail_sync_all: bool,
    fail_rename: bool,
    /// 開いたまま閉じていない読み取り口の数。
    open_readers: Arc<AtomicUsize>,
    /// リネームを呼んだ時点の `open_readers`。
    open_readers_at_rename: Mutex<Vec<usize>>,
}

/// 閉じると `open` を 1 減らす読み取り口。
struct CountedReader {
    inner: Box<dyn ReadSeek + Send>,
    open: Arc<AtomicUsize>,
}

impl Drop for CountedReader {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Read for CountedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Seek for CountedReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

fn injected() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "injected failure")
}

struct FailingReader {
    inner: Box<dyn ReadSeek + Send>,
    served: usize,
    after: usize,
}

impl Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.served >= self.after {
            return Err(injected());
        }
        let limit = buf.len().min(self.after - self.served);
        let read = self.inner.read(&mut buf[..limit])?;
        self.served += read;
        Ok(read)
    }
}

impl Seek for FailingReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

struct FailingWriter {
    inner: Box<dyn Write + Send>,
    written: usize,
    after: usize,
}

impl Write for FailingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.written + buf.len() > self.after {
            return Err(injected());
        }
        let written = self.inner.write(buf)?;
        self.written += written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl FileOps for CopyFs {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        if self.fail_open_read {
            return Err(injected());
        }
        let inner = RealFileOps.open_read(path)?;
        self.open_readers.fetch_add(1, Ordering::SeqCst);
        let inner: Box<dyn ReadSeek + Send> = Box::new(CountedReader {
            inner,
            open: Arc::clone(&self.open_readers),
        });
        match self.fail_read_after {
            Some(after) => Ok(Box::new(FailingReader {
                inner,
                served: 0,
                after,
            })),
            None => Ok(inner),
        }
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if self.fail_create_dir_all {
            return Err(injected());
        }
        RealFileOps.create_dir_all(path)
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        if self.fail_create_new {
            return Err(injected());
        }
        let inner = RealFileOps.create_new(path)?;
        match self.fail_write_after {
            Some(after) => Ok(Box::new(FailingWriter {
                inner,
                written: 0,
                after,
            })),
            None => Ok(inner),
        }
    }

    fn sync_all(&self, path: &Path) -> io::Result<()> {
        if self.fail_sync_all {
            return Err(injected());
        }
        RealFileOps.sync_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.open_readers_at_rename
            .lock()
            .unwrap()
            .push(self.open_readers.load(Ordering::SeqCst));
        if self.fail_rename {
            return Err(injected());
        }
        RealFileOps.rename(from, to)
    }
}

/// 元のファイル `original.wav` (中身は `content()`) と、まだない `sources` を持つ一時フォルダ。
fn setup(label: &str) -> (TempDir, PathBuf, PathBuf) {
    let tmp = TempDir::new(label);
    let from = tmp.path().join("original.wav");
    std::fs::write(&from, content()).unwrap();
    let folder = tmp.path().join("sources");
    (tmp, from, folder)
}

/// `folder` に、写し先と同じ名前で大きさも同じ、中身の違うファイルを置く。 置いた中身を返す。
fn put_broken(folder: &Path) -> Vec<u8> {
    let mut broken = content();
    broken[LEN - 1] ^= 1;
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(wav_name(&content())), &broken).unwrap();
    broken
}

// ---- 名前 ----

#[test]
fn the_source_file_name_and_path_are_made_from_the_hash() {
    let hash = SourceHash([0xab; 32]);
    assert_eq!(SOURCES_DIR, "sources");
    assert_eq!(source_file_name(&hash), format!("{HEX_AB}.wav"));
    assert_eq!(
        source_file_path(Path::new(r"C:\music\song.voxproj"), &hash),
        PathBuf::from(format!(r"C:\music\song.voxproj\sources\{HEX_AB}.wav"))
    );
}

#[test]
fn the_hash_is_read_only_from_names_of_the_apps_shape() {
    let expected = Some(SourceHash([0xab; 32]));
    for name in [format!("{HEX_AB}.wav"), format!("{HEX_AB}.wav.tmp")] {
        assert_eq!(source_hash_in_file_name(&name), expected, "{name}");
    }
    for name in [
        format!("{}.wav", &HEX_AB[..63]),
        format!("{HEX_AB}a.wav"),
        format!("{}.wav", HEX_AB.to_uppercase()),
        format!("{HEX_AB}.bin"),
        format!("{HEX_AB}.wav.bak"),
        "x.wav".to_string(),
    ] {
        assert_eq!(source_hash_in_file_name(&name), None, "{name}");
    }
}

#[test]
fn separation_file_names_are_told_from_other_names() {
    assert_eq!(separation_file_name(0), "separation-0.wav");
    assert_eq!(separation_file_name(12), "separation-12.wav");
    for name in ["separation-0.wav", "separation-12.wav"] {
        assert!(is_separation_file_name(name), "{name}");
    }
    for name in [
        "separation-.wav",
        "separation-1.wav.tmp",
        "separation-a.wav",
        "Separation-1.wav",
    ] {
        assert!(!is_separation_file_name(name), "{name}");
    }
}

#[test]
fn the_same_place_ignores_case_and_relativity_but_not_the_name() {
    let base = std::env::current_dir().unwrap();
    assert!(is_same_place(
        Path::new(r"C:\Music\Song\A.wav"),
        Path::new(r"c:\music\song\a.WAV")
    ));
    assert!(is_same_place(
        Path::new(r"sources\a.wav"),
        &base.join("sources").join("a.wav")
    ));
    assert!(is_same_place(
        Path::new(r"C:\music\.\x\..\a.wav"),
        Path::new("C:/music/a.wav")
    ));
    assert!(!is_same_place(
        Path::new(r"C:\music\a.wav"),
        Path::new(r"C:\music\b.wav")
    ));
    assert!(!is_same_place(
        Path::new(r"C:\music\a.wav"),
        Path::new(r"C:\music\sources\a.wav")
    ));
}

// ---- 写し ----

#[test]
fn a_correct_original_is_copied_byte_for_byte_into_a_new_folder() {
    let (_tmp, from, folder) = setup("copy-ok");

    let result = copy_source_file(&RealFileOps, &from, &folder, &hash_of(&content()));

    assert_eq!(result.ok(), Some(CopyOutcome::Copied));
    assert_eq!(entries(&folder), vec![wav_name(&content())]);
    assert_eq!(
        std::fs::read(folder.join(wav_name(&content()))).unwrap(),
        content()
    );
    assert_eq!(std::fs::read(&from).unwrap(), content(), "元は変わらない");
}

#[test]
fn the_original_is_closed_before_the_copy_is_renamed_into_place() {
    let (_tmp, from, folder) = setup("copy-closed");
    let fs = CopyFs::default();

    let result = copy_source_file(&fs, &from, &folder, &hash_of(&content()));

    assert_eq!(result.ok(), Some(CopyOutcome::Copied));
    assert_eq!(*fs.open_readers_at_rename.lock().unwrap(), vec![0]);
}

#[test]
fn a_broken_file_of_the_same_name_and_size_is_replaced() {
    let (_tmp, from, folder) = setup("copy-replace");
    put_broken(&folder);

    let result = copy_source_file(&RealFileOps, &from, &folder, &hash_of(&content()));

    assert_eq!(result.ok(), Some(CopyOutcome::Copied));
    assert_eq!(entries(&folder), vec![wav_name(&content())]);
    assert_eq!(
        std::fs::read(folder.join(wav_name(&content()))).unwrap(),
        content()
    );
}

#[test]
fn a_tmp_file_left_by_a_crash_does_not_block_the_copy() {
    let (_tmp, from, folder) = setup("copy-stale-tmp");
    std::fs::create_dir_all(&folder).unwrap();
    let tmp_name = format!("{}.tmp", wav_name(&content()));
    std::fs::write(folder.join(tmp_name), b"leftover").unwrap();

    let result = copy_source_file(&RealFileOps, &from, &folder, &hash_of(&content()));

    assert_eq!(result.ok(), Some(CopyOutcome::Copied));
    assert_eq!(entries(&folder), vec![wav_name(&content())]);
}

#[test]
fn an_unusable_original_leaves_the_existing_file_of_the_same_name_alone() {
    let cases: [(&str, CopyFs, bool); 4] = [
        ("元がない", CopyFs::default(), true),
        (
            "開けない",
            CopyFs {
                fail_open_read: true,
                ..CopyFs::default()
            },
            false,
        ),
        (
            "読み取りの途中で失敗",
            CopyFs {
                fail_read_after: Some(LEN / 2),
                ..CopyFs::default()
            },
            false,
        ),
        ("内容が違う", CopyFs::default(), false),
    ];
    for (label, fs, remove_original) in cases {
        let (_tmp, from, folder) = setup("copy-unusable");
        let existing = put_broken(&folder);
        if remove_original {
            std::fs::remove_file(&from).unwrap();
        }
        if label == "内容が違う" {
            let mut changed = content();
            changed[0] ^= 1;
            std::fs::write(&from, changed).unwrap();
        }

        let result = copy_source_file(&fs, &from, &folder, &hash_of(&content()));

        assert_eq!(result.ok(), Some(CopyOutcome::Unusable), "{label}");
        assert_eq!(entries(&folder), vec![wav_name(&content())], "{label}");
        assert_eq!(
            std::fs::read(folder.join(wav_name(&content()))).unwrap(),
            existing,
            "{label}"
        );
    }
}

#[test]
fn a_missing_original_does_not_make_the_folder() {
    let (_tmp, from, folder) = setup("copy-missing");
    std::fs::remove_file(&from).unwrap();

    let result = copy_source_file(&RealFileOps, &from, &folder, &hash_of(&content()));

    assert_eq!(result.ok(), Some(CopyOutcome::Unusable));
    assert!(!folder.exists());
}

#[test]
fn a_failure_on_the_writing_side_is_an_error_and_leaves_no_tmp_file() {
    let cases: [(&str, CopyFs); 5] = [
        (
            "create_dir_all",
            CopyFs {
                fail_create_dir_all: true,
                ..CopyFs::default()
            },
        ),
        (
            "create_new",
            CopyFs {
                fail_create_new: true,
                ..CopyFs::default()
            },
        ),
        (
            "write",
            CopyFs {
                fail_write_after: Some(LEN / 2),
                ..CopyFs::default()
            },
        ),
        (
            "sync_all",
            CopyFs {
                fail_sync_all: true,
                ..CopyFs::default()
            },
        ),
        (
            "rename",
            CopyFs {
                fail_rename: true,
                ..CopyFs::default()
            },
        ),
    ];
    for (label, fs) in cases {
        let (_tmp, from, folder) = setup("copy-write-fails");
        let existing = put_broken(&folder);

        let result = copy_source_file(&fs, &from, &folder, &hash_of(&content()));

        assert!(result.is_err(), "{label}: {result:?}");
        assert_eq!(entries(&folder), vec![wav_name(&content())], "{label}");
        assert_eq!(
            std::fs::read(folder.join(wav_name(&content()))).unwrap(),
            existing,
            "{label}"
        );
    }
}
