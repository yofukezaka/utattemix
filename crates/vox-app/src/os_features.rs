//! OS の機能 (フォルダを開く)。 トレイトの裏に置き、テストでは偽の実装に差し替える。

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// 画面が使う OS の機能。
pub trait OsFeatures {
    /// `folder` をエクスプローラーで開く。 開けたら `true`。
    fn open_folder(&self, folder: &Path) -> bool;
}

/// Windows の API を使う `OsFeatures`。
pub struct SystemOsFeatures;

/// `ShellExecuteW` の戻り値が、この値より大きければ成功。
const SHELL_EXECUTE_FAILURE_MAX: usize = 32;

impl OsFeatures for SystemOsFeatures {
    fn open_folder(&self, folder: &Path) -> bool {
        // ないフォルダとファイルは、OS を呼ばずに断る
        if !folder.is_dir() {
            return false;
        }
        let verb = wide("explore".as_ref());
        let file = wide(folder.as_os_str());
        // SAFETY: `verb` と `file` は 0 で終わる UTF-16 の列で、呼び出しの間は生きている。 ほかのポインタの引数
        // (親のウィンドウ、引数、作業フォルダ) は、省略できるので null を渡す。
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        result as usize > SHELL_EXECUTE_FAILURE_MAX
    }
}

/// 0 で終わる UTF-16 の列。
fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use vox_testkit::TempDir;

    use super::*;

    // フォルダを開くテストは書かない (エクスプローラーが開くため)
    #[test]
    fn the_system_refuses_a_folder_that_does_not_exist() {
        let tmp = TempDir::new("os-features");
        let missing = tmp.path().join("missing");
        assert!(!SystemOsFeatures.open_folder(&missing), "ないフォルダ");

        let file = tmp.path().join("file.wav");
        std::fs::write(&file, b"x").unwrap();
        assert!(!SystemOsFeatures.open_folder(&file), "ファイル");
    }
}
