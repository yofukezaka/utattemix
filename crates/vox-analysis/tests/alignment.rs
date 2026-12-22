//! 歌い出しの合う位置の計算のテスト。

mod common;

use common::RecordingProgress;
use vox_analysis::{
    AlignmentPeak, AlignmentSearch, NoAlignment, OnsetEnvelope, ShiftRange, is_worth_moving,
    onset_envelope, search_alignment,
};
use vox_model::Seconds;
use vox_testkit::{AccompanimentSpec, accompaniment, noise, silence};

const SAMPLE_RATE: u32 = 12_000;

struct Song {
    envelope: OnsetEnvelope,
    /// 拍の時刻 (秒)。
    beats: Vec<f64>,
    /// 小節の頭の時刻 (秒)。
    bars: Vec<f64>,
}

fn envelope(pcm: &[f32]) -> OnsetEnvelope {
    let result = onset_envelope(pcm, SAMPLE_RATE, &RecordingProgress::new());
    assert!(result.is_some(), "キャンセルしていないので、結果を返す");
    result.expect("キャンセルしていないので、結果を返す")
}

/// 30 秒、80 BPM (拍の間隔 0.75 秒) の伴奏。
fn song() -> Song {
    let made = accompaniment(&AccompanimentSpec::new(SAMPLE_RATE, 30.0, 80.0));
    assert_eq!((made.beats.len(), made.bars.len()), (40, 10));
    Song {
        envelope: envelope(&made.pcm),
        beats: made.beats,
        bars: made.bars,
    }
}

/// `times` を `offset` 秒ずらした始まりの列。
fn starts(times: &[f64], offset: f64) -> Vec<Seconds> {
    times.iter().map(|time| Seconds(time + offset)).collect()
}

fn range(earliest: f64, latest: f64) -> ShiftRange {
    ShiftRange {
        earliest: Seconds(earliest),
        latest: Seconds(latest),
    }
}

/// 拍を音符の始まり、小節の頭を有声の区間の始まりとして、`offset` 秒ずらして探す。
fn search(song: &Song, offset: f64, range: ShiftRange) -> AlignmentSearch {
    search_alignment(
        &song.envelope,
        &starts(&song.beats, offset),
        &starts(&song.bars, offset),
        range,
    )
}

/// 合う位置があった結果の、最良の位置とほかの候補。
fn found(result: &AlignmentSearch) -> (AlignmentPeak, Vec<AlignmentPeak>) {
    assert!(
        matches!(result, AlignmentSearch::Found { .. }),
        "合う位置がある: {result:?}"
    );
    let AlignmentSearch::Found { best, others } = result else {
        unreachable!("直前で確かめた");
    };
    (*best, others.clone())
}

/// 結果が持つ、すべての位置。
fn peaks_of(result: &AlignmentSearch) -> Vec<AlignmentPeak> {
    match result {
        AlignmentSearch::Found { best, others } => {
            std::iter::once(*best).chain(others.clone()).collect()
        }
        AlignmentSearch::NotFound(NoAlignment::LowFit(peak)) => vec![*peak],
        AlignmentSearch::NotFound(_) => Vec::new(),
    }
}

fn assert_same_bits(actual: AlignmentPeak, expected: AlignmentPeak) {
    assert_eq!(
        (actual.shift.0.to_bits(), actual.fit.to_bits()),
        (expected.shift.0.to_bits(), expected.fit.to_bits()),
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn the_full_range_is_three_hundred_milliseconds_on_both_sides() {
    assert_eq!(ShiftRange::FULL, range(-0.3, 0.3));
}

#[test]
fn starts_shifted_by_a_known_amount_are_returned_to_the_beats() {
    let song = song();
    for offset in [-0.290, -0.100, 0.0, 0.100, 0.290] {
        let (best, _) = found(&search(&song, offset, ShiftRange::FULL));
        assert!(
            (best.shift.0 + offset).abs() <= 0.010,
            "{offset} 秒: {best:?}"
        );
    }
}

#[test]
fn scattered_starts_are_aligned_to_the_average_of_the_scatter() {
    let song = song();
    for seed in [1, 2, 3] {
        let scatter = noise(seed, 0.040, song.beats.len() + song.bars.len());
        let scattered: Vec<Seconds> = song
            .beats
            .iter()
            .chain(&song.bars)
            .zip(&scatter)
            .map(|(time, x)| Seconds(time + 0.1 + f64::from(*x)))
            .collect();
        let (notes, voiced) = scattered.split_at(song.beats.len());
        let average =
            0.1 + scatter.iter().map(|x| f64::from(*x)).sum::<f64>() / scatter.len() as f64;
        let (best, _) = found(&search_alignment(
            &song.envelope,
            notes,
            voiced,
            ShiftRange::FULL,
        ));
        assert!(
            (best.shift.0 + average).abs() <= 0.030,
            "種 {seed}: {best:?}、ばらつきの平均 {average}"
        );
    }
}

#[test]
fn a_position_outside_a_narrowed_range_is_not_returned() {
    let song = song();
    // 合う位置は +100 ms
    let (inside, _) = found(&search(&song, -0.1, range(-0.3, 0.110)));
    assert!((inside.shift.0 - 0.1).abs() <= 0.010, "{inside:?}");
    let outside = search(&song, -0.1, range(-0.3, 0.090));
    for peak in peaks_of(&outside) {
        assert!(
            (-0.3..=0.090).contains(&peak.shift.0),
            "範囲の外: {outside:?}"
        );
    }
}

#[test]
fn a_narrowed_range_returns_the_same_peak_as_the_full_range() {
    let song = song();
    let (full, _) = found(&search(&song, -0.1, ShiftRange::FULL));
    let (narrow, _) = found(&search(&song, -0.1, range(0.05, 0.15)));
    assert_same_bits(narrow, full);
}

#[test]
fn a_range_of_zero_width_returns_only_that_position() {
    let song = song();
    let (full, _) = found(&search(&song, -0.1, ShiftRange::FULL));
    let (best, others) = found(&search(&song, -0.1, range(full.shift.0, full.shift.0)));
    assert_same_bits(best, full);
    assert_eq!(others, []);
    for at in [0.2, 0.0] {
        assert_eq!(
            search(&song, -0.1, range(at, at)),
            AlignmentSearch::NotFound(NoAlignment::NoPeak),
            "{at}"
        );
    }
}

#[test]
#[should_panic(expected = "範囲")]
fn a_reversed_range_panics() {
    let _ = search(&song(), 0.0, range(0.1, -0.1));
}

#[test]
#[should_panic(expected = "範囲")]
fn a_range_without_a_finite_start_panics() {
    let _ = search(&song(), 0.0, range(f64::NAN, 0.1));
}

#[test]
#[should_panic(expected = "範囲")]
fn a_range_without_a_finite_end_panics() {
    let _ = search(&song(), 0.0, range(-0.1, f64::INFINITY));
}

#[test]
fn moving_is_worth_it_from_exactly_thirty_milliseconds() {
    for shift in [0.030, -0.030, 0.3] {
        assert!(is_worth_moving(Seconds(shift)), "{shift}");
    }
    for shift in [0.029_999_9, -0.029_999_9, 0.0] {
        assert!(!is_worth_moving(Seconds(shift)), "{shift}");
    }
}

#[test]
fn starts_unrelated_to_the_accompaniment_do_not_fit() {
    let song = song();
    // 0 秒以上 30 秒未満の一様な乱数
    let random = |seed, count| -> Vec<Seconds> {
        noise(seed, 15.0, count)
            .iter()
            .map(|x| Seconds(15.0 + f64::from(*x)))
            .collect()
    };
    for seed in [1, 2, 3, 4, 5] {
        let result = search_alignment(
            &song.envelope,
            &random(seed, 40),
            &random(seed + 100, 10),
            ShiftRange::FULL,
        );
        assert!(
            matches!(
                result,
                AlignmentSearch::NotFound(NoAlignment::LowFit(_) | NoAlignment::NoPeak)
            ),
            "種 {seed}: {result:?}"
        );
    }
}

#[test]
fn a_silent_karaoke_has_a_flat_envelope() {
    let silent = envelope(&silence(30 * SAMPLE_RATE as usize));
    let times = [Seconds(1.0); 20];
    assert_eq!(
        search_alignment(&silent, &times, &times, ShiftRange::FULL),
        AlignmentSearch::NotFound(NoAlignment::FlatEnvelope)
    );
}

#[test]
fn the_reasons_are_checked_from_the_starts_to_the_envelope() {
    let empty = envelope(&[]);
    let times = [Seconds(1.0); 20];
    let reason = |notes: &[Seconds], voiced: &[Seconds]| {
        search_alignment(&empty, notes, voiced, ShiftRange::FULL)
    };
    assert_eq!(
        reason(&[], &[]),
        AlignmentSearch::NotFound(NoAlignment::TooFewNotes)
    );
    assert_eq!(
        reason(&[], &times),
        AlignmentSearch::NotFound(NoAlignment::TooFewNotes)
    );
    assert_eq!(
        reason(&times, &[]),
        AlignmentSearch::NotFound(NoAlignment::NoVoicedStart)
    );
    assert_eq!(
        reason(&times, &times),
        AlignmentSearch::NotFound(NoAlignment::FlatEnvelope)
    );
}

#[test]
fn twenty_notes_are_enough_and_nineteen_are_not() {
    let song = song();
    let voiced = starts(&song.bars, 0.0);
    let notes = starts(&song.beats, 0.0);
    let (best, _) = found(&search_alignment(
        &song.envelope,
        &notes[..20],
        &voiced,
        ShiftRange::FULL,
    ));
    assert!(best.shift.0.abs() <= 0.010, "{best:?}");
    assert_eq!(
        search_alignment(&song.envelope, &notes[..19], &voiced, ShiftRange::FULL),
        AlignmentSearch::NotFound(NoAlignment::TooFewNotes)
    );
}

#[test]
fn starts_all_outside_the_song_have_no_peak() {
    let song = song();
    assert_eq!(
        search(&song, 100.0, ShiftRange::FULL),
        AlignmentSearch::NotFound(NoAlignment::NoPeak)
    );
    assert_eq!(
        search(&song, -100.0, ShiftRange::FULL),
        AlignmentSearch::NotFound(NoAlignment::NoPeak)
    );
}

#[test]
fn starts_without_a_finite_time_are_the_same_as_starts_outside_the_song() {
    let song = song();
    let with = |extra: [f64; 4]| {
        let mut notes = starts(&song.beats, -0.1);
        let mut voiced = starts(&song.bars, -0.1);
        for time in extra {
            notes.insert(3, Seconds(time));
            voiced.insert(3, Seconds(time));
        }
        found(&search_alignment(
            &song.envelope,
            &notes,
            &voiced,
            ShiftRange::FULL,
        ))
    };
    let (outside, outside_others) = with([1000.0; 4]);
    let (broken, broken_others) = with([f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY]);
    assert_same_bits(broken, outside);
    assert_eq!(broken_others, outside_others);
}

#[test]
fn the_order_of_the_starts_does_not_change_the_result() {
    let song = song();
    let mut notes = starts(&song.beats, -0.1);
    let mut voiced = starts(&song.bars, -0.1);
    // 同じ時刻を含む
    notes.push(notes[7]);
    voiced.push(voiced[2]);
    notes.sort_by(|a, b| a.0.total_cmp(&b.0));
    voiced.sort_by(|a, b| a.0.total_cmp(&b.0));
    let sorted = found(&search_alignment(
        &song.envelope,
        &notes,
        &voiced,
        ShiftRange::FULL,
    ));
    notes.reverse();
    voiced.rotate_left(4);
    let shuffled = found(&search_alignment(
        &song.envelope,
        &notes,
        &voiced,
        ShiftRange::FULL,
    ));
    assert_same_bits(shuffled.0, sorted.0);
    assert_eq!(shuffled.1.len(), sorted.1.len());
    for (a, b) in shuffled.1.iter().zip(&sorted.1) {
        assert_same_bits(*a, *b);
    }
}

#[test]
fn the_same_input_gives_the_same_bits() {
    let song = song();
    let first = found(&search(&song, -0.1, ShiftRange::FULL));
    let second = found(&search(&song, -0.1, ShiftRange::FULL));
    assert_same_bits(second.0, first.0);
    assert_eq!(second.1.len(), first.1.len());
    for (a, b) in second.1.iter().zip(&first.1) {
        assert_same_bits(*a, *b);
    }
}
