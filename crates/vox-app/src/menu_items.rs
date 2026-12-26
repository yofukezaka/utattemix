//! メニューの項目の部品。 メニューごとの組み立て (`app/menu.rs`) が、項目の種類 (押せる項目、無効の項目、
//! 開けるサブメニュー、チェック付きの項目、ラジオの項目) ごとに 1 つずつ呼ぶ。 項目の読み上げの名前は、
//! ショートカットの表記を含めない項目の名前とする。

use eframe::egui::{self, Atom, IdSalt, Painter, Rect, Response, RichText, Stroke, Ui, Vec2};

use crate::widgets::{self, MarkLook};
use crate::{menu_style, theme};

/// 押せる項目。 押されたら、メニューを閉じて `true` を返す。 `enabled` が偽なら押せない。
/// `shortcut` があれば、右端にその表記を出す (読み上げの名前には含めない)。
pub fn item(ui: &mut egui::Ui, label: &str, enabled: bool, shortcut: Option<String>) -> bool {
    item_with_hint(ui, label, enabled, shortcut, None)
}

/// `item` と同じ項目に、選べない理由のホバーの文を足したもの。 `disabled_hint` は、項目が無効で、ポインターを
/// 重ねたときだけ出る。
pub fn item_with_hint(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    shortcut: Option<String>,
    disabled_hint: Option<&str>,
) -> bool {
    let mut button = egui::Button::new(label);
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(RichText::new(shortcut).size(theme::SMALL_TEXT_SIZE));
    }
    let mut response = ui.add_enabled(enabled, button);
    // ショートカットの文字を含めず、項目の名前だけを読み上げの名前にする
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label));
    if let Some(hint) = disabled_hint {
        response = theme::disabled_hover_text(response, hint);
    }
    if response.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// 常に無効の項目。 押しても何も起きない。
pub fn disabled_item(ui: &mut egui::Ui, label: &str) {
    ui.add_enabled(false, egui::Button::new(label));
}

/// 開けるサブメニューを持つ項目。 `children` は、サブメニューの中の項目の (名前, 有効か) で、上から並べる。
/// 押された子の項目の番号を返す (押された項目は、メニューを閉じる)。
pub fn submenu(ui: &mut egui::Ui, label: &str, children: &[(&str, bool)]) -> Option<usize> {
    let mut chosen = None;
    menu_style::submenu_button(ui, label, |ui| {
        for (index, (child, enabled)) in children.iter().enumerate() {
            if item(ui, child, *enabled, None) {
                chosen = Some(index);
            }
        }
    });
    chosen
}

/// サブメニューの中の 1 つの行。
pub enum SubmenuEntry<'a> {
    /// 押せる項目。 (名前, 有効か)。
    Item(&'a str, bool),
    /// 区切り線。
    Separator,
}

/// 開けるサブメニューを持つ項目。 `entries` は、サブメニューの中の項目と区切り線で、上から並べる。
/// 押された項目の `entries` の中の番号を返す (押された項目は、メニューを閉じる)。
pub fn submenu_entries(
    ui: &mut egui::Ui,
    label: &str,
    entries: &[SubmenuEntry<'_>],
) -> Option<usize> {
    let mut chosen = None;
    menu_style::submenu_button(ui, label, |ui| {
        for (index, entry) in entries.iter().enumerate() {
            match entry {
                SubmenuEntry::Item(child, enabled) => {
                    if item(ui, child, *enabled, None) {
                        chosen = Some(index);
                    }
                }
                SubmenuEntry::Separator => menu_style::separator(ui),
            }
        }
    });
    chosen
}

/// チェック付きの項目。 `checked` が真ならチェックを付けて描く。 押されたら `true` を返す (値の切り替えは呼び出し側が行う。
/// 選んでいる方にチェックを付ける項目では、選んでいる項目を押しても、呼び出し側がそのまま選び続ける)。
/// `enabled` が偽なら押せない。
pub fn check_item(ui: &mut egui::Ui, label: &str, enabled: bool, checked: bool) -> bool {
    let response = mark_item(ui, label, enabled, |painter, rect, look| {
        widgets::paint_check_mark(painter, rect, checked, look);
    });
    response.widget_info(|| {
        let role = egui::accesskit::Role::CheckBox;
        egui::WidgetInfo::selected(role, response.enabled(), checked, label)
    });
    response.clicked()
}

/// ラジオの項目。 `selected` が真なら選んでいる印を付けて描く。 押されたら、メニューを閉じて `true` を返す
/// (選んでいる項目を押しても `true` で、呼び出し側がそのまま選び続ける)。 `enabled` が偽なら押せない。
pub fn radio_item(ui: &mut egui::Ui, label: &str, enabled: bool, selected: bool) -> bool {
    let response = mark_item(ui, label, enabled, |painter, rect, look| {
        widgets::paint_radio_mark(painter, rect, selected, look);
    });
    response.widget_info(|| {
        let role = egui::accesskit::Role::RadioButton;
        egui::WidgetInfo::selected(role, response.enabled(), selected, label)
    });
    if response.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// 左の余白の先に、16x16 の印を持つ項目。 `paint` が印を描く。
fn mark_item(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    paint: impl FnOnce(&Painter, Rect, MarkLook),
) -> Response {
    let mark = IdSalt::new("menu_mark");
    let button = egui::Button::new((Atom::custom(mark, Vec2::splat(widgets::MARK_SIZE)), label));
    // 印を部品と同じ `Ui` で描くので、無効のときの薄れも印に効く
    ui.add_enabled(enabled, |ui: &mut Ui| {
        let shown = button.atom_ui(ui);
        let area = shown.rect(mark);
        let response = shown.response;
        if let Some(area) = area {
            // 項目の背景と見分けられるように、押している間とフォーカスがある間のオフの印は暗くする
            let off_fill = if widgets::is_pressed_or_focused(&response) {
                theme::BORDER
            } else {
                theme::CONTROL_PRESSED
            };
            let look = MarkLook {
                off_fill,
                line_width: ui.style().interact(&response).fg_stroke.width,
                outline: Stroke::NONE,
            };
            let area = Rect::from_center_size(area.center(), Vec2::splat(widgets::MARK_SIZE));
            paint(ui.painter(), area, look);
        }
        response
    })
}
