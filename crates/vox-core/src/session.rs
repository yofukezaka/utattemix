//! 編集セッション。 ドキュメント、ソースの登録簿、読み込みのジョブを持つ。

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
use vox_analysis::{
    F0Estimator, KeyAnalysis, PITCH_MARK_METHOD_VERSION, TempoAnalysis, VocalAnalysisOutput,
    is_worth_moving,
};
#[cfg(test)]
use vox_engine::EngineHandle;
use vox_engine::{AudioOutput, CpalOutput, DeviceInfo, EngineConfig};
use vox_io::autosave_files::SessionDir;
use vox_io::project::{
    HistoryData, Migrations, SaveError, ensure_voxproj_suffix, has_voxproj_suffix,
};
use vox_io::source_files::{SOURCES_DIR, SourceFile, source_file_path};
use vox_io::{
    Decoder, DefaultDecoder, FileOps, LoadEnv, LoadError, LoadObserver, RealFileOps, app_data_base,
};
use vox_model::{
    AlignmentOutcome, AnalysisFrames, AnalysisHash, Document, FrameOffset, Grid, NoteId,
    PitchMarks, PitchMarksHash, SEPARATION_MODELS, Seconds, SeparationModel, SongAlignmentRecord,
    SourceFrame, SourceHash, TimeMap, TimeMapInput, TimeMapParams, Track, TrackId, TrackRole,
    TrackTimebase, ViewSettings, VocalAlignment, VocalAnalysis, settle_quantizes,
    track_name_from_file_name,
};

use crate::analysis_store::AnalysisStore;
use crate::analyze_job::{AnalysisFailure, AnalysisSubject, AnalyzeJob};
use crate::audio_settings::{AudioSettings, BufferChoice, DeviceChoice, RateChoice};
use crate::autosave::{
    AutosaveSession, AutosaveSnapshot, AutosaveStatus, AutosavedSources, is_under,
};
use crate::cache_cleaner::{CacheCleaner, CacheUsage};
use crate::cache_limit::{BYTES_PER_GB, clamp_cache_limit_gb};
use crate::command::{Command, cover_vocal_analysis};
use crate::compare::CompareTarget;
use crate::correction_plan::{self, CorrectionPlan, OverwritePlan, TimingSettings};
use crate::effective_transpose::{EffectiveTranspose, TransposeMemo};
use crate::export_audio::{ExportContent, MissingExportSources};
use crate::export_job::{ExistingDest, ExportFailure, ExportJob, StartExportError};
use crate::export_request::PreparedExport;
use crate::files_in_use::{FilesInUse, SourceFileHold};
use crate::generated_intake::{AcceptedSource, GeneratedIntake, Placed, PlacedSource};
use crate::history::{History, VersionId};
use crate::job::{JobDefinition, JobHost, JobId, JobKind, JobStatus, handle_done};
use crate::karaoke_analysis_job::{KaraokeAnalysisJob, KaraokeAnalysisRun, KaraokeAnalyzer};
use crate::load_job::{CheckedPlace, LoadJob};
use crate::logging;
use crate::model_download_job::ModelDownloadResult;
use crate::model_transport::ModelTransport;
use crate::note_edit::without_quantizes;
use crate::onset_plan::{OnsetPlan, plan_onset};
use crate::original_group::started_song;
use crate::peaks::WaveformPeaks;
use crate::pitch_correction::PitchStrength;
use crate::pitch_mark_job::PitchMarkJob;
use crate::pitch_mark_store::PitchMarkStore;
use crate::playback::{Notice, Playback, ResamplerPolicy, is_valid_loop_range};
use crate::process_separator::ProcessSeparator;
use crate::project_session::{
    OpenJob, OpenRequest, OpenedBundle, ProjectOpenFailure, SaveJob, SaveOutcome,
    generated_sources, referenced_source_hashes, run_save, same_folder,
};
use crate::recent_projects::{
    RecentOp, RecentProjects, RecentProjectsWriter, RecentWriteResult, read_recent_projects,
};
use crate::recovery::LeftoverSession;
use crate::registry::{MissingKind, SourceRegistry};
use crate::relink::RelinkJob;
use crate::segment_planner::RenderStores;
use crate::separation_job::{HeldSeparation, SeparationFailure, SeparationOrder};
use crate::separation_models::SeparationState;
use crate::settings_store::{RealSettingsFs, SettingsFs};
use crate::song_alignment_store::SongAlignmentStore;
use crate::source_cleanup::{CleanupThread, SourceCleanup};
use crate::source_holds::{RegisteredPlaces, SourceHold, SourceHolds};
use crate::split_merge_plan::{MergeDecision, plan_merge, plan_split};
use crate::tempo_edit::grid_of;
use crate::timing_plan::{TimingEdit, TimingPlan, plan_timing};
use crate::timing_record::has_timing_off_the_lines;
use crate::vocal_alignment::{
    AlignmentReport, AlignmentStart, KaraokeState, ReportOutcome, VocalPosition, VocalState,
    alignment_input, difference, may_start, may_wait, offset_seconds, outcome_of, positions_of,
};
use crate::vocal_alignment_job::{AlignOutput, VocalAligner, VocalAlignmentJob};
use crate::vocal_alignment_store::VocalAlignmentStore;
use crate::vocal_separator::VocalSeparator;
use crate::winhttp_transport::WinHttpTransport;
use crate::worker_pool::WorkerPool;

/// `poll` が UI スレッドに返す出来事。
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// トラックの追加を適用した (読み込みの完了と、`apply` の `Command::AddTrack`。 保留した追加は commit の後)。
    TrackAdded(TrackId),
    /// 読み込みが失敗した (キャンセルは含まない)。
    LoadFailed(LoadError),
    /// 出力デバイスが 1 つもなく、ストリームを開けない。
    NoOutputDevice,
    /// デバイス `name` で、ストリームを開けない、または開いていたストリームがエラーになった。
    OutputUnusable { name: String },
    /// `path` (プロジェクトのフォルダ) への保存が成功した。
    ProjectSaved { path: PathBuf },
    /// `path` (プロジェクトのフォルダ) への保存が失敗した。 前回保存した内容は変わっていない。
    ProjectSaveFailed { path: PathBuf, error: SaveError },
    /// 成功した保存で、中に置く音源 `source` のファイルをプロジェクトに入れられなかった。 `ProjectSaved` の直後に、
    /// 音源ごとに 1 つ出す。 `document` はその音源を使う版で、今の版が使っていれば今の版、なければ編集履歴の中で
    /// 最も後ろの版 (保存の最中の編集で編集履歴からなくなっていれば、保存を始めた時点の版)。
    ProjectSourceNotSaved {
        source: SourceHash,
        document: Arc<Document>,
    },
    /// 保存先 `path` に別のプロジェクトがある。 何も書いていない。 UI が確認し、「上書きする」なら
    /// `save_project` を `confirm_overwrite: true` でもう一度呼ぶ。
    ProjectOverwriteConfirmNeeded { path: PathBuf },
    /// 開くジョブが完了し、ドキュメントなどを差し替えた。 `view` は開いたプロジェクトの表示設定
    /// (範囲の端に切り詰めた後の値)。
    ProjectOpened { path: PathBuf, view: ViewSettings },
    /// プロジェクトを開けなかった。 ドキュメントは変わっていない。
    ProjectOpenFailed {
        path: PathBuf,
        failure: ProjectOpenFailure,
    },
    /// 編集履歴を読み込めなかったため、編集履歴なしで開いた (`ProjectOpened` の直後に出る)。
    ProjectOpenedWithoutHistory,
    /// 復旧の開くジョブが完了し、ドキュメントなどを差し替えた。 `project_path` は元のプロジェクトのパス
    /// (一度も保存していなければ `None`)。 `view` は復旧した表示設定 (範囲の端に切り詰めた後の値)。
    ProjectRecovered {
        project_path: Option<PathBuf>,
        view: ViewSettings,
    },
    /// 再リンクが完了した (ソース `hash` のパスを `path` に変え、参照切れでなくなった)。
    RelinkCompleted { hash: SourceHash, path: PathBuf },
    /// 選んだファイル `path` の内容のハッシュがソース `hash` と違うため、再リンクしなかった。
    RelinkHashMismatch { hash: SourceHash, path: PathBuf },
    /// 選んだファイル `path` を読めない (I/O エラー) か、サンプルを用意できないため、再リンクしなかった。
    RelinkUnreadable { hash: SourceHash, path: PathBuf },
    /// 役割が `role` のトラック `track_name` (ジョブを始めた時点の名前) の音符の解析に失敗した。 原因は `failure`
    /// (PCM を読めない、サンプルレートが範囲の外、本体の panic・スレッドを作れない・ワーカープールがないなどの内部の失敗)。
    /// ドキュメントは変わっていない。 キャンセルでは出ない。
    AnalysisFailed {
        role: TrackRole,
        track_name: String,
        failure: AnalysisFailure,
    },
    /// カラオケ `track_name` (ジョブを始めた時点の名前) のテンポとキーの判定に失敗した。 原因は `failure`。
    /// ドキュメントは変わっていない。 キャンセルと、判定できないときは出ない。
    KaraokeAnalysisFailed {
        track_name: String,
        failure: AnalysisFailure,
    },
    /// ユーザーが始めた、ボーカル `track_name` (ジョブを始めた時点の名前) の歌い出しの探索が失敗した。 原因は
    /// `failure` (サンプルレートはカラオケのもの)。 ドキュメントと試した結果は変わっていない。 自動で始めた探索の
    /// 失敗は、出来事にせず結果の行 (`ReportOutcome::Failed`) にする。 キャンセルでは出ない。
    VocalAlignmentFailed {
        track_name: String,
        failure: AnalysisFailure,
    },
    /// 書き出し先 `path` への書き出しが終わった。 `attenuation_tenths_db` は、音が上限を超えるので下げた量
    /// (0.1 dB 単位)。 下げなければ `None`。
    ExportCompleted {
        path: PathBuf,
        attenuation_tenths_db: Option<u32>,
    },
    /// 書き出し先 `path` への書き出しが失敗した。 書き出し先のファイルは変わっていない。 キャンセルでは出ない。
    ExportFailed {
        path: PathBuf,
        failure: ExportFailure,
    },
    /// 書き出し先 `path` にファイルがあるか、あるかを調べられないので、書き出さなかった。 UI が
    /// `take_returned_export` で内容を受け取り、上書きを確認して、「上書きする」なら `start_export` を
    /// `ExistingDest::Overwrite` で呼ぶ。
    ExportOverwriteConfirmNeeded { path: PathBuf },
    /// GPU の調べが終わった。 結果は `Session::gpu_state`。
    GpuProbeFinished,
    /// 分離モデル `model` のダウンロードが終わった。
    ModelDownloadFinished {
        model: &'static SeparationModel,
        result: ModelDownloadResult,
    },
    /// 分離モデル `model` が、使う直前の検証に落ちた。 `removed` はファイルを消せたか。
    SeparationModelBroken {
        model: &'static SeparationModel,
        removed: bool,
    },
    /// オリジナル音源 `track_name` (分離を始めた時点の名前) の分離が失敗した。 キャンセルでは出ない。
    SeparationFailed {
        track_name: String,
        failure: SeparationFailure,
    },
}

/// ジョブごとに、テストが止まる偽の処理を差し込む口。 ジョブの開始時に `start_load` を呼んだスレッドで呼ばれ、
/// 返した受け手がジョブの進捗の通知のたびに呼ばれる。
pub type ObserverHook = Arc<dyn Fn(JobId) -> Arc<dyn LoadObserver> + Send + Sync>;

/// セッションの設定。
pub struct SessionConfig {
    pub cache_dir: PathBuf,
    pub fs: Arc<dyn FileOps>,
    pub decoder: Arc<dyn Decoder>,
    pub observer_hook: Option<ObserverHook>,
    /// オーディオ出力 (既定は cpal の WASAPI)。 テストは偽のデバイスを与える。
    pub output: Arc<dyn AudioOutput>,
    /// 設定フォルダ (既定は `%LOCALAPPDATA%\Utattemix\`)。 `settings.json` を置く。
    pub settings_dir: PathBuf,
    /// 設定フォルダのファイル操作 (テストは偽の操作を与える)。
    pub settings_fs: Arc<dyn SettingsFs>,
    /// キャッシュの掃除と使用量の測定が使うファイル操作 (既定は実ファイル)。 テストが偽の操作を与える。
    /// 読み込みの `fs` とは別なので、読み込みの偽の操作に掃除の呼び出しは届かない。
    pub cache_cleanup_fs: Arc<dyn FileOps>,
    pub engine_config: EngineConfig,
    /// プロジェクトのスキーマバージョンの移行関数の列 (既定は空。 現在の版は 1)。 テストが与える。
    pub migrations: Migrations,
    /// 読み込み・プロジェクトを開く・再リンク・分離の結果の反映の後に、解析結果を持てる役割 (`TrackRole::holds_analysis`) の
    /// トラックを自動で解析するか。 カラオケの読み込みでのテンポとキーの自動の判定と、歌い出しの自動の探索にも
    /// 効く。 既定は `true`。
    pub auto_analyze: bool,
    /// 解析に使う F0 推定器 (既定の `None` は `Pyin`)。 テストが止められる推定器を差し込む。
    pub analysis_estimator: Option<Arc<dyn F0Estimator + Send + Sync>>,
    /// カラオケのテンポとキーの判定の計算 (既定の `None` は `analyze_tempo` の後に `analyze_key`)。 テストが、止める・
    /// 決めた結果を返す実装を差し込む。
    pub karaoke_analyzer: Option<Arc<dyn KaraokeAnalyzer + Send + Sync>>,
    /// 歌い出しの探索の計算 (既定の `None` は本物の計算)。 テストが、止める・決めた結果を返す実装を差し込む。
    pub vocal_aligner: Option<Arc<dyn VocalAligner + Send + Sync>>,
    /// GPU の調べと分離の口 (既定は、アプリの隣の `vox-separator.exe`)。 テストは偽物を与える。
    pub vocal_separator: Arc<dyn VocalSeparator>,
    /// 分離のモデルの一覧 (既定は `SEPARATION_MODELS`。 空にしない)。 テストは小さなモデルを与える。
    pub separation_models: &'static [SeparationModel],
    /// 分離のモデルを置くフォルダ (既定は `%LOCALAPPDATA%\Utattemix\models`)。
    pub models_dir: PathBuf,
    /// 分離のモデルのファイル操作 (テストは偽の操作を与える)。
    pub models_fs: Arc<dyn FileOps>,
    /// 分離のモデルを受け取る通信 (既定は WinHTTP)。 テストは通信しない偽物を与える。
    pub model_transport: Arc<dyn ModelTransport>,
}

/// 既定の設定フォルダ `%LOCALAPPDATA%\Utattemix\`。 値がなければ一時フォルダの下にする。
pub fn default_settings_dir() -> PathBuf {
    app_data_base().join("Utattemix")
}

impl Default for SessionConfig {
    fn default() -> Self {
        SessionConfig {
            cache_dir: vox_io::default_cache_dir(),
            fs: Arc::new(RealFileOps),
            decoder: Arc::new(DefaultDecoder),
            observer_hook: None,
            output: Arc::new(CpalOutput::new()),
            settings_dir: default_settings_dir(),
            settings_fs: Arc::new(RealSettingsFs),
            cache_cleanup_fs: Arc::new(RealFileOps),
            engine_config: EngineConfig::default(),
            migrations: Migrations::default(),
            auto_analyze: true,
            analysis_estimator: None,
            karaoke_analyzer: None,
            vocal_aligner: None,
            vocal_separator: Arc::new(ProcessSeparator::beside_current_exe()),
            separation_models: SEPARATION_MODELS,
            models_dir: default_settings_dir().join("models"),
            models_fs: Arc::new(RealFileOps),
            model_transport: Arc::new(WinHttpTransport),
        }
    }
}

/// トランザクションの更新 `cmd` が変えた流れのリサンプラーの渡し方。 開始位置の補正 (ドラッグ) だけ、エンジンが持つ
/// リサンプラーの使い回しを指示する。 そのほかのコマンドの更新 (フェードのスライダーなど) は、今までどおり作って渡す。
fn resampler_policy(cmd: &Command) -> ResamplerPolicy {
    if matches!(cmd, Command::SetOffset { .. }) {
        ResamplerPolicy::ReuseOffsetDrag
    } else {
        ResamplerPolicy::Build
    }
}

/// 復旧の元のセッションのフォルダ `dir` を残すことを書く。
fn log_origin_kept(dir: &SessionDir) {
    if let Some(folder) = dir.folder() {
        tracing::warn!(path = %folder.display(), "original session kept");
    }
}

/// プロジェクトのパスを持たない (一度も保存していない) ときの、ジョブの行の名前。
const UNTITLED_NAME: &str = "無題";

/// 自動保存が移す対象の中に置く音源。 版が参照するもの。 復旧の強制の自動保存 (`origin` がある) は、版が参照して
/// いなくても、元のセッションのフォルダ `origin` の下から読んでいる、参照切れでないものを足す。 分離の結果がその
/// ファイルを「今あるもの」として使うことがあり、元のセッションと一緒に消えてはならないため。
fn autosave_sources(
    history: &History,
    registry: &SourceRegistry,
    origin: Option<&Path>,
) -> Vec<SourceFile> {
    let mut sources = generated_sources(history.versions(), registry);
    let Some(origin) = origin else {
        return sources;
    };
    for source in registry.all_sources() {
        if source.generated.is_some()
            && registry.missing(&source.hash).is_none()
            && is_under(&source.path, origin)
            && !sources.iter().any(|listed| listed.hash == source.hash)
        {
            sources.push(SourceFile {
                hash: source.hash,
                path: source.path,
            });
        }
    }
    sources
}

/// 自動保存を始めた時点の写し (最後に commit した版、編集履歴、編集履歴が参照する解析結果、登録簿のパス、表示設定)。
#[allow(clippy::too_many_arguments)]
fn autosave_snapshot(
    history: &History,
    registry: &SourceRegistry,
    analysis: &AnalysisStore,
    pitch_marks: &PitchMarkStore,
    vocal_alignments: &VocalAlignmentStore,
    song_alignments: &SongAlignmentStore,
    view: ViewSettings,
    project_path: Option<&Path>,
    relink_count: u64,
    saved_at: i64,
    schema_version: u32,
    source_fs: &Arc<dyn FileOps>,
    origin: Option<&Path>,
) -> AutosaveSnapshot {
    AutosaveSnapshot {
        version: history.current_id(),
        relink_count,
        versions: history.versions().to_vec(),
        position: history.position(),
        analysis: analysis.referenced_by(history.versions()),
        pitch_marks: pitch_marks.referenced_by(history.versions()),
        vocal_alignments: vocal_alignments.referenced_by(history.versions()),
        song_alignments: song_alignments.referenced_by(history.versions(), registry),
        registry_sources: registry.all_sources(),
        sources: autosave_sources(history, registry, origin),
        source_fs: Arc::clone(source_fs),
        origin: origin.map(Path::to_path_buf),
        view,
        project_path: project_path
            .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())),
        base_dir: std::env::current_dir().unwrap_or_default(),
        saved_at,
        schema_version,
    }
}

/// ジョブの識別子の採番。 アプリの実行中で一意にする (一時ファイル名に使うため、セッションをまたいで重ならない)。
static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);

/// 解析のジョブを始めるときに、最後に commit した版とソースの登録簿から読む入力。
struct AnalysisTarget {
    name: String,
    source: vox_model::Source,
    pcm: Arc<vox_io::PcmMap>,
}

/// 進行中のトランザクション。 `base` は始めたときの版 (履歴の現在の版と同じ)、`draft` は表示と再生に使う仮の版。
struct Transaction {
    base: Arc<Document>,
    draft: Arc<Document>,
}

/// 編集セッション。 UI スレッドから使う。
///
/// ドキュメントは不変の値で、`apply` が新しい版を作って履歴に積む。 ソースの登録簿はドキュメントの版に入れない。
/// 読み込みのジョブはワーカースレッドで動き、終わると結果をチャンネルで送る。 `poll` が終わった順に受け取って反映する。
pub struct Session {
    pub(crate) config: SessionConfig,
    pub(crate) playback: Playback,
    /// 編集履歴。 現在の版が、最後に commit した版 (`committed_document`)。
    history: History,
    /// 履歴に版を積むとき、同じ中身のフレーズをまとめるか。 既定は真。 履歴を作り直すたびに `history` へ伝える。
    /// テストが偽にすると、まとめない場合と値・再生・保存を比べられる (`set_phrase_sharing_for_test`)。
    phrase_sharing: bool,
    /// 進行中のトランザクション (ドラッグ)。
    transaction: Option<Transaction>,
    /// トランザクションの最中に受けたコマンドと、最中に完了した読み込みのトラックの追加 (受けた順)。
    /// commit の後に適用する。 破棄では捨てる。
    pending_commands: Vec<Command>,
    /// 保留していた追加を適用した結果の出来事。 次の `poll` が返す。
    pub(crate) deferred_events: Vec<SessionEvent>,
    pub(crate) separation: SeparationState,
    /// 分離のプロセスを同時に 1 つにする順番の錠。
    pub(crate) separation_order: Arc<SeparationOrder>,
    /// トランザクションの最中に終わった分離の結果。 commit で、保留したコマンドを適用した後に反映する。
    /// 破棄と差し替えでは捨てる。
    pub(crate) held_separation: Option<HeldSeparation>,
    registry: SourceRegistry,
    /// 登録簿の写し。 ワーカーが読む。 `publish_source_places` だけが入れ替える。
    places: RegisteredPlaces,
    /// 掃除から守る音源と分離の一時ファイル。 ワーカーと共有する。
    holds: SourceHolds,
    /// 保存先の `sources\` の掃除。
    project_cleanup: CleanupThread<SavedProject>,
    /// 自分のセッションの `sources\` の掃除。
    session_cleanup: CleanupThread<()>,
    /// 掃除を始めた後に参照の増えた音源の印。 掃除がどちらも動いていなくなるまで持つ。
    cleanup_holds: Vec<SourceHold>,
    /// 使用中の音源のファイルの一覧。 ジョブと共有する。
    files_in_use: FilesInUse,
    /// 今のプロジェクトで、読み込みと再リンクに成功したファイルの場所。 登録簿は、同じ中身なら最初の場所だけを
    /// 残すので、使用中の音源を調べるために別に持つ。 `install` で空にする。
    loaded_paths: Vec<PathBuf>,
    /// 解析のフレームの値、ピッチマーク、時間マップの保持の場所 (再生の計画の入力)。
    render_stores: RenderStores,
    /// 移調量の推定値の使い回し。 ドキュメントの版の外にあり、保存しない。 読むだけの呼び出し (`effective_transpose`)
    /// が書き換える。
    transpose_memo: RefCell<TransposeMemo>,
    /// 歌い出しを試した結果の保持の場所。 ドキュメントの版の外にあり、Undo/Redo で変わらない。 持っても版・
    /// 「未保存の変更あり」・自動保存の契機は変わらない。 `install` が差し替え、歌ってみたボーカルの追加が
    /// 同じ識別子の結果を消す。
    vocal_alignments: VocalAlignmentStore,
    /// 曲の位置合わせを試した結果の保持の場所。 `vocal_alignments` と同じ扱いで、`install` が差し替え、その曲が始まる
    /// トラックの追加が前の結果を消す。
    song_alignments: SongAlignmentStore,
    /// ステータス表示の、歌い出しの探索の結果の行 (トラックごとに 1 つ、出た順)。 ユーザーがドキュメントを変える操作
    /// (元に戻す・やり直すを含む) と差し替えで空にし、読み込み・解析・判定・探索の反映では消さない。
    alignment_reports: Vec<AlignmentReport>,
    /// トランザクションの最中に終わった歌い出しの探索。 commit で、保留したコマンドを適用した後に反映する。
    /// 破棄と差し替えでは捨てる。
    held_alignments: Vec<(AlignmentStart, AlignOutput)>,
    /// 歌い出しの探索を、条件が揃うまで待っているボーカル (トラックと音源の組)。 版の外にあり、保存しない。 加えるのは
    /// 歌ってみたボーカルの追加とカラオケの読み込みだけで、外すのは `settle_waiting`、探索の開始、差し替え、終了の処理
    /// (`cancel_all_and_wait`)。
    waiting_alignments: HashSet<(TrackId, SourceHash)>,
    /// カラオケの読み込みで始めた判定が、トランザクションの最中に終わったときの、そのカラオケの組。 commit で反映の
    /// 後に、手の印の行を出す。
    held_kept_manual: Option<(TrackId, SourceHash)>,
    /// ピッチマークだけを求めるジョブが失敗した組。 `install` で空にし、`source_relinked` でその音源の組を除く。
    /// ここにある組は、自動では求め直さない。
    pitch_marks_failed: HashSet<(SourceHash, AnalysisHash)>,
    /// この起動で最後まで動いたカラオケの判定の結果 (トラックと音源の組ごと)。 その組の判定を始めたときに除き、
    /// `install` で空にする。
    karaoke_runs: HashMap<(TrackId, SourceHash), KaraokeAnalysisRun>,
    /// 実行中のジョブ (始めた順) と、結果を受け取る 1 本のチャンネル。 終わったジョブは `poll` が結果を
    /// 受け取るときに外す。
    pub(crate) host: JobHost,
    /// ワーカープール。 最初に要るとき (最初の解析のジョブ) に作る。 レンダリングと共有する。
    pool: Arc<WorkerPool>,
    /// 解析のジョブのピッチマークの段の始めに呼ぶ処理 (テストが、その時点で止めるために差し込む)。
    #[cfg(test)]
    pitch_mark_stage_hook: Option<crate::analyze_job::PitchMarkStageHook>,
    /// ピッチマークだけを求めるジョブの本体の始めに呼ぶ処理 (テストが、その時点で止める・panic させるために差し込む)。
    #[cfg(test)]
    pitch_mark_job_hook: Option<crate::pitch_mark_job::PitchMarkJobHook>,
    /// ピッチマークだけを求めるジョブに、PCM を読めない状態を差し込むか (テスト用)。
    #[cfg(test)]
    pitch_mark_pcm_unreadable: bool,
    /// 書き出しのジョブの段の区切りごとに呼ぶ処理 (テストが、その時点で止める・記録するために差し込む)。
    #[cfg(test)]
    export_step_hook: Option<crate::export_job::ExportStepHook>,
    /// 書き出しの問い合わせのうち、スレッドの作成を失敗させる種類 (テスト用)。
    #[cfg(test)]
    failing_export_query: Option<crate::place_query::QueryKind>,
    /// 書き出しの一時ファイルの削除を待つ上限の差し替え (テスト用)。
    #[cfg(test)]
    export_removal_wait: Option<std::time::Duration>,
    /// 上書きの確認が要ると分かって、アプリが受け取るのを待つ書き出しの内容。
    returned_export: Option<PreparedExport>,
    /// プロジェクトのパス。 一度も保存していない (開いてもいない) なら `None` (無題)。
    project_path: Option<PathBuf>,
    /// 最後に保存した (または開いた) ときの版の識別子。 現在の版の識別子と違えば未保存の変更あり。
    last_saved: VersionId,
    /// 実行中の保存 (同時に 1 つだけ)。
    saving: Option<Saving>,
    save_sender: Sender<SaveOutcome>,
    save_receiver: Receiver<SaveOutcome>,
    /// 開くジョブが完了したが、保存の最中、保存先の掃除の最中、差し替えの保留中のどれかのため、
    /// まだ差し替えていない中身。
    pending_replacement: Option<PendingReplacement>,
    /// 読み直しに替えて、止まる途中の開くジョブ。 ステータス表示の行に出さず、開いている途中にも数えない。
    /// 結果を受け取ったら外す。
    superseded_opens: Vec<JobId>,
    /// 真の間 (`hold_replacement(true)`) は、差し替えを保留する。
    hold: bool,
    /// 編集履歴を読み込めなかったため、編集履歴なしで開いた状態か。
    history_lost: bool,
    /// 完了した再リンク (登録簿のパスの変更。 「音声を読み込む」による再リンクを含む) の回数。 差し替えでは戻さない。
    relink_count: u64,
    /// 最後に成功した保存を始めた時点 (開いた後・新規の後は差し替えた時点) の `relink_count`。
    /// 現在の値と違えば、その後に再リンクが完了しているので、未保存の変更あり。
    saved_relink_count: u64,
    /// 自動保存のセッション (f007)。 組み込んでいなければ自動保存しない。
    autosave: Option<AutosaveSession>,
    /// 自動保存が `project.json` に書く表示設定。 UI が変えるたびに `set_autosave_view` で知らせる。
    autosave_view: ViewSettings,
    /// 復旧の最中の状態 (開くジョブから、元のセッションのフォルダの扱いが決まるまで)。
    recovery: Option<Recovery>,
    /// 強制の自動保存が終わって消すことにした元のセッションのフォルダ。 保存の最中は、保存が元のセッションの音源を
    /// 読むことがあるので、ここに持って待つ。
    retired_origin: Option<SessionDir>,
    /// 復旧した後で「最後に保存した版」を持たない状態か。 この間は、どの版でも未保存の変更あり。 次にプロジェクトの
    /// 保存に成功したとき、または開くジョブ (復旧を除く) の完了か新規プロジェクトで差し替えたときに終わる。
    recovered_dirty: bool,
    /// 最近使ったプロジェクトの一覧 (新しい順)。 操作はすぐに当て、書き込みの結果は `poll` が取り込む。
    recent_projects: RecentProjects,
    /// `recent_projects.json` を書くワーカー。
    recent_writer: RecentProjectsWriter,
    /// 書き込みのワーカーに渡した操作のうち、結果をまだ受け取っていないものの数。
    recent_in_flight: usize,
    /// 使用中の `.pcm` の保護 (読み込みの `LoadEnv` と掃除が共有する)。
    pins: Arc<vox_io::PcmPins>,
    /// キャッシュの掃除と使用量の測定のスレッド。
    cache_cleaner: CacheCleaner,
    /// 自分のロック (キャッシュのフォルダの `instances\` のロックのファイル)。 取れなかったとき、外した後は `None`。
    /// 掃除のスレッドを止めた後に外すため、`cache_cleaner` より後ろに置く (フィールドは宣言の順に捨てる)。
    instance_lock: Option<vox_io::InstanceLock>,
}

/// 復旧の進み具合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecoveryPhase {
    /// 復旧の開くジョブの最中 (完了して、差し替えを保留している間を含む)。
    Opening,
    /// 開けた。 通常の自動保存の書き込みが終わるのを待って、強制の自動保存を始める。
    WaitingForForcedAutosave,
    /// 強制の自動保存の書き込みの最中。
    ForcedAutosaveInFlight,
}

/// 復旧の最中のセッション。 `dir` は元のセッションのフォルダと、開いたままの `session.lock`。
struct Recovery {
    job: JobId,
    leftover: LeftoverSession,
    dir: SessionDir,
    phase: RecoveryPhase,
    /// 元のセッションの音源を用意できなかったので、強制の自動保存が成功しても元のセッションのフォルダを残す。
    keep_original: bool,
}

/// 完了した開くジョブの中身と、そのジョブを始めた内容。
struct PendingReplacement {
    bundle: Box<OpenedBundle>,
    request: OpenRequest,
    /// 復旧の開くジョブの完了か。 そうなら、元のプロジェクトのパス (一度も保存していなければ `None`)。
    recovered: Option<Option<PathBuf>>,
}

/// ある時点の編集の状態の目印 (`Session::edit_state`)。 最後に commit した版の識別子と、完了した再リンクの回数。
/// 中身は読めず、2 つの時点が同じ状態かを比べるためだけに使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditState {
    version: VersionId,
    relink_count: u64,
}

/// 実行中の保存。 `version` は保存を始めた時点の版 (最後に commit した版) の識別子、`relink_count` はそのときの
/// 完了した再リンクの回数。
struct Saving {
    dir: PathBuf,
    version: VersionId,
    /// 保存を始めた時点の編集履歴の版。 写せなかった音源を使う版を、後の編集で編集履歴からなくなっても示すため。
    versions: Vec<Arc<Document>>,
    relink_count: u64,
    /// 保存先へ写す音源を掃除から守る印。 読む場所を替えた後に捨てる。
    _holds: Vec<SourceHold>,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// 保存の後のプロジェクトの側の掃除の依頼。
struct SavedProject {
    dir: PathBuf,
    /// 保存した版が参照する音源。
    referenced: Vec<SourceHash>,
}

impl Session {
    pub fn new(config: SessionConfig) -> Session {
        let (save_sender, save_receiver) = crossbeam_channel::unbounded();
        let pool = WorkerPool::new();
        let playback = Playback::new(&config, Arc::clone(&pool));
        let history = History::new(Arc::new(Document::new()));
        // 起動時のトラックのない最初の版は、「最後に保存した版」と同じに扱う (未保存の変更なし)
        let last_saved = history.current_id();
        let pins = Arc::new(vox_io::PcmPins::new());
        // 最初の掃除の依頼より前に、自分のロックを取って持ち続ける。 取れなくても、起動と掃除は続ける
        let instance_lock =
            match vox_io::InstanceLock::acquire(&config.cache_dir, std::time::SystemTime::now()) {
                Ok(lock) => Some(lock),
                Err(error) => {
                    tracing::warn!(error = %error, "instance lock not taken");
                    None
                }
            };
        let cache_cleaner = CacheCleaner::new(
            config.cache_dir.clone(),
            Arc::clone(&config.cache_cleanup_fs),
            Arc::clone(&pins),
            instance_lock.as_ref().map(|lock| lock.path().to_path_buf()),
        );
        // 一覧は起動時に 1 回だけ読む。 読めなくても (ファイルがない・壊れている) 空の一覧で続ける
        let recent_projects =
            read_recent_projects(&config.settings_dir, config.settings_fs.as_ref());
        let recent_writer = RecentProjectsWriter::new(
            config.settings_dir.clone(),
            Arc::clone(&config.settings_fs),
            recent_projects.clone(),
        );
        let mut session = Session {
            config,
            playback,
            history,
            phrase_sharing: true,
            transaction: None,
            pending_commands: Vec::new(),
            deferred_events: Vec::new(),
            separation: SeparationState::default(),
            separation_order: Arc::default(),
            held_separation: None,
            registry: SourceRegistry::new(),
            places: RegisteredPlaces::default(),
            holds: SourceHolds::default(),
            project_cleanup: CleanupThread::default(),
            session_cleanup: CleanupThread::default(),
            cleanup_holds: Vec::new(),
            files_in_use: FilesInUse::default(),
            loaded_paths: Vec::new(),
            render_stores: RenderStores::default(),
            transpose_memo: RefCell::default(),
            vocal_alignments: VocalAlignmentStore::default(),
            song_alignments: SongAlignmentStore::default(),
            alignment_reports: Vec::new(),
            held_alignments: Vec::new(),
            waiting_alignments: HashSet::new(),
            held_kept_manual: None,
            pitch_marks_failed: HashSet::new(),
            karaoke_runs: HashMap::new(),
            host: JobHost::new(),
            pool,
            #[cfg(test)]
            pitch_mark_stage_hook: None,
            #[cfg(test)]
            pitch_mark_job_hook: None,
            #[cfg(test)]
            pitch_mark_pcm_unreadable: false,
            #[cfg(test)]
            export_step_hook: None,
            #[cfg(test)]
            failing_export_query: None,
            #[cfg(test)]
            export_removal_wait: None,
            returned_export: None,
            project_path: None,
            last_saved,
            saving: None,
            save_sender,
            save_receiver,
            pending_replacement: None,
            superseded_opens: Vec::new(),
            hold: false,
            history_lost: false,
            relink_count: 0,
            saved_relink_count: 0,
            autosave: None,
            autosave_view: ViewSettings::default(),
            recovery: None,
            retired_origin: None,
            recovered_dirty: false,
            recent_projects,
            recent_writer,
            recent_in_flight: 0,
            pins,
            cache_cleaner,
            instance_lock,
        };
        // 起動時の掃除 (使用量の測定を兼ねる)
        session.request_cache_cleanup();
        session.refresh_separation_models();
        session
    }

    /// 表示と再生に使う版。 トランザクションの最中は仮の版。
    pub fn document(&self) -> &Arc<Document> {
        match &self.transaction {
            Some(transaction) => &transaction.draft,
            None => self.history.current(),
        }
    }

    /// 書き出す内容を、最後に確定した版から写し取る。 状態は変えない。 UI スレッドで呼び、レンダリングはしない。
    pub(crate) fn export_content(&self) -> Result<ExportContent, MissingExportSources> {
        ExportContent::capture(
            self.committed_document(),
            &self.registry,
            &self.render_stores.analysis,
            &self.render_stores.pitch_marks,
            &self.playback,
            Arc::clone(&self.pool),
        )
    }

    /// プロジェクトの長さ (秒)。 表示と再生に使う版 (`document`) の各トラックの終端の出力時刻
    /// (トラックのフレーム数 + 開始位置補正) ÷ トラックのサンプルレートの最大値。 最大値が 0 未満なら 0。
    /// トラックがなければ 0。
    pub fn project_seconds(&self) -> Seconds {
        self.document()
            .tracks()
            .iter()
            .filter_map(|track| {
                let source = self.registry.get(&track.source)?;
                // 64 bit 整数の和が桁あふれしないよう、`seconds_at_source` が 128 bit で足してから浮動小数点数にする
                Some(
                    TrackTimebase::new(source.sample_rate, track.offset)
                        .seconds_at_source(SourceFrame(source.frames.0)),
                )
            })
            .fold(Seconds(0.0), Seconds::max)
    }

    /// 最後に commit した版 (仮の版を含めない)。 保存・自動保存・未保存の変更の判定はこの版を対象にする。
    pub fn committed_document(&self) -> &Arc<Document> {
        self.history.current()
    }

    pub fn registry(&self) -> &SourceRegistry {
        &self.registry
    }

    /// 原曲とのキーの差 (移調量) の有効な値 (手の値、なければ推定値)。 どちらもなければ `None`。
    ///
    /// 最後に確定した版 (`committed_document`) から求めるので、ドラッグの途中では変わらない。 推定値は、推定に渡す
    /// 音符が変わるまで使い回すので、描画のたびに呼んでよい。
    pub fn effective_transpose(&self) -> Option<EffectiveTranspose> {
        self.transpose_memo
            .borrow_mut()
            .effective(self.committed_document(), &self.registry)
    }

    /// これまでに移調量を推定した回数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn transpose_estimations_for_test(&self) -> usize {
        self.transpose_memo.borrow().estimations()
    }

    /// これまでに移調量の推定の音符を集めた回数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn transpose_collections_for_test(&self) -> usize {
        self.transpose_memo.borrow().collections()
    }

    /// トラック `track` の歌い出しの結果の行を足す (テスト用)。
    #[cfg(test)]
    pub(crate) fn report_alignment_for_test(&mut self, track: TrackId, outcome: ReportOutcome) {
        self.report_alignment(track, outcome);
    }

    /// 保存の最中に読む場所が替わった状態を作る (テスト用)。
    #[cfg(test)]
    pub(crate) fn registry_mut_for_test(&mut self) -> &mut SourceRegistry {
        &mut self.registry
    }

    /// 最後に確定した版に、線とずれたトラックがあるか (`has_timing_off_the_lines`)。 ドラッグの途中の仮の版は見ない。
    /// 描画のたびには呼ばず、結果を版が変わるまで使い回す。
    pub fn timing_is_off_the_lines(&self) -> bool {
        has_timing_off_the_lines(self.committed_document(), &self.registry)
    }

    /// 今の版 (`document`) の小節と拍の格子。 テンポがないか、起点の秒が求められなければ `None`。
    pub fn grid(&self) -> Option<Grid> {
        grid_of(self.document(), &self.registry)
    }

    /// 今の版 (`document`。 トランザクションの間は仮の版) のトラック `track` の時間マップ。 トラック、解析結果、音源の登録の
    /// どれかがなければ `None`。 解析のフレームの値がなければ恒等の時間マップ。
    pub fn time_map(&self, track: TrackId) -> Option<Arc<TimeMap>> {
        let track = self
            .document()
            .tracks()
            .iter()
            .find(|candidate| candidate.id == track)?;
        self.time_map_of(track)
    }

    /// トラック `track` (どの版のものでも) の時間マップ。 解析結果か音源の登録がなければ `None`。
    fn time_map_of(&self, track: &Track) -> Option<Arc<TimeMap>> {
        let analysis = track.analysis.as_ref()?;
        let source = self.registry.get(&track.source)?;
        let frames = self.render_stores.analysis.get(&analysis.frames);
        Some(self.render_stores.time_maps.get(
            track.id,
            track.source,
            analysis,
            frames.as_deref(),
            source.frames,
            source.sample_rate,
        ))
    }

    /// 今の版 (`document`) の歌ってみたボーカルのトラック `track` の音符 `notes` を動かす計画を作る。 解析のフレームの
    /// 値がない、選んだ音符がない、知らない音符を含む、歌ってみたボーカルでない、音符が元音源時刻の順でないときは `None`。
    ///
    /// ドラッグでは、仮の版を作る前に 1 回だけ呼び、終わるまで同じ計画を使う。 仮の版を作った後に呼ぶと、仮の版が基準に
    /// なり、動かした量が二重に効く (`begin_transaction` の後でも、仮の版が基の版のままなら、基準は押した時点の版になる)。
    pub fn plan_timing(
        &self,
        track: TrackId,
        notes: &[NoteId],
        edit: TimingEdit,
    ) -> Option<TimingPlan> {
        self.with_plan_materials(track, |_, materials| {
            let (input, m0) = materials?;
            plan_timing(track, input, m0, notes, edit)
        })
    }

    /// 今の版の歌ってみたボーカルのトラック `track` の音符 `notes` を解析した値に戻すコマンド
    /// (`Command::ResetNotesToAnalysis`)。 解析結果のある歌ってみたボーカルでないときは `None`。 適用できるか
    /// (どれかの音符が変わるか) は、返したコマンドを試して確かめる。
    ///
    /// 選んでいない音符に書く自動の値は、`notes` の自動の値を消した版を収め直して求める (`settle_quantizes`)。
    /// トラックのどの音符にも自動の値がないか、解析のフレームの値か音源の登録がないときは、書く値はない。
    pub fn plan_reset_to_analysis(&self, track: TrackId, notes: &[NoteId]) -> Option<Command> {
        cover_vocal_analysis(self.document(), track)?;
        let quantizes = self.with_plan_materials(track, |analysis, materials| {
            let (input, _) = materials?;
            let selected = notes.iter().copied().collect();
            let phrases = without_quantizes(&analysis.phrases, &selected);
            Some(settle_quantizes(&TimeMapInput {
                phrases: &phrases,
                ..*input
            }))
        });
        Some(Command::ResetNotesToAnalysis {
            track,
            notes: notes.to_vec(),
            quantizes: quantizes.unwrap_or_default(),
        })
    }

    /// 今の版の歌ってみたボーカルのトラック `track` の音符 `note` を、元音源時刻 `at` で分けるコマンド。 音符の端の
    /// 聞こえる位置を保てないとき、分けられないとき、自動の値を持つか手で決めた音符があるのに解析のフレームの値がない
    /// ときは `None`。 自動の値があるトラックでは、コマンドは分けた 2 つの自動の値も持つ。
    pub fn plan_split(&self, track: TrackId, note: NoteId, at: SourceFrame) -> Option<Command> {
        self.with_plan_materials(track, |analysis, materials| {
            plan_split(track, analysis, materials, note, at)
        })
    }

    /// 今の版の歌ってみたボーカルのトラック `track` の音符 `notes` のうち、接して並ぶ列を 1 つずつにまとめる計画。
    /// まとめる列はあるが、後ろの手で決めた音符が値の位置から遠ざかるか、曲の終わりとの間が 0 フレームで、
    /// まとめた音符自身を書く位置に置けないため結合できないときは `MergeDecision::MovesHandPlacedNote`。
    /// まとめる列がないとき、自動の値で決まる端の聞こえる位置を保てないとき、自動の値を持つか手で決めた音符があるのに
    /// 解析のフレームの値がないときなど、ほかの原因でできないときは `None`。
    pub fn plan_merge(&self, track: TrackId, notes: &[NoteId]) -> Option<MergeDecision> {
        self.with_plan_materials(track, |analysis, materials| {
            plan_merge(track, analysis, materials, notes)
        })
    }

    /// 今の版の歌ってみたボーカルのトラック `track` の音符 `note` の始まりを動かす計画を作る。 解析のフレームの
    /// 値がない、知らない音符、解析結果のある歌ってみたボーカルでないときは `None`。 自動の値があるトラックでは、
    /// 計画のコマンドは触る音符の自動の値と、触らない音符のずれた自動の値の直しも持つ。
    ///
    /// ドラッグでは、仮の版を作る前に 1 回だけ呼び、終わるまで同じ計画を使う (`plan_timing` と同じ)。
    pub fn plan_onset(&self, track: TrackId, note: NoteId) -> Option<OnsetPlan> {
        self.with_plan_materials(track, |analysis, materials| {
            let (input, m0) = materials?;
            let frames = self.render_stores.analysis.get(&analysis.frames)?;
            plan_onset(track, analysis, frames, input, m0, note)
        })
    }

    /// 操作の計画の材料をそろえて `plan` に渡す。 `track` が解析結果のある歌ってみたボーカルで、音源が登録されて
    /// いなければ `None`。 2 つ目の引数は時間マップの材料と今の版の時間マップ (M0) で、解析のフレームの値が
    /// あるときだけ渡す。
    fn with_plan_materials<T>(
        &self,
        track: TrackId,
        plan: impl FnOnce(&VocalAnalysis, Option<(&TimeMapInput, &TimeMap)>) -> Option<T>,
    ) -> Option<T> {
        let document = self.document();
        let analysis = cover_vocal_analysis(document, track)?;
        let source = document
            .tracks()
            .iter()
            .find(|candidate| candidate.id == track)?
            .source;
        let source = self.registry.get(&source)?;
        let Some(frames) = self.render_stores.analysis.get(&analysis.frames) else {
            return plan(analysis, None);
        };
        let m0 = self.time_map(track)?;
        let params = TimeMapParams::default();
        let input = TimeMapInput {
            phrases: &analysis.phrases,
            frames: Some(&frames),
            source_len: source.frames,
            sample_rate: source.sample_rate,
            params: &params,
        };
        plan(analysis, Some((&input, &m0)))
    }

    /// 最後に確定した版の、全体の補正の計画 (音の高さの扱い `pitch` と、タイミングのかけ方 `timing`)。 版は変えず、
    /// 返したコマンドを `apply` すると 1 つの履歴になる。 トランザクションの最中と、補正するものがないときは `None`。
    pub fn plan_correction(
        &self,
        pitch: PitchStrength,
        timing: TimingSettings,
    ) -> Option<CorrectionPlan> {
        if self.transaction.is_some() {
            return None;
        }
        correction_plan::plan_correction(
            self.committed_document(),
            &self.registry,
            &self.render_stores.analysis,
            pitch,
            timing,
        )
    }

    /// 最後に確定した版の、選んだ音符の補正の計画 (`plan_correction` と同じ)。
    pub fn plan_correction_of_notes(
        &self,
        track: TrackId,
        notes: &BTreeSet<NoteId>,
        amount: f64,
        timing: TimingSettings,
    ) -> Option<CorrectionPlan> {
        if self.transaction.is_some() {
            return None;
        }
        correction_plan::plan_correction_of_notes(
            self.committed_document(),
            &self.registry,
            &self.render_stores.analysis,
            track,
            notes,
            amount,
            timing,
        )
    }

    /// 最後に確定した版の、全体の上書き (手で直した値を消して補正し直す) の計画。 版は変えず、返したコマンドを
    /// `apply` すると 1 つの履歴になる。 トランザクションの最中と、`plan_correction` が計画を作らないときは `None`。
    pub fn plan_overwrite(
        &self,
        pitch: PitchStrength,
        timing: TimingSettings,
    ) -> Option<OverwritePlan> {
        if self.transaction.is_some() {
            return None;
        }
        correction_plan::plan_overwrite(
            self.committed_document(),
            &self.registry,
            &self.render_stores.analysis,
            pitch,
            timing,
        )
    }

    /// 最後に確定した版の、選んだ音符の上書きの計画 (`plan_overwrite` と同じ)。 手の値を消すのは `notes` の音符だけ。
    pub fn plan_overwrite_of_notes(
        &self,
        track: TrackId,
        notes: &BTreeSet<NoteId>,
        amount: f64,
        timing: TimingSettings,
    ) -> Option<OverwritePlan> {
        if self.transaction.is_some() {
            return None;
        }
        correction_plan::plan_overwrite_of_notes(
            self.committed_document(),
            &self.registry,
            &self.render_stores.analysis,
            track,
            notes,
            amount,
            timing,
        )
    }

    /// 最後に確定した版の、選んだ音符の補正を消すコマンド。 トランザクションの最中は `None`。
    pub fn plan_clear_correction_of_notes(
        &self,
        track: TrackId,
        notes: &BTreeSet<NoteId>,
    ) -> Option<Command> {
        if self.transaction.is_some() {
            return None;
        }
        correction_plan::plan_clear_correction_of_notes(
            self.committed_document(),
            &self.registry,
            &self.render_stores.analysis,
            track,
            notes,
        )
    }

    /// 今の版 (`document`) で、選んだ音符の補正を消すと値が消えるか。 時間マップは解かないので、画面の有効の判定に
    /// 毎フレーム呼べる。 消える値の決まりは `plan_clear_correction_of_notes` と同じ。
    pub fn can_clear_correction_of_notes(&self, track: TrackId, notes: &BTreeSet<NoteId>) -> bool {
        correction_plan::can_clear_correction_of_notes(
            self.document(),
            &self.registry,
            track,
            notes,
        )
    }

    /// `hash` の解析のフレームの値。 保持していなければ `None`。
    pub fn analysis_frames(&self, hash: &AnalysisHash) -> Option<Arc<AnalysisFrames>> {
        self.render_stores.analysis.get(hash)
    }

    /// `frames` を保持の場所に加え、`encode_analysis_frames` のバイト列の `analysis_hash` を返す。
    /// 同じハッシュがすでにあれば加えずに同じハッシュを返す。
    pub fn insert_analysis_frames(&mut self, frames: AnalysisFrames) -> AnalysisHash {
        self.render_stores.analysis.insert(frames)
    }

    /// (`source`、`analysis`) のピッチマークと、そのファイルのハッシュ (`PitchMarksHash`)。 保持していなければ `None`。
    pub fn pitch_marks(
        &self,
        source: &SourceHash,
        analysis: &AnalysisHash,
    ) -> Option<(Arc<PitchMarks>, PitchMarksHash)> {
        self.render_stores.pitch_marks.get(source, analysis)
    }

    /// `marks` を保持の場所に加え、そのファイルのハッシュ (`encode_pitch_marks` のバイト列の `pitch_marks_hash`) を返す。
    /// 同じ組 (音源のハッシュ、解析のフレームの値のハッシュ) がすでにあれば加えずに、あるもののハッシュを返す。
    /// ドキュメントの版ではないので、版は増えず、Undo の段も「未保存の変更あり」も変わらない。
    ///
    /// 再生には知らせない (待っているレンダリングは始まらない)。 再生に知らせるのは、ピッチマークだけを求めるジョブの
    /// 完了を反映する `complete_pitch_marks` で、そこが保持の場所に加えた後に再生の列を作り直す。
    pub fn insert_pitch_marks(&mut self, marks: PitchMarks) -> PitchMarksHash {
        self.render_stores.pitch_marks.insert(marks)
    }

    /// 歌い出しを試した結果を持つ。 同じ組 (トラック、音源) の結果は置き換える。 ドキュメントの版ではないので、
    /// 版は増えず、Undo の段も「未保存の変更あり」も変わらない。
    pub(crate) fn set_vocal_alignment(&mut self, result: VocalAlignment) {
        self.vocal_alignments.set(result);
    }

    /// 組 (`track`, `source`) の歌い出しを試した結果。
    pub(crate) fn stored_vocal_alignment(
        &self,
        track: TrackId,
        source: SourceHash,
    ) -> Option<&VocalAlignment> {
        self.vocal_alignments.get(track, source)
    }

    /// 曲の位置合わせを試した結果を持つ。 同じ曲の結果は置き換える。 版は増えず、「未保存の変更あり」も変わらない。
    pub fn set_song_alignment(&mut self, record: SongAlignmentRecord) {
        self.song_alignments.set(record);
    }

    /// 曲 `song` の位置合わせを試した結果。
    pub fn song_alignment(&self, song: &SourceHash) -> Option<&SongAlignmentRecord> {
        self.song_alignments.get(song)
    }

    /// コマンドを適用して、新しい版を履歴に積む。 ドキュメントが変わらなければ (拒んだ場合と、同じ値の設定)
    /// 版を変えず `false` を返す。 新しいコマンドを積むと、Redo の履歴は捨てる。
    ///
    /// トランザクションの最中は、コマンドを適用せずに保留して `false` を返す (戻り値は保留したことを示し、
    /// ドキュメントが変わらなかったことを意味しない)。 保留したコマンドは、読み込みの完了によるトラックの追加と
    /// 合わせて、受けた順に commit の後に適用する (履歴はドラッグの commit → 保留した順)。 破棄では捨てる。
    pub fn apply(&mut self, cmd: Command) -> bool {
        let changed = self.apply_or_hold(cmd);
        self.settle_waiting();
        changed
    }

    /// `apply` の本体。 待ちの確認はしない (ジョブの結果の反映は、`poll` がまとめて確かめる)。
    fn apply_or_hold(&mut self, cmd: Command) -> bool {
        if self.transaction.is_some() {
            self.pending_commands.push(cmd);
            return false;
        }
        self.apply_now(&cmd)
    }

    /// トランザクションの最中でないときに、コマンドを適用して履歴に積む。 版が変わったら再生に知らせる。
    ///
    /// トラックの追加は、読み込みの完了・保留した追加の適用・`apply` の直接の呼び出しのどれでも、同じに
    /// 再生へ知らせ、`TrackAdded` を次の `poll` が返す出来事に積む。 解析結果を持てる役割のトラックの追加を適用したとき、
    /// 自動で解析する設定 (`auto_analyze`) が有効なら、そのトラックの自動の解析 (`auto_analyze_tracks`) も始める。
    /// 新しく始めたら、編集履歴のどの版にも相手のない解析をキャンセルする (`cancel_unreachable_analyses`)。
    /// カラオケがない版にカラオケを加えたときは、同じ設定が有効なら、テンポとキーの判定 (`start_karaoke_analysis`) も始める。
    /// 同じ設定が有効なら、加えた歌ってみたボーカルと、判定を始めたときの歌ってみたボーカルのすべてを、歌い出しの
    /// 探索の待ちに入れる。 待ちの確認は呼び出し元がする。
    ///
    /// 分離の結果 (`ApplySeparation`) で加わったり音源が替わったりしたオリジナルボーカルの解析は、ここでは始めず、
    /// 反映する側 (`apply_separated`) が始める。
    pub(crate) fn apply_now(&mut self, cmd: &Command) -> bool {
        let old = Arc::clone(self.history.current());
        let Some(next) = cmd.apply_to(&old, &self.registry) else {
            return false;
        };
        self.history.push(Arc::new(next));
        self.cancel_unreachable_separation();
        if cmd.clears_alignment_reports() {
            self.alignment_reports.clear();
        }
        // 再生に知らせる版は、積んだ版 (同じ中身のフレーズをまとめた後の版)
        let new = Arc::clone(self.history.current());
        let inputs = self.render_stores.inputs();
        self.playback
            .document_changed(&old, &new, &self.registry, &inputs);
        if let Command::AddTrack { role, source, .. } = cmd {
            let added = old.next_track_id();
            self.deferred_events.push(SessionEvent::TrackAdded(added));
            // 曲が始まるトラックを加えたら、その曲の前の試した結果を消す (元に戻す・やり直すは、ここを通らない)
            if let Some(track) = new.tracks().iter().find(|track| track.id == added)
                && let Some(song) = started_song(&old, &self.registry, track)
            {
                self.song_alignments.remove(&song);
            }
            // 解析結果を持てる役割のトラックを加えたら、そのトラックを自動で解析する
            if role.holds_analysis() {
                // 追加を元に戻した後は同じ識別子が使われるので、前のトラックの試した結果を消す
                if *role == TrackRole::CoverVocal {
                    self.vocal_alignments.remove_track(added);
                }
                // 加えた版を積んだ後 (Redo の側が消えた後) なので、どの版にもないボーカルの解析がすべて対象になる。
                // 動いている解析を使うとき (始めないとき) は、キャンセルしない
                if self.auto_analyze_tracks(|track| track.id == added) {
                    self.cancel_unreachable_analyses();
                }
                // 解析を始めた後に待ちに入れる (待ち 3)
                if *role == TrackRole::CoverVocal && self.config.auto_analyze {
                    self.waiting_alignments.insert((added, *source));
                }
            }
            // カラオケがないところに加えたら、テンポとキーを自動で判定する。 始めた後に、ボーカルを待ちに入れる (待ち 4)
            if *role == TrackRole::Karaoke
                && old.used_karaoke().is_none()
                && self.config.auto_analyze
                && self.launch_karaoke_analysis(true).is_some()
            {
                let vocals = self.history.current().tracks().iter();
                self.waiting_alignments.extend(
                    vocals
                        .filter(|track| track.role == TrackRole::CoverVocal)
                        .map(|track| (track.id, track.source)),
                );
            }
        }
        true
    }

    // ---- Undo/Redo ----

    /// 1 つ前の版に戻す。 戻せなければ、トランザクションの最中は何もせず `false`。
    pub fn undo(&mut self) -> bool {
        self.move_in_history(History::undo)
    }

    /// 1 つ先の版に進める。 進められなければ、トランザクションの最中は何もせず `false`。
    pub fn redo(&mut self) -> bool {
        self.move_in_history(History::redo)
    }

    /// 履歴の現在の位置を `step` で動かし、版が変わったら再生に知らせる (トランザクションの最中は何もしない)。
    fn move_in_history(&mut self, step: fn(&mut History) -> bool) -> bool {
        if self.transaction.is_some() {
            return false;
        }
        let old = Arc::clone(self.history.current());
        if !step(&mut self.history) {
            return false;
        }
        self.alignment_reports.clear();
        let new = Arc::clone(self.history.current());
        let inputs = self.render_stores.inputs();
        self.playback
            .document_changed(&old, &new, &self.registry, &inputs);
        self.settle_waiting();
        true
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// 履歴の件数 (現在の版から Undo できる回数。 Redo の側を含めない)。
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    // ---- トランザクション (ドラッグ) ----

    /// 対象のトラックを限定せず、トラックの設定を連続して変えるトランザクションを始める。 すでに最中なら
    /// 始めずに `false`。
    pub fn begin_transaction(&mut self) -> bool {
        if self.transaction.is_some() {
            return false;
        }
        let base = Arc::clone(self.history.current());
        self.transaction = Some(Transaction {
            draft: Arc::clone(&base),
            base,
        });
        true
    }

    /// トランザクションの最中に、トラックの設定を変えるコマンド (どのトラックでも) を適用して仮の版を作る。
    /// 最中でないとき、AddTrack・RemoveTrack、および適用できないコマンド (ドキュメントにないトラックへの
    /// コマンドなど) は何もしない。
    pub fn update_transaction(&mut self, cmd: Command) {
        let Some(transaction) = &mut self.transaction else {
            return;
        };
        if cmd.setting_target().is_none() {
            return;
        }
        let policy = resampler_policy(&cmd);
        if let Some(next) = cmd.apply_to(&transaction.draft, &self.registry) {
            let old = std::mem::replace(&mut transaction.draft, Arc::new(next));
            let inputs = self.render_stores.inputs();
            self.playback.document_changed_with(
                &old,
                &transaction.draft,
                &self.registry,
                &inputs,
                policy,
            );
        }
    }

    /// トランザクションの最中に、コマンドを仮の版ではなく基の版 (始めたときの版) に適用して、仮の版を置き換える。
    /// 仮の版は、これまでの動きによらず、最後のコマンドと基の版だけで決まる。 再生には、前の仮の版から新しい仮の版への
    /// 変更を 1 回知らせる。
    ///
    /// スライダーや、音符の本体と右端の左右のドラッグ (`SetNoteTimings`) のように、1 回のドラッグの間、同じ種類の絶対値の
    /// コマンドを何度も当てる操作に使う。 `update_transaction` は
    /// 仮の版に重ねるため、途中の値が補正の保留の印 (`Note::pitch_correction_held`) を外すと、あとで手で直した状態に戻っても
    /// 印が戻らず、ドラッグの経路で結果が変わる。 手の印 (`Track::offset_by_hand`) も同じで、`update_transaction` に
    /// `SetOffset` を重ねると、開始位置を元の値に戻しても印が残る。
    ///
    /// コマンドが基の版を変えない (適用できない、または基の版と同じ値) ときは、仮の版を基の版に戻す
    /// (`revert_transaction_draft` と同じ)。 最中でないとき、AddTrack・RemoveTrack は何もしない。
    pub fn update_transaction_from_base(&mut self, cmd: Command) {
        let Some(transaction) = &self.transaction else {
            return;
        };
        if cmd.setting_target().is_none() {
            return;
        }
        let next = match cmd.apply_to(&transaction.base, &self.registry) {
            Some(next) => Arc::new(next),
            None => Arc::clone(&transaction.base),
        };
        self.replace_transaction_draft(next, resampler_policy(&cmd));
    }

    /// トランザクションの仮の版を、始めたときの版 (基の版) に戻す。 トランザクションは続く。 仮の版が基の版と違うときだけ、
    /// 仮の版を基の版にして、再生に知らせる。 最中でないときは何もしない。
    ///
    /// ドラッグで動かした値が押した時点の値に戻ったとき、`update_transaction` では表せない状態 (手動値がないこと)
    /// まで含めて元に戻し、確定しても履歴を積まないようにするために使う。
    pub fn revert_transaction_draft(&mut self) {
        let Some(transaction) = &self.transaction else {
            return;
        };
        let base = Arc::clone(&transaction.base);
        self.replace_transaction_draft(base, ResamplerPolicy::Build);
    }

    /// 仮の版を `next` に置き換え、違っていれば前の仮の版から `next` への変更を再生に知らせる。 最中でないときは何もしない。
    fn replace_transaction_draft(&mut self, next: Arc<Document>, policy: ResamplerPolicy) {
        let Some(transaction) = &mut self.transaction else {
            return;
        };
        if Arc::ptr_eq(&transaction.draft, &next) || transaction.draft.same_content(&next) {
            return;
        }
        let old = std::mem::replace(&mut transaction.draft, next);
        let inputs = self.render_stores.inputs();
        self.playback.document_changed_with(
            &old,
            &transaction.draft,
            &self.registry,
            &inputs,
            policy,
        );
    }

    /// トランザクションを確定し、仮の版を 1 つの履歴として積む。 始めたときと同じ版なら積まず `false`。
    /// そのあと、保留していたコマンドを受けた順に適用し、保留していた歌い出しの探索の結果と分離の結果を反映して、
    /// 探索の待ちを確かめる。 最中でなければ何もせず `false`。
    ///
    /// 積む版は、同じ中身のフレーズをまとめた仮の版とは別の `Arc` になりうる。 ただし値は仮の版と
    /// ビット単位で同じなので、表示と再生に使う版の値は変わらず、確定そのものは再生に知らせない。
    /// 保留していたコマンドの適用が、それぞれ知らせる。
    pub fn commit_transaction(&mut self) -> bool {
        let Some(transaction) = self.transaction.take() else {
            return false;
        };
        let changed = !Arc::ptr_eq(&transaction.draft, &transaction.base)
            && !transaction.draft.same_content(&transaction.base);
        if changed {
            self.history.push(transaction.draft);
            self.cancel_unreachable_separation();
            self.alignment_reports.clear();
        }
        self.flush_pending_commands();
        if let Some(karaoke) = self.held_kept_manual.take() {
            self.report_kept_manual(karaoke);
        }
        self.flush_held_alignments();
        self.flush_held_separation();
        self.settle_waiting();
        changed
    }

    /// トランザクションを commit せずに捨てる。 ドキュメントの差し替え (f006・f007) 専用。
    /// 保留したトラックの追加とコマンドも、適用せずに捨てる。 まだ `poll` が返していない
    /// 追加の出来事も捨てる。
    ///
    /// 表示と再生に使う版は仮の版から履歴の現在の版に戻るため、変わっていれば再生に知らせる。
    pub fn discard_transaction(&mut self) {
        let transaction = self.transaction.take();
        self.pending_commands.clear();
        self.deferred_events.clear();
        self.held_alignments.clear();
        self.held_kept_manual = None;
        self.held_separation = None;
        if let Some(transaction) = transaction
            && !Arc::ptr_eq(&transaction.draft, self.history.current())
            && !transaction.draft.same_content(self.history.current())
        {
            let current = Arc::clone(self.history.current());
            let inputs = self.render_stores.inputs();
            self.playback
                .document_changed(&transaction.draft, &current, &self.registry, &inputs);
        }
    }

    pub fn in_transaction(&self) -> bool {
        self.transaction.is_some()
    }

    /// 保留していたコマンドを、受けた順に適用する。 履歴は 1 つずつ積む。
    fn flush_pending_commands(&mut self) {
        for cmd in std::mem::take(&mut self.pending_commands) {
            self.apply_now(&cmd);
        }
    }

    /// ドキュメントを `document` に、履歴を空にして差し替える (テスト用。 f006 の差し替えの代わり)。
    #[cfg(test)]
    pub(crate) fn reset_for_test(&mut self, document: Document) {
        self.transaction = None;
        self.pending_commands.clear();
        self.deferred_events.clear();
        self.held_alignments.clear();
        self.held_kept_manual = None;
        self.held_separation = None;
        self.waiting_alignments.clear();
        self.alignment_reports.clear();
        self.history = History::new(Arc::new(document));
        self.history.set_sharing(self.phrase_sharing);
        self.last_saved = self.history.current_id();
    }

    /// 新しい版 `document` を履歴に積む (テスト用。 コマンドでは作れない、解析結果の違う版を作る)。
    /// 再生には知らせない。 `reset_for_test` と同じく、保持の場所は変えない。
    /// 機能 `test-hooks` を有効にすると、別のクレートのテストからも呼べる (本番のビルドには入らない)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn push_version_for_test(&mut self, document: Document) {
        self.history.push(Arc::new(document));
    }

    /// 同じ中身のフレーズをまとめるかを切り替える (テスト用。 まとめない場合と比べるときに使う。 履歴を作り直しても保つ)。
    /// 機能 `test-hooks` を有効にすると、別のクレートのテストからも呼べる (本番のビルドには入らない)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_phrase_sharing_for_test(&mut self, enabled: bool) {
        self.phrase_sharing = enabled;
        self.history.set_sharing(enabled);
    }

    /// 確定のときに積む版のフレーズについて求めたハッシュの回数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn phrase_hashes_for_test(&self) -> usize {
        self.history.commit_hashes_for_test()
    }

    /// 使用中の音源のファイルの一覧 (テスト用)。
    #[cfg(test)]
    pub(crate) fn files_in_use(&self) -> &FilesInUse {
        &self.files_in_use
    }

    /// 読み込みを待つファイルを、書き出し先に選べないようにする印。 捨てると外れる。
    pub fn hold_source_file(&self, path: &Path) -> SourceFileHold {
        SourceFileHold {
            _reading: self.files_in_use.reading(path),
        }
    }

    /// 読み込みのジョブを始める。 ハッシュの計算、デコード、ピークの作成はワーカースレッドで動く。
    /// 完了すると、`poll` がトラックを加える。
    pub fn start_load(&mut self, role: TrackRole, path: PathBuf) -> JobId {
        let job = LoadJob::new(
            role,
            path,
            self.config.cache_dir.clone(),
            self.load_env(),
            self.places.clone(),
            &self.files_in_use,
        );
        self.start_job(job)
    }

    /// トラック `track` の解析のジョブを始める。 最後に commit した版にトラックがない、解析結果を持てる役割でない、
    /// ソースが参照切れ、そのトラックを相手とする解析のジョブが動いている (`analysis_running`) ときは、始めず
    /// `None`。 完了すると、`poll` が解析結果を 1 つの履歴として積む (トランザクションの最中なら commit の後)。
    /// 失敗すると `AnalysisFailed` を返し、キャンセルでは何も返さない。 解析済みのトラックも解析し直す (分離の結果で
    /// 自動で始まる解析と同じジョブ)。
    pub fn start_analysis(&mut self, track: TrackId) -> Option<JobId> {
        let id = self.launch_analysis(track);
        self.settle_waiting();
        id
    }

    /// `start_analysis` の本体。 待ちの確認はしない。 分離の結果の反映も使う (`analyze_separated_vocals`)。
    pub(crate) fn launch_analysis(&mut self, track: TrackId) -> Option<JobId> {
        if self.analysis_running(track) {
            return None;
        }
        let subject = self.analysis_subject(track)?;
        let target = self.analysis_target(track)?;
        let pool = self.pool.get();
        let job = AnalyzeJob::new(
            track,
            target.source.hash,
            subject.role,
            target.name,
            target.source.path,
            target.source.sample_rate,
            target.source.channels,
            Some(target.pcm),
            pool,
            self.config.analysis_estimator.clone(),
        );
        #[cfg(test)]
        let job = job.with_pitch_mark_stage_hook(self.pitch_mark_stage_hook.clone());
        Some(self.start_job(job))
    }

    // ---- カラオケのテンポとキーの判定 ----

    /// 使うカラオケ (最後に commit した版) の判定のジョブを始める。 使うカラオケがない、ソースが参照切れ、使うカラオケの
    /// 判定が動いている (キャンセルを要求したものは数えない) ときは、始めず `None`。 始めるときは、ほかのカラオケの判定を
    /// キャンセルし、このカラオケの最後まで動いた結果を忘れる。 完了すると、`poll` が結果を 1 つの履歴として積む
    /// (トランザクションの最中なら commit の後。 値が変わらなければ積まない)。 失敗すると `KaraokeAnalysisFailed` を返し、
    /// キャンセルでは何も返さない。
    pub fn start_karaoke_analysis(&mut self) -> Option<JobId> {
        let id = self.launch_karaoke_analysis(false);
        self.settle_waiting();
        id
    }

    /// `start_karaoke_analysis` の本体。 待ちの確認はしない。 `by_load` は、カラオケの読み込みで始めるか。
    fn launch_karaoke_analysis(&mut self, by_load: bool) -> Option<JobId> {
        let (track, target) = self.startable_karaoke()?;
        self.host
            .cancel_matching(|kind| kind == JobKind::AnalyzeKaraoke);
        self.karaoke_runs.remove(&(track, target.source.hash));
        let pool = self.pool.get();
        let job = KaraokeAnalysisJob::new(
            track,
            target.source.hash,
            target.name,
            target.source.path,
            target.source.sample_rate,
            target.source.channels,
            Some(target.pcm),
            pool,
            self.config.karaoke_analyzer.clone(),
        )
        .by_load(by_load);
        Some(self.start_job(job))
    }

    /// `start_karaoke_analysis` がジョブを始める条件を満たすか。
    pub fn can_start_karaoke_analysis(&self) -> bool {
        self.startable_karaoke().is_some()
    }

    /// 使うカラオケの判定の進捗 (0〜100)。 ステータス表示の行と同じ値。 動いていない (キャンセルを要求したジョブを含む)
    /// ときは `None`。
    pub fn karaoke_analysis_percent(&self) -> Option<u8> {
        let pair = self.used_karaoke_pair()?;
        self.host
            .active_percent_of::<KaraokeAnalysisJob>(|job| job.pair() == pair)
    }

    /// 使うカラオケの、この起動で最後まで動いた判定。 キャンセル・失敗・破棄は、最後まで動いたことに数えない。
    pub fn karaoke_analysis_run(&self) -> Option<KaraokeAnalysisRun> {
        let pair = self.used_karaoke_pair()?;
        self.karaoke_runs.get(&pair).copied()
    }

    /// 最後に commit した版の、使うカラオケのトラックと音源の組。
    fn used_karaoke_pair(&self) -> Option<(TrackId, SourceHash)> {
        self.history
            .current()
            .used_karaoke()
            .map(|track| (track.id, track.source))
    }

    /// 判定を始められる使うカラオケの識別子と入力。
    fn startable_karaoke(&self) -> Option<(TrackId, AnalysisTarget)> {
        let pair = self.used_karaoke_pair()?;
        if self
            .host
            .any_active_of::<KaraokeAnalysisJob>(|job| job.pair() == pair)
        {
            return None;
        }
        let karaoke = self.history.current().used_karaoke()?;
        Some((karaoke.id, self.target_of(karaoke)?))
    }

    /// 判定の完了を反映する: 最後に commit した版の使うカラオケが、ジョブを始めたときと同じ組でなければ捨てる。
    /// 同じなら、最後まで動いた結果を覚えてから、`ApplyKaraokeAnalysis` を適用する (トランザクションの最中は
    /// 保留して、commit の後に適用する)。 読み込みで始めた判定 (`by_load`) なら、反映の後に、手の印で動かさない
    /// ボーカルの結果の行を出す。
    pub(crate) fn complete_karaoke_analysis(
        &mut self,
        track: TrackId,
        source: SourceHash,
        tempo: TempoAnalysis,
        key: KeyAnalysis,
        by_load: bool,
    ) {
        if self.used_karaoke_pair() != Some((track, source)) {
            return;
        }
        let tempo = match tempo {
            TempoAnalysis::Detected(sections) => Some(sections),
            TempoAnalysis::Undetectable => None,
        };
        let key = match key {
            KeyAnalysis::Detected(candidates) => Some(candidates.map(|candidate| candidate.key)),
            KeyAnalysis::Undetectable => None,
        };
        let run = if tempo.is_some() || key.is_some() {
            KaraokeAnalysisRun::Detected
        } else {
            KaraokeAnalysisRun::Undetectable
        };
        self.karaoke_runs.insert((track, source), run);
        self.apply_or_hold(Command::ApplyKaraokeAnalysis {
            track,
            source,
            tempo,
            key,
        });
        if by_load {
            if self.transaction.is_some() {
                self.held_kept_manual = Some((track, source));
            } else {
                self.report_kept_manual((track, source));
            }
        }
    }

    /// 判定の失敗を反映する: 最後に commit した版にその組のカラオケがあるときだけ、`KaraokeAnalysisFailed` を知らせる。
    pub(crate) fn karaoke_analysis_failed(
        &mut self,
        track: TrackId,
        source: SourceHash,
        track_name: &str,
        failure: AnalysisFailure,
        events: &mut Vec<SessionEvent>,
    ) {
        let present = self
            .history
            .current()
            .tracks()
            .iter()
            .any(|candidate| candidate.id == track && candidate.source == source);
        if present {
            events.push(SessionEvent::KaraokeAnalysisFailed {
                track_name: track_name.to_string(),
                failure,
            });
        }
    }

    // ---- 歌い出しの自動補正 ----

    /// ユーザーが始める、トラック `track` の歌い出しの探索。 今の位置を中心に探し、手の印があっても動かす。
    /// `can_start_vocal_alignment` が偽なら、始めず `None`。 完了すると、`poll` が、始めたときと組と開始位置が同じ
    /// ときだけ結果を残し、30 ms 以上ずれていれば開始位置を 1 つの履歴として動かす (トランザクションの最中なら
    /// commit の後)。 失敗すると `VocalAlignmentFailed` を返し、キャンセルでは何も残さない。
    pub fn start_vocal_alignment(&mut self, track: TrackId) -> Option<JobId> {
        self.start_vocal_alignment_as(track, false)
    }

    /// `start_vocal_alignment` の本体。 `automatic` が真 (自動で始めた探索) なら、適用のときに手の印がないことも
    /// 確かめ、失敗は出来事ではなく結果の行にする。
    pub(crate) fn start_vocal_alignment_as(
        &mut self,
        track: TrackId,
        automatic: bool,
    ) -> Option<JobId> {
        let (vocal, karaoke) = self.startable_alignment(track)?;
        let analysis = vocal.analysis.as_ref()?;
        let map = self.time_map_of(&vocal)?;
        let sample_rate = self.registry.get(&vocal.source)?.sample_rate;
        let karaoke_source = self.registry.get(&karaoke.source)?.clone();
        let pcm = self.registry.pcm(&karaoke.source)?;
        let frames = self.render_stores.analysis.get(&analysis.frames);
        let input = alignment_input(
            &vocal,
            analysis,
            frames.as_deref(),
            &map,
            sample_rate,
            offset_seconds(karaoke.offset, karaoke_source.sample_rate),
        );
        let job = VocalAlignmentJob::new(
            AlignmentStart {
                track: vocal.id,
                source: vocal.source,
                track_name: vocal.name.clone(),
                offset: vocal.offset,
                karaoke: karaoke.id,
                karaoke_source: karaoke.source,
                karaoke_offset: karaoke.offset,
                automatic,
            },
            karaoke_source.path,
            karaoke_source.sample_rate,
            karaoke_source.channels,
            Some(pcm),
            input,
            self.pool.get(),
            self.config.vocal_aligner.clone(),
        );
        // 始めたら、誰が始めた探索でも待ちから外す
        self.waiting_alignments.remove(&(vocal.id, vocal.source));
        Some(self.start_job(job))
    }

    /// `start_vocal_alignment` がジョブを始める条件を満たすか。 使うカラオケがないか参照切れ、ボーカルが未解析、
    /// そのトラックの探索が動いている (終わって反映を待っているものを含む)、のどれかなら偽。 カラオケが未判定でも、
    /// ボーカルが参照切れでも始められる。
    pub fn can_start_vocal_alignment(&self, track: TrackId) -> bool {
        self.startable_alignment(track).is_some()
    }

    /// 探索を始められる、最後に commit した版のボーカルと使うカラオケのトラック。
    fn startable_alignment(&self, track: TrackId) -> Option<(Arc<Track>, Arc<Track>)> {
        if self.vocal_alignment_percent(track).is_some() {
            return None;
        }
        let document = self.history.current();
        let vocal = document.tracks().iter().find(|found| found.id == track)?;
        if vocal.role != TrackRole::CoverVocal || vocal.analysis.is_none() {
            return None;
        }
        let (karaoke, _) = self.used_karaoke_pair()?;
        let karaoke = document.tracks().iter().find(|found| found.id == karaoke)?;
        self.registry.pcm(&karaoke.source)?;
        Some((Arc::clone(vocal), Arc::clone(karaoke)))
    }

    /// トラック `track` の歌い出しの探索の進捗 (0〜100)。 ステータス表示の行と同じ値。 トランザクションの最中に
    /// 終わって反映を待っている間は 100。 動いていない (キャンセルを要求したジョブを含む) ときは `None`。
    pub fn vocal_alignment_percent(&self, track: TrackId) -> Option<u8> {
        let source = self
            .history
            .current()
            .tracks()
            .iter()
            .find(|found| found.id == track)?
            .source;
        let pair = (track, source);
        if self
            .held_alignments
            .iter()
            .any(|(start, _)| start.vocal_pair() == pair)
        {
            return Some(100);
        }
        self.host
            .active_percent_of::<VocalAlignmentJob>(|job| job.vocal_pair() == pair)
    }

    /// トラック `track` を今の使うカラオケで試した結果。 前のカラオケでの結果は返さない。
    pub fn vocal_alignment(&self, track: TrackId) -> Option<&VocalAlignment> {
        let document = self.document();
        let vocal = document.tracks().iter().find(|found| found.id == track)?;
        let karaoke = document.used_karaoke()?;
        self.stored_vocal_alignment(track, vocal.source)
            .filter(|result| {
                (result.karaoke, result.karaoke_source) == (karaoke.id, karaoke.source)
            })
    }

    /// ①-2 に並べる位置 (元の位置、最良、ほかの順)。 今の使うカラオケで試した結果がないか、合う位置がなかった
    /// 結果なら空。
    pub fn vocal_positions(&self, track: TrackId) -> Vec<VocalPosition> {
        let Some(result) = self.vocal_alignment(track) else {
            return Vec::new();
        };
        let document = self.document();
        let offset_of = |found: &Track| {
            let sample_rate = self.registry.get(&found.source)?.sample_rate;
            Some((offset_seconds(found.offset, sample_rate), sample_rate))
        };
        let vocal = document.tracks().iter().find(|found| found.id == track);
        let vocal = vocal.and_then(|found| offset_of(found));
        let karaoke = document.used_karaoke().and_then(|found| offset_of(found));
        let (Some((vocal_offset, sample_rate)), Some((karaoke_offset, _))) = (vocal, karaoke)
        else {
            return Vec::new();
        };
        positions_of(result, karaoke_offset, vocal_offset, sample_rate)
    }

    /// トラック `track` の歌い出しの探索が、条件が揃うのを待っているか。
    pub fn vocal_alignment_waiting(&self, track: TrackId) -> bool {
        self.waiting_alignments.iter().any(|&(id, _)| id == track)
    }

    /// 探索の待ちを確かめる。 待ちでいられないトラックを外してから、始められるトラックの探索を、トラックの並び順に
    /// 始める。 トランザクションの最中は何もしない。 状態が変わる操作の最後に呼ぶ。
    fn settle_waiting(&mut self) {
        if self.transaction.is_some() || self.waiting_alignments.is_empty() {
            return;
        }
        let karaoke = self.used_karaoke_state();
        let mut waiting = std::mem::take(&mut self.waiting_alignments);
        waiting.retain(|&pair| may_wait(self.vocal_state(pair), karaoke));
        let ready: Vec<TrackId> = self
            .history
            .current()
            .tracks()
            .iter()
            .filter(|track| {
                let pair = (track.id, track.source);
                waiting.contains(&pair)
                    && self
                        .vocal_state(pair)
                        .is_some_and(|vocal| may_start(vocal, karaoke))
            })
            .map(|track| track.id)
            .collect();
        self.waiting_alignments = waiting;
        for track in ready {
            self.start_vocal_alignment_as(track, true);
        }
    }

    /// 最後に commit した版の、組 (`track`, `source`) のボーカルの状態。 そのトラックがなければ `None`。
    fn vocal_state(&self, (track, source): (TrackId, SourceHash)) -> Option<VocalState> {
        let found = self
            .history
            .current()
            .tracks()
            .iter()
            .find(|found| found.id == track && found.source == source)?;
        Some(VocalState {
            offset_by_hand: found.offset_by_hand,
            tried: self.stored_vocal_alignment(track, source).is_some(),
            analyzed: found.analysis.is_some(),
            analyzing: self.analysis_running(track),
            searching: self.vocal_alignment_percent(track).is_some(),
        })
    }

    /// 最後に commit した版の使うカラオケの状態。 カラオケがなければ `None`。
    fn used_karaoke_state(&self) -> Option<KaraokeState> {
        let document = self.history.current();
        let karaoke = document.used_karaoke()?;
        Some(KaraokeState {
            readable: self.registry.pcm(&karaoke.source).is_some(),
            judged: document.analyzed_karaoke() == Some(karaoke.id),
            judging: self.karaoke_analysis_percent().is_some(),
            ran: self.karaoke_analysis_run().is_some(),
        })
    }

    /// カラオケ `karaoke` の読み込みで始めた判定が最後まで動いたときの結果の行: 手の印があり、試した結果のない、
    /// 解析済みの歌ってみたボーカルに、動かさなかったことを出す。 そのカラオケを使わなくなっていれば出さない。
    fn report_kept_manual(&mut self, karaoke: (TrackId, SourceHash)) {
        if self.used_karaoke_pair() != Some(karaoke) {
            return;
        }
        let kept: Vec<TrackId> = self
            .history
            .current()
            .tracks()
            .iter()
            .filter(|track| {
                track.role == TrackRole::CoverVocal
                    && track.offset_by_hand
                    && track.analysis.is_some()
                    && self
                        .stored_vocal_alignment(track.id, track.source)
                        .is_none()
            })
            .map(|track| track.id)
            .collect();
        for track in kept {
            self.report_alignment(track, ReportOutcome::KeptManual);
        }
    }

    /// ステータス表示の結果の行 (トラックごとに 1 つ、出た順)。
    pub fn alignment_reports(&self) -> &[AlignmentReport] {
        &self.alignment_reports
    }

    /// 探索の終わりを反映する。 トランザクションの最中は、commit の後まで保留する。
    pub(crate) fn complete_vocal_alignment(
        &mut self,
        start: AlignmentStart,
        output: AlignOutput,
        events: &mut Vec<SessionEvent>,
    ) {
        if self.transaction.is_some() {
            self.held_alignments.push((start, output));
            return;
        }
        self.apply_vocal_alignment(start, output, events);
    }

    /// 保留していた探索の終わりを、終わった順に反映する。 出来事は次の `poll` が返す。
    fn flush_held_alignments(&mut self) {
        for (start, output) in std::mem::take(&mut self.held_alignments) {
            let mut events = std::mem::take(&mut self.deferred_events);
            self.apply_vocal_alignment(start, output, &mut events);
            self.deferred_events = events;
        }
    }

    /// 最後に commit した版が、始めたときの条件を満たすときだけ、結果を残し、30 ms 以上ずれていれば開始位置を動かす。
    /// 条件を満たさなければ、何も動かさず、結果も残さない。 失敗は、ボーカルと使うカラオケが始めたときの組のまま
    /// のときだけ、ユーザーの探索なら `VocalAlignmentFailed`、自動の探索なら結果の行にする。
    fn apply_vocal_alignment(
        &mut self,
        start: AlignmentStart,
        output: AlignOutput,
        events: &mut Vec<SessionEvent>,
    ) {
        let search = match output {
            AlignOutput::Searched(search) => search,
            AlignOutput::Failed(failure) => {
                if start.pairs_remain(self.history.current()) {
                    if start.automatic {
                        self.report_alignment(start.track, ReportOutcome::Failed);
                    } else {
                        events.push(SessionEvent::VocalAlignmentFailed {
                            track_name: start.track_name,
                            failure,
                        });
                    }
                }
                return;
            }
            AlignOutput::Cancelled => return,
        };
        if !start.still_applies(self.history.current()) {
            return;
        }
        let (Some(vocal), Some(karaoke)) = (
            self.registry.get(&start.source),
            self.registry.get(&start.karaoke_source),
        ) else {
            return;
        };
        let (vocal_rate, karaoke_rate) = (vocal.sample_rate, karaoke.sample_rate);
        let karaoke_offset = offset_seconds(start.karaoke_offset, karaoke_rate);
        let original = Seconds(offset_seconds(start.offset, vocal_rate) - karaoke_offset);
        let outcome = outcome_of(original, &search);
        let report = match &outcome {
            AlignmentOutcome::NotFound => ReportOutcome::NotFound,
            AlignmentOutcome::Found { best, .. } => {
                let shift = difference(original, *best);
                if is_worth_moving(shift) {
                    let frames = (karaoke_offset + best.0) * f64::from(vocal_rate);
                    self.apply_now(&Command::AlignVocalOffset {
                        track: start.track,
                        source: start.source,
                        offset: FrameOffset(frames.round() as i64),
                    });
                    ReportOutcome::Moved { shift }
                } else {
                    ReportOutcome::InPlace
                }
            }
        };
        self.set_vocal_alignment(VocalAlignment {
            track: start.track,
            source: start.source,
            karaoke: start.karaoke,
            karaoke_source: start.karaoke_source,
            original,
            outcome,
        });
        self.report_alignment(start.track, report);
    }

    /// トラック `track` の結果の行を足す。 そのトラックの行があれば、置き換える。
    fn report_alignment(&mut self, track: TrackId, outcome: ReportOutcome) {
        let document = self.history.current();
        let Some(found) = document.tracks().iter().find(|found| found.id == track) else {
            return;
        };
        let report = AlignmentReport {
            track,
            track_name: found.name.clone(),
            outcome,
        };
        match self
            .alignment_reports
            .iter_mut()
            .find(|shown| shown.track == track)
        {
            Some(shown) => *shown = report,
            None => self.alignment_reports.push(report),
        }
    }

    /// 解析のジョブのピッチマークの段の始めに `hook` を呼ぶ (テスト用。 次の解析のジョブから効く)。
    #[cfg(test)]
    pub(crate) fn set_pitch_mark_stage_hook_for_test(
        &mut self,
        hook: Option<crate::analyze_job::PitchMarkStageHook>,
    ) {
        self.pitch_mark_stage_hook = hook;
    }

    /// 解析のジョブのうち、キャンセルを要求していないものの識別子 (始めた順。 テスト用)。
    #[cfg(test)]
    pub(crate) fn active_analyses_for_test(&self) -> Vec<JobId> {
        self.host.active_ids_of::<AnalyzeJob>()
    }

    /// 最後に commit した版の、トラック `track` の解析の相手。 トラックがないか、解析結果を持てない役割なら `None`。
    /// 解析のジョブの相手は、ジョブと相手が同じトラックだけとする。 追加を元に戻すと同じ識別子が別の音源や別の役割の
    /// トラックに使われるので、識別子だけでは照合しない。
    fn analysis_subject(&self, track: TrackId) -> Option<AnalysisSubject> {
        self.history
            .current()
            .tracks()
            .iter()
            .find(|found| found.id == track && found.role.holds_analysis())
            .map(|found| AnalysisSubject {
                track: found.id,
                source: found.source,
                role: found.role,
            })
    }

    /// 編集履歴のどの版 (Redo の側を含む) にも、相手が同じトラックがない解析のジョブをキャンセルする (待たない)。
    /// そのボーカルには戻る方法がなく、結果が使われることはない。 解析を新しく始めたとき (トラックの追加と、分離の結果の
    /// 反映) に呼ぶ。
    pub(crate) fn cancel_unreachable_analyses(&self) {
        let reachable: HashSet<AnalysisSubject> = self
            .history
            .versions()
            .iter()
            .flat_map(|version| version.tracks())
            .filter(|track| track.role.holds_analysis())
            .map(|track| AnalysisSubject {
                track: track.id,
                source: track.source,
                role: track.role,
            })
            .collect();
        self.host
            .cancel_of::<AnalyzeJob>(|job| !reachable.contains(&job.subject()));
    }

    /// トラック `track` を相手とする解析のジョブが動いているか。 相手は、最後に commit した版の解析結果を持てる役割の
    /// トラックで、ジョブと同じもの (`analysis_subject`)。 キャンセルを要求したジョブは、結果を受け取る前でも数えない。
    pub fn analysis_running(&self, track: TrackId) -> bool {
        let Some(subject) = self.analysis_subject(track) else {
            return false;
        };
        self.host
            .any_active_of::<AnalyzeJob>(|job| job.subject() == subject)
    }

    /// トラック `track` を相手とする解析のジョブ (`analysis_running` と同じ照合) の進捗 (0〜100)。 ステータス表示の行と
    /// 同じ値。 動いていない (キャンセルを要求したジョブを含む) ときは `None`。
    pub fn analysis_percent(&self, track: TrackId) -> Option<u8> {
        let subject = self.analysis_subject(track)?;
        self.host
            .active_percent_of::<AnalyzeJob>(|job| job.subject() == subject)
    }

    /// `start_analysis` がジョブを始める条件を満たすか。
    pub fn can_start_analysis(&self, track: TrackId) -> bool {
        !self.analysis_running(track) && self.analysis_target(track).is_some()
    }

    /// 最後に commit した版の、解析できるトラック (解析結果を持てる役割で、ソースのサンプルを読める) の入力。
    fn analysis_target(&self, track: TrackId) -> Option<AnalysisTarget> {
        let found = self
            .history
            .current()
            .tracks()
            .iter()
            .find(|candidate| candidate.id == track)?;
        if !found.role.holds_analysis() {
            return None;
        }
        self.target_of(found)
    }

    /// トラック `track` を解析・判定するジョブの入力。 ソースのサンプルを読めなければ (参照切れ) `None`。
    fn target_of(&self, track: &Track) -> Option<AnalysisTarget> {
        let pcm = self.registry.pcm(&track.source)?;
        let source = self.registry.get(&track.source)?.clone();
        Some(AnalysisTarget {
            name: track.name.clone(),
            source,
            pcm,
        })
    }

    /// 自動の解析: 設定が有効なら、最後に commit した版の、解析結果のない、解析結果を持てる役割のトラックのうち `wanted` を
    /// 満たすトラックごとに、解析のジョブを始める (参照切れのソースと、そのトラックを相手とする解析のジョブが動いている
    /// トラックは始めない)。 返り値は、1 つ以上の解析を始めたか。
    pub(crate) fn auto_analyze_tracks(&mut self, wanted: impl Fn(&Track) -> bool) -> bool {
        if !self.config.auto_analyze {
            return false;
        }
        let tracks: Vec<TrackId> = self
            .history
            .current()
            .tracks()
            .iter()
            .filter(|track| {
                track.role.holds_analysis() && track.analysis.is_none() && wanted(track)
            })
            .map(|track| track.id)
            .collect();
        let mut started = false;
        for track in tracks {
            // 動いているトラックと参照切れのソースのトラックは、`launch_analysis` が始めない
            started |= self.launch_analysis(track).is_some();
        }
        started
    }

    /// 解析の完了を反映する: 最後に commit した版にその相手 (同じ識別子、同じソース、同じ役割のトラック) がなければ
    /// 捨てる。 あれば、解析のフレームの値と、あればそのピッチマーク `marks` を保持の場所に加え (この順)、`ApplyAnalysis` を
    /// 適用する (トランザクションの最中は保留して、commit の後に適用する)。 ピッチマークはドキュメントの版ではない。
    /// `marks` が狭義に増えない列 (起きないはずの入力) のときは、ピッチマークだけを加えずに警告をログに書き、解析は
    /// 反映する (ピッチマークのない組は、あとで別の手順で求められる)。
    pub(crate) fn complete_analysis(
        &mut self,
        subject: AnalysisSubject,
        output: VocalAnalysisOutput,
        marks: Option<Vec<SourceFrame>>,
    ) {
        if self.analysis_subject(subject.track) != Some(subject) {
            return;
        }
        let VocalAnalysisOutput { frames, notes } = output;
        let sample_rate = frames.sample_rate();
        let frames = self.insert_analysis_frames(frames);
        if let Some(marks) = marks {
            match PitchMarks::new(
                subject.source,
                frames,
                sample_rate,
                PITCH_MARK_METHOD_VERSION,
                marks,
            ) {
                Some(marks) => {
                    self.insert_pitch_marks(marks);
                }
                None => tracing::warn!("pitch marks of the analysis are not strictly increasing"),
            }
        }
        self.apply_or_hold(Command::ApplyAnalysis {
            track: subject.track,
            source: subject.source,
            frames,
            notes,
        });
    }

    /// 解析の失敗を反映する: 最後に commit した版にその相手 (同じ識別子、同じソース、同じ役割のトラック) があるときだけ、
    /// `AnalysisFailed` を知らせる。
    pub(crate) fn analysis_failed(
        &mut self,
        subject: AnalysisSubject,
        track_name: &str,
        failure: AnalysisFailure,
        events: &mut Vec<SessionEvent>,
    ) {
        if self.analysis_subject(subject.track) == Some(subject) {
            events.push(SessionEvent::AnalysisFailed {
                role: subject.role,
                track_name: track_name.to_string(),
                failure,
            });
        }
    }

    /// ピッチマークだけを求めるジョブを、対象の組ごとに始める (設定 `auto_analyze` が有効なときだけ)。 対象は、編集履歴の
    /// どれかの版の歌ってみたボーカルのトラックが参照する (音源、解析のフレームの値) の組のうち、保持の場所にピッチマークがなく、音源の PCM を
    /// 読め (参照切れでなく)、解析のフレームの値を保持の場所に持ち、その組のジョブが動いておらず (キャンセルを要求した
    /// ものは数えない)、失敗した組 (`pitch_marks_failed`) でない組。 `only` が `Some` なら、その音源の組だけを対象にする
    /// (再リンクの完了)。
    fn start_missing_pitch_marks(&mut self, only: Option<SourceHash>) {
        if !self.config.auto_analyze {
            return;
        }
        let mut pairs: Vec<(SourceHash, AnalysisHash)> = Vec::new();
        for version in self.history.versions() {
            for track in version.tracks() {
                if track.role != TrackRole::CoverVocal
                    || only.is_some_and(|source| source != track.source)
                {
                    continue;
                }
                if let Some(analysis) = &track.analysis {
                    let pair = (track.source, analysis.frames);
                    if !pairs.contains(&pair) {
                        pairs.push(pair);
                    }
                }
            }
        }
        for pair in pairs {
            let (source, analysis) = pair;
            if self.render_stores.pitch_marks.contains(&source, &analysis)
                || self.pitch_marks_failed.contains(&pair)
                || self
                    .host
                    .any_active_of::<PitchMarkJob>(|job| job.pair() == pair)
            {
                continue;
            }
            let (Some(pcm), Some(info), Some(frames)) = (
                self.registry.pcm(&source),
                self.registry.get(&source).cloned(),
                self.render_stores.analysis.get(&analysis),
            ) else {
                continue;
            };
            let pcm = Some(pcm);
            #[cfg(test)]
            let pcm = pcm.filter(|_| !self.pitch_mark_pcm_unreadable);
            let pool = self.pool.get();
            let job = PitchMarkJob::new(
                source,
                analysis,
                info.path,
                info.sample_rate,
                info.channels,
                pcm,
                frames,
                pool,
            );
            #[cfg(test)]
            let job = job.with_hook(self.pitch_mark_job_hook.clone());
            self.start_job(job);
        }
    }

    /// ピッチマークだけを求めるジョブの完了を反映する: その組を今の編集履歴のどれかの版が参照するときだけ、保持の場所に
    /// 加える (ドキュメントの版・Undo・「未保存の変更あり」は変えない)。
    pub(crate) fn complete_pitch_marks(
        &mut self,
        source: SourceHash,
        analysis: AnalysisHash,
        sample_rate: u32,
        marks: Vec<SourceFrame>,
    ) {
        if !self.pair_is_referenced(&source, &analysis) {
            return;
        }
        match PitchMarks::new(
            source,
            analysis,
            sample_rate,
            PITCH_MARK_METHOD_VERSION,
            marks,
        ) {
            Some(marks) => {
                self.insert_pitch_marks(marks);
                // ピッチマークが加わったので、待っていたレンダリングを始める (版は変わらない)
                self.rebuild_playback();
            }
            None => {
                // 起きないはずの入力。 求め直しを繰り返さないよう、失敗した組に数える
                tracing::warn!("pitch marks of the job are not strictly increasing");
                self.pitch_marks_failed.insert((source, analysis));
            }
        }
    }

    /// ピッチマークだけを求めるジョブの失敗を反映する: 組を、次にプロジェクトを開くか再リンクするまで求め直さない
    /// 組に数える。 `SessionEvent` は積まない (ログは共通の部品が書く)。
    pub(crate) fn record_pitch_marks_failure(
        &mut self,
        source: SourceHash,
        analysis: AnalysisHash,
    ) {
        self.pitch_marks_failed.insert((source, analysis));
    }

    /// 編集履歴のどれかの版のトラックが、(音源、解析のフレームの値) の組を参照するか。
    fn pair_is_referenced(&self, source: &SourceHash, analysis: &AnalysisHash) -> bool {
        self.history.versions().iter().any(|version| {
            version.tracks().iter().any(|track| {
                track.source == *source
                    && track
                        .analysis
                        .as_ref()
                        .is_some_and(|found| found.frames == *analysis)
            })
        })
    }

    /// ピッチマークだけを求めるジョブの本体の始めに `hook` を呼ぶ (テスト用。 次のジョブから効く)。
    #[cfg(test)]
    pub(crate) fn set_pitch_mark_job_hook_for_test(
        &mut self,
        hook: Option<crate::pitch_mark_job::PitchMarkJobHook>,
    ) {
        self.pitch_mark_job_hook = hook;
    }

    /// 次のジョブから、ピッチマークだけを求めるジョブが PCM を読めない状態にする (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_pitch_mark_pcm_unreadable_for_test(&mut self, unreadable: bool) {
        self.pitch_mark_pcm_unreadable = unreadable;
    }

    /// ジョブのワーカーが使うファイル操作とデコーダー。
    fn load_env(&self) -> LoadEnv {
        LoadEnv {
            fs: Arc::clone(&self.config.fs),
            decoder: Arc::clone(&self.config.decoder),
            pins: Arc::clone(&self.pins),
        }
    }

    /// 定義の型が `D` の最初のジョブの、識別子、定義、進捗。
    pub(crate) fn first_job_of<D: JobDefinition>(&self) -> Option<(JobId, &D, u8)> {
        self.host.first_of::<D>()
    }

    /// 共通の部品でジョブを始める。 採番 → 「job started」 → `ObserverHook` → スレッドの作成の順。
    pub(crate) fn start_job<D: JobDefinition>(&mut self, definition: D) -> JobId {
        let id = JobId(NEXT_JOB_ID.fetch_add(1, Ordering::SeqCst));
        // テストの偽の処理はジョブを始めたスレッドで、「job started」の後に作るため、ジョブを始めた順に作られる
        let hook = self.config.observer_hook.clone();
        self.host
            .start(id, definition, move || hook.map(|hook| hook(id)));
        id
    }

    /// 終わったジョブを、終わった順に反映する。 UI スレッドから毎フレーム呼ぶ。 待たない。
    ///
    /// 結果の反映は、ジョブの種類ごとの定義 (`JobDefinition::apply`) が行う。 読み込みの完了はソースを登録し、
    /// トラックの追加のコマンドを適用する (`TrackAdded`)。 失敗は `LoadFailed`。 キャンセルを要求したジョブは、
    /// 何も反映せず、出来事にもしない (書き出し先を置き換えた後の書き出しは除く。 置き換えは取り消せないので、
    /// 完了を返す)。 終わったジョブの行は消える。
    pub fn poll(&mut self) -> Vec<SessionEvent> {
        let mut events = std::mem::take(&mut self.deferred_events);
        self.poll_saves(&mut events);
        self.remove_retired_origin();
        self.poll_recent();
        self.cache_cleaner.poll();
        self.pump_autosave();
        // 保存と自動保存で読む場所を替えた後に始める。 差し替えより先に始めて、差し替えを待たせる
        self.pump_cleanups();
        // 終わったジョブの結果を、届いた順に、その種類の定義の反映の処理に渡す
        while let Some(done) = self.host.try_recv() {
            let Some(entry) = self.host.take(done.id) else {
                continue;
            };
            handle_done(done, entry, self, &mut events);
        }
        self.apply_pending_replacement(&mut events);
        // 届いた結果をすべて反映した後に、1 回だけ待ちを確かめる
        self.settle_waiting();
        // 復旧の開くジョブが完了して差し替えたなら、通常の自動保存の書き込みの最中でなければ強制の自動保存を始める
        self.advance_recovery();
        events.extend(self.playback.poll());
        // 終わったレンダリングの結果を受け、あれば、列を作り直す (画面に何も出さない)
        if self.playback.poll_renders() {
            self.rebuild_playback();
        }
        events
    }

    /// 実行中のジョブの状態 (始めた順)。 ピッチマークだけを求めるジョブ、GPU の調べ、読み直しに替えた開くジョブは
    /// 含めない (ステータス表示に出さない)。
    pub fn jobs(&self) -> Vec<JobStatus> {
        self.host
            .statuses()
            .into_iter()
            .filter(|status| {
                !matches!(status.kind, JobKind::PitchMarks | JobKind::ProbeGpu)
                    && !self.superseded_opens.contains(&status.id)
            })
            .collect()
    }

    /// 種類 `kind` のジョブをこれまでに始めた回数 (テスト用。 終わったジョブも数える)。
    #[cfg(test)]
    pub(crate) fn started_job_count_for_test(&self, kind: JobKind) -> usize {
        self.host.started_count(kind)
    }

    /// 届いて、まだ `poll` が受け取っていない保存の結果の数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn delivered_save_count_for_test(&self) -> usize {
        self.save_receiver.len()
    }

    /// 実行中のジョブの種類 (始めた順。 テスト用。 `jobs` が除くジョブも含む)。
    #[cfg(test)]
    pub(crate) fn running_job_kinds_for_test(&self) -> Vec<JobKind> {
        self.host
            .statuses()
            .into_iter()
            .map(|status| status.kind)
            .collect()
    }

    /// 届いて、まだ `poll` が受け取っていないジョブの結果の数 (テスト用。 複数の結果が同じ `poll` に届く場面を、
    /// テストが時間に頼らずに作る)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn delivered_job_count_for_test(&self) -> usize {
        self.host.delivered_count()
    }

    /// ジョブが 1 つ以上実行中か (終わったジョブも、`poll` が結果を受け取るまでは実行中に数える)。 開いた結果を
    /// プロジェクトの側の掃除の終わりまで反映できない間も、実行中に数える。
    pub fn has_running_jobs(&self) -> bool {
        self.host.has_running()
            || (self.pending_replacement.is_some() && self.project_cleanup.is_unreaped())
    }

    /// 決めた内容 `prepared` を `dest` に書き出すジョブを始める。 結果は、`poll` が `ExportCompleted`・
    /// `ExportFailed`・`ExportOverwriteConfirmNeeded` で返す (キャンセルではどれも返さない)。 `existing` は、
    /// `dest` のファイルがあるかをジョブが調べるかを決める。 `take_returned_export` で受け取っていない前の内容は
    /// 捨てる。
    ///
    /// 書き出しが動いている間と、`dest` が使用中の音源と同じ絶対パスのときは、始めない。 使用中かは、登録している
    /// 音源、読み込みの途中と読み込みを待つ (`hold_source_file`) ファイル、内容を決めた時点の音源で調べる。
    /// UI スレッドから呼ぶので、ファイルシステムには問い合わせない。 ほかの書き方で同じファイルを指すかは、ジョブが
    /// 音を作る前と置き換える前に調べる。
    pub fn start_export(
        &mut self,
        prepared: PreparedExport,
        dest: PathBuf,
        existing: ExistingDest,
    ) -> Result<JobId, StartExportError> {
        self.returned_export = None;
        if self.export_running() {
            return Err(StartExportError::AlreadyRunning);
        }
        if self.files_in_use.is_same_place(&dest, &prepared.sources) {
            return Err(StartExportError::SourceInUse);
        }
        let job = ExportJob::new(
            prepared,
            dest,
            existing,
            Arc::clone(&self.config.fs),
            self.files_in_use.clone(),
        );
        #[cfg(test)]
        let job = job
            .with_step_hook(self.export_step_hook.clone())
            .with_failing_query(self.failing_export_query)
            .with_removal_wait(self.export_removal_wait);
        Ok(self.start_job(job))
    }

    /// 上書きの確認が要ると分かって戻した (`ExportOverwriteConfirmNeeded`)、書き出しの内容を受け取る。
    pub fn take_returned_export(&mut self) -> Option<PreparedExport> {
        self.returned_export.take()
    }

    /// 書き出しのジョブが、使わなかった内容を戻す。
    pub(crate) fn return_export(&mut self, prepared: PreparedExport) {
        self.returned_export = Some(prepared);
    }

    /// 書き出しの問い合わせのうち、`kind` のスレッドの作成を失敗させる (テスト用。 次の書き出しから効く)。
    #[cfg(test)]
    pub(crate) fn set_failing_export_query_for_test(
        &mut self,
        kind: Option<crate::place_query::QueryKind>,
    ) {
        self.failing_export_query = kind;
    }

    /// 書き出しの一時ファイルの削除を待つ上限を `wait` にする (テスト用。 次の書き出しから効く)。
    #[cfg(test)]
    pub(crate) fn set_export_removal_wait_for_test(&mut self, wait: std::time::Duration) {
        self.export_removal_wait = Some(wait);
    }

    /// 書き出しのジョブの段の区切りごとに `hook` を呼ぶ (テスト用。 次の書き出しから効く)。
    #[cfg(test)]
    pub(crate) fn set_export_step_hook_for_test(
        &mut self,
        hook: Option<crate::export_job::ExportStepHook>,
    ) {
        self.export_step_hook = hook;
    }

    /// ジョブのキャンセルを要求する。 ジョブは次の通知の区切りで止まり、何も反映しない (書き出し先を置き換えた後の
    /// 書き出しは除く。 完了を返す)。
    pub fn cancel_job(&mut self, id: JobId) {
        self.host.cancel(id);
        self.settle_waiting();
    }

    /// すべてのジョブをキャンセルし、終わる (一時ファイルの削除まで) のを待つ。 ウィンドウを閉じるときに使う。
    /// 結果は捨てる (トラックは加えない)。
    pub fn cancel_all_and_wait(&mut self) {
        // 終了の後の `poll` で、探索を始めない
        self.waiting_alignments.clear();
        self.host.cancel_all();
        self.host.wait_all_and_discard();
        self.pending_replacement = None;
        self.returned_export = None;
        self.held_separation = None;
        // 保存の最中なら、終わるのを待つ (結果は捨てる。 終了するときだけ使う)
        if let Some(saving) = self.saving.take()
            && let Some(handle) = saving.handle
        {
            let _ = handle.join();
        }
        while self.save_receiver.try_recv().is_ok() {}
    }

    /// ソースのサンプル (チャンネルを交互に並べた 32-bit float)。 キャッシュファイルのメモリマップを読む。
    pub fn source_samples(&self, hash: &SourceHash) -> Option<&[f32]> {
        self.registry.samples(hash)
    }

    pub fn peaks(&self, hash: &SourceHash) -> Option<&WaveformPeaks> {
        self.registry.peaks(hash)
    }

    // ---- 再生 ----

    /// 再生を始める。 範囲選択があればその範囲を、なければ再生位置から (終端なら先頭から) 再生する。
    pub fn play(&mut self) {
        self.playback.play();
    }

    pub fn pause(&mut self) {
        self.playback.pause();
    }

    pub fn stop(&mut self) {
        self.playback.stop();
    }

    /// 再生位置を秒で指定して動かす。
    pub fn seek(&mut self, seconds: Seconds) {
        self.playback.seek_seconds(seconds);
    }

    pub fn set_loop(&mut self, looping: bool) {
        self.playback.set_loop(looping);
    }

    /// 範囲選択 (秒)。 範囲指定再生に使う。 なければ `None`。
    pub fn set_selection(&mut self, selection: Option<(Seconds, Seconds)>) {
        self.playback.set_selection(selection);
    }

    /// ループ範囲 (秒)。 なければ `None`。
    pub fn loop_range(&self) -> Option<(Seconds, Seconds)> {
        self.playback.loop_range()
    }

    /// ループ範囲を決める。 `None` で消す。 長さが 0.1 秒 (`MIN_LOOP_RANGE_SECONDS`) より短い、または始めが終わり以降なら、
    /// 何もせず `false`。 プロジェクト・編集履歴・アプリの設定に入れず、保存しない (未保存の変更の印も付けない)。
    pub fn set_loop_range(&mut self, range: Option<(Seconds, Seconds)>) -> bool {
        if let Some((from, to)) = range
            && !is_valid_loop_range(from, to)
        {
            return false;
        }
        self.playback.set_loop_range(range);
        true
    }

    /// 選択範囲をループ範囲にできるか。 選択範囲があり、曲の終わりで切った後の長さが 0.1 秒以上のとき。
    pub fn can_loop_selection(&self) -> bool {
        self.playback.loop_selection_range().is_some()
    }

    /// 選択範囲を、曲の終わりで切って、ループ範囲にする。 ループ再生をオンにし、選択範囲を再生していればやめて今の位置から
    /// 続け、再生していなければ (一時停止を含む) 再生位置を範囲の始めへ移す。 できなければ何もせず `false`。
    /// 範囲選択を外すのは、選択を持つ画面側の仕事。
    pub fn loop_selection(&mut self) -> bool {
        let Some(range) = self.playback.loop_selection_range() else {
            return false;
        };
        self.playback.loop_selection(range);
        true
    }

    /// 再生位置 (出力のフレーム番号)。
    pub fn playhead_frames(&self) -> u64 {
        self.playback.playhead_frames()
    }

    /// 再生位置 (秒)。
    pub fn playhead_seconds(&self) -> Seconds {
        Seconds(self.playback.playhead_frames() as f64 / f64::from(self.playback.output_rate()))
    }

    pub fn is_playing(&self) -> bool {
        self.playback.is_playing()
    }

    /// 出力のストリームの開き直しの最中か (受けた操作は、終わってから効く)。
    pub fn is_output_reopening(&self) -> bool {
        self.playback.is_reopening()
    }

    pub fn is_looping(&self) -> bool {
        self.playback.is_looping()
    }

    /// 直前の操作で決まったループ再生のオン・オフ。 出力の開き直しの最中は、まだ当てていない操作
    /// (「選択範囲をループ範囲にする」でオンにしたことを含む) まで見る。 ほかの間は `is_looping` と同じ。
    pub fn loop_requested(&self) -> bool {
        self.playback.loop_requested()
    }

    /// 比較対象 (「比較して聴く」)。 UI の状態で、保存せず、Undo の履歴に入れない。
    pub fn compare_target(&self) -> CompareTarget {
        self.playback.compare_target()
    }

    /// 比較対象を変える。 変わったときは、再生用スナップショットを今のドキュメントから作り直して差し替える
    /// (トラックの入力の版番号は変えない。 ドキュメントも履歴も変えない)。
    pub fn set_compare_target(&mut self, target: CompareTarget) {
        if self.playback.compare_target() == target {
            return;
        }
        self.playback.set_compare_target(target);
        self.rebuild_playback();
    }

    /// 再生用スナップショットを今のドキュメントから作り直して差し替える (版は変えない)。 比較の設定を変えたとき、
    /// ピッチマークやレンダリングの結果が加わったとき、再リンクしたときに呼ぶ。
    fn rebuild_playback(&mut self) {
        let document = Arc::clone(self.document());
        let inputs = self.render_stores.inputs();
        self.playback.refresh(&document, &self.registry, &inputs);
    }

    /// 「左右で比較」のオン・オフ。 比較対象によらず切り替えられる。
    pub fn split_compare(&self) -> bool {
        self.playback.split_compare()
    }

    /// 「左右で比較」を切り替える。 変わったときは、再生用スナップショットを今のドキュメントから作り直して差し替える
    /// (トラックの入力の版番号は変えない。 ドキュメントも履歴も変えない)。 比較対象が補正前のときだけ、音が変わる。
    pub fn set_split_compare(&mut self, split: bool) {
        if self.playback.split_compare() == split {
            return;
        }
        self.playback.set_split_compare(split);
        self.rebuild_playback();
    }

    /// 出力のサンプルレート (Hz)。
    pub fn output_rate(&self) -> u32 {
        self.playback.output_rate()
    }

    /// 出力のストリームを開いているか。
    pub fn output_open(&self) -> bool {
        self.playback.stream_open()
    }

    // ---- オーディオ設定 ----

    pub fn audio_settings(&self) -> &AudioSettings {
        self.playback.audio_settings()
    }

    pub fn output_devices(&self) -> &[DeviceInfo] {
        self.playback.device_list()
    }

    pub fn set_output_device(&mut self, device: DeviceChoice) {
        self.playback.set_device(device);
    }

    pub fn set_sample_rate(&mut self, rate: RateChoice) {
        self.playback.set_rate(rate);
    }

    pub fn set_buffer_size(&mut self, buffer: BufferChoice) {
        self.playback.set_buffer(buffer);
    }

    /// キャッシュの上限 (GB)。
    pub fn cache_limit_gb(&self) -> u32 {
        self.playback.cache_limit_gb()
    }

    /// 上限の値を `Playback` に渡し、`settings.json` への書き込みを依頼する。 同じ値かどうかの判定と範囲への
    /// そろえは呼ばない (`set_cache_limit_gb` が行う)。
    pub(crate) fn store_cache_limit_gb(&mut self, gb: u32) {
        self.playback.set_cache_limit_gb(gb);
    }

    /// キャッシュの上限 (GB) を変える。 `CACHE_LIMIT_MIN_GB` から `CACHE_LIMIT_MAX_GB` の範囲にそろえ、
    /// 今の値と同じなら何もしない。 違えば `settings.json` への書き込みと、キャッシュの掃除を依頼する。
    pub fn set_cache_limit_gb(&mut self, gb: u32) {
        let gb = clamp_cache_limit_gb(gb);
        if gb == self.cache_limit_gb() {
            return;
        }
        self.store_cache_limit_gb(gb);
        self.request_cache_cleanup();
    }

    /// キャッシュの使用量の測定を依頼する。 結果は `cache_usage` が返す (`poll` が受け取る)。 何も消さない。
    pub fn measure_cache_usage(&mut self) {
        self.cache_cleaner.measure();
    }

    /// キャッシュの使用量の状態。
    pub fn cache_usage(&self) -> CacheUsage {
        self.cache_cleaner.usage()
    }

    /// 今の上限でキャッシュの掃除を依頼する (掃除のスレッドで行う)。
    pub(crate) fn request_cache_cleanup(&mut self) {
        let limit_bytes = u64::from(self.cache_limit_gb()) * BYTES_PER_GB;
        self.cache_cleaner.clean(limit_bytes);
    }

    /// バイト数の上限で掃除を依頼する (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_cache_limit_bytes_for_test(&mut self, bytes: u64) {
        self.cache_cleaner.clean(bytes);
    }

    /// 掃除を依頼した回数 (起動時の依頼を含む。 テスト用)。
    #[cfg(test)]
    pub(crate) fn cleanup_requests_for_test(&self) -> usize {
        self.cache_cleaner.clean_requests()
    }

    /// 最後に依頼した掃除の上限 (バイト。 テスト用)。
    #[cfg(test)]
    pub(crate) fn last_cleanup_limit_bytes_for_test(&self) -> Option<u64> {
        self.cache_cleaner.last_clean_limit()
    }

    /// 自分のロックを外してファイルを消す。 アプリの正常な終了で呼ぶ。 2 回目以降は何もしない。
    /// `Session` を捨てても同じことをする (アプリが `Session` を捨てるとは限らないので、終了の処理から明示的に呼ぶ)。
    pub fn release_instance_lock(&mut self) {
        self.instance_lock = None;
    }

    /// 出力デバイスの一覧を取り直す (設定画面を開いたとき)。
    pub fn refresh_output_devices(&mut self) {
        self.playback.refresh_devices();
    }

    /// ステータス表示に出す知らせ (種類と値)。
    pub fn status_notices(&self) -> Vec<Notice> {
        self.playback.status_notices()
    }

    // ---- プロジェクト (保存・開く・新規) ----

    /// 保存を始める。 `dir` の名前が `.voxproj` で終わらなければ付ける。 保存の最中は何もせず `false`。
    ///
    /// 保存するのは、始めた時点の最後に commit した版 (トランザクションの仮の版を含めない)・編集履歴・
    /// 表示設定 `view`・ソースの登録簿の写しで、ワーカースレッドで書く。 保存先に別のプロジェクトがあり
    /// `confirm_overwrite` が `false` なら、何も書かずに `ProjectOverwriteConfirmNeeded` を返す。
    /// `base_dir` は、登録簿の相対パスを絶対パスにする基準のフォルダ。
    pub fn save_project(
        &mut self,
        dir: PathBuf,
        view: ViewSettings,
        base_dir: PathBuf,
        confirm_overwrite: bool,
    ) -> bool {
        if self.saving.is_some() {
            return false;
        }
        let dir = ensure_voxproj_suffix(&dir);
        let version = self.history.current_id();
        let versions = self.history.versions().to_vec();
        let sources = generated_sources(self.history.versions(), &self.registry);
        let holds = sources
            .iter()
            .map(|source| self.holds.hold_source(source.hash))
            .collect();
        let job = SaveJob {
            dir: dir.clone(),
            current_project: self.project_path.clone(),
            confirm_overwrite,
            versions: versions.clone(),
            position: self.history.position(),
            registry_sources: self.registry.all_sources(),
            analysis: self
                .render_stores
                .analysis
                .referenced_by(self.history.versions()),
            pitch_marks: self
                .render_stores
                .pitch_marks
                .referenced_by(self.history.versions()),
            vocal_alignments: self.vocal_alignments.referenced_by(self.history.versions()),
            song_alignments: self
                .song_alignments
                .referenced_by(self.history.versions(), &self.registry),
            sources,
            view,
            base_dir,
            fs: Arc::clone(&self.config.fs),
            schema_version: self.config.migrations.current_version(),
        };
        let sender = self.save_sender.clone();
        let panic_sender = self.save_sender.clone();
        let spawned = std::thread::Builder::new()
            .name("save-job".to_string())
            .spawn(logging::inherit(move || {
                // ワーカーの panic は、保存の失敗として報告する (アプリは落とさない)
                let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| run_save(job)))
                    .unwrap_or_else(|payload| {
                        logging::log_panic("save", payload.as_ref());
                        SaveOutcome::Failed(SaveError::WriteFailed)
                    });
                let _ = sender.send(outcome);
            }));
        let handle = match spawned {
            Ok(handle) => Some(handle),
            Err(_) => {
                let _ = panic_sender.send(SaveOutcome::Failed(SaveError::WriteFailed));
                None
            }
        };
        self.saving = Some(Saving {
            dir,
            version,
            versions,
            relink_count: self.relink_count,
            _holds: holds,
            handle,
        });
        true
    }

    /// 保存の最中か (終わった保存も、`poll` が結果を受け取るまでは最中に数える)。
    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// 保存の最中の保存先 (`.voxproj` を付けた後のパス)。
    pub fn saving_path(&self) -> Option<&Path> {
        self.saving.as_ref().map(|saving| saving.dir.as_path())
    }

    /// プロジェクトのパス。 一度も保存していない (開いてもいない) なら `None` (無題)。
    pub fn project_path(&self) -> Option<&Path> {
        self.project_path.as_deref()
    }

    /// 最近使ったプロジェクト (新しい順、フォルダのパス)。 保存と開くの成功で加わる。 設定フォルダに書けなくても、
    /// 閉じるまではここに出る。
    pub fn recent_projects(&self) -> &[PathBuf] {
        self.recent_projects.entries()
    }

    /// 最近使ったプロジェクトの一覧から、同じプロジェクトを外す。 なければ何もしない。
    pub fn remove_recent_project(&mut self, path: &Path) {
        self.apply_recent(RecentOp::Remove(path.to_path_buf()));
    }

    /// 最近使ったプロジェクトの一覧をすべて消す。
    pub fn clear_recent_projects(&mut self) {
        self.apply_recent(RecentOp::Clear);
    }

    /// 保存か開くの成功で、プロジェクトを一覧の先頭に加える。
    fn add_recent_project(&mut self, path: &Path) {
        self.apply_recent(RecentOp::Add(path.to_path_buf()));
    }

    /// 操作を、メモリの一覧にすぐ当て、ファイルへの書き込みのワーカーにも渡す。
    fn apply_recent(&mut self, op: RecentOp) {
        op.apply(&mut self.recent_projects);
        self.recent_in_flight += 1;
        self.recent_writer.submit(op);
    }

    /// 書き込みのワーカーの結果を取り込む。 待たない。
    fn poll_recent(&mut self) {
        while let Some(result) = self.recent_writer.try_recv_result() {
            self.take_recent_result(result);
        }
    }

    /// 書き込みの結果 1 件を取り込む。 結果は操作を渡した順に戻る。
    ///
    /// 書けた (`Ok`) ときの一覧は、その操作までを当てた、読み直した内容。 まだ結果が戻っていない操作が
    /// あるうちに置き換えると、その操作が一覧から一時的に消えるので、最後の結果が戻ったときだけ置き換える
    /// (途中の結果の分は、最後の結果が含む)。 書けなかった (`Err`) ときは、今の一覧のままにする
    /// (原因はワーカーがログに残す)。
    fn take_recent_result(&mut self, result: RecentWriteResult) {
        self.recent_in_flight = self.recent_in_flight.saturating_sub(1);
        if let Ok(list) = result
            && self.recent_in_flight == 0
        {
            self.recent_projects = list;
        }
    }

    /// 書き込みの結果の取り込みを、結果を受け取る前に渡した操作の数が `in_flight` だったとして行う (テスト用)。
    #[cfg(test)]
    pub(crate) fn apply_recent_result_for_test(
        &mut self,
        in_flight: usize,
        result: RecentWriteResult,
    ) {
        self.recent_in_flight = in_flight;
        self.take_recent_result(result);
    }

    /// 渡した操作の書き込みがすべて終わり、結果を取り込むまで待つ (テスト用)。
    #[cfg(test)]
    pub(crate) fn wait_recent_writes_for_test(&mut self) {
        self.recent_writer.wait_idle();
        self.poll_recent();
    }

    /// 未保存の変更があるか。 最後に保存した (または開いた) ときの版の識別子と、現在の版の識別子が違えば `true`。
    /// 内容の等価では比べない (値を手で元に戻しただけなら別の版)。 Undo/Redo で保存したときの版そのものに戻れば `false`。
    /// 最後に成功した保存を始めた時点 (開いた後・新規の後は差し替えた時点) より後に再リンクが完了していれば `true`
    /// (保存の最中に完了した再リンクは、その保存の `sources` に含まれないため、保存の後も `true`)。
    pub fn is_dirty(&self) -> bool {
        self.recovered_dirty
            || self.history.current_id() != self.last_saved
            || self.relink_count != self.saved_relink_count
    }

    /// 保存のワーカーの結果を受け取って反映する。
    fn poll_saves(&mut self, events: &mut Vec<SessionEvent>) {
        while let Ok(outcome) = self.save_receiver.try_recv() {
            let Some(saving) = self.saving.take() else {
                continue;
            };
            if let Some(handle) = saving.handle {
                let _ = handle.join();
            }
            match outcome {
                SaveOutcome::Saved { copied, unusable } => {
                    // 保存を始めた時点の版を「最後に保存した版」にし、保存先を新しいプロジェクトのパスにする
                    self.last_saved = saving.version;
                    self.saved_relink_count = saving.relink_count;
                    self.project_path = Some(saving.dir.clone());
                    self.history_lost = false;
                    self.recovered_dirty = false;
                    tracing::info!(path = %saving.dir.display(), "project saved");
                    self.add_recent_project(&saving.dir);
                    self.move_sources(&copied, &saving.dir);
                    self.project_cleanup.wanted = Some(SavedProject {
                        dir: saving.dir.clone(),
                        referenced: referenced_source_hashes(&saving.versions),
                    });
                    events.push(SessionEvent::ProjectSaved {
                        path: saving.dir.clone(),
                    });
                    events.extend(unusable.into_iter().filter_map(|source| {
                        let document = self.document_using(&source, &saving.versions)?;
                        Some(SessionEvent::ProjectSourceNotSaved { source, document })
                    }));
                    self.reload_opening(&saving.dir);
                }
                SaveOutcome::Failed(error) => {
                    tracing::warn!(
                        path = %saving.dir.display(), error = ?error, "project save failed"
                    );
                    events.push(SessionEvent::ProjectSaveFailed {
                        path: saving.dir,
                        error,
                    });
                }
                SaveOutcome::NeedsConfirmation => {
                    events.push(SessionEvent::ProjectOverwriteConfirmNeeded { path: saving.dir });
                }
            }
        }
    }

    /// 開いている途中のプロジェクトと同じ場所 `saved` に保存したので、読んだ内容を捨てて、初めから読み直す。
    /// 読んでいる途中のジョブはキャンセルを要求し、終わりを待たずに新しいジョブを始める (同じフォルダの読み書きは
    /// `lock_folder` が順に行う)。 開いていなければ何もしない。 復旧は自動保存から読むので、読み直さない。
    fn reload_opening(&mut self, saved: &Path) {
        let reading = self.host.pick_active_of::<OpenJob, _>(|job| {
            let request = job.request();
            same_folder(&request.dir, saved).then_some(request)
        });
        let request = if let Some((id, request)) = reading {
            if self.is_recovery_job(id) {
                return;
            }
            self.host.cancel(id);
            self.superseded_opens.push(id);
            request
        } else if let Some(pending) = self.pending_replacement.take_if(|pending| {
            pending.recovered.is_none() && same_folder(&pending.request.dir, saved)
        }) {
            pending.request
        } else {
            return;
        };
        self.start_open_named(request.dir, request.source_dirs, request.name);
    }

    /// 写した音源の読む場所を `dir\sources\` に替え、使用中の一覧に写す。 写した元が今の読む場所でないものは
    /// 替えない。 中身は同じなので、未保存の変更にしない (`relink_count` を増やさない)。
    /// 印のない音源も替えない (写している間に、同じ内容のふつうの音源に差し替わることがある)。
    fn move_sources(&mut self, copied: &[SourceFile], dir: &Path) {
        let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        for source in copied {
            let generated = self
                .registry
                .get(&source.hash)
                .is_some_and(|registered| registered.generated.is_some());
            if generated {
                let to = source_file_path(&dir, &source.hash);
                self.registry.set_place(&source.hash, &source.path, to);
            }
        }
        self.publish_source_places();
    }

    /// 音源 `source` を使う版。 最後に commit した版が使っていればその版、なければ編集履歴の中で最も後ろの版、
    /// それもなければ `saved` (保存を始めた時点の版) の中で最も後ろの版。
    fn document_using(
        &self,
        source: &SourceHash,
        saved: &[Arc<Document>],
    ) -> Option<Arc<Document>> {
        std::iter::once(self.committed_document())
            .chain(self.history.versions().iter().rev())
            .chain(saved.iter().rev())
            .find(|version| version.tracks().iter().any(|track| track.source == *source))
            .cloned()
    }

    /// 現在の版 (最後に commit した版) の識別子。
    pub fn current_version_id(&self) -> VersionId {
        self.history.current_id()
    }

    /// 今の編集の状態の目印。 編集と再リンクで変わり、「元に戻す」「やり直す」でその版に戻れば同じ値になる。
    pub fn edit_state(&self) -> EditState {
        EditState {
            version: self.history.current_id(),
            relink_count: self.relink_count,
        }
    }

    /// 開き終えた中身があり、保存の最中でも、保存先の掃除の最中でもないか。 保留の印 (`hold_replacement`) は見ない。
    pub fn can_replace_now(&self) -> bool {
        // 掃除の最中は、残すものを決めたときの内容のままにする
        self.pending_replacement.is_some()
            && self.saving.is_none()
            && !self.project_cleanup.is_running()
    }

    /// `can_replace_now` なら、保留していてもその場で差し替えて、出来事を返す。 そうでなければ何もせず空。
    /// 呼び出し側は、変更の有無を確かめた直後に、`poll` も編集も挟まずに切り替えるために使う。
    #[must_use]
    pub fn replace_now(&mut self) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        if self.can_replace_now() {
            self.install_pending_replacement(&mut events);
            // `poll` の差し替えの後と同じ後始末
            self.settle_waiting();
            self.advance_recovery();
        }
        events
    }

    /// プロジェクトを開くジョブを始める。 保存の最中、開くジョブの最中、フォルダの名前が `.voxproj` で終わらない
    /// 場合は始めず `None` (名前が違う場合は `ProjectOpenFailed` を次の `poll` が返す)。
    pub fn open_project(&mut self, dir: PathBuf) -> Option<JobId> {
        if self.is_saving() || self.is_opening() {
            return None;
        }
        // 名前の確認は、この経路だけで行う (開くジョブ自体は名前を確かめない)
        if !has_voxproj_suffix(&dir) {
            self.deferred_events.push(SessionEvent::ProjectOpenFailed {
                path: dir,
                failure: ProjectOpenFailure::NotProjectFolderName,
            });
            return None;
        }
        Some(self.start_open(dir))
    }

    /// 開くジョブを始める (名前の確認なし)。
    fn start_open(&mut self, dir: PathBuf) -> JobId {
        let name = OpenJob::name_of(&dir);
        let source_dirs = vec![dir.clone()];
        self.start_open_named(dir, source_dirs, name)
    }

    /// `dir` を開くジョブを、ステータス表示の行の名前 `name` で始める (f007 の復旧もこれを使う)。 中に置く音源は、
    /// `source_dirs` の各フォルダの `sources\` から、先のものから探す。
    fn start_open_named(&mut self, dir: PathBuf, source_dirs: Vec<PathBuf>, name: String) -> JobId {
        let job = OpenJob::new(
            dir,
            source_dirs,
            name,
            self.config.cache_dir.clone(),
            self.load_env(),
            self.config.migrations.clone(),
            &self.files_in_use,
        );
        self.start_job(job)
    }

    /// 中に置く音源を `source_dirs` から探して開く (テスト用)。
    #[cfg(test)]
    pub(crate) fn open_project_with_source_dirs_for_test(
        &mut self,
        dir: PathBuf,
        source_dirs: Vec<PathBuf>,
    ) -> JobId {
        let name = OpenJob::name_of(&dir);
        self.start_open_named(dir, source_dirs, name)
    }

    /// 開くジョブの最中か (完了して、差し替えを保留している間を含む)。 読み直しに替えて止まる途中のジョブは数えない
    /// (`has_running_jobs` は数える)。
    pub fn is_opening(&self) -> bool {
        // `jobs` は、読み直しに替えたジョブを含まない
        self.pending_replacement.is_some()
            || self
                .jobs()
                .iter()
                .any(|job| job.kind == JobKind::OpenProject)
    }

    /// 開いている途中のプロジェクトの名前 (ステータス表示の行と同じ)。 差し替えを待っている間も返す。 開いていなければ
    /// (開くのをやめたジョブが止まる途中でも) `None`。
    pub fn opening_name(&self) -> Option<String> {
        match &self.pending_replacement {
            Some(pending) => Some(pending.request.name.clone()),
            None => self
                .host
                .pick_active_of::<OpenJob, _>(|job| Some(job.request().name))
                .map(|(_, name)| name),
        }
    }

    /// 開くジョブが完了し、差し替えを待っている (保存の最中、保存先の掃除の最中、差し替えの保留中) か。
    pub fn has_pending_replacement(&self) -> bool {
        self.pending_replacement.is_some()
    }

    /// 新規プロジェクト: トラックのないドキュメントと空の編集履歴に差し替える。 保存の最中と、開くジョブの最中は
    /// 何もせず `false`。
    pub fn new_project(&mut self) -> bool {
        if self.is_saving() || self.is_opening() {
            return false;
        }
        self.install(
            Document::new(),
            None,
            false,
            SourceRegistry::new(),
            AnalysisStore::default(),
            PitchMarkStore::default(),
            VocalAlignmentStore::default(),
            SongAlignmentStore::default(),
            None,
        );
        true
    }

    /// 開くジョブの完了による差し替えを保留する (`true`) か、保留をやめる (`false`)。 保留していなければ `poll` が
    /// 差し替える。 切り替える前に変更の有無を確かめる呼び出し側は、保留したままにして `replace_now` で切り替える。
    /// 保留をやめると、次の `poll` が (保存の最中でも掃除の最中でもなければ) 差し替える。
    pub fn hold_replacement(&mut self, hold: bool) {
        self.hold = hold;
    }

    /// 保留している差し替えを、適用せずに捨てる (ウィンドウを閉じる操作を続けるとき)。
    pub fn discard_pending_replacement(&mut self) {
        self.pending_replacement = None;
    }

    /// 開くのをやめる (切り替えの確認の「キャンセル」と、終了の確認を出し直すときなどに使う)。 動いている開くジョブは
    /// キャンセルを要求し、待っている差し替えは捨てる。 どちらの場合も出来事は出さず、開くジョブが動いても待っても
    /// いなければ何もしない。 復旧で開いている場合は、復旧のジョブの「キャンセル」と同じ扱いにする (元のセッションの
    /// フォルダは残る)。 差し替えた後の復旧には触らない。
    pub fn abandon_opening(&mut self) {
        // 動いているジョブの復旧の扱いは、結果を捨てたとき (`open_job_discarded`) に行う
        self.host.cancel_of::<OpenJob>(|_| true);
        if let Some(pending) = self.pending_replacement.take()
            && pending.recovered.is_some()
        {
            self.recovery_cancelled();
        }
    }

    /// 編集履歴を読み込めなかったため、編集履歴なしで開いた状態か。 次にプロジェクトの保存に成功したとき、
    /// 新規プロジェクトに差し替えたとき、開くジョブで差し替えたときに消える。
    pub fn opened_without_history(&self) -> bool {
        self.history_lost
    }

    /// 保留している差し替えを、保留をやめていて、切り替えられる (`can_replace_now`) なら適用する。
    fn apply_pending_replacement(&mut self, events: &mut Vec<SessionEvent>) {
        if !self.hold && self.can_replace_now() {
            self.install_pending_replacement(events);
        }
    }

    /// 待っている中身があれば、差し替える。 差し替えてよいかは、呼び出し側が確かめる。
    fn install_pending_replacement(&mut self, events: &mut Vec<SessionEvent>) {
        let Some(PendingReplacement {
            bundle,
            request,
            recovered,
        }) = self.pending_replacement.take()
        else {
            return;
        };
        let dir = request.dir;
        let OpenedBundle {
            document,
            history,
            view,
            registry,
            analysis,
            pitch_marks,
            vocal_alignments,
            song_alignments,
            reading,
            unread_in_first_dir,
        } = *bundle;
        let lost = history.is_none();
        match recovered {
            Some(project_path) => {
                // 復旧: 元のプロジェクトに結び付け (セッションのフォルダのパスは使わない)、「最後に保存した版」を持たない
                self.install(
                    document,
                    history,
                    lost,
                    registry,
                    analysis,
                    pitch_marks,
                    vocal_alignments,
                    song_alignments,
                    project_path.clone(),
                );
                self.recovered_dirty = true;
                // 次の自動保存の成功まで、元のセッションが参照する音源をプロジェクトに残す
                let referenced = referenced_source_hashes(self.history.versions())
                    .into_iter()
                    .collect();
                if let Some(autosave) = &mut self.autosave {
                    autosave.set_last_sources(AutosavedSources {
                        project_path: project_path.clone(),
                        places: Vec::new(),
                        referenced,
                    });
                }
                self.recovery_opened(unread_in_first_dir);
                events.push(SessionEvent::ProjectRecovered { project_path, view });
            }
            None => {
                self.install(
                    document,
                    history,
                    lost,
                    registry,
                    analysis,
                    pitch_marks,
                    vocal_alignments,
                    song_alignments,
                    Some(dir.clone()),
                );
                self.add_recent_project(&dir);
                events.push(SessionEvent::ProjectOpened { path: dir, view });
            }
        }
        // `install` が登録の一覧を替えた後なので、読み込みの印を手放せる
        drop(reading);
        if lost {
            events.push(SessionEvent::ProjectOpenedWithoutHistory);
        }
        // 差し替えた後のドキュメントの、解析結果のないボーカルを自動で解析する
        self.auto_analyze_tracks(|_| true);
        // ピッチマークのない組のピッチマークを求める
        self.start_missing_pitch_marks(None);
    }

    /// ドキュメント・編集履歴・ソースの登録簿・解析のフレームの値とピッチマークと試した結果の保持の場所・
    /// プロジェクトのパスを、まとめて差し替える (開く、新規プロジェクト)。 解析のフレームの値とピッチマークを
    /// 手放すのは、ここだけ。
    ///
    /// 読み込み・再リンク・解析・判定のジョブはキャンセルし (書き出しは続ける)、トランザクションと保留したコマンドは捨てる。
    /// 再生は止めて位置を 0 に戻し、全トラックに新しい入力の版番号を振る。 差し替えた直後は未保存の変更なし。
    #[allow(clippy::too_many_arguments)]
    fn install(
        &mut self,
        document: Document,
        history: Option<HistoryData>,
        history_lost: bool,
        registry: SourceRegistry,
        analysis: AnalysisStore,
        pitch_marks: PitchMarkStore,
        vocal_alignments: VocalAlignmentStore,
        song_alignments: SongAlignmentStore,
        project_path: Option<PathBuf>,
    ) {
        // 読み込み・再リンク・解析・判定・歌い出しの探索・分離のジョブはキャンセルする (差し替えた後のドキュメントに
        // トラックを加えたり、パスを変えたり、解析結果や判定値や試した結果を入れたりしない)。 書き出しは、始めた
        // 時点の内容を持つので続ける。 GPU の調べとモデルのダウンロードは、ドキュメントによらないので続ける
        self.host.cancel_matching(|kind| match kind {
            JobKind::Load
            | JobKind::Relink
            | JobKind::Analyze
            | JobKind::AnalyzeKaraoke
            | JobKind::AlignVocal
            | JobKind::PitchMarks
            | JobKind::SeparateVocals => true,
            JobKind::OpenProject | JobKind::Export | JobKind::ProbeGpu | JobKind::DownloadModel => {
                false
            }
        });
        self.transaction = None;
        self.pending_commands.clear();
        self.held_alignments.clear();
        self.held_kept_manual = None;
        self.held_separation = None;
        self.waiting_alignments.clear();
        self.alignment_reports.clear();
        // 差し替える前のドキュメントのトラックの識別子を持つ出来事は捨てる (開けなかった知らせと、ドキュメントによらない
        // 分離のモデルの知らせは残す)
        self.deferred_events.retain(|event| {
            matches!(
                event,
                SessionEvent::ProjectOpenFailed { .. }
                    | SessionEvent::GpuProbeFinished
                    | SessionEvent::SeparationModelBroken { .. }
                    | SessionEvent::ModelDownloadFinished { .. }
            )
        });
        self.history_lost = history_lost;
        // 差し替えた後の版を基準にする。 復旧の差し替えは、呼び出し側が直後に立てる
        self.recovered_dirty = false;
        self.history = match history {
            Some(data) => History::from_parts(
                data.versions.into_iter().map(Arc::new).collect(),
                data.current,
            ),
            None => History::new(Arc::new(document)),
        };
        self.history.set_sharing(self.phrase_sharing);
        self.registry = registry;
        self.loaded_paths.clear();
        self.publish_source_places();
        // 掃除の最中の差し替え (復旧など) で参照の増えた音源は、始めた掃除が消さないようにする。 復旧の直後の
        // 強制の自動保存が、同じ掃除より先に写すことがある
        for hash in referenced_source_hashes(self.history.versions()) {
            self.keep_from_running_cleanups(hash);
        }
        self.render_stores.analysis = analysis;
        self.render_stores.pitch_marks = pitch_marks;
        self.vocal_alignments = vocal_alignments;
        self.song_alignments = song_alignments;
        // ピッチマークだけを求めるジョブが失敗した組は、開き直した (差し替えた) ら、もう一度求める
        self.pitch_marks_failed.clear();
        // 判定が最後まで動いたことは、開き直したら忘れる
        self.karaoke_runs.clear();
        // 移調量の使い回しは、差し替える前の版を持つので捨てる
        self.transpose_memo = RefCell::default();
        self.project_path = project_path;
        self.last_saved = self.history.current_id();
        // 再リンクによる未保存の変更の判定の起点も、差し替えた時点にする
        self.saved_relink_count = self.relink_count;
        let current = Arc::clone(self.history.current());
        let inputs = self.render_stores.inputs();
        self.playback
            .document_replaced(&current, &self.registry, &inputs);
    }

    // ---- 自動保存 (f007) ----

    /// 自動保存のセッションを組み込む。 変更の判定の基準は、組み込んだ時点の現在の版と再リンクの回数にする。
    pub fn attach_autosave(&mut self, mut autosave: AutosaveSession) {
        autosave.set_baseline(self.history.current_id(), self.relink_count);
        self.autosave = Some(autosave);
    }

    /// 自動保存が `project.json` に書く表示設定を知らせる。
    pub fn set_autosave_view(&mut self, view: ViewSettings) {
        self.autosave_view = view;
    }

    /// 自動保存の判定。 UI の描画のたびに (`poll` と同じ場所から) 呼ぶ。 書き込みの結果を受け取り、基準時刻から
    /// 60 秒以上たっていて変更があり、書き込みの最中でなければ、書き込みをワーカーで始める。
    pub fn autosave_tick(&mut self) {
        self.pump_autosave();
        let schema_version = self.config.migrations.current_version();
        let Session {
            config,
            autosave,
            history,
            registry,
            render_stores,
            vocal_alignments,
            song_alignments,
            project_path,
            autosave_view,
            relink_count,
            ..
        } = self;
        let Some(autosave) = autosave else {
            return;
        };
        let version = history.current_id();
        let relinks = *relink_count;
        autosave.try_start(version, relinks, |saved_at| {
            autosave_snapshot(
                history,
                registry,
                &render_stores.analysis,
                &render_stores.pitch_marks,
                vocal_alignments,
                song_alignments,
                *autosave_view,
                project_path.as_deref(),
                relinks,
                saved_at,
                schema_version,
                &config.fs,
                None,
            )
        });
    }

    /// 自動保存のワーカーの結果を受け取る。 セッションに写し終えた音源の読む場所を替える。 復旧の強制の自動保存が
    /// 終わっていれば、元のセッションのフォルダの扱いを決め、まだ始めていなければ強制の自動保存を始める。
    fn pump_autosave(&mut self) {
        let (forced, copied, folder) = match &mut self.autosave {
            Some(autosave) => {
                autosave.poll();
                if autosave.take_written() {
                    self.session_cleanup.wanted = Some(());
                }
                (
                    autosave.take_forced_result(),
                    autosave.take_copied_sources(),
                    autosave.folder().map(Path::to_path_buf),
                )
            }
            None => return,
        };
        // 元のセッションのフォルダを消す前に、読む場所を替える
        if let Some(folder) = folder
            && !copied.is_empty()
        {
            self.move_sources(&copied, &folder);
        }
        if let Some(succeeded) = forced {
            self.finish_forced_autosave(succeeded);
        }
        self.advance_recovery();
    }

    /// GPU の調べと分離の口。 裏のジョブに持たせて呼ぶ。
    pub fn vocal_separator(&self) -> Arc<dyn VocalSeparator> {
        Arc::clone(&self.config.vocal_separator)
    }

    /// 自動保存の状態。 自動保存を組み込んでいなければ `Ok`。
    pub fn autosave_status(&self) -> AutosaveStatus {
        self.autosave
            .as_ref()
            .map_or(AutosaveStatus::Ok, |autosave| autosave.status().clone())
    }

    /// 自動保存の回数 (セッションのフォルダに `project.json` を書いた回数)。
    pub fn autosave_count(&self) -> u64 {
        self.autosave.as_ref().map_or(0, AutosaveSession::count)
    }

    /// 自動保存の書き込みの試みの回数 (失敗を含む。 最中の判定は数えない)。
    pub fn autosave_attempts(&self) -> u64 {
        self.autosave.as_ref().map_or(0, AutosaveSession::attempts)
    }

    /// 起動の後に、セッションのフォルダか `session.lock` の作成を試み直した回数。
    pub fn autosave_prepare_retries(&self) -> u64 {
        self.autosave
            .as_ref()
            .map_or(0, AutosaveSession::prepare_retries)
    }

    /// 自動保存の書き込みの最中か (終わった書き込みも、`poll` が結果を受け取るまでは最中に数える)。
    pub fn autosave_in_flight(&self) -> bool {
        self.autosave
            .as_ref()
            .is_some_and(AutosaveSession::in_flight)
    }

    /// 自分のセッションのフォルダ。 まだ作っていなければ `None`。
    pub fn autosave_folder(&self) -> Option<PathBuf> {
        self.autosave
            .as_ref()
            .and_then(|autosave| autosave.folder().map(Path::to_path_buf))
    }

    /// 終了の 1 段目 (待たずに戻る)。 以後、通常の自動保存も復旧の強制の自動保存も新しく始めない。
    /// まだ決めていない残りのセッションと、復旧の開くジョブの最中・強制の自動保存を待っている間の元のセッションは、
    /// `session.lock` を閉じてフォルダを残す (開くジョブはキャンセルする)。 書き込みの最中のもの (通常の書き込みと、
    /// 強制の自動保存の書き込み) は続く。 結果を受け取った `poll` は、強制の自動保存が成功し、元のセッションから読んでいた
    /// 音源をすべて移せて、元のセッションの音源をすべて用意できていたときだけ、元のセッションのフォルダを消し (保存の
    /// 最中なら、保存が終わった後)、そうでなければ残す。
    pub fn begin_shutdown_autosave(&mut self) {
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        autosave.begin_shutdown();
        let in_flight = self
            .recovery
            .as_ref()
            .is_some_and(|recovery| recovery.phase == RecoveryPhase::ForcedAutosaveInFlight);
        if in_flight {
            return;
        }
        if let Some(recovery) = self.recovery.take() {
            // 開くジョブの最中なら、完了しても差し替えない
            self.cancel_job(recovery.job);
            if self
                .pending_replacement
                .as_ref()
                .is_some_and(|pending| pending.recovered.is_some())
            {
                self.pending_replacement = None;
            }
        }
    }

    /// 正常な終了の 2 段目: 自動保存の書き込みの最中ならその完了を待ってから、自分のセッションのフォルダを消す。
    /// 消せなくても知らせない。 以後、自動保存は何も始めない。 書き込みの最中に呼ぶと UI スレッドが止まる。
    ///
    /// アプリは、ジョブをキャンセルして終わるのを待ち、`begin_shutdown_autosave` を呼んでから、`autosave_in_flight` が
    /// `false` になるまで `poll` を続け、そのあとで本メソッドを呼ぶ。 1 段目を呼ばずに呼んでも、1 段目を先に行う。
    /// 強制の自動保存の書き込みの最中なら、終わるのを待ち、成功し、元のセッションから読んでいた音源をすべて移せて、
    /// 元のセッションの音源をすべて用意できていたときだけ、元のセッションのフォルダを消し、そうでなければ残す。
    /// プロジェクトの保存の最中に呼ぶと、保存が元のセッションの音源を読むことがあるので、元のセッションのフォルダは
    /// 残す。
    pub fn shutdown_autosave(&mut self) {
        self.begin_shutdown_autosave();
        // 掃除がフォルダの中を消している間に、フォルダを消さない
        self.session_cleanup.wait();
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        let writing = self.recovery.take();
        let mut removable: Vec<SessionDir> = self.retired_origin.take().into_iter().collect();
        autosave.shutdown();
        if let Some(recovery) = writing {
            if autosave.take_forced_result() == Some(true) && !recovery.keep_original {
                removable.push(recovery.dir);
            } else {
                log_origin_kept(&recovery.dir);
            }
        }
        for mut dir in removable {
            if self.saving.is_none() {
                autosave.remove_now(&mut dir);
            } else {
                log_origin_kept(&dir);
            }
        }
    }

    // ---- 異常終了で残った自動保存の復旧 (f007) ----

    /// いま提案するセッション。 復旧の最中、または提案するものがなければ `None`。
    pub fn pending_leftover(&self) -> Option<LeftoverSession> {
        if self.recovery.is_some() {
            return None;
        }
        self.autosave.as_ref()?.pending_leftover()
    }

    /// 提案したセッションを復旧する。 `leftover` の `project.json` と `history.bin` を、プロジェクトを開く
    /// (f006) のと同じ開くジョブで開く。 ジョブの行の名前は、`project_path` のフォルダ名 (`None` なら `無題`)。
    /// 開けたら、`project_path` のプロジェクトに結び付け (`None` ならプロジェクトのパスを持たず)、「最後に保存した版」を
    /// 持たない状態 (未保存の変更あり) にして `ProjectRecovered` を返し、直後に強制の自動保存をする。 強制の自動保存が
    /// 成功し、元のセッションから読んでいた音源をすべて移せて、元のセッションの音源をすべて用意できていたときだけ、
    /// 元のセッションのフォルダを消し、そうでなければ残して `session.lock` を閉じる。
    ///
    /// 保存の最中、開くジョブの最中、復旧の最中、`leftover` が提案するセッションにない場合は始めず `None`。
    pub fn recover(&mut self, leftover: &LeftoverSession) -> Option<JobId> {
        if self.recovery.is_some() || self.is_saving() || self.is_opening() {
            return None;
        }
        let held = self.autosave.as_mut()?.take_leftover(&leftover.folder)?;
        let name = held
            .leftover
            .project_path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(
                || UNTITLED_NAME.to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
        let folder = held.leftover.folder.clone();
        // 中に置く音源は、セッション、そのセッションが覚えているプロジェクトの順に探す
        let source_dirs = std::iter::once(folder.clone())
            .chain(held.leftover.project_path.clone())
            .collect();
        let job = self.start_open_named(folder, source_dirs, name);
        self.recovery = Some(Recovery {
            job,
            leftover: held.leftover,
            dir: held.dir,
            phase: RecoveryPhase::Opening,
            keep_original: false,
        });
        Some(job)
    }

    /// 提案したセッションを破棄する (フォルダをワーカーで消す)。 次の提案は `pending_leftover` で得る。
    pub fn discard_leftover(&mut self, leftover: &LeftoverSession) {
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        if let Some(held) = autosave.take_leftover(&leftover.folder) {
            autosave.spawn_cleanup(held.dir);
        }
    }

    /// まだ提案していない残りのセッションの `session.lock` を閉じる (フォルダは残す)。
    pub fn close_leftovers(&mut self) {
        if let Some(autosave) = &mut self.autosave {
            autosave.close_leftovers();
        }
    }

    /// 復旧の最中か (開くジョブから、元のセッションのフォルダの扱いが決まるまで)。
    pub fn recovery_in_progress(&self) -> bool {
        self.recovery.is_some()
    }

    /// 残ったセッションのフォルダを消すワーカーが動いているか。
    pub fn leftover_cleanup_running(&self) -> bool {
        self.autosave
            .as_ref()
            .is_some_and(AutosaveSession::cleanup_running)
    }

    fn is_recovery_job(&self, id: JobId) -> bool {
        self.recovery
            .as_ref()
            .is_some_and(|recovery| recovery.job == id)
    }

    /// 復旧の開くジョブをキャンセルした: ドキュメントは変えず、元のセッションのフォルダを残して `session.lock` を閉じ、
    /// 残りの提案もこの起動では出さない (それらの `session.lock` も閉じる)。
    fn recovery_cancelled(&mut self) {
        self.recovery = None;
        self.close_leftovers();
    }

    /// 復旧の開くジョブが失敗した。 `keep_folder` なら (アプリより新しい版、または読み取り以外の失敗: ワーカーの
    /// panic やスレッドを作れなかった場合) 元のセッションのフォルダを残して `session.lock` を閉じ、`failure` を知らせる。
    /// そうでなければ (`project.json` を読めない) `RecoveryBroken` を知らせ、フォルダを消す。 ドキュメントは変えない。
    /// 未保存の変更があれば (ジョブの最中に編集した場合)、その編集を確認なしに捨てないよう、残りの提案はこの起動では
    /// 出さない。
    fn recovery_failed(
        &mut self,
        failure: ProjectOpenFailure,
        folder: PathBuf,
        keep_folder: bool,
        events: &mut Vec<SessionEvent>,
    ) {
        let Some(recovery) = self.recovery.take() else {
            return;
        };
        if keep_folder {
            events.push(SessionEvent::ProjectOpenFailed {
                path: folder,
                failure,
            });
            // `recovery` を捨てて `session.lock` を閉じ、フォルダを残す
        } else {
            events.push(SessionEvent::ProjectOpenFailed {
                path: folder,
                failure: ProjectOpenFailure::RecoveryBroken,
            });
            if let Some(autosave) = &mut self.autosave {
                autosave.spawn_cleanup(recovery.dir);
            }
        }
        if self.is_dirty() {
            self.close_leftovers();
        }
    }

    /// 復旧の開くジョブの完了で差し替えた。 残りの提案はこの起動では出さない (それらの `session.lock` は閉じる)。
    fn recovery_opened(&mut self, keep_original: bool) {
        if let Some(recovery) = &mut self.recovery {
            recovery.phase = RecoveryPhase::WaitingForForcedAutosave;
            recovery.keep_original = keep_original;
        }
        self.close_leftovers();
    }

    /// 開けた後、通常の自動保存の書き込みが終わっていれば、強制の自動保存を始める (終わるまでは始めない)。
    fn advance_recovery(&mut self) {
        let schema_version = self.config.migrations.current_version();
        let Session {
            config,
            autosave,
            recovery,
            history,
            registry,
            render_stores,
            vocal_alignments,
            song_alignments,
            project_path,
            autosave_view,
            relink_count,
            ..
        } = self;
        let (Some(autosave), Some(recovery)) = (autosave.as_mut(), recovery.as_mut()) else {
            return;
        };
        if recovery.phase != RecoveryPhase::WaitingForForcedAutosave {
            return;
        }
        let origin = recovery.leftover.folder.as_path();
        let started = autosave.start_forced(|saved_at| {
            autosave_snapshot(
                history,
                registry,
                &render_stores.analysis,
                &render_stores.pitch_marks,
                vocal_alignments,
                song_alignments,
                *autosave_view,
                project_path.as_deref(),
                *relink_count,
                saved_at,
                schema_version,
                &config.fs,
                Some(origin),
            )
        });
        if started {
            recovery.phase = RecoveryPhase::ForcedAutosaveInFlight;
        }
    }

    /// 強制の自動保存が終わった。 `succeeded` は、書き込みに成功し、元のセッションから読んでいた音源をすべて移せた
    /// こと。 そのうえで元のセッションの音源をすべて用意できていれば、元のセッションのフォルダをワーカーで消す (保存の
    /// 最中なら、保存が終わるまで待つ)。 そうでなければ、残して `session.lock` を閉じる (次回の起動で再び提案される)。
    fn finish_forced_autosave(&mut self, succeeded: bool) {
        let Some(recovery) = self.recovery.take() else {
            return;
        };
        if succeeded && !recovery.keep_original {
            self.retired_origin = Some(recovery.dir);
            self.remove_retired_origin();
        } else {
            log_origin_kept(&recovery.dir);
        }
    }

    /// 消すのを待っている元のセッションのフォルダを、保存の最中でなければワーカーで消す。
    fn remove_retired_origin(&mut self) {
        if self.saving.is_some() {
            return;
        }
        if let Some(autosave) = &mut self.autosave
            && let Some(dir) = self.retired_origin.take()
        {
            autosave.spawn_cleanup(dir);
        }
    }

    // ---- 中に置く音源の掃除 (f223) ----

    /// セッションの側の掃除が動いているか。 動いている間に `shutdown_autosave` を呼ぶと、終わるまで UI スレッドが
    /// 止まる。
    pub fn source_cleanup_running(&self) -> bool {
        self.session_cleanup.is_running()
    }

    /// 掃除がどちらの側も動いておらず、始める予定もないか (テスト用)。
    /// 機能 `test-hooks` を有効にすると、別のクレートのテストからも呼べる (本番のビルドには入らない)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn source_cleanups_idle_for_test(&self) -> bool {
        self.project_cleanup.is_idle() && self.session_cleanup.is_idle()
    }

    /// プロジェクトの側の掃除が動いているか (テスト用)。
    #[cfg(test)]
    pub(crate) fn project_cleanup_running_for_test(&self) -> bool {
        self.project_cleanup.is_running()
    }

    /// 終わった掃除を片付け、依頼があれば始める。
    fn pump_cleanups(&mut self) {
        self.project_cleanup.reap();
        self.session_cleanup.reap();
        if !self.project_cleanup.is_running() && !self.session_cleanup.is_running() {
            self.cleanup_holds.clear();
        }
        self.start_project_cleanup();
        self.start_session_cleanup();
    }

    /// 動いている掃除は、始めた時点で決めた残すもので消す。 その後に参照が増えた `hash` を、掃除が終わるまで守る。
    fn keep_from_running_cleanups(&mut self, hash: SourceHash) {
        if self.project_cleanup.is_running() || self.session_cleanup.is_running() {
            self.cleanup_holds.push(self.holds.hold_source(hash));
        }
    }

    /// 今の編集履歴の全版と、保留しているトラックの追加が参照する音源。
    fn referenced_now(&self) -> HashSet<SourceHash> {
        let pending = self
            .pending_commands
            .iter()
            .filter_map(|command| match command {
                Command::AddTrack { source, .. } => Some(*source),
                _ => None,
            });
        referenced_source_hashes(self.history.versions())
            .into_iter()
            .chain(pending)
            .collect()
    }

    fn cleanup_of(
        &self,
        folder: PathBuf,
        lock: PathBuf,
        kept: HashSet<SourceHash>,
        separation_files: bool,
    ) -> SourceCleanup {
        SourceCleanup {
            folder,
            lock,
            kept,
            separation_files,
            holds: self.holds.clone(),
            places: self.places.clone(),
            files_in_use: self.files_in_use.clone(),
            fs: Arc::clone(&self.config.fs),
        }
    }

    /// 保存先の `sources\` の掃除を始める。 保存の最中は始めない (その保存が成功すれば、依頼が置き換わる)。
    fn start_project_cleanup(&mut self) {
        if self.saving.is_some() {
            return;
        }
        let Some(saved) = self.project_cleanup.take_wanted() else {
            return;
        };
        let mut kept = self.referenced_now();
        kept.extend(saved.referenced);
        // 次の自動保存の前に異常終了しても、復旧で見つけられるようにする
        if let Some(autosave) = &self.autosave {
            if let Some(last) = autosave.last_sources() {
                kept.extend(last.referenced.iter().copied());
            }
            kept.extend(autosave.in_flight_sources());
        }
        // 始める前に受け取った結果は、掃除の最中にトラックを加えて印を捨てることがある
        kept.extend(self.holds.held_sources());
        let dir = std::path::absolute(&saved.dir).unwrap_or(saved.dir);
        let job = self.cleanup_of(dir.join(SOURCES_DIR), dir, kept, false);
        self.project_cleanup.start(job);
    }

    /// 自分のセッションの `sources\` の掃除を始める。 終了の 1 段目の後は始めない。
    fn start_session_cleanup(&mut self) {
        if self.session_cleanup.take_wanted().is_none() {
            return;
        }
        let Some(autosave) = &self.autosave else {
            return;
        };
        if autosave.is_closing() {
            return;
        }
        let (Some(session), Some(last)) = (autosave.locked_folder(), autosave.last_sources())
        else {
            return;
        };
        let mut kept = self.referenced_now();
        kept.extend(last.referenced.iter().copied());
        // 読む場所がプロジェクトだと自動保存が書いた後は、セッションの写しは要らない。 保存の前に始めた自動保存
        // (場所がプロジェクトでない) と、その後に読む場所が替わった音源は残す
        if let Some(project) = &last.project_path {
            for source in &last.places {
                let target = source_file_path(project, &source.hash);
                let still_there = self
                    .registry
                    .get(&source.hash)
                    .is_some_and(|now| same_folder(&now.path, &target));
                if still_there && same_folder(&source.path, &target) {
                    kept.remove(&source.hash);
                }
            }
        }
        // 書いている途中の自動保存が参照するものと、始める前に取った印は、上で外したものでも残す。 この掃除の間に
        // 版から外れても、その自動保存の後の復旧で要る。 印は、掃除の最中にトラックを加えて捨てることがある
        kept.extend(autosave.in_flight_sources());
        kept.extend(self.holds.held_sources());
        let session = std::path::absolute(session).unwrap_or_else(|_| session.to_path_buf());
        let folder = session.join(SOURCES_DIR);
        let job = self.cleanup_of(folder.clone(), folder, kept, true);
        self.session_cleanup.start(job);
    }

    // ---- 参照切れと再リンク ----

    /// 参照切れのソースの状態。 参照切れでない (サンプルを用意できた) か、登録していなければ `None`。
    pub fn missing_source(&self, hash: &SourceHash) -> Option<MissingKind> {
        self.registry.missing(hash).cloned()
    }

    /// 参照切れのソース `hash` を、`path` のファイルに再リンクするジョブを始める。 ファイルの内容のハッシュを
    /// 計算して `hash` と比べ、一致すれば f003 の読み込みと同じ仕組みでサンプルを用意する。 一致しなければ、その時点で
    /// ジョブを終える。 参照切れでないソース (登録していないものを含む) と、すでに同じソースの再リンクのジョブが
    /// 実行中のソースは、始めず `None`。
    ///
    /// 完了すると `poll` が、ソースのパスを `path` に変え (Undo/Redo の対象外)、そのソースを使うすべてのトラックを
    /// 鳴らし、`RelinkCompleted` を返す。 以後は未保存の変更あり。 キャンセルしたジョブは何も変えない。
    pub fn start_relink(&mut self, hash: SourceHash, path: PathBuf) -> Option<JobId> {
        if self.registry.missing(&hash).is_none() || self.relink_running(&hash) {
            return None;
        }
        let job = RelinkJob::new(
            hash,
            path,
            self.config.cache_dir.clone(),
            self.load_env(),
            &self.files_in_use,
        );
        Some(self.start_job(job))
    }

    /// 書き出しのジョブがあるか。 キャンセルを要求したジョブも、結果を受け取るまでは数える。
    pub(crate) fn export_running(&self) -> bool {
        self.host.has_kind(JobKind::Export)
    }

    /// ソース `hash` の再リンクのジョブが実行中か (終わったジョブも、`poll` が結果を受け取るまでは実行中に数える)。
    pub fn relink_running(&self, hash: &SourceHash) -> bool {
        self.host.any_of::<RelinkJob>(|job| job.hash() == *hash)
    }

    /// 参照切れのソースのパスを変えて、サンプルを用意できた (再リンクが完了した) ときの後始末。 再リンクの回数を
    /// 数え (未保存の変更の判定)、そのソースを使うトラックが鳴るよう、再生用スナップショットを作り直す。
    fn source_relinked(&mut self, hash: SourceHash) {
        self.relink_count += 1;
        // 版は変わらない (失敗したレンダリングのキーは忘れない)。 参照切れで再生用の入力を持たなかったトラックだけが、
        // 新しく入力を持つ
        self.rebuild_playback();
        // そのソースを使う、解析結果のないボーカルを自動で解析する
        self.auto_analyze_tracks(|track| track.source == hash);
        // 再リンクしたソースの組は、以前に失敗していても、もう一度求める
        self.pitch_marks_failed
            .retain(|(source, _)| *source != hash);
        self.start_missing_pitch_marks(Some(hash));
    }

    /// 使用中とする音源の場所: 登録簿のすべての音源の場所と、読み込み・再リンクに成功したファイルの場所。
    pub(crate) fn source_places(&self) -> Vec<PathBuf> {
        let mut places: Vec<PathBuf> = self
            .registry
            .all_sources()
            .into_iter()
            .map(|source| source.path)
            .collect();
        for path in &self.loaded_paths {
            if !places.contains(path) {
                places.push(path.clone());
            }
        }
        places
    }

    /// 使用中の音源の一覧に、今の場所を写す。 登録簿か `loaded_paths` を変えた直後に呼ぶ。
    fn publish_source_places(&self) {
        self.files_in_use.set_registered(self.source_places());
        self.places.replace(&self.registry, &self.loaded_paths);
    }

    /// 読み込みか再リンクに成功したファイルの場所を覚えて、一覧に写す。
    fn keep_loaded_path(&mut self, path: PathBuf) {
        if !self.loaded_paths.contains(&path) {
            self.loaded_paths.push(path);
        }
        self.publish_source_places();
    }

    // ---- 分離の結果の受け口 (f223) ----

    /// 分離の結果と一時ファイルの受け口。 自動保存のセッションのフォルダと `session.lock` がなければ `None`
    /// (分離を始める前に尋ねる)。
    pub(crate) fn generated_intake(&self) -> Option<GeneratedIntake> {
        let folder = self.autosave.as_ref()?.locked_folder()?;
        Some(GeneratedIntake::new(
            folder,
            self.config.cache_dir.clone(),
            self.load_env(),
            self.holds.clone(),
            self.places.clone(),
        ))
    }

    /// `GeneratedIntake::place` の結果を登録する。 `None` は、「今あるものを使う」結果で、その登録がもうない
    /// (差し替えた後の) とき。 新しく置いた結果は、差し替えた後の登録簿にも登録する (そのため、分離のジョブは差し替えで
    /// キャンセルする)。
    #[must_use = "印を捨てると、音源はすぐに掃除から守られなくなる"]
    pub(crate) fn accept_placed(&mut self, placed: PlacedSource) -> Option<AcceptedSource> {
        let (content, hold) = placed.into_parts();
        let hash = match content {
            Placed::Existing(hash) => hash,
            Placed::New { source, pcm, peaks } => {
                let hash = source.hash;
                if self.registry.get(&hash).is_none() {
                    // 未保存の変更は、続くトラックの追加が作る
                    self.registry.register(source, pcm, peaks);
                    self.publish_source_places();
                } else {
                    let repaired = self.registry.adopt_generated(source, pcm, peaks);
                    self.publish_source_places();
                    if repaired {
                        self.source_relinked(hash);
                    } else {
                        self.relink_count += 1;
                    }
                }
                hash
            }
        };
        self.keep_from_running_cleanups(hash);
        let source = self.registry.get(&hash)?.clone();
        Some(AcceptedSource {
            source,
            _hold: hold,
        })
    }

    /// 完了した再リンクの回数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn relink_count_for_test(&self) -> u64 {
        self.relink_count
    }

    /// ワーカーが読む登録簿の写しの、`hash` の音源 (テスト用)。
    #[cfg(test)]
    pub(crate) fn registered_place_for_test(
        &self,
        hash: &SourceHash,
    ) -> Option<crate::source_holds::RegisteredPlace> {
        self.places.get(hash)
    }

    /// 掃除から守る印の一覧 (テスト用)。
    #[cfg(test)]
    pub(crate) fn source_holds_for_test(&self) -> SourceHolds {
        self.holds.clone()
    }

    // ---- ジョブの結果の反映 (`JobDefinition::apply` が呼ぶ) ----

    /// 読み込みの完了を反映する: ソースを登録し、`role` のトラックを加える。 ドラッグの最中は、ソースの登録だけを
    /// 済ませ、追加は commit の後に適用する。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn complete_load(
        &mut self,
        role: TrackRole,
        file_name: &str,
        source: vox_model::Source,
        pcm: vox_io::PcmMap,
        peaks: WaveformPeaks,
        registered: Option<CheckedPlace>,
        events: &mut Vec<SessionEvent>,
    ) {
        let hash = source.hash;
        // 参照切れのソースと同じハッシュなら、再リンクと同じ扱い (パスを変え、共有するトラックを鳴らす)
        let path = source.path.clone();
        let relinked = self.registry.register_or_relink(source, pcm, peaks);
        if !relinked {
            self.read_from_loaded_file(hash, &path, registered.as_ref());
        }
        self.keep_loaded_path(path);
        // 読んだファイルが今の読む場所なら、場所は替わらない。 動いている掃除に消されないようにする
        self.keep_from_running_cleanups(hash);
        if relinked {
            self.source_relinked(hash);
        }
        let add = Command::AddTrack {
            role,
            source: hash,
            name: track_name_from_file_name(file_name),
        };
        if self.transaction.is_some() {
            // ドラッグの最中は、ソースの登録だけを済ませ、追加は commit の後に適用する
            self.pending_commands.push(add);
            return;
        }
        let added = self.apply_now(&add);
        // 読み込みのファイル名から作る名前は空にならず、ソースは登録したばかりのため、追加は必ず成功する
        debug_assert!(added, "読み込みの完了によるトラックの追加は必ず成功する");
        // 追加の出来事 (`apply_now` が積む) を、ほかのジョブの結果との順番を保って返す
        events.append(&mut self.deferred_events);
    }

    /// 登録している中に置く音源と同じ内容を読み込んだ。 読む場所にファイルがないか (`checked` はワーカーが調べた場所と
    /// 有無)、どの版も保留したコマンドもその音源を参照していなければ、読む場所を読み込んだ `loaded` に替える。
    /// 参照していないときも替えるのは、掃除で消えたか、消える途中のことがあるため。 呼び出し元が一覧に写す。
    fn read_from_loaded_file(
        &mut self,
        hash: SourceHash,
        loaded: &Path,
        checked: Option<&CheckedPlace>,
    ) {
        let Some(source) = self.registry.get(&hash) else {
            return;
        };
        if source.generated.is_none() {
            return;
        }
        let current = source.path.clone();
        if same_folder(&current, loaded) {
            return;
        }
        let gone = checked.is_some_and(|checked| !checked.exists && checked.path == current);
        if (gone || !self.is_referenced(&hash))
            && self
                .registry
                .set_place(&hash, &current, loaded.to_path_buf())
        {
            self.relink_count += 1;
        }
    }

    /// 編集履歴のどれかの版か、保留したトラックの追加が、音源 `hash` を使うか。
    fn is_referenced(&self, hash: &SourceHash) -> bool {
        let in_history = self
            .history
            .versions()
            .iter()
            .any(|version| version.tracks().iter().any(|track| track.source == *hash));
        in_history
            || self.pending_commands.iter().any(
                |command| matches!(command, Command::AddTrack { source, .. } if source == hash),
            )
    }

    /// 再リンクの完了を反映する: 「音声を読み込む」でこのソースの参照切れが解消済みなら、パスを変えない。
    pub(crate) fn complete_relink(
        &mut self,
        source: vox_model::Source,
        pcm: vox_io::PcmMap,
        peaks: WaveformPeaks,
        events: &mut Vec<SessionEvent>,
    ) {
        let hash = source.hash;
        let path = source.path.clone();
        let relinked = self.registry.relink(source, pcm, peaks);
        // 参照切れが先に解けていてパスを変えなくても、読んだファイルは使用中にする
        self.keep_loaded_path(path.clone());
        if relinked {
            self.source_relinked(hash);
            events.push(SessionEvent::RelinkCompleted { hash, path });
        }
    }

    /// 開くジョブの完了を反映する: 差し替えを保留する (保存の最中と差し替えの保留中は、その後に差し替える)。
    /// 復旧のジョブなら、元のプロジェクトのパスを持たせる。
    pub(crate) fn stage_opened_project(
        &mut self,
        id: JobId,
        bundle: Box<OpenedBundle>,
        request: OpenRequest,
    ) {
        let recovered = self
            .recovery
            .as_ref()
            .filter(|recovery| recovery.job == id)
            .map(|recovery| recovery.leftover.project_path.clone());
        self.pending_replacement = Some(PendingReplacement {
            bundle,
            request,
            recovered,
        });
    }

    /// 開くジョブの失敗を反映する。 復旧のジョブなら、`keep_folder` のとき元のセッションのフォルダを残す
    /// (そうでなければ壊れたものとして消す)。
    pub(crate) fn open_failed(
        &mut self,
        id: JobId,
        dir: PathBuf,
        failure: ProjectOpenFailure,
        keep_folder: bool,
        events: &mut Vec<SessionEvent>,
    ) {
        if self.is_recovery_job(id) {
            self.recovery_failed(failure, dir, keep_folder, events);
        } else {
            events.push(SessionEvent::ProjectOpenFailed { path: dir, failure });
        }
    }

    /// キャンセルを要求した開くジョブの結果を捨てた。 読み直しに替えたジョブなら、その印を外す。
    /// 復旧のジョブなら、復旧のキャンセルの扱いにする。
    pub(crate) fn open_job_discarded(&mut self, id: JobId) {
        self.superseded_opens.retain(|&superseded| superseded != id);
        if self.is_recovery_job(id) {
            self.recovery_cancelled();
        }
    }

    // ---- テスト・診断用 ----

    /// ストリームを開く試みの回数。
    pub fn output_open_attempts(&self) -> usize {
        self.playback.open_attempts()
    }

    /// 送ったすべてのオーディオの要求の結果と、設定の書き込みが終わるまで待つ。
    ///
    /// テスト専用 (vox-app のテストが使うため公開している)。 30 秒待っても終わらなければ、パニックする。
    /// 画面の処理の中では呼ばない。
    #[doc(hidden)]
    pub fn wait_audio_idle(&mut self) {
        self.playback.wait_audio_idle();
    }

    /// 再生用スナップショットを作ったレンダリングの回数。
    pub fn render_count(&self) -> u64 {
        self.playback.render_count()
    }

    /// レンダリングキャッシュにセグメントがあるソースの集合 (vox-core のテスト用)。
    #[cfg(test)]
    pub(crate) fn cached_render_sources(&self) -> std::collections::HashSet<vox_model::SourceHash> {
        self.playback.cached_render_sources()
    }

    /// エンジンの操作口 (vox-core のテスト用)。 送ったメッセージの数え方や異常の検出を崩すため、
    /// テスト以外には公開しない。
    #[cfg(test)]
    pub fn engine_handle(&self) -> &EngineHandle {
        self.playback.engine_handle()
    }

    /// トランザクションの仮の版を `draft` にして、再生に知らせる (テスト用。 仮の版を直接作る)。
    #[cfg(test)]
    pub(crate) fn set_transaction_draft_for_test(&mut self, draft: Document) {
        self.replace_transaction_draft(Arc::new(draft), ResamplerPolicy::Build);
    }

    /// 編集履歴のすべての版 (古い順) と、現在の版の位置 (テスト用)。
    #[cfg(test)]
    pub(crate) fn history_parts(&self) -> (Vec<Arc<Document>>, usize) {
        (self.history.versions().to_vec(), self.history.position())
    }

    /// 共通の部品のジョブの一覧 (テスト用)。
    #[cfg(test)]
    pub(crate) fn job_host(&mut self) -> &mut JobHost {
        &mut self.host
    }

    #[cfg(test)]
    pub(crate) fn playback(&self) -> &Playback {
        &self.playback
    }

    /// 再生の計画が、前の計画のレンダリングのキーを使い回すかを切り替える (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_key_reuse_for_test(&mut self, reuse: bool) {
        self.playback.set_key_reuse(reuse);
    }

    /// 開始位置のドラッグの更新で、リサンプラーを使い回すかを切り替える (テスト用。 偽なら今までどおり毎回作る)。
    #[cfg(test)]
    pub(crate) fn set_resampler_reuse_for_test(&mut self, enabled: bool) {
        self.playback.set_resampler_reuse(enabled);
    }

    /// 流れのリサンプラーを、エンジンに送らずに渡し済みと記録する (テスト用。 UI の記録とエンジンの食い違いを作る)。
    #[cfg(test)]
    pub(crate) fn claim_delivered_for_test(
        &mut self,
        track: TrackId,
        layer: vox_engine::StreamLayer,
    ) {
        self.playback.claim_delivered(track, layer);
    }

    /// レンダリングに使う `VoiceRenderer` を差し替える (テスト用。 次のジョブから効く)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_voice_renderer_for_test(&mut self, renderer: Arc<dyn vox_render::VoiceRenderer>) {
        self.playback.set_voice_renderer(renderer);
    }

    /// レンダリングに使う 3 種のレンダラーを差し替える (テスト用。 次のジョブから効く)。
    #[cfg(test)]
    pub(crate) fn set_renderers_for_test(&mut self, renderers: crate::render_work::Renderers) {
        self.playback.set_renderers(renderers);
    }

    /// ソース `hash` の再リンクが完了したときの後始末を行う (テスト用。 参照切れの状態は作らない)。
    #[cfg(test)]
    pub(crate) fn source_relinked_for_test(&mut self, hash: vox_model::SourceHash) {
        self.source_relinked(hash);
    }

    /// ワーカープール (解析とレンダリングが共有する) のスレッドの数を決める (テスト用。 最初のジョブを出す前に呼ぶ)。
    #[cfg(test)]
    pub(crate) fn set_worker_threads_for_test(&mut self, threads: usize) {
        let pool = WorkerPool::with_threads(threads);
        self.pool = Arc::clone(&pool);
        self.playback.set_worker_pool(pool);
    }

    /// レンダリング結果のキャッシュの容量 (バイト) を替える (テスト用。 キャッシュは空になる)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_render_cache_capacity_for_test(&mut self, bytes: usize) {
        self.playback.set_render_cache_capacity(bytes);
    }

    /// これまでに出したレンダリングのジョブの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn render_jobs_started_for_test(&self) -> u64 {
        self.playback.render_jobs_started()
    }

    /// レンダリングのジョブの結果を受けた回数 (テスト用。 受けた結果の反映は、受けた `poll` の中で終わっている)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn render_results_received_for_test(&self) -> u64 {
        self.playback.render_results_received()
    }

    /// 今のドキュメントの版で失敗したレンダリングの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn render_failures_for_test(&self) -> usize {
        self.playback.render_failures()
    }

    /// 再生に、ドキュメントが `old` から `new` に変わったと知らせる (テスト用。 履歴は変えない)。
    #[cfg(test)]
    pub(crate) fn notify_playback_for_test(&mut self, old: &Document, new: &Document) {
        let inputs = self.render_stores.inputs();
        self.playback
            .document_changed(old, new, &self.registry, &inputs);
    }
}

impl Drop for Session {
    /// 実行中のジョブにキャンセルを要求する (待たない)。
    fn drop(&mut self) {
        self.host.cancel_all();
    }
}
