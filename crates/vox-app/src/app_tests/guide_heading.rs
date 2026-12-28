//! ガイドの段階の見出し、①-3 と ①-4 の中身の左端、起動時の幅で 1 行に入ることの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-29-f214-guide-heading-indent.md` の検証項目 H1〜H3・H5・H6)。
//! H4 (印を描く書体) は `fonts_layout.rs`、H7 (最小の幅) は `guide_manual_step.rs` が確かめる。
//!
//! 期待値は feature doc と実装計画の literal。

use egui::accesskit::Role;
use egui::epaint::TextShape;
use egui::{Color32, Rect, Shape};
use egui_kittest::Harness;

use super::fonts_layout::{SCALES, report_missing_app_fonts};
use super::rhea_layout::{GuideScene, GuideScreen, guide_screen, painted_text, set_guide_width};
use super::*;
use crate::auto_correction::{CorrectionResult, PitchCounts, TimingCounts, TimingOutcome};
use crate::guide::{CoverVocalStep, GuideStage};
use crate::test_shapes::{painted_shapes, text_styles};

const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEE);
const WEAK_TEXT: Color32 = Color32::from_rgb(0x9A, 0xA1, 0xB2);
/// 段階の見出しの文字 (印を除く)。
const HEADINGS: [&str; 4] = ["① 基本補正", "② もっと補正", "③ MIX", "④ 書き出し"];
/// 手順の題の左端の x。 境界をつかむ幅 6、左の余白 8、番号の丸の直径 18、間 8 の和。
const TITLE_LEFT: f32 = 40.0;
/// 画素への丸めで許す幅 (px)。
const PIXEL_ROUNDING: f32 = 0.5;

const DESCRIPTION: &str = "音符はドラッグか矢印キーで動かせます";
const SUMMARY: &str = "音の高さ 1234 個、タイミング 5678 個を補正しました";
const FIX: &str = "「とても長い名前を付けた歌ってみたボーカルのトラック」は、音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください";
const NOTICE: &str = "テンポか開始位置が変わりました。かけ直してください";
const MIX_BUTTON: &str = "MIX 音源を書き出す…";
const CORRECTION_ITEMS: [&str; 4] = [
    "補正の強さ: しない",
    "補正の強さ: 弱",
    "補正の強さ: 中",
    "補正の強さ: 強",
];
const TIMING_ITEMS: [&str; 4] = [
    "タイミングの強さ: しない",
    "タイミングの強さ: 弱",
    "タイミングの強さ: 中",
    "タイミングの強さ: 強",
];

/// 役割が `role` で名前が `label` の部品の矩形。 なければ失敗。
#[track_caller]
fn node_rect<State>(harness: &Harness<'_, State>, role: Role, label: &str) -> Rect {
    let rect = harness
        .query_all_by_role_and_label(role, label)
        .next()
        .map(|node| node.rect());
    assert!(rect.is_some(), "{role:?} 「{label}」がある");
    rect.unwrap_or(Rect::NOTHING)
}

// ---- H1: 見出し ----

/// 開いている段階が `open` のとき、4 つの見出しが 16 px で、開いていれば `TEXT`、閉じていれば `WEAK_TEXT`、行の高さ 32 px。
#[track_caller]
fn assert_headings(fixture: &Fixture, open: usize) {
    for (index, name) in HEADINGS.into_iter().enumerate() {
        let (mark, color) = if index == open {
            ("⏷", TEXT)
        } else {
            ("⏵", WEAK_TEXT)
        };
        let heading = format!("{mark} {name}");
        assert_eq!(
            text_styles(&fixture.harness, &heading),
            [(16.0, color)],
            "{heading}"
        );
        let height = node_rect(&fixture.harness, Role::Button, &heading).height();
        assert_eq!(height, 32.0, "{heading} の行の高さ");
    }
}

#[test]
fn h1_the_four_headings_are_16_px_in_the_colors_of_their_stages() {
    let mut fixture = Fixture::new("gh-h1");
    assert_headings(&fixture, 0);
    fixture.click_button("⏵ ④ 書き出し");
    assert_headings(&fixture, 3);
}

// ---- H2: `任意` ----

#[test]
fn h2_the_optional_mark_is_small_and_weak_whether_stage_2_is_open_or_not() {
    let mut fixture = Fixture::new("gh-h2");
    for (mark, open) in [("⏵", false), ("⏷", true)] {
        if open {
            fixture.click_button("⏵ ② もっと補正");
        }
        assert_eq!(
            text_styles(&fixture.harness, "任意"),
            [(12.0, WEAK_TEXT)],
            "② が開いている: {open}"
        );
        // 見出しの右 8 px、行の縦の中央
        let heading = node_rect(
            &fixture.harness,
            Role::Button,
            &format!("{mark} ② もっと補正"),
        );
        let optional = node_rect(&fixture.harness, Role::Label, "任意");
        assert!(
            (optional.left() - heading.right() - 8.0).abs() <= PIXEL_ROUNDING,
            "② が開いている {open}: {optional:?} は {heading:?} の右 8 px"
        );
        assert!(
            (optional.center().y - heading.center().y).abs() <= PIXEL_ROUNDING,
            "② が開いている {open}: {optional:?} は {heading:?} と同じ中央"
        );
    }
}

// ---- H3: 開閉で見出しの文字が動かない ----

/// 見出し `heading` の `①` の字の左端の x。
#[track_caller]
fn circled_one_left(harness: &Harness<'_, GuideScreen>, heading: &str) -> f32 {
    let text = painted_text(harness, heading);
    let row = &text.galley.rows[0];
    let glyph = row.glyphs.iter().find(|glyph| glyph.chr == '①');
    assert!(glyph.is_some(), "{heading} に ① がある");
    text.pos.x + row.pos.x + glyph.map_or(0.0, |glyph| glyph.pos.x)
}

#[test]
fn h3_the_heading_text_does_not_move_when_the_stage_opens_and_closes() {
    for pixels_per_point in SCALES {
        // 4 つの見出しがすべて見える高さの画面で、④ を開いて ① を閉じる
        let mut harness = guide_screen(pixels_per_point, 280.0, GuideScene::default());
        let open = circled_one_left(&harness, "⏷ ① 基本補正");
        let center = node_rect(&harness, Role::Button, "⏵ ④ 書き出し").center();
        harness.hover_at(center);
        harness.drag_at(center);
        harness.drop_at(center);
        harness.run_steps(3);
        let closed = circled_one_left(&harness, "⏵ ① 基本補正");
        assert!(
            (open - closed).abs() < 0.01,
            "表示倍率 {pixels_per_point}: 開いて {open}、閉じて {closed}"
        );
    }
}

// ---- H5: ①-3 と ①-4 の中身の左端 ----

#[track_caller]
fn assert_title_left(left: f32, what: &str) {
    assert!(
        (left - TITLE_LEFT).abs() <= PIXEL_ROUNDING,
        "{what}: 左端 {left} は題の左端 {TITLE_LEFT}"
    );
}

/// ①-3 に、結果の文、直し方の文、知らせをすべて出し、①-2 に `＋ 追加` がある場面。
fn full_scene() -> GuideScene {
    GuideScene {
        cover: CoverVocalStep::Analyzed { notes: 12345 },
        correction_result: CorrectionResult::Applied {
            pitch: Some(PitchCounts {
                notes: 1234,
                hand_edited: 0,
            }),
            timing: TimingOutcome {
                corrected: Some(TimingCounts {
                    moved: 5678,
                    hand_placed: 0,
                }),
                fixes: vec![FIX.to_string()],
            },
        },
        notices: vec![NOTICE],
        ..GuideScene::default()
    }
}

/// 強さの 4 つの項目の、どの行も左端の項目が題の左端から始まる。
#[track_caller]
fn assert_rows_start_at_the_title(
    harness: &Harness<'_, GuideScreen>,
    items: [&str; 4],
    what: &str,
) {
    let rects = items.map(|item| node_rect(harness, Role::Button, item));
    for rect in rects {
        let row_left = rects
            .iter()
            .filter(|other| (other.top() - rect.top()).abs() < 1.0)
            .map(Rect::left)
            .fold(f32::INFINITY, f32::min);
        assert_title_left(row_left, &format!("{what}: 行の先頭 {rects:?}"));
    }
}

#[test]
fn h5_the_contents_of_steps_3_and_4_start_at_the_title() {
    report_missing_app_fonts("h5_the_contents_of_steps_3_and_4_start_at_the_title");
    for pixels_per_point in SCALES {
        for width in [480.0, 280.0, 200.0] {
            let what = format!("表示倍率 {pixels_per_point}、幅 {width}");
            let harness = guide_screen(pixels_per_point, width, full_scene());
            for (role, label) in [
                (Role::Label, "補正の強さ"),
                (Role::Label, "タイミングの強さ"),
                (Role::Button, "補正する"),
                (Role::CheckBox, "半音に合わせる"),
                (Role::CheckBox, "拍に合わせる"),
                (Role::Label, "合わせる単位"),
                (Role::Label, "揺れ"),
                // ①-1 と ①-2 は変わらない
                (Role::Button, "読み込む…"),
                (Role::Button, "＋ 追加"),
            ] {
                let rect = node_rect(&harness, role, label);
                assert_title_left(rect.left(), &format!("{what}: {label}"));
            }
            assert_rows_start_at_the_title(&harness, CORRECTION_ITEMS, &what);
            assert_rows_start_at_the_title(&harness, TIMING_ITEMS, &what);
            let apply = node_rect(&harness, Role::Button, "補正する");
            let clear = node_rect(&harness, Role::Button, "補正を取り消す");
            if clear.top() >= apply.bottom() - PIXEL_ROUNDING {
                assert_title_left(clear.left(), &format!("{what}: 補正を取り消す"));
            }
            // 文は、折り返した行も題の左端から
            for sentence in [SUMMARY, FIX, NOTICE, DESCRIPTION] {
                let text = painted_text(&harness, sentence);
                for row in &text.galley.rows {
                    assert_title_left(text.pos.x + row.pos.x, &format!("{what}: {sentence}"));
                }
            }
            if width == 200.0 {
                for sentence in [FIX, DESCRIPTION] {
                    let rows = painted_text(&harness, sentence).galley.rows.len();
                    assert!(rows >= 2, "{what}: 「{sentence}」は折り返す ({rows} 行)");
                }
            }
        }
    }
}

#[test]
fn h5_the_export_button_still_starts_at_the_title() {
    for pixels_per_point in SCALES {
        for width in [480.0, 280.0, 200.0] {
            let scene = GuideScene {
                stage: GuideStage::Export,
                ..GuideScene::default()
            };
            let harness = guide_screen(pixels_per_point, width, scene);
            let rect = node_rect(&harness, Role::Button, MIX_BUTTON);
            assert_title_left(
                rect.left(),
                &format!("表示倍率 {pixels_per_point}、幅 {width}"),
            );
        }
    }
}

// ---- H6: 起動時の幅 ----

/// `rect` の中に描いた `content` の文字。
#[track_caller]
fn text_inside<State>(harness: &Harness<'_, State>, rect: Rect, content: &str) -> TextShape {
    let found: Vec<TextShape> = painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text)
                if text.galley.text() == content
                    && rect
                        .contains(Rect::from_min_size(text.pos, text.galley.size()).center()) =>
            {
                Some(text)
            }
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1, "{rect:?} の中に「{content}」を描いている");
    found[0].clone()
}

#[test]
fn h6_at_the_initial_side_pane_width_the_items_fit_in_one_line() {
    const TEST: &str = "h6_at_the_initial_side_pane_width_the_items_fit_in_one_line";
    let dir = fonts::default_font_dir();
    if !dir.join("NotoSansJP-VF.ttf").is_file() || !dir.join("segoeui.ttf").is_file() {
        eprintln!("SKIP {TEST}: NotoSansJP-VF.ttf か segoeui.ttf がない");
        return;
    }
    let fixture = Fixture::new("gh-h6");
    assert_close(
        fixture.app().side_pane_width(),
        280.0,
        "起動時の右ペインの幅",
    );

    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let harness = guide_screen(pixels_per_point, 280.0, GuideScene::default());
        for items in [CORRECTION_ITEMS, TIMING_ITEMS] {
            let rects = items.map(|item| node_rect(&harness, Role::Button, item));
            assert!(
                rects
                    .iter()
                    .all(|rect| (rect.top() - rects[0].top()).abs() < 1.0),
                "{what}: 4 つの項目は同じ行 {rects:?}"
            );
            // ボタンの左右の余白は 12 px のまま
            let text = text_inside(&harness, rects[2], "中");
            let padding = rects[2].width() - text.galley.size().x;
            assert!(
                (padding - 24.0).abs() <= 1.0,
                "{what}: 「中」のボタンの幅と文字の幅の差 {padding}"
            );
        }
        let apply = node_rect(&harness, Role::Button, "補正する");
        let clear = node_rect(&harness, Role::Button, "補正を取り消す");
        assert!(
            (apply.top() - clear.top()).abs() < 1.0,
            "{what}: 2 つのボタンは同じ行 {apply:?} {clear:?}"
        );
        let rows = painted_text(&harness, DESCRIPTION).galley.rows.len();
        assert_eq!(rows, 1, "{what}: 説明の文は 1 行");
    }
}

/// 説明の文と 2 つのボタンの行は、ちょうど入る幅の 1 px 広い方で 1 行、2 px 狭い方で折り返す (境の測り方は
/// `rhea_layout.rs` の R14 と同じ)。
#[test]
fn h6_the_sentence_and_the_buttons_wrap_only_when_they_do_not_fit() {
    report_missing_app_fonts("h6_the_sentence_and_the_buttons_wrap_only_when_they_do_not_fit");
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let mut harness = guide_screen(pixels_per_point, 480.0, GuideScene::default());
        let text = painted_text(&harness, DESCRIPTION);
        assert_eq!(text.galley.rows.len(), 1, "{what}: 広ければ 1 行");
        // 左端から文まで、文、右の余白 8 px
        let exact = text.pos.x + text.galley.size().x + 8.0;
        for (width, rows) in [(exact + 1.0, 1), (exact - 2.0, 2)] {
            set_guide_width(&mut harness, width);
            let text = painted_text(&harness, DESCRIPTION);
            assert_eq!(text.galley.rows.len(), rows, "{what}: 説明の文、幅 {width}");
        }

        set_guide_width(&mut harness, 480.0);
        let exact = node_rect(&harness, Role::Button, "補正を取り消す").right() + 8.0;
        for (width, same_row) in [(exact + 1.0, true), (exact - 2.0, false)] {
            set_guide_width(&mut harness, width);
            let apply = node_rect(&harness, Role::Button, "補正する");
            let clear = node_rect(&harness, Role::Button, "補正を取り消す");
            assert_eq!(
                (apply.top() - clear.top()).abs() < 1.0,
                same_row,
                "{what}: 2 つのボタン、幅 {width}: {apply:?} {clear:?}"
            );
            if !same_row {
                assert_title_left(clear.left(), &format!("{what}: 折り返したボタン"));
            }
        }
    }
}
