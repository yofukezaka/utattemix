//! 「比較して聴く」の部品の画面のテスト (feature doc f078 の検証項目 U1〜U3)。
//!
//! 期待値は feature doc の literal。 ツールバーの一覧・チェックと「再生」メニューの項目は、同じ設定を読み書きする。

use egui::accesskit::{Role, Toggled};
use vox_core::CompareTarget;

use super::project::make_project;
use super::*;

/// ツールバーの比較対象の一覧の名前 (読み上げの名前)。
const TARGET: &str = "比較対象";

impl Fixture {
    /// ツールバーの比較対象の選択を開いて、項目 `name` を押す。
    fn pick_toolbar_target(&mut self, name: &str) {
        let combo = self.harness.root().children_recursive().find(|node| {
            let access = node.accesskit_node();
            access.role() == Role::ComboBox && access.label().as_deref() == Some(TARGET)
        });
        assert!(combo.is_some(), "比較対象の選択がある");
        if let Some(combo) = combo {
            combo.click();
        }
        self.harness.run_steps(3);
        let item = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name));
        assert!(item.is_some(), "一覧に「{name}」がある");
        if let Some(item) = item {
            item.click();
        }
        self.harness.run_steps(3);
    }

    /// ツールバーの比較対象の選択の、選んでいる文言。
    fn toolbar_target_text(&self) -> Option<String> {
        self.harness
            .root()
            .children_recursive()
            .map(|node| node.accesskit_node())
            .find(|access| {
                access.role() == Role::ComboBox && access.label().as_deref() == Some(TARGET)
            })
            .and_then(|access| access.value())
    }

    /// ツールバーの「左右で比較」のチェックの状態。
    fn toolbar_split(&self) -> Option<Toggled> {
        self.part(Role::CheckBox, "左右で比較")
            .accesskit_node()
            .toggled()
    }

    /// 「再生」メニューを開き、「比較して聴く」のサブメニューを開いて、(項目, 選んでいるか, 無効か) を上から返す。
    /// 開いたままにする。
    fn menu_targets(&mut self) -> Vec<(String, Option<Toggled>, bool)> {
        self.open_menu(&["再生", "比較して聴く"]);
        ["比較なし", "補正前", "オリジナル"]
            .into_iter()
            .map(|name| {
                let node = self.menu_radio(name);
                assert!(node.is_some(), "「比較して聴く」に「{name}」の項目がある");
                let access = node.map(|node| node.accesskit_node());
                (
                    name.to_string(),
                    access.as_ref().and_then(|access| access.toggled()),
                    access.is_some_and(|access| access.is_disabled()),
                )
            })
            .collect()
    }

    /// 開いている「再生」メニューの「比較して聴く」の項目 `name` を押す。
    fn pick_menu_target(&mut self, name: &str) {
        self.open_menu(&["再生", "比較して聴く"]);
        let node = self.menu_radio(name);
        assert!(node.is_some(), "「比較して聴く」に「{name}」の項目がある");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run_steps(3);
    }

    /// 開いているメニューを閉じる。
    fn dismiss_menus(&mut self) {
        self.harness.key_press(egui::Key::Escape);
        self.harness.run_steps(3);
    }
}

#[test]
fn u1_the_toolbar_list_and_the_menu_share_the_target() {
    let mut fixture = Fixture::new("cmp-u1a");
    fixture.harness.run_steps(3);
    assert_eq!(fixture.session().compare_target(), CompareTarget::None);

    // ツールバーで「補正前」を選ぶと、メニューの「補正前」に印が付く
    fixture.pick_toolbar_target("補正前");
    assert_eq!(
        fixture.session().compare_target(),
        CompareTarget::Uncorrected
    );
    assert_eq!(fixture.toolbar_target_text().as_deref(), Some("補正前"));
    assert_eq!(
        fixture.menu_targets(),
        [
            ("比較なし".to_string(), Some(Toggled::False), false),
            ("補正前".to_string(), Some(Toggled::True), false),
            ("オリジナル".to_string(), Some(Toggled::False), true),
        ]
    );
    fixture.dismiss_menus();

    // メニューで「比較なし」を選ぶと、ツールバーの表示が「比較なし」
    fixture.pick_menu_target("比較なし");
    assert_eq!(fixture.session().compare_target(), CompareTarget::None);
    fixture.dismiss_menus();
    assert_eq!(fixture.toolbar_target_text().as_deref(), Some("比較なし"));

    // メニューで「補正前」を選ぶと、ツールバーの表示が「補正前」
    fixture.pick_menu_target("補正前");
    assert_eq!(
        fixture.session().compare_target(),
        CompareTarget::Uncorrected
    );
    fixture.dismiss_menus();
    assert_eq!(fixture.toolbar_target_text().as_deref(), Some("補正前"));
}

#[test]
fn u1_the_split_check_is_shared_between_the_toolbar_and_the_menu() {
    let mut fixture = Fixture::new("cmp-u1b");
    fixture.harness.run_steps(3);
    // 比較なしのときも、オンにできる
    assert_eq!(fixture.session().compare_target(), CompareTarget::None);
    assert_eq!(fixture.toolbar_split(), Some(Toggled::False));
    fixture.part(Role::CheckBox, "左右で比較").click();
    fixture.harness.run_steps(3);
    assert!(fixture.session().split_compare());
    assert_eq!(fixture.toolbar_split(), Some(Toggled::True));
    assert_eq!(fixture.session().compare_target(), CompareTarget::None);

    // ツールバー → メニュー
    fixture.open_menu(&["再生"]);
    assert_eq!(fixture.menu_checked("左右で比較"), Some(Toggled::True));
    fixture.open_menu(&["再生"]);

    // メニュー → ツールバー
    fixture.choose_menu_check("再生", "左右で比較");
    assert!(!fixture.session().split_compare());
    assert_eq!(fixture.toolbar_split(), Some(Toggled::False));
    fixture.choose_menu_check("再生", "左右で比較");
    assert!(fixture.session().split_compare());
    assert_eq!(fixture.toolbar_split(), Some(Toggled::True));
}

#[test]
fn u1_the_parts_are_enabled_without_a_cover_vocal_track() {
    let mut fixture = Fixture::new("cmp-u1c");
    fixture.harness.run_steps(3);
    assert_eq!(fixture.track_count(), 0);
    fixture.pick_toolbar_target("補正前");
    assert_eq!(
        fixture.session().compare_target(),
        CompareTarget::Uncorrected
    );
    assert!(
        !fixture
            .part(Role::CheckBox, "左右で比較")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn u3_original_cannot_be_chosen_even_with_an_original_track() {
    let mut fixture = Fixture::new("cmp-u3");
    let path = fixture
        .tmp
        .write("original.wav", &wav_pcm16(1, 8000, &vec![1000i16; 8000]));
    fixture.start_load("オリジナル音源", &path);
    fixture.wait_jobs_and_reopen();
    fixture.harness.run_steps(3);
    assert_eq!(fixture.track_count(), 1);

    // ツールバーの一覧: 押しても値が変わらない
    fixture.pick_toolbar_target("オリジナル");
    assert_eq!(fixture.session().compare_target(), CompareTarget::None);
    assert_eq!(fixture.toolbar_target_text().as_deref(), Some("比較なし"));
    fixture.dismiss_menus();

    // 「再生」メニュー: 無効で、押しても値が変わらない
    let targets = fixture.menu_targets();
    assert_eq!(
        targets[2],
        ("オリジナル".to_string(), Some(Toggled::False), true)
    );
    fixture.dismiss_menus();
    fixture.pick_menu_target("オリジナル");
    assert_eq!(fixture.session().compare_target(), CompareTarget::None);
}

#[test]
fn u2_changing_the_settings_changes_nothing_else() {
    let mut fixture = Fixture::new("cmp-u2a");
    let source = fixture.write_a();
    fixture.load(&source);
    let history = fixture.history();
    let dirty = fixture.session().is_dirty();
    let document = fixture.session().document().clone();

    fixture.pick_toolbar_target("補正前");
    fixture.part(Role::CheckBox, "左右で比較").click();
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.session().compare_target(),
        CompareTarget::Uncorrected
    );
    assert!(fixture.session().split_compare());

    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.session().is_dirty(), dirty);
    assert_eq!(fixture.session().document(), &document);

    // 保存したプロジェクトのファイルに、比較の設定が出ない
    let project = fixture.save_as("compare");
    let mut found = Vec::new();
    collect_texts(&project, &mut found);
    assert!(!found.is_empty(), "プロジェクトのファイルを読めた");
    for (path, text) in &found {
        let lower = text.to_lowercase();
        for word in ["compare", "split", "uncorrected", "比較"] {
            assert!(!lower.contains(word), "{path:?} に「{word}」が出る");
        }
    }
}

/// `dir` の下の、テキストとして読めるファイルの (パス, 中身)。
fn collect_texts(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
    let entries = std::fs::read_dir(dir);
    assert!(entries.is_ok(), "{dir:?} を読める");
    for entry in entries.into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_texts(&path, found);
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            found.push((path, text));
        }
    }
}

#[test]
fn u2_a_new_project_and_an_opened_project_keep_the_settings() {
    let mut fixture = Fixture::new("cmp-u2b");
    assert_eq!(fixture.session().compare_target(), CompareTarget::None);
    assert!(!fixture.session().split_compare());
    fixture.pick_toolbar_target("補正前");
    fixture.part(Role::CheckBox, "左右で比較").click();
    fixture.harness.run_steps(3);

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(
        fixture.session().compare_target(),
        CompareTarget::Uncorrected
    );
    assert!(fixture.session().split_compare());

    let a = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "opened", &[&a], &[]);
    fixture.open_dir(&dir);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(
        fixture.session().compare_target(),
        CompareTarget::Uncorrected
    );
    assert!(fixture.session().split_compare());
    assert_eq!(fixture.toolbar_target_text().as_deref(), Some("補正前"));
    assert_eq!(fixture.toolbar_split(), Some(Toggled::True));
}
