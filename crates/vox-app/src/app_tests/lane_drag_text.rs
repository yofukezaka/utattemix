//! レーンのドラッグで開始位置を動かした量の文の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-27-f201-editing-hints.md` の `### レーンの動いた量`、検証項目 E16〜E18 と、実装計画の
//! Review Focus の 3 つ目)。
//!
//! 期待値は literal。 拡大率 100 px/秒 (10 px が 0.100 秒)、表示幅 1000 px、音源は 48000 Hz。

use egui::epaint::TextShape;
use egui::{Event, Rect};
use vox_core::{Command, FrameOffset};

use super::note_selection::at;
use super::return_to_playhead::{five_lane_scene, rest};
use super::timing_drag::{drag_texts, lone};
use super::*;

/// 描いた量の文の図形。
fn lane_text_shapes(fixture: &Fixture) -> Vec<TextShape> {
    fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => text.galley.text().ends_with(" 秒").then_some(text),
            _ => None,
        })
        .collect()
}

pub(super) fn lane_texts(fixture: &Fixture) -> Vec<String> {
    lane_text_shapes(fixture)
        .iter()
        .map(|shape| shape.galley.text().to_string())
        .collect()
}

impl Fixture {
    /// レーン `index` の x `from` で押して、同じ描画のまま置く。
    fn press_lane(&mut self, index: usize, from: f32) {
        let pos = self.lane_pos(from, index);
        self.press_with(pos, NONE);
    }

    /// レーン `index` の x `to` へ 1 回の描画で動かして、量の文を返す。
    fn move_on_lane(&mut self, index: usize, to: f32) -> Vec<String> {
        let pos = self.lane_pos(to, index);
        self.move_to(pos);
        lane_texts(self)
    }

    fn release_on_lane(&mut self, index: usize, to: f32) {
        let pos = self.lane_pos(to, index);
        self.release_with(pos, NONE);
    }

    fn set_offset(&mut self, samples: i64) {
        let track = self.track_id(0);
        assert!(self.session_mut().apply(Command::SetOffset {
            track,
            samples: FrameOffset(samples),
        }));
        self.harness.run();
    }
}

// ---- E16: 限度に収めた後の差を、決まりの書式で出す ----

#[test]
fn e16_the_amount_follows_the_drag_with_a_sign() {
    let mut fixture = Fixture::lane_fixture("ld-e16", 48000);
    fixture.press_lane(0, 100.0);
    for (to, expected) in [
        (112.0, "+0.120 秒"),
        (88.0, "-0.120 秒"),
        (100.0, "0.000 秒"),
        (250.0, "+1.500 秒"),
    ] {
        assert_eq!(fixture.move_on_lane(0, to), [expected], "x {to}");
    }
}

/// 25600 px/秒で 4 px は 0.156 ms なので、どちらの向きも 0 に丸まる。
#[test]
fn e16_an_amount_that_rounds_to_zero_has_no_sign() {
    let mut fixture = Fixture::lane_fixture("ld-e16-zero", 48000);
    for _ in 0..8 {
        fixture.click_button("拡大");
    }
    assert_eq!(fixture.app().viewport().pixels_per_second, 25600.0);
    for to in [104.0, 96.0] {
        fixture.press_lane(0, 100.0);
        assert_eq!(fixture.move_on_lane(0, to), ["0.000 秒"], "x {to}");
        assert_ne!(fixture.offset_of(0), 0, "x {to}: 動いてはいる");
        fixture.move_on_lane(0, 100.0);
        fixture.release_on_lane(0, 100.0);
        fixture.harness.run();
    }
}

/// 開始位置の限度は ±3600 秒。 量は、限度に収めた後の開始位置との差になる。
#[test]
fn e16_the_amount_stops_at_the_limit_of_the_offset() {
    for (label, start, to, limit, expected) in [
        (
            "ld-e16-max",
            172_800_000 - 2400,
            200.0,
            172_800_000,
            "+0.050 秒",
        ),
        (
            "ld-e16-min",
            -172_800_000 + 2400,
            0.0,
            -172_800_000,
            "-0.050 秒",
        ),
    ] {
        let mut fixture = Fixture::lane_fixture(label, 48000);
        fixture.set_offset(start);
        fixture.press_lane(0, 100.0);
        assert_eq!(fixture.move_on_lane(0, to), [expected], "{label}");
        assert_eq!(fixture.offset_of(0), limit, "{label}");
    }
}

// ---- E17: ドラッグの間だけ出る ----

#[test]
fn e17_the_amount_shows_from_4px_until_the_release() {
    let mut fixture = Fixture::lane_fixture("ld-e17", 48000);
    fixture.press_lane(0, 100.0);
    assert_eq!(lane_texts(&fixture), Vec::<String>::new(), "押しただけ");
    assert_eq!(fixture.move_on_lane(0, 103.0), Vec::<String>::new(), "3 px");
    assert_eq!(fixture.move_on_lane(0, 104.0), ["+0.040 秒"], "4 px");
    assert_eq!(
        fixture.move_on_lane(0, 103.0),
        ["+0.030 秒"],
        "ドラッグの後は 3 px でも出る"
    );
    fixture.release_on_lane(0, 103.0);
    assert_eq!(lane_texts(&fixture), Vec::<String>::new(), "離した");
    fixture.harness.run();
    assert_eq!(lane_texts(&fixture), Vec::<String>::new());
}

#[test]
fn e17_the_amount_disappears_when_the_window_loses_the_focus() {
    let mut fixture = Fixture::lane_fixture("ld-e17-focus", 48000);
    fixture.press_lane(0, 100.0);
    assert_eq!(fixture.move_on_lane(0, 150.0), ["+0.500 秒"], "前提");
    fixture.frame_with(vec![Event::WindowFocused(false)]);
    assert_eq!(lane_texts(&fixture), Vec::<String>::new());
    assert_eq!(
        fixture.move_on_lane(0, 200.0),
        Vec::<String>::new(),
        "離すイベントが来る前に動かしても出ない"
    );
}

/// ドキュメントを差し替えると消える。
#[test]
fn e17_the_amount_disappears_when_the_document_is_replaced() {
    let mut fixture = Fixture::lane_fixture("ld-e17-drop", 48000);
    fixture.press_lane(0, 100.0);
    assert_eq!(fixture.move_on_lane(0, 150.0), ["+0.500 秒"], "前提");
    fixture.replace_by_opening_a_project("lane.wav");
    assert_eq!(lane_texts(&fixture), Vec::<String>::new());
    assert_eq!(fixture.move_on_lane(0, 200.0), Vec::<String>::new());
}

/// 音符のドラッグの文と同じ位置に出て、ウィンドウの内側に残る。
#[test]
fn e17_the_amount_follows_the_pointer_and_stays_inside_the_window() {
    let mut fixture = Fixture::lane_fixture("ld-e17-position", 48000);
    fixture.press_lane(0, 100.0);
    let to = fixture.lane_pos(150.0, 0);
    fixture.move_to(to);
    let positions: Vec<Pos2> = lane_text_shapes(&fixture)
        .iter()
        .map(|shape| shape.pos)
        .collect();
    // ポインター + (14, 18) が背景の左上で、文字はその内側の (6, 4)
    assert_eq!(positions, [to + vec2(20.0, 22.0)]);

    fixture.move_to(Pos2::new(-500.0, -500.0));
    let positions: Vec<Pos2> = lane_text_shapes(&fixture)
        .iter()
        .map(|shape| shape.pos)
        .collect();
    assert_eq!(positions, [Pos2::new(6.0, 4.0)]);

    let size = fixture.size;
    fixture.move_to(Pos2::new(size.x + 500.0, size.y + 500.0));
    let shapes = lane_text_shapes(&fixture);
    assert_eq!(shapes.len(), 1);
    let drawn = Rect::from_min_size(shapes[0].pos, shapes[0].galley.size());
    let window = Rect::from_min_size(Pos2::ZERO, size);
    assert!(
        window.contains_rect(drawn),
        "{drawn:?} は {window:?} の内側"
    );
}

// ---- E18: 下段と表示対象に依らない ----

#[test]
fn e18_the_amount_shows_while_the_lower_pane_is_the_mixer() {
    let mut fixture = Fixture::lane_fixture("ld-e18-mixer", 48000);
    fixture.click_button("ミキサー");
    assert!(fixture.app().layout().vocal_editor_area.is_none(), "前提");
    fixture.press_lane(0, 100.0);
    assert_eq!(fixture.move_on_lane(0, 150.0), ["+0.500 秒"]);
}

#[test]
fn e18_the_amount_shows_without_a_target_vocal() {
    let mut fixture = Fixture::new("ld-e18-karaoke");
    let path = fixture
        .tmp
        .write("karaoke.wav", &wav_pcm16(1, 48000, &[0; 48000]));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs();
    fixture.settle();
    fixture.harness.run();
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.track_count(), 1);
    fixture.press_lane(0, 100.0);
    assert_eq!(fixture.move_on_lane(0, 150.0), ["+0.500 秒"]);
}

/// 音符のドラッグの文は、今と同じミリ秒の文だけ。
#[test]
fn e18_a_note_drag_keeps_its_text_and_shows_no_lane_amount() {
    let mut fixture = lone("ld-e18-note");
    let press = at(&fixture, 115.0, 41.5);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, 41.5);
    fixture.move_to(to);
    assert_eq!(drag_texts(&fixture), ["+100 ms"]);
    assert_eq!(lane_texts(&fixture), Vec::<String>::new());
}

// ---- `再生位置へ戻る` の上を通るドラッグ ----

/// ボタンの外で押したレーンのドラッグは、ボタンの上へ動いても続き、そこで離してもボタンは押されない。
#[test]
fn a_lane_drag_over_the_return_button_goes_on_and_does_not_press_it() {
    let (mut fixture, _fake) = five_lane_scene("ld-return-button");
    rest(&mut fixture);
    let button = fixture.shown_button();
    let from = button.center() - vec2(150.0, 0.0);
    assert!(!button.contains(from), "前提: ボタンの外で押す");

    fixture.press_with(from, NONE);
    fixture.move_to(button.center());
    assert!(
        fixture.shown_button().contains(button.center()),
        "前提: ボタンは出たまま"
    );
    assert_eq!(lane_texts(&fixture), ["+1.500 秒"]);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Grabbing);

    fixture.release_with(button.center(), NONE);
    fixture.harness.step();
    assert_eq!(fixture.offset_of(4), 72000, "レーンのドラッグは確定する");
    fixture.assert_start(10.0, "ボタンは押されず、表示は動かない");
    fixture.shown_button();
}

// ---- Review Focus: ドラッグの最中にトラックが消える、解析が終わる ----

/// ドラッグの最中の削除は、離すまで待たされる。 量の文は、今の開始位置の差のままで、離すと消える。
#[test]
fn a_track_removed_during_the_drag_keeps_the_text_right_until_the_release() {
    let mut fixture = Fixture::lane_fixture("ld-focus-remove", 48000);
    fixture.press_lane(0, 100.0);
    assert_eq!(fixture.move_on_lane(0, 150.0), ["+0.500 秒"], "前提");
    let track = fixture.track_id(0);
    fixture.session_mut().apply(Command::RemoveTrack { track });
    fixture.harness.step();
    assert_eq!(lane_texts(&fixture), ["+0.500 秒"]);
    assert_eq!(fixture.move_on_lane(0, 120.0), ["+0.200 秒"]);
    fixture.release_on_lane(0, 120.0);
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 0, "離した後に消える");
    assert_eq!(lane_texts(&fixture), Vec::<String>::new());
}

/// 押してから 4 px 動くまでの間にトラックが消えると、ドラッグは始まらず、文は出ない。
#[test]
fn a_track_gone_before_the_drag_shows_no_text() {
    let mut fixture = Fixture::lane_fixture("ld-focus-gone", 48000);
    fixture.press_lane(0, 100.0);
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
    fixture.harness.step();
    assert_eq!(fixture.move_on_lane(0, 150.0), Vec::<String>::new());
}

/// ドラッグの最中に歌い出しの探索が終わっても、量の文は、ドラッグで動かした量のままになる。
#[test]
fn a_search_that_finishes_during_the_drag_does_not_change_the_amount() {
    let (mut fixture, gates) = Fixture::with_alignment("ld-focus-search", true);
    fixture.add_judged_backing(100);
    let _vocal = fixture.add_voice("vocal.wav");
    fixture.calibrate_default(Some(1000.0));
    gates.aligner.wait_entered(1);
    fixture.press_lane(1, 100.0);
    assert_eq!(fixture.move_on_lane(1, 150.0), ["+0.500 秒"], "前提");
    fixture.finish_search(&gates, 0);
    assert_eq!(lane_texts(&fixture), ["+0.500 秒"]);
    assert_eq!(fixture.move_on_lane(1, 120.0), ["+0.200 秒"]);
}
