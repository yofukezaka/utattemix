//! 再生中のページ送りの画面のテスト (feature doc `docs/superpowers/specs/2026-12-26-f192-playback-paging.md` の
//! 検証項目と、実装計画の Review Focus)。
//!
//! 拡大率 100 px/秒、表示幅 1000 px (1 画面 10 秒)。 曲は、断らなければ 48000 Hz の 40 秒の無音。 期待値は literal。
//! 再生中は次の描画が要求され続けるので、出来事を 1 つずつ 1 回の描画で渡して進める (`run` は使わない)。
//! 再生位置は、コールバックで進めるか、`Session::seek` で先へ置く (どちらも画面の操作の印は付かない)。

use egui::accesskit::Role;
use egui::{Key, PointerButton, Rect};
use vox_core::{Command, FakeOutput, FrameOffset};

use super::audio::{read_left, speakers};
use super::loop_from_selection::{block_reopen, finish_reopen};
use super::note_selection::at;
use super::vocal_editor::{SCROLL_NOTCHES, near, note_a};
use super::*;
use crate::side_pane::SidePaneMode;

const PLAY: &str = "再生";
const PAUSE: &str = "一時停止";
const STOP: &str = "停止";
const TO_START: &str = "先頭へ";

/// 曲の長さ `seconds` 秒の場面。
pub(super) fn paging_scene(label: &str, seconds: usize) -> (Fixture, FakeOutput) {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio(label, &fake, None);
    let path = fixture.tmp.write(
        "paging.wav",
        &wav_pcm16(1, 48000, &vec![0; seconds * 48000]),
    );
    fixture.load(&path);
    fixture.calibrate_default(Some(1000.0));
    (fixture, fake)
}

pub(super) fn button_event(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn space_key() -> Event {
    Event::Key {
        key: Key::Space,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn wheel_event(unit: MouseWheelUnit, delta: egui::Vec2, modifiers: Modifiers) -> Event {
    Event::MouseWheel {
        unit,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers,
    }
}

/// 手前へ `toward_user` 行のホイール。
pub(super) fn wheel_lines(toward_user: f32, modifiers: Modifiers) -> Event {
    wheel_event(MouseWheelUnit::Line, vec2(0.0, -toward_user), modifiers)
}

impl Fixture {
    fn shown_start(&self) -> f64 {
        self.app().viewport().start_sec.0
    }

    fn shown_scale(&self) -> f64 {
        self.app().viewport().pixels_per_second
    }

    #[track_caller]
    pub(super) fn assert_start(&self, expected: f64, what: &str) {
        let actual = self.shown_start();
        assert!(
            (actual - expected).abs() < 1e-9,
            "{what}: 表示開始時刻は actual {actual}, expected {expected}"
        );
    }

    /// 再生位置 `seconds` から再生を始める。
    #[track_caller]
    pub(super) fn play_at(&mut self, seconds: f64) {
        self.session_mut().seek(Seconds(seconds));
        self.harness.step();
        self.press(PLAY);
        assert!(self.session().is_playing(), "再生中");
    }

    /// 再生位置を `seconds` に置いて、1 回だけ描画する。
    pub(super) fn advance_to(&mut self, seconds: f64) {
        self.session_mut().seek(Seconds(seconds));
        self.harness.step();
    }

    pub(super) fn pointer_to(&mut self, pos: Pos2) {
        self.frame_with(vec![Event::PointerMoved(pos)]);
    }

    pub(super) fn button_down(&mut self, pos: Pos2, button: PointerButton) {
        self.frame_with(vec![button_event(pos, button, true)]);
    }

    pub(super) fn button_up(&mut self, pos: Pos2, button: PointerButton) {
        self.frame_with(vec![button_event(pos, button, false)]);
    }

    pub(super) fn click_stepping(&mut self, pos: Pos2, button: PointerButton) {
        self.pointer_to(pos);
        self.button_down(pos, button);
        self.button_up(pos, button);
    }

    /// ポインターを `pos` に置いて、ホイールのイベントを 1 回の描画で渡す。
    pub(super) fn wheel_at(&mut self, pos: Pos2, event: Event) {
        self.pointer_to(pos);
        self.frame_with(vec![event]);
    }

    /// スクロールバーの x の位置をクリックする (つまみより右なら、1 画面先へ)。
    pub(super) fn click_scrollbar(&mut self, x: f32) {
        let pos = self.scrollbar_pos(x);
        self.click_stepping(pos, PointerButton::Primary);
    }

    /// 手で (溝のクリックで) 1 画面先へ動かす。
    pub(super) fn page_forward_by_hand(&mut self) {
        self.click_scrollbar(600.0);
    }

    fn drag_thumb_by(&mut self, delta_px: f32) {
        let from = self.scrollbar_pos(100.0);
        let to = from + vec2(delta_px, 0.0);
        self.pointer_to(from);
        self.button_down(from, PointerButton::Primary);
        self.pointer_to(to);
        self.button_up(to, PointerButton::Primary);
    }

    fn click_part_stepping(&mut self, role: Role, label: &str) {
        let node = self
            .harness
            .query_all_by_role_and_label(role, label)
            .find(|node| in_menu_popup(node) && !self.is_menu_bar_button(node));
        assert!(node.is_some(), "「{label}」の項目が表示されている");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run_steps(3);
    }

    /// 「表示」>「パネル」の項目を、再生中のまま押す。
    fn toggle_panel_stepping(&mut self, item: &str) {
        let bar = self
            .harness
            .query_all_by_label("表示")
            .find(|node| self.is_menu_bar_button(node));
        assert!(bar.is_some(), "「表示」のメニューがある");
        if let Some(bar) = bar {
            bar.click();
        }
        self.harness.run_steps(3);
        let submenu = self
            .harness
            .query_all_by_label_contains("パネル")
            .find(|node| in_menu_popup(node));
        assert!(submenu.is_some(), "「パネル」のサブメニューがある");
        if let Some(submenu) = submenu {
            submenu.click();
        }
        self.harness.run_steps(3);
        self.click_part_stepping(Role::CheckBox, item);
    }

    /// 開始位置補正を `samples` にして、曲の長さを変える (描画はしない)。
    fn set_first_offset(&mut self, samples: i64) {
        let samples = FrameOffset(samples);
        let track = self.session().document().tracks()[0].id;
        assert!(
            self.session_mut()
                .apply(Command::SetOffset { track, samples })
        );
    }

    /// 再生位置の線の (x, 上端, 下端)。 x はタイムラインの左端から。
    fn playhead_lines(&self) -> Vec<(f32, f32, f32)> {
        let origin = must(self.app().layout().timeline, "timeline").left();
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == PLAYHEAD_COLOR && points[0].x == points[1].x =>
                {
                    Some((
                        points[0].x - origin,
                        points[0].y.min(points[1].y),
                        points[0].y.max(points[1].y),
                    ))
                }
                _ => None,
            })
            .collect()
    }

    /// 再生位置の線が、時間ルーラー・レーン・ボーカル編集のすべてにあり、どれも x = `x` にある。
    #[track_caller]
    fn assert_playhead_drawn_at(&self, x: f32) {
        let layout = self.app().layout();
        let areas: [(&str, Rect); 3] = [
            ("時間ルーラー", must(layout.ruler, "ruler")),
            ("レーン", must(layout.lanes, "lanes")),
            (
                "ボーカル編集",
                must(layout.vocal_editor_area, "vocal_editor_area"),
            ),
        ];
        let lines = self.playhead_lines();
        for (name, area) in areas {
            let y = area.center().y;
            assert!(
                lines.iter().any(|line| line.1 <= y && y <= line.2),
                "{name} に再生位置の線がある: {lines:?}"
            );
        }
        assert!(
            lines.iter().all(|line| near(line.0, x)),
            "再生位置の線の x は {x}: {lines:?}"
        );
    }
}

// ---- P1・P11: 右端を越えた描画のうちに、同じ位置に動く ----

#[test]
fn p1_p11_the_ruler_lanes_and_vocal_editor_move_in_the_same_draw() {
    let (mut fixture, fake) = paging_scene("pg-p1", 40);
    fixture.play_at(9.9);
    fixture.assert_start(0.0, "始まり");

    // 9.99 秒まで進む (右端の手前)
    read_left(&fake, 4320);
    fixture.harness.step();
    fixture.assert_start(0.0, "右端の手前");
    fixture.assert_playhead_drawn_at(999.0);

    // 10.01 秒まで進む。 次の 1 回の描画で、すべてが新しい表示になる
    read_left(&fake, 960);
    fixture.harness.step();
    fixture.assert_start(10.0, "右端を越えた描画");
    fixture.assert_playhead_drawn_at(1.0);
    assert_eq!(fixture.shown_scale(), 100.0);
}

// ---- P4: 手の操作 ----

/// 表示開始時刻 0、再生位置 0.5 秒で再生している場面に `operate` をし、再生位置が外になった後、表示が動かない。
#[track_caller]
fn assert_rests_after(
    label: &str,
    operate: impl FnOnce(&mut Fixture),
    expected_start: f64,
    expected_scale: f64,
) {
    let (mut fixture, _fake) = paging_scene("pg-p4-rest", 40);
    fixture.play_at(0.5);
    operate(&mut fixture);
    fixture.assert_start(expected_start, &format!("{label}: 手で動かした位置"));
    assert_eq!(fixture.shown_scale(), expected_scale, "{label}: 拡大率");
    // 休んでいなければ、右端を越えた所で動く
    fixture.advance_to(30.0);
    fixture.assert_start(expected_start, &format!("{label}: 休んでいる"));
}

#[test]
fn p4_wheels_that_hide_the_playhead_stop_the_paging() {
    assert_rests_after(
        "Shift+ホイール",
        |fixture| {
            let pos = fixture.lanes_pos(800.0, 10.0);
            fixture.wheel_at(pos, wheel_lines(1.0, Modifiers::SHIFT));
        },
        1.0,
        100.0,
    );
    assert_rests_after(
        "横ホイール",
        |fixture| {
            let pos = fixture.lanes_pos(800.0, 10.0);
            fixture.wheel_at(
                pos,
                wheel_event(MouseWheelUnit::Point, vec2(-40.0, 0.0), Modifiers::NONE),
            );
        },
        1.0,
        100.0,
    );
    assert_rests_after(
        "タイムラインの上の Ctrl+ホイール",
        |fixture| {
            let pos = fixture.lanes_pos(800.0, 10.0);
            fixture.wheel_at(pos, wheel_lines(-4.0, Modifiers::CTRL));
        },
        4.0,
        200.0,
    );
    assert_rests_after(
        "ボーカル編集の上の Ctrl+ホイール",
        |fixture| {
            let pos = at(fixture, 800.0, 100.0);
            fixture.wheel_at(pos, wheel_lines(-4.0, Modifiers::CTRL));
        },
        4.0,
        200.0,
    );
}

#[test]
fn p4_the_scrollbar_the_buttons_and_the_menu_stop_the_paging() {
    assert_rests_after("つまみ", |fixture| fixture.drag_thumb_by(113.0), 5.0, 100.0);
    assert_rests_after("溝", |fixture| fixture.page_forward_by_hand(), 10.0, 100.0);
    assert_rests_after("拡大のボタン", |fixture| fixture.press("拡大"), 2.5, 200.0);
    assert_rests_after(
        "「表示」>「拡大」",
        |fixture| fixture.choose_menu_item_stepping("表示", "拡大"),
        2.5,
        200.0,
    );
}

#[test]
fn p4_zooming_without_moving_the_start_also_stops_the_paging() {
    let (mut fixture, _fake) = paging_scene("pg-p4-scale", 40);
    fixture.play_at(8.0);
    // 左端を固定して拡大する。 表示開始時刻は 0 のまま、表示は 5 秒になる
    let pos = fixture.lanes_pos(0.0, 10.0);
    fixture.wheel_at(pos, wheel_lines(-4.0, Modifiers::CTRL));
    fixture.assert_start(0.0, "拡大の後");
    assert_eq!(fixture.shown_scale(), 200.0);
    fixture.advance_to(30.0);
    fixture.assert_start(0.0, "休んでいる");
}

/// 「縮小」は見えている再生位置を外へ出さないので、押した所で再生位置を外へ置いてから離す。
#[test]
fn p4_zooming_out_with_the_playhead_outside_stops_the_paging() {
    for from_menu in [false, true] {
        let (mut fixture, _fake) = paging_scene("pg-p4-out", 40);
        fixture.play_at(5.0);
        if from_menu {
            let bar = fixture
                .harness
                .query_all_by_label("表示")
                .find(|node| fixture.is_menu_bar_button(node));
            assert!(bar.is_some(), "「表示」のメニューがある");
            if let Some(bar) = bar {
                bar.click();
            }
            fixture.harness.run_steps(3);
        }
        let pos = {
            let node = fixture
                .harness
                .query_all_by_role_and_label(Role::Button, "縮小")
                .find(|node| in_menu_popup(node) == from_menu);
            assert!(node.is_some(), "「縮小」がある (menu {from_menu})");
            node.map_or(Pos2::ZERO, |node| node.rect().center())
        };
        fixture.pointer_to(pos);
        fixture.button_down(pos, PointerButton::Primary);
        fixture.advance_to(30.0);
        fixture.button_up(pos, PointerButton::Primary);
        assert_eq!(fixture.shown_scale(), 50.0, "menu {from_menu}: 縮小した");
        // 休んでいなければ、20 秒の 1 画面分動く
        fixture.assert_start(0.0, &format!("menu {from_menu}"));
    }
}

/// 「全体を表示」は、表示に収まらないほど長い曲 (2520 秒) でだけ、再生位置を外へ出せる。
#[test]
fn p4_fitting_a_very_long_song_stops_the_paging() {
    for from_menu in [false, true] {
        let (mut fixture, _fake) = paging_scene("pg-p4-fit", 40);
        fixture.set_first_offset(2480 * 48000);
        fixture.harness.run();
        fixture.play_at(2100.0);
        fixture.assert_start(2100.0, "始まり");
        if from_menu {
            fixture.choose_menu_item_stepping("表示", "全体を表示");
        } else {
            fixture.press("全体を表示");
        }
        assert_eq!(fixture.shown_scale(), 0.5, "menu {from_menu}");
        fixture.assert_start(0.0, &format!("menu {from_menu}: 休んでいる"));
        fixture.advance_to(2101.0);
        fixture.assert_start(0.0, &format!("menu {from_menu}: 休んだまま"));
    }
}

/// 手で動かしても再生位置が見えていれば休まず、右端から出ると動く。
#[track_caller]
fn assert_keeps_paging_after(
    label: &str,
    playhead: f64,
    operate: impl FnOnce(&mut Fixture),
    moved_start: f64,
    past_edge: f64,
    paged_start: f64,
) {
    let (mut fixture, _fake) = paging_scene("pg-p4-keep", 40);
    fixture.play_at(playhead);
    operate(&mut fixture);
    fixture.assert_start(moved_start, &format!("{label}: 手で動かした位置"));
    fixture.advance_to(past_edge);
    fixture.assert_start(paged_start, &format!("{label}: 右端を越えた"));
}

#[test]
fn p4_a_hand_move_that_keeps_the_playhead_visible_does_not_stop_the_paging() {
    assert_keeps_paging_after(
        "Shift+ホイール",
        5.0,
        |fixture| {
            let pos = fixture.lanes_pos(800.0, 10.0);
            fixture.wheel_at(pos, wheel_lines(1.0, Modifiers::SHIFT));
        },
        1.0,
        11.001,
        11.0,
    );
    assert_keeps_paging_after(
        "Ctrl+ホイール",
        5.0,
        |fixture| {
            let pos = fixture.lanes_pos(500.0, 10.0);
            fixture.wheel_at(pos, wheel_lines(-4.0, Modifiers::CTRL));
        },
        2.5,
        7.501,
        7.5,
    );
    assert_keeps_paging_after(
        "つまみ",
        7.0,
        |fixture| fixture.drag_thumb_by(113.0),
        5.0,
        15.001,
        15.0,
    );
    assert_keeps_paging_after(
        "拡大のボタン",
        5.0,
        |fixture| fixture.press("拡大"),
        2.5,
        7.501,
        7.5,
    );
    assert_keeps_paging_after(
        "縮小のボタン",
        5.0,
        |fixture| fixture.press("縮小"),
        0.0,
        20.001,
        20.0,
    );
}

// ---- P5: 再開 ----

#[test]
fn p5_a_click_in_the_view_resumes_the_paging() {
    for button in [PointerButton::Primary, PointerButton::Middle] {
        let (mut fixture, _fake) = paging_scene("pg-p5", 40);
        fixture.play_at(0.5);
        fixture.page_forward_by_hand();
        fixture.assert_start(10.0, "休んでいる");
        // 表示の中の 13 秒へ移る
        let pos = if button == PointerButton::Primary {
            fixture.ruler_pos(300.0)
        } else {
            fixture.lanes_pos(300.0, 10.0)
        };
        fixture.click_stepping(pos, button);
        assert_close(fixture.session().playhead_seconds().0, 13.0, "移った先");
        fixture.assert_start(10.0, "クリックでは動かない");
        fixture.advance_to(20.001);
        fixture.assert_start(20.0, &format!("{button:?}: 再開している"));
    }
}

// ---- P6: 手の操作でない変化 ----

#[test]
fn p6_a_narrower_timeline_pages_when_the_playhead_falls_off() {
    for change in ["ウィンドウの幅", "トラック一覧の幅", "右ペインの幅"] {
        let (mut fixture, _fake) = paging_scene("pg-p6-width", 40);
        fixture.play_at(5.0);
        // 9 秒は、幅 800 px (8 秒) の外
        fixture.advance_to(9.0);
        fixture.assert_start(0.0, "変える前");
        let list = fixture.app().track_list_width() as f32;
        let side = fixture.app().side_pane_width() as f32;
        match change {
            "ウィンドウの幅" => {
                let size = fixture.size - vec2(200.0, 0.0);
                fixture.harness.set_size(size);
            }
            "トラック一覧の幅" => {
                fixture
                    .harness
                    .state_mut()
                    .set_pane_widths(list + 200.0, side);
            }
            _ => {
                fixture
                    .harness
                    .state_mut()
                    .set_pane_widths(list, side + 200.0);
            }
        }
        fixture.harness.step();
        assert_close(fixture.app().timeline_width(), 800.0, change);
        fixture.assert_start(8.0, &format!("{change}: 1 画面分"));
    }
}

#[test]
fn p6_showing_and_hiding_the_panels_does_not_stop_the_paging() {
    for item in ["トラック一覧", "右ペイン"] {
        let (mut fixture, _fake) = paging_scene("pg-p6-panel", 40);
        fixture.play_at(5.0);
        fixture.toggle_panel_stepping(item);
        let wide = fixture.app().timeline_width();
        assert!(wide > 1150.0, "{item}: 隠すと広くなる: {wide}");
        fixture.assert_start(0.0, "隠した");
        // 広いときは表示の中、元の幅では外
        fixture.advance_to(11.0);
        fixture.assert_start(0.0, "広いので見えている");
        fixture.toggle_panel_stepping(item);
        assert_close(fixture.app().timeline_width(), 1000.0, item);
        fixture.assert_start(10.0, &format!("{item}: 出すと 1 画面分"));
    }
}

#[test]
fn p6_a_change_of_the_song_length_does_not_stop_the_paging() {
    let (mut fixture, _fake) = paging_scene("pg-p6-len", 40);
    fixture.play_at(5.0);
    fixture.session_mut().set_loop(true);
    fixture.advance_to(12.0);
    fixture.assert_start(10.0, "1 画面先");
    // 曲を 15 秒にし、同じ描画で再生位置を 2 秒へ戻す。 表示開始時刻は 5 秒に縮み、再生位置は表示の外になるので、
    // 手の操作と数えていれば休んで 5 秒のままになる
    fixture.set_first_offset(-25 * 48000);
    fixture.session_mut().seek(Seconds(2.0));
    fixture.harness.step();
    fixture.assert_start(2.0, "戻った先が左端");
}

/// 端で止まって表示が動かなかった手の操作では、休まない。 同じ描画で再生位置が右端を越える。
#[test]
fn p6_a_wheel_or_thumb_stopped_at_the_end_does_not_stop_the_paging() {
    for (name, event) in [
        ("Shift+ホイール", wheel_lines(-1.0, Modifiers::SHIFT)),
        (
            "横ホイール",
            wheel_event(MouseWheelUnit::Point, vec2(40.0, 0.0), Modifiers::NONE),
        ),
    ] {
        let (mut fixture, _fake) = paging_scene("pg-p6-end", 40);
        fixture.play_at(5.0);
        let pos = fixture.lanes_pos(800.0, 10.0);
        fixture.pointer_to(pos);
        fixture.session_mut().seek(Seconds(12.0));
        fixture.frame_with(vec![event]);
        fixture.assert_start(10.0, name);
    }

    let (mut fixture, _fake) = paging_scene("pg-p6-thumb", 40);
    fixture.play_at(5.0);
    let from = fixture.scrollbar_pos(100.0);
    let to = from - vec2(50.0, 0.0);
    fixture.pointer_to(from);
    fixture.button_down(from, PointerButton::Primary);
    fixture.advance_to(12.0);
    fixture.pointer_to(to);
    fixture.button_up(to, PointerButton::Primary);
    fixture.assert_start(10.0, "つまみ");
}

/// Review Focus: 曲が短くなって表示開始時刻が縮んだ描画で、端で止まるホイールを回しても、休まない。
#[test]
fn p6_a_wheel_at_the_end_in_the_draw_that_shortens_the_song_does_not_stop_the_paging() {
    let (mut fixture, _fake) = paging_scene("pg-p6-shorten", 40);
    fixture.play_at(5.0);
    fixture.session_mut().set_loop(true);
    fixture.advance_to(12.0);
    fixture.assert_start(10.0, "1 画面先");
    let pos = fixture.lanes_pos(800.0, 10.0);
    fixture.pointer_to(pos);
    // 曲を 15 秒にし、再生位置を 2 秒へ戻し、後ろへのホイールを回す。 表示は 5 秒で止まる
    fixture.set_first_offset(-25 * 48000);
    fixture.session_mut().seek(Seconds(2.0));
    fixture.frame_with(vec![wheel_lines(1.0, Modifiers::SHIFT)]);
    fixture.assert_start(2.0, "戻った先が左端");
}

// ---- P7: ループ ----

#[test]
fn p7_a_loop_longer_than_the_view_is_followed_on_every_round() {
    let (mut fixture, fake) = paging_scene("pg-p7", 40);
    assert!(
        fixture
            .session_mut()
            .set_loop_range(Some((Seconds(2.0), Seconds(14.0))))
    );
    fixture.session_mut().set_loop(true);
    fixture.play_at(2.5);
    for (round, (middle, paged)) in [(10.001, 10.0), (12.02, 12.01)].into_iter().enumerate() {
        fixture.advance_to(middle);
        fixture.assert_start(paged, &format!("{round}: 右端を越えた"));
        fixture.advance_to(13.99);
        fixture.assert_start(paged, &format!("{round}: 終わりの手前"));
        // 14 秒で折り返して 2.01 秒へ
        read_left(&fake, 960);
        fixture.harness.step();
        assert_close(fixture.session().playhead_seconds().0, 2.01, "折り返した");
        fixture.assert_start(2.01, &format!("{round}: 折り返した先が左端"));
    }
}

// ---- P8: 「先頭へ」 ----

#[test]
fn p8_to_start_while_playing_shows_the_head_of_the_song() {
    let (mut fixture, _fake) = paging_scene("pg-p8", 40);
    fixture.play_at(7.0);
    let pos = fixture.lanes_pos(800.0, 10.0);
    for _ in 0..5 {
        fixture.wheel_at(pos, wheel_lines(1.0, Modifiers::SHIFT));
    }
    fixture.assert_start(5.0, "再生位置は見えている");
    fixture.press(TO_START);
    fixture.assert_start(0.0, "曲の頭が左端");

    // 飛んだ先が中なら動かない
    fixture.advance_to(5.0);
    fixture.press(TO_START);
    fixture.assert_start(0.0, "中");
}

// ---- P9: 再生の始まり ----

#[test]
fn p9_starting_from_stop_moves_only_when_the_playhead_is_outside() {
    // (停止中の表示開始時刻, 再生位置, 始めた後の表示開始時刻)
    for (start, playhead, expected) in [(0.0, 5.0, 0.0), (0.0, 12.0, 12.0), (20.0, 5.0, 5.0)] {
        let (mut fixture, _fake) = paging_scene("pg-p9-stop", 40);
        fixture.harness.state_mut().set_view_start(Seconds(start));
        fixture.advance_to(playhead);
        fixture.assert_start(start, "停止中は動かない");
        fixture.press(PLAY);
        fixture.assert_start(expected, &format!("{start} と {playhead}"));
    }
}

#[test]
fn p9_resuming_from_pause_shows_the_playhead() {
    let (mut fixture, _fake) = paging_scene("pg-p9-pause", 40);
    fixture.play_at(1.0);
    fixture.press(PAUSE);
    fixture.page_forward_by_hand();
    fixture.assert_start(10.0, "一時停止中");
    fixture.press(PLAY);
    fixture.assert_start(1.0, "再開");
}

#[test]
fn p9_starting_again_after_resting_shows_the_playhead() {
    let (mut fixture, _fake) = paging_scene("pg-p9-rest", 40);
    fixture.play_at(1.0);
    fixture.page_forward_by_hand();
    fixture.press(STOP);
    fixture.assert_start(10.0, "停止");
    fixture.press(PLAY);
    fixture.assert_start(1.0, "始め直した");
}

#[test]
fn p9_playing_a_selection_shows_its_start() {
    let (mut fixture, _fake) = paging_scene("pg-p9-selection", 40);
    fixture
        .harness
        .state_mut()
        .put_selection_for_test(Seconds(15.0), Seconds(18.0));
    fixture.press(PLAY);
    fixture.assert_start(15.0, "範囲の始め");
}

#[test]
fn p9_playing_from_the_end_shows_the_head_of_the_song() {
    let (mut fixture, _fake) = paging_scene("pg-p9-end", 40);
    fixture.harness.state_mut().set_view_start(Seconds(30.0));
    fixture.advance_to(40.0);
    fixture.press(PLAY);
    fixture.assert_start(0.0, "曲の頭");
}

#[test]
fn p9_changing_the_buffer_while_playing_keeps_the_rest() {
    let (mut fixture, _fake) = paging_scene("pg-p9-buffer", 40);
    fixture.play_at(1.0);
    fixture.page_forward_by_hand();
    fixture
        .session_mut()
        .set_buffer_size(vox_core::BufferChoice::Fixed(512));
    fixture.settle();
    assert!(fixture.session().is_playing());
    fixture.assert_start(10.0, "開き直した後");
    fixture.advance_to(25.0);
    fixture.assert_start(10.0, "休んだまま");
}

/// Review Focus: 描画と描画の間に曲の終わりで止まり、すぐ Space で始めた。 休んでいても、始めた位置が左端に来る。
#[test]
fn p9_restarting_between_draws_with_space_shows_the_start() {
    let (mut fixture, fake) = paging_scene("pg-p9-space", 40);
    fixture.play_at(1.0);
    fixture.page_forward_by_hand();
    fixture.advance_to(39.99);
    fixture.assert_start(10.0, "休んでいる");
    // 描画せずに、曲の終わりまで進めて止める
    read_left(&fake, 960);
    assert!(!fixture.session().is_playing(), "止まった");
    fixture.frame_with(vec![space_key()]);
    assert!(fixture.session().is_playing());
    fixture.assert_start(0.0, "曲の頭が左端");
}

// ---- P10: 停止中と一時停止中 ----

#[test]
fn p10_stopping_keeps_the_view_and_the_next_start_shows_the_playhead() {
    let (mut fixture, fake) = paging_scene("pg-p10-stop", 40);
    fixture.play_at(1.0);
    // 停止で戻る位置を変えないように、コールバックで 25 秒まで進める
    read_left(&fake, 1_152_000);
    fixture.harness.step();
    fixture.assert_start(25.0, "再生中");
    fixture.press(STOP);
    assert_close(fixture.session().playhead_seconds().0, 1.0, "戻った");
    fixture.assert_start(25.0, "停止");
    fixture.press(PLAY);
    fixture.assert_start(1.0, "次の再生");
}

#[test]
fn p10_stopping_at_the_end_of_a_selection_keeps_the_view() {
    let (mut fixture, fake) = paging_scene("pg-p10-selection", 40);
    fixture
        .harness
        .state_mut()
        .put_selection_for_test(Seconds(1.0), Seconds(25.0));
    fixture.press(PLAY);
    fixture.assert_start(0.0, "始まり");
    // 24.99 秒まで進めて描き、続けて範囲の終わりを越える
    read_left(&fake, 1_151_520);
    fixture.harness.step();
    fixture.assert_start(24.99, "再生中");
    read_left(&fake, 960);
    fixture.harness.run_steps(3);
    assert!(!fixture.session().is_playing(), "止まった");
    assert_close(fixture.session().playhead_seconds().0, 1.0, "範囲の始め");
    fixture.assert_start(24.99, "停止");
}

#[test]
fn p10_to_start_and_the_loop_range_while_stopped_keep_the_view() {
    let (mut fixture, _fake) = paging_scene("pg-p10-stopped", 40);
    fixture.harness.state_mut().set_view_start(Seconds(20.0));
    fixture.advance_to(25.0);
    fixture.press(TO_START);
    assert_close(fixture.session().playhead_seconds().0, 0.0, "先頭へ");
    fixture.assert_start(20.0, "先頭へ");
    fixture
        .harness
        .state_mut()
        .put_selection_for_test(Seconds(1.0), Seconds(3.0));
    fixture.harness.step();
    fixture.choose_menu_item_stepping("再生", "選択範囲をループ範囲にする");
    assert_close(fixture.session().playhead_seconds().0, 1.0, "範囲の始め");
    fixture.assert_start(20.0, "ループ範囲の設定");
    fixture.press(PLAY);
    fixture.assert_start(1.0, "次の再生");
}

// ---- P11: ボタンを押している間 ----

/// 音符、音量スライダー、パネルの境界、スクロールバー、何もない所がある場面。 表示開始時刻 0、再生位置 5 秒で再生する。
fn held_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture_of_seconds(label, 40);
    fixture.install_analysis(vec![note_a()], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let track = fixture.track_id(0);
    fixture.harness.state_mut().select_track_for_test(track);
    fixture.choose_menu_check("表示", SidePaneMode::Detail.label());
    fixture.play_at(5.0);
    fixture.assert_start(0.0, "前提");
    fixture
}

fn held_targets(fixture: &Fixture) -> Vec<(&'static str, Pos2)> {
    let layout = fixture.app().layout();
    let list = must(layout.track_list, "track_list");
    vec![
        ("音符", at(fixture, 150.0, 41.5)),
        ("音量スライダー", fixture.volume_slider_at(0.5)),
        (
            "右ペインの境界",
            must(layout.side_pane_handle, "side_pane_handle").center(),
        ),
        (
            "トラック一覧の境界",
            must(layout.resize_handle, "resize_handle").center(),
        ),
        (
            "下段の境界",
            must(layout.lower_handle, "lower_handle").center(),
        ),
        ("スクロールバー", fixture.scrollbar_pos(100.0)),
        (
            "何もない所",
            Pos2::new(list.center().x, list.bottom() - 10.0),
        ),
    ]
}

#[test]
fn p11_nothing_moves_while_any_button_is_held_anywhere() {
    let count = held_targets(&held_scene("pg-p11-names")).len();
    for index in 0..count {
        for button in [
            PointerButton::Primary,
            PointerButton::Middle,
            PointerButton::Secondary,
        ] {
            let mut fixture = held_scene("pg-p11");
            let (name, pos) = held_targets(&fixture)[index];
            let case = format!("{name} を {button:?}");
            fixture.pointer_to(pos);
            fixture.button_down(pos, button);
            fixture.advance_to(12.0);
            fixture.assert_start(0.0, &format!("{case}: 押した直後"));
            fixture.pointer_to(pos + vec2(0.0, 3.0));
            fixture.assert_start(0.0, &format!("{case}: 3 px"));
            fixture.pointer_to(pos + vec2(0.0, 4.0));
            fixture.assert_start(0.0, &format!("{case}: 4 px"));
            fixture.button_up(pos + vec2(0.0, 4.0), button);
            fixture.assert_start(10.0, &format!("{case}: 離した"));
        }
    }
}

#[test]
fn p11_a_click_after_passing_the_edge_goes_to_the_pressed_time() {
    for button in [PointerButton::Primary, PointerButton::Middle] {
        let (mut fixture, _fake) = paging_scene("pg-p11-click", 40);
        fixture.play_at(5.0);
        let pos = if button == PointerButton::Primary {
            fixture.ruler_pos(300.0)
        } else {
            fixture.lanes_pos(300.0, 10.0)
        };
        fixture.pointer_to(pos);
        fixture.button_down(pos, button);
        fixture.advance_to(12.0);
        fixture.button_up(pos, button);
        assert_close(
            fixture.session().playhead_seconds().0,
            3.0,
            &format!("{button:?}: 押した所の時刻"),
        );
        fixture.assert_start(0.0, "移った先は表示の中");
    }
}

/// Review Focus: 押したままフォーカスを失ったら、離したのと同じに扱い、戻った後もページ送りが続く。
#[test]
fn p11_losing_the_focus_counts_as_releasing_the_button() {
    let (mut fixture, _fake) = paging_scene("pg-p11-focus", 40);
    fixture.play_at(5.0);
    let pos = fixture.ruler_pos(300.0);
    fixture.pointer_to(pos);
    fixture.button_down(pos, PointerButton::Primary);
    fixture.advance_to(12.0);
    fixture.assert_start(0.0, "押している");
    fixture.frame_with(vec![Event::WindowFocused(false)]);
    fixture.assert_start(10.0, "フォーカスを失った描画");
    fixture.frame_with(vec![Event::WindowFocused(true)]);
    fixture.advance_to(22.0);
    fixture.assert_start(20.0, "戻った後も続く");
    // どのボタンでも、次に押せば、また押している間として扱う
    fixture.button_down(pos, PointerButton::Middle);
    fixture.advance_to(32.0);
    fixture.assert_start(20.0, "押し直した");
}

/// フォーカスを失っても egui の押した印は残る。 戻った後は、押し直したボタンだけを押しているとみなす。
#[test]
fn p11_after_the_focus_returns_only_a_button_pressed_again_counts_as_held() {
    let buttons = [
        PointerButton::Primary,
        PointerButton::Middle,
        PointerButton::Secondary,
    ];
    for lost in buttons {
        for next in buttons {
            let (mut fixture, _fake) = paging_scene("pg-p11-refocus", 40);
            let case = format!("{lost:?} を押して失い、{next:?}");
            fixture.play_at(5.0);
            let pos = fixture.status_blank();
            fixture.pointer_to(pos);
            fixture.button_down(pos, lost);
            fixture.frame_with(vec![Event::WindowFocused(false)]);
            fixture.frame_with(vec![Event::WindowFocused(true)]);
            fixture.button_down(pos, next);
            fixture.advance_to(12.0);
            fixture.assert_start(0.0, &format!("{case}: 押している"));
            fixture.button_up(pos, next);
            fixture.assert_start(10.0, &format!("{case}: 離した"));
            fixture.advance_to(22.0);
            fixture.assert_start(20.0, &format!("{case}: 次の右端"));
        }
    }
}

// ---- P12: 押している間の出来事 ----

#[test]
fn p12_a_start_while_the_button_is_held_moves_on_release() {
    let (mut fixture, _fake) = paging_scene("pg-p12-start", 40);
    fixture.advance_to(12.0);
    let pos = fixture.status_blank();
    fixture.pointer_to(pos);
    fixture.button_down(pos, PointerButton::Primary);
    fixture.frame_with(vec![space_key()]);
    assert!(fixture.session().is_playing());
    fixture.assert_start(0.0, "押している");
    fixture.button_up(pos, PointerButton::Primary);
    fixture.assert_start(12.0, "離した");
}

#[test]
fn p12_a_stop_while_the_button_is_held_does_not_move_on_release() {
    let (mut fixture, _fake) = paging_scene("pg-p12-stop", 40);
    fixture.play_at(5.0);
    let pos = fixture.status_blank();
    fixture.pointer_to(pos);
    fixture.button_down(pos, PointerButton::Primary);
    fixture.advance_to(12.0);
    fixture.frame_with(vec![space_key()]);
    assert!(!fixture.session().is_playing());
    fixture.button_up(pos, PointerButton::Primary);
    fixture.assert_start(0.0, "離した");
}

#[test]
fn p10_p12_stopping_at_the_end_of_the_song_while_the_button_is_held_keeps_the_view() {
    let (mut fixture, fake) = paging_scene("pg-p12-end", 40);
    fixture.play_at(5.0);
    let pos = fixture.status_blank();
    fixture.pointer_to(pos);
    fixture.button_down(pos, PointerButton::Primary);
    fixture.advance_to(39.99);
    read_left(&fake, 960);
    fixture.harness.run_steps(3);
    assert!(!fixture.session().is_playing(), "止まった");
    fixture.button_up(pos, PointerButton::Primary);
    fixture.assert_start(0.0, "停止");
}

impl Fixture {
    /// ステータス表示の右端の近く (押しても何も起こらない所)。
    fn status_blank(&self) -> Pos2 {
        let status = must(self.app().layout().status, "status");
        Pos2::new(status.right() - 5.0, status.center().y)
    }
}

// ---- 出力の開き直し ----

/// Review Focus: 開き直しの最中にクリックし、終わるまでに表示が動いた。 開き直しの後、クリックした時刻が左端に来る。
#[test]
fn a_click_during_a_reopen_is_followed_after_the_reopen() {
    let (mut fixture, fake) = paging_scene("pg-reopen", 40);
    fixture.play_at(2.0);
    let blocked = block_reopen(&mut fixture, &fake);
    let click = fixture.ruler_pos(800.0);
    fixture.click_stepping(click, PointerButton::Primary);
    assert_close(fixture.session().playhead_seconds().0, 2.0, "まだ移らない");
    // 再生位置 (x 200) を固定して拡大し、8 秒を表示の外にする
    let pos = fixture.lanes_pos(200.0, 10.0);
    fixture.wheel_at(pos, wheel_lines(-4.0, Modifiers::CTRL));
    fixture.assert_start(1.0, "開き直しの最中");
    finish_reopen(&mut fixture, blocked);
    assert_close(fixture.session().playhead_seconds().0, 8.0, "移った");
    fixture.assert_start(8.0, "クリックした時刻が左端");
}

// ---- P13: ドキュメント、履歴、音を変えない ----

/// 番号付きの信号 (1 秒) を、拡大率を `zoom_lines` 行だけ上げて、再生しながら読む。 出力と表示開始時刻を返す。
fn play_numbered(zoom_lines: f32) -> (Vec<f32>, f64) {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("pg-p13", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.calibrate_default(Some(1000.0));
    if zoom_lines != 0.0 {
        let pos = fixture.lanes_pos(0.0, 10.0);
        fixture.wheel_at(pos, wheel_lines(-zoom_lines, Modifiers::CTRL));
    }
    // 表示幅 1000 px。 拡大率は既定の 100 px/秒の 2 の (行数 ÷ 4) 乗倍
    assert_close(fixture.app().timeline_width(), 1000.0, "表示幅");
    let scale = 100.0 * f64::from(zoom_lines / 4.0).exp2();
    assert_eq!(fixture.shown_scale(), scale, "拡大率");
    fixture.press(PLAY);
    let document = Arc::clone(fixture.session().document());
    let can_undo = fixture.session().can_undo();
    let dirty = fixture.session().is_dirty();
    let mut output = Vec::new();
    for _ in 0..10 {
        output.extend(read_left(&fake, 4800));
        fixture.harness.step();
    }
    assert!(Arc::ptr_eq(&document, fixture.session().document()), "版");
    assert_eq!(fixture.session().can_undo(), can_undo, "履歴");
    assert_eq!(fixture.session().is_dirty(), dirty, "未保存の印");
    (output, fixture.shown_start())
}

#[test]
fn p13_paging_changes_neither_the_document_nor_the_sound() {
    let (still_output, still_start) = play_numbered(0.0);
    // 16 行で 16 倍 (1600 px/秒)。 1 画面は 0.625 秒
    let (paged_output, paged_start) = play_numbered(16.0);
    assert_eq!(still_start, 0.0, "ページ送りのない場面");
    // 曲 1 秒 − 1 画面 0.625 秒
    assert_eq!(paged_start, 0.375, "ページ送りのある場面");
    assert_eq!(still_output.len(), 48000);
    assert_eq!(still_output, paged_output);
}
