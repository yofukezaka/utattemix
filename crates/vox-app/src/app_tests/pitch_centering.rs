//! ボーカル編集の縦位置を、ステータス表示が 1 行 (プロジェクト名の行だけ) のときの高さで合わせることの画面のテスト
//! (feature doc f175 の `## 検証項目`)。
//!
//! 合わせ直しが起きたことを確かめるテストは、きっかけの操作の前に縦へスクロールして、縦の表示位置を合わせた後の
//! 位置から離しておく (`scroll_away`)。
//!
//! P3・P5・P7 の共通の場面は、保存されていた出力デバイスが見つからない知らせが出ている状態の歌ってみたボーカル (48000 Hz、10 秒) で、
//! 音符は A (6000 セント) と B (6100 セント)。 中央値は 6050 セント。 下段は 358.5 px で、上段の元の高さは決まっている。
//! 知らせは、オーディオ設定を変えると消える。 バッファサイズ 4096 は偽のデバイスが対応しないので、別の知らせになる。

use vox_core::{BufferChoice, Cents, Command, FakeOutput, Note};
use vox_testkit::{SynthNote, note_sequence, wav_f32, wav_pcm16};

use super::audio::device;
use super::autosave::recovery_scene;
use super::other_vocal_overlay::two_covers_with_first_selected;
use super::vocal_editor::{RATE, frames_with_loudness, note, note_a, note_b};
use super::*;
use crate::lower_pane::LowerTab;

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

/// 音符がないときに中央に来る音高 (C4)。
const C4_CENTS: f64 = 6000.0;
/// 「音符 1 個」の場面の音符の音高。
const SINGLE_NOTE_CENTS: f64 = 7200.0;

/// 縦の拡大率が既定 (19 px) のときの、音域全体の高さ (88 半音)。
const RANGE_HEIGHT: f64 = 1672.0;

/// 中心 `SINGLE_NOTE_CENTS` の音符 1 個。
fn single_note() -> Note {
    note(1, 48000, 48000, SINGLE_NOTE_CENTS, 1.0)
}

/// 音符 0 個と 1 個の場面の、(名前, 音符, 中央に来る音高)。
fn note_cases() -> [(&'static str, Vec<Note>, f64); 2] {
    [
        ("音符 0 個", Vec::new(), C4_CENTS),
        ("音符 1 個", vec![single_note()], SINGLE_NOTE_CENTS),
    ]
}

/// 偽のデバイス (44100 Hz と 48000 Hz、バッファ 64〜2048)。 バッファサイズ 4096 は対応せず、知らせが出る。
fn fake_speakers() -> FakeOutput {
    FakeOutput::new(vec![device(
        "Speakers B",
        true,
        &[44100, 48000],
        Some((64, 2048)),
    )])
}

/// `notes` を持つ歌ってみたボーカルを 1 つ読み込んで `song.voxproj` に保存した画面。 返すのは
/// (画面, 保存先, 名前の行だけのときのステータス表示の高さ)。
pub(super) fn saved_song(label: &str, notes: Vec<Note>) -> (Fixture, std::path::PathBuf, f64) {
    let mut fixture = Fixture::new(label);
    fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
    if !notes.is_empty() {
        fixture.install_analysis(notes, Some(frames_with_loudness(|_| -30.0)));
    }
    let project = fixture.save_as("song");
    let name_only = fixture.status_height();
    (fixture, project, name_only)
}

impl Fixture {
    /// 保存されていた出力デバイスが見つからない知らせが出ている共通の場面。 読み込みのジョブは割合 0.5 で止まる。
    fn centering_scene(label: &str) -> Fixture {
        let fake = fake_speakers();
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

    pub(super) fn scroll(&self) -> f64 {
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

    pub(super) fn status_height(&self) -> f64 {
        f64::from(must(self.app().layout().status, "status").height())
    }

    /// `cents` が音符の領域の中央にある。
    #[track_caller]
    pub(super) fn assert_centered(&self, cents: f64, what: &str) {
        let y = self.centered_y(cents);
        let middle = self.note_area_height() / 2.0;
        assert!(
            (y - middle).abs() <= PX_TOLERANCE,
            "{what}: {cents} セントの y {y}、音符の領域の中央 {middle}"
        );
    }

    /// 縦の表示位置を今の位置から 3 段離す (下端にいれば上へ)。
    pub(super) fn scroll_away(&mut self) {
        let before = self.scroll();
        let axis = &mut self.harness.state_mut().vocal_editor_mut().axis;
        axis.scroll_by_notches(3);
        if axis.scroll_px() == before {
            axis.scroll_by_notches(-3);
        }
    }

    /// 次の描画で合わせ直すようにする。 合わせ直しが起きないと失敗するように、先に縦へスクロールする。
    fn request_recenter(&mut self) {
        self.scroll_away();
        self.harness
            .state_mut()
            .vocal_editor_mut()
            .request_recenter();
    }

    /// 合わせ直して、落ち着くまで描く。 縦の表示位置を返す。
    pub(super) fn recenter(&mut self) -> f64 {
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

    /// 上段と下段を合わせた列の高さ。
    fn column_height(&self) -> f64 {
        f64::from(must(self.app().layout().upper, "upper").height()) + self.lower_height_now()
    }

    /// ウィンドウの高さを変えて、列の高さを `target` にする。
    #[track_caller]
    fn set_column_height(&mut self, target: f64) {
        let delta = target - self.column_height();
        self.change_window_height(delta as f32);
        assert_close(self.column_height(), target, "列の高さ");
    }

    /// ステータス表示がプロジェクトの名前の行だけで、`cents` が音符の領域の中央にある。
    #[track_caller]
    fn assert_settled_center(&self, cents: f64, name_only_status: f64, what: &str) {
        assert_eq!(
            self.status_height(),
            name_only_status,
            "{what}: ステータス表示は名前の行だけ"
        );
        self.assert_centered(cents, what);
    }

    /// 縦の表示位置が `expected` から動かない。
    #[track_caller]
    fn assert_still(&self, expected: f64, what: &str) {
        let scroll = self.scroll();
        assert!(
            (scroll - expected).abs() < 1e-6,
            "{what}: 縦の表示位置が {expected} から {scroll} に動いた"
        );
    }

    /// `frames` 回描画し、各描画で縦の表示位置が `expected` から動かない。
    #[track_caller]
    fn assert_still_for(&mut self, frames: usize, expected: f64, what: &str) {
        for frame in 0..frames {
            self.harness.step();
            self.assert_still(expected, &format!("{what} ({frame} 回目の描画)"));
        }
    }

    /// 知らせの行とジョブの行を増減させ、各描画で縦の表示位置が `expected` から動かないことを確かめる。
    #[track_caller]
    fn assert_still_while_rows_change(&mut self, expected: f64, what: &str) {
        // デバイスの知らせが出ていれば先に消す (バッファサイズの知らせと 1 行どうしで入れ替わり、行数が変わらないため)
        let mut buffers = vec![BufferChoice::Fixed(4096), BufferChoice::DeviceDefault];
        if self.has_label(MISSING_DEVICE_NOTICE) {
            buffers.insert(0, BufferChoice::DeviceDefault);
        }
        for buffer in buffers {
            let status_before = self.status_height();
            self.session_mut().set_buffer_size(buffer);
            self.session_mut().wait_audio_idle();
            self.assert_still_for(4, expected, &format!("{what}: 知らせ {buffer:?}"));
            assert_ne!(
                self.status_height(),
                status_before,
                "{what}: {buffer:?} で知らせの行が増減する"
            );
        }
        let path = self.tmp.write("karaoke.wav", &l1_wav());
        let index = self.stops.lock().unwrap().len();
        let name_only = self.status_height();
        self.start_load("カラオケ音源", &path);
        self.stop(index).wait_arrived();
        self.assert_still(expected, &format!("{what}: ジョブの行"));
        self.assert_still_for(3, expected, &format!("{what}: ジョブの行"));
        assert!(self.status_height() > name_only, "{what}: ジョブの行がある");
        self.stop(index).release();
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session().has_running_jobs() {
            self.harness.step();
            self.assert_still(expected, &format!("{what}: ジョブの終わり"));
            assert!(Instant::now() < deadline, "ジョブが終わらない");
            std::thread::yield_now();
        }
        self.session_mut().wait_audio_idle();
        self.assert_still_for(4, expected, &format!("{what}: ジョブの行がなくなる"));
    }

    /// 高さの変化の後の縦の表示位置が、制限だけをかけた値 (`before` を、今の音符の領域の高さで音域の外が見えない
    /// 範囲にしたもの) である。
    #[track_caller]
    fn assert_only_limited(&self, before: f64, what: &str) {
        let limit = (RANGE_HEIGHT - self.note_area_height()).max(0.0);
        self.assert_still(before.min(limit), what);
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
    fixture.set_width(480.0);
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

// ---- P1・P2: きっかけのある操作の後に中央に来る ----

#[test]
fn p1_opening_a_project_and_a_recent_project_centers_the_median_pitch() {
    for (what, notes, cents) in note_cases() {
        let (mut fixture, project, name_only) = saved_song("pitch-p1-open", notes);
        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();

        fixture.scroll_away();
        fixture.open_dir(&project);
        assert_eq!(fixture.track_count(), 1, "開く {what}");
        fixture.assert_settled_center(cents, name_only, &format!("開く {what}"));

        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();
        fixture.scroll_away();
        fixture.choose_recent("song.voxproj");
        fixture.wait_jobs_and_reopen();
        assert_eq!(fixture.track_count(), 1, "最近使ったプロジェクト {what}");
        fixture.assert_settled_center(cents, name_only, &format!("最近使ったプロジェクト {what}"));
    }
}

#[test]
fn p1_a_new_project_centers_c4_at_the_height_before_the_new_project() {
    for (what, notes, _) in note_cases() {
        let (mut fixture, _project, name_only) = saved_song("pitch-p1-new", notes);
        let height = fixture.note_area_height();
        fixture.scroll_away();
        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 0, "{what}");
        assert!(
            fixture.status_height() > name_only,
            "{what}: 知らせの行が残る"
        );
        let y = fixture.centered_y(C4_CENTS);
        assert!(
            (y - height / 2.0).abs() <= PX_TOLERANCE,
            "{what}: C4 の y {y}、新規の前の音符の領域の中央 {}",
            height / 2.0
        );
    }
}

#[test]
fn p1_recovering_centers_the_median_pitch() {
    // 復旧する音源は 4 サンプルなので、音符もその範囲に置く
    let cases = [
        ("音符 0 個", Vec::new(), C4_CENTS),
        (
            "音符 1 個",
            vec![note(1, 0, 4, SINGLE_NOTE_CENTS, 1.0)],
            SINGLE_NOTE_CENTS,
        ),
    ];
    for (what, notes, cents) in cases {
        let count = notes.len();
        let mut fixture = recovery_scene("pitch-p1-recover", notes);
        assert!(fixture.proposal_shown(), "{what}: 復旧の提案が出る");
        fixture.scroll_away();
        fixture.recover();
        fixture.wait_recovered_and_reopen();
        assert_eq!(fixture.track_count(), 1, "{what}: 復旧した");
        let restored = fixture
            .track_at(0)
            .analysis
            .as_ref()
            .map_or(0, |analysis| analysis.phrases.len());
        assert_eq!(restored, count, "{what}: 解析結果も復旧した");
        fixture.assert_centered(cents, &format!("復旧 {what}"));
    }
}

#[test]
fn p2_loading_audio_centers_c4() {
    let mut fixture = Fixture::new("pitch-p2-load");
    let status_without_track = fixture.status_height();
    fixture.scroll_away();
    fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
    assert!(
        fixture.status_height() < status_without_track,
        "読み込みで知らせの行がなくなる"
    );
    fixture.assert_centered(C4_CENTS, "音声の読み込み");
}

#[test]
fn p2_finishing_an_analysis_centers_the_found_note_and_keeps_c4_when_there_is_none() {
    let voice = note_sequence(
        48000,
        1.0,
        &[SynthNote {
            start: 0.1,
            end: 0.9,
            cents: SINGLE_NOTE_CENTS,
        }],
    );
    for (what, samples, count) in [("音符 0 個", vec![0.0; 48000], 0), ("音符 1 個", voice, 1)]
    {
        let (mut fixture, gate) = Fixture::with_gate("pitch-p2-analyze", false);
        let path = fixture.tmp.write("voice.wav", &wav_f32(1, 48000, &samples));
        fixture.load(&path);
        fixture.choose_notes();
        fixture.wait_started(&gate);
        fixture.harness.run_steps(3);
        assert!(fixture.has_label("キャンセル"), "{what}: ジョブの行がある");
        if count > 0 {
            fixture.scroll_away();
        }
        let before = fixture.scroll();
        gate.release();
        fixture.wait_jobs_and_reopen();
        assert!(!fixture.has_label("キャンセル"), "{what}: ジョブの行がない");
        let centers: Vec<f64> = fixture
            .track_at(0)
            .analysis
            .iter()
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes())
            .map(|note| note.effective_center().0)
            .collect();
        assert_eq!(centers.len(), count, "{what}: 解析した音符の数");
        match centers.first() {
            // 0 個から 1 個になったので合わせ直す
            Some(&center) => fixture.assert_centered(center, what),
            // 0 個のままなので合わせ直さず、読み込みで合わせた C4 のまま
            None => {
                fixture.assert_still(before, what);
                fixture.assert_centered(C4_CENTS, what);
            }
        }
    }
}

#[test]
fn selecting_a_track_in_the_list_keeps_the_position() {
    for (what, notes, _) in note_cases() {
        let mut fixture = Fixture::new("pitch-p2-select");
        fixture.load_wav("a.wav", RATE, RATE as usize * 10);
        fixture.load_wav("b.wav", RATE, RATE as usize * 10);
        fixture.install_analysis_on(
            0,
            vec![note(1, 48000, 48000, 6400.0, 1.0)],
            Some(frames_with_loudness(|_| -30.0)),
        );
        if !notes.is_empty() {
            fixture.install_analysis_on(1, notes, Some(frames_with_loudness(|_| -30.0)));
        }
        fixture.scroll_away();
        let before = fixture.scroll();
        fixture.click_row(1);
        assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
        fixture.assert_still(before, what);
    }
}

#[test]
fn p2_removing_the_target_track_keeps_the_position_and_undoing_it_centers_the_note() {
    for (what, notes, cents) in note_cases() {
        let has_note = !notes.is_empty();
        let (mut fixture, _project, name_only) = saved_song("pitch-p2-remove", notes);
        let track = fixture.track_id(0);

        fixture.scroll_away();
        let before = fixture.scroll();
        assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
        fixture.wait_reopen();
        assert!(
            fixture.status_height() > name_only,
            "{what}: 知らせの行が残る"
        );
        fixture.assert_still(before, &format!("削除の後 {what}"));

        fixture.scroll_away();
        let before = fixture.scroll();
        fixture.edit_menu("元に戻す");
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 1, "{what}: 元に戻した");
        // 0 本になった後なので、音符があれば合わせ直す。 音符がなければ C4 にも合わせない
        if has_note {
            fixture.assert_settled_center(cents, name_only, &format!("元に戻した後 {what}"));
        } else {
            fixture.assert_still(before, &format!("元に戻した後 {what}"));
        }
    }
}

// ---- P4: 名前の行が折り返す ----

#[test]
fn p4_a_wrapping_project_name_is_part_of_the_name_row() {
    let (mut fixture, short, _) = saved_song("pitch-p4", vec![single_note()]);
    // どの日本語の書体でも幅が同じ (全角) 漢字で、折り返す長さにする。 かなは、書体によって詰まる
    let long = fixture.save_as(&"亜".repeat(60));
    let mut status_heights = Vec::new();
    // 収まる幅と折り返す幅
    for width in [1400.0, 800.0] {
        fixture.set_width(width);
        fixture.open_dir(&short);
        fixture.scroll_away();
        fixture.open_dir(&long);
        fixture.assert_centered(SINGLE_NOTE_CENTS, &format!("幅 {width}"));
        status_heights.push(fixture.status_height());
    }
    assert!(
        status_heights[1] > status_heights[0],
        "幅 800 では名前の行が折り返す: {status_heights:?}"
    );
}

// ---- P6: 合わせた後は動かさない ----

#[test]
fn p6_the_position_stays_while_the_status_rows_change() {
    let mut fixture = Fixture::centering_scene("pitch-p6");
    fixture.request_recenter();
    fixture.harness.step();
    let scroll = fixture.scroll();
    assert!(
        scroll > 0.0 && scroll < RANGE_HEIGHT - fixture.note_area_height() - 100.0,
        "制限にかからない位置: {scroll}"
    );
    fixture.assert_still_for(4, scroll, "合わせてから落ち着くまで");
    fixture.assert_still_while_rows_change(scroll, "合わせたまま");

    // 縦に 2 段スクロールした後も同じ
    fixture
        .harness
        .state_mut()
        .vocal_editor_mut()
        .axis
        .scroll_by_notches(2);
    fixture.harness.run();
    let scrolled = fixture.scroll();
    assert_eq!(scrolled, scroll + 80.0);
    fixture.assert_still_while_rows_change(scrolled, "スクロールした後");
}

#[test]
fn p6_near_the_bottom_of_the_range_the_position_is_limited_at_the_name_only_height() {
    let mut fixture = Fixture::centering_scene("pitch-p6-bottom");
    fixture.install_analysis(
        vec![note(1, 48000, 48000, 2050.0, 1.0)],
        Some(frames_with_loudness(|_| -30.0)),
    );
    let height_with_notice = fixture.note_area_height();
    fixture.request_recenter();
    fixture.harness.step();
    let scroll = fixture.scroll();
    fixture.assert_still_for(4, scroll, "合わせてから落ち着くまで");
    fixture.assert_still_while_rows_change(scroll, "下端の制限にかかる位置");
    // 知らせがなくなった後の音符の領域の高さが、1 行のときの高さ
    let name_only = fixture.note_area_height();
    assert!(
        name_only > height_with_notice,
        "合わせた描画では知らせの分だけ低かった"
    );
    fixture.assert_still(RANGE_HEIGHT - name_only, "1 行のときの高さの下端");

    // 下段を高くして音域の下が見えるようになるときだけ、端に寄る
    let lower = fixture.lower_height_now() as f32;
    fixture.prepare_lower_height(lower + 40.0);
    assert_close(fixture.note_area_height(), name_only + 40.0, "高くした後");
    fixture.assert_still(RANGE_HEIGHT - name_only - 40.0, "端に寄る");
}

// ---- P8: 小さいウィンドウ ----

/// 列の高さの決め方。 名前の行だけのときの高さか、知らせがある今の高さか。
#[derive(Debug, Clone, Copy)]
enum Column {
    NameOnly(f64),
    Actual(f64),
}

/// 小さいウィンドウで起動した、トラックのない画面。 サンプルレートを固定するので、知らせはバッファサイズを選んだ
/// ときだけ出る。 `decided` なら、大きいウィンドウで上段の元の高さを決めてから `upper` にして、小さくする。
/// 返すのは (画面, 知らせの行の高さ)。
fn small_scene(label: &str, decided_upper: Option<f32>) -> (Fixture, f64) {
    let mut fixture = Fixture::launch(
        label,
        vec2(1400.0, 300.0),
        |config, _| {
            config.output = Arc::new(fake_speakers());
            std::fs::create_dir_all(&config.settings_dir).unwrap();
            std::fs::write(
                config.settings_dir.join("settings.json"),
                r#"{"output_device": "Speakers B", "sample_rate": 48000, "buffer_size": 512}"#,
            )
            .unwrap();
        },
        |_, _| {},
        |app| app,
        None,
    );
    assert!(
        fixture.session().status_notices().is_empty(),
        "起動時の知らせはない"
    );
    assert!(fixture.column_height() < 240.0, "起動の列は 240 px 未満");
    assert_eq!(fixture.app().preferred_upper_height(), None);
    let name_only_status = fixture.status_height();
    fixture.choose_buffer(BufferChoice::Fixed(4096));
    let row = fixture.status_height() - name_only_status;
    assert!(row > 0.0, "知らせの行が増える");
    fixture.choose_buffer(BufferChoice::DeviceDefault);
    if let Some(upper) = decided_upper {
        fixture.set_column_height(600.0);
        fixture
            .harness
            .state_mut()
            .set_preferred_upper_height(upper);
        fixture.harness.run();
        fixture.set_column_height(200.0);
    }
    (fixture, row)
}

/// `fixture` を、知らせがある状態で列の高さが `column` になる大きさにして合わせ、知らせを消した後に C4 が中央に
/// あることを確かめる。 合わせた描画の前後で上段の元の高さは変わらず、知らせが消えても縦の表示位置は動かない。
/// 元の高さが未決で、実際の列が 240 px に満たない間は、1 行のときの列が 240 px 以上でも未決のままである。
#[track_caller]
fn assert_small_window_centers(fixture: &mut Fixture, row: f64, column: Column, what: &str) {
    let (name_only, actual) = match column {
        Column::NameOnly(height) => (height, height - row),
        Column::Actual(height) => (height + row, height),
    };
    let initial = fixture.app().preferred_upper_height();
    fixture.choose_buffer(BufferChoice::Fixed(4096));
    assert!(fixture.has_label(BUFFER_NOTICE), "{what}: 知らせがある");
    fixture.set_column_height(actual);
    let preferred = fixture.app().preferred_upper_height();
    if initial.is_none() && actual < 240.0 {
        assert_eq!(preferred, None, "{what}: 実際の列が 240 px 未満の間は未決");
    }
    fixture.request_recenter();
    fixture.harness.step();
    assert_eq!(
        fixture.app().preferred_upper_height(),
        preferred,
        "{what}: 合わせた描画で上段の元の高さは変わらない"
    );
    let scroll = fixture.scroll();
    fixture.harness.run();
    assert_eq!(
        fixture.app().preferred_upper_height(),
        preferred,
        "{what}: 合わせた後の描画でも変わらない"
    );
    fixture.choose_buffer(BufferChoice::DeviceDefault);
    assert!(!fixture.has_label(BUFFER_NOTICE), "{what}: 知らせが消えた");
    assert_close(fixture.column_height(), name_only, what);
    fixture.assert_still(scroll, what);
    fixture.assert_centered(C4_CENTS, what);
}

#[test]
fn p8_a_lower_pane_of_120_or_121_px_is_centered_after_the_notice_goes() {
    for lower in [120.0, 121.0] {
        let what = format!("下段 {lower} px");
        let (mut fixture, row) = small_scene("pitch-p8-lower", Some(600.0 - lower));
        assert_small_window_centers(&mut fixture, row, Column::NameOnly(600.0), &what);
        assert_close(fixture.lower_height_now(), f64::from(lower), &what);
    }
}

#[test]
fn p8_columns_around_240_px_are_centered_with_and_without_a_decided_upper_height() {
    let columns = [
        Column::NameOnly(239.0),
        Column::NameOnly(240.0),
        Column::Actual(239.0),
        Column::Actual(240.0),
    ];
    for decided in [None, Some(150.0)] {
        for column in columns {
            let what = format!("{column:?}、元の高さ {decided:?}");
            let (mut fixture, row) = small_scene("pitch-p8-column", decided);
            assert_small_window_centers(&mut fixture, row, column, &what);
            // 元の高さは、実際の列が 240 px 以上になって初めて決まる
            let preferred = fixture.app().preferred_upper_height();
            match (decided, column) {
                (Some(upper), _) => assert_eq!(preferred, Some(upper), "{what}"),
                (None, Column::NameOnly(239.0)) => assert_eq!(preferred, None, "{what}"),
                (None, _) => assert!(preferred.is_some(), "{what}"),
            }
        }
    }
}

#[test]
fn p8_the_upper_height_decided_in_the_centering_frame_is_used() {
    let (mut fixture, row) = small_scene("pitch-p8-decide", None);
    fixture.choose_buffer(BufferChoice::Fixed(4096));
    assert!(fixture.has_label(BUFFER_NOTICE), "知らせがある");
    fixture.set_column_height(200.0);
    assert_eq!(fixture.app().preferred_upper_height(), None);

    // 合わせる要求と、ウィンドウの高さ +400 px (実際の列は 600 px) を同じ描画に重ねる
    fixture.request_recenter();
    fixture.size.y += 400.0;
    fixture.harness.set_size(fixture.size);
    fixture.harness.step();
    assert_close(fixture.column_height(), 600.0, "合わせた描画の列");
    assert_eq!(
        fixture.app().preferred_upper_height(),
        Some(240.0),
        "合わせた描画で、実際の列の 4:6 が初めて決まる"
    );
    let scroll = fixture.scroll();

    fixture.harness.run();
    fixture.choose_buffer(BufferChoice::DeviceDefault);
    assert!(!fixture.has_label(BUFFER_NOTICE), "知らせが消えた");
    assert_close(fixture.column_height(), 600.0 + row, "名前の行だけの列");
    fixture.assert_still(scroll, "知らせが消えた後");
    fixture.assert_centered(C4_CENTS, "知らせが消えた後");
}

#[test]
fn p8_a_window_without_room_for_the_note_area_does_not_panic() {
    // (大きさ, 列の高さが 0 になるか)
    for (size, empty_column) in [
        (vec2(1400.0, 190.0), false),
        (vec2(1400.0, 60.0), true),
        (vec2(120.0, 200.0), false),
    ] {
        let (mut fixture, _) = small_scene("pitch-p8-tiny", None);
        fixture.choose_buffer(BufferChoice::Fixed(4096));
        fixture.size = size;
        fixture.harness.set_size(size);
        fixture.harness.run();
        assert_eq!(
            fixture.note_area_height(),
            0.0,
            "{size:?}: 音符の領域は 0 px"
        );
        assert_eq!(
            fixture.column_height() == 0.0,
            empty_column,
            "{size:?}: 列の高さ {}",
            fixture.column_height()
        );
        fixture.request_recenter();
        fixture.harness.run();
        assert!(fixture.scroll().is_finite(), "{size:?}: 知らせがある間");
        fixture.choose_buffer(BufferChoice::DeviceDefault);
        assert!(fixture.scroll().is_finite(), "{size:?}: 知らせが消えた後");
    }
}

// ---- P9: ほかの操作では合わせ直さない ----

#[test]
fn p9_resizing_toggling_the_graph_and_clicking_an_overlay_keep_the_position() {
    // (名前, 表示対象の音符の音高, 半透明の音符の音高, 下端の制限にかかるか)
    for (what, target_cents, other_cents, at_bottom) in [
        ("中央", 6000.0, 5900.0, false),
        ("下端", 2200.0, 2500.0, true),
    ] {
        let mut fixture = two_covers_with_first_selected("pitch-p9");
        fixture.install_analysis_on(0, vec![note(1, 48000, 48000, target_cents, 1.0)], None);
        fixture.install_analysis_on(1, vec![note(11, 96000, 48000, other_cents, 1.0)], None);
        fixture.request_recenter();
        fixture.harness.run();
        assert_eq!(
            fixture.scroll() == RANGE_HEIGHT - fixture.note_area_height(),
            at_bottom,
            "{what}: 下端の制限にかかる位置か"
        );

        // 音符の領域が高くなる操作 (`taller`) の前には合わせ直して、下端の場面を下端に戻す。 下端では、高くなった分だけ
        // 縦の表示位置が小さくなる
        let check =
            |fixture: &mut Fixture, taller: bool, name: &str, operate: &dyn Fn(&mut Fixture)| {
                if taller {
                    fixture.recenter();
                    if at_bottom {
                        fixture.assert_still(
                            RANGE_HEIGHT - fixture.note_area_height(),
                            &format!("{what}: {name} の前は下端"),
                        );
                    }
                }
                let (before, height) = (fixture.scroll(), fixture.note_area_height());
                operate(fixture);
                assert_eq!(
                    fixture.note_area_height() > height,
                    taller,
                    "{what}: {name} の後の高さ"
                );
                assert_ne!(fixture.note_area_height(), height, "{what}: 高さが変わる");
                fixture.assert_only_limited(before, &format!("{what}: {name}"));
                if at_bottom && taller {
                    assert!(
                        fixture.scroll() < before,
                        "{what}: {name} で端に寄る: {} と {before}",
                        fixture.scroll()
                    );
                }
            };
        for (delta, taller) in [(40.0, true), (-40.0, false)] {
            check(
                &mut fixture,
                taller,
                &format!("ウィンドウの高さ {delta}"),
                &|fixture| fixture.change_window_height(delta),
            );
        }
        // 境界を上へ動かすと、下段が高くなる
        for (delta, taller) in [(-30.0, true), (30.0, false)] {
            check(
                &mut fixture,
                taller,
                &format!("境界のドラッグ {delta}"),
                &|fixture| {
                    let handle = must(fixture.app().layout().lower_handle, "lower_handle").center();
                    fixture.drag(handle, handle + vec2(0.0, delta));
                },
            );
        }
        for (show_loudness, taller) in [(false, true), (true, false)] {
            check(
                &mut fixture,
                taller,
                &format!("声の大きさ {show_loudness}"),
                &|fixture| {
                    fixture.harness.state_mut().vocal_editor_mut().show_loudness = show_loudness;
                    fixture.harness.run();
                },
            );
        }
        let before = fixture.scroll();
        let pos = fixture.first_overlay_center();
        fixture.click_at(pos);
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.track_id(1)),
            "{what}: 半透明の音符のクリックで切り替わる"
        );
        fixture.assert_still(before, &format!("{what}: 半透明の音符のクリック"));
    }
}

// ---- P10: 「ミキサー」のタブ ----

#[test]
fn p10_opening_on_the_mixer_tab_centers_at_the_size_when_returning() {
    // 保存されていた出力デバイスが見つからない知らせが、開く前から出ている画面
    let mut fixture = Fixture::with_audio(
        "pitch-p10-open",
        &fake_speakers(),
        Some(MISSING_DEVICE_SETTINGS),
    );
    fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
    fixture.install_analysis(vec![single_note()], Some(frames_with_loudness(|_| -30.0)));
    let project = fixture.save_as("song");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    fixture.scroll_away();
    let before = fixture.scroll();

    fixture.click_button("ミキサー");
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);
    fixture.open_dir(&project);
    fixture.assert_still(before, "ミキサーの間に開いた");
    fixture.change_window_height(40.0);
    fixture.assert_still(before, "ミキサーの間に大きさを変えた");

    // 知らせを出したまま戻す
    assert!(fixture.has_label(MISSING_DEVICE_NOTICE), "知らせがある");
    fixture.click_button("ボーカル編集");
    let scroll = fixture.scroll();
    fixture.choose_buffer(BufferChoice::DeviceDefault);
    assert!(!fixture.has_label(MISSING_DEVICE_NOTICE), "知らせが消えた");
    fixture.assert_still(scroll, "知らせが消えた後");
    fixture.assert_centered(SINGLE_NOTE_CENTS, "知らせが消えた後");
}

#[test]
fn p10_changing_the_target_and_back_on_the_mixer_tab_keeps_the_position() {
    let mut fixture = Fixture::new("pitch-p10-back");
    fixture.load_wav("a.wav", RATE, RATE as usize * 10);
    fixture.load_wav("b.wav", RATE, RATE as usize * 10);
    fixture.install_analysis_on(0, vec![note(1, 48000, 48000, 6400.0, 1.0)], None);
    fixture.install_analysis_on(1, vec![single_note()], None);
    fixture.click_row(0);
    fixture.scroll_away();
    fixture.harness.run();
    let before = fixture.scroll();

    fixture.click_button("ミキサー");
    fixture.click_row(1);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    fixture.click_row(0);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    fixture.click_button("ボーカル編集");
    fixture.assert_still(before, "表示対象が元に戻っただけ");
}

// ---- P11: 拡大率 ----

#[test]
fn p11_new_open_and_recovery_keep_the_zoom() {
    let zoom_in = |fixture: &mut Fixture| {
        let axis = &mut fixture.harness.state_mut().vocal_editor_mut().axis;
        axis.zoom_by_notches_at(0.0, -2);
        fixture.harness.run();
        assert_eq!(fixture.app().vocal_editor().axis.px_per_semitone(), 29.6875);
    };
    let kept = |fixture: &Fixture, what: &str| {
        assert_eq!(
            fixture.app().vocal_editor().axis.px_per_semitone(),
            29.6875,
            "{what}"
        );
    };

    let (mut fixture, project, _) = saved_song("pitch-p11-zoom", vec![single_note()]);
    zoom_in(&mut fixture);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    kept(&fixture, "新規");
    fixture.open_dir(&project);
    kept(&fixture, "開く");

    let mut recovered = recovery_scene("pitch-p11-recover", Vec::new());
    zoom_in(&mut recovered);
    recovered.recover();
    recovered.wait_recovered_and_reopen();
    assert_eq!(recovered.track_count(), 1, "復旧した");
    kept(&recovered, "復旧");
}

#[test]
fn p11_at_the_smallest_zoom_the_position_is_limited_at_the_name_only_height() {
    // 拡大率 8 px の音域全体は 704 px。 (音符の領域の高さ, 合わせた縦の表示位置)
    for (height, expected) in [(703.0, 1.0), (705.0, 0.0)] {
        let what = format!("音符の領域 {height} px");
        let mut fixture = Fixture::centering_scene("pitch-p11-range");
        let axis = &mut fixture.harness.state_mut().vocal_editor_mut().axis;
        axis.zoom_by_notches_at(0.0, 10);
        fixture.choose_buffer(BufferChoice::DeviceDefault);
        assert_eq!(fixture.app().vocal_editor().axis.px_per_semitone(), 8.0);
        let delta = height - fixture.note_area_height();
        fixture.change_window_height(delta as f32);
        assert_close(fixture.note_area_height(), height, &what);

        fixture.choose_buffer(BufferChoice::Fixed(4096));
        assert!(fixture.has_label(BUFFER_NOTICE), "{what}: 知らせがある");
        assert!(fixture.note_area_height() < height);
        fixture.recenter();
        fixture.assert_still(expected, &format!("{what}: 知らせがある間に合わせた"));
        fixture.choose_buffer(BufferChoice::DeviceDefault);
        assert_close(fixture.note_area_height(), height, &what);
        fixture.assert_still(expected, &format!("{what}: 知らせが消えた"));
        if expected == 0.0 {
            // 音域全体が低いので、音域の上端が音符の領域の上端に来る
            assert_eq!(fixture.centered_y(10850.0), 0.0, "{what}");
        }
    }
}
