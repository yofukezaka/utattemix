//! 「詳細」の「音符」の欄。 選択に結びつかない音符の編集の設定 (半音スナップと拍への吸い付きと合わせる単位) と、選んだ音符の揺れ・ふらつきの
//! 量のスライダー (f054)、ピッチカーブの描き直しの切り替え「カーブを描く」(f055)、発音位置の修正の切り替え
//! 「発音位置を直す」(f123) を置く。

use eframe::egui::{Align, Id, Label, Layout, Rect, RichText, Stroke, Ui, UiBuilder, vec2};
use vox_core::{NoteScaleKind, SnapUnit};

use crate::availability::Availability;
use crate::scale_slider::show_scale_slider;
use crate::slider::SliderLayout;
use crate::theme;
use crate::toolbar::list_select;

/// 欄の高さ (px)。 区切りの線と上下の余白 (8 px ずつ)、見出し (19 px)、チェックボックス 4 つ (1 行 24 px)、合わせる単位の
/// 1 行 (32 px)、スライダー 2 行 (1 行 24 px) が、行の間隔 6 px で入る大きさ。
pub const NOTE_SECTION_HEIGHT: f32 = 253.0;
/// 欄の内側の余白 (px)。 インスペクターの余白とそろえる。
const PADDING: f32 = 8.0;
/// 合わせる単位の行の名前と、選択の部品の読み上げの名前。
const SNAP_UNIT_NAME: &str = "合わせる単位";
/// 「拍に合わせる」の説明。 「詳細」とガイドの ①-4 で出す。
pub(crate) const SNAP_TO_BEAT_HINT: &str = "音符を左右に動かすとき、拍の線に吸い付くようにします";
/// 合わせる単位の説明。
const SNAP_UNIT_HINT: &str =
    "音符を手で動かすときに吸い付く線の細かさです。 自動補正には使いません";
/// 「発音位置を直す」の説明。
const EDIT_ONSETS_HINT: &str = "音符の始まりの位置がずれているとき、縦の線を動かして直します";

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
    let row = |ui: &mut Ui| {
        let name =
            ui.add(Label::new(RichText::new(SNAP_UNIT_NAME).color(theme::TEXT)).selectable(false));
        theme::hover_text(name, SNAP_UNIT_HINT);
        let (chosen, response) = list_select(ui, "snap_unit_select", *unit, &items);
        // 名前を先に付ける。 名前のない部品に吹き出しを付けると、egui が吹き出しの文を読み上げの名前にする
        theme::hover_text(response.accessible_name(SNAP_UNIT_NAME), SNAP_UNIT_HINT);
        if let Some(chosen) = chosen {
            *unit = chosen;
        }
    };
    if wrap {
        ui.horizontal_wrapped(row);
    } else {
        ui.horizontal(row);
    }
}

/// 揺れとふらつきのスライダーに出す値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScaleView {
    /// スライダーを使えるか (倍率を変える音符を選んでいれば使える) と、使えないときの理由。
    pub availability: Availability,
    /// 揺れの値 (整数の %)。
    pub modulation_percent: u32,
    /// ふらつきの値 (整数の %)。
    pub drift_percent: u32,
}

/// 描いた 2 つのスライダー。
#[derive(Debug, Default, Clone, Copy)]
pub struct ScaleSliders {
    /// 揺れの当たり判定。 欄の見えている部分に切ってあり、見えなければ `None`。
    pub modulation: Option<SliderLayout>,
    /// ふらつきの当たり判定 (揺れと同じ)。
    pub drift: Option<SliderLayout>,
    /// 描いた揺れとふらつきのスライダー (欄の見えている部分に切ってあり、全部が隠れていても含む)。
    pub drawn: Option<[SliderLayout; 2]>,
}

/// 「音符」の欄を `rect` に描く。 上端に区切りの線を引き、見出し「音符」と、チェックボックス「半音に合わせる」
/// (`snap_to_semitone` を読み書きする)、チェックボックス「拍に合わせる」(`snap_to_beat` を読み書きする)、合わせる単位の行
/// (`snap_unit` を読み書きする)、揺れとふらつきのスライダー (`scales` の値を出す)、チェックボックス「カーブを描く」
/// (`draw_curve` を読み書きする。 `draw_curve_availability` が押せなければ無効)、チェックボックス「発音位置を直す」
/// (`edit_onsets` を読み書きする。 `edit_onsets_availability` が押せなければ無効) を並べる。 「カーブを描く」と「発音位置を直す」は、どちらかを押して ON にしたら、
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
    draw_curve_availability: Availability,
    edit_onsets: &mut bool,
    edit_onsets_availability: Availability,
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
            .scope_id(Id::unique("note_section"))
            .max_rect(rect.shrink(PADDING))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(6.0, 6.0);
    child.label(RichText::new("音符").strong());
    theme::checkbox(&mut child, snap_to_semitone, "半音に合わせる", true);
    let beat_response = theme::checkbox(&mut child, snap_to_beat, "拍に合わせる", true);
    theme::hover_text(beat_response, SNAP_TO_BEAT_HINT);
    show_snap_unit_row(&mut child, snap_unit, false);
    let width = child.available_width();
    let modulation = show_scale_slider(
        &mut child,
        width,
        NoteScaleKind::Modulation,
        scales.modulation_percent,
        scales.availability,
        true,
    );
    let drift = show_scale_slider(
        &mut child,
        width,
        NoteScaleKind::Drift,
        scales.drift_percent,
        scales.availability,
        true,
    );
    let draw_response = theme::checkbox(
        &mut child,
        draw_curve,
        "カーブを描く",
        draw_curve_availability.enabled(),
    );
    let draw_response = theme::hints(draw_response, None, draw_curve_availability.reason());
    if draw_response.changed() && *draw_curve {
        *edit_onsets = false;
    }
    let onset_response = theme::checkbox(
        &mut child,
        edit_onsets,
        "発音位置を直す",
        edit_onsets_availability.enabled(),
    );
    let onset_response = theme::hints(
        onset_response,
        Some(EDIT_ONSETS_HINT),
        edit_onsets_availability.reason(),
    );
    if onset_response.changed() && *edit_onsets {
        *draw_curve = false;
    }
    ScaleSliders {
        modulation: visible_part(modulation, rect),
        drift: visible_part(drift, rect),
        drawn: Some([modulation.clipped(rect), drift.clipped(rect)]),
    }
}

/// `slider` の当たり判定を、見える範囲 `visible` に切る。 見える部分がなければ `None`。
pub(crate) fn visible_part(slider: SliderLayout, visible: Rect) -> Option<SliderLayout> {
    let clipped = slider.clipped(visible);
    (clipped.rect.width() > 0.0 && clipped.rect.height() > 0.0).then_some(clipped)
}
