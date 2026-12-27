//! テストの補助。 一時フォルダ (vox-testkit の `TempDir`)、キャッシュファイルのバイト列、ジャンクションの作成。

pub(crate) use vox_testkit::TempDir;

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

/// `link` を `target` へのジャンクションにする。 作れなければ `false` を返す。
/// `mklink` が成功しても、`link` からフォルダに届かなければ (指す先がないなど) `false`。
/// 呼び出し側は、作れないときにテストを失敗させる。
#[cfg(windows)]
pub(crate) fn make_junction(link: &std::path::Path, target: &std::path::Path) -> bool {
    std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|output| output.status.success())
        && link.is_dir()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn make_junction_needs_both_the_command_and_a_reachable_folder() {
        let tmp = TempDir::new("io-make-junction");
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();

        // 指す先のフォルダがある
        let link = tmp.path().join("link");
        assert!(make_junction(&link, &target));
        std::fs::remove_dir(&link).unwrap();

        // `link` の場所にすでにフォルダがある (`mklink` は失敗し、`link.is_dir()` は真)
        let occupied = tmp.path().join("occupied");
        std::fs::create_dir(&occupied).unwrap();
        assert!(!make_junction(&occupied, &target));
        assert!(occupied.is_dir());

        // 指す先がない (`mklink` は成功し、`link.is_dir()` は偽)
        let dangling = tmp.path().join("dangling");
        assert!(!make_junction(&dangling, &tmp.path().join("missing")));
        assert!(
            std::fs::symlink_metadata(&dangling).is_ok(),
            "ジャンクション自体はできている"
        );
        assert!(!dangling.is_dir());
        std::fs::remove_dir(&dangling).unwrap();
    }
}
