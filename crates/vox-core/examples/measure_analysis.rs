//! 手元の曲で、カラオケのテンポ・キーの判定と、ボーカルの歌い出しの位置の探索を測るコマンド。
//!
//! ```text
//! cargo run --release -p vox-core --example measure_analysis -- <カラオケ> [<ボーカル> [excerpts]]
//! ```
//!
//! 処理の本体は `vox_core::dev::measure_analysis::run`。 結果は標準出力だけに出し、ファイルは書かない。
//! ファイル名とパスは出力しない。

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stdout = std::io::stdout().lock();
    match vox_core::dev::measure_analysis::run(&args, &mut stdout) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
