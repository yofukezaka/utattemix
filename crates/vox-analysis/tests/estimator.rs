//! F6: `F0Estimator` をトレイトとして受け取る口で、実装した推定器の値が返る。

use std::cell::Cell;
use vox_analysis::{AnalysisProgress, F0Estimator, F0Frame, F0Track, Pyin};
use vox_model::{Cents, FrameCount};

struct FixedEstimator;

impl F0Estimator for FixedEstimator {
    fn estimate(
        &self,
        _pcm: &[f32],
        _sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track> {
        progress.report(1.0);
        Some(F0Track::new(
            FrameCount(100),
            vec![
                F0Frame {
                    f0: Some(Cents(6900.0)),
                    voiced_probability: 0.75,
                },
                F0Frame {
                    f0: None,
                    voiced_probability: 0.25,
                },
            ],
        ))
    }
}

struct RecordingProgress {
    last: Cell<f64>,
}

impl AnalysisProgress for RecordingProgress {
    fn report(&self, fraction: f64) {
        self.last.set(fraction);
    }

    fn is_cancelled(&self) -> bool {
        false
    }
}

fn run(estimator: &dyn F0Estimator, pcm: &[f32]) -> Option<F0Track> {
    let progress = RecordingProgress {
        last: Cell::new(0.0),
    };
    let track = estimator.estimate(pcm, 44100, &progress);
    assert_eq!(progress.last.get(), 1.0, "進捗が報告される");
    track
}

#[test]
fn trait_object_returns_the_estimators_values() {
    let track = run(&FixedEstimator, &[0.0; 10]).expect("推定器は結果を返す");
    assert_eq!(track.hop(), FrameCount(100));
    assert_eq!(track.len(), 2);
    assert!(!track.is_empty());
    let frames = track.frames();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].f0, Some(Cents(6900.0)));
    assert_eq!(frames[0].voiced_probability, 0.75);
    assert!(frames[0].is_voiced());
    assert_eq!(frames[1].f0, None);
    assert_eq!(frames[1].voiced_probability, 0.25);
    assert!(!frames[1].is_voiced());
}

#[test]
fn empty_track_is_empty() {
    let track = F0Track::new(FrameCount(1), Vec::new());
    assert_eq!(track.hop(), FrameCount(1));
    assert_eq!(track.len(), 0);
    assert!(track.is_empty());
    assert!(track.frames().is_empty());
}

#[test]
fn zero_hop_panics() {
    // `#[should_panic]` は、panic しなかったときの失敗がアサーションによらないため、
    // `catch_unwind` で panic したことと、メッセージが hop に触れることを `assert!` で確かめる。
    let result = std::panic::catch_unwind(|| F0Track::new(FrameCount(0), Vec::new()));
    let payload = result.expect_err("hop が 0 なら panic する");
    let message = payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .expect("panic のメッセージは文字列");
    assert!(message.contains("hop"), "message = {message}");
}

#[test]
fn run_accepts_pyin_through_the_trait() {
    let pcm = vox_testkit::sine(44100, 440.0, 0.5, 44100);
    let track = run(&Pyin::new(), &pcm).expect("Pyin は結果を返す");
    assert_eq!(track.hop(), FrameCount(220));
    // 44100 / 220 = 200.45 を切り上げて 201
    assert_eq!(track.len(), 201);
}
