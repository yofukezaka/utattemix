//! ループ範囲の帯、端のドラッグ、「再生」メニューの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f148-loop-range-ui.md` の検証項目 U1〜U7 と、実装計画の Review Focus)。
//!
//! 拡大率 100 px/秒、表示幅 1000 px、表示開始時刻 0。 長さは、断らなければ 20 秒 (歌ってみたボーカル 1 本)。
//! 期待値の色は literal。

// 番号付きの信号の値 (例: 0.5420074462890625) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use egui::accesskit::{Role, Toggled};
use egui::{Modifiers, Rect};
use vox_core::{Command, FakeOutput};

use super::audio::{read_left, speakers};
use super::vocal_editor::near;
use super::*;

/// 帯の塗りの不透明度 (ループ再生がオン、オフ)。
const BAND_ON: u8 = 48;
const BAND_OFF: u8 = 20;
/// 端の線の不透明度 (ループ再生がオン、オフ)。
const LINE_ON: u8 = 230;
const LINE_OFF: u8 = 90;

fn loop_color(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x6F, 0xB5, alpha)
}

pub(super) fn loop_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    fixture
}

impl Fixture {
    /// ループ範囲を `Session` に直接決めて、描き直す。
    pub(super) fn put_loop_range(&mut self, start: f64, end: f64) {
        assert!(
            self.session_mut()
                .set_loop_range(Some((Seconds(start), Seconds(end))))
        );
        self.harness.run();
    }

    pub(super) fn loop_range_secs(&self) -> Option<(f64, f64)> {
        self.session()
            .loop_range()
            .map(|(start, end)| (start.0, end.0))
    }

    pub(super) fn set_looping(&mut self, looping: bool) {
        self.session_mut().set_loop(looping);
        self.harness.run();
    }

    pub(super) fn timeline_left(&self) -> f32 {
        must(self.app().layout().timeline, "timeline").left()
    }

    /// 帯の色の矩形の (矩形, 不透明度)。 x はタイムラインの左端から。
    fn loop_bands(&self) -> Vec<(Rect, u8)> {
        let origin = vec2(self.timeline_left(), 0.0);
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect) => [BAND_ON, BAND_OFF]
                    .into_iter()
                    .find(|&alpha| rect.fill == loop_color(alpha))
                    .map(|alpha| (rect.rect.translate(-origin), alpha)),
                _ => None,
            })
            .collect()
    }

    /// 端の線の色の縦線の (タイムラインの左端からの x, 上端, 下端, 太さ, 不透明度)。 左から順。
    fn loop_lines(&self) -> Vec<(f32, f32, f32, f32, u8)> {
        let origin = self.timeline_left();
        let mut lines: Vec<_> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke } if points[0].x == points[1].x => {
                    [LINE_ON, LINE_OFF]
                        .into_iter()
                        .find(|&alpha| stroke.color == loop_color(alpha))
                        .map(|alpha| {
                            (
                                points[0].x - origin,
                                points[0].y,
                                points[1].y,
                                stroke.width,
                                alpha,
                            )
                        })
                }
                _ => None,
            })
            .collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        lines
    }

    /// 帯が `band` (左右の x) に、端の線が `lines` の x にあり、どちらも時間ルーラーの上端からレーンの下端まで
    /// 届き、`looping` の濃さである。
    #[track_caller]
    pub(super) fn assert_loop_drawn(&self, band: Option<(f32, f32)>, lines: &[f32], looping: bool) {
        let top = must(self.app().layout().ruler, "ruler").top();
        let bottom = must(self.app().layout().lanes, "lanes").bottom();
        let (band_alpha, line_alpha) = if looping {
            (BAND_ON, LINE_ON)
        } else {
            (BAND_OFF, LINE_OFF)
        };

        let bands = self.loop_bands();
        let band_matches = match band {
            None => bands.is_empty(),
            Some((left, right)) => {
                bands.len() == 1
                    && near(bands[0].0.left(), left)
                    && near(bands[0].0.right(), right)
                    && near(bands[0].0.top(), top)
                    && near(bands[0].0.bottom(), bottom)
                    && bands[0].1 == band_alpha
            }
        };
        assert!(
            band_matches,
            "帯: actual {bands:?}, expected {band:?} (y {top}〜{bottom}, 不透明度 {band_alpha})"
        );

        let actual = self.loop_lines();
        let lines_match = actual.len() == lines.len()
            && actual.iter().zip(lines).all(|(line, &x)| {
                near(line.0, x)
                    && near(line.1, top)
                    && near(line.2, bottom)
                    && line.3 == 1.5
                    && line.4 == line_alpha
            });
        assert!(
            lines_match,
            "線: actual {actual:?}, expected {lines:?} (y {top}〜{bottom}, 不透明度 {line_alpha})"
        );
    }
}

// ---- U1: 帯と両端の線 ----

#[test]
fn u1_the_band_and_edge_lines_are_drawn_and_are_weaker_while_not_looping() {
    let mut fixture = loop_fixture("loop-u1");
    fixture.assert_loop_drawn(None, &[], false);

    fixture.put_loop_range(1.0, 3.0);
    fixture.assert_loop_drawn(Some((100.0, 300.0)), &[100.0, 300.0], false);
    fixture.set_looping(true);
    fixture.assert_loop_drawn(Some((100.0, 300.0)), &[100.0, 300.0], true);

    // ボーカル編集の領域には描かない
    let vocal_top = must(fixture.app().layout().vocal_editor_area, "vocal area").top();
    let band = fixture.loop_bands()[0].0;
    assert!(band.bottom() <= vocal_top, "{band:?} {vocal_top}");

    assert!(fixture.session_mut().set_loop_range(None));
    fixture.harness.run();
    fixture.assert_loop_drawn(None, &[], true);
}

#[test]
fn u1_the_band_follows_the_zoom() {
    let mut fixture = loop_fixture("loop-u1-zoom");
    fixture.put_loop_range(3.0, 4.0);
    fixture.assert_loop_drawn(Some((300.0, 400.0)), &[300.0, 400.0], false);
    // 200 px/秒、表示開始時刻 2.5 秒
    fixture.click_button("拡大");
    fixture.assert_loop_drawn(Some((100.0, 300.0)), &[100.0, 300.0], false);
}

/// (ループ範囲 (秒), 帯の左右の x, 端の線の x)。
type Case = ((f64, f64), Option<(f32, f32)>, &'static [f32]);

#[test]
fn u1_only_the_visible_part_is_drawn_at_the_view_edges() {
    let mut fixture = loop_fixture("loop-u1-edges");
    let pointer = fixture.ruler_pos(500.0);
    fixture.hover(pointer);
    fixture.lines(1.0, Modifiers::SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.0));
    // 表示は 1 秒から 11 秒。 (ループ範囲, 帯の左右の x, 端の線の x)
    let cases: [Case; 6] = [
        ((1.0, 3.0), Some((0.0, 200.0)), &[0.0, 200.0]),
        ((0.99, 3.0), Some((0.0, 200.0)), &[200.0]),
        ((3.0, 11.0), Some((200.0, 1000.0)), &[200.0, 1000.0]),
        ((3.0, 11.01), Some((200.0, 1000.0)), &[200.0]),
        ((12.0, 14.0), None, &[]),
        ((0.2, 0.8), None, &[]),
    ];
    for ((start, end), band, lines) in cases {
        fixture.put_loop_range(start, end);
        fixture.assert_loop_drawn(band, lines, false);
    }
}

// ---- U2: 重なりの順 ----

/// レーンが 2 本のときの順。 2 本目のレーンは別の色の背景を持ち、帯はその上に、2 本目のレーンまで届く。
#[test]
fn u2_the_loop_band_is_under_the_selection_band_and_the_contents() {
    let mut fixture = Fixture::new("loop-u2");
    fixture.load_long_tracks(2);
    fixture.calibrate_default(Some(1000.0));
    fixture.set_tempo_120();
    fixture.put_loop_range(1.0, 3.0);
    let (from, to) = (fixture.ruler_pos(200.0), fixture.ruler_pos(400.0));
    fixture.drag(from, to);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(2.0), Seconds(4.0)))
    );

    let shapes = fixture.shapes();
    let ruler = must(fixture.app().layout().ruler, "ruler");
    let lanes = must(fixture.app().layout().lanes, "lanes");
    let indices = |matches: &dyn Fn(&Shape) -> bool, what: &str| {
        let found: Vec<usize> = shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| matches(shape))
            .map(|(index, _)| index)
            .collect();
        assert!(!found.is_empty(), "{what} がある");
        (found[0], found[found.len() - 1])
    };
    let filled =
        |shape: &Shape, color: Color32| matches!(shape, Shape::Rect(rect) if rect.fill == color);

    let ruler_background = indices(
        &|shape| {
            matches!(shape, Shape::Rect(rect)
                if rect.fill == Color32::from_rgb(0x1C, 0x1F, 0x26) && rect.rect == ruler)
        },
        "時間ルーラーの背景",
    );
    let lane_background = indices(
        &|shape| {
            matches!(shape, Shape::Rect(rect)
                if rect.fill == Color32::from_rgb(0x11, 0x13, 0x18) && rect.rect == lanes)
        },
        "レーンの背景",
    );
    let second_lane_background = indices(
        &|shape| filled(shape, Color32::from_rgb(0x15, 0x17, 0x1D)),
        "2 本目のレーンの背景",
    );
    let band = indices(&|shape| filled(shape, loop_color(BAND_OFF)), "ループの帯");
    let edges = indices(
        &|shape| {
            matches!(shape, Shape::LineSegment { stroke, .. }
                if stroke.color == loop_color(LINE_OFF))
        },
        "ループの端の線",
    );
    let selection = indices(
        &|shape| filled(shape, Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 40)),
        "範囲選択の帯",
    );
    let ticks = indices(
        &|shape| {
            matches!(shape, Shape::LineSegment { points, stroke }
                if stroke.color == TICK_COLOR && ruler.contains(points[0]))
        },
        "目盛り",
    );
    // 時刻の文字と小節番号。 時刻を置く位置は時間ルーラーの上端の 1 px 上なので、上へ 1 px 広げた矩形で集める
    let text_area =
        egui::Rect::from_min_max(egui::pos2(ruler.left(), ruler.top() - 1.0), ruler.max);
    let times = indices(
        &|shape| {
            matches!(shape, Shape::Text(text)
                if text_area.contains(text.pos) && text.galley.text().contains(':'))
        },
        "時刻の文字",
    );
    let numbers = indices(
        &|shape| {
            matches!(shape, Shape::Text(text)
                if text_area.contains(text.pos)
                    && text.galley.text().chars().all(|c| c.is_ascii_digit()))
        },
        "小節番号",
    );
    let playhead = indices(
        &|shape| matches!(shape, Shape::LineSegment { stroke, .. } if stroke.color == PLAYHEAD_COLOR),
        "再生位置の線",
    );
    let grid = indices(
        &|shape| {
            matches!(shape, Shape::LineSegment { points, stroke }
                if (stroke.color == Color32::from_white_alpha(18)
                    || stroke.color == Color32::from_white_alpha(56))
                    && lanes.contains(points[0]))
        },
        "小節と拍の線",
    );
    let waveform = indices(
        &|shape| {
            matches!(shape, Shape::LineSegment { points, stroke }
                if ROLE_COLORS.contains(&stroke.color)
                    && points[0].x == points[1].x
                    && lanes.contains(points[0]))
        },
        "波形",
    );

    // 時間ルーラー: 背景 < ループの帯と線 < 範囲選択の帯 < 目盛りと小節番号 < 再生位置の線
    assert!(ruler_background.1 < band.0, "{ruler_background:?} {band:?}");
    assert!(band.1 < selection.0, "{band:?} {selection:?}");
    assert!(edges.1 < selection.0, "{edges:?} {selection:?}");
    assert!(selection.1 < ticks.0, "{selection:?} {ticks:?}");
    assert!(selection.1 < times.0, "{selection:?} {times:?}");
    assert!(selection.1 < numbers.0, "{selection:?} {numbers:?}");
    assert!(ticks.1 < playhead.0, "{ticks:?} {playhead:?}");
    assert!(times.1 < playhead.0, "{times:?} {playhead:?}");
    assert!(numbers.1 < playhead.0, "{numbers:?} {playhead:?}");
    // レーン: 背景 < ループの帯と線 < 小節と拍の線 < 波形 < 範囲選択の帯
    assert!(lane_background.1 < band.0, "{lane_background:?} {band:?}");
    assert!(edges.0 > lane_background.1, "{lane_background:?} {edges:?}");
    assert!(
        second_lane_background.1 < band.0,
        "{second_lane_background:?} {band:?}"
    );
    assert!(
        second_lane_background.1 < edges.0,
        "{second_lane_background:?} {edges:?}"
    );
    // 帯は 2 本目のレーン (レーンの表示領域の上端から 80〜160 px) まで届く
    let band_rect = fixture.loop_bands()[0].0;
    assert!(
        band_rect.top() <= lanes.top() + 80.0 && band_rect.bottom() >= lanes.top() + 160.0,
        "{band_rect:?} {lanes:?}"
    );
    assert!(band.1 < grid.0, "{band:?} {grid:?}");
    assert!(edges.1 < grid.0, "{edges:?} {grid:?}");
    assert!(grid.1 < waveform.0, "{grid:?} {waveform:?}");
    assert!(waveform.1 < selection.0, "{waveform:?} {selection:?}");
}

// ---- U3: 端をつかむ所とドラッグ ----

/// 時間ルーラーの上の段と下の段の、上端からの y。
pub(super) const UPPER_ROW: f32 = 12.0;
pub(super) const LOWER_ROW: f32 = 22.0;

impl Fixture {
    /// 時間ルーラーの左端から `x`、上端から `dy` の位置。
    pub(super) fn ruler_at(&self, x: f32, dy: f32) -> Pos2 {
        let ruler = must(self.app().layout().ruler, "ruler");
        Pos2::new(ruler.left() + x, ruler.top() + dy)
    }

    /// ループ範囲が (`start`, `end`) である (誤差 1e-9 秒まで)。
    #[track_caller]
    pub(super) fn assert_loop_range(&self, start: f64, end: f64) {
        let actual = self.loop_range_secs();
        assert!(
            actual.is_some_and(|(a, b)| (a - start).abs() < 1e-9 && (b - end).abs() < 1e-9),
            "ループ範囲: actual {actual:?}, expected ({start}, {end})"
        );
    }

    /// 帯の左右の x (タイムラインの左端から) が (`left`, `right`) である。
    #[track_caller]
    fn assert_band_x(&self, left: f32, right: f32) {
        let bands = self.loop_bands();
        assert!(
            bands.len() == 1 && near(bands[0].0.left(), left) && near(bands[0].0.right(), right),
            "帯: actual {bands:?}, expected ({left}, {right})"
        );
    }
}

#[test]
fn u3_the_cursor_changes_near_the_edges_on_both_ruler_rows() {
    let mut fixture = loop_fixture("loop-u3-cursor");
    fixture.put_loop_range(1.0, 3.0);
    for dy in [UPPER_ROW, LOWER_ROW] {
        for (x, expected) in [
            (100.0, egui::CursorIcon::ResizeHorizontal),
            (95.0, egui::CursorIcon::ResizeHorizontal),
            (105.0, egui::CursorIcon::ResizeHorizontal),
            (94.0, egui::CursorIcon::Default),
            (106.0, egui::CursorIcon::Default),
            (200.0, egui::CursorIcon::Default),
            (300.0, egui::CursorIcon::ResizeHorizontal),
        ] {
            let pos = fixture.ruler_at(x, dy);
            fixture.hover(pos);
            assert_eq!(fixture.cursor_icon(), expected, "x {x}, dy {dy}");
        }
    }
    // レーンの上では左右の矢印にならない (レーンのつかめる形)
    let pos = fixture.lanes_pos(100.0, 40.0);
    fixture.hover(pos);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Grab);
}

#[test]
fn u3_dragging_an_edge_moves_only_that_edge() {
    for dy in [UPPER_ROW, LOWER_ROW] {
        let mut fixture = loop_fixture("loop-u3-drag");
        fixture.put_loop_range(1.0, 3.0);

        let (from, to) = (fixture.ruler_at(100.0, dy), fixture.ruler_at(200.0, dy));
        fixture.drag(from, to);
        fixture.assert_loop_range(2.0, 3.0);
        assert_eq!(fixture.app().selection(), None);
        assert_eq!(fixture.app().playhead(), Seconds(0.0));

        // 線から 3 px ずれた所を押しても、動いた量はポインターと同じ 100 px ぶん
        let (from, to) = (fixture.ruler_at(303.0, dy), fixture.ruler_at(403.0, dy));
        fixture.drag(from, to);
        fixture.assert_loop_range(2.0, 4.0);
        let (from, to) = (fixture.ruler_at(197.0, dy), fixture.ruler_at(97.0, dy));
        fixture.drag(from, to);
        fixture.assert_loop_range(1.0, 4.0);
        assert_eq!(fixture.app().selection(), None);
    }
}

#[test]
fn u3_a_small_movement_on_an_edge_seeks_and_four_pixels_drags() {
    let mut fixture = loop_fixture("loop-u3-threshold");
    fixture.put_loop_range(1.0, 3.0);
    let (p100, p103) = (fixture.ruler_pos(100.0), fixture.ruler_pos(103.0));
    fixture.drag(p100, p103);
    fixture.assert_loop_range(1.0, 3.0);
    assert_eq!(fixture.app().playhead(), Seconds(1.0));

    let (p300, p304) = (fixture.ruler_pos(300.0), fixture.ruler_pos(304.0));
    fixture.drag(p300, p304);
    fixture.assert_loop_range(1.0, 3.04);
    assert_eq!(fixture.app().playhead(), Seconds(1.0));
    assert_eq!(fixture.app().selection(), None);
}

#[test]
fn u3_dragging_inside_the_band_selects_a_range() {
    let mut fixture = loop_fixture("loop-u3-inside");
    fixture.put_loop_range(1.0, 3.0);
    for (from, to, selection) in [
        (150.0, 250.0, (1.5, 2.5)),
        (106.0, 200.0, (1.06, 2.0)),
        (294.0, 200.0, (2.0, 2.94)),
    ] {
        let (from, to) = (fixture.ruler_pos(from), fixture.ruler_pos(to));
        fixture.drag(from, to);
        assert_eq!(
            fixture.app().selection(),
            Some((Seconds(selection.0), Seconds(selection.1)))
        );
        fixture.assert_loop_range(1.0, 3.0);
    }
}

#[test]
fn u3_dragging_an_edge_keeps_the_selection_and_clicking_an_edge_clears_it() {
    let mut fixture = loop_fixture("loop-u3-selection");
    fixture.put_loop_range(1.0, 3.0);
    let (from, to) = (fixture.ruler_pos(500.0), fixture.ruler_pos(700.0));
    fixture.drag(from, to);
    let selection = Some((Seconds(5.0), Seconds(7.0)));
    assert_eq!(fixture.app().selection(), selection);

    let (p100, p200) = (fixture.ruler_pos(100.0), fixture.ruler_pos(200.0));
    fixture.drag(p100, p200);
    fixture.assert_loop_range(2.0, 3.0);
    assert_eq!(fixture.app().selection(), selection, "端のドラッグ");

    fixture.click_at(p200);
    assert_eq!(fixture.app().selection(), None, "端の上のクリック");
    assert_eq!(fixture.app().playhead(), Seconds(2.0));
    fixture.assert_loop_range(2.0, 3.0);
}

// ---- U4: 止まる所、離したときの反映、取りやめ ----

/// 長さ 1 秒の歌ってみたボーカル 1 本。
pub(super) fn one_second_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    let path = fixture.tmp.write("one.wav", &silent_wav(1, &[]));
    fixture.load(&path);
    fixture.calibrate_default(Some(1000.0));
    fixture
}

#[test]
fn u4_an_edge_stops_a_tenth_before_the_other_edge_and_at_the_start() {
    let mut fixture = loop_fixture("loop-u4-stops");
    fixture.put_loop_range(1.0, 3.0);
    let (from, to) = (fixture.ruler_pos(100.0), fixture.ruler_pos(500.0));
    fixture.drag(from, to);
    fixture.assert_loop_range(2.9, 3.0);

    fixture.put_loop_range(1.0, 3.0);
    let (from, to) = (fixture.ruler_pos(300.0), fixture.ruler_pos(0.0));
    fixture.drag(from, to);
    fixture.assert_loop_range(1.0, 1.1);

    let (from, to) = (fixture.ruler_pos(100.0), fixture.ruler_pos(-50.0));
    fixture.drag(from, to);
    fixture.assert_loop_range(0.0, 1.1);
}

#[test]
fn u4_a_pointer_left_of_a_scrolled_view_moves_the_edge_to_the_view_edge() {
    let mut fixture = loop_fixture("loop-u4-view");
    fixture.put_loop_range(2.0, 4.0);
    let pointer = fixture.ruler_pos(500.0);
    fixture.hover(pointer);
    fixture.lines(1.0, Modifiers::SHIFT);
    // 表示は 1 秒から。 始めの線は x = 100
    let (from, to) = (fixture.ruler_pos(100.0), fixture.ruler_pos(-50.0));
    fixture.drag(from, to);
    fixture.assert_loop_range(1.0, 4.0);
}

#[test]
fn u4_an_edge_stops_at_the_end_of_the_song() {
    let mut fixture = one_second_fixture("loop-u4-song-end");
    fixture.put_loop_range(0.2, 0.5);
    let (from, to) = (fixture.ruler_pos(50.0), fixture.ruler_pos(400.0));
    fixture.drag(from, to);
    fixture.assert_loop_range(0.2, 1.0);

    // 終わりが曲の終わりより後ろにある範囲は、始めを動かしても終わりが変わらない
    fixture.put_loop_range(0.5, 3.0);
    let (from, to) = (fixture.ruler_pos(50.0), fixture.ruler_pos(80.0));
    fixture.drag(from, to);
    fixture.assert_loop_range(0.8, 3.0);
    let (from, to) = (fixture.ruler_pos(80.0), fixture.ruler_pos(200.0));
    fixture.drag(from, to);
    fixture.assert_loop_range(1.0, 3.0);
}

#[test]
fn u4_the_range_is_applied_once_on_release() {
    let mut fixture = loop_fixture("loop-u4-release");
    fixture.put_loop_range(1.0, 3.0);
    let (p100, p200, p250) = (
        fixture.ruler_pos(100.0),
        fixture.ruler_pos(200.0),
        fixture.ruler_pos(250.0),
    );
    fixture.press_with(p100, Modifiers::NONE);
    fixture.assert_band_x(100.0, 300.0);
    fixture.move_to(p200);
    fixture.assert_band_x(200.0, 300.0);
    fixture.assert_loop_range(1.0, 3.0);
    fixture.move_to(p250);
    fixture.assert_band_x(250.0, 300.0);
    fixture.assert_loop_range(1.0, 3.0);
    fixture.release_with(p250, Modifiers::NONE);
    fixture.assert_loop_range(2.5, 3.0);
    fixture.assert_band_x(250.0, 300.0);
}

#[test]
fn u4_dragging_an_edge_while_playing_keeps_playing_and_the_loop_switch() {
    for looping in [false, true] {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = Fixture::with_audio("loop-u4-playing", &fake, None);
        fixture.load_numbered("カラオケ音源");
        assert!(
            fixture
                .session_mut()
                .set_loop_range(Some((Seconds(0.2), Seconds(0.8))))
        );
        fixture.session_mut().set_loop(looping);
        fixture.press("再生");
        fixture.settle();
        assert!(fixture.session().is_playing());

        fixture.drag_ruler(80.0, 95.0);
        fixture.assert_loop_range(0.2, 0.95);
        assert!(fixture.session().is_playing(), "looping {looping}");
        assert_eq!(fixture.session().is_looping(), looping);
    }
}

#[test]
fn u4_losing_the_window_focus_keeps_the_range_and_the_next_drag_works() {
    let mut fixture = loop_fixture("loop-u4-focus");
    fixture.put_loop_range(1.0, 3.0);
    let (p100, p200, p250) = (
        fixture.ruler_pos(100.0),
        fixture.ruler_pos(200.0),
        fixture.ruler_pos(250.0),
    );
    fixture.press_with(p100, Modifiers::NONE);
    fixture.move_to(p200);
    fixture.assert_band_x(200.0, 300.0);
    fixture.frame_with(vec![Event::WindowFocused(false)]);
    fixture.harness.run();
    fixture.assert_band_x(100.0, 300.0);
    fixture.assert_loop_range(1.0, 3.0);
    fixture.move_to(p250);
    fixture.release_with(p250, Modifiers::NONE);
    fixture.harness.run();
    fixture.assert_loop_range(1.0, 3.0);

    fixture.drag(p100, p200);
    fixture.assert_loop_range(2.0, 3.0);
}

#[test]
fn u4_the_cursor_stays_while_an_edge_is_held() {
    let mut fixture = loop_fixture("loop-u4-cursor");
    fixture.put_loop_range(1.0, 3.0);
    let p100 = fixture.ruler_pos(100.0);
    let lanes = fixture.lanes_pos(600.0, 40.0);
    fixture.hover(p100);
    fixture.press_with(p100, Modifiers::NONE);
    fixture.move_to(lanes);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::ResizeHorizontal);
    fixture.release_with(lanes, Modifiers::NONE);
    fixture.harness.run();
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Grab, "レーンの上");

    // 端のほかで始めたドラッグは、端の上を通っても変えない
    fixture.put_loop_range(1.0, 3.0);
    let (p150, p300) = (fixture.ruler_pos(150.0), fixture.ruler_pos(300.0));
    fixture.hover(p150);
    fixture.press_with(p150, Modifiers::NONE);
    fixture.move_to(p300);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Default);
    fixture.release_with(p300, Modifiers::NONE);
}

// ---- 実装計画の Review Focus ----

#[test]
fn a_scroll_and_a_zoom_during_a_drag_keep_the_edge_at_the_pointer() {
    let mut fixture = loop_fixture("loop-focus-wheel");
    fixture.put_loop_range(1.0, 6.0);
    let (p103, p203) = (fixture.ruler_pos(103.0), fixture.ruler_pos(203.0));
    fixture.hover(p103);
    fixture.press_with(p103, Modifiers::NONE);
    fixture.move_to(p203);
    fixture.assert_band_x(200.0, 600.0);

    // 横に 1 秒ぶんスクロールする
    fixture.lines(1.0, Modifiers::SHIFT);
    fixture.assert_band_x(200.0, 500.0);
    fixture.assert_loop_range(1.0, 6.0);
    fixture.release_with(p203, Modifiers::NONE);
    fixture.harness.run();
    fixture.assert_loop_range(3.0, 6.0);
    fixture.assert_band_x(200.0, 500.0);

    // 拡大しても、端はポインターから押したときのずれ (−3 px) の所にある
    fixture.hover(p203);
    fixture.press_with(p203, Modifiers::NONE);
    fixture.move_to(p103);
    fixture.lines(-1.0, Modifiers::CTRL);
    let zoomed = fixture.app().viewport().pixels_per_second;
    assert!(zoomed > 100.0, "拡大した: {zoomed}");
    assert!(near(fixture.loop_bands()[0].0.left(), 100.0));
    fixture.release_with(p103, Modifiers::NONE);
    fixture.harness.run();
    assert!(
        near(fixture.loop_bands()[0].0.left(), 100.0),
        "離しても飛ばない"
    );
}

#[test]
fn an_edge_outside_the_view_is_not_grabbed() {
    let mut fixture = loop_fixture("loop-focus-hidden");
    let pointer = fixture.ruler_pos(500.0);
    fixture.hover(pointer);
    fixture.lines(1.0, Modifiers::SHIFT);
    // 表示は 1 秒から。 始めの線は x = -2
    fixture.put_loop_range(0.98, 5.0);
    let (p1, p100) = (fixture.ruler_pos(1.0), fixture.ruler_pos(100.0));
    fixture.hover(p1);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Default);
    fixture.drag(p1, p100);
    fixture.assert_loop_range(0.98, 5.0);
    assert!(fixture.app().selection().is_some(), "範囲選択になる");

    // 始めの線が左端ちょうど (x = 0) なら、つかめる
    fixture.put_loop_range(1.0, 5.0);
    fixture.hover(p1);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::ResizeHorizontal);
}

/// トラック一覧の境界と始めの線が x = 0 で重なるとき、境界の上で始めたドラッグは一覧の幅を変え、ループ範囲は変わらない。
#[test]
fn a_drag_from_the_track_list_border_does_not_change_the_loop_range() {
    let mut fixture = loop_fixture("loop-focus-border");
    fixture.put_loop_range(0.0, 2.0);
    let width = fixture.app().track_list_width();
    let (p0, p100) = (fixture.ruler_pos(0.0), fixture.ruler_pos(100.0));
    // 移動と解放を同じフレームで届ける (フレームを分けると、境界が先に動いて時間ルーラーの上の x が 0 に戻る)
    fixture.hover(p0);
    fixture.press_with(p0, Modifiers::NONE);
    fixture.release_with(p100, Modifiers::NONE);
    fixture.harness.run();
    assert_eq!(fixture.app().track_list_width(), width + 100.0);
    fixture.assert_loop_range(0.0, 2.0);

    // 1 px 内側ではつかめる
    let (p1, p101) = (fixture.ruler_pos(1.0), fixture.ruler_pos(101.0));
    fixture.drag(p1, p101);
    fixture.assert_loop_range(1.0, 2.0);
}

#[test]
fn a_range_replaced_during_a_drag_is_not_overwritten() {
    let mut fixture = loop_fixture("loop-focus-replaced");
    let (p100, p200) = (fixture.ruler_pos(100.0), fixture.ruler_pos(200.0));
    fixture.put_loop_range(1.0, 3.0);
    fixture.press_with(p100, Modifiers::NONE);
    fixture.move_to(p200);
    fixture.assert_band_x(200.0, 300.0);
    fixture.put_loop_range(4.0, 6.0);
    fixture.assert_band_x(400.0, 600.0);
    fixture.release_with(p200, Modifiers::NONE);
    fixture.harness.run();
    fixture.assert_loop_range(4.0, 6.0);

    // 新規プロジェクトで範囲が消えたら、復活させない
    fixture.put_loop_range(1.0, 3.0);
    fixture.hover(p100);
    fixture.press_with(p100, Modifiers::NONE);
    fixture.move_to(p200);
    assert!(fixture.session_mut().new_project());
    fixture.harness.run();
    assert_eq!(fixture.loop_range_secs(), None);
    fixture.assert_loop_drawn(None, &[], false);
    fixture.release_with(p200, Modifiers::NONE);
    fixture.harness.run();
    assert_eq!(fixture.loop_range_secs(), None);

    // 次のドラッグにも残さない
    fixture.put_loop_range(4.0, 6.0);
    let (p150, p250) = (fixture.ruler_pos(150.0), fixture.ruler_pos(250.0));
    fixture.drag(p150, p250);
    fixture.assert_loop_range(4.0, 6.0);
    assert!(fixture.app().selection().is_some());
}

#[test]
fn dragging_an_edge_after_removing_every_track_does_not_move_the_end() {
    let mut fixture = loop_fixture("loop-focus-empty");
    fixture.put_loop_range(1.0, 3.0);
    let track = fixture.track_at(0).id;
    assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
    fixture.harness.run();
    fixture.assert_loop_range(1.0, 3.0);

    let (p300, p100) = (fixture.ruler_pos(300.0), fixture.ruler_pos(100.0));
    fixture.drag(p300, p100);
    fixture.assert_loop_range(1.0, 3.0);
    let (p100, p200) = (fixture.ruler_pos(100.0), fixture.ruler_pos(200.0));
    fixture.drag(p100, p200);
    fixture.assert_loop_range(0.0, 3.0);
}

// ---- U5〜U7: 「再生」メニュー ----

const LOOP_SELECTION: &str = "選択範囲をループ範囲にする";
const CLEAR_LOOP: &str = "ループ範囲を消す";

impl Fixture {
    /// 「再生」メニューの項目 `item` が無効か。 見た後にメニューを閉じる。
    #[track_caller]
    pub(super) fn playback_item_disabled(&mut self, item: &str) -> bool {
        self.click_menu("再生");
        let disabled = self.item_disabled(item);
        self.click_menu("再生");
        disabled
    }

    fn toolbar_loop_toggled(&self) -> Option<Toggled> {
        self.query_part(Role::Button, "ループ再生")
            .and_then(|node| node.accesskit_node().toggled())
    }
}

#[test]
fn u5_looping_the_selection_shows_the_band_turns_the_loop_on_and_drops_the_selection() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("loop-u5", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.drag_ruler(25.0, 75.0);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.25), Seconds(0.75)))
    );
    assert!(!fixture.session().is_looping());

    fixture.choose_menu_item_stepping("再生", LOOP_SELECTION);
    fixture.settle();
    fixture.assert_loop_range(0.25, 0.75);
    assert!(fixture.session().is_looping());
    assert_eq!(fixture.toolbar_loop_toggled(), Some(Toggled::True));
    assert_eq!(fixture.app().selection(), None);
    fixture.assert_loop_drawn(Some((25.0, 75.0)), &[25.0, 75.0], true);

    // 続けて再生すると、消した選択範囲ではなくループ範囲に従う。 選択範囲が残っていれば、再生はその始め
    // (0.25 秒) からになる。 0.74 秒 (フレーム 35520) から再生すると、480 フレーム後に 0.25 秒へ戻る
    fixture.session_mut().seek(Seconds(0.74));
    fixture.settle();
    fixture.press("再生");
    fixture.settle();
    let output = read_left(&fake, 1024);
    // (35520 + 1) / 65536
    assert_eq!(output[0], 0.5420074462890625);
    // ループの後の 680 番目は、フレーム 12000 + 200 の (12201) / 65536
    assert_eq!(output[680], 0.1861724853515625);
}

#[test]
fn u6_the_selection_item_is_disabled_without_a_long_enough_selection_inside_the_song() {
    let mut fixture = one_second_fixture("loop-u6");
    assert!(
        fixture.playback_item_disabled(LOOP_SELECTION),
        "範囲選択がない"
    );
    // (始めの x, 終わりの x, 選べないか)。 曲は 1 秒 (x = 100)
    for (from, to, disabled) in [
        (50.0, 59.0, true),
        (150.0, 200.0, true),
        (91.0, 200.0, true),
        (90.0, 200.0, false),
        (50.0, 60.0, false),
    ] {
        // 前の範囲選択の端の近くから始めると端のドラッグになるので、先に消す
        let away = fixture.ruler_pos(500.0);
        fixture.click_at(away);
        let (from_pos, to_pos) = (fixture.ruler_pos(from), fixture.ruler_pos(to));
        fixture.drag(from_pos, to_pos);
        assert!(fixture.app().selection().is_some(), "x {from}〜{to}");
        assert_eq!(
            fixture.playback_item_disabled(LOOP_SELECTION),
            disabled,
            "x {from}〜{to}"
        );
    }

    // 曲の終わりをまたぐ選択範囲は、曲の終わりで切ってループ範囲にする
    let away = fixture.ruler_pos(500.0);
    fixture.click_at(away);
    let (from, to) = (fixture.ruler_pos(90.0), fixture.ruler_pos(200.0));
    fixture.drag(from, to);
    fixture.click_menu("再生");
    fixture.click_button(LOOP_SELECTION);
    fixture.assert_loop_range(0.9, 1.0);
}

#[test]
fn u7_clearing_the_loop_range_keeps_playing_and_the_loop_switch() {
    for looping in [false, true] {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = Fixture::with_audio("loop-u7", &fake, None);
        fixture.load_numbered("カラオケ音源");
        assert!(fixture.playback_item_disabled(CLEAR_LOOP), "範囲がない");
        assert!(
            fixture
                .session_mut()
                .set_loop_range(Some((Seconds(0.2), Seconds(0.8))))
        );
        fixture.session_mut().set_loop(looping);
        fixture.press("再生");
        fixture.settle();
        assert!(fixture.session().is_playing());
        fixture.assert_loop_drawn(Some((20.0, 80.0)), &[20.0, 80.0], looping);

        fixture.choose_menu_item_stepping("再生", CLEAR_LOOP);
        fixture.settle();
        assert_eq!(fixture.loop_range_secs(), None);
        fixture.assert_loop_drawn(None, &[], looping);
        assert!(fixture.session().is_playing(), "looping {looping}");
        assert_eq!(fixture.session().is_looping(), looping);
    }
}
