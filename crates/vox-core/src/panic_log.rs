//! panic をログに残すフック。 vox-app の `main` が、購読者を設定した後に `install` で入れる。
//!
//! フックは、panic したスレッドの購読者 (ワーカーなら `logging::inherit` で引き継いだもの、それ以外は全体の
//! 購読者) に ERROR の行を 1 行書き、前からあるフックを続けて呼ぶ。 書き終えるのを待つのは、`install` を呼んだ
//! スレッド (UI スレッド) の panic だけで、待ちは最大 2 秒。 オーディオコールバックなどほかのスレッドの panic は
//! 待たない。 panic の扱いも終了コードも変えない。

use std::any::Any;
use std::cell::Cell;
use std::panic::{Location, PanicHookInfo};
use std::thread::ThreadId;
use std::time::Duration;

use crate::logging::{LogFlusher, SHUTDOWN_WAIT, panic_message};

/// panic の内容と位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanicRecord {
    /// 内容が `&str` か `String` のときだけの文字列。
    pub message: Option<String>,
    /// panic した位置のソースのファイル名。 位置が分からなければ空。
    pub file: String,
    /// panic した位置の行。 位置が分からなければ 0。
    pub line: u32,
}

/// フックに渡される情報から、内容と位置を取り出す。
pub fn panic_record(info: &PanicHookInfo<'_>) -> PanicRecord {
    record_of(info.payload(), info.location())
}

pub(crate) fn record_of(
    payload: &(dyn Any + Send),
    location: Option<&Location<'_>>,
) -> PanicRecord {
    PanicRecord {
        message: panic_message(payload).map(str::to_string),
        file: location.map_or_else(String::new, |place| place.file().to_string()),
        line: location.map_or(0, Location::line),
    }
}

thread_local! {
    /// このスレッドが、フックの中で行を書いている最中かどうかの印。
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

/// 印を立てている間だけ生きる。 drop で印を下ろす。
struct Entered;

impl Entered {
    /// 印を立てる。 すでに立っていたら (入り直し) `None`。
    fn enter() -> Option<Entered> {
        let first = IN_HOOK
            .try_with(|flag| !flag.replace(true))
            .unwrap_or(false);
        first.then_some(Entered)
    }
}

impl Drop for Entered {
    fn drop(&mut self) {
        let _ = IN_HOOK.try_with(|flag| flag.set(false));
    }
}

/// フックの状態。
pub(crate) struct Hook {
    flusher: LogFlusher,
    main_thread: ThreadId,
    wait: Duration,
}

impl Hook {
    /// 呼んだスレッドを UI スレッドとして覚える。 書き終えるのを待つ上限は `wait`。
    pub(crate) fn new(flusher: LogFlusher, wait: Duration) -> Hook {
        Hook {
            flusher,
            main_thread: std::thread::current().id(),
            wait,
        }
    }

    /// panic 1 回分の処理。 行を書き、UI スレッドなら書き終えるのを待ち、最後に `previous` を呼ぶ。
    pub(crate) fn run(
        &self,
        payload: &(dyn Any + Send),
        location: Option<&Location<'_>>,
        previous: impl FnOnce(),
    ) {
        // 行を書いている途中で入り直したときは、書かず、待たずに、前のフックだけを呼ぶ
        if let Some(_entered) = Entered::enter() {
            write_line(&record_of(payload, location));
            if std::thread::current().id() == self.main_thread {
                let _ = self.flusher.flush(self.wait);
            }
        }
        previous();
    }
}

/// panic の行を 1 行書く。 内容が文字でなければ、内容は書かず位置だけ書く。
/// `message` は tracing の本文の名前と重なり、行が壊れるため、フィールドの名前は `panic_message` にする。
fn write_line(record: &PanicRecord) {
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("<unnamed>");
    match &record.message {
        Some(text) => tracing::error!(
            panic_message = %text,
            file = %record.file,
            line = record.line,
            thread = %thread_name,
            "panic"
        ),
        None => tracing::error!(
            file = %record.file,
            line = record.line,
            thread = %thread_name,
            "panic"
        ),
    }
}

/// panic のフックを入れる。 前のフックを取り、新しいフックの最後に呼ぶ。 呼んだスレッドを UI スレッドとして覚える。
pub fn install(flusher: LogFlusher) {
    let hook = Hook::new(flusher, SHUTDOWN_WAIT);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        hook.run(info.payload(), info.location(), || previous(info));
    }));
}
