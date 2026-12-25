//! 手元の曲で、拍に合わせるタイミングの補正を聴くためのファイルを書くコマンド。
//!
//! ```text
//! cargo run --release -p vox-core --example listen_timing_correction -- <カラオケ> <ボーカル> <強さ> <細かさ> <出力 1> <出力 2> [オプション]...
//! ```
//!
//! 出力 1 は補正した歌、出力 2 はそれとカラオケを重ねたもの (どちらも 32-bit float の WAV)。 出力は、
//! リポジトリの作業ツリーの外の、まだないファイルにする。 処理の本体は
//! `vox_core::dev::listen_timing_correction::run`。 結果は標準出力に、エラーは標準エラーに出す。 ファイル名と
//! パスは出力しない。

use std::path::Path;
use std::process::ExitCode;

use vox_core::dev::listen_timing_correction::run;
use vox_core::dev::measure_analysis::unicode_args;

fn main() -> ExitCode {
    let workspace_root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    // `std::env::args` は、Unicode にできない引数で panic して中身を出すので、`args_os` で受ける
    match unicode_args(std::env::args_os().skip(1)).and_then(|args| run(&args, workspace_root)) {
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
