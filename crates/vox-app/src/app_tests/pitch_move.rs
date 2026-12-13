//! f052 (音高の変更) の画面のテスト。 ここでは、半音スナップの設定と「詳細」の「音符」の欄 (feature doc の
//! `### 半音スナップの設定`、検証項目 PM9) を確かめる。
//!
//! 期待値は feature doc の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (歌ってみたボーカルと音符 A・B)。

use std::path::Path;

use egui::accesskit::{Role, Toggled};
use vox_core::TrackId;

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
