//! 再生とオーディオ設定の画面のテスト (feature doc f004 の `### 画面とエラー (egui_kittest)` の U1〜U9・E1〜E9、
//! `### オーディオ設定 (vox-core)` のうち文を期待値に含む行 (D19・S2〜S6)、`### リアルタイム処理` の RT6 の画面側)。
//!
//! 期待値は feature doc の表の literal。 出力は偽のデバイス (`FakeOutput`) で、コールバックはテストが直接呼ぶ。
//! ストリームの開き直しと `settings.json` の書き込みはワーカースレッドで動くため、操作の後に
//! `Session::wait_audio_idle` で完了を待ってから期待値を確かめる (時間に頼らない)。

// feature doc の表の値 (番号付きの信号の値。 例: 0.3662261962890625) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui;
use vox_core::{
    AudioSettings, BufferChoice, DeviceChoice, DeviceInfo, FakeOutput, RateChoice, Seconds,
    SettingsFs,
};
use vox_testkit::wav_f32;

use super::*;

// ---- 信号と偽のデバイス ----

/// feature doc の「番号付きの信号」。 48000 Hz、モノラル、48000 フレームで、フレーム i のサンプルが (i + 1) ÷ 65536。
pub(super) fn numbered_signal_wav() -> Vec<u8> {
    let samples: Vec<f32> = (0..48000).map(|i| (i + 1) as f32 / 65536.0).collect();
    wav_f32(1, 48000, &samples)
}

/// 偽のデバイス。 既定のサンプルレートは 48000、既定のバッファサイズは 480。
pub(super) fn device(
    name: &str,
    is_default: bool,
    sample_rates: &[u32],
    buffer_range: Option<(u32, u32)>,
) -> DeviceInfo {
    DeviceInfo {
        name: name.to_string(),
        is_default,
        sample_rates: sample_rates.to_vec(),
        buffer_range,
        default_sample_rate: 48000,
        default_buffer: 480,
    }
}

/// feature doc の `## テスト` の偽のデバイスの既定 (対応するバッファサイズの範囲は 64〜2048)。
pub(super) fn speakers() -> DeviceInfo {
    device("Speakers (Test)", true, &[44100, 48000], Some((64, 2048)))
}

/// テストが 256 フレームずつコールバックを呼び、合計が `frames` になるよう最後の 1 回だけ残りのフレーム数で呼ぶ。
/// 出力の左チャンネルを返す。
pub(super) fn read_left(fake: &FakeOutput, frames: usize) -> Vec<f32> {
    let mut left = Vec::with_capacity(frames);
    let mut remaining = frames;
    while remaining > 0 {
        let count = remaining.min(256);
        let out = fake.callback(count);
        assert!(out.is_some(), "ストリームが開いている");
        left.extend(out.unwrap_or_default().chunks(2).map(|frame| frame[0]));
        remaining -= count;
    }
    left
}

const S1_JSON: &str =
    r#"{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512}"#;
const E1_MESSAGE: &str = "出力デバイス「Broken Device」を使えません。デバイスの接続を確かめるか、オーディオ設定で別のデバイスを選んでください。";
pub(super) const NO_COVER_VOCAL_NOTICE: &str = "歌ってみたボーカルのトラックがないため、出力デバイスの既定のサンプルレート (48000 Hz) で再生しています。";
const MISSING_DEVICE_NOTICE: &str = "保存されていた出力デバイス「Speakers (Test)」が見つからないため、システムの既定のデバイスを使います。";
const UNREADABLE_NOTICE: &str = "オーディオ設定を読み込めなかったため、既定の設定を使います。";

/// 空白を除いた文字列。 `settings.json` の整形の違いを無視して、JSON の中身を literal と比べるために使う。
fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// 設定フォルダの作成だけを失敗させられる偽のファイル操作 (S5)。
#[derive(Default)]
struct FailingDirFs {
    fail: AtomicBool,
}

impl SettingsFs for FailingDirFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(io::Error::other("フォルダを作れない (テスト)"));
        }
        std::fs::create_dir_all(path)
    }
}

// ---- 画面の準備 ----

impl Fixture {
    /// 偽のデバイス `fake` と、あれば `settings.json` の中身で起動する。
    pub(super) fn with_audio(label: &str, fake: &FakeOutput, settings: Option<&str>) -> Fixture {
        let fake = fake.clone();
        let settings = settings.map(str::to_string);
        Fixture::with_config(label, move |config, _| {
            config.output = Arc::new(fake);
            if let Some(text) = settings {
                std::fs::create_dir_all(&config.settings_dir).unwrap();
                std::fs::write(config.settings_dir.join("settings.json"), text).unwrap();
            }
        })
    }

    fn settings_dir(&self) -> PathBuf {
        self.tmp.path().join("settings")
    }

    /// `settings.json` の中身 (空白を除く)。 なければ空。
    fn saved_settings(&self) -> String {
        compact(
            &std::fs::read_to_string(self.settings_dir().join("settings.json")).unwrap_or_default(),
        )
    }

    pub(super) fn session_mut(&mut self) -> &mut vox_core::Session {
        self.harness.state_mut().session_mut()
    }

    /// ストリームの開き直しと `settings.json` の書き込みが終わるのを待ち、結果を画面に反映する。
    pub(super) fn settle(&mut self) {
        self.session_mut().wait_audio_idle();
        self.harness.run_steps(3);
    }

    /// ボタンを押して描画する。 再生中は次の描画が間隔 0 で要求され続けるため、描画の回数を決めて進める。
    pub(super) fn press(&mut self, label: &str) {
        let button = self.query_part(egui::accesskit::Role::Button, label);
        assert!(button.is_some(), "「{label}」のボタンが表示されている");
        if let Some(button) = button {
            button.click();
        }
        self.harness.run_steps(3);
    }

    /// メニュー `menu` の項目 `item` を選ぶ。
    fn pick_menu(&mut self, menu: &str, item: &str) {
        self.click_label(menu);
        self.press(item);
    }

    fn open_audio_settings(&mut self) {
        self.pick_menu("設定", "オーディオ設定…");
        self.settle();
    }

    /// 番号付きの信号のファイルを、役割 `role_item` のトラックとして読み込む。
    pub(super) fn load_numbered(&mut self, role_item: &str) {
        let path = self.tmp.write("signal.wav", &numbered_signal_wav());
        self.start_load(role_item, &path);
        self.wait_jobs_and_reopen();
    }

    /// 時間ルーラーの位置 `x` をクリックする (再生中でも使える)。
    pub(super) fn click_ruler(&mut self, x: f32) {
        let pos = self.ruler_pos(x);
        self.harness.hover_at(pos);
        self.harness.drag_at(pos);
        self.harness.drop_at(pos);
        self.harness.run_steps(3);
    }

    /// 時間ルーラーの `from` から `to` までドラッグする。
    pub(super) fn drag_ruler(&mut self, from: f32, to: f32) {
        let (from, to) = (self.ruler_pos(from), self.ruler_pos(to));
        self.harness.hover_at(from);
        self.harness.drag_at(from);
        self.harness.hover_at(to);
        self.harness.drop_at(to);
        self.harness.run_steps(3);
    }

    // ---- コンボボックス ----

    /// ラベル `label` が付いたコンボボックスの、選ばれている文言。 なければ `None`。
    pub(super) fn combo_text(&self, label: &str) -> Option<String> {
        self.combo_node(label)
            .and_then(|node| node.accesskit_node().value())
    }

    pub(super) fn combo_node(&self, label: &str) -> Option<egui_kittest::Node<'_>> {
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == egui::accesskit::Role::ComboBox)
            .find(|node| node.accesskit_node().label().as_deref() == Some(label))
    }

    /// 開いているポップアップの選択肢 (上から順)。
    pub(super) fn popup_choices(&self) -> Vec<egui_kittest::Node<'_>> {
        let popup = self
            .harness
            .root()
            .children_recursive()
            .find(|node| node.accesskit_node().role() == egui::accesskit::Role::ListBox);
        popup
            .map(|popup| {
                popup
                    .children_recursive()
                    .filter(|node| node.accesskit_node().role() == egui::accesskit::Role::Button)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// コンボボックスを開き、選択肢の文言を上から順に返す。 開いたまま (選ぶか、別の操作で閉じる)。
    pub(super) fn combo_choices(&mut self, label: &str) -> Vec<String> {
        // 別の (または同じ) コンボボックスのポップアップが開いたままなら、先に閉じる
        if !self.popup_choices().is_empty() {
            self.harness.key_press(egui::Key::Escape);
            self.harness.run_steps(3);
        }
        let node = self.combo_node(label);
        assert!(
            node.is_some(),
            "「{label}」のコンボボックスが表示されている"
        );
        if let Some(node) = node {
            node.click();
        }
        self.harness.run_steps(3);
        self.popup_choices()
            .iter()
            .filter_map(|node| node.accesskit_node().label())
            .collect()
    }

    /// コンボボックス `label` を開いて、文言 `choice` の選択肢を選ぶ。
    fn choose(&mut self, label: &str, choice: &str) {
        let choices = self.combo_choices(label);
        assert!(
            choices.iter().any(|text| text == choice),
            "{label} の選択肢に「{choice}」がある: {choices:?}"
        );
        let target = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(choice));
        assert!(target.is_some(), "「{choice}」を押せる");
        if let Some(target) = target {
            target.click();
        }
        self.harness.run_steps(3);
        self.settle();
    }

    /// 表示中の「オーディオ設定」ウィンドウの数 (3 つの項目のラベルを数える)。
    fn audio_settings_windows(&self) -> usize {
        self.label_count("出力デバイス")
    }

    fn audio_settings(&self) -> AudioSettings {
        self.session().audio_settings().clone()
    }
}

fn broken_device_output() -> FakeOutput {
    let fake = FakeOutput::new(vec![device(
        "Broken Device",
        true,
        &[48000],
        Some((64, 2048)),
    )]);
    fake.set_open_fails(true);
    fake
}

fn assert_sentence_shown(fixture: &Fixture, sentence: &str) {
    assert!(
        fixture.has_label(sentence),
        "「{sentence}」が表示されている"
    );
}

fn assert_no_fallback_sentence(fixture: &Fixture) {
    assert!(
        fixture
            .harness
            .query_by_label_contains("で再生しています。")
            .is_none(),
        "フォールバックの文がない"
    );
}

// ---- U1〜U3: ツールバーの再生コントローラーとウィンドウ ----

#[test]
fn u1_the_app_starts_and_shows_the_playback_controls_in_the_toolbar() {
    // f021: トランスポートのパネルはツールバーに統合した。 停止中は `再生` のボタンだけがあり、`一時停止` は再生中の名前になる
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au1", &fake, None);
    fixture.harness.run_steps(3);
    for label in ["再生", "停止", "ループ再生", "0:00.000"] {
        assert!(
            fixture.has_label_outside_menu_bar(label),
            "「{label}」が表示されている"
        );
    }
    assert!(!fixture.has_label("一時停止"));
}

#[test]
fn u2_the_toolbar_is_always_shown() {
    // f021: 「表示」メニューに「トランスポート」の項目はなく、再生コントローラーと再生位置は常に表示される
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au2", &fake, None);
    assert!(fixture.has_label_outside_menu_bar("再生"));

    fixture.click_label("表示");
    assert!(!fixture.has_label("トランスポート"));
    assert!(fixture.has_label_outside_menu_bar("再生"));
    assert!(fixture.has_label("0:00.000"));
}

#[test]
fn u3_the_audio_settings_window_shows_the_three_items() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au3", &fake, None);
    assert!(!fixture.has_label("出力デバイス"));

    fixture.open_audio_settings();
    for label in ["出力デバイス", "サンプルレート", "バッファサイズ"] {
        assert!(fixture.has_label(label), "「{label}」が表示されている");
    }
    assert_eq!(
        fixture.combo_text("出力デバイス").as_deref(),
        Some("システムの既定のデバイス")
    );
    assert_eq!(
        fixture.combo_text("サンプルレート").as_deref(),
        Some("ボーカル音源に合わせる")
    );
    assert_eq!(
        fixture.combo_text("バッファサイズ").as_deref(),
        Some("デバイスの既定値")
    );
}

// ---- U4: 見つからないデバイス ----

fn missing_device_fixture(label: &str, fake: &FakeOutput) -> Fixture {
    // S2: S1 の `settings.json` があり、デバイスの一覧に `Speakers (Test)` がない
    fake.set_devices(vec![device(
        "Speakers B",
        true,
        &[44100, 48000],
        Some((64, 2048)),
    )]);
    Fixture::with_audio(label, fake, Some(S1_JSON))
}

#[test]
fn u4_a_missing_saved_device_is_listed_first_and_disappears_when_another_is_chosen() {
    let fake = FakeOutput::new(vec![]);
    let mut fixture = missing_device_fixture("au4a", &fake);
    fixture.open_audio_settings();
    assert_eq!(
        fixture.combo_text("出力デバイス").as_deref(),
        Some("Speakers (Test) (見つかりません)")
    );
    let choices = fixture.combo_choices("出力デバイス");
    assert_eq!(
        choices.first().map(String::as_str),
        Some("Speakers (Test) (見つかりません)"),
        "{choices:?}"
    );

    fixture.choose("出力デバイス", "システムの既定のデバイス");
    let choices = fixture.combo_choices("出力デバイス");
    assert!(
        !choices.iter().any(|text| text.contains("見つかりません")),
        "{choices:?}"
    );
    assert_eq!(fixture.audio_settings().device, DeviceChoice::SystemDefault);
    assert_eq!(
        fixture.saved_settings(),
        compact(
            r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 10, "separation_model": "distilled"}"#
        )
    );
}

#[test]
fn u4_a_saved_device_that_reappears_in_the_list_is_selected() {
    let fake = FakeOutput::new(vec![]);
    let mut fixture = missing_device_fixture("au4b", &fake);
    // デバイスの一覧に `Speakers (Test)` を加えてから「設定」>「オーディオ設定」を開く
    fake.set_devices(vec![
        device("Speakers B", true, &[44100, 48000], Some((64, 2048))),
        speakers(),
    ]);
    fixture.open_audio_settings();
    assert_eq!(
        fixture.combo_text("出力デバイス").as_deref(),
        Some("Speakers (Test)")
    );
    let choices = fixture.combo_choices("出力デバイス");
    assert!(
        !choices.iter().any(|text| text.contains("見つかりません")),
        "{choices:?}"
    );
    assert!(
        choices.iter().any(|text| text == "Speakers (Test)"),
        "{choices:?}"
    );
}

// ---- U5: 再生位置の表示 ----

#[test]
fn u5_the_position_is_rounded_to_milliseconds_with_halves_away_from_zero() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au5", &fake, None);
    let samples = vec![16384i16; 3_360_000];
    let path = fixture
        .tmp
        .write("long.wav", &wav_pcm16(1, 48000, &samples));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs_and_reopen();
    let cases = [
        (23, "0:00.000"),
        (24, "0:00.001"),
        (2_879_975, "0:59.999"),
        (2_879_976, "1:00.000"),
    ];
    for (frames, expected) in cases {
        fixture.session_mut().seek(Seconds(frames as f64 / 48000.0));
        fixture.harness.run();
        assert_eq!(fixture.session().playhead_frames(), frames);
        assert!(
            fixture.has_label(expected),
            "{frames} フレームの表示は {expected}"
        );
    }
}

// ---- U6: 描画の要求と再生の開始位置の初期値 ----

#[test]
fn u6_a_repaint_with_zero_delay_is_requested_while_playing_and_not_otherwise() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au6a", &fake, None);
    fixture.load_numbered("カラオケ音源");
    assert_not_polling_fast(&fixture);

    fixture.press("再生");
    fixture.settle();
    assert!(fixture.session().is_playing());
    fixture.harness.step();
    assert_eq!(
        fixture.app().requested_repaint_after(),
        Some(Duration::ZERO)
    );

    // 止めると、間隔 0 の要求をやめる
    fixture.press("停止");
    fixture.harness.run();
    assert_not_polling_fast(&fixture);
}

/// f003 の U14 と同じ形: 次の描画を要求しないか、要求した間隔が 100 ms より長い。
fn assert_not_polling_fast(fixture: &Fixture) {
    let interval = fixture.app().requested_repaint_after();
    assert!(
        interval.is_none_or(|d| d > Duration::from_millis(100)),
        "再生中でも実行中のジョブもない: {interval:?}"
    );
}

#[test]
fn u6_while_idle_a_slow_repaint_is_requested_so_that_audio_results_reach_the_screen() {
    // 停止中も 250 ms ごとに描画し、デバイスのエラー (E7、RT6 (d))、開き直しの結果、フォールバックの文、
    // 保存の失敗の文、デバイスの一覧の取り直しの結果が、次の入力を待たずに画面に出る
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au6c", &fake, None);
    fixture.harness.step();
    assert_eq!(
        fixture.app().requested_repaint_after(),
        Some(Duration::from_millis(250))
    );
    // 設定を選んだ後も、停止中の間隔のまま
    fixture.open_audio_settings();
    fixture.choose("バッファサイズ", "512");
    fixture.harness.step();
    assert_eq!(
        fixture.app().requested_repaint_after(),
        Some(Duration::from_millis(250))
    );
}

#[test]
fn u6_the_initial_play_start_is_zero() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au6b", &fake, None);
    fixture.session_mut().seek(Seconds(0.5));
    fixture.harness.run();
    assert_eq!(fixture.session().playhead_frames(), 24000);
    fixture.press("停止");
    assert_eq!(fixture.session().playhead_frames(), 0);
}

// ---- U7: ウィンドウはモーダルでなく、閉じても設定は変わらない ----

#[test]
fn u7_the_window_is_not_modal_closes_with_the_button_and_opens_only_once() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au7", &fake, None);
    fixture.open_audio_settings();
    fixture.choose("バッファサイズ", "512");
    assert_eq!(fixture.audio_settings().buffer, BufferChoice::Fixed(512));

    // ウィンドウを開いたまま「表示」>「トラック一覧」のチェックを外せる
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().track_list_width(), 0.0);
    assert!(fixture.has_label("バッファサイズ"));

    // 閉じるボタン (×)。 閉じても設定は変わらない
    fixture.press("Close window");
    assert!(!fixture.has_label("バッファサイズ"));
    assert_eq!(fixture.audio_settings().buffer, BufferChoice::Fixed(512));

    // 2 回選んでも、ウィンドウは 1 つ
    fixture.pick_menu("設定", "オーディオ設定…");
    fixture.pick_menu("設定", "オーディオ設定…");
    assert_eq!(fixture.audio_settings_windows(), 1);
}

// ---- U8・U9: 対応していない値の表示 ----

fn narrow_device_output() -> FakeOutput {
    // D8: バッファサイズの範囲が 128〜2048 で、固定 48000 Hz に対応する
    FakeOutput::new(vec![device(
        "Speakers (Test)",
        true,
        &[48000],
        Some((128, 2048)),
    )])
}

#[test]
fn u8_an_unsupported_buffer_size_is_listed_first_and_disappears_when_another_is_chosen() {
    let fake = narrow_device_output();
    let json = r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 4096}"#;
    let mut fixture = Fixture::with_audio("au8", &fake, Some(json));
    fixture.open_audio_settings();
    assert_eq!(
        fixture.combo_text("バッファサイズ").as_deref(),
        Some("4096 (対応していません)")
    );
    let choices = fixture.combo_choices("バッファサイズ");
    assert_eq!(
        choices.first().map(String::as_str),
        Some("4096 (対応していません)"),
        "{choices:?}"
    );

    fixture.choose("バッファサイズ", "1024");
    let choices = fixture.combo_choices("バッファサイズ");
    assert!(
        !choices.iter().any(|text| text.contains("対応していません")),
        "{choices:?}"
    );
    assert_eq!(
        fixture.saved_settings(),
        compact(
            r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 1024, "cache_limit_gb": 10, "separation_model": "distilled"}"#
        )
    );
}

#[test]
fn u9_an_unsupported_sample_rate_is_kept_until_the_user_chooses_that_item() {
    let json = r#"{"output_device": null, "sample_rate": 96000, "buffer_size": "device_default"}"#;
    // 1 つ目: サンプルレートで 48000 Hz を選ぶ
    {
        let fake = FakeOutput::new(vec![device(
            "Speakers (Test)",
            true,
            &[48000],
            Some((64, 2048)),
        )]);
        let mut fixture = Fixture::with_audio("au9a", &fake, Some(json));
        fixture.open_audio_settings();
        assert_eq!(
            fixture.combo_text("サンプルレート").as_deref(),
            Some("96000 Hz (対応していません)")
        );
        let choices = fixture.combo_choices("サンプルレート");
        assert_eq!(
            choices.first().map(String::as_str),
            Some("96000 Hz (対応していません)"),
            "{choices:?}"
        );
        fixture.choose("サンプルレート", "48000 Hz");
        let choices = fixture.combo_choices("サンプルレート");
        assert!(
            !choices.iter().any(|text| text.contains("対応していません")),
            "{choices:?}"
        );
        assert_eq!(fixture.audio_settings().rate, RateChoice::Fixed(48000));
        assert_eq!(
            fixture.saved_settings(),
            compact(
                r#"{"output_device": null, "sample_rate": 48000, "buffer_size": "device_default", "cache_limit_gb": 10, "separation_model": "distilled"}"#
            )
        );
    }
    // 2 つ目: 別の項目 (バッファサイズ) を選んでも、サンプルレートは 96000 のまま
    {
        let fake = FakeOutput::new(vec![device(
            "Speakers (Test)",
            true,
            &[48000],
            Some((64, 2048)),
        )]);
        let mut fixture = Fixture::with_audio("au9b", &fake, Some(json));
        fixture.open_audio_settings();
        fixture.choose("バッファサイズ", "512");
        assert_eq!(fixture.audio_settings().rate, RateChoice::Fixed(96000));
        assert_eq!(
            fixture.saved_settings(),
            compact(
                r#"{"output_device": null, "sample_rate": 96000, "buffer_size": 512, "cache_limit_gb": 10, "separation_model": "distilled"}"#
            )
        );
    }
}

// ---- U10 の補足: トランスポートの操作がセッションに届く ----

#[test]
fn the_transport_buttons_play_pause_and_stop_the_session() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au-t1", &fake, None);
    fixture.load_numbered("カラオケ音源");

    fixture.press("再生");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.harness.run_steps(2);
    assert_eq!(fixture.session().playhead_frames(), 1024);
    assert!(
        fixture.has_label("0:00.021"),
        "1024 フレーム = 21.333 ミリ秒"
    );

    fixture.press("一時停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 1024);

    // 再生を押すと、停めた位置から再開し、「停止」はその位置 (再生の開始位置) に戻る
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024)[0], 0.0156402587890625);
    fixture.harness.run_steps(2);
    fixture.press("停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 1024);
}

// ---- f081: 有限でないサンプルは再生に出ない ----

#[test]
fn z5_playing_a_source_with_non_finite_samples_outputs_only_finite_values() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au-z5", &fake, None);
    // 番号付きの信号のフレーム 0・1・2 を、静かな NaN・+∞・-∞ にする
    let mut samples: Vec<f32> = (0..48000).map(|i| (i + 1) as f32 / 65536.0).collect();
    samples[0] = f32::from_bits(0x7FC0_0000);
    samples[1] = f32::from_bits(0x7F80_0000);
    samples[2] = f32::from_bits(0xFF80_0000);
    let path = fixture
        .tmp
        .write("non-finite.wav", &wav_f32(1, 48000, &samples));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs_and_reopen();

    fixture.press("再生");
    fixture.settle();
    let mut output = Vec::new();
    for _ in 0..4 {
        let block = fake.callback(256);
        assert!(block.is_some(), "ストリームが開いている");
        output.extend(block.unwrap_or_default());
    }

    assert_eq!(output.len(), 4 * 256 * 2);
    assert!(
        output.iter().all(|sample| sample.is_finite()),
        "出力の全サンプル (両チャンネル) が有限"
    );
    let left: Vec<f32> = output.chunks(2).map(|frame| frame[0]).collect();
    assert_eq!(left[..3], [0.0, 0.0, 0.0]);
    assert_eq!(left[3], 0.00006103515625);

    // モノラルの音源は左右に同じ値を写し (既定の音量 0 dB・パン 0 でゲインは 1.0)、音源と出力はどちらも
    // 48000 Hz なので、出力は元の音 (有限でない値を 0 にしたもの) とビット単位で同じになる
    let right: Vec<f32> = output.chunks(2).map(|frame| frame[1]).collect();
    let expected_bits: Vec<u32> = samples[..4 * 256]
        .iter()
        .map(|sample| if sample.is_finite() { *sample } else { 0.0 }.to_bits())
        .collect();
    for (name, channel) in [("左", &left), ("右", &right)] {
        assert_eq!(
            channel.len(),
            expected_bits.len(),
            "{name}チャンネルのフレーム数"
        );
        let first_mismatch = channel
            .iter()
            .zip(&expected_bits)
            .position(|(sample, expected)| sample.to_bits() != *expected);
        assert_eq!(
            first_mismatch, None,
            "{name}チャンネルの全フレームが元の音と同じ (最初に違うフレーム)"
        );
    }
}

#[test]
fn the_loop_button_switches_looping() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au-t2", &fake, None);
    assert!(!fixture.session().is_looping());
    fixture.click_button("ループ再生");
    assert!(fixture.session().is_looping());
    fixture.click_button("ループ再生");
    assert!(!fixture.session().is_looping());
}

#[test]
fn a_ruler_drag_selection_is_what_play_starts_from() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au-t3", &fake, None);
    fixture.load_numbered("カラオケ音源");
    // 100 px/s で x = 50〜75 は 0.5〜0.75 秒 (フレーム 24000〜36000)
    fixture.drag_ruler(50.0, 75.0);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.5), Seconds(0.75)))
    );
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1)[0], 0.3662261962890625);
}

#[test]
fn clicking_the_ruler_while_playing_seeks_and_clears_the_selection() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au-t4", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.click_ruler(50.0);
    // クリックした 0.5 秒 (フレーム 24000) から続ける
    assert_eq!(read_left(&fake, 256)[0], 0.3662261962890625);
    assert!(fixture.session().is_playing());
    assert_eq!(fixture.app().selection(), None);
}

#[test]
fn clicking_the_ruler_drops_the_selection_that_the_next_play_would_use() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("au-t5", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.drag_ruler(50.0, 75.0);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.5), Seconds(0.75)))
    );
    // 0.1 秒 (x = 10) をクリックすると範囲選択は消え、再生はクリックした位置 (フレーム 4800) から始まる
    fixture.click_ruler(10.0);
    assert_eq!(fixture.app().selection(), None);
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1)[0], 0.0732574462890625);
}

#[test]
fn the_status_lists_the_sample_rate_sentence_above_the_buffer_size_sentence() {
    // D23: 対応 {48000}、バッファサイズの範囲 128〜2048 の偽のデバイスで、44100 Hz と 64 を保存した設定で起動する
    let fake = FakeOutput::new(vec![device(
        "Speakers (Test)",
        true,
        &[48000],
        Some((128, 2048)),
    )]);
    let json = r#"{"output_device": null, "sample_rate": 44100, "buffer_size": 64}"#;
    let fixture = Fixture::with_audio("ad23", &fake, Some(json));
    let rate = "出力デバイスが 44100 Hz に対応していないため、出力デバイスの既定のサンプルレート (48000 Hz) で再生しています。";
    let buffer =
        "出力デバイスがバッファサイズ 64 に対応していないため、デバイスの既定値で再生しています。";
    let top_of = |text: &str| {
        let node = fixture.harness.query_by_label(text);
        assert!(node.is_some(), "「{text}」が表示されている");
        node.and_then(|node| node.accesskit_node().bounding_box())
            .map_or(f64::NAN, |bounds| bounds.y0)
    };
    let (rate_top, buffer_top) = (top_of(rate), top_of(buffer));
    assert!(
        rate_top < buffer_top,
        "サンプルレートの文 ({rate_top}) がバッファサイズの文 ({buffer_top}) の上にある"
    );
}

// ---- E1〜E9: 出力デバイスのエラー ----

#[test]
fn e1_a_device_that_cannot_be_opened_shows_the_error_and_play_tries_again() {
    let fake = broken_device_output();
    let mut fixture = Fixture::with_audio("ae1", &fake, None);
    // 起動時
    assert_eq!(fixture.error_messages(), [E1_MESSAGE]);
    assert!(fixture.has_label(E1_MESSAGE));
    assert_no_fallback_sentence(&fixture);
    assert_eq!(fixture.session().output_open_attempts(), 1);

    // 1 回目の「再生」
    let path = fixture
        .tmp
        .write("a.wav", &wav_pcm16(1, 44100, &[0, 16384]));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs_and_reopen();
    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 2);
    assert_eq!(fixture.error_messages(), [E1_MESSAGE, E1_MESSAGE]);
    assert_eq!(fixture.label_count(E1_MESSAGE), 2);
    assert!(!fixture.session().is_playing());
    assert_no_fallback_sentence(&fixture);

    // デバイスを開けるようにして、2 回目の「再生」
    fake.set_open_fails(false);
    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 3);
    assert!(fixture.session().is_playing());
    assert_sentence_shown(&fixture, NO_COVER_VOCAL_NOTICE);
}

#[test]
fn e2_a_device_error_while_playing_stops_playback_and_the_next_play_reopens() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("ae2", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.press("再生");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert_eq!(fixture.session().output_open_attempts(), 1);

    assert!(fake.report_error());
    fixture.harness.run_steps(3);
    assert!(!fixture.session().is_playing());
    assert!(!fixture.session().output_open());
    let messages = fixture.error_messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("出力デバイス「Speakers (Test)」を使えません。"),
        "{messages:?}"
    );

    // トラックの読み込みができる
    let other = fixture.tmp.write("b.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &other);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 2);

    // 「再生」で開き直す
    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 2);
    assert!(fixture.session().is_playing());
}

#[test]
fn e3_changing_the_audio_settings_tries_to_open_again() {
    let fake = broken_device_output();
    let mut fixture = Fixture::with_audio("ae3", &fake, None);
    assert_eq!(fixture.session().output_open_attempts(), 1);
    fixture.open_audio_settings();
    fixture.choose("バッファサイズ", "512");
    assert_eq!(fixture.session().output_open_attempts(), 2);
}

#[test]
fn e4_the_rate_follows_the_cover_vocal_without_trying_to_open_a_closed_stream() {
    let fake = FakeOutput::new(vec![device(
        "Broken Device",
        true,
        &[44100, 48000],
        Some((64, 2048)),
    )]);
    fake.set_open_fails(true);
    let mut fixture = Fixture::with_audio("ae4", &fake, None);
    assert_eq!(fixture.session().output_open_attempts(), 1);
    assert_eq!(fixture.session().output_rate(), 48000);

    let first = fixture
        .tmp
        .write("a.wav", &wav_pcm16(1, 44100, &[0, 16384]));
    fixture.start_load("歌ってみたボーカル", &first);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.session().output_rate(), 44100);
    assert_eq!(fixture.session().output_open_attempts(), 1);
    assert_eq!(fixture.error_messages(), [E1_MESSAGE]);
    assert_no_fallback_sentence(&fixture);

    let second = fixture
        .tmp
        .write("b.wav", &wav_pcm16(1, 48000, &[0, 16384]));
    fixture.start_load("歌ってみたボーカル", &second);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.session().output_open_attempts(), 1);
    assert_eq!(fixture.error_messages(), [E1_MESSAGE]);
    assert_no_fallback_sentence(&fixture);
}

#[test]
fn e5_the_position_is_kept_in_the_closed_stream_rate_and_play_resumes_from_it() {
    let fake = broken_device_output();
    let mut fixture = Fixture::with_audio("ae5", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.click_ruler(50.0);
    assert_eq!(fixture.session().playhead_frames(), 24000);
    assert!(fixture.has_label("0:00.500"));

    fake.set_open_fails(false);
    fixture.press("再生");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert_eq!(read_left(&fake, 256)[0], 0.3662261962890625);
}

#[test]
fn e6_no_output_device_shows_its_own_sentence() {
    let fake = FakeOutput::new(vec![]);
    let mut fixture = Fixture::with_audio("ae6", &fake, None);
    let path = fixture.tmp.write("a.wav", &wav_pcm16(1, 44100, &[0; 100]));
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    fixture.click_ruler(50.0);

    let sentence = "出力デバイスが見つかりません。デバイスの接続を確かめてください。";
    assert_eq!(fixture.error_messages(), [sentence]);
    assert!(
        fixture
            .harness
            .query_by_label_contains("出力デバイス「")
            .is_none()
    );
    assert_eq!(fixture.session().playhead_frames(), 24000);
    assert!(fixture.has_label("0:00.500"));
}

#[test]
fn e7_a_device_error_while_stopped_keeps_the_position() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("ae7", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.session_mut().seek(Seconds(1024.0 / 48000.0));
    fixture.harness.run();
    assert_eq!(fixture.session().playhead_frames(), 1024);

    assert!(fake.report_error());
    fixture.harness.run_steps(3);
    let sentence = "出力デバイス「Speakers (Test)」を使えません。デバイスの接続を確かめるか、オーディオ設定で別のデバイスを選んでください。";
    assert_eq!(fixture.error_messages(), [sentence]);
    assert!(!fixture.session().output_open());
    assert_eq!(fixture.session().playhead_frames(), 1024);

    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 2);
    assert!(fixture.session().is_playing());
}

#[test]
fn e8_play_that_cannot_start_does_not_try_to_open_the_stream() {
    let fake = broken_device_output();
    let mut fixture = Fixture::with_audio("ae8", &fake, None);
    assert_eq!(fixture.session().output_open_attempts(), 1);

    // (a) トラックがない
    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 1);
    assert_eq!(fixture.error_messages(), [E1_MESSAGE]);

    // (b) 範囲選択 1.0〜2.0 秒 (始点が終端 48000 と等しい)
    fixture.load_numbered("カラオケ音源");
    fixture.drag_ruler(100.0, 200.0);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(1.0), Seconds(2.0)))
    );
    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 1);
    assert_eq!(fixture.error_messages(), [E1_MESSAGE]);

    // (c) 範囲選択 0.5〜0.50001 秒 (フレーム番号にすると a = b = 24000)
    fixture
        .session_mut()
        .set_selection(Some((Seconds(0.5), Seconds(0.50001))));
    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 1);
    assert_eq!(fixture.error_messages(), [E1_MESSAGE]);

    // (d) 範囲選択を消して「再生」すると、開き直しを試みる
    // x = 0 はトラック一覧の境界の線の上で、押しは境界だけのものになる (f183)。 時間ルーラーは境界のすぐ外側で押す
    fixture.click_ruler(1.0);
    assert_eq!(fixture.app().selection(), None);
    fixture.press("再生");
    fixture.settle();
    assert_eq!(fixture.session().output_open_attempts(), 2);
}

#[test]
fn e9_a_device_that_does_not_open_with_two_channels_shows_the_error() {
    let fake = FakeOutput::new(vec![device(
        "Mono Device",
        true,
        &[48000],
        Some((64, 2048)),
    )]);
    fake.set_channels(1);
    let fixture = Fixture::with_audio("ae9", &fake, None);
    assert_eq!(
        fixture.error_messages(),
        [
            "出力デバイス「Mono Device」を使えません。デバイスの接続を確かめるか、オーディオ設定で別のデバイスを選んでください。"
        ]
    );
    assert!(!fixture.session().output_open());
}

// ---- D19・RT6: 再生中の異常 ----

#[test]
fn d19_a_failed_reopen_while_playing_stops_playback_and_keeps_the_position() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("ad19", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.harness.run_steps(2);
    let before = fixture.session().playhead_frames();
    assert_eq!(before, 1024);

    fake.set_open_fails(true);
    fixture
        .session_mut()
        .set_buffer_size(BufferChoice::Fixed(512));
    fixture.settle();
    assert!(!fixture.session().is_playing());
    assert!(!fixture.session().output_open());
    let messages = fixture.error_messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("出力デバイス「Speakers (Test)」を使えません。"),
        "{messages:?}"
    );
    assert_eq!(fixture.session().playhead_frames(), before);
}

fn assert_unusable_after_callback_fault(label: &str, play: bool, fault: impl Fn(&FakeOutput)) {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio(label, &fake, None);
    fixture.load_numbered("カラオケ音源");
    if play {
        fixture.press("再生");
        fixture.settle();
        assert!(fixture.session().is_playing());
    }
    fault(&fake);
    fixture.harness.run_steps(3);
    assert!(!fixture.session().is_playing());
    assert!(!fixture.session().output_open());
    let messages = fixture.error_messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("出力デバイス「Speakers (Test)」を使えません。"),
        "{messages:?}"
    );
    assert!(fixture.has_label(&messages[0]));
}

#[test]
fn rt6_a_callback_with_one_channel_while_playing_stops_playback_and_shows_the_error() {
    assert_unusable_after_callback_fault("art6a", true, |fake| {
        let out = fake.callback_with_channels(256, 1);
        assert!(out.is_some_and(|out| out.iter().all(|sample| *sample == 0.0)));
    });
}

#[test]
fn rt6_a_callback_of_16385_frames_while_playing_stops_playback_and_shows_the_error() {
    assert_unusable_after_callback_fault("art6b", true, |fake| {
        let out = fake.callback(16385);
        assert!(out.is_some_and(|out| out.iter().all(|sample| *sample == 0.0)));
    });
}

#[test]
fn rt6_a_callback_with_one_channel_while_stopped_shows_the_error_and_keeps_position_zero() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("art6d", &fake, None);
    fixture.load_numbered("カラオケ音源");
    assert!(fake.callback_with_channels(256, 1).is_some());
    fixture.harness.run_steps(3);
    assert!(!fixture.session().output_open());
    assert_eq!(fixture.session().playhead_frames(), 0);
    let messages = fixture.error_messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("出力デバイス「Speakers (Test)」を使えません。"),
        "{messages:?}"
    );
}

// ---- S2〜S6: ステータス表示の文 ----

#[test]
fn s2_a_missing_saved_device_is_shown_in_the_status() {
    let fake = FakeOutput::new(vec![]);
    let fixture = missing_device_fixture("as2", &fake);
    assert_sentence_shown(&fixture, MISSING_DEVICE_NOTICE);
}

#[test]
fn s3_without_settings_the_defaults_are_used_and_the_cover_vocal_notice_is_shown() {
    let fake = FakeOutput::new(vec![speakers()]);
    let fixture = Fixture::with_audio("as3", &fake, None);
    assert_eq!(fixture.audio_settings(), AudioSettings::default());
    assert_sentence_shown(&fixture, NO_COVER_VOCAL_NOTICE);
    assert!(!fixture.has_label(UNREADABLE_NOTICE));
    assert!(!fixture.has_label(MISSING_DEVICE_NOTICE));
}

#[test]
fn s4_an_unreadable_settings_file_is_shown_in_the_status() {
    let fake = FakeOutput::new(vec![speakers()]);
    let fixture = Fixture::with_audio("as4", &fake, Some("{"));
    assert_eq!(fixture.audio_settings(), AudioSettings::default());
    assert_sentence_shown(&fixture, UNREADABLE_NOTICE);
    assert_sentence_shown(&fixture, NO_COVER_VOCAL_NOTICE);
}

#[test]
fn s5_a_settings_file_that_cannot_be_written_is_reported_and_clears_after_a_write() {
    let fake = FakeOutput::new(vec![speakers()]);
    let fs = Arc::new(FailingDirFs::default());
    fs.fail.store(true, Ordering::SeqCst);
    let for_config = Arc::clone(&fs);
    let output = fake.clone();
    let mut fixture = Fixture::with_config("as5", move |config, _| {
        config.output = Arc::new(output);
        config.settings_fs = for_config;
    });
    fixture.open_audio_settings();
    fixture.choose("バッファサイズ", "512");
    assert_eq!(fixture.audio_settings().buffer, BufferChoice::Fixed(512));
    assert_eq!(
        fake.open_requests().last().map(|r| r.buffer),
        Some(Some(512))
    );
    let folder = format!("{}\\", fixture.settings_dir().display());
    let sentence = format!(
        "オーディオ設定を保存できませんでした。フォルダ「{folder}」に書き込めるかを確かめてください。今回選んだ設定は、次回の起動時には使われません。"
    );
    assert_sentence_shown(&fixture, &sentence);

    fs.fail.store(false, Ordering::SeqCst);
    fixture.choose("バッファサイズ", "256");
    assert_eq!(
        fixture.saved_settings(),
        compact(
            r#"{"output_device": null, "sample_rate": "match_cover_vocal", "buffer_size": 256, "cache_limit_gb": 10, "separation_model": "distilled"}"#
        )
    );
    assert!(!fixture.has_label(&sentence));
    let leftovers: Vec<_> = std::fs::read_dir(fixture.settings_dir())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn s6_choosing_a_setting_clears_the_startup_read_notices() {
    // (a) S2 の状態で、バッファサイズ 256 を選ぶ
    {
        let fake = FakeOutput::new(vec![]);
        let mut fixture = missing_device_fixture("as6a", &fake);
        assert_sentence_shown(&fixture, MISSING_DEVICE_NOTICE);
        fixture.open_audio_settings();
        fixture.choose("バッファサイズ", "256");
        assert!(!fixture.has_label(MISSING_DEVICE_NOTICE));
        assert_eq!(
            fixture.saved_settings(),
            compact(
                r#"{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 256, "cache_limit_gb": 10, "separation_model": "distilled"}"#
            )
        );
    }
    // (b) S4 の状態で、バッファサイズ 512 を選ぶ
    {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = Fixture::with_audio("as6b", &fake, Some("{"));
        assert_sentence_shown(&fixture, UNREADABLE_NOTICE);
        fixture.open_audio_settings();
        fixture.choose("バッファサイズ", "512");
        assert!(!fixture.has_label(UNREADABLE_NOTICE));
    }
}
