//! 「使い方」ウィンドウ。 `usage_text::USAGE` の見出し、段落、箇条書きを、上から順に出す。

use eframe::egui;

use crate::help_frame::{self, HelpFrame};
use crate::theme;
use crate::usage_text::{USAGE, UsageBlock};

/// ウィンドウの題。
const TITLE: &str = "使い方";
/// 箇条書きの印の列の幅 (px)。 文は、この幅だけ字下げする。
const BULLET_COLUMN_WIDTH: f32 = 16.0;
/// 見出しの前に足す余白 (px)。
const GROUP_GAP: f32 = 8.0;

/// ウィンドウの表示状態。
pub struct UsageWindow {
    frame: HelpFrame,
}

impl Default for UsageWindow {
    fn default() -> Self {
        Self {
            frame: HelpFrame::new(TITLE),
        }
    }
}

impl UsageWindow {
    /// 「ヘルプ」>「使い方」を選んだとき。 すでに開いていれば、前に出す。
    pub fn open(&mut self, ctx: &egui::Context) {
        self.frame.open(ctx);
    }

    /// ウィンドウを描く。 閉じていれば何もしない。
    pub fn show(&mut self, ctx: &egui::Context) {
        self.frame.show_scrolling(ctx, show_contents);
    }
}

/// 使い方の全文を描く。
fn show_contents(ui: &mut egui::Ui) {
    for (index, block) in USAGE.iter().enumerate() {
        match *block {
            UsageBlock::Heading(text) => {
                if index > 0 {
                    ui.add_space(GROUP_GAP);
                }
                help_frame::heading(ui, text);
            }
            UsageBlock::Paragraph(text) => {
                ui.label(text);
            }
            UsageBlock::Item(text) => show_item(ui, text),
        }
    }
}

/// 箇条書きの 1 項目。 印の右の列で、文を折り返す。
fn show_item(ui: &mut egui::Ui, text: &str) {
    theme::with_row_height(ui, theme::TEXT_ROW_HEIGHT, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.vertical(|ui| {
                ui.set_width(BULLET_COLUMN_WIDTH);
                ui.label("・");
            });
            ui.vertical(|ui| ui.label(text));
        });
    });
}
