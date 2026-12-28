//! つかめる形と、つかんでいる形の画面のテスト (feature doc `docs/superpowers/specs/2026-12-27-f201-editing-hints.md` の
//! `### ポインターの形`、検証項目 E13〜E15 と、実装計画の Review Focus の 4・5 つ目)。
//!
//! 期待値は literal。 音符の位置は右の領域の左上から測った px で書く。 共通の場面 (`app_tests/vocal_editor.rs`) は、
//! 音符 A が x 100〜200・y 33.5〜49.5、音符 B が x 300〜350・y 14.5〜30.5 で、右端の範囲は A が x 194〜200。

use egui::{CursorIcon, Event, PointerButton};
use vox_core::Seconds;

use super::note_selection::at;
use super::playback_paging::paging_scene;
use super::return_to_playhead::five_lane_scene;
use super::timing_drag::{lone, touching};
use super::vocal_editor::{note, note_a, note_b};
use super::*;

/// レーンの高さ (px)。
const LANE: f32 = 96.0;

impl Fixture {
    fn icon_at(&mut self, pos: Pos2) -> CursorIcon {
        self.hover(pos);
        self.cursor_icon()
    }

    fn note_icon(&mut self, x: f32, y: f32) -> CursorIcon {
        let pos = at(self, x, y);
        self.icon_at(pos)
    }

    /// レーンの表示領域の左上から (x, dy) の位置にポインターを置いたときの形。
    fn lane_icon(&mut self, x: f32, dy: f32) -> CursorIcon {
        let pos = self.lanes_pos(x, dy);
        self.icon_at(pos)
    }

    /// 1 回の描画で押して、その描画の形を返す。
    fn press_icon(&mut self, pos: Pos2) -> CursorIcon {
        self.press_with(pos, NONE);
        self.cursor_icon()
    }

    /// 1 回の描画で動かして、その描画の形を返す。
    fn move_icon(&mut self, pos: Pos2) -> CursorIcon {
        self.move_to(pos);
        self.cursor_icon()
    }

    /// 1 回の描画で離して、その描画の形を返す。
    fn release_icon(&mut self, pos: Pos2) -> CursorIcon {
        self.release_with(pos, NONE);
        self.cursor_icon()
    }

    fn lower_border(&self) -> Pos2 {
        must(self.app().layout().lower_handle, "lower_handle").center()
    }

    fn side_border(&self) -> Pos2 {
        must(self.app().layout().side_pane_handle, "side_pane_handle").center()
    }
}

// ---- E13: つかめる形を出す所と出さない所 ----

#[test]
fn e13_the_body_of_a_target_note_shows_the_grab_cursor_up_to_its_edges() {
    let mut fixture = Fixture::vocal_fixture("gc-e13-body");
    for (x, y, expected) in [
        (150.0, 41.5, CursorIcon::Grab),
        (100.5, 41.5, CursorIcon::Grab),
        (99.5, 41.5, CursorIcon::Default),
        (150.0, 34.0, CursorIcon::Grab),
        (150.0, 33.0, CursorIcon::Default),
        (150.0, 49.0, CursorIcon::Grab),
        (150.0, 50.0, CursorIcon::Default),
        (200.5, 41.5, CursorIcon::Default),
        (320.0, 22.5, CursorIcon::Grab),
        // 空いた場所
        (250.0, 41.5, CursorIcon::Default),
    ] {
        assert_eq!(fixture.note_icon(x, y), expected, "({x}, {y})");
    }
}

/// 音符の本体が領域の下端をまたぐとき、声の大きさの欄の中のはみ出した部分は、音符として扱わない。
#[test]
fn e13_the_loudness_graph_does_not_show_the_grab_cursor() {
    let mut fixture = Fixture::vocal_fixture("gc-e13-graph");
    let height = fixture.vocal_area().height();
    // 本体の中心が領域の下端に来る高さ (6000 セントが y 41.5、100 セントが 19 px)
    let center = 6000.0 - f64::from(height - 41.5) * 100.0 / 19.0;
    fixture.install_analysis(vec![note(1, 48000, 48000, center, 1.0)], None);
    assert_eq!(fixture.note_icon(150.0, height - 4.0), CursorIcon::Grab);
    assert_eq!(fixture.note_icon(150.0, height + 4.0), CursorIcon::Default);
}

#[test]
fn e13_a_lane_shows_the_grab_cursor_and_the_space_around_it_does_not() {
    let mut fixture = Fixture::lane_fixture("gc-e13-lane", 48000);
    let lanes = must(fixture.app().layout().lanes, "lanes");
    assert!(lanes.height() > LANE + 10.0, "レーンのない下の部分がある");
    for (x, dy, expected) in [
        (500.0, 40.0, CursorIcon::Grab),
        (500.0, 0.5, CursorIcon::Grab),
        // 時間ルーラー
        (500.0, -0.5, CursorIcon::Default),
        (500.0, LANE - 0.5, CursorIcon::Grab),
        // レーンのない下の部分
        (500.0, LANE + 0.5, CursorIcon::Default),
        // 表示の中の音源の外 (1 秒より後ろ) も、レーンの中
        (900.0, 40.0, CursorIcon::Grab),
    ] {
        assert_eq!(fixture.lane_icon(x, dy), expected, "({x}, {dy})");
    }
}

#[test]
fn e13_a_hidden_track_lane_shows_the_grab_cursor() {
    let mut fixture = Fixture::lane_fixture("gc-e13-hidden", 48000);
    fixture.show_detail();
    fixture.click_row(0);
    fixture.field("表示").click();
    fixture.harness.run();
    assert!(!fixture.track_at(0).visible);
    assert_eq!(fixture.lane_icon(500.0, 40.0), CursorIcon::Grab);
}

#[test]
fn e13_a_missing_track_lane_shows_the_grab_cursor() {
    let (mut fixture, _source, _project) = super::project::s14("gc-e13-missing", None);
    assert_eq!(fixture.missing_rows(), [0]);
    assert_eq!(fixture.lane_icon(500.0, 40.0), CursorIcon::Grab);
}

#[test]
fn e13_a_translucent_note_does_not_show_the_grab_cursor() {
    let mut fixture = other_vocal_scene("gc-e13-translucent");
    assert_eq!(fixture.note_icon(550.0, 60.5), CursorIcon::Default);
}

#[test]
fn e13_a_window_over_a_lane_hides_the_grab_cursor() {
    let (mut fixture, _fake) = paging_scene("gc-e13-window", 40);
    let pos = fixture.lanes_pos(500.0, 40.0);
    assert_eq!(fixture.icon_at(pos), CursorIcon::Grab, "前提");
    fixture.press("— BPM");
    let window = fixture
        .harness
        .get_by_role_and_label(egui::accesskit::Role::Window, "テンポと拍子")
        .rect();
    let title = Pos2::new(window.center().x, window.top() + 12.0);
    fixture.drag(title, title + (pos - window.center()));
    let window = fixture
        .harness
        .get_by_role_and_label(egui::accesskit::Role::Window, "テンポと拍子")
        .rect();
    assert!(window.contains(pos), "{window:?} {pos:?}");
    assert_ne!(fixture.icon_at(pos), CursorIcon::Grab);
}

#[test]
fn e13_the_note_menu_hides_the_grab_cursor_of_the_note_under_it() {
    let mut fixture = Fixture::vocal_fixture("gc-e13-menu");
    assert_eq!(fixture.note_icon(160.0, 45.0), CursorIcon::Grab, "前提");
    let pos = at(&fixture, 110.0, 41.5);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
    fixture.harness.run();
    assert_eq!(fixture.note_icon(160.0, 45.0), CursorIcon::Default);
}

#[test]
fn e13_the_return_button_shows_no_grab_cursor() {
    let (mut fixture, _fake) = five_lane_scene("gc-e13-return");
    fixture.play_at(0.5);
    fixture.page_forward_by_hand();
    let button = must(fixture.app().layout().return_button, "return_button");
    for (pos, expected) in [
        (button.center(), CursorIcon::Default),
        (
            Pos2::new(button.left() + 1.0, button.center().y),
            CursorIcon::Default,
        ),
        (
            Pos2::new(button.left() - 1.0, button.center().y),
            CursorIcon::Grab,
        ),
    ] {
        fixture.pointer_to(pos);
        fixture.harness.step();
        assert_eq!(fixture.cursor_icon(), expected, "{pos:?}");
    }
}

/// 「カーブを描く」と「発音位置を直す」が効いている間の音符は、押してもつかんでいる形にならない。 レーンは変わらない。
#[test]
fn e13_notes_are_not_grabbed_while_drawing_curves() {
    let mut fixture = Fixture::vocal_fixture("gc-e13-draw");
    fixture.turn_draw_on();
    let pos = at(&fixture, 150.0, 41.5);
    assert_eq!(fixture.icon_at(pos), CursorIcon::Crosshair);
    assert_eq!(fixture.press_icon(pos), CursorIcon::Crosshair, "押した");
    let to = at(&fixture, 160.0, 41.5);
    assert_eq!(fixture.move_icon(to), CursorIcon::Crosshair, "ドラッグ");
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.lane_icon(500.0, 40.0), CursorIcon::Grab);
}

#[test]
fn e13_notes_are_not_grabbed_while_editing_onsets() {
    let mut fixture = lone("gc-e13-onsets");
    fixture.turn_onsets_on();
    // 音符は x 100〜130、始まりの線をつかめるのは x 96〜104
    let pos = at(&fixture, 115.0, 41.5);
    assert_eq!(fixture.icon_at(pos), CursorIcon::Default);
    assert_eq!(fixture.press_icon(pos), CursorIcon::Default, "押した");
    let to = at(&fixture, 125.0, 41.5);
    assert_eq!(fixture.move_icon(to), CursorIcon::Default, "動かした");
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.lane_icon(500.0, 40.0), CursorIcon::Grab);
}

// ---- E14: 押してから離すまで、つかんでいる形 ----

#[test]
fn e14_a_pressed_note_body_keeps_the_grabbing_cursor_until_the_release() {
    let mut fixture = Fixture::vocal_fixture("gc-e14-note");
    let press = at(&fixture, 150.0, 41.5);
    assert_eq!(fixture.icon_at(press), CursorIcon::Grab, "押す前");
    assert_eq!(fixture.press_icon(press), CursorIcon::Grabbing, "押した");
    let three = at(&fixture, 153.0, 41.5);
    assert_eq!(fixture.move_icon(three), CursorIcon::Grabbing, "3 px");
    assert!(!fixture.session().in_transaction(), "まだドラッグでない");
    let four = at(&fixture, 154.0, 41.5);
    assert_eq!(fixture.move_icon(four), CursorIcon::Grabbing, "4 px");
    assert!(fixture.session().in_transaction(), "ドラッグ");
    for (what, to) in [
        ("下段の境界の上", fixture.lower_border()),
        ("右ペインの境界の上", fixture.side_border()),
        ("ウィンドウの外", Pos2::new(-50.0, -50.0)),
        ("空いた場所", at(&fixture, 250.0, 41.5)),
    ] {
        assert_eq!(fixture.move_icon(to), CursorIcon::Grabbing, "{what}");
    }
    let outside = at(&fixture, 250.0, 100.0);
    assert_eq!(fixture.release_icon(outside), CursorIcon::Default, "離した");
    assert_eq!(fixture.note_icon(320.0, 22.5), CursorIcon::Grab);
}

#[test]
fn e14_a_released_note_body_shows_the_grab_cursor_again() {
    let mut fixture = Fixture::vocal_fixture("gc-e14-click");
    let press = at(&fixture, 150.0, 41.5);
    assert_eq!(fixture.press_icon(press), CursorIcon::Grabbing);
    assert_eq!(fixture.release_icon(press), CursorIcon::Grab);
}

#[test]
fn e14_a_vertical_note_drag_keeps_the_grabbing_cursor() {
    let mut fixture = Fixture::vocal_fixture("gc-e14-vertical");
    for (label, x) in [("本体", 150.0), ("右端", 197.0)] {
        let press = at(&fixture, x, 41.5);
        assert_eq!(fixture.press_icon(press), CursorIcon::Grabbing, "{label}");
        let up = at(&fixture, x, 22.5);
        assert_eq!(fixture.move_icon(up), CursorIcon::Grabbing, "{label}");
        assert!(fixture.session().in_transaction(), "{label}: ドラッグ");
        fixture.move_to(press);
        fixture.release_with(press, NONE);
        fixture.harness.run();
    }
}

#[test]
fn e14_a_pressed_lane_keeps_the_grabbing_cursor_until_the_release() {
    let mut fixture = Fixture::lane_fixture("gc-e14-lane", 48000);
    let press = fixture.lane_pos(100.0, 0);
    assert_eq!(fixture.icon_at(press), CursorIcon::Grab, "押す前");
    assert_eq!(fixture.press_icon(press), CursorIcon::Grabbing, "押した");
    let three = fixture.lane_pos(103.0, 0);
    assert_eq!(fixture.move_icon(three), CursorIcon::Grabbing, "3 px");
    assert!(!fixture.session().in_transaction(), "まだドラッグでない");
    let four = fixture.lane_pos(104.0, 0);
    assert_eq!(fixture.move_icon(four), CursorIcon::Grabbing, "4 px");
    assert!(fixture.session().in_transaction(), "ドラッグ");
    for (what, to) in [
        ("下段の境界の上", fixture.lower_border()),
        ("右ペインの境界の上", fixture.side_border()),
        ("ウィンドウの外", Pos2::new(-50.0, -50.0)),
    ] {
        assert_eq!(fixture.move_icon(to), CursorIcon::Grabbing, "{what}");
    }
    let border = fixture.lower_border();
    assert_eq!(
        fixture.release_icon(border),
        CursorIcon::ResizeVertical,
        "離すと境界の形"
    );
    let lane = fixture.lane_pos(300.0, 0);
    assert_eq!(fixture.icon_at(lane), CursorIcon::Grab);
}

/// レーンのない下の部分、時間ルーラー、スクロールバーで押したときは、レーンの上へ動いてもつかんでいる形にならない。
#[test]
fn e14_presses_that_cannot_move_anything_show_no_grabbing_cursor() {
    let mut fixture = Fixture::lane_fixture("gc-e14-other", 48000);
    let lane = fixture.lanes_pos(300.0, 40.0);
    for (what, press) in [
        (
            "レーンのない下の部分",
            fixture.lanes_pos(100.0, LANE + 10.0),
        ),
        ("時間ルーラー", fixture.ruler_pos(100.0)),
        ("スクロールバー", fixture.scrollbar_pos(100.0)),
    ] {
        assert_eq!(fixture.press_icon(press), CursorIcon::Default, "{what}");
        assert_eq!(fixture.move_icon(lane), CursorIcon::Default, "{what}");
        fixture.release_with(lane, NONE);
        fixture.harness.run();
    }
}

/// 右ボタンと中ボタンを押している間は、つかめる形も、つかんでいる形も出さない。
#[test]
fn e14_other_buttons_show_neither_cursor() {
    let mut fixture = Fixture::lane_fixture("gc-e14-buttons", 48000);
    let lane = fixture.lanes_pos(300.0, 40.0);
    for button in [PointerButton::Secondary, PointerButton::Middle] {
        assert_eq!(fixture.icon_at(lane), CursorIcon::Grab, "前提");
        fixture.button_down(lane, button);
        assert_eq!(fixture.cursor_icon(), CursorIcon::Default, "{button:?}");
        fixture.button_up(lane, button);
        fixture.harness.run();
    }
}

/// 空いた場所から始めた範囲のドラッグは、音符の上を通っても形を変えない。
#[test]
fn e14_a_range_drag_over_a_note_shows_no_grab_cursor() {
    let mut fixture = Fixture::vocal_fixture("gc-e14-band");
    let press = at(&fixture, 250.0, 41.5);
    assert_eq!(fixture.press_icon(press), CursorIcon::Default);
    let over = at(&fixture, 150.0, 41.5);
    assert_eq!(fixture.move_icon(over), CursorIcon::Default);
}

// ---- E15: 形の優先 ----

/// 右端の左右の矢印は、つかめる形より優先する。
#[test]
fn e15_the_right_edge_beats_the_grab_cursor() {
    let mut fixture = Fixture::vocal_fixture("gc-e15-edge");
    assert_eq!(fixture.note_icon(193.5, 41.5), CursorIcon::Grab);
    assert_eq!(fixture.note_icon(194.5, 41.5), CursorIcon::ResizeHorizontal);
}

/// 右端をつかんで左右にドラッグしている間は、左右の矢印。 押してからドラッグになるまでは、本体と同じつかんでいる形。
#[test]
fn e15_a_right_edge_drag_shows_the_resize_cursor_and_not_grabbing() {
    let mut fixture = Fixture::vocal_fixture("gc-e15-edge-drag");
    let press = at(&fixture, 197.0, 41.5);
    assert_eq!(fixture.press_icon(press), CursorIcon::Grabbing, "押した");
    let to = at(&fixture, 207.0, 41.5);
    assert_eq!(fixture.move_icon(to), CursorIcon::ResizeHorizontal);
    let border = fixture.lower_border();
    assert_eq!(fixture.move_icon(border), CursorIcon::ResizeHorizontal);
}

#[test]
fn e15_the_onset_line_drag_shows_the_resize_cursor_and_not_grabbing() {
    let mut fixture = lone("gc-e15-onset");
    fixture.turn_onsets_on();
    let press = at(&fixture, 100.0, 41.5);
    assert_eq!(fixture.icon_at(press), CursorIcon::ResizeHorizontal);
    assert_eq!(fixture.press_icon(press), CursorIcon::Default, "押した");
    let to = at(&fixture, 110.0, 41.5);
    assert_eq!(fixture.move_icon(to), CursorIcon::ResizeHorizontal);
}

/// ループ範囲の端の左右の矢印は、押している間も、レーンの上へ動いても変わらない。
#[test]
fn e15_a_held_range_edge_beats_the_lane() {
    let mut fixture = Fixture::lane_fixture("gc-e15-range", 48000);
    assert!(
        fixture
            .session_mut()
            .set_loop_range(Some((Seconds(0.2), Seconds(0.8))))
    );
    fixture.harness.run();
    let edge = fixture.ruler_pos(20.0);
    assert_eq!(fixture.icon_at(edge), CursorIcon::ResizeHorizontal);
    fixture.press_with(edge, NONE);
    let lane = fixture.lanes_pos(300.0, 40.0);
    assert_eq!(fixture.move_icon(lane), CursorIcon::ResizeHorizontal);
}

/// パネルの境界の形は、レーンのつかめる形より優先する。
#[test]
fn e15_the_panel_borders_beat_the_grab_cursor_of_a_lane() {
    let mut fixture = Fixture::lane_fixture("gc-e15-border", 48000);
    let lanes = must(fixture.app().layout().lanes, "lanes");
    for (x, expected) in [
        (0.0, CursorIcon::ResizeHorizontal),
        (0.5, CursorIcon::Grab),
        (lanes.width() - 0.5, CursorIcon::Grab),
        (lanes.width(), CursorIcon::ResizeHorizontal),
    ] {
        assert_eq!(fixture.lane_icon(x, 40.0), expected, "x {x}");
    }
}

/// 右ペインの境界の左端の線は、音符の領域にも含まれる。 そこでは、十字より境界の形が勝つ。
#[test]
fn e15_the_panel_border_beats_the_crosshair() {
    let mut fixture = Fixture::vocal_fixture("gc-e15-cross");
    fixture.turn_draw_on();
    let left = must(fixture.app().layout().side_pane_handle, "side_pane_handle").left();
    let y = at(&fixture, 150.0, 41.5).y;
    for (x, expected) in [
        (left - 0.5, CursorIcon::Crosshair),
        (left, CursorIcon::ResizeHorizontal),
    ] {
        assert!(
            fixture.app().layout().over_note_area(Pos2::new(x, y)),
            "前提"
        );
        assert_eq!(fixture.icon_at(Pos2::new(x, y)), expected, "x {x}");
    }
}

// ---- Review Focus ----

/// 重なる位置では、押したときに動く音符で決める。 前に描いた半透明の音符が重なっていても、表示対象の音符の上は
/// つかめる形になり、動くのは表示対象の音符である。
#[test]
fn a_target_note_over_a_translucent_note_shows_the_grab_cursor() {
    let mut fixture = other_vocal_scene("gc-focus-overlap");
    // 半透明の音符は x 150〜250。 音符 A (x 100〜200) と x 150〜200 で重なる
    assert_eq!(fixture.note_icon(170.0, 41.5), CursorIcon::Grab, "重なり");
    assert_eq!(
        fixture.note_icon(220.0, 41.5),
        CursorIcon::Default,
        "半透明だけ"
    );
    let press = at(&fixture, 170.0, 41.5);
    assert_eq!(fixture.press_icon(press), CursorIcon::Grabbing);
    let up = at(&fixture, 170.0, 22.5);
    fixture.move_to(up);
    assert!(fixture.session().in_transaction(), "表示対象の音符が動く");
}

/// 接する 2 つの音符の境目は、前の音符の右端 (後に描いた音符の本体でもある)。
#[test]
fn the_boundary_of_touching_notes_shows_the_cursor_of_what_the_press_moves() {
    let mut fixture = touching("gc-focus-touching");
    // 音符は x 100〜130 と x 130〜160
    assert_eq!(fixture.note_icon(130.0, 41.5), CursorIcon::ResizeHorizontal);
    assert_eq!(fixture.note_icon(130.5, 41.5), CursorIcon::Grab);
}

/// 押したまま、別のウィンドウへ切り替えて戻っても、つかんでいる形は残らない。
#[test]
fn losing_the_focus_drops_the_grabbing_cursor() {
    let mut note_scene = Fixture::vocal_fixture("gc-focus-note");
    let mut lane_scene = Fixture::lane_fixture("gc-focus-lane", 48000);
    let note_press = at(&note_scene, 150.0, 41.5);
    let lane_press = lane_scene.lane_pos(100.0, 0);
    for (what, fixture, press) in [
        ("音符", &mut note_scene, note_press),
        ("レーン", &mut lane_scene, lane_press),
    ] {
        assert_eq!(fixture.press_icon(press), CursorIcon::Grabbing, "{what}");
        fixture.frame_with(vec![Event::WindowFocused(false)]);
        assert_ne!(fixture.cursor_icon(), CursorIcon::Grabbing, "{what}");
        fixture.frame_with(vec![Event::WindowFocused(true)]);
        assert_ne!(fixture.cursor_icon(), CursorIcon::Grabbing, "{what}");
        // 後から届く離すイベントの後は、つかめる形に戻る
        assert_eq!(fixture.release_icon(press), CursorIcon::Grab, "{what}");
    }
}

/// 共通の場面に、2 つ目の歌ってみたボーカルを足し、1 つ目を選んだ場面。 2 つ目の音符は、中心 6000 セントの
/// x 150〜250 と、中心 5900 セントの x 500〜600 (y 52.5〜68.5)。
fn other_vocal_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.load_wav("cover2.wav", 48000, 480_000);
    fixture.install_analysis(vec![note_a(), note_b()], None);
    fixture.install_analysis_on(
        1,
        vec![
            note(5, 72_000, 48000, 6000.0, 1.0),
            note(6, 240_000, 48000, 5900.0, 1.0),
        ],
        None,
    );
    fixture.click_row(0);
    fixture.set_lower_height_for_scene();
    fixture.scroll_vocal_to(22);
    fixture
}
