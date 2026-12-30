//! 実行ファイルの隣に置く DLL の確かめと読み込み。

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_FAILCRITICALERRORS, SetErrorMode, THREAD_ERROR_MODE,
};
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW,
    SetDefaultDllDirectories,
};
use windows::core::PCWSTR;

pub(crate) const ONNX_RUNTIME: &str = "onnxruntime.dll";
/// `onnxruntime.dll` の中の Dawn が、シェーダーのコンパイルに使う。
const DXC: &str = "dxcompiler.dll";

/// 読み込んだ DLL。 手放すと読み込みを戻す。
pub(crate) struct Libraries(Vec<HMODULE>);

impl Libraries {
    /// プロセスが終わるまで読み込んだままにする。
    pub(crate) fn keep(mut self) {
        self.0.clear();
    }
}

impl Drop for Libraries {
    fn drop(&mut self) {
        for &module in &self.0 {
            // SAFETY: `load` が読み込んだハンドルを 1 回だけ戻す。 中の関数は呼んでいない
            let _ = unsafe { FreeLibrary(module) };
        }
    }
}

/// 壊れた DLL の読み込みが、ダイアログを閉じるまで戻らないことがないようにする。 エラーモードは
/// プロセス全体に効くので、Dawn が後で読む DLL にも効く。
pub(crate) fn suppress_error_dialogs() {
    // SAFETY: このプロセスのエラーモードを読み、旗を足して書き戻すだけ
    unsafe { SetErrorMode(THREAD_ERROR_MODE(GetErrorMode()) | SEM_FAILCRITICALERRORS) };
}

/// このプロセスが名前だけで読む DLL を、現在のフォルダと PATH から探さないようにする。
/// `dxcompiler.dll` は `dxil.dll` を名前だけで読みにいくので、そのままだと、そこに置かれた DLL が
/// 読み込まれて実行される。
pub(crate) fn restrict_search() -> Result<(), String> {
    // SAFETY: 定義された旗を渡して、このプロセスの DLL の探し方を変えるだけ
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) }
        .map_err(|error| format!("cannot restrict the DLL search: {error}"))
}

/// `dir` の DLL の絶対パス。 相対パスで読むと、OS がほかのフォルダも探す。
pub(crate) fn absolute_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let path = dir.join(name);
    std::path::absolute(&path)
        .map_err(|error| format!("cannot make {} absolute: {error}", path.display()))
}

/// `dir` の 2 つの DLL があり、読み込めることを確かめる。
pub(crate) fn load(dir: &Path) -> Result<Libraries, String> {
    // Dawn は後で `dxcompiler.dll` を、`onnxruntime.dll` と実行ファイルのフォルダを付けたパスで
    // 先に開くので、ここで確かめたものが使われる
    let paths = [absolute_path(dir, DXC)?, absolute_path(dir, ONNX_RUNTIME)?];
    // 1 つがないだけのときに、Windows の読み込みの失敗の文でなく、ないことを知らせる
    if let Some(path) = paths.iter().find(|path| !path.is_file()) {
        return Err(format!("{} is not found", path.display()));
    }
    let mut libraries = Libraries(Vec::new());
    for path in &paths {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` は 0 で終わり、呼び出しの間は生きている。 読むのは配布物の DLL
        let module = unsafe {
            LoadLibraryExW(
                PCWSTR(wide.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        }
        .map_err(|error| format!("cannot load {}: {error}", path.display()))?;
        libraries.0.push(module);
    }
    Ok(libraries)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vox_testkit::TempDir;
    use windows::Win32::System::Diagnostics::Debug::SEM_NOOPENFILEERRORBOX;

    use super::*;

    /// DLL の中身。
    #[derive(Debug, Clone, Copy)]
    enum Content {
        Missing,
        NotADll,
        /// どの Windows にもある小さな DLL の写し。
        Dll,
    }

    fn system_dll() -> PathBuf {
        let root = std::env::var_os("SystemRoot").expect("SystemRoot");
        PathBuf::from(root).join("System32").join("version.dll")
    }

    fn folder(onnx_runtime: Content, dxc: Content) -> TempDir {
        // エラーモードが 0 の端末でも、壊れた DLL のダイアログで止まらないようにする
        suppress_error_dialogs();
        let dir = TempDir::new("runtime-files");
        for (name, content) in [("onnxruntime.dll", onnx_runtime), ("dxcompiler.dll", dxc)] {
            let path = dir.path().join(name);
            match content {
                Content::Missing => {}
                Content::NotADll => fs::write(&path, b"not a DLL").expect("write a file"),
                Content::Dll => {
                    fs::copy(system_dll(), &path).expect("copy a DLL");
                }
            }
        }
        dir
    }

    fn failure(onnx_runtime: Content, dxc: Content) -> String {
        let dir = folder(onnx_runtime, dxc);
        match load(dir.path()) {
            Ok(_) => panic!("{onnx_runtime:?} {dxc:?} was loaded"),
            Err(message) => message,
        }
    }

    #[test]
    fn a_missing_dll_is_named() {
        for (onnx_runtime, dxc, name) in [
            (Content::Missing, Content::Dll, "onnxruntime.dll"),
            (Content::Dll, Content::Missing, "dxcompiler.dll"),
        ] {
            let dir = folder(onnx_runtime, dxc);
            let result = load(dir.path()).map(drop);
            assert!(
                matches!(&result, Err(message) if message.contains(name)),
                "{name}: {result:?}"
            );
        }
        let dir = folder(Content::Missing, Content::Missing);
        assert!(load(dir.path()).is_err());
    }

    #[test]
    fn a_file_that_is_not_a_dll_is_named() {
        for (onnx_runtime, dxc, name) in [
            (Content::NotADll, Content::Dll, "onnxruntime.dll"),
            (Content::Dll, Content::NotADll, "dxcompiler.dll"),
        ] {
            let dir = folder(onnx_runtime, dxc);
            let result = load(dir.path()).map(drop);
            assert!(
                matches!(&result, Err(message) if message.contains(name)),
                "{name}: {result:?}"
            );
        }
        assert!(!failure(Content::NotADll, Content::NotADll).is_empty());
    }

    #[test]
    fn the_rest_of_the_error_mode_is_kept() {
        // ほかのテストも使うので、旗は足すだけにする
        // SAFETY: このプロセスのエラーモードを読み、旗を足して書き戻すだけ
        unsafe {
            SetErrorMode(
                THREAD_ERROR_MODE(GetErrorMode()) | SEM_NOOPENFILEERRORBOX | SEM_FAILCRITICALERRORS,
            )
        };
        suppress_error_dialogs();
        // SAFETY: 値を読むだけ
        let mode = unsafe { GetErrorMode() };
        assert_ne!(mode & SEM_NOOPENFILEERRORBOX.0, 0, "{mode:#x}");
        assert_ne!(mode & SEM_FAILCRITICALERRORS.0, 0, "{mode:#x}");
    }

    #[test]
    fn two_dlls_are_loaded() {
        let dir = folder(Content::Dll, Content::Dll);
        assert_eq!(load(dir.path()).map(drop), Ok(()));
    }
}
