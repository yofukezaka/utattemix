//! ループ範囲の帯の画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f148-loop-range-ui.md` の
//! 検証項目 U1・U2)。
//!
//! 拡大率 100 px/秒、表示幅 1000 px、表示開始時刻 0、長さ 20 秒の歌ってみたボーカル 1 本。 期待値の色は literal。

use egui::{Modifiers, Rect};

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

fn loop_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    fixture
}

impl Fixture {
    /// ループ範囲を `Session` に直接決めて、描き直す。
    fn put_loop_range(&mut self, start: f64, end: f64) {
        assert!(
            self.session_mut()
                .set_loop_range(Some((Seconds(start), Seconds(end))))
        );
        self.harness.run();
    }

    fn loop_range_secs(&self) -> Option<(f64, f64)> {
        self.session()
            .loop_range()
            .map(|(start, end)| (start.0, end.0))
    }

    fn set_looping(&mut self, looping: bool) {
        self.session_mut().set_loop(looping);
        self.harness.run();
    }

    fn timeline_left(&self) -> f32 {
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
    fn assert_loop_drawn(&self, band: Option<(f32, f32)>, lines: &[f32], looping: bool) {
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

#[test]
fn u1_only_the_visible_part_is_drawn_at_the_view_edges() {
    let mut fixture = loop_fixture("loop-u1-edges");
    let pointer = fixture.ruler_pos(500.0);
    fixture.hover(pointer);
    fixture.lines(1.0, Modifiers::SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.0));
    // 表示は 1 秒から 11 秒
    let cases: [((f64, f64), Option<(f32, f32)>, &[f32]); 6] = [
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

#[test]
fn u2_the_loop_band_is_under_the_selection_band_and_the_contents() {
    let mut fixture = loop_fixture("loop-u2");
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
    // 時刻の文字と小節番号
    let ruler_texts = indices(
        &|shape| matches!(shape, Shape::Text(text) if ruler.contains(text.pos)),
        "時間ルーラーの文字",
    );
    assert!(!fixture.bar_numbers().is_empty(), "小節番号が出ている");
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
    assert!(selection.1 < ruler_texts.0, "{selection:?} {ruler_texts:?}");
    assert!(ticks.1 < playhead.0, "{ticks:?} {playhead:?}");
    assert!(ruler_texts.1 < playhead.0, "{ruler_texts:?} {playhead:?}");
    // レーン: 背景 < ループの帯と線 < 小節と拍の線 < 波形 < 範囲選択の帯
    assert!(lane_background.1 < band.0, "{lane_background:?} {band:?}");
    assert!(edges.0 > lane_background.1, "{lane_background:?} {edges:?}");
    assert!(band.1 < grid.0, "{band:?} {grid:?}");
    assert!(edges.1 < grid.0, "{edges:?} {grid:?}");
    assert!(grid.1 < waveform.0, "{grid:?} {waveform:?}");
    assert!(waveform.1 < selection.0, "{waveform:?} {selection:?}");
}
