//! メニューバー。 8 つのメニューを左から並べ、「ファイル」「編集」「トラック」「設定」の項目を組み立て、
//! 選ばれた項目を実行する。 メニューごとに組み立ての関数 (`file_menu` など) を持つ。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use eframe::egui;
use vox_core::{Command, TrackRole};

use super::VoxApp;
use super::project_flow::Env;
use crate::menu_items;
use crate::panels;
use crate::project_menu::{FileAction, MenuState};
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
use crate::track_list::role_label;

/// 「編集」メニューの項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditAction {
    Undo,
    Redo,
}

/// 「トラック」メニューの項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrackAction {
    /// その役割のトラックを読み込む。 ファイル選択ダイアログは、このフレームの最後に開く。
    Load(TrackRole),
    /// 選んでいるトラックを削除する。
    Delete,
}

/// 「トラック」メニューの、読み込みの項目 (上から) と、区切り線の位置。 `true` の項目の前に区切り線を置く。
const LOAD_ITEMS: [(TrackRole, bool); 4] = [
    (TrackRole::CoverVocal, false),
    (TrackRole::Karaoke, false),
    (TrackRole::OriginalMix, true),
    (TrackRole::OriginalVocal, false),
];

/// メニューバーで選ばれた項目。 実行は `run_menu_outcome` と、ダイアログを出す側 (`show_dialogs`) が行う。
pub(super) struct MenuOutcome {
    open_audio_settings: bool,
    edit_action: Option<EditAction>,
    track_action: Option<TrackAction>,
    file_action: Option<FileAction>,
}

impl MenuOutcome {
    /// 「トラック」の読み込みで選ばれた役割。
    pub(super) fn pending_role(&self) -> Option<TrackRole> {
        match self.track_action {
            Some(TrackAction::Load(role)) => Some(role),
            _ => None,
        }
    }
}

impl VoxApp {
    /// メニューバーを描き、選ばれた項目を返す。 Ctrl+S が押されていれば、「保存」が選ばれたものとして扱う。
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) -> MenuOutcome {
        let mut open_audio_settings = false;
        let mut edit_action = None;
        let mut track_action = None;
        let mut file_action =
            std::mem::take(&mut self.flow.save_shortcut).then_some(FileAction::Save);
        let menu_state = MenuState {
            saving: self.session.is_saving(),
            opening: self.session.is_opening(),
        };
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("ファイル", |ui| {
                    if let Some(action) = self.file_menu(ui, menu_state) {
                        file_action = Some(action);
                    }
                });
                ui.menu_button("編集", |ui| {
                    edit_action = self.edit_menu(ui);
                });
                ui.menu_button("トラック", |ui| {
                    track_action = self.track_menu(ui);
                });
                // 「補正」「再生」「ヘルプ」の中身は、組み直しの次の段階で置く
                ui.menu_button("補正", |_ui| {});
                ui.menu_button("再生", |_ui| {});
                ui.menu_button("表示", |ui| {
                    panels::view_menu_items(
                        ui,
                        &mut [
                            &mut self.track_list_toggle,
                            &mut self.side_pane_toggle,
                            &mut self.status_toggle,
                        ],
                    );
                });
                ui.menu_button("設定", |ui| {
                    open_audio_settings = Self::settings_menu(ui);
                });
                ui.menu_button("ヘルプ", |_ui| {});
            });
        });
        MenuOutcome {
            open_audio_settings,
            edit_action,
            track_action,
            file_action,
        }
    }

    /// 選ばれた項目のうち、メニューバーの直後に実行するもの (オーディオ設定を開く、編集、トラックの削除、ファイル) を、
    /// この順で実行する。 閉じる途中 (`closing`) のフレームでは、ファイルの操作を実行しない。
    pub(super) fn run_menu_outcome(&mut self, outcome: &MenuOutcome, closing: bool, env: Env<'_>) {
        if outcome.open_audio_settings {
            self.audio_settings.open(&mut self.session);
        }
        if let Some(action) = outcome.edit_action {
            self.run_edit_action(action);
        }
        if outcome.track_action == Some(TrackAction::Delete) {
            self.delete_selected_track();
        }
        if let Some(action) = outcome.file_action.filter(|_| !closing) {
            self.run_file_action(action, env);
        }
    }

    /// 「ファイル」メニューの項目を並べ、選ばれた項目を返す。 保存の最中は 4 つとも、開くジョブの最中は
    /// 「新規プロジェクト」と「開く…」を無効にする。 「保存」にだけショートカットの表記を出す。
    fn file_menu(&self, ui: &mut egui::Ui, state: MenuState) -> Option<FileAction> {
        let replaceable = !state.saving && !state.opening;
        let mut action = None;
        if menu_items::item(ui, "新規プロジェクト", replaceable, None) {
            action = Some(FileAction::New);
        }
        if menu_items::item(ui, "開く…", replaceable, None) {
            action = Some(FileAction::Open);
        }
        menu_items::disabled_submenu(ui, "最近使ったプロジェクト", &[]);
        ui.separator();
        let save_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::SaveProject));
        if menu_items::item(ui, "保存", !state.saving, save_shortcut) {
            action = Some(FileAction::Save);
        }
        if menu_items::item(ui, "名前を付けて保存…", !state.saving, None) {
            action = Some(FileAction::SaveAs);
        }
        ui.separator();
        menu_items::disabled_item(ui, "MIX 音源を書き出す…");
        ui.separator();
        if menu_items::item(ui, "終了", true, None) {
            action = Some(FileAction::Quit);
        }
        action
    }

    /// 「編集」メニューの項目を並べ、選ばれた項目を返す。 履歴がないときは「元に戻す」「やり直す」を無効にする。
    /// 音符の項目は常に無効で、押しても何も起きない。
    fn edit_menu(&self, ui: &mut egui::Ui) -> Option<EditAction> {
        let mut action = None;
        let undo_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::Undo));
        if menu_items::item(ui, "元に戻す", self.session.can_undo(), undo_shortcut) {
            action = Some(EditAction::Undo);
        }
        let redo_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::Redo));
        if menu_items::item(ui, "やり直す", self.session.can_redo(), redo_shortcut) {
            action = Some(EditAction::Redo);
        }
        ui.separator();
        for label in [
            "すべての音符を選択",
            "音符を分割",
            "音符を結合",
            "音符を無音化",
        ] {
            menu_items::disabled_item(ui, label);
        }
        ui.separator();
        menu_items::disabled_item(ui, "音符を解析値に戻す");
        action
    }

    /// 「トラック」メニューの項目を並べ、選ばれた項目を返す。 トラックを選んでいないときは「トラックを削除」を無効にする。
    fn track_menu(&self, ui: &mut egui::Ui) -> Option<TrackAction> {
        let mut action = None;
        for (role, separated) in LOAD_ITEMS {
            if separated {
                ui.separator();
            }
            let label = format!("{}を読み込む…", role_label(role));
            if menu_items::item(ui, &label, true, None) {
                action = Some(TrackAction::Load(role));
            }
        }
        ui.separator();
        if menu_items::item(ui, "トラックを削除", self.selected_track.is_some(), None) {
            action = Some(TrackAction::Delete);
        }
        action
    }

    /// 「設定」メニューの項目を並べ、「オーディオ設定…」が選ばれたかを返す。
    fn settings_menu(ui: &mut egui::Ui) -> bool {
        menu_items::item(ui, "オーディオ設定…", true, None)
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
        }
        self.clear_stale_selection();
    }

    /// 選んでいるトラックを削除する。 入力中の欄があれば、先に確定する。
    fn delete_selected_track(&mut self) {
        self.commit_pending_input();
        if let Some(track) = self.selected_track.take() {
            self.session.apply(Command::RemoveTrack { track });
        }
        self.clear_stale_selection();
    }
}
