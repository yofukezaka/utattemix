//! 場所の問い合わせと一時ファイルの削除を、呼んだスレッドと別のスレッドで行う。 応答しない場所 (電源の切れた
//! NAS など) の操作は途中でやめられないので、呼ぶ側は終わりを待たずに先へ進み、スレッドを置き去りにする。
//! レンダリングのワーカープールは使わない (止まった問い合わせが、再生のためのレンダリングをふさぐため)。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, bounded};

use crate::logging;

/// 問い合わせのスレッドの名前。
const THREAD_NAME: &str = "export-place-query";

/// 結果を待つ間に、キャンセルを見る間隔。
const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(20);

/// 別のスレッドで行う操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueryKind {
    /// 書き出し先のファイルがあるか。
    Existing,
    /// 音を作る前の、使用中の音源の確認。
    FirstCheck,
    /// 置き換えの直前の、使用中の音源の確認。
    LastCheck,
    /// 一時ファイルの削除。
    RemoveTmp,
}

/// 結果を受け取れない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueryError {
    /// 待つ間にキャンセルが要求された。
    Cancelled,
    /// 上限の時間が過ぎた。
    TimedOut,
    /// スレッドを作れないか、panic した。
    Failed,
}

/// 別のスレッドで操作を行う口。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PlaceQueries {
    /// スレッドの作成を失敗させる種類 (テスト用)。
    #[cfg(test)]
    failing: Option<QueryKind>,
}

impl PlaceQueries {
    /// 種類 `kind` のスレッドの作成だけを失敗させる口 (テスト用。 `None` はどれも失敗させない)。
    #[cfg(test)]
    pub(crate) fn failing(kind: Option<QueryKind>) -> PlaceQueries {
        PlaceQueries { failing: kind }
    }

    /// `query` を別のスレッドで行い、結果と `cancel` の早い方で戻る。 時間切れは設けない。 キャンセルで戻ると、
    /// スレッドは置き去りになる。 `query` は、同じ旗を見て、続きの問い合わせをやめること。
    pub(crate) fn ask<T: Send + 'static>(
        &self,
        kind: QueryKind,
        cancel: &AtomicBool,
        query: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, QueryError> {
        if cancel.load(Ordering::SeqCst) {
            return Err(QueryError::Cancelled);
        }
        let receiver = self.spawn(kind, query)?;
        loop {
            let received = receiver.recv_timeout(CANCEL_CHECK_INTERVAL);
            // 結果と同時にキャンセルが要求されていれば、キャンセルとする
            if cancel.load(Ordering::SeqCst) {
                return Err(QueryError::Cancelled);
            }
            match received {
                Ok(answer) => return Ok(answer),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(QueryError::Failed),
            }
        }
    }

    /// `task` を別のスレッドで行い、`limit` を上限に終わりを待つ。 過ぎたら、スレッドは置き去りになる。
    pub(crate) fn run_within<T: Send + 'static>(
        &self,
        kind: QueryKind,
        limit: Duration,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, QueryError> {
        self.spawn(kind, task)?
            .recv_timeout(limit)
            .map_err(|error| match error {
                RecvTimeoutError::Timeout => QueryError::TimedOut,
                RecvTimeoutError::Disconnected => QueryError::Failed,
            })
    }

    /// `task` を行うスレッドを作り、結果の受け口を返す。 `task` の panic はログに書き、何も送らない。
    fn spawn<T: Send + 'static>(
        &self,
        kind: QueryKind,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Result<Receiver<T>, QueryError> {
        let (sender, receiver) = bounded(1);
        let worker = logging::inherit(move || {
            match catch_unwind(AssertUnwindSafe(task)) {
                // 受ける側が待つのをやめていれば、送れない
                Ok(answer) => drop(sender.send(answer)),
                Err(payload) => logging::log_panic(THREAD_NAME, payload.as_ref()),
            }
        });
        #[cfg(test)]
        if self.failing == Some(kind) {
            return Err(QueryError::Failed);
        }
        // `thread::spawn` は作れないと panic するので、使わない (後始末の途中でも呼ぶため)
        std::thread::Builder::new()
            .name(THREAD_NAME.to_string())
            .spawn(worker)
            .map_err(|error| {
                tracing::warn!(kind = ?kind, error = %error, "export query thread not started");
                QueryError::Failed
            })?;
        Ok(receiver)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use crossbeam_channel::bounded;

    use super::*;
    use crate::test_doubles::stop::StopSignal;
    use crate::test_support::{Capture, WAIT_LIMIT};

    fn flag() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    #[test]
    fn the_query_runs_on_its_own_thread() {
        let here = std::thread::current().id();

        let answer = PlaceQueries::default().ask(QueryKind::Existing, &flag(), || {
            let thread = std::thread::current();
            (thread.id(), thread.name().map(str::to_string))
        });

        assert_eq!(
            answer
                .as_ref()
                .map(|(id, name)| (*id != here, name.clone())),
            Ok((true, Some("export-place-query".to_string())))
        );
    }

    #[test]
    fn a_cancel_ends_the_wait_while_the_query_is_still_stopped() {
        let (signal, stop) = StopSignal::new();
        let cancel = flag();
        let (done_tx, done_rx) = bounded(1);
        let asked = Arc::clone(&cancel);
        std::thread::spawn(move || {
            let answer = PlaceQueries::default().ask(QueryKind::FirstCheck, &asked, move || {
                signal.fire();
                7
            });
            let _ = done_tx.send(answer);
        });
        stop.wait_arrived();
        assert!(done_rx.try_recv().is_err(), "キャンセルの前は待つ");

        cancel.store(true, Ordering::SeqCst);

        assert_eq!(
            done_rx.recv_timeout(WAIT_LIMIT),
            Ok(Err(QueryError::Cancelled))
        );
        stop.release();
    }

    #[test]
    fn a_query_is_not_started_after_a_cancel() {
        let cancel = flag();
        cancel.store(true, Ordering::SeqCst);
        let ran = flag();
        let set = Arc::clone(&ran);

        let answer = PlaceQueries::default().ask(QueryKind::LastCheck, &cancel, move || {
            set.store(true, Ordering::SeqCst)
        });

        assert_eq!(answer, Err(QueryError::Cancelled));
        assert!(!ran.load(Ordering::SeqCst), "問い合わせない");
    }

    #[test]
    fn an_answer_that_comes_after_the_cancel_is_dropped() {
        let cancel = flag();
        let set = Arc::clone(&cancel);

        let answer = PlaceQueries::default().ask(QueryKind::LastCheck, &cancel, move || {
            set.store(true, Ordering::SeqCst);
            7
        });

        assert_eq!(answer, Err(QueryError::Cancelled));
    }

    #[test]
    fn a_panicking_query_is_a_failure_and_is_logged() {
        let capture = Capture::start();

        let answer: Result<u8, _> =
            PlaceQueries::default().ask(QueryKind::FirstCheck, &flag(), || {
                panic!("問い合わせの panic (テスト)")
            });

        assert_eq!(answer, Err(QueryError::Failed));
        let lines = capture.lines("panic caught");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("task=export-place-query"), "{lines:?}");
    }

    #[test]
    fn only_the_chosen_kind_fails_to_start() {
        let kinds = [
            QueryKind::Existing,
            QueryKind::FirstCheck,
            QueryKind::LastCheck,
            QueryKind::RemoveTmp,
        ];
        for failing in kinds {
            let queries = PlaceQueries::failing(Some(failing));
            for kind in kinds {
                let expected = if kind == failing {
                    Err(QueryError::Failed)
                } else {
                    Ok(7)
                };
                assert_eq!(
                    queries.ask(kind, &flag(), || 7),
                    expected,
                    "{failing:?} {kind:?}"
                );
            }
        }
    }

    #[test]
    fn a_task_is_waited_for_up_to_the_limit() {
        let queries = PlaceQueries::default();
        assert_eq!(
            queries.run_within(QueryKind::RemoveTmp, WAIT_LIMIT, || 7),
            Ok(7)
        );

        let (signal, stop) = StopSignal::new();
        let started = Instant::now();
        let answer = queries.run_within(
            QueryKind::RemoveTmp,
            Duration::from_millis(100),
            move || signal.fire(),
        );

        assert_eq!(answer, Err(QueryError::TimedOut));
        assert!(
            started.elapsed() >= Duration::from_millis(100),
            "上限まで待つ"
        );
        stop.wait_arrived();
        stop.release();
    }
}
