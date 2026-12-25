//! まとまりと、手で選んだ細かさの狙う線のテスト (f136 の H3〜H6)。
//!
//! 基本は 48 kHz、120 BPM、起点 0。 16 分の線は 0.125 秒 (6000 フレーム) ごとに並ぶ。 期待値は literal で書く。

use std::collections::BTreeSet;

use crate::{
    BeatResolution, BeatTarget, BeatTargets, Cents, EstimateSettings, FrameCount, FrameOffset,
    Grid, Layered, Note, NoteCluster, NoteId, OutputSpan, Seconds, SourceFrame, SourceRange,
    TargetStatus, TempoSection, TempoSections, TimeSignature, TimingLayers, TrackFrame,
    TrackTimebase, beat_targets, note_clusters,
};

// ---- 治具 ----

fn layer(value: f64) -> Layered<f64> {
    Layered {
        base: value,
        auto: None,
        manual: None,
    }
}

/// 元音源の `[start, end)` の音符。
pub(crate) fn note(start: u64, end: u64) -> Note {
    Note {
        id: NoteId(start + 1),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Layered {
            base: Cents(6900.0),
            auto: None,
            manual: None,
        },
        modulation_scale: layer(1.0),
        drift_scale: layer(1.0),
        gain_db: layer(0.0),
        confidence: 0.75,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(end - start),
            },
            quantize: None,
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

pub(crate) fn muted(mut note: Note) -> Note {
    note.muted = true;
    note
}

/// 手で決めた音符。 手の値は `start` に置く。
pub(crate) fn hand_placed(mut note: Note, start: i64) -> Note {
    note.timing.manual = Some(OutputSpan {
        start: TrackFrame(start),
        len: note.src.len(),
    });
    note
}

/// `start` から 200 ms (短くない) の音符。
pub(crate) fn long_note(start: u64) -> Note {
    note(start, start + 9600)
}

pub(crate) fn grid(bpm: f64) -> Grid {
    let section = TempoSection {
        start: None,
        bpm,
        bar_start: Seconds(0.0),
        on_detected_beats: false,
    };
    let sections = TempoSections::new(vec![section]).expect("区切りの条件を満たす");
    Grid::new(&sections, Seconds(0.0), TimeSignature::FourFour)
}

pub(crate) fn timebase(offset: i64) -> TrackTimebase {
    TrackTimebase::new(48000, FrameOffset(offset))
}

fn run(
    notes: &[Note],
    offset: i64,
    grid: Option<&Grid>,
    resolution: BeatResolution,
) -> BeatTargets {
    let notes: Vec<&Note> = notes.iter().collect();
    let settings = EstimateSettings::default();
    beat_targets(&notes, timebase(offset), grid, resolution, &settings)
}

pub(crate) fn targets(result: &BeatTargets) -> Vec<BeatTarget> {
    result.clusters.iter().map(|found| found.target).collect()
}

/// 120 BPM、開始位置補正 0 で求めた狙い。
fn aimed(notes: &[Note], resolution: BeatResolution) -> Vec<BeatTarget> {
    targets(&run(notes, 0, Some(&grid(120.0)), resolution))
}

pub(crate) fn aim_at(seconds: f64) -> BeatTarget {
    BeatTarget::At(Seconds(seconds))
}

/// 狙う位置の時刻は 1e-9 秒の幅で比べる。
#[track_caller]
pub(crate) fn assert_targets(actual: &[BeatTarget], expected: &[BeatTarget]) {
    let same = actual.len() == expected.len()
        && actual.iter().zip(expected).all(|pair| match pair {
            (BeatTarget::At(a), BeatTarget::At(e)) => (a.0 - e.0).abs() < 1e-9,
            (a, e) => a == e,
        });
    assert!(same, "actual   {actual:?}\nexpected {expected:?}");
}

/// まとまりの (始まり, 終わり, 無音か)。
fn clusters(notes: &[Note], sample_rate: u32) -> Vec<(usize, usize, bool)> {
    let notes: Vec<&Note> = notes.iter().collect();
    note_clusters(&notes, sample_rate)
        .into_iter()
        .map(|NoteCluster { notes, muted }| (notes.start, notes.end, muted))
        .collect()
}

// ---- H3 ----

#[test]
fn h3_without_a_tempo_no_cluster_has_a_line() {
    let notes = [long_note(51000), muted(long_note(96000)), long_note(144000)];
    for resolution in BeatResolution::ALL {
        let result = run(&notes, 0, None, resolution);
        assert_eq!(result.status, TargetStatus::NoTempo);
        assert_eq!(
            targets(&result),
            [BeatTarget::Stay, BeatTarget::NoAim, BeatTarget::Stay]
        );
    }
}

// ---- H4 ----

#[test]
fn h4_the_midpoint_between_two_lines_goes_to_the_later_line() {
    // 1.0 秒と 1.125 秒の中間は 1.0625 秒 (51000 フレーム)
    let cases = [(50999, 1.0), (51000, 1.125), (51001, 1.125)];
    for (start, expected) in cases {
        assert_targets(
            &aimed(&[long_note(start)], BeatResolution::Sixteenth),
            &[aim_at(expected)],
        );
    }
    // 150 BPM の 0.15 秒は 0.1 秒と 0.2 秒の中間だが、f64 の引き算では 0.1 秒の側がわずかに近い
    let result = run(
        &[long_note(7200)],
        0,
        Some(&grid(150.0)),
        BeatResolution::Sixteenth,
    );
    assert_targets(&targets(&result), &[aim_at(0.2)]);
}

#[test]
fn h4_each_resolution_picks_its_nearest_line() {
    let cases = [
        (BeatResolution::Quarter, 57600, 1.0),
        (BeatResolution::Eighth, 57600, 1.25),
        (BeatResolution::EighthTriplet, 57600, 7.0 / 6.0),
        (BeatResolution::Sixteenth, 55200, 1.125),
        (BeatResolution::SixteenthTriplet, 53040, 13.0 / 12.0),
    ];
    for (resolution, start, expected) in cases {
        let result = run(&[long_note(start)], 0, Some(&grid(120.0)), resolution);
        assert_eq!(result.status, TargetStatus::Found);
        assert_targets(&targets(&result), &[aim_at(expected)]);
        assert_eq!(result.clusters[0].confidence, None);
    }
}

#[test]
fn h4_the_nearest_line_is_chosen_in_output_time_for_any_offset() {
    // 元音源の 1.2 秒。 出力時刻は 1.1 秒、1.2 秒、1.3 秒
    let notes = [long_note(57600)];
    let cases = [(-4800, 1.0), (0, 1.0), (4800, 1.5)];
    for (offset, expected) in cases {
        let result = run(&notes, offset, Some(&grid(120.0)), BeatResolution::Quarter);
        assert_targets(&targets(&result), &[aim_at(expected)]);
    }
}

#[test]
fn h4_a_note_with_a_fixed_onset_aims_from_its_new_start() {
    // 発音位置を 1.1 秒に直した音符。 解析した時の位置 (`timing.base`) は 1.4 秒のまま
    let mut fixed = note(52800, 67200);
    fixed.boundaries_edited = true;
    fixed.timing.base.start = TrackFrame(67200);
    assert_targets(
        &aimed(&[fixed], BeatResolution::Sixteenth),
        &[aim_at(1.125)],
    );
}

// ---- H5 ----

#[test]
fn h5_a_note_shorter_than_100_ms_joins_the_note_right_before_it() {
    let first = note(0, 9600);
    // 100 ms (4800 フレーム) ちょうどは短くない
    assert_eq!(
        clusters(&[first.clone(), note(9600, 14400)], 48000),
        [(0, 1, false), (1, 2, false)]
    );
    assert_eq!(
        clusters(&[first.clone(), note(9600, 14399)], 48000),
        [(0, 2, false)]
    );
    // 続く短い音符も入る
    assert_eq!(
        clusters(
            &[
                first.clone(),
                note(9600, 14399),
                note(14399, 19198),
                note(19198, 28798),
            ],
            48000
        ),
        [(0, 3, false), (3, 4, false)]
    );
    // 間が 1 フレームでもあれば切れる
    assert_eq!(
        clusters(&[first, note(9601, 14400)], 48000),
        [(0, 1, false), (1, 2, false)]
    );
}

#[test]
fn h5_the_100_ms_is_measured_in_the_sample_rate_of_the_source() {
    assert_eq!(
        clusters(&[note(0, 8820), note(8820, 13230)], 44100),
        [(0, 1, false), (1, 2, false)]
    );
    assert_eq!(
        clusters(&[note(0, 8820), note(8820, 13229)], 44100),
        [(0, 2, false)]
    );
}

#[test]
fn h5_muted_and_hand_placed_notes_cut_the_cluster_on_both_sides() {
    // 前につながる音符のない短い音符は先頭になる
    assert_eq!(
        clusters(&[note(0, 2400), note(2400, 4800)], 48000),
        [(0, 2, false)]
    );
    // 短い無音の音符は前に入らず、そのすぐ後ろの短い音符は先頭になって、後ろの短い音符を従える
    assert_eq!(
        clusters(
            &[
                note(0, 9600),
                muted(note(9600, 12000)),
                note(12000, 14400),
                note(14400, 16800),
            ],
            48000
        ),
        [(0, 1, false), (1, 2, true), (2, 4, false)]
    );
    // 手で決めた音符も同じ
    assert_eq!(
        clusters(
            &[
                note(0, 9600),
                hand_placed(note(9600, 12000), 9600),
                note(12000, 14400),
                note(14400, 16800),
            ],
            48000
        ),
        [(0, 1, false), (1, 2, false), (2, 4, false)]
    );
}

#[test]
fn h5_a_muted_cluster_has_no_aim_whatever_the_status() {
    let notes = [
        long_note(51000),
        muted(long_note(96000)),
        long_note(144_240),
    ];
    let found = run(&notes, 0, Some(&grid(120.0)), BeatResolution::Sixteenth);
    assert_eq!(found.status, TargetStatus::Found);
    assert_targets(
        &targets(&found),
        &[aim_at(1.125), BeatTarget::NoAim, BeatTarget::Stay],
    );

    let estimated = run(&notes, 0, Some(&grid(120.0)), BeatResolution::Auto);
    assert_eq!(estimated.status, TargetStatus::CannotEstimate);
    assert_eq!(
        targets(&estimated),
        [BeatTarget::Stay, BeatTarget::NoAim, BeatTarget::Stay]
    );
}

// ---- H6 ----

#[test]
fn h6_a_difference_under_10_ms_stays_on_both_sides_of_the_line() {
    // 1 秒、10 秒、600 秒の線。 10 ms は 480 フレーム
    let lines = [(48000_u64, 1.0), (480_000, 10.0), (28_800_000, 600.0)];
    for (frame, seconds) in lines {
        let cases = [
            (frame - 480, aim_at(seconds)),
            (frame - 479, BeatTarget::Stay),
            (frame + 479, BeatTarget::Stay),
            (frame + 480, aim_at(seconds)),
        ];
        for (start, expected) in cases {
            assert_targets(
                &aimed(&[long_note(start)], BeatResolution::Sixteenth),
                &[expected],
            );
        }
    }
}

#[test]
fn h6_only_the_first_note_of_a_cluster_decides() {
    // 先頭は線ちょうど。 後ろの短い音符 (1.1 秒) は線から 25 ms 離れている
    let on_the_line = [note(48000, 52800), note(52800, 55200)];
    assert_targets(
        &aimed(&on_the_line, BeatResolution::Sixteenth),
        &[BeatTarget::Stay],
    );
    // 先頭は 1.0 秒の線から 25 ms。 後ろの短い音符は 1.125 秒の線ちょうど
    let off_the_line = [note(49200, 54000), note(54000, 56400)];
    assert_targets(
        &aimed(&off_the_line, BeatResolution::Sixteenth),
        &[aim_at(1.0)],
    );
    // 先頭が 10 ms の境の両側。 後ろの短い音符は、どちらも 1.125 秒の線から約 15 ms
    let cases = [
        ([note(48479, 53279), note(53279, 55679)], BeatTarget::Stay),
        ([note(48480, 53280), note(53280, 55680)], aim_at(1.0)),
    ];
    for (notes, expected) in cases {
        assert_targets(&aimed(&notes, BeatResolution::Sixteenth), &[expected]);
    }
}

#[test]
fn h6_a_hand_placed_note_gets_the_same_target() {
    // 1.0 秒の線の 479 フレーム後と 480 フレーム後
    for (start, expected) in [(48479, BeatTarget::Stay), (48480, aim_at(1.0))] {
        for note in [long_note(start), hand_placed(long_note(start), 90000)] {
            assert_targets(&aimed(&[note], BeatResolution::Sixteenth), &[expected]);
        }
    }
}

// ---- 音符がない、すべて無音 ----

#[test]
fn an_empty_or_fully_muted_track_has_no_line() {
    let all_muted = [muted(long_note(51000)), muted(long_note(96000))];
    for (notes, expected) in [
        (&[][..], Vec::new()),
        (&all_muted[..], vec![BeatTarget::NoAim; 2]),
    ] {
        let found = run(notes, 0, Some(&grid(120.0)), BeatResolution::Sixteenth);
        assert_eq!(found.status, TargetStatus::Found);
        assert_eq!(targets(&found), expected);

        let estimated = run(notes, 0, Some(&grid(120.0)), BeatResolution::Auto);
        assert_eq!(estimated.status, TargetStatus::CannotEstimate);
        assert_eq!(targets(&estimated), expected);
    }
}
