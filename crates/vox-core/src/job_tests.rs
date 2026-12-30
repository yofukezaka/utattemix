//! ジョブの共通の部品 (`JobDefinition`・`JobContext`・`JobHost`) のテスト (feature doc f016 の J1・J6)。
//! テスト専用のジョブの定義 (`ScriptedJob`) は、このファイルの中だけにある。 本体はテストが送る命令を 1 つずつ
//! 実行し、実行した後に確認の返事を返すので、テストは本体の進み具合を決めて読める。 期待値は literal。

use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use vox_io::{DefaultDecoder, Flow, LoadEnv, LoadObserver, PcmPins, RealFileOps, Stage};

use crate::files_in_use::FilesInUse;
use crate::job::{JobContext, JobDefinition, JobKind, JobOutcome, StageProgress, default_percent};
use crate::load_job::LoadJob;
use crate::project_session::OpenJob;
use crate::relink::RelinkJob;
use crate::test_support::{Capture, TempDir, WAIT_LIMIT, config, stepping_hook, wait_idle};
use crate::{
    JobId, JobStatus, Migrations, ObserverHook, Session, SessionEvent, SourceHash, TrackRole,
};

/// 本体が返す結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output {
    Done,
    Failed,
    Cancelled,
    Panicked,
    SpawnFailed,
    Disconnected,
}

/// テストが本体に送る命令。
enum Cmd {
    Report(usize, f64),
    AddStages(Vec<f64>),
    Finish,
    Probe,
    Observe {
        base: usize,
        stage: Stage,
        fraction: f64,
    },
    Panic,
    Return(Output),
}

/// 本体が命令を実行した後に返す確認。
#[derive(Debug, Clone, Default)]
struct Ack {
    /// 命令を実行した時点で、キャンセルが要求されていたか。
    cancelled: bool,
    /// `Observe` が受け取った戻り値。
    flow: Option<Flow>,
    /// `AddStages` が返した、足した最初の段階の番号。
    first_added: Option<usize>,
    /// 本体が `JobContext::id` で読んだ識別子。
    job_id: Option<JobId>,
    /// 本体が動いているスレッドの名前。
    thread_name: Option<String>,
}

/// 型で区別するための印 (`any_of` の確認用)。
struct Marker;

/// テスト専用のジョブの定義。 `kind` は引数で決める (既定は `JobKind::Load`)。
struct ScriptedJob<M = ()> {
    kind: JobKind,
    weights: Vec<f64>,
    path: PathBuf,
    commands: Receiver<Cmd>,
    acks: Sender<Ack>,
    applied: Arc<Mutex<Vec<Output>>>,
    discarded: Arc<AtomicUsize>,
    finished: Arc<AtomicBool>,
    return_delay: Duration,
    /// 真なら、キャンセルの旗が立っていても、`Output::Done` の結果は残す。
    keeps_done_result: bool,
    _marker: PhantomData<fn() -> M>,
}

/// テストから `ScriptedJob` を動かす手。
struct Driver {
    commands: Sender<Cmd>,
    acks: Receiver<Ack>,
    applied: Arc<Mutex<Vec<Output>>>,
    discarded: Arc<AtomicUsize>,
    finished: Arc<AtomicBool>,
}

fn scripted_with<M>(
    kind: JobKind,
    weights: &[f64],
    return_delay: Duration,
) -> (ScriptedJob<M>, Driver) {
    let (command_tx, command_rx) = unbounded();
    let (ack_tx, ack_rx) = unbounded();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let discarded = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicBool::new(false));
    let job = ScriptedJob {
        kind,
        weights: weights.to_vec(),
        path: PathBuf::from("scripted.wav"),
        commands: command_rx,
        acks: ack_tx,
        applied: Arc::clone(&applied),
        discarded: Arc::clone(&discarded),
        finished: Arc::clone(&finished),
        return_delay,
        keeps_done_result: false,
        _marker: PhantomData,
    };
    let driver = Driver {
        commands: command_tx,
        acks: ack_rx,
        applied,
        discarded,
        finished,
    };
    (job, driver)
}

fn scripted(weights: &[f64]) -> (ScriptedJob, Driver) {
    scripted_with(JobKind::Load, weights, Duration::ZERO)
}

fn scripted_kind(kind: JobKind) -> (ScriptedJob, Driver) {
    scripted_with(kind, &[1.0], Duration::ZERO)
}

impl Driver {
    /// 命令を送り、本体が実行して返す確認を待つ。
    fn send(&self, command: Cmd) -> Ack {
        self.send_without_waiting(command);
        let ack = self.acks.recv_timeout(WAIT_LIMIT);
        assert!(ack.is_ok(), "本体から確認が返る: {ack:?}");
        ack.unwrap_or_default()
    }

    fn send_without_waiting(&self, command: Cmd) {
        let sent = self.commands.send(command);
        assert!(sent.is_ok(), "本体が命令を受け取れる");
    }

    fn wait_ack(&self) -> Ack {
        let ack = self.acks.recv_timeout(WAIT_LIMIT);
        assert!(ack.is_ok(), "本体から確認が返る: {ack:?}");
        ack.unwrap_or_default()
    }

    fn applied(&self) -> Vec<Output> {
        self.applied.lock().unwrap().clone()
    }

    fn discarded(&self) -> usize {
        self.discarded.load(Ordering::SeqCst)
    }
}

impl<M: Send + Sync + 'static> JobDefinition for ScriptedJob<M> {
    type Output = Output;

    fn kind(&self) -> JobKind {
        self.kind
    }

    fn row_name(&self) -> String {
        "scripted.wav".to_string()
    }

    fn log_path(&self) -> &Path {
        &self.path
    }

    fn thread_prefix(&self) -> &'static str {
        "load-job"
    }

    fn stages(&self) -> Vec<f64> {
        self.weights.clone()
    }

    fn run(&self, ctx: &JobContext) -> Output {
        loop {
            let Ok(command) = self.commands.recv_timeout(WAIT_LIMIT) else {
                return Output::Disconnected;
            };
            let mut ack = Ack::default();
            match command {
                Cmd::Report(stage, fraction) => ctx.report(stage, fraction),
                Cmd::AddStages(weights) => ack.first_added = Some(ctx.add_stages(&weights)),
                Cmd::Finish => ctx.finish(),
                Cmd::Probe => {}
                Cmd::Observe {
                    base,
                    stage,
                    fraction,
                } => ack.flow = Some(ctx.observer(base).progress(stage, fraction)),
                Cmd::Panic => panic!("boom in scripted job"),
                Cmd::Return(output) => {
                    ack.cancelled = ctx.is_cancelled();
                    std::thread::sleep(self.return_delay);
                    self.finished.store(true, Ordering::SeqCst);
                    let _ = self.acks.send(ack);
                    return output;
                }
            }
            ack.cancelled = ctx.is_cancelled();
            ack.job_id = Some(ctx.id());
            ack.thread_name = std::thread::current().name().map(str::to_string);
            let _ = self.acks.send(ack);
        }
    }

    fn on_panic(&self) -> Output {
        Output::Panicked
    }

    fn on_spawn_failed(&self) -> Output {
        Output::SpawnFailed
    }

    fn outcome(&self, output: &Output) -> JobOutcome {
        match output {
            Output::Done => JobOutcome::Completed,
            Output::Cancelled => JobOutcome::Cancelled,
            Output::Failed | Output::Panicked | Output::SpawnFailed | Output::Disconnected => {
                JobOutcome::Failed(format!("{output:?}"))
            }
        }
    }

    fn keeps_result_when_cancelled(&self, output: &Output) -> bool {
        self.keeps_done_result && *output == Output::Done
    }

    fn apply(
        &self,
        _id: JobId,
        output: Output,
        _session: &mut Session,
        _events: &mut Vec<SessionEvent>,
    ) {
        self.applied.lock().unwrap().push(output);
    }

    fn discarded(&self, _id: JobId, _session: &mut Session) {
        self.discarded.fetch_add(1, Ordering::SeqCst);
    }
}

fn new_session(label: &str) -> (Session, TempDir) {
    let tmp = TempDir::new(label);
    let session = Session::new(config(tmp.cache_dir()));
    (session, tmp)
}

fn new_session_with_hook(label: &str, hook: ObserverHook) -> (Session, TempDir) {
    let tmp = TempDir::new(label);
    let mut cfg = config(tmp.cache_dir());
    cfg.observer_hook = Some(hook);
    (Session::new(cfg), tmp)
}

/// 実行中のジョブが 1 つだけであることを確かめて、その状態を返す。
fn only_job(session: &Session) -> JobStatus {
    let jobs = session.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    jobs[0].clone()
}

fn percent_of_only_job(session: &Session) -> u8 {
    only_job(session).percent
}

/// 重み `weights` のジョブを始め、`reports` を順に報告した直後の進捗の整数を読む。 ジョブは終わらせる。
fn percent_after(weights: &[f64], reports: &[(usize, f64)]) -> u8 {
    let (mut session, _tmp) = new_session("percent-after");
    let (job, driver) = scripted(weights);
    session.start_job(job);
    for &(stage, fraction) in reports {
        driver.send(Cmd::Report(stage, fraction));
    }
    let percent = percent_of_only_job(&session);
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
    percent
}

// ---- J1: 進捗 ----

#[test]
fn j1_progress_follows_the_weights() {
    // (段階 0 の割合, 段階 1 の割合, 期待する進捗の整数)。 重みは 1 と 3
    let cases: [(f64, f64, u8); 6] = [
        (0.0, 0.0, 0),
        (1.0, 0.0, 25),
        (0.0, 1.0, 75),
        (0.5, 0.5, 50),
        (1.0, 0.99, 99),
        (1.0, 1.0, 100),
    ];
    for (first, second, expected) in cases {
        let actual = percent_after(&[1.0, 3.0], &[(0, first), (1, second)]);
        assert_eq!(actual, expected, "割合 ({first}, {second})");
    }
}

#[test]
fn j1_the_status_row_has_the_kind_the_row_name_and_zero_percent_at_the_start() {
    let (mut session, _tmp) = new_session("row");
    let (job, driver) = scripted(&[1.0, 3.0]);
    let id = session.start_job(job);

    let status = only_job(&session);

    assert_eq!(status.id, id);
    assert_eq!(status.kind, JobKind::Load);
    assert_eq!(status.file_name, "scripted.wav");
    assert_eq!(status.percent, 0);
    // 本体が読む識別子は、始めたときに返った識別子と同じ
    assert_eq!(driver.send(Cmd::Probe).job_id, Some(id));
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

#[test]
fn j1_progress_never_decreases_and_ignores_bad_values() {
    let (mut session, _tmp) = new_session("monotonic");
    let (job, driver) = scripted(&[1.0, 3.0]);
    session.start_job(job);
    driver.send(Cmd::Report(0, 1.0));
    assert_eq!(percent_of_only_job(&session), 25);

    // 小さい割合は、割合も整数も減らさない
    driver.send(Cmd::Report(0, 0.5));
    assert_eq!(percent_of_only_job(&session), 25);
    // 有限でない値と、ない段階への報告は無視する (無限大を 1 として扱うと 100 になる)
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        driver.send(Cmd::Report(1, bad));
        assert_eq!(percent_of_only_job(&session), 25, "{bad}");
    }
    driver.send(Cmd::Report(2, 1.0));
    assert_eq!(percent_of_only_job(&session), 25);
    // -1 は 0 として扱う。 割合は減らさず、初めの 0 との大きい方を取るので、外からは「25 のまま」としか
    // 観察できない (0 に収めず負の値を使うと整数が下がる実装は、ここで見つかる)
    driver.send(Cmd::Report(1, -1.0));
    assert_eq!(percent_of_only_job(&session), 25);
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);

    // 2 は 1 として扱う (そのまま使うと 50 になる)
    assert_eq!(percent_after(&[1.0, 3.0], &[(0, 2.0)]), 25);
}

#[test]
fn j1_added_stages_change_the_total() {
    let (mut session, _tmp) = new_session("added-stages");
    let (job, driver) = scripted(&[1.0]);
    session.start_job(job);

    // 割合 1 の前に、重み 1 の段階を足す
    let added = driver.send(Cmd::AddStages(vec![1.0]));
    assert_eq!(added.first_added, Some(1));
    driver.send(Cmd::Report(0, 1.0));
    assert_eq!(percent_of_only_job(&session), 50);

    // 合計が増えても、進捗の整数は減らない (足した後に報告すると、式の値は 40 になる)
    let added = driver.send(Cmd::AddStages(vec![2.0, 1.0]));
    assert_eq!(added.first_added, Some(2));
    assert_eq!(percent_of_only_job(&session), 50);
    driver.send(Cmd::Report(1, 1.0));
    assert_eq!(percent_of_only_job(&session), 50);

    driver.send(Cmd::Finish);
    assert_eq!(percent_of_only_job(&session), 100);
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

/// `percent` が呼ばれるたびに、受け取った段階の割合を記録するジョブの定義。 本体は `updates` を `report_many` で
/// 1 回だけ報告して終わる。
struct RecordingJob {
    updates: Vec<(usize, f64)>,
    calls: Arc<Mutex<Vec<Vec<f64>>>>,
}

impl JobDefinition for RecordingJob {
    type Output = ();

    fn kind(&self) -> JobKind {
        JobKind::Load
    }

    fn row_name(&self) -> String {
        "recording.wav".to_string()
    }

    fn log_path(&self) -> &Path {
        Path::new("recording.wav")
    }

    fn thread_prefix(&self) -> &'static str {
        "load-job"
    }

    fn stages(&self) -> Vec<f64> {
        vec![1.0, 1.0, 1.0]
    }

    fn percent(&self, stages: &[StageProgress]) -> u8 {
        self.calls
            .lock()
            .unwrap()
            .push(stages.iter().map(|stage| stage.fraction).collect());
        default_percent(stages)
    }

    fn run(&self, ctx: &JobContext) {
        ctx.report_many(&self.updates);
    }

    fn on_panic(&self) {}

    fn on_spawn_failed(&self) {}

    fn outcome(&self, _output: &()) -> JobOutcome {
        JobOutcome::Completed
    }

    fn apply(
        &self,
        _id: JobId,
        _output: (),
        _session: &mut Session,
        _events: &mut Vec<SessionEvent>,
    ) {
    }
}

/// `updates` を `report_many` で報告したときに、`percent` が受け取った段階の割合の列を返す。
fn percent_calls_after_report_many(updates: &[(usize, f64)]) -> Vec<Vec<f64>> {
    let (mut session, _tmp) = new_session("report-many");
    let calls = Arc::new(Mutex::new(Vec::new()));
    session.start_job(RecordingJob {
        updates: updates.to_vec(),
        calls: Arc::clone(&calls),
    });
    wait_idle(&mut session);
    let mut recorded = calls.lock().unwrap();
    std::mem::take(&mut *recorded)
}

#[test]
fn j1_report_many_updates_the_stages_with_one_percent_call() {
    // 3 段階を 1 回で 1.0 にしても、途中の組み合わせ (1, 0, 0)・(1, 1, 0) では `percent` を呼ばない
    let calls = percent_calls_after_report_many(&[(0, 1.0), (1, 1.0), (2, 1.0)]);

    assert_eq!(calls, vec![vec![1.0, 1.0, 1.0]]);
}

#[test]
fn j1_report_many_clamps_and_ignores_bad_values_like_report() {
    // 有限でない値とない段階は無視し、2 は 1 に、-1 は 0 に収める
    let calls = percent_calls_after_report_many(&[
        (0, f64::NAN),
        (1, 2.0),
        (5, 1.0),
        (2, -1.0),
        (0, f64::INFINITY),
    ]);

    assert_eq!(calls, vec![vec![0.0, 1.0, 0.0]]);
}

// ---- J1: キャンセル・結果・ログ ----

#[test]
fn j1_cancel_stops_the_job_and_nothing_is_applied() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("cancel");
    let (job, driver) = scripted(&[1.0]);
    let id = session.start_job(job);
    assert!(!driver.send(Cmd::Probe).cancelled);

    session.cancel_job(id);

    assert!(driver.send(Cmd::Probe).cancelled);
    // 本体が完了の結果を返しても反映しない
    driver.send(Cmd::Return(Output::Done));
    let events = wait_idle(&mut session);
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(driver.applied(), Vec::<Output>::new());
    assert_eq!(driver.discarded(), 1);
    assert_eq!(session.jobs(), Vec::<JobStatus>::new());
    assert_eq!(capture.lines("job cancelled").len(), 1);
    assert_eq!(capture.lines("job completed").len(), 0);
    assert_eq!(capture.lines("job failed").len(), 0);
}

#[test]
fn j1_a_flagged_job_that_fails_is_not_applied_either() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("cancel-failed");
    let (job, driver) = scripted(&[1.0]);
    let id = session.start_job(job);
    session.cancel_job(id);

    driver.send(Cmd::Return(Output::Failed));
    wait_idle(&mut session);

    assert_eq!(driver.applied(), Vec::<Output>::new());
    assert_eq!(driver.discarded(), 1);
    assert_eq!(capture.lines("job cancelled").len(), 1);
    assert_eq!(capture.lines("job failed").len(), 0);
}

#[test]
fn a_kept_result_is_applied_after_a_cancel() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("kept-after-cancel");
    let (mut job, driver) = scripted_kind(JobKind::Export);
    job.keeps_done_result = true;
    let id = session.start_job(job);

    session.cancel_job(id);

    assert!(driver.send(Cmd::Probe).cancelled);
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
    assert_eq!(driver.applied(), vec![Output::Done]);
    assert_eq!(driver.discarded(), 0);
    let completed = capture.lines("job completed");
    assert_eq!(completed.len(), 1, "{completed:?}");
    assert!(completed[0].contains("kind=export"), "{}", completed[0]);
    assert_eq!(capture.lines("job cancelled").len(), 0);
}

#[test]
fn other_results_are_discarded_after_a_cancel() {
    // 完了の結果だけを残すジョブでも、失敗とキャンセルの結果は捨てる
    for output in [Output::Failed, Output::Cancelled] {
        let capture = Capture::start();
        let (mut session, _tmp) = new_session("discarded-after-cancel");
        let (mut job, driver) = scripted_kind(JobKind::Export);
        job.keeps_done_result = true;
        let id = session.start_job(job);
        session.cancel_job(id);

        driver.send(Cmd::Return(output));
        wait_idle(&mut session);

        assert_eq!(driver.applied(), Vec::<Output>::new(), "{output:?}");
        assert_eq!(driver.discarded(), 1, "{output:?}");
        assert_eq!(capture.lines("job cancelled").len(), 1, "{output:?}");
        assert_eq!(capture.lines("job failed").len(), 0, "{output:?}");
        assert_eq!(capture.lines("job completed").len(), 0, "{output:?}");
    }
}

#[test]
fn replacing_the_project_keeps_the_export_running() {
    let (mut session, _tmp) = new_session("replace-keeps-export");
    let (export, export_driver) = scripted_kind(JobKind::Export);
    let (load, load_driver) = scripted_kind(JobKind::Load);
    session.start_job(export);
    session.start_job(load);

    assert!(session.new_project());

    assert!(!export_driver.send(Cmd::Probe).cancelled);
    // 差し替えは行われていて、読み込みはキャンセルされる
    assert!(load_driver.send(Cmd::Probe).cancelled);
    export_driver.send(Cmd::Return(Output::Done));
    load_driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
    assert_eq!(export_driver.applied(), vec![Output::Done]);
}

#[test]
fn a_completed_job_is_applied_and_logged() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("completed");
    let (job, driver) = scripted(&[1.0]);
    let id = session.start_job(job);

    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);

    assert_eq!(driver.applied(), vec![Output::Done]);
    assert_eq!(driver.discarded(), 0);
    let job_value = format!("job={}", id.0);
    let started = capture.lines("job started");
    assert_eq!(started.len(), 1, "{started:?}");
    for needle in [" INFO ", "kind=load", &job_value, "path=scripted.wav"] {
        assert!(
            started[0].contains(needle),
            "{needle:?} がない: {}",
            started[0]
        );
    }
    let completed = capture.lines("job completed");
    assert_eq!(completed.len(), 1, "{completed:?}");
    for needle in [" INFO ", "kind=load", &job_value, "path=scripted.wav"] {
        assert!(
            completed[0].contains(needle),
            "{needle:?} がない: {}",
            completed[0]
        );
    }
}

#[test]
fn a_failed_output_is_applied_and_logged_as_failed() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("failed");
    let (job, driver) = scripted(&[1.0]);
    session.start_job(job);

    driver.send(Cmd::Return(Output::Failed));
    wait_idle(&mut session);

    assert_eq!(driver.applied(), vec![Output::Failed]);
    let failed = capture.lines("job failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    for needle in [" WARN ", "kind=load", "path=scripted.wav", "error=Failed"] {
        assert!(
            failed[0].contains(needle),
            "{needle:?} がない: {}",
            failed[0]
        );
    }
    assert_eq!(capture.lines("job completed").len(), 0);
}

#[test]
fn a_cancelled_output_without_the_flag_is_logged_and_not_applied() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("self-cancelled");
    let (job, driver) = scripted(&[1.0]);
    session.start_job(job);

    driver.send(Cmd::Return(Output::Cancelled));
    wait_idle(&mut session);

    assert_eq!(driver.applied(), Vec::<Output>::new());
    // 旗を立てていないので、捨てたことにはしない
    assert_eq!(driver.discarded(), 0);
    let cancelled = capture.lines("job cancelled");
    assert_eq!(cancelled.len(), 1, "{cancelled:?}");
    assert!(cancelled[0].contains(" INFO "), "{}", cancelled[0]);
    assert_eq!(capture.lines("job completed").len(), 0);
}

#[test]
fn j1_a_panic_delivers_the_defined_result() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("panic");
    let (job, driver) = scripted(&[1.0]);
    session.start_job(job);

    driver.send_without_waiting(Cmd::Panic);
    wait_idle(&mut session);

    assert_eq!(driver.applied(), vec![Output::Panicked]);
    let panics = capture.lines("panic caught");
    assert_eq!(panics.len(), 1, "{panics:?}");
    for needle in [" ERROR ", "task=load", "panic_message=boom in scripted job"] {
        assert!(
            panics[0].contains(needle),
            "{needle:?} がない: {}",
            panics[0]
        );
    }
    assert_eq!(capture.lines("job failed").len(), 1);
}

#[test]
fn a_worker_panic_writes_two_lines_and_the_job_still_fails() {
    crate::panic_log_tests::install_once_for_tests();
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("panic-hook");
    let (job, driver) = scripted(&[1.0]);
    session.start_job(job);

    driver.send_without_waiting(Cmd::Panic);
    wait_idle(&mut session);

    // ジョブの失敗の知らせと、アプリが続く動きは、フックがなかったときと同じ
    assert_eq!(driver.applied(), vec![Output::Panicked]);
    assert_eq!(capture.lines("job failed").len(), 1);
    assert!(session.jobs().is_empty());
    // フックの行 (位置つき) と、ワーカーが捕まえた行の 2 行が、この順に書かれる
    let lines = capture.lines("panic_message=boom in scripted job");
    assert_eq!(lines.len(), 2, "{lines:?}");
    for needle in [" ERROR ", "job_tests.rs", "line=", "thread=load-job-"] {
        assert!(lines[0].contains(needle), "{needle:?} がない: {}", lines[0]);
    }
    assert!(!lines[0].contains("panic caught"), "{}", lines[0]);
    assert!(lines[1].contains("panic caught"), "{}", lines[1]);
}

#[test]
fn j1_a_spawn_failure_delivers_the_defined_result() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("spawn-failure");
    let (job, driver) = scripted(&[1.0]);
    session.job_host().fail_next_spawn();
    session.start_job(job);
    // スレッドを作れなくても、一覧には行がある
    assert_eq!(only_job(&session).kind, JobKind::Load);

    wait_idle(&mut session);

    assert_eq!(driver.applied(), vec![Output::SpawnFailed]);
    assert_eq!(capture.lines("job started").len(), 1);
    assert_eq!(capture.lines("panic caught").len(), 0);
    assert_eq!(capture.lines("job failed").len(), 1);
}

#[test]
fn only_the_next_spawn_is_failed() {
    let (mut session, _tmp) = new_session("spawn-failure-once");
    let (first, first_driver) = scripted(&[1.0]);
    let (second, second_driver) = scripted(&[1.0]);
    session.job_host().fail_next_spawn();
    session.start_job(first);
    session.start_job(second);

    second_driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);

    assert_eq!(first_driver.applied(), vec![Output::SpawnFailed]);
    assert_eq!(second_driver.applied(), vec![Output::Done]);
}

#[test]
fn the_worker_thread_is_named_with_the_prefix_and_the_job_id() {
    let (mut session, _tmp) = new_session("thread-name");
    let (job, driver) = scripted(&[1.0]);
    let id = session.start_job(job);

    let ack = driver.send(Cmd::Probe);

    assert_eq!(ack.thread_name, Some(format!("load-job-{}", id.0)));
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

#[test]
fn a_result_for_an_unknown_job_is_discarded() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("unknown-job");
    let (job, driver) = scripted(&[1.0]);
    session.start_job(job);
    // 一覧にないジョブ (捨てたもの) の結果が届いても、何も反映せず、ログも書かない
    session
        .job_host()
        .send_for_test(JobId(u64::MAX), Box::new(Output::Done));

    let events = session.poll();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(driver.applied(), Vec::<Output>::new());
    assert_eq!(capture.lines("job completed").len(), 0);
    // 動いているジョブには触れない
    assert_eq!(session.jobs().len(), 1);
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
    assert_eq!(driver.applied(), vec![Output::Done]);
}

#[test]
fn the_three_definitions_name_their_threads_with_the_existing_prefixes() {
    let env = || LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    };
    let files = FilesInUse::default();
    let load = LoadJob::new(
        TrackRole::Karaoke,
        "a.wav".into(),
        "cache".into(),
        env(),
        Default::default(),
        &files,
    );
    let open = OpenJob::new(
        "p.voxproj".into(),
        vec!["p.voxproj".into()],
        "p.voxproj".to_string(),
        "cache".into(),
        env(),
        Migrations::default(),
        &files,
    );
    let relink = RelinkJob::new(
        SourceHash([1; 32]),
        "a.wav".into(),
        "cache".into(),
        env(),
        &files,
    );

    assert_eq!(load.thread_prefix(), "load-job");
    assert_eq!(open.thread_prefix(), "open-job");
    assert_eq!(relink.thread_prefix(), "relink-job");
    // ステータス表示の行の名前と種類
    assert_eq!(load.row_name(), "a.wav");
    assert_eq!(relink.row_name(), "a.wav");
    assert_eq!(open.row_name(), "p.voxproj");
    assert_eq!(load.kind(), JobKind::Load);
    assert_eq!(open.kind(), JobKind::OpenProject);
    assert_eq!(relink.kind(), JobKind::Relink);
}

// ---- J6: 1 ジョブ 1 スレッド ----

#[test]
fn j6_a_stopped_job_does_not_block_another() {
    let (mut session, _tmp) = new_session("independent");
    let (first, first_driver) = scripted(&[1.0]);
    let (second, second_driver) = scripted(&[1.0]);
    let first_id = session.start_job(first);
    let second_id = session.start_job(second);
    assert_eq!(
        session.jobs().iter().map(|job| job.id).collect::<Vec<_>>(),
        vec![first_id, second_id]
    );

    // 1 つ目の本体を止めたまま、2 つ目を完了させる
    second_driver.send(Cmd::Return(Output::Done));
    let deadline = std::time::Instant::now() + WAIT_LIMIT;
    while second_driver.applied().is_empty() {
        session.poll();
        assert!(std::time::Instant::now() < deadline, "2 つ目が反映されない");
        std::thread::yield_now();
    }

    assert_eq!(second_driver.applied(), vec![Output::Done]);
    assert_eq!(first_driver.applied(), Vec::<Output>::new());
    assert_eq!(
        session.jobs().iter().map(|job| job.id).collect::<Vec<_>>(),
        vec![first_id]
    );
    assert!(session.has_running_jobs());

    // そのあと 1 つ目を進めると完了する
    first_driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
    assert_eq!(first_driver.applied(), vec![Output::Done]);
    assert!(!session.has_running_jobs());
}

// ---- ObserverHook と observer ----

#[test]
fn the_observer_updates_before_calling_the_hook() {
    let (hook, arrived, go) = stepping_hook();
    let (mut session, _tmp) = new_session_with_hook("observer-order", hook);
    let (job, driver) = scripted(&[1.0, 2.0, 4.0]);
    session.start_job(job);

    // (通知の段階, 割合, 通知の直後に読める進捗の整数)
    let steps: [(Stage, f64, u8); 3] = [
        (Stage::Hash, 1.0, 14),
        (Stage::Decode, 0.5, 28),
        (Stage::Peaks, 1.0, 85),
    ];
    for (stage, fraction, expected) in steps {
        driver.send_without_waiting(Cmd::Observe {
            base: 0,
            stage,
            fraction,
        });
        let notified = arrived.recv_timeout(WAIT_LIMIT);
        assert_eq!(notified, Ok((stage, fraction)));
        // 受け手が止まっている間に、進捗の整数はその通知を反映している
        assert_eq!(percent_of_only_job(&session), expected, "{stage:?}");
        go.send(()).unwrap();
        assert_eq!(driver.wait_ack().flow, Some(Flow::Continue));
    }
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

#[test]
fn the_observer_maps_stages_from_the_base() {
    let (mut session, _tmp) = new_session("observer-base");
    let (job, driver) = scripted(&[1.0, 2.0, 4.0, 8.0]);
    session.start_job(job);

    // 段階 1 (重み 2) → 13、続けて段階 3 (重み 8) → 66、段階 2 (重み 4) → 93
    for (stage, expected) in [(Stage::Hash, 13), (Stage::Peaks, 66), (Stage::Decode, 93)] {
        let ack = driver.send(Cmd::Observe {
            base: 1,
            stage,
            fraction: 1.0,
        });
        assert_eq!(ack.flow, Some(Flow::Continue));
        assert_eq!(percent_of_only_job(&session), expected, "{stage:?}");
    }
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

struct CancelNow;

impl LoadObserver for CancelNow {
    fn progress(&self, _stage: Stage, _fraction: f64) -> Flow {
        Flow::Cancel
    }
}

#[test]
fn the_observer_returns_cancel_when_the_hook_does() {
    let hook: ObserverHook = Arc::new(|_id: JobId| Arc::new(CancelNow) as Arc<dyn LoadObserver>);
    let (mut session, _tmp) = new_session_with_hook("observer-hook-cancel", hook);
    let (job, driver) = scripted(&[1.0, 2.0, 4.0]);
    session.start_job(job);

    let ack = driver.send(Cmd::Observe {
        base: 0,
        stage: Stage::Hash,
        fraction: 1.0,
    });

    assert_eq!(ack.flow, Some(Flow::Cancel));
    // 通知を返す前に進捗の整数を更新している
    assert_eq!(percent_of_only_job(&session), 14);
    // 受け手が止めても、キャンセルの旗は立たない
    assert!(!ack.cancelled);
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

#[test]
fn the_observer_does_not_call_the_hook_when_already_cancelled() {
    let (hook, arrived, go) = stepping_hook();
    // 受け手を呼んだ場合に止まらないよう、先に進める合図を送っておく
    go.send(()).unwrap();
    let (mut session, _tmp) = new_session_with_hook("observer-flag-first", hook);
    let (job, driver) = scripted(&[1.0, 2.0, 4.0]);
    let id = session.start_job(job);
    session.cancel_job(id);

    let ack = driver.send(Cmd::Observe {
        base: 0,
        stage: Stage::Hash,
        fraction: 1.0,
    });

    assert_eq!(ack.flow, Some(Flow::Cancel));
    assert!(
        arrived.try_recv().is_err(),
        "旗が立っているのに受け手を呼んだ"
    );
    // 旗が立っていても、進捗の整数は更新している
    assert_eq!(percent_of_only_job(&session), 14);
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

#[test]
fn the_observer_checks_the_flag_again_after_the_hook_returns() {
    let (hook, arrived, go) = stepping_hook();
    let (mut session, _tmp) = new_session_with_hook("observer-flag-after", hook);
    let (job, driver) = scripted(&[1.0, 2.0, 4.0]);
    let id = session.start_job(job);

    driver.send_without_waiting(Cmd::Observe {
        base: 0,
        stage: Stage::Hash,
        fraction: 1.0,
    });
    assert!(arrived.recv_timeout(WAIT_LIMIT).is_ok());
    // 受け手が止まっている間に、キャンセルを要求する
    session.cancel_job(id);
    go.send(()).unwrap();

    assert_eq!(driver.wait_ack().flow, Some(Flow::Cancel));
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

#[test]
fn the_hook_is_called_after_job_started_is_logged() {
    let capture = Capture::start();
    let hook: ObserverHook = Arc::new(|_id: JobId| {
        tracing::info!("hook was called");
        Arc::new(CancelNow) as Arc<dyn LoadObserver>
    });
    let (mut session, _tmp) = new_session_with_hook("hook-after-log", hook);
    let (job, driver) = scripted(&[1.0]);

    session.start_job(job);

    // 「job started」の行が先に書かれ、その後に受け手を作る (今の `start_load` などと同じ順)
    let lines: Vec<String> = capture
        .lines("")
        .into_iter()
        .filter(|line| line.contains("job started") || line.contains("hook was called"))
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("job started"), "{lines:?}");
    assert!(lines[1].contains("hook was called"), "{lines:?}");
    driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

#[test]
fn the_hook_is_called_once_per_job_in_start_order_on_the_starting_thread() {
    let calls: Arc<Mutex<Vec<(JobId, std::thread::ThreadId)>>> = Arc::new(Mutex::new(Vec::new()));
    let hook: ObserverHook = {
        let calls = Arc::clone(&calls);
        Arc::new(move |id: JobId| {
            calls
                .lock()
                .unwrap()
                .push((id, std::thread::current().id()));
            Arc::new(CancelNow) as Arc<dyn LoadObserver>
        })
    };
    let (mut session, _tmp) = new_session_with_hook("hook-order", hook);
    let (first, first_driver) = scripted(&[1.0]);
    let (second, second_driver) = scripted(&[1.0]);

    let first_id = session.start_job(first);
    let second_id = session.start_job(second);

    let here = std::thread::current().id();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![(first_id, here), (second_id, here)]
    );
    assert!(first_id < second_id);
    first_driver.send(Cmd::Return(Output::Done));
    second_driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}

// ---- 既定の進捗の式 ----

fn stages_of(fractions: &[f64]) -> Vec<StageProgress> {
    fractions
        .iter()
        .map(|&fraction| StageProgress {
            weight: 1.0,
            fraction,
        })
        .collect()
}

#[test]
fn default_percent_matches_the_load_formula() {
    // 0、1/100 刻みの 101 点、1/1000 の端の点
    let mut points: Vec<f64> = (0..=100).map(|step| f64::from(step) / 100.0).collect();
    // 1 より小さい最大の値は、3 つの和の丸めで 3 になる (99 で止めないと 100 になる)
    points.extend([
        0.001,
        0.333,
        0.667,
        0.999,
        1.0 - 1e-12,
        1.0 - f64::EPSILON / 2.0,
    ]);
    for &hash in &points {
        for &decode in &points {
            for &peaks in &points {
                let expected = vox_io::percent(hash, decode, peaks);
                let actual = default_percent(&stages_of(&[hash, decode, peaks]));
                assert_eq!(actual, expected, "({hash}, {decode}, {peaks})");
            }
        }
    }
}

#[test]
fn default_percent_at_the_literal_points() {
    // 0.57 × 100 は 56.99999999999999 になり、÷ 3 の小数部を切り捨てると 18
    assert_eq!(default_percent(&stages_of(&[0.57, 0.0, 0.0])), 18);
    assert_eq!(default_percent(&stages_of(&[1.0, 1.0, 0.999])), 99);
    assert_eq!(default_percent(&stages_of(&[1.0, 1.0, 1.0])), 100);
    // 1 より小さい最大の値 (0.9999999999999999): 和は丸めで 3 になるが、終わっていないので 99
    assert_eq!(
        default_percent(&stages_of(&[1.0, 1.0, 0.999_999_999_999_999_9])),
        99
    );
}

#[test]
fn default_percent_with_no_stages_is_zero() {
    assert_eq!(default_percent(&[]), 0);
}

// ---- cancel_all_and_wait と Drop ----

#[test]
fn cancel_all_and_wait_waits_for_the_job_and_discards_its_result() {
    let capture = Capture::start();
    let (mut session, _tmp) = new_session("cancel-all");
    let (job, driver) = scripted_with::<()>(JobKind::Load, &[1.0], Duration::from_millis(200));
    session.start_job(job);
    // 本体はまだ命令を待っている。 終わらせる命令を送ると、200 ミリ秒かけて終わる
    driver.send_without_waiting(Cmd::Return(Output::Done));

    session.cancel_all_and_wait();

    // 戻った時点で、スレッドは終わっている。 結果は反映せず、行もない
    assert!(driver.finished.load(Ordering::SeqCst), "待たずに戻った");
    assert_eq!(session.jobs(), Vec::<JobStatus>::new());
    assert!(!session.has_running_jobs());
    let events = session.poll();
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(driver.applied(), Vec::<Output>::new());
    assert_eq!(driver.discarded(), 0);
    assert_eq!(capture.lines("job cancelled").len(), 1);
}

#[test]
fn dropping_the_session_requests_cancel_on_a_new_path_job_and_does_not_wait() {
    let (mut session, _tmp) = new_session("drop-session");
    let (job, driver) = scripted(&[1.0]);
    session.start_job(job);

    // 本体は命令を待ったまま。 捨てる操作は、ジョブが終わるのを待たずに戻る
    drop(session);

    // 本体は動き続けていて、キャンセルが要求されている
    assert!(driver.send(Cmd::Probe).cancelled);
    driver.send(Cmd::Return(Output::Done));
}

// ---- 一覧の問い合わせ ----

#[test]
fn cancel_matching_flags_only_the_matching_kinds() {
    let (mut session, _tmp) = new_session("cancel-matching");
    let (load, load_driver) = scripted_kind(JobKind::Load);
    let (open, open_driver) = scripted_kind(JobKind::OpenProject);
    let (relink, relink_driver) = scripted_kind(JobKind::Relink);
    session.start_job(load);
    session.start_job(open);
    session.start_job(relink);

    session
        .job_host()
        .cancel_matching(|kind| matches!(kind, JobKind::Load | JobKind::Relink));

    assert!(load_driver.send(Cmd::Probe).cancelled);
    assert!(!open_driver.send(Cmd::Probe).cancelled);
    assert!(relink_driver.send(Cmd::Probe).cancelled);
    for driver in [&load_driver, &open_driver, &relink_driver] {
        driver.send(Cmd::Return(Output::Done));
    }
    wait_idle(&mut session);
}

#[test]
fn cancel_of_flags_only_the_matching_jobs_of_the_type() {
    let (mut session, _tmp) = new_session("cancel-of");
    let (matching, matching_driver) = scripted_kind(JobKind::Relink);
    let (unmatched, unmatched_driver) = scripted_kind(JobKind::Load);
    let (other_type, other_driver) =
        scripted_with::<Marker>(JobKind::Relink, &[1.0], Duration::ZERO);
    session.start_job(matching);
    session.start_job(unmatched);
    session.start_job(other_type);

    session
        .job_host()
        .cancel_of::<ScriptedJob>(|job| job.kind == JobKind::Relink);

    assert!(matching_driver.send(Cmd::Probe).cancelled);
    // 条件に合わない
    assert!(!unmatched_driver.send(Cmd::Probe).cancelled);
    // 型が違う
    assert!(!other_driver.send(Cmd::Probe).cancelled);
    for driver in [&matching_driver, &unmatched_driver, &other_driver] {
        driver.send(Cmd::Return(Output::Done));
    }
    wait_idle(&mut session);
}

#[test]
fn any_of_finds_a_definition_by_its_type_and_a_condition() {
    let (mut session, _tmp) = new_session("any-of");
    let (relink, relink_driver) = scripted_kind(JobKind::Relink);
    session.start_job(relink);

    let host = session.job_host();
    assert!(host.any_of::<ScriptedJob>(|job| job.kind == JobKind::Relink));
    // 条件に合わない
    assert!(!host.any_of::<ScriptedJob>(|job| job.kind == JobKind::Load));
    // 型が違う
    assert!(!host.any_of::<ScriptedJob<Marker>>(|_| true));

    relink_driver.send(Cmd::Return(Output::Done));
    wait_idle(&mut session);
}
