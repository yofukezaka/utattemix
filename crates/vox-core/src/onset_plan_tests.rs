//! 発音位置の計画のテスト (f123 の O5〜O7・O9〜O11 と、f138 の U3〜U6・U8・U10)。
//!
//! 期待値は literal か、テスト側で始まりを動かした版 (`moved`) を `resolve_time_map` と `resolve_quantized_time_map` で
//! 直接解いて作る。 期待値を作るのに、`onset_plan.rs` と `note_edit.rs` の関数は使わない。
//! `note_edit::move_note_start` は、計画が返したコマンドを版に当てる側 (`applied`・`applied_full`) だけで使う。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use vox_model::{PlacementSolver, SourceRange, TimeMap, resolve_quantized_time_map};

use crate::note_edit::move_note_start;
use crate::null_tests::assert_bit_identical;
use crate::onset_plan::{OnsetPlan, OnsetStep, OnsetStop, plan_onset};
use crate::render_playback_tests::{
    PHRASE_NOTES, PITCH, Rig, column, is_source, measure_f0, median_f0, note, phrases_with, span_of,
};
use crate::segment_planner::range_of;
use crate::split_merge_plan_tests::{
    Layers, Random, SETTLED_AROUND, Song, Span, Spec, T1, assert_around_is_settled,
    assert_starts_settled, both_layers, fixed_songs, frames_of, judge_settled, layers, merge_songs,
    output_span, quantize_value, random_song, settled, spans_of, unsettled_around,
    with_random_quantizes,
};
use crate::test_support::TempDir;
use crate::timing_plan::TimingEdit;
use crate::{
    AnalysisHash, Cents, Command, FrameCount, Note, NoteId, OutputSpan, SourceFrame, TrackId,
    TrackRole,
};

// ---- 治具 ----

/// 解析のフレームの間隔を `hop` にした曲。
fn with_hop(mut song: Song, hop: u32) -> Song {
    let ranges: Vec<(u64, u64)> = song
        .notes
        .iter()
        .map(|note| (note.src.start.0, note.src.end.0))
        .collect();
    song.frames = frames_of(song.source_len, &ranges, &song.unvoiced, hop);
    song
}

/// ホップ 5 の曲。
fn hop5(source_len: u64, specs: &[Spec]) -> Song {
    with_hop(Song::new(source_len, specs), 5)
}

/// A を 100 伸ばしたので、伸ばせない短い c (40。 全体が出だし) が、長さを変えずに後ろへずれている曲。
/// 時間マップは A (1000, 500)、c (1500, 40)、B (1540, 300)。
fn short_carried_song() -> Song {
    hop5(
        3000,
        &[
            (1000, 1400, Some((1000, 500))),
            (1400, 1440, None),
            (1440, 1840, None),
        ],
    )
}

/// `short_carried_song` の c を、出だしより長い 80 にした曲。 出だしより後ろの [1450, 1480) が無声なので、
/// c は伸ばせない。 時間マップは A (1000, 500)、c (1500, 80)、B (1580, 300)。
fn long_carried_song() -> Song {
    let mut song = Song::new(
        3000,
        &[
            (1000, 1400, Some((1000, 500))),
            (1400, 1480, None),
            (1480, 1880, None),
        ],
    );
    song.unvoiced = vec![(1450, 1480)];
    with_hop(song, 5)
}

/// 時間マップが `spans` になる (短い音符が一緒にずれている) ことを確かめた曲。
#[track_caller]
fn carried(song: Song, spans: &[Span]) -> Song {
    assert_eq!(with_hop(song.clone(), 5).spans(), spans);
    song
}

/// 伸ばせない短い音符を挟んで、一緒にずれている曲。
fn carried_songs() -> Vec<Song> {
    vec![
        carried(
            short_carried_song(),
            &[(1000, 500), (1500, 40), (1540, 300)],
        ),
        carried(long_carried_song(), &[(1000, 500), (1500, 80), (1580, 300)]),
        // 短い音符が 2 つ続く
        carried(
            Song::new(
                1100,
                &[
                    (100, 400, Some((100, 350))),
                    (400, 440, None),
                    (440, 480, None),
                    (480, 780, None),
                ],
            ),
            &[(100, 350), (450, 40), (490, 40), (530, 250)],
        ),
        // 後ろの手で決めた音符に引かれる
        carried(
            Song::new(
                1100,
                &[
                    (100, 400, None),
                    (400, 440, None),
                    (440, 740, Some((490, 300))),
                ],
            ),
            &[(100, 350), (450, 40), (490, 300)],
        ),
        // 前の音符と短い間を挟む
        carried(
            Song::new(
                1100,
                &[
                    (100, 400, Some((100, 350))),
                    (410, 450, None),
                    (450, 750, None),
                ],
            ),
            &[(100, 350), (460, 40), (500, 250)],
        ),
    ]
}

fn try_plan(song: &Song, id: u64) -> Option<OnsetPlan> {
    let analysis = song.analysis();
    let m0 = song.time_map();
    song.with_input(|input| {
        plan_onset(
            T1,
            &analysis,
            Arc::clone(&song.frames),
            input,
            &m0,
            NoteId(id),
        )
    })
}

#[track_caller]
fn plan_of(song: &Song, id: u64) -> OnsetPlan {
    let plan = try_plan(song, id);
    assert!(plan.is_some(), "計画が作れない (音符 {id})");
    plan.expect("計画")
}

/// 計画が書く値。
#[derive(Debug, Clone, Default, PartialEq)]
struct Written {
    /// 手の値。
    timings: Vec<(u64, Span)>,
    /// 触る音符の自動の値 (自動の値のないトラックでは空。 内側の `None` は自動の値なし)。
    quantizes: Vec<(u64, Option<Span>)>,
    /// 触らない音符の直す自動の値。
    settled: Vec<(u64, Option<Span>)>,
}

/// (`at`, 書く値 (コマンドがなければ `None`), 止まった理由)。
type Full = (u64, Option<Written>, Option<OnsetStop>);
/// 自動の値のない曲の `Full`。 書く値は手の値だけ。
type Got = (u64, Option<Vec<(u64, Span)>>, Option<OnsetStop>);

/// `step` の結果。 コマンドの中身が `step` と一致することも確かめる。
#[track_caller]
fn full(step: OnsetStep, id: u64) -> Full {
    let at = step.at;
    let written = step.command.map(|command| match command {
        Command::MoveNoteOnset {
            track,
            note,
            at: moved_to,
            timings,
            quantizes,
            settled,
        } => {
            assert_eq!((track, note, moved_to), (T1, NoteId(id), at));
            let span = |span: OutputSpan| (span.start.0, span.len.0);
            let values = |values: Vec<(NoteId, Option<OutputSpan>)>| {
                values
                    .into_iter()
                    .map(|(id, value)| (id.0, value.map(span)))
                    .collect()
            };
            Written {
                timings: timings
                    .into_iter()
                    .map(|(id, value)| (id.0, span(value)))
                    .collect(),
                quantizes: values(quantizes),
                settled: values(settled),
            }
        }
        other => panic!("違うコマンド: {other:?}"),
    });
    (at.0, written, step.stop)
}

/// 自動の値のない曲の `step` の結果。 自動の値を書かないことも確かめる。
#[track_caller]
fn observed(step: OnsetStep, id: u64) -> Got {
    let (at, written, stop) = full(step, id);
    let written = written.map(|written| {
        assert_eq!(
            (written.quantizes, written.settled),
            (Vec::new(), Vec::new())
        );
        written.timings
    });
    (at, written, stop)
}

/// 作りたての計画に `delta` を 1 回渡した結果。
#[track_caller]
fn one_step(song: &Song, id: u64, delta: i64) -> Got {
    observed(plan_of(song, id).step(delta), id)
}

/// 作りたての計画に `delta` を 1 回渡した結果 (自動の値もある曲)。
#[track_caller]
fn one_full(song: &Song, id: u64, delta: i64) -> Full {
    full(plan_of(song, id).step(delta), id)
}

/// 計画が返したコマンドを、`Command::apply_to` が使う `move_note_start` で当てた曲。
#[track_caller]
fn applied(song: &Song, id: u64, got: &Got) -> Song {
    let (at, written, stop) = got.clone();
    let written = written.map(|timings| Written {
        timings,
        ..Written::default()
    });
    applied_full(song, id, &(at, written, stop))
}

/// `applied` の、自動の値も当てるもの。
#[track_caller]
fn applied_full(song: &Song, id: u64, got: &Full) -> Song {
    let (at, written, _) = got;
    assert!(written.is_some(), "コマンドがない: {got:?}");
    let written = written.as_ref().expect("コマンド");
    let timings: Vec<(NoteId, OutputSpan)> = written
        .timings
        .iter()
        .map(|&(id, span)| (NoteId(id), output_span(span)))
        .collect();
    let values = |values: &[(u64, Option<Span>)]| -> Vec<(NoteId, Option<OutputSpan>)> {
        values
            .iter()
            .map(|&(id, value)| (NoteId(id), value.map(output_span)))
            .collect()
    };
    let edited = move_note_start(
        &song.analysis(),
        NoteId(id),
        SourceFrame(*at),
        &timings,
        &values(&written.quantizes),
        &values(&written.settled),
    );
    let edited = edited.expect("適用できるコマンド");
    let mut song = song.clone();
    song.notes = edited
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter().cloned())
        .collect();
    song
}

fn src_of(song: &Song, id: u64) -> (u64, u64) {
    let src = song.notes[song.index(id)].src;
    (src.start.0, src.end.0)
}

/// 値を書かないコマンド。
fn unwritten() -> Option<Vec<(u64, Span)>> {
    Some(Vec::new())
}

// ---- O5 ----

#[test]
fn o5_the_start_goes_to_the_nearest_frame_boundary() {
    let song = hop5(1000, &[(100, 400, None), (400, 700, None)]);
    assert_eq!(one_step(&song, 2, 0), (400, None, None));
    assert_eq!(one_step(&song, 2, 2), (400, None, None));
    assert_eq!(one_step(&song, 2, 3), (405, unwritten(), None));
    assert_eq!(one_step(&song, 2, -2), (400, None, None));
    assert_eq!(one_step(&song, 2, -3), (395, unwritten(), None));
}

#[test]
fn o5_the_middle_of_two_boundaries_goes_later() {
    let song = with_hop(Song::new(1000, &[(100, 400, None), (400, 700, None)]), 4);
    assert_eq!(one_step(&song, 2, 1), (400, None, None));
    assert_eq!(one_step(&song, 2, 2), (404, unwritten(), None));
    assert_eq!(one_step(&song, 2, -2), (400, None, None));
    assert_eq!(one_step(&song, 2, -3), (396, unwritten(), None));
}

#[test]
fn o5_a_previous_note_after_a_gap_is_not_changed() {
    let song = hop5(1000, &[(100, 400, None), (405, 700, None)]);
    let got = one_step(&song, 2, 5);
    assert_eq!(got, (410, unwritten(), None));
    let moved = applied(&song, 2, &got);
    assert_eq!(src_of(&moved, 1), (100, 400));
    assert_eq!(src_of(&moved, 2), (410, 700));
}

#[test]
fn o5_a_joined_previous_note_ends_at_the_new_start() {
    let song = hop5(1000, &[(100, 400, None), (400, 700, None)]);
    let moved = applied(&song, 2, &one_step(&song, 2, -50));
    assert_eq!(src_of(&moved, 1), (100, 350));
    assert_eq!(src_of(&moved, 2), (350, 700));
}

// ---- O6 ----

#[test]
fn o6_stops_before_either_note_becomes_shorter_than_one_frame() {
    let song = hop5(1000, &[(100, 400, None), (400, 700, None)]);
    assert_eq!(one_step(&song, 2, 295), (695, unwritten(), None));
    assert_eq!(
        one_step(&song, 2, 300),
        (695, unwritten(), Some(OnsetStop::NoteTooShort))
    );
    assert_eq!(one_step(&song, 2, -295), (105, unwritten(), None));
    assert_eq!(
        one_step(&song, 2, -300),
        (105, unwritten(), Some(OnsetStop::PreviousNoteTooShort))
    );
}

#[test]
fn o6_stops_at_the_end_of_a_previous_note_after_a_gap_and_then_moves_both() {
    let song = hop5(1000, &[(100, 400, None), (405, 700, None)]);
    let at_end = one_step(&song, 2, -5);
    assert_eq!(at_end, (400, unwritten(), None));
    assert_eq!(
        one_step(&song, 2, -10),
        (400, unwritten(), Some(OnsetStop::PreviousNoteEnd))
    );
    let joined = applied(&song, 2, &at_end);
    let got = one_step(&joined, 2, -5);
    assert_eq!(got, (395, unwritten(), None));
    let moved = applied(&joined, 2, &got);
    assert_eq!(src_of(&moved, 1), (100, 395));
    assert_eq!(src_of(&moved, 2), (395, 700));
}

#[test]
fn o6_the_end_of_the_previous_note_is_a_limit_even_off_the_frame_boundaries() {
    let song = hop5(1000, &[(100, 402, None), (407, 700, None)]);
    // 397 は最も近い境の 395 に丸まり、前の音符の終わり 402 より前なので 402 で止まる
    assert_eq!(
        one_step(&song, 2, -10),
        (402, unwritten(), Some(OnsetStop::PreviousNoteEnd))
    );
}

#[test]
fn o6_stops_at_the_song_start() {
    let song = hop5(1000, &[(100, 400, None), (500, 700, None)]);
    assert_eq!(one_step(&song, 1, -100), (0, unwritten(), None));
    assert_eq!(
        one_step(&song, 1, -105),
        (0, unwritten(), Some(OnsetStop::SongStart))
    );
}

#[test]
fn o6_a_one_frame_note_does_not_move_backward() {
    let song = hop5(1000, &[(100, 400, None), (400, 405, None)]);
    assert_eq!(one_step(&song, 2, 2), (400, None, None));
    assert_eq!(
        one_step(&song, 2, 5),
        (400, None, Some(OnsetStop::NoteTooShort))
    );
}

#[test]
fn o6_a_one_frame_previous_note_does_not_let_the_line_go_forward() {
    let song = hop5(1000, &[(100, 105, None), (105, 400, None)]);
    assert_eq!(
        one_step(&song, 2, -5),
        (105, None, Some(OnsetStop::PreviousNoteTooShort))
    );
}

#[test]
fn o6_huge_movements_stay_inside_the_limits() {
    for manual in [None, Some((400, 300))] {
        let song = hop5(1000, &[(100, 400, None), (400, 700, manual)]);
        let later = one_step(&song, 2, i64::MAX);
        assert_eq!((later.0, later.2), (695, Some(OnsetStop::NoteTooShort)));
        let earlier = one_step(&song, 2, i64::MIN);
        assert_eq!(
            (earlier.0, earlier.2),
            (105, Some(OnsetStop::PreviousNoteTooShort))
        );
    }
}

#[test]
fn o6_no_plan_for_an_unknown_note() {
    let song = hop5(1000, &[(100, 400, None)]);
    assert!(try_plan(&song, 1).is_some());
    assert!(try_plan(&song, 9).is_none());
}

#[test]
fn o6_no_values_are_written_when_the_move_keeps_every_end_without_them() {
    // 手で決めた音符は離れた後ろにある。 触る 2 つは、書かなくても端が保てる
    let song = hop5(
        1400,
        &[
            (100, 400, None),
            (400, 700, None),
            (900, 1200, Some((950, 300))),
        ],
    );
    assert_eq!(one_step(&song, 2, 5), (405, unwritten(), None));
}

// ---- O7: 名前つきの場面 ----

#[test]
fn o7_notes_at_the_minimum_length_stop_the_lines() {
    // A と B は最短の 100。 止まるのは、どちらかが最短を割るため。 手で決めた C を触ると、値の 500 でなく、
    // 今の位置の 550 を基準にした値を書く
    let song = hop5(
        1400,
        &[
            (100, 400, Some((350, 300))),
            (400, 700, None),
            (700, 1000, Some((500, 300))),
        ],
    );
    assert_eq!(song.spans(), vec![(350, 100), (450, 100), (550, 300)]);
    let blocked = Some(OnsetStop::MovesHeardPosition);
    // B の線。 後ろへは B が、前へは A が最短より短くなる
    assert_eq!(one_step(&song, 2, 50), (400, None, blocked));
    assert_eq!(one_step(&song, 2, -50), (400, None, blocked));
    // C の線。 前へは B が最短より短くなる。 後ろへは B が伸びるだけで、C の位置が手の値として書かれる
    assert_eq!(one_step(&song, 3, -50), (700, None, blocked));
    assert_eq!(
        one_step(&song, 3, 500),
        (
            995,
            Some(vec![(2, (450, 395)), (3, (845, 5))]),
            Some(OnsetStop::NoteTooShort)
        )
    );
}

#[test]
fn o7_a_touched_value_is_rewritten_from_the_current_position() {
    // B と C は最短の 100 で、曲の終わりの間は 0。 止まるのは、B か C が最短を割るため。 手で決めた A を
    // 触ると、値の 600 でなく、今の位置の 500 を書く
    let song = hop5(
        1000,
        &[
            (100, 400, Some((600, 300))),
            (400, 700, None),
            (700, 1000, None),
        ],
    );
    assert_eq!(song.spans(), vec![(500, 300), (800, 100), (900, 100)]);
    let blocked = Some(OnsetStop::MovesHeardPosition);
    // B の線。 前へは A の値を書き直すので動かせる。 後ろへは B が最短より短くなる
    assert_eq!(one_step(&song, 2, 50), (400, None, blocked));
    assert_eq!(
        one_step(&song, 2, -500),
        (
            105,
            Some(vec![(1, (500, 5)), (2, (505, 395))]),
            Some(OnsetStop::PreviousNoteTooShort)
        )
    );
    // C の線はどちらにも動かせない
    assert_eq!(one_step(&song, 3, 50), (700, None, blocked));
    assert_eq!(one_step(&song, 3, -50), (700, None, blocked));
}

#[test]
fn o7_a_displaced_note_behind_blocks_both_directions() {
    // A・B と C は、長い間で分かれた別の続く列。 A は長さ 300 のままなので、C は B が最短でも 660 より前に
    // 置けない。 C の値が 600 なら置けずにいて、660 なら置けている
    let song = |value| {
        hop5(
            1600,
            &[
                (100, 400, Some((250, 300))),
                (400, 700, None),
                (800, 1100, Some((value, 300))),
            ],
        )
    };
    let (displaced, placed) = (song(600), song(660));
    for song in [&displaced, &placed] {
        assert_eq!(song.spans(), vec![(250, 300), (550, 100), (660, 300)]);
    }
    let blocked = Some(OnsetStop::MovesHeardPosition);
    // B の線。 後ろへは B が最短より短くなる。 前へは B が最短より長いままだが、C が値の側へ動く
    assert_eq!(one_step(&displaced, 2, 50), (400, None, blocked));
    assert_eq!(one_step(&displaced, 2, -50), (400, None, blocked));
    // C が値の位置に置けていれば、前へは動く
    assert_eq!(one_step(&placed, 2, 50), (400, None, blocked));
    assert_eq!(
        one_step(&placed, 2, -50),
        (350, Some(vec![(1, (250, 250)), (2, (500, 150))]), None)
    );
}

#[test]
fn o7_a_displaced_note_in_front() {
    // [750, 780) は無声なので c は伸ばせず、曲の終わりの間は 0。 A は 300 より後ろに置けない。 A の値が 400
    // なら置けずにいて、300 なら置けている
    let song = |value| {
        let mut song = Song::new(
            780,
            &[
                (100, 400, Some((value, 300))),
                (400, 700, None),
                (700, 780, None),
            ],
        );
        song.unvoiced = vec![(750, 780)];
        with_hop(song, 5)
    };
    let (displaced, placed) = (song(400), song(300));
    for song in [&displaced, &placed] {
        assert_eq!(song.spans(), vec![(300, 300), (600, 100), (700, 80)]);
    }
    // c の線の後ろ。 置けずにいると、c が短くなって空く分だけ A が値の側へ動くので止まる
    assert_eq!(
        one_step(&displaced, 3, 50),
        (700, None, Some(OnsetStop::MovesHeardPosition))
    );
    // 置けていれば、c が 1 フレームになるまで動く
    assert_eq!(one_step(&placed, 3, 50), (750, unwritten(), None));
    assert_eq!(
        one_step(&placed, 3, 500),
        (775, unwritten(), Some(OnsetStop::NoteTooShort))
    );
}

#[test]
fn o7_the_line_stops_where_the_gap_becomes_short_and_does_not_jump_over() {
    // A を前へ動かしてあるので、A と B の間は出力で 40 (元は 20)。 間が 10 以下になると長さを変えられず、
    // 保てない。 間が 0 の 400 はまた保てるが、飛び越えない。 間の中は、直後の 5 フレーム (400〜405) が 1:1 で、
    // 405〜420 が出力の 385〜420 に伸びている。
    let song = Song::new(1000, &[(100, 400, Some((80, 300))), (420, 700, None)]);
    assert_eq!(song.spans(), vec![(80, 300), (420, 280)]);
    let m0 = song.time_map();
    assert!(kept(&song, &m0, 2, 411).is_some());
    assert!(kept(&song, &m0, 2, 410).is_none());
    assert!(kept(&song, &m0, 2, 400).is_some());
    let at_411 = Some(vec![(2, (399, 301))]);
    let blocked = Some(OnsetStop::MovesHeardPosition);
    assert_eq!(one_step(&song, 2, -21), (411, at_411.clone(), None));
    assert_eq!(one_step(&song, 2, -23), (411, at_411.clone(), blocked));
    // -40 は 400 (前の音符の終わり) になり、そこは保てるが、411 の手前で止まる
    assert_eq!(one_step(&song, 2, -40), (411, at_411, blocked));
}

// ---- O7: 総当たり ----

/// テスト側の、始まりを `at` に動かした曲。 つながった前の音符は終わりも `at` にする。 `values` は `manual` に書く値。
fn moved(song: &Song, id: u64, at: u64, values: &[(u64, Span)]) -> Song {
    let index = song.index(id);
    let joined = index > 0 && song.notes[index - 1].src.end == song.notes[index].src.start;
    let end = song.notes[index].src.end.0;
    let previous_start = index.checked_sub(1).map(|at| song.notes[at].src.start.0);
    let mut song = song.clone();
    let mut bounds = |index: usize, start: u64, end: u64| {
        let note: &mut Note = &mut song.notes[index];
        // 触る音符の自動の値は消す
        note.timing.quantize = None;
        note.src = SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        };
        note.timing.base = OutputSpan {
            start: crate::TrackFrame(start as i64),
            len: FrameCount(end - start),
        };
        let id = note.id.0;
        if let Some(&(_, span)) = values.iter().find(|value| value.0 == id) {
            note.timing.manual = Some(output_span(span));
        }
    };
    if let Some(start) = previous_start.filter(|_| joined) {
        bounds(index - 1, start, at);
    }
    bounds(index, at, end);
    song
}

/// `spans` の番号 `first..=index` (つながった前の音符と、押した音符) の外側の端はそのままに、押した音符の始まりを
/// `boundary` にした端。 長さが 0 以下の端ができるなら `None`。
fn with_boundary(spans: &[Span], first: usize, index: usize, boundary: i64) -> Option<Vec<Span>> {
    let mut expected = spans.to_vec();
    let (start, len) = spans[index];
    let end = start + len as i64;
    if boundary >= end {
        return None;
    }
    expected[index] = (boundary, (end - boundary) as u64);
    if first < index {
        let previous_start = spans[first].0;
        if boundary <= previous_start {
            return None;
        }
        expected[first] = (previous_start, (boundary - previous_start) as u64);
    }
    Some(expected)
}

/// design doc の自動の値の段と規則 1〜4 を発音位置に当て、テスト側で動かした版を直接解いて調べる。 保てるなら書く
/// 値を、保てないなら止まった段の理由を返す。
fn direct(song: &Song, m0: &TimeMap, id: u64, at: u64) -> Result<Written, OnsetStop> {
    let hand_placed = song.notes.iter().any(|note| note.timing.manual.is_some());
    if !hand_placed && !song.has_quantize() {
        return Ok(Written::default());
    }
    let index = song.index(id);
    let joined = index > 0 && song.notes[index - 1].src.end == song.notes[index].src.start;
    let first = if joined { index - 1 } else { index };
    let touched: Vec<u64> = song.notes[first..=index]
        .iter()
        .map(|note| note.id.0)
        .collect();

    // 自動の値の段
    let mut quantizes = Vec::new();
    if song.has_quantize() {
        let stopped = OnsetStop::MovesCorrectedPosition;
        let q0 = song.with_input(resolve_quantized_time_map);
        let boundary = q0.output_at(at as f64).round() as i64;
        let expected = with_boundary(&spans_of(&q0), first, index, boundary).ok_or(stopped)?;
        let src_end = song.src(index).1;
        if at >= src_end {
            return Err(stopped);
        }
        for touched in first..=index {
            let (start, end) = if touched == index {
                (at, src_end)
            } else {
                (song.src(touched).0, at)
            };
            let value = quantize_value(expected[touched], start, end);
            quantizes.push((song.notes[touched].id.0, value));
        }
        let version = moved(song, id, at, &[]).quantized(&quantizes);
        if version.quantized_spans() != expected {
            return Err(stopped);
        }
    }
    // 触らない音符の値は、操作の前の版で P1 に合わせる
    let settled = judge_settled(song, &touched);
    let written = |timings| Written {
        timings,
        quantizes: quantizes.clone(),
        settled: settled.clone(),
    };

    // 手の値の段
    if !hand_placed {
        return Ok(written(Vec::new()));
    }
    let stopped = OnsetStop::MovesHeardPosition;
    let boundary = m0.output_at(at as f64).round() as i64;
    let expected = with_boundary(&spans_of(m0), first, index, boundary).ok_or(stopped)?;
    let spans = |values: &[(u64, Span)]| {
        moved(song, id, at, values)
            .quantized(&quantizes)
            .quantized(&settled)
            .spans()
    };
    let hand = song.notes[first..=index]
        .iter()
        .any(|note| note.timing.manual.is_some());
    if !hand && spans(&[]) == expected {
        return Ok(written(Vec::new()));
    }
    let values: Vec<(u64, Span)> = (first..=index)
        .map(|touched| (song.notes[touched].id.0, expected[touched]))
        .collect();
    if spans(&values) == expected {
        Ok(written(values))
    } else {
        Err(stopped)
    }
}

/// `direct` の、保てるかと書く手の値だけ。
fn kept(song: &Song, m0: &TimeMap, id: u64, at: u64) -> Option<Vec<(u64, Span)>> {
    direct(song, m0, id, at).ok().map(|written| written.timings)
}

const HOP: u64 = 5;

/// 最も近い境 (ちょうど中間は後ろ)。
fn nearest(position: f64) -> i64 {
    let lower = (position / HOP as f64).floor();
    let above = position - lower * HOP as f64;
    let steps = if above * 2.0 < HOP as f64 {
        lower
    } else {
        lower + 1.0
    };
    steps as i64 * HOP as i64
}

/// テスト側で 1 つの向きを調べた結果。
struct Walk {
    /// 限界と、限界の理由。 今の位置より内側なら今の位置。
    limit: u64,
    reason: OnsetStop,
    /// 今の位置から限界へ、保てる境が続く最後。
    reached: u64,
    /// `reached` の次の境で保てなかった理由。
    blocked: Option<OnsetStop>,
    /// 途切れた先で、また保てる境の数。
    beyond: usize,
    /// `reached` までの位置で書く値。
    written: HashMap<u64, Written>,
}

fn walk(song: &Song, m0: &TimeMap, id: u64, later: bool) -> Walk {
    let index = song.index(id);
    let src = song.notes[index].src;
    let (start, end) = (src.start.0, src.end.0);
    let previous = index.checked_sub(1).map(|at| song.notes[at].src);
    let (limit, reason) = if later {
        let last = if end >= HOP {
            (end - HOP) / HOP * HOP
        } else {
            0
        };
        (last.max(start), OnsetStop::NoteTooShort)
    } else {
        let (first, reason) = match previous {
            Some(previous) if previous.end.0 == start => (
                (previous.start.0 + HOP).div_ceil(HOP) * HOP,
                OnsetStop::PreviousNoteTooShort,
            ),
            Some(previous) => (previous.end.0, OnsetStop::PreviousNoteEnd),
            None => (0, OnsetStop::SongStart),
        };
        (first.min(start), reason)
    };
    // 今の位置より先の境を、近い順に。 限界が境でなければ、限界も加える
    let mut positions: Vec<u64> = (0..=end / HOP + 1)
        .map(|frame| frame * HOP)
        .filter(|&p| {
            if later {
                start < p && p <= limit
            } else {
                limit <= p && p < start
            }
        })
        .collect();
    if limit != start && limit % HOP != 0 {
        positions.push(limit);
    }
    positions.sort_unstable();
    if !later {
        positions.reverse();
    }
    let mut reached = start;
    let mut blocked = None;
    let mut beyond = 0;
    let mut written = HashMap::new();
    for position in positions {
        match (blocked, direct(song, m0, id, position)) {
            (None, Ok(values)) => {
                reached = position;
                written.insert(position, values);
            }
            (None, Err(stop)) => blocked = Some(stop),
            (Some(_), Ok(_)) => beyond += 1,
            (Some(_), Err(_)) => {}
        }
    }
    Walk {
        limit,
        reason,
        reached,
        blocked,
        beyond,
        written,
    }
}

/// 移動量 `delta` の、テスト側の結果。
fn expected(song: &Song, m0: &TimeMap, id: u64, delta: i64, walks: &[Walk; 2]) -> Full {
    let index = song.index(id);
    let start = song.notes[index].src.start.0;
    if delta == 0 {
        return (start, None, None);
    }
    let output = spans_of(m0)[index].0.saturating_add(delta);
    let target = nearest(m0.source_at(output as f64));
    if target == start as i64 {
        return (start, None, None);
    }
    let later = target > start as i64;
    let walk = &walks[usize::from(later)];
    let goal = if later {
        target.min(walk.limit as i64) as u64
    } else {
        target.max(walk.limit as i64) as u64
    };
    let at = if later {
        goal.min(walk.reached)
    } else {
        goal.max(walk.reached)
    };
    let stop = if target == at as i64 {
        None
    } else if at == goal {
        Some(walk.reason)
    } else {
        Some(walk.blocked.expect("保てなかった境"))
    };
    let written = (at != start).then(|| walk.written[&at].clone());
    (at, written, stop)
}

/// 0、1、-1、2、-2、… の順に、`-before..=after` の移動量を並べる (線を少しずつ動かす順)。
fn outward(before: i64, after: i64) -> impl Iterator<Item = i64> {
    std::iter::once(0).chain((1..=before.max(after)).flat_map(move |d| {
        [(d <= after).then_some(d), (d <= before).then_some(-d)]
            .into_iter()
            .flatten()
    }))
}

/// 境を 1 つずつ調べて、前と後ろの向きで端を保てた最後の位置。
fn reached(song: &Song, id: u64) -> (u64, u64) {
    let m0 = song.time_map();
    let at = |later| walk(song, &m0, id, later).reached;
    (at(false), at(true))
}

#[test]
fn o7_a_carried_note() {
    let blocked = Some(OnsetStop::MovesHeardPosition);
    let previous_short = Some(OnsetStop::PreviousNoteTooShort);
    let short = Some(OnsetStop::NoteTooShort);

    let song = short_carried_song();
    // c の線。 前へは、c が値と違う長さになるのですぐに止まる。 後ろへは c が 1 フレームになるまで
    assert_eq!(reached(&song, 2), (1400, 1435));
    assert_eq!(one_step(&song, 2, -500), (1400, None, blocked));
    assert_eq!(
        one_step(&song, 2, 500),
        (1435, Some(vec![(1, (1000, 535)), (2, (1535, 5))]), short)
    );
    // B の線。 前へは c が 1 フレームになるまで。 後ろへは 1495 の手前まで。 境が B の出だしの終わりを越えると
    // 縮んで写り、c に残る長さが c の最短に足りなくなる
    assert_eq!(reached(&song, 3), (1405, 1490));
    assert_eq!(
        one_step(&song, 3, -500),
        (1405, unwritten(), previous_short)
    );
    assert_eq!(one_step(&song, 3, 500), (1490, unwritten(), blocked));
    // どちらの線も、途切れた先にまた保てる所があるが、含まない
    let m0 = song.time_map();
    for (id, lost, again) in [(2, 1395, 1345), (3, 1495, 1540)] {
        assert!(kept(&song, &m0, id, lost).is_none(), "音符 {id}");
        assert!(kept(&song, &m0, id, again).is_some(), "音符 {id}");
    }

    let song = long_carried_song();
    // c の線。 前の向きでは c が伸びられるようになるので、A が 1 フレームになるまで
    assert_eq!(reached(&song, 2), (1005, 1475));
    assert_eq!(
        one_step(&song, 2, -500),
        (
            1005,
            Some(vec![(1, (1000, 5)), (2, (1005, 575))]),
            previous_short
        )
    );
    assert_eq!(
        one_step(&song, 2, 500),
        (1475, Some(vec![(1, (1000, 575)), (2, (1575, 5))]), short)
    );
    // B の線。 後ろへは B が最短になるまで
    assert_eq!(reached(&song, 3), (1405, 1740));
    assert_eq!(
        one_step(&song, 3, -500),
        (1405, unwritten(), previous_short)
    );
    assert_eq!(
        one_step(&song, 3, 500),
        (
            1740,
            Some(vec![(2, (1500, 280)), (3, (1780, 100))]),
            blocked
        )
    );
}

/// 総当たりの曲。 どれも、解析のフレームの間隔は 5。
fn brute_songs() -> Vec<Song> {
    let mut random = Random(0x0123_4567_89AB_CDEF);
    let mut songs = fixed_songs();
    songs.extend(merge_songs());
    songs.extend((0..60).map(|_| random_song(&mut random)));
    songs.extend(carried_songs());
    songs.into_iter().map(|song| with_hop(song, 5)).collect()
}

#[test]
fn o7_every_movement_matches_the_direct_check() {
    // (まったく動けない、途中で止まる、限界まで動ける) の数。 手で決めた音符がある曲の、音符と向きごと
    let mut counts = (0, 0, 0);
    let mut beyond = 0;
    for (number, song) in brute_songs().iter().enumerate() {
        let m0 = song.time_map();
        let hand = song.notes.iter().any(|note| note.timing.manual.is_some());
        for note in &song.notes {
            let id = note.id.0;
            let walks = [walk(song, &m0, id, false), walk(song, &m0, id, true)];
            let start = note.src.start.0;
            for walk in walks.iter().filter(|walk| hand && walk.limit != start) {
                beyond += walk.beyond;
                if walk.reached == start {
                    counts.0 += 1;
                } else if walk.reached != walk.limit {
                    counts.1 += 1;
                } else {
                    counts.2 += 1;
                }
            }
            let (from, len) = spans_of(&m0)[song.index(id)];
            let mut plan = plan_of(song, id);
            for delta in outward(from + 30, len as i64 + 30) {
                assert_eq!(
                    full(plan.step(delta), id),
                    expected(song, &m0, id, delta, &walks),
                    "曲 {number}、音符 {id}、移動量 {delta}"
                );
            }
            for delta in [-100_000, 100_000] {
                assert_eq!(
                    one_full(song, id, delta),
                    expected(song, &m0, id, delta, &walks),
                    "曲 {number}、音符 {id}、移動量 {delta} を 1 回で"
                );
            }
        }
    }
    assert!(
        counts.0 > 20 && counts.1 > 20 && counts.2 > 20,
        "総当たりが偏っている: {counts:?}"
    );
    assert!(beyond > 0, "途切れた先でまた保てる場面がない");
}

#[test]
fn o7_going_back_from_past_the_limit_gives_the_value_of_the_new_position() {
    for song in brute_songs() {
        for note in &song.notes {
            let id = note.id.0;
            let mut plan = plan_of(&song, id);
            for big in [100_000, -100_000] {
                plan.step(big);
                for delta in [0, big.signum() * 7, -big.signum() * 7] {
                    assert_eq!(
                        observed(plan.step(delta), id),
                        one_step(&song, id, delta),
                        "音符 {id}、{big} の後の {delta}"
                    );
                }
            }
        }
    }
}

// ---- O11 ----

#[test]
fn o11_a_moved_note_keeps_its_ends_and_the_others() {
    // B を後ろへ動かしてある (500 から 600)。 B の出だしの終わりは、元音源の 550
    let song = hop5(
        1600,
        &[
            (100, 400, None),
            (500, 800, Some((600, 300))),
            (1200, 1400, None),
        ],
    );
    assert_eq!(song.spans(), vec![(100, 300), (600, 300), (1200, 200)]);
    for (delta, at, value) in [
        (45, 545, (645, 255)),
        (50, 550, (650, 250)),
        (55, 555, (655, 245)),
        // A との間は出力で 2 倍に伸びているので、10 動かすと元音源では 5
        (-10, 495, (590, 310)),
    ] {
        let got = one_step(&song, 2, delta);
        assert_eq!(got, (at, Some(vec![(2, value)]), None), "移動量 {delta}");
        assert_eq!(
            applied(&song, 2, &got).spans(),
            vec![(100, 300), value, (1200, 200)],
            "移動量 {delta}"
        );
    }
}

#[test]
fn o11_a_note_shrunk_by_its_neighbor_writes_both_values() {
    // A を 50 伸ばしたので、B は後ろへ送られて 250 に縮んでいる。 B の出だしの終わりは、元音源の 1350
    let song = hop5(
        3000,
        &[
            (1000, 1300, Some((1000, 350))),
            (1300, 1600, None),
            (2000, 2300, None),
        ],
    );
    assert_eq!(song.spans(), vec![(1000, 350), (1350, 250), (2000, 300)]);
    for (delta, at, front, back) in [
        (45, 1345, (1000, 395), (1395, 205)),
        (50, 1350, (1000, 400), (1400, 200)),
        (54, 1355, (1000, 404), (1404, 196)),
        (-6, 1295, (1000, 344), (1344, 256)),
    ] {
        let got = one_step(&song, 2, delta);
        assert_eq!(
            got,
            (at, Some(vec![(1, front), (2, back)]), None),
            "移動量 {delta}"
        );
        assert_eq!(
            applied(&song, 2, &got).spans(),
            vec![front, back, (2000, 300)],
            "移動量 {delta}"
        );
    }
}

#[test]
fn o11_a_carried_note_keeps_its_ends_and_the_others() {
    // (音符, 移動量, 境, 書く値, 適用した版の端)。 B の出だしの終わりは、c が短い曲で 1490、長い曲で 1530
    type Case = (u64, i64, u64, Vec<(u64, Span)>, [Span; 3]);
    let short: Vec<Case> = vec![
        (
            2,
            5,
            1405,
            vec![(1, (1000, 505)), (2, (1505, 35))],
            [(1000, 505), (1505, 35), (1540, 300)],
        ),
        (
            2,
            35,
            1435,
            vec![(1, (1000, 535)), (2, (1535, 5))],
            [(1000, 535), (1535, 5), (1540, 300)],
        ),
        (3, -35, 1405, vec![], [(1000, 500), (1500, 5), (1505, 335)]),
        (3, 5, 1445, vec![], [(1000, 500), (1500, 45), (1545, 295)]),
        (3, 50, 1490, vec![], [(1000, 500), (1500, 90), (1590, 250)]),
    ];
    let long: Vec<Case> = vec![
        (
            2,
            -6,
            1395,
            vec![(1, (1000, 494)), (2, (1494, 86))],
            [(1000, 494), (1494, 86), (1580, 300)],
        ),
        (
            2,
            45,
            1445,
            vec![(1, (1000, 545)), (2, (1545, 35))],
            [(1000, 545), (1545, 35), (1580, 300)],
        ),
        (
            2,
            55,
            1455,
            vec![(1, (1000, 555)), (2, (1555, 25))],
            [(1000, 555), (1555, 25), (1580, 300)],
        ),
        (3, -75, 1405, vec![], [(1000, 500), (1500, 5), (1505, 375)]),
        (3, 45, 1525, vec![], [(1000, 500), (1500, 125), (1625, 255)]),
        (3, 50, 1530, vec![], [(1000, 500), (1500, 130), (1630, 250)]),
        (
            3,
            54,
            1535,
            vec![(2, (1500, 134)), (3, (1634, 246))],
            [(1000, 500), (1500, 134), (1634, 246)],
        ),
    ];
    for (song, cases) in [(short_carried_song(), short), (long_carried_song(), long)] {
        for (id, delta, at, written, spans) in cases {
            let got = one_step(&song, id, delta);
            assert_eq!(got, (at, Some(written), None), "音符 {id}、移動量 {delta}");
            assert_eq!(
                applied(&song, id, &got).spans(),
                spans.to_vec(),
                "音符 {id}、移動量 {delta}"
            );
        }
    }
}

// ---- f138: 自動の値を持つ音符 ----

/// 値を `quantizes` の自動の値だけにした `Written`。
fn corrected(quantizes: &[(u64, Option<Span>)]) -> Option<Written> {
    Some(Written {
        quantizes: quantizes.to_vec(),
        ..Written::default()
    })
}

/// 手の値と自動の値を書く `Written`。
fn layered(timings: &[(u64, Span)], quantizes: &[(u64, Option<Span>)]) -> Option<Written> {
    Some(Written {
        timings: timings.to_vec(),
        quantizes: quantizes.to_vec(),
        settled: Vec::new(),
    })
}

/// 版 `song` に手の値がなく、自動の値の開始がすべて P1 と一致し、聞こえる端が `spans` であることを確かめる。
#[track_caller]
fn assert_corrected_spans(song: &Song, spans: &[Span]) {
    assert!(song.notes.iter().all(|note| note.timing.manual.is_none()));
    assert_starts_settled(song);
    assert_eq!(song.quantized_spans(), spans);
    assert_eq!(song.spans(), spans);
}

#[test]
fn u5_moving_the_line_of_a_quantized_note_keeps_every_end() {
    // B の自動の値は 500 を 600 にする。 B の出だしの終わりは、元音源の 550
    let song = hop5(
        1600,
        &[(100, 400, None), (500, 800, None), (1200, 1400, None)],
    )
    .quantized(&[(2, Some((600, 300)))]);
    assert_eq!(song.spans(), vec![(100, 300), (600, 300), (1200, 200)]);
    for (delta, at, value) in [
        (45, 545, (645, 255)),
        (50, 550, (650, 250)),
        (55, 555, (655, 245)),
        // A との間は出力で 2 倍に伸びているので、10 動かすと元音源では 5
        (-10, 495, (590, 310)),
    ] {
        let got = one_full(&song, 2, delta);
        assert_eq!(
            got,
            (at, corrected(&[(2, Some(value))]), None),
            "移動量 {delta}"
        );
        let moved = applied_full(&song, 2, &got);
        assert_eq!(src_of(&moved, 2), (at, 800), "移動量 {delta}");
        assert_corrected_spans(&moved, &[(100, 300), value, (1200, 200)]);
    }
}

#[test]
fn u3_u5_a_joined_front_note_and_a_stretched_neighbor_get_quantizes() {
    // B の自動の値は 1300 を 1350 にする。 値のない A は 50 伸びる
    let song = Song::new(
        3000,
        &[(1000, 1300, None), (1300, 1600, None), (2000, 2300, None)],
    )
    .quantized(&[(2, Some((1350, 300)))]);
    assert_eq!(song.spans(), vec![(1000, 350), (1350, 300), (2000, 300)]);
    // B の線。 つながった前の A にも値を書く
    for (delta, at, front, back) in [
        (10, 1310, (1000, 360), (1360, 290)),
        (-12, 1290, (1000, 338), (1338, 312)),
    ] {
        let got = one_full(&song, 2, delta);
        let written = corrected(&[(1, Some(front)), (2, Some(back))]);
        assert_eq!(got, (at, written, None), "移動量 {delta}");
        let moved = applied_full(&song, 2, &got);
        assert_corrected_spans(&moved, &[front, back, (2000, 300)]);
    }
    // A の線。 押した音符が、隣の補正のために伸びている
    for (delta, at, value) in [(10, 1010, (1010, 340)), (-10, 990, (990, 360))] {
        let got = one_full(&song, 1, delta);
        assert_eq!(
            got,
            (at, corrected(&[(1, Some(value))]), None),
            "移動量 {delta}"
        );
        let moved = applied_full(&song, 1, &got);
        assert_corrected_spans(&moved, &[value, (1350, 300), (2000, 300)]);
    }
    // 伸び縮みが 0 フレーム。 C は元の位置にあるので、値は要らない
    let got = one_full(&song, 3, 5);
    assert_eq!(got, (2005, corrected(&[(3, None)]), None));

    // 伸び縮みが 1 フレーム
    let song = Song::new(3000, &[(1000, 1300, None), (1300, 1600, None)])
        .quantized(&[(2, Some((1301, 300)))]);
    assert_eq!(song.spans(), vec![(1000, 301), (1301, 300)]);
    let got = one_full(&song, 2, 5);
    let written = corrected(&[(1, Some((1000, 306))), (2, Some((1306, 295)))]);
    assert_eq!(got, (1305, written, None));
}

#[test]
fn u3_u5_a_note_past_the_source_end_is_compared_with_the_clipped_src() {
    // B の元の範囲 [400, 1100) は、音源の長さ 1000 を超える
    let song = |quantizes: &[(u64, Option<Span>)]| {
        Song::new(1000, &[(100, 300, None), (400, 1100, None)]).quantized(quantizes)
    };
    // 値のない B を動かすと、聞こえる端は切った後の範囲 [410, 1000) と同じなので、値を書かない
    let plain = song(&[(1, Some((120, 200)))]);
    assert_eq!(plain.spans(), vec![(120, 200), (400, 600)]);
    let got = one_full(&plain, 2, 10);
    assert_eq!(got, (410, corrected(&[(2, None)]), None));
    assert_corrected_spans(&applied_full(&plain, 2, &got), &[(120, 200), (410, 590)]);
    // 値を持つ B は、動かした後の聞こえる端を書く
    let early = song(&[(2, Some((380, 600)))]);
    assert_eq!(early.spans(), vec![(100, 200), (380, 620)]);
    let got = one_full(&early, 2, 40);
    assert_eq!(got, (440, corrected(&[(2, Some((420, 580)))]), None));
    assert_corrected_spans(&applied_full(&early, 2, &got), &[(100, 200), (420, 580)]);
}

#[test]
fn moving_a_line_rewrites_the_unsettled_quantizes_of_untouched_notes() {
    let song = unsettled_around();
    let got = one_full(&song, 3, 5);
    let written = Some(Written {
        quantizes: vec![(2, None), (3, None)],
        settled: SETTLED_AROUND.to_vec(),
        ..Written::default()
    });
    assert_eq!(got, (555, written, None));
    let moved = applied_full(&song, 3, &got);
    assert_around_is_settled(&moved);
    assert_eq!(
        moved.spans(),
        vec![
            (0, 300),
            (400, 155),
            (555, 145),
            (1000, 100),
            (1110, 300),
            (2020, 300)
        ]
    );
}

#[test]
fn u4_moving_the_line_with_both_layers_returns_to_p1_after_a_reset() {
    // A は両方の値を持つ。 B は A の手の値のために縮んでいる
    let stretched = Song::new(3000, &[(1000, 1300, Some((1050, 300))), (1300, 1600, None)])
        .quantized(&[(1, Some((1020, 300)))]);
    assert_eq!(stretched.quantized_spans(), vec![(1020, 280), (1300, 300)]);
    assert_eq!(stretched.spans(), vec![(1050, 300), (1350, 250)]);
    let got = one_full(&stretched, 2, 10);
    let written = layered(
        &[(1, (1050, 310)), (2, (1360, 240))],
        &[(1, Some((1020, 290))), (2, None)],
    );
    assert_eq!(got, (1310, written, None));
    let moved = applied_full(&stretched, 2, &got);
    assert_eq!(moved.spans(), vec![(1050, 310), (1360, 240)]);
    // 「タイミングを元に戻す」と同じく手の値を消すと、操作の前の補正だけの配置を、新しい境で分けた位置になる
    assert_eq!(
        moved.without_manuals().spans(),
        vec![(1020, 290), (1310, 290)]
    );

    // D は値の 1500 に置けず 1550 にいる。 その線を動かす
    let displaced = both_layers();
    assert_eq!(
        displaced.quantized_spans(),
        vec![(1020, 280), (1300, 300), (1600, 300)]
    );
    assert_eq!(
        displaced.spans(),
        vec![(1350, 100), (1450, 100), (1550, 300)]
    );
    let got = one_full(&displaced, 3, 20);
    let written = layered(
        &[(2, (1450, 120)), (3, (1570, 280))],
        &[(2, None), (3, None)],
    );
    assert_eq!(got, (1620, written, None));
    let moved = applied_full(&displaced, 3, &got);
    assert_eq!(moved.spans(), vec![(1350, 100), (1450, 120), (1570, 280)]);
    assert_eq!(
        moved.without_manuals().spans(),
        vec![(1020, 280), (1300, 320), (1620, 280)]
    );
}

#[test]
fn u10_the_stop_tells_which_stage_blocked_the_line() {
    let corrected_stop = Some(OnsetStop::MovesCorrectedPosition);
    let heard_stop = Some(OnsetStop::MovesHeardPosition);
    // B の線を前へ動かすと、縮んでいる A が最短の 100 になる位置で止まる
    let song = |manual, quantize: Option<Span>| {
        Song::new(3000, &[(1000, 1300, None), (1300, 1600, manual)]).quantized(&[(2, quantize)])
    };
    // 自動の値だけ
    let quantized = song(None, Some((1200, 300)));
    assert_eq!(quantized.spans(), vec![(1000, 200), (1200, 300)]);
    let written = corrected(&[(1, Some((1000, 100))), (2, Some((1100, 400)))]);
    assert_eq!(one_full(&quantized, 2, -100), (1133, written.clone(), None));
    assert_eq!(
        one_full(&quantized, 2, -101),
        (1133, written, corrected_stop)
    );
    // 手の値だけ。 配置は同じ
    let manual = song(Some((1200, 300)), None);
    assert_eq!(manual.spans(), vec![(1000, 200), (1200, 300)]);
    let written = layered(&[(1, (1000, 100)), (2, (1100, 400))], &[]);
    assert_eq!(one_full(&manual, 2, -100), (1133, written.clone(), None));
    assert_eq!(one_full(&manual, 2, -101), (1133, written, heard_stop));
    // 両方で、どちらの段も同じ位置で止まる。 先に調べる自動の値の段の理由になる
    let both = song(Some((1200, 300)), Some((1200, 300)));
    let written = layered(
        &[(1, (1000, 100)), (2, (1100, 400))],
        &[(1, Some((1000, 100))), (2, Some((1100, 400)))],
    );
    assert_eq!(one_full(&both, 2, -100), (1133, written.clone(), None));
    assert_eq!(one_full(&both, 2, -101), (1133, written, corrected_stop));
    // 両方で、手の値の段が先の位置 (1133) で、自動の値の段がその向こう (1112) で止まる。 線が止まるのは手の値の段。
    // 自動の値の段でも保てない位置まで動かしても、止まった境の理由のまま
    let tight = song(Some((1200, 300)), Some((1250, 300)));
    let written = layered(
        &[(1, (1000, 100)), (2, (1100, 400))],
        &[(1, Some((1000, 116))), (2, Some((1116, 434)))],
    );
    assert_eq!(one_full(&tight, 2, -100), (1133, written.clone(), None));
    assert_eq!(
        one_full(&tight, 2, -101),
        (1133, written.clone(), heard_stop)
    );
    assert_eq!(one_full(&tight, 2, -300), (1133, written, heard_stop));
    let without_manual = song(None, Some((1250, 300)));
    let (at, _, stop) = one_full(&without_manual, 2, -300);
    assert_eq!((at, stop), (1112, corrected_stop));
}

/// `brute_songs` に乱数の自動の値を足した曲。 補正が値を書いた版の状態に直したものと、直していないもの。
fn quantized_brute_songs() -> Vec<Song> {
    let mut random = Random(0x2468_ACE0_1357_9BDF);
    let mut songs = Vec::new();
    for song in brute_songs() {
        let song = with_random_quantizes(song, &mut random);
        if !song.has_quantize() {
            continue;
        }
        songs.push(settled(song.clone()));
        songs.push(song);
    }
    songs
}

#[test]
fn u6_every_movement_matches_the_direct_check_with_quantizes() {
    // (まったく動けない、途中で止まる、限界まで動ける) の数。 音符と向きごと
    let mut counts = (0, 0, 0);
    // 止まった段の数。 [自動の値の段, 手の値の段]
    let mut stops = [0, 0];
    // 書く値の数。 [手の値あり, 自動の値あり, 触らない音符の直しあり]
    let mut writes = [0, 0, 0];
    let mut beyond = 0;
    // コマンドを当てた版を調べた位置の数
    let mut applied = 0;
    for (number, song) in quantized_brute_songs().iter().enumerate() {
        let m0 = song.time_map();
        for note in &song.notes {
            let id = note.id.0;
            let walks = [walk(song, &m0, id, false), walk(song, &m0, id, true)];
            let start = note.src.start.0;
            for walk in walks.iter().filter(|walk| walk.limit != start) {
                beyond += walk.beyond;
                if walk.reached == start {
                    counts.0 += 1;
                } else if walk.reached != walk.limit {
                    counts.1 += 1;
                } else {
                    counts.2 += 1;
                }
                stops[0] += usize::from(walk.blocked == Some(OnsetStop::MovesCorrectedPosition));
                stops[1] += usize::from(walk.blocked == Some(OnsetStop::MovesHeardPosition));
                for written in walk.written.values() {
                    writes[0] += usize::from(!written.timings.is_empty());
                    writes[1] +=
                        usize::from(written.quantizes.iter().any(|(_, value)| value.is_some()));
                    writes[2] += usize::from(!written.settled.is_empty());
                }
            }
            let (from, len) = spans_of(&m0)[song.index(id)];
            let mut plan = plan_of(song, id);
            // 値を書く位置は、1 回ずつコマンドを当てて、自動の値と置かれた位置の一致も確かめる
            let mut checked = HashSet::new();
            for delta in outward(from + 30, len as i64 + 30) {
                let got = full(plan.step(delta), id);
                assert_eq!(
                    got,
                    expected(song, &m0, id, delta, &walks),
                    "曲 {number} {:?}、音符 {id}、移動量 {delta}",
                    song.contents()
                );
                if got.1.is_some() && checked.insert(got.0) {
                    assert_starts_settled(&applied_full(song, id, &got));
                    applied += 1;
                }
            }
            for delta in [-100_000, 100_000] {
                assert_eq!(
                    one_full(song, id, delta),
                    expected(song, &m0, id, delta, &walks),
                    "曲 {number} {:?}、音符 {id}、移動量 {delta} を 1 回で",
                    song.contents()
                );
            }
        }
    }
    assert!(applied > 1000, "当てた版が少ない: {applied}");
    assert!(
        counts.0 > 20 && counts.1 > 20 && counts.2 > 20,
        "総当たりが偏っている: {counts:?}"
    );
    assert!(
        stops.iter().all(|&count| count > 20),
        "止まる段が偏っている: {stops:?}"
    );
    assert!(
        writes.iter().all(|&count| count > 20),
        "書く値が偏っている: {writes:?}"
    );
    assert!(beyond > 0, "途切れた先でまた保てる場面がない");
}

#[test]
fn u8_undo_and_redo_restore_both_layers_after_moving_a_line() {
    let tmp = TempDir::new("onset-plan-quantized");
    let mut rig = Rig::new(&tmp);
    // 音符 2 ([9600, 14400)) は、自動の値で 480 後ろにいる
    rig.show(phrases_with(|mut note| {
        if note.id == NoteId(2) {
            note.timing.quantize = Some(output_span((10_080, 4_800)));
        }
        note
    }));
    let track = rig.loaded.track;
    // さらに 480 後ろへ手で動かし、両方の値を持たせる
    let plan = rig
        .loaded
        .session
        .plan_timing(track, &[NoteId(2)], TimingEdit::Move);
    let step = plan.expect("計画").step(480);
    assert!(rig.loaded.session.apply(step.command.expect("コマンド")));
    let before = layers(&rig.loaded.session, track);
    let row = |id, quantize, manual, p1, m0| -> Layers { (id, quantize, manual, p1, m0) };
    assert_eq!(
        before[..2],
        [
            row(1, None, None, (4_800, 5_280), (4_800, 5_760)),
            row(
                2,
                Some((10_080, 4_800)),
                Some((10_560, 4_800)),
                (10_080, 4_800),
                (10_560, 4_800)
            ),
        ]
    );

    drag_onset(&mut rig, 2, 480);
    let moved = layers(&rig.loaded.session, track);
    assert_eq!(
        moved[..2],
        [
            row(
                1,
                Some((4_800, 5_760)),
                Some((4_800, 6_240)),
                (4_800, 5_760),
                (4_800, 6_240)
            ),
            row(
                2,
                Some((10_560, 4_320)),
                Some((11_040, 4_320)),
                (10_560, 4_320),
                (11_040, 4_320)
            ),
        ]
    );
    assert_eq!(moved[2..], before[2..]);
    assert!(rig.loaded.session.undo());
    assert_eq!(layers(&rig.loaded.session, track), before);
    assert!(rig.loaded.session.redo());
    assert_eq!(layers(&rig.loaded.session, track), moved);
}

// ---- `PlacementSolver::move_note_start` ----

#[test]
fn moved_solver_has_the_material_of_the_moved_version() {
    let mut random = Random(0x1111_2222_3333_4444);
    // 口に渡す自動の値は別の乱数で作る (曲の作り方を変えない)
    let mut value_random = Random(0x5555_6666_7777_8888);
    let mut songs = fixed_songs();
    songs.extend(merge_songs());
    songs.extend((0..80).map(|_| random_song(&mut random)));
    // 音符の半分に自動の値を持たせる
    for song in &mut songs {
        for note in &mut song.notes {
            let offset = random.pick(&[None, None, Some(-60i64), Some(60)]);
            note.timing.quantize = offset.map(|offset| {
                let start = note.src.start.0 as i64 + offset;
                output_span((start, note.src.end.0 - note.src.start.0))
            });
        }
    }
    // (間が 0、10 以下、11 以上) になった位置の数
    let mut gaps = (0, 0, 0);
    // 自動の値で配置が `src` と違った位置の数
    let mut moved_homes = 0;
    // 渡した自動の値で押した音符の配置が `src` と違った位置の数と、間のある前の音符の値を渡した位置の数
    let (mut given_homes, mut given_apart) = (0, 0);
    for (number, song) in songs.iter().enumerate() {
        let solver = song.with_input(PlacementSolver::new).expect("順に並ぶ");
        for (index, note) in song.notes.iter().enumerate() {
            let previous = index.checked_sub(1).map(|at| song.notes[at].src);
            let previous_end = previous.map_or(0, |src| src.end.0);
            let joined = previous.is_some_and(|src| src.end == note.src.start);
            let lowest = match previous {
                Some(src) if joined => src.start.0 + 1,
                _ => previous_end,
            };
            let end = note.src.end.0;
            // 細かく調べる境 (下限、間 0・10・11、上限) と、その他の飛び飛びの位置
            let near = [
                lowest,
                previous_end,
                previous_end + 10,
                previous_end + 11,
                note.src.start.0,
                end - 1,
            ];
            let positions: HashSet<u64> = near
                .into_iter()
                .chain((lowest..end).step_by(7))
                .filter(|&p| lowest <= p && p < end)
                .collect();
            for at in positions {
                // 渡す自動の値は、動かした後の `src` から始まりをずらすか、なし
                let mut given = |start: u64, end: u64| {
                    let offset = value_random.pick(&[None, Some(-60i64), Some(60)]);
                    offset.map(|offset| output_span((start as i64 + offset, end - start)))
                };
                let front = previous.and_then(|src| given(src.start.0, at));
                let pressed = given(at, end);
                let got = song.with_input(|input| {
                    solver.move_note_start(index, SourceFrame(at), input, [front, pressed])
                });
                let mut expected_song = moved(song, note.id.0, at, &[]);
                expected_song.notes[index].timing.quantize = pressed;
                if joined {
                    expected_song.notes[index - 1].timing.quantize = front;
                }
                let expected = expected_song
                    .with_input(PlacementSolver::new)
                    .expect("順に並ぶ");
                assert!(got.is_some(), "曲 {number}、番号 {index}、位置 {at}");
                let got = got.expect("口");
                assert_eq!(
                    (got.notes(), got.gaps(), got.home()),
                    (expected.notes(), expected.gaps(), expected.home()),
                    "曲 {number}、番号 {index}、位置 {at}"
                );
                assert_eq!(got.home().len(), got.notes().len());
                given_homes += usize::from(
                    pressed.is_some()
                        && u64::try_from(got.home()[index].start.0)
                            != Ok(got.notes()[index].src.start.0),
                );
                given_apart += usize::from(!joined && front.is_some());
                moved_homes += usize::from(
                    got.home()
                        .iter()
                        .zip(got.notes())
                        .any(|(home, note)| u64::try_from(home.start.0) != Ok(note.src.start.0)),
                );
                if index > 0 {
                    match got.gaps()[index].len {
                        0 => gaps.0 += 1,
                        1..=10 => gaps.1 += 1,
                        _ => gaps.2 += 1,
                    }
                }
            }
        }
    }
    assert!(
        gaps.0 > 100 && gaps.1 > 100 && gaps.2 > 100,
        "間の長さが偏っている: {gaps:?}"
    );
    assert!(moved_homes > 100, "自動の値で動く曲が少ない: {moved_homes}");
    assert!(
        given_homes > 100 && given_apart > 100,
        "渡した自動の値が偏っている: {given_homes} {given_apart}"
    );
}

#[test]
fn moved_solver_refuses_positions_outside_the_two_notes() {
    let song = Song::new(
        1000,
        &[(100, 400, None), (400, 700, None), (800, 900, None)],
    );
    let solver = song.with_input(PlacementSolver::new).expect("順に並ぶ");
    let accepts = |index: usize, at: u64| {
        song.with_input(|input| solver.move_note_start(index, SourceFrame(at), input, [None, None]))
            .is_some()
    };
    // つながった前の音符の始まりより後ろ、自分の終わりより前
    assert!(!accepts(1, 100));
    assert!(accepts(1, 101));
    assert!(accepts(1, 699));
    assert!(!accepts(1, 700));
    // 間のある前の音符の終わりから
    assert!(!accepts(2, 699));
    assert!(accepts(2, 700));
    // 最初の音符は曲の頭から
    assert!(accepts(0, 0));
    // ない音符、解析のフレームの値がない
    assert!(!accepts(3, 850));
    let without_frames = song.with_input(|input| {
        let input = vox_model::TimeMapInput {
            frames: None,
            ..input.clone()
        };
        solver.move_note_start(1, SourceFrame(300), &input, [None, None])
    });
    assert!(without_frames.is_none());
}

// ---- `Session` を通す ----

#[test]
fn o6_session_plan_needs_frames_and_a_cover_vocal_note() {
    let tmp = TempDir::new("onset-plan");
    let mut rig = Rig::new(&tmp);
    rig.show(phrases_with(|note| note));
    let track = rig.loaded.track;
    let session = &mut rig.loaded.session;
    assert!(session.plan_onset(track, NoteId(2)).is_some());
    assert!(session.plan_onset(track, NoteId(99)).is_none());
    assert!(session.plan_onset(TrackId(99), NoteId(2)).is_none());
    assert!(session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source: rig.source,
        name: "k".to_string(),
    }));
    let karaoke = session.document().tracks()[1].id;
    assert!(session.plan_onset(karaoke, NoteId(2)).is_none());
    rig.show_analysis(AnalysisHash([9; 32]), phrases_with(|note| note));
    assert!(rig.loaded.session.plan_onset(track, NoteId(2)).is_none());
}

/// `Session` の計画で、音符 `id` の始まりを `delta` 動かすコマンドを、ドラッグと同じくトランザクションで当てる。
#[track_caller]
fn drag_onset(rig: &mut Rig, id: u64, delta: i64) {
    let track = rig.loaded.track;
    let session = &mut rig.loaded.session;
    let plan = session.plan_onset(track, NoteId(id));
    assert!(plan.is_some(), "計画が作れない");
    let step = plan.expect("計画").step(delta);
    assert_eq!(step.stop, None);
    assert!(step.command.is_some(), "コマンドがない");
    assert!(session.begin_transaction());
    session.update_transaction_from_base(step.command.expect("コマンド"));
    assert!(session.commit_transaction());
}

#[test]
fn o9_moving_a_line_without_sound_edits_keeps_playing_the_source() {
    let tmp = TempDir::new("onset-plan");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    rig.show(phrases_with(|note| note));
    drag_onset(&mut rig, 2, 480);
    rig.settle();

    let moved: Vec<(u64, u64)> = rig.loaded.session.document().tracks()[0]
        .analysis
        .as_ref()
        .expect("解析結果")
        .phrases[0]
        .notes()
        .iter()
        .map(|note| (note.src.start.0, note.src.end.0))
        .collect();
    assert_eq!(moved, vec![(4_800, 10_080), (10_080, 14_400)]);
    assert_eq!(rig.started(), 0);
    let segments = column(&rig.loaded.session);
    assert_eq!(segments.len(), 1);
    assert_eq!(range_of(&segments[0]), span_of(0, 48_000));
    assert!(is_source(&segments[0]));
    let samples = rig.samples.clone();
    rig.assert_plays(100, &samples, "線を動かした後");
}

/// 音符 `id` を無音にして、中心音高を 100 セント上げる。
fn muted_and_raised(id: u64) -> impl Fn(Note) -> Note {
    move |mut note| {
        if note.id == NoteId(id) {
            note.muted = true;
            note.center.manual = Some(Cents(note.center.base.0 + 100.0));
        }
        note
    }
}

#[test]
fn o10_the_range_of_an_edit_follows_the_new_start() {
    let tmp = TempDir::new("onset-plan");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    rig.show(phrases_with(muted_and_raised(2)));
    rig.wait_jobs_finished();

    // 音符 2 ([9600, 14400)) の始まりを 2400 後ろへ
    let (old, new) = (PHRASE_NOTES[0][1].1 as usize, 12_000);
    drag_onset(&mut rig, 2, (new - old) as i64);
    rig.wait_jobs_finished();
    let out = rig.loaded.play_from_the_start(100, 0).left;
    let silent = |range: std::ops::Range<usize>| out[range].iter().all(|sample| *sample == 0.0);
    // もとは無音だった [9600, 12000) は鳴り、新しい範囲は無音 (端は 5 ms のフェード)
    assert!(!silent(old + 480..new - 480), "もとの範囲が無音のまま");
    assert!(silent(new + 240..14_400 - 240), "新しい範囲が無音でない");

    // 音高の値は、どの層も変わらない
    let analysis = rig.loaded.session.document().tracks()[0].analysis.clone();
    let notes = analysis.expect("解析結果").phrases[0].notes().to_vec();
    assert_eq!(notes[0].center, note(1, 4_800, 9_600).center);
    assert_eq!(
        notes[1].center,
        muted_and_raised(2)(note(2, 9_600, 14_400)).center
    );
    assert!(notes[1].muted);
    assert_eq!(notes[1].src, span_of(new as u64, 14_400));
}

// 無音にしない音符の、音高と揺れの編集。 音符 2 だけを編集する。 動かした後の区間は、境のつなぎ (前後 50 ms まで)
// の外か、ほぼ外で比べる。 動かす前の区間はもとの境のつなぎの中にあるので、しきい値を緩くしている。

/// 音符 2 の中心音高を 100 セント上げる。
fn raised_second(mut note: Note) -> Note {
    if note.id == NoteId(2) {
        note.center.manual = Some(Cents(PITCH + 100.0));
    }
    note
}

/// 音符 2 の揺れの倍率を 0 にする。 解析の中心音高を音源より 100 セント低くしておくので、揺れを 0 にすると
/// 100 セント下がる。
fn flattened_second(mut note: Note) -> Note {
    if note.id == NoteId(2) {
        note.center.base = Cents(PITCH - 100.0);
        note.modulation_scale.manual = Some(0.0);
    }
    note
}

/// `modify` の版をレンダリングし、音符 2 の始まりを `delta` 動かした前と後の出力を返す。
fn play_around_a_move(modify: fn(Note) -> Note, delta: i64) -> (Rig, Vec<f32>, Vec<f32>) {
    let tmp = TempDir::new("onset-plan");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    rig.show(phrases_with(modify));
    rig.wait_jobs_finished();
    let before = rig.loaded.play_from_the_start(100, 0).left;
    drag_onset(&mut rig, 2, delta);
    rig.wait_jobs_finished();
    let after = rig.loaded.play_from_the_start(100, 0).left;
    (rig, before, after)
}

/// `range` の F0 の中央値が、音源の音高から何セント離れているか。
#[track_caller]
fn shift_in(samples: &[f32], range: (usize, usize)) -> f64 {
    median_f0(&measure_f0(samples), range.0, range.1) - PITCH
}

/// 音符 2 の始まりを 9600 から 12480 へ。 [9600, 11040] は音符 1 に移るので、音源のままに戻る。 `cents` は編集で
/// 音高が変わる量。
#[track_caller]
fn assert_a_later_start_restores_the_source(modify: fn(Note) -> Note, cents: f64) {
    let (rig, before, after) = play_around_a_move(modify, 2_880);
    assert!(
        shift_in(&before, (9_600, 11_040)) * cents.signum() > 40.0,
        "動かす前から編集が効いていない"
    );
    assert_bit_identical(
        &after[9_600..11_040],
        &rig.samples[9_600..11_040],
        "音符 2 から外れた区間",
    );
    // 新しい範囲には、編集が効いたまま
    let kept = shift_in(&after, (13_200, 14_160));
    assert!((kept - cents).abs() < 25.0, "新しい範囲の音高: {kept}");
}

/// 音符 2 の始まりを 9600 から 7200 へ。 [8400, 9600] は音符 2 に移るので、編集が効く。
#[track_caller]
fn assert_an_earlier_start_extends_the_edit(modify: fn(Note) -> Note, cents: f64) {
    let (rig, before, after) = play_around_a_move(modify, -2_400);
    let was = shift_in(&before, (8_400, 9_600));
    assert!(was * cents.signum() < 60.0, "動かす前の音高: {was}");
    assert!(
        after[8_400..9_600] != rig.samples[8_400..9_600],
        "加わった区間が音源のまま"
    );
    let now = shift_in(&after, (8_400, 9_600));
    assert!((now - cents).abs() < 15.0, "加わった区間の音高: {now}");
}

#[test]
fn o10_a_later_start_takes_the_pitch_edit_off_the_range_it_leaves() {
    assert_a_later_start_restores_the_source(raised_second, 100.0);
}

#[test]
fn o10_an_earlier_start_puts_the_pitch_edit_on_the_range_it_gains() {
    assert_an_earlier_start_extends_the_edit(raised_second, 100.0);
}

#[test]
fn o10_a_later_start_takes_the_modulation_edit_off_the_range_it_leaves() {
    assert_a_later_start_restores_the_source(flattened_second, -100.0);
}

#[test]
fn o10_an_earlier_start_puts_the_modulation_edit_on_the_range_it_gains() {
    assert_an_earlier_start_extends_the_edit(flattened_second, -100.0);
}

// ---- 速さ ----

/// くっついた 2 音符の組を、間 100 で並べた曲。 すべての音符が手の値を持ち、値は元の位置より 10 後ろ。
fn long_song(count: u64, len_of: impl Fn(u64) -> u64) -> Song {
    let mut cursor = 1000;
    let mut specs: Vec<Spec> = Vec::new();
    for index in 0..count {
        if index % 2 == 0 {
            cursor += 100;
        }
        let len = len_of(index);
        specs.push((cursor, cursor + len, Some((cursor as i64 + 10, len))));
        cursor += len;
    }
    hop5(cursor + 1000, &specs)
}

#[test]
#[ignore = "速さの計測。 --release で実行する"]
fn measure_onset_plan_with_3000_notes() {
    // 動かすのは中ほどの組の後ろの音符。 この組だけ長くして、200 境 (1000 フレーム) を動かせるようにする
    let manual = long_song(3000, |index| {
        if index == 1500 || index == 1501 {
            1500
        } else {
            300
        }
    });
    // すべての音符が、手の値と同じ位置の自動の値も持つ曲と、自動の値だけを持つ曲
    let mut both = manual.clone();
    for note in &mut both.notes {
        note.timing.quantize = note.timing.manual;
    }
    let mut quantized = both.clone();
    for note in &mut quantized.notes {
        note.timing.manual = None;
    }
    for (label, song) in [
        ("手の値", &manual),
        ("両方の値", &both),
        ("自動の値", &quantized),
    ] {
        measure_onset_plan(label, song);
    }
}

fn measure_onset_plan(label: &str, song: &Song) {
    let id = 1502;
    let start = song.notes[song.index(id)].src.start.0;
    let analysis = song.analysis();
    let m0 = song.time_map();
    let mut created = Vec::new();
    let mut first = Vec::new();
    let mut stepped = Vec::new();
    let mut again = Vec::new();
    for _ in 0..10 {
        let began = Instant::now();
        let plan = song.with_input(|input| {
            plan_onset(
                T1,
                &analysis,
                Arc::clone(&song.frames),
                input,
                &m0,
                NoteId(id),
            )
        });
        created.push(began.elapsed());
        let mut plan = plan.expect("計画");
        // 1 境だけ
        let began = Instant::now();
        let step = plan.step(5);
        first.push(began.elapsed());
        assert_eq!((step.at.0, step.stop), (start + 5, None), "{label}");
        let began = Instant::now();
        let step = plan.step(1000);
        stepped.push(began.elapsed());
        assert_eq!((step.at.0, step.stop), (start + 1000, None), "{label}");
        assert!(step.command.is_some());
        // 調べ済みの位置へ戻る
        let began = Instant::now();
        let step = plan.step(500);
        again.push(began.elapsed());
        assert_eq!((step.at.0, step.stop), (start + 500, None), "{label}");
    }
    for times in [&mut created, &mut first, &mut stepped, &mut again] {
        times.sort();
    }
    eprintln!(
        "3000 音符 ({label}): 計画を作る 中央値 {:?}、1 境を進む step 中央値 {:?}、残り 199 境を 1 回で 中央値 {:?}・最大 {:?}、調べ済みへ戻る 中央値 {:?}",
        created[5], first[5], stepped[5], stepped[9], again[5]
    );
}
