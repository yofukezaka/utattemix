//! メニューと一覧の枠と項目 (feature doc f189 の R7・R9)。
//!
//! 期待値は design doc の `### メニュー、一覧、ツールチップ` と `### 部品の色と状態` の literal。

use egui::accesskit::{Role, Toggled};
use egui::epaint::{CircleShape, RectShape, TextShape};
use egui::{ComboBox, CornerRadius, Rect, Stroke};
use vox_core::{MusicalKey, SongKey};

use super::fonts_layout::loaded_fixture;
use super::vocal_editor::{note_a, note_b, note_fill};
use super::*;
use crate::menu_items::SubmenuEntry;
use crate::test_shapes::{near, painted_shapes};
use crate::{menu_items, menu_style, theme, toolbar};

const HOVERED: Color32 = Color32::from_rgb(0x32, 0x37, 0x44);
const PRESSED: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const SELECTED: Color32 = Color32::from_rgb(0x5A, 0x3B, 0x1F);
const BORDER: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const PANEL: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
const WEAK: Color32 = Color32::from_rgb(0x9A, 0xA1, 0xB2);
const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const ON_ORANGE: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
/// `ORANGE` を不透明度 0.5 にした色。
const ORANGE_DISABLED: Color32 = Color32::from_rgba_premultiplied(128, 80, 35, 128);

// ---- 共通 ----

/// アプリと同じ書体と配色で、`show` だけを描く画面。
fn scene<State>(
    mut show: impl FnMut(&mut egui::Ui, &mut State) + 'static,
    state: State,
) -> Harness<'static, State> {
    let builder = with_app_fonts(Harness::builder().with_size(vec2(600.0, 600.0)));
    let mut harness = builder.build_ui_state(move |ui, state: &mut State| show(ui, state), state);
    theme::apply(&harness.ctx);
    harness.run();
    harness
}

fn visible(fill: Color32, stroke: Stroke) -> bool {
    fill.a() > 0 || (stroke.width > 0.0 && stroke.color.a() > 0)
}

/// メニューと一覧の枠 (背景 `PANEL` と 1 px の `BORDER` の線) のうち、`rect` を含む最も小さいもの。
#[track_caller]
fn frame_of(shapes: &[Shape], rect: Rect) -> RectShape {
    let frame = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape)
                if shape.fill == PANEL
                    && shape.stroke == Stroke::new(1.0, BORDER)
                    && shape.rect.contains_rect(rect) =>
            {
                Some(shape.clone())
            }
            _ => None,
        })
        .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()));
    assert!(frame.is_some(), "{rect:?} を含む枠がある");
    frame.unwrap_or_else(|| RectShape::filled(Rect::NOTHING, 0, Color32::TRANSPARENT))
}

/// 枠の角が 18 で、下に 8 px ずれて 16 px ぼけた、不透明度 90/255 の黒い影があること。
#[track_caller]
fn assert_frame_look(shapes: &[Shape], frame: &RectShape, what: &str) {
    assert_eq!(frame.corner_radius, CornerRadius::same(18), "{what}: 角");
    let below = frame.rect.translate(vec2(0.0, 8.0));
    let shadows: Vec<(f32, Color32, CornerRadius)> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if shape.blur_width > 0.0 && near(shape.rect, below) => {
                Some((shape.blur_width, shape.fill, shape.corner_radius))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        shadows,
        [(16.0, Color32::from_black_alpha(90), CornerRadius::same(18))],
        "{what}: 影"
    );
}

/// メニューか一覧の項目 1 つ。
#[derive(Debug, Clone)]
struct Row {
    label: String,
    rect: Rect,
}

/// `inside` の中にある、メニューか一覧の項目 (上から)。
fn rows_in<State>(harness: &Harness<'_, State>, inside: Rect) -> Vec<Row> {
    rows_under(harness, &[Role::Menu, Role::ListBox], inside)
}

/// 役割が `parents` のどれかのノードの中の項目のうち、`inside` の中にあるもの (上から)。
fn rows_under<State>(harness: &Harness<'_, State>, parents: &[Role], inside: Rect) -> Vec<Row> {
    let mut rows: Vec<Row> = harness
        .root()
        .children_recursive()
        .filter(|node| {
            let access = node.accesskit_node();
            matches!(
                access.role(),
                Role::Button | Role::CheckBox | Role::RadioButton
            ) && access.bounding_box().is_some()
                && std::iter::successors(access.parent(), |parent| parent.parent())
                    .any(|ancestor| parents.contains(&ancestor.role()))
                && inside.contains_rect(node.rect())
        })
        .map(|node| Row {
            label: node.accesskit_node().label().unwrap_or_default(),
            rect: node.rect(),
        })
        .collect();
    rows.sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
    rows
}

#[track_caller]
fn row_of<State>(harness: &Harness<'_, State>, label: &str) -> Rect {
    let rows = rows_in(harness, harness.ctx.content_rect().expand(1000.0));
    let row = rows.iter().find(|row| row.label == label);
    assert!(row.is_some(), "「{label}」の項目がある: {rows:?}");
    row.map_or(Rect::NOTHING, |row| row.rect)
}

/// `label` の項目を含む枠の中の項目が、`labels` の順に隙間なく並び、高さが 28 で、枠の内側の 4 px の余白の中にあること。
/// `separators_after` の項目の下には、上下 4 px の余白の 1 px の区切り線が、枠の内側の端から端まで引かれること。
#[track_caller]
fn assert_popup<State>(
    harness: &Harness<'_, State>,
    labels: &[&str],
    separators_after: &[&str],
    what: &str,
) {
    let shapes = painted_shapes(harness);
    let frame = frame_of(&shapes, row_of(harness, labels[0]));
    assert_frame_look(&shapes, &frame, what);
    let rows = rows_in(harness, frame.rect);
    assert_eq!(
        rows.iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        labels,
        "{what}: 項目"
    );
    let inner = frame.rect.shrink(1.0 + 4.0);
    for row in &rows {
        let label = &row.label;
        assert_eq!(row.rect.height(), 28.0, "{what}: 「{label}」の高さ");
        assert_eq!(row.rect.left(), inner.left(), "{what}: 「{label}」の左端");
        assert_eq!(row.rect.right(), inner.right(), "{what}: 「{label}」の右端");
    }
    assert_eq!(rows[0].rect.top(), inner.top(), "{what}: 上の余白");
    assert_eq!(
        rows[rows.len() - 1].rect.bottom(),
        inner.bottom(),
        "{what}: 下の余白"
    );
    let mut lines_expected = Vec::new();
    for pair in rows.windows(2) {
        let separated = separators_after.contains(&pair[0].label.as_str());
        assert_eq!(
            pair[1].rect.top() - pair[0].rect.bottom(),
            if separated { 9.0 } else { 0.0 },
            "{what}: 「{}」と「{}」の間",
            pair[0].label,
            pair[1].label
        );
        if separated {
            lines_expected.push((
                frame.rect.left() + 1.0,
                frame.rect.right() - 1.0,
                pair[0].rect.bottom() + 4.5,
                Stroke::new(1.0, BORDER),
            ));
        }
    }
    let lines: Vec<(f32, f32, f32, Stroke)> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::LineSegment { points, stroke }
                if points[0].y == points[1].y
                    && frame.rect.y_range().contains(points[0].y)
                    && (points[0].x - frame.rect.left()).abs() <= 6.0
                    && (points[1].x - frame.rect.right()).abs() <= 6.0 =>
            {
                Some((points[0].x, points[1].x, points[0].y, *stroke))
            }
            _ => None,
        })
        .collect();
    assert_eq!(lines, lines_expected, "{what}: 区切り線");
}

/// 文が `text` で、中心が `area` の中にある、描いた文。
#[track_caller]
fn text_in<State>(harness: &Harness<'_, State>, area: Rect, text: &str) -> TextShape {
    let found: Vec<TextShape> = painted_shapes(harness)
        .into_iter()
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

/// 項目 `label` の文の左端が、項目の左端から `left` の位置で、縦の中央にあること。
#[track_caller]
fn assert_text_at<State>(harness: &Harness<'_, State>, label: &str, left: f32) {
    let row = row_of(harness, label);
    let text = text_in(harness, row, label);
    assert_eq!(text.pos.x - row.left(), left, "「{label}」の左の余白");
    let center = text.pos.y + text.galley.size().y / 2.0;
    assert!(
        (center - row.center().y).abs() <= 1.0,
        "「{label}」の文の中心 {center}、項目の中心 {}",
        row.center().y
    );
}

/// `rect` に描いた、目に見える四角の (塗り, 線, 角)。
fn frames_at<State>(
    harness: &Harness<'_, State>,
    rect: Rect,
) -> Vec<(Color32, Stroke, CornerRadius)> {
    painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if near(shape.rect, rect) => {
                Some((shape.fill, shape.stroke, shape.corner_radius))
            }
            _ => None,
        })
        .filter(|(fill, stroke, _)| visible(*fill, *stroke))
        .collect()
}

/// `rect` の背景が `fill` で線がなく、角が `radius` であること。 `fill` が `None` なら、何も塗らないこと。
#[track_caller]
fn assert_background<State>(
    harness: &Harness<'_, State>,
    rect: Rect,
    fill: Option<Color32>,
    radius: u8,
    what: &str,
) {
    let expected: Vec<_> = fill
        .into_iter()
        .map(|fill| (fill, Stroke::NONE, CornerRadius::same(radius)))
        .collect();
    assert_eq!(frames_at(harness, rect), expected, "{what}: 背景");
}

/// `center` を中心にした、目に見える円の (半径, 塗り, 線)。
fn circles_at<State>(harness: &Harness<'_, State>, center: Pos2) -> Vec<(f32, Color32, Stroke)> {
    painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Circle(CircleShape {
                center: at,
                radius,
                fill,
                stroke,
            }) if (at - center).length() < 0.1 && visible(fill, stroke) => {
                Some((radius, fill, stroke))
            }
            _ => None,
        })
        .collect()
}

/// 項目の左の 8 px の余白の先の、16x16 の印の領域。
fn mark_of(row: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(row.left() + 8.0, row.center().y - 8.0),
        vec2(16.0, 16.0),
    )
}

fn press<State>(harness: &mut Harness<'_, State>, pos: Pos2) {
    harness.hover_at(pos);
    harness.drag_at(pos);
    harness.run();
}

fn click<State>(harness: &mut Harness<'_, State>, pos: Pos2) {
    harness.hover_at(pos);
    harness.drag_at(pos);
    harness.drop_at(pos);
    harness.run();
}

// ---- R7: メニューの枠と項目 ----

#[test]
fn r7_the_file_menu_has_the_popup_frame_and_items() {
    let mut fixture = Fixture::new("rm-file");
    fixture.open_menu(&["ファイル"]);
    fixture.harness.remove_cursor();
    fixture.harness.run();
    let labels = [
        "新規プロジェクト",
        "開く…",
        "最近使ったプロジェクト",
        "保存",
        "名前を付けて保存…",
        "MIX 音源を書き出す…",
        "終了",
    ];
    assert_popup(
        &fixture.harness,
        &labels,
        &[
            "最近使ったプロジェクト",
            "名前を付けて保存…",
            "MIX 音源を書き出す…",
        ],
        "ファイル",
    );
    for label in labels {
        assert_text_at(&fixture.harness, label, 8.0);
    }
    let save = row_of(&fixture.harness, "保存");
    let shortcut = text_in(&fixture.harness, save, "Ctrl+S");
    let format = &shortcut.galley.job.sections[0].format;
    assert_eq!(format.font_id.size, 12.0, "ショートカットの大きさ");
    assert_eq!(format.color, WEAK, "ショートカットの色");
    assert_eq!(
        shortcut.pos.x + shortcut.galley.size().x,
        save.right() - 8.0,
        "ショートカットは項目の右端"
    );
}

#[test]
fn r7_a_submenu_has_the_same_frame_and_keeps_its_item_open() {
    let mut fixture = Fixture::new("rm-recent");
    fixture.open_menu(&["ファイル", "最近使ったプロジェクト"]);
    fixture.harness.remove_cursor();
    fixture.harness.run();
    let placeholder = "最近使ったプロジェクトはありません";
    assert_popup(
        &fixture.harness,
        &[placeholder, "一覧をすべて消す"],
        &[placeholder],
        "最近使ったプロジェクト",
    );
    for label in [placeholder, "一覧をすべて消す"] {
        assert_text_at(&fixture.harness, label, 8.0);
        let rect = row_of(&fixture.harness, label);
        assert_background(&fixture.harness, rect, None, 14, "無効の項目");
    }
    let parent = row_of(&fixture.harness, "最近使ったプロジェクト");
    assert_background(
        &fixture.harness,
        parent,
        Some(PRESSED),
        14,
        "開いているサブメニューの項目",
    );
}

#[test]
fn r7_the_playback_menu_and_its_radio_submenu_have_the_same_rows() {
    let mut fixture = Fixture::new("rm-playback");
    fixture.open_menu(&["再生"]);
    fixture.harness.remove_cursor();
    fixture.harness.run();
    let labels = [
        "再生 / 一時停止",
        "停止",
        "先頭へ",
        "ループ再生",
        "選択範囲をループ範囲にする",
        "ループ範囲を消す",
        "比較して聴く",
        "左右で比較",
    ];
    assert_popup(
        &fixture.harness,
        &labels,
        &["先頭へ", "ループ範囲を消す"],
        "再生",
    );
    for label in ["ループ再生", "左右で比較"] {
        assert_text_at(&fixture.harness, label, 32.0);
        let mark = mark_of(row_of(&fixture.harness, label));
        assert_eq!(
            frames_at(&fixture.harness, mark),
            [(PRESSED, Stroke::NONE, CornerRadius::same(5))],
            "「{label}」のオフの箱"
        );
    }

    fixture
        .menu_item("比較して聴く")
        .expect("サブメニューの項目がある")
        .click();
    fixture.harness.run();
    let children = ["比較なし", "補正前", "オリジナル"];
    assert_popup(&fixture.harness, &children, &[], "比較して聴く");
    for label in children {
        assert_text_at(&fixture.harness, label, 32.0);
    }
    let center = |label: &str| mark_of(row_of(&fixture.harness, label)).center();
    assert_eq!(
        circles_at(&fixture.harness, center("比較なし")),
        [(8.0, ORANGE, Stroke::NONE), (5.0, ON_ORANGE, Stroke::NONE)],
        "選んでいる丸"
    );
    assert_eq!(
        circles_at(&fixture.harness, center("補正前")),
        [(8.0, PRESSED, Stroke::NONE)],
        "オフの丸"
    );
}

#[test]
fn r7_the_note_menu_has_the_same_frame_and_rows() {
    let mut fixture = loaded_fixture("rm-note", 1.0);
    fixture.click_row(0);
    fixture.install_analysis(vec![note_a(), note_b()], None);
    let note = fixture
        .rect_shapes()
        .into_iter()
        .find(|shape| shape.fill == note_fill());
    assert!(note.is_some(), "音符を描いている");
    fixture.open_note_menu_at(note.map_or(Pos2::ZERO, |shape| shape.rect.center()));
    fixture.harness.remove_cursor();
    fixture.harness.run();
    let labels = [
        "ここで分割",
        "結合",
        "後ろのつながった音符も選ぶ",
        "音高を元に戻す",
        "タイミングを元に戻す",
        "描いたカーブを消す",
        "無音にする",
        "無音を解除",
    ];
    assert_popup(
        &fixture.harness,
        &labels,
        &["結合", "後ろのつながった音符も選ぶ", "描いたカーブを消す"],
        "音符のメニュー",
    );
    for label in labels {
        assert_text_at(&fixture.harness, label, 8.0);
    }
}

#[test]
fn r7_a_submenu_item_stays_pressed_while_the_pointer_is_on_it() {
    // `menu_items::submenu_entries`、`app/menu.rs` の 2 か所
    for (menu, item) in [
        ("ファイル", "最近使ったプロジェクト"),
        ("再生", "比較して聴く"),
        ("表示", "パネル"),
    ] {
        let mut fixture = Fixture::new("rm-hovered-parent");
        fixture.open_menu(&[menu]);
        let parent = row_of(&fixture.harness, item);
        let rows_before = rows_in(&fixture.harness, fixture.harness.ctx.content_rect()).len();
        fixture.harness.hover_at(parent.center());
        fixture.harness.run();
        let rows_after = rows_in(&fixture.harness, fixture.harness.ctx.content_rect()).len();
        assert!(
            rows_after > rows_before,
            "「{item}」のサブメニューが開いている"
        );
        assert_background(&fixture.harness, parent, Some(PRESSED), 14, item);
    }
}

// ---- R7: ドロップダウンの一覧 ----

/// 開いている一覧の枠と項目と、閉じているボタンの右の印を確かめて、Esc で閉じる。
#[track_caller]
fn assert_dropdown(fixture: &mut Fixture, combo: Rect, what: &str) {
    fixture.click_at(combo.center());
    fixture.harness.remove_cursor();
    fixture.harness.run();
    let screen = fixture.harness.ctx.content_rect();
    let rows = rows_under(&fixture.harness, &[Role::ListBox], screen);
    assert!(rows.len() > 1, "{what}: 項目 {rows:?}");
    let shapes = painted_shapes(&fixture.harness);
    let frame = frame_of(&shapes, rows[0].rect);
    assert_frame_look(&shapes, &frame, what);
    assert_eq!(
        rows[0].rect.left(),
        frame.rect.left() + 5.0,
        "{what}: 左の余白"
    );
    assert_eq!(
        rows[0].rect.top(),
        frame.rect.top() + 5.0,
        "{what}: 上の余白"
    );
    for row in &rows {
        assert_eq!(row.rect.height(), 28.0, "{what}: 「{}」の高さ", row.label);
    }
    for pair in rows.windows(2) {
        assert_eq!(
            pair[0].rect.bottom(),
            pair[1].rect.top(),
            "{what}: 項目の間"
        );
    }
    let first = &rows[0];
    let text = text_in(&fixture.harness, first.rect, &first.label);
    assert_eq!(text.pos.x - first.rect.left(), 8.0, "{what}: 文の左の余白");
    assert_combo_mark(fixture, combo, what);
    fixture.harness.key_press(egui::Key::Escape);
    fixture.harness.run();
}

/// 閉じているボタン `combo` の右の印が、16x16 の領域の下向きの三角 (11.2 x 7.2) で、`WEAK` であること。
#[track_caller]
fn assert_combo_mark(fixture: &Fixture, combo: Rect, what: &str) {
    let marks: Vec<Rect> = painted_shapes(&fixture.harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Path(path) if path.fill == WEAK => Some(Rect::from_points(&path.points)),
            _ => None,
        })
        .filter(|rect| combo.contains(rect.center()))
        .collect();
    assert_eq!(marks.len(), 1, "{what}: 右の印 {marks:?}");
    let size = marks[0].size();
    assert!(
        (size.x - 11.2).abs() < 0.01 && (size.y - 7.2).abs() < 0.01,
        "{what}: 右の印の大きさ {size:?}"
    );
    assert!(
        (marks[0].center().y - combo.center().y).abs() <= 1.0,
        "{what}: 右の印は縦の中央"
    );
}

/// 画面にあるドロップダウンの矩形 (上から、左から)。 `inside` の中のもの。
fn combos(fixture: &Fixture, inside: Rect) -> Vec<Rect> {
    let mut rects: Vec<Rect> = fixture
        .harness
        .root()
        .children_recursive()
        .filter(|node| {
            node.accesskit_node().role() == Role::ComboBox
                && node.accesskit_node().bounding_box().is_some()
                && inside.contains(node.rect().center())
        })
        .map(|node| node.rect())
        .collect();
    rects.sort_by(|a, b| {
        a.top()
            .total_cmp(&b.top())
            .then(a.left().total_cmp(&b.left()))
    });
    rects
}

#[test]
fn r7_the_dropdowns_of_the_toolbar_have_the_same_list() {
    let mut fixture = loaded_fixture("rm-toolbar", 1.0);
    let toolbar = must(fixture.app().layout().toolbar, "toolbar");
    let rects = combos(&fixture, toolbar);
    assert_eq!(rects.len(), 2, "キーと比較対象 {rects:?}");
    for (index, rect) in rects.into_iter().enumerate() {
        assert_dropdown(&mut fixture, rect, &format!("ツールバーの {index} 番目"));
    }
}

#[test]
fn r7_the_dropdowns_of_the_windows_have_the_same_list() {
    for (menu, item, count) in [
        ("設定", "オーディオ設定…", 3),
        ("ファイル", "MIX 音源を書き出す…", 4),
    ] {
        let mut fixture = loaded_fixture("rm-windows", 1.0);
        let screen = fixture.harness.ctx.content_rect();
        let outside_windows = combos(&fixture, screen);
        fixture.open_menu(&[menu]);
        fixture.menu_item(item).expect("項目がある").click();
        fixture.harness.run();
        let rects: Vec<Rect> = combos(&fixture, screen)
            .into_iter()
            .filter(|rect| !outside_windows.iter().any(|other| near(*other, *rect)))
            .collect();
        assert_eq!(rects.len(), count, "「{item}」の画面の選択 {rects:?}");
        for (index, rect) in rects.into_iter().enumerate() {
            assert_dropdown(&mut fixture, rect, &format!("「{item}」の {index} 番目"));
        }
    }
}

#[test]
fn r7_the_time_signature_dropdown_has_the_same_list() {
    let mut fixture = loaded_fixture("rm-tempo", 1.0);
    fixture.set_tempo_120();
    let screen = fixture.harness.ctx.content_rect();
    let before = combos(&fixture, screen);
    fixture.click_button("120 BPM");
    let rects: Vec<Rect> = combos(&fixture, screen)
        .into_iter()
        .filter(|rect| !before.iter().any(|other| near(*other, *rect)))
        .collect();
    assert_eq!(rects.len(), 1, "拍子の選択 {rects:?}");
    assert_dropdown(&mut fixture, rects[0], "拍子");
}

#[test]
fn r7_the_list_headings_are_small_and_weak_with_their_own_padding() {
    let keys = [MusicalKey::ALL[4], MusicalKey::ALL[1], MusicalKey::ALL[9]];
    let song_key = SongKey {
        detected: Some(keys),
        manual: None,
    };
    let mut harness = scene(
        move |ui, _: &mut ()| {
            toolbar::key_select(ui, &song_key);
        },
        (),
    );
    let combo = harness.get_by_role(Role::ComboBox).rect();
    click(&mut harness, combo.center());
    harness.remove_cursor();
    harness.run();
    let rows = rows_in(&harness, harness.ctx.content_rect());
    let shapes = painted_shapes(&harness);
    let frame = frame_of(&shapes, rows[0].rect);
    let headings: Vec<TextShape> = ["推定", "すべてのキー"]
        .into_iter()
        .map(|heading| text_in(&harness, frame.rect, heading))
        .collect();
    for heading in &headings {
        let format = &heading.galley.job.sections[0].format;
        assert_eq!(format.font_id.size, 12.0, "見出しの大きさ");
        assert_eq!(format.color, WEAK, "見出しの色");
        assert_eq!(
            heading.pos.x,
            frame.rect.left() + 5.0 + 8.0,
            "見出しの左の余白"
        );
    }
    let height = headings[0].galley.size().y;
    assert_eq!(
        headings[0].pos.y,
        frame.rect.top() + 5.0 + 4.0,
        "最初の見出しの上"
    );
    assert_eq!(
        rows[0].rect.top(),
        headings[0].pos.y + height + 4.0,
        "見出しの下"
    );
    assert_eq!(
        headings[1].pos.y,
        rows[2].rect.bottom() + 4.0,
        "次の見出しの上"
    );
    assert_eq!(
        rows[3].rect.top(),
        headings[1].pos.y + height + 4.0,
        "次の見出しの下"
    );
}

// ---- R9: 項目の背景と印 ----

/// 1 つのメニューに、項目の種類を並べた画面を開く。
fn menu_screen() -> Harness<'static, ()> {
    let mut harness = scene(
        |ui, _: &mut ()| {
            menu_style::show_bar(ui, |ui| {
                menu_style::bar_button(ui, "Menu", |ui| {
                    menu_items::item(ui, "Plain", true, None);
                    menu_items::item(ui, "Off", false, None);
                    menu_items::check_item(ui, "Checked", true, true);
                    menu_items::check_item(ui, "Unchecked", true, false);
                    menu_items::radio_item(ui, "Unpicked", true, false);
                    menu_items::radio_item(ui, "Picked", true, true);
                    menu_items::check_item(ui, "Locked", false, true);
                    menu_items::submenu_entries(ui, "More", &[SubmenuEntry::Item("Child", true)]);
                });
            });
        },
        (),
    );
    let header = harness.get_by_role_and_label(Role::Button, "Menu").rect();
    click(&mut harness, header.center());
    harness.remove_cursor();
    harness.run();
    harness
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Normal,
    Hovered,
    Pressed,
    Focused,
}

const STATES: [State; 4] = [
    State::Normal,
    State::Hovered,
    State::Pressed,
    State::Focused,
];

/// 項目 `label` を `state` にする。
#[track_caller]
fn enter(harness: &mut Harness<'_, ()>, label: &str, role: Role, state: State) {
    let center = row_of(harness, label).center();
    match state {
        State::Normal => {}
        State::Hovered => {
            harness.hover_at(center);
            harness.run();
        }
        State::Pressed => press(harness, center),
        State::Focused => {
            harness.get_by_role_and_label(role, label).focus();
            harness.run();
        }
    }
}

#[test]
fn r9_menu_items_are_filled_by_their_state_without_a_frame() {
    let items = [
        ("Plain", Role::Button),
        ("Checked", Role::CheckBox),
        ("Unchecked", Role::CheckBox),
        ("Unpicked", Role::RadioButton),
        ("Picked", Role::RadioButton),
        ("More", Role::Button),
    ];
    for (label, role) in items {
        for state in STATES {
            let mut harness = menu_screen();
            enter(&mut harness, label, role, state);
            // サブメニューの項目は、ポインターを重ねると開くので、開いている色になる
            let fill = match state {
                State::Normal => None,
                State::Hovered if label != "More" => Some(HOVERED),
                State::Hovered | State::Pressed | State::Focused => Some(PRESSED),
            };
            let rect = row_of(&harness, label);
            assert_background(&harness, rect, fill, 14, &format!("{label} {state:?}"));
        }
    }
    for state in [State::Normal, State::Hovered, State::Pressed] {
        let mut harness = menu_screen();
        enter(&mut harness, "Off", Role::Button, state);
        let rect = row_of(&harness, "Off");
        assert_background(&harness, rect, None, 14, &format!("無効の項目 {state:?}"));
    }
}

#[test]
fn r9_the_marks_of_menu_items_turn_dark_only_when_off_and_pressed_or_focused() {
    for state in STATES {
        let off_fill = match state {
            State::Normal | State::Hovered => PRESSED,
            State::Pressed | State::Focused => BORDER,
        };
        for (label, role, on) in [
            ("Unchecked", Role::CheckBox, false),
            ("Checked", Role::CheckBox, true),
        ] {
            let mut harness = menu_screen();
            enter(&mut harness, label, role, state);
            let mark = mark_of(row_of(&harness, label));
            let fill = if on { ORANGE } else { off_fill };
            assert_eq!(
                frames_at(&harness, mark),
                [(fill, Stroke::NONE, CornerRadius::same(5))],
                "{label} {state:?}"
            );
        }
        for (label, on) in [("Unpicked", false), ("Picked", true)] {
            let mut harness = menu_screen();
            enter(&mut harness, label, Role::RadioButton, state);
            let center = mark_of(row_of(&harness, label)).center();
            let expected = if on {
                vec![(8.0, ORANGE, Stroke::NONE), (5.0, ON_ORANGE, Stroke::NONE)]
            } else {
                vec![(8.0, off_fill, Stroke::NONE)]
            };
            assert_eq!(circles_at(&harness, center), expected, "{label} {state:?}");
        }
    }
}

#[test]
fn r9_a_checked_item_draws_its_line_and_a_disabled_one_is_faded() {
    let harness = menu_screen();
    let lines = |mark: Rect| -> Vec<Vec<Pos2>> {
        painted_shapes(&harness)
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Path(path) if mark.contains_rect(Rect::from_points(&path.points)) => {
                    Some(path.points)
                }
                _ => None,
            })
            .collect()
    };
    let mark = mark_of(row_of(&harness, "Checked"));
    assert_eq!(
        lines(mark),
        [vec![
            Pos2::new(mark.left() + 4.0, mark.top() + 8.0),
            Pos2::new(mark.left() + 8.0, mark.top() + 12.0),
            Pos2::new(mark.left() + 12.0, mark.top() + 4.0),
        ]],
        "チェックの線"
    );
    assert_eq!(lines(mark_of(row_of(&harness, "Unchecked"))).len(), 0);
    let locked = mark_of(row_of(&harness, "Locked"));
    assert_eq!(
        frames_at(&harness, locked),
        [(ORANGE_DISABLED, Stroke::NONE, CornerRadius::same(5))],
        "無効のオンの箱は薄い橙"
    );
}

#[test]
fn r7_menu_items_keep_their_roles_states_and_closing() {
    let mut harness = menu_screen();
    for (label, role, toggled) in [
        ("Checked", Role::CheckBox, Toggled::True),
        ("Unchecked", Role::CheckBox, Toggled::False),
        ("Unpicked", Role::RadioButton, Toggled::False),
        ("Picked", Role::RadioButton, Toggled::True),
    ] {
        let node = harness.get_by_role_and_label(role, label);
        assert_eq!(node.accesskit_node().toggled(), Some(toggled), "{label}");
    }
    let locked = harness.get_by_role_and_label(Role::CheckBox, "Locked");
    assert!(locked.accesskit_node().is_disabled());
    // ポインターを使わない操作では、チェックの項目はメニューを開いたままにし、ラジオの項目は閉じる
    harness
        .get_by_role_and_label(Role::CheckBox, "Unchecked")
        .click_accesskit();
    harness.run();
    assert!(
        egui::Popup::is_any_open(&harness.ctx),
        "チェックの項目は閉じない"
    );
    harness
        .get_by_role_and_label(Role::RadioButton, "Unpicked")
        .click_accesskit();
    harness.run();
    assert!(
        !egui::Popup::is_any_open(&harness.ctx),
        "ラジオの項目は閉じる"
    );
}

/// 一覧に、選んでいない項目、選んでいる項目、無効の項目を並べて開いた画面。
fn list_screen() -> Harness<'static, ()> {
    let mut harness = scene(
        |ui, _: &mut ()| {
            menu_style::combo_box(ComboBox::from_id_salt("list").selected_text("Picked"))
                .show_ui(ui, |ui| {
                    menu_style::list_item(ui, false, true, "Plain");
                    menu_style::list_item(ui, true, true, "Picked");
                    menu_style::list_item(ui, false, false, "Off");
                })
                .response
                .accessible_name("List");
        },
        (),
    );
    let combo = harness.get_by_role(Role::ComboBox).rect();
    click(&mut harness, combo.center());
    harness.remove_cursor();
    harness.run();
    harness
}

#[test]
fn r9_list_items_are_filled_by_their_state_and_selection() {
    for (label, fills) in [
        ("Plain", [None, Some(HOVERED), Some(PRESSED), Some(PRESSED)]),
        (
            "Picked",
            [
                Some(SELECTED),
                Some(SELECTED),
                Some(SELECTED),
                Some(PRESSED),
            ],
        ),
    ] {
        for (state, fill) in STATES.into_iter().zip(fills) {
            let mut harness = list_screen();
            enter(&mut harness, label, Role::Button, state);
            let rect = row_of(&harness, label);
            assert_background(&harness, rect, fill, 14, &format!("{label} {state:?}"));
        }
    }
    let harness = list_screen();
    let rect = row_of(&harness, "Off");
    assert_background(&harness, rect, None, 14, "無効の項目");
}

// ---- R3: メニューバーの行の高さ ----

#[test]
fn r3_the_menu_bar_row_stays_28_when_the_common_row_height_is_32() {
    let mut fixture = Fixture::new("rm-bar-height");
    let toolbar_top = |fixture: &Fixture| must(fixture.app().layout().toolbar, "toolbar").top();
    let before = toolbar_top(&fixture);
    // 行の高さ 28 px に、パネルの上下の余白と境界線が加わった下端
    assert_eq!(before, 41.0, "メニューバーの下端");
    fixture
        .harness
        .ctx
        .all_styles_mut(|style| style.spacing.interact_size.y = 32.0);
    fixture.harness.run();
    assert_eq!(toolbar_top(&fixture), before, "メニューバーの下端");
}

// ---- R7: メニューバーの見出し ----

/// 見出しが 2 つのメニューバー。
fn bar_screen() -> Harness<'static, ()> {
    scene(
        |ui, _: &mut ()| {
            menu_style::show_bar(ui, |ui| {
                for label in ["Alpha", "Beta"] {
                    menu_style::bar_button(ui, label, |ui| {
                        menu_items::item(ui, "Entry", true, None);
                    });
                }
            });
        },
        (),
    )
}

#[test]
fn r7_the_menu_bar_headers_are_28_px_and_filled_only_while_open() {
    let mut harness = bar_screen();
    let header = harness.get_by_role_and_label(Role::Button, "Alpha").rect();
    assert_eq!(header.height(), 28.0, "高さ");
    let text = text_in(&harness, header, "Alpha");
    assert_eq!(text.pos.x - header.left(), 6.0, "左の余白");
    assert_eq!(header.width() - text.galley.size().x, 12.0, "左右の余白");
    let center = text.pos.y + text.galley.size().y / 2.0;
    assert!((center - header.center().y).abs() <= 1.0, "縦の中央");
    assert_background(&harness, header, None, 18, "閉じている");

    harness.hover_at(header.center());
    harness.run();
    assert_background(&harness, header, Some(HOVERED), 18, "ホバー");
    press(&mut harness, header.center());
    assert_background(&harness, header, Some(PRESSED), 18, "押下");
    harness.drop_at(header.center());
    harness.run();
    // `drop_at` はポインターを消すので、見出しの上に戻す
    harness.hover_at(header.center());
    harness.run();
    assert!(harness.query_by_label("Entry").is_some(), "開いている");
    assert_background(
        &harness,
        header,
        Some(PRESSED),
        18,
        "開いていてポインターがある",
    );
    harness.remove_cursor();
    harness.run();
    assert_background(&harness, header, Some(PRESSED), 18, "開いている");
    let other = harness.get_by_role_and_label(Role::Button, "Beta").rect();
    assert_background(&harness, other, None, 18, "開いていないほうの見出し");

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Entry").is_none(), "閉じた");
    // Esc の後に残るフォーカスを外す
    harness.ctx.memory_mut(|memory| {
        if let Some(id) = memory.focused() {
            memory.surrender_focus(id);
        }
    });
    harness.run();
    assert_background(&harness, header, None, 18, "閉じた");
}

#[test]
fn r9_a_focused_menu_bar_header_is_filled_without_a_frame() {
    let mut harness = bar_screen();
    let header = harness.get_by_role_and_label(Role::Button, "Beta").rect();
    harness.get_by_role_and_label(Role::Button, "Beta").focus();
    harness.run();
    assert_background(&harness, header, Some(PRESSED), 18, "フォーカス");
}

#[test]
fn r7_the_app_menu_bar_headers_are_28_px() {
    let fixture = Fixture::new("rm-bar");
    for label in [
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
        let header = fixture
            .harness
            .query_all_by_role_and_label(Role::Button, label)
            .find(|node| fixture.is_menu_bar_button(node));
        assert!(header.is_some(), "「{label}」の見出し");
        let height = header.map_or(0.0, |node| node.rect().height());
        assert_eq!(height, 28.0, "「{label}」の高さ");
    }
}

// ---- R7: 一覧のスクロール ----

/// `count` 個の項目 `Item 1`〜を持つ一覧を開いた画面。 状態は、押した項目の番号。
fn numbered_list(count: usize) -> Harness<'static, Option<usize>> {
    let mut harness = scene(
        move |ui, picked: &mut Option<usize>| {
            menu_style::combo_box(ComboBox::from_id_salt("numbers").selected_text("Numbers"))
                .show_ui(ui, |ui| {
                    for index in 1..=count {
                        let label = format!("Item {index}");
                        if menu_style::list_item(ui, false, true, &label).clicked() {
                            *picked = Some(index);
                        }
                    }
                })
                .response
                .accessible_name("Numbers");
        },
        None,
    );
    let combo = harness.get_by_role(Role::ComboBox).rect();
    click(&mut harness, combo.center());
    harness.remove_cursor();
    harness.run();
    harness
}

/// 一覧の上でホイールを手前に回す。
fn scroll_down<State>(harness: &mut Harness<'_, State>, over: Pos2) {
    harness.hover_at(over);
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -500.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    harness.remove_cursor();
    harness.run();
}

#[test]
fn r7_a_list_scrolls_only_beyond_seven_items() {
    // 7 項目 (196 px) は最大の高さ 200 px に入る。 8 項目 (224 px) は入らない
    for (count, list_height, scrolls) in [(7_usize, 196.0, false), (8, 200.0, true)] {
        let mut harness = numbered_list(count);
        let first = row_of(&harness, "Item 1");
        let shapes = painted_shapes(&harness);
        let frame = frame_of(&shapes, first);
        assert_eq!(
            frame.rect.height(),
            list_height + 10.0,
            "{count} 項目: 枠の高さ"
        );
        let bottom = frame.rect.bottom() - 5.0;
        let last = format!("Item {count}");
        let last_row = row_of(&harness, &last);
        assert_eq!(
            last_row.bottom() > bottom,
            scrolls,
            "{count} 項目: 最後の項目 {last_row:?}"
        );

        scroll_down(&mut harness, frame.rect.center());
        let moved = row_of(&harness, "Item 1").top() != first.top();
        assert_eq!(moved, scrolls, "{count} 項目: ホイールで動く");
        let last_row = row_of(&harness, &last);
        assert!(last_row.bottom() <= bottom, "{count} 項目: {last_row:?}");
        click(&mut harness, last_row.center());
        assert_eq!(*harness.state(), Some(count), "{count} 項目: 最後を選べる");
    }
}
