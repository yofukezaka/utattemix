//! `.pcm` の保護。 読み込み中・使用中の `.pcm` を、キャッシュの掃除が消さないようにする。

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use vox_model::SourceHash;

use crate::cache::pcm_path;
use crate::fs_ops::FileOps;

/// `remove_unless_pinned` の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    Pinned,
    /// 消そうとしたとき、すでにファイルがなかった (別のプロセスが先に消した)。
    Gone,
    Failed,
}

/// `.pcm` のパスごとの保護の数。
#[derive(Debug, Default)]
pub struct PcmPins {
    counts: Mutex<HashMap<PathBuf, usize>>,
}

/// 1 つの保護。 `Drop` で参照の数を減らす。
#[derive(Debug)]
pub struct PcmPin {
    pins: Arc<PcmPins>,
    path: PathBuf,
}

impl PcmPins {
    pub fn new() -> PcmPins {
        PcmPins::default()
    }

    /// `cache_dir` の `pcm` フォルダの `<hash>.pcm` を保護する。 返した `PcmPin` を drop すると外れる。
    pub fn pin(self: &Arc<Self>, cache_dir: &Path, hash: SourceHash) -> PcmPin {
        let path = pcm_path(&cache_dir.join("pcm"), &hash.to_string());
        *self.lock().entry(path.clone()).or_insert(0) += 1;
        PcmPin {
            pins: Arc::clone(self),
            path,
        }
    }

    /// 保護されていなければ `fs` で消す。 すでにファイルがなければ `Gone`。 判定と削除を同じロックの中で行うため、
    /// 判定の後に保護が取られることはない。
    pub fn remove_unless_pinned(&self, path: &Path, fs: &dyn FileOps) -> Removal {
        let counts = self.lock();
        if counts.contains_key(path) {
            return Removal::Pinned;
        }
        match fs.remove_file(path) {
            Ok(()) => Removal::Removed,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Removal::Gone,
            Err(_) => Removal::Failed,
        }
    }

    /// テスト用。 `path` が保護されているか。
    pub fn is_pinned(&self, path: &Path) -> bool {
        self.lock().contains_key(path)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<PathBuf, usize>> {
        // 数を足し引きするだけなので、ほかのスレッドの panic で毒になっても中身は壊れていない
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for PcmPin {
    fn drop(&mut self) {
        let mut counts = self.pins.lock();
        if let Some(count) = counts.get_mut(&self.path) {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_ops::RealFileOps;
    use crate::test_support::TempDir;
    use std::io;

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    /// `pin` が使うキーと同じ形の、キャッシュのフォルダの `.pcm` のパス。
    fn pcm_file(cache_dir: &Path, hash: SourceHash) -> PathBuf {
        cache_dir.join("pcm").join(format!("{hash}.pcm"))
    }

    fn cache_with_file(tmp: &TempDir, hash: SourceHash) -> PathBuf {
        let path = pcm_file(tmp.path(), hash);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [1u8, 2, 3]).unwrap();
        path
    }

    #[test]
    fn a_pinned_path_is_not_removed_and_an_unpinned_one_is() {
        let tmp = TempDir::new("pins-basic");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(1));

        let first = pins.pin(tmp.path(), hash(1));
        let second = pins.pin(tmp.path(), hash(1));
        assert!(pins.is_pinned(&path));
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Pinned
        );
        assert!(path.exists());

        drop(first);
        assert!(
            pins.is_pinned(&path),
            "2 つのうち 1 つを drop しても保護は残る"
        );
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Pinned
        );
        assert!(path.exists());

        drop(second);
        assert!(!pins.is_pinned(&path));
        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Removed
        );
        assert!(!path.exists());
    }

    #[test]
    fn a_failing_remove_is_reported_as_failed() {
        struct FailingRemove;
        impl FileOps for FailingRemove {
            fn remove_file(&self, _path: &Path) -> io::Result<()> {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
            }
        }
        let tmp = TempDir::new("pins-failed");
        let pins = Arc::new(PcmPins::new());
        let path = cache_with_file(&tmp, hash(2));

        assert_eq!(
            pins.remove_unless_pinned(&path, &FailingRemove),
            Removal::Failed
        );
        assert!(path.exists());
    }

    #[test]
    fn a_file_that_is_already_gone_is_reported_as_gone() {
        let tmp = TempDir::new("pins-gone");
        let pins = Arc::new(PcmPins::new());
        let path = pcm_file(tmp.path(), hash(4));

        assert_eq!(
            pins.remove_unless_pinned(&path, &RealFileOps),
            Removal::Gone
        );
    }

    #[test]
    fn pins_are_per_cache_folder() {
        let tmp_a = TempDir::new("pins-folder-a");
        let tmp_b = TempDir::new("pins-folder-b");
        let pins = Arc::new(PcmPins::new());
        let path_a = cache_with_file(&tmp_a, hash(3));
        let path_b = cache_with_file(&tmp_b, hash(3));

        let _pin = pins.pin(tmp_a.path(), hash(3));
        assert_eq!(
            pins.remove_unless_pinned(&path_b, &RealFileOps),
            Removal::Removed
        );
        assert!(!path_b.exists());
        assert_eq!(
            pins.remove_unless_pinned(&path_a, &RealFileOps),
            Removal::Pinned
        );
        assert!(path_a.exists());
    }
}
