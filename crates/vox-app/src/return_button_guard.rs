//! `再生位置へ戻る` のボタンを押して離した直後に、ボタンがあった四角の中で始めた左と中の押しを、レーンに渡さない
//! 判定 (feature doc f202)。 egui の `Context` に触れない状態機械で、押す・離す・フォーカスの喪失を、届いた順に
//! 1 つずつ知らせる。

use eframe::egui::{NUM_POINTER_BUTTONS, PointerButton, Pos2, Rect};

/// 受け止める間隔 (秒)。 ちょうどを含む。
const GUARD_SECONDS: f64 = 0.5;

/// 受け止めの状態。
#[derive(Debug, Default)]
pub struct ReturnButtonGuard {
    /// 始まりの押しの時点のボタンの四角。 始まるまでは `None`。
    rect: Option<Rect>,
    /// 始まりの押しか受け止めた押しのうち、まだ離していないボタン (添字は `PointerButton as usize`)。
    held: [bool; NUM_POINTER_BUTTONS],
    /// 始まりの押しか受け止めた押しを、最後に離した時刻。
    released_at: Option<f64>,
}

/// 左か中の押し 1 つ。
pub struct GuardPress {
    pub button: PointerButton,
    pub pos: Pos2,
    pub time: f64,
    /// 今出ているボタンの四角 (`Layout::return_button`)。
    pub shown: Option<Rect>,
    /// ほかの層 (ウィンドウやメニュー) に隠れていないか (`panels::is_base_layer_at`)。
    pub on_base_layer: bool,
}

impl ReturnButtonGuard {
    /// 押しを知らせる。 レーンに渡さない押しなら真。
    pub fn press(&mut self, press: &GuardPress) -> bool {
        let button = press.button as usize;
        // 同じボタンの前の押しは、「離す」が届いていなくても終わっている (期限は延ばさない)
        self.held[button] = false;
        if !press.on_base_layer {
            return false;
        }
        if let Some(shown) = press.shown.filter(|rect| rect.contains(press.pos)) {
            // 出ているボタンの上の押しは、新しい始まり
            self.rect = Some(shown);
            self.released_at = None;
        } else {
            let inside = self.rect.is_some_and(|rect| rect.contains(press.pos));
            let in_time = self.is_holding()
                || self
                    .released_at
                    .is_some_and(|released| press.time - released <= GUARD_SECONDS);
            if !(inside && in_time) {
                return false;
            }
        }
        self.held[button] = true;
        true
    }

    /// ボタンを離したことを知らせる。 始まりの押しか受け止めた押しなら、ここから数え直す。
    pub fn release(&mut self, button: PointerButton, time: f64) {
        if std::mem::take(&mut self.held[button as usize]) {
            self.released_at = Some(time);
        }
    }

    /// ウィンドウがフォーカスを失ったことを知らせる。 押している押しは、ここで離したとみなす。
    pub fn focus_lost(&mut self, time: f64) {
        if self.is_holding() {
            self.held = [false; NUM_POINTER_BUTTONS];
            self.released_at = Some(time);
        }
    }

    /// `is_held(button)` が偽のボタンの印を、期限を延ばさずに消す。
    pub fn forget_missing_releases(&mut self, is_held: impl Fn(PointerButton) -> bool) {
        for button in [PointerButton::Primary, PointerButton::Middle] {
            self.held[button as usize] &= is_held(button);
        }
    }

    /// 始まりの押しか受け止めた押しを、押している最中か。
    fn is_holding(&self) -> bool {
        self.held.contains(&true)
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{PointerButton, Pos2, Rect, pos2};

    use super::*;

    const LEFT: PointerButton = PointerButton::Primary;
    const MIDDLE: PointerButton = PointerButton::Middle;
    const INSIDE: Pos2 = pos2(160.0, 216.0);
    const OUTSIDE: Pos2 = pos2(50.0, 216.0);

    fn button_rect() -> Rect {
        Rect::from_min_max(pos2(100.0, 200.0), pos2(220.0, 232.0))
    }

    /// 画面の土台の上の押し。 `shown` は今出ているボタンの四角。
    fn press(
        guard: &mut ReturnButtonGuard,
        button: PointerButton,
        pos: Pos2,
        time: f64,
        shown: Option<Rect>,
    ) -> bool {
        guard.press(&GuardPress {
            button,
            pos,
            time,
            shown,
            on_base_layer: true,
        })
    }

    /// 出ているボタンを左で押して、`time` に離した状態。
    fn started(time: f64) -> ReturnButtonGuard {
        let mut guard = ReturnButtonGuard::default();
        press(&mut guard, LEFT, INSIDE, time, Some(button_rect()));
        guard.release(LEFT, time);
        guard
    }

    #[test]
    fn a_press_on_the_shown_button_is_captured() {
        for button in [LEFT, MIDDLE] {
            let mut guard = ReturnButtonGuard::default();
            assert!(
                press(&mut guard, button, INSIDE, 1.0, Some(button_rect())),
                "{button:?}"
            );
        }
    }

    #[test]
    fn a_press_within_half_a_second_of_the_release_is_captured() {
        for button in [LEFT, MIDDLE] {
            let mut guard = started(10.0);
            assert!(
                press(&mut guard, button, INSIDE, 10.5, None),
                "{button:?}: 10.5"
            );
            let mut guard = started(10.0);
            assert!(
                !press(&mut guard, button, INSIDE, 10.501, None),
                "{button:?}: 10.501"
            );
        }
    }

    #[test]
    fn the_edges_of_the_rect_are_inside_and_1px_outside_is_not() {
        for (pos, expected) in [
            (pos2(100.0, 216.0), true),
            (pos2(220.0, 216.0), true),
            (pos2(160.0, 200.0), true),
            (pos2(160.0, 232.0), true),
            (pos2(99.0, 216.0), false),
            (pos2(221.0, 216.0), false),
            (pos2(160.0, 199.0), false),
            (pos2(160.0, 233.0), false),
        ] {
            let mut guard = started(10.0);
            assert_eq!(
                press(&mut guard, LEFT, pos, 10.1, None),
                expected,
                "{pos:?}"
            );
        }
    }

    #[test]
    fn each_captured_release_restarts_the_half_second() {
        for (time, expected) in [(13.5, true), (13.501, false)] {
            let mut guard = started(10.0);
            assert!(press(&mut guard, LEFT, INSIDE, 10.4, None), "10.4");
            guard.release(LEFT, 13.0);
            assert_eq!(
                press(&mut guard, LEFT, INSIDE, time, None),
                expected,
                "{time}"
            );
        }
    }

    #[test]
    fn another_button_is_captured_while_the_first_is_held() {
        let mut guard = ReturnButtonGuard::default();
        press(&mut guard, LEFT, INSIDE, 10.0, Some(button_rect()));
        assert!(
            press(&mut guard, MIDDLE, INSIDE, 110.0, None),
            "左を押したまま"
        );
        guard.release(LEFT, 111.0);
        assert!(
            press(&mut guard, LEFT, INSIDE, 300.0, None),
            "中を押している間"
        );
    }

    #[test]
    fn a_press_outside_leaves_the_deadline() {
        for (time, expected) in [(10.5, true), (10.501, false)] {
            let mut guard = started(10.0);
            assert!(!press(&mut guard, LEFT, OUTSIDE, 10.2, None), "外");
            guard.release(LEFT, 10.4);
            assert_eq!(
                press(&mut guard, LEFT, INSIDE, time, None),
                expected,
                "{time}"
            );
        }
    }

    #[test]
    fn a_covered_press_leaves_the_deadline() {
        for (time, expected) in [(10.5, true), (10.501, false)] {
            let mut guard = started(10.0);
            let covered = GuardPress {
                button: LEFT,
                pos: INSIDE,
                time: 10.2,
                shown: None,
                on_base_layer: false,
            };
            assert!(!guard.press(&covered), "隠れた所");
            guard.release(LEFT, 10.4);
            assert_eq!(
                press(&mut guard, LEFT, INSIDE, time, None),
                expected,
                "{time}"
            );
        }
    }

    #[test]
    fn losing_focus_counts_as_a_release_and_a_later_release_does_not_extend() {
        for (time, expected) in [(20.5, true), (20.501, false)] {
            let mut guard = ReturnButtonGuard::default();
            press(&mut guard, LEFT, INSIDE, 19.0, Some(button_rect()));
            guard.focus_lost(20.0);
            guard.release(LEFT, 20.4);
            assert_eq!(
                press(&mut guard, LEFT, INSIDE, time, None),
                expected,
                "{time}"
            );
        }
    }

    #[test]
    fn losing_focus_without_a_held_press_leaves_the_deadline() {
        let mut guard = started(10.0);
        guard.focus_lost(10.4);
        assert!(!press(&mut guard, LEFT, INSIDE, 10.501, None));
    }

    #[test]
    fn a_missing_release_does_not_capture_the_next_press_of_the_same_button() {
        let mut guard = ReturnButtonGuard::default();
        press(&mut guard, LEFT, INSIDE, 10.0, Some(button_rect()));
        assert!(!press(&mut guard, LEFT, INSIDE, 10.1, None), "同じボタン");
        assert!(!press(&mut guard, MIDDLE, INSIDE, 10.2, None), "続く中");
    }

    #[test]
    fn forgetting_missing_releases_ends_the_capture_without_extending_it() {
        for (still_held, expected) in [(false, false), (true, true)] {
            let mut guard = ReturnButtonGuard::default();
            press(&mut guard, LEFT, INSIDE, 10.0, Some(button_rect()));
            guard.forget_missing_releases(|_| still_held);
            assert_eq!(
                press(&mut guard, MIDDLE, INSIDE, 10.1, None),
                expected,
                "押している {still_held}"
            );
        }
        // 前に離した時刻からの期限は、そのまま
        for (time, expected) in [(10.5, true), (10.501, false)] {
            let mut guard = started(10.0);
            assert!(press(&mut guard, LEFT, INSIDE, 10.3, None), "10.3");
            guard.forget_missing_releases(|_| false);
            assert_eq!(
                press(&mut guard, LEFT, INSIDE, time, None),
                expected,
                "{time}"
            );
        }
    }

    #[test]
    fn the_next_shown_button_starts_over_with_its_own_rect() {
        let new_rect = Rect::from_min_max(pos2(300.0, 200.0), pos2(420.0, 232.0));
        for (pos, expected) in [(pos2(360.0, 216.0), true), (INSIDE, false)] {
            let mut guard = started(10.0);
            assert!(
                press(&mut guard, LEFT, pos2(360.0, 216.0), 20.0, Some(new_rect)),
                "新しいボタン"
            );
            guard.release(LEFT, 20.0);
            assert_eq!(
                press(&mut guard, LEFT, pos, 20.1, None),
                expected,
                "{pos:?}"
            );
        }
    }

    #[test]
    fn a_press_beside_the_button_does_not_start_the_capture() {
        let mut guard = ReturnButtonGuard::default();
        assert!(!press(&mut guard, LEFT, OUTSIDE, 10.0, Some(button_rect())));
        guard.release(LEFT, 10.0);
        assert!(!press(&mut guard, LEFT, INSIDE, 10.1, None));
    }
}
