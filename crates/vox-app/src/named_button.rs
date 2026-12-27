//! 名前の文字を画面に描かないボタン (アイコンや記号だけのボタン)。
//!
//! 名前は読み上げの名前 (`Response::widget_info`) にし、ツールチップには名前とは別の文 (`hint`。 キーの表記を
//! 足したものなど) を出す。 egui_kittest の `check_accessibility` は
//! 名前のない入力部品で panic するため、アイコンだけのボタンはこの部品で置く。
//!
//! 部品は、親の `Ui` の配置のカーソルを動かさない (`rect` に直接置く)。 呼び出し側が `allocate_space` などで
//! 場所を取ったときに、部品の間隔が二重に入らないようにするためである。

use eframe::egui::{Color32, Painter, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo};

use crate::theme;

/// `rect` に、名前が `name` のボタンを置く。 押せるのは `enabled` のときだけで、無効のときは押せず、無効の見た目にする。
/// ツールチップには `hint` を出し、無効で `reason` があれば、その下の行に理由を足す。
/// 押した状態の見た目が要るボタン (切り替えのボタン) は `show_toggle` を使う。
/// 背景は部品の状態 (押下・ホバーなど) の色で塗り、中身は `paint` が描く。 `paint` には、描く先、ボタンの領域、
/// 中身を描く文字・線の色、部品の応答 (ホバー・押下の判定) を渡す。
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    hint: &str,
    enabled: bool,
    reason: Option<&str>,
    paint: impl FnOnce(&Painter, Rect, Color32, &Response),
) -> Response {
    place(ui, rect, name, hint, enabled, reason, None, paint)
}

/// `show` と同じだが、オンとオフを切り替えるボタン。 `on` のときは押した状態の見た目にし、読み上げにも
/// 切り替えの状態 (オン・オフ) を出す。
#[allow(clippy::too_many_arguments)]
pub fn show_toggle(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    hint: &str,
    enabled: bool,
    reason: Option<&str>,
    on: bool,
    paint: impl FnOnce(&Painter, Rect, Color32, &Response),
) -> Response {
    place(ui, rect, name, hint, enabled, reason, Some(on), paint)
}

#[allow(clippy::too_many_arguments)]
fn place(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    hint: &str,
    enabled: bool,
    reason: Option<&str>,
    toggled: Option<bool>,
    paint: impl FnOnce(&Painter, Rect, Color32, &Response),
) -> Response {
    // 子の `Ui` は、親の配置のカーソルを動かさない (`scope` と違い、使った領域を親に取らせない)
    let id = ui.scope_id().with(("named_button", name));
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    if !enabled {
        child.disable();
    }
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = child.interact(rect, id, sense);
    let visuals = child
        .style()
        .interact_selectable(&response, toggled.unwrap_or(false));
    let painter = child.painter();
    painter.rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
    paint(painter, rect, visuals.fg_stroke.color, &response);
    // 切り替えのボタンは、押した状態を読み上げに出す (チェックではなく、ボタンのまま)
    response.widget_info(|| match toggled {
        Some(on) => WidgetInfo::selected(Role::Button, enabled, on, name),
        None => WidgetInfo::labeled(Role::Button, enabled, name),
    });
    if enabled {
        theme::hover_text(response, hint)
    } else if let Some(reason) = reason {
        theme::disabled_hover_text(response, &format!("{hint}\n{reason}"))
    } else {
        theme::disabled_hover_text(response, hint)
    }
}
