//! 「ファイル」メニューのプロジェクトの項目。

use eframe::egui;

use crate::shortcut_table::{ShortcutAction, ShortcutTable};

/// 「ファイル」メニューのプロジェクトの操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    New,
    Open,
    Save,
    SaveAs,
}

/// どの項目を無効にするか。 保存の最中は 4 つとも、開くジョブの最中は「新規プロジェクト」と「プロジェクトを開く」を無効にする。
#[derive(Debug, Clone, Copy)]
pub struct MenuState {
    pub saving: bool,
    pub opening: bool,
}

/// プロジェクトの 4 項目を並べ、選ばれた項目を返す。 項目のあとに区切り線を置く。
pub fn items(ui: &mut egui::Ui, state: MenuState) -> Option<FileAction> {
    let busy_replace = state.saving || state.opening;
    let rows = [
        ("新規プロジェクト", None, !busy_replace, FileAction::New),
        ("プロジェクトを開く", None, !busy_replace, FileAction::Open),
        (
            "プロジェクトを保存",
            Some(ShortcutTable::menu_text(ShortcutAction::SaveProject)),
            !state.saving,
            FileAction::Save,
        ),
        ("名前を付けて保存", None, !state.saving, FileAction::SaveAs),
    ];
    let mut action = None;
    for (label, shortcut, enabled, item_action) in rows {
        let mut button = egui::Button::new(label);
        if let Some(shortcut) = shortcut {
            button = button.shortcut_text(shortcut);
        }
        let response = ui.add_enabled(enabled, button);
        // ショートカットの文字を含めず、項目の名前だけを読み上げの名前にする
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label)
        });
        if response.clicked() {
            action = Some(item_action);
            ui.close();
        }
    }
    ui.separator();
    action
}
