//! パネルの境界の押しを、egui の部品に対しても境界だけのものにする (自前の操作の側は `app/input.rs`)。
//!
//! egui は、押した所に直接当たる部品がないと近くの部品を押し、当たる部品を、押した位置でなくそのフレームの最後の
//! ポインターの位置で決める。 そのため、境界の範囲に押しを受け止める部品を置き (`show`)、境界にかかわる押しと動きが
//! 1 フレームに収まったら、押した後のイベントを次のフレームに送る (`BorderPressPlugin`)。

use eframe::egui::{self, Event, PointerButton, Rect};

/// 表示中の境界の範囲。 右ペイン、下段、トラック一覧の順。
pub type Borders = [Option<Rect>; 3];

/// 押した後のイベントを次のフレームに送る egui のプラグイン。
#[derive(Default)]
pub struct BorderPressPlugin {
    /// 前に描いたフレームの境界の範囲。
    borders: Borders,
    /// 次のフレームに渡すイベント。
    deferred: Vec<Event>,
}

impl egui::Plugin for BorderPressPlugin {
    fn debug_name(&self) -> &'static str {
        "BorderPressPlugin"
    }

    /// 送っておいたイベントを、このフレームのイベントの前に足してから分ける。
    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let mut events = std::mem::take(&mut self.deferred);
        events.append(&mut input.events);
        (input.events, self.deferred) = split_after_press(events, &self.borders);
        if !self.deferred.is_empty() {
            ctx.request_repaint();
        }
    }
}

/// 境界の範囲に押しを受け止める部品を置き、プラグインに範囲を知らせる。 `show_central` の最後に呼ぶ (後に置いた
/// 部品が前面になるので、内側の端ちょうどで隣の部品と同じ距離でも、境界が勝つ)。
pub fn show(ui: &egui::Ui, borders: Borders) {
    // 部品を置くときに egui がプラグインをロックするので、ロックは部品を置く前に放す
    ui.ctx()
        .plugin_or_default::<BorderPressPlugin>()
        .lock()
        .borders = borders;
    for (index, border) in borders.into_iter().enumerate() {
        if let Some(border) = border {
            // ドラッグだけを受ける (`Sense::drag()` はキーボードのフォーカスも受ける)
            ui.interact(
                border,
                egui::Id::unique(("panel_border", index)),
                egui::Sense::DRAG,
            );
        }
    }
}

/// このフレームで渡すイベントと、次のフレームに送るイベントに分ける。 左ボタンの押しのうち、後にポインターの
/// イベントがあり、押した位置か、その後のポインターの位置のどれかが境界の上 (両端を含む) にある最初のものまでを
/// このフレームで渡し、残りは順のまま送る。 そのような押しがなければ、全部を渡す。
fn split_after_press(mut events: Vec<Event>, borders: &Borders) -> (Vec<Event>, Vec<Event>) {
    let pointer_pos = |event: &Event| match event {
        Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => Some(*pos),
        _ => None,
    };
    let on_border = |event: &Event| {
        pointer_pos(event)
            .is_some_and(|pos| borders.iter().flatten().any(|border| border.contains(pos)))
    };
    let split = events.iter().enumerate().position(|(index, event)| {
        let is_press = matches!(
            event,
            Event::PointerButton {
                button: PointerButton::Primary,
                pressed: true,
                ..
            }
        );
        let later = &events[index + 1..];
        is_press
            && later.iter().any(|event| pointer_pos(event).is_some())
            && (on_border(event) || later.iter().any(on_border))
    });
    let deferred = split.map_or_else(Vec::new, |index| events.split_off(index + 1));
    (events, deferred)
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Key, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    /// x 194〜200、y 0〜100 の境界 1 つ。
    fn borders() -> Borders {
        [
            Some(Rect::from_min_max(
                Pos2::new(194.0, 0.0),
                Pos2::new(200.0, 100.0),
            )),
            None,
            None,
        ]
    }

    fn button(x: f32, y: f32, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton {
            pos: Pos2::new(x, y),
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn press(x: f32, y: f32) -> Event {
        button(x, y, PointerButton::Primary, true)
    }

    fn release(x: f32, y: f32) -> Event {
        button(x, y, PointerButton::Primary, false)
    }

    fn moved(x: f32, y: f32) -> Event {
        Event::PointerMoved(Pos2::new(x, y))
    }

    fn escape() -> Event {
        Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[track_caller]
    fn assert_split(events: Vec<Event>, delivered: Vec<Event>, deferred: Vec<Event>) {
        let input = events.clone();
        assert_eq!(
            split_after_press(events, &borders()),
            (delivered, deferred),
            "入力: {input:?}"
        );
    }

    #[test]
    fn a_press_on_the_border_followed_by_a_move_out_is_split_after_the_press() {
        assert_split(
            vec![moved(197.0, 50.0), press(197.0, 50.0), moved(150.0, 50.0)],
            vec![moved(197.0, 50.0), press(197.0, 50.0)],
            vec![moved(150.0, 50.0)],
        );
    }

    #[test]
    fn a_later_pointer_position_on_the_border_splits_the_events_at_both_sides_of_each_edge() {
        // (押した位置, その後の位置, 分かれるか)
        let cases = [
            ((193.0, 50.0), (194.0, 50.0), true),
            ((193.0, 50.0), (193.9, 50.0), false),
            ((207.0, 50.0), (200.0, 50.0), true),
            ((207.0, 50.0), (200.1, 50.0), false),
            ((197.0, 106.0), (197.0, 100.0), true),
            ((197.0, 106.0), (197.0, 100.1), false),
        ];
        for ((px, py), (nx, ny), split) in cases {
            // 後の位置は、動きのイベントでも、ボタンのイベントでもよい
            for later in [moved(nx, ny), release(nx, ny)] {
                let events = vec![press(px, py), later.clone()];
                if split {
                    assert_split(events, vec![press(px, py)], vec![later]);
                } else {
                    assert_split(events.clone(), events, Vec::new());
                }
            }
        }
    }

    #[test]
    fn a_press_on_the_border_with_no_later_pointer_event_is_not_split() {
        for events in [
            vec![press(197.0, 50.0)],
            vec![moved(150.0, 50.0), press(197.0, 50.0)],
            vec![press(197.0, 50.0), Event::WindowFocused(false), escape()],
        ] {
            assert_split(events.clone(), events, Vec::new());
        }
    }

    #[test]
    fn events_far_from_the_border_and_presses_of_other_buttons_are_not_split() {
        for events in [
            vec![press(50.0, 50.0), moved(80.0, 50.0), release(80.0, 50.0)],
            vec![
                button(197.0, 50.0, PointerButton::Secondary, true),
                moved(150.0, 50.0),
            ],
            vec![
                button(197.0, 50.0, PointerButton::Middle, true),
                moved(150.0, 50.0),
            ],
            // 左ボタンを離すイベントの後に続く動きだけでは分けない
            vec![release(197.0, 50.0), moved(150.0, 50.0)],
        ] {
            assert_split(events.clone(), events, Vec::new());
        }
    }

    #[test]
    fn hidden_borders_do_not_split() {
        let events = vec![press(197.0, 50.0), moved(150.0, 50.0)];
        assert_eq!(
            split_after_press(events.clone(), &[None, None, None]),
            (events, Vec::new())
        );
    }

    #[test]
    fn repeated_presses_are_delivered_one_at_a_time_in_the_original_order() {
        // 押す・離す・押す・動く。 1 回目の押しは境界の外でも、後の位置が境界の上なら分ける
        let events = vec![
            press(50.0, 50.0),
            release(50.0, 50.0),
            press(197.0, 50.0),
            moved(150.0, 50.0),
        ];
        let (first, rest) = split_after_press(events, &borders());
        assert_eq!(first, vec![press(50.0, 50.0)]);
        assert_eq!(
            rest,
            vec![release(50.0, 50.0), press(197.0, 50.0), moved(150.0, 50.0)]
        );
        let (second, rest) = split_after_press(rest, &borders());
        assert_eq!(second, vec![release(50.0, 50.0), press(197.0, 50.0)]);
        assert_eq!(rest, vec![moved(150.0, 50.0)]);
        assert_split(rest, vec![moved(150.0, 50.0)], Vec::new());
    }

    #[test]
    fn events_without_a_position_after_the_press_keep_their_order_in_the_next_frame() {
        assert_split(
            vec![
                press(197.0, 50.0),
                Event::WindowFocused(false),
                escape(),
                moved(150.0, 50.0),
            ],
            vec![press(197.0, 50.0)],
            vec![Event::WindowFocused(false), escape(), moved(150.0, 50.0)],
        );
    }

    #[test]
    fn the_hook_prepends_the_deferred_events_and_requests_a_repaint() {
        use eframe::egui::Plugin as _;

        let ctx = egui::Context::default();
        // 起動直後の描画の要求を使い切る
        for _ in 0..3 {
            ctx.run_ui(RawInput::default(), |_| {})
                .drop_without_applying_deltas();
        }
        assert!(!ctx.has_requested_repaint(), "準備");
        let mut plugin = BorderPressPlugin {
            borders: borders(),
            deferred: Vec::new(),
        };

        let mut input = RawInput {
            events: vec![press(197.0, 50.0), moved(150.0, 50.0)],
            ..RawInput::default()
        };
        plugin.input_hook(&ctx, &mut input);
        assert_eq!(input.events, vec![press(197.0, 50.0)]);
        assert!(ctx.has_requested_repaint(), "残りを届ける描画を要求する");

        let mut next = RawInput {
            events: vec![release(150.0, 50.0)],
            ..RawInput::default()
        };
        plugin.input_hook(&ctx, &mut next);
        assert_eq!(next.events, vec![moved(150.0, 50.0), release(150.0, 50.0)]);
    }
}
