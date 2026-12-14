//! 「詳細」の「自動補正」の欄 (f062)。 補正率のスライダーと、選んだ音符への 2 つの操作のボタンを置く。
//!
//! スライダーは UI 状態の値 (`u8`。 %) を直接書き換え、コマンドを出さない (履歴に積まない)。 f054 の揺れ・ふらつきの
//! スライダー (`scale_slider`) は 0〜200% 固定で `NoteScaleKind` の文言が決まっているため使わない。

use eframe::egui::{
    Align, Button, Layout, Rect, RichText, Slider, Stroke, TextStyle, Ui, UiBuilder, vec2,
};

use crate::theme;

/// 欄の高さ (px)。 区切りの線、上下の余白、見出し、補正率の行、ボタン 2 つ (上から下に 1 つずつ。 行の間隔 6 px) が入る大きさ。
pub const AUTO_CORRECTION_SECTION_HEIGHT: f32 = 112.0;
/// 欄の内側の余白 (px)。 「音符」の欄とそろえる。
const PADDING: f32 = 8.0;
/// スライダーの幅の下限 (px)。
const MIN_SLIDER_WIDTH: f32 = 40.0;

/// 欄の操作の結果。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AutoCorrectionOutput {
    /// `選択中の音符を補正` が押された。
    pub apply: bool,
    /// `選択中の音符の補正を消す` が押された。
    pub clear: bool,
}

/// 「自動補正」の欄を `rect` に描く。 背景は `rect` の全体に塗り、上端に区切りの線を引く。 見出し「自動補正」の下に、補正率の行
/// (文字、スライダー、値の `<整数>%`) と、2 つのボタンを置く。 スライダーは `percent` を 0〜100 の整数で読み書きする。
/// ボタンは `can_apply`・`can_clear` が偽なら無効で、押されたかを返す。
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    percent: &mut u8,
    can_apply: bool,
    can_clear: bool,
) -> AutoCorrectionOutput {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, theme::PANEL_BACKGROUND);
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0, theme::BORDER),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt("auto_correction_section")
            .max_rect(rect.shrink(PADDING))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(6.0, 6.0);
    child.label(RichText::new("自動補正").strong());
    child.horizontal(|row| {
        row.label("補正率");
        // 値の文字 (最大は `100%`) の分を残して、スライダーを行の残りいっぱいにする
        let font = TextStyle::Body.resolve(row.style());
        let value_width = row
            .painter()
            .layout_no_wrap("100%".to_owned(), font, theme::TEXT)
            .size()
            .x;
        let width = row.available_width() - value_width - row.spacing().item_spacing.x;
        row.spacing_mut().slider_width = width.max(MIN_SLIDER_WIDTH);
        row.add(Slider::new(percent, 0..=100).step_by(1.0).show_value(false))
            .accessible_name("補正率");
        row.label(format!("{percent}%"));
    });
    let apply = child
        .add_enabled(can_apply, Button::new("選択中の音符を補正"))
        .clicked();
    let clear = child
        .add_enabled(can_clear, Button::new("選択中の音符の補正を消す"))
        .clicked();
    AutoCorrectionOutput { apply, clear }
}
