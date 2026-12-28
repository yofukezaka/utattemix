//! 「使い方」ウィンドウの画面のテスト (feature doc f152 の H1・H2・H3)。

use egui::Key;
use egui::accesskit::Role;
use egui::{MouseWheelSource, TouchPhase};

use super::guide::must_part;
use super::project::s14;
use super::vocal_editor::{SCROLL_NOTCHES, frames_with_loudness, note_a, note_b};
use super::*;
use crate::test_shapes::{painted_shapes, text_styles};
use crate::usage_text::{USAGE, UsageBlock};
use crate::usage_window::UsageWindow;

const TITLE: &str = "使い方";
/// 本文の左端の、ウィンドウの左端からの距離 (px)。 線の 1 px と余白の 24 px。
const BODY_LEFT: f32 = 25.0;
/// 文を折り返す幅 (px)。
const WRAP_WIDTH: f32 = 628.0;
/// 箇条書きの印と、印の列の幅 (px)。
const BULLET: &str = "・";
const BULLET_WIDTH: f32 = 16.0;

/// 見出し (上から順)。
const HEADINGS: [&str; 10] = [
    "はじめに",
    "1. カラオケ音源を読み込む（ガイドの ①-1）",
    "2. 歌ってみたボーカルを読み込む（ガイドの ①-2）",
    "3. ボーカルを自動補正（ガイドの ①-3）",
    "4. 気になるところを手で直す（ガイドの ①-4）",
    "5. MIX 音源を書き出す（ガイドの ④-1）",
    "再生する",
    "声とカラオケの音量を合わせる",
    "保存する",
    "困ったとき",
];
/// はじめの段落と、最後の箇条書き。
const FIRST_PARAGRAPH: &str = "Utattemix は、歌ってみたの歌声を、カラオケに合わせて聴きやすく直すアプリです。 右側の「ガイド」を上から順に進めると、歌を直して 1 つの音源ファイルにできます。";
const LAST_ITEM: &str = "補正したら不自然になった：①-3 の強さを弱くして、かけ直してください";

fn heading_texts() -> Vec<&'static str> {
    USAGE
        .iter()
        .filter_map(|block| match block {
            UsageBlock::Heading(text) => Some(*text),
            _ => None,
        })
        .collect()
}

fn block_text(block: &UsageBlock) -> &'static str {
    match block {
        UsageBlock::Heading(text) | UsageBlock::Paragraph(text) | UsageBlock::Item(text) => text,
    }
}

/// 使い方の文の `「」` の中を、重複を除いて、最初に出る順に。
fn quoted_names() -> Vec<&'static str> {
    let mut names = Vec::new();
    for block in USAGE {
        for part in block_text(block).split('「').skip(1) {
            let name = part.split('」').next().unwrap_or_default();
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

// ---- H2: 文 ----

#[test]
fn h2_the_headings_are_the_ten_in_order() {
    assert_eq!(heading_texts(), HEADINGS);
}

#[test]
fn h2_there_are_18_paragraphs_and_8_items_from_the_introduction_to_the_last_advice() {
    let paragraphs = USAGE
        .iter()
        .filter(|block| matches!(block, UsageBlock::Paragraph(_)))
        .count();
    let items = USAGE
        .iter()
        .filter(|block| matches!(block, UsageBlock::Item(_)))
        .count();
    assert_eq!((paragraphs, items), (18, 8));
    assert_eq!(
        USAGE
            .get(..2)
            .map(|blocks| blocks.iter().map(block_text).collect::<Vec<_>>()),
        Some(vec!["はじめに", FIRST_PARAGRAPH])
    );
    assert_eq!(USAGE.last().map(block_text), Some(LAST_ITEM));
}

// ---- H2: 画面 ----

/// 「使い方」だけを開いた画面。 書体と Style はアプリと同じにする。
fn usage_harness(size: egui::Vec2, pixels_per_point: f32) -> Harness<'static, UsageWindow> {
    let builder = with_app_fonts(
        Harness::builder()
            .with_size(size)
            .with_pixels_per_point(pixels_per_point),
    );
    let mut harness = builder.build_ui_state(
        |ui, window: &mut UsageWindow| {
            crate::theme::apply(ui.ctx());
            window.show(ui.ctx());
        },
        UsageWindow::default(),
    );
    let ctx = harness.ctx.clone();
    harness.state_mut().open(&ctx);
    harness.run();
    harness
}

#[track_caller]
fn usage_rect(harness: &Harness<'_, UsageWindow>) -> egui::Rect {
    let count = harness
        .query_all_by_role_and_label(Role::Window, TITLE)
        .count();
    assert_eq!(count, 1, "ウィンドウが開いている");
    harness.get_by_role_and_label(Role::Window, TITLE).rect()
}

/// ウィンドウの上で、手前 (下) に向けて `distance` px ぶんホイールを回す。
fn scroll_down(harness: &mut Harness<'_, UsageWindow>, distance: f32) {
    let center = usage_rect(harness).center();
    harness.hover_at(center);
    harness.run_steps(2);
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -distance),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    harness.run_steps(30);
}

/// 描いた文のうち、切り抜きの中に全体があるもの。 どの文も、切り抜きと本文の左右に収まり、省かれていないことを
/// 確かめる。
#[track_caller]
fn whole_texts(harness: &Harness<'_, UsageWindow>) -> Vec<String> {
    let window = usage_rect(harness);
    // 書体による丸めの差を許す。 1 物理画素
    let tolerance = 1.0 / harness.ctx.pixels_per_point();
    let (left, right) = (
        window.left() + BODY_LEFT,
        window.left() + BODY_LEFT + WRAP_WIDTH,
    );
    let mut texts = Vec::new();
    for clipped in &harness.output().shapes {
        let clip = clipped.clip_rect;
        let mut shapes = vec![&clipped.shape];
        while let Some(shape) = shapes.pop() {
            match shape {
                Shape::Vec(inner) => shapes.extend(inner),
                Shape::Text(text) => {
                    let rect = text.visual_bounding_rect();
                    let content = text.galley.text();
                    if content == TITLE || !rect.is_positive() || !clip.intersects(rect) {
                        continue;
                    }
                    assert!(!text.galley.elided, "省かない: {content}");
                    assert!(
                        rect.left() >= left - tolerance && rect.right() <= right + tolerance,
                        "本文の左右に収まる: {content} {rect:?} {window:?}"
                    );
                    assert!(
                        rect.left() >= clip.left() && rect.right() <= clip.right(),
                        "左右が切れない: {content} {rect:?} {clip:?}"
                    );
                    if clip.expand(tolerance).contains_rect(rect) {
                        texts.push(content.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    texts
}

#[test]
fn h2_every_text_can_be_read_to_the_end_on_any_screen_size_and_scale() {
    // (画面の大きさ, 拡大率)
    for (size, pixels_per_point) in [
        (INITIAL_SIZE, 1.0),
        (vec2(800.0, 300.0), 1.0),
        (INITIAL_SIZE, 1.25),
        (INITIAL_SIZE, 1.5),
        (INITIAL_SIZE, 2.0),
    ] {
        let what = format!("{size:?}、拡大率 {pixels_per_point}");
        let mut harness = usage_harness(size, pixels_per_point);
        let window = usage_rect(&harness);
        assert!((window.width() - 690.0).abs() < 0.1, "{what}: {window:?}");
        assert!(
            window.top() >= 0.0 && window.bottom() <= size.y,
            "{what}: 画面に収まる {window:?}"
        );

        let labels: Vec<String> = window_labels(&harness, TITLE)
            .into_iter()
            .map(|(text, _)| text)
            .filter(|text| text != BULLET)
            .collect();
        assert_eq!(labels.len(), 36, "{what}: {labels:?}");
        assert_eq!(
            labels.first().map(String::as_str),
            Some("はじめに"),
            "{what}"
        );
        assert_eq!(labels.last().map(String::as_str), Some(LAST_ITEM), "{what}");

        let mut read = whole_texts(&harness);
        assert!(
            read.iter().any(|text| text == "はじめに"),
            "{what}: {read:?}"
        );
        assert!(!read.iter().any(|text| text == LAST_ITEM), "{what}: 前提");
        // 1 回に送る量は、いちばん長い段落と本文の高さの差より小さくする
        for _ in 0..40 {
            scroll_down(&mut harness, 60.0);
            read.extend(whole_texts(&harness));
        }
        let unread: Vec<&String> = labels.iter().filter(|text| !read.contains(text)).collect();
        assert!(unread.is_empty(), "{what}: 読めない文 {unread:?}");

        scroll_down(&mut harness, 1.0e7);
        let end = whole_texts(&harness);
        assert!(end.iter().any(|text| text == LAST_ITEM), "{what}: {end:?}");
    }
}

#[test]
fn h2_the_headings_are_16_px_and_the_texts_are_14_px() {
    let harness = usage_harness(INITIAL_SIZE, 1.0);
    let color = Color32::from_rgb(0xE6, 0xE8, 0xEE);
    assert_eq!(text_styles(&harness, "はじめに"), [(16.0, color)]);
    assert_eq!(text_styles(&harness, FIRST_PARAGRAPH), [(14.0, color)]);
}

#[test]
fn h2_each_item_has_a_bullet_in_a_16_px_column_and_the_text_beside_it() {
    let mut harness = usage_harness(INITIAL_SIZE, 1.0);
    let left = usage_rect(&harness).left() + BODY_LEFT;
    let labels = window_labels(&harness, TITLE);
    let bullets: Vec<egui::Rect> = labels
        .iter()
        .filter(|(text, _)| text == BULLET)
        .map(|(_, rect)| *rect)
        .collect();
    assert_eq!(bullets.len(), 8, "印: {labels:?}");
    for bullet in bullets {
        assert!((bullet.left() - left).abs() <= 0.5, "印の左端 {bullet:?}");
        let beside: Vec<&(String, egui::Rect)> = labels
            .iter()
            .filter(|(text, rect)| text != BULLET && (rect.top() - bullet.top()).abs() < 4.0)
            .collect();
        assert_eq!(beside.len(), 1, "印の横の文: {beside:?}");
        let (text, rect) = beside[0];
        assert!(
            (rect.left() - left - BULLET_WIDTH).abs() <= 0.5,
            "{text}: {rect:?}"
        );
    }
    // 箇条書きは、はじめの表示の下にある。 末尾まで送ると、最後の 3 項目の印が描かれる
    scroll_down(&mut harness, 1.0e7);
    let painted = painted_shapes(&harness)
        .iter()
        .filter(|shape| matches!(shape, Shape::Text(text) if text.galley.text() == BULLET))
        .count();
    assert!(painted >= 3, "印を描く: {painted}");
}

// ---- H3: 画面の名前 ----

#[test]
fn h3_the_quoted_names_are_the_expected_ones() {
    assert_eq!(
        quoted_names(),
        [
            "ガイド",
            "編集",
            "元に戻す",
            "読み込む…",
            "解析",
            "テンポと拍子…",
            "補正する",
            "補正を取り消す",
            "比較して聴く",
            "補正前",
            "左右で比較",
            "揺れ",
            "音符を解析値に戻す",
            "MIX 音源を書き出す…",
            "MUTE",
            "SOLO",
            "ファイル",
            "保存",
            "最近使ったプロジェクト",
            "設定",
            "オーディオ設定…",
            "音源が見つかりません",
            "詳細",
            "再リンク",
        ]
    );
}

impl Fixture {
    /// 役割が `role` で名前が `name` の部品があることを確かめて、名前を `found` に足す。
    #[track_caller]
    fn find_part(&self, role: Role, name: &'static str, found: &mut Vec<&'static str>) {
        assert!(
            self.query_part(role, name).is_some(),
            "「{name}」の部品がある"
        );
        found.push(name);
    }

    /// ガイドの中に、文か名前が `name` のものがあることを確かめて、名前を `found` に足す。
    #[track_caller]
    fn find_in_guide(&self, name: &'static str, found: &mut Vec<&'static str>) {
        let nodes = self.guide_nodes();
        assert!(
            nodes.iter().any(|(_, text, _, _)| text == name),
            "ガイドに「{name}」がある: {nodes:?}"
        );
        found.push(name);
    }
}

#[test]
fn h3_every_quoted_name_is_in_a_menu_or_on_the_screen() {
    let mut found = Vec::new();

    // ガイド、ツールバー、右ペインの見出し。 ガイドの全部が見える高さにする
    let mut fixture = Fixture::vocal_fixture("uw-h3");
    fixture.harness.set_size(vec2(1600.0, 1400.0));
    fixture.harness.run();
    for name in ["ガイド", "詳細"] {
        fixture.find_part(Role::Button, name, &mut found);
    }
    for name in ["読み込む…", "補正する", "補正を取り消す", "揺れ"] {
        fixture.find_in_guide(name, &mut found);
    }
    let toolbar = must(fixture.app().layout().toolbar, "toolbar");
    assert!(
        fixture
            .harness
            .query_all_by_label("比較して聴く")
            .any(|node| toolbar.contains(node.rect().center())),
        "ツールバーに「比較して聴く」がある"
    );
    found.push("比較して聴く");
    assert!(
        fixture
            .harness
            .query_all_by_role_and_label(Role::CheckBox, "左右で比較")
            .any(|node| toolbar.contains(node.rect().center())),
        "ツールバーに「左右で比較」がある"
    );
    found.push("左右で比較");
    let choices = fixture.combo_choices("比較対象");
    assert!(
        choices.iter().any(|choice| choice == "補正前"),
        "{choices:?}"
    );
    found.push("補正前");
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run_steps(3);

    // ④ の段階のボタン
    fixture.click_button("▸ ④ 書き出し");
    fixture.find_in_guide("MIX 音源を書き出す…", &mut found);

    // メニューバーとメニューの項目
    for (menu, items) in [
        ("編集", &["元に戻す", "音符を解析値に戻す"][..]),
        ("解析", &["テンポと拍子…"][..]),
        ("ファイル", &["保存", "最近使ったプロジェクト"][..]),
        ("設定", &["オーディオ設定…"][..]),
    ] {
        fixture.click_menu(menu);
        found.push(menu);
        for &item in items {
            assert!(
                fixture.menu_item(item).is_some(),
                "「{menu}」に「{item}」がある"
            );
            found.push(item);
        }
        fixture.click_menu(menu);
    }

    // 音源のファイルがないトラック
    let (mut fixture, _a, _project) = s14("uw-h3-missing", None);
    fixture.click_row(0);
    fixture.click_button("詳細");
    fixture.find_part(Role::Button, "再リンク", &mut found);
    let list = must(fixture.app().layout().track_list, "track_list");
    let list_texts = fixture.painted_texts_in(list);
    for name in ["MUTE", "SOLO"] {
        assert!(
            list_texts.iter().any(|text| text == name),
            "トラック一覧に「{name}」がある: {list_texts:?}"
        );
        found.push(name);
    }
    let texts = fixture.painted_texts();
    assert!(
        texts
            .iter()
            .any(|text| text.starts_with("音源が見つかりません")),
        "レーンの文: {texts:?}"
    );
    found.push("音源が見つかりません");

    let mut quoted = quoted_names();
    quoted.sort_unstable();
    found.sort_unstable();
    assert_eq!(found, quoted, "確かめた名前と、使い方の名前");
}

#[test]
fn h3_the_step_headings_are_the_titles_of_the_same_numbered_guide_steps() {
    // (使い方の見出し, ガイドの段階の見出し, 手順の番号, 手順の題)
    let steps: [(&str, Option<&str>, &str, &str); 5] = [
        (HEADINGS[1], None, "1", "カラオケ音源を読み込む"),
        (HEADINGS[2], None, "2", "歌ってみたボーカルを読み込む"),
        (HEADINGS[3], None, "3", "ボーカルを自動補正"),
        (HEADINGS[4], None, "4", "気になるところを手で直す"),
        (HEADINGS[5], Some("▸ ④ 書き出し"), "1", "MIX 音源を書き出す"),
    ];
    assert_eq!(
        heading_texts().get(1..6),
        Some(steps.map(|(heading, ..)| heading).as_slice())
    );

    let mut fixture = Fixture::new("uw-h3-steps");
    for (heading, stage, number, title) in steps {
        assert!(heading.contains(title), "{heading}: {title}");
        if let Some(stage) = stage {
            fixture.click_button(stage);
        }
        let row = must_part(fixture.guide_part(Role::Label, title)).0;
        let numbered = fixture.shapes().into_iter().any(|shape| {
            matches!(shape, Shape::Text(text)
                if text.galley.text() == number
                    && fixture.guide_area().contains(text.visual_bounding_rect().center())
                    && (text.visual_bounding_rect().center().y - row.center().y).abs() < 4.0)
        });
        assert!(numbered, "手順 {number} の題が「{title}」");
    }
}

#[test]
fn h3_the_unavailable_features_are_not_named() {
    assert_eq!(USAGE.len(), 36, "前提: 文がある");
    for text in USAGE.iter().map(block_text) {
        for word in ["②", "③", "もっと補正", "オリジナル"] {
            assert!(!text.contains(word), "{word}: {text}");
        }
    }
}

// ---- H1: 開き方と、開いたままの動き ----

impl Fixture {
    #[track_caller]
    fn choose_usage(&mut self) {
        self.click_menu("ヘルプ");
        self.press(TITLE);
    }

    fn help_window_count(&self, title: &str) -> usize {
        self.harness
            .query_all_by_role_and_label(Role::Window, title)
            .count()
    }
}

/// OS の機能を偽の実装にした、長さ `seconds` 秒のボーカルの場面。 音符 A・B と解析のフレームを持つ。
fn vocal_fixture_with_os(label: &str, seconds: usize) -> (Fixture, FakeOs) {
    let os = FakeOs::default();
    let features = os.clone();
    let fixture = Fixture::with_parts(
        label,
        |_, _| {},
        |_, _| {},
        move |app| app.with_os_features(Box::new(features)),
    );
    let mut fixture = fixture.into_vocal_scene(seconds);
    fixture.install_analysis(
        vec![note_a(), note_b()],
        Some(frames_with_loudness(|_| -30.0)),
    );
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    (fixture, os)
}

fn muted_notes(fixture: &Fixture) -> Vec<bool> {
    fixture.session().document().tracks()[0]
        .analysis
        .iter()
        .flat_map(|analysis| analysis.phrases.iter())
        .flat_map(|phrase| phrase.notes().iter())
        .map(|note| note.muted)
        .collect()
}

#[test]
fn h1_the_four_help_windows_open_at_once_and_playback_editing_and_undo_work() {
    const WINDOWS: [&str; 4] = [
        TITLE,
        "ショートカット一覧",
        "ライセンス表記",
        "バージョン情報",
    ];
    let (mut fixture, os) = vocal_fixture_with_os("uw-h1-edit", 10);
    for title in WINDOWS {
        fixture.click_menu("ヘルプ");
        fixture.press(title);
    }
    for title in WINDOWS {
        assert_eq!(fixture.help_window_count(title), 1, "{title}");
    }

    assert!(!fixture.session().is_playing());
    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    assert!(fixture.session().is_playing());
    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    fixture.settle();
    assert!(!fixture.session().is_playing());

    fixture.harness.key_press_modifiers(CTRL, Key::A);
    fixture.harness.run_steps(3);
    fixture.harness.key_press(Key::Delete);
    fixture.harness.run_steps(3);
    assert_eq!(muted_notes(&fixture), [true, true]);
    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run_steps(3);
    assert_eq!(muted_notes(&fixture), [false, false]);

    for title in WINDOWS {
        assert_eq!(fixture.help_window_count(title), 1, "{title}");
    }
    assert_eq!(os.links(), [] as [&str; 0]);
    assert_eq!(os.copied(), [] as [&str; 0]);
}

#[test]
fn h1_the_menu_opens_one_window_brings_it_to_the_front_and_it_stays_after_new_and_open() {
    let mut fixture = Fixture::new("uw-h1-front");
    fixture.load_a();
    let saved = fixture.save_as("uw");
    fixture.choose_usage();
    assert_eq!(fixture.help_window_count(TITLE), 1);
    let front = fixture.harness.ctx.top_layer_id();

    fixture.click_menu("ヘルプ");
    fixture.press("バージョン情報");
    assert_ne!(
        fixture.harness.ctx.top_layer_id(),
        front,
        "前提: 後ろになる"
    );
    fixture.choose_usage();
    assert_eq!(fixture.help_window_count(TITLE), 1);
    assert_eq!(fixture.harness.ctx.top_layer_id(), front, "前に出る");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.help_window_count(TITLE), 1);

    fixture.dialog.push_folder(Some(saved));
    fixture.file_item("開く…");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.help_window_count(TITLE), 1);
}

/// ホイールで動くもの。 タイムラインの拡大率、表示の開始時刻、レーンの縦の位置と、ボーカル編集の縦軸。
fn view_positions(fixture: &Fixture) -> (f64, Seconds, f64, crate::vocal_editor::PitchAxis) {
    let viewport = fixture.app().viewport();
    (
        viewport.pixels_per_second,
        viewport.start_sec,
        fixture.app().vertical_scroll(),
        fixture.app().vocal_editor().axis,
    )
}

#[test]
fn h1_the_wheel_over_the_window_does_not_move_the_timeline_or_the_vocal_editor() {
    let (mut fixture, _os) = vocal_fixture_with_os("uw-h1-wheel", 60);
    fixture.choose_usage();
    assert_eq!(fixture.help_window_count(TITLE), 1);
    let window = fixture
        .harness
        .get_by_role_and_label(Role::Window, TITLE)
        .rect();
    let over_timeline = window.intersect(must(fixture.app().layout().timeline, "timeline"));
    let over_editor = window.intersect(fixture.vocal_area());
    assert!(over_timeline.is_positive(), "前提: {over_timeline:?}");
    assert!(over_editor.is_positive(), "前提: {over_editor:?}");
    let points = [over_timeline.center(), over_editor.center()];
    // (向き (手前が正), 修飾キー)
    let wheels = [
        (-3.0, Modifiers::NONE),
        (3.0, Modifiers::NONE),
        (-3.0, CTRL),
        (3.0, SHIFT),
    ];

    let before = view_positions(&fixture);
    for point in points {
        fixture.hover(point);
        for (notches, modifiers) in wheels {
            fixture.lines(notches, modifiers);
            assert_eq!(
                view_positions(&fixture),
                before,
                "{point:?} {notches} {modifiers:?}"
            );
        }
    }

    // ウィンドウを閉じると、同じ位置のホイールは後ろに届く (上の確かめが空振りでないこと)
    fixture.click_button("Close window");
    assert_eq!(fixture.help_window_count(TITLE), 0);
    for point in points {
        fixture.hover(point);
        let before = view_positions(&fixture);
        fixture.lines(-3.0, CTRL);
        assert_ne!(view_positions(&fixture), before, "{point:?}");
    }
}
