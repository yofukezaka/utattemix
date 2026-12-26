//! メニューの項目の部品。 メニューごとの組み立て (`app/menu.rs`) が、項目の種類 (押せる項目、無効の項目、
//! 開けるサブメニュー、チェック付きの項目、ラジオの項目) ごとに 1 つずつ呼ぶ。 項目の読み上げの名前は、
//! ショートカットの表記を含めない項目の名前とする。

use eframe::egui;

use crate::theme;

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
        button = button.shortcut_text(shortcut);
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
    ui.menu_button(label, |ui| {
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
    ui.menu_button(label, |ui| {
        for (index, entry) in entries.iter().enumerate() {
            match entry {
                SubmenuEntry::Item(child, enabled) => {
                    if item(ui, child, *enabled, None) {
                        chosen = Some(index);
                    }
                }
                SubmenuEntry::Separator => {
                    ui.separator();
                }
            }
        }
    });
    chosen
}

/// チェック付きの項目。 `checked` が真ならチェックを付けて描く。 押されたら `true` を返す (値の切り替えは呼び出し側が行う。
/// 選んでいる方にチェックを付ける項目では、選んでいる項目を押しても、呼び出し側がそのまま選び続ける)。
/// `enabled` が偽なら押せない。
pub fn check_item(ui: &mut egui::Ui, label: &str, enabled: bool, checked: bool) -> bool {
    let mut value = checked;
    ui.add_enabled(enabled, egui::Checkbox::new(&mut value, label))
        .changed()
}

/// ラジオの項目。 `selected` が真なら選んでいる印を付けて描く。 押されたら、メニューを閉じて `true` を返す
/// (選んでいる項目を押しても `true` で、呼び出し側がそのまま選び続ける)。 `enabled` が偽なら押せない。
pub fn radio_item(ui: &mut egui::Ui, label: &str, enabled: bool, selected: bool) -> bool {
    let response = ui.add_enabled(enabled, egui::RadioButton::new(selected, label));
    if response.clicked() {
        ui.close();
        true
    } else {
        false
    }
}
