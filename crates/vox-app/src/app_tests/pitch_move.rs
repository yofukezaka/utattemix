//! f052 (音高の変更) の画面のテスト。 ここでは、半音スナップの設定と「詳細」の「音符」の欄 (feature doc の
//! `### 半音スナップの設定`、検証項目 PM9) を確かめる。
//!
//! 期待値は feature doc の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (歌ってみたボーカルと音符 A・B)。

use std::path::Path;

use egui::Key;
use egui::accesskit::{Role, Toggled};
use vox_core::{Cents, NoteId, TrackId};

use super::note_selection::{at, ids, note_c, three_notes_fixture};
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
pub(super) struct RecordingStorage {
    pub(super) writes: Vec<(String, String)>,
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
pub(super) fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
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
pub(super) fn contains_ignore_case(bytes: &[u8], needle: &str) -> bool {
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
    fixture.wait_reopen();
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
/// 「音符」の欄に「カーブを描く」(f055) が加わって 28 px 高くなったので、296 から 324 にした。 その下に「自動補正」の欄 (f062。
/// 112 px) が加わったので、436 にした。 「音符」の欄に「発音位置を直す」(f123) が加わって 28 px 高くなったので、464 にした。
/// 「音符」の欄に「拍に合わせる」(f142) が加わって 28 px 高くなったので、492 にした。 「音符」の欄に「合わせる単位」(f179)
/// の行が加わって 26 px 高くなったので、518 にした。 「自動補正」の欄に細かさとタイミングの強さの行 (f141) が加わって
/// 52 px 高くなったので、570 にした。 書体の統一 (f188) に向けて「自動補正」の欄が 5 px 高くなったので、575 にした。 スライダーの行が高くなって (f189)
/// 2 つの欄が合わせて 12 px 高くなったので、587 にした。 ツールバーが 8 px 高くなった (#417) ので、595 にした。 2 つの欄が 209 px と 253 px に、インスペクターの部品が 32 px になった
/// (#417) ので、662 にした。
const LOW_WINDOW_HEIGHT: f32 = 662.0;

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
        self.note_of(id).effective_center().0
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
    pub(super) fn hold(&mut self, mods: Modifiers) {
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
    // 解析のフレームのある場面。 水平の動きは開始位置のドラッグになり、音高は変わらない
    let mut fixture = Fixture::vocal_fixture("pm3d");
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    let to = at(&fixture, A_BODY.0 + 40.0, A_BODY.1);
    fixture.move_to(to);
    assert!(
        fixture.session().in_transaction(),
        "水平の動きもドラッグになる"
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), None, "音高は変わらない");
    // 40 px = 400 ms = 19200 フレーム。 48000 → 67200
    let start = fixture.note_of(1).timing.manual.map(|span| span.start.0);
    assert_eq!(start, Some(67200));
    assert_eq!(fixture.history(), history + 1);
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
fn pm3_a_note_off_the_semitone_grid_snaps_and_stays_snapped_when_returned_to_the_press_point() {
    // docs/thoughts/2026-12-14-f052-drag-return-to-press-point.md の 2 (ユーザー確認済み): base 6030・手動値なしの音符を
    // 「半音に合わせる」ON のまま 4 px 以上ドラッグし、押した位置に戻して離しても、押した時点の値 (6030) には戻らず、
    // 最も近い半音の位置 6000 に吸い付いたまま確定する。 手動値が付き、履歴が 1 段増える
    let mut fixture = Fixture::vocal_fixture("pm3g");
    fixture.install_analysis(vec![note(1, 48000, 48000, 6030.0, 0.5), note_b()], None);
    assert!(fixture.snap_to_semitone(), "半音に合わせるは ON");
    assert_eq!(fixture.manual_of(1), None);
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, 5.0));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)), "途中は仮の版");
    fixture.move_to(press);
    assert_eq!(
        fixture.manual_of(1),
        Some(Cents(6000.0)),
        "押した位置に戻しても吸い付く"
    );
    fixture.release_with(press, NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), Some(Cents(6000.0)));
    assert_eq!(fixture.history(), history + 1, "履歴が 1 段増える");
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
pub(super) fn select_in_order(fixture: &mut Fixture, values: &[u64]) {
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
fn pm6_shift_drag_without_an_anchor_acts_as_no_modifier() {
    // 起点がない (何も選んでいない) とき、Shift のクリックとドラッグは修飾キーなしと同じ。 押した音符だけが選ばれて起点になり、動く
    let mut fixture = three_notes_fixture("pm6l");
    assert_eq!(selected(&fixture), (ids(&[]), None));
    fixture.drag_up(B_BODY, PX_PER_SEMITONE, SHIFT);
    assert_eq!(selected(&fixture), (ids(&[2]), Some(NoteId(2))));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
    assert_eq!(fixture.manual_of(1), None);
    assert_eq!(fixture.manual_of(3), None);
}

#[test]
fn pm6_losing_the_focus_during_a_drag_commits_the_current_value_and_keeps_the_pressed_selection() {
    // `on_cancel` の `Dragging` かつ `Commit`: その時点の値 (6100) で確定し、押した時点の選択 (A だけ。 押す前は B) を保つ。 履歴は 1 段
    let mut fixture = three_notes_fixture("pm6m");
    select_in_order(&mut fixture, &[2]);
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    fixture.harness.event(Event::WindowFocused(false));
    fixture.harness.run();

    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(selected(&fixture), (ids(&[1]), Some(NoteId(1))));
    assert_eq!(fixture.history(), history + 1, "履歴は 1 段");

    // 取り消し後に離しても、動かさず、履歴も増えない
    fixture.release_with(fixture.dragged_to(A_BODY, 2.0 * PX_PER_SEMITONE), NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1);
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

// ---- PM7: 矢印キー ----
//
// 場面は PM3〜PM6 と同じ (A=6000・B=6100・C=6000。 base も同じ)。 基準の音符は、起点が選ばれていれば起点、なければ
// 元音源時刻が最も早い選んだ音符。 キーを押す 1 つの出来事が `SetNoteCenters` 1 回で、履歴を 1 段積む。

const UP: Key = Key::ArrowUp;
const DOWN: Key = Key::ArrowDown;

impl Fixture {
    /// 修飾キー `mods` つきの `key` の押下を 1 フレームに入れて処理させる (`repeat` は繰り返しの押下か)。
    /// そのフレームの処理のあとにも、その押下が入力に残っているか (アプリも部品も消費しなかったか) を返す。
    pub(super) fn press_arrow(&mut self, mods: Modifiers, key: Key, repeat: bool) -> bool {
        self.frame_with(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: mods,
        }]);
        let remains = self.harness.ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(event, Event::Key { key: pressed, pressed: true, .. } if *pressed == key)
            })
        });
        self.harness.run();
        remains
    }
}

/// A (base 6000) の手動値を `manual` にして、A と B を選び、起点を A にした場面。
fn fixture_with_a_at(label: &str, manual: f64) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    let mut a = note_a();
    a.center.manual = Some(Cents(manual));
    fixture.install_analysis(vec![a, note_b(), note_c()], None);
    select_in_order(&mut fixture, &[2, 1]);
    fixture
}

#[test]
fn pm7_arrow_with_snap_moves_to_the_next_semitone() {
    // 基準 (A) が半音の位置の 6000: ↑ で 6100、↓ で 5900。 B は同じ量 (+100、-100) だけ動き、選んでいない C は動かない
    let mut fixture = fixture_with_a_at("pm7a-up", 6000.0);
    let history = fixture.history();
    assert!(!fixture.press_arrow(NONE, UP, false), "キーを消費する");
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
    assert_eq!(fixture.manual_of(3), None);
    assert_eq!(fixture.history(), history + 1);

    let mut fixture = fixture_with_a_at("pm7a-down", 6000.0);
    fixture.press_arrow(NONE, DOWN, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(5900.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6000.0)));

    // 基準が半音の位置の 1 セント上の 6001: ↑ で 6100 (+99)、↓ で 6000 (-1)。 B も同じ量
    let mut fixture = fixture_with_a_at("pm7a-up-1", 6001.0);
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6199.0)));

    let mut fixture = fixture_with_a_at("pm7a-down-1", 6001.0);
    fixture.press_arrow(NONE, DOWN, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6000.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6099.0)));
}

/// A を選び (base `base`、手動値 `manual`)、キーを押した後の A の有効値と履歴の増分を返す。
fn press_on_lone_a(label: &str, base: f64, manual: f64, key: Key) -> (f64, usize) {
    let mut fixture = Fixture::vocal_fixture(label);
    let mut a = note(1, 48000, 48000, base, 0.5);
    a.center.manual = Some(Cents(manual));
    fixture.install_analysis(vec![a, note_b()], None);
    select_in_order(&mut fixture, &[1]);
    let history = fixture.history();
    fixture.press_arrow(NONE, key, false);
    (fixture.effective_of(1), fixture.history() - history)
}

#[test]
fn pm7_arrow_outside_the_range_changes_nothing() {
    // base 6050 の A が base + 1150 (7200) にあるとき、↑ の次の半音 (7300) は base + 1250 で範囲の外。 何も変えず、履歴も積まない
    assert_eq!(press_on_lone_a("pm7b-up", 6050.0, 7200.0, UP), (7200.0, 0));
    // 下の端も同じ。 base 6050 の A が base - 1200 (4850) にあるとき、↓ の次の半音 (4800) は範囲の外
    assert_eq!(
        press_on_lone_a("pm7b-down", 6050.0, 4850.0, DOWN),
        (4850.0, 0)
    );
    // 境界の内側: base 6000 の A が base + 1150 (7150) にあるとき、↑ の 7200 は base + 1200 ちょうどで範囲に入る
    assert_eq!(
        press_on_lone_a("pm7b-edge", 6000.0, 7150.0, UP),
        (7200.0, 1)
    );
    // 範囲の端にいるとき、端の外へは動かない (base 6000 の A が base + 1200 の 7200 にある)
    assert_eq!(press_on_lone_a("pm7b-end", 6000.0, 7200.0, UP), (7200.0, 0));
}

#[test]
fn pm7_arrow_without_snap_moves_100_cents() {
    let mut fixture = fixture_with_a_at("pm7c-up", 6001.0);
    fixture.set_snap(false);
    let history = fixture.history();
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6101.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
    assert_eq!(fixture.history(), history + 1);

    fixture.press_arrow(NONE, DOWN, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6001.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn pm7_alt_arrow_inverts_the_snap() {
    // ON のとき、基準 6001 から Alt+↑ は 100 セント (6101)
    let mut fixture = fixture_with_a_at("pm7d-on", 6001.0);
    fixture.press_arrow(ALT, UP, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6101.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));

    let mut fixture = fixture_with_a_at("pm7d-on-down", 6001.0);
    fixture.press_arrow(ALT, DOWN, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(5901.0)));

    // OFF のとき、6001 から Alt+↑ は次の半音 (6100)
    let mut fixture = fixture_with_a_at("pm7d-off", 6001.0);
    fixture.set_snap(false);
    fixture.press_arrow(ALT, UP, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6199.0)));

    let mut fixture = fixture_with_a_at("pm7d-off-down", 6001.0);
    fixture.set_snap(false);
    fixture.press_arrow(ALT, DOWN, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6000.0)));
}

#[test]
fn pm7_shift_arrow_moves_10_cents_regardless_of_snap() {
    for snap in [true, false] {
        let mut fixture = fixture_with_a_at(&format!("pm7e-{snap}"), 6001.0);
        fixture.set_snap(snap);
        let history = fixture.history();
        fixture.press_arrow(SHIFT, UP, false);
        assert_eq!(fixture.manual_of(1), Some(Cents(6011.0)), "snap = {snap}");
        assert_eq!(fixture.manual_of(2), Some(Cents(6110.0)), "snap = {snap}");
        fixture.press_arrow(SHIFT, DOWN, false);
        fixture.press_arrow(SHIFT, DOWN, false);
        assert_eq!(fixture.manual_of(1), Some(Cents(5991.0)), "snap = {snap}");
        assert_eq!(fixture.history(), history + 3, "snap = {snap}");
    }
}

/// C を base 4800・手動値を上端 (6000) の手前 `short` セントにして、A・B・C を選んだ場面 (起点は C)。
fn fixture_with_c_short_of_the_end(label: &str, short: f64) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    let mut c = note(3, 240_000, 24_000, 4800.0, 1.0);
    c.center.manual = Some(Cents(6000.0 - short));
    fixture.install_analysis(vec![note_a(), note_b(), c], None);
    select_all_three(&mut fixture);
    fixture
}

#[test]
fn pm7_a_100_cent_move_stops_50_cents_short() {
    // 100 セントの動き (スナップ OFF の ↑) で、C が端の手前 50 にあると、全体が 50 動いて止まる
    let mut fixture = fixture_with_c_short_of_the_end("pm7f-50", 50.0);
    fixture.set_snap(false);
    let history = fixture.history();
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(3), Some(Cents(6000.0)));
    assert_eq!(fixture.manual_of(1), Some(Cents(6050.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6150.0)));
    assert_eq!(fixture.history(), history + 1);

    // 境界の外側: 端の手前が 150 なら、100 全部動く
    let mut fixture = fixture_with_c_short_of_the_end("pm7f-150", 150.0);
    fixture.set_snap(false);
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(3), Some(Cents(5950.0)));
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
}

#[test]
fn pm7_a_10_cent_move_stops_5_cents_short() {
    let mut fixture = fixture_with_c_short_of_the_end("pm7g-5", 5.0);
    let history = fixture.history();
    fixture.press_arrow(SHIFT, UP, false);
    assert_eq!(fixture.manual_of(3), Some(Cents(6000.0)));
    assert_eq!(fixture.manual_of(1), Some(Cents(6005.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6105.0)));
    assert_eq!(fixture.history(), history + 1);

    // 境界の外側: 端の手前が 15 なら、10 全部動く
    let mut fixture = fixture_with_c_short_of_the_end("pm7g-15", 15.0);
    fixture.press_arrow(SHIFT, UP, false);
    assert_eq!(fixture.manual_of(3), Some(Cents(5995.0)));
    assert_eq!(fixture.manual_of(1), Some(Cents(6010.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6110.0)));
}

#[test]
fn pm7_a_note_at_the_end_stops_the_whole_selection_without_a_step() {
    // C が端 (上端 6000) にいるとき、100 セントの動きの範囲は 0 で、全体が動かない。 履歴も積まない
    let mut fixture = fixture_with_c_short_of_the_end("pm7h", 0.0);
    fixture.set_snap(false);
    let history = fixture.history();
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.effective_of(1), 6000.0);
    assert_eq!(fixture.effective_of(2), 6100.0);
    assert_eq!(fixture.effective_of(3), 6000.0);
    assert_eq!(fixture.history(), history);
}

#[test]
fn pm7_one_press_pushes_one_step_and_a_repeat_also_moves() {
    let mut fixture = fixture_with_a_at("pm7i", 6000.0);
    let history = fixture.history();
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1, "1 回の押下で 1 段");
    // 押し続けたときの繰り返しの押下も動かし、1 回ごとに 1 段積む
    fixture.press_arrow(NONE, UP, true);
    assert_eq!(fixture.manual_of(1), Some(Cents(6200.0)));
    assert_eq!(fixture.history(), history + 2);
    fixture.press_arrow(NONE, UP, true);
    assert_eq!(fixture.manual_of(1), Some(Cents(6300.0)));
    assert_eq!(fixture.history(), history + 3);

    // 1 回の Undo で、1 回の押下が戻る
    fixture.session_mut().undo();
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), Some(Cents(6200.0)));
}

#[test]
fn pm7_the_reference_is_the_anchor_or_else_the_earliest_selected_note() {
    // B (6100)・C (手動値 6001) を選ぶ。 起点が C: 基準は C で、↑ は 6100 (+99)。 B は 6199
    let setup = |label: &str| {
        let mut fixture = Fixture::vocal_fixture(label);
        let mut c = note_c();
        c.center.manual = Some(Cents(6001.0));
        fixture.install_analysis(vec![note_a(), note_b(), c], None);
        fixture
    };
    let mut fixture = setup("pm7j-anchor");
    select_in_order(&mut fixture, &[2, 3]);
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(3), Some(Cents(6100.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6199.0)));

    // 起点 (A) が選ばれていないとき、基準は選んだ音符のうち元音源時刻が最も早い B (6100)。 ↑ は +100、C は 6101
    let mut fixture = setup("pm7j-earliest");
    select_in_order(&mut fixture, &[2, 3, 1]);
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.toggle(track, NoteId(1)));
    assert_eq!(selected(&fixture), (ids(&[2, 3]), Some(NoteId(1))));
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(2), Some(Cents(6200.0)));
    assert_eq!(fixture.manual_of(3), Some(Cents(6101.0)));
    assert_eq!(fixture.manual_of(1), None);
}

#[test]
fn pm7_nothing_happens_without_a_selection_in_a_text_field_or_with_the_mixer() {
    // 選択がないとき: 何も変わらず、キーも消費しない
    let mut fixture = three_notes_fixture("pm7k-none");
    let history = fixture.history();
    assert!(
        fixture.press_arrow(NONE, UP, false),
        "選択がないのでキーが残る"
    );
    assert_eq!(fixture.manual_of(1), None);
    assert_eq!(fixture.history(), history);

    // 文字の入力欄にフォーカスがあるとき (入力欄が自分のために矢印キーを使う)
    let mut fixture = three_notes_fixture("pm7k-text");
    select_in_order(&mut fixture, &[1]);
    fixture.show_detail();
    fixture.click_row(0);
    fixture.focus_field("名前");
    let history = fixture.history();
    fixture.press_arrow(NONE, UP, false);
    assert_eq!(fixture.manual_of(1), None);
    assert_eq!(fixture.history(), history);

    // 下段がミキサーのとき
    let mut fixture = three_notes_fixture("pm7k-mixer");
    select_in_order(&mut fixture, &[1]);
    fixture.click_button("ミキサー");
    let history = fixture.history();
    assert!(
        fixture.press_arrow(NONE, UP, false),
        "ミキサーではキーが残る"
    );
    assert_eq!(fixture.manual_of(1), None);
    assert_eq!(fixture.history(), history);

    // 表示対象がないとき
    let mut fixture = Fixture::new("pm7k-no-target");
    assert!(fixture.press_arrow(NONE, UP, false));
}

#[test]
fn pm7_alt_shift_arrow_is_not_assigned() {
    let mut fixture = fixture_with_a_at("pm7l", 6000.0);
    let history = fixture.history();
    for key in [UP, DOWN] {
        assert!(
            fixture.press_arrow(ALT_SHIFT, key, false),
            "Alt+Shift+{key:?} は割り当てない。 キーが残る"
        );
    }
    assert_eq!(fixture.manual_of(1), Some(Cents(6000.0)));
    assert_eq!(fixture.history(), history);
}

#[test]
fn pm7_an_arrow_during_a_drag_does_nothing() {
    // Review Focus 3: ドラッグ (トランザクション) の最中の矢印キーは何もしない。 離したあとに、予期しない段が積まれない
    let mut fixture = three_notes_fixture("pm7m");
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));

    fixture.press_arrow(NONE, UP, false);
    assert_eq!(
        fixture.manual_of(1),
        Some(Cents(6100.0)),
        "矢印キーで動かない"
    );
    assert!(fixture.session().in_transaction());

    fixture.release_with(fixture.dragged_to(A_BODY, PX_PER_SEMITONE), NONE);
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1, "履歴はドラッグの 1 段だけ");

    // 押したままのまま別の矢印キーを押して離しても、同じ
    fixture.session_mut().undo();
    fixture.harness.run();
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    fixture.press_arrow(SHIFT, DOWN, false);
    fixture.release_with(fixture.dragged_to(A_BODY, PX_PER_SEMITONE), NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn select_all_menu_and_ctrl_a_read_the_same_version() {
    // 持ち越し (f051): ドラッグの最中も、メニューの有効の判定 (`target_has_notes`) と Ctrl+A の実行が、同じ版
    // (`document()`) を読む。 どちらも音符がある (A・B・C) ので、有効で、Ctrl+A はすべてを選ぶ。
    // 注意: 今は、仮の版と確定版で音符の有無が変わる操作がない (音符の追加・削除はドラッグでできない)。 そのため、
    // このテストは両者が同じ版を読むという契約を固定するだけで、版を取り違えた実装を落とせるわけではない
    let mut fixture = three_notes_fixture("select-all-version");
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(
        fixture.manual_of(1),
        Some(Cents(6100.0)),
        "仮の版は動いている"
    );
    assert!(fixture.app().target_has_notes());
    assert!(!fixture.press_key_in_one_frame(CTRL, Key::A));
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
}

// ---- PM8: 右クリックのメニューと「音高を元に戻す」 ----
//
// 場面は PM3〜PM6 と同じ (A・B・C は識別子 1・2・3)。 右クリックは、押して離す 2 つのフレームで送る。 メニューは egui の
// ポップアップで、開いたフレームは寸法を測る (その次のフレームから項目が読める) ため、読む前に `run` で落ち着かせる。
// 閉じるフレームは、そのフレームの終わりに egui の記憶 (`Popup::is_any_open`) から消え、読み上げの木からは次のフレームで消える。

const RESET_LABEL: &str = "音高を元に戻す";
/// 音符のメニューの項目の名前 (上から。 f053 が「ここで分割」「結合」「無音にする」「無音を解除」を、
/// f055 が「描いたカーブを消す」を、f122 が「後ろのつながった音符も選ぶ」「タイミングを元に戻す」を足した)。
const NOTE_MENU_LABELS: [&str; 8] = [
    "ここで分割",
    "結合",
    "後ろのつながった音符も選ぶ",
    "音高を元に戻す",
    "タイミングを元に戻す",
    "描いたカーブを消す",
    "無音にする",
    "無音を解除",
];
/// 音符のない場所 (x 700 は A・B・C のどれの本体からも離れている)。
const EMPTY_SPOT: (f32, f32) = (700.0, 200.0);

impl Fixture {
    /// `pos` で右ボタンを押す (1 フレーム)。
    fn press_secondary(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
    }

    /// `pos` で右ボタンを離す (1 フレーム)。
    fn release_secondary(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
    }

    /// `pos` を右クリックして (押して離す)、落ち着くまで描く。
    fn right_click(&mut self, pos: Pos2) {
        self.press_secondary(pos);
        self.release_secondary(pos);
        self.harness.run();
    }

    /// egui の記憶の上で、ポップアップ (メニュー) が開いているか。 Esc の規則 (`yields_to_popup`) が読むもの。
    fn popup_is_open(&self) -> bool {
        egui::Popup::is_any_open(&self.harness.ctx)
    }

    /// 修飾キーなしの Esc の押下を 1 フレームだけ処理させる (そのあとは描かない)。
    fn press_escape_once(&mut self) {
        self.frame_with(vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: NONE,
        }]);
    }

    /// A・B・C の 3 つの音符を解析結果に入れる。 `manual` の (識別子, 値) の音符は、手動の中心音高を持つ。 値は base からわずか
    /// (10 セント = 約 2 px) にずらし、本体の位置が A_BODY などの 16 px の高さの中に収まって、同じ位置を押せるようにする。
    fn three_notes_with_manual(label: &str, manual: &[(u64, f64)]) -> Fixture {
        let mut fixture = Fixture::vocal_fixture(label);
        let mut notes = vec![note_a(), note_b(), note_c()];
        for (id, value) in manual {
            for note in notes.iter_mut().filter(|note| note.id == NoteId(*id)) {
                note.center.manual = Some(Cents(*value));
            }
        }
        fixture.install_analysis(notes, None);
        fixture
    }
}

#[test]
fn pm8_right_click_on_an_unselected_note_selects_only_it_and_opens_the_menu() {
    let mut fixture = three_notes_fixture("pm8-unselected");
    select_in_order(&mut fixture, &[1, 3]);
    assert_eq!(selected(&fixture), (ids(&[1, 3]), Some(NoteId(3))));
    let closed = fixture.menu_count();
    assert!(!fixture.popup_is_open());
    let history = fixture.history();

    fixture.right_click(at(&fixture, B_BODY.0, B_BODY.1));

    assert_eq!(
        selected(&fixture),
        (ids(&[2]), Some(NoteId(2))),
        "選択と起点がその音符だけになる"
    );
    assert!(fixture.popup_is_open());
    assert!(fixture.menu_count() > closed, "メニューが開いている");
    assert_eq!(fixture.popup_labels(), NOTE_MENU_LABELS);
    assert_eq!(fixture.history(), history, "選ぶだけで履歴は積まない");
}

#[test]
fn pm8_right_click_on_a_selected_note_keeps_the_selection() {
    let mut fixture = three_notes_fixture("pm8-selected");
    select_in_order(&mut fixture, &[1, 2]);
    assert_eq!(selected(&fixture), (ids(&[1, 2]), Some(NoteId(2))));

    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));

    assert_eq!(
        selected(&fixture),
        (ids(&[1, 2]), Some(NoteId(2))),
        "選択も起点も変わらない"
    );
    assert!(fixture.popup_is_open());
    assert_eq!(fixture.popup_labels(), NOTE_MENU_LABELS);
}

#[test]
fn pm8_reset_is_enabled_only_when_a_selected_note_has_manual() {
    // manual を持つ音符が 0 個 (選んでいない C だけが持つ): 無効
    let mut fixture = Fixture::three_notes_with_manual("pm8-enabled-0", &[(3, 6010.0)]);
    select_in_order(&mut fixture, &[1, 2]);
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));
    assert_eq!(fixture.popup_labels(), NOTE_MENU_LABELS);
    assert!(fixture.item_disabled(RESET_LABEL), "0 個のとき無効");

    // 1 個 (選んだ B だけが持つ): 有効
    let mut fixture = Fixture::three_notes_with_manual("pm8-enabled-1", &[(2, 6110.0)]);
    select_in_order(&mut fixture, &[1, 2]);
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));
    assert_eq!(fixture.popup_labels(), NOTE_MENU_LABELS);
    assert!(!fixture.item_disabled(RESET_LABEL), "1 個のとき有効");

    // 右クリックで選び直した結果で決まる: manual を持つ B を、持たない A を選んだ状態から右クリックすると有効になる
    let mut fixture = Fixture::three_notes_with_manual("pm8-enabled-reselect", &[(2, 6110.0)]);
    select_in_order(&mut fixture, &[1]);
    fixture.right_click(at(&fixture, B_BODY.0, B_BODY.1));
    assert_eq!(selected(&fixture).0, ids(&[2]));
    assert!(!fixture.item_disabled(RESET_LABEL));
}

#[test]
fn pm8_reset_clears_every_selected_manual_and_pushes_one_step() {
    let mut fixture =
        Fixture::three_notes_with_manual("pm8-reset", &[(1, 6010.0), (2, 6110.0), (3, 5990.0)]);
    select_in_order(&mut fixture, &[1, 2]);
    let history = fixture.history();
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));

    let item = fixture.menu_item(RESET_LABEL);
    assert!(item.is_some(), "項目がある");
    if let Some(item) = item {
        item.click();
    }
    fixture.harness.run();

    assert_eq!(fixture.manual_of(1), None, "選んだ A の manual が消える");
    assert_eq!(fixture.manual_of(2), None, "選んだ B の manual が消える");
    assert_eq!(
        fixture.manual_of(3),
        Some(Cents(5990.0)),
        "選んでいない C は変わらない"
    );
    assert_eq!(fixture.effective_of(1), 6000.0);
    assert_eq!(fixture.effective_of(2), 6100.0);
    assert_eq!(fixture.history(), history + 1, "履歴は 1 段");
    assert!(!fixture.popup_is_open(), "押したらメニューが閉じる");
    assert_eq!(selected(&fixture).0, ids(&[1, 2]), "選択は変わらない");

    // 1 回の Undo で 2 つとも戻る
    fixture.session_mut().undo();
    fixture.harness.run();
    assert_eq!(fixture.manual_of(1), Some(Cents(6010.0)));
    assert_eq!(fixture.manual_of(2), Some(Cents(6110.0)));
}

#[test]
fn pm8_a_disabled_reset_changes_nothing() {
    let mut fixture = three_notes_fixture("pm8-disabled-click");
    select_in_order(&mut fixture, &[1]);
    let history = fixture.history();
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));
    assert!(fixture.item_disabled(RESET_LABEL));
    let item = fixture.menu_item(RESET_LABEL);
    if let Some(item) = item {
        item.click();
    }
    fixture.harness.run();
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.manual_of(1), None);
}

#[test]
fn pm8_right_click_on_empty_space_opens_nothing() {
    let mut fixture = three_notes_fixture("pm8-empty");
    select_in_order(&mut fixture, &[1, 2]);
    let closed = fixture.menu_count();

    fixture.right_click(at(&fixture, EMPTY_SPOT.0, EMPTY_SPOT.1));

    assert!(!fixture.popup_is_open());
    assert_eq!(fixture.menu_count(), closed, "メニューは開かない");
    assert_eq!(
        selected(&fixture),
        (ids(&[1, 2]), Some(NoteId(2))),
        "選択は変わらない"
    );

    // 選択が空のときも、空いた場所の右クリックは何も開かない
    let mut fixture = three_notes_fixture("pm8-empty-none");
    fixture.right_click(at(&fixture, EMPTY_SPOT.0, EMPTY_SPOT.1));
    assert!(!fixture.popup_is_open());
    assert_eq!(selected(&fixture), (ids(&[]), None));
}

#[test]
fn pm8_right_clicking_another_note_while_the_menu_is_open_moves_the_menu() {
    let mut fixture = three_notes_fixture("pm8-reopen");
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));
    assert_eq!(selected(&fixture).0, ids(&[1]));
    assert_eq!(fixture.popup_labels(), NOTE_MENU_LABELS);

    // 開いたまま別の音符を右クリックすると、その音符だけを選んで、メニューは開いたままになる (離したときに閉じない)
    fixture.right_click(at(&fixture, C_BODY.0, C_BODY.1));
    assert_eq!(selected(&fixture), (ids(&[3]), Some(NoteId(3))));
    assert!(fixture.popup_is_open());
    assert_eq!(fixture.popup_labels(), NOTE_MENU_LABELS);
}

#[test]
fn pm8_a_right_press_during_a_drag_changes_nothing() {
    // ドラッグ (トランザクション) の最中の右ボタンは、選択を変えず、メニューも開かない
    let mut fixture = three_notes_fixture("pm8-drag");
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert!(fixture.session().in_transaction());

    fixture.press_secondary(at(&fixture, B_BODY.0, B_BODY.1));
    assert_eq!(selected(&fixture).0, ids(&[1]), "選択は A のまま");
    assert!(!fixture.popup_is_open());
}

#[test]
fn pm8_a_press_that_could_not_begin_a_drag_does_not_block_the_next_right_click() {
    // 音符を押したあと、4 px 動かす前に Esc で選択を解除すると、ドラッグを始められない (動かす音符がない)。
    // そのまま動かして離しても、操作は終わっている。 次の右クリックでメニューが開く
    let mut fixture = three_notes_fixture("pm8-no-begin");
    let history = fixture.history();
    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    assert_eq!(selected(&fixture).0, ids(&[1]), "押した時点で A を選ぶ");
    fixture.press_escape_once();
    assert_eq!(selected(&fixture), (ids(&[]), None), "Esc で選択が空になる");
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert!(
        !fixture.session().in_transaction(),
        "動かす音符がないのでドラッグにならない"
    );
    fixture.release_with(fixture.dragged_to(A_BODY, PX_PER_SEMITONE), NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history);

    fixture.right_click(at(&fixture, B_BODY.0, B_BODY.1));

    assert_eq!(selected(&fixture), (ids(&[2]), Some(NoteId(2))));
    assert!(fixture.popup_is_open(), "メニューが開く");
    assert_eq!(fixture.popup_labels(), NOTE_MENU_LABELS);
}

#[test]
fn pm8_a_band_drag_closes_the_open_menu() {
    // 空いた場所から範囲選択をドラッグしている最中は、開いているメニューを閉じる (トランザクションは使わない)
    let mut fixture = three_notes_fixture("pm8-band-menu");
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));
    assert!(fixture.popup_is_open(), "メニューが開いている");

    let press = at(&fixture, EMPTY_SPOT.0, EMPTY_SPOT.1);
    fixture.press_with(press, NONE);
    fixture.move_to(at(&fixture, EMPTY_SPOT.0 + 30.0, EMPTY_SPOT.1 + 30.0));
    fixture.harness.run();
    assert!(
        !fixture.session().in_transaction(),
        "範囲選択はトランザクションを使わない"
    );
    assert!(!fixture.popup_is_open(), "範囲選択の最中はメニューが閉じる");

    fixture.release_with(at(&fixture, EMPTY_SPOT.0 + 30.0, EMPTY_SPOT.1 + 30.0), NONE);
    fixture.harness.run();
}

#[test]
fn pm8_a_transaction_without_the_note_select_tool_closes_the_open_menu() {
    // `note_select` を使わずにトランザクションを始める操作 (タイムラインでトラックの開始位置をドラッグする) の最中も、
    // 開いているメニューを閉じる
    let mut fixture = three_notes_fixture("pm8-lane-menu");
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));
    assert!(fixture.popup_is_open(), "メニューが開いている");

    let press = fixture.lane_pos(100.0, 0);
    fixture.harness.hover_at(press);
    fixture.harness.drag_at(press);
    fixture.harness.run();
    let moved = fixture.lane_pos(150.0, 0);
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "レーンのドラッグの最中");
    assert!(
        !fixture.popup_is_open(),
        "トランザクションの最中はメニューが閉じる"
    );

    fixture.harness.drop_at(moved);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
}

#[test]
fn pm8_a_drag_closes_the_open_menu_and_pushes_only_the_drag_step() {
    // メニューを開いたまま音符をドラッグすると、トランザクションの最中はメニューを閉じる
    // (キーボードで項目を実行すると、`Session::apply` に溜まって、離したあとに余計な段が積まれる)
    let mut fixture = Fixture::three_notes_with_manual("pm8-drag-menu", &[(2, 6110.0)]);
    let closed = fixture.menu_count();
    fixture.right_click(at(&fixture, B_BODY.0, B_BODY.1));
    assert!(fixture.popup_is_open(), "メニューが開いている");
    let history = fixture.history();

    let press = at(&fixture, A_BODY.0, A_BODY.1);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.dragged_to(A_BODY, PX_PER_SEMITONE));
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    fixture.harness.run();
    assert!(
        !fixture.popup_is_open(),
        "ドラッグの最中はメニューが閉じている"
    );
    assert_eq!(fixture.menu_count(), closed, "メニューが画面から消えた");

    fixture.release_with(fixture.dragged_to(A_BODY, PX_PER_SEMITONE), NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history + 1, "履歴はドラッグの 1 段だけ");
    assert_eq!(
        fixture.manual_of(2),
        Some(Cents(6110.0)),
        "B の手動値は消えない"
    );
}

#[test]
fn pm8_escape_closes_the_menu_and_keeps_the_selection() {
    // 持ち越し (f051 の規則: ポップアップが開いている間の Esc は、ポップアップに譲る)
    let mut fixture = three_notes_fixture("pm8-esc");
    select_in_order(&mut fixture, &[1, 2]);
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1));
    assert!(fixture.popup_is_open(), "メニューが開いている");
    let open = fixture.menu_count();

    // Esc を押したフレーム: メニューが閉じ、音符の選択は変わらない
    fixture.press_escape_once();
    assert!(!fixture.popup_is_open(), "このフレームでメニューが閉じる");
    assert_eq!(
        selected(&fixture),
        (ids(&[1, 2]), Some(NoteId(2))),
        "選択と起点を変えない"
    );
    fixture.harness.run();
    assert!(fixture.menu_count() < open, "メニューが画面から消えた");
    assert_eq!(selected(&fixture), (ids(&[1, 2]), Some(NoteId(2))));

    // 閉じたあとの Esc は、選択を解除する
    fixture.press_escape_once();
    assert_eq!(selected(&fixture), (ids(&[]), None));
}

#[test]
fn e3_dragging_a_held_note_starts_from_its_analyzed_pitch() {
    // 音符 A (base 6000) を、auto 5900 の印のある音符にする。 本体は base の位置 (A_BODY) にあり、半音 1 つ上へ動かすと 6100
    let mut held = note_a();
    held.muted = true;
    held.center.auto = Some(Cents(5900.0));
    held.pitch_correction_held = true;
    let mut fixture = Fixture::vocal_fixture("e3");
    fixture.install_analysis(vec![held, note_b(), note_c()], None);

    fixture.drag_up(A_BODY, PX_PER_SEMITONE, NONE);

    assert_eq!(fixture.manual_of(1), Some(Cents(6100.0)));
}

/// 音符 A (base 6000) を、auto 5900 の印のある音符 (無音) にした場面。 手で直す前の有効な中心音高は base の 6000。
fn fixture_with_held_a(label: &str) -> Fixture {
    let mut held = note_a();
    held.muted = true;
    held.center.auto = Some(Cents(5900.0));
    held.pitch_correction_held = true;
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(vec![held, note_b(), note_c()], None);
    fixture
}

#[test]
fn h2_dragging_a_held_note_drops_the_hold_and_reset_goes_to_auto() {
    let mut fixture = fixture_with_held_a("h2-drag");
    let history = fixture.history();

    fixture.drag_up(A_BODY, PX_PER_SEMITONE, NONE);

    let dragged = fixture.note_of(1);
    assert!(!dragged.pitch_correction_held, "ドラッグで印が外れる");
    assert_eq!(dragged.center.manual, Some(Cents(6100.0)));
    assert_eq!(dragged.effective_center(), Cents(6100.0));
    assert_eq!(fixture.history(), history + 1, "履歴は 1 段");

    // 「音高を元に戻す」で補正後の高さ (auto) になる
    select_in_order(&mut fixture, &[1]);
    fixture.right_click(at(&fixture, A_BODY.0, A_BODY.1 - PX_PER_SEMITONE));
    let item = fixture.menu_item(RESET_LABEL);
    assert!(item.is_some(), "項目がある");
    if let Some(item) = item {
        item.click();
    }
    fixture.harness.run();
    let reset = fixture.note_of(1);
    assert!(!reset.pitch_correction_held);
    assert_eq!(reset.effective_center(), Cents(5900.0));

    // 戻すと印と高さが戻る (リセットとドラッグの 2 段)
    fixture.session_mut().undo();
    fixture.session_mut().undo();
    fixture.harness.run();
    let undone = fixture.note_of(1);
    assert!(undone.pitch_correction_held, "Undo で印が戻る");
    assert_eq!(undone.center.manual, None);
    assert_eq!(undone.effective_center(), Cents(6000.0));
}

#[test]
fn h2_an_arrow_key_on_a_held_note_drops_the_hold() {
    let mut fixture = fixture_with_held_a("h2-key");
    select_in_order(&mut fixture, &[1]);
    let history = fixture.history();

    assert!(!fixture.press_arrow(NONE, UP, false), "キーを消費する");

    let moved = fixture.note_of(1);
    assert!(!moved.pitch_correction_held, "キー操作で印が外れる");
    assert_eq!(moved.effective_center(), Cents(6100.0));
    assert_eq!(fixture.history(), history + 1, "履歴は 1 段");

    fixture.session_mut().undo();
    fixture.harness.run();
    let undone = fixture.note_of(1);
    assert!(undone.pitch_correction_held, "Undo で印が戻る");
    assert_eq!(undone.effective_center(), Cents(6000.0));
}

// ---- f095 S9: フレーズを共有しても表示が変わらない ----

/// 表示に出ている四角の一覧 (位置と大きさは `f32` のビット、塗りの色)。 音符の四角も選択の枠も含む。
fn drawn_rect_bits(fixture: &Fixture) -> RectBits {
    fixture
        .rect_shapes()
        .into_iter()
        .map(|shape| {
            let rect = shape.rect;
            (
                [
                    rect.min.x.to_bits(),
                    rect.min.y.to_bits(),
                    rect.max.x.to_bits(),
                    rect.max.y.to_bits(),
                ],
                shape.fill.to_array(),
            )
        })
        .collect()
}

/// 先頭のトラックの `index` 番目のフレーズ (確定した版)。
fn committed_phrase(fixture: &Fixture, index: usize) -> std::sync::Arc<vox_core::Phrase> {
    let track = &fixture.session().committed_document().tracks()[0];
    let analysis = track.analysis.as_ref().expect("解析結果がある");
    std::sync::Arc::clone(&analysis.phrases[index])
}

type RectBits = Vec<([u32; 4], [u8; 4])>;

thread_local! {
    /// 直前の比べた時点の四角 (操作で表示が実際に変わったことを前提として確かめる)。
    static LAST_RECTS: std::cell::RefCell<Option<RectBits>> = const { std::cell::RefCell::new(None) };
}

/// まとめる場面とまとめない場面で、同じ操作の後の四角・選択・起点が同じであることを確かめる。 `step` は操作の名前。
#[track_caller]
fn assert_same_view(shared: &Fixture, unshared: &Fixture, step: &str) {
    let shared_rects = drawn_rect_bits(shared);
    assert!(
        !shared_rects.is_empty(),
        "{step}: 四角が描かれている (前提)"
    );
    LAST_RECTS.with(|last| {
        let mut last = last.borrow_mut();
        assert!(
            last.as_ref().is_none_or(|last| *last != shared_rects),
            "{step}: 前の操作から四角が変わっている (前提)"
        );
        *last = Some(shared_rects.clone());
    });
    assert!(
        shared_rects == drawn_rect_bits(unshared),
        "{step}: 音符の四角"
    );
    assert_eq!(
        shared.selected_note_ids(),
        unshared.selected_note_ids(),
        "{step}: 選択"
    );
    assert_eq!(shared.anchor(), unshared.anchor(), "{step}: 起点");
}

/// 補正 → 取り消し → 音符のドラッグ (確定) → Undo → Redo の各段の後に、まとめる場面とまとめない場面の四角・選択が同じ。
/// ドラッグで履歴にすでにある値に戻して確定すると、まとめる場面では確定でフレーズが履歴の `Arc` に置き換わる。
/// その確定の後と、次の操作の後も比べ、置き換わっても選択が外れないことを確かめる。
#[test]
fn s9_note_rects_match_with_and_without_phrase_sharing() {
    let mut off_center_b = note_b();
    off_center_b.center.base = Cents(6130.0);
    let notes = vec![note_a(), off_center_b, note_c()];
    let mut shared = Fixture::vocal_fixture("s9-on");
    shared.install_analysis(notes.clone(), None);
    let mut unshared = Fixture::vocal_fixture("s9-off");
    unshared.install_analysis(notes, None);
    unshared.session_mut().set_phrase_sharing_for_test(false);
    assert_same_view(&shared, &unshared, "初期");

    // 補正 → 取り消し (音符 B は 6130 から 6100 に動き、取り消しで戻る)
    for command in [
        vox_core::Command::ApplyPitchCorrection {
            amount: 1.0,
            timings: Vec::new(),
        },
        vox_core::Command::ClearPitchCorrection,
    ] {
        for fixture in [&mut shared, &mut unshared] {
            assert!(fixture.session_mut().apply(command.clone()));
            fixture.harness.run();
        }
        assert_same_view(&shared, &unshared, &format!("{command:?}"));
    }

    // 音符 A のドラッグ (確定): 6000 → 6100 (履歴に残す版) → 5900 → 6100 (履歴の版に戻す)
    let mut earlier_shared = None;
    let mut earlier_unshared = None;
    for (step, up_px) in [("上へ", 19.0), ("下へ", -38.0), ("戻す", 38.0)] {
        // A の本体の中心。 6000 → y 41.5、6100 → y 22.5、5900 → y 60.5
        let body_y = match step {
            "上へ" => 41.5,
            "下へ" => 22.5,
            _ => 60.5,
        };
        for fixture in [&mut shared, &mut unshared] {
            fixture.drag_up((150.0, body_y), up_px, NONE);
        }
        assert_same_view(&shared, &unshared, step);
        for fixture in [&shared, &unshared] {
            assert_eq!(fixture.selected_note_ids(), ids(&[1]), "{step}: 選択");
            assert_eq!(fixture.anchor(), Some(NoteId(1)), "{step}: 起点");
        }
        if step == "上へ" {
            earlier_shared = Some(committed_phrase(&shared, 0));
            earlier_unshared = Some(committed_phrase(&unshared, 0));
        }
    }
    // 確定の次の操作 (別の音符 B のドラッグ)、Undo、Redo
    for fixture in [&mut shared, &mut unshared] {
        fixture.drag_up(B_BODY, PX_PER_SEMITONE, NONE);
    }
    assert_same_view(&shared, &unshared, "確定の次の操作");
    for fixture in [&shared, &unshared] {
        assert_eq!(fixture.selected_note_ids(), ids(&[2]), "次の操作の選択");
    }
    for undo in [true, true, false] {
        for fixture in [&mut shared, &mut unshared] {
            assert!(if undo {
                fixture.session_mut().undo()
            } else {
                fixture.session_mut().redo()
            });
            fixture.harness.run();
        }
        assert_same_view(&shared, &unshared, if undo { "Undo" } else { "Redo" });
    }

    // 前提: 戻した確定で、まとめる場面だけが、以前の版のフレーズの `Arc` に置き換わっている
    assert!(
        std::sync::Arc::ptr_eq(
            &committed_phrase(&shared, 0),
            earlier_shared.as_ref().unwrap()
        ),
        "まとめる場面は、履歴にある中身に戻した確定で履歴の Arc を持つ"
    );
    assert!(
        !std::sync::Arc::ptr_eq(
            &committed_phrase(&unshared, 0),
            earlier_unshared.as_ref().unwrap()
        ),
        "まとめない場面は、別の Arc のまま"
    );
}
