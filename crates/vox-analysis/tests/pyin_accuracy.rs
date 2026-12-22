//! F1〜F5、F7、F8: pYIN (`Pyin`) の精度、値の範囲の契約、キャンセルと進捗、スレッドの数によらない結果。
//! G1 (f108): pYIN の F0 の時刻のずれ (lag。 推定(t) = 真値(t − lag)。 正なら推定が遅れている)。
//!
//! F1〜F8 の規則で判定の対象にするフレームは、信号 (有声と無音をつないだ信号では区間) の始まりから
//! 50 ms 後以降、終わりの 50 ms 前以前の元音源時刻 `i × hop` を持つものだけ。 割合は
//! `条件を満たす数 / 判定対象の数`。 G1 の判定の対象は、元音源時刻が 0.2 秒以上 1.2 秒以下
//! (揺れの 5 周期ぶん) のフレーム。

use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use vox_analysis::{AnalysisProgress, F0Estimator, F0Frame, F0Track, Pyin};
use vox_model::{Cents, FrameCount};

/// 進捗を無視し、キャンセルしない進捗。
struct Quiet;

impl AnalysisProgress for Quiet {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

fn estimate(pcm: &[f32], sample_rate: u32) -> F0Track {
    Pyin::new()
        .estimate(pcm, sample_rate, &Quiet)
        .expect("キャンセルされない推定は結果を返す")
}

/// 一定の音高 `frequency` (Hz) の正解 (セント)。
fn cents_of(frequency: f64) -> f64 {
    6900.0 + 1200.0 * (frequency / 440.0).log2()
}

/// 値の範囲の契約 (F5): F0 は有声のフレームだけが持ち有限、有声確率は 0.0 以上 1.0 以下で NaN でない。
fn assert_invariants(track: &F0Track, name: &str) {
    for (i, frame) in track.frames().iter().enumerate() {
        if let Some(f0) = frame.f0 {
            assert!(
                f0.0.is_finite(),
                "{name}: frame {i} の f0 が有限でない: {f0:?}"
            );
        }
        assert_eq!(frame.is_voiced(), frame.f0.is_some(), "{name}: frame {i}");
        let p = frame.voiced_probability;
        assert!(
            !p.is_nan() && (0.0..=1.0).contains(&p),
            "{name}: frame {i} の有声確率が範囲外: {p}"
        );
    }
}

/// 元音源時刻 `i × hop` が `from..=to` に入るフレームのうち、`ok` を満たすものの割合。
fn fraction(track: &F0Track, from: usize, to: usize, ok: impl Fn(usize, &F0Frame) -> bool) -> f64 {
    let hop = track.hop().0 as usize;
    let mut judged = 0_usize;
    let mut passed = 0_usize;
    for (i, frame) in track.frames().iter().enumerate() {
        let time = i * hop;
        if time >= from && time <= to {
            judged += 1;
            if ok(i, frame) {
                passed += 1;
            }
        }
    }
    assert!(judged > 0, "判定対象のフレームがない");
    passed as f64 / judged as f64
}

/// 信号全体 (長さ `len`) で、始まりと終わりの 50 ms を除いた割合。
fn fraction_of_whole(
    track: &F0Track,
    sample_rate: u32,
    len: usize,
    ok: impl Fn(usize, &F0Frame) -> bool,
) -> f64 {
    let margin = (sample_rate / 20) as usize;
    fraction(track, margin, len - margin, ok)
}

/// 有声で、誤差が `tolerance` セント以下か。
fn within(frame: &F0Frame, truth: f64, tolerance: f64) -> bool {
    frame.f0.is_some_and(|f0| (f0.0 - truth).abs() <= tolerance)
}

/// F1: 一定の音高 (正弦波と倍音を持つ音) で、有声かつ誤差 10 セント以下の割合。
fn steady_ratio(track: &F0Track, sample_rate: u32, len: usize, frequency: f64) -> f64 {
    assert_invariants(track, "steady");
    let truth = cents_of(frequency);
    fraction_of_whole(track, sample_rate, len, |_, frame| {
        within(frame, truth, 10.0)
    })
}

#[test]
fn steady_tones_meet_target() {
    for frequency in [58.0, 110.0, 220.0, 440.0, 880.0, 1700.0] {
        let sine = vox_testkit::sine(44100, frequency, 0.5, 44100);
        let ratio = steady_ratio(&estimate(&sine, 44100), 44100, sine.len(), frequency);
        println!("F1 sine {frequency} Hz: {ratio}");
        assert!(ratio >= 0.95, "sine {frequency} Hz: {ratio}");

        let harmonic = vox_testkit::harmonic(44100, frequency, 5, 0.5, 44100);
        let ratio = steady_ratio(
            &estimate(&harmonic, 44100),
            44100,
            harmonic.len(),
            frequency,
        );
        println!("F1 harmonic {frequency} Hz: {ratio}");
        assert!(ratio >= 0.95, "harmonic {frequency} Hz: {ratio}");
    }
}

#[test]
fn glide_meets_target() {
    let pcm = vox_testkit::glide(44100, 220.0, 440.0, 0.5, 44100);
    let track = estimate(&pcm, 44100);
    assert_invariants(&track, "glide");
    let hop = track.hop().0 as usize;
    let ratio = fraction_of_whole(&track, 44100, pcm.len(), |i, frame| {
        within(
            frame,
            vox_testkit::glide_cents(220.0, 440.0, 44100, i * hop),
            20.0,
        )
    });
    println!("F2 glide: {ratio}");
    assert!(ratio >= 0.95, "glide: {ratio}");
}

#[test]
fn vibrato_meets_target() {
    let pcm = vox_testkit::vibrato(44100, 440.0, 50.0, 5.5, 0.5, 88200);
    let track = estimate(&pcm, 44100);
    assert_invariants(&track, "vibrato");
    let hop = track.hop().0 as usize;
    let ratio = fraction_of_whole(&track, 44100, pcm.len(), |i, frame| {
        within(
            frame,
            vox_testkit::vibrato_cents(44100, 440.0, 50.0, 5.5, i * hop),
            20.0,
        )
    });
    println!("F3 vibrato: {ratio}");
    assert!(ratio >= 0.95, "vibrato: {ratio}");
}

#[test]
fn white_noise_and_silence_are_unvoiced() {
    for (name, pcm) in [
        ("noise", vox_testkit::noise(1, 0.5, 44100)),
        ("silence", vox_testkit::silence(44100)),
    ] {
        let track = estimate(&pcm, 44100);
        assert_invariants(&track, name);
        let ratio = fraction_of_whole(&track, 44100, pcm.len(), |_, frame| !frame.is_voiced());
        println!("F4 {name}: unvoiced {ratio}");
        assert!(ratio >= 0.95, "{name}: {ratio}");
    }

    // 正弦波 22050 + 無音 22050 + 正弦波 22050 サンプル。 区間ごとに、始まりと終わりの 50 ms を除く
    let mut pcm = vox_testkit::sine(44100, 440.0, 0.5, 22050);
    pcm.extend(vox_testkit::silence(22050));
    pcm.extend(vox_testkit::sine(44100, 440.0, 0.5, 22050));
    let track = estimate(&pcm, 44100);
    assert_invariants(&track, "sine-silence-sine");
    let margin = 2205;
    let first = fraction(&track, margin, 22050 - margin, |_, f| f.is_voiced());
    let middle = fraction(&track, 22050 + margin, 44100 - margin, |_, f| {
        !f.is_voiced()
    });
    let last = fraction(&track, 44100 + margin, 66150 - margin, |_, f| f.is_voiced());
    println!("F4 join: voiced {first}, unvoiced {middle}, voiced {last}");
    assert!(first >= 0.95, "1 つ目の正弦波が有声: {first}");
    assert!(middle >= 0.95, "無音が無声: {middle}");
    assert!(last >= 0.95, "2 つ目の正弦波が有声: {last}");
}

#[test]
fn invariants_hold_for_zero_and_padded_input() {
    let zeros = vec![0.0_f32; 44100];
    let mut padded = vox_testkit::silence(4410);
    padded.extend(vox_testkit::sine(44100, 440.0, 0.5, 44100));
    padded.extend(vox_testkit::silence(4410));
    // (名前, PCM, フレームの数)。 フレームの数は `ceil(サンプル数 / 220)`
    // (44100 / 220 = 200.45 → 201、52920 / 220 = 240.5 → 241、88200 / 220 = 400.9 → 401)
    let inputs: Vec<(&str, Vec<f32>, usize)> = vec![
        ("zeros", zeros, 201),
        ("padded", padded, 241),
        ("sine", vox_testkit::sine(44100, 440.0, 0.5, 44100), 201),
        (
            "harmonic",
            vox_testkit::harmonic(44100, 220.0, 5, 0.5, 44100),
            201,
        ),
        (
            "glide",
            vox_testkit::glide(44100, 220.0, 440.0, 0.5, 44100),
            201,
        ),
        (
            "vibrato",
            vox_testkit::vibrato(44100, 440.0, 50.0, 5.5, 0.5, 88200),
            401,
        ),
        ("noise", vox_testkit::noise(1, 0.5, 44100), 201),
        ("silence", vox_testkit::silence(44100), 201),
    ];
    for (name, pcm, frame_count) in &inputs {
        let track = estimate(pcm, 44100);
        assert_eq!(track.hop(), FrameCount(220), "{name}");
        assert_eq!(track.len(), *frame_count, "{name}");
        assert_invariants(&track, name);
    }
    // 全サンプルが 0 なら、どのフレームも有声でない
    let track = estimate(&inputs[0].1, 44100);
    assert!(track.frames().iter().all(|f| !f.is_voiced()));
}

/// 進捗の報告を記録し、`cancel_from` 回目以降の `is_cancelled` が `true` を返す進捗。
struct Recording {
    reports: RefCell<Vec<f64>>,
    calls: Cell<usize>,
    cancel_from: Option<usize>,
}

impl Recording {
    fn new(cancel_from: Option<usize>) -> Recording {
        Recording {
            reports: RefCell::new(Vec::new()),
            calls: Cell::new(0),
            cancel_from,
        }
    }
}

impl AnalysisProgress for Recording {
    fn report(&self, fraction: f64) {
        self.reports.borrow_mut().push(fraction);
    }

    fn is_cancelled(&self) -> bool {
        self.calls.set(self.calls.get() + 1);
        self.cancel_from.is_some_and(|n| self.calls.get() >= n)
    }
}

#[test]
fn progress_is_monotonic_and_cancel_returns_none() {
    // 3 秒 (132300 サンプル) は 602 フレーム (132300 / 220 = 601.4 を切り上げ) = 256 フレームの区間が 3 つ
    let pcm = vox_testkit::sine(44100, 440.0, 0.5, 132300);

    // キャンセルしない: 結果が返り、進捗は 0.0 から 1.0 まで減らない
    let progress = Recording::new(None);
    let track = Pyin::new().estimate(&pcm, 44100, &progress);
    let track = track.expect("キャンセルされなければ結果を返す");
    assert_eq!(track.len(), 602);
    let reports = progress.reports.borrow().clone();
    assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
    assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
    for pair in reports.windows(2) {
        assert!(pair[0] <= pair[1], "進捗が減った: {pair:?}");
    }
    assert!(
        reports.iter().all(|r| (0.0..=1.0).contains(r)),
        "{reports:?}"
    );
    assert!(reports.len() >= 5, "区間ごとに報告する: {reports:?}");
    let total_checks = progress.calls.get();
    assert!(total_checks >= 3, "区間の前ごとに確かめる: {total_checks}");

    // 3 回目の確認からキャンセル: None
    let progress = Recording::new(Some(3));
    assert!(Pyin::new().estimate(&pcm, 44100, &progress).is_none());

    // 最初からキャンセル: None
    let progress = Recording::new(Some(1));
    assert!(Pyin::new().estimate(&pcm, 44100, &progress).is_none());

    // 何回目の確認でキャンセルしても (最後の確認も) None。 その後に同じ入力を推定しても、結果は変わらない
    for n in 1..=total_checks {
        let progress = Recording::new(Some(n));
        assert!(
            Pyin::new().estimate(&pcm, 44100, &progress).is_none(),
            "{n} 回目からキャンセル"
        );
    }
    let again = Pyin::new()
        .estimate(&pcm, 44100, &Recording::new(None))
        .expect("キャンセルしなければ結果を返す");
    assert_eq!(again, track);
}

#[test]
fn empty_input_reports_start_and_end_and_returns_no_frames() {
    let progress = Recording::new(None);
    let track = Pyin::new()
        .estimate(&[], 44100, &progress)
        .expect("空の PCM は 0 フレームの結果を返す");
    assert_eq!(track.len(), 0);
    assert_eq!(track.hop(), FrameCount(220));
    assert_eq!(*progress.reports.borrow(), vec![0.0, 1.0]);
}

#[test]
fn sample_rate_out_of_range_panics() {
    for sample_rate in [7999_u32, 384_001] {
        let result =
            std::panic::catch_unwind(|| Pyin::new().estimate(&[0.0; 100], sample_rate, &Quiet));
        assert!(result.is_err(), "{sample_rate} Hz は panic する");
        let payload = result.unwrap_err();
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .expect("panic のメッセージは文字列");
        assert!(message.contains("sample_rate"), "message = {message}");
    }
}

#[test]
fn thread_count_does_not_change_result() {
    let pcm = vox_testkit::vibrato(44100, 440.0, 50.0, 5.5, 0.5, 88200);
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドプールを作れる");
        pool.install(|| estimate(&pcm, 44100))
    };
    let single = run(1);
    let multi = run(4);
    assert!(!single.is_empty());
    assert_eq!(single.len(), multi.len());
    assert_eq!(single.hop(), multi.hop());
    let voiced = single.frames().iter().filter(|f| f.is_voiced()).count();
    assert!(voiced > single.len() / 2, "有声のフレームがある: {voiced}");
    for (i, (a, b)) in single.frames().iter().zip(multi.frames()).enumerate() {
        assert_eq!(
            a.f0.map(|c| c.0.to_bits()),
            b.f0.map(|c| c.0.to_bits()),
            "frame {i} の f0"
        );
        assert_eq!(
            a.voiced_probability.to_bits(),
            b.voiced_probability.to_bits(),
            "frame {i} の有声確率"
        );
    }
}

#[test]
fn sample_rate_extremes_meet_f1_target() {
    for (sample_rate, frequency, hop) in [
        (8000_u32, 440.0, 40_u64),
        (8000, 1000.0, 40),
        (44100, 440.0, 220),
        (48000, 440.0, 240),
        (384_000, 440.0, 1920),
    ] {
        let pcm = vox_testkit::sine(sample_rate, frequency, 0.5, sample_rate as usize);
        let track = estimate(&pcm, sample_rate);
        assert_eq!(track.hop(), FrameCount(hop), "{sample_rate} Hz");
        let ratio = steady_ratio(&track, sample_rate, pcm.len(), frequency);
        println!("F8 {sample_rate} Hz {frequency} Hz: {ratio}");
        assert!(ratio >= 0.95, "{sample_rate} Hz {frequency} Hz: {ratio}");
    }
}

/// G1 の合成音の音高 (セント)。 中心 `frequency` (Hz)、5 Hz・±50 セントのビブラート。 `time` は秒。
fn lag_truth_cents(frequency: f64, time: f64) -> f64 {
    cents_of(frequency) + 50.0 * (2.0 * PI * 5.0 * time).sin()
}

/// 推定 `track` の、正解 `truth` (秒 → セント) に対する lag (ms)。
///
/// lag を −12.0〜+12.0 ms で 0.05 ms 刻みに動かし、`推定(t) − 真値(t − lag)` の 2 乗の和が最小になる値を返す。
/// 判定のフレームは時刻 0.2 秒以上 1.2 秒以下で、すべて有声であること。
fn measured_lag_ms(track: &F0Track, sample_rate: u32, truth: impl Fn(f64) -> f64) -> f64 {
    let hop = track.hop().0 as usize;
    let judged: Vec<(f64, f64)> = track
        .frames()
        .iter()
        .enumerate()
        .map(|(i, frame)| ((i * hop) as f64 / f64::from(sample_rate), frame))
        .filter(|(time, _)| (0.2..=1.2).contains(time))
        .map(|(time, frame)| {
            let Some(cents) = frame.f0 else {
                panic!("{time} 秒のフレームが有声でない");
            };
            (time, cents.0)
        })
        .collect();
    assert!(!judged.is_empty(), "判定対象のフレームがない");
    let squared_error = |lag_ms: f64| {
        judged
            .iter()
            .map(|&(time, cents)| (cents - truth(time - lag_ms / 1000.0)).powi(2))
            .sum::<f64>()
    };
    (-240..=240)
        .map(|step| f64::from(step) * 0.05)
        .map(|lag_ms| (lag_ms, squared_error(lag_ms)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(lag_ms, _)| lag_ms)
        .expect("lag の候補がある")
}

/// G1: `frequencies` (Hz) を中心とするビブラートの合成音で、44100 Hz と 48000 Hz の lag の大きさが 2.5 ms 以内。
/// 範囲を外れた (サンプルレート, 音高, lag) をすべて集めてから示す。
fn assert_vibrato_lags(frequencies: &[f64]) {
    let mut outside = Vec::new();
    for sample_rate in [44100_u32, 48000] {
        // 1.4 秒
        let frames = sample_rate as usize * 7 / 5;
        for &frequency in frequencies {
            let pcm = vox_testkit::voice(
                sample_rate,
                frames,
                8,
                |i| lag_truth_cents(frequency, i as f64 / f64::from(sample_rate)),
                |_| 0.3,
            );
            let track = estimate(&pcm, sample_rate);
            let lag = measured_lag_ms(&track, sample_rate, |time| lag_truth_cents(frequency, time));
            println!("G1 {sample_rate} Hz {frequency} Hz: {lag}");
            if lag.abs() > 2.5 {
                outside.push((sample_rate, frequency, lag));
            }
        }
    }
    assert!(outside.is_empty(), "{outside:?}");
}

#[test]
fn the_lag_meter_recovers_a_known_lag() {
    // 48000 Hz、ホップ 240、281 フレーム (0〜1.4 秒) の F0 の列を、ずれを決めて作る
    for lag_ms in [-6.0, 0.0, 2.5, 6.45] {
        let frames = (0..281)
            .map(|i| {
                let time = f64::from(i) * 0.005;
                F0Frame {
                    f0: Some(Cents(lag_truth_cents(220.0, time - lag_ms / 1000.0))),
                    voiced_probability: 1.0,
                }
            })
            .collect();
        let track = F0Track::new(FrameCount(240), frames);
        let measured = measured_lag_ms(&track, 48000, |time| lag_truth_cents(220.0, time));
        assert!(
            (measured - lag_ms).abs() <= 0.05,
            "lag {lag_ms} ms を {measured} ms と測った"
        );
    }
}

#[test]
fn vibrato_lag_is_within_2_5_ms() {
    assert_vibrato_lags(&[
        57.0, 70.0, 82.4, 90.0, 104.0, 115.0, 130.0, 220.0, 440.0, 880.0, 1700.0,
    ]);
}
