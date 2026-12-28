//! 中央の領域の配置 (上段・下段・右ペイン) と下段のタブの画面のテスト (feature doc f022 の `### 領域の配置`・
//! `### 下段のタブ`、検証項目 P1〜P4)。
//!
//! 期待値は feature doc の表の literal。 ウィンドウの大きさは `Fixture` の既定 (表示の高さ 400 px になる大きさ)。

use egui::accesskit::{Role, Toggled};

use super::project::{cannot_open_message, edit_project, json_field, make_project, set_value};
use super::*;
use crate::guide::GuideStage;
use crate::lower_pane::LowerTab;
use crate::side_pane::SidePaneMode;
use crate::theme;

/// トラックを選んでいないときの、インスペクターの文。
const NO_TRACK: &str = "トラックを選んでください";

/// `Fixture` の既定の大きさ (表示の高さ 400 px になる大きさ) での、上段の高さ (px)。 時間ルーラー 30 px + 表示の
/// 高さ 400 px + 横スクロールバー 16 px。 行の高さ (ルーラー 30 px、スクロールバー 16 px) は固定の値で、フォントに
/// 依存しない。
const DEFAULT_UPPER_HEIGHT: f64 = 446.0;
/// `Fixture` の既定の大きさでの、下段の高さ (px。 タブの見出しを含む)。 `Fixture` の準備が上段の元の高さを与えて作る値で、
/// 直す前の書体の、メニューバーを 28 px にする前の最初の描画の左の列の高さ (705 px) の 0.6 倍である。 準備で与えるので、書体の行の高さ (Segoe UI を
/// 読めればその書体で、読めなければ標準の書体で決まる) に依存しない。
const DEFAULT_LOWER_HEIGHT: f64 = 423.0;
/// `Fixture` の既定の大きさでの、左の列と右ペインの高さ (px)。 上段 + 下段。 どちらも準備で与える値なので、書体の
/// 行の高さに依存しない。
const DEFAULT_COLUMN_HEIGHT: f64 = 869.0;

impl Fixture {
    /// 下段の境界をつかむ場所の中心。
    fn lower_handle_center(&self) -> Pos2 {
        must(self.app().layout().lower_handle, "lower_handle").center()
    }

    /// 上段の高さ (px)。
    fn upper_height(&self) -> f64 {
        f64::from(must(self.app().layout().upper, "upper").height())
    }

    /// 下段の高さ (px)。 タブの見出しを含む。
    fn lower_height_px(&self) -> f64 {
        f64::from(must(self.app().layout().lower, "lower").height())
    }

    /// 右ペインを「詳細」に切り替える (「詳細」を押して 1 回描く)。
    pub(super) fn show_detail(&mut self) {
        self.click_button("詳細");
    }

    /// `from` で押し、1 フレームごとに `to` へ動かして離す (押す・動かす・離すを別のフレームにする)。
    fn drag_frame_by_frame(&mut self, from: Pos2, to: Pos2) {
        // 押してから離すまでの描画は 1 回ずつ (`run` は何回も描画し、egui のクリックの長さの上限 (0.8 秒) を越える)。
        // 離すイベントのあとに `PointerGone` も送らない (egui は、ポインターのない描画の押下をクリックと数えない)
        self.harness.hover_at(from);
        self.frame_with(vec![primary_button(from, true)]);
        self.harness.hover_at(to);
        self.harness.step();
        self.frame_with(vec![primary_button(to, false)]);
        self.harness.run();
    }

    /// ボタン `label` を、ポインターを動かさずに押す (読み上げ・キーボードによる押下と同じ、ポインターを使わない経路)。
    pub(super) fn press_button_without_pointer(&mut self, label: &str) {
        let button = self.query_part(Role::Button, label);
        assert!(button.is_some(), "「{label}」のボタンが表示されている");
        if let Some(button) = button {
            button.click_accesskit();
        }
        self.harness.run();
    }

    /// 「表示」>「パネル」のチェック付きの項目 `item` を切り替える。
    fn toggle_view_item(&mut self, item: &str) {
        self.toggle_panel(item);
    }

    /// 下段の見出し `label` のボタンの、読み上げの選択の状態。
    fn tab_toggled(&self, label: &str) -> Option<Toggled> {
        let node = self.harness.query_by_role_and_label(Role::Button, label);
        assert!(node.is_some(), "「{label}」の見出しが表示されている");
        node.and_then(|node| node.accesskit_node().toggled())
    }

    /// 下段の中身の領域 (見出しの行より下) にある、文字・ボタンの読み上げのノードの文言と、描いた文字。
    fn lower_content_texts(&self) -> Vec<String> {
        let lower = must(self.app().layout().lower, "lower");
        let tabs = must(self.app().layout().lower_tabs, "lower_tabs");
        let content = egui::Rect::from_min_max(egui::pos2(lower.left(), tabs.bottom()), lower.max);
        let mut texts: Vec<String> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                node.accesskit_node().bounding_box().is_some()
                    && content.contains(node.rect().center())
            })
            .filter(|node| {
                let access = node.accesskit_node();
                node_text(node).is_some()
                    || matches!(
                        access.role(),
                        Role::Button
                            | Role::CheckBox
                            | Role::ComboBox
                            | Role::Label
                            | Role::TextInput
                            | Role::Slider
                    )
            })
            .map(|node| node_text(&node).unwrap_or_else(|| "(名前なしの部品)".to_string()))
            .collect();
        texts.extend(self.painted_texts_in(content));
        texts
    }
}

// ---- P1: 領域の配置 ----

#[test]
fn p1_upper_lower_and_side_pane_are_arranged() {
    let fixture = Fixture::new("p1");
    let layout = fixture.app().layout();
    let toolbar = must(layout.toolbar, "toolbar");
    let status = must(layout.status, "status");
    let upper = must(layout.upper, "upper");
    let lower = must(layout.lower, "lower");
    let side = must(layout.side_pane, "side_pane");

    assert_close(
        f64::from(upper.top()),
        f64::from(toolbar.bottom()),
        "上段の上端 = ツールバーの下端",
    );
    assert_close(
        f64::from(upper.bottom()),
        f64::from(lower.top()),
        "上段の下端 = 下段の上端",
    );
    assert_close(
        f64::from(lower.bottom()),
        f64::from(status.top()),
        "下段の下端 = ステータス表示の上端",
    );
    assert_close(
        f64::from(side.top()),
        f64::from(upper.top()),
        "右ペインの上端 = 上段の上端",
    );
    assert_close(
        f64::from(side.bottom()),
        f64::from(lower.bottom()),
        "右ペインの下端 = 下段の下端",
    );
    assert_close(
        f64::from(side.left()),
        f64::from(upper.right()),
        "右ペインの左端 = 上段の右端",
    );
    assert_close(
        f64::from(side.left()),
        f64::from(lower.right()),
        "右ペインの左端 = 下段の右端",
    );
    assert_close(f64::from(upper.left()), f64::from(lower.left()), "左端");
    // 右ペインの幅は 280 px (Phase 1 のインスペクターの既定の幅)
    assert_close(f64::from(side.width()), 280.0, "右ペインの幅");
    // 既定の高さ: 下段は左の列の 0.6 倍 (最初の描画で決まる)、上段は残り
    assert_close(
        f64::from(upper.height()),
        DEFAULT_UPPER_HEIGHT,
        "上段の高さ",
    );
    assert_close(
        f64::from(lower.height()),
        DEFAULT_LOWER_HEIGHT,
        "下段の高さ",
    );
    assert_close(
        f64::from(side.height()),
        DEFAULT_COLUMN_HEIGHT,
        "右ペインの高さ",
    );

    // 隠すと、上段と下段が右ペインのあった幅まで広がる
    let side_right = side.right();
    let mut fixture = fixture;
    fixture.toggle_view_item("右ペイン");
    let layout = fixture.app().layout();
    assert!(layout.side_pane.is_none(), "右ペインを隠した");
    let upper = must(layout.upper, "upper");
    let lower = must(layout.lower, "lower");
    assert_close(
        f64::from(upper.right()),
        f64::from(side_right),
        "上段の右端 = 隠す前の右ペインの右端",
    );
    assert_close(
        f64::from(lower.right()),
        f64::from(side_right),
        "下段の右端 = 隠す前の右ペインの右端",
    );
}

// ---- P2: 「ボーカル編集」の右の領域の x ----

#[test]
fn p2_vocal_editor_area_matches_the_timeline_x() {
    let mut fixture = Fixture::new("p2");
    let same_x = |fixture: &Fixture, what: &str| {
        let layout = fixture.app().layout();
        let area = must(layout.vocal_editor_area, "vocal_editor_area");
        let timeline = must(layout.timeline, "timeline");
        assert_close(
            f64::from(area.left()),
            f64::from(timeline.left()),
            &format!("{what}: 左端"),
        );
        assert_close(
            f64::from(area.right()),
            f64::from(timeline.right()),
            &format!("{what}: 右端"),
        );
    };
    same_x(&fixture, "起動直後");
    // 中身の領域は、下段の見出しの行の下から下段の下端まで。 右の領域は、そのうち音符の領域で、下端は
    // 声の大きさのグラフの欄 (高さ 57 px) の上端
    let layout = fixture.app().layout().clone();
    let area = must(layout.vocal_editor_area, "vocal_editor_area");
    assert_close(
        f64::from(area.top()),
        f64::from(must(layout.lower_tabs, "lower_tabs").bottom()),
        "右の領域の上端 = 見出しの行の下端",
    );
    assert_close(
        f64::from(area.bottom()),
        f64::from(must(layout.lower, "lower").bottom()) - 57.0,
        "右の領域の下端 = 下段の下端 − 欄の高さ 57 px",
    );

    // トラック一覧の境界を 100 px 右へドラッグした後
    let handle = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().track_list_width(), 300.0, "ドラッグ後の幅");
    same_x(&fixture, "幅を変えた後");

    // トラック一覧を隠した後 (左の列の幅 0。 左端は上段の左端)
    fixture.toggle_view_item("トラック一覧");
    same_x(&fixture, "隠した後");
    let layout = fixture.app().layout();
    assert_close(
        f64::from(must(layout.vocal_editor_area, "vocal_editor_area").left()),
        f64::from(must(layout.upper, "upper").left()),
        "隠した後の左端 = 上段の左端",
    );
}

// ---- P3: 境界のドラッグ ----

#[test]
fn p3_border_drag_changes_the_lower_height() {
    let mut fixture = Fixture::new("p3a");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 50.0));
    // 既定の高さ (423 px) から、上へ 50 px
    assert_close(fixture.lower_height_px(), 473.0, "上へ 50 px");
    assert_close(f64::from(fixture.app().lower_height()), 473.0, "値");
    assert_close(fixture.upper_height(), 396.0, "上段は 50 px 低くなる");
    // 上段と下段は隙間なく、左の列を分ける
    assert_close(
        fixture.upper_height() + fixture.lower_height_px(),
        f64::from(must(fixture.app().layout().side_pane, "side_pane").height()),
        "上段 + 下段 = 左の列の高さ",
    );
}

#[test]
fn p3_upper_stops_at_120() {
    // 既定の上段は 446 px。 上へ 325 px で 121 px、326 px で 120 px、327 px でも 120 px で止まる
    for (up, expected) in [
        (325.0_f32, 121.0),
        (326.0, 120.0),
        (327.0, 120.0),
        (386.0, 120.0),
    ] {
        let mut fixture = Fixture::new("p3b");
        let handle = fixture.lower_handle_center();
        fixture.drag(handle, handle - vec2(0.0, up));
        assert_close(
            fixture.upper_height(),
            expected,
            &format!("上へ {up} px: 上段"),
        );
    }
}

#[test]
fn p3_lower_stops_at_120() {
    // 既定の下段は 423 px。 下へ 302 px で 121 px、303 px で 120 px、304 px でも 120 px で止まる
    for (down, expected) in [
        (302.0_f32, 121.0),
        (303.0, 120.0),
        (304.0, 120.0),
        (363.0, 120.0),
    ] {
        let mut fixture = Fixture::new("p3c");
        let handle = fixture.lower_handle_center();
        fixture.drag(handle, handle + vec2(0.0, down));
        assert_close(
            fixture.lower_height_px(),
            expected,
            &format!("下へ {down} px: 下段"),
        );
    }
}

#[test]
fn p3_three_pixels_is_a_click_four_is_a_drag() {
    let mut fixture = Fixture::new("p3d");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 3.0));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT,
        "垂直に 3 px はクリック",
    );
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 4.0));
    assert_close(fixture.lower_height_px(), 427.0, "垂直に 4 px はドラッグ");
}

#[test]
fn p3_a_horizontal_move_does_not_start_the_drag() {
    let mut fixture = Fixture::new("p3e");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle + vec2(40.0, 0.0));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT,
        "水平の動きは測らない",
    );
}

#[test]
fn p3_focus_lost_ends_the_drag() {
    let mut fixture = Fixture::new("p3f");
    let from = fixture.lower_handle_center();
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    fixture.hover(from - vec2(0.0, 30.0));
    assert_close(fixture.lower_height_px(), 453.0, "動かした高さ");

    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert_close(fixture.lower_height_px(), 453.0, "その時点の高さのまま");

    // そのあとの動きと離すイベントは、高さを変えない
    fixture.hover(from - vec2(0.0, 60.0));
    assert_close(fixture.lower_height_px(), 453.0, "動きは高さを変えない");
    fixture.harness.drop_at(from - vec2(0.0, 60.0));
    fixture.harness.run();
    assert_close(fixture.lower_height_px(), 453.0, "離しは高さを変えない");
}

#[test]
fn p3_upper_height_change_reclamps_vertical_scroll() {
    // 10 トラック (レーンの高さの合計 960 px)、表示の高さ 400 px: 縦スクロール量の最大は 560 px (14 段)
    let mut fixture = Fixture::new("p3g");
    fixture.load_long_tracks(10);
    fixture.calibrate_default(Some(1000.0));
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(14.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 560.0);

    // 境界を 100 px 下へ: 上段が 100 px 高くなり、表示の高さは 500 px、最大は 460 px
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle + vec2(0.0, 100.0));
    assert_close(fixture.app().lanes_view_height(), 500.0, "表示の高さ");
    assert_eq!(fixture.app().vertical_scroll(), 460.0);
}

// ---- P4: 下段のタブ ----

#[test]
fn p4_tabs_switch_and_have_no_content() {
    let mut fixture = Fixture::new("p4");
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);
    assert_eq!(fixture.tab_toggled("ボーカル編集"), Some(Toggled::True));
    assert_eq!(fixture.tab_toggled("ミキサー"), Some(Toggled::False));
    assert_eq!(fixture.lower_content_texts(), Vec::<String>::new());

    fixture.click_button("ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
    assert_eq!(fixture.tab_toggled("ボーカル編集"), Some(Toggled::False));
    assert_eq!(fixture.tab_toggled("ミキサー"), Some(Toggled::True));
    assert_eq!(fixture.lower_content_texts(), Vec::<String>::new());
    // 「ミキサー」のときは、「ボーカル編集」の右の領域がない
    assert!(fixture.app().layout().vocal_editor_area.is_none());

    fixture.click_button("ボーカル編集");
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);
    assert!(fixture.app().layout().vocal_editor_area.is_some());
}

#[test]
fn p4_tab_row_is_34_px_high_at_the_top_of_the_lower_pane() {
    let fixture = Fixture::new("p4b");
    let layout = fixture.app().layout();
    let lower = must(layout.lower, "lower");
    let tabs = must(layout.lower_tabs, "lower_tabs");
    assert_close(f64::from(tabs.height()), 34.0, "見出しの行の高さ");
    assert_close(f64::from(tabs.top()), f64::from(lower.top()), "上端");
    assert_close(f64::from(tabs.left()), f64::from(lower.left()), "左端");
    assert_close(f64::from(tabs.right()), f64::from(lower.right()), "右端");
    // 境界をつかむ場所は 6 px、下段の上端の内側
    let handle = must(layout.lower_handle, "lower_handle");
    assert_close(f64::from(handle.height()), 6.0, "境界の太さ");
    assert_close(
        f64::from(handle.top()),
        f64::from(lower.top()),
        "境界の上端",
    );
    assert_close(
        f64::from(handle.left()),
        f64::from(lower.left()),
        "境界の左端",
    );
    assert_close(
        f64::from(handle.right()),
        f64::from(lower.right()),
        "境界の右端",
    );
}

#[test]
fn p4_selected_tab_has_an_accent_underline_and_its_text_color() {
    let mut fixture = Fixture::new("p4c");
    let tabs = must(fixture.app().layout().lower_tabs, "lower_tabs");
    // 強調の色の 2 px の線 (見出しの行の下端)
    let underlines = |fixture: &Fixture| -> Vec<egui::Rect> {
        fixture
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect)
                    if rect.fill == theme::ACCENT
                        && (rect.rect.bottom() - tabs.bottom()).abs() < 1e-3 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect()
    };
    let lines = underlines(&fixture);
    assert_eq!(
        lines.len(),
        1,
        "強調の線は選んでいる見出しの 1 本: {lines:?}"
    );
    assert_close(f64::from(lines[0].height()), 2.0, "線の太さ");
    let vocal = fixture.button_rect("ボーカル編集");
    assert_close(
        f64::from(lines[0].left()),
        f64::from(vocal.left()),
        "線の左端",
    );
    assert_close(
        f64::from(lines[0].right()),
        f64::from(vocal.right()),
        "線の右端",
    );

    // 文字の色: 選んでいるものは TEXT、ほかは WEAK_TEXT
    let text_color = |fixture: &Fixture, label: &str| -> Color32 {
        fixture
            .shapes()
            .into_iter()
            .find_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == label => {
                    text.galley.job.sections.first().map(|s| s.format.color)
                }
                _ => None,
            })
            .unwrap_or(Color32::TRANSPARENT)
    };
    assert_eq!(text_color(&fixture, "ボーカル編集"), theme::TEXT);
    assert_eq!(text_color(&fixture, "ミキサー"), theme::WEAK_TEXT);

    // 押したあとは、線も色も入れ替わる
    fixture.click_button("ミキサー");
    fixture.harness.run();
    let lines = underlines(&fixture);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let mixer = fixture.button_rect("ミキサー");
    assert_close(
        f64::from(lines[0].left()),
        f64::from(mixer.left()),
        "線の左端",
    );
    assert_eq!(text_color(&fixture, "ボーカル編集"), theme::WEAK_TEXT);
    assert_eq!(text_color(&fixture, "ミキサー"), theme::TEXT);
}

#[test]
fn p4_tab_buttons_do_not_overlap_the_border_handle() {
    let mut fixture = Fixture::new("p4e");
    let handle = must(fixture.app().layout().lower_handle, "lower_handle");
    // 見出しのボタンは、境界をつかむ場所 (下段の上端の 6 px) より下に置く。 行の高さは 34 px
    for label in ["ボーカル編集", "ミキサー"] {
        let button = fixture.button_rect(label);
        assert!(
            button.top() >= handle.bottom() - 1e-3,
            "「{label}」のボタンの上端 {} は境界の下端 {} 以上のはず",
            button.top(),
            handle.bottom()
        );
    }
    assert_close(
        f64::from(must(fixture.app().layout().lower_tabs, "lower_tabs").height()),
        34.0,
        "見出しの行の高さ",
    );

    // 「ミキサー」の見出しの x で、境界の上 (下段の上端から 3 px) を押して 5 px 上へ動かす:
    // 高さだけが変わり、タブは切り替わらない
    let mixer_x = fixture.button_rect("ミキサー").center().x;
    let press = Pos2::new(mixer_x, handle.center().y);
    fixture.drag(press, press - vec2(0.0, 5.0));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT + 5.0,
        "境界のドラッグで高さが変わる",
    );
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);

    // 見出しの上端のすぐ下 (下段の上端から 7 px) を押して 5 px 上へ動かす: 高さは変わらない
    let lower = must(fixture.app().layout().lower, "lower");
    let on_button = Pos2::new(mixer_x, lower.top() + 7.0);
    fixture.drag(on_button, on_button - vec2(0.0, 5.0));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT + 5.0,
        "見出しのボタンの上のドラッグは高さを変えない",
    );
}

#[test]
fn p4_press_in_the_border_band_and_release_on_a_button_only_drags_the_border() {
    // 下段を最小の高さ (120 px) にして、境界が動けないようにする (既定の 423 px から下へ 400 px)。 境界の帯の中 (下段の上端から 3 px) で押し、
    // 5 px 下の見出しのボタンの範囲 (上端から 8 px) で離す: 境界のドラッグだけが起き (高さは 120 px のまま)、
    // 見出しは押されない
    let mut fixture = Fixture::new("p4f");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle + vec2(0.0, 400.0));
    assert_close(fixture.lower_height_px(), 120.0, "最小の高さ");
    let lower = must(fixture.app().layout().lower, "lower");
    let mixer_x = fixture.button_rect("ミキサー").center().x;
    let press = Pos2::new(mixer_x, lower.top() + 3.0);
    fixture.drag_frame_by_frame(press, press + vec2(0.0, 5.0));
    assert_close(fixture.lower_height_px(), 120.0, "動けない境界");
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);

    // 境界の帯の上にポインターがあっても、ポインターを使わない押下 (キーボードなど) は見出しを押す
    let lower = must(fixture.app().layout().lower, "lower");
    fixture.hover(Pos2::new(mixer_x, lower.top() + 3.0));
    fixture.press_button_without_pointer("ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
}

#[test]
fn p4_the_border_can_be_grabbed_down_to_its_bottom_edge() {
    // つかむ場所の下端ちょうど (下段の上端から 6 px) を押して 5 px 上へ動かす: 高さが 5 px 増え、タブは切り替わらない
    let mut fixture = Fixture::new("p4g");
    let lower = must(fixture.app().layout().lower, "lower");
    let mixer_x = fixture.button_rect("ミキサー").center().x;
    let press = Pos2::new(mixer_x, lower.top() + 6.0);
    fixture.drag(press, press - vec2(0.0, 5.0));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT + 5.0,
        "下端ちょうどはつかめる",
    );
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);

    // そのすぐ外 (6.5 px) は見出しの上。 5 px 上へ動かしても高さは変わらず、見出しのクリックになる
    let mut fixture = Fixture::new("p4h");
    let lower = must(fixture.app().layout().lower, "lower");
    let mixer_x = fixture.button_rect("ミキサー").center().x;
    let press = Pos2::new(mixer_x, lower.top() + 6.5);
    fixture.drag(press, press - vec2(0.0, 5.0));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT,
        "すぐ外はつかめない",
    );
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);

    // すぐ外を動かさずに押して離すと、タブが切り替わる
    let mut fixture = Fixture::new("p4i");
    let lower = must(fixture.app().layout().lower, "lower");
    let mixer_x = fixture.button_rect("ミキサー").center().x;
    fixture.click_at(Pos2::new(mixer_x, lower.top() + 6.5));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT,
        "クリックは高さを変えない",
    );
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
}

#[test]
fn p4_the_contents_start_34_px_below_the_top_of_the_lower_pane_at_its_smallest() {
    // 下段を最小の高さ (120 px) にする
    let mut fixture = Fixture::new("p4j");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle + vec2(0.0, 400.0));
    assert_close(fixture.lower_height_px(), 120.0, "最小の高さ");

    // 「ボーカル編集」: 音符の領域 29 px、声の大きさの欄 57 px
    let layout = fixture.app().layout();
    let lower = must(layout.lower, "lower");
    let area = must(layout.vocal_editor_area, "vocal_editor_area");
    let graph = must(layout.loudness_graph, "loudness_graph");
    assert_close(f64::from(area.top() - lower.top()), 34.0, "中身の上端");
    assert_close(f64::from(area.height()), 29.0, "音符の領域の高さ");
    assert_close(f64::from(graph.height()), 57.0, "声の大きさの欄の高さ");

    // 「ミキサー」: 中身の背景の上端が下段の上端から 34 px
    fixture.click_button("ミキサー");
    let lower = must(fixture.app().layout().lower, "lower");
    let tops: Vec<f32> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| {
            shape.fill == theme::PANEL_BACKGROUND
                && shape.rect.left() == lower.left()
                && shape.rect.right() == lower.right()
                && shape.rect.bottom() == lower.bottom()
        })
        .map(|shape| shape.rect.top() - lower.top())
        .collect();
    assert_eq!(tops, [34.0], "「ミキサー」の中身の上端");
}

// ---- 下段の上のホイールと押す操作 ----

#[test]
fn lower_pane_ignores_wheel_and_press() {
    let mut fixture = Fixture::new("lp");
    fixture.load_long_tracks(3);
    fixture.calibrate_default(Some(1000.0));
    let lower = must(fixture.app().layout().lower, "lower");
    let tabs = must(fixture.app().layout().lower_tabs, "lower_tabs");
    // 見出しの行とタイムラインの x の範囲の、下段の中身の上
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let pos = Pos2::new(timeline.center().x, (tabs.bottom() + lower.bottom()) / 2.0);
    let view_start = fixture.app().viewport().start_sec;
    let vertical = fixture.app().vertical_scroll();
    let playhead = fixture.app().playhead();
    let selection = fixture.app().selection();
    let history = fixture.session().history_len();
    let axis = fixture.app().vocal_editor().axis;

    // マウスホイールは「ミキサー」のタブでは何もしない (「ボーカル編集」では縦横のスクロールと拡大・縮小をする)
    fixture.click_button("ミキサー");
    fixture.hover(pos);
    fixture.lines(10.0, NONE);
    fixture.lines(10.0, SHIFT);
    fixture.lines(-5.0, CTRL);
    fixture.pixels(300.0, NONE);
    assert_eq!(fixture.app().viewport().start_sec, view_start);
    assert_eq!(fixture.app().vertical_scroll(), vertical);
    assert_eq!(fixture.app().vocal_editor().axis, axis);
    fixture.click_button("ボーカル編集");
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);

    // 押す操作とドラッグは、どちらのタブでも何もしない
    fixture.hover(pos);
    fixture.click_at(pos);
    fixture.drag(pos, pos + vec2(80.0, 30.0));

    assert_eq!(fixture.app().viewport().start_sec, view_start);
    assert_eq!(fixture.app().vertical_scroll(), vertical);
    assert_eq!(fixture.app().playhead(), playhead);
    assert_eq!(fixture.app().selection(), selection);
    assert_eq!(fixture.session().history_len(), history);
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);
}

// ---- P5: 右ペインの「ガイド」と「詳細」 ----

#[test]
fn p5_guide_is_default_and_detail_shows_the_inspector() {
    let mut fixture = Fixture::new("p5");
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
    assert_eq!(fixture.tab_toggled("ガイド"), Some(Toggled::True));
    assert_eq!(fixture.tab_toggled("詳細"), Some(Toggled::False));
    assert_eq!(fixture.label_count(NO_TRACK), 0, "起動直後は出さない");
    assert!(fixture.app().layout().inspector.is_none());
    assert!(fixture.app().layout().guide.is_some());

    fixture.show_detail();
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Detail);
    assert_eq!(fixture.tab_toggled("ガイド"), Some(Toggled::False));
    assert_eq!(fixture.tab_toggled("詳細"), Some(Toggled::True));
    assert_eq!(fixture.label_count(NO_TRACK), 1, "「詳細」では出す");
    assert!(fixture.app().layout().inspector.is_some());
    assert!(fixture.app().layout().guide.is_none());
}

#[test]
fn p5_inspector_parts_are_shown_only_in_detail() {
    let mut fixture = Fixture::new("p5b");
    fixture.load_wav("a.wav", 44100, 100);
    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    // 「ガイド」: トラックを選んでいても、インスペクターの部品はない
    for label in ["名前", "音量"] {
        assert_eq!(
            fixture.label_count(label),
            0,
            "「ガイド」に「{label}」がない"
        );
    }
    fixture.show_detail();
    for label in ["名前", "音量"] {
        assert!(fixture.inspector_has(label), "「詳細」に「{label}」がある");
    }
    fixture.click_button("ガイド");
    for label in ["名前", "音量"] {
        assert_eq!(
            fixture.label_count(label),
            0,
            "「ガイド」に戻すと「{label}」がない"
        );
    }
}

#[test]
fn p5_the_mode_row_is_28_px_high_at_the_top_of_the_side_pane() {
    let fixture = Fixture::new("p5c");
    let layout = fixture.app().layout();
    let side = must(layout.side_pane, "side_pane");
    let tabs = must(layout.side_pane_tabs, "side_pane_tabs");
    assert_close(f64::from(tabs.height()), 28.0, "切り替えの行の高さ");
    assert_close(f64::from(tabs.top()), f64::from(side.top()), "上端");
    assert_close(f64::from(tabs.left()), f64::from(side.left()), "左端");
    assert_close(f64::from(tabs.right()), f64::from(side.right()), "右端");
    // 「ガイド」の領域は、切り替えの行より下
    let guide = must(layout.guide, "guide");
    assert_close(
        f64::from(guide.top()),
        f64::from(tabs.bottom()),
        "ガイドの上端",
    );
    assert_close(
        f64::from(guide.bottom()),
        f64::from(side.bottom()),
        "ガイドの下端",
    );
}

#[test]
fn p5_the_inspector_area_is_below_the_mode_row() {
    let mut fixture = Fixture::new("p5d");
    fixture.show_detail();
    let layout = fixture.app().layout();
    let tabs = must(layout.side_pane_tabs, "side_pane_tabs");
    let side = must(layout.side_pane, "side_pane");
    let inspector = must(layout.inspector, "inspector");
    assert_close(
        f64::from(inspector.top()),
        f64::from(tabs.bottom()),
        "インスペクターの上端 = 切り替えの行の下端",
    );
    assert_close(
        f64::from(inspector.bottom()),
        f64::from(side.bottom()),
        "インスペクターの下端",
    );
    assert_close(f64::from(inspector.left()), f64::from(side.left()), "左端");
    assert_close(
        f64::from(inspector.right()),
        f64::from(side.right()),
        "右端",
    );
}

#[test]
fn p5_mode_buttons_do_not_overlap_the_border_handle() {
    let mut fixture = Fixture::new("p5e");
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle");
    for label in ["ガイド", "詳細"] {
        let button = fixture.button_rect(label);
        assert!(
            button.left() >= handle.right() - 1e-3,
            "「{label}」のボタンの左端 {} は境界の右端 {} 以上のはず",
            button.left(),
            handle.right()
        );
    }
    // 境界の上 (左端から 3 px) で、行の高さの中ほどを押して 5 px 左へ動かす: 幅だけが変わり、切り替わらない
    let tabs = must(fixture.app().layout().side_pane_tabs, "side_pane_tabs");
    let press = Pos2::new(handle.center().x, tabs.center().y);
    fixture.drag(press, press - vec2(5.0, 0.0));
    assert_close(
        fixture.app().side_pane_width(),
        285.0,
        "境界のドラッグで幅が変わる",
    );
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
}

#[test]
fn p5_press_in_the_border_band_and_release_on_a_button_only_drags_the_border() {
    // 「詳細」で、右ペインを最小の幅 (200 px) にして、境界が動けないようにする。 境界の帯の中 (左端から 3 px) で
    // 押し、5 px 右の「ガイド」のボタンの範囲 (左端から 8 px) で離す: 境界のドラッグだけが起き (幅は 200 px のまま)、
    // 「ガイド」は押されない
    let mut fixture = Fixture::new("p5f");
    fixture.show_detail();
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let tabs = must(fixture.app().layout().side_pane_tabs, "side_pane_tabs");
    let press = Pos2::new(side.left() + 3.0, tabs.center().y);
    fixture.drag_frame_by_frame(press, press + vec2(5.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "動けない境界");
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Detail);

    // 境界の帯の上にポインターがあっても、ポインターを使わない押下 (キーボードなど) は切り替えを押す
    let side = must(fixture.app().layout().side_pane, "side_pane");
    fixture.hover(Pos2::new(side.left() + 3.0, tabs.center().y));
    fixture.press_button_without_pointer("ガイド");
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
}

#[test]
fn p5_the_left_separator_spans_the_whole_side_pane_in_both_modes() {
    // 右ペインの左端の区切り線は、「ガイド」でも「詳細」でも、右ペインの上端から下端まで引く
    let mut fixture = Fixture::new("p5g");
    let separator_spans = |fixture: &Fixture, what: &str| {
        let side = must(fixture.app().layout().side_pane, "side_pane");
        let found = fixture.shapes().into_iter().any(|shape| match shape {
            Shape::LineSegment { points, stroke } => {
                stroke.color == theme::BORDER
                    && stroke.width == 1.0
                    && points[0].x == side.left()
                    && points[1].x == side.left()
                    && points[0].y.min(points[1].y) == side.top()
                    && points[0].y.max(points[1].y) == side.bottom()
            }
            _ => false,
        });
        assert!(found, "{what}: 左端の区切り線が上端から下端まである");
    };
    separator_spans(&fixture, "ガイド");
    fixture.show_detail();
    separator_spans(&fixture, "詳細");
    fixture.click_button("ガイド");
    separator_spans(&fixture, "ガイドに戻した後");
}

// ---- P6: 「詳細」から「ガイド」への切り替えと、「ガイド」での選択 ----

#[test]
fn p6_switching_to_guide_commits_the_pending_name() {
    let mut fixture = Fixture::new("p6a");
    fixture.load_wav("a.wav", 44100, 100);
    fixture.click_row(0);
    fixture.show_detail();
    let history = fixture.history();
    fixture.replace_text("名前", "renamed");
    assert_eq!(fixture.history(), history, "確定していない");
    assert_eq!(fixture.track_at(0).name, "a");

    fixture.click_button("ガイド");
    assert_eq!(fixture.track_at(0).name, "renamed");
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn p6_selection_in_guide_is_shown_in_detail() {
    let mut fixture = Fixture::new("p6b");
    fixture.load_wav("a.wav", 44100, 100);
    fixture.load_wav("b.wav", 44100, 100);
    // 「ガイド」のまま 2 行目を押す
    fixture.click_row(1);
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert!(fixture.app().track_row_highlighted(fixture.track_id(1)));
    assert!(!fixture.app().track_row_highlighted(fixture.track_id(0)));

    fixture.show_detail();
    assert_eq!(fixture.field_value("名前"), "b");
}

// ---- P9: 「表示」>「右ペイン」と幅 ----

#[test]
fn p9_view_menu_toggles_the_side_pane_and_width_is_saved() {
    let mut fixture = Fixture::new("p9");
    fixture.load_wav("a.wav", 44100, 100);
    // メニューの項目は「右ペイン」。 既定はチェックあり
    fixture.open_menu(&["表示", "パネル"]);
    let item = fixture
        .harness
        .query_by_role_and_label(Role::CheckBox, "右ペイン");
    assert!(item.is_some(), "「右ペイン」の項目がある");
    assert_eq!(
        item.and_then(|item| item.accesskit_node().toggled()),
        Some(Toggled::True),
        "既定はチェックあり"
    );
    assert!(
        fixture
            .harness
            .query_by_role_and_label(Role::CheckBox, "インスペクター")
            .is_none(),
        "「インスペクター」の項目はない"
    );
    fixture.click_label("右ペイン");
    assert!(fixture.app().layout().side_pane.is_none(), "隠した");
    assert_close(fixture.app().side_pane_width(), 0.0, "隠したときの幅");
    fixture.toggle_view_item("右ペイン");
    assert!(fixture.app().layout().side_pane.is_some(), "出した");

    // 境界を 20 px 左へ: 幅 300 px
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle - vec2(20.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 300.0, "ドラッグ後の幅");
    // 隠した状態で保存し、新規プロジェクトのあとに開く
    fixture.toggle_view_item("右ペイン");
    let song = fixture.save_as("p9");
    // 隠した状態でも、ファイルには画面の幅を書く
    assert_eq!(json_field(&song, "inspector_width"), "300.0");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_close(
        fixture.app().side_pane_width(),
        300.0,
        "新規プロジェクトでも変えた幅のまま",
    );
    assert!(fixture.app().layout().side_pane.is_some());
    fixture.open_dir(&song);
    assert!(fixture.app().layout().side_pane.is_none(), "隠れたまま");
    assert!(!fixture.app().view_settings().panels.inspector);
    assert_eq!(fixture.app().view_settings().inspector_width, 300.0);
    // 出すと幅 300 px
    fixture.toggle_view_item("右ペイン");
    let side = must(fixture.app().layout().side_pane, "side_pane");
    assert_close(f64::from(side.width()), 300.0, "出した右ペインの幅");
}

// ---- 境界の重なる点 ----

#[test]
fn the_side_pane_and_lower_borders_do_not_start_together_at_their_corner() {
    // 右ペインの左端の線 (x = 右ペインの左端) は、右ペインの境界の左端と下段の境界の右端が重なる。
    // その線の上で押して左上へ動かすと、右ペインの幅だけが変わり、下段の高さは変わらない
    let mut fixture = Fixture::new("bc1");
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let lower = must(fixture.app().layout().lower, "lower");
    let press = Pos2::new(side.left(), lower.top() + 3.0);
    fixture.drag(press, press - vec2(10.0, 10.0));
    assert_close(fixture.app().side_pane_width(), 290.0, "右ペインの幅");
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT,
        "下段の高さ",
    );
}

#[test]
fn the_cursor_at_the_corner_matches_the_border_that_starts() {
    // 右ペインの左端の線の上の、下段の境界と重なる点: 押すと右ペインの境界が動くため、カーソルも左右
    let mut fixture = Fixture::new("bc3");
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let lower = must(fixture.app().layout().lower, "lower");
    fixture.hover(Pos2::new(side.left(), lower.top() + 3.0));
    assert_eq!(
        fixture.harness.output().platform_output.cursor_icon,
        egui::CursorIcon::ResizeHorizontal
    );
    // 上段と下段の境の線の上の、トラック一覧の境界と重なる点: 押すと下段の境界が動くため、カーソルも上下
    let list = must(fixture.app().layout().resize_handle, "resize_handle");
    fixture.hover(Pos2::new(list.center().x, lower.top()));
    assert_eq!(
        fixture.harness.output().platform_output.cursor_icon,
        egui::CursorIcon::ResizeVertical
    );
}

#[test]
fn the_track_list_and_lower_borders_do_not_start_together_at_their_corner() {
    // 上段と下段の境の線 (y = 下段の上端) は、トラック一覧の境界の下端と下段の境界の上端が重なる。
    // その線の上で押して右上へ動かすと、下段の高さだけが変わり、トラック一覧の幅は変わらない
    let mut fixture = Fixture::new("bc2");
    let list = must(fixture.app().layout().resize_handle, "resize_handle");
    let lower = must(fixture.app().layout().lower, "lower");
    let press = Pos2::new(list.center().x, lower.top());
    fixture.drag(press, press + vec2(10.0, -10.0));
    assert_close(
        fixture.lower_height_px(),
        DEFAULT_LOWER_HEIGHT + 10.0,
        "下段の高さ",
    );
    assert_close(fixture.app().track_list_width(), 200.0, "トラック一覧の幅");
}

// ---- ウィンドウの高さと上段の元の高さ (feature doc f173 の H3〜H7、C2) ----

impl Fixture {
    /// ウィンドウの高さだけを `delta` (px) 変えて描き直す (上段の元の高さは与えない)。
    pub(super) fn change_window_height(&mut self, delta: f32) {
        self.size.y += delta;
        let size = self.size;
        self.harness.set_size(size);
        self.harness.run();
    }

    #[track_caller]
    fn assert_pane_heights(&self, upper: f64, lower: f64, what: &str) {
        assert_close(self.upper_height(), upper, &format!("{what}: 上段"));
        assert_close(self.lower_height_px(), lower, &format!("{what}: 下段"));
    }
}

#[test]
fn h3_window_height_changes_only_the_lower_pane() {
    for (delta, lower) in [(100.0, 523.0), (-302.0, 121.0), (-303.0, 120.0)] {
        let mut fixture = Fixture::new("f173-h3");
        fixture.change_window_height(delta);
        fixture.assert_pane_heights(446.0, lower, &format!("{delta} px"));
    }
}

#[test]
fn h4_the_upper_pane_shrinks_below_the_lower_minimum_and_returns() {
    let mut fixture = Fixture::new("f173-h4");
    for _ in 0..2 {
        fixture.change_window_height(-304.0);
        fixture.assert_pane_heights(445.0, 120.0, "縮めた");
        assert_eq!(fixture.app().preferred_upper_height(), Some(446.0));
        fixture.change_window_height(304.0);
        fixture.assert_pane_heights(446.0, 423.0, "広げ直した");
    }
}

#[test]
fn h5_a_drag_in_a_small_column_keeps_the_preferred_upper_height() {
    let mut fixture = Fixture::new("f173-h5");
    // 列 209 px。 半分ずつ
    fixture.change_window_height(-660.0);
    fixture.assert_pane_heights(104.5, 104.5, "半分ずつ");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 30.0));
    fixture.assert_pane_heights(104.5, 104.5, "動かせない");
    fixture.change_window_height(660.0);
    fixture.assert_pane_heights(446.0, 423.0, "広げ直した");
}

#[test]
fn h5_a_press_in_a_small_column_does_not_drag_after_the_column_grows() {
    let mut fixture = Fixture::new("f173-h5b");
    // 列 209 px で境界を押したまま、列を 869 px に広げてから動かす
    fixture.change_window_height(-660.0);
    let from = fixture.lower_handle_center();
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    fixture.change_window_height(660.0);
    fixture.hover(from - vec2(0.0, 10.0));
    fixture.harness.drop_at(from - vec2(0.0, 10.0));
    fixture.harness.run();
    assert_eq!(fixture.app().preferred_upper_height(), Some(446.0));
    fixture.assert_pane_heights(446.0, 423.0, "離した後");
}

#[test]
fn h6_dragging_a_shrunk_upper_pane_sets_the_new_preferred_height() {
    let mut fixture = Fixture::new("f173-h6");
    fixture.change_window_height(-400.0);
    fixture.assert_pane_heights(349.0, 120.0, "縮めた");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 50.0));
    fixture.assert_pane_heights(299.0, 170.0, "上へ 50 px");
    fixture.change_window_height(400.0);
    fixture.assert_pane_heights(299.0, 570.0, "広げ直した");
}

#[test]
fn h7_a_press_or_a_3_px_move_keeps_the_preferred_upper_height() {
    for up in [0.0, 3.0, -3.0] {
        let mut fixture = Fixture::new("f173-h7a");
        fixture.change_window_height(-400.0);
        let handle = fixture.lower_handle_center();
        fixture.drag(handle, handle - vec2(0.0, up));
        fixture.assert_pane_heights(349.0, 120.0, &format!("{up} px: 縮んだまま"));
        fixture.change_window_height(400.0);
        fixture.assert_pane_heights(446.0, 423.0, &format!("{up} px: 広げ直した"));
    }
}

#[test]
fn h7_a_4_px_move_of_a_shrunk_upper_pane_replaces_the_preferred_height() {
    let mut fixture = Fixture::new("f173-h7b");
    fixture.change_window_height(-400.0);
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 4.0));
    fixture.change_window_height(400.0);
    fixture.assert_pane_heights(345.0, 524.0, "上へ 4 px の後に広げ直した");
}

#[test]
fn c2_new_and_open_keep_the_preferred_upper_height() {
    let mut fixture = Fixture::new("f173-c2");
    fixture.load_wav("a.wav", 44100, 100);
    let song = fixture.save_as("f173-c2");
    // 画面の高さが元の高さと違う (縮んでいる) 間に、新規と開くをする
    fixture.change_window_height(-500.0);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.app().preferred_upper_height(), Some(446.0), "新規");
    fixture.open_dir(&song);
    assert_eq!(fixture.app().preferred_upper_height(), Some(446.0), "開く");
    fixture.change_window_height(500.0);
    assert_close(fixture.upper_height(), 446.0, "広げ直した上段");
}

// ---- f206 Q5: レーンの表示の高さ ----

#[test]
fn q5_the_lanes_are_4_px_taller_for_the_same_window_and_upper_height() {
    let mut fixture = Fixture::new("f206-q5");
    // 窓を 4 px 高くすると、時間ルーラーを 4 px 詰める前の既定の窓と同じ大きさになる
    fixture.change_window_height(4.0);
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle + vec2(0.0, 4.0));
    // 上段と下段は、詰める前の既定と同じ高さ。 レーンの表示の高さは 4 px 高い
    fixture.assert_pane_heights(450.0, 423.0, "4 px 下へ");
    assert_close(
        fixture.app().lanes_view_height(),
        404.0,
        "レーンの表示の高さ",
    );
}

// ---- 浮動ウィンドウと禁止語の走査 ----

#[test]
fn the_forbidden_word_scan_includes_a_window_over_the_lower_pane() {
    // 「オーディオ設定」のウィンドウが下段に重なっていても、その部品は走査に入る
    // (メニューのポップアップと同じく、ガイドと下段の内側として除かない)
    let mut fixture = Fixture::new("fw1");
    // 下段を高くして (上端を 200 px 上げる)、画面の中央に出るウィンドウの部品が下段の内側に入るようにする
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 200.0));
    fixture.click_menu("設定");
    fixture.click_button("オーディオ設定…");
    let window = fixture
        .harness
        .query_by_role_and_label(Role::Window, "オーディオ設定")
        .map(|node| node.rect());
    let lower = must(fixture.app().layout().lower, "lower");
    let window = window.unwrap_or(egui::Rect::NOTHING);
    assert!(
        lower.contains_rect(window),
        "ウィンドウ {window:?} が下段 {lower:?} の内側にある"
    );
    let texts = fixture.texts_to_scan_for_forbidden_words();
    assert!(
        texts.iter().any(|text| text == "出力デバイス"),
        "ウィンドウの部品が走査に入る: {texts:?}"
    );
    // 下段の見出しとガイドは入らない
    assert!(!texts.iter().any(|text| text == "ミキサー"), "{texts:?}");
    assert!(
        !texts.iter().any(|text| text.contains("基本補正")),
        "{texts:?}"
    );
}

#[test]
fn the_forbidden_word_scan_includes_the_inspector_in_detail() {
    // 除くのはガイドと下段だけ。 「詳細」のインスペクターは走査に入る
    let mut fixture = Fixture::new("fw2");
    fixture.show_detail();
    let texts = fixture.texts_to_scan_for_forbidden_words();
    assert!(texts.iter().any(|text| text == NO_TRACK), "{texts:?}");
}

// ---- P10: 保存しない UI 状態 ----

#[test]
fn p10_ui_states_survive_new_and_open() {
    let mut fixture = Fixture::new("p10");
    fixture.load_wav("a.wav", 44100, 100);
    fixture.click_button("ミキサー");
    fixture.click_button("⏵ ③ MIX");
    fixture.show_detail();
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 50.0));
    // 保つのは上段の元の高さ (下段はステータス表示の行数で変わる)
    assert_close(fixture.upper_height(), 396.0, "上段の高さを変えた");
    let song = fixture.save_as("p10");

    // 保存した project.json に、UI 状態のキーがない
    let json = std::fs::read_to_string(song.join("project.json")).unwrap();
    for key in [
        "lower_tab",
        "side_pane",
        "guide",
        "lower_height",
        "upper_height",
    ] {
        assert!(!json.contains(key), "project.json に「{key}」がある");
    }

    let same_ui = |fixture: &Fixture, what: &str| {
        assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab, "{what}");
        assert_eq!(
            fixture.app().side_pane_mode(),
            SidePaneMode::Detail,
            "{what}"
        );
        assert_eq!(fixture.app().guide_stage(), GuideStage::Mix, "{what}");
        assert_close(fixture.upper_height(), 396.0, what);
    };
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    same_ui(&fixture, "新規プロジェクトのあと");
    fixture.open_dir(&song);
    same_ui(&fixture, "開いたあと");
}

// ---- プロジェクトの切り替えと配置 (feature doc f174 の P1・P2) ----

/// 切り替える先のプロジェクトの表示設定を、画面とは違う幅 (150 px と 220 px) にする。 拡大率は、表示設定が反映された
/// ことを確かめるために 200 にする。
pub(super) fn set_switch_view(dir: &Path) {
    edit_project(dir, |text| {
        let text = set_value(text, "pixels_per_second", "200.0");
        let text = set_value(&text, "track_list_width", "150.0");
        set_value(&text, "inspector_width", "220.0")
    });
}

/// 切り替える先のプロジェクト `p1.voxproj` (`a.wav` のトラック 1 つ、表示設定は `set_switch_view`)。
fn switch_project(fixture: &Fixture) -> PathBuf {
    let a = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "p1", &[&a], &[1.0]);
    set_switch_view(&dir);
    dir
}

impl Fixture {
    /// 境界をドラッグして、トラック一覧を 300 px、右ペインを 400 px、上段の高さを 396 px (既定の 446 px より 50 px
    /// 低い) にする。
    #[track_caller]
    pub(super) fn resize_panes(&mut self) {
        let list = must(self.app().layout().resize_handle, "resize_handle").center();
        self.drag(list, list + vec2(100.0, 0.0));
        let side = must(self.app().layout().side_pane_handle, "side_pane_handle").center();
        self.drag(side, side - vec2(120.0, 0.0));
        let lower = self.lower_handle_center();
        self.drag(lower, lower - vec2(0.0, 50.0));
        self.assert_resized_panes("ドラッグの後");
    }

    /// 2 つの幅と上段の元の高さが、`resize_panes` の値のままであることを確かめる (ペインは表示していること)。
    #[track_caller]
    pub(super) fn assert_resized_panes(&self, what: &str) {
        assert_close(
            self.app().track_list_width(),
            300.0,
            &format!("{what}: トラック一覧の幅"),
        );
        assert_close(
            self.app().side_pane_width(),
            400.0,
            &format!("{what}: 右ペインの幅"),
        );
        assert_eq!(
            self.app().preferred_upper_height(),
            Some(396.0),
            "{what}: 上段の高さ"
        );
    }
}

#[test]
fn p1_opening_a_project_keeps_the_pane_widths_and_the_upper_height() {
    let mut fixture = Fixture::new("f174-p1-open");
    let dir = switch_project(&fixture);
    fixture.resize_panes();
    fixture.open_dir(&dir);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(
        fixture.app().viewport().pixels_per_second,
        200.0,
        "表示設定は反映する"
    );
    fixture.assert_resized_panes("開く");
}

#[test]
fn p1_new_project_keeps_the_pane_widths_and_the_upper_height() {
    let mut fixture = Fixture::new("f174-p1-new");
    fixture.resize_panes();
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    fixture.assert_resized_panes("新規");
}

#[test]
fn p1_a_failed_open_keeps_the_pane_widths_and_the_upper_height() {
    let mut fixture = Fixture::new("f174-p1-failed");
    let dir = switch_project(&fixture);
    edit_project(&dir, |text| set_value(text, "volume_db", "1e999"));
    fixture.resize_panes();
    fixture.open_dir(&dir);
    assert_eq!(fixture.error_messages(), vec![cannot_open_message(&dir)]);
    assert_eq!(fixture.track_count(), 0);
    fixture.assert_resized_panes("開くのに失敗");
}

#[test]
fn p1_hidden_panes_keep_their_widths_across_a_switch() {
    let mut fixture = Fixture::new("f174-p1-hidden");
    let dir = switch_project(&fixture);
    edit_project(&dir, |text| {
        let text = set_value(text, "track_list", "false");
        set_value(&text, "inspector", "false")
    });
    fixture.resize_panes();
    fixture.toggle_view_item("トラック一覧");
    fixture.toggle_view_item("右ペイン");

    // 2 つのペインを隠して保存したプロジェクトを開く: 隠れたままで、出すと元の幅
    fixture.open_dir(&dir);
    assert_eq!(fixture.track_count(), 1);
    assert!(!fixture.app().view_settings().panels.track_list);
    assert!(!fixture.app().view_settings().panels.inspector);
    fixture.toggle_view_item("トラック一覧");
    fixture.toggle_view_item("右ペイン");
    fixture.assert_resized_panes("開いた後に出した");

    // 2 つのペインを隠したまま新規にする: 表示は既定に戻り、元の幅で出る
    fixture.toggle_view_item("トラック一覧");
    fixture.toggle_view_item("右ペイン");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(fixture.app().view_settings().panels.track_list);
    assert!(fixture.app().view_settings().panels.inspector);
    fixture.assert_resized_panes("新規");
}

/// 境界 `from` を押して `moved` だけ動かした最中に差し替えを起こし、その後に同じ向きへ 50 px 動かして離す。
/// 幅 (`width` で読む) は、差し替えの前から最後まで `expected`。
#[track_caller]
fn replace_during_a_border_drag(
    fixture: &mut Fixture,
    from: Pos2,
    moved: egui::Vec2,
    width: fn(&VoxApp) -> f64,
    expected: f64,
) {
    fixture.write_a();
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    fixture.hover(from + moved);
    assert_close(width(fixture.app()), expected, "動かした幅");

    fixture.replace_by_opening_a_project("a.wav");
    assert_eq!(fixture.track_count(), 1, "差し替わった");
    assert_close(width(fixture.app()), expected, "差し替えの時点の幅のまま");

    let further = moved + moved.normalized() * 50.0;
    fixture.hover(from + further);
    assert_close(width(fixture.app()), expected, "動きは幅を変えない");
    fixture.harness.drop_at(from + further);
    fixture.harness.run();
    assert_close(width(fixture.app()), expected, "離しは幅を変えない");
}

#[test]
fn p2_a_replacement_during_a_track_list_border_drag_keeps_the_width() {
    let mut fixture = Fixture::new("f174-p2-list");
    let from = must(fixture.app().layout().resize_handle, "resize_handle").center();
    replace_during_a_border_drag(
        &mut fixture,
        from,
        vec2(30.0, 0.0),
        VoxApp::track_list_width,
        230.0,
    );
}

#[test]
fn p2_a_replacement_during_a_side_pane_border_drag_keeps_the_width() {
    let mut fixture = Fixture::new("f174-p2-side");
    let from = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    replace_during_a_border_drag(
        &mut fixture,
        from,
        vec2(-30.0, 0.0),
        VoxApp::side_pane_width,
        310.0,
    );
}
