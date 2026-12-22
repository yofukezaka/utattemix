//! 手元の歌声で、下げた声の音量の差を測るコマンド。 すべての音符を移調量ごとに移調して、出力の RMS を元の声の同じ範囲の
//! RMS と比べた dB を、標準出力に移調量ごとに 1 行で出す (f159 の P15)。
//!
//! ```text
//! cargo run --release -p vox-core --example measure_downshift -- <ボーカルのファイル> <移調量 (セント)>...
//! 例: cargo run --release -p vox-core --example measure_downshift -- vocal.wav -100 -300 -600 -1200
//! ```
//!
//! 処理の本体は `vox_core::dev::measure_downshift::run`。 ファイルには何も書かず、ファイル名とパスも出力しない。

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match vox_core::dev::measure_downshift::run(&args) {
        Ok(table) => {
            let mut stdout = std::io::stdout().lock();
            if stdout.write_all(table.as_bytes()).is_err() {
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
