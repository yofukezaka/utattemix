//! 「詳細」の「自動補正」の欄 (f062、f141)。 補正率のスライダー、自動補正の細かさの選択、タイミングの強さのスライダーと、
//! 選んだ音符への 2 つの操作のボタンを置く。 2 つのボタンは、欄の幅に入れば 1 行に並べ、入らなければ上下に置く。
//! 欄の高さと並べ方は、同じ判定 (`buttons_fit_in_one_row`) で決める。
//!
//! 選択とスライダーの値は UI 状態 (割合は `u8` の %) で、コマンドを出さない (履歴に積まない)。 選択は値を直接書き換える。
//! スライダーの値は、ポインターと ← / → ではアプリの入力処理が、読み上げの操作では部品が書き換える。
//! f054 の揺れ・ふらつきのスライダー (`scale_slider`) は 0〜200% 固定で `NoteScaleKind` の文言が決まっているため使わない。

use eframe::egui::{
    Align, Button, Id, Layout, Rect, RichText, Stroke, TextStyle, TextWrapMode, Ui, UiBuilder,
    WidgetText, vec2,
};
use vox_core::BeatResolution;

use crate::availability::Availability;
use crate::slider::{SLIDER_HEIGHT, SliderLayout, percent_layout, percent_slider};
use crate::theme;
use crate::toolbar::list_select;

/// ボタンが 1 行のときの欄の高さ (px)。 区切りの線と上下の余白 (8 px ずつ)、見出し (19 px)、補正率とタイミングの強さの
/// 行 (24 px)、細かさの行 (32 px)、ボタンの行 (32 px) が、行の間隔 6 px で入る大きさ。
const ONE_ROW_HEIGHT: f32 = 171.0;
/// ボタンが上下 2 段のときの欄の高さ (px)。 1 行の高さに、ボタン 1 つ (32 px) と行の間隔 6 px を足した大きさ。
const TWO_ROWS_HEIGHT: f32 = 209.0;
/// 項目の間 (px)。 行の間と、1 行に並ぶ部品の間の両方。
const ITEM_GAP: f32 = 6.0;
/// 欄の内側の余白 (px)。 「音符」の欄とそろえる。
const PADDING: f32 = 8.0;
/// スライダーの幅の下限 (px)。 右ペインが最小の幅 (200 px) のとき、`タイミングの強さ` の行 (名前が長い) が欄に収まる値。
const MIN_SLIDER_WIDTH: f32 = 32.0;
/// 選んだ音符への 2 つの操作のボタンの名前。
const APPLY_LABEL: &str = "選択を補正";
const CLEAR_LABEL: &str = "選択の補正を消す";
/// 細かさの行の名前と、選択の部品の読み上げの名前。
const RESOLUTION_NAME: &str = "細かさ";
/// タイミングの強さの欄の名前。
const TIMING_STRENGTH_NAME: &str = "タイミングの強さ";
/// タイミングの強さの説明。 「詳細」とガイドの ①-3 で出す。
pub(crate) const TIMING_STRENGTH_HINT: &str = "音符をどれだけ拍に近づけるかを指定します";
/// 細かさの選択の説明の吹き出し。
const RESOLUTION_TOOLTIP: &str = "歌を合わせる拍の細かさです。自動では、曲全体の歌い方から決めます。3 連の曲では、8分3連か16分3連を選んでください";

/// 細かさの項目の文言。
fn resolution_text(resolution: BeatResolution) -> &'static str {
    match resolution {
        BeatResolution::Auto => "自動",
        BeatResolution::Quarter => "4分",
        BeatResolution::Eighth => "8分",
        BeatResolution::EighthTriplet => "8分3連",
        BeatResolution::Sixteenth => "16分",
        BeatResolution::SixteenthTriplet => "16分3連",
    }
}

/// 欄の操作の結果。
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct AutoCorrectionOutput {
    /// `選択を補正` が押された。
    pub apply: bool,
    /// `選択の補正を消す` が押された。
    pub clear: bool,
    /// 描いた補正率とタイミングの強さのスライダー (欄の見えている部分に切ってある)。
    pub sliders: Option<[SliderLayout; 2]>,
}

/// 2 つのボタンが、幅 `section_width` の欄の内側に 1 行で入るか。 名前を折り返さずに組んだ幅に、ボタンの左右の余白と、
/// 間の `ITEM_GAP` を足して比べる。
pub fn buttons_fit_in_one_row(ui: &Ui, section_width: f32) -> bool {
    let button_width = |label: &str| {
        let text = WidgetText::from(label).into_galley(
            ui,
            Some(TextWrapMode::Extend),
            f32::INFINITY,
            TextStyle::Button,
        );
        text.size().x + 2.0 * ui.spacing().button_padding.x
    };
    button_width(APPLY_LABEL) + ITEM_GAP + button_width(CLEAR_LABEL)
        <= section_width - 2.0 * PADDING
}

/// 幅 `section_width` の欄の高さ (px)。
pub fn section_height(ui: &Ui, section_width: f32) -> f32 {
    if buttons_fit_in_one_row(ui, section_width) {
        ONE_ROW_HEIGHT
    } else {
        TWO_ROWS_HEIGHT
    }
}

/// 「自動補正」の欄を `rect` に描く。 背景は `rect` の全体に塗り、上端に区切りの線を引く。 見出し「自動補正」の下に、補正率の行
/// (文字、スライダー、値の `<整数>%`)、細かさの行 (文字と、一覧から 1 つを選ぶ部品)、タイミングの強さの行 (補正率の行と同じ
/// 形) と、2 つのボタンを置く。 ボタンは `選択を補正`、`選択の補正を消す` の順で、`buttons_fit_in_one_row` なら左から
/// 1 行に、そうでなければ上から 1 つずつ並べる。 スライダーは `percent`・`timing_percent` を 0〜100 の整数で、選択は
/// `resolution` を読み書きする。 ボタンは `apply_availability`・`clear_availability` が押せなければ無効で、押されたかを返す。
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    percent: &mut u8,
    resolution: &mut BeatResolution,
    timing_percent: &mut u8,
    apply_availability: Availability,
    clear_availability: Availability,
) -> AutoCorrectionOutput {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, theme::PANEL_BACKGROUND);
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0, theme::BORDER),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .scope_id(Id::unique("auto_correction_section"))
            .max_rect(rect.shrink(PADDING))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(ITEM_GAP, ITEM_GAP);
    child.label(RichText::new("自動補正").strong());
    let correction = show_percent_row(&mut child, "補正率", percent, None);
    child.horizontal(|row| {
        row.label(RESOLUTION_NAME);
        let items = BeatResolution::ALL.map(|item| (item, resolution_text(item)));
        let (chosen, response) =
            list_select(row, "correction_resolution_select", *resolution, &items);
        theme::hover_text(response, RESOLUTION_TOOLTIP).accessible_name(RESOLUTION_NAME);
        if let Some(chosen) = chosen {
            *resolution = chosen;
        }
    });
    let timing = show_percent_row(
        &mut child,
        TIMING_STRENGTH_NAME,
        timing_percent,
        Some(TIMING_STRENGTH_HINT),
    );
    let buttons = |ui: &mut Ui| AutoCorrectionOutput {
        apply: show_button(ui, APPLY_LABEL, apply_availability),
        clear: show_button(ui, CLEAR_LABEL, clear_availability),
        sliders: Some([correction, timing]),
    };
    if buttons_fit_in_one_row(ui, rect.width()) {
        child.horizontal(buttons).inner
    } else {
        buttons(&mut child)
    }
}

/// 欄のボタン 1 つを描き、押されたかを返す。
fn show_button(ui: &mut Ui, label: &str, availability: Availability) -> bool {
    let response = ui.add_enabled(availability.enabled(), Button::new(label));
    theme::hints(response, None, availability.reason()).clicked()
}

/// 文字 `name`、0〜100 % のスライダー (読み上げの名前も `name`)、値の `<整数>%` の 1 行。 `description` があれば、
/// 名前とスライダーのホバーで出す。 描いたスライダーの位置を、欄の見えている部分に切って返す。
fn show_percent_row(
    ui: &mut Ui,
    name: &str,
    percent: &mut u8,
    description: Option<&str>,
) -> SliderLayout {
    // 行の高さをスライダーにそろえて、名前と値も行の縦の中央に置く
    theme::with_row_height(ui, SLIDER_HEIGHT, |ui| {
        ui.horizontal(|row| {
            let label = row.label(name);
            theme::hints(label, description, None);
            // 値の文字 (最大は `100%`) の分を残して、スライダーを行の残りいっぱいにする
            let font = TextStyle::Body.resolve(row.style());
            let value_width = row
                .painter()
                .layout_no_wrap("100%".to_owned(), font, theme::TEXT)
                .size()
                .x;
            let width = row.available_width() - value_width - row.spacing().item_spacing.x;
            let slider = percent_slider(row, width.max(MIN_SLIDER_WIDTH), percent, name);
            let layout = percent_layout(&slider).clipped(row.clip_rect());
            theme::hints(slider, description, None);
            row.label(format!("{percent}%"));
            layout
        })
        .inner
    })
}
