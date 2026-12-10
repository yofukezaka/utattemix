//! 読み込みのジョブ。 ハッシュの計算、デコードとキャッシュファイルの書き込み、波形ピークの作成を、
//! 1 つのバックグラウンドのジョブとして実行する。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use vox_io::{
    Flow, LoadEnv, LoadError, LoadObserver, LoadOutcome, LoadRequest, PcmMap, Stage, load_source,
    percent,
};
use vox_model::{Source, SourceHash, TrackRole};

use crate::peaks::WaveformPeaks;
use crate::project_session::{OpenedBundle, ProjectOpenFailure};

/// ジョブの識別子 (アプリの実行中で一意)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(pub u64);

/// ジョブの種類。 ステータス表示の行の文が種類ごとに違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// 音声ファイルの読み込み。 `file_name` は拡張子を含むファイル名。
    Load,
    /// プロジェクトを開く。 `file_name` は開くフォルダの名前。
    OpenProject,
    /// 参照切れのソースの再リンク。 `file_name` は選んだファイルの、拡張子を含むファイル名。
    Relink,
}

/// ステータス表示の 1 行に出すジョブの状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobStatus {
    pub id: JobId,
    pub kind: JobKind,
    /// 読み込みなら拡張子を含むファイル名、プロジェクトを開くならフォルダの名前。
    pub file_name: String,
    /// 進捗 (0 以上 100 以下の整数。 減らない)。
    pub percent: u8,
}

/// ジョブの終わり方。
pub(crate) enum JobResult {
    /// 読み込みが完了した。
    Loaded {
        source: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
    },
    /// 失敗した。
    Failed(LoadError),
    /// キャンセルで止まった。
    Cancelled,
    /// 再リンクのジョブが完了した (ハッシュが一致し、サンプルを用意できた)。
    Relinked {
        source: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
    },
    /// 再リンクで選んだファイルの内容のハッシュが、ソースのハッシュと違う。
    RelinkHashMismatch,
    /// 再リンクで選んだファイルを読めない (I/O エラー) か、サンプルを用意できない。
    RelinkUnreadable,
    /// プロジェクトを開くジョブが完了した。
    ProjectOpened(Box<OpenedBundle>),
    /// プロジェクトを開くジョブが失敗した。
    ProjectFailed(ProjectOpenFailure),
    /// プロジェクトを開くジョブのワーカーが panic したか、スレッドを作れなかった (読み取りの失敗ではない)。
    ProjectAborted,
}

/// ワーカースレッドが、ジョブの最後に UI スレッドへ送る知らせ。
pub(crate) struct JobMessage {
    pub(crate) id: JobId,
    pub(crate) result: JobResult,
}

/// ジョブの進捗とキャンセルの受け渡し。 ジョブの 3 つの段階の処理済みの割合から、全体の進捗を求める。
///
/// 通知のたびに、段階の割合 (減らさない) を更新し、進捗の整数を更新してから、テストが差し込んだ受け手
/// (`extra`) を呼ぶ。 `extra` が止まっている間も、進捗の整数は止まる直前の値を読める。
pub(crate) struct JobObserver {
    cancel: Arc<AtomicBool>,
    percent: Arc<AtomicU8>,
    fractions: Mutex<[f64; 3]>,
    extra: Option<Arc<dyn LoadObserver>>,
}

impl JobObserver {
    pub(crate) fn new(
        cancel: Arc<AtomicBool>,
        percent: Arc<AtomicU8>,
        extra: Option<Arc<dyn LoadObserver>>,
    ) -> JobObserver {
        JobObserver {
            cancel,
            percent,
            fractions: Mutex::new([0.0; 3]),
            extra,
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn update(&self, stage: Stage, fraction: f64) {
        let index = match stage {
            Stage::Hash => 0,
            Stage::Decode => 1,
            Stage::Peaks => 2,
        };
        let mut fractions = self.fractions.lock().unwrap_or_else(|e| e.into_inner());
        if fraction.is_finite() {
            fractions[index] = fractions[index].max(fraction.clamp(0.0, 1.0));
        }
        let value = percent(fractions[0], fractions[1], fractions[2]);
        // 進捗は減らさない
        self.percent.fetch_max(value, Ordering::SeqCst);
    }
}

impl LoadObserver for JobObserver {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        self.update(stage, fraction);
        if self.cancelled() {
            return Flow::Cancel;
        }
        if let Some(extra) = &self.extra
            && extra.progress(stage, fraction) == Flow::Cancel
        {
            return Flow::Cancel;
        }
        // 差し込んだ受け手が止まっている間に、キャンセルが要求されたかもしれない
        if self.cancelled() {
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

/// ジョブの本体 (ワーカースレッドで動く)。 ハッシュの計算とデコード (`load_source`) の後、波形ピークを作る。
pub(crate) fn run_job(req: &LoadRequest, env: &LoadEnv, observer: &JobObserver) -> JobResult {
    match load_source(req, env, observer) {
        Err(error) => JobResult::Failed(error),
        Ok(LoadOutcome::Cancelled) => JobResult::Cancelled,
        // 期待するハッシュを渡さない読み込みでは起きない
        Ok(LoadOutcome::HashMismatch { .. }) => JobResult::Cancelled,
        Ok(LoadOutcome::Loaded { info, pcm, .. }) => {
            // ピークの段階の開始を通知する (ここで止められる)
            if observer.progress(Stage::Peaks, 0.0) == Flow::Cancel {
                return JobResult::Cancelled;
            }
            match WaveformPeaks::build(pcm.samples(), info.channels, observer) {
                Some(peaks) => JobResult::Loaded {
                    source: info,
                    pcm,
                    peaks,
                },
                None => JobResult::Cancelled,
            }
        }
    }
}

/// 実行中のジョブの種類と、結果を反映するときに要る情報。
pub(crate) enum EntryKind {
    /// 読み込み。 完了したら、この役割のトラックを加える。 `path` は読み込むファイル (ログに書く)。
    Load { role: TrackRole, path: PathBuf },
    /// プロジェクトを開く。 `dir` は開くフォルダ。
    OpenProject { dir: PathBuf },
    /// 参照切れのソース `hash` を、`path` のファイルに再リンクする。
    Relink { hash: SourceHash, path: PathBuf },
}

impl EntryKind {
    /// ログに書くジョブの種類の名前。
    pub(crate) fn name(&self) -> &'static str {
        match self {
            EntryKind::Load { .. } => "load",
            EntryKind::OpenProject { .. } => "open_project",
            EntryKind::Relink { .. } => "relink",
        }
    }

    /// ログに書く、ジョブの対象のパス (読み込むファイル、開くフォルダ、再リンク先のファイル)。
    pub(crate) fn path(&self) -> &Path {
        match self {
            EntryKind::Load { path, .. } | EntryKind::Relink { path, .. } => path,
            EntryKind::OpenProject { dir } => dir,
        }
    }
}

/// ジョブを始めたときに決まる、UI スレッド側が持つ情報。
pub(crate) struct JobEntry {
    pub(crate) id: JobId,
    pub(crate) kind: EntryKind,
    pub(crate) file_name: String,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) percent: Arc<AtomicU8>,
    pub(crate) handle: Option<std::thread::JoinHandle<()>>,
}
