//! vox-analysis: 音声の解析 (ボーカルとお手本の歌声の F0 推定と音符分割、カラオケの発音の強さ、テンポ、キー、歌い出しの合う位置)。

mod alignment;
mod center_focus;
mod expression;
mod f0;
mod karaoke;
mod karaoke_tuning;
mod key;
mod loudness;
mod note_merge;
mod onset;
mod onset_envelope;
mod pitch_marks;
mod progress;
mod pyin;
mod reference;
mod segment;
mod stats;
mod tempo;
mod tuning;
mod vocal;

pub use alignment::{
    AlignmentPeak, AlignmentSearch, NoAlignment, ShiftRange, is_worth_moving, search_alignment,
};
pub use center_focus::CenterFocus;
pub use f0::{AnalysisProgress, F0Estimator, F0Frame, F0Track};
pub use key::{KeyAnalysis, KeyCandidate, analyze_key};
pub use note_merge::MergeRules;
pub use onset_envelope::{OnsetEnvelope, onset_envelope};
pub use pitch_marks::{PITCH_MARK_METHOD_VERSION, estimate_pitch_marks};
pub use pyin::Pyin;
pub use reference::{
    REFERENCE_METHOD_VERSION, ReferenceDetails, ReferenceSettings, analyze_reference_vocal,
    analyze_reference_vocal_with,
};
pub use tempo::{TempoAnalysis, analyze_tempo};
pub use vocal::{AnalyzedNote, METHOD_VERSION, VocalAnalysisOutput, analyze_vocal, modulation};
