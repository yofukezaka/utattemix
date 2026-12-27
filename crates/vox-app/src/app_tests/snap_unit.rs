//! 合わせる単位の画面のテスト (feature doc `docs/superpowers/specs/2026-12-25-f179-snap-unit.md` の検証項目 U4〜U8・U10 と、
//! `2026-12-25-f184-snap-coarsen-threshold.md` の検証項目 C2)。
//!
//! 場面は `app_tests/timing_drag.rs` の `lone` (音符は x 100〜130) に 120 BPM (起点 0 秒) を置いたもので、合わせる単位は
//! 起動時の `16分`。 100 px/秒では 16 分の線が 12.5 px (125 ms) おきで、x = 100, 112.5, 125, …。 吸い付く距離は 12.5 / 3 px。

use std::sync::Arc;

use super::vocal_editor::near;
use eframe::egui::{Modifiers, Rect, Shape, Vec2};
use egui::accesskit::{Role, Toggled};
use vox_core::{Command, Seconds, SnapUnit};

use super::autosave::recovery_scene;
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::project::CONFIRM;
use super::timing_drag::{lone, span, timing_of};
use super::*;
use vox_core::test_doubles::project_fs::{Op, ScriptFs};

const CTRL: Modifiers = Modifiers::CTRL;
/// 合わせる単位の行の名前と、選択の部品の読み上げの名前。
const UNIT: &str = "合わせる単位";
const BEAT_LABEL: &str = "拍に合わせる";
/// 一覧の項目 (上から順) と、選んだときの値。
const UNITS: [(&str, SnapUnit); 6] = [
    ("4分", SnapUnit::Quarter),
    ("8分", SnapUnit::Eighth),
    ("8分3連", SnapUnit::EighthTriplet),
    ("16分", SnapUnit::Sixteenth),
    ("16分3連", SnapUnit::SixteenthTriplet),
    ("32分", SnapUnit::ThirtySecond),
];

/// `lone` に 120 BPM を置く。
fn lone_on_beat(label: &str) -> Fixture {
    let mut fixture = lone(label);
    fixture.set_tempo_120();
    fixture
}

// ---- U4: 吸い付く距離 ----

#[test]
fn u4_the_body_start_snaps_within_a_third_of_the_spacing() {
    let mut fixture = lone_on_beat("su-u4-body");
    fixture.press_x(115.0);
    // 開始は 121 px: 125 px の線まで 4 px
    fixture.move_to_x(136.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    fixture.assert_snap_lines(&[125.0], "距離の中");
    // 開始は 120 px: 125 px の線まで 5 px
    fixture.move_to_x(135.0);
    assert_eq!(timing_of(&fixture, 1), span(1200, 300));
    fixture.assert_snap_lines(&[], "距離の外");
}

#[test]
fn u4_the_right_edge_snaps_within_a_third_of_the_spacing() {
    let mut fixture = lone_on_beat("su-u4-edge");
    fixture.press_x(129.0);
    // 終わりは 146 px: 150 px の線まで 4 px
    fixture.move_to_x(145.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 500));
    fixture.assert_snap_lines(&[150.0], "距離の中");
    // 終わりは 145 px: 150 px の線まで 5 px
    fixture.move_to_x(144.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 450));
    fixture.assert_snap_lines(&[], "距離の外");
}

// ---- U5: ドラッグの途中の拡大率の変更 ----

#[test]
fn u5_zooming_out_during_the_drag_gets_coarser_from_the_next_move() {
    let mut fixture = lone_on_beat("su-u5-zoom-out");
    fixture.press_x(115.0);
    fixture.move_to_x(121.0);
    fixture.lines(4.0, CTRL);
    assert_close(
        fixture.app().viewport().pixels_per_second,
        50.0,
        "前提: 横の拡大率",
    );
    // 50 px/秒の 16分は 8 分 (12.5 px = 250 ms おき)。 押した点から 6 px = 120 ms。 1125 ms の 16 分の線には合わない
    fixture.move_to_x(121.0);
    assert_eq!(timing_of(&fixture, 1), span(1120, 300));
    assert!(fixture.snap_lines().is_empty());
    // 押した点から 11 px = 220 ms。 1250 ms の 8 分の線まで 1.5 px
    fixture.move_to_x(126.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    assert_eq!(fixture.snap_lines().len(), 1);
}

// ---- f184 の C2: 粗い単位に切り替わる境 ----

#[test]
fn c2_two_zoom_steps_out_keep_16th_lines_and_the_third_uses_8th_lines() {
    for (name, label) in [("16分", "su-c2-16th"), ("32分", "su-c2-32nd")] {
        let mut fixture = lone(label);
        // 114 BPM の 16 分の線は 131.58 ms、8 分の線は 263.16 ms おき
        assert!(fixture.session_mut().apply(Command::SetTempoBpm {
            at: Seconds(0.0),
            bpm: 114.0,
            keep_beats: false,
        }));
        fixture.harness.run();
        fixture.choose_unit(name);
        fixture.press_x(115.0);
        fixture.move_to_x(121.0);
        fixture.lines(1.0, CTRL);
        fixture.lines(1.0, CTRL);
        assert_close(
            fixture.app().viewport().pixels_per_second,
            70.710_678,
            "前提: 2 段縮めた拡大率",
        );
        // 16 分の線の間隔は約 9.3 px。 開始は、16 分だけの線 (1184.21 ms) まで約 2 px (距離は約 3.1 px)
        fixture.move_to_x(126.0);
        assert_eq!(timing_of(&fixture, 1), Some((56_842, 14_400)), "{name}");
        assert_eq!(fixture.snap_lines().len(), 1, "{name}");

        fixture.lines(1.0, CTRL);
        assert_close(
            fixture.app().viewport().pixels_per_second,
            59.460_356,
            "前提: 3 段縮めた拡大率",
        );
        // 16 分の線の間隔は約 7.8 px で 8 分になる。 16 分だけの線のすぐそば (約 0.05 px) だが合わない
        fixture.move_to_x(126.0);
        assert_eq!(timing_of(&fixture, 1), Some((56_880, 14_400)), "{name}");
        assert!(fixture.snap_lines().is_empty(), "{name}");
        // 8 分の線 (1315.79 ms) まで約 1.8 px
        fixture.move_to_x(132.0);
        assert_eq!(timing_of(&fixture, 1), Some((63_158, 14_400)), "{name}");
        assert_eq!(fixture.snap_lines().len(), 1, "{name}");
    }
}

// ---- 画面の部品の操作 ----

impl Fixture {
    fn snap_unit(&self) -> SnapUnit {
        self.app().vocal_editor().snap_unit
    }

    /// 合わせる単位の選択が示している文言。 なければ `None`。
    fn unit_text(&self) -> Option<String> {
        self.combo_text(UNIT)
    }

    /// 合わせる単位の一覧を開き、項目 `name` をポインターで押して選ぶ。
    /// `audio.rs` の `choose` (accesskit の操作) を使わないのは、一覧の下の部品に押下が漏れないことも通すためである。
    #[track_caller]
    fn choose_unit(&mut self, name: &str) {
        let choices = self.combo_choices(UNIT);
        assert!(
            choices.iter().any(|text| text == name),
            "一覧に「{name}」がある: {choices:?}"
        );
        let item = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name))
            .map(|node| node.rect().center());
        if let Some(item) = item {
            self.click_at(item);
        }
        self.harness.run_steps(3);
    }

    /// 部品の領域。 なければ失敗する。
    #[track_caller]
    fn part_rect(&self, role: Role, label: &str) -> Rect {
        let rect = self
            .harness
            .query_by_role_and_label(role, label)
            .map(|node| node.rect());
        assert!(rect.is_some(), "「{label}」が表示されている");
        rect.unwrap_or(Rect::NOTHING)
    }

    /// `area` の中に描いた文字 `text` が 1 つだけあり、省略も折り返しもされず、`area` に収まる。
    #[track_caller]
    fn assert_text_in_full(&self, text: &str, area: Rect, what: &str) {
        let painted: Vec<(bool, usize, Rect)> = self
            .shapes()
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text(shape) if shape.galley.text() == text => Some((
                    shape.galley.elided,
                    shape.galley.rows.len(),
                    shape.visual_bounding_rect(),
                )),
                _ => None,
            })
            .filter(|(_, _, rect)| area.intersects(*rect))
            .collect();
        assert!(
            matches!(painted.as_slice(), [(false, 1, rect)] if area.expand(0.5).contains_rect(*rect)),
            "{what}: 「{text}」の全文が {area:?} に描かれている: {painted:?}"
        );
    }
}

/// 右ペインを「詳細」(`detail` が真) かガイドの ①-4 にする。
fn show_place(fixture: &mut Fixture, detail: bool) {
    if detail {
        fixture.show_detail();
    } else {
        fixture.show_guide();
    }
}

// ---- U6: 起動時と新規、保存しない ----

#[test]
fn u6_a_new_project_goes_back_to_16th_and_a_cancelled_one_does_not() {
    let mut fixture = Fixture::new("su-u6-new");
    fixture.load_a();
    assert_eq!(fixture.snap_unit(), SnapUnit::Sixteenth, "起動時");
    assert_eq!(fixture.unit_text().as_deref(), Some("16分"), "起動時");
    fixture.choose_unit("32分");

    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM), "確認のダイアログ");
    fixture.click_button("キャンセル");
    assert_eq!(fixture.snap_unit(), SnapUnit::ThirtySecond, "取りやめ");

    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存しない");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規で空のドキュメントになる");
    assert_eq!(fixture.snap_unit(), SnapUnit::Sixteenth, "新規");
    assert_eq!(fixture.unit_text().as_deref(), Some("16分"), "新規");
}

#[test]
fn u6_a_new_project_without_unsaved_changes_goes_back_to_16th_and_keeps_the_beat_checkbox() {
    let mut fixture = Fixture::new("su-u6-clean");
    fixture.choose_unit("4分");
    let beat = fixture.part_rect(Role::CheckBox, BEAT_LABEL);
    fixture.click_at(beat.center());
    assert!(!fixture.app().vocal_editor().snap_to_beat, "前提: OFF");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.snap_unit(), SnapUnit::Sixteenth);
    assert!(!fixture.app().vocal_editor().snap_to_beat, "OFF のまま");
}

#[test]
fn u6_a_new_project_stopped_by_a_failed_save_keeps_the_unit() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("su-u6-failed", Arc::clone(&fs));
    fixture.load_a();
    fixture.save_as("p0");
    fixture.set_volume(2.0);
    fixture.choose_unit("32分");
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存する");
    fixture.wait_saved();
    assert_eq!(fixture.track_count(), 1, "前提: 新規はやめた");
    assert_eq!(fixture.snap_unit(), SnapUnit::ThirtySecond);
}

#[test]
fn u6_opening_and_recovering_keep_the_unit() {
    let mut fixture = Fixture::vocal_fixture("su-u6-open");
    let saved = fixture.save_as("su-u6-open");
    fixture.choose_unit("32分");
    fixture.open_dir(&saved);
    assert_eq!(fixture.track_count(), 1, "開いた");
    assert_eq!(fixture.snap_unit(), SnapUnit::ThirtySecond, "開く");
    assert_eq!(fixture.unit_text().as_deref(), Some("32分"), "開く");

    let mut fixture = recovery_scene("su-u6-recover", Vec::new());
    // 提案のダイアログの表示中は画面の部品を押せないので、値を直接置く
    fixture.set_snap_unit(SnapUnit::ThirtySecond);
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 1, "復旧した");
    assert_eq!(fixture.snap_unit(), SnapUnit::ThirtySecond, "復旧");
}

#[test]
fn u6_the_unit_is_not_saved_and_a_restart_goes_back_to_16th() {
    let mut fixture = Fixture::vocal_fixture("su-u6-save");
    fixture.choose_unit("32分");
    let saved = fixture.save_as("su-u6-save");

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
        for needle in ["snap_unit", UNIT] {
            assert!(
                !contains_ignore_case(name.as_bytes(), needle)
                    && !contains_ignore_case(&bytes, needle),
                "{name} に {needle} がない"
            );
        }
    }

    let restarted = Fixture::with_config("su-u6-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert_eq!(restarted.snap_unit(), SnapUnit::Sixteenth);
    assert_eq!(restarted.unit_text().as_deref(), Some("16分"));
}

// ---- U7: 2 か所の部品 ----

#[test]
fn u7_the_row_is_right_below_the_beat_checkbox_with_six_units_in_order() {
    let mut fixture = lone("su-u7-place");
    for (detail, what) in [(false, "ガイドの ①-4"), (true, "「詳細」")] {
        show_place(&mut fixture, detail);
        let beat = fixture.part_rect(Role::CheckBox, BEAT_LABEL);
        let name = fixture.part_rect(Role::Label, UNIT);
        let select = fixture.part_rect(Role::ComboBox, UNIT);
        let slider = fixture.part_rect(Role::Slider, "揺れ");
        assert!(
            near(name.top().min(select.top()) - beat.bottom(), 6.0)
                && near(name.left(), beat.left()),
            "{what}: 「拍に合わせる」のすぐ下 {beat:?} {name:?} {select:?}"
        );
        // 選択は 32 px の高さ。 名前の矩形は、「詳細」では 14 px の文字の 1 行 (約 19 px)、ガイドでは行の高さと同じ
        // 32 px で、どちらも行の中央に置かれる。 画素の境に丸まるので、中心は 0.5 px まで許す
        assert!(
            name.right() < select.left() && (name.center().y - select.center().y).abs() <= 0.5,
            "{what}: 名前と選択が 1 行に並ぶ {name:?} {select:?}"
        );
        assert!(
            slider.top() >= select.bottom(),
            "{what}: 「揺れ」の上 {select:?} {slider:?}"
        );
        assert_eq!(
            fixture.combo_choices(UNIT),
            ["4分", "8分", "8分3連", "16分", "16分3連", "32分"],
            "{what}"
        );
        fixture.harness.key_press(egui::Key::Escape);
        fixture.harness.run_steps(3);
    }
}

#[test]
fn u7_choosing_in_the_guide_changes_the_detail_and_the_snapped_line() {
    let mut fixture = lone_on_beat("su-u7-guide");
    fixture.choose_unit("4分");
    assert_eq!(fixture.snap_unit(), SnapUnit::Quarter);
    fixture.show_detail();
    assert_eq!(fixture.unit_text().as_deref(), Some("4分"), "「詳細」");
    // 開始は 121 px: 16分なら 125 px の線に合うが、4分の線は 100 と 150 px
    fixture.press_x(115.0);
    fixture.move_to_x(136.0);
    assert_eq!(timing_of(&fixture, 1), span(1210, 300));
    assert!(fixture.snap_lines().is_empty());
}

#[test]
fn u7_choosing_in_the_detail_changes_the_guide_and_the_snapped_line() {
    let mut fixture = lone_on_beat("su-u7-detail");
    fixture.show_detail();
    fixture.choose_unit("8分");
    assert_eq!(fixture.snap_unit(), SnapUnit::Eighth);
    fixture.show_guide();
    assert_eq!(fixture.unit_text().as_deref(), Some("8分"), "ガイド");
    // 開始は 120 px: 16分では 125 px の線の距離の外だが、8分の距離は 8 px
    fixture.press_x(115.0);
    fixture.move_to_x(135.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    fixture.assert_snap_lines(&[125.0], "8分");
}

#[test]
fn u7_the_chosen_unit_stays_shown_while_a_coarser_unit_is_used() {
    let mut fixture = lone_on_beat("su-u7-zoom");
    fixture.choose_unit("32分");
    assert_eq!(fixture.unit_text().as_deref(), Some("32分"), "100 px/秒");
    fixture.press_x(115.0);
    fixture.move_to_x(121.0);
    fixture.lines(4.0, CTRL);
    assert_close(
        fixture.app().viewport().pixels_per_second,
        50.0,
        "前提: 横の拡大率",
    );
    // 50 px/秒の 32分は 8 分 (250 ms おき、距離 12.5 / 3 px)。 開始は 1200 ms で、1250 ms の線まで 2.5 px
    // (16 分や 32 分の線の距離では、この位置から 1250 ms に合わない)
    fixture.move_to_x(125.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    assert_eq!(fixture.snap_lines().len(), 1);
    assert_eq!(fixture.unit_text().as_deref(), Some("32分"), "50 px/秒");
    assert_eq!(fixture.snap_unit(), SnapUnit::ThirtySecond);
}

#[test]
fn u7_no_text_is_cut_in_the_narrowest_side_pane() {
    for (detail, what) in [(false, "ガイドの ①-4"), (true, "「詳細」")] {
        let mut fixture = lone("su-u7-narrow");
        // ①-4 のチェックボックス 2 行が 4 px ずつ高くなった分だけ、ウィンドウを高くする。 ツールバー (8 px) と ①-3 の
        // キーの行 (11 px) が高くなった (#417) 分も足す。 ガイドの部品が 32 px になり、合わせる単位の選択が次の行に
        // 折り返す (#417) 分の 130 px も足す
        let size = fixture.size + Vec2::new(0.0, 157.0);
        fixture.size = size;
        fixture.harness.set_size(size);
        fixture.harness.run();
        fixture.narrow_side_pane();
        show_place(&mut fixture, detail);
        for (name, _) in UNITS {
            fixture.choose_unit(name);
            let side = fixture.app().layout().side_pane;
            assert!(side.is_some(), "右ペインがある");
            // 右ペインの内側の余白 8 px の中が、内容の幅
            let content = side.unwrap_or(Rect::NOTHING).shrink2(Vec2::new(8.0, 0.0));
            let label = fixture.part_rect(Role::Label, UNIT);
            let select = fixture.part_rect(Role::ComboBox, UNIT);
            assert_eq!(fixture.unit_text().as_deref(), Some(name), "{what}: 選べた");
            if detail {
                // 「詳細」は横にはみ出してよい (#417)。 選択の一部が見えていればよい (押せることは、上の選ぶ操作で確かめる)
                assert!(
                    content.contains_rect(label) && content.intersects(select),
                    "{what} {name}: 行が内容の幅 {content:?} に見える: {label:?} {select:?}"
                );
            } else {
                assert!(
                    content.expand(0.5).contains_rect(label)
                        && content.expand(0.5).contains_rect(select),
                    "{what} {name}: 行が内容の幅 {content:?} に収まる: {label:?} {select:?}"
                );
                fixture.assert_text_in_full(UNIT, label, what);
                fixture.assert_text_in_full(name, select, what);
            }
        }
    }
}

// ---- U8: どの状態でも選べて、ドキュメントを変えない ----

/// ガイドと「詳細」で合わせる単位を選び、ドキュメントと履歴が変わらないことを確かめる。
#[track_caller]
fn assert_choosing_keeps_the_document(fixture: &mut Fixture, what: &str) {
    let document = Arc::clone(fixture.session().document());
    let history = fixture.history();
    for (detail, name, unit) in [
        (false, "32分", SnapUnit::ThirtySecond),
        (true, "4分", SnapUnit::Quarter),
    ] {
        show_place(fixture, detail);
        fixture.choose_unit(name);
        assert_eq!(fixture.snap_unit(), unit, "{what}");
        assert!(
            Arc::ptr_eq(&document, fixture.session().document()),
            "{what}: ドキュメントが同じ"
        );
        assert_eq!(fixture.history(), history, "{what}: 履歴の数");
        assert!(!fixture.session().in_transaction(), "{what}");
    }
}

#[test]
fn u8_the_unit_can_be_chosen_in_any_state_without_changing_the_document() {
    for beat_on in [true, false] {
        let mut scenes = vec![
            (Fixture::new("su-u8-empty"), "トラックなし"),
            (lone("su-u8-no-tempo"), "テンポなし・選択なし"),
            (lone_on_beat("su-u8-tempo"), "テンポあり・選択なし"),
        ];
        for (label, tempo, what) in [
            ("su-u8-selected", false, "テンポなし・選択あり"),
            ("su-u8-selected-tempo", true, "テンポあり・選択あり"),
        ] {
            let mut fixture = lone(label);
            if tempo {
                fixture.set_tempo_120();
            }
            fixture.select_notes_of(0, &[1]);
            scenes.push((fixture, what));
        }
        for (mut fixture, what) in scenes {
            if !beat_on {
                let beat = fixture.part_rect(Role::CheckBox, BEAT_LABEL);
                fixture.click_at(beat.center());
            }
            let expected = if beat_on {
                Toggled::True
            } else {
                Toggled::False
            };
            assert_eq!(
                fixture
                    .harness
                    .query_by_role_and_label(Role::CheckBox, BEAT_LABEL)
                    .and_then(|node| node.accesskit_node().toggled()),
                Some(expected),
                "前提: {what}"
            );
            assert_choosing_keeps_the_document(&mut fixture, what);
        }
    }
}

#[test]
fn u8_choosing_an_item_over_a_slider_does_not_move_the_slider() {
    let mut fixture = lone_on_beat("su-u8-over-slider");
    fixture.select_notes_of(0, &[1]);
    fixture.show_detail();
    let document = Arc::clone(fixture.session().document());
    let history = fixture.history();
    let layout = fixture.app().layout();
    let sliders = [layout.modulation_slider, layout.drift_slider];
    fixture.combo_choices(UNIT);
    // 一覧の項目の中で、下のスライダーに重なる位置
    let over_slider = fixture.popup_choices().iter().find_map(|node| {
        let item = node.rect();
        let name = node.accesskit_node().label()?;
        sliders
            .iter()
            .flatten()
            .map(|slider| item.intersect(slider.rect))
            .find(|overlap| overlap.width() > 2.0 && overlap.height() > 2.0)
            .map(|overlap| (name, overlap.center()))
    });
    assert!(over_slider.is_some(), "前提: スライダーに重なる項目がある");
    if let Some((name, pos)) = over_slider {
        fixture.click_at(pos);
        fixture.harness.run_steps(3);
        assert_eq!(fixture.unit_text(), Some(name), "項目が選ばれた");
    }
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());
}

// ---- U10: 小節と拍の線 ----

#[test]
fn u10_the_bar_and_beat_lines_do_not_change_with_the_unit() {
    let mut fixture = lone_on_beat("su-u10");
    let before = fixture.grid_segments();
    assert!(!before.is_empty(), "前提: 線がある");
    for (name, unit) in UNITS {
        fixture.choose_unit(name);
        assert_eq!(fixture.snap_unit(), unit);
        assert_eq!(fixture.grid_segments(), before, "{name}");
    }
}
