//! モーダルの確認のダイアログ: 未保存の変更の確認、別のプロジェクトへの上書きの確認、書き出し先のファイルの上書きの確認、
//! 最近使ったプロジェクトが見つからないときの確認。
//! 題の横に閉じるボタン (×) は置かない。 Esc キーは「キャンセル」と同じ。 背景のクリックでは閉じない。

use std::path::Path;

use eframe::egui::{self, Key, Modifiers};

use crate::export_messages::export_overwrite_question;
use crate::messages::{
    UNSAVED_CHANGES_QUESTION, missing_recent_project_question, overwrite_question,
};
use crate::theme;

/// 未保存の変更の確認で選んだもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    Save,
    Discard,
    Cancel,
}

/// 上書きの確認で選んだもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwriteChoice {
    Overwrite,
    Cancel,
}

/// 最近使ったプロジェクトが見つからないときの確認で選んだもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingRecentChoice {
    /// 一覧から消す。
    Remove,
    /// 一覧に残す。
    Keep,
}

/// Esc が押されていれば、そのイベントを取り出して `true` を返す。
fn escape_pressed(ctx: &egui::Context) -> bool {
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
}

/// `変更を保存しますか?` と「保存する」「保存しない」「キャンセル」のダイアログ。 選ばれたら、その選択を返す。
pub fn unsaved_changes(ctx: &egui::Context) -> Option<UnsavedChoice> {
    let mut choice = None;
    egui::Modal::new(egui::Id::unique("unsaved_changes_dialog")).show(ctx, |ui| {
        ui.label(UNSAVED_CHANGES_QUESTION);
        ui.add_space(8.0);
        theme::with_roomy_buttons(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("保存する").clicked() {
                    choice = Some(UnsavedChoice::Save);
                }
                if ui.button("保存しない").clicked() {
                    choice = Some(UnsavedChoice::Discard);
                }
                if ui.button("キャンセル").clicked() {
                    choice = Some(UnsavedChoice::Cancel);
                }
            });
        });
    });
    if choice.is_none() && escape_pressed(ctx) {
        choice = Some(UnsavedChoice::Cancel);
    }
    choice
}

/// `「<パス>」には別のプロジェクトがあります。上書きしますか?` と「上書きする」「キャンセル」のダイアログ。
pub fn overwrite(ctx: &egui::Context, path: &Path) -> Option<OverwriteChoice> {
    ask_overwrite(
        ctx,
        egui::Id::unique("overwrite_dialog"),
        overwrite_question(path),
    )
}

/// `「<ファイル名>」はすでにあります。 上書きしますか？` と「上書きする」「キャンセル」のダイアログ (書き出し先)。
pub fn overwrite_export(ctx: &egui::Context, dest: &Path) -> Option<OverwriteChoice> {
    ask_overwrite(
        ctx,
        egui::Id::unique("overwrite_export_dialog"),
        export_overwrite_question(dest),
    )
}

/// `question` と「上書きする」「キャンセル」のダイアログ。
fn ask_overwrite(ctx: &egui::Context, id: egui::Id, question: String) -> Option<OverwriteChoice> {
    let mut choice = None;
    egui::Modal::new(id).show(ctx, |ui| {
        ui.label(question);
        ui.add_space(8.0);
        theme::with_roomy_buttons(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("上書きする").clicked() {
                    choice = Some(OverwriteChoice::Overwrite);
                }
                if ui.button("キャンセル").clicked() {
                    choice = Some(OverwriteChoice::Cancel);
                }
            });
        });
    });
    if choice.is_none() && escape_pressed(ctx) {
        choice = Some(OverwriteChoice::Cancel);
    }
    choice
}

/// `「<パス>」が見つかりません。 …一覧から消しますか？` と「一覧から消す」「残す」のダイアログ。 Esc は「残す」と同じ。
pub fn missing_recent_project(ctx: &egui::Context, path: &Path) -> Option<MissingRecentChoice> {
    let mut choice = None;
    egui::Modal::new(egui::Id::unique("missing_recent_project_dialog")).show(ctx, |ui| {
        ui.label(missing_recent_project_question(path));
        ui.add_space(8.0);
        theme::with_roomy_buttons(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("一覧から消す").clicked() {
                    choice = Some(MissingRecentChoice::Remove);
                }
                if ui.button("残す").clicked() {
                    choice = Some(MissingRecentChoice::Keep);
                }
            });
        });
    });
    if choice.is_none() && escape_pressed(ctx) {
        choice = Some(MissingRecentChoice::Keep);
    }
    choice
}
