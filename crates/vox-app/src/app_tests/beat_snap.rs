//! 音符の横のドラッグの、拍の線への吸い付きの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f142-beat-snap.md` の検証項目 I1〜I4・I6〜I9)。
//!
//! 場面は `app_tests/timing_drag.rs` の場面に、120 BPM (起点 0 秒) を置き、合わせる単位を `8分` にしたもの。 100 px/秒では
//! 8 分の線が 25 px (0.25 秒) おきで、x = 100, 125, 150, …。 吸い付く距離は 8 px。 1 px = 10 ms = 480 フレーム。 位置は
//! 右の領域の左上から測った px で書く。

use std::sync::Arc;

use egui::accesskit::{Role, Toggled};
use egui::{Color32, Key};
use vox_core::{Cents, Command, FrameOffset, Seconds, SnapUnit, SourceFrame};

use super::note_selection::{at, ids};
use super::other_vocal_overlay::two_covers_with_first_selected;
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::time_map_view::{assert_bodies, scene};
use super::timing_drag::{
    BODY_Y, R3, R10, drag_texts, hand_third, lines, lone, note_of, resolved, span, timed,
    timing_of, touching, voiced,
};
use super::vocal_editor::{near, note, note_fill};
use super::*;

/// 吸い付いた線の色 (黄 `#FFE14D`)。
const SNAP_COLOR: Color32 = Color32::from_rgb(0xFF, 0xE1, 0x4D);
const GRID_LABEL: &str = "小節と拍の線";
const BEAT_LABEL: &str = "拍に合わせる";
const SEMITONE_LABEL: &str = "半音に合わせる";

/// 120 BPM を置き、合わせる単位を `8分` にする。
fn on_beat(mut fixture: Fixture) -> Fixture {
    fixture.set_tempo_120();
    fixture.set_snap_unit(SnapUnit::Eighth);
    fixture
}

impl Fixture {
    /// 画面の操作を通さずに、合わせる単位を置く。
    pub(super) fn set_snap_unit(&mut self, unit: SnapUnit) {
        self.harness.state_mut().vocal_editor_mut().snap_unit = unit;
        self.harness.run();
    }

    /// 描いた吸い付いた線の x (右の領域の左端から)。 太さは 2 px、上端から下端までであることを確かめる。
    #[track_caller]
    pub(super) fn snap_lines(&self) -> Vec<f32> {
        let area = self.vocal_area();
        self.segments()
            .into_iter()
            .filter(|(_, stroke)| stroke.color == SNAP_COLOR)
            .map(|(points, stroke)| {
                assert_eq!(stroke.width, 2.0, "線の太さ");
                assert!(near(points[0].x, points[1].x), "縦の線: {points:?}");
                assert!(
                    near(points[0].y, area.top()) && near(points[1].y, area.bottom()),
                    "領域の上端から下端まで: {points:?} {area:?}"
                );
                points[0].x - area.left()
            })
            .collect()
    }

    #[track_caller]
    pub(super) fn assert_snap_lines(&self, expected: &[f32], what: &str) {
        let actual = self.snap_lines();
        assert!(
            actual.len() == expected.len()
                && actual.iter().zip(expected).all(|(a, b)| near(*a, *b)),
            "{what}: 吸い付いた線 {actual:?} は {expected:?} のはず"
        );
    }

    /// 本体の高さの x へポインターを動かす (1 フレーム)。
    pub(super) fn move_to_x(&mut self, x: f32) {
        let pos = at(self, x, BODY_Y);
        self.move_to(pos);
    }

    /// 本体の高さの x で押す。
    pub(super) fn press_x(&mut self, x: f32) {
        let pos = at(self, x, BODY_Y);
        self.press_with(pos, NONE);
    }

    /// 本体の高さの x で離して、落ち着くまで描く。
    pub(super) fn release_x(&mut self, x: f32) {
        let pos = at(self, x, BODY_Y);
        self.release_with(pos, NONE);
        self.harness.run();
    }
}

impl Fixture {
    /// 右ペインの「拍に合わせる」のチェックボックスの状態。 表示されていなければ `None`。
    fn beat_checkbox(&self) -> Option<Toggled> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, BEAT_LABEL)
            .and_then(|node| node.accesskit_node().toggled())
    }

    /// 右ペインの「拍に合わせる」のチェックボックスを押す。
    #[track_caller]
    fn click_beat_checkbox(&mut self) {
        let node = self
            .harness
            .query_by_role_and_label(Role::CheckBox, BEAT_LABEL);
        assert!(
            node.is_some(),
            "「{BEAT_LABEL}」のチェックボックスが表示されている"
        );
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    fn snap_to_beat(&self) -> bool {
        self.app().vocal_editor().snap_to_beat
    }

    /// 「拍に合わせる」のチェックボックスが「半音に合わせる」のすぐ下 (間 6 px) にあり、その下に「揺れ」のスライダーがある。
    #[track_caller]
    fn assert_beat_checkbox_below_semitone(&self, what: &str) {
        let rect = |role, label| {
            self.harness
                .query_by_role_and_label(role, label)
                .map(|node| node.rect())
        };
        let semitone = rect(Role::CheckBox, SEMITONE_LABEL);
        let beat = rect(Role::CheckBox, BEAT_LABEL);
        let slider = rect(Role::Slider, "揺れ");
        assert!(
            semitone.is_some() && beat.is_some() && slider.is_some(),
            "{what}: {semitone:?} {beat:?} {slider:?}"
        );
        let (Some(semitone), Some(beat), Some(slider)) = (semitone, beat, slider) else {
            return;
        };
        assert!(
            near(beat.top() - semitone.bottom(), 6.0) && near(beat.left(), semitone.left()),
            "{what}: 「半音に合わせる」のすぐ下 {semitone:?} {beat:?}"
        );
        assert!(
            slider.top() >= beat.bottom(),
            "{what}: 「揺れ」の上 {beat:?} {slider:?}"
        );
    }
}

// ---- I1: 本体のドラッグ ----

#[test]
fn i1_the_body_start_snaps_within_8_px_and_follows_the_pointer_outside() {
    let mut fixture = on_beat(lone("bs-i1-body"));
    fixture.press_x(115.0);
    // 端は押した点からの差だけ動く。 (x, 開始と長さ (フレーム), 線, 場面)
    for (x, expected, line, what) in [
        (132.0, span(1250, 300), Some(125.0), "線まで 8 px"),
        (131.9375, Some((56_130, 14_400)), None, "8 px の外"),
        (148.0, span(1250, 300), Some(125.0), "反対側から 8 px"),
        (148.0625, Some((63_870, 14_400)), None, "反対側の外"),
        (152.0, span(1370, 300), None, "線の間"),
    ] {
        fixture.move_to_x(x);
        assert_eq!(timing_of(&fixture, 1), expected, "{what}");
        fixture.assert_snap_lines(line.as_slice(), what);
    }
    fixture.release_x(152.0);
    assert_eq!(timing_of(&fixture, 1), span(1370, 300));
}

#[test]
fn i1_nothing_moves_under_4_px_and_at_4_px_the_snapped_amount_is_zero() {
    let mut fixture = on_beat(lone("bs-i1-threshold"));
    let document = Arc::clone(fixture.session().document());
    fixture.press_x(115.0);
    fixture.move_to_x(118.9375);
    assert!(!fixture.session().in_transaction(), "4 px の手前");
    fixture.assert_snap_lines(&[], "4 px の手前");
    fixture.move_to_x(119.0);
    assert!(fixture.session().in_transaction(), "4 px でドラッグ");
    assert_eq!(timing_of(&fixture, 1), None);
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    fixture.assert_snap_lines(&[100.0], "量 0 でも吸い付いている");
    assert_eq!(drag_texts(&fixture), ["0 ms"]);
}

#[test]
fn i1_releasing_with_a_snapped_amount_of_zero_pushes_nothing_and_one_frame_pushes_one_step() {
    let mut fixture = on_beat(lone("bs-i1-zero"));
    let history = fixture.history();
    fixture.press_x(115.0);
    fixture.move_to_x(119.0);
    fixture.release_x(119.0);
    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(fixture.history(), history);

    // 開始が 100 px の線の 1 フレーム後ろ
    let mut fixture = on_beat(scene(
        "bs-i1-one-frame",
        vec![note(1, 48_001, 14_400, 6000.0, 1.0)],
        Some(voiced(&[(1000, 1300)])),
    ));
    let history = fixture.history();
    fixture.press_x(115.0);
    fixture.move_to_x(119.0);
    fixture.release_x(119.0);
    assert_eq!(timing_of(&fixture, 1), Some((48_000, 14_400)));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn i1_the_lines_are_those_of_the_tempo_at_the_press() {
    let mut fixture = on_beat(lone("bs-i1-tempo"));
    fixture.press_x(115.0);
    // 100 BPM の 8 分は 30 px おき (90、120、150)
    assert!(fixture.session_mut().apply(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 100.0,
        keep_beats: false,
    }));
    fixture.harness.run();
    fixture.move_to_x(132.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    fixture.assert_snap_lines(&[125.0], "押した時点の線");
    fixture.release_x(132.0);

    // 前提: 押す前に変えれば、120 px の線に合う
    let mut fixture = on_beat(lone("bs-i1-tempo-after"));
    assert!(fixture.session_mut().apply(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 100.0,
        keep_beats: false,
    }));
    fixture.harness.run();
    fixture.press_x(115.0);
    fixture.move_to_x(132.0);
    assert_eq!(timing_of(&fixture, 1), span(1200, 300));
}

// ---- I2: 右端のドラッグ ----

#[test]
fn i2_the_right_edge_snaps_within_8_px() {
    let mut fixture = on_beat(lone("bs-i2-edge"));
    fixture.press_x(129.0);
    fixture.move_to_x(141.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 500));
    fixture.assert_snap_lines(&[150.0], "線まで 8 px");
    fixture.move_to_x(140.9375);
    assert_eq!(timing_of(&fixture, 1), Some((48_000, 20_130)));
    fixture.assert_snap_lines(&[], "8 px の外");
}

#[test]
fn i2_the_next_note_of_a_touching_pair_starts_on_the_same_line() {
    let mut fixture = on_beat(touching("bs-i2-touching"));
    fixture.press_x(129.0);
    // 端は 122 px。 125 px の線まで 3 px
    fixture.move_to_x(121.0);
    assert_eq!(resolved(&fixture, 1), span(1000, 250));
    assert_eq!(resolved(&fixture, 2), span(1250, 350));
    fixture.assert_snap_lines(&[125.0], "右端");
}

// ---- I3: つかんだ音符が基準 ----

/// 離れた 2 つ (1000〜1300、1480〜1780。 x 100〜130、148〜178) を両方選んだ場面。
fn two_selected(label: &str) -> Fixture {
    let mut fixture = on_beat(scene(
        label,
        vec![timed(1, 1000, 1300), timed(2, 1480, 1780)],
        Some(voiced(&[(1000, 1300), (1480, 1780)])),
    ));
    fixture.click_note(115.0, NONE);
    fixture.click_note(163.0, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    fixture
}

#[test]
fn i3_the_grabbed_note_snaps_and_the_others_move_by_the_same_amount() {
    // 1 つ目をつかむと、120 px から 125 px の線へ +250 ms
    let mut fixture = two_selected("bs-i3-first");
    fixture.press_x(115.0);
    fixture.move_to_x(135.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    assert_eq!(timing_of(&fixture, 2), span(1730, 300));
    fixture.assert_snap_lines(&[125.0], "1 つ目");

    // 2 つ目をつかむと、168 px から 175 px の線へ +270 ms
    let mut fixture = two_selected("bs-i3-second");
    fixture.press_x(163.0);
    fixture.move_to_x(183.0);
    assert_eq!(timing_of(&fixture, 1), span(1270, 300));
    assert_eq!(timing_of(&fixture, 2), span(1750, 300));
    fixture.assert_snap_lines(&[175.0], "2 つ目");
}

#[test]
fn i3_the_grabbed_right_edge_of_the_second_note_of_a_column_snaps() {
    let mut fixture = on_beat(touching("bs-i3-column"));
    fixture.click_note(115.0, NONE);
    fixture.click_note(145.0, CTRL);
    fixture.press_x(159.0);
    // 端は 172 px。 175 px の線へ +150 ms
    fixture.move_to_x(171.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 450));
    assert_eq!(timing_of(&fixture, 2), span(1450, 300));
    fixture.assert_snap_lines(&[175.0], "列の 2 つ目の右端");
}

// ---- I4: 動かせる範囲 ----

#[test]
fn i4_a_line_beyond_the_range_does_not_attract_and_the_drag_stops_at_the_end() {
    // 曲の終わり (10000 ms) との間が 10 ms になる +90 ms (969 px) まで。 975 px の線は範囲の外
    let mut fixture = on_beat(scene(
        "bs-i4-outside",
        vec![timed(1, 9600, 9900)],
        Some(voiced(&[(9600, 9900)])),
    ));
    fixture.press_x(975.0);
    fixture.move_to_x(985.0);
    assert_eq!(timing_of(&fixture, 1), span(9690, 300));
    assert_eq!(drag_texts(&fixture), [lines("+90 ms", Some(R10), false)]);
    fixture.assert_snap_lines(&[], "範囲の外の線");
}

#[test]
fn i4_the_reason_stays_while_the_pointer_is_past_the_range_even_when_snapped() {
    // +80 ms (978 px) まで。 975 px の線 (+50 ms) は範囲の中
    let mut fixture = on_beat(scene(
        "bs-i4-inside",
        vec![timed(1, 9700, 9910)],
        Some(voiced(&[(9700, 9910)])),
    ));
    fixture.press_x(980.0);
    for (x, text, what) in [
        (990.0, lines("+50 ms", Some(R10), false), "範囲の先"),
        (987.0, lines("+50 ms", None, false), "範囲の中へ戻す"),
    ] {
        fixture.move_to_x(x);
        assert_eq!(timing_of(&fixture, 1), span(9750, 210), "{what}");
        assert_eq!(drag_texts(&fixture), [text], "{what}");
        fixture.assert_snap_lines(&[975.0], what);
    }
}

#[test]
fn i4_a_line_at_the_range_end_attracts() {
    // 音符 2 (x 130〜160) は +200 ms で最短になる。 開始が 150 px の線に来る
    let mut fixture = on_beat(hand_third("bs-i4-at-end"));
    fixture.press_x(145.0);
    fixture.move_to_x(161.0);
    assert_eq!(timing_of(&fixture, 2), span(1500, 300));
    assert_eq!(drag_texts(&fixture), [lines("+200 ms", None, true)]);
    fixture.assert_snap_lines(&[150.0], "範囲の端の線");
    fixture.move_to_x(170.0);
    assert_eq!(drag_texts(&fixture), [lines("+200 ms", Some(R3), true)]);
    fixture.assert_snap_lines(&[150.0], "範囲の先");
}

// ---- I6: 線の表示 ----

/// 吸い付いた線が、音符の本体の後に描かれているか。
#[track_caller]
fn assert_line_above_the_notes(fixture: &Fixture) {
    let shapes = fixture.shapes();
    let body = shapes
        .iter()
        .rposition(|shape| matches!(shape, Shape::Rect(rect) if rect.fill == note_fill()));
    let line = shapes.iter().position(
        |shape| matches!(shape, Shape::LineSegment { stroke, .. } if stroke.color == SNAP_COLOR),
    );
    assert!(body.is_some() && line.is_some(), "音符と線がある");
    assert!(body < line, "線は音符の上: {body:?} {line:?}");
}

#[test]
fn i6_the_line_is_drawn_only_while_snapped_and_above_the_notes() {
    let mut fixture = on_beat(lone("bs-i6"));
    fixture.assert_snap_lines(&[], "押す前");
    fixture.press_x(115.0);
    fixture.assert_snap_lines(&[], "押しただけ");
    fixture.move_to_x(131.9375);
    fixture.assert_snap_lines(&[], "自由な間");
    fixture.move_to_x(132.0);
    fixture.assert_snap_lines(&[125.0], "吸い付いた");
    assert_line_above_the_notes(&fixture);
    assert_eq!(drag_texts(&fixture), ["+250 ms"]);
    fixture.release_x(132.0);
    fixture.assert_snap_lines(&[], "離した後");
    // 離した後の開始は、描いた線の位置 (125 px)
    assert_bodies(&fixture, note_fill(), &[(125.0, 155.0, 33.5)]);
}

#[test]
fn i6_the_line_is_drawn_with_the_grid_lines_hidden() {
    let mut fixture = on_beat(lone("bs-i6-hidden"));
    fixture.choose_menu_check("表示", GRID_LABEL);
    assert!(fixture.grid_segments().is_empty(), "前提: 格子の線がない");
    fixture.press_x(115.0);
    fixture.move_to_x(132.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    fixture.assert_snap_lines(&[125.0], "格子の線を消していても出る");
}

#[test]
fn i6_the_line_is_not_drawn_while_another_track_is_the_target() {
    let mut fixture = two_covers_with_first_selected("bs-i6-switch");
    fixture.install_analysis_on(0, vec![timed(1, 1000, 1300)], Some(voiced(&[(1000, 1300)])));
    fixture.set_tempo_120();
    fixture.set_snap_unit(SnapUnit::Eighth);
    fixture.press_x(115.0);
    fixture.move_to_x(132.0);
    fixture.assert_snap_lines(&[125.0], "前提: 吸い付いた");
    fixture.switch_target(1);
    fixture.assert_snap_lines(&[], "動かしていないトラックが表示対象");
    fixture.switch_target(0);
    fixture.assert_snap_lines(&[125.0], "戻した");
}

// ---- I7: 「拍に合わせる」のチェック ----

#[test]
fn i7_the_checkbox_is_right_below_the_semitone_checkbox_in_the_guide_and_the_detail() {
    let mut fixture = lone("bs-i7-place");
    fixture.assert_beat_checkbox_below_semitone("ガイドの ①-4");
    fixture.show_detail();
    fixture.assert_beat_checkbox_below_semitone("「詳細」");
}

#[test]
fn i7_it_starts_on_and_the_two_checkboxes_share_the_setting() {
    let mut fixture = lone("bs-i7-share");
    assert!(fixture.snap_to_beat(), "起動直後は ON");
    assert_eq!(fixture.beat_checkbox(), Some(Toggled::True), "ガイド");

    fixture.click_beat_checkbox();
    assert!(!fixture.snap_to_beat());
    assert_eq!(fixture.beat_checkbox(), Some(Toggled::False), "ガイド");
    fixture.show_detail();
    assert_eq!(fixture.beat_checkbox(), Some(Toggled::False), "「詳細」");

    fixture.click_beat_checkbox();
    assert!(fixture.snap_to_beat());
    assert_eq!(fixture.beat_checkbox(), Some(Toggled::True), "「詳細」");
    fixture.show_guide();
    assert_eq!(fixture.beat_checkbox(), Some(Toggled::True), "ガイド");
}

#[test]
fn i7_off_does_not_snap() {
    for detail in [false, true] {
        let mut fixture = on_beat(lone("bs-i7-off"));
        if detail {
            fixture.show_detail();
        }
        fixture.click_beat_checkbox();
        fixture.press_x(115.0);
        fixture.move_to_x(132.0);
        assert_eq!(timing_of(&fixture, 1), Some((56_160, 14_400)), "{detail}");
        fixture.assert_snap_lines(&[], "OFF");
    }
}

#[test]
fn i7_it_can_be_toggled_without_a_tempo_or_a_selection() {
    let mut fixture = Fixture::new("bs-i7-empty");
    fixture.click_beat_checkbox();
    assert!(!fixture.snap_to_beat(), "ガイド");
    fixture.show_detail();
    fixture.click_beat_checkbox();
    assert!(fixture.snap_to_beat(), "「詳細」");
}

#[test]
fn i7_new_and_open_keep_the_setting() {
    let mut fixture = Fixture::vocal_fixture("bs-i7-reopen");
    let saved = fixture.save_as("bs-i7-reopen");
    fixture.click_beat_checkbox();
    assert!(!fixture.snap_to_beat());

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規で空のドキュメントになる");
    assert!(!fixture.snap_to_beat(), "新規の後も OFF");

    fixture.open_dir(&saved);
    assert_eq!(fixture.track_count(), 1, "開いた");
    assert!(!fixture.snap_to_beat(), "開いた後も OFF");
    assert_eq!(fixture.beat_checkbox(), Some(Toggled::False));
}

#[test]
fn i7_the_setting_is_not_saved_and_a_restart_turns_it_on() {
    let mut fixture = Fixture::vocal_fixture("bs-i7-save");
    fixture.click_beat_checkbox();
    assert!(!fixture.snap_to_beat());
    let saved = fixture.save_as("bs-i7-save");

    let project_files = files_under(&saved);
    assert!(
        project_files.iter().any(|(name, _)| name == "project.json"),
        "保存で project.json が書かれている"
    );
    let settings_dir = fixture.tmp.path().join("settings");
    let mut storage = RecordingStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    let written = project_files
        .into_iter()
        .chain(files_under(&settings_dir))
        .chain(
            storage
                .writes
                .into_iter()
                .map(|(key, value)| (key, value.into_bytes())),
        );
    for (name, bytes) in written {
        for needle in ["snap_to_beat", BEAT_LABEL] {
            assert!(
                !contains_ignore_case(name.as_bytes(), needle)
                    && !contains_ignore_case(&bytes, needle),
                "{name} に {needle} がない"
            );
        }
    }

    let restarted = Fixture::with_config("bs-i7-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert!(restarted.snap_to_beat(), "起動し直すと ON");
    assert_eq!(restarted.beat_checkbox(), Some(Toggled::True));
}

// ---- I8: Alt ----

#[test]
fn i8_alt_turns_the_snap_off_without_moving_the_pointer() {
    let mut fixture = on_beat(lone("bs-i8-on"));
    fixture.press_x(115.0);
    fixture.move_to_x(132.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    fixture.hold(ALT);
    assert_eq!(
        timing_of(&fixture, 1),
        Some((56_160, 14_400)),
        "Alt を押した"
    );
    fixture.assert_snap_lines(&[], "Alt を押した");
    assert_eq!(
        fixture.beat_checkbox(),
        Some(Toggled::True),
        "表示は変わらない"
    );
    fixture.hold(NONE);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300), "Alt を離した");
    fixture.assert_snap_lines(&[125.0], "Alt を離した");
    // Alt を押したまま離すと、自由な位置になる
    fixture.hold(ALT);
    fixture.release_x(132.0);
    assert_eq!(timing_of(&fixture, 1), Some((56_160, 14_400)));
}

#[test]
fn i8_alt_turns_the_snap_on_while_the_setting_is_off() {
    let mut fixture = on_beat(lone("bs-i8-off"));
    fixture.click_beat_checkbox();
    fixture.press_x(115.0);
    fixture.move_to_x(132.0);
    assert_eq!(timing_of(&fixture, 1), Some((56_160, 14_400)));
    fixture.assert_snap_lines(&[], "OFF");
    fixture.hold(ALT);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300), "Alt を押した");
    fixture.assert_snap_lines(&[125.0], "Alt を押した");
    assert_eq!(
        fixture.beat_checkbox(),
        Some(Toggled::False),
        "表示は変わらない"
    );
    fixture.hold(NONE);
    assert_eq!(
        timing_of(&fixture, 1),
        Some((56_160, 14_400)),
        "Alt を離した"
    );
    fixture.assert_snap_lines(&[], "Alt を離した");
}

#[test]
fn i8_alt_on_a_vertical_drag_only_changes_the_semitone_snap() {
    let mut fixture = on_beat(lone("bs-i8-vertical"));
    fixture.press_x(115.0);
    let up = at(&fixture, 117.0, BODY_Y - 10.0);
    fixture.move_to(up);
    assert_eq!(note_of(&fixture, 1).center.manual, Some(Cents(6100.0)));
    fixture.hold(ALT);
    fixture.move_to(up);
    let manual = note_of(&fixture, 1).center.manual;
    assert!(
        manual.is_some_and(|cents| (cents.0 - 6_052.631_578_9).abs() < 0.01),
        "半音に合わせない: {manual:?}"
    );
    assert_eq!(timing_of(&fixture, 1), None);
    fixture.assert_snap_lines(&[], "縦のドラッグ");
}

// ---- I9: 効かない操作と、テンポがない場面 ----

#[test]
fn i9_the_arrow_keys_do_not_snap() {
    // 線 (100 px、125 px) の 1〜8 px の位置から 10 ms 動かす
    for (label, start_ms, key, expected_ms) in [
        ("bs-i9-left", 1020, Key::ArrowLeft, 1010),
        ("bs-i9-right", 1160, Key::ArrowRight, 1170),
        ("bs-i9-near", 1230, Key::ArrowRight, 1240),
    ] {
        let mut fixture = on_beat(scene(
            label,
            vec![timed(1, start_ms, start_ms + 300)],
            Some(voiced(&[(start_ms as usize, start_ms as usize + 300)])),
        ));
        fixture.select_notes_of(0, &[1]);
        assert!(!fixture.press_arrow(NONE, key, false), "{label}: 消費する");
        assert_eq!(timing_of(&fixture, 1), span(expected_ms, 300), "{label}");
    }
}

#[test]
fn i9_the_onset_line_does_not_snap() {
    let mut fixture = on_beat(lone("bs-i9-onset"));
    fixture.turn_onsets_on();
    fixture.press_x(100.0);
    // 始まりを 117 px (125 px の線まで 8 px) へ
    fixture.move_to_x(117.0);
    fixture.release_x(117.0);
    let src = note_of(&fixture, 1).src;
    assert_eq!(
        (src.start, src.end),
        (SourceFrame(56_160), SourceFrame(62_400))
    );
}

#[test]
fn i9_without_a_tempo_the_drag_is_free_and_alt_changes_nothing() {
    let mut fixture = lone("bs-i9-no-tempo");
    fixture.press_x(115.0);
    fixture.move_to_x(132.0);
    assert_eq!(timing_of(&fixture, 1), span(1170, 300));
    fixture.assert_snap_lines(&[], "テンポがない");
    fixture.hold(ALT);
    assert_eq!(timing_of(&fixture, 1), span(1170, 300), "Alt");
    fixture.assert_snap_lines(&[], "Alt");
    fixture.hold(NONE);
    fixture.release_x(132.0);
    assert_eq!(timing_of(&fixture, 1), span(1170, 300));
}

// ---- Review Focus ----

#[test]
fn a_zoom_change_during_the_drag_uses_the_new_spacing_and_distance() {
    // 起動時の `16分` のまま。 100 px/秒では線が 12.5 px おきで、距離は 12.5 / 3 px
    let mut fixture = lone("bs-zoom");
    fixture.set_tempo_120();
    fixture.press_x(115.0);
    fixture.move_to_x(121.0);
    assert_eq!(timing_of(&fixture, 1), span(1060, 300));
    fixture.assert_snap_lines(&[], "100 px/秒では線の間");
    // 200 px/秒にする。 16 分の線が 25 px おきになる
    fixture.lines(-4.0, CTRL);
    assert_close(
        fixture.app().viewport().pixels_per_second,
        200.0,
        "前提: 横の拡大率",
    );
    // 押した点から 32 px = 160 ms。 1125 ms の 16 分の線まで 7 px
    fixture.move_to_x(147.0);
    assert_eq!(timing_of(&fixture, 1), span(1125, 300));
    assert_eq!(fixture.snap_lines().len(), 1);
    fixture.release_x(147.0);
    assert_eq!(timing_of(&fixture, 1), span(1125, 300));
}

#[test]
fn a_track_with_an_offset_snaps_at_the_heard_position() {
    // 補正 +30 ms (本体は x 103〜133) と -30 ms (97〜127)。 手の値は、聞こえる 1250 ms から補正を引いた位置
    for (label, offset, from, to, start) in [
        ("bs-offset-plus", 1440, 118.0, 135.0, 58_560),
        ("bs-offset-minus", -1440, 112.0, 137.0, 61_440),
    ] {
        let mut fixture = on_beat(lone(label));
        let track = fixture.track_id(0);
        assert!(fixture.session_mut().apply(Command::SetOffset {
            track,
            samples: FrameOffset(offset),
        }));
        fixture.harness.run();
        fixture.press_x(from);
        fixture.move_to_x(to);
        assert_eq!(timing_of(&fixture, 1), Some((start, 14_400)), "{label}");
        fixture.assert_snap_lines(&[125.0], label);
    }
}

#[test]
fn the_right_edge_of_a_track_with_an_offset_snaps_at_the_heard_position() {
    let mut fixture = on_beat(lone("bs-offset-edge"));
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track,
        samples: FrameOffset(1440),
    }));
    fixture.harness.run();
    // 聞こえる終わりは 133 px。 143 px から 150 px の線へ、長さは 470 ms
    fixture.press_x(132.0);
    fixture.move_to_x(142.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 470));
    fixture.assert_snap_lines(&[150.0], "右端");
}
