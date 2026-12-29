//! 補正率とタイミングの強さ (0〜100 %) を、左のボタンで押して動かす操作 (design doc の `### 値と吸い付き`・
//! `### 押しを受ける範囲と、終わる時`)。 部品 (`slider::percent_slider`) は描くことと読み上げの操作だけを受け持ち、
//! ポインターの値は、入力処理 (`app/input.rs`) が押し・動き・離しを届いた順にここへ渡して決める。
//! 値は UI の状態なので、コマンドを出さず、「元に戻す」の対象にしない。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use eframe::egui::{self, Pos2};

use super::VoxApp;
use super::slider_focus::{KeyedSlider, ShownSlider};
use crate::slider::percent_at;

/// 補正率かタイミングの強さを、左のボタンで押している間の状態。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PercentPress {
    /// 押したスライダー (`CorrectionPercent` か `TimingPercent`)。
    target: KeyedSlider,
    /// 押した時点の、値が最小・最大になる x (隠れた部分で切る前)。
    x0: f32,
    x1: f32,
    /// 最後に値を当てた x と Alt。
    x: f32,
    alt: bool,
}

impl VoxApp {
    /// `slider` が 2 本のどちらかなら、押しを始めて、押した位置の値にする。 ほかのスライダーなら何もしない。
    pub(super) fn begin_percent_press(
        &mut self,
        ctx: &egui::Context,
        slider: ShownSlider,
        pos: Pos2,
        alt: bool,
    ) {
        if !slider.target.is_percent() {
            return;
        }
        self.percent_press = Some(PercentPress {
            target: slider.target,
            x0: slider.x0,
            x1: slider.x1,
            x: pos.x,
            alt,
        });
        self.apply_percent_press(ctx);
    }

    /// 押していれば、`pos` の値にする。
    pub(super) fn move_percent_press(&mut self, ctx: &egui::Context, pos: Pos2, alt: bool) {
        if let Some(press) = &mut self.percent_press {
            (press.x, press.alt) = (pos.x, alt);
            self.apply_percent_press(ctx);
        }
    }

    /// 押していれば、離した位置の値にして終える。
    pub(super) fn release_percent_press(&mut self, ctx: &egui::Context, pos: Pos2, alt: bool) {
        self.move_percent_press(ctx, pos, alt);
        self.end_percent_press();
    }

    /// 押していれば、今の値のまま終える。
    pub(super) fn end_percent_press(&mut self) {
        self.percent_press = None;
    }

    /// 押している間に Alt が変わっていれば、最後の位置で値を決め直す。
    pub(super) fn reapply_percent_snap(&mut self, ctx: &egui::Context) {
        let alt = ctx.input(|input| input.modifiers.alt);
        if let Some(press) = &mut self.percent_press
            && press.alt != alt
        {
            press.alt = alt;
            self.apply_percent_press(ctx);
        }
    }

    /// 描画の後に、押しているスライダーをこの描画で置かなかったか、無効なら終える (「ガイド」への切り替え、右ペインを
    /// 隠した場合など)。
    pub(super) fn review_percent_press(&mut self) {
        let Some(press) = self.percent_press else {
            return;
        };
        let usable = self
            .layout
            .sliders
            .iter()
            .any(|slider| slider.target == press.target && slider.enabled);
        if !usable {
            self.end_percent_press();
        }
    }

    /// 押しているスライダーの値を、覚えている x と Alt の値にする。
    fn apply_percent_press(&mut self, ctx: &egui::Context) {
        let Some(press) = self.percent_press else {
            return;
        };
        let aim_radius = ctx.input(|input| input.aim_radius());
        if let Some(percent) = self.percent_value_mut(press.target) {
            *percent = percent_at(press.x, press.x0, press.x1, aim_radius, press.alt);
        }
    }
}
