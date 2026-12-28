//! 横向きのスライダー。 音量・パン・「揺れ」「ふらつき」の自前のスライダー (`draw_slider`) と、補正率・タイミングの強さの
//! スライダー (`percent_slider`) を、同じ溝とつまみで描く。
//!
//! 自前のスライダーの押す・動かす・離すは呼び出し側が扱う。 `percent_slider` は `egui::Slider` を透明にして置き、
//! ドラッグと読み上げを egui に任せて、ポインターの吸い付きを当ててから、見た目を上から描く。 溝は部品の
//! 矩形の幅いっぱいで、値が動くのはつまみの中心の範囲 (部品の両端から `KNOB_RADIUS` 内側) である。
//!
//! どちらも、キーボードのフォーカスがある間は内側に枠を付け、矢印キーでフォーカスを隣へ移さない
//! (`show_focus`)。 フォーカスの受け渡しと ← / → はアプリの入力処理 (`app/slider_focus.rs`) が扱う。

use eframe::egui::epaint::{CircleShape, Shadow};
use eframe::egui::style::HandleShape;
use eframe::egui::{
    Color32, Context, CornerRadius, Event, EventFilter, Id, Painter, PointerButton, Pos2, Rect,
    Response, Sense, Slider, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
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
/// `egui::Slider` がつまみの半径とする値 (px。 部品の高さから決まる)。
const EGUI_HANDLE_RADIUS: f32 = SLIDER_HEIGHT / 2.5;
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
    // egui のスライダーは横の矢印だけを守るので、縦も守る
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
/// 付ける (左右の矢印キーは、アプリの入力処理が 1 ずつ動かす)。 ポインターでは 50% に吸い付く (`snaps`)。
pub(crate) fn percent_slider(ui: &mut Ui, width: f32, percent: &mut u8, name: &str) -> Response {
    // egui は、直接当たる部品のない位置を、`interact_radius` までの近くの部品の上とみなす。 スライダーのすぐ外の
    // 押しで値が動かないように、縁の外を受け止める部品を、スライダーより後ろ (先) に置く。 大きさはスライダーを
    // 置いた後に決まるので、順番だけを先に取る
    let margin_id = ui.next_auto_id().with("percent_slider_margin");
    ui.interact(Rect::NOTHING, margin_id, Sense::hover());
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
    // クリックとドラッグを受け止める。 Tab の移り先にはしない
    ui.interact(
        response.rect.expand(ui.style().interaction.interact_radius),
        margin_id,
        Sense::CLICK | Sense::DRAG,
    );
    snap_to_half(ui, &response, percent);
    paint_slider(
        ui.painter(),
        response.rect,
        f64::from(*percent) / 100.0,
        false,
    );
    show_focus(ui, &response, response.rect);
    response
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

/// `percent_slider` をポインターで押している描画で、ポインターが 50% の位置に吸い付くなら、値と読み上げの値を 50 にする。
/// 見た目を描く前に呼ぶ (同じ描画の中で、値、つまみ、読み上げの値がそろう)。
///
/// `egui::Slider` は、ポインターと読み上げの指定を同じ値に入れる (← / → はアプリの入力処理が抜き取り、値を変える)。
/// 読み上げの指定だけの描画では `interact_pointer_pos` が `None` なので、吸い付かない。 離した描画でも `Some` になり、
/// egui がその位置の値を入れるので、離した描画にも当てる (当てないと、離したときに吸い付く前の値へ戻る)。
fn snap_to_half(ui: &Ui, response: &Response, percent: &mut u8) {
    let Some(pos) = response.interact_pointer_pos() else {
        return;
    };
    // 離した描画では、離した時点の Alt で決める (同じ描画の中で、その後に Alt が変わっても使わない)
    let alt = ui.input(|input| {
        input
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                Event::PointerButton {
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers,
                    ..
                } => Some(modifiers.alt),
                _ => None,
            })
            .unwrap_or(input.modifiers.alt)
    });
    let (x0, x1) = knob_range(response.rect);
    if snaps(pos.x, x0, x1, f64::from((x0 + x1) / 2.0), alt) {
        *percent = 50;
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_numeric_value(50.0));
    }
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
    use eframe::egui::accesskit::Role;
    use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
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
                    &format!("egui のスライダー: {percent}、枠 {frame}"),
                );
            };
            assert_size(&harness);
            look(&harness, false);
            focus(&mut harness);
            look(&harness, true);
        }
    }

    // ---- 補正率とタイミングの強さの操作 (R6) ----

    /// 部品の左端から `x` px、縦の中央。
    fn at(harness: &Harness<'_, State>, x: f32) -> Pos2 {
        let rect = harness.state().rect;
        pos2(rect.left() + x, rect.center().y)
    }

    /// 修飾キー `modifiers` の付いた左ボタンの出来事。
    fn button(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        }
    }

    /// `events` を 1 回の描画に入れる。
    fn frame(harness: &mut Harness<'_, State>, events: Vec<Event>) {
        harness.input_mut().events.extend(events);
        harness.step();
    }

    /// 修飾キーを `modifiers` にする (ポインターは動かさない)。
    fn hold(harness: &mut Harness<'_, State>, modifiers: Modifiers) {
        frame(harness, vec![Event::ModifiersChanged(modifiers)]);
    }

    fn press(harness: &mut Harness<'_, State>, pos: Pos2, modifiers: Modifiers) {
        frame(
            harness,
            vec![Event::PointerMoved(pos), button(pos, true, modifiers)],
        );
    }

    fn release(harness: &mut Harness<'_, State>, pos: Pos2, modifiers: Modifiers) {
        frame(harness, vec![button(pos, false, modifiers)]);
    }

    /// 修飾キー `modifiers` を押したまま `pos` をクリックする。
    fn click(harness: &mut Harness<'_, State>, pos: Pos2, modifiers: Modifiers) {
        hold(harness, modifiers);
        press(harness, pos, modifiers);
        release(harness, pos, modifiers);
        hold(harness, Modifiers::NONE);
        harness.run();
    }

    /// 幅 200 px、値 33 の `percent_slider` の画面。 表示倍率を上げて、egui が切りのよい値を選ぶ幅を 1% より十分小さくする。
    fn percent_screen() -> Harness<'static, State> {
        screen_at(
            4.0,
            true,
            State {
                percent: 33,
                ..State::default()
            },
        )
    }

    /// 値を 33 に戻してから、部品の左端から `x` px をクリックした値と、20 px で押して `x` px まで動かして
    /// 離したときの (動かしている間の値, 離した後の値) を返す。
    fn click_and_drag(
        harness: &mut Harness<'_, State>,
        x: f32,
        modifiers: Modifiers,
    ) -> (u8, u8, u8) {
        harness.state_mut().percent = 33;
        let pos = at(harness, x);
        click(harness, pos, modifiers);
        let clicked = harness.state().percent;

        harness.state_mut().percent = 33;
        let from = at(harness, 20.0);
        hold(harness, modifiers);
        press(harness, from, modifiers);
        frame(harness, vec![Event::PointerMoved(pos)]);
        let dragging = harness.state().percent;
        release(harness, pos, modifiers);
        hold(harness, Modifiers::NONE);
        harness.run();
        (clicked, dragging, harness.state().percent)
    }

    // ---- 補正率とタイミングの強さの吸い付き (f207) ----

    #[test]
    fn s1_the_percent_slider_snaps_to_50_within_4_px() {
        let mut harness = percent_screen();
        assert_size(&harness);
        // 50% は部品の左端から 100 px
        for (x, expected) in [(95.75, 48), (96.0, 50), (104.0, 50), (104.25, 52)] {
            assert_eq!(
                click_and_drag(&mut harness, x, Modifiers::NONE),
                (expected, expected, expected),
                "x = {x}: (クリック, ドラッグ中, 離した後)"
            );
        }
    }

    #[test]
    fn s1_holding_the_percent_slider_snaps_again_after_leaving_the_range() {
        let mut harness = percent_screen();
        let inside = at(&harness, 104.0);
        let outside = at(&harness, 104.25);
        press(&mut harness, inside, Modifiers::NONE);
        assert_eq!(harness.state().percent, 50, "範囲の中で押した");
        frame(&mut harness, vec![Event::PointerMoved(outside)]);
        assert_eq!(harness.state().percent, 52, "範囲の外へ動かした");
        frame(&mut harness, vec![Event::PointerMoved(inside)]);
        assert_eq!(harness.state().percent, 50, "範囲の中へ戻した");
        release(&mut harness, inside, Modifiers::NONE);
        harness.run();
        assert_eq!(harness.state().percent, 50, "離した後");
    }

    #[test]
    fn s4_alt_turns_the_percent_snap_off() {
        let mut harness = percent_screen();
        for (x, expected) in [(96.0, 48), (104.0, 52), (100.0, 50)] {
            assert_eq!(
                click_and_drag(&mut harness, x, Modifiers::ALT),
                (expected, expected, expected),
                "x = {x}: (クリック, ドラッグ中, 離した後)"
            );
        }
    }

    #[test]
    fn s5_alt_while_holding_the_percent_slider_changes_the_value_at_once() {
        let mut harness = percent_screen();
        let pos = at(&harness, 104.0);
        press(&mut harness, pos, Modifiers::NONE);
        assert_eq!(harness.state().percent, 50, "押した");
        hold(&mut harness, Modifiers::ALT);
        assert_eq!(harness.state().percent, 52, "Alt を押した");
        hold(&mut harness, Modifiers::NONE);
        assert_eq!(harness.state().percent, 50, "Alt を離した");
        release(&mut harness, pos, Modifiers::NONE);
        harness.run();
        hold(&mut harness, Modifiers::ALT);
        assert_eq!(harness.state().percent, 50, "ボタンを離した後の Alt");
        hold(&mut harness, Modifiers::NONE);

        // Alt を押したまま離す
        press(&mut harness, pos, Modifiers::NONE);
        hold(&mut harness, Modifiers::ALT);
        release(&mut harness, pos, Modifiers::ALT);
        assert_eq!(harness.state().percent, 52, "Alt を押したまま離した描画");
        hold(&mut harness, Modifiers::NONE);
        harness.run();
        assert_eq!(harness.state().percent, 52, "その後");
    }

    #[test]
    fn s5_alt_pressed_in_the_release_frame_after_the_release_is_ignored() {
        let mut harness = percent_screen();
        let pos = at(&harness, 104.0);
        press(&mut harness, pos, Modifiers::NONE);
        frame(
            &mut harness,
            vec![
                button(pos, false, Modifiers::NONE),
                Event::ModifiersChanged(Modifiers::ALT),
            ],
        );
        assert_eq!(harness.state().percent, 50, "離した描画");
        harness.run();
        assert_eq!(harness.state().percent, 50, "その後");
    }

    #[test]
    fn s6_keys_and_the_screen_reader_reach_the_values_next_to_50() {
        let mut harness = percent_screen();
        focus(&mut harness);
        // ポインターが吸い付く範囲の上にあっても、押していなければ吸い付かない
        let over = at(&harness, 100.0);
        harness.hover_at(over);
        harness.run();
        for (start, keys) in [
            (50, vec![(Key::ArrowRight, 51)]),
            (50, vec![(Key::ArrowLeft, 49)]),
            (
                48,
                vec![
                    (Key::ArrowRight, 49),
                    (Key::ArrowRight, 50),
                    (Key::ArrowRight, 51),
                ],
            ),
        ] {
            harness.state_mut().percent = start;
            harness.run();
            for (key, expected) in keys {
                harness.key_press(key);
                harness.run();
                assert_eq!(harness.state().percent, expected, "{start} から {key:?}");
            }
        }
        for value in [49, 51] {
            harness
                .get_by_role_and_label(Role::Slider, "Rate")
                .set_value_accesskit(f64::from(value));
            harness.run();
            assert_eq!(harness.state().percent, value, "読み上げの指定");
        }
    }

    #[test]
    fn s7_the_value_the_knob_and_the_screen_reader_agree_in_every_frame() {
        let mut harness = percent_screen();
        let pos = at(&harness, 104.0);
        let check = |harness: &Harness<'_, State>, what: &str| {
            assert_eq!(harness.state().percent, 50, "{what}: 値");
            let node = harness.get_by_role_and_label(Role::Slider, "Rate");
            assert_eq!(
                node.accesskit_node().numeric_value(),
                Some(50.0),
                "{what}: 読み上げの値"
            );
            assert_slider_look(
                &painted_shapes(harness),
                harness.state().rect,
                0.5,
                SLIDER_ENABLED,
                false,
                false,
                what,
            );
        };
        press(&mut harness, pos, Modifiers::NONE);
        check(&harness, "押した最初の描画");
        frame(&mut harness, Vec::new());
        check(&harness, "押している間");
        release(&mut harness, pos, Modifiers::NONE);
        check(&harness, "離した描画");
        frame(&mut harness, Vec::new());
        check(&harness, "その後の描画");
    }

    #[test]
    fn r6_the_percent_slider_maps_the_knob_range_to_0_to_100() {
        let mut harness = percent_screen();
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
            // 50% の位置は吸い付きだけでも通るので、吸い付きを外して割り当てを確かめる
            click(&mut harness, pos, Modifiers::ALT);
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
