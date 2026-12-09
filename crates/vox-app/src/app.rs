//! アプリのルート。 Phase 1 の f002 では中身は空の `CentralPanel` だけ。

use eframe::egui;

pub struct VoxApp;

impl VoxApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self
    }

    /// 1 フレーム分の描画。 `eframe::App::ui` とテストが同じ関数を使う。
    fn show(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |_ui| {});
    }
}

impl eframe::App for VoxApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g1_app_renders_three_frames() {
        let mut app = VoxApp;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 600.0))
            .build_ui(|ui| app.show(ui));
        harness.run_steps(3);
        let used = harness.ctx.globally_used_rect();
        assert_eq!(used.size(), egui::vec2(800.0, 600.0));
    }
}
