//! テストの補助。 一時フォルダ (破棄時に消す)。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// テストごとの一時フォルダ。 `Drop` で中身ごと消す。
pub(crate) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub(crate) fn new(label: &str) -> TempDir {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "utattemix-vox-io-{}-{}-{}",
            std::process::id(),
            n,
            label
        ));
        std::fs::create_dir_all(&path).expect("一時フォルダを作れる");
        TempDir { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// feature doc L14 のキャッシュファイルの全 48 バイト (L1 の WAV を読み込んだ結果)。
pub(crate) const L14_BYTES: [u8; 48] = [
    0x56, 0x4F, 0x58, 0x50, 0x43, 0x4D, 0x30, 0x32, // VOXPCM02
    0x44, 0xAC, 0x00, 0x00, // 44100
    0x01, 0x00, // チャンネル数 1
    0x00, 0x00, // 0
    0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // フレーム数 4
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 0
    0x00, 0x00, 0x00, 0x00, // 0.0
    0x00, 0x00, 0x00, 0x3F, // 0.5
    0x00, 0x00, 0x80, 0xBF, // -1.0
    0x00, 0xFE, 0x7F, 0x3F, // 0.999969482421875
];
