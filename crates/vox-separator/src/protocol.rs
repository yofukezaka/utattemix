//! 失敗の種類と、標準出力に書く行。 行の鍵と値はアプリとの取り決め。

use std::io::Write;

use serde_json::{Value, json};

use crate::adapter::Adapter;

/// 失敗の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Other,
    Usage,
    Model,
    Gpu,
    Input,
    Output,
    Runtime,
}

impl FailureKind {
    pub fn exit_code(self) -> u8 {
        match self {
            FailureKind::Other => 1,
            FailureKind::Usage => 2,
            FailureKind::Model => 3,
            FailureKind::Gpu => 4,
            FailureKind::Input => 5,
            FailureKind::Output => 6,
            FailureKind::Runtime => 7,
        }
    }

    /// `error` の行の `kind`。
    pub fn name(self) -> &'static str {
        match self {
            FailureKind::Other => "other",
            FailureKind::Usage => "usage",
            FailureKind::Model => "model",
            FailureKind::Gpu => "gpu",
            FailureKind::Input => "input",
            FailureKind::Output => "output",
            FailureKind::Runtime => "runtime",
        }
    }
}

/// 失敗。 `message` はログに残すための文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
}

impl Failure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Failure {
        Failure {
            kind,
            message: message.into(),
        }
    }
}

pub(crate) fn gpu_line(adapter: Option<&Adapter>) -> Value {
    let adapter = adapter
        .map(|adapter| json!({"name": adapter.name, "dedicated_bytes": adapter.dedicated_bytes}));
    json!({"type": "gpu", "adapter": adapter})
}

pub(crate) fn progress_line(done: usize, total: usize) -> Value {
    json!({"type": "progress", "done": done, "total": total})
}

pub(crate) fn done_line() -> Value {
    json!({"type": "done"})
}

pub(crate) fn error_line(failure: &Failure) -> Value {
    json!({"type": "error", "kind": failure.kind.name(), "message": failure.message})
}

/// 1 行を書いて流す。 アプリが先に終わると書けないので、panic せずに失敗を返す。
pub(crate) fn write_line(stdout: &mut dyn Write, line: &Value) -> Result<(), Failure> {
    stdout
        .write_all(format!("{line}\n").as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|error| {
            Failure::new(
                FailureKind::Other,
                format!("cannot write to the standard output: {error}"),
            )
        })
}
