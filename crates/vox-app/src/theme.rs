//! 画面の配色と、トラックの役割の色と、部品の Style の補助。 ダーク基調に固定し、OS の明暗の設定には従わない。
//! 共通の部品は `widgets.rs`、別ウィンドウと確認のダイアログの枠は `window_style.rs` に置き、ここから `pub use` で出す。

use eframe::egui::{self, Color32, CornerRadius, Style, Ui, Vec2, vec2};
use vox_core::TrackRole;

/// ウィンドウの背景。
pub const WINDOW_BACKGROUND: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
/// パネルの背景 (メニューバー、ツールバー、トラック一覧、右ペイン、ステータス表示)。
pub const PANEL_BACKGROUND: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
/// タイムラインのレーンの背景。
pub const LANE_BACKGROUND: Color32 = Color32::from_rgb(0x11, 0x13, 0x18);
/// 境界線。
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
/// 文字。
pub const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEE);
/// 補足・無効の文字。
pub const WEAK_TEXT: Color32 = Color32::from_rgb(0x9A, 0xA1, 0xB2);
/// 強調。
pub const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
/// 強調の色で塗った部品の、ポインターを重ねている間の色。
pub const ACCENT_HOVERED: Color32 = Color32::from_rgb(0xFF, 0xB2, 0x6A);
/// 強調の色で塗った部品の、押している間とフォーカスがある間の色。
pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(0xE0, 0x86, 0x30);
/// 強調の色の上の文字と印。
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
/// 部品の背景の、ポインターを重ねている間の色。
pub const CONTROL_HOVERED: Color32 = Color32::from_rgb(0x32, 0x37, 0x44);
/// 部品の背景の、押している間と開いている間の色。 オフのチェックとラジオの印の色でもある。
pub const CONTROL_PRESSED: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
/// トラック一覧の選んでいる行の背景。
pub const SELECTED_ROW: Color32 = Color32::from_rgb(0x26, 0x2A, 0x34);
/// ガイドの済みの印 (手順が済んだ印の丸) の緑。
pub const DONE_GREEN: Color32 = Color32::from_rgb(0x5F, 0xD3, 0x8D);
/// 再生位置の縦線。
pub const PLAYHEAD: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// ループ範囲の帯と両端の線。 半透明にして描く。
pub const LOOP_RANGE: Color32 = Color32::from_rgb(0xFF, 0x6F, 0xB5);

/// ポインターを重ねている部品の枠線の色。
pub const HOVERED_OUTLINE: Color32 = Color32::from_rgb(0x45, 0x4B, 0x5A);

/// チェックボックスとラジオボタンの行の高さ (px)。
pub const CHECK_ROW_HEIGHT: f32 = 24.0;
/// ボタンも欄もない、文字だけの行の高さ (px)。 こうした行は、部品の最小の高さ (`interact_size.y`) に従わせず、
/// この値にする。
pub const TEXT_ROW_HEIGHT: f32 = 20.0;
/// ツールチップの文字の大きさ (px)。
pub const SMALL_TEXT_SIZE: f32 = 12.0;

pub use crate::widgets::{
    checkbox, disabled_hover_text, hover_text, primary_button, radio, text_field, truncated_label,
};
pub use crate::window_style::{DIALOG_BUTTON_GAP, show_modal, show_window};

/// `add` の間だけ、`ui` の Style を `change` で替える。 子の `Ui` を作らないので、配置と部品の識別子は変わらない。
pub fn with_style<R>(
    ui: &mut Ui,
    change: impl FnOnce(&mut Style),
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let saved = ui.style().clone();
    change(ui.style_mut());
    let result = add(ui);
    ui.set_style(saved);
    result
}

/// `add` を、部品の最小の高さ (`interact_size.y`) を `height` にした子の `Ui` で呼ぶ。
pub fn with_row_height<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = height;
        add(ui)
    })
    .inner
}

/// `style` の部品の角を、どの状態でも `radius` にする。
pub fn set_corner_radius(style: &mut Style, radius: u8) {
    let widgets = &mut style.visuals.widgets;
    for state in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.corner_radius = CornerRadius::same(radius);
    }
}

/// ガイドとダイアログのボタンの文字の周りの余白 (横 14 px・縦 6 px)。 egui の既定 (横 8 px・縦 2 px) より広い。
/// 対象のボタンだけを `with_roomy_buttons` で囲んで当てる。
pub const ROOMY_BUTTON_PADDING: Vec2 = vec2(14.0, 6.0);

/// `add` を、ボタンの余白を `ROOMY_BUTTON_PADDING` にした子の `Ui` で呼ぶ。 余白は `add` の中だけに効き、
/// 親の `Ui` と、あとに描く部品には及ばない。
pub fn with_roomy_buttons<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = ROOMY_BUTTON_PADDING;
        add(ui)
    })
    .inner
}

/// トラックの役割の色。 色は役割だけで決まる。
pub fn role_color(role: TrackRole) -> Color32 {
    match role {
        TrackRole::CoverVocal => Color32::from_rgb(0xFF, 0x9F, 0x45),
        TrackRole::Karaoke => Color32::from_rgb(0x4F, 0xD1, 0xC5),
        TrackRole::OriginalMix => Color32::from_rgb(0xB7, 0x9C, 0xFF),
        TrackRole::OriginalVocal => Color32::from_rgb(0x5B, 0xB8, 0xFF),
    }
}

/// ダーク基調の配色を egui に設定する。 egui のテーマの選択を OS に従わせず、暗い方に固定する。
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals());
}

/// ダーク基調の `Visuals`。 表にない部品 (ボタン、入力欄、選択) の色は、表の色と矛盾しない暗い値にする。
fn visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL_BACKGROUND;
    visuals.window_fill = PANEL_BACKGROUND;
    visuals.extreme_bg_color = LANE_BACKGROUND;
    visuals.faint_bg_color = Color32::from_rgb(0x18, 0x1B, 0x21);
    visuals.window_stroke.color = BORDER;
    // 文字は一律に `TEXT`。 補足・無効の文字は egui の `weak_text_color` で決まる
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(WEAK_TEXT);

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = PANEL_BACKGROUND;
    widgets.noninteractive.weak_bg_fill = PANEL_BACKGROUND;
    widgets.noninteractive.bg_stroke.color = BORDER;
    widgets.noninteractive.fg_stroke.color = WEAK_TEXT;
    widgets.inactive.bg_fill = BORDER;
    widgets.inactive.weak_bg_fill = BORDER;
    widgets.inactive.fg_stroke.color = TEXT;
    // 太字の文字 (トラック名など) は `strong_text_color` = これ。 表の文字の色にそろえる
    widgets.active.fg_stroke.color = TEXT;
    widgets.hovered.bg_fill = CONTROL_HOVERED;
    widgets.hovered.weak_bg_fill = CONTROL_HOVERED;
    widgets.hovered.bg_stroke.color = HOVERED_OUTLINE;
    for pressed in [&mut widgets.active, &mut widgets.open] {
        pressed.bg_fill = CONTROL_PRESSED;
        pressed.weak_bg_fill = CONTROL_PRESSED;
    }

    visuals.selection.bg_fill = Color32::from_rgb(0x5A, 0x3B, 0x1F);
    visuals.selection.stroke.color = ACCENT;
    visuals
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn visuals_use_the_text_colors_and_the_accent() {
        let visuals = visuals();
        assert_eq!(visuals.text_color(), Color32::from_rgb(0xE6, 0xE8, 0xEE));
        assert_eq!(
            visuals.weak_text_color(),
            Color32::from_rgb(0x9A, 0xA1, 0xB2)
        );
        assert_eq!(
            visuals.strong_text_color(),
            Color32::from_rgb(0xE6, 0xE8, 0xEE)
        );
        assert_eq!(visuals.panel_fill, Color32::from_rgb(0x1C, 0x1F, 0x26));
        assert_eq!(visuals.window_fill, Color32::from_rgb(0x1C, 0x1F, 0x26));
        assert_eq!(
            visuals.extreme_bg_color,
            Color32::from_rgb(0x11, 0x13, 0x18)
        );
        assert_eq!(
            visuals.window_stroke.color,
            Color32::from_rgb(0x2A, 0x2F, 0x3A)
        );
        assert_eq!(
            visuals.selection.stroke.color,
            Color32::from_rgb(0xFF, 0x9F, 0x45)
        );
        assert_eq!(
            visuals.selection.bg_fill,
            Color32::from_rgb(0x5A, 0x3B, 0x1F)
        );
    }

    #[test]
    fn c2_role_colors_are_the_fixed_values_and_distinct() {
        assert_eq!(
            role_color(TrackRole::CoverVocal),
            Color32::from_rgb(0xFF, 0x9F, 0x45)
        );
        assert_eq!(
            role_color(TrackRole::Karaoke),
            Color32::from_rgb(0x4F, 0xD1, 0xC5)
        );
        assert_eq!(
            role_color(TrackRole::OriginalMix),
            Color32::from_rgb(0xB7, 0x9C, 0xFF)
        );
        assert_eq!(
            role_color(TrackRole::OriginalVocal),
            Color32::from_rgb(0x5B, 0xB8, 0xFF)
        );
        let distinct: HashSet<Color32> = [
            TrackRole::CoverVocal,
            TrackRole::Karaoke,
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
        ]
        .into_iter()
        .map(role_color)
        .collect();
        assert_eq!(distinct.len(), 4);
    }
}
