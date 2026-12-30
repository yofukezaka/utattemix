//! `vox-separator.exe` を起動して、GPU の調べと分離を行う。 呼び方、標準出力の行、終了コードは
//! design doc の `### 契約: vox-separator`。

use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{ChildStderr, ChildStdout};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError};
use serde_json::Value;
use vox_analysis::AnalysisProgress;
use vox_io::{WavBodyError, WavExportError, WavFormat, WavSamples, WavSpec, write_wav};

use crate::child_job::ChildJob;
use crate::vocal_separator::{
    GpuAdapter, SeparationDevice, SeparationError, SeparationRequest, VocalSeparator,
};

const PROGRAM_NAME: &str = "vox-separator.exe";
/// キャンセルと子の終わりを見る間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const PROBE_LIMIT: Duration = Duration::from_secs(60);
/// `done` の後、子が自分で終わるのを待つ上限。
const DONE_WAIT: Duration = Duration::from_secs(10);
/// 子が終わった後、出力を読み切るのを待つ上限。 パイプが閉じなくても戻れるようにする。
const DRAIN_WAIT: Duration = Duration::from_secs(2);
/// 標準出力の 1 行のバイト数の上限。
const STDOUT_LINE_BYTES: usize = 64 * 1024;
/// ログに残す標準エラーの、1 回の起動の行数と 1 行の文字数の上限。 文字数は `error` の行の
/// `message` にも当てる。
const STDERR_LINES: usize = 200;
const STDERR_LINE_CHARS: usize = 1000;
/// 入力の WAV に一度に渡すフレームの数。 この区切りでキャンセルを見る。
const WRITE_FRAMES: usize = 8 * 1024;

/// 標準出力の 1 行。
#[derive(Debug, PartialEq)]
pub(crate) enum Line {
    Gpu(Option<GpuAdapter>),
    /// 進み具合の割合。
    Progress(f64),
    Done,
    Error {
        kind: String,
        message: String,
    },
}

/// ログに残せる長さに切る。
fn cut_for_log(text: &str) -> String {
    text.chars().take(STDERR_LINE_CHARS).collect()
}

/// 1 行を読む。 JSON でない行、知らない `type`、値が欠けるか範囲の外の行は `None`。
pub(crate) fn parse_line(line: &[u8]) -> Option<Line> {
    let value: Value = serde_json::from_slice(line).ok()?;
    let text = |key: &str| value.get(key)?.as_str().map(str::to_owned);
    match value.get("type")?.as_str()? {
        "gpu" => {
            let adapter = value.get("adapter")?;
            if adapter.is_null() {
                return Some(Line::Gpu(None));
            }
            Some(Line::Gpu(Some(GpuAdapter {
                name: adapter.get("name")?.as_str()?.to_owned(),
                dedicated_bytes: adapter.get("dedicated_bytes")?.as_u64()?,
            })))
        }
        "progress" => {
            let done = value.get("done")?.as_u64()?;
            let total = value.get("total")?.as_u64()?;
            (total > 0 && done <= total).then(|| Line::Progress(done as f64 / total as f64))
        }
        "done" => Some(Line::Done),
        "error" => Some(Line::Error {
            kind: text("kind")?,
            message: cut_for_log(&text("message")?),
        }),
        _ => None,
    }
}

/// 終了コードから結果を決める。 `answer` は答えの行 (`done` か `gpu`) の中身。
pub(crate) fn decide<T>(code: u32, answer: Option<T>) -> Result<T, SeparationError> {
    Err(match code {
        0 => return answer.ok_or(SeparationError::Other),
        2 => SeparationError::Usage,
        3 => SeparationError::Model,
        4 => SeparationError::Gpu,
        5 => SeparationError::Input,
        6 => SeparationError::Output,
        // 7 は `runtime`。 ほかは、DLL が足りないか壊れていて Windows がプロセスを始められないときの値
        7 | 0xC000_0135 | 0xC000_0139 | 0xC000_007B => SeparationError::ProgramMissing,
        _ => SeparationError::Other,
    })
}

/// 改行で区切って渡す。 1 行の `limit` バイトを超えた分は捨て、長い行でメモリが増えないようにする。
/// `line` が `false` を返したら読むのをやめる。
pub(crate) fn for_each_line(reader: impl Read, limit: usize, mut line: impl FnMut(&[u8]) -> bool) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        let available = match reader.fill_buf() {
            Ok(available) if !available.is_empty() => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            _ => break,
        };
        let newline = available.iter().position(|&byte| byte == b'\n');
        let piece = &available[..newline.unwrap_or(available.len())];
        buffer.extend_from_slice(&piece[..piece.len().min(limit - buffer.len())]);
        let used = newline.map_or(available.len(), |at| at + 1);
        reader.consume(used);
        if newline.is_some() {
            if !line(&buffer) {
                return;
            }
            buffer.clear();
        }
    }
    if !buffer.is_empty() {
        line(&buffer);
    }
}

/// ログに残す標準エラー。
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ErrorLines {
    pub kept: Vec<String>,
    /// 残さなかった行の数。
    pub dropped: u64,
}

impl ErrorLines {
    pub(crate) fn push(&mut self, line: &[u8]) {
        if self.kept.len() == STDERR_LINES {
            self.dropped += 1;
            return;
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        self.kept.push(cut_for_log(&String::from_utf8_lossy(line)));
    }
}

/// 分離に渡す一時 WAV の形。 `samples` は全チャンネルを合わせた数。
pub(crate) fn input_spec(
    samples: usize,
    sample_rate: u32,
    channels: u16,
) -> Result<WavSpec, SeparationError> {
    let spec = WavSpec {
        sample_rate,
        channels,
        format: WavFormat::Float32,
        frames: (samples / usize::from(channels)) as u64,
    };
    match spec.file_size() {
        Some(_) => Ok(spec),
        None => Err(SeparationError::Input),
    }
}

fn write_input(
    request: &SeparationRequest<'_>,
    progress: &dyn AnalysisProgress,
) -> Result<(), SeparationError> {
    let spec = input_spec(request.samples.len(), request.sample_rate, request.channels)?;
    let piece_len = WRITE_FRAMES * usize::from(request.channels);
    write_wav(request.input, &spec, None, |writer| {
        for piece in request.samples.chunks(piece_len) {
            if progress.is_cancelled() {
                return Err(WavBodyError::Stopped(()));
            }
            writer.write(WavSamples::Float(piece))?;
        }
        Ok(())
    })
    .map_err(|error| match error {
        WavExportError::Stopped(()) => SeparationError::Cancelled,
        error => {
            tracing::warn!(
                error = ?error,
                path = %request.input.display(),
                "cannot write the input of the separation"
            );
            SeparationError::Output
        }
    })
}

fn separate_args(request: &SeparationRequest<'_>) -> Vec<OsString> {
    let device = match request.device {
        SeparationDevice::Gpu => "gpu",
        SeparationDevice::Cpu => "cpu",
    };
    let origin = request.origin.to_string();
    let flags: [(&str, &OsStr); 7] = [
        ("--model", request.model.id.as_ref()),
        ("--model-dir", request.model_dir.as_ref()),
        ("--device", device.as_ref()),
        ("--origin", origin.as_ref()),
        ("--input", request.input.as_ref()),
        ("--vocals", request.vocals.as_ref()),
        ("--instrumental", request.instrumental.as_ref()),
    ];
    let mut args = vec![OsString::from("separate")];
    for (flag, value) in flags {
        args.extend([flag.into(), value.to_owned()]);
    }
    args
}

/// 標準出力を別のスレッドで読む。
fn stdout_lines(pipe: Option<ChildStdout>) -> Receiver<Vec<u8>> {
    let (sender, receiver) = crossbeam_channel::bounded(64);
    thread::spawn(move || {
        if let Some(pipe) = pipe {
            for_each_line(pipe, STDOUT_LINE_BYTES, |line| {
                sender.send(line.to_vec()).is_ok()
            });
        }
    });
    receiver
}

/// 子が終わった後の行を、`until` まで `take` に渡す。
pub(crate) fn drain_lines(
    lines: &Receiver<Vec<u8>>,
    until: Instant,
    mut take: impl FnMut(Vec<u8>),
) {
    loop {
        match lines.recv_deadline(until) {
            Ok(line) => take(line),
            Err(RecvTimeoutError::Disconnected) => return,
            // 後の行を落としたことが分かるように残す
            Err(RecvTimeoutError::Timeout) => {
                tracing::warn!("the standard output of vox-separator was not closed");
                return;
            }
        }
    }
}

/// 標準エラーを別のスレッドで読む。 読まないと、子が書き込みで止まる。
struct ErrorReader {
    lines: Arc<Mutex<ErrorLines>>,
    /// 読むスレッドが終わると切れる。
    ended: Receiver<()>,
}

impl ErrorReader {
    fn start(pipe: Option<ChildStderr>) -> ErrorReader {
        let lines = Arc::new(Mutex::new(ErrorLines::default()));
        let (alive, ended) = crossbeam_channel::bounded::<()>(0);
        let shared = Arc::clone(&lines);
        thread::spawn(move || {
            let _alive = alive;
            if let Some(pipe) = pipe {
                for_each_line(pipe, STDERR_LINE_CHARS * 4, |line| {
                    shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(line);
                    true
                });
            }
        });
        ErrorReader { lines, ended }
    }

    /// 読み終えるのを `DRAIN_WAIT` まで待ち、そこまでの行をログに残す。
    fn log(self) {
        let _ = self.ended.recv_timeout(DRAIN_WAIT);
        let lines = std::mem::take(&mut *self.lines.lock().unwrap_or_else(PoisonError::into_inner));
        for line in &lines.kept {
            tracing::info!(line = %line, "vox-separator stderr");
        }
        if lines.dropped > 0 {
            tracing::info!(lines = lines.dropped, "vox-separator stderr cut");
        }
    }
}

/// 別のプロセスの `vox-separator` を使う口。
pub struct ProcessSeparator {
    program: PathBuf,
    pub(crate) probe_limit: Duration,
}

impl ProcessSeparator {
    pub fn new(program: PathBuf) -> ProcessSeparator {
        ProcessSeparator {
            program,
            probe_limit: PROBE_LIMIT,
        }
    }

    /// アプリの実行ファイルと同じフォルダの `vox-separator.exe` を使う。
    pub fn beside_current_exe() -> ProcessSeparator {
        // 自分の場所が分からなければ空のパスにする。 起動に失敗するだけで、ほかの場所の同じ名前は動かさない
        let program = std::env::current_exe()
            .ok()
            .and_then(|executable| Some(executable.parent()?.join(PROGRAM_NAME)))
            .unwrap_or_default();
        ProcessSeparator::new(program)
    }

    /// `probe` を打ち切るまでの時間を変える。 テストが、終わらない子を短く確かめるのに使う。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn with_probe_limit(mut self, limit: Duration) -> ProcessSeparator {
        self.probe_limit = limit;
        self
    }

    /// 子を起動して、終わるまで標準出力の行を `on_line` に渡す。 返すのは終了コードで、`done` の後に
    /// 終わらない子を止めたときは 0。 どの戻り方でも、戻るときには子を止めている。
    fn run(
        &self,
        args: &[OsString],
        limit: Option<Duration>,
        progress: &dyn AnalysisProgress,
        on_line: &mut dyn FnMut(Line),
    ) -> Result<u32, SeparationError> {
        if progress.is_cancelled() {
            return Err(SeparationError::Cancelled);
        }
        let mut child = ChildJob::spawn(&self.program, args).map_err(|error| {
            tracing::warn!(
                error = %error,
                program = %self.program.display(),
                "cannot start vox-separator"
            );
            match error.kind() {
                io::ErrorKind::NotFound => SeparationError::ProgramMissing,
                _ => SeparationError::Other,
            }
        })?;
        let (stdout, stderr) = child.take_output();
        let lines = stdout_lines(stdout);
        let errors = ErrorReader::start(stderr);

        // 返すのは、その行が `done` か
        let mut take = |line: Vec<u8>| match parse_line(&line) {
            Some(Line::Error { kind, message }) => {
                tracing::warn!(kind = %kind, detail = %message, "vox-separator reported a failure");
                false
            }
            Some(line) => {
                let done = line == Line::Done;
                on_line(line);
                done
            }
            None => false,
        };
        let mut deadline = limit.map(|limit| Instant::now() + limit);
        let mut done = false;
        let end = loop {
            if progress.is_cancelled() {
                break Err(SeparationError::Cancelled);
            }
            match lines.recv_timeout(POLL_INTERVAL) {
                Ok(line) => {
                    if take(line) {
                        done = true;
                        deadline = Some(Instant::now() + DONE_WAIT);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                // 子が標準出力を閉じても、終わるまで待つ
                Err(RecvTimeoutError::Disconnected) => thread::sleep(POLL_INTERVAL),
            }
            match child.exit_code() {
                Ok(Some(code)) => break Ok(code),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(error = %error, "cannot wait for vox-separator");
                    break Err(SeparationError::Other);
                }
            }
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                // `done` の後なら、出力は書き終えている
                break if done {
                    Ok(0)
                } else {
                    tracing::warn!("vox-separator took too long");
                    Err(SeparationError::Other)
                };
            }
        };
        // まだ動いている子を止める。 呼ぶ側がファイルを消せるように、終わるのを待ってから戻る
        drop(child);
        if let Ok(code) = end {
            drain_lines(&lines, Instant::now() + DRAIN_WAIT, |line| {
                take(line);
            });
            tracing::info!(code = format_args!("{code:#x}"), "vox-separator ended");
        }
        errors.log();
        end
    }
}

impl VocalSeparator for ProcessSeparator {
    fn probe(
        &self,
        progress: &dyn AnalysisProgress,
    ) -> Result<Option<GpuAdapter>, SeparationError> {
        let mut adapter = None;
        let code = self.run(
            &["probe".into()],
            Some(self.probe_limit),
            progress,
            &mut |line| {
                if let Line::Gpu(found) = line {
                    adapter = Some(found);
                }
            },
        )?;
        decide(code, adapter)
    }

    fn separate(
        &self,
        request: &SeparationRequest<'_>,
        progress: &dyn AnalysisProgress,
    ) -> Result<(), SeparationError> {
        write_input(request, progress)?;
        let mut done = false;
        let code = self.run(
            &separate_args(request),
            None,
            progress,
            &mut |line| match line {
                Line::Progress(fraction) => progress.report(fraction),
                Line::Done => {
                    done = true;
                    progress.report(1.0);
                }
                _ => {}
            },
        )?;
        decide(code, done.then_some(()))
    }
}
