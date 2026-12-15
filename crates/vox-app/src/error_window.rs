//! 「エラー」ウィンドウ。 発生した順にエラーの文を並べる。 モーダルにはしない。

use eframe::egui;

use crate::theme;

/// ウィンドウの題。
const TITLE: &str = "エラー";
/// ウィンドウの幅 (px)。 長い文はこの幅で折り返す。
const WIDTH: f32 = 480.0;

/// 表示中のエラーの文。 空ならウィンドウは出ない。
#[derive(Default)]
pub struct ErrorWindow {
    messages: Vec<String>,
}

impl ErrorWindow {
    /// 文を末尾に加える。 ウィンドウが出ていなければ、この文だけで出る。
    pub fn push(&mut self, message: String) {
        tracing::warn!(text = %message, "error shown");
        self.messages.push(message);
    }

    #[cfg(test)]
    pub fn messages(&self) -> &[String] {
        &self.messages
    }

    /// ウィンドウを描く。 題の横に閉じるボタン (×) は置かず、「閉じる」を押すと並べた文をすべて消す。
    pub fn show(&mut self, ctx: &egui::Context, over_proposal: bool) {
        if self.messages.is_empty() {
            return;
        }
        let mut close = false;
        // 復旧の提案のモーダルのダイアログ (前面の層) の表示中だけ、「閉じる」を押せるよう、その上の層に置く。
        // f006 の確認のダイアログの表示中を含め、それ以外は、ほかのウィンドウと同じ層に置く
        let order = if over_proposal {
            egui::Order::Tooltip
        } else {
            egui::Order::Middle
        };
        egui::Window::new(TITLE)
            .order(order)
            .collapsible(false)
            .resizable(false)
            .default_width(WIDTH)
            // メニューやツールバーに重ならないよう、画面の中央に出す
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.set_max_width(WIDTH);
                for message in &self.messages {
                    ui.label(message);
                }
                ui.add_space(4.0);
                if theme::with_roomy_buttons(ui, |ui| ui.button("閉じる")).clicked() {
                    close = true;
                }
            });
        if close {
            self.messages.clear();
        }
    }
}
