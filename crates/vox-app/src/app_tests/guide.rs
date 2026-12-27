//! 右ペインの「ガイド」の枠の画面のテスト (feature doc f022 の `### ガイドの枠`、検証項目 P7・P8)。
//!
//! 期待値は feature doc の literal。 見出しの文字は `▾ ① 基本補正` の形 (印、空白 1 つ、見出しの文字)。

use egui::accesskit::Role;
use vox_core::{
    AnalysisProgress, AutoPitchRecord, Cents, Command, F0Estimator, F0Track, NoteId, Pyin,
    TrackCorrection, TrackId, TrackRole,
};
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use super::auto_correction::{APPLY, CLEAR, CLEAR_SELECTED, Kind, plain, with_auto};
use super::fonts_layout::report_missing_app_fonts;
use super::*;
use crate::guide::{CoverVocalStep, GuideStage, cover_vocal_step};
use crate::theme;

/// 4 つの段階の見出しの文字 (印を除く) と、その段階の手順の題 (feature doc の表のとおり)。
pub(super) const STAGES: [(&str, &[&str]); 4] = [
    (
        "① 基本補正",
        &[
            "カラオケ音源を読み込む",
            "歌ってみたボーカルを読み込む",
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

/// ④-1 の説明の文 (手順の題ではない)。
const EXPORT_DESCRIPTION: &str = "カラオケと歌を合わせた、1 つの音源ファイルにします。";

/// ①-1 の案内の文 (カラオケのトラックが 1 つもないとき)。
const KARAOKE_OPTIONAL: &str = "カラオケ音源がなくても、次の手順へ進めます";

/// 文とボタンの文字の大きさ (px)。 行の高さと、文が折り返す位置は書体で変わるので、下の量は文の高さを測って求める。
const BODY_SIZE: f32 = 14.0;
/// 手順の下の文を折り返す幅 (px)。 右ペインが既定の幅のときと、最小の幅のとき。
const SENTENCE_WIDTH: f32 = 232.0;
const NARROW_SENTENCE_WIDTH: f32 = 152.0;
/// カラオケ音源がないときの ①-2 の歌い出しの文。
const ALIGNMENT_NO_KARAOKE: &str = "カラオケ音源を読み込むと、歌い出しを自動で合わせます";
/// 解析済みのボーカルにカラオケを読み込んだときの ①-2 の歌い出しの文。
const ALIGNMENT_NOT_YET: &str = "歌い出しは、まだ合わせていません";

/// `text` を幅 `width` で折り返した高さ。
fn wrapped_height(ctx: &egui::Context, text: &str, width: f32) -> f32 {
    ctx.fonts_mut(|fonts| {
        let font_id = egui::FontId::proportional(BODY_SIZE);
        fonts
            .layout(text.to_owned(), font_id, Color32::WHITE, width)
            .size()
            .y
    })
}

/// ボタンの高さ。 文字の行と上下の余白 12 px の和で、32 px 以上 (#417)。
fn button_height(ctx: &egui::Context) -> f32 {
    (text_row_height(ctx, BODY_SIZE) + 12.0).max(32.0)
}

/// 文の下に `判定する` などのボタンがある中身の高さ。 文、間 6 px、ボタン、下の余白 8 px の和。
fn sentence_and_button_height(ctx: &egui::Context, sentence: &str, width: f32) -> f32 {
    wrapped_height(ctx, sentence, width) + 6.0 + button_height(ctx) + 8.0
}

/// 案内の文があるときに、①-2 から下の行が下がる量 (px)。 文の高さと、下の余白 8 px の和。
fn karaoke_optional_shift(ctx: &egui::Context) -> f32 {
    wrapped_height(ctx, KARAOKE_OPTIONAL, SENTENCE_WIDTH) + 8.0
}

/// 判定していないカラオケを読み込むと、案内の文が `テンポとキーは、まだ判定していません` と `判定する` に替わり、①-2 から
/// 下の行が下がる量 (px)。 右ペインの幅で文を折り返す幅が `width` になる。
fn not_analyzed_extra(ctx: &egui::Context, width: f32) -> f32 {
    sentence_and_button_height(ctx, NOT_ANALYZED, width)
        - (wrapped_height(ctx, KARAOKE_OPTIONAL, width) + 8.0)
}

/// カラオケ音源がないときの ①-2 の歌い出しの文で、①-3 から下の行が下がる量 (px)。 文の高さと、下の余白 8 px の和。
fn alignment_no_karaoke_shift(ctx: &egui::Context) -> f32 {
    wrapped_height(ctx, ALIGNMENT_NO_KARAOKE, SENTENCE_WIDTH) + 8.0
}

/// 解析済みのボーカルにカラオケを読み込むと、歌い出しの文が `歌い出しは、まだ合わせていません` と `歌い出しを合わせる` に
/// 替わり、①-3 から下の行がさらに下がる量 (px)。
fn alignment_not_yet_extra(ctx: &egui::Context, width: f32) -> f32 {
    sentence_and_button_height(ctx, ALIGNMENT_NOT_YET, width)
        - (wrapped_height(ctx, ALIGNMENT_NO_KARAOKE, width) + 8.0)
}

/// ①-2 の歌い出しの行の文か (design doc の `### 文言` の ①-2 の表)。 行の中身は `vocal_alignment` のテストが確かめる。
fn is_alignment_text(text: &str) -> bool {
    [
        "カラオケ音源を読み込むと、歌い出しを自動で合わせます",
        "歌ってみたボーカルを読み込むと、歌い出しを自動で合わせます",
        "歌い出しは、まだ合わせていません",
        "ボーカルの位置を手で決めているため、自動では動かしていません",
    ]
    .contains(&text)
}
/// ①-1 の未判定の文と、ボタン。
const NOT_ANALYZED: &str = "テンポとキーは、まだ判定していません";
const ANALYZE: &str = "判定する";

/// ① の手順 4 の中身のラベル (説明の文、合わせる単位の行の名前、「揺れ」スライダーの名前と、値の `0%`〜`200%` の整数の形)。
fn is_manual_step_text(text: &str) -> bool {
    let is_percent = text.strip_suffix('%').is_some_and(|digits| {
        !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit())
            && digits.parse::<u32>().is_ok_and(|value| value <= 200)
    });
    text == "音符を上下にドラッグすると音の高さが、左右にドラッグすると開始位置が変わります。右端を左右にドラッグすると長さが変わります。右クリックで分割・結合・無音にできます。"
        || text == "合わせる単位"
        || text == "揺れ"
        || is_percent
}

/// 段階の見出しのボタンの文言。 開いていれば `▾`、閉じていれば `▸`。
fn heading(index: usize, open: bool) -> String {
    format!("{} {}", if open { "▾" } else { "▸" }, STAGES[index].0)
}

impl Fixture {
    /// ガイドの領域。
    pub(super) fn guide_area(&self) -> egui::Rect {
        must(self.app().layout().guide, "guide")
    }

    /// ガイドの領域の中にある、読み上げのノード (役割、文言、無効か、位置) を上から順に。
    pub(super) fn guide_nodes(&self) -> Vec<(Role, String, bool, egui::Rect)> {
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

    /// ガイドの領域の中の、ラベルの役割のノードのうち `任意` と ①-1 の案内の文のほか (手順の題) を上から順に。 ① の手順 4 の中身 (説明の文と
    /// 「揺れ」スライダーの名前・値) と、① の手順 3 の中身 (`キー`・`補正の強さ`・結果の行・知らせ。 手順 3 の題の行の下端から
    /// 手順 4 の題の行の上端までにあるラベル) は数えない。
    pub(super) fn guide_step_titles(&self) -> Vec<(String, bool)> {
        let step_3_body = self.step_3_body_range();
        self.guide_nodes()
            .into_iter()
            .filter(|(role, text, _, rect)| {
                *role == Role::Label
                    && text != "任意"
                    && text != KARAOKE_OPTIONAL
                    && !is_alignment_text(text)
                    && !is_manual_step_text(text)
                    && text != EXPORT_DESCRIPTION
                    && !step_3_body.is_some_and(|(top, bottom)| {
                        rect.center().y > top && rect.center().y < bottom
                    })
            })
            .map(|(_, text, disabled, _)| (text, disabled))
            .collect()
    }

    /// ① の手順 3 の題の行の下端から、手順 4 の題の行の上端までの範囲 (y)。 手順 3 と手順 4 の題が描かれていなければ `None`。
    fn step_3_body_range(&self) -> Option<(f32, f32)> {
        let title_3 = self.guide_part(Role::Label, STAGES[0].1[2])?.0;
        let title_4 = self.guide_part(Role::Label, STAGES[0].1[3])?.0;
        Some((title_3.center().y + 14.0, title_4.center().y - 14.0))
    }

    /// ガイドの領域の中の、押せる役割のノードの文言を上から順に。
    pub(super) fn guide_pressables(&self) -> Vec<String> {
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

    /// ガイドの領域の中に描いた、半径 9 px・線 1 px の丸の (中心, 線の色)。 上から順に。 色は問わない。
    pub(super) fn guide_circles(&self) -> Vec<(egui::Pos2, Color32)> {
        let area = self.guide_area();
        let mut circles: Vec<(egui::Pos2, Color32)> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle)
                    if area.contains(circle.center)
                        && circle.radius == 9.0
                        && circle.stroke.width == 1.0 =>
                {
                    Some((circle.center, circle.stroke.color))
                }
                _ => None,
            })
            .collect();
        circles.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        circles
    }

    /// `guide_circles` の中心だけ。 上から順に。
    pub(super) fn guide_circle_centers(&self) -> Vec<egui::Pos2> {
        self.guide_circles()
            .into_iter()
            .map(|(center, _)| center)
            .collect()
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

// ---- P8: 開いている段階の手順だけを出し、使えない手順は無効の表示にする ----

#[test]
fn p8_only_the_open_stage_steps_are_shown_disabled() {
    let mut fixture = Fixture::new("p8");
    for (index, (_, titles)) in STAGES.iter().enumerate() {
        if index > 0 {
            fixture.click_button(&heading(index, false));
        }
        let shown = fixture.guide_step_titles();
        // ① の手順 1 (f062)・手順 2 (J12)・手順 3 (f062)・手順 4 (f056) と、④ の手順 1 (f149) は有効。 ② と ③ の手順は
        // すべて無効
        let enabled = index == 0 || index == 3;
        let expected: Vec<(String, bool)> = titles
            .iter()
            .map(|t| ((*t).to_string(), !enabled))
            .collect();
        assert_eq!(
            shown, expected,
            "{} を開いたときの手順の題 (題、無効か) を上から順に",
            STAGES[index].0
        );
        // 押せる部品は 4 つの見出しだけ。 ただし ① を開いたときは、手順 1 と手順 2 の `読み込む…` が ① の見出しの下に、手順 3 の
        // `キー`・`弱い`・`ふつう`・`強い`・タイミングの強さの 4 つの項目・`補正する`・`補正を取り消す` がその下に、手順 4 の `半音に合わせる`・`拍に合わせる`・`合わせる単位`・`揺れ` が
        // ② の見出しの上に加わる。 ④ を開いたときは、④ の見出しの下に `MIX 音源を書き出す…` が加わる
        let mut expected_pressables: Vec<String> = (0..4).map(|i| heading(i, i == index)).collect();
        if index == 0 {
            for (offset, label) in [
                "読み込む…",
                "読み込む…",
                "キー",
                "弱い",
                "ふつう",
                "強い",
                "タイミングの強さ: しない",
                "タイミングの強さ: 弱い",
                "タイミングの強さ: ふつう",
                "タイミングの強さ: 強い",
                "補正する",
                "補正を取り消す",
                "半音に合わせる",
                "拍に合わせる",
                "合わせる単位",
                "揺れ",
            ]
            .into_iter()
            .enumerate()
            {
                expected_pressables.insert(1 + offset, label.to_string());
            }
        }
        if index == 3 {
            expected_pressables.push("MIX 音源を書き出す…".to_string());
        }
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
        // 丸の数と線の色: 有効の手順 (① の手順 1〜4 と ④ の手順 1) だけ `TEXT`、ほかはすべて無効の色 `WEAK_TEXT`
        let colors: Vec<Color32> = fixture
            .guide_circles()
            .into_iter()
            .map(|(_, color)| color)
            .collect();
        let expected_colors: Vec<Color32> = (0..titles.len())
            .map(|_| {
                if enabled {
                    theme::TEXT
                } else {
                    theme::WEAK_TEXT
                }
            })
            .collect();
        assert_eq!(colors, expected_colors, "{} の丸の線の色", STAGES[index].0);
    }
}

#[test]
fn p8_step_rows_are_28_px_high_with_the_circle_left_of_the_title() {
    let fixture = Fixture::new("p8b");
    let circles = fixture.guide_circle_centers();
    assert_eq!(circles.len(), 4);
    let ctx = &fixture.harness.ctx;
    let button = button_height(ctx);
    // キーのコンボの高さは、ツールバーのキーの選択と同じ 32 px (#417)
    let key = 32.0;
    for (index, pair) in circles.windows(2).enumerate() {
        // 手順の題の行は 28 px。 手順 1 と手順 2 の下には、高さ 32 px のボタンの行が 1 つずつある (J12、f062、#417)。
        // 手順 1 の下には、さらに案内の文と余白がある (カラオケ音源がないとき。 f130)。 手順 2 の下にも、歌い出しの文と余白がある (f135)
        // 手順 3 の下には、キー・補正の強さ・タイミングの強さ・ボタンの行と 8 px の余白がある (f062、f141)。 どのボタンも
        // 共通の Style の余白を使うので、ボタンの高さは文字の行と上下の余白 12 px で、32 px 以上 (#417)。 タイミングの強さは右ペインの
        // 既定の幅で 2 行に折り返し、行の間は 6 px
        let expected = match index {
            0 => f64::from(28.0 + 32.0 + karaoke_optional_shift(ctx)),
            1 => f64::from(28.0 + 32.0 + alignment_no_karaoke_shift(ctx)),
            // 手順の行 28 px、キーの行、間 6 px、補正の強さ、間 6 px、タイミングの強さの 2 行、間 6 px、ボタン、余白 8 px
            2 => f64::from(
                28.0 + key + 6.0 + button + 6.0 + (2.0 * button + 6.0) + 6.0 + button + 8.0,
            ),
            _ => 28.0,
        };
        assert_close(
            f64::from(pair[1].y - pair[0].y),
            expected,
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

// ---- J12: ガイドの ①-2 (歌ってみたボーカルの読み込みと、音符に分けた結果) ----

/// `hold` の間は止まる推定器 (止める・止めないを途中で切り替えられる)。
struct HoldingEstimator {
    inner: Pyin,
    hold: AtomicBool,
    entered: AtomicUsize,
}

impl HoldingEstimator {
    fn new() -> Arc<HoldingEstimator> {
        Arc::new(HoldingEstimator {
            inner: Pyin::new(),
            hold: AtomicBool::new(false),
            entered: AtomicUsize::new(0),
        })
    }
}

impl F0Estimator for HoldingEstimator {
    fn estimate(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track> {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.hold.load(Ordering::SeqCst) {
            if progress.is_cancelled() {
                return None;
            }
            assert!(Instant::now() < deadline, "止めた推定器が解放されない");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.inner.estimate(pcm, sample_rate, progress)
    }
}

/// 1 つの音符 (0.1〜0.5 秒、A4) だけを持つ 1 秒・48000 Hz の歌声の WAV。
pub(super) fn one_note_wav() -> Vec<u8> {
    let samples = note_sequence(
        48000,
        1.0,
        &[SynthNote {
            start: 0.1,
            end: 0.5,
            cents: 6900.0,
        }],
    );
    wav_f32(1, 48000, &samples)
}

/// 2 つの音符を持つ 1 秒・48000 Hz の歌声の WAV。
pub(super) fn two_note_wav() -> Vec<u8> {
    let samples = note_sequence(
        48000,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    );
    wav_f32(1, 48000, &samples)
}

/// 済みの印の緑 (`#5FD38D`)。
const DONE_GREEN: Color32 = Color32::from_rgb(0x5F, 0xD3, 0x8D);

pub(super) fn must_part(part: Option<(egui::Rect, bool)>) -> (egui::Rect, bool) {
    assert!(part.is_some(), "部品が表示されている");
    part.unwrap_or((egui::Rect::NOTHING, false))
}

impl Fixture {
    /// 推定器を差したセッションで起動する (自動の解析はしない)。
    pub(super) fn with_estimator(
        label: &str,
        estimator: Arc<dyn F0Estimator + Send + Sync>,
    ) -> Fixture {
        Fixture::with_config(label, move |config, _| {
            config.analysis_estimator = Some(estimator);
            config.auto_analyze = false;
        })
    }

    /// ガイドの手順 2 の結果の文 (手順 2 の題の行から手順 3 の題の行の手前までの、手順の題と `任意` のほかのラベル)。 なければ
    /// `None`。 2 つ以上あれば失敗する。
    fn guide_result_text(&self) -> Option<String> {
        let step_2_top = self
            .guide_part(Role::Label, STAGES[0].1[1])
            .map_or(f32::NEG_INFINITY, |(rect, _)| rect.center().y - 14.0);
        let step_3_top = self
            .guide_part(Role::Label, STAGES[0].1[2])
            .map_or(f32::INFINITY, |(rect, _)| rect.center().y - 14.0);
        let mut found: Vec<String> = self
            .guide_nodes()
            .into_iter()
            .filter(|(role, text, _, rect)| {
                *role == Role::Label
                    && rect.center().y >= step_2_top
                    && rect.center().y < step_3_top
                    && text != "任意"
                    && !STAGES[0].1.contains(&text.as_str())
                    && !is_alignment_text(text)
                    && !is_manual_step_text(text)
            })
            .map(|(_, text, _, _)| text)
            .collect();
        assert!(found.len() <= 1, "結果の文は 1 つまで: {found:?}");
        found.pop()
    }

    /// ① の手順 `step` (0 から) の行と、その下の行の中にある、読み上げのノード (上から順)。 手順の題の行の上端から、次の手順の
    /// 題の行の上端までを範囲にする (最後の手順は下端まで)。
    pub(super) fn guide_step_nodes(&self, step: usize) -> Vec<(Role, String, bool, egui::Rect)> {
        let row_top = |index: usize| -> f32 {
            let title = must_part(self.guide_part(Role::Label, STAGES[0].1[index])).0;
            title.center().y - 14.0
        };
        let top = row_top(step);
        let bottom = if step + 1 < STAGES[0].1.len() {
            row_top(step + 1)
        } else {
            f32::INFINITY
        };
        self.guide_nodes()
            .into_iter()
            .filter(|(_, _, _, rect)| rect.center().y >= top && rect.center().y < bottom)
            .collect()
    }

    /// ① の手順 `step` の中の、役割が `role` で文言が `label` のノードの (位置、無効か)。
    pub(super) fn guide_step_part(
        &self,
        step: usize,
        role: Role,
        label: &str,
    ) -> Option<(egui::Rect, bool)> {
        self.guide_step_nodes(step)
            .into_iter()
            .find(|(found_role, text, _, _)| *found_role == role && text == label)
            .map(|(_, _, disabled, rect)| (rect, disabled))
    }

    /// ステータス表示の行 `解析しています: <name> <進捗>%` の進捗。 その行がなければ `None`。
    fn status_analysis_percent(&self, name: &str) -> Option<u8> {
        let prefix = format!("解析しています: {name} ");
        self.harness
            .root()
            .children_recursive()
            .filter_map(|node| node_text(&node))
            .find_map(|text| {
                text.strip_prefix(&prefix)
                    .and_then(|rest| rest.strip_suffix('%'))
                    .and_then(|digits| digits.parse().ok())
            })
    }

    /// ガイドの領域の中の、役割が `role` で文言が `label` のノードの (位置、無効か)。
    pub(super) fn guide_part(&self, role: Role, label: &str) -> Option<(egui::Rect, bool)> {
        self.guide_nodes()
            .into_iter()
            .find(|(found_role, text, _, _)| *found_role == role && text == label)
            .map(|(_, _, disabled, rect)| (rect, disabled))
    }

    /// ガイドの領域の中の、緑 (`#5FD38D`) で塗った半径 9 px の丸の中心。
    pub(super) fn done_marks(&self) -> Vec<egui::Pos2> {
        let area = self.guide_area();
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle)
                    if area.contains(circle.center)
                        && circle.radius == 9.0
                        && circle.fill == DONE_GREEN =>
                {
                    Some(circle.center)
                }
                _ => None,
            })
            .collect()
    }

    /// ガイドの領域の中の、白い線分 (済みの印のチェック) の 2 点。
    fn white_check_segments(&self) -> Vec<[egui::Pos2; 2]> {
        let area = self.guide_area();
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == Color32::WHITE && area.contains(points[0]) =>
                {
                    Some(points)
                }
                _ => None,
            })
            .collect()
    }

    /// 識別子 `track` の解析結果の音符の数。 解析結果がなければ `None`。
    fn note_count(&self, track: TrackId) -> Option<usize> {
        self.analysis_of(track).map(|analysis| {
            analysis
                .phrases
                .iter()
                .map(|phrase| phrase.notes().len())
                .sum()
        })
    }

    /// ドキュメントのトラックの役割 (トラック一覧の順)。
    fn roles(&self) -> Vec<TrackRole> {
        self.session()
            .document()
            .tracks()
            .iter()
            .map(|track| track.role)
            .collect()
    }

    /// 推定器が `count` 回目に入るまで描画する。
    fn wait_entered(&mut self, estimator: &HoldingEstimator, count: usize) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while estimator.entered.load(Ordering::SeqCst) < count {
            self.harness.step();
            assert!(Instant::now() < deadline, "推定器に入らない");
            std::thread::yield_now();
        }
    }

    /// 手順 2 が「番号 `2`、結果の文なし、ボタンは有効の `読み込む…` だけ」の表示か (J12 の 1 行目)。
    fn assert_no_vocal_display(&self) {
        assert_eq!(self.guide_result_text(), None);
        assert_eq!(self.number_text_count(2), 1, "番号 2 が描かれている");
        assert_eq!(self.done_marks(), Vec::<egui::Pos2>::new());
        assert_eq!(self.white_check_segments().len(), 0);
        assert_eq!(
            self.guide_step_part(1, Role::Button, "読み込む…")
                .map(|part| part.1),
            Some(false),
            "`読み込む…` は有効"
        );
        assert_eq!(self.guide_part(Role::Button, "＋ 追加"), None);
    }
}

#[test]
fn j12_no_vocal_shows_the_number_and_load_button() {
    let fixture = Fixture::new("j12-none");
    assert_eq!(fixture.track_count(), 0);
    fixture.assert_no_vocal_display();
    // 手順 1〜4 の題は有効 (無効の色でない)
    assert_eq!(
        fixture.guide_step_titles(),
        vec![
            ("カラオケ音源を読み込む".to_string(), false),
            ("歌ってみたボーカルを読み込む".to_string(), false),
            ("ボーカルを自動補正".to_string(), false),
            ("気になるところを手で直す".to_string(), false),
        ]
    );
    // 番号の丸 (手順 2 の丸は有効の色)
    let circles = fixture.guide_circle_centers();
    assert_eq!(circles.len(), 4);
    let step_2_circle_color = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Circle(circle)
            if circle.center == circles[1]
                && circle.radius == 9.0
                && circle.stroke.width == 1.0 =>
        {
            Some(circle.stroke.color)
        }
        _ => None,
    });
    assert_eq!(step_2_circle_color, Some(theme::TEXT));
    // 配置: ボタンは手順 2 の行の下の行 (32 px) で、題と同じ左端から始まる
    let (button, _) = must_part(fixture.guide_step_part(1, Role::Button, "読み込む…"));
    let (title, _) = must_part(fixture.guide_part(Role::Label, "歌ってみたボーカルを読み込む"));
    assert_close(
        f64::from(button.center().y - circles[1].y),
        30.0,
        "ボタンの行の中心は手順 2 の行の中心の 30 px 下 (28 / 2 + 32 / 2)",
    );
    assert_close(
        f64::from(button.left()),
        f64::from(title.left()),
        "ボタンの左端は題の左端",
    );
    // 手順 3 の行は結果の行と歌い出しの文の下 (手順 2 の行 28 px + 結果の行 32 px + 歌い出しの文と余白。 文の高さは書体と折り返しで変わる)
    assert_close(
        f64::from(circles[2].y - circles[1].y),
        f64::from(28.0 + 32.0 + alignment_no_karaoke_shift(&fixture.harness.ctx)),
        "手順 3 の丸は手順 2 の丸から、行 2 つと歌い出しの文の分だけ下",
    );
}

#[test]
fn j12_running_analysis_shows_analyzing_even_when_analysis_exists() {
    let estimator = HoldingEstimator::new();
    let mut fixture = Fixture::with_estimator("j12-running", estimator.clone());
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);

    // 解析結果がなく、ジョブが動いている: 番号と `音符に分けています…`、`＋ 追加`
    estimator.hold.store(true, Ordering::SeqCst);
    fixture.choose_notes();
    fixture.wait_entered(&estimator, 1);
    assert!(fixture.session().analysis_running(TrackId(1)));
    assert_eq!(fixture.note_count(TrackId(1)), None);
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けています… 0%")
    );
    assert_eq!(fixture.number_text_count(2), 1);
    assert_eq!(fixture.done_marks(), Vec::<egui::Pos2>::new());
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());
    assert_eq!(fixture.guide_step_part(1, Role::Button, "読み込む…"), None);

    // 終わると、結果を持つ表示
    estimator.hold.store(false, Ordering::SeqCst);
    fixture.wait_jobs();
    assert_eq!(fixture.note_count(TrackId(1)), Some(2));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（2 個）")
    );

    // 解析結果を持つ表示対象を解析し直している間 (結果と実行中が重なる): `音符に分けています…` が優先
    estimator.hold.store(true, Ordering::SeqCst);
    fixture.choose_notes();
    fixture.wait_entered(&estimator, 2);
    assert!(fixture.session().analysis_running(TrackId(1)));
    assert_eq!(fixture.note_count(TrackId(1)), Some(2));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けています… 0%")
    );
    assert_eq!(fixture.number_text_count(2), 1, "番号 2 が描かれている");
    assert_eq!(fixture.done_marks(), Vec::<egui::Pos2>::new());
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());

    estimator.hold.store(false, Ordering::SeqCst);
    fixture.wait_jobs();
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（2 個）")
    );
}

#[test]
fn j12_analyzed_shows_the_check_and_note_count() {
    report_missing_app_fonts("j12_analyzed_shows_the_check_and_note_count");
    // 音符 0 個 (無音) の解析結果
    let (mut fixture, gate) = Fixture::with_gate("j12-zero", false);
    gate.release();
    let path = fixture.tmp.write("silent.wav", &silent_wav(1, &[]));
    fixture.load(&path);
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.note_count(TrackId(1)), Some(0));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（0 個）")
    );
    assert_eq!(
        fixture.number_text_count(2),
        0,
        "済みの印の位置に番号 2 がない"
    );
    assert_eq!(fixture.done_marks().len(), 1);
    assert_eq!(fixture.white_check_segments().len(), 2);
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());
    assert_eq!(fixture.guide_step_part(1, Role::Button, "読み込む…"), None);

    // 音符 1 個
    let (mut fixture, gate) = Fixture::with_gate("j12-one", false);
    gate.release();
    let path = fixture.tmp.write("one.wav", &one_note_wav());
    fixture.load(&path);
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.note_count(TrackId(1)), Some(1));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（1 個）")
    );

    // 音符 2 個: 済みの印は番号の丸と同じ中心・半径 9 px の `#5FD38D` の塗りの丸と、白の 2 本線のチェック
    let (mut fixture, gate) = Fixture::with_gate("j12-two", false);
    gate.release();
    let path = fixture.tmp.write("two.wav", &two_note_wav());
    fixture.load(&path);
    // 書体で文の行数が変わらないように、右ペインを広げて文を 1 行にする (既定の幅での折り返しは R14 で確かめる)
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle - vec2(60.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 340.0, "右ペインの幅");
    let before = fixture.guide_circle_centers()[1];
    assert_eq!(fixture.number_text_count(2), 1);
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.note_count(TrackId(1)), Some(2));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（2 個）")
    );
    assert_eq!(fixture.number_text_count(2), 0);
    assert_eq!(fixture.done_marks(), vec![before], "番号の丸と同じ中心");
    assert_eq!(
        fixture.guide_circle_centers().len(),
        3,
        "手順 1・3・4 の番号の丸だけが残る"
    );
    let segments = fixture.white_check_segments();
    assert_eq!(segments.len(), 2);
    for segment in &segments {
        for point in segment {
            assert!(
                (point.x - before.x).abs() <= 9.0 && (point.y - before.y).abs() <= 9.0,
                "チェックの点 {point:?} は印の丸 {before:?} の内側"
            );
        }
    }
    // 2 本線がつながっている (1 本目の終点が 2 本目の始点)
    assert_eq!(segments[0][1], segments[1][0]);

    // 配置: 結果の行は手順 2 の行の下の行 (32 px)。 文は題と同じ左端から、間 8 px を空けてボタン
    let (sentence, _) = must_part(fixture.guide_part(Role::Label, "音符に分けました（2 個）"));
    let (button, _) = must_part(fixture.guide_part(Role::Button, "＋ 追加"));
    let (title, _) = must_part(fixture.guide_part(Role::Label, "歌ってみたボーカルを読み込む"));
    assert_close(
        f64::from(sentence.center().y - before.y),
        30.0,
        "文の行の中心は手順 2 の行の中心の 30 px 下",
    );
    assert_close(
        f64::from(button.center().y - before.y),
        30.0,
        "ボタンの行の中心は手順 2 の行の中心の 30 px 下",
    );
    assert_close(
        f64::from(sentence.left()),
        f64::from(title.left()),
        "文の左端は題の左端",
    );
    assert_close(
        f64::from(button.left() - sentence.right()),
        8.0,
        "文とボタンの間",
    );
}

#[test]
fn j12_not_analyzed_shows_the_number_and_not_yet() {
    // キャンセルの後
    let (mut fixture, gate) = Fixture::with_gate("j12-cancel", false);
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);
    fixture.choose_notes();
    fixture.wait_started(&gate);
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けています… 0%")
    );
    fixture.click_button("キャンセル");
    fixture.wait_jobs();
    assert_eq!(fixture.note_count(TrackId(1)), None);
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("まだ音符に分けていません")
    );
    assert_eq!(fixture.number_text_count(2), 1);
    assert_eq!(fixture.done_marks(), Vec::<egui::Pos2>::new());
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());
    assert_eq!(fixture.guide_step_part(1, Role::Button, "読み込む…"), None);

    // Undo の後
    let (mut fixture, gate) = Fixture::with_gate("j12-undo", false);
    gate.release();
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（2 個）")
    );
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.note_count(TrackId(1)), None);
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("まだ音符に分けていません")
    );
    assert_eq!(fixture.number_text_count(2), 1);
    assert_eq!(fixture.done_marks(), Vec::<egui::Pos2>::new());
    assert_eq!(fixture.white_check_segments().len(), 0);

    // 失敗の後
    let (mut fixture, gate) = Fixture::with_gate("j12-failed", true);
    gate.set_panic(true);
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);
    // 自動の解析が始まり、推定器が panic して失敗するまで待つ
    fixture.wait_started(&gate);
    fixture.wait_jobs();
    assert_eq!(
        fixture.error_messages(),
        [
            "「vocal」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「音符を解析し直す」でやり直してください。"
        ]
    );
    assert!(!fixture.session().analysis_running(TrackId(1)));
    assert_eq!(fixture.note_count(TrackId(1)), None);
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("まだ音符に分けていません")
    );
}

#[test]
fn j12_state_follows_the_display_target() {
    let (mut fixture, gate) = Fixture::with_gate("j12-target", false);
    gate.release();
    // 上の行 (識別子 1) は解析しない。 下の行 (識別子 2) だけ解析する
    let upper = fixture.tmp.write("upper.wav", &two_note_wav());
    let lower = fixture.tmp.write("lower.wav", &one_note_wav());
    fixture.load(&upper);
    fixture.load(&lower);
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(2)));
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.note_count(TrackId(1)), None);
    assert_eq!(fixture.note_count(TrackId(2)), Some(1));
    let karaoke = fixture.tmp.write("karaoke.wav", &two_note_wav());
    fixture.start_load("カラオケ音源", &karaoke);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 3);

    // 下の行 (解析結果あり) を選んでいる (一番上の行はカラオケ音源)
    fixture.click_row(2);
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（1 個）")
    );
    // 上の行 (解析結果なし) を選ぶ
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(1)));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("まだ音符に分けていません")
    );
    // 下の行に戻す
    fixture.click_row(2);
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（1 個）")
    );
    // カラオケ音源 (表示順で最も上) を選ぶと、表示順で最も上の歌ってみたボーカル (解析結果なし) の状態
    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(TrackId(3)));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("まだ音符に分けていません")
    );
}

#[test]
fn j12_buttons_open_the_cover_vocal_dialog() {
    let mut fixture = Fixture::new("j12-dialog");
    let first = fixture.tmp.write("first.wav", &two_note_wav());
    let second = fixture.tmp.write("second.wav", &one_note_wav());

    // `読み込む…`: ファイル選択のダイアログが開き (積んだ答えが取り出される)、選んだファイルが歌ってみたボーカルになる
    fixture.dialog.push(Some(first));
    let (button, _) = must_part(fixture.guide_step_part(1, Role::Button, "読み込む…"));
    fixture.click_at(button.center());
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 0);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.roles(), vec![TrackRole::CoverVocal]);

    // `＋ 追加`: 同じ操作で 2 つ目の歌ってみたボーカルを読み込む
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());
    fixture.dialog.push(Some(second));
    fixture.click_button("＋ 追加");
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 0);
    fixture.wait_jobs_and_reopen();
    assert_eq!(
        fixture.roles(),
        vec![TrackRole::CoverVocal, TrackRole::CoverVocal]
    );

    // キャンセルすると何も読み込まない
    fixture.dialog.push(None);
    fixture.click_button("＋ 追加");
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 0);
    fixture.wait_jobs();
    assert_eq!(fixture.track_count(), 2);
}

#[test]
fn j12_a_load_chosen_in_the_frame_of_the_close_request_does_not_start() {
    let mut fixture = Fixture::new("j12-closing");
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.dialog.push(Some(path));
    let (button, disabled) = must_part(fixture.guide_step_part(1, Role::Button, "読み込む…"));
    assert!(!disabled);
    let pos = button.center();
    fixture.frame_with(vec![pointer_moved(pos)]);
    fixture.frame_with(vec![primary_button(pos, true)]);
    // ボタンを押す操作 (ボタンを離す) と同じフレームに、ウィンドウを閉じる要求を届ける
    fixture
        .harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    fixture.frame_with(vec![primary_button(pos, false)]);

    assert!(fixture.session().jobs().is_empty());
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(
        fixture.dialog.answers.lock().unwrap().len(),
        1,
        "ファイル選択のダイアログは開かれない"
    );
}

/// 閉じる処理の最中 (閉じる要求の後の描画) は、ガイドの `読み込む…` が無効で、押しても読み込みを始めない。
#[test]
fn j12_the_load_button_is_disabled_while_closing() {
    let mut fixture = Fixture::new("j12-closing-disabled");
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.dialog.push(Some(path));
    let (_, disabled) = must_part(fixture.guide_step_part(1, Role::Button, "読み込む…"));
    assert!(!disabled, "閉じる要求の前は有効");

    fixture.push_close();
    fixture.harness.step();
    let (button, disabled) = must_part(fixture.guide_step_part(1, Role::Button, "読み込む…"));
    assert!(disabled, "閉じる要求の後は無効");
    fixture.click_at(button.center());
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 1);
}

/// `guide::show` の `load_enabled` を直接確かめる。 `false` なら ①-1 と ①-2 のボタンは無効で押せず、`true` なら押せる。
#[test]
fn j12_show_disables_the_button_when_load_is_not_enabled() {
    for (load_enabled, expected_disabled) in [(false, true), (true, false)] {
        let cover_pressed = std::rc::Rc::new(std::cell::Cell::new(false));
        let karaoke_pressed = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen_cover = std::rc::Rc::clone(&cover_pressed);
        let seen_karaoke = std::rc::Rc::clone(&karaoke_pressed);
        let mut stage = GuideStage::Basic;
        let mut snap = true;
        let mut beat = true;
        let mut unit = vox_core::SnapUnit::default();
        let mut strength = crate::auto_correction::CorrectionStrength::default();
        let mut timing_strength = crate::auto_correction::TimingStrength::default();
        let scale = crate::note_section::ScaleView {
            availability: crate::availability::Availability::when(false, || None),
            modulation_percent: 100,
            drift_percent: 100,
        };
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 400.0))
            .allow_missing_glyphs()
            .build_ui(move |ui| {
                let rect = ui.max_rect();
                let output = crate::guide::show(
                    ui,
                    rect,
                    &mut stage,
                    crate::guide::GuideView {
                        cover: crate::guide::CoverVocalStep::NoVocal,
                        karaoke: crate::guide::KaraokeStep::NoKaraoke,
                        karaoke_analysis: crate::availability::Availability::ENABLED,
                        notes_analysis: crate::availability::Availability::ENABLED,
                        alignment: None,
                        alignment_availability: crate::availability::Availability::ENABLED,
                        correction_done: false,
                        load_enabled,
                        snap_to_semitone: &mut snap,
                        snap_to_beat: &mut beat,
                        snap_unit: &mut unit,
                        scale: &scale,
                        export: crate::guide::ExportStep {
                            percent: None,
                            result: None,
                            enabled: true,
                        },
                        correction: crate::guide::CorrectionView {
                            key: vox_core::SongKey::default(),
                            strength: &mut strength,
                            timing_strength: &mut timing_strength,
                            apply: crate::availability::Availability::when(false, || None),
                            clear: crate::availability::Availability::when(false, || None),
                            result: Vec::new(),
                            notices: Vec::new(),
                        },
                    },
                );
                seen_cover.set(seen_cover.get() | output.load_requested);
                seen_karaoke.set(seen_karaoke.get() | output.karaoke_load_requested);
            });
        harness.run();
        // `読み込む…` は ①-1 (上、カラオケ) と ①-2 (下、歌ってみたボーカル) の 2 つ
        let mut buttons: Vec<_> = harness
            .query_all_by_role_and_label(Role::Button, "読み込む…")
            .collect();
        assert_eq!(buttons.len(), 2, "load_enabled = {load_enabled}");
        buttons.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        for button in &buttons {
            assert_eq!(
                button.accesskit_node().is_disabled(),
                expected_disabled,
                "load_enabled = {load_enabled} のとき、無効か"
            );
        }
        buttons[0].click();
        harness.run();
        assert_eq!(
            (cover_pressed.get(), karaoke_pressed.get()),
            (false, load_enabled),
            "①-1 のボタン: load_enabled = {load_enabled}"
        );
        let mut buttons: Vec<_> = harness
            .query_all_by_role_and_label(Role::Button, "読み込む…")
            .collect();
        buttons.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        buttons[1].click();
        harness.run();
        assert_eq!(
            cover_pressed.get(),
            load_enabled,
            "①-2 のボタン: load_enabled = {load_enabled}"
        );
    }
}

/// 右ペインが最小の幅 (200 px) のときも、文は省かずに折り返し、ボタンはガイドの領域の内側にあって押せる。
#[test]
fn j12_the_buttons_stay_inside_the_narrowest_side_pane() {
    let (mut fixture, gate) = Fixture::with_gate("j12-narrow", false);
    gate.release();
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    let area = fixture.guide_area().expand(1e-3);

    // 歌ってみたボーカルがない: ①-1 と ①-2 の `読み込む…`、①-3 の 5 つのボタン
    for (step, label) in [
        (0, "読み込む…"),
        (1, "読み込む…"),
        (2, "補正する"),
        (2, "補正を取り消す"),
        (2, "弱い"),
        (2, "ふつう"),
        (2, "強い"),
    ] {
        let button = must_part(fixture.guide_step_part(step, Role::Button, label)).0;
        assert!(
            area.contains_rect(button),
            "①-{} の {label} {button:?} は {area:?} の内側",
            step + 1
        );
    }

    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);
    // 文ごとに、文もボタンも内側にある。 文の読み上げの文言は全文のまま
    fixture.choose_notes();
    fixture.wait_jobs();
    let mut sentence = "音符に分けました（2 個）";
    for round in 0..2 {
        let found = fixture.harness.query_by_label(sentence);
        assert!(found.is_some(), "「{sentence}」の文がある");
        let label = found.map_or(egui::Rect::NOTHING, |node| node.rect());
        let button = must_rect(fixture.query_part(Role::Button, "＋ 追加"));
        assert!(
            area.contains_rect(label),
            "文 {label:?} は {area:?} の内側 ({sentence})"
        );
        assert!(
            area.contains_rect(button),
            "ボタン {button:?} は {area:?} の内側 ({sentence})"
        );
        assert!(
            label.right() <= button.left(),
            "文 {label:?} はボタン {button:?} の左 ({sentence})"
        );
        let elided = fixture
            .clipped_shapes()
            .into_iter()
            .find_map(|(_, shape)| match shape {
                Shape::Text(text) if text.galley.text() == sentence => Some(text.galley.elided),
                _ => None,
            });
        assert_eq!(elided, Some(false), "「{sentence}」を省かない");
        if round == 0 {
            // Undo で解析結果をなくして、もう 1 つの (長い) 文を確かめる
            fixture.edit_menu("元に戻す");
            sentence = "まだ音符に分けていません";
        }
    }

    // 押すと、歌ってみたボーカルの読み込みのダイアログが開く
    let second = fixture.tmp.write("second.wav", &one_note_wav());
    fixture.dialog.push(Some(second));
    fixture.click_button("＋ 追加");
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 0);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 2);
}

/// A の解析中に A の読み込みを元に戻して別のボーカル B を読み込むと、A の解析は ①-2 に出ない (f178)。
#[test]
fn f178_the_guide_does_not_show_the_analysis_of_an_undone_vocal() {
    let estimator = HoldingEstimator::new();
    let mut fixture = Fixture::with_estimator("f178-guide", estimator.clone());
    let a = fixture.tmp.write("a.wav", &two_note_wav());
    fixture.load(&a);
    estimator.hold.store(true, Ordering::SeqCst);
    fixture.choose_notes();
    fixture.wait_entered(&estimator, 1);
    assert_eq!(
        cover_vocal_step(fixture.session(), None),
        CoverVocalStep::Analyzing { percent: 0 }
    );

    assert!(fixture.session_mut().undo());
    fixture.harness.run_steps(3);
    let b = fixture.tmp.write("b.wav", &one_note_wav());
    fixture.start_load("歌ってみたボーカル", &b);
    let deadline = Instant::now() + WAIT_LIMIT;
    while fixture.track_count() == 0 {
        fixture.harness.step();
        assert!(Instant::now() < deadline, "B が加わらない");
        std::thread::yield_now();
    }

    assert_eq!(
        cover_vocal_step(fixture.session(), None),
        CoverVocalStep::NotAnalyzed
    );
    estimator.hold.store(false, Ordering::SeqCst);
    fixture.wait_jobs();
}

// ---- GC1・GC2 (f062): ①-2 の進み具合と、①-1 の読み込みのボタン ----

/// 進捗 0 (推定器に入る前で止めた間) の ①-2 の文は、ステータス表示の行と同じ `0` になる。 終わると結果の文になる。
#[test]
fn gc1_analyzing_text_shows_the_same_percent_as_the_status_row_at_zero() {
    let estimator = HoldingEstimator::new();
    let mut fixture = Fixture::with_estimator("gc1-zero", estimator.clone());
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);

    estimator.hold.store(true, Ordering::SeqCst);
    fixture.choose_notes();
    fixture.wait_entered(&estimator, 1);
    assert_eq!(fixture.status_analysis_percent("vocal"), Some(0));
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けています… 0%")
    );
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());

    estimator.hold.store(false, Ordering::SeqCst);
    fixture.wait_jobs();
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（2 個）")
    );
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());
}

/// 解析が進んだ後 (推定器の推定を終えた後。 79 以上 99 以下) の ①-2 の文は、ステータス表示の行と同じ値になる。
#[test]
fn gc1_analyzing_text_shows_the_same_percent_as_the_status_row_late_in_the_run() {
    let (mut fixture, gate) = Fixture::with_gate("gc1-late", false);
    gate.set_late(true);
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);
    fixture.choose_notes();
    let deadline = Instant::now() + WAIT_LIMIT;
    while !gate.inner_done() {
        fixture.harness.step();
        assert!(Instant::now() < deadline, "推定器が推定を終えない");
        std::thread::yield_now();
    }
    fixture.harness.run();
    assert!(fixture.session().analysis_running(TrackId(1)));
    let percent = fixture.status_analysis_percent("vocal");
    assert!(
        percent.is_some_and(|p| (79..=99).contains(&p)),
        "ステータス表示の行の進捗: {percent:?}"
    );
    let expected = format!("音符に分けています… {}%", percent.unwrap_or(0));
    assert_eq!(fixture.guide_result_text(), Some(expected));
    assert!(fixture.guide_part(Role::Button, "＋ 追加").is_some());

    gate.release();
    fixture.wait_jobs();
    assert_eq!(
        fixture.guide_result_text().as_deref(),
        Some("音符に分けました（2 個）")
    );
}

/// `guide::show` に `CoverVocalStep::Analyzing` を直接渡し、①-2 の文が進捗の値をそのまま `{percent}%` で出すことを確かめる
/// (進捗 0 と、ジョブでは止めにくい 100。 境界の両側)。
#[test]
fn gc1_show_writes_the_percent_of_analyzing_as_given() {
    for (percent, expected) in [
        (0_u8, "音符に分けています… 0%"),
        (1, "音符に分けています… 1%"),
        (99, "音符に分けています… 99%"),
        (100, "音符に分けています… 100%"),
    ] {
        let mut stage = GuideStage::Basic;
        let mut snap = true;
        let mut beat = true;
        let mut unit = vox_core::SnapUnit::default();
        let mut strength = crate::auto_correction::CorrectionStrength::default();
        let mut timing_strength = crate::auto_correction::TimingStrength::default();
        let scale = crate::note_section::ScaleView {
            availability: crate::availability::Availability::when(false, || None),
            modulation_percent: 100,
            drift_percent: 100,
        };
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 400.0))
            .allow_missing_glyphs()
            .build_ui(move |ui| {
                let rect = ui.max_rect();
                crate::guide::show(
                    ui,
                    rect,
                    &mut stage,
                    crate::guide::GuideView {
                        cover: crate::guide::CoverVocalStep::Analyzing { percent },
                        karaoke: crate::guide::KaraokeStep::NoKaraoke,
                        karaoke_analysis: crate::availability::Availability::ENABLED,
                        notes_analysis: crate::availability::Availability::ENABLED,
                        alignment: None,
                        alignment_availability: crate::availability::Availability::ENABLED,
                        correction_done: false,
                        load_enabled: true,
                        snap_to_semitone: &mut snap,
                        snap_to_beat: &mut beat,
                        snap_unit: &mut unit,
                        scale: &scale,
                        export: crate::guide::ExportStep {
                            percent: None,
                            result: None,
                            enabled: true,
                        },
                        correction: crate::guide::CorrectionView {
                            key: vox_core::SongKey::default(),
                            strength: &mut strength,
                            timing_strength: &mut timing_strength,
                            apply: crate::availability::Availability::when(false, || None),
                            clear: crate::availability::Availability::when(false, || None),
                            result: Vec::new(),
                            notices: Vec::new(),
                        },
                    },
                );
            });
        harness.run();
        let sentences: Vec<String> = harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::Label)
            .filter_map(|node| node_text(&node))
            .filter(|text| text.starts_with("音符に分けています"))
            .collect();
        assert_eq!(sentences, vec![expected.to_string()], "percent = {percent}");
        assert!(
            harness
                .query_all_by_role_and_label(Role::Button, "＋ 追加")
                .next()
                .is_some(),
            "percent = {percent}: ボタンは `＋ 追加`"
        );
    }
}

#[test]
fn gc2_karaoke_step_has_only_the_load_button() {
    let mut fixture = Fixture::new("gc2");
    // 題と丸は有効の色
    let (title, title_disabled) =
        must_part(fixture.guide_part(Role::Label, "カラオケ音源を読み込む"));
    assert!(!title_disabled, "題は有効");
    let circles = fixture.guide_circles();
    assert_eq!(circles.len(), 4);
    assert_eq!(circles[0].1, theme::TEXT, "①-1 の丸の線の色");

    // 題の下の行: 押せる部品は `読み込む…` だけ。 その下は案内の文だけ (読み込む前なので済みの印もない)
    let nodes = fixture.guide_step_nodes(0);
    let pressables: Vec<&str> = nodes
        .iter()
        .filter(|(role, _, _, _)| *role == Role::Button)
        .map(|(_, text, _, _)| text.as_str())
        .collect();
    assert_eq!(pressables, vec!["読み込む…"]);
    let labels: Vec<&str> = nodes
        .iter()
        .filter(|(role, _, _, _)| *role == Role::Label)
        .map(|(_, text, _, _)| text.as_str())
        .collect();
    assert_eq!(
        labels,
        vec!["カラオケ音源を読み込む", KARAOKE_OPTIONAL],
        "文は案内の 1 つだけ"
    );
    assert_eq!(fixture.done_marks(), Vec::<egui::Pos2>::new());
    let (button, disabled) = must_part(fixture.guide_step_part(0, Role::Button, "読み込む…"));
    assert!(!disabled, "ボタンは有効");
    assert_close(
        f64::from(button.center().y - circles[0].0.y),
        30.0,
        "ボタンの行の中心は手順 1 の行の中心の 30 px 下",
    );
    assert_close(
        f64::from(button.left()),
        f64::from(title.left()),
        "ボタンの左端は題の左端",
    );
    assert_close(
        f64::from(circles[1].0.y - circles[0].0.y),
        f64::from(28.0 + 32.0 + karaoke_optional_shift(&fixture.harness.ctx)),
        "手順 2 の丸は手順 1 の丸から、行 2 つと案内の文の分だけ下",
    );

    // 押すと、役割がカラオケ音源のファイルの選択が開く (「トラック」>「カラオケ音源を読み込む…」と同じ経路)
    let first = fixture.tmp.write("karaoke.wav", &one_note_wav());
    fixture.dialog.push(Some(first));
    fixture.click_at(button.center());
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 0);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.roles(), vec![TrackRole::Karaoke]);

    // 読み込んだ後は、案内の文が、未判定の文と `判定する` に替わる (このテストは自動で判定しない)
    let nodes = fixture.guide_step_nodes(0);
    let described: Vec<(Role, &str)> = nodes
        .iter()
        .map(|(role, text, _, _)| (*role, text.as_str()))
        .collect();
    assert_eq!(
        described,
        vec![
            (Role::Label, "カラオケ音源を読み込む"),
            (Role::Button, "読み込む…"),
            (Role::Label, NOT_ANALYZED),
            (Role::Button, ANALYZE)
        ]
    );
    // f073: カラオケ音源のトラックができたので、番号の代わりに済みの印 (番号の丸と同じ中心)。 番号の丸は ①-2・①-3・①-4 の 3 つ。
    // 案内の文より、未判定の文とボタンの分だけ下がる
    assert_eq!(fixture.done_marks(), vec![circles[0].0]);
    let down = egui::vec2(
        0.0,
        not_analyzed_extra(&fixture.harness.ctx, SENTENCE_WIDTH),
    );
    let after: Vec<(egui::Pos2, egui::Color32)> = fixture.guide_circles();
    assert_eq!(
        after,
        vec![
            (circles[1].0 + down, theme::TEXT),
            (circles[2].0 + down, theme::TEXT),
            (circles[3].0 + down, theme::TEXT)
        ]
    );

    // キャンセルすると何も読み込まない。 もう一度押すと、カラオケ音源を追加で読み込める
    let (button, _) = must_part(fixture.guide_step_part(0, Role::Button, "読み込む…"));
    fixture.dialog.push(None);
    fixture.click_at(button.center());
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 0);
    assert_eq!(fixture.track_count(), 1);
    let second = fixture.tmp.write("karaoke2.wav", &one_note_wav());
    fixture.dialog.push(Some(second));
    let (button, _) = must_part(fixture.guide_step_part(0, Role::Button, "読み込む…"));
    fixture.click_at(button.center());
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 0);
    fixture.wait_jobs_and_reopen();
    assert_eq!(
        fixture.roles(),
        vec![TrackRole::Karaoke, TrackRole::Karaoke],
        "もう一度押すと、カラオケ音源が 2 つになる"
    );
}

/// 閉じる処理の最中は、①-1 の `読み込む…` が無効で、押しても読み込みを始めない。
#[test]
fn gc2_the_karaoke_load_button_is_disabled_while_closing() {
    let mut fixture = Fixture::new("gc2-closing");
    let path = fixture.tmp.write("karaoke.wav", &one_note_wav());
    fixture.dialog.push(Some(path));
    let (_, disabled) = must_part(fixture.guide_step_part(0, Role::Button, "読み込む…"));
    assert!(!disabled, "閉じる要求の前は有効");

    fixture.push_close();
    fixture.harness.step();
    let (button, disabled) = must_part(fixture.guide_step_part(0, Role::Button, "読み込む…"));
    assert!(disabled, "閉じる要求の後は無効");
    fixture.click_at(button.center());
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.dialog.answers.lock().unwrap().len(), 1);
}

fn must_rect(node: Option<egui_kittest::Node<'_>>) -> egui::Rect {
    assert!(node.is_some(), "部品が表示されている");
    node.map_or(egui::Rect::NOTHING, |node| node.rect())
}

// ---- f073: ①-1・①-3 の済みの印 (検証項目 G1〜G4) ----

impl Fixture {
    /// ガイドの ① の手順 1〜4 の番号の位置を、上から順に (丸の中心, 済みの印か)。 番号の丸は線の丸、済みの印は
    /// 緑の塗りの丸。
    fn step_markers(&self) -> Vec<(egui::Pos2, bool)> {
        let mut markers: Vec<(egui::Pos2, bool)> = self
            .guide_circles()
            .into_iter()
            .map(|(center, _)| (center, false))
            .chain(self.done_marks().into_iter().map(|center| (center, true)))
            .collect();
        markers.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        markers
    }

    /// `step_markers` の、済みの印か (上から順)。
    fn step_done_flags(&self) -> Vec<bool> {
        self.step_markers()
            .into_iter()
            .map(|(_, done)| done)
            .collect()
    }

    /// 描いた文字 `number` (手順の番号) がガイドの領域の中にいくつあるか。
    pub(super) fn number_text_count(&self, number: u8) -> usize {
        let text = number.to_string();
        self.painted_texts_in(self.guide_area())
            .into_iter()
            .filter(|found| *found == text)
            .count()
    }

    /// ガイドの ① の手順 `step` (0 から) の行と下の行のノードのうち、結果の行 (`N 個の音符の…` と、テンポがないときの 2 行目) を
    /// 除いたもの。
    fn parts_without_result(&self, step: usize) -> Vec<(Role, String, bool, egui::Rect)> {
        self.guide_step_nodes(step)
            .into_iter()
            .filter(|(role, text, _, _)| {
                !(*role == Role::Label
                    && (text.contains("個の音符") || text.starts_with("テンポがないため")))
            })
            .collect()
    }
}

/// 補正の記録 (キーなし)。
fn done_record() -> Option<AutoPitchRecord> {
    Some(AutoPitchRecord {
        tracks: [(
            TrackId(1),
            TrackCorrection {
                key: None,
                timing: None,
            },
        )]
        .into(),
        reanalyzed: false,
    })
}

#[test]
fn g1_karaoke_track_shows_the_done_mark_on_step_1() {
    let mut fixture = Fixture::stopping("g1");
    let before = fixture.step_markers();
    assert_eq!(fixture.step_done_flags(), vec![false; 4]);
    assert_eq!(fixture.number_text_count(1), 1);

    // 読み込みの途中 (ジョブが動いていて、ドキュメントにまだトラックがない): 番号のまま
    let path = fixture.tmp.write("karaoke.wav", &one_note_wav());
    fixture.dialog.push(Some(path));
    let (button, _) = must_part(fixture.guide_step_part(0, Role::Button, "読み込む…"));
    fixture.click_at(button.center());
    fixture.stop(0).wait_arrived();
    fixture.harness.run();
    assert!(fixture.session().has_running_jobs());
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.step_markers(), before);
    assert_eq!(fixture.number_text_count(1), 1);

    // 読み込みが終わると、①-1 だけが済みの印 (番号の丸と同じ中心)。 案内の文が未判定の文と `判定する` に替わった分だけ、
    // 下の 3 つは下がる
    fixture.stop(0).release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.roles(), vec![TrackRole::Karaoke]);
    let centers: Vec<egui::Pos2> = before.iter().map(|(center, _)| *center).collect();
    let extra = not_analyzed_extra(&fixture.harness.ctx, SENTENCE_WIDTH);
    let down = egui::vec2(0.0, extra);
    let marked = vec![
        (centers[0], true),
        (centers[1] + down, false),
        (centers[2] + down, false),
        (centers[3] + down, false),
    ];
    assert_eq!(fixture.step_markers(), marked);
    assert_eq!(fixture.done_marks(), vec![centers[0]]);
    assert_eq!(
        fixture.number_text_count(1),
        0,
        "済みの印の位置に番号 1 がない"
    );
    assert_eq!(fixture.number_text_count(2), 1);
    assert_eq!(fixture.white_check_segments().len(), 2);

    // Undo → 番号に戻る。 Redo → 印
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.step_markers(), before);
    assert_eq!(fixture.number_text_count(1), 1);
    assert_eq!(fixture.white_check_segments().len(), 0);
    fixture.edit_menu("やり直す");
    assert_eq!(fixture.step_markers(), marked);
    assert_eq!(fixture.number_text_count(1), 0);
    assert_eq!(fixture.white_check_segments().len(), 2);

    // トラックを削除 → 番号
    fixture.click_row(0);
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.step_markers(), before);
    assert_eq!(fixture.number_text_count(1), 1);
}

#[test]
fn g1_hidden_or_missing_karaoke_tracks_still_show_the_mark() {
    // 非表示
    let mut fixture = Fixture::new("g1-hidden");
    let karaoke = fixture.tmp.write("karaoke.wav", &one_note_wav());
    fixture.start_load("カラオケ音源", &karaoke);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.step_done_flags(), vec![true, false, false, false]);
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: false,
    }));
    fixture.harness.run();
    assert!(!fixture.track_at(0).visible);
    assert_eq!(fixture.step_done_flags(), vec![true, false, false, false]);
    assert_eq!(fixture.number_text_count(1), 0);

    // 参照切れ (保存したプロジェクトを、音源のファイルを消してから開く)
    let project = fixture.save_as("g1-project");
    std::fs::remove_file(&karaoke).unwrap();
    let mut opened = Fixture::new("g1-open");
    opened.open_dir(&project);
    assert_eq!(opened.roles(), vec![TrackRole::Karaoke]);
    let missing = opened.shapes().into_iter().any(|shape| match shape {
        Shape::Text(text) => text.galley.text().starts_with("音源が見つかりません: "),
        _ => false,
    });
    assert!(missing, "音源のファイルは参照切れ");
    assert_eq!(opened.step_done_flags(), vec![true, false, false, false]);
    assert_eq!(opened.number_text_count(1), 0);
}

#[test]
fn g1_other_roles_keep_the_number() {
    let mut fixture = Fixture::new("g1-roles");
    let path = fixture.tmp.write("other.wav", &one_note_wav());
    // 歌ってみたボーカルだけ (解析していない)
    fixture.load(&path);
    assert_eq!(fixture.roles(), vec![TrackRole::CoverVocal]);
    assert_eq!(fixture.step_done_flags(), vec![false; 4]);
    assert_eq!(fixture.number_text_count(1), 1);
    // オリジナル音源 (ミックス) とオリジナルボーカルを足しても同じ
    fixture.start_load("オリジナル音源", &path);
    fixture.wait_jobs_and_reopen();
    fixture.start_load("オリジナルボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert_eq!(
        fixture.roles(),
        vec![
            TrackRole::CoverVocal,
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal
        ]
    );
    assert_eq!(fixture.step_done_flags(), vec![false; 4]);
    assert_eq!(fixture.number_text_count(1), 1);
    assert_eq!(fixture.done_marks(), Vec::<egui::Pos2>::new());
}

#[test]
fn g2_correction_shows_the_done_mark_on_step_3() {
    let mut fixture = Fixture::correction_fixture("g2", &[plain(&[Kind::Plain, Kind::Plain])]);
    let before = fixture.step_markers();
    assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
    assert_eq!(fixture.number_text_count(3), 1);
    let done: Vec<egui::Pos2> = before.iter().map(|(center, _)| *center).take(3).collect();
    let flags = |fixture: &Fixture| -> Vec<(egui::Pos2, bool)> {
        fixture.step_markers().into_iter().take(3).collect()
    };
    let number_state = vec![(done[0], false), (done[1], true), (done[2], false)];
    let mark_state = vec![(done[0], false), (done[1], true), (done[2], true)];
    assert_eq!(flags(&fixture), number_state);

    // 補正する前は ①-3 は番号 3。 押した後は印 (①-2 の中心と ①-3 の中心)
    fixture.press_step(APPLY);
    assert_eq!(flags(&fixture), mark_state);
    assert_eq!(fixture.done_marks(), vec![done[1], done[2]]);
    assert_eq!(fixture.number_text_count(3), 0);
    assert_eq!(fixture.white_check_segments().len(), 4);

    // `補正を取り消す` → 番号。 Undo → 印。 Undo (補正の前) → 番号。 Redo → 印
    fixture.press_step(CLEAR);
    assert_eq!(flags(&fixture), number_state);
    assert_eq!(fixture.number_text_count(3), 1);
    assert_eq!(fixture.white_check_segments().len(), 2);
    fixture.edit_menu("元に戻す");
    assert_eq!(flags(&fixture), mark_state);
    assert_eq!(fixture.number_text_count(3), 0);
    fixture.edit_menu("元に戻す");
    assert_eq!(flags(&fixture), number_state);
    assert_eq!(fixture.number_text_count(3), 1);
    fixture.edit_menu("やり直す");
    assert_eq!(flags(&fixture), mark_state);
    assert_eq!(fixture.number_text_count(3), 0);

    // 「補正」メニューの「補正を取り消す」 → 番号
    fixture.choose_correction_item(CLEAR);
    assert_eq!(flags(&fixture), number_state);
    assert_eq!(fixture.number_text_count(3), 1);
}

#[test]
fn g2_drawn_curve_auto_is_cleared_too_and_returns_to_the_number() {
    // 識別子 1 は手で直していない音符、識別子 2 は描いたカーブを持ち、補正の値 (6025) をもともと持つ (前の補正の後に手を
    // 入れた音符)。 取り消しは描いたカーブの音符の補正の値も消すので、補正の値が 0 個になり、番号に戻る
    let mut fixture = Fixture::correction_fixture(
        "g2-curve",
        &[vec![(Kind::Plain, false), (Kind::Curve, true)]],
    );
    assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.autos(0),
        vec![(1, None), (2, None)],
        "描いたカーブの音符の補正の値も消える"
    );
    let manual_of_curve = fixture
        .track_at(0)
        .analysis
        .iter()
        .flat_map(|analysis| analysis.phrases.iter())
        .flat_map(|phrase| phrase.notes().iter())
        .find(|note| note.id == NoteId(2))
        .and_then(|note| note.center.manual);
    assert_eq!(
        manual_of_curve,
        Some(Cents(6025.0)),
        "かけ直しで固定した高さは残る"
    );
    assert_eq!(fixture.counts().clearable, 0);
    assert_eq!(fixture.session().document().auto_pitch(), None);
    assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
    assert_eq!(fixture.number_text_count(3), 1);
}

#[test]
fn s1_the_first_correction_of_only_hand_edited_notes_shows_the_mark_on_step_3() {
    // 手で直した音符だけのトラックに初めて補正をかけると、補正の値が書かれ、①-3 は印になる (番号 3 に戻らない)
    let mut fixture = Fixture::correction_fixture(
        "g2-s1",
        &[plain(&[Kind::HandPitch, Kind::Muted, Kind::ModulationOnly])],
    );
    assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
    assert_eq!(fixture.number_text_count(3), 1);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    assert_eq!(fixture.number_text_count(3), 0);
    assert_eq!(
        fixture.counts().clearable,
        3,
        "補正の値がすべての音符に書かれた"
    );
}

#[test]
fn g2_all_notes_hand_edited_keep_the_mark() {
    let mut fixture = Fixture::correction_fixture("g2-hand", &[plain(&[Kind::Plain, Kind::Plain])]);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(1), Cents(6200.0)), (NoteId(2), Cents(6300.0))],
    }));
    fixture.harness.run();
    assert_eq!(
        fixture.counts().notes - fixture.counts().hand_edited,
        0,
        "すべての音符を手で直した"
    );
    assert_eq!(fixture.counts().hand_edited, 2);
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    assert_eq!(fixture.number_text_count(3), 0);
}

#[test]
fn g2_clearing_selected_notes_until_no_auto_returns_to_the_number() {
    // 補正の値を持つ音符が 1 つ残る間は印、0 になったら番号 (境界は 1 と 0)
    let mut fixture = Fixture::correction_fixture(
        "g2-clear",
        &[plain(&[Kind::Plain, Kind::Plain, Kind::Plain])],
    );
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2]);
    fixture.press_detail(CLEAR_SELECTED);
    fixture.show_guide();
    assert_eq!(fixture.counts().clearable, 1, "1 つだけ残る");
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    assert_eq!(fixture.number_text_count(3), 0);
    fixture.show_detail();
    fixture.select_notes_of(0, &[3]);
    fixture.press_detail(CLEAR_SELECTED);
    fixture.show_guide();
    assert_eq!(fixture.counts().clearable, 0, "0 個になった");
    assert!(
        fixture.session().document().auto_pitch().is_some(),
        "補正の記録は残る"
    );
    assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
    assert_eq!(fixture.number_text_count(3), 1);

    // 全音符を一度に選んで消しても番号
    let mut fixture =
        Fixture::correction_fixture("g2-clear-all", &[plain(&[Kind::Plain, Kind::Plain])]);
    fixture.press_step(APPLY);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2]);
    fixture.press_detail(CLEAR_SELECTED);
    fixture.show_guide();
    assert_eq!(fixture.counts().clearable, 0);
    assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
}

#[test]
fn g2_auto_only_on_a_non_target_vocal_track_shows_the_mark() {
    // 歌ってみたボーカル 2 本。 表示対象 (先頭) の音符は補正の値を持たず、2 本目にだけ補正の値がある
    let mut fixture = Fixture::correction_fixture(
        "g2-two",
        &[plain(&[Kind::Plain]), with_auto(&[Kind::Plain])],
    );
    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    // 記録がなければ番号 (補正の値だけでは印にならない)
    assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
    fixture.set_record(done_record());
    assert_eq!(fixture.autos(0), vec![(1, None)]);
    assert_eq!(fixture.autos(1), vec![(1, Some(6045.0))]);
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    assert_eq!(fixture.number_text_count(3), 0);
}

#[test]
fn g3_marks_have_the_same_shape_and_keep_the_parts() {
    for narrow in [false, true] {
        let name = if narrow { "g3-narrow" } else { "g3" };
        // 番号の状態: 補正の記録だけがあり、補正の値もカラオケ音源もない (補正を取り消すボタンは有効)
        let mut fixture = Fixture::correction_fixture(name, &[plain(&[Kind::Plain])]);
        fixture.set_record(done_record());
        if narrow {
            fixture.narrow_side_pane();
        }
        assert_eq!(fixture.step_done_flags(), vec![false, true, false, false]);
        let numbers = fixture.step_markers();
        let titles = |fixture: &Fixture| -> Vec<egui::Rect> {
            [0, 2]
                .into_iter()
                .map(|index| must_part(fixture.guide_part(Role::Label, STAGES[0].1[index])).0)
                .collect()
        };
        // ①-1 の部品は、案内の文と、未判定の文と `判定する` を除く (カラオケ音源を読み込むと、案内の文が後の 2 つに替わる)
        let karaoke_parts = |fixture: &Fixture| -> Vec<(Role, String, bool, egui::Rect)> {
            fixture
                .parts_without_result(0)
                .into_iter()
                .filter(|(_, text, _, _)| {
                    ![KARAOKE_OPTIONAL, NOT_ANALYZED, ANALYZE].contains(&text.as_str())
                })
                .collect()
        };
        let width = if narrow {
            NARROW_SENTENCE_WIDTH
        } else {
            SENTENCE_WIDTH
        };
        let down = egui::vec2(0.0, not_analyzed_extra(&fixture.harness.ctx, width));
        // ①-3 は、①-2 の歌い出しの行が替わった分も下がる
        let down_3 = down + egui::vec2(0.0, alignment_not_yet_extra(&fixture.harness.ctx, width));
        let title_rects = titles(&fixture);
        let step_1 = karaoke_parts(&fixture);
        let step_3: Vec<(Role, String, bool, egui::Rect)> = fixture
            .parts_without_result(2)
            .into_iter()
            .map(|(role, text, disabled, rect)| (role, text, disabled, rect.translate(down_3)))
            .collect();
        assert_eq!(fixture.done_marks().len(), 1);
        assert_eq!(fixture.white_check_segments().len(), 2);

        // 印の状態: カラオケ音源を読み込み、補正をかける
        let karaoke = fixture.tmp.write("karaoke.wav", &one_note_wav());
        fixture.start_load("カラオケ音源", &karaoke);
        fixture.wait_jobs_and_reopen();
        fixture.press_step(APPLY);
        assert_eq!(fixture.step_done_flags(), vec![true, true, true, false]);
        let centers: Vec<egui::Pos2> =
            vec![numbers[0].0, numbers[1].0 + down, numbers[2].0 + down_3];
        assert_eq!(fixture.done_marks(), centers, "番号の丸と同じ中心");
        assert_eq!(
            fixture.white_check_segments().len(),
            6,
            "印は 3 つで、白の線分は 2 本ずつ"
        );
        // 印の丸は半径 9・色 #5FD38D (`done_marks` の条件)、番号の丸は ①-4 だけ
        assert_eq!(fixture.guide_circles().len(), 1);

        // 題と題の下の部品の位置と有効・無効は、印がなくても同じ (①-3 は ①-1 と ①-2 の中身が替わった分だけ下がる)。 題の左端も同じ
        // (省略記号で切れる位置が変わらない)
        assert_eq!(
            titles(&fixture),
            vec![title_rects[0], title_rects[1].translate(down_3)],
            "narrow = {narrow}"
        );
        assert_eq!(karaoke_parts(&fixture), step_1, "narrow = {narrow}");
        assert_eq!(fixture.parts_without_result(2), step_3, "narrow = {narrow}");
        assert!(
            !step_3.iter().any(|(_, _, disabled, _)| *disabled),
            "補正を取り消すボタンも有効の状態でそろえた"
        );
    }
}

#[test]
fn g4_no_description_is_added_to_step_3() {
    let mut fixture = Fixture::correction_fixture("g4", &[plain(&[Kind::Plain, Kind::Plain])]);
    let labels = |fixture: &Fixture| -> Vec<String> {
        fixture
            .guide_step_nodes(2)
            .into_iter()
            .filter(|(role, text, _, _)| {
                *role == Role::Label
                    && !text.contains("個の音符")
                    && !text.starts_with("テンポがないため")
            })
            .map(|(_, text, _, _)| text)
            .collect()
    };
    let before = labels(&fixture);
    assert_eq!(
        before,
        vec![
            "ボーカルを自動補正".to_string(),
            "キー".to_string(),
            "補正の強さ".to_string(),
            "タイミングの強さ".to_string()
        ]
    );
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_done_flags(), vec![false, true, true, false]);
    assert_eq!(labels(&fixture), before, "印が出ても、題の下のラベルは同じ");
    assert_eq!(
        fixture.step_sentences(),
        vec![
            "2 個の音符の音の高さを補正しました".to_string(),
            "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください".to_string(),
        ],
        "増えるのは結果の行だけ"
    );
}

// ---- f130: ①-1 と ①-2 の入れ替えと、カラオケがなくても進めることの案内 (検証項目 G1〜G6) ----

impl Fixture {
    /// ① の手順の番号の文字を、題 `title` の行の題より左から取り出す。
    fn number_left_of_title(&self, title: &str) -> Vec<String> {
        let (rect, _) = must_part(self.guide_part(Role::Label, title));
        self.painted_texts_in(egui::Rect::from_min_max(
            egui::pos2(self.guide_area().left(), rect.center().y - 14.0),
            egui::pos2(rect.left(), rect.center().y + 14.0),
        ))
    }

    /// ガイドの中の、案内の文のラベルの数。
    fn karaoke_optional_count(&self) -> usize {
        self.guide_nodes()
            .into_iter()
            .filter(|(role, text, _, _)| *role == Role::Label && text == KARAOKE_OPTIONAL)
            .count()
    }

    /// ① の手順 `step` (0 から) の中のラベルの文言を上から順に。
    fn step_labels(&self, step: usize) -> Vec<String> {
        self.guide_step_nodes(step)
            .into_iter()
            .filter(|(role, _, _, _)| *role == Role::Label)
            .map(|(_, text, _, _)| text)
            .collect()
    }

    /// トラック一覧の一番上の行を選び、その役割を返す。
    fn top_row_role(&mut self) -> TrackRole {
        self.click_row(0);
        let selected = self.app().selected_track().expect("一番上の行のトラック");
        let role = self
            .session()
            .document()
            .tracks()
            .iter()
            .find(|track| track.id == selected)
            .map(|track| track.role);
        role.expect("選んだトラックがある")
    }

    /// ① の手順 `step` の `読み込む…` を押してファイル `path` を選び、読み込みが終わるまで描画する。
    fn load_from_step(&mut self, step: usize, path: &Path) {
        self.dialog.push(Some(path.to_path_buf()));
        let (button, _) = must_part(self.guide_step_part(step, Role::Button, "読み込む…"));
        self.click_at(button.center());
        self.wait_jobs_and_reopen();
    }
}

#[test]
fn f130_g1_karaoke_comes_first_with_numbers_1_to_4() {
    let fixture = Fixture::new("f130-g1");
    let titles = [
        "カラオケ音源を読み込む",
        "歌ってみたボーカルを読み込む",
        "ボーカルを自動補正",
        "気になるところを手で直す",
    ];
    assert_eq!(
        fixture.guide_step_titles(),
        titles
            .iter()
            .map(|title| ((*title).to_string(), false))
            .collect::<Vec<_>>(),
        "① の題を上から順に"
    );
    for (title, number) in titles.iter().zip(["1", "2", "3", "4"]) {
        assert_eq!(
            fixture.number_left_of_title(title),
            vec![number.to_string()],
            "「{title}」の番号"
        );
    }
}

#[test]
fn f130_g2_step_1_loads_karaoke_and_step_2_loads_the_cover_vocal() {
    let mut fixture = Fixture::new("f130-g2");
    let karaoke = fixture.tmp.write("karaoke.wav", &one_note_wav());
    let vocal = fixture.tmp.write("vocal.wav", &two_note_wav());

    fixture.load_from_step(0, &karaoke);
    assert_eq!(fixture.roles(), vec![TrackRole::Karaoke], "①-1 のボタン");
    fixture.load_from_step(1, &vocal);
    assert_eq!(
        fixture.roles(),
        vec![TrackRole::Karaoke, TrackRole::CoverVocal],
        "①-2 のボタン"
    );
}

#[test]
fn f130_g2_both_buttons_in_one_frame_load_only_the_karaoke() {
    let mut fixture = Fixture::new("f130-g2-both");
    let first = fixture.tmp.write("first.wav", &one_note_wav());
    let second = fixture.tmp.write("second.wav", &two_note_wav());
    fixture.dialog.push(Some(first));
    fixture.dialog.push(Some(second));

    // 2 つの `読み込む…` を同じフレームで押す (読み上げの Click の要求を 1 回の描画にまとめて渡す)
    let events: Vec<Event> = fixture
        .harness
        .query_all_by_role_and_label(Role::Button, "読み込む…")
        .map(|node| {
            let (target_node, target_tree) = node.accesskit_node().locate();
            Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                target_node,
                target_tree,
                action: egui::accesskit::Action::Click,
                data: None,
            })
        })
        .collect();
    assert_eq!(events.len(), 2, "`読み込む…` は 2 つ");
    fixture.frame_with(events);
    fixture.wait_jobs_and_reopen();

    assert_eq!(
        fixture.dialog.answers.lock().unwrap().len(),
        1,
        "ファイルの選択は 1 回だけ開く"
    );
    assert_eq!(fixture.roles(), vec![TrackRole::Karaoke]);
}

#[test]
fn f130_g3_the_done_marks_move_with_the_steps() {
    // トラックなし
    let fixture = Fixture::new("f130-g3-empty");
    assert_eq!(fixture.step_done_flags(), vec![false; 4]);

    // ボーカルだけ: 解析が動いている間は番号のまま、終わると ①-2 だけ
    let estimator = HoldingEstimator::new();
    let mut fixture = Fixture::with_estimator("f130-g3-vocal", estimator.clone());
    let vocal = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&vocal);
    estimator.hold.store(true, Ordering::SeqCst);
    fixture.choose_notes();
    fixture.wait_entered(&estimator, 1);
    assert_eq!(fixture.step_done_flags(), vec![false; 4], "解析中");
    estimator.hold.store(false, Ordering::SeqCst);
    fixture.wait_jobs();
    assert_eq!(
        fixture.step_done_flags(),
        vec![false, true, false, false],
        "解析が終わった後"
    );

    // カラオケだけ: ①-1 だけ
    let mut fixture = Fixture::new("f130-g3-karaoke");
    let karaoke = fixture.tmp.write("karaoke.wav", &one_note_wav());
    fixture.load_from_step(0, &karaoke);
    assert_eq!(fixture.step_done_flags(), vec![true, false, false, false]);
}

#[test]
fn f130_g4_everything_from_step_2_works_without_karaoke() {
    let estimator = HoldingEstimator::new();
    let mut fixture = Fixture::with_estimator("f130-g4", estimator.clone());
    let vocal = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load_from_step(1, &vocal);
    assert_eq!(fixture.roles(), vec![TrackRole::CoverVocal]);

    // 音符に分ける進み具合と結果は ①-2 に出る
    estimator.hold.store(true, Ordering::SeqCst);
    fixture.choose_notes();
    fixture.wait_entered(&estimator, 1);
    assert_eq!(
        fixture.step_labels(1),
        vec![
            "歌ってみたボーカルを読み込む",
            "音符に分けています… 0%",
            "カラオケ音源を読み込むと、歌い出しを自動で合わせます"
        ],
        "「解析」>「音符を解析し直す」の進み具合"
    );
    estimator.hold.store(false, Ordering::SeqCst);
    fixture.wait_jobs();
    assert_eq!(
        fixture.step_labels(1),
        vec![
            "歌ってみたボーカルを読み込む",
            "音符に分けました（2 個）",
            "カラオケ音源を読み込むと、歌い出しを自動で合わせます"
        ],
        "結果"
    );

    // `補正する` を押すと ①-3 が済みになる
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_done_flags(),
        vec![false, true, true, false],
        "カラオケ音源がないまま ①-3 まで済む"
    );
    assert!(fixture.analysis_of(TrackId(1)).is_some());

    // もう一度の解析し直しの進み具合も ①-2 に出る
    estimator.hold.store(true, Ordering::SeqCst);
    fixture.choose_notes();
    fixture.wait_entered(&estimator, 2);
    assert_eq!(
        fixture.step_labels(1),
        vec![
            "歌ってみたボーカルを読み込む",
            "音符に分けています… 0%",
            "カラオケ音源を読み込むと、歌い出しを自動で合わせます"
        ]
    );
    estimator.hold.store(false, Ordering::SeqCst);
    fixture.wait_jobs();
}

#[test]
fn f130_g5_the_note_is_shown_only_without_a_karaoke_track() {
    let mut fixture = Fixture::new("f130-g5");
    // トラックなし: ①-1 に 1 つ。 有効の色で、題と同じ左端。 ボタンの行のすぐ下で、下に 8 px
    assert_eq!(fixture.karaoke_optional_count(), 1, "カラオケ 0 個");
    assert_eq!(
        fixture.step_labels(0),
        vec!["カラオケ音源を読み込む", KARAOKE_OPTIONAL]
    );
    let (sentence, _) = must_part(fixture.guide_part(Role::Label, KARAOKE_OPTIONAL));
    let (title, _) = must_part(fixture.guide_part(Role::Label, "カラオケ音源を読み込む"));
    let (button, _) = must_part(fixture.guide_step_part(0, Role::Button, "読み込む…"));
    let (next_title, _) =
        must_part(fixture.guide_part(Role::Label, "歌ってみたボーカルを読み込む"));
    assert_close(
        f64::from(sentence.left()),
        f64::from(title.left()),
        "文の左端は題の左端",
    );
    assert_close(
        f64::from(sentence.top() - title.center().y),
        46.0,
        "文は題の行 (下端は +14) とボタンの行 (32) の下",
    );
    assert!(button.bottom() <= sentence.top(), "{button:?} {sentence:?}");
    assert_close(
        f64::from(next_title.center().y - 14.0 - sentence.bottom()),
        8.0,
        "文の下の余白",
    );
    let color = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == KARAOKE_OPTIONAL => {
            text.galley.job.sections.first().map(|s| s.format.color)
        }
        _ => None,
    });
    assert_eq!(color, Some(theme::TEXT), "文の色");

    // ボーカルだけでも出る
    let vocal = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&vocal);
    assert_eq!(fixture.karaoke_optional_count(), 1, "ボーカルだけ");

    // カラオケ 1 個で消える。 元に戻すと戻る
    let karaoke = fixture.tmp.write("karaoke.wav", &one_note_wav());
    fixture.load_from_step(0, &karaoke);
    assert_eq!(fixture.karaoke_optional_count(), 0, "カラオケ 1 個");
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.karaoke_optional_count(), 1, "元に戻した後");
}

#[test]
fn f130_g5_the_note_is_not_shown_for_a_hidden_or_missing_karaoke() {
    // 非表示
    let mut fixture = Fixture::new("f130-g5-hidden");
    assert_eq!(fixture.karaoke_optional_count(), 1, "読み込む前");
    let karaoke = fixture.tmp.write("karaoke.wav", &one_note_wav());
    fixture.load_from_step(0, &karaoke);
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: false,
    }));
    fixture.harness.run();
    assert!(!fixture.track_at(0).visible);
    assert_eq!(fixture.karaoke_optional_count(), 0, "非表示");
    assert_eq!(fixture.step_done_flags(), vec![true, false, false, false]);

    // 参照切れ
    let project = fixture.save_as("f130-g5-project");
    std::fs::remove_file(&karaoke).unwrap();
    let mut opened = Fixture::new("f130-g5-open");
    opened.open_dir(&project);
    assert_eq!(opened.roles(), vec![TrackRole::Karaoke]);
    assert_eq!(opened.karaoke_optional_count(), 0, "参照切れ");
    assert_eq!(opened.step_done_flags(), vec![true, false, false, false]);
}

#[test]
fn f130_g5_the_note_wraps_inside_the_narrowest_side_pane() {
    let mut fixture = Fixture::new("f130-g5-narrow");
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    let side = must(fixture.app().layout().side_pane, "side_pane");

    let drawn: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == KARAOKE_OPTIONAL => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(drawn.len(), 1, "案内の文を描いた文字が 1 つ");
    let rows: Vec<String> = drawn[0]
        .galley
        .rows
        .iter()
        .map(|row| row.text().to_string())
        .collect();
    assert!(rows.len() >= 2, "折り返す: {rows:?}");
    assert_eq!(rows.concat(), KARAOKE_OPTIONAL, "全文が出て、省略されない");
    assert!(
        drawn[0].visual_bounding_rect().right() <= side.right(),
        "文 {:?} は右ペイン {side:?} の内側",
        drawn[0].visual_bounding_rect()
    );
    let (sentence, _) = must_part(fixture.guide_part(Role::Label, KARAOKE_OPTIONAL));
    let (next_title, _) =
        must_part(fixture.guide_part(Role::Label, "歌ってみたボーカルを読み込む"));
    assert!(
        sentence.bottom() <= next_title.center().y - 14.0,
        "文の下端 {sentence:?} は ①-2 の題の行より上 {next_title:?}"
    );
}

#[test]
fn f130_g6_the_karaoke_is_on_top_whichever_is_loaded_first() {
    for karaoke_first in [true, false] {
        let mut fixture = Fixture::new("f130-g6");
        let karaoke = fixture.tmp.write("karaoke.wav", &one_note_wav());
        let vocal = fixture.tmp.write("vocal.wav", &two_note_wav());
        if karaoke_first {
            fixture.load_from_step(0, &karaoke);
            fixture.load_from_step(1, &vocal);
        } else {
            fixture.load_from_step(1, &vocal);
            fixture.load_from_step(0, &karaoke);
        }
        assert_eq!(fixture.track_count(), 2);
        assert_eq!(
            fixture.top_row_role(),
            TrackRole::Karaoke,
            "karaoke_first = {karaoke_first}"
        );
    }
}
