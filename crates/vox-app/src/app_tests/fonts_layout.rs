//! アプリの書体と、書体を替えると切れる所の画面のテスト (feature doc f188 の S4・S5・S7〜S10)。
//!
//! 期待値は feature doc と実装計画の literal。 画面は 1280x720 (論理ピクセル) で、表示倍率は 100%・125%・150%。

use egui::accesskit::Role;
use egui::{FontFamily, FontId, TextStyle};

use super::guide::must_part;
use super::vocal_editor::{note_a, note_b};
use super::*;
use crate::lower_pane::LowerTab;

pub(super) const SCALES: [f32; 3] = [1.0, 1.25, 1.5];
const SCREEN: egui::Vec2 = egui::Vec2::new(1280.0, 720.0);
/// 切り抜きと画面からのはみ出しの判定で許す、浮動小数点の丸め (px)。
const OVERFLOW_TOLERANCE: f32 = 0.01;

/// 画面の大きさ 1280x720 で起動する。 書体と表示倍率は `builder` に指定する。
fn launch_screen(label: &str, builder: HarnessBuilder<VoxApp>) -> Fixture {
    Fixture::launch_built(
        label,
        builder,
        SCREEN,
        |_, _| {},
        |_, _| {},
        |app| app,
        None,
    )
}

/// アプリと同じ書体で、表示倍率 `pixels_per_point` の画面を起動する。
pub(super) fn screen_fixture(label: &str, pixels_per_point: f32) -> Fixture {
    launch_screen(
        label,
        with_app_fonts(Harness::builder().with_pixels_per_point(pixels_per_point)),
    )
}

/// `files` のうち、この環境にないものを知らせる。 テストは飛ばさず、ある書体で確かめを続ける。
fn report_missing_fonts(test: &str, files: &[&str]) {
    let dir = fonts::default_font_dir();
    for file in files {
        if !dir.join(file).is_file() {
            eprintln!(
                "注意 {test}: {file} がないので、この書体を使わない並びで確かめる \
                 (日本語は次の候補、ほかは標準の書体)"
            );
        }
    }
}

/// `definitions` だけを入れた、表示倍率 `pixels_per_point` の空の画面。
fn empty_screen(definitions: egui::FontDefinitions, pixels_per_point: f32) -> Harness<'static, ()> {
    Harness::builder()
        .with_pixels_per_point(pixels_per_point)
        .with_context_setup(move |ctx| ctx.set_fonts(definitions))
        .build_ui(|_| {})
}

// ---- S4: 書体がないとき ----

/// 書体が欠けたときの、直す前の行の高さ (表示倍率, 11 px, 13 px, 18 px の行の高さ)。
const OLD_ROW_HEIGHTS: [(f32, f32, f32, f32); 3] = [
    (1.0, 13.0, 15.0, 21.0),
    (1.25, 12.8125, 15.1875, 20.8125),
    (1.5, 12.65625, 14.65625, 20.65625),
];

/// `0:00.000` (13 px、100%) を組んだ幅。 直す前の値。
const OLD_TIME_WIDTH: f32 = 50.375;

fn assert_text_is_as_before(definitions: &egui::FontDefinitions, what: &str) {
    for (pixels_per_point, small, body, heading) in OLD_ROW_HEIGHTS {
        let harness = empty_screen(definitions.clone(), pixels_per_point);
        let heights = [11.0, 13.0, 18.0].map(|size| text_row_height(&harness.ctx, size));
        assert_eq!(
            heights,
            [small, body, heading],
            "{what}: 表示倍率 {pixels_per_point} の行の高さ"
        );
    }
    let harness = empty_screen(definitions.clone(), 1.0);
    let width = harness.ctx.fonts_mut(|fonts| {
        let font_id = FontId::proportional(13.0);
        fonts
            .layout_no_wrap("0:00.000".to_owned(), font_id, Color32::WHITE)
            .size()
            .x
    });
    assert_eq!(width, OLD_TIME_WIDTH, "{what}: 0:00.000 の幅");
}

#[test]
fn s4_without_any_font_the_row_heights_and_the_digits_are_as_before() {
    let tmp = TempDir::new("s4-none");
    let definitions = fonts::font_definitions(fonts::read_system_fonts(tmp.path()));
    assert_text_is_as_before(&definitions, "書体がすべてない");
}

#[test]
fn s4_without_segoe_ui_the_row_heights_and_the_digits_are_as_before() {
    report_missing_fonts(
        "s4_without_segoe_ui_the_row_heights_and_the_digits_are_as_before",
        &["NotoSansJP-VF.ttf", "seguisym.ttf"],
    );
    let mut fonts = fonts::read_system_fonts(&fonts::default_font_dir());
    fonts.latin = None;
    assert_text_is_as_before(&fonts::font_definitions(fonts), "Segoe UI だけがない");
}

#[test]
fn s4_the_app_draws_with_every_combination_of_missing_fonts() {
    for missing in 0..8 {
        let mut fonts = fonts::read_system_fonts(&fonts::default_font_dir());
        if missing & 1 != 0 {
            fonts.latin = None;
        }
        if missing & 2 != 0 {
            fonts.japanese = None;
        }
        if missing & 4 != 0 {
            fonts.symbol = None;
        }
        let definitions = fonts::font_definitions(fonts);
        let builder = Harness::builder()
            .with_context_setup(move |ctx| ctx.set_fonts(definitions))
            .allow_missing_glyphs();
        let fixture = launch_screen("s4-draw", builder);
        assert!(
            !fixture.painted_texts().is_empty(),
            "欠けた書体の組 {missing}: 画面を描いた"
        );
    }
}

// ---- S5: 文字ごとの書体 ----

#[test]
fn s5_each_character_is_drawn_by_the_font_of_its_kind() {
    const TEST: &str = "s5_each_character_is_drawn_by_the_font_of_its_kind";
    let dir = fonts::default_font_dir();
    // 並びは Segoe UI があるときのもの。 ないときの並びは S3 が確かめる
    if !dir.join("segoeui.ttf").is_file() {
        eprintln!("SKIP {TEST}: segoeui.ttf がない");
        return;
    }
    let has_symbol = dir.join("seguisym.ttf").is_file();
    if !has_symbol {
        eprintln!("SKIP {TEST}: seguisym.ttf がない");
    }
    let candidates: &'static [fonts::JapaneseFont] = &fonts::JAPANESE_FONTS;
    // 日本語の書体ごとの、`▸` `▾` を描く書体。 メイリオと MS ゴシックは、この文字を持つ
    let arrow_owners = ["system-symbol", "system-symbol", "system-jp", "system-jp"];
    for (candidate, arrow_owner) in candidates.iter().zip(arrow_owners) {
        let Some(japanese) = fonts::read_japanese_font(&dir, candidate) else {
            eprintln!("SKIP {TEST}: {} がない", candidate.file_name);
            continue;
        };
        let mut selected = fonts::read_system_fonts(&dir);
        selected.japanese = Some(japanese);
        let harness = empty_screen(fonts::font_definitions(selected), 1.0);

        let mut expected = vec![("A0…→—−×", "system-latin"), ("あ一①「」〜＋", "system-jp")];
        if has_symbol || arrow_owner == "system-jp" {
            expected.push(("▸▾", arrow_owner));
        }
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let owners: Vec<(char, Option<String>)> = harness.ctx.fonts_mut(|fonts| {
                let characters = fonts.characters(&family);
                expected
                    .iter()
                    .flat_map(|(text, _)| text.chars())
                    .map(|c| {
                        (
                            c,
                            characters.get(&c).and_then(|names| names.first()).cloned(),
                        )
                    })
                    .collect()
            });
            let wanted: Vec<(char, Option<String>)> = expected
                .iter()
                .flat_map(|(text, name)| text.chars().map(|c| (c, Some(name.to_string()))))
                .collect();
            assert_eq!(owners, wanted, "{} {family:?}", candidate.file_name);
        }
    }
}

// ---- S7: 文字の大きさ ----

#[test]
fn s7_the_text_sizes_are_not_changed() {
    let fixture = screen_fixture("s7", 1.0);
    let styles = fixture.harness.ctx.global_style().text_styles.clone();
    let sizes =
        [TextStyle::Body, TextStyle::Button, TextStyle::Heading].map(|style| styles[&style].size);
    assert_eq!(sizes, [14.0, 14.0, 16.0]);
}

// ---- S8: 「詳細」の欄の下の余白 ----

#[test]
fn s8_the_last_parts_of_the_detail_sections_keep_8_px_below() {
    report_missing_fonts(
        "s8_the_last_parts_of_the_detail_sections_keep_8_px_below",
        &["segoeui.ttf"],
    );
    for pixels_per_point in SCALES {
        let mut fixture = screen_fixture("s8", pixels_per_point);
        fixture.load_and_select("a.wav", 44100, 44100);
        fixture.show_detail();
        let side = must(fixture.app().layout().side_pane, "side_pane");
        let clear = must_part(fixture.side_part(Role::Button, "選択の補正を消す")).0;
        let onsets = must_part(fixture.side_part(Role::CheckBox, "発音位置を直す")).0;
        assert!(
            side.bottom() - clear.bottom() >= 8.0 - OVERFLOW_TOLERANCE,
            "表示倍率 {pixels_per_point}: 「自動補正」の欄の下 {clear:?} {side:?}"
        );
        // 「音符」の欄は、「自動補正」の欄の上
        let section = must(
            fixture.app().layout().auto_correction_section,
            "auto_correction_section",
        );
        assert!(
            section.top() - onsets.bottom() >= 8.0 - OVERFLOW_TOLERANCE,
            "表示倍率 {pixels_per_point}: 「音符」の欄の下 {onsets:?} {side:?}"
        );
    }
}

// ---- S9: ガイドの手順の下のボタン ----

#[test]
fn s9_the_buttons_under_the_steps_stay_in_their_rows() {
    report_missing_fonts(
        "s9_the_buttons_under_the_steps_stay_in_their_rows",
        &["segoeui.ttf"],
    );
    for pixels_per_point in SCALES {
        let fixture = screen_fixture("s9", pixels_per_point);
        let circles = fixture.guide_circle_centers();
        // ①-1 と ①-2 の、ボタンの行の下の、次の手順の題
        let next_titles = ["歌ってみたボーカルを読み込む", "ボーカルを自動補正"];
        for (step, next_title) in next_titles.into_iter().enumerate() {
            let button = must_part(fixture.guide_step_part(step, Role::Button, "読み込む…")).0;
            let next = must_part(fixture.guide_part(Role::Label, next_title)).0;
            // 行は、手順の題の行 (28 px。 丸の中心の 14 px 下まで) の下の 32 px
            let row_top = circles[step].y + 14.0;
            let row_bottom = row_top + 32.0;
            let what = format!(
                "表示倍率 {pixels_per_point} の手順 {}: ボタン {button:?}、行 {row_top}〜{row_bottom}",
                step + 1
            );
            assert!(
                button.top() >= row_top - 0.02,
                "上の行に重ならない。 {what}"
            );
            assert!(button.bottom() <= row_bottom + 0.02, "行に入る。 {what}");
            assert!(
                button.bottom() <= next.top(),
                "次の手順の題に重ならない。 {what}"
            );
        }
    }
}

// ---- S10: 文字が切れず、ボタンが画面の外に出ない ----

/// 下段の、タブの見出しの行の高さ (px)。
const LOWER_TAB_ROW: f32 = 34.0;
/// 右ペインの、切り替えの見出しの行の高さ (px)。
const SIDE_TAB_ROW: f32 = 28.0;
/// 時間ルーラーの高さ (px)。 下の段 (小節番号) の下端は、上端から 30 px。
const RULER: f32 = 30.0;

#[test]
fn s10_the_tab_rows_and_the_ruler_keep_their_heights() {
    for pixels_per_point in SCALES {
        let fixture = screen_fixture("s10-heights", pixels_per_point);
        let layout = fixture.app().layout();
        let heights = [
            must(layout.lower_tabs, "lower_tabs").height(),
            must(layout.side_pane_tabs, "side_pane_tabs").height(),
            must(layout.ruler, "ruler").height(),
        ];
        let expected_heights = [LOWER_TAB_ROW, SIDE_TAB_ROW, RULER];
        for (height, expected) in heights.into_iter().zip(expected_heights) {
            assert!(
                (height - expected).abs() <= OVERFLOW_TOLERANCE,
                "表示倍率 {pixels_per_point}: 下段と右ペインのタブの行、時間ルーラーの高さ {heights:?}"
            );
        }
    }
}

/// `clipped_shapes` の文のうち、`near` に重なり、`matches` を満たすものの、文字の形の矩形。
pub(super) fn glyph_rects(
    fixture: &Fixture,
    near: egui::Rect,
    matches: impl Fn(&str) -> bool,
) -> Vec<(String, egui::Rect)> {
    fixture
        .clipped_shapes()
        .into_iter()
        .filter_map(|(_, shape)| match shape {
            Shape::Text(text)
                if matches(text.galley.text()) && near.intersects(text.visual_bounding_rect()) =>
            {
                Some((text.galley.text().to_string(), text.visual_bounding_rect()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn s10_the_headings_stay_inside_the_tab_rows() {
    for pixels_per_point in SCALES {
        let fixture = screen_fixture("s10-tabs", pixels_per_point);
        let layout = fixture.app().layout();
        let rows = [
            (
                must(layout.lower_tabs, "lower_tabs"),
                ["ボーカル編集", "ミキサー"],
            ),
            (
                must(layout.side_pane_tabs, "side_pane_tabs"),
                ["ガイド", "詳細"],
            ),
        ];
        // タブの行は切り抜かないので、切り抜きの判定では分からない。 行の矩形と直接比べる
        let mut outside = Vec::new();
        for (row, labels) in rows {
            // 部品の位置は 1/32 px の刻みに丸められ、行の端とは刻み 1 つまでずれる
            let inner = row.expand(1.0 / 32.0);
            for label in labels {
                let button = fixture
                    .harness
                    .get_by_role_and_label(Role::Button, label)
                    .rect();
                // 行からはみ出した文も拾えるよう、行の上下を広げた範囲で探す
                let texts = glyph_rects(&fixture, row.expand(20.0), |text| text == label);
                assert_eq!(texts.len(), 1, "見出し「{label}」の文: {texts:?}");
                for (what, rect) in [("ボタン", button), ("文", texts[0].1)] {
                    if !inner.contains_rect(rect) {
                        outside.push((label, what, rect, row));
                    }
                }
            }
        }
        assert_eq!(
            outside,
            [],
            "表示倍率 {pixels_per_point}: タブの行からはみ出す見出し"
        );
    }
}

#[test]
fn s10_the_bar_numbers_stay_inside_the_ruler() {
    for pixels_per_point in SCALES {
        let mut fixture = loaded_fixture("s10-bars", pixels_per_point);
        fixture.set_tempo_120();
        let ruler = must(fixture.app().layout().ruler, "ruler");
        let numbers = glyph_rects(&fixture, ruler.expand(20.0), |text| {
            !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
        });
        assert!(
            numbers.iter().any(|(text, _)| text == "1"),
            "時間ルーラーに小節番号がある: {numbers:?}"
        );
        let below: Vec<_> = numbers
            .iter()
            .filter(|(_, rect)| rect.bottom() > ruler.bottom() + OVERFLOW_TOLERANCE)
            .collect();
        assert!(
            below.is_empty(),
            "表示倍率 {pixels_per_point}: ルーラー {ruler:?} の下端を超える小節番号 {below:?}"
        );
    }
}

#[test]
fn q2_the_time_labels_fit_the_upper_row_and_do_not_overlap_the_bar_numbers() {
    for pixels_per_point in SCALES {
        let mut fixture = loaded_fixture("f206-q2", pixels_per_point);
        fixture.set_tempo_120();
        let ruler = must(fixture.app().layout().ruler, "ruler");
        // 時刻の数字の形は、上の段に収まる
        let glyphs = glyph_rects(&fixture, ruler, |text| text.contains(':'));
        assert!(
            !glyphs.is_empty(),
            "表示倍率 {pixels_per_point}: 時間ルーラーに時刻がある"
        );
        let outside: Vec<_> = glyphs
            .iter()
            .filter(|(_, rect)| {
                rect.top() < ruler.top() - OVERFLOW_TOLERANCE
                    || rect.bottom() > ruler.top() + 14.0 + OVERFLOW_TOLERANCE
            })
            .collect();
        assert!(
            outside.is_empty(),
            "表示倍率 {pixels_per_point}: ルーラー {ruler:?} の上の段 (14 px) をはみ出す時刻の数字の形 {outside:?}"
        );
        // 時刻の行の箱は、小節番号の行の箱に重ならない (ちょうど接するのはよい)。 時刻を置く位置は時間ルーラーの
        // 上端の 1 px 上なので、上へ 1 px 広げた矩形で集める
        let text_area =
            egui::Rect::from_min_max(egui::pos2(ruler.left(), ruler.top() - 1.0), ruler.max);
        let row_boxes: Vec<(String, egui::Rect)> = fixture
            .clipped_shapes()
            .into_iter()
            .filter_map(|(_, shape)| match shape {
                Shape::Text(text) if text_area.contains(text.pos) => Some((
                    text.galley.text().to_string(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect();
        let time_bottom = row_boxes
            .iter()
            .filter(|(text, _)| text.contains(':'))
            .map(|(_, rect)| rect.bottom())
            .max_by(f32::total_cmp);
        let number_top = row_boxes
            .iter()
            .filter(|(text, _)| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()))
            .map(|(_, rect)| rect.top())
            .min_by(f32::total_cmp);
        let time_bottom = time_bottom.expect("時刻の行の箱がある");
        let number_top = number_top.expect("小節番号の行の箱がある");
        assert!(
            time_bottom <= number_top + OVERFLOW_TOLERANCE,
            "表示倍率 {pixels_per_point}: 時刻の行の箱の下端 {time_bottom} が小節番号の行の箱の上端 {number_top} に重なる"
        );
    }
}

/// スクロールして見る領域。 下の端で切れる文は、切れているうちに数えない。 どの場面もスクロールの位置は先頭なので、
/// 上の端の切れは数える。
struct ScrollView {
    rect: egui::Rect,
}

impl ScrollView {
    fn from_top(rect: egui::Rect) -> Self {
        Self { rect }
    }

    /// `clip` で切った文 `text` の切れ方が、この領域の端によるものか。
    fn explains(&self, clip: egui::Rect, text: egui::Rect) -> bool {
        let inside = self.rect.expand(OVERFLOW_TOLERANCE).contains_rect(clip);
        let fits_sideways = text.left() >= clip.left() - OVERFLOW_TOLERANCE
            && text.right() <= clip.right() + OVERFLOW_TOLERANCE;
        let below = text.bottom() > clip.bottom() + OVERFLOW_TOLERANCE;
        let above = text.top() < clip.top() - OVERFLOW_TOLERANCE;
        // 切り抜きの下の端は、領域の端と同じ (中の部品の狭い切り抜きで切れるものは、数える)
        let bottom_is_the_edge = !below || (clip.bottom() - self.rect.bottom()).abs() < 1.0;
        inside && fits_sideways && !above && bottom_is_the_edge
    }
}

/// 画面の文とボタンが、切れず、画面の外に出ないことを確かめる。 `scrolls` はスクロールして見る領域で、
/// その下に続くために確かめから除く文と部品の名前は、`scroll_content` にあるものだけでなければならない。
fn assert_nothing_is_cut(
    fixture: &Fixture,
    scrolls: &[ScrollView],
    scroll_content: &[&str],
    what: &str,
) {
    let screen = egui::Rect::from_min_size(Pos2::ZERO, SCREEN).expand(OVERFLOW_TOLERANCE);
    let shapes = fixture.clipped_shapes();
    let mut cut = Vec::new();
    let mut excluded: Vec<String> = Vec::new();
    for (clip, shape) in &shapes {
        let clip = *clip;
        let Shape::Text(text) = shape else {
            continue;
        };
        let rect = text.visual_bounding_rect();
        if !rect.is_positive() {
            continue;
        }
        let whole =
            clip.expand(OVERFLOW_TOLERANCE).contains_rect(rect) && screen.contains_rect(rect);
        if whole {
            continue;
        }
        if scrolls.iter().any(|scroll| scroll.explains(clip, rect)) {
            excluded.push(text.galley.text().to_string());
        } else {
            cut.push((text.galley.text().to_string(), rect, clip));
        }
    }
    assert_eq!(cut, [], "{what}: 切れている文");

    // 文と部品。 スクロールする領域の中身のうち、見える範囲の下に続くものは除く。 固定の欄の部品は、同じ位置にあっても
    // 除かない
    let scroll_areas: Vec<_> = fixture
        .harness
        .root()
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::ScrollBar)
        .filter_map(|node| node.accesskit_node().parent().map(|parent| parent.id()))
        .collect();
    // 領域の中身は、スクロールバーと同じ親の下にある (スクロールバーは、中身がはみ出したときだけある)
    let is_scroll_content = |node: &egui_kittest::Node<'_>| {
        let mut parent = node.accesskit_node().parent();
        while let Some(ancestor) = parent {
            if scroll_areas.contains(&ancestor.id()) {
                return true;
            }
            parent = ancestor.parent();
        }
        false
    };
    let mut parts: Vec<(Role, String, egui::Rect)> = Vec::new();
    for node in fixture.harness.root().children_recursive() {
        let access = node.accesskit_node();
        let role = access.role();
        let is_part = matches!(
            role,
            Role::Label | Role::Button | Role::ComboBox | Role::CheckBox
        );
        if !is_part || access.bounding_box().is_none() {
            continue;
        }
        let name = access.label().or(access.value()).unwrap_or_default();
        // 空の行のラベルは、描くものがない
        if role == Role::Label && name.is_empty() {
            continue;
        }
        let rect = node.rect();
        let scrolled_below = is_scroll_content(&node)
            && scrolls.iter().any(|scroll| {
                rect.left() >= scroll.rect.left()
                    && rect.right() <= scroll.rect.right()
                    && rect.top() >= scroll.rect.top()
                    && rect.bottom() > scroll.rect.bottom()
            });
        if scrolled_below {
            excluded.push(name);
        } else {
            parts.push((role, name, rect));
        }
    }
    let unexpected: Vec<&String> = excluded
        .iter()
        .filter(|name| !scroll_content.contains(&name.as_str()))
        .collect();
    assert!(
        unexpected.is_empty(),
        "{what}: スクロールの中身でないのに確かめから除いた文と部品 {unexpected:?}"
    );
    let outside: Vec<_> = parts
        .iter()
        .filter(|(role, _, rect)| *role != Role::Label && !screen.contains_rect(*rect))
        .collect();
    assert!(
        outside.is_empty(),
        "{what}: 画面の外に出るボタン {outside:?}"
    );
    // 切り抜きの外に全部が出た文と部品は、何も描かれず、上の文の確かめにかからない
    let drawn: Vec<egui::Rect> = shapes
        .iter()
        .map(|(_, shape)| shape.visual_bounding_rect())
        .filter(|rect| rect.is_positive())
        .collect();
    let hidden: Vec<_> = parts
        .iter()
        .filter(|(_, _, rect)| {
            !drawn
                .iter()
                .any(|shape| rect.expand(2.0).contains_rect(*shape))
        })
        .collect();
    assert!(
        hidden.is_empty(),
        "{what}: 描かれていない文と部品 {hidden:?}"
    );
}

/// 「ガイド」の枠の下に続いて、確かめから除いてよい文と部品。
const GUIDE_CONTENT: &[&str] = &[
    // 未解析のボーカルがあると、①-2 の `音符に分ける` の分だけ、手順 4 の番号と題も下に続く
    "4",
    "気になるところを手で直す",
    "音符をドラッグするか矢印キーで移動できます",
    "半音に合わせる",
    "拍に合わせる",
    "合わせる単位",
    "16分",
    "揺れ",
    "100%",
    "▸ ② もっと補正",
    "任意",
    "▸ ③ MIX",
    "▸ ④ 書き出し",
];
/// 「詳細」のインスペクターの下に続いて、確かめから除いてよい文と部品。
const INSPECTOR_CONTENT: &[&str] = &[
    "フェードイン",
    "フェードアウト",
    "0.000",
    "ms",
    "ミュート",
    "ソロ",
    "表示",
    "キー",
    "曲のキーと同じ",
    "dB",
    "パン",
    "C",
    "開始位置",
    "サンプル数",
];
/// 「ライセンス表記」の本文の下に続いて、確かめから除いてよい行。 下端にかかる行は、行の高さ (Segoe UI があるか
/// どうか) で変わる。
const LICENSE_CONTENT: &[&str] = &[
    "OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE",
    "SOFTWARE.",
    "Microsoft の C ランタイムについて",
];

/// 「使い方」の本文の下に続いて、確かめから除いてよい文。 どの段落から下に続くかは、行の高さ (Segoe UI があるか
/// どうか) で変わるので、2 の手順の 2 つ目の段落から下を並べる。
const USAGE_CONTENT: &[&str] = &[
    "・",
    "位置が合っていないときは、出ている候補を押して聴き比べてください。 タイムラインで歌の波形を左右にドラッグして、自分で合わせることもできます。",
    "3. ボーカルを自動補正（ガイドの ①-3）",
    "歌のキーを確かめ、補正の強さとタイミングの強さを選んで、「補正する」を押します。 音の高さと、歌うタイミングのずれが、まとめて直ります。",
    "強くするほど正確になりますが、歌い方の自然さは減ります。 まず最初の設定で聴いてみて、強さを変えてかけ直してください。 「補正を取り消す」で、補正する前に戻せます。",
    "画面の上の「比較して聴く」で「補正前」を選び、「左右で比較」をオンにすると、左から直す前の歌、右から直した後の歌が聞こえます。",
    "4. 気になるところを手で直す（ガイドの ①-4）",
    "画面の下の音符を、1 つずつ直せます。 手で直した所は、自動補正をかけ直しても、そのまま残ります。",
    "音の高さ：音符を上下にドラッグします",
    "歌い始めの位置：音符を左右にドラッグします",
    "長さ：音符の右端を左右にドラッグします",
    "声の揺れ：音符を選んで「揺れ」のスライダーを動かします",
    "分ける、つなげる、消す：音符を右クリックして選びます",
    "うまくいかないときは、音符を選んで「編集」メニューの「音符を解析値に戻す」を使うと、音の高さや位置などが、直す前の値に戻ります。 自動補正も消えます。 分けた所とつなげた所は戻らないので、「元に戻す」を使ってください。",
    "5. MIX 音源を書き出す（ガイドの ④-1）",
    "「MIX 音源を書き出す…」を押すと、カラオケと歌を合わせた WAV ファイルを作れます。 設定は、迷ったらそのままで大丈夫です。",
    "重ねた音が大きすぎて割れるときは、割れない音量まで、全体を自動で下げます。",
    "再生する",
    "画面の上の再生ボタンか、スペースキーで再生します。 上の目盛りを押すと、その位置から聴けます。",
    "同じ所を繰り返し聴くには、目盛りの上をドラッグして範囲を選び、画面の上のループ再生のボタンを押します。 ループ再生がすでにオンのときは、範囲を選ぶだけで、その範囲を繰り返します。 ピンクの帯の両端をドラッグすると、範囲を直せます。",
    "声とカラオケの音量を合わせる",
    "画面の左のトラック一覧で、トラックごとのスライダーを動かして音量を変えます。 「MUTE」でそのトラックを消し、「SOLO」でそのトラックだけを聴けます。 ミュートにしたトラックは、書き出す音源にも入りません。",
    "保存する",
    "「ファイル」メニューの「保存」で、作業の途中を保存できます。 音源ファイルそのものは保存に含まれないので、元のファイルを消したり動かしたりしないでください。 続きは「ファイル」メニューの「最近使ったプロジェクト」から開けます。",
    "困ったとき",
    "音が出ない：「設定」メニューの「オーディオ設定…」で、出力デバイスを確かめてください",
    "「音源が見つかりません」と出る：トラックを選び、「詳細」の「再リンク」で、元のファイルを選び直してください",
    "補正したら不自然になった：①-3 の強さを弱くして、かけ直してください",
];

/// 「ショートカット一覧」の本文の下に続いて、確かめから除いてよい文。 どの行から下に続くかは、行の高さ (Segoe UI が
/// あるかどうか) で変わるので、「ボーカル編集で」の表の後ろの方から下を並べる。
const SHORTCUT_CONTENT: &[&str] = &[
    "←",
    "選んだ音符を前へ動かす",
    "→",
    "選んだ音符を後ろへ動かす",
    "Shift+←",
    "選んだ音符を少しだけ前へ動かす",
    "Shift+→",
    "選んだ音符を少しだけ後ろへ動かす",
    "S",
    "ポインターの位置で音符を分ける",
    "J",
    "選んだ音符をつなげる",
    "Delete",
    "選んだ音符を無音にする",
    "マウスの操作",
    "時間の目盛り",
    "クリック",
    "再生する位置を移す",
    "ドラッグ",
    "範囲を選ぶ",
    "ピンクの帯の端をドラッグ",
    "ループ範囲を直す",
    "タイムライン",
    "Ctrl+ホイール",
    "横に拡大・縮小する",
    "Shift+ホイール",
    "左右に動かす",
    "中ボタンのクリック",
    "波形を左右にドラッグ",
    "トラックの開始位置を動かす",
    "音符",
    "音符を選ぶ",
    "Ctrl+クリック",
    "選ぶ音符を足す、外す",
    "Shift+クリック",
    "前に選んだ音符から、押した音符までを選ぶ",
    "何もない所をドラッグ",
    "囲んだ音符を選ぶ",
    "上下にドラッグ",
    "音の高さを変える",
    "左右にドラッグ",
    "歌い始めの位置を変える",
    "右端を左右にドラッグ",
    "長さを変える",
    "Alt を押しながらドラッグ",
    "「半音に合わせる」「拍に合わせる」を逆にする",
    "右クリック",
    "分ける、つなげる、無音にするなどのメニューを開く",
    "スライダー",
    "Alt を押しながらドラッグ",
    "吸い付かせずに動かす",
    "クリックした後に ← / →",
    "値を減らす、増やす",
    "ウィンドウ",
    "音声ファイルをドロップ",
    "歌ってみたボーカルとして読み込む",
];

/// 右ペインの、今の表示のスクロールする領域。
fn side_pane_scroll(fixture: &Fixture) -> ScrollView {
    let layout = fixture.app().layout();
    if let Some(guide) = layout.guide {
        return ScrollView::from_top(guide);
    }
    // 「詳細」のインスペクターは、下の「音符」の欄 (253 px) と「自動補正」の欄より上
    let inspector = must(layout.inspector, "inspector");
    let section = must(layout.auto_correction_section, "auto_correction_section");
    ScrollView::from_top(inspector.with_max_y(section.top() - 253.0))
}

/// 開いている別ウィンドウ `title` があることを確かめる。
fn assert_window_is_open(fixture: &Fixture, title: &str) {
    let count = fixture
        .harness
        .query_all_by_role_and_label(Role::Window, title)
        .count();
    assert_eq!(count, 1, "ウィンドウ「{title}」が開いている");
}

/// 画面に `text` を描いていることを確かめる (場面が出ていることの前提)。
fn assert_painted(fixture: &Fixture, text: &str) {
    let texts = fixture.painted_texts();
    assert!(
        texts.iter().any(|painted| painted == text),
        "「{text}」を描いている"
    );
}

/// 長さ 20 秒の 2 つのトラックを読み込んだ画面。
pub(super) fn loaded_fixture(label: &str, pixels_per_point: f32) -> Fixture {
    let mut fixture = screen_fixture(label, pixels_per_point);
    fixture.load_long_tracks(2);
    fixture
}

/// S10 の、主な画面の場面。
fn check_main_screen(pixels_per_point: f32) {
    let what = |scene: &str| format!("表示倍率 {pixels_per_point} の{scene}");

    let fixture = screen_fixture("s10-guide", pixels_per_point);
    assert_painted(&fixture, "カラオケ音源を読み込む");
    assert_nothing_is_cut(
        &fixture,
        &[side_pane_scroll(&fixture)],
        GUIDE_CONTENT,
        &what("起動直後"),
    );

    let mut fixture = screen_fixture("s10-detail", pixels_per_point);
    fixture.load_and_select("a.wav", 44100, 44100);
    fixture.show_detail();
    assert_painted(&fixture, "自動補正");
    assert_nothing_is_cut(
        &fixture,
        &[side_pane_scroll(&fixture)],
        INSPECTOR_CONTENT,
        &what("「詳細」"),
    );

    // 解析結果のある下段 (音高の目盛り、音符、声の大きさの欄)
    fixture.install_analysis(vec![note_a(), note_b()], None);
    assert_nothing_is_cut(
        &fixture,
        &[side_pane_scroll(&fixture)],
        INSPECTOR_CONTENT,
        &what("解析結果のある下段"),
    );

    let mut fixture = loaded_fixture("s10-ruler", pixels_per_point);
    fixture.set_tempo_120();
    let ruler = must(fixture.app().layout().ruler, "ruler");
    let bar_number_is_shown = fixture.clipped_shapes().iter().any(|(_, shape)| {
        matches!(shape, Shape::Text(text)
            if text.galley.text() == "1" && ruler.intersects(text.visual_bounding_rect()))
    });
    assert!(bar_number_is_shown, "時間ルーラーに小節番号がある");
    assert_nothing_is_cut(
        &fixture,
        &[side_pane_scroll(&fixture)],
        GUIDE_CONTENT,
        &what("時間ルーラー"),
    );

    fixture.click_button("ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
    assert_nothing_is_cut(
        &fixture,
        &[side_pane_scroll(&fixture)],
        GUIDE_CONTENT,
        &what("「ミキサー」"),
    );
}

/// S10 の、別ウィンドウとダイアログの場面。
fn check_windows(pixels_per_point: f32) {
    let what = |scene: &str| format!("表示倍率 {pixels_per_point} の{scene}");
    let check = |fixture: &Fixture, scene: &str| {
        assert_nothing_is_cut(
            fixture,
            &[side_pane_scroll(fixture)],
            GUIDE_CONTENT,
            &what(scene),
        );
    };

    let mut fixture = loaded_fixture("s10-tempo", pixels_per_point);
    fixture.open_tempo_window("— BPM");
    assert_window_is_open(&fixture, "テンポと拍子");
    check(&fixture, "テンポと拍子");

    let mut fixture = loaded_fixture("s10-export", pixels_per_point);
    fixture.open_export();
    assert_window_is_open(&fixture, "MIX 音源を書き出す");
    check(&fixture, "書き出し");

    let mut fixture = loaded_fixture("s10-audio", pixels_per_point);
    fixture.click_label("設定");
    fixture.press("オーディオ設定…");
    fixture.settle();
    assert_window_is_open(&fixture, "オーディオ設定");
    check(&fixture, "オーディオ設定");

    let mut fixture = loaded_fixture("s10-cache", pixels_per_point);
    fixture.click_label("設定");
    fixture.press("キャッシュ設定…");
    assert_window_is_open(&fixture, "キャッシュ設定");
    check(&fixture, "キャッシュ設定");

    let mut fixture = loaded_fixture("s10-license", pixels_per_point);
    fixture.click_menu("ヘルプ");
    fixture.press("ライセンス表記");
    assert_window_is_open(&fixture, "ライセンス表記");
    // 本文はスクロールする。 領域は、先頭の行を切り抜く範囲
    let body = fixture
        .clipped_shapes()
        .into_iter()
        .find_map(|(clip, shape)| match shape {
            Shape::Text(text) if text.galley.text().starts_with("Utattemix は MIT") => Some(clip),
            _ => None,
        });
    assert_nothing_is_cut(
        &fixture,
        &[
            side_pane_scroll(&fixture),
            ScrollView::from_top(must(body, "ライセンス表記の本文")),
        ],
        &[GUIDE_CONTENT, LICENSE_CONTENT].concat(),
        &what("ライセンス表記"),
    );

    let mut fixture = loaded_fixture("s10-usage", pixels_per_point);
    fixture.click_menu("ヘルプ");
    fixture.press("使い方");
    assert_window_is_open(&fixture, "使い方");
    // 本文はスクロールする。 領域は、先頭の見出しを切り抜く範囲
    let body = fixture
        .clipped_shapes()
        .into_iter()
        .find_map(|(clip, shape)| match shape {
            Shape::Text(text) if text.galley.text() == "はじめに" => Some(clip),
            _ => None,
        });
    assert_nothing_is_cut(
        &fixture,
        &[
            side_pane_scroll(&fixture),
            ScrollView::from_top(must(body, "使い方の本文")),
        ],
        &[GUIDE_CONTENT, USAGE_CONTENT].concat(),
        &what("使い方"),
    );

    let mut fixture = loaded_fixture("s10-shortcuts", pixels_per_point);
    fixture.click_menu("ヘルプ");
    fixture.press("ショートカット一覧");
    assert_window_is_open(&fixture, "ショートカット一覧");
    // 本文はスクロールする。 領域は、先頭の見出しを切り抜く範囲
    let body = fixture
        .clipped_shapes()
        .into_iter()
        .find_map(|(clip, shape)| match shape {
            Shape::Text(text) if text.galley.text() == "どの画面でも" => Some(clip),
            _ => None,
        });
    assert_nothing_is_cut(
        &fixture,
        &[
            side_pane_scroll(&fixture),
            ScrollView::from_top(must(body, "ショートカット一覧の本文")),
        ],
        &[GUIDE_CONTENT, SHORTCUT_CONTENT].concat(),
        &what("ショートカット一覧"),
    );

    let mut fixture = loaded_fixture("s10-version", pixels_per_point);
    fixture.click_menu("ヘルプ");
    fixture.press("バージョン情報");
    assert_window_is_open(&fixture, "バージョン情報");
    check(&fixture, "バージョン情報");

    let mut fixture = loaded_fixture("s10-confirm", pixels_per_point);
    fixture.file_item("新規プロジェクト");
    assert_painted(&fixture, "変更を保存しますか?");
    check(&fixture, "確認のダイアログ");
}

/// S10 の、メニューを開いた場面。
fn check_menus(pixels_per_point: f32) {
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
        let mut fixture = loaded_fixture("s10-menu", pixels_per_point);
        let closed = fixture.painted_texts().len();
        fixture.click_menu(menu);
        assert!(
            fixture.painted_texts().len() > closed,
            "メニュー「{menu}」が開いている"
        );
        assert_nothing_is_cut(
            &fixture,
            &[side_pane_scroll(&fixture)],
            GUIDE_CONTENT,
            &format!("表示倍率 {pixels_per_point} のメニュー「{menu}」"),
        );
    }
}

/// アプリの画面の書体 (欧文、日本語の第 1 候補、記号) のうち、この環境にないものを知らせる。 文字の幅で結果が
/// 変わりうるテストが呼ぶ。
pub(super) fn report_missing_app_fonts(test: &str) {
    report_missing_fonts(test, &["segoeui.ttf", "NotoSansJP-VF.ttf", "seguisym.ttf"]);
}

#[test]
fn s10_nothing_is_cut_on_the_main_screen() {
    report_missing_app_fonts("s10_nothing_is_cut_on_the_main_screen");
    SCALES.into_iter().for_each(check_main_screen);
}

#[test]
fn s10_nothing_is_cut_in_the_windows_and_dialogs() {
    report_missing_app_fonts("s10_nothing_is_cut_in_the_windows_and_dialogs");
    SCALES.into_iter().for_each(check_windows);
}

#[test]
fn s10_nothing_is_cut_in_the_menus() {
    report_missing_app_fonts("s10_nothing_is_cut_in_the_menus");
    SCALES.into_iter().for_each(check_menus);
}
