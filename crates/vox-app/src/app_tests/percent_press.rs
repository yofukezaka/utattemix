//! 補正率とタイミングの強さを、左のボタンで押して動かす操作 (f215。 design doc の `### スライダーの操作の順`・
//! `### 値と吸い付き`・`### 押しを受ける範囲と、終わる時`)。 `O…` と `P…` は、その操作の順の表と、feature doc の
//! 検証項目の番号である。
//!
//! 出来事の並びは、1 回の描画に全部を届けた場合 (`one_frame`) と、出来事ごとに別の描画に分けて届けた場合の両方を見る。

use egui::accesskit::{Action, Role};
use egui::{Key, PointerButton, pos2};
use vox_core::{SessionEvent, ViewSettings};

use super::playback_paging::button_event;
use super::slider_focus::{LEFT, NONE, RIGHT, Which, key_event, scene};
use super::slider_keys::end_pos;
use super::*;
use crate::test_shapes::{SLIDER_ENABLED, assert_slider_look, painted_shapes};

pub(super) const PERCENT: [Which; 2] = [Which::Rate, Which::Timing];
pub(super) const ONE_FRAME: [bool; 2] = [true, false];

/// もう一方のスライダー。
fn other(which: Which) -> Which {
    if which == Which::Rate {
        Which::Timing
    } else {
        Which::Rate
    }
}

pub(super) fn moved(pos: Pos2) -> Event {
    Event::PointerMoved(pos)
}

pub(super) fn down(pos: Pos2) -> Event {
    button_event(pos, PointerButton::Primary, true)
}

pub(super) fn up(pos: Pos2) -> Event {
    button_event(pos, PointerButton::Primary, false)
}

/// 押すと値が `value` % になる、部品の縦の中央の位置。 部品の幅は書体で変わるので、つまみの中心が動く範囲
/// (部品の両端から 8 px 内側) の中の割合で決める。
#[track_caller]
pub(super) fn spot(fixture: &Fixture, which: Which, value: u8) -> Pos2 {
    let rect = fixture.slider_rect(which);
    let rail = rect.width() - 16.0;
    pos2(
        rect.left() + 8.0 + rail * f32::from(value) / 100.0,
        rect.center().y,
    )
}

/// 50% の位置のすぐ右で、50% に吸い付き、Alt を押すと吸い付かない値 (2 つ目の戻り値) になる位置。
#[track_caller]
fn near_half(fixture: &Fixture, which: Which) -> (Pos2, f64) {
    let unsnapped = if which == Which::Rate { 52 } else { 53 };
    let pos = spot(fixture, which, unsnapped);
    let from_half = pos.x - fixture.slider_rect(which).center().x;
    assert!(
        from_half > 1.0 && from_half < 4.0,
        "前提: 50% の位置から {from_half} px ({which:?})"
    );
    (pos, f64::from(unsnapped))
}

/// 修飾キー `modifiers` の付いた左ボタンの出来事。
fn button_with(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    }
}

impl Fixture {
    /// `events` を、1 回の描画か、出来事ごとの別の描画に入れる。
    pub(super) fn deliver(&mut self, events: Vec<Event>, one_frame: bool) {
        if one_frame {
            self.send_events(events);
        } else {
            for event in events {
                self.send_events(vec![event]);
            }
        }
    }

    /// ポインターを使わずに、メニューバーの `menu` を開いて、`items` を順に押す (ポインターで押すと、押している
    /// スライダーの操作が、その押しで終わるため)。
    #[track_caller]
    fn menu_without_pointer(&mut self, menu: &str, items: &[&str]) {
        let bar = self
            .harness
            .query_all_by_label(menu)
            .find(|node| self.is_menu_bar_button(node));
        assert!(bar.is_some(), "メニュー「{menu}」がある");
        if let Some(bar) = bar {
            bar.click_accesskit();
        }
        self.harness.run_steps(3);
        for item in items {
            let node = self
                .harness
                .query_all_by_label_contains(item)
                .find(in_menu_popup);
            assert!(node.is_some(), "「{item}」の項目がある");
            if let Some(node) = node {
                node.click_accesskit();
            }
            self.harness.run_steps(3);
        }
        // チェックの付く項目を押してもメニューは開いたままなので、閉じる (次に同じメニューを開けるようにする)
        if egui::Popup::is_any_open(&self.harness.ctx) {
            let bar = self
                .harness
                .query_all_by_label(menu)
                .find(|node| self.is_menu_bar_button(node));
            if let Some(bar) = bar {
                bar.click_accesskit();
            }
            self.harness.run_steps(3);
        }
        assert!(
            !egui::Popup::is_any_open(&self.harness.ctx),
            "メニュー「{menu}」が閉じた"
        );
    }

    /// 左端で押して、値が 0 になった状態にする。 返すのは、押した位置と、右端の位置。
    #[track_caller]
    fn press_at_the_left_end(&mut self, which: Which) -> (Pos2, Pos2) {
        let left = end_pos(self, which, false);
        let right = end_pos(self, which, true);
        self.send_events(vec![moved(left), down(left)]);
        assert_eq!(self.slider_value(which), 0.0, "前提: {which:?}");
        (left, right)
    }
}

// ---- O1・O3〜O10・O20: 届いた順の結果 ----

#[test]
fn o1_an_arrow_after_a_click_steps_from_the_clicked_value() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o1", which);
            fixture.set_slider(which, 50.0);
            let pos = end_pos(&fixture, which, false);
            fixture.deliver(
                vec![moved(pos), down(pos), up(pos), key_event(NONE, RIGHT)],
                one_frame,
            );
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 1.0, "{what}");
        }
    }
}

#[test]
fn o3_a_press_inside_the_edge_then_a_move_outside_starts_a_drag() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o3", which);
            fixture.set_slider(which, 50.0);
            let rect = fixture.slider_rect(which);
            let x = spot(&fixture, which, 20).x;
            let inside = pos2(x, rect.top() + 1.0);
            let outside = pos2(x, rect.top() - 2.0);
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            if one_frame {
                fixture.frame_with(vec![moved(inside), down(inside), moved(outside)]);
                fixture.assert_frame_on(which, &what);
            } else {
                fixture.frame_with(vec![moved(inside), down(inside)]);
                fixture.assert_frame_on(which, &what);
                fixture.frame_with(vec![moved(outside)]);
            }
            let right = pos2(end_pos(&fixture, which, true).x, outside.y);
            fixture.frame_with(vec![moved(right)]);
            assert_eq!(fixture.slider_value(which), 100.0, "{what}");
        }
    }
}

#[test]
fn o4_a_press_outside_the_edge_then_a_move_inside_does_nothing() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o4", which);
            fixture.set_slider(which, 50.0);
            let rect = fixture.slider_rect(which);
            let x = spot(&fixture, which, 20).x;
            let outside = pos2(x, rect.top() - 2.0);
            let inside = pos2(x, rect.center().y);
            fixture.deliver(
                vec![moved(outside), down(outside), moved(inside)],
                one_frame,
            );
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 50.0, "{what}");
            fixture.assert_no_frame(&what);
        }
    }
}

#[test]
fn o5_the_drag_after_a_focus_loss_and_a_new_press_continues() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o5", which);
            let left = end_pos(&fixture, which, false);
            let right = end_pos(&fixture, which, true);
            fixture.send_events(vec![moved(left), down(left)]);
            fixture.deliver(
                vec![
                    Event::WindowFocused(false),
                    Event::WindowFocused(true),
                    down(left),
                ],
                one_frame,
            );
            fixture.send_events(vec![moved(right)]);
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 100.0, "{what}");
        }
    }
}

#[test]
fn o6_a_press_and_a_release_take_the_pressed_value() {
    for which in PERCENT {
        // (押す位置の値、50% の位置から 4 px 以内か、クリックの後の値)。 2 つ目は吸い付く範囲の内側、3 つ目はすぐ外側
        let cases: [(u8, bool, f64); 3] = if which == Which::Rate {
            [(80, false, 80.0), (52, true, 50.0), (53, false, 53.0)]
        } else {
            [(80, false, 80.0), (53, true, 50.0), (55, false, 55.0)]
        };
        for (pressed, within, expected) in cases {
            for one_frame in ONE_FRAME {
                let mut fixture = scene("f215-o6", which);
                let pos = spot(&fixture, which, pressed);
                let from_half = pos.x - fixture.slider_rect(which).center().x;
                let what = format!("{which:?} {pressed}% 1 回の描画: {one_frame}");
                assert_eq!(
                    from_half <= 4.0,
                    within,
                    "前提: {what}: 50% の位置から {from_half} px"
                );
                fixture.deliver(vec![moved(pos), down(pos), up(pos)], one_frame);
                assert_eq!(fixture.slider_value(which), expected, "{what}");
                fixture.assert_frame_on(which, &what);
            }
        }
    }
}

#[test]
fn o7_a_press_a_move_and_a_release_take_the_released_value() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o7", which);
            let from = spot(&fixture, which, 20);
            let to = spot(&fixture, which, 80);
            fixture.deliver(vec![moved(from), down(from), moved(to), up(to)], one_frame);
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 80.0, "{what}");
        }
    }
}

#[test]
fn o8_a_click_after_an_arrow_takes_the_pressed_value() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o8", which);
            fixture.click_knob(which);
            fixture.set_slider(which, 50.0);
            let pos = spot(&fixture, which, 80);
            fixture.deliver(
                vec![key_event(NONE, RIGHT), moved(pos), down(pos), up(pos)],
                one_frame,
            );
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 80.0, "{what}");
        }
    }
}

#[test]
fn o9_two_clicks_set_both_sliders_and_frame_the_latter() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o9", which);
            let first = spot(&fixture, which, 20);
            let second = spot(&fixture, other(which), 80);
            fixture.deliver(
                vec![
                    moved(first),
                    down(first),
                    up(first),
                    moved(second),
                    down(second),
                    up(second),
                ],
                one_frame,
            );
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 20.0, "{what}");
            assert_eq!(fixture.slider_value(other(which)), 80.0, "{what}");
            fixture.assert_frame_on(other(which), &what);
        }
    }
}

#[test]
fn o10_a_press_outside_after_a_click_keeps_the_value_and_drops_the_frame() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o10", which);
            let pos = spot(&fixture, which, 80);
            let blank = fixture.blank_pos();
            fixture.deliver(
                vec![moved(pos), down(pos), up(pos), moved(blank), down(blank)],
                one_frame,
            );
            fixture.send_events(vec![up(blank)]);
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 80.0, "{what}");
            fixture.assert_no_frame(&what);
        }
    }
}

#[test]
fn o20_an_arrow_after_the_release_applies_when_the_guide_opens() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o20", which);
            let right = end_pos(&fixture, which, true);
            fixture.send_events(vec![moved(right), down(right)]);
            assert_eq!(fixture.slider_value(which), 100.0, "前提");
            let rest = vec![up(right), key_event(NONE, LEFT)];
            if one_frame {
                fixture
                    .harness
                    .get_by_role_and_label(Role::Button, "ガイド")
                    .click_accesskit();
                fixture.send_events(rest);
            } else {
                fixture.deliver(rest, false);
                fixture.press_button_without_pointer("ガイド");
            }
            fixture.press_button_without_pointer("詳細");
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 99.0, "{what}");
        }
    }
}

// ---- P11・P12: 吸い付きと Alt ----

#[test]
fn p12_alt_changes_the_snap_only_while_pressed() {
    for which in PERCENT {
        let mut fixture = scene("f215-p12", which);
        let (pos, unsnapped) = near_half(&fixture, which);
        let what = format!("{which:?}");
        fixture.send_events(vec![moved(pos), down(pos)]);
        assert_eq!(fixture.slider_value(which), 50.0, "{what}: 押した");
        fixture.send_events(vec![Event::ModifiersChanged(Modifiers::ALT)]);
        assert_eq!(
            fixture.slider_value(which),
            unsnapped,
            "{what}: Alt を押した"
        );
        fixture.send_events(vec![Event::ModifiersChanged(NONE)]);
        assert_eq!(fixture.slider_value(which), 50.0, "{what}: Alt を離した");
        fixture.send_events(vec![up(pos)]);
        fixture.send_events(vec![Event::ModifiersChanged(Modifiers::ALT)]);
        assert_eq!(fixture.slider_value(which), 50.0, "{what}: 離した後の Alt");
        fixture.send_events(vec![Event::ModifiersChanged(NONE)]);

        // 離しと同じ描画で、離した後に Alt が変わる
        fixture.send_events(vec![moved(pos), down(pos)]);
        fixture.send_events(vec![up(pos), Event::ModifiersChanged(Modifiers::ALT)]);
        assert_eq!(
            fixture.slider_value(which),
            50.0,
            "{what}: 離した描画の Alt"
        );
        fixture.send_events(vec![Event::ModifiersChanged(NONE)]);

        // Alt を押したまま離す
        fixture.send_events(vec![moved(pos), down(pos)]);
        fixture.send_events(vec![Event::ModifiersChanged(Modifiers::ALT)]);
        fixture.send_events(vec![button_with(pos, false, Modifiers::ALT)]);
        assert_eq!(
            fixture.slider_value(which),
            unsnapped,
            "{what}: Alt で離した"
        );
        fixture.send_events(vec![Event::ModifiersChanged(NONE)]);
        assert_eq!(fixture.slider_value(which), unsnapped, "{what}: その後");
    }
}

#[test]
fn p11_the_value_the_label_and_the_screen_reader_agree_in_the_press_frame() {
    for which in PERCENT {
        let mut fixture = scene("f215-p11", which);
        // もう一方の行の値の文字と区別できるように、50% でない値にする
        let pos = spot(&fixture, which, 80);
        let check = |fixture: &Fixture, what: &str| {
            let what = format!("{which:?} {what}");
            assert_eq!(fixture.slider_value(which), 80.0, "{what}: 読み上げの値");
            assert!(fixture.has_label("80%"), "{what}: 値の文字");
            assert_slider_look(
                &painted_shapes(&fixture.harness),
                fixture.slider_rect(which),
                0.8,
                SLIDER_ENABLED,
                false,
                true,
                &what,
            );
        };
        fixture.frame_with(vec![moved(pos), down(pos)]);
        check(&fixture, "押した描画");
        fixture.frame_with(Vec::new());
        check(&fixture, "押している間");
        fixture.frame_with(vec![up(pos)]);
        check(&fixture, "離した描画");
        fixture.frame_with(Vec::new());
        check(&fixture, "その後の描画");
    }
}

#[test]
fn p11_the_snap_applies_again_after_leaving_the_range() {
    for which in PERCENT {
        let mut fixture = scene("f215-p11-snap", which);
        let (inside, _) = near_half(&fixture, which);
        let outside = spot(&fixture, which, 80);
        fixture.send_events(vec![moved(inside), down(inside)]);
        assert_eq!(
            fixture.slider_value(which),
            50.0,
            "{which:?}: 範囲の中で押した"
        );
        fixture.send_events(vec![moved(outside)]);
        assert_eq!(fixture.slider_value(which), 80.0, "{which:?}: 範囲の外へ");
        fixture.send_events(vec![moved(inside)]);
        assert_eq!(
            fixture.slider_value(which),
            50.0,
            "{which:?}: 範囲の中へ戻した"
        );
        fixture.send_events(vec![up(inside)]);
        assert_eq!(fixture.slider_value(which), 50.0, "{which:?}: 離した後");
    }
}

#[test]
fn p12_a_press_with_alt_held_does_not_snap() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-p12-alt-press", which);
            let (pos, unsnapped) = near_half(&fixture, which);
            fixture.send_events(vec![Event::ModifiersChanged(Modifiers::ALT)]);
            fixture.deliver(
                vec![
                    moved(pos),
                    button_with(pos, true, Modifiers::ALT),
                    button_with(pos, false, Modifiers::ALT),
                ],
                one_frame,
            );
            assert_eq!(
                fixture.slider_value(which),
                unsnapped,
                "{which:?} 1 回の描画: {one_frame}"
            );
        }
    }
}

/// ポインターが吸い付く範囲の上にあっても、押していなければ、← / → は 50 の隣の値へ動かせる。
#[test]
fn p12_hovering_over_the_snap_range_does_not_snap() {
    for which in PERCENT {
        let mut fixture = scene("f215-p12-hover", which);
        let (pos, _) = near_half(&fixture, which);
        fixture.click_knob(which);
        fixture.set_slider(which, 48.0);
        fixture.send_events(vec![moved(pos)]);
        assert_eq!(fixture.slider_value(which), 48.0, "{which:?}: ホバー");
        for expected in [49.0, 50.0, 51.0] {
            fixture.send_key(NONE, RIGHT);
            assert_eq!(fixture.slider_value(which), expected, "{which:?}: →");
        }
    }
}

// ---- P13: 縦の動き、端の外、一部が隠れたとき ----

#[test]
fn p13_the_drag_follows_only_x_and_stops_at_the_ends() {
    for which in PERCENT {
        let mut fixture = scene("f215-p13", which);
        let pos = spot(&fixture, which, 80);
        let rect = fixture.slider_rect(which);
        let what = format!("{which:?}");
        fixture.send_events(vec![moved(pos), down(pos)]);
        assert_eq!(fixture.slider_value(which), 80.0, "{what}: 押した");
        for dy in [100.0, -100.0] {
            fixture.send_events(vec![moved(pos + vec2(0.0, dy))]);
            assert_eq!(fixture.slider_value(which), 80.0, "{what}: 縦に {dy}");
        }
        for (x, expected) in [(rect.right() + 60.0, 100.0), (rect.left() - 60.0, 0.0)] {
            let to = pos2(x, pos.y + 100.0);
            fixture.send_events(vec![moved(to)]);
            assert_eq!(fixture.slider_value(which), expected, "{what}: x = {x}");
        }
    }
}

#[test]
fn p13_a_half_hidden_slider_maps_the_same_values() {
    for which in PERCENT {
        let mut fixture = scene("f215-p13-hidden", which);
        // 欄が中身より高くなる高さにしてから、中身の下端を部品の縦の中央にする
        let width = fixture.size.x;
        fixture.harness.set_size(vec2(width, 300.0));
        fixture.harness.run();
        let content = must(fixture.app().layout().inspector, "inspector");
        let rect = fixture.slider_rect(which);
        let height = 300.0 + rect.center().y - content.bottom();
        fixture.harness.set_size(vec2(width, height));
        fixture.harness.run();
        let rect = fixture.slider_rect(which);
        let visible = fixture
            .app()
            .layout()
            .sliders
            .iter()
            .find(|slider| {
                slider
                    .visible
                    .contains(pos2(rect.center().x, rect.top() + 3.0))
            })
            .map(|slider| slider.visible.height());
        assert!(
            visible.is_some_and(|height| height > 6.0 && height < 18.0),
            "前提: {which:?} の下の一部が隠れている ({visible:?})"
        );
        let at = |value| pos2(spot(&fixture, which, value).x, rect.top() + 3.0);
        let (from, to) = (at(80), at(20));
        fixture.send_events(vec![moved(from), down(from)]);
        assert_eq!(fixture.slider_value(which), 80.0, "{which:?}: 押した");
        fixture.send_events(vec![moved(to)]);
        assert_eq!(fixture.slider_value(which), 20.0, "{which:?}: 動かした");
    }
}

// ---- P14: Esc ----

#[test]
fn p14_escape_ends_the_percent_press() {
    for which in PERCENT {
        for mods in [NONE, Modifiers::SHIFT] {
            let mut fixture = scene("f215-p14", which);
            let from = spot(&fixture, which, 80);
            let to = spot(&fixture, which, 20);
            let what = format!("{which:?} {mods:?}");
            fixture.send_events(vec![moved(from), down(from)]);
            fixture.send_events(vec![key_event(mods, Key::Escape)]);
            if mods == NONE {
                fixture.assert_no_frame(&what);
            }
            fixture.send_events(vec![moved(to)]);
            assert_eq!(fixture.slider_value(which), 80.0, "{what}: 動かした");
            fixture.send_events(vec![up(to)]);
            assert_eq!(fixture.slider_value(which), 80.0, "{what}: 離した");
        }
    }
}

/// 左で押したまま右を押すと枠は外れる。 その後の Esc でも、値の動きは止まる。
#[test]
fn p14_escape_ends_the_percent_press_without_a_frame() {
    for which in PERCENT {
        let mut fixture = scene("f215-p14-unframed", which);
        let from = spot(&fixture, which, 80);
        let to = spot(&fixture, which, 20);
        fixture.send_events(vec![moved(from), down(from)]);
        fixture.send_events(vec![button_event(from, PointerButton::Secondary, true)]);
        fixture.assert_no_frame("右を押した");
        fixture.send_events(vec![key_event(NONE, Key::Escape)]);
        fixture.send_events(vec![moved(to)]);
        assert_eq!(fixture.slider_value(which), 80.0, "{which:?}");
    }
}

#[test]
fn p14_escape_does_not_end_the_volume_drag() {
    let mut fixture = scene("f215-p14-volume", Which::Volume);
    let from = end_pos(&fixture, Which::Volume, false);
    let to = end_pos(&fixture, Which::Volume, true);
    fixture.send_events(vec![moved(from), down(from)]);
    fixture.send_events(vec![key_event(NONE, Key::Escape)]);
    fixture.send_events(vec![moved(to)]);
    assert_eq!(fixture.slider_value(Which::Volume), 6.0);
}

// ---- P15: 押しを受けない場所と場面 ----

#[test]
fn p15_a_press_on_another_window_over_the_slider_does_nothing() {
    const TITLE: &str = "テンポと拍子";
    for which in PERCENT {
        for framed in [false, true] {
            let mut fixture = scene("f215-p15-window", which);
            let pos = spot(&fixture, which, 80);
            let to = spot(&fixture, which, 20);
            fixture
                .harness
                .state_mut()
                .run_toolbar_command(crate::toolbar::ToolbarCommand::ToggleTempoWindow);
            fixture.harness.run();
            // 題を引いて、スライダーの上へ重ねる
            let window = fixture
                .harness
                .get_by_role_and_label(Role::Window, TITLE)
                .rect();
            let grab = pos2(window.left() + 40.0, window.top() + 12.0);
            fixture.drag(grab, grab + (pos - window.center()));
            assert!(
                !crate::panels::is_base_layer_at(&fixture.harness.ctx, pos),
                "前提: ウィンドウが重なる"
            );
            let what = format!("{which:?} 枠あり: {framed}");
            if framed {
                fixture
                    .harness
                    .get_by_role_and_label(Role::Slider, which.label())
                    .focus();
                fixture.harness.run();
                fixture.assert_frame_on(which, "前提");
            }
            fixture.send_events(vec![moved(pos), down(pos)]);
            assert_eq!(fixture.slider_value(which), 50.0, "{what}: 押した");
            fixture.assert_no_frame(&what);
            fixture.send_events(vec![moved(to)]);
            assert_eq!(fixture.slider_value(which), 50.0, "{what}: 動かした");
        }
    }
}

#[test]
fn p15_a_press_on_an_open_menu_over_the_slider_does_nothing() {
    for which in PERCENT {
        for framed in [false, true] {
            let mut fixture = scene("f215-p15-menu", which);
            // 幅と高さを詰めて、「表示」のメニューがスライダーに重なるようにする (重なる位置は書体で変わるので、下で確かめる)
            fixture.harness.set_size(vec2(560.0, 400.0));
            fixture.harness.run();
            let bar = fixture
                .harness
                .query_all_by_label("表示")
                .find(|node| fixture.is_menu_bar_button(node));
            assert!(bar.is_some(), "前提: メニュー「表示」");
            if let Some(bar) = bar {
                bar.click_accesskit();
            }
            fixture.harness.run_steps(3);
            let pos = spot(&fixture, which, 80);
            let to = spot(&fixture, which, 20);
            let what = format!("{which:?} 枠あり: {framed}");
            if framed {
                fixture
                    .harness
                    .get_by_role_and_label(Role::Slider, which.label())
                    .focus();
                fixture.harness.run();
                fixture.assert_frame_on(which, "前提");
            }
            assert!(egui::Popup::is_any_open(&fixture.harness.ctx), "前提");
            assert!(
                !crate::panels::is_base_layer_at(&fixture.harness.ctx, pos),
                "前提: {what}: メニューが重なる"
            );
            fixture.send_events(vec![moved(pos), down(pos)]);
            assert_eq!(fixture.slider_value(which), 50.0, "{what}: 押した");
            fixture.assert_no_frame(&what);
            fixture.send_events(vec![moved(to)]);
            assert_eq!(fixture.slider_value(which), 50.0, "{what}: 動かした");
        }
    }
}

#[test]
fn p15_a_press_while_the_confirm_dialog_shows_does_nothing() {
    for which in PERCENT {
        // 確認の画面が出る描画の押しと、出ている間の押し
        for shown in [false, true] {
            let mut fixture = scene("f215-p15-confirm", which);
            let pos = spot(&fixture, which, 80);
            let to = spot(&fixture, which, 20);
            let what = format!("{which:?} 出ている間: {shown}");
            fixture.push_close();
            if shown {
                fixture.harness.run();
            }
            fixture.send_events(vec![moved(pos), down(pos)]);
            assert!(fixture.has_label("キャンセル"), "{what}: 前提");
            assert_eq!(fixture.slider_value(which), 50.0, "{what}");
            fixture.assert_no_frame(&what);
            fixture.press_button_without_pointer("キャンセル");
            fixture.send_events(vec![moved(to)]);
            assert_eq!(fixture.slider_value(which), 50.0, "{what}: 閉じた後");
        }
    }
}

#[test]
fn p15_a_press_while_the_app_is_closing_does_nothing() {
    for which in PERCENT {
        let mut fixture = scene("f215-p15-closing", which);
        fixture.save_as("closing");
        let pos = spot(&fixture, which, 80);
        fixture.push_close();
        fixture.send_events(vec![moved(pos), down(pos)]);
        assert!(fixture.app().shutting_down_for_test(), "{which:?}: 前提");
        assert_eq!(fixture.slider_value(which), 50.0, "{which:?}");
        fixture.assert_no_frame("閉じる処理");
    }
}

/// 2 本は、右ペインの境界とは重ならない。 境界の上の押しで、値も枠も変わらないことを見る。
#[test]
fn p15_a_press_on_the_side_pane_border_does_nothing() {
    for which in PERCENT {
        let mut fixture = scene("f215-p15-border", which);
        let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle");
        let pos = pos2(handle.center().x, fixture.slider_rect(which).center().y);
        let to = spot(&fixture, which, 80);
        fixture.send_events(vec![moved(pos), down(pos)]);
        fixture.assert_no_frame("境界を押した");
        fixture.send_events(vec![moved(to)]);
        assert_eq!(fixture.slider_value(which), 50.0, "{which:?}");
    }
}

#[test]
fn p15_only_the_slider_not_hidden_by_the_open_list_takes_the_press() {
    // 一覧は細かさの上に開き、補正率の左寄りを隠す。 タイミングの強さは隠さない
    for (which, value, hidden) in [(Which::Rate, 20, true), (Which::Timing, 20, false)] {
        let mut fixture = scene("f215-p15-list", which);
        let pos = spot(&fixture, which, value);
        fixture
            .harness
            .get_by_role_and_label(Role::ComboBox, "細かさ")
            .click_accesskit();
        fixture.harness.run_steps(3);
        assert!(egui::Popup::is_any_open(&fixture.harness.ctx), "前提");
        assert_eq!(
            !crate::panels::is_base_layer_at(&fixture.harness.ctx, pos),
            hidden,
            "前提: {which:?} が一覧に隠れているか"
        );
        fixture.send_events(vec![moved(pos), down(pos)]);
        let expected = if hidden { 50.0 } else { f64::from(value) };
        assert_eq!(fixture.slider_value(which), expected, "{which:?}");
        if hidden {
            fixture.assert_no_frame("一覧に隠れた所の押し");
        } else {
            fixture.assert_frame_on(which, "一覧を開いたまま");
        }
    }
}

// ---- P16: 離しが届かないとき ----

#[test]
fn p16_a_new_press_ends_the_press_whose_release_is_lost() {
    for which in PERCENT {
        let mut fixture = scene("f215-p16-lost", which);
        let (_, right) = fixture.press_at_the_left_end(which);
        let blank = fixture.blank_pos();
        // 押す位置への移動は届けない (前の押しの移動として、値が変わる)
        fixture.send_events(vec![down(blank)]);
        fixture.send_events(vec![moved(right)]);
        assert_eq!(fixture.slider_value(which), 0.0, "{which:?}");
    }
}

#[test]
fn p16_a_release_between_draws_ends_the_press() {
    for which in PERCENT {
        let mut fixture = scene("f215-p16-missed", which);
        let (left, right) = fixture.press_at_the_left_end(which);
        // egui の入力の状態だけを進めて、アプリには出来事を届けない
        let ctx = fixture.harness.ctx.clone();
        let mut input = fixture.harness.input_mut().clone();
        input.events = vec![up(left)];
        let _ = ctx.run_ui(input, |_| {});
        fixture.send_events(vec![moved(right)]);
        assert_eq!(fixture.slider_value(which), 0.0, "{which:?}");
    }
}

// ---- P17・P18: 履歴、Tab の順、ほかのスライダーの読み上げ ----

#[test]
fn p17_the_other_sliders_take_no_value_from_the_screen_reader() {
    for which in [
        Which::Volume,
        Which::Pan,
        Which::Modulation,
        Which::Drift,
        Which::ListVolume,
        Which::GuideModulation,
    ] {
        let fixture = scene("f215-p17-others", which);
        let node = fixture
            .harness
            .get_by_role_and_label(Role::Slider, which.label());
        assert!(
            !node
                .accesskit_node()
                .data()
                .supports_action(Action::SetValue),
            "{which:?}"
        );
    }
}

#[test]
fn p18_percent_operations_add_no_history_and_keep_the_tab_order() {
    for which in PERCENT {
        let mut fixture = scene("f215-p18", which);
        let history = fixture.history();
        let from = spot(&fixture, which, 20);
        let to = spot(&fixture, which, 80);
        fixture.send_events(vec![moved(from), down(from)]);
        fixture.send_events(vec![moved(to)]);
        fixture.send_events(vec![up(to)]);
        fixture.send_keys(&[(NONE, RIGHT), (NONE, LEFT)]);
        fixture.set_slider(which, 30.0);
        assert_eq!(fixture.history(), history, "{which:?}");
        assert!(!fixture.session().in_transaction(), "{which:?}");
    }

    let mut fixture = scene("f215-p18-tab", Which::Rate);
    fixture.click_knob(Which::Rate);
    for (role, label) in [
        (Role::ComboBox, "細かさ"),
        (Role::Slider, "タイミングの強さ"),
        (Role::Button, "選択を補正"),
    ] {
        fixture.send_key(NONE, Key::Tab);
        assert!(
            fixture
                .harness
                .get_by_role_and_label(role, label)
                .accesskit_node()
                .is_focused(),
            "Tab で {label} へ移る"
        );
    }
}

// ---- P19: 「細かさ」のすぐ外 ----

#[test]
fn p19_the_resolution_list_opens_just_outside_the_part() {
    let mut fixture = scene("f215-p19", Which::Rate);
    let combo = fixture
        .harness
        .get_by_role_and_label(Role::ComboBox, "細かさ")
        .rect();
    for (y, opens) in [
        (combo.top() - 3.0, true),
        (combo.bottom() + 1.5, true),
        (combo.top() - 5.0, false),
    ] {
        let pos = pos2(combo.center().x, y);
        // 押して離すのが egui のクリックの時間に収まるように、間の描画を 1 回にする
        fixture.frame_with(vec![moved(pos), down(pos)]);
        fixture.send_events(vec![up(pos)]);
        assert_eq!(
            egui::Popup::is_any_open(&fixture.harness.ctx),
            opens,
            "y = {y} ({combo:?})"
        );
        assert_eq!(fixture.slider_value(Which::Rate), 50.0, "y = {y}");
        assert_eq!(fixture.slider_value(Which::Timing), 50.0, "y = {y}");
        fixture.send_key(NONE, Key::Escape);
        assert!(!egui::Popup::is_any_open(&fixture.harness.ctx));
    }
}

// ---- P21: ボタン ----

#[test]
fn p21_only_the_left_button_changes_the_value() {
    for which in PERCENT {
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            let mut fixture = scene("f215-p21-other", which);
            let from = spot(&fixture, which, 20);
            let to = spot(&fixture, which, 80);
            let what = format!("{which:?} {button:?}");
            fixture.send_events(vec![moved(from), button_event(from, button, true)]);
            assert_eq!(fixture.slider_value(which), 50.0, "{what}: 押した");
            fixture.send_events(vec![moved(to)]);
            fixture.send_events(vec![button_event(to, button, false)]);
            assert_eq!(fixture.slider_value(which), 50.0, "{what}: 離した");
            fixture.assert_no_frame(&what);
        }
    }
}

#[test]
fn p21_the_left_drag_survives_a_right_and_a_middle_click() {
    for which in PERCENT {
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            let mut fixture = scene("f215-p21-survive", which);
            let (left, right) = fixture.press_at_the_left_end(which);
            fixture.send_events(vec![button_event(left, button, true)]);
            fixture.send_events(vec![button_event(left, button, false)]);
            fixture.send_events(vec![moved(right)]);
            assert_eq!(fixture.slider_value(which), 100.0, "{which:?} {button:?}");
        }
    }
}

// ---- P22: 押している間に起きること ----

/// 押している間に起きること。
#[derive(Debug, Clone, Copy)]
enum Interruption {
    Guide,
    HideSidePane,
    Replace,
    Export,
    CloseConfirm,
    FocusLost,
}

#[test]
fn p22_an_interruption_ends_the_press_with_the_current_value() {
    for which in PERCENT {
        for (interruption, release) in [
            (Interruption::Guide, false),
            (Interruption::Guide, true),
            (Interruption::HideSidePane, false),
            (Interruption::HideSidePane, true),
            (Interruption::Replace, false),
            (Interruption::Export, false),
            (Interruption::CloseConfirm, false),
            (Interruption::FocusLost, false),
        ] {
            let mut fixture = scene("f215-p22", which);
            let (left, right) = fixture.press_at_the_left_end(which);
            let what = format!("{which:?} {interruption:?} 離す: {release}");
            match interruption {
                Interruption::Guide => fixture.press_button_without_pointer("ガイド"),
                Interruption::HideSidePane => {
                    fixture.menu_without_pointer("表示", &["パネル", "右ペイン"]);
                }
                Interruption::Replace => {
                    let ctx = fixture.harness.ctx.clone();
                    fixture.harness.state_mut().handle_event_for_test(
                        &ctx,
                        SessionEvent::ProjectOpened {
                            path: PathBuf::from("replaced.voxproj"),
                            view: ViewSettings::default(),
                        },
                    );
                    fixture.harness.run_steps(3);
                }
                Interruption::Export => {
                    fixture.dialog.push_export(None);
                    fixture.menu_without_pointer("ファイル", &["MIX 音源を書き出す…"]);
                    fixture
                        .export_node(Role::Button, "書き出す…")
                        .expect("書き出すのボタン")
                        .click_accesskit();
                    fixture.harness.run_steps(3);
                }
                Interruption::CloseConfirm => {
                    fixture.push_close();
                    fixture.harness.run_steps(3);
                    assert!(fixture.has_label("キャンセル"), "{what}: 前提");
                }
                Interruption::FocusLost => {
                    fixture.send_events(vec![Event::WindowFocused(false)]);
                }
            }
            if release {
                fixture.send_events(vec![up(left)]);
            }
            match interruption {
                Interruption::Guide => fixture.press_button_without_pointer("詳細"),
                Interruption::HideSidePane => {
                    fixture.menu_without_pointer("表示", &["パネル", "右ペイン"]);
                }
                Interruption::CloseConfirm => {
                    fixture.press_button_without_pointer("キャンセル");
                }
                Interruption::FocusLost => {
                    fixture.send_events(vec![Event::WindowFocused(true)]);
                }
                Interruption::Replace | Interruption::Export => {}
            }
            fixture.send_events(vec![moved(right)]);
            assert_eq!(fixture.slider_value(which), 0.0, "{what}");
        }
    }
}

#[test]
fn p22_closing_the_app_ends_the_press() {
    for which in PERCENT {
        let mut fixture = scene("f215-p22-closing", which);
        fixture.save_as("closing");
        let (_, right) = fixture.press_at_the_left_end(which);
        fixture.push_close();
        fixture.harness.run_steps(3);
        assert!(fixture.app().shutting_down_for_test(), "{which:?}: 前提");
        fixture.send_events(vec![moved(right)]);
        assert_eq!(fixture.slider_value(which), 0.0, "{which:?}");
    }
}
