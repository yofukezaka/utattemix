//! 最近使ったプロジェクトの一覧と、設定フォルダの `recent_projects.json` への読み書き。
//!
//! ファイルは `{"version": 1, "projects": [{"path": "<フォルダの絶対パス>"}, ...]}` (新しい順)。
//! 書き込みは `RecentProjectsWriter` のワーカースレッドで、操作ごとに「ファイルを読み直す → 操作を当てる →
//! 一時ファイルに書く → リネーム」を行う。 UI を止めない。 ファイルはあるのに読めないときは、上書きしない。

use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};
use serde::Serialize;
use serde_json::Value;

use crate::logging;
use crate::project_session::folder_key;
use crate::settings_store::{Pending, SettingsFs, finish_one, lock, write_file_atomically};

/// 一覧に残すプロジェクトの数の上限。
pub const MAX_RECENT_PROJECTS: usize = 10;

/// 設定フォルダの中のファイル名。
pub const RECENT_PROJECTS_FILE: &str = "recent_projects.json";

/// ファイルの形の版。 これより大きい版のファイルは読まず、書かない。
const FILE_VERSION: u64 = 1;

/// 最近使ったプロジェクトの一覧 (新しい順、フォルダのパス)。
///
/// 同じプロジェクトかどうかは `folder_key` の規則 (絶対パスを、大文字・小文字を区別せずに比べる) で決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentProjects {
    entries: Vec<PathBuf>,
    /// ファイルに書いてよいか。 `version` が 1 より大きいファイルを読んだら false。
    writable: bool,
}

impl Default for RecentProjects {
    fn default() -> Self {
        RecentProjects {
            entries: Vec::new(),
            writable: true,
        }
    }
}

impl RecentProjects {
    /// 新しい順の一覧。
    pub fn entries(&self) -> &[PathBuf] {
        &self.entries
    }

    /// 先頭に加える。 同じプロジェクトがあれば取り除き、パスは新しい方にする。 上限を超えた分は古い方から外す。
    pub fn add(&mut self, path: &Path) {
        self.remove(path);
        self.entries.insert(0, path.to_path_buf());
        self.entries.truncate(MAX_RECENT_PROJECTS);
    }

    /// 同じプロジェクトを一覧から外す。 なければ何もしない。
    pub fn remove(&mut self, path: &Path) {
        let key = folder_key(path);
        self.entries.retain(|entry| folder_key(entry) != key);
    }

    /// 一覧をすべて消す。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// ファイルに書いてよいか。 `version` が 1 より大きいファイルを読んだときは false。
    pub fn writable(&self) -> bool {
        self.writable
    }
}

/// 一覧への操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecentOp {
    /// 先頭に加える。
    Add(PathBuf),
    /// 一覧から外す。
    Remove(PathBuf),
    /// すべて消す。
    Clear,
}

impl RecentOp {
    /// 一覧に操作を当てる。
    pub fn apply(&self, list: &mut RecentProjects) {
        match self {
            RecentOp::Add(path) => list.add(path),
            RecentOp::Remove(path) => list.remove(path),
            RecentOp::Clear => list.clear(),
        }
    }
}

/// `recent_projects.json` を読む。
///
/// 知らないキーは無視する。 形の違う要素と 10 件を超える分は読み飛ばす。 ファイルがない・読めない・JSON が
/// 壊れている・`version` か `projects` がないか形が違う (`version` が 1 以上の整数でない場合を含む) ときは
/// 空の一覧にする。 `version` が 1 より大きいときは空の一覧で、`writable()` が false。
pub fn read_recent_projects(dir: &Path, fs: &dyn SettingsFs) -> RecentProjects {
    load_recent_projects(dir, fs).unwrap_or_default()
}

/// `read_recent_projects` と同じだが、ファイルはあるのに読めないとき (`NotFound` 以外の読み出しの失敗) は
/// `Err` を返す。 中身を知らないファイルを上書きしないために、書くときはこちらを使う。
fn load_recent_projects(dir: &Path, fs: &dyn SettingsFs) -> io::Result<RecentProjects> {
    match fs.read(&dir.join(RECENT_PROJECTS_FILE)) {
        Ok(bytes) => Ok(decode_recent_projects(&bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(RecentProjects::default()),
        Err(error) => Err(error),
    }
}

/// 読んだバイト列から一覧を作る。
fn decode_recent_projects(bytes: &[u8]) -> RecentProjects {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return RecentProjects::default();
    };
    let Some(version) = value.get("version").and_then(Value::as_u64) else {
        return RecentProjects::default();
    };
    if version < FILE_VERSION {
        return RecentProjects::default();
    }
    if version > FILE_VERSION {
        return RecentProjects {
            entries: Vec::new(),
            writable: false,
        };
    }
    let Some(projects) = value.get("projects").and_then(Value::as_array) else {
        return RecentProjects::default();
    };
    // `add` と同じ規則で、同じプロジェクトは先に出たもの (新しいもの) だけを残す。 空のパスは形の違う要素。
    // 上限は、除いた後に数える
    let mut entries: Vec<PathBuf> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for path in projects
        .iter()
        .filter_map(|element| element.get("path")?.as_str())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
    {
        if entries.len() == MAX_RECENT_PROJECTS {
            break;
        }
        let key = folder_key(&path);
        if !keys.contains(&key) {
            keys.push(key);
            entries.push(path);
        }
    }
    RecentProjects {
        entries,
        writable: true,
    }
}

/// 書くときの形。 フィールドの順が、ファイルのキーの順になる。
#[derive(Serialize)]
struct StoredRecentProjects {
    version: u64,
    projects: Vec<StoredProject>,
}

#[derive(Serialize)]
struct StoredProject {
    path: String,
}

/// ファイルに書くバイト列。
pub fn encode_recent_projects(list: &RecentProjects) -> Vec<u8> {
    let stored = StoredRecentProjects {
        version: FILE_VERSION,
        projects: list
            .entries
            .iter()
            .map(|path| StoredProject {
                path: path.to_string_lossy().into_owned(),
            })
            .collect(),
    };
    // 文字列と数だけなので、シリアライズは失敗しない
    let mut bytes = serde_json::to_vec_pretty(&stored).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// 一覧をファイルに書けなかったこと。 ファイルを読めず、上書きを避けて書かなかった場合を含む。 原因はログに残す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentWriteError;

impl fmt::Display for RecentWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot write {RECENT_PROJECTS_FILE}")
    }
}

impl std::error::Error for RecentWriteError {}

/// 書き込み 1 件の結果。 書けたら、読み直した内容に操作を当てた一覧。 `version` が 1 より大きいファイルの
/// ときは、ファイルには書かず、メモリの中の一覧に操作を当てたもの。
pub type RecentWriteResult = Result<RecentProjects, RecentWriteError>;

/// ワーカースレッドが持つ状態。
struct WorkerState {
    dir: PathBuf,
    fs: Arc<dyn SettingsFs>,
    /// ワーカーが持つ一覧 (初めは起動時に読んだ一覧)。 ファイルに書けないときに、操作を当てて持っておく。
    memory: RecentProjects,
    /// 書けなかった操作 (古い順)。 次に書くときに、読み直した一覧へ今回の操作より先に当てる。 書けたら空にする。
    unsaved: Vec<RecentOp>,
}

impl WorkerState {
    fn handle(&mut self, op: &RecentOp) -> RecentWriteResult {
        let mut list = match load_recent_projects(&self.dir, self.fs.as_ref()) {
            Ok(list) => list,
            Err(error) => {
                tracing::warn!(error = %error, "cannot read recent_projects.json");
                return Err(self.keep_unsaved(op));
            }
        };
        if !list.writable() {
            // 新しい版のファイルは壊さない。 メモリの一覧だけで続ける
            op.apply(&mut self.memory);
            self.memory.writable = false;
            return Ok(self.memory.clone());
        }

        for unsaved in &self.unsaved {
            unsaved.apply(&mut list);
        }
        op.apply(&mut list);
        let bytes = encode_recent_projects(&list);
        match write_file_atomically(self.fs.as_ref(), &self.dir, RECENT_PROJECTS_FILE, &bytes) {
            Ok(()) => {
                self.memory = list.clone();
                self.unsaved.clear();
                Ok(list)
            }
            Err(error) => {
                tracing::warn!(error = %error, "cannot write recent_projects.json");
                Err(self.keep_unsaved(op))
            }
        }
    }

    /// 書けなかった操作を、メモリの一覧に当てて、次に書くときまで残す。
    fn keep_unsaved(&mut self, op: &RecentOp) -> RecentWriteError {
        op.apply(&mut self.memory);
        self.unsaved.push(op.clone());
        RecentWriteError
    }
}

/// `recent_projects.json` をワーカースレッドで、`submit` を呼んだ順に書く。
///
/// 操作ごとにファイルを読み直して操作を当てるので、同じ設定フォルダに書く書き手が複数いても、
/// 別の書き手が加えた項目を消さない。 一時ファイル名にプロセスの中の連番が入るので、書き手が同じ
/// プロセスに複数いても一時ファイルは衝突しない。
pub struct RecentProjectsWriter {
    requests: Option<Sender<RecentOp>>,
    results_tx: Sender<RecentWriteResult>,
    results: Receiver<RecentWriteResult>,
    pending: Pending,
    worker: Option<JoinHandle<()>>,
}

impl RecentProjectsWriter {
    /// `dir` を設定フォルダとして、書き込みのワーカースレッドを始める。 `initial` は起動時に読んだ一覧で、
    /// ワーカーが持つ一覧の初めの値になる。
    pub fn new(
        dir: PathBuf,
        fs: Arc<dyn SettingsFs>,
        initial: RecentProjects,
    ) -> RecentProjectsWriter {
        let (requests_tx, requests_rx) = crossbeam_channel::unbounded::<RecentOp>();
        let (results_tx, results) = crossbeam_channel::unbounded();
        let pending: Pending = Arc::new((Mutex::new(0), Condvar::new()));

        let worker_results = results_tx.clone();
        let worker_pending = Arc::clone(&pending);
        let mut state = WorkerState {
            dir,
            fs,
            memory: initial,
            unsaved: Vec::new(),
        };
        let worker = std::thread::Builder::new()
            .name("recent-projects-writer".to_string())
            .spawn(logging::inherit(move || {
                for op in requests_rx {
                    // ワーカーのパニックは失敗として報告し、次の操作を続ける
                    let result = catch_unwind(AssertUnwindSafe(|| state.handle(&op)))
                        .unwrap_or_else(|payload| {
                            logging::log_panic("recent_projects_write", payload.as_ref());
                            Err(state.keep_unsaved(&op))
                        });
                    let _ = worker_results.send(result);
                    finish_one(&worker_pending);
                }
            }))
            .ok();

        RecentProjectsWriter {
            requests: worker.as_ref().map(|_| requests_tx),
            results_tx,
            results,
            pending,
            worker,
        }
    }

    /// 操作を渡す。 待たずに戻る。
    pub fn submit(&self, op: RecentOp) {
        let Some(requests) = &self.requests else {
            // ワーカーを始められなかった。 書けなかったことにする
            let _ = self.results_tx.send(Err(RecentWriteError));
            return;
        };
        *lock(&self.pending.0) += 1;
        if requests.send(op).is_err() {
            finish_one(&self.pending);
            let _ = self.results_tx.send(Err(RecentWriteError));
        }
    }

    /// 書き込みの結果を 1 件取り出す (操作を渡した順)。 なければ `None`。
    pub fn try_recv_result(&self) -> Option<RecentWriteResult> {
        self.results.try_recv().ok()
    }

    /// 渡した操作がすべて終わるまで待つ (テスト用)。 30 秒で打ち切り、終わっていなければ panic する。
    #[cfg(test)]
    pub(crate) fn wait_idle(&self) {
        let limit = crate::settings_store::WAIT_IDLE_LIMIT;
        let (count, idle) = &*self.pending;
        let guard = lock(count);
        let (guard, _) = idle
            .wait_timeout_while(guard, limit, |count| *count > 0)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(*guard, 0, "書き込みが {limit:?} で終わらない");
    }
}

impl Drop for RecentProjectsWriter {
    /// 待っている操作を終えてから戻る。
    fn drop(&mut self) {
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
