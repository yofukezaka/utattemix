//! 曲の位置合わせ (`align_songs`) のテスト。
//!
//! カラオケは、小節ごとに乱数の長三和音か短三和音を鳴らす合成の伴奏。 原曲は、その伴奏に、カラオケに
//! ない旋律と雑音を足した音。

mod common;

use std::sync::LazyLock;

use common::RecordingProgress;
use vox_analysis::{
    AlignedSongs, SongAlignment, SongAlignmentDetails, SongMismatch, SongTempo, TimePoint,
    align_songs, align_songs_with_details,
};
use vox_testkit::{AccompanimentSpec, SynthNote, accompaniment, noise, note_sequence};

/// 解析と同じサンプルレート。
const RATE: u32 = 12_000;
const BPM: f64 = 120.0;

/// 長さ 80 秒の、種 1 の伴奏。
static BACKING: LazyLock<Vec<f32>> = LazyLock::new(|| backing(RATE, 1, 80.0, BPM, 0));
/// `BACKING` に旋律と雑音を足した原曲。
static ORIGINAL: LazyLock<Vec<f32>> = LazyLock::new(|| with_melody(RATE, &BACKING));

/// `seed` で決まる、小節ごとの三和音の列。 `transpose` 半音上げる。 くり返さない。
fn chords(seed: u64, transpose: u8) -> Vec<Vec<f64>> {
    let random = noise(seed, 1.0, 400);
    let (pairs, _) = random.as_chunks::<2>();
    pairs
        .iter()
        .map(|&[root, quality]| {
            let root = 48.0 + (6.0 * (f64::from(root) + 1.0)).floor().min(11.0);
            let third = if quality < 0.0 { 3.0 } else { 4.0 };
            [0.0, third, 7.0]
                .iter()
                .map(|step| root + step + f64::from(transpose))
                .collect()
        })
        .collect()
}

/// `seed` の和音の伴奏。
fn backing(rate: u32, seed: u64, seconds: f64, bpm: f64, transpose: u8) -> Vec<f32> {
    let mut spec = AccompanimentSpec::new(rate, seconds, bpm);
    spec.chords = chords(seed, transpose);
    spec.chord_gain = 3.0;
    accompaniment(&spec).pcm
}

/// 4 小節の和音をくり返すだけの伴奏。
fn looped(seconds: f64) -> Vec<f32> {
    let mut spec = AccompanimentSpec::new(RATE, seconds, BPM);
    spec.chord_gain = 3.0;
    accompaniment(&spec).pcm
}

fn rms(pcm: &[f32]) -> f64 {
    (pcm.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / pcm.len() as f64).sqrt()
}

/// 伴奏に、カラオケにない旋律 (RMS は伴奏の 3.5 分の 1) と雑音を足した音。
fn with_melody(rate: u32, backing: &[f32]) -> Vec<f32> {
    with_melody_of(rate, backing, 1.0 / 3.5)
}

/// 伴奏に、カラオケにない旋律 (RMS は伴奏の `level` 倍) と雑音を足した音。
fn with_melody_of(rate: u32, backing: &[f32], level: f64) -> Vec<f32> {
    let seconds = backing.len() as f64 / f64::from(rate);
    let mut random = noise(50, 1.0, 2000)
        .into_iter()
        .map(|x| (f64::from(x) + 1.0) / 2.0);
    let mut next = || random.next().unwrap_or_default().min(0.999);
    let mut notes = Vec::new();
    let mut start = 0.0;
    loop {
        let end = start + 0.2 + 0.4 * next();
        // A3 から 2 オクターブ
        let cents = 5700.0 + 100.0 * (24.0 * next()).floor();
        if end > seconds {
            break;
        }
        notes.push(SynthNote {
            start,
            end: end - 0.05,
            cents,
        });
        start = end;
    }
    let melody = note_sequence(rate, seconds, &notes);
    let gain = (level * rms(backing) / rms(&melody)) as f32;
    let hiss = noise(51, 0.01, backing.len());
    backing
        .iter()
        .zip(&melody)
        .zip(&hiss)
        .map(|((a, b), c)| a + gain * b + c)
        .collect()
}

/// `seconds` 秒のサンプルの番号。
fn at(seconds: f64) -> usize {
    (seconds * f64::from(RATE)).round() as usize
}

fn joined(parts: &[&[f32]]) -> Vec<f32> {
    parts.concat()
}

type Result = Option<(SongAlignment, SongAlignmentDetails)>;

fn align_at(song: &[f32], song_rate: u32, karaoke: &[f32], karaoke_rate: u32) -> Result {
    align_songs_with_details(
        song,
        song_rate,
        karaoke,
        karaoke_rate,
        &RecordingProgress::new(),
    )
}

fn align(song: &[f32], karaoke: &[f32]) -> Result {
    align_at(song, RATE, karaoke, RATE)
}

/// 合ったことを確かめ、結果と内訳を返す。
#[track_caller]
fn aligned(result: &Result) -> (&AlignedSongs, &SongAlignmentDetails) {
    match result {
        Some((SongAlignment::Aligned(songs), details)) => (songs, details),
        other => {
            assert!(
                matches!(other, Some((SongAlignment::Aligned(_), _))),
                "合う: {other:?}"
            );
            unreachable!()
        }
    }
}

/// テンポが同じで、相対の位置が `position` 秒 (誤差 10 ms 以内) で合ったことを確かめる。
#[track_caller]
fn assert_same_tempo(result: &Result, position: f64, partial: bool) {
    let (songs, details) = aligned(result);
    assert!(
        (songs.position.0 - position).abs() <= 0.01,
        "{position}: {result:?}"
    );
    assert_eq!(songs.tempo, SongTempo::Same, "{result:?}");
    assert_eq!(songs.partial, partial, "{result:?}");
    assert_eq!(details.reason, None, "{result:?}");
}

/// 合わず、理由が `reason` のいずれかであることを確かめる。
#[track_caller]
fn assert_not_aligned(result: &Result, reasons: &[SongMismatch]) {
    assert!(
        matches!(
            result,
            Some((SongAlignment::NotAligned, details))
                if details.reason.is_some_and(|reason| reasons.contains(&reason))
        ),
        "{reasons:?}: {result:?}"
    );
}

/// 違う曲などの「合わない」の理由。
const NO_MATCH: [SongMismatch; 5] = [
    SongMismatch::NoCandidate,
    SongMismatch::LowSimilarity,
    SongMismatch::ShortMatch,
    SongMismatch::Ambiguous,
    SongMismatch::NoOnset,
];

#[test]
fn the_position_of_a_karaoke_with_a_longer_or_shorter_intro_is_found() {
    let intro = backing(RATE, 9, 6.5, BPM, 0);
    let longer = joined(&[&intro, &BACKING]);
    for (karaoke, position) in [
        (&longer[..], 6.5),
        (&BACKING[at(4.0)..], -4.0),
        (&BACKING[..], 0.0),
    ] {
        let result = align(&ORIGINAL, karaoke);
        assert_same_tempo(&result, position, false);
        let (songs, details) = aligned(&result);
        assert_eq!(details.rotation, Some(0), "{details:?}");
        assert!(details.point_count >= 3, "{details:?}");
        assert!(
            details
                .similarity
                .is_some_and(|similarity| (0.65..=1.0).contains(&similarity)),
            "{details:?}"
        );
        assert!(
            details
                .ratio_range
                .is_some_and(|(low, high)| (0.99..=low + 0.02).contains(&high) && low <= 1.01),
            "{details:?}"
        );
        assert!(
            details
                .span
                .is_some_and(|(start, end)| start.0 <= 5.0 && end.0 >= 79.0),
            "{details:?}"
        );
        let simple = align_songs(&ORIGINAL, RATE, karaoke, RATE, &RecordingProgress::new());
        assert_eq!(simple, Some(SongAlignment::Aligned(songs.clone())));
    }
}

#[test]
fn sample_rates_may_differ() {
    let song = with_melody(44_100, &backing(44_100, 1, 80.0, BPM, 0));
    let whole = backing(48_000, 1, 80.0, BPM, 0);
    let longer = joined(&[&backing(48_000, 9, 6.5, BPM, 0), &whole]);
    assert_same_tempo(&align_at(&song, 44_100, &longer, 48_000), 6.5, false);
    assert_same_tempo(
        &align_at(&song, 44_100, &whole[192_000..], 48_000),
        -4.0,
        false,
    );
}

#[test]
fn a_karaoke_in_any_key_gives_the_same_position() {
    let song = &ORIGINAL[..at(60.0)];
    let intro = vec![0.0; at(3.0)];
    for semitones in 0..12 {
        let karaoke = joined(&[&intro, &backing(RATE, 1, 60.0, BPM, semitones)]);
        let result = align(song, &karaoke);
        assert_same_tempo(&result, 3.0, false);
        let (_, details) = aligned(&result);
        assert_eq!(details.rotation, Some(semitones), "{details:?}");
    }
}

/// 原曲の秒 `source` の、点の列で対応した後の秒。 点の間は直線、外は端の区間の傾きで延ばす。
fn mapped(points: &[TimePoint], source: f64) -> f64 {
    let after = points
        .partition_point(|point| point.source.0 < source)
        .clamp(1, points.len() - 1);
    let (a, b) = (points[after - 1], points[after]);
    let slope = (b.mapped.0 - a.mapped.0) / (b.source.0 - a.source.0);
    a.mapped.0 + slope * (source - a.source.0)
}

/// 点の列が契約の条件を満たすことを確かめる。
#[track_caller]
fn assert_contract(points: &[TimePoint]) {
    assert!(points.len() >= 2, "{points:?}");
    assert!(
        points
            .iter()
            .all(|p| p.source.0.is_finite() && p.mapped.0.is_finite()),
        "{points:?}"
    );
    assert!(
        points.windows(2).all(|pair| {
            pair[0].source.0 < pair[1].source.0 && pair[0].mapped.0 < pair[1].mapped.0
        }),
        "{points:?}"
    );
    assert_eq!(points[0].source, points[0].mapped, "{points:?}");
}

/// テンポを `1 / ratio` 倍にした、長さ 80 × `ratio` 秒の伴奏。
fn stretched(ratio: f64) -> Vec<f32> {
    backing(RATE, 1, 80.0 * ratio, BPM / ratio, 0)
}

#[test]
fn a_karaoke_with_another_tempo_gets_points_that_follow_its_beats() {
    for ratio in [0.80, 0.90, 1.25] {
        let result = align(&ORIGINAL, &stretched(ratio));
        let (songs, details) = aligned(&result);
        assert!(!songs.partial, "{ratio}: {result:?}");
        assert!(
            matches!(songs.tempo, SongTempo::Different(_)),
            "{ratio}: {result:?}"
        );
        let SongTempo::Different(points) = &songs.tempo else {
            return;
        };
        assert_contract(points);
        // 拍は 0.5 秒おきで、カラオケでは `ratio` 倍の時刻
        for beat in 0..160 {
            let source = 0.5 * f64::from(beat);
            let found = mapped(points, source) + songs.position.0;
            assert!(
                (found - ratio * source).abs() <= 0.02,
                "{ratio}、{source} 秒: {found} ({points:?})"
            );
        }
        assert!(
            details.ratio_range.is_some_and(|(low, high)| {
                (low - ratio).abs() <= 0.02 && (high - ratio).abs() <= 0.02
            }),
            "{ratio}: {details:?}"
        );
    }
}

#[test]
fn a_tiny_difference_of_speed_is_the_same_tempo() {
    // 点は原曲の 4 秒から 76 秒に置くので、速さの比の 1 との差 × 72 秒がずれの幅になる
    for sign in [1.0, -1.0] {
        let result = align(&ORIGINAL, &stretched(1.0 + sign * 0.04 / 72.0));
        let (songs, _) = aligned(&result);
        assert_eq!(songs.tempo, SongTempo::Same, "{sign}: {result:?}");

        let result = align(&ORIGINAL, &stretched(1.0 + sign * 0.08 / 72.0));
        let (songs, _) = aligned(&result);
        assert!(
            matches!(songs.tempo, SongTempo::Different(_)),
            "{sign}: {result:?}"
        );
        if let SongTempo::Different(points) = &songs.tempo {
            assert_contract(points);
        }
    }
}

#[test]
fn a_tempo_beyond_the_range_does_not_align() {
    for ratio in [0.75, 1.34] {
        assert_not_aligned(&align(&ORIGINAL, &stretched(ratio)), &NO_MATCH);
    }
}

#[test]
fn a_karaoke_without_the_interlude_is_aligned_to_the_longer_side() {
    // (前、間奏、後ろ) の秒と、相対の位置
    for (front, interlude, back, position) in [
        (44.0, 24.0, 50.0, -24.0),
        (48.0, 24.0, 48.0, 0.0),
        (44.0, 8.0, 50.0, -8.0),
        (48.0, 8.0, 48.0, 0.0),
    ] {
        let whole = backing(RATE, 1, front + interlude + back, BPM, 0);
        let karaoke = joined(&[&whole[..at(front)], &whole[at(front + interlude)..]]);
        let result = align(&with_melody(RATE, &whole), &karaoke);
        assert_same_tempo(&result, position, true);
    }
}

#[test]
fn a_tail_of_another_sound_makes_it_partial_below_ninety_percent() {
    // 合う割合は 80 ÷ (80 + 尾の秒)
    for (tail, partial) in [(6.0, false), (14.1, true)] {
        let karaoke = joined(&[&BACKING, &backing(RATE, 9, tail, BPM, 0)]);
        assert_same_tempo(&align(&ORIGINAL, &karaoke), 0.0, partial);
    }
}

#[test]
fn a_different_song_does_not_align() {
    for seed in [11, 12, 13] {
        let karaoke = backing(RATE, seed, 80.0, BPM, 0);
        assert_not_aligned(&align(&ORIGINAL, &karaoke), &NO_MATCH);
    }
}

#[test]
fn thirty_seconds_is_long_enough_and_one_sample_less_is_not() {
    let short_song = with_melody(RATE, &BACKING[..at(30.0)]);
    let long_song = &ORIGINAL[..at(60.0)];
    for (song, karaoke) in [
        (&short_song[..], &BACKING[..at(60.0)]),
        (long_song, &BACKING[..at(30.0)]),
    ] {
        assert_same_tempo(&align(song, karaoke), 0.0, true);
    }
    let one_short = short_song.len() - 1;
    let too_short = [SongMismatch::TooShort];
    assert_not_aligned(
        &align(&short_song[..one_short], &BACKING[..at(60.0)]),
        &too_short,
    );
    assert_not_aligned(&align(long_song, &BACKING[..one_short]), &too_short);
}

#[test]
fn silence_does_not_align() {
    let silent = vec![0.0; at(60.0)];
    let silent_reason = [SongMismatch::Silent];
    assert_not_aligned(&align(&silent, &BACKING), &silent_reason);
    assert_not_aligned(&align(&ORIGINAL, &silent), &silent_reason);
}

#[test]
fn a_loop_of_four_bars_does_not_align_because_it_is_ambiguous() {
    let karaoke = looped(80.0);
    let result = align(&with_melody(RATE, &karaoke), &karaoke);
    assert_not_aligned(&result, &[SongMismatch::Ambiguous]);
    let Some((_, details)) = result else {
        return;
    };
    // 「合わない」でも、そこまでに分かった値が残る
    assert!(
        details.rotation == Some(0)
            && details.span.is_some()
            && details.ratio_range.is_some()
            && details.point_count == 0,
        "{details:?}"
    );
    // ループは 8 秒で、競合はその倍数だけずれた位置
    assert!(
        details.competitor.is_some_and(|competitor| {
            let loops = competitor.position.0 / 8.0;
            competitor.margin < 0.1 && loops.round() != 0.0 && (loops - loops.round()).abs() < 0.05
        }),
        "{details:?}"
    );
}

#[test]
fn a_common_part_of_26_seconds_is_too_little_and_36_seconds_is_enough() {
    // 範囲は共通の部分より少し長くなるので、26 秒は範囲の短さで外れる組 (種 13、14) で確かめる
    let short = common_part(26.0, 13, 14);
    assert_not_aligned(&align(&ORIGINAL, &short), &[SongMismatch::ShortMatch]);
    assert_same_tempo(&align(&ORIGINAL, &common_part(36.0, 11, 12)), -8.0, true);
}

/// 原曲 (`ORIGINAL`) の 20 秒からの `common` 秒が 12 秒からにある、ほかは無関係な音 (種 `before`、
/// `after`) のカラオケ。
fn common_part(common: f64, before: u64, after: u64) -> Vec<f32> {
    joined(&[
        &backing(RATE, before, 12.0, BPM, 0),
        &BACKING[at(20.0)..at(20.0 + common)],
        &backing(RATE, after, 20.0, BPM, 0),
    ])
}

#[test]
fn the_windows_sticking_out_of_a_common_part_do_not_lower_its_similarity() {
    // 80 秒の原曲の 20 秒からの 33 秒が、カラオケの 12 秒からにある。 端の窓は無関係な音にはみ出す
    for seed in [125, 167] {
        let whole = backing(RATE, seed, 80.0, BPM, 0);
        let karaoke = joined(&[
            &backing(RATE, seed + 300, 12.0, BPM, 0),
            &whole[at(20.0)..at(53.0)],
            &backing(RATE, seed + 400, 20.0, BPM, 0),
        ]);
        let result = align(&with_melody(RATE, &whole), &karaoke);
        assert_same_tempo(&result, -8.0, true);
    }
}

#[test]
fn wrong_candidates_at_the_ends_of_a_chain_do_not_lose_the_points_in_the_middle() {
    for common in [34.0, 36.0] {
        let result = align(&ORIGINAL, &common_part(common, 21, 22));
        assert_same_tempo(&result, -8.0, true);
    }
}

/// 長さ 240 秒の、種 1 の伴奏と、その原曲。
static LONG_BACKING: LazyLock<Vec<f32>> = LazyLock::new(|| backing(RATE, 1, 240.0, BPM, 0));
static LONG_ORIGINAL: LazyLock<Vec<f32>> = LazyLock::new(|| with_melody(RATE, &LONG_BACKING));

#[test]
fn a_common_part_of_about_a_minute_in_a_long_song_is_aligned() {
    // 原曲の 80 秒からの `common` 秒が、240 秒のカラオケの 40 秒からにある
    let other = backing(RATE, 11, 240.0, BPM, 0);
    for common in [48.0, 56.0, 64.0] {
        let karaoke = joined(&[
            &other[..at(40.0)],
            &LONG_BACKING[at(80.0)..at(80.0 + common)],
            &other[at(40.0 + common)..],
        ]);
        assert_same_tempo(&align(&LONG_ORIGINAL, &karaoke), -40.0, true);
    }
}

#[test]
fn a_short_version_of_a_long_song_is_aligned_to_its_longer_front() {
    // 後ろの 32 秒を、原曲の 64、180、208 秒から取る
    for back in [64.0, 180.0, 208.0] {
        let karaoke = joined(&[
            &LONG_BACKING[..at(56.0)],
            &LONG_BACKING[at(back)..at(back + 32.0)],
        ]);
        assert_same_tempo(&align(&LONG_ORIGINAL, &karaoke), 0.0, true);
    }
}

#[test]
fn a_different_long_song_does_not_align() {
    let karaoke = backing(RATE, 11, 240.0, BPM, 0);
    assert_not_aligned(&align(&LONG_ORIGINAL, &karaoke), &NO_MATCH);
}

#[test]
fn a_different_song_whose_chords_are_only_partly_alike_does_not_align() {
    // 違う曲でも、和音がときどき重なると、短い続きや点の少ない対応ができる組
    let random = |seed, seconds| backing(RATE, seed, seconds, BPM, 0);
    let diatonic_90 = diatonic(104)[..at(90.0)].to_vec();
    for (name, song, karaoke) in [
        ("ハ長調 4", diatonic(4), diatonic_90),
        ("乱数 17", random(17, 240.0), random(117, 240.0)),
        ("乱数 23", random(23, 240.0), random(123, 240.0)),
        ("乱数 23、90 秒", random(23, 240.0), random(123, 90.0)),
    ] {
        let result = align(&with_melody(RATE, &song), &karaoke);
        // 合わないとしたときも、分かった度合いが残る
        assert!(
            matches!(
                &result,
                Some((SongAlignment::NotAligned, details))
                    if details.reason == Some(SongMismatch::LowSimilarity)
                        && details.similarity.is_some_and(|similarity| similarity < 0.65)
            ),
            "{name}: {result:?}"
        );
    }
}

/// 和音 (根音、3 度、5 度の順) の構成の変え方。
type ChordChange = fn(&mut Vec<f64>);

fn unchanged(_: &mut Vec<f64>) {}

/// 根音の 10 半音か 11 半音上の、7 度の音を足す。
fn with_seventh(chord: &mut Vec<f64>) {
    let is_minor = chord[1] - chord[0] < 3.5;
    chord.push(chord[0] + if is_minor { 10.0 } else { 11.0 });
}

fn without_third(chord: &mut Vec<f64>) {
    chord.remove(1);
}

/// `backing` の和音の構成を `change` で変えた、長さ `seconds` 秒の伴奏。
fn rearranged(seed: u64, seconds: f64, change: ChordChange) -> Vec<f32> {
    let mut spec = AccompanimentSpec::new(RATE, seconds, BPM);
    spec.chords = chords(seed, 0);
    spec.chords.iter_mut().for_each(change);
    spec.chord_gain = 3.0;
    accompaniment(&spec).pcm
}

/// 同じ曲でも度合いが低くなる条件。 (名前、旋律の RMS の伴奏に対する比、カラオケの和音の変え方)
const LESS_ALIKE: [(&str, f64, ChordChange); 3] = [
    ("3 dB 大きい旋律", 1.413, unchanged),
    ("7 度を足したカラオケ", 1.0, with_seventh),
    ("3 度を抜いたカラオケ", 1.0, without_third),
];

#[test]
fn a_whole_song_is_aligned_even_when_the_melody_or_the_chords_make_it_less_alike() {
    for (name, melody_level, change) in LESS_ALIKE {
        let song = with_melody_of(RATE, &BACKING, melody_level);
        let result = align(&song, &rearranged(1, 80.0, change));
        assert_same_tempo(&result, 0.0, false);
        // 一部だけなら合わないとする、低い度合い
        let (_, details) = aligned(&result);
        assert!(
            details
                .similarity
                .is_some_and(|similarity| similarity < 0.65),
            "{name}: {details:?}"
        );
    }
}

#[test]
fn a_different_song_does_not_align_with_a_loud_melody_or_other_chord_tones() {
    // 度合いを見なければ「合う」になる組。 (原曲の種、カラオケの種、秒)
    let pairs = [(1206, 8206, 60.0), (1209, 10209, 45.0), (1219, 10219, 60.0)];
    for ((name, melody_level, change), (song, karaoke, seconds)) in
        LESS_ALIKE.into_iter().zip(pairs)
    {
        let song = with_melody_of(RATE, &backing(RATE, song, seconds, BPM, 0), melody_level);
        let result = align(&song, &rearranged(karaoke, seconds, change));
        assert!(
            matches!(
                &result,
                Some((SongAlignment::NotAligned, details))
                    if details.reason == Some(SongMismatch::LowSimilarity)
            ),
            "{name}: {result:?}"
        );
    }
}

#[test]
fn a_short_different_song_does_not_align_even_if_the_match_covers_all_of_it() {
    // 36 秒の曲では、偶然の続きが曲の 9 割以上になることがある
    for (song, karaoke) in [(1070, 8070), (1093, 8093)] {
        let song = with_melody_of(RATE, &backing(RATE, song, 36.0, BPM, 0), 1.0);
        let result = align(&song, &backing(RATE, karaoke, 36.0, BPM, 0));
        assert!(
            matches!(
                &result,
                Some((SongAlignment::NotAligned, details))
                    if details.reason == Some(SongMismatch::LowSimilarity)
                        && details.span.is_some_and(|(start, end)| end.0 - start.0 >= 32.4)
            ),
            "{karaoke}: {result:?}"
        );
    }
}

/// (和音の種、小節の数) の区間を順に並べた伴奏。 同じ種の区間は、同じ和音の列になる。
fn arranged(sections: &[(u64, usize)]) -> Vec<f32> {
    let list: Vec<Vec<f64>> = sections
        .iter()
        .flat_map(|&(seed, bars)| chords(seed, 0).into_iter().take(bars))
        .collect();
    let mut spec = AccompanimentSpec::new(RATE, 2.0 * list.len() as f64, BPM);
    spec.chords = list;
    spec.chord_gain = 3.0;
    accompaniment(&spec).pcm
}

#[test]
fn a_repeated_section_never_puts_the_song_a_beat_or_a_bar_off() {
    let (a, b, c) = ((1, 16), (2, 8), (3, 12));
    let (verse, chorus, bridge) = ((4, 12), (5, 8), (6, 8));
    // (原曲の区間、1 区間を省いたカラオケの区間、和音が正しく重なる相対の位置)
    let cases: [(&[_], &[_], &[f64]); 2] = [
        (&[a, b, a, c], &[a, a, c], &[0.0, -16.0, 32.0, -48.0]),
        (
            &[verse, chorus, verse, chorus, bridge],
            &[verse, chorus, bridge],
            &[0.0, -40.0],
        ),
    ];
    for (song, karaoke, positions) in cases {
        let song = with_melody(RATE, &arranged(song));
        let result = align(&song, &arranged(karaoke));
        assert!(
            match &result {
                Some((SongAlignment::Aligned(songs), _)) =>
                    positions
                        .iter()
                        .any(|position| (songs.position.0 - position).abs() <= 0.01),
                Some((SongAlignment::NotAligned, _)) => true,
                None => false,
            },
            "{positions:?}: {result:?}"
        );
    }
}

/// 最初の確認の後から、キャンセルを要求する進捗。
#[derive(Default)]
struct CancelAfterFirstCheck(std::cell::Cell<bool>);

impl vox_analysis::AnalysisProgress for CancelAfterFirstCheck {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        self.0.replace(true)
    }
}

#[test]
fn a_cancel_asked_before_the_last_report_returns_none() {
    // 短すぎる音は、途中の段を通らないので、最後の確認だけが受ける
    let progress = CancelAfterFirstCheck::default();
    let result = align_songs(&[], RATE, &[], RATE, &progress);
    assert_eq!(result, None);
}

#[test]
fn non_finite_and_huge_samples_do_not_panic_or_move_the_position() {
    let mut song = ORIGINAL.to_vec();
    let mut karaoke = BACKING.to_vec();
    song[at(10.0)..at(10.3)].fill(f32::NAN);
    song[at(30.0)..at(30.2)].fill(1e38);
    karaoke[at(20.0)..at(20.3)].fill(f32::INFINITY);
    karaoke[at(50.0)..at(50.2)].fill(-1e38);
    karaoke[at(60.0)] = f32::NEG_INFINITY;
    assert_same_tempo(&align(&song, &karaoke), 0.0, false);

    // サンプルレートを変換する道と、大部分が壊れた音でも落ちない
    for rate in [RATE, 48_000] {
        let result = std::panic::catch_unwind(|| align_at(&song, rate, &karaoke, rate));
        assert!(matches!(result, Ok(Some(_))), "{rate}: {result:?}");
    }
    let broken = vec![f32::NAN; at(40.0)];
    assert_not_aligned(&align(&broken, &karaoke), &[SongMismatch::Silent]);
}

#[test]
fn progress_reaches_one_without_decreasing() {
    let different = backing(RATE, 11, 60.0, BPM, 0);
    for (song, karaoke) in [
        (&ORIGINAL[..], &BACKING[..]),
        (&ORIGINAL[..], &different[..]),
        (&ORIGINAL[..at(10.0)], &BACKING[..]),
    ] {
        let progress = RecordingProgress::new();
        let result = align_songs(song, RATE, karaoke, RATE, &progress);
        assert!(result.is_some());
        let reports = progress.reports();
        assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
        assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
        assert!(
            reports.windows(2).all(|pair| pair[0] <= pair[1]),
            "{reports:?}"
        );
    }

    // 段の終わりの値
    let progress = RecordingProgress::new();
    align_songs(&ORIGINAL, RATE, &BACKING, RATE, &progress);
    let reports = progress.reports();
    for end in [0.10, 0.30, 0.50, 0.80, 0.95] {
        assert!(
            reports.iter().any(|&value| (value - end).abs() < 1e-9),
            "{end}: {reports:?}"
        );
    }
}

#[test]
fn cancelling_returns_none() {
    for progress in [
        RecordingProgress::cancelled_from_start(),
        RecordingProgress::cancel_at_fraction(0.2),
        RecordingProgress::cancel_at_fraction(0.6),
        RecordingProgress::cancel_at_fraction(0.9),
    ] {
        let result = align_songs(&ORIGINAL, RATE, &BACKING, RATE, &progress);
        let reports = progress.reports();
        assert_eq!(result, None, "{reports:?}");
        // 最後まで計算せずに止める
        assert!(reports.iter().all(|&value| value < 1.0), "{reports:?}");
    }
    // 短すぎる音でも、キャンセルが先
    let result = align_songs(
        &[],
        RATE,
        &BACKING,
        RATE,
        &RecordingProgress::cancelled_from_start(),
    );
    assert_eq!(result, None);
}

#[test]
fn repeated_runs_agree() {
    let karaoke = stretched(0.90);
    let run = || align(&ORIGINAL, &karaoke);
    let first = run();
    assert!(
        matches!(first, Some((SongAlignment::Aligned(_), _))),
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
fn a_sample_rate_outside_the_range_panics() {
    for (song_rate, karaoke_rate) in [(7999, RATE), (RATE, 384_001)] {
        let result = std::panic::catch_unwind(|| align_at(&[], song_rate, &[], karaoke_rate));
        assert!(result.is_err(), "{song_rate}、{karaoke_rate}");
    }
}

/// 長さ 240 秒の、ハ長調の 6 つの三和音 (C、Dm、Em、F、G、Am) だけを `seed` で並べた伴奏。
/// 違う箇所の和音が似るので、長い曲では、誤った位置の候補が正しい位置と競う。
fn diatonic(seed: u64) -> Vec<f32> {
    diatonic_of(seed, 240.0, BPM)
}

/// `diatonic` の、長さとテンポを指定する形。
fn diatonic_of(seed: u64, seconds: f64, bpm: f64) -> Vec<f32> {
    let triads = [
        [48.0, 52.0, 55.0],
        [50.0, 53.0, 57.0],
        [52.0, 55.0, 59.0],
        [53.0, 57.0, 60.0],
        [55.0, 59.0, 62.0],
        [57.0, 60.0, 64.0],
    ];
    let mut spec = AccompanimentSpec::new(RATE, seconds, bpm);
    spec.chords = noise(seed, 1.0, 200)
        .iter()
        .map(|&x| {
            let degree = ((f64::from(x) + 1.0) * 3.0).floor().min(5.0) as usize;
            triads[degree].to_vec()
        })
        .collect();
    spec.chord_gain = 3.0;
    accompaniment(&spec).pcm
}

#[test]
fn a_shorter_chain_with_another_tempo_is_not_adopted() {
    // 短い版。 一番長い続きは競合に負け、次の続きは、テンポが違う誤った位置 (約 -126 秒) になる
    let whole = diatonic(2);
    let karaoke = joined(&[&whole[..at(56.0)], &whole[at(180.0)..at(212.0)]]);
    let result = align(&with_melody(RATE, &whole), &karaoke);
    assert_not_aligned(&result, &[SongMismatch::Ambiguous]);
}

#[test]
fn a_right_position_is_not_reported_as_another_tempo() {
    // (種、共通の部分の秒)。 原曲の 80 秒からの共通の部分が、カラオケの 40 秒からにある。
    // 点の 1 回目の答えを常に採ると、どれも「テンポが違う」になる
    let results: Vec<Result> = [(2, 48.0), (5, 56.0), (9, 56.0)]
        .into_iter()
        .map(|(seed, common): (u64, f64)| {
            let whole = diatonic(seed);
            let other = diatonic(seed + 100);
            let karaoke = joined(&[
                &other[..at(40.0)],
                &whole[at(80.0)..at(80.0 + common)],
                &other[at(40.0 + common)..],
            ]);
            align(&with_melody(RATE, &whole), &karaoke)
        })
        .collect();
    assert!(
        results.iter().all(|result| matches!(
            result,
            Some((SongAlignment::Aligned(songs), _))
                if (songs.position.0 + 40.0).abs() <= 0.01
                    && songs.tempo == SongTempo::Same
        )),
        "{results:?}"
    );
}

#[test]
fn a_whole_slow_song_with_few_kinds_of_chords_is_aligned() {
    // 1 拍が半分に求められると、正しい位置から 1 拍に満たないずれの位置が競合に数えられる
    let karaoke = diatonic_of(1, 80.0, 80.0);
    let result = align(&with_melody(RATE, &karaoke), &karaoke);
    assert_same_tempo(&result, 0.0, false);
}
