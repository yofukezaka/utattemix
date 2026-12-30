//! 本体と右端の左右のドラッグ (開始位置と長さの変更) の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f121-timing-drag.md` の検証項目 D1〜D14)。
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
pub(super) const BODY_Y: f32 = 41.5;
/// 1 半音の高さ (px)。
const SEMITONE_PX: f32 = 19.0;

/// ms をフレーム (48000 Hz) にする。
pub(super) const fn frames_of_ms(ms: i64) -> i64 {
    ms * 48
}

/// 元の位置が `[start_ms, end_ms)` の、中心 6000 セントの音符。
pub(super) fn timed(id: u64, start_ms: i64, end_ms: i64) -> Note {
    note(
        id,
        frames_of_ms(start_ms),
        frames_of_ms(end_ms - start_ms) as u64,
        6000.0,
        1.0,
    )
}

/// `timed` に、開始位置と長さの手の値を持たせた音符。
pub(super) fn hand(made: Note, start_ms: i64, len_ms: i64) -> Note {
    moved(made, frames_of_ms(start_ms), frames_of_ms(len_ms) as u64)
}

/// `ranges` (ms) が有声の解析のフレーム (1 フレーム = 5 ms)。
pub(super) fn voiced(ranges: &[(usize, usize)]) -> AnalysisFrames {
    let frames: Vec<(usize, usize)> = ranges
        .iter()
        .map(|&(start, end)| (start / 5, end / 5))
        .collect();
    voiced_at(&frames)
}

/// 期待する (開始, 長さ)。 ms で書く。
pub(super) fn span(start_ms: i64, len_ms: i64) -> Option<(i64, u64)> {
    Some((frames_of_ms(start_ms), frames_of_ms(len_ms) as u64))
}

/// 音符 1 つ (1000〜1300 ms。 x 100〜130) の場面。
pub(super) fn lone(label: &str) -> Fixture {
    scene(
        label,
        vec![timed(1, 1000, 1300)],
        Some(voiced(&[(1000, 1300)])),
    )
}

/// 音符 `id` (今の版。 ドラッグの間は仮の版)。
#[track_caller]
pub(super) fn note_of(fixture: &Fixture, id: u64) -> Note {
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
pub(super) fn timing_of(fixture: &Fixture, id: u64) -> Option<(i64, u64)> {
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
pub(super) fn resolved(fixture: &Fixture, id: u64) -> Option<(i64, u64)> {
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

    pub(super) fn click_note(&mut self, x: f32, mods: Modifiers) {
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
pub(super) fn touching(label: &str) -> Fixture {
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
    // 1 は 400 ms に延ばしてある。 後ろの 2 は 100 ms まで縮むと、その長さのままずれる。 2 の終わりが、長い間の先の
    // 3 との間が 10 ms になる 1790 ms に達した所で、1 は 400 ms のまま止まる。 1 と 2 の間は 0 と 10 ms
    for gap in [0, 10] {
        let mut fixture = scene(
            "d6-lengthened",
            vec![
                hand(timed(1, 1000, 1300), 1000, 400),
                timed(2, 1300 + gap, 1600 + gap),
                timed(3, 1800, 2100),
            ],
            Some(voiced(&[(1000, 1600 + gap as usize), (1800, 2100)])),
        );
        fixture.drag_x(115.0, 160.0);
        // 時間マップも、延ばした長さのまま解決する
        assert_eq!(resolved(&fixture, 1), span(1290 - gap, 400), "間 {gap} ms");
        assert_eq!(timing_of(&fixture, 1), span(1290 - gap, 400), "間 {gap} ms");
        assert_eq!(resolved(&fixture, 2), span(1690, 100), "間 {gap} ms");
        assert_eq!(resolved(&fixture, 3), span(1800, 300), "間 {gap} ms");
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
fn replacing_the_document_during_a_horizontal_drag_asks_and_leaves_the_new_document_alone() {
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

// ---- D5: ポインターの形 ----

/// 右の領域の (x, y) にポインターを置いたときの、ポインターの形。
fn cursor_at(fixture: &mut Fixture, x: f32, y: f32) -> egui::CursorIcon {
    let pos = at(fixture, x, y);
    fixture.hover(pos);
    fixture.cursor_icon()
}

const RESIZE: egui::CursorIcon = egui::CursorIcon::ResizeHorizontal;

#[test]
fn d5_the_pointer_is_a_resize_cursor_only_over_the_right_edge() {
    let mut fixture = lone("d5-hover");
    // 本体は x 100〜130。 右端は 124〜130
    for (x, expected) in [
        (130.0, RESIZE),
        (124.0, RESIZE),
        (123.5, egui::CursorIcon::Grab),
        (130.5, egui::CursorIcon::Default),
    ] {
        assert_eq!(cursor_at(&mut fixture, x, BODY_Y), expected, "x {x}");
    }
}

#[test]
fn d5_a_press_that_is_not_yet_a_drag_does_not_keep_the_resize_cursor() {
    let mut fixture = lone("d5-pressed");
    assert_eq!(cursor_at(&mut fixture, 128.0, BODY_Y), RESIZE, "前提");
    let press = at(&fixture, 128.0, BODY_Y);
    fixture.press_with(press, NONE);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Grabbing);
}

#[test]
fn d5_the_resize_cursor_stays_while_the_right_edge_is_dragged_anywhere() {
    let mut fixture = lone("d5-drag");
    let press = at(&fixture, 128.0, BODY_Y);
    fixture.press_with(press, NONE);
    let area = fixture.vocal_area();
    let border = must(fixture.app().layout().lower_handle, "lower_handle").center();
    for (what, to) in [
        ("領域の中", at(&fixture, 300.0, BODY_Y)),
        ("領域の左上の外", area.min - vec2(40.0, 200.0)),
        ("下段の境界の上", border),
    ] {
        fixture.move_to(to);
        assert_eq!(fixture.cursor_icon(), RESIZE, "{what}");
    }
    let outside = area.min - vec2(40.0, 200.0);
    fixture.release_with(outside, NONE);
    fixture.harness.run();
    assert_eq!(
        fixture.cursor_icon(),
        egui::CursorIcon::Default,
        "離すと戻る"
    );
}

#[test]
fn d5_vertical_and_body_drags_do_not_show_the_resize_cursor() {
    for (label, from, to) in [
        (
            "d5-vertical",
            (128.0, BODY_Y),
            (128.0, BODY_Y - SEMITONE_PX),
        ),
        ("d5-body", (115.0, BODY_Y), (135.0, BODY_Y)),
    ] {
        let mut fixture = lone(label);
        assert_eq!(cursor_at(&mut fixture, 128.0, BODY_Y), RESIZE, "前提");
        let press = at(&fixture, from.0, from.1);
        fixture.press_with(press, NONE);
        let to = at(&fixture, to.0, to.1);
        fixture.move_to(to);
        assert!(
            fixture.session().in_transaction(),
            "{label}: ドラッグの最中"
        );
        assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Grabbing, "{label}");
    }
}

#[test]
fn d5_no_resize_cursor_where_the_right_edge_does_not_work() {
    let mut drawing = lone("d5-draw");
    assert_eq!(cursor_at(&mut drawing, 128.0, BODY_Y), RESIZE, "前提");
    drawing.turn_draw_on();
    assert_ne!(
        cursor_at(&mut drawing, 128.0, BODY_Y),
        RESIZE,
        "カーブを描く"
    );

    let mut no_frames = scene("d5-no-frames", vec![timed(1, 1000, 1300)], None);
    assert_eq!(
        cursor_at(&mut no_frames, 128.0, BODY_Y),
        egui::CursorIcon::Grab,
        "解析のフレームなし"
    );
}

#[test]
fn d5_no_resize_cursor_under_the_note_menu() {
    let mut fixture = lone("d5-menu");
    assert_eq!(cursor_at(&mut fixture, 128.0, BODY_Y), RESIZE, "前提");
    let pos = at(&fixture, 105.0, 35.0);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
    fixture.harness.run();
    assert!(egui::Popup::is_any_open(&fixture.harness.ctx), "前提");
    let under = at(&fixture, 128.0, 45.0);
    assert!(
        !crate::panels::is_base_layer_at(&fixture.harness.ctx, under),
        "前提: メニューの下"
    );
    assert_ne!(cursor_at(&mut fixture, 128.0, 45.0), RESIZE);
}

// ---- C13・C14: 伸び縮みできない短い隣 ----

/// A (1000〜1400 ms)、伸ばせない c (1400〜1440)、B (1440〜1840) がくっつく場面。 x は順に 100〜140、140〜144、144〜184。
pub(super) fn short_between(label: &str) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 1000, 1400),
            timed(2, 1400, 1440),
            timed(3, 1440, 1840),
        ],
        Some(voiced(&[(1000, 1840)])),
    )
}

#[test]
fn c14_the_body_and_the_right_edge_pass_a_short_neighbor() {
    // (名前, 押す x, 100 ms 先の A・c・B の本体の左右, 1 フレーム先の A の (開始, 長さ))。 本体でも右端でも、c は
    // 長さのまま 100 ms ずれ、B は終わりがもとのままで 100 ms 縮む
    for (label, from, bodies, first) in [
        (
            "c14-body",
            115.0,
            [(110.0, 150.0), (150.0, 154.0), (154.0, 184.0)],
            (48_001, 19_200),
        ),
        (
            "c14-edge",
            138.0,
            [(100.0, 150.0), (150.0, 154.0), (154.0, 184.0)],
            (48_000, 19_201),
        ),
    ] {
        let mut fixture = short_between(label);
        let press = at(&fixture, from, BODY_Y);
        fixture.press_with(press, NONE);
        let to = at(&fixture, from + 10.0, BODY_Y);
        fixture.move_to(to);
        assert!(
            fixture.session().in_transaction(),
            "{label}: ドラッグの最中"
        );
        assert_bodies(
            &fixture,
            note_fill(),
            &bodies.map(|(left, right)| (left, right, 33.5)),
        );
        assert_eq!(resolved(&fixture, 2), span(1500, 40), "{label}: c");
        assert_eq!(resolved(&fixture, 3), span(1540, 300), "{label}: B");

        // 押した点の 1 フレーム先でも、c が 1 フレームずれ、B が 1 フレーム縮む
        let to = at(&fixture, from + FRAME_PX, BODY_Y);
        fixture.move_to(to);
        assert_eq!(timing_of(&fixture, 1), Some(first), "{label}");
        assert_eq!(resolved(&fixture, 2), Some((67_201, 1_920)), "{label}: c");
        assert_eq!(resolved(&fixture, 3), Some((69_121, 19_199)), "{label}: B");
    }
}

#[test]
fn c13_a_carried_note_is_not_marked_and_comes_back() {
    let original = [span(1000, 400), span(1400, 40), span(1440, 400)];
    let places = |fixture: &Fixture| [1, 2, 3].map(|id| resolved(fixture, id));
    let mut fixture = short_between("c13");
    assert_eq!(places(&fixture), original, "前提");
    let history = fixture.history();
    fixture.drag_x(115.0, 125.0);

    assert_eq!(timing_of(&fixture, 1), span(1100, 400));
    assert_eq!(
        places(&fixture),
        [span(1100, 400), span(1500, 40), span(1540, 300)]
    );
    for id in [2, 3] {
        assert_eq!(timing_of(&fixture, id), None, "{id}: 値を書かない");
        assert!(
            !note_of(&fixture, id).has_manual_edit(),
            "{id}: 印が付かない"
        );
    }
    // 白い線は A (x 110〜150) だけ
    let lines = manual_line_ranges(&fixture);
    assert!(
        lines.len() == 1 && near(lines[0].0, 110.0) && near(lines[0].1, 150.0),
        "手で直した線 {lines:?}"
    );
    assert_eq!(fixture.history(), history + 1);

    fixture.ctrl_z();
    assert_eq!(places(&fixture), original, "元に戻す");
    assert_eq!(timing_of(&fixture, 1), None);

    fixture.drag_x(115.0, 125.0);
    assert_eq!(resolved(&fixture, 2), span(1500, 40), "前提");
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    fixture.press_note_menu_item("タイミングを元に戻す");
    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(places(&fixture), original, "タイミングを元に戻す");
    assert_eq!(manual_line_ranges(&fixture), [], "白い線が消える");
}

#[test]
fn c13_a_carried_note_follows_through_later_drags() {
    let original = [span(1000, 400), span(1400, 40), span(1440, 400)];
    let places = |fixture: &Fixture| [1, 2, 3].map(|id| resolved(fixture, id));
    #[track_caller]
    fn assert_not_written(fixture: &Fixture) {
        for id in [2, 3] {
            assert_eq!(timing_of(fixture, id), None, "{id}: 値を書かない");
            assert!(
                !note_of(fixture, id).has_manual_edit(),
                "{id}: 印が付かない"
            );
        }
    }
    let mut fixture = short_between("c13-again");
    let history = fixture.history();

    // +100 ms で離し、A の本体をつかみ直して、さらに +50 ms
    fixture.drag_x(115.0, 125.0);
    fixture.drag_x(125.0, 130.0);
    assert_eq!(timing_of(&fixture, 1), span(1150, 400));
    assert_eq!(
        places(&fixture),
        [span(1150, 400), span(1550, 40), span(1590, 250)]
    );
    assert_not_written(&fixture);

    // つかみ直して −150 ms 戻す。 A の値は残り、もとの位置と同じ
    fixture.drag_x(130.0, 115.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 400));
    assert_eq!(places(&fixture), original);
    assert_not_written(&fixture);
    assert_eq!(fixture.history(), history + 3);
}

// ---- D11〜D13: ポインターの近くの文 ----

const STRETCH_WARNING: &str = "伸び縮みが大きいため、不自然に聞こえることがあります。";
pub(super) const R1: &str = "後ろの音符が短すぎて伸び縮みできないため、これ以上動かせません。後ろの音符も一緒に選ぶと動かせます。";
pub(super) const R2: &str = "前の手で動かした音符が短すぎて伸び縮みできないため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。";
pub(super) const R3: &str = "後ろに手で動かした音符があるため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。";
pub(super) const R4: &str =
    "後ろの音符が短いため、これ以上動かせません。後ろの音符も一緒に選ぶと動かせます。";
pub(super) const R5: &str =
    "前の手で動かした音符が短いため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。";
pub(super) const R6: &str = "後ろの音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。";
const R7: &str = "後ろの音符との間が足りないため、これ以上動かせません。先に間の向こうの音符だけを選んで右へ動かすと動かせます。";
pub(super) const R8: &str = "前の音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。";
pub(super) const R9: &str = "曲の頭との間が足りないため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。";
pub(super) const R10: &str = "曲の終わりとの間が足りないため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。";
const R11: &str = "選んだ音符が短すぎて伸び縮みできないため、長さを変えられません。つながった音符と結合すると変えられます。";
const R12: &str = "選んだ音符が短いため、これ以上縮められません。終わりを早めるときは、音符を左へ動かしてください。";
pub(super) const R13_BEFORE: &str = "前の手で動かした音符が、動かした位置に置けていないため、動かせません。その音符も一緒に選ぶと動かせます。";
const R14_BEFORE: &str = "前の手で動かした音符が、動かした位置に置けていないため、長さを変えられません。先にその音符の「タイミングを元に戻す」を使うと変えられます。";
pub(super) const R13_AFTER: &str = "後ろの手で動かした音符が、動かした位置に置けていないため、動かせません。その音符も一緒に選ぶと動かせます。";
const R14_AFTER: &str = "後ろの手で動かした音符が、動かした位置に置けていないため、長さを変えられません。先にその音符の「タイミングを元に戻す」を使うと変えられます。";

/// 描いたドラッグの文の図形 (1 行目が量の文)。
fn drag_text_shapes(fixture: &Fixture) -> Vec<egui::epaint::TextShape> {
    fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(text) => text
                .galley
                .text()
                .lines()
                .next()
                .is_some_and(|line| line.ends_with(" ms"))
                .then_some(text),
            _ => None,
        })
        .collect()
}

pub(super) fn drag_texts(fixture: &Fixture) -> Vec<String> {
    drag_text_shapes(fixture)
        .iter()
        .map(|shape| shape.galley.text().to_string())
        .collect()
}

/// 量、理由、警告の順に、あるものだけを改行でつないだ文。
pub(super) fn lines(amount: &str, reason: Option<&str>, warns: bool) -> String {
    [Some(amount), reason, warns.then_some(STRETCH_WARNING)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
}

/// ポインターを右の領域の (x, BODY_Y) へ動かして、ドラッグの文が `expected` だけになることを確かめる。
#[track_caller]
fn assert_text_at(fixture: &mut Fixture, x: f32, expected: &str, what: &str) {
    let to = at(fixture, x, BODY_Y);
    fixture.move_to(to);
    assert_eq!(drag_texts(fixture), [expected], "{what}");
}

/// 1 フレーム (48000 Hz、100 px/秒) の幅 (px)。
const FRAME_PX: f32 = 1.0 / 480.0;

/// 範囲の端が 0 でない場面。
struct Limit {
    label: &'static str,
    fixture: Fixture,
    /// 押す位置の x。
    from: f32,
    /// 押した点から端までの x の差 (px)。
    end: f32,
    /// 端の量の文。
    amount: &'static str,
    /// 端の 1 フレーム先の理由。
    reason: &'static str,
    /// 端で警告が出るか。
    warns: bool,
}

/// 端では理由の行がなく、その 1 フレーム先で出て、離すと文が消える。
fn check_limit(case: Limit) {
    let Limit {
        label,
        mut fixture,
        from,
        end,
        amount,
        reason,
        warns,
    } = case;
    let press = at(&fixture, from, BODY_Y);
    fixture.press_with(press, NONE);
    assert_eq!(
        drag_texts(&fixture),
        [""; 0],
        "{label}: 押しただけでは出ない"
    );
    assert_text_at(
        &mut fixture,
        from + end,
        &lines(amount, None, warns),
        &format!("{label}: 端"),
    );
    let beyond = from + end + FRAME_PX.copysign(end);
    assert_text_at(
        &mut fixture,
        beyond,
        &lines(amount, Some(reason), warns),
        &format!("{label}: 端の先"),
    );
    let to = at(&fixture, beyond, BODY_Y);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(drag_texts(&fixture), [""; 0], "{label}: 離すと消える");
}

/// 範囲の端が 0 の場面。 4 px 以上動かしてから、押した点の 1 フレーム先へ戻す。
struct Held {
    label: &'static str,
    fixture: Fixture,
    from: f32,
    /// 動かす向き (+1 は後ろ、-1 は前)。
    direction: f32,
    reason: &'static str,
    warns: bool,
}

fn check_held(case: Held) {
    let Held {
        label,
        mut fixture,
        from,
        direction,
        reason,
        warns,
    } = case;
    let press = at(&fixture, from, BODY_Y);
    fixture.press_with(press, NONE);
    assert_text_at(
        &mut fixture,
        from + 10.0 * direction,
        &lines("0 ms", Some(reason), warns),
        &format!("{label}: 10 px 先"),
    );
    assert_text_at(
        &mut fixture,
        from + FRAME_PX * direction,
        &lines("0 ms", Some(reason), warns),
        &format!("{label}: 1 フレーム先"),
    );
    assert_text_at(
        &mut fixture,
        from,
        &lines("0 ms", None, warns),
        &format!("{label}: 押した点"),
    );
    fixture.release_with(press, NONE);
    fixture.harness.run();
    assert_eq!(drag_texts(&fixture), [""; 0], "{label}: 離すと消える");
}

/// 接する 2 つ (1000〜1300、1300〜1600) と、手で決めた 3 つ目 (1600〜1900)。 2 の本体は x 130〜160。
pub(super) fn hand_third(label: &str) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 1000, 1300),
            timed(2, 1300, 1600),
            hand(timed(3, 1600, 1900), 1600, 300),
        ],
        Some(voiced(&[(1000, 1900)])),
    )
}

/// 接する 3 つ (1000〜1900)。 1 と 3 は手で決めた値がもとの位置。 2 の本体は x 130〜160。
pub(super) fn between_hands(label: &str) -> Fixture {
    scene(
        label,
        vec![
            hand(timed(1, 1000, 1300), 1000, 300),
            timed(2, 1300, 1600),
            hand(timed(3, 1600, 1900), 1600, 300),
        ],
        Some(voiced(&[(1000, 1900)])),
    )
}

/// `short_between` と同じ配置で、B は手で決めてある (値はもとの位置)。
pub(super) fn short_before_hand(label: &str) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 1000, 1400),
            timed(2, 1400, 1440),
            hand(timed(3, 1440, 1840), 1440, 400),
        ],
        Some(voiced(&[(1000, 1840)])),
    )
}

/// 手で決めた 40 ms で伸ばせない 1 (1000〜1040) に、2 (1040〜1340) が続く。 2 の本体は x 104〜134。
pub(super) fn after_rigid_hand(label: &str) -> Fixture {
    scene(
        label,
        vec![hand(timed(1, 1000, 1040), 1000, 40), timed(2, 1040, 1340)],
        Some(voiced(&[(1000, 1340)])),
    )
}

/// くっついた 3 つ (9100〜10000 ms。 曲の終わりまで)。 1 は 9600 に置く手の値を持つが、2・3 が 100 ms になる 9500 まで
/// しか行けない。 2 は 9800〜9900 (x 980〜990)。
pub(super) fn displaced_in_front(label: &str) -> Fixture {
    let fixture = scene(
        label,
        vec![
            hand(timed(1, 9100, 9400), 9600, 300),
            timed(2, 9400, 9700),
            timed(3, 9700, 10000),
        ],
        Some(voiced(&[(9100, 10000)])),
    );
    assert_eq!(resolved(&fixture, 1), span(9500, 300), "前提");
    assert_eq!(resolved(&fixture, 2), span(9800, 100), "前提");
    fixture
}

/// 間が 100 ms の 3 つ (1000〜1300、1400〜1700、1800〜2100)。 2 の本体は x 140〜170。
pub(super) fn gapped(label: &str) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 1000, 1300),
            timed(2, 1400, 1700),
            timed(3, 1800, 2100),
        ],
        Some(voiced(&[(1000, 1300), (1400, 1700), (1800, 2100)])),
    )
}

#[test]
fn d12_the_next_and_previous_note_reasons() {
    // 3: 2 は 200 ms 後ろで、手で決めた 3 の手前の 100 ms まで縮む (縮んだ 2 は伸縮比 0.2 で警告)
    check_limit(Limit {
        label: "3",
        fixture: hand_third("d12-3"),
        from: 145.0,
        end: 20.0,
        amount: "+200 ms",
        reason: R3,
        warns: true,
    });
    // 4: 右端。 3 の始まりが 200 ms 後ろへ動いて、3 が 100 ms になる
    check_limit(Limit {
        label: "4",
        fixture: hand_third("d12-4"),
        from: 158.0,
        end: 20.0,
        amount: "+200 ms",
        reason: R4,
        warns: true,
    });
    // 5: 前へは、手で決めた 1 が 100 ms になる所まで
    check_limit(Limit {
        label: "5",
        fixture: between_hands("d12-5"),
        from: 145.0,
        end: -20.0,
        amount: "-200 ms",
        reason: R5,
        warns: true,
    });
}

#[test]
fn d12_the_gap_and_minimum_reasons() {
    // 6: 間が 10 ms になる 90 ms と、2 が 100 ms まで縮む 200 ms
    check_limit(Limit {
        label: "6",
        fixture: gapped("d12-6"),
        from: 155.0,
        end: 29.0,
        amount: "+290 ms",
        reason: R6,
        warns: true,
    });
    // 7: 右端は、間が 10 ms になる所まで
    check_limit(Limit {
        label: "7",
        fixture: gapped("d12-7"),
        from: 168.0,
        end: 9.0,
        amount: "+90 ms",
        reason: R7,
        warns: false,
    });
    // 12: 右端は、2 が 100 ms まで縮む
    check_limit(Limit {
        label: "12",
        fixture: gapped("d12-12"),
        from: 168.0,
        end: -20.0,
        amount: "-200 ms",
        reason: R12,
        warns: true,
    });
    // 8: 1 は 40 ms で伸ばせない。 間の 60 ms は 10 ms まで縮む
    check_limit(Limit {
        label: "8",
        fixture: scene(
            "d12-8",
            vec![timed(1, 1000, 1040), timed(2, 1100, 1400)],
            Some(voiced(&[(1000, 1040), (1100, 1400)])),
        ),
        from: 125.0,
        end: -5.0,
        amount: "-50 ms",
        reason: R8,
        warns: false,
    });
}

#[test]
fn d12_the_song_head_and_end_reasons() {
    // 9: 曲の頭の間の 1000 ms は、つなぎの 5 ms まで縮む
    check_limit(Limit {
        label: "9",
        fixture: lone("d12-9"),
        from: 115.0,
        end: -99.5,
        amount: "-995 ms",
        reason: R9,
        warns: false,
    });
    // 10: 曲の終わりの間の 700 ms は、10 ms まで縮む。 右端は、長さが 990 ms になる (伸縮比 3.76)
    for (label, from, warns) in [("10-body", 915.0, false), ("10-edge", 928.0, true)] {
        check_limit(Limit {
            label,
            fixture: scene(
                label,
                vec![timed(1, 9000, 9300)],
                Some(voiced(&[(9000, 9300)])),
            ),
            from,
            end: 69.0,
            amount: "+690 ms",
            reason: R10,
            warns,
        });
    }
}

#[test]
fn d12_reasons_when_the_range_is_only_zero() {
    // 1: 1 と 3 を選んだ右端 (1 の右端は x 134〜140)。 間に挟まる 2 は 40 ms で伸ばせず、3 の開始は動かない
    for (label, direction) in [("1-later", 1.0), ("1-earlier", -1.0)] {
        let mut fixture = short_between(label);
        fixture.click_note(115.0, NONE);
        fixture.click_note(165.0, CTRL);
        assert_eq!(fixture.selected_note_ids(), ids(&[1, 3]), "前提");
        check_held(Held {
            label,
            fixture,
            from: 138.0,
            direction,
            reason: R1,
            warns: false,
        });
    }
    // 3: 1 の右端。 短い 2 の先の 3 は手で決めてあり、位置を変えない
    for (label, direction) in [("3-later", 1.0), ("3-earlier", -1.0)] {
        check_held(Held {
            label,
            fixture: short_before_hand(label),
            from: 138.0,
            direction,
            reason: R3,
            warns: false,
        });
    }
    // 2: 前の 1 は手で決めた音符で、40 ms で伸ばせない
    for (label, direction) in [("2-later", 1.0), ("2-earlier", -1.0)] {
        check_held(Held {
            label,
            fixture: after_rigid_hand(label),
            from: 119.0,
            direction,
            reason: R2,
            warns: false,
        });
    }
    // 11: 選んだ音符が 40 ms で伸ばせない。 右端は x 102.67〜104
    check_held(Held {
        label: "11",
        fixture: scene(
            "d12-11",
            vec![timed(1, 1000, 1040)],
            Some(voiced(&[(1000, 1040)])),
        ),
        from: 103.5,
        direction: 1.0,
        reason: R11,
        warns: false,
    });
}

#[test]
fn d12_a_displaced_note_before_the_selection() {
    // 2 に値を書くと、2 の開始は動かず、値の位置に置けずにいる 1 が 9600 へ寄るので、動かせない。 2 は縮んでいて、
    // 伸縮比 0.2 の警告が、動かす前から出る
    for (label, from, reason) in [("13", 983.0, R13_BEFORE), ("14", 988.0, R14_BEFORE)] {
        check_held(Held {
            label,
            fixture: displaced_in_front(label),
            from,
            direction: 1.0,
            reason,
            warns: true,
        });
    }
}

#[test]
fn d12_a_displaced_note_behind_that_is_about_to_jump() {
    // `timing_plan_tests.rs` の `jump_to_value` (200 Hz) の各時刻に 1811 を足し、240 を掛けた配置。 2 を後ろへ動かすと、
    // 3 は「曲の終わり − (2 の始まり + δ + 最短 4800 + 短い間 480) ≤ 希望の長さ 18960」になる δ = 3360 で跳ぶので、
    // 上限は 3359 フレーム (69.98 ms)
    let mut fixture = scene(
        "d12-13-after",
        vec![
            hand(timed(1, 9170, 9420), 9170, 250),
            hand(timed(2, 9425, 9640), 9425, 215),
            hand(timed(3, 9755, 10000), 9510, 395),
        ],
        Some(voiced(&[(9170, 9420), (9425, 9640), (9755, 10000)])),
    );
    let press = at(&fixture, 950.0, BODY_Y);
    fixture.press_with(press, NONE);
    // 3359 フレームは 957.0 px (3360 フレーム) の 1 フレーム手前
    assert_text_at(&mut fixture, 957.0 - FRAME_PX, "+70 ms", "3359 フレーム");
    assert_eq!(
        timing_of(&fixture, 2),
        Some((455_759, 10_320)),
        "3359 フレーム"
    );
    assert_text_at(
        &mut fixture,
        957.0,
        &lines("+70 ms", Some(R13_AFTER), false),
        "3360 フレーム",
    );
    assert_eq!(
        timing_of(&fixture, 2),
        Some((455_759, 10_320)),
        "3360 フレーム"
    );
}

#[test]
fn d12_a_displaced_note_behind_the_right_edge() {
    // `p9_a_displaced_note_behind_the_selection` (200 Hz) の各時刻に 1862 を足し、240 を掛けた配置。 4 は 9705 に置く
    // 手の値を持つが、3 の後ろの短い間があるので 9850 にいる。 右端を前へ 1 フレーム動かすと 4 がその分前へ出て、
    // 短い間を挟む C (3) の終わりも前へ動く。 C の終わりは M0 のままという条件に反するので、範囲の下の端は 0
    let fixture = scene(
        "d12-14-after",
        vec![
            timed(1, 9370, 9470),
            hand(timed(2, 9470, 9770), 9470, 360),
            hand(timed(3, 9770, 9840), 9770, 360),
            hand(timed(4, 9850, 10000), 9705, 175),
        ],
        Some(voiced(&[(9370, 9840), (9850, 10000)])),
    );
    // 2 は x 947〜977。 右端は 971〜977
    assert_eq!(resolved(&fixture, 2), span(9470, 300), "前提");
    check_held(Held {
        label: "14-after",
        fixture,
        from: 975.0,
        direction: -1.0,
        reason: R14_AFTER,
        warns: false,
    });
}

#[test]
fn d11_the_amount_is_the_one_clamped_to_the_range() {
    let mut fixture = hand_third("d11-clamped");
    let press = at(&fixture, 145.0, BODY_Y);
    fixture.press_with(press, NONE);
    assert_text_at(
        &mut fixture,
        170.0,
        &lines("+200 ms", Some(R3), true),
        "+25 px",
    );
}

// ---- D13: 伸び縮みの警告 ----

/// `from` を押して、(押した点からの x の差, 期待する文) の順に確かめる。
#[track_caller]
fn assert_drag(mut fixture: Fixture, from: f32, steps: &[(f32, String)]) {
    let press = at(&fixture, from, BODY_Y);
    fixture.press_with(press, NONE);
    for (dx, expected) in steps {
        assert_text_at(&mut fixture, from + dx, expected, &format!("{dx} px"));
    }
}

#[test]
fn d13_the_moved_note_warns_only_outside_the_stretch_range() {
    // 300 ms の音符の伸ばし部分は、出だし 50 ms を除く 250 ms。 伸縮比 2.0 は長さ 550 ms (+250 ms)、
    // 0.5 は長さ 175 ms (-125 ms)
    assert_drag(
        lone("d13-long"),
        128.0,
        &[
            (25.0, lines("+250 ms", None, false)),
            (25.0 + FRAME_PX, lines("+250 ms", None, true)),
        ],
    );
    assert_drag(
        lone("d13-short"),
        128.0,
        &[
            (-12.5, lines("-125 ms", None, false)),
            (-12.5 - FRAME_PX, lines("-125 ms", None, true)),
        ],
    );
}

#[test]
fn d13_an_absorbing_neighbor_warns_only_outside_the_stretch_range() {
    // 右端を延ばすと後ろの 2 (300 ms) が縮み、+125 ms で伸縮比 (175 − 50) / 250 = 0.5。 1 は 1.5 で範囲の中
    assert_drag(
        touching("d13-next"),
        128.0,
        &[
            (12.5, lines("+125 ms", None, false)),
            (12.5 + FRAME_PX, lines("+125 ms", None, true)),
        ],
    );
    // 2 の本体を後ろへ動かすと前の 1 が延び、+250 ms で伸縮比 (550 − 50) / 250 = 2.0。 2 の長さは変わらない
    assert_drag(
        touching("d13-previous"),
        145.0,
        &[
            (25.0, lines("+250 ms", None, false)),
            (25.0 + FRAME_PX, lines("+250 ms", None, true)),
        ],
    );
}

#[test]
fn d13_a_distant_note_that_was_already_outside_does_not_warn() {
    // 2 は手で 600 ms に延ばしてあり、伸縮比 550 / 250 = 2.2 で、動かす前から範囲の外
    let scene_with_long_note = |label| {
        scene(
            label,
            vec![timed(1, 1000, 1300), hand(timed(2, 2500, 2800), 2500, 600)],
            Some(voiced(&[(1000, 1300), (2500, 2800)])),
        )
    };
    let fixture = scene_with_long_note("d13-distant");
    let out_of_range = time_map(&fixture)
        .note(NoteId(2))
        .and_then(|note| note.stretch)
        .is_some_and(|stretch| stretch.out_of_range);
    assert!(out_of_range, "前提");
    assert_drag(fixture, 115.0, &[(10.0, lines("+100 ms", None, false))]);
    // 同じ音符を選んで動かすと出る
    assert_drag(
        scene_with_long_note("d13-selected"),
        280.0,
        &[(10.0, lines("+100 ms", None, true))],
    );
}

// ---- 文の位置 ----

#[test]
fn the_drag_text_follows_the_pointer_and_stays_inside_the_window() {
    let mut fixture = lone("td-text-pos");
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.move_to(to);
    let positions: Vec<Pos2> = drag_text_shapes(&fixture)
        .iter()
        .map(|shape| shape.pos)
        .collect();
    // ポインター + (14, 18) が背景の左上で、文字はその内側の (6, 4)
    assert_eq!(positions, [to + vec2(20.0, 22.0)]);

    // ウィンドウの左上の外でも出し続け、内側に残る
    fixture.move_to(Pos2::new(-500.0, -500.0));
    let positions: Vec<Pos2> = drag_text_shapes(&fixture)
        .iter()
        .map(|shape| shape.pos)
        .collect();
    assert_eq!(positions, [Pos2::new(6.0, 4.0)]);
}

#[test]
fn a_long_reason_is_wrapped_within_420_px_and_stays_whole() {
    let mut fixture = lone("td-text-wrap");
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    // 曲の頭の限界 (-995 ms) の先
    let to = at(&fixture, 10.0, BODY_Y);
    fixture.move_to(to);
    let shapes = drag_text_shapes(&fixture);
    assert_eq!(shapes.len(), 1);
    let galley = &shapes[0].galley;
    assert_eq!(galley.text(), lines("-995 ms", Some(R9), false));
    let width = galley.size().x;
    assert!(width <= 420.0, "幅 {width}");
    assert!(!galley.elided, "省略しない");
    let drawn: String = galley.rows.iter().map(|row| row.text()).collect();
    assert_eq!(drawn, format!("-995 ms{R9}"), "全文が出る");
}

#[test]
fn a_vertical_drag_shows_no_drag_text() {
    let mut fixture = lone("td-text-vertical");
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.move_to(to);
    assert_eq!(drag_texts(&fixture), ["+100 ms"], "前提: 横のドラッグ");
    fixture.release_with(to, NONE);
    fixture.harness.run();

    let press = at(&fixture, 125.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y - SEMITONE_PX);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "前提: 音高のドラッグ");
    assert_eq!(drag_texts(&fixture), [""; 0]);
}
