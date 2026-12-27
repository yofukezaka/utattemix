//! 依頼を渡した順に、1 本のワーカースレッドで処理する書き込みワーカー。
//!
//! スレッドの開始、依頼の受け渡し、待ちの数え方、結果の送り返し、終了の処理を持つ。 書き込みの中身と結果の型は
//! `WriteHandler` の実装が決める (`SettingsWriter`、`RecentProjectsWriter`)。

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};

use crate::logging;

/// `wait_idle` が待つ上限。 止まったテストを失敗させるためだけの値。
pub(crate) const WAIT_IDLE_LIMIT: Duration = Duration::from_secs(30);

/// 書き込みワーカーごとに違う部分。 ワーカースレッドが持つ。
pub(crate) trait WriteHandler: Send + 'static {
    type Request: Send + 'static;
    type Output: Send + 'static;
    const THREAD_NAME: &'static str;
    /// パニックのログの `task` の名前。
    const PANIC_LOG_NAME: &'static str;
    fn handle(&mut self, request: &Self::Request) -> Self::Output;
    /// `handle` がパニックしたときの結果。
    fn after_panic(&mut self, request: &Self::Request) -> Self::Output;
}

/// 書き込みを待っている件数と、それが 0 になったことの通知。
type Pending = Arc<(Mutex<usize>, Condvar)>;

/// 依頼を渡した順にワーカースレッドで処理する。 捨てるときは、残りの依頼を終えてから戻る。
pub(crate) struct WriteWorker<H: WriteHandler> {
    requests: Option<Sender<H::Request>>,
    results_tx: Sender<H::Output>,
    results: Receiver<H::Output>,
    pending: Pending,
    worker: Option<JoinHandle<()>>,
}

impl<H: WriteHandler> WriteWorker<H> {
    pub(crate) fn start(handler: H) -> WriteWorker<H> {
        WriteWorker::start_with(handler, |builder, body| builder.spawn(body))
    }

    /// スレッドの始め方を渡す版 (テスト用の口。 `start` もこれを使う)。
    fn start_with(
        mut handler: H,
        spawn: impl FnOnce(std::thread::Builder, Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>>,
    ) -> WriteWorker<H> {
        let (requests_tx, requests_rx) = crossbeam_channel::unbounded::<H::Request>();
        let (results_tx, results) = crossbeam_channel::unbounded();
        let pending = Pending::default();

        let worker_results = results_tx.clone();
        let worker_pending = Arc::clone(&pending);
        let body = logging::inherit(move || {
            for request in requests_rx {
                // ワーカーのパニックは失敗として報告し、次の依頼を続ける
                let output = catch_unwind(AssertUnwindSafe(|| handler.handle(&request)))
                    .unwrap_or_else(|payload| {
                        logging::log_panic(H::PANIC_LOG_NAME, payload.as_ref());
                        handler.after_panic(&request)
                    });
                let _ = worker_results.send(output);
                finish_one(&worker_pending);
            }
        });
        let builder = std::thread::Builder::new().name(H::THREAD_NAME.to_string());
        let worker = spawn(builder, Box::new(body)).ok();

        WriteWorker {
            requests: worker.as_ref().map(|_| requests_tx),
            results_tx,
            results,
            pending,
            worker,
        }
    }

    /// 待たずに戻る。 ワーカーがいない、または送れないときは、`rejected` が作る結果を結果の列に入れる。
    pub(crate) fn submit(
        &self,
        request: H::Request,
        rejected: impl FnOnce(H::Request) -> H::Output,
    ) {
        let Some(requests) = &self.requests else {
            // ワーカーを始められなかった。 書けなかったことにする
            let _ = self.results_tx.send(rejected(request));
            return;
        };
        *lock(&self.pending.0) += 1;
        if let Err(error) = requests.send(request) {
            finish_one(&self.pending);
            let _ = self.results_tx.send(rejected(error.into_inner()));
        }
    }

    pub(crate) fn try_recv_result(&self) -> Option<H::Output> {
        self.results.try_recv().ok()
    }

    /// すべて終わるまで待つ。 上限を過ぎたら `false`。
    pub(crate) fn wait_idle_for(&self, limit: Duration) -> bool {
        let (count, idle) = &*self.pending;
        let guard = lock(count);
        let (guard, _) = idle
            .wait_timeout_while(guard, limit, |count| *count > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *guard == 0
    }
}

impl<H: WriteHandler> Drop for WriteWorker<H> {
    /// 待っている依頼を終えてから戻る。
    fn drop(&mut self) {
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 書き込み 1 件の終わりを数える。
fn finish_one(pending: &Pending) {
    let (count, idle) = &**pending;
    let mut guard = lock(count);
    *guard = guard.saturating_sub(1);
    if *guard == 0 {
        idle.notify_all();
    }
}

#[cfg(test)]
#[path = "write_worker_tests.rs"]
mod tests;
