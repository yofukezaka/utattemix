//! 部品の形と文字の大きさを Rhea に合わせる変更で、変えない寸法と色 (feature doc f189 の R3・R8・R11)。
//!
//! 期待値は変更の前の画面で測った literal。 画面は 1280x720 (論理ピクセル) で、表示倍率は 100%・125%・150%。

use egui::Rect;
use egui::accesskit::Role;
use egui::epaint::{RectShape, TextShape};

use super::fonts_layout::{SCALES, loaded_fixture, screen_fixture};
use super::project::make_project;
use super::vocal_editor::{note_a, note_b, note_fill};
use super::*;

/// 同じ寸法とみなす誤差 (px)。 egui は部品の位置と大きさを 1/32 px の刻みに丸める。
const ROUNDING: f32 = 1.0 / 32.0;

#[track_caller]
fn assert_px(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= ROUNDING,
        "{what}: {actual} は {expected} のはず"
    );
}

/// 画面に見えている文のうち、中心が `area` の中にあるもの。
fn texts_in(fixture: &Fixture, area: Rect) -> Vec<TextShape> {
    fixture
        .clipped_shapes()
        .into_iter()
        .filter_map(|(clip, shape)| match shape {
            Shape::Text(text) => {
                let rect = text.visual_bounding_rect();
                (area.contains(rect.center()) && clip.intersects(rect)).then_some(text)
            }
            _ => None,
        })
        .collect()
}

fn font_size(text: &TextShape) -> f32 {
    text.galley.job.sections[0].format.font_id.size
}

/// 矩形が `rect` の四角の図形。
fn shapes_at(fixture: &Fixture, rect: Rect) -> Vec<RectShape> {
    fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| {
            (shape.rect.min - rect.min).length() <= ROUNDING
                && (shape.rect.max - rect.max).length() <= ROUNDING
        })
        .collect()
}

/// `rect` に描いた四角の塗り。
fn exact_fills_at(fixture: &Fixture, rect: Rect) -> Vec<Color32> {
    shapes_at(fixture, rect)
        .iter()
        .map(|shape| shape.fill)
        .collect()
}

// ---- R3: 32 px にしない部品 ----

/// ジョブを 2 件止めた画面。 ステータス表示にジョブの行が 2 つ出る。
fn two_jobs_fixture(pixels_per_point: f32) -> Fixture {
    let (hook, stops) = stopping_hook();
    let mut fixture = Fixture::launch_built(
        "rhea-jobs",
        with_app_fonts(Harness::builder().with_pixels_per_point(pixels_per_point)),
        vec2(1280.0, 720.0),
        |config, _| {
            config.decoder = Arc::new(HalfwayDecoder);
            config.observer_hook = Some(hook);
        },
        |_, _| {},
        |app| app,
        None,
    );
    fixture.stops = stops;
    let path = fixture.tmp.write("a.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.stop(0).wait_arrived();
    fixture.harness.run();
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.harness.run();
    fixture
}

#[test]
fn r3_the_cancel_button_and_its_row_keep_their_heights() {
    check_cancel_rows(|_| {});
}

#[test]
fn r3_the_cancel_button_and_its_row_keep_their_heights_under_the_next_common_style() {
    check_cancel_rows(apply_rhea_sizes);
}

/// `restyle` で全体の Style を替えた画面の、「キャンセル」とジョブの行の高さ。
fn check_cancel_rows(restyle: fn(&egui::Context)) {
    // (表示倍率, 「キャンセル」の高さ, 上下のジョブの行の「キャンセル」の上端の間隔)
    // 値は文字の行の高さで決まり、先頭の書体 (Segoe UI) がある環境で測ったもの
    let expected = [
        (1.0, 21.0, 25.0),
        (1.25, 21.59375, 25.59375),
        (1.5, 21.34375, 25.34375),
    ];
    for (pixels_per_point, height, pitch) in expected {
        let mut fixture = two_jobs_fixture(pixels_per_point);
        restyle(&fixture.harness.ctx);
        fixture.harness.run();
        let status = must(fixture.app().layout().status, "status");
        let buttons: Vec<Rect> = fixture
            .harness
            .query_all_by_role_and_label(Role::Button, "キャンセル")
            .map(|node| node.rect())
            .collect();
        assert_eq!(buttons.len(), 2, "表示倍率 {pixels_per_point}: {buttons:?}");
        let what = |name: &str| format!("表示倍率 {pixels_per_point} の{name}");
        for button in &buttons {
            assert_px(button.height(), height, &what("「キャンセル」の高さ"));
        }
        // 行の高さは、行の間隔と、いちばん下の行の下の余白で確かめる
        assert_px(
            buttons[1].top() - buttons[0].top(),
            pitch,
            &what("ジョブの行の間隔"),
        );
        assert_px(
            status.bottom() - buttons[1].bottom(),
            2.0,
            &what("最後のジョブの行の下の余白"),
        );
    }
}

#[test]
fn r3_the_zoom_buttons_keep_their_height() {
    for pixels_per_point in SCALES {
        let fixture = screen_fixture("rhea-zoom", pixels_per_point);
        for name in ["縮小", "全体を表示", "拡大"] {
            let button = fixture
                .harness
                .get_by_role_and_label(Role::Button, name)
                .rect();
            assert_px(
                button.height(),
                16.0,
                &format!("表示倍率 {pixels_per_point} の「{name}」の高さ"),
            );
        }
    }
}

/// タブの見出し `label` の、高さ、左右の余白、角、背景、枠線が直す前と同じことを確かめ、見出しの矩形を返す。
#[track_caller]
fn assert_tab_heading(
    fixture: &Fixture,
    label: &str,
    height: f32,
    fill: Color32,
    stroke: egui::Stroke,
    what: &str,
) -> Rect {
    let what = format!("{what} の見出し「{label}」");
    let button = fixture
        .harness
        .get_by_role_and_label(Role::Button, label)
        .rect();
    assert_px(button.height(), height, &format!("{what} の高さ"));
    let texts: Vec<TextShape> = texts_in(fixture, button)
        .into_iter()
        .filter(|text| text.galley.text() == label)
        .collect();
    assert_eq!(texts.len(), 1, "{what} の文");
    // 文字の大きさは変わるので、幅ではなく文字の幅との差を確かめる
    assert_px(
        texts[0].pos.x - button.left(),
        8.0,
        &format!("{what} の左の余白"),
    );
    assert_px(
        button.width() - texts[0].galley.size().x,
        16.0,
        &format!("{what} の左右の余白の和"),
    );
    let center = texts[0].pos.y + texts[0].galley.size().y / 2.0;
    assert!(
        (center - button.center().y).abs() <= 1.0,
        "{what} の文の縦の中央: {center} {button:?}"
    );
    let frames: Vec<_> = shapes_at(fixture, button)
        .iter()
        .map(|shape| (shape.fill, shape.stroke, shape.corner_radius))
        .collect();
    assert_eq!(
        frames,
        [(fill, stroke, egui::CornerRadius::same(6))],
        "{what} の背景、枠線、角"
    );
    button
}

#[test]
fn r3_the_tabs_and_the_underline_are_unchanged() {
    check_tabs(|_| {});
}

#[test]
fn r3_the_tabs_and_the_underline_are_unchanged_under_the_next_common_style() {
    check_tabs(apply_rhea_sizes);
}

/// `restyle` で全体の Style を替えた画面の、タブの見出しと下線。
fn check_tabs(restyle: fn(&egui::Context)) {
    let selected_fill = Color32::from_rgb(0x5A, 0x3B, 0x1F);
    let hovered_fill = Color32::from_rgb(0x32, 0x37, 0x44);
    let hovered_stroke = egui::Stroke::new(1.0, Color32::from_rgb(0x45, 0x4B, 0x5A));
    let underline = Color32::from_rgb(0xFF, 0x9F, 0x45);
    for pixels_per_point in SCALES {
        let mut fixture = screen_fixture("rhea-tabs", pixels_per_point);
        restyle(&fixture.harness.ctx);
        fixture.harness.run();
        let layout = fixture.app().layout();
        let rows = [
            (
                must(layout.lower_tabs, "lower_tabs"),
                ["ボーカル編集", "ミキサー"],
                22.0,
            ),
            (
                must(layout.side_pane_tabs, "side_pane_tabs"),
                ["ガイド", "詳細"],
                28.0,
            ),
        ];
        for (row, labels, height) in rows {
            // 最初に選んでいる左の見出し、続けて右の見出しを選ぶ
            for (selected, other) in [(labels[0], labels[1]), (labels[1], labels[0])] {
                let what = format!("表示倍率 {pixels_per_point}、「{selected}」を選んだ状態");
                fixture.click_button(selected);
                fixture.harness.remove_cursor();
                fixture.harness.run();
                let button = assert_tab_heading(
                    &fixture,
                    selected,
                    height,
                    selected_fill,
                    egui::Stroke::NONE,
                    &what,
                );
                assert_tab_heading(
                    &fixture,
                    other,
                    height,
                    Color32::TRANSPARENT,
                    egui::Stroke::NONE,
                    &what,
                );

                // 下線は、太さ 2 px、橙、行の下端で、長さは見出しの幅
                let lines: Vec<Rect> = fixture
                    .rect_shapes()
                    .into_iter()
                    .filter(|shape| shape.fill == underline && row.contains(shape.rect.center()))
                    .map(|shape| shape.rect)
                    .collect();
                assert_eq!(lines.len(), 1, "{what}: 下線 {lines:?}");
                assert_px(lines[0].height(), 2.0, &format!("{what}: 下線の太さ"));
                assert_px(
                    lines[0].bottom(),
                    row.bottom(),
                    &format!("{what}: 下線の下端"),
                );
                assert_px(
                    lines[0].left(),
                    button.left(),
                    &format!("{what}: 下線の左端"),
                );
                assert_px(
                    lines[0].right(),
                    button.right(),
                    &format!("{what}: 下線の右端"),
                );

                let other_center = fixture
                    .harness
                    .get_by_role_and_label(Role::Button, other)
                    .rect()
                    .center();
                fixture.hover(other_center);
                assert_tab_heading(
                    &fixture,
                    other,
                    height,
                    hovered_fill,
                    hovered_stroke,
                    &format!("{what} でポインターを重ねた"),
                );
            }
        }
    }
}

// ---- R3: 段階の見出しと、文字だけの行 ----

/// 役割が `role` で、名前か値が `matches` を満たす部品の矩形。 1 つだけあること。 `name` は失敗の文に使う。
#[track_caller]
fn part_rect(fixture: &Fixture, role: Role, name: &str, matches: impl Fn(&str) -> bool) -> Rect {
    let found: Vec<Rect> = fixture
        .harness
        .query_all_by_role(role)
        .filter(|node| {
            let access = node.accesskit_node();
            access
                .label()
                .or_else(|| access.value())
                .is_some_and(|text| matches(&text))
        })
        .map(|node| node.rect())
        .collect();
    assert_eq!(found.len(), 1, "{role:?}「{name}」");
    found[0]
}

#[test]
fn r3_the_guide_stage_headings_and_the_step_title_keep_their_places() {
    for pixels_per_point in SCALES {
        for (style, restyle) in COMMON_STYLES {
            let what = format!("表示倍率 {pixels_per_point}、{style}");
            let mut fixture = screen_fixture("rhea-headings", pixels_per_point);
            restyle(&fixture.harness.ctx);
            fixture.harness.run();
            let headings: Vec<Rect> = ["① 基本補正", "② もっと補正", "③ MIX", "④ 書き出し"]
                .into_iter()
                .map(|heading| {
                    let mark = if heading.starts_with('①') {
                        "▾"
                    } else {
                        "▸"
                    };
                    let start = format!("{mark} {heading}");
                    part_rect(&fixture, Role::Button, &start, |text| {
                        text.starts_with(&start)
                    })
                })
                .collect();
            for heading in &headings {
                assert_px(heading.height(), 32.0, &format!("{what}: 見出し"));
            }
            // 手順の題の行は 28 px で、題はその中央。 見出しの下端のすぐ下が行で、行の半分の 14 px が中央
            // 同じ文言がレーンにもあるので、見出しより右にあるものを選ぶ
            let titles: Vec<Rect> = fixture
                .harness
                .query_all_by_role(Role::Label)
                .filter(|node| {
                    node.accesskit_node().value().as_deref() == Some("カラオケ音源を読み込む")
                })
                .map(|node| node.rect())
                .filter(|rect| rect.left() >= headings[0].left())
                .collect();
            assert_eq!(titles.len(), 1, "{what}: 手順の題");
            let title = titles[0];
            let offset = title.center().y - headings[0].bottom();
            assert!((offset - 14.0).abs() <= 0.5, "{what}: 手順の題 {offset}");
        }
    }
}

/// 役割が `role` で、名前か値が `name` の部品の矩形。
#[track_caller]
fn role_rect(fixture: &Fixture, role: Role, name: &str) -> Rect {
    part_rect(fixture, role, name, |text| text == name)
}

/// 「詳細」の、欄もボタンもない行 (パン、ミュート・ソロ・表示、揺れ、ふらつき) は、行の高さが 24 px のまま。
/// 上下の部品との間で確かめるので、文字の大きさには左右されない。
#[test]
fn r3_the_slider_and_checkbox_rows_of_the_inspector_keep_their_heights() {
    for pixels_per_point in SCALES {
        for (style, restyle) in COMMON_STYLES {
            let what = |name: &str| format!("表示倍率 {pixels_per_point}、{style} の{name}");
            let mut fixture = loaded_fixture("rhea-rows", pixels_per_point);
            fixture.click_row(0);
            fixture.show_detail();
            restyle(&fixture.harness.ctx);
            fixture.harness.run();

            // 「詳細」の部品の間は 6 px。 パン: 文字 → 6 px → スライダーの行 (24 px) → 6 px → 次の文字
            let pan = role_rect(&fixture, Role::Label, "パン");
            let next = role_rect(&fixture, Role::Label, "フェードイン");
            assert_px(next.top() - pan.bottom(), 36.0, &what("パンの行"));

            // ミュート: 欄の行の下端 → 6 px → 高さ 24 px のチェックの行
            let field = role_rect(&fixture, Role::TextInput, "フェードアウト");
            let mute = role_rect(&fixture, Role::CheckBox, "ミュート");
            assert_px(mute.height(), 24.0, &what("チェックの高さ"));
            assert_px(
                mute.top() - field.bottom(),
                6.0,
                &what("ミュートの行の位置"),
            );

            // 揺れとふらつき: スライダーの行の間は、欄の部品の間の 6 px
            let modulation = role_rect(&fixture, Role::Slider, "揺れ");
            let drift = role_rect(&fixture, Role::Slider, "ふらつき");
            assert_px(modulation.height(), 24.0, &what("揺れの高さ"));
            assert_px(drift.top() - modulation.bottom(), 6.0, &what("揺れの行"));
        }
    }
}

/// トラック一覧の参照切れの行は、名前と役割の間が変わらない。
#[test]
fn r3_the_missing_track_row_keeps_its_height() {
    for pixels_per_point in SCALES {
        for (style, restyle) in COMMON_STYLES {
            let mut fixture = screen_fixture("rhea-missing", pixels_per_point);
            let source = fixture.write_a();
            let project = make_project(fixture.tmp.path(), "missing", &[&source], &[]);
            std::fs::remove_file(&source).unwrap();
            fixture.open_dir(&project);
            restyle(&fixture.harness.ctx);
            fixture.harness.run();

            let name = role_rect(&fixture, Role::Label, "参照切れ");
            let role = role_rect(&fixture, Role::Label, "歌ってみたボーカル");
            // 名前の行 (20 px) の中央に文があり、部品の間 4 px の下が役割の行
            let offset = role.top() - name.center().y;
            assert!(
                (offset - 14.0).abs() <= 0.5,
                "表示倍率 {pixels_per_point}、{style}: {offset}"
            );
        }
    }
}

// ---- R8: 確認のダイアログの後ろ ----

#[test]
fn r8_the_backdrop_keeps_its_darkness() {
    for pixels_per_point in SCALES {
        let mut fixture = loaded_fixture("rhea-backdrop", pixels_per_point);
        fixture.file_item("新規プロジェクト");
        assert!(
            fixture
                .painted_texts()
                .iter()
                .any(|text| text == "変更を保存しますか?"),
            "確認のダイアログが出ている"
        );
        // 画面の全体を覆う半透明の塗り
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let veils: Vec<Color32> = fixture
            .rect_shapes()
            .into_iter()
            .filter(|shape| shape.rect.contains_rect(screen))
            .map(|shape| shape.fill)
            .filter(|fill| fill.a() > 0 && fill.a() < 255)
            .collect();
        assert_eq!(
            veils,
            [Color32::from_black_alpha(100)],
            "表示倍率 {pixels_per_point}: ダイアログの後ろ"
        );
    }
}

// ---- R11: タイムラインとボーカル編集の中 ----

/// 長さ 20 秒の 2 つのトラックを読み込み、先頭のトラックに音符を持たせて選んだ画面。
fn analyzed_fixture(label: &str, pixels_per_point: f32) -> Fixture {
    let mut fixture = loaded_fixture(label, pixels_per_point);
    fixture.click_row(0);
    fixture.install_analysis(vec![note_a(), note_b()], None);
    fixture
}

#[test]
fn r11_the_hover_text_and_the_lane_are_unchanged() {
    let lane = Color32::from_rgb(0x11, 0x13, 0x18);
    let alternate_lane = Color32::from_rgb(0x15, 0x17, 0x1D);
    for pixels_per_point in SCALES {
        let mut fixture = analyzed_fixture("rhea-hover", pixels_per_point);
        let what = format!("表示倍率 {pixels_per_point}");

        // タイムラインのレーンの背景と、1 つおきのレーンの背景
        let lanes = must(fixture.app().layout().lanes, "lanes");
        assert_eq!(
            exact_fills_at(&fixture, lanes),
            [lane],
            "{what}: レーンの背景"
        );
        assert!(
            fixture
                .rect_shapes()
                .iter()
                .any(|shape| shape.fill == alternate_lane && lanes.contains_rect(shape.rect)),
            "{what}: 1 つおきのレーンの背景"
        );
        // ボーカル編集の右の領域 (音符の領域と、声の大きさの欄) の背景
        let area = fixture.vocal_area();
        let lower = must(fixture.app().layout().lower, "lower");
        let region = area.with_max_y(lower.bottom());
        assert_eq!(
            exact_fills_at(&fixture, region),
            [lane],
            "{what}: ボーカル編集の背景"
        );

        let note = fixture
            .rect_shapes()
            .into_iter()
            .find(|shape| shape.fill == note_fill());
        assert!(note.is_some(), "{what}: 音符を描いている");
        fixture.hover(note.map_or(Pos2::ZERO, |shape| shape.rect.center()));
        let texts: Vec<TextShape> = texts_in(&fixture, fixture.harness.ctx.content_rect())
            .into_iter()
            .filter(|text| text.galley.text().starts_with("元の高さ"))
            .collect();
        assert_eq!(texts.len(), 1, "{what}: ホバーの文");
        let text = &texts[0];
        assert_eq!(font_size(text), 13.0, "{what}: ホバーの文字の大きさ");
        assert_eq!(
            text.galley.job.sections[0].format.color,
            Color32::from_rgb(0xE6, 0xE8, 0xEE),
            "{what}: ホバーの文字の色"
        );
        // 背景は、文の周りに横 6 px・縦 4 px の余白
        let background = Rect::from_min_size(
            text.pos - vec2(6.0, 4.0),
            text.galley.size() + vec2(12.0, 8.0),
        );
        let frames: Vec<_> = shapes_at(&fixture, background)
            .iter()
            .map(|shape| (shape.fill, shape.stroke, shape.corner_radius))
            .collect();
        assert_eq!(
            frames,
            [(
                Color32::from_rgb(0x1C, 0x1F, 0x26),
                egui::Stroke::new(1.0, Color32::from_rgb(0x2A, 0x2F, 0x3A)),
                egui::CornerRadius::same(4),
            )],
            "{what}: ホバーの文の背景、枠線、角"
        );
    }
}

/// `area` の中の文がすべて `size` px で、`present` の文を含むことを確かめる。
#[track_caller]
fn assert_text_sizes(fixture: &Fixture, area: Rect, size: f32, present: &[&str], what: &str) {
    let texts: Vec<(String, f32)> = texts_in(fixture, area)
        .iter()
        .map(|text| (text.galley.text().to_string(), font_size(text)))
        .collect();
    for wanted in present {
        assert!(
            texts.iter().any(|(text, _)| text == wanted),
            "{what}: 「{wanted}」を描いている {texts:?}"
        );
    }
    let changed: Vec<_> = texts.iter().filter(|(_, actual)| *actual != size).collect();
    assert!(changed.is_empty(), "{what}: {size} px でない文 {changed:?}");
}

#[test]
fn r11_the_texts_in_the_timeline_and_the_editor_keep_their_sizes() {
    for pixels_per_point in SCALES {
        let mut fixture = analyzed_fixture("rhea-sizes", pixels_per_point);
        fixture.set_tempo_120();
        let layout = fixture.app().layout();
        let ruler = must(layout.ruler, "ruler");
        let keys = must(layout.vocal_editor_keys, "vocal_editor_keys");
        let graph_keys = must(layout.loudness_graph_keys, "loudness_graph_keys");
        let what = |name: &str| format!("表示倍率 {pixels_per_point} の{name}");
        // 時刻の目盛りと小節番号
        assert_text_sizes(&fixture, ruler, 11.0, &["0:00", "1"], &what("時間ルーラー"));
        assert_text_sizes(&fixture, keys, 10.0, &["C4"], &what("鍵盤"));
        assert_text_sizes(
            &fixture,
            graph_keys,
            10.0,
            &["音量"],
            &what("声の大きさの欄の左の列"),
        );
    }
}
