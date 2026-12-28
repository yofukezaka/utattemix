//! 「ヘルプ」メニューから開くウィンドウ (使い方、ショートカット一覧、バージョン情報) の、開閉と枠とスクロールと、中身の見出し。
//! 中身は、呼ぶ側が描く。 スクロールするウィンドウの大きさの定数は、自分で枠を持つ「ライセンス表記」も使う。

use eframe::egui;

use crate::theme;

/// スクロールするウィンドウの本文の幅 (px)。
pub const SCROLL_BODY_WIDTH: f32 = 640.0;
/// 文を折り返す幅 (px)。 スクロールバーは本文に浮いて重なる (太くなると 10 px) ので、その分を本文の幅から除く。
pub const SCROLL_WRAP_WIDTH: f32 = 628.0;
/// スクロールするウィンドウの本文の高さの上限 (px)。 超える分はスクロールする。
pub const SCROLL_BODY_MAX_HEIGHT: f32 = 480.0;
/// スクロールするウィンドウの高さ (題の行と余白を含む) の初めの値。 egui の既定 (420 px) のままだと、本文が
/// `SCROLL_BODY_MAX_HEIGHT` に届かない。
pub const SCROLL_WINDOW_DEFAULT_HEIGHT: f32 = SCROLL_BODY_MAX_HEIGHT + 100.0;

/// 中身のまとまりの見出し。 文字の大きさは、別ウィンドウの題と同じ (`TextStyle::Heading`)。
pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .text_style(egui::TextStyle::Heading)
            .color(theme::TEXT),
    );
}

/// ウィンドウの題と、開いているか。 ウィンドウの ID は題から作る。
pub struct HelpFrame {
    title: &'static str,
    open: bool,
}

impl HelpFrame {
    /// 題が `title` の、閉じたウィンドウ。
    pub const fn new(title: &'static str) -> Self {
        Self { title, open: false }
    }

    /// 開く。 すでに開いていれば、前に出す (閉じていたウィンドウは、egui が前に出す)。
    pub fn open(&mut self, ctx: &egui::Context) {
        if self.open {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, self.id()));
        }
        self.open = true;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 本文の幅が `body_width` で、高さは中身によるウィンドウを描く。 閉じていれば何もしない。
    pub fn show(&mut self, ctx: &egui::Context, body_width: f32, add: impl FnOnce(&mut egui::Ui)) {
        self.show_window(ctx, None, |ui| {
            ui.set_width(body_width);
            add(ui);
        });
    }

    /// 本文が縦にスクロールするウィンドウを描く。 本文の幅は 640 px、文を折り返す幅は 628 px、本文の高さは
    /// 480 px まで。 閉じていれば何もしない。
    pub fn show_scrolling(&mut self, ctx: &egui::Context, add: impl FnOnce(&mut egui::Ui)) {
        self.show_window(ctx, Some(SCROLL_WINDOW_DEFAULT_HEIGHT), |ui| {
            ui.set_width(SCROLL_BODY_WIDTH);
            egui::ScrollArea::vertical()
                .max_height(SCROLL_BODY_MAX_HEIGHT)
                // 中身が折り返しの幅より狭くても、スクロールバーは本文の右端に置く
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_max_width(SCROLL_WRAP_WIDTH);
                    add(ui);
                });
        });
    }

    fn id(&self) -> egui::Id {
        egui::Id::unique(self.title)
    }

    /// 画面の中央に開く、大きさの変更と折りたたみのないウィンドウを描く。
    fn show_window(
        &mut self,
        ctx: &egui::Context,
        default_height: Option<f32>,
        add: impl FnOnce(&mut egui::Ui),
    ) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut window = egui::Window::new(self.title)
            .id(self.id())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center());
        if let Some(height) = default_height {
            window = window.default_height(height);
        }
        theme::show_window(window, ctx, add);
        self.open = open;
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    /// 中身の行の数と、中身を描いた回の、折り返す幅 (px)。
    struct State {
        frame: HelpFrame,
        lines: usize,
        wrap_width: Option<f32>,
    }

    /// `lines` 行を出すスクロールするウィンドウを開いて、落ち着くまで描く。
    fn scrolling_window(lines: usize) -> Harness<'static, State> {
        let state = State {
            frame: HelpFrame::new("help"),
            lines,
            wrap_width: None,
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1400.0, 800.0))
            .build_ui_state(
                |ui, state: &mut State| {
                    crate::theme::apply(ui.ctx());
                    let State {
                        frame,
                        lines,
                        wrap_width,
                    } = state;
                    let ctx = ui.ctx().clone();
                    if !frame.is_open() {
                        frame.open(&ctx);
                    }
                    frame.show_scrolling(&ctx, |ui| {
                        *wrap_width = Some(ui.available_width());
                        for index in 0..*lines {
                            ui.label(format!("line {index}"));
                        }
                    });
                },
                state,
            );
        harness.run();
        harness
    }

    fn window_size(harness: &Harness<'_, State>) -> egui::Vec2 {
        harness
            .get_by_role_and_label(Role::Window, "help")
            .rect()
            .size()
    }

    /// 本文の高さが `body` px のウィンドウの高さ。 本文の外に、線の 1 px と余白の 24 px、題の行、題と本文の間の
    /// 16 px を持つ。
    fn window_height(harness: &Harness<'_, State>, body: f32) -> f32 {
        let title_row = harness.ctx.fonts_mut(|fonts| {
            let font_id = egui::FontId::proportional(16.0);
            fonts
                .layout_no_wrap("0".to_owned(), font_id, egui::Color32::WHITE)
                .size()
                .y
        });
        body + 66.0 + title_row
    }

    #[test]
    fn the_scrolling_window_wraps_at_628_px_and_stops_at_480_px_of_height() {
        let harness = scrolling_window(100);

        assert_eq!(harness.state().wrap_width, Some(628.0));
        let size = window_size(&harness);
        assert!((size.x - 690.0).abs() < 0.1, "ウィンドウの幅: {}", size.x);
        assert!(
            (size.y - window_height(&harness, 480.0)).abs() <= 0.5,
            "ウィンドウの高さ: {}",
            size.y
        );
    }

    #[test]
    fn the_scrolling_window_shrinks_to_short_contents_but_keeps_its_width() {
        let harness = scrolling_window(3);

        let size = window_size(&harness);
        assert!((size.x - 690.0).abs() < 0.1, "ウィンドウの幅: {}", size.x);
        // 3 行は、1 行 24 px としても 100 px に届かない
        assert!(
            size.y < window_height(&harness, 100.0),
            "ウィンドウの高さ: {}",
            size.y
        );
        assert!(
            size.y > window_height(&harness, 3.0 * 14.0),
            "3 行は切れない: {}",
            size.y
        );
    }
}
