//! スライダーのキーボードのフォーカス (枠) の受け渡しと外し方 (design doc の `### スライダーのフォーカスとキー`)。
//!
//! 描画のたびに置いたスライダーを `Layout::sliders` に集め、入力処理が、押した位置でフォーカスを渡し (`focus_slider_by_press`)、
//! 枠がある間の ← / → を受ける (`on_slider_arrow`)。 枠の描画は部品 (`slider.rs`) が持つ。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use eframe::egui::{self, Id, PointerButton, Pos2, Rect};
use vox_core::{Command, NoteScaleKind, Track, TrackId};

use super::VoxApp;
use crate::inspector::SliderPlace;
use crate::panels;
use crate::scale_slider::PERCENT_MAX as SCALE_PERCENT_MAX;
use crate::slider::SliderLayout;
use crate::slider_step::{step_pan, step_percent, step_volume};
use crate::volume_text;

/// 補正率・タイミングの強さ (0〜100 %) を 1% 動かした値。
fn step_strength(percent: u8, increase: bool) -> u8 {
    let next = step_percent(u32::from(percent), increase, 100);
    // 100 以下なので、u8 に収まる
    u8::try_from(next).unwrap_or(100)
}

/// キーボードで操作するスライダーの対象。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum KeyedSlider {
    /// 音量 (「詳細」とトラック一覧)。
    Volume { track: TrackId, place: SliderPlace },
    /// 「詳細」のパン。
    Pan { track: TrackId },
    /// 揺れとふらつき (「詳細」とガイドの ①-4)。 選んだ音符が変わっても対象は同じ。
    Scale(NoteScaleKind),
    /// 補正率。
    CorrectionPercent,
    /// タイミングの強さ。
    TimingPercent,
}

/// 直近の描画で置いたスライダー 1 本。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShownSlider {
    pub target: KeyedSlider,
    pub id: Id,
    /// 見えている部分。 全部が隠れていれば、正の面積を持たない。
    pub visible: Rect,
    pub enabled: bool,
}

impl ShownSlider {
    /// `slider` (`rect` は見えている部分に切ったもの) を、対象 `target` のスライダーにする。
    pub(super) fn new(target: KeyedSlider, slider: SliderLayout) -> Self {
        Self {
            target,
            id: slider.id,
            visible: slider.rect,
            enabled: slider.enabled,
        }
    }

    /// ← / → で値を変えられるか (有効で、一部でも見えている)。
    fn takes_arrows(&self) -> bool {
        self.enabled && self.visible.is_positive()
    }
}

/// 枠のあるスライダーについて、描画をまたいで覚える値。
#[derive(Debug, Clone, Copy)]
pub(super) struct SliderFocus {
    id: Id,
    /// フォーカスを得たときの対象。 同じ識別子の部品が別の対象になったら、外す。
    target: KeyedSlider,
    /// 一部でも見えたか。 見えた後に全部が見えなくなったら、外す (Tab で隠れたスライダーへ移った間は外さない)。
    seen: bool,
}

impl VoxApp {
    /// フォーカスのある、直近の描画で置いたスライダー。
    pub(crate) fn focused_slider(&self, ctx: &egui::Context) -> Option<ShownSlider> {
        let focused = ctx.memory(|memory| memory.focused())?;
        self.layout
            .sliders
            .iter()
            .find(|slider| slider.id == focused)
            .copied()
    }

    /// `pos` で押すとフォーカスを得るスライダー。 基本の層で、パネルの境界の上でなく、有効なスライダーの見えている部分の
    /// 上のときだけ。
    pub(super) fn slider_at(&self, ctx: &egui::Context, pos: Pos2) -> Option<ShownSlider> {
        if !panels::is_base_layer_at(ctx, pos) || self.over_panel_border(pos) {
            return None;
        }
        self.layout
            .sliders
            .iter()
            .find(|slider| {
                slider.enabled && slider.visible.is_positive() && slider.visible.contains(pos)
            })
            .copied()
    }

    /// マウスのボタン `button` を `pos` で押した時点の、スライダーのフォーカス。 左ボタンでスライダーの上なら、そこへ渡す。
    /// そうでなければ、スライダーにあるフォーカスを外す (入力欄などのフォーカスには触らない)。
    pub(super) fn focus_slider_by_press(
        &mut self,
        ctx: &egui::Context,
        pos: Pos2,
        button: PointerButton,
    ) {
        let pressed = self
            .slider_at(ctx, pos)
            .filter(|_| button == PointerButton::Primary);
        // 吹き出しを出しているスライダーの外を押すと、枠が外れるか移る。 同じ描画で付け直しても、吹き出しは出さない
        if let Some((track, _)) = self.track_volume_key {
            let framed = KeyedSlider::Volume {
                track,
                place: SliderPlace::TrackList,
            };
            if pressed.is_none_or(|slider| slider.target != framed) {
                self.track_volume_key = None;
            }
        }
        match pressed {
            Some(slider) => {
                ctx.memory_mut(|memory| memory.request_focus(slider.id));
                self.slider_focus = Some(SliderFocus {
                    id: slider.id,
                    target: slider.target,
                    seen: true,
                });
            }
            None => {
                if let Some(slider) = self.focused_slider(ctx) {
                    ctx.memory_mut(|memory| memory.surrender_focus(slider.id));
                }
            }
        }
    }

    /// 枠がある間の ← / → の押下。 `plain` は修飾キーなし。 修飾キー付きは何もしない。 `after_release` は、同じ描画で
    /// この押下より前に左ボタンを離したか。
    pub(super) fn on_slider_arrow(
        &mut self,
        ctx: &egui::Context,
        increase: bool,
        plain: bool,
        after_release: bool,
    ) {
        if plain {
            self.step_slider(ctx, increase, after_release);
        }
    }

    /// フォーカスのあるスライダーを、← / → の 1 回分 (`increase` は →) 動かす。 確認の画面、ポップアップ、トランザクション、
    /// 閉じる処理の間と、全部が隠れたか無効のスライダーでは、何もしない。 ボタンを押している間の押下は、届いた順を見る
    /// `take_input_events` が捨てる。 文字の入力欄にフォーカスがある間は、フォーカスのあるスライダーがない。
    ///
    /// 入力中の欄は先に確定する。 音量とパンは値が変わるときだけ、揺れとふらつきは基準の音符から動かした値を選んだ
    /// すべての音符に、コマンドにする (1 回が「元に戻す」の 1 回)。
    ///
    /// 補正率とタイミングの強さ (`egui::Slider`) は、離した描画で部品を置くときにポインターの位置の値を入れるので、
    /// 離した後 (`after_release`) の押下は、対象を覚えて、部品を置いた後に当てる (`apply_deferred_slider_arrows`)。
    pub(super) fn step_slider(&mut self, ctx: &egui::Context, increase: bool, after_release: bool) {
        if self.modal_open()
            || self.flow.closing
            || self.session.in_transaction()
            || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        let Some(slider) = self.focused_slider(ctx).filter(ShownSlider::takes_arrows) else {
            return;
        };
        self.commit_pending_input();
        match slider.target {
            KeyedSlider::Volume { track, place } => {
                let Some(db) = self.track_value(track, |track| track.volume_db) else {
                    return;
                };
                let next = step_volume(db, increase);
                if next != db {
                    self.session.apply(Command::SetVolume { track, db: next });
                }
                // トラック一覧では、値が変わらない押下 (端) でも、吹き出しを出し直す
                if place == SliderPlace::TrackList {
                    let until = ctx.input(|input| input.time) + volume_text::KEY_SHOW_SEC;
                    self.track_volume_key = Some((track, until));
                }
            }
            KeyedSlider::Pan { track } => {
                let Some(pan) = self.track_value(track, |track| track.pan) else {
                    return;
                };
                let next = step_pan(pan, increase);
                if next != pan {
                    self.session.apply(Command::SetPan { track, pan: next });
                }
            }
            KeyedSlider::Scale(kind) => self.step_note_scale(kind, increase),
            KeyedSlider::CorrectionPercent | KeyedSlider::TimingPercent => {
                if after_release {
                    self.deferred_slider_arrows.push((slider.target, increase));
                } else {
                    self.step_strength_slider(slider.target, increase);
                }
            }
        }
    }

    /// 補正率かタイミングの強さをドラッグしていたら、終える。 フォーカスを失うと離す出来事が来ないことがあり、egui は
    /// ドラッグを続けて、ポインターの位置の値を入れ続けるため (ほかのスライダーは `cancel_tools` が終える)。
    pub(super) fn stop_strength_drag(&self, ctx: &egui::Context) {
        let dragged = self.layout.sliders.iter().any(|slider| {
            matches!(
                slider.target,
                KeyedSlider::CorrectionPercent | KeyedSlider::TimingPercent
            ) && ctx.is_being_dragged(slider.id)
        });
        if dragged {
            ctx.stop_dragging();
        }
    }

    /// `target` が補正率かタイミングの強さなら、1% 動かす。
    fn step_strength_slider(&mut self, target: KeyedSlider, increase: bool) {
        let percent = match target {
            KeyedSlider::CorrectionPercent => &mut self.correction_percent,
            KeyedSlider::TimingPercent => &mut self.timing_percent,
            KeyedSlider::Volume { .. } | KeyedSlider::Pan { .. } | KeyedSlider::Scale(_) => return,
        };
        *percent = step_strength(*percent, increase);
    }

    /// 部品を置いた後に当てると決めた ← / → を、押下の時点の対象に当てる。 この描画で対象を置かなかったか、
    /// 全部が隠れたか無効なら、当てない。 部品は前の値を描いたので、描き直す。
    pub(super) fn apply_deferred_slider_arrows(&mut self, ctx: &egui::Context) {
        for (target, increase) in std::mem::take(&mut self.deferred_slider_arrows) {
            let shown = self
                .layout
                .sliders
                .iter()
                .any(|slider| slider.target == target && slider.takes_arrows());
            if shown {
                self.step_strength_slider(target, increase);
                ctx.request_repaint();
            }
        }
    }

    /// トラック `id` の値。 トラックがなければ `None`。
    fn track_value(&self, id: TrackId, value: impl Fn(&Track) -> f64) -> Option<f64> {
        let tracks = self.session.document().tracks();
        tracks
            .iter()
            .find(|track| track.id == id)
            .map(|track| value(track))
    }

    /// 揺れ・ふらつきを、基準の音符の画面の値 (整数の %) から 1% 動かし、選んだすべての音符を同じ値にする。
    /// 基準の音符が端にあっても当てる (ほかの音符の値は端の値にそろう。 どれも変わらなければ、履歴は増えない)。
    fn step_note_scale(&mut self, kind: NoteScaleKind, increase: bool) {
        let Some((track, notes)) = self.selected_scale_notes() else {
            return;
        };
        let shown = self.scale_view();
        let percent = match kind {
            NoteScaleKind::Modulation => shown.modulation_percent,
            NoteScaleKind::Drift => shown.drift_percent,
        };
        let percent = step_percent(percent, increase, SCALE_PERCENT_MAX);
        self.session.apply(Command::SetNoteScale {
            track,
            kind,
            notes,
            scale: f64::from(percent) / 100.0,
        });
    }

    /// 描画の後に、枠を残すかを見直す。 見えていたスライダーの全部が見えなくなったときと、同じ部品が別の対象になったとき
    /// (「詳細」のトラックが変わった) は、フォーカスを外す。 部品がなくなったときと無効になったときは、egui が外す。
    pub(super) fn review_slider_focus(&mut self, ctx: &egui::Context) {
        let Some(slider) = self.focused_slider(ctx) else {
            self.slider_focus = None;
            return;
        };
        let before = self.slider_focus.filter(|focus| focus.id == slider.id);
        let visible = slider.visible.is_positive();
        let seen_before = before.is_some_and(|focus| focus.seen);
        let retargeted = before.is_some_and(|focus| focus.target != slider.target);
        if retargeted || (seen_before && !visible) {
            ctx.memory_mut(|memory| memory.surrender_focus(slider.id));
            // この描画で描いた枠を消す
            ctx.request_repaint();
            self.slider_focus = None;
        } else {
            self.slider_focus = Some(SliderFocus {
                id: slider.id,
                target: slider.target,
                seen: seen_before || visible,
            });
        }
    }
}
