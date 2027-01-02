//! トラック一覧。 1 トラック 1 行 (展開 96 px、縮小 44 px)。 行はタイムラインのレーンと同じ y に並ぶ。
//! 行は、最上段 (縮小と展開の切り替えと、種類の表記)、トラック名、`MUTE` と `SOLO`、音量スライダーの段からなる
//! (縮小した行は上の 2 つ)。 音量スライダーは描くだけで、押す・動かすは入力処理が扱う。
//! 行の全体のクリックの範囲を先に置き、部品をその上に重ねるので、部品のすき間のクリックは行に届く。

use std::sync::Arc;

use eframe::egui::{
    self, Align, Color32, Label, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    UiBuilder, WidgetInfo, accesskit, pos2, vec2,
};
use vox_core::{Track, TrackId, TrackRole};

use crate::inspector::ratio_of_volume;
use crate::lane_axis::{COLLAPSED_LANE_HEIGHT, LaneAxis};
use crate::panels::HANDLE_WIDTH;
use crate::slider::{KNOB_RADIUS, SLIDER_HEIGHT, SliderLayout, draw_slider, knob_x};
use crate::theme;
use crate::time_axis::RULER_HEIGHT;

/// 役割の表示名 (メニューの項目に使う。 一覧の行の表記は `kind_labels`)。 オリジナルカラオケは読み込みの項目がない。
pub const ROLE_LABELS: [(&str, TrackRole); 5] = [
    ("カラオケ音源", TrackRole::Karaoke),
    ("オリジナル音源", TrackRole::OriginalMix),
    ("オリジナルボーカル", TrackRole::OriginalVocal),
    ("オリジナルカラオケ", TrackRole::OriginalKaraoke),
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

/// 表示の順の段。 小さい段ほど上に並ぶ。 オリジナル音源、オリジナルボーカル、オリジナルカラオケは同じ段にする。
fn display_tier(role: TrackRole) -> u8 {
    match role {
        TrackRole::Karaoke => 0,
        TrackRole::CoverVocal => 1,
        TrackRole::OriginalMix | TrackRole::OriginalVocal | TrackRole::OriginalKaraoke => 2,
    }
}

/// 表示の順のトラック。 カラオケ音源、歌ってみたボーカル、オリジナル (オリジナル音源、オリジナルボーカル、
/// オリジナルカラオケ) の順に並べる。 同じ段の中はドキュメントの順。 トラック一覧とレーンはこの順で描く。
/// 入力処理は、描いたときのこの順の写し (`Layout::lane_tracks`) で、押したレーンのトラックを引く。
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
/// `参照切れ` の文字の色。
const MISSING_COLOR: Color32 = Color32::from_rgb(230, 120, 100);

// 行の中の寸法 (px)。 縦は行の上端から、横は行の左端 (`CONTENT_LEFT`) と右端 (`CONTENT_RIGHT_MARGIN`) から測る。
/// 中身の左端。
const CONTENT_LEFT: f32 = 12.0;
/// 中身の右端と、行の右端の間。
const CONTENT_RIGHT_MARGIN: f32 = 10.0;
/// 最上段で押せる高さ。
const HEADER_HEIGHT: f32 = 19.0;
/// 最上段の中心の位置。 アイコンと種類の表記の縦の中央。
const HEADER_CENTER: f32 = 11.0;
/// アイコンの一辺の半分。
const ICON_HALF: f32 = 4.0;
/// 種類の表記と、アイコンの間。
const ICON_GAP: f32 = 8.0;
/// トラック名の段の上端と下端。
const NAME_TOP: f32 = 19.0;
const NAME_BOTTOM: f32 = 40.0;
/// `参照切れ` とトラック名の間。
const MISSING_GAP: f32 = 8.0;
/// `MUTE` と `SOLO` の段の上端と高さ、2 つの間。
const BUTTONS_TOP: f32 = 44.0;
const BUTTONS_HEIGHT: f32 = 20.0;
const BUTTONS_GAP: f32 = 8.0;
/// 音量スライダーの段の上端。 高さはスライダーの高さ (`SLIDER_HEIGHT`)。
const VOLUME_TOP: f32 = 67.0;

/// 一覧の行の最上段に出す種類の表記を、`tracks` と同じ順に返す。 `tracks` は表示の順 (`display_order`)。
/// 歌ってみたボーカルは `VOCAL nn` で、非表示のトラックも数える (2 桁になるまで先頭に 0 を補う)。
pub fn kind_labels(tracks: &[Arc<Track>]) -> Vec<String> {
    let mut vocals = 0;
    tracks
        .iter()
        .map(|track| match track.role {
            TrackRole::Karaoke => "KARAOKE".to_string(),
            TrackRole::OriginalMix => "ORIGINAL".to_string(),
            TrackRole::OriginalVocal => "ORIGINAL VOCAL".to_string(),
            TrackRole::OriginalKaraoke => "ORIGINAL KARAOKE".to_string(),
            TrackRole::CoverVocal => {
                vocals += 1;
                format!("VOCAL {vocals:02}")
            }
        })
        .collect()
}

/// 最上段の部品の識別子。 読む側 (`toggled_track`) と置く側 (`show`) で同じものを使う。
fn header_id(track: TrackId) -> egui::Id {
    egui::Id::unique(("track_header", track.0))
}

/// 前の描画で置いた最上段の部品が、このフレームで押されたトラック。 行とレーンを同じ描画で新しい高さにするので、
/// 高さを決める前に呼ぶ。 ポインター、キーボード、読み上げの押しをまとめて返す。 画面が無効の間は返さない。
pub fn toggled_track(ui: &egui::Ui, tracks: &[Arc<Track>]) -> Option<TrackId> {
    if !ui.is_enabled() {
        return None;
    }
    tracks.iter().map(|track| track.id).find(|id| {
        ui.ctx()
            .read_response(header_id(*id))
            .is_some_and(|response| response.clicked())
    })
}

/// トラック一覧に描くものの入力。
pub struct TrackListView<'a> {
    pub tracks: &'a [Arc<Track>],
    /// 行の縦の位置と高さ (レーンと同じもの)。
    pub lane_axis: &'a LaneAxis,
    pub selected: Option<TrackId>,
    /// トラックごとの、参照切れ (ソースのファイルがない・内容が違う・読めない) のときの説明。 参照切れでなければ
    /// `None`。 参照切れのトラックは、名前の左に `参照切れ` を出し、重ねるとこの文を出す。
    pub missing: &'a [Option<&'static str>],
}

/// トラック一覧で利用者が行った操作。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackListAction {
    Select(TrackId),
    SetMute(TrackId, bool),
    SetSolo(TrackId, bool),
}

/// 一覧に置いた音量スライダー 1 本。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackVolumeSlider {
    pub track: TrackId,
    /// 押せる場所と値が動く範囲。 `rect` は一覧に見えている部分。
    pub slider: SliderLayout,
    /// 部品の全体 (一覧の表示の外にはみ出した部分を含む)。
    pub part: Rect,
    /// つまみが一覧に一部でも見えているか。
    pub knob_visible: bool,
}

/// 描いた行の位置と、利用者の操作。
#[derive(Default)]
pub struct TrackListOutput {
    /// 各行の上端の y (表示の外の行も含む)。
    pub row_tops: Vec<f32>,
    /// 各行のトラックと、背景を強調表示したか (`selected` のトラックの行)。
    pub rows: Vec<(TrackId, bool)>,
    /// 各行の左端の役割の色の帯。
    pub strips: Vec<(TrackId, Color32)>,
    /// 展開した行の音量スライダー (表示の外の行は含まない)。
    pub volume_sliders: Vec<TrackVolumeSlider>,
    pub action: Option<TrackListAction>,
}

/// トラック一覧を `rect` に描く。 一番上の `RULER_HEIGHT` は時間ルーラーに合わせた空き。 `view.tracks` は表示の順
/// (`display_order`)。 境界をつかむ場所のクリックは行のクリックにしない。 最上段を押した結果は `toggled_track` で読む。
pub fn show(ui: &mut egui::Ui, rect: Rect, view: &TrackListView<'_>) -> TrackListOutput {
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

    let kinds = kind_labels(tracks);
    let mut output = TrackListOutput::default();
    for (index, (track, kind)) in tracks.iter().zip(kinds).enumerate() {
        let top = lane_axis.lane_top(index, body.top());
        let row_height = lane_axis.lane_height(index);
        output.row_tops.push(top);
        let highlighted = selected == Some(track.id);
        output.rows.push((track.id, highlighted));
        let role_color = theme::role_color(track.role);
        output.strips.push((track.id, role_color));
        let row = Rect::from_min_size(Pos2::new(rect.left(), top), vec2(rect.width(), row_height));
        if row.bottom() < body.top() || row.top() > body.bottom() {
            continue;
        }
        let row_painter = painter.with_clip_rect(body);
        if highlighted {
            row_painter.rect_filled(row, 0.0, SELECTED_BACKGROUND);
        }
        // 行の左端の役割の色の帯 (非表示のトラックでも描く)
        row_painter.rect_filled(
            Rect::from_min_size(row.min, vec2(ROLE_STRIP_WIDTH, row_height)),
            0.0,
            role_color,
        );
        row_painter.line_segment(
            [row.left_bottom(), row.right_bottom()],
            Stroke::new(1.0, ROW_SEPARATOR),
        );
        // 境界をつかむ場所 (右端) と、ヘッダーに重なる部分は、行のクリックにしない
        let hit = Rect::from_min_max(row.min, pos2(row.right() - HANDLE_WIDTH, row.bottom()))
            .intersect(body);
        if hit.is_positive() {
            let response = ui.interact(
                hit,
                ui.scope_id().with(("track_row", track.id.0)),
                Sense::click(),
            );
            if response.clicked() {
                output.action = Some(TrackListAction::Select(track.id));
            }
        }
        let expanded = f64::from(row_height) > COLLAPSED_LANE_HEIGHT;
        show_header(ui, &row_painter, body, row, track, expanded, kind);
        show_name(ui, body, row, track, missing.get(index).copied().flatten());
        if expanded {
            if let Some(action) = show_buttons(ui, body, row, track) {
                output.action = Some(action);
            }
            output
                .volume_sliders
                .push(show_volume(ui, body, row, track));
        }
    }
    output
}

/// 行の中身の左端と右端の x。
fn content_x(row: Rect) -> (f32, f32) {
    (
        row.left() + CONTENT_LEFT,
        row.right() - CONTENT_RIGHT_MARGIN,
    )
}

/// `area` に、左から右 (`layout`) に並べる部品の場所を作る。 `clip` の外は描かず、押せない。
fn child_ui(
    ui: &mut egui::Ui,
    id_salt: (&str, u64),
    area: Rect,
    clip: Rect,
    layout: Layout,
) -> egui::Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id_salt)
            .max_rect(area)
            .layout(layout),
    );
    child.set_clip_rect(clip);
    child
}

/// 最上段。 押せる範囲 (境界をつかむ場所を除く行の全幅) を置き、左にアイコン、右に種類の表記を描く。 押した結果は、
/// 次の描画の `toggled_track` が読むので、ここでは使わない (ここでも使うと 2 回切り替わる)。
fn show_header(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    body: Rect,
    row: Rect,
    track: &Track,
    expanded: bool,
    kind: String,
) {
    let area = Rect::from_min_max(
        row.min,
        pos2(row.right() - HANDLE_WIDTH, row.top() + HEADER_HEIGHT),
    );
    let hit = area.intersect(body);
    if hit.is_positive() {
        let response = ui.interact(hit, header_id(track.id), Sense::click());
        let action = if expanded { "縮小" } else { "展開" };
        let label = format!("「{}」を{action}", track.name);
        response
            .widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, ui.is_enabled(), &label));
        // ポインターを重ねても背景は変えず、キーボードのフォーカスだけを枠で示す
        if response.has_focus() {
            painter.rect_stroke(
                area,
                0.0,
                Stroke::new(1.0, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
    }
    let (left, right) = content_x(row);
    let center = pos2(left + ICON_HALF, row.top() + HEADER_CENTER);
    let stroke = Stroke::new(1.0, theme::WEAK_TEXT);
    painter.line_segment(
        [center - vec2(ICON_HALF, 0.0), center + vec2(ICON_HALF, 0.0)],
        stroke,
    );
    if !expanded {
        painter.line_segment(
            [center - vec2(0.0, ICON_HALF), center + vec2(0.0, ICON_HALF)],
            stroke,
        );
    }
    // 種類の表記は右寄せで、アイコンに近づくときは間を残して省く。 中心を最上段の中心に合わせる
    let kind_area = Rect::from_min_max(
        pos2(left + 2.0 * ICON_HALF + ICON_GAP, row.top() + 1.0),
        pos2(right, row.top() + 2.0 * HEADER_CENTER - 1.0),
    );
    let mut child = child_ui(
        ui,
        ("track_kind", track.id.0),
        kind_area,
        body.intersect(row),
        Layout::right_to_left(Align::Center),
    );
    child.spacing_mut().interact_size.y = kind_area.height();
    theme::truncated_label(
        &mut child,
        RichText::new(kind)
            .size(theme::SMALL_TEXT_SIZE)
            .color(theme::WEAK_TEXT),
    );
}

/// トラック名の段。 参照切れは名前の左に省かずに出し、名前は残りの幅に入らなければ省く。 `missing` は、参照切れの
/// ときの説明。
fn show_name(ui: &mut egui::Ui, body: Rect, row: Rect, track: &Track, missing: Option<&str>) {
    let (left, right) = content_x(row);
    let area = Rect::from_min_max(
        pos2(left, row.top() + NAME_TOP),
        pos2(right, row.top() + NAME_BOTTOM),
    );
    let mut child = child_ui(
        ui,
        ("track_name", track.id.0),
        area,
        body.intersect(row),
        Layout::left_to_right(Align::Center),
    );
    child.spacing_mut().interact_size.y = area.height();
    child.spacing_mut().item_spacing.x = MISSING_GAP;
    if let Some(hint) = missing {
        let mark = child.add(
            Label::new(RichText::new("参照切れ").color(MISSING_COLOR))
                .selectable(false)
                .extend(),
        );
        theme::hover_text(mark, hint);
    }
    // 非表示のトラックは、名前を薄く表示する (行は残す)
    let color = if track.visible {
        theme::TEXT
    } else {
        theme::WEAK_TEXT
    };
    theme::truncated_label(&mut child, RichText::new(&track.name).color(color));
}

/// `MUTE` と `SOLO` の段。 中身の幅を 2 等分して並べる。
fn show_buttons(
    ui: &mut egui::Ui,
    body: Rect,
    row: Rect,
    track: &Track,
) -> Option<TrackListAction> {
    let (left, right) = content_x(row);
    let width = (right - left - BUTTONS_GAP) / 2.0;
    let size = vec2(width, BUTTONS_HEIGHT);
    let mute = Rect::from_min_size(pos2(left, row.top() + BUTTONS_TOP), size);
    let solo = mute.translate(vec2(width + BUTTONS_GAP, 0.0));
    let mut child = child_ui(
        ui,
        ("track_buttons", track.id.0),
        body,
        body.intersect(row),
        Layout::default(),
    );
    let name = &track.name;
    let mut action = None;
    let spoken = format!("「{name}」をミュート");
    if theme::toggle_button(&mut child, mute, "MUTE", track.mute, &spoken).clicked() {
        action = Some(TrackListAction::SetMute(track.id, !track.mute));
    }
    let spoken = format!("「{name}」をソロ");
    if theme::toggle_button(&mut child, solo, "SOLO", track.solo, &spoken).clicked() {
        action = Some(TrackListAction::SetSolo(track.id, !track.solo));
    }
    action
}

/// 音量の段。 中身の幅いっぱいのスライダーを描き、押せる場所 (一覧に見えている部分) を返す。
fn show_volume(ui: &mut egui::Ui, body: Rect, row: Rect, track: &Track) -> TrackVolumeSlider {
    let (left, right) = content_x(row);
    let area = Rect::from_min_size(
        pos2(left, row.top() + VOLUME_TOP),
        vec2(right - left, SLIDER_HEIGHT),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            // 上の行の部品の数が変わっても、スライダーの識別子 (押したときにフォーカスを渡す先) を変えない
            .scope_id(egui::Id::unique(("track_volume", track.id.0)))
            .max_rect(area),
    );
    child.set_clip_rect(body.intersect(row));
    let ratio = ratio_of_volume(track.volume_db);
    let label = format!("「{}」の音量", track.name);
    let (_, mut slider) = draw_slider(
        &mut child,
        area.width(),
        ratio,
        track.volume_db,
        &label,
        false,
    );
    let part = slider.rect;
    slider = slider.clipped(body);
    let knob = Rect::from_center_size(
        pos2(knob_x(slider.x0, slider.x1, ratio), part.center().y),
        vec2(2.0 * KNOB_RADIUS, 2.0 * KNOB_RADIUS),
    );
    TrackVolumeSlider {
        track: track.id,
        slider,
        part,
        // 縁に接するだけなら、見えていない
        knob_visible: body.intersect(knob).is_positive(),
    }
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
            follows_original: true,
            key: TrackKey::default(),
            note_matches: Default::default(),
            analysis: None,
        })
    }

    fn ids(tracks: &[Arc<Track>]) -> Vec<u64> {
        tracks.iter().map(|track| track.id.0).collect()
    }

    #[test]
    fn t2_kind_labels_write_the_roles_in_english() {
        let tracks = [
            track(1, TrackRole::Karaoke),
            track(2, TrackRole::CoverVocal),
            track(3, TrackRole::OriginalMix),
            track(4, TrackRole::OriginalVocal),
            track(5, TrackRole::OriginalKaraoke),
        ];
        assert_eq!(
            kind_labels(&tracks),
            [
                "KARAOKE",
                "VOCAL 01",
                "ORIGINAL",
                "ORIGINAL VOCAL",
                "ORIGINAL KARAOKE"
            ]
        );
    }

    #[test]
    fn t2_vocal_numbers_pad_to_two_digits_and_grow_past_99() {
        // ほかの役割は数えない。 非表示の歌ってみたボーカルは数える
        let mut tracks = vec![track(1000, TrackRole::Karaoke)];
        for id in 1..=100 {
            let mut vocal = track(id, TrackRole::CoverVocal);
            Arc::make_mut(&mut vocal).visible = id % 2 == 0;
            tracks.push(vocal);
            tracks.push(track(2000 + id, TrackRole::OriginalVocal));
        }
        let vocals: Vec<String> = kind_labels(&tracks)
            .into_iter()
            .filter(|label| label.starts_with("VOCAL "))
            .collect();
        assert_eq!(vocals.len(), 100);
        for (index, expected) in [
            (0, "VOCAL 01"),
            (8, "VOCAL 09"),
            (9, "VOCAL 10"),
            (98, "VOCAL 99"),
            (99, "VOCAL 100"),
        ] {
            assert_eq!(vocals[index], expected);
        }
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
    fn display_order_puts_the_original_karaoke_with_the_other_originals() {
        let tracks = [
            track(1, TrackRole::OriginalKaraoke),
            track(2, TrackRole::CoverVocal),
            track(3, TrackRole::OriginalMix),
            track(4, TrackRole::Karaoke),
            track(5, TrackRole::OriginalVocal),
        ];
        assert_eq!(ids(&display_order(&tracks)), [4, 2, 1, 3, 5]);
    }

    #[test]
    fn role_label_names_the_original_karaoke() {
        assert_eq!(role_label(TrackRole::OriginalKaraoke), "オリジナルカラオケ");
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
