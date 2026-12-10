//! プロジェクトの保存のワーカー、開くジョブ、同じフォルダの保存と読み取りの排他。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use vox_io::project::{
    HistoryData, Migrations, OpenError, ProjectData, SaveError, read_project, write_project,
};
use vox_io::{
    FileOps, Flow, LoadEnv, LoadError, LoadObserver, LoadOutcome, LoadRequest, Stage,
    load_source_expecting,
};
use vox_model::{Document, Source, SourceHash, ViewSettings};

use crate::job::JobResult;
use crate::peaks::WaveformPeaks;
use crate::registry::{MissingKind, SourceRegistry};

/// プロジェクトを開けなかった理由の種類。 ユーザー向けの文は vox-app が組み立てる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectOpenFailure {
    /// 選んだフォルダの名前が `.voxproj` で終わらない (開くジョブは始めない)。
    NotProjectFolderName,
    /// プロジェクトとして開けない (`project.json` がない・壊れている・不正)。
    CannotOpen,
    /// アプリより新しい版で保存されている。
    NewerVersion,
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
}

// ---- 同じフォルダの排他 ----

/// 排他の鍵。 絶対パスを、英字の大文字・小文字を区別せずに比べるための文字列にする。
fn folder_key(dir: &Path) -> String {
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
    match write_project(
        &job.dir,
        &data,
        &history,
        job.fs.as_ref(),
        job.schema_version,
    ) {
        Ok(()) => SaveOutcome::Saved,
        Err(error) => SaveOutcome::Failed(error),
    }
}

/// 保存・自動保存が書くドキュメントと編集履歴を、編集履歴の版 (古い順) と現在の版の位置から作る。
/// 保存するソースは、編集履歴のどれかの版のトラックが参照するもの (`registry_sources` の写しから)。
pub(crate) fn build_project_data(
    versions: &[Arc<Document>],
    position: usize,
    registry_sources: &[Source],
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
    };
    // `write_project` の前提: `history.bin` の `versions[current]` と `project.json` の `document` は同じ内容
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

/// 開くジョブの進捗とキャンセルの受け渡し。
///
/// 処理済みの割合は (F + s1 + … + sN) ÷ (N + 1)。 F は `.bak` の復元と `project.json`・`history.bin` の読み取りが
/// 終わったら 1。 si はソースのハッシュ・デコード・ピークの 3 段階の割合の平均で、参照切れと決まったら 1。
/// 進捗の整数は × 100 の小数部を切り捨てた値で、減らさず、`finish` までは 99 を超えない。
pub(crate) struct OpenProgress {
    cancel: Arc<AtomicBool>,
    percent: Arc<AtomicU8>,
    state: Mutex<ProgressState>,
    extra: Option<Arc<dyn LoadObserver>>,
}

struct ProgressState {
    file_done: bool,
    /// ソースごとの 3 段階の割合 (ハッシュ、デコード、ピーク)。 参照切れは 3 つとも 1。
    sources: Vec<[f64; 3]>,
}

impl OpenProgress {
    pub(crate) fn new(
        cancel: Arc<AtomicBool>,
        percent: Arc<AtomicU8>,
        extra: Option<Arc<dyn LoadObserver>>,
    ) -> Arc<OpenProgress> {
        Arc::new(OpenProgress {
            cancel,
            percent,
            state: Mutex::new(ProgressState {
                file_done: false,
                sources: Vec::new(),
            }),
            extra,
        })
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ProgressState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 進捗の整数を求めて、減らさずに書く。
    fn publish(&self, state: &ProgressState) {
        let count = state.sources.len() as f64;
        let done: f64 = state
            .sources
            .iter()
            .map(|fractions| fractions.iter().sum::<f64>() / 3.0)
            .sum();
        let file = if state.file_done { 1.0 } else { 0.0 };
        let ratio = (file + done) / (count + 1.0);
        // 浮動小数点の誤差で 1 下がらないよう、ごく小さい値を足してから切り捨てる
        let value = ((ratio * 100.0 + 1e-9).floor().clamp(0.0, 99.0)) as u8;
        self.percent.fetch_max(value, Ordering::SeqCst);
    }

    /// 読み取りと検査が終わった。 ソースが `count` 件。
    fn file_done(&self, count: usize) {
        let mut state = self.lock();
        state.file_done = true;
        state.sources = vec![[0.0; 3]; count];
        self.publish(&state);
    }

    fn missing(&self, index: usize) {
        let mut state = self.lock();
        if let Some(fractions) = state.sources.get_mut(index) {
            *fractions = [1.0; 3];
        }
        self.publish(&state);
    }

    /// 最後の処理が終わった。 進捗を 100 にする。
    fn finish(&self) {
        self.percent.store(100, Ordering::SeqCst);
    }

    fn observer(self: &Arc<Self>, index: usize) -> SourceObserver {
        SourceObserver {
            progress: Arc::clone(self),
            index,
        }
    }
}

/// 1 つのソースの読み込みの通知を、開くジョブの進捗とキャンセルにつなぐ。
pub(crate) struct SourceObserver {
    progress: Arc<OpenProgress>,
    index: usize,
}

impl LoadObserver for SourceObserver {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        let stage_index = match stage {
            Stage::Hash => 0,
            Stage::Decode => 1,
            Stage::Peaks => 2,
        };
        {
            let mut state = self.progress.lock();
            if let Some(fractions) = state.sources.get_mut(self.index)
                && fraction.is_finite()
            {
                fractions[stage_index] = fractions[stage_index].max(fraction.clamp(0.0, 1.0));
            }
            self.progress.publish(&state);
        }
        if self.progress.cancelled() {
            return Flow::Cancel;
        }
        if let Some(extra) = &self.progress.extra
            && extra.progress(stage, fraction) == Flow::Cancel
        {
            return Flow::Cancel;
        }
        // 差し込んだ受け手が止まっている間に、キャンセルが要求されたかもしれない
        if self.progress.cancelled() {
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

/// 開くジョブの依頼。
pub(crate) struct OpenRequest {
    pub(crate) dir: PathBuf,
    pub(crate) cache_dir: PathBuf,
    pub(crate) job_id: u64,
    pub(crate) env: LoadEnv,
    pub(crate) migrations: Migrations,
}

/// 開くジョブの本体 (ワーカースレッドで動く)。
pub(crate) fn run_open(req: &OpenRequest, progress: &Arc<OpenProgress>) -> JobResult {
    if progress.cancelled() {
        return JobResult::Cancelled;
    }
    // `.bak` の復元と読み取りは、同じフォルダの保存の手順 1〜4 と同時に行わない
    let read = {
        let _guard = lock_folder(&req.dir);
        read_project(&req.dir, req.env.fs.as_ref(), &req.migrations)
    };
    let opened = match read {
        Ok(opened) => opened,
        Err(OpenError::CannotOpen) => {
            return JobResult::ProjectFailed(ProjectOpenFailure::CannotOpen);
        }
        Err(OpenError::NewerVersion) => {
            return JobResult::ProjectFailed(ProjectOpenFailure::NewerVersion);
        }
    };
    if progress.cancelled() {
        return JobResult::Cancelled;
    }
    progress.file_done(opened.project.sources.len());

    let mut registry = SourceRegistry::new();
    for (index, source) in opened.project.sources.iter().enumerate() {
        if progress.cancelled() {
            return JobResult::Cancelled;
        }
        let path = source.path.clone();
        // 絶対パスでないパスは、ファイルを探さずに、ファイルがない場合と同じ参照切れにする
        if !path.is_absolute() {
            registry.register_missing(source.clone(), MissingKind::NotFound { path });
            progress.missing(index);
            continue;
        }
        let request = LoadRequest {
            path: path.clone(),
            cache_dir: req.cache_dir.clone(),
            job_id: req.job_id,
        };
        let observer = progress.observer(index);
        match load_source_expecting(&request, &req.env, &observer, Some(source.hash)) {
            Ok(LoadOutcome::Cancelled) => return JobResult::Cancelled,
            Ok(LoadOutcome::HashMismatch { .. }) => {
                registry.register_missing(source.clone(), MissingKind::HashMismatch { path });
                progress.missing(index);
            }
            Ok(LoadOutcome::Loaded { info, pcm, .. }) => {
                // ピークの段階の開始を通知する (ここで止められる)
                if observer.progress(Stage::Peaks, 0.0) == Flow::Cancel {
                    return JobResult::Cancelled;
                }
                match WaveformPeaks::build(pcm.samples(), info.channels, &observer) {
                    // サンプルレート・チャンネル数・フレーム数は、用意で得た値を使う
                    Some(peaks) => registry.register(info, pcm, peaks),
                    None => return JobResult::Cancelled,
                }
            }
            Err(LoadError::NotFound { .. }) => {
                registry.register_missing(source.clone(), MissingKind::NotFound { path });
                progress.missing(index);
            }
            Err(_) => {
                registry.register_missing(source.clone(), MissingKind::Unreadable { path });
                progress.missing(index);
            }
        }
    }
    if progress.cancelled() {
        return JobResult::Cancelled;
    }
    let bundle = OpenedBundle {
        document: opened.project.document,
        history: opened.history,
        view: opened.project.view,
        registry,
    };
    progress.finish();
    JobResult::ProjectOpened(Box::new(bundle))
}
