//! 使わなくなった中に置く音源の掃除 (f223)。 UI スレッドが残すものを決め、別のスレッドが消す直前に守りを確かめて
//! 消す。 消してよいか分からないものは残す。

use std::collections::HashSet;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use vox_io::FileOps;
use vox_io::source_files::{is_separation_file_name, source_hash_in_file_name};
use vox_model::SourceHash;

use crate::files_in_use::FilesInUse;
use crate::logging;
use crate::project_session::lock_folder;
use crate::source_holds::{RegisteredPlaces, SourceHolds};

/// 掃除 1 回分。
pub(crate) struct SourceCleanup {
    /// 掃除する `sources\`。
    pub(crate) folder: PathBuf,
    /// 排他の鍵のフォルダ。 プロジェクトの側は `<プロジェクト>`、セッションの側は `<セッション>\sources`。
    pub(crate) lock: PathBuf,
    /// 参照などで残すハッシュ (UI スレッドが、掃除を始めるときに決める)。
    pub(crate) kept: HashSet<SourceHash>,
    /// 分離の一時ファイルも対象にするか (セッションの側だけ)。
    pub(crate) separation_files: bool,
    pub(crate) holds: SourceHolds,
    pub(crate) places: RegisteredPlaces,
    pub(crate) files_in_use: FilesInUse,
    pub(crate) fs: Arc<dyn FileOps>,
}

impl SourceCleanup {
    /// `path` (`folder` の直下の `name`) を消してよいか。 ほかの名前には触れない。
    fn is_removable(&self, path: &Path, name: &str) -> bool {
        match source_hash_in_file_name(name) {
            // 読み込みは、守りの印か登録簿の写しを先に書いてから、読み込み中の印を外す。 読み込み中かを先に調べる
            Some(hash) => {
                !self.kept.contains(&hash)
                    && !self.files_in_use.is_being_read(path)
                    && !self.holds.holds_source(&hash)
                    && !self.places.is_ordinary(path)
            }
            None => {
                self.separation_files
                    && is_separation_file_name(name)
                    && !self.holds.holds_file(path)
            }
        }
    }
}

/// `folder` の直下の、使わなくなったファイルを消す (ワーカーで呼ぶ)。 失敗は知らせない。
pub(crate) fn run_cleanup(job: &SourceCleanup) {
    let _guard = lock_folder(&job.lock);
    let Ok(mut entries) = job.fs.list_dir(&job.folder) else {
        return;
    };
    entries.sort();
    for path in entries {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if job.is_removable(&path, name)
            && let Err(error) = job.fs.remove_file(&path)
        {
            tracing::warn!(path = %path.display(), error = %error, "source file not removed");
        }
    }
}

/// 片側の `sources\` の掃除のスレッド (同時に 1 つ) と、次に始める掃除の依頼。 UI スレッドが持つ。
pub(crate) struct CleanupThread<R> {
    running: Option<JoinHandle<()>>,
    /// まだ始めていない依頼。 後の依頼が前の依頼を置き換える。
    pub(crate) wanted: Option<R>,
}

impl<R> Default for CleanupThread<R> {
    fn default() -> Self {
        CleanupThread {
            running: None,
            wanted: None,
        }
    }
}

impl<R> CleanupThread<R> {
    pub(crate) fn is_running(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    /// 始めたスレッドを、まだ片付けていないか (終わっていても `reap` までは真)。
    pub(crate) fn is_unreaped(&self) -> bool {
        self.running.is_some()
    }

    /// 動いておらず、始める依頼もないか (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn is_idle(&self) -> bool {
        self.running.is_none() && self.wanted.is_none()
    }

    /// 終わったスレッドを片付ける。
    pub(crate) fn reap(&mut self) {
        if !self.is_running() {
            self.wait();
        }
    }

    /// 動いているスレッドが終わるまで待つ。
    pub(crate) fn wait(&mut self) {
        if let Some(handle) = self.running.take() {
            let _ = handle.join();
        }
    }

    /// 次の掃除を始められれば、依頼を取り出す。 動いている間は取り出さない。
    pub(crate) fn take_wanted(&mut self) -> Option<R> {
        if self.running.is_some() {
            return None;
        }
        self.wanted.take()
    }

    /// 掃除を始める。 スレッドを作れなければ、何も消さない。
    pub(crate) fn start(&mut self, job: SourceCleanup) {
        self.running = std::thread::Builder::new()
            .name("source-cleanup".to_string())
            .spawn(logging::inherit(move || {
                // ワーカーの panic は、消せなかったものとして扱う (アプリは落とさない)
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| run_cleanup(&job)));
                if let Err(payload) = result {
                    logging::log_panic("source_cleanup", payload.as_ref());
                }
            }))
            .ok();
    }
}
