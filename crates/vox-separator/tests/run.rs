//! 引数から終了コードまでの流れ。 GPU の一覧と推論は偽物を使う。

mod common;

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use vox_io::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, SinkError};
use vox_separator::adapter::{Adapter, Luid};
use vox_separator::backend::Device;
use vox_separator::protocol::{Failure, FailureKind};
use vox_separator::run;
use vox_testkit::{TempDir, sine, sine_with_phase, wav_f32};

use common::{FakeBackend, FakeOutput, Opened, adapter};

const DISTILLED: &str = "melband-roformer-distilled-1";
const FULL: &str = "melband-roformer-full-1";
const ORIGIN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER_ORIGIN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

const KINDS: [(FailureKind, u8, &str); 7] = [
    (FailureKind::Other, 1, "other"),
    (FailureKind::Usage, 2, "usage"),
    (FailureKind::Model, 3, "model"),
    (FailureKind::Gpu, 4, "gpu"),
    (FailureKind::Input, 5, "input"),
    (FailureKind::Output, 6, "output"),
    (FailureKind::Runtime, 7, "runtime"),
];

#[derive(Debug)]
struct Outcome {
    code: u8,
    lines: Vec<Value>,
}

fn execute(backend: &FakeBackend, args: Vec<OsString>) -> Outcome {
    let mut stdout = Vec::new();
    let code = run(args.into_iter(), backend, &mut stdout);
    let text = String::from_utf8(stdout).expect("stdout is UTF-8");
    let lines = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line is JSON"))
        .collect();
    Outcome { code, lines }
}

fn probe(backend: &FakeBackend) -> Outcome {
    execute(backend, vec!["probe".into()])
}

fn assert_succeeded(outcome: &Outcome) {
    assert_eq!(
        outcome.lines.last(),
        Some(&json!({"type": "done"})),
        "{outcome:?}"
    );
    assert_eq!(outcome.code, 0, "{outcome:?}");
}

/// 失敗の終了コードと行を確かめて、`message` を返す。
fn assert_failed(outcome: &Outcome, code: u8, kind: &str) -> String {
    let last = outcome.lines.last().cloned().unwrap_or_default();
    assert_eq!(
        (outcome.code, &last["type"], &last["kind"]),
        (code, &json!("error"), &json!(kind)),
        "{outcome:?}"
    );
    let message = last["message"].as_str().unwrap_or_default();
    assert!(!message.is_empty(), "{outcome:?}");
    message.to_owned()
}

/// `separate` の引数。
struct Job {
    model: String,
    model_dir: PathBuf,
    device: String,
    origin: String,
    input: PathBuf,
    vocals: PathBuf,
    instrumental: PathBuf,
}

impl Job {
    /// `dir` に入力の WAV を書き、蒸留版を GPU で動かす引数を作る。
    fn new(dir: &Path, sample_rate: u32, channels: u16, samples: &[f32]) -> Job {
        let input = dir.join("input.wav");
        fs::write(&input, wav_f32(channels, sample_rate, samples)).unwrap();
        Job {
            model: DISTILLED.to_owned(),
            model_dir: dir.join("models"),
            device: "gpu".to_owned(),
            origin: ORIGIN.to_owned(),
            input,
            vocals: dir.join("vocals.wav"),
            instrumental: dir.join("instrumental.wav"),
        }
    }

    /// 1000 フレームの 44.1 kHz のステレオ。
    fn short(dir: &Path) -> Job {
        Job::new(dir, 44_100, 2, &song(44_100, 2, 1000))
    }

    fn pairs(&self) -> [(&'static str, OsString); 7] {
        [
            ("--model", self.model.clone().into()),
            ("--model-dir", self.model_dir.clone().into()),
            ("--device", self.device.clone().into()),
            ("--origin", self.origin.clone().into()),
            ("--input", self.input.clone().into()),
            ("--vocals", self.vocals.clone().into()),
            ("--instrumental", self.instrumental.clone().into()),
        ]
    }

    fn args(&self) -> Vec<OsString> {
        let mut args = vec![OsString::from("separate")];
        for (flag, value) in self.pairs() {
            args.extend([flag.into(), value]);
        }
        args
    }
}

/// 左右で違う正弦波を交互に並べる。 1 チャンネルなら左だけ。
fn song(sample_rate: u32, channels: u16, frames: usize) -> Vec<f32> {
    let left = sine(sample_rate, 440.0, 0.5, frames);
    let right = sine_with_phase(sample_rate, 660.0, 0.4, 1.0, frames);
    match channels {
        1 => left,
        _ => left
            .iter()
            .zip(&right)
            .flat_map(|(&l, &r)| [l, r])
            .collect(),
    }
}

#[derive(Default)]
struct Decoded {
    samples: Vec<f32>,
}

impl DecodeSink for Decoded {
    fn format(&mut self, _: AudioFormat) -> Result<(), SinkError> {
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// アプリと同じ読み込みで読む。
fn decode(path: &Path) -> (AudioFormat, Vec<f32>) {
    let mut file = fs::File::open(path).unwrap();
    let len = file.metadata().unwrap().len();
    let mut decoded = Decoded::default();
    let format = DefaultDecoder.decode(&mut file, len, &mut decoded).unwrap();
    (format, decoded.samples)
}

fn gpu_line(name: &str, dedicated_bytes: u64) -> Value {
    json!({"type": "gpu", "adapter": {"name": name, "dedicated_bytes": dedicated_bytes}})
}

fn no_gpu_line() -> Value {
    json!({"type": "gpu", "adapter": null})
}

fn assert_probe(adapters: Vec<Adapter>, expected: Value) {
    let backend = FakeBackend {
        adapters: Ok(adapters),
        ..FakeBackend::default()
    };
    let outcome = probe(&backend);
    assert_eq!(outcome.lines, [expected]);
    assert_eq!(outcome.code, 0);
    assert!(backend.opened.borrow().is_empty());
}

fn software(name: &str, dedicated_bytes: u64) -> Adapter {
    Adapter {
        software_flag: true,
        ..adapter(name, dedicated_bytes, 9)
    }
}

fn with_ids(name: &str, dedicated_bytes: u64, vendor_id: u32, device_id: u32) -> Adapter {
    Adapter {
        vendor_id,
        device_id,
        ..adapter(name, dedicated_bytes, 9)
    }
}

#[test]
fn probe_reports_no_gpu_for_an_empty_list() {
    assert_probe(vec![], no_gpu_line());
}

#[test]
fn probe_reports_the_only_gpu() {
    assert_probe(vec![adapter("only", 1_000, 1)], gpu_line("only", 1_000));
}

#[test]
fn probe_picks_the_gpu_with_the_most_dedicated_memory() {
    let small = adapter("small", 1_000, 1);
    let large = adapter("large", 1_001, 2);
    assert_probe(vec![small.clone(), large.clone()], gpu_line("large", 1_001));
    assert_probe(vec![large, small], gpu_line("large", 1_001));
}

#[test]
fn probe_picks_the_first_of_two_gpus_of_the_same_size() {
    assert_probe(
        vec![adapter("first", 1_000, 1), adapter("second", 1_000, 2)],
        gpu_line("first", 1_000),
    );
}

#[test]
fn probe_skips_software_gpus() {
    let real = adapter("real", 1_000, 1);
    assert_probe(
        vec![software("flagged", 2_000), real.clone()],
        gpu_line("real", 1_000),
    );
    assert_probe(
        vec![with_ids("basic", 2_000, 0x1414, 0x008c), real.clone()],
        gpu_line("real", 1_000),
    );
    assert_probe(vec![software("flagged", 2_000)], no_gpu_line());
    // 片方の番号が同じだけの GPU は除かない
    assert_probe(
        vec![with_ids("same vendor", 2_000, 0x1414, 0x008d), real.clone()],
        gpu_line("same vendor", 2_000),
    );
    assert_probe(
        vec![with_ids("same device", 2_000, 0x1415, 0x008c), real],
        gpu_line("same device", 2_000),
    );
}

#[test]
fn probe_reports_no_gpu_when_the_list_fails() {
    let backend = FakeBackend {
        adapters: Err("no factory".to_owned()),
        ..FakeBackend::default()
    };
    let outcome = probe(&backend);
    assert_eq!(outcome.lines, [no_gpu_line()]);
    assert_eq!(outcome.code, 0);
}

#[test]
fn each_model_needs_its_own_dedicated_memory_on_the_chosen_gpu() {
    for (model, minimum) in [(DISTILLED, 3_000_000_000_u64), (FULL, 6_000_000_000)] {
        let dir = TempDir::new("minimum");
        let mut job = Job::short(dir.path());
        job.model = model.to_owned();
        let gpus = |bytes| {
            Ok(vec![
                software("software", 64_000_000_000),
                adapter("small", 1_000, 1),
                adapter("chosen", bytes, 7),
            ])
        };

        let backend = FakeBackend {
            adapters: gpus(minimum - 1),
            ..FakeBackend::default()
        };
        assert_failed(&execute(&backend, job.args()), 4, "gpu");
        assert!(backend.opened.borrow().is_empty(), "{model}");
        assert!(!job.vocals.exists(), "{model}");

        let backend = FakeBackend {
            adapters: gpus(minimum),
            ..FakeBackend::default()
        };
        assert_succeeded(&execute(&backend, job.args()));
        let expected = Opened {
            model,
            layout: model,
            model_dir: job.model_dir.clone(),
            device: Device::Gpu(Luid { high: 0, low: 7 }),
        };
        assert_eq!(*backend.opened.borrow(), [expected]);
    }
}

#[test]
fn separating_on_the_gpu_without_a_usable_gpu_is_a_gpu_failure() {
    let dir = TempDir::new("no-gpu");
    let job = Job::short(dir.path());
    for adapters in [
        Ok(vec![]),
        Ok(vec![software("software", 64_000_000_000)]),
        Err("no factory".to_owned()),
    ] {
        let backend = FakeBackend {
            adapters,
            ..FakeBackend::default()
        };
        assert_failed(&execute(&backend, job.args()), 4, "gpu");
        assert!(backend.opened.borrow().is_empty());
    }
}

#[test]
fn separating_on_the_cpu_does_not_look_for_a_gpu() {
    let dir = TempDir::new("cpu");
    let mut job = Job::short(dir.path());
    job.device = "cpu".to_owned();
    let backend = FakeBackend {
        adapters: Err("no factory".to_owned()),
        ..FakeBackend::default()
    };
    assert_succeeded(&execute(&backend, job.args()));
    assert_eq!(backend.opened.borrow()[0].device, Device::Cpu);
}

#[test]
fn each_kind_has_its_exit_code_and_name() {
    for (kind, code, name) in KINDS {
        assert_eq!((kind.exit_code(), kind.name()), (code, name), "{kind:?}");
    }
}

#[test]
fn a_failure_of_the_backend_keeps_its_kind() {
    let dir = TempDir::new("kinds");
    let job = Job::short(dir.path());
    for (kind, code, name) in KINDS {
        let failure = Failure {
            kind,
            message: format!("理由 {name}"),
        };
        let at_open = FakeBackend {
            open_failure: Some(failure.clone()),
            ..FakeBackend::default()
        };
        let at_run = FakeBackend {
            run_failure: Some(failure),
            ..FakeBackend::default()
        };
        for backend in [at_open, at_run] {
            let message = assert_failed(&execute(&backend, job.args()), code, name);
            assert_eq!(message, format!("理由 {name}"));
            assert!(!job.vocals.exists(), "{name}");
        }
    }
}

#[test]
fn a_model_output_that_cannot_be_used_is_an_other_failure() {
    let dir = TempDir::new("bad-output");
    let job = Job::short(dir.path());
    for output in [FakeOutput::NotFinite, FakeOutput::Short] {
        let backend = FakeBackend {
            output,
            ..FakeBackend::default()
        };
        assert_failed(&execute(&backend, job.args()), 1, "other");
        assert!(!job.vocals.exists(), "{output:?}");
    }
}

#[test]
fn a_missing_runtime_stops_both_commands_before_anything_else() {
    let dir = TempDir::new("runtime");
    let mut job = Job::short(dir.path());
    job.input = dir.path().join("missing.wav");
    let backend = FakeBackend {
        runtime: Err("onnxruntime.dll is missing".to_owned()),
        ..FakeBackend::default()
    };
    for args in [vec!["probe".into()], job.args()] {
        let outcome = execute(&backend, args);
        let message = assert_failed(&outcome, 7, "runtime");
        assert_eq!(message, "onnxruntime.dll is missing");
        assert_eq!(outcome.lines.len(), 1);
    }
    // 引数の誤りは、DLL を確かめる前に分かる
    assert_failed(&execute(&backend, vec!["separate".into()]), 2, "usage");
}

#[test]
fn bad_arguments_are_usage_failures() {
    let dir = TempDir::new("usage");
    let job = Job::short(dir.path());
    let good = job.args();
    let strings = |args: &[&str]| args.iter().map(OsString::from).collect::<Vec<_>>();
    let mut cases = vec![
        strings(&[]),
        strings(&["split"]),
        strings(&["probe", "--model"]),
        [good.clone(), strings(&["--verbose", "1"])].concat(),
        [good.clone(), strings(&["--device", "gpu"])].concat(),
        [good.clone(), strings(&["extra"])].concat(),
        // 値のない引数
        good[..good.len() - 1].to_vec(),
    ];
    // 引数が 1 つずつ足りない
    for missing in 0..7 {
        let mut args = good.clone();
        args.drain(1 + missing * 2..3 + missing * 2);
        cases.push(args);
    }
    let replaced = |flag: &str, value: &str| {
        let mut args = good.clone();
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1] = value.into();
        args
    };
    cases.extend([
        replaced("--model", "melband-roformer-distilled-2"),
        replaced("--device", "GPU"),
        replaced("--origin", &ORIGIN[1..]),
        replaced("--origin", &format!("{ORIGIN}0")),
        replaced("--origin", &ORIGIN.to_uppercase()),
        replaced("--origin", &ORIGIN.replace('0', "g")),
    ]);
    let mut full_on_cpu = replaced("--model", FULL);
    let at = full_on_cpu
        .iter()
        .position(|arg| arg == "--device")
        .unwrap();
    full_on_cpu[at + 1] = "cpu".into();
    cases.push(full_on_cpu);

    let backend = FakeBackend::default();
    for args in cases {
        let outcome = execute(&backend, args.clone());
        assert_eq!(outcome.code, 2, "{args:?} {outcome:?}");
        assert_failed(&outcome, 2, "usage");
    }
    assert!(backend.opened.borrow().is_empty());
}

#[test]
fn arguments_may_come_in_any_order() {
    let dir = TempDir::new("order");
    let job = Job::short(dir.path());
    let mut args = vec![OsString::from("separate")];
    for (flag, value) in job.pairs().into_iter().rev() {
        args.extend([flag.into(), value]);
    }
    let backend = FakeBackend::default();
    assert_succeeded(&execute(&backend, args));
    assert_eq!(backend.opened.borrow()[0].model_dir, job.model_dir);
    assert!(job.vocals.is_file() && job.instrumental.is_file());
}

#[test]
fn an_input_that_cannot_be_read_is_an_input_failure() {
    let dir = TempDir::new("input");
    let job = Job::short(dir.path());
    let backend = FakeBackend::default();

    fs::remove_file(&job.input).unwrap();
    let os_error = fs::File::open(&job.input).unwrap_err().to_string();
    let message = assert_failed(&execute(&backend, job.args()), 5, "input");
    assert!(message.contains(&os_error), "{message}");

    let whole = wav_f32(2, 44_100, &[0.0; 8]);
    let cases = [
        ("not audio", b"not audio".to_vec()),
        ("three channels", wav_f32(3, 44_100, &[0.0; 3])),
        ("7999 Hz", wav_f32(1, 7_999, &[0.0; 8])),
        ("384001 Hz", wav_f32(1, 384_001, &[0.0; 8])),
        ("no frames", wav_f32(2, 44_100, &[])),
        ("cut short", whole[..whole.len() - 1].to_vec()),
    ];
    for (name, bytes) in cases {
        fs::write(&job.input, bytes).unwrap();
        let outcome = execute(&backend, job.args());
        assert_eq!(outcome.code, 5, "{name} {outcome:?}");
        assert_failed(&outcome, 5, "input");
    }
    assert!(backend.opened.borrow().is_empty());
}

#[test]
fn the_smallest_and_largest_inputs_are_separated() {
    for (sample_rate, channels, frames) in [(8_000, 1, 1), (384_000, 2, 1), (44_100, 2, 1)] {
        let dir = TempDir::new("smallest");
        let job = Job::new(
            dir.path(),
            sample_rate,
            channels,
            &song(sample_rate, channels, frames),
        );
        assert_succeeded(&execute(&FakeBackend::default(), job.args()));
        let (format, samples) = decode(&job.vocals);
        assert_eq!(format.sample_rate, sample_rate);
        assert_eq!(samples.len(), frames * usize::from(channels));
    }
}

#[test]
fn an_output_that_cannot_be_written_is_an_output_failure() {
    let dir = TempDir::new("output");
    let missing = dir.path().join("missing").join("out.wav");
    let backend = FakeBackend::default();

    let mut job = Job::short(dir.path());
    job.vocals.clone_from(&missing);
    assert_failed(&execute(&backend, job.args()), 6, "output");

    let mut job = Job::short(dir.path());
    job.instrumental.clone_from(&missing);
    let outcome = execute(&backend, job.args());
    assert_failed(&outcome, 6, "output");
    assert!(
        !outcome.lines.contains(&json!({"type": "done"})),
        "{outcome:?}"
    );
}

#[test]
fn paths_with_japanese_and_spaces_work() {
    let dir = TempDir::new("paths");
    let folder = dir.path().join("歌の フォルダ");
    fs::create_dir(&folder).unwrap();
    let job = Job::short(&folder);
    let backend = FakeBackend::default();
    assert_succeeded(&execute(&backend, job.args()));
    assert_eq!(backend.opened.borrow()[0].model_dir, job.model_dir);
    assert!(job.vocals.is_file() && job.instrumental.is_file());
}

#[test]
fn a_song_of_one_segment_writes_these_lines() {
    let dir = TempDir::new("lines");
    let job = Job::short(dir.path());
    let outcome = execute(&FakeBackend::default(), job.args());
    assert_eq!(
        outcome.lines,
        [
            json!({"type": "progress", "done": 0, "total": 3}),
            json!({"type": "progress", "done": 1, "total": 3}),
            json!({"type": "progress", "done": 2, "total": 3}),
            json!({"type": "progress", "done": 3, "total": 3}),
            json!({"type": "done"}),
        ]
    );
    assert_eq!(outcome.code, 0);
}

/// 本家版で 2 区間になる曲。
fn two_segment_job(dir: &Path) -> Job {
    let mut job = Job::new(dir, 44_100, 2, &song(44_100, 2, 300_000));
    job.model = FULL.to_owned();
    job
}

#[test]
fn progress_advances_by_one_for_each_segment() {
    let dir = TempDir::new("segments");
    let job = two_segment_job(dir.path());
    let backend = FakeBackend::default();
    let outcome = execute(&backend, job.args());
    assert_eq!(
        outcome.lines,
        [
            json!({"type": "progress", "done": 0, "total": 4}),
            json!({"type": "progress", "done": 1, "total": 4}),
            json!({"type": "progress", "done": 2, "total": 4}),
            json!({"type": "progress", "done": 3, "total": 4}),
            json!({"type": "progress", "done": 4, "total": 4}),
            json!({"type": "done"}),
        ]
    );
    assert_eq!(backend.runs.get(), 2);
}

/// 流すたびに、それまでに書いた内容を覚える。
#[derive(Default)]
struct Flushes {
    written: Vec<u8>,
    at_flush: Vec<String>,
}

impl Write for Flushes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.at_flush
            .push(String::from_utf8_lossy(&self.written).into_owned());
        Ok(())
    }
}

#[test]
fn each_line_is_flushed_as_soon_as_it_is_written() {
    let dir = TempDir::new("flush");
    let job = Job::short(dir.path());
    let mut stdout = Flushes::default();
    run(job.args().into_iter(), &FakeBackend::default(), &mut stdout);
    let text = String::from_utf8(stdout.written).unwrap();
    let so_far: Vec<String> = text
        .split_inclusive('\n')
        .scan(String::new(), |all, line| {
            all.push_str(line);
            Some(all.clone())
        })
        .collect();
    assert_eq!(so_far.len(), 5);
    assert_eq!(stdout.at_flush, so_far);
}

/// `lines` 行を受けた後は、書けなくなる。
struct Closed {
    lines: usize,
}

impl Write for Closed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.lines == 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.lines -= bytes.iter().filter(|&&byte| byte == b'\n').count();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 書けるが、流せない。
struct Stuck;

impl Write for Stuck {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

#[test]
fn a_closed_stdout_ends_with_the_other_exit_code() {
    let dir = TempDir::new("closed");
    let job = Job::short(dir.path());
    for args in [vec!["probe".into()], job.args(), vec!["split".into()]] {
        let backend = FakeBackend::default();
        let code = run(args.clone().into_iter(), &backend, &mut Closed { lines: 0 });
        assert_eq!(code, 1, "{args:?}");
        let code = run(args.clone().into_iter(), &backend, &mut Stuck);
        assert_eq!(code, 1, "{args:?}");
    }
}

#[test]
fn closing_stdout_midway_stops_the_separation() {
    // 読める行の数と、それまでにモデルを動かす回数
    for (lines, runs) in [(1, 0), (2, 1), (3, 2), (4, 2), (5, 2)] {
        let dir = TempDir::new("midway");
        let job = two_segment_job(dir.path());
        let backend = FakeBackend::default();
        let code = run(job.args().into_iter(), &backend, &mut Closed { lines });
        assert_eq!(code, 1, "{lines}");
        assert_eq!(backend.runs.get(), runs, "{lines}");
        // 区間の途中で閉じられたら、出力を書かない
        assert_eq!(job.vocals.exists(), lines >= 4, "{lines}");
    }
}

#[test]
fn the_outputs_are_16_bit_in_the_form_of_the_source() {
    for (sample_rate, channels, frames) in [(22_050, 1, 3_000), (48_000, 2, 4_801)] {
        let dir = TempDir::new("form");
        let mix = song(sample_rate, channels, frames);
        let job = Job::new(dir.path(), sample_rate, channels, &mix);
        assert_succeeded(&execute(&FakeBackend::default(), job.args()));

        let outputs = [&job.vocals, &job.instrumental].map(|path| {
            let bytes = fs::read(path).unwrap();
            // `fmt ` の形式 (整数の PCM) とビット数
            assert_eq!(&bytes[12..16], b"fmt ");
            assert_eq!(bytes[20..22], [1, 0]);
            assert_eq!(bytes[34..36], [16, 0]);
            let (format, samples) = decode(path);
            assert_eq!(
                (format.sample_rate, format.channels, samples.len()),
                (sample_rate, channels, mix.len())
            );
            samples
        });
        let [vocals, instrumental] = outputs;
        for ((&original, &vocal), &rest) in mix.iter().zip(&vocals).zip(&instrumental) {
            assert!((vocal + rest - original).abs() <= 1.0 / 32_768.0);
        }
        // 何も変えないモデルなので、音はボーカルの側に残る
        let energy = |samples: &[f32]| samples.iter().map(|v| v * v).sum::<f32>();
        assert!(energy(&vocals) > 100.0 * energy(&instrumental));
    }
}

#[test]
fn the_outputs_hold_the_origin_and_model_in_their_own_chunk() {
    let dir = TempDir::new("chunk");
    let job = Job::short(dir.path());
    assert_succeeded(&execute(&FakeBackend::default(), job.args()));
    let body = br#"{"from":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","model":"melband-roformer-distilled-1"}"#;
    for path in [&job.vocals, &job.instrumental] {
        let bytes = fs::read(path).unwrap();
        assert_eq!(&bytes[36..40], b"utsp");
        assert_eq!(bytes[40..44], (body.len() as u32).to_le_bytes());
        assert_eq!(&bytes[44..44 + body.len()], body);
        let data = 44 + body.len() + body.len() % 2;
        assert_eq!(&bytes[data..data + 4], b"data");
    }
}

#[test]
fn the_hashes_of_the_outputs_follow_the_origin_and_the_model() {
    let dir = TempDir::new("hash");
    let silence = vec![0.0; 2000];
    let hashes = |origin: &str, model: &str| {
        let mut job = Job::new(dir.path(), 44_100, 2, &silence);
        job.origin = origin.to_owned();
        job.model = model.to_owned();
        assert_succeeded(&execute(&FakeBackend::default(), job.args()));
        [&job.vocals, &job.instrumental].map(|path| blake3::hash(&fs::read(path).unwrap()))
    };
    let base = hashes(ORIGIN, DISTILLED);
    assert_eq!(hashes(ORIGIN, DISTILLED), base);
    for other in [hashes(OTHER_ORIGIN, DISTILLED), hashes(ORIGIN, FULL)] {
        assert_ne!(other[0], base[0]);
        assert_ne!(other[1], base[1]);
    }
}

#[test]
fn input_values_that_are_not_finite_count_as_silence() {
    let dir = TempDir::new("not-finite");
    let mut mix = song(44_100, 2, 1000);
    mix[100] = f32::NAN;
    mix[201] = f32::INFINITY;
    mix[302] = f32::NEG_INFINITY;
    let job = Job::new(dir.path(), 44_100, 2, &mix);
    assert_succeeded(&execute(&FakeBackend::default(), job.args()));
    for path in [&job.vocals, &job.instrumental] {
        let (_, samples) = decode(path);
        for at in [100, 201, 302] {
            assert!(samples[at].abs() <= 1.0 / 32_768.0, "{at}: {}", samples[at]);
        }
    }
}

#[test]
fn an_unreadable_input_is_reported_before_a_missing_gpu() {
    let dir = TempDir::new("order");
    let mut job = Job::short(dir.path());
    job.input = dir.path().join("no-such.wav");
    let backend = FakeBackend {
        adapters: Ok(Vec::new()),
        ..FakeBackend::default()
    };
    assert_failed(&execute(&backend, job.args()), 5, "input");
}

#[test]
fn an_unsupported_input_names_its_folder_once() {
    let dir = TempDir::new("channels");
    let job = Job::new(dir.path(), 44_100, 3, &[0.0; 30]);
    let message = assert_failed(&execute(&FakeBackend::default(), job.args()), 5, "input");
    let folder = dir.path().display().to_string();
    assert_eq!(message.matches(&folder).count(), 1, "{message}");
    assert!(message.ends_with(": input.wav"), "{message}");
}
