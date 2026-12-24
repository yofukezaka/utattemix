//! 音符の始まり (発音位置) の縦線の形 (feature doc f123 の `### 縦線`)。

use eframe::egui::{Rangef, Rect};

/// 線が、本体の上端と下端の外へ出る長さ (px)。
pub const ONSET_LINE_OVERHANG_PX: f32 = 8.0;
/// 線の太さ (px)。
pub const ONSET_LINE_WIDTH_PX: f32 = 2.0;

/// 本体の四角 `body` (`note_body_rect`。 領域で切らない) の線の x と、縦の範囲。 x は本体の左端。
pub fn onset_line(body: Rect) -> (f32, Rangef) {
    (
        body.left(),
        Rangef::new(
            body.top() - ONSET_LINE_OVERHANG_PX,
            body.bottom() + ONSET_LINE_OVERHANG_PX,
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn the_line_is_at_the_left_edge_8_px_beyond_the_body() {
        let body = Rect::from_min_max(pos2(100.0, 33.5), pos2(200.0, 49.5));
        assert_eq!(onset_line(body), (100.0, Rangef::new(25.5, 57.5)));
    }
}
