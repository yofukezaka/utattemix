//! vox-core: 編集セッション・コマンド処理・Undo/Redo・ジョブ管理・GUI 向け API。

#[cfg(test)]
mod analysis_job_tests;
mod analysis_result;
mod analysis_store;
mod analyze_job;
mod audible;
mod audio_settings;
#[cfg(test)]
mod audio_settings_tests;
mod autosave;
#[cfg(test)]
mod autosave_tests;
mod beat_estimate;
#[cfg(test)]
mod beat_estimate_tests;
mod beat_target;
#[cfg(test)]
mod beat_target_tests;
mod cache_cleaner;
#[cfg(test)]
mod cache_cleaner_tests;
#[cfg(test)]
mod cache_job_tests;
mod cache_limit;
#[cfg(test)]
mod cache_limit_tests;
mod child_job;
mod clock;
mod command;
mod compare;
#[cfg(test)]
mod compare_tests;
mod correction_plan;
#[cfg(test)]
mod correction_plan_tests;
#[doc(hidden)]
pub mod dev;
mod effective_transpose;
#[cfg(test)]
mod effective_transpose_tests;
mod export_audio;
#[cfg(test)]
mod export_audio_tests;
mod export_job;
#[cfg(test)]
mod export_job_tests;
#[cfg(test)]
mod export_mix_tests;
mod export_request;
#[cfg(test)]
mod export_request_tests;
#[cfg(test)]
mod extended_source_tests;
mod files_in_use;
mod generated_intake;
#[cfg(test)]
mod generated_intake_tests;
mod history;
#[cfg(test)]
mod history_growth;
#[cfg(test)]
mod history_tests;
mod job;
#[cfg(test)]
mod job_tests;
mod karaoke_analysis_job;
#[cfg(test)]
mod karaoke_analysis_tests;
mod load_job;
pub mod logging;
#[cfg(test)]
mod logging_events_tests;
#[cfg(test)]
mod logging_tests;
#[cfg(test)]
mod loop_range_tests;
mod model_download_job;
#[cfg(test)]
mod model_download_job_tests;
mod model_transport;
mod note_edit;
mod note_matches;
#[cfg(test)]
mod note_matches_tests;
#[cfg(test)]
mod note_targets_tests;
#[cfg(test)]
mod null_tests;
mod onset_plan;
#[cfg(test)]
mod onset_plan_tests;
mod original_group;
#[cfg(test)]
mod original_group_tests;
mod original_time;
#[cfg(test)]
mod original_time_tests;
mod originals_placement;
#[cfg(test)]
mod originals_placement_tests;
mod output_worker;
#[cfg(test)]
mod overwrite_tests;
pub mod panic_log;
#[cfg(test)]
mod panic_log_tests;
mod peaks;
#[cfg(test)]
mod peaks_tests;
mod pitch_correction;
#[cfg(test)]
mod pitch_correction_tests;
mod pitch_mark_job;
mod pitch_mark_store;
#[cfg(test)]
mod pitch_marks_tests;
mod place_query;
mod plan_elements;
mod playback;
#[cfg(test)]
mod playback_tests;
mod process_separator;
#[cfg(test)]
mod process_separator_tests;
mod project_session;
#[cfg(test)]
mod project_sources_recovery_tests;
#[cfg(test)]
mod project_sources_tests;
#[cfg(test)]
mod project_test_support;
#[cfg(test)]
mod project_tests;
mod recent_projects;
#[cfg(test)]
mod recent_projects_session_tests;
#[cfg(test)]
mod recent_projects_tests;
mod recovery;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod reference_analysis_tests;
mod reference_vocal;
mod registry;
mod relink;
#[cfg(test)]
mod relink_tests;
#[cfg(test)]
mod reload_during_analysis_tests;
#[cfg(test)]
mod reload_while_opening_tests;
mod render_jobs;
#[cfg(test)]
mod render_playback_tests;
mod render_work;
mod segment_planner;
#[cfg(test)]
mod separated_reference_tests;
mod separation_choice;
#[cfg(test)]
mod separation_choice_tests;
mod separation_job;
#[cfg(test)]
mod separation_job_tests;
mod separation_models;
#[cfg(test)]
mod separation_models_tests;
mod separation_result;
#[cfg(test)]
mod separation_result_tests;
mod separation_session;
mod session;
#[cfg(test)]
mod session_tests;
mod settings_store;
#[cfg(test)]
mod settings_store_tests;
mod song_alignment_store;
mod source_adapter;
mod source_cleanup;
#[cfg(test)]
mod source_cleanup_tests;
mod source_holds;
mod source_load;
#[cfg(test)]
mod source_load_tests;
mod source_segments;
mod split_merge_plan;
#[cfg(test)]
mod split_merge_plan_tests;
mod tempo_edit;
#[cfg(test)]
mod tempo_edit_tests;
#[cfg(any(test, feature = "test-hooks"))]
pub mod test_doubles;
#[cfg(any(test, feature = "test-hooks"))]
pub mod test_estimator;
#[cfg(test)]
mod test_support;
mod time_map_store;
#[cfg(test)]
mod timed_playback_tests;
#[cfg(test)]
mod timed_switch_tests;
#[cfg(test)]
mod timing_correction_command_tests;
mod timing_plan;
#[cfg(test)]
mod timing_plan_playback_tests;
#[cfg(test)]
mod timing_plan_tests;
mod timing_record;
#[cfg(test)]
mod timing_record_tests;
mod track_plan;
mod vocal_alignment;
#[cfg(test)]
mod vocal_alignment_flow_tests;
mod vocal_alignment_job;
#[cfg(test)]
mod vocal_alignment_job_tests;
mod vocal_alignment_store;
#[cfg(test)]
mod vocal_alignment_tests;
mod vocal_separator;
mod winhttp_transport;
mod worker_pool;
mod write_worker;

pub use analyze_job::AnalysisFailure;
pub use audio_settings::{
    AudioSettings, BUFFER_CHOICES, BufferChoice, BufferOption, DeviceChoice, DeviceOption,
    RATE_CHOICES, RateChoice, RateFallback, RateOption, ResolvedOutput, buffer_options,
    cover_vocal_rate, device_options, find_device, missing_device_name, rate_options,
    resolve_output,
};
pub use autosave::{
    AUTOSAVE_INTERVAL_NS, AutosaveSession, AutosaveStatus, default_autosave_dir, format_saved_at,
};
pub use beat_estimate::{BeatEstimate, EstimateSettings};
pub use beat_target::{
    BeatTarget, BeatTargets, ClusterTarget, NoteCluster, TargetStatus, beat_targets, note_clusters,
};
pub use cache_cleaner::CacheUsage;
pub use cache_limit::{
    BYTES_PER_GB, CACHE_LIMIT_DEFAULT_GB, CACHE_LIMIT_MAX_GB, CACHE_LIMIT_MIN_GB,
    clamp_cache_limit_gb,
};
pub use clock::{Clock, SystemClock};
pub use command::{Command, NOTE_SCALE_MAX, NoteScaleKind, TimingCorrection, TimingRecordChange};
pub use compare::CompareTarget;
pub use correction_plan::{
    CorrectionPlan, OverwritePlan, TimingSettings, TimingStatus, TrackTimingResult,
};
pub use effective_transpose::{EffectiveRival, EffectiveTranspose};
pub use export_job::{ExistingDest, ExportFailure, StartExportError};
pub use export_request::{
    ExportChannels, ExportFormat, ExportMatchRate, ExportRateSource, ExportRefusal, ExportSettings,
    PreparedExport,
};
pub use files_in_use::SourceFileHold;
pub use history::VersionId;
pub use job::{JobId, JobKind, JobStatus};
pub use karaoke_analysis_job::{KaraokeAnalysisRun, KaraokeAnalyzer};
pub use model_download_job::{ModelDownload, ModelDownloadFailure, ModelDownloadResult};
pub use model_transport::{ModelTransport, TransportError, TransportResponse};
pub use note_matches::{NoteMatchRefusal, NoteMatchTarget, plan_note_matches};
pub use onset_plan::{OnsetPlan, OnsetStep, OnsetStop};
pub use original_group::{OriginalGroup, group_start, is_prepared_original_vocal, original_group};
pub use original_time::{original_to_output, output_to_original};
pub use originals_placement::{
    GroupPlacement, OriginalsPlacement, PlacementRefusal, place_originals,
};
pub use peaks::{
    PeakSource, WaveformPeaks, ZOOMED_LEVEL, select_level, select_zoomed_source, visible_range,
};
pub use pitch_correction::{
    PitchCorrectionCounts, PitchStrength, has_pitch_correction, overwritable_note_count,
    overwritable_note_count_of, pitch_correction_counts,
};
pub use playback::{MIN_LOOP_RANGE_SECONDS, Notice};
pub use process_separator::ProcessSeparator;
pub use project_session::ProjectOpenFailure;
pub use recent_projects::{
    MAX_RECENT_PROJECTS, RECENT_PROJECTS_FILE, RecentOp, RecentProjects, RecentProjectsWriter,
    RecentWriteError, RecentWriteResult, encode_recent_projects, read_recent_projects,
};
pub use recovery::LeftoverSession;
pub use reference_vocal::used_reference_vocal;
pub use registry::{MissingKind, SourceRegistry};
pub use separation_choice::{
    ActiveModel, GpuState, ModelUsability, active_model, model_usability, shown_model,
};
pub use separation_job::{SeparationFailure, SeparationStatus};
pub use separation_models::{ModelUse, RemoveModelError};
pub use separation_result::{has_prepared_original_vocal, separated_tracks};
pub use session::{
    EditState, ObserverHook, Session, SessionConfig, SessionEvent, default_settings_dir,
};
pub use settings_store::{
    RealSettingsFs, SETTINGS_FILE_NAME, SettingsFs, SettingsLoad, SettingsRead, SettingsWriteError,
    SettingsWriteKind, SettingsWriter, StoredSettings, read_settings, read_stored_settings,
    write_settings,
};
pub use split_merge_plan::MergeDecision;
pub use tempo_edit::{TEMPO_BPM_MAX, TEMPO_BPM_MIN, tempo_origin_seconds};
pub use timing_plan::{NoteSide, TimingEdit, TimingPlan, TimingStep, TimingStop};
pub use timing_record::has_timing_off_the_lines;
pub use vocal_alignment::{AlignmentReport, ReportOutcome, VocalPosition, VocalPositionKind};
pub use vocal_alignment_job::VocalAligner;
pub use vocal_separator::{
    GpuAdapter, SeparationDevice, SeparationError, SeparationRequest, VocalSeparator,
};
pub use vox_analysis::{
    AlignmentPeak, AlignmentSearch, AnalysisProgress, AnalyzedNote, F0Estimator, F0Frame, F0Track,
    KeyAnalysis, KeyCandidate, NoAlignment, Pyin, ShiftRange, TempoAnalysis,
};
pub use vox_engine::{
    AudioOutput, DeviceInfo, EngineConfig, FakeOutput, OpenError, OpenFailure, OutputStream,
    fake_device,
};
pub use vox_io::LoadError;
pub use winhttp_transport::WinHttpTransport;
// アプリのデータを置くフォルダの基準。 vox-app は vox-io に依存しない。
pub use vox_io::{app_data_base, app_data_base_from};
pub use vox_render::{
    FrameWindow, phrase_render_range, phrase_render_ranges, target_pitch_curve,
    target_pitch_curve_in, target_pitch_curve_window,
};
// `SessionConfig` に差し込む部品の型。 vox-app は vox-io に依存せず、テストの偽の部品を vox-core 経由で作る。
pub use vox_io::{
    AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, FileOps, FileStamp, Flow,
    LoadObserver, ModelCheck, ModelFiles, PcmMap, ReadSeek, RealFileOps, Stage,
};
// プロジェクトの保存・開くが使う型。 vox-app は vox-io に依存しない。
pub use vox_io::autosave_files::{AutosaveFs, LockHandle, RealAutosaveFs};
pub use vox_io::project::{Migrations, SaveError, ensure_voxproj_suffix, has_voxproj_suffix};
pub use vox_model::{
    AlignmentOutcome, AnalysisFrames, AnalysisHash, AutoPitchRecord, BeatResolution, Cents,
    CurveOverride, CurveSpan, Document, Estimated, ExpressionTag, FrameClass, FrameCount,
    FrameOffset, Grid, GridBeat, GridPosition, KeyChoice, KeyMode, Layered, MusicalKey, Note,
    NoteId, NoteMatch, NoteMatches, OFFSET_LIMIT_SECONDS, OutputSpan, PAN_MAX, PAN_MIN,
    PanelVisibility, Phrase, PitchMarks, PitchMarksHash, ResolutionLine, ResolutionLines,
    ResolvedNote, SEPARATION_MODELS, Seconds, SeparationModel, SnapUnit, SongAlignmentFound,
    SongAlignmentRecord, SongKey, SongMap, SongMapPoint, SongTempo, Source, SourceFrame,
    SourceHash, SourceRange, TempoMap, TempoOrigin, TempoSection, TempoSections, TimeMap,
    TimeSignature, TimingLayers, TimingRecord, Track, TrackCorrection, TrackFrame, TrackId,
    TrackKey, TrackRole, TrackTimebase, TransposeSemitones, VOLUME_DB_MAX, VOLUME_DB_MIN,
    ViewSettings, VocalAlignment, VocalAnalysis, corrected_center, correction_target,
    pitch_target_centers, separation_model, track_name_from_file_name,
};
// vox-app のテストが、セッションなしで時間マップを組み立てるのに使う。 本番のビルドには入らない
#[cfg(any(test, feature = "test-hooks"))]
pub use vox_model::{TimeMapInput, TimeMapParams, resolve_time_map};

// テストでは、確保・解放の検出 (assert_no_alloc) を有効にする。 コールバックの中の確保・解放を数える (RT8、RT11)。
#[cfg(all(test, debug_assertions))]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;
