//! ガイドの ①-3 の強さの欄・結果・知らせと、①-4 の説明の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-28-f203-reduce-explanations.md` の検証項目 J11・J12・J14〜J16・J25 の ①-3・①-4 の分)。
//!
//! 期待値は feature doc の literal。

use egui::accesskit::{Role, Toggled};
use egui::{Color32, Pos2, Shape};
use egui_kittest::Harness;
use vox_core::{BeatResolution, Command, KeyMode, MusicalKey, Seconds};

use super::auto_correction::{APPLY, CLEAR, Kind, plain};
use super::fonts_layout::{SCALES, report_missing_app_fonts};
use super::guide::must_part;
use super::overwrite_manual::run_scene;
use super::rhea_layout::{GuideScene, GuideScreen, guide_screen, set_guide_width};
use super::timing_correction::{two_vocal_scene, with_tempo, without_tempo};
use super::timing_drag::timed;
use super::*;
use crate::auto_correction::CorrectionRequest;
use crate::test_shapes::{small_texts, text_styles};

/// ガイドの ① の手順 3 と 4 (0 から)。
const CORRECT: usize = 2;
const EDIT_BY_HAND: usize = 3;
const SMALL_WEAK: (f32, Color32) = (12.0, Color32::from_rgb(0x9A, 0xA1, 0xB2));
/// 丸めで許す幅 (px)。
const PIXEL_ROUNDING: f32 = 0.5;

const STRENGTH_HINT: &str = "正しい音階にどれだけ近づけるかを指定します";
const DESCRIPTION: &str = "音符をドラッグするか矢印キーで移動できます";
const DESCRIPTION_HINT: &str = "上下にドラッグすると音の高さ、左右にドラッグすると開始位置、右端を左右にドラッグすると長さが変わります。 右クリックで分割・結合・無音にできます";
const NO_TEMPO: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";
const CANNOT_ESTIMATE: &str = "音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください";
const KEY_CHANGED: &str = "キーが変わりました。かけ直してください";
const REANALYZED: &str = "解析し直しました。かけ直してください";
const TIMING_OFF: &str = "テンポか開始位置が変わりました。かけ直してください";
const TIMING_ITEMS: [&str; 4] = [
    "タイミングの強さ: しない",
    "タイミングの強さ: 弱い",
    "タイミングの強さ: ふつう",
    "タイミングの強さ: 強い",
];

impl Fixture {
    /// ①-3 の結果の文 `sentence` のノードの (中心, 読み上げの説明)。
    #[track_caller]
    fn result_node(&self, sentence: &str) -> (Pos2, Option<String>) {
        let (rect, _) = must_part(self.guide_step_part(CORRECT, Role::Label, sentence));
        let description = self
            .harness
            .query_all_by_label(sentence)
            .find(|node| node.rect() == rect)
            .and_then(|node| node.accesskit_node().description());
        (rect.center(), description)
    }

    /// アプリと同じ書体にして描き直す。 標準の書体には日本語の字がなく、文の幅が実際と違う。
    fn use_app_fonts(&mut self) {
        let fonts = crate::fonts::read_system_fonts(&crate::fonts::default_font_dir());
        self.harness
            .ctx
            .set_fonts(crate::fonts::font_definitions(fonts));
        self.harness.run_steps(3);
    }
}

// ---- J12・J25: 結果、直し方、知らせの順と大きさ ----

#[test]
fn j12_the_result_the_fix_and_the_notices_are_all_small() {
    let mut fixture = without_tempo("gc-j12", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.press_step(APPLY);
    let result = "音の高さ 1 個を補正しました";
    assert_eq!(fixture.step_sentences(), [result, NO_TEMPO]);
    assert_eq!(text_styles(&fixture.harness, result), [SMALL_WEAK]);
    assert_eq!(text_styles(&fixture.harness, NO_TEMPO), [SMALL_WEAK]);

    let mut record = fixture.session().document().auto_pitch().cloned();
    if let Some(record) = &mut record {
        record.reanalyzed = true;
    }
    fixture.set_record(record);
    fixture.set_key(MusicalKey::new(2, KeyMode::Major));
    assert_eq!(
        fixture.step_sentences(),
        [result, NO_TEMPO, KEY_CHANGED, REANALYZED]
    );
    assert_eq!(text_styles(&fixture.harness, result), [SMALL_WEAK]);
    for sentence in [NO_TEMPO, KEY_CHANGED, REANALYZED] {
        assert_eq!(
            text_styles(&fixture.harness, sentence),
            [SMALL_WEAK],
            "{sentence}"
        );
    }
}

#[test]
fn j12_the_sentence_of_each_track_that_cannot_be_estimated_is_small() {
    let mut fixture = two_vocal_scene("gc-j12-partial", vec![timed(1, 1100, 1400)]);
    fixture.press_step(APPLY);
    let result = "音の高さ 21 個、タイミング 1 個を補正しました";
    let named = format!("「cover1」は、{CANNOT_ESTIMATE}");
    assert_eq!(fixture.step_sentences(), [result, named.as_str()]);
    assert_eq!(text_styles(&fixture.harness, result), [SMALL_WEAK]);
    assert_eq!(text_styles(&fixture.harness, &named), [SMALL_WEAK]);
}

#[test]
fn j12_the_sentence_when_no_track_can_be_estimated_is_small() {
    let mut fixture = with_tempo("gc-j12-all", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.press_step(APPLY);
    let result = "音の高さ 1 個を補正しました";
    assert_eq!(fixture.step_sentences(), [result, CANNOT_ESTIMATE]);
    assert_eq!(text_styles(&fixture.harness, CANNOT_ESTIMATE), [SMALL_WEAK]);
}

#[test]
fn j12_the_three_notices_are_small() {
    let mut fixture = with_tempo(
        "gc-j12-notices",
        vec![timed(1, 1100, 1400)],
        &[(1100, 1400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    fixture.press_step(APPLY);
    let result = "音の高さ 1 個、タイミング 1 個を補正しました";
    assert_eq!(fixture.step_sentences(), [result], "前提");

    let mut record = fixture.session().document().auto_pitch().cloned();
    if let Some(record) = &mut record {
        record.reanalyzed = true;
    }
    fixture.set_record(record);
    fixture.set_key(MusicalKey::new(2, KeyMode::Major));
    assert!(fixture.session_mut().apply(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 100.0,
        keep_beats: false,
    }));
    fixture.harness.run();

    assert_eq!(
        fixture.step_sentences(),
        [result, KEY_CHANGED, TIMING_OFF, REANALYZED]
    );
    for sentence in [KEY_CHANGED, TIMING_OFF, REANALYZED] {
        assert_eq!(
            text_styles(&fixture.harness, sentence),
            [SMALL_WEAK],
            "{sentence}"
        );
    }
}

#[test]
fn j12_the_long_small_result_wraps_in_the_narrowest_side_pane() {
    let mut fixture = two_vocal_scene("gc-j12-narrow", vec![timed(1, 1100, 1400)]);
    fixture.press_step(APPLY);
    fixture.narrow_side_pane();
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let result = "音の高さ 21 個、タイミング 1 個を補正しました";
    let painted: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == result => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(painted.len(), 1, "結果の文を描いた文字が 1 つ");
    let galley = &painted[0].galley;
    assert!(galley.rows.len() >= 2, "最小の幅では折り返す");
    assert!(!galley.elided, "省略しない");
    let drawn: String = galley.rows.iter().map(|row| row.text()).collect();
    assert_eq!(drawn, result, "全文を描く");
    assert!(
        painted[0].visual_bounding_rect().right() <= side.right() + 1e-3,
        "右ペインの内側"
    );
}

// ---- f210 G5: 右ペインが最小の幅の直し方の文と知らせ ----

/// ① の手順 4 の題。
const NEXT_STEP_TITLE: &str = "気になるところを手で直す";

/// ①-3 の `wrapped` の文が、2 行以上に折り返して省かれず、右ペインの中にあり、結果の文 `result` から ①-4 の題まで
/// 上から順に重ならずに並ぶことを確かめる。
#[track_caller]
fn assert_wrapped_without_overlap(fixture: &Fixture, result: &str, wrapped: &[&str]) {
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let mut bottom = f32::NEG_INFINITY;
    for (index, sentence) in [result].iter().chain(wrapped).enumerate() {
        let painted: Vec<_> = fixture
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == *sentence => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(painted.len(), 1, "「{sentence}」を描いた文字が 1 つ");
        let galley = &painted[0].galley;
        // 短い結果の文は 1 行に入る
        if index > 0 {
            assert!(galley.rows.len() >= 2, "折り返す: {sentence}");
        }
        assert!(!galley.elided, "省略しない: {sentence}");
        let rect = painted[0].visual_bounding_rect();
        assert!(
            rect.right() <= side.right() + 1e-3,
            "「{sentence}」は右ペインの内側"
        );
        assert!(
            rect.top() >= bottom - 1e-3,
            "「{sentence}」{rect:?} は前の文の下 ({bottom})"
        );
        bottom = rect.bottom();
    }
    let next = must_part(fixture.guide_part(Role::Label, NEXT_STEP_TITLE)).0;
    assert!(
        next.top() >= bottom - 1e-3,
        "①-4 の題 {next:?} は文の下 ({bottom})"
    );
}

#[test]
fn g5_the_fix_of_a_track_and_the_notices_wrap_without_overlap_when_narrow() {
    report_missing_app_fonts(
        "g5_the_fix_of_a_track_and_the_notices_wrap_without_overlap_when_narrow",
    );
    let mut fixture = two_vocal_scene("gc-g5-notices", vec![timed(1, 1100, 1400)]);
    fixture.press_step(APPLY);
    let mut record = fixture.session().document().auto_pitch().cloned();
    if let Some(record) = &mut record {
        record.reanalyzed = true;
    }
    fixture.set_record(record);
    fixture.set_key(MusicalKey::new(2, KeyMode::Major));
    assert!(fixture.session_mut().apply(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 100.0,
        keep_beats: false,
    }));
    fixture.harness.run();
    let result = "音の高さ 21 個、タイミング 1 個を補正しました";
    let named = format!("「cover1」は、{CANNOT_ESTIMATE}");
    let wrapped = [named.as_str(), KEY_CHANGED, TIMING_OFF, REANALYZED];
    assert_eq!(
        fixture.step_sentences(),
        [result, wrapped[0], wrapped[1], wrapped[2], wrapped[3]],
        "前提"
    );
    // 広い幅では 1 行に入る
    fixture.use_app_fonts();
    let rows: Vec<usize> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == REANALYZED => Some(text.galley.rows.len()),
            _ => None,
        })
        .collect();
    assert_eq!(rows, [1], "広い幅");

    fixture.narrow_side_pane();
    fixture.raise_window(300.0);
    assert_wrapped_without_overlap(&fixture, result, &wrapped);
}

#[test]
fn g5_the_other_fix_sentences_wrap_without_overlap_when_narrow() {
    report_missing_app_fonts("g5_the_other_fix_sentences_wrap_without_overlap_when_narrow");
    let notes = || vec![timed(1, 1100, 1400)];
    for (mut fixture, sentence) in [
        (
            without_tempo("gc-g5-tempo", notes(), &[(1100, 1400)]),
            NO_TEMPO,
        ),
        (
            with_tempo("gc-g5-few", notes(), &[(1100, 1400)]),
            CANNOT_ESTIMATE,
        ),
    ] {
        fixture.press_step(APPLY);
        let result = "音の高さ 1 個を補正しました";
        assert_eq!(fixture.step_sentences(), [result, sentence], "前提");
        fixture.use_app_fonts();
        fixture.narrow_side_pane();
        fixture.raise_window(300.0);
        assert_wrapped_without_overlap(&fixture, result, &[sentence]);
    }
}

// ---- J11: 結果のホバー ----

#[test]
fn j11_the_result_hovers_what_was_kept_and_is_read_as_itself() {
    let mut fixture = run_scene("gc-j11");
    fixture.press_step(APPLY);
    let applied = "音の高さ 4 個、タイミング 2 個を補正しました";
    let applied_hint = "手で直した 2 個の高さと、手で動かした 1 個の位置は、そのままです";
    assert_eq!(fixture.step_sentences(), [applied]);
    let (center, _) = fixture.result_node(applied);
    assert_eq!(fixture.tooltip_lines(center), [applied_hint]);
    let (_, description) = fixture.result_node(applied);
    assert_eq!(description.as_deref(), Some(applied_hint));

    // 取り消しでは位置の文が出ない
    fixture.press_step(CLEAR);
    let cleared = "4 個の補正を取り消しました";
    assert_eq!(fixture.step_sentences(), [cleared]);
    let (center, _) = fixture.result_node(cleared);
    assert_eq!(
        fixture.tooltip_lines(center),
        ["手で直した 2 個の高さは、そのままです"]
    );
}

#[test]
fn j11_a_result_without_anything_kept_by_hand_has_no_hover() {
    let mut fixture = Fixture::correction_fixture("gc-j11-none", &[plain(&[Kind::Plain])]);
    fixture.press_step(APPLY);
    let (center, _) = fixture.result_node("音の高さ 1 個を補正しました");
    assert_eq!(fixture.tooltip_lines(center), Vec::<String>::new());
    let (_, description) = fixture.result_node("音の高さ 1 個を補正しました");
    assert_eq!(description, None);
}

#[test]
fn j11_the_hover_of_the_previous_result_does_not_remain_after_clearing() {
    let mut fixture = run_scene("gc-j11-stale");
    fixture.press_step(APPLY);
    let applied_hint = "手で直した 2 個の高さと、手で動かした 1 個の位置は、そのままです";
    let (center, _) = fixture.result_node("音の高さ 4 個、タイミング 2 個を補正しました");
    fixture.hover_and_wait(center);
    assert!(
        small_texts(&fixture.harness).contains(&applied_hint.to_string()),
        "前提: 前の結果に重ねている"
    );

    // ポインターを動かさずに取り消す
    fixture
        .harness
        .state_mut()
        .run_correction(CorrectionRequest::Clear);
    fixture.harness.run_steps(30);
    let texts = small_texts(&fixture.harness);
    assert!(
        texts.contains(&"4 個の補正を取り消しました".to_string()),
        "{texts:?}"
    );
    assert!(!texts.contains(&applied_hint.to_string()), "{texts:?}");
}

// ---- J14: 強さのホバー ----

#[test]
fn j14_the_correction_strength_name_and_items_hover_the_same_sentence() {
    let mut fixture = Fixture::correction_fixture("gc-j14", &[plain(&[Kind::Plain])]);
    for (role, name) in [
        (Role::Label, "補正の強さ"),
        (Role::Button, "弱い"),
        (Role::Button, "ふつう"),
        (Role::Button, "強い"),
    ] {
        let (rect, _) = must_part(fixture.guide_step_part(CORRECT, role, name));
        assert_eq!(
            fixture.tooltip_lines(rect.center()),
            [STRENGTH_HINT],
            "{name}"
        );
    }

    fixture.show_detail();
    for role in [Role::Label, Role::Slider] {
        let (rect, _) = must_part(fixture.side_part(role, "補正率"));
        assert_eq!(
            fixture.tooltip_lines(rect.center()),
            Vec::<String>::new(),
            "補正率"
        );
    }
}

// ---- J15: タイミングの強さの欄の並び ----

#[track_caller]
fn button_of(harness: &Harness<'_, GuideScreen>, label: &str) -> egui::Rect {
    harness.get_by_role_and_label(Role::Button, label).rect()
}

#[test]
fn j15_the_timing_items_sit_below_the_name_and_wrap_only_when_they_do_not_fit() {
    report_missing_app_fonts(
        "j15_the_timing_items_sit_below_the_name_and_wrap_only_when_they_do_not_fit",
    );
    for pixels_per_point in SCALES {
        let mut harness = guide_screen(pixels_per_point, 480.0, GuideScene::default());
        let strong = button_of(&harness, TIMING_ITEMS[3]);
        // 最後の項目の右端と、右の余白 8 px
        let exact = strong.right() + 8.0;
        for (width, one_row) in [(480.0, true), (exact + 1.0, true), (exact - 2.0, false)] {
            let what = format!("表示倍率 {pixels_per_point}、幅 {width}");
            set_guide_width(&mut harness, width);
            let name = harness.get_by_label("タイミングの強さ").rect();
            let items = TIMING_ITEMS.map(|item| button_of(&harness, item));
            for rect in items {
                assert!(
                    rect.top() >= name.bottom() - PIXEL_ROUNDING,
                    "{what}: {rect:?} は名前 {name:?} の下"
                );
                assert!(
                    rect.right() <= width - 8.0 + PIXEL_ROUNDING,
                    "{what}: {rect:?} は右の余白の内側"
                );
            }
            assert!(
                (items[0].left() - name.left()).abs() < PIXEL_ROUNDING,
                "{what}: 項目は名前の左端から"
            );
            let same_row = items
                .iter()
                .all(|rect| (rect.center().y - items[0].center().y).abs() < 1.0);
            assert_eq!(same_row, one_row, "{what}: {items:?}");

            // どれも押せる。 押した項目が選ばれる
            for item in TIMING_ITEMS {
                let center = button_of(&harness, item).center();
                harness.hover_at(center);
                harness.drag_at(center);
                harness.drop_at(center);
                harness.run_steps(3);
                let toggled = harness
                    .get_by_role_and_label(Role::Button, item)
                    .accesskit_node()
                    .toggled();
                assert_eq!(toggled, Some(Toggled::True), "{what}: {item}");
            }
        }
    }
}

// ---- J16・J25: ①-4 の説明 ----

#[test]
fn j16_step_4_shows_the_short_sentence_and_hovers_the_rest() {
    let mut fixture = Fixture::new("gc-j16");
    let (rect, _) = must_part(fixture.guide_step_part(EDIT_BY_HAND, Role::Label, DESCRIPTION));
    assert_eq!(text_styles(&fixture.harness, DESCRIPTION), [SMALL_WEAK]);
    assert_eq!(
        fixture.tooltip_lines(rect.center()),
        [DESCRIPTION_HINT],
        "ホバー"
    );
}
