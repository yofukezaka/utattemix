//! ワーカープール (ADR 0030)。 解析 (`AnalyzeJob`・`PitchMarkJob`)、レンダリング (`RenderJobs`)、書き出しの音を作る計算
//! (`ExportContent::render`。 ピッチマークを求める処理とレンダリング) が 1 つのプールを共有する。
//!
//! プールは、最初に要るとき (`get` の最初の呼び出し) に 1 回だけ作る。

use std::sync::{Arc, OnceLock};

use rayon::ThreadPool;

/// 共有するワーカープール。 `Arc` で持ち、`Session` と `Playback` が同じものを指す。
pub(crate) struct WorkerPool {
    threads: usize,
    pool: OnceLock<Option<Arc<ThreadPool>>>,
}

impl WorkerPool {
    /// スレッドの数は `max(1, available_parallelism − 1)` (取得に失敗したら 1)。 プールは `get` で作る。
    pub(crate) fn new() -> Arc<WorkerPool> {
        let threads = std::thread::available_parallelism()
            .map_or(1, |count| count.get().saturating_sub(1).max(1));
        WorkerPool::with_threads_inner(threads)
    }

    /// スレッドの数を決めて作る (テスト用)。
    #[cfg(test)]
    pub(crate) fn with_threads(threads: usize) -> Arc<WorkerPool> {
        WorkerPool::with_threads_inner(threads)
    }

    /// プールを作れないプール (テスト用)。 `get` はいつも `None`。
    #[cfg(test)]
    pub(crate) fn unavailable() -> Arc<WorkerPool> {
        Arc::new(WorkerPool {
            threads: 1,
            pool: OnceLock::from(None),
        })
    }

    fn with_threads_inner(threads: usize) -> Arc<WorkerPool> {
        Arc::new(WorkerPool {
            threads,
            pool: OnceLock::new(),
        })
    }

    /// プール。 最初の呼び出しで作る (スレッドの名前は `analysis-pool-{index}`)。 作れなければ `None` で、以後も作り直さない。
    pub(crate) fn get(&self) -> Option<Arc<ThreadPool>> {
        self.pool
            .get_or_init(|| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(self.threads)
                    .thread_name(|index| format!("analysis-pool-{index}"))
                    .build()
                    .ok()
                    .map(Arc::new)
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_threads_sets_the_thread_count() {
        assert_eq!(
            WorkerPool::with_threads(1)
                .get()
                .map(|pool| pool.current_num_threads()),
            Some(1)
        );
        assert_eq!(
            WorkerPool::with_threads(3)
                .get()
                .map(|pool| pool.current_num_threads()),
            Some(3)
        );
    }

    #[test]
    fn get_returns_the_same_pool_every_time() {
        let workers = WorkerPool::with_threads(1);
        let first = workers.get();
        let second = workers.get();
        assert!(first.is_some() && second.is_some(), "プールを作れない");
        assert!(Arc::ptr_eq(
            &first.expect("プール"),
            &second.expect("プール")
        ));
    }

    #[test]
    fn the_default_pool_has_at_least_one_thread_named_analysis_pool() {
        let pool = WorkerPool::new().get();
        assert!(pool.is_some(), "プールを作れない");
        let pool = pool.expect("プール");
        assert!(pool.current_num_threads() >= 1);
        let name = pool.install(|| std::thread::current().name().map(str::to_owned));
        let name = name.expect("プールのスレッドには名前がある");
        assert!(name.starts_with("analysis-pool-"), "{name}");
    }
}
