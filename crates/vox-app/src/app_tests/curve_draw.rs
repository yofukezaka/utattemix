//! f055 (ピッチカーブの描き直し) の画面のテスト (feature doc の `### 「カーブを描く」の切り替え`・`### 描く操作`・
//! `### 描いたカーブを消す`・`### ピッチカーブの表示`、検証項目 CD3・CD4・CD9・CD10・CD11 と、実装計画の Review Focus 1)。
//!
//! 期待値は feature doc と実装計画の literal。 場面は `app_tests/vocal_editor.rs` の共通の場面 (48000 Hz、拡大率 100 px/秒、
//! 解析のフレームのホップ 240、縦軸 19 px/半音) で、解析のフレームだけ、音符 A の範囲 (フレーム 200〜399) がすべて有声の
//! F0 6000 セントのものに置き換える。 位置は右の領域の左上から測った px で書く。 1 px = 480 サンプル = 2 ホップ。
//! - 音符 A (識別子 1): 元音源 [48000, 96000) (x 100〜200)、中心 6000 セント (本体の y 33.5〜49.5)
//! - 音符 B (識別子 2): 元音源 [144000, 168000) (x 300〜350)、中心 6100 セント (本体の y 14.5〜30.5)
//! - y 22.5 は 6100 セント、y 3.5 は 6200 セント、y 41.5 は 6000 セント

use egui::accesskit::{Role, Toggled};
use egui::epaint::PathShape;
use egui::{Event, Key};
use vox_core::{AnalysisFrames, Cents, FrameClass, NoteId, SourceFrame};

use super::note_selection::{at, ids};
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under, select_in_order};
use super::vocal_editor::{RATE, curve_paths, near, note_a, note_b};
use super::*;

const DRAW_LABEL: &str = "カーブを描く";
const CLEAR_LABEL: &str = "描いたカーブを消す";
const HOP: u32 = 240;
/// 1 半音の高さ (px)。
const PX_PER_SEMITONE: f32 = 19.0;
/// 6100 セントの y (右の領域の上端から。 音符 A の本体の外。 音符 B の中心)。
const Y_6100: f32 = 22.5;
/// 6200 セントの y。
const Y_6200: f32 = 3.5;
/// 音符 A の本体の中心の y (6000 セント)。
const Y_BODY: f32 = 41.5;

/// 音符 A の範囲 (フレーム 200〜399) がすべて有声 (F0 6000 セント) の解析のフレーム (1000 フレーム)。
pub(super) fn frames_voiced_in_a() -> AnalysisFrames {
    frames_voiced_in(200..400)
}

/// フレーム `voiced` がすべて有声 (F0 6000 セント)、ほかは無音の解析のフレーム (1000 フレーム)。
fn frames_voiced_in(voiced: std::ops::Range<usize>) -> AnalysisFrames {
    let mut f0 = Vec::new();
    let mut class = Vec::new();
    for i in 0..1000usize {
        if voiced.contains(&i) {
            class.push(FrameClass::Voiced);
            f0.push(Some(Cents(6000.0)));
        } else {
            class.push(FrameClass::Silence);
            f0.push(None);
        }
    }
    let len = class.len();
    AnalysisFrames::new(
        RATE,
        HOP,
        1,
        f0,
        vec![None; len],
        vec![0.5; len],
        vec![-30.0; len],
        class,
    )
    .expect("列の長さがそろっている")
}

/// 音符 A・B と `frames_voiced_in_a` を持つ場面。 「カーブを描く」は OFF。
fn draw_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(vec![note_a(), note_b()], Some(frames_voiced_in_a()));
    fixture
}

/// 点 `(frame, relative cents)` の列と、期待値 `(frame, cents)` の列が、フレームは等しく、値は 0.01 セント以内で等しいか。
fn assert_points(actual: &[(SourceFrame, Cents)], expected: &[(u64, f64)], what: &str) {
    let actual_view: Vec<(u64, f64)> = actual.iter().map(|(frame, c)| (frame.0, c.0)).collect();
    assert_eq!(actual.len(), expected.len(), "{what}: {actual_view:?}");
    for ((frame, cents), (expected_frame, expected_cents)) in actual.iter().zip(expected) {
        assert_eq!(frame.0, *expected_frame, "{what}: {actual_view:?}");
        assert!(
            (cents.0 - expected_cents).abs() < 0.01,
            "{what}: {actual_view:?} の {expected_frame} は {expected_cents} のはず"
        );
    }
}

impl Fixture {
    fn draw_curve(&self) -> bool {
        self.app().vocal_editor().draw_curve
    }

    /// 「カーブを描く」のチェックボックスの状態。 表示されていなければ `None`。
    fn draw_checkbox(&self) -> Option<Toggled> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, DRAW_LABEL)
            .and_then(|node| node.accesskit_node().toggled())
    }

    /// 「カーブを描く」のチェックボックスが無効か。 表示されていなければ `None`。
    fn draw_checkbox_disabled(&self) -> Option<bool> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, DRAW_LABEL)
            .map(|node| node.accesskit_node().is_disabled())
    }

    fn click_draw_checkbox(&mut self) {
        let node = self
            .harness
            .query_by_role_and_label(Role::CheckBox, DRAW_LABEL);
        assert!(
            node.is_some(),
            "「{DRAW_LABEL}」のチェックボックスが表示されている"
        );
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 右ペインを「詳細」にして (「ガイド」のままでは OFF に戻される)、「カーブを描く」を、画面の操作を通さずに ON にする。
    pub(super) fn turn_draw_on(&mut self) {
        self.show_detail();
        self.harness.state_mut().vocal_editor_mut().draw_curve = true;
        self.harness.run();
    }

    /// 音符 `id` の描いたカーブの、区間ごとの点 (元音源時刻, 有効な中心音高からの相対値)。 描いたカーブがなければ `None`。
    pub(super) fn curve_of(&self, id: u64) -> Option<Vec<Vec<(SourceFrame, Cents)>>> {
        let track = self.track_at(0);
        let analysis = track.analysis.as_ref()?;
        let note = analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .find(|note| note.id == NoteId(id))?;
        note.curve_override.as_ref().map(|curve| {
            curve
                .spans()
                .iter()
                .map(|span| span.points().to_vec())
                .collect()
        })
    }

    /// 音符 `id` の描いたカーブの、ただ 1 つの区間の点。 描いたカーブがない・区間が 1 つでないときは失敗し、空の列を返す。
    pub(super) fn only_span(&self, id: u64) -> Vec<(SourceFrame, Cents)> {
        let spans = self.curve_of(id);
        assert!(spans.is_some(), "音符 {id} に描いたカーブがある");
        let mut spans = spans.unwrap_or_default();
        assert_eq!(spans.len(), 1, "音符 {id} の区間は 1 つ: {spans:?}");
        if spans.len() == 1 {
            spans.remove(0)
        } else {
            Vec::new()
        }
    }

    /// 最初の点で押し、続く点へ 1 フレームずつ動かして、最後の点で離す。 離したあと落ち着くまで描く。
    pub(super) fn draw_through(&mut self, points: &[(f32, f32)]) {
        self.begin_drawing(points);
        let last = points[points.len() - 1];
        let release = at(self, last.0, last.1);
        self.release_with(release, NONE);
        self.harness.run();
    }

    /// 最初の点で押し、続く点へ 1 フレームずつ動かす (離さない)。
    fn begin_drawing(&mut self, points: &[(f32, f32)]) {
        let press = at(self, points[0].0, points[0].1);
        self.press_with(press, NONE);
        for point in &points[1..] {
            let to = at(self, point.0, point.1);
            self.move_to(to);
        }
    }

    /// 音符 A (識別子 1) を右クリックして、音符のメニューを開く。
    fn open_menu_on_a(&mut self) {
        let pos = at(self, 150.0, Y_BODY);
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
        self.harness.run();
    }

    fn press_clear_menu_item(&mut self) {
        let item = self.menu_item(CLEAR_LABEL);
        assert!(item.is_some(), "「{CLEAR_LABEL}」の項目がある");
        if let Some(item) = item {
            item.click();
        }
        self.harness.run();
    }

    /// 窓がフォーカスを失う。
    fn lose_focus(&mut self) {
        self.harness.event(Event::WindowFocused(false));
        self.harness.run();
    }

    pub(super) fn cursor_icon(&self) -> egui::CursorIcon {
        self.harness.output().platform_output.cursor_icon
    }
}

// ---- CD3: 「カーブを描く」の切り替え ----

#[test]
fn cd3_draw_curve_starts_off_and_is_not_saved() {
    let mut fixture = Fixture::vocal_fixture("cd3a");
    assert!(!fixture.draw_curve(), "起動直後は OFF");
    fixture.show_detail();
    assert_eq!(fixture.draw_checkbox(), Some(Toggled::False));

    fixture.click_draw_checkbox();
    assert!(fixture.draw_curve(), "チェックボックスで ON にできる");
    assert_eq!(fixture.draw_checkbox(), Some(Toggled::True));
    fixture.click_draw_checkbox();
    assert!(!fixture.draw_curve());
    fixture.click_draw_checkbox();
    assert!(fixture.draw_curve());

    // ON のまま保存しても、プロジェクトにもアプリの設定にも eframe の永続化にも書かれない
    let saved = fixture.save_as("cd3a-saved");
    let project_files = files_under(&saved);
    assert!(
        project_files.iter().any(|(name, _)| name == "project.json"),
        "保存で project.json が書かれている"
    );
    let setting_files = files_under(&fixture.tmp.path().join("settings"));
    for (name, bytes) in project_files.iter().chain(&setting_files) {
        for needle in ["draw_curve", "drawcurve", "draw-curve", DRAW_LABEL] {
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
            !contains_ignore_case(key.as_bytes(), "draw")
                && !contains_ignore_case(value.as_bytes(), "draw"),
            "永続化の保存先に書いたキー {key} と値に draw がない"
        );
    }

    // 同じ設定のフォルダで起動し直すと OFF。 保存したプロジェクトを開いても、新規にしても OFF のまま
    let settings_dir = fixture.tmp.path().join("settings");
    let mut restarted = Fixture::with_config("cd3a-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert!(!restarted.draw_curve(), "起動し直すと OFF");
    restarted.open_dir(&saved);
    assert!(
        !restarted.draw_curve(),
        "保存したプロジェクトを開いても OFF"
    );
    restarted.file_item("新規プロジェクト");
    restarted.wait_reopen();
    assert!(!restarted.draw_curve(), "新規の後も OFF");
}

#[test]
fn cd3_switching_to_guide_turns_it_off() {
    // 「ガイド」の見出しで切り替える
    let mut fixture = Fixture::vocal_fixture("cd3b");
    fixture.show_detail();
    fixture.click_draw_checkbox();
    assert!(fixture.draw_curve(), "切り替える前は ON");
    fixture.click_button("ガイド");
    assert!(!fixture.draw_curve(), "切り替えた後は OFF");
    fixture.show_detail();
    assert_eq!(
        fixture.draw_checkbox(),
        Some(Toggled::False),
        "「詳細」に戻しても OFF のまま"
    );
    assert!(!fixture.draw_curve());

    // 「表示」メニューで切り替える
    fixture.click_draw_checkbox();
    assert!(fixture.draw_curve());
    fixture.choose_menu_check("表示", "ガイド");
    assert!(!fixture.draw_curve(), "メニューで切り替えても OFF");
}

#[test]
fn cd3_no_route_switches_to_guide_while_the_side_pane_is_hidden() {
    // 右ペインを隠している間は、ON のまま「詳細」である。 「表示」メニューで「ガイド」にすると、右ペインが出て OFF になる
    let mut fixture = Fixture::vocal_fixture("cd3c");
    fixture.show_detail();
    fixture.click_draw_checkbox();
    assert!(fixture.draw_curve());

    fixture.toggle_panel("右ペイン");
    assert!(
        fixture.app().layout().side_pane.is_none(),
        "右ペインを隠した"
    );
    assert_eq!(
        fixture.app().side_pane_mode(),
        crate::side_pane::SidePaneMode::Detail
    );
    assert!(fixture.draw_curve(), "隠している間は ON のまま");

    fixture.choose_menu_check("表示", "ガイド");
    assert!(fixture.app().layout().side_pane.is_some(), "右ペインが出た");
    assert_eq!(
        fixture.app().side_pane_mode(),
        crate::side_pane::SidePaneMode::Guide
    );
    assert!(!fixture.draw_curve(), "「ガイド」で出た右ペインでは OFF");
}

#[test]
fn cd3_disabled_without_notes() {
    // 表示対象がない
    let mut fixture = Fixture::new("cd3d-none");
    fixture.show_detail();
    assert_eq!(fixture.draw_checkbox_disabled(), Some(true), "表示対象なし");

    // 音符が 0 個
    let mut fixture = Fixture::vocal_fixture("cd3d-zero");
    fixture.install_analysis(Vec::new(), Some(frames_voiced_in_a()));
    fixture.show_detail();
    assert_eq!(fixture.draw_checkbox_disabled(), Some(true), "音符 0 個");

    // 音符が 1 個
    let mut fixture = Fixture::vocal_fixture("cd3d-one");
    fixture.install_analysis(vec![note_a()], Some(frames_voiced_in_a()));
    fixture.show_detail();
    assert_eq!(fixture.draw_checkbox_disabled(), Some(false), "音符 1 個");
    fixture.click_draw_checkbox();
    assert!(fixture.draw_curve());
}

#[test]
fn cd3_the_pointer_is_a_crosshair_over_the_vocal_editor_only_while_on() {
    let mut fixture = draw_fixture("cd3e");
    let inside = at(&fixture, 150.0, Y_6100);
    fixture.hover(inside);
    assert_ne!(fixture.cursor_icon(), egui::CursorIcon::Crosshair, "OFF");

    fixture.turn_draw_on();
    fixture.hover(inside);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Crosshair, "ON");
    let keys = must(
        fixture.app().layout().vocal_editor_keys,
        "vocal_editor_keys",
    );
    fixture.hover(keys.center());
    assert_ne!(
        fixture.cursor_icon(),
        egui::CursorIcon::Crosshair,
        "左の列の上は通常のポインター"
    );
}

#[test]
fn cd3_no_crosshair_while_the_checkbox_is_disabled() {
    // 音符が 0 個でチェックボックスが無効の間は、ON のままでも十字のポインターを出さない
    let mut fixture = draw_fixture("cd3f");
    fixture.install_analysis(Vec::new(), Some(frames_voiced_in_a()));
    fixture.turn_draw_on();
    assert_eq!(fixture.draw_checkbox_disabled(), Some(true));
    assert!(fixture.draw_curve(), "値は ON のまま");
    let inside = at(&fixture, 150.0, Y_6100);
    fixture.hover(inside);
    assert_ne!(fixture.cursor_icon(), egui::CursorIcon::Crosshair);
}

// ---- CD4: なぞる操作 ----

#[test]
fn cd4_dragging_inside_the_note_time_draws_and_selects_it() {
    let mut fixture = draw_fixture("cd4a");
    fixture.turn_draw_on();
    // 音符 B を選んでおく。 なぞると、音符 A だけの選択になる
    select_in_order(&mut fixture, &[2]);
    let history = fixture.history();

    // 本体の外 (y 22.5。 本体は y 33.5〜49.5) の x 120 から右へ。 途中で 6200 セントまで上げる
    fixture.begin_drawing(&[(120.0, Y_6100), (130.0, Y_6100), (140.0, Y_6200)]);
    assert!(
        fixture.session().in_transaction(),
        "ドラッグの間はトランザクション"
    );
    assert_eq!(
        fixture.selected_note_ids(),
        ids(&[1]),
        "ドラッグの間に音符 A だけを選ぶ"
    );
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
    assert!(
        fixture.curve_of(1).is_some(),
        "ドラッグの間も仮の版に描いたカーブがある"
    );

    let to = at(&fixture, 160.0, Y_6100);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();

    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1, "履歴が 1 段増える");
    let span = fixture.only_span(1);
    // 値は有効な中心音高 (6000) からの相対値。 1 px = 480 サンプル
    assert_points(
        &span,
        &[
            (57600, 100.0),
            (62400, 100.0),
            (67200, 200.0),
            (76800, 100.0),
        ],
        "音符 A の描いた点",
    );
    assert_eq!(fixture.curve_of(2), None, "音符 B は変わらない");
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
    assert_eq!(fixture.note_center_manual(1), None, "音高は動かさない");
}

#[test]
fn cd4_dragging_from_the_note_body_draws_without_moving_the_pitch() {
    // 本体の中 (y 41.5) から押して上へなぞっても、音高を変えず、カーブを描く
    let mut fixture = draw_fixture("cd4b");
    fixture.turn_draw_on();
    fixture.draw_through(&[(120.0, Y_BODY), (130.0, Y_6100), (140.0, Y_6100)]);
    assert_eq!(fixture.note_center_manual(1), None, "音高は動かない");
    let span = fixture.only_span(1);
    assert_points(
        &span,
        &[(57600, 0.0), (62400, 100.0), (67200, 100.0)],
        "音符 A の描いた点",
    );
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

#[test]
fn cd4_trajectory_stops_at_the_note_end() {
    // 右: 音符の範囲の外 (x 260) まで動かしても、描いた点は元音源時刻の終わり (96000) の 1 つ手前 (95999) で止まる
    let mut fixture = draw_fixture("cd4c-right");
    fixture.turn_draw_on();
    fixture.draw_through(&[(190.0, Y_6100), (230.0, Y_6100), (260.0, Y_6100)]);
    let span = fixture.only_span(1);
    assert_points(&span, &[(91200, 100.0), (95999, 100.0)], "右へはみ出す");
    assert_eq!(fixture.curve_of(2), None, "音符 B には描かない");

    // 左: 音符の範囲の外 (x 20) まで動かしても、音符の始まり (48000) で止まる
    let mut fixture = draw_fixture("cd4c-left");
    fixture.turn_draw_on();
    fixture.draw_through(&[(110.0, Y_6100), (60.0, Y_6100), (20.0, Y_6100)]);
    let span = fixture.only_span(1);
    assert_points(&span, &[(48000, 100.0), (52800, 100.0)], "左へはみ出す");
}

#[test]
fn cd4_the_note_time_range_includes_the_start_and_excludes_the_end() {
    // 音符 A の時刻の範囲は x 100 以上 200 未満。 左の端ちょうど (x 100) の押下は音符に入り、右の端ちょうど (x 200) は入らない
    let mut fixture = draw_fixture("cd4d-left");
    fixture.turn_draw_on();
    fixture.draw_through(&[(100.0, Y_6100), (120.0, Y_6100)]);
    let span = fixture.only_span(1);
    assert_points(&span, &[(48000, 100.0), (57600, 100.0)], "左の端");

    // 右の端の内側 (x 199.5) は描く。 外側の x 200 は描かず、範囲の選択になる
    let mut fixture = draw_fixture("cd4d-inside");
    fixture.turn_draw_on();
    fixture.draw_through(&[(199.5, Y_6100), (150.0, Y_6100)]);
    assert!(fixture.curve_of(1).is_some(), "x 199.5 の押下で描く");

    let mut fixture = draw_fixture("cd4d-edge");
    fixture.turn_draw_on();
    let history = fixture.history();
    fixture.draw_through(&[(200.0, Y_6100), (230.0, 40.0)]);
    assert_eq!(
        fixture.curve_of(1),
        None,
        "右の端ちょうどの押下では描かない"
    );
    assert_eq!(fixture.history(), history, "履歴は積まない");
    assert!(!fixture.session().in_transaction());
    // 四角 (x 200〜230、y 22.5〜40) が音符 A の本体 (x 100〜200、y 33.5〜49.5) に辺で接するので、範囲の選択で A が選ばれる
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

#[test]
fn cd4_press_outside_note_time_selects_a_range() {
    // 音符 A と B の間 (x 250) から始めるドラッグは、範囲の選択。 四角 (x 250〜330、y 5〜60) が音符 B の本体にかかる
    let mut fixture = draw_fixture("cd4e");
    fixture.turn_draw_on();
    let history = fixture.history();
    let press = at(&fixture, 250.0, 60.0);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 330.0, 5.0);
    fixture.move_to(to);
    assert!(
        !fixture.session().in_transaction(),
        "範囲の選択はトランザクションを使わない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[2]), "範囲の選択");
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(fixture.curve_of(2), None);
    assert_eq!(fixture.history(), history);
}

#[test]
fn cd4_off_drag_moves_the_pitch() {
    // OFF のときは、同じ本体のドラッグで音高が変わり、カーブは描かれない (半音に合わせる ON: 19 px 上で 6100)
    let mut fixture = draw_fixture("cd4f");
    assert!(!fixture.draw_curve());
    let history = fixture.history();
    let press = at(&fixture, 150.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 150.0, Y_BODY - PX_PER_SEMITONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.note_center_manual(1), Some(Cents(6100.0)));
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(fixture.history(), history + 1);

    // ON のときの、同じドラッグ (横に動かさない) は音高を変えない
    let mut fixture = draw_fixture("cd4f-on");
    fixture.turn_draw_on();
    let press = at(&fixture, 150.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 150.0, Y_BODY - PX_PER_SEMITONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(
        fixture.note_center_manual(1),
        None,
        "ON のときは音高を変えない"
    );
}

#[test]
fn cd4_three_px_is_a_click_and_four_px_draws() {
    // 押した点 (150, 22.5) は本体の外。 横に 3 px はクリックで、修飾キーなしのクリックは選択を解除する。 4 px は描く
    let mut fixture = draw_fixture("cd4g");
    fixture.turn_draw_on();
    select_in_order(&mut fixture, &[2]);
    let history = fixture.history();
    let press = at(&fixture, 150.0, Y_6100);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 153.0, Y_6100);
    fixture.move_to(to);
    assert!(
        !fixture.session().in_transaction(),
        "3 px ではドラッグにならない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(
        fixture.selected_note_ids(),
        ids(&[]),
        "クリックは選択を解除する"
    );

    let press = at(&fixture, 150.0, Y_6100);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 154.0, Y_6100);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "4 px でドラッグになる");
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history + 1);
    let span = fixture.only_span(1);
    assert_points(&span, &[(72000, 100.0), (73920, 100.0)], "4 px");
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));

    // 距離は縦横の距離: 横 3 px と縦 3 px は、約 4.24 px でドラッグになる
    let mut fixture = draw_fixture("cd4g-diagonal");
    fixture.turn_draw_on();
    let press = at(&fixture, 150.0, Y_6100);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 153.0, Y_6100 + 3.0);
    fixture.move_to(to);
    assert!(
        fixture.session().in_transaction(),
        "斜めの 4.24 px でドラッグになる"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
}

#[test]
fn cd4_clicking_a_note_body_in_draw_mode_selects_it() {
    // 本体を押して 3 px の縦の動きはクリックで、f051 のクリックの選択 (その音符だけ) になる。 4 px の縦の動きは描く操作の開始
    let mut fixture = draw_fixture("cd4h");
    fixture.turn_draw_on();
    select_in_order(&mut fixture, &[2]);
    let press = at(&fixture, 150.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 150.0, Y_BODY - 3.0);
    fixture.move_to(to);
    assert!(!fixture.session().in_transaction(), "縦 3 px はクリック");
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.note_center_manual(1), None);

    let press = at(&fixture, 150.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 150.0, Y_BODY - 4.0);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "縦 4 px でドラッグ");
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.note_center_manual(1), None, "音高は動かない");
}

#[test]
fn cd4_a_horizontal_move_from_the_note_body_is_a_click_at_3_px_and_draws_at_4_px() {
    // ON の間も、本体を押した距離は縦横の距離で測る。 水平の動きは、開始位置を変えるドラッグ (OFF の間) にならず、カーブを描く
    let mut fixture = draw_fixture("cd4j");
    fixture.turn_draw_on();
    select_in_order(&mut fixture, &[2]);
    let history = fixture.history();
    let press = at(&fixture, 150.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 153.0, Y_BODY);
    fixture.move_to(to);
    assert!(
        !fixture.session().in_transaction(),
        "横 3 px はドラッグにならない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "クリックの選択");
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(fixture.history(), history);

    let press = at(&fixture, 150.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 154.0, Y_BODY);
    fixture.move_to(to);
    assert!(
        fixture.session().in_transaction(),
        "横 4 px でドラッグになる"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    assert_points(
        &fixture.only_span(1),
        &[(72000, 0.0), (73920, 0.0)],
        "横 4 px",
    );
    assert_eq!(fixture.note_center_manual(1), None);
}

#[test]
fn cd4_a_press_at_the_right_edge_of_the_body_in_draw_mode_selects_a_range() {
    // 本体の右端ちょうど (x 200。 `Rect::contains` は右端を含む) は、時刻が音符の範囲の外。 本体の y でも範囲の選択になる。
    // 四角 (x 200〜320、y 25〜41.5) は音符 A (辺で接する) と B にかかり、置き換えの選択で {A, B} になる
    let mut fixture = draw_fixture("cd4k");
    fixture.turn_draw_on();
    select_in_order(&mut fixture, &[2]);
    let history = fixture.history();
    let press = at(&fixture, 200.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 320.0, 25.0);
    fixture.move_to(to);
    assert!(
        !fixture.session().in_transaction(),
        "範囲の選択はトランザクションを使わない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(fixture.history(), history);
}

#[test]
fn cd4_the_right_edge_of_the_body_in_draw_mode_is_a_click_at_3_px_and_a_range_at_4_px() {
    // 本体の右端ちょうど (x 200) を押す。 3 px で離すとクリックで、f051 のとおりその音符 (A) を選び、起点にする。
    // 4 px で離すと範囲の選択で、四角 (x 200〜204) が A に辺で接して {A} になり、起点は変わらない (B のまま)
    let mut fixture = draw_fixture("cd4o");
    fixture.turn_draw_on();
    let history = fixture.history();

    select_in_order(&mut fixture, &[2]);
    let press = at(&fixture, 200.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 203.0, Y_BODY);
    fixture.move_to(to);
    assert!(!fixture.session().in_transaction());
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "3 px はクリック");
    assert_eq!(fixture.anchor(), Some(NoteId(1)), "クリックは起点になる");

    select_in_order(&mut fixture, &[2]);
    let press = at(&fixture, 200.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 204.0, Y_BODY);
    fixture.move_to(to);
    assert!(
        !fixture.session().in_transaction(),
        "範囲の選択はトランザクションを使わない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "4 px は範囲の選択");
    assert_eq!(
        fixture.anchor(),
        Some(NoteId(2)),
        "範囲の選択は起点を変えない"
    );
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(fixture.history(), history);
}

/// 左端が `x` より左の音符 (識別子 1)、`start`・`len` は元音源の範囲 (開始位置補正 0)。 音符 B は変えない。
fn fixture_with_note_a_at(label: &str, start: i64, len: u64) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(
        vec![
            super::vocal_editor::note(1, start, len, 6000.0, 0.5),
            note_b(),
        ],
        Some(frames_voiced_in_a()),
    );
    fixture
}

#[test]
fn cd4_the_time_is_rounded_to_the_nearest_hop_with_ties_going_later() {
    // x 120.25 = 1.2025 秒 = 57720 サンプル = 240.5 ホップ (ちょうど中間は後ろ) で 57840。
    // x 120.24 = 57715.2 サンプルで、最も近いホップは 57600
    for (x, expected) in [(120.25_f32, 57840_u64), (120.24, 57600)] {
        let mut fixture = draw_fixture("cd4l");
        fixture.turn_draw_on();
        fixture.draw_through(&[(x, Y_6100), (160.0, Y_6100)]);
        assert_points(
            &fixture.only_span(1),
            &[(expected, 100.0), (76800, 100.0)],
            &format!("x {x}"),
        );
    }
}

#[test]
fn cd4_the_first_point_is_the_note_start_when_it_is_not_a_multiple_of_the_hop() {
    // 音符 A の元音源が [48100, 96100)。 左へはみ出すと、x は音符の左端 (x 100.208) に収まり、時刻は 48100。
    // 最も近いホップは 48000 だが、音符の始まり 48100 より前には点を置かない
    let mut fixture = fixture_with_note_a_at("cd4m", 48100, 48000);
    fixture.turn_draw_on();
    fixture.draw_through(&[(110.0, Y_6100), (20.0, Y_6100)]);
    assert_points(
        &fixture.only_span(1),
        &[(48100, 100.0), (52800, 100.0)],
        "始まりが範囲の下限",
    );
}

#[test]
fn cd4_the_time_follows_the_track_offset() {
    // 開始位置補正 4800 サンプル (0.1 秒): 音符 A の出力の時刻は x 110〜210 になる。 x 130 は出力 62400、元音源 57600
    let mut fixture = draw_fixture("cd4n");
    let track = fixture.track_id(0);
    fixture.session_mut().apply(vox_core::Command::SetOffset {
        track,
        samples: vox_core::FrameOffset(4800),
    });
    fixture.harness.run();
    fixture.turn_draw_on();
    fixture.draw_through(&[(130.0, Y_6100), (150.0, Y_6100)]);
    assert_points(
        &fixture.only_span(1),
        &[(57600, 100.0), (67200, 100.0)],
        "開始位置補正あり",
    );
}

#[test]
fn cd4_without_analysis_frames_a_body_drag_does_nothing_in_draw_mode() {
    // 解析のフレームがなく描けないときも、ON の間は音符の本体のドラッグで音高を動かさず、トランザクションも始めない
    let mut fixture = draw_fixture("cd4i");
    fixture.install_analysis(vec![note_a(), note_b()], None);
    fixture.turn_draw_on();
    let history = fixture.history();
    let press = at(&fixture, 150.0, Y_BODY);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 150.0, Y_BODY - PX_PER_SEMITONE);
    fixture.move_to(to);
    assert!(
        !fixture.session().in_transaction(),
        "描けないドラッグはトランザクションを始めない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.note_center_manual(1), None);
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(fixture.history(), history);
}

impl Fixture {
    /// 音符 `id` の `center.manual` (今の版)。
    fn note_center_manual(&self, id: u64) -> Option<Cents> {
        let track = self.track_at(0);
        let analysis = track.analysis.as_ref()?;
        analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .find(|note| note.id == NoteId(id))
            .and_then(|note| note.center.manual)
    }
}

// ---- CD10: Undo の 1 段 ----

#[test]
fn cd10_one_drag_is_one_undo_step() {
    let mut fixture = draw_fixture("cd10a");
    fixture.turn_draw_on();
    let history = fixture.history();
    fixture.draw_through(&[
        (120.0, Y_6100),
        (130.0, Y_6200),
        (140.0, Y_6100),
        (160.0, Y_6100),
    ]);
    assert_eq!(fixture.history(), history + 1, "1 回のなぞりで 1 段");
    let first = fixture.curve_of(1);
    assert!(first.is_some());

    // 重ねて描くと、さらに 1 段。 1 回の Undo で重ねる前のカーブに戻る
    fixture.draw_through(&[(130.0, Y_6200), (150.0, Y_6200)]);
    assert_eq!(fixture.history(), history + 2);
    assert_ne!(fixture.curve_of(1), first);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(
        fixture.curve_of(1),
        first,
        "1 回の Undo でなぞる前の描いたカーブに戻る"
    );
    fixture.edit_menu("元に戻す");
    assert_eq!(
        fixture.curve_of(1),
        None,
        "もう 1 回の Undo で最初のなぞりも戻る"
    );
}

#[test]
fn cd10_clear_curves_is_one_undo_step() {
    let mut fixture = draw_fixture("cd10b");
    fixture.turn_draw_on();
    fixture.draw_through(&[(120.0, Y_6100), (160.0, Y_6100)]);
    let drawn = fixture.curve_of(1);
    assert!(drawn.is_some());
    let history = fixture.history();

    fixture.open_menu_on_a();
    fixture.press_clear_menu_item();
    assert_eq!(fixture.curve_of(1), None, "描いたカーブが消える");
    assert_eq!(fixture.history(), history + 1, "1 段");

    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.curve_of(1), drawn, "1 回の Undo で戻る");
}

// ---- CD11: 表示 ----

/// 音符 A の範囲の有声のフレームのカーブ (色が `CURVE` の折れ線) が 1 本で、x の範囲ごとの y が期待どおりか調べる。
fn assert_curve_values(fixture: &Fixture, drawn: (f32, f32), expected_y: f32, what: &str) {
    let area = fixture.vocal_area();
    let paths: Vec<PathShape> = curve_paths(fixture);
    assert_eq!(paths.len(), 1, "{what}: 有声のフレームの連続は 1 本");
    for point in &paths[0].points {
        let x = point.x - area.left();
        let y = point.y - area.top();
        if x >= drawn.0 && x <= drawn.1 {
            assert!(
                near(y, expected_y),
                "{what}: x {x} の y {y} は {expected_y} のはず"
            );
        } else if x < drawn.0 - 3.5 || x > drawn.1 + 3.5 {
            // つなぎの 30 ms (3 px) の外は F0 (6000 セント = y 41.5)
            assert!(near(y, Y_BODY), "{what}: x {x} の y {y} は {Y_BODY} のはず");
        }
    }
}

#[test]
fn cd11_curve_shows_drawn_values_during_and_after_the_drag() {
    let mut fixture = draw_fixture("cd11");
    // 描く前は F0 (y 41.5) のまま
    assert_curve_values(&fixture, (0.0, 0.0), Y_BODY, "描く前");
    fixture.turn_draw_on();

    fixture.begin_drawing(&[(120.0, Y_6100), (160.0, Y_6100)]);
    assert!(fixture.session().in_transaction(), "ドラッグの間");
    assert_curve_values(&fixture, (120.0, 160.0), Y_6100, "ドラッグの間");

    let to = at(&fixture, 160.0, Y_6100);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_curve_values(&fixture, (120.0, 160.0), Y_6100, "確定の後");
}

#[test]
fn cd11_the_display_uses_the_render_range_at_the_end_of_the_phrase() {
    // 音符 A の終わり (フレーム 400) の先も有声 (フレーム 450 まで)。 描く点の最後は 95999 (音符の終わりの 1 つ手前)。
    // フレーズのレンダリングの範囲の終わりは、音符の終わり 96000 の 20 ms (960 サンプル) 先の 96960 で、範囲の最後のサンプルは 96959。
    // つなぎの区間は (96959 − 1440, 96959] = (95519, 96959] で、足りない分が描いた区間の内側に入る。 フレーム 399 (95760) の
    // 重みは (95760 − 95519) / 1440 = 0.167361 で、目標は 6100 − 100 × 0.167361 = 6083.264 セント。 y = 41.5 − 83.264 × 0.19 = 25.68。
    // 範囲を使わない版 (窓が (95999, 97439]) では、フレーム 399 は窓の外で 6100 セント (y 22.5) のままになる
    let mut fixture = Fixture::vocal_fixture("cd11b");
    fixture.install_analysis(vec![note_a(), note_b()], Some(frames_voiced_in(200..450)));
    fixture.turn_draw_on();
    fixture.draw_through(&[(190.0, Y_6100), (230.0, Y_6100)]);
    let last = fixture.only_span(1).last().map(|(frame, _)| frame.0);
    assert_eq!(last, Some(95999), "描いた点の最後は音符の終わりの 1 つ手前");

    let area = fixture.vocal_area();
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 1, "有声のフレームの連続は 1 本");
    // フレーム 399 の x は 199.5
    let point = paths[0]
        .points
        .iter()
        .find(|point| near(point.x - area.left(), 199.5));
    assert!(point.is_some(), "x 199.5 の点がある");
    let y = point.map_or(f32::NAN, |point| point.y - area.top());
    assert!((y - 25.68).abs() < 0.05, "x 199.5 の y {y} は 25.68 のはず");
}

#[test]
fn cd11_the_display_shows_the_blend_in_the_margin_after_the_last_note() {
    // 上と同じ場面。 つなぎの区間 (95519, 96959] は、フレーズの最後の音符の終わり (96000 = フレーム 400) の先ののりしろにも
    // かかる。 レンダリングはのりしろの中でもつなぎを続けるので、表示も同じ値にする (F0 に戻して段差を作らない)。
    // 重みは (96959 − t) / 1440。 フレーム 400 (t = 96000) は 959 / 1440 で、目標は 6000 + 100 × 0.665972 = 6066.597 セント、
    // y = 41.5 − 66.597 × 0.19 = 28.847 (x 200.0)。 フレーム 403 (t = 96720) は 239 / 1440 で、目標は 6016.597 セント、
    // y = 41.5 − 16.597 × 0.19 = 38.347 (x 201.5)。 フレーム 404 (t = 96960) は範囲の外で F0 (y 41.5、x 202.0)
    let mut fixture = Fixture::vocal_fixture("cd11c");
    fixture.install_analysis(vec![note_a(), note_b()], Some(frames_voiced_in(200..450)));
    fixture.turn_draw_on();
    fixture.draw_through(&[(190.0, Y_6100), (230.0, Y_6100)]);

    let area = fixture.vocal_area();
    let paths = curve_paths(&fixture);
    assert_eq!(paths.len(), 1, "有声のフレームの連続は 1 本");
    for (x, expected_y) in [(200.0, 28.847), (201.5, 38.347), (202.0, Y_BODY)] {
        let point = paths[0]
            .points
            .iter()
            .find(|point| near(point.x - area.left(), x));
        assert!(point.is_some(), "x {x} の点がある");
        let y = point.map_or(f32::NAN, |point| point.y - area.top());
        assert!(
            (y - expected_y).abs() < 0.05,
            "x {x} の y {y} は {expected_y} のはず"
        );
    }
}

// ---- CD9: 「描いたカーブを消す」 ----

#[test]
fn cd9_clear_curves_menu_is_enabled_only_with_a_curve() {
    // 描いたカーブを持つ音符が 0 個: 無効
    let mut fixture = draw_fixture("cd9");
    select_in_order(&mut fixture, &[1]);
    fixture.open_menu_on_a();
    assert!(fixture.item_disabled(CLEAR_LABEL), "0 個のとき無効");

    // 1 個 (音符 A に描く): 有効。 押すと消える
    let mut fixture = draw_fixture("cd9-one");
    fixture.turn_draw_on();
    fixture.draw_through(&[(120.0, Y_6100), (160.0, Y_6100)]);
    select_in_order(&mut fixture, &[1]);
    fixture.open_menu_on_a();
    assert!(!fixture.item_disabled(CLEAR_LABEL), "1 個のとき有効");
    let history_before = fixture.history();
    fixture.press_clear_menu_item();
    assert_eq!(fixture.curve_of(1), None);
    assert_eq!(fixture.history(), history_before + 1);

    // 描いたカーブを持つ音符 (A) を選んでいなければ無効 (音符 B だけを選ぶ)
    let mut fixture = draw_fixture("cd9-other");
    fixture.turn_draw_on();
    fixture.draw_through(&[(120.0, Y_6100), (160.0, Y_6100)]);
    select_in_order(&mut fixture, &[2]);
    let pos = at(&fixture, 325.0, 22.5);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
    fixture.harness.run();
    assert!(
        fixture.item_disabled(CLEAR_LABEL),
        "選んだ音符が描いたカーブを持たなければ無効"
    );
}

// ---- Review Focus 1: 描いている途中の取り消し ----

#[test]
fn rf1_losing_the_focus_while_drawing_leaves_no_open_transaction() {
    let mut fixture = draw_fixture("rf1a");
    fixture.turn_draw_on();
    let history = fixture.history();
    fixture.begin_drawing(&[(120.0, Y_6100), (130.0, Y_6100), (140.0, Y_6100)]);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    fixture.lose_focus();

    assert!(
        !fixture.session().in_transaction(),
        "フォーカスを失うと確定する"
    );
    assert_eq!(fixture.history(), history + 1, "その時点の軌跡で 1 段");
    let span = fixture.only_span(1);
    assert_points(
        &span,
        &[(57600, 100.0), (62400, 100.0), (67200, 100.0)],
        "確定した点",
    );

    // 取り消した後に動かして離しても、何も変わらない
    let to = at(&fixture, 170.0, Y_6200);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    assert_points(
        &fixture.only_span(1),
        &[(57600, 100.0), (62400, 100.0), (67200, 100.0)],
        "取り消した後は変わらない",
    );
}

#[test]
fn rf1_escape_and_undo_while_drawing_leave_no_open_transaction() {
    // Esc は音符の選択の解除で、描く操作の取り消しの経路ではない (音高を動かすドラッグと同じ)。 最中に押しても、
    // 離したときに確定し、トランザクションが開いたまま残らない。 Undo は、トランザクションの最中は効かない
    let mut fixture = draw_fixture("rf1b");
    fixture.turn_draw_on();
    let history = fixture.history();
    fixture.begin_drawing(&[(120.0, Y_6100), (130.0, Y_6100)]);
    assert!(fixture.session().in_transaction());

    fixture.press_key_in_one_frame(NONE, Key::Escape);
    assert!(fixture.session().in_transaction(), "Esc では取り消されない");
    fixture.press_key_in_one_frame(CTRL, Key::Z);
    assert!(fixture.session().in_transaction(), "最中の Undo は効かない");
    assert_eq!(fixture.history(), history, "確定前は履歴が増えない");

    let to = at(&fixture, 140.0, Y_6100);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction(), "離すと確定する");
    assert_eq!(fixture.history(), history + 1);
    assert_points(
        &fixture.only_span(1),
        &[(57600, 100.0), (62400, 100.0), (67200, 100.0)],
        "確定した点",
    );
}
