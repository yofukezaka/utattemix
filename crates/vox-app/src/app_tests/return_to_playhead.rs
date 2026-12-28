//! `再生位置へ戻る` の画面のテスト (feature doc `docs/superpowers/specs/2026-12-27-f201-editing-hints.md` の
//! 検証項目 E8〜E12 と、実装計画の Review Focus)。
//!
//! 拡大率 100 px/秒、表示幅 1000 px (1 画面 10 秒)、曲は 48000 Hz の 40 秒の無音。 期待値は literal。
//! 再生中は次の描画が要求され続けるので、出来事を 1 つずつ 1 回の描画で渡して進める (`run` は使わない)。

use egui::accesskit::Role;
use egui::{Order, PointerButton, Rect};
use vox_core::{FakeOutput, FrameOffset};

use super::audio::read_left;
use super::playback_paging::{paging_scene, wheel_lines};
use super::vocal_editor::near;
use super::*;

const BUTTON: &str = "再生位置へ戻る";
const PLAY: &str = "再生";
const PAUSE: &str = "一時停止";
const STOP: &str = "停止";

/// ふつうのボタンの塗り (橙でない)。
const BUTTON_FILL: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);

impl Fixture {
    pub(super) fn return_button(&self) -> Option<Rect> {
        self.query_part(Role::Button, BUTTON)
            .map(|node| node.rect())
    }

    #[track_caller]
    pub(super) fn shown_button(&self) -> Rect {
        let button = self.return_button();
        assert!(button.is_some(), "「{BUTTON}」が出ている");
        button.unwrap_or(Rect::NOTHING)
    }

    /// ボタンの四角に塗った色。
    #[track_caller]
    fn button_fills(&self) -> Vec<Color32> {
        let button = self.shown_button();
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect) if (rect.rect.min - button.min).length() < 2.0 => {
                    ((rect.rect.max - button.max).length() < 2.0).then_some(rect.fill)
                }
                _ => None,
            })
            .collect()
    }

    /// ほかの部品の四角。
    fn other_part_rects(&self) -> Vec<Option<Rect>> {
        let layout = self.app().layout();
        vec![
            layout.toolbar,
            layout.status,
            layout.upper,
            layout.lower,
            layout.timeline,
            layout.ruler,
            layout.lanes,
            layout.scrollbar,
            layout.zoom_buttons,
            layout.track_list,
            layout.vocal_editor_area,
            layout.inspector,
            layout.side_pane_tabs,
        ]
    }

    pub(super) fn offsets(&self) -> Vec<FrameOffset> {
        self.session()
            .document()
            .tracks()
            .iter()
            .map(|track| track.offset)
            .collect()
    }

    fn playhead_secs(&self) -> f64 {
        self.session().playhead_seconds().0
    }

    /// 開いているメニューが占める四角。
    #[track_caller]
    fn open_menu_rect(&self) -> Rect {
        let rects: Vec<Rect> = self.harness.ctx.memory(|memory| {
            let layers = memory.areas().visible_layer_ids();
            layers
                .into_iter()
                .filter(|layer| layer.order == Order::Foreground)
                .filter_map(|layer| memory.area_rect(layer.id))
                .collect()
        });
        assert_eq!(rects.len(), 1, "開いているメニューが 1 つある: {rects:?}");
        rects[0]
    }

    /// 再生中は描画が落ち着かないので、1 回ずつ描画してメニューを開く。
    #[track_caller]
    fn open_menu_stepping(&mut self, label: &str) {
        let nodes: Vec<_> = self
            .harness
            .query_all_by_label(label)
            .filter(|node| self.is_menu_bar_button(node))
            .collect();
        assert_eq!(nodes.len(), 1, "メニュー「{label}」が 1 つある");
        nodes[0].click();
        drop(nodes);
        self.harness.run_steps(3);
    }

    fn press_escape(&mut self) {
        self.frame_with(vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        self.harness.run_steps(3);
    }

    pub(super) fn drag_stepping(&mut self, from: Pos2, to: Pos2) {
        self.pointer_to(from);
        self.button_down(from, PointerButton::Primary);
        self.pointer_to(to);
        self.button_up(to, PointerButton::Primary);
    }
}

/// 0.5 秒から再生し、手で 1 画面先 (10 秒) へ動かして、ページ送りを休ませる。
#[track_caller]
pub(super) fn rest(fixture: &mut Fixture) {
    fixture.play_at(0.5);
    fixture.page_forward_by_hand();
    fixture.assert_start(10.0, "手で動かした");
}

#[track_caller]
fn resting_scene(label: &str) -> (Fixture, FakeOutput) {
    let (mut fixture, fake) = paging_scene(label, 40);
    rest(&mut fixture);
    (fixture, fake)
}

/// 5 本のトラックのレーンが、レーンの表示領域 (400 px) を下まで埋める場面。 下端の中央のボタンは、5 本目のレーンに重なる。
#[track_caller]
pub(super) fn five_lane_scene(label: &str) -> (Fixture, FakeOutput) {
    let (mut fixture, fake) = paging_scene(label, 40);
    let path = fixture.tmp.path().join("paging.wav");
    for _ in 0..4 {
        fixture.load(&path);
    }
    // レーン 5 本の高さは 96 × 5 = 480 px。 下端の中央のボタンが 5 本目のレーンに重なる
    fixture.calibrate(Some(1000.0), 480.0);
    assert_eq!(fixture.track_count(), 5);
    (fixture, fake)
}

// ---- E8: 休んでいる間だけ出る ----

#[test]
fn e8_the_button_shows_only_while_the_paging_rests_during_playback() {
    let (mut fixture, _fake) = paging_scene("rp-e8", 40);
    fixture.play_at(0.5);
    assert_eq!(fixture.return_button(), None, "再生位置が見えている");
    let before = fixture.other_part_rects();

    fixture.page_forward_by_hand();
    let button = fixture.shown_button();
    // 出た描画の次も比べる (出ているかで配置を変えると、次の描画からずれる)
    fixture.harness.step();
    assert_eq!(fixture.other_part_rects(), before, "ほかの部品は動かない");
    let lanes = must(fixture.app().layout().lanes, "lanes");
    // ボタンの幅は日本語の書体で変わる。 egui は部品の四角を 1/32 px の目に丸めるので、中央のずれはそこまで許す
    let off_center = button.center().x - lanes.center().x;
    assert!(off_center.abs() <= 1.0 / 32.0, "{button:?}");
    assert!(near(button.bottom(), lanes.bottom() - 8.0), "{button:?}");
    assert!(near(button.height(), 32.0), "{button:?}");

    fixture.press(PAUSE);
    assert_eq!(fixture.return_button(), None, "一時停止");

    // 始め直すと再生位置が左端に来るので、もう一度手で動かす
    fixture.press(PLAY);
    fixture.page_forward_by_hand();
    fixture.shown_button();
    fixture.press(STOP);
    assert_eq!(fixture.return_button(), None, "停止");
    fixture.page_forward_by_hand();
    assert_eq!(fixture.return_button(), None, "停止中に手で動かした");

    // 再生が進んで、再生位置がまた見える
    fixture.play_at(0.5);
    fixture.page_forward_by_hand();
    fixture.shown_button();
    fixture.advance_to(12.0);
    assert_eq!(fixture.return_button(), None, "再生が進んで見えた");

    // 手で戻して、再生位置がまた見える
    fixture.page_forward_by_hand();
    fixture.shown_button();
    fixture.click_scrollbar(100.0);
    fixture.assert_start(10.5, "手で戻した");
    assert_eq!(fixture.return_button(), None, "手で戻して見えた");
}

#[test]
fn e8_the_button_is_a_plain_button_without_a_hint() {
    let (mut fixture, _fake) = resting_scene("rp-plain");
    assert_eq!(fixture.button_fills(), vec![BUTTON_FILL]);

    let texts = fixture.painted_texts();
    let center = fixture.shown_button().center();
    fixture.pointer_to(center);
    fixture.harness.run_steps(10);
    assert_eq!(fixture.painted_texts(), texts, "ホバーの文は出ない");
}

// ---- E9: 押すと左端に来て、ページ送りが働く ----

#[test]
fn e9_pressing_brings_the_playhead_to_the_left_edge_and_paging_resumes() {
    let (mut fixture, _fake) = resting_scene("rp-e9");
    fixture.advance_to(3.0);
    let center = fixture.shown_button().center();
    fixture.click_stepping(center, PointerButton::Primary);
    fixture.assert_start(3.0, "再生位置が左端");
    fixture.harness.step();
    assert_eq!(fixture.return_button(), None, "戻ったら消える");
    fixture.advance_to(13.001);
    fixture.assert_start(13.0, "ページ送りが働く");
}

/// 40 秒の曲の 1 画面は 10 秒なので、表示開始時刻は 30 秒まで。
#[test]
fn e9_near_the_end_the_view_stops_at_the_end_of_the_song() {
    for (playhead, expected) in [(29.999, 29.999), (30.0, 30.0), (35.0, 30.0)] {
        let (mut fixture, _fake) = resting_scene("rp-e9-end");
        fixture.advance_to(playhead);
        let center = fixture.shown_button().center();
        fixture.click_stepping(center, PointerButton::Primary);
        fixture.assert_start(expected, &format!("{playhead}"));
        fixture.harness.step();
        assert_eq!(fixture.return_button(), None, "{playhead}");
    }
}

// ---- E10: 表示のほかは変わらない ----

#[test]
fn e10_pressing_inside_the_button_changes_only_the_view() {
    let (mut fixture, _fake) = five_lane_scene("rp-e10-in");
    fixture.play_at(0.5);
    let (from, to) = (fixture.ruler_pos(100.0), fixture.ruler_pos(300.0));
    fixture.drag_stepping(from, to);
    let selection = fixture.app().selection();
    assert!(selection.is_some(), "範囲選択がある");
    let offsets = fixture.offsets();
    let history = fixture.session().history_len();
    assert_eq!(fixture.app().selected_track(), None, "押す前");

    for (name, start) in [("左", 10.0), ("右", 10.5), ("上", 10.5), ("下", 10.5)] {
        fixture.page_forward_by_hand();
        fixture.assert_start(start, name);
        let button = fixture.shown_button();
        let point = match name {
            "左" => Pos2::new(button.left() + 1.0, button.center().y),
            "右" => Pos2::new(button.right() - 1.0, button.center().y),
            "上" => Pos2::new(button.center().x, button.top() + 1.0),
            _ => Pos2::new(button.center().x, button.bottom() - 1.0),
        };
        fixture.click_stepping(point, PointerButton::Primary);
        fixture.assert_start(0.5, name);
        assert!(fixture.session().is_playing(), "{name}: 再生中");
        assert_close(fixture.playhead_secs(), 0.5, name);
        assert_eq!(fixture.app().selection(), selection, "{name}: 範囲選択");
        assert_eq!(fixture.app().selected_track(), None, "{name}: トラック");
        assert_eq!(fixture.offsets(), offsets, "{name}: 開始位置");
        assert_eq!(fixture.session().history_len(), history, "{name}: 履歴");
    }
}

#[test]
fn e10_drags_and_middle_clicks_on_the_button_do_not_reach_the_lane() {
    let (mut fixture, _fake) = five_lane_scene("rp-e10-drag");
    rest(&mut fixture);
    let offsets = fixture.offsets();
    let history = fixture.session().history_len();
    let button = fixture.shown_button();

    let from = Pos2::new(button.left() + 1.0, button.center().y);
    fixture.drag_stepping(from, from + vec2(100.0, 0.0));
    assert_eq!(fixture.offsets(), offsets, "レーンのドラッグにならない");
    assert_eq!(fixture.session().history_len(), history);
    fixture.assert_start(10.0, "ボタンの外で離したら押さない");
    assert_close(fixture.playhead_secs(), 0.5, "ドラッグ");

    fixture.click_stepping(button.center(), PointerButton::Middle);
    assert_close(fixture.playhead_secs(), 0.5, "中クリック");
    fixture.assert_start(10.0, "中クリック");

    // ホイールは、ボタンの上でも今までどおりに効く
    fixture.wheel_at(button.center(), wheel_lines(1.0, Modifiers::SHIFT));
    fixture.assert_start(11.0, "Shift+ホイール");
}

#[test]
fn e10_a_click_1px_outside_the_button_reaches_the_lane() {
    let (mut fixture, _fake) = five_lane_scene("rp-e10-out");
    rest(&mut fixture);
    // (ボタンの外の点, 押す前に表示を手で動かすスクロールバーの x, そのときの表示開始時刻)
    let cases = [
        ("左", None, 10.0),
        ("右", Some(880.0), 20.0),
        ("上", Some(20.0), 10.0),
        ("下", Some(880.0), 20.0),
    ];
    for (name, scrollbar_x, start) in cases {
        if let Some(x) = scrollbar_x {
            fixture.click_scrollbar(x);
        }
        fixture.assert_start(start, name);
        let first = fixture.app().layout().lane_tracks[0];
        fixture.harness.state_mut().select_track_for_test(first);
        let button = fixture.shown_button();
        let point = match name {
            "左" => Pos2::new(button.left() - 1.0, button.center().y),
            "右" => Pos2::new(button.right() + 1.0, button.center().y),
            "上" => Pos2::new(button.center().x, button.top() - 1.0),
            _ => Pos2::new(button.center().x, button.bottom() + 1.0),
        };
        let lanes = must(fixture.app().layout().lanes, "lanes");
        fixture.click_stepping(point, PointerButton::Primary);
        assert_close(
            fixture.playhead_secs(),
            start + f64::from(point.x - lanes.left()) / 100.0,
            name,
        );
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.app().layout().lane_tracks[4]),
            "{name}: 下のレーンのトラックを選ぶ"
        );
        fixture.assert_start(start, name);
    }
}

/// egui は、直接当たる部品のない位置を、近くの部品の上とみなす。 レーンの操作になる外の点で、ボタンが重ねた見た目に
/// ならず、押されもしないことを確かめる。
#[test]
fn e10_a_pointer_1px_outside_the_button_does_not_highlight_it() {
    let (mut fixture, _fake) = resting_scene("rp-e10-hover");
    let button = fixture.shown_button();
    for point in [
        Pos2::new(button.left() - 1.0, button.center().y),
        Pos2::new(button.right() + 1.0, button.center().y),
        Pos2::new(button.center().x, button.top() - 1.0),
        Pos2::new(button.center().x, button.bottom() + 1.0),
    ] {
        fixture.pointer_to(point);
        fixture.harness.step();
        assert_eq!(fixture.button_fills(), vec![BUTTON_FILL], "{point:?}");
    }
    fixture.pointer_to(Pos2::new(button.left() + 1.0, button.center().y));
    fixture.harness.step();
    assert_ne!(
        fixture.button_fills(),
        vec![BUTTON_FILL],
        "内側は重ねた見た目"
    );
}

/// レーンのドラッグになる 5 px の動きは、egui ではまだクリックなので、外で始めた操作がボタンを一緒に押さないことを
/// 確かめる。
#[test]
fn e10_a_short_lane_drag_from_1px_outside_does_not_press_the_button() {
    let (mut fixture, _fake) = five_lane_scene("rp-e10-short");
    rest(&mut fixture);
    let button = fixture.shown_button();
    let from = Pos2::new(button.left() - 1.0, button.center().y);

    fixture.drag_stepping(from, from + vec2(5.0, 0.0));
    assert_eq!(
        fixture.offsets()[4],
        FrameOffset(2400),
        "レーンのドラッグになる"
    );
    fixture.assert_start(10.0, "ボタンは押されない");
}

// ---- E11: 収まるときだけ出る ----

#[test]
fn e11_the_button_fits_in_the_shortest_upper_pane_and_hides_in_too_narrow_lanes() {
    let (mut fixture, _fake) = resting_scene("rp-e11");
    let width = fixture.shown_button().width();

    fixture.harness.state_mut().set_preferred_upper_height(0.0);
    fixture.harness.step();
    fixture.harness.step();
    let lanes = must(fixture.app().layout().lanes, "lanes");
    assert!(lanes.height() < 400.0, "上段が低い: {lanes:?}");
    let button = fixture.shown_button();
    assert!(lanes.contains_rect(button), "{lanes:?} {button:?}");
    assert!(near(button.bottom(), lanes.bottom() - 8.0), "{button:?}");

    let size = fixture.size;
    for (lanes_width, fits) in [
        (width + 16.0, true),
        (width + 15.0, false),
        (width + 16.0, true),
    ] {
        fixture
            .harness
            .set_size(vec2(size.x - (1000.0 - lanes_width), size.y));
        fixture.harness.step();
        fixture.harness.step();
        assert_close(
            fixture.app().timeline_width(),
            f64::from(lanes_width),
            "レーンの幅",
        );
        assert_eq!(fixture.return_button().is_some(), fits, "幅 {lanes_width}");
    }
    let lanes = must(fixture.app().layout().lanes, "lanes");
    let button = fixture.shown_button();
    assert!(near(button.left(), lanes.left() + 8.0), "{button:?}");
    assert!(near(button.right(), lanes.right() - 8.0), "{button:?}");
}

// ---- E12: ウィンドウの下になり、終了の待ちの間は押せない ----

#[test]
fn e12_an_open_window_stays_above_the_button() {
    let (mut fixture, _fake) = resting_scene("rp-e12-window");
    let button = fixture.shown_button();
    fixture.press("— BPM");
    let window = fixture
        .harness
        .get_by_role_and_label(Role::Window, "テンポと拍子")
        .rect();
    let title = Pos2::new(window.center().x, window.top() + 12.0);
    fixture.drag_stepping(title, title + (button.center() - window.center()));
    fixture.harness.run_steps(3);
    let window = fixture
        .harness
        .get_by_role_and_label(Role::Window, "テンポと拍子")
        .rect();
    assert!(window.contains_rect(button), "{window:?} {button:?}");
    fixture.shown_button();
    let layer = fixture.harness.ctx.layer_id_at(button.center());
    assert!(
        layer.is_some_and(|layer| layer.order != Order::Background),
        "ウィンドウが手前: {layer:?}"
    );

    fixture.click_stepping(button.center(), PointerButton::Primary);
    fixture.harness.run_steps(3);
    fixture.assert_start(10.0, "ウィンドウの下のボタンは押せない");

    // 閉じれば押せる
    fixture.press("— BPM");
    fixture.click_stepping(button.center(), PointerButton::Primary);
    fixture.assert_start(0.5, "閉じた後");
}

/// 低い上段と狭いウィンドウ (幅 800 px) で「表示」のメニューを開くと、メニューがボタンに重なる。 メニューとボタンの
/// 幅と位置は日本語の書体で変わるので、押す点は、両方の四角が重なる所から求める。
#[test]
fn e12_an_open_menu_stays_above_the_button() {
    let (mut fixture, _fake) = resting_scene("rp-e12-menu");
    let size = fixture.size;
    fixture.harness.state_mut().set_preferred_upper_height(0.0);
    fixture.harness.set_size(vec2(800.0, size.y));
    fixture.harness.step();
    fixture.harness.step();
    fixture.open_menu_stepping("表示");
    let button = fixture.shown_button();
    let menu = fixture.open_menu_rect();
    let overlap = button.intersect(menu);
    assert!(
        overlap.is_positive(),
        "前提: メニュー {menu:?} がボタン {button:?} に重なる"
    );
    let point = overlap.center();
    let layer = fixture.harness.ctx.layer_id_at(point);
    assert!(
        layer.is_some_and(|layer| layer.order != Order::Background),
        "メニューが手前: {layer:?}"
    );

    fixture.click_stepping(point, PointerButton::Primary);
    fixture.harness.run_steps(3);
    fixture.assert_start(10.0, "メニューの下のボタンは押せない");

    // 閉じれば、同じ点で押せる
    fixture.press_escape();
    assert!(
        fixture.shown_button().contains(point),
        "前提: 同じ点がボタンの上"
    );
    fixture.click_stepping(point, PointerButton::Primary);
    fixture.assert_start(0.5, "閉じた後");
}

#[test]
fn e12_the_button_cannot_be_pressed_while_the_shutdown_waits() {
    let (mut fixture, stop) =
        super::autosave::stopped_write_scene_with("rp-e12-closing", |fixture| {
            let path = fixture
                .tmp
                .write("long.wav", &wav_pcm16(1, 48000, &vec![0; 40 * 48000]));
            fixture.load(&path);
            fixture.calibrate_default(Some(1000.0));
        });
    rest(&mut fixture);
    fixture.push_close();
    fixture.harness.run_steps(3);
    assert!(fixture.session().is_playing(), "待ちの間も再生している");

    let node = fixture.query_part(Role::Button, BUTTON);
    assert_eq!(
        node.map(|node| node.accesskit_node().is_disabled()),
        Some(true),
        "無効の見た目で出る"
    );
    let center = fixture.shown_button().center();
    fixture.click_stepping(center, PointerButton::Primary);
    fixture.assert_start(10.0, "押せない");
    stop.release();
}

// ---- Review Focus ----

/// 押している間に再生位置が見えるようになってボタンが消えても、その押しはレーンのクリックにもドラッグにもならない。
#[test]
fn a_press_on_the_button_never_reaches_the_lane_after_the_button_disappears() {
    let (mut fixture, _fake) = five_lane_scene("rp-focus-gone");
    rest(&mut fixture);
    let offsets = fixture.offsets();
    for (drag_px, start, playhead) in [(0.0, 10.0, 12.0), (100.0, 20.0, 22.0)] {
        fixture.assert_start(start, "休んでいる");
        let center = fixture.shown_button().center();
        fixture.pointer_to(center);
        fixture.button_down(center, PointerButton::Primary);
        fixture.advance_to(playhead);
        assert_eq!(fixture.return_button(), None, "押している間に消える");
        let release = center + vec2(drag_px, 0.0);
        fixture.pointer_to(release);
        fixture.button_up(release, PointerButton::Primary);

        assert_close(fixture.playhead_secs(), playhead, "再生位置");
        assert_eq!(fixture.app().selected_track(), None, "トラック");
        assert_eq!(fixture.offsets(), offsets, "開始位置");
        fixture.assert_start(start, "表示");
        fixture.page_forward_by_hand();
    }
}

/// ループ再生中に押すと、今の再生位置へ動き、その後のループの戻りでも追う。
#[test]
fn pressing_during_a_loop_follows_the_playhead_through_the_next_return() {
    let (mut fixture, fake) = paging_scene("rp-focus-loop", 40);
    assert!(
        fixture
            .session_mut()
            .set_loop_range(Some((Seconds(2.0), Seconds(14.0))))
    );
    fixture.session_mut().set_loop(true);
    fixture.play_at(2.5);
    fixture.page_forward_by_hand();
    fixture.assert_start(10.0, "手で動かした");

    let center = fixture.shown_button().center();
    fixture.click_stepping(center, PointerButton::Primary);
    fixture.assert_start(2.5, "今の再生位置が左端");

    fixture.advance_to(13.99);
    fixture.assert_start(12.5, "1 画面先");
    // 14 秒で折り返して 2.01 秒へ
    read_left(&fake, 960);
    fixture.harness.step();
    assert_close(fixture.playhead_secs(), 2.01, "折り返した");
    fixture.assert_start(2.01, "折り返した先が左端");
}
