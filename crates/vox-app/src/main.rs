mod app;
#[cfg(test)]
mod app_tests;
mod audio_settings_window;
mod confirm_dialog;
mod error_window;
mod file_dialog;
mod fonts;
mod inspector;
mod interaction;
mod local_offset;
mod messages;
mod number_input;
mod panels;
mod project_menu;
mod recovery_dialog;
mod ruler;
mod startup;
mod status;
mod timeline;
mod track_list;
mod transport_panel;
mod viewport;
mod wheel;

use eframe::egui;

const APP_TITLE: &str = "Utattemix";

// デバッグビルドでは、オーディオコールバックの中のメモリの確保・解放を検出する (`assert_no_alloc`)。
// コールバックの外は検出の対象ではない。 リリースビルドでは何もしない。
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

fn main() -> eframe::Result {
    // フォントの読み込みはイベントループを始める前 (ウィンドウを出す前) に行う。
    let selected = fonts::select_system_font(&fonts::default_font_dir());
    let mut font_definitions = egui::FontDefinitions::default();
    fonts::add_system_font(&mut font_definitions, selected.map(|font| font.bytes));

    // 設定の読み込みと出力のストリームを開く処理も、ウィンドウを出す前に済ませる (UI スレッドで 1 回だけ行ってよい)
    let mut session = vox_core::Session::new(Default::default());
    // 自動保存のセッションのフォルダと `session.lock` を作り、異常終了で残ったセッションを調べる (これも UI スレッドで 1 回)
    startup::start_autosave(
        &mut session,
        startup::default_dir(),
        std::sync::Arc::new(vox_core::SystemClock::new()),
        std::sync::Arc::new(vox_core::RealAutosaveFs),
        std::process::id(),
    );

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
            Ok(Box::new(app::VoxApp::new(cc, session)))
        }),
    )
}
