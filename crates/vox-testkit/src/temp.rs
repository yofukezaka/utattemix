//! 一時フォルダ。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// `std::env::temp_dir()` の下に作る一時フォルダ。 drop で中身ごと消す (失敗は無視する)。
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// `label` を名前に含む新しいフォルダを作る。 プロセスの識別子と連番で、並行するテストと衝突しない。
    ///
    /// # Panics
    ///
    /// フォルダを作れないとき。
    pub fn new(label: &str) -> TempDir {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "utattemix-testkit-{}-{}-{}",
            std::process::id(),
            n,
            label
        ));
        std::fs::create_dir_all(&path).expect("一時フォルダを作れる");
        TempDir { path }
    }

    /// 一時フォルダのパス。
    pub fn path(&self) -> &Path {
        &self.path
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
}
