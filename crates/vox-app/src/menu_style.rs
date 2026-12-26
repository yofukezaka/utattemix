//! メニューバー、メニュー、サブメニュー、右クリックのメニュー、ドロップダウンの一覧の、枠と項目。
//!
//! 枠の余白・角・影と項目の寸法は、全体の Style に頼らず、ここの Style (`popup_style`) で持つ。 全体の Style の
//! `menu_margin` と `menu_corner_radius` は、ツールチップの枠も読むためである。 項目の部品 (押せる項目、チェック、
//! ラジオ) は `menu_items.rs` が持つ。

use eframe::egui::containers::menu::{MenuConfig, MenuState, SubMenu};
use eframe::egui::epaint::Shadow;
use eframe::egui::style::StyleModifier;
use eframe::egui::{
    Button, Color32, ComboBox, CornerRadius, Frame, Label, Margin, MenuBar, Popup, Rect, Response,
    RichText, Separator, Shape, Stroke, Style, Ui, Vec2, vec2,
};

use crate::{theme, widgets};

/// 項目の高さと、左右の余白と、角 (px)。
const ITEM_HEIGHT: f32 = 28.0;
const ITEM_PADDING: f32 = 8.0;
const ITEM_CORNER_RADIUS: u8 = 14;
/// 枠の余白と、角 (px)。
const FRAME_MARGIN: i8 = 4;
const FRAME_CORNER_RADIUS: u8 = 18;
/// 枠の下の影。
const FRAME_SHADOW: Shadow = Shadow {
    offset: [0, 8],
    blur: 16,
    spread: 0,
    color: Color32::from_black_alpha(90),
};
/// メニューバーの見出しの高さと、左右の余白と、角 (px)。
const HEADER_HEIGHT: f32 = 28.0;
const HEADER_PADDING: f32 = 6.0;
const HEADER_CORNER_RADIUS: u8 = 18;
/// 区切り線の太さと、上下の余白 (px)。
const SEPARATOR_WIDTH: f32 = 1.0;
const SEPARATOR_MARGIN: f32 = 4.0;
/// 一覧の中の見出しの、左右と上下の余白 (px)。
const HEADING_MARGIN: Margin = Margin::symmetric(8, 4);

/// メニューと一覧の枠と項目の Style。 メニューの設定 (`MenuConfig`)、`Popup`、`ComboBox::popup_style` に渡す。
pub fn popup_style(style: &mut Style) {
    flat_items(style, ITEM_CORNER_RADIUS);
    let spacing = &mut style.spacing;
    spacing.menu_margin = Margin::same(FRAME_MARGIN);
    spacing.interact_size.y = ITEM_HEIGHT;
    spacing.button_padding = vec2(ITEM_PADDING, 0.0);
    spacing.item_spacing.y = 0.0;
    spacing.icon_spacing = widgets::MARK_GAP;
    style.visuals.menu_corner_radius = CornerRadius::same(FRAME_CORNER_RADIUS);
    style.visuals.popup_shadow = FRAME_SHADOW;
}

/// メニューバー。 見出しは `bar_button` で置く。 開くメニューとサブメニューは `popup_style` にする。
pub fn show_bar<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    // `MenuBar::ui` は `bar_style` を当てる前に、親の Style で外側の行を作るので、行の高さを先に当てる
    theme::with_style(
        ui,
        |style| style.spacing.interact_size.y = HEADER_HEIGHT,
        |ui| {
            MenuBar::new()
                .style(bar_style)
                .config(MenuConfig::new().style(popup_style))
                .ui(ui, add)
                .inner
        },
    )
}

/// メニューバーの見出し `label` と、押すと開くメニュー。 開いている間、見出しは開いている部品の色にする。
pub fn bar_button<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) {
    // `Popup::menu` が見出しの応答から作る識別子 (`Popup::default_response_id`) と同じ
    let open = Popup::is_id_open(ui.ctx(), ui.next_auto_id().with("popup"));
    with_open_look(ui, open, |ui| {
        ui.menu_button(label, add);
    });
}

/// サブメニューを開く項目 `label`。 開いている間は、ポインターを重ねていても開いている部品の色にする。
pub fn submenu_button(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    // `SubMenuButton::ui` が開いているかを調べるのと同じ識別子
    let id = SubMenu::id_from_widget_id(ui.next_auto_id());
    let open = MenuState::from_ui(ui, |state, _| state.open_item == Some(id));
    with_open_look(ui, open, |ui| {
        ui.menu_button(label, add);
    });
}

/// `add` の間、`open` が真なら、通常と重ねているときの部品の見た目を、開いているときの見た目にする。 開いた直後は
/// ポインターが部品の上にあるので、重ねているときの見た目も替える。
fn with_open_look(ui: &mut Ui, open: bool, add: impl FnOnce(&mut Ui)) {
    theme::with_style(
        ui,
        |style| {
            if open {
                let widgets = &mut style.visuals.widgets;
                widgets.inactive = widgets.open;
                widgets.hovered = widgets.open;
            }
        },
        add,
    );
}

/// 区切り線。 上下に余白を空け、枠の内側の端から端まで引く。
pub fn separator(ui: &mut Ui) {
    ui.add(
        Separator::default()
            .spacing(SEPARATOR_WIDTH + SEPARATOR_MARGIN * 2.0)
            .grow(f32::from(FRAME_MARGIN)),
    );
}

/// ドロップダウンの一覧の枠と項目、右の印を当てる。 項目は `list_item`、見出しは `list_heading` で置く。
pub fn combo_box(combo: ComboBox<'_>) -> ComboBox<'_> {
    combo
        .popup_style(StyleModifier::new(popup_style))
        .icon(|ui, rect, _, _| paint_combo_mark(ui, rect))
}

/// ドロップダウンの右の印。 `rect` の中央の 16x16 の領域に、下向きの三角を描く。
fn paint_combo_mark(ui: &Ui, rect: Rect) {
    let area = Vec2::splat(widgets::MARK_SIZE);
    let triangle = Rect::from_center_size(rect.center(), vec2(area.x * 0.7, area.y * 0.45));
    ui.painter()
        .add(Shape::rotated_triangle(triangle, 0.0, theme::WEAK_TEXT));
}

/// 一覧の項目。 `selected` が真なら選んでいる見た目にする。
pub fn list_item(ui: &mut Ui, selected: bool, enabled: bool, label: &str) -> Response {
    // 選んでいる項目も、フォーカスがある間は押下の色にする。 egui は選択の色を状態の色より優先する
    let id = ui.next_auto_id();
    let focused = ui.memory(|memory| memory.has_focus(id));
    theme::with_style(
        ui,
        |style| {
            if focused {
                style.visuals.selection.bg_fill = theme::CONTROL_PRESSED;
            }
        },
        |ui| ui.add_enabled(enabled, Button::selectable(selected, label)),
    )
}

/// 一覧の中の、押せない見出し。
pub fn list_heading(ui: &mut Ui, text: &str) {
    let text = RichText::new(text)
        .size(theme::SMALL_TEXT_SIZE)
        .color(theme::WEAK_TEXT);
    Frame::new()
        .inner_margin(HEADING_MARGIN)
        .show(ui, |ui| ui.add(Label::new(text).selectable(false)));
}

/// メニューバーの見出しの Style。
fn bar_style(style: &mut Style) {
    flat_items(style, HEADER_CORNER_RADIUS);
    style.spacing.interact_size.y = HEADER_HEIGHT;
    style.spacing.button_padding = vec2(HEADER_PADDING, 0.0);
}

/// 角を `radius` にし、枠線をなくして、通常は塗らないようにする。 ホバーと押下の色は変えない。
fn flat_items(style: &mut Style, radius: u8) {
    let widgets = &mut style.visuals.widgets;
    widgets.noninteractive.corner_radius = CornerRadius::same(radius);
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.corner_radius = CornerRadius::same(radius);
        state.bg_stroke = Stroke::NONE;
    }
    widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
}
