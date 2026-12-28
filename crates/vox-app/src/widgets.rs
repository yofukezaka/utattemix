//! 共通の部品: 主なボタン、オンとオフを切り替える小さなボタン、チェックとラジオ、入力欄、ツールチップ、省略するラベル。 呼び出し側は `theme` から使う。
//!
//! 部品の動作、キーボード操作、読み上げは egui のものを使い、色と寸法だけを当てる。 部品ごとの Style は、部品を置く
//! 間だけ同じ `Ui` で替える (`theme::with_style`)。 子の `Ui` を作ると、折り返す行の配置が変わるためである。

use eframe::egui::epaint::CircleShape;
use eframe::egui::{
    Align2, Button, Checkbox, Color32, CornerRadius, FontId, FontSelection, Label, Painter,
    RadioButton, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Style, TextEdit,
    TextWrapMode, Ui, Vec2, WidgetInfo, WidgetText, accesskit, pos2, vec2,
};

use crate::theme;

/// 印 (チェックの箱、ラジオの丸) の大きさ (px)。
pub const MARK_SIZE: f32 = 16.0;
/// 印と文字の間 (px)。
pub const MARK_GAP: f32 = 8.0;
/// チェックの箱の角 (px)。
const CHECK_CORNER_RADIUS: u8 = 5;
/// チェックの線を描く領域の大きさ (px)。
const CHECK_LINE_SIZE: f32 = 8.0;
/// ラジオの中の丸の半径 (px)。
const RADIO_DOT_RADIUS: f32 = 5.0;
/// 両端が丸い、オンとオフのボタンの角 (px)。 ボタンの高さの半分。
const TOGGLE_CORNER_RADIUS: u8 = 10;

/// 主なボタン。 橙で塗り、文字は `theme::ON_ACCENT`。 大きさと余白は、置く場所の Style のままにする。
/// 無効のときは、通常の橙を薄くして描く。
pub fn primary_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let fill_of_state = |fill| if enabled { fill } else { theme::ACCENT };
    theme::with_style(
        ui,
        |style| {
            let widgets = &mut style.visuals.widgets;
            widgets.noninteractive.weak_bg_fill = theme::ACCENT;
            widgets.inactive.weak_bg_fill = theme::ACCENT;
            widgets.hovered.weak_bg_fill = fill_of_state(theme::ACCENT_HOVERED);
            widgets.active.weak_bg_fill = fill_of_state(theme::ACCENT_PRESSED);
            // 押している間とフォーカスがある間の枠 (`active`) は、ほかのボタンと同じ白のままにする
            widgets.noninteractive.bg_stroke = Stroke::NONE;
        },
        |ui| {
            let text = RichText::new(label).color(theme::ON_ACCENT);
            ui.add_enabled(enabled, Button::new(text))
        },
    )
}

/// 両端が丸い、オンとオフを切り替える小さなボタンを `rect` に置く (文字は 12 px)。 オンは橙で塗る。 色は、通常、
/// ポインターを重ねている間、押しているかフォーカスがある間で変え、後者は 1 px の白い枠を付ける。 読み上げの名前は
/// `accessible_label` で、オンとオフを伝える。 値は変えないので、呼び出し側が `clicked` で切り替える。
pub fn toggle_button(
    ui: &mut Ui,
    rect: Rect,
    text: &str,
    on: bool,
    accessible_label: &str,
) -> Response {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("toggle_button", text)),
        Sense::click(),
    );
    response.widget_info(|| {
        WidgetInfo::selected(
            accesskit::Role::Button,
            ui.is_enabled(),
            on,
            accessible_label,
        )
    });
    let (normal, hovered, pressed, ink) = if on {
        (
            theme::ACCENT,
            theme::ACCENT_HOVERED,
            theme::ACCENT_PRESSED,
            theme::ON_ACCENT,
        )
    } else {
        (
            theme::BORDER,
            theme::CONTROL_HOVERED,
            theme::CONTROL_PRESSED,
            theme::TEXT,
        )
    };
    let (fill, outline) = if is_pressed_or_focused(&response) {
        (pressed, ui.visuals().widgets.active.bg_stroke)
    } else if response.hovered() {
        (hovered, Stroke::NONE)
    } else {
        (normal, Stroke::NONE)
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(TOGGLE_CORNER_RADIUS),
        fill,
        outline,
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(theme::SMALL_TEXT_SIZE),
        ink,
    );
    response
}

/// チェックボックス。 行の高さは `theme::CHECK_ROW_HEIGHT` で、オンは橙で塗る。
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str, enabled: bool) -> Response {
    let response = theme::with_style(ui, mark_style, |ui| {
        ui.add_enabled(enabled, Checkbox::new(checked, label))
    });
    paint_over_mark(ui, &response, |painter, rect, look| {
        paint_check_mark(painter, rect, *checked, look);
    });
    response
}

/// ラジオボタン。 行の高さは `theme::CHECK_ROW_HEIGHT` で、選んでいるものは橙で塗る。
pub fn radio(ui: &mut Ui, selected: bool, label: &str, enabled: bool) -> Response {
    let response = theme::with_style(ui, mark_style, |ui| {
        ui.add_enabled(enabled, RadioButton::new(selected, label))
    });
    paint_over_mark(ui, &response, |painter, rect, look| {
        paint_radio_mark(painter, rect, selected, look);
    });
    response
}

/// 印の見た目のうち、置く場所と状態で変わるもの。 オンの色は、`theme::ACCENT` の地に `theme::ON_ACCENT` の印で固定する。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkLook {
    /// オフの塗り。
    pub off_fill: Color32,
    /// チェックの線の太さ (px)。
    pub line_width: f32,
    /// 箱と丸の枠。
    pub outline: Stroke,
}

/// 部品を押しているか、フォーカスがあるか。 egui が `widgets.active` の見た目にする状態。
pub fn is_pressed_or_focused(response: &Response) -> bool {
    response.is_pointer_button_down_on() || response.has_focus() || response.clicked()
}

/// チェックの箱を `rect` (16x16) に描く。 オンなら、中央の 8x8 の領域にチェックの線を引く。
pub fn paint_check_mark(painter: &Painter, rect: Rect, checked: bool, look: MarkLook) {
    let fill = if checked {
        theme::ACCENT
    } else {
        look.off_fill
    };
    painter.rect(
        rect,
        CornerRadius::same(CHECK_CORNER_RADIUS),
        fill,
        look.outline,
        StrokeKind::Inside,
    );
    if checked {
        let area = Rect::from_center_size(rect.center(), Vec2::splat(CHECK_LINE_SIZE));
        painter.add(Shape::line(
            vec![
                pos2(area.left(), area.center().y),
                pos2(area.center().x, area.bottom()),
                pos2(area.right(), area.top()),
            ],
            Stroke::new(look.line_width, theme::ON_ACCENT),
        ));
    }
}

/// ラジオの丸を `rect` (16x16) に描く。 選んでいれば、中に直径 10 px の丸を描く。
pub fn paint_radio_mark(painter: &Painter, rect: Rect, selected: bool, look: MarkLook) {
    let fill = if selected {
        theme::ACCENT
    } else {
        look.off_fill
    };
    painter.add(CircleShape {
        center: rect.center(),
        radius: rect.width() / 2.0,
        fill,
        stroke: look.outline,
    });
    if selected {
        painter.circle_filled(rect.center(), RADIO_DOT_RADIUS, theme::ON_ACCENT);
    }
}

/// egui のチェックとラジオに、行の高さを当て、egui が描く印を透明にする。 印は `paint_over_mark` で描く。
/// 文字の色は `override_text_color` で決まるので、変わらない。
fn mark_style(style: &mut Style) {
    style.spacing.interact_size.y = theme::CHECK_ROW_HEIGHT;
    let widgets = &mut style.visuals.widgets;
    for state in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        state.bg_fill = Color32::TRANSPARENT;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::NONE;
    }
}

/// 行 `response` の左端の、縦の中央の 16x16 の領域に `paint` で印を描く。 押している間とフォーカスがある間は、枠を付ける。
fn paint_over_mark(ui: &Ui, response: &Response, paint: impl FnOnce(&Painter, Rect, MarkLook)) {
    let rect = Rect::from_min_size(
        response.rect.left_center() - vec2(0.0, MARK_SIZE / 2.0),
        Vec2::splat(MARK_SIZE),
    );
    let pressed = is_pressed_or_focused(response);
    let look = MarkLook {
        off_fill: theme::CONTROL_PRESSED,
        line_width: ui.style().interact(response).fg_stroke.width,
        outline: if pressed {
            ui.visuals().widgets.active.bg_stroke
        } else {
            Stroke::NONE
        },
    };
    let mut painter = ui.painter().clone();
    // 部品だけが無効のときの薄れは、egui が部品を描く間だけ当てる。 親の `Ui` が無効なら、`painter` はもう薄い
    if ui.is_enabled() && !response.enabled() {
        painter.multiply_opacity(ui.visuals().disabled_alpha());
    }
    paint(&painter, rect, look);
}

/// 1 行の入力欄。 文字を欄の縦の中央に置く。
pub fn text_field<'t>(text: &'t mut String) -> TextEdit<'t> {
    TextEdit::singleline(text).align(Align2::LEFT_CENTER)
}

/// `on_hover_text` と同じ (読み上げの説明も付ける) で、文字を 12 px にする。
pub fn hover_text(response: Response, text: &str) -> Response {
    response.on_hover_text(small_text(text))
}

/// `on_disabled_hover_text` と同じで、文字を 12 px にする。
pub fn disabled_hover_text(response: Response, text: &str) -> Response {
    response.on_disabled_hover_text(small_text(text))
}

/// 押せるときに `description`、押せないときに `reason` を出す。
pub fn hints(response: Response, description: Option<&str>, reason: Option<&str>) -> Response {
    let response = match description {
        Some(text) => hover_text(response, text),
        None => response,
    };
    match reason {
        Some(text) => disabled_hover_text(response, text),
        None => response,
    }
}

/// ツールチップの大きさの文字。
fn small_text(text: &str) -> RichText {
    RichText::new(text).size(theme::SMALL_TEXT_SIZE)
}

/// 幅に入らなければ `…` で省く、選択できないラベル。 省いたときだけ、全文を `hover_text` で出す。 読み上げの値は、
/// 省いても全文になる (egui の `Label` が付ける)。
pub fn truncated_label(ui: &mut Ui, text: RichText) -> Response {
    truncated_label_with_reason(ui, text, None)
}

/// `truncated_label` と同じで、部品が無効のときは `reason` も出す。 省いていれば、1 行目を全文、2 行目を理由にする。
pub fn truncated_label_with_reason(ui: &mut Ui, text: RichText, reason: Option<&str>) -> Response {
    let full = text.text().to_owned();
    // 省くかどうかは、ラベルと同じ折り返しで組んで調べる。 元の大きさと部品の大きさの差は、画素への丸めで
    // 0.5 px を超えることがあり、入っている文も省いたことになる
    let elided = WidgetText::from(text.clone())
        .into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            ui.available_width(),
            FontSelection::Default,
        )
        .elided;
    let label = Label::new(text)
        .selectable(false)
        .truncate()
        // egui が出す全文の吹き出しは、ラベルの文字の大きさになる
        .show_tooltip_when_elided(false);
    let response = ui.add(label);
    let response = if elided {
        hover_text(response, &full)
    } else {
        response
    };
    match reason {
        Some(reason) if elided => disabled_hover_text(response, &format!("{full}\n{reason}")),
        Some(reason) => disabled_hover_text(response, reason),
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;
    use eframe::egui::epaint::TextShape;
    use eframe::egui::{
        self, Align, Color32, CornerRadius, Layout, Pos2, Rect, Shape, Stroke, pos2, vec2,
    };
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;
    use crate::test_shapes::{near, painted_shapes};
    use crate::theme;

    const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
    const ORANGE_HOVERED: Color32 = Color32::from_rgb(0xFF, 0xB2, 0x6A);
    const ORANGE_PRESSED: Color32 = Color32::from_rgb(0xE0, 0x86, 0x30);
    const ON_ORANGE: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
    const OFF: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
    /// `ORANGE` を不透明度 0.5 にした色。
    const ORANGE_DISABLED: Color32 = Color32::from_rgba_premultiplied(128, 80, 35, 128);
    /// `OFF` を不透明度 0.5 にした色。
    const OFF_DISABLED: Color32 = Color32::from_rgba_premultiplied(29, 32, 40, 128);
    const WHITE_FRAME: Stroke = Stroke {
        width: 1.0,
        color: Color32::WHITE,
    };

    /// アプリの配色を当てた画面。 1 回描いて落ち着かせる。
    fn screen<State>(
        mut add: impl FnMut(&mut Ui, &mut State) + 'static,
        state: State,
    ) -> Harness<'static, State> {
        let mut harness = Harness::builder().build_ui_state(
            move |ui, state: &mut State| {
                add(ui, state);
                // 画面の地の塗りが、部品の領域と重ならないようにする
                ui.allocate_space(vec2(300.0, 100.0));
            },
            state,
        );
        theme::apply(&harness.ctx);
        harness.run();
        harness
    }

    /// 目に見える塗りか線があるか。
    fn visible(fill: Color32, stroke: Stroke) -> bool {
        fill.a() > 0 || (stroke.width > 0.0 && stroke.color.a() > 0)
    }

    /// `rect` に描いた、目に見える四角の (塗り, 枠, 角)。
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

    /// `rect` に描いた四角の (塗り, 枠)。
    fn fills_and_strokes<State>(
        harness: &Harness<'_, State>,
        rect: Rect,
    ) -> Vec<(Color32, Stroke)> {
        frames_at(harness, rect)
            .into_iter()
            .map(|(fill, stroke, _)| (fill, stroke))
            .collect()
    }

    /// `center` を中心にした、目に見える円の (半径, 塗り, 線)。
    fn circles_at<State>(
        harness: &Harness<'_, State>,
        center: Pos2,
    ) -> Vec<(f32, Color32, Stroke)> {
        painted_shapes(harness)
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle) if (circle.center - center).length() < 0.1 => {
                    Some((circle.radius, circle.fill, circle.stroke))
                }
                _ => None,
            })
            .filter(|(_, fill, stroke)| visible(*fill, *stroke))
            .collect()
    }

    /// `area` の中の、目に見える折れ線の (点, 色)。
    fn lines_in<State>(harness: &Harness<'_, State>, area: Rect) -> Vec<(Vec<Pos2>, Color32)> {
        painted_shapes(harness)
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Path(path) if area.contains_rect(Rect::from_points(&path.points)) => {
                    let color = match path.stroke.color {
                        egui::epaint::ColorMode::Solid(color) => color,
                        egui::epaint::ColorMode::UV(_) => Color32::TRANSPARENT,
                    };
                    (path.stroke.width > 0.0 && color.a() > 0).then_some((path.points, color))
                }
                _ => None,
            })
            .collect()
    }

    /// 文が `text` の、描いた文。
    fn texts<State>(harness: &Harness<'_, State>, text: &str) -> Vec<TextShape> {
        painted_shapes(harness)
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(shape) if shape.galley.text() == text => Some(shape),
                _ => None,
            })
            .collect()
    }

    /// 文が `text` で、文字の大きさが `size` の、描いた文の数。
    fn count_of_size<State>(harness: &Harness<'_, State>, text: &str, size: f32) -> usize {
        texts(harness, text)
            .iter()
            .filter(|shape| shape.galley.job.sections[0].format.font_id.size == size)
            .count()
    }

    fn rect_of<State>(harness: &Harness<'_, State>, role: Role, label: &str) -> Rect {
        harness.get_by_role_and_label(role, label).rect()
    }

    fn press<State>(harness: &mut Harness<'_, State>, pos: Pos2) {
        harness.hover_at(pos);
        harness.drag_at(pos);
        harness.run();
    }

    fn release_outside<State>(harness: &mut Harness<'_, State>) {
        let outside = pos2(700.0, 500.0);
        harness.hover_at(outside);
        harness.drop_at(outside);
        harness.run();
    }

    fn click<State>(harness: &mut Harness<'_, State>, pos: Pos2) {
        harness.hover_at(pos);
        harness.drag_at(pos);
        harness.drop_at(pos);
        harness.run();
        harness.remove_cursor();
        harness.run();
    }

    /// ツールチップの遅れより十分長く、ポインターを止めて描画を進める。
    fn hover_and_wait<State>(harness: &mut Harness<'_, State>, pos: Pos2) {
        harness.hover_at(pos);
        for _ in 0..30 {
            harness.step();
        }
    }

    // ---- 主なボタン ----

    fn primary_screen(enabled: bool) -> Harness<'static, u32> {
        screen(
            move |ui, clicks: &mut u32| {
                if theme::primary_button(ui, "Export", enabled).clicked() {
                    *clicks += 1;
                }
            },
            0,
        )
    }

    fn text_colors<State>(harness: &Harness<'_, State>, text: &str) -> Vec<Color32> {
        texts(harness, text)
            .iter()
            .map(|shape| shape.galley.job.sections[0].format.color)
            .collect()
    }

    #[test]
    fn r4_the_primary_button_is_filled_by_its_state() {
        let mut harness = primary_screen(true);
        let rect = rect_of(&harness, Role::Button, "Export");
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(ORANGE, Stroke::NONE)],
            "通常"
        );
        assert_eq!(text_colors(&harness, "Export"), [ON_ORANGE], "文字の色");

        harness.hover_at(rect.center());
        harness.run();
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(ORANGE_HOVERED, Stroke::NONE)],
            "ホバー"
        );

        press(&mut harness, rect.center());
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(ORANGE_PRESSED, WHITE_FRAME)],
            "押下"
        );
        release_outside(&mut harness);

        harness
            .get_by_role_and_label(Role::Button, "Export")
            .focus();
        harness.run();
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(ORANGE_PRESSED, WHITE_FRAME)],
            "フォーカス"
        );
        assert_eq!(*harness.state(), 0, "ここまで押していない");
    }

    #[test]
    fn r4_a_click_on_the_primary_button_is_reported() {
        let mut harness = primary_screen(true);
        let rect = rect_of(&harness, Role::Button, "Export");
        click(&mut harness, rect.center());
        assert_eq!(*harness.state(), 1);
    }

    #[test]
    fn r4_a_disabled_primary_button_stays_a_faded_orange_and_does_not_respond() {
        let mut harness = primary_screen(false);
        let rect = rect_of(&harness, Role::Button, "Export");
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(ORANGE_DISABLED, Stroke::NONE)],
            "無効"
        );
        harness.hover_at(rect.center());
        harness.run();
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(ORANGE_DISABLED, Stroke::NONE)],
            "無効のホバー"
        );
        press(&mut harness, rect.center());
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(ORANGE_DISABLED, Stroke::NONE)],
            "無効の押下"
        );
        release_outside(&mut harness);
        click(&mut harness, rect.center());
        assert_eq!(*harness.state(), 0, "押しても反応しない");
    }

    #[test]
    fn the_primary_button_leaves_the_other_buttons_as_they_are() {
        let harness = screen(
            |ui, _: &mut ()| {
                theme::primary_button(ui, "Export", true);
                let _ = ui.button("Close");
            },
            (),
        );
        let rect = rect_of(&harness, Role::Button, "Close");
        assert_eq!(
            fills_and_strokes(&harness, rect),
            [(Color32::from_rgb(0x2A, 0x2F, 0x3A), Stroke::NONE)]
        );
        assert_eq!(
            text_colors(&harness, "Close"),
            [Color32::from_rgb(0xE6, 0xE8, 0xEE)]
        );
    }

    // ---- チェックとラジオ ----

    #[derive(Default)]
    struct Marks {
        checked: bool,
        selected: bool,
        disabled: bool,
        parent_disabled: bool,
    }

    fn marks_screen(state: Marks) -> Harness<'static, Marks> {
        screen(
            |ui, state: &mut Marks| {
                if state.parent_disabled {
                    ui.disable();
                }
                let enabled = !state.disabled;
                theme::checkbox(ui, &mut state.checked, "Snap", enabled);
                if theme::radio(ui, state.selected, "All", enabled).clicked() {
                    state.selected = true;
                }
            },
            state,
        )
    }

    /// 部品の行と、その左端の縦の中央の 16x16 の印の領域。
    fn row_and_mark(harness: &Harness<'_, Marks>, role: Role, label: &str) -> (Rect, Rect) {
        let row = rect_of(harness, role, label);
        let mark = Rect::from_min_size(pos2(row.left(), row.center().y - 8.0), vec2(16.0, 16.0));
        (row, mark)
    }

    /// チェックの線。 8x8 の領域の左の中央、下の中央、右上を通る。
    fn check_line(mark: Rect) -> Vec<Pos2> {
        vec![
            pos2(mark.left() + 4.0, mark.top() + 8.0),
            pos2(mark.left() + 8.0, mark.top() + 12.0),
            pos2(mark.left() + 12.0, mark.top() + 4.0),
        ]
    }

    #[test]
    fn r2_the_check_and_the_radio_are_filled_when_on() {
        let mut harness = marks_screen(Marks::default());
        let (row, mark) = row_and_mark(&harness, Role::CheckBox, "Snap");
        assert_eq!(row.height(), 24.0, "チェックの行の高さ");
        assert_eq!(
            frames_at(&harness, mark),
            [(OFF, Stroke::NONE, CornerRadius::same(5))],
            "オフの箱"
        );
        assert_eq!(lines_in(&harness, mark), [], "オフは線がない");
        assert_eq!(
            texts(&harness, "Snap")[0].pos.x - mark.right(),
            8.0,
            "印と文字の間"
        );
        let (radio_row, radio_mark) = row_and_mark(&harness, Role::RadioButton, "All");
        assert_eq!(radio_row.height(), 24.0, "ラジオの行の高さ");
        assert_eq!(
            circles_at(&harness, radio_mark.center()),
            [(8.0, OFF, Stroke::NONE)],
            "オフの丸"
        );
        assert_eq!(
            texts(&harness, "All")[0].pos.x - radio_mark.right(),
            8.0,
            "印と文字の間"
        );

        click(&mut harness, mark.center());
        click(&mut harness, radio_mark.center());
        assert!(harness.state().checked && harness.state().selected);
        // フォーカスを外して、通常の見た目にする
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(
            frames_at(&harness, mark),
            [(ORANGE, Stroke::NONE, CornerRadius::same(5))],
            "オンの箱"
        );
        assert_eq!(
            lines_in(&harness, mark),
            [(check_line(mark), ON_ORANGE)],
            "オンの線"
        );
        assert_eq!(
            circles_at(&harness, radio_mark.center()),
            [(8.0, ORANGE, Stroke::NONE), (5.0, ON_ORANGE, Stroke::NONE)],
            "オンの丸と中の丸"
        );
        assert_eq!(
            text_colors(&harness, "Snap"),
            [Color32::from_rgb(0xE6, 0xE8, 0xEE)],
            "文字の色は変わらない"
        );
    }

    #[test]
    fn r2_the_mark_colors_stay_on_hover_and_press_and_focus_adds_a_white_frame() {
        for on in [false, true] {
            let fill = if on { ORANGE } else { OFF };
            let mut harness = marks_screen(Marks {
                checked: on,
                selected: on,
                ..Marks::default()
            });
            for (role, label) in [(Role::CheckBox, "Snap"), (Role::RadioButton, "All")] {
                let (row, mark) = row_and_mark(&harness, role, label);
                let what = |state: &str| format!("{label} {state} (オン: {on})");
                let look = |harness: &Harness<'_, Marks>| -> (Color32, Stroke) {
                    if role == Role::CheckBox {
                        let frames = fills_and_strokes(harness, mark);
                        assert_eq!(frames.len(), 1, "{label}: {frames:?}");
                        frames[0]
                    } else {
                        let circle = circles_at(harness, mark.center())[0];
                        (circle.1, circle.2)
                    }
                };

                harness.hover_at(row.center());
                harness.run();
                assert_eq!(look(&harness), (fill, Stroke::NONE), "{}", what("ホバー"));

                press(&mut harness, row.center());
                assert_eq!(look(&harness), (fill, WHITE_FRAME), "{}", what("押下"));
                release_outside(&mut harness);

                harness.get_by_role_and_label(role, label).focus();
                harness.run();
                assert_eq!(
                    look(&harness),
                    (fill, WHITE_FRAME),
                    "{}",
                    what("フォーカス")
                );
                harness.key_press(egui::Key::Escape);
                harness.run();
                assert_eq!(look(&harness), (fill, Stroke::NONE), "{}", what("通常"));
            }
        }
    }

    #[test]
    fn r2_disabled_marks_are_faded_once_and_do_not_respond() {
        // 部品だけが無効のときと、親の `Ui` が無効のとき
        for (disabled, parent_disabled) in [(true, false), (false, true)] {
            for on in [false, true] {
                let what = format!("部品 {disabled}、親 {parent_disabled}、オン {on}");
                let fill = if on { ORANGE_DISABLED } else { OFF_DISABLED };
                let mut harness = marks_screen(Marks {
                    checked: on,
                    selected: on,
                    disabled,
                    parent_disabled,
                });
                let (_, mark) = row_and_mark(&harness, Role::CheckBox, "Snap");
                let (_, radio_mark) = row_and_mark(&harness, Role::RadioButton, "All");
                assert_eq!(
                    fills_and_strokes(&harness, mark),
                    [(fill, Stroke::NONE)],
                    "{what}"
                );
                assert_eq!(
                    circles_at(&harness, radio_mark.center())[0].1,
                    fill,
                    "{what}"
                );
                if on {
                    let faded = Color32::from_rgba_premultiplied(10, 11, 14, 128);
                    assert_eq!(
                        lines_in(&harness, mark),
                        [(check_line(mark), faded)],
                        "{what}"
                    );
                    assert_eq!(
                        circles_at(&harness, radio_mark.center())[1].1,
                        faded,
                        "{what}"
                    );
                }
                for role_label in [(Role::CheckBox, "Snap"), (Role::RadioButton, "All")] {
                    let node = harness.get_by_role_and_label(role_label.0, role_label.1);
                    assert!(node.accesskit_node().is_disabled(), "{what}");
                }
                click(&mut harness, mark.center());
                click(&mut harness, radio_mark.center());
                assert_eq!(
                    (harness.state().checked, harness.state().selected),
                    (on, on),
                    "{what}: 押しても変わらない"
                );
            }
        }
    }

    // ---- 入力欄 ----

    #[test]
    fn the_text_of_a_field_is_at_the_vertical_center() {
        let harness = screen(
            |ui, text: &mut String| {
                let label = ui.label("Name");
                theme::with_row_height(ui, 40.0, |ui| {
                    ui.add(theme::text_field(text)).labelled_by(label.id)
                });
                let _ = ui.button("Next");
            },
            "Agj".to_string(),
        );
        let rect = harness.get_by_role(Role::TextInput).rect();
        assert_eq!(rect.height(), 40.0, "欄の高さ");
        let painted = texts(&harness, "Agj");
        assert_eq!(painted.len(), 1);
        let center = painted[0].pos.y + painted[0].galley.size().y / 2.0;
        assert!(
            (center - rect.center().y).abs() <= 1.0,
            "文字の中心 {center}、欄の中心 {}",
            rect.center().y
        );
        // 高さは `with_row_height` の中の部品だけに効く (ほかの部品は全体の Style の 32 px)
        assert!(rect_of(&harness, Role::Button, "Next").height() < 40.0);
    }

    // ---- ツールチップと省略するラベル ----

    #[test]
    fn r10_the_hover_texts_use_12_px() {
        for enabled in [true, false] {
            let mut harness = screen(
                move |ui, _: &mut ()| {
                    let response = ui.add_enabled(enabled, egui::Button::new("Go"));
                    let response = theme::hover_text(response, "Hint");
                    theme::disabled_hover_text(response, "Reason");
                },
                (),
            );
            let rect = rect_of(&harness, Role::Button, "Go");
            hover_and_wait(&mut harness, rect.center());
            let (shown, hidden) = if enabled {
                ("Hint", "Reason")
            } else {
                ("Reason", "Hint")
            };
            assert_eq!(count_of_size(&harness, shown, 12.0), 1, "有効 {enabled}");
            assert_eq!(texts(&harness, hidden).len(), 0, "有効 {enabled}");
            // 読み上げの説明は `on_hover_text` だけが付ける (無効の部品の理由には付けない)
            let node = harness.get_by_role_and_label(Role::Button, "Go");
            assert_eq!(
                node.accesskit_node().description(),
                Some("Hint".to_string())
            );
        }
    }

    const LONG: &str = "Split into one hundred and twenty three notes";

    fn label_screen(width: f32) -> Harness<'static, f32> {
        screen(
            |ui, width: &mut f32| {
                let layout = Layout::left_to_right(Align::Center);
                ui.allocate_ui_with_layout(vec2(*width, 20.0), layout, |ui| {
                    theme::truncated_label(ui, RichText::new(LONG));
                });
            },
            width,
        )
    }

    #[test]
    fn r10_a_truncated_label_shows_the_full_text_at_12_px_only_when_elided() {
        // 折り返さないときの文の幅
        let full = label_screen(600.0).get_by_role(Role::Label).rect().width();
        for (width, elided) in [(full, false), (full - 1.0, true)] {
            let mut harness = label_screen(width);
            let node = harness.get_by_role(Role::Label);
            let rect = node.rect();
            assert_eq!(
                node.accesskit_node().value(),
                Some(LONG.to_string()),
                "幅 {width}: 読み上げは全文"
            );
            assert!(rect.width() <= width, "幅 {width}: {rect:?}");
            hover_and_wait(&mut harness, rect.center());
            assert_eq!(
                count_of_size(&harness, LONG, 12.0),
                usize::from(elided),
                "幅 {width}: 吹き出し"
            );
            assert_eq!(
                texts(&harness, LONG).len(),
                1 + usize::from(elided),
                "幅 {width}: ラベルと吹き出しのほかに描かない"
            );
            // 吹き出しもラベルなので、同じ領域のものを調べる
            let node = harness
                .query_all_by_role(Role::Label)
                .find(|node| node.rect() == rect);
            let node = node.expect("ラベルがある");
            assert_eq!(
                node.accesskit_node().description(),
                elided.then(|| LONG.to_string()),
                "幅 {width}: 読み上げの説明"
            );
        }
    }

    /// 句点で終わる元の文。
    const SENTENCE: &str = "Split into one hundred and twenty three notes。";

    /// `SENTENCE` を幅 `width` のラベルで描く画面。 `reason` があれば、部品を無効にする。
    /// egui の既定の書体には「。」がないので、足りない文字を許す (確かめるのは文字の形でなく、文の中身)。
    fn sentence_screen(width: f32, reason: Option<&'static str>) -> Harness<'static, ()> {
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(move |ui| {
                if reason.is_some() {
                    ui.disable();
                }
                let layout = Layout::left_to_right(Align::Center);
                ui.allocate_ui_with_layout(vec2(width, 20.0), layout, |ui| {
                    theme::truncated_label_with_reason(ui, RichText::new(SENTENCE), reason);
                });
                // 画面の地の塗りが、部品の領域と重ならないようにする
                ui.allocate_space(vec2(300.0, 100.0));
            });
        theme::apply(&harness.ctx);
        harness.run();
        harness
    }

    #[test]
    fn j24_the_hover_of_an_elided_label_keeps_the_period_of_the_source_text() {
        for (reason, shown) in [
            (None, SENTENCE.to_string()),
            (Some("Reason"), format!("{SENTENCE}\nReason")),
        ] {
            let full = sentence_screen(600.0, reason)
                .get_by_role(Role::Label)
                .rect()
                .width();
            let mut harness = sentence_screen(full - 1.0, reason);
            let pos = harness.get_by_role(Role::Label).rect().center();
            hover_and_wait(&mut harness, pos);
            assert_eq!(count_of_size(&harness, &shown, 12.0), 1, "{reason:?}");
        }
    }
}
