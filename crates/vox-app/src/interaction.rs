//! クリックとドラッグの分類、時間ルーラー・レーンの操作の結果、パネル幅の制限。
//!
//! egui の型を持たない純粋なロジック。 x は表示幅の左端を 0 とする px。

use vox_core::{FrameOffset, Seconds, TrackTimebase};

use crate::viewport::Viewport;

/// クリックとドラッグを分ける水平距離 (px)。 一度でもこの距離以上になったらドラッグ。
pub const DRAG_THRESHOLD_PX: f64 = 4.0;
/// トラック一覧の幅の下限 (px)。
pub const MIN_PANEL_WIDTH: f32 = 120.0;
/// トラック一覧の幅の上限 (px)。
pub const MAX_PANEL_WIDTH: f32 = 480.0;
/// トラック一覧の幅の既定値 (px)。
pub const DEFAULT_PANEL_WIDTH: f32 = 200.0;

/// 離した時点の操作の種類。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    /// クリック。 押した位置の x。
    Click(f64),
    /// ドラッグ。 押した位置の x と、離した位置の x。
    Drag { from: f64, to: f64 },
}

/// 押してから離すまでの水平距離を見て、クリックとドラッグを分ける。
/// 押した位置からの水平距離が一度でも 4 px 以上になった時点でドラッグとし、離すまでドラッグのまま。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DragTracker {
    press_x: Option<f64>,
    dragging: bool,
}

impl DragTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 押した。
    pub fn press(&mut self, x: f64) {
        self.press_x = Some(x);
        self.dragging = false;
    }

    /// 押したまま動いた。
    pub fn move_to(&mut self, x: f64) {
        if let Some(press_x) = self.press_x
            && (x - press_x).abs() >= DRAG_THRESHOLD_PX
        {
            self.dragging = true;
        }
    }

    /// ドラッグになったか (離すまで変わらない)。
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// 押した位置の x。
    pub fn press_x(&self) -> Option<f64> {
        self.press_x
    }

    /// 離した。 離した位置も判定に含める。 押していなければ `None` (押していない操作の離しは何も起こさない)。
    pub fn release(&mut self, x: f64) -> Option<Gesture> {
        self.move_to(x);
        let gesture = match self.press_x {
            Some(from) if self.dragging => Some(Gesture::Drag { from, to: x }),
            Some(from) => Some(Gesture::Click(from)),
            None => None,
        };
        self.press_x = None;
        self.dragging = false;
        gesture
    }
}

/// 範囲選択 (時間ルーラーのドラッグで作る)。 始点 ≦ 終点。 UI 状態でドキュメントには入れない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeSelection {
    pub start_sec: Seconds,
    pub end_sec: Seconds,
}

/// 操作を受けた場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// 時間ルーラー。
    Ruler,
    /// レーン、およびレーンのない領域。
    LaneArea,
}

/// 操作の結果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineEdit {
    /// 何もしない。
    None,
    /// 再生位置を動かし、範囲選択を消す。
    Seek { time_sec: Seconds },
    /// 範囲選択を作る (再生位置は変えない)。
    Select(TimeSelection),
    /// 範囲選択だけを消す (再生位置は変えない)。
    ClearSelection,
}

/// 離したときの操作を、時間ルーラーまたはレーンの規則で結果にする。
pub fn resolve_gesture(surface: Surface, gesture: Gesture, vp: &Viewport) -> TimelineEdit {
    // x を 0 以上、表示幅以下に切り詰めてから時刻にする。 時刻は 0 未満にしない。
    let time_at = |x: f64| vp.x_to_time(x.clamp(0.0, vp.width_px)).max(Seconds(0.0));
    match (surface, gesture) {
        (_, Gesture::Click(x)) => TimelineEdit::Seek {
            time_sec: time_at(x),
        },
        (Surface::LaneArea, Gesture::Drag { .. }) => TimelineEdit::None,
        (Surface::Ruler, Gesture::Drag { from, to }) => {
            let (a, b) = (time_at(from), time_at(to));
            if a == b {
                TimelineEdit::ClearSelection
            } else {
                TimelineEdit::Select(TimeSelection {
                    start_sec: a.min(b),
                    end_sec: a.max(b),
                })
            }
        }
    }
}

/// レーンのドラッグの移動量 `delta_px` (右へが正) を、開始位置補正に足すサンプル数にする。
/// delta_px ÷ 拡大率 × サンプルレート の四捨五入 (0.5 は 0 から遠い方。 負の値も同じ)。
/// 先に掛けてから割る (1 ÷ 6400 のように 2 進数で表せない中間値を作らず、7.5 ちょうどになる値を保つ)。
/// 64 bit 整数の範囲を超える値は端にする。
pub fn offset_delta_samples(
    delta_px: f64,
    pixels_per_second: f64,
    sample_rate: u32,
) -> FrameOffset {
    FrameOffset(
        TrackTimebase::new(sample_rate, FrameOffset(0))
            .frames_per(delta_px, pixels_per_second)
            .round() as i64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Viewport {
        Viewport {
            start_sec: Seconds(0.0),
            pixels_per_second: 100.0,
            width_px: 1000.0,
        }
    }

    fn selection(start_sec: f64, end_sec: f64) -> TimelineEdit {
        TimelineEdit::Select(TimeSelection {
            start_sec: Seconds(start_sec),
            end_sec: Seconds(end_sec),
        })
    }

    fn click_or_drag(press: f64, moves: &[f64], release: f64) -> Gesture {
        let mut tracker = DragTracker::new();
        tracker.press(press);
        for x in moves {
            tracker.move_to(*x);
        }
        tracker.release(release).expect("押してから離した")
    }

    #[test]
    fn v9_three_pixels_is_click() {
        let gesture = click_or_drag(100.0, &[103.0], 103.0);
        assert_eq!(gesture, Gesture::Click(100.0));
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            TimelineEdit::Seek {
                time_sec: Seconds(1.0),
            }
        );
    }

    #[test]
    fn v9_three_pixels_to_the_left_is_click() {
        assert_eq!(click_or_drag(100.0, &[97.0], 97.0), Gesture::Click(100.0));
    }

    #[test]
    fn v10_four_pixels_is_drag() {
        let gesture = click_or_drag(100.0, &[104.0], 104.0);
        assert_eq!(
            gesture,
            Gesture::Drag {
                from: 100.0,
                to: 104.0
            }
        );
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            selection(1.0, 1.04)
        );
    }

    #[test]
    fn v10_release_alone_counts_as_a_position() {
        let mut tracker = DragTracker::new();
        tracker.press(100.0);
        assert_eq!(
            tracker.release(104.0),
            Some(Gesture::Drag {
                from: 100.0,
                to: 104.0
            })
        );
    }

    #[test]
    fn release_without_a_press_is_none() {
        let mut tracker = DragTracker::new();
        assert_eq!(tracker.release(104.0), None);
        // 押して離した後の、もう 1 回の離しも None
        tracker.press(100.0);
        tracker.release(100.0);
        assert_eq!(tracker.release(100.0), None);
    }

    #[test]
    fn v10_four_pixels_to_the_left_is_drag() {
        assert_eq!(
            click_or_drag(100.0, &[96.0], 96.0),
            Gesture::Drag {
                from: 100.0,
                to: 96.0
            }
        );
    }

    #[test]
    fn v11_drag_to_the_left_orders_the_selection() {
        let gesture = click_or_drag(300.0, &[100.0], 100.0);
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            selection(1.0, 3.0)
        );
    }

    #[test]
    fn v13_a_drag_stays_a_drag_after_returning() {
        let gesture = click_or_drag(100.0, &[104.0, 102.0], 102.0);
        assert_eq!(
            gesture,
            Gesture::Drag {
                from: 100.0,
                to: 102.0
            }
        );
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            selection(1.0, 1.02)
        );
    }

    #[test]
    fn v13_b_zero_length_drag_clears_selection_only() {
        let gesture = click_or_drag(100.0, &[104.0, 100.0], 100.0);
        assert_eq!(
            gesture,
            Gesture::Drag {
                from: 100.0,
                to: 100.0
            }
        );
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            TimelineEdit::ClearSelection
        );
    }

    #[test]
    fn dragging_flag_is_latched_until_release() {
        let mut tracker = DragTracker::new();
        tracker.press(100.0);
        assert!(!tracker.is_dragging());
        tracker.move_to(103.0);
        assert!(!tracker.is_dragging());
        tracker.move_to(104.0);
        assert!(tracker.is_dragging());
        tracker.move_to(100.0);
        assert!(tracker.is_dragging());
        tracker.release(100.0);
        assert!(!tracker.is_dragging());
        assert_eq!(tracker.press_x(), None);
    }

    #[test]
    fn tracker_is_reusable_after_release() {
        let mut tracker = DragTracker::new();
        tracker.press(0.0);
        tracker.release(50.0);
        tracker.press(10.0);
        assert_eq!(tracker.press_x(), Some(10.0));
        assert_eq!(tracker.release(11.0), Some(Gesture::Click(10.0)));
    }

    #[test]
    fn v21_a_right_overshoot_clamps_to_width() {
        let gesture = Gesture::Drag {
            from: 900.0,
            to: 1200.0,
        };
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            selection(9.0, 10.0)
        );
    }

    #[test]
    fn v21_b_left_overshoot_clamps_to_zero() {
        let gesture = Gesture::Drag {
            from: 50.0,
            to: -100.0,
        };
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            selection(0.0, 0.5)
        );
    }

    #[test]
    fn v21_c_clamped_zero_length_clears_selection() {
        let gesture = Gesture::Drag {
            from: 0.0,
            to: -50.0,
        };
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            TimelineEdit::ClearSelection
        );
    }

    #[test]
    fn v21_right_edge_boundary_is_inside() {
        let gesture = Gesture::Drag {
            from: 900.0,
            to: 1000.0,
        };
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &viewport()),
            selection(9.0, 10.0)
        );
    }

    #[test]
    fn selection_uses_viewport_start() {
        let vp = Viewport {
            start_sec: Seconds(2.0),
            ..viewport()
        };
        let gesture = Gesture::Drag {
            from: 100.0,
            to: 300.0,
        };
        assert_eq!(
            resolve_gesture(Surface::Ruler, gesture, &vp),
            selection(3.0, 5.0)
        );
    }

    #[test]
    fn v12_lane_click_seeks_and_clears_selection() {
        assert_eq!(
            resolve_gesture(Surface::LaneArea, Gesture::Click(500.0), &viewport()),
            TimelineEdit::Seek {
                time_sec: Seconds(5.0),
            }
        );
    }

    #[test]
    fn v22_ruler_click_seeks() {
        assert_eq!(
            resolve_gesture(Surface::Ruler, Gesture::Click(500.0), &viewport()),
            TimelineEdit::Seek {
                time_sec: Seconds(5.0),
            }
        );
    }

    #[test]
    fn v20_lane_drag_does_nothing() {
        let gesture = Gesture::Drag {
            from: 100.0,
            to: 300.0,
        };
        assert_eq!(
            resolve_gesture(Surface::LaneArea, gesture, &viewport()),
            TimelineEdit::None
        );
    }

    #[test]
    fn v23_c_click_in_empty_lane_area_seeks() {
        assert_eq!(
            resolve_gesture(Surface::LaneArea, Gesture::Click(300.0), &viewport()),
            TimelineEdit::Seek {
                time_sec: Seconds(3.0),
            }
        );
    }

    #[test]
    fn o5_offset_delta_rounds_half_away_from_zero_on_both_sides_of_the_half() {
        // 4 px ÷ 25600 × 48000 = 7.5 は 0 から遠い方 (8 と -8)。 7.4999... は 7、7.5000... は 8
        assert_eq!(offset_delta_samples(4.0, 25600.0, 48000), FrameOffset(8));
        assert_eq!(offset_delta_samples(-4.0, 25600.0, 48000), FrameOffset(-8));
        assert_eq!(offset_delta_samples(3.999, 25600.0, 48000), FrameOffset(7));
        assert_eq!(
            offset_delta_samples(-3.999, 25600.0, 48000),
            FrameOffset(-7)
        );
        assert_eq!(offset_delta_samples(4.001, 25600.0, 48000), FrameOffset(8));
    }

    #[test]
    fn o5_offset_delta_for_whole_numbers_of_samples() {
        assert_eq!(offset_delta_samples(50.0, 100.0, 44100), FrameOffset(22050));
        assert_eq!(offset_delta_samples(4.0, 100.0, 44100), FrameOffset(1764));
        assert_eq!(
            offset_delta_samples(300.0, 100.0, 44100),
            FrameOffset(132300)
        );
        assert_eq!(
            offset_delta_samples(-50.0, 100.0, 44100),
            FrameOffset(-22050)
        );
        assert_eq!(offset_delta_samples(0.0, 100.0, 44100), FrameOffset(0));
    }

    #[test]
    fn o5_offset_delta_does_not_overflow_for_huge_movements() {
        assert_eq!(
            offset_delta_samples(1e30, 0.5, 384000),
            FrameOffset(i64::MAX)
        );
        assert_eq!(
            offset_delta_samples(-1e30, 0.5, 384000),
            FrameOffset(i64::MIN)
        );
    }

    /// 幅の下限と上限が効くことを、境界のドラッグで確かめる。
    fn dragged_width(delta: f32) -> f32 {
        use crate::panels::{Edge, ResizableWidth};
        use eframe::egui::{Pos2, Rect, vec2};
        let mut width = ResizableWidth::new(
            Edge::Right,
            DEFAULT_PANEL_WIDTH,
            MIN_PANEL_WIDTH,
            MAX_PANEL_WIDTH,
        );
        let handle = Rect::from_min_size(Pos2::new(195.0, 0.0), vec2(10.0, 100.0));
        width.press(Some(handle), Pos2::new(200.0, 10.0));
        width.move_to(Pos2::new(200.0 + delta, 10.0));
        width.width()
    }

    #[test]
    fn u5_panel_width_limits() {
        let cases = [
            (100.0, 300.0),
            (280.0, 480.0),
            (281.0, 480.0),
            (400.0, 480.0),
            (-80.0, 120.0),
            (-81.0, 120.0),
            (-200.0, 120.0),
        ];
        for (delta, expected) in cases {
            assert_eq!(dragged_width(delta), expected, "delta {delta}");
        }
    }

    #[test]
    fn u5_default_width_is_inside_limits() {
        assert_eq!(DEFAULT_PANEL_WIDTH, 200.0);
        assert_eq!(dragged_width(0.0), 200.0);
    }
}
