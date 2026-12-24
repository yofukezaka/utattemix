//! プロジェクトの保存のワーカー、開くジョブ、同じフォルダの保存と読み取りの排他。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use vox_io::project::{
    HistoryData, Migrations, OpenError, ProjectData, SaveError, read_project,
    read_project_analysis, read_project_pitch_marks, write_project_with_analysis,
};
use vox_io::{
    FileOps, Flow, LoadEnv, LoadError, LoadObserver, LoadOutcome, LoadRequest, PcmPin, Stage,
    load_source_expecting,
};
use vox_model::{
    AnalysisFrames, Document, PitchMarks, PitchMarksHash, Source, SourceHash, ViewSettings,
    VocalAlignment,
};

use crate::analysis_store::AnalysisStore;
use crate::files_in_use::{FilesInUse, ReadingGuard};
use crate::job::{
    JobContext, JobDefinition, JobId, JobKind, JobOutcome, StageProgress, file_name_of,
};
use crate::peaks::WaveformPeaks;
use crate::pitch_mark_store::PitchMarkStore;
use crate::registry::{MissingKind, SourceRegistry};
use crate::session::{Session, SessionEvent};
use crate::vocal_alignment_store::VocalAlignmentStore;

/// プロジェクトを開けなかった理由の種類。 ユーザー向けの文は vox-app が組み立てる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectOpenFailure {
    /// 選んだフォルダの名前が `.voxproj` で終わらない (開くジョブは始めない)。
    NotProjectFolderName,
    /// プロジェクトとして開けない (`project.json` がない・壊れている・不正)。
    CannotOpen,
    /// アプリより新しい版で保存されている。
    NewerVersion,
    /// プロジェクトのフォルダそのものがない。
    FolderNotFound,
    /// 復旧するセッションの `project.json` を読めない (自動保存のデータが壊れている)。 復旧の開くジョブだけが返す。
    RecoveryBroken,
}

/// 開くジョブが用意した、差し替える中身。
pub(crate) struct OpenedBundle {
    pub(crate) document: Document,
    /// `None` は「編集履歴を読み込めなかった」。
    pub(crate) history: Option<HistoryData>,
    pub(crate) view: ViewSettings,
    pub(crate) registry: SourceRegistry,
    /// 読んだ解析のフレームの値 (差し替えた後のドキュメントと編集履歴が参照するもの)。
    pub(crate) analysis: AnalysisStore,
    /// 読んだピッチマーク (使えたファイルだけ)。
    pub(crate) pitch_marks: PitchMarkStore,
    /// 読んだ歌い出しを試した結果。
    pub(crate) vocal_alignments: VocalAlignmentStore,
    /// 開くプロジェクトの音源を使用中にする印。 `install` が登録の一覧を替えるまで持つ。
    pub(crate) reading: Vec<ReadingGuard>,
}

// ---- 同じフォルダの排他 ----

/// 排他の鍵。 絶対パスを、英字の大文字・小文字を区別せずに比べるための文字列にする。
pub(crate) fn folder_key(dir: &Path) -> String {
    let absolute = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    // 末尾の区切りなどの違いをなくす
    let normalized: PathBuf = absolute.components().collect();
    normalized.to_string_lossy().to_lowercase()
}

/// 2 つのパスが同じフォルダか (絶対パスを、大文字・小文字を区別せずに比べる)。
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    folder_key(a) == folder_key(b)
}

struct FolderLocks {
    held: Mutex<Vec<String>>,
    released: Condvar,
}

static FOLDER_LOCKS: FolderLocks = FolderLocks {
    held: Mutex::new(Vec::new()),
    released: Condvar::new(),
};

/// フォルダの排他を持っている間だけ生きる印。 捨てると手放す。
pub(crate) struct FolderGuard {
    key: String,
}

/// フォルダの排他を取る。 同じフォルダを別のワーカーが持っていれば、手放すまで待つ (待つのはワーカーで、UI ではない)。
pub(crate) fn lock_folder(dir: &Path) -> FolderGuard {
    let key = folder_key(dir);
    let mut held = FOLDER_LOCKS.held.lock().unwrap_or_else(|e| e.into_inner());
    while held.contains(&key) {
        held = FOLDER_LOCKS
            .released
            .wait(held)
            .unwrap_or_else(|e| e.into_inner());
    }
    held.push(key.clone());
    FolderGuard { key }
}

impl Drop for FolderGuard {
    fn drop(&mut self) {
        let mut held = FOLDER_LOCKS.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(position) = held.iter().position(|key| *key == self.key) {
            held.remove(position);
        }
        drop(held);
        FOLDER_LOCKS.released.notify_all();
    }
}

// ---- 保存 ----

/// 保存のワーカーに渡す、保存を始めた時点の写し。
pub(crate) struct SaveJob {
    /// 保存先 (`.voxproj` を付けた後)。
    pub(crate) dir: PathBuf,
    /// 保存を始めた時点のプロジェクトのパス。 別の既存のプロジェクトへの保存かの判定に使う。
    pub(crate) current_project: Option<PathBuf>,
    pub(crate) confirm_overwrite: bool,
    /// 編集履歴のすべての版 (古い順) と、現在の版の位置。 現在の版は最後に commit した版。
    pub(crate) versions: Vec<Arc<Document>>,
    pub(crate) position: usize,
    /// ソースの登録簿の全ソース (各ソースのパスを含む。 保存を始めた時点の写し)。
    pub(crate) registry_sources: Vec<Source>,
    /// 編集履歴のどれかの版が参照する解析のフレームの値 (保持の場所から `Arc` を複製しただけ。 エンコードはワーカー)。
    pub(crate) analysis: Vec<Arc<AnalysisFrames>>,
    /// 編集履歴のどれかの版が参照する組のピッチマーク (保持の場所から `Arc` を複製しただけ。 エンコードはワーカー。
    /// `PitchMarksHash` の昇順)。
    pub(crate) pitch_marks: Vec<(Arc<PitchMarks>, PitchMarksHash)>,
    /// 編集履歴のどれかの版にある組の、歌い出しを試した結果 (トラックの識別子、音源のハッシュの順)。
    pub(crate) vocal_alignments: Vec<VocalAlignment>,
    pub(crate) view: ViewSettings,
    /// 相対パスを絶対パスにする基準のフォルダ (保存を始めた時点のカレントディレクトリ)。
    pub(crate) base_dir: PathBuf,
    pub(crate) fs: Arc<dyn FileOps>,
    /// 書くスキーマバージョン (`Migrations::current_version`)。
    pub(crate) schema_version: u32,
}

/// 保存のワーカーの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    Saved,
    Failed(SaveError),
    /// 保存先に別のプロジェクトがある。 何も書いていない。
    NeedsConfirmation,
}

/// 保存の本体 (ワーカースレッドで動く)。
pub(crate) fn run_save(job: SaveJob) -> SaveOutcome {
    // 保存するのは最後に commit した版 (トランザクションの仮の版ではない)
    let (data, history) = build_project_data(
        &job.versions,
        job.position,
        &job.registry_sources,
        &job.pitch_marks,
        &job.vocal_alignments,
        job.view,
        &job.base_dir,
    );

    let _guard = lock_folder(&job.dir);
    let replaces_another_project = !job.confirm_overwrite
        && job.fs.exists(&job.dir.join("project.json"))
        && !job
            .current_project
            .as_deref()
            .is_some_and(|current| same_folder(current, &job.dir));
    if replaces_another_project {
        return SaveOutcome::NeedsConfirmation;
    }
    match write_project_with_analysis(
        &job.dir,
        &data,
        &history,
        &job.analysis,
        &job.pitch_marks,
        job.fs.as_ref(),
        job.schema_version,
    ) {
        Ok(()) => SaveOutcome::Saved,
        Err(error) => SaveOutcome::Failed(error),
    }
}

/// 保存・自動保存が書くドキュメントと編集履歴を、編集履歴の版 (古い順) と現在の版の位置から作る。
/// 保存するソースは、編集履歴のどれかの版のトラックが参照するもの (`registry_sources` の写しから)。
/// `project.json` の `pitch_marks` には、`pitch_marks` のファイルのハッシュを渡された順に並べる。
/// `vocal_alignments` には、試した結果を渡されたとおりに書く。
pub(crate) fn build_project_data(
    versions: &[Arc<Document>],
    position: usize,
    registry_sources: &[Source],
    pitch_marks: &[(Arc<PitchMarks>, PitchMarksHash)],
    vocal_alignments: &[VocalAlignment],
    view: ViewSettings,
    base_dir: &Path,
) -> (ProjectData, HistoryData) {
    let document = versions
        .get(position)
        .map(|version| (**version).clone())
        .unwrap_or_default();
    let history = HistoryData {
        versions: versions.iter().map(|version| (**version).clone()).collect(),
        current: position,
    };
    let data = ProjectData {
        sources: referenced_sources(versions, registry_sources, base_dir),
        document,
        view,
        pitch_marks: pitch_marks.iter().map(|(_, hash)| *hash).collect(),
        vocal_alignments: vocal_alignments.to_vec(),
    };
    // `write_project_with_analysis` の前提: `history.bin` の `versions[current]` と `project.json` の `document` は同じ内容
    debug_assert!(history.current < history.versions.len());
    debug_assert!(history.versions[history.current] == data.document);
    (data, history)
}

/// 編集履歴のどれかの版のトラックが参照するソース (登録簿の写しから。 古い版から順に、初めて参照した順)。
/// 相対パスは `base_dir` を基準にした絶対パスにする。
fn referenced_sources(
    versions: &[Arc<Document>],
    registry_sources: &[Source],
    base_dir: &Path,
) -> Vec<Source> {
    let mut hashes: Vec<SourceHash> = Vec::new();
    for version in versions {
        for track in version.tracks() {
            if !hashes.contains(&track.source) {
                hashes.push(track.source);
            }
        }
    }
    hashes
        .iter()
        .filter_map(|hash| {
            let found = registry_sources.iter().find(|source| source.hash == *hash);
            // 履歴のトラックが参照するソースは、必ず登録簿にある (読み込みの失敗した参照切れも登録する)
            debug_assert!(
                found.is_some(),
                "登録簿にないソースを参照している: {hash:?}"
            );
            found
        })
        .map(|source| {
            let mut source = source.clone();
            if source.path.is_relative() {
                let joined = base_dir.join(&source.path);
                source.path = std::path::absolute(&joined).unwrap_or(joined);
            }
            source
        })
        .collect()
}

// ---- 開く ----

/// 開くジョブの進捗の整数。 処理済みの割合は (F + s1 + … + sN) ÷ (N + 1)。 F は `.bak` の復元と `project.json`・
/// `history.bin` の読み取りが終わったら 1 (段階 0)。 si はソースのハッシュ・デコード・ピークの 3 段階の割合の
/// 平均で、参照切れと決まったら 1 (段階 `1 + 3 × (i - 1)` から 3 つ)。 整数は × 100 の小数部を切り捨てた値で、
/// `JobContext::finish` までは 99 を超えない。 100 は `finish` だけが出す。
///
/// 元の式の演算の順を保つため、段階の重み (`StageProgress::weight`) は使わない。 宣言した重み (読み取り 1、各ソースの
/// 3 段階が 1/3 ずつ) と数学的には同じ値になる。 判断の記録は
/// `docs/thoughts/2026-12-11-f016-percent-formula-per-definition.md`。
pub(crate) fn open_percent(stages: &[StageProgress]) -> u8 {
    let file = stages.first().map_or(0.0, |stage| stage.fraction);
    let sources = stages.get(1..).unwrap_or(&[]);
    let count = (sources.len() / 3) as f64;
    let done: f64 = sources
        .chunks(3)
        .map(|chunk| chunk.iter().map(|stage| stage.fraction).sum::<f64>() / 3.0)
        .sum();
    let ratio = (file + done) / (count + 1.0);
    // 浮動小数点の誤差で 1 下がらないよう、ごく小さい値を足してから切り捨てる
    ((ratio * 100.0 + 1e-9).floor().clamp(0.0, 99.0)) as u8
}

/// 開くジョブの結果。
pub(crate) enum OpenOutput {
    /// 完了した。
    Opened(Box<OpenedBundle>),
    /// 読み取りに失敗した。
    Failed(ProjectOpenFailure),
    /// キャンセルで止まった。
    Cancelled,
    /// ワーカーが panic したか、スレッドを作れなかった (読み取りの失敗ではない)。
    Aborted,
}

/// プロジェクトを開くジョブ。 `dir` は開くフォルダ、`name` はステータス表示の行の名前。
pub(crate) struct OpenJob {
    dir: PathBuf,
    name: String,
    cache_dir: PathBuf,
    env: LoadEnv,
    migrations: Migrations,
    files_in_use: FilesInUse,
}

impl OpenJob {
    pub(crate) fn new(
        dir: PathBuf,
        name: String,
        cache_dir: PathBuf,
        env: LoadEnv,
        migrations: Migrations,
        files_in_use: &FilesInUse,
    ) -> OpenJob {
        OpenJob {
            dir,
            name,
            cache_dir,
            env,
            migrations,
            files_in_use: files_in_use.clone(),
        }
    }

    /// 音源 `hash` の `.pcm` の保護を取る。
    fn pin(&self, hash: SourceHash) -> PcmPin {
        self.env.pins.pin(&self.cache_dir, hash)
    }

    /// ステータス表示の行の名前を、フォルダの名前にする。
    pub(crate) fn name_of(dir: &Path) -> String {
        file_name_of(dir)
    }
}

impl JobDefinition for OpenJob {
    type Output = OpenOutput;

    fn kind(&self) -> JobKind {
        JobKind::OpenProject
    }

    fn row_name(&self) -> String {
        self.name.clone()
    }

    fn log_path(&self) -> &Path {
        &self.dir
    }

    fn thread_prefix(&self) -> &'static str {
        "open-job"
    }

    /// 読み取り (重み 1)。 読み取りの後に、ソースごとの 3 段階 (重みの和が 1) を足す。
    fn stages(&self) -> Vec<f64> {
        vec![1.0]
    }

    fn percent(&self, stages: &[StageProgress]) -> u8 {
        open_percent(stages)
    }

    fn run(&self, ctx: &JobContext) -> OpenOutput {
        if ctx.is_cancelled() {
            return OpenOutput::Cancelled;
        }
        // `.bak` の復元と読み取り (`analysis\` のファイルを含む) は、同じフォルダの保存の手順 1〜4 と同時に行わない。
        // 解析結果のファイルの読み取りに進捗の刻みは足さない (進捗の式と段階を保つ)
        let read = {
            let _guard = lock_folder(&self.dir);
            read_project(&self.dir, self.env.fs.as_ref(), &self.migrations).map(|mut opened| {
                // 開くプロジェクトの音源は、まだ読み込んでいないものも含めて、ここから使用中にする
                let reading: Vec<ReadingGuard> = opened
                    .project
                    .sources
                    .iter()
                    .map(|source| self.files_in_use.reading(&source.path))
                    .collect();
                let load = read_project_analysis(&self.dir, &mut opened, self.env.fs.as_ref());
                // 解析結果のファイルの後に、ピッチマークのファイルを読む (捨てても `opened` は変えない)
                let pitch_marks =
                    read_project_pitch_marks(&self.dir, &opened, self.env.fs.as_ref());
                (opened, load, pitch_marks, reading)
            })
        };
        let (opened, analysis_load, pitch_marks_load, reading) = match read {
            Ok(read) => read,
            Err(OpenError::CannotOpen) => {
                return OpenOutput::Failed(ProjectOpenFailure::CannotOpen);
            }
            Err(OpenError::NewerVersion) => {
                return OpenOutput::Failed(ProjectOpenFailure::NewerVersion);
            }
            Err(OpenError::FolderNotFound) => {
                return OpenOutput::Failed(ProjectOpenFailure::FolderNotFound);
            }
        };
        if ctx.is_cancelled() {
            return OpenOutput::Cancelled;
        }
        // ソースの数が決まったので、ソースごとの 3 段階を足してから、読み取りの割合を 1 にする
        // (逆にすると、段階を足す前の整数が 99 になる)
        let sources = &opened.project.sources;
        // すべての音源の `.pcm` を、`run` が戻るまで掃除から守る (まだ読み込んでいない音源も含む)
        let _held_pins: Vec<PcmPin> = sources.iter().map(|source| self.pin(source.hash)).collect();
        let first_stage = ctx.add_stages(&vec![1.0 / 3.0; sources.len() * 3]);
        ctx.report(0, 1.0);

        let mut registry = SourceRegistry::new();
        for (index, source) in sources.iter().enumerate() {
            if ctx.is_cancelled() {
                return OpenOutput::Cancelled;
            }
            let base = first_stage + index * 3;
            let path = source.path.clone();
            // 絶対パスでないパスは、ファイルを探さずに、ファイルがない場合と同じ参照切れにする
            if !path.is_absolute() {
                registry.register_missing(
                    source.clone(),
                    MissingKind::NotFound { path },
                    self.pin(source.hash),
                );
                report_missing(ctx, base);
                continue;
            }
            let request = LoadRequest {
                path: path.clone(),
                cache_dir: self.cache_dir.clone(),
                job_id: ctx.id().0,
                pcm_created: ctx.cache_grew(),
            };
            let observer = ctx.observer(base);
            match load_source_expecting(&request, &self.env, &observer, Some(source.hash)) {
                Ok(LoadOutcome::Cancelled) => return OpenOutput::Cancelled,
                Ok(LoadOutcome::HashMismatch { .. }) => {
                    registry.register_missing(
                        source.clone(),
                        MissingKind::HashMismatch { path },
                        self.pin(source.hash),
                    );
                    report_missing(ctx, base);
                }
                Ok(LoadOutcome::Loaded {
                    info,
                    pcm,
                    touch_failed,
                    ..
                }) => {
                    if touch_failed {
                        tracing::warn!(path = %source.path.display(), "cache file time not updated");
                    }
                    // ピークの段階の開始を通知する (ここで止められる)
                    if observer.progress(Stage::Peaks, 0.0) == Flow::Cancel {
                        return OpenOutput::Cancelled;
                    }
                    match WaveformPeaks::build(pcm.samples(), info.channels, &observer) {
                        // サンプルレート・チャンネル数・フレーム数は、用意で得た値を使う
                        Some(peaks) => registry.register(info, pcm, peaks),
                        None => return OpenOutput::Cancelled,
                    }
                }
                Err(LoadError::NotFound { .. }) => {
                    registry.register_missing(
                        source.clone(),
                        MissingKind::NotFound { path },
                        self.pin(source.hash),
                    );
                    report_missing(ctx, base);
                }
                Err(_) => {
                    registry.register_missing(
                        source.clone(),
                        MissingKind::Unreadable { path },
                        self.pin(source.hash),
                    );
                    report_missing(ctx, base);
                }
            }
        }
        if ctx.is_cancelled() {
            return OpenOutput::Cancelled;
        }
        let bundle = OpenedBundle {
            document: opened.project.document,
            history: opened.history,
            view: opened.project.view,
            registry,
            analysis: AnalysisStore::from_load(analysis_load),
            pitch_marks: PitchMarkStore::from_load(pitch_marks_load),
            vocal_alignments: VocalAlignmentStore::from_load(opened.project.vocal_alignments),
            reading,
        };
        ctx.finish();
        OpenOutput::Opened(Box::new(bundle))
    }

    fn on_panic(&self) -> OpenOutput {
        OpenOutput::Aborted
    }

    fn on_spawn_failed(&self) -> OpenOutput {
        OpenOutput::Aborted
    }

    fn outcome(&self, output: &OpenOutput) -> JobOutcome {
        match output {
            OpenOutput::Opened(_) => JobOutcome::Completed,
            OpenOutput::Failed(failure) => JobOutcome::Failed(format!("{failure:?}")),
            OpenOutput::Aborted => JobOutcome::Failed("ProjectAborted".to_string()),
            OpenOutput::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn apply(
        &self,
        id: JobId,
        output: OpenOutput,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        let dir = self.dir.clone();
        match output {
            OpenOutput::Opened(bundle) => session.stage_opened_project(id, bundle, dir),
            // アプリより新しい版のときだけ、復旧の元のセッションのフォルダを残す
            OpenOutput::Failed(failure) => {
                let keep_folder = failure == ProjectOpenFailure::NewerVersion;
                session.open_failed(id, dir, failure, keep_folder, events);
            }
            // 読み取りの失敗ではないので、復旧の元のセッションのフォルダは消さずに残す
            OpenOutput::Aborted => {
                session.open_failed(id, dir, ProjectOpenFailure::CannotOpen, true, events);
            }
            OpenOutput::Cancelled => {}
        }
    }

    fn discarded(&self, id: JobId, session: &mut Session) {
        session.open_job_discarded(id);
    }
}

/// 参照切れと決まったソース (段階 `base` から 3 つ) の割合を、1 回で、すべて 1 にする (途中の整数を出さない)。
fn report_missing(ctx: &JobContext, base: usize) {
    ctx.report_many(&[(base, 1.0), (base + 1, 1.0), (base + 2, 1.0)]);
}
