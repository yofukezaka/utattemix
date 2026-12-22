//! カラオケのテンポの解析のテスト。

mod common;

use common::RecordingProgress;
use vox_analysis::{OnsetEnvelope, onset_envelope};
use vox_testkit::{AccompanimentSpec, accompaniment, silence, sine};

fn envelope(pcm: &[f32], sample_rate: u32) -> OnsetEnvelope {
    let result = onset_envelope(pcm, sample_rate, &RecordingProgress::new());
    assert!(result.is_some(), "キャンセルしていないので、結果を返す");
    result.expect("キャンセルしていないので、結果を返す")
}

/// `onsets` (秒) から 0.3 秒の 1000 Hz のサイン波がある、5 秒の音。 立ち上がりと終わりは急。
fn bursts(sample_rate: u32, onsets: &[f64]) -> Vec<f32> {
    let rate = f64::from(sample_rate);
    let mut pcm = silence((5.0 * rate) as usize);
    let tone = sine(sample_rate, 1000.0, 0.5, (0.3 * rate) as usize);
    for onset in onsets {
        let start = (onset * rate).round() as usize;
        pcm[start..start + tone.len()].copy_from_slice(&tone);
    }
    pcm
}

/// `around` 秒の前後 0.15 秒で値が最大のフレームの時刻 (秒)。
fn peak_time(envelope: &OnsetEnvelope, around: f64) -> f64 {
    let peak = (0..envelope.values().len())
        .filter(|&i| (envelope.time_of(i).0 - around).abs() <= 0.15)
        .max_by(|&a, &b| envelope.values()[a].total_cmp(&envelope.values()[b]));
    assert!(peak.is_some(), "{around} 秒の近くにフレームがない");
    envelope.time_of(peak.expect("フレームがある")).0
}

const ONSETS: [f64; 3] = [1.0, 2.0, 3.5];

#[test]
fn a_frame_is_every_four_milliseconds_from_the_corrected_start() {
    let envelope = envelope(&vec![0.0; 24_000], 12_000);
    assert_eq!(envelope.values().len(), 500);
    assert_eq!(OnsetEnvelope::FRAME_SECONDS, 0.004);
    assert!((envelope.time_of(0).0 - 0.008).abs() < 1e-12);
    assert!((envelope.time_of(250).0 - 1.008).abs() < 1e-12);
}

#[test]
fn peaks_are_within_five_milliseconds_of_the_onsets() {
    for sample_rate in [48_000, 44_100] {
        let envelope = envelope(&bursts(sample_rate, &ONSETS), sample_rate);
        for onset in ONSETS {
            let time = peak_time(&envelope, onset);
            println!(
                "{sample_rate} Hz, 立ち上がり {onset} 秒: 山 {time} 秒 (差 {} ms)",
                (time - onset) * 1000.0
            );
            assert!(
                (time - onset).abs() <= 0.005,
                "{sample_rate} Hz の {onset} 秒の立ち上がりの山が {time} 秒"
            );
        }
    }
}

/// 打楽器と和音の伴奏の 10 秒 (12 kHz)。 終わりの 1 秒は無音。
fn band() -> Vec<f32> {
    let mut spec = AccompanimentSpec::new(12_000, 10.0, 120.0);
    spec.mute = Some((9.0, 10.0));
    accompaniment(&spec).pcm
}

fn assert_close(actual: &[f64], expected: &[f64]) {
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert!((a - e).abs() <= 1e-6, "フレーム {i}: {a} != {e}");
    }
}

#[test]
fn the_volume_of_the_sound_does_not_change_the_envelope() {
    let pcm = band();
    let quiet: Vec<f32> = pcm.iter().map(|x| x * 2.0_f32.powi(-12)).collect();
    let loud = envelope(&pcm, 12_000);
    let soft = envelope(&quiet, 12_000);
    assert_eq!(loud.values().len(), 2500);
    assert_eq!(soft.values().len(), 2500);
    assert!(
        loud.values().iter().any(|&value| value > 1.0),
        "伴奏の鳴り始めがある"
    );
    assert_close(soft.values(), loud.values());
}

#[test]
fn a_long_silence_after_the_sound_does_not_change_the_envelope_of_the_sound() {
    let pcm = band();
    let mut padded = pcm.clone();
    padded.extend(silence(60 * 12_000));
    let original = envelope(&pcm, 12_000);
    let extended = envelope(&padded, 12_000);
    assert_eq!(original.values().len(), 2500);
    assert_eq!(extended.values().len(), 17_500);
    assert_close(&extended.values()[..2500], original.values());
}

#[test]
fn a_long_silence_after_a_sound_with_an_offset_does_not_change_the_envelope_of_the_sound() {
    let pcm: Vec<f32> = band().iter().map(|x| x + 0.1).collect();
    let mut padded = pcm.clone();
    padded.extend(silence(60 * 12_000));
    let original = envelope(&pcm, 12_000);
    let extended = envelope(&padded, 12_000);
    assert_eq!(original.values().len(), 2500);
    assert_eq!(extended.values().len(), 17_500);
    assert!(original.values().iter().any(|&value| value > 1.0));
    // 境目の前後 0.3 秒 (75 フレーム) は、移動平均の範囲が違うので比べない
    assert_close(&extended.values()[..2425], &original.values()[..2425]);
}

#[test]
fn non_finite_samples_are_the_same_as_zeros() {
    let mut zeroed = bursts(48_000, &ONSETS);
    let mut broken = zeroed.clone();
    for (index, value) in [
        (1000, f32::NAN),
        (48_100, f32::INFINITY),
        (96_200, f32::NEG_INFINITY),
    ] {
        broken[index] = value;
        zeroed[index] = 0.0;
    }
    let expected = envelope(&zeroed, 48_000);
    let actual = envelope(&broken, 48_000);
    assert!(expected.values().iter().any(|&value| value > 1.0));
    assert_eq!(actual, expected);
}

#[test]
fn a_direct_current_offset_does_not_move_the_peaks() {
    let pcm = bursts(48_000, &ONSETS);
    let shifted: Vec<f32> = pcm.iter().map(|x| x + 0.1).collect();
    let plain = envelope(&pcm, 48_000);
    let offset = envelope(&shifted, 48_000);
    for onset in ONSETS {
        let (a, b) = (peak_time(&plain, onset), peak_time(&offset, onset));
        assert!((a - b).abs() <= 0.004 + 1e-9, "{onset}: {a} と {b}");
    }
}

#[test]
fn empty_and_silent_sounds_have_a_zero_envelope() {
    assert!(envelope(&[], 48_000).values().is_empty());
    let silent = envelope(&silence(48_000), 48_000);
    assert_eq!(silent.values().len(), 250);
    assert!(silent.values().iter().all(|&value| value == 0.0));
}

#[test]
fn the_result_does_not_depend_on_the_number_of_threads() {
    // 1024 フレームの区切りをまたぐ長さ (10 秒 = 2500 フレーム)
    let pcm = band();
    let run = |threads| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドプールを作る");
        pool.install(|| envelope(&pcm, 12_000))
    };
    let single = run(1);
    assert!(single.values().iter().any(|&value| value > 1.0));
    assert_eq!(run(4), single);
}

#[test]
fn progress_increases_from_zero_to_one() {
    let progress = RecordingProgress::new();
    let result = onset_envelope(&vec![0.0; 480_000], 48_000, &progress);
    assert!(result.is_some());
    let reports = progress.reports();
    assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
    assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
    assert!(
        reports.windows(2).all(|pair| pair[0] <= pair[1]),
        "{reports:?}"
    );
    assert!(
        reports.iter().any(|&value| value > 0.0 && value < 0.4375),
        "変換の途中の報告がある: {reports:?}"
    );
    assert!(
        reports.iter().any(|&value| value > 0.4375 && value < 1.0),
        "曲線の途中の報告がある: {reports:?}"
    );
}

#[test]
fn a_cancelled_analysis_returns_none() {
    let pcm = vec![0.0; 480_000];
    for progress in [
        RecordingProgress::cancelled_from_start(),
        // 変換の段の途中
        RecordingProgress::cancel_at_fraction(0.1),
        // 曲線の段の途中
        RecordingProgress::cancel_at_fraction(0.5),
    ] {
        assert!(onset_envelope(&pcm, 48_000, &progress).is_none());
    }
}

#[test]
fn the_sample_rate_limits_are_accepted() {
    assert_eq!(envelope(&vec![0.0; 8000], 8000).values().len(), 250);
    assert_eq!(envelope(&vec![0.0; 384_000], 384_000).values().len(), 250);
}

#[test]
#[should_panic(expected = "sample_rate")]
fn a_sample_rate_below_the_limit_panics() {
    let _ = onset_envelope(&[0.0; 10], 7999, &RecordingProgress::new());
}

#[test]
#[should_panic(expected = "sample_rate")]
fn a_sample_rate_above_the_limit_panics() {
    let _ = onset_envelope(&[0.0; 10], 384_001, &RecordingProgress::new());
}
