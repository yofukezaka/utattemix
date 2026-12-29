//! 名前を左、選ぶ欄を右に置く 1 行。 「オーディオ設定」と書き出しの画面が使う。
//!
//! 名前と欄を別の部品にするので、名前を欄の読み上げの名前として結び付け、ホバーは両方の応答を合わせ、行の全体で付ける。

use eframe::egui;
use eframe::egui::response::Flags;

use crate::menu_style;

/// 名前の列の幅 (px)。 `labels` のうち、本文の書体でいちばん幅の広い名前に合わせる。
pub(crate) fn label_column_width(ui: &egui::Ui, labels: &[&str]) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    labels
        .iter()
        .map(|label| {
            let text = (*label).to_string();
            ui.painter()
                .layout_no_wrap(text, font.clone(), egui::Color32::PLACEHOLDER)
                .size()
                .x
        })
        .fold(0.0, f32::max)
}

/// 名前と選ぶ欄を 1 行に置く。 名前は幅 `label_width` の列に左寄せで、行の縦の中央に置く。
/// 戻り値は名前と欄を合わせた応答で、ホバーの説明はこれに付ける。 説明は、名前の左端から欄の右端まで、間の空きを
/// 含むどこでも出る。
pub(crate) fn labeled_combo(
    ui: &mut egui::Ui,
    label: &str,
    label_width: f32,
    combo: egui::ComboBox,
    add_items: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let mut row = ui
        .horizontal(|ui| {
            let column = egui::vec2(label_width, ui.spacing().interact_size.y);
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            let name = ui
                .allocate_ui_with_layout(column, layout, |ui| {
                    // 短い名前でも列の幅を占め、欄の左端がそろう
                    ui.set_min_width(label_width);
                    // 幅の端数で折り返さないようにする
                    ui.add(egui::Label::new(label).selectable(false).extend())
                })
                .inner;
            let combo = menu_style::combo_box(combo).show_ui(ui, add_items).response;
            combo.labelled_by(name.id).union(name)
        })
        .inner;
    // 名前と欄の間の空きと、名前の文字の上下でも同じ説明を出すため、合わせた矩形の中にポインターがあれば、重なった
    // 扱いにする。 空きに部品は置かないので、押せず、Tab で止まらず、読み上げの部品も増えない。 行の入れ物の応答を
    // 合わせる方法は使えない。 egui は押せる部品の下の入れ物を重なった扱いにしないので、すぐ下のディザから 5 px 以内に
    // なる行の下端で、ディザの説明が出る。
    // `flags` と `Flags` は、egui が非公開扱い (`#[doc(hidden)]`) にしている API。
    // ボタンを押している間は立てない。 egui は押している間、押された部品のほかを重なった扱いから外すが、
    // `rect_contains_pointer` は押しを見ないので、そのままでは、説明が出る前に押して待つと説明が出る。 すでに出ている
    // 説明は、行の矩形の中にある間は egui が残す
    if ui.rect_contains_pointer(row.rect) && !ui.input(|i| i.pointer.any_down()) {
        row.flags |= Flags::HOVERED;
    }
    row
}
