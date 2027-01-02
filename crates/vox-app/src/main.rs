// リリースのビルドでは、黒い窓 (コンソール) を出さない。 開発用のビルドとテストでは出す (`cargo test --release` の出力を消さない)
#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod app;
#[cfg(test)]
mod app_tests;
mod audio_settings_window;
mod auto_correction;
mod auto_correction_section;
mod availability;
mod beat_snap;
mod border_press;
mod cache_settings_window;
mod confirm_dialog;
mod correction_result;
mod drop_hint;
mod drop_queue;
mod edit_tool;
mod error_window;
mod export_messages;
mod export_window;
mod file_dialog;
mod fonts;
mod grid_lines;
mod guide;
mod guide_key_difference;
mod guide_original_step;
mod help_frame;
#[cfg(test)]
mod icon_assets_tests;
mod inspector;
mod interaction;
mod job_row;
mod labeled_combo;
mod lane_axis;
mod layout_memory;
mod license_window;
mod local_offset;
mod log_bridge;
mod loop_band;
mod lower_pane;
mod menu_items;
mod menu_style;
mod messages;
mod named_button;
mod note_menu;
mod note_section;
mod note_select_tool;
mod number_input;
mod onset_line;
mod os_features;
mod panels;
mod pitch_move;
mod playback_paging;
mod project_menu;
mod range_edge;
mod recent_menu;
mod recovery_dialog;
mod reference_overlay;
mod return_button_guard;
mod ruler;
mod scale_slider;
mod selection;
mod selection_band;
mod separation_models_window;
mod separation_support;
mod shortcut_table;
mod shortcut_window;
mod side_pane;
mod slider;
mod slider_step;
mod split_point;
mod startup;
mod status;
mod tempo_window;
#[cfg(test)]
mod test_notes;
#[cfg(test)]
mod test_shapes;
mod theme;
mod time_axis;
mod timeline;
#[cfg(test)]
mod timeline_tests;
mod timing_drag;
mod toolbar;
mod track_list;
mod track_time;
mod usage_text;
mod usage_window;
mod version_window;
mod vocal_editor;
mod vocal_editor_view;
mod volume_text;
mod wheel;
mod widgets;
mod window_placement;
mod window_style;

use std::cell::Cell;
use std::rc::Rc;

use eframe::egui;

const APP_TITLE: &str = "Utattemix";

// デバッグビルドでは、オーディオコールバックの中のメモリの確保・解放を検出する (`assert_no_alloc`)。
// コールバックの外は検出の対象ではない。 リリースビルドでは何もしない。
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

/// ウィンドウの設定。 ウィンドウとタスクバーのアイコンは `assets/icon.png` を使う。 `persistence_path` は、
/// 配置の記憶のファイル (指定しないと eframe は `%APPDATA%` に置く)
fn native_options(persistence_path: std::path::PathBuf) -> eframe::NativeOptions {
    // 埋め込んだ固定のファイルなので、読めないときは止めてよい (テストで確かめる)
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .expect("assets/icon.png is a readable PNG");
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_TITLE)
            .with_icon(icon)
            .with_inner_size(window_placement::INITIAL_INNER_SIZE),
        renderer: eframe::Renderer::Wgpu,
        persistence_path: Some(persistence_path),
        ..Default::default()
    }
}

fn main() -> eframe::Result {
    // ログは、ウィンドウを出す前、`Session` を作る前に始める。 全体の購読者の設定はここで 1 回だけ行う
    // (設定できなかったら、ログを書かずに続ける)。 ログのフォルダを作れないなどの失敗も表示しない
    let pid = std::process::id();
    let log_dir = vox_core::logging::default_log_dir();
    let logging = startup::start_logging(log_dir.clone(), &vox_core::SystemClock::new(), pid);
    let _ = tracing::dispatcher::set_global_default(logging.dispatch());
    // panic のフックは、購読者を設定した後に入れる。 UI スレッド (ここ) の panic は、行を書き終えるのを待つ
    vox_core::panic_log::install(logging.flusher());
    startup::log_started(pid);
    // eframe が `log` で知らせる配置の記憶の失敗を、ログに残す。 eframe がファイルを読む前に設定する
    log_bridge::install();
    // 画面が出る前の起動の失敗のメッセージで案内する、今回のログのファイル
    let log_file = log_dir.join(logging.file_name());
    let log_guard = logging.into_guard();

    // フォントの読み込みはイベントループを始める前 (ウィンドウを出す前) に行う。
    let font_definitions =
        fonts::font_definitions(fonts::read_system_fonts(&fonts::default_font_dir()));

    // 設定の読み込みと出力のストリームを開く処理も、ウィンドウを出す前に済ませる (UI スレッドで 1 回だけ行ってよい)
    let mut session = vox_core::Session::new(Default::default());
    // 自動保存のセッションのフォルダと `session.lock` を作り、異常終了で残ったセッションを調べる (これも UI スレッドで 1 回)
    startup::start_autosave(
        &mut session,
        startup::default_dir(),
        std::sync::Arc::new(vox_core::SystemClock::new()),
        std::sync::Arc::new(vox_core::RealAutosaveFs),
        pid,
    );

    let layout_path = layout_memory::file_path(&vox_core::default_settings_dir());
    // eframe は、ファイルを開けないことを知らせないので、読む前に確かめる
    layout_memory::warn_if_unreadable(&layout_path);

    // アプリを作り終えたか。 `run_native` の失敗が、画面が出る前のものかを分ける
    let app_created = Rc::new(Cell::new(false));
    let created = Rc::clone(&app_created);

    let result = eframe::run_native(
        APP_TITLE,
        native_options(layout_path),
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(font_definitions);
            // ウィンドウの記憶を読めたときは、eframe が戻した位置・大きさ・最大化のままにする。 読めないときは、初回の
            // 位置と最大化を、ウィンドウが隠れているうちに決める (eframe のウィンドウなしの `CreationContext` では
            // `winit_window()` が `None`)
            let saved = layout_memory::load(cc.storage);
            let normal = layout_memory::normal_geometry_or_place(saved.window.as_ref(), || {
                cc.winit_window()
                    .map(|window| window_placement::place_first_window(window))
            });
            let mut window_memory = layout_memory::WindowMemory::new(normal);
            // 配置が決まった後の、最初の写し
            if let Some(window) = cc.winit_window() {
                window_memory.observe_window(window);
            }
            let app = app::VoxApp::new(cc, session, saved.panes, window_memory);
            created.set(true);
            Ok(Box::new(app))
        }),
    );
    // 失敗なら理由を書き、終了を書き、渡した行を書き終えるのを待ってから (最大 2 秒) 結果を返す。 画面が出る前の
    // 失敗では、返す前にメッセージの画面を出す
    startup::finish(
        startup::FinishedRun {
            result,
            app_created: app_created.get(),
        },
        pid,
        log_guard,
        &log_file,
        startup::show_startup_message,
    )
}
