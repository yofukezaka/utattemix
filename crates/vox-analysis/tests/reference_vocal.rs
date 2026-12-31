//! f227 のお手本の解析の入口 `analyze_reference_vocal` (T1〜T4、T8、T9)。 音はすべて合成する。
//!
//! テストの名前の頭は、検証項目の番号。 番号のないテストは、結果の型の契約を確かめる。

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{
    RecordingProgress, ScriptedEstimator, assert_output_invariants, gate, seconds, sequence_a,
    synth,
};
use vox_analysis::{
    AnalyzedNote, F0Estimator, F0Frame, METHOD_VERSION, Pyin, REFERENCE_METHOD_VERSION,
    ReferenceDetails, ReferenceSettings, VocalAnalysisOutput, analyze_reference_vocal,
    analyze_reference_vocal_with, analyze_vocal,
};
use vox_model::Cents;
use vox_testkit::{noise, note_sequence, voice};

const SAMPLE_RATE: u32 = 48000;
/// 48000 Hz の pYIN のホップ (`sample_rate / 200`)。
const HOP: usize = 240;

fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
    assert_eq!(left.len(), right.len());
    left.iter().zip(right).flat_map(|(&l, &r)| [l, r]).collect()
}

fn sum(a: &[f32], b: &[f32]) -> Vec<f32> {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

/// 一定の高さと振幅の音。
fn held(frames: usize, cents: f64, amplitude: f64) -> Vec<f32> {
    voice(SAMPLE_RATE, frames, 8, |_| cents, |_| amplitude)
}

fn details(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    estimator: &dyn F0Estimator,
    settings: &ReferenceSettings,
) -> ReferenceDetails {
    let result = analyze_reference_vocal_with(
        samples,
        channels,
        sample_rate,
        estimator,
        settings,
        &RecordingProgress::new(),
    );
    assert!(result.is_some(), "キャンセルされない解析は結果を返す");
    result.expect("キャンセルされない解析は結果を返す")
}

fn pyin_details(samples: &[f32], channels: u16, sample_rate: u32) -> ReferenceDetails {
    details(
        samples,
        channels,
        sample_rate,
        &Pyin::new(),
        &ReferenceSettings::default(),
    )
}

fn reference(samples: &[f32], channels: u16, sample_rate: u32) -> VocalAnalysisOutput {
    let result = analyze_reference_vocal(
        samples,
        channels,
        sample_rate,
        &Pyin::new(),
        &RecordingProgress::new(),
    );
    assert!(result.is_some(), "キャンセルされない解析は結果を返す");
    result.expect("キャンセルされない解析は結果を返す")
}

/// 音符の長さ (元音源のフレーム) の合計。
fn total_len<'a>(notes: impl IntoIterator<Item = &'a AnalyzedNote>) -> u64 {
    notes
        .into_iter()
        .map(|note| note.src.end.0 - note.src.start.0)
        .sum()
}

fn is_near(note: &AnalyzedNote, cents: f64) -> bool {
    (note.center.0 - cents).abs() <= 30.0
}

// ----- T1 -----

#[test]
fn t1_a_mono_voice_equals_the_vocal_analysis() {
    let (pcm, _) = sequence_a();

    let actual = pyin_details(&pcm, 1, SAMPLE_RATE).output;
    let expected = analyze_vocal(&pcm, SAMPLE_RATE, &Pyin::new(), &RecordingProgress::new())
        .expect("キャンセルしていない");

    assert_eq!(actual.frames.f0(), expected.frames.f0());
    assert_eq!(actual.frames.drift(), expected.frames.drift());
    assert_eq!(
        actual.frames.voiced_probability(),
        expected.frames.voiced_probability()
    );
    assert_eq!(actual.frames.loudness_db(), expected.frames.loudness_db());
    assert_eq!(actual.frames.class(), expected.frames.class());
    assert_eq!(actual.notes, expected.notes);
    assert_eq!(actual.notes.len(), 3);
    assert_eq!(METHOD_VERSION, 1);
    assert_eq!(REFERENCE_METHOD_VERSION, 1_000_001);
    assert_eq!(expected.frames.method_version(), 1);
    assert_eq!(actual.frames.method_version(), 1_000_001);
}

#[test]
fn t1_thread_count_does_not_change_the_result() {
    let (pcm, _) = sequence_a();
    let input = interleave(
        &sum(&pcm, &noise(2, 0.02, pcm.len())),
        &sum(&pcm, &noise(3, 0.02, pcm.len())),
    );
    let with_threads = |threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| reference(&input, 2, SAMPLE_RATE))
    };

    let single = with_threads(1);
    let many = with_threads(4);

    assert!(!single.notes.is_empty());
    assert_eq!(single, many);
}

// ----- T2 -----

/// 中央に 6900 の歌、左だけに 7250、右だけに 7600 のコーラス。
fn centered_voice_with_chorus(frames: usize) -> Vec<f32> {
    let center = held(frames, 6900.0, 0.2);
    interleave(
        &sum(&center, &held(frames, 7250.0, 0.3)),
        &sum(&center, &held(frames, 7600.0, 0.3)),
    )
}

/// 音符の時間の 9 割以上が 6900 ± 30 セントの音符で、音符が 1 秒以上ある。
fn center_voice_is_in_the_notes(notes: &[AnalyzedNote]) -> bool {
    let total = total_len(notes);
    let at_center = total_len(notes.iter().filter(|note| is_near(note, 6900.0)));
    total >= u64::from(SAMPLE_RATE) && at_center * 10 >= total * 9
}

#[test]
fn t2_the_center_voice_becomes_the_notes() {
    let input = centered_voice_with_chorus(96000);
    let original = input.clone();

    let focused = pyin_details(&input, 2, SAMPLE_RATE);
    let unfocused = details(
        &input,
        2,
        SAMPLE_RATE,
        &Pyin::new(),
        &ReferenceSettings {
            max_drop_db: -1000.0,
        },
    );

    assert!(focused.center.applied, "{:?}", focused.center);
    assert!(
        center_voice_is_in_the_notes(&focused.output.notes),
        "{:?}",
        focused.output.notes
    );
    // 「弱」をかけなければ、この条件は成り立たない音である。
    assert!(!unfocused.center.applied, "{:?}", unfocused.center);
    assert!(
        !center_voice_is_in_the_notes(&unfocused.output.notes),
        "{:?}",
        unfocused.output.notes
    );
    assert_eq!(input, original);
    assert_output_invariants(&focused.output, 96000);
}

// ----- T3 -----

#[test]
fn t3_a_one_sided_voice_still_has_notes() {
    let (pcm, _) = sequence_a();
    let input = interleave(&pcm, &vec![0.0; pcm.len()]);

    let result = pyin_details(&input, 2, SAMPLE_RATE);

    assert!(!result.center.applied, "{:?}", result.center);
    assert_eq!(result.output.notes.len(), 3);
    assert_output_invariants(&result.output, pcm.len());
}

// ----- T4 -----

/// `sequence_a` と同じ音符を、サンプルレート `sample_rate` で作る。
fn sequence_a_at(sample_rate: u32) -> Vec<f32> {
    note_sequence(
        sample_rate,
        1.80,
        &[
            synth(0.10, 0.50, 6900.0),
            synth(0.60, 1.00, 7200.0),
            synth(1.10, 1.60, 6700.0),
        ],
    )
}

#[test]
fn t4_times_do_not_shift() {
    for rate in [48000, 44100] {
        // 無音が完全な 0 の音 (書き出しで無音に切った声) と、微かな雑音 (録音の無音) を足した音。 完全な 0 の
        // 区間に「弱」の漏れが残ると、音符の始まりがモノラルより早くなる。
        let clean = sequence_a_at(rate);
        let noisy = sum(&clean, &noise(4, 1e-4, clean.len()));
        for (name, pcm) in [("完全な無音", clean), ("雑音つき", noisy)] {
            let quieter: Vec<f32> = pcm.iter().map(|sample| sample * 0.6).collect();
            let mono = reference(&pcm, 1, rate);
            for (balance, right) in [("左右同じ", &pcm), ("右が 0.6 倍", &quieter)] {
                let label = format!("{rate} Hz、{name}、{balance}");

                let stereo = pyin_details(&interleave(&pcm, right), 2, rate);

                assert!(stereo.center.applied, "{label}: {:?}", stereo.center);
                let output = stereo.output;
                assert_eq!(output.frames.len(), mono.frames.len(), "{label}");
                assert_eq!(mono.notes.len(), 3, "{label}");
                assert_eq!(output.notes.len(), 3, "{label}");
                let hop = u64::from(mono.frames.hop());
                for (actual, expected) in output.notes.iter().zip(&mono.notes) {
                    let (start, end) = (actual.src.start.0, actual.src.end.0);
                    assert!(
                        start.abs_diff(expected.src.start.0) <= hop
                            && end.abs_diff(expected.src.end.0) <= hop,
                        "{label}: {:?} と {:?}",
                        actual.src,
                        expected.src
                    );
                }
            }
        }
    }
}

#[test]
fn t4_the_lowest_and_highest_rates_work() {
    for rate in [8000, 384_000] {
        let frames = (rate / 2) as usize;
        let pcm = voice(rate, frames, 8, |_| 6900.0, |_| 0.3);

        let result = pyin_details(&interleave(&pcm, &pcm), 2, rate);

        assert!(result.center.applied, "{rate} Hz: {:?}", result.center);
        assert_eq!(result.output.notes.len(), 1, "{rate} Hz");
        assert_output_invariants(&result.output, frames);
    }
}

#[test]
fn t4_short_silent_and_broken_inputs_do_not_fail() {
    // 0、1、100 フレームと、チャンネル数で割り切れない端数。
    for (samples, channels) in [
        (0, 1),
        (1, 1),
        (100, 1),
        (0, 2),
        (1, 2),
        (2, 2),
        (200, 2),
        (201, 2),
        (300, 3),
    ] {
        let output = reference(&vec![0.1; samples], channels, SAMPLE_RATE);
        assert!(output.notes.is_empty(), "{samples} / {channels}");
        assert_output_invariants(&output, samples / usize::from(channels));
    }
    for channels in [1, 2] {
        let output = reference(&vec![0.0; 48000], channels, SAMPLE_RATE);
        assert!(output.notes.is_empty(), "無音 {channels} ch");
    }
    let (pcm, _) = sequence_a();
    let mut input = interleave(&pcm, &pcm);
    input[20000] = f32::NAN;
    input[20003] = f32::INFINITY;
    input[60000] = f32::NEG_INFINITY;
    let output = reference(&input, 2, SAMPLE_RATE);
    assert_eq!(output.notes.len(), 3);
    assert_output_invariants(&output, pcm.len());
}

#[test]
fn t4_a_rate_out_of_range_panics_before_the_preprocessing() {
    let input = vec![0.0_f32; 2000];
    for rate in [0, 7999, 384_001] {
        let progress = RecordingProgress::new();

        let result = catch_unwind(AssertUnwindSafe(|| {
            analyze_reference_vocal(&input, 2, rate, &Pyin::new(), &progress)
        }));

        let message = result
            .err()
            .and_then(|payload| payload.downcast_ref::<&str>().copied());
        assert_eq!(
            message,
            Some("sample_rate は 8000 Hz 以上 384000 Hz 以下にしてください"),
            "{rate} Hz"
        );
        assert!(progress.reports().is_empty(), "{rate} Hz");
    }
}

// ----- 音符の範囲 -----

/// 同じ高さの 0.3 秒の音を 5 回、接して歌う。 2 音目からは、頭の 40 ms を 20 dB 下げて、5 ms で立ち上げ直す。
fn reattacked_notes() -> Vec<f32> {
    let amplitude = |t: f64| {
        let dip = (1..5).fold(1.0, |gain, k| {
            let since = t - (0.1 + 0.3 * f64::from(k));
            if (0.0..0.040).contains(&since) {
                0.1
            } else if (0.040..0.045).contains(&since) {
                0.1 + 0.9 * (since - 0.040) / 0.005
            } else {
                gain
            }
        });
        0.3 * gate(t, 0.1, 1.6) * dip
    };
    voice(SAMPLE_RATE, 81600, 8, |_| 6900.0, |i| amplitude(seconds(i)))
}

/// 有声 40、無声 2、有声 (外れた高さ) 2、無声 2、有声 40 のフレームを返す推定器。
fn gapped_estimator() -> ScriptedEstimator {
    let frames = (0..86)
        .map(|frame| match frame {
            40 | 41 | 44 | 45 => F0Frame {
                f0: None,
                voiced_probability: 0.1,
            },
            42 | 43 => F0Frame {
                f0: Some(Cents(7500.0)),
                voiced_probability: 0.5,
            },
            _ => F0Frame {
                f0: Some(Cents(6900.0)),
                voiced_probability: 0.9,
            },
        })
        .collect();
    ScriptedEstimator {
        hop: HOP as u64,
        frames,
    }
}

/// 音符はまとめないので、音符の範囲に有声でないフレームは入らない (`analyze_vocal` と同じ契約)。
#[test]
fn every_frame_in_a_note_is_voiced() {
    let (pyin, gapped) = (Pyin::new(), gapped_estimator());
    let cases: [(&str, Vec<f32>, &dyn F0Estimator, usize); 2] = [
        ("接する同じ高さ", reattacked_notes(), &pyin, 5),
        ("短い無声の隙間", held(86 * HOP, 6900.0, 0.3), &gapped, 2),
    ];
    for (name, pcm, estimator, count) in cases {
        // モノラルでは、「弱」の後の音は入力と同じ。
        let vocal = analyze_vocal(&pcm, SAMPLE_RATE, estimator, &RecordingProgress::new())
            .expect("キャンセルしていない");

        let result = details(
            &pcm,
            1,
            SAMPLE_RATE,
            estimator,
            &ReferenceSettings::default(),
        );

        assert_eq!(vocal.notes.len(), count, "{name}");
        assert_eq!(result.output.notes.len(), count, "{name}");
        assert_output_invariants(&result.output, pcm.len());
    }
}

// ----- T8 -----

#[test]
fn t8_a_centered_chorus_becomes_notes() {
    let mut input = centered_voice_with_chorus(48000);
    let chorus = held(48000, 7200.0, 1.0);
    let side = held(48000, 7700.0, 1.0);
    let scaled = |signal: &[f32], gain: f32| -> Vec<f32> {
        signal.iter().map(|sample| sample * gain).collect()
    };
    input.extend(interleave(
        &sum(&scaled(&chorus, 0.3), &scaled(&side, 0.05)),
        &sum(&scaled(&chorus, 0.2), &scaled(&side, 0.1)),
    ));

    let result = pyin_details(&input, 2, SAMPLE_RATE);

    assert!(result.center.applied, "{:?}", result.center);
    // 後半の 1 秒のうち、7200 ± 30 の音符が 0.9 秒以上ある。
    let in_second_half: u64 = result
        .output
        .notes
        .iter()
        .filter(|note| is_near(note, 7200.0))
        .map(|note| note.src.end.0.saturating_sub(note.src.start.0.max(48000)))
        .sum();
    assert!(in_second_half >= 43200, "{:?}", result.output.notes);
    assert_output_invariants(&result.output, 96000);
}

// ----- T9 -----

fn stereo_sequence_a() -> Vec<f32> {
    let (pcm, _) = sequence_a();
    interleave(&pcm, &pcm)
}

#[test]
fn t9_progress_reaches_the_end_without_decreasing() {
    let progress = RecordingProgress::new();

    let result = analyze_reference_vocal(
        &stereo_sequence_a(),
        2,
        SAMPLE_RATE,
        &Pyin::new(),
        &progress,
    );

    assert!(result.is_some());
    let reports = progress.reports();
    assert_eq!(reports.first(), Some(&0.0));
    assert_eq!(reports.last(), Some(&1.0));
    assert!(
        reports.windows(2).all(|pair| pair[0] <= pair[1]),
        "{reports:?}"
    );
    assert!(reports.contains(&0.10), "{reports:?}");
    // 解析は 0.10 から 1.00 なので、その中の F0 の推定の終わり (0.80) と音符の分割の終わり (0.95) は、
    // 0.82 と 0.955 になる。
    for expected in [0.82, 0.955] {
        assert!(
            reports
                .iter()
                .any(|report| (report - expected).abs() < 1e-9),
            "{expected}: {reports:?}"
        );
    }
}

/// `progress` でキャンセルしたら結果がないことを確かめて、そこまでの報告を返す。
fn cancelled_reports(samples: &[f32], channels: u16, progress: RecordingProgress) -> Vec<f64> {
    let result = analyze_reference_vocal(samples, channels, SAMPLE_RATE, &Pyin::new(), &progress);
    assert!(result.is_none(), "{:?}", progress.reports());
    progress.reports()
}

#[test]
fn t9_cancel_stops_in_every_stage() {
    let (mono, _) = sequence_a();
    for (samples, channels) in [(mono, 1), (stereo_sequence_a(), 2)] {
        let cancel = |fraction| {
            cancelled_reports(
                &samples,
                channels,
                RecordingProgress::cancel_at_fraction(fraction),
            )
        };

        let from_start = cancelled_reports(
            &samples,
            channels,
            RecordingProgress::cancelled_from_start(),
        );
        assert_eq!(from_start, [0.0], "{channels} ch");
        // 前処理の後は、解析を始めずに止まる。
        for fraction in [0.05, 0.10] {
            let reports = cancel(fraction);
            assert_eq!(reports.last(), Some(&0.10), "{channels} ch: {reports:?}");
            assert_eq!(
                reports.iter().filter(|report| **report == 0.10).count(),
                1,
                "{channels} ch: {reports:?}"
            );
        }
        let analyzing = cancel(0.5);
        assert!(
            analyzing
                .last()
                .is_some_and(|&last| (0.5..1.0).contains(&last)),
            "{channels} ch: {analyzing:?}"
        );
    }
}

#[test]
fn t9_cancel_stops_inside_the_preprocessing() {
    // 8000 Hz の区切りは 32768 フレーム。 32 区切りを超えるので、前処理の途中で 2 回目の確認がある。
    let frames = 32 * 32768 + 1;
    let pcm = voice(8000, frames, 4, |_| 6900.0, |_| 0.3);
    let progress = RecordingProgress::cancel_at_fraction(0.05);

    let result = analyze_reference_vocal(&interleave(&pcm, &pcm), 2, 8000, &Pyin::new(), &progress);

    assert!(result.is_none());
    let reports = progress.reports();
    assert!(
        reports
            .last()
            .is_some_and(|&last| (0.05..0.10).contains(&last)),
        "{reports:?}"
    );
}
