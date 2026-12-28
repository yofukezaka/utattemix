//! OS の機能 (フォルダとリンクを開く、文をコピーする、Windows の版を得る)。 トレイトの裏に置き、テストでは偽の実装に
//! 差し替える。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Windows の版。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

/// 画面が使う OS の機能。
pub trait OsFeatures {
    /// `folder` をエクスプローラーで開く。 開けたら `true`。
    fn open_folder(&self, folder: &Path) -> bool;

    /// `url` を既定のブラウザーで開く。 開けたら `true`。
    #[allow(
        dead_code,
        reason = "「バージョン情報」の画面 (#282 の Task 2) が使う。 Task 2 で外す"
    )]
    fn open_link(&self, url: &str) -> bool;

    /// `text` をクリップボードに入れる。 改行は `\r\n` にする。 入れられたら `true`。
    #[allow(
        dead_code,
        reason = "「バージョン情報」の画面 (#282 の Task 2) が使う。 Task 2 で外す"
    )]
    fn copy_text(&self, text: &str) -> bool;

    /// 動いている Windows の版。 得られなければ `None`。
    #[allow(
        dead_code,
        reason = "「バージョン情報」の画面 (#282 の Task 2) が使う。 Task 2 で外す"
    )]
    fn windows_version(&self) -> Option<WindowsVersion>;
}

/// Windows の API を使う `OsFeatures`。
pub struct SystemOsFeatures;

/// `ShellExecuteW` の戻り値が、この値より大きければ成功。
const SHELL_EXECUTE_FAILURE_MAX: usize = 32;

/// クリップボードを別のアプリが使っているときに、開こうとする回数の上限。
const CLIPBOARD_OPEN_ATTEMPTS: u32 = 10;

/// クリップボードを開けなかった後、次に開こうとするまで待つ時間。
const CLIPBOARD_OPEN_WAIT: Duration = Duration::from_millis(10);

impl OsFeatures for SystemOsFeatures {
    fn open_folder(&self, folder: &Path) -> bool {
        // ないフォルダとファイルは、OS を呼ばずに断る
        if !folder.is_dir() {
            return false;
        }
        shell_execute("explore", folder.as_os_str())
    }

    fn open_link(&self, url: &str) -> bool {
        // `ShellExecuteW` はファイルやプログラムも開くので、`https://` で始まらないものは、OS を呼ばずに断る
        if !is_https_link(url) {
            return false;
        }
        shell_execute("open", url.as_ref())
    }

    fn copy_text(&self, text: &str) -> bool {
        // 用意に失敗しても利用者のクリップボードが消えないように、中身を消す前にメモリーを用意する
        let Some(memory) = global_memory(&clipboard_units(text)) else {
            return false;
        };
        let opened = retry(
            CLIPBOARD_OPEN_ATTEMPTS,
            || std::thread::sleep(CLIPBOARD_OPEN_WAIT),
            // SAFETY: 持ち主のウィンドウは、省略できるので null を渡す。
            // null で開いても `SetClipboardData` が成功することは、実際に動かして確かめた (Windows 11 10.0.26300)。
            || unsafe { OpenClipboard(null_mut()) } != 0,
        );
        let copied = opened && {
            // SAFETY: このスレッドがクリップボードを開いている間に呼ぶ。 `memory` は `GMEM_MOVEABLE` で確保し、ロックを
            // 外してあり、中身は 0 で終わる UTF-16 の列である。
            let set = unsafe {
                EmptyClipboard() != 0
                    && !SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null()
            };
            // SAFETY: このスレッドが開いたクリップボードを閉じる。
            unsafe { CloseClipboard() };
            set
        };
        if !copied {
            // SAFETY: `SetClipboardData` が成功していないので、`memory` はまだこちらのもので、ここで 1 回だけ解放する。
            unsafe { GlobalFree(memory) };
        }
        copied
    }

    fn windows_version(&self) -> Option<WindowsVersion> {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` は書き込める `OSVERSIONINFOW` で、`dwOSVersionInfoSize` にその大きさを入れてある。
        let status = unsafe { RtlGetVersion(&mut info) };
        (status == 0).then_some(WindowsVersion {
            major: info.dwMajorVersion,
            minor: info.dwMinorVersion,
            build: info.dwBuildNumber,
        })
    }
}

/// `url` が `https://` で始まるか。
fn is_https_link(url: &str) -> bool {
    url.starts_with("https://")
}

/// `target` を、動詞 `verb` の `ShellExecuteW` に渡す。 成功したら `true`。
fn shell_execute(verb: &str, target: &OsStr) -> bool {
    let verb = wide(verb.as_ref());
    let target = wide(target);
    // SAFETY: `verb` と `target` は 0 で終わる UTF-16 の列で、呼び出しの間は生きている。 ほかのポインタの引数
    // (親のウィンドウ、引数、作業フォルダ) は、省略できるので null を渡す。
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    result as usize > SHELL_EXECUTE_FAILURE_MAX
}

/// 0 で終わる UTF-16 の列。
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// クリップボードに入れる形 (`CF_UNICODETEXT`) の列。 改行は `\r\n` にそろえ、0 で終える。
fn clipboard_units(text: &str) -> Vec<u16> {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    wide(text.as_ref())
}

/// `units` を写した、`SetClipboardData` に渡せるメモリー。 用意できなければ `None`。 返したメモリーは、呼び出し側が、
/// クリップボードに渡すか `GlobalFree` する。
fn global_memory(units: &[u16]) -> Option<HGLOBAL> {
    // SAFETY: ポインタの引数はない。
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, size_of_val(units)) };
    if memory.is_null() {
        return None;
    }
    // SAFETY: `memory` は、直前に確保した `GMEM_MOVEABLE` のメモリーである。
    let target = unsafe { GlobalLock(memory) };
    if target.is_null() {
        // SAFETY: `memory` はこの関数が確保したもので、ほかに渡していない。
        unsafe { GlobalFree(memory) };
        return None;
    }
    // SAFETY: `target` は `units` と同じバイト数の書き込める領域で、`units` とは重ならない。 `GlobalAlloc` の領域は、
    // `u16` の境界にそろっている。 ロックは 1 回だけなので、1 回の `GlobalUnlock` で外れる。
    unsafe {
        std::ptr::copy_nonoverlapping(units.as_ptr(), target.cast::<u16>(), units.len());
        GlobalUnlock(memory);
    }
    Some(memory)
}

/// `attempt` が `true` を返すまで、間に `wait` を呼んで、`attempts` 回まで試す。 成功したら `true`。
fn retry(attempts: u32, mut wait: impl FnMut(), mut attempt: impl FnMut() -> bool) -> bool {
    for count in 0..attempts {
        if count > 0 {
            wait();
        }
        if attempt() {
            return true;
        }
    }
    false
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

    // `https://` のリンクを開くテストは書かない (ブラウザーが開くため)
    #[test]
    fn the_system_refuses_a_link_that_is_not_https() {
        for url in [
            "http://example.com",
            "file:///C:/Windows",
            "C:\\Windows\\notepad.exe",
            "",
        ] {
            assert!(!SystemOsFeatures.open_link(url), "{url:?}");
        }
    }

    #[test]
    fn only_a_link_that_starts_with_https_is_accepted() {
        assert!(is_https_link("https://github.com/"));
        for url in ["https:/example.com", "http://example.com", ""] {
            assert!(!is_https_link(url), "{url:?}");
        }
    }

    #[test]
    fn the_system_reports_a_windows_version() {
        let version = SystemOsFeatures.windows_version();
        assert!(
            matches!(
                version,
                Some(WindowsVersion {
                    major: 10,
                    build: 10240..,
                    ..
                })
            ),
            "{version:?}"
        );
    }

    // コピーするテストは書かない (利用者のクリップボードが書き換わるため)
    #[test]
    fn clipboard_units_use_crlf_and_end_with_a_zero() {
        assert_eq!(clipboard_units("a\nあ"), [0x61, 0x0D, 0x0A, 0x3042, 0]);
        assert_eq!(clipboard_units("a\r\nb"), [0x61, 0x0D, 0x0A, 0x62, 0]);
    }

    #[test]
    fn retry_stops_at_the_first_success_and_at_the_limit() {
        // (成功する回、結果、呼んだ回数、待った回数)
        for (success_at, expected, expected_calls, expected_waits) in [
            (Some(3), true, 3, 2),
            (Some(10), true, 10, 9),
            (None, false, 10, 9),
        ] {
            let (mut calls, mut waits) = (0, 0);
            let done = retry(
                10,
                || waits += 1,
                || {
                    calls += 1;
                    Some(calls) == success_at
                },
            );
            assert_eq!(
                (done, calls, waits),
                (expected, expected_calls, expected_waits),
                "{success_at:?} 回目で成功"
            );
        }
    }
}
