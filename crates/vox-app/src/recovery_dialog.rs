//! 復旧の提案のダイアログ。 異常終了で残った自動保存のセッションを 1 つずつ提案し、「復旧する」か「破棄する」を選ばせる。
//! モーダルで、題の横に閉じるボタン (×) は置かない。 Esc キーと背景のクリックでは閉じない (選ばずにウィンドウを
//! 閉じると、そのセッションは決めないまま残る)。

use eframe::egui;
use vox_core::LeftoverSession;

use crate::messages::{RECOVERY_QUESTION, recovery_project_line, recovery_saved_at_line};
use crate::theme;

/// 提案で選んだもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryChoice {
    Recover,
    Discard,
}

/// 提案のダイアログを描く。 `offset_seconds` は、自動保存した日時をローカル時刻にする時差 (秒)。
/// 選ばれたら、その選択を返す。
pub fn show(
    ctx: &egui::Context,
    leftover: &LeftoverSession,
    offset_seconds: i32,
) -> Option<RecoveryChoice> {
    let mut choice = None;
    theme::show_modal(ctx, egui::Id::unique("recovery_proposal_dialog"), |ui| {
        ui.label(RECOVERY_QUESTION);
        ui.label(recovery_saved_at_line(leftover.saved_at, offset_seconds));
        ui.label(recovery_project_line(leftover.project_path.as_deref()));
        ui.add_space(theme::DIALOG_BUTTON_GAP);
        theme::with_roomy_buttons(ui, |ui| {
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "復旧する", true).clicked() {
                    choice = Some(RecoveryChoice::Recover);
                }
                if ui.button("破棄する").clicked() {
                    choice = Some(RecoveryChoice::Discard);
                }
            });
        });
    });
    choice
}
