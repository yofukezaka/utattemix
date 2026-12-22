//! 開発用の部品。 アプリは使わない。 試聴のコマンド (`examples/shift_vocal.rs`) の本体と、手元の歌声で下げた声の音量の差を
//! 測るコマンド (`examples/measure_downshift.rs`) の本体と、手元の曲で解析を測るコマンド
//! (`examples/measure_analysis.rs`) の本体を置く。

pub mod measure_analysis;
pub mod measure_downshift;
mod safe_output;
pub mod shift_vocal;
