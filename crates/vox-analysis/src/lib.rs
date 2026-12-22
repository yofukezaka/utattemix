//! vox-analysis: 音声の解析 (F0 推定と音符分割)。

mod expression;
mod f0;
mod loudness;
mod onset;
mod pitch_marks;
mod progress;
mod pyin;
mod segment;
mod stats;
mod tuning;
mod vocal;

pub use f0::{AnalysisProgress, F0Estimator, F0Frame, F0Track};
pub use pitch_marks::{PITCH_MARK_METHOD_VERSION, estimate_pitch_marks};
pub use pyin::Pyin;
pub use vocal::{AnalyzedNote, METHOD_VERSION, VocalAnalysisOutput, analyze_vocal, modulation};

/// 解析が受け付けるサンプルレートの下限 (Hz)。
pub(crate) const MIN_SAMPLE_RATE: u32 = 8000;
/// 解析が受け付けるサンプルレートの上限 (Hz)。
pub(crate) const MAX_SAMPLE_RATE: u32 = 384_000;
