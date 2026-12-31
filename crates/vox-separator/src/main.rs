//! `vox-separator.exe`。

// 黒い窓を出さない (Issue #512)。 debug とテストのビルドは、今いるコンソールに出力する
#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe};

use vox_separator::protocol::FailureKind;
use vox_separator::{WindowsBackend, run};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

fn main() {
    // DLL は実行ファイルの隣に置く
    let executable = std::env::current_exe().expect("the path of the executable");
    let dll_dir = executable.parent().expect("the folder of the executable");
    // 作ると DLL の探し方が絞られ、壊れた DLL のダイアログも出なくなるので、何かを読み込む前に作る
    let backend = WindowsBackend::new(dll_dir.to_owned());

    let mut stdout = io::stdout().lock();
    let code = exit_code(|| run(std::env::args_os().skip(1), &backend, &mut stdout));
    let _ = stdout.flush();
    // DLL の終了の処理で止まってプロセスが残ることがあるので、それを通さずに終える (ADR 0058)
    // SAFETY: 自分を指す擬似ハンドル。 出力のファイルは閉じ、標準出力は流し終えている
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), u32::from(code)) };
    // TerminateProcess が失敗したときだけここに来る
    std::process::exit(code.into());
}

/// `run` の終了コード。 panic しても DLL の終了の処理を通らないように、ここで受けて `other` の
/// コードにする。 panic の文は標準エラーに出る。
fn exit_code(run: impl FnOnce() -> u8) -> u8 {
    panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| FailureKind::Other.exit_code())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_ends_with_the_other_exit_code() {
        assert_eq!(exit_code(|| panic!("a panic for the test")), 1);
    }

    #[test]
    fn the_exit_code_of_the_run_is_kept() {
        assert_eq!(exit_code(|| 0), 0);
        assert_eq!(exit_code(|| 4), 4);
    }
}
