//! スライダーのキーボードのフォーカス (枠) の受け渡しと外し方 (design doc の `### スライダーのフォーカスとキー`)。
//!
//! 描画のたびに置いたスライダーを `Layout::sliders` に集め、入力処理が、押した位置でフォーカスを渡し (`focus_slider_by_press`)、
//! 枠がある間の ← / → を受ける (`on_slider_arrow`)。 枠の描画は部品 (`slider.rs`) が持つ。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use eframe::egui::{self, Id, PointerButton, Pos2, Rect};
use vox_core::{NoteScaleKind, TrackId};

use super::VoxApp;
use crate::inspector::SliderPlace;
use crate::panels;
use crate::slider::SliderLayout;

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
        match self
            .slider_at(ctx, pos)
            .filter(|_| button == PointerButton::Primary)
        {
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

    /// 枠がある間の ← / → の押下。 `plain` は修飾キーなし。 修飾キー付きは何もしない。
    pub(super) fn on_slider_arrow(&mut self, ctx: &egui::Context, increase: bool, plain: bool) {
        if !plain {
            return;
        }
        let Some(slider) = self.focused_slider(ctx) else {
            return;
        };
        let percent = match slider.target {
            KeyedSlider::CorrectionPercent => &mut self.correction_percent,
            KeyedSlider::TimingPercent => &mut self.timing_percent,
            KeyedSlider::Volume { .. } | KeyedSlider::Pan { .. } | KeyedSlider::Scale(_) => return,
        };
        *percent = if increase {
            percent.saturating_add(1).min(100)
        } else {
            percent.saturating_sub(1)
        };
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
