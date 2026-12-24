//! 発音位置の修正の画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f123-onset-edit.md` の
//! `### チェック`・`### 縦線`、検証項目 O1・O2)。
//!
//! 期待値は feature doc の literal。 場面は `app_tests/vocal_editor.rs` の共通の場面 (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音) で、位置は右の領域の左上から測った px で書く。 1 px = 480 サンプル。
//! - 音符 A (識別子 1): 元音源 [48000, 96000) (x 100〜200)、本体の y 33.5〜49.5
//! - 音符 B (識別子 2): 元音源 [144000, 168000) (x 300〜350)、本体の y 14.5〜30.5
//!
//! 縦線は本体の左端の x で、本体の上端の 8 px 上から下端の 8 px 下まで (A は y 25.5〜57.5、B は y 6.5〜38.5)。

use egui::accesskit::{Role, Toggled};
use egui::epaint::ColorMode;
use egui::{Color32, Shape};
use vox_core::{Command, FrameOffset, Note};

use super::note_selection::ids;
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::time_map_view::{moved, voiced_at};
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
    fn turn_onsets_on(&mut self) {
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

// ---- 欄の高さと配置 ----

#[test]
fn the_note_section_is_184_px_and_the_onset_checkbox_is_below_draw_curve() {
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
    // 「自動補正」の欄は 112 px。 その上の「音符」の欄は 184 px で、見出しは欄の上端から 8 px
    let section_bottom = content.bottom() - 112.0;
    assert!(
        near(heading.top(), section_bottom - 184.0 + 8.0),
        "欄の上端: heading {heading:?}, content {content:?}"
    );
    assert!(draw.bottom() <= onset.top(), "「カーブを描く」の下");
    assert!(
        onset.bottom() <= section_bottom,
        "欄の中に全部見える: {onset:?} {section_bottom}"
    );
}
