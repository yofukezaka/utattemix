//! `model_files` のテスト。 モデルは小さな作り物で、ハッシュは別に計算した値を直に書く。

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vox_model::{SeparationModel, SeparationModelFile};

use crate::decode::ReadSeek;
use crate::fs_ops::{FileOps, RealFileOps};
use crate::model_files::{FileState, ModelCheck, ModelFiles, ReceiveError};
use crate::progress::Flow;
use crate::test_support::TempDir;

/// 中身は `abc`。
const FIRST: SeparationModelFile = SeparationModelFile {
    name: "a.onnx",
    bytes: 3,
    sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
};

/// 中身は `hello world`。
const SECOND: SeparationModelFile = SeparationModelFile {
    name: "a.onnx.data",
    bytes: 11,
    sha256: "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9",
};

const MODEL: SeparationModel = model("test-model-1", &[FIRST, SECOND]);

const fn model(id: &'static str, files: &'static [SeparationModelFile]) -> SeparationModel {
    SeparationModel {
        id,
        setting_name: "test",
        display_name: "試験版",
        size_label: "14 B",
        author: "test",
        license: "MIT",
        source: "example.invalid/test",
        revision: "0",
        min_gpu_bytes: 0,
        runs_on_cpu: true,
        files,
    }
}

/// 指定した操作だけを失敗させる。 ほかは本物に委ねる。
#[derive(Default)]
struct Faults {
    create: bool,
    write: bool,
    rename: bool,
    sync: bool,
    /// この名前のファイルは消せない。
    keep: Option<&'static str>,
    /// `open_read` が返す失敗。
    read: Option<io::ErrorKind>,
}

fn failed() -> io::Error {
    io::Error::from(io::ErrorKind::PermissionDenied)
}

impl FileOps for Faults {
    fn create_exclusive(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        if self.create {
            return Err(failed());
        }
        let writer = RealFileOps.create_exclusive(path)?;
        if self.write {
            return Ok(Box::new(BrokenWriter(writer)));
        }
        Ok(writer)
    }

    fn sync_all(&self, path: &Path) -> io::Result<()> {
        if self.sync {
            return Err(failed());
        }
        RealFileOps.sync_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.rename {
            return Err(failed());
        }
        RealFileOps.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        if self
            .keep
            .is_some_and(|name| path.file_name() == Some(name.as_ref()))
        {
            return Err(failed());
        }
        RealFileOps.remove_file(path)
    }

    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        match self.read {
            Some(kind) => Err(io::Error::from(kind)),
            None => RealFileOps.open_read(path),
        }
    }
}

/// 開いたままで、書き込みだけが失敗する。
struct BrokenWriter(#[allow(dead_code)] Box<dyn Write + Send>);

impl Write for BrokenWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::StorageFull))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 一時フォルダを置き場所にする。 `dir` は `MODEL` のフォルダ (まだ作らない)。
struct Env {
    tmp: TempDir,
    files: ModelFiles,
    dir: PathBuf,
}

fn env_with(label: &str, fs: impl FileOps + 'static) -> Env {
    let tmp = TempDir::new(label);
    let files = ModelFiles::new(tmp.path().to_path_buf(), Arc::new(fs));
    let dir = tmp.path().join("test-model-1");
    Env { tmp, files, dir }
}

fn env(label: &str) -> Env {
    env_with(label, RealFileOps)
}

/// `dir` に `name` を `bytes` の中身で置く。
fn put(dir: &Path, name: &str, bytes: &[u8]) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
}

fn put_both(dir: &Path) {
    put(dir, "a.onnx", b"abc");
    put(dir, "a.onnx.data", b"hello world");
}

/// フォルダの中の名前。 フォルダがなければ空。
fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn go_on() -> Flow {
    Flow::Continue
}

/// `FIRST` を `bytes` の中身で受け取る。
fn receive_first(files: &ModelFiles, bytes: &[u8]) -> Result<(), ReceiveError> {
    let mut incoming = files.begin_file(&MODEL, &MODEL.files[0])?;
    incoming.write(bytes)?;
    incoming.finish(&mut go_on)
}

#[test]
fn the_model_folder_is_the_id_under_the_root() {
    let env = env("model-dir");
    assert_eq!(
        env.files.model_dir(&MODEL),
        env.tmp.path().join("test-model-1")
    );
}

#[test]
fn the_model_is_complete_only_when_every_file_has_the_right_size() {
    let env = env("model-complete");
    let complete = |first: Option<&[u8]>, second: Option<&[u8]>| {
        let _ = std::fs::remove_dir_all(&env.dir);
        if let Some(bytes) = first {
            put(&env.dir, "a.onnx", bytes);
        }
        if let Some(bytes) = second {
            put(&env.dir, "a.onnx.data", bytes);
        }
        env.files.is_complete(&MODEL)
    };
    let second: &[u8] = b"hello world";
    assert!(!complete(None, None), "なし");
    assert!(!complete(Some(b"abc"), None), "1 つ目だけ");
    assert!(!complete(None, Some(second)), "2 つ目だけ");
    assert!(!complete(Some(b"ab"), Some(second)), "1 バイト小さい");
    assert!(!complete(Some(b"abcd"), Some(second)), "1 バイト大きい");
    assert!(complete(Some(b"abc"), Some(second)), "そろっている");
}

#[test]
fn check_file_tells_valid_invalid_and_cancelled() {
    let env = env("model-check-file");
    let check = |flow: &mut dyn FnMut() -> Flow| env.files.check_file(&MODEL, &FIRST, flow).ok();
    assert_eq!(check(&mut go_on), Some(FileState::Invalid), "ない");
    put(&env.dir, "a.onnx", b"ab");
    assert_eq!(check(&mut go_on), Some(FileState::Invalid), "大きさが違う");
    put(&env.dir, "a.onnx", b"abd");
    assert_eq!(check(&mut go_on), Some(FileState::Invalid), "中身が違う");
    put(&env.dir, "a.onnx", b"abc");
    assert_eq!(check(&mut go_on), Some(FileState::Valid));
    assert_eq!(check(&mut || Flow::Cancel), Some(FileState::Cancelled));
}

#[test]
fn the_expected_hash_may_be_written_in_upper_case() {
    const UPPER: SeparationModelFile = SeparationModelFile {
        name: "a.onnx",
        bytes: 3,
        sha256: "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
    };
    let env = env("model-upper-hash");
    put(&env.dir, "a.onnx", b"abc");
    assert_eq!(
        env.files.check_file(&MODEL, &UPPER, &mut go_on).ok(),
        Some(FileState::Valid)
    );
}

#[test]
fn finish_gives_the_received_bytes_the_final_name() {
    let env = env("model-receive");
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"ab").is_ok());
    assert!(incoming.write(b"c").is_ok());
    let result = incoming.finish(&mut go_on);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(names(&env.dir), ["a.onnx"]);
    assert_eq!(std::fs::read(env.dir.join("a.onnx")).unwrap(), b"abc");
}

#[test]
fn before_finish_there_is_only_a_part_file() {
    let env = env("model-part-name");
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"abc").is_ok());

    let found = names(&env.dir);
    assert_eq!(found.len(), 1, "{found:?}");
    let prefix = format!("a.onnx.{}.", std::process::id());
    let number = found[0]
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix(".part"));
    assert!(
        number.is_some_and(|n| n.parse::<u64>().is_ok()),
        "{found:?}"
    );
}

#[test]
fn a_file_one_byte_short_is_corrupted_and_leaves_nothing() {
    let env = env("model-short");
    let result = receive_first(&env.files, b"ab");
    assert!(matches!(result, Err(ReceiveError::Corrupted)), "{result:?}");
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn writing_past_the_size_is_corrupted_and_leaves_nothing() {
    let env = env("model-long");
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"ab").is_ok());
    let result = incoming.write(b"cd");
    assert!(matches!(result, Err(ReceiveError::Corrupted)), "{result:?}");
    drop(incoming);
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn wrong_content_is_corrupted_and_leaves_nothing() {
    let env = env("model-wrong-content");
    let result = receive_first(&env.files, b"abd");
    assert!(matches!(result, Err(ReceiveError::Corrupted)), "{result:?}");
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn cancelling_during_the_verification_leaves_nothing() {
    let env = env("model-cancel-verify");
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"abc").is_ok());
    let result = incoming.finish(&mut || Flow::Cancel);
    assert!(matches!(result, Err(ReceiveError::Cancelled)), "{result:?}");
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn cancelling_right_before_the_rename_leaves_nothing() {
    let env = env("model-cancel-rename");
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"abc").is_ok());
    // 3 バイトの検証で 1 回、名前を変える直前に 1 回
    let mut calls = 0;
    let result = incoming.finish(&mut || {
        calls += 1;
        if calls == 2 {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    });
    assert!(matches!(result, Err(ReceiveError::Cancelled)), "{result:?}");
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn finish_calls_flow_for_each_mebibyte_and_once_before_the_rename() {
    // 0 が 1 MiB + 1 バイト
    const BIG: SeparationModel = model(
        "big-model-1",
        &[SeparationModelFile {
            name: "big.onnx",
            bytes: 1_048_577,
            sha256: "2cb74edba754a81d121c9db6833704a8e7d417e5b13d1a19f4a52f007d644264",
        }],
    );
    let env = env("model-big");
    let mut incoming = env.files.begin_file(&BIG, &BIG.files[0]).unwrap();
    assert!(incoming.write(&vec![0u8; 1_048_577]).is_ok());
    let mut calls = 0;
    let result = incoming.finish(&mut || {
        calls += 1;
        Flow::Continue
    });
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(calls, 3);
}

#[test]
fn dropping_before_finish_removes_the_part_file() {
    let env = env("model-drop");
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"abc").is_ok());
    assert_eq!(names(&env.dir).len(), 1);
    drop(incoming);
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn a_file_that_cannot_be_created_is_a_write_error() {
    let env = env_with(
        "model-create-fails",
        Faults {
            create: true,
            ..Faults::default()
        },
    );
    let result = env.files.begin_file(&MODEL, &MODEL.files[0]).map(|_| ());
    assert!(matches!(result, Err(ReceiveError::Write(_))), "{result:?}");
}

#[test]
fn a_failed_write_is_a_write_error() {
    let env = env_with(
        "model-write-fails",
        Faults {
            write: true,
            ..Faults::default()
        },
    );
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    let result = incoming.write(b"abc");
    assert!(matches!(result, Err(ReceiveError::Write(_))), "{result:?}");
    drop(incoming);
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn a_failed_sync_is_a_write_error_and_leaves_nothing() {
    let env = env_with(
        "model-sync-fails",
        Faults {
            sync: true,
            ..Faults::default()
        },
    );
    let result = receive_first(&env.files, b"abc");
    assert!(matches!(result, Err(ReceiveError::Write(_))), "{result:?}");
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

/// 別のアプリが同じモデルを受け取り始めると `remove_leftovers` を呼ぶ。 検証の途中の `.part` は消せない。
#[cfg(windows)]
#[test]
fn a_leftover_cleanup_during_the_verification_does_not_remove_the_part_file() {
    let env = env("model-verify-held");
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"abc").is_ok());
    let other = env.files.clone();
    let mut calls = 0;
    let result = incoming.finish(&mut || {
        calls += 1;
        if calls == 1 {
            other.remove_leftovers(&MODEL);
        }
        Flow::Continue
    });
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        std::fs::read(env.dir.join("a.onnx")).ok(),
        Some(b"abc".to_vec())
    );
}

/// `sync_all` の途中で、別のアプリが同じモデルの後始末をする。
#[cfg(windows)]
struct CleanupDuringSync;

#[cfg(windows)]
impl FileOps for CleanupDuringSync {
    fn sync_all(&self, path: &Path) -> io::Result<()> {
        let root = path.parent().and_then(Path::parent).unwrap();
        ModelFiles::new(root.to_path_buf(), Arc::new(RealFileOps)).remove_leftovers(&MODEL);
        RealFileOps.sync_all(path)
    }
}

/// 数百 MB の書き出しは、遅いディスクでは数秒かかる。 その間も `.part` は消せない。
#[cfg(windows)]
#[test]
fn a_leftover_cleanup_during_the_sync_does_not_remove_the_part_file() {
    let env = env_with("model-sync-held", CleanupDuringSync);
    let result = receive_first(&env.files, b"abc");
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        std::fs::read(env.dir.join("a.onnx")).ok(),
        Some(b"abc".to_vec())
    );
}

fn rename_fails(label: &str) -> Env {
    env_with(
        label,
        Faults {
            rename: true,
            ..Faults::default()
        },
    )
}

#[test]
fn a_failed_rename_is_a_write_error() {
    let env = rename_fails("model-rename-fails");
    let result = receive_first(&env.files, b"abc");
    assert!(matches!(result, Err(ReceiveError::Write(_))), "{result:?}");
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn a_failed_rename_succeeds_when_the_final_name_already_holds_the_right_file() {
    let env = rename_fails("model-rename-taken");
    put(&env.dir, "a.onnx", b"abc");
    let result = receive_first(&env.files, b"abc");
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(names(&env.dir), ["a.onnx"]);
}

#[test]
fn a_failed_rename_over_a_broken_file_is_a_write_error() {
    let env = rename_fails("model-rename-broken");
    put(&env.dir, "a.onnx", b"abd");
    let result = receive_first(&env.files, b"abc");
    assert!(matches!(result, Err(ReceiveError::Write(_))), "{result:?}");
    assert_eq!(names(&env.dir), ["a.onnx"], "受け取りかけは残らない");
}

#[test]
fn two_downloads_of_the_same_file_at_once_both_succeed() {
    let env = env("model-two-at-once");
    let mut one = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    let mut other = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(one.write(b"ab").is_ok());
    assert!(other.write(b"a").is_ok());
    assert!(one.write(b"c").is_ok());
    assert!(other.write(b"bc").is_ok());
    let first = one.finish(&mut go_on);
    assert!(first.is_ok(), "{first:?}");
    let second = other.finish(&mut go_on);
    assert!(second.is_ok(), "{second:?}");
    assert_eq!(names(&env.dir), ["a.onnx"]);
    assert_eq!(std::fs::read(env.dir.join("a.onnx")).unwrap(), b"abc");
}

/// 開いている受け取りかけは、Windows の共有なしで守る。
#[cfg(windows)]
#[test]
fn remove_leftovers_removes_only_the_part_files_that_nobody_is_writing() {
    let env = env("model-leftovers");
    put(&env.dir, "a.onnx", b"abc");
    put(&env.dir, "memo.txt", b"memo");
    put(&env.dir, "memo.part", b"memo");
    let closed = ["a.onnx.1.0.part", "a.onnx.data.1.1.part"];
    for name in closed {
        put(&env.dir, name, b"ab");
    }
    let mut incoming = env.files.begin_file(&MODEL, &MODEL.files[0]).unwrap();
    assert!(incoming.write(b"a").is_ok());
    let expected: Vec<String> = names(&env.dir)
        .into_iter()
        .filter(|name| !closed.contains(&name.as_str()))
        .collect();
    assert_eq!(
        expected.len(),
        4,
        "書いている途中の 1 つを含む: {expected:?}"
    );

    env.files.remove_leftovers(&MODEL);

    assert_eq!(names(&env.dir), expected);
}

#[test]
fn check_before_use_accepts_the_right_files_and_reports_the_verified_bytes() {
    let env = env("model-use-valid");
    put_both(&env.dir);
    let mut verified = Vec::new();
    let result = env.files.check_before_use(&MODEL, &mut |bytes| {
        verified.push(bytes);
        Flow::Continue
    });
    assert_eq!(result, ModelCheck::Valid);
    assert_eq!(verified, [3, 14]);
    assert_eq!(names(&env.dir), ["a.onnx", "a.onnx.data"]);
}

#[test]
fn check_before_use_removes_the_model_when_a_byte_differs() {
    let env = env("model-use-broken");
    put(&env.dir, "a.onnx", b"abc");
    put(&env.dir, "a.onnx.data", b"hello worle");
    let result = env.files.check_before_use(&MODEL, &mut |_| Flow::Continue);
    assert_eq!(result, ModelCheck::Removed);
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn check_before_use_removes_the_model_when_a_file_is_missing() {
    let env = env("model-use-missing");
    put(&env.dir, "a.onnx", b"abc");
    let result = env.files.check_before_use(&MODEL, &mut |_| Flow::Continue);
    assert_eq!(result, ModelCheck::Removed);
    assert_eq!(names(&env.dir), Vec::<String>::new());
}

#[test]
fn check_before_use_tells_when_the_broken_model_cannot_be_removed() {
    let env = env_with(
        "model-use-remove-fails",
        Faults {
            keep: Some("a.onnx"),
            ..Faults::default()
        },
    );
    put(&env.dir, "a.onnx", b"abd");
    put(&env.dir, "a.onnx.data", b"hello world");
    let result = env.files.check_before_use(&MODEL, &mut |_| Flow::Continue);
    assert_eq!(result, ModelCheck::RemoveFailed);
    assert_eq!(names(&env.dir), ["a.onnx"]);
}

#[test]
fn check_before_use_removes_nothing_when_a_file_cannot_be_read() {
    let env = env_with(
        "model-use-unreadable",
        Faults {
            read: Some(io::ErrorKind::PermissionDenied),
            ..Faults::default()
        },
    );
    put_both(&env.dir);
    let result = env.files.check_before_use(&MODEL, &mut |_| Flow::Continue);
    assert_eq!(result, ModelCheck::Unreadable);
    assert_eq!(names(&env.dir), ["a.onnx", "a.onnx.data"]);
}

#[test]
fn check_before_use_can_be_cancelled_without_removing_anything() {
    let env = env("model-use-cancel");
    put_both(&env.dir);
    let result = env.files.check_before_use(&MODEL, &mut |_| Flow::Cancel);
    assert_eq!(result, ModelCheck::Cancelled);
    assert_eq!(names(&env.dir), ["a.onnx", "a.onnx.data"]);
}

#[test]
fn remove_deletes_the_files_and_the_folder_and_keeps_the_neighbor() {
    let env = env("model-remove");
    put_both(&env.dir);
    put(&env.dir, "a.onnx.1.0.part", b"ab");
    let neighbor = env.tmp.path().join("test-model-2");
    put(&neighbor, "a.onnx", b"abc");

    assert!(env.files.remove(&MODEL).is_ok());

    assert!(!env.dir.exists());
    assert_eq!(names(&neighbor), ["a.onnx"]);
}

#[test]
fn remove_deletes_the_other_files_when_one_cannot_be_deleted() {
    let env = env_with(
        "model-remove-fails",
        Faults {
            keep: Some("a.onnx"),
            ..Faults::default()
        },
    );
    put_both(&env.dir);
    assert!(env.files.remove(&MODEL).is_err());
    assert_eq!(names(&env.dir), ["a.onnx"]);
}

#[test]
fn remove_succeeds_when_there_is_nothing_to_delete() {
    let env = env("model-remove-nothing");
    let result = env.files.remove(&MODEL);
    assert!(result.is_ok(), "{result:?}");
}
