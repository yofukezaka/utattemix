//! 手元の曲で、お手本にする歌声と自分の歌の音符の対応を測るコマンド。
//!
//! ```text
//! cargo run --release -p vox-core --example measure_note_matching -- <お手本にする歌声> <自分の歌> <ずらす秒> <移調量> [--points <点の列>] [--notes]
//! ```
//!
//! 処理の本体は `vox_core::dev::measure_note_matching::run`。 結果は標準出力だけに出し、ファイルは書かない。
//! ファイル名とパスは出力しない。

use std::process::ExitCode;

use vox_core::dev::measure_analysis::unicode_args;
use vox_core::dev::measure_note_matching::run;

fn main() -> ExitCode {
    // `std::env::args` は、Unicode にできない引数で panic して中身を出すので、`args_os` で受ける
    let mut stdout = std::io::stdout().lock();
    match unicode_args(std::env::args_os().skip(1)).and_then(|args| run(&args, &mut stdout)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
