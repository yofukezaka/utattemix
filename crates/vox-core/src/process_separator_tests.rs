//! `ProcessSeparator` のうち、子のプロセスなしで確かめられる部分。 子のプロセスとのやり取りは
//! vox-separator の `tests/process.rs` で確かめる。 期待値は literal。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::process_separator::{
    ErrorLines, Line, decide, drain_lines, for_each_line, input_spec, parse_line,
};
use crate::test_support::{Capture, TempDir, config};
use crate::{
    AnalysisProgress, GpuAdapter, ProcessSeparator, SEPARATION_MODELS, SeparationDevice,
    SeparationError, SeparationRequest, Session, SourceHash, VocalSeparator,
};

/// `calls_before_cancel` 回まではキャンセルしていないと答える。
struct Cancel {
    calls_before_cancel: usize,
    calls: AtomicUsize,
}

impl Cancel {
    fn after(calls_before_cancel: usize) -> Cancel {
        Cancel {
            calls_before_cancel,
            calls: AtomicUsize::new(0),
        }
    }

    fn never() -> Cancel {
        Cancel::after(usize::MAX)
    }
}

impl AnalysisProgress for Cancel {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        self.calls.fetch_add(1, Ordering::SeqCst) >= self.calls_before_cancel
    }
}

fn request<'a>(
    samples: &'a [f32],
    folder: &'a Path,
    files: &'a [PathBuf; 3],
) -> SeparationRequest<'a> {
    SeparationRequest {
        samples,
        sample_rate: 44_100,
        channels: 2,
        origin: SourceHash([0x11; 32]),
        model: &SEPARATION_MODELS[0],
        model_dir: folder,
        device: SeparationDevice::Cpu,
        input: &files[0],
        vocals: &files[1],
        instrumental: &files[2],
    }
}

fn files_in(folder: &Path) -> [PathBuf; 3] {
    ["input.wav", "vocals.wav", "instrumental.wav"].map(|name| folder.join(name))
}

// ---- 標準出力の行 ----

#[test]
fn gpu_lines_hold_an_adapter_or_null() {
    assert_eq!(
        parse_line(br#"{"type":"gpu","adapter":null}"#),
        Some(Line::Gpu(None))
    );
    assert_eq!(
        parse_line(br#"{"type":"gpu","adapter":{"name":"GPU A","dedicated_bytes":6000000000}}"#),
        Some(Line::Gpu(Some(GpuAdapter {
            name: "GPU A".to_owned(),
            dedicated_bytes: 6_000_000_000,
        })))
    );
    // 値が欠けた行は、GPU がないという答えにしない
    for line in [
        &br#"{"type":"gpu"}"#[..],
        br#"{"type":"gpu","adapter":{"name":"GPU A"}}"#,
        br#"{"type":"gpu","adapter":{"dedicated_bytes":1}}"#,
        br#"{"type":"gpu","adapter":{"name":"GPU A","dedicated_bytes":-1}}"#,
    ] {
        assert_eq!(parse_line(line), None, "{}", String::from_utf8_lossy(line));
    }
}

#[test]
fn progress_lines_become_a_fraction() {
    for (line, fraction) in [
        (&br#"{"type":"progress","done":0,"total":4}"#[..], 0.0),
        (br#"{"type":"progress","done":1,"total":4}"#, 0.25),
        (br#"{"type":"progress","done":4,"total":4}"#, 1.0),
    ] {
        assert_eq!(parse_line(line), Some(Line::Progress(fraction)));
    }
    for line in [
        &br#"{"type":"progress","done":-1,"total":4}"#[..],
        br#"{"type":"progress","done":0,"total":0}"#,
        br#"{"type":"progress","done":1,"total":-4}"#,
        br#"{"type":"progress","done":5,"total":4}"#,
        br#"{"type":"progress","done":1}"#,
        br#"{"type":"progress","total":4}"#,
    ] {
        assert_eq!(parse_line(line), None, "{}", String::from_utf8_lossy(line));
    }
}

#[test]
fn done_and_error_lines_are_read() {
    assert_eq!(parse_line(br#"{"type":"done"}"#), Some(Line::Done));
    assert_eq!(
        parse_line(br#"{"type":"error","kind":"model","message":"no file"}"#),
        Some(Line::Error {
            kind: "model".to_owned(),
            message: "no file".to_owned(),
        })
    );
}

#[test]
fn the_message_of_an_error_line_is_at_most_1000_characters() {
    for (length, kept) in [(1000, 1000), (1001, 1000)] {
        let line = format!(
            r#"{{"type":"error","kind":"model","message":"{}"}}"#,
            "あ".repeat(length)
        );
        assert_eq!(
            parse_line(line.as_bytes()),
            Some(Line::Error {
                kind: "model".to_owned(),
                message: "あ".repeat(kept),
            }),
            "{length}"
        );
    }
}

#[test]
fn other_lines_are_skipped() {
    for line in [
        &b""[..],
        b"loading the model",
        b"\xff\xfe",
        br#"{"type":"warning","message":"hot"}"#,
        br#"{"done":1,"total":2}"#,
        br#"["done"]"#,
    ] {
        assert_eq!(parse_line(line), None, "{}", String::from_utf8_lossy(line));
    }
}

// ---- 終了コード ----

#[test]
fn the_exit_code_and_the_answer_decide_the_result() {
    use SeparationError::{Gpu, Input, Model, Other, Output, ProgramMissing, Usage};
    assert_eq!(decide(0, Some(5)), Ok(5));
    assert_eq!(decide(0, None::<u8>), Err(Other));
    for (code, error) in [
        (1, Other),
        (2, Usage),
        (3, Model),
        (4, Gpu),
        (5, Input),
        (6, Output),
        (7, ProgramMissing),
        (8, Other),
        // DLL が足りないか、壊れていて、プロセスが始まらない
        (0xC000_0135, ProgramMissing),
        (0xC000_0139, ProgramMissing),
        (0xC000_007B, ProgramMissing),
        // 異常終了
        (0xC000_0005, Other),
        (0xC000_0409, Other),
    ] {
        // 答えの行を書いた後でも、終了コードが 0 でなければ失敗
        assert_eq!(decide(code, Some(5)), Err(error), "{code:#x}");
        assert_eq!(decide(code, None::<u8>), Err(error), "{code:#x}");
    }
}

// ---- 行の区切りと標準エラーの上限 ----

fn lines_of(text: &[u8], limit: usize) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    for_each_line(text, limit, |line| {
        lines.push(line.to_vec());
        true
    });
    lines
}

#[test]
fn lines_are_split_and_cut_at_the_limit() {
    assert_eq!(
        lines_of(b"abc\nabcd\nabcde\n\nxy", 4),
        [&b"abc"[..], b"abcd", b"abcd", b"", b"xy"]
    );
    assert_eq!(lines_of(b"abc\n", 4), [b"abc"]);
    // 読み込みの区切りをまたぐ長い行も、1 行として切る
    let mut long = vec![b'a'; 100_000];
    long.extend_from_slice(b"\nb\n");
    assert_eq!(lines_of(&long, 10), [&b"aaaaaaaaaa"[..], b"b"]);
}

#[test]
fn reading_stops_when_the_receiver_refuses_a_line() {
    let mut lines = Vec::new();
    for_each_line(&b"a\nb\nc\n"[..], 8, |line| {
        lines.push(line.to_vec());
        lines.len() < 2
    });
    assert_eq!(lines, [b"a", b"b"]);
}

/// 読み切ったときに渡った行と、ログ。 `closed` は、標準出力のパイプが閉じたか。
fn drained(closed: bool) -> (Vec<Vec<u8>>, Vec<String>) {
    let log = Capture::start();
    let (sender, receiver) = crossbeam_channel::unbounded();
    sender.send(b"last".to_vec()).expect("send a line");
    let open = (!closed).then_some(sender);
    let mut lines = Vec::new();
    drain_lines(
        &receiver,
        Instant::now() + Duration::from_millis(50),
        |line| lines.push(line),
    );
    drop(open);
    (lines, log.lines(""))
}

#[test]
fn a_standard_output_that_is_not_closed_is_warned_once() {
    let (lines, log) = drained(false);
    assert_eq!(lines, [b"last"]);
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains(" WARN "), "{log:?}");
    assert!(log[0].contains("was not closed"), "{log:?}");

    let (lines, log) = drained(true);
    assert_eq!(lines, [b"last"]);
    assert_eq!(log, [] as [String; 0]);
}

#[test]
fn at_most_200_lines_of_the_standard_error_are_kept() {
    for (count, kept, dropped) in [(200, 200, 0), (201, 200, 1), (10_000, 200, 9_800)] {
        let mut lines = ErrorLines::default();
        for n in 0..count {
            lines.push(format!("line {n}").as_bytes());
        }
        assert_eq!(
            (lines.kept.len(), lines.dropped),
            (kept, dropped),
            "{count}"
        );
        assert_eq!(lines.kept[0], "line 0");
        assert_eq!(lines.kept[199], "line 199");
    }
}

#[test]
fn a_line_of_the_standard_error_is_at_most_1000_characters() {
    let mut lines = ErrorLines::default();
    for length in [1000, 1001] {
        lines.push("あ".repeat(length).as_bytes());
    }
    assert_eq!(lines.kept, ["あ".repeat(1000), "あ".repeat(1000)]);
}

#[test]
fn the_standard_error_need_not_be_utf_8() {
    let mut lines = ErrorLines::default();
    lines.push(b"bad \xff byte\r");
    assert_eq!(lines.kept, ["bad \u{fffd} byte"]);
}

// ---- 入力の一時 WAV ----

#[test]
fn an_input_over_4_gb_is_an_input_failure() {
    // 32 bit float の見出しは 58 バイトで、ファイルは 4,294,967,295 バイトまで
    for (samples, channels, fits) in [
        (1_073_741_809, 1, true),
        (1_073_741_810, 1, false),
        (1_073_741_808, 2, true),
        (1_073_741_810, 2, false),
    ] {
        let spec = input_spec(samples, 48_000, channels);
        match spec {
            Ok(spec) => {
                assert!(fits, "{samples} {channels}");
                assert_eq!(spec.frames, (samples / usize::from(channels)) as u64);
                assert_eq!((spec.sample_rate, spec.channels), (48_000, channels));
            }
            Err(error) => {
                assert!(!fits, "{samples} {channels}: {error:?}");
                assert_eq!(error, SeparationError::Input);
            }
        }
    }
}

#[test]
fn an_input_that_cannot_be_written_is_an_output_failure() {
    let tmp = TempDir::new("separator-input");
    let folder = tmp.path().join("no-such-folder");
    let files = files_in(&folder);
    let separator = ProcessSeparator::new(tmp.path().join("vox-separator.exe"));
    let result = separator.separate(&request(&[0.0; 8], &folder, &files), &Cancel::never());
    assert_eq!(result, Err(SeparationError::Output));
}

#[test]
fn cancelling_stops_writing_the_input() {
    let tmp = TempDir::new("separator-cancel");
    let files = files_in(tmp.path());
    let samples = vec![0.0; 200_000];
    let separator = ProcessSeparator::new(tmp.path().join("vox-separator.exe"));
    let result = separator.separate(&request(&samples, tmp.path(), &files), &Cancel::after(2));
    assert_eq!(result, Err(SeparationError::Cancelled));
    let written = std::fs::metadata(&files[0]).map_or(0, |metadata| metadata.len());
    assert!(written < 400_000, "{written}");
}

#[test]
fn a_cancelled_probe_does_not_start_the_program() {
    let separator = ProcessSeparator::new(PathBuf::from("no-such-program.exe"));
    assert_eq!(
        separator.probe(&Cancel::after(0)),
        Err(SeparationError::Cancelled)
    );
}

// ---- 起動 ----

#[test]
fn a_missing_program_is_reported() {
    let tmp = TempDir::new("separator-missing");
    let files = files_in(tmp.path());
    let separator = ProcessSeparator::new(tmp.path().join("vox-separator.exe"));
    assert_eq!(
        separator.probe(&Cancel::never()),
        Err(SeparationError::ProgramMissing)
    );
    assert_eq!(
        separator.separate(&request(&[0.0; 8], tmp.path(), &files), &Cancel::never()),
        Err(SeparationError::ProgramMissing)
    );
}

#[test]
fn a_probe_is_given_60_seconds() {
    let separator = ProcessSeparator::new(PathBuf::new());
    assert_eq!(separator.probe_limit, Duration::from_secs(60));
}

// ---- セッション ----

struct FixedSeparator;

impl VocalSeparator for FixedSeparator {
    fn probe(
        &self,
        _progress: &dyn AnalysisProgress,
    ) -> Result<Option<GpuAdapter>, SeparationError> {
        Ok(Some(GpuAdapter {
            name: "fixed".to_owned(),
            dedicated_bytes: 7,
        }))
    }

    fn separate(
        &self,
        _request: &SeparationRequest<'_>,
        _progress: &dyn AnalysisProgress,
    ) -> Result<(), SeparationError> {
        Err(SeparationError::Model)
    }
}

#[test]
fn the_session_hands_out_the_separator_of_its_config() {
    let tmp = TempDir::new("separator-session");
    let mut config = config(tmp.cache_dir());
    config.vocal_separator = Arc::new(FixedSeparator);
    let session = Session::new(config);
    assert_eq!(
        session.vocal_separator().probe(&Cancel::never()),
        Ok(Some(GpuAdapter {
            name: "fixed".to_owned(),
            dedicated_bytes: 7,
        }))
    );
}
