//! 「詳細」の「音符」の欄。 選択に結びつかない音符の編集の設定 (半音スナップと拍への吸い付きと合わせる単位) と、選んだ音符の揺れ・ふらつきの
//! 量のスライダー (f054)、ピッチカーブの描き直しの切り替え「カーブを描く」(f055)、発音位置の修正の切り替え
//! 「発音位置を直す」(f123) を置く。

use eframe::egui::{Align, Label, Layout, Rect, RichText, Stroke, Ui, UiBuilder, vec2};
use vox_core::{NoteScaleKind, SnapUnit};

use crate::scale_slider::show_scale_slider;
use crate::slider::SliderLayout;
use crate::theme;
use crate::toolbar::list_select;

/// 欄の高さ (px)。 区切りの線、上下の余白、見出し、チェックボックス 4 つ (1 行 24 px)、合わせる単位の 1 行、
/// スライダー 2 行 (1 行 24 px) が、行の間隔 6 px で入る大きさ。
pub const NOTE_SECTION_HEIGHT: f32 = 253.0;
/// 欄の内側の余白 (px)。 インスペクターの余白とそろえる。
const PADDING: f32 = 8.0;
/// 合わせる単位の行の名前と、選択の部品の読み上げの名前。
const SNAP_UNIT_NAME: &str = "合わせる単位";

/// 合わせる単位の項目の文言。
fn snap_unit_text(unit: SnapUnit) -> &'static str {
    match unit {
        SnapUnit::Quarter => "4分",
        SnapUnit::Eighth => "8分",
        SnapUnit::EighthTriplet => "8分3連",
        SnapUnit::Sixteenth => "16分",
        SnapUnit::SixteenthTriplet => "16分3連",
        SnapUnit::ThirtySecond => "32分",
    }
}

/// 合わせる単位の 1 行 (文字 `合わせる単位` と、一覧から 1 つを選ぶ部品) を描き、選ばれた単位を `unit` に書く。
/// 「詳細」の「音符」の欄とガイドの ①-4 の、「拍に合わせる」のすぐ下に置く。 部品は、いつも選んだ単位を示す。
/// `wrap` なら、部品が横に入らないときに次の行に置く (高さの決まった「音符」の欄では折り返さない)。
pub(crate) fn show_snap_unit_row(ui: &mut Ui, unit: &mut SnapUnit, wrap: bool) {
    let items = SnapUnit::ALL.map(|unit| (unit, snap_unit_text(unit)));
    let layout = if wrap {
        Layout::left_to_right(Align::Center).with_main_wrap(true)
    } else {
        Layout::left_to_right(Align::Center)
    };
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.add(Label::new(RichText::new(SNAP_UNIT_NAME).color(theme::TEXT)).selectable(false));
        let (chosen, response) = list_select(ui, "snap_unit_select", *unit, &items);
        response.accessible_name(SNAP_UNIT_NAME);
        if let Some(chosen) = chosen {
            *unit = chosen;
        }
    });
}

/// 揺れとふらつきのスライダーに出す値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScaleView {
    /// 倍率を変える音符を選んでいるか。 偽なら、スライダーは無効。
    pub enabled: bool,
    /// 揺れの値 (整数の %)。
    pub modulation_percent: u32,
    /// ふらつきの値 (整数の %)。
    pub drift_percent: u32,
}

/// 描いた 2 つのスライダーの当たり判定。 欄の見えている部分に切ってあり、見えなければ `None`。
#[derive(Debug, Default, Clone, Copy)]
pub struct ScaleSliders {
    pub modulation: Option<SliderLayout>,
    pub drift: Option<SliderLayout>,
}

/// 「音符」の欄を `rect` に描く。 上端に区切りの線を引き、見出し「音符」と、チェックボックス「半音に合わせる」
/// (`snap_to_semitone` を読み書きする)、チェックボックス「拍に合わせる」(`snap_to_beat` を読み書きする)、合わせる単位の行
/// (`snap_unit` を読み書きする)、揺れとふらつきのスライダー (`scales` の値を出す)、チェックボックス「カーブを描く」
/// (`draw_curve` を読み書きする。 `draw_curve_enabled` が偽なら無効)、チェックボックス「発音位置を直す」(`edit_onsets` を
/// 読み書きする。 `edit_onsets_enabled` が偽なら無効) を並べる。 「カーブを描く」と「発音位置を直す」は、どちらかを押して ON にしたら、
/// もう一方を OFF にする。
/// 背景は `rect` の全体に塗る。 スライダーの当たり判定は、欄の外に切れた部分を除いて返す
/// (低い窓で欄が切れたとき、見えないスライダーを押しても動かさず、下の部品に重ならないようにする)。
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    snap_to_semitone: &mut bool,
    snap_to_beat: &mut bool,
    snap_unit: &mut SnapUnit,
    draw_curve: &mut bool,
    draw_curve_enabled: bool,
    edit_onsets: &mut bool,
    edit_onsets_enabled: bool,
    scales: &ScaleView,
) -> ScaleSliders {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, theme::PANEL_BACKGROUND);
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0, theme::BORDER),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt("note_section")
            .max_rect(rect.shrink(PADDING))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(6.0, 6.0);
    child.label(RichText::new("音符").strong());
    theme::checkbox(&mut child, snap_to_semitone, "半音に合わせる", true);
    theme::checkbox(&mut child, snap_to_beat, "拍に合わせる", true);
    show_snap_unit_row(&mut child, snap_unit, false);
    let width = child.available_width();
    let modulation = show_scale_slider(
        &mut child,
        width,
        NoteScaleKind::Modulation,
        scales.modulation_percent,
        scales.enabled,
        true,
    );
    let drift = show_scale_slider(
        &mut child,
        width,
        NoteScaleKind::Drift,
        scales.drift_percent,
        scales.enabled,
        true,
    );
    let draw_response = theme::checkbox(&mut child, draw_curve, "カーブを描く", draw_curve_enabled);
    if draw_response.changed() && *draw_curve {
        *edit_onsets = false;
    }
    let onset_response = theme::checkbox(
        &mut child,
        edit_onsets,
        "発音位置を直す",
        edit_onsets_enabled,
    );
    if onset_response.changed() && *edit_onsets {
        *draw_curve = false;
    }
    ScaleSliders {
        modulation: visible_part(modulation, rect),
        drift: visible_part(drift, rect),
    }
}

/// `slider` の当たり判定を、見える範囲 `visible` に切る。 見える部分がなければ `None`。
pub(crate) fn visible_part(slider: SliderLayout, visible: Rect) -> Option<SliderLayout> {
    let clipped = slider.rect.intersect(visible);
    (clipped.width() > 0.0 && clipped.height() > 0.0).then_some(SliderLayout {
        rect: clipped,
        ..slider
    })
}
