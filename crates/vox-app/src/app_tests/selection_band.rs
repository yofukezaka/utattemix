//! 範囲選択のドラッグ中の帯と縦線、両端のドラッグの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-25-f180-selection-band-drag.md` の検証項目 U1〜U12 と、実装計画の Review Focus)。
//!
//! 拡大率 100 px/秒、表示幅 1000 px、表示開始時刻 0。 長さは、断らなければ 20 秒 (歌ってみたボーカル 1 本)。
//! 期待値の色は literal。

// 番号付きの信号の値 (例: 0.3662261962890625) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use egui::{Modifiers, Rect};
use vox_core::FakeOutput;

use super::audio::{read_left, speakers};
use super::loop_range::{LOWER_ROW, UPPER_ROW, loop_fixture, one_second_fixture};
use super::project::CONFIRM;
use super::vocal_editor::near;
use super::*;
use crate::toolbar::ToolbarCommand;

fn selection_color(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, alpha)
}

impl Fixture {
    /// 範囲選択を、画面の操作を通さずに (`SelectionState` と `Session` の両方に) 置いて、描き直す。
    pub(super) fn put_selection(&mut self, start: f64, end: f64) {
        self.harness
            .state_mut()
            .put_selection_for_test(Seconds(start), Seconds(end));
        self.harness.run();
    }

    /// 範囲選択が `expected` (秒) である (誤差 1e-9 秒まで)。
    #[track_caller]
    pub(super) fn assert_selection(&self, expected: Option<(f64, f64)>) {
        let actual = self.app().selection().map(|(start, end)| (start.0, end.0));
        let matches = match (actual, expected) {
            (None, None) => true,
            (Some((a, b)), Some((start, end))) => {
                (a - start).abs() < 1e-9 && (b - end).abs() < 1e-9
            }
            _ => false,
        };
        assert!(
            matches,
            "範囲選択: actual {actual:?}, expected {expected:?}"
        );
    }

    /// 範囲選択の帯の色の矩形。 x はタイムラインの左端から。
    fn selection_bands(&self) -> Vec<Rect> {
        let origin = vec2(self.timeline_left(), 0.0);
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect) if rect.fill == selection_color(40) => {
                    Some(rect.rect.translate(-origin))
                }
                _ => None,
            })
            .collect()
    }

    /// 範囲選択の縦線の色の縦線の (タイムラインの左端からの x, 上端, 下端, 太さ)。 左から順。
    fn selection_lines(&self) -> Vec<(f32, f32, f32, f32)> {
        let origin = self.timeline_left();
        let mut lines: Vec<_> = self
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if points[0].x == points[1].x && stroke.color == selection_color(230) =>
                {
                    Some((points[0].x - origin, points[0].y, points[1].y, stroke.width))
                }
                _ => None,
            })
            .collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        lines
    }

    /// 帯が `band` (左右の x) にあって時間ルーラーの上端からレーンの下端まで届き、縦線が `lines` の x に
    /// あって時間ルーラーの上端から下端まで (レーンには出ない) である。
    #[track_caller]
    pub(super) fn assert_selection_drawn(&self, band: Option<(f32, f32)>, lines: &[f32]) {
        let ruler = must(self.app().layout().ruler, "ruler");
        let bottom = must(self.app().layout().lanes, "lanes").bottom();

        let bands = self.selection_bands();
        let band_matches = match band {
            None => bands.is_empty(),
            Some((left, right)) => {
                bands.len() == 1
                    && near(bands[0].left(), left)
                    && near(bands[0].right(), right)
                    && near(bands[0].top(), ruler.top())
                    && near(bands[0].bottom(), bottom)
            }
        };
        assert!(
            band_matches,
            "帯: actual {bands:?}, expected {band:?} (y {}〜{bottom})",
            ruler.top()
        );

        let actual = self.selection_lines();
        let lines_match = actual.len() == lines.len()
            && actual.iter().zip(lines).all(|(line, &x)| {
                near(line.0, x)
                    && near(line.1, ruler.top())
                    && near(line.2, ruler.bottom())
                    && line.3 == 1.5
            });
        assert!(
            lines_match,
            "縦線: actual {actual:?}, expected {lines:?} (y {}〜{})",
            ruler.top(),
            ruler.bottom()
        );
    }

    /// 時間ルーラーの `from` で押して `to` へ動かす (離さない)。
    pub(super) fn press_and_move_ruler(&mut self, from: f32, to: f32) {
        let (from, to) = (self.ruler_pos(from), self.ruler_pos(to));
        self.press_with(from, Modifiers::NONE);
        self.move_to(to);
    }

    /// 時間ルーラーの `x` で離して描き直す。
    pub(super) fn release_ruler(&mut self, x: f32) {
        let pos = self.ruler_pos(x);
        self.release_with(pos, Modifiers::NONE);
        self.harness.run();
    }

    /// 時間ルーラーの `from` から `to` へドラッグする。
    pub(super) fn drag_ruler_x(&mut self, from: f32, to: f32) {
        let (from, to) = (self.ruler_pos(from), self.ruler_pos(to));
        self.drag(from, to);
    }

    /// Shift+ホイールで、表示開始時刻を `seconds` 秒後ろにする (表示の 10% = 1 秒が 1 段)。
    fn scroll_seconds(&mut self, seconds: f32) {
        self.lines(seconds, Modifiers::SHIFT);
    }
}

// ---- U1・U2: ドラッグ中の帯と縦線 ----

#[test]
fn u1_u2_a_new_drag_shows_the_band_and_ruler_lines_from_four_pixels_and_only_while_dragging() {
    for looping in [false, true] {
        let mut fixture = loop_fixture("sel-u1");
        fixture.set_looping(looping);
        fixture.drag_ruler_x(600.0, 800.0);
        // ループ再生がオンで離すと、ループ範囲になって範囲選択は残らない (f181)
        let (kept, resting) = if looping {
            fixture.assert_loop_range(6.0, 8.0);
            (None, None)
        } else {
            (Some((6.0, 8.0)), Some((600.0, 800.0)))
        };
        fixture.assert_selection(kept);
        fixture.assert_selection_drawn(resting, &[]);

        fixture.press_and_move_ruler(200.0, 203.0);
        fixture.assert_selection_drawn(resting, &[]);
        for (x, band, lines) in [
            (204.0, Some((200.0, 204.0)), [200.0, 204.0]),
            (500.0, Some((200.0, 500.0)), [200.0, 500.0]),
            (100.0, Some((100.0, 200.0)), [100.0, 200.0]),
            (200.0, None, [200.0, 200.0]),
        ] {
            let pos = fixture.ruler_pos(x);
            fixture.move_to(pos);
            fixture.assert_selection_drawn(band, &lines);
            fixture.assert_selection(kept);
        }
        fixture.release_ruler(200.0);
        fixture.assert_selection(None);
        fixture.assert_selection_drawn(None, &[]);

        fixture.press_and_move_ruler(200.0, 500.0);
        fixture.assert_selection(None);
        fixture.release_ruler(500.0);
        if looping {
            fixture.assert_loop_range(2.0, 5.0);
            fixture.assert_selection(None);
            fixture.assert_selection_drawn(None, &[]);
            assert_eq!(fixture.app().playhead(), Seconds(2.0));
        } else {
            fixture.assert_selection(Some((2.0, 5.0)));
            fixture.assert_selection_drawn(Some((200.0, 500.0)), &[]);
            assert_eq!(fixture.app().playhead(), Seconds(0.0));
        }
    }
}

#[test]
fn u2_the_lines_are_drawn_only_for_the_ends_inside_the_view() {
    let mut fixture = loop_fixture("sel-u2-scroll");
    fixture.press_and_move_ruler(200.0, 500.0);
    // 表示開始 2 秒: 動かない側 (2 秒) は左端ちょうど
    fixture.scroll_seconds(1.0);
    fixture.scroll_seconds(1.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(2.0));
    fixture.assert_selection_drawn(Some((0.0, 500.0)), &[0.0, 500.0]);
    // 3 秒: 左の外
    fixture.scroll_seconds(1.0);
    fixture.assert_selection_drawn(Some((0.0, 500.0)), &[500.0]);
}

#[test]
fn u2_a_line_at_the_right_edge_is_drawn_and_one_outside_is_not() {
    let mut fixture = loop_fixture("sel-u2-right");
    let pointer = fixture.ruler_pos(900.0);
    fixture.hover(pointer);
    fixture.scroll_seconds(2.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(2.0));
    // 押した位置は 11 秒
    fixture.press_and_move_ruler(900.0, 500.0);
    fixture.assert_selection_drawn(Some((500.0, 900.0)), &[500.0, 900.0]);
    // 表示開始 1 秒: 11 秒は右端ちょうど
    fixture.scroll_seconds(-1.0);
    fixture.assert_selection_drawn(Some((500.0, 1000.0)), &[500.0, 1000.0]);
    // 表示開始 0 秒: 右の外
    fixture.scroll_seconds(-1.0);
    fixture.assert_selection_drawn(Some((500.0, 1000.0)), &[500.0]);
}

#[test]
fn u2_a_pointer_right_of_the_view_stops_the_moving_side_at_the_edge() {
    let mut fixture = loop_fixture("sel-u2-outside");
    fixture.press_and_move_ruler(500.0, 1000.0);
    fixture.assert_selection_drawn(Some((500.0, 1000.0)), &[500.0, 1000.0]);
    let outside = fixture.ruler_pos(1200.0);
    fixture.move_to(outside);
    fixture.assert_selection_drawn(Some((500.0, 1000.0)), &[500.0, 1000.0]);
    fixture.release_ruler(1200.0);
    fixture.assert_selection(Some((5.0, 10.0)));
}

// ---- U3: 端をつかむ ----

#[test]
fn u3_the_cursor_changes_near_the_selection_edges_on_both_ruler_rows() {
    let mut fixture = loop_fixture("sel-u3-cursor");
    fixture.put_selection(2.0, 4.0);
    for dy in [UPPER_ROW, LOWER_ROW] {
        for (x, expected) in [
            (200.0, egui::CursorIcon::ResizeHorizontal),
            (195.0, egui::CursorIcon::ResizeHorizontal),
            (205.0, egui::CursorIcon::ResizeHorizontal),
            (400.0, egui::CursorIcon::ResizeHorizontal),
            (194.0, egui::CursorIcon::Default),
            (206.0, egui::CursorIcon::Default),
            (194.9, egui::CursorIcon::Default),
            (300.0, egui::CursorIcon::Default),
        ] {
            let pos = fixture.ruler_at(x, dy);
            fixture.hover(pos);
            assert_eq!(fixture.cursor_icon(), expected, "x {x}, dy {dy}");
        }
    }
    let pos = fixture.lanes_pos(200.0, 40.0);
    fixture.hover(pos);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Grab, "レーンの上");
}

#[test]
fn u3_dragging_an_edge_moves_only_that_edge_and_keeps_the_grab_offset() {
    for dy in [UPPER_ROW, LOWER_ROW] {
        let mut fixture = loop_fixture("sel-u3-drag");
        fixture.put_selection(2.0, 4.0);
        // (押す x, 離す x, 途中の帯, 前の値, 後の値)
        for (from, to, band, before, after) in [
            (203.0, 303.0, (300.0, 400.0), (2.0, 4.0), (3.0, 4.0)),
            (397.0, 497.0, (300.0, 500.0), (3.0, 4.0), (3.0, 5.0)),
        ] {
            let (from, to) = (fixture.ruler_at(from, dy), fixture.ruler_at(to, dy));
            fixture.hover(from);
            fixture.press_with(from, Modifiers::NONE);
            fixture.move_to(to);
            fixture.assert_selection_drawn(Some(band), &[band.0, band.1]);
            fixture.assert_selection(Some(before));
            fixture.release_with(to, Modifiers::NONE);
            fixture.harness.run();
            fixture.assert_selection(Some(after));
            fixture.assert_selection_drawn(Some(band), &[]);
        }
        assert_eq!(fixture.app().playhead(), Seconds(0.0));
    }
}

#[test]
fn u3_the_cursor_stays_while_an_edge_is_held_and_does_not_change_during_a_new_drag() {
    let mut fixture = loop_fixture("sel-u3-held");
    fixture.put_selection(3.0, 5.0);
    let p303 = fixture.ruler_pos(303.0);
    let lanes = fixture.lanes_pos(600.0, 40.0);
    fixture.hover(p303);
    fixture.press_with(p303, Modifiers::NONE);
    fixture.move_to(lanes);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::ResizeHorizontal);
    fixture.release_with(lanes, Modifiers::NONE);
    fixture.harness.run();
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Grab, "レーンの上");

    // 新しく選ぶドラッグは、端の上を通っても変えない
    fixture.put_selection(2.0, 4.0);
    let (p100, p400) = (fixture.ruler_pos(100.0), fixture.ruler_pos(400.0));
    fixture.hover(p100);
    fixture.press_with(p100, Modifiers::NONE);
    fixture.move_to(p400);
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::Default);
    fixture.release_with(p400, Modifiers::NONE);
}

#[test]
fn u3_an_edge_under_a_menu_is_not_grabbed() {
    let mut fixture = loop_fixture("sel-u3-menu");
    fixture.click_label("表示");
    // メニューに隠れた時間ルーラーの位置
    let hidden = (0..1000_u16).map(f32::from).find(|&x| {
        let pos = fixture.ruler_at(x, LOWER_ROW);
        !crate::panels::is_base_layer_at(&fixture.harness.ctx, pos)
    });
    assert!(hidden.is_some(), "メニューが時間ルーラーに重なる");
    let x = hidden.unwrap() + 10.0;
    let pos = fixture.ruler_at(x, LOWER_ROW);
    assert!(
        !crate::panels::is_base_layer_at(&fixture.harness.ctx, pos),
        "前提: メニューの下"
    );
    let start = f64::from(x) / 100.0;
    fixture.put_selection(start, start + 2.0);
    assert!(
        !crate::panels::is_base_layer_at(&fixture.harness.ctx, pos),
        "前提: メニューは開いたまま"
    );
    fixture.hover(pos);
    assert_ne!(fixture.cursor_icon(), egui::CursorIcon::ResizeHorizontal);
    let to = fixture.ruler_at(x + 100.0, LOWER_ROW);
    fixture.drag(pos, to);
    fixture.assert_selection(Some((start, start + 2.0)));
}

#[test]
fn u3_an_edge_outside_the_view_is_not_grabbed() {
    let mut fixture = loop_fixture("sel-u3-view");
    let pointer = fixture.ruler_pos(500.0);
    fixture.hover(pointer);
    fixture.scroll_seconds(1.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.0));
    // (範囲, 押す x, 離す x, カーソル, 離した後の範囲)
    for (range, from, to, cursor, after) in [
        (
            (0.98, 5.0),
            1.0,
            100.0,
            egui::CursorIcon::Default,
            (1.01, 2.0),
        ),
        (
            (1.0, 5.0),
            1.0,
            100.0,
            egui::CursorIcon::ResizeHorizontal,
            (1.99, 5.0),
        ),
        (
            (3.0, 11.02),
            999.0,
            900.0,
            egui::CursorIcon::Default,
            (10.0, 10.99),
        ),
        (
            (3.0, 11.0),
            999.0,
            900.0,
            egui::CursorIcon::ResizeHorizontal,
            (3.0, 10.01),
        ),
    ] {
        fixture.put_selection(range.0, range.1);
        let pos = fixture.ruler_pos(from);
        fixture.hover(pos);
        assert_eq!(fixture.cursor_icon(), cursor, "{range:?}");
        fixture.drag_ruler_x(from, to);
        fixture.assert_selection(Some(after));
    }
}

// ---- U4: ループ範囲の端の優先 ----

#[test]
fn u4_a_loop_edge_within_reach_wins_over_a_nearer_selection_edge() {
    for looping in [false, true] {
        let mut fixture = loop_fixture("sel-u4");
        fixture.set_looping(looping);
        fixture.put_selection(2.0, 4.0);
        // ループ範囲の始めは x = 206。 押す x = 201 から 5 px ちょうど
        fixture.put_loop_range(2.06, 6.0);
        fixture.press_and_move_ruler(201.0, 301.0);
        fixture.assert_selection_drawn(Some((200.0, 400.0)), &[]);
        fixture.release_ruler(301.0);
        fixture.assert_loop_range(3.06, 6.0);
        fixture.assert_selection(Some((2.0, 4.0)));

        // 始めは x = 206.1。 5 px の外なので、範囲選択の端
        fixture.put_loop_range(2.061, 6.0);
        fixture.drag_ruler_x(201.0, 301.0);
        // ループ再生がオンなら、動かした範囲選択がループ範囲になる (f181)
        if looping {
            fixture.assert_selection(None);
            fixture.assert_loop_range(3.0, 4.0);
        } else {
            fixture.assert_selection(Some((3.0, 4.0)));
            fixture.assert_loop_range(2.061, 6.0);
        }
    }
}

// ---- U5: 入れ替わり、長さ 0、曲の終わり ----

#[test]
fn u5_an_edge_swaps_past_the_other_edge_and_clears_at_zero_length() {
    let mut fixture = loop_fixture("sel-u5-swap");
    for (from, to, expected) in [
        (200.0, 500.0, Some((4.0, 5.0))),
        (200.0, 399.0, Some((3.99, 4.0))),
        (200.0, 401.0, Some((4.0, 4.01))),
        (200.0, 400.0, None),
        (400.0, 100.0, Some((1.0, 2.0))),
        // 端から 3 px ずれた所を押しても、反対の端と同じ位置に合わせれば消える
        (203.0, 403.0, None),
    ] {
        fixture.put_selection(2.0, 4.0);
        fixture.drag_ruler_x(from, to);
        fixture.assert_selection(expected);
    }
}

#[test]
fn u5_a_zoomed_edge_put_on_the_other_edge_clears() {
    let mut fixture = loop_fixture("sel-u5-zoom");
    fixture.put_selection(2.0, 4.0);
    fixture.press_and_move_ruler(203.0, 303.0);
    // ちょうど 2 倍。 3.03 秒が x = 303 に残り、4 秒は x = 497
    fixture.lines(-4.0, Modifiers::CTRL);
    assert!((fixture.app().viewport().pixels_per_second - 200.0).abs() < 1e-9);
    fixture.release_ruler(500.0);
    fixture.assert_selection(None);
}

#[test]
fn u5_an_edge_does_not_stop_at_the_end_of_the_song() {
    let mut fixture = one_second_fixture("sel-u5-song-end");
    for (to, expected) in [(100.0, 1.0), (101.0, 1.01), (300.0, 3.0)] {
        fixture.put_selection(0.5, 0.8);
        fixture.drag_ruler_x(80.0, to);
        fixture.assert_selection(Some((0.5, expected)));
    }
}

// ---- U6: 離したときだけ変わる ----

/// 番号付きの信号 (値は (フレーム番号 + 1) / 65536) を読み込み、範囲選択 (0.25, 0.75) を作る。
fn playing_fixture(label: &str, fake: &FakeOutput, looping: bool) -> Fixture {
    let mut fixture = Fixture::with_audio(label, fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.drag_ruler(25.0, 75.0);
    fixture.assert_selection(Some((0.25, 0.75)));
    fixture.session_mut().set_loop(looping);
    fixture.settle();
    fixture
}

/// 再生の出力が、途切れずに 1 フレームずつ進んでいる。
#[track_caller]
pub(super) fn assert_continuous(output: &[f32]) {
    for (index, pair) in output.windows(2).enumerate() {
        assert_eq!(pair[1] - pair[0], 1.0 / 65536.0, "{index} 番目の次");
    }
}

#[test]
fn u6_the_selection_changes_only_on_release_and_applies_from_the_next_playback() {
    for looping in [false, true] {
        // (押す x, 離す x, 離した後の範囲, 次の再生の最初の値)
        for (from, to, after, band, next) in [
            // 端のドラッグ。 次の再生はフレーム 24000 から
            (25.0, 50.0, (0.5, 0.75), (50.0, 75.0), 0.3662261962890625),
            // 新しく選ぶドラッグ。 次の再生はフレーム 4800 から
            (10.0, 60.0, (0.1, 0.6), (10.0, 60.0), 0.0732574462890625),
        ] {
            let fake = FakeOutput::new(vec![speakers()]);
            let mut fixture = playing_fixture("sel-u6", &fake, looping);
            fixture.press("再生");
            fixture.settle();
            let mut output = read_left(&fake, 512);
            fixture.press_and_move_ruler(from, to);
            fixture.assert_selection(Some((0.25, 0.75)));
            output.extend(read_left(&fake, 512));

            let pos = fixture.ruler_pos(to);
            fixture.release_with(pos, Modifiers::NONE);
            fixture.settle();
            // ループ再生がオンで離すと、ループ範囲になって範囲選択は残らない (f181)
            if looping {
                fixture.assert_loop_range(after.0, after.1);
                fixture.assert_selection(None);
                fixture.assert_selection_drawn(None, &[]);
            } else {
                fixture.assert_selection(Some(after));
                fixture.assert_selection_drawn(Some(band), &[]);
            }
            assert!(fixture.session().is_playing(), "looping {looping}");
            output.extend(read_left(&fake, 512));
            // フレーム 12000 から
            assert_eq!(output[0], 0.1831207275390625);
            assert_continuous(&output);

            fixture.press("停止");
            fixture.settle();
            fixture.press("再生");
            fixture.settle();
            // オンでは範囲選択がないので、停止で戻った位置 (フレーム 12000) から
            let next = if looping { 0.1831207275390625 } else { next };
            assert_eq!(read_left(&fake, 1)[0], next, "looping {looping}");
        }
    }
}

#[test]
fn u6_playback_started_during_an_edge_drag_follows_the_previous_selection() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = playing_fixture("sel-u6-start", &fake, false);
    fixture.press_and_move_ruler(25.0, 50.0);
    fixture.session_mut().play();
    fixture.settle();
    // フレーム 12000 から
    assert_eq!(read_left(&fake, 1)[0], 0.1831207275390625);
    let pos = fixture.ruler_pos(50.0);
    fixture.release_with(pos, Modifiers::NONE);
    fixture.settle();
    fixture.assert_selection(Some((0.5, 0.75)));
    assert!(fixture.session().is_playing());
}

// ---- U7: ドラッグの途中の拡大・スクロール ----

#[test]
fn u7_the_fixed_side_of_a_new_drag_keeps_its_time_while_the_view_changes() {
    // 1 秒スクロール
    let mut fixture = loop_fixture("sel-u7-scroll");
    fixture.press_and_move_ruler(200.0, 400.0);
    fixture.scroll_seconds(1.0);
    fixture.release_ruler(400.0);
    fixture.assert_selection(Some((2.0, 5.0)));

    // 3 秒スクロール: 動かない側は表示の左の外
    let mut fixture = loop_fixture("sel-u7-outside");
    fixture.press_and_move_ruler(200.0, 400.0);
    fixture.scroll_seconds(3.0);
    fixture.assert_selection_drawn(Some((0.0, 400.0)), &[400.0]);
    fixture.release_ruler(400.0);
    fixture.assert_selection(Some((2.0, 7.0)));

    // 4 px 動く前に 2 倍に拡大する
    let mut fixture = loop_fixture("sel-u7-before");
    fixture.press_and_move_ruler(200.0, 203.0);
    fixture.lines(-4.0, Modifiers::CTRL);
    fixture.release_ruler(403.0);
    fixture.assert_selection(Some((2.0, 3.03)));

    // 縮小 (50 px/秒、表示開始 0 秒)
    let mut fixture = loop_fixture("sel-u7-zoom-out");
    fixture.press_and_move_ruler(200.0, 400.0);
    fixture.lines(4.0, Modifiers::CTRL);
    fixture.release_ruler(400.0);
    fixture.assert_selection(Some((2.0, 8.0)));
}

#[test]
fn u7_the_other_edge_of_an_edge_drag_keeps_its_time_while_the_view_changes() {
    let mut fixture = loop_fixture("sel-u7-edge-scroll");
    fixture.put_selection(2.0, 6.0);
    fixture.press_and_move_ruler(200.0, 300.0);
    fixture.scroll_seconds(1.0);
    fixture.release_ruler(300.0);
    fixture.assert_selection(Some((4.0, 6.0)));

    // 3 秒スクロール: 動かない側 (始め) は表示の左の外
    let mut fixture = loop_fixture("sel-u7-edge-outside");
    fixture.put_selection(2.0, 4.0);
    fixture.press_and_move_ruler(400.0, 600.0);
    fixture.scroll_seconds(3.0);
    fixture.assert_selection_drawn(Some((0.0, 600.0)), &[600.0]);
    fixture.assert_selection(Some((2.0, 4.0)));
    fixture.release_ruler(600.0);
    fixture.assert_selection(Some((2.0, 9.0)));

    let mut fixture = loop_fixture("sel-u7-edge-zoom-out");
    fixture.put_selection(2.0, 6.0);
    fixture.press_and_move_ruler(200.0, 250.0);
    fixture.lines(4.0, Modifiers::CTRL);
    fixture.release_ruler(250.0);
    fixture.assert_selection(Some((5.0, 6.0)));

    // スクロールだけで反対の端を越える
    let mut fixture = loop_fixture("sel-u7-edge-swap");
    fixture.put_selection(2.0, 4.0);
    fixture.press_and_move_ruler(200.0, 350.0);
    fixture.scroll_seconds(1.0);
    fixture.assert_selection_drawn(Some((300.0, 350.0)), &[300.0, 350.0]);
    fixture.release_ruler(350.0);
    fixture.assert_selection(Some((4.0, 4.5)));
}

// ---- U8: 4 px 未満はクリック ----

#[test]
fn u8_a_small_movement_on_an_edge_is_a_click_and_four_pixels_drags() {
    let mut fixture = loop_fixture("sel-u8");
    fixture.put_selection(2.0, 4.0);
    fixture.press_and_move_ruler(200.0, 203.9);
    fixture.assert_selection_drawn(Some((200.0, 400.0)), &[]);
    fixture.release_ruler(203.9);
    assert_eq!(fixture.app().playhead(), Seconds(2.0));
    fixture.assert_selection(None);

    fixture.put_selection(2.0, 4.0);
    fixture.drag_ruler_x(200.0, 204.0);
    fixture.assert_selection(Some((2.04, 4.0)));
    assert_eq!(fixture.app().playhead(), Seconds(2.0));
}

// ---- U9: 取りやめ ----

/// U9 の場面。 (前の範囲選択, 押す x, 前の範囲選択の帯)。 範囲がある場合の 200 は端のドラッグ、600 は新しく選ぶドラッグ。
type CancelCase = (Option<(f64, f64)>, f32, Option<(f32, f32)>);
const CANCEL_CASES: [CancelCase; 3] = [
    (Some((2.0, 4.0)), 200.0, Some((200.0, 400.0))),
    (Some((2.0, 4.0)), 600.0, Some((200.0, 400.0))),
    (None, 600.0, None),
];

/// `case` の範囲を置き、押して 100 px 動かしたドラッグの途中の場面。
fn dragging_fixture(label: &str, case: CancelCase) -> Fixture {
    let (previous, x, _) = case;
    let mut fixture = loop_fixture(label);
    if let Some((start, end)) = previous {
        fixture.put_selection(start, end);
    }
    fixture.press_and_move_ruler(x, x + 100.0);
    assert_eq!(fixture.selection_lines().len(), 2, "ドラッグ中 {case:?}");
    fixture
}

#[test]
fn u9_losing_the_window_focus_keeps_the_previous_selection_and_the_next_drag_works() {
    for case in CANCEL_CASES {
        let (previous, x, band) = case;
        let mut fixture = dragging_fixture("sel-u9-focus", case);
        fixture.frame_with(vec![Event::WindowFocused(false)]);
        fixture.harness.run();
        fixture.assert_selection_drawn(band, &[]);
        fixture.assert_selection(previous);

        let pos = fixture.ruler_pos(x + 150.0);
        fixture.move_to(pos);
        fixture.release_ruler(x + 150.0);
        fixture.assert_selection_drawn(band, &[]);
        fixture.assert_selection(previous);

        fixture.drag_ruler_x(700.0, 900.0);
        fixture.assert_selection(Some((7.0, 9.0)));
    }
}

#[test]
fn u9_a_close_request_keeps_the_previous_selection() {
    for case in CANCEL_CASES {
        let (previous, x, band) = case;
        let mut fixture = dragging_fixture("sel-u9-close", case);
        fixture.request_close();
        assert!(fixture.has_label(CONFIRM), "閉じずに確認が出る");
        fixture.assert_selection_drawn(band, &[]);
        fixture.assert_selection(previous);

        let pos = fixture.ruler_pos(x + 150.0);
        fixture.move_to(pos);
        fixture.release_ruler(x + 150.0);
        fixture.assert_selection_drawn(band, &[]);
        fixture.assert_selection(previous);
    }
}

#[test]
fn u9_a_press_on_a_lane_without_a_release_keeps_the_previous_selection() {
    for case in CANCEL_CASES {
        let (previous, _, band) = case;
        let mut fixture = dragging_fixture("sel-u9-lane", case);
        let lane = fixture.lanes_pos(800.0, 40.0);
        fixture.press_with(lane, Modifiers::NONE);
        fixture.harness.run();
        fixture.assert_selection_drawn(band, &[]);
        fixture.assert_selection(previous);
    }
}

#[test]
fn u9_a_press_on_the_ruler_without_a_release_starts_over() {
    for case in CANCEL_CASES {
        let (previous, _, band) = case;
        let mut fixture = dragging_fixture("sel-u9-ruler", case);
        let again = fixture.ruler_pos(800.0);
        fixture.press_with(again, Modifiers::NONE);
        fixture.harness.run();
        fixture.assert_selection_drawn(band, &[]);
        fixture.assert_selection(previous);

        let to = fixture.ruler_pos(900.0);
        fixture.move_to(to);
        fixture.release_ruler(900.0);
        fixture.assert_selection(Some((8.0, 9.0)));
    }
}

// ---- U10: パネルの境界 ----

#[test]
fn u10_an_edge_on_the_track_list_border_is_not_grabbed_and_one_pixel_inside_is() {
    let mut fixture = loop_fixture("sel-u10-list");
    fixture.put_selection(0.0, 2.0);
    let (p0, p100) = (fixture.ruler_pos(0.0), fixture.ruler_pos(100.0));
    fixture.hover(p0);
    assert!(
        crate::panels::handle_contains(fixture.app().layout().resize_handle, p0),
        "前提: 境界の上"
    );
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::ResizeHorizontal);
    let width = fixture.app().track_list_width();
    // 移動と解放を同じフレームで届ける (フレームを分けると、境界が先に動いて時間ルーラーの上の x が 0 に戻る)
    fixture.press_with(p0, Modifiers::NONE);
    fixture.release_with(p100, Modifiers::NONE);
    fixture.harness.run();
    assert_eq!(fixture.app().track_list_width(), width + 100.0);
    assert_ne!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(2.0)))
    );

    fixture.put_selection(0.0, 2.0);
    fixture.drag_ruler_x(1.0, 101.0);
    fixture.assert_selection(Some((1.0, 2.0)));
}

#[test]
fn u10_an_edge_on_the_side_pane_border_is_not_grabbed_and_one_pixel_inside_is() {
    let mut fixture = loop_fixture("sel-u10-side");
    fixture.put_selection(8.0, 10.0);
    let (p1000, p900) = (fixture.ruler_pos(1000.0), fixture.ruler_pos(900.0));
    fixture.hover(p1000);
    assert!(
        crate::panels::handle_contains(fixture.app().layout().side_pane_handle, p1000),
        "前提: 境界の上"
    );
    assert_eq!(fixture.cursor_icon(), egui::CursorIcon::ResizeHorizontal);
    let width = fixture.app().side_pane_width();
    fixture.press_with(p1000, Modifiers::NONE);
    fixture.release_with(p900, Modifiers::NONE);
    fixture.harness.run();
    assert!(fixture.app().side_pane_width() > width, "境界が動いた");
    assert_ne!(
        fixture.app().selection(),
        Some((Seconds(8.0), Seconds(9.0)))
    );

    let mut fixture = loop_fixture("sel-u10-side-inside");
    fixture.put_selection(8.0, 10.0);
    fixture.drag_ruler_x(999.0, 899.0);
    fixture.assert_selection(Some((8.0, 9.0)));
}

// ---- U11: 元に戻す、途中で消える・替わる ----

#[test]
fn u11_an_edge_put_back_where_it_was_keeps_the_range_exactly() {
    let mut fixture = loop_fixture("sel-u11-back");
    let pointer = fixture.ruler_pos(500.0);
    fixture.hover(pointer);
    fixture.lines(-1.0, Modifiers::CTRL);
    fixture.drag_ruler_x(200.0, 500.0);
    let made = fixture.app().selection();
    assert!(made.is_some());
    let (start, end) = made.unwrap();
    let view = fixture.app().viewport();
    for time in [start, end] {
        // 線から 2 px の所で押し、100 px 動かして戻す
        let x = view.time_to_x(time) as f32 + 2.0;
        fixture.press_and_move_ruler(x, x + 100.0);
        let back = fixture.ruler_pos(x);
        fixture.move_to(back);
        fixture.release_ruler(x);
        assert_eq!(fixture.app().selection(), made, "x {x}");
    }
}

#[test]
fn u11_an_edge_drag_does_not_bring_back_a_cleared_or_replaced_selection() {
    let mut fixture = loop_fixture("sel-u11-gone");
    fixture.put_selection(2.0, 4.0);
    fixture.press_and_move_ruler(200.0, 300.0);
    fixture
        .harness
        .state_mut()
        .run_toolbar_command(ToolbarCommand::ToStart);
    fixture.harness.run();
    fixture.assert_selection_drawn(None, &[]);
    fixture.release_ruler(300.0);
    fixture.assert_selection(None);

    fixture.put_selection(2.0, 4.0);
    fixture.press_and_move_ruler(200.0, 300.0);
    fixture.put_selection(6.0, 8.0);
    fixture.assert_selection_drawn(Some((600.0, 800.0)), &[]);
    fixture.release_ruler(300.0);
    fixture.assert_selection(Some((6.0, 8.0)));
}

#[test]
fn u11_a_drag_does_not_create_a_selection_after_a_new_project() {
    // 端のドラッグと、新しく選ぶドラッグ
    for from in [200.0, 600.0] {
        let mut fixture = loop_fixture("sel-u11-new");
        fixture.put_selection(2.0, 4.0);
        fixture.press_and_move_ruler(from, from + 100.0);
        // ポインターのイベントを送らずにメニューを操作する (離したことにしない)
        for label in ["ファイル", "新規プロジェクト", "保存しない"] {
            fixture.harness.get_by_label(label).click_accesskit();
            fixture.harness.run();
        }
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 0, "差し替わった");
        fixture.assert_selection(None);
        fixture.assert_selection_drawn(None, &[]);
        fixture.release_ruler(from + 100.0);
        fixture.assert_selection(None);
        fixture.assert_selection_drawn(None, &[]);
    }
}

// ---- U12: 重なりの順 ----

#[test]
fn u12_the_selection_lines_are_above_the_bands_and_under_the_ruler_texts_and_the_playhead() {
    let mut fixture = loop_fixture("sel-u12");
    fixture.set_tempo_120();
    fixture.put_loop_range(1.0, 3.0);
    fixture.press_and_move_ruler(200.0, 400.0);

    let shapes = fixture.shapes();
    let ruler = must(fixture.app().layout().ruler, "ruler");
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
    let pink = |shape: &Shape| {
        let color = |alpha| Color32::from_rgba_unmultiplied(0xFF, 0x6F, 0xB5, alpha);
        match shape {
            Shape::Rect(rect) => rect.fill == color(20),
            Shape::LineSegment { stroke, .. } => stroke.color == color(90),
            _ => false,
        }
    };
    let loop_range = indices(&pink, "ループの帯と線");
    let band = indices(
        &|shape| matches!(shape, Shape::Rect(rect) if rect.fill == selection_color(40)),
        "範囲選択の帯",
    );
    let lines = indices(
        &|shape| matches!(shape, Shape::LineSegment { stroke, .. } if stroke.color == selection_color(230)),
        "範囲選択の縦線",
    );
    let ticks = indices(
        &|shape| {
            matches!(shape, Shape::LineSegment { points, stroke }
                if stroke.color == TICK_COLOR && ruler.contains(points[0]))
        },
        "目盛り",
    );
    // 時刻を置く位置は時間ルーラーの上端の 1 px 上なので、上へ 1 px 広げた矩形で集める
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

    assert!(loop_range.1 < band.0, "{loop_range:?} {band:?}");
    assert!(band.1 < lines.0, "{band:?} {lines:?}");
    assert!(lines.1 < ticks.0, "{lines:?} {ticks:?}");
    assert!(lines.1 < times.0, "{lines:?} {times:?}");
    assert!(lines.1 < numbers.0, "{lines:?} {numbers:?}");
    assert!(ticks.1 < playhead.0, "{ticks:?} {playhead:?}");
    assert!(times.1 < playhead.0, "{times:?} {playhead:?}");
    assert!(numbers.1 < playhead.0, "{numbers:?} {playhead:?}");
}

// ---- 実装計画の Review Focus ----

#[test]
fn a_press_a_move_and_a_release_in_one_frame_use_the_release_position() {
    let mut fixture = loop_fixture("sel-focus-frame");
    fixture.put_selection(2.0, 4.0);
    // 端のドラッグと、新しく選ぶドラッグ
    for (from, to, expected) in [(200.0, 300.0, (3.0, 4.0)), (500.0, 700.0, (5.0, 7.0))] {
        let (from, to) = (fixture.ruler_pos(from), fixture.ruler_pos(to));
        fixture.frame_with(vec![
            pointer_moved(from),
            primary_button(from, true),
            pointer_moved(to),
            primary_button(to, false),
        ]);
        fixture.harness.run();
        fixture.assert_selection(Some(expected));
    }
}

#[test]
fn a_fractional_pointer_put_back_on_the_other_side_clears() {
    let mut fixture = loop_fixture("sel-focus-fraction");
    fixture.put_selection(2.0, 4.0);
    fixture.drag_ruler_x(200.8, 400.8);
    fixture.assert_selection(None);

    let (from, via) = (fixture.ruler_pos(500.8), fixture.ruler_pos(600.0));
    fixture.drag_through(&[from, via, from]);
    fixture.assert_selection(None);
}

#[test]
fn an_edge_drag_follows_the_pointer_outside_the_ruler() {
    let mut fixture = loop_fixture("sel-focus-outside");
    fixture.put_selection(2.0, 4.0);
    let (p400, lanes, outside) = (
        fixture.ruler_pos(400.0),
        fixture.lanes_pos(600.0, 100.0),
        fixture.ruler_pos(1200.0),
    );
    fixture.hover(p400);
    fixture.press_with(p400, Modifiers::NONE);
    fixture.move_to(lanes);
    fixture.assert_selection_drawn(Some((200.0, 600.0)), &[200.0, 600.0]);
    fixture.move_to(outside);
    fixture.assert_selection_drawn(Some((200.0, 1000.0)), &[200.0, 1000.0]);
    fixture.release_with(outside, Modifiers::NONE);
    fixture.harness.run();
    fixture.assert_selection(Some((2.0, 10.0)));
}
