//! 配色の画面のテスト (feature doc f020 の C1)。 OS のテーマがライトでもダークでも、ダーク基調で起動する。
//!
//! 期待値は feature doc の `### 配色` の表の literal。

use eframe::egui::{Rect, Shape};

use super::*;

impl Fixture {
    /// `fill` で塗った矩形のうち、`predicate` を満たすものがあるか。
    fn has_rect(&self, fill: Color32, predicate: impl Fn(Rect) -> bool) -> bool {
        self.shapes().into_iter().any(|shape| match shape {
            Shape::Rect(rect) => rect.fill == fill && predicate(rect.rect),
            _ => false,
        })
    }
}

/// 2 フレーム描画した後 (`Fixture` の起動で済んでいる) の、ダーク基調の確認。
fn assert_dark_theme(fixture: &Fixture) {
    let ctx = &fixture.harness.ctx;
    assert_eq!(ctx.theme(), egui::Theme::Dark);
    assert_eq!(
        ctx.global_style().visuals.panel_fill,
        Color32::from_rgb(0x1C, 0x1F, 0x26)
    );
    assert_eq!(
        ctx.global_style().visuals.window_fill,
        Color32::from_rgb(0x1C, 0x1F, 0x26)
    );
    // 中央の領域 (トラック一覧とタイムライン) をウィンドウの背景で塗っている
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let track_list = must(fixture.app().layout().track_list, "track_list");
    assert!(
        fixture.has_rect(Color32::from_rgb(0x14, 0x16, 0x1B), |rect| {
            rect.contains_rect(timeline) && rect.contains_rect(track_list)
        }),
        "中央の領域をウィンドウの背景 #14161B で塗った矩形がない"
    );
    // トラック一覧の背景をパネルの背景で塗っている
    assert!(
        fixture.has_rect(Color32::from_rgb(0x1C, 0x1F, 0x26), |rect| rect
            == track_list),
        "トラック一覧をパネルの背景 #1C1F26 で塗った矩形がない"
    );
}

#[test]
fn c1_light_system_theme_starts_dark() {
    let fixture = Fixture::with_system_theme("c1-light", egui::Theme::Light);
    assert_dark_theme(&fixture);
}

#[test]
fn c1_dark_system_theme_starts_dark() {
    let fixture = Fixture::with_system_theme("c1-dark", egui::Theme::Dark);
    assert_dark_theme(&fixture);
}
