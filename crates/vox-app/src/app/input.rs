//! 入力処理。 ホイール・押す・動かす・離すを、前のフレームで置いた部品の位置で振り分け、キーボードの
//! ショートカット (Ctrl+S・Ctrl+Z・Ctrl+Y・Ctrl+Shift+Z・Space。 割り当ては `ShortcutTable`) を処理する。
//! 「元に戻す」「やり直す」(Ctrl+Z・Ctrl+Y・Ctrl+Shift+Z) は、押下を抜き取って、押す・動かす・離すや ← / → と届いた順に
//! 行う (保存が一緒に届いた描画では、保存だけを行う)。
//! 押す・動かす・離すの 5 つの操作 (パネルの境界、時間ルーラー、レーン、スクロールバー、スライダー) は
//! `EditTool` の状態機械で動かし、ここは出来事を届ける。
//! スライダーの枠 (キーボードのフォーカス) は、マウスのボタンを押した時点で渡すか外し、枠がある間の ← / → は、ショートカットと
//! egui の部品より先に抜き取る (`take_input_events`。 受け渡しと値は `slider_focus`)。
//! 補正率とタイミングの強さは、押し・動き・離し・Esc を届いた順に受けて値を決める (`percent_press`)。
//! 右ボタンの押下は、ボーカル編集の音符の上なら音符のメニューを開く (`on_secondary_press`)。
//! 中ボタンのクリック (押している間の動きが 4 px 未満) は、効く場所 (`middle_click_applies_at`) で押したときだけ、押した位置の時刻へ再生位置を移す。
//! レーンの左クリックは、再生位置を移したあとに、押したトラックを選ぶ (`select_track_from_lane`)。
//! `再生位置へ戻る` を押して離した直後に、ボタンがあった所で始めた左と中の押しは、レーンに渡さない (`ReturnButtonGuard`)。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use std::sync::Arc;

use eframe::egui::{
    self, Event, FocusDirection, Key, Modifiers, MouseWheelUnit, NUM_POINTER_BUTTONS,
    PointerButton, Pos2, Rect,
};
use vox_core::{Cents, Command, NoteId, NoteScaleKind, Seconds, TimingEdit, TrackId};

use super::menu::EditAction;
use super::{Layout, VoxApp};
use crate::edit_tool::{CancelKind, ToolEvent, ToolState};
use crate::inspector::{SliderKind, SliderPlace, SliderTarget};
use crate::interaction::DRAG_THRESHOLD_PX;
use crate::loop_band::loop_edge_at;
use crate::lower_pane::LowerBorderEnv;
use crate::note_select_tool::{
    CurveDrawEnv, NoteSelectEnv, TimingDragEnv, reference_note, selected_notes,
};
use crate::onset_line::onset_line_at;
use crate::panels::{self, PanelBorderEnv};
use crate::pitch_move::{clamped_step, move_range, next_semitone_amount};
use crate::return_button_guard::GuardPress;
use crate::scale_slider::NoteScaleEnv;
use crate::selection_band::selection_edge_at;
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
use crate::timeline::{self, TimelineEnv, TimelineRects, TimelineRegion};
use crate::timing_drag::right_edge_at;
use crate::vocal_editor::vocal_editor_target;
use crate::wheel::{WheelDelta, WheelModifiers};

/// 中クリックにする、押している間の動きの上限 (px)。 この値未満の動きがクリックで、左ボタンのクリックと同じ閾値。
const MIDDLE_CLICK_DISTANCE_PX: f32 = DRAG_THRESHOLD_PX as f32;

/// 1 フレームに届いた入力のうち、タイムラインとパネルが使うもの。 届いた順に処理する。
#[derive(Debug, Clone, Copy)]
enum InputEvent {
    /// ホイール。 修飾キーは、押されているキーのまま持つ。 どの `WheelModifiers` にするかは、ポインターの位置で決まる
    /// (Alt は、ボーカル編集の中身の領域の上でだけ別の状態にする)。
    Wheel(WheelKeys, WheelDelta),
    /// 横ホイール (egui の水平成分)。 後ろの時刻へ動かす向きが正。 修飾キーに依らず、縦のホイールと同じ領域の上で
    /// 横にスクロールする。
    HorizontalWheel(WheelDelta),
    /// 押した位置と、押した時点の修飾キー。
    Press(Pos2, Modifiers),
    /// 右ボタンを押した位置 (音符のメニューを開く)。
    SecondaryPress(Pos2),
    /// 中ボタンを押した位置。
    MiddlePress(Pos2),
    /// 中ボタンを離した位置。
    MiddleRelease(Pos2),
    Move(Pos2),
    /// 離した位置と、離した出来事の修飾キー (揺れ・ふらつき・音量・パンのスライダーが、吸い付くかを決める)。
    Release(Pos2, Modifiers),
    /// ウィンドウがフォーカスを失った (離すイベントが来ないままドラッグが終わる場合がある)。
    FocusLost,
    /// Esc の押下 (修飾キーと枠によらない)。 補正率とタイミングの強さの押しを終える (egui のドラッグと同じ)。
    Escape,
    /// スライダーに枠がある間の Esc の押下 (修飾キーなし)。 枠を外す。
    SliderEscape,
    /// スライダーに枠がある間の ← / → の押下。 `increase` は →、`plain` は修飾キーなし。
    SliderArrow {
        increase: bool,
        plain: bool,
    },
    /// 「元に戻す」か「やり直す」の押下。
    History(EditAction),
}

/// ホイールのイベントのときに押されていた修飾キー (Ctrl は Command を含む)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WheelKeys {
    ctrl: bool,
    shift: bool,
    alt: bool,
}

impl WheelKeys {
    /// タイムラインとトラック一覧の上での修飾キーの状態。 Alt は押していないものとして扱う
    /// (Alt+ホイールは、修飾キーなしと同じ操作。 Alt+Shift+ホイールは Shift+ホイールと同じ操作)。
    fn for_timeline(self) -> WheelModifiers {
        WheelModifiers::from_flags(self.ctrl, self.shift, false)
    }

    /// ボーカル編集の中身の領域の上での修飾キーの状態。
    fn for_vocal_editor(self) -> WheelModifiers {
        WheelModifiers::from_flags(self.ctrl, self.shift, self.alt)
    }
}

/// ホイールを受ける領域。
#[derive(Debug, Clone, Copy)]
enum WheelTarget {
    /// 「ボーカル編集」の中身。 `area` は音符の領域、`over_area` は右の領域 (欄を含む) の上か (でなければ左の列の上)。
    VocalEditor { area: Rect, over_area: bool },
    /// トラック一覧かタイムライン。 `over_timeline` はタイムラインの上か。
    Timeline { over_timeline: bool },
}

impl VoxApp {
    /// ホイール・押す・動かす・離すを、前のフレームで置いた部品の位置で振り分ける。
    /// イベントは届いた順に 1 つずつ処理する。 押した位置と、4 px の判定に使う動きは、
    /// 1 フレームにまとまっていても押したイベントと移動のイベントの位置による。
    pub(super) fn handle_input(&mut self, ctx: &egui::Context) {
        // ショートカットより先に、枠があるスライダーの ← / → と、「元に戻す」「やり直す」を抜き取る
        let (events, focus_move) = self.take_input_events(ctx);
        let history_taken = events
            .iter()
            .any(|event| matches!(event, InputEvent::History(_)));
        self.handle_shortcuts(ctx, history_taken);
        let (pos, time) = ctx.input(|i| (i.pointer.latest_pos(), i.time));
        let released = events
            .iter()
            .any(|event| matches!(event, InputEvent::Release(..)));
        // 離す出来事が届かないまま、押している印と操作が残らないようにする (描画しない間に離した場合)。 この描画に
        // 出来事があるボタンは、下のループで届いた順に処理する
        let primary_release_lost = ctx.input(|i| {
            let held = |button| {
                i.pointer.button_down(button)
                    || i.events.iter().any(|event| {
                        matches!(event, Event::PointerButton { button: of, .. } if *of == button)
                    })
            };
            self.return_button_guard.forget_missing_releases(held);
            !held(PointerButton::Primary)
        });
        if primary_release_lost {
            self.end_percent_press();
        }

        let mut project_len = self.project_len_sec();
        let timeline_rects = self.timeline_rects();
        let timeline_left = timeline_rects.map(|rects| rects.timeline.left());
        let x_of = |pos: Pos2| timeline_left.map(|left| f64::from(pos.x - left));

        for event in events {
            match event {
                InputEvent::Wheel(keys, delta) => {
                    // ホイール: トラック一覧、タイムライン、「ボーカル編集」の中身の上だけ。
                    // ツールバー・メニュー・ステータス表示の上は無視する
                    let Some(pos) = pos else {
                        continue;
                    };
                    match self.wheel_target(ctx, pos) {
                        Some(WheelTarget::VocalEditor { area, over_area }) => {
                            self.on_vocal_editor_wheel(
                                keys,
                                delta,
                                pos,
                                area,
                                over_area,
                                project_len,
                            );
                        }
                        Some(WheelTarget::Timeline { over_timeline }) => {
                            let pointer_x = if over_timeline { x_of(pos) } else { None };
                            self.timeline.on_wheel(
                                keys.for_timeline(),
                                delta,
                                pointer_x,
                                project_len,
                            );
                        }
                        None => {}
                    }
                }
                InputEvent::HorizontalWheel(delta) => {
                    // 縦のホイールと同じ領域の上だけ。 修飾キーに依らず、横にスクロールする
                    if pos.is_some_and(|pos| self.wheel_target(ctx, pos).is_some()) {
                        self.timeline.on_horizontal_wheel(delta, project_len);
                    }
                }
                InputEvent::Press(pos, modifiers) => {
                    // 離しが届かないまま残っている補正率・タイミングの強さの押しは、どこを押しても先に終える
                    self.end_percent_press();
                    if let Some(slider) =
                        self.focus_slider_by_press(ctx, pos, PointerButton::Primary)
                    {
                        self.begin_percent_press(ctx, slider, pos, modifiers.alt);
                    }
                    // 左ボタンの操作が挟まった中ボタンの押下は、中クリックにしない
                    self.primary_held = true;
                    self.middle_press = None;
                    // 離されずに残っている揺れ・ふらつきのスライダーの押しは、どこを押しても新しい押しの前に
                    // その時点の値で確定する。 そのあとに残っているトランザクションは、ほかの操作のもの
                    self.cancel_scale_slider(CancelKind::Commit);
                    let other_transaction = self.session.in_transaction();
                    // 押したままの音符の選択の操作は、どこを押しても (領域の外でも) 新しい押しの前に取り消す
                    self.cancel_note_select_press();
                    // ほかの層の上の押しも知らせる (前の押しの「離す」が届いていなければ、ここで終える)
                    let on_base_layer = panels::is_base_layer_at(ctx, pos);
                    let captured = self.return_button_guard.press(&GuardPress {
                        button: PointerButton::Primary,
                        pos,
                        time,
                        shown: self.layout.return_button,
                        on_base_layer,
                    });
                    if !on_base_layer {
                        continue;
                    }
                    let on_border = self.press_borders(pos);
                    // 前のドラッグが離されずに残っていたら、新しい押しの前に確定する
                    let mut env = TimelineEnv {
                        timeline: &mut self.timeline,
                        time_selection: &mut self.selection.time,
                        project_len,
                    };
                    if on_border {
                        // 境界の押しは境界だけのものなので、時間ルーラーとスクロールバーに残っている押しも終える
                        self.timeline_tools
                            .cancel(&mut self.session, &mut env, CancelKind::Commit);
                    } else {
                        self.timeline_tools
                            .finish_lane_drag(&mut self.session, &mut env);
                    }
                    let targets = self.slider_targets(on_border);
                    self.inspector.press(pos, &targets, &mut self.session);
                    // 「音符」の欄のスライダー。 ほかの操作のトランザクションの最中は、押しを受けない
                    if !other_transaction {
                        self.press_scale_slider(ctx, pos);
                    }
                    if !on_border
                        && !captured
                        && let Some(rects) = timeline_rects
                        && let Some(region) = rects.region_at(pos)
                    {
                        // 押した位置のレーンは、画面に見えている (前のフレームに描いた) 順で引く。 引いたトラックが
                        // ドキュメントにもうなければ、レーンのない領域と同じに扱う
                        let track = (region == TimelineRegion::Lanes)
                            .then(|| self.lane_track_at(&rects, pos))
                            .flatten();
                        let mut env = TimelineEnv {
                            timeline: &mut self.timeline,
                            time_selection: &mut self.selection.time,
                            project_len,
                        };
                        self.timeline_tools.press(
                            &mut self.session,
                            &mut env,
                            region,
                            rects.local_pos(pos),
                            track,
                        );
                    }
                    // ボーカル編集の音符の領域 (パネルの境界の上と、声の大きさのグラフの欄の上を除く) の押下は、音符を選ぶ操作へ
                    if !on_border && self.layout.over_note_area(pos) {
                        self.send_to_note_select(ToolEvent::Press(pos), modifiers);
                    }
                }
                InputEvent::SecondaryPress(pos) => {
                    self.focus_slider_by_press(ctx, pos, PointerButton::Secondary);
                    self.on_secondary_press(ctx, pos);
                }
                InputEvent::MiddlePress(pos) => {
                    self.focus_slider_by_press(ctx, pos, PointerButton::Middle);
                    // 左ボタンを押している間も、受け止める押しには数えるので、先に知らせる
                    let captured = self.return_button_guard.press(&GuardPress {
                        button: PointerButton::Middle,
                        pos,
                        time,
                        shown: self.layout.return_button,
                        on_base_layer: panels::is_base_layer_at(ctx, pos),
                    });
                    // 左ボタンを押している間は無視する。 受け止めた押しと、効かない場所で押したときは、押した位置を覚えない
                    self.middle_press =
                        (!captured && !self.primary_held && self.middle_click_applies_at(ctx, pos))
                            .then_some(pos);
                }
                InputEvent::MiddleRelease(pos) => {
                    self.return_button_guard
                        .release(PointerButton::Middle, time);
                    // 押している間に押した位置から 4 px 以上離れなかった (`Move` が `middle_press` を消す) うえで、
                    // 離した位置も押した位置から 4 px 未満なら中クリック。 押した位置の x の時刻へ移す
                    let press = self.middle_press.take();
                    if let Some(press) =
                        press.filter(|press| press.distance(pos) < MIDDLE_CLICK_DISTANCE_PX)
                        && let Some(x) = x_of(press)
                    {
                        let mut env = TimelineEnv {
                            timeline: &mut self.timeline,
                            time_selection: &mut self.selection.time,
                            project_len,
                        };
                        timeline::seek_at_x(&mut self.session, &mut env, x);
                    }
                }
                InputEvent::Move(pos) => {
                    // 押している間に一度でも 4 px 以上離れたら、押した位置へ戻しても中クリックにしない
                    // (左ボタンの、一度 4 px 以上でドラッグになるのと同じ)
                    if self
                        .middle_press
                        .is_some_and(|press| press.distance(pos) >= MIDDLE_CLICK_DISTANCE_PX)
                    {
                        self.middle_press = None;
                    }
                    self.send_to_borders(ToolEvent::Move(pos));
                    self.send_to_note_select(ToolEvent::Move(pos), ctx.input(|i| i.modifiers));
                    let alt = ctx.input(|i| i.modifiers.alt);
                    self.move_percent_press(ctx, pos, alt);
                    self.inspector.move_to(pos, alt, &mut self.session);
                    self.scale_slider.handle(
                        &mut self.session,
                        &mut NoteScaleEnv::idle(alt),
                        ToolEvent::Move(pos),
                    );
                    self.timeline_tools.track_pointer(pos);
                    if let Some(rects) = timeline_rects {
                        let mut env = TimelineEnv {
                            timeline: &mut self.timeline,
                            time_selection: &mut self.selection.time,
                            project_len,
                        };
                        self.timeline_tools.move_to(
                            &mut self.session,
                            &mut env,
                            rects.local_pos(pos),
                        );
                    }
                }
                InputEvent::Release(pos, modifiers) => {
                    self.primary_held = false;
                    self.release_percent_press(ctx, pos, modifiers.alt);
                    self.return_button_guard
                        .release(PointerButton::Primary, time);
                    self.send_to_borders(ToolEvent::Release(pos));
                    self.send_to_note_select(ToolEvent::Release(pos), ctx.input(|i| i.modifiers));
                    // 同じ描画で離した後に Alt が変わっても、離した出来事の時点の Alt で決める
                    self.inspector
                        .release(pos, modifiers.alt, &mut self.session);
                    self.scale_slider.handle(
                        &mut self.session,
                        &mut NoteScaleEnv::idle(modifiers.alt),
                        ToolEvent::Release(pos),
                    );
                    if let Some(rects) = timeline_rects {
                        let mut env = TimelineEnv {
                            timeline: &mut self.timeline,
                            time_selection: &mut self.selection.time,
                            project_len,
                        };
                        self.timeline_tools.release(
                            &mut self.session,
                            &mut env,
                            rects.local_pos(pos),
                        );
                    }
                    // レーンのクリックで押したトラックを選ぶ (再生位置の移動は、レーンの操作が済ませている)
                    if let Some(id) = self.timeline_tools.take_clicked_track() {
                        self.select_track_from_lane(id);
                    }
                    // 半透明の音符のクリックで押したトラックを選ぶ (縦の表示位置は変えない)
                    if let Some(id) = self.note_select.tool_mut().take_clicked_track() {
                        self.select_track_from_overlay(id);
                    }
                }
                InputEvent::FocusLost => {
                    self.primary_held = false;
                    self.middle_press = None;
                    self.return_button_guard.focus_lost(time);
                    // 離すイベントが来ないままドラッグが終わる。 トランザクションを開いたままにしない
                    self.cancel_tools(CancelKind::Commit);
                }
                InputEvent::SliderEscape => {
                    // 同じ描画で枠を付け直しても、Esc の前の吹き出しは出さない
                    self.track_volume_key = None;
                    if let Some(slider) = self.focused_slider(ctx) {
                        ctx.memory_mut(|memory| memory.surrender_focus(slider.id));
                    }
                }
                InputEvent::SliderArrow { increase, plain } => {
                    self.on_slider_arrow(ctx, increase, plain);
                }
                InputEvent::Escape => self.end_percent_press(),
                InputEvent::History(action) => {
                    self.run_edit_action(action);
                    // 曲の長さが変わるので、後の出来事のために求め直す
                    project_len = self.project_len_sec();
                }
            }
        }
        let focused = self.focused_slider(ctx).map(|slider| slider.id);
        // egui は、フォーカスを得た描画と次の描画に届いた矢印キーを、隣の部品への移動にする (移動を止める設定が効くのは
        // その後)。 スライダーにフォーカスがあれば、その移動を取り消すか、矢印キーが上書きした Tab の移動に戻す
        if focused.is_some()
            && let Some(direction) = focus_move
        {
            ctx.memory_mut(|memory| memory.move_focus(direction));
        }
        // 離した描画で egui がスライダーのフォーカスを外しても、上の出来事の後にあるフォーカスは保つ
        crate::slider::keep_focus(ctx, focused.filter(|_| released));
        self.reapply_timing_snap(ctx);
        self.reapply_slider_snap(ctx);
        self.reapply_percent_snap(ctx);
        // ポインターの形は、後に設定したものが勝つので、弱い順に設定する (つかめる形、左右の矢印、十字、パネルの境界、
        // ドラッグしている間の形)
        if let Some(pos) = pos
            && !ctx.input(|i| i.pointer.any_down())
            && (self.over_note_body(ctx, pos) || self.over_movable_lane(ctx, pos))
        {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        // 右端の範囲と始まりの線と、ループ範囲と範囲選択の端の上は左右の矢印のポインター (境界のカーソルは、
        // これより後に設定して勝たせる)
        if let Some(pos) = pos
            && !ctx.input(|i| i.pointer.any_down())
            && (self.over_right_edge(ctx, pos)
                || self.over_onset_line(ctx, pos)
                || self.over_ruler_edge(ctx, pos))
        {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        // 境界が重なる点では、最後に設定したカーソルが勝つ。 押したときに押し始める境界 (`press_borders`。
        // 右ペイン、下段、トラック一覧の順) と同じ境界のカーソルになるように、優先の低い方から設定する
        // 「カーブを描く」が ON の間、ボーカル編集の音符の領域の上 (欄の上を除く) は十字のポインター (境界のカーソルは、これより後に設定して勝たせる)
        // (チェックボックスが無効の間 (表示対象がない、音符が 0 個) は出さない)
        if self.vocal_editor.draw_curve
            && self.target_has_notes()
            && let Some(pos) = pos
            && self.layout.over_note_area(pos)
            && panels::is_base_layer_at(ctx, pos)
        {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        self.track_list_width
            .show_cursor(ctx, self.layout.resize_handle, pos);
        self.upper_height
            .show_cursor(ctx, self.layout.lower_handle, pos);
        self.side_pane_width
            .show_cursor(ctx, self.layout.side_pane_handle, pos);
        // 右端と始まりの線を横にドラッグしている間と、時間ルーラーで範囲の端をつかんでいる間は、ポインターの位置によらず
        // 左右の矢印。 ほかに音符の本体か動かせるレーンを押している間は、つかんでいる形 (ドラッグになる前も含む)。
        // どちらも境界の上へ動いても変えないので、後に設定する
        let tool = self.note_select.tool();
        if self.timeline_tools.holds_edge()
            || tool.onset_drag().is_some()
            || tool
                .timing_drag()
                .is_some_and(|drag| drag.edit == TimingEdit::RightEdge)
        {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        } else if (self.note_select_pressed() && tool.pressed_body())
            || self.timeline_tools.holds_lane()
        {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        // ドラッグで開始位置補正が変わると、プロジェクトの長さが変わる
        self.timeline.clamp(self.project_len_sec());
    }

    /// このフレームの出来事を `InputEvent` にする。 届いた順に見て、その時点でスライダーにフォーカスがある (左ボタンの押しで
    /// 移る分を含む) ときの ← / → の押下は、egui の入力から抜き取って `SliderArrow` にする (ショートカットにも部品にも届かない。
    /// ポインターのボタンを押している間のものと、Tab より後のもの (移り先の部品がまだ分からない) は、捨てる)。
    /// 確認の画面が出ていなければ、「元に戻す」「やり直す」の押下も egui の入力から抜き取って、届いた順の位置の
    /// `History` にする (`ShortcutTable::history_presses`)。
    /// もう 1 つの値は、egui のフォーカスの移動を差し替える向き。 Tab があればその向き、なければ、矢印キー (修飾キーなし) の
    /// 移動と、後の押しが打ち消した Tab の移動を取り消す `None` の向きにする。
    fn take_input_events(&self, ctx: &egui::Context) -> (Vec<InputEvent>, Option<FocusDirection>) {
        let received = ctx.input(|i| i.events.clone());
        let history = if self.modal_open() {
            Vec::new()
        } else {
            ShortcutTable::history_presses(&received, &self.typing_at(ctx, &received))
        };
        let mut on_slider = self.focused_slider(ctx).is_some();
        let mut held = buttons_held_before(ctx, &received, self.abandoned_buttons);
        let mut events = Vec::new();
        let mut taken = Vec::new();
        let mut arrow = false;
        let mut tab = None;
        let mut overridden_tab = false;
        for (index, event) in received.iter().enumerate() {
            if let Event::PointerButton {
                button, pressed, ..
            } = event
            {
                held[*button as usize] = *pressed;
            }
            if matches!(event, Event::WindowFocused(false)) {
                held = [false; NUM_POINTER_BUTTONS];
            }
            if let Some(press) = history.iter().find(|press| press.index == index) {
                events.push(InputEvent::History(
                    if press.action == ShortcutAction::Redo {
                        EditAction::Redo
                    } else {
                        EditAction::Undo
                    },
                ));
                taken.push(index);
                continue;
            }
            match event {
                Event::PointerButton {
                    button:
                        PointerButton::Primary | PointerButton::Secondary | PointerButton::Middle,
                    pressed: true,
                    ..
                } => {
                    on_slider = self.left_press_on_slider(ctx, event);
                    // 後の押しは、先の Tab の移り先より優先する
                    overridden_tab |= tab.take().is_some();
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => match key {
                    Key::Tab if !modifiers.any() => tab = Some(FocusDirection::Next),
                    Key::Tab if modifiers.shift_only() => tab = Some(FocusDirection::Previous),
                    Key::Escape => {
                        events.push(InputEvent::Escape);
                        // egui は描画の始めに Esc で枠を外すので、枠で出した吹き出しがあるときも知らせる
                        if !modifiers.any() && (on_slider || self.track_volume_key.is_some()) {
                            on_slider = false;
                            events.push(InputEvent::SliderEscape);
                        }
                    }
                    Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight => {
                        arrow |= !modifiers.any();
                        if on_slider && matches!(key, Key::ArrowLeft | Key::ArrowRight) {
                            if tab.is_none() && !held.contains(&true) {
                                events.push(InputEvent::SliderArrow {
                                    increase: *key == Key::ArrowRight,
                                    plain: !modifiers.any(),
                                });
                            }
                            taken.push(index);
                            continue;
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
            events.extend(input_events(event));
        }
        if !taken.is_empty() {
            ctx.input_mut(|input| {
                let mut index = 0;
                input.events.retain(|_| {
                    let keep = !taken.contains(&index);
                    index += 1;
                    keep
                });
            });
        }
        let cancel = (arrow || overridden_tab).then_some(FocusDirection::None);
        (events, tab.or(cancel))
    }

    /// `event` が、枠がスライダーに移る左ボタンの押しか。
    fn left_press_on_slider(&self, ctx: &egui::Context, event: &Event) -> bool {
        matches!(
            event,
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                ..
            } if self.slider_at(ctx, *pos).is_some()
        )
    }

    /// 出来事ごとの、その時点で文字の入力欄に入力中か。 描画の始めの状態から始めて、左の押しでスライダーに枠が移った後は
    /// 偽にする (入力欄の押しで真にすることはしない)。
    fn typing_at(&self, ctx: &egui::Context, events: &[Event]) -> Vec<bool> {
        let mut typing = ctx.text_edit_focused();
        events
            .iter()
            .map(|event| {
                typing = typing && !self.left_press_on_slider(ctx, event);
                typing
            })
            .collect()
    }

    /// 左右と右端のドラッグの最中に、吸い付くか (「拍に合わせる」の設定と Alt) が最後に当てたものと違えば、ポインターが
    /// 動かなくても当て直す (最後のポインターの位置の動きを 1 回届ける)。
    fn reapply_timing_snap(&mut self, ctx: &egui::Context) {
        let modifiers = ctx.input(|i| i.modifiers);
        let snapping = self.vocal_editor.snap_to_beat != modifiers.alt;
        let pointer = self
            .note_select
            .tool()
            .timing_drag()
            .filter(|drag| drag.snapping != snapping)
            .map(|drag| drag.pointer);
        if let Some(pointer) = pointer {
            self.send_to_note_select(ToolEvent::Move(pointer), modifiers);
        }
    }

    /// 音量・パン・揺れ・ふらつきのスライダーのドラッグの最中に、Alt が最後に当てたものと違えば、ポインターが動かなくても
    /// 当て直す。
    fn reapply_slider_snap(&mut self, ctx: &egui::Context) {
        let alt = ctx.input(|i| i.modifiers.alt);
        self.inspector.reapply_snap(alt, &mut self.session);
        if matches!(self.scale_slider.state(), ToolState::Dragging { .. })
            && let Some(pointer) = self.scale_slider.tool().pointer_to_reapply(alt)
        {
            self.scale_slider.handle(
                &mut self.session,
                &mut NoteScaleEnv::idle(alt),
                ToolEvent::Move(pointer),
            );
        }
    }

    /// `pos` が、音符の本体と右端をつかめる領域の上か。 「カーブを描く」と「発音位置を直す」が OFF で、音符の領域の
    /// 上で、ほかの層 (音符のメニューなど) に隠れていないときだけ真になる。
    fn over_draggable_note_area(&self, ctx: &egui::Context, pos: Pos2) -> bool {
        !self.vocal_editor.draw_curve
            && !self.onset_edit_active()
            && self.layout.over_note_area(pos)
            && panels::is_base_layer_at(ctx, pos)
    }

    /// `pos` が、つかめる音符の本体の上か。 `over_draggable_note_area` で、表示対象の音符の本体に当たるときだけ
    /// 真になる (半透明の音符は数えない)。
    fn over_note_body(&self, ctx: &egui::Context, pos: Pos2) -> bool {
        if !self.over_draggable_note_area(ctx, pos) {
            return false;
        }
        let (_, notes) = self.note_body_rects();
        notes.iter().any(|(_, rect)| rect.contains(pos))
    }

    /// `pos` が、ドラッグで動かせるレーンの上か。 `再生位置へ戻る` のボタンの上と、ほかの層に隠れている所は偽。
    fn over_movable_lane(&self, ctx: &egui::Context, pos: Pos2) -> bool {
        self.timeline_rects().is_some_and(|rects| {
            rects.region_at(pos) == Some(TimelineRegion::Lanes)
                && panels::is_base_layer_at(ctx, pos)
                && self.lane_track_at(&rects, pos).is_some()
        })
    }

    /// `pos` のレーンのトラック。 画面に見えている (前のフレームに描いた) 順で引き、引いたトラックがドキュメントに
    /// もうなければ、レーンのない領域と同じに `None`。
    fn lane_track_at(&self, rects: &TimelineRects, pos: Pos2) -> Option<TrackId> {
        self.timeline
            .track_at(rects, pos, &self.layout.lane_tracks)
            .filter(|id| {
                let tracks = self.session.document().tracks();
                tracks.iter().any(|track| track.id == *id)
            })
    }

    /// `pos` が、右端のドラッグを始められる音符の右端の上か。 `over_draggable_note_area` で、表示対象に解析の
    /// フレームの値があるときだけ真になる。
    fn over_right_edge(&self, ctx: &egui::Context, pos: Pos2) -> bool {
        if !self.over_draggable_note_area(ctx, pos) {
            return false;
        }
        let (target, notes) = self.note_body_rects();
        self.timing_drag_env(target).is_some() && right_edge_at(&notes, pos).is_some()
    }

    /// `pos` が、つかめる始まりの線の上か。 「発音位置を直す」が効いていて、音符の領域の上で、ほかの層に隠れていない
    /// ときだけ真になる。
    fn over_onset_line(&self, ctx: &egui::Context, pos: Pos2) -> bool {
        if !self.onset_edit_active()
            || !self.layout.over_note_area(pos)
            || !panels::is_base_layer_at(ctx, pos)
        {
            return false;
        }
        let (_, notes) = self.note_body_rects();
        onset_line_at(&notes, pos).is_some()
    }

    /// `pos` が、つかめるループ範囲か範囲選択の端の上か。 時間ルーラーの上で、ほかの層に隠れておらず、パネルの
    /// 境界の上でないときだけ真になる。
    fn over_ruler_edge(&self, ctx: &egui::Context, pos: Pos2) -> bool {
        let Some(rects) = self.timeline_rects() else {
            return false;
        };
        if rects.region_at(pos) != Some(TimelineRegion::Ruler)
            || !panels::is_base_layer_at(ctx, pos)
            || self.over_panel_border(pos)
        {
            return false;
        }
        let vp = &self.timeline.viewport;
        let x = f64::from(rects.local_pos(pos).x);
        self.session
            .loop_range()
            .is_some_and(|range| loop_edge_at(range, vp, x).is_some())
            || self
                .selection
                .time
                .is_some_and(|selection| selection_edge_at(selection, vp, x).is_some())
    }

    /// `pos` のホイールを受ける領域。 トラック一覧、タイムライン、「ボーカル編集」の中身の上 (声の大きさの欄と
    /// 左の列を含む) だけ。 ツールバー・メニュー・ステータス表示・浮いたウィンドウの上は `None`。
    fn wheel_target(&self, ctx: &egui::Context, pos: Pos2) -> Option<WheelTarget> {
        if !panels::is_base_layer_at(ctx, pos) {
            return None;
        }
        if let Some(area) = self.layout.vocal_editor_area {
            // 声の大きさのグラフの欄の上も、ボーカル編集の中身の上として扱う
            let over_area =
                area.contains(pos) || self.layout.loudness_graph.is_some_and(|r| r.contains(pos));
            let over_keys = [
                self.layout.vocal_editor_keys,
                self.layout.loudness_graph_keys,
            ]
            .into_iter()
            .flatten()
            .any(|r| r.contains(pos));
            if over_area || over_keys {
                return Some(WheelTarget::VocalEditor { area, over_area });
            }
        }
        let over_timeline = self.layout.timeline.is_some_and(|r| r.contains(pos));
        let over_list = self.layout.track_list.is_some_and(|r| r.contains(pos));
        (over_timeline || over_list).then_some(WheelTarget::Timeline { over_timeline })
    }

    /// `pos` で中ボタンを押したときに、中クリックが効く場所か。 浮いたウィンドウ・メニューの上とパネルの境界の上は効かない。
    /// 効くのは、時間ルーラーとレーンの表示領域 (レーンのない下の部分を含む) と、ボーカル編集の音符の領域のうち、
    /// 表示対象の音符の本体の外。 スクロールバー、拡大・縮小のボタン、`再生位置へ戻る` の上、トラック一覧、ボーカル編集の
    /// 左の列と声の大きさの欄は効かない。
    fn middle_click_applies_at(&self, ctx: &egui::Context, pos: Pos2) -> bool {
        if !panels::is_base_layer_at(ctx, pos) || self.over_panel_border(pos) {
            return false;
        }
        let over_timeline = self.timeline_rects().is_some_and(|rects| {
            matches!(
                rects.region_at(pos),
                Some(TimelineRegion::Ruler | TimelineRegion::Lanes)
            )
        });
        if over_timeline {
            return true;
        }
        if !self.layout.over_note_area(pos) {
            return false;
        }
        let (_, notes) = self.note_body_rects();
        !notes.iter().any(|(_, rect)| rect.contains(pos))
    }

    /// 「ボーカル編集」の中身 (音符の領域と、声の大きさのグラフの欄) の上のホイール。 `area` は右の領域のうち音符の領域
    /// (欄を除く)、`over_area` はポインターが右の領域 (欄の部分を含む) の上にあるか (なければ左の列の上)。
    /// 段の数え方と端数は、タイムラインと同じ `WheelAccumulator` を使う。
    /// Ctrl は横の拡大・縮小 (端数を持たず、実数の段数で拡大する。 右の領域ではポインターの位置の時刻を、左の列では
    /// 表示幅の中央の時刻を固定点にする)、Shift は横のスクロール、Alt は縦の拡大・縮小 (音符の領域の上ではポインターの
    /// y の音高を、欄の上では音符の領域の下端の音高を保つ)、なしは縦のスクロール。
    fn on_vocal_editor_wheel(
        &mut self,
        keys: WheelKeys,
        delta: WheelDelta,
        pos: Pos2,
        area: Rect,
        over_area: bool,
        project_len: Seconds,
    ) {
        let modifiers = keys.for_vocal_editor();
        if modifiers == WheelModifiers::Ctrl {
            let pointer_x = over_area.then(|| f64::from(pos.x - area.left()));
            self.timeline.zoom_by_wheel(delta, pointer_x, project_len);
            return;
        }
        let notches = self.timeline.feed_wheel(modifiers, delta);
        if notches == 0 {
            return;
        }
        match modifiers {
            WheelModifiers::None => self.vocal_editor.axis.scroll_by_notches(notches),
            WheelModifiers::Alt => self
                .vocal_editor
                .axis
                .zoom_by_notches_at(f64::from(pos.y.min(area.bottom()) - area.top()), notches),
            WheelModifiers::Shift => self.timeline.scroll_time_by_notches(notches, project_len),
            // Ctrl は上で早く return するので来ない
            WheelModifiers::Ctrl => {}
        }
    }

    /// 音符を選ぶ操作に出来事を 1 つ届ける。 押す出来事は、押した時点の修飾キー `modifiers` といっしょに届ける
    /// (前の押しが離されずに残っていたら、どこを押しても新しい押しの前に取り消す。 `cancel_note_select_press`)。 動く・離す・取り消しは、押していなければ
    /// 何も起こらない。 右の領域の外へ出ても、押している間は届け続ける。
    fn send_to_note_select(&mut self, event: ToolEvent, modifiers: Modifiers) {
        // 押下は、`cancel_note_select_press` で前の押下を取り消したあとに届く
        if !matches!(event, ToolEvent::Press(_)) && !self.note_select_pressed() {
            return;
        }
        self.run_note_select(event, modifiers);
    }

    /// 音符を選ぶ操作が、押している最中 (状態機械が `Idle` でない) か。 ドラッグを始められずに離した場合は、状態機械が
    /// `Idle` に戻るので、偽になる。
    pub(super) fn note_select_pressed(&self) -> bool {
        self.note_select.state() != ToolState::Idle
    }

    /// 離されずに残っている音符の選択の操作 (押したまま) があれば、その時点の状態で確定して終える。
    fn cancel_note_select_press(&mut self) {
        if self.note_select_pressed() {
            self.run_note_select(ToolEvent::Cancel(CancelKind::Commit), Modifiers::NONE);
        }
    }

    /// 音符を選ぶ操作の状態機械に、今の音符の本体の四角といっしょに出来事を渡す。
    fn run_note_select(&mut self, event: ToolEvent, modifiers: Modifiers) {
        let document = Arc::clone(self.session.document());
        let (target, notes) = self.note_body_rects();
        // 半透明の音符の当たり判定。 押す出来事でだけ読まれる
        let overlays = if matches!(event, ToolEvent::Press(_)) {
            self.overlay_body_rects()
        } else {
            Vec::new()
        };
        // カーブを描く操作の換算 (「カーブを描く」が ON のときだけ)
        let draw_curve = self.vocal_editor.draw_curve;
        let curve_notes = draw_curve
            .then(|| self.curve_draw_notes(target, &notes))
            .flatten();
        let viewport = &self.timeline.viewport;
        let source_frame_at = |x: f32| {
            let data = curve_notes.as_ref()?;
            let seconds = viewport.x_to_time(f64::from(x - data.area.left()));
            data.time.source_frame_at(seconds)
        };
        // 縦軸の 1 px あたりのセント (上へ動かす向きが正)
        let axis = &self.vocal_editor.axis;
        let cents_per_px = axis.y_to_cents(0.0).0 - axis.y_to_cents(1.0).0;
        let draw = curve_notes.as_ref().map(|data| CurveDrawEnv {
            notes: &data.notes,
            axis,
            area_top: data.area.top(),
            hop: data.hop,
            source_frame_at: &source_frame_at,
        });
        let timing = self.timing_drag_env(target);
        let edit_onsets = self.onset_edit_active();
        let mut env = NoteSelectEnv {
            selection: &mut self.selection.notes,
            document: &document,
            target,
            notes: &notes,
            overlays: &overlays,
            modifiers,
            snap_to_semitone: self.vocal_editor.snap_to_semitone,
            alt_held: modifiers.alt,
            snap_to_beat: self.vocal_editor.snap_to_beat,
            snap_unit: self.vocal_editor.snap_unit,
            cents_per_px,
            draw_curve,
            draw,
            edit_onsets,
            timing,
        };
        self.note_select.handle(&mut self.session, &mut env, event);
    }

    /// 左右と右端のドラッグ、始まりの線のドラッグの換算。 表示対象のトラックに、解析のフレームの値と音源の登録がある
    /// ときだけ `Some`。
    fn timing_drag_env(&self, target: Option<TrackId>) -> Option<TimingDragEnv> {
        let track = self
            .session
            .document()
            .tracks()
            .iter()
            .find(|track| Some(track.id) == target)?;
        self.session
            .analysis_frames(&track.analysis.as_ref()?.frames)?;
        Some(TimingDragEnv {
            pixels_per_second: self.timeline.viewport.pixels_per_second,
            sample_rate: self.session.registry().get(&track.source)?.sample_rate,
        })
    }

    /// 右ボタンを押した。 ボーカル編集の右の領域の音符の本体の上なら、その音符が選ばれていなければ選択をその音符だけに
    /// して (起点もその音符に)、選ばれていれば選択を変えずに、音符のメニューを開く。 空いた場所では、メニューを開かず、選択も
    /// 変えない。 音符を選ぶ操作の最中 (`note_select_pressed`) とトランザクションの最中は、何もしない。
    /// 修飾キーは見ない。
    fn on_secondary_press(&mut self, ctx: &egui::Context, pos: Pos2) {
        if self.note_select_pressed() || self.session.in_transaction() {
            return;
        }
        if !panels::is_base_layer_at(ctx, pos) || self.over_panel_border(pos) {
            return;
        }
        if !self.layout.over_note_area(pos) {
            return;
        }
        // 当たり判定は、左ボタンと同じ (重なるときは、後に描いた (前面の) 音符)
        let (target, notes) = self.note_body_rects();
        let Some((target, id)) = target.zip(
            notes
                .iter()
                .rev()
                .find(|(_, rect)| rect.contains(pos))
                .map(|(id, _)| *id),
        ) else {
            return;
        };
        if self.selection.notes.target() != Some(target) || !self.selection.notes.contains(id) {
            self.selection.notes.select_only(target, id);
        }
        self.open_note_menu(pos);
    }

    /// パネルの境界 (右ペイン、下段、トラック一覧) の上か。
    pub(super) fn over_panel_border(&self, pos: Pos2) -> bool {
        [
            self.layout.side_pane_handle,
            self.layout.lower_handle,
            self.layout.resize_handle,
        ]
        .into_iter()
        .any(|handle| panels::handle_contains(handle, pos))
    }

    /// パネルの境界の上で押した。 押した位置が境界の上なら押し始める。 `Rect::contains` は両端を含むため、境界どうしが
    /// 線上で重なる位置 (右ペインの左端の線の上の下段の境界の右端、上段と下段の境の線の上のトラック一覧の境界の下端)
    /// では、同時に 1 つだけ押し始める。 先に当たるのは、右ペイン、下段、トラック一覧の順。
    /// 境界を押し始めたら真。
    fn press_borders(&mut self, pos: Pos2) -> bool {
        let side_pane_handle = self.layout.side_pane_handle;
        let lower_handle = self.layout.lower_handle;
        let list_handle = self.layout.resize_handle;
        if panels::handle_contains(side_pane_handle, pos) {
            let mut env = PanelBorderEnv {
                width: &mut self.side_pane_width,
                handle: side_pane_handle,
            };
            self.side_pane_border
                .handle(&mut self.session, &mut env, ToolEvent::Press(pos));
        } else if panels::handle_contains(lower_handle, pos) {
            let mut env = LowerBorderEnv {
                height: &mut self.upper_height,
                column_height: column_height(&self.layout),
            };
            self.lower_border
                .handle(&mut self.session, &mut env, ToolEvent::Press(pos));
        } else if panels::handle_contains(list_handle, pos) {
            let mut env = PanelBorderEnv {
                width: &mut self.track_list_width,
                handle: list_handle,
            };
            self.track_list_border
                .handle(&mut self.session, &mut env, ToolEvent::Press(pos));
        } else {
            return false;
        }
        true
    }

    /// 動く・離す・取り消しを、3 つの境界 (トラック一覧・右ペイン・上段と下段) の操作に渡す
    /// (押していなければ何も起こらない)。
    fn send_to_borders(&mut self, event: ToolEvent) {
        let mut env = PanelBorderEnv {
            width: &mut self.track_list_width,
            handle: self.layout.resize_handle,
        };
        self.track_list_border
            .handle(&mut self.session, &mut env, event);
        let mut env = PanelBorderEnv {
            width: &mut self.side_pane_width,
            handle: self.layout.side_pane_handle,
        };
        self.side_pane_border
            .handle(&mut self.session, &mut env, event);
        let mut env = LowerBorderEnv {
            height: &mut self.upper_height,
            column_height: column_height(&self.layout),
        };
        self.lower_border.handle(&mut self.session, &mut env, event);
    }

    /// 前の描画で置いた、音量とパンのスライダー。 「詳細」の 2 本は選んでいるトラックのもので、一覧の分は行の
    /// トラックのもの。 パネルの境界を押した (`on_border`) ときは、一覧の分を含めない。
    fn slider_targets(&self, on_border: bool) -> Vec<SliderTarget> {
        let mut targets = Vec::new();
        if let Some(track) = self.selection.track {
            let detail = [
                (SliderKind::Volume, self.layout.volume_slider),
                (SliderKind::Pan, self.layout.pan_slider),
            ];
            targets.extend(detail.into_iter().filter_map(|(kind, slider)| {
                slider.map(|slider| SliderTarget {
                    kind,
                    track,
                    slider,
                    place: SliderPlace::Detail,
                })
            }));
        }
        if !on_border {
            let list = &self.layout.track_volume_sliders;
            targets.extend(list.iter().map(|shown| SliderTarget {
                kind: SliderKind::Volume,
                track: shown.track,
                slider: shown.slider,
                place: SliderPlace::TrackList,
            }));
        }
        targets
    }

    /// 揺れ・ふらつきのスライダーの押しを取り消す (押していなければ何も起こらない)。 `Commit` はドラッグをその時点の値で
    /// 確定し、`Discard` は確定せずに捨てる (ドキュメントの差し替え)。
    fn cancel_scale_slider(&mut self, kind: CancelKind) {
        self.scale_slider.handle(
            &mut self.session,
            &mut NoteScaleEnv::idle(false),
            ToolEvent::Cancel(kind),
        );
    }

    /// 「音符」の欄の揺れ・ふらつきのスライダーの上で押した。 押したスライダーがあり、選んだ音符があれば、その音符を
    /// 対象にして押しを始める。 当たり判定は、欄の見えている部分 (`Layout::modulation_slider`、`drift_slider`)。
    /// 選んだ音符がなければ (スライダーは無効)、何もしない。
    fn press_scale_slider(&mut self, ctx: &egui::Context, pos: Pos2) {
        let Some((kind, slider)) = [
            (NoteScaleKind::Modulation, self.layout.modulation_slider),
            (NoteScaleKind::Drift, self.layout.drift_slider),
        ]
        .into_iter()
        .find_map(|(kind, slider)| {
            slider
                .filter(|slider| slider.rect.contains(pos))
                .map(|slider| (kind, slider))
        }) else {
            return;
        };
        let Some((target, notes)) = self.selected_scale_notes() else {
            return;
        };
        let mut env = NoteScaleEnv {
            kind,
            track: target,
            notes: &notes,
            x0: slider.x0,
            x1: slider.x1,
            pixels_per_point: ctx.pixels_per_point(),
            alt: ctx.input(|i| i.modifiers.alt),
        };
        self.scale_slider
            .handle(&mut self.session, &mut env, ToolEvent::Press(pos));
    }

    /// 揺れ・ふらつきの値を当てる、表示対象のトラックと選んだ音符。 選んだ音符がなければ `None`。
    pub(super) fn selected_scale_notes(&self) -> Option<(TrackId, Vec<NoteId>)> {
        let document = self.session.document();
        let target = vocal_editor_target(self.selection.track, document)?;
        let notes: Vec<NoteId> = selected_notes(document, &self.selection.notes, target)
            .iter()
            .map(|note| note.id)
            .collect();
        (!notes.is_empty()).then_some((target, notes))
    }

    /// 押している操作を、すべて取り消す (パネルの境界・時間ルーラー・レーン・スクロールバー・スライダー)。
    /// `Commit` はその時点の値で確定して終え (フォーカスを失った、閉じる要求、保存に続く操作を確かめるとき、開き終えた
    /// プロジェクトに切り替える前、`書き出す…` を押した)、`Discard` は確定せずに捨てる (ドキュメントの差し替え)。
    /// 押していない操作には何も起こらない。
    pub(super) fn cancel_tools(&mut self, kind: CancelKind) {
        let project_len = self.project_len_sec();
        let mut env = TimelineEnv {
            timeline: &mut self.timeline,
            time_selection: &mut self.selection.time,
            project_len,
        };
        self.timeline_tools
            .cancel(&mut self.session, &mut env, kind);
        self.inspector.cancel_slider(&mut self.session, kind);
        self.cancel_scale_slider(kind);
        // 値は UI の状態なので、`kind` によらず、今の値のまま終える
        self.end_percent_press();
        self.send_to_borders(ToolEvent::Cancel(kind));
        self.send_to_note_select(ToolEvent::Cancel(kind), Modifiers::NONE);
    }

    /// キーボードのショートカット (キーの割り当ては `ShortcutTable`)。 保存は、入力欄にフォーカスがあるときも
    /// 効く (確定してから保存するのは、実行する側が行う)。 「元に戻す」「やり直す」はここでは行わず、
    /// `take_input_events` が抜き取って出来事の処理が行う。 抜き取った描画 (`history_taken`) では、ほかの操作を選ばない。
    /// 文字列や数値の入力欄にフォーカスがあるときの「元に戻す」「やり直す」は抜き取らないので、その入力欄の中の
    /// 取り消し・やり直しになる (ドキュメントの Undo/Redo はしない)。
    /// トランザクションの最中は vox-core が何もしない。 矢印キーの操作 (↑ / ↓ の音高、← / → の開始位置) は、
    /// トランザクションの最中は実行する側で何もしない。
    ///
    /// 部品を描く前に動くので、消費したキーはフォーカスのある部品に届かない。 スライダーに枠がある間の ← / → は、
    /// この前に抜き取ってあり (`take_input_events`)、ここには来ない。
    /// ← / → の行が効く場面 (ボーカル編集のキーが効き、音符を選んでいて、ポップアップが開いていない) では、
    /// そのフレームにどの操作が当たっても、残りの ← / → をすべて取り除く。 場面は、操作を行う前の状態で決める。
    fn handle_shortcuts(&mut self, ctx: &egui::Context, history_taken: bool) {
        // 確認のダイアログの表示中は、ショートカットを受け付けない
        if self.modal_open() {
            return;
        }
        let text_edit_focused = ctx.text_edit_focused();
        // ボーカル編集のキーは、前のフレームの終わりに入力欄にフォーカスがあったときも効かない (Esc 用。 `text_edit_was_focused`)
        let vocal_text_edit_focused = text_edit_focused || self.text_edit_was_focused;
        let vocal_editor_keys = self.vocal_editor_keys_active(vocal_text_edit_focused);
        let popup_open = egui::Popup::is_any_open(ctx);
        // 矢印キーは、音符を選んでいるときだけ消費する (f051 のキーと同じく、効かないキーは消費しない)
        let notes_selected = !self.selection.notes.ids().is_empty();
        let action = ctx.input_mut(|input| {
            let select = |input: &mut egui::InputState| {
                ShortcutTable::consume(input, text_edit_focused).or_else(|| {
                    // 条件を満たさないときは呼ばない (ボーカル編集のキーを消費せずに残す)
                    vocal_editor_keys
                        .then(|| {
                            ShortcutTable::consume_vocal_editor(
                                input,
                                text_edit_focused,
                                popup_open,
                                notes_selected,
                            )
                        })
                        .flatten()
                })
            };
            let action = if history_taken { None } else { select(input) };
            // 選択がなくなる操作 (Esc など) が当たったフレームでも、残りの ← / → は部品に届かせない
            if vocal_editor_keys {
                ShortcutTable::discard_note_start_presses(input, popup_open, notes_selected);
            }
            action
        });
        match action {
            Some(ShortcutAction::SaveProject) => {
                // 保存の最中は何もしない (入力欄の確定もしない)
                if !self.session.is_saving() {
                    self.flow.save_shortcut = true;
                }
            }
            Some(ShortcutAction::PlayPause) => self.toggle_play_pause(),
            Some(ShortcutAction::SelectAllNotes) => {
                self.run_edit_action(EditAction::SelectAllNotes)
            }
            Some(ShortcutAction::ClearNoteSelection) => self.clear_note_selection(),
            Some(
                action @ (ShortcutAction::RaisePitch
                | ShortcutAction::LowerPitch
                | ShortcutAction::RaisePitchInverted
                | ShortcutAction::LowerPitchInverted
                | ShortcutAction::RaisePitchFine
                | ShortcutAction::LowerPitchFine),
            ) => self.move_selected_notes(action),
            Some(
                action @ (ShortcutAction::MoveNotesEarlier
                | ShortcutAction::MoveNotesLater
                | ShortcutAction::MoveNotesEarlierFine
                | ShortcutAction::MoveNotesLaterFine),
            ) => self.nudge_selected_notes(action),
            Some(ShortcutAction::SplitNoteAtPointer) => {
                // ポインターが画面の外にあるとき、浮いたウィンドウ・メニューの上にあるとき (下の音符は隠れている)、
                // パネルの境界の上にあるときは、何もしない (この判定は `split_target_at` に入れない。
                // 音符のメニューの「ここで分割」は、メニューが重なる位置で呼ぶため)
                let pos = ctx.input(|input| input.pointer.latest_pos()).filter(|pos| {
                    panels::is_base_layer_at(ctx, *pos) && !self.over_panel_border(*pos)
                });
                if let Some(pos) = pos {
                    self.split_note_at(pos);
                }
            }
            Some(ShortcutAction::MergeSelectedNotes) => {
                self.run_edit_action(EditAction::MergeNotes)
            }
            Some(ShortcutAction::MuteSelectedNotes) => self.run_edit_action(EditAction::MuteNotes),
            // 「元に戻す」「やり直す」は、ここに来る前に抜き取ってある
            Some(ShortcutAction::Undo | ShortcutAction::Redo) | None => {}
        }
    }

    /// 矢印キーで、選んだ音符の中心音高を動かす (1 回の押下が 1 つの `SetNoteCenters` で、履歴を 1 段積む)。
    /// トランザクションの最中 (ドラッグ中など) は何もしない (`Session::apply` に溜めると、離した後に予期しない段が積まれる)。
    /// 基準の音符は、起点が選ばれていれば起点、なければ選んだ音符のうち元音源時刻が最も早いもの。
    /// スナップ ON の ↑ / ↓ と、OFF の Alt+↑ / ↓ は、基準の音符を次の半音の位置へ動かし、ほかは同じ量動かす (範囲の外なら何もしない)。
    /// スナップ OFF の ↑ / ↓ と、ON の Alt+↑ / ↓ は 100 セント、Shift+↑ / ↓ はスナップによらず 10 セント動かす。
    /// 動かす量は、動かせる範囲に収める (全体を同じ量だけ動かし、どれかが端に届いたら全体が止まる)。
    fn move_selected_notes(&mut self, action: ShortcutAction) {
        /// 動かし方。
        #[derive(Clone, Copy)]
        enum Step {
            /// 基準の音符の次の半音の位置。
            NextSemitone,
            /// 固定のセント数。
            Fixed(f64),
        }
        if self.session.in_transaction() {
            return;
        }
        // 半音に合わせるか (`snapped`) による動かし方
        let by_snap = |snapped: bool| {
            if snapped {
                Step::NextSemitone
            } else {
                Step::Fixed(100.0)
            }
        };
        let snap = self.vocal_editor.snap_to_semitone;
        let (up, step) = match action {
            ShortcutAction::RaisePitch => (true, by_snap(snap)),
            ShortcutAction::LowerPitch => (false, by_snap(snap)),
            ShortcutAction::RaisePitchInverted => (true, by_snap(!snap)),
            ShortcutAction::LowerPitchInverted => (false, by_snap(!snap)),
            ShortcutAction::RaisePitchFine => (true, Step::Fixed(10.0)),
            ShortcutAction::LowerPitchFine => (false, Step::Fixed(10.0)),
            _ => return,
        };
        let document = Arc::clone(self.session.document());
        let Some(target) = vocal_editor_target(self.selection.track, &document) else {
            return;
        };
        let notes = selected_notes(&document, &self.selection.notes, target);
        let Some(reference) = reference_note(&notes, self.selection.notes.anchor()) else {
            return;
        };
        let bases_and_effectives: Vec<(f64, f64)> = notes
            .iter()
            .map(|note| (note.base, note.effective))
            .collect();
        let range = move_range(&bases_and_effectives);
        let amount = match step {
            Step::NextSemitone => next_semitone_amount(reference.effective, up, range),
            Step::Fixed(cents) => Some(clamped_step(if up { cents } else { -cents }, range)),
        };
        // 動かさない量 (端にいるなど) では、手動値を作らず、履歴も積まない
        let Some(amount) = amount.filter(|amount| *amount != 0.0) else {
            return;
        };
        let reference_id = reference.id;
        let centers = notes
            .iter()
            .map(|note| {
                let value = match step {
                    // 基準の音符は半音の位置そのもの (足し引きの誤差を持たせない)
                    Step::NextSemitone if note.id == reference_id => {
                        ((note.effective + amount) / 100.0).round() * 100.0
                    }
                    _ => note.effective + amount,
                };
                (note.id, Cents(value))
            })
            .collect();
        self.session.apply(Command::SetNoteCenters {
            track: target,
            centers,
        });
    }

    /// ボーカル編集のキー (`ShortcutScope::VocalEditor` の行。 f052〜f056 のキーも同じ) が効く場面か。
    /// 下段がボーカル編集のタブ (`vocal_editor_area` がある) で、表示対象があり、文字の入力欄にフォーカスがないとき
    /// だけ真。 偽のときは、その行のキーを消費せずに入力に残す。
    pub(super) fn vocal_editor_keys_active(&self, text_edit_focused: bool) -> bool {
        self.layout.vocal_editor_area.is_some()
            && vocal_editor_target(self.selection.track, self.session.document()).is_some()
            && !text_edit_focused
    }

    /// 前のフレームで置いたタイムラインの領域。
    fn timeline_rects(&self) -> Option<TimelineRects> {
        self.layout.timeline.map(|timeline| TimelineRects {
            return_button: self.layout.return_button,
            ..TimelineRects::new(timeline)
        })
    }
}

/// このフレームの出来事 `events` より前に、押していたポインターのボタン (`button as usize` の位置が真)。
/// egui の印は、出来事があるボタンは最初の出来事の逆の状態、ないボタンは今の状態。 そのうち、前の描画までに
/// フォーカスを失って離したとみなしたボタン (`abandoned`。 `VoxApp::abandoned_buttons`) は、押していないとする。
fn buttons_held_before(
    ctx: &egui::Context,
    events: &[Event],
    abandoned: [bool; NUM_POINTER_BUTTONS],
) -> [bool; NUM_POINTER_BUTTONS] {
    let buttons = [
        PointerButton::Primary,
        PointerButton::Secondary,
        PointerButton::Middle,
        PointerButton::Extra1,
        PointerButton::Extra2,
    ];
    let mut held = ctx.input(|input| buttons.map(|button| input.pointer.button_down(button)));
    for event in events.iter().rev() {
        if let Event::PointerButton {
            button, pressed, ..
        } = event
        {
            held[*button as usize] = !*pressed;
        }
    }
    for (held, abandoned) in held.iter_mut().zip(abandoned) {
        *held &= !abandoned;
    }
    held
}

/// 前のフレームで置いた、左の列の高さ (上段と下段の高さの和)。 まだ描いていなければ 0。
fn column_height(layout: &Layout) -> f32 {
    layout
        .upper
        .zip(layout.lower)
        .map_or(0.0, |(upper, lower)| upper.height() + lower.height())
}

/// egui のイベントのうち、タイムラインとパネルが使うものを `InputEvent` にする。
fn input_events(event: &Event) -> Vec<InputEvent> {
    match event {
        Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } => {
            // 1 つのイベントが縦と横の成分を持てる。 縦、横の順に出す (成分が 0 のものは出さない)
            let keys = WheelKeys {
                ctrl: modifiers.ctrl || modifiers.command,
                shift: modifiers.shift,
                alt: modifiers.alt,
            };
            let wheel_delta = |amount: f64| match unit {
                MouseWheelUnit::Point => WheelDelta::Pixels(amount),
                MouseWheelUnit::Line | MouseWheelUnit::Page => WheelDelta::Lines(amount),
            };
            let mut events = Vec::new();
            // egui の垂直成分は、ホイールを奥へ回すと正。 手前 (下) を正にそろえるため符号を逆にする
            let toward_user = -f64::from(delta.y);
            if toward_user != 0.0 {
                events.push(InputEvent::Wheel(keys, wheel_delta(toward_user)));
            }
            // egui の水平成分は、右へ傾けると負。 後ろの時刻へ動かす向きを正にそろえるため符号を逆にする
            let toward_later = -f64::from(delta.x);
            if toward_later != 0.0 {
                events.push(InputEvent::HorizontalWheel(wheel_delta(toward_later)));
            }
            events
        }
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        } => vec![if *pressed {
            InputEvent::Press(*pos, *modifiers)
        } else {
            InputEvent::Release(*pos, *modifiers)
        }],
        Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed: true,
            ..
        } => vec![InputEvent::SecondaryPress(*pos)],
        Event::PointerButton {
            pos,
            button: PointerButton::Middle,
            pressed,
            ..
        } => vec![if *pressed {
            InputEvent::MiddlePress(*pos)
        } else {
            InputEvent::MiddleRelease(*pos)
        }],
        Event::PointerMoved(pos) => vec![InputEvent::Move(*pos)],
        Event::WindowFocused(false) => vec![InputEvent::FocusLost],
        _ => Vec::new(),
    }
}
