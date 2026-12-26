//! アプリの書体と、書体を替えると切れる所の画面のテスト (feature doc f188 の S4・S5・S7〜S10)。
//!
//! 期待値は feature doc と実装計画の literal。 画面は 1280x720 (論理ピクセル) で、表示倍率は 100%・125%・150%。

use egui::accesskit::Role;
use egui::{FontFamily, FontId, TextStyle};

use super::guide::must_part;
use super::vocal_editor::{note_a, note_b};
use super::*;
use crate::lower_pane::LowerTab;

const SCALES: [f32; 3] = [1.0, 1.25, 1.5];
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
fn screen_fixture(label: &str, pixels_per_point: f32) -> Fixture {
    launch_screen(
        label,
        with_app_fonts(Harness::builder().with_pixels_per_point(pixels_per_point)),
    )
}

/// `files` のうち、この環境にないものを `SKIP` の行で知らせる。 テストは、ある書体 (ないものは標準の書体で補う) で続ける。
fn report_missing_fonts(test: &str, files: &[&str]) {
    let dir = fonts::default_font_dir();
    for file in files {
        if !dir.join(file).is_file() {
            eprintln!("SKIP {test}: {file} がない");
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
    assert_eq!(sizes, [13.0, 13.0, 18.0]);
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
        let clear = must_part(fixture.side_part(Role::Button, "選択中の音符の補正を消す")).0;
        let onsets = must_part(fixture.side_part(Role::CheckBox, "発音位置を直す")).0;
        assert!(
            side.bottom() - clear.bottom() >= 8.0 - OVERFLOW_TOLERANCE,
            "表示倍率 {pixels_per_point}: 「自動補正」の欄の下 {clear:?} {side:?}"
        );
        // 「自動補正」の欄は、右ペインの下端の 169 px
        assert!(
            (side.bottom() - 169.0) - onsets.bottom() >= 8.0 - OVERFLOW_TOLERANCE,
            "表示倍率 {pixels_per_point}: 「音符」の欄の下 {onsets:?} {side:?}"
        );
    }
}

// ---- S9: ガイドの手順の下のボタン ----

#[test]
fn s9_the_buttons_under_the_steps_keep_their_room_in_the_row() {
    report_missing_fonts(
        "s9_the_buttons_under_the_steps_keep_their_room_in_the_row",
        &["segoeui.ttf"],
    );
    // 直す前の、28 px の行の上下それぞれの余り (表示倍率ごと)
    for (pixels_per_point, room) in [(1.0, 0.5), (1.25, 0.40625), (1.5, 0.672)] {
        let fixture = screen_fixture("s9", pixels_per_point);
        let circles = fixture.guide_circle_centers();
        // ①-1 と ①-2 の、ボタンの行の下の文
        let sentences = [
            "カラオケ音源がなくても、次の手順へ進めます",
            "カラオケ音源を読み込むと、歌い出しを自動で合わせます",
        ];
        for (step, sentence) in sentences.into_iter().enumerate() {
            let button = must_part(fixture.guide_step_part(step, Role::Button, "読み込む…")).0;
            let next = must_part(fixture.guide_part(Role::Label, sentence)).0;
            // 行は、手順の題の行 (28 px。 丸の中心の 14 px 下まで) の下の 31 px
            let row_top = circles[step].y + 14.0;
            let row_bottom = row_top + 31.0;
            let what = format!(
                "表示倍率 {pixels_per_point} の手順 {}: ボタン {button:?}、行 {row_top}〜{row_bottom}",
                step + 1
            );
            assert!(button.top() - row_top >= room - 0.02, "上の余り。 {what}");
            assert!(
                row_bottom - button.bottom() >= room - 0.02,
                "下の余り。 {what}"
            );
            assert!(button.bottom() <= next.top(), "次の文に重ならない。 {what}");
        }
    }
}

// ---- S10: 文字が切れず、ボタンが画面の外に出ない ----

/// スクロールして見る領域。 端で切れる文は、切れているうちに数えない。
struct ScrollView {
    rect: egui::Rect,
    /// 上の端でも切れてよいか (起動直後はスクロールの位置が先頭なので、切れるのは下の端だけ。 音高の目盛りは中ほどを
    /// 見せるので、上下の両方)。
    both_edges: bool,
}

impl ScrollView {
    fn from_top(rect: egui::Rect) -> Self {
        Self {
            rect,
            both_edges: false,
        }
    }

    /// `clip` で切った文 `text` の切れ方が、この領域の端によるものか。
    fn explains(&self, clip: egui::Rect, text: egui::Rect) -> bool {
        let inside = self.rect.expand(OVERFLOW_TOLERANCE).contains_rect(clip);
        let fits_sideways = text.left() >= clip.left() - OVERFLOW_TOLERANCE
            && text.right() <= clip.right() + OVERFLOW_TOLERANCE;
        let below = text.bottom() > clip.bottom() + OVERFLOW_TOLERANCE;
        let above = text.top() < clip.top() - OVERFLOW_TOLERANCE;
        // 切れる側の切り抜きの端は、領域の端と同じ (中の部品の狭い切り抜きで切れるものは、数える)
        let bottom_is_the_edge = !below || (clip.bottom() - self.rect.bottom()).abs() < 1.0;
        let top_is_the_edge =
            !above || (self.both_edges && (clip.top() - self.rect.top()).abs() < 1.0);
        inside && fits_sideways && bottom_is_the_edge && top_is_the_edge
    }
}

/// 画面の文とボタンが、切れず、画面の外に出ないことを確かめる。 `scrolls` はスクロールして見る領域。
fn assert_nothing_is_cut(fixture: &Fixture, scrolls: &[ScrollView], what: &str) {
    let screen = egui::Rect::from_min_size(Pos2::ZERO, SCREEN).expand(OVERFLOW_TOLERANCE);
    let shapes = fixture.clipped_shapes();
    let mut cut = Vec::new();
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
        if !whole && !scrolls.iter().any(|scroll| scroll.explains(clip, rect)) {
            cut.push((text.galley.text().to_string(), rect, clip));
        }
    }
    assert_eq!(cut, [], "{what}: 切れている文");

    // 文と部品。 スクロールして見る領域の下に続くものは除く
    let parts: Vec<(Role, Option<String>, egui::Rect)> = fixture
        .harness
        .root()
        .children_recursive()
        .filter_map(|node| {
            let access = node.accesskit_node();
            let role = access.role();
            let is_part = matches!(
                role,
                Role::Label | Role::Button | Role::ComboBox | Role::CheckBox
            );
            (is_part && access.bounding_box().is_some())
                .then(|| (role, access.label().or(access.value()), node.rect()))
        })
        // 空の行のラベルは、描くものがない
        .filter(|(role, text, _)| !(*role == Role::Label && text.as_deref() == Some("")))
        .filter(|(_, _, rect)| {
            !scrolls.iter().any(|scroll| {
                rect.left() >= scroll.rect.left()
                    && rect.right() <= scroll.rect.right()
                    && rect.top() >= scroll.rect.top()
                    && rect.bottom() > scroll.rect.bottom()
            })
        })
        .collect();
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

/// 右ペインの、今の表示のスクロールする領域。
fn side_pane_scroll(fixture: &Fixture) -> ScrollView {
    let layout = fixture.app().layout();
    if let Some(guide) = layout.guide {
        return ScrollView::from_top(guide);
    }
    // 「詳細」のインスペクターは、下の「音符」の欄 (238 px) と「自動補正」の欄 (169 px) より上
    let inspector = must(layout.inspector, "inspector");
    ScrollView::from_top(inspector.with_max_y(inspector.bottom() - 238.0 - 169.0))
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
fn loaded_fixture(label: &str, pixels_per_point: f32) -> Fixture {
    let mut fixture = screen_fixture(label, pixels_per_point);
    fixture.load_long_tracks(2);
    fixture
}

/// S10 の、主な画面の場面。
fn check_main_screen(pixels_per_point: f32) {
    let what = |scene: &str| format!("表示倍率 {pixels_per_point} の{scene}");

    let fixture = screen_fixture("s10-guide", pixels_per_point);
    assert_painted(&fixture, "カラオケ音源を読み込む");
    assert_nothing_is_cut(&fixture, &[side_pane_scroll(&fixture)], &what("起動直後"));

    let mut fixture = screen_fixture("s10-detail", pixels_per_point);
    fixture.load_and_select("a.wav", 44100, 44100);
    fixture.show_detail();
    assert_painted(&fixture, "自動補正");
    assert_nothing_is_cut(&fixture, &[side_pane_scroll(&fixture)], &what("「詳細」"));

    // 解析結果のある下段 (音高の目盛り、音符、声の大きさの欄)
    fixture.install_analysis(vec![note_a(), note_b()], None);
    let layout = fixture.app().layout();
    let pitch_axis = ScrollView {
        rect: must(layout.vocal_editor_keys, "vocal_editor_keys")
            .union(must(layout.vocal_editor_area, "vocal_editor_area")),
        both_edges: true,
    };
    assert_nothing_is_cut(
        &fixture,
        &[side_pane_scroll(&fixture), pitch_axis],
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
        &what("時間ルーラー"),
    );

    fixture.click_button("ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
    assert_nothing_is_cut(
        &fixture,
        &[side_pane_scroll(&fixture)],
        &what("「ミキサー」"),
    );
}

/// S10 の、別ウィンドウとダイアログの場面。
fn check_windows(pixels_per_point: f32) {
    let what = |scene: &str| format!("表示倍率 {pixels_per_point} の{scene}");
    let check = |fixture: &Fixture, scene: &str| {
        assert_nothing_is_cut(fixture, &[side_pane_scroll(fixture)], &what(scene));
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
        &what("ライセンス表記"),
    );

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
            &format!("表示倍率 {pixels_per_point} のメニュー「{menu}」"),
        );
    }
}

fn report_missing_fonts_of_s10(test: &str) {
    report_missing_fonts(test, &["segoeui.ttf", "NotoSansJP-VF.ttf", "seguisym.ttf"]);
}

#[test]
fn s10_nothing_is_cut_on_the_main_screen() {
    report_missing_fonts_of_s10("s10_nothing_is_cut_on_the_main_screen");
    SCALES.into_iter().for_each(check_main_screen);
}

#[test]
fn s10_nothing_is_cut_in_the_windows_and_dialogs() {
    report_missing_fonts_of_s10("s10_nothing_is_cut_in_the_windows_and_dialogs");
    SCALES.into_iter().for_each(check_windows);
}

#[test]
fn s10_nothing_is_cut_in_the_menus() {
    report_missing_fonts_of_s10("s10_nothing_is_cut_in_the_menus");
    SCALES.into_iter().for_each(check_menus);
}
