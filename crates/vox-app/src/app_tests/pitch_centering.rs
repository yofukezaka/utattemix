//! ボーカル編集の縦位置を、ステータス表示が 1 行 (プロジェクト名の行だけ) のときの高さで合わせることの画面のテスト
//! (feature doc f175 の `## 検証項目`)。
//!
//! 共通の場面は、保存されていた出力デバイスが見つからない知らせが出ている状態の歌ってみたボーカル (48000 Hz、10 秒) で、
//! 音符は A (6000 セント) と B (6100 セント)。 中央値は 6050 セント。 下段は 352.5 px で、上段の元の高さは決まっている。
//! 知らせは、オーディオ設定を変えると消える。 バッファサイズ 4096 は偽のデバイスが対応しないので、別の知らせになる。

use vox_core::{BufferChoice, Cents, FakeOutput};
use vox_testkit::wav_pcm16;

use super::audio::device;
use super::vocal_editor::{RATE, frames_with_loudness, note_a, note_b};
use super::*;

/// 画面の位置を比べる許容誤差 (px)。 パネルの矩形が 1/32 px に丸められるのが、上端と下端の 2 か所で効く。
const PX_TOLERANCE: f64 = 0.0625;

/// 音符 A・B の中央値 (セント)。
const MEDIAN_CENTS: f64 = 6050.0;

/// 保存されている設定。 `Speakers (Test)` は偽のデバイスの一覧にない。
const MISSING_DEVICE_SETTINGS: &str =
    r#"{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512}"#;
const MISSING_DEVICE_NOTICE: &str = "保存されていた出力デバイス「Speakers (Test)」が見つからないため、システムの既定のデバイスを使います。";
const BUFFER_NOTICE: &str =
    "出力デバイスがバッファサイズ 4096 に対応していないため、デバイスの既定値で再生しています。";

impl Fixture {
    /// 保存されていた出力デバイスが見つからない知らせが出ている共通の場面。 読み込みのジョブは割合 0.5 で止まる。
    fn centering_scene(label: &str) -> Fixture {
        let fake = FakeOutput::new(vec![device(
            "Speakers B",
            true,
            &[44100, 48000],
            Some((64, 2048)),
        )]);
        let (hook, stops) = stopping_hook();
        let mut fixture = Fixture::with_config(label, move |config, _| {
            config.output = Arc::new(fake);
            config.observer_hook = Some(hook);
            std::fs::create_dir_all(&config.settings_dir).unwrap();
            std::fs::write(
                config.settings_dir.join("settings.json"),
                MISSING_DEVICE_SETTINGS,
            )
            .unwrap();
        });
        fixture.stops = stops;
        let samples = vec![1000i16; RATE as usize * 10];
        let path = fixture
            .tmp
            .write("cover.wav", &wav_pcm16(1, RATE, &samples));
        fixture.start_load("歌ってみたボーカル", &path);
        fixture.stop(0).release();
        fixture.wait_jobs_and_reopen();
        fixture.set_lower_height_for_scene();
        fixture.calibrate_default(Some(1000.0));
        fixture.install_analysis(
            vec![note_a(), note_b()],
            Some(frames_with_loudness(|_| -30.0)),
        );
        assert!(fixture.has_label(MISSING_DEVICE_NOTICE), "場面の知らせ");
        fixture
    }

    fn scroll(&self) -> f64 {
        self.app().vocal_editor().axis.scroll_px()
    }

    /// 音高 `cents` の、音符の領域の上端からの y。
    fn centered_y(&self, cents: f64) -> f64 {
        self.app().vocal_editor().axis.cents_to_y(Cents(cents))
    }

    fn note_area_height(&self) -> f64 {
        f64::from(self.vocal_area().height())
    }

    fn lower_height_now(&self) -> f64 {
        f64::from(must(self.app().layout().lower, "lower").height())
    }

    fn status_height(&self) -> f64 {
        f64::from(must(self.app().layout().status, "status").height())
    }

    /// `cents` が音符の領域の中央にある。
    #[track_caller]
    fn assert_centered(&self, cents: f64, what: &str) {
        let y = self.centered_y(cents);
        let middle = self.note_area_height() / 2.0;
        assert!(
            (y - middle).abs() <= PX_TOLERANCE,
            "{what}: {cents} セントの y {y}、音符の領域の中央 {middle}"
        );
    }

    /// 次の描画で合わせ直すようにする。
    fn request_recenter(&mut self) {
        self.harness
            .state_mut()
            .vocal_editor_mut()
            .request_recenter();
    }

    /// 合わせ直して、落ち着くまで描く。 縦の表示位置を返す。
    fn recenter(&mut self) -> f64 {
        self.request_recenter();
        self.harness.run();
        self.scroll()
    }

    /// バッファサイズを選んで、結果が画面に落ち着くまで描く。
    fn choose_buffer(&mut self, buffer: BufferChoice) {
        self.session_mut().set_buffer_size(buffer);
        self.settle();
        self.harness.run();
    }

    /// バッファサイズを選び、その結果を最初に描くフレームで合わせ直す (配置はまだ前の高さのまま)。 そのフレームで
    /// 合わせた後、落ち着くまで描いた縦の表示位置を返す。
    fn recenter_in_the_frame_of_choosing(&mut self, buffer: BufferChoice, what: &str) -> f64 {
        let lower_before = self.lower_height_now();
        self.session_mut().set_buffer_size(buffer);
        self.session_mut().wait_audio_idle();
        self.request_recenter();
        self.harness.step();
        assert_eq!(
            self.lower_height_now(),
            lower_before,
            "{what}: 合わせたフレームの配置は前の高さのまま"
        );
        let scroll = self.scroll();
        self.harness.run();
        assert_ne!(
            self.lower_height_now(),
            lower_before,
            "{what}: 次の描画で下段の高さが変わる"
        );
        assert_eq!(self.scroll(), scroll, "{what}: 落ち着くまで動かない");
        scroll
    }

    /// ウィンドウの幅を `width` にする (高さは変えない)。
    fn set_width(&mut self, width: f32) {
        self.size.x = width;
        self.harness.set_size(self.size);
        self.harness.run();
    }
}

#[test]
fn p3_the_position_does_not_depend_on_the_status_rows_at_the_time() {
    let mut fixture = Fixture::centering_scene("pitch-p3");
    let mut cases = Vec::new();

    // (b) 知らせの行がある
    let notice_status = fixture.status_height();
    cases.push(("(b) 知らせの行", fixture.recenter()));

    // (f) 知らせが折り返す幅
    let width = fixture.size.x;
    let toolbar = must(fixture.app().layout().toolbar, "toolbar").height();
    fixture.set_width(600.0);
    assert!(
        fixture.status_height() > notice_status,
        "知らせが折り返す: {} と {notice_status}",
        fixture.status_height()
    );
    assert_eq!(
        must(fixture.app().layout().toolbar, "toolbar").height(),
        toolbar,
        "幅を変えてもツールバーの高さは同じ"
    );
    cases.push(("(f) 知らせが折り返す", fixture.recenter()));
    fixture.set_width(width);

    // (a) 名前の行だけ。 これを基準にする
    fixture.choose_buffer(BufferChoice::DeviceDefault);
    assert!(!fixture.has_label(MISSING_DEVICE_NOTICE));
    let name_only_status = fixture.status_height();
    assert!(name_only_status < notice_status, "知らせの行がなくなった");
    let baseline = fixture.recenter();
    fixture.assert_centered(MEDIAN_CENTS, "(a) 名前の行だけ");

    // (d) 知らせの行が増えた、その描画
    let added = fixture.recenter_in_the_frame_of_choosing(BufferChoice::Fixed(4096), "(d)");
    assert!(fixture.has_label(BUFFER_NOTICE), "(d) 知らせの行が増えた");
    cases.push(("(d) 行が増えた描画", added));

    // (e) 知らせの行が減った、その描画
    let removed = fixture.recenter_in_the_frame_of_choosing(BufferChoice::DeviceDefault, "(e)");
    assert!(!fixture.has_label(BUFFER_NOTICE), "(e) 知らせの行が減った");
    cases.push(("(e) 行が減った描画", removed));

    // (c) ジョブの行 (「キャンセル」つき) がある
    let path = fixture.tmp.write("karaoke.wav", &l1_wav());
    let index = fixture.stops.lock().unwrap().len();
    fixture.start_load("カラオケ音源", &path);
    fixture.stop(index).wait_arrived();
    fixture.harness.run_steps(3);
    assert!(fixture.has_label("キャンセル"), "(c) ジョブの行がある");
    assert!(fixture.status_height() > name_only_status);
    fixture.request_recenter();
    fixture.harness.run_steps(3);
    cases.push(("(c) ジョブの行", fixture.scroll()));
    fixture.stop(index).release();

    let off: Vec<_> = cases
        .iter()
        .filter(|(_, scroll)| (scroll - baseline).abs() > PX_TOLERANCE)
        .collect();
    assert!(
        off.is_empty(),
        "名前の行だけのときの縦の表示位置 {baseline} と違う: {off:?}"
    );
}

#[test]
fn p5_a_notice_shifts_the_center_by_half_of_the_lost_height() {
    let mut fixture = Fixture::centering_scene("pitch-p5");
    let scroll = fixture.recenter();
    let height_with_notice = fixture.note_area_height();
    let shift = fixture.centered_y(MEDIAN_CENTS) - height_with_notice / 2.0;

    fixture.choose_buffer(BufferChoice::DeviceDefault);
    let height_name_only = fixture.note_area_height();
    let expected = (height_name_only - height_with_notice) / 2.0;
    assert!(expected > 0.0, "知らせの分だけ音符の領域が低かった");
    assert!(
        (shift - expected).abs() <= PX_TOLERANCE,
        "知らせがある間のずれ {shift}、低くなった分の半分 {expected}"
    );
    assert!(
        (fixture.scroll() - scroll).abs() < 1e-6,
        "知らせが消えても動かない: {} と {scroll}",
        fixture.scroll()
    );
    fixture.assert_centered(MEDIAN_CENTS, "知らせが消えた後");
}

#[test]
fn p7_the_loudness_graph_is_excluded_when_shown_and_counted_when_hidden() {
    let mut fixture = Fixture::centering_scene("pitch-p7");
    let mut heights = Vec::new();
    for show_loudness in [true, false] {
        let what = format!("声の大きさ {show_loudness}");
        fixture.harness.state_mut().vocal_editor_mut().show_loudness = show_loudness;
        fixture.choose_buffer(BufferChoice::Fixed(4096));
        assert!(fixture.has_label(BUFFER_NOTICE), "{what}: 知らせがある");
        fixture.recenter();
        fixture.choose_buffer(BufferChoice::DeviceDefault);
        assert!(!fixture.has_label(BUFFER_NOTICE), "{what}: 知らせが消えた");
        fixture.assert_centered(MEDIAN_CENTS, &what);
        heights.push(fixture.note_area_height());
    }
    assert!(
        (heights[1] - heights[0] - 57.0).abs() <= PX_TOLERANCE,
        "欄を隠すと音符の領域が 57 px 高い: {heights:?}"
    );
}
