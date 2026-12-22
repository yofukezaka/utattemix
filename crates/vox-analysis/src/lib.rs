//! vox-analysis: 音声の解析 (ボーカルの F0 推定と音符分割、カラオケの発音の強さ、テンポ、キー、歌い出しの合う位置)。

mod alignment;
mod expression;
mod f0;
mod karaoke;
mod karaoke_tuning;
mod key;
mod loudness;
mod onset;
mod onset_envelope;
mod pitch_marks;
mod progress;
mod pyin;
mod segment;
mod stats;
mod tempo;
mod tuning;
mod vocal;

pub use alignment::{
    AlignmentPeak, AlignmentSearch, NoAlignment, ShiftRange, is_worth_moving, search_alignment,
};
pub use f0::{AnalysisProgress, F0Estimator, F0Frame, F0Track};
pub use key::{KeyAnalysis, KeyCandidate, analyze_key};
pub use onset_envelope::{OnsetEnvelope, onset_envelope};
pub use pitch_marks::{PITCH_MARK_METHOD_VERSION, estimate_pitch_marks};
pub use pyin::Pyin;
pub use tempo::{TempoAnalysis, analyze_tempo};
pub use vocal::{AnalyzedNote, METHOD_VERSION, VocalAnalysisOutput, analyze_vocal, modulation};

/// 解析が受け付けるサンプルレートの下限 (Hz)。
pub(crate) const MIN_SAMPLE_RATE: u32 = 8000;
/// 解析が受け付けるサンプルレートの上限 (Hz)。
pub(crate) const MAX_SAMPLE_RATE: u32 = 384_000;
