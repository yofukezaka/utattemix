//! モーダルの確認のダイアログ: 未保存の変更の確認と、別のプロジェクトへの上書きの確認。
//! 題の横に閉じるボタン (×) は置かない。 Esc キーは「キャンセル」と同じ。 背景のクリックでは閉じない。

use std::path::Path;

use eframe::egui::{self, Key, Modifiers};

use crate::messages::{UNSAVED_CHANGES_QUESTION, overwrite_question};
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
    let mut choice = None;
    egui::Modal::new(egui::Id::unique("overwrite_dialog")).show(ctx, |ui| {
        ui.label(overwrite_question(path));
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
