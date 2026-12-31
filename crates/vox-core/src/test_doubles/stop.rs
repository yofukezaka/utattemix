//! 処理を止める仕掛け。 テストは、処理が止まる位置に届くのを待ってから、再開させる。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 止まったままのテストを失敗させるための待ちの上限。 同期はチャンネルと条件変数で取る。
const WAIT_LIMIT: Duration = Duration::from_secs(30);

/// 開くまで止める門。 一度開いたら開いたままにする。 30 秒を過ぎたら panic する。
pub struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub fn new() -> Arc<Gate> {
        Arc::new(Gate {
            open: Mutex::new(false),
            changed: Condvar::new(),
        })
    }

    /// 開くまで待つ。
    #[track_caller]
    pub fn wait_open(&self) {
        self.wait_open_within(WAIT_LIMIT);
    }

    #[track_caller]
    fn wait_open_within(&self, limit: Duration) {
        let guard = self.open.lock().unwrap();
        let (guard, timeout) = self
            .changed
            .wait_timeout_while(guard, limit, |open| !*open)
            .unwrap();
        assert!(!timeout.timed_out(), "止まった処理が再開されない");
        drop(guard);
    }

    /// 開くか `given_up` が真になるまで待つ。
    #[track_caller]
    fn wait_open_unless(&self, given_up: impl Fn() -> bool) {
        let started = Instant::now();
        let mut open = self.open.lock().unwrap();
        while !*open && !given_up() {
            assert!(started.elapsed() < WAIT_LIMIT, "止まった処理が再開されない");
            // `given_up` は知らせてくれないので、短い間隔で見直す
            let step = Duration::from_millis(1);
            open = self.changed.wait_timeout(open, step).unwrap().0;
        }
    }

    pub fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

/// テストから、止まったことを待って再開させる手。
pub struct StopHandle {
    arrived: Mutex<Receiver<()>>,
    gate: Arc<Gate>,
}

impl StopHandle {
    /// 処理が止まる位置に届くまで待つ。 30 秒を過ぎたら panic する。
    #[track_caller]
    pub fn wait_arrived(&self) {
        self.wait_arrived_within(WAIT_LIMIT);
    }

    #[track_caller]
    fn wait_arrived_within(&self, limit: Duration) {
        let message = self.arrived.lock().unwrap().recv_timeout(limit);
        assert!(message.is_ok(), "ジョブが止まる位置に届く: {message:?}");
    }

    /// 再開させる。
    pub fn release(&self) {
        self.gate.open();
    }
}

/// 呼ばれるたびに到着を知らせ、再開するまで止まる側。 一度再開した後は、知らせるだけで止まらない。
#[derive(Clone)]
pub struct StopPoint {
    arrived: Sender<()>,
    gate: Arc<Gate>,
}

impl StopPoint {
    /// 止まる側と、テストの側の手の組。
    pub fn new() -> (StopPoint, StopHandle) {
        let (arrived_tx, arrived_rx) = channel();
        let gate = Gate::new();
        let handle = StopHandle {
            arrived: Mutex::new(arrived_rx),
            gate: Arc::clone(&gate),
        };
        let point = StopPoint {
            arrived: arrived_tx,
            gate,
        };
        (point, handle)
    }

    /// 到着を知らせて、再開されるまで止まる。
    #[track_caller]
    pub fn stop(&self) {
        let _ = self.arrived.send(());
        self.gate.wait_open();
    }

    /// 到着を知らせて、再開されるか `given_up` が真になるまで止まる。
    #[track_caller]
    pub fn stop_unless(&self, given_up: impl Fn() -> bool) {
        let _ = self.arrived.send(());
        self.gate.wait_open_unless(given_up);
    }

    /// 止まる側から再開させる (後始末で、手を持たない所から開けるため)。
    pub fn release(&self) {
        self.gate.open();
    }
}

/// 最初の 1 回だけ、テストが再開させるまで止まる側。
pub struct StopSignal {
    point: StopPoint,
    fired: AtomicBool,
}

impl StopSignal {
    pub fn new() -> (Arc<StopSignal>, Arc<StopHandle>) {
        let (point, handle) = StopPoint::new();
        let signal = Arc::new(StopSignal {
            point,
            fired: AtomicBool::new(false),
        });
        (signal, Arc::new(handle))
    }

    /// 最初の呼び出しだけ、到着を知らせて止まる。 2 回目からはすぐ戻る。
    #[track_caller]
    pub fn fire(&self) {
        if !self.fired.swap(true, Ordering::SeqCst) {
            self.point.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;

    /// 止まっているはずの処理が終わらないことを確かめる時間。
    const STILL_STOPPED: Duration = Duration::from_millis(50);

    /// `run` の panic の文。 panic しなければ空の文字列。
    fn panic_message(run: impl FnOnce()) -> String {
        let Err(payload) = catch_unwind(AssertUnwindSafe(run)) else {
            return String::new();
        };
        match payload.downcast_ref::<&str>() {
            Some(message) => (*message).to_string(),
            None => payload
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default(),
        }
    }

    /// 別のスレッドで `run` を呼び、戻ったら知らせる受け口を返す。
    fn run_in_thread(run: impl FnOnce() + Send + 'static) -> Receiver<()> {
        let (done_tx, done_rx) = channel();
        std::thread::spawn(move || {
            run();
            let _ = done_tx.send(());
        });
        done_rx
    }

    #[test]
    fn a_gate_blocks_until_it_is_opened() {
        let gate = Gate::new();
        let waiting = Arc::clone(&gate);
        let done = run_in_thread(move || waiting.wait_open());
        assert!(
            done.recv_timeout(STILL_STOPPED).is_err(),
            "開く前に終わった"
        );
        gate.open();
        assert!(done.recv_timeout(WAIT_LIMIT).is_ok(), "開いたら終わる");
        // 開いた後は、待たずに戻る
        gate.wait_open_within(Duration::ZERO);
    }

    #[test]
    fn a_gate_fails_after_the_limit() {
        let gate = Gate::new();
        let message = panic_message(|| gate.wait_open_within(Duration::from_millis(50)));
        assert_eq!(message, "止まった処理が再開されない");
    }

    #[test]
    fn a_handle_fails_when_nothing_arrives() {
        // 止まる側は持ったままにする (捨てると、上限を待たずに失敗する)
        let (_point, handle) = StopPoint::new();
        let message = panic_message(|| handle.wait_arrived_within(Duration::from_millis(50)));
        assert!(
            message.starts_with("ジョブが止まる位置に届く"),
            "{message:?}"
        );
    }

    #[test]
    fn the_limit_is_thirty_seconds() {
        assert_eq!(WAIT_LIMIT, Duration::from_secs(30));
    }

    #[test]
    fn a_stop_point_stops_every_time() {
        let (point, handle) = StopPoint::new();
        let other = point.clone();
        let first = run_in_thread(move || point.stop());
        let second = run_in_thread(move || other.stop());
        handle.wait_arrived();
        handle.wait_arrived();
        assert!(
            first.recv_timeout(STILL_STOPPED).is_err(),
            "1 つ目が再開の前に終わった"
        );
        assert!(
            second.recv_timeout(STILL_STOPPED).is_err(),
            "2 つ目が再開の前に終わった"
        );
        handle.release();
        assert!(first.recv_timeout(WAIT_LIMIT).is_ok(), "1 つ目が終わる");
        assert!(second.recv_timeout(WAIT_LIMIT).is_ok(), "2 つ目が終わる");
    }

    #[test]
    fn a_stop_signal_stops_only_the_first_time() {
        let (signal, handle) = StopSignal::new();
        let other = Arc::clone(&signal);
        let first = run_in_thread(move || signal.fire());
        handle.wait_arrived();
        let second = run_in_thread(move || other.fire());
        assert!(
            second.recv_timeout(Duration::from_secs(5)).is_ok(),
            "2 回目は止まらない"
        );
        assert!(
            first.recv_timeout(STILL_STOPPED).is_err(),
            "1 回目が再開の前に終わった"
        );
        handle.release();
        assert!(first.recv_timeout(WAIT_LIMIT).is_ok(), "1 回目が終わる");
    }
}
