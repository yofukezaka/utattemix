//! 別ウィンドウと確認のダイアログの枠、余白、題。 呼び出し側は `theme` から使う。
//!
//! 位置、開く・閉じる動作、モーダルかどうかは、呼び出し側が組み立てた egui のものをそのまま使う。

use eframe::egui::epaint::Shadow;
use eframe::egui::{
    self, Color32, CornerRadius, Frame, InnerResponse, Margin, ModalResponse, Style, TextStyle, Ui,
};

/// 確認のダイアログの文とボタンの間に `add_space` で足す値 (px)。 部品の間の 4 px と合わせて 16 px になる。
pub const DIALOG_BUTTON_GAP: f32 = 12.0;

/// 枠の余白と、角 (px)。
const FRAME_MARGIN: i8 = 24;
const FRAME_CORNER_RADIUS: u8 = 24;
/// 別ウィンドウの題と中身の間 (px)。
const TITLE_GAP: i8 = 16;
/// 別ウィンドウの題の文字の大きさ (px)。
const TITLE_SIZE: f32 = 16.0;
/// 別ウィンドウの閉じるボタンの印の大きさ (px)。
const CLOSE_MARK_SIZE: f32 = 16.0;
/// 枠の下の影。
const FRAME_SHADOW: Shadow = Shadow {
    offset: [0, 10],
    blur: 24,
    spread: 0,
    color: Color32::from_black_alpha(100),
};

/// 確認のダイアログの枠。 背景と線の色は、全体の Style のものを使う。
fn dialog_frame(style: &Style) -> Frame {
    Frame::new()
        .inner_margin(Margin::same(FRAME_MARGIN))
        .corner_radius(CornerRadius::same(FRAME_CORNER_RADIUS))
        .shadow(FRAME_SHADOW)
        .fill(style.visuals.window_fill())
        .stroke(style.visuals.window_stroke())
}

/// 別ウィンドウの枠、余白、題の見た目を当てて表示する。 前面でも題の帯に色を付けない。
///
/// egui は題を `add` より先に、全体の Style で描く。 題の見た目は全体の Style を替えて当て、中身を描く前に戻す。
pub fn show_window<R>(
    window: egui::Window<'_>,
    ctx: &egui::Context,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<InnerResponse<Option<R>>> {
    let original = ctx.global_style();
    let mut title_style = Style::clone(&original);
    // 前面のウィンドウの題は、開いている部品の色で塗られる
    title_style.visuals.widgets.open.weak_bg_fill = Color32::TRANSPARENT;
    title_style
        .text_styles
        .entry(TextStyle::Heading)
        .and_modify(|font| font.size = TITLE_SIZE);
    title_style.spacing.icon_width = CLOSE_MARK_SIZE;

    // 上の余白は題が持つ。 題の下の余白が、題と中身の間になる
    let mut frame = dialog_frame(&original);
    frame.inner_margin.top = 0;
    let title_frame = Frame::new().inner_margin(Margin {
        left: FRAME_MARGIN,
        right: FRAME_MARGIN,
        top: FRAME_MARGIN,
        bottom: TITLE_GAP,
    });

    ctx.set_global_style(title_style);
    let response = window
        .frame(frame)
        .title_frame(title_frame)
        .show(ctx, |ui| {
            // 中身で開く一覧は全体の Style を読むので、全体と中身の両方を戻す
            ui.ctx().set_global_style(original.clone());
            ui.set_style(original.clone());
            add(ui)
        });
    // 中身が描かれないとき (閉じた直後、折りたたみ) のために、ここでも戻す
    ctx.set_global_style(original);
    response
}

/// 確認のダイアログの枠と余白を当てて表示する。 後ろの暗さは egui の既定のままにする。
pub fn show_modal<R>(
    ctx: &egui::Context,
    id: egui::Id,
    add: impl FnOnce(&mut Ui) -> R,
) -> ModalResponse<R> {
    let frame = dialog_frame(&ctx.global_style());
    egui::Modal::new(id).frame(frame).show(ctx, add)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui_kittest::Harness;

    use super::*;
    use crate::theme;

    /// 中身を描いている間の、全体の Style と中身の `Ui` の Style。 中身を描かなければ `None`。
    type ContentStyles = Option<(Arc<Style>, Arc<Style>)>;

    /// ウィンドウを `show_window` で表示した後の全体の Style が、前と同じであること。 中身を描く間の全体の Style と
    /// 中身の `Ui` の Style も、前と同じであること。 `drawn` は、中身を描いたか。
    #[track_caller]
    fn assert_style_is_restored(window: impl Fn() -> egui::Window<'static> + 'static, drawn: bool) {
        let mut harness = Harness::new_ui_state(
            move |ui, state: &mut ContentStyles| {
                let ctx = ui.ctx().clone();
                let response = show_window(window(), &ctx, |ui| {
                    (ui.ctx().global_style(), ui.style().clone())
                });
                *state = response.and_then(|response| response.inner);
            },
            None,
        );
        theme::apply(&harness.ctx);
        let before = harness.ctx.global_style();
        harness.run();
        assert!(harness.ctx.global_style() == before, "全体の Style");
        let contents = harness.state();
        assert_eq!(contents.is_some(), drawn, "中身を描いたか");
        if let Some((global, local)) = contents {
            assert!(*global == before, "中身を描く間の全体の Style");
            assert!(*local == before, "中身の `Ui` の Style");
        }
    }

    #[test]
    fn the_common_style_is_restored_after_a_window_with_contents() {
        assert_style_is_restored(|| egui::Window::new("open"), true);
    }

    #[test]
    fn the_common_style_is_restored_when_the_contents_are_not_drawn() {
        assert_style_is_restored(|| egui::Window::new("collapsed").default_open(false), false);
    }
}
