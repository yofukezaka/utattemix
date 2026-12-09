mod app;
#[cfg(test)]
mod app_tests;
mod error_window;
mod file_dialog;
mod fonts;
mod interaction;
mod messages;
mod panels;
mod ruler;
mod status;
mod timeline;
mod track_list;
mod viewport;
mod wheel;

use eframe::egui;

const APP_TITLE: &str = "Utattemix";

fn main() -> eframe::Result {
    // フォントの読み込みはイベントループを始める前 (ウィンドウを出す前) に行う。
    let selected = fonts::select_system_font(&fonts::default_font_dir());
    let mut font_definitions = egui::FontDefinitions::default();
    fonts::add_system_font(&mut font_definitions, selected.map(|font| font.bytes));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(APP_TITLE),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(font_definitions);
            Ok(Box::new(app::VoxApp::new(cc)))
        }),
    )
}
