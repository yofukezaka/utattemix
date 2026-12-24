//! 本体と右端の左右のドラッグ (開始位置と長さの変更) の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f121-timing-drag.md` の検証項目 D1〜D4、D6〜D10、D14)。
//!
//! 場面は `app_tests/time_map_view.rs` と同じ (48000 Hz、音源 10 秒、100 px/秒、ホップ 240)。 1 px = 10 ms = 480 フレーム。
//! 時刻は ms で書き、48 を掛けてフレームにする。 位置は右の領域の左上から測った px で書き、中心 6000 セントの音符の
//! 本体は y 33.5〜49.5 (中心 41.5)。 解析のフレームは、音符の範囲が有声、ほかは無音。

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::Event;
use vox_core::{AnalysisFrames, Cents, FakeOutput, Note, NoteId, PitchMarks, SourceFrame, TimeMap};

use super::audio::{read_left, speakers};
use super::note_selection::{at, ids};
use super::time_map_view::{
    assert_bodies, attached_scene, curve_xs, manual_line_ranges, moved, peak_scene, peak_xs, scene,
    voiced_at,
};
use super::vocal_editor::{RATE, SCROLL_NOTCHES, near, note, note_fill};
use super::*;

/// 音符の本体の中心の y (6000 セント)。
const BODY_Y: f32 = 41.5;
/// 1 半音の高さ (px)。
const SEMITONE_PX: f32 = 19.0;

/// ms をフレーム (48000 Hz) にする。
const fn frames_of_ms(ms: i64) -> i64 {
    ms * 48
}

/// 元の位置が `[start_ms, end_ms)` の、中心 6000 セントの音符。
fn timed(id: u64, start_ms: i64, end_ms: i64) -> Note {
    note(
        id,
        frames_of_ms(start_ms),
        frames_of_ms(end_ms - start_ms) as u64,
        6000.0,
        1.0,
    )
}

/// `timed` に、開始位置と長さの手の値を持たせた音符。
fn hand(made: Note, start_ms: i64, len_ms: i64) -> Note {
    moved(made, frames_of_ms(start_ms), frames_of_ms(len_ms) as u64)
}

/// `ranges` (ms) が有声の解析のフレーム (1 フレーム = 5 ms)。
fn voiced(ranges: &[(usize, usize)]) -> AnalysisFrames {
    let frames: Vec<(usize, usize)> = ranges
        .iter()
        .map(|&(start, end)| (start / 5, end / 5))
        .collect();
    voiced_at(&frames)
}

/// 期待する (開始, 長さ)。 ms で書く。
fn span(start_ms: i64, len_ms: i64) -> Option<(i64, u64)> {
    Some((frames_of_ms(start_ms), frames_of_ms(len_ms) as u64))
}

/// 音符 1 つ (1000〜1300 ms。 x 100〜130) の場面。
fn lone(label: &str) -> Fixture {
    scene(
        label,
        vec![timed(1, 1000, 1300)],
        Some(voiced(&[(1000, 1300)])),
    )
}

/// 音符 `id` (今の版。 ドラッグの間は仮の版)。
#[track_caller]
fn note_of(fixture: &Fixture, id: u64) -> Note {
    let track = &fixture.session().document().tracks()[0];
    let found = track.analysis.as_ref().and_then(|analysis| {
        analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .find(|note| note.id == NoteId(id))
            .cloned()
    });
    assert!(found.is_some(), "音符 {id} がある");
    found.expect("音符")
}

/// 音符 `id` の開始位置と長さの手の値 (フレーム)。
#[track_caller]
fn timing_of(fixture: &Fixture, id: u64) -> Option<(i64, u64)> {
    note_of(fixture, id)
        .timing
        .manual
        .map(|span| (span.start.0, span.len.0))
}

#[track_caller]
fn center_of(fixture: &Fixture, id: u64) -> Option<Cents> {
    note_of(fixture, id).center.manual
}

/// 今の版の時間マップ。
#[track_caller]
fn time_map(fixture: &Fixture) -> Arc<TimeMap> {
    fixture
        .session()
        .time_map(fixture.track_id(0))
        .expect("時間マップ")
}

/// 時間マップが解決した音符 `id` の (開始, 長さ)。
#[track_caller]
fn resolved(fixture: &Fixture, id: u64) -> Option<(i64, u64)> {
    time_map(fixture)
        .note(NoteId(id))
        .map(|note| (note.span.start.0, note.span.len.0))
}

impl Fixture {
    /// `from` を押し、`points` へ順に 1 フレームずつ動かして、最後の点で離す。 位置は右の領域の px。
    fn drag_notes(&mut self, from: (f32, f32), points: &[(f32, f32)]) {
        let mut pos = at(self, from.0, from.1);
        self.press_with(pos, NONE);
        for &(x, y) in points {
            pos = at(self, x, y);
            self.move_to(pos);
        }
        self.release_with(pos, NONE);
        self.harness.run();
    }

    /// 本体の高さで、x を `from` から `to` へ動かすドラッグ。
    fn drag_x(&mut self, from: f32, to: f32) {
        self.drag_notes((from, BODY_Y), &[(to, BODY_Y)]);
    }

    fn click_note(&mut self, x: f32, mods: Modifiers) {
        let pos = at(self, x, BODY_Y);
        self.click_with(pos, mods);
    }

    fn snap_off(&mut self) {
        self.harness.state_mut().vocal_editor_mut().snap_to_semitone = false;
        self.harness.run();
    }
}

// ---- D1: ドラッグの向き ----

#[test]
fn d1_under_4_px_is_a_click_and_4_px_moves_the_start() {
    let mut fixture = lone("d1-threshold");
    let history = fixture.history();
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let near_press = at(&fixture, 118.9, BODY_Y);
    fixture.move_to(near_press);
    assert!(
        !fixture.session().in_transaction(),
        "3.9 px はドラッグでない"
    );
    fixture.release_with(near_press, NONE);
    fixture.harness.run();
    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "クリックで選ぶ");

    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 119.0, BODY_Y);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "4 px でドラッグ");
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(timing_of(&fixture, 1), span(1040, 300));
}

#[test]
fn d1_equal_differences_change_the_pitch() {
    let mut fixture = lone("d1-equal");
    fixture.snap_off();
    fixture.drag_notes((115.0, BODY_Y), &[(119.0, BODY_Y - 4.0)]);
    assert!(center_of(&fixture, 1).is_some(), "音高が変わる");
    assert_eq!(timing_of(&fixture, 1), None);
}

#[test]
fn d1_a_larger_horizontal_difference_moves_the_start() {
    let mut fixture = lone("d1-larger");
    fixture.snap_off();
    fixture.drag_notes((115.0, BODY_Y), &[(119.5, BODY_Y - 4.0)]);
    assert_eq!(timing_of(&fixture, 1), span(1045, 300));
    assert_eq!(center_of(&fixture, 1), None);
}

#[test]
fn d1_a_drag_started_horizontally_stays_horizontal() {
    let mut fixture = lone("d1-stay-x");
    fixture.drag_notes((115.0, BODY_Y), &[(125.0, BODY_Y), (125.0, BODY_Y - 40.0)]);
    assert_eq!(center_of(&fixture, 1), None);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
}

#[test]
fn d1_a_drag_started_vertically_stays_vertical() {
    let mut fixture = lone("d1-stay-y");
    let up = BODY_Y - SEMITONE_PX;
    fixture.drag_notes((115.0, BODY_Y), &[(115.0, up), (155.0, up)]);
    assert_eq!(center_of(&fixture, 1), Some(Cents(6100.0)));
    assert_eq!(timing_of(&fixture, 1), None);
}

// ---- D2: 本体の横は開始位置、右端の縦は音高 ----

#[test]
fn d2_a_horizontal_drag_moves_only_the_start() {
    let mut fixture = lone("d2-body");
    fixture.drag_x(115.0, 125.0);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
    assert_eq!(center_of(&fixture, 1), None);
}

#[test]
fn d2_a_vertical_drag_from_the_right_edge_changes_the_pitch() {
    let mut fixture = lone("d2-edge");
    fixture.drag_notes((129.0, BODY_Y), &[(129.0, BODY_Y - SEMITONE_PX)]);
    assert_eq!(center_of(&fixture, 1), Some(Cents(6100.0)));
    assert_eq!(timing_of(&fixture, 1), None);
}

// ---- D3: 「カーブを描く」と解析のフレームがないトラック ----

#[test]
fn d3_with_draw_curve_on_horizontal_drags_draw_the_curve() {
    for (label, from, to) in [("d3-body", 115.0, 125.0), ("d3-edge", 129.0, 119.0)] {
        let mut fixture = lone(label);
        fixture.turn_draw_on();
        fixture.drag_x(from, to);
        assert!(note_of(&fixture, 1).curve_override.is_some(), "{label}");
        assert_eq!(timing_of(&fixture, 1), None, "{label}");
    }
}

#[test]
fn d3_without_analysis_frames_a_horizontal_drag_changes_nothing() {
    let mut fixture = scene("d3-no-frames", vec![timed(1, 1000, 1300)], None);
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    // 横の差が大きい斜めの動き (横に決まる。 縦の差は 1 半音分)
    for (from, to) in [(115.0, 155.0), (129.0, 169.0)] {
        fixture.drag_notes((from, BODY_Y), &[(to, BODY_Y - SEMITONE_PX)]);
        assert!(!fixture.session().in_transaction());
        assert!(
            Arc::ptr_eq(&document, fixture.session().document()),
            "x {from}"
        );
        assert_eq!(fixture.history(), history, "x {from}");
    }
}

// ---- D4: 右端の範囲と境目 ----

#[test]
fn d4_the_right_edge_changes_the_length_and_keeps_the_start() {
    let mut fixture = lone("d4-edge");
    fixture.drag_x(124.0, 134.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 400));
    assert_bodies(&fixture, note_fill(), &[(100.0, 140.0, 33.5)]);
}

#[test]
fn d4_just_inside_the_edge_zone_is_the_body() {
    let mut fixture = lone("d4-body");
    fixture.drag_x(123.5, 133.5);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
}

#[test]
fn d4_the_edge_zone_of_a_narrow_note_is_a_third_of_its_width() {
    for (label, from, expected) in [
        ("d4-narrow-in", 108.0, span(1000, 220)),
        ("d4-narrow-out", 107.5, span(1100, 120)),
    ] {
        let mut fixture = scene(
            label,
            vec![timed(1, 1000, 1120)],
            Some(voiced(&[(1000, 1120)])),
        );
        fixture.drag_x(from, from + 10.0);
        assert_eq!(timing_of(&fixture, 1), expected, "{label}");
    }
}

#[test]
fn d4_the_left_end_moves_the_start() {
    let mut fixture = lone("d4-left");
    fixture.drag_x(101.0, 111.0);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
}

/// 接する 2 つの音符 (x 100〜130 と 130〜160) の場面。
fn touching(label: &str) -> Fixture {
    scene(
        label,
        vec![timed(1, 1000, 1300), timed(2, 1300, 1600)],
        Some(voiced(&[(1000, 1600)])),
    )
}

#[test]
fn d4_the_boundary_line_is_the_right_edge_of_the_previous_note() {
    let mut fixture = touching("d4-boundary");
    fixture.drag_x(130.0, 140.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 400));
    assert_eq!(timing_of(&fixture, 2), None);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

#[test]
fn d4_just_right_of_the_boundary_is_the_body_of_the_next_note() {
    let mut fixture = touching("d4-next");
    fixture.drag_x(130.5, 140.5);
    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(timing_of(&fixture, 2), span(1400, 300));
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));
}

#[test]
fn d4_the_boundary_belongs_to_the_previous_note_only_while_the_edge_works() {
    // 右端を動かさずに離すと、本体のクリックと同じ選び方。 右端が働かないときの境目は、前面の (後ろの) 音符
    let mut working = touching("d4-click");
    working.click_note(130.0, NONE);
    assert_eq!(working.selected_note_ids(), ids(&[1]));

    let mut drawing = touching("d4-click-draw");
    drawing.turn_draw_on();
    drawing.click_note(130.0, NONE);
    assert_eq!(drawing.selected_note_ids(), ids(&[2]), "カーブを描く");

    let mut no_frames = scene(
        "d4-click-no-frames",
        vec![timed(1, 1000, 1300), timed(2, 1300, 1600)],
        None,
    );
    no_frames.click_note(130.0, NONE);
    assert_eq!(no_frames.selected_note_ids(), ids(&[2]), "フレームなし");
}

// ---- D6: 限界 ----

#[test]
fn d6_dragging_past_the_limit_stops_and_comes_back_from_the_limit() {
    // 2 を後ろへ動かすと縮み、+200 ms で最短 (100 ms) になる
    let mut fixture = scene(
        "d6-limit",
        vec![
            timed(1, 1000, 1300),
            timed(2, 1300, 1600),
            hand(timed(3, 1600, 1900), 1600, 300),
        ],
        Some(voiced(&[(1000, 1900)])),
    );
    let press = at(&fixture, 145.0, BODY_Y);
    fixture.press_with(press, NONE);
    for (x, start_ms) in [(165.0, 1500), (170.0, 1500), (164.0, 1490)] {
        let to = at(&fixture, x, BODY_Y);
        fixture.move_to(to);
        assert_eq!(timing_of(&fixture, 2), span(start_ms, 300), "x {x}");
    }
}

#[test]
fn d6_a_lengthened_note_stops_with_its_length() {
    // 1 は 400 ms に延ばしてある。 +100 ms で、後ろの 2 が最短になる。 間は 0 と 10 ms
    for gap in [0, 10] {
        let mut fixture = scene(
            "d6-lengthened",
            vec![
                hand(timed(1, 1000, 1300), 1000, 400),
                timed(2, 1300 + gap, 1600 + gap),
                hand(
                    timed(3, 1600 + 2 * gap, 1900 + 2 * gap),
                    1600 + 2 * gap,
                    300,
                ),
            ],
            Some(voiced(&[(1000, 1920)])),
        );
        fixture.drag_x(115.0, 130.0);
        assert_eq!(timing_of(&fixture, 1), span(1100, 400), "間 {gap} ms");
    }
}

// ---- D7: 複数選択と、選び方 ----

/// 接する 2 つ (500〜800、800〜1100。 x 50〜80、80〜110) と、曲の終わりの手前の 1 つ (9600〜9900。 x 960〜990)。
fn near_song_end(label: &str) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 500, 800),
            timed(2, 800, 1100),
            timed(3, 9600, 9900),
        ],
        Some(voiced(&[(500, 1100), (9600, 9900)])),
    )
}

#[test]
fn d7_all_selected_notes_stop_when_one_reaches_the_song_end() {
    let mut fixture = near_song_end("d7-end");
    fixture.click_note(65.0, NONE);
    fixture.click_note(975.0, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 3]));
    // 3 の終わりは、曲の終わり (10000 ms) との間が 10 ms になる +90 ms まで
    fixture.drag_x(65.0, 85.0);
    assert_eq!(timing_of(&fixture, 1), span(590, 300));
    assert_eq!(timing_of(&fixture, 2), None);
    assert_eq!(timing_of(&fixture, 3), span(9690, 300));
}

#[test]
fn d7_the_right_edge_changes_the_column_heads_and_shifts_the_rest() {
    let mut fixture = near_song_end("d7-edge");
    fixture.click_note(65.0, NONE);
    fixture.click_note(95.0, CTRL);
    fixture.click_note(975.0, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    fixture.drag_x(108.0, 113.0);
    assert_eq!(timing_of(&fixture, 1), span(500, 350), "列の先頭");
    assert_eq!(timing_of(&fixture, 2), span(850, 300), "列の 2 つ目");
    assert_eq!(timing_of(&fixture, 3), span(9600, 350), "次の列の先頭");
}

/// 離れた 3 つの音符 (x 100〜130、150〜180、200〜230)。
fn three_apart(label: &str) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 1000, 1300),
            timed(2, 1500, 1800),
            timed(3, 2000, 2300),
        ],
        Some(voiced(&[(1000, 1300), (1500, 1800), (2000, 2300)])),
    )
}

#[test]
fn d7_grabbing_an_unselected_note_selects_it_like_the_pitch_drag() {
    for (mods, expected) in [
        (NONE, &[3][..]),
        (CTRL, &[1, 3][..]),
        (SHIFT, &[1, 2, 3][..]),
    ] {
        for horizontal in [true, false] {
            let mut fixture = three_apart("d7-select");
            fixture.click_note(115.0, NONE);
            let press = at(&fixture, 215.0, BODY_Y);
            let to = if horizontal {
                at(&fixture, 225.0, BODY_Y)
            } else {
                at(&fixture, 215.0, BODY_Y - SEMITONE_PX)
            };
            fixture.press_with(press, mods);
            fixture.move_to(to);
            fixture.release_with(to, mods);
            fixture.harness.run();
            assert_eq!(
                fixture.selected_note_ids(),
                ids(expected),
                "{mods:?} 横 {horizontal}"
            );
            assert_eq!(
                timing_of(&fixture, 3),
                if horizontal { span(2100, 300) } else { None },
                "{mods:?} 横 {horizontal}"
            );
        }
    }
}

#[test]
fn d7_ctrl_dragging_a_selected_note_keeps_the_selection() {
    let mut fixture = three_apart("d7-ctrl");
    fixture.click_note(115.0, NONE);
    fixture.click_note(215.0, CTRL);
    let press = at(&fixture, 115.0, BODY_Y);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.press_with(press, CTRL);
    fixture.move_to(to);
    fixture.release_with(to, CTRL);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 3]));
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
    assert_eq!(timing_of(&fixture, 3), span(2100, 300));
}

// ---- D8: 手で動かした音符の扱い ----

/// B (1300〜1600。 x 130〜160) と、間 `gap` ms の後ろの、手で決めた C (300 ms)。
fn b_and_hand_c(label: &str, gap: i64) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 1300, 1600),
            hand(timed(2, 1600 + gap, 1900 + gap), 1600 + gap, 300),
        ],
        Some(voiced(&[(1300, 1910)])),
    )
}

#[test]
fn d8_moving_the_body_of_b_shrinks_it_and_keeps_c() {
    for gap in [0, 10] {
        let mut fixture = b_and_hand_c("d8-body", gap);
        fixture.drag_x(145.0, 155.0);
        assert_eq!(timing_of(&fixture, 1), span(1400, 300), "間 {gap}");
        assert_eq!(resolved(&fixture, 1), span(1400, 200), "間 {gap}");
        assert_eq!(timing_of(&fixture, 2), span(1600 + gap, 300), "間 {gap}");
        assert_eq!(resolved(&fixture, 2), span(1600 + gap, 300), "間 {gap}");
    }
}

#[test]
fn d8_the_right_edge_moves_the_start_of_c_and_keeps_its_end() {
    for gap in [0, 10] {
        let mut fixture = b_and_hand_c("d8-edge", gap);
        fixture.drag_x(159.0, 169.0);
        assert_eq!(timing_of(&fixture, 1), span(1300, 400), "間 {gap}");
        assert_eq!(timing_of(&fixture, 2), span(1700 + gap, 200), "間 {gap}");
        assert_eq!(resolved(&fixture, 1), span(1300, 400), "間 {gap}");
        assert_eq!(resolved(&fixture, 2), span(1700 + gap, 200), "間 {gap}");
    }
}

// ---- D10: 履歴 ----

#[test]
fn d10_one_drag_is_one_history_step_and_one_undo_restores() {
    let mut fixture = lone("d10-undo");
    let history = fixture.history();
    fixture.drag_notes((115.0, BODY_Y), &[(120.0, BODY_Y), (125.0, BODY_Y)]);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
    assert_eq!(fixture.history(), history + 1);
    assert!(fixture.session_mut().undo());
    assert_eq!(timing_of(&fixture, 1), None);
}

#[test]
fn d10_returning_to_the_press_point_pushes_nothing() {
    let mut fixture = lone("d10-back");
    let history = fixture.history();
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.move_to(to);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300), "途中は仮の版");
    fixture.release_with(press, NONE);
    fixture.harness.run();
    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(fixture.history(), history);
}

#[test]
fn d10_one_frame_from_the_press_point_pushes_one_step() {
    let mut fixture = lone("d10-frame");
    let history = fixture.history();
    // 1/480 px = 1 フレーム。 1000 ms は 48000 フレーム、300 ms は 14400 フレーム
    fixture.drag_notes(
        (115.0, BODY_Y),
        &[(125.0, BODY_Y), (115.0 + 1.0 / 480.0, BODY_Y)],
    );
    assert_eq!(timing_of(&fixture, 1), Some((48001, 14400)));
    assert_eq!(fixture.history(), history + 1);
}

// ---- D14: 手で直した線 ----

#[test]
fn d14_the_right_edge_marks_the_written_notes_only() {
    // 1・2 は接する列、3 は手で決めた C。 4 は別の列で、接する 5 は時間マップが縮める
    let mut fixture = scene(
        "d14-lines",
        vec![
            timed(1, 1000, 1300),
            timed(2, 1300, 1600),
            hand(timed(3, 1600, 1900), 1600, 300),
            timed(4, 2500, 2800),
            timed(5, 2800, 3100),
        ],
        Some(voiced(&[(1000, 1900), (2500, 3100)])),
    );
    let assert_lines = |fixture: &Fixture, expected: &[(f32, f32)]| {
        let actual = manual_line_ranges(fixture);
        assert!(
            actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| near(a.0, b.0) && near(a.1, b.1)),
            "手で直した線 {actual:?} は {expected:?} のはず"
        );
    };
    assert_lines(&fixture, &[(160.0, 190.0)]);
    fixture.click_note(115.0, NONE);
    fixture.click_note(145.0, CTRL);
    fixture.click_note(265.0, CTRL);
    fixture.drag_x(158.0, 163.0);
    assert_eq!(resolved(&fixture, 5), span(2850, 250), "前提: 5 は縮む");
    assert_lines(
        &fixture,
        &[
            (100.0, 135.0),
            (135.0, 165.0),
            (165.0, 190.0),
            (250.0, 285.0),
        ],
    );
}

// ---- D9: ドラッグの間の表示と音 ----

/// ピッチカーブの点の x の最小。
fn curve_left(fixture: &Fixture) -> f32 {
    curve_xs(fixture)
        .into_iter()
        .flatten()
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn d9_the_neighbor_and_the_curve_move_while_dragging_without_a_key_frame() {
    let mut fixture = attached_scene("d9-neighbor");
    assert!(near(curve_left(&fixture), 110.0), "前");
    let press = at(&fixture, 160.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 170.0, BODY_Y);
    fixture.move_to(to);
    assert_bodies(
        &fixture,
        note_fill(),
        &[(120.0, 220.0, 33.5), (220.0, 300.0, 33.5)],
    );
    let left = curve_left(&fixture);
    assert!(near(left, 120.0), "カーブの左端 {left}");
    assert_eq!(fixture.key_frames().len(), 0, "鍵盤の枠は出ない");
    fixture.release_with(to, NONE);
}

#[test]
fn d9_the_waveform_moves_while_dragging() {
    let mut fixture = peak_scene("d9-peak", 0);
    assert_eq!(peak_xs(&fixture), [110.0, 110.0], "前");
    let press = at(&fixture, 160.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 170.0, BODY_Y);
    fixture.move_to(to);
    assert_eq!(peak_xs(&fixture), [120.0, 120.0]);
    fixture.release_with(to, NONE);
}

#[test]
fn d9_the_sound_moves_to_the_new_position_while_dragging() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("d9-audio", &fake, None);
    // 番号付きの信号 (48000 フレーム。 フレーム i の値が (i + 1) ÷ 65536)
    fixture.load_numbered("歌ってみたボーカル");
    fixture.set_lower_height_for_scene();
    fixture.calibrate_default(Some(1000.0));
    fixture.install_analysis(vec![timed(1, 250, 500)], Some(voiced(&[(250, 500)])));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    // ずらした音源を参照するには、ピッチマークがいる
    let track = fixture.track_at(0);
    let analysis = track.analysis.as_ref().expect("解析結果").frames;
    let marks: Vec<SourceFrame> = (0..240).map(|i| SourceFrame(i * 200)).collect();
    let marks = PitchMarks::new(track.source, analysis, RATE, 1, marks).expect("増える列");
    fixture.session_mut().insert_pitch_marks(marks);

    let press = at(&fixture, 37.5, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 47.5, BODY_Y);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    let deadline = Instant::now() + Duration::from_secs(30);
    while fixture.session().render_results_received_for_test()
        < fixture.session().render_jobs_started_for_test()
    {
        fixture.harness.step();
        assert!(Instant::now() < deadline, "レンダリングが終わらない");
        std::thread::yield_now();
    }
    fixture.session_mut().play();
    fixture.session_mut().wait_audio_idle();
    let out = read_left(&fake, 28800);

    // 音符は +4800 (100 ms) 動いて、出力の 16800〜28800 になる。 つなぎを避けた中ほどを比べる
    let expected: Vec<f32> = (14400..21600).map(|i| (i + 1) as f32 / 65536.0).collect();
    let actual = &out[19200..26400];
    let mismatch = actual
        .iter()
        .zip(&expected)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(
        mismatch,
        None,
        "出力の 19200 からは、元の 14400 からの音。 出力の先頭の値 {}",
        actual[0] * 65536.0
    );
}

// ---- 取り消しと差し替え ----

#[test]
fn losing_focus_during_a_horizontal_drag_commits_it() {
    let mut fixture = lone("td-focus");
    let history = fixture.history();
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.move_to(to);
    fixture.harness.event(Event::WindowFocused(false));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn replacing_the_document_during_a_horizontal_drag_does_not_commit_it() {
    let mut fixture = lone("td-replace");
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));

    fixture.replace_by_opening_a_project("cover.wav");
    assert!(!fixture.session().in_transaction());
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    // 押したまま動かして離しても、何も書かない
    let to = at(&fixture, 155.0, BODY_Y);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
}

// ---- Review Focus ----

#[test]
fn a_zoom_change_during_the_drag_converts_with_the_new_scale() {
    let mut fixture = lone("td-zoom");
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.move_to(to);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
    // 拡大率を 100 px/秒 から 200 px/秒 にする
    fixture.lines(-4.0, CTRL);
    assert_close(
        fixture.app().viewport().pixels_per_second,
        200.0,
        "前提: 横の拡大率",
    );
    // 押した点から 40 px = 200 ms。 押した時点の版の 1000 ms から測る
    let to = at(&fixture, 155.0, BODY_Y);
    fixture.move_to(to);
    assert_eq!(timing_of(&fixture, 1), span(1200, 300));
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(timing_of(&fixture, 1), span(1200, 300));
}

#[test]
fn releasing_far_away_without_a_move_event_commits_the_amount_at_the_release() {
    let mut fixture = lone("td-jump");
    let history = fixture.history();
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 135.0, BODY_Y);
    fixture.frame_with(vec![primary_button(to, false)]);
    fixture.harness.run();
    assert_eq!(timing_of(&fixture, 1), span(1200, 300));
    assert_eq!(fixture.history(), history + 1);
}
