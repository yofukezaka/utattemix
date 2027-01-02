//! メニューバーの画面のテスト (feature doc f023 の `### メニューの中身`・`### ショートカットの表記` の
//! 検証項目 M1〜M9)。
//!
//! 期待値は feature doc の表の literal。 項目の位置は読み上げのノードの領域で、区切り線は描いた水平の線の y で読む。

// 番号付きの信号の値 (例: 0.0156402587890625) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use egui::ViewportCommand;
use egui::accesskit::{Role, Toggled};
use vox_core::test_doubles::project_fs::{Op, ScriptFs};

use super::audio::{read_left, speakers};
use super::project::{CONFIRM, accepts_close, make_project};
use super::vocal_editor::note_a;
use super::*;
use crate::lower_pane::LowerTab;
use crate::side_pane::SidePaneMode;

/// 開いているメニューの項目 1 つ。
pub(super) struct PopupItem {
    pub(super) label: String,
    pub(super) rect: egui::Rect,
    pub(super) disabled: bool,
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
    #[track_caller]
    pub(super) fn open_menu(&mut self, path: &[&str]) {
        assert!(!path.is_empty(), "開くメニューを 1 つ以上指す");
        self.click_menu(path[0]);
        for label in &path[1..] {
            self.press_open_menu_item(label);
        }
    }

    /// メニュー `menu` を開いて、項目 `item` を選ぶ。
    #[track_caller]
    pub(super) fn choose_menu_item(&mut self, menu: &str, item: &str) {
        self.click_menu(menu);
        self.press_open_menu_item(item);
    }

    /// 開いているメニューの、チェック付きの項目のノード。
    pub(super) fn menu_check<'a>(&'a self, item: &'a str) -> Option<egui_kittest::Node<'a>> {
        self.harness
            .query_all_by_role_and_label(Role::CheckBox, item)
            .find(in_menu_popup)
    }

    /// 開いているメニューのチェック付きの項目のチェックの状態。 項目がなければ失敗する。
    #[track_caller]
    pub(super) fn menu_checked(&self, item: &str) -> Option<Toggled> {
        let node = self.menu_check(item);
        assert!(node.is_some(), "「{item}」のチェック付きの項目がある");
        node.and_then(|node| node.accesskit_node().toggled())
    }

    /// 開いているメニュー (サブメニューを含む) の、ラジオの項目のノード。
    pub(super) fn menu_radio<'a>(&'a self, item: &'a str) -> Option<egui_kittest::Node<'a>> {
        self.harness
            .query_all_by_role_and_label(Role::RadioButton, item)
            .find(in_menu_popup)
    }

    /// 開いているメニューの、ボタンまたはチェック付きの項目のノード。
    fn menu_part<'a>(&'a self, item: &'a str) -> Option<egui_kittest::Node<'a>> {
        self.menu_item(item).or_else(|| self.menu_check(item))
    }

    /// 描画されているメニュー (メニューバーと、開いているメニューとサブメニューのポップアップ) の数。
    /// 押す前と後で比べて、サブメニューが開いたかを知る。
    pub(super) fn menu_count(&self) -> usize {
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::Menu)
            .count()
    }

    /// メニュー `menu` を開いて、チェック付きの項目 `item` を押す。
    #[track_caller]
    pub(super) fn choose_menu_check(&mut self, menu: &str, item: &str) {
        self.click_menu(menu);
        let node = self.menu_check(item);
        assert!(node.is_some(), "「{item}」のチェック付きの項目がある");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 「表示」>「パネル」の項目 `item` (`トラック一覧`・`右ペイン`) を押して、パネルを隠す・出す。
    #[track_caller]
    pub(super) fn toggle_panel(&mut self, item: &str) {
        self.open_menu(&["表示", "パネル"]);
        let node = self.menu_check(item);
        assert!(node.is_some(), "「パネル」に「{item}」の項目がある");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 再生を始める・再生中の項目にも使える `choose_menu_item` (再生中は次の描画が要求され続けるため、描画の回数を決めて進める)。
    pub(super) fn choose_menu_item_stepping(&mut self, menu: &str, item: &str) {
        let bar = self
            .harness
            .query_all_by_label(menu)
            .find(|node| self.is_menu_bar_button(node));
        assert!(bar.is_some(), "メニュー「{menu}」がある");
        if let Some(bar) = bar {
            bar.click();
        }
        self.harness.run_steps(3);
        let node = self.menu_item(item);
        assert!(node.is_some(), "「{item}」の項目が表示されている");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run_steps(3);
    }

    /// 開いているメニューの項目 (上から)。 メニューバーのボタンは含めない。
    pub(super) fn popup_items(&self) -> Vec<PopupItem> {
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
    /// 区切り線は、枠の内側の端から端まで (項目の左右の端の 4 px 外まで) の水平の線である。 どの項目の間にもない線が
    /// あれば失敗する。
    pub(super) fn popup_separators(&self) -> Vec<(String, String)> {
        let items = self.popup_items();
        assert!(!items.is_empty(), "メニューが開いている");
        let (left, right) = (items[0].rect.left(), items[0].rect.right());
        let mut lines: Vec<f32> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, .. }
                    if points[0].y == points[1].y
                        && (points[0].x - (left - 4.0)).abs() < 0.5
                        && (points[1].x - (right + 4.0)).abs() < 0.5 =>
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

    /// 開いているメニューの項目 `labels` のどれにポインターを重ねても、サブメニューが開かない (開いたメニューが増えない)。
    #[track_caller]
    fn assert_no_submenu_opens(&mut self, labels: &[&str]) {
        let menus = self.menu_count();
        for label in labels {
            let item = self.menu_item(label);
            assert!(item.is_some(), "「{label}」の項目が表示されている");
            if let Some(item) = item {
                item.hover();
            }
            self.harness.run();
            assert_eq!(self.menu_count(), menus, "「{label}」でサブメニューが開く");
        }
    }

    /// 開いているメニューの項目の名前 (上から)。
    pub(super) fn popup_labels(&self) -> Vec<String> {
        self.popup_items()
            .into_iter()
            .map(|item| item.label)
            .collect()
    }

    /// 開いているメニューの、無効の項目の名前 (上から)。
    pub(super) fn popup_disabled_labels(&self) -> Vec<String> {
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
fn m1_nine_menus_in_order() {
    let fixture = Fixture::new("m1");
    assert_eq!(
        fixture.menu_bar_labels(),
        [
            "ファイル",
            "編集",
            "トラック",
            "解析",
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
    assert_eq!(fixture.popup_disabled_labels(), Vec::<String>::new());
    // 「最近使ったプロジェクト」は、押すとサブメニューが開く (開いたメニューの数が増える)
    let menus = fixture.menu_count();
    fixture
        .menu_item("最近使ったプロジェクト")
        .expect("項目が表示されている")
        .click();
    fixture.harness.run();
    assert!(fixture.menu_count() > menus, "{}", fixture.menu_count());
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

    // 履歴が 1 つあるときは「元に戻す」だけが有効 (音符がないので、「すべての音符を選択」も無効)
    fixture.load_a();
    fixture.open_menu(&["編集"]);
    assert_eq!(fixture.popup_labels(), labels);
    assert_eq!(fixture.popup_disabled_labels(), labels[1..]);
    fixture.open_menu(&["編集"]);

    // 表示対象が音符を持つときは、「すべての音符を選択」も有効 (「音符を分割」は常に無効で、ほかの 3 つは音符を選んでいないので無効)
    fixture.install_analysis(vec![note_a()], None);
    fixture.open_menu(&["編集"]);
    assert_eq!(fixture.popup_labels(), labels);
    assert_eq!(
        fixture.popup_disabled_labels(),
        [labels[1], labels[3], labels[4], labels[5], labels[6]]
    );
}

#[test]
fn m2_track_menu_items() {
    let mut fixture = Fixture::new("m2-track");
    fixture.open_menu(&["トラック"]);
    assert_eq!(
        fixture.popup_labels(),
        [
            "カラオケ音源を読み込む…",
            "歌ってみたボーカルを読み込む…",
            "オリジナル音源を読み込む…",
            "オリジナルボーカルを読み込む…",
            "トラックを削除"
        ]
    );
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[
            ("歌ってみたボーカルを読み込む…", "オリジナル音源を読み込む…"),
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
    assert_eq!(
        fixture.popup_labels(),
        [
            "オーディオ設定…",
            "キャッシュ設定…",
            "ボーカル分離のモデル…"
        ]
    );
    assert_eq!(fixture.popup_separators(), pairs(&[]));
    assert_eq!(fixture.popup_disabled_labels(), strings(&[]));
}

#[test]
fn m2_analysis_menu_items() {
    let mut fixture = Fixture::new("m2-analysis");
    fixture.open_menu(&["解析"]);
    let labels = [
        "テンポと拍子…",
        "テンポとキーを解析し直す",
        "歌い出しの位置を解析し直す",
        "音符を解析し直す",
        "ボーカルを分離し直す",
        "お手本の音符を解析し直す",
    ];
    assert_eq!(fixture.popup_labels(), labels);
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[("テンポと拍子…", "テンポとキーを解析し直す")])
    );
    // トラックがないときは、解析し直す 4 つと「ボーカルを分離し直す」が無効。 「テンポと拍子…」はいつでも選べる
    assert_eq!(fixture.popup_disabled_labels(), labels[1..]);
    fixture.assert_no_submenu_opens(&labels);
}

#[test]
fn m2_correction_menu_items() {
    let mut fixture = Fixture::new("m2-correction");
    fixture.open_menu(&["補正"]);
    let labels = [
        "ボーカルを自動補正",
        "手で直した音符も補正する…",
        "補正を取り消す",
    ];
    assert_eq!(fixture.popup_labels(), labels);
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[("手で直した音符も補正する…", "補正を取り消す")])
    );
    // トラックがないときは、3 つとも無効
    assert_eq!(fixture.popup_disabled_labels(), labels);
    fixture.assert_no_submenu_opens(&labels);
}

#[test]
fn m2_playback_menu_items() {
    let mut fixture = Fixture::new("m2-playback");
    fixture.open_menu(&["再生"]);
    assert_eq!(
        fixture.popup_labels(),
        [
            "再生 / 一時停止",
            "停止",
            "先頭へ",
            "ループ再生",
            "選択範囲をループ範囲にする",
            "ループ範囲を消す",
            "比較して聴く",
            "左右で比較"
        ]
    );
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[
            ("先頭へ", "ループ再生"),
            ("ループ範囲を消す", "比較して聴く"),
        ])
    );
    assert_eq!(
        fixture.popup_disabled_labels(),
        ["選択範囲をループ範囲にする", "ループ範囲を消す"]
    );
}

#[test]
fn m2_view_menu_items() {
    let mut fixture = Fixture::new("m2-view");
    fixture.open_menu(&["表示"]);
    assert_eq!(
        fixture.popup_labels(),
        [
            "ボーカル編集",
            "ミキサー",
            "ガイド",
            "詳細",
            "お手本のピッチ",
            "ピッチカーブ",
            "声の大きさ",
            "小節と拍の線",
            "拡大",
            "縮小",
            "全体を表示",
            "パネル"
        ]
    );
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[
            ("ミキサー", "ガイド"),
            ("詳細", "お手本のピッチ"),
            ("小節と拍の線", "拡大"),
            ("全体を表示", "パネル"),
        ])
    );
    // 「ピッチカーブ」は f031 で有効になった (起動直後はチェックあり)。 「声の大きさ」は f056 で足した (起動直後はチェックあり)
    // 「お手本のピッチ」は f235 で有効になった (起動直後はチェックあり)
    assert_eq!(fixture.popup_disabled_labels(), Vec::<String>::new());
    assert_eq!(fixture.menu_checked("お手本のピッチ"), Some(Toggled::True));
    assert_eq!(fixture.menu_checked("ピッチカーブ"), Some(Toggled::True));
    assert_eq!(fixture.menu_checked("声の大きさ"), Some(Toggled::True));

    // 「パネル」を開くと 2 つのチェック付きの項目が出る (有効で、起動時はどれもチェックあり)。 開いたメニューが増える
    let menus = fixture.menu_count();
    fixture
        .menu_item("パネル")
        .expect("項目が表示されている")
        .click();
    fixture.harness.run();
    assert_eq!(fixture.menu_count(), menus + 1);
    for item in ["トラック一覧", "右ペイン"] {
        assert_eq!(fixture.menu_checked(item), Some(Toggled::True), "{item}");
        let node = fixture.menu_check(item);
        assert!(
            node.is_some_and(|node| !node.accesskit_node().is_disabled()),
            "「{item}」は有効"
        );
    }
    let labels = fixture.popup_labels();
    let panel_rows: Vec<&String> = labels
        .iter()
        .filter(|label| ["トラック一覧", "右ペイン", "ステータス表示"].contains(&label.as_str()))
        .collect();
    // 「ステータス表示」は常に表示するため、項目がない
    assert_eq!(panel_rows, ["トラック一覧", "右ペイン"]);
}

#[test]
fn st2_the_panel_submenu_has_only_track_list_and_side_pane() {
    let mut fixture = Fixture::new("st2");
    fixture.load_wav("a.wav", 44100, 100);
    fixture.open_menu(&["表示", "パネル"]);

    // 子は 2 つだけで、この順に並び (「パネル」は「表示」の最後の項目)、有効でチェックが付いている
    let labels = fixture.popup_labels();
    let children: Vec<&String> = labels
        .iter()
        .skip_while(|label| label.as_str() != "パネル")
        .skip(1)
        .collect();
    assert_eq!(children, ["トラック一覧", "右ペイン"]);
    assert!(!fixture.has_label("ステータス表示"));
    for item in ["トラック一覧", "右ペイン"] {
        assert_eq!(fixture.menu_checked(item), Some(Toggled::True), "{item}");
        let node = fixture.menu_check(item);
        assert!(
            node.is_some_and(|node| !node.accesskit_node().is_disabled()),
            "「{item}」は有効"
        );
    }

    // 押すとそのパネルを隠す・出す
    fixture.open_menu(&["表示"]);
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().track_list_width(), 0.0);
    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().side_pane.is_none());
    fixture.toggle_panel("トラック一覧");
    assert_close(fixture.app().track_list_width(), 200.0, "再び表示した幅");
    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().side_pane.is_some());
    // ステータス表示は、どの状態でも描かれる
    assert!(fixture.app().layout().status.is_some());
}

#[test]
fn m2_help_menu_items() {
    let mut fixture = Fixture::new("m2-help");
    fixture.open_menu(&["ヘルプ"]);
    let labels = [
        "使い方",
        "ショートカット一覧",
        "ライセンス表記",
        "バージョン情報",
    ];
    assert_eq!(fixture.popup_labels(), labels);
    assert_eq!(
        fixture.popup_separators(),
        pairs(&[("ショートカット一覧", "ライセンス表記")])
    );
    assert_eq!(fixture.popup_disabled_labels(), [] as [&str; 0]);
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
        fixture.wait_jobs_and_reopen();
        let tracks = fixture.session().document().tracks().to_vec();
        assert_eq!(tracks.len(), 1, "{item}");
        assert_eq!(tracks[0].role, role, "{item}");
    }
}

#[test]
fn m3_track_menu_has_no_item_to_load_an_original_karaoke() {
    let mut fixture = Fixture::new("m3-no-original-karaoke");
    fixture.open_menu(&["トラック"]);
    let loads: Vec<String> = fixture
        .popup_labels()
        .into_iter()
        .filter(|label| label.ends_with("を読み込む…"))
        .collect();
    assert_eq!(
        loads,
        [
            "カラオケ音源を読み込む…",
            "歌ってみたボーカルを読み込む…",
            "オリジナル音源を読み込む…",
            "オリジナルボーカルを読み込む…",
        ]
    );
    assert!(fixture.menu_item("オリジナルカラオケを読み込む…").is_none());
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
    // 閉じる要求が届けば、受け入れて終了に進む
    let commands = fixture.request_close();
    assert!(accepts_close(&commands), "{commands:?}");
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
    // 閉じる要求が届けば、受け入れて終了に進む
    let commands = fixture.request_close();
    assert!(accepts_close(&commands), "{commands:?}");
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

// ---- M5: 「再生」 ----

#[test]
fn m5_play_pause_stop_items_match_the_toolbar() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("m5-play", &fake, None);
    fixture.load_numbered("カラオケ音源");

    // 停止中: 再生する
    fixture.open_menu(&["再生"]);
    assert!(fixture.menu_item("再生 / 一時停止").is_some());
    fixture.open_menu(&["再生"]);
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.harness.run_steps(2);
    assert_eq!(fixture.session().playhead_frames(), 1024);

    // 再生中: 項目の名前は同じ `再生 / 一時停止` で、押すと一時停止する。 再生位置はその場に留まる
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 1024);
    fixture.harness.run_steps(3);
    assert!(
        fixture.has_button("再生"),
        "ツールバーの名前は `再生` に戻る"
    );

    // 再生は停めた位置から再開し、停止は再生の開始位置 (1024) に戻る
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024)[0], 0.0156402587890625);
    fixture.harness.run_steps(2);
    fixture.choose_menu_item_stepping("再生", "停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 1024);
}

#[test]
fn m5_the_play_pause_item_keeps_its_name_while_playing() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("m5-name", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert!(!fixture.has_button("再生"), "ツールバーの名前は `一時停止`");
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    assert!(!fixture.session().is_playing());
}

#[test]
fn m5_to_start_item_seeks_to_zero_like_the_toolbar() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("m5-start", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.click_ruler(50.0);
    fixture.drag_ruler(50.0, 75.0);
    assert_eq!(fixture.session().playhead_frames(), 24000);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.5), Seconds(0.75)))
    );
    fixture.choose_menu_item("再生", "先頭へ");
    assert_eq!(fixture.session().playhead_frames(), 0);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert_eq!(fixture.app().selection(), None);
    assert!(!fixture.session().is_playing());
}

#[test]
fn m5_stop_item_while_stopped_returns_to_the_play_start_like_the_toolbar() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("m5-stop", &fake, None);
    fixture.load_numbered("カラオケ音源");
    // 再生を始めていないので、再生の開始位置は 0。 ルーラーで動かした再生位置は 24000
    fixture.click_ruler(50.0);
    assert_eq!(fixture.session().playhead_frames(), 24000);
    assert!(!fixture.session().is_playing());
    // 停止中に「停止」を選んでも、ツールバーの「停止」と同じ結果 (再生位置 0、停止のまま) になる
    fixture.choose_menu_item_stepping("再生", "停止");
    assert_eq!(fixture.session().playhead_frames(), 0);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert!(!fixture.session().is_playing());
}

#[test]
fn m5_stop_item_while_stopped_returns_to_a_nonzero_play_start() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("m5-stop-nonzero", &fake, None);
    fixture.load_numbered("カラオケ音源");
    // 再生位置を 0.5 秒 (24000) に動かしてから再生を始める。 再生の開始位置は 24000 になる
    fixture.click_ruler(50.0);
    assert_eq!(fixture.session().playhead_frames(), 24000);
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.harness.run_steps(2);
    // 開始位置より先で一時停止する
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 25024);
    // 停止中に「停止」を選ぶと、0 ではなく再生の開始位置 (24000) に戻り、停止のまま
    fixture.choose_menu_item_stepping("再生", "停止");
    assert_eq!(fixture.session().playhead_frames(), 24000);
    assert_eq!(fixture.app().playhead(), Seconds(0.5));
    assert!(!fixture.session().is_playing());
}

#[test]
fn m5_to_start_item_while_playing_seeks_to_zero_and_keeps_playing_like_the_toolbar() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("m5-start-playing", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.choose_menu_item_stepping("再生", "再生 / 一時停止");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.harness.run_steps(2);
    assert_eq!(fixture.session().playhead_frames(), 1024);
    assert!(fixture.session().is_playing());
    // 再生中に「先頭へ」を選ぶと、ツールバーの「先頭へ」と同じ結果 (再生位置 0、再生のまま) になる
    fixture.choose_menu_item_stepping("再生", "先頭へ");
    fixture.settle();
    assert_eq!(fixture.session().playhead_frames(), 0);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert!(fixture.session().is_playing());
}

#[test]
fn m5_loop_item_is_checked_while_looping_and_switches_the_toolbar_button() {
    let mut fixture = Fixture::new("m5-loop");
    let toolbar_loop = |fixture: &Fixture| {
        fixture
            .query_part(Role::Button, "ループ再生")
            .and_then(|node| node.accesskit_node().toggled())
    };
    // オフ
    fixture.open_menu(&["再生"]);
    assert_eq!(fixture.menu_checked("ループ再生"), Some(Toggled::False));
    fixture.open_menu(&["再生"]);
    // ツールバーのボタンでオンにした後はチェックあり、オフにした後はチェックなし
    fixture.press("ループ再生");
    assert!(fixture.session().is_looping());
    fixture.open_menu(&["再生"]);
    assert_eq!(fixture.menu_checked("ループ再生"), Some(Toggled::True));
    fixture.open_menu(&["再生"]);
    fixture.press("ループ再生");
    assert!(!fixture.session().is_looping());
    fixture.open_menu(&["再生"]);
    assert_eq!(fixture.menu_checked("ループ再生"), Some(Toggled::False));
    fixture.open_menu(&["再生"]);

    // 項目で切り替えると、ツールバーのボタンも同じ状態になる
    fixture.choose_menu_check("再生", "ループ再生");
    assert!(fixture.session().is_looping());
    assert_eq!(toolbar_loop(&fixture), Some(Toggled::True));
    fixture.choose_menu_check("再生", "ループ再生");
    assert!(!fixture.session().is_looping());
    assert_eq!(toolbar_loop(&fixture), Some(Toggled::False));
}

// ---- M6: 「表示」 ----

#[test]
fn m6_view_tab_and_side_pane_items() {
    let mut fixture = Fixture::new("m6-tabs");
    // 起動時は「ボーカル編集」と「ガイド」
    fixture.open_menu(&["表示"]);
    assert_eq!(fixture.menu_checked("ボーカル編集"), Some(Toggled::True));
    assert_eq!(fixture.menu_checked("ミキサー"), Some(Toggled::False));
    assert_eq!(fixture.menu_checked("ガイド"), Some(Toggled::True));
    assert_eq!(fixture.menu_checked("詳細"), Some(Toggled::False));
    fixture.open_menu(&["表示"]);

    // 下段のタブの見出しで「ミキサー」にした後
    fixture.click_button("ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
    fixture.open_menu(&["表示"]);
    assert_eq!(fixture.menu_checked("ミキサー"), Some(Toggled::True));
    assert_eq!(fixture.menu_checked("ボーカル編集"), Some(Toggled::False));
    fixture.open_menu(&["表示"]);
    // メニューで「ボーカル編集」を選ぶと、タブが戻る
    fixture.choose_menu_check("表示", "ボーカル編集");
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);
    // 選んでいるタブをもう一度選んでも、そのまま
    fixture.choose_menu_check("表示", "ボーカル編集");
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);
    fixture.choose_menu_check("表示", "ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);

    // 右ペインの切り替えで「詳細」にした後
    fixture.show_detail();
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Detail);
    fixture.open_menu(&["表示"]);
    assert_eq!(fixture.menu_checked("詳細"), Some(Toggled::True));
    assert_eq!(fixture.menu_checked("ガイド"), Some(Toggled::False));
    fixture.open_menu(&["表示"]);
    fixture.choose_menu_check("表示", "ガイド");
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
    fixture.choose_menu_check("表示", "詳細");
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Detail);

    // 右ペインを隠した状態で「詳細」を選ぶと、右ペインが「詳細」で出る。 「ガイド」を選ぶと「ガイド」で出る
    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().side_pane.is_none());
    fixture.choose_menu_check("表示", "詳細");
    assert!(fixture.app().layout().side_pane.is_some());
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Detail);
    assert!(fixture.app().layout().inspector.is_some());
    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().side_pane.is_none());
    fixture.choose_menu_check("表示", "ガイド");
    assert!(fixture.app().layout().side_pane.is_some());
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
    assert!(fixture.app().layout().guide.is_some());
}

#[test]
fn m6_choosing_guide_from_the_menu_commits_the_pending_name() {
    let mut fixture = Fixture::new("m6-commit");
    fixture.load_wav("a.wav", 44100, 100);
    fixture.click_row(0);
    fixture.show_detail();
    let history = fixture.history();
    fixture.replace_text("名前", "renamed");
    assert_eq!(fixture.history(), history, "確定していない");
    assert_eq!(fixture.track_at(0).name, "a");

    // ポインターを使わずに (読み上げ・キーボードによる押下と同じ経路で) 項目を選ぶ。 入力欄のフォーカスが外れて確定する
    // 経路を通らず、項目を選んだことだけで確定する
    let bar = fixture
        .harness
        .query_all_by_label("表示")
        .find(|node| fixture.is_menu_bar_button(node));
    assert!(bar.is_some(), "メニュー「表示」がある");
    if let Some(bar) = bar {
        bar.click_accesskit();
    }
    fixture.harness.run();
    let item = fixture.menu_check("ガイド");
    assert!(item.is_some(), "「ガイド」の項目がある");
    if let Some(item) = item {
        item.click_accesskit();
    }
    fixture.harness.run();
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
    assert_eq!(fixture.track_at(0).name, "renamed");
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn m6_zoom_items_match_the_buttons() {
    let mut fixture = Fixture::new("m6-zoom");
    let long = fixture.tmp.write("long30.wav", &silent_wav(30, &[]));
    fixture.load(&long);
    fixture.calibrate_default(Some(1000.0));
    fixture.harness.state_mut().set_view_start(Seconds(12.5));
    fixture.harness.run();
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);

    // 拡大: 表示幅の中央 (17.5 秒) を保ち、拡大率が 2 倍の 200、表示開始時刻が 15.0 秒になる
    fixture.choose_menu_item("表示", "拡大");
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(15.0));
    // 縮小: 100 と 12.5 秒に戻る
    fixture.choose_menu_item("表示", "縮小");
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(12.5));
    // 全体を表示: 表示幅 1000 px にプロジェクトの全体 (30 秒) が収まる拡大率で、先頭から
    fixture.choose_menu_item("表示", "全体を表示");
    assert_close(
        fixture.app().viewport().pixels_per_second,
        33.333333333333336,
        "全体を表示の拡大率",
    );
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));

    // スクロールバーの右端のボタンと同じ結果
    let mut buttons = Fixture::new("m6-zoom-buttons");
    let long = buttons.tmp.write("long30.wav", &silent_wav(30, &[]));
    buttons.load(&long);
    buttons.calibrate_default(Some(1000.0));
    buttons.harness.state_mut().set_view_start(Seconds(12.5));
    buttons.harness.run();
    buttons.click_button("拡大");
    assert_eq!(buttons.app().viewport().pixels_per_second, 200.0);
    assert_eq!(buttons.app().viewport().start_sec, Seconds(15.0));
    buttons.click_button("縮小");
    assert_eq!(buttons.app().viewport().pixels_per_second, 100.0);
    assert_eq!(buttons.app().viewport().start_sec, Seconds(12.5));
    buttons.click_button("全体を表示");
    assert_close(
        buttons.app().viewport().pixels_per_second,
        33.333333333333336,
        "全体を表示のボタンの拡大率",
    );
    assert_eq!(buttons.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn m6_fit_all_without_a_track_changes_nothing() {
    // 境界: プロジェクトの長さが 0 のとき、全体を表示は拡大率と表示開始時刻を変えない
    let mut fixture = Fixture::new("m6-fit-empty");
    fixture.choose_menu_item("表示", "全体を表示");
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn m6_panel_items_toggle_panels() {
    let mut fixture = Fixture::new("m6-panels");
    fixture.load_wav("a.wav", 44100, 100);
    assert_close(fixture.app().track_list_width(), 200.0, "既定の幅");
    assert!(fixture.app().layout().side_pane.is_some());
    assert!(fixture.app().layout().status.is_some());

    // 隠す
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().track_list_width(), 0.0);
    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().side_pane.is_none());
    // 隠した状態では、2 つともチェックなし
    fixture.open_menu(&["表示", "パネル"]);
    for item in ["トラック一覧", "右ペイン"] {
        assert_eq!(fixture.menu_checked(item), Some(Toggled::False), "{item}");
    }
    fixture.open_menu(&["表示"]);

    // 出す
    fixture.toggle_panel("トラック一覧");
    assert_close(fixture.app().track_list_width(), 200.0, "再び表示した幅");
    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().side_pane.is_some());
}

// ---- M7: 無効の項目 ----

/// 画面の状態のうち、無効の項目を押しても変わらないもの。
#[derive(Debug, PartialEq)]
struct Snapshot {
    document: Vec<usize>,
    history: usize,
    playing: bool,
    playhead_frames: u64,
    looping: bool,
    pixels_per_second: f64,
    view_start: Seconds,
    lower_tab: LowerTab,
    side_pane_mode: SidePaneMode,
    side_pane_shown: bool,
    track_list_shown: bool,
}

impl Fixture {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            document: self
                .session()
                .document()
                .tracks()
                .iter()
                .map(|track| Arc::as_ptr(track) as usize)
                .collect(),
            history: self.history(),
            playing: self.session().is_playing(),
            playhead_frames: self.session().playhead_frames(),
            looping: self.session().is_looping(),
            pixels_per_second: self.app().viewport().pixels_per_second,
            view_start: self.app().viewport().start_sec,
            lower_tab: self.app().lower_tab(),
            side_pane_mode: self.app().side_pane_mode(),
            side_pane_shown: self.app().layout().side_pane.is_some(),
            track_list_shown: self.app().track_list_width() > 0.0,
        }
    }
}

/// 表の「無効」の項目 (メニュー, 項目)。 条件で無効になる項目 (「元に戻す」など) は含めない。
const DISABLED_ITEMS: [(&str, &str); 1] = [("編集", "音符を分割")];

/// 無効のサブメニューの親の項目と、押しても出てはいけない子の項目の名前。
const DISABLED_SUBMENU_CHILDREN: [(&str, &[&str]); 0] = [];

impl Fixture {
    /// 描かれている文字と、その文字の領域。
    fn painted_text_rects(&self) -> Vec<(String, egui::Rect)> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) => {
                    Some((text.galley.text().to_string(), text.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect()
    }

    /// メニューのポップアップ (`Role::Menu` の子孫) の中に、名前が `label` のノードがあるか。 メニューの外の画面に
    /// 同じ文字があっても数えない。
    fn menu_popup_has_node(&self, label: &str) -> bool {
        self.harness
            .root()
            .children_recursive()
            .any(|node| in_menu_popup(&node) && node_text(&node).as_deref() == Some(label))
    }
}

#[test]
fn m7_disabled_items_do_nothing() {
    let mut fixture = Fixture::new("m7");
    fixture.load_a();
    fixture.click_row(0);
    for (menu, item) in DISABLED_ITEMS {
        fixture.click_menu(menu);
        let node = fixture.menu_part(item);
        assert!(node.is_some(), "「{menu}」に「{item}」の項目がある");
        let Some(node) = node else { continue };
        assert!(node.accesskit_node().is_disabled(), "「{item}」は無効");
        let before = fixture.snapshot();
        let menus = fixture.menu_count();
        let items = fixture.popup_labels().len();
        node.click();
        fixture.harness.run();
        assert_eq!(fixture.snapshot(), before, "「{item}」を押しても変わらない");
        // サブメニューを持つ項目 (「最近使ったプロジェクト」など) も開かない (メニューも項目も増えない。
        // 無効の項目を押すとメニューが閉じることはある)
        assert!(fixture.menu_count() <= menus, "「{item}」でメニューが開く");
        assert!(
            fixture.popup_labels().len() <= items,
            "「{item}」でサブメニューの項目が出る"
        );
        // サブメニューの子の名前のノードが、メニューのポップアップの中に出ない
        let children = DISABLED_SUBMENU_CHILDREN
            .iter()
            .find(|(parent, _)| *parent == item);
        if let Some((_, children)) = children {
            for child in children.iter() {
                assert!(
                    !fixture.menu_popup_has_node(child),
                    "「{item}」を押したあとにメニューの中に「{child}」が出る"
                );
            }
        }
        // 開いたままなら閉じてから次へ
        if fixture.menu_count() > 1 {
            fixture.click_menu(menu);
        }
    }
}

// ---- M8: ショートカットの表記 ----

#[test]
fn m8_shortcut_text_only_on_seven_items() {
    let expected = [
        ("編集", "元に戻す", "Ctrl+Z"),
        ("編集", "やり直す", "Ctrl+Y"),
        ("編集", "すべての音符を選択", "Ctrl+A"),
        ("編集", "音符を結合", "J"),
        ("編集", "音符を無音化", "Delete"),
        ("ファイル", "保存", "Ctrl+S"),
        ("再生", "再生 / 一時停止", "Space"),
    ];
    let mut fixture = Fixture::new("m8");
    fixture.load_a();
    // メニューが重なるツールバーなどの、メニューを開いていないときから描かれている文字 (文字と領域)。
    // 項目の行の範囲の中にあったものだけを、その項目の文字に数えない
    let baseline = fixture.painted_text_rects();
    for menu in [
        "ファイル",
        "編集",
        "トラック",
        "解析",
        "補正",
        "再生",
        "表示",
        "設定",
        "ヘルプ",
    ] {
        fixture.click_menu(menu);
        for item in fixture.popup_items() {
            // 項目の行の中に描かれた、項目の名前以外の文字 (ショートカットの表記)
            let extra: Vec<String> = fixture
                .painted_texts_in(item.rect)
                .into_iter()
                .filter(|text| {
                    *text != item.label
                        && !baseline
                            .iter()
                            .any(|(base, rect)| base == text && item.rect.contains_rect(*rect))
                })
                .collect();
            let shortcut = expected
                .iter()
                .find(|(expected_menu, label, _)| *expected_menu == menu && *label == item.label)
                .map(|(_, _, text)| *text);
            match shortcut {
                Some(text) => assert_eq!(extra, [text], "{menu}>{}", item.label),
                // サブメニューの矢印は、文字ではなく図形で描かれる
                None => assert!(
                    extra.is_empty(),
                    "{menu}>{} に表記がある: {extra:?}",
                    item.label
                ),
            }
        }
        fixture.click_menu(menu);
    }
    // 読み上げの名前に表記が含まれない
    for (menu, label, text) in expected {
        fixture.click_menu(menu);
        assert!(fixture.menu_item(label).is_some(), "{menu}>{label}");
        assert!(
            fixture
                .harness
                .query_all_by_label_contains(text)
                .next()
                .is_none(),
            "{menu}>{label}: 読み上げの名前に「{text}」が含まれる"
        );
        fixture.click_menu(menu);
    }
}
