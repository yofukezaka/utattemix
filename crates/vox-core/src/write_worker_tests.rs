//! `write_worker` のテスト。 依頼は数字、結果は文字列の偽の `WriteHandler` を使う。 期待値は literal で書く。

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};

use super::{WriteHandler, WriteWorker};

/// 止まったテストを失敗させるためだけの上限。
const LIMIT: Duration = Duration::from_secs(30);

struct FakeHandler {
    /// 処理した依頼 (処理した順)。
    handled: Arc<Mutex<Vec<u32>>>,
    /// この依頼は、始めたことを知らせてから、門が開くまで止まる。
    block_on: Option<u32>,
    arrived: Sender<()>,
    gate: Receiver<()>,
    /// この依頼はパニックする。
    panic_on: Option<u32>,
    /// 1 件の処理にかける時間。
    delay: Duration,
}

/// テストから `FakeHandler` を見る口。
struct Probe {
    handled: Arc<Mutex<Vec<u32>>>,
    arrived: Receiver<()>,
    release: Sender<()>,
}

fn fake() -> (FakeHandler, Probe) {
    let handled = Arc::new(Mutex::new(Vec::new()));
    let (arrived_tx, arrived) = bounded(1);
    let (release, gate) = bounded(1);
    let handler = FakeHandler {
        handled: Arc::clone(&handled),
        block_on: None,
        arrived: arrived_tx,
        gate,
        panic_on: None,
        delay: Duration::ZERO,
    };
    let probe = Probe {
        handled,
        arrived,
        release,
    };
    (handler, probe)
}

impl WriteHandler for FakeHandler {
    type Request = u32;
    type Output = String;
    const THREAD_NAME: &'static str = "fake-writer";
    const PANIC_LOG_NAME: &'static str = "fake_write";

    fn handle(&mut self, request: &u32) -> String {
        if self.block_on == Some(*request) {
            let _ = self.arrived.send(());
            let _ = self.gate.recv_timeout(LIMIT);
        }
        std::thread::sleep(self.delay);
        self.handled.lock().unwrap().push(*request);
        if self.panic_on == Some(*request) {
            panic!("偽の処理のパニック (テスト)");
        }
        format!("done {request}")
    }

    fn after_panic(&mut self, request: &u32) -> String {
        format!("panicked {request}")
    }
}

fn rejected(request: u32) -> String {
    format!("rejected {request}")
}

/// 別のスレッドで捨てて、戻ったことを知らせる受け口を返す。 戻らなくても、テストはアサーションで落ちる。
fn drop_in_background(worker: WriteWorker<FakeHandler>) -> Receiver<()> {
    let (done_tx, done) = bounded(1);
    std::thread::spawn(move || {
        drop(worker);
        let _ = done_tx.send(());
    });
    done
}

#[test]
fn results_come_back_in_the_order_given() {
    let (handler, _probe) = fake();
    let worker = WriteWorker::start(handler);

    worker.submit(1, rejected);
    worker.submit(2, rejected);
    worker.submit(3, rejected);
    assert!(worker.wait_idle_for(LIMIT));

    assert_eq!(worker.try_recv_result(), Some("done 1".to_string()));
    assert_eq!(worker.try_recv_result(), Some("done 2".to_string()));
    assert_eq!(worker.try_recv_result(), Some("done 3".to_string()));
    assert_eq!(worker.try_recv_result(), None);
}

#[test]
fn dropping_an_idle_worker_returns() {
    let (handler, _probe) = fake();
    let worker = WriteWorker::start(handler);

    let done = drop_in_background(worker);

    assert!(done.recv_timeout(LIMIT).is_ok(), "捨てても戻らない");
}

#[test]
fn dropping_the_worker_finishes_every_queued_request() {
    let (mut handler, probe) = fake();
    handler.block_on = Some(1);
    let worker = WriteWorker::start(handler);

    worker.submit(1, rejected);
    worker.submit(2, rejected);
    worker.submit(3, rejected);
    assert!(
        probe.arrived.recv_timeout(LIMIT).is_ok(),
        "1 件目が始まらない"
    );
    let done = drop_in_background(worker);
    assert!(
        done.recv_timeout(Duration::from_millis(100)).is_err(),
        "依頼が残っているのに戻った"
    );

    probe.release.send(()).unwrap();

    assert!(done.recv_timeout(LIMIT).is_ok(), "捨てても戻らない");
    assert_eq!(*probe.handled.lock().unwrap(), [1, 2, 3]);
}

#[test]
fn a_panic_is_answered_by_the_handler_and_the_next_request_is_handled() {
    let (mut handler, _probe) = fake();
    handler.panic_on = Some(2);
    let worker = WriteWorker::start(handler);

    worker.submit(1, rejected);
    worker.submit(2, rejected);
    worker.submit(3, rejected);
    assert!(worker.wait_idle_for(LIMIT));

    assert_eq!(worker.try_recv_result(), Some("done 1".to_string()));
    assert_eq!(worker.try_recv_result(), Some("panicked 2".to_string()));
    assert_eq!(worker.try_recv_result(), Some("done 3".to_string()));
    assert_eq!(worker.try_recv_result(), None);
}

#[test]
fn the_result_is_available_once_idle() {
    let (mut handler, _probe) = fake();
    handler.delay = Duration::from_millis(100);
    let worker = WriteWorker::start(handler);

    worker.submit(1, rejected);
    assert!(worker.wait_idle_for(LIMIT));

    assert_eq!(worker.try_recv_result(), Some("done 1".to_string()));
}

#[test]
fn the_result_is_sent_before_the_pending_count_goes_down() {
    let (mut handler, probe) = fake();
    handler.block_on = Some(1);
    let worker = WriteWorker::start(handler);

    worker.submit(1, rejected);
    assert!(
        probe.arrived.recv_timeout(LIMIT).is_ok(),
        "1 件目が始まらない"
    );
    // 待ちの数の鍵を握っている間は、ワーカーは数を減らせない。 結果は先に届いている
    let count = worker.pending.0.lock().unwrap();
    probe.release.send(()).unwrap();

    assert_eq!(
        worker.results.recv_timeout(Duration::from_secs(5)),
        Ok("done 1".to_string())
    );
    assert_eq!(*count, 1);
}

#[test]
fn wait_idle_for_reports_a_timeout() {
    let (mut handler, probe) = fake();
    handler.block_on = Some(1);
    let worker = WriteWorker::start(handler);

    worker.submit(1, rejected);
    assert!(
        probe.arrived.recv_timeout(LIMIT).is_ok(),
        "1 件目が始まらない"
    );
    assert!(!worker.wait_idle_for(Duration::from_millis(50)));

    probe.release.send(()).unwrap();
    assert!(worker.wait_idle_for(LIMIT));
}

#[test]
fn a_worker_that_cannot_start_rejects_every_request() {
    let (handler, probe) = fake();
    let worker = WriteWorker::start_with(handler, |_, _| {
        Err(io::Error::other("スレッドを始められない (テスト)"))
    });

    worker.submit(1, rejected);
    worker.submit(2, rejected);

    assert_eq!(worker.try_recv_result(), Some("rejected 1".to_string()));
    assert_eq!(worker.try_recv_result(), Some("rejected 2".to_string()));
    assert_eq!(worker.try_recv_result(), None);
    assert!(worker.wait_idle_for(Duration::ZERO));
    assert_eq!(probe.handled.lock().unwrap().len(), 0);
}

#[test]
fn a_request_that_cannot_be_sent_is_rejected() {
    let (handler, probe) = fake();
    // 渡された処理をその場で捨てると、依頼の受け手が閉じる
    let worker = WriteWorker::start_with(handler, |builder, body| {
        drop(body);
        builder.spawn(|| {})
    });

    worker.submit(1, rejected);

    assert_eq!(worker.try_recv_result(), Some("rejected 1".to_string()));
    assert_eq!(worker.try_recv_result(), None);
    assert!(worker.wait_idle_for(Duration::ZERO), "待ちの数が残っている");
    assert_eq!(probe.handled.lock().unwrap().len(), 0);
}
