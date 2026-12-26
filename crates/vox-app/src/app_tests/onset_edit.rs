//! 発音位置の修正の画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f123-onset-edit.md` の
//! `### チェック`・`### 縦線`・`### 止まる所`、検証項目 O1〜O5・O8・O13・O14)。 文は design doc の
//! `### 理由の文の一覧` の発音位置の表。
//!
//! ドラッグのテストは、`app_tests/timing_drag.rs` の場面の部品 (ms で書く音符。 1 px = 10 ms = 480 フレーム = 解析の
//! フレーム 2 つ) を使う。 中心 6000 セントの音符の本体は y 33.5〜49.5、縦線は y 25.5〜57.5。
//!
//! 期待値は feature doc の literal。 場面は `app_tests/vocal_editor.rs` の共通の場面 (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音) で、位置は右の領域の左上から測った px で書く。 1 px = 480 サンプル。
//! - 音符 A (識別子 1): 元音源 [48000, 96000) (x 100〜200)、本体の y 33.5〜49.5
//! - 音符 B (識別子 2): 元音源 [144000, 168000) (x 300〜350)、本体の y 14.5〜30.5
//!
//! 縦線は本体の左端の x で、本体の上端の 8 px 上から下端の 8 px 下まで (A は y 25.5〜57.5、B は y 6.5〜38.5)。

use std::sync::Arc;

use egui::accesskit::{Role, Toggled};
use egui::epaint::ColorMode;
use egui::{Color32, Event, Key, Shape};
use vox_core::{Cents, Command, FrameOffset, Note};

use super::note_selection::{at, ids};
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::time_map_view::{attached_scene, manual_line_ranges, moved, scene, voiced_at};
use super::timing_drag::{
    BODY_Y, displaced_in_front, frames_of_ms, gapped, lone, note_of, timed, timing_of, voiced,
};
use super::timing_menu::{auto, quantize_of};
use super::vocal_editor::{SCROLL_NOTCHES, curve_paths, near, note, note_a, note_b};
use super::*;

const ONSET_LABEL: &str = "発音位置を直す";
const DRAW_LABEL: &str = "カーブを描く";
/// 縦線の色 (`#FFE14D`)。
const ONSET_COLOR: Color32 = Color32::from_rgb(0xFF, 0xE1, 0x4D);

/// 音符 A・B の縦線の (x, 上端の y, 下端の y)。
const LINE_A: (f32, f32, f32) = (100.0, 25.5, 57.5);
const LINE_B: (f32, f32, f32) = (300.0, 6.5, 38.5);

impl Fixture {
    fn edit_onsets(&self) -> bool {
        self.app().vocal_editor().edit_onsets
    }

    /// 「発音位置を直す」のチェックボックスの状態。 表示されていなければ `None`。
    fn onset_checkbox(&self) -> Option<Toggled> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, ONSET_LABEL)
            .and_then(|node| node.accesskit_node().toggled())
    }

    /// 「発音位置を直す」のチェックボックスが無効か。 表示されていなければ `None`。
    fn onset_checkbox_disabled(&self) -> Option<bool> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, ONSET_LABEL)
            .map(|node| node.accesskit_node().is_disabled())
    }

    /// `label` のチェックボックスを押す。
    fn click_check(&mut self, label: &str) {
        let node = self.harness.query_by_role_and_label(Role::CheckBox, label);
        assert!(
            node.is_some(),
            "「{label}」のチェックボックスが表示されている"
        );
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 右ペインを「詳細」にして、「発音位置を直す」を押して ON にする。
    pub(super) fn turn_onsets_on(&mut self) {
        self.show_detail();
        self.click_check(ONSET_LABEL);
        assert!(self.edit_onsets(), "ON にできた");
    }

    /// 描いた縦線の (x, 上端の y, 下端の y) を、右の領域の左上から測り、x の順に返す。 太さは 2 px、向きは縦であることを確かめる。
    #[track_caller]
    fn onset_lines(&self) -> Vec<(f32, f32, f32)> {
        let origin = self.vocal_area().min.to_vec2();
        let mut lines: Vec<(f32, f32, f32)> = self
            .segments()
            .into_iter()
            .filter(|(_, stroke)| stroke.color == ONSET_COLOR)
            .map(|(points, stroke)| {
                assert_eq!(stroke.width, 2.0, "縦線の太さ");
                let (first, second) = (points[0] - origin, points[1] - origin);
                assert!(near(first.x, second.x), "縦の線分: {points:?}");
                (first.x, first.y.min(second.y), first.y.max(second.y))
            })
            .collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        lines
    }

    #[track_caller]
    fn assert_onset_lines(&self, expected: &[(f32, f32, f32)], what: &str) {
        let actual = self.onset_lines();
        assert!(
            actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| near(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2)),
            "{what}: 縦線 {actual:?} は {expected:?} のはず"
        );
    }
}

/// 音符 `notes` と、フレーム `voiced` が有声の解析のフレームを持つ場面。
fn onset_scene(label: &str, notes: Vec<Note>, voiced: &[(usize, usize)]) -> Fixture {
    super::time_map_view::scene(label, notes, Some(voiced_at(voiced)))
}

// ---- O1: チェック ----

#[test]
fn o1_starts_off_and_is_not_saved() {
    let mut fixture = Fixture::vocal_fixture("o1-off");
    assert!(!fixture.edit_onsets(), "起動直後は OFF");
    fixture.show_detail();
    assert_eq!(fixture.onset_checkbox(), Some(Toggled::False));

    fixture.click_check(ONSET_LABEL);
    assert!(fixture.edit_onsets(), "チェックボックスで ON にできる");
    assert_eq!(fixture.onset_checkbox(), Some(Toggled::True));
    fixture.click_check(ONSET_LABEL);
    assert!(!fixture.edit_onsets());
    fixture.click_check(ONSET_LABEL);
    assert!(fixture.edit_onsets());

    // ON のまま保存しても、プロジェクトにもアプリの設定にも eframe の永続化にも書かれない
    let saved = fixture.save_as("o1-off-saved");
    let project_files = files_under(&saved);
    assert!(
        project_files.iter().any(|(name, _)| name == "project.json"),
        "保存で project.json が書かれている"
    );
    let setting_files = files_under(&fixture.tmp.path().join("settings"));
    for (name, bytes) in project_files.iter().chain(&setting_files) {
        for needle in [
            "edit_onsets",
            "editonsets",
            "edit-onsets",
            "onset_edit",
            ONSET_LABEL,
        ] {
            assert!(
                !contains_ignore_case(bytes, needle),
                "{name} に {needle} がない"
            );
        }
    }
    let mut storage = RecordingStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    for (key, value) in &storage.writes {
        assert!(
            !contains_ignore_case(key.as_bytes(), "onset")
                && !contains_ignore_case(value.as_bytes(), "onset"),
            "永続化の保存先に書いたキー {key} と値に onset がない"
        );
    }

    // 同じ設定のフォルダで起動し直すと OFF
    let settings_dir = fixture.tmp.path().join("settings");
    let mut restarted = Fixture::with_config("o1-off-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert!(!restarted.edit_onsets(), "起動し直すと OFF");
    restarted.open_dir(&saved);
    assert!(
        !restarted.edit_onsets(),
        "保存したプロジェクトを開いても OFF"
    );
}

#[test]
fn o1_switching_to_guide_turns_it_off() {
    // 「ガイド」の見出しで切り替える
    let mut fixture = Fixture::vocal_fixture("o1-guide");
    fixture.turn_onsets_on();
    fixture.click_button("ガイド");
    assert!(!fixture.edit_onsets(), "切り替えた後は OFF");
    fixture.show_detail();
    assert_eq!(
        fixture.onset_checkbox(),
        Some(Toggled::False),
        "「詳細」に戻しても OFF のまま"
    );

    // 右ペインを隠している間は ON のまま。 「表示」メニューで「ガイド」にすると OFF
    fixture.click_check(ONSET_LABEL);
    fixture.toggle_panel("右ペイン");
    assert!(
        fixture.app().layout().side_pane.is_none(),
        "右ペインを隠した"
    );
    assert!(fixture.edit_onsets(), "隠している間は ON のまま");
    fixture.assert_onset_lines(&[LINE_A, LINE_B], "右ペインを隠しても線は出る");
    fixture.choose_menu_check("表示", "ガイド");
    assert!(!fixture.edit_onsets(), "メニューで切り替えても OFF");
}

#[test]
fn o1_new_project_open_and_target_switch_keep_it() {
    let mut fixture = Fixture::vocal_fixture("o1-keep");
    fixture.turn_onsets_on();
    let saved = fixture.save_as("o1-keep-saved");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(fixture.edit_onsets(), "新規の後も ON のまま");
    fixture.open_dir(&saved);
    assert!(fixture.edit_onsets(), "開いた後も ON のまま");

    // 表示対象の切り替え
    let mut fixture = super::other_vocal_overlay::two_covers_with_first_selected("o1-keep-target");
    fixture.install_analysis_on(0, vec![note_a()], Some(voiced_at(&[(200, 400)])));
    fixture.turn_onsets_on();
    fixture.click_row(1);
    assert!(fixture.edit_onsets(), "表示対象を替えても ON のまま");
    fixture.click_row(0);
    assert!(fixture.edit_onsets());
}

#[test]
fn o1_disabled_without_target_notes_or_frames() {
    // 表示対象がない
    let mut fixture = Fixture::new("o1-none");
    fixture.show_detail();
    assert_eq!(
        fixture.onset_checkbox_disabled(),
        Some(true),
        "表示対象なし"
    );

    // 音符が 0 個
    let mut fixture = onset_scene("o1-zero", Vec::new(), &[(200, 400)]);
    fixture.show_detail();
    assert_eq!(fixture.onset_checkbox_disabled(), Some(true), "音符 0 個");

    // 解析のフレームの値がない
    let mut fixture = super::time_map_view::scene("o1-frames", vec![note_a()], None);
    fixture.show_detail();
    assert_eq!(
        fixture.onset_checkbox_disabled(),
        Some(true),
        "解析のフレームの値がない"
    );
    fixture.click_check(ONSET_LABEL);
    assert!(!fixture.edit_onsets(), "無効の間は押しても ON にならない");

    // 音符が 1 個
    let mut fixture = onset_scene("o1-one", vec![note_a()], &[(200, 400)]);
    fixture.show_detail();
    assert_eq!(fixture.onset_checkbox_disabled(), Some(false), "音符 1 個");
    fixture.click_check(ONSET_LABEL);
    assert!(fixture.edit_onsets());
}

#[test]
fn o1_onsets_and_draw_curve_turn_each_other_off() {
    let mut fixture = Fixture::vocal_fixture("o1-exclusive");
    fixture.show_detail();

    fixture.click_check(DRAW_LABEL);
    assert!(fixture.app().vocal_editor().draw_curve);
    fixture.click_check(ONSET_LABEL);
    assert!(fixture.edit_onsets());
    assert!(!fixture.app().vocal_editor().draw_curve, "描くほうは OFF");

    fixture.click_check(DRAW_LABEL);
    assert!(fixture.app().vocal_editor().draw_curve);
    assert!(!fixture.edit_onsets(), "発音位置のほうは OFF");

    // OFF にするときは、もう一方を ON にしない
    fixture.click_check(DRAW_LABEL);
    assert!(!fixture.app().vocal_editor().draw_curve);
    assert!(!fixture.edit_onsets());
}

// ---- O2: 縦線 ----

#[test]
fn o2_lines_only_while_on_at_every_note_start() {
    // 3 つ目は無音にした音符 (x 500〜550、本体の y 33.5〜49.5)
    let mut muted = note(3, 240_000, 24000, 6000.0, 1.0);
    muted.muted = true;
    let mut fixture = onset_scene(
        "o2-all",
        vec![note_a(), note_b(), muted],
        &[(200, 400), (600, 700), (1000, 1100)],
    );
    fixture.assert_onset_lines(&[], "OFF");

    fixture.turn_onsets_on();
    fixture.assert_onset_lines(&[LINE_A, LINE_B, (500.0, 25.5, 57.5)], "ON");

    fixture.click_check(ONSET_LABEL);
    fixture.assert_onset_lines(&[], "OFF にした後");
}

#[test]
fn o2_lines_follow_the_hand_moved_start_and_the_offset() {
    // 開始位置を手で 10 px (4800) 後ろへ動かした音符: 線は x 110
    let mut fixture = onset_scene(
        "o2-moved",
        vec![moved(note(1, 48000, 48000, 6000.0, 1.0), 52800, 48000)],
        &[(200, 400)],
    );
    fixture.turn_onsets_on();
    fixture.assert_onset_lines(&[(110.0, 25.5, 57.5)], "手で動かした位置");

    // 開始位置補正 24000 (50 px) を足すと x 160
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track,
        samples: FrameOffset(24000),
    }));
    fixture.harness.run();
    fixture.assert_onset_lines(&[(160.0, 25.5, 57.5)], "開始位置補正も足す");
}

#[test]
fn o2_no_lines_on_the_overlay_notes_or_on_a_track_without_frames() {
    let mut fixture = super::other_vocal_overlay::two_covers_with_first_selected("o2-overlay");
    fixture.install_analysis_on(0, vec![note_a()], Some(voiced_at(&[(200, 400)])));
    fixture.turn_onsets_on();
    // 半透明の音符 (x 250〜350) には出ない
    fixture.assert_onset_lines(&[LINE_A], "表示対象の音符だけ");

    // 解析のフレームの値のないトラックに替える (A は半透明になる)
    fixture.click_row(1);
    fixture.assert_onset_lines(&[], "フレームの値のないトラック");
    assert_eq!(fixture.onset_checkbox_disabled(), Some(true));
    assert_eq!(
        fixture.onset_checkbox(),
        Some(Toggled::True),
        "値は ON のまま"
    );
    assert!(fixture.edit_onsets());

    // 表示対象を戻すと縦の表示位置が置き直されるので、場面の位置に合わせ直す
    fixture.click_row(0);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.assert_onset_lines(&[LINE_A], "戻すと出る");
}

#[test]
fn o2_lines_are_above_the_notes_and_curve_and_below_the_playhead() {
    let mut fixture = Fixture::vocal_fixture("o2-order");
    fixture.turn_onsets_on();
    let area = fixture.vocal_area();
    assert!(!curve_paths(&fixture).is_empty(), "前提: カーブが描かれる");
    let shapes = fixture.clipped_shapes();
    let is_line = |shape: &Shape| matches!(shape, Shape::LineSegment { stroke, .. } if stroke.color == ONSET_COLOR);
    let lines: Vec<usize> = (0..shapes.len())
        .filter(|&i| is_line(&shapes[i].1))
        .collect();
    assert_eq!(lines.len(), 2, "縦線は 2 本");
    for &i in &lines {
        assert_eq!(shapes[i].0, area, "縦線は音符の領域で切る");
    }
    let curve = Color32::from_rgb(0xFF, 0xE2, 0xC2);
    let last_note_or_curve = shapes
        .iter()
        .enumerate()
        .rfind(|(_, (_, shape))| match shape {
            Shape::Rect(rect) => rect.fill == super::vocal_editor::note_fill(),
            Shape::Path(path) => path.stroke.color == ColorMode::Solid(curve),
            _ => false,
        });
    let playhead = shapes.iter().position(|(clip, shape)| {
        *clip == area
            && matches!(shape, Shape::LineSegment { points, stroke }
                if stroke.color == Color32::WHITE && near(points[0].x, points[1].x))
    });
    assert!(last_note_or_curve.is_some() && playhead.is_some(), "前提");
    let (Some((last, _)), Some(playhead)) = (last_note_or_curve, playhead) else {
        return;
    };
    assert!(last < lines[0], "縦線は、すべての音符とカーブの後に描く");
    assert!(lines[1] < playhead, "縦線は、再生位置の線の前に描く");
    assert_eq!(fixture.selected_note_ids(), ids(&[]), "線は選択を変えない");
}

// ---- O2: 隣に押されて始まりが動いた音符 ----

#[test]
fn o2_the_line_of_a_note_pushed_by_its_neighbor_is_at_the_moved_start() {
    // 音符 1 を手で 10 px 後ろへ動かしてあり、手で決めていない音符 2 の始まりは、元の 96000 (x 200) でなく
    // 100800 (x 210) にある
    let mut fixture = attached_scene("o2-pushed");
    fixture.turn_onsets_on();
    fixture.assert_onset_lines(&[(110.0, 25.5, 57.5), (210.0, 25.5, 57.5)], "写した位置");
}

// ---- 線と本体のドラッグの部品 ----

/// 音符 `id` の (始まり, 終わり) (元音源のフレーム)。
#[track_caller]
pub(super) fn src_of(fixture: &Fixture, id: u64) -> (u64, u64) {
    let src = note_of(fixture, id).src;
    (src.start.0, src.end.0)
}

/// ms で書いた (始まり, 終わり)。
fn src_ms(start_ms: i64, end_ms: i64) -> (u64, u64) {
    (frames_of_ms(start_ms) as u64, frames_of_ms(end_ms) as u64)
}

/// 接する 2 つ (1000〜1300、1300〜1600)。 本体は x 100〜130、130〜160。
fn joined(label: &str) -> Fixture {
    scene(
        label,
        vec![timed(1, 1000, 1300), timed(2, 1300, 1600)],
        Some(voiced(&[(1000, 1600)])),
    )
}

impl Fixture {
    /// `from` を押し、`to` へ動かして離す (右の領域の px)。
    fn drag_between(&mut self, from: (f32, f32), to: (f32, f32)) {
        let press = at(self, from.0, from.1);
        self.press_with(press, NONE);
        let to = at(self, to.0, to.1);
        self.move_to(to);
        self.release_with(to, NONE);
        self.harness.run();
    }

    /// `from` を押し、`to` へ動かす (押したまま)。
    fn press_and_move(&mut self, from: (f32, f32), to: (f32, f32)) {
        let press = at(self, from.0, from.1);
        self.press_with(press, NONE);
        let to = at(self, to.0, to.1);
        self.move_to(to);
    }

    fn pointer_cursor(&mut self, x: f32, y: f32) -> egui::CursorIcon {
        let pos = at(self, x, y);
        self.hover(pos);
        self.cursor_icon()
    }

    /// 描いている文のうち、止まった理由の文。
    fn reason_texts(&self) -> Vec<String> {
        self.painted_texts()
            .into_iter()
            .filter(|text| text.contains("これ以上動かせません"))
            .collect()
    }
}

const RESIZE: egui::CursorIcon = egui::CursorIcon::ResizeHorizontal;

// ---- O3: クリックとドラッグ ----

#[test]
fn o3_a_line_is_dragged_from_4_px_and_clicked_below_it() {
    let mut fixture = lone("o3-threshold");
    fixture.turn_onsets_on();
    let history = fixture.history();

    fixture.press_and_move((100.0, BODY_Y), (103.9, BODY_Y));
    assert!(
        !fixture.session().in_transaction(),
        "3.9 px はドラッグでない"
    );
    let pos = at(&fixture, 103.9, BODY_Y);
    fixture.release_with(pos, NONE);
    fixture.harness.run();
    assert_eq!(src_of(&fixture, 1), src_ms(1000, 1300));
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "クリックで選ぶ");

    fixture.press_and_move((100.0, BODY_Y), (104.0, BODY_Y));
    assert!(fixture.session().in_transaction(), "4 px でドラッグ");
    assert_eq!(src_of(&fixture, 1), src_ms(1040, 1300));
    let pos = at(&fixture, 104.0, BODY_Y);
    fixture.release_with(pos, NONE);
    fixture.harness.run();
    assert_eq!(src_of(&fixture, 1), src_ms(1040, 1300));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn o3_a_vertical_movement_on_a_line_is_a_click() {
    let mut fixture = lone("o3-vertical");
    fixture.turn_onsets_on();
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    fixture.press_and_move((100.0, BODY_Y), (100.0, BODY_Y + 40.0));
    assert!(!fixture.session().in_transaction(), "横の動きがない");
    let pos = at(&fixture, 100.0, BODY_Y + 40.0);
    fixture.release_with(pos, NONE);
    fixture.harness.run();
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
    assert_eq!(
        fixture.selected_note_ids(),
        ids(&[1]),
        "押した位置の本体のクリック"
    );
}

#[test]
fn o3_dragging_a_body_or_a_right_edge_changes_nothing() {
    let mut fixture = gapped("o3-body");
    fixture.turn_onsets_on();
    // 音符 2 を選んでから、音符 1 の本体と右端をドラッグする
    fixture.click_note(155.0, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[2]), "前提");
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    for (what, from, to) in [
        ("本体の横", (115.0, BODY_Y), (135.0, BODY_Y)),
        ("本体の縦", (115.0, BODY_Y), (115.0, BODY_Y - 40.0)),
        ("右端の横", (129.0, BODY_Y), (119.0, BODY_Y)),
        ("右端の縦", (129.0, BODY_Y), (129.0, BODY_Y - 40.0)),
    ] {
        fixture.press_and_move(from, to);
        assert!(!fixture.session().in_transaction(), "{what}");
        assert_eq!(fixture.selected_note_ids(), ids(&[2]), "{what}: 最中の選択");
        let pos = at(&fixture, to.0, to.1);
        fixture.release_with(pos, NONE);
        fixture.harness.run();
        assert!(
            Arc::ptr_eq(&document, fixture.session().document()),
            "{what}"
        );
        assert_eq!(fixture.history(), history, "{what}");
        assert_eq!(fixture.selected_note_ids(), ids(&[2]), "{what}");
    }
}

#[test]
fn o3_a_body_click_selects_like_off() {
    let mut fixture = gapped("o3-click");
    fixture.turn_onsets_on();
    for (x, mods, expected) in [
        (115.0, NONE, &[1][..]),
        (155.0, CTRL, &[1, 2]),
        (155.0, CTRL, &[1]),
        (115.0, NONE, &[1]),
        (195.0, SHIFT, &[1, 2, 3]),
        (155.0, NONE, &[2]),
    ] {
        fixture.click_note(x, mods);
        assert_eq!(fixture.selected_note_ids(), ids(expected), "x {x}");
    }
    let empty = at(&fixture, 60.0, BODY_Y);
    fixture.click_at(empty);
    assert_eq!(fixture.selected_note_ids(), ids(&[]), "空いた場所");
}

#[test]
fn o3_dragging_from_an_empty_place_selects_a_range() {
    let mut fixture = gapped("o3-range");
    fixture.turn_onsets_on();
    fixture.drag_between((60.0, 10.0), (150.0, 60.0));
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
}

#[test]
fn o3_dragging_a_line_keeps_the_selection() {
    // 線の上だが本体の外 (y 27) と、本体の上 (y 41.5) の両方
    for (label, y) in [("o3-keep-outside", 27.0), ("o3-keep-body", BODY_Y)] {
        let mut fixture = gapped(label);
        fixture.turn_onsets_on();
        fixture.click_note(155.0, NONE);
        fixture.click_note(195.0, CTRL);
        fixture.drag_between((100.0, y), (110.0, y));
        assert_eq!(src_of(&fixture, 1), src_ms(1100, 1300), "{label}: 線が動く");
        assert_eq!(fixture.selected_note_ids(), ids(&[2, 3]), "{label}");
    }
}

// ---- O4: つかむ範囲と、ポインターの形 ----

#[test]
fn o4_a_line_is_grabbed_4_px_on_each_side_and_as_high_as_it_is() {
    for (x, y, grabbed) in [
        (96.0, BODY_Y, true),
        (104.0, BODY_Y, true),
        (95.5, BODY_Y, false),
        (104.5, BODY_Y, false),
        (100.0, 25.5, true),
        (100.0, 57.5, true),
        (100.0, 25.0, false),
        (100.0, 58.0, false),
    ] {
        let mut fixture = lone("o4-grab");
        fixture.turn_onsets_on();
        let cursor = fixture.pointer_cursor(x, y);
        assert_eq!(cursor == RESIZE, grabbed, "({x}, {y}) のポインター");
        // つかめたときだけ始まりが 100 ms 後ろへ動く
        fixture.drag_between((x, y), (x + 10.0, y));
        let start = if grabbed { 1100 } else { 1000 };
        assert_eq!(src_of(&fixture, 1), src_ms(start, 1300), "({x}, {y})");
    }
}

#[test]
fn o4_the_nearest_line_is_grabbed_and_a_tie_goes_to_the_front_note() {
    // 線は x 100 と 106
    for (x, grabbed) in [(102.0, 1), (103.0, 2), (104.0, 2)] {
        let mut fixture = scene(
            "o4-nearest",
            vec![timed(1, 1000, 1060), timed(2, 1060, 1300)],
            Some(voiced(&[(1000, 1300)])),
        );
        fixture.turn_onsets_on();
        fixture.drag_between((x, BODY_Y), (x + 4.0, BODY_Y));
        let starts = (src_of(&fixture, 1).0, src_of(&fixture, 2).0);
        let (first, second) = if grabbed == 1 {
            (1040, 1060)
        } else {
            (1000, 1100)
        };
        assert_eq!(
            starts,
            (frames_of_ms(first) as u64, frames_of_ms(second) as u64),
            "x {x}"
        );
    }
}

#[test]
fn o4_the_right_edge_does_not_work_while_on() {
    let mut fixture = joined("o4-edge");
    fixture.turn_onsets_on();
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    // 境目の線の 4.5 px 左は、前の音符の右端の範囲 (124〜130)。 2 の右端 (158) も同じ
    for x in [125.5, 158.0] {
        assert_eq!(
            fixture.pointer_cursor(x, BODY_Y),
            egui::CursorIcon::Default,
            "x {x}"
        );
        fixture.drag_between((x, BODY_Y), (x + 10.0, BODY_Y));
        assert!(
            Arc::ptr_eq(&document, fixture.session().document()),
            "x {x}"
        );
        assert_eq!(fixture.history(), history, "x {x}");
    }
    fixture.click_check(ONSET_LABEL);
    assert_eq!(fixture.pointer_cursor(125.5, BODY_Y), RESIZE, "OFF の右端");
    assert_eq!(fixture.pointer_cursor(158.0, BODY_Y), RESIZE, "OFF の右端");
}

#[test]
fn o4_the_pointer_is_a_resize_cursor_over_a_line_and_while_it_is_dragged() {
    let mut fixture = lone("o4-cursor");
    assert_eq!(
        fixture.pointer_cursor(100.0, 27.0),
        egui::CursorIcon::Default,
        "OFF"
    );
    fixture.turn_onsets_on();
    assert_eq!(fixture.pointer_cursor(100.0, 27.0), RESIZE, "本体の外の線");

    // 押しただけ (ドラッグになる前) は変えない
    let press = at(&fixture, 100.0, BODY_Y);
    fixture.press_with(press, NONE);
    assert_eq!(
        fixture.cursor_icon(),
        egui::CursorIcon::Default,
        "押しただけ"
    );
    fixture.release_with(press, NONE);
    fixture.harness.run();

    fixture.press_and_move((100.0, BODY_Y), (110.0, BODY_Y));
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
fn o4_no_resize_cursor_on_a_line_under_the_note_menu() {
    let mut fixture = lone("o4-menu");
    fixture.turn_onsets_on();
    assert_eq!(fixture.pointer_cursor(102.0, 45.0), RESIZE, "前提");
    fixture.open_note_menu_at(at(&fixture, 100.0, 35.0));
    let under = at(&fixture, 102.0, 45.0);
    assert!(
        !crate::panels::is_base_layer_at(&fixture.harness.ctx, under),
        "前提: メニューの下"
    );
    assert_ne!(fixture.pointer_cursor(102.0, 45.0), RESIZE);
}

// ---- O5: 始まりの位置 ----

#[test]
fn o5_moving_the_1300_ms_line_by_10_px_moves_both_ends_to_1400_ms() {
    let mut fixture = joined("o5-screen");
    fixture.turn_onsets_on();
    fixture.drag_between((130.0, BODY_Y), (140.0, BODY_Y));
    assert_eq!(src_of(&fixture, 1), src_ms(1000, 1400));
    assert_eq!(src_of(&fixture, 2), src_ms(1400, 1600));
    fixture.assert_onset_lines(&[(100.0, 25.5, 57.5), (140.0, 25.5, 57.5)], "動かした後");
}

// ---- O8: 止まった理由 ----

const PREVIOUS_TOO_SHORT: &str = "前の音符がなくなるため、これ以上動かせません。1 つの音符にするときは、前の音符と結合してください。";
const NOTE_TOO_SHORT: &str =
    "音符がなくなるため、これ以上動かせません。音符を消すときは、無音にしてください。";
const PREVIOUS_END: &str = "前の音符の終わりに届いたため、これ以上動かせません。離してからもう一度ドラッグすると、前の音符の終わりも一緒に動かせます。";
const SONG_START: &str = "曲の頭に届いたため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。";
const HEARD_POSITION: &str = "この音符か近くの音符のタイミングを変えてあるため、これ以上動かせません。先にその音符の「タイミングを元に戻す」を使うと動かせます。";

/// 線 (x `from`) を押して、止まる位置ちょうど `limit` では文がなく、その 0.5 px 先 (解析のフレーム 1 つ) で `reason` が出る。
#[track_caller]
fn check_reason(mut fixture: Fixture, from: f32, limit: f32, beyond: f32, reason: &str) {
    fixture.turn_onsets_on();
    fixture.press_and_move((from, BODY_Y), (limit, BODY_Y));
    assert_eq!(fixture.reason_texts(), [""; 0], "止まる位置ちょうど");
    let to = at(&fixture, beyond, BODY_Y);
    fixture.move_to(to);
    assert_eq!(fixture.reason_texts(), [reason], "先");
    assert!(
        !fixture
            .painted_texts()
            .iter()
            .any(|text| text.ends_with(" ms")),
        "量の文は出ない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.reason_texts(), [""; 0], "離すと消える");
}

#[test]
fn o8_a_previous_note_of_one_frame() {
    // 前の音符が 1 フレーム (5 ms) になるのは 1005 ms (x 100.5)
    check_reason(joined("o8-1"), 130.0, 100.5, 100.0, PREVIOUS_TOO_SHORT);
}

#[test]
fn o8_the_note_itself_of_one_frame() {
    // 自分が 1 フレームになるのは 1595 ms (x 159.5)
    check_reason(joined("o8-2"), 130.0, 159.5, 160.0, NOTE_TOO_SHORT);
}

#[test]
fn o8_the_end_of_a_previous_note_after_a_gap() {
    // 2 の線は x 140。 前の音符の終わりは 1300 ms (x 130)
    check_reason(gapped("o8-3"), 140.0, 130.0, 129.5, PREVIOUS_END);
}

#[test]
fn o8_the_song_start() {
    let fixture = scene(
        "o8-4",
        vec![timed(1, 100, 400)],
        Some(voiced(&[(100, 400)])),
    );
    check_reason(fixture, 10.0, 0.0, -0.5, SONG_START);
}

#[test]
fn o8_a_heard_position_that_cannot_be_kept() {
    // 1 は 9600 に置く手の値を持つが、2 と 3 が 100 ms になる 9500 までしか行けない。 2 は 9800〜9900 (x 980〜990)
    // で最短なので、2 の線は後ろへ動かすと 2 が最短を割り、端を保てない
    let mut fixture = displaced_in_front("o8-5");
    fixture.turn_onsets_on();
    fixture.press_and_move((980.0, BODY_Y), (990.0, BODY_Y));
    assert_eq!(fixture.reason_texts(), [HEARD_POSITION]);
    for (x, expected) in [(980.0, &[][..]), (980.5, &[HEARD_POSITION][..])] {
        let to = at(&fixture, x, BODY_Y);
        fixture.move_to(to);
        assert_eq!(fixture.reason_texts(), expected, "x {x}");
        assert_eq!(src_of(&fixture, 2), src_ms(9400, 9700), "x {x}");
    }
}

// ---- f138: 補正のために止まった理由 ----

const CORRECTED_POSITION: &str = "この音符か近くの音符のタイミングを補正してあるため、これ以上動かせません。先にその音符を選び、「詳細」の「選択中の音符の補正を消す」を使うと動かせます。音の高さの補正も一緒に消えます。";

#[test]
fn f138_a_corrected_position_that_cannot_be_kept() {
    // 1 は自動の値で 9300〜9400 の最短 (100 ms) に縮んでいる。 2 の線 (x 940) を前へ動かすと 1 が最短を割る
    let mut fixture = scene(
        "f138-reason",
        vec![auto(timed(1, 9100, 9400), 9300, 100), timed(2, 9400, 9700)],
        Some(voiced(&[(9100, 9700)])),
    );
    assert_eq!(quantize_of(&fixture, 2), None, "前提");
    fixture.turn_onsets_on();
    let history = fixture.history();

    fixture.press_and_move((940.0, BODY_Y), (950.0, BODY_Y));
    assert_eq!(fixture.reason_texts(), [""; 0], "後ろへは動く");
    for (x, expected) in [(940.0, &[][..]), (939.5, &[CORRECTED_POSITION][..])] {
        let to = at(&fixture, x, BODY_Y);
        fixture.move_to(to);
        assert_eq!(fixture.reason_texts(), expected, "x {x}");
        assert_eq!(src_of(&fixture, 2), src_ms(9400, 9700), "x {x}");
    }
    let to = at(&fixture, 939.5, BODY_Y);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history, "動いていないので積まない");
}

// ---- O13: 白い線 ----

#[test]
fn o13_the_moved_note_and_its_previous_note_get_the_manual_line() {
    let mut fixture = joined("o13-lines");
    fixture.turn_onsets_on();
    assert!(manual_line_ranges(&fixture).is_empty(), "前提");
    fixture.drag_between((130.0, BODY_Y), (140.0, BODY_Y));
    let actual = manual_line_ranges(&fixture);
    let expected = [(100.0, 140.0), (140.0, 160.0)];
    assert!(
        actual.len() == expected.len()
            && actual
                .iter()
                .zip(expected)
                .all(|(a, b)| near(a.0, b.0) && near(a.1, b.1)),
        "手で直した線 {actual:?} は {expected:?} のはず"
    );
    assert_eq!(timing_of(&fixture, 1), None, "タイミングの手の値は書かない");
}

// ---- O14: 履歴 ----

#[test]
fn o14_one_drag_is_one_history_step_and_undo_restores_both_notes() {
    let mut fixture = joined("o14-undo");
    fixture.turn_onsets_on();
    let history = fixture.history();
    fixture.press_and_move((130.0, BODY_Y), (135.0, BODY_Y));
    let to = at(&fixture, 140.0, BODY_Y);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(src_of(&fixture, 2), src_ms(1400, 1600));

    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(src_of(&fixture, 1), src_ms(1000, 1300));
    assert_eq!(src_of(&fixture, 2), src_ms(1300, 1600));

    // Undo の後も、同じ線をもう一度ドラッグできる
    fixture.drag_between((130.0, BODY_Y), (140.0, BODY_Y));
    assert_eq!(src_of(&fixture, 2), src_ms(1400, 1600));
    // 続けてもう一度。 今の版から計画を作り直すので、1400 ms から動く
    fixture.drag_between((140.0, BODY_Y), (150.0, BODY_Y));
    assert_eq!(src_of(&fixture, 1), src_ms(1000, 1500));
    assert_eq!(src_of(&fixture, 2), src_ms(1500, 1600));
}

#[test]
fn o14_releasing_at_the_press_position_pushes_nothing() {
    let mut fixture = joined("o14-back");
    fixture.turn_onsets_on();
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    // 限界を越えてから、押した位置へ戻して離す
    fixture.press_and_move((130.0, BODY_Y), (50.0, BODY_Y));
    assert_eq!(src_of(&fixture, 2), src_ms(1005, 1600), "限界で止まる");
    let press = at(&fixture, 130.0, BODY_Y);
    fixture.move_to(press);
    assert_eq!(src_of(&fixture, 2), src_ms(1300, 1600), "戻る");
    fixture.release_with(press, NONE);
    fixture.harness.run();
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn o14_the_neighbor_boundary_pushes_one_step() {
    let mut fixture = joined("o14-neighbor");
    fixture.turn_onsets_on();
    let history = fixture.history();
    // 0.5 px は解析のフレーム 1 つ (5 ms)
    fixture.press_and_move((130.0, BODY_Y), (140.0, BODY_Y));
    let to = at(&fixture, 130.5, BODY_Y);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(src_of(&fixture, 2), src_ms(1305, 1600));
    assert_eq!(fixture.history(), history + 1);
}

// ---- ドラッグの取り消し ----

#[test]
fn losing_focus_during_a_line_drag_commits_it() {
    let mut fixture = joined("o-focus");
    fixture.turn_onsets_on();
    let history = fixture.history();
    fixture.press_and_move((130.0, BODY_Y), (140.0, BODY_Y));
    fixture.harness.event(Event::WindowFocused(false));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(src_of(&fixture, 2), src_ms(1400, 1600));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn replacing_the_document_during_a_line_drag_does_not_commit_it() {
    let mut fixture = joined("o-replace");
    fixture.turn_onsets_on();
    fixture.press_and_move((130.0, BODY_Y), (140.0, BODY_Y));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(fixture.cursor_icon(), RESIZE, "ドラッグの最中");
    fixture.replace_by_opening_a_project("cover.wav");
    assert!(!fixture.session().in_transaction());
    assert_ne!(
        fixture.cursor_icon(),
        RESIZE,
        "押したままでも、線のドラッグは終わっている"
    );
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    let to = at(&fixture, 150.0, BODY_Y);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
}

// ---- 線を押している間の、表示対象の切り替え ----

/// 2 つの歌ってみたボーカルが、どちらも音符 A (識別子 1。 1000〜2000 ms、x 100〜200) を持つ場面。 表示対象は 1 つ目。
fn two_lines(label: &str) -> Fixture {
    let mut fixture = super::other_vocal_overlay::two_covers_with_first_selected(label);
    fixture.install_analysis_on(0, vec![note_a()], Some(voiced_at(&[(200, 400)])));
    fixture.install_analysis_on(1, vec![note_a()], Some(voiced_at(&[(200, 400)])));
    fixture.turn_onsets_on();
    fixture
}

/// `index` 番目のトラックの先頭の音符の始まり (元音源のフレーム)。
#[track_caller]
fn first_start(fixture: &Fixture, index: usize) -> u64 {
    let analysis = fixture.session().document().tracks()[index]
        .analysis
        .as_ref();
    assert!(analysis.is_some(), "解析結果がある");
    analysis.map_or(0, |analysis| analysis.phrases[0].notes()[0].src.start.0)
}

impl Fixture {
    /// 左ボタンを押したまま、表示対象を `index` 番目のトラックにする。
    #[track_caller]
    pub(super) fn switch_target(&mut self, index: usize) {
        let id = self.track_id(index);
        self.harness.state_mut().select_track_for_test(id);
        self.harness.run();
        assert_eq!(self.app().selected_track(), Some(id), "前提: 切り替わった");
    }
}

#[test]
fn switching_the_target_before_the_drag_starts_moves_nothing() {
    let mut fixture = two_lines("o-switch-press");
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    let press = at(&fixture, 100.0, BODY_Y);
    fixture.press_with(press, NONE);
    fixture.switch_target(1);
    let to = at(&fixture, 110.0, BODY_Y);
    fixture.move_to(to);
    assert!(!fixture.session().in_transaction(), "始めない");
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(
        first_start(&fixture, 1),
        48_000,
        "切り替え先の同じ番号の音符"
    );
    assert_eq!(first_start(&fixture, 0), 48_000, "押した音符");
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
}

#[test]
fn switching_the_target_during_the_drag_keeps_the_value() {
    let mut fixture = two_lines("o-switch-drag");
    let history = fixture.history();
    fixture.press_and_move((100.0, BODY_Y), (110.0, BODY_Y));
    assert_eq!(first_start(&fixture, 0), 52_800, "前提");
    fixture.switch_target(1);
    let to = at(&fixture, 120.0, BODY_Y);
    fixture.move_to(to);
    assert_eq!(first_start(&fixture, 0), 52_800, "動かしても値を変えない");
    assert_eq!(first_start(&fixture, 1), 48_000);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(first_start(&fixture, 0), 52_800, "切り替え前の値で確定する");
    assert_eq!(first_start(&fixture, 1), 48_000);
    assert_eq!(fixture.history(), history + 1);
}

// ---- 境目の線のクリック ----

#[test]
fn a_click_on_the_boundary_line_selects_the_later_note_while_on_and_the_earlier_while_off() {
    // 接する 2 つの境目は x 130。 ON は右端を探さないので前面の (後ろの) 音符、OFF は前の音符の右端
    let mut fixture = joined("o-boundary-click");
    fixture.turn_onsets_on();
    fixture.click_note(130.0, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[2]), "ON");

    fixture.click_check(ONSET_LABEL);
    fixture.click_note(130.0, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "OFF");
}

// ---- ON の間のほかの操作 ----

#[test]
fn the_note_menu_and_the_keys_work_while_on() {
    let mut fixture = lone("o-keys");
    fixture.turn_onsets_on();
    fixture.open_note_menu_at(at(&fixture, 115.0, BODY_Y));
    fixture.press_note_menu_item("無音にする");
    assert!(note_of(&fixture, 1).muted, "右クリックのメニュー");

    fixture.click_note(115.0, NONE);
    fixture.press_key_in_one_frame(NONE, Key::ArrowUp);
    fixture.harness.run();
    assert_eq!(note_of(&fixture, 1).center.manual, Some(Cents(6100.0)));
}

#[test]
fn without_analysis_frames_the_body_drag_works_while_on() {
    let mut fixture = scene("o-no-frames", vec![timed(1, 1000, 1300)], None);
    // チェックは選べないので、値を直接 ON にする (「詳細」でないと OFF に戻る)
    fixture.show_detail();
    fixture.harness.state_mut().vocal_editor_mut().edit_onsets = true;
    fixture.harness.run();
    assert!(fixture.edit_onsets(), "前提: ON のまま");
    fixture.drag_between((115.0, BODY_Y), (115.0, BODY_Y - 19.0));
    assert_eq!(note_of(&fixture, 1).center.manual, Some(Cents(6100.0)));
}

#[test]
fn o8_no_text_while_the_line_is_inside_the_range() {
    let mut fixture = lone("o8-inside");
    fixture.turn_onsets_on();
    fixture.press_and_move((100.0, BODY_Y), (110.0, BODY_Y));
    assert_eq!(src_of(&fixture, 1), src_ms(1100, 1300), "前提");
    assert_eq!(fixture.reason_texts(), [""; 0]);
}

// ---- 欄の高さと配置 ----

#[test]
fn the_note_section_is_242_px_and_the_onset_checkbox_is_below_draw_curve() {
    let mut fixture = Fixture::vocal_fixture("o-layout");
    fixture.show_detail();
    let content = fixture.inspector_rect();
    let heading = fixture
        .harness
        .query_by_role_and_label(Role::Label, "音符")
        .map(|node| node.rect());
    let draw = fixture
        .harness
        .query_by_role_and_label(Role::CheckBox, DRAW_LABEL)
        .map(|node| node.rect());
    let onset = fixture
        .harness
        .query_by_role_and_label(Role::CheckBox, ONSET_LABEL)
        .map(|node| node.rect());
    assert!(
        heading.is_some() && draw.is_some() && onset.is_some(),
        "見出しと 2 つのチェックボックスがある"
    );
    let (Some(heading), Some(draw), Some(onset)) = (heading, draw, onset) else {
        return;
    };
    // 「自動補正」の欄は 177 px。 その上の「音符」の欄は 242 px で、見出しは欄の上端から 8 px
    let section_bottom = content.bottom() - 177.0;
    assert!(
        near(heading.top(), section_bottom - 242.0 + 8.0),
        "欄の上端: heading {heading:?}, content {content:?}"
    );
    assert!(draw.bottom() <= onset.top(), "「カーブを描く」の下");
    assert!(
        onset.bottom() <= section_bottom,
        "欄の中に全部見える: {onset:?} {section_bottom}"
    );
}
