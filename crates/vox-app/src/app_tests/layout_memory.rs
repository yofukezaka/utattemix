//! ウィンドウとペインの配置の記憶のテスト (feature doc f174 の M1〜M7、R1〜R4、L2 の値の分、F1、F2)。
//!
//! 期待値は feature doc の literal。 記憶のファイルは読み書きせず、`eframe::Storage` のメモリーだけの偽物を使う。
//! ウィンドウの写しは、本物のウィンドウの代わりに、RON の literal から作った `WindowSettings` を渡す。

use std::collections::BTreeMap;

use eframe::Storage;
use egui_winit::{WindowGeometry, WindowSettings};

use super::logging::{keep_interest_dispatch, lines_with, start_in, written};
use super::project::CONFIRM;
use super::*;
use crate::layout_memory::{self, PaneSizes, WindowMemory};

// ---- 偽の保存先 ----

/// メモリーだけの `eframe::Storage`。 「変わった」の印は eframe の `FileStorage` と同じ付け方をする。
#[derive(Default)]
struct FakeStorage {
    values: BTreeMap<String, String>,
    dirty: bool,
}

impl FakeStorage {
    fn with(entries: &[(&str, &str)]) -> FakeStorage {
        FakeStorage {
            values: entries
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            dirty: false,
        }
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    fn keys(&self) -> Vec<&str> {
        self.values.keys().map(String::as_str).collect()
    }

    /// 「変わった」の印を読んで下ろす。
    fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

impl Storage for FakeStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        if self.values.get(key) != Some(&value) {
            self.values.insert(key.to_string(), value);
            self.dirty = true;
        }
    }

    fn remove_string(&mut self, key: &str) {
        self.values.remove(key);
        self.dirty = true;
    }

    fn flush(&mut self) {}
}

/// eframe 0.38.0 の保存の順 (`window` を書く → egui の状態 → `App::save` → `flush`) で保存する。
fn eframe_save(app: &mut VoxApp, storage: &mut FakeStorage, eframe_window: &str) {
    storage.set_string("window", eframe_window.to_string());
    if eframe::App::persist_egui_memory(app) {
        storage.set_string("egui", "()".to_string());
    }
    eframe::App::save(app, storage);
    storage.flush();
}

// ---- ウィンドウの値の literal ----

const GEOMETRY_A: &str = "(outer_position_pixels:Some((x:100.0,y:50.0)),scale_factor:1.0,inner_size_points:(x:900.0,y:600.0))";
const GEOMETRY_B: &str = "(outer_position_pixels:Some((x:300.0,y:200.0)),scale_factor:1.0,inner_size_points:(x:1100.0,y:700.0))";
const GEOMETRY_FULL: &str = "(outer_position_pixels:Some((x:-8.0,y:-8.0)),scale_factor:1.0,inner_size_points:(x:1920.0,y:1009.0))";

/// `GEOMETRY_A` の、最大化していない `window` の値。
const WINDOW_A: &str = "(normal_geometry:(outer_position_pixels:Some((x:100.0,y:50.0)),scale_factor:1.0,inner_size_points:(x:900.0,y:600.0)),fullscreen:false,maximized:false)";
/// 位置と大きさが `GEOMETRY_A` で、最大化している `window` の値。
const WINDOW_A_MAXIMIZED: &str = "(normal_geometry:(outer_position_pixels:Some((x:100.0,y:50.0)),scale_factor:1.0,inner_size_points:(x:900.0,y:600.0)),fullscreen:false,maximized:true)";
/// `GEOMETRY_B` の、最大化していない `window` の値。
const WINDOW_B: &str = "(normal_geometry:(outer_position_pixels:Some((x:300.0,y:200.0)),scale_factor:1.0,inner_size_points:(x:1100.0,y:700.0)),fullscreen:false,maximized:false)";

/// `window` の値を読む。
fn settings(text: &str) -> WindowSettings {
    eframe::try_get_value(&FakeStorage::with(&[("k", text)]), "k")
        .expect("RON を読める")
        .expect("値がある")
}

/// 位置と大きさを読む。
fn geometry(text: &str) -> WindowGeometry {
    eframe::try_get_value(&FakeStorage::with(&[("k", text)]), "k")
        .expect("RON を読める")
        .expect("値がある")
}

/// `eframe::set_value` が `window` の値に書く文字列。
fn settings_text(value: &WindowSettings) -> String {
    let mut storage = FakeStorage::default();
    eframe::set_value(&mut storage, "k", value);
    storage.value("k").expect("書ける").to_string()
}

fn geometry_text(value: &WindowGeometry) -> String {
    let mut storage = FakeStorage::default();
    eframe::set_value(&mut storage, "k", value);
    storage.value("k").expect("書ける").to_string()
}

/// ウィンドウの位置と大きさが `current` のときの写し。 `WindowSettings::from_window` と同じく、最大化の間は渡された
/// 前の位置と大きさを保つ。
fn snapshot(
    current: &'static str,
    maximized: bool,
) -> impl FnOnce(Option<WindowGeometry>) -> WindowSettings {
    move |last| {
        let kept = last
            .filter(|_| maximized)
            .map_or_else(|| current.to_string(), |last| geometry_text(&last));
        settings(&format!(
            "(normal_geometry:{kept},fullscreen:false,maximized:{maximized})"
        ))
    }
}

/// 写しの `window` の値。
fn latest_text(memory: &WindowMemory) -> Option<String> {
    memory.latest().map(settings_text)
}

// ---- 画面の準備 ----

/// 記憶の値を当ててから最初の描画をした画面。 `Fixture` は上段の高さを与え直すので使わない。
struct Launched {
    harness: Harness<'static, VoxApp>,
    _tmp: TempDir,
}

/// 偽のデバイスと一時フォルダの設定のアプリ (実デバイスと利用者の設定には触れない)。
fn fake_app(tmp: &TempDir) -> VoxApp {
    let config = SessionConfig {
        cache_dir: tmp.cache_dir(),
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir: tmp.path().join("settings"),
        models_dir: tmp.path().join("models"),
        model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
        auto_analyze: false,
        ..SessionConfig::default()
    };
    VoxApp::with_parts(Session::new(config), Box::new(FakeDialog::default()))
        .with_os_features(Box::new(FakeOs::default()))
}

/// 高さ `height` のウィンドウで起動し、描画が落ち着くまで進める。 最初の描画の左の列の高さは `height - 95` px で、
/// 後の描画はステータス表示の行が増えて列が低くなる (上段の元の高さは、最初の描画の列で決まる)。 この画面はシステムの
/// 書体を読まず、egui の標準の書体で描くので、列の高さはアプリの書体によらない。
fn launch(label: &str, height: f32, panes: PaneSizes) -> Launched {
    let tmp = TempDir::new(label);
    let mut app = fake_app(&tmp);
    app.restore_panes(panes);
    let harness = Harness::builder()
        .with_size(vec2(1400.0, height))
        .allow_missing_glyphs()
        .build_ui_state(|ui, app: &mut VoxApp| app.show(ui, None), app);
    Launched { harness, _tmp: tmp }
}

impl Launched {
    fn app(&self) -> &VoxApp {
        self.harness.state()
    }

    fn upper(&self) -> f64 {
        f64::from(must(self.app().layout().upper, "upper").height())
    }

    fn lower(&self) -> f64 {
        f64::from(must(self.app().layout().lower, "lower").height())
    }

    /// 左の列の高さ (上段と下段の和)。
    fn column(&self) -> f64 {
        self.upper() + self.lower()
    }

    /// ウィンドウの高さを変えて描き直し、左の列の高さを `column` にする。
    fn set_column(&mut self, window_height: &mut f32, column: f64) {
        self.harness.run();
        *window_height += (column - self.column()) as f32;
        self.harness.set_size(vec2(1400.0, *window_height));
        self.harness.run();
        assert_close(self.column(), column, "左の列の高さ");
    }

    fn save(&mut self) -> FakeStorage {
        let mut storage = FakeStorage::default();
        eframe::App::save(self.harness.state_mut(), &mut storage);
        storage
    }
}

/// 2 つのペインを含むすべての値がある保存先。
fn full_storage() -> [(&'static str, &'static str); 4] {
    [
        ("window", WINDOW_A),
        ("upper_pane_height", "200.0"),
        ("track_list_width", "300.0"),
        ("side_pane_width", "400.0"),
    ]
}

fn panes(upper: Option<f32>, list: Option<f32>, side: Option<f32>) -> PaneSizes {
    PaneSizes {
        upper_height: upper,
        track_list_width: list,
        side_pane_width: side,
    }
}

// ---- F1: 記憶のファイル ----

#[test]
fn f1_the_file_is_window_layout_ron_in_the_settings_folder() {
    let dir = Path::new("settings-folder");
    assert_eq!(layout_memory::file_path(dir), dir.join("window_layout.ron"));
}

#[test]
fn f1_the_native_options_use_the_given_file() {
    let path = Path::new("settings-folder").join("window_layout.ron");
    let options = crate::native_options(path.clone());
    assert_eq!(options.persistence_path, Some(path));
}

#[test]
fn f1_egui_memory_is_not_persisted() {
    let tmp = TempDir::new("layout-f1-memory");
    assert!(!eframe::App::persist_egui_memory(&fake_app(&tmp)));
}

#[test]
fn f1_a_save_writes_only_the_four_keys() {
    let mut launched = launch("layout-f1", 800.0, PaneSizes::default());
    let app = launched.harness.state_mut();
    app.window_memory_mut()
        .observe(true, snapshot(GEOMETRY_A, false));
    let mut storage = FakeStorage::default();
    eframe_save(app, &mut storage, WINDOW_B);
    assert_eq!(
        storage.keys(),
        [
            "side_pane_width",
            "track_list_width",
            "upper_pane_height",
            "window"
        ]
    );
}

// ---- M1: ウィンドウの写し ----

#[test]
fn m1_the_observed_window_replaces_the_value_eframe_wrote() {
    let tmp = TempDir::new("layout-m1");
    let mut app = fake_app(&tmp);
    app.window_memory_mut()
        .observe(true, snapshot(GEOMETRY_A, false));
    let mut storage = FakeStorage::default();
    eframe_save(&mut app, &mut storage, WINDOW_B);
    assert_eq!(storage.value("window"), Some(WINDOW_A));
}

#[test]
fn m1_the_latest_observation_wins() {
    let mut memory = WindowMemory::new(None);
    memory.observe(true, snapshot(GEOMETRY_A, false));
    assert_eq!(latest_text(&memory).as_deref(), Some(WINDOW_A));
    memory.observe(true, snapshot(GEOMETRY_B, false));
    assert_eq!(latest_text(&memory).as_deref(), Some(WINDOW_B));
}

// ---- M2、M7: 最大化 ----

#[test]
fn m2_a_maximized_window_keeps_the_position_and_size_before_it() {
    let mut memory = WindowMemory::new(None);
    memory.observe(true, snapshot(GEOMETRY_A, false));
    memory.observe(true, snapshot(GEOMETRY_FULL, true));
    assert_eq!(latest_text(&memory).as_deref(), Some(WINDOW_A_MAXIMIZED));
}

#[test]
fn m2_the_position_and_size_before_maximizing_follow_every_observation() {
    let mut memory = WindowMemory::new(Some(geometry(GEOMETRY_B)));
    memory.observe(true, snapshot(GEOMETRY_B, false));
    memory.observe(true, snapshot(GEOMETRY_A, false));
    memory.observe(true, snapshot(GEOMETRY_FULL, true));
    assert_eq!(latest_text(&memory).as_deref(), Some(WINDOW_A_MAXIMIZED));
}

#[test]
fn m7_minimizing_a_maximized_window_changes_nothing() {
    let mut memory = WindowMemory::new(None);
    memory.observe(true, snapshot(GEOMETRY_A, false));
    memory.observe(true, snapshot(GEOMETRY_FULL, true));
    memory.observe(false, snapshot(GEOMETRY_B, false));
    let mut storage = FakeStorage::default();
    layout_memory::save(&mut storage, memory.latest(), PaneSizes::default(), false);
    assert_eq!(storage.value("window"), Some(WINDOW_A_MAXIMIZED));
}

#[test]
fn m2_a_window_that_starts_maximized_keeps_the_given_normal_geometry_over_restarts() {
    // 初回は、`place_first_window` が返した位置と大きさを `normal` に渡す
    let mut normal = Some(geometry(GEOMETRY_A));
    for start in 1..=3 {
        let mut memory = WindowMemory::new(normal);
        memory.observe(true, snapshot(GEOMETRY_FULL, true));
        let mut storage = FakeStorage::default();
        layout_memory::save(&mut storage, memory.latest(), PaneSizes::default(), false);
        assert_eq!(
            storage.value("window"),
            Some(WINDOW_A_MAXIMIZED),
            "{start} 回目"
        );
        // 次の起動は、書いた値を読み直して始める
        let saved = layout_memory::load(Some(&storage));
        normal = layout_memory::normal_geometry_or_place(saved.window.as_ref(), || None);
    }
}

// ---- M3: 上段の高さと幅 ----

#[test]
fn m3_the_upper_height_and_the_widths_come_back_in_another_app() {
    let mut first = Fixture::new("layout-m3-first");
    let app = first.harness.state_mut();
    app.set_preferred_upper_height(200.0);
    app.set_pane_widths(300.0, 400.0);
    first.harness.run();
    let mut storage = FakeStorage::default();
    eframe::App::save(first.harness.state_mut(), &mut storage);
    assert_eq!(storage.value("upper_pane_height"), Some("200.0"));
    assert_eq!(storage.value("track_list_width"), Some("300.0"));
    assert_eq!(storage.value("side_pane_width"), Some("400.0"));

    let saved = layout_memory::load(Some(&storage));
    let mut second = launch("layout-m3-second", 800.0, saved.panes);
    second.harness.run();
    assert_close(second.upper(), 200.0, "上段の高さ");
    assert_close(second.app().track_list_width(), 300.0, "トラック一覧の幅");
    assert_close(second.app().side_pane_width(), 400.0, "右ペインの幅");
}

#[test]
fn m3_a_shrunk_upper_pane_is_saved_with_its_original_height() {
    let mut height = 800.0;
    let mut launched = launch("layout-m3-shrunk", height, panes(Some(200.0), None, None));
    // (左の列の高さ, 画面の上段, 画面の下段)。 最後は、最大化のように大きいウィンドウ
    for (column, upper, lower) in [
        (321.0, 200.0, 121.0),
        (320.0, 200.0, 120.0),
        (300.0, 180.0, 120.0),
        (900.0, 200.0, 700.0),
    ] {
        launched.set_column(&mut height, column);
        assert_close(launched.upper(), upper, "画面の上段");
        assert_close(launched.lower(), lower, "画面の下段");
        assert_eq!(
            launched.save().value("upper_pane_height"),
            Some("200.0"),
            "列 {column} px"
        );
    }
}

// ---- M4: 上段の高さが決まる時点 ----

#[test]
fn m4_a_never_drawn_app_does_not_write_the_upper_height() {
    let tmp = TempDir::new("layout-m4-never");
    let mut app = fake_app(&tmp);
    let mut storage = FakeStorage::default();
    eframe::App::save(&mut app, &mut storage);
    assert_eq!(storage.keys(), ["side_pane_width", "track_list_width"]);
}

#[test]
fn m4_the_upper_height_is_written_only_after_a_240_px_column() {
    // 窓の高さ 350 px は、最初の描画の列が 239 px。 351 px は 240 px
    let mut short = launch("layout-m4-239", 350.0, PaneSizes::default());
    let storage = short.save();
    assert_eq!(storage.value("upper_pane_height"), None);
    assert_eq!(storage.value("track_list_width"), Some("200.0"));

    let mut enough = launch("layout-m4-240", 351.0, PaneSizes::default());
    assert_eq!(enough.save().value("upper_pane_height"), Some("120.0"));

    // 後から 240 px の列で描くと、決めて書く
    let mut height = 350.0;
    short.set_column(&mut height, 240.0);
    assert_eq!(short.save().value("upper_pane_height"), Some("120.0"));
}

#[test]
fn m4_a_loaded_upper_height_is_not_decided_again() {
    let mut height = 800.0;
    let mut launched = launch("layout-m4-loaded", height, panes(Some(200.0), None, None));
    assert_eq!(launched.app().preferred_upper_height(), Some(200.0));
    for column in [900.0, 500.0] {
        launched.set_column(&mut height, column);
        assert_close(launched.upper(), 200.0, "画面の上段");
        assert_eq!(launched.app().preferred_upper_height(), Some(200.0));
    }
}

// ---- M5: 隠したペイン ----

#[test]
fn m5_hidden_panes_keep_their_widths() {
    let mut first = Fixture::new("layout-m5-first");
    first.harness.state_mut().set_pane_widths(300.0, 400.0);
    first.harness.run();
    first.toggle_panel("トラック一覧");
    first.toggle_panel("右ペイン");
    let mut storage = FakeStorage::default();
    eframe::App::save(first.harness.state_mut(), &mut storage);
    assert_eq!(storage.value("track_list_width"), Some("300.0"));
    assert_eq!(storage.value("side_pane_width"), Some("400.0"));
    // 下段の高さのキーはない
    assert_eq!(
        storage.keys(),
        ["side_pane_width", "track_list_width", "upper_pane_height"]
    );

    let mut second = Fixture::new("layout-m5-second");
    second.toggle_panel("トラック一覧");
    second.toggle_panel("右ペイン");
    let saved = layout_memory::load(Some(&storage));
    second.harness.state_mut().restore_panes(saved.panes);
    second.harness.run();
    second.toggle_panel("トラック一覧");
    second.toggle_panel("右ペイン");
    assert_close(second.app().track_list_width(), 300.0, "トラック一覧の幅");
    assert_close(second.app().side_pane_width(), 400.0, "右ペインの幅");
}

// ---- M6: 最小化 ----

#[test]
fn m6_a_minimized_window_is_not_observed_and_the_last_value_is_saved() {
    let tmp = TempDir::new("layout-m6");
    let mut app = fake_app(&tmp);
    app.window_memory_mut()
        .observe(true, snapshot(GEOMETRY_A, false));
    let mut taken = false;
    app.window_memory_mut().observe(false, |last| {
        taken = true;
        snapshot(GEOMETRY_B, false)(last)
    });
    assert!(!taken, "取ってよくない間は写しを取らない");
    let mut storage = FakeStorage::default();
    // 最小化の間に eframe が書く値は壊れている
    eframe_save(
        &mut app,
        &mut storage,
        "(normal_geometry:(outer_position_pixels:Some((x:-32000.0,y:-32000.0)),scale_factor:1.0,inner_size_points:(x:0.0,y:0.0)),fullscreen:false,maximized:false)",
    );
    assert_eq!(storage.value("window"), Some(WINDOW_A));
}

// ---- R1: 記憶がない ----

#[test]
fn r1_without_a_stored_value_everything_starts_as_the_first_run() {
    let empty = FakeStorage::default();
    let cases: [Option<&dyn Storage>; 2] = [None, Some(&empty)];
    for storage in cases {
        let saved = layout_memory::load(storage);
        assert_eq!(saved.panes, panes(None, None, None));
        assert!(saved.window.is_none());

        let mut placed = 0;
        let normal = layout_memory::normal_geometry_or_place(saved.window.as_ref(), || {
            placed += 1;
            Some(geometry(GEOMETRY_A))
        });
        assert_eq!(placed, 1);
        assert_eq!(
            normal.as_ref().map(geometry_text).as_deref(),
            Some(GEOMETRY_A)
        );

        // 最初の描画の列 (689 px) の 4 割が上段の元の高さになり、幅は既定のまま
        let launched = launch("layout-r1", 800.0, saved.panes);
        assert_eq!(launched.app().preferred_upper_height(), Some(275.6));
        assert_close(launched.app().track_list_width(), 200.0, "トラック一覧の幅");
        assert_close(launched.app().side_pane_width(), 280.0, "右ペインの幅");
    }
}

// ---- R2: 値ごとに独立に読む ----

#[test]
fn r2_a_missing_or_unreadable_value_is_the_only_one_forgotten() {
    let expected = |missing: &str| {
        (
            (missing != "window").then(|| WINDOW_A.to_string()),
            panes(
                (missing != "upper_pane_height").then_some(200.0),
                (missing != "track_list_width").then_some(300.0),
                (missing != "side_pane_width").then_some(400.0),
            ),
        )
    };
    let read = |storage: &FakeStorage| {
        let saved = layout_memory::load(Some(storage));
        (saved.window.as_ref().map(settings_text), saved.panes)
    };
    assert_eq!(read(&FakeStorage::with(&full_storage())), expected(""));
    for (key, _) in full_storage() {
        let mut absent = FakeStorage::with(&full_storage());
        absent.values.remove(key);
        assert_eq!(read(&absent), expected(key), "{key} がない");

        let mut unreadable = FakeStorage::with(&full_storage());
        unreadable
            .values
            .insert(key.to_string(), "\"abc\"".to_string());
        assert_eq!(read(&unreadable), expected(key), "{key} を復号できない");
    }
}

#[test]
fn r2_the_first_run_placement_runs_only_without_a_readable_window() {
    let readable = settings(WINDOW_A_MAXIMIZED);
    let mut placed = 0;
    let normal = layout_memory::normal_geometry_or_place(Some(&readable), || {
        placed += 1;
        Some(geometry(GEOMETRY_B))
    });
    assert_eq!(placed, 0);
    assert_eq!(
        normal.as_ref().map(geometry_text).as_deref(),
        Some(GEOMETRY_A)
    );

    let unreadable = layout_memory::load(Some(&FakeStorage::with(&[("window", "\"abc\"")])));
    let normal = layout_memory::normal_geometry_or_place(unreadable.window.as_ref(), || {
        placed += 1;
        Some(geometry(GEOMETRY_B))
    });
    assert_eq!(placed, 1);
    assert_eq!(
        normal.as_ref().map(geometry_text).as_deref(),
        Some(GEOMETRY_B)
    );
}

// ---- R3: 範囲の外の値と有限でない値 ----

#[test]
fn r3_the_upper_height_is_raised_to_120_and_a_tall_one_is_kept() {
    // (保存した値, 元の高さ, 左の列が 600 px のときの画面の上段)。 大きすぎる値は、下段が 120 px 残る高さで表示する
    for (stored, preferred, shown) in [
        ("119.0", 120.0, 120.0),
        ("120.0", 120.0, 120.0),
        ("5000.0", 5000.0, 480.0),
    ] {
        let saved = layout_memory::load(Some(&FakeStorage::with(&[("upper_pane_height", stored)])));
        let mut height = 800.0;
        let mut launched = launch("layout-r3-upper", height, saved.panes);
        launched.set_column(&mut height, 600.0);
        assert_eq!(
            launched.app().preferred_upper_height(),
            Some(preferred),
            "{stored}"
        );
        assert_close(launched.upper(), shown, stored);
    }
}

#[test]
fn r3_the_widths_are_rounded_into_their_ranges() {
    // (キー, 保存した値, 画面の幅)
    let cases = [
        ("track_list_width", "119.0", 120.0),
        ("track_list_width", "120.0", 120.0),
        ("track_list_width", "480.0", 480.0),
        ("track_list_width", "481.0", 480.0),
        ("side_pane_width", "199.0", 200.0),
        ("side_pane_width", "200.0", 200.0),
        ("side_pane_width", "480.0", 480.0),
        ("side_pane_width", "481.0", 480.0),
    ];
    for (key, stored, shown) in cases {
        let saved = layout_memory::load(Some(&FakeStorage::with(&[(key, stored)])));
        let launched = launch("layout-r3-width", 800.0, saved.panes);
        let width = if key == "track_list_width" {
            launched.app().track_list_width()
        } else {
            launched.app().side_pane_width()
        };
        assert_close(width, shown, &format!("{key} = {stored}"));
    }
}

#[test]
fn r3_a_value_that_is_not_finite_is_forgotten() {
    for stored in ["inf", "-inf", "NaN"] {
        for key in ["upper_pane_height", "track_list_width", "side_pane_width"] {
            let mut storage = FakeStorage::with(&full_storage());
            storage.values.insert(key.to_string(), stored.to_string());
            assert_eq!(
                layout_memory::load(Some(&storage)).panes,
                panes(
                    (key != "upper_pane_height").then_some(200.0),
                    (key != "track_list_width").then_some(300.0),
                    (key != "side_pane_width").then_some(400.0),
                ),
                "{key} = {stored}"
            );
        }
    }
}

// ---- R4: 読めない値の書き直し ----

#[test]
fn r4_a_save_rewrites_unreadable_values() {
    let mut storage = FakeStorage::with(&[
        ("window", "\"abc\""),
        ("upper_pane_height", "\"abc\""),
        ("track_list_width", "NaN"),
        ("side_pane_width", "\"abc\""),
    ]);
    let saved = layout_memory::load(Some(&storage));
    let mut launched = launch("layout-r4", 800.0, saved.panes);
    let app = launched.harness.state_mut();
    app.window_memory_mut()
        .observe(true, snapshot(GEOMETRY_A, false));
    eframe::App::save(app, &mut storage);

    let again = layout_memory::load(Some(&storage));
    assert_eq!(
        again.window.as_ref().map(settings_text).as_deref(),
        Some(WINDOW_A)
    );
    assert_eq!(again.panes, panes(Some(275.6), Some(200.0), Some(280.0)));
}

#[test]
fn r4_an_unreadable_upper_height_is_removed_while_undecided() {
    let tmp = TempDir::new("layout-r4-undecided");
    let mut app = fake_app(&tmp);
    let mut storage = FakeStorage::with(&[("upper_pane_height", "\"abc\"")]);
    eframe::App::save(&mut app, &mut storage);
    assert_eq!(storage.value("upper_pane_height"), None);
}

// ---- F2: 終了のときは必ず書く ----

#[test]
fn f2_only_a_forced_save_of_the_same_values_marks_the_storage_changed() {
    let sizes = panes(Some(200.0), Some(300.0), Some(400.0));
    let window = settings(WINDOW_A);
    let mut storage = FakeStorage::default();
    layout_memory::save(&mut storage, Some(&window), sizes, false);
    assert!(storage.take_dirty(), "最初の保存");

    layout_memory::save(&mut storage, Some(&window), sizes, false);
    assert!(!storage.take_dirty(), "同じ値");

    layout_memory::save(&mut storage, Some(&window), sizes, true);
    assert!(storage.take_dirty(), "同じ値でも必ず書く");
    assert_eq!(storage.value("track_list_width"), Some("300.0"));
}

#[test]
fn f2_the_save_while_exiting_is_forced() {
    let mut fixture = Fixture::new("layout-f2-exit");
    let mut storage = FakeStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    storage.take_dirty();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    assert!(!storage.take_dirty(), "終了の前は、同じ値を書き直さない");

    fixture.request_close();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    assert!(storage.take_dirty(), "終了の途中は必ず書く");
}

#[test]
fn f2_the_save_after_a_cancelled_exit_is_not_forced() {
    let mut fixture = Fixture::new("layout-f2-cancel");
    let path = fixture.tmp.write("a.wav", &l1_wav());
    fixture.load(&path);
    let mut storage = FakeStorage::default();
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    storage.take_dirty();

    fixture.request_close();
    assert!(fixture.has_label(CONFIRM), "未保存の変更の確認を出す");
    fixture.click_button("キャンセル");
    eframe::App::save(fixture.harness.state_mut(), &mut storage);
    assert!(!storage.take_dirty());
}

// ---- L2: 読めない値のログ ----

#[test]
fn l2_each_unreadable_or_non_finite_value_writes_one_warning() {
    let dir = TempDir::new("layout-l2");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    layout_memory::load(Some(&FakeStorage::with(&[
        ("window", "\"abc\""),
        ("upper_pane_height", "NaN"),
        ("track_list_width", "\"abc\""),
        ("side_pane_width", "inf"),
    ])));

    let text = written(&logging, dir.path());
    let lines = lines_with(&text, "saved layout value");
    assert_eq!(lines.len(), 4, "{text}");
    for key in [
        "key=window",
        "key=upper_pane_height",
        "key=track_list_width",
        "key=side_pane_width",
    ] {
        let of_key = lines_with(&text, key);
        assert_eq!(of_key.len(), 1, "{key}: {text}");
        assert!(of_key[0].contains(" WARN "), "{}", of_key[0]);
        assert!(
            of_key[0].contains("utattemix::layout_memory"),
            "{}",
            of_key[0]
        );
    }
}

#[test]
fn l2_missing_keys_write_nothing() {
    let dir = TempDir::new("layout-l2-missing");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());

    layout_memory::load(None);
    layout_memory::load(Some(&FakeStorage::default()));
    layout_memory::load(Some(&FakeStorage::with(&full_storage())));
    tracing::warn!("sentinel");

    let text = written(&logging, dir.path());
    // ログが書かれていることを確かめたうえで、記憶の行がないことを確かめる
    assert_eq!(lines_with(&text, "sentinel").len(), 1, "{text}");
    assert!(!text.contains("utattemix::layout_memory"), "{text}");
    assert!(!text.contains("saved layout value"), "{text}");
}

#[test]
fn l2_a_missing_file_and_a_plain_file_write_nothing() {
    let dir = TempDir::new("layout-l2-file-quiet");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());
    let settings = TempDir::new("layout-l2-file-quiet-settings");

    // ファイルがないパスと、親のフォルダがないパス
    layout_memory::warn_if_unreadable(&settings.path().join("window_layout.ron"));
    layout_memory::warn_if_unreadable(&settings.path().join("missing").join("window_layout.ron"));
    // 普通のファイル
    layout_memory::warn_if_unreadable(&settings.write("window_layout.ron", b"{}"));
    tracing::warn!("sentinel");

    let text = written(&logging, dir.path());
    assert_eq!(lines_with(&text, "sentinel").len(), 1, "{text}");
    assert_eq!(text.lines().count(), 1, "{text}");
}

#[test]
fn l2_a_file_that_cannot_be_opened_writes_one_warning() {
    let dir = TempDir::new("layout-l2-file-blocked");
    let logging = start_in(dir.path(), 4242);
    keep_interest_dispatch();
    let _guard = tracing::dispatcher::set_default(&logging.dispatch());
    let settings = TempDir::new("layout-l2-file-blocked-settings");
    // 同じ名前のフォルダは、あるのに開けない
    let path = settings.path().join("window_layout.ron");
    std::fs::create_dir(&path).unwrap();

    layout_memory::warn_if_unreadable(&path);

    let text = written(&logging, dir.path());
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(lines[0].contains(" WARN "), "{}", lines[0]);
    assert!(
        lines[0].contains("utattemix::layout_memory"),
        "{}",
        lines[0]
    );
    assert!(
        lines[0].contains("saved layout file cannot be opened"),
        "{}",
        lines[0]
    );
    assert!(lines[0].contains("window_layout.ron"), "{}", lines[0]);
}
