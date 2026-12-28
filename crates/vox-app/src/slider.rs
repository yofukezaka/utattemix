//! 横向きのスライダー。 音量・パン・「揺れ」「ふらつき」の自前のスライダー (`draw_slider`) と、補正率・タイミングの強さの
//! スライダー (`percent_slider`) を、同じ溝とつまみで描く。
//!
//! 自前のスライダーの押す・動かす・離すは呼び出し側が扱う。 `percent_slider` は `egui::Slider` を透明にして置き、
//! ドラッグ、キーボード、読み上げを egui に任せて、見た目だけを上から描く。 溝は部品の矩形の幅いっぱいで、値が動く
//! のはつまみの中心の範囲 (部品の両端から `KNOB_RADIUS` 内側) である。

use eframe::egui::epaint::{CircleShape, Shadow};
use eframe::egui::style::HandleShape;
use eframe::egui::{
    Color32, CornerRadius, EventFilter, Id, Painter, Pos2, Rect, Response, Sense, Slider, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use crate::theme;

/// スライダーの高さ (px)。
pub(crate) const SLIDER_HEIGHT: f32 = 24.0;
/// 溝の高さと、両端を丸くする角 (px)。
const RAIL_HEIGHT: f32 = 4.0;
const RAIL_CORNER_RADIUS: u8 = 2;
/// つまみの半径 (px)。
const KNOB_RADIUS: f32 = 8.0;
/// つまみの輪の色 (黒の不透明度 10%)。
const KNOB_RING: Color32 = Color32::from_black_alpha(26);
/// つまみの下の影。
const KNOB_SHADOW: Shadow = Shadow {
    offset: [0, 2],
    blur: 5,
    spread: 0,
    color: Color32::from_black_alpha(90),
};
/// `egui::Slider` がつまみの半径とする値 (px。 部品の高さから決まる)。
const EGUI_HANDLE_RADIUS: f32 = SLIDER_HEIGHT / 2.5;
/// フォーカスのある `percent_slider` の外周の枠と、その角 (両端が丸い形)。
const FOCUS_FRAME: Stroke = Stroke {
    width: 1.0,
    color: Color32::WHITE,
};
const FOCUS_CORNER_RADIUS: u8 = 12;
/// 基準の値に吸い付く距離 (px)。 時間軸の拍の線への吸い付き (`beat_snap.rs`、8 px) とは別の量。
const SNAP_DISTANCE_PX: f64 = 4.0;
/// `f32` の座標の丸めの誤差として許す距離 (px)。 4096 px 未満の `f32` の刻み (約 0.00024 px) より大きく、
/// ポインターの刻み (物理画素、0.2 px 以上) より小さい。
const ROUNDING_PX: f64 = 1e-3;

/// 直近の描画で置いたスライダーの位置。 入力の当たり判定と、テストが読む値に使う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderLayout {
    /// 押す位置の当たり判定の領域。
    pub rect: Rect,
    /// 値が最小になる x (値が動く範囲の左端)。
    pub x0: f32,
    /// 値が最大になる x (値が動く範囲の右端)。
    pub x1: f32,
    /// スライダーのウィジェットの識別子 (押したときにフォーカスを渡す先)。
    pub id: Id,
}

/// 横向きのスライダーを描く。 左端が最小、右端が最大。 部品の応答 (ホバーの文を付ける呼び出し側が使う) と、
/// 描いた位置を返す。
/// 値の割り当ては呼び出し側が決める (音量・パンは x に対して線形。 「音符」の欄のスライダーは、100% の位置だけ物理画素に合わせる。
/// どちらも基準の値に吸い付く。 `snaps`)。 クリックとドラッグは `InspectorState` が、押したイベントから扱う
/// (「音符」の欄のスライダーは `scale_slider::NoteScaleTool`)。
pub(crate) fn draw_slider(
    ui: &mut Ui,
    width: f32,
    ratio: f64,
    value: f64,
    accessible_label: &str,
    with_center_mark: bool,
) -> (Response, SliderLayout) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, SLIDER_HEIGHT), Sense::click_and_drag());
    let (x0, x1) = knob_range(rect);
    paint_slider(ui.painter(), rect, ratio, with_center_mark);
    // キー操作では値を変えない。 読み上げのためだけにスライダーの情報を付ける
    response.widget_info(|| WidgetInfo::slider(true, value, accessible_label));
    if response.has_focus() {
        // 矢印キーでフォーカスを隣の欄へ移さない (スライダーは、キー操作では値を変えない)
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..EventFilter::default()
                },
            );
        });
    }
    let layout = SliderLayout {
        rect,
        x0,
        x1,
        id: response.id,
    };
    (response, layout)
}

/// 0〜100 % の整数を選ぶスライダーを、幅 `width` で描く。 `name` は読み上げの名前。 左右の矢印キーで 1 ずつ動き、
/// フォーカスがある間は外周に白い枠を付ける。
pub(crate) fn percent_slider(ui: &mut Ui, width: f32, percent: &mut u8, name: &str) -> Response {
    // 透明にした `egui::Slider` を置く。 つまみの形は、値が動く範囲を `knob_range` にそろえるために指定する
    let response = theme::with_row_height(ui, SLIDER_HEIGHT, |ui| {
        ui.set_opacity(0.0);
        ui.spacing_mut().slider_width = width;
        let handle_shape = HandleShape::Rect {
            aspect_ratio: KNOB_RADIUS / EGUI_HANDLE_RADIUS,
        };
        ui.add(
            Slider::new(percent, 0..=100)
                .step_by(1.0)
                .show_value(false)
                .handle_shape(handle_shape),
        )
    })
    .accessible_name(name);
    paint_slider(
        ui.painter(),
        response.rect,
        f64::from(*percent) / 100.0,
        false,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            CornerRadius::same(FOCUS_CORNER_RADIUS),
            FOCUS_FRAME,
            StrokeKind::Inside,
        );
    }
    response
}

/// ポインターの x が、吸い付く位置 `target` (x) に吸い付くか。 すべてのスライダーの吸い付きの判定は、ここだけに置く。
///
/// `target` から左右 `SNAP_DISTANCE_PX` 以内 (ちょうどを含む) なら真。 ただし、つまみの中心が動く範囲の両端 `x0`・`x1`
/// とその外側は、端の値を選べるように偽 (範囲が空でも偽)。 Alt を押している (`alt`) 間も偽。
pub(crate) fn snaps(x: f32, x0: f32, x1: f32, target: f64, alt: bool) -> bool {
    let (x, x0, x1) = (f64::from(x), f64::from(x0), f64::from(x1));
    !alt && x > x0 + ROUNDING_PX
        && x < x1 - ROUNDING_PX
        && (x - target).abs() <= SNAP_DISTANCE_PX + ROUNDING_PX
}

/// 部品の矩形 `rect` の中で、つまみの中心が動く範囲の左端と右端の x。
fn knob_range(rect: Rect) -> (f32, f32) {
    (rect.left() + KNOB_RADIUS, rect.right() - KNOB_RADIUS)
}

/// 溝と、割合 `ratio` (0.0〜1.0) の位置のつまみを描く。 溝は左端からつまみの中心までを強調の色で塗る。
/// つまみの影は `rect` の外に出るので、`painter` は `rect` で切らない。
fn paint_slider(painter: &Painter, rect: Rect, ratio: f64, with_center_mark: bool) {
    let (x0, x1) = knob_range(rect);
    let y = rect.center().y;
    let knob = pos2(x0 + (x1 - x0) * ratio as f32, y);
    let rail = Rect::from_min_max(
        pos2(rect.left(), y - RAIL_HEIGHT / 2.0),
        pos2(rect.right(), y + RAIL_HEIGHT / 2.0),
    );
    let corner = CornerRadius::same(RAIL_CORNER_RADIUS);
    painter.rect_filled(rail, corner, theme::CONTROL_PRESSED);
    painter.rect_filled(rail.with_max_x(knob.x), corner, theme::ACCENT);
    if with_center_mark {
        let center = (x0 + x1) / 2.0;
        painter.line_segment(
            [Pos2::new(center, y - 6.0), Pos2::new(center, y + 6.0)],
            Stroke::new(1.0, theme::CONTROL_PRESSED),
        );
    }
    let knob_rect = Rect::from_center_size(knob, Vec2::splat(2.0 * KNOB_RADIUS));
    painter.add(KNOB_SHADOW.as_shape(knob_rect, KNOB_RADIUS));
    painter.add(CircleShape {
        center: knob,
        radius: KNOB_RADIUS,
        fill: Color32::WHITE,
        stroke: Stroke::new(1.0, KNOB_RING),
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;
    use eframe::egui::{self, Key, Pos2, Rect, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;
    use crate::test_shapes::{SLIDER_DISABLED, SLIDER_ENABLED, assert_slider_look, painted_shapes};
    use crate::theme;

    /// 幅 200 px のスライダー 1 つの画面の状態。
    struct State {
        /// `percent_slider` の値。
        percent: u8,
        /// `draw_slider` の割合。
        ratio: f64,
        center_mark: bool,
        disabled: bool,
        /// 描いたスライダーの位置と識別子。
        rect: Rect,
        id: egui::Id,
    }

    impl Default for State {
        fn default() -> Self {
            Self {
                percent: 0,
                ratio: 0.0,
                center_mark: false,
                disabled: false,
                rect: Rect::NOTHING,
                id: egui::Id::NULL,
            }
        }
    }

    /// 周りに余白を置いた、`draw_slider` (`percent` が偽) か `percent_slider` の画面。
    fn screen(percent: bool, state: State) -> Harness<'static, State> {
        screen_at(1.0, percent, state)
    }

    /// `screen` の表示倍率を `pixels_per_point` にしたもの。
    fn screen_at(pixels_per_point: f32, percent: bool, state: State) -> Harness<'static, State> {
        let builder = Harness::builder().with_pixels_per_point(pixels_per_point);
        let mut harness = builder.build_ui_state(
            move |ui, state: &mut State| {
                egui::Frame::NONE.inner_margin(20).show(ui, |ui| {
                    if state.disabled {
                        ui.disable();
                    }
                    if percent {
                        let response = percent_slider(ui, 200.0, &mut state.percent, "Rate");
                        (state.rect, state.id) = (response.rect, response.id);
                    } else {
                        let (_, layout) = draw_slider(
                            ui,
                            200.0,
                            state.ratio,
                            state.ratio,
                            "Gain",
                            state.center_mark,
                        );
                        (state.rect, state.id) = (layout.rect, layout.id);
                    }
                    ui.allocate_space(vec2(300.0, 100.0));
                });
            },
            state,
        );
        theme::apply(&harness.ctx);
        harness.run();
        harness
    }

    fn focus(harness: &mut Harness<'_, State>) {
        let id = harness.state().id;
        harness.ctx.memory_mut(|memory| memory.request_focus(id));
        harness.run();
        assert!(harness.ctx.memory(|memory| memory.has_focus(id)));
    }

    #[track_caller]
    fn assert_size(harness: &Harness<'_, State>) {
        assert_eq!(
            harness.state().rect.size(),
            vec2(200.0, 24.0),
            "部品の大きさ"
        );
    }

    // ---- 吸い付き (f207) ----

    #[test]
    fn snaps_within_4_px_of_the_target_on_both_sides() {
        for (x, expected) in [
            (145.9, false),
            (146.0, true),
            (150.0, true),
            (154.0, true),
            (154.1, false),
        ] {
            assert_eq!(snaps(x, 100.0, 200.0, 150.0, false), expected, "x = {x}");
            assert!(!snaps(x, 100.0, 200.0, 150.0, true), "Alt、x = {x}");
        }
    }

    #[test]
    fn snaps_absorbs_only_the_rounding_of_f32_positions() {
        // 4004.1 は f32 で 4004.10009765… になり、4000.1 からの差が 4 px をわずかに超える
        assert!(snaps(4004.1, 3900.0, 4100.0, 4000.1, false));
        assert!(!snaps(4004.11, 3900.0, 4100.0, 4000.1, false));
    }

    #[test]
    fn the_ends_win_over_the_snap() {
        // 吸い付く位置 (130) と右端 (133) の間が 3 px
        for (x, expected) in [(132.9, true), (133.0, false), (134.0, false)] {
            assert_eq!(snaps(x, 100.0, 133.0, 130.0, false), expected, "x = {x}");
        }
        for (x, expected) in [(99.0, false), (100.0, false), (100.1, true)] {
            assert_eq!(snaps(x, 100.0, 133.0, 103.0, false), expected, "x = {x}");
        }
        assert!(!snaps(100.0, 100.0, 100.0, 100.0, false), "範囲が空");
    }

    // ---- 見た目 (R5) ----

    #[test]
    fn r5_the_drawn_slider_has_a_rail_and_a_white_knob() {
        for center_mark in [false, true] {
            for ratio in [0.0, 0.25, 0.5, 1.0] {
                let harness = screen(
                    false,
                    State {
                        ratio,
                        center_mark,
                        ..State::default()
                    },
                );
                assert_size(&harness);
                assert_slider_look(
                    &painted_shapes(&harness),
                    harness.state().rect,
                    ratio as f32,
                    SLIDER_ENABLED,
                    center_mark,
                    false,
                    &format!("割合 {ratio}、中央の印 {center_mark}"),
                );
            }
        }
    }

    #[test]
    fn r5_the_percent_slider_has_the_same_look() {
        for percent in [0, 25, 50, 100] {
            let harness = screen(
                true,
                State {
                    percent,
                    ..State::default()
                },
            );
            assert_size(&harness);
            assert_slider_look(
                &painted_shapes(&harness),
                harness.state().rect,
                f32::from(percent) / 100.0,
                SLIDER_ENABLED,
                false,
                false,
                &format!("{percent}%"),
            );
        }
    }

    #[test]
    fn disabled_sliders_are_faded() {
        for percent in [false, true] {
            let harness = screen(
                percent,
                State {
                    percent: 50,
                    ratio: 0.5,
                    disabled: true,
                    ..State::default()
                },
            );
            assert_size(&harness);
            assert_slider_look(
                &painted_shapes(&harness),
                harness.state().rect,
                0.5,
                SLIDER_DISABLED,
                false,
                false,
                &format!("無効 (egui のスライダー: {percent})"),
            );
        }
    }

    // ---- フォーカスの枠 (R9) ----

    #[test]
    fn r9_only_the_focused_percent_slider_has_a_white_frame() {
        for percent in [true, false] {
            let mut harness = screen(
                percent,
                State {
                    percent: 50,
                    ratio: 0.5,
                    ..State::default()
                },
            );
            let look = |harness: &Harness<'_, State>, frame: bool| {
                assert_slider_look(
                    &painted_shapes(harness),
                    harness.state().rect,
                    0.5,
                    SLIDER_ENABLED,
                    false,
                    frame,
                    &format!("egui のスライダー: {percent}、枠 {frame}"),
                );
            };
            assert_size(&harness);
            look(&harness, false);
            focus(&mut harness);
            // 自前のスライダーは、キーボードで操作できないので、枠を付けない
            look(&harness, percent);
        }
    }

    // ---- 補正率とタイミングの強さの操作 (R6) ----

    /// 部品の左端から `x` px、縦の中央。
    fn at(harness: &Harness<'_, State>, x: f32) -> Pos2 {
        let rect = harness.state().rect;
        pos2(rect.left() + x, rect.center().y)
    }

    fn click(harness: &mut Harness<'_, State>, pos: Pos2) {
        harness.hover_at(pos);
        harness.drag_at(pos);
        harness.drop_at(pos);
        harness.run();
    }

    #[test]
    fn r6_the_percent_slider_maps_the_knob_range_to_0_to_100() {
        // egui は物理画素 1 つ分の幅の中で、切りのよい値を選ぶ。 表示倍率を上げて、その幅を 1% より十分小さくする
        let mut harness = screen_at(
            4.0,
            true,
            State {
                percent: 33,
                ..State::default()
            },
        );
        assert_size(&harness);
        // つまみの中心は、部品の左端から 8 px 〜 右端の 8 px 手前を動く (幅 200 px なら 8〜192 px)
        for (x, expected) in [
            (1.0, 0),
            (8.0, 0),
            (26.4, 10),
            (54.0, 25),
            (100.0, 50),
            (146.0, 75),
            (173.6, 90),
            (192.0, 100),
            (199.0, 100),
        ] {
            let pos = at(&harness, x);
            click(&mut harness, pos);
            assert_eq!(harness.state().percent, expected, "x = {x}");
        }
    }

    #[test]
    fn r6_dragging_past_the_ends_stops_at_0_and_100() {
        let mut harness = screen(
            true,
            State {
                percent: 33,
                ..State::default()
            },
        );
        assert_size(&harness);
        for (x, expected) in [(-15.0, 0), (260.0, 100)] {
            let from = at(&harness, 100.0);
            let to = at(&harness, x);
            harness.hover_at(from);
            harness.drag_at(from);
            harness.run();
            harness.hover_at(to);
            harness.run();
            harness.drop_at(to);
            harness.run();
            assert_eq!(harness.state().percent, expected, "x = {x}");
        }
    }

    #[test]
    fn r6_the_arrow_keys_move_the_percent_slider_by_one() {
        let mut harness = screen(
            true,
            State {
                percent: 50,
                ..State::default()
            },
        );
        assert_size(&harness);
        for (start, key, expected) in [
            (50, Key::ArrowRight, 51),
            (50, Key::ArrowLeft, 49),
            (0, Key::ArrowLeft, 0),
            (0, Key::ArrowRight, 1),
            (100, Key::ArrowRight, 100),
            (100, Key::ArrowLeft, 99),
        ] {
            harness.state_mut().percent = start;
            focus(&mut harness);
            harness.key_press(key);
            harness.run();
            assert_eq!(harness.state().percent, expected, "{start} で {key:?}");
            let node = harness.get_by_role_and_label(Role::Slider, "Rate");
            assert_eq!(
                node.accesskit_node().numeric_value(),
                Some(f64::from(expected)),
                "{start} で {key:?}: 読み上げの値"
            );
        }
    }
}
