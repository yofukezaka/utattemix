//! ファイルをウィンドウに重ねている間の文。 離したファイルがどの役割で読み込まれるかを、離す前に示す。
//! 出さないとき (離しても読み込まれないとき) は、呼び出し側が決める。

use eframe::egui::{self, Align2, Id, Order, RichText, TextWrapMode, Vec2};

use crate::theme;

/// 重ねている間の文。 ドロップは歌ってみたボーカルの読み込みになる (`VoxApp::run_drop_queue`)。
const HINT: &str = "歌ってみたボーカルとして読み込みます";

/// ファイルを重ねている間だけ、画面の中央に `HINT` を出す。 ファイルの数や中身は見ない。 重ねている間のポインターの位置は
/// 届かないので、文は動かさない。 ほかの部品より手前に描き、入力は受けない。
pub fn show(ctx: &egui::Context) {
    if ctx.input(|input| input.raw.hovered_files.is_empty()) {
        return;
    }
    let frame = theme::dialog_frame(&ctx.global_style());
    egui::Area::new(Id::unique("drop_hint"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .interactable(false)
        .show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.add(
                    egui::Label::new(RichText::new(HINT).color(theme::TEXT))
                        .wrap_mode(TextWrapMode::Extend)
                        .selectable(false),
                );
            });
        });
}
