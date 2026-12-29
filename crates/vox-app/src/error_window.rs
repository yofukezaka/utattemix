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
    /// 設定画面より前に出すまでの、残りの描画の回数。 0 なら予約はない。
    raise_after: u8,
}

impl ErrorWindow {
    /// 文を末尾に加える。 ウィンドウが出ていなければ、この文だけで出る。
    pub fn push(&mut self, message: String) {
        tracing::warn!(text = %message, "error shown");
        self.messages.push(message);
    }

    /// 同じ描画で開き直す設定画面より前に出す。 egui 0.38.0 は、同じフレームで前に出した層どうしの前後を、それまでの
    /// 順のままにするので、設定画面を描いた後の描画で、このウィンドウだけを前に出す。
    pub fn raise_over_export_window(&mut self) {
        self.raise_after = 2;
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
        let window = egui::Window::new(TITLE)
            .order(order)
            .collapsible(false)
            .resizable(false)
            .default_width(WIDTH)
            // メニューやツールバーに重ならないよう、画面の中央に出す
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center());
        let shown = theme::show_window(window, ctx, |ui| {
            ui.set_max_width(WIDTH);
            for message in &self.messages {
                ui.label(message);
            }
            ui.add_space(4.0);
            if ui.button("閉じる").clicked() {
                close = true;
            }
        });
        if let Some(shown) = shown
            && self.raise_after > 0
        {
            self.raise_after -= 1;
            if self.raise_after == 0 {
                ctx.move_to_top(shown.response.layer_id);
            } else {
                ctx.request_repaint();
            }
        }
        if close {
            self.messages.clear();
        }
    }
}
