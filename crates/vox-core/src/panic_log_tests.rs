//! panic のフックのテスト (feature doc f153 の X6・X7)。 期待値は literal か、テストで作った値。
//! フックの本体 (`Hook::run`) を直接呼んで確かめる。 プロセス全体のフックは、ワーカーの panic のテストだけが
//! `install_once_for_tests` で入れる。 全体の購読者は設定せず、テストのスレッドだけの購読者を使う。

use std::panic::Location;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use tracing::dispatcher::DefaultGuard;
use tracing::{Dispatch, Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};

use crate::logging::{LogFs, Logging, RealLogFs, inherit, start};
use crate::logging_tests::{Gate, GatedFs};
use crate::panic_log::{self, Hook, record_of};
use crate::test_doubles::clock::FakeClock;
use crate::test_support::{TempDir, keep_interest_dispatch};

const FLUSH_LIMIT: Duration = Duration::from_secs(10);

/// 一時フォルダに書くログを始め、このスレッドの購読者にする。
struct Probe {
    _guard: DefaultGuard,
    logging: Logging,
    temp: TempDir,
}

impl Probe {
    fn start() -> Probe {
        Probe::start_with(Arc::new(RealLogFs))
    }

    fn start_with(fs: Arc<dyn LogFs>) -> Probe {
        let temp = TempDir::new("panic-log");
        let clock = FakeClock::new(1_000_000_000);
        let logging = start(temp.path().join("logs"), &*clock, 1, fs);
        keep_interest_dispatch();
        let guard = tracing::dispatcher::set_default(&logging.dispatch());
        Probe {
            _guard: guard,
            logging,
            temp,
        }
    }

    /// 書き終えるのを待ち、書かれたすべての行を返す。
    fn lines(&self) -> Vec<String> {
        assert!(self.logging.flush(FLUSH_LIMIT), "ログを書き終えない");
        let path = self.temp.path().join("logs").join(self.logging.file_name());
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

/// 待ちの上限が `wait` のフック。 呼んだスレッドが UI スレッドになる。
fn hook_of(probe: &Probe, wait: Duration) -> Hook {
    Hook::new(probe.logging.flusher(), wait)
}

// ---- 内容と位置 ----

#[test]
fn a_text_panic_writes_its_message_and_location() {
    let probe = Probe::start();
    let hook = hook_of(&probe, FLUSH_LIMIT);

    let first_line = line!() + 1;
    let first_location = Location::caller();
    hook.run(&"boom str", Some(first_location), || {});
    let second_line = line!() + 1;
    let second_location = Location::caller();
    hook.run(&String::from("boom string"), Some(second_location), || {});

    let lines = probe.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    for (line, message, expected_line) in [
        (&lines[0], "boom str", first_line),
        (&lines[1], "boom string", second_line),
    ] {
        assert!(line.contains(" ERROR "), "{line}");
        assert!(
            line.contains(&format!("panic_message={message} ")),
            "{line}"
        );
        assert!(line.contains("panic_log_tests.rs"), "{line}");
        assert!(line.contains(&format!("line={expected_line} ")), "{line}");
    }
}

#[test]
fn a_non_text_panic_writes_only_its_location() {
    let probe = Probe::start();
    let hook = hook_of(&probe, FLUSH_LIMIT);

    let expected_line = line!() + 1;
    let location = Location::caller();
    hook.run(&42_i32, Some(location), || {});

    let lines = probe.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(" ERROR "), "{}", lines[0]);
    assert!(!lines[0].contains("panic_message"), "{}", lines[0]);
    assert!(lines[0].contains("panic_log_tests.rs"), "{}", lines[0]);
    assert!(
        lines[0].contains(&format!("line={expected_line} ")),
        "{}",
        lines[0]
    );
}

#[test]
fn the_record_holds_the_text_message_and_the_location() {
    let expected_line = line!() + 1;
    let location = Location::caller();

    let text = record_of(&"boom str", Some(location));
    let owned = record_of(&String::from("boom string"), Some(location));
    let other = record_of(&7_u8, Some(location));
    let without_location = record_of(&"no place", None);

    assert_eq!(text.message.as_deref(), Some("boom str"));
    assert_eq!(owned.message.as_deref(), Some("boom string"));
    assert_eq!(other.message, None);
    assert!(text.file.ends_with("panic_log_tests.rs"), "{}", text.file);
    assert_eq!(text.line, expected_line);
    assert_eq!(without_location.message.as_deref(), Some("no place"));
    assert_eq!(without_location.file, "");
    assert_eq!(without_location.line, 0);
}

// ---- 前のフック ----

#[test]
fn the_previous_hook_still_runs() {
    let probe = Probe::start();
    let hook = hook_of(&probe, FLUSH_LIMIT);
    let calls = AtomicUsize::new(0);

    hook.run(&"boom", Some(Location::caller()), || {
        calls.fetch_add(1, Ordering::SeqCst);
    });

    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(probe.lines().len(), 1);
}

// ---- 入り直さない ----

/// 出来事を 1 つ書くたびに 1 回だけ、フックを入り直す購読者の層。 入り直した処理にかかった時間を覚える。
struct Reenter {
    hook: Arc<Hook>,
    gate: Arc<Gate>,
    events: AtomicUsize,
    inner_previous_calls: Arc<AtomicUsize>,
    inner_millis: AtomicU64,
}

/// `Reenter` を購読者の層にする。
struct ReenterLayer(Arc<Reenter>);

impl<S: Subscriber> Layer<S> for ReenterLayer {
    fn on_event(&self, _event: &Event<'_>, _ctx: Context<'_, S>) {
        self.0.on_event();
    }
}

impl Reenter {
    fn on_event(&self) {
        if self.events.fetch_add(1, Ordering::SeqCst) != 0 {
            return;
        }
        // 行を書いている途中にフックへ入り直す。 入り直した側は、待たず、前のフックだけを呼ぶ
        let started = Instant::now();
        let calls = Arc::clone(&self.inner_previous_calls);
        self.hook.run(&"inner", None, || {
            calls.fetch_add(1, Ordering::SeqCst);
        });
        self.inner_millis
            .store(started.elapsed().as_millis() as u64, Ordering::SeqCst);
        // 外側が書き終えるのを待てるように、書き込みを再開する
        self.gate.open();
    }
}

#[test]
fn a_panic_inside_the_hook_does_not_reenter() {
    let gate = Gate::new();
    let probe = Probe::start_with(Arc::new(GatedFs {
        gate: Arc::clone(&gate),
    }));
    // 書き込みが止まっていて、書き終えていない行が 1 つある
    probe.logging.send_line(b"pending\n".to_vec());
    let hook = Arc::new(hook_of(&probe, Duration::from_secs(5)));
    let inner_previous_calls = Arc::new(AtomicUsize::new(0));
    let layer = Arc::new(Reenter {
        hook: Arc::clone(&hook),
        gate: Arc::clone(&gate),
        events: AtomicUsize::new(0),
        inner_previous_calls: Arc::clone(&inner_previous_calls),
        inner_millis: AtomicU64::new(u64::MAX),
    });
    let dispatch =
        Dispatch::new(tracing_subscriber::registry().with(ReenterLayer(Arc::clone(&layer))));
    let outer_previous_calls = AtomicUsize::new(0);

    tracing::dispatcher::with_default(&dispatch, || {
        hook.run(&"outer", Some(Location::caller()), || {
            outer_previous_calls.fetch_add(1, Ordering::SeqCst);
        });
    });

    assert_eq!(layer.events.load(Ordering::SeqCst), 1);
    assert_eq!(inner_previous_calls.load(Ordering::SeqCst), 1);
    assert_eq!(outer_previous_calls.load(Ordering::SeqCst), 1);
    // 入り直していれば、止まった書き込みを 5 秒まで待つ
    let inner_millis = layer.inner_millis.load(Ordering::SeqCst);
    assert!(inner_millis < 1000, "{inner_millis} ミリ秒かかった");
}

// ---- 待つのは UI スレッドだけ ----

#[test]
fn the_installing_thread_waits_for_the_line_but_other_threads_do_not() {
    let gate = Gate::new();
    let probe = Probe::start_with(Arc::new(GatedFs {
        gate: Arc::clone(&gate),
    }));
    let wait = Duration::from_millis(1000);
    let hook = Arc::new(hook_of(&probe, wait));

    // 書き込みが止まっていても、入れたスレッドは待ちの上限で抜ける
    let started = Instant::now();
    hook.run(&"on the ui thread", Some(Location::caller()), || {});
    let ui_elapsed = started.elapsed();

    // ほかのスレッド (コールバック相当) は、待たずに抜ける
    let other_hook = Arc::clone(&hook);
    let other_elapsed = std::thread::spawn(inherit(move || {
        let started = Instant::now();
        other_hook.run(&"on another thread", Some(Location::caller()), || {});
        started.elapsed()
    }))
    .join()
    .unwrap();
    gate.open();

    assert!(
        ui_elapsed >= Duration::from_millis(900),
        "{ui_elapsed:?} で抜けた"
    );
    assert!(ui_elapsed < Duration::from_secs(5), "{ui_elapsed:?}");
    assert!(
        other_elapsed < Duration::from_millis(500),
        "{other_elapsed:?} かかった"
    );
    // 書き込みを再開すれば、2 行とも書かれる
    assert_eq!(probe.lines().len(), 2);
}

#[test]
fn a_flushed_line_lets_the_installing_thread_go_at_once() {
    let probe = Probe::start();
    let hook = hook_of(&probe, Duration::from_secs(5));

    let started = Instant::now();
    hook.run(&"boom", Some(Location::caller()), || {});

    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(probe.lines().len(), 1);
}

// ---- プロセス全体のフック (ワーカーの panic のテストが使う) ----

/// プロセス全体のフックを、このテストのプロセスで 1 回だけ入れる。 待ちの対象のログは持たない (行は、panic した
/// スレッドの購読者に書かれる)。
pub(crate) fn install_once_for_tests() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let temp = TempDir::new("panic-log-hook");
        let clock = FakeClock::new(1_000_000_000);
        let logging = start(temp.path().join("logs"), &*clock, 1, Arc::new(RealLogFs));
        panic_log::install(logging.flusher());
    });
}
