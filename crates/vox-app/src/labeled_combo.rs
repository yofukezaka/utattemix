//! 名前を左、選ぶ欄を右に置く 1 行。 「オーディオ設定」と書き出しの画面が使う。
//!
//! 名前と欄を別の部品にするので、名前を欄の読み上げの名前として結び付け、ホバーは両方の応答を合わせて付ける。

use eframe::egui;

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
/// 戻り値は名前と欄を合わせた応答で、ホバーの説明はこれに付ける。
pub(crate) fn labeled_combo(
    ui: &mut egui::Ui,
    label: &str,
    label_width: f32,
    combo: egui::ComboBox,
    add_items: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    ui.horizontal(|ui| {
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
    .inner
}
