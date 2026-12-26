//! 右ペイン。 上端の「ガイド」「詳細」の切り替えの行と、その下の領域 (「ガイド」の枠、「詳細」のインスペクター)。
//!
//! 切り替えの行の見た目は、下段のタブの見出しの行と同じ (`lower_pane::show_tab_row` を共有する)。 右ペインの表示は
//! UI 状態で、履歴にもプロジェクトにも入れない。

use eframe::egui::{self, Pos2, Rect, Stroke};

use crate::lower_pane::{self, TAB_HEADING_HEIGHT};
use crate::panels::HANDLE_WIDTH;
use crate::theme;

/// 右ペインの表示。 起動時は「ガイド」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidePaneMode {
    #[default]
    Guide,
    Detail,
}

impl SidePaneMode {
    /// 切り替えの見出しの文言。
    pub fn label(self) -> &'static str {
        match self {
            Self::Guide => "ガイド",
            Self::Detail => "詳細",
        }
    }
}

/// 右ペインの領域を、切り替えの行と、その下の領域に分けた領域。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidePaneRects {
    /// 切り替えの行 (右ペインの上端)。
    pub tabs: Rect,
    /// 切り替えのボタンを置く範囲。 行のうち、境界をつかむ場所 (左端の `HANDLE_WIDTH`) より右。
    pub tab_buttons: Rect,
    /// 切り替えの行より下の領域 (「ガイド」の枠か、インスペクター)。
    pub content: Rect,
}

impl SidePaneRects {
    pub fn new(side_pane: Rect) -> Self {
        let tabs_bottom = (side_pane.top() + TAB_HEADING_HEIGHT).min(side_pane.bottom());
        let tabs = Rect::from_min_max(side_pane.min, Pos2::new(side_pane.right(), tabs_bottom));
        let buttons_left = (side_pane.left() + HANDLE_WIDTH).min(side_pane.right());
        Self {
            tabs,
            tab_buttons: Rect::from_min_max(Pos2::new(buttons_left, tabs.top()), tabs.max),
            content: Rect::from_min_max(Pos2::new(side_pane.left(), tabs_bottom), side_pane.max),
        }
    }
}

/// 切り替えの行を描き、押した方を `mode` にする。
pub fn show_mode_row(ui: &mut egui::Ui, rects: &SidePaneRects, mode: &mut SidePaneMode) {
    let tabs = [SidePaneMode::Guide, SidePaneMode::Detail].map(|mode| (mode, mode.label()));
    lower_pane::show_tab_row(ui, rects.tabs, rects.tab_buttons, &tabs, mode);
}

/// 右ペインの左端の区切り線を、右ペイン (`side_pane`) の上端から下端まで引く。 「ガイド」「詳細」のどちらでも同じ。
/// 切り替えの行と、その下の領域を描いた後に呼ぶ (描いた背景の上に重ねる)。
pub fn paint_left_separator(ui: &egui::Ui, side_pane: Rect) {
    ui.painter().line_segment(
        [side_pane.left_top(), side_pane.left_bottom()],
        Stroke::new(1.0, theme::BORDER),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_and_the_headings_are_28_px_and_the_content_starts_below() {
        let side_pane = Rect::from_min_size(Pos2::new(10.0, 100.0), egui::vec2(300.0, 500.0));
        let rects = SidePaneRects::new(side_pane);
        assert_eq!(rects.tabs.height(), 28.0, "行");
        assert_eq!(rects.tab_buttons.height(), 28.0, "見出し");
        assert_eq!(rects.content.top(), 128.0, "中身の上端");
    }
}
