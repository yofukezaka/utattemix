//! 試聴のコマンド: ボーカルのファイルのすべての音符を移調して、32-bit float の WAV に書く。
//!
//! ```text
//! cargo run --release -p vox-core --example shift_vocal -- <ボーカルのファイル> <移調量 (セント)> <出力のファイル> [--analysis <vocal|reference>]
//! ```
//!
//! `--analysis` は解析の選び方で、省略したときは `vocal` (歌ってみたボーカルの解析)。 `reference` はお手本の解析。
//!
//! 処理の本体は `vox_core::dev::shift_vocal::run`。 出力のファイルは、リポジトリのどの作業ツリーの中にも
//! 書けない。

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let workspace_root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    match vox_core::dev::shift_vocal::run(&args, workspace_root) {
        Ok(()) => {
            println!("書き出しました: {}", args[2]);
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
