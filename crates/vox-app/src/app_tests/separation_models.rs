//! 分離のモデル (f225) の画面のテスト。 通信はしない。

use std::ops::{Deref, DerefMut};

use egui::accesskit::{Role, Toggled};
use egui::{CornerRadius, Key};
use vox_core::test_doubles::clock::FakeClock;
use vox_core::test_doubles::model_transport::{FakeTransport, Reply, Step};
use vox_core::test_doubles::separation::{FakeSeparator, SMALL_MODELS, place_small_model};
use vox_core::test_doubles::stop::StopPoint;
use vox_core::{
    AutosaveSession, Clock, ModelCheck, ModelDownloadFailure, ModelDownloadResult, RealAutosaveFs,
    SEPARATION_MODELS, SeparationError, SeparationModel, SessionEvent, SettingsFs, TransportError,
};

use super::autosave::stopped_write_scene_with;
use super::fonts_layout::SCALES;
use super::project::{CONFIRM, accepts_close, make_project};
use super::switch_confirm::question;
use super::*;

const TITLE: &str = "ボーカル分離のモデル";
/// `SMALL_MODELS` のラジオボタンの名前。
const DISTILLED: &str = "蒸留版（1 MB）";
const FULL: &str = "本家版（2 MB）";
/// `SEPARATION_MODELS` のラジオボタンの名前。
const REAL_DISTILLED: &str = "蒸留版（219 MB）";
const REAL_FULL: &str = "本家版（464 MB）";
const GIGABYTE_8: u64 = 8_000_000_000;

const DISCLAIMER: &str = "モデルのダウンロードと使用は自己責任でお願いします。 学習音源に利用制限のあるものが含まれるため、商用利用は各自で確認してください。";
const CPU_HINT: &str = "GPU がない PC でも使えます";
const FULL_HINT: &str = "専用メモリが 6 GB 以上の GPU が要ります";
const REMOVE_HINT: &str = "もう一度ダウンロードすると、また使えます";
const ALREADY_DOWNLOADED: &str = "ダウンロード済みです";
const DOWNLOAD_AFTER_PROBE: &str = "GPU を調べ終わるとダウンロードできます";
const SELECT_AFTER_PROBE: &str = "GPU を調べ終わると選べます";
const NO_GPU_FOR_FULL: &str = "この PC には、本家版に使える GPU がありません";
const IN_USE: &str = "分離が終わると削除できます";
const UNSUPPORTED: &str = "Windows 11 か Windows 10（22H2）で使えます";

/// `SMALL_MODELS` に、GPU が要る 3 つ目のモデルを足した一覧。 ファイルは本家版と同じもの。
const THREE_MODELS: &[SeparationModel] = &[
    SMALL_MODELS[0],
    SMALL_MODELS[1],
    SeparationModel {
        id: "small-third",
        setting_name: "third",
        display_name: "第三版",
        size_label: "3 MB",
        author: "test3",
        license: "BSD-3-Clause",
        source: "huggingface.co/test/small-third",
        revision: "r3",
        min_gpu_bytes: 6_500_000_000,
        runs_on_cpu: false,
        files: SMALL_MODELS[1].files,
    },
];

/// 本家版の下限を 8 GB にした一覧。
const EIGHT_GIGABYTE_MODELS: &[SeparationModel] = &[
    SMALL_MODELS[0],
    SeparationModel {
        min_gpu_bytes: GIGABYTE_8,
        ..SMALL_MODELS[1]
    },
];

// ---- 偽のファイル操作 ----

/// 立てた旗の操作だけを失敗させる。
#[derive(Default)]
struct FaultyModelFs {
    refuse_create: AtomicBool,
    refuse_remove: AtomicBool,
}

impl FileOps for FaultyModelFs {
    fn create_exclusive(&self, path: &Path) -> io::Result<Box<dyn std::io::Write + Send>> {
        if self.refuse_create.load(Ordering::SeqCst) {
            return Err(io::Error::other("作れない (テスト)"));
        }
        RealFileOps.create_exclusive(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let refused = self.refuse_remove.load(Ordering::SeqCst)
            && path
                .extension()
                .is_some_and(|extension| extension == "onnx");
        if refused {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.remove_file(path)
    }
}

/// 設定フォルダを作れない。
struct UnwritableSettings;

impl SettingsFs for UnwritableSettings {
    fn create_dir_all(&self, _path: &Path) -> io::Result<()> {
        Err(io::Error::other("フォルダを作れない (テスト)"))
    }
}

// ---- 画面の準備 ----

/// 偽の通信と GPU の調べを差し込んだ画面。 一覧は、`setup` で替えなければ `SMALL_MODELS`。
struct Models {
    fixture: Fixture,
    transport: Arc<FakeTransport>,
}

impl Deref for Models {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        &self.fixture
    }
}

impl DerefMut for Models {
    fn deref_mut(&mut self) -> &mut Fixture {
        &mut self.fixture
    }
}

impl Models {
    fn with(
        label: &str,
        separator: &Arc<FakeSeparator>,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
    ) -> Models {
        Models::with_app(label, separator, setup, |app| app)
    }

    /// `with` に加え、アプリを作った後に `customize_app` で差し替える。
    fn with_app(
        label: &str,
        separator: &Arc<FakeSeparator>,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
        customize_app: impl FnOnce(VoxApp) -> VoxApp,
    ) -> Models {
        Models::build(label, separator, setup, |_, _| {}, customize_app)
    }

    /// `with` に加え、自動保存を組み込んで、オリジナル音源を読み込んだ画面。 自動では分離しないので、分離は
    /// 「解析」から始める。
    fn with_original(
        label: &str,
        separator: &Arc<FakeSeparator>,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
    ) -> Models {
        let mut models = Models::build(
            label,
            separator,
            setup,
            |session, tmp| {
                session.attach_autosave(AutosaveSession::start(
                    tmp.path().join("autosave"),
                    FakeClock::new(0) as Arc<dyn Clock>,
                    Arc::new(RealAutosaveFs),
                    4242,
                ));
            },
            |app| app,
        );
        let path = models.tmp.write("song.wav", &l1_wav());
        models.start_load("オリジナル音源", &path);
        models.wait_jobs_and_reopen();
        models
    }

    fn build(
        label: &str,
        separator: &Arc<FakeSeparator>,
        setup: impl FnOnce(&mut SessionConfig, &TempDir),
        prepare_session: impl FnOnce(&mut Session, &TempDir),
        customize_app: impl FnOnce(VoxApp) -> VoxApp,
    ) -> Models {
        let transport = FakeTransport::new();
        let shared_transport = Arc::clone(&transport);
        let shared_separator = Arc::clone(separator);
        let fixture = Fixture::with_parts(
            label,
            move |config, tmp| {
                config.separation_models = SMALL_MODELS;
                config.model_transport = shared_transport;
                config.vocal_separator = shared_separator;
                setup(config, tmp);
            },
            prepare_session,
            customize_app,
        );
        Models { fixture, transport }
    }

    /// 専用メモリが `bytes` の GPU がある PC。
    fn with_gpu(label: &str, bytes: u64) -> Models {
        Models::with(label, &FakeSeparator::with_gpu(bytes), |_, _| {})
    }

    /// `installed` のモデルを置いてから起動する。
    fn installed(label: &str, installed: &'static [SeparationModel]) -> Models {
        Models::with(
            label,
            &FakeSeparator::with_gpu(GIGABYTE_8),
            move |_, tmp| {
                for model in installed {
                    place_small_model(&tmp.path().join("models").join(model.id), model);
                }
            },
        )
    }

    /// メニューからウィンドウを開く (GPU の調べは待たない)。
    fn open_window(&mut self) {
        self.click_label("設定");
        self.press("ボーカル分離のモデル…");
    }

    /// ウィンドウを開き、GPU の調べが終わるまで待つ。
    fn open_ready(&mut self) {
        self.open_window();
        self.wait_jobs();
    }

    /// 「解析」>「ボーカルを分離し直す」を選ぶ (モデルがなければ、分離を待つ形でウィンドウを開く)。
    fn separate_by_hand(&mut self) {
        self.choose_menu_item("解析", "ボーカルを分離し直す");
        self.harness.run_steps(3);
    }

    fn window_open(&self) -> bool {
        self.harness
            .query_all_by_role_and_label(Role::Window, TITLE)
            .count()
            == 1
    }

    fn close_window(&mut self) {
        self.click_button("Close window");
    }

    /// ウィンドウの中の文。
    #[track_caller]
    fn texts(&self) -> Vec<String> {
        window_labels(&self.harness, TITLE)
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    }

    /// (印が付いているか, 押せるか)。
    #[track_caller]
    fn radio(&self, name: &str) -> (bool, bool) {
        let node = self.part(Role::RadioButton, name);
        let access = node.accesskit_node();
        (
            access.toggled() == Some(Toggled::True),
            !access.is_disabled(),
        )
    }

    fn press_radio(&mut self, name: &str) {
        self.part(Role::RadioButton, name).click();
        self.harness.run_steps(3);
    }

    #[track_caller]
    fn enabled(&self, button: &str) -> bool {
        !self
            .part(Role::Button, button)
            .accesskit_node()
            .is_disabled()
    }

    /// `ダウンロード` を押して、終わるまで待つ。
    fn download(&mut self) {
        self.press("ダウンロード");
        self.wait_jobs();
    }

    fn downloaded_count(&self) -> usize {
        self.label_count("ダウンロード済み")
    }

    /// 上から `index` 番目の `削除`。
    fn press_remove(&mut self, index: usize) {
        let mut buttons: Vec<_> = self
            .harness
            .query_all_by_role_and_label(Role::Button, "削除")
            .collect();
        buttons.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        assert!(buttons.len() > index, "{index} 番目の「削除」がある");
        buttons[index].click();
        self.harness.run_steps(3);
    }

    /// ウィンドウの中か外 (ステータス表示) の `キャンセル` を押す。
    fn press_cancel(&mut self, in_the_window: bool) {
        let mut buttons = self
            .harness
            .query_all_by_role_and_label(Role::Button, "キャンセル")
            .filter(|node| in_window(node) == in_the_window);
        let button = buttons.next();
        assert!(button.is_some(), "「キャンセル」: 窓の中 {in_the_window}");
        assert!(buttons.next().is_none(), "1 つだけ");
        if let Some(button) = button {
            button.click();
        }
        drop(buttons);
        self.harness.run_steps(3);
    }

    fn model_dir(&self, id: &str) -> PathBuf {
        self.tmp.path().join("models").join(id)
    }

    /// モデルのフォルダのファイル名 (名前順)。
    fn files(&self, id: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.model_dir(id)) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// 呼ばれた URL のファイル名。
    fn requested(&self) -> Vec<String> {
        self.transport
            .requests()
            .iter()
            .map(|url| url.rsplit('/').next().unwrap_or_default().to_string())
            .collect()
    }

    /// 2 つ目のファイルの応答の前で止めて、蒸留版のダウンロードを始める (進み具合は 14 / 33 バイトで 42%)。
    fn stop_at_the_second_file(&mut self) -> StopHandle {
        let (point, handle) = StopPoint::new();
        self.transport.hold_response("core.onnx.data", point);
        self.press("ダウンロード");
        handle.wait_arrived();
        self.harness.run_steps(3);
        handle
    }

    fn saved_setting(&mut self) -> String {
        self.session_mut().wait_audio_idle();
        std::fs::read_to_string(self.tmp.path().join("settings").join("settings.json"))
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    }
}

// ---- 分離の失敗の知らせ (f226) ----

#[test]
fn a_failed_separation_is_told_in_the_error_window() {
    let mut models = Models::installed("f226-failed", &SMALL_MODELS[..1]);
    let path = models.tmp.write("song.wav", &l1_wav());
    models.start_load("オリジナル音源", &path);
    models.wait_jobs_and_reopen();
    models.session_mut().start_gpu_probe();
    models.wait_jobs();
    let track = models.session().document().tracks()[0].id;

    // この画面はセッションのフォルダを持たないので、始める前に失敗する
    assert_eq!(models.session_mut().start_separation(track), None);
    models.harness.run_steps(3);

    assert_eq!(
        models.error_messages(),
        [
            "「song」のボーカルを分離できませんでした。 作業用のファイルを書き込めません。 ディスクの空き容量を確かめてから、「解析」→「ボーカルを分離し直す」でやり直してください。"
        ]
    );
}

// ---- T1: メニューとウィンドウの中身 ----

#[test]
fn t1_the_window_lists_the_disclaimer_and_both_models() {
    let mut models = Models::with(
        "f225-t1",
        &FakeSeparator::with_gpu(GIGABYTE_8),
        |config, _| {
            config.separation_models = SEPARATION_MODELS;
        },
    );
    assert!(!models.window_open());
    models.open_ready();
    assert!(models.window_open());
    assert_eq!(
        models.texts(),
        [
            DISCLAIMER,
            "作者: musetric",
            "ライセンス: Apache-2.0",
            "ダウンロード元: huggingface.co/musetric/mel-band-roformer-duality-student-onnx",
            "作者: Kimberley Jensen（ONNX への変換は audiojs）",
            "ライセンス: MIT",
            "ダウンロード元: huggingface.co/audiojs/mel-roformer",
        ]
    );
    assert_eq!(models.radio(REAL_DISTILLED), (true, true));
    assert_eq!(models.radio(REAL_FULL), (false, true));
    assert!(models.enabled("ダウンロード"));
    assert_eq!(models.downloaded_count(), 0);
    assert_eq!(
        models.tooltip_of(Role::RadioButton, REAL_DISTILLED),
        [CPU_HINT]
    );
    assert_eq!(models.tooltip_of(Role::RadioButton, REAL_FULL), [FULL_HINT]);
}

#[test]
fn t1_the_remove_button_has_its_hint_and_the_app_stays_usable() {
    let mut models = Models::installed("f225-t1-use", &SMALL_MODELS[..1]);
    models.open_ready();
    assert_eq!(models.downloaded_count(), 1);
    assert_eq!(models.tooltip_of(Role::Button, "削除"), [REMOVE_HINT]);

    let path = models.tmp.write("sine.wav", &l1_wav());
    models.load(&path);
    assert_eq!(models.track_count(), 1);
    models.harness.key_press(Key::Space);
    models.harness.run_steps(3);
    assert!(models.session().is_playing());
    models.harness.key_press(Key::Space);
    models.harness.run_steps(3);
    models.harness.key_press_modifiers(CTRL, Key::Z);
    models.harness.run_steps(3);
    assert_eq!(models.track_count(), 0);
    assert!(models.window_open());
}

#[test]
fn the_window_is_560_px_wide_with_indented_rows_and_12_px_between_the_groups() {
    let mut models = Models::with_gpu("f225-layout", GIGABYTE_8);
    models.open_ready();
    let frames: Vec<f32> = models
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape)
                if shape.blur_width == 0.0 && shape.corner_radius == CornerRadius::same(24) =>
            {
                Some(shape.rect.width())
            }
            _ => None,
        })
        .collect();
    // 中身 560、余白 24 と線 1 が左右
    assert_eq!(frames, [610.0]);

    let labels = window_labels(&models.harness, TITLE);
    let row = |text: &str| {
        must(
            labels
                .iter()
                .find(|(label, _)| label == text)
                .map(|row| row.1),
            text,
        )
    };
    let first = models.part(Role::RadioButton, DISTILLED).rect();
    let second = models.part(Role::RadioButton, FULL).rect();
    let download = models.part(Role::Button, "ダウンロード").rect();
    assert_eq!(row("作者: test").left() - first.left(), 24.0);
    assert_eq!(second.left(), first.left());
    assert_eq!(download.left(), first.left());
    assert_eq!(
        second.top() - row("ダウンロード元: huggingface.co/test/small-distilled").bottom(),
        12.0
    );
    assert_eq!(
        download.top() - row("ダウンロード元: huggingface.co/test/small-full").bottom(),
        12.0
    );
}

#[test]
fn the_download_source_of_the_distilled_model_is_one_line_in_a_window_that_fits_the_screen() {
    // 初回のウィンドウの内側の大きさ
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    for pixels_per_point in SCALES {
        let mut fixture = Fixture::launch_built(
            "f225-one-line",
            with_app_fonts(Harness::builder().with_pixels_per_point(pixels_per_point)),
            screen.size(),
            |config, _| {
                config.separation_models = SEPARATION_MODELS;
                config.model_transport = FakeTransport::new();
                config.vocal_separator = FakeSeparator::with_gpu(GIGABYTE_8);
            },
            |_, _| {},
            |app| app,
            None,
        );
        fixture.click_label("設定");
        fixture.press("ボーカル分離のモデル…");
        fixture.wait_jobs();

        let labels = window_labels(&fixture.harness, TITLE);
        let height = |text: &str| {
            let row = labels.iter().find(|(label, _)| label == text);
            must(row.map(|row| row.1), text).height()
        };
        assert_eq!(
            height(
                "ダウンロード元: huggingface.co/musetric/mel-band-roformer-duality-student-onnx"
            ),
            height("作者: musetric"),
            "{pixels_per_point}"
        );
        let window = fixture
            .harness
            .get_by_role_and_label(Role::Window, TITLE)
            .rect();
        assert!(
            screen.contains_rect(window),
            "{pixels_per_point}: {window:?}"
        );
    }
}

// ---- T2: 選んでダウンロードする ----

#[test]
fn t2_only_the_selected_model_is_downloaded_and_then_the_other_one() {
    let mut models = Models::with_gpu("f225-t2", GIGABYTE_8);
    models.open_ready();
    assert_eq!(models.radio(DISTILLED), (true, true));
    assert_eq!(models.radio(FULL), (false, true));
    assert!(models.tooltip_of(Role::Button, "ダウンロード").is_empty());

    models.download();
    assert_eq!(models.requested(), ["core.onnx", "core.onnx.data"]);
    assert_eq!(models.downloaded_count(), 1);
    assert!(models.has_label("削除"));
    assert!(!models.enabled("ダウンロード"));
    assert_eq!(
        models.tooltip_of(Role::Button, "ダウンロード"),
        [ALREADY_DOWNLOADED]
    );

    models.press_radio(FULL);
    assert_eq!(models.radio(FULL), (true, true));
    assert!(
        models
            .saved_setting()
            .contains(r#""separation_model":"full""#)
    );
    assert!(models.enabled("ダウンロード"));
    models.download();
    assert_eq!(
        models.requested(),
        ["core.onnx", "core.onnx.data", "full.onnx"]
    );
    assert_eq!(models.downloaded_count(), 2);
    assert!(models.error_messages().is_empty());
}

#[test]
fn t2_the_started_download_continues_when_the_selection_changes() {
    let mut models = Models::with_gpu("f225-t2-change", GIGABYTE_8);
    models.open_ready();
    let stop = models.stop_at_the_second_file();

    models.press_radio(FULL);
    assert_eq!(models.radio(FULL), (true, true));
    assert!(models.has_label("ダウンロードしています… 42%"));
    assert!(!models.has_button("ダウンロード"));

    stop.release();
    models.wait_jobs();
    assert_eq!(models.requested(), ["core.onnx", "core.onnx.data"]);
    assert_eq!(models.downloaded_count(), 1);
    assert!(models.enabled("ダウンロード"), "本家版はまだ");
}

// ---- T3・T4: GPU ----

#[test]
fn t3_the_full_model_needs_the_dedicated_memory_of_its_limit() {
    for (bytes, usable) in [(5_999_999_999, false), (6_000_000_000, true)] {
        let separator = FakeSeparator::with_gpu(bytes);
        let mut models = Models::with("f225-t3", &separator, |config, _| {
            config.separation_models = SEPARATION_MODELS;
        });
        models.open_ready();
        assert_eq!(models.radio(REAL_FULL), (false, usable), "{bytes}");
        let hint = if usable { FULL_HINT } else { NO_GPU_FOR_FULL };
        assert_eq!(models.tooltip_of(Role::RadioButton, REAL_FULL), [hint]);
        assert_eq!(models.radio(REAL_DISTILLED), (true, true), "{bytes}");
    }
}

#[test]
fn t3_a_failed_probe_leaves_the_full_model_unusable() {
    let separator = FakeSeparator::answering(Err(SeparationError::Other));
    let mut models = Models::with("f225-t3-failed", &separator, |_, _| {});
    models.open_ready();
    assert_eq!(models.radio(FULL), (false, false));
    assert_eq!(
        models.tooltip_of(Role::RadioButton, FULL),
        [NO_GPU_FOR_FULL]
    );
    assert!(models.enabled("ダウンロード"));
}

#[test]
fn t3_nothing_about_the_full_model_is_decided_while_probing() {
    // 本家版を置いておき、`ダウンロード済みです` より先に調べの理由を出すことを見る
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    separator.hold();
    let mut models = Models::with("f225-t3-probing", &separator, |config, tmp| {
        std::fs::create_dir_all(&config.settings_dir).unwrap();
        std::fs::write(config.settings_dir.join("settings.json"), saved("full")).unwrap();
        let model = &SMALL_MODELS[1];
        place_small_model(&tmp.path().join("models").join(model.id), model);
    });
    models.open_window();
    assert_eq!(models.radio(FULL), (true, false), "印は変えない");
    assert_eq!(
        models.tooltip_of(Role::RadioButton, FULL),
        [SELECT_AFTER_PROBE]
    );
    assert_eq!(models.radio(DISTILLED), (false, true));
    assert!(!models.enabled("ダウンロード"));
    assert_eq!(
        models.tooltip_of(Role::Button, "ダウンロード"),
        [DOWNLOAD_AFTER_PROBE]
    );

    separator.release();
    models.wait_jobs();
    assert_eq!(models.radio(FULL), (true, true));
    assert_eq!(
        models.tooltip_of(Role::Button, "ダウンロード"),
        [ALREADY_DOWNLOADED]
    );
}

#[test]
fn t3_the_distilled_model_can_be_downloaded_while_probing() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    separator.hold();
    let mut models = Models::with("f225-t3-distilled", &separator, |_, _| {});
    models.open_window();
    assert_eq!(models.radio(FULL), (false, false));
    assert!(models.enabled("ダウンロード"));
    separator.release();
    models.wait_jobs();
}

/// 音の出力の 4 つの値と、分離のモデルを保存した `settings.json`。
fn saved(model: &str) -> String {
    format!(
        r#"{{"output_device":null,"sample_rate":48000,"buffer_size":512,"cache_limit_gb":10,"separation_model":"{model}"}}"#
    )
}

/// `settings.json` を置いて起動し、ウィンドウを開く。 `gpu` が偽なら、使える GPU がない。
fn restarted(label: &str, settings: String, gpu: bool) -> Models {
    let separator = if gpu {
        FakeSeparator::with_gpu(GIGABYTE_8)
    } else {
        FakeSeparator::answering(Ok(None))
    };
    let mut models = Models::with(label, &separator, move |config, _| {
        std::fs::create_dir_all(&config.settings_dir).unwrap();
        std::fs::write(config.settings_dir.join("settings.json"), settings).unwrap();
    });
    models.open_ready();
    models
}

#[test]
fn t4_the_saved_full_model_returns_when_the_gpu_does() {
    let mut without = restarted("f225-t4-a", saved("full"), false);
    assert_eq!(without.radio(DISTILLED), (true, true));
    assert_eq!(without.radio(FULL), (false, false));
    let kept = without.saved_setting();
    assert!(kept.contains(r#""separation_model":"full""#), "{kept}");

    let with = restarted("f225-t4-b", kept, true);
    assert_eq!(with.radio(FULL), (true, true));
    assert_eq!(with.radio(DISTILLED), (false, true));
}

#[test]
fn t4_pressing_the_shown_distilled_model_keeps_it() {
    let mut without = restarted("f225-t4-c", saved("full"), false);
    without.press_radio(DISTILLED);
    let kept = without.saved_setting();
    assert!(kept.contains(r#""separation_model":"distilled""#), "{kept}");

    let with = restarted("f225-t4-d", kept, true);
    assert_eq!(with.radio(DISTILLED), (true, true));
}

// ---- T5: 保存できない ----

#[test]
fn t5_an_unsaved_selection_is_reported_and_stays_selected() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with("f225-t5", &separator, |config, _| {
        config.settings_fs = Arc::new(UnwritableSettings);
    });
    models.open_ready();
    models.press_radio(FULL);
    models.settle();
    assert!(models.has_label(
        "ボーカル分離のモデルの選択を保存できませんでした。 アプリを閉じるまでは、選んだモデルを使います。"
    ));
    assert_eq!(models.radio(FULL), (true, true));
}

// ---- T6・T7: 進み具合とキャンセル ----

#[test]
fn t6_nothing_is_requested_without_pressing_download() {
    let mut models = Models::installed("f225-t6-quiet", &SMALL_MODELS[..1]);
    models.open_ready();
    models.press_radio(FULL);
    models.press_radio(DISTILLED);
    models.press_remove(0);
    assert_eq!(models.downloaded_count(), 0);
    models.close_window();
    models.open_ready();
    assert_eq!(models.requested(), Vec::<String>::new());
}

#[test]
fn t6_editing_undo_and_playback_work_while_downloading() {
    let mut models = Models::with_gpu("f225-t6-use", GIGABYTE_8);
    let path = models.tmp.write("sine.wav", &l1_wav());
    models.load(&path);
    models.open_ready();
    let stop = models.stop_at_the_second_file();

    models.harness.get_by_label("「sine」をミュート").click();
    models.harness.run_steps(3);
    assert!(models.track_at(0).mute);
    models.harness.key_press_modifiers(CTRL, Key::Z);
    models.harness.run_steps(3);
    assert!(!models.track_at(0).mute);
    models.harness.key_press(Key::Space);
    models.harness.run_steps(3);
    assert!(models.session().is_playing());
    models.harness.key_press(Key::Space);
    models.harness.run_steps(3);
    assert!(!models.session().is_playing());
    assert!(models.has_label("ダウンロードしています… 42%"), "まだ途中");

    stop.release();
    models.wait_jobs();
    assert_eq!(models.downloaded_count(), 1);
}

#[test]
fn t6_t7_the_progress_is_shown_twice_and_either_cancel_stops_it() {
    for in_the_window in [true, false] {
        let mut models = Models::with_gpu("f225-t7-cancel", GIGABYTE_8);
        models.open_ready();
        let stop = models.stop_at_the_second_file();
        assert!(models.has_label("ダウンロードしています… 42%"));
        assert!(models.has_label("モデルをダウンロードしています: 蒸留版 42%"));
        assert_eq!(models.downloaded_count(), 0, "1 つ目だけでは済みにしない");

        models.press_cancel(in_the_window);
        models.wait_jobs();
        assert!(models.enabled("ダウンロード"), "{in_the_window}");
        assert!(!models.has_label("ダウンロードしています… 42%"));
        assert!(!models.has_label("モデルをダウンロードしています: 蒸留版 42%"));
        assert!(models.error_messages().is_empty());
        assert_eq!(models.downloaded_count(), 0);
        let files = models.files("small-distilled");
        assert!(
            !files.iter().any(|name| name.ends_with(".part")),
            "{files:?}"
        );

        stop.release();
        models.download();
        assert_eq!(models.downloaded_count(), 1);
    }
}

#[test]
fn t7_the_download_continues_after_closing_the_window_and_in_a_new_project() {
    let mut models = Models::with_gpu("f225-t7-continue", GIGABYTE_8);
    models.open_ready();
    let stop = models.stop_at_the_second_file();

    models.close_window();
    assert!(!models.window_open());
    models.file_item("新規プロジェクト");
    models.harness.run_steps(3);
    assert!(models.has_label("モデルをダウンロードしています: 蒸留版 42%"));
    models.open_window();
    assert!(models.has_label("ダウンロードしています… 42%"));

    stop.release();
    models.wait_jobs();
    assert_eq!(models.downloaded_count(), 1);
}

#[test]
fn t7_another_project_opens_without_waiting_for_the_download_or_the_gpu_probe() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    separator.hold();
    let mut models = Models::with("f225-t7-open", &separator, |_, _| {});
    let a = models.write_a();
    let other = make_project(models.tmp.path(), "other", &[&a], &[2.0]);
    models.open_window();
    let stop = models.stop_at_the_second_file();

    models.dialog.push_folder(Some(other));
    models.file_item("開く…");
    models.step_until("別のプロジェクトに切り替わらない", |f| {
        !f.session().is_opening()
    });

    // ダウンロードと GPU の調べが終わる前に、確認を出さずに切り替わる
    assert!(!models.has_label(CONFIRM));
    assert!(!models.has_label(&question("other.voxproj")));
    assert_eq!(
        models.project_line().as_deref(),
        Some("プロジェクト: other.voxproj")
    );
    assert_eq!(models.volume(), 2.0);
    assert!(models.window_open());
    assert_eq!(models.radio(FULL), (false, false), "まだ調べている");
    assert!(models.has_label("ダウンロードしています… 42%"));
    assert!(models.has_label("モデルをダウンロードしています: 蒸留版 42%"));

    separator.release();
    stop.release();
    models.wait_jobs();
    assert_eq!(models.downloaded_count(), 1);
    assert!(models.error_messages().is_empty());
}

#[test]
fn t7_closing_the_app_cancels_without_asking() {
    let mut models = Models::with_gpu("f225-t7-quit", GIGABYTE_8);
    models.open_ready();
    let (point, stop) = StopPoint::new();
    models.transport.reply(
        "core.onnx",
        Reply::steps(14, vec![Step::Data(b"disti".to_vec()), Step::Stop(point)]),
    );
    models.press("ダウンロード");
    stop.wait_arrived();
    let deadline = Instant::now() + WAIT_LIMIT;
    while !models
        .files("small-distilled")
        .iter()
        .any(|name| name.ends_with(".part"))
    {
        assert!(Instant::now() < deadline, "受け取りかけができない");
        std::thread::yield_now();
    }

    let commands = models.request_close();

    assert!(accepts_close(&commands), "{commands:?}");
    assert!(models.session().jobs().is_empty());
    assert_eq!(models.files("small-distilled"), Vec::<String>::new());
    stop.release();
}

#[test]
fn t7_download_cannot_be_pressed_while_the_app_waits_to_close() {
    let (mut fixture, stop) = stopped_write_scene_with("f225-t7-shutdown", |fixture| {
        fixture.click_label("設定");
        fixture.press("ボーカル分離のモデル…");
        fixture.wait_jobs();
    });
    let disabled = |fixture: &Fixture, role, name: &str| {
        fixture.part(role, name).accesskit_node().is_disabled()
    };
    assert!(!disabled(&fixture, Role::Button, "ダウンロード"));

    fixture.push_close();
    fixture.harness.run_steps(3);
    assert!(fixture.app().shutting_down_for_test());
    assert!(disabled(&fixture, Role::Button, "ダウンロード"));
    assert!(disabled(&fixture, Role::RadioButton, REAL_DISTILLED));
    fixture.part(Role::Button, "ダウンロード").click();
    fixture.harness.step();
    assert!(fixture.session().model_download().is_none());
    stop.release();
}

// ---- T8: 失敗の文 ----

#[test]
fn t8_each_failure_has_its_message() {
    let cases = [
        (
            Some(Reply::steps(
                14,
                vec![Step::Data(b"disti".to_vec()), Step::Break],
            )),
            "「蒸留版」をダウンロードできませんでした。 インターネットにつながっているか確かめてから、もう一度ダウンロードしてください。",
        ),
        (
            Some(Reply::Fail(TransportError::NotFound)),
            "「蒸留版」をダウンロードできませんでした。 ダウンロード元にファイルが見つかりません。 公開が終わったか、場所が変わった可能性があります。",
        ),
        (
            Some(Reply::Fail(TransportError::BadResponse)),
            "「蒸留版」をダウンロードできませんでした。 ダウンロード元から正しい応答がありませんでした。 時間をおいて、もう一度ダウンロードしてください。",
        ),
        (
            None,
            "「蒸留版」を保存できませんでした。 ディスクの空き容量を確かめてから、もう一度ダウンロードしてください。",
        ),
        (
            Some(Reply::ok(b"distilled CORE")),
            "ダウンロードした「蒸留版」が壊れています。 もう一度ダウンロードしてください。",
        ),
    ];
    for (reply, message) in cases {
        let fs = Arc::new(FaultyModelFs::default());
        fs.refuse_create.store(reply.is_none(), Ordering::SeqCst);
        let shared = Arc::clone(&fs);
        let mut models = Models::with(
            "f225-t8",
            &FakeSeparator::with_gpu(GIGABYTE_8),
            |config, _| {
                config.models_fs = shared;
            },
        );
        if let Some(reply) = reply {
            models.transport.reply("core.onnx", reply);
        }
        models.open_ready();
        models.download();
        assert_eq!(models.error_messages(), [message]);
        assert_eq!(models.downloaded_count(), 0, "{message}");
    }
}

// ---- T9・T10: 検証と削除 ----

/// 本家版を置いて開き、同じ大きさの違う中身にしてから、使う直前の検証の結果を知らせる。
fn break_full_model(label: &str, fs: Arc<FaultyModelFs>) -> (Models, ModelCheck) {
    let model = &SMALL_MODELS[1];
    let mut models = Models::with(
        label,
        &FakeSeparator::with_gpu(GIGABYTE_8),
        move |config, tmp| {
            config.models_fs = fs;
            place_small_model(&tmp.path().join("models").join(model.id), model);
        },
    );
    models.open_ready();
    assert_eq!(models.downloaded_count(), 1);
    std::fs::write(models.model_dir(model.id).join("full.onnx"), b"full MODEL").unwrap();
    let check = models
        .session()
        .separation_model_files()
        .check_before_use(model, &mut |_| Flow::Continue);
    models.session_mut().report_unusable_model(model, check);
    models.harness.run_steps(3);
    (models, check)
}

#[test]
fn t9_a_model_that_failed_the_check_is_removed_and_reported() {
    let (models, check) = break_full_model("f225-t9", Arc::default());
    assert_eq!(check, ModelCheck::Removed);
    assert_eq!(
        models.error_messages(),
        [
            "「本家版」が壊れていたため、削除しました。 「設定」→「ボーカル分離のモデル…」でダウンロードし直してください。"
        ]
    );
    assert_eq!(models.downloaded_count(), 0);
}

#[test]
fn t9_a_broken_model_that_cannot_be_removed_is_reported_as_such() {
    let fs = Arc::new(FaultyModelFs::default());
    fs.refuse_remove.store(true, Ordering::SeqCst);
    let (models, check) = break_full_model("f225-t9-kept", fs);
    assert_eq!(check, ModelCheck::RemoveFailed);
    assert_eq!(
        models.error_messages(),
        [
            "「本家版」を削除できませんでした。 ほかに開いている Utattemix があれば閉じて、もう一度削除してください。"
        ]
    );
}

#[test]
fn t10_removing_one_model_keeps_the_other_and_the_selection() {
    let mut models = Models::installed("f225-t10", SMALL_MODELS);
    models.open_ready();
    models.press_radio(FULL);
    assert_eq!(models.downloaded_count(), 2);

    models.press_remove(0);
    assert_eq!(models.downloaded_count(), 1);
    assert_eq!(models.files("small-distilled"), Vec::<String>::new());
    assert_eq!(models.files("small-full"), ["full.onnx"]);
    assert_eq!(models.radio(FULL), (true, true));
    assert!(models.error_messages().is_empty());
}

#[test]
fn t10_a_model_in_use_cannot_be_removed() {
    let mut models = Models::installed("f225-t10-use", &SMALL_MODELS[..1]);
    models.open_ready();
    let held = models.session_mut().hold_separation_model(&SMALL_MODELS[0]);
    models.harness.run_steps(3);
    assert!(!models.enabled("削除"));
    assert_eq!(models.tooltip_of(Role::Button, "削除"), [IN_USE]);

    drop(held);
    models.harness.run_steps(3);
    assert!(models.enabled("削除"));
}

#[test]
fn t10_a_model_that_cannot_be_removed_is_reported() {
    let fs = Arc::new(FaultyModelFs::default());
    fs.refuse_remove.store(true, Ordering::SeqCst);
    let shared = Arc::clone(&fs);
    let model = &SMALL_MODELS[0];
    let mut models = Models::with(
        "f225-t10-refused",
        &FakeSeparator::with_gpu(GIGABYTE_8),
        move |config, tmp| {
            config.models_fs = shared;
            place_small_model(&tmp.path().join("models").join(model.id), model);
        },
    );
    models.open_ready();
    models.press_remove(0);
    assert_eq!(
        models.error_messages(),
        [
            "「蒸留版」を削除できませんでした。 ほかに開いている Utattemix があれば閉じて、もう一度削除してください。"
        ]
    );
}

#[test]
fn opening_the_window_again_looks_at_the_files() {
    let mut models = Models::installed("f225-reopen", &SMALL_MODELS[..1]);
    models.open_ready();
    assert!(!models.enabled("ダウンロード"));
    models.close_window();
    std::fs::remove_dir_all(models.model_dir("small-distilled")).unwrap();

    models.open_ready();
    assert_eq!(models.downloaded_count(), 0);
    assert!(models.enabled("ダウンロード"));
}

// ---- T11: 分離を待つ形 ----

/// 分離を呼ばれたモデルを、呼ばれた順に。
fn separated_with(separator: &FakeSeparator) -> Vec<&'static str> {
    separator
        .separations()
        .iter()
        .map(|call| call.model)
        .collect()
}

#[test]
fn t11_the_waiting_window_closes_when_the_download_succeeds() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with_original("f225-t11-success", &separator, |_, _| {});
    models.separate_by_hand();
    models.wait_jobs();
    assert!(models.window_open());
    assert!(separated_with(&separator).is_empty());

    models.download();
    models.harness.run_steps(3);
    models.wait_jobs();
    assert!(!models.window_open());
    assert_eq!(separated_with(&separator), ["small-distilled"]);
}

#[test]
fn t11_the_waiting_window_closes_when_a_downloaded_model_is_selected() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with_original("f225-t11-select", &separator, |_, tmp| {
        let model = &SMALL_MODELS[1];
        place_small_model(&tmp.path().join("models").join(model.id), model);
    });
    models.separate_by_hand();
    models.wait_jobs();
    assert!(models.window_open());

    models.press_radio(FULL);
    models.wait_jobs();
    assert!(!models.window_open());
    assert_eq!(separated_with(&separator), ["small-full"]);
}

#[test]
fn t11_no_window_opens_while_a_downloaded_model_waits_for_the_probe() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    separator.hold();
    let mut models = Models::with_original("f225-t11-probe", &separator, |_, tmp| {
        let model = &SMALL_MODELS[0];
        place_small_model(&tmp.path().join("models").join(model.id), model);
    });
    models.separate_by_hand();
    assert!(!models.window_open());
    assert!(separated_with(&separator).is_empty());

    separator.release();
    models.wait_jobs();
    models.harness.run_steps(3);
    models.wait_jobs();
    assert!(!models.window_open());
    assert_eq!(separated_with(&separator), ["small-distilled"]);
}

#[test]
fn t11_the_waiting_window_stays_after_a_failure_and_a_cancel() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with_original("f225-t11-stays", &separator, |_, _| {});
    models
        .transport
        .reply("core.onnx", Reply::Fail(TransportError::Connection));
    models.separate_by_hand();
    models.wait_jobs();
    models.download();
    assert!(models.window_open(), "失敗");

    models.transport.reset();
    let stop = models.stop_at_the_second_file();
    models.press_cancel(true);
    models.wait_jobs();
    assert!(models.window_open(), "キャンセル");
    assert!(separated_with(&separator).is_empty());
    stop.release();
    models.download();
    models.harness.run_steps(3);
    models.wait_jobs();
    assert_eq!(separated_with(&separator), ["small-distilled"]);
}

#[test]
fn t11_closing_the_waiting_window_stops_the_wait() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with_original("f225-t11-closed", &separator, |_, _| {});
    // メニューから開いていたウィンドウは、待つ形に変わる
    models.open_ready();
    models.separate_by_hand();
    models.close_window();
    models.harness.run_steps(3);

    models.open_ready();
    models.download();
    models.harness.run_steps(3);
    models.wait_jobs();
    assert!(separated_with(&separator).is_empty());
}

#[test]
fn the_window_from_the_menu_neither_closes_itself_nor_separates() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with_original("f225-menu", &separator, |_, tmp| {
        let model = &SMALL_MODELS[0];
        place_small_model(&tmp.path().join("models").join(model.id), model);
    });
    models.open_ready();
    models.harness.run_steps(3);
    assert!(models.window_open());
    assert!(separated_with(&separator).is_empty());
}

// ---- T16 (f226): 分離に対応しない Windows ----

/// Windows 10 の版 (偽の OS の機能に返させる)。
fn windows_10(build: u32) -> Option<WindowsVersion> {
    Some(WindowsVersion {
        major: 10,
        minor: 0,
        build,
    })
}

/// `build` の Windows 10 で、`settings` を置いて起動した画面。 `installed` のモデルを置く。
fn on_windows(
    label: &str,
    build: u32,
    separator: &Arc<FakeSeparator>,
    settings: Option<String>,
    installed: &'static [SeparationModel],
) -> (Models, FakeOs) {
    let os = FakeOs::default();
    *os.version.lock().unwrap() = windows_10(build);
    let features = os.clone();
    let models = Models::with_app(
        label,
        separator,
        move |config, tmp| {
            if let Some(settings) = settings {
                std::fs::create_dir_all(&config.settings_dir).unwrap();
                std::fs::write(config.settings_dir.join("settings.json"), settings).unwrap();
            }
            for model in installed {
                place_small_model(&tmp.path().join("models").join(model.id), model);
            }
        },
        move |app| app.with_os_features(Box::new(features)),
    );
    (models, os)
}

#[test]
fn t16_unsupported_windows_only_tells_why_and_keeps_the_selection() {
    // (保存した選択、置くモデル)。 選んでいるモデルが、あるときとないとき
    let cases: [(&str, &'static [SeparationModel]); 4] = [
        ("distilled", SMALL_MODELS),
        ("full", SMALL_MODELS),
        ("distilled", &[]),
        ("full", &[]),
    ];
    for (selection, installed) in cases {
        let what = format!("{selection} {}", installed.len());
        let separator = FakeSeparator::with_gpu(GIGABYTE_8);
        let (mut models, _os) = on_windows(
            "f226-t16",
            19044,
            &separator,
            Some(saved(selection)),
            installed,
        );
        models.open_ready();
        assert!(models.window_open(), "{what}");
        assert_eq!(separator.probe_count(), 0, "{what}");

        let full = selection == "full";
        assert_eq!(models.radio(DISTILLED), (!full, false), "{what}");
        assert_eq!(models.radio(FULL), (full, false), "{what}");
        assert!(!models.enabled("ダウンロード"), "{what}");
        for (role, name) in [
            (Role::RadioButton, DISTILLED),
            (Role::RadioButton, FULL),
            (Role::Button, "ダウンロード"),
        ] {
            assert_eq!(
                models.tooltip_of(role, name),
                [UNSUPPORTED],
                "{what} {name}"
            );
        }

        models.press_radio(if full { DISTILLED } else { FULL });
        assert_eq!(models.radio(DISTILLED), (!full, false), "{what}");
        assert_eq!(models.radio(FULL), (full, false), "{what}");
        assert_eq!(models.saved_setting(), saved(selection), "{what}");
    }
}

#[test]
fn t16_a_downloaded_model_can_still_be_removed_on_unsupported_windows() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let (mut models, _os) = on_windows(
        "f226-t16-remove",
        19044,
        &separator,
        None,
        &SMALL_MODELS[..1],
    );
    models.open_ready();
    assert_eq!(models.downloaded_count(), 1);
    assert!(models.enabled("削除"));
    assert_eq!(models.tooltip_of(Role::Button, "削除"), [REMOVE_HINT]);

    models.press_remove(0);
    assert_eq!(models.downloaded_count(), 0);
    assert_eq!(models.files("small-distilled"), Vec::<String>::new());
    assert!(models.error_messages().is_empty());
}

#[test]
fn t16_windows_10_22h2_probes_and_downloads_as_before() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let (mut models, _os) = on_windows("f226-t16-supported", 19045, &separator, None, &[]);
    models.open_ready();
    assert_eq!(separator.probe_count(), 1);
    assert_eq!(models.radio(DISTILLED), (true, true));
    assert_eq!(models.radio(FULL), (false, true));
    assert_eq!(models.tooltip_of(Role::RadioButton, DISTILLED), [CPU_HINT]);
    models.download();
    assert_eq!(
        models.tooltip_of(Role::Button, "ダウンロード"),
        [ALREADY_DOWNLOADED]
    );
}

#[test]
fn t16_the_reason_stays_the_only_one_over_the_other_states() {
    // 版は画面を描くたびに読むので、開いた後に替えた版に従う。 調べている途中と、本家版に使える GPU がないとき
    for probing in [true, false] {
        let separator = if probing {
            let separator = FakeSeparator::with_gpu(GIGABYTE_8);
            separator.hold();
            separator
        } else {
            FakeSeparator::answering(Ok(None))
        };
        let (mut models, os) = on_windows("f226-t16-over", 19045, &separator, None, &[]);
        models.open_window();
        if !probing {
            models.wait_jobs();
        }
        let stop = models.stop_at_the_second_file();

        *os.version.lock().unwrap() = windows_10(19044);
        models.harness.run_steps(3);
        for name in [DISTILLED, FULL] {
            assert!(!models.radio(name).1, "{probing} {name}");
            assert_eq!(
                models.tooltip_of(Role::RadioButton, name),
                [UNSUPPORTED],
                "{probing} {name}"
            );
        }
        // 始まっているダウンロードは、進み具合を出して続ける
        assert!(models.has_label("ダウンロードしています… 42%"), "{probing}");

        separator.release();
        stop.release();
        models.wait_jobs();
        assert_eq!(
            models.tooltip_of(Role::Button, "ダウンロード"),
            [UNSUPPORTED],
            "{probing}"
        );
    }
}

// ---- T12: モデルを足す、下限を変える ----

#[test]
fn t12_a_third_model_works_like_the_others() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with("f225-t12", &separator, |config, _| {
        config.separation_models = THREE_MODELS;
    });
    models.open_ready();
    let texts = models.texts();
    for text in [
        "作者: test3",
        "ライセンス: BSD-3-Clause",
        "ダウンロード元: huggingface.co/test/small-third",
    ] {
        assert!(texts.iter().any(|shown| shown == text), "{text}: {texts:?}");
    }
    assert_eq!(
        models.tooltip_of(Role::RadioButton, "第三版（3 MB）"),
        ["専用メモリが 6.5 GB 以上の GPU が要ります"]
    );
    models.press_radio("第三版（3 MB）");
    assert!(
        models
            .saved_setting()
            .contains(r#""separation_model":"third""#)
    );
    models.download();
    assert_eq!(models.requested(), ["full.onnx"]);
    assert_eq!(models.files("small-third"), ["full.onnx"]);
    assert_eq!(models.downloaded_count(), 1);
    let model = &THREE_MODELS[2];
    assert_eq!(
        models
            .session()
            .separation_model_files()
            .check_before_use(model, &mut |_| Flow::Continue),
        ModelCheck::Valid
    );
    models.press_remove(0);
    assert_eq!(models.files("small-third"), Vec::<String>::new());
    assert_eq!(models.downloaded_count(), 0);
}

#[test]
fn t12_the_hint_follows_the_limit_of_the_list() {
    let separator = FakeSeparator::with_gpu(GIGABYTE_8);
    let mut models = Models::with("f225-t12-limit", &separator, |config, _| {
        config.separation_models = EIGHT_GIGABYTE_MODELS;
    });
    models.open_ready();
    assert_eq!(
        models.tooltip_of(Role::RadioButton, FULL),
        ["専用メモリが 8 GB 以上の GPU が要ります"]
    );
}

// ---- ダウンロードの終わりの知らせ ----

#[test]
fn a_failed_model_download_is_shown_in_the_error_window() {
    let mut fixture = Fixture::new("f225-download-error");
    let ctx = fixture.harness.ctx.clone();
    for result in [
        ModelDownloadResult::Completed,
        ModelDownloadResult::Cancelled,
        ModelDownloadResult::Failed(ModelDownloadFailure::Corrupted),
    ] {
        fixture.harness.state_mut().handle_event_for_test(
            &ctx,
            SessionEvent::ModelDownloadFinished {
                model: &SEPARATION_MODELS[1],
                result,
            },
        );
    }
    assert_eq!(
        fixture.error_messages(),
        ["ダウンロードした「本家版」が壊れています。 もう一度ダウンロードしてください。"]
    );
}
