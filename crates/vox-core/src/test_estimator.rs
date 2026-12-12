//! 解析のジョブのテストが差し込む、止められる F0 推定器。 機能 `test-hooks` を有効にしたときと、vox-core 自身の
//! テストでだけ作る (本番のビルドには入らない)。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use vox_analysis::{AnalysisProgress, F0Estimator, F0Track, Pyin};

/// 止まったままのテストを失敗させるための待ちの上限。 同期は条件変数で取る。
const WAIT_LIMIT: Duration = Duration::from_secs(30);

/// キャンセルの旗を見直す間隔。
const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(5);

/// `estimate` に入った後、`release` されるまで止まる推定器。 止まっている間も、キャンセルの旗が立てば止まるのをやめて
/// `None` を返す。 `release` されたら、中の推定器 (`Pyin`) で推定する。
///
/// `estimate` は、入った時点で、動いているスレッドの名前と進捗の報告を記録し、`set_panic(true)` ならそこで panic する。
pub struct GatedEstimator {
    inner: Pyin,
    released: Mutex<bool>,
    changed: Condvar,
    panic: AtomicBool,
    late: AtomicBool,
    inner_done: AtomicBool,
    started: AtomicBool,
    thread_names: Mutex<Vec<String>>,
    reports: Mutex<Vec<f64>>,
}

impl GatedEstimator {
    /// `inner` で推定する、まだ止めている推定器。 `SessionConfig::analysis_estimator` に渡す `Arc` を返す。
    pub fn new(inner: Pyin) -> Arc<GatedEstimator> {
        Arc::new(GatedEstimator {
            inner,
            released: Mutex::new(false),
            changed: Condvar::new(),
            panic: AtomicBool::new(false),
            late: AtomicBool::new(false),
            inner_done: AtomicBool::new(false),
            started: AtomicBool::new(false),
            thread_names: Mutex::new(Vec::new()),
            reports: Mutex::new(Vec::new()),
        })
    }

    /// 止めるのをやめる。 一度やめたらやめたままにする。
    pub fn release(&self) {
        *self.released.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
    }

    /// `true` なら、`estimate` に入ったときに panic する。
    pub fn set_panic(&self, panic: bool) {
        self.panic.store(panic, Ordering::SeqCst);
    }

    /// `true` なら、`estimate` は先に中の推定器で推定し、その後で `release` されるまで止まる (解析の終わり近くで
    /// 止める)。 止まる前に `inner_done` を立てる。
    pub fn set_late(&self, late: bool) {
        self.late.store(late, Ordering::SeqCst);
    }

    /// `set_late(true)` のとき、中の推定器の推定を終えたか。
    pub fn inner_done(&self) -> bool {
        self.inner_done.load(Ordering::SeqCst)
    }

    /// `estimate` が呼ばれたスレッドの名前 (呼ばれた順。 名前のないスレッドは空の文字列)。
    pub fn thread_names(&self) -> Vec<String> {
        self.thread_names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 進捗として報告された値 (報告された順。 中の推定器の報告を含む)。
    pub fn reports(&self) -> Vec<f64> {
        self.reports
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// `estimate` に入り、最初の報告を記録したか。 この後は、止まっているか、止まるのをやめている。
    pub fn started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }

    /// `release` されるまで待つ。 キャンセルが要求されたら `false`。
    fn wait_released(&self, progress: &dyn AnalysisProgress) -> bool {
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut released = self.released.lock().unwrap_or_else(|e| e.into_inner());
        while !*released {
            if progress.is_cancelled() {
                return false;
            }
            assert!(Instant::now() < deadline, "止めた推定器が解放されない");
            released = self
                .changed
                .wait_timeout(released, CANCEL_CHECK_INTERVAL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }
}

/// 報告を記録して、渡された口にも伝える。
struct Recording<'a> {
    inner: &'a dyn AnalysisProgress,
    log: &'a Mutex<Vec<f64>>,
}

impl AnalysisProgress for Recording<'_> {
    fn report(&self, fraction: f64) {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(fraction);
        self.inner.report(fraction);
    }

    fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
}

impl F0Estimator for GatedEstimator {
    fn estimate(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track> {
        let name = std::thread::current().name().unwrap_or("").to_string();
        self.thread_names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(name);
        let recording = Recording {
            inner: progress,
            log: &self.reports,
        };
        recording.report(0.0);
        self.started.store(true, Ordering::SeqCst);
        assert!(
            !self.panic.load(Ordering::SeqCst),
            "解析の推定器が panic した (テスト)"
        );
        if self.late.load(Ordering::SeqCst) {
            let track = self.inner.estimate(pcm, sample_rate, &recording);
            self.inner_done.store(true, Ordering::SeqCst);
            return if self.wait_released(progress) {
                track
            } else {
                None
            };
        }
        if !self.wait_released(progress) {
            return None;
        }
        self.inner.estimate(pcm, sample_rate, &recording)
    }
}
