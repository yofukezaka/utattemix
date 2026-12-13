//! f052 (音高の変更) の画面のテスト。 ここでは、半音スナップの設定と「詳細」の「音符」の欄 (feature doc の
//! `### 半音スナップの設定`、検証項目 PM9) を確かめる。
//!
//! 期待値は feature doc の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (歌ってみたボーカルと音符 A・B)。

use std::path::Path;

use egui::accesskit::{Role, Toggled};
use vox_core::{Cents, NoteId, TrackId};

use super::note_selection::{at, ids, three_notes_fixture};
use super::vocal_editor::{note, note_a, note_b};
use super::*;
use crate::messages::NO_TRACK_SELECTED;

const SNAP_LABEL: &str = "半音に合わせる";
const SECTION_LABEL: &str = "音符";

impl Fixture {
    /// 「半音に合わせる」のチェックボックスの状態。 表示されていなければ `None`。
    fn snap_checkbox(&self) -> Option<Toggled> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, SNAP_LABEL)
            .and_then(|node| node.accesskit_node().toggled())
    }

    /// 「半音に合わせる」のチェックボックスを押す。
    fn click_snap_checkbox(&mut self) {
        let node = self
            .harness
            .query_by_role_and_label(Role::CheckBox, SNAP_LABEL);
        assert!(
            node.is_some(),
            "「{SNAP_LABEL}」のチェックボックスが表示されている"
        );
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    fn snap_to_semitone(&self) -> bool {
        self.app().vocal_editor().snap_to_semitone
    }
}

/// eframe の永続化の保存先の代わり。 書き込んだキーと値を覚える。
#[derive(Default)]
struct RecordingStorage {
    writes: Vec<(String, String)>,
}

impl eframe::Storage for RecordingStorage {
    fn get_string(&self, _key: &str) -> Option<String> {
        None
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.writes.push((key.to_string(), value));
    }

    fn remove_string(&mut self, _key: &str) {}

    fn flush(&mut self) {}
}

/// フォルダ `dir` の下のすべてのファイルの (相対のパス, 中身)。
fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap_or(&path);
                found.push((
                    name.display().to_string(),
                    std::fs::read(&path).unwrap_or_default(),
                ));
            }
        }
    }
    found
}

/// `bytes` に、大文字と小文字を区別せず `needle` が含まれるか。
fn contains_ignore_case(bytes: &[u8], needle: &str) -> bool {
    let haystack = bytes.to_ascii_lowercase();
    let needle = needle.to_ascii_lowercase();
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

// ---- PM9: 半音スナップの設定 ----

#[test]
fn pm9_snap_is_on_at_start_and_the_checkbox_toggles_it() {
    let mut fixture = Fixture::new("pm9a");
    assert!(fixture.snap_to_semitone(), "起動直後は ON");
    fixture.show_detail();
    assert_eq!(
        fixture.snap_checkbox(),
        Some(Toggled::True),
        "「詳細」にチェックありのチェックボックスが出ている"
    );

    fixture.click_snap_checkbox();
    assert!(!fixture.snap_to_semitone());
    assert_eq!(fixture.snap_checkbox(), Some(Toggled::False));

    fixture.click_snap_checkbox();
    assert!(fixture.snap_to_semitone());
    assert_eq!(fixture.snap_checkbox(), Some(Toggled::True));
}

#[test]
fn pm9_new_and_open_keep_the_setting() {
    let mut fixture = Fixture::vocal_fixture("pm9b");
    let saved = fixture.save_as("pm9b");
    fixture.show_detail();
    fixture.click_snap_checkbox();
    assert!(!fixture.snap_to_semitone());

    fixture.file_item("新規プロジェクト");
    assert_eq!(fixture.track_count(), 0, "新規で空のドキュメントになる");
    assert!(!fixture.snap_to_semitone(), "新規の後も OFF");
    assert_eq!(fixture.snap_checkbox(), Some(Toggled::False));

    fixture.open_dir(&saved);
    assert_eq!(
        fixture.track_count(),
        1,
        "開いて、トラックのあるドキュメントになる"
    );
    assert!(!fixture.snap_to_semitone(), "開いた後も OFF");
    assert_eq!(fixture.snap_checkbox(), Some(Toggled::False));
}

#[test]
fn pm9_the_setting_is_not_saved_and_a_restart_turns_it_on() {
    let mut fixture = Fixture::vocal_fixture("pm9c");
    fixture.show_detail();
    fixture.click_snap_checkbox();
    assert!(!fixture.snap_to_semitone());
    let saved = fixture.save_as("pm9c");

    // プロジェクトのフォルダにも、アプリの設定のフォルダにも、スナップの設定が書かれない
    let project_files = files_under(&saved);
    assert!(
        project_files.iter().any(|(name, _)| name == "project.json"),
        "保存で project.json が書かれている: {:?}",
        project_files
            .iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    );
    for (name, bytes) in &project_files {
        assert!(
            !contains_ignore_case(bytes, "snap"),
            "{name} に snap がない"
        );
    }
    for (name, bytes) in &files_under(&fixture.tmp.path().join("settings")) {
        assert!(
            !contains_ignore_case(bytes, "snap"),
            "{name} に snap がない"
        );
    }

    // eframe の永続化の保存先にも書かれない
    let mut storage = RecordingStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    for (key, value) in &storage.writes {
        assert!(
            !contains_ignore_case(key.as_bytes(), "snap")
                && !contains_ignore_case(value.as_bytes(), "snap"),
            "永続化の保存先に書いたキー {key} と値に snap がない"
        );
    }

    // 同じ設定のフォルダで起動し直すと ON に戻る
    let settings_dir = fixture.tmp.path().join("settings");
    let restarted = Fixture::with_config("pm9c-restart", move |config, _| {
        config.settings_dir = settings_dir;
    });
    assert!(restarted.snap_to_semitone());
}

#[test]
fn pm9_the_section_is_shown_without_a_selected_track() {
    let mut fixture = Fixture::new("pm9d");
    fixture.show_detail();
    assert!(
        fixture.has_label(NO_TRACK_SELECTED),
        "トラックを選んでいない"
    );
    assert!(fixture.has_label(SECTION_LABEL), "見出し「音符」が出ている");
    assert_eq!(fixture.snap_checkbox(), Some(Toggled::True));

    // トラックを選んでいるときも、同じ欄が出る
    let mut fixture = Fixture::vocal_fixture("pm9d-track");
    fixture.show_detail();
    assert!(fixture.has_label(SECTION_LABEL));
    assert_eq!(fixture.snap_checkbox(), Some(Toggled::True));
}

#[test]
fn pm9_the_section_is_below_the_inspector_and_inside_the_detail_area() {
    let mut fixture = Fixture::vocal_fixture("pm9e");
    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(1)));
    fixture.show_detail();
    let area = fixture.inspector_rect();
    let volume = fixture
        .app()
        .layout()
        .volume_slider
        .map(|slider| slider.rect);
    assert!(volume.is_some(), "音量スライダーが描かれている");
    let volume = volume.unwrap_or(area);
    let heading = fixture.harness.get_by_label(SECTION_LABEL).rect();
    let checkbox = fixture
        .harness
        .get_by_role_and_label(Role::CheckBox, SNAP_LABEL)
        .rect();
    assert!(
        area.contains_rect(heading),
        "見出しが「詳細」の領域の中にある"
    );
    assert!(
        area.contains_rect(checkbox),
        "チェックボックスが「詳細」の領域の中にある"
    );
    assert!(
        heading.top() > volume.bottom(),
        "見出しが音量スライダーの下にある: {heading:?} {:?}",
        volume
    );
    assert!(
        checkbox.top() > heading.bottom(),
        "チェックボックスが見出しの下にある"
    );
}

/// 右ペインが低く、隠れたスライダーの当たり判定が「半音に合わせる」のチェックボックスに重なる窓の高さ (px)。
const LOW_WINDOW_HEIGHT: f32 = 240.0;

#[test]
fn pm9_pressing_the_checkbox_in_a_low_window_does_not_move_a_hidden_slider() {
    let mut fixture = Fixture::vocal_fixture("pm9f");
    fixture.click_row(0);
    fixture.show_detail();
    fixture.size.y = LOW_WINDOW_HEIGHT;
    let size = fixture.size;
    fixture.harness.set_size(size);
    fixture.harness.run();

    // 前提: チェックボックスの中心が、音量スライダーの部品の領域に入っている (インスペクターの下の「音符」の欄が覆う)
    let checkbox = fixture
        .harness
        .get_by_role_and_label(Role::CheckBox, SNAP_LABEL)
        .rect();
    let volume = fixture.harness.get_by_label("音量スライダー").rect();
    assert!(
        volume.contains(checkbox.center()),
        "チェックボックスが音量スライダーに重なる窓の高さ: {checkbox:?} {volume:?}"
    );
    let volume_before = fixture.track_at(0).volume_db;
    let pan_before = fixture.track_at(0).pan;
    let history_before = fixture.history();

    fixture.click_snap_checkbox();

    assert!(!fixture.snap_to_semitone(), "チェックボックスは効く");
    assert_eq!(fixture.track_at(0).volume_db, volume_before);
    assert_eq!(fixture.track_at(0).pan, pan_before);
    assert_eq!(fixture.history(), history_before);
}

// ---- PM3〜PM6: 音符の本体のドラッグ ----
//
// 場面は f051 の `three_notes_fixture` (音符 A・B・C は識別子 1・2・3)。 縦軸は 19 px/半音で、中心は A=6000・B=6100・
// C=6000。 本体の中心は A (150, 41.5)、B (325, 22.5)、C (525, 41.5)。 上へ動かす量は px で書く
// (19 px = 100 セント)。

const A_BODY: (f32, f32) = (150.0, 41.5);
const B_BODY: (f32, f32) = (325.0, 22.5);
const C_BODY: (f32, f32) = (525.0, 41.5);
/// 1 半音の px (縦軸の既定)。
const PX_PER_SEMITONE: f32 = 19.0;

impl Fixture {
    /// 音符 `id` の `center.manual` (今の版。 ドラッグの間は仮の版)。
    fn manual_of(&self, id: u64) -> Option<Cents> {
        self.note_of(id).center.manual
    }

    /// 音符 `id` の中心音高の有効値。
    fn effective_of(&self, id: u64) -> f64 {
        self.note_of(id).center.effective().0
    }

    fn note_of(&self, id: u64) -> vox_core::Note {
        let track = &self.session().document().tracks()[0];
        let found = track.analysis.as_ref().and_then(|analysis| {
            analysis
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .find(|note| note.id == NoteId(id))
                .cloned()
        });
        assert!(found.is_some(), "音符 {id} がある");
        found.unwrap_or_else(note_a)
    }

    /// 本体の中心 `body` から、上へ `up_px` 動かした位置。
    fn dragged_to(&self, body: (f32, f32), up_px: f32) -> Pos2 {
        at(self, body.0, body.1 - up_px)
    }

    /// 押している修飾キーを、`mods` にする (次のフレーム以降も続く)。
    fn hold(&mut self, mods: Modifiers) {
        self.frame_with(vec![Event::ModifiersChanged(mods)]);
    }

    /// 「半音に合わせる」を設定する。
    fn set_snap(&mut self, on: bool) {
        self.harness.state_mut().vocal_editor_mut().snap_to_semitone = on;
        self.harness.run();
    }

    /// 修飾キー `mods` を押したまま `body` を押し、上へ `up_px` 動かして離す。 押している間も `mods` を保つ。
    fn drag_up(&mut self, body: (f32, f32), up_px: f32, mods: Modifiers) {
        self.hold(mods);
        let press = at(self, body.0, body.1);
        self.press_with(press, mods);
        let to = self.dragged_to(body, up_px);
        self.move_to(to);
        self.release_with(to, mods);
        self.hold(NONE);
        self.harness.run();
    }
}

fn assert_cents(actual: Option<Cents>, expected: f64, what: &str) {
    assert!(
        actual.is_some_and(|cents| (cents.0 - expected).abs() < 0.01),
        "{what}: {actual:?} は {expected} のはず"
    );
}

#[test]
fn pm3_a_snapped_drag_moves_to_the_nearest_semitone_and_pushes_one_step() {
    let mut fixture = three_notes_fixture("pm3a");
    let history = fixture.history();
    assert_eq!(fixture.manual_of(1), None);

    fixture.drag_up(A_BODY, PX_PER_SEMITONE, NONE);

    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1, "履歴が 1 段増える");
    assert!(!fixture.session().in_transaction());
}

#[test]
fn pm3_the_snap_target_changes_between_9_and_10_pixels() {
    // 9 px は 47.4 セントで 6000 のまま、10 px は 52.6 セントで 6100
    let mut fixture = three_notes_fixture("pm3b");
    let history = fixture.history();
    fixture.drag_up(A_BODY, 9.0, NONE);
    assert_eq!(fixture.effective_of(1), 6000.0);
    assert_eq!(fixture.history(), history, "動かないので履歴が増えない");

    fixture.drag_up(A_BODY, 10.0, NONE);
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn pm3_three_pixels_is_a_click_and_four_pixels_is_a_drag() {
    let mut fixture = three_notes_fixture("pm3c");
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    for (up_px, is_drag) in [(3.0_f32, false), (4.0, true)] {
        let history = fixture.history();
        fixture.press_with(press, NONE);
        fixture.move_to(fixture.dragged_to(A_BODY, up_px));
        assert_eq!(
            fixture.session().in_transaction(),
            is_drag,
            "{up_px} px の動きでトランザクションが始まるか"
        );
        fixture.release_with(fixture.dragged_to(A_BODY, up_px), NONE);
        fixture.harness.run();
        assert!(!fixture.session().in_transaction());
        // 4 px (21 セント) では半音の位置が動かないので、どちらも音高と履歴は変わらない
        assert_eq!(fixture.effective_of(1), 6000.0, "{up_px} px");
        assert_eq!(fixture.history(), history, "{up_px} px");
    }
}

#[test]
fn pm3_a_horizontal_move_does_not_change_the_pitch() {
    let mut fixture = three_notes_fixture("pm3d");
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    let to = at(&fixture, A_BODY.0 + 40.0, A_BODY.1);
    fixture.move_to(to);
    assert!(
        !fixture.session().in_transaction(),
        "水平の動きではドラッグにならない"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), None);
    assert_eq!(fixture.history(), history);
}

#[test]
fn pm3_returning_to_the_press_point_pushes_no_step() {
    // A は手動値 (6000) を持つ。 6100 まで動かしてから押した位置に戻して離すと、押した時点と同じ値で履歴が増えない
    let mut fixture = Fixture::vocal_fixture("pm3e");
    let mut held = note_a();
    held.center.manual = Some(Cents(6000.0));
    fixture.install_analysis(vec![held, note_b()], None);
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)), "途中は仮の版");
    fixture.release_with(press, NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), Some(Cents(6000.0)));
    assert_eq!(fixture.history(), history);
}

#[test]
fn pm3_returning_a_note_without_a_manual_value_to_the_press_point_keeps_it_unset() {
    // A は手動値を持たない。 動かしてから押した位置に戻して離すと、手動値は None のままで、履歴も増えない
    let mut fixture = three_notes_fixture("pm3f");
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)), "途中は仮の版");
    fixture.move_to(press);
    assert_eq!(fixture.manual_of(1), None, "戻すと仮の版も手動値なし");
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)), "また動かせる");
    fixture.release_with(press, NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), None);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn pm5_returning_every_selected_note_to_the_press_point_keeps_them_unset() {
    let mut fixture = three_notes_fixture("pm5e");
    select_all_three(&mut fixture);
    let history = fixture.history();
    let press = at(&fixture, B_BODY.0, B_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(B_BODY, 2.0 * PX_PER_SEMITONE));
    assert_eq!(fixture.manual_of(3), Some(Cents(6200.0)));
    fixture.release_with(press, NONE);
    fixture.harness.run();
    for id in [1, 2, 3] {
        assert_eq!(fixture.manual_of(id), None, "音符 {id}");
    }
    assert_eq!(fixture.history(), history);
}

#[test]
fn pm4_without_snap_the_drag_follows_the_mouse() {
    let mut fixture = three_notes_fixture("pm4a");
    fixture.set_snap(false);
    fixture.drag_up(A_BODY, 10.0, NONE);
    // 10 px = 100 / 19 * 10 = 52.63 セント
    assert_cents(fixture.manual_of(1), 6052.63, "スナップ OFF");
}

#[test]
fn pm4_alt_inverts_the_snap_from_the_next_move() {
    let mut fixture = three_notes_fixture("pm4b");
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, 10.0));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)), "ON は吸い付く");

    // 途中で Alt を押す。 次の動きから自由になる
    fixture.hold(ALT);
    fixture.move_to(fixture.dragged_to(A_BODY, 11.0));
    assert_cents(fixture.manual_of(1), 6057.89, "Alt を押している間");

    // Alt を離す。 離した位置で、吸い付きに戻る
    fixture.hold(NONE);
    fixture.release_with(fixture.dragged_to(A_BODY, 11.0), NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn pm4_alt_snaps_when_the_setting_is_off() {
    let mut fixture = three_notes_fixture("pm4c");
    fixture.set_snap(false);
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, 10.0));
    assert_cents(fixture.manual_of(1), 6052.63, "OFF は自由");

    fixture.hold(ALT);
    fixture.move_to(fixture.dragged_to(A_BODY, 11.0));
    assert_eq!(
        fixture.manual_of(1),
        Some(Cents(6100.0)),
        "Alt を押している間は吸い付く"
    );
    fixture.hold(NONE);
    fixture.release_with(fixture.dragged_to(A_BODY, 11.0), NONE);
    fixture.harness.run();
    assert_cents(fixture.manual_of(1), 6057.89, "Alt を離した位置では自由");
}

/// A・B・C を選び、起点を C にする (`select_only` で A、続けて B・C を `toggle`)。
fn select_all_three(fixture: &mut Fixture) {
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(1));
        notes.toggle(track, NoteId(2));
        notes.toggle(track, NoteId(3));
    });
}

#[test]
fn pm5_the_grabbed_note_snaps_and_the_others_move_by_the_same_amount() {
    let mut fixture = three_notes_fixture("pm5a");
    select_all_three(&mut fixture);
    let history = fixture.history();

    // B (6100) を 10 px (52.6 セント) 上へ。 B は 6200 に吸い付き、A・C も +100
    fixture.drag_up(B_BODY, 10.0, NONE);

    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(3), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1, "履歴は 1 段");

    fixture.session_mut().undo();
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), None);
    assert_eq!(fixture.manual_of(2), None);
    assert_eq!(fixture.manual_of(3), None);
    assert_eq!(fixture.history(), history, "1 回の Undo で 3 つとも戻る");
}

/// C を base 4800・手動値 5950 (base + 1150) にした場面。 C は A の半音の半分だけ下にある (本体の中心は (525, 51))。
fn fixture_with_c_near_the_top_end(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    let mut c = note(3, 240_000, 24_000, 4800.0, 1.0);
    c.center.manual = Some(Cents(5950.0));
    fixture.install_analysis(vec![note_a(), note_b(), c], None);
    select_all_three(&mut fixture);
    fixture
}

const C_NEAR_THE_TOP_END: (f32, f32) = (525.0, 51.0);

#[test]
fn pm5_the_whole_selection_stops_when_one_note_reaches_the_end() {
    // 上端は C の base + 1200 (7200 ではなく 6000)。 動かせる量の上限は +50。 C を掴んで大きく動かすと、C は 6000、A・B は +50
    let mut fixture = fixture_with_c_near_the_top_end("pm5b");
    fixture.drag_up(C_NEAR_THE_TOP_END, 20.0, NONE);
    assert_eq!(fixture.manual_of(3), Some(Cents(6000.0)));
    assert_eq!(fixture.manual_of(1), Some(Cents(6050.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6150.0)));
}

#[test]
fn pm5_without_snap_the_whole_selection_stops_at_the_end_too() {
    let mut fixture = fixture_with_c_near_the_top_end("pm5c");
    fixture.set_snap(false);
    // B を掴んで同じだけ (20 px = 105 セント) 動かす。 範囲は +50 まで
    fixture.drag_up(B_BODY, 20.0, NONE);
    assert_eq!(fixture.manual_of(3), Some(Cents(6000.0)));
    assert_eq!(fixture.manual_of(1), Some(Cents(6050.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6150.0)));
}

#[test]
fn pm5_grabbing_a_note_that_cannot_move_keeps_every_note_still() {
    // スナップ ON で A を掴む。 範囲は +50 までで、A の 6000 から +50 の間に半音の位置は 6000 だけ (動かない)
    let mut fixture = fixture_with_c_near_the_top_end("pm5d");
    let history = fixture.history();
    fixture.drag_up(A_BODY, 20.0, NONE);
    // 範囲 [-1200, 50] に半音の位置 (6000 から +0) があるので、動かさない結果になる
    assert_eq!(fixture.effective_of(1), 6000.0);
    assert_eq!(fixture.effective_of(2), 6100.0);
    assert_eq!(fixture.effective_of(3), 5950.0);
    assert_eq!(fixture.history(), history);
}

fn selected(fixture: &Fixture) -> (std::collections::BTreeSet<NoteId>, Option<NoteId>) {
    (fixture.selected_note_ids(), fixture.anchor())
}

/// 選んでいる音符を、`values` の順に `toggle` で置く (最後が起点)。
fn select_in_order(fixture: &mut Fixture, values: &[u64]) {
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(values[0]));
        for value in &values[1..] {
            notes.toggle(track, NoteId(*value));
        }
    });
}

#[test]
fn pm6_dragging_an_unselected_note_selects_only_it_and_moves_it() {
    let mut fixture = three_notes_fixture("pm6a");
    select_in_order(&mut fixture, &[2]);
    fixture.drag_up(A_BODY, PX_PER_SEMITONE, NONE);
    assert_eq!(selected(&fixture), (ids(&[1]), Some(NoteId(1))));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), None);
}

#[test]
fn pm6_dragging_a_selected_note_keeps_the_selection_and_the_anchor() {
    let mut fixture = three_notes_fixture("pm6b");
    select_in_order(&mut fixture, &[1, 2]);
    fixture.drag_up(A_BODY, PX_PER_SEMITONE, NONE);
    assert_eq!(selected(&fixture), (ids(&[1, 2]), Some(NoteId(2))));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
    assert_eq!(fixture.manual_of(3), None);
}

#[test]
fn pm6_ctrl_drag_adds_an_unselected_note_and_moves_all() {
    let mut fixture = three_notes_fixture("pm6c");
    select_in_order(&mut fixture, &[2]);
    fixture.drag_up(A_BODY, PX_PER_SEMITONE, CTRL);
    assert_eq!(selected(&fixture), (ids(&[1, 2]), Some(NoteId(1))));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
}

#[test]
fn pm6_ctrl_drag_on_a_selected_note_keeps_it_selected() {
    let mut fixture = three_notes_fixture("pm6d");
    select_in_order(&mut fixture, &[1, 2]);
    fixture.drag_up(A_BODY, PX_PER_SEMITONE, CTRL);
    assert_eq!(selected(&fixture), (ids(&[1, 2]), Some(NoteId(2))));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
}

#[test]
fn pm6_shift_drag_selects_the_range_from_the_anchor_and_moves_it() {
    let mut fixture = three_notes_fixture("pm6e");
    select_in_order(&mut fixture, &[1]);
    fixture.drag_up(C_BODY, PX_PER_SEMITONE, SHIFT);
    assert_eq!(selected(&fixture), (ids(&[1, 2, 3]), Some(NoteId(1))));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
    assert_eq!(fixture.manual_of(3), Some(Cents(6100.0)));
}

#[test]
fn pm6_a_ctrl_click_without_dragging_adds_and_removes_the_note() {
    let mut fixture = three_notes_fixture("pm6f");
    let history = fixture.history();
    select_in_order(&mut fixture, &[1]);
    // 選んでいない B を Ctrl+クリック: 加わり、起点になる
    let b = at(&fixture, B_BODY.0, B_BODY.1);
    fixture.click_with(b, CTRL);
    assert_eq!(selected(&fixture), (ids(&[1, 2]), Some(NoteId(2))));
    // 選んでいる A を Ctrl+クリック: 外れ、起点になる
    let a = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.click_with(a, CTRL);
    assert_eq!(selected(&fixture), (ids(&[2]), Some(NoteId(1))));
    assert_eq!(fixture.history(), history, "音高は変わらない");
}

#[test]
fn pm6_a_shift_click_selects_the_range_and_keeps_the_anchor() {
    let mut fixture = three_notes_fixture("pm6g");
    select_in_order(&mut fixture, &[1]);
    let c = at(&fixture, C_BODY.0, C_BODY.1);
    fixture.click_with(c, SHIFT);
    assert_eq!(selected(&fixture), (ids(&[1, 2, 3]), Some(NoteId(1))));
}

#[test]
fn pm6_a_plain_click_on_a_selected_note_selects_only_it() {
    let mut fixture = three_notes_fixture("pm6h");
    select_in_order(&mut fixture, &[1, 2]);
    let b = at(&fixture, B_BODY.0, B_BODY.1);
    fixture.click_with(b, NONE);
    assert_eq!(selected(&fixture), (ids(&[2]), Some(NoteId(2))));
}

#[test]
fn pm6_alt_acts_as_no_modifier_for_the_click_and_the_drag() {
    let mut fixture = three_notes_fixture("pm6i");
    select_in_order(&mut fixture, &[2]);
    let a = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.click_with(a, ALT);
    assert_eq!(selected(&fixture), (ids(&[1]), Some(NoteId(1))));

    // Alt のドラッグも、選択は修飾キーなしと同じ (A だけ)。 スナップは反転し、10 px は吸い付かない
    select_in_order(&mut fixture, &[2]);
    fixture.drag_up(A_BODY, 10.0, ALT);
    assert_eq!(selected(&fixture), (ids(&[1]), Some(NoteId(1))));
    assert_cents(fixture.manual_of(1), 6052.63, "Alt のドラッグは自由");
    assert_eq!(fixture.manual_of(2), None);
}

#[test]
fn pm6_ctrl_shift_acts_as_ctrl_for_the_click_and_the_drag() {
    let mut fixture = three_notes_fixture("pm6j");
    select_in_order(&mut fixture, &[1]);
    // Ctrl+Shift+クリック: 範囲ではなく、B だけが加わる
    let b = at(&fixture, B_BODY.0, B_BODY.1);
    fixture.click_with(b, CTRL_SHIFT);
    assert_eq!(selected(&fixture), (ids(&[1, 2]), Some(NoteId(2))));

    // Ctrl+Shift+ドラッグ: C だけが加わり (範囲の B ではなく)、全体が動く
    select_in_order(&mut fixture, &[1]);
    fixture.drag_up(C_BODY, PX_PER_SEMITONE, CTRL_SHIFT);
    assert_eq!(selected(&fixture), (ids(&[1, 3]), Some(NoteId(3))));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(3), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), None);
}

#[test]
fn pm6_replacing_the_document_during_a_drag_keeps_the_cleared_selection() {
    // Review Focus 1: 差し替えで、押す前の選択を書き戻さない
    let mut fixture = three_notes_fixture("pm6k");
    select_in_order(&mut fixture, &[2]);
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(selected(&fixture), (ids(&[1]), Some(NoteId(1))));

    fixture.replace_by_opening_a_project("cover.wav");

    assert!(!fixture.session().in_transaction());
    assert_eq!(selected(&fixture), (ids(&[]), None), "差し替えで空");
    // 押したまま動かしても、離しても、選択が復活しない
    fixture.move_to(fixture.dragged_to(A_BODY, 2.0 * PX_PER_SEMITONE));
    fixture.release_with(fixture.dragged_to(A_BODY, 2.0 * PX_PER_SEMITONE), NONE);
    fixture.harness.run();
    assert_eq!(selected(&fixture), (ids(&[]), None));
}
