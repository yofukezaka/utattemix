//! 「詳細」の「音符」の欄。 選択に結びつかない音符の編集の設定を置く。

use eframe::egui::{Align, Layout, Rect, RichText, Stroke, Ui, UiBuilder, vec2};

use crate::theme;

/// 欄の高さ (px)。 区切りの線、上下の余白、見出し、チェックボックスが入る大きさ。
pub const NOTE_SECTION_HEIGHT: f32 = 72.0;
/// 欄の内側の余白 (px)。 インスペクターの余白とそろえる。
const PADDING: f32 = 8.0;

/// 「音符」の欄を `rect` に描く。 上端に区切りの線を引き、見出し「音符」と、チェックボックス「半音に合わせる」
/// (`snap_to_semitone` を読み書きする) を並べる。 背景は `rect` の全体に塗る。
pub fn show(ui: &mut Ui, rect: Rect, snap_to_semitone: &mut bool) {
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
    child.checkbox(snap_to_semitone, "半音に合わせる");
}
