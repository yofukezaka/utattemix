//! スライダーのキーボードのフォーカス (枠) の受け渡しと外し方 (design doc の `### スライダーのフォーカスとキー`)。
//!
//! 描画のたびに置いたスライダーを `Layout::sliders` に集め、入力処理が、押した位置でフォーカスを渡し (`focus_slider_by_press`)、
//! 枠がある間の ← / → を受ける (`on_slider_arrow`)。 枠の描画は部品 (`slider.rs`) が持つ。 補正率とタイミングの強さを
//! 押して動かす操作は `percent_press`。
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

impl KeyedSlider {
    /// 補正率かタイミングの強さか。
    pub(super) fn is_percent(self) -> bool {
        matches!(self, Self::CorrectionPercent | Self::TimingPercent)
    }
}

/// 直近の描画で置いたスライダー 1 本。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShownSlider {
    pub target: KeyedSlider,
    pub id: Id,
    /// 見えている部分。 全部が隠れていれば、正の面積を持たない。
    pub visible: Rect,
    pub enabled: bool,
    /// 値が最小・最大になる x (隠れた部分で切る前)。
    pub x0: f32,
    pub x1: f32,
}

impl ShownSlider {
    /// `slider` (`rect` は見えている部分に切ったもの) を、対象 `target` のスライダーにする。
    pub(super) fn new(target: KeyedSlider, slider: SliderLayout) -> Self {
        Self {
            target,
            id: slider.id,
            visible: slider.rect,
            enabled: slider.enabled,
            x0: slider.x0,
            x1: slider.x1,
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
    /// 上のときだけ。 補正率とタイミングの強さは、確認の画面が出ている間 (出る描画を含む) と閉じる処理の間は、得ない
    /// (この条件で、値が変わる押しと枠が付く押しがそろう)。
    pub(super) fn slider_at(&self, ctx: &egui::Context, pos: Pos2) -> Option<ShownSlider> {
        if !panels::is_base_layer_at(ctx, pos) || self.over_panel_border(pos) {
            return None;
        }
        let percent_blocked = self.modal_open() || self.flow.closing;
        self.layout
            .sliders
            .iter()
            .find(|slider| {
                slider.enabled && slider.visible.is_positive() && slider.visible.contains(pos)
            })
            .filter(|slider| !(percent_blocked && slider.target.is_percent()))
            .copied()
    }

    /// マウスのボタン `button` を `pos` で押した時点の、スライダーのフォーカス。 左ボタンでスライダーの上なら、そこへ渡し、
    /// そのスライダーを返す。 そうでなければ、スライダーにあるフォーカスを外す (入力欄などのフォーカスには触らない)。
    pub(super) fn focus_slider_by_press(
        &mut self,
        ctx: &egui::Context,
        pos: Pos2,
        button: PointerButton,
    ) -> Option<ShownSlider> {
        let pressed = self
            .slider_at(ctx, pos)
            .filter(|_| button == PointerButton::Primary);
        // 吹き出しを出しているスライダーの外を押すと、枠が外れるか移る。 同じ描画で付け直しても、吹き出しは出さない
        self.drop_track_volume_key_unless_on(pressed);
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
        pressed
    }

    /// ← / → で出した吹き出し (`track_volume_key`) があり、`slider` がそのトラックの一覧の音量でなければ、吹き出しを
    /// 捨てる。
    pub(super) fn drop_track_volume_key_unless_on(&mut self, slider: Option<ShownSlider>) {
        if let Some((track, _)) = self.track_volume_key {
            let framed = KeyedSlider::Volume {
                track,
                place: SliderPlace::TrackList,
            };
            if slider.is_none_or(|slider| slider.target != framed) {
                self.track_volume_key = None;
            }
        }
    }

    /// 枠がある間の ← / → の押下。 `plain` は修飾キーなし。 修飾キー付きは何もしない。
    pub(super) fn on_slider_arrow(&mut self, ctx: &egui::Context, increase: bool, plain: bool) {
        if plain {
            self.step_slider(ctx, increase);
        }
    }

    /// フォーカスのあるスライダーを、← / → の 1 回分 (`increase` は →) 動かす。 確認の画面、ポップアップ、トランザクション、
    /// 閉じる処理の間と、全部が隠れたか無効のスライダーでは、何もしない。 ボタンを押している間の押下は、届いた順を見る
    /// `take_input_events` が捨てる。 文字の入力欄にフォーカスがある間は、フォーカスのあるスライダーがない。
    ///
    /// 入力中の欄は先に確定する。 音量とパンは値が変わるときだけ、揺れとふらつきは基準の音符から動かした値を選んだ
    /// すべての音符に、コマンドにする (1 回が「元に戻す」の 1 回)。
    pub(super) fn step_slider(&mut self, ctx: &egui::Context, increase: bool) {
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
                if let Some(percent) = self.percent_value_mut(slider.target) {
                    *percent = step_strength(*percent, increase);
                }
            }
        }
    }

    /// `target` が補正率かタイミングの強さなら、その値。
    pub(super) fn percent_value_mut(&mut self, target: KeyedSlider) -> Option<&mut u8> {
        match target {
            KeyedSlider::CorrectionPercent => Some(&mut self.correction_percent),
            KeyedSlider::TimingPercent => Some(&mut self.timing_percent),
            KeyedSlider::Volume { .. } | KeyedSlider::Pan { .. } | KeyedSlider::Scale(_) => None,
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
