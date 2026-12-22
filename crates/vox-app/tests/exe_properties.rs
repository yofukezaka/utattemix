//! 実行ファイルのプロパティ (f154 の A6・A7)。
//!
//! - `copyright_line` の単体テスト: `build.rs` と同じファイル (`build/copyright.rs`) を `#[path]` で読む
//! - 統合テスト: ビルドした実行ファイル (`utattemix.exe`) の版の情報を、Windows の API で読んで欄の値を比べる

#[path = "../build/copyright.rs"]
mod copyright;

use copyright::copyright_line;

const LICENSE: &str = include_str!("../../../LICENSE.md");

mod copyright_line_tests {
    use super::*;

    #[test]
    fn zero_matching_lines_is_an_error_with_the_count() {
        let error = copyright_line("MIT License\n\nPermission is hereby granted.\n").unwrap_err();
        assert!(error.contains("LICENSE.md"), "{error}");
        assert!(error.contains("0 行"), "{error}");
    }

    #[test]
    fn empty_input_is_an_error() {
        assert!(copyright_line("").is_err());
    }

    #[test]
    fn two_matching_lines_is_an_error_with_the_count() {
        let license = "Copyright (c) 2026 A\nCopyright (c) 2027 B\n";
        let error = copyright_line(license).unwrap_err();
        assert!(error.contains("LICENSE.md"), "{error}");
        assert!(error.contains("2 行"), "{error}");
    }

    #[test]
    fn one_matching_line_returns_that_line() {
        let license = "MIT License\n\nCopyright (c) 2026 Yofu\n\nPermission is hereby granted.\n";
        assert_eq!(copyright_line(license).unwrap(), "Copyright (c) 2026 Yofu");
    }

    #[test]
    fn crlf_line_endings_leave_no_carriage_return() {
        let license = "MIT License\r\n\r\nCopyright (c) 2026 Yofu\r\n\r\nPermission.\r\n";
        assert_eq!(copyright_line(license).unwrap(), "Copyright (c) 2026 Yofu");
    }

    #[test]
    fn trailing_whitespace_is_removed() {
        let license = "Copyright (c) 2026 Yofu \t \nrest\n";
        assert_eq!(copyright_line(license).unwrap(), "Copyright (c) 2026 Yofu");
    }

    #[test]
    fn a_line_with_leading_whitespace_does_not_match() {
        // 判定は「行頭が `Copyright (c)`」。 行頭の空白は取り除かない
        let license = "  Copyright (c) 2025 Quoted\nCopyright (c) 2026 Yofu\n";
        assert_eq!(copyright_line(license).unwrap(), "Copyright (c) 2026 Yofu");
        assert!(copyright_line("  Copyright (c) 2025 Quoted\n").is_err());
    }

    #[test]
    fn a_sentence_that_mentions_copyright_in_the_middle_does_not_match() {
        let license =
            "The above Copyright (c) notice shall be included.\nCopyright (c) 2026 Yofu\n";
        assert_eq!(copyright_line(license).unwrap(), "Copyright (c) 2026 Yofu");
    }

    #[test]
    fn the_real_license_file_yields_the_project_copyright() {
        assert_eq!(copyright_line(LICENSE).unwrap(), "Copyright (c) 2026 Yofu");
    }
}

#[cfg(windows)]
mod exe_properties {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };

    fn to_wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 実行ファイルの版の情報のブロック全体
    struct VersionInfo {
        block: Vec<u8>,
    }

    impl VersionInfo {
        fn read(path: &Path) -> VersionInfo {
            let wide_path: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `wide_path` は NUL 終端の UTF-16。 `block` は `size` バイトの確保済みの領域
            unsafe {
                let size = GetFileVersionInfoSizeW(wide_path.as_ptr(), std::ptr::null_mut());
                assert!(
                    size != 0,
                    "{} に版の情報の資源がない (埋め込まれていない)",
                    path.display()
                );
                let mut block = vec![0u8; size as usize];
                let ok =
                    GetFileVersionInfoW(wide_path.as_ptr(), 0, size, block.as_mut_ptr().cast());
                assert!(ok != 0, "GetFileVersionInfoW が失敗した");
                VersionInfo { block }
            }
        }

        /// `VerQueryValueW` の結果の領域 (ブロックの中を指す) と長さ。 見つからなければ `None`
        fn query(&self, sub_block: &str) -> Option<(*const c_void, u32)> {
            let wide = to_wide(sub_block);
            let mut pointer: *mut c_void = std::ptr::null_mut();
            let mut length: u32 = 0;
            // SAFETY: `block` は `GetFileVersionInfoW` が埋めた版の情報。 返る領域は `block` の中を指す
            let ok = unsafe {
                VerQueryValueW(
                    self.block.as_ptr().cast(),
                    wide.as_ptr(),
                    &mut pointer,
                    &mut length,
                )
            };
            (ok != 0 && !pointer.is_null()).then_some((pointer.cast_const(), length))
        }

        /// `\VarFileInfo\Translation` の最初の (言語, コードページ)
        fn translation(&self) -> (u16, u16) {
            let (pointer, length) = self
                .query("\\VarFileInfo\\Translation")
                .expect("Translation がない");
            assert!(length >= 4, "Translation が短い: {length}");
            // SAFETY: 長さは 4 バイト以上。 `u16` が 2 つ並ぶ
            unsafe {
                let words = pointer.cast::<u16>();
                (words.read_unaligned(), words.add(1).read_unaligned())
            }
        }

        /// 文字列の欄の値。 欄がなければ `None`
        fn string_field(&self, name: &str) -> Option<String> {
            let (language, code_page) = self.translation();
            let sub_block = format!("\\StringFileInfo\\{language:04x}{code_page:04x}\\{name}");
            let (pointer, length) = self.query(&sub_block)?;
            // SAFETY: 文字列の欄は NUL 終端の UTF-16 で、`length` は NUL を含む文字数
            let units =
                unsafe { std::slice::from_raw_parts(pointer.cast::<u16>(), length as usize) };
            let end = units
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(units.len());
            Some(String::from_utf16_lossy(&units[..end]))
        }

        fn fixed_file_info(&self) -> VS_FIXEDFILEINFO {
            let (pointer, length) = self.query("\\").expect("固定の部分がない");
            assert!(length as usize >= std::mem::size_of::<VS_FIXEDFILEINFO>());
            // SAFETY: 長さは `VS_FIXEDFILEINFO` 以上。 配置は保証されないので、そのまま読む
            unsafe { pointer.cast::<VS_FIXEDFILEINFO>().read_unaligned() }
        }

        /// ブロックの中に、UTF-16 で `needle` が出るか
        fn contains_text(&self, needle: &str) -> bool {
            let needle_bytes: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
            self.block
                .windows(needle_bytes.len())
                .any(|window| window == needle_bytes)
        }
    }

    fn info() -> VersionInfo {
        VersionInfo::read(Path::new(env!("CARGO_BIN_EXE_utattemix")))
    }

    #[test]
    fn product_name_and_file_description_are_the_app_name() {
        let info = info();
        assert_eq!(
            info.string_field("ProductName").as_deref(),
            Some("Utattemix")
        );
        assert_eq!(
            info.string_field("FileDescription").as_deref(),
            Some("Utattemix")
        );
    }

    #[test]
    fn product_version_is_the_cargo_package_version() {
        assert_eq!(
            info().string_field("ProductVersion").as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn file_version_is_the_cargo_package_version() {
        // winresource は FileVersion の文字を版と同じ文字 (4 つ目の数なし) で書く。 数の 4 つ目は固定の部分で確かめる
        assert_eq!(
            info().string_field("FileVersion").as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn legal_copyright_is_the_license_copyright_line() {
        assert_eq!(
            info().string_field("LegalCopyright"),
            Some(copyright_line(LICENSE).unwrap())
        );
    }

    #[test]
    fn crate_name_does_not_appear_in_any_field() {
        assert!(!info().contains_text("vox-app"));
    }

    #[test]
    fn fixed_version_numbers_match_the_package_version_with_a_zero_fourth() {
        let major: u32 = env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap();
        let minor: u32 = env!("CARGO_PKG_VERSION_MINOR").parse().unwrap();
        let patch: u32 = env!("CARGO_PKG_VERSION_PATCH").parse().unwrap();
        let fixed = info().fixed_file_info();
        let most_significant = (major << 16) | minor;
        let least_significant = patch << 16;
        assert_eq!(fixed.dwFileVersionMS, most_significant);
        assert_eq!(fixed.dwFileVersionLS, least_significant);
        assert_eq!(fixed.dwProductVersionMS, most_significant);
        assert_eq!(fixed.dwProductVersionLS, least_significant);
    }
}
