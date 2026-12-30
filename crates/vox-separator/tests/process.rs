//! アプリの側の口 (`vox_core::ProcessSeparator`) と、子のプロセスのやり取り。 この実行ファイルを
//! `vox-separator.exe` の名前で写すと、偽物の `Backend` を使う `vox-separator` になる。 `probe` の
//! 動きは実行ファイルの隣の、`separate` の動きは `--model-dir` の `scenario.txt` で選ぶ。

// 偽物の出力の種類には、ここで使わないものがある
#[allow(dead_code)]
mod common;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use tracing::subscriber::{DefaultGuard, NoSubscriber};
use vox_core::logging::{self, Logging, RealLogFs};
use vox_core::{
    AnalysisProgress, GpuAdapter, ProcessSeparator, SEPARATION_MODELS, SeparationDevice,
    SeparationError, SeparationRequest, SourceHash, SystemClock, VocalSeparator,
};
use vox_io::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, SinkError};
use vox_separator::protocol::{Failure, FailureKind};
use vox_separator::run;
use vox_testkit::{TempDir, sine};
use windows::Win32::System::Console::GetConsoleProcessList;
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass,
};

use common::{FakeBackend, FakeOutput};

/// 終わらない偽物が自分で終わるまでの時間。 テストが失敗しても、子を残さないための上限。
const FAKE_LIFETIME: Duration = Duration::from_secs(90);
/// 子が終わるのを待つ上限。 `FAKE_LIFETIME` より短くして、自分で終わった子を成功と数えない。
const WAIT_LIMIT: Duration = Duration::from_secs(30);
const ORIGIN: [u8; 32] = [0xab; 32];

// ---- 偽物の vox-separator ----

fn value_of(args: &[OsString], flag: &str) -> Option<PathBuf> {
    let at = args.iter().position(|arg| arg == flag)?;
    args.get(at + 1).map(PathBuf::from)
}

/// 排他のロックを持ったことを知らせる。 返すファイルを持つ間、ロックが続く。
fn hold_lock(folder: &Path) -> File {
    let lock = File::create(folder.join("lock")).expect("create the lock file");
    lock.lock().expect("lock the file");
    fs::write(folder.join("ready"), std::process::id().to_string()).expect("write a file");
    lock
}

fn say(line: &str) {
    let mut stdout = io::stdout();
    writeln!(stdout, "{line}").expect("write to stdout");
    stdout.flush().expect("flush stdout");
}

fn fake_separator(executable: &Path, args: Vec<OsString>) -> ExitCode {
    let model_dir = value_of(&args, "--model-dir");
    let folder = model_dir.unwrap_or_else(|| executable.parent().expect("a folder").to_owned());
    let scenario = fs::read_to_string(folder.join("scenario.txt")).unwrap_or_default();
    let mut backend = FakeBackend::default();
    let mut lock = None;
    match scenario.as_str() {
        "no-gpu" => backend.adapters = Ok(Vec::new()),
        "adapters-fail" => backend.adapters = Err("no factory".to_owned()),
        "runtime" => backend.runtime = Err("no runtime".to_owned()),
        "model" => {
            eprintln!("fake-stderr-text");
            backend.open_failure = Some(Failure::new(FailureKind::Model, "fake-model-message"));
        }
        "gpu" => backend.run_failure = Some(Failure::new(FailureKind::Gpu, "out of memory")),
        "not-finite" => backend.output = FakeOutput::NotFinite,
        "abort" => std::process::abort(),
        "no-answer" => return ExitCode::SUCCESS,
        "no-done" => {
            say(r#"{"type":"progress","done":1,"total":2}"#);
            return ExitCode::SUCCESS;
        }
        "noise" => {
            say("loading");
            say(r#"{"type":"warning","message":"hot"}"#);
            say(r#"{"type":"progress","done":-1,"total":4}"#);
        }
        "flood" => {
            let mut stderr = io::stderr().lock();
            let filler = "x".repeat(2000);
            stderr.write_all(b"flood \xff\n").expect("write to stderr");
            for n in 1..10_000 {
                writeln!(stderr, "flood {n} {filler}").expect("write to stderr");
            }
        }
        "hang" => {
            let _lock = hold_lock(&folder);
            say(r#"{"type":"progress","done":1,"total":4}"#);
            thread::sleep(FAKE_LIFETIME);
            return ExitCode::FAILURE;
        }
        "done-then-hang" => lock = Some(hold_lock(&folder)),
        _ => {}
    }
    let code = run(args.into_iter(), &backend, &mut io::stdout().lock());

    // SAFETY: 自分を指す擬似ハンドルを渡す
    let priority = unsafe { GetPriorityClass(GetCurrentProcess()) };
    let mut attached = [0; 16];
    // SAFETY: 配列の長さは引数と一緒に渡る
    let consoles = unsafe { GetConsoleProcessList(&mut attached) };
    let report = format!(
        "priority={priority}\nconsole_processes={consoles}\nopened={:?}\n",
        backend.opened.borrow()
    );
    fs::write(folder.join("child.txt"), report).expect("write a file");

    if lock.is_some() {
        thread::sleep(FAKE_LIFETIME);
    }
    ExitCode::from(code)
}

// ---- テストの側 ----

/// 日本語と空白を含むフォルダと、そこに写した偽物の `vox-separator.exe`。
struct Stage {
    folder: PathBuf,
    samples: Vec<f32>,
    files: [PathBuf; 3],
    _dir: TempDir,
}

impl Stage {
    fn new(scenario: &str) -> Stage {
        let dir = TempDir::new("separator-process");
        let folder = dir.path().join("日本語 と 空白");
        fs::create_dir(&folder).expect("create a folder");
        let executable = std::env::current_exe().expect("the path of the executable");
        fs::copy(executable, folder.join("vox-separator.exe")).expect("copy the executable");
        fs::write(folder.join("scenario.txt"), scenario).expect("write a file");
        let files = ["入力.wav", "ボーカル 1.wav", "カラオケ 1.wav"].map(|name| folder.join(name));
        Stage {
            folder,
            samples: sine(44_100, 440.0, 0.5, 2000),
            files,
            _dir: dir,
        }
    }

    fn separator(&self) -> ProcessSeparator {
        ProcessSeparator::new(self.folder.join("vox-separator.exe"))
    }

    /// 1000 フレームのステレオを、蒸留版で GPU を使って分ける内容。
    fn request(&self) -> SeparationRequest<'_> {
        SeparationRequest {
            samples: &self.samples,
            sample_rate: 44_100,
            channels: 2,
            origin: SourceHash(ORIGIN),
            model: &SEPARATION_MODELS[0],
            model_dir: &self.folder,
            device: SeparationDevice::Gpu,
            input: &self.files[0],
            vocals: &self.files[1],
            instrumental: &self.files[2],
        }
    }

    fn separate(&self, progress: &Progress) -> Result<(), SeparationError> {
        self.separator().separate(&self.request(), progress)
    }

    fn ready(&self) -> PathBuf {
        self.folder.join("ready")
    }

    /// 子がロックを持ったままか。
    fn child_is_running(&self) -> bool {
        File::options()
            .write(true)
            .open(self.folder.join("lock"))
            .is_ok_and(|lock| lock.try_lock().is_err())
    }

    /// 子がロックを持った後で終わったことを確かめる。
    #[track_caller]
    fn assert_child_ended(&self) {
        assert!(self.ready().exists(), "the child did not start");
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.child_is_running() {
            assert!(Instant::now() < deadline, "the child is still running");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // テストが失敗して残った子を止める。 ロックを持つ間は、番号はその子のもの
        if self.child_is_running()
            && let Ok(id) = fs::read_to_string(self.ready())
        {
            let _ = Command::new("taskkill").args(["/F", "/PID", &id]).output();
        }
    }
}

/// 進み具合の受け手。
#[derive(Default)]
struct Progress {
    reports: Mutex<Vec<f64>>,
    /// このファイルができたらキャンセルする。
    cancel_when: Option<PathBuf>,
    /// この時刻を過ぎたらキャンセルする。
    cancel_at: Option<Instant>,
    panic_on_report: AtomicBool,
}

impl AnalysisProgress for Progress {
    fn report(&self, fraction: f64) {
        assert!(!self.panic_on_report.load(Ordering::SeqCst), "intended");
        self.reports.lock().expect("lock").push(fraction);
    }

    fn is_cancelled(&self) -> bool {
        self.cancel_when.as_ref().is_some_and(|file| file.exists())
            || self.cancel_at.is_some_and(|at| Instant::now() >= at)
    }
}

/// このスレッドのログを、一時フォルダに書く。
struct Log {
    _guard: DefaultGuard,
    logging: Logging,
    dir: TempDir,
}

impl Log {
    fn start() -> Log {
        // ほかのテストのスレッドが先に通った出力箇所が、捨てる扱いで覚えられないようにする
        static KEEP: OnceLock<tracing::Dispatch> = OnceLock::new();
        KEEP.get_or_init(|| tracing::Dispatch::new(NoSubscriber::new()));
        let dir = TempDir::new("separator-log");
        let logging = logging::start(
            dir.path().to_owned(),
            &SystemClock::default(),
            std::process::id(),
            Arc::new(RealLogFs),
        );
        let guard = tracing::dispatcher::set_default(&logging.dispatch());
        Log {
            _guard: guard,
            logging,
            dir,
        }
    }

    fn text(&self) -> String {
        assert!(self.logging.flush(WAIT_LIMIT), "the log is not written");
        fs::read_to_string(self.dir.path().join(self.logging.file_name())).unwrap_or_default()
    }
}

#[derive(Default)]
struct Decoded(Vec<f32>);

impl DecodeSink for Decoded {
    fn format(&mut self, _: AudioFormat) -> Result<(), SinkError> {
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _: u64) -> Result<(), SinkError> {
        self.0.extend_from_slice(interleaved);
        Ok(())
    }
}

fn decode(path: &Path) -> (AudioFormat, Vec<f32>) {
    let mut file = File::open(path).expect("open a WAV");
    let len = file.metadata().expect("metadata").len();
    let mut decoded = Decoded::default();
    let format = DefaultDecoder
        .decode(&mut file, len, &mut decoded)
        .expect("decode a WAV");
    (format, decoded.0)
}

fn fake_gpu() -> GpuAdapter {
    GpuAdapter {
        name: "Fake GPU".to_owned(),
        dedicated_bytes: 8_000_000_000,
    }
}

fn contains(bytes: &[u8], part: &str) -> bool {
    bytes.windows(part.len()).any(|at| at == part.as_bytes())
}

fn a_separation_reports_progress_to_the_end_and_writes_the_outputs() {
    let stage = Stage::new("");
    let progress = Progress::default();
    assert_eq!(stage.separate(&progress), Ok(()));

    let reports = progress.reports.into_inner().expect("lock");
    assert!(reports.len() >= 4, "{reports:?}");
    assert!(reports.is_sorted(), "{reports:?}");
    assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
    assert_eq!(reports.last(), Some(&1.0), "{reports:?}");

    // 入力の一時 WAV は、読み込んだ音そのままの 32 bit float
    let bytes = fs::read(&stage.files[0]).expect("the input WAV");
    assert_eq!(bytes[20..22], [3, 0]);
    assert_eq!(bytes[34..36], [32, 0]);
    let (format, samples) = decode(&stage.files[0]);
    assert_eq!((format.sample_rate, format.channels), (44_100, 2));
    assert_eq!(samples, stage.samples);

    for path in &stage.files[1..] {
        let (format, samples) = decode(path);
        assert_eq!((format.sample_rate, format.channels), (44_100, 2));
        assert_eq!(samples.len(), 2000);
        let bytes = fs::read(path).expect("an output");
        assert!(contains(&bytes, &"ab".repeat(32)));
        assert!(contains(&bytes, "melband-roformer-distilled-1"));
    }
}

fn the_child_runs_without_a_window_below_the_normal_priority() {
    let stage = Stage::new("");
    assert_eq!(stage.separate(&Progress::default()), Ok(()));
    let report = fs::read_to_string(stage.folder.join("child.txt")).unwrap_or_default();
    let priority = format!("priority={}\n", BELOW_NORMAL_PRIORITY_CLASS.0);
    assert!(report.contains(&priority), "{report}");
    // 親のコンソールを使わず、自分だけのコンソールを持つ
    assert!(report.contains("console_processes=1\n"), "{report}");
}

fn the_device_and_the_model_reach_the_child() {
    let stage = Stage::new("no-gpu");
    let separator = stage.separator();
    let mut request = stage.request();
    assert_eq!(
        separator.separate(&request, &Progress::default()),
        Err(SeparationError::Gpu)
    );
    request.device = SeparationDevice::Cpu;
    assert_eq!(separator.separate(&request, &Progress::default()), Ok(()));
    // 本家版は CPU で動かせない
    request.model = &SEPARATION_MODELS[1];
    assert_eq!(
        separator.separate(&request, &Progress::default()),
        Err(SeparationError::Usage)
    );
}

fn a_probe_answers_with_the_gpu_or_none() {
    for (scenario, expected) in [("", Some(fake_gpu())), ("no-gpu", None)] {
        let stage = Stage::new(scenario);
        let progress = Progress::default();
        assert_eq!(
            stage.separator().probe(&progress),
            Ok(expected),
            "{scenario}"
        );
        assert_eq!(*progress.reports.lock().expect("lock"), [] as [f64; 0]);
    }
}

fn a_probe_that_cannot_list_the_gpus_leaves_the_reason_in_the_log() {
    let stage = Stage::new("adapters-fail");
    let log = Log::start();
    assert_eq!(stage.separator().probe(&Progress::default()), Ok(None));
    let text = log.text();
    assert!(text.contains("cannot list the GPUs: no factory"), "{text}");
}

fn each_kind_of_failure_is_told_apart() {
    for (scenario, error) in [
        ("model", SeparationError::Model),
        ("gpu", SeparationError::Gpu),
        ("not-finite", SeparationError::Other),
        ("runtime", SeparationError::ProgramMissing),
        ("no-done", SeparationError::Other),
        ("abort", SeparationError::Other),
    ] {
        let stage = Stage::new(scenario);
        assert_eq!(
            stage.separate(&Progress::default()),
            Err(error),
            "{scenario}"
        );
    }

    let stage = Stage::new("");
    let mut request = stage.request();
    request.samples = &[];
    let separator = stage.separator();
    assert_eq!(
        separator.separate(&request, &Progress::default()),
        Err(SeparationError::Input)
    );
    let missing = stage.folder.join("ない").join("ボーカル.wav");
    let mut request = stage.request();
    request.vocals = &missing;
    assert_eq!(
        separator.separate(&request, &Progress::default()),
        Err(SeparationError::Output)
    );
}

fn a_probe_without_an_answer_is_another_failure() {
    for scenario in ["no-answer", "abort"] {
        let stage = Stage::new(scenario);
        assert_eq!(
            stage.separator().probe(&Progress::default()),
            Err(SeparationError::Other),
            "{scenario}"
        );
    }
}

fn lines_outside_the_protocol_are_skipped() {
    let stage = Stage::new("noise");
    assert_eq!(stage.separate(&Progress::default()), Ok(()));
    assert_eq!(
        stage.separator().probe(&Progress::default()),
        Ok(Some(fake_gpu()))
    );
}

fn a_failure_leaves_the_message_and_the_standard_error_in_the_log() {
    let stage = Stage::new("model");
    let log = Log::start();
    assert_eq!(
        stage.separate(&Progress::default()),
        Err(SeparationError::Model)
    );
    let text = log.text();
    assert!(text.contains("fake-model-message"), "{text}");
    assert!(text.contains("fake-stderr-text"), "{text}");
}

fn a_flood_on_the_standard_error_does_not_block_and_is_cut_in_the_log() {
    let stage = Stage::new("flood");
    let log = Log::start();
    // 読まれないと子は書き込みで止まるので、待ち続けずに失敗にする
    let progress = Progress {
        cancel_at: Some(Instant::now() + WAIT_LIMIT),
        ..Progress::default()
    };
    assert_eq!(stage.separate(&progress), Ok(()));
    let text = log.text();
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("flood "))
        .collect();
    assert_eq!(lines.len(), 200);
    assert!(lines[0].contains("flood \u{fffd}"), "{}", lines[0]);
    // 1 行は 1,000 文字まで。 `flood 1 ` の 8 文字の後に 992 個
    let text_of_line = lines[1].split_once("flood 1 ").map(|(_, rest)| rest);
    assert_eq!(text_of_line, Some("x".repeat(992).as_str()));
    assert!(text.contains("lines=9800"), "no count of the dropped lines");
}

fn a_child_that_stays_after_done_is_stopped_and_counts_as_success() {
    let stage = Stage::new("done-then-hang");
    let progress = Progress::default();
    let started = Instant::now();
    assert_eq!(stage.separate(&progress), Ok(()));
    let elapsed = started.elapsed();
    // 10 秒は自分で終わるのを待つ
    assert!(elapsed >= Duration::from_secs(10), "{elapsed:?}");
    assert!(elapsed < FAKE_LIFETIME, "{elapsed:?}");
    assert_eq!(progress.reports.lock().expect("lock").last(), Some(&1.0));
    stage.assert_child_ended();
}

fn cancelling_stops_the_child() {
    for probe in [false, true] {
        let stage = Stage::new("hang");
        let progress = Progress {
            cancel_when: Some(stage.ready()),
            ..Progress::default()
        };
        let started = Instant::now();
        let result = if probe {
            stage.separator().probe(&progress).map(|_| ())
        } else {
            stage.separate(&progress)
        };
        assert_eq!(result, Err(SeparationError::Cancelled), "{probe}");
        assert!(started.elapsed() < WAIT_LIMIT, "{probe}");
        stage.assert_child_ended();
    }
}

fn a_panic_of_the_caller_stops_the_child() {
    let stage = Stage::new("hang");
    let progress = Progress::default();
    progress.panic_on_report.store(true, Ordering::SeqCst);
    // 子の進み具合の行を受けて panic する
    let result = panic::catch_unwind(AssertUnwindSafe(|| stage.separate(&progress)));
    assert!(result.is_err(), "{result:?}");
    stage.assert_child_ended();
}

fn a_probe_that_takes_too_long_is_stopped() {
    let stage = Stage::new("hang");
    let separator = stage.separator().with_probe_limit(Duration::from_secs(20));
    let started = Instant::now();
    assert_eq!(
        separator.probe(&Progress::default()),
        Err(SeparationError::Other)
    );
    assert!(started.elapsed() < WAIT_LIMIT);
    stage.assert_child_ended();
}

/// 失敗しても止まる子のプロセス。
struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// アプリの役。 終わらない分離を始めて、止められるのを待つ。
fn fake_app(folder: &Path) -> ExitCode {
    let stage_files = ["input.wav", "vocals.wav", "instrumental.wav"].map(|name| folder.join(name));
    let samples = [0.0; 8];
    let request = SeparationRequest {
        samples: &samples,
        sample_rate: 44_100,
        channels: 2,
        origin: SourceHash(ORIGIN),
        model: &SEPARATION_MODELS[0],
        model_dir: folder,
        device: SeparationDevice::Cpu,
        input: &stage_files[0],
        vocals: &stage_files[1],
        instrumental: &stage_files[2],
    };
    let result = ProcessSeparator::new(folder.join("vox-separator.exe"))
        .separate(&request, &Progress::default());
    eprintln!("the fake app was not killed: {result:?}");
    ExitCode::FAILURE
}

fn killing_the_app_stops_the_child() {
    let stage = Stage::new("hang");
    let executable = std::env::current_exe().expect("the path of the executable");
    let mut app = Killed(
        Command::new(executable)
            .arg("--fake-app")
            .arg(&stage.folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("start the fake app"),
    );
    let deadline = Instant::now() + WAIT_LIMIT;
    while !stage.ready().exists() {
        assert!(Instant::now() < deadline, "the child did not start");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(stage.child_is_running());
    app.0.kill().expect("kill the fake app");
    app.0.wait().expect("wait for the fake app");
    stage.assert_child_ended();
}

fn the_real_program_without_its_dlls_is_missing() {
    let stage = Stage::new("");
    // `target` に DLL が置いてあっても変わらないように、写して使う
    fs::copy(
        env!("CARGO_BIN_EXE_vox-separator"),
        stage.folder.join("vox-separator.exe"),
    )
    .expect("copy the executable");
    let separator = stage.separator();
    assert_eq!(
        separator.probe(&Progress::default()),
        Err(SeparationError::ProgramMissing)
    );
    assert_eq!(
        separator.separate(&stage.request(), &Progress::default()),
        Err(SeparationError::ProgramMissing)
    );
}

// ---- テストの実行 ----

macro_rules! tests {
    ($($name:ident),* $(,)?) => {
        const TESTS: &[(&str, fn())] = &[$((stringify!($name), $name)),*];
    };
}

tests![
    a_separation_reports_progress_to_the_end_and_writes_the_outputs,
    the_child_runs_without_a_window_below_the_normal_priority,
    the_device_and_the_model_reach_the_child,
    a_probe_answers_with_the_gpu_or_none,
    a_probe_that_cannot_list_the_gpus_leaves_the_reason_in_the_log,
    each_kind_of_failure_is_told_apart,
    a_probe_without_an_answer_is_another_failure,
    lines_outside_the_protocol_are_skipped,
    a_failure_leaves_the_message_and_the_standard_error_in_the_log,
    a_flood_on_the_standard_error_does_not_block_and_is_cut_in_the_log,
    a_child_that_stays_after_done_is_stopped_and_counts_as_success,
    cancelling_stops_the_child,
    a_panic_of_the_caller_stops_the_child,
    a_probe_that_takes_too_long_is_stopped,
    killing_the_app_stops_the_child,
    the_real_program_without_its_dlls_is_missing,
];

/// libtest の引数のうち、名前の絞り込みと `--list` に応える。 ほかの指定は読み飛ばす。
fn run_tests(args: Vec<OsString>) -> ExitCode {
    let (mut filters, mut skips) = (Vec::new(), Vec::new());
    let (mut exact, mut list, mut ignored) = (false, false, false);
    let mut args = args
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--exact" => exact = true,
            "--list" => list = true,
            // 無視するテストはない
            "--ignored" => ignored = true,
            "--skip" => skips.extend(args.next()),
            "--test-threads" | "--format" | "--color" => drop(args.next()),
            flag if flag.starts_with('-') => {}
            _ => filters.push(arg),
        }
    }
    let matches = |name: &str, filter: &String| {
        if exact {
            name == filter
        } else {
            name.contains(filter.as_str())
        }
    };
    let selected: Vec<_> = TESTS
        .iter()
        .filter(|(name, _)| {
            !ignored
                && (filters.is_empty() || filters.iter().any(|f| matches(name, f)))
                && !skips.iter().any(|f| matches(name, f))
        })
        .collect();
    if list {
        for (name, _) in &selected {
            println!("{name}: test");
        }
        return ExitCode::SUCCESS;
    }

    static PANICS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    panic::set_hook(Box::new(|info| {
        let thread = thread::current().name().unwrap_or_default().to_owned();
        PANICS
            .lock()
            .expect("lock")
            .push((thread.clone(), format!("thread '{thread}' {info}")));
    }));
    println!("\nrunning {} tests", selected.len());
    let started = Instant::now();
    // ほとんどの時間は待ちなので、並べて動かす
    let failed: Vec<&str> = thread::scope(|scope| {
        let running: Vec<_> = selected
            .iter()
            .map(|(name, test)| {
                let thread = thread::Builder::new().name((*name).to_owned());
                (
                    *name,
                    thread.spawn_scoped(scope, test).expect("start a thread"),
                )
            })
            .collect();
        running
            .into_iter()
            .filter_map(|(name, thread)| {
                let passed = thread.join().is_ok();
                println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
                (!passed).then_some(name)
            })
            .collect()
    });
    if !failed.is_empty() {
        println!("\nfailures:\n");
        for (thread, message) in PANICS.lock().expect("lock").iter() {
            if failed.contains(&thread.as_str()) {
                println!("---- {thread} stdout ----\n{message}\n");
            }
        }
        println!("failures:");
        for name in &failed {
            println!("    {name}");
        }
    }
    println!(
        "\ntest result: {}. {} passed; {} failed; 0 ignored; 0 measured; {} filtered out; finished in {:.2}s\n",
        if failed.is_empty() { "ok" } else { "FAILED" },
        selected.len() - failed.len(),
        failed.len(),
        TESTS.len() - selected.len(),
        started.elapsed().as_secs_f64(),
    );
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(101)
    }
}

fn main() -> ExitCode {
    let executable = std::env::current_exe().expect("the path of the executable");
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if executable
        .file_stem()
        .is_some_and(|name| name == "vox-separator")
    {
        return fake_separator(&executable, args);
    }
    match args.as_slice() {
        [flag, folder] if flag == "--fake-app" => fake_app(Path::new(folder)),
        _ => run_tests(args),
    }
}
