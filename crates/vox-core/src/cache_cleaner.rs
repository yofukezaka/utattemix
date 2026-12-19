//! キャッシュの掃除と使用量の測定を行うスレッド `cache-cleanup`。
//!
//! ファイルの列挙と削除はこのスレッドだけが行い、UI スレッドは依頼を送って `poll` で結果を受け取る。
//! 本体は vox-io の `clean_cache`・`measure_cache`。 vox-io は tracing を持たないので、消した・消せなかった
//! ファイルのログは `poll` が `CleanupReport` から書く。

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::SystemTime;

use crossbeam_channel::{Receiver, Sender};
use vox_io::{CleanupReport, FileOps, PcmPins, clean_cache, measure_cache};

use crate::logging;

/// キャッシュの使用量の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheUsage {
    /// 測定中、または掃除の最中。
    Measuring,
    /// 最後の結果。 `bytes` はキャッシュのフォルダの下のすべてのファイルの大きさの合計。
    Measured { bytes: u64 },
    /// 測れなかった (本体の panic、スレッドを作れない)。
    Unavailable,
}

/// 掃除のスレッドへの依頼。
enum Request {
    /// 使用量が `limit_bytes` を超えている間、古い `.pcm` から消す。
    Clean { limit_bytes: u64 },
    /// 使用量を測る。 何も消さない。
    Measure,
}

/// 掃除のスレッドからの結果。 依頼 1 件につき 1 件。
enum Outcome {
    Cleaned(CleanupReport),
    Measured(u64),
    Unavailable,
}

/// 掃除のスレッドと、その結果。
pub(crate) struct CacheCleaner {
    /// 依頼の送り口。 スレッドを作れなかったときは `None`。 `Drop` が閉じる。
    requests: Option<Sender<Request>>,
    /// 結果の送り口の複製。 スレッドを作れなかったときに、`Unavailable` を自分で積むために持つ。
    outcome_sender: Sender<Outcome>,
    outcomes: Receiver<Outcome>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    /// 結果を受け取っていない依頼の数。
    pending: usize,
    /// 最後に受け取った結果 (`Measured` か `Unavailable`)。
    last: CacheUsage,
    /// 掃除を依頼した回数 (テスト用)。
    #[cfg(test)]
    clean_requests: usize,
    /// 最後に依頼した掃除の上限 (バイト。 テスト用)。
    #[cfg(test)]
    last_clean_limit: Option<u64>,
}

impl CacheCleaner {
    /// スレッド `cache-cleanup` を作る。 作れなければ、以後の依頼にすぐ `Unavailable` を返す。
    /// `own_lock` は自分のロックのファイルのパス (取れなかったときは `None`)。 掃除は、これ以外のロックのファイルを
    /// 「ほかのアプリ」として調べる。
    pub(crate) fn new(
        cache_dir: PathBuf,
        fs: Arc<dyn FileOps>,
        pins: Arc<PcmPins>,
        own_lock: Option<PathBuf>,
    ) -> CacheCleaner {
        let (request_sender, request_receiver) = crossbeam_channel::unbounded();
        let (outcome_sender, outcomes) = crossbeam_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_sender = outcome_sender.clone();
        let spawned = std::thread::Builder::new()
            .name("cache-cleanup".to_string())
            .spawn(logging::inherit(move || {
                run_worker(
                    &cache_dir,
                    fs.as_ref(),
                    &pins,
                    &worker_stop,
                    own_lock.as_deref(),
                    &request_receiver,
                    &worker_sender,
                );
            }));
        let (requests, handle) = match spawned {
            Ok(handle) => (Some(request_sender), Some(handle)),
            Err(_) => (None, None),
        };
        CacheCleaner {
            requests,
            outcome_sender,
            outcomes,
            stop,
            handle,
            pending: 0,
            last: CacheUsage::Unavailable,
            #[cfg(test)]
            clean_requests: 0,
            #[cfg(test)]
            last_clean_limit: None,
        }
    }

    /// スレッドを作れなかった状態の `CacheCleaner` (テスト用)。
    #[cfg(test)]
    pub(crate) fn without_thread_for_test() -> CacheCleaner {
        let mut cleaner = CacheCleaner::new(
            PathBuf::new(),
            Arc::new(vox_io::RealFileOps),
            Arc::new(PcmPins::new()),
            None,
        );
        // 作ったスレッドを止めて捨て、依頼の送り口を持たない状態にする
        cleaner.stop.store(true, Ordering::SeqCst);
        cleaner.requests = None;
        if let Some(handle) = cleaner.handle.take() {
            let _ = handle.join();
        }
        cleaner
    }

    /// 使用量が `limit_bytes` を超えていれば、古い `.pcm` から消す依頼を出す。 依頼はまとめず、来た順に行う。
    pub(crate) fn clean(&mut self, limit_bytes: u64) {
        #[cfg(test)]
        {
            self.clean_requests += 1;
            self.last_clean_limit = Some(limit_bytes);
        }
        self.send(Request::Clean { limit_bytes });
    }

    /// 使用量を測る依頼を出す。
    pub(crate) fn measure(&mut self) {
        self.send(Request::Measure);
    }

    fn send(&mut self, request: Request) {
        self.pending += 1;
        let sent = self
            .requests
            .as_ref()
            .is_some_and(|requests| requests.send(request).is_ok());
        if !sent {
            // スレッドがない (作れなかった) ので、すぐ `Unavailable` の結果を積む
            let _ = self.outcome_sender.send(Outcome::Unavailable);
        }
    }

    /// 届いた結果を受け取り、`pending` を減らし、`last` を更新し、消した・消せなかったファイルをログに書く。
    /// 待たない。 何も消さなかった掃除は何も書かない。
    pub(crate) fn poll(&mut self) {
        while let Ok(outcome) = self.outcomes.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            self.last = match outcome {
                Outcome::Cleaned(report) => {
                    log_report(&report);
                    CacheUsage::Measured {
                        bytes: report.bytes_after,
                    }
                }
                Outcome::Measured(bytes) => CacheUsage::Measured { bytes },
                Outcome::Unavailable => CacheUsage::Unavailable,
            };
        }
    }

    /// 結果を受け取っていない依頼があれば `Measuring`、なければ最後の結果。
    pub(crate) fn usage(&self) -> CacheUsage {
        if self.pending > 0 {
            CacheUsage::Measuring
        } else {
            self.last
        }
    }

    /// 掃除を依頼した回数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn clean_requests(&self) -> usize {
        self.clean_requests
    }

    /// 最後に依頼した掃除の上限 (バイト。 テスト用)。
    #[cfg(test)]
    pub(crate) fn last_clean_limit(&self) -> Option<u64> {
        self.last_clean_limit
    }
}

impl Drop for CacheCleaner {
    /// 実行中の列挙・削除をやめさせ、依頼のチャンネルを閉じて、スレッドの終わりを待つ。
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.requests = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// 依頼を来た順に 1 つずつ行い、結果を送る。 本体の panic は捕まえ、`Unavailable` を送る。
fn run_worker(
    cache_dir: &std::path::Path,
    fs: &dyn FileOps,
    pins: &PcmPins,
    stop: &AtomicBool,
    own_lock: Option<&std::path::Path>,
    requests: &Receiver<Request>,
    outcomes: &Sender<Outcome>,
) {
    while let Ok(request) = requests.recv() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| match request {
            Request::Clean { limit_bytes } => Outcome::Cleaned(clean_cache(
                cache_dir,
                limit_bytes,
                SystemTime::now(),
                fs,
                pins,
                stop,
                own_lock,
            )),
            Request::Measure => Outcome::Measured(measure_cache(cache_dir, fs, stop)),
        }))
        .unwrap_or_else(|payload| {
            logging::log_panic("cache_cleanup", payload.as_ref());
            Outcome::Unavailable
        });
        let _ = outcomes.send(outcome);
    }
}

/// 消したファイルと消せなかったファイルを、1 件ずつログに書く。 ほかのアプリが動いていて `.pcm` を消さなかったときは、
/// その旨を 1 行書く。 ロックのファイル (異常終了で残ったもの) の削除も 1 件ずつ書く。
fn log_report(report: &CleanupReport) {
    if report.other_instances_running {
        tracing::info!("other app instances are running, so .pcm files were not removed");
    }
    for path in &report.locks_removed {
        tracing::info!(path = %path.display(), "stale instance lock file removed");
    }
    for path in &report.locks_failed {
        tracing::warn!(path = %path.display(), "stale instance lock file not removed");
    }
    for path in &report.removed {
        tracing::info!(path = %path.display(), "cache file removed");
    }
    for path in &report.failed {
        tracing::warn!(path = %path.display(), "cache file not removed");
    }
}
