//! タイミングの試聴のコマンド: ボーカルのファイルの音符の一覧を出す。 音符を動かした音を WAV に書き出す。
//!
//! ```text
//! cargo run --release -p vox-core --example shift_timing -- list <ボーカルのファイル>
//! cargo run --release -p vox-core --example shift_timing -- render <ボーカルのファイル> <出力のファイル> <変更>... [数値の引数]...
//! ```
//!
//! # list
//!
//! 音符の一覧をタブ区切りで標準出力に出す。 列は `番号`・`開始 (s)`・`長さ (ms)`・`前の間 (ms)`・`後ろの間 (ms)`。
//! 番号は 1 から始まり、全体を時刻の順に通して数える。 相手のない側の間は `-`。
//!
//! # render
//!
//! 変更を反映した WAV (32-bit float。 入力と同じレート・チャンネル数・長さ) を出力のファイルに書く。 出力は
//! リポジトリの作業ツリーの外の、まだないファイルにする (入力と同じファイルにもできない)。 書いた後、標準出力に
//! 結果の表を 2 つ、空行で区切って出す。
//!
//! - 音符の表: 変更した音符と、解決した位置か長さが値から変わった音符の、解決した開始 (s)・長さ (ms)・伸縮比と、
//!   `開始が値と違う`・`長さが値と違う`・`範囲の外` の `yes`/`no`
//! - 間の表: 縮めた・延ばした間の、元の開始 (s)・元の長さ (ms)・出力の開始 (s)・変わった長さ (ms)
//!
//! 変更は `<番号>:<移動量 ms>:<長さの変化量 ms>[:<移調量 セント>]` (番号は `list` の番号。 例: `12:-30:0`、
//! `12:0:40:-1200`)。 移動量と長さの変化量はミリ秒の整数 (負を許す)、移調量は -1200 以上 1200 以下の整数で、
//! 省くと音高を変えない。 同じ番号を 2 回は書けない。
//!
//! 数値の引数 (`--` で始まり、次の引数を値にする。 どれも 1 回まで。 書かなければ既定値):
//!
//! | 引数 | 値 | 意味 |
//! | --- | --- | --- |
//! | `--consonant-max-ms` | 正の整数 | 直前の子音とみなす部分の上限 (ミリ秒) |
//! | `--quiet-range-db` | 正の実数 | 最も静かな所を決める、静かさの幅 (dB) |
//! | `--repeat-ms` | `MIN-MAX` (正の整数、MIN ≤ MAX) | 間を延ばすときに繰り返す長さの範囲 (ミリ秒) |
//! | `--stretch-range` | `MIN-MAX` (0 < MIN ≤ 1 ≤ MAX) | 伸縮の判定の範囲。 範囲の外は `範囲の外` が `yes` |
//! | `--short-gap-max-ms` | 0 以上の整数 | 短い間の上限 (ミリ秒。 ちょうどを含む)。 音符どうしのこの長さ以下の間は伸び縮みしない。 0 は短い間なし |
//!
//! 例: `render in.wav out.wav 12:-30:0 --consonant-max-ms 30 --stretch-range 0.5-2.5`
//!
//! 例: `render in.wav out.wav 12:-30:0 --short-gap-max-ms 10`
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
