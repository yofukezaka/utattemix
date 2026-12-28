//! インスペクター・トラックの選択・「編集」メニューの画面のテスト (feature doc f005 の `### 画面 (egui_kittest)` の
//! U1〜U6・U8〜U11、`### ミキサーへの反映` の G6、`### 開始位置補正` の O1〜O3、`### Undo/Redo` の H4〜H6・H8〜H12・
//! H14〜H16、受け入れ条件 5 の f003 の U10 の再実行)。
//!
//! 期待値は feature doc の表の literal。 インスペクターの欄は、パネルの中のノードだけを探す
//! (メニューバーの「表示」などに一致させない)。 テストは時間に頼らず、描画を進めて状態を確かめる。

// feature doc の表の値 (G5 の 0.75 など) をそのまま literal で書く
#![allow(clippy::excessive_precision)]

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Pos2, Rect};
use vox_core::{Command, FakeOutput, FrameOffset, NoteId, NoteScaleKind, Seconds, Track, TrackId};

use super::audio::{device, read_left};
use super::fonts_layout::{SCALES, screen_fixture};
use super::guide::must_part;
use super::note_selection::note_c;
use super::vocal_editor::{note_a, note_b};
use super::*;
use crate::note_section::NOTE_SECTION_HEIGHT;
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
use crate::test_shapes::{SLIDER_ENABLED, assert_knob_not_clipped, assert_slider_look};
use crate::window_placement::INITIAL_INNER_SIZE;
use vox_testkit::wav_f32;

const NO_TRACK: &str = "トラックを選んでください";
/// インスペクターの下の欄まで見えるようにするために、ウィンドウを高くする分 (px)。
const DETAIL_EXTRA_HEIGHT: f32 = 160.0;
const OFFSET_SAMPLES: &str = "サンプル数";
/// 音量のスライダーの、値が動く範囲の左端と右端の x (1400 px のウィンドウ)。
const SLIDER_X0: f32 = 1128.0;
const SLIDER_X1: f32 = 1264.0;
/// 範囲の 0.5 の位置から 4 px 右の音量 (dB)。
const SLIDER_FOUR_PX_DB: f64 = -25.059;

impl Fixture {
    /// 「詳細」を出して、インスペクターの下の欄まで見える高さのウィンドウにする。 「音符」と「自動補正」の欄と、
    /// インスペクターの欄が高くなった (#417) ので、既定の高さでは下の欄がスクロールの外になる。
    pub(super) fn show_detail_with_room(&mut self) {
        self.show_detail();
        self.raise_window(DETAIL_EXTRA_HEIGHT);
    }

    pub(super) fn inspector_rect(&self) -> egui::Rect {
        must(self.app().layout().inspector, "inspector")
    }

    /// インスペクターのパネルの中のノード (ラベルを探す範囲をこのパネルに限る)。
    fn in_inspector<'a>(&'a self, label: &'a str) -> Vec<egui_kittest::Node<'a>> {
        let panel = self.inspector_rect();
        self.harness
            .query_all_by_label(label)
            .filter(|node| panel.contains(node.rect().center()))
            .collect()
    }

    pub(super) fn inspector_has(&self, label: &str) -> bool {
        !self.in_inspector(label).is_empty()
    }

    /// インスペクターの中の、ラベルが `label` のノード (ちょうど 1 つ)。
    pub(super) fn field<'a>(&'a self, label: &'a str) -> egui_kittest::Node<'a> {
        let nodes = self.in_inspector(label);
        assert_eq!(nodes.len(), 1, "インスペクターに「{label}」が 1 つある");
        nodes[0]
    }

    pub(super) fn field_value(&self, label: &str) -> String {
        self.field(label).value().unwrap_or_default()
    }

    /// 欄をクリックしてフォーカスを置く。
    pub(super) fn focus_field(&mut self, label: &str) {
        self.field(label).click();
        self.harness.run();
    }

    /// 欄にフォーカスを置いて、全部を選んで `text` に書き換える (Enter は押さない)。
    pub(super) fn replace_text(&mut self, label: &str, text: &str) {
        self.focus_field(label);
        self.harness.key_press_modifiers(CTRL, Key::A);
        self.harness.run();
        if text.is_empty() {
            self.harness.key_press(Key::Backspace);
        } else {
            self.field(label).type_text(text);
        }
        self.harness.run();
    }

    pub(super) fn press_enter(&mut self) {
        self.harness.key_press(Key::Enter);
        self.harness.run();
    }

    /// 欄に `text` を入れて Enter を押す。
    fn enter_text(&mut self, label: &str, text: &str) {
        self.replace_text(label, text);
        self.press_enter();
    }

    pub(super) fn ctrl_z(&mut self) {
        self.harness.key_press_modifiers(CTRL, Key::Z);
        self.harness.run();
    }

    pub(super) fn ctrl_y(&mut self) {
        self.harness.key_press_modifiers(CTRL, Key::Y);
        self.harness.run();
    }

    /// 指定したサンプルレートとフレーム数の WAV を、歌ってみたボーカルとして読み込む。
    pub(super) fn load_wav(&mut self, name: &str, rate: u32, frames: usize) {
        let path = self
            .tmp
            .write(name, &wav_pcm16(1, rate, &vec![1000i16; frames]));
        self.load(&path);
    }

    /// `sine` と `sine2` を読み込む。
    fn load_two(&mut self) {
        for name in ["sine.wav", "sine2.wav"] {
            let path = self.tmp.write(name, &l1_wav());
            self.load(&path);
        }
        assert_eq!(self.track_count(), 2);
    }

    pub(super) fn track_at(&self, index: usize) -> Arc<Track> {
        let tracks = self.session().document().tracks().to_vec();
        assert!(index < tracks.len(), "トラック {index} がある");
        Arc::clone(&tracks[index])
    }

    pub(super) fn track_id(&self, index: usize) -> TrackId {
        self.track_at(index).id
    }

    pub(super) fn history(&self) -> usize {
        self.session().history_len()
    }

    /// トラック一覧の `index` 番目の行をクリックして選ぶ。
    pub(super) fn click_row(&mut self, index: usize) {
        let list = must(self.app().layout().track_list, "track_list");
        let tops = self.app().layout().track_list_row_tops.clone();
        assert!(index < tops.len(), "行 {index} が描かれている");
        let pos = Pos2::new(list.left() + 100.0, tops[index] + 29.0);
        self.click_at(pos);
    }

    /// 1 つのトラックを読み込み、その行を選ぶ。
    pub(super) fn load_and_select(&mut self, name: &str, rate: u32, frames: usize) {
        self.load_wav(name, rate, frames);
        self.click_row(0);
        assert_eq!(self.app().selected_track(), Some(self.track_id(0)));
    }

    /// メニューバーのボタンを押す。 ツールバーやインスペクターに同じ名前の部品 (`再生`、`表示`) があっても、
    /// メニューバーのボタンだけを選ぶ。
    #[track_caller]
    pub(super) fn click_menu(&mut self, label: &str) {
        let nodes: Vec<_> = self
            .harness
            .query_all_by_label(label)
            .filter(|node| self.is_menu_bar_button(node))
            .collect();
        assert_eq!(nodes.len(), 1, "メニュー「{label}」が 1 つある");
        nodes[0].click();
        self.harness.run();
    }

    /// 「編集」メニューの項目を選ぶ。
    #[track_caller]
    pub(super) fn edit_menu(&mut self, item: &str) {
        self.choose_menu_item("編集", item);
    }

    /// 「トラック」メニューの項目を選ぶ。
    #[track_caller]
    pub(super) fn track_menu(&mut self, item: &str) {
        self.choose_menu_item("トラック", item);
    }

    /// 開いているメニューの項目 (ボタン) のノード。 ツールバーに同じ名前のボタン (`元に戻す` など) があるため、
    /// メニューのポップアップの中にあるものを選ぶ (メニューのポップアップは、ツールバーの領域に重なる)。
    pub(super) fn menu_item<'a>(&'a self, item: &'a str) -> Option<egui_kittest::Node<'a>> {
        self.harness
            .query_all_by_role_and_label(egui::accesskit::Role::Button, item)
            .find(in_menu_popup)
    }

    /// 開いているメニューの項目が無効か。
    #[track_caller]
    pub(super) fn item_disabled(&self, item: &str) -> bool {
        let button = self.menu_item(item);
        assert!(button.is_some(), "「{item}」の項目が表示されている");
        button.is_some_and(|button| button.accesskit_node().is_disabled())
    }

    /// 「編集」メニューを開いて、項目が無効かを読み、閉じる。
    #[track_caller]
    pub(super) fn edit_item_disabled(&mut self, item: &str) -> bool {
        self.click_menu("編集");
        let disabled = self.item_disabled(item);
        self.click_menu("編集");
        disabled
    }

    /// 「トラック」メニューを開いて、項目が無効かを読み、閉じる。
    #[track_caller]
    fn track_item_disabled(&mut self, item: &str) -> bool {
        self.click_menu("トラック");
        let disabled = self.item_disabled(item);
        self.click_menu("トラック");
        disabled
    }

    /// 音量のスライダーの、値が動く範囲の割合 `ratio` の位置。
    pub(super) fn volume_slider_at(&self, ratio: f32) -> Pos2 {
        let slider = must_slider(self.app().layout().volume_slider, "volume_slider");
        let (x0, x1) = self.app().volume_slider_range();
        Pos2::new(x0 + (x1 - x0) * ratio, slider.rect.center().y)
    }

    fn pan_slider_at(&self, ratio: f32) -> Pos2 {
        let slider = must_slider(self.app().layout().pan_slider, "pan_slider");
        let (x0, x1) = self.app().pan_slider_range();
        Pos2::new(x0 + (x1 - x0) * ratio, slider.rect.center().y)
    }

    /// インスペクターの文言 (ラベルの値とノードのラベル) すべて。
    fn inspector_texts(&self) -> Vec<String> {
        let panel = self.inspector_rect();
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().bounding_box().is_some())
            .filter(|node| panel.contains(node.rect().center()))
            .filter_map(|node| node_text(&node))
            .collect()
    }
}

fn must_slider(
    slider: Option<crate::slider::SliderLayout>,
    what: &str,
) -> crate::slider::SliderLayout {
    assert!(slider.is_some(), "{what} が描かれている");
    slider.unwrap_or(crate::slider::SliderLayout {
        rect: egui::Rect::NOTHING,
        x0: 0.0,
        x1: 0.0,
        id: egui::Id::NULL,
        enabled: false,
    })
}

/// 音量 `db` のスライダー上の割合 (feature doc の式: 音量 = -60.0 + 66.0 × r)。
pub(super) fn volume_ratio(db: f32) -> f32 {
    (db + 60.0) / 66.0
}

// ---- U1、U2: パネルとトラックの選択 ----

#[test]
fn u1_the_inspector_asks_for_a_track_when_none_is_selected() {
    let mut fixture = Fixture::new("i-u1");
    fixture.harness.run_steps(3);
    // 右ペインは「ガイド」で始まるため、起動直後は出さない。 「詳細」に切り替えると出す
    assert!(!fixture.has_label(NO_TRACK));
    fixture.show_detail();
    assert!(fixture.inspector_has(NO_TRACK));
    assert_eq!(fixture.app().selected_track(), None);
}

#[test]
fn u2_clicking_a_row_selects_the_track_and_shows_its_settings() {
    let mut fixture = Fixture::new("i-u2");
    fixture.show_detail();
    fixture.load_two();
    let (sine, sine2) = (fixture.track_id(0), fixture.track_id(1));
    assert!(!fixture.app().track_row_highlighted(sine));
    assert!(!fixture.app().track_row_highlighted(sine2));
    assert!(fixture.inspector_has(NO_TRACK));

    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(sine));
    assert!(fixture.app().track_row_highlighted(sine));
    assert!(!fixture.app().track_row_highlighted(sine2));
    assert!(!fixture.inspector_has(NO_TRACK));
    assert_eq!(fixture.field_value("名前"), "sine");
    for label in [
        "音量",
        "フェードイン",
        "フェードアウト",
        "ミュート",
        "ソロ",
        "表示",
        "開始位置",
        "パン",
    ] {
        assert_eq!(
            fixture.in_inspector(label).len(),
            1,
            "インスペクターに「{label}」がある"
        );
    }
    assert!(fixture.inspector_has("C"), "パンの表示は C");
}

#[test]
fn u2_clicking_another_row_moves_the_highlight_and_the_inspector() {
    let mut fixture = Fixture::new("i-u2b");
    fixture.show_detail();
    fixture.load_two();
    fixture.click_row(0);
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert!(!fixture.app().track_row_highlighted(fixture.track_id(0)));
    assert!(fixture.app().track_row_highlighted(fixture.track_id(1)));
    assert_eq!(fixture.field_value("名前"), "sine2");
}

// ---- U3: Ctrl+Z、Ctrl+Y ----

#[test]
fn u3_ctrl_z_and_ctrl_y_undo_and_redo_the_mute() {
    let mut fixture = Fixture::new("i-u3");
    fixture.show_detail();
    assert!(
        fixture.edit_item_disabled("元に戻す"),
        "トラックを読み込む前は無効"
    );
    fixture.load_two();
    fixture.click_row(0);
    let history = fixture.history();
    fixture.click_label_in_inspector("ミュート");
    assert!(fixture.track_at(0).mute);
    assert_eq!(fixture.history(), history + 1);

    fixture.ctrl_z();
    assert!(!fixture.track_at(0).mute);
    fixture.ctrl_y();
    assert!(fixture.track_at(0).mute);
    assert!(
        fixture.edit_item_disabled("やり直す"),
        "やり直す履歴がなければ無効"
    );
    fixture.ctrl_y();
    assert!(fixture.track_at(0).mute);
    assert_eq!(fixture.history(), history + 1);
    assert!(!fixture.edit_item_disabled("元に戻す"));
}

#[test]
fn u3_ctrl_shift_z_does_not_undo_and_ctrl_shift_y_does_nothing() {
    let mut fixture = Fixture::new("i-u3b");
    fixture.show_detail();
    fixture.load_two();
    fixture.click_row(0);
    fixture.click_label_in_inspector("ミュート");
    assert!(fixture.track_at(0).mute);
    let history = fixture.history();

    fixture.harness.key_press_modifiers(CTRL_SHIFT, Key::Z);
    fixture.harness.run();
    assert!(
        fixture.track_at(0).mute,
        "Ctrl+Shift+Z は元に戻さない (やり直す履歴がなければ何も起きない)"
    );
    assert_eq!(fixture.history(), history);

    fixture.ctrl_z();
    assert!(!fixture.track_at(0).mute);
    fixture.harness.key_press_modifiers(CTRL_SHIFT, Key::Y);
    fixture.harness.run();
    assert!(!fixture.track_at(0).mute, "Ctrl+Shift+Y ではやり直さない");
    fixture.ctrl_y();
    assert!(fixture.track_at(0).mute);
}

#[test]
fn g7_shift_z_and_z_alone_do_not_undo() {
    let mut fixture = Fixture::new("i-g7a");
    fixture.show_detail();
    fixture.load_two();
    fixture.click_row(0);
    fixture.click_label_in_inspector("ミュート");
    assert!(fixture.track_at(0).mute);
    let history = fixture.history();

    fixture.harness.key_press_modifiers(SHIFT, Key::Z);
    fixture.harness.run();
    assert!(fixture.track_at(0).mute, "Shift+Z では元に戻さない");
    fixture.harness.key_press_modifiers(NONE, Key::Z);
    fixture.harness.run();
    assert!(fixture.track_at(0).mute, "Z だけでは元に戻さない");
    assert_eq!(fixture.history(), history);

    fixture.ctrl_z();
    assert!(!fixture.track_at(0).mute, "Ctrl+Z は元に戻す");
}

#[test]
fn g7_ctrl_y_in_a_focused_field_does_not_redo_the_document() {
    let mut fixture = Fixture::new("i-g7b");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    fixture.click_label_in_inspector("ミュート");
    assert!(fixture.track_at(0).mute);
    fixture.ctrl_z();
    assert!(!fixture.track_at(0).mute);

    fixture.focus_field("名前");
    fixture.ctrl_y();
    assert!(
        !fixture.track_at(0).mute,
        "入力欄にフォーカスがあるときの Ctrl+Y はドキュメントをやり直さない"
    );
    assert!(
        !fixture.edit_item_disabled("やり直す"),
        "やり直す履歴は残っている"
    );
}

#[test]
fn g8_the_edit_menu_shows_the_shortcut_texts() {
    let mut fixture = Fixture::new("i-g8");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    fixture.click_label_in_inspector("ミュート");
    fixture.click_menu("編集");
    // 表記は `ShortcutTable` から作り、文字列は `Ctrl+Z`・`Ctrl+Y` (表記を出す項目は M8 で確かめる)
    let undo = ShortcutTable::menu_text(ShortcutAction::Undo);
    let redo = ShortcutTable::menu_text(ShortcutAction::Redo);
    assert_eq!(undo, "Ctrl+Z");
    assert_eq!(redo, "Ctrl+Y");
    let texts = fixture.painted_texts();
    assert_eq!(texts.iter().filter(|text| **text == undo).count(), 1);
    assert_eq!(texts.iter().filter(|text| **text == redo).count(), 1);
}

impl Fixture {
    fn click_label_in_inspector(&mut self, label: &str) {
        self.field(label).click();
        self.harness.run();
    }
}

// ---- U4: 「表示」メニューの「右ペイン」 ----

#[test]
fn u4_the_inspector_can_be_hidden_and_shown_from_the_view_menu() {
    let mut fixture = Fixture::new("i-u4");
    fixture.show_detail();
    assert!(fixture.app().layout().inspector.is_some());
    fixture.open_menu(&["表示", "パネル"]);
    let item = fixture
        .harness
        .query_by_role_and_label(egui::accesskit::Role::CheckBox, "右ペイン");
    assert!(item.is_some(), "「右ペイン」の項目がある");
    assert_eq!(
        item.and_then(|item| item.accesskit_node().toggled()),
        Some(egui::accesskit::Toggled::True),
        "既定はチェックあり"
    );

    fixture.click_label("右ペイン");
    assert!(fixture.app().layout().inspector.is_none());
    assert!(!fixture.has_label(NO_TRACK));
    assert_eq!(fixture.app().side_pane_width(), 0.0);

    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().inspector.is_some());
    assert!(fixture.has_label(NO_TRACK));
}

// ---- U5: 幅 ----

#[test]
fn u5_the_inspector_width_follows_the_border_drag_within_200_and_480() {
    // (境界を動かす量 px (左が負)、期待する幅 px)。 それぞれ 280 px の状態から
    let cases: [(f32, f64); 7] = [
        (-100.0, 380.0),
        (-200.0, 480.0),
        (-201.0, 480.0),
        (-300.0, 480.0),
        (80.0, 200.0),
        (81.0, 200.0),
        (100.0, 200.0),
    ];
    for (delta, expected) in cases {
        let mut fixture = Fixture::new("i-u5");
        assert_close(fixture.app().side_pane_width(), 280.0, "既定の幅");
        let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle");
        let from = handle.center();
        fixture.drag(from, from + vec2(delta, 0.0));
        assert_close(
            fixture.app().side_pane_width(),
            expected,
            &format!("{delta} px 動かした後の幅"),
        );
    }
}

#[test]
fn the_inspector_border_has_no_threshold_zero_one_and_three_pixels() {
    // (境界を左へ動かす量 px, 期待する幅 px)。 280 px の状態から。 境界は 4 px の閾値を持たない
    let cases: [(f32, f64); 3] = [(0.0, 280.0), (1.0, 281.0), (3.0, 283.0)];
    for (delta, expected) in cases {
        let mut fixture = Fixture::new("i-border-threshold");
        let from = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
        fixture.drag(from, from - vec2(delta, 0.0));
        assert_close(
            fixture.app().side_pane_width(),
            expected,
            &format!("{delta} px 動かした後の幅"),
        );
    }
}

#[test]
fn losing_the_window_focus_ends_an_inspector_border_drag_at_the_current_width() {
    let mut fixture = Fixture::new("i-border-focus");
    let from = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    fixture.hover(from - vec2(30.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 310.0, "動かした幅");

    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert_close(fixture.app().side_pane_width(), 310.0, "その時点の幅のまま");

    fixture.hover(from - vec2(80.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 310.0, "動きは幅を変えない");
    fixture.harness.drop_at(from - vec2(80.0, 0.0));
    fixture.harness.run();
    assert_close(fixture.app().side_pane_width(), 310.0, "離しは幅を変えない");
}

// ---- U6: トラックの削除 ----

#[test]
fn u6_the_edit_menu_deletes_the_selected_track() {
    let mut fixture = Fixture::new("i-u6");
    fixture.show_detail();
    fixture.load_two();
    assert!(
        fixture.track_item_disabled("トラックを削除"),
        "選んでいないときは無効"
    );
    fixture.click_row(0);
    assert!(!fixture.track_item_disabled("トラックを削除"));
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.label_count("sine"), 0);
    assert_eq!(fixture.label_count("sine2"), 1);
    assert_eq!(fixture.app().selected_track(), None);
    assert!(fixture.inspector_has(NO_TRACK));
}

// ---- U8: パンの表示 ----

#[test]
fn u8_the_pan_is_shown_as_c_l_or_r() {
    let cases = [
        (0.0049, "C"),
        (-0.005, "L1"),
        (0.125, "R13"),
        (-0.125, "L13"),
        (0.0, "C"),
        (0.005, "R1"),
        (-0.0049, "C"),
    ];
    for (pan, expected) in cases {
        let mut fixture = Fixture::new("i-u8");
        fixture.show_detail();
        fixture.load_and_select("sine.wav", 44100, 100);
        let track = fixture.track_id(0);
        fixture.session_mut().apply(Command::SetPan { track, pan });
        fixture.harness.run();
        assert!(
            fixture.inspector_has(expected),
            "パン {pan} の表示は {expected}: {:?}",
            fixture.inspector_texts()
        );
    }
}

// ---- U9: 音量の表示 ----

#[test]
fn u9_the_volume_is_shown_with_one_decimal() {
    let cases = [
        (2.74, "2.7"),
        (2.75, "2.8"),
        (-6.25, "-6.3"),
        (-0.04, "0.0"),
        (-0.05, "-0.1"),
    ];
    for (db, expected) in cases {
        let mut fixture = Fixture::new("i-u9");
        fixture.show_detail();
        fixture.load_and_select("sine.wav", 44100, 100);
        let track = fixture.track_id(0);
        fixture
            .session_mut()
            .apply(Command::SetVolume { track, db });
        fixture.harness.run();
        assert_eq!(fixture.field_value("音量"), expected, "音量 {db}");
    }
}

// ---- U10: 開始位置の表示 ----

#[test]
fn u10_the_start_offset_is_shown_in_milliseconds_and_samples() {
    let cases = [
        (3, "0.063", "3"),
        (2, "0.042", "2"),
        (-3, "-0.063", "-3"),
        (0, "0.000", "0"),
    ];
    for (samples, millis, expected_samples) in cases {
        let mut fixture = Fixture::new("i-u10");
        fixture.show_detail();
        fixture.load_and_select("sine.wav", 48000, 100);
        let track = fixture.track_id(0);
        fixture.session_mut().apply(Command::SetOffset {
            track,
            samples: FrameOffset(samples),
        });
        fixture.harness.run();
        assert_eq!(
            fixture.field_value("開始位置"),
            millis,
            "{samples} サンプル"
        );
        assert_eq!(
            fixture.field_value(OFFSET_SAMPLES),
            expected_samples,
            "{samples} サンプル"
        );
    }
}

// ---- U11: スライダー ----

#[test]
fn u11_the_sliders_map_x_linearly_and_take_only_the_horizontal_arrows() {
    let mut fixture = Fixture::new("i-u11");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    assert_eq!(fixture.history(), 1);
    let volume = |fixture: &Fixture| fixture.track_at(0).volume_db;

    // (a) 左端と右端
    let pos = fixture.volume_slider_at(0.0);
    fixture.click_at(pos);
    assert!(
        (volume(&fixture) - -60.0).abs() <= 0.5,
        "{}",
        volume(&fixture)
    );
    let pos = fixture.volume_slider_at(1.0);
    fixture.click_at(pos);
    assert!(
        (volume(&fixture) - 6.0).abs() <= 0.5,
        "{}",
        volume(&fixture)
    );
    assert_eq!(fixture.history(), 3);

    // (b) 中央
    let pos = fixture.volume_slider_at(0.5);
    fixture.click_at(pos);
    assert!(
        (volume(&fixture) - -27.0).abs() <= 0.5,
        "{}",
        volume(&fixture)
    );
    assert_eq!(fixture.history(), 4);

    // (c) フォーカスがスライダーにある状態で、← / → は 0.5 dB ずつ動かし、↑ / ↓ は値を変えない
    let slider = must_slider(fixture.app().layout().volume_slider, "音量スライダー").id;
    assert!(
        fixture
            .harness
            .ctx
            .memory(|memory| memory.has_focus(slider)),
        "押したスライダーにフォーカスがある"
    );
    let track = fixture.track_id(0);
    fixture
        .session_mut()
        .apply(Command::SetVolume { track, db: -20.0 });
    fixture.harness.run();
    for (key, expected, history) in [
        (Key::ArrowRight, -19.5, 6),
        (Key::ArrowLeft, -20.0, 7),
        (Key::ArrowLeft, -20.5, 8),
        (Key::ArrowUp, -20.5, 8),
        (Key::ArrowDown, -20.5, 8),
    ] {
        fixture.harness.key_press(key);
        fixture.harness.run();
        assert!(
            fixture
                .harness
                .ctx
                .memory(|memory| memory.has_focus(slider)),
            "{key:?} のあとも、フォーカスはスライダーにある (隣の欄へ移さない)"
        );
        assert_eq!(volume(&fixture), expected, "{key:?}");
        assert_eq!(fixture.history(), history, "{key:?}");
    }

    // (d) パン
    let pos = fixture.pan_slider_at(0.25);
    fixture.click_at(pos);
    let pan = fixture.track_at(0).pan;
    assert!((pan - -0.5).abs() <= 0.02, "{pan}");
    assert_eq!(fixture.history(), 9);
}

// ---- G6: フェードのミリ秒の入力 ----

#[test]
fn g6_the_fade_fields_clamp_to_the_track_length_and_round_half_away_from_zero() {
    let mut fixture = Fixture::new("i-g6");
    fixture.show_detail();
    // 8000 Hz、10 サンプルのトラック
    fixture.load_and_select("g6.wav", 8000, 10);
    fixture.enter_text("フェードイン", "0.0");
    fixture.enter_text("フェードアウト", "0.0");
    assert_eq!(fixture.track_at(0).fade_in.0, 0);
    assert_eq!(fixture.track_at(0).fade_out.0, 0);

    let fade_in_cases = [
        ("0.0625", 1),
        ("0.06", 0),
        ("1.25", 10),
        ("1.375", 10),
        ("2.0", 10),
        ("-0.125", 0),
    ];
    for (text, expected) in fade_in_cases {
        fixture.enter_text("フェードイン", text);
        assert_eq!(
            fixture.track_at(0).fade_in.0,
            expected,
            "フェードイン {text}"
        );
    }
    let fade_out_cases = [("1.25", 10), ("1.375", 10), ("-0.125", 0)];
    for (text, expected) in fade_out_cases {
        fixture.enter_text("フェードアウト", text);
        assert_eq!(
            fixture.track_at(0).fade_out.0,
            expected,
            "フェードアウト {text}"
        );
    }
}

#[test]
fn g6_the_fades_typed_in_the_inspector_reach_the_output() {
    let fake = FakeOutput::new(vec![device("Speakers 8k", true, &[8000], Some((64, 2048)))]);
    let config_fake = fake.clone();
    let mut fixture = Fixture::with_config("i-g6b", move |config, _| {
        config.output = Arc::new(config_fake);
    });
    fixture.show_detail();
    let path = fixture.tmp.write("g5.wav", &wav_f32(1, 8000, &[1.0; 10]));
    fixture.load(&path);
    fixture.click_row(0);

    // フェードインとフェードアウトの欄に 0.0 を入れて確定すると、左チャンネルがすべて 1.0
    fixture.enter_text("フェードイン", "0.0");
    fixture.enter_text("フェードアウト", "0.0");
    assert_eq!(fixture.track_at(0).fade_in.0, 0);
    assert_eq!(fixture.track_at(0).fade_out.0, 0);
    fixture.session_mut().play();
    fixture.session_mut().wait_audio_idle();
    assert_eq!(read_left(&fake, 10), vec![1.0; 10]);
    fixture.session_mut().stop();

    // フェードインとフェードアウトを 0.5 ms (4 サンプル) にする
    fixture.enter_text("フェードイン", "0.5");
    fixture.enter_text("フェードアウト", "0.5");
    fixture.session_mut().play();
    fixture.session_mut().wait_audio_idle();
    assert_eq!(
        read_left(&fake, 10),
        vec![0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 0.75, 0.5, 0.25, 0.0]
    );
}

// ---- O1〜O3: 開始位置の入力 ----

#[test]
fn o1_the_start_offset_milliseconds_become_samples() {
    let mut fixture = Fixture::new("i-o1a");
    fixture.show_detail_with_room();
    fixture.load_and_select("a.wav", 48000, 100);
    let history = fixture.history();
    fixture.enter_text("開始位置", "0.010");
    assert_eq!(fixture.track_at(0).offset.0, 0);
    assert_eq!(fixture.history(), history, "0 サンプルは変わらない");
    fixture.enter_text("開始位置", "0.011");
    assert_eq!(fixture.track_at(0).offset.0, 1);
    assert_eq!(fixture.history(), history + 1);

    let mut fixture = Fixture::new("i-o1b");
    fixture.show_detail_with_room();
    fixture.load_and_select("b.wav", 44100, 100);
    fixture.enter_text("開始位置", "10.000");
    assert_eq!(fixture.track_at(0).offset.0, 441);
    fixture.enter_text("開始位置", "-10.000");
    assert_eq!(fixture.track_at(0).offset.0, -441);
}

#[test]
fn o2_the_samples_field_updates_the_milliseconds_field() {
    let mut fixture = Fixture::new("i-o2");
    fixture.show_detail_with_room();
    fixture.load_and_select("a.wav", 44100, 100);
    fixture.enter_text(OFFSET_SAMPLES, "441");
    assert_eq!(fixture.track_at(0).offset.0, 441);
    assert_eq!(fixture.field_value("開始位置"), "10.000");
    assert_eq!(fixture.field_value(OFFSET_SAMPLES), "441");
}

#[test]
fn o3_the_start_offset_samples_are_limited_to_3600_seconds() {
    let mut fixture = Fixture::new("i-o3");
    fixture.show_detail_with_room();
    fixture.load_and_select("a.wav", 48000, 100);
    let cases = [
        ("172800000", 172_800_000),
        ("172800001", 172_800_000),
        ("-172800000", -172_800_000),
        ("-172800001", -172_800_000),
    ];
    for (text, expected) in cases {
        fixture.enter_text(OFFSET_SAMPLES, text);
        assert_eq!(fixture.track_at(0).offset.0, expected, "{text}");
    }
}

// ---- H4: UI 状態は Undo の対象外 ----

#[test]
fn h4_undo_does_not_change_the_ui_state() {
    let mut fixture = Fixture::new("i-h4");
    fixture.show_detail();
    fixture.load_long_tracks(2);
    fixture.click_row(0);
    fixture.enter_text("音量", "3.0");
    assert_eq!(fixture.track_at(0).volume_db, 3.0);

    fixture.click_button("拡大");
    assert_close(fixture.app().viewport().pixels_per_second, 200.0, "拡大率");
    // 横スクロールで表示開始時刻を 0.0 に戻してから、x = 200〜400 を範囲選択する (1.0 秒〜2.0 秒)
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-20.0, SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    let from = fixture.ruler_pos(200.0);
    let to = fixture.ruler_pos(400.0);
    fixture.drag(from, to);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(2.0)))
    );
    fixture.click_row(1);
    let selected = fixture.track_id(1);
    assert_eq!(fixture.app().selected_track(), Some(selected));
    fixture.toggle_panel("右ペイン");
    assert!(fixture.app().layout().inspector.is_none());

    fixture.ctrl_z();
    assert_eq!(fixture.track_at(0).volume_db, 0.0, "音量は 0.0 に戻る");
    assert_close(fixture.app().viewport().pixels_per_second, 200.0, "拡大率");
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(2.0)))
    );
    assert_eq!(fixture.app().selected_track(), Some(selected));
    assert!(fixture.app().layout().inspector.is_none());
}

// ---- f207: スライダーの吸い付き (S1、S3〜S7) ----

/// 吸い付きを確かめるスライダー。
#[derive(Debug, Clone, Copy)]
enum Snapping {
    Volume,
    Pan,
    Modulation,
    Drift,
}

const SNAPPING: [Snapping; 4] = [
    Snapping::Volume,
    Snapping::Pan,
    Snapping::Modulation,
    Snapping::Drift,
];

impl Snapping {
    /// 吸い付く値 (音量は dB、揺れとふらつきは倍率)。
    fn base(self) -> f64 {
        match self {
            Snapping::Volume | Snapping::Pan => 0.0,
            Snapping::Modulation | Snapping::Drift => 1.0,
        }
    }

    /// `set_away_from_base` で入れる、吸い付く値から離れた値。
    fn away(self) -> f64 {
        match self {
            Snapping::Volume => -12.0,
            Snapping::Pan => 0.5,
            Snapping::Modulation | Snapping::Drift => 1.5,
        }
    }
}

/// 音符 (識別子 1) を選んで「詳細」を出し、4 つのスライダーが見える高さにした場面。
fn snapping_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::scale_fixture(label, &[]);
    fixture.raise_window(DETAIL_EXTRA_HEIGHT);
    fixture.select_notes_for_scale(&[1], Some(1));
    fixture
}

impl Fixture {
    /// 値を、吸い付く値から離れた値にする。
    fn set_away_from_base(&mut self, slider: Snapping) {
        let track = self.track_id(0);
        let value = slider.away();
        let scale = |kind| Command::SetNoteScale {
            track,
            kind,
            notes: vec![NoteId(1)],
            scale: value,
        };
        let command = match slider {
            Snapping::Volume => Command::SetVolume { track, db: value },
            Snapping::Pan => Command::SetPan { track, pan: value },
            Snapping::Modulation => scale(NoteScaleKind::Modulation),
            Snapping::Drift => scale(NoteScaleKind::Drift),
        };
        self.session_mut().apply(command);
        self.harness.run();
    }

    /// 今の値。
    fn snapping_value(&self, slider: Snapping) -> f64 {
        match slider {
            Snapping::Volume => self.track_at(0).volume_db,
            Snapping::Pan => self.track_at(0).pan,
            Snapping::Modulation => self.modulation_of(1).unwrap_or(1.0),
            Snapping::Drift => self.drift_of(1).unwrap_or(1.0),
        }
    }

    /// 吸い付く位置から `offset` px (右が正) の位置。 音量の 0 dB は、範囲の左端から 60/66。
    fn snap_pos(&self, slider: Snapping, offset: f32) -> Pos2 {
        match slider {
            Snapping::Volume => self.volume_slider_at(60.0 / 66.0) + vec2(offset, 0.0),
            Snapping::Pan => self.pan_slider_at(0.5) + vec2(offset, 0.0),
            Snapping::Modulation => {
                self.scale_slider_center_pixel(NoteScaleKind::Modulation, offset)
            }
            Snapping::Drift => self.scale_slider_center_pixel(NoteScaleKind::Drift, offset),
        }
    }
}

#[test]
fn s1_a_click_near_the_base_value_gives_exactly_it() {
    let mut fixture = snapping_fixture("s1-click");
    for slider in SNAPPING {
        // (吸い付く範囲の中の距離, 外の距離)
        let (inside, outside) = match slider {
            Snapping::Volume | Snapping::Pan => (3.9, 4.5),
            Snapping::Modulation | Snapping::Drift => (4.0, 5.0),
        };
        for offset in [inside, -inside] {
            fixture.set_away_from_base(slider);
            let pos = fixture.snap_pos(slider, offset);
            fixture.click_at(pos);
            assert_eq!(
                fixture.snapping_value(slider),
                slider.base(),
                "{slider:?}: {offset} px は吸い付く"
            );
        }
        for offset in [outside, -outside] {
            fixture.set_away_from_base(slider);
            let pos = fixture.snap_pos(slider, offset);
            fixture.click_at(pos);
            let value = fixture.snapping_value(slider);
            assert!(
                if offset > 0.0 {
                    value > slider.base()
                } else {
                    value < slider.base()
                },
                "{slider:?}: {offset} px は吸い付かない: {value}"
            );
        }
    }
}

#[test]
fn s1_a_drag_snaps_inside_and_follows_the_pointer_outside() {
    let mut fixture = snapping_fixture("s1-drag");
    for slider in [Snapping::Volume, Snapping::Modulation] {
        fixture.set_away_from_base(slider);
        let history = fixture.history();
        // 音量は -30 dB の位置、揺れは 50% の位置で押す
        let start = match slider {
            Snapping::Volume => fixture.volume_slider_at(volume_ratio(-30.0)),
            _ => fixture.scale_slider_at(NoteScaleKind::Modulation, 50.0),
        };
        fixture.press_with(start, NONE);
        for (offset, snapped) in [(3.0, true), (-10.0, false), (-3.0, true)] {
            let pos = fixture.snap_pos(slider, offset);
            fixture.move_to(pos);
            assert_eq!(
                fixture.snapping_value(slider) == slider.base(),
                snapped,
                "{slider:?}: {offset} px へ動かした値 {}",
                fixture.snapping_value(slider)
            );
        }
        let end = fixture.snap_pos(slider, -3.0);
        fixture.release_with(end, NONE);
        fixture.harness.run();
        assert_eq!(fixture.snapping_value(slider), slider.base(), "{slider:?}");
        assert_eq!(fixture.history(), history + 1, "{slider:?}: 1 回分");
        fixture.ctrl_z();
        assert_eq!(fixture.snapping_value(slider), slider.away(), "{slider:?}");
        assert_eq!(fixture.history(), history, "{slider:?}");
    }
}

#[test]
fn s3_a_narrow_pane_still_reaches_the_maximum_volume() {
    let mut fixture = Fixture::new("s3-narrow");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    let (x0, x1) = fixture.app().volume_slider_range();
    // 最小の幅でも 0 dB と右端の間は 4 px より長い。 4 px より短い場合の右端の優先は、`inspector.rs` の
    // 単体テスト (`SliderKind::command`) が確かめる
    assert!((x1 - x0) * 6.0 / 66.0 > 4.0, "範囲 {x0}〜{x1}");
    let y = fixture.volume_slider_at(1.0).y;
    for x in [x1, x1 + 1.0] {
        let track = fixture.track_id(0);
        fixture
            .session_mut()
            .apply(Command::SetVolume { track, db: -12.0 });
        fixture.harness.run();
        fixture.click_at(Pos2::new(x, y));
        assert_eq!(fixture.track_at(0).volume_db, 6.0, "x = {x}");
    }
}

#[test]
fn s4_alt_turns_the_snap_off_for_clicks_and_drags() {
    let mut fixture = snapping_fixture("s4-alt");
    for slider in SNAPPING {
        // クリック
        fixture.set_away_from_base(slider);
        let near = fixture.snap_pos(slider, 3.0);
        fixture.hold(ALT);
        fixture.click_with(near, ALT);
        let value = fixture.snapping_value(slider);
        assert!(value > slider.base(), "{slider:?}: クリック {value}");
        fixture.hold(NONE);

        // ドラッグ
        fixture.set_away_from_base(slider);
        let far = fixture.snap_pos(slider, -30.0);
        fixture.hold(ALT);
        fixture.press_with(far, ALT);
        fixture.move_to(near);
        let value = fixture.snapping_value(slider);
        assert!(value > slider.base(), "{slider:?}: ドラッグの最中 {value}");
        fixture.release_with(near, ALT);
        fixture.harness.run();
        let value = fixture.snapping_value(slider);
        assert!(value > slider.base(), "{slider:?}: 離した後 {value}");
        fixture.hold(NONE);
    }
}

#[test]
fn s5_alt_during_a_drag_changes_the_value_without_moving_the_pointer() {
    let mut fixture = snapping_fixture("s5-drag");
    for slider in [Snapping::Volume, Snapping::Modulation] {
        fixture.set_away_from_base(slider);
        let history = fixture.history();
        let far = fixture.snap_pos(slider, -30.0);
        let near = fixture.snap_pos(slider, 3.0);
        fixture.press_with(far, NONE);
        fixture.move_to(near);
        assert_eq!(fixture.snapping_value(slider), slider.base(), "{slider:?}");
        fixture.hold(ALT);
        let value = fixture.snapping_value(slider);
        assert!(value > slider.base(), "{slider:?}: Alt を押した {value}");
        fixture.hold(NONE);
        assert_eq!(
            fixture.snapping_value(slider),
            slider.base(),
            "{slider:?}: Alt を離した"
        );
        fixture.release_with(near, NONE);
        fixture.hold(ALT);
        assert_eq!(
            fixture.snapping_value(slider),
            slider.base(),
            "{slider:?}: ボタンを離した後の Alt"
        );
        assert_eq!(fixture.history(), history + 1, "{slider:?}: 1 回分");
        fixture.hold(NONE);
    }
}

#[test]
fn s5_a_rail_click_uses_alt_at_the_release() {
    let mut fixture = snapping_fixture("s5-click");
    for slider in SNAPPING {
        // (a) Alt なしで押し、Alt を押して離す
        fixture.set_away_from_base(slider);
        let history = fixture.history();
        let near = fixture.snap_pos(slider, 3.0);
        fixture.press_with(near, NONE);
        fixture.hold(ALT);
        assert_eq!(fixture.snapping_value(slider), slider.away(), "{slider:?}");
        assert_eq!(fixture.history(), history, "{slider:?}");
        fixture.release_with(near, ALT);
        fixture.harness.run();
        let value = fixture.snapping_value(slider);
        assert!(value > slider.base(), "{slider:?}: (a) {value}");
        fixture.hold(NONE);

        // (b) Alt を押して押し、Alt を離してから離す
        fixture.set_away_from_base(slider);
        let history = fixture.history();
        fixture.hold(ALT);
        fixture.press_with(near, ALT);
        fixture.hold(NONE);
        assert_eq!(fixture.snapping_value(slider), slider.away(), "{slider:?}");
        assert_eq!(fixture.history(), history, "{slider:?}");
        fixture.release_with(near, NONE);
        fixture.harness.run();
        assert_eq!(
            fixture.snapping_value(slider),
            slider.base(),
            "{slider:?}: (b)"
        );
    }
}

#[test]
fn s5_alt_pressed_in_the_same_frame_after_the_release_is_ignored() {
    let mut fixture = snapping_fixture("s5-same-frame");
    for slider in SNAPPING {
        let near = fixture.snap_pos(slider, 3.0);
        // クリック
        fixture.set_away_from_base(slider);
        fixture.press_with(near, NONE);
        fixture.frame_with(vec![
            primary_button_with(near, false, NONE),
            egui::Event::ModifiersChanged(ALT),
        ]);
        assert_eq!(
            fixture.snapping_value(slider),
            slider.base(),
            "{slider:?}: クリック"
        );
        fixture.hold(NONE);

        // ドラッグ
        fixture.set_away_from_base(slider);
        let far = fixture.snap_pos(slider, -30.0);
        fixture.press_with(far, NONE);
        fixture.move_to(near);
        fixture.frame_with(vec![
            primary_button_with(near, false, NONE),
            egui::Event::ModifiersChanged(ALT),
        ]);
        assert_eq!(
            fixture.snapping_value(slider),
            slider.base(),
            "{slider:?}: ドラッグ"
        );
        fixture.hold(NONE);
    }
}

#[test]
fn s5_losing_the_focus_with_alt_commits_the_value_at_that_time() {
    let mut fixture = snapping_fixture("s5-focus");
    for slider in SNAPPING {
        fixture.set_away_from_base(slider);
        let history = fixture.history();
        let far = fixture.snap_pos(slider, -30.0);
        let near = fixture.snap_pos(slider, 3.0);
        fixture.hold(ALT);
        fixture.press_with(far, ALT);
        fixture.move_to(near);
        let dragged = fixture.snapping_value(slider);
        assert!(dragged > slider.base(), "{slider:?}: {dragged}");

        fixture.harness.event(egui::Event::WindowFocused(false));
        fixture.harness.run();
        assert!(!fixture.session().in_transaction(), "{slider:?}");
        assert_eq!(fixture.snapping_value(slider), dragged, "{slider:?}");
        assert_eq!(fixture.history(), history + 1, "{slider:?}");

        fixture.hold(ALT);
        fixture.hold(NONE);
        fixture.release_with(near, NONE);
        fixture.harness.run();
        assert_eq!(fixture.snapping_value(slider), dragged, "{slider:?}");
        assert_eq!(fixture.history(), history + 1, "{slider:?}");
    }
}

#[test]
fn s6_the_volume_field_accepts_values_next_to_the_base() {
    let mut fixture = Fixture::new("s6-field");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    for (text, db) in [("0.1", 0.1), ("-0.1", -0.1)] {
        fixture.enter_text("音量", text);
        assert_eq!(fixture.track_at(0).volume_db, db, "{text}");
    }
}

#[test]
fn s7_a_click_or_drag_that_keeps_the_base_value_pushes_no_history() {
    let mut fixture = Fixture::new("s7-same");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    let history = fixture.history();
    let pos = fixture.snap_pos(Snapping::Volume, 3.0);
    fixture.click_at(pos);
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);

    // 範囲の中だけのドラッグ (6 px 動くので、クリックではなくドラッグになる)
    let end = fixture.snap_pos(Snapping::Volume, -3.0);
    fixture.press_with(pos, NONE);
    fixture.move_to(end);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    fixture.release_with(end, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);
}

// ---- H5: スライダーのドラッグ ----

#[test]
fn h5_dragging_the_volume_slider_is_one_history_and_follows_the_pointer() {
    let mut fixture = Fixture::new("i-h5");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let start = fixture.volume_slider_at(volume_ratio(0.0));
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    for target in [-3.0, -6.0, -9.0, -12.0, -15.0_f32] {
        let pos = fixture.volume_slider_at(volume_ratio(target));
        fixture.harness.hover_at(pos);
        fixture.harness.run();
        let volume = fixture.track_at(0).volume_db;
        assert!(
            (volume - f64::from(target)).abs() <= 0.5,
            "{target} dB の x を通る間の音量: {volume}"
        );
        assert_eq!(fixture.history(), history, "ドラッグの最中は履歴を積まない");
    }
    let end = fixture.volume_slider_at(volume_ratio(-15.0));
    fixture.harness.drop_at(end);
    fixture.harness.run();
    assert_eq!(fixture.history(), history + 1);
    assert!((fixture.track_at(0).volume_db - -15.0).abs() <= 0.5);

    fixture.ctrl_z();
    assert_eq!(fixture.track_at(0).volume_db.to_bits(), 0.0_f64.to_bits());
    assert_eq!(fixture.history(), history);
}

#[test]
fn a_slider_press_with_three_pixels_is_a_click_and_with_four_pixels_is_a_drag() {
    let mut fixture = Fixture::new("i-slider-threshold");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let (x0, x1) = fixture.app().volume_slider_range();
    assert_eq!((x0, x1), (SLIDER_X0, SLIDER_X1), "スライダーの範囲");
    let start = fixture.volume_slider_at(0.5);

    // 3 px: クリック。 押した位置の値 (-27 dB) の 1 つの履歴
    fixture.drag(start, start + vec2(3.0, 0.0));
    assert!((fixture.track_at(0).volume_db - -27.0).abs() <= 0.01);
    assert_eq!(fixture.history(), history + 1);
    assert!(!fixture.session().in_transaction());

    // 4 px: ドラッグ。 離した位置の値の 1 つの履歴
    fixture.drag(start, start + vec2(4.0, 0.0));
    assert!((fixture.track_at(0).volume_db - SLIDER_FOUR_PX_DB).abs() <= 0.01);
    assert_eq!(fixture.history(), history + 2);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn losing_the_window_focus_before_a_slider_becomes_a_drag_applies_nothing() {
    let mut fixture = Fixture::new("i-slider-focus-early");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let start = fixture.volume_slider_at(0.5);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    fixture.hover(start + vec2(3.0, 0.0));

    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());

    // そのあとの動きと離すイベントは、何も変えない
    fixture.hover(start + vec2(20.0, 0.0));
    fixture.harness.drop_at(start + vec2(20.0, 0.0));
    fixture.harness.run();
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());
}

#[test]
fn a_slider_drag_tries_to_begin_only_once() {
    let mut fixture = Fixture::new("i-slider-once");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let start = fixture.volume_slider_at(volume_ratio(0.0));
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    // 押したまま、Ctrl+Z でトラックの追加が取り消される。 そのあとの最初の動きで、始められずに終わる
    fixture.ctrl_z();
    assert_eq!(fixture.track_count(), 0);
    fixture.hover(start + vec2(8.0, 0.0));
    assert!(!fixture.session().in_transaction());

    // Ctrl+Y でトラックが戻っても、始め直さない
    fixture.ctrl_y();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.history(), history);
    fixture.hover(start + vec2(18.0, 0.0));
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(start + vec2(18.0, 0.0));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);
}

#[test]
fn losing_the_window_focus_commits_a_slider_drag() {
    let mut fixture = Fixture::new("i-focus-slider");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let start = fixture.volume_slider_at(volume_ratio(0.0));
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    let moved = fixture.volume_slider_at(volume_ratio(-15.0));
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    // 離すイベントが来ないまま、ウィンドウがフォーカスを失う
    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    assert!((fixture.track_at(0).volume_db - -15.0).abs() <= 0.5);
}

/// 音量のスライダーを範囲の左端で押し、範囲の 0.25 の位置 (-43.5 dB) まで動かして離さない。
/// そこから離さずに、範囲の 0.75 の位置 (-10.5 dB) を押し直して、その位置を返す。
fn press_the_volume_slider_again_during_a_drag(fixture: &mut Fixture) -> Pos2 {
    let start = fixture.volume_slider_at(0.0);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    let moved = fixture.volume_slider_at(0.25);
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert!((fixture.track_at(0).volume_db - -43.5).abs() <= 0.01);

    // 離す出来事なしに、動きを挟まずに押すイベントだけを届ける
    let again = fixture.volume_slider_at(0.75);
    fixture.frame_with(vec![primary_button(again, true)]);
    fixture.harness.run();
    again
}

#[test]
fn pressing_the_slider_again_during_a_drag_commits_the_drag_and_the_release_is_a_click() {
    let mut fixture = Fixture::new("i-slider-repress-click");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let again = press_the_volume_slider_again_during_a_drag(&mut fixture);

    // 前のドラッグは、その時点の値 (-43.5 dB) で 1 つの履歴になる
    assert!(!fixture.session().in_transaction());
    assert!((fixture.track_at(0).volume_db - -43.5).abs() <= 0.01);
    assert_eq!(fixture.history(), history + 1);

    // 動かさずに離すと、新しい押しのクリック。 押した位置の値 (-10.5 dB) の 1 つの履歴
    fixture.harness.drop_at(again);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert!((fixture.track_at(0).volume_db - -10.5).abs() <= 0.01);
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn pressing_the_slider_again_during_a_drag_commits_the_drag_and_the_next_drag_is_a_new_one() {
    let mut fixture = Fixture::new("i-slider-repress-drag");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let again = press_the_volume_slider_again_during_a_drag(&mut fixture);
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);

    // 30 px 動かして離すと、新しい押しのドラッグ。 離した位置の値 (4.0588 dB。 0 dB の吸い付く範囲の外) の 1 つの履歴
    let released = again + vec2(30.0, 0.0);
    fixture.harness.hover_at(released);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "新しいドラッグの最中");
    fixture.harness.drop_at(released);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert!((fixture.track_at(0).volume_db - 4.0588).abs() <= 0.01);
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn a_slider_drag_does_nothing_if_the_track_is_gone_before_the_first_move() {
    let mut fixture = Fixture::new("i-slider-gone");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    assert_eq!(fixture.track_count(), 1);
    let history = fixture.history();
    // 音量のスライダーを押したまま、Ctrl+Z でトラックの追加が取り消される
    let start = fixture.volume_slider_at(volume_ratio(0.0));
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    fixture.ctrl_z();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.history(), history - 1);

    let moved = start + egui::vec2(8.0, 0.0);
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(
        !fixture.session().in_transaction(),
        "ないトラックのドラッグは始まらない"
    );
    fixture.harness.drop_at(moved);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history - 1);

    fixture.ctrl_y();
    assert_eq!(fixture.track_count(), 1, "Redo が効く");
    assert_eq!(fixture.history(), history);
}

// ---- H6: 名前 ----

#[test]
fn h6_an_empty_name_is_rejected_and_a_name_is_applied() {
    let mut fixture = Fixture::new("i-h6");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    fixture.enter_text("名前", "");
    assert_eq!(fixture.track_at(0).name, "sine");
    assert_eq!(fixture.field_value("名前"), "sine");
    assert_eq!(fixture.history(), history);

    fixture.enter_text("名前", "a");
    assert_eq!(fixture.track_at(0).name, "a");
    assert_eq!(fixture.history(), history + 1);
}

// ---- H8: Undo/Redo と選択 ----

#[test]
fn h8_undoing_the_load_of_the_selected_track_clears_the_selection() {
    let mut fixture = Fixture::new("i-h8");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    fixture.ctrl_z();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.app().selected_track(), None);
    assert!(fixture.inspector_has(NO_TRACK));
    fixture.ctrl_y();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.app().selected_track(), None, "選択は外れたまま");
    assert!(fixture.inspector_has(NO_TRACK));
}

// ---- H9: フォーカスを外したときの確定 ----

#[test]
fn h9_moving_the_focus_to_another_field_commits_the_typed_text() {
    let mut fixture = Fixture::new("i-h9");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    fixture.replace_text("名前", "bc");
    assert_eq!(fixture.track_at(0).name, "sine", "確定前");
    fixture.focus_field("音量");
    assert_eq!(fixture.track_at(0).name, "bc");
    assert_eq!(fixture.history(), history + 1);

    fixture.replace_text("音量", "-6");
    assert_eq!(fixture.track_at(0).volume_db, 0.0, "確定前");
    fixture.focus_field("名前");
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    assert_eq!(fixture.history(), history + 2);
}

// ---- H10: 欄の中の Ctrl+Z ----

#[test]
fn h10_ctrl_z_in_a_focused_field_undoes_the_typing_not_the_document() {
    let mut fixture = Fixture::new("i-h10");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    fixture.focus_field("名前");
    fixture.harness.key_press(Key::End);
    fixture.harness.run();
    fixture.field("名前").type_text("x");
    fixture.harness.run();
    assert_eq!(fixture.field_value("名前"), "sinex");

    fixture.ctrl_z();
    assert_eq!(
        fixture.field_value("名前"),
        "sine",
        "書き足した x が取り消される"
    );
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.session().document().tracks().len(), 1);
    assert_eq!(fixture.track_at(0).name, "sine");
}

// ---- H11: 読めない文字列 ----

#[test]
fn h11_text_that_is_not_a_number_restores_the_display() {
    let mut fixture = Fixture::new("i-h11");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let track = fixture.track_id(0);
    fixture
        .session_mut()
        .apply(Command::SetVolume { track, db: -6.0 });
    fixture.harness.run();
    let history = fixture.history();

    fixture.enter_text("音量", "abc");
    assert_eq!(fixture.field_value("音量"), "-6.0");
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    fixture.enter_text("フェードイン", "abc");
    assert_eq!(fixture.field_value("フェードイン"), "0.000");
    assert_eq!(fixture.track_at(0).fade_in.0, 0);
    fixture.enter_text(OFFSET_SAMPLES, "");
    assert_eq!(fixture.field_value(OFFSET_SAMPLES), "0");
    assert_eq!(fixture.track_at(0).offset.0, 0);
    assert_eq!(fixture.history(), history);

    for text in ["NaN", "inf", "-Infinity"] {
        fixture.enter_text("音量", text);
        assert_eq!(fixture.field_value("音量"), "-6.0", "{text}");
        assert_eq!(fixture.track_at(0).volume_db, -6.0, "{text}");
        assert_eq!(fixture.history(), history, "{text}");
    }
}

#[test]
fn h11_vox_core_rejects_a_nan_volume_and_an_infinite_pan() {
    let mut fixture = Fixture::new("i-h11b");
    fixture.load_and_select("sine.wav", 44100, 100);
    let track = fixture.track_id(0);
    let history = fixture.history();
    assert!(!fixture.session_mut().apply(Command::SetVolume {
        track,
        db: f64::NAN
    }));
    assert!(!fixture.session_mut().apply(Command::SetPan {
        track,
        pan: f64::INFINITY
    }));
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.track_at(0).pan, 0.0);
}

// ---- H12: トランザクションの最中 ----

#[test]
fn h12_a_load_waits_for_the_transaction_and_undo_does_nothing_in_the_meantime() {
    let mut fixture = Fixture::stopping("i-h12");
    fixture.show_detail();
    let first = fixture.tmp.write("sine.wav", &l1_wav());
    // 1 つ目の読み込みは途中で止まるが、すぐ再開して完了させる
    fixture.start_load("歌ってみたボーカル", &first);
    fixture.stop(0).wait_arrived();
    fixture.stop(0).release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.history(), 1);

    let second = fixture.tmp.write("sine2.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &second);
    fixture.stop(1).wait_arrived();
    fixture.click_row(0);
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().begin_transaction());
    fixture
        .session_mut()
        .update_transaction(Command::SetVolume { track, db: -6.0 });
    fixture.harness.run();
    assert_eq!(fixture.field_value("音量"), "-6.0");

    // (a) Ctrl+Z (b) 「編集」>「元に戻す」
    fixture.ctrl_z();
    assert_eq!(fixture.history(), 1);
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.history(), 1);
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    assert_eq!(fixture.field_value("音量"), "-6.0");
    assert!(fixture.session().in_transaction());

    // (c) 読み込みのジョブを完了させる: 追加はまだ適用しない
    fixture.stop(1).release();
    fixture.wait_jobs();
    assert_eq!(fixture.track_count(), 1);
    assert!(
        fixture
            .harness
            .query_by_label_contains("読み込み中: ")
            .is_none()
    );

    // (d) commit: ドラッグの commit → トラックの追加の順に履歴が積まれる
    fixture.session_mut().commit_transaction();
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 2);
    assert_eq!(fixture.history(), 3);
    assert!(fixture.session_mut().undo());
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    assert!(fixture.session_mut().undo());
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
}

// ---- H14: 変わっていない文字列は確定しない ----

#[test]
fn h14_an_unchanged_text_does_not_become_a_command() {
    let mut fixture = Fixture::new("i-h14");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let track = fixture.track_id(0);
    fixture
        .session_mut()
        .apply(Command::SetVolume { track, db: -6.04 });
    fixture.harness.run();
    assert_eq!(fixture.field_value("音量"), "-6.0");
    let history = fixture.history();

    // (a) 何も打たずに別の欄をクリックする
    fixture.focus_field("音量");
    fixture.focus_field("フェードイン");
    assert_eq!(fixture.track_at(0).volume_db, -6.04);
    assert_eq!(fixture.history(), history);

    // (b) 何も打たずに Enter を押す
    fixture.focus_field("音量");
    fixture.press_enter();
    assert_eq!(fixture.track_at(0).volume_db, -6.04);
    assert_eq!(fixture.history(), history);

    // (c) 末尾の 0 を消して 0 を打ち直す (表示は同じ)
    fixture.focus_field("音量");
    fixture.harness.key_press(Key::End);
    fixture.harness.run();
    fixture.harness.key_press(Key::Backspace);
    fixture.harness.run();
    fixture.field("音量").type_text("0");
    fixture.harness.run();
    assert_eq!(fixture.field_value("音量"), "-6.0");
    fixture.press_enter();
    assert_eq!(fixture.track_at(0).volume_db, -6.04);
    assert_eq!(fixture.history(), history);

    // (d) -6.1 に変える
    fixture.enter_text("音量", "-6.1");
    assert_eq!(fixture.track_at(0).volume_db, -6.1);
    assert_eq!(fixture.history(), history + 1);
}

// ---- H15: 数として読む文字列 ----

/// 音量 -6.0 のトラックの音量の欄に `text` を入れて Enter を押した結果 (音量、履歴の増えた数、欄の表示)。
fn volume_case(initial: f64, text: &str) -> (f64, usize, String) {
    let mut fixture = Fixture::new("i-h15");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let track = fixture.track_id(0);
    fixture
        .session_mut()
        .apply(Command::SetVolume { track, db: initial });
    fixture.harness.run();
    let history = fixture.history();
    fixture.enter_text("音量", text);
    (
        fixture.track_at(0).volume_db,
        fixture.history() - history,
        fixture.field_value("音量"),
    )
}

#[test]
fn h15_the_volume_field_reads_only_the_documented_number_formats() {
    // (a) 指数表記 (b) 前後の空白 (c) 先頭の + (d) 全角 (e) 桁区切り (f) 小数点で始まる
    assert_eq!(volume_case(-6.0, "1e3"), (-6.0, 0, "-6.0".to_string()));
    assert_eq!(volume_case(-6.0, " -6 "), (-6.0, 0, "-6.0".to_string()));
    assert_eq!(volume_case(-6.0, "+5"), (5.0, 1, "5.0".to_string()));
    assert_eq!(volume_case(-6.0, "１０"), (-6.0, 0, "-6.0".to_string()));
    assert_eq!(volume_case(-6.0, "1,000"), (-6.0, 0, "-6.0".to_string()));
    assert_eq!(volume_case(-6.0, ".5"), (0.5, 1, "0.5".to_string()));
}

#[test]
fn h15_the_samples_field_rounds_and_limits() {
    // 44100 Hz のトラックの開始位置のサンプル数の欄 (値 0)
    let cases = [
        ("441.5", 442),
        ("441.4", 441),
        ("-441.5", -442),
        ("99999999999999999999999", 158_760_000),
    ];
    for (text, expected) in cases {
        let mut fixture = Fixture::new("i-h15b");
        fixture.show_detail_with_room();
        fixture.load_and_select("sine.wav", 44100, 100);
        fixture.enter_text(OFFSET_SAMPLES, text);
        assert_eq!(fixture.track_at(0).offset.0, expected, "{text}");
    }
}

#[test]
fn h15_very_long_digit_strings_become_the_ends_of_the_range() {
    let long_positive = format!("1{}", "0".repeat(400));
    // (k) 音量: 正の無限大は上限
    assert_eq!(
        volume_case(-6.0, &long_positive),
        (6.0, 1, "6.0".to_string())
    );
    // (n) 音量 0.0 のトラックで負の無限大は下限
    let long_negative = format!("-1{}", "0".repeat(400));
    assert_eq!(
        volume_case(0.0, &long_negative),
        (-60.0, 1, "-60.0".to_string())
    );

    // (l) ミリ秒の欄の負の無限大 (m) 有限でも変換で無限大になる値
    let mut fixture = Fixture::new("i-h15c");
    fixture.show_detail_with_room();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    fixture.enter_text("開始位置", &format!("-{}", "9".repeat(400)));
    assert_eq!(fixture.track_at(0).offset.0, -158_760_000);
    assert_eq!(fixture.history(), history + 1);
    fixture.enter_text("開始位置", &format!("1{}", "0".repeat(305)));
    assert_eq!(fixture.track_at(0).offset.0, 158_760_000);
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn h15_negative_zero_is_zero_and_does_not_make_a_history() {
    // (o) 音量 0.0 のトラックに `-0`
    let mut fixture = Fixture::new("i-h15d");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    fixture.enter_text("音量", "-0");
    assert_eq!(
        fixture.track_at(0).volume_db.to_bits(),
        0x0000_0000_0000_0000
    );
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.field_value("音量"), "0.0");
}

// ---- H16: 別の行のクリックで確定 ----

#[test]
fn h16_clicking_another_row_commits_the_typed_text_to_the_track_that_was_selected() {
    let mut fixture = Fixture::new("i-h16");
    fixture.show_detail();
    for name in ["a.wav", "b.wav"] {
        let path = fixture.tmp.write(name, &l1_wav());
        fixture.load(&path);
    }
    assert_eq!(fixture.history(), 2);
    fixture.click_row(0);
    fixture.replace_text("名前", "bc");
    fixture.click_row(1);
    assert_eq!(fixture.track_at(0).name, "bc");
    assert_eq!(fixture.history(), 3);
    assert_eq!(fixture.track_at(1).name, "b");
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert_eq!(fixture.field_value("名前"), "b");
}

// ---- ウィンドウを閉じる ----

#[test]
fn closing_the_window_commits_the_typed_text_and_the_transaction() {
    let mut fixture = Fixture::new("i-close");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let track = fixture.track_id(0);
    let history = fixture.history();
    assert!(fixture.session_mut().begin_transaction());
    fixture
        .session_mut()
        .update_transaction(Command::SetVolume { track, db: -6.0 });
    fixture.replace_text("名前", "zz");
    assert_eq!(fixture.history(), history);

    fixture
        .harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    fixture.harness.step();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).volume_db, -6.0);
    assert_eq!(fixture.track_at(0).name, "zz");
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn closing_the_window_commits_a_slider_drag_and_ends_the_press() {
    let mut fixture = Fixture::new("i-close-slider");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let start = fixture.volume_slider_at(volume_ratio(0.0));
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    let moved = fixture.volume_slider_at(volume_ratio(-15.0));
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    // ボタンを押したまま、ウィンドウを閉じる要求が届く
    fixture.request_close();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    let committed = fixture.track_at(0).volume_db;
    assert!(
        (committed - -15.0).abs() <= 0.5,
        "その時点の値: {committed}"
    );

    // 押したまま動かしても、離しても、値を変えず履歴を積まない
    let later = fixture.volume_slider_at(volume_ratio(-3.0));
    fixture.harness.hover_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).volume_db, committed);
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn closing_the_window_before_a_slider_becomes_a_drag_applies_nothing() {
    let mut fixture = Fixture::new("i-close-slider-early");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let history = fixture.history();
    let start = fixture.volume_slider_at(0.5);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    fixture.hover(start + vec2(3.0, 0.0));
    fixture.request_close();

    // 押したまま 20 px 動かして離しても、クリックにもドラッグにもならない
    fixture.hover(start + vec2(20.0, 0.0));
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(start + vec2(20.0, 0.0));
    fixture.harness.run();
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().in_transaction());
}

// ---- ドキュメントの差し替え ----

#[test]
fn replacing_the_document_during_a_slider_drag_discards_it_and_leaves_the_new_document_alone() {
    let mut fixture = Fixture::new("i-replace-slider-drag");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let start = fixture.volume_slider_at(volume_ratio(0.0));
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    let moved = fixture.volume_slider_at(volume_ratio(-15.0));
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");

    fixture.replace_by_opening_a_project("sine.wav");
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).volume_db, 0.0, "新しいドキュメントの値");
    let history = fixture.history();

    // 押したまま動かしても、離しても、新しいドキュメントを変えない
    let later = moved + vec2(30.0, 0.0);
    fixture.harness.hover_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(later);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);
}

#[test]
fn replacing_the_document_before_a_slider_becomes_a_drag_leaves_the_new_document_alone() {
    let mut fixture = Fixture::new("i-replace-slider-press");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 44100, 100);
    let start = fixture.volume_slider_at(0.5);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    fixture.hover(start + vec2(3.0, 0.0));
    assert!(!fixture.session().in_transaction());

    fixture.replace_by_opening_a_project("sine.wav");
    let history = fixture.history();

    // 同じ識別子のトラックが新しいドキュメントにあっても、動かしてドラッグを始めない
    fixture.hover(start + vec2(20.0, 0.0));
    assert!(!fixture.session().in_transaction());
    fixture.harness.drop_at(start + vec2(20.0, 0.0));
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);
}

// ---- f003 の U10 (受け入れ条件 5): 本 feature で加えたメニュー項目とパネルを含む状態 ----

#[test]
fn u10_no_label_of_out_of_scope_features_in_the_edit_menu_and_the_inspector() {
    let mut fixture = Fixture::new("i-u10");
    fixture.show_detail();
    fixture.load_two();
    fixture.click_row(0);
    // ツールバーは B12 で確かめるため、ツールバーの外のノードだけを集める (インスペクターの部品を含む)。
    // 禁止語は、さらにガイドと下段を除いて探す (右ペインや下段に重なる浮動ウィンドウは走査する)。
    // ガイドは `エフェクトをかける` などの手順の題と ④ の文を出す。 ガイドの手順が無効であることは P8 で確かめる
    let mut labels = fixture.texts_outside_toolbar();
    let mut scanned = fixture.texts_to_scan_for_forbidden_words();
    fixture.click_menu("編集");
    labels.extend(fixture.texts_outside_toolbar());
    scanned.extend(fixture.texts_to_scan_for_forbidden_words());
    // 「トラックを削除」は「トラック」メニューに移った
    fixture.click_menu("編集");
    fixture.click_menu("トラック");
    labels.extend(fixture.texts_outside_toolbar());
    scanned.extend(fixture.texts_to_scan_for_forbidden_words());
    for expected in [
        "編集",
        "元に戻す",
        "やり直す",
        "トラックを削除",
        "名前",
        "音量",
        "パン",
        "フェードイン",
        "フェードアウト",
        "ミュート",
        "ソロ",
        "開始位置",
    ] {
        assert!(
            labels.iter().any(|l| l == expected),
            "「{expected}」を含む: {labels:?}"
        );
    }
    for word in [
        "書き出し",
        "エフェクト",
        "小節",
        "拍",
        "テンポ",
        "A/B",
        "左右",
        "ピッチ",
    ] {
        // 「拍に合わせる」(f142) は、「音符」の欄に置くチェックボックス
        assert!(
            !scanned
                .iter()
                .any(|l| l.contains(word) && l != "拍に合わせる"),
            "{word} を含むラベルがある: {scanned:?}"
        );
    }
}

// ---- 低い窓: インスペクターの縦のスクロール ----

/// ウィンドウの大きさ `size` で起動して、「詳細」を出す。
fn detail_at(label: &str, size: egui::Vec2) -> Fixture {
    let mut fixture = Fixture::launch(label, size, |_, _| {}, |_, _| {}, |app| app, None);
    fixture.show_detail();
    fixture
}

impl Fixture {
    /// インスペクターの見えている範囲 (右ペインの中身から、下の「音符」の欄と「自動補正」の欄を除いた部分)。
    fn inspector_view(&self) -> egui::Rect {
        let content = self.inspector_rect();
        let section = must(
            self.app().layout().auto_correction_section,
            "auto_correction_section",
        );
        egui::Rect::from_min_max(
            content.min,
            Pos2::new(content.right(), section.top() - NOTE_SECTION_HEIGHT),
        )
    }

    /// 名前が `label` の部品の位置。 見えている範囲の外にあっても返す。
    fn node_rect(&self, label: &str) -> egui::Rect {
        let node = self.harness.query_all_by_label(label).next();
        assert!(node.is_some(), "「{label}」が描かれている");
        node.map_or(egui::Rect::NOTHING, |node| node.rect())
    }

    /// インスペクターの上で、ホイールを `points` px 分回す (正は手前に回して、下の中身を出す向き)。
    fn wheel_inspector(&mut self, points: f32) {
        let pos = self.inspector_view().center();
        self.hover(pos);
        self.pixels(points, Modifiers::NONE);
    }

    /// `from` で押し、`to` まで 4 回に分けて動かして離す。 押す・動かす・離すは、別々の描画にする。
    fn drag_in_frames(&mut self, from: Pos2, to: Pos2) {
        self.harness.hover_at(from);
        self.harness.drag_at(from);
        self.harness.run();
        for step in 1..=4u8 {
            self.harness.hover_at(from.lerp(to, f32::from(step) / 4.0));
            self.harness.run();
        }
        self.harness.drop_at(to);
        self.harness.run();
    }
}

#[test]
fn the_start_offset_fields_are_reached_by_the_wheel_in_the_initial_window() {
    let mut fixture = detail_at("i-low-a", INITIAL_INNER_SIZE);
    fixture.load_and_select("a.wav", 44100, 100);
    let view = fixture.inspector_view();
    // 送る前は、見えている範囲の下にあって押せない
    for label in ["開始位置", OFFSET_SAMPLES] {
        let center = fixture.node_rect(label).center();
        assert!(center.y > view.bottom(), "{label} {center:?} {view:?}");
        fixture.click_at(center);
        assert!(
            !fixture.field(label).accesskit_node().is_focused(),
            "{label}"
        );
    }

    fixture.wheel_inspector(1000.0);
    for (label, text, samples) in [("開始位置", "10.000", 441), (OFFSET_SAMPLES, "882", 882)] {
        let rect = fixture.node_rect(label);
        assert!(view.contains_rect(rect), "{label} {rect:?} {view:?}");
        fixture.click_at(rect.center());
        assert!(
            fixture.field(label).accesskit_node().is_focused(),
            "{label}"
        );
        fixture.enter_text(label, text);
        assert_eq!(fixture.track_at(0).offset.0, samples, "{label}");
    }
}

#[test]
fn the_slider_hit_areas_follow_the_scroll_and_stay_in_the_visible_part() {
    // 高さ 671 px: 音量のスライダーが、上の端で半分隠れるところまで送れる (パンのスライダーは全部見える)。
    // 下の 2 つの欄が 43 px 高くなった (#417) 分を、628 px に足した
    let mut fixture = detail_at("i-low-b", vec2(1280.0, 671.0));
    fixture.load_and_select("a.wav", 44100, 100);
    let view = fixture.inspector_view();
    let before = fixture.node_rect("音量スライダー");

    fixture.wheel_inspector(before.center().y - view.top());
    let volume = fixture.node_rect("音量スライダー");
    assert!(
        volume.top() < view.top() && volume.bottom() > view.top(),
        "音量のスライダーが半分隠れている: {volume:?} {view:?}"
    );
    let hit = must_slider(fixture.app().layout().volume_slider, "volume_slider").rect;
    assert_eq!(hit, volume.intersect(view), "音量の当たり判定");
    let pan = fixture.node_rect("パンスライダー");
    let pan_hit = must_slider(fixture.app().layout().pan_slider, "pan_slider").rect;
    assert_eq!(pan_hit, pan, "パンの当たり判定");

    // 見えている部分を押すと値が変わる
    let pos = fixture.volume_slider_at(0.0);
    fixture.click_at(pos);
    assert_eq!(fixture.track_at(0).volume_db, -60.0);
    // 隠れた部分を押しても変わらない
    let history = fixture.history();
    let x = fixture.volume_slider_at(1.0).x;
    fixture.click_at(Pos2::new(x, view.top() - 3.0));
    assert_eq!(fixture.track_at(0).volume_db, -60.0);
    assert_eq!(fixture.history(), history);
}

#[test]
fn selecting_another_track_shows_the_inspector_from_the_top() {
    let mut fixture = detail_at("i-low-c", INITIAL_INNER_SIZE);
    fixture.load_two();
    fixture.click_row(0);
    let top = fixture.node_rect("名前");

    fixture.wheel_inspector(1000.0);
    let scrolled = fixture.node_rect("名前");
    assert!(scrolled.top() < top.top(), "{scrolled:?} {top:?}");
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert_eq!(fixture.node_rect("名前"), top);
}

#[test]
fn dragging_does_not_scroll_the_inspector() {
    let mut fixture = detail_at("i-low-d", INITIAL_INNER_SIZE);
    fixture.load_and_select("a.wav", 44100, 100);
    let top = fixture.node_rect("名前");
    fixture.wheel_inspector(30.0);
    let scrolled = fixture.node_rect("名前");
    assert!(scrolled.top() < top.top(), "{scrolled:?} {top:?}");

    // 音量のスライダーのドラッグ
    let from = fixture.volume_slider_at(0.5);
    fixture.drag_in_frames(from, from + vec2(20.0, -60.0));
    assert_eq!(fixture.node_rect("名前"), scrolled, "スライダー");
    // 部品のない所 (入力欄の右の余白) のドラッグ
    let view = fixture.inspector_view();
    let from = Pos2::new(view.right() - 40.0, view.center().y);
    fixture.drag_in_frames(from, from + vec2(0.0, -60.0));
    assert_eq!(fixture.node_rect("名前"), scrolled, "余白の上向き");
    fixture.drag_in_frames(from, from + vec2(0.0, 60.0));
    assert_eq!(fixture.node_rect("名前"), scrolled, "余白の下向き");
}

#[test]
fn dragging_the_scroll_bar_scrolls_the_inspector() {
    let mut fixture = detail_at("i-low-f", INITIAL_INNER_SIZE);
    fixture.load_and_select("a.wav", 44100, 100);
    let view = fixture.inspector_view();
    let top = fixture.node_rect("名前");

    let from = Pos2::new(view.right() - 5.0, view.top() + 20.0);
    fixture.hover(from);
    fixture.drag_in_frames(from, from + vec2(0.0, 150.0));
    let scrolled = fixture.node_rect("名前");
    assert!(scrolled.top() < top.top(), "{scrolled:?} {top:?}");
    assert!(view.contains_rect(fixture.node_rect(OFFSET_SAMPLES)));
}

#[test]
fn a_field_scrolled_out_of_view_keeps_the_text_being_typed() {
    let mut fixture = detail_at("i-low-e", INITIAL_INNER_SIZE);
    fixture.load_and_select("a.wav", 44100, 100);
    let name = fixture.track_at(0).name.clone();
    let history = fixture.history();
    fixture.replace_text("名前", "abc");

    fixture.wheel_inspector(1000.0);
    let view = fixture.inspector_view();
    let hidden = fixture.node_rect("名前");
    assert!(hidden.bottom() < view.top(), "{hidden:?} {view:?}");
    assert_eq!(fixture.track_at(0).name, name, "まだ確定しない");
    assert_eq!(fixture.history(), history);

    fixture.harness.event(egui::Event::Text("d".to_string()));
    fixture.harness.run();
    fixture.press_enter();
    assert_eq!(fixture.track_at(0).name, "abcd");
    assert_eq!(fixture.history(), history + 1);
}

// ---- f189 R5・R6: 「詳細」の 6 つのスライダー ----

/// 「詳細」の 6 つのスライダーの読み上げの名前。
const DETAIL_SLIDERS: [&str; 6] = [
    "音量スライダー",
    "パンスライダー",
    "揺れ",
    "ふらつき",
    "補正率",
    "タイミングの強さ",
];

/// 画面の条件 (1280x720) の幅で、音符 A を選んだ「詳細」。 6 つのスライダーがすべて見えるように、高さは
/// `DETAIL_EXTRA_HEIGHT` だけ高くする (1280x720 では、上のスライダーはインスペクターの中でスクロールして使う)。
fn detail_sliders_fixture(label: &str, pixels_per_point: f32) -> Fixture {
    let mut fixture = screen_fixture(label, pixels_per_point);
    fixture.load_and_select("cover.wav", 48000, 480_000);
    fixture.install_analysis(vec![note_a(), note_b(), note_c()], None);
    fixture.show_detail_with_room();
    fixture.select_notes_for_scale(&[1], Some(1));
    fixture.harness.remove_cursor();
    fixture.harness.run();
    fixture
}

fn detail_slider_rect(fixture: &Fixture, name: &str) -> Rect {
    must_part(fixture.side_part(Role::Slider, name)).0
}

/// 6 つのスライダーが、`ratios` (`DETAIL_SLIDERS` の順) の位置に同じ見た目で描かれ、つまみと影が切れないこと。
#[track_caller]
fn assert_detail_sliders(fixture: &Fixture, ratios: [f32; 6], what: &str) {
    let shapes = fixture.shapes();
    let clipped = fixture.clipped_shapes();
    for (name, ratio) in DETAIL_SLIDERS.into_iter().zip(ratios) {
        let rect = detail_slider_rect(fixture, name);
        let what = format!("{what} の「{name}」");
        assert!((rect.height() - 24.0).abs() < 0.05, "{what}: {rect:?}");
        let knob = assert_slider_look(
            &shapes,
            rect,
            ratio,
            SLIDER_ENABLED,
            name == "パンスライダー",
            false,
            &what,
        );
        assert_knob_not_clipped(&clipped, knob, &what);
    }
}

#[test]
fn r5_the_six_sliders_in_the_detail_share_one_look() {
    for pixels_per_point in SCALES {
        let fixture = detail_sliders_fixture("r5-look", pixels_per_point);
        // 音量 0 dB、パン中央、揺れとふらつき 100%、補正率 50%、タイミングの強さ 50%
        assert_detail_sliders(
            &fixture,
            [60.0 / 66.0, 0.5, 0.5, 0.5, 0.5, 0.5],
            &format!("表示倍率 {pixels_per_point}"),
        );
    }
}

#[test]
fn r5_the_knobs_and_shadows_are_not_clipped_at_the_ends_and_the_center() {
    for pixels_per_point in SCALES {
        let mut fixture = detail_sliders_fixture("r5-clip", pixels_per_point);
        let track = fixture.track_id(0);
        for (db, pan, scale, percent, ratio) in [
            (-60.0, -1.0, 0.0, 0.0, 0.0),
            (-27.0, 0.0, 1.0, 50.0, 0.5),
            (6.0, 1.0, 2.0, 100.0, 1.0),
        ] {
            let session = fixture.session_mut();
            session.apply(Command::SetVolume { track, db });
            session.apply(Command::SetPan { track, pan });
            for kind in [NoteScaleKind::Modulation, NoteScaleKind::Drift] {
                session.apply(Command::SetNoteScale {
                    track,
                    kind,
                    notes: vec![NoteId(1)],
                    scale,
                });
            }
            for name in ["補正率", "タイミングの強さ"] {
                let node = fixture.side_node(Role::Slider, name);
                assert!(node.is_some(), "{name}");
                if let Some(node) = node {
                    node.set_value_accesskit(percent);
                }
            }
            fixture.harness.run();
            assert_detail_sliders(
                &fixture,
                [ratio; 6],
                &format!("表示倍率 {pixels_per_point}、割合 {ratio}"),
            );
        }
    }
}

#[test]
fn r6_pressing_beyond_the_ends_of_the_rail_gives_the_minimum_and_the_maximum() {
    let mut fixture = detail_sliders_fixture("r6-ends", 1.0);
    // つまみの中心が動く範囲の外で、部品の中の位置
    for (right_end, volume, pan, scale) in [(false, -60.0, -1.0, 0.0), (true, 6.0, 1.0, 2.0)] {
        for name in ["音量スライダー", "パンスライダー", "揺れ", "ふらつき"] {
            let rect = detail_slider_rect(&fixture, name);
            let x = if right_end {
                rect.right() - 1.0
            } else {
                rect.left() + 1.0
            };
            fixture.click_at(Pos2::new(x, rect.center().y));
        }
        let track = fixture.track_at(0);
        assert_eq!((track.volume_db, track.pan), (volume, pan));
        let note = fixture.scale_note(1);
        assert_eq!(
            (note.modulation_scale.manual, note.drift_scale.manual),
            (Some(scale), Some(scale))
        );
    }
    // 右端まで押した後に中央を押すと、パンは中央に戻る
    let center = fixture.pan_slider_at(0.5);
    fixture.click_at(center);
    assert_eq!(fixture.track_at(0).pan, 0.0);
}
