//! トラック一覧。 1 トラック 1 行 (展開 96 px、縮小 44 px)。 行はタイムラインのレーンと同じ y に並ぶ。

use std::sync::Arc;

use eframe::egui::{self, Color32, Label, Pos2, Rect, RichText, Sense, UiBuilder, vec2};
use vox_core::{Track, TrackId, TrackRole};

use crate::availability::SOURCE_MISSING;
use crate::lane_axis::LaneAxis;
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

/// 行の左端の役割の色の帯の幅 (px)。
pub const ROLE_STRIP_WIDTH: f32 = 4.0;

/// 表示の順の段。 小さい段ほど上に並ぶ。 オリジナル音源とオリジナルボーカルは同じ段にする。
fn display_tier(role: TrackRole) -> u8 {
    match role {
        TrackRole::Karaoke => 0,
        TrackRole::CoverVocal => 1,
        TrackRole::OriginalMix | TrackRole::OriginalVocal => 2,
    }
}

/// 表示の順のトラック。 カラオケ音源、歌ってみたボーカル、オリジナル (オリジナル音源とオリジナルボーカル) の順に
/// 並べる。 同じ段の中はドキュメントの順。 トラック一覧とレーンはこの順で描く。 入力処理は、描いたときのこの順の
/// 写し (`Layout::lane_tracks`) で、押したレーンのトラックを引く。
pub fn display_order(tracks: &[Arc<Track>]) -> Vec<Arc<Track>> {
    let mut ordered = tracks.to_vec();
    // `sort_by_key` は安定ソートなので、同じ段の中はドキュメントの順が残る
    ordered.sort_by_key(|track| display_tier(track.role));
    ordered
}

const BACKGROUND: Color32 = theme::PANEL_BACKGROUND;
const ROW_SEPARATOR: Color32 = theme::BORDER;
/// 選んでいるトラックの行の背景。
const SELECTED_BACKGROUND: Color32 = theme::SELECTED_ROW;
const ROW_PADDING: f32 = 8.0;
/// `参照切れ` の文字の色。
const MISSING_COLOR: Color32 = Color32::from_rgb(230, 120, 100);

/// トラック一覧に描くものの入力。
pub struct TrackListView<'a> {
    pub tracks: &'a [Arc<Track>],
    /// 行の縦の位置と高さ (レーンと同じもの)。
    pub lane_axis: &'a LaneAxis,
    pub selected: Option<TrackId>,
    /// トラックごとの参照切れ (ソースのファイルがない・内容が違う・読めない) かどうか。 参照切れのトラックは、
    /// 名前の横に `参照切れ` を出す。
    pub missing: &'a [bool],
}

/// トラック一覧を `rect` に描く。 一番上の `RULER_HEIGHT` は時間ルーラーに合わせた空き。
/// 各行の上端の y を `row_tops` に、各行のトラックと背景を強調表示したか (`selected` のトラックの行) を `rows` に、
/// 各行の左端の役割の色の帯を `strips` に入れる (表示の外の行も含む)。 `view.tracks` は表示の順 (`display_order`)。
/// クリックされた行のトラックを返す (境界をつかむ場所のクリックは行のクリックにしない)。
pub fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &TrackListView<'_>,
    row_tops: &mut Vec<f32>,
    rows: &mut Vec<(TrackId, bool)>,
    strips: &mut Vec<(TrackId, Color32)>,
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

    let mut clicked = None;
    for (index, track) in tracks.iter().enumerate() {
        let top = lane_axis.lane_top(index, body.top());
        let row_height = lane_axis.lane_height(index);
        row_tops.push(top);
        let highlighted = selected == Some(track.id);
        rows.push((track.id, highlighted));
        let role_color = theme::role_color(track.role);
        strips.push((track.id, role_color));
        let row = Rect::from_min_size(Pos2::new(rect.left(), top), vec2(rect.width(), row_height));
        if row.bottom() < body.top() || row.top() > body.bottom() {
            continue;
        }
        if highlighted {
            painter
                .with_clip_rect(body)
                .rect_filled(row, 0.0, SELECTED_BACKGROUND);
        }
        // 行の左端の役割の色の帯 (非表示のトラックでも描く)
        painter.with_clip_rect(body).rect_filled(
            Rect::from_min_size(row.min, vec2(ROLE_STRIP_WIDTH, row_height)),
            0.0,
            role_color,
        );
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
            theme::with_row_height(&mut row_ui, theme::TEXT_ROW_HEIGHT, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Label::new(name).selectable(false));
                    let mark = ui.add(
                        Label::new(RichText::new("参照切れ").color(MISSING_COLOR))
                            .selectable(false),
                    );
                    theme::hover_text(mark, SOURCE_MISSING);
                });
            });
        } else {
            row_ui.add(Label::new(name).selectable(false));
        }
        row_ui.add(Label::new(role_label(track.role)).selectable(false));
    }
    clicked
}

#[cfg(test)]
mod tests {
    use vox_core::{FrameCount, FrameOffset, SourceHash, TrackKey};

    use super::*;

    fn track(id: u64, role: TrackRole) -> Arc<Track> {
        Arc::new(Track {
            id: TrackId(id),
            role,
            source: SourceHash([0; 32]),
            name: String::new(),
            volume_db: 0.0,
            pan: 0.0,
            fade_in: FrameCount(0),
            fade_out: FrameCount(0),
            mute: false,
            solo: false,
            visible: true,
            offset: FrameOffset(0),
            offset_by_hand: false,
            key: TrackKey::default(),
            analysis: None,
        })
    }

    fn ids(tracks: &[Arc<Track>]) -> Vec<u64> {
        tracks.iter().map(|track| track.id.0).collect()
    }

    #[test]
    fn display_order_sorts_by_tier_and_keeps_document_order() {
        let tracks = [
            track(1, TrackRole::OriginalVocal),
            track(2, TrackRole::CoverVocal),
            track(3, TrackRole::OriginalMix),
            track(4, TrackRole::Karaoke),
            track(5, TrackRole::CoverVocal),
            track(6, TrackRole::Karaoke),
            track(7, TrackRole::OriginalVocal),
        ];
        assert_eq!(ids(&display_order(&tracks)), [4, 6, 2, 5, 1, 3, 7]);
    }

    #[test]
    fn display_order_closes_up_empty_tiers() {
        // カラオケ音源がない
        let tracks = [
            track(1, TrackRole::OriginalMix),
            track(2, TrackRole::CoverVocal),
            track(3, TrackRole::OriginalVocal),
        ];
        assert_eq!(ids(&display_order(&tracks)), [2, 1, 3]);
        // 歌ってみたボーカルがない
        let tracks = [
            track(1, TrackRole::OriginalMix),
            track(2, TrackRole::OriginalVocal),
            track(3, TrackRole::Karaoke),
        ];
        assert_eq!(ids(&display_order(&tracks)), [3, 1, 2]);
        // トラックがない
        assert_eq!(ids(&display_order(&[])), Vec::<u64>::new());
    }
}
