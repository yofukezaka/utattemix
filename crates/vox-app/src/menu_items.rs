//! メニューの項目の部品。 メニューごとの組み立て (`app/menu.rs`) が、項目の種類 (押せる項目、無効の項目、
//! 無効のサブメニュー、チェック付きの項目) ごとに 1 つずつ呼ぶ。 項目の読み上げの名前は、ショートカットの表記を含めない
//! 項目の名前とする。

use eframe::egui;

/// 押せる項目。 押されたら、メニューを閉じて `true` を返す。 `enabled` が偽なら押せない。
/// `shortcut` があれば、右端にその表記を出す (読み上げの名前には含めない)。
pub fn item(ui: &mut egui::Ui, label: &str, enabled: bool, shortcut: Option<String>) -> bool {
    let mut button = egui::Button::new(label);
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(shortcut);
    }
    let response = ui.add_enabled(enabled, button);
    // ショートカットの文字を含めず、項目の名前だけを読み上げの名前にする
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label));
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

/// 常に無効のサブメニューを持つ項目 (サブメニューの矢印は egui が描く)。 無効のため、サブメニューは開かない。
/// `children` は、サブメニューの中の項目の名前 (どれも無効)。
pub fn disabled_submenu(ui: &mut egui::Ui, label: &str, children: &[&str]) {
    ui.add_enabled_ui(false, |ui| {
        ui.menu_button(label, |ui| {
            for child in children {
                disabled_item(ui, child);
            }
        });
    });
}

/// チェック付きの項目。 押して値が変わったら、新しい値を返す。 `enabled` が偽なら押せない。
pub fn check_item(ui: &mut egui::Ui, label: &str, enabled: bool, checked: bool) -> Option<bool> {
    let mut value = checked;
    let response = ui.add_enabled(enabled, egui::Checkbox::new(&mut value, label));
    response.changed().then_some(value)
}
