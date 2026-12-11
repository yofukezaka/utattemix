//! f028 の `analyze_vocal` の骨組み: フレームの音量と区別 (N5)、キャンセルと進捗とスレッドの数 (N11)、
//! 音符が 0 個になる入力 (N15 の一部)。 音符の分割そのものは `vocal_segmentation.rs` が確かめる。

mod common;

use common::{RecordingProgress, ScriptedEstimator, assert_output_invariants};
use vox_analysis::{
    F0Estimator, F0Frame, METHOD_VERSION, Pyin, VocalAnalysisOutput, analyze_vocal,
};
use vox_model::{Cents, FrameClass};
use vox_testkit::{SynthNote, noise, note_sequence, silence, voice};

const SAMPLE_RATE: u32 = 48000;
/// 48000 Hz の pYIN のホップ (`sample_rate / 200`)。
const HOP: usize = 240;

fn analyze(pcm: &[f32], sample_rate: u32, estimator: &dyn F0Estimator) -> VocalAnalysisOutput {
    let result = analyze_vocal(pcm, sample_rate, estimator, &RecordingProgress::new());
    assert!(result.is_some(), "キャンセルされない解析は結果を返す");
    result.expect("キャンセルされない解析は結果を返す")
}

fn pyin_analyze(pcm: &[f32]) -> VocalAnalysisOutput {
    analyze(pcm, SAMPLE_RATE, &Pyin::new())
}

/// 精度の列 (a): {0.10-0.50 s 6900}、{0.60-1.00 s 7200}、{1.10-1.60 s 6700}、全体 1.80 s。
fn sequence_a() -> Vec<f32> {
    note_sequence(
        SAMPLE_RATE,
        1.80,
        &[
            SynthNote {
                start: 0.10,
                end: 0.50,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.60,
                end: 1.00,
                cents: 7200.0,
            },
            SynthNote {
                start: 1.10,
                end: 1.60,
                cents: 6700.0,
            },
        ],
    )
}

/// 元音源時刻 `i × HOP` が `from` 秒以上 `to` 秒以下のフレームの番号。
fn frames_between(from: f64, to: f64, len: usize) -> Vec<usize> {
    (0..len)
        .filter(|i| {
            let time = (i * HOP) as f64 / f64::from(SAMPLE_RATE);
            from <= time && time <= to
        })
        .collect()
}

/// 決まった F0 の推定器の値が、フレームの値にそのまま入る。 区別は F0 の有無と音量で決まる。
#[test]
fn scripted_f0_is_passed_through_to_the_frames() {
    // 10 フレーム。 フレーム 0 と 9 だけ有声。 F0 と有声確率は literal。
    let mut frames = vec![
        F0Frame {
            f0: None,
            voiced_probability: 0.25
        };
        10
    ];
    frames[0] = F0Frame {
        f0: Some(Cents(6900.0)),
        voiced_probability: 0.75,
    };
    frames[9] = F0Frame {
        f0: Some(Cents(7000.5)),
        voiced_probability: 1.0,
    };
    let estimator = ScriptedEstimator { hop: 10, frames };
    // PCM は 100 サンプルで、最初の 30 サンプルが振幅 0.5 の直流、残りは 0。
    // フレーム i の窓は [10 i - 20, 10 i + 20)。 0.5 のサンプルが窓に入る数で音量が決まる。
    let mut pcm = vec![0.0_f32; 100];
    pcm[..30].fill(0.5);
    let output = analyze(&pcm, SAMPLE_RATE, &estimator);
    let frames = &output.frames;
    assert_eq!(frames.sample_rate(), SAMPLE_RATE);
    assert_eq!(frames.hop(), 10);
    assert_eq!(frames.method_version(), METHOD_VERSION);
    assert_eq!(METHOD_VERSION, 1);
    assert_eq!(frames.len(), 10);
    let mut want_f0 = vec![None; 10];
    want_f0[0] = Some(Cents(6900.0));
    want_f0[9] = Some(Cents(7000.5));
    assert_eq!(frames.f0(), want_f0.as_slice());
    let mut want_probability = vec![0.25_f32; 10];
    want_probability[0] = 0.75;
    want_probability[9] = 1.0;
    assert_eq!(frames.voiced_probability(), want_probability.as_slice());
    assert!(frames.drift().iter().all(|drift| drift.is_none()));
    // 窓の中の 0.5 のサンプルの数: フレーム 1: 30、2: 30、3: 20、4: 10、5 以降: 0。
    // 音量は 10 log10(0.25 × 数 / 40) で、10 のとき -12.04 dBFS (無声)、0 のとき -120 dBFS (無音)。
    use FrameClass::{Silence, Unvoiced, Voiced};
    assert_eq!(
        frames.class(),
        &[
            Voiced, Unvoiced, Unvoiced, Unvoiced, Unvoiced, Silence, Silence, Silence, Silence,
            Voiced
        ]
    );
    assert!((frames.loudness_db()[4] + 12.0412).abs() < 1e-3);
    assert_eq!(frames.loudness_db()[5], -120.0);
    assert!(
        output.notes.is_empty(),
        "有声のフレームは隣り合わないので音符にならない"
    );
    assert_output_invariants(&output, pcm.len());
}

#[test]
fn n5_frames_are_voiced_unvoiced_and_silence() {
    let mut pcm = voice(SAMPLE_RATE, 24000, 8, |_| 6900.0, |_| 0.3);
    pcm.extend(noise(3, 0.05, 24000));
    pcm.extend(noise(4, 1e-5, 24000));
    let output = pyin_analyze(&pcm);
    let frames = &output.frames;
    assert_eq!(frames.len(), pcm.len().div_ceil(HOP));
    // 区間の端から 20 ms を除くフレームで確かめる。
    let regions = [
        (0.02, 0.48, FrameClass::Voiced),
        (0.52, 0.98, FrameClass::Unvoiced),
        (1.02, 1.48, FrameClass::Silence),
    ];
    for (from, to, class) in regions {
        let selected = frames_between(from, to, frames.len());
        assert!(selected.len() > 80, "{from}-{to} s のフレームがある");
        for i in selected {
            assert_eq!(frames.class()[i], class, "フレーム {i} ({from}-{to} s)");
        }
    }
    // 区別は F0 と整合し、音量は区間に応じた大きさ。
    let loud = frames.loudness_db()[frames_between(0.25, 0.25, frames.len())[0]];
    let noisy = frames.loudness_db()[frames_between(0.75, 0.75, frames.len())[0]];
    let quiet = frames.loudness_db()[frames_between(1.25, 1.25, frames.len())[0]];
    assert!((loud + 11.6).abs() < 1.0, "有声の音量 {loud}");
    assert!((noisy + 30.8).abs() < 1.5, "雑音の音量 {noisy}");
    assert!((quiet + 104.8).abs() < 1.5, "無音の音量 {quiet}");
}

#[test]
fn n5_noise_just_above_and_below_minus_50_dbfs() {
    // 一様な雑音の RMS は振幅 / √3。 -49 dBFS は振幅 0.0061455、-51 dBFS は振幅 0.0048816。
    for (amplitude, class, expected_db) in [
        (0.0061455, FrameClass::Unvoiced, -49.0),
        (0.0048816, FrameClass::Silence, -51.0),
    ] {
        let pcm = noise(11, amplitude, SAMPLE_RATE as usize);
        let output = pyin_analyze(&pcm);
        let frames = &output.frames;
        // 窓がすべて PCM の中に入るフレーム。
        let interior: Vec<usize> = (2..frames.len())
            .filter(|i| i * HOP + 2 * HOP <= pcm.len())
            .collect();
        assert!(interior.len() > 150);
        for i in interior {
            let loudness = frames.loudness_db()[i];
            assert!(
                (loudness - expected_db).abs() < 0.5,
                "フレーム {i} の音量 {loudness} (期待 {expected_db})"
            );
            assert_eq!(frames.class()[i], class, "フレーム {i}");
        }
    }
}

#[test]
fn n5_digital_silence_is_finite_and_silence() {
    // 全サンプルが 0。
    let zeros = silence(SAMPLE_RATE as usize);
    let output = pyin_analyze(&zeros);
    assert_eq!(output.frames.len(), zeros.len().div_ceil(HOP));
    assert!(output.frames.len() > 150);
    assert!(output.frames.loudness_db().iter().all(|db| *db == -120.0));
    assert!(
        output
            .frames
            .class()
            .iter()
            .all(|class| *class == FrameClass::Silence)
    );

    // 頭と末尾が 0.3 s のデジタル無音で、間 (0.3-0.8 s) が有声の信号。
    let mut padded = silence(14400);
    padded.extend(voice(SAMPLE_RATE, 24000, 8, |_| 6900.0, |_| 0.3));
    padded.extend(silence(14400));
    let output = pyin_analyze(&padded);
    let frames = &output.frames;
    for (from, to) in [(0.0, 0.28), (0.82, 1.10)] {
        let selected = frames_between(from, to, frames.len());
        assert!(selected.len() > 50, "{from}-{to} s のフレームがある");
        for i in selected {
            assert_eq!(frames.loudness_db()[i], -120.0, "フレーム {i} の音量");
            assert_eq!(frames.class()[i], FrameClass::Silence, "フレーム {i}");
        }
    }
    assert!(frames.loudness_db().iter().all(|db| db.is_finite()));
    let middle = frames_between(0.35, 0.75, frames.len());
    assert!(
        middle
            .iter()
            .all(|i| frames.class()[*i] == FrameClass::Voiced)
    );
}

#[test]
fn non_finite_samples_do_not_break_the_analysis() {
    let estimator = ScriptedEstimator {
        hop: 10,
        frames: vec![
            F0Frame {
                f0: None,
                voiced_probability: 0.0
            };
            4
        ],
    };
    let mut pcm = vec![0.0_f32; 40];
    pcm[5] = f32::NAN;
    pcm[6] = f32::INFINITY;
    pcm[7] = f32::NEG_INFINITY;
    let output = analyze(&pcm, SAMPLE_RATE, &estimator);
    assert_eq!(output.frames.len(), 4);
    assert!(output.frames.loudness_db().iter().all(|db| *db == -120.0));
    assert!(
        output
            .frames
            .class()
            .iter()
            .all(|class| *class == FrameClass::Silence)
    );
}

#[test]
fn empty_pcm_gives_empty_output() {
    let output = pyin_analyze(&[]);
    assert!(output.frames.is_empty());
    assert!(output.notes.is_empty());
    assert_eq!(output.frames.hop(), 240);
    assert_eq!(output.frames.sample_rate(), SAMPLE_RATE);
    assert_output_invariants(&output, 0);
}

#[test]
fn sample_rate_out_of_range_panics() {
    for sample_rate in [7999_u32, 384_001] {
        let estimator = ScriptedEstimator {
            hop: 10,
            frames: Vec::new(),
        };
        let result = std::panic::catch_unwind(|| {
            analyze_vocal(
                &[0.0; 10],
                sample_rate,
                &estimator,
                &RecordingProgress::new(),
            )
        });
        assert!(result.is_err(), "{sample_rate} Hz は panic する");
        let payload = result.unwrap_err();
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .expect("panic のメッセージは文字列");
        assert!(message.contains("sample_rate"), "message = {message}");
    }
    for sample_rate in [8000_u32, 384_000] {
        let estimator = ScriptedEstimator {
            hop: 10,
            frames: Vec::new(),
        };
        let result = analyze_vocal(
            &[0.0; 10],
            sample_rate,
            &estimator,
            &RecordingProgress::new(),
        );
        assert!(result.is_some(), "{sample_rate} Hz は受け付ける");
    }
}

#[test]
fn n11_cancel_before_start_returns_none() {
    let estimator = ScriptedEstimator {
        hop: 10,
        frames: vec![
            F0Frame {
                f0: Some(Cents(6900.0)),
                voiced_probability: 1.0
            };
            4
        ],
    };
    let progress = RecordingProgress::cancelled_from_start();
    let result = analyze_vocal(&[0.1; 40], SAMPLE_RATE, &estimator, &progress);
    assert_eq!(result, None);
}

#[test]
fn n11_cancel_during_f0_returns_none() {
    // pYIN は 256 フレームごとに、区間の前でキャンセルを確かめる。 1 区間目の後 (推定の進捗の約半分、
    // 全体の 0.49 付近) の報告で 0.3 を超えるので、2 区間目の前で止まる。
    let pcm = sequence_a();
    let progress = RecordingProgress::cancel_at_fraction(0.3);
    let result = analyze_vocal(&pcm, SAMPLE_RATE, &Pyin::new(), &progress);
    assert_eq!(result, None);
    let reports = progress.reports();
    assert!(
        reports.iter().all(|fraction| *fraction < 0.8),
        "F0 推定の中で止まる: {reports:?}"
    );
}

#[test]
fn n11_cancel_after_f0_returns_none() {
    let estimator = ScriptedEstimator {
        hop: 10,
        frames: vec![
            F0Frame {
                f0: Some(Cents(6900.0)),
                voiced_probability: 1.0
            };
            4
        ],
    };
    // F0 推定の終わり (全体の 0.8) の報告の後に取り消す。
    let progress = RecordingProgress::cancel_at_fraction(0.8);
    let result = analyze_vocal(&[0.1; 40], SAMPLE_RATE, &estimator, &progress);
    assert_eq!(result, None);
    let reports = progress.reports();
    assert_eq!(
        reports.last(),
        Some(&0.8),
        "0.8 より先に進まない: {reports:?}"
    );
}

fn assert_progress_is_monotonic_from_0_to_1(reports: &[f64]) {
    assert!(reports.len() >= 3, "報告が少ない: {reports:?}");
    assert_eq!(reports[0], 0.0, "最初は 0.0: {reports:?}");
    assert_eq!(reports[reports.len() - 1], 1.0, "最後は 1.0: {reports:?}");
    for pair in reports.windows(2) {
        assert!(pair[0] <= pair[1], "報告が減った: {reports:?}");
    }
    assert!(
        reports
            .iter()
            .all(|fraction| (0.0..=1.0).contains(fraction)),
        "範囲外の報告: {reports:?}"
    );
    assert!(
        reports[..reports.len() - 1]
            .iter()
            .all(|fraction| *fraction < 1.0),
        "1.0 は最後にだけ報告する: {reports:?}"
    );
}

#[test]
fn n11_progress_starts_at_0_ends_at_1_and_never_decreases() {
    // 決まった F0 の推定器 (推定器自身が 0.0 と 1.0 を報告する)。
    let estimator = ScriptedEstimator {
        hop: 10,
        frames: vec![
            F0Frame {
                f0: None,
                voiced_probability: 0.0
            };
            400
        ],
    };
    let progress = RecordingProgress::new();
    let result = analyze_vocal(&[0.0; 4000], SAMPLE_RATE, &estimator, &progress);
    assert!(result.is_some());
    assert_progress_is_monotonic_from_0_to_1(&progress.reports());

    // pYIN (複数の区間で進捗を報告する)。
    let pcm = sequence_a();
    let progress = RecordingProgress::new();
    let result = analyze_vocal(&pcm, SAMPLE_RATE, &Pyin::new(), &progress);
    assert!(result.is_some());
    let reports = progress.reports();
    assert_progress_is_monotonic_from_0_to_1(&reports);
    assert!(
        reports
            .iter()
            .any(|fraction| 0.0 < *fraction && *fraction < 0.8),
        "F0 推定の途中の報告がある: {reports:?}"
    );
}

#[test]
fn n11_results_are_bit_identical_across_thread_counts() {
    let inputs = [sequence_a(), noise(9, 0.3, 24000)];
    for (index, pcm) in inputs.iter().enumerate() {
        let run = |threads: usize| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .expect("スレッドプールを作れる");
            pool.install(|| pyin_analyze(pcm))
        };
        let single = run(1);
        let multi = run(4);
        assert!(!single.frames.is_empty(), "入力 {index}");
        if index == 0 {
            assert!(
                single.frames.class().contains(&FrameClass::Voiced),
                "入力 {index} に有声のフレームがある"
            );
        }
        assert!(single == multi, "入力 {index}: スレッドの数で結果が変わる");
    }
}

#[test]
fn n15_digital_silence_and_white_noise_give_no_notes() {
    let inputs = [silence(SAMPLE_RATE as usize), noise(5, 0.3, 48000)];
    for (index, pcm) in inputs.iter().enumerate() {
        let output = pyin_analyze(pcm);
        assert_eq!(output.frames.len(), pcm.len().div_ceil(HOP), "入力 {index}");
        assert!(output.notes.is_empty(), "入力 {index}");
        assert_output_invariants(&output, pcm.len());
    }
}
