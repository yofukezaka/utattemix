//! 解析と判定のジョブのテストが差し込む、止められる F0 推定器とカラオケの判定。 機能 `test-hooks` を有効にしたときと、vox-core 自身の
//! テストでだけ作る (本番のビルドには入らない)。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vox_analysis::{
    AlignmentSearch, AnalysisProgress, F0Estimator, F0Track, KeyAnalysis, Pyin, ShiftRange,
    TempoAnalysis,
};
use vox_model::Seconds;

use crate::{KaraokeAnalyzer, VocalAligner};

/// 止まったままのテストを失敗させるための待ちの上限。 同期は条件変数で取る。
const WAIT_LIMIT: Duration = Duration::from_secs(30);

/// キャンセルの旗を見直す間隔。
const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(5);

/// `step` が値を返すまで待つ。 上限を過ぎたら `what` の文で panic する。 `step` は、起こされるたびと、
/// キャンセルを見る間隔 (5 ms) ごとに呼ぶ。
#[track_caller]
fn wait_until<G, R>(
    changed: &Condvar,
    gate: MutexGuard<'_, G>,
    what: &str,
    step: impl FnMut(&mut G) -> Option<R>,
) -> R {
    wait_until_within(WAIT_LIMIT, changed, gate, what, step)
}

/// 上限を `limit` にした `wait_until`。
#[track_caller]
fn wait_until_within<G, R>(
    limit: Duration,
    changed: &Condvar,
    mut gate: MutexGuard<'_, G>,
    what: &str,
    mut step: impl FnMut(&mut G) -> Option<R>,
) -> R {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(value) = step(&mut gate) {
            return value;
        }
        assert!(Instant::now() < deadline, "{what}");
        gate = changed
            .wait_timeout(gate, CANCEL_CHECK_INTERVAL)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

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

    /// 止めるのをやめる (`hold` を呼ぶまで)。
    pub fn release(&self) {
        *self.released.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
    }

    /// もう一度、止めるようにする。 `started` も偽に戻す。
    pub fn hold(&self) {
        *self.released.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.started.store(false, Ordering::SeqCst);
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

/// `GatedKaraokeAnalyzer` の状態。
struct KaraokeGate {
    released: bool,
    panic: bool,
    entered: usize,
    cancelled: usize,
    /// 止まっている呼び出しに報告させる割合 (テンポ、キー)。 報告したら `None` に戻す。
    report: Option<(f64, f64)>,
    result: (TempoAnalysis, KeyAnalysis),
}

/// `analyze` に入った後、`release` されるまで止まり、決めた結果を返すカラオケの判定。 止まっている間も、キャンセルの
/// 旗が立てば止まるのをやめて `None` を返す。 結果は、`analyze` に入った時点で `set_result` に与えてあるもの。
pub struct GatedKaraokeAnalyzer {
    gate: Mutex<KaraokeGate>,
    changed: Condvar,
}

impl GatedKaraokeAnalyzer {
    /// 結果が `tempo`・`key` の、まだ止めている判定。 `SessionConfig::karaoke_analyzer` に渡す `Arc` を返す。
    pub fn new(tempo: TempoAnalysis, key: KeyAnalysis) -> Arc<GatedKaraokeAnalyzer> {
        Arc::new(GatedKaraokeAnalyzer {
            gate: Mutex::new(KaraokeGate {
                released: false,
                panic: false,
                entered: 0,
                cancelled: 0,
                report: None,
                result: (tempo, key),
            }),
            changed: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, KaraokeGate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// これから `analyze` に入る呼び出しの結果を変える。
    pub fn set_result(&self, tempo: TempoAnalysis, key: KeyAnalysis) {
        self.lock().result = (tempo, key);
    }

    /// 止めるのをやめる (`hold` を呼ぶまで)。
    pub fn release(&self) {
        self.lock().released = true;
        self.changed.notify_all();
    }

    /// もう一度、止めるようにする。
    pub fn hold(&self) {
        self.lock().released = false;
    }

    /// `true` なら、`analyze` に入ったときに panic する。
    pub fn set_panic(&self, panic: bool) {
        self.lock().panic = panic;
    }

    /// `analyze` に入った回数。
    pub fn entered(&self) -> usize {
        self.lock().entered
    }

    /// キャンセルで止まった回数。
    pub fn cancelled(&self) -> usize {
        self.lock().cancelled
    }

    /// 条件が成り立つまで待つ。 上限を過ぎたら panic する。
    #[track_caller]
    fn wait_for(&self, what: &str, done: impl Fn(&KaraokeGate) -> bool) {
        wait_until(&self.changed, self.lock(), what, |gate| {
            done(gate).then_some(())
        });
    }

    /// `analyze` に `count` 回入るまで待つ。
    #[track_caller]
    pub fn wait_entered(&self, count: usize) {
        self.wait_for("判定に入らない", |gate| gate.entered >= count);
    }

    /// キャンセルで `count` 回止まるまで待つ。
    #[track_caller]
    pub fn wait_cancelled(&self, count: usize) {
        self.wait_for("判定がキャンセルで止まらない", |gate| {
            gate.cancelled >= count
        });
    }

    /// 止まっている呼び出しに、テンポとキーの段の割合を報告させ、報告し終えるまで待つ。
    #[track_caller]
    pub fn report(&self, tempo: f64, key: f64) {
        self.lock().report = Some((tempo, key));
        self.changed.notify_all();
        self.wait_for("判定が割合を報告しない", |gate| {
            gate.report.is_none()
        });
    }
}

impl KaraokeAnalyzer for GatedKaraokeAnalyzer {
    fn analyze(
        &self,
        _pcm: &[f32],
        _sample_rate: u32,
        tempo_progress: &dyn AnalysisProgress,
        key_progress: &dyn AnalysisProgress,
    ) -> Option<(TempoAnalysis, KeyAnalysis)> {
        let (result, panic) = {
            let mut gate = self.lock();
            gate.entered += 1;
            self.changed.notify_all();
            (gate.result.clone(), gate.panic)
        };
        assert!(!panic, "判定の計算の panic (テスト)");
        // 放されたら `true`、キャンセルで止まるのをやめたら `false`
        let released = wait_until(
            &self.changed,
            self.lock(),
            "止めた判定が放されない (テストの上限)",
            |gate| {
                if tempo_progress.is_cancelled() {
                    gate.cancelled += 1;
                    self.changed.notify_all();
                    return Some(false);
                }
                if let Some((tempo, key)) = gate.report {
                    tempo_progress.report(tempo);
                    key_progress.report(key);
                    gate.report = None;
                    self.changed.notify_all();
                }
                gate.released.then_some(true)
            },
        );
        released.then_some(result)
    }
}

/// `GatedVocalAligner` の呼び出し 1 回の入力。
#[derive(Debug, Clone, PartialEq)]
pub struct AlignerCall {
    pub sample_rate: u32,
    /// カラオケのモノラルの PCM のサンプルの数。
    pub pcm_len: usize,
    pub note_starts: Vec<Seconds>,
    pub voiced_starts: Vec<Seconds>,
    pub range: ShiftRange,
}

/// `GatedVocalAligner` の状態。
struct AlignerGate {
    release_all: bool,
    /// 個別に放した呼び出し (入った順の番号。 0 から)。
    released: Vec<usize>,
    panic: bool,
    cancelled: usize,
    /// 止まっている呼び出しに報告させる割合。 報告したら `None` に戻す。
    report: Option<f64>,
    result: AlignmentSearch,
    calls: Vec<AlignerCall>,
}

/// `align` に入った後、放されるまで止まり、決めた結果を返す歌い出しの探索。 止まっている間も、キャンセルの旗が立てば
/// 止まるのをやめて `None` を返す。 結果は、`align` に入った時点で `set_result` に与えてあるもの。
pub struct GatedVocalAligner {
    gate: Mutex<AlignerGate>,
    changed: Condvar,
}

impl GatedVocalAligner {
    /// 結果が `result` の、まだ止めている探索。 `SessionConfig::vocal_aligner` に渡す `Arc` を返す。
    pub fn new(result: AlignmentSearch) -> Arc<GatedVocalAligner> {
        Arc::new(GatedVocalAligner {
            gate: Mutex::new(AlignerGate {
                release_all: false,
                released: Vec::new(),
                panic: false,
                cancelled: 0,
                report: None,
                result,
                calls: Vec::new(),
            }),
            changed: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, AlignerGate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// これから `align` に入る呼び出しの結果を変える。
    pub fn set_result(&self, result: AlignmentSearch) {
        self.lock().result = result;
    }

    /// これより後の呼び出しも含めて、止めるのをやめる。
    pub fn release(&self) {
        self.lock().release_all = true;
        self.changed.notify_all();
    }

    /// 入った順で `index` 番目 (0 から) の呼び出しだけを放す。
    pub fn release_call(&self, index: usize) {
        self.lock().released.push(index);
        self.changed.notify_all();
    }

    /// `true` なら、`align` に入ったときに panic する。
    pub fn set_panic(&self, panic: bool) {
        self.lock().panic = panic;
    }

    /// これまでの呼び出しの入力 (入った順)。
    pub fn calls(&self) -> Vec<AlignerCall> {
        self.lock().calls.clone()
    }

    /// 条件が成り立つまで待つ。 上限を過ぎたら panic する。
    #[track_caller]
    fn wait_for(&self, what: &str, done: impl Fn(&AlignerGate) -> bool) {
        wait_until(&self.changed, self.lock(), what, |gate| {
            done(gate).then_some(())
        });
    }

    /// `align` に `count` 回入るまで待つ。
    #[track_caller]
    pub fn wait_entered(&self, count: usize) {
        self.wait_for("探索に入らない", |gate| gate.calls.len() >= count);
    }

    /// キャンセルで `count` 回止まるまで待つ。
    #[track_caller]
    pub fn wait_cancelled(&self, count: usize) {
        self.wait_for("探索がキャンセルで止まらない", |gate| {
            gate.cancelled >= count
        });
    }

    /// 止まっている呼び出しに、割合を報告させ、報告し終えるまで待つ。
    #[track_caller]
    pub fn report(&self, fraction: f64) {
        self.lock().report = Some(fraction);
        self.changed.notify_all();
        self.wait_for("探索が割合を報告しない", |gate| {
            gate.report.is_none()
        });
    }
}

impl VocalAligner for GatedVocalAligner {
    fn align(
        &self,
        karaoke_pcm: &[f32],
        sample_rate: u32,
        note_starts: &[Seconds],
        voiced_starts: &[Seconds],
        range: ShiftRange,
        progress: &dyn AnalysisProgress,
    ) -> Option<AlignmentSearch> {
        let (index, result, panic) = {
            let mut gate = self.lock();
            gate.calls.push(AlignerCall {
                sample_rate,
                pcm_len: karaoke_pcm.len(),
                note_starts: note_starts.to_vec(),
                voiced_starts: voiced_starts.to_vec(),
                range,
            });
            self.changed.notify_all();
            (gate.calls.len() - 1, gate.result.clone(), gate.panic)
        };
        assert!(!panic, "探索の計算の panic (テスト)");
        // 放されたら `true`、キャンセルで止まるのをやめたら `false`
        let released = wait_until(
            &self.changed,
            self.lock(),
            "止めた探索が放されない (テストの上限)",
            |gate| {
                if progress.is_cancelled() {
                    gate.cancelled += 1;
                    self.changed.notify_all();
                    return Some(false);
                }
                if let Some(fraction) = gate.report {
                    progress.report(fraction);
                    gate.report = None;
                    self.changed.notify_all();
                }
                (gate.release_all || gate.released.contains(&index)).then_some(true)
            },
        );
        released.then_some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_until_returns_the_value_that_step_gives_at_once() {
        let gate = Mutex::new(7);
        let changed = Condvar::new();
        let mut calls = 0;

        let value = wait_until(
            &changed,
            gate.lock().unwrap(),
            "値が返らない",
            |gate| {
                calls += 1;
                Some(*gate + 1)
            },
        );

        assert_eq!(value, 8);
        assert_eq!(calls, 1);
    }

    #[test]
    fn wait_until_returns_after_the_notice_from_another_thread() {
        let gate = Mutex::new(None);
        let changed = Condvar::new();
        std::thread::scope(|scope| {
            // ロックを持ったまま始めるので、相手のスレッドが値を置けるのは `wait_until` が待ち始めた後になる
            let guard = gate.lock().unwrap();
            scope.spawn(|| {
                *gate.lock().unwrap() = Some(42);
                changed.notify_all();
            });

            let value = wait_until(&changed, guard, "知らせが届かない", |gate| *gate);

            assert_eq!(value, 42);
        });
    }

    #[test]
    fn wait_until_panics_with_the_given_text_once_the_limit_has_passed() {
        let gate = Mutex::new(());
        let changed = Condvar::new();
        let start = Instant::now();

        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_until_within(
                Duration::from_millis(50),
                &changed,
                gate.lock().unwrap(),
                "上限を過ぎた",
                // 上限が効かなくなってもテストが固まらないように、5 秒たったら値を返す
                |_| (start.elapsed() > Duration::from_secs(5)).then_some(()),
            )
        }));

        assert!(start.elapsed() >= Duration::from_millis(50));
        let payload = caught.expect_err("上限を過ぎたら panic する");
        assert_eq!(
            payload.downcast_ref::<String>().map(String::as_str),
            Some("上限を過ぎた")
        );
    }
}
