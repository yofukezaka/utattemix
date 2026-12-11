//! 名前の文字を画面に描かないボタン (アイコンや記号だけのボタン)。
//!
//! 名前は、読み上げの名前 (`Response::widget_info`) とツールチップで出す。 egui_kittest の `check_accessibility` は
//! 名前のない入力部品で panic するため、アイコンだけのボタンはこの部品で置く。

use eframe::egui::{Color32, Painter, Rect, Response, Role, Sense, Ui, WidgetInfo};

/// `rect` に、名前が `name` のボタンを置く。 押せるのは `enabled` のときだけで、無効のときは押せず、無効の見た目にする。
/// `selected` のときは、押した状態の見た目にする。 背景は部品の状態 (押下・ホバーなど) の色で塗り、中身は
/// `paint` が描く。 `paint` には、描く先、ボタンの領域、中身を描く文字・線の色を渡す。
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    enabled: bool,
    selected: bool,
    paint: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, ui.scope_id().with(("named_button", name)), sense);
        let visuals = ui.style().interact_selectable(&response, selected);
        let painter = ui.painter();
        painter.rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
        paint(painter, rect, visuals.fg_stroke.color);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
        if enabled {
            response.on_hover_text(name)
        } else {
            response.on_disabled_hover_text(name)
        }
    })
    .inner
}
