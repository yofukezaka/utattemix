//! 一時フォルダ。

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// `std::env::temp_dir()` の下に作る一時フォルダ。 drop で中身ごと消す (失敗は無視する)。
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// `label` を名前に含む新しいフォルダを作る。 プロセスの識別子と連番で、並行するテストと衝突しない。
    /// 同じ名前が既にあれば (前の実行の残りなど) 使わずに、次の番号で作る。
    ///
    /// # Panics
    ///
    /// フォルダを作れないとき。
    #[track_caller]
    pub fn new(label: &str) -> TempDir {
        TempDir {
            path: create_in(&std::env::temp_dir(), label, &COUNTER),
        }
    }

    /// 一時フォルダのパス。
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// `base` の下に、まだない名前のフォルダを 1 つ作る。 `base` がないなど、名前の重なり以外で作れなければ panic する。
#[track_caller]
fn create_in(base: &Path, label: &str, counter: &AtomicU64) -> PathBuf {
    loop {
        let n = counter.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!(
            "utattemix-testkit-{}-{}-{}",
            std::process::id(),
            n,
            label
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => return path,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => panic!("一時フォルダを作れない: {}: {error}", path.display()),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_dir_is_removed_on_drop() {
        let first = TempDir::new("x");
        let second = TempDir::new("x");
        let first_path = first.path().to_path_buf();
        assert!(first_path.is_dir());
        assert!(first_path.starts_with(std::env::temp_dir()));
        assert_ne!(first_path, second.path());
        drop(first);
        assert!(!first_path.exists());
        assert!(second.path().is_dir());
    }

    #[test]
    fn an_existing_folder_is_not_reused() {
        let base = TempDir::new("base");
        let counter = AtomicU64::new(0);
        let first = create_in(base.path(), "x", &counter);
        std::fs::write(first.join("old.txt"), b"old").unwrap();
        counter.store(0, Ordering::Relaxed);
        let second = create_in(base.path(), "x", &counter);
        assert_ne!(first, second);
        assert!(second.is_dir());
        assert_eq!(std::fs::read_dir(&second).unwrap().count(), 0);
        assert!(first.join("old.txt").is_file());
    }

    #[test]
    fn a_missing_base_fails() {
        let tmp = TempDir::new("missing-base");
        let base = tmp.path().join("missing");
        let result = std::panic::catch_unwind(|| create_in(&base, "x", &AtomicU64::new(0)));
        assert!(result.is_err(), "ない base では失敗する");
        assert!(!base.exists());
    }
}
