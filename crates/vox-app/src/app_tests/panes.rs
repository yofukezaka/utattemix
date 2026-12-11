//! 中央の領域の配置 (上段・下段・右ペイン) と下段のタブの画面のテスト (feature doc f022 の `### 領域の配置`・
//! `### 下段のタブ`、検証項目 P1〜P4)。
//!
//! 期待値は feature doc の表の literal。 ウィンドウの大きさは `Fixture` の既定 (表示の高さ 400 px になる大きさ)。

use egui::accesskit::{Role, Toggled};

use super::*;
use crate::lower_pane::LowerTab;
use crate::theme;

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

    /// 「表示」メニューのチェック付きの項目 `item` を切り替える。
    fn toggle_view_item(&mut self, item: &str) {
        self.click_menu("表示");
        self.click_label(item);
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
    // 右ペインの幅は 280 px (インスペクターの既定の幅)
    assert_close(f64::from(side.width()), 280.0, "右ペインの幅");

    // 隠すと、上段と下段が右ペインのあった幅まで広がる
    let side_right = side.right();
    let mut fixture = fixture;
    fixture.toggle_view_item("インスペクター");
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
    // 中身の領域は、下段の見出しの行の下から下段の下端まで
    let layout = fixture.app().layout().clone();
    let area = must(layout.vocal_editor_area, "vocal_editor_area");
    assert_close(
        f64::from(area.top()),
        f64::from(must(layout.lower_tabs, "lower_tabs").bottom()),
        "右の領域の上端 = 見出しの行の下端",
    );
    assert_close(
        f64::from(area.bottom()),
        f64::from(must(layout.lower, "lower").bottom()),
        "右の領域の下端 = 下段の下端",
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
    let before = fixture.lower_height_px();
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 50.0));
    assert_close(fixture.lower_height_px(), before + 50.0, "上へ 50 px");
    assert_close(f64::from(fixture.app().lower_height()), before + 50.0, "値");
    // 上段と下段は隙間なく、左の列を分ける
    assert_close(
        fixture.upper_height() + fixture.lower_height_px(),
        f64::from(must(fixture.app().layout().side_pane, "side_pane").height()),
        "上段 + 下段 = 左の列の高さ",
    );
}

#[test]
fn p3_upper_stops_at_120_and_lower_stops_at_120() {
    // 上段が 120 px 未満になる位置まで上へ
    let mut fixture = Fixture::new("p3b");
    let handle = fixture.lower_handle_center();
    let up = fixture.upper_height() - 120.0 + 60.0;
    fixture.drag(handle, handle - vec2(0.0, up as f32));
    assert_close(fixture.upper_height(), 120.0, "上段は 120 px で止まる");

    // 下段が 120 px 未満になる位置まで下へ
    let mut fixture = Fixture::new("p3c");
    let handle = fixture.lower_handle_center();
    let down = fixture.lower_height_px() - 120.0 + 60.0;
    fixture.drag(handle, handle + vec2(0.0, down as f32));
    assert_close(fixture.lower_height_px(), 120.0, "下段は 120 px で止まる");
}

#[test]
fn p3_three_pixels_is_a_click_four_is_a_drag() {
    let mut fixture = Fixture::new("p3d");
    let before = fixture.lower_height_px();
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 3.0));
    assert_close(fixture.lower_height_px(), before, "垂直に 3 px はクリック");
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle - vec2(0.0, 4.0));
    assert_close(
        fixture.lower_height_px(),
        before + 4.0,
        "垂直に 4 px はドラッグ",
    );
}

#[test]
fn p3_a_horizontal_move_does_not_start_the_drag() {
    let mut fixture = Fixture::new("p3e");
    let before = fixture.lower_height_px();
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle + vec2(40.0, 0.0));
    assert_close(fixture.lower_height_px(), before, "水平の動きは測らない");
}

#[test]
fn p3_focus_lost_ends_the_drag() {
    let mut fixture = Fixture::new("p3f");
    let before = fixture.lower_height_px();
    let from = fixture.lower_handle_center();
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    fixture.hover(from - vec2(0.0, 30.0));
    assert_close(fixture.lower_height_px(), before + 30.0, "動かした高さ");

    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert_close(
        fixture.lower_height_px(),
        before + 30.0,
        "その時点の高さのまま",
    );

    // そのあとの動きと離すイベントは、高さを変えない
    fixture.hover(from - vec2(0.0, 60.0));
    assert_close(
        fixture.lower_height_px(),
        before + 30.0,
        "動きは高さを変えない",
    );
    fixture.harness.drop_at(from - vec2(0.0, 60.0));
    fixture.harness.run();
    assert_close(
        fixture.lower_height_px(),
        before + 30.0,
        "離しは高さを変えない",
    );
}

#[test]
fn p3_upper_height_change_reclamps_vertical_scroll() {
    // 10 トラック (レーンの高さの合計 800 px)、表示の高さ 400 px: 縦スクロール量の最大は 400 px
    let mut fixture = Fixture::new("p3g");
    fixture.load_long_tracks(10);
    fixture.calibrate_default(Some(1000.0));
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(10.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 400.0);

    // 境界を 100 px 下へ: 上段が 100 px 高くなり、表示の高さは 500 px、最大は 300 px
    let handle = fixture.lower_handle_center();
    fixture.drag(handle, handle + vec2(0.0, 100.0));
    assert_close(fixture.app().lanes_view_height(), 500.0, "表示の高さ");
    assert_eq!(fixture.app().vertical_scroll(), 300.0);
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
fn p4_tab_row_is_28_px_high_at_the_top_of_the_lower_pane() {
    let fixture = Fixture::new("p4b");
    let layout = fixture.app().layout();
    let lower = must(layout.lower, "lower");
    let tabs = must(layout.lower_tabs, "lower_tabs");
    assert_close(f64::from(tabs.height()), 28.0, "見出しの行の高さ");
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

    fixture.hover(pos);
    fixture.lines(10.0, NONE);
    fixture.lines(10.0, SHIFT);
    fixture.lines(-5.0, CTRL);
    fixture.pixels(300.0, NONE);
    fixture.click_at(pos);
    fixture.drag(pos, pos + vec2(80.0, 30.0));

    assert_eq!(fixture.app().viewport().start_sec, view_start);
    assert_eq!(fixture.app().vertical_scroll(), vertical);
    assert_eq!(fixture.app().playhead(), playhead);
    assert_eq!(fixture.app().selection(), selection);
    assert_eq!(fixture.session().history_len(), history);
    assert_eq!(fixture.app().lower_tab(), LowerTab::VocalEditor);
}
