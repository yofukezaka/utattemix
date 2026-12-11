//! トラック一覧。 1 トラック 1 行 (80 px)。 行はタイムラインのレーンと同じ y に並ぶ。

use std::sync::Arc;

use eframe::egui::{self, Color32, Label, Pos2, Rect, RichText, Sense, UiBuilder, vec2};
use vox_core::{Track, TrackId, TrackRole};

use crate::lane_axis::{LANE_HEIGHT, LaneAxis};
use crate::panels::HANDLE_WIDTH;
use crate::theme;
use crate::time_axis::RULER_HEIGHT;

/// 役割の表示名 (メニューの項目と一覧の行で同じ文言を使う)。
pub const ROLE_LABELS: [(&str, TrackRole); 4] = [
    ("カラオケ音源", TrackRole::Karaoke),
    ("オリジナル音源", TrackRole::OriginalMix),
    ("オリジナルボーカル", TrackRole::OriginalVocal),
    ("歌ってみたボーカル", TrackRole::CoverVocal),
];

/// 役割の表示名。
pub fn role_label(role: TrackRole) -> &'static str {
    ROLE_LABELS
        .iter()
        .find(|(_, candidate)| *candidate == role)
        .map_or("", |(label, _)| label)
}

const BACKGROUND: Color32 = theme::PANEL_BACKGROUND;
const HEADER_BACKGROUND: Color32 = theme::PANEL_BACKGROUND;
const ROW_SEPARATOR: Color32 = theme::BORDER;
/// 選んでいるトラックの行の背景。
const SELECTED_BACKGROUND: Color32 = theme::SELECTED_ROW;
const ROW_PADDING: f32 = 8.0;
/// `参照切れ` の文字の色。
const MISSING_COLOR: Color32 = Color32::from_rgb(230, 120, 100);

/// トラック一覧に描くものの入力。
pub struct TrackListView<'a> {
    pub tracks: &'a [Arc<Track>],
    /// 行の縦の位置 (レーンと同じ縦スクロール量)。
    pub lane_axis: LaneAxis,
    pub selected: Option<TrackId>,
    /// トラックごとの参照切れ (ソースのファイルがない・内容が違う・読めない) かどうか。 参照切れのトラックは、
    /// 名前の横に `参照切れ` を出す。
    pub missing: &'a [bool],
}

/// トラック一覧を `rect` に描く。 一番上の `RULER_HEIGHT` は時間ルーラーに合わせた空き。
/// 各行の上端の y を `row_tops` に、各行のトラックと背景を強調表示したか (`selected` のトラックの行) を `rows` に
/// 入れる (表示の外の行も含む)。
/// クリックされた行のトラックを返す (境界をつかむ場所のクリックは行のクリックにしない)。
pub fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &TrackListView<'_>,
    row_tops: &mut Vec<f32>,
    rows: &mut Vec<(TrackId, bool)>,
) -> Option<TrackId> {
    let TrackListView {
        tracks,
        lane_axis,
        selected,
        missing,
    } = *view;
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), RULER_HEIGHT as f32));
    let body = Rect::from_min_max(Pos2::new(rect.left(), header.bottom()), rect.max);
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, BACKGROUND);
    painter.rect_filled(header, 0.0, HEADER_BACKGROUND);

    let mut clicked = None;
    let row_height = LANE_HEIGHT as f32;
    for (index, track) in tracks.iter().enumerate() {
        let top = lane_axis.lane_top(index, body.top());
        row_tops.push(top);
        let highlighted = selected == Some(track.id);
        rows.push((track.id, highlighted));
        let row = Rect::from_min_size(Pos2::new(rect.left(), top), vec2(rect.width(), row_height));
        if row.bottom() < body.top() || row.top() > body.bottom() {
            continue;
        }
        if highlighted {
            painter
                .with_clip_rect(body)
                .rect_filled(row, 0.0, SELECTED_BACKGROUND);
        }
        painter.with_clip_rect(body).line_segment(
            [row.left_bottom(), row.right_bottom()],
            egui::Stroke::new(1.0, ROW_SEPARATOR),
        );
        // 境界をつかむ場所 (右端) と、ヘッダーに重なる部分は、行のクリックにしない
        let hit = Rect::from_min_max(
            Pos2::new(row.left(), row.top().max(body.top())),
            Pos2::new(row.right() - HANDLE_WIDTH, row.bottom().min(body.bottom())),
        );
        if hit.is_positive() {
            let response = ui.interact(
                hit,
                ui.scope_id().with(("track_row", track.id.0)),
                Sense::click(),
            );
            if response.clicked() {
                clicked = Some(track.id);
            }
        }
        let mut row_ui = ui.new_child(
            UiBuilder::new()
                .id_salt(("track_row", index))
                .max_rect(row.shrink(ROW_PADDING)),
        );
        row_ui.set_clip_rect(body.intersect(row));
        let mut name = RichText::new(&track.name).strong();
        if !track.visible {
            // 非表示のトラックは、名前を薄く表示する (行は残す)
            name = name.color(ui.visuals().weak_text_color());
        }
        if missing.get(index).copied().unwrap_or(false) {
            row_ui.horizontal(|ui| {
                ui.add(Label::new(name).selectable(false));
                ui.add(
                    Label::new(RichText::new("参照切れ").color(MISSING_COLOR)).selectable(false),
                );
            });
        } else {
            row_ui.add(Label::new(name).selectable(false));
        }
        row_ui.add(Label::new(role_label(track.role)).selectable(false));
    }
    clicked
}
