//! タイミングの試聴のコマンド: ボーカルのファイルの音符の一覧を出す。 音符を動かした音を WAV に書き出す。
//!
//! ```text
//! cargo run --release -p vox-core --example shift_timing -- list <ボーカルのファイル>
//! cargo run --release -p vox-core --example shift_timing -- render <ボーカルのファイル> <出力のファイル> <変更>...
//! ```
//!
//! 変更は `<番号>:<移動量 ms>:<長さの変化量 ms>[:<移調量 セント>]` (番号は `list` の番号)。
//!
//! 処理の本体は `vox_core::dev::shift_timing::run`。 結果は標準出力に、エラーは標準エラーに出す。

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let workspace_root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    match vox_core::dev::shift_timing::run(&args, workspace_root) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
