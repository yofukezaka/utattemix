//! メニューバーの画面のテスト (feature doc f023 の `### メニューの中身`・`### ショートカットの表記` の
//! 検証項目 M1〜M4・M9)。 「補正」「再生」「表示」「ヘルプ」の中身の M5〜M8 は、これらのメニューを組み直す Task で足す。
//!
//! 期待値は feature doc の表の literal。 項目の位置は読み上げのノードの領域で、区切り線は描いた水平の線の y で読む。

use egui::ViewportCommand;
use egui::accesskit::Role;

use super::project::{CONFIRM, Op, ScriptFs, accepts_close, make_project};
use super::*;

/// 開いているメニューの項目 1 つ。
struct PopupItem {
    label: String,
    rect: egui::Rect,
    disabled: bool,
}

impl Fixture {
    /// メニューバーのボタンの名前 (左から)。 ツールバーより上にあるボタンだけを数える。
    fn menu_bar_labels(&self) -> Vec<String> {
        let toolbar_top = must(self.app().layout().toolbar, "toolbar").top();
        let mut buttons: Vec<(f32, String)> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                let access = node.accesskit_node();
                access.role() == Role::Button
                    && access.bounding_box().is_some()
                    && node.rect().bottom() <= toolbar_top
            })
            .map(|node| {
                (
                    node.rect().left(),
                    node.accesskit_node().label().unwrap_or_default(),
                )
            })
            .collect();
        buttons.sort_by(|a, b| a.0.total_cmp(&b.0));
        buttons.into_iter().map(|(_, label)| label).collect()
    }

    /// `path` の順にメニューとサブメニューを開く。 先頭はメニューバーのボタン、2 つ目からは開いたメニューの中の項目。
    fn open_menu(&mut self, path: &[&str]) {
        assert!(!path.is_empty(), "開くメニューを 1 つ以上指す");
        self.click_menu(path[0]);
        for label in &path[1..] {
            let item = self.menu_item(label);
            assert!(item.is_some(), "「{label}」の項目が表示されている");
            if let Some(item) = item {
                item.click();
            }
            self.harness.run();
        }
    }

    /// メニュー `menu` を開いて、項目 `item` を選ぶ。
    fn choose_menu_item(&mut self, menu: &str, item: &str) {
        self.click_menu(menu);
        let node = self.menu_item(item);
        assert!(node.is_some(), "「{item}」の項目が表示されている");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 開いているメニューの項目 (上から)。 メニューバーのボタンは含めない。
    fn popup_items(&self) -> Vec<PopupItem> {
        let toolbar_top = must(self.app().layout().toolbar, "toolbar").top();
        let mut items: Vec<PopupItem> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                let access = node.accesskit_node();
                matches!(access.role(), Role::Button | Role::CheckBox)
                    && access.bounding_box().is_some()
                    && in_menu_popup(node)
                    && node.rect().top() >= toolbar_top
            })
            .map(|node| PopupItem {
                label: node.accesskit_node().label().unwrap_or_default(),
                rect: node.rect(),
                disabled: node.accesskit_node().is_disabled(),
            })
            .collect();
        items.sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
        items
    }

    /// 開いているメニューの区切り線を、(線の上の項目, 線の下の項目) の名前で返す (上から)。
    /// 区切り線は、項目と同じ左右の端を持つ水平の線である。 どの項目の間にもない線があれば失敗する。
    fn popup_separators(&self) -> Vec<(String, String)> {
        let items = self.popup_items();
        assert!(!items.is_empty(), "メニューが開いている");
        let (left, right) = (items[0].rect.left(), items[0].rect.right());
        let mut lines: Vec<f32> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, .. }
                    if points[0].y == points[1].y
                        && (points[0].x - left).abs() < 0.5
                        && (points[1].x - right).abs() < 0.5 =>
                {
                    Some(points[0].y)
                }
                _ => None,
            })
            .collect();
        lines.sort_by(f32::total_cmp);
        lines
            .into_iter()
            .map(|y| {
                let pair = items
                    .windows(2)
                    .find(|pair| pair[0].rect.bottom() <= y && y <= pair[1].rect.top());
                assert!(pair.is_some(), "y = {y} の線が 2 つの項目の間にある");
                let pair = pair.unwrap_or(&[]);
                (pair[0].label.clone(), pair[1].label.clone())
            })
            .collect()
    }

    /// 開いているメニューの項目の名前 (上から)。
    fn popup_labels(&self) -> Vec<String> {
        self.popup_items()
            .into_iter()
            .map(|item| item.label)
            .collect()
    }

    /// 開いているメニューの、無効の項目の名前 (上から)。
    fn popup_disabled_labels(&self) -> Vec<String> {
        self.popup_items()
            .into_iter()
            .filter(|item| item.disabled)
            .map(|item| item.label)
            .collect()
    }
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(above, below)| (above.to_string(), below.to_string()))
        .collect()
}

fn strings(expected: &[&str]) -> Vec<String> {
    expected.iter().map(|label| label.to_string()).collect()
}

// ---- M1・M2: メニューの並びと中身 ----

#[test]
fn m1_eight_menus_in_order() {
    let fixture = Fixture::new("m1");
    assert_eq!(
        fixture.menu_bar_labels(),
        [
            "ファイル",
            "編集",
            "トラック",
            "補正",
            "再生",
            "表示",
            "設定",
            "ヘルプ"
        ]
    );
}

#[test]
fn m2_file_menu_items() {
    let mut fixture = Fixture::new("m2-file");
    fixture.open_menu(&["ファイル"]);
    assert_eq!(
        fixture.popup_labels(),
        [
            "新規プロジェクト",
            "開く…",
            "最近使ったプロジェクト",
            "保存",
            "名前を付けて保存…",
            "MIX 音源を書き出す…",
            "終了"
        ]
    );
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[
            ("最近使ったプロジェクト", "保存"),
            ("名前を付けて保存…", "MIX 音源を書き出す…"),
            ("MIX 音源を書き出す…", "終了"),
        ])
    );
    assert_eq!(
        fixture.popup_disabled_labels(),
        ["最近使ったプロジェクト", "MIX 音源を書き出す…"]
    );
    // 無効の親の項目は、押してもサブメニューを開かない (開いていれば、ファイルの 7 項目のほかの項目が出る)
    fixture
        .menu_item("最近使ったプロジェクト")
        .expect("項目が表示されている")
        .click();
    fixture.harness.run();
    let file_items = [
        "新規プロジェクト",
        "開く…",
        "最近使ったプロジェクト",
        "保存",
        "名前を付けて保存…",
        "MIX 音源を書き出す…",
        "終了",
    ];
    assert!(
        fixture
            .popup_labels()
            .iter()
            .all(|label| file_items.contains(&label.as_str())),
        "{:?}",
        fixture.popup_labels()
    );
}

#[test]
fn m2_edit_menu_items() {
    let mut fixture = Fixture::new("m2-edit");
    fixture.open_menu(&["編集"]);
    let labels = [
        "元に戻す",
        "やり直す",
        "すべての音符を選択",
        "音符を分割",
        "音符を結合",
        "音符を無音化",
        "音符を解析値に戻す",
    ];
    assert_eq!(fixture.popup_labels(), labels);
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[
            ("やり直す", "すべての音符を選択"),
            ("音符を無音化", "音符を解析値に戻す"),
        ])
    );
    // 履歴がないときは、7 つとも無効
    assert_eq!(fixture.popup_disabled_labels(), labels);
    fixture.open_menu(&["編集"]);

    // 履歴が 1 つあるときは「元に戻す」だけが有効で、下の 5 つは常に無効
    fixture.load_a();
    fixture.open_menu(&["編集"]);
    assert_eq!(fixture.popup_labels(), labels);
    assert_eq!(fixture.popup_disabled_labels(), labels[1..]);
}

#[test]
fn m2_track_menu_items() {
    let mut fixture = Fixture::new("m2-track");
    fixture.open_menu(&["トラック"]);
    assert_eq!(
        fixture.popup_labels(),
        [
            "歌ってみたボーカルを読み込む…",
            "カラオケ音源を読み込む…",
            "オリジナル音源を読み込む…",
            "オリジナルボーカルを読み込む…",
            "トラックを削除"
        ]
    );
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[
            ("カラオケ音源を読み込む…", "オリジナル音源を読み込む…"),
            ("オリジナルボーカルを読み込む…", "トラックを削除"),
        ])
    );
    // トラックを選んでいないので、削除だけが無効
    assert_eq!(fixture.popup_disabled_labels(), ["トラックを削除"]);
}

#[test]
fn m2_settings_menu_items() {
    let mut fixture = Fixture::new("m2-settings");
    fixture.open_menu(&["設定"]);
    assert_eq!(fixture.popup_labels(), ["オーディオ設定…"]);
    assert_eq!(fixture.popup_separators(), pairs(&[]));
    assert_eq!(fixture.popup_disabled_labels(), strings(&[]));
}

// ---- M3: 「トラック」の読み込みと削除 ----

#[test]
fn m3_track_menu_loads_each_role() {
    let cases = [
        ("歌ってみたボーカルを読み込む…", TrackRole::CoverVocal),
        ("カラオケ音源を読み込む…", TrackRole::Karaoke),
        ("オリジナル音源を読み込む…", TrackRole::OriginalMix),
        ("オリジナルボーカルを読み込む…", TrackRole::OriginalVocal),
    ];
    for (item, role) in cases {
        let mut fixture = Fixture::new("m3-load");
        let path = fixture.tmp.write("sine.wav", &l1_wav());
        fixture.dialog.push(Some(path));
        fixture.choose_menu_item("トラック", item);
        fixture.wait_jobs();
        let tracks = fixture.session().document().tracks().to_vec();
        assert_eq!(tracks.len(), 1, "{item}");
        assert_eq!(tracks[0].role, role, "{item}");
    }
}

#[test]
fn m3_delete_track_enabled_only_with_selection() {
    let mut fixture = Fixture::new("m3-delete");
    // トラックがないとき
    fixture.open_menu(&["トラック"]);
    assert!(fixture.item_disabled("トラックを削除"));
    fixture.open_menu(&["トラック"]);
    // トラックがあり、選んでいないとき
    fixture.load_a();
    assert_eq!(fixture.app().selected_track(), None);
    fixture.open_menu(&["トラック"]);
    assert!(fixture.item_disabled("トラックを削除"));
    fixture.open_menu(&["トラック"]);
    // 選んだとき
    fixture.click_row(0);
    assert!(fixture.app().selected_track().is_some());
    fixture.open_menu(&["トラック"]);
    assert!(!fixture.item_disabled("トラックを削除"));
    fixture
        .menu_item("トラックを削除")
        .expect("項目が表示されている")
        .click();
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.app().selected_track(), None);
}

// ---- M4: 「終了」 ----

#[test]
fn m4_quit_without_changes_closes() {
    let mut fixture = Fixture::new("m4-clean");
    fixture.click_menu("ファイル");
    let commands = fixture.click_button_commands("終了");
    assert!(commands.contains(&ViewportCommand::Close), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM));
}

#[test]
fn m4_quit_with_changes_asks_and_cancel_keeps_running() {
    let mut fixture = Fixture::new("m4-dirty");
    fixture.load_a();
    fixture.click_menu("ファイル");
    let commands = fixture.click_button_commands("終了");
    assert!(!commands.contains(&ViewportCommand::Close), "{commands:?}");
    fixture.harness.run();
    assert!(fixture.has_label(CONFIRM));

    let commands = fixture.click_button_commands("キャンセル");
    assert!(!commands.contains(&ViewportCommand::Close), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM));
    // キャンセルのあとに、終了の要求が残って再び確認や終了にならない
    let commands = fixture.commands_over(3);
    assert!(!commands.contains(&ViewportCommand::Close), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_count(), 1);
}

#[test]
fn m4_quit_with_changes_closes_after_choosing_not_to_save() {
    let mut fixture = Fixture::new("m4-discard");
    fixture.load_a();
    fixture.click_menu("ファイル");
    fixture.click_button_commands("終了");
    fixture.harness.run();
    assert!(fixture.has_label(CONFIRM));
    let commands = fixture.click_button_commands("保存しない");
    assert!(commands.contains(&ViewportCommand::Close), "{commands:?}");
}

/// 「P0」: 一時フォルダの `a.wav` のトラックを持ち、`p0` に保存した直後。 次の `project.json.tmp` の作成で止まる。
fn saving_setup(label: &str) -> (Fixture, Arc<ScriptFs>, Arc<StopHandle>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    fixture.load_a();
    fixture.save_as("p0");
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    (fixture, fs, stop)
}

#[test]
fn m4_quit_while_saving_waits_like_close() {
    let (mut fixture, _fs, stop) = saving_setup("m4-saving");
    fixture.choose_menu_item("ファイル", "保存");
    stop.wait_arrived();
    fixture.click_menu("ファイル");
    let commands = fixture.click_button_commands("終了");
    assert!(!accepts_close(&commands), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM));
    assert!(!fixture.commands_over(2).contains(&ViewportCommand::Close));

    stop.release();
    let commands = fixture.commands_until("保存が終わらない", |f| !f.session().is_saving());
    assert!(commands.contains(&ViewportCommand::Close), "{commands:?}");
    assert!(!fixture.has_label(CONFIRM), "保存した版が現在の版");
}

// ---- M9: 保存・開くジョブの最中の無効 ----

const PROJECT_ITEMS: [&str; 4] = ["新規プロジェクト", "開く…", "保存", "名前を付けて保存…"];

#[test]
fn m9_file_items_disabled_while_saving_or_opening() {
    // どちらでもないとき: 4 つとも有効
    let mut idle = Fixture::new("m9-idle");
    idle.open_menu(&["ファイル"]);
    for item in PROJECT_ITEMS {
        assert!(!idle.item_disabled(item), "「{item}」は有効");
    }

    // 保存の最中: 4 つとも無効。 「終了」は有効
    let (mut saving, _fs, stop) = saving_setup("m9-saving");
    saving.choose_menu_item("ファイル", "保存");
    stop.wait_arrived();
    saving.harness.run();
    saving.open_menu(&["ファイル"]);
    for item in PROJECT_ITEMS {
        assert!(saving.item_disabled(item), "保存の最中は「{item}」が無効");
    }
    assert!(!saving.item_disabled("終了"));
    saving.open_menu(&["ファイル"]);
    stop.release();
    saving.wait_saved();

    // 開くジョブの最中: 「新規プロジェクト」「開く…」が無効で、「保存」「名前を付けて保存…」は有効
    let fs = ScriptFs::new();
    let mut opening = Fixture::with_fs("m9-opening", Arc::clone(&fs));
    let a = opening.load_a();
    opening.save_as("p0");
    let project = make_project(opening.tmp.path(), "s4a", &[&a], &[1.0, 2.0, 3.0]);
    let stop = opening.guard(fs.stop(Op::OpenRead, "a.wav"));
    opening.dialog.push_folder(Some(project));
    opening.choose_menu_item("ファイル", "開く…");
    stop.wait_arrived();
    opening.harness.run();
    opening.open_menu(&["ファイル"]);
    for item in ["新規プロジェクト", "開く…"] {
        assert!(
            opening.item_disabled(item),
            "開くジョブの最中は「{item}」が無効"
        );
    }
    for item in ["保存", "名前を付けて保存…"] {
        assert!(
            !opening.item_disabled(item),
            "開くジョブの最中も「{item}」は有効"
        );
    }
    opening.open_menu(&["ファイル"]);
    stop.release();
    opening.wait_jobs();
}
