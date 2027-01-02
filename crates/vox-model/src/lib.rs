//! vox-model: ドキュメントのデータ型と不変条件。

mod analysis;
mod auto_pitch;
mod curve;
mod document;
mod estimated;
mod grid;
mod hex;
mod key;
mod note_matches;
mod pitch_correction;
mod pitch_marks;
mod pitch_target;
mod sample_rate;
mod separation;
mod song_alignment;
mod song_key;
mod song_map;
mod source;
mod tempo;
mod time;
mod time_map;
mod track;
mod transpose;
mod view;
mod vocal_alignment;

pub use analysis::{
    AnalysisFrames, AnalysisHash, ExpressionTag, FrameClass, Layered, Note, NoteId, OutputSpan,
    Phrase, TimingLayers, VocalAnalysis, group_phrases,
};
pub use auto_pitch::{AutoPitchRecord, TimingRecord, TrackCorrection};
pub use curve::{CurveOverride, CurveSpan};
pub use document::Document;
pub use estimated::Estimated;
pub use grid::{
    BeatResolution, Grid, GridBeat, GridPosition, ResolutionLine, ResolutionLines, SnapUnit,
};
pub use key::{KeyMode, MusicalKey};
pub use note_matches::{NoteMatch, NoteMatches};
pub use pitch_correction::{corrected_center, correction_target};
pub use pitch_marks::{PitchMarks, PitchMarksHash};
pub use pitch_target::pitch_target_centers;
pub use sample_rate::{MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, SAMPLE_RATE_RANGE};
pub use separation::{SEPARATION_MODELS, SeparationModel, SeparationModelFile, separation_model};
pub use song_alignment::{SongAlignmentFound, SongAlignmentRecord};
pub use song_key::{KeyChoice, SongKey, TrackKey};
pub use song_map::{SongMap, SongMapPoint};
pub use source::{GeneratedFrom, Source, SourceHash};
pub use tempo::{
    SAME_TIME_SECONDS, SongTempo, TempoMap, TempoOrigin, TempoSection, TempoSections, TimeSignature,
};
pub use time::{
    Cents, FrameCount, FrameOffset, Seconds, SourceFrame, SourceRange, TrackFrame, TrackTimebase,
};
pub use time_map::{
    GapLimits, Linear, LinearSpan, NoteLimits, OffsetRange, PlacementSolver, PlannedNote,
    QuantizeCluster, QuantizePlan, ResolvedNote, SegmentKind, TimeMap, TimeMapInput, TimeMapParams,
    TimeSegment, VowelStretch, decide_offsets, plan_quantizes, resolve_quantized_time_map,
    resolve_time_map, settle_quantizes,
};
pub use track::{
    OFFSET_LIMIT_SECONDS, PAN_MAX, PAN_MIN, Track, TrackId, TrackRole, VOLUME_DB_MAX,
    VOLUME_DB_MIN, track_name_from_file_name,
};
pub use transpose::TransposeSemitones;
pub use view::{
    INSPECTOR_WIDTH_MAX, INSPECTOR_WIDTH_MIN, PIXELS_PER_SECOND_MAX, PIXELS_PER_SECOND_MIN,
    PanelVisibility, TRACK_LIST_WIDTH_MAX, TRACK_LIST_WIDTH_MIN, ViewSettings,
};
pub use vocal_alignment::{AlignmentOutcome, VocalAlignment};
