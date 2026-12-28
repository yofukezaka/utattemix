//! `再生位置へ戻る` を押した直後の押しを、レーンに渡さないことの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-28-f202-return-button-double-click.md` の検証項目 D1〜D10 と、実装計画の
//! Review Focus)。
//!
//! 場面は、5 本のレーンがボタンの下まで届く `five_lane_scene` に範囲選択を作ったもの。 拡大率 100 px/秒。
//! 時刻は、0.5 秒の境界を確かめるため、描画の前に直接与える (与えた時刻は、次に与えるまで変わらない)。

use egui::accesskit::Role;
use egui::{CursorIcon, Order, PointerButton, Rect};
use vox_core::{FakeOutput, FrameOffset, TrackId};

use super::playback_paging::wheel_lines;
use super::return_to_playhead::{five_lane_scene, rest};
use super::*;

const BUTTON: &str = "再生位置へ戻る";
const STOP: &str = "停止";
const TEMPO: &str = "— BPM";

const LEFT: PointerButton = PointerButton::Primary;
const MIDDLE: PointerButton = PointerButton::Middle;

/// 始まりの時刻 (秒)。 これに足す値は、2 進で割り切れるものにする。
const T0: f64 = 1000.0;

/// 受け止めた押しが変えないもの。
#[derive(Debug, Clone, PartialEq)]
struct LaneState {
    playhead: f64,
    selection: Option<(Seconds, Seconds)>,
    track: Option<TrackId>,
    offsets: Vec<FrameOffset>,
    history: usize,
}

fn button_event(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Fixture {
    fn set_time(&mut self, time: f64) {
        self.harness.input_mut().time = Some(time);
    }

    fn lane_state(&self) -> LaneState {
        LaneState {
            playhead: self.session().playhead_seconds().0,
            selection: self.app().selection(),
            track: self.app().selected_track(),
            offsets: self.offsets(),
            history: self.session().history_len(),
        }
    }

    /// レーンに届いたことが分かるように、範囲選択を作り、1 本目のトラックを選ぶ。
    fn put_marks(&mut self) {
        let first = self.app().layout().lane_tracks[0];
        let app = self.harness.state_mut();
        app.put_selection_for_test(Seconds(1.0), Seconds(3.0));
        app.select_track_for_test(first);
        self.harness.step();
    }

    /// 出ているボタンの四角。 描いたボタンは 1/32 px の目に丸まるので、端ちょうどの点は、丸める前の四角から取る。
    #[track_caller]
    fn guarded_rect(&self) -> Rect {
        let drawn = self.shown_button();
        let rect = must(self.app().layout().return_button, "return_button");
        assert!(
            (rect.min - drawn.min).length() < 0.05 && (rect.max - drawn.max).length() < 0.05,
            "{rect:?} {drawn:?}"
        );
        rect
    }

    /// 出ているボタンを `button` で押して離し、ボタンを消す。 中ボタンはボタンを押さないので、停止で消す。
    #[track_caller]
    fn start_capture(&mut self, button: PointerButton, at: Pos2) {
        self.click_stepping(at, button);
        if button == MIDDLE {
            self.press(STOP);
        }
        self.harness.step();
        assert_eq!(self.return_button(), None, "ボタンは消えた");
    }

    /// `pos` を `button` でクリックしても、何も変わらない。
    #[track_caller]
    fn assert_captured(&mut self, pos: Pos2, button: PointerButton, what: &str) {
        let before = self.lane_state();
        self.click_stepping(pos, button);
        assert_eq!(self.lane_state(), before, "{what}: 受け止める");
    }

    /// `pos` を `button` でクリックすると、レーンに届く: 再生位置が押した x の時刻になり、範囲選択が消える。
    /// 左クリックは、5 本目のトラックを選ぶ (中クリックはトラックを選ばない)。
    #[track_caller]
    fn assert_reaches_lane(&mut self, pos: Pos2, button: PointerButton, what: &str) {
        let lanes = must(self.app().layout().lanes, "lanes");
        let expected = self.app().viewport().start_sec.0 + f64::from(pos.x - lanes.left()) / 100.0;
        let before = self.lane_state();
        assert!(before.selection.is_some(), "{what}: 前提の範囲選択");
        assert!(
            (before.playhead - expected).abs() > 0.1,
            "{what}: 前提の再生位置 {}",
            before.playhead
        );
        let track = if button == LEFT {
            Some(self.app().layout().lane_tracks[4])
        } else {
            before.track
        };
        self.click_stepping(pos, button);
        assert_close(self.session().playhead_seconds().0, expected, what);
        assert_eq!(self.app().selection(), None, "{what}: 範囲選択");
        assert_eq!(self.app().selected_track(), track, "{what}: トラック");
    }

    /// `captured` なら受け止め、そうでなければレーンに届く。
    #[track_caller]
    fn assert_click(&mut self, pos: Pos2, button: PointerButton, captured: bool, what: &str) {
        if captured {
            self.assert_captured(pos, button, what);
        } else {
            self.assert_reaches_lane(pos, button, what);
        }
    }

    /// 「テンポと拍子」のウィンドウを開き、タイトルの行を `pos` へ動かして重ねる。
    #[track_caller]
    fn put_window_over(&mut self, pos: Pos2) {
        self.press(TEMPO);
        let window = self
            .harness
            .get_by_role_and_label(Role::Window, "テンポと拍子")
            .rect();
        let title = Pos2::new(window.center().x, window.top() + 12.0);
        self.drag_stepping(title, pos);
        self.harness.run_steps(3);
        let layer = self.harness.ctx.layer_id_at(pos);
        assert!(
            layer.is_some_and(|layer| layer.order != Order::Background),
            "ウィンドウが手前: {layer:?}"
        );
    }
}

/// 0.5 秒から再生して印 (`put_marks`) を置き、手で 1 画面先へ動かしてボタンを出した場面。 時刻は `T0`。
#[track_caller]
fn scene(label: &str) -> (Fixture, FakeOutput, Rect) {
    let (mut fixture, fake) = five_lane_scene(label);
    rest(&mut fixture);
    fixture.put_marks();
    fixture.set_time(T0);
    fixture.harness.step();
    let rect = fixture.guarded_rect();
    (fixture, fake, rect)
}

/// ボタンの四角の外 (左へ 50 px)。 5 本目のレーンの上。
fn left_of(rect: Rect) -> Pos2 {
    Pos2::new(rect.left() - 50.0, rect.center().y)
}

// ---- D1: 始まりと次の押しの組み合わせ ----

#[test]
fn d1_the_next_press_after_the_button_disappears_is_captured() {
    for first in [LEFT, MIDDLE] {
        for next in [LEFT, MIDDLE] {
            let (mut fixture, _fake, rect) = scene("rg-d1");
            fixture.start_capture(first, rect.center());
            fixture.assert_captured(rect.center(), next, &format!("{first:?} の次の {next:?}"));
        }
    }
}

#[test]
fn d1_presses_and_releases_that_arrive_in_one_draw_do_not_reach_the_lane() {
    for next in [LEFT, MIDDLE] {
        // ボタンが出ている描画に、ダブルクリックがまとまって届く
        let (mut fixture, _fake, rect) = scene("rg-d1-shown");
        let at = rect.center();
        let double_click = |button| {
            vec![
                pointer_moved(at),
                button_event(at, button, true),
                button_event(at, button, false),
                button_event(at, button, true),
                button_event(at, button, false),
            ]
        };
        let before = fixture.lane_state();
        fixture.frame_with(double_click(LEFT));
        fixture.harness.step();
        assert_eq!(fixture.lane_state(), before, "出ている描画");
        assert_eq!(fixture.return_button(), None, "ボタンは消えた");

        // 消えた後の描画に、まとまって届く
        fixture.frame_with(double_click(next));
        assert_eq!(fixture.lane_state(), before, "消えた後の描画: {next:?}");
    }
}

// ---- D2: 四角の端と 1 px 外 ----

#[test]
fn d2_the_edges_of_the_rect_are_captured_and_1px_outside_reaches_the_lane() {
    for (name, captured) in [
        ("左端", true),
        ("右端", true),
        ("上端", true),
        ("下端", true),
        ("左の外", false),
        ("右の外", false),
        ("上の外", false),
        ("下の外", false),
    ] {
        let (mut fixture, _fake, rect) = scene("rg-d2");
        let (x, y) = (rect.center().x, rect.center().y);
        let pos = match name {
            "左端" => Pos2::new(rect.left(), y),
            "右端" => Pos2::new(rect.right(), y),
            "上端" => Pos2::new(x, rect.top()),
            "下端" => Pos2::new(x, rect.bottom()),
            "左の外" => Pos2::new(rect.left() - 1.0, y),
            "右の外" => Pos2::new(rect.right() + 1.0, y),
            "上の外" => Pos2::new(x, rect.top() - 1.0),
            _ => Pos2::new(x, rect.bottom() + 1.0),
        };
        fixture.start_capture(LEFT, rect.center());
        fixture.assert_click(pos, LEFT, captured, name);
    }
}

// ---- D3: 受け止めた押しのドラッグ ----

#[test]
fn d3_dragging_a_captured_press_changes_nothing_and_shows_no_grab_cursor() {
    let (mut fixture, _fake, rect) = scene("rg-d3");
    fixture.start_capture(LEFT, rect.center());
    let before = fixture.lane_state();
    let press = rect.center();
    fixture.pointer_to(press);
    fixture.button_down(press, LEFT);
    assert_eq!(fixture.cursor_icon(), CursorIcon::Default, "押した");
    for (what, to) in [
        ("3 px", press + vec2(3.0, 0.0)),
        ("5 px", press + vec2(5.0, 0.0)),
        ("四角の外", left_of(rect)),
    ] {
        fixture.pointer_to(to);
        assert_eq!(fixture.cursor_icon(), CursorIcon::Default, "{what}");
        assert_eq!(fixture.lane_state(), before, "{what}");
    }
    let border = must(fixture.app().layout().lower_handle, "lower_handle").center();
    fixture.pointer_to(border);
    assert_eq!(
        fixture.cursor_icon(),
        CursorIcon::ResizeVertical,
        "境界の上"
    );
    assert_eq!(fixture.lane_state(), before, "境界の上");

    // 押している間はページ送りが待ち、離すと動く
    fixture.advance_to(12.0);
    fixture.assert_start(0.5, "押している");
    fixture.button_up(border, LEFT);
    fixture.assert_start(10.5, "離した");

    fixture.set_time(T0 + 0.501);
    fixture.assert_reaches_lane(press, LEFT, "0.501 秒");
}

// ---- D4: 0.5 秒 ----

#[test]
fn d4_a_press_is_captured_until_half_a_second_after_the_release() {
    for first in [LEFT, MIDDLE] {
        for next in [LEFT, MIDDLE] {
            for (delay, captured) in [(0.5, true), (0.501, false)] {
                let (mut fixture, _fake, rect) = scene("rg-d4");
                fixture.start_capture(first, rect.center());
                fixture.set_time(T0 + delay);
                let what = format!("{first:?} の {delay} 秒後の {next:?}");
                fixture.assert_click(rect.center(), next, captured, &what);
            }
        }
    }
}

// ---- D5: 連打と長押し ----

#[test]
fn d5_each_captured_release_restarts_the_half_second() {
    for (delay, captured) in [(0.5, true), (0.501, false)] {
        let (mut fixture, _fake, rect) = scene("rg-d5");
        let at = rect.center();
        fixture.start_capture(LEFT, at);
        for (count, later) in [(2, 0.375), (3, 0.75), (4, 1.125)] {
            fixture.set_time(T0 + later);
            fixture.assert_captured(at, LEFT, &format!("{count} 回目"));
        }
        let before = fixture.lane_state();
        fixture.set_time(T0 + 1.5);
        fixture.pointer_to(at);
        fixture.button_down(at, LEFT);
        fixture.set_time(T0 + 3.5);
        fixture.button_up(at, LEFT);
        assert_eq!(fixture.lane_state(), before, "2 秒の長押し");
        fixture.set_time(T0 + 3.5 + delay);
        fixture.assert_click(at, LEFT, captured, &format!("離して {delay} 秒後"));
    }
}

// ---- D6: 押している間にボタンが消える ----

#[test]
fn d6_a_press_held_while_the_button_disappears_counts_from_its_release() {
    for inside in [true, false] {
        for (delay, captured) in [(0.5, true), (0.501, false)] {
            let (mut fixture, _fake, rect) = scene("rg-d6");
            let at = rect.center();
            fixture.pointer_to(at);
            fixture.button_down(at, LEFT);
            fixture.advance_to(12.0);
            assert_eq!(fixture.return_button(), None, "押している間に消える");
            let before = fixture.lane_state();
            let release = if inside { at } else { left_of(rect) };
            fixture.set_time(T0 + 2.0);
            fixture.pointer_to(release);
            fixture.button_up(release, LEFT);
            assert_eq!(fixture.lane_state(), before, "その押し (中で離す {inside})");
            fixture.set_time(T0 + 2.0 + delay);
            let what = format!("中で離す {inside}、{delay} 秒後");
            fixture.assert_click(at, LEFT, captured, &what);
        }
    }
}

#[test]
fn d6_the_other_button_is_captured_while_the_first_is_held() {
    for (first, second) in [(LEFT, MIDDLE), (MIDDLE, LEFT)] {
        for (delay, captured) in [(0.5, true), (0.501, false)] {
            let (mut fixture, _fake, rect) = scene("rg-d6-other");
            let at = rect.center();
            fixture.pointer_to(at);
            fixture.button_down(at, first);
            fixture.advance_to(12.0);
            assert_eq!(fixture.return_button(), None, "押している間に消える");
            let what = format!("{first:?} を押したままの {second:?}、{delay} 秒後");
            let before = fixture.lane_state();
            fixture.set_time(T0 + 5.0);
            fixture.button_down(at, second);
            fixture.set_time(T0 + 6.0);
            fixture.button_up(at, first);
            fixture.set_time(T0 + 7.0);
            fixture.button_up(at, second);
            assert_eq!(fixture.lane_state(), before, "{what}: 受け止める");
            // 後から離した、もう一方の押しから数え直す
            fixture.set_time(T0 + 7.0 + delay);
            fixture.assert_click(at, LEFT, captured, &what);
        }
    }
}

// ---- D7: ホイール ----

#[test]
fn d7_the_wheel_works_while_presses_are_captured() {
    let (mut fixture, _fake, rect) = scene("rg-d7");
    let at = rect.center();
    // 再生位置を 3 秒にして戻る。 1 秒前へ動かしても再生位置は見えたままで、ボタンは出ない
    fixture.advance_to(3.0);
    fixture.start_capture(LEFT, at);
    fixture.assert_start(3.0, "戻った");
    fixture.set_time(T0 + 0.25);
    fixture.wheel_at(at, wheel_lines(-1.0, Modifiers::SHIFT));
    fixture.assert_start(2.0, "押していない間");

    let before = fixture.lane_state();
    fixture.button_down(at, LEFT);
    fixture.frame_with(vec![wheel_lines(1.0, Modifiers::SHIFT)]);
    fixture.assert_start(3.0, "受け止めた押しの間");
    fixture.button_up(at, LEFT);
    assert_eq!(fixture.lane_state(), before, "受け止める");

    fixture.set_time(T0 + 0.751);
    fixture.assert_reaches_lane(at, LEFT, "0.501 秒");
}

// ---- D8: 外の押し、フォーカス、重なったウィンドウ ----

#[test]
fn d8_a_press_outside_reaches_the_lane_and_leaves_the_deadline() {
    for (delay, captured) in [(0.5, true), (0.501, false)] {
        let (mut fixture, _fake, rect) = scene("rg-d8-outside");
        fixture.start_capture(LEFT, rect.center());
        fixture.set_time(T0 + 0.25);
        fixture.assert_reaches_lane(left_of(rect), LEFT, "四角の外");
        fixture.put_marks();
        fixture.set_time(T0 + delay);
        fixture.assert_click(rect.center(), LEFT, captured, &format!("{delay} 秒後"));
    }
}

#[test]
fn d8_losing_the_focus_counts_as_the_release() {
    for late_release in [true, false] {
        for (delay, captured) in [(0.5, true), (0.501, false)] {
            let (mut fixture, _fake, rect) = scene("rg-d8-focus");
            let at = rect.center();
            fixture.start_capture(LEFT, at);
            let before = fixture.lane_state();
            fixture.set_time(T0 + 0.25);
            fixture.pointer_to(at);
            fixture.button_down(at, LEFT);
            fixture.set_time(T0 + 1.0);
            fixture.frame_with(vec![Event::WindowFocused(false)]);
            fixture.frame_with(vec![Event::WindowFocused(true)]);
            if late_release {
                fixture.set_time(T0 + 1.375);
                fixture.button_up(at, LEFT);
            }
            assert_eq!(fixture.lane_state(), before, "失うまで");
            fixture.set_time(T0 + 1.0 + delay);
            let what = format!("後から離す {late_release}、{delay} 秒後");
            fixture.assert_click(at, LEFT, captured, &what);
        }
    }
}

#[test]
fn d8_a_press_on_a_window_over_the_rect_leaves_the_deadline() {
    for covered in [LEFT, MIDDLE] {
        for (delay, captured) in [(0.5, true), (0.501, false)] {
            let (mut fixture, _fake, rect) = scene("rg-d8-window");
            let at = rect.center();
            fixture.start_capture(LEFT, at);
            fixture.put_window_over(at);
            let before = fixture.lane_state();
            fixture.set_time(T0 + 0.25);
            fixture.click_stepping(at, covered);
            assert_eq!(fixture.lane_state(), before, "ウィンドウの上の {covered:?}");
            fixture.press(TEMPO);
            fixture.set_time(T0 + delay);
            let what = format!("ウィンドウの上の {covered:?} の後、{delay} 秒後");
            fixture.assert_click(at, LEFT, captured, &what);
        }
    }
}

// ---- D9: 始まらないもの ----

#[test]
fn d9_the_capture_does_not_start_without_a_press_on_the_button() {
    for case in [
        "重なったウィンドウの上の押し",
        "外で押して上で離す",
        "右ボタン",
        "読み上げの押下",
        "停止",
    ] {
        let (mut fixture, _fake, rect) = scene("rg-d9");
        let at = rect.center();
        match case {
            "重なったウィンドウの上の押し" => {
                fixture.put_window_over(at);
                fixture.click_stepping(at, LEFT);
                fixture.press(TEMPO);
                fixture.advance_to(12.0);
            }
            "外で押して上で離す" => {
                let status = must(fixture.app().layout().status, "status");
                let outside = Pos2::new(status.right() - 5.0, status.center().y);
                fixture.pointer_to(outside);
                fixture.button_down(outside, LEFT);
                fixture.pointer_to(at);
                fixture.button_up(at, LEFT);
                fixture.advance_to(12.0);
            }
            "右ボタン" => {
                fixture.click_stepping(at, PointerButton::Secondary);
                fixture.advance_to(12.0);
            }
            "読み上げの押下" => {
                let button = fixture.query_part(Role::Button, BUTTON);
                assert!(button.is_some(), "ボタンが出ている");
                if let Some(button) = button {
                    button.click_accesskit();
                }
                fixture.harness.run_steps(3);
            }
            _ => fixture.press(STOP),
        }
        fixture.harness.step();
        assert_eq!(fixture.return_button(), None, "{case}: ボタンは消えた");
        fixture.assert_reaches_lane(at, LEFT, case);
    }
}

// ---- D10: また出たボタン、つかめる形 ----

#[test]
fn d10_the_button_that_shows_again_can_be_pressed_and_the_lane_can_be_grabbed() {
    let (mut fixture, _fake, rect) = scene("rg-d10");
    let at = rect.center();
    fixture.start_capture(LEFT, at);
    fixture.pointer_to(at);
    fixture.harness.step();
    assert_eq!(fixture.cursor_icon(), CursorIcon::Grab, "押していない");

    fixture.set_time(T0 + 0.25);
    fixture.page_forward_by_hand();
    fixture.assert_start(10.5, "手で動かした");
    let again = fixture.guarded_rect();
    let before = fixture.lane_state();
    fixture.click_stepping(again.center(), LEFT);
    fixture.assert_start(0.5, "再生位置に戻る");
    assert_eq!(fixture.lane_state(), before);
}

// ---- Review Focus: 「離す」が届かない ----

/// 描画しない間に離すと、アプリに「離す」が届かない。 そのボタンを押している扱いのまま、もう一方の押しを
/// 受け止め続けない。
#[test]
fn a_release_missed_between_draws_does_not_keep_the_capture() {
    let (mut fixture, _fake, rect) = scene("rg-missed");
    let at = rect.center();
    fixture.pointer_to(at);
    fixture.button_down(at, MIDDLE);
    // egui の入力の状態だけを進めて、アプリには出来事を届けない
    let ctx = fixture.harness.ctx.clone();
    let mut input = fixture.harness.input_mut().clone();
    input.events = vec![button_event(at, MIDDLE, false)];
    let _ = ctx.run_ui(input, |_| {});
    fixture.advance_to(12.0);
    assert_eq!(fixture.return_button(), None, "再生位置が見えて消える");
    fixture.set_time(T0 + 5.0);
    fixture.assert_reaches_lane(at, LEFT, "離すが届かなかった後");
}
