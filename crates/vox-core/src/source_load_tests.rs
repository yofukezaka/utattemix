//! 音源を用意して波形ピークを作る手順 (`prepare_source`) のテスト (f195 の R5、R6)。 `JobContext` は `JobHost` だけが
//! 作るので、テストのジョブの定義の本体で呼ぶ。 期待値は literal。
// 期待値はサンプルの値を正確に書いた小数で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use vox_io::{DefaultDecoder, Flow, LoadEnv, LoadError, LoadObserver, PcmPins, RealFileOps, Stage};
use vox_model::{FrameCount, SourceHash};

use crate::JobId;
use crate::job::{
    JobContext, JobDefinition, JobHost, JobKind, JobOutcome, StageProgress, default_percent,
};
use crate::peaks::ZOOMED_LEVEL;
use crate::session::{Session, SessionEvent};
use crate::source_load::{PreparedSource, SourceToPrepare, prepare_source};
use crate::test_support::{L1_SAMPLES, TempDir, WAIT_LIMIT, l1_wav, long_wav};

type Prepared = Result<PreparedSource, LoadError>;

/// 本体で `prepare_source` を 1 回呼ぶジョブ。 段階は 6 つ (始まりが 0 の場合と 3 の場合を見分ける)。
struct PrepareJob {
    path: PathBuf,
    cache_dir: PathBuf,
    expected: Option<SourceHash>,
    first_stage: usize,
    result: Arc<Mutex<Option<Prepared>>>,
    /// 最後に進捗の整数を求めたときの、段階ごとの処理済みの割合。
    fractions: Arc<Mutex<Vec<f64>>>,
}

impl JobDefinition for PrepareJob {
    type Output = ();

    fn kind(&self) -> JobKind {
        JobKind::Load
    }

    fn row_name(&self) -> String {
        "prepare".to_string()
    }

    fn log_path(&self) -> &Path {
        &self.path
    }

    fn thread_prefix(&self) -> &'static str {
        "prepare-job"
    }

    fn stages(&self) -> Vec<f64> {
        vec![1.0; 6]
    }

    fn percent(&self, stages: &[StageProgress]) -> u8 {
        *self.fractions.lock().unwrap() = stages.iter().map(|stage| stage.fraction).collect();
        default_percent(stages)
    }

    fn run(&self, ctx: &JobContext) {
        let env = LoadEnv {
            fs: Arc::new(RealFileOps),
            decoder: Arc::new(DefaultDecoder),
            pins: Arc::new(PcmPins::new()),
        };
        let source = SourceToPrepare {
            path: &self.path,
            cache_dir: &self.cache_dir,
            expected: self.expected,
            first_stage: self.first_stage,
        };
        let prepared = prepare_source(ctx, &env, &source);
        *self.result.lock().unwrap() = Some(prepared);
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

/// `at` が真になる進捗の通知で `Flow::Cancel` を返し、そこに届いたことを残す受け手。
struct CancelAt {
    at: fn(Stage, f64) -> bool,
    reached: Arc<AtomicBool>,
}

impl LoadObserver for CancelAt {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if (self.at)(stage, fraction) {
            self.reached.store(true, Ordering::SeqCst);
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

/// ジョブを 1 つ動かし、`prepare_source` の結果と、段階ごとの処理済みの割合を返す。
fn prepare(
    tmp: &TempDir,
    path: &Path,
    expected: Option<SourceHash>,
    first_stage: usize,
    observer: Option<Arc<dyn LoadObserver>>,
) -> (Prepared, Vec<f64>) {
    let result = Arc::new(Mutex::new(None));
    let fractions = Arc::new(Mutex::new(Vec::new()));
    let mut host = JobHost::new();
    host.start(
        JobId(1),
        PrepareJob {
            path: path.to_path_buf(),
            cache_dir: tmp.cache_dir(),
            expected,
            first_stage,
            result: Arc::clone(&result),
            fractions: Arc::clone(&fractions),
        },
        move || observer,
    );
    let deadline = Instant::now() + WAIT_LIMIT;
    while host.try_recv().is_none() {
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    let prepared = result.lock().unwrap().take();
    assert!(prepared.is_some(), "prepare_source が戻る");
    let fractions = fractions.lock().unwrap().clone();
    (prepared.unwrap(), fractions)
}

/// L1 の WAV の内容のハッシュ。
fn l1_hash() -> SourceHash {
    SourceHash(*blake3::hash(&l1_wav()).as_bytes())
}

fn assert_ready_l1(prepared: Prepared, path: &Path) {
    assert!(
        matches!(prepared, Ok(PreparedSource::Ready { .. })),
        "用意できる"
    );
    let Ok(PreparedSource::Ready { info, pcm, peaks }) = prepared else {
        return;
    };
    assert_eq!(info.hash, l1_hash());
    assert_eq!(info.path, path);
    assert_eq!(info.sample_rate, 44100);
    assert_eq!(info.channels, 1);
    assert_eq!(info.frames, FrameCount(4));
    assert_eq!(pcm.samples(), &L1_SAMPLES[..]);
    assert_eq!(peaks.block(0, ZOOMED_LEVEL, 0), (-1.0, 0.999969482421875));
}

#[test]
fn prepares_the_source_and_its_peaks_without_an_expected_hash() {
    let tmp = TempDir::new("source-load");
    let path = tmp.write("a.wav", &l1_wav());

    let (prepared, _) = prepare(&tmp, &path, None, 0, None);

    assert_ready_l1(prepared, &path);
}

#[test]
fn prepares_the_source_when_the_expected_hash_matches() {
    let tmp = TempDir::new("source-load");
    let path = tmp.write("a.wav", &l1_wav());

    let (prepared, _) = prepare(&tmp, &path, Some(l1_hash()), 0, None);

    assert_ready_l1(prepared, &path);
}

#[test]
fn reports_a_hash_mismatch_without_preparing_the_source() {
    let tmp = TempDir::new("source-load");
    let path = tmp.write("a.wav", &l1_wav());

    let (prepared, _) = prepare(&tmp, &path, Some(SourceHash([7; 32])), 0, None);

    assert!(matches!(prepared, Ok(PreparedSource::HashMismatch)));
    assert!(tmp.pcm_files().is_empty());
}

#[test]
fn returns_the_load_error_for_a_missing_file() {
    let tmp = TempDir::new("source-load");
    let path = tmp.path().join("none.wav");

    let (prepared, _) = prepare(&tmp, &path, None, 0, None);

    assert!(matches!(
        prepared,
        Err(LoadError::NotFound { path: found }) if found == path
    ));
}

/// `at` の通知でキャンセルする受け手を付けて用意し、そこに届いたことと、キャンセルで終わったことを確かめて、
/// 段階ごとの割合を返す。
fn fractions_when_cancelled_at(bytes: &[u8], at: fn(Stage, f64) -> bool) -> Vec<f64> {
    let tmp = TempDir::new("source-load");
    let path = tmp.write("a.wav", bytes);
    let reached = Arc::new(AtomicBool::new(false));
    let observer = Arc::new(CancelAt {
        at,
        reached: Arc::clone(&reached),
    });

    let (prepared, fractions) = prepare(&tmp, &path, None, 0, Some(observer));

    assert!(matches!(prepared, Ok(PreparedSource::Cancelled)));
    assert!(reached.load(Ordering::SeqCst));
    fractions
}

#[test]
fn is_cancelled_at_the_start_of_the_peaks_stage() {
    // 短い音源の波形ピークは、始めの 0.0 と終わりの 1.0 だけを通知する
    let fractions = fractions_when_cancelled_at(&l1_wav(), |stage, fraction| {
        stage == Stage::Peaks && fraction == 0.0
    });

    assert_eq!(fractions, vec![1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn is_cancelled_during_the_peaks_stage() {
    // 131072 フレームの音源の波形ピークは、半分で 1 回通知する
    let fractions = fractions_when_cancelled_at(&long_wav(), |stage, fraction| {
        stage == Stage::Peaks && fraction > 0.0 && fraction < 1.0
    });

    assert_eq!(fractions, vec![1.0, 1.0, 0.5, 0.0, 0.0, 0.0]);
}

#[test]
fn advances_the_stages_from_the_first_stage() {
    // (段階の番号の始まり, 終わった後の段階ごとの割合)
    let cases: [(usize, [f64; 6]); 2] = [
        (0, [1.0, 1.0, 1.0, 0.0, 0.0, 0.0]),
        (3, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
    ];
    for (first_stage, expected) in cases {
        let tmp = TempDir::new("source-load");
        let path = tmp.write("a.wav", &l1_wav());

        let (_, fractions) = prepare(&tmp, &path, None, first_stage, None);

        assert_eq!(fractions, expected.to_vec(), "始まり {first_stage}");
    }
}
