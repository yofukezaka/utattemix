//! 全画面に共通の部品の大きさ、色、文字の大きさ (feature doc f189 の R1・R9・R10)。
//!
//! 期待値は design doc の `### 大きさと余白`、`### 部品の色と状態`、`### メニュー、一覧、ツールチップ`、
//! `### 文字の大きさ` の literal。 画面は 1280x720 (論理ピクセル) で、表示倍率は 100%・125%・150%。

use egui::accesskit::Role;
use egui::epaint::{RectShape, TextShape};
use egui::{CornerRadius, Rect, Stroke};

use super::fonts_layout::{SCALES, loaded_fixture, screen_fixture};
use super::*;
use crate::test_shapes::{corners_at, near, painted_shapes};
use crate::{menu_style, theme};

const PLAIN: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const PRESSED: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const SELECTED: Color32 = Color32::from_rgb(0x5A, 0x3B, 0x1F);
const PANEL: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
const BORDER: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const WHITE_FRAME: Stroke = Stroke {
    width: 1.0,
    color: Color32::WHITE,
};

// ---- 共通 ----

/// アプリと同じ書体と配色で、`show` だけを描く画面。
fn scene(
    pixels_per_point: f32,
    mut show: impl FnMut(&mut egui::Ui) + 'static,
) -> Harness<'static, ()> {
    let builder = with_app_fonts(
        Harness::builder()
            .with_size(vec2(600.0, 400.0))
            .with_pixels_per_point(pixels_per_point),
    );
    let mut harness = builder.build_ui(move |ui| show(ui));
    theme::apply(&harness.ctx);
    harness.run();
    harness
}

/// `role` の部品のうち、中心が `area` の中にあり、名前か値が `name` のものの矩形。 上から順で、1 つ以上あること。
#[track_caller]
fn rects_in<State>(harness: &Harness<'_, State>, area: Rect, role: Role, name: &str) -> Vec<Rect> {
    let mut found: Vec<Rect> = harness
        .query_all_by_role(role)
        .filter(|node| {
            let access = node.accesskit_node();
            // ドロップダウンは、名前が欄の名前で、値が選んでいる文言
            access.label().as_deref() == Some(name) || access.value().as_deref() == Some(name)
        })
        .map(|node| node.rect())
        .filter(|rect| area.contains(rect.center()))
        .collect();
    found.sort_by(|a, b| a.top().total_cmp(&b.top()));
    assert!(!found.is_empty(), "{area:?} の中の {role:?}「{name}」");
    found
}

/// 文が `text` で、中心が `area` の中にある、描いた文字。 1 つだけあること。
#[track_caller]
fn text_in(shapes: &[Shape], area: Rect, text: &str) -> TextShape {
    let found: Vec<&TextShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(shape)
                if shape.galley.text() == text
                    && area.contains(shape.pos + shape.galley.size() / 2.0) =>
            {
                Some(shape)
            }
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1, "{area:?} の中の「{text}」");
    found[0].clone()
}

/// 部品 `rect` が高さ 32 で角 18、中の文 `text` が左の余白 12 で縦の中央にあること。
#[track_caller]
fn assert_part(shapes: &[Shape], rect: Rect, text: &str, what: &str) {
    let what = format!("{what} の「{text}」");
    assert!(
        (rect.height() - 32.0).abs() <= 1.0 / 32.0,
        "{what}: 高さ {}",
        rect.height()
    );
    let corners: Vec<CornerRadius> = corners_at(shapes, rect)
        .into_iter()
        .filter(|(fill, _)| fill.a() > 0)
        .map(|(_, corner)| corner)
        .collect();
    assert_eq!(corners, [CornerRadius::same(18)], "{what}: 角");
    let painted = text_in(shapes, rect, text);
    let left = painted.pos.x - rect.left();
    assert!((left - 12.0).abs() <= 0.5, "{what}: 左の余白 {left}");
    let center = painted.pos.y + painted.galley.size().y / 2.0;
    assert!(
        (center - rect.center().y).abs() <= 1.0,
        "{what}: 縦の中央 {center} {rect:?}"
    );
}

/// `area` の中の `role` の部品 `name` のうちいちばん上のものを、`assert_part` で確かめる。
#[track_caller]
fn assert_named_part<State>(
    harness: &Harness<'_, State>,
    area: Rect,
    role: Role,
    name: &str,
    what: &str,
) {
    let rect = rects_in(harness, area, role, name)[0];
    assert_part(&painted_shapes(harness), rect, name, what);
}

/// 開いている別ウィンドウ `title` の矩形。
fn window_rect<State>(harness: &Harness<'_, State>, title: &str) -> Rect {
    harness.get_by_role_and_label(Role::Window, title).rect()
}

// ---- R1: ボタン、入力欄、ドロップダウン ----

#[test]
fn r1_the_parts_of_the_side_pane_are_32_high_with_12_px_margins_and_18_corners() {
    for pixels_per_point in SCALES {
        let what = |scene: &str| format!("表示倍率 {pixels_per_point} の{scene}");

        let fixture = screen_fixture("rs-guide", pixels_per_point);
        let side = must(fixture.app().layout().side_pane, "side_pane");
        for (role, name) in [
            (Role::Button, "読み込む…"),
            (Role::Button, "補正する"),
            (Role::ComboBox, "キーなし"),
        ] {
            assert_named_part(&fixture.harness, side, role, name, &what("ガイド"));
        }

        let mut fixture = loaded_fixture("rs-detail", pixels_per_point);
        fixture.click_row(0);
        fixture.show_detail();
        fixture.harness.remove_cursor();
        fixture.harness.run();
        let side = must(fixture.app().layout().side_pane, "side_pane");
        for (role, name) in [
            (Role::Button, "選択中の音符を補正"),
            (Role::ComboBox, "16分"),
        ] {
            assert_named_part(&fixture.harness, side, role, name, &what("「詳細」"));
        }
        // いちばん上の欄 (トラックの名前)
        let field = fixture
            .harness
            .query_all_by_role(Role::TextInput)
            .filter(|node| side.contains(node.rect().center()))
            .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .map(|node| (node.rect(), node.accesskit_node().value()));
        let (rect, value) = field.expect("「詳細」の欄");
        assert_part(
            &painted_shapes(&fixture.harness),
            rect,
            &value.unwrap_or_default(),
            &what("「詳細」の欄"),
        );
    }
}

#[test]
fn r1_the_parts_of_the_dialog_and_the_windows_are_32_high_with_12_px_margins_and_18_corners() {
    for pixels_per_point in SCALES {
        let what = |scene: &str| format!("表示倍率 {pixels_per_point} の{scene}");
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));

        let mut fixture = loaded_fixture("rs-dialog", pixels_per_point);
        fixture.file_item("新規プロジェクト");
        fixture.harness.remove_cursor();
        fixture.harness.run();
        for name in ["保存しない", "キャンセル"] {
            assert_named_part(
                &fixture.harness,
                screen,
                Role::Button,
                name,
                &what("確認のダイアログ"),
            );
        }

        let mut fixture = loaded_fixture("rs-export", pixels_per_point);
        fixture.open_export();
        fixture.harness.remove_cursor();
        fixture.harness.run();
        let window = window_rect(&fixture.harness, "MIX 音源を書き出す");
        assert_named_part(
            &fixture.harness,
            window,
            Role::Button,
            "閉じる",
            &what("書き出し"),
        );
        let combos: Vec<(Rect, String)> = fixture
            .harness
            .query_all_by_role(Role::ComboBox)
            .filter(|node| window.contains(node.rect().center()))
            .map(|node| {
                (
                    node.rect(),
                    node.accesskit_node().value().unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(combos.len(), 4, "{}: 選択 {combos:?}", what("書き出し"));
        let shapes = painted_shapes(&fixture.harness);
        for (rect, value) in combos {
            assert_part(&shapes, rect, &value, &what("書き出し"));
        }

        let mut fixture = loaded_fixture("rs-cache", pixels_per_point);
        fixture.click_label("設定");
        fixture.press("キャッシュ設定…");
        fixture.wait_jobs();
        fixture.harness.remove_cursor();
        fixture.harness.run();
        let window = window_rect(&fixture.harness, "キャッシュ設定");
        let field = fixture
            .harness
            .query_all_by_role(Role::TextInput)
            .find(|node| window.contains(node.rect().center()))
            .map(|node| (node.rect(), node.accesskit_node().value()));
        let (rect, value) = field.expect("「キャッシュ設定」の欄");
        assert_part(
            &painted_shapes(&fixture.harness),
            rect,
            &value.unwrap_or_default(),
            &what("「キャッシュ設定」の欄"),
        );
    }
}

/// 2 行に折り返したボタンは、高さが文字の 2 行と上下の余白 6 ずつになる (1 行の高さのボタンより、文字の 1 行分だけ高い)。
#[test]
fn r1_a_wrapped_button_is_taller_by_one_line_of_text() {
    for pixels_per_point in SCALES {
        let text = "あいうえおかきくけこさしすせそたちつてと";
        let harness = scene(pixels_per_point, move |ui| {
            ui.set_max_width(200.0);
            let _ = ui.button(text);
        });
        let rect = harness.get_by_role_and_label(Role::Button, text).rect();
        let painted = text_in(&painted_shapes(&harness), rect, text);
        assert_eq!(painted.galley.rows.len(), 2, "{pixels_per_point}: 2 行");
        let expected = painted.galley.size().y + 12.0;
        assert!(
            (rect.height() - expected).abs() <= 0.5,
            "表示倍率 {pixels_per_point}: 高さ {} は {expected} のはず",
            rect.height()
        );
    }
}

// ---- R9: 入力中の欄とフォーカス ----

/// `rect` に描いた、目に見える四角の (塗り, 枠)。
fn frames_at<State>(harness: &Harness<'_, State>, rect: Rect) -> Vec<(Color32, Stroke)> {
    painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if near(shape.rect, rect) => Some((shape.fill, shape.stroke)),
            _ => None,
        })
        .filter(|(fill, stroke)| fill.a() > 0 || (stroke.width > 0.0 && stroke.color.a() > 0))
        .map(|(fill, stroke)| {
            let stroke = if stroke.width > 0.0 && stroke.color.a() > 0 {
                stroke
            } else {
                Stroke::NONE
            };
            (fill, stroke)
        })
        .collect()
}

#[test]
fn r9_only_the_focused_field_has_the_orange_frame_on_the_same_background() {
    let mut harness = scene(1.0, |ui| {
        for (name, value) in [("first", "一"), ("second", "二")] {
            let label = ui.label(name).id;
            let mut value = value.to_string();
            ui.add(theme::text_field(&mut value)).labelled_by(label);
        }
    });
    let fields: Vec<Rect> = harness
        .query_all_by_role(Role::TextInput)
        .map(|node| node.rect())
        .collect();
    assert_eq!(fields.len(), 2);
    for rect in &fields {
        assert_eq!(
            frames_at(&harness, *rect),
            [(PLAIN, Stroke::NONE)],
            "フォーカスの前"
        );
    }
    harness.hover_at(fields[0].center());
    harness.drag_at(fields[0].center());
    harness.drop_at(fields[0].center());
    harness.run();
    harness.remove_cursor();
    harness.run();
    assert_eq!(
        frames_at(&harness, fields[0]),
        [(PLAIN, Stroke::new(1.0, ORANGE))],
        "入力中"
    );
    assert_eq!(
        frames_at(&harness, fields[1]),
        [(PLAIN, Stroke::NONE)],
        "入力中でない欄"
    );
}

#[test]
fn r9_a_focused_button_and_dropdown_show_a_white_frame() {
    let mut harness = scene(1.0, |ui| {
        let _ = ui.button("plain");
        let _ = ui.add(egui::Button::selectable(true, "selected"));
        menu_style::combo_box(egui::ComboBox::from_id_salt("combo").selected_text("list"))
            .show_ui(ui, |_| {})
            .response
            .accessible_name("combo");
    });
    for (role, name, rest, focused) in [
        (Role::Button, "plain", PLAIN, PRESSED),
        (Role::Button, "selected", SELECTED, SELECTED),
        (Role::ComboBox, "combo", PLAIN, PRESSED),
    ] {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0));
        let rect = rects_in(&harness, area, role, name)[0];
        assert_eq!(
            frames_at(&harness, rect),
            [(rest, Stroke::NONE)],
            "{name}: フォーカスの前"
        );
        let node = harness
            .query_all_by_role(role)
            .find(|node| node.rect() == rect);
        node.expect(name).focus();
        harness.run();
        assert_eq!(
            frames_at(&harness, rect),
            [(focused, WHITE_FRAME)],
            "{name}: フォーカス"
        );
        harness.key_press(egui::Key::Escape);
        harness.run();
    }
}

// ---- R10: 画面の文字の大きさ ----

/// 文が `text` で、中心が `area` の中にある、描いた文のすべての文字の大きさが `size` であること。 1 つ以上あること。
#[track_caller]
fn assert_size_in(shapes: &[Shape], area: Rect, text: &str, size: f32, what: &str) {
    let sizes: Vec<f32> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(shape)
                if shape.galley.text() == text
                    && area.contains(shape.pos + shape.galley.size() / 2.0) =>
            {
                Some(shape.galley.job.sections[0].format.font_id.size)
            }
            _ => None,
        })
        .collect();
    assert!(!sizes.is_empty(), "{what}: 「{text}」を描いている");
    assert!(
        sizes.iter().all(|actual| *actual == size),
        "{what}: 「{text}」の大きさ {sizes:?} は {size} px のはず"
    );
}

#[test]
fn r10_the_texts_on_the_screens_use_the_new_sizes() {
    let fixture = screen_fixture("rs-sizes", 1.0);
    let layout = fixture.app().layout();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
    let side = must(layout.side_pane, "side_pane");
    let zoom = must(layout.zoom_buttons, "zoom_buttons");
    let tabs = must(layout.side_pane_tabs, "side_pane_tabs");
    let shapes = painted_shapes(&fixture.harness);
    for symbol in ["−", "全体", "＋"] {
        assert_size_in(&shapes, zoom, symbol, 12.0, "拡大・縮小");
    }
    for number in ["1", "2", "3", "4"] {
        assert_size_in(&shapes, side, number, 12.0, "ガイドの番号");
    }
    for (area, text) in [
        (screen, "ファイル"),
        (tabs, "ガイド"),
        (side, "読み込む…"),
        (side, "カラオケ音源を読み込む"),
    ] {
        assert_size_in(&shapes, area, text, 14.0, "本文、ボタン、タブ、メニュー");
    }

    let mut fixture = loaded_fixture("rs-sizes-export", 1.0);
    fixture.open_export();
    let window = window_rect(&fixture.harness, "MIX 音源を書き出す");
    let shapes = painted_shapes(&fixture.harness);
    let description = shapes.iter().find_map(|shape| match shape {
        Shape::Text(text)
            if window.contains(text.pos) && text.galley.text().starts_with("とても小さな雑音") =>
        {
            Some(text.galley.job.sections[0].format.font_id.size)
        }
        _ => None,
    });
    assert_eq!(description, Some(12.0), "書き出しの説明");
}

// ---- ツールチップの枠 ----

#[test]
fn r1_the_tooltip_has_12_and_6_px_margins_14_corners_and_the_shadow() {
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let mut fixture = screen_fixture("rs-tooltip", pixels_per_point);
        let button = fixture
            .harness
            .get_by_role_and_label(Role::Button, "先頭へ")
            .rect();
        fixture.harness.hover_at(button.center());
        for _ in 0..30 {
            fixture.harness.step();
        }
        let shapes = painted_shapes(&fixture.harness);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let text = text_in(&shapes, screen, "先頭へ");
        let text = Rect::from_min_size(text.pos, text.galley.size());
        let frames: Vec<&RectShape> = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(shape)
                    if shape.fill == PANEL
                        && shape.stroke == Stroke::new(1.0, BORDER)
                        && shape.rect.contains_rect(text) =>
                {
                    Some(shape)
                }
                _ => None,
            })
            .collect();
        assert_eq!(frames.len(), 1, "{what}: 枠 {frames:?}");
        let frame = frames[0];
        assert_eq!(frame.corner_radius, CornerRadius::same(14), "{what}: 角");
        // 線の 1 px の内側に、横 12 px・縦 6 px の余白
        for (actual, expected, side) in [
            (text.left() - frame.rect.left(), 13.0, "左"),
            (frame.rect.right() - text.right(), 13.0, "右"),
            (text.top() - frame.rect.top(), 7.0, "上"),
            (frame.rect.bottom() - text.bottom(), 7.0, "下"),
        ] {
            assert!(
                (actual - expected).abs() <= 1.0,
                "{what}: {side}の余白 {actual} は {expected} のはず"
            );
        }
        let below = frame.rect.translate(vec2(0.0, 8.0));
        let shadows: Vec<(f32, Color32)> = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(shape) if shape.blur_width > 0.0 && near(shape.rect, below) => {
                    Some((shape.blur_width, shape.fill))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            shadows,
            [(16.0, Color32::from_black_alpha(90))],
            "{what}: 影"
        );
    }
}
