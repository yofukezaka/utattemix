//! 右ペインの「ガイド」の枠の画面のテスト (feature doc f022 の `### ガイドの枠`、検証項目 P7・P8)。
//!
//! 期待値は feature doc の literal。 見出しの文字は `▾ ① 基本補正` の形 (印、空白 1 つ、見出しの文字)。

use egui::accesskit::Role;

use super::*;
use crate::guide::GuideStage;
use crate::theme;

/// 4 つの段階の見出しの文字 (印を除く) と、その段階の手順の題 (feature doc の表のとおり)。
const STAGES: [(&str, &[&str]); 4] = [
    (
        "① 基本補正",
        &[
            "歌ってみたボーカルを読み込む",
            "カラオケ音源を読み込む",
            "ボーカルを自動補正",
            "気になるところを手で直す",
        ],
    ),
    (
        "② もっと補正",
        &["オリジナル音源を読み込む", "オリジナル基準で補正"],
    ),
    (
        "③ MIX",
        &[
            "声の大きさをそろえる",
            "気になるところの音量を手で直す",
            "エフェクトをかける",
            "バランスと音圧を整える",
        ],
    ),
    ("④ 書き出し", &["MIX 音源を書き出す"]),
];

/// 段階の見出しのボタンの文言。 開いていれば `▾`、閉じていれば `▸`。
fn heading(index: usize, open: bool) -> String {
    format!("{} {}", if open { "▾" } else { "▸" }, STAGES[index].0)
}

impl Fixture {
    /// ガイドの領域。
    fn guide_area(&self) -> egui::Rect {
        must(self.app().layout().guide, "guide")
    }

    /// ガイドの領域の中にある、読み上げのノード (役割、文言、無効か、位置) を上から順に。
    fn guide_nodes(&self) -> Vec<(Role, String, bool, egui::Rect)> {
        let area = self.guide_area();
        let mut nodes: Vec<(Role, String, bool, egui::Rect)> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                node.accesskit_node().bounding_box().is_some()
                    && area.contains(node.rect().center())
            })
            .filter_map(|node| {
                let access = node.accesskit_node();
                let text = node_text(&node)?;
                Some((access.role(), text, access.is_disabled(), node.rect()))
            })
            .collect();
        nodes.sort_by(|a, b| a.3.top().total_cmp(&b.3.top()));
        nodes
    }

    /// ガイドの領域の中の、ラベルの役割のノードのうち `任意` のほか (手順の題) を上から順に。
    fn guide_step_titles(&self) -> Vec<(String, bool)> {
        self.guide_nodes()
            .into_iter()
            .filter(|(role, text, _, _)| *role == Role::Label && text != "任意")
            .map(|(_, text, disabled, _)| (text, disabled))
            .collect()
    }

    /// ガイドの領域の中の、押せる役割のノードの文言を上から順に。
    fn guide_pressables(&self) -> Vec<String> {
        let area = self.guide_area();
        let mut found: Vec<(f32, String)> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                node.accesskit_node().bounding_box().is_some()
                    && area.contains(node.rect().center())
            })
            .filter(|node| {
                matches!(
                    node.accesskit_node().role(),
                    Role::Button
                        | Role::CheckBox
                        | Role::RadioButton
                        | Role::Slider
                        | Role::ComboBox
                        | Role::TextInput
                        | Role::SpinButton
                        | Role::Switch
                        | Role::Link
                        | Role::MenuItem
                        | Role::Tab
                )
            })
            .map(|node| {
                (
                    node.rect().top(),
                    node_text(&node).unwrap_or_else(|| "(名前なしの部品)".to_string()),
                )
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, text)| text).collect()
    }

    /// ガイドの領域の中に描いた、半径 9 px・線 1 px の `theme::WEAK_TEXT` の丸の中心。 上から順に。
    fn guide_circle_centers(&self) -> Vec<egui::Pos2> {
        let area = self.guide_area();
        let mut centers: Vec<egui::Pos2> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle)
                    if area.contains(circle.center)
                        && circle.radius == 9.0
                        && circle.stroke.width == 1.0
                        && circle.stroke.color == theme::WEAK_TEXT =>
                {
                    Some(circle.center)
                }
                _ => None,
            })
            .collect();
        centers.sort_by(|a, b| a.y.total_cmp(&b.y));
        centers
    }
}

// ---- P7: 見出しと開く段階 ----

#[test]
fn p7_headings_in_order_and_first_open() {
    let fixture = Fixture::new("p7a");
    assert_eq!(fixture.app().guide_stage(), GuideStage::Basic);
    let labels = [
        heading(0, true),
        heading(1, false),
        heading(2, false),
        heading(3, false),
    ];
    let rects: Vec<egui::Rect> = labels
        .iter()
        .map(|label| fixture.button_rect(label))
        .collect();
    for pair in rects.windows(2) {
        assert!(
            pair[0].top() < pair[1].top(),
            "見出しは上から順に並ぶ: {rects:?}"
        );
    }
    for (label, rect) in labels.iter().zip(&rects) {
        assert_close(
            f64::from(rect.height()),
            32.0,
            &format!("「{label}」の高さ"),
        );
    }

    // ② の見出しの行に `任意`
    let optional = fixture.harness.query_by_label("任意");
    assert!(optional.is_some(), "`任意` がある");
    let optional = optional.map_or(egui::Rect::NOTHING, |node| node.rect());
    assert!(
        optional.center().y > rects[1].top() && optional.center().y < rects[1].bottom(),
        "`任意` {optional:?} は ② の見出しの行 {:?} の中",
        rects[1]
    );
    assert!(
        optional.left() >= rects[1].right() - 1e-3,
        "`任意` は見出しの右にある"
    );
    assert_eq!(fixture.label_count("任意"), 1, "`任意` は 1 つだけ");
    let color = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == "任意" => {
            text.galley.job.sections.first().map(|s| s.format.color)
        }
        _ => None,
    });
    assert_eq!(color, Some(theme::WEAK_TEXT), "`任意` の文字の色");
}

#[test]
fn p7_clicking_a_heading_opens_only_that_stage() {
    let mut fixture = Fixture::new("p7b");
    fixture.click_button(&heading(2, false));
    assert_eq!(fixture.app().guide_stage(), GuideStage::Mix);
    fixture.button_rect(&heading(2, true));
    fixture.button_rect(&heading(0, false));
    fixture.button_rect(&heading(1, false));
    fixture.button_rect(&heading(3, false));

    // 開いている段階の見出しを押しても変わらない
    fixture.click_button(&heading(2, true));
    assert_eq!(fixture.app().guide_stage(), GuideStage::Mix);
    fixture.button_rect(&heading(2, true));
    fixture.button_rect(&heading(0, false));
}

// ---- P8: 開いている段階の手順だけを、無効の表示で ----

#[test]
fn p8_only_the_open_stage_steps_are_shown_disabled() {
    let mut fixture = Fixture::new("p8");
    for (index, (_, titles)) in STAGES.iter().enumerate() {
        if index > 0 {
            fixture.click_button(&heading(index, false));
        }
        let shown = fixture.guide_step_titles();
        let expected: Vec<(String, bool)> =
            titles.iter().map(|t| ((*t).to_string(), true)).collect();
        assert_eq!(
            shown, expected,
            "{} を開いたときの手順の題 (題、無効か) を上から順に",
            STAGES[index].0
        );
        // 押せる部品は 4 つの見出しだけ
        let expected_pressables: Vec<String> = (0..4).map(|i| heading(i, i == index)).collect();
        assert_eq!(
            fixture.guide_pressables(),
            expected_pressables,
            "{} を開いたとき、ガイドの中の押せる部品",
            STAGES[index].0
        );
        // 番号は丸の中に描く (手順の数だけ。 部品にしない)
        let digits: Vec<String> = fixture
            .painted_texts_in(fixture.guide_area())
            .into_iter()
            .filter(|text| text.len() == 1 && text.chars().all(|c| c.is_ascii_digit()))
            .collect();
        let expected_digits: Vec<String> = (1..=titles.len()).map(|n| n.to_string()).collect();
        let mut sorted = digits.clone();
        sorted.sort();
        assert_eq!(sorted, expected_digits, "{} の手順の番号", STAGES[index].0);
        assert_eq!(
            fixture.guide_circle_centers().len(),
            titles.len(),
            "{} の丸の数",
            STAGES[index].0
        );
    }
}

#[test]
fn p8_step_rows_are_28_px_high_with_the_circle_left_of_the_title() {
    let fixture = Fixture::new("p8b");
    let circles = fixture.guide_circle_centers();
    assert_eq!(circles.len(), 4);
    for pair in circles.windows(2) {
        assert_close(
            f64::from(pair[1].y - pair[0].y),
            28.0,
            "手順の行の高さ (丸の中心の間隔)",
        );
    }
    let titles: Vec<egui::Rect> = fixture
        .guide_nodes()
        .into_iter()
        .filter(|(role, text, _, _)| *role == Role::Label && STAGES[0].1.contains(&text.as_str()))
        .map(|(_, _, _, rect)| rect)
        .collect();
    assert_eq!(titles.len(), 4);
    for (circle, title) in circles.iter().zip(&titles) {
        assert!(
            circle.x + 9.0 <= title.left(),
            "丸 {circle:?} は題 {title:?} の左"
        );
        assert!(
            title.center().y > circle.y - 14.0 && title.center().y < circle.y + 14.0,
            "題は丸と同じ行"
        );
    }
}

#[test]
fn p8_a_long_title_is_truncated_inside_a_narrow_side_pane() {
    const LONG: &str = "気になるところの音量を手で直す";
    // 最小の幅 (200 px) にすると、題は省略記号付きで右ペインの内側に 1 行で収まる。 読み上げの文言は全文のまま
    let mut fixture = Fixture::new("p8d");
    fixture.click_button(&heading(2, false));
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let titled: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == LONG => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(titled.len(), 1, "題を描いた文字が 1 つ");
    assert_eq!(titled[0].galley.rows.len(), 1, "1 行");
    assert!(
        titled[0].galley.rows[0].text().ends_with('…'),
        "省略記号で終わる: {:?}",
        titled[0].galley.rows[0].text()
    );
    assert!(
        titled[0].visual_bounding_rect().right() <= side.right(),
        "題 {:?} は右ペイン {side:?} の内側",
        titled[0].visual_bounding_rect()
    );
    assert!(
        fixture
            .guide_step_titles()
            .iter()
            .any(|(text, _)| text == LONG),
        "読み上げの文言は全文"
    );

    // 既定の幅 (280 px) では収まり、省略しない
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle - vec2(80.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 280.0, "既定の幅");
    let row_text = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == LONG => {
            Some(text.galley.rows[0].text().to_string())
        }
        _ => None,
    });
    assert_eq!(row_text.as_deref(), Some(LONG));
}

#[test]
fn p8_the_guide_does_not_overlap_the_border_handle() {
    let fixture = Fixture::new("p8c");
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle");
    for label in [
        heading(0, true),
        heading(1, false),
        heading(2, false),
        heading(3, false),
    ] {
        let button = fixture.button_rect(&label);
        assert!(
            button.left() >= handle.right() - 1e-3,
            "「{label}」のボタンの左端 {} は境界の右端 {} 以上のはず",
            button.left(),
            handle.right()
        );
    }
}
