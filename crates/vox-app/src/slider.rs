//! 横向きのスライダー。 音量・パン・「揺れ」「ふらつき」のスライダー (`draw_slider`) と、補正率・タイミングの強さの
//! スライダー (`percent_slider`) を、同じ溝とつまみで描く。
//!
//! どちらも、押す・動かす・離すは呼び出し側が扱う (`percent_slider` の分は `app/percent_press.rs`。 位置から値を
//! 求めるのは `percent_at`)。 `percent_slider` が受けるのは、読み上げの値の指定と増減だけである。 溝は部品の
//! 矩形の幅いっぱいで、値が動くのはつまみの中心の範囲 (部品の両端から `KNOB_RADIUS` 内側) である。
//!
//! どちらも、キーボードのフォーカスがある間は内側に枠を付け、矢印キーでフォーカスを隣へ移さない
//! (`show_focus`)。 フォーカスの受け渡しと ← / → はアプリの入力処理 (`app/slider_focus.rs`) が扱う。

use eframe::egui::accesskit::{Action, ActionData};
use eframe::egui::emath::{self, smart_aim::best_in_range_f64};
use eframe::egui::epaint::{CircleShape, Shadow};
use eframe::egui::{
    Color32, Context, CornerRadius, EventFilter, Id, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use crate::theme;

/// スライダーの高さ (px)。
pub(crate) const SLIDER_HEIGHT: f32 = 24.0;
/// 溝の高さと、両端を丸くする角 (px)。
const RAIL_HEIGHT: f32 = 4.0;
const RAIL_CORNER_RADIUS: u8 = 2;
/// つまみの半径 (px)。
pub(crate) const KNOB_RADIUS: f32 = 8.0;
/// つまみの輪の色 (黒の不透明度 10%)。
const KNOB_RING: Color32 = Color32::from_black_alpha(26);
/// つまみの下の影。
const KNOB_SHADOW: Shadow = Shadow {
    offset: [0, 2],
    blur: 5,
    spread: 0,
    color: Color32::from_black_alpha(90),
};
/// フォーカスのあるスライダーの内側の枠と、その角 (両端が丸い形)。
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
    /// 有効か (無効のスライダーは押せず、フォーカスを持てない)。
    pub enabled: bool,
}

impl SliderLayout {
    /// 当たり判定を `visible` に切ったもの。 全部が隠れていれば、`rect` は正の面積を持たない。
    pub(crate) fn clipped(self, visible: Rect) -> Self {
        Self {
            rect: self.rect.intersect(visible),
            ..self
        }
    }

    /// 当たり判定が正の面積を持てばこの値、持たなければ (`clipped` で全部が切れた) `None`。
    pub(crate) fn visible(self) -> Option<Self> {
        self.rect.is_positive().then_some(self)
    }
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
    // 値はアプリの入力処理が変える。 読み上げのためだけにスライダーの情報を付ける
    response.widget_info(|| WidgetInfo::slider(true, value, accessible_label));
    show_focus(ui, &response, rect);
    let layout = SliderLayout {
        rect,
        x0,
        x1,
        id: response.id,
        enabled: response.enabled(),
    };
    (response, layout)
}

/// この描画で、フォーカスを保つスライダー `id` を指定する (`None` は指定なし)。 部品を描く前に呼ぶ。
///
/// egui は、押した部品の外で離すと、短い移動ならクリックとみなして、部品を置く時点でその部品のフォーカスを外す。
/// 指定したスライダーは、置いた直後に取り戻す (枠を 1 描画も消さない)。
pub(crate) fn keep_focus(ctx: &Context, id: Option<Id>) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(kept_focus_key(), (pass, id)));
}

/// `keep_focus` の指定を置く場所。
fn kept_focus_key() -> Id {
    Id::unique("slider_kept_focus")
}

/// フォーカスのあるスライダー `response` に、矢印キーでフォーカスを隣へ移さない設定をして、部品の矩形 `rect` の内側に
/// 枠を描く。 部品を置いた直後に呼ぶ。
fn show_focus(ui: &Ui, response: &Response, rect: Rect) {
    let pass = ui.ctx().cumulative_pass_nr();
    let kept = ui.data(|data| data.get_temp::<(u64, Option<Id>)>(kept_focus_key()))
        == Some((pass, Some(response.id)));
    if kept && response.enabled() && ui.memory(|memory| memory.focused().is_none()) {
        response.request_focus();
    }
    if !response.has_focus() {
        return;
    }
    // 矢印キーでフォーカスを移さないように、横と縦の両方を守る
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
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(FOCUS_CORNER_RADIUS),
        FOCUS_FRAME,
        StrokeKind::Inside,
    );
}

/// 0〜100 % の整数を選ぶスライダーを、幅 `width` で描く。 `name` は読み上げの名前。 フォーカスがある間は内側に白い枠を
/// 付ける (左右の矢印キーは、アプリの入力処理が 1 ずつ動かす)。
///
/// ポインターの押し・動き・離しは、アプリの入力処理が扱う (`app/percent_press.rs`)。 ここで当てる値の変化は、読み上げの
/// 指定と増減だけである。
pub(crate) fn percent_slider(ui: &mut Ui, width: f32, percent: &mut u8, name: &str) -> Response {
    // ドラッグを持つのは、スライダーの中 (縁の近くを含む) の押しが、5 px 以内にある隣の部品のクリックにならないように
    // するため。 縁の外では、egui が最も近い部品を選ぶので、`細かさ` に近い所は `細かさ` が押せる
    let (rect, response) = ui.allocate_exact_size(vec2(width, SLIDER_HEIGHT), Sense::drag());
    apply_accesskit_requests(ui, response.id, percent);
    paint_slider(ui.painter(), rect, f64::from(*percent) / 100.0, false);
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(*percent), name));
    declare_accesskit_percent(ui, response.id, *percent);
    show_focus(ui, &response, rect);
    response
}

/// 読み上げから届いた、値の指定と増減を `percent` に当てる。 指定は最後のものを使い (数でないものは捨てる)、指定が
/// なければ、今の値に増減の回数を足し引きする。
fn apply_accesskit_requests(ui: &Ui, id: Id, percent: &mut u8) {
    let value = ui.input(|input| {
        let set = input
            .accesskit_action_requests(id, Action::SetValue)
            .filter_map(|request| match request.data {
                Some(ActionData::NumericValue(value)) if !value.is_nan() => Some(value),
                _ => None,
            })
            .last();
        set.unwrap_or_else(|| {
            let count = |action| input.num_accesskit_action_requests(id, action) as f64;
            f64::from(*percent) + count(Action::Increment) - count(Action::Decrement)
        })
    });
    *percent = value.clamp(0.0, 100.0).round() as u8;
}

/// スライダー `id` の、値の範囲と刻みと、受け付ける操作を読み上げに伝える。
fn declare_accesskit_percent(ui: &Ui, id: Id, percent: u8) {
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(100.0);
        node.set_numeric_value_step(1.0);
        node.add_action(Action::SetValue);
        if percent < 100 {
            node.add_action(Action::Increment);
        }
        if percent > 0 {
            node.add_action(Action::Decrement);
        }
    });
}

/// `percent_slider` の応答 `response` の、部品の位置。
pub(crate) fn percent_layout(response: &Response) -> SliderLayout {
    let (x0, x1) = knob_range(response.rect);
    SliderLayout {
        rect: response.rect,
        x0,
        x1,
        id: response.id,
        enabled: response.enabled(),
    }
}

/// `percent_slider` のポインターの位置 `x` に当たる 0〜100 の整数。 `x0`・`x1` はつまみの中心が動く範囲の両端、
/// `aim_radius` は物理画素 1 つの大きさ (egui の `aim_radius`)。
///
/// 50% に吸い付く (`snaps`)。 吸い付かないときは、`x` の前後 `aim_radius` に当たる値の中から切りのよい値を選び、整数に
/// 丸める (`egui::Slider` と同じ値)。
pub(crate) fn percent_at(x: f32, x0: f32, x1: f32, aim_radius: f32, alt: bool) -> u8 {
    if snaps(x, x0, x1, f64::from((x0 + x1) / 2.0), alt) {
        return 50;
    }
    let value_at = |x: f32| f64::from(emath::remap_clamp(x, x0..=x1, 0.0..=1.0)) * 100.0;
    let best = best_in_range_f64(value_at(x - aim_radius), value_at(x + aim_radius));
    best.clamp(0.0, 100.0).round() as u8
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

/// つまみの中心が `x0`〜`x1` を動くスライダーの、割合 `ratio` (0.0〜1.0) のつまみの中心の x。
pub(crate) fn knob_x(x0: f32, x1: f32, ratio: f64) -> f32 {
    x0 + (x1 - x0) * ratio as f32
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
    let knob = pos2(knob_x(x0, x1, ratio), y);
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
    use eframe::egui::accesskit::{Action, ActionData, ActionRequest, Role, TreeId};
    use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Rect, pos2, vec2};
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
                &format!("無効 (percent_slider: {percent})"),
            );
        }
    }

    // ---- フォーカスの枠 (R9) ----

    #[test]
    fn r9_a_focused_slider_has_a_white_frame() {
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
                    &format!("percent_slider: {percent}、枠 {frame}"),
                );
            };
            assert_size(&harness);
            look(&harness, false);
            focus(&mut harness);
            look(&harness, true);
        }
    }

    // ---- 位置と値の対応 (f215) ----

    /// 出来事を届けて、1 回描画する。
    fn frame(harness: &mut Harness<'_, State>, events: Vec<Event>) {
        harness.input_mut().events.extend(events);
        harness.step();
    }

    /// 変える前の部品が使っていた `egui::Slider` の画面の状態。
    struct Original {
        value: u8,
        rect: Rect,
    }

    /// 幅 `width` の `egui::Slider` (変える前の `percent_slider` と同じ指定) の画面。
    fn original_screen(pixels_per_point: f32, width: f32) -> Harness<'static, Original> {
        let builder = Harness::builder().with_pixels_per_point(pixels_per_point);
        let mut harness = builder.build_ui_state(
            move |ui, state: &mut Original| {
                egui::Frame::NONE.inner_margin(20).show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 24.0;
                    ui.spacing_mut().slider_width = width;
                    let slider = egui::Slider::new(&mut state.value, 0..=100)
                        .step_by(1.0)
                        .show_value(false)
                        .handle_shape(egui::style::HandleShape::Rect {
                            aspect_ratio: 8.0 / 9.6,
                        });
                    state.rect = ui.add(slider).accessible_name("Original").rect;
                    ui.allocate_space(vec2(300.0, 100.0));
                });
            },
            Original {
                value: 0,
                rect: Rect::NOTHING,
            },
        );
        theme::apply(&harness.ctx);
        harness.run();
        harness
    }

    #[test]
    fn percent_at_matches_the_egui_slider_over_the_whole_rail() {
        for pixels_per_point in [1.0, 1.5, 2.0] {
            for width in [32.0, 200.0] {
                let what = format!("表示倍率 {pixels_per_point}、幅 {width}");
                let mut harness = original_screen(pixels_per_point, width);
                let rect = harness.state().rect;
                assert_eq!(rect.size(), vec2(width, 24.0), "{what}: 部品の大きさ");
                let (x0, x1) = knob_range(rect);
                let aim_radius = harness.ctx.input(|input| input.aim_radius());
                let start = rect.center();
                harness.input_mut().events.extend([
                    Event::PointerMoved(start),
                    Event::PointerButton {
                        pos: start,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ]);
                harness.step();
                // 押したまま、部品の左端の 2 px 外から右端の 2 px 外まで、1 物理画素ずつ動かす
                let count = ((width + 4.0) * pixels_per_point) as u16;
                let mut compared = 0;
                for index in 0..=count {
                    let x = rect.left() - 2.0 + f32::from(index) / pixels_per_point;
                    harness
                        .input_mut()
                        .events
                        .push(Event::PointerMoved(pos2(x, start.y)));
                    harness.step();
                    assert_eq!(
                        percent_at(x, x0, x1, aim_radius, true),
                        harness.state().value,
                        "{what}: x = {x}"
                    );
                    compared += 1;
                }
                assert!(compared > 30, "{what}: 比べた位置の数 {compared}");
            }
        }
    }

    /// 幅 200 px の部品の左端を 0 とした、値が動く範囲 (8〜192 px) と、表示倍率 4.0 の 1 物理画素。
    const RAIL: (f32, f32, f32) = (8.0, 192.0, 0.25);

    #[test]
    fn percent_at_maps_the_knob_range_to_0_to_100() {
        let (x0, x1, aim_radius) = RAIL;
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
            // 50% の位置は吸い付きだけでも通るので、吸い付きを外して割り当てを確かめる
            assert_eq!(percent_at(x, x0, x1, aim_radius, true), expected, "x = {x}");
        }
    }

    #[test]
    fn percent_at_snaps_to_50_within_4_px() {
        let (x0, x1, aim_radius) = RAIL;
        for (x, alt, expected) in [
            (95.75, false, 48),
            (96.0, false, 50),
            (104.0, false, 50),
            (104.25, false, 52),
            (96.0, true, 48),
            (104.0, true, 52),
            (100.0, true, 50),
        ] {
            assert_eq!(
                percent_at(x, x0, x1, aim_radius, alt),
                expected,
                "x = {x}、Alt = {alt}"
            );
        }
    }

    // ---- 読み上げと、キーでの押下 (f215) ----

    /// 読み上げの操作 `action` を、部品に 1 つ届ける出来事。
    fn request(harness: &Harness<'_, State>, action: Action, data: Option<ActionData>) -> Event {
        Event::AccessKitActionRequest(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: harness.state().id.accesskit_id(),
            data,
        })
    }

    fn set_value(harness: &Harness<'_, State>, value: f64) -> Event {
        request(
            harness,
            Action::SetValue,
            Some(ActionData::NumericValue(value)),
        )
    }

    /// 値 `percent` の `percent_slider` の画面。
    fn percent_screen_with(percent: u8) -> Harness<'static, State> {
        screen(
            true,
            State {
                percent,
                ..State::default()
            },
        )
    }

    fn focused(harness: &Harness<'_, State>) -> Option<egui::Id> {
        harness.ctx.memory(|memory| memory.focused())
    }

    #[test]
    fn the_percent_slider_tells_the_screen_reader_its_range_and_actions() {
        for (percent, increments, decrements) in
            [(0, true, false), (50, true, true), (100, false, true)]
        {
            let harness = percent_screen_with(percent);
            let node = harness.get_by_role_and_label(Role::Slider, "Rate");
            let node = node.accesskit_node();
            assert_eq!(node.numeric_value(), Some(f64::from(percent)));
            assert_eq!(node.min_numeric_value(), Some(0.0), "{percent}");
            assert_eq!(node.max_numeric_value(), Some(100.0), "{percent}");
            assert_eq!(node.numeric_value_step(), Some(1.0), "{percent}");
            assert!(!node.is_disabled(), "{percent}");
            let data = node.data();
            assert!(data.supports_action(Action::SetValue), "{percent}");
            assert_eq!(
                data.supports_action(Action::Increment),
                increments,
                "{percent}"
            );
            assert_eq!(
                data.supports_action(Action::Decrement),
                decrements,
                "{percent}"
            );
        }
        let harness = screen(
            true,
            State {
                disabled: true,
                ..State::default()
            },
        );
        let node = harness.get_by_role_and_label(Role::Slider, "Rate");
        assert!(node.accesskit_node().is_disabled(), "無効");
    }

    #[test]
    fn the_screen_reader_sets_the_value_without_a_frame() {
        let mut harness = percent_screen_with(33);
        for (asked, expected) in [(49.0, 49), (51.0, 51), (49.6, 50), (-5.0, 0), (120.0, 100)] {
            let event = set_value(&harness, asked);
            frame(&mut harness, vec![event]);
            assert_eq!(harness.state().percent, expected, "{asked} の指定");
            assert_eq!(focused(&harness), None, "{asked} の指定");
        }
        for (start, actions, expected) in [
            (50, vec![Action::Increment], 51),
            (50, vec![Action::Decrement], 49),
            (50, vec![Action::Increment, Action::Increment], 52),
            (100, vec![Action::Increment], 100),
            (0, vec![Action::Decrement], 0),
        ] {
            harness.state_mut().percent = start;
            harness.run();
            let events = actions
                .iter()
                .map(|&action| request(&harness, action, None))
                .collect();
            frame(&mut harness, events);
            assert_eq!(harness.state().percent, expected, "{start} で {actions:?}");
            assert_eq!(focused(&harness), None, "{start} で {actions:?}");
        }
        // 数でない値の指定は使わない
        harness.state_mut().percent = 40;
        let event = set_value(&harness, f64::NAN);
        frame(&mut harness, vec![event]);
        assert_eq!(harness.state().percent, 40, "数でない値の指定");
        // 同じ描画の増減と値の指定は、増減の後に値の指定を当てる
        let events = vec![
            set_value(&harness, 70.0),
            request(&harness, Action::Increment, None),
        ];
        frame(&mut harness, events);
        assert_eq!(harness.state().percent, 70, "値の指定と増やす");
    }

    #[test]
    fn the_value_the_knob_and_the_screen_reader_agree_after_a_set_value() {
        let mut harness = percent_screen_with(33);
        let event = set_value(&harness, 80.0);
        frame(&mut harness, vec![event]);
        assert_eq!(harness.state().percent, 80, "値");
        let node = harness.get_by_role_and_label(Role::Slider, "Rate");
        assert_eq!(
            node.accesskit_node().numeric_value(),
            Some(80.0),
            "読み上げの値"
        );
        assert_slider_look(
            &painted_shapes(&harness),
            harness.state().rect,
            0.8,
            SLIDER_ENABLED,
            false,
            false,
            "値の指定の描画",
        );
    }

    #[test]
    fn space_enter_and_the_screen_reader_click_leave_the_value() {
        let mut harness = percent_screen_with(33);
        focus(&mut harness);
        let id = harness.state().id;
        for key in [Key::Space, Key::Enter] {
            harness.key_press(key);
            harness.run();
            assert_eq!(harness.state().percent, 33, "{key:?}");
            assert_eq!(focused(&harness), Some(id), "{key:?}");
        }
        let event = request(&harness, Action::Click, None);
        frame(&mut harness, vec![event]);
        harness.run();
        assert_eq!(harness.state().percent, 33, "読み上げの「押す」");
        assert_eq!(focused(&harness), Some(id), "読み上げの「押す」");
    }
}
