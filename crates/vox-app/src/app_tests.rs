//! 画面のテスト (feature doc の `### 画面 (egui_kittest)`、`### エラー表示 (egui_kittest)`、
//! `### タイムライン` の V8・V12・V20・V22・V23)。
//!
//! 期待値は feature doc の表の literal。 ファイルは一時フォルダに書き、キャッシュフォルダにも一時フォルダを与える。
//! 止まる偽の処理は `observer_hook` で差し込み、同期はチャンネルと条件変数で取る (待ちの上限は止まったテストを
//! 失敗させるためだけに使う)。

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Event, Modifiers, MouseWheelUnit, Pos2, Shape, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, HarnessBuilder};
use vox_core::test_doubles::stop::{StopHandle, StopSignal};
use vox_core::{
    AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, FakeOutput, FileOps, Flow,
    JobId, LoadObserver, ObserverHook, ReadSeek, RealFileOps, Seconds, Session, SessionConfig,
    Stage, TrackRole, fake_device,
};
use vox_testkit::wav_pcm16;

use crate::app::VoxApp;
use crate::file_dialog::FileDialog;
use crate::fonts;
use crate::os_features::{OsFeatures, WindowsVersion};
use crate::timeline::{PLAYHEAD_COLOR, TICK_COLOR};

mod analysis;
mod audio;
mod auto_correction;
mod auto_correction_layout;
mod autosave;
mod bar_lines;
mod beat_snap;
mod border_press;
mod cache_settings;
mod calibrate;
mod close_while_opening;
mod commit_after_save;
mod compare;
mod correction_off;
mod correction_result;
mod curve_draw;
mod dialog_rows;
mod disabled_reasons_notes;
mod disabled_reasons_rest;
mod drop_load;
mod edit_during_save;
mod export;
mod export_hints;
mod export_no_freeze;
mod extended_source;
mod fonts_layout;
mod grab_cursor;
mod guide;
mod guide_correction_text;
mod guide_heading;
mod guide_manual_step;
mod guide_status;
mod history_order;
mod hover_hints;
mod icon_button_disabled;
mod inspector;
mod irreversible_hints;
mod job_row;
mod karaoke_analysis;
mod key_difference_guide;
mod key_select;
mod lane;
mod lane_drag_text;
mod layout_and_hints;
mod layout_memory;
mod license_window;
mod loading_hints;
mod logging;
mod loop_from_selection;
mod loop_range;
mod loudness_graph;
mod manual_line;
mod menu;
mod note_selection;
mod onset_edit;
mod original_group;
mod other_vocal_overlay;
mod overwrite_manual;
mod panes;
mod percent_press;
mod pitch_centering;
mod pitch_move;
mod pitch_position;
mod playback_paging;
mod pointer_and_zoom;
mod project;
mod recent;
mod reference_analysis;
mod reference_guide;
mod reference_overlay;
mod relink_slider_frame;
mod remaining_text;
mod return_button_guard;
mod return_to_playhead;
mod rhea_layout;
mod rhea_menus;
mod rhea_sizes;
mod rhea_unchanged;
mod rhea_widgets;
mod rhea_windows;
mod scale_slider;
mod scrollbar;
mod selection_band;
mod separation_models;
mod shortcut_window;
mod shortcuts;
mod slider_focus;
mod slider_keys;
mod snap_unit;
mod source_not_saved;
mod split_merge_mute;
mod switch_confirm;
mod switch_waits;
mod tempo_window;
mod theme;
mod time_map_view;
mod time_types;
mod timing_correction;
mod timing_drag;
mod timing_menu;
mod timing_nudge;
mod toolbar;
mod track_key;
mod track_row;
mod ui_actions;
mod usage_window;
mod version_window;
mod vocal_alignment;
mod vocal_editor;
mod vocal_separation;

use ui_actions::text_in;

/// 役割の色の literal (feature doc f020 の `### 役割の色`)。 波形の縦線とトラック一覧の帯の色。
const COVER_VOCAL_COLOR: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const KARAOKE_COLOR: Color32 = Color32::from_rgb(0x4F, 0xD1, 0xC5);
const ORIGINAL_MIX_COLOR: Color32 = Color32::from_rgb(0xB7, 0x9C, 0xFF);
const ORIGINAL_VOCAL_COLOR: Color32 = Color32::from_rgb(0x72, 0x7E, 0xF4);
const ORIGINAL_KARAOKE_COLOR: Color32 = Color32::from_rgb(0xB8, 0xD4, 0x5A);
/// 5 つの役割の色 (波形を見つけるときに、どの役割の色でもよい場合に使う)。
const ROLE_COLORS: [Color32; 5] = [
    COVER_VOCAL_COLOR,
    KARAOKE_COLOR,
    ORIGINAL_MIX_COLOR,
    ORIGINAL_VOCAL_COLOR,
    ORIGINAL_KARAOKE_COLOR,
];

/// 待ちの上限。 止まったテストを失敗させるためだけに使う。
const WAIT_LIMIT: Duration = Duration::from_secs(30);

// ---- 一時フォルダと WAV ----

/// 残したセッションのキャッシュと設定のフォルダ名を分ける連番 (`autosave.rs`)。
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// テストごとの一時フォルダ (`vox_testkit::TempDir`) に、キャッシュとファイルを扱う関数を足したもの。
struct TempDir {
    dir: vox_testkit::TempDir,
}

impl TempDir {
    #[track_caller]
    fn new(label: &str) -> TempDir {
        TempDir {
            dir: vox_testkit::TempDir::new(label),
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn cache_dir(&self) -> PathBuf {
        self.path().join("cache")
    }

    #[track_caller]
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// `pcm` フォルダの `.pcm.tmp` で終わるファイル名。
    fn tmp_files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.cache_dir().join("pcm")) else {
            return Vec::new();
        };
        entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".pcm.tmp"))
            .collect()
    }
}

/// feature doc L1: 16 bit、モノラル、44100 Hz、サンプル `[0, 16384, -32768, 32767]`。
fn l1_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &[0, 16384, -32768, 32767])
}

/// 8000 Hz、モノラルで `seconds` 秒の無音の WAV。 `peaks` に (フレーム番号, 値) を指定した位置だけ値を置く。
fn silent_wav(seconds: u32, peaks: &[(usize, i16)]) -> Vec<u8> {
    let mut samples = vec![0i16; seconds as usize * 8000];
    for &(index, value) in peaks {
        samples[index] = value;
    }
    wav_pcm16(1, 8000, &samples)
}

// ---- 偽のファイル選択 ----

/// テストが次の答えを積むファイル選択。 空なら `None` (キャンセル) を返す。 保存用、フォルダの選択、書き出し先の
/// 選択は別の列で、呼ばれた回数を数える (書き出し先は、渡されたファイル名を記録する)。
#[derive(Clone, Default)]
struct FakeDialog {
    answers: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
    save_answers: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
    folder_answers: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
    save_calls: Arc<AtomicUsize>,
    folder_calls: Arc<AtomicUsize>,
    export_answers: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
    export_names: Arc<Mutex<Vec<String>>>,
    audio_titles: Arc<Mutex<Vec<String>>>,
}

impl FakeDialog {
    fn push(&self, answer: Option<PathBuf>) {
        self.answers.lock().unwrap().push_back(answer);
    }

    /// 保存用のダイアログの次の答え。
    fn push_save(&self, answer: Option<PathBuf>) {
        self.save_answers.lock().unwrap().push_back(answer);
    }

    /// フォルダの選択の次の答え。
    fn push_folder(&self, answer: Option<PathBuf>) {
        self.folder_answers.lock().unwrap().push_back(answer);
    }

    /// 保存用のダイアログが呼ばれた回数。
    fn save_calls(&self) -> usize {
        self.save_calls.load(Ordering::SeqCst)
    }

    /// フォルダの選択が呼ばれた回数。
    fn folder_calls(&self) -> usize {
        self.folder_calls.load(Ordering::SeqCst)
    }

    /// 書き出し先のダイアログの次の答え。
    fn push_export(&self, answer: Option<PathBuf>) {
        self.export_answers.lock().unwrap().push_back(answer);
    }

    /// 書き出し先のダイアログが呼ばれた回数。
    fn export_calls(&self) -> usize {
        self.export_names.lock().unwrap().len()
    }

    /// `pick_audio` に渡された題 (呼ばれた順)。
    fn audio_titles(&self) -> Vec<String> {
        self.audio_titles.lock().unwrap().clone()
    }

    /// 書き出し先のダイアログに渡されたファイル名 (呼ばれた順)。
    fn export_names(&self) -> Vec<String> {
        self.export_names.lock().unwrap().clone()
    }
}

impl FileDialog for FakeDialog {
    fn pick_audio(&mut self, title: &str) -> Option<PathBuf> {
        self.audio_titles.lock().unwrap().push(title.to_string());
        self.answers.lock().unwrap().pop_front().flatten()
    }

    fn pick_save_project(&mut self) -> Option<PathBuf> {
        self.save_calls.fetch_add(1, Ordering::SeqCst);
        self.save_answers.lock().unwrap().pop_front().flatten()
    }

    fn pick_project_folder(&mut self) -> Option<PathBuf> {
        self.folder_calls.fetch_add(1, Ordering::SeqCst);
        self.folder_answers.lock().unwrap().pop_front().flatten()
    }

    fn pick_export_file(&mut self, default_name: &str) -> Option<PathBuf> {
        self.export_names
            .lock()
            .unwrap()
            .push(default_name.to_string());
        self.export_answers.lock().unwrap().pop_front().flatten()
    }
}

// ---- 偽の OS の機能 ----

/// 呼び出しを覚える偽の OS の機能。 `fail_folder`・`fail_link`・`fail_copy` が真なら、それぞれ、フォルダを開けない、
/// リンクを開けない、コピーできないと答える。 Windows の版は `version` を返す (初めは 10.0.26100)。
#[derive(Clone)]
pub(crate) struct FakeOs {
    opened: Arc<Mutex<Vec<PathBuf>>>,
    links: Arc<Mutex<Vec<String>>>,
    copied: Arc<Mutex<Vec<String>>>,
    version: Arc<Mutex<Option<WindowsVersion>>>,
    fail_folder: Arc<AtomicBool>,
    fail_link: Arc<AtomicBool>,
    fail_copy: Arc<AtomicBool>,
}

impl Default for FakeOs {
    fn default() -> Self {
        FakeOs {
            opened: Arc::default(),
            links: Arc::default(),
            copied: Arc::default(),
            version: Arc::new(Mutex::new(Some(WindowsVersion {
                major: 10,
                minor: 0,
                build: 26100,
            }))),
            fail_folder: Arc::default(),
            fail_link: Arc::default(),
            fail_copy: Arc::default(),
        }
    }
}

impl FakeOs {
    /// 開いたフォルダ (呼ばれた順)。
    fn opened(&self) -> Vec<PathBuf> {
        self.opened.lock().unwrap().clone()
    }

    /// 開いたリンク (呼ばれた順)。
    fn links(&self) -> Vec<String> {
        self.links.lock().unwrap().clone()
    }

    /// コピーした文 (呼ばれた順)。
    fn copied(&self) -> Vec<String> {
        self.copied.lock().unwrap().clone()
    }
}

impl OsFeatures for FakeOs {
    fn open_folder(&self, folder: &Path) -> bool {
        self.opened.lock().unwrap().push(folder.to_path_buf());
        !self.fail_folder.load(Ordering::SeqCst)
    }

    fn open_link(&self, url: &str) -> bool {
        self.links.lock().unwrap().push(url.to_string());
        !self.fail_link.load(Ordering::SeqCst)
    }

    fn copy_text(&self, text: &str) -> bool {
        self.copied.lock().unwrap().push(text.to_string());
        !self.fail_copy.load(Ordering::SeqCst)
    }

    fn windows_version(&self) -> Option<WindowsVersion> {
        *self.version.lock().unwrap()
    }
}

// ---- 止まる偽の処理 ----

/// デコードの処理済みの割合が 0.5 以上になった最初の通知で、再開されるまで止まる。
struct Stopper {
    signal: Arc<StopSignal>,
}

impl LoadObserver for Stopper {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage == Stage::Decode && fraction >= 0.5 {
            self.signal.fire();
        }
        Flow::Continue
    }
}

type StopHandles = Arc<Mutex<Vec<Arc<StopHandle>>>>;

/// ジョブごとに、デコードの割合 0.5 で止まる偽の処理を差し込む口。 手はジョブを始めた順に入る。
fn stopping_hook() -> (ObserverHook, StopHandles) {
    let handles: StopHandles = Arc::new(Mutex::new(Vec::new()));
    let pushed = Arc::clone(&handles);
    let hook: ObserverHook = Arc::new(move |_id: JobId| {
        let (signal, handle) = StopSignal::new();
        pushed.lock().unwrap().push(handle);
        Arc::new(Stopper { signal }) as Arc<dyn LoadObserver>
    });
    (hook, handles)
}

/// 元ファイルを読まずに L1 の WAV と同じサンプルを、読み終えたバイト位置が `len` の半分と `len` の 2 回に分けて渡す
/// (デコードの処理済みの割合 0.5 の通知を作る)。
struct HalfwayDecoder;

impl Decoder for HalfwayDecoder {
    fn decode(
        &self,
        _src: &mut dyn ReadSeek,
        len: u64,
        sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError> {
        let format = AudioFormat {
            sample_rate: 44100,
            channels: 1,
        };
        sink.format(format)?;
        sink.samples(&[0.0, 0.5], len / 2)?;
        sink.samples(&[-1.0, 0.999_969_5], len)?;
        Ok(format)
    }
}

// ---- 偽のファイル操作 (E7) ----

/// `locked.wav` は開くと権限エラー、`flaky.wav` は 2 回目の読み取りで I/O エラーを返す。
struct FlakyFs;

/// 1 回目の読み取りだけ成功し、2 回目以降は I/O エラーを返す。
struct SecondReadFails {
    inner: Box<dyn ReadSeek + Send>,
    reads: usize,
}

impl Read for SecondReadFails {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        if self.reads >= 2 {
            return Err(io::Error::other("読み取りの失敗 (テスト)"));
        }
        self.inner.read(buf)
    }
}

impl Seek for SecondReadFails {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl FileOps for FlakyFs {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name == "locked.wav" {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let real = RealFileOps.open_read(path)?;
        if name == "flaky.wav" {
            return Ok(Box::new(SecondReadFails {
                inner: real,
                reads: 0,
            }));
        }
        Ok(real)
    }
}

// ---- 書体 ----

/// アプリと同じ書体と Style (`theme::apply`) を、最初のフレームの前に当てるように組み立てる (`VoxApp::new` と同じ)。
/// 日本語と記号の書体の両方がある環境では、足りない文字を失敗にする。
fn with_app_fonts<State>(builder: HarnessBuilder<State>) -> HarnessBuilder<State> {
    with_fonts_and_setup(builder, crate::theme::apply)
}

/// アプリと同じ書体を読み、`setup` を最初のフレームの前に呼ぶように組み立てる。
fn with_fonts_and_setup<State>(
    builder: HarnessBuilder<State>,
    setup: impl FnOnce(&egui::Context) + 'static,
) -> HarnessBuilder<State> {
    let fonts = fonts::read_system_fonts(&fonts::default_font_dir());
    let has_font = fonts.japanese.is_some() && fonts.symbol.is_some();
    let definitions = fonts::font_definitions(fonts);
    let builder = builder.with_context_setup(move |ctx| {
        ctx.set_fonts(definitions);
        setup(ctx);
    });
    if has_font {
        builder
    } else {
        builder.allow_missing_glyphs()
    }
}

/// `size` px の文字 1 行の高さ。 先頭の書体 (Segoe UI があるかどうか) で変わる。
fn text_row_height(ctx: &egui::Context, size: f32) -> f32 {
    ctx.fonts_mut(|fonts| {
        let font_id = egui::FontId::proportional(size);
        fonts
            .layout_no_wrap("0".to_owned(), font_id, Color32::WHITE)
            .size()
            .y
    })
}

// ---- 画面の準備 ----

/// ウィンドウの最初の大きさ。
const INITIAL_SIZE: egui::Vec2 = egui::Vec2::new(1400.0, 800.0);

/// 数値の比較の許容誤差 (px)。 ウィンドウの大きさの調整で生じる浮動小数点の丸め。
const EPSILON: f64 = 1e-3;

struct Fixture {
    harness: Harness<'static, VoxApp>,
    tmp: TempDir,
    dialog: FakeDialog,
    stops: StopHandles,
    size: egui::Vec2,
    /// 起動して落ち着いた時点の (上段, 下段) の高さ。 準備で上段の元の高さを差し替える前の値。
    startup_pane_heights: (f32, f32),
}

/// 位置の literal が前提にする、下段の高さ (px)。 直す前の書体で、メニューバーを 28 px にする前の最初の描画の
/// 左の列の高さ (705 px) の 0.6 倍。
const PREPARED_LOWER_HEIGHT: f32 = 423.0;

impl Fixture {
    fn new(label: &str) -> Fixture {
        Self::with_config(label, |_, _| {})
    }

    /// 偽の部品を差し込んだセッションの設定で起動する。
    fn with_config(label: &str, setup: impl FnOnce(&mut SessionConfig, &TempDir)) -> Fixture {
        Self::with_parts(label, setup, |_, _| {}, |app| app)
    }

    /// `with_config` に加え、セッションを作った後 (アプリを作る前) に `prepare_session` で組み込みをし、
    /// アプリを作った後に `customize_app` で差し替える。
    fn with_parts(
        label: &str,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
        prepare_session: impl FnOnce(&mut Session, &TempDir),
        customize_app: impl FnOnce(VoxApp) -> VoxApp,
    ) -> Fixture {
        Self::with_parts_and_theme(label, setup, prepare_session, customize_app, None)
    }

    /// egui の `ThemePreference` を `theme` (Light または Dark) に設定して起動する (OS の明暗の設定の代わり)。
    fn with_system_theme(label: &str, theme: egui::Theme) -> Fixture {
        Self::with_parts_and_theme(label, |_, _| {}, |_, _| {}, |app| app, Some(theme))
    }

    /// `with_parts` に加え、`system_theme` があれば、egui の `ThemePreference` をそのテーマにして harness を起動する。
    fn with_parts_and_theme(
        label: &str,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
        prepare_session: impl FnOnce(&mut Session, &TempDir),
        customize_app: impl FnOnce(VoxApp) -> VoxApp,
        system_theme: Option<egui::Theme>,
    ) -> Fixture {
        let mut fixture = Self::launch(
            label,
            INITIAL_SIZE,
            setup,
            prepare_session,
            customize_app,
            system_theme,
        );
        // 上段の元の高さは最初の描画の列の高さで決まり、次の描画でステータス表示の行が増えて列が低くなる分は下段が
        // 受ける。 位置の literal を保つため、下段が `PREPARED_LOWER_HEIGHT` になる元の高さを与える
        fixture.startup_pane_heights = (
            must(fixture.app().layout().upper, "upper").height(),
            must(fixture.app().layout().lower, "lower").height(),
        );
        fixture.prepare_lower_height(PREPARED_LOWER_HEIGHT);
        // 高さを指定しないテストのウィンドウは、表示の高さが 400 px になる大きさにする
        fixture.calibrate(None, 400.0);
        fixture
    }

    /// 大きさ `size` のウィンドウで起動して落ち着くまで描く。 上段の元の高さの差し替えも、大きさの合わせ込みもしない。
    fn launch(
        label: &str,
        size: egui::Vec2,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
        prepare_session: impl FnOnce(&mut Session, &TempDir),
        customize_app: impl FnOnce(VoxApp) -> VoxApp,
        system_theme: Option<egui::Theme>,
    ) -> Fixture {
        // OS のテーマを指定するテストは、アプリが自分で Style を当てることを確かめるので、先に当てない
        let builder = if system_theme.is_some() {
            with_fonts_and_setup(Harness::builder(), |_| {})
        } else {
            with_app_fonts(Harness::builder())
        };
        Self::launch_built(
            label,
            builder,
            size,
            setup,
            prepare_session,
            customize_app,
            system_theme,
        )
    }

    /// `launch` と同じ。 書体と表示倍率は `builder` に指定する。
    fn launch_built(
        label: &str,
        builder: HarnessBuilder<VoxApp>,
        size: egui::Vec2,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
        prepare_session: impl FnOnce(&mut Session, &TempDir),
        customize_app: impl FnOnce(VoxApp) -> VoxApp,
        system_theme: Option<egui::Theme>,
    ) -> Fixture {
        let tmp = TempDir::new(label);
        // 偽のデバイスと一時フォルダの設定で動かす (実デバイスと利用者の設定には触れない)
        let mut config = SessionConfig {
            cache_dir: tmp.cache_dir(),
            output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
            settings_dir: tmp.path().join("settings"),
            models_dir: tmp.path().join("models"),
            model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
            vocal_separator: vox_core::test_doubles::separation::FakeSeparator::answering(Ok(None)),
            auto_analyze: false,
            ..SessionConfig::default()
        };
        setup(&mut config, &tmp);
        let dialog = FakeDialog::default();
        let mut session = Session::new(config);
        prepare_session(&mut session, &tmp);
        // OS の機能は偽物にする (テストを動かす PC の Windows の版で結果が変わらないように)。 差し替えるテストは
        // `customize_app` で上書きする
        let app = VoxApp::with_parts(session, Box::new(dialog.clone()))
            .with_os_features(Box::new(FakeOs::default()));
        let app = customize_app(app);
        let mut builder = builder.with_size(size).with_max_steps(30);
        if let Some(theme) = system_theme {
            builder = builder.with_theme(theme);
        }
        let mut harness = builder.build_ui_state(|ui, app: &mut VoxApp| app.show(ui, None), app);
        harness.run();
        Fixture {
            harness,
            tmp,
            dialog,
            stops: Arc::new(Mutex::new(Vec::new())),
            size,
            startup_pane_heights: (0.0, 0.0),
        }
    }

    /// 止まる偽の処理を使うセッションで起動する。
    fn stopping(label: &str) -> Fixture {
        let (hook, stops) = stopping_hook();
        let mut fixture = Self::with_config(label, |config, _| {
            config.decoder = Arc::new(HalfwayDecoder);
            config.observer_hook = Some(hook);
        });
        fixture.stops = stops;
        fixture
    }

    fn app(&self) -> &VoxApp {
        self.harness.state()
    }

    fn session(&self) -> &Session {
        self.harness.state().session()
    }

    fn track_count(&self) -> usize {
        self.session().document().tracks().len()
    }

    fn has_label(&self, label: &str) -> bool {
        self.harness.query_by_label(label).is_some()
    }

    /// メニューバーのボタンを除いて、名前が `label` のノードがあるか (「再生」はメニューとツールバーの両方にある)。
    fn has_label_outside_menu_bar(&self, label: &str) -> bool {
        self.harness
            .query_all_by_label(label)
            .any(|node| !self.is_menu_bar_button(&node))
    }

    fn label_count(&self, label: &str) -> usize {
        self.harness.query_all_by_label(label).count()
    }

    /// 今のウィンドウの大きさで下段の高さが `height` になるように、上段の元の高さを与えて描き直す。
    fn prepare_lower_height(&mut self, height: f32) {
        let upper = must(self.app().layout().upper, "upper").height();
        let lower = must(self.app().layout().lower, "lower").height();
        self.harness
            .state_mut()
            .set_preferred_upper_height(upper + lower - height);
        self.harness.run();
    }

    /// ウィンドウの大きさを `size` にして描き直す。 下段の高さが変わらないように、ウィンドウの高さの差は上段の元の
    /// 高さに足す (高さを直接変えると、下段だけが伸び縮みする)。
    fn resize_keeping_lower_height(&mut self, size: egui::Vec2) {
        let upper = must(self.app().layout().upper, "upper").height();
        self.harness
            .state_mut()
            .set_preferred_upper_height(upper + (size.y - self.size.y));
        self.size = size;
        self.harness.set_size(size);
        self.harness.run();
    }

    /// ウィンドウを `extra` px 高くする (下段の高さは変えない)。 部品と欄が高くなって、下の部品が見えなくなる
    /// テストで使う。
    fn raise_window(&mut self, extra: f32) {
        self.resize_keeping_lower_height(self.size + vec2(0.0, extra));
    }

    /// 表示幅 `width` (指定したとき) と表示の高さ `height` になるようにウィンドウの大きさを合わせる
    /// (feature doc `## テスト`: 1 回描画して読み、差だけ変えてもう 1 回描画し、合ったことを確かめる)。
    /// 下段の高さは変えない (`resize_keeping_lower_height`)。
    ///
    /// 確かめに失敗したら、目標・ウィンドウの大きさの前後・測った値をメッセージに出す (`calibration_message`)。
    #[track_caller]
    fn calibrate(&mut self, width: Option<f64>, height: f64) {
        self.harness.run();
        let measured_before = (self.app().timeline_width(), self.app().lanes_view_height());
        let dw = width.map_or(0.0, |w| w - measured_before.0);
        let dh = height - measured_before.1;
        let size_before = self.size;
        let size = size_before + vec2(dw as f32, dh as f32);
        self.resize_keeping_lower_height(size);
        let report = CalibrationReport {
            target_width: width,
            target_height: height,
            size_before,
            size_after: size,
            measured_before,
            measured_after: (self.app().timeline_width(), self.app().lanes_view_height()),
        };
        if let Some(width) = width {
            assert_close(
                report.measured_after.0,
                width,
                &calibration_message("表示幅", &report),
            );
        }
        assert_close(
            report.measured_after.1,
            height,
            &calibration_message("表示の高さ", &report),
        );
    }

    /// 表示の高さを 400 px にして、表示幅も `width` にする。
    #[track_caller]
    fn calibrate_default(&mut self, width: Option<f64>) {
        self.calibrate(width, 400.0);
    }

    /// ノードが、メニューバーのボタンか (メニューバーはツールバーより上にある)。 メニューバーには「再生」のように、
    /// ツールバーのボタンと同じ名前のボタンがあるため、ボタンの検索 (`query_part`) はメニューバーのボタンを除く。
    /// メニューは `click_label` や `click_menu` で開く。
    fn is_menu_bar_button(&self, node: &egui_kittest::Node<'_>) -> bool {
        let toolbar_top = self.app().layout().toolbar.map(|rect| rect.top());
        node.accesskit_node().bounding_box().is_some()
            && toolbar_top.is_some_and(|top| node.rect().bottom() <= top)
            && in_menu_popup(node)
    }

    /// 役割が `role` で名前が `label` の部品 (メニューバーのボタンを除く)。 複数あれば失敗する。
    fn query_part<'a>(
        &'a self,
        role: egui::accesskit::Role,
        label: &'a str,
    ) -> Option<egui_kittest::Node<'a>> {
        let mut nodes = self
            .harness
            .query_all_by_role_and_label(role, label)
            .filter(|node| !self.is_menu_bar_button(node));
        let first = nodes.next();
        assert!(nodes.next().is_none(), "{role:?}「{label}」が 2 つ以上ある");
        first
    }

    /// ボタンの役割のノードだけを押す (トラックの行にも同じ文言のラベルがあるため)。
    fn click_button(&mut self, label: &str) {
        let button = self.query_part(egui::accesskit::Role::Button, label);
        assert!(button.is_some(), "「{label}」のボタンが表示されている");
        if let Some(button) = button {
            button.click();
        }
        self.harness.run();
    }

    fn click_label(&mut self, label: &str) {
        assert!(self.has_label(label), "「{label}」が表示されている");
        self.harness.get_by_label(label).click();
        self.harness.run();
    }

    /// メニュー「トラック」>「`item`を読み込む…」を選ぶ (`item` は役割の名前)。
    fn menu_load(&mut self, item: &str) {
        self.click_label("トラック");
        self.click_button(&format!("{item}を読み込む…"));
    }

    /// ジョブが終わる (すべて `poll` で反映される) まで描画する。
    fn wait_jobs(&mut self) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session().has_running_jobs() {
            self.harness.step();
            assert!(Instant::now() < deadline, "ジョブが終わらない");
            std::thread::yield_now();
        }
        self.harness.run();
    }

    /// 出力ストリームの開き直しの完了まで待ち、その結果が配置に落ち着くまで描画する。
    ///
    /// `Fixture::load` と同じ理由で必要になる。 開き直しの結果は次の描画で反映され、消えた (出た) 知らせの
    /// 分の配置は、その次の描画で落ち着く (Issue #141・#144)。 「新規プロジェクト」が確認なしで済んだ直後のように、
    /// ジョブを待たずに操作が完了する経路で使う。
    fn wait_reopen(&mut self) {
        self.settle();
        self.harness.run();
    }

    /// ジョブが終わるまで描画し、続けて出力ストリームの開き直しの完了まで待つ (`wait_reopen`)。
    /// 読み込み・開く・差し替えのジョブの終わりを待つ経路で使う。
    fn wait_jobs_and_reopen(&mut self) {
        self.wait_jobs();
        self.wait_reopen();
    }

    /// `path` を選ぶ答えを積み、`item` で読み込みを始める (ジョブの完了は待たない)。
    fn start_load(&mut self, item: &str, path: &Path) {
        self.dialog.push(Some(path.to_path_buf()));
        self.menu_load(item);
    }

    /// 歌ってみたボーカルとして読み込み、ジョブの完了と出力ストリームの開き直しの完了まで描画する。
    ///
    /// 出力デバイスのレートと違うレートの音源を読み込むと、ストリームの開き直しがワーカーで非同期に進み、
    /// 「歌ってみたボーカルがない」知らせはその完了後に消える (ステータス表示が 1 行減り、表示の高さが変わる)。
    /// 完了を待たないと、後の `calibrate` や操作の途中で表示の高さや部品の位置が変わる (Issue #141)。
    fn load(&mut self, path: &Path) {
        self.start_load("歌ってみたボーカル", path);
        self.wait_jobs();
        // 開き直しの結果は次の描画で反映され、消えた知らせの分の配置は、その次の描画で落ち着く
        self.settle();
        self.harness.run();
    }

    /// 長さ 20 秒のファイルを `count` 回読み込む。
    fn load_long_tracks(&mut self, count: usize) {
        let path = self.tmp.write("long.wav", &silent_wav(20, &[]));
        for _ in 0..count {
            self.load(&path);
        }
        assert_eq!(self.track_count(), count);
    }

    fn stop(&self, index: usize) -> Arc<StopHandle> {
        Arc::clone(&self.stops.lock().unwrap()[index])
    }

    // ---- ポインターとホイール ----

    /// 時間ルーラーの上の位置。
    fn ruler_pos(&self, x: f32) -> Pos2 {
        let ruler = must(self.app().layout().ruler, "ruler");
        Pos2::new(ruler.left() + x, ruler.center().y)
    }

    /// レーンの表示領域の上端から `dy` 下の位置。
    fn lanes_pos(&self, x: f32, dy: f32) -> Pos2 {
        let lanes = must(self.app().layout().lanes, "lanes");
        Pos2::new(lanes.left() + x, lanes.top() + dy)
    }

    fn scrollbar_pos(&self, x: f32) -> Pos2 {
        let bar = must(self.app().layout().scrollbar, "scrollbar");
        Pos2::new(bar.left() + x, bar.center().y)
    }

    /// 届いたイベントをまとめて 1 フレームで処理させる (実機で押す・動かすが 1 フレームにまとまる場合)。
    fn frame_with(&mut self, events: Vec<Event>) {
        self.harness.input_mut().events.extend(events);
        self.harness.step();
    }

    fn click_at(&mut self, pos: Pos2) {
        self.harness.hover_at(pos);
        self.harness.drag_at(pos);
        self.harness.drop_at(pos);
        self.harness.run();
    }

    /// `points` の順に動かして離す (最初の位置で押す)。
    fn drag_through(&mut self, points: &[Pos2]) {
        self.harness.hover_at(points[0]);
        self.harness.drag_at(points[0]);
        for point in &points[1..] {
            self.harness.hover_at(*point);
        }
        self.harness.drop_at(*points.last().unwrap());
        self.harness.run();
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.drag_through(&[from, to]);
    }

    fn hover(&mut self, pos: Pos2) {
        self.harness.hover_at(pos);
        self.harness.run();
    }

    /// ホイールのイベントを送る。 `toward_user` は手前 (下) が正、水平成分は `horizontal`。
    fn wheel(&mut self, unit: MouseWheelUnit, toward_user: f32, horizontal: f32, mods: Modifiers) {
        let event = Event::MouseWheel {
            unit,
            delta: vec2(horizontal, -toward_user),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: mods,
        };
        self.harness.event_modifiers(event, mods);
        self.harness.run();
    }

    fn lines(&mut self, toward_user: f32, mods: Modifiers) {
        self.wheel(MouseWheelUnit::Line, toward_user, 0.0, mods);
    }

    fn pixels(&mut self, toward_user: f32, mods: Modifiers) {
        self.wheel(MouseWheelUnit::Point, toward_user, 0.0, mods);
    }

    // ---- 描いた図形 ----

    fn shapes(&self) -> Vec<Shape> {
        crate::test_shapes::painted_shapes(&self.harness)
    }

    fn painted_texts(&self) -> Vec<String> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) => Some(text.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    /// 色が `color` の縦線の `(タイムラインの左端からの x, 長さ)`。
    fn vertical_lines(&self, color: Color32) -> Vec<(f32, f32)> {
        let origin_x = must(self.app().layout().timeline, "timeline").left();
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == color && points[0].x == points[1].x =>
                {
                    Some((points[0].x - origin_x, (points[0].y - points[1].y).abs()))
                }
                _ => None,
            })
            .collect()
    }

    /// 色が `color` の縦線のうち、2 点の y がどちらも `top` 以上 `bottom` 以下にあるものの個数。
    fn lines_between(&self, color: Color32, top: f32, bottom: f32) -> usize {
        self.shapes()
            .into_iter()
            .filter(|shape| match shape {
                Shape::LineSegment { points, stroke } => {
                    stroke.color == color
                        && points[0].x == points[1].x
                        && points
                            .iter()
                            .all(|point| point.y >= top && point.y <= bottom)
                }
                _ => false,
            })
            .count()
    }

    /// 波形の縦線 (役割の色 5 つのどれかの縦線) の `(タイムラインの左端からの x, 長さ)`。
    fn waveform_lines(&self) -> Vec<(f32, f32)> {
        ROLE_COLORS
            .into_iter()
            .flat_map(|color| self.vertical_lines(color))
            .collect()
    }

    fn error_messages(&self) -> Vec<String> {
        self.app().error_messages().to_vec()
    }

    /// ツールバーの領域の外にあるノードの文言。 ツールバーの部品は `app_tests/toolbar.rs` (B12) で確かめるため、
    /// Phase 2 以降の機能の文言がないことを確かめるテスト (f003 の U10 とそれを再実行するもの) は、これで集める。
    fn texts_outside_toolbar(&self) -> Vec<String> {
        let toolbar = self.app().layout().toolbar.map(|rect| rect.expand(1.0));
        self.harness
            .root()
            .children_recursive()
            .filter(|node| {
                // メニューのポップアップはツールバーの領域に重なるが、ツールバーの部品ではない
                let inside = node.accesskit_node().bounding_box().is_some()
                    && toolbar.is_some_and(|toolbar| toolbar.contains_rect(node.rect()))
                    && !in_menu_popup(node);
                !inside
            })
            .filter_map(|node| node_text(&node))
            .collect()
    }

    /// 禁止語 (Phase 2 以降の機能の文言) を探すために集める、ノードの文言。 `texts_outside_toolbar` の範囲から、
    /// さらにメニューのポップアップ、ガイド (`Layout::guide`)、下段 (`Layout::lower`) の内側を除く。
    /// メニューのポップアップは、Phase 2 以降の機能の項目を無効の表示で並べる (メニューは `app_tests/menu.rs` の M2・M7 で
    /// 確かめる)。 ガイドは `エフェクトをかける` などの手順の題と ④ の文を出し、下段の見出しは
    /// Phase 2 以降の機能の名前を持つ。 ガイドの手順が無効であることは `app_tests/guide.rs` の P8 で確かめる。
    /// メニューバーのボタン、「詳細」のインスペクター、浮動ウィンドウは、ガイドや下段に重なっても集める。
    fn texts_to_scan_for_forbidden_words(&self) -> Vec<String> {
        let toolbar = self.app().layout().toolbar.map(|rect| rect.expand(1.0));
        let panes = [self.app().layout().guide, self.app().layout().lower];
        self.harness
            .root()
            .children_recursive()
            .filter(|node| {
                let has_rect = node.accesskit_node().bounding_box().is_some();
                let menu_popup = in_menu_popup(node) && !self.is_menu_bar_button(node);
                let floating = in_window(node);
                let in_toolbar = has_rect
                    && toolbar.is_some_and(|toolbar| toolbar.contains_rect(node.rect()))
                    && !floating;
                let in_pane = has_rect
                    && !floating
                    && panes
                        .iter()
                        .flatten()
                        .any(|pane| pane.contains(node.rect().center()));
                !menu_popup && !in_toolbar && !in_pane
            })
            .filter_map(|node| node_text(&node))
            .collect()
    }

    /// 描いた文字のうち、領域 `area` の中にあるもの。 切り抜きで全部が消える文字は、画面に出ないので含めない
    /// (スクロールする領域の下に隠れた文字は、座標だけがステータス表示などに重なる)。
    fn painted_texts_in(&self, area: egui::Rect) -> Vec<String> {
        self.clipped_shapes()
            .into_iter()
            .filter_map(|(clip, shape)| {
                let Shape::Text(text) = shape else {
                    return None;
                };
                let rect = text.visual_bounding_rect();
                (area.contains_rect(rect) && clip.intersect(rect).is_positive())
                    .then(|| text.galley.text().to_string())
            })
            .collect()
    }
}

impl Drop for Fixture {
    /// 止まったままのジョブが残らないように、すべて再開させる。
    fn drop(&mut self) {
        for stop in self.stops.lock().unwrap().iter() {
            stop.release();
        }
    }
}

fn pointer_moved(pos: Pos2) -> Event {
    Event::PointerMoved(pos)
}

fn primary_button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// 修飾キー `modifiers` を押したままのプライマリボタンのイベント。
fn primary_button_with(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

/// 右ボタンのイベント (修飾キーなし)。 右クリックのメニューのテストが使う。
fn secondary_button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// 画面の部品の位置がある (描かれている) ことを確かめて取り出す。
fn must(rect: Option<egui::Rect>, what: &str) -> egui::Rect {
    assert!(rect.is_some(), "{what} が描かれている");
    rect.unwrap_or(egui::Rect::NOTHING)
}

/// ノードが、メニューのポップアップの中にあるか。
fn in_menu_popup(node: &egui_kittest::Node<'_>) -> bool {
    std::iter::successors(node.accesskit_node().parent(), |parent| parent.parent())
        .any(|ancestor| ancestor.role() == egui::accesskit::Role::Menu)
}

/// ノードが、浮動ウィンドウ (オーディオ設定など) の中にあるか。 ウィンドウ自身を含む。 画面全体の根のノードも
/// `Window` の役割だが、親がないため浮動ウィンドウに数えない。
fn in_window(node: &egui_kittest::Node<'_>) -> bool {
    std::iter::successors(Some(node.accesskit_node()), |current| current.parent()).any(|ancestor| {
        ancestor.role() == egui::accesskit::Role::Window && ancestor.parent().is_some()
    })
}

/// 題が `title` の別ウィンドウの中の文 (ラベル) と、その領域。 空の文と題は除く。 ウィンドウが 1 つ開いている前提。
#[track_caller]
fn window_labels<State>(harness: &Harness<'_, State>, title: &str) -> Vec<(String, egui::Rect)> {
    let windows = harness.query_all_by_role_and_label(egui::accesskit::Role::Window, title);
    assert_eq!(windows.count(), 1, "ウィンドウが開いている");
    harness
        .get_by_role_and_label(egui::accesskit::Role::Window, title)
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == egui::accesskit::Role::Label)
        .filter_map(|node| node_text(&node).map(|text| (text, node.rect())))
        .filter(|(text, _)| !text.is_empty() && text != title)
        .collect()
}

/// ノードの文言。 ラベルの役割のノードは文言を値に持つ。
fn node_text(node: &egui_kittest::Node<'_>) -> Option<String> {
    let access = node.accesskit_node();
    if access.role() == egui::accesskit::Role::Label {
        access.value()
    } else {
        access.label()
    }
}

#[track_caller]
fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < EPSILON,
        "{what}: {actual} は {expected} のはず"
    );
}

/// `calibrate` が測った値。 `measured_*` は (表示幅, 表示の高さ)。
struct CalibrationReport {
    target_width: Option<f64>,
    target_height: f64,
    size_before: egui::Vec2,
    size_after: egui::Vec2,
    measured_before: (f64, f64),
    measured_after: (f64, f64),
}

fn calibration_message(check: &str, report: &CalibrationReport) -> String {
    let width = report
        .target_width
        .map_or_else(|| "指定なし".to_string(), |width| format!("{width:.3}"));
    format!(
        "calibrate の{check} [目標: 表示幅={width} 表示の高さ={:.3} / ウィンドウ: 前=({:.3}, {:.3}) 後=({:.3}, {:.3}) / 1 回目の測定: 表示幅={:.3} 表示の高さ={:.3} / 調整後の測定: 表示幅={:.3} 表示の高さ={:.3}]",
        report.target_height,
        report.size_before.x,
        report.size_before.y,
        report.size_after.x,
        report.size_after.y,
        report.measured_before.0,
        report.measured_before.1,
        report.measured_after.0,
        report.measured_after.1,
    )
}

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: false,
};
const CTRL: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};
const CTRL_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: true,
};
const ALT: Modifiers = Modifiers {
    alt: true,
    ctrl: false,
    shift: false,
    mac_cmd: false,
    command: false,
};
const ALT_SHIFT: Modifiers = Modifiers {
    alt: true,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: false,
};
const CTRL_ALT: Modifiers = Modifiers {
    alt: true,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

// ---- U1〜U6: 画面の構成 ----

#[test]
fn u1_the_app_starts_and_shows_menus_and_toolbar() {
    let mut fixture = Fixture::new("u1");
    fixture.harness.run_steps(3);
    for label in ["ファイル", "表示", "拡大", "縮小", "全体を表示"] {
        assert!(fixture.has_label(label), "「{label}」が表示されている");
    }
}

#[test]
fn u2_the_menu_loads_a_track_with_each_role() {
    let cases = [
        ("カラオケ音源", TrackRole::Karaoke, "KARAOKE"),
        ("オリジナル音源", TrackRole::OriginalMix, "ORIGINAL"),
        (
            "オリジナルボーカル",
            TrackRole::OriginalVocal,
            "ORIGINAL VOCAL",
        ),
        ("歌ってみたボーカル", TrackRole::CoverVocal, "VOCAL 01"),
    ];
    for (item, role, kind) in cases {
        let mut fixture = Fixture::new("u2");
        let path = fixture.tmp.write("sine.wav", &l1_wav());
        fixture.start_load(item, &path);
        fixture.wait_jobs_and_reopen();
        assert_eq!(fixture.label_count("sine"), 1, "{item}: トラックの名前");
        assert_eq!(fixture.label_count(kind), 1, "{item}: 種類の表記");
        let tracks = fixture.session().document().tracks().to_vec();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].role, role, "{item}");
    }
}

#[test]
fn u3_the_track_list_can_be_hidden_and_shown() {
    let mut fixture = Fixture::new("u3");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.load(&path);
    assert!(fixture.has_label("sine"));
    assert_close(fixture.app().track_list_width(), 200.0, "既定の幅");

    fixture.toggle_panel("トラック一覧");
    assert!(!fixture.has_label("sine"));
    assert_eq!(fixture.app().track_list_width(), 0.0);

    fixture.toggle_panel("トラック一覧");
    assert!(fixture.has_label("sine"));
    assert_close(fixture.app().track_list_width(), 200.0, "再び表示した幅");
}

#[test]
fn st1_the_status_bar_is_drawn_in_every_state() {
    // 起動直後 (トラックなし、知らせもジョブもない)
    let (mut fixture, gate) = Fixture::with_gate("st1", false);
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.app().layout().status.is_some());

    // トラックを読み込んだ後
    fixture.load_wav("a.wav", 44100, 44100);
    assert!(fixture.app().layout().status.is_some());

    // ジョブが動いている間: ジョブの行と「キャンセル」が出て、「キャンセル」を押せる
    fixture.choose_notes();
    fixture.wait_started(&gate);
    assert!(fixture.session().has_running_jobs());
    assert!(fixture.app().layout().status.is_some());
    assert!(fixture.has_label("解析しています: a 0%"));
    assert!(fixture.has_button("キャンセル"));
    fixture.click_button("キャンセル");

    // ジョブが終わった後
    fixture.wait_jobs();
    assert!(!fixture.session().has_running_jobs());
    assert!(!fixture.has_button("キャンセル"));
    assert!(fixture.app().layout().status.is_some());
}

#[test]
fn u5_the_track_list_width_follows_the_border_drag_within_120_and_480() {
    // (境界を動かす量 px, 期待する幅 px)。 それぞれ 200 px の状態から
    let cases: [(f32, f64); 7] = [
        (100.0, 300.0),
        (280.0, 480.0),
        (281.0, 480.0),
        (400.0, 480.0),
        (-80.0, 120.0),
        (-81.0, 120.0),
        (-200.0, 120.0),
    ];
    for (delta, expected) in cases {
        let mut fixture = Fixture::new("u5");
        assert_close(fixture.app().track_list_width(), 200.0, "既定の幅");
        let handle = must(fixture.app().layout().resize_handle, "resize_handle");
        let from = handle.center();
        fixture.drag(from, from + vec2(delta, 0.0));
        assert_close(
            fixture.app().track_list_width(),
            expected,
            &format!("{delta} px 動かした後の幅"),
        );
    }
}

#[test]
fn u6_the_ruler_shows_time_labels_and_no_bar_or_beat_labels() {
    let mut fixture = Fixture::new("u6");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.load(&path);
    // f021: `BPM` などの置き場所はツールバーにある。 含まないことを確かめる範囲は、タイムラインに限る
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let texts = fixture.painted_texts_in(timeline);
    assert!(texts.iter().any(|t| t == "0:00"), "{texts:?}");
    let nodes_in_timeline = |word: &str| {
        fixture
            .harness
            .query_all_by_label_contains(word)
            .filter(|node| timeline.contains_rect(node.rect()))
            .count()
    };
    for word in ["小節", "拍", "BPM"] {
        assert!(!texts.iter().any(|t| t.contains(word)), "{word}: {texts:?}");
        assert_eq!(nodes_in_timeline(word), 0, "{word}");
    }
}

#[test]
fn u10_no_label_of_out_of_scope_features() {
    let collect = |fixture: &Fixture| -> Vec<String> {
        fixture
            .harness
            .root()
            .children_recursive()
            .filter_map(|node| node_text(&node))
            .collect()
    };
    let mut labels = Vec::new();
    // 禁止語を探す範囲からは、メニューのポップアップ (無効の項目を並べる。 M2・M7 で確かめる) と、
    // ツールバー (比較の部品の `左右で比較` など。 B12 で確かめる) を除く。
    // ガイドと下段も除く (右ペインや下段に重なる浮動ウィンドウは走査する)。
    // ガイドは `エフェクトをかける` などの手順の題と ④ の文を出す。 ガイドの手順が無効であることは P8 で確かめる
    let mut labels_outside_toolbar = Vec::new();
    // 「ファイル」のメニューを最後まで開いた状態
    let mut file_menu = Fixture::new("u10a");
    file_menu.click_label("ファイル");
    labels.extend(collect(&file_menu));
    labels_outside_toolbar.extend(file_menu.texts_to_scan_for_forbidden_words());
    // 読み込みの項目は「トラック」メニューに移った
    file_menu.click_label("ファイル");
    file_menu.click_label("トラック");
    labels.extend(collect(&file_menu));
    labels_outside_toolbar.extend(file_menu.texts_to_scan_for_forbidden_words());
    // 「表示」>「パネル」のメニューを開いた状態
    let mut view_menu = Fixture::new("u10b");
    view_menu.open_menu(&["表示", "パネル"]);
    labels.extend(collect(&view_menu));
    labels_outside_toolbar.extend(view_menu.texts_to_scan_for_forbidden_words());
    // f004 で加えた「設定」のメニューと、「オーディオ設定」ウィンドウを開いた状態 (再生コントローラーは常に表示されている)
    let mut settings_menu = Fixture::new("u10c");
    settings_menu.click_label("設定");
    labels.extend(collect(&settings_menu));
    labels_outside_toolbar.extend(settings_menu.texts_to_scan_for_forbidden_words());
    settings_menu.click_button("オーディオ設定…");
    labels.extend(collect(&settings_menu));
    labels_outside_toolbar.extend(settings_menu.texts_to_scan_for_forbidden_words());
    for expected in [
        "拡大",
        "カラオケ音源を読み込む…",
        "トラック一覧",
        "再生",
        "設定",
        "オーディオ設定",
        "出力デバイス",
    ] {
        assert!(
            labels.iter().any(|l| l == expected),
            "「{expected}」を含む: {labels:?}"
        );
    }
    for word in [
        "書き出し",
        "エフェクト",
        "小節",
        "拍",
        "テンポ",
        "A/B",
        "左右",
        "ピッチ",
    ] {
        assert!(
            !labels_outside_toolbar.iter().any(|l| l.contains(word)),
            "{word} を含むラベルがある: {labels_outside_toolbar:?}"
        );
    }
}

// ---- U7、U8、U21、U14、U15、U16: ジョブの表示 ----

#[test]
fn u7_zoom_works_while_a_job_is_stopped_and_the_status_shows_the_job() {
    let mut fixture = Fixture::stopping("u7");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.stop(0).wait_arrived();
    fixture.harness.run();

    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    fixture.click_label("拡大");
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_eq!(fixture.label_count("読み込み中: sine.wav 50%"), 1);
    assert_eq!(fixture.label_count("キャンセル"), 1);

    fixture.stop(0).release();
    fixture.wait_jobs();
}

#[test]
fn u8_cancel_removes_the_row_and_adds_no_track() {
    let mut fixture = Fixture::stopping("u8");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.stop(0).wait_arrived();
    fixture.harness.run();
    assert_eq!(fixture.label_count("読み込み中: sine.wav 50%"), 1);

    fixture.click_label("キャンセル");
    fixture.stop(0).release();
    fixture.wait_jobs();
    assert!(
        fixture
            .harness
            .query_by_label_contains("読み込み中: ")
            .is_none()
    );
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.tmp.tmp_files().is_empty());
}

#[test]
fn u21_two_jobs_are_listed_in_start_order_and_one_can_be_cancelled() {
    let mut fixture = Fixture::stopping("u21");
    let a = fixture.tmp.write("a.wav", &l1_wav());
    let b = fixture.tmp.write("b.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &a);
    fixture.stop(0).wait_arrived();
    fixture.start_load("歌ってみたボーカル", &b);
    fixture.stop(1).wait_arrived();
    fixture.harness.run();

    let rows = |fixture: &Fixture| -> Vec<String> {
        let mut rows: Vec<(f32, String)> = fixture
            .harness
            .query_all_by_label_contains("読み込み中: ")
            .map(|node| (node.rect().top(), node_text(&node).unwrap_or_default()))
            .collect();
        rows.sort_by(|x, y| x.0.total_cmp(&y.0));
        rows.into_iter().map(|(_, text)| text).collect()
    };
    assert_eq!(
        rows(&fixture),
        ["読み込み中: a.wav 50%", "読み込み中: b.wav 50%"]
    );
    assert_eq!(fixture.label_count("キャンセル"), 2);

    // 上の行 (a.wav) の「キャンセル」を押す
    let mut buttons: Vec<_> = fixture.harness.query_all_by_label("キャンセル").collect();
    buttons.sort_by(|x, y| x.rect().top().total_cmp(&y.rect().top()));
    buttons[0].click();
    fixture.harness.run();
    fixture.stop(0).release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while fixture.session().jobs().len() != 1 {
        fixture.harness.step();
        assert!(Instant::now() < deadline, "a.wav のジョブが終わらない");
        std::thread::yield_now();
    }
    fixture.harness.run();
    assert_eq!(rows(&fixture), ["読み込み中: b.wav 50%"]);
    assert_eq!(fixture.label_count("キャンセル"), 1);

    fixture.stop(1).release();
    fixture.wait_jobs();
}

#[test]
fn u14_repaint_is_requested_within_100ms_only_while_a_job_runs() {
    let mut fixture = Fixture::stopping("u14");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.stop(0).wait_arrived();
    fixture.harness.step();
    let interval = fixture.app().requested_repaint_after();
    assert!(
        interval.is_some_and(|d| d <= Duration::from_millis(100)),
        "ジョブの実行中: {interval:?}"
    );

    fixture.stop(0).release();
    fixture.wait_jobs();
    fixture.harness.step();
    let interval = fixture.app().requested_repaint_after();
    assert!(
        interval.is_none_or(|d| d > Duration::from_millis(100)),
        "ジョブが 0 個: {interval:?}"
    );
}

#[test]
fn u14_repaint_is_requested_in_the_frame_that_starts_the_job() {
    let mut fixture = Fixture::stopping("u14b");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.dialog.push(Some(path));
    fixture.click_label("トラック");
    // 項目を押す操作の最後のフレーム (離したフレーム) で読み込みを始める。 そのフレームの値を読む
    fixture
        .harness
        .get_by_role_and_label(
            egui::accesskit::Role::Button,
            "歌ってみたボーカルを読み込む…",
        )
        .click();
    fixture.harness.step();
    assert!(fixture.session().has_running_jobs());
    let interval = fixture.app().requested_repaint_after();
    assert!(
        interval.is_some_and(|d| d <= Duration::from_millis(100)),
        "読み込みを始めたフレーム: {interval:?}"
    );
    fixture.stop(0).release();
    fixture.wait_jobs();
}

// ---- 押すと動かすが 1 フレームにまとまる場合 ----

#[test]
fn pointer_in_one_frame_a_press_move_back_release_is_a_drag() {
    // V13 (a): x = 100 で押し、x = 104 まで動かし、x = 102 に戻して離す。 すべて 1 フレーム
    let mut fixture = Fixture::new("one_frame_a");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let (p100, p104, p102) = (
        fixture.ruler_pos(100.0),
        fixture.ruler_pos(104.0),
        fixture.ruler_pos(102.0),
    );
    fixture.frame_with(vec![
        pointer_moved(p100),
        primary_button(p100, true),
        pointer_moved(p104),
        pointer_moved(p102),
        primary_button(p102, false),
    ]);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(1.02)))
    );
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn pointer_in_one_frame_a_press_and_a_small_move_seek_to_the_press_position() {
    // x = 100 で押して、同じフレームで x = 102 に動かす。 離すのは次のフレーム。 押した位置の時刻 1.0 が再生位置になる
    let mut fixture = Fixture::new("one_frame_b");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let (p100, p102) = (fixture.ruler_pos(100.0), fixture.ruler_pos(102.0));
    fixture.frame_with(vec![
        pointer_moved(p100),
        primary_button(p100, true),
        pointer_moved(p102),
    ]);
    fixture.frame_with(vec![primary_button(p102, false)]);
    assert_eq!(fixture.app().playhead(), Seconds(1.0));
    assert_eq!(fixture.app().selection(), None);
}

#[test]
fn pointer_in_one_frame_a_press_and_a_large_move_start_the_selection_at_the_press_position() {
    let mut fixture = Fixture::new("one_frame_c");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let (p100, p300) = (fixture.ruler_pos(100.0), fixture.ruler_pos(300.0));
    fixture.frame_with(vec![
        pointer_moved(p100),
        primary_button(p100, true),
        pointer_moved(p300),
    ]);
    fixture.frame_with(vec![primary_button(p300, false)]);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(3.0)))
    );
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn pointer_in_one_frame_a_press_and_a_move_resize_from_the_press_position() {
    let mut fixture = Fixture::new("one_frame_d");
    let handle = must(fixture.app().layout().resize_handle, "resize_handle").center();
    let moved = handle + vec2(100.0, 0.0);
    fixture.frame_with(vec![
        pointer_moved(handle),
        primary_button(handle, true),
        pointer_moved(moved),
    ]);
    fixture.frame_with(vec![primary_button(moved, false)]);
    assert_close(
        fixture.app().track_list_width(),
        300.0,
        "押した位置を起点にした幅",
    );
}

// ---- 押す・動かす・離すの操作の境界と取り消し ----

#[test]
fn the_track_list_border_has_no_threshold_zero_one_and_three_pixels() {
    // (境界を右へ動かす量 px, 期待する幅 px)。 200 px の状態から。 境界は 4 px の閾値を持たない
    let cases: [(f32, f64); 3] = [(0.0, 200.0), (1.0, 201.0), (3.0, 203.0)];
    for (delta, expected) in cases {
        let mut fixture = Fixture::new("border_threshold");
        let from = must(fixture.app().layout().resize_handle, "resize_handle").center();
        fixture.drag(from, from + vec2(delta, 0.0));
        assert_close(
            fixture.app().track_list_width(),
            expected,
            &format!("{delta} px 動かした後の幅"),
        );
    }
}

#[test]
fn losing_the_window_focus_ends_a_track_list_border_drag_at_the_current_width() {
    let mut fixture = Fixture::new("border_focus");
    let from = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    fixture.hover(from + vec2(30.0, 0.0));
    assert_close(fixture.app().track_list_width(), 230.0, "動かした幅");

    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert_close(
        fixture.app().track_list_width(),
        230.0,
        "その時点の幅のまま",
    );

    // そのあとの動きと離すイベントは、幅を変えない
    fixture.hover(from + vec2(80.0, 0.0));
    assert_close(
        fixture.app().track_list_width(),
        230.0,
        "動きは幅を変えない",
    );
    fixture.harness.drop_at(from + vec2(80.0, 0.0));
    fixture.harness.run();
    assert_close(
        fixture.app().track_list_width(),
        230.0,
        "離しは幅を変えない",
    );
}

#[test]
fn thumb_drag_three_pixels_does_nothing_and_four_pixels_moves_the_view() {
    // 表示幅 1000 px、20 秒のトラック: S = 1000 − 96 = 904、つまみの長さは T = 904 × 10 ÷ 20 = 452 px、
    // M = 20 − 10 = 10、1 px は 10 ÷ (904 − 452) = 10 ÷ 452 秒
    let mut fixture = Fixture::new("thumb_threshold");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let from = fixture.scrollbar_pos(250.0);
    fixture.drag(from, from + vec2(3.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    fixture.drag(from, from + vec2(4.0, 0.0));
    // 4 px × 10 ÷ 452
    assert_eq!(fixture.app().viewport().start_sec, Seconds(40.0 / 452.0));
}

#[test]
fn losing_the_window_focus_ends_a_thumb_drag_at_the_current_position() {
    let mut fixture = Fixture::new("thumb_focus");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let from = fixture.scrollbar_pos(250.0);
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    // S = 904、T = 452、M = 10: 226 px × 10 ÷ 452 = 5 秒
    fixture.hover(from + vec2(226.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));

    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));

    fixture.hover(from + vec2(452.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));
    fixture.harness.drop_at(from + vec2(452.0, 0.0));
    fixture.harness.run();
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));
}

#[test]
fn groove_press_three_pixels_is_a_click_and_four_pixels_does_nothing() {
    let mut fixture = Fixture::new("groove_threshold");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    // 溝で押して 4 px 動かしてドラッグになると何もしない
    let from = fixture.scrollbar_pos(800.0);
    fixture.drag(from, from + vec2(4.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    // 3 px はクリックで、1 画面ぶん動く
    fixture.drag(from, from + vec2(3.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(10.0));
}

#[test]
fn ruler_press_three_pixels_is_a_click_and_four_pixels_selects() {
    let mut fixture = Fixture::new("ruler_threshold");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let (p100, p103, p104) = (
        fixture.ruler_pos(100.0),
        fixture.ruler_pos(103.0),
        fixture.ruler_pos(104.0),
    );
    fixture.drag(p100, p103);
    assert_eq!(fixture.app().playhead(), Seconds(1.0));
    assert_eq!(fixture.app().selection(), None);
    fixture.drag(p100, p104);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(1.04)))
    );
}

#[test]
fn losing_the_window_focus_after_a_ruler_press_applies_nothing() {
    let mut fixture = Fixture::new("ruler_focus");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let (p100, p300) = (fixture.ruler_pos(100.0), fixture.ruler_pos(300.0));
    fixture.harness.hover_at(p100);
    fixture.harness.drag_at(p100);
    fixture.harness.run();
    fixture.harness.event(egui::Event::WindowFocused(false));
    fixture.harness.run();
    fixture.harness.hover_at(p300);
    fixture.harness.drop_at(p300);
    fixture.harness.run();
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert_eq!(fixture.app().selection(), None);
}

#[test]
fn closing_the_window_ends_a_ruler_press_and_the_selection_does_not_change_after_it() {
    let mut fixture = Fixture::new("ruler_close");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let (p100, p200, p300) = (
        fixture.ruler_pos(100.0),
        fixture.ruler_pos(200.0),
        fixture.ruler_pos(300.0),
    );
    // 押して 100 px 動かしたところで、閉じる要求が届く。 離すときの範囲選択はまだない
    fixture.harness.hover_at(p100);
    fixture.harness.drag_at(p100);
    fixture.harness.run();
    fixture.hover(p200);
    assert_eq!(fixture.app().selection(), None);
    fixture.request_close();

    // そのあとの動きと離すは、範囲選択も再生位置も変えない
    fixture.hover(p300);
    fixture.harness.drop_at(p300);
    fixture.harness.run();
    assert_eq!(fixture.app().selection(), None);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
}

#[test]
fn closing_the_window_ends_a_track_list_border_drag_at_the_current_width() {
    let mut fixture = Fixture::new("border_close");
    // 未保存の変更があるので、閉じる要求で確認のダイアログが出て、ウィンドウは閉じない
    fixture.load_long_tracks(1);
    let from = must(fixture.app().layout().resize_handle, "resize_handle").center();
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    fixture.hover(from + vec2(30.0, 0.0));
    assert_close(fixture.app().track_list_width(), 230.0, "動かした幅");
    fixture.request_close();
    assert_close(
        fixture.app().track_list_width(),
        230.0,
        "閉じる要求の時点の幅のまま",
    );

    fixture.hover(from + vec2(80.0, 0.0));
    assert_close(
        fixture.app().track_list_width(),
        230.0,
        "動きは幅を変えない",
    );
    fixture.harness.drop_at(from + vec2(80.0, 0.0));
    fixture.harness.run();
    assert_close(
        fixture.app().track_list_width(),
        230.0,
        "離しは幅を変えない",
    );
}

#[test]
fn closing_the_window_ends_a_thumb_drag_at_the_current_position() {
    let mut fixture = Fixture::new("thumb_close");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let from = fixture.scrollbar_pos(250.0);
    fixture.harness.hover_at(from);
    fixture.harness.drag_at(from);
    fixture.harness.run();
    // S = 904、T = 452、M = 10: 226 px × 10 ÷ 452 = 5 秒
    fixture.hover(from + vec2(226.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));
    fixture.request_close();
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));

    fixture.hover(from + vec2(452.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));
    fixture.harness.drop_at(from + vec2(452.0, 0.0));
    fixture.harness.run();
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));
}

#[test]
fn u15_cancelling_the_file_dialog_does_nothing() {
    let mut fixture = Fixture::new("u15");
    fixture.dialog.push(None);
    fixture.menu_load("カラオケ音源");
    fixture.harness.run_steps(3);
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.session().jobs().is_empty());
    assert!(
        fixture
            .harness
            .query_by_label_contains("読み込み中: ")
            .is_none()
    );
    assert!(fixture.error_messages().is_empty());
    assert!(!fixture.has_label("エラー"));
}

#[test]
fn u16_closing_the_window_cancels_the_jobs_and_accepts_the_close() {
    let mut fixture = Fixture::stopping("u16");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.stop(0).wait_arrived();
    assert_eq!(fixture.tmp.tmp_files().len(), 1, "書きかけの一時ファイル");

    fixture
        .harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let stop = fixture.stop(0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // ジョブは止まっていて、終わるまで待つ呼び出しは戻れない。 呼び出しが待っている間に再開させる
            std::thread::sleep(Duration::from_millis(100));
            stop.release();
        });
        fixture.harness.step();
    });

    assert!(fixture.session().jobs().is_empty());
    assert!(!fixture.session().has_running_jobs());
    assert!(
        fixture.tmp.tmp_files().is_empty(),
        "{:?}",
        fixture.tmp.tmp_files()
    );
    assert_eq!(fixture.track_count(), 0);
    let commands = fixture
        .harness
        .output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|output| output.commands.clone())
        .unwrap_or_default();
    assert!(
        !commands.contains(&egui::ViewportCommand::CancelClose),
        "{commands:?}"
    );
}

#[test]
fn u16b_a_load_chosen_in_the_frame_of_the_close_request_does_not_start() {
    let mut fixture = Fixture::new("u16b");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.dialog.push(Some(path));
    fixture.click_label("トラック");
    let button = fixture.harness.query_by_role_and_label(
        egui::accesskit::Role::Button,
        "歌ってみたボーカルを読み込む…",
    );
    assert!(
        button.is_some(),
        "「歌ってみたボーカルを読み込む…」のボタンが表示されている"
    );
    let pos = button.map_or(Pos2::ZERO, |button| button.rect().center());
    fixture.frame_with(vec![pointer_moved(pos)]);
    fixture.frame_with(vec![primary_button(pos, true)]);
    // 項目を選ぶ操作 (ボタンを離す) と同じフレームに、ウィンドウを閉じる要求を届ける
    fixture
        .harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    fixture.frame_with(vec![primary_button(pos, false)]);

    assert!(fixture.session().jobs().is_empty());
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.track_count(), 0);
    assert!(
        fixture.tmp.tmp_files().is_empty(),
        "{:?}",
        fixture.tmp.tmp_files()
    );
}

// ---- U9、U12、U13、U17、U18、U19、U20、U11: ホイールとスクロール ----

#[test]
fn u9_ctrl_wheel_zooms_around_the_pointer() {
    // (a) 奥 (上) に 1 段
    let mut a = Fixture::new("u9a");
    a.load_long_tracks(1);
    a.calibrate_default(Some(1000.0));
    let pos = a.lanes_pos(250.0, 10.0);
    a.hover(pos);
    a.lines(-1.0, CTRL);
    // 1 段は 2^(1/4) 倍 (無段階の拡大・縮小)。 250 px の時刻 2.5 秒が同じ x に残る
    assert_close(
        a.app().viewport().pixels_per_second,
        118.9207115002721,
        "拡大率",
    );
    assert_close(
        a.app().viewport().start_sec.0,
        0.3977589618657138,
        "表示開始時刻",
    );

    // (b) 手前 (下) に 1 段
    let mut b = Fixture::new("u9b");
    b.load_long_tracks(1);
    b.calibrate_default(Some(1000.0));
    let pos = b.lanes_pos(250.0, 10.0);
    b.hover(pos);
    b.lines(1.0, CTRL);
    assert_close(
        b.app().viewport().pixels_per_second,
        84.08964152537145,
        "拡大率",
    );
    assert_eq!(b.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn u12_shift_wheel_scrolls_horizontally() {
    let mut fixture = Fixture::new("u12");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(1.0, SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().vertical_scroll(), 0.0);
    fixture.lines(-2.0, SHIFT);
    // 2 段を 1 回のイベントで送ると 2 段動く。 計算では -1.0 で、下限に切り詰める
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    assert_eq!(fixture.app().vertical_scroll(), 0.0);
}

#[test]
fn u13_thumb_drag_moves_the_view() {
    let mut fixture = Fixture::new("u13");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    // S = 1000 − 96 = 904、T = 904 × 10 ÷ 20 = 452、M = 10、S − T = 452
    let (left, length) = fixture.app().scrollbar_thumb();
    assert_eq!((left, length), (0.0, 452.0));

    // 226 px × 10 ÷ 452 = 5 秒。 つまみの左端は 452 × 5 ÷ 10 = 226
    let from = fixture.scrollbar_pos(250.0);
    fixture.drag(from, from + vec2(226.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(5.0));

    let (left, length) = fixture.app().scrollbar_thumb();
    assert_eq!((left, length), (226.0, 452.0));
    let from = fixture.scrollbar_pos(350.0);
    fixture.drag(from, from + vec2(1000.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(10.0));
}

#[test]
fn u17_b_clicking_the_groove_moves_one_view_each_way() {
    let mut fixture = Fixture::new("u17b");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let pos = fixture.scrollbar_pos(800.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(10.0));
    let pos = fixture.scrollbar_pos(100.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn u17_c_a_wide_thumb_fits_in_the_scrollbar_at_the_upper_limit() {
    let mut fixture = Fixture::new("u17c");
    let path = fixture.tmp.write("long700.wav", &silent_wav(700, &[]));
    fixture.load(&path);
    fixture.calibrate_default(Some(1000.0));
    // Shift+ホイール 690 段 (1 段 1 秒) で上限の 690.0 にする
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(690.0, SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(690.0));
    // S = 904、T = 904 × 10 ÷ 700 = 12.9 (下限の 16 に切り上げ)、左端 = (904 − 16) × 690 ÷ 690 = 888
    let (left, length) = fixture.app().scrollbar_thumb();
    assert_eq!((left, left + length), (888.0, 904.0));

    let from = fixture.scrollbar_pos(896.0);
    fixture.drag(from, from - vec2(888.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn u17_d_a_zero_upper_limit_does_not_move_the_thumb() {
    let mut fixture = Fixture::new("u17d");
    let path = fixture.tmp.write("long10.wav", &silent_wav(10, &[]));
    fixture.load(&path);
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.app().scrollbar_thumb().0, 0.0);
    let from = fixture.scrollbar_pos(500.0);
    fixture.drag(from, from + vec2(100.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn u17_e_a_drag_started_in_the_groove_does_nothing() {
    let mut fixture = Fixture::new("u17e");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let from = fixture.scrollbar_pos(800.0);
    fixture.drag(from, from + vec2(50.0, 0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn thumb_press_that_ends_as_a_click_does_nothing() {
    let mut fixture = Fixture::new("u17f");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let pos = fixture.scrollbar_pos(250.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn u18_wheel_notches_are_counted_per_modifier_state() {
    // (a) トラック一覧の上で、行単位 1.0 (1 段)
    let mut a = Fixture::new("u18a");
    a.load_long_tracks(10);
    a.calibrate_default(Some(1000.0));
    let list = must(a.app().layout().track_list, "track_list");
    a.hover(list.center());
    a.lines(1.0, NONE);
    assert_eq!(a.app().vertical_scroll(), 40.0);

    // (b) 0 に戻し、タイムラインの上でピクセル単位 20 px、(c) もう 1 回 20 px
    let mut b = Fixture::new("u18b");
    b.load_long_tracks(10);
    b.calibrate_default(Some(1000.0));
    let pos = b.lanes_pos(250.0, 10.0);
    b.hover(pos);
    b.pixels(20.0, NONE);
    assert_eq!(b.app().vertical_scroll(), 0.0);
    b.pixels(20.0, NONE);
    assert_eq!(b.app().vertical_scroll(), 40.0);

    // (d) 行単位 0.5 を 2 回
    let mut d = Fixture::new("u18d");
    d.load_long_tracks(10);
    d.calibrate_default(Some(1000.0));
    let pos = d.lanes_pos(250.0, 10.0);
    d.hover(pos);
    d.lines(0.5, NONE);
    assert_eq!(d.app().vertical_scroll(), 0.0);
    d.lines(0.5, NONE);
    assert_eq!(d.app().vertical_scroll(), 40.0);

    // (e) Shift のピクセル単位 20 px の後に、修飾キーなしのピクセル単位 20 px。 端数は修飾キーの状態ごと
    let mut e = Fixture::new("u18e");
    e.load_long_tracks(10);
    e.calibrate_default(Some(1000.0));
    let pos = e.lanes_pos(250.0, 10.0);
    e.hover(pos);
    e.pixels(20.0, SHIFT);
    assert_eq!(e.app().vertical_scroll(), 0.0);
    assert_eq!(e.app().viewport().start_sec, Seconds(0.0));
    e.pixels(20.0, NONE);
    assert_eq!(e.app().vertical_scroll(), 0.0);
    assert_eq!(e.app().viewport().start_sec, Seconds(0.0));

    // (f) 手前 20 px、奥 20 px、手前 20 px。 符号付きで足すため、どの後も 0
    let mut f = Fixture::new("u18f");
    f.load_long_tracks(10);
    f.calibrate_default(Some(1000.0));
    let pos = f.lanes_pos(250.0, 10.0);
    f.hover(pos);
    for toward_user in [20.0, -20.0, 20.0] {
        f.pixels(toward_user, NONE);
        assert_eq!(f.app().vertical_scroll(), 0.0);
    }

    // (g) 水平成分だけのイベントは、縦のスクロールを動かさずに、横のスクロールを 1 段 (1 秒) 動かす
    //     (f074 で、水平成分を無視する挙動から改めた)。 egui の水平成分が負 (右へ傾ける) なら後ろの時刻へ
    let mut g = Fixture::new("u18g");
    g.load_long_tracks(10);
    g.calibrate_default(Some(1000.0));
    let pos = g.lanes_pos(250.0, 10.0);
    g.hover(pos);
    for (index, mods) in [NONE, SHIFT].into_iter().enumerate() {
        g.wheel(MouseWheelUnit::Point, 0.0, -40.0, mods);
        assert_eq!(g.app().vertical_scroll(), 0.0);
        assert_eq!(g.app().viewport().start_sec, Seconds(1.0 + index as f64));
    }
}

#[test]
fn u19_the_first_row_and_the_first_lane_start_at_the_same_y_below_the_ruler() {
    let mut fixture = Fixture::new("u19");
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.load(&path);
    assert_eq!(fixture.app().vertical_scroll(), 0.0);
    let layout = fixture.app().layout();
    let ruler_top = layout.ruler.unwrap().top();
    assert_eq!(layout.track_list_row_tops.len(), 1);
    assert_eq!(layout.lane_tops.len(), 1);
    assert_eq!(layout.track_list_row_tops[0], layout.lane_tops[0]);
    assert_eq!(layout.lane_tops[0], ruler_top + 30.0);
}

#[test]
fn u20_wheel_areas_and_modifiers() {
    // (a) トラック一覧の上で Ctrl + 奥に 1 段: 表示幅の中央の時刻を固定点にする
    let mut a = Fixture::new("u20a");
    a.load_long_tracks(10);
    a.calibrate_default(Some(1000.0));
    let center = must(a.app().layout().track_list, "track_list").center();
    a.hover(center);
    a.lines(-1.0, CTRL);
    assert_close(
        a.app().viewport().pixels_per_second,
        118.9207115002721,
        "拡大率",
    );
    assert_close(
        a.app().viewport().start_sec.0,
        0.7955179237314276,
        "表示開始時刻",
    );

    // (b) トラック一覧の上で Shift + 手前に 1 段
    let mut b = Fixture::new("u20b");
    b.load_long_tracks(10);
    b.calibrate_default(Some(1000.0));
    let center = must(b.app().layout().track_list, "track_list").center();
    b.hover(center);
    b.lines(1.0, SHIFT);
    assert_eq!(b.app().viewport().start_sec, Seconds(1.0));
    assert_eq!(b.app().vertical_scroll(), 0.0);

    // (c) 時間ルーラーの上で修飾キーなし + 手前に 1 段
    let mut c = Fixture::new("u20c");
    c.load_long_tracks(10);
    c.calibrate_default(Some(1000.0));
    let pos = c.ruler_pos(250.0);
    c.hover(pos);
    c.lines(1.0, NONE);
    assert_eq!(c.app().vertical_scroll(), 40.0);
    assert_eq!(c.app().viewport().pixels_per_second, 100.0);
    assert_eq!(c.app().viewport().start_sec, Seconds(0.0));

    // (d) Ctrl と Shift を同時に押して奥に 1 段: 拡大として扱う
    let mut d = Fixture::new("u20d");
    d.load_long_tracks(10);
    d.calibrate_default(Some(1000.0));
    let pos = d.lanes_pos(250.0, 10.0);
    d.hover(pos);
    d.lines(-1.0, CTRL_SHIFT);
    assert_close(
        d.app().viewport().pixels_per_second,
        118.9207115002721,
        "拡大率",
    );
    assert_close(
        d.app().viewport().start_sec.0,
        0.3977589618657138,
        "表示開始時刻",
    );

    // (e) Ctrl + 行単位 2.0 (奥向き) を 1 回
    let mut e = Fixture::new("u20e");
    e.load_long_tracks(10);
    e.calibrate_default(Some(1000.0));
    let pos = e.lanes_pos(250.0, 10.0);
    e.hover(pos);
    e.lines(-2.0, CTRL);
    assert_close(
        e.app().viewport().pixels_per_second,
        141.4213562373095,
        "拡大率",
    );
    assert_close(
        e.app().viewport().start_sec.0,
        0.7322330470336313,
        "表示開始時刻",
    );

    // (f) 拡大率を 32768 にしてから、上限を超える段数 (奥へ 8 段 = 4 倍) を回す
    let mut f = Fixture::new("u20f");
    f.load_long_tracks(10);
    f.calibrate_default(Some(1000.0));
    for _ in 0..10 {
        f.click_label("拡大");
    }
    assert_eq!(f.app().viewport().pixels_per_second, 65536.0);
    f.click_label("縮小");
    assert_eq!(f.app().viewport().pixels_per_second, 32768.0);
    let pos = f.lanes_pos(250.0, 10.0);
    f.hover(pos);
    f.lines(-8.0, CTRL);
    assert_eq!(f.app().viewport().pixels_per_second, 65536.0);
}

#[test]
fn u20_the_menu_toolbar_and_status_areas_ignore_the_wheel() {
    let mut fixture = Fixture::new("u20x");
    fixture.load_long_tracks(10);
    fixture.calibrate_default(Some(1000.0));
    let toolbar = must(fixture.app().layout().toolbar, "toolbar");
    let status = must(fixture.app().layout().status, "status");
    let menu = Pos2::new(toolbar.center().x, toolbar.top() - 4.0);
    for pos in [toolbar.center(), status.center(), menu] {
        fixture.hover(pos);
        fixture.lines(1.0, NONE);
        fixture.lines(1.0, SHIFT);
        fixture.lines(-1.0, CTRL);
        assert_eq!(fixture.app().vertical_scroll(), 0.0, "{pos:?}");
        assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0), "{pos:?}");
        assert_eq!(fixture.app().viewport().pixels_per_second, 100.0, "{pos:?}");
    }
}

#[test]
fn u11_the_track_list_scrolls_with_the_timeline_and_the_scroll_is_clamped() {
    // 手前に 4 段: 3 番目の行と 3 番目のレーンの上端が同じ y で、どちらも 160 px 小さくなる
    let mut main = Fixture::new("u11");
    main.load_long_tracks(10);
    main.calibrate_default(Some(1000.0));
    let before_rows = main.app().layout().track_list_row_tops.clone();
    let before_lanes = main.app().layout().lane_tops.clone();
    let pos = main.lanes_pos(250.0, 10.0);
    main.hover(pos);
    for _ in 0..4 {
        main.lines(1.0, NONE);
    }
    assert_eq!(main.app().vertical_scroll(), 160.0);
    let rows = &main.app().layout().track_list_row_tops;
    let lanes = &main.app().layout().lane_tops;
    assert_eq!(rows[2], lanes[2]);
    assert_eq!(rows[2], before_rows[2] - 160.0);
    assert_eq!(lanes[2], before_lanes[2] - 160.0);

    // 96 × 10 = 960、表示の高さ 400 → 上限 560 (14 段)
    // (a) 14 段 (b) 30 段 (c) 続けて奥に 30 段
    let mut a = Fixture::new("u11a");
    a.load_long_tracks(10);
    a.calibrate_default(Some(1000.0));
    let pos = a.lanes_pos(250.0, 10.0);
    a.hover(pos);
    a.lines(14.0, NONE);
    assert_eq!(a.app().vertical_scroll(), 560.0);

    let mut b = Fixture::new("u11b");
    b.load_long_tracks(10);
    b.calibrate_default(Some(1000.0));
    let pos = b.lanes_pos(250.0, 10.0);
    b.hover(pos);
    b.lines(30.0, NONE);
    assert_eq!(b.app().vertical_scroll(), 560.0);
    b.lines(-30.0, NONE);
    assert_eq!(b.app().vertical_scroll(), 0.0);

    // (d) 縦スクロール量 560 の状態で表示の高さを 600 px にする
    let mut d = Fixture::new("u11d");
    d.load_long_tracks(10);
    d.calibrate_default(Some(1000.0));
    let pos = d.lanes_pos(250.0, 10.0);
    d.hover(pos);
    d.lines(14.0, NONE);
    assert_eq!(d.app().vertical_scroll(), 560.0);
    d.calibrate(None, 600.0);
    assert_eq!(d.app().vertical_scroll(), 360.0);

    // (e) 縦スクロール量 360、表示の高さ 400 px の状態で、表示の高さを 600 px にする
    let mut e = Fixture::new("u11e");
    e.load_long_tracks(10);
    e.calibrate_default(Some(1000.0));
    let pos = e.lanes_pos(250.0, 10.0);
    e.hover(pos);
    e.lines(9.0, NONE);
    assert_eq!(e.app().vertical_scroll(), 360.0);
    e.calibrate(None, 600.0);
    assert_eq!(e.app().vertical_scroll(), 360.0);
}

// ---- V8、V12、V20、V22、V23: 座標とクリック ----

#[test]
fn v8_a_the_ruler_the_waveform_and_the_playhead_use_the_same_x_at_the_default_zoom() {
    let mut fixture = Fixture::new("v8a");
    // 時刻 2.0 のサンプル (8000 Hz の 16000 番目) だけ 0.5 にした 20 秒の信号
    let path = fixture
        .tmp
        .write("peak.wav", &silent_wav(20, &[(16000, 16384)]));
    fixture.load(&path);
    fixture.calibrate_default(Some(1000.0));
    let pos = fixture.ruler_pos(200.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().playhead(), Seconds(2.0));

    let ticks = fixture.vertical_lines(TICK_COLOR);
    let waves = fixture.waveform_lines();
    let playheads = fixture.vertical_lines(PLAYHEAD_COLOR);
    assert!(ticks.iter().any(|&(x, _)| x == 200.0), "{ticks:?}");
    assert!(
        waves.iter().any(|&(x, length)| x == 200.0 && length > 5.0),
        "{waves:?}"
    );
    assert!(playheads.iter().any(|&(x, _)| x == 200.0), "{playheads:?}");
    assert!(fixture.painted_texts().iter().any(|t| t == "0:02"));
}

#[test]
fn v8_b_the_ruler_the_waveform_and_the_playhead_use_the_same_x_when_zoomed() {
    let mut fixture = Fixture::new("v8b");
    let path = fixture
        .tmp
        .write("peak.wav", &silent_wav(20, &[(16000, 16384)]));
    fixture.load(&path);
    fixture.calibrate_default(Some(1000.0));
    // 拡大率 200、表示開始時刻 1.25 にする (Ctrl+ホイールの奥へ 4 段 = 2 倍で x = 250 を固定)
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-4.0, CTRL);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.25));
    let pos = fixture.ruler_pos(150.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().playhead(), Seconds(2.0));

    let ticks = fixture.vertical_lines(TICK_COLOR);
    let waves = fixture.waveform_lines();
    let playheads = fixture.vertical_lines(PLAYHEAD_COLOR);
    assert!(ticks.iter().any(|&(x, _)| x == 150.0), "{ticks:?}");
    assert!(
        waves.iter().any(|&(x, length)| x == 150.0 && length > 5.0),
        "{waves:?}"
    );
    assert!(playheads.iter().any(|&(x, _)| x == 150.0), "{playheads:?}");
    assert!(fixture.painted_texts().iter().any(|t| t == "0:02.0"));
}

/// 範囲選択 1.0〜3.0 を時間ルーラーのドラッグで作る (拡大率 100、表示開始時刻 0)。
fn select_1_to_3(fixture: &mut Fixture) {
    let from = fixture.ruler_pos(100.0);
    let to = fixture.ruler_pos(300.0);
    fixture.drag(from, to);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(3.0)))
    );
}

#[test]
fn v22_clicking_the_ruler_seeks_and_clears_the_selection() {
    let mut fixture = Fixture::new("v22");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    select_1_to_3(&mut fixture);
    let pos = fixture.ruler_pos(500.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().playhead(), Seconds(5.0));
    assert_eq!(fixture.app().selection(), None);
}

#[test]
fn v12_clicking_a_lane_seeks_and_clears_the_selection() {
    let mut fixture = Fixture::new("v12");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    select_1_to_3(&mut fixture);
    let pos = fixture.lanes_pos(500.0, 40.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().playhead(), Seconds(5.0));
    assert_eq!(fixture.app().selection(), None);
}

#[test]
// f005 以降、レーンのドラッグは開始位置補正を変える (O5)。 範囲選択・再生位置・表示は変えない
fn v20_dragging_in_a_lane_changes_neither_the_selection_nor_the_playhead_nor_the_view() {
    let mut fixture = Fixture::new("v20");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    let from = fixture.lanes_pos(100.0, 40.0);
    let to = fixture.lanes_pos(300.0, 40.0);
    fixture.drag(from, to);
    assert_eq!(fixture.app().selection(), None);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
}

#[test]
fn v23_the_area_below_the_last_lane_behaves_like_a_lane() {
    let mut fixture = Fixture::new("v23");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    select_1_to_3(&mut fixture);
    // (a) 最後のレーンより下 (レーンの表示領域の上端から 200 px 下) をクリック
    let pos = fixture.lanes_pos(500.0, 200.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().playhead(), Seconds(5.0));
    assert_eq!(fixture.app().selection(), None);

    // (b) 範囲選択を作り直し、同じ高さで x = 100 から x = 300 までドラッグ
    select_1_to_3(&mut fixture);
    let from = fixture.lanes_pos(100.0, 200.0);
    let to = fixture.lanes_pos(300.0, 200.0);
    fixture.drag(from, to);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(3.0)))
    );
    assert_eq!(fixture.app().playhead(), Seconds(5.0));

    // (c) トラックがない状態で、レーンの表示領域の x = 300 をクリック
    let mut empty = Fixture::new("v23c");
    empty.calibrate_default(Some(1000.0));
    let pos = empty.lanes_pos(300.0, 100.0);
    empty.click_at(pos);
    assert_eq!(empty.app().playhead(), Seconds(3.0));
    assert_eq!(empty.app().selection(), None);
}

#[test]
fn releasing_over_the_ruler_without_pressing_there_does_not_move_the_playhead() {
    let mut fixture = Fixture::new("release");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    // 時間ルーラーの外 (ツールバー) で押し、時間ルーラーの上で離す
    let toolbar = must(fixture.app().layout().toolbar, "toolbar");
    let from = toolbar.right_center() - vec2(5.0, 0.0);
    let to = fixture.ruler_pos(500.0);
    fixture.drag(from, to);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert_eq!(fixture.app().selection(), None);
}

// ---- E1〜E7: エラー表示 ----

const E1_MESSAGE: &str = "「broken.wav」を読み込めませんでした。ファイルが壊れているか、対応していない形式です。WAV、FLAC、MP3、OGG Vorbis のファイルを選んでください。";

const E4_MESSAGE: &str = "「low.wav」はサンプルレートが 7999 Hz のため読み込めません。8000 Hz 以上 384000 Hz 以下のファイルを選んでください。";

fn broken_wav(fixture: &Fixture) -> PathBuf {
    fixture.tmp.write("broken.wav", b"not audio")
}

fn low_wav(fixture: &Fixture) -> PathBuf {
    fixture
        .tmp
        .write("low.wav", &wav_pcm16(1, 7999, &[0, 16384, -32768, 32767]))
}

fn assert_no_job_row(fixture: &Fixture) {
    assert!(
        fixture
            .harness
            .query_by_label_contains("読み込み中: ")
            .is_none()
    );
}

#[test]
fn e1_a_broken_file_shows_the_error_window() {
    let mut fixture = Fixture::new("e1");
    let path = broken_wav(&fixture);
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.label_count(E1_MESSAGE), 1);
    assert!(fixture.has_label("エラー"));
    assert_eq!(fixture.track_count(), 0);
    assert_no_job_row(&fixture);
}

#[test]
fn e2_closing_the_window_and_loading_a_good_file() {
    let mut fixture = Fixture::new("e2");
    let path = broken_wav(&fixture);
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert!(fixture.has_label("エラー"));

    fixture.click_label("閉じる");
    assert!(!fixture.has_label("エラー"));
    assert!(fixture.error_messages().is_empty());

    let good = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.load(&good);
    assert!(!fixture.has_label("エラー"));
    assert_eq!(fixture.track_count(), 1);
}

#[test]
fn e3_a_missing_file_shows_the_path() {
    let mut fixture = Fixture::new("e3");
    let missing = fixture.tmp.path().join("missing.wav");
    fixture.start_load("歌ってみたボーカル", &missing);
    fixture.wait_jobs_and_reopen();
    let expected = format!(
        "「{}」が見つかりません。ファイルが移動または削除されていないか確かめてください。",
        missing.display()
    );
    assert_eq!(fixture.label_count(&expected), 1);
    assert_eq!(fixture.track_count(), 0);
}

#[test]
fn e4_a_low_sample_rate_file_shows_the_range() {
    let mut fixture = Fixture::new("e4");
    let path = low_wav(&fixture);
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.label_count(E4_MESSAGE), 1);
    assert_eq!(fixture.track_count(), 0);
}

#[test]
fn e5_an_unwritable_cache_folder_shows_the_pcm_folder() {
    let mut fixture = Fixture::with_config("e5", |config, tmp| {
        // `cache` という名前のファイルを置いて、キャッシュフォルダと `pcm` フォルダを作れなくする
        std::fs::write(tmp.cache_dir(), b"file").unwrap();
        config.cache_dir = tmp.cache_dir();
    });
    let path = fixture.tmp.write("sine.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    let expected = format!(
        "「sine.wav」の一時データを書き込めませんでした。ディスクの空き容量と、フォルダ「{}\\cache\\pcm\\」に書き込めるかを確かめてください。",
        fixture.tmp.path().display()
    );
    assert_eq!(
        fixture.label_count(&expected),
        1,
        "{:?}",
        fixture.error_messages()
    );
    assert_eq!(fixture.track_count(), 0);
}

#[test]
fn e6_the_error_window_is_not_modal_and_collects_messages_in_order() {
    let mut fixture = Fixture::new("e6");
    let broken = broken_wav(&fixture);
    fixture.start_load("歌ってみたボーカル", &broken);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.error_messages(), [E1_MESSAGE]);

    // 開いたまま「拡大」を押せる
    assert_eq!(fixture.app().viewport().pixels_per_second, 100.0);
    fixture.click_label("拡大");
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);

    // 続けて E3 のパスで読み込む
    let missing = fixture.tmp.path().join("missing.wav");
    fixture.start_load("歌ってみたボーカル", &missing);
    fixture.wait_jobs_and_reopen();
    let e3 = format!(
        "「{}」が見つかりません。ファイルが移動または削除されていないか確かめてください。",
        missing.display()
    );
    assert_eq!(fixture.error_messages(), [E1_MESSAGE.to_string(), e3]);

    // 「閉じる」の後にもう一度 E4 の WAV を読み込むと、E4 の文だけが並ぶ
    fixture.click_label("閉じる");
    let low = low_wav(&fixture);
    fixture.start_load("歌ってみたボーカル", &low);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.error_messages(), [E4_MESSAGE]);
    assert_eq!(fixture.label_count(E4_MESSAGE), 1);
    assert!(!fixture.has_label(E1_MESSAGE));
}

#[test]
fn e7_read_failures_show_the_path() {
    let mut fixture = Fixture::with_config("e7", |config, _| {
        config.fs = Arc::new(FlakyFs);
        config.decoder = Arc::new(DefaultDecoder);
    });
    let locked = fixture.tmp.write("locked.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &locked);
    fixture.wait_jobs_and_reopen();
    let expected = format!(
        "「{}」を読み取れませんでした。ほかのアプリがファイルを使っていないか、読み取りの権限があるかを確かめてください。",
        locked.display()
    );
    assert_eq!(fixture.error_messages(), [expected]);
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.tmp.tmp_files().is_empty());

    let flaky = fixture.tmp.write("flaky.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &flaky);
    fixture.wait_jobs_and_reopen();
    let messages = fixture.error_messages();
    assert_eq!(messages.len(), 2, "{messages:?}");
    let prefix = format!("「{}」を読み取れませんでした。", flaky.display());
    assert!(messages[1].starts_with(&prefix), "{}", messages[1]);
    assert_eq!(fixture.track_count(), 0);
    assert!(fixture.tmp.tmp_files().is_empty());
}
