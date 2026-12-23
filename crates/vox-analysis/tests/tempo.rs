//! カラオケのテンポの解析のテスト。

mod common;

use std::cell::Cell;

use common::RecordingProgress;
use vox_analysis::{AnalysisProgress, OnsetEnvelope, TempoAnalysis, analyze_tempo, onset_envelope};
use vox_model::TempoSection;
use vox_testkit::{AccompanimentSpec, HatDivision, TempoSpan, accompaniment, noise, silence, sine};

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
    for sample_rate in [8000, 44_100, 48_000, 384_000] {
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

// テンポの判定 (analyze_tempo)

fn analyze(pcm: &[f32], sample_rate: u32) -> TempoAnalysis {
    let result = analyze_tempo(pcm, sample_rate, &RecordingProgress::new());
    assert!(result.is_some(), "キャンセルしていないので、結果を返す");
    result.expect("キャンセルしていないので、結果を返す")
}

/// 判定できた結果の、ただ 1 つの区切り。
fn section(pcm: &[f32], sample_rate: u32) -> TempoSection {
    let result = analyze(pcm, sample_rate);
    assert!(
        matches!(result, TempoAnalysis::Detected(_)),
        "判定できる: {result:?}"
    );
    let TempoAnalysis::Detected(sections) = result else {
        unreachable!("直前で確かめた");
    };
    assert_eq!(sections.as_slice().len(), 1, "区切りは 1 つ");
    let section = sections.as_slice()[0];
    assert_eq!(section.start, None);
    assert!(section.on_detected_beats);
    section
}

/// `times` のそれぞれと、格子 `origin + k × interval` の最も近い点との差の最大 (秒)。
fn grid_error(times: &[f64], origin: f64, interval: f64) -> f64 {
    assert!(!times.is_empty(), "比べる時刻がある");
    times
        .iter()
        .map(|time| {
            let steps = ((time - origin) / interval).round();
            (time - origin - steps * interval).abs()
        })
        .fold(0.0, f64::max)
}

fn beat_error(section: &TempoSection, beats: &[f64]) -> f64 {
    grid_error(beats, section.bar_start.0, 60.0 / section.bpm)
}

fn bar_error(section: &TempoSection, bars: &[f64]) -> f64 {
    grid_error(bars, section.bar_start.0, 4.0 * 60.0 / section.bpm)
}

fn assert_bpm(section: &TempoSection, expected: f64, tolerance: f64) {
    assert!(
        (section.bpm - expected).abs() <= expected * tolerance,
        "BPM {} (正解 {expected})",
        section.bpm
    );
}

/// 一定のテンポの 12 kHz の伴奏で、BPM が 0.2% 以内、拍のずれが曲の終わりまで 20 ms 以内。
fn assert_steady_tempo(bpm: f64, seconds: f64) {
    let song = accompaniment(&AccompanimentSpec::new(12_000, seconds, bpm));
    let section = section(&song.pcm, 12_000);
    let error = beat_error(&section, &song.beats);
    let last = beat_error(&section, &song.beats[song.beats.len() - 1..]);
    println!(
        "{bpm} BPM, {seconds} 秒: 判定 {} BPM, 拍のずれの最大 {} ms (最後の拍 {} ms)",
        section.bpm,
        error * 1000.0,
        last * 1000.0
    );
    assert_bpm(&section, bpm, 0.002);
    assert!(error <= 0.020, "拍のずれ {} ms", error * 1000.0);
}

#[test]
fn a_tempo_of_120_bpm_is_detected_for_five_minutes() {
    assert_steady_tempo(120.0, 300.0);
}

#[test]
fn a_tempo_of_120_bpm_is_detected_for_ten_minutes() {
    assert_steady_tempo(120.0, 600.0);
}

#[test]
fn a_fast_tempo_of_196_bpm_is_detected_for_five_minutes() {
    assert_steady_tempo(196.0, 300.0);
}

#[test]
fn a_tempo_that_is_not_a_round_number_is_detected_for_five_minutes() {
    assert_steady_tempo(127.3, 300.0);
}

#[test]
fn a_tempo_of_101_bpm_is_detected_for_five_minutes() {
    assert_steady_tempo(101.0, 300.0);
}

/// 100 BPM 以下の一定のテンポの伴奏で、BPM が正しい速さかその 2 倍の 0.2% 以内になり、選んだ速さの
/// 格子が曲の終わりまで 20 ms 以内で合う。
///
/// 点数の式 (拍の速さとその 2 倍・4 倍の成分の和) は、8 分音符が鳴っている曲などで 2 倍の速さを選ぶ。
/// 100 BPM 以下は 2 倍も判定する範囲に入るためである (理由は
/// `docs/thoughts/2026-12-23-tempo-octave-error.md`)。 選んだ速さの半分の点数が 8 割以上なら半分に直すが、
/// 8 割に届かない曲では 2 倍が残る。 残る 2 倍は、ユーザーが「半分にする」で直す。
fn assert_slow_tempo(bpm: f64) {
    let song = accompaniment(&AccompanimentSpec::new(12_000, 300.0, bpm));
    let section = section(&song.pcm, 12_000);
    let within = |expected: f64| (section.bpm - expected).abs() <= expected * 0.002;
    assert!(
        within(bpm) || within(2.0 * bpm),
        "BPM {} (正解 {bpm} か、その 2 倍)",
        section.bpm
    );
    // 2 倍なら、拍とその中間の時刻を合わせた列と比べる
    let beats = if within(bpm) {
        song.beats.clone()
    } else {
        let mut halves: Vec<f64> = song
            .beats
            .windows(2)
            .flat_map(|pair| [pair[0], (pair[0] + pair[1]) / 2.0])
            .collect();
        halves.extend(song.beats.last());
        halves
    };
    let error = beat_error(&section, &beats);
    let last = beat_error(&section, &beats[beats.len() - 1..]);
    println!(
        "{bpm} BPM, 300 秒: 判定 {} BPM, 拍のずれの最大 {} ms (最後の拍 {} ms)",
        section.bpm,
        error * 1000.0,
        last * 1000.0
    );
    assert!(error <= 0.020, "拍のずれ {} ms", error * 1000.0);
}

#[test]
fn a_slow_tempo_of_62_bpm_is_detected_at_its_speed_or_double() {
    assert_slow_tempo(62.0);
}

#[test]
fn a_slow_tempo_of_99_bpm_is_detected_at_its_speed_or_double() {
    assert_slow_tempo(99.0);
}

#[test]
fn a_slow_tempo_of_100_bpm_is_detected_at_its_speed_or_double() {
    assert_slow_tempo(100.0);
}

#[test]
fn beats_are_on_the_onsets_at_48_khz() {
    let song = accompaniment(&AccompanimentSpec::new(48_000, 60.0, 120.0));
    let section = section(&song.pcm, 48_000);
    let error = beat_error(&section, &song.beats);
    println!("48 kHz: 拍のずれの最大 {} ms", error * 1000.0);
    assert!(error <= 0.010, "拍のずれ {} ms", error * 1000.0);
}

/// 110 BPM の 60 秒で、小節の頭のずれが 20 ms 以内。
fn assert_bar_starts(first_bar: f64, lead_in: bool) {
    let mut spec = AccompanimentSpec::new(12_000, 60.0, 110.0);
    spec.first_bar = first_bar;
    spec.lead_in = lead_in;
    let song = accompaniment(&spec);
    let section = section(&song.pcm, 12_000);
    let error = bar_error(&section, &song.bars);
    println!(
        "first_bar {first_bar}, lead_in {lead_in}: bar_start {} 秒, 小節の頭のずれの最大 {} ms",
        section.bar_start.0,
        error * 1000.0
    );
    assert!(error <= 0.020, "小節の頭のずれ {} ms", error * 1000.0);
}

#[test]
fn the_bar_starts_of_a_song_from_the_beginning_are_found() {
    assert_bar_starts(0.0, false);
}

#[test]
fn the_bar_starts_of_a_song_after_silence_are_found() {
    assert_bar_starts(3.3, false);
}

#[test]
fn the_bar_starts_of_a_song_with_a_lead_in_are_found() {
    assert_bar_starts(1.75, true);
}

/// 30 秒の位置に最も近い拍の時刻。
fn beat_near_thirty_seconds(section: &TempoSection) -> f64 {
    let interval = 60.0 / section.bpm;
    let steps = ((30.0 - section.bar_start.0) / interval).round();
    section.bar_start.0 + steps * interval
}

#[test]
fn the_beats_do_not_depend_on_the_sample_rate() {
    let results: Vec<(u32, TempoSection)> = [44_100_u32, 48_000, 96_000]
        .into_iter()
        .map(|rate| {
            let song = accompaniment(&AccompanimentSpec::new(rate, 30.0, 110.0));
            (rate, section(&song.pcm, rate))
        })
        .collect();
    for (rate, section) in &results {
        println!(
            "{rate} Hz: {} BPM, bar_start {} 秒, 30 秒の拍 {} 秒",
            section.bpm,
            section.bar_start.0,
            beat_near_thirty_seconds(section)
        );
        assert_bpm(section, 110.0, 0.005);
    }
    for (rate_a, a) in &results {
        for (rate_b, b) in &results {
            assert!(
                (a.bar_start.0 - b.bar_start.0).abs() <= 0.002,
                "{rate_a} と {rate_b}: bar_start {} と {}",
                a.bar_start.0,
                b.bar_start.0
            );
            let (beat_a, beat_b) = (beat_near_thirty_seconds(a), beat_near_thirty_seconds(b));
            assert!(
                (beat_a - beat_b).abs() <= 0.002,
                "{rate_a} と {rate_b}: 30 秒の拍 {beat_a} と {beat_b}"
            );
        }
    }
}

#[test]
fn the_tempo_is_detected_at_the_sample_rate_limits() {
    for rate in [8000, 384_000] {
        let song = accompaniment(&AccompanimentSpec::new(rate, 12.0, 110.0));
        let section = section(&song.pcm, rate);
        println!("{rate} Hz: {} BPM", section.bpm);
        assert_bpm(&section, 110.0, 0.005);
    }
}

#[test]
fn the_volume_does_not_change_the_tempo() {
    let pcm = accompaniment(&AccompanimentSpec::new(48_000, 30.0, 110.0)).pcm;
    let peak = pcm.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    let quiet: Vec<f32> = pcm.iter().map(|x| x * 2.0_f32.powi(-12)).collect();
    let loud: Vec<f32> = pcm.iter().map(|x| x / peak).collect();
    assert_eq!(loud.iter().fold(0.0_f32, |m, x| m.max(x.abs())), 1.0);
    let (quiet, loud) = (section(&quiet, 48_000), section(&loud, 48_000));
    println!(
        "音量: BPM の差 {}, bar_start の差 {} 秒",
        (quiet.bpm - loud.bpm).abs(),
        (quiet.bar_start.0 - loud.bar_start.0).abs()
    );
    assert!(
        (quiet.bpm - loud.bpm).abs() <= 1e-6,
        "{} と {}",
        quiet.bpm,
        loud.bpm
    );
    assert!(
        (quiet.bar_start.0 - loud.bar_start.0).abs() <= 1e-6,
        "{} と {}",
        quiet.bar_start.0,
        loud.bar_start.0
    );
}

#[test]
fn silence_is_undetectable() {
    assert_eq!(
        analyze(&silence(30 * 12_000), 12_000),
        TempoAnalysis::Undetectable
    );
}

#[test]
fn noise_alone_is_undetectable() {
    for seed in [1, 2, 3] {
        assert_eq!(
            analyze(&noise(seed, 0.5, 30 * 12_000), 12_000),
            TempoAnalysis::Undetectable,
            "種 {seed}"
        );
    }
}

#[test]
fn a_steady_sine_is_undetectable() {
    for seconds in [10, 300] {
        assert_eq!(
            analyze(&sine(12_000, 440.0, 0.5, seconds * 12_000), 12_000),
            TempoAnalysis::Undetectable,
            "{seconds} 秒"
        );
    }
}

#[test]
fn an_empty_sound_is_undetectable() {
    assert_eq!(analyze(&[], 12_000), TempoAnalysis::Undetectable);
}

#[test]
fn a_sound_shorter_than_ten_seconds_is_undetectable() {
    let pcm = accompaniment(&AccompanimentSpec::new(12_000, 10.0, 120.0)).pcm;
    assert_eq!(pcm.len(), 120_000);
    assert!(matches!(analyze(&pcm, 12_000), TempoAnalysis::Detected(_)));
    assert_eq!(
        analyze(&pcm[..119_999], 12_000),
        TempoAnalysis::Undetectable
    );
}

#[test]
fn a_long_silence_at_the_end_does_not_change_the_tempo() {
    let mut pcm = accompaniment(&AccompanimentSpec::new(12_000, 60.0, 120.0)).pcm;
    pcm.extend(silence(60 * 12_000));
    let section = section(&pcm, 12_000);
    println!("終わりの無音: {} BPM", section.bpm);
    assert_bpm(&section, 120.0, 0.002);
}

#[test]
fn non_finite_samples_and_an_offset_do_not_change_the_tempo() {
    let mut pcm = accompaniment(&AccompanimentSpec::new(12_000, 60.0, 120.0)).pcm;
    for x in &mut pcm {
        *x += 0.1;
    }
    for (i, x) in pcm.iter_mut().enumerate().step_by(1000) {
        *x = if i % 2000 == 0 {
            f32::NAN
        } else {
            f32::INFINITY
        };
    }
    let section = section(&pcm, 12_000);
    println!("非有限値と直流: {} BPM", section.bpm);
    assert_bpm(&section, 120.0, 0.002);
}

#[test]
fn the_progress_of_the_tempo_analysis_increases_from_zero_to_one() {
    let pcm = accompaniment(&AccompanimentSpec::new(48_000, 30.0, 120.0)).pcm;
    for (input, rate) in [(&pcm[..], 48_000), (&[][..], 48_000)] {
        let progress = RecordingProgress::new();
        let result = analyze_tempo(input, rate, &progress);
        assert!(result.is_some());
        let reports = progress.reports();
        assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
        assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
        assert!(
            reports.windows(2).all(|pair| pair[0] <= pair[1]),
            "{reports:?}"
        );
    }
}

#[test]
fn a_cancelled_tempo_analysis_returns_none() {
    let pcm = accompaniment(&AccompanimentSpec::new(48_000, 30.0, 120.0)).pcm;
    for progress in [
        RecordingProgress::cancelled_from_start(),
        // 変換の段の途中
        RecordingProgress::cancel_at_fraction(0.1),
        // 曲線の段の途中
        RecordingProgress::cancel_at_fraction(0.5),
        // テンポの段の途中
        RecordingProgress::cancel_at_fraction(0.85),
    ] {
        assert!(analyze_tempo(&pcm, 48_000, &progress).is_none());
    }
    // 短すぎる音でも、始める前のキャンセルは結果を返さない
    let cancelled = RecordingProgress::cancelled_from_start();
    assert!(analyze_tempo(&[], 48_000, &cancelled).is_none());
}

/// 区切りを探す直前と、区切りを 1 度調べる前の確認を過ぎた後に、キャンセルを要求する進捗。
#[derive(Default)]
struct CancelDuringSections {
    beat_fitted: Cell<bool>,
    checks: Cell<u32>,
}

impl AnalysisProgress for CancelDuringSections {
    fn report(&self, fraction: f64) {
        // 0.9 は、曲全体に拍を当てはめた所
        if (0.9..1.0).contains(&fraction) {
            self.beat_fitted.set(true);
        }
    }

    fn is_cancelled(&self) -> bool {
        if !self.beat_fitted.get() {
            return false;
        }
        self.checks.set(self.checks.get() + 1);
        self.checks.get() > 2
    }
}

#[test]
fn a_tempo_analysis_cancelled_while_searching_the_sections_returns_none() {
    let pcm = accompaniment(&AccompanimentSpec::new(12_000, 30.0, 120.0)).pcm;
    let progress = CancelDuringSections::default();
    let found = analyze_tempo(&pcm, 12_000, &progress);
    assert!(progress.beat_fitted.get(), "区切りを探す所まで進んだ");
    assert!(found.is_none(), "{found:?}");
}

#[test]
fn the_tempo_does_not_depend_on_the_number_of_threads() {
    let steady = accompaniment(&AccompanimentSpec::new(48_000, 30.0, 120.0)).pcm;
    // 区切りが入る曲
    let changed = accompaniment(&changing(90.0, 120.0, &[(30.0, 126.0)])).pcm;
    for (pcm, rate, count) in [(&steady, 48_000, 1), (&changed, 12_000, 2)] {
        let run = |threads| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .expect("スレッドプールを作る");
            pool.install(|| analyze(pcm, rate))
        };
        let (single, multiple) = (run(1), run(4));
        assert_eq!(multiple, single);
        let bits = |result: &TempoAnalysis| match result {
            TempoAnalysis::Detected(sections) => sections
                .as_slice()
                .iter()
                .map(|section| {
                    (
                        section.start.map(|start| start.0.to_bits()),
                        section.bpm.to_bits(),
                        section.bar_start.0.to_bits(),
                    )
                })
                .collect(),
            TempoAnalysis::Undetectable => Vec::new(),
        };
        assert_eq!(bits(&single).len(), count, "{single:?}");
        assert_eq!(bits(&multiple), bits(&single));
    }
}

#[test]
#[should_panic(expected = "sample_rate")]
fn a_tempo_analysis_below_the_sample_rate_limit_panics() {
    let _ = analyze_tempo(&[0.0; 10], 7999, &RecordingProgress::new());
}

#[test]
#[should_panic(expected = "sample_rate")]
fn a_tempo_analysis_above_the_sample_rate_limit_panics() {
    let _ = analyze_tempo(&[0.0; 10], 384_001, &RecordingProgress::new());
}

// 自動の区切り (T5・T6)

/// 判定できた 12 kHz の伴奏の区切りの列。
fn sections(pcm: &[f32]) -> Vec<TempoSection> {
    let result = analyze(pcm, 12_000);
    assert!(
        matches!(result, TempoAnalysis::Detected(_)),
        "判定できる: {result:?}"
    );
    let TempoAnalysis::Detected(sections) = result else {
        unreachable!("直前で確かめた");
    };
    sections.as_slice().to_vec()
}

/// `bpm` で始まり、`changes` の (時刻, BPM) で速さが変わる 12 kHz の伴奏の指定。
fn changing(seconds: f64, bpm: f64, changes: &[(f64, f64)]) -> AccompanimentSpec {
    let mut spec = AccompanimentSpec::new(12_000, seconds, bpm);
    spec.tempo
        .extend(changes.iter().map(|&(at, bpm)| TempoSpan { at, bpm }));
    spec
}

/// 最初の区切りが `bpm` で、`changes` の (小節の頭の時刻, BPM) ごとに区切りが 1 つ入る。 BPM は 0.5%
/// 以内、始まりは変わる小節の頭から 1 小節 (後ろの速さ) 以内。
fn assert_split(spec: &AccompanimentSpec, bpm: f64, changes: &[(f64, f64)]) {
    let song = accompaniment(spec);
    let found = sections(&song.pcm);
    println!("{:?}: {found:?}", spec.tempo);
    assert_eq!(found.len(), changes.len() + 1, "{found:?}");
    assert_eq!(found[0].start, None);
    assert_bpm(&found[0], bpm, 0.005);
    assert!(found[0].on_detected_beats);
    for (section, &(at, bpm)) in found[1..].iter().zip(changes) {
        assert!(
            song.bars.iter().any(|bar| (bar - at).abs() < 1e-6),
            "{at} 秒は小節の頭"
        );
        assert_bpm(section, bpm, 0.005);
        let start = section.start.map(|start| start.0);
        assert!(
            start.is_some_and(|start| (start - at).abs() <= 4.0 * 60.0 / bpm + 1e-6),
            "始まり {start:?} (正解 {at})"
        );
        assert_eq!(section.start, Some(section.bar_start));
        assert!(section.on_detected_beats);
    }
}

/// 区切りが入らず、ただ 1 つの区切りになる。
fn assert_not_split(spec: &AccompanimentSpec) -> TempoSection {
    let song = accompaniment(spec);
    let found = sections(&song.pcm);
    println!("{:?}: {found:?}", spec.tempo);
    assert_eq!(found.len(), 1, "区切りは 1 つ: {found:?}");
    found[0]
}

#[test]
fn a_change_from_120_to_126_bpm_is_split() {
    assert_split(
        &changing(120.0, 120.0, &[(60.0, 126.0)]),
        120.0,
        &[(60.0, 126.0)],
    );
}

#[test]
fn a_change_from_120_to_105_bpm_is_split() {
    assert_split(
        &changing(120.0, 120.0, &[(60.0, 105.0)]),
        120.0,
        &[(60.0, 105.0)],
    );
}

#[test]
fn a_change_from_150_to_110_bpm_is_split() {
    // 150 BPM の小節は 1.6 秒で、60 秒以降の最初の小節の頭は 60.8 秒
    assert_split(
        &changing(120.0, 150.0, &[(60.0, 110.0)]),
        150.0,
        &[(60.8, 110.0)],
    );
}

#[test]
fn a_first_part_of_30_seconds_is_split() {
    assert_split(
        &changing(90.0, 120.0, &[(30.0, 126.0)]),
        120.0,
        &[(30.0, 126.0)],
    );
}

#[test]
fn a_first_part_of_26_seconds_is_not_split() {
    let _ = assert_not_split(&changing(86.0, 120.0, &[(26.0, 126.0)]));
}

#[test]
fn a_last_part_of_30_seconds_is_split() {
    assert_split(
        &changing(90.0, 120.0, &[(60.0, 126.0)]),
        120.0,
        &[(60.0, 126.0)],
    );
}

#[test]
fn a_last_part_of_26_seconds_is_not_split() {
    let _ = assert_not_split(&changing(86.0, 120.0, &[(60.0, 126.0)]));
}

#[test]
fn a_last_part_of_30_seconds_of_a_long_song_is_split() {
    // 短い側は曲の 9 分の 1。 区切った後のそろい方は、区切る前の 1.1 倍ほどにしかならない
    assert_split(
        &changing(270.0, 120.0, &[(240.0, 126.0)]),
        120.0,
        &[(240.0, 126.0)],
    );
}

#[test]
fn a_change_of_0_9_percent_is_not_split() {
    let _ = assert_not_split(&changing(180.0, 120.0, &[(90.0, 121.08)]));
}

#[test]
fn a_change_of_1_0_percent_is_split() {
    assert_split(
        &changing(180.0, 120.0, &[(90.0, 121.2)]),
        120.0,
        &[(90.0, 121.2)],
    );
}

#[test]
fn a_change_of_1_1_percent_is_split() {
    assert_split(
        &changing(180.0, 120.0, &[(90.0, 121.32)]),
        120.0,
        &[(90.0, 121.32)],
    );
}

#[test]
fn two_changes_are_split_twice() {
    assert_split(
        &changing(180.0, 120.0, &[(60.0, 128.0), (120.0, 112.0)]),
        120.0,
        &[(60.0, 128.0), (120.0, 112.0)],
    );
}

#[test]
fn a_change_is_split_when_some_windows_cannot_be_judged() {
    // 後ろの区間の途中の 30 秒が無音で、その中の 20 秒の窓は判定できない
    let mut spec = changing(150.0, 120.0, &[(60.0, 126.0)]);
    spec.mute = Some((90.0, 120.0));
    assert_split(&spec, 120.0, &[(60.0, 126.0)]);
}

/// 160 秒の、80 秒で 120 BPM から 150 BPM に変わる伴奏で、`quiet` の (始まりの秒, 終わりの秒) をとても小さい
/// 音にしても、区切りが 1 つ入り、始まりが変わる時刻から 1 小節以内になる。
fn assert_split_after_quiet_parts(quiet: &[(usize, usize)]) {
    let mut pcm = accompaniment(&changing(160.0, 120.0, &[(80.0, 150.0)])).pcm;
    for &(from, to) in quiet {
        for x in &mut pcm[from * 12_000..to * 12_000] {
            *x *= 0.02;
        }
    }
    let found = sections(&pcm);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_bpm(&found[0], 120.0, 0.005);
    assert_bpm(&found[1], 150.0, 0.005);
    // 後ろの 1 小節は 1.6 秒
    let start = found[1].start.map(|start| start.0);
    assert!(
        start.is_some_and(|start| (start - 80.0).abs() <= 1.6 + 1e-6),
        "始まり {start:?} (正解 80)"
    );
    assert_eq!(found[1].start, Some(found[1].bar_start));
}

#[test]
fn a_change_after_windows_that_cannot_be_judged_is_placed_near_the_change() {
    // 変わる前の 50〜80 秒はとても小さい音で、その中の 20 秒の窓は判定できない
    assert_split_after_quiet_parts(&[(50, 80)]);
}

#[test]
fn a_change_after_a_long_stretch_that_cannot_be_judged_is_placed_near_the_change() {
    // 40〜80 秒がとても小さい音で、判定できる窓がない時刻が 30 秒を超えて続く。 どこを境目にしても
    // 前後の差の和が同じになる範囲が広く、その中央は変わる時刻より 15 秒以上手前になる
    assert_split_after_quiet_parts(&[(40, 80)]);
}

#[test]
fn a_change_after_a_mostly_quiet_part_is_split() {
    // 変わる前の 80 秒のうち、40〜46 秒のほかはとても小さい音。 前の区間は拍がはっきりしていても、
    // 鳴り始めのフレームが区間の長さの 0.64% に満たない
    assert_split_after_quiet_parts(&[(0, 40), (46, 80)]);
}

#[test]
fn a_swaying_beat_with_noise_and_dropouts_is_not_split() {
    let mut spec = AccompanimentSpec::new(12_000, 180.0, 120.0);
    spec.sway = Some((0.04, 40.0));
    spec.noise = Some((0.19, 1));
    spec.dropout = Some((0.2, 1));
    let section = assert_not_split(&spec);
    assert_bpm(&section, 120.0, 0.002);
}

#[test]
fn a_slowdown_at_the_end_is_not_split() {
    let mut spec = AccompanimentSpec::new(12_000, 120.0, 120.0);
    spec.slowdown = Some((105.0, 0.7));
    let _ = assert_not_split(&spec);
}

#[test]
fn a_silence_in_the_middle_is_not_split() {
    let mut spec = AccompanimentSpec::new(12_000, 120.0, 120.0);
    spec.mute = Some((50.0, 70.0));
    let section = assert_not_split(&spec);
    assert_bpm(&section, 120.0, 0.002);
}

#[test]
fn a_jump_of_the_phase_is_not_split() {
    let mut spec = AccompanimentSpec::new(12_000, 180.0, 120.0);
    spec.phase_jump = Some((90.0, 0.12));
    let _ = assert_not_split(&spec);
}

#[test]
fn a_change_to_double_the_tempo_of_the_song_is_not_split() {
    for hats in [HatDivision::Eighths, HatDivision::Quarters] {
        let mut spec = changing(120.0, 80.0, &[(60.0, 160.0)]);
        spec.hats = hats;
        let _ = assert_not_split(&spec);
    }
}

#[test]
fn a_change_to_half_the_tempo_of_the_song_is_not_split() {
    for hats in [HatDivision::Eighths, HatDivision::Quarters] {
        let mut spec = changing(120.0, 160.0, &[(60.0, 80.0)]);
        spec.hats = hats;
        let _ = assert_not_split(&spec);
    }
}

#[test]
fn a_change_to_one_and_a_half_times_the_tempo_is_not_split() {
    let _ = assert_not_split(&changing(120.0, 120.0, &[(60.0, 180.0)]));
}

#[test]
fn a_change_to_two_thirds_of_the_tempo_is_not_split() {
    let _ = assert_not_split(&changing(120.0, 180.0, &[(60.0, 120.0)]));
}

#[test]
fn a_beginning_without_drums_is_not_split() {
    let mut spec = AccompanimentSpec::new(12_000, 120.0, 120.0);
    spec.drumless = Some((0.0, 30.0));
    let section = assert_not_split(&spec);
    assert_bpm(&section, 120.0, 0.002);
}

// 半分の速さの確認 (#315)

#[test]
fn the_sections_of_a_song_with_a_tempo_change_do_not_change_even_if_the_slow_section_is_doubled() {
    let mut spec = changing(120.0, 96.0, &[(60.0, 120.0)]);
    spec.hats = HatDivision::Quarters;
    let found = sections(&accompaniment(&spec).pcm);
    println!("{found:?}");
    // 値は、半分の速さの確認を入れる前の実装の結果。 前の区間だけなら半分に直る比 (約 0.99) がある
    let close = |actual: f64, expected: f64| (actual - expected).abs() <= 1e-6;
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].start, None);
    assert!(close(found[0].bpm, 192.000_393_447_876), "{found:?}");
    assert!(
        close(found[0].bar_start.0, 0.000_452_517_139_104),
        "{found:?}"
    );
    assert!(
        found[1]
            .start
            .is_some_and(|start| close(start.0, 60.000_350_912_769)),
        "{found:?}"
    );
    assert!(close(found[1].bpm, 119.999_594_650_268), "{found:?}");
    assert!(close(found[1].bar_start.0, 60.000_350_912_769), "{found:?}");
}

/// 4 分の刻みの 96 BPM の伴奏が 96 BPM になり、拍と小節の頭が曲の終わりまで 20 ms 以内で合う。
fn assert_halved(mut spec: AccompanimentSpec) {
    spec.hats = HatDivision::Quarters;
    let song = accompaniment(&spec);
    let section = section(&song.pcm, 12_000);
    let (beats, bars) = (
        beat_error(&section, &song.beats),
        bar_error(&section, &song.bars),
    );
    println!(
        "{} 秒, first_bar {}: 判定 {} BPM, 拍のずれの最大 {} ms, 小節の頭のずれの最大 {} ms",
        spec.seconds,
        spec.first_bar,
        section.bpm,
        beats * 1000.0,
        bars * 1000.0
    );
    assert_bpm(&section, 96.0, 0.002);
    assert!(beats <= 0.020, "拍のずれ {} ms", beats * 1000.0);
    assert!(bars <= 0.020, "小節の頭のずれ {} ms", bars * 1000.0);
}

#[test]
fn a_slow_song_chosen_at_double_speed_is_halved() {
    // 360 秒と下の 60 秒は、半分の速さの確認を入れる前の実装が 192 BPM を選び、半分に直す経路を通る長さ。
    // この伴奏は 96 と 192 の点数がほぼ同じで、長さによっては (300 秒など) 初めから 96 が選ばれる
    assert_halved(AccompanimentSpec::new(12_000, 360.0, 96.0));
    let mut spec = AccompanimentSpec::new(12_000, 60.0, 96.0);
    spec.first_bar = 1.75;
    spec.lead_in = true;
    assert_halved(spec);
}

#[test]
fn a_song_with_a_short_tempo_change_is_halved_as_one_tempo() {
    // 後ろの区間が 30 秒に満たないので区切らず、曲全体を 1 つのテンポとして扱う
    let mut spec = changing(60.0, 96.0, &[(45.0, 120.0)]);
    spec.hats = HatDivision::Quarters;
    let section = section(&accompaniment(&spec).pcm, 12_000);
    assert!((section.bpm - 96.0).abs() <= 0.1, "BPM {}", section.bpm);
}

#[test]
fn the_halved_tempo_does_not_depend_on_the_number_of_threads() {
    let mut spec = AccompanimentSpec::new(12_000, 60.0, 96.0);
    spec.hats = HatDivision::Quarters;
    let pcm = accompaniment(&spec).pcm;
    let run = |threads| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドプールを作る");
        pool.install(|| section(&pcm, 12_000))
    };
    let single = run(1);
    assert_eq!(run(4), single);
    assert_bpm(&single, 96.0, 0.002);
}
