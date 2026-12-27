//! カラオケのキーの判定のテスト。

mod common;

use common::RecordingProgress;
use vox_analysis::{KeyAnalysis, KeyCandidate, analyze_key};
use vox_model::{KeyMode, MusicalKey};
use vox_testkit::{AccompanimentSpec, accompaniment, noise, silence};

fn analyze(pcm: &[f32], sample_rate: u32) -> KeyAnalysis {
    let result = analyze_key(pcm, sample_rate, &RecordingProgress::new());
    assert!(result.is_some(), "キャンセルしていないので、結果を返す");
    result.expect("キャンセルしていないので、結果を返す")
}

/// 判定できた結果の 3 つの候補。
fn candidates(pcm: &[f32], sample_rate: u32) -> [KeyCandidate; 3] {
    let result = analyze(pcm, sample_rate);
    assert!(
        matches!(result, KeyAnalysis::Detected(_)),
        "判定できる: {result:?}"
    );
    let KeyAnalysis::Detected(candidates) = result else {
        unreachable!("直前で確かめた");
    };
    candidates
}

fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
    let key = MusicalKey::new(tonic, mode);
    assert!(key.is_some(), "主音は 11 以下");
    key.expect("主音は 11 以下")
}

fn all_keys() -> impl Iterator<Item = (u8, KeyMode)> {
    [KeyMode::Major, KeyMode::Minor]
        .into_iter()
        .flat_map(|mode| (0..12).map(move |tonic| (tonic, mode)))
}

/// C と B の長調・短調。
const EDGE_KEYS: [(u8, KeyMode); 4] = [
    (0, KeyMode::Major),
    (11, KeyMode::Major),
    (0, KeyMode::Minor),
    (11, KeyMode::Minor),
];

/// 主音の番号 `tonic` のキーの和音を、小節ごとに繰り返す 20 秒の伴奏の指定 (打楽器なし)。
fn song(sample_rate: u32, tonic: u8, mode: KeyMode) -> AccompanimentSpec {
    let degrees = match mode {
        KeyMode::Major => [[0, 4, 7], [5, 9, 0], [7, 11, 2], [0, 4, 7]],
        KeyMode::Minor => [[0, 3, 7], [5, 8, 0], [7, 10, 2], [0, 3, 7]],
    };
    let mut spec = AccompanimentSpec::new(sample_rate, 20.0, 120.0);
    spec.drums = false;
    spec.chords = degrees
        .iter()
        .map(|chord| {
            chord
                .iter()
                .map(|degree| f64::from(48 + tonic + degree))
                .collect()
        })
        .collect();
    spec
}

fn render(spec: &AccompanimentSpec) -> Vec<f32> {
    accompaniment(spec).pcm
}

fn assert_first(pcm: &[f32], sample_rate: u32, tonic: u8, mode: KeyMode, label: &str) {
    let found = candidates(pcm, sample_rate);
    assert_eq!(found[0].key, key(tonic, mode), "{label}: {found:?}");
}

/// 24 のキーのそれぞれで、`adjust` で指定を変えた伴奏の 1 位が正しい。
fn assert_every_key(label: &str, adjust: impl Fn(&mut AccompanimentSpec)) {
    for (tonic, mode) in all_keys() {
        let mut spec = song(12_000, tonic, mode);
        adjust(&mut spec);
        assert_first(&render(&spec), 12_000, tonic, mode, label);
    }
}

#[test]
fn every_key_ranks_first_for_its_own_chords() {
    assert_every_key("打楽器なし", |_| {});
}

#[test]
fn the_three_candidates_are_distinct_ordered_and_include_the_relative_key() {
    for (tonic, mode) in all_keys() {
        let found = candidates(&render(&song(12_000, tonic, mode)), 12_000);
        let [first, second, third] = found;
        assert!(
            first.key != second.key && first.key != third.key && second.key != third.key,
            "3 つが違う: {found:?}"
        );
        assert!(
            first.correlation >= second.correlation && second.correlation >= third.correlation,
            "相関の大きい順: {found:?}"
        );
        assert!(
            found
                .iter()
                .all(|candidate| (-1.0..=1.0).contains(&candidate.correlation)),
            "{found:?}"
        );
        let relative = match mode {
            KeyMode::Major => key((tonic + 9) % 12, KeyMode::Minor),
            KeyMode::Minor => key((tonic + 3) % 12, KeyMode::Major),
        };
        assert!(
            second.key == relative || third.key == relative,
            "平行調 {} が 2 位か 3 位: {found:?}",
            relative.name()
        );
    }
}

#[test]
fn every_key_ranks_first_with_eight_harmonics() {
    assert_every_key("倍音 8", |spec| spec.chord_harmonics = 8);
}

#[test]
fn every_key_ranks_first_with_drums() {
    assert_every_key("打楽器あり", |spec| {
        spec.drums = true;
        spec.chord_gain = 3.0;
    });
}

#[test]
fn the_volume_does_not_change_the_first_key() {
    for (tonic, mode) in EDGE_KEYS {
        let pcm = render(&song(12_000, tonic, mode));
        let peak = pcm.iter().fold(0.0_f32, |peak, x| peak.max(x.abs()));
        assert!(peak > 0.0, "音がある");
        for (label, gain) in [("2^-12 倍", 1.0 / 4096.0), ("最大 1.0", 1.0 / peak)] {
            let scaled: Vec<f32> = pcm.iter().map(|x| x * gain).collect();
            assert_first(&scaled, 12_000, tonic, mode, label);
        }
    }
}

fn assert_edge_keys_at(sample_rate: u32) {
    for (tonic, mode) in EDGE_KEYS {
        let pcm = render(&song(sample_rate, tonic, mode));
        assert_first(&pcm, sample_rate, tonic, mode, "サンプルレート");
    }
}

#[test]
fn keys_are_found_at_8_khz() {
    assert_edge_keys_at(8000);
}

#[test]
fn keys_are_found_at_44_1_khz() {
    assert_edge_keys_at(44_100);
}

#[test]
fn keys_are_found_at_48_khz() {
    assert_edge_keys_at(48_000);
}

/// 音高を `offset` (半音) ずらした和音にする。
fn shift_pitch(spec: &mut AccompanimentSpec, offset: f64) {
    for note in spec.chords.iter_mut().flatten() {
        *note += offset;
    }
}

#[test]
fn every_key_ranks_first_a_quarter_semitone_flat() {
    assert_every_key("−0.25 半音", |spec| shift_pitch(spec, -0.25));
}

#[test]
fn every_key_ranks_first_a_quarter_semitone_sharp() {
    assert_every_key("+0.25 半音", |spec| shift_pitch(spec, 0.25));
}

fn assert_undetectable(pcm: &[f32], label: &str) {
    let result = analyze_key(pcm, 12_000, &RecordingProgress::new());
    assert_eq!(result, Some(KeyAnalysis::Undetectable), "{label}");
}

#[test]
fn silence_and_an_empty_sound_are_undetectable() {
    assert_undetectable(&silence(240_000), "無音 20 秒");
    assert_undetectable(&[], "長さ 0");
}

#[test]
fn white_noise_is_undetectable() {
    for seed in 1..=5 {
        for seconds in [10, 60] {
            let pcm = noise(seed, 0.5, seconds * 12_000);
            assert_undetectable(&pcm, &format!("種 {seed}、{seconds} 秒"));
        }
    }
}

#[test]
fn noise_leaning_to_the_low_frequencies_is_undetectable() {
    for seed in 1..=5 {
        let mut previous = 0.0_f64;
        let pcm: Vec<f32> = noise(seed, 0.5, 120_000)
            .into_iter()
            .map(|x| {
                previous = 0.98 * previous + 0.02 * f64::from(x);
                previous as f32
            })
            .collect();
        assert_undetectable(&pcm, &format!("種 {seed}"));
    }
}

#[test]
fn ten_seconds_is_the_shortest_sound_that_can_be_detected() {
    let pcm = render(&song(12_000, 0, KeyMode::Major));
    assert_undetectable(&pcm[..119_999], "10 秒に 1 サンプル足りない");
    assert_first(&pcm[..120_000], 12_000, 0, KeyMode::Major, "10 秒");
}

#[test]
fn non_finite_samples_and_an_offset_do_not_change_the_first_key() {
    for (tonic, mode) in [(0, KeyMode::Major), (9, KeyMode::Minor)] {
        let mut pcm: Vec<f32> = render(&song(12_000, tonic, mode))
            .iter()
            .map(|x| x + 0.1)
            .collect();
        for (index, value) in [
            (1000, f32::NAN),
            (100_000, f32::INFINITY),
            (200_000, f32::NEG_INFINITY),
        ] {
            pcm[index] = value;
        }
        assert_first(&pcm, 12_000, tonic, mode, "非有限と直流");
    }
}

#[test]
fn long_silence_around_a_song_does_not_change_the_candidates() {
    let pcm = render(&song(12_000, 2, KeyMode::Minor));
    let mut padded = silence(360_000);
    padded.extend_from_slice(&pcm);
    padded.extend(silence(360_000));
    let keys = |pcm: &[f32]| candidates(pcm, 12_000).map(|candidate| candidate.key);
    assert_eq!(keys(&padded), keys(&pcm));
}

/// 一定の値だけの音は、長さによらず判定できない (窓の漏れ、12 kHz への変換の丸めの雑音、曲の端の
/// 直流の段差からキーを決めない)。
fn assert_constant_values_are_undetectable(sample_rate: u32) {
    // 12 kHz のサンプル数で 1088 ずつ違う 10〜13 秒の 32 通り (フレームの間隔 2048 で割った余りが
    // 64 ずつ違う) と、20 秒
    let lengths: Vec<usize> = (0..32)
        .map(|step| 120_000 + step * 1088)
        .chain([240_000])
        .collect();
    let mut detected = Vec::new();
    for value in [0.001, 0.1] {
        for &length in &lengths {
            let pcm = vec![value; length * sample_rate as usize / 12_000];
            let result = analyze_key(&pcm, sample_rate, &RecordingProgress::new());
            if result != Some(KeyAnalysis::Undetectable) {
                detected.push((value, length));
            }
        }
    }
    assert!(
        detected.is_empty(),
        "判定できた (値、12 kHz の長さ): {detected:?}"
    );
}

#[test]
fn a_constant_value_is_undetectable_at_44_1_khz() {
    assert_constant_values_are_undetectable(44_100);
}

#[test]
fn a_constant_value_is_undetectable_at_48_khz() {
    assert_constant_values_are_undetectable(48_000);
}

/// 前後に無音を 30 秒ずつ付け、全体に直流を足しても、3 つのキーが元の曲と同じ。
fn assert_offset_and_silence_keep_the_candidates(sample_rate: u32) {
    let pcm = render(&song(sample_rate, 0, KeyMode::Major));
    let keys = |pcm: &[f32]| candidates(pcm, sample_rate).map(|candidate| candidate.key);
    let expected = keys(&pcm);
    assert_eq!(expected[0], key(0, KeyMode::Major));
    for offset in [0.0003, 0.1] {
        let mut padded = silence(30 * sample_rate as usize);
        padded.extend_from_slice(&pcm);
        padded.extend(silence(30 * sample_rate as usize));
        for sample in &mut padded {
            *sample += offset;
        }
        assert_eq!(keys(&padded), expected, "直流 {offset}");
    }
}

#[test]
fn an_offset_and_long_silence_keep_the_candidates_at_44_1_khz() {
    assert_offset_and_silence_keep_the_candidates(44_100);
}

#[test]
fn an_offset_and_long_silence_keep_the_candidates_at_48_khz() {
    assert_offset_and_silence_keep_the_candidates(48_000);
}

#[test]
fn progress_increases_to_one() {
    let pcm = render(&song(48_000, 0, KeyMode::Major));
    let progress = RecordingProgress::new();
    let result = analyze_key(&pcm, 48_000, &progress);
    assert!(
        matches!(result, Some(KeyAnalysis::Detected(_))),
        "{result:?}"
    );
    let reports = progress.reports();
    assert!(
        reports.iter().all(|value| (0.0..=1.0).contains(value)),
        "{reports:?}"
    );
    assert!(
        reports.windows(2).all(|pair| pair[0] <= pair[1]),
        "{reports:?}"
    );
    assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
    assert!(
        reports.iter().any(|&value| value > 0.0 && value < 0.6),
        "変換の途中の報告がある: {reports:?}"
    );
    assert!(
        reports.iter().any(|&value| value > 0.6 && value < 1.0),
        "スペクトルの途中の報告がある: {reports:?}"
    );
}

#[test]
fn a_sound_too_short_to_judge_reports_the_end() {
    let progress = RecordingProgress::new();
    let result = analyze_key(&silence(12_000), 12_000, &progress);
    assert_eq!(result, Some(KeyAnalysis::Undetectable));
    assert_eq!(progress.reports().last(), Some(&1.0));
}

#[test]
fn a_cancelled_analysis_returns_none() {
    let pcm = render(&song(48_000, 0, KeyMode::Major));
    for progress in [
        RecordingProgress::cancelled_from_start(),
        // 変換の段の途中
        RecordingProgress::cancel_at_fraction(0.3),
        // スペクトルの段の途中
        RecordingProgress::cancel_at_fraction(0.8),
    ] {
        let result = analyze_key(&pcm, 48_000, &progress);
        let reports = progress.reports();
        assert_eq!(result, None, "{reports:?}");
        // 最後まで計算せずに止める
        assert!(reports.iter().all(|&value| value < 1.0), "{reports:?}");
    }
}

#[test]
fn the_result_does_not_depend_on_the_number_of_threads() {
    let mut spec = song(12_000, 7, KeyMode::Major);
    spec.drums = true;
    spec.chord_gain = 3.0;
    let pcm = render(&spec);
    let run = |threads| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドプールを作る");
        let found = pool.install(|| candidates(&pcm, 12_000));
        found.map(|candidate| (candidate.key, candidate.correlation.to_bits()))
    };
    assert_eq!(run(4), run(1));
}

#[test]
#[should_panic(expected = "sample_rate")]
fn a_sample_rate_below_the_limit_panics() {
    let _ = analyze_key(&[0.0; 10], 7999, &RecordingProgress::new());
}

#[test]
#[should_panic(expected = "sample_rate")]
fn a_sample_rate_above_the_limit_panics() {
    let _ = analyze_key(&[0.0; 10], 384_001, &RecordingProgress::new());
}

#[test]
fn a_sample_rate_at_the_upper_limit_is_accepted() {
    let result =
        std::panic::catch_unwind(|| analyze_key(&[0.0; 10], 384_000, &RecordingProgress::new()));
    assert!(
        matches!(result, Ok(Some(_))),
        "384000 Hz は受け付ける: {result:?}"
    );
}
