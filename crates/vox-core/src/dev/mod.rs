//! 開発用の部品。 アプリは使わない。 次を置く。
//!
//! - 試聴のコマンド (`examples/shift_vocal.rs`) の本体 (`shift_vocal`)
//! - タイミングの試聴のコマンド (`examples/shift_timing.rs`) の本体 (`shift_timing`)
//! - 手元の歌声で下げた声の音量の差を測るコマンド (`examples/measure_downshift.rs`) の本体 (`measure_downshift`)
//! - 手元の曲で解析を測るコマンド (`examples/measure_analysis.rs`) の本体 (`measure_analysis`)
//! - 手元の曲で曲の位置合わせと頭合わせを測るコマンド (`examples/measure_song_alignment.rs`) の本体 (`measure_song_alignment`)
//! - 手元の曲でタイミングの補正を測るコマンド (`examples/measure_timing_correction.rs`) の本体 (`measure_timing_correction`)
//! - 手元の曲でお手本の解析を測るコマンド (`examples/measure_reference_vocal.rs`) の本体 (`measure_reference_vocal`)
//! - 手元の曲でキーの差の推定を測るコマンド (`examples/measure_transpose.rs`) の本体 (`measure_transpose`)
//! - 手元の曲で歌どうしの対応を測るコマンド (`examples/measure_note_matching.rs`) の本体 (`measure_note_matching`)
//! - 手元の曲でタイミングの補正を聴くためのファイルを書くコマンド (`examples/listen_timing_correction.rs`) の本体 (`listen_timing_correction`)
//! - 試聴のコマンドが共有する、出力の安全の規則 (`safe_output`。 作業ツリーの中・入力と同じ・すでにあるファイルには書かない)
//! - タイミングの補正の測定と試聴が共有する、歌への補正とずらし、引数の数の読み取りの部品 (`timing_correction`)

pub mod listen_timing_correction;
pub mod measure_analysis;
pub mod measure_downshift;
pub mod measure_note_matching;
pub mod measure_reference_vocal;
pub mod measure_song_alignment;
pub mod measure_timing_correction;
pub mod measure_transpose;
mod safe_output;
pub mod shift_timing;
pub mod shift_vocal;
mod timing_correction;
