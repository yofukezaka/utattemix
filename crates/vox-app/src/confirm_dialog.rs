//! モーダルの確認のダイアログ: 未保存の変更の確認 (切り替えの確認も同じ形)、別のプロジェクトへの上書きの確認、書き出し先のファイルの上書きの確認、
//! 最近使ったプロジェクトが見つからないときの確認、手で直した値の上書きの確認。
//! 題の横に閉じるボタン (×) は置かない。 Esc キーは「キャンセル」と同じ。 背景のクリックでは閉じない。

use std::path::Path;

use eframe::egui::{self, Key, Modifiers};

use crate::availability::{Availability, BOTH_STRENGTHS_OFF};
use crate::export_messages::export_overwrite_question;
use crate::messages::{
    DISCARD_UNSAVED_HINT, MANUAL_OVERWRITE_EXPLANATION, MANUAL_OVERWRITE_QUESTION,
    OVERWRITE_EXPORT_HINT, OVERWRITE_PROJECT_HINT, manual_overwrite_all_label,
    manual_overwrite_selected_label, missing_recent_project_question, overwrite_question,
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

/// 手で直した値の上書きの対象。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualOverwriteTarget {
    /// すべての歌ってみたボーカルの音符。
    AllNotes,
    /// 表示対象のトラックで選んでいる音符。
    SelectedNotes,
}

/// 対象ごとの、手で直した値を持つ音符の数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualOverwriteCounts {
    pub all: usize,
    pub selected: usize,
}

/// 手で直した値の上書きの確認で選んだもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualOverwriteChoice {
    Overwrite,
    Cancel,
}

/// 手で直した値の上書きの確認の、中身の幅の上限 (px)。 説明の文をこの幅で折り返す。
const MANUAL_OVERWRITE_WIDTH: f32 = 440.0;

/// 対象の音符が 0 個で押せないときの理由。
const NO_TARGET_NOTES: &str = "対象の音符がありません";

/// Esc が押されていれば、そのイベントを取り出して `true` を返す。
fn escape_pressed(ctx: &egui::Context) -> bool {
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
}

/// `question` と「保存する」「保存しない」「キャンセル」のダイアログ (未保存の変更の確認と、切り替えの確認)。
/// 選ばれたら、その選択を返す。
pub fn unsaved_changes(ctx: &egui::Context, question: &str) -> Option<UnsavedChoice> {
    let mut choice = None;
    theme::show_modal(ctx, egui::Id::unique("unsaved_changes_dialog"), |ui| {
        ui.label(question);
        ui.add_space(theme::DIALOG_BUTTON_GAP);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, "保存する", true).clicked() {
                choice = Some(UnsavedChoice::Save);
            }
            if theme::hover_text(ui.button("保存しない"), DISCARD_UNSAVED_HINT).clicked() {
                choice = Some(UnsavedChoice::Discard);
            }
            if ui.button("キャンセル").clicked() {
                choice = Some(UnsavedChoice::Cancel);
            }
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
        OVERWRITE_PROJECT_HINT,
    )
}

/// `「<ファイル名>」はすでにあります。 上書きしますか？` と「上書きする」「キャンセル」のダイアログ (書き出し先)。
pub fn overwrite_export(ctx: &egui::Context, dest: &Path) -> Option<OverwriteChoice> {
    ask_overwrite(
        ctx,
        egui::Id::unique("overwrite_export_dialog"),
        export_overwrite_question(dest),
        OVERWRITE_EXPORT_HINT,
    )
}

/// `question` と「上書きする」「キャンセル」のダイアログ。 `hint` は「上書きする」のホバーの文。 上書きは元に戻せないので、
/// どちらのボタンも橙にしない。
fn ask_overwrite(
    ctx: &egui::Context,
    id: egui::Id,
    question: String,
    hint: &str,
) -> Option<OverwriteChoice> {
    let mut choice = None;
    theme::show_modal(ctx, id, |ui| {
        ui.label(question);
        ui.add_space(theme::DIALOG_BUTTON_GAP);
        ui.horizontal(|ui| {
            if theme::hover_text(ui.button("上書きする"), hint).clicked() {
                choice = Some(OverwriteChoice::Overwrite);
            }
            if ui.button("キャンセル").clicked() {
                choice = Some(OverwriteChoice::Cancel);
            }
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
    theme::show_modal(
        ctx,
        egui::Id::unique("missing_recent_project_dialog"),
        |ui| {
            ui.label(missing_recent_project_question(path));
            ui.add_space(theme::DIALOG_BUTTON_GAP);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "一覧から消す", true).clicked() {
                    choice = Some(MissingRecentChoice::Remove);
                }
                if ui.button("残す").clicked() {
                    choice = Some(MissingRecentChoice::Keep);
                }
            });
        },
    );
    if choice.is_none() && escape_pressed(ctx) {
        choice = Some(MissingRecentChoice::Keep);
    }
    choice
}

/// 題、説明、2 つの対象 (ラジオボタン) と「消して補正する」「キャンセル」のダイアログ。 対象のラジオボタンは `target` を
/// 書き換える。 数が 0 個の対象は選べない。 `all_strengths_off` (ガイドの 2 つの強さが両方とも `しない`) のときは、その強さで
/// 補正する `すべての音符` も選べない。 選ばれている対象が選べないときは、対象を移さず「消して補正する」を押せなくする
/// (黙って移すと、消す範囲が広がる)。
pub fn manual_overwrite(
    ctx: &egui::Context,
    target: &mut ManualOverwriteTarget,
    counts: ManualOverwriteCounts,
    all_strengths_off: bool,
) -> Option<ManualOverwriteChoice> {
    let mut choice = None;
    theme::show_modal(ctx, egui::Id::unique("manual_overwrite_dialog"), |ui| {
        ui.set_max_width(MANUAL_OVERWRITE_WIDTH);
        ui.label(MANUAL_OVERWRITE_QUESTION);
        ui.add_space(8.0);
        ui.label(MANUAL_OVERWRITE_EXPLANATION);
        ui.add_space(8.0);
        // 対象 `value` (手で直した音符が `count` 個) を使えるか。 対象がないときの理由を先に出す
        let target_availability = |value: ManualOverwriteTarget, count: usize| {
            let blocked = all_strengths_off && value == ManualOverwriteTarget::AllNotes;
            Availability::when(count > 0 && !blocked, || {
                Some(if count == 0 {
                    NO_TARGET_NOTES
                } else {
                    BOTH_STRENGTHS_OFF
                })
            })
        };
        for (value, count, label) in [
            (
                ManualOverwriteTarget::AllNotes,
                counts.all,
                manual_overwrite_all_label(counts.all),
            ),
            (
                ManualOverwriteTarget::SelectedNotes,
                counts.selected,
                manual_overwrite_selected_label(counts.selected),
            ),
        ] {
            let availability = target_availability(value, count);
            let response = theme::radio(ui, *target == value, &label, availability.enabled());
            if theme::hints(response, None, availability.reason()).clicked() {
                *target = value;
            }
        }
        ui.add_space(theme::DIALOG_BUTTON_GAP);
        let chosen_count = match *target {
            ManualOverwriteTarget::AllNotes => counts.all,
            ManualOverwriteTarget::SelectedNotes => counts.selected,
        };
        ui.horizontal(|ui| {
            let availability = target_availability(*target, chosen_count);
            let response = theme::primary_button(ui, "消して補正する", availability.enabled());
            if theme::hints(response, None, availability.reason()).clicked() {
                choice = Some(ManualOverwriteChoice::Overwrite);
            }
            if ui.button("キャンセル").clicked() {
                choice = Some(ManualOverwriteChoice::Cancel);
            }
        });
    });
    if choice.is_none() && escape_pressed(ctx) {
        choice = Some(ManualOverwriteChoice::Cancel);
    }
    choice
}
