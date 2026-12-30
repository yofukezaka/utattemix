//! 実行ファイルを起動する。 DLL のない所で動かすので、`target` に DLL があっても結果は変わらない。

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vox_testkit::TempDir;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::CREATE_DEFAULT_ERROR_MODE;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

/// 日本語と空白を含むフォルダに写した実行ファイル。
struct Copied {
    _dir: TempDir,
    folder: PathBuf,
}

impl Copied {
    fn new() -> Copied {
        let dir = TempDir::new("separator-exe");
        let folder = dir.path().join("分離 の 場所");
        fs::create_dir(&folder).expect("create a folder");
        fs::copy(
            env!("CARGO_BIN_EXE_vox-separator"),
            folder.join("vox-separator.exe"),
        )
        .expect("copy the executable");
        Copied { _dir: dir, folder }
    }

    /// 終了コードと、標準出力の行。
    fn run(&self, args: &[&str]) -> (Option<i32>, Vec<Value>) {
        let output = Command::new(self.folder.join("vox-separator.exe"))
            .args(args)
            .current_dir(&self.folder)
            .output()
            .expect("start the executable");
        let lines = String::from_utf8(output.stdout)
            .expect("stdout is UTF-8")
            .lines()
            .map(|line| serde_json::from_str(line).expect("each line is JSON"))
            .collect();
        (output.status.code(), lines)
    }
}

const SEPARATE: [&str; 15] = [
    "separate",
    "--model",
    "melband-roformer-distilled-1",
    "--model-dir",
    "models",
    "--device",
    "cpu",
    "--origin",
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "--input",
    "song.wav",
    "--vocals",
    "vocals.wav",
    "--instrumental",
    "instrumental.wav",
];

/// `probe` と `separate` が `runtime` で終わり、`message` に `name` が入る。
fn assert_runtime_failure(copied: &Copied, name: &str) {
    for args in [&["probe"][..], &SEPARATE] {
        let (code, lines) = copied.run(args);
        assert_eq!(code, Some(7), "{args:?}: {lines:?}");
        assert_eq!(lines.len(), 1, "{args:?}: {lines:?}");
        assert_eq!(lines[0]["type"], json!("error"), "{lines:?}");
        assert_eq!(lines[0]["kind"], json!("runtime"), "{lines:?}");
        let message = lines[0]["message"].as_str().expect("message");
        assert!(message.contains(name), "{message}");
    }
}

#[test]
fn without_the_dlls_both_commands_report_a_runtime_failure() {
    assert_runtime_failure(&Copied::new(), ".dll");
}

#[test]
fn one_dll_alone_is_not_enough() {
    for (present, missing) in [
        ("onnxruntime.dll", "dxcompiler.dll"),
        ("dxcompiler.dll", "onnxruntime.dll"),
    ] {
        let copied = Copied::new();
        fs::write(copied.folder.join(present), b"not a DLL").expect("write a file");
        assert_runtime_failure(&copied, missing);
    }
}

#[test]
fn files_that_are_not_dlls_are_a_runtime_failure() {
    let copied = Copied::new();
    for name in ["onnxruntime.dll", "dxcompiler.dll"] {
        fs::write(copied.folder.join(name), b"not a DLL").expect("write a file");
    }
    assert_runtime_failure(&copied, ".dll");
}

/// 題名が `name` で始まる窓を閉じる。 壊れた DLL のダイアログは OS が持つ窓で、子を止めても残る。
/// OS はこのダイアログを 1 つずつ出すので、ほかのが開いている間の順番待ちの分は閉じられない。
fn close_windows_of(name: &str) {
    unsafe extern "system" fn close(window: HWND, name: LPARAM) -> BOOL {
        // SAFETY: `name` は、下の `EnumWindows` が返るまで生きている `&str` を指す
        let name = unsafe { *(name.0 as *const &str) };
        let mut title = [0; 512];
        // SAFETY: 配列の長さは引数と一緒に渡る
        let len = unsafe { GetWindowTextW(window, &mut title) };
        if String::from_utf16_lossy(&title[..len as usize]).starts_with(name) {
            // SAFETY: 閉じることを窓に頼むだけ
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        true.into()
    }
    // SAFETY: `name` は呼び出しの間は生きている
    unsafe { EnumWindows(Some(close), LPARAM(&raw const name as isize)) }.expect("list windows");
}

/// エクスプローラーから起動したアプリの子は、普通は既定のエラーモードになる。 そのままだと、壊れた
/// DLL の読み込みは、ダイアログを閉じるまで戻らない。
#[test]
fn a_broken_dll_does_not_wait_at_a_dialog() {
    let copied = Copied::new();
    for name in ["onnxruntime.dll", "dxcompiler.dll"] {
        fs::write(copied.folder.join(name), b"not a DLL").expect("write a file");
    }
    // ダイアログの題名は実行ファイルの名前で始まる。 ほかの窓を閉じないように、この回だけの名前にする
    let program = format!("broken-dll-{}.exe", std::process::id());
    let executable = copied.folder.join(&program);
    fs::rename(copied.folder.join("vox-separator.exe"), &executable).expect("rename");
    let mut child = Command::new(executable)
        .arg("probe")
        .current_dir(&copied.folder)
        // このテストのプロセスのエラーモードを継がせない
        .creation_flags(CREATE_DEFAULT_ERROR_MODE.0)
        .stdout(Stdio::null())
        .spawn()
        .expect("start the executable");
    let deadline = Instant::now() + Duration::from_secs(30);
    let code = loop {
        if let Some(status) = child.try_wait().expect("wait for the child") {
            break status.code();
        }
        if Instant::now() >= deadline {
            // 先に閉じると子が先へ進んで、次の DLL のダイアログが出るので、先に止める
            child.kill().expect("kill the child");
            child.wait().expect("wait for the child");
            close_windows_of(&program);
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(code, Some(7), "None: the child did not end in time");
}

#[test]
fn no_arguments_are_a_usage_failure() {
    let (code, lines) = Copied::new().run(&[]);
    assert_eq!(code, Some(2), "{lines:?}");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["kind"], json!("usage"), "{lines:?}");
}
