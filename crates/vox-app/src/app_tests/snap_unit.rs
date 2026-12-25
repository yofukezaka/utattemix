//! 合わせる単位の画面のテスト (feature doc `docs/superpowers/specs/2026-12-25-f179-snap-unit.md` の検証項目 U4〜U8・U10)。
//!
//! 場面は `app_tests/timing_drag.rs` の `lone` (音符は x 100〜130) に 120 BPM (起点 0 秒) を置いたもので、合わせる単位は
//! 起動時の `16分`。 100 px/秒では 16 分の線が 12.5 px (125 ms) おきで、x = 100, 112.5, 125, …。 吸い付く距離は 12.5 / 3 px。

use eframe::egui::Modifiers;

use super::timing_drag::{lone, span, timing_of};
use super::*;

const CTRL: Modifiers = Modifiers::CTRL;

/// `lone` に 120 BPM を置く。
fn lone_on_beat(label: &str) -> Fixture {
    let mut fixture = lone(label);
    fixture.set_tempo_120();
    fixture
}

// ---- U4: 吸い付く距離 ----

#[test]
fn u4_the_body_start_snaps_within_a_third_of_the_spacing() {
    let mut fixture = lone_on_beat("su-u4-body");
    fixture.press_x(115.0);
    // 開始は 121 px: 125 px の線まで 4 px
    fixture.move_to_x(136.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    fixture.assert_snap_lines(&[125.0], "距離の中");
    // 開始は 120 px: 125 px の線まで 5 px
    fixture.move_to_x(135.0);
    assert_eq!(timing_of(&fixture, 1), span(1200, 300));
    fixture.assert_snap_lines(&[], "距離の外");
}

#[test]
fn u4_the_right_edge_snaps_within_a_third_of_the_spacing() {
    let mut fixture = lone_on_beat("su-u4-edge");
    fixture.press_x(129.0);
    // 終わりは 146 px: 150 px の線まで 4 px
    fixture.move_to_x(145.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 500));
    fixture.assert_snap_lines(&[150.0], "距離の中");
    // 終わりは 145 px: 150 px の線まで 5 px
    fixture.move_to_x(144.0);
    assert_eq!(timing_of(&fixture, 1), span(1000, 450));
    fixture.assert_snap_lines(&[], "距離の外");
}

// ---- U5: ドラッグの途中の拡大率の変更 ----

#[test]
fn u5_zooming_out_during_the_drag_gets_coarser_from_the_next_move() {
    let mut fixture = lone_on_beat("su-u5-zoom-out");
    fixture.press_x(115.0);
    fixture.move_to_x(121.0);
    fixture.lines(4.0, CTRL);
    assert_close(
        fixture.app().viewport().pixels_per_second,
        50.0,
        "前提: 横の拡大率",
    );
    // 50 px/秒の 16分は 8 分 (12.5 px = 250 ms おき)。 押した点から 6 px = 120 ms。 1125 ms の 16 分の線には合わない
    fixture.move_to_x(121.0);
    assert_eq!(timing_of(&fixture, 1), span(1120, 300));
    assert!(fixture.snap_lines().is_empty());
    // 押した点から 11 px = 220 ms。 1250 ms の 8 分の線まで 1.5 px
    fixture.move_to_x(126.0);
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    assert_eq!(fixture.snap_lines().len(), 1);
}
