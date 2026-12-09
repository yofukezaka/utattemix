//! トラック一覧。 1 トラック 1 行 (80 px)。 行はタイムラインのレーンと同じ y に並ぶ。

use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, UiBuilder, vec2};
use vox_core::{Track, TrackRole};

use crate::viewport::{LANE_HEIGHT, RULER_HEIGHT};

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

const BACKGROUND: Color32 = Color32::from_gray(28);
const HEADER_BACKGROUND: Color32 = Color32::from_gray(38);
const ROW_SEPARATOR: Color32 = Color32::from_gray(50);
const ROW_PADDING: f32 = 8.0;

/// トラック一覧を `rect` に描く。 一番上の `RULER_HEIGHT` は時間ルーラーに合わせた空き。
/// 各行の上端の y を `row_tops` に入れる (表示の外の行も含む)。
pub fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    tracks: &[Arc<Track>],
    vertical_scroll: f64,
    row_tops: &mut Vec<f32>,
) {
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), RULER_HEIGHT as f32));
    let body = Rect::from_min_max(Pos2::new(rect.left(), header.bottom()), rect.max);
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, BACKGROUND);
    painter.rect_filled(header, 0.0, HEADER_BACKGROUND);

    let row_height = LANE_HEIGHT as f32;
    for (index, track) in tracks.iter().enumerate() {
        let top = body.top() - vertical_scroll as f32 + index as f32 * row_height;
        row_tops.push(top);
        let row = Rect::from_min_size(Pos2::new(rect.left(), top), vec2(rect.width(), row_height));
        if row.bottom() < body.top() || row.top() > body.bottom() {
            continue;
        }
        painter.with_clip_rect(body).line_segment(
            [row.left_bottom(), row.right_bottom()],
            egui::Stroke::new(1.0, ROW_SEPARATOR),
        );
        let mut row_ui = ui.new_child(
            UiBuilder::new()
                .id_salt(("track_row", index))
                .max_rect(row.shrink(ROW_PADDING)),
        );
        row_ui.set_clip_rect(body.intersect(row));
        row_ui.label(RichText::new(&track.name).strong());
        row_ui.label(role_label(track.role));
    }
}
