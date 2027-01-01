//! 声が加工された原曲での頭合わせ (`align_original_vocal`) のテスト。 原曲の声は、音符ごとに音程と時刻を
//! 動かした合成の声。

mod common;

use std::f64::consts::PI;
use std::sync::LazyLock;

use common::RecordingProgress;
use vox_analysis::{
    PlacementMethod, VocalMismatch, VocalPlacement, VocalPlacementDetails,
    align_original_vocal_with_details,
};
use vox_dsp::{INPUT_BUFFER_FRAMES, StreamResampler};
use vox_model::Seconds;
use vox_testkit::{AccompanimentSpec, SynthNote, accompaniment, noise, note_sequence, sine};

const RATE: u32 = 48_000;
/// 音符の頭の子音の長さ (秒)。
const CONSONANT_SECONDS: f64 = 0.06;
/// 子音の正弦波の数と、1 つの振幅。
const CONSONANT_PARTIALS: usize = 40;
const CONSONANT_AMPLITUDE: f64 = 0.02;
/// 原曲の声の RMS は、伴奏のこの分の 1。
const ACCOMPANIMENT_RATIO: f64 = 1.5;

/// 1 つの音符と、その頭の子音。
#[derive(Debug, Clone, Copy)]
struct Tune {
    note: SynthNote,
    /// 子音の始まり (秒)。
    consonant_at: f64,
    /// 子音の周波数と位相を決める種。
    consonant: u64,
}

/// 0 以上 1 未満の乱数の列。
fn uniform(seed: u64, count: usize) -> Vec<f64> {
    noise(seed, 1.0, count)
        .into_iter()
        .map(|x| ((f64::from(x) + 1.0) / 2.0).min(0.999))
        .collect()
}

/// `seed` ごとに違う、`seconds` 秒の声の音符。 音符の間は、時刻を動かしても重ならないように空ける。
fn score(seed: u64, seconds: f64) -> Vec<Tune> {
    let random = uniform(seed, 600);
    let mut tunes = Vec::new();
    let mut start = 0.05;
    for (index, pair) in random.as_chunks::<2>().0.iter().enumerate() {
        let end = start + 0.2 + 0.4 * pair[0];
        if end > seconds - 0.05 {
            break;
        }
        tunes.push(Tune {
            note: SynthNote {
                start,
                end: end - 0.1,
                // A3 から 2 オクターブ
                cents: 5700.0 + 100.0 * (24.0 * pair[1]).floor(),
            },
            consonant_at: start,
            consonant: seed * 1000 + index as u64,
        });
        start = end;
    }
    tunes
}

/// `tune` の音符と子音を `seconds` 秒ずらす。
fn moved(tune: Tune, seconds: f64) -> Tune {
    Tune {
        note: SynthNote {
            start: tune.note.start + seconds,
            end: tune.note.end + seconds,
            ..tune.note
        },
        consonant_at: tune.consonant_at + seconds,
        ..tune
    }
}

/// 音程だけを ±30〜60 セント動かす。
fn detuned(tunes: &[Tune], seed: u64) -> Vec<Tune> {
    let random = uniform(seed, 2 * tunes.len());
    tunes
        .iter()
        .zip(random.as_chunks::<2>().0)
        .map(|(&tune, pair)| {
            let sign = if pair[0] < 0.5 { -1.0 } else { 1.0 };
            let mut tune = tune;
            tune.note.cents += sign * (30.0 + 30.0 * pair[1]);
            tune
        })
        .collect()
}

/// 原曲の声の加工。 音程を動かし、時刻は 35% を動かさず、残りを ±40 ms の中で動かす。
fn processed(tunes: &[Tune], seed: u64) -> Vec<Tune> {
    let random = uniform(seed + 1, 2 * tunes.len());
    detuned(tunes, seed)
        .into_iter()
        .zip(random.as_chunks::<2>().0)
        .map(|(tune, pair)| {
            let shift = if pair[0] < 0.35 {
                0.0
            } else {
                0.08 * pair[1] - 0.04
            };
            moved(tune, shift)
        })
        .collect()
}

/// 音符の頭の子音 (5500〜15000 Hz の正弦波の和) を足す。 時刻の関数なので、サンプルレートによらず同じ波形。
fn add_consonant(pcm: &mut [f32], rate: u32, tune: &Tune) {
    let random = uniform(tune.consonant, 2 * CONSONANT_PARTIALS);
    let partials: Vec<(f64, f64)> = random
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (5500.0 + 9500.0 * pair[0], 2.0 * PI * pair[1]))
        .filter(|&(frequency, _)| frequency < f64::from(rate) / 2.0)
        .collect();
    let first = (tune.consonant_at * f64::from(rate)).ceil().max(0.0) as usize;
    for (index, sample) in pcm.iter_mut().enumerate().skip(first) {
        let time = index as f64 / f64::from(rate) - tune.consonant_at;
        if time >= CONSONANT_SECONDS {
            break;
        }
        let envelope = (PI * time / CONSONANT_SECONDS).sin().powi(2);
        let sum: f64 = partials
            .iter()
            .map(|&(frequency, phase)| (2.0 * PI * frequency * time + phase).sin())
            .sum();
        *sample += (CONSONANT_AMPLITUDE * envelope * sum) as f32;
    }
}

/// 子音のない声。
fn hum(rate: u32, seconds: f64, tunes: &[Tune]) -> Vec<f32> {
    let notes: Vec<SynthNote> = tunes.iter().map(|tune| tune.note).collect();
    note_sequence(rate, seconds, &notes)
}

/// 声。
fn render(rate: u32, seconds: f64, tunes: &[Tune]) -> Vec<f32> {
    let mut pcm = hum(rate, seconds, tunes);
    for tune in tunes {
        add_consonant(&mut pcm, rate, tune);
    }
    pcm
}

fn rms(pcm: &[f32]) -> f64 {
    (pcm.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / pcm.len() as f64).sqrt()
}

/// `voice` の頭を `at` 秒 (負なら原曲より前) にして、`mix` に足す。
fn embed(mix: &mut [f32], rate: u32, voice: &[f32], at: f64, gain: f32) {
    let shift = (at * f64::from(rate)).round() as i64;
    for (index, sample) in voice.iter().enumerate() {
        if let Some(slot) = usize::try_from(index as i64 + shift)
            .ok()
            .and_then(|index| mix.get_mut(index))
        {
            *slot += gain * sample;
        }
    }
}

/// 原曲に置く声の倍率。 声の RMS が、伴奏の `ACCOMPANIMENT_RATIO` 分の 1 になる。
fn voice_gain(accompaniment: &[f32], voice: &[f32]) -> f32 {
    (rms(accompaniment) / (ACCOMPANIMENT_RATIO * rms(voice))) as f32
}

/// `seconds` 秒の伴奏の `at` 秒に声を置いた原曲。
fn song(rate: u32, seconds: f64, voice: &[f32], at: f64) -> Vec<f32> {
    let mut mix = accompaniment(&AccompanimentSpec::new(rate, seconds, 120.0)).pcm;
    let gain = voice_gain(&mix, voice);
    embed(&mut mix, rate, voice, at, gain);
    mix
}

/// 基本の 24 秒の声の音符と、その声、加工した声。 48 kHz。
static SCORE: LazyLock<Vec<Tune>> = LazyLock::new(|| score(1, 24.0));
static VOCAL: LazyLock<Vec<f32>> = LazyLock::new(|| render(RATE, 24.0, &SCORE));
static PROCESSED: LazyLock<Vec<f32>> = LazyLock::new(|| render(RATE, 24.0, &processed(&SCORE, 11)));
/// 加工した声を 7.25 秒に置いた 40 秒の原曲。
static SONG: LazyLock<Vec<f32>> = LazyLock::new(|| song(RATE, 40.0, &PROCESSED, 7.25));

type Aligned = Option<(VocalPlacement, VocalPlacementDetails)>;

fn align(song: &[f32], song_rate: u32, vocal: &[f32], vocal_rate: u32) -> Aligned {
    align_original_vocal_with_details(
        song,
        song_rate,
        vocal,
        vocal_rate,
        &RecordingProgress::new(),
    )
}

/// 区間ごとの包絡で、`expected` 秒の前後 20 ms に合ったことを確かめる。 位置は 2 ms 刻みのずれの中央値なので、
/// 1 ms の倍数になる。
fn assert_sections(result: Aligned, expected: f64) {
    assert!(
        matches!(
            result,
            Some((VocalPlacement::Placed(at), details))
                if (at.0 - expected).abs() <= 0.02
                    && (at.0 * 1000.0 - (at.0 * 1000.0).round()).abs() < 1e-6
                    && details.method == Some(PlacementMethod::Sections)
                    && details.reason.is_none()
                    && details.ratio.is_some_and(|ratio| ratio < 1.5)
                    && details.low_band.is_some()
                    && details.high_band.is_some()
                    && details.section_count.is_some_and(|count| count >= 5)
        ),
        "{expected} 秒に合う: {result:?}"
    );
}

/// 理由 `reason` で「合わない」になったことを確かめる。
fn assert_mismatch(result: Aligned, reason: VocalMismatch) {
    assert!(
        matches!(
            result,
            Some((VocalPlacement::NotPlaced, details))
                if details.reason == Some(reason) && details.method.is_none()
        ),
        "{reason:?}: {result:?}"
    );
}

/// 「合わない」か、`expected` 秒の前後 20 ms に合うことを確かめる。
fn assert_not_misplaced(result: Aligned, expected: f64) {
    assert!(
        match result {
            Some((VocalPlacement::NotPlaced, _)) => true,
            Some((VocalPlacement::Placed(at), _)) => (at.0 - expected).abs() <= 0.02,
            None => false,
        },
        "{expected} 秒の外には合わない: {result:?}"
    );
}

#[test]
fn a_processed_vocal_is_placed() {
    assert_sections(align(&SONG, RATE, &VOCAL, RATE), 7.25);
    for at in [0.0, -2.0] {
        let song = song(RATE, 40.0, &PROCESSED, at);
        assert_sections(align(&song, RATE, &VOCAL, RATE), at);
    }
}

#[test]
fn an_inverted_processed_vocal_is_placed() {
    let inverted: Vec<f32> = VOCAL.iter().map(|x| -x).collect();
    assert_sections(align(&SONG, RATE, &inverted, RATE), 7.25);
}

#[test]
fn a_processed_vocal_is_placed_at_other_sample_rates() {
    for (song_rate, vocal_rate) in [(32_000, 32_000), (44_100, 48_000), (96_000, 96_000)] {
        let voice = render(song_rate, 24.0, &processed(&SCORE, 11));
        let song = song(song_rate, 40.0, &voice, 7.25);
        let vocal = render(vocal_rate, 24.0, &SCORE);
        assert_sections(align(&song, song_rate, &vocal, vocal_rate), 7.25);
    }
}

#[test]
fn a_processed_vocal_that_runs_past_the_end_of_the_song_is_placed() {
    // 24 秒の声を 18 秒目に置くと、40 秒の原曲から 2 秒はみ出す
    let song = song(RATE, 40.0, &PROCESSED, 18.0);
    let result = align(&song, RATE, &VOCAL, RATE);
    assert_sections(result, 18.0);
    // はみ出す区間は数えない。 探す範囲まで原曲に収まる区間は、23 個のうち 20 個以下
    assert!(
        matches!(result, Some((_, details)) if details.section_count.is_some_and(|n| n <= 20)),
        "{result:?}"
    );
}

#[test]
fn a_mostly_silent_processed_vocal_file_is_placed() {
    // 40 秒のファイルの 10 秒目からの 12 秒だけに声がある。 原曲では 18 秒目から
    let phrase = score(2, 12.0);
    let late: Vec<Tune> = phrase.iter().map(|&tune| moved(tune, 10.0)).collect();
    let vocal = render(RATE, 40.0, &late);
    let voice = render(RATE, 12.0, &processed(&phrase, 12));
    let song = song(RATE, 40.0, &voice, 18.0);
    let result = align(&song, RATE, &vocal, RATE);
    assert_sections(result, 8.0);
    // 無音の区間は数えない。 40 秒の区間は 39 個で、声にかかるのは 13 個以下
    assert!(
        matches!(result, Some((_, details)) if details.section_count.is_some_and(|n| n <= 13)),
        "{result:?}"
    );
}

#[test]
fn an_unrelated_vocal_is_not_placed_by_the_new_computation() {
    for seed in [101, 102, 103] {
        let vocal = render(RATE, 24.0, &score(seed, 24.0));
        let result = align(&SONG, RATE, &vocal, RATE);
        assert!(
            matches!(
                result,
                Some((VocalPlacement::NotPlaced, details))
                    if details.low_band.is_some()
                        && matches!(
                            details.reason,
                            Some(VocalMismatch::UnclearLowBand | VocalMismatch::BandsDisagree)
                        )
            ),
            "種 {seed}: {result:?}"
        );
    }
}

#[test]
fn a_chorus_pasted_twice_is_not_placed() {
    let phrase = score(3, 12.0);
    let voice = render(RATE, 12.0, &processed(&phrase, 13));
    let mut song = accompaniment(&AccompanimentSpec::new(RATE, 40.0, 120.0)).pcm;
    let gain = voice_gain(&song, &voice);
    for at in [5.0, 25.0] {
        embed(&mut song, RATE, &voice, at, gain);
    }
    let vocal = render(RATE, 12.0, &phrase);
    assert_mismatch(
        align(&song, RATE, &vocal, RATE),
        VocalMismatch::UnclearLowBand,
    );
}

#[test]
fn bands_that_point_to_different_places_are_not_placed() {
    // 子音だけを 1 秒ずらした原曲
    let shifted: Vec<Tune> = processed(&SCORE, 11)
        .into_iter()
        .map(|tune| Tune {
            consonant_at: tune.consonant_at + 1.0,
            ..tune
        })
        .collect();
    let voice = render(RATE, 25.0, &shifted);
    let song = song(RATE, 40.0, &voice, 7.25);
    let result = align(&song, RATE, &VOCAL, RATE);
    assert_mismatch(result, VocalMismatch::BandsDisagree);
    // 低い帯域は声の位置、高い帯域は 1 秒後の子音の位置
    let near = |found: Option<Seconds>, expected: f64| {
        found.is_some_and(|at| (at.0 - expected).abs() <= 0.1)
    };
    assert!(
        matches!(
            result,
            Some((_, details))
                if near(details.low_band, 7.25) && near(details.high_band, 8.25)
        ),
        "{result:?}"
    );
}

#[test]
fn a_constant_high_tone_does_not_place_a_vocal_elsewhere() {
    let voice = hum(RATE, 24.0, &processed(&SCORE, 11));
    let mut song = song(RATE, 40.0, &voice, 7.25);
    for (sample, tone) in song.iter_mut().zip(sine(RATE, 8000.0, 0.1, 40 * 48_000)) {
        *sample += tone;
    }
    let vocal = hum(RATE, 24.0, &SCORE);
    assert_not_misplaced(align(&song, RATE, &vocal, RATE), 7.25);
}

#[test]
fn the_new_computation_needs_thirty_two_kilohertz() {
    for (song_rate, vocal_rate) in [(31_999, RATE), (RATE, 31_999)] {
        let voice = render(song_rate, 24.0, &processed(&SCORE, 11));
        let song = song(song_rate, 40.0, &voice, 7.25);
        let result = align(
            &song,
            song_rate,
            &render(vocal_rate, 24.0, &SCORE),
            vocal_rate,
        );
        assert_mismatch(result, VocalMismatch::LowSampleRate);
        assert!(
            matches!(result, Some((_, details)) if details.low_band.is_none()),
            "{result:?}"
        );
    }
    let voice = render(32_000, 24.0, &processed(&SCORE, 11));
    let song = song(32_000, 40.0, &voice, 7.25);
    let result = align(&song, 32_000, &render(32_000, 24.0, &SCORE), 32_000);
    assert!(
        matches!(
            result,
            Some((_, details))
                if details.low_band.is_some()
                    && details.reason != Some(VocalMismatch::LowSampleRate)
        ),
        "{result:?}"
    );
}

#[test]
fn the_current_computation_does_not_need_thirty_two_kilohertz() {
    let voice = render(31_999, 24.0, &SCORE);
    let song = song(31_999, 40.0, &voice, 7.25);
    let result = align(&song, 31_999, &voice, 31_999);
    assert!(
        matches!(
            result,
            Some((VocalPlacement::Placed(at), details))
                if (at.0 - 7.25).abs() <= 0.001
                    && details.method == Some(PlacementMethod::Waveform)
        ),
        "{result:?}"
    );
}

/// `pcm` のサンプルレートを `from` から `to` に変える。
fn resampled(pcm: &[f32], from: u32, to: u32) -> Vec<f32> {
    let length = (pcm.len() as u64 * u64::from(to)).div_ceil(u64::from(from)) as usize;
    let mut resampler = StreamResampler::new(from, to, 1, INPUT_BUFFER_FRAMES);
    let mut input = pcm.iter();
    let mut output = vec![0.0; length];
    for slots in output.chunks_mut(4096) {
        resampler
            .render(
                slots.len(),
                |buffer, _| {
                    for slot in buffer {
                        *slot = input.next().copied().unwrap_or(0.0);
                    }
                },
                |offset, samples| slots[offset..offset + samples.len()].copy_from_slice(samples),
            )
            .expect("変換できる");
    }
    output
}

#[test]
fn a_vocal_without_a_real_high_band_is_not_placed_elsewhere() {
    // 12 kHz から作り直した 48 kHz の加工した声。 サンプルレートは足りるが、高い帯域の中身がない
    let narrow = resampled(&resampled(&PROCESSED, RATE, 12_000), 12_000, RATE);
    let song = song(RATE, 40.0, &narrow, 7.25);
    assert_not_misplaced(align(&song, RATE, &VOCAL, RATE), 7.25);
}

#[test]
fn a_five_second_processed_vocal_is_not_placed() {
    // 2 秒の区間が 4 つしかない
    let phrase = score(4, 5.0);
    let voice = render(RATE, 5.0, &processed(&phrase, 14));
    let song = song(RATE, 20.0, &voice, 7.25);
    let result = align(&song, RATE, &render(RATE, 5.0, &phrase), RATE);
    assert_mismatch(result, VocalMismatch::FewSections);
    assert!(
        matches!(result, Some((_, details)) if details.section_count.is_some_and(|n| n < 5)),
        "{result:?}"
    );
}

#[test]
fn hardly_any_voice_does_not_panic() {
    // 0.5 秒だけ声のあるファイル
    let phrase = score(5, 0.5);
    let late: Vec<Tune> = phrase.iter().map(|&tune| moved(tune, 10.0)).collect();
    let vocal = render(RATE, 24.0, &late);
    assert_not_misplaced(align(&SONG, RATE, &vocal, RATE), -2.75);
    // 原曲の端に 1 秒だけかかる声
    for at in [-23.0, 39.0] {
        let song = song(RATE, 40.0, &PROCESSED, at);
        assert_not_misplaced(align(&song, RATE, &VOCAL, RATE), at);
    }
}

#[test]
fn the_position_is_the_median_of_the_lags_of_the_sections() {
    // 3 つのまとまりを −30、0、+30 ms ずらす。 2 秒の区間の数は、0 が真ん中になる
    let grouped: Vec<Tune> = detuned(&SCORE, 11)
        .into_iter()
        .map(|tune| {
            let shift = match tune.note.start {
                start if start < 8.0 => -0.03,
                start if start < 16.0 => 0.0,
                _ => 0.03,
            };
            moved(tune, shift)
        })
        .collect();
    let voice = render(RATE, 24.0, &grouped);
    let song = song(RATE, 40.0, &voice, 7.25);
    assert_sections(align(&song, RATE, &VOCAL, RATE), 7.25);
}

#[test]
fn progress_of_the_new_computation_reaches_one_without_decreasing() {
    let progress = RecordingProgress::new();
    let result = align_original_vocal_with_details(&SONG, RATE, &VOCAL, RATE, &progress);
    assert_sections(result, 7.25);
    let reports = progress.reports();
    assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
    assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
    assert!(
        reports.windows(2).all(|pair| pair[0] <= pair[1]),
        "{reports:?}"
    );
    // 32 kHz への変換は 0.50、高い帯域の相互相関は 0.80、包絡は 0.95 まで
    for end in [0.10, 0.20, 0.50, 0.80, 0.95] {
        assert!(
            reports.iter().any(|&value| (value - end).abs() < 1e-9),
            "{end}: {reports:?}"
        );
    }
}

#[test]
fn cancelling_the_new_computation_returns_none() {
    // 各段の途中で取り消し、次の段の終わりまで進まないことを確かめる。 区間の段 (0.97) は、終わりの
    // 1.0 を 1 回知らせてから止まるので、上限は 1.0
    for (fraction, limit) in [
        (0.05, 0.10),
        (0.15, 0.20),
        (0.35, 0.50),
        (0.65, 0.80),
        (0.87, 0.95),
        (0.97, 1.0),
    ] {
        let progress = RecordingProgress::cancel_at_fraction(fraction);
        let result = align_original_vocal_with_details(&SONG, RATE, &VOCAL, RATE, &progress);
        let reports = progress.reports();
        assert_eq!(result, None, "{fraction}: {reports:?}");
        assert!(
            reports
                .iter()
                .all(|&value| value < limit || (limit == 1.0 && value == limit)),
            "{fraction}: {reports:?}"
        );
    }
}

/// 内訳の値のビット。
fn bits(details: &VocalPlacementDetails) -> [Option<u64>; 6] {
    [
        details.best.map(|x| x.0.to_bits()),
        details.second.map(|x| x.0.to_bits()),
        details.ratio.map(f64::to_bits),
        details.low_band.map(|x| x.0.to_bits()),
        details.low_band_ratio.map(f64::to_bits),
        details.high_band.map(|x| x.0.to_bits()),
    ]
}

#[test]
fn repeated_runs_of_the_new_computation_agree() {
    let run = || {
        align(&SONG, RATE, &VOCAL, RATE).map(|(placement, details)| {
            let position = match placement {
                VocalPlacement::Placed(at) => Some(at.0.to_bits()),
                VocalPlacement::NotPlaced => None,
            };
            (position, details, bits(&details))
        })
    };
    let first = run();
    assert!(
        matches!(first, Some((_, details, _)) if details.method == Some(PlacementMethod::Sections)),
        "{first:?}"
    );
    assert_eq!(run(), first);
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドプールを作る");
        assert_eq!(pool.install(run), first, "{threads} スレッド");
    }
}

#[test]
fn non_finite_and_huge_samples_do_not_stop_the_new_computation() {
    // 極端に大きい値が両方にあると、その所どうしが波形の山で合うので、片方ずつに入れる
    let broken = |pcm: &[f32]| {
        let mut pcm = pcm.to_vec();
        pcm[1000..1100].fill(f32::NAN);
        pcm[500] = f32::INFINITY;
        pcm[600] = f32::NEG_INFINITY;
        pcm
    };
    let huge = |pcm: &[f32]| {
        let mut pcm = broken(pcm);
        pcm[2000..2100].fill(1e38);
        pcm[3000..3100].fill(f32::MIN);
        pcm
    };
    let finite = |details: &VocalPlacementDetails| {
        bits(details)
            .into_iter()
            .flatten()
            .all(|value| f64::from_bits(value).is_finite())
    };
    for (song, vocal) in [(huge(&SONG), broken(&VOCAL)), (broken(&SONG), huge(&VOCAL))] {
        let result = std::panic::catch_unwind(|| align(&song, RATE, &vocal, RATE));
        assert!(
            matches!(
                &result,
                Ok(Some((_, details))) if details.low_band.is_some() && finite(details)
            ),
            "{result:?}"
        );
    }
    // NaN と無限大だけなら、両方に入れても最後の段まで進んで合う
    let result = align(&broken(&SONG), RATE, &broken(&VOCAL), RATE);
    assert_sections(result, 7.25);
}
