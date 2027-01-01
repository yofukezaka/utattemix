//! vox-analysis: 音声の解析 (ボーカルとお手本の歌声の F0 推定と音符分割、カラオケの発音の強さ、テンポ、キー、歌い出しの合う位置、原曲とカラオケの時間の対応、別に用意したボーカルの頭合わせ、2 つの歌のキーの差と音符の対応)。

mod alignment;
mod center_focus;
mod expression;
mod f0;
mod karaoke;
mod karaoke_tuning;
mod key;
mod loudness;
mod note_matching;
mod onset;
mod onset_envelope;
mod original_vocal;
mod parallel;
mod pitch_marks;
mod progress;
mod pyin;
mod reference;
mod segment;
mod song_alignment;
mod stats;
mod tempo;
mod transpose;
mod tuning;
mod vocal;

pub use alignment::{
    AlignmentPeak, AlignmentSearch, NoAlignment, ShiftRange, is_worth_moving, search_alignment,
};
pub use center_focus::CenterFocus;
pub use f0::{AnalysisProgress, F0Estimator, F0Frame, F0Track};
pub use key::{KeyAnalysis, KeyCandidate, analyze_key};
pub use note_matching::{
    MatchRule, MatchedGroup, NoteMatching, NoteToMatch, OwnNoteToMatch, match_notes,
};
pub use onset_envelope::{OnsetEnvelope, onset_envelope};
pub use original_vocal::{
    PlacementMethod, VocalMismatch, VocalPlacement, VocalPlacementDetails, align_original_vocal,
    align_original_vocal_with_details,
};
pub use pitch_marks::{PITCH_MARK_METHOD_VERSION, estimate_pitch_marks};
pub use pyin::Pyin;
pub use reference::{
    REFERENCE_METHOD_VERSION, ReferenceDetails, ReferenceSettings, analyze_reference_vocal,
    analyze_reference_vocal_with,
};
pub use song_alignment::{
    AlignedSongs, CompetitorDetails, SongAlignment, SongAlignmentDetails, SongMismatch, SongTempo,
    TimePoint, align_songs, align_songs_with_details,
};
pub use tempo::{TempoAnalysis, analyze_tempo};
pub use transpose::{
    TransposeCandidate, TransposeDetails, TransposeEstimate, TransposeNote, TransposeRival,
    estimate_transpose_semitones, estimate_transpose_semitones_with_details,
};
pub use vocal::{AnalyzedNote, METHOD_VERSION, VocalAnalysisOutput, analyze_vocal, modulation};
