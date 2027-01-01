//! 名前の文字を画面に描かないボタン (アイコンや記号だけのボタン)。
//!
//! 名前は読み上げの名前 (`Response::widget_info`) にし、ツールチップには名前とは別の文 (`hint`。 キーの表記を
//! 足したものなど) を出す。 egui_kittest の `check_accessibility` は
//! 名前のない入力部品で panic するため、アイコンだけのボタンはこの部品で置く。
//!
//! 部品は、親の `Ui` の配置のカーソルを動かさない (`rect` に直接置く)。 呼び出し側が `allocate_space` などで
//! 場所を取ったときに、部品の間隔が二重に入らないようにするためである。

use eframe::egui::{Color32, Painter, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo};

use crate::availability::Availability;
use crate::theme;

/// `rect` に、名前が `name` のボタンを置く。 押せるのは `availability` が使えるときだけで、使えないときは押せない。
/// ツールチップには `hint` を出し、使えなくて理由があれば、その下の行に理由を足す。
/// 押した状態の見た目が要るボタン (切り替えのボタン) は `show_toggle` を使う。
/// 背景は部品の状態 (押下・ホバーなど) の色で塗り、中身は `paint` が描く。 `paint` には、描く先、ボタンの領域、
/// 中身を描く文字・線の色、部品の応答 (ホバー・押下の判定) を渡す。
///
/// 無効 (ボタン自体か親の `Ui`) のときは、状態によらず通常の色 (オンならオンの色) のまま、全体を 1 回だけ薄く描く。
/// 薄くするのは painter なので `paint` は自分で薄くしない。 `paint` が応答を見て色を選ぶなら、無効の間は通常の色を選ぶ。
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    hint: &str,
    availability: Availability,
    paint: impl FnOnce(&Painter, Rect, Color32, &Response),
) -> Response {
    place(ui, rect, name, hint, availability, None, paint)
}

/// `show` と同じだが、オンとオフを切り替えるボタン。 `on` のときは押した状態の見た目にし、読み上げにも
/// 切り替えの状態 (オン・オフ) を出す。
pub fn show_toggle(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    hint: &str,
    availability: Availability,
    on: bool,
    paint: impl FnOnce(&Painter, Rect, Color32, &Response),
) -> Response {
    place(ui, rect, name, hint, availability, Some(on), paint)
}

fn place(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    hint: &str,
    availability: Availability,
    toggled: Option<bool>,
    paint: impl FnOnce(&Painter, Rect, Color32, &Response),
) -> Response {
    let enabled = availability.enabled();
    // 子の `Ui` は、親の配置のカーソルを動かさない (`scope` と違い、使った領域を親に取らせない)
    let id = ui.scope_id().with(("named_button", name));
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    // `disable` は、すでに無効でも薄さを掛けるので、親が無効なら呼ばない
    if !enabled && child.is_enabled() {
        child.disable();
    }
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = child.interact(rect, id, sense);
    let on = toggled.unwrap_or(false);
    let visuals = if child.is_enabled() {
        child.style().interact_selectable(&response, on)
    } else {
        // 無効でも押下の判定は立つ (押したまま無効になったとき) ので、応答からは色を選ばない
        let mut visuals = child.visuals().widgets.inactive;
        if on {
            visuals.weak_bg_fill = child.visuals().selection.bg_fill;
            visuals.fg_stroke = child.visuals().selection.stroke;
        }
        visuals
    };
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
    } else if let Some(reason) = availability.reason() {
        theme::disabled_hover_text(response, &format!("{hint}\n{reason}"))
    } else {
        theme::disabled_hover_text(response, hint)
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::test_shapes::{corners_at, keep_long_presses, painted_shapes};

    const NAME: &str = "Button";
    /// 切り替えの 3 通り (切り替えのないボタン、オフ、オン)。
    const TOGGLES: [Option<bool>; 3] = [None, Some(false), Some(true)];
    /// 無効の 3 組の、(ボタン自体が押せるか, 親が無効か)。
    const DISABLED: [(bool, bool); 3] = [(false, false), (true, true), (false, true)];

    #[derive(Debug, Clone, Copy)]
    struct State {
        enabled: bool,
        parent_disabled: bool,
        toggled: Option<bool>,
        clicks: u32,
    }

    fn button() -> Rect {
        Rect::from_min_size(pos2(40.0, 40.0), vec2(32.0, 32.0))
    }

    /// 記号の代わりに描く四角。 背景と分けて読めるように、内側に置く。
    fn symbol() -> Rect {
        button().shrink(8.0)
    }

    /// アプリの配色を当てた、両方とも有効のボタン 1 つの画面。
    fn screen(toggled: Option<bool>) -> Harness<'static, State> {
        let state = State {
            enabled: true,
            parent_disabled: false,
            toggled,
            clicks: 0,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, state: &mut State| {
                if state.parent_disabled {
                    ui.disable();
                }
                let availability = Availability::when(state.enabled, || None);
                let paint = |painter: &Painter, _: Rect, color: Color32, _: &Response| {
                    painter.rect_filled(symbol(), CornerRadius::ZERO, color);
                };
                let response = match state.toggled {
                    Some(on) => show_toggle(ui, button(), NAME, NAME, availability, on, paint),
                    None => show(ui, button(), NAME, NAME, availability, paint),
                };
                if response.clicked() {
                    state.clicks += 1;
                }
                // 画面の地の塗りが、部品の領域と重ならないようにする
                ui.allocate_space(vec2(300.0, 200.0));
            },
            state,
        );
        theme::apply(&harness.ctx);
        keep_long_presses(&harness.ctx);
        harness.run();
        harness
    }

    fn disable(harness: &mut Harness<'_, State>, (enabled, parent_disabled): (bool, bool)) {
        let state = harness.state_mut();
        state.enabled = enabled;
        state.parent_disabled = parent_disabled;
        harness.run();
    }

    /// 描いた (背景の塗り, 記号の塗り)。
    fn colors(harness: &Harness<'_, State>) -> (Vec<Color32>, Vec<Color32>) {
        let shapes = painted_shapes(harness);
        let fills = |rect| {
            corners_at(&shapes, rect)
                .into_iter()
                .map(|(fill, _)| fill)
                .collect::<Vec<_>>()
        };
        (fills(button()), fills(symbol()))
    }

    fn one(background: Color32, mark: Color32) -> (Vec<Color32>, Vec<Color32>) {
        (vec![background], vec![mark])
    }

    /// 押せるときの通常の色。
    fn normal(toggled: Option<bool>) -> (Vec<Color32>, Vec<Color32>) {
        if toggled == Some(true) {
            one(
                Color32::from_rgb(0x5A, 0x3B, 0x1F),
                Color32::from_rgb(0xFF, 0x9F, 0x45),
            )
        } else {
            one(
                Color32::from_rgb(0x2A, 0x2F, 0x3A),
                Color32::from_rgb(0xE6, 0xE8, 0xEE),
            )
        }
    }

    /// 通常の色を、不透明度 0.5 で 1 回だけ薄くした色。
    fn faded(toggled: Option<bool>) -> (Vec<Color32>, Vec<Color32>) {
        if toggled == Some(true) {
            one(
                Color32::from_rgba_premultiplied(45, 30, 16, 128),
                Color32::from_rgba_premultiplied(128, 80, 35, 128),
            )
        } else {
            one(
                Color32::from_rgba_premultiplied(21, 24, 29, 128),
                Color32::from_rgba_premultiplied(115, 116, 119, 128),
            )
        }
    }

    /// 背景の、`state_color` の状態の色。 オンのときは、どの状態でもオンの色。
    fn background(toggled: Option<bool>, state_color: Color32) -> Vec<Color32> {
        if toggled == Some(true) {
            vec![Color32::from_rgb(0x5A, 0x3B, 0x1F)]
        } else {
            vec![state_color]
        }
    }

    const HOVERED: Color32 = Color32::from_rgb(0x32, 0x37, 0x44);
    const PRESSED: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);

    fn press(harness: &mut Harness<'_, State>, pos: Pos2) {
        harness.hover_at(pos);
        harness.drag_at(pos);
        harness.run();
    }

    fn focus(harness: &mut Harness<'_, State>) {
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, NAME)
            .focus();
        harness.run();
    }

    #[test]
    fn disabled_colors_are_the_normal_ones_faded_once() {
        for disabled in DISABLED {
            for toggled in TOGGLES {
                let what = format!("(自体が押せる, 親が無効) = {disabled:?}、切り替え {toggled:?}");
                let mut harness = screen(toggled);
                assert_eq!(colors(&harness), normal(toggled), "有効: {what}");

                disable(&mut harness, disabled);
                assert_eq!(colors(&harness), faded(toggled), "無効: {what}");
            }
        }
    }

    #[test]
    fn the_pointer_and_the_focus_do_not_change_a_disabled_button() {
        for disabled in DISABLED {
            for toggled in TOGGLES {
                let what = format!("(自体が押せる, 親が無効) = {disabled:?}、切り替え {toggled:?}");

                let mut harness = screen(toggled);
                disable(&mut harness, disabled);
                harness.hover_at(button().center());
                harness.run();
                assert_eq!(colors(&harness), faded(toggled), "重ねる: {what}");
                press(&mut harness, button().center());
                assert_eq!(colors(&harness), faded(toggled), "押し続ける: {what}");

                let mut harness = screen(toggled);
                focus(&mut harness);
                assert_eq!(
                    colors(&harness).0,
                    background(toggled, PRESSED),
                    "有効の間のフォーカス: {what}"
                );
                disable(&mut harness, disabled);
                assert_eq!(colors(&harness), faded(toggled), "フォーカス: {what}");
            }
        }
    }

    #[test]
    fn a_press_held_while_it_becomes_disabled_keeps_the_normal_colors() {
        for disabled in DISABLED {
            for toggled in TOGGLES {
                let what = format!("(自体が押せる, 親が無効) = {disabled:?}、切り替え {toggled:?}");
                let mut harness = screen(toggled);
                press(&mut harness, button().center());
                assert_eq!(
                    colors(&harness).0,
                    background(toggled, PRESSED),
                    "有効の間の押下: {what}"
                );

                disable(&mut harness, disabled);
                assert_eq!(colors(&harness), faded(toggled), "押したまま: {what}");

                harness.drop_at(button().center());
                harness.run();
                assert_eq!(harness.state().clicks, 0, "離してもクリックしない: {what}");
                assert_eq!(colors(&harness), faded(toggled), "離した後: {what}");

                harness.remove_cursor();
                disable(&mut harness, (true, false));
                assert_eq!(colors(&harness), normal(toggled), "有効に戻す: {what}");
            }
        }
    }

    #[test]
    fn enabled_colors_follow_the_state() {
        for toggled in TOGGLES {
            let what = format!("切り替え {toggled:?}");
            let mut harness = screen(toggled);
            assert_eq!(colors(&harness), normal(toggled), "通常: {what}");

            harness.hover_at(button().center());
            harness.run();
            assert_eq!(
                colors(&harness).0,
                background(toggled, HOVERED),
                "ホバー: {what}"
            );

            press(&mut harness, button().center());
            assert_eq!(
                colors(&harness).0,
                background(toggled, PRESSED),
                "押下: {what}"
            );

            let mut harness = screen(toggled);
            focus(&mut harness);
            assert_eq!(
                colors(&harness).0,
                background(toggled, PRESSED),
                "フォーカス: {what}"
            );
        }
    }
}
