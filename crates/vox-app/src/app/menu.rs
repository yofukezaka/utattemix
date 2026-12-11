//! メニューバー。 「ファイル」「編集」「表示」「設定」のメニューを組み立て、選ばれた項目を実行する。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use eframe::egui;
use vox_core::{Command, TrackRole};

use super::VoxApp;
use super::project_flow::Env;
use crate::panels;
use crate::project_menu::{self, FileAction, MenuState};
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
use crate::track_list::ROLE_LABELS;

/// 「編集」メニューの項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditAction {
    Undo,
    Redo,
    DeleteTrack,
}

/// メニューバーで選ばれた項目。 実行は `run_menu_outcome` と、ダイアログを出す側 (`show_dialogs`) が行う。
pub(super) struct MenuOutcome {
    /// 「音声を読み込む」で選ばれた役割。 ファイル選択ダイアログは、このフレームの最後に開く。
    pub(super) pending_role: Option<TrackRole>,
    open_audio_settings: bool,
    edit_action: Option<EditAction>,
    file_action: Option<FileAction>,
}

impl VoxApp {
    /// メニューバーを描き、選ばれた項目を返す。 Ctrl+S が押されていれば、「プロジェクトを保存」が選ばれたものとして扱う。
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) -> MenuOutcome {
        let mut pending_role = None;
        let mut open_audio_settings = false;
        let mut edit_action = None;
        let mut file_action =
            std::mem::take(&mut self.flow.save_shortcut).then_some(FileAction::Save);
        let menu_state = MenuState {
            saving: self.session.is_saving(),
            opening: self.session.is_opening(),
        };
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("ファイル", |ui| {
                    if let Some(action) = project_menu::items(ui, menu_state) {
                        file_action = Some(action);
                    }
                    ui.menu_button("音声を読み込む", |ui| {
                        for (label, role) in ROLE_LABELS {
                            if ui.button(label).clicked() {
                                pending_role = Some(role);
                                ui.close();
                            }
                        }
                    });
                });
                ui.menu_button("編集", |ui| {
                    edit_action = self.edit_menu_items(ui);
                });
                ui.menu_button("表示", |ui| {
                    panels::view_menu_items(
                        ui,
                        &mut [
                            &mut self.toolbar_toggle,
                            &mut self.track_list_toggle,
                            &mut self.inspector_toggle,
                            &mut self.transport_toggle,
                            &mut self.status_toggle,
                        ],
                    );
                });
                ui.menu_button("設定", |ui| {
                    if ui.button("オーディオ設定").clicked() {
                        open_audio_settings = true;
                        ui.close();
                    }
                });
            });
        });
        MenuOutcome {
            pending_role,
            open_audio_settings,
            edit_action,
            file_action,
        }
    }

    /// 選ばれた項目のうち、メニューバーの直後に実行するもの (オーディオ設定を開く、編集、ファイル) を、この順で
    /// 実行する。 閉じる途中 (`closing`) のフレームでは、ファイルの操作を実行しない。
    pub(super) fn run_menu_outcome(&mut self, outcome: &MenuOutcome, closing: bool, env: Env<'_>) {
        if outcome.open_audio_settings {
            self.audio_settings.open(&mut self.session);
        }
        if let Some(action) = outcome.edit_action {
            self.run_edit_action(action);
        }
        if let Some(action) = outcome.file_action.filter(|_| !closing) {
            self.run_file_action(action, env);
        }
    }

    /// 「編集」メニューの項目を並べ、選ばれた項目を返す。 履歴がないときは「元に戻す」「やり直す」を、
    /// トラックを選んでいないときは「トラックを削除」を無効にする。
    fn edit_menu_items(&self, ui: &mut egui::Ui) -> Option<EditAction> {
        let mut action = None;
        let items = [
            (
                "元に戻す",
                ShortcutTable::menu_text(ShortcutAction::Undo),
                self.session.can_undo(),
                EditAction::Undo,
            ),
            (
                "やり直す",
                ShortcutTable::menu_text(ShortcutAction::Redo),
                self.session.can_redo(),
                EditAction::Redo,
            ),
        ];
        for (label, shortcut, enabled, item_action) in items {
            let response =
                ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(shortcut));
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
        if ui
            .add_enabled(
                self.selected_track.is_some(),
                egui::Button::new("トラックを削除"),
            )
            .clicked()
        {
            action = Some(EditAction::DeleteTrack);
            ui.close();
        }
        action
    }

    /// 再生中なら一時停止し、そうでなければ再生する。
    /// ツールバーの再生のボタンと、Space が呼ぶ。
    pub(super) fn toggle_play_pause(&mut self) {
        if self.session.is_playing() {
            self.session.pause();
        } else {
            self.session.play();
        }
    }

    /// 「編集」の操作を行う。 入力中の欄があれば、先に確定する。
    pub(super) fn run_edit_action(&mut self, action: EditAction) {
        self.commit_pending_input();
        match action {
            EditAction::Undo => {
                self.session.undo();
            }
            EditAction::Redo => {
                self.session.redo();
            }
            EditAction::DeleteTrack => {
                if let Some(track) = self.selected_track.take() {
                    self.session.apply(Command::RemoveTrack { track });
                }
            }
        }
        self.clear_stale_selection();
    }
}
