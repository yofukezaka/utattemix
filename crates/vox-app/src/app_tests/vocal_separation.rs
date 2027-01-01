//! 分離を始める流れ (オリジナル音源の読み込み、「解析」>「ボーカルを分離し直す」、ガイドの ②-1) と、分離した音源の
//! 参照切れの説明の画面のテスト (f226)。
//! 分離、通信、GPU の調べ、Windows の版は偽物。 同期は止める口と `poll` (描画) で取り、時間では待たない。
//!
//! モデルは `SMALL_MODELS`。 指定しなければ、蒸留版をダウンロード済みにして、自動の開始を有効にする。

use std::ops::{Deref, DerefMut};

use egui::accesskit::Role;
use egui::{Key, LayerId, Order};
use vox_core::test_doubles::autosave_fs::{Op as AOp, ScriptAutosaveFs};
use vox_core::test_doubles::clock::FakeClock;
use vox_core::test_doubles::model_transport::{FakeTransport, Reply};
use vox_core::test_doubles::separation::{
    FakeSeparator, SMALL_MODELS, SeparateStep, place_small_model,
};
use vox_core::test_doubles::stop::StopPoint;
use vox_core::{
    AutosaveFs, AutosaveSession, Clock, Command, F0Estimator, JobKind, RealAutosaveFs,
    SeparationError, SeparationFailure, SeparationModel, SessionEvent, SourceHash, TrackId,
    TransportError, ViewSettings,
};

use super::audio::{numbered_signal_wav, read_left, speakers};
use super::guide::must_part;
use super::project::{CONFIRM, accepts_close, poll_until};
use super::*;
use crate::app::AnalysisAction;
use crate::startup;

const WINDOW: &str = "ボーカル分離のモデル";
const ITEM: &str = "ボーカルを分離し直す";
const NO_ORIGINAL: &str = "オリジナル音源を読み込むと使えます";
const SEPARATING: &str = "ボーカルの分離が終わると使えます";
pub(super) const MISSING: &str = "音源が見つからないか、読み込めません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください";
const UNSUPPORTED: &str = "Windows 11 か Windows 10（22H2）で使えます";
/// `SMALL_MODELS` の本家版のラジオボタンの名前。
const FULL_RADIO: &str = "本家版（2 MB）";
const DISTILLED_ID: &str = "small-distilled";
const FULL_ID: &str = "small-full";
const GPU_BYTES: u64 = 8_000_000_000;
/// アプリの自動保存のセッションのプロセス ID と、残ったセッションを作る側の ID。
const PID: u32 = 4242;
const OTHER_PID: u32 = 7;

/// 秒をナノ秒にする。
fn s(seconds: u64) -> u64 {
    seconds * 1_000_000_000
}

/// 保存した選択が `model` の `settings.json`。
fn saved_settings(model: &str) -> String {
    format!(
        r#"{{"output_device":null,"sample_rate":48000,"buffer_size":512,"cache_limit_gb":10,"separation_model":"{model}"}}"#
    )
}

/// 中身が `name` ごとに違う WAV。
fn song_wav(name: &str) -> Vec<u8> {
    let seed = name.bytes().map(i16::from).sum::<i16>();
    wav_pcm16(1, 44100, &[seed, 2, 3, 4])
}

// ---- 別のセッションで作る準備 ----

fn helper_session(tmp: &TempDir) -> Session {
    Session::new(SessionConfig {
        cache_dir: tmp.path().join("helper-cache"),
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir: tmp.path().join("helper-settings"),
        models_dir: tmp.path().join("helper-models"),
        model_transport: FakeTransport::new(),
        auto_analyze: false,
        ..SessionConfig::default()
    })
}

fn load_original_into(session: &mut Session, source: &Path) {
    session.start_load(TrackRole::OriginalMix, source.to_path_buf());
    poll_until(session, |session| !session.has_running_jobs());
}

/// オリジナル音源 `source` だけを持つプロジェクトを `name` に保存する (分離はしていない)。
fn make_original_project(tmp: &TempDir, name: &str, source: &Path) -> PathBuf {
    let mut session = helper_session(tmp);
    load_original_into(&mut session, source);
    assert!(session.save_project(
        tmp.path().join(name),
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false
    ));
    poll_until(&mut session, |session| !session.is_saving());
    session.cancel_all_and_wait();
    tmp.path().join(format!("{name}.voxproj"))
}

/// オリジナル音源 `source` を読み込んだセッションを自動保存して、閉じずに残す (異常終了を模す)。
fn leave_original_session(tmp: &TempDir, source: &Path) {
    let mut session = helper_session(tmp);
    let clock = FakeClock::new(1_000_000_000);
    session.attach_autosave(AutosaveSession::start(
        tmp.path().join("autosave"),
        Arc::clone(&clock) as Arc<dyn Clock>,
        Arc::new(RealAutosaveFs),
        OTHER_PID,
    ));
    load_original_into(&mut session, source);
    clock.set_both(s(60), 1_000_000_000_000);
    session.autosave_tick();
    poll_until(&mut session, |session| !session.autosave_in_flight());
    assert_eq!(session.autosave_count(), 1, "残ったセッションを作れる");
}

// ---- 画面の準備 ----

type Before = Box<dyn FnOnce(&TempDir)>;

pub(super) struct Setup {
    installed: &'static [SeparationModel],
    selected: Option<&'static str>,
    auto: bool,
    build: u32,
    separator: Arc<FakeSeparator>,
    autosave_fs: Arc<dyn AutosaveFs>,
    output: Option<FakeOutput>,
    /// 差し込む F0 推定器 (`None` は `Pyin`)。
    estimator: Option<Arc<dyn F0Estimator + Send + Sync>>,
    /// セッションを作る前の準備。
    before: Option<Before>,
}

impl Setup {
    pub(super) fn new() -> Setup {
        Setup {
            installed: &SMALL_MODELS[..1],
            selected: None,
            auto: true,
            build: 26100,
            separator: FakeSeparator::with_gpu(GPU_BYTES),
            autosave_fs: Arc::new(RealAutosaveFs),
            output: None,
            estimator: None,
            before: None,
        }
    }

    fn installed(mut self, installed: &'static [SeparationModel]) -> Setup {
        self.installed = installed;
        self
    }

    /// モデルを 1 つもダウンロードしていない。
    pub(super) fn no_model(self) -> Setup {
        self.installed(&[])
    }

    fn selected(mut self, model: &'static str) -> Setup {
        self.selected = Some(model);
        self
    }

    pub(super) fn manual_only(mut self) -> Setup {
        self.auto = false;
        self
    }

    /// 解析に使う F0 推定器を差し込む。
    pub(super) fn estimator(mut self, estimator: Arc<dyn F0Estimator + Send + Sync>) -> Setup {
        self.estimator = Some(estimator);
        self
    }

    /// 偽物の分離のボーカルの出力を `samples` にする。
    pub(super) fn vocals(self, samples: Vec<f32>) -> Setup {
        self.separator.set_vocals(samples);
        self
    }

    /// 自動保存のファイル操作を差し替える。
    pub(super) fn autosave(mut self, fs: Arc<dyn AutosaveFs>) -> Setup {
        self.autosave_fs = fs;
        self
    }

    pub(super) fn windows_10(mut self, build: u32) -> Setup {
        self.build = build;
        self
    }

    fn before(mut self, before: impl FnOnce(&TempDir) + 'static) -> Setup {
        self.before = Some(Box::new(before));
        self
    }

    pub(super) fn launch(self, label: &str) -> Scene {
        let transport = FakeTransport::new();
        let clock = FakeClock::new(0);
        let os = FakeOs::default();
        *os.version.lock().unwrap() = Some(WindowsVersion {
            major: 10,
            minor: 0,
            build: self.build,
        });
        let separator = Arc::clone(&self.separator);
        let shared_transport = Arc::clone(&transport);
        let shared_clock = Arc::clone(&clock);
        let features = os.clone();
        let fixture = Fixture::with_parts(
            label,
            move |config, tmp| {
                config.separation_models = SMALL_MODELS;
                config.model_transport = shared_transport;
                config.vocal_separator = self.separator;
                config.auto_analyze = self.auto;
                config.analysis_estimator = self.estimator;
                if let Some(output) = self.output {
                    config.output = Arc::new(output);
                }
                if let Some(model) = self.selected {
                    std::fs::create_dir_all(&config.settings_dir).unwrap();
                    std::fs::write(
                        config.settings_dir.join("settings.json"),
                        saved_settings(model),
                    )
                    .unwrap();
                }
                for model in self.installed {
                    place_small_model(&tmp.path().join("models").join(model.id), model);
                }
                if let Some(before) = self.before {
                    before(tmp);
                }
            },
            move |session, tmp| {
                startup::start_autosave(
                    session,
                    tmp.path().join("autosave"),
                    shared_clock as Arc<dyn Clock>,
                    self.autosave_fs,
                    PID,
                );
            },
            move |app| app.with_os_features(Box::new(features)),
        );
        Scene {
            fixture,
            separator,
            transport,
            clock,
            os,
        }
    }
}

pub(super) struct Scene {
    fixture: Fixture,
    separator: Arc<FakeSeparator>,
    transport: Arc<FakeTransport>,
    clock: Arc<FakeClock>,
    os: FakeOs,
}

impl Deref for Scene {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        &self.fixture
    }
}

impl DerefMut for Scene {
    fn deref_mut(&mut self) -> &mut Fixture {
        &mut self.fixture
    }
}

impl Scene {
    fn file(&self, name: &str) -> PathBuf {
        self.tmp.write(&format!("{name}.wav"), &song_wav(name))
    }

    /// `name` を `item` の役割で読み込み、始まった分離も含めてジョブが終わるのを待つ。
    pub(super) fn load_as(&mut self, item: &str, name: &str) {
        let path = self.file(name);
        self.start_load(item, &path);
        self.wait_jobs_and_reopen();
    }

    pub(super) fn load_original(&mut self, name: &str) {
        self.load_as("オリジナル音源", name);
    }

    /// ジョブの終わりを待たずに、`name` のトラックが加わるまで描く (分離や GPU の調べを止めているとき)。
    fn load_without_waiting(&mut self, item: &str, name: &str) {
        let path = self.file(name);
        let count = self.track_count();
        self.start_load(item, &path);
        self.step_until("読み込みが終わらない", move |f| {
            f.track_count() > count
        });
    }

    /// 次の分離を割合 `fraction` で止めて、`start` で分離を始め、止まるまで待つ。 分離は GPU の調べの結果を
    /// 描画で受け取ってから始まることがあるので、呼ばれるまでは描きながら待つ。
    pub(super) fn start_held(
        &mut self,
        fraction: f64,
        start: impl FnOnce(&mut Scene),
    ) -> Arc<StopHandle> {
        let stop = self.guard(Arc::new(self.separator.hold_separation_at(fraction)));
        let count = self.calls().len();
        start(self);
        self.wait_for_calls(count + 1);
        stop.wait_arrived();
        self.harness.run();
        stop
    }

    /// 次の分離を止めて、オリジナル音源 `name` を読み込み、分離が止まるまで待つ。
    pub(super) fn load_original_held(&mut self, name: &str) -> Arc<StopHandle> {
        self.start_held(0.5, |scene| {
            scene.load_without_waiting("オリジナル音源", name)
        })
    }

    fn wait_for_calls(&mut self, count: usize) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.calls().len() < count {
            self.harness.step();
            assert!(Instant::now() < deadline, "分離が呼ばれない");
            std::thread::yield_now();
        }
    }

    /// 分離を呼ばれた (モデル、分離元) を、呼ばれた順に。
    fn calls(&self) -> Vec<(&'static str, SourceHash)> {
        self.separator
            .separations()
            .iter()
            .map(|call| (call.model, call.origin))
            .collect()
    }

    /// トラック `name` の音源。
    #[track_caller]
    fn source_of(&self, name: &str) -> SourceHash {
        let document = self.session().document();
        let found = document.tracks().iter().find(|track| track.name == name);
        assert!(found.is_some(), "トラック「{name}」がある");
        found.map(|track| track.source).unwrap()
    }

    /// (名前、役割、ミュート) を、ドキュメントの順に。
    pub(super) fn rows(&self) -> Vec<(String, TrackRole, bool)> {
        self.session()
            .document()
            .tracks()
            .iter()
            .map(|track| (track.name.clone(), track.role, track.mute))
            .collect()
    }

    fn window_open(&self) -> bool {
        self.harness
            .query_all_by_role_and_label(Role::Window, WINDOW)
            .count()
            == 1
    }

    fn close_window(&mut self) {
        self.click_button("Close window");
        self.harness.run_steps(3);
    }

    fn open_window_from_menu(&mut self) {
        self.click_label("設定");
        self.press("ボーカル分離のモデル…");
    }

    fn press_radio(&mut self, name: &str) {
        self.part(Role::RadioButton, name).click();
        self.harness.run_steps(3);
    }

    /// `ダウンロード` を押して、終わって始まった分離も終わるまで待つ。
    fn download(&mut self) {
        self.press("ダウンロード");
        self.wait_jobs();
    }

    /// 2 つ目のファイルの応答の前で止めて、蒸留版のダウンロードを始める。
    fn download_stopped(&mut self) -> Arc<StopHandle> {
        let (point, handle) = StopPoint::new();
        self.transport.hold_response("core.onnx.data", point);
        let handle = self.guard(Arc::new(handle));
        self.press("ダウンロード");
        handle.wait_arrived();
        self.harness.run_steps(3);
        handle
    }

    /// 「解析」>「ボーカルを分離し直す」を選ぶ。
    pub(super) fn press_separate(&mut self) {
        self.choose_menu_item("解析", ITEM);
        self.harness.run_steps(3);
    }

    /// 「解析」>「ボーカルを分離し直す」の (有効か, ホバーの行)。
    fn item(&mut self) -> (bool, Vec<String>) {
        self.menu_shown("解析", ITEM)
    }

    pub(super) fn undo(&mut self) {
        self.harness.key_press_modifiers(CTRL, Key::Z);
        self.harness.run_steps(3);
    }

    fn redo(&mut self) {
        self.harness.key_press_modifiers(CTRL, Key::Y);
        self.harness.run_steps(3);
    }

    /// 最小化中と同じく、描画せずに `logic_pass` だけを 1 回呼ぶ。
    fn hidden_pass(&mut self) {
        let ctx = self.harness.ctx.clone();
        let app = self.harness.state_mut();
        let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| app.logic_pass(ctx, None));
    }

    pub(super) fn waits(&self, index: usize) -> bool {
        self.app().waits_for_model_for_test(index)
    }

    /// 「新規プロジェクト」(残った変更は捨てる)。
    pub(super) fn new_project(&mut self) {
        self.file_item("新規プロジェクト");
        self.harness.run_steps(3);
        if self.has_label(CONFIRM) {
            self.click_button("保存しない");
        }
        self.wait_jobs_and_reopen();
    }

    pub(super) fn open_project_folder(&mut self, folder: PathBuf) {
        self.dialog.push_folder(Some(folder));
        self.file_item("開く…");
        self.wait_jobs_and_reopen();
    }
}

pub(super) fn row(name: &str, role: TrackRole) -> (String, TrackRole, bool) {
    (name.to_string(), role, true)
}

/// 分離し終えた `name` の 3 本。
fn separated(name: &str) -> Vec<(String, TrackRole, bool)> {
    vec![
        row(name, TrackRole::OriginalMix),
        row(&format!("{name}（ボーカル）"), TrackRole::OriginalVocal),
        row(&format!("{name}（カラオケ）"), TrackRole::OriginalKaraoke),
    ]
}

// ---- T1: 選択は変わらない ----

#[test]
fn t1_nothing_stays_selected_when_the_separation_ends() {
    let mut scene = Setup::new().launch("f226-t1-none");
    let stop = scene.load_original_held("song");
    assert_eq!(scene.app().selected_track(), None, "前提: 何も選んでいない");

    stop.release();
    scene.wait_jobs();

    assert_eq!(scene.rows(), separated("song"));
    assert_eq!(scene.app().selected_track(), None);
}

#[test]
fn t1_the_selected_track_stays_when_the_separation_ends() {
    let mut scene = Setup::new().launch("f226-t1-selected");
    scene.load_as("カラオケ音源", "karaoke");
    let stop = scene.load_original_held("song");
    scene.click_row(0);
    assert_eq!(
        scene.app().selected_track(),
        Some(TrackId(1)),
        "前提: カラオケ音源を選んでいる"
    );

    stop.release();
    scene.wait_jobs();

    assert_eq!(scene.track_count(), 4);
    assert_eq!(scene.app().selected_track(), Some(TrackId(1)));
}

// ---- T2: 読み込みだけで始まる ----

#[test]
fn t2_loading_the_original_with_a_downloaded_model_makes_two_tracks() {
    let mut scene = Setup::new().launch("f226-t2");
    scene.load_original("song");

    assert_eq!(scene.rows(), separated("song"));
    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("song"))]);
    assert!(!scene.window_open(), "ウィンドウは出ない");
    assert!(scene.error_messages().is_empty());
}

#[test]
fn t2_undo_and_redo_do_not_separate_again() {
    let mut scene = Setup::new().launch("f226-t2-undo");
    scene.load_original("song");
    assert_eq!(scene.calls().len(), 1);

    // 読み込み、分離、お手本の解析の 3 つ
    scene.undo();
    scene.undo();
    scene.undo();
    assert_eq!(scene.track_count(), 0);
    scene.redo();
    scene.wait_jobs();
    assert_eq!(scene.track_count(), 1);
    scene.redo();
    scene.wait_jobs();
    scene.redo();
    scene.wait_jobs();

    assert_eq!(scene.rows(), separated("song"));
    assert!(!scene.session().can_redo());
    assert_eq!(scene.calls().len(), 1);
}

#[test]
fn t2_opening_and_relinking_do_not_separate() {
    let mut scene = Setup::new()
        .before(|tmp| {
            let source = tmp.write("song.wav", &song_wav("song"));
            make_original_project(tmp, "intact", &source);
        })
        .launch("f226-t2-open");
    let intact = scene.tmp.path().join("intact.voxproj");
    scene.open_project_folder(intact.clone());
    assert_eq!(scene.track_count(), 1);
    assert_eq!(scene.calls(), []);
    assert!(!scene.window_open());

    scene.new_project();
    let moved = scene.tmp.path().join("moved.wav");
    std::fs::rename(scene.tmp.path().join("song.wav"), &moved).unwrap();
    scene.open_project_folder(intact);
    let source = scene.source_of("song");
    assert!(
        scene.session().missing_source(&source).is_some(),
        "参照切れ"
    );
    scene.show_detail();
    scene.click_row(0);
    scene.dialog.push(Some(moved));
    scene.click_button("再リンク");
    scene.wait_jobs_and_reopen();

    assert!(scene.session().missing_source(&source).is_none(), "直った");
    assert_eq!(scene.calls(), []);
    assert!(!scene.window_open());
}

#[test]
fn t2_recovery_does_not_separate() {
    let mut scene = Setup::new()
        .before(|tmp| {
            let source = tmp.write("song.wav", &song_wav("song"));
            leave_original_session(tmp, &source);
        })
        .launch("f226-t2-recover");

    scene.click_button("復旧する");
    scene.wait_jobs_and_reopen();

    assert_eq!(scene.rows(), [row("song", TrackRole::OriginalMix)]);
    assert_eq!(scene.calls(), []);
    assert!(!scene.window_open());
}

#[test]
fn t2_loading_the_other_roles_does_not_separate() {
    let mut scene = Setup::new().launch("f226-t2-roles");
    for (item, name) in [
        ("カラオケ音源", "karaoke"),
        ("オリジナルボーカル", "prepared"),
        ("歌ってみたボーカル", "cover"),
    ] {
        scene.load_as(item, name);
    }
    assert_eq!(scene.track_count(), 3);
    assert_eq!(scene.calls(), []);
    assert_eq!(scene.separator.probe_count(), 0);
    assert!(!scene.window_open());
}

#[test]
fn nothing_starts_or_is_probed_when_the_automatic_start_is_off() {
    for installed in [&SMALL_MODELS[..1], &[]] {
        let mut scene = Setup::new()
            .installed(installed)
            .manual_only()
            .launch("f226-auto-off");
        scene.load_original("song");
        assert_eq!(scene.track_count(), 1);
        assert_eq!(scene.calls(), []);
        assert_eq!(scene.separator.probe_count(), 0);
        assert!(!scene.window_open(), "{}", installed.len());
    }
}

// ---- T3: モデルがないとき ----

#[test]
fn t3_a_download_starts_the_separation() {
    let mut scene = Setup::new().no_model().launch("f226-t3-download");
    scene.load_original("song");
    assert!(scene.window_open(), "モデルがなければウィンドウが開く");
    assert_eq!(scene.calls(), []);
    assert!(scene.waits(0));

    scene.download();

    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("song"))]);
    assert!(!scene.window_open(), "始めたら閉じる");
    assert_eq!(scene.rows(), separated("song"));
}

#[test]
fn t3_selecting_a_downloaded_model_starts_the_separation() {
    let mut scene = Setup::new()
        .installed(&SMALL_MODELS[1..])
        .launch("f226-t3-select");
    scene.load_original("song");
    assert!(scene.window_open());

    scene.press_radio(FULL_RADIO);
    scene.wait_jobs();

    assert_eq!(scene.calls(), [(FULL_ID, scene.source_of("song"))]);
    assert!(!scene.window_open());
}

#[test]
fn t3_after_a_failure_or_a_cancel_the_open_window_keeps_waiting() {
    let mut scene = Setup::new().no_model().launch("f226-t3-again");
    scene
        .transport
        .reply("core.onnx", Reply::Fail(TransportError::Connection));
    scene.load_original("song");
    scene.download();
    assert!(scene.window_open(), "失敗の後");
    assert!(scene.waits(0));

    scene.transport.reset();
    let stop = scene.download_stopped();
    scene
        .harness
        .query_all_by_role_and_label(Role::Button, "キャンセル")
        .find(in_window)
        .expect("ウィンドウのキャンセル")
        .click();
    scene.harness.run_steps(3);
    scene.wait_jobs();
    assert!(scene.window_open(), "キャンセルの後");
    assert!(scene.waits(0));
    assert_eq!(scene.calls(), []);

    stop.release();
    scene.download();
    assert_eq!(scene.calls().len(), 1);
}

#[test]
fn t3_closing_the_window_stops_waiting() {
    let mut scene = Setup::new().no_model().launch("f226-t3-closed");
    scene.load_original("song");
    scene.close_window();
    assert!(!scene.waits(0));

    scene.open_window_from_menu();
    scene.download();

    assert_eq!(scene.calls(), []);
    assert_eq!(scene.rows(), [row("song", TrackRole::OriginalMix)]);
}

#[test]
fn t3_closing_the_window_during_the_download_still_starts_it() {
    let mut scene = Setup::new().no_model().launch("f226-t3-closed-download");
    scene.load_original("song");
    let stop = scene.download_stopped();
    scene.close_window();
    assert!(scene.waits(0));

    stop.release();
    scene.wait_jobs();

    assert_eq!(scene.calls().len(), 1);
    assert!(!scene.window_open());
}

#[test]
fn t3_deleting_or_undoing_the_target_stops_waiting() {
    for delete in [true, false] {
        let mut scene = Setup::new().no_model().launch("f226-t3-removed");
        scene.load_original("song");
        if delete {
            scene.click_row(0);
            scene.track_menu("トラックを削除");
        } else {
            scene.undo();
        }
        assert_eq!(scene.track_count(), 0, "{delete}");
        assert!(scene.window_open(), "{delete}: ウィンドウは閉じない");

        scene.download();

        assert_eq!(scene.calls(), [], "{delete}");
        assert!(scene.window_open(), "{delete}");
    }
}

#[test]
fn t3_a_new_or_opened_project_stops_waiting() {
    for open in [false, true] {
        let mut scene = Setup::new().no_model().launch("f226-t3-replaced");
        scene.load_original("song");
        let saved = scene.save_as("p");
        if open {
            // 同じ識別子のトラックと同じ音源を持つプロジェクトを開く
            scene.open_project_folder(saved);
            assert_eq!(scene.track_count(), 1);
        } else {
            scene.new_project();
            assert_eq!(scene.track_count(), 0);
        }
        assert!(scene.window_open(), "{open}");

        scene.download();

        assert_eq!(scene.calls(), [], "{open}");
    }
}

#[test]
fn t3_a_stale_wait_does_not_block_the_next_load() {
    let mut scene = Setup::new().no_model().launch("f226-t3-stale");
    scene.load_original("song");
    assert!(scene.waits(0));
    let first = scene.track_id(0);
    // 削除と読み込みの完了が、同じ `poll` の前に重なるようにする。 ドラッグの間は読み込みの追加が保留されるので、
    // 描画せずに読み込みを終わらせ、確定して 2 曲目を加え、次の `poll` の前に 1 曲目を削除する
    assert!(scene.session_mut().begin_transaction());
    let path = scene.file("second");
    scene.session_mut().start_load(TrackRole::OriginalMix, path);
    let deadline = Instant::now() + WAIT_LIMIT;
    while scene.session().has_running_jobs() {
        scene.hidden_pass();
        assert!(Instant::now() < deadline, "読み込みが終わらない");
        std::thread::yield_now();
    }
    scene.session_mut().commit_transaction();
    scene
        .session_mut()
        .apply(Command::RemoveTrack { track: first });
    scene.harness.run_steps(3);
    assert_eq!(scene.rows(), [row("second", TrackRole::OriginalMix)]);

    scene.download();

    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("second"))]);
}

#[test]
fn a_load_before_the_probe_ends_waits_without_a_window() {
    let separator = FakeSeparator::with_gpu(GPU_BYTES);
    separator.hold();
    let mut setup = Setup::new().installed(&SMALL_MODELS[1..]).selected("full");
    setup.separator = Arc::clone(&separator);
    let mut scene = setup.launch("f226-probing");
    scene.load_without_waiting("オリジナル音源", "song");
    scene.harness.run();
    assert!(!scene.window_open(), "使うモデルが分からない間は開かない");
    scene.load_without_waiting("オリジナル音源", "second");
    scene.harness.run();
    assert_eq!(scene.calls(), []);
    assert!(scene.waits(0));
    assert!(!scene.waits(1), "2 曲目は待たない");

    separator.release();
    scene.wait_jobs();

    assert_eq!(scene.calls(), [(FULL_ID, scene.source_of("song"))]);
    assert!(!scene.window_open());
}

#[test]
fn a_missing_cpu_model_opens_the_window_before_the_probe_ends() {
    let separator = FakeSeparator::with_gpu(GPU_BYTES);
    separator.hold();
    let mut setup = Setup::new().no_model();
    setup.separator = Arc::clone(&separator);
    let mut scene = setup.launch("f226-probing-cpu");
    scene.load_without_waiting("オリジナル音源", "song");
    scene.harness.run_steps(3);
    assert!(scene.window_open());

    separator.release();
    scene.wait_jobs();
    assert_eq!(scene.calls(), []);
}

#[test]
fn a_downloaded_cpu_model_opens_no_window_while_probing() {
    let separator = FakeSeparator::with_gpu(GPU_BYTES);
    separator.hold();
    let mut setup = Setup::new();
    setup.separator = Arc::clone(&separator);
    let mut scene = setup.launch("f226-probing-downloaded");
    scene.load_without_waiting("オリジナル音源", "song");
    scene.harness.run_steps(3);
    assert!(!scene.window_open());

    separator.release();
    scene.wait_jobs();
    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("song"))]);
    assert!(!scene.window_open());
}

#[test]
fn a_download_that_ends_before_the_probe_still_starts_the_separation() {
    for close in [true, false] {
        let separator = FakeSeparator::with_gpu(GPU_BYTES);
        separator.hold();
        let mut setup = Setup::new().no_model();
        setup.separator = Arc::clone(&separator);
        let mut scene = setup.launch("f226-download-before-probe");
        scene.load_without_waiting("オリジナル音源", "song");
        scene.harness.run_steps(3);
        let stop = scene.download_stopped();
        if close {
            scene.close_window();
        }
        stop.release();
        scene.step_until("ダウンロードが終わらない", |f| {
            f.session().model_download().is_none()
        });
        scene.harness.run_steps(3);
        assert!(scene.waits(0), "{close}: 調べの終わりを待つ");
        assert_eq!(scene.calls(), [], "{close}");

        separator.release();
        scene.wait_jobs();

        let expected = [(DISTILLED_ID, scene.source_of("song"))];
        assert_eq!(scene.calls(), expected, "{close}");
        assert!(!scene.window_open(), "{close}");
    }
}

#[test]
fn closing_the_window_while_probing_without_a_download_stops_waiting() {
    let separator = FakeSeparator::with_gpu(GPU_BYTES);
    separator.hold();
    let mut setup = Setup::new().no_model();
    setup.separator = Arc::clone(&separator);
    let mut scene = setup.launch("f226-probing-closed");
    scene.load_without_waiting("オリジナル音源", "song");
    scene.harness.run_steps(3);
    assert!(scene.waits(0));

    scene.close_window();
    assert!(!scene.waits(0));
    separator.release();
    scene.wait_jobs();

    assert_eq!(scene.calls(), []);
}

#[test]
fn a_minimized_window_still_starts_the_separation() {
    let mut scene = Setup::new().no_model().launch("f226-minimized");
    scene.load_original("song");
    let stop = scene.download_stopped();

    stop.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while scene.calls().is_empty() {
        scene.hidden_pass();
        assert!(Instant::now() < deadline, "描画しないと分離が始まらない");
        std::thread::yield_now();
    }

    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("song"))]);
}

#[test]
fn the_window_opened_from_the_menu_stays_open_when_the_separation_starts() {
    let mut scene = Setup::new().launch("f226-menu-window");
    scene.open_window_from_menu();
    scene.wait_jobs();

    scene.load_original("song");

    assert_eq!(scene.calls().len(), 1);
    assert!(scene.window_open(), "分離を待つ形で開いたものではない");
}

// ---- T4: 別に用意したオリジナルボーカル ----

#[test]
fn t4_a_prepared_original_vocal_stops_the_automatic_start() {
    for installed in [&SMALL_MODELS[..1], &[]] {
        let mut scene = Setup::new().installed(installed).launch("f226-t4-prepared");
        scene.load_as("オリジナルボーカル", "prepared");
        scene.load_original("song");

        assert_eq!(scene.calls(), [], "{}", installed.len());
        assert!(!scene.window_open(), "{}", installed.len());
        assert_eq!(scene.separator.probe_count(), 0, "{}", installed.len());
        assert_eq!(scene.track_count(), 2);
    }
}

#[test]
fn t4_only_separated_vocals_let_the_second_song_start() {
    let mut scene = Setup::new().launch("f226-t4-second");
    scene.load_original("song");
    scene.load_original("second");

    assert_eq!(
        scene.calls(),
        [
            (DISTILLED_ID, scene.source_of("song")),
            (DISTILLED_ID, scene.source_of("second")),
        ]
    );
    let mut expected = separated("song");
    expected.extend(separated("second"));
    assert_eq!(scene.rows(), expected);
}

#[test]
fn t4_a_prepared_vocal_loaded_while_waiting_stops_it() {
    let mut scene = Setup::new().no_model().launch("f226-t4-waiting");
    scene.load_original("song");
    scene.load_as("オリジナルボーカル", "prepared");
    assert!(scene.window_open(), "まだ待っている");

    scene.download();

    assert_eq!(scene.calls(), []);
    assert!(!scene.window_open(), "閉じる");
}

#[test]
fn t4_a_wait_started_by_hand_ignores_the_prepared_vocal() {
    let mut scene = Setup::new().no_model().launch("f226-t4-hand");
    scene.load_original("song");
    scene.load_as("オリジナルボーカル", "prepared");
    let prepared = scene.source_of("prepared");
    scene.press_separate();

    scene.download();

    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("song"))]);
    let names: Vec<String> = scene.rows().into_iter().map(|row| row.0).collect();
    assert_eq!(
        names,
        ["song", "prepared", "song（ボーカル）", "song（カラオケ）"]
    );
    assert_eq!(scene.source_of("prepared"), prepared);
}

// ---- T5・T6: 分離の途中 ----

#[test]
fn t5_editing_playback_saving_and_export_work_during_the_separation() {
    let mut scene = Setup::new().launch("f226-t5");
    scene.load_as("カラオケ音源", "karaoke");
    let stop = scene.load_original_held("song");
    assert!(scene.has_label("ボーカルを分離しています: song 48%"));

    scene.harness.get_by_label("「karaoke」をミュート").click();
    scene.harness.run_steps(3);
    assert!(scene.track_at(0).mute);
    scene.undo();
    assert!(!scene.track_at(0).mute);
    scene.harness.key_press(Key::Space);
    scene.harness.run_steps(3);
    assert!(scene.session().is_playing());
    scene.harness.key_press(Key::Space);
    scene.harness.run_steps(3);
    assert!(!scene.session().is_playing());
    let saved = scene.save_as("during");
    assert!(saved.join("project.json").exists());
    let mix = scene.tmp.path().join("mix.wav");
    scene.open_export();
    scene.export_to(Some(mix.clone()));
    scene.step_until("書き出しが終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Export)
    });
    assert!(mix.exists());
    assert_eq!(scene.track_count(), 2, "まだ分離の途中");

    stop.release();
    scene.wait_jobs();

    assert_eq!(scene.track_count(), 4);
    assert!(scene.session().is_dirty(), "保存は始めた時点の内容だけ");
}

#[test]
fn t6_a_second_song_does_not_start_and_can_be_started_later() {
    let mut scene = Setup::new().launch("f226-t6-second");
    let stop = scene.load_original_held("song");
    // 別のモデルを選んでおくと、始めようとすればモデルを待つウィンドウが開く
    scene.open_window_from_menu();
    scene.press_radio(FULL_RADIO);
    scene.close_window();

    scene.load_without_waiting("オリジナル音源", "second");
    scene.harness.run_steps(3);
    assert_eq!(scene.calls().len(), 1);
    assert!(!scene.window_open(), "2 曲目は待たない");
    assert!(!scene.waits(1));

    stop.release();
    scene.wait_jobs();
    assert_eq!(scene.calls().len(), 1, "後から始まらない");
    scene.open_window_from_menu();
    scene.press_radio("蒸留版（1 MB）");
    scene.close_window();
    scene.click_row(1);
    scene.press_separate();
    scene.wait_jobs();

    assert_eq!(
        scene.calls()[1..],
        [(DISTILLED_ID, scene.source_of("second"))]
    );
}

#[test]
fn t6_closing_the_app_asks_nothing_and_stops_the_separation() {
    let mut scene = Setup::new().launch("f226-t6-close");
    let _stop = scene.load_original_held("song");
    scene.save_as("p");
    let input = scene.separator.separations()[0].input.clone();
    assert!(input.exists(), "分離の途中");

    let commands = scene.request_close();

    assert!(accepts_close(&commands), "{commands:?}");
    assert!(!scene.has_label(CONFIRM));
    assert!(scene.session().jobs().is_empty());
    assert!(!input.exists());
}

// ---- T7: 対象がなくなる ----

#[test]
fn t7_another_song_waits_while_the_separation_goes_on_after_undo() {
    let mut scene = Setup::new().no_model().launch("f226-t7-other");
    scene.load_original("first");
    scene.close_window();
    let model = &SMALL_MODELS[0];
    place_small_model(&scene.tmp.path().join("models").join(model.id), model);
    let stop = scene.load_original_held("second");

    scene.click_row(0);
    assert_eq!(scene.item(), (false, vec![SEPARATING.to_string()]));
    scene.undo();
    assert_eq!(scene.track_count(), 1, "分離の対象は今の版にない");
    assert_eq!(scene.item(), (false, vec![SEPARATING.to_string()]));
    scene.press_separate_disabled();
    assert_eq!(scene.calls().len(), 1);

    stop.release();
    scene.wait_jobs();
}

#[test]
fn t7_loading_another_original_after_undo_stops_the_old_one_and_starts_anew() {
    let mut scene = Setup::new().launch("f226-t7-anew");
    let _stop = scene.load_original_held("song");
    scene.undo();
    assert_eq!(scene.track_count(), 0);

    scene.load_original("second");

    assert_eq!(scene.calls().len(), 2);
    assert_eq!(scene.calls()[1], (DISTILLED_ID, scene.source_of("second")));
    assert_eq!(scene.rows(), separated("second"));
    assert!(scene.error_messages().is_empty());
}

// ---- T10: 失敗の文 ----

#[test]
fn t10_each_failure_has_its_sentence_in_the_error_window() {
    let cases: [(Setup, Vec<SeparateStep>, &str); 5] = [
        (
            Setup::new().installed(&SMALL_MODELS[1..]).selected("full"),
            vec![SeparateStep::Fail(SeparationError::Other)],
            "本家版で「song」のボーカルを分離できませんでした。 GPU のメモリが足りないか、GPU が対応していない可能性があります。 「設定」→「ボーカル分離のモデル…」で蒸留版を選んでから、「解析」→「ボーカルを分離し直す」でやり直してください。",
        ),
        (
            Setup::new(),
            vec![SeparateStep::Fail(SeparationError::ProgramMissing)],
            "ボーカルを分離できませんでした。 分離に使うファイルが見つかりません。 配布ページの ZIP を展開し直して、中のファイルをすべて同じフォルダに置いてください。",
        ),
        (
            Setup::new(),
            vec![SeparateStep::Fail(SeparationError::Input)],
            "「song」のボーカルを分離できませんでした。 音源のデータを読み込めません。 音源のファイルが元の場所にあるかを確かめてから、「解析」→「ボーカルを分離し直す」でやり直してください。",
        ),
        (
            Setup::new(),
            vec![SeparateStep::Fail(SeparationError::Output)],
            "「song」のボーカルを分離できませんでした。 作業用のファイルを書き込めません。 ディスクの空き容量を確かめてから、「解析」→「ボーカルを分離し直す」でやり直してください。",
        ),
        (
            Setup::new(),
            vec![
                SeparateStep::Fail(SeparationError::Other),
                SeparateStep::Fail(SeparationError::Other),
            ],
            "「song」のボーカルの分離に失敗しました。 メモリが足りないか、内部でエラーが起きました。 ほかのアプリを閉じてから、「解析」→「ボーカルを分離し直す」でやり直してください。",
        ),
    ];
    for (setup, steps, message) in cases {
        setup.separator.plan_separations(steps);
        let mut scene = setup.launch("f226-t10");
        scene.load_original("song");
        assert_eq!(scene.error_messages(), [message]);
        assert_eq!(scene.rows(), [row("song", TrackRole::OriginalMix)]);
    }
}

#[test]
fn t10_the_too_long_sentence_is_shown_in_the_error_window() {
    // 4 GB を超える音源はテストで作れないので、出来事を渡す
    let mut scene = Setup::new().launch("f226-t10-long");
    let ctx = scene.harness.ctx.clone();
    scene.harness.state_mut().handle_event_for_test(
        &ctx,
        SessionEvent::SeparationFailed {
            track_name: "song".to_string(),
            failure: SeparationFailure::TooLong,
        },
    );
    scene.harness.run_steps(3);
    assert_eq!(
        scene.error_messages(),
        ["「song」のボーカルを分離できませんでした。 音源が長すぎます。"]
    );
}

// ---- T12: 「解析」の項目 ----

#[test]
fn t12_the_item_is_below_reanalyze_notes() {
    let mut scene = Setup::new().launch("f226-t12-menu");
    scene.open_menu(&["解析"]);
    assert_eq!(
        scene.popup_labels(),
        [
            "テンポと拍子…",
            "テンポとキーを解析し直す",
            "歌い出しの位置を解析し直す",
            "音符を解析し直す",
            "ボーカルを分離し直す",
            "お手本の音符を解析し直す",
        ]
    );
}

#[test]
fn t12_the_reason_is_chosen_in_order() {
    let mut scene = Setup::new()
        .before(|tmp| {
            let source = tmp.write("lost.wav", &song_wav("lost"));
            make_original_project(tmp, "lost-project", &source);
            std::fs::remove_file(source).unwrap();
        })
        .launch("f226-t12-reason");
    assert_eq!(scene.item(), (false, vec![NO_ORIGINAL.to_string()]));
    scene.load_as("カラオケ音源", "karaoke");
    assert_eq!(scene.item(), (false, vec![NO_ORIGINAL.to_string()]));

    scene.new_project();
    let folder = scene.tmp.path().join("lost-project.voxproj");
    scene.open_project_folder(folder);
    assert_eq!(scene.item(), (false, vec![MISSING.to_string()]));

    // 分離が動いていても、参照切れの対象は参照切れの理由を先に出す
    let stop = scene.load_original_held("song");
    assert_eq!(scene.item(), (false, vec![MISSING.to_string()]));
    scene.click_row(1);
    assert_eq!(scene.item(), (false, vec![SEPARATING.to_string()]));

    stop.release();
    scene.wait_jobs();
    assert_eq!(scene.item(), (true, Vec::<String>::new()));
}

#[test]
fn t12_the_selected_original_is_the_target_or_else_the_top_one() {
    let mut scene = Setup::new().manual_only().launch("f226-t12-target");
    scene.load_original("song");
    scene.load_original("second");
    scene.load_as("カラオケ音源", "karaoke");
    // 一覧は、カラオケ音源、song、second の順
    let song = scene.source_of("song");
    let second = scene.source_of("second");

    for (row, expected) in [(None, song), (Some(2), second), (Some(0), song)] {
        if let Some(row) = row {
            scene.click_row(row);
        }
        let count = scene.calls().len();
        scene.press_separate();
        scene.wait_jobs();
        assert_eq!(
            scene.calls()[count..],
            [(DISTILLED_ID, expected)],
            "{row:?}"
        );
    }
}

#[test]
fn t12_the_reselected_model_is_used_from_the_next_separation() {
    let mut scene = Setup::new()
        .installed(SMALL_MODELS)
        .launch("f226-t12-model");
    scene.load_original("song");
    scene.open_window_from_menu();
    scene.press_radio(FULL_RADIO);
    scene.close_window();

    scene.press_separate();
    scene.wait_jobs();

    let models: Vec<&str> = scene.calls().into_iter().map(|call| call.0).collect();
    assert_eq!(models, [DISTILLED_ID, FULL_ID]);
}

#[test]
fn t12_the_hand_start_opens_the_window_and_takes_over_the_target() {
    let mut scene = Setup::new().no_model().launch("f226-t12-take-over");
    scene.load_original("song");
    scene.load_original("second");
    assert!(scene.waits(0));
    scene.click_row(1);

    scene.press_separate();
    assert!(!scene.waits(0));
    assert!(scene.waits(1));
    scene.download();

    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("second"))]);
}

#[test]
fn t12_pressing_again_brings_the_waiting_window_to_the_front() {
    let mut scene = Setup::new().no_model().launch("f226-t12-front");
    scene.load_original("song");
    scene.choose_menu_item("解析", "テンポと拍子…");
    scene.harness.run_steps(3);
    let window = LayerId::new(Order::Middle, egui::Id::unique(Some(WINDOW)));
    let top = |scene: &Scene| {
        scene
            .harness
            .ctx
            .memory(|memory| memory.areas().top_layer_id(Order::Middle))
    };
    assert_ne!(top(&scene), Some(window), "テンポと拍子が前にある");

    scene.press_separate();

    assert_eq!(top(&scene), Some(window));
}

#[test]
fn t12_pressing_again_reopens_the_window_closed_during_the_download() {
    let mut scene = Setup::new().no_model().launch("f226-t12-reopen");
    scene.load_original("song");
    let stop = scene.download_stopped();
    scene.close_window();

    scene.press_separate();

    assert!(scene.window_open());
    stop.release();
    scene.wait_jobs();
    assert!(!scene.window_open());
    assert_eq!(scene.calls().len(), 1);
}

#[test]
fn t12_nothing_starts_while_the_app_is_closing() {
    let fs = ScriptAutosaveFs::new();
    let mut setup = Setup::new().manual_only();
    setup.autosave_fs = Arc::clone(&fs) as Arc<dyn AutosaveFs>;
    let mut scene = setup.launch("f226-t12-closing");
    scene.load_original("song");
    let stop = scene.stop_the_shutdown(&fs);

    let ctx = scene.harness.ctx.clone();
    scene.harness.state_mut().run_menu_analysis_for_test(
        &ctx,
        AnalysisAction::SeparateVocals,
        false,
    );
    scene.harness.run_steps(3);

    assert_eq!(scene.calls(), []);
    // 調べは別のスレッドで動くので、回数より先に、ジョブがないことを見る
    assert!(!scene.session().has_running_jobs());
    assert_eq!(scene.separator.probe_count(), 0);
    assert!(!scene.window_open());
    stop.release();
}

#[test]
fn a_track_added_while_the_app_is_closing_starts_no_probe() {
    let fs = ScriptAutosaveFs::new();
    let mut setup = Setup::new().before(|tmp| {
        let source = tmp.write("song.wav", &song_wav("song"));
        make_original_project(tmp, "original", &source);
    });
    setup.autosave_fs = Arc::clone(&fs) as Arc<dyn AutosaveFs>;
    let mut scene = setup.launch("f226-closing-added");
    // 開くだけでは調べない。 カラオケ音源は、自動保存を書き込ませるための変更
    let folder = scene.tmp.path().join("original.voxproj");
    scene.open_project_folder(folder);
    scene.load_as("カラオケ音源", "karaoke");
    let track = scene.track_id(0);
    let stop = scene.stop_the_shutdown(&fs);
    assert!(!scene.session().has_running_jobs());

    scene
        .harness
        .state_mut()
        .separate_loaded_track_for_test(track);

    // 調べを始めていれば、ジョブがある
    assert!(!scene.session().has_running_jobs());
    assert_eq!(scene.separator.probe_count(), 0);
    stop.release();
}

#[test]
fn closing_the_app_stops_waiting() {
    let fs = ScriptAutosaveFs::new();
    let mut setup = Setup::new().no_model();
    setup.autosave_fs = Arc::clone(&fs) as Arc<dyn AutosaveFs>;
    let mut scene = setup.launch("f226-closing-wait");
    scene.load_original("song");
    assert!(scene.waits(0));

    let stop = scene.stop_the_shutdown(&fs);

    assert!(!scene.waits(0));
    stop.release();
}

// ---- T15: 分離に対応しない Windows ----

#[test]
fn t15_loading_adds_a_muted_track_and_starts_nothing_on_unsupported_windows() {
    for installed in [&SMALL_MODELS[..1], &[]] {
        let mut scene = Setup::new()
            .installed(installed)
            .windows_10(19044)
            .launch("f226-t15");
        scene.load_original("song");

        assert_eq!(scene.rows(), [row("song", TrackRole::OriginalMix)]);
        assert_eq!(scene.calls(), [], "{}", installed.len());
        assert_eq!(scene.separator.probe_count(), 0, "{}", installed.len());
        assert!(!scene.window_open(), "{}", installed.len());
    }
}

#[test]
fn t15_the_muted_track_plays_after_unmuting() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut setup = Setup::new().windows_10(19044);
    setup.output = Some(fake.clone());
    let mut scene = setup.launch("f226-t15-play");
    let path = scene.tmp.write("song.wav", &numbered_signal_wav());
    scene.start_load("オリジナル音源", &path);
    scene.wait_jobs_and_reopen();

    scene.press("再生");
    scene.settle();
    assert!(read_left(&fake, 1024).iter().all(|&sample| sample == 0.0));
    scene.harness.get_by_label("「song」をミュート").click();
    scene.harness.run_steps(3);
    scene.settle();

    assert!(!scene.track_at(0).mute);
    assert!(read_left(&fake, 4096).iter().any(|&sample| sample != 0.0));
}

#[test]
fn t15_the_menu_reason_is_the_same_in_every_state() {
    let mut scene = Setup::new()
        .windows_10(19044)
        .before(|tmp| {
            let source = tmp.write("lost.wav", &song_wav("lost"));
            make_original_project(tmp, "lost-project", &source);
            std::fs::remove_file(source).unwrap();
        })
        .launch("f226-t15-reason");
    let reason = (false, vec![UNSUPPORTED.to_string()]);
    assert_eq!(scene.item(), reason, "オリジナル音源がない");
    let folder = scene.tmp.path().join("lost-project.voxproj");
    scene.open_project_folder(folder);
    assert_eq!(scene.item(), reason, "参照切れ");
    scene.new_project();
    scene.load_original("song");
    assert_eq!(scene.item(), reason, "オリジナル音源がある");

    let ctx = scene.harness.ctx.clone();
    scene.harness.state_mut().run_menu_analysis_for_test(
        &ctx,
        AnalysisAction::SeparateVocals,
        false,
    );
    scene.harness.run_steps(3);
    assert_eq!(scene.separator.probe_count(), 0);
    assert!(!scene.window_open());
}

#[test]
fn t15_windows_10_22h2_starts_the_separation() {
    let mut scene = Setup::new().windows_10(19045).launch("f226-t15-22h2");
    scene.load_original("song");
    assert_eq!(scene.calls().len(), 1);
}

// ---- T5・T9・T12・T15: ガイドの ②-1 ----

const LOAD: &str = "読み込む…";
pub(super) const SEPARATE: &str = "ボーカルを分離する";
pub(super) const DONE_SENTENCE: &str = "歌声と伴奏に分けました";
const HINT: &str = "読み込むと、歌声と伴奏に分けます";
const UNSUPPORTED_HINT: &str =
    "読み込んで聴けます。 歌声と伴奏に分けられるのは、Windows 11 か Windows 10（22H2）です";
const STEP_1: &str = "オリジナル音源を読み込む";
const STEP_2: &str = "オリジナル基準で補正";

/// ②-1 の題の下の 1 つの部品か文の (役割、文言、無効か)。
pub(super) type Part = (Role, String, bool);

pub(super) fn load_button() -> Part {
    (Role::Button, LOAD.to_string(), false)
}

pub(super) fn sentence(text: &str) -> Part {
    (Role::Label, text.to_string(), false)
}

pub(super) fn separate_button(disabled: bool) -> Part {
    (Role::Button, SEPARATE.to_string(), disabled)
}

/// 偽物の 4 フレームの声を解析した、お手本の行。
fn no_notes() -> Part {
    sentence("お手本の音符数 0")
}

/// 解析していないお手本の行。
fn analyze_notes_button() -> Part {
    (Role::Button, "音符に分ける".to_string(), false)
}

impl Scene {
    /// ガイドの ② を開く。
    pub(super) fn open_more(&mut self) {
        self.open_guide();
        self.click_button("⏵ ② もっと補正");
    }

    /// ②-1 の題の下の部品と文を、上から順に。
    #[track_caller]
    pub(super) fn original_step(&self) -> Vec<Part> {
        let top = |title| must_part(self.guide_part(Role::Label, title)).0.center().y - 14.0;
        let range = top(STEP_1)..top(STEP_2);
        self.guide_nodes()
            .into_iter()
            .filter(|(_, text, _, rect)| text != STEP_1 && range.contains(&rect.center().y))
            .map(|(role, text, disabled, _)| (role, text, disabled))
            .collect()
    }

    /// ②-1 の済みの印の数。
    pub(super) fn done_count(&self) -> usize {
        self.done_marks().len()
    }

    /// ②-1 の `ボーカルを分離する` を押す (無効でも位置を押す)。
    #[track_caller]
    pub(super) fn click_separate(&mut self) {
        self.click_guide(SEPARATE);
    }

    /// ガイドのボタン `label` を押す (無効でも位置を押す)。
    #[track_caller]
    pub(super) fn click_guide(&mut self, label: &str) {
        let part = self.guide_part(Role::Button, label);
        assert!(part.is_some(), "「{label}」のボタンがある");
        if let Some((rect, _)) = part {
            self.click_at(rect.center());
            self.harness.run_steps(3);
        }
    }

    /// トラック一覧の `index` の行のトラックを削除する。
    pub(super) fn delete_row(&mut self, index: usize) {
        self.click_row(index);
        self.track_menu("トラックを削除");
        self.harness.run_steps(3);
    }
}

#[test]
fn t12_guide_without_an_original_shows_only_the_load_button() {
    let mut scene = Setup::new().launch("f226-t12-guide-none");
    scene.open_more();
    assert_eq!(scene.original_step(), [load_button()]);
    assert_eq!(scene.done_count(), 0);

    // カラオケ音源と、別に用意したオリジナルボーカルがあっても対象はなく、お手本の行だけが加わる
    scene.load_as("カラオケ音源", "karaoke");
    scene.load_as("オリジナルボーカル", "prepared");
    assert_eq!(scene.original_step(), [load_button(), no_notes()]);
    assert_eq!(scene.done_count(), 1);
}

#[test]
fn t12_guide_load_button_loads_an_original_and_separates_it() {
    let mut scene = Setup::new().launch("f226-t12-guide-load");
    scene.open_more();
    let path = scene.file("song");
    scene.dialog.push(Some(path));

    scene.click_button(LOAD);
    scene.wait_jobs_and_reopen();

    assert_eq!(scene.rows(), separated("song"));
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), no_notes()]
    );
    assert_eq!(scene.done_count(), 1);
}

#[test]
fn t5_the_same_percent_in_the_status_and_the_guide() {
    for (fraction, percent) in [(0.25, 25), (0.5, 48)] {
        let mut scene = Setup::new().launch("f226-t5-percent");
        scene.open_more();
        let stop = scene.start_held(fraction, |scene| {
            scene.load_without_waiting("オリジナル音源", "song")
        });

        let status = format!("ボーカルを分離しています: song {percent}%");
        assert!(scene.has_label(&status), "{status}");
        let guide = format!("ボーカルを分離しています… {percent}%");
        assert_eq!(scene.original_step(), [load_button(), sentence(&guide)]);
        assert_eq!(scene.done_count(), 0, "分離の間は番号");

        stop.release();
        scene.wait_jobs();
        assert_eq!(
            scene.original_step(),
            [load_button(), sentence(DONE_SENTENCE), no_notes()]
        );
        assert_eq!(scene.done_count(), 1);
    }
}

#[test]
fn t9_the_guide_says_it_continues_on_the_cpu() {
    let mut scene = Setup::new().launch("f226-t9-guide");
    scene
        .separator
        .plan_separations([SeparateStep::FailAfter(0.5, SeparationError::Gpu)]);
    scene.open_more();
    let first = scene.load_original_held("song");
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence("ボーカルを分離しています… 48%")]
    );
    // 1 回目が戻る前に、2 回目の止める口を置く
    let second = scene.guard(Arc::new(scene.separator.hold_separation_at(0.5)));
    first.release();
    second.wait_arrived();
    scene.harness.run();

    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            sentence("GPU で分離できなかったため、CPU で分離しています… 71%")
        ]
    );
    assert!(scene.has_label("ボーカルを分離しています: song 71%"));
    assert_eq!(scene.done_count(), 0);

    scene.click_button("キャンセル");
    scene.wait_jobs();

    assert_eq!(scene.calls().len(), 2);
    assert_eq!(scene.rows(), [row("song", TrackRole::OriginalMix)]);
    assert!(scene.error_messages().is_empty());
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false)]
    );
}

#[test]
fn t12_guide_shows_the_download_percent_only_for_the_waiting_target() {
    let mut scene = Setup::new().no_model().launch("f226-t12-guide-download");
    scene.open_more();
    scene.load_original("song");
    scene.load_original("second");
    // 待っていてもダウンロードしていなければ、ボタンのまま
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false)]
    );
    assert_eq!(scene.done_count(), 0);

    let stop = scene.download_stopped();
    scene.close_window();
    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            sentence("モデルをダウンロードしています… 42%")
        ]
    );
    assert!(scene.has_label("モデルをダウンロードしています: 蒸留版 42%"));
    // 待っていない方のオリジナル音源を選ぶと、ダウンロード中の文は出ない
    scene.click_row(1);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false)]
    );
    scene.click_row(0);

    stop.release();
    scene.wait_jobs();
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), no_notes()]
    );
}

#[test]
fn t12_guide_button_starts_the_separation() {
    let mut scene = Setup::new().manual_only().launch("f226-t12-guide-button");
    scene.open_more();
    scene.load_original("song");
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false)]
    );
    assert_eq!(scene.done_count(), 0);

    scene.click_separate();
    scene.wait_jobs();

    assert_eq!(scene.calls(), [(DISTILLED_ID, scene.source_of("song"))]);
    // 自動の解析を切っているので、お手本は解析していない
    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            sentence(DONE_SENTENCE),
            analyze_notes_button()
        ]
    );
    assert_eq!(scene.done_count(), 0);
}

#[test]
fn t12_guide_button_without_a_model_opens_the_window_and_waits() {
    let mut scene = Setup::new()
        .manual_only()
        .no_model()
        .launch("f226-t12-guide-no-model");
    scene.open_more();
    scene.load_original("song");

    scene.click_separate();

    assert!(scene.window_open());
    assert!(scene.waits(0));
    scene.download();
    assert_eq!(scene.calls().len(), 1);
}

#[test]
fn t12_guide_button_is_disabled_with_the_reason() {
    let mut scene = Setup::new()
        .before(|tmp| {
            let source = tmp.write("lost.wav", &song_wav("lost"));
            make_original_project(tmp, "lost-project", &source);
            std::fs::remove_file(source).unwrap();
        })
        .launch("f226-t12-guide-reason");
    scene.open_more();
    let folder = scene.tmp.path().join("lost-project.voxproj");
    scene.open_project_folder(folder);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(true)]
    );
    assert_eq!(
        scene.guide_shown(Role::Button, SEPARATE),
        (false, vec![MISSING.to_string()])
    );

    // 別の曲が動いていると、前の結果がない対象は理由付きの無効、前の結果がある対象は完了の文
    scene.new_project();
    scene.load_original("song");
    let stop = scene.load_original_held("second");
    scene.load_without_waiting("オリジナル音源", "third");
    scene.harness.run_steps(3);
    // 選んでいないので、対象は最も上の song
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), no_notes()]
    );
    assert_eq!(scene.done_count(), 1);
    // 一覧は song、ボーカル、カラオケ、second、third の順
    scene.click_row(4);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(true), no_notes()]
    );
    assert_eq!(
        scene.guide_shown(Role::Button, SEPARATE),
        (false, vec![SEPARATING.to_string()])
    );
    // 対象の third は分離も待ちもしていないので、使うお手本が解析済みなら済み
    assert_eq!(scene.done_count(), 1);
    scene.click_row(3);
    assert_eq!(
        scene.original_step(),
        [
            load_button(),
            sentence("ボーカルを分離しています… 48%"),
            no_notes()
        ]
    );
    assert_eq!(scene.done_count(), 0);
    stop.release();
    scene.wait_jobs();
}

#[test]
fn t12_guide_only_the_separated_vocal_counts_as_the_result() {
    let mut scene = Setup::new().launch("f226-t12-guide-results");
    scene.open_more();
    scene.load_original("song");

    // カラオケだけを消しても、ボーカルが残る
    scene.delete_row(2);
    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), no_notes()]
    );
    assert_eq!(scene.done_count(), 1);
    // ボーカルだけを消すと、カラオケが残っていてもボタンに戻る
    scene.undo();
    scene.delete_row(1);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false)]
    );
    assert_eq!(scene.done_count(), 0);
    // 両方を消しても、ボタンのまま
    scene.delete_row(1);
    assert_eq!(scene.rows(), [row("song", TrackRole::OriginalMix)]);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(false)]
    );
    assert_eq!(scene.done_count(), 0);
}

#[test]
fn t12_guide_a_prepared_vocal_is_done_unless_separating_or_waiting() {
    for installed in [&SMALL_MODELS[..1], &[]] {
        let count = installed.len();
        let mut scene = Setup::new()
            .installed(installed)
            .launch("f226-t12-guide-prepared");
        scene.open_more();
        scene.load_as("オリジナルボーカル", "prepared");
        scene.load_original("song");
        assert_eq!(
            scene.original_step(),
            [load_button(), separate_button(false), no_notes()],
            "{count}"
        );
        assert_eq!(scene.done_count(), 1, "{count}: 別に用意したもので済み");

        if count == 1 {
            let stop = scene.start_held(0.5, Scene::click_separate);
            assert_eq!(scene.done_count(), 0, "分離の間は番号");
            stop.release();
            scene.wait_jobs();
            assert_eq!(scene.done_count(), 1);
        } else {
            scene.click_separate();
            assert!(scene.waits(1));
            assert_eq!(scene.done_count(), 0, "待つ間は番号");
        }
    }
}

#[test]
fn t12_guide_button_does_not_start_while_the_app_is_closing() {
    let fs = ScriptAutosaveFs::new();
    let mut setup = Setup::new().manual_only();
    setup.autosave_fs = Arc::clone(&fs) as Arc<dyn AutosaveFs>;
    let mut scene = setup.launch("f226-t12-guide-closing");
    scene.open_more();
    scene.load_original("song");
    let stop = scene.stop_the_shutdown(&fs);

    assert_eq!(
        scene.original_step(),
        [
            (Role::Button, LOAD.to_string(), true),
            separate_button(true)
        ]
    );
    scene.click_separate();

    assert_eq!(scene.calls(), []);
    assert!(!scene.session().has_running_jobs());
    assert_eq!(scene.separator.probe_count(), 0);
    stop.release();
}

#[test]
fn t15_guide_the_load_hint_follows_the_windows() {
    for (build, hint) in [(19044, UNSUPPORTED_HINT), (19045, HINT)] {
        let mut scene = Setup::new().windows_10(build).launch("f226-t15-guide-hint");
        scene.open_more();
        assert_eq!(scene.original_step(), [load_button()], "{build}");
        assert_eq!(
            scene.guide_shown(Role::Button, LOAD),
            (true, vec![hint.to_string()]),
            "{build}"
        );
    }
}

#[test]
fn t15_guide_loading_and_a_prepared_vocal_work_on_unsupported_windows() {
    let mut scene = Setup::new().windows_10(19044).launch("f226-t15-guide-load");
    scene.open_more();
    let path = scene.file("song");
    scene.dialog.push(Some(path));
    scene.click_button(LOAD);
    scene.wait_jobs_and_reopen();

    assert_eq!(scene.rows(), [row("song", TrackRole::OriginalMix)]);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(true)]
    );
    assert_eq!(
        scene.guide_shown(Role::Button, SEPARATE),
        (false, vec![UNSUPPORTED.to_string()])
    );
    assert_eq!(scene.done_count(), 0);
    scene.click_separate();
    assert_eq!(scene.calls(), []);
    assert_eq!(scene.separator.probe_count(), 0);
    assert!(!scene.window_open());

    scene.load_as("オリジナルボーカル", "prepared");
    assert_eq!(scene.done_count(), 1);
    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(true), no_notes()]
    );
}

#[test]
fn t15_guide_a_missing_original_has_the_unsupported_reason() {
    let mut scene = Setup::new()
        .windows_10(19044)
        .before(|tmp| {
            let source = tmp.write("lost.wav", &song_wav("lost"));
            make_original_project(tmp, "lost-project", &source);
            std::fs::remove_file(source).unwrap();
        })
        .launch("f226-t15-guide-missing");
    scene.open_more();
    let folder = scene.tmp.path().join("lost-project.voxproj");
    scene.open_project_folder(folder);

    assert_eq!(
        scene.original_step(),
        [load_button(), separate_button(true)]
    );
    assert_eq!(
        scene.guide_shown(Role::Button, SEPARATE),
        (false, vec![UNSUPPORTED.to_string()])
    );
}

#[test]
fn t15_guide_a_separated_project_stays_done_on_unsupported_windows() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut setup = Setup::new();
    setup.output = Some(fake.clone());
    let mut scene = setup.launch("f226-t15-guide-separated");
    // 出力と同じ 48000 Hz の曲。 偽物の分離の出力は、長さに依らず先頭の数フレームだけを持つ
    let path = scene.tmp.write("song.wav", &numbered_signal_wav());
    scene.start_load("オリジナル音源", &path);
    scene.wait_jobs_and_reopen();
    let saved = scene.save_as("separated");
    scene.new_project();
    scene.use_windows_10(19044);
    scene.open_more();
    assert_eq!(scene.calls().len(), 1);
    scene.open_project_folder(saved);

    assert_eq!(
        scene.original_step(),
        [load_button(), sentence(DONE_SENTENCE), no_notes()]
    );
    assert_eq!(scene.done_count(), 1);

    // 分離したボーカルだけのミュートを外して再生する。 オリジナル音源はミュートのまま
    scene
        .harness
        .get_by_label("「song（ボーカル）」をミュート")
        .click();
    scene.harness.run_steps(3);
    scene.press("再生");
    scene.settle();
    assert!(
        read_left(&fake, 1024).iter().any(|&sample| sample != 0.0),
        "分離した音声が鳴る"
    );
    assert!(scene.track_at(0).mute);
    assert_eq!(scene.calls().len(), 1);
}

// ---- T11: 分離した音源の参照切れの説明 ----

pub(super) const SEPARATED_MISSING: &str = "分離した音声が見つからないか、読み込めません。 「解析」→「ボーカルを分離し直す」で作り直してください";

impl Scene {
    /// オリジナル音源 `song` を分離して保存し、分離した音声を消してから開き直す。
    fn reopen_without_the_results(&mut self) {
        self.load_original("song");
        let saved = self.save_as("lost-results");
        self.new_project();
        std::fs::remove_dir_all(saved.join("sources")).unwrap();
        self.open_project_folder(saved);
    }

    /// トラック一覧の `参照切れ` の説明を、上の行から順に。
    fn missing_hints(&mut self) -> Vec<Vec<String>> {
        let mut positions: Vec<egui::Pos2> = self
            .harness
            .query_all_by_label("参照切れ")
            .map(|node| node.rect().center())
            .collect();
        positions.sort_by(|a, b| a.y.total_cmp(&b.y));
        positions
            .into_iter()
            .map(|pos| self.tooltip_lines(pos))
            .collect()
    }
}

#[test]
fn t11_the_missing_hint_says_how_to_separate_again_while_the_origin_is_there() {
    let mut scene = Setup::new().launch("f226-t11-hint");
    scene.reopen_without_the_results();

    let hint = vec![SEPARATED_MISSING.to_string()];
    assert_eq!(scene.missing_hints(), [hint.clone(), hint]);
}

#[test]
fn t11_the_missing_hint_is_the_usual_one_without_the_origin_track() {
    let mut scene = Setup::new().launch("f226-t11-no-origin");
    scene.reopen_without_the_results();
    scene.delete_row(0);

    let usual = vec![MISSING.to_string()];
    assert_eq!(scene.missing_hints(), [usual.clone(), usual.clone()]);

    // 同じ音源でも、オリジナル音源でないトラックは分離元に数えない
    scene.load_as("カラオケ音源", "song");
    assert_eq!(scene.missing_hints(), [usual.clone(), usual]);

    // 分離元のトラックが戻ると、作り直し方になる
    scene.undo();
    scene.undo();
    let hint = vec![SEPARATED_MISSING.to_string()];
    assert_eq!(scene.missing_hints(), [hint.clone(), hint]);
}

#[test]
fn t11_the_missing_hint_is_the_usual_one_for_a_source_without_a_mark() {
    let mut scene = Setup::new()
        .manual_only()
        .before(|tmp| {
            let source = tmp.write("song.wav", &song_wav("song"));
            make_original_project(tmp, "unmarked", &source);
            std::fs::remove_file(source).unwrap();
        })
        .launch("f226-t11-unmarked");
    let folder = scene.tmp.path().join("unmarked.voxproj");
    scene.open_project_folder(folder);

    assert_eq!(scene.missing_hints(), [vec![MISSING.to_string()]]);
}

#[test]
fn t15_the_missing_hint_is_the_usual_one_on_unsupported_windows() {
    let mut scene = Setup::new().launch("f226-t15-hint");
    scene.load_original("song");
    let saved = scene.save_as("lost-results");
    scene.new_project();
    std::fs::remove_dir_all(saved.join("sources")).unwrap();
    scene.use_windows_10(19044);
    scene.open_project_folder(saved);

    let usual = vec![MISSING.to_string()];
    assert_eq!(scene.missing_hints(), [usual.clone(), usual]);
}

// ---- 補助 ----

impl Scene {
    /// 以後の Windows の版を、ビルド番号 `build` の Windows 10 にする。
    pub(super) fn use_windows_10(&self, build: u32) {
        *self.os.version.lock().unwrap() = Some(WindowsVersion {
            major: 10,
            minor: 0,
            build,
        });
    }

    /// 保存してから自動保存の書き込みを止め、閉じる要求を出して、終了の待ちにする。
    pub(super) fn stop_the_shutdown(&mut self, fs: &Arc<ScriptAutosaveFs>) -> Arc<StopHandle> {
        self.save_as("p");
        self.stop_the_saved_shutdown(fs)
    }

    /// `stop_the_shutdown` の、保存より後の部分。 ポインターの操作をしないので、部品を押したまま呼べる。
    pub(super) fn stop_the_saved_shutdown(
        &mut self,
        fs: &Arc<ScriptAutosaveFs>,
    ) -> Arc<StopHandle> {
        let stop = self.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"));
        self.advance_a_minute();
        self.harness.step();
        stop.wait_arrived();
        self.push_close();
        self.harness.run_steps(3);
        assert!(self.app().shutting_down_for_test(), "終了の待ち");
        stop
    }

    /// 自動保存の時刻を 60 秒進める。
    fn advance_a_minute(&self) {
        self.clock.set(self.clock.monotonic_ns() + s(60));
    }

    /// 自動保存の書き込みを 1 回終わらせる。
    pub(super) fn autosave_once(&mut self) {
        let count = self.session().autosave_count();
        self.advance_a_minute();
        self.step_until("自動保存が終わらない", move |f| {
            f.session().autosave_count() > count && !f.session().autosave_in_flight()
        });
    }

    /// 無効の「ボーカルを分離し直す」を押す (押しても何も起きない)。
    fn press_separate_disabled(&mut self) {
        self.click_menu("解析");
        let item = self.menu_item(ITEM);
        assert!(item.is_some(), "「{ITEM}」の項目がある");
        if let Some(item) = item {
            item.click();
        }
        self.harness.run_steps(3);
    }
}
