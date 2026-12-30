//! 「テンポと拍子」の画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f132-tempo-window.md` の
//! 検証項目 W1〜W11 と、実装計画の Review Focus)。
//!
//! 期待値は literal。 時刻は特に書かなければ 4/4、起点 0 秒。 判定値は、判定の反映のコマンドで作る。

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{Key, Rect, ViewportCommand};
use vox_core::{
    Command, FakeOutput, FrameOffset, MusicalKey, SongKey, SongTempo, TempoSection, TempoSections,
    TimeSignature, Track,
};

use super::audio::{read_left, speakers};
use super::project::{CONFIRM, make_project};
use super::vocal_editor::{note_a, note_b};
use super::*;

const TITLE: &str = "テンポと拍子";
const HALF: &str = "半分にする";
const DOUBLE: &str = "2 倍にする";
const BAR_START: &str = "再生位置を小節の頭にする";
const ADD_SECTION: &str = "再生位置からテンポを変える";
const REMOVE_SECTION: &str = "この区切りを削除する";
const RESET: &str = "自動判定の値に戻す";
/// 48000 Hz の出力の 1 フレーム (秒)。
const OUTPUT_FRAME: f64 = 1.0 / 48000.0;

/// 「解析」メニューの、画面を開く項目。
const MENU_ITEM: &str = "テンポと拍子…";

/// (始まり, BPM, 小節の頭)。
type Section = (Option<f64>, f64, f64);

impl Fixture {
    fn tempo_window_open(&self) -> bool {
        self.harness
            .query_by_role_and_label(Role::Window, TITLE)
            .is_some()
    }

    #[track_caller]
    fn tempo_window_rect(&self) -> Rect {
        let node = self.harness.query_by_role_and_label(Role::Window, TITLE);
        assert!(node.is_some(), "画面が開いている");
        node.map_or(Rect::NOTHING, |node| node.rect())
    }

    /// ツールバーの文字が `text` のボタンを押して、画面を開く。
    #[track_caller]
    pub(super) fn open_tempo_window(&mut self, text: &str) {
        self.press(text);
        assert!(self.tempo_window_open(), "「{text}」で画面が開く");
    }

    /// 「解析」メニューの「テンポと拍子…」を選ぶ。
    #[track_caller]
    fn open_tempo_window_from_the_menu(&mut self) {
        self.choose_menu_item("解析", MENU_ITEM);
    }

    fn tempo_window_count(&self) -> usize {
        self.harness
            .query_all_by_role_and_label(Role::Window, TITLE)
            .count()
    }

    #[track_caller]
    pub(super) fn bpm_field_value(&self) -> String {
        self.part(Role::TextInput, "BPM")
            .accesskit_node()
            .value()
            .unwrap_or_default()
    }

    /// BPM の欄にフォーカスを移し、中身を `text` に打ち替える (確定はしない)。
    #[track_caller]
    pub(super) fn type_tempo(&mut self, text: &str) {
        self.part(Role::TextInput, "BPM").click();
        self.harness.run();
        self.harness.key_press_modifiers(CTRL, Key::A);
        self.harness.run();
        self.part(Role::TextInput, "BPM").type_text(text);
        self.harness.run();
    }

    #[track_caller]
    pub(super) fn enter_tempo(&mut self, text: &str) {
        self.type_tempo(text);
        self.harness.key_press(Key::Enter);
        self.harness.run();
    }

    #[track_caller]
    fn part_disabled(&self, role: Role, name: &str) -> bool {
        self.part(role, name).accesskit_node().is_disabled()
    }

    #[track_caller]
    fn choose_time_signature(&mut self, name: &str) {
        let combo = self.combo_node("拍子");
        assert!(combo.is_some(), "拍子の選択がある");
        if let Some(combo) = combo {
            combo.click();
        }
        self.harness.run();
        let choice = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name));
        assert!(choice.is_some(), "「{name}」の項目がある");
        if let Some(choice) = choice {
            choice.click();
        }
        self.harness.run();
    }

    fn sections(&self) -> Vec<Section> {
        let tempo = self.session().document().tempo();
        tempo.layers.effective().map_or_else(Vec::new, |sections| {
            sections
                .as_slice()
                .iter()
                .map(|s| (s.start.map(|start| start.0), s.bpm, s.bar_start.0))
                .collect()
        })
    }

    pub(super) fn bpms(&self) -> Vec<f64> {
        self.sections().iter().map(|s| s.1).collect()
    }

    pub(super) fn manual_tempo(&self) -> bool {
        self.session().document().tempo().layers.manual.is_some()
    }

    fn time_signature(&self) -> TimeSignature {
        self.session().document().tempo().time_signature
    }

    /// (始まり, BPM, 小節の頭) の区切りの列を、カラオケの判定値にする。
    #[track_caller]
    pub(super) fn detect_sections(&mut self, list: &[Section], on_detected_beats: bool) {
        let sections = list
            .iter()
            .map(|&(start, bpm, bar_start)| TempoSection {
                start: start.map(Seconds),
                bpm,
                bar_start: Seconds(bar_start),
                on_detected_beats,
            })
            .collect();
        let tempo = TempoSections::new(sections);
        assert!(tempo.is_some(), "区切りの条件を満たす");
        let track = self.track_id(0);
        let source = self.track_at(0).source;
        self.apply_tempo(Command::ApplyKaraokeAnalysis {
            track,
            source,
            tempo,
            key: None,
        });
    }

    /// 2 つの区切り (0 秒から `first`、8 秒から `second`) を手の値で置く。
    #[track_caller]
    fn set_two_sections(&mut self, first: f64, second: f64) {
        self.set_bpm(0.0, first);
        self.apply_tempo(Command::AddTempoSection { at: Seconds(8.0) });
        self.set_bpm(8.0, second);
    }

    fn undo_in_toolbar(&mut self) {
        self.click_button("元に戻す");
    }
}

/// 長さ 20 秒のカラオケ音源を読み込んだ画面。
fn with_karaoke(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_silent_karaoke(20);
    fixture
}

// ---- W1: 開き方と閉じ方 ----

#[test]
fn w1_the_bpm_and_the_time_signature_buttons_open_and_close_the_window() {
    let mut fixture = Fixture::new("tw-w1a");
    fixture.set_bpm(0.0, 120.0);
    assert!(!fixture.tempo_window_open(), "起動直後は閉じている");

    for (open, close) in [
        ("120 BPM", "120 BPM"),
        ("4/4", "4/4"),
        ("120 BPM", "4/4"),
        ("4/4", "120 BPM"),
    ] {
        fixture.open_tempo_window(open);
        fixture.press(close);
        assert!(
            !fixture.tempo_window_open(),
            "{open} で開き {close} で閉じる"
        );
    }
}

#[test]
fn w1_the_toolbar_buttons_have_a_tooltip_and_look_selected_while_open() {
    let mut fixture = Fixture::new("tw-w1b");
    for name in ["— BPM", "4/4"] {
        assert_eq!(
            fixture.part(Role::Button, name).accesskit_node().toggled(),
            Some(Toggled::False),
            "{name}"
        );
    }
    fixture.part(Role::Button, "4/4").hover();
    fixture.harness.run_steps(10);
    assert!(fixture.has_label(TITLE), "ツールチップ");

    fixture.open_tempo_window("— BPM");
    for name in ["— BPM", "4/4"] {
        assert_eq!(
            fixture.part(Role::Button, name).accesskit_node().toggled(),
            Some(Toggled::True),
            "{name}"
        );
    }
}

#[test]
fn w1_the_close_button_closes_and_a_press_outside_does_not() {
    let mut fixture = with_karaoke("tw-w1c");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");

    let outside = fixture.lanes_pos(900.0, 20.0);
    assert!(!fixture.tempo_window_rect().contains(outside));
    fixture.click_at(outside);
    assert!(
        fixture.session().playhead_seconds().0 > 0.0,
        "押した所へ移る"
    );
    assert!(fixture.tempo_window_open(), "外側を押しても閉じない");

    fixture.click_button("Close window");
    assert!(!fixture.tempo_window_open(), "閉じるボタン");
}

#[test]
fn w1_a_new_project_closes_the_window() {
    let mut fixture = Fixture::new("tw-w1d");
    fixture.open_tempo_window("— BPM");
    fixture.file_item("新規プロジェクト");
    assert!(!fixture.tempo_window_open());
}

// ---- W2: 再生位置の区切りの値 ----

#[test]
fn w2_the_values_follow_the_playhead_across_sections() {
    let mut fixture = with_karaoke("tw-w2a");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    assert_eq!(
        fixture
            .harness
            .query_all_by_label_contains("小節目からのテンポ")
            .count(),
        0,
        "区切りが 1 つ"
    );
    fixture.apply_tempo(Command::AddTempoSection { at: Seconds(8.0) });
    fixture.set_bpm(8.0, 60.0);

    // 開いたまま、時間ルーラーで再生位置を動かせる (100 px が 1 秒)
    fixture.click_ruler(900.0);
    assert!(fixture.tempo_window_open());
    assert_eq!(fixture.bpm_field_value(), "60");

    fixture.seek_to(8.0);
    assert_eq!(fixture.bpm_field_value(), "60");
    assert!(fixture.has_label("5 小節目からのテンポ"), "始まりちょうど");
    fixture.seek_to(8.0 - OUTPUT_FRAME);
    assert_eq!(fixture.bpm_field_value(), "120");
    assert!(fixture.has_label("1 小節目からのテンポ"), "始まりの直前");
}

#[test]
fn w2_a_section_without_a_bar_head_is_named_by_the_bar_at_its_start() {
    let mut fixture = with_karaoke("tw-w2b");
    fixture.detect_sections(
        &[
            (None, 120.0, 0.0),
            (Some(9.0), 120.0, 8.5),
            (Some(9.5), 120.0, 9.5),
        ],
        false,
    );
    fixture.open_tempo_window("120 BPM 推定");
    fixture.seek_to(9.0);
    assert!(fixture.has_label("5 小節目からのテンポ"));
}

// ---- W3: BPM の入力 ----

#[test]
fn w3_entering_a_bpm_without_tempo_draws_the_lines() {
    let mut fixture = with_karaoke("tw-w3a");
    assert!(fixture.grid_segments().is_empty());
    assert!(fixture.bar_numbers().is_empty());
    fixture.open_tempo_window("— BPM");
    assert_eq!(fixture.bpm_field_value(), "");

    fixture.enter_tempo("120");
    assert_eq!(fixture.sections(), [(None, 120.0, 0.0)]);
    assert_eq!(fixture.tempo_readouts()[1], "120 BPM", "推定が付かない");
    assert!(!fixture.grid_segments().is_empty());
    assert!(!fixture.bar_numbers().is_empty());
}

#[test]
fn w3_the_bpm_is_clamped_and_an_unreadable_text_does_nothing() {
    let mut fixture = Fixture::new("tw-w3b");
    fixture.set_bpm(0.0, 100.0);
    fixture.open_tempo_window("100 BPM");
    for (text, expected) in [("20", 20.0), ("19", 20.0), ("400", 400.0), ("401", 400.0)] {
        fixture.enter_tempo(text);
        assert_eq!(fixture.bpms(), [expected], "入力: {text}");
    }

    let history = fixture.history();
    fixture.enter_tempo("abc");
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.bpms(), [400.0]);
    assert_eq!(fixture.bpm_field_value(), "400", "元の表示に戻る");
}

#[test]
fn w3_the_input_is_committed_to_the_section_where_it_started() {
    let mut fixture = with_karaoke("tw-w3c");
    fixture.set_two_sections(120.0, 60.0);
    fixture.seek_to(7.9);
    fixture.open_tempo_window("120 BPM");
    fixture.type_tempo("100");
    fixture.seek_to(9.0);
    assert!(fixture.has_label("1 小節目からのテンポ"), "入力中の区切り");

    // ほかをクリックして外れたときも確定する
    let outside = fixture.lanes_pos(900.0, 20.0);
    fixture.click_at(outside);
    assert_eq!(fixture.bpms(), [100.0, 60.0]);
}

// ---- W4: 値を変えない確定 ----

#[test]
fn w4_enter_keeps_the_exact_value_and_leaving_does_nothing() {
    let mut fixture = with_karaoke("tw-w4");
    fixture.detect_tempo(&[(None, 113.254)]);
    fixture.open_tempo_window("113.25 BPM 推定");
    assert_eq!(fixture.bpm_field_value(), "113.25");

    let history = fixture.history();
    fixture.part(Role::TextInput, "BPM").click();
    fixture.harness.run();
    let outside = fixture.lanes_pos(900.0, 20.0);
    fixture.click_at(outside);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.manual_tempo());
    assert_eq!(fixture.tempo_readouts()[1], "113.25 BPM 推定");

    fixture.part(Role::TextInput, "BPM").click();
    fixture.harness.run();
    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert!(fixture.manual_tempo());
    assert_eq!(fixture.bpms(), [113.254]);
    assert_eq!(fixture.tempo_readouts()[1], "113.25 BPM");
}

// ---- W5: 半分と 2 倍 ----

#[test]
fn w5_half_and_double_change_only_the_section_at_the_playhead() {
    let mut fixture = with_karaoke("tw-w5a");
    fixture.detect_tempo(&[(None, 120.0), (Some(8.0), 90.0)]);
    fixture.open_tempo_window("120 BPM 推定");
    fixture.press(HALF);
    assert_eq!(fixture.bpms(), [60.0, 90.0]);
    fixture.undo_in_toolbar();
    fixture.press(DOUBLE);
    assert_eq!(fixture.bpms(), [240.0, 90.0]);
}

#[test]
fn w5_half_and_double_are_disabled_out_of_range_and_without_tempo() {
    let mut fixture = Fixture::new("tw-w5b");
    fixture.open_tempo_window("— BPM");
    assert!(fixture.part_disabled(Role::Button, HALF));
    assert!(fixture.part_disabled(Role::Button, DOUBLE));

    fixture.set_bpm(0.0, 40.0);
    assert!(!fixture.part_disabled(Role::Button, HALF));
    fixture.press(HALF);
    assert_eq!(fixture.bpms(), [20.0]);
    fixture.set_bpm(0.0, 39.9);
    assert!(fixture.part_disabled(Role::Button, HALF));

    fixture.set_bpm(0.0, 200.0);
    assert!(!fixture.part_disabled(Role::Button, DOUBLE));
    fixture.press(DOUBLE);
    assert_eq!(fixture.bpms(), [400.0]);
    fixture.set_bpm(0.0, 200.1);
    assert!(fixture.part_disabled(Role::Button, DOUBLE));
}

// ---- W6: 拍子 ----

#[test]
fn w6_choosing_a_time_signature_keeps_the_bar_start_and_the_estimate() {
    let mut fixture = with_karaoke("tw-w6");
    fixture.detect_tempo(&[(None, 120.0)]);
    let bar_lines = |fixture: &Fixture| {
        let left = must(fixture.app().layout().ruler, "ruler").left();
        let mut xs: Vec<f32> = fixture
            .grid_segments()
            .into_iter()
            .filter(|(_, _, bar)| *bar)
            .map(|(points, _, _)| (points[0].x - left).round())
            .collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup();
        xs.truncate(3);
        xs
    };
    assert_eq!(bar_lines(&fixture), [0.0, 200.0, 400.0]);
    fixture.open_tempo_window("120 BPM 推定");
    assert_eq!(
        fixture.combo_choices("拍子"),
        ["2/4", "3/4", "4/4", "5/4", "6/8"]
    );
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();

    fixture.choose_time_signature("3/4");
    assert_eq!(fixture.time_signature(), TimeSignature::ThreeFour);
    assert_eq!(fixture.tempo_readouts()[1..], ["120 BPM 推定", "3/4"]);
    assert_eq!(fixture.sections(), [(None, 120.0, 0.0)]);
    assert_eq!(bar_lines(&fixture), [0.0, 150.0, 300.0]);
}

// ---- W7: 小節の頭 ----

#[test]
fn w7_the_bar_start_snaps_to_the_nearest_eighth_on_detected_beats() {
    let mut fixture = with_karaoke("tw-w7a");
    fixture.detect_sections(&[(None, 120.0, 0.0)], true);
    fixture.open_tempo_window("120 BPM 推定");
    for (seconds, expected) in [(1.12, 1.0), (1.13, 1.25)] {
        fixture.seek_to(seconds);
        fixture.press(BAR_START);
        assert_eq!(fixture.sections(), [(None, 120.0, expected)], "{seconds}");
        fixture.undo_in_toolbar();
    }

    // BPM を手で入れた区切りは、再生位置のまま
    fixture.set_bpm(0.0, 110.0);
    fixture.seek_to(1.12);
    fixture.press(BAR_START);
    assert_eq!(fixture.sections(), [(None, 110.0, 1.12)]);
}

#[test]
fn w7_the_bar_start_does_not_snap_while_the_used_karaoke_is_not_analyzed() {
    let mut fixture = with_karaoke("tw-w7b");
    fixture.detect_sections(&[(None, 120.0, 0.0)], true);
    let first = fixture.track_id(0);
    fixture.apply_tempo(Command::RemoveTrack { track: first });
    fixture.load_silent_karaoke(20);
    fixture.open_tempo_window("120 BPM 推定");
    fixture.seek_to(1.12);
    fixture.press(BAR_START);
    assert_eq!(fixture.sections(), [(None, 120.0, 1.12)]);
}

#[test]
fn w7_the_buttons_use_the_playhead_of_the_frame_they_were_pressed() {
    for label in [BAR_START, ADD_SECTION] {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = Fixture::with_audio("tw-w7c", &fake, None);
        fixture.load_silent_karaoke(20);
        fixture.set_bpm(0.0, 110.0);
        fixture.open_tempo_window("110 BPM");
        fixture.press("再生");
        fixture.settle();
        assert_eq!(read_left(&fake, 48_000).len(), 48_000);
        fixture.harness.run_steps(2);

        let center = fixture.part(Role::Button, label).rect().center();
        fixture.harness.hover_at(center);
        fixture.harness.run_steps(2);
        fixture.harness.drag_at(center);
        fixture.harness.step();
        assert_eq!(read_left(&fake, 48_000).len(), 48_000);
        fixture.harness.run_steps(2);
        fixture.harness.drop_at(center);
        fixture.harness.run_steps(3);

        assert_eq!(fixture.session().playhead_seconds(), Seconds(2.0));
        let expected: &[Section] = if label == BAR_START {
            &[(None, 110.0, 1.0)]
        } else {
            &[(None, 110.0, 0.0), (Some(1.0), 110.0, 1.0)]
        };
        assert_eq!(fixture.sections(), expected, "{label}");
    }
}

#[test]
fn w7_a_press_before_a_section_boundary_changes_only_the_pressed_section() {
    // 再生位置の 1.0 秒 (2 つ目の区切り) で押し、2.0 秒 (3 つ目の区切り) で離す
    let cases: [(&str, &[f64]); 3] = [
        (HALF, &[120.0, 45.0, 60.0]),
        (DOUBLE, &[120.0, 180.0, 60.0]),
        (REMOVE_SECTION, &[120.0, 60.0]),
    ];
    for (label, expected) in cases {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = Fixture::with_audio("tw-w7d", &fake, None);
        fixture.load_silent_karaoke(20);
        fixture.set_bpm(0.0, 120.0);
        for (at, bpm) in [(0.5, 90.0), (1.5, 60.0)] {
            fixture.apply_tempo(Command::AddTempoSection { at: Seconds(at) });
            fixture.set_bpm(at, bpm);
        }
        fixture.open_tempo_window("120 BPM");
        fixture.press("再生");
        fixture.settle();
        assert_eq!(read_left(&fake, 48_000).len(), 48_000);
        fixture.harness.run_steps(2);

        let center = fixture.part(Role::Button, label).rect().center();
        fixture.harness.hover_at(center);
        fixture.harness.run_steps(2);
        fixture.harness.drag_at(center);
        fixture.harness.step();
        assert_eq!(read_left(&fake, 48_000).len(), 48_000);
        fixture.harness.run_steps(2);
        fixture.harness.drop_at(center);
        fixture.harness.run_steps(3);

        assert_eq!(fixture.session().playhead_seconds(), Seconds(2.0));
        assert_eq!(fixture.bpms(), expected, "{label}");
    }
}

// ---- W8: 区切りを足す ----

#[test]
fn w8_adding_a_section_snaps_and_the_next_input_changes_only_it() {
    let mut fixture = with_karaoke("tw-w8");
    fixture.detect_sections(&[(None, 120.0, 0.0)], true);
    fixture.open_tempo_window("120 BPM 推定");
    fixture.seek_to(8.12);
    fixture.press(ADD_SECTION);
    assert_eq!(
        fixture.sections(),
        [(None, 120.0, 0.0), (Some(8.0), 120.0, 8.0)]
    );
    // 8.12 秒は今の区切りの始まりに吸い付くので選べない。 8.13 秒は次の 8 分音符に吸い付く
    assert!(fixture.part_disabled(Role::Button, ADD_SECTION));
    fixture.seek_to(8.13);
    assert!(!fixture.part_disabled(Role::Button, ADD_SECTION));

    fixture.enter_tempo("60");
    assert_eq!(fixture.bpms(), [120.0, 60.0]);
}

// ---- W9: 区切りを消す ----

#[test]
fn w9_removing_a_section_extends_the_previous_one() {
    let mut fixture = with_karaoke("tw-w9");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    assert!(fixture.part_disabled(Role::Button, REMOVE_SECTION), "1 つ");

    fixture.apply_tempo(Command::AddTempoSection { at: Seconds(8.0) });
    fixture.set_bpm(8.0, 60.0);
    assert!(
        fixture.part_disabled(Role::Button, REMOVE_SECTION),
        "最初の区切り"
    );
    fixture.seek_to(8.0);
    fixture.press(REMOVE_SECTION);
    assert_eq!(fixture.sections(), [(None, 120.0, 0.0)]);
}

// ---- W10: 自動判定の値に戻す ----

#[test]
fn w10_reset_brings_back_the_detected_sections_and_keeps_the_time_signature() {
    let mut fixture = with_karaoke("tw-w10a");
    fixture.detect_tempo(&[(None, 120.0)]);
    fixture.open_tempo_window("120 BPM 推定");
    assert!(fixture.part_disabled(Role::Button, RESET), "手の値がない");

    fixture.set_bpm(0.0, 90.0);
    fixture.apply_tempo(Command::SetBarStart { at: Seconds(1.0) });
    fixture.apply_tempo(Command::AddTempoSection { at: Seconds(8.0) });
    fixture.apply_tempo(Command::SetTimeSignature {
        time_signature: TimeSignature::ThreeFour,
    });
    fixture.press(RESET);
    assert_eq!(fixture.sections(), [(None, 120.0, 0.0)]);
    assert!(!fixture.manual_tempo());
    assert_eq!(fixture.time_signature(), TimeSignature::ThreeFour);
    assert_eq!(fixture.tempo_readouts()[1], "120 BPM 推定");
}

#[test]
fn w10_reset_is_disabled_without_a_detected_value() {
    let mut fixture = Fixture::new("tw-w10b");
    fixture.set_bpm(0.0, 90.0);
    fixture.open_tempo_window("90 BPM");
    assert!(fixture.part_disabled(Role::Button, RESET));
}

// ---- W11: 1 回の「元に戻す」と、変えないもの ----

/// テンポの操作が変えないもの。
#[derive(Debug, PartialEq)]
struct Untouched {
    tracks: Vec<Arc<Track>>,
    song_key: SongKey,
    key: Option<MusicalKey>,
}

impl Fixture {
    fn untouched(&self) -> Untouched {
        let document = self.session().document();
        Untouched {
            tracks: document.tracks().to_vec(),
            song_key: *document.song_key(),
            key: document.key(),
        }
    }

    fn tempo(&self) -> SongTempo {
        self.session().document().tempo().clone()
    }
}

/// 画面の 1 つの操作。
type Operation = fn(&mut Fixture);

#[test]
fn w11_each_operation_is_one_history_step_and_keeps_key_notes_and_offsets() {
    let mut fixture = with_karaoke("tw-w11");
    fixture.load_wav("cover.wav", 8000, 8000);
    fixture.install_analysis_on(1, vec![note_a(), note_b()], None);
    let vocal = fixture.track_id(1);
    fixture.apply_tempo(Command::SetOffset {
        track: vocal,
        samples: FrameOffset(800),
    });
    fixture.apply_tempo(Command::SetKey {
        key: Some(MusicalKey::ALL[0]),
    });
    fixture.detect_tempo(&[(None, 120.0), (Some(8.0), 90.0)]);
    fixture.set_bpm(8.0, 100.0);
    fixture.seek_to(10.1);
    fixture.open_tempo_window("100 BPM");

    let operations: [(&str, Operation); 8] = [
        ("BPM の入力", |f| f.enter_tempo("110")),
        (HALF, |f| f.press(HALF)),
        (DOUBLE, |f| f.press(DOUBLE)),
        ("拍子", |f| f.choose_time_signature("3/4")),
        (BAR_START, |f| f.press(BAR_START)),
        (ADD_SECTION, |f| f.press(ADD_SECTION)),
        (REMOVE_SECTION, |f| f.press(REMOVE_SECTION)),
        (RESET, |f| f.press(RESET)),
    ];
    for (name, operation) in operations {
        let history = fixture.history();
        let tempo = fixture.tempo();
        let untouched = fixture.untouched();
        operation(&mut fixture);
        assert_eq!(fixture.history(), history + 1, "{name}: 履歴は 1 つ");
        assert_ne!(fixture.tempo(), tempo, "{name}: テンポか拍子が変わる");
        assert_eq!(fixture.untouched(), untouched, "{name}");
        fixture.undo_in_toolbar();
        assert_eq!(fixture.tempo(), tempo, "{name}: 元に戻る");
        assert_eq!(fixture.untouched(), untouched, "{name}: 元に戻した後");
    }
}

// ---- 入力中の欄の確定と捨てる ----

#[test]
fn closing_from_the_toolbar_commits_the_typed_value_once() {
    let mut fixture = Fixture::new("tw-close");
    fixture.set_bpm(0.0, 120.0);

    // 押すと離すが同じ描画の場合
    fixture.open_tempo_window("120 BPM");
    fixture.type_tempo("100");
    let history = fixture.history();
    fixture.press("120 BPM");
    assert!(!fixture.tempo_window_open());
    assert_eq!(fixture.bpms(), [100.0]);
    assert_eq!(fixture.history(), history + 1);

    // 押すと離すが別の描画の場合 (押した描画で欄が外れ、ボタンの文字が変わる)
    fixture.open_tempo_window("100 BPM");
    fixture.type_tempo("90");
    let history = fixture.history();
    let center = fixture.part(Role::Button, "100 BPM").rect().center();
    fixture.harness.hover_at(center);
    fixture.harness.run_steps(2);
    fixture.harness.drag_at(center);
    fixture.harness.step();
    fixture.harness.drop_at(center);
    fixture.harness.run();
    assert!(!fixture.tempo_window_open());
    assert_eq!(fixture.bpms(), [90.0]);
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn a_button_of_the_window_works_on_the_value_typed_just_before() {
    let mut fixture = Fixture::new("tw-then-half");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");

    // 押すと離すが同じ描画の場合
    fixture.type_tempo("100");
    let history = fixture.history();
    fixture.press(HALF);
    assert_eq!(fixture.bpms(), [50.0]);
    assert_eq!(fixture.history(), history + 2, "入力の確定と、半分");
    fixture.undo_in_toolbar();
    assert_eq!(fixture.bpms(), [100.0]);

    // 押すと離すが別の描画の場合
    fixture.type_tempo("90");
    let history = fixture.history();
    let center = fixture.part(Role::Button, DOUBLE).rect().center();
    fixture.harness.hover_at(center);
    fixture.harness.run_steps(2);
    fixture.harness.drag_at(center);
    fixture.harness.step();
    fixture.harness.drop_at(center);
    fixture.harness.run();
    assert_eq!(fixture.bpms(), [180.0]);
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn undo_commits_the_typed_value_before_undoing() {
    let mut fixture = Fixture::new("tw-undo");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    fixture.type_tempo("100");
    fixture.undo_in_toolbar();
    assert_eq!(fixture.bpms(), [120.0]);
    assert!(fixture.session().can_redo(), "入力した値を戻している");
    fixture.click_button("やり直す");
    assert_eq!(fixture.bpms(), [100.0]);
}

#[test]
fn saving_commits_the_typed_value_first() {
    let mut fixture = Fixture::new("tw-save");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    fixture.type_tempo("100");
    let dir = fixture.tmp.path().join("typed");
    fixture.dialog.push_save(Some(dir));
    fixture.harness.key_press_modifiers(CTRL, Key::S);
    fixture.harness.run();
    fixture.wait_saved();
    assert_eq!(fixture.bpms(), [100.0]);
    assert!(!fixture.session().is_dirty(), "確定した版を保存した");
}

#[test]
fn a_typed_value_is_committed_and_asked_about_before_switching() {
    let mut fixture = Fixture::new("tw-replace");
    let source = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "replacement", &[&source], &[]);
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    fixture.type_tempo("100");
    // ポインターを使わずに差し替える (メニューを押すと、欄が外れて確定してしまう)
    assert!(fixture.session_mut().open_project(dir).is_some());
    fixture.wait_jobs_and_reopen();
    // 打った値は確定し、切り替える前に確認が出る
    assert!(fixture.has_label(
        "「replacement.voxproj」に切り替える前に、今のプロジェクトの変更を保存しますか?"
    ));
    assert_eq!(fixture.bpms(), [100.0]);
    fixture.click_button("保存しない");
    fixture.wait_jobs_and_reopen();
    // 新しいドキュメントに、打った値は入らない
    assert!(!fixture.tempo_window_open());
    assert_eq!(fixture.sections(), []);
    assert!(!fixture.session().can_redo());
    assert!(!fixture.session().is_dirty());
}

#[test]
fn the_window_cannot_edit_while_a_confirmation_is_open() {
    let mut fixture = Fixture::new("tw-modal");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));
    // 押す所がダイアログに隠れていないこと (隠れていると、下の部品を守れているかを確かめられない)
    let dialog = fixture
        .part(Role::Button, "保存する")
        .rect()
        .union(fixture.part(Role::Button, "キャンセル").rect())
        .expand(16.0);
    for (role, name) in [(Role::Button, HALF), (Role::TextInput, "BPM")] {
        assert!(
            !dialog.intersects(fixture.part(role, name).rect()),
            "{name}"
        );
    }
    let history = fixture.history();

    fixture.press(HALF);
    fixture.enter_tempo("100");
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.bpms(), [120.0]);
    assert!(fixture.has_label(CONFIRM));
}

#[test]
fn closing_the_app_commits_the_typed_value_before_deciding() {
    let mut fixture = Fixture::new("tw-quit");
    fixture.set_bpm(0.0, 120.0);
    fixture.save_as("saved");
    fixture.open_tempo_window("120 BPM");
    fixture.type_tempo("100");
    assert!(!fixture.session().is_dirty(), "まだ確定していない");

    let commands = fixture.request_close();
    assert!(
        commands.contains(&ViewportCommand::CancelClose),
        "{commands:?}"
    );
    assert!(fixture.has_label(CONFIRM), "確定した値が未保存の変更になる");
    assert_eq!(fixture.bpms(), [100.0]);
}

// ---- 画面の位置 ----

#[test]
fn the_window_is_as_wide_as_its_contents() {
    let mut fixture = Fixture::new("tw-width");
    fixture.open_tempo_window("— BPM");
    let window = fixture.tempo_window_rect();
    let button = fixture.part(Role::Button, BAR_START).rect();
    let left = button.left() - window.left();
    let right = window.right() - button.right();
    assert!(
        (left - right).abs() <= 1.0,
        "左の余白 {left} と右の余白 {right}: {window:?} {button:?}"
    );
}

#[test]
fn adding_a_section_does_not_move_the_add_button() {
    let mut fixture = with_karaoke("tw-layout");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    fixture.seek_to(8.0);
    let before = fixture.part(Role::Button, ADD_SECTION).rect();
    fixture.press(ADD_SECTION);
    assert!(fixture.has_label("5 小節目からのテンポ"));
    assert_eq!(fixture.part(Role::Button, ADD_SECTION).rect(), before);
}

#[test]
fn the_window_first_opens_under_the_bpm_button_below_the_ruler() {
    let mut fixture = with_karaoke("tw-position");
    fixture.harness.set_size(vec2(1280.0, 720.0));
    fixture.harness.run();
    fixture.set_two_sections(120.0, 60.0);
    fixture.open_tempo_window("120 BPM");
    let window = fixture.tempo_window_rect();
    let ruler = must(fixture.app().layout().ruler, "ruler");
    let button = fixture.part(Role::Button, "120 BPM").rect();
    // ウィンドウの位置は画素にそろうので、1 px 未満の差は許す
    assert!(
        (window.left() - button.left()).abs() < 1.0,
        "左端: {window:?} {button:?}"
    );
    assert!(
        (window.top() - ruler.bottom() - 8.0).abs() < 1.0,
        "ルーラーの下 8 px: {window:?} {ruler:?}"
    );
    assert!(window.bottom() <= 720.0, "{window:?}");
}

#[test]
fn the_toolbar_buttons_keep_the_places_of_the_readouts() {
    let mut fixture = Fixture::new("tw-toolbar");
    fixture.set_bpm(0.0, 120.0);
    let bar_beat = fixture.label_rect("1 小節 1 拍");
    let bpm = fixture.part(Role::Button, "120 BPM").rect();
    let signature = fixture.part(Role::Button, "4/4").rect();
    let key = fixture.toolbar_key_node().map(|node| node.rect());
    let key = must(key, "キーの選択");
    // 小節の欄の枠。 欄は最小の幅を持つので、文字ではなく枠の端を測る
    let frame = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Rect(shape)
            if shape.stroke.color == crate::theme::BORDER
                && shape.rect.contains(bar_beat.center())
                && shape.rect.width() < 200.0 =>
        {
            Some(shape.rect)
        }
        _ => None,
    });
    let frame = must(frame, "小節の欄の枠");
    // 読み取り専用の欄は、文字の外側に左右の余白 11 px と枠線 1 px があり、部品の間は 4 px
    assert_close(f64::from(bpm.left() - frame.right()), 4.0, "小節と BPM");
    assert_close(f64::from(signature.left() - bpm.right()), 4.0, "BPM と拍子");
    assert_close(f64::from(key.left() - signature.right()), 4.0, "拍子とキー");
    assert_close(
        f64::from(bpm.height()),
        f64::from(frame.height()),
        "欄の高さ",
    );
    let text_width = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == "120 BPM" => Some(text.galley.size().x),
        _ => None,
    });
    assert!(text_width.is_some(), "BPM の文字を描く");
    assert_close(
        f64::from(bpm.width() - text_width.unwrap_or_default()),
        24.0,
        "欄の幅",
    );
}

// ---- f191: メニューから開く ----

/// A4 の場面の名前と、組み立て。 BPM のボタンの文字と組にする。
type Scene = (&'static str, &'static str, fn(&str) -> Fixture);

fn scenes_for_the_menu() -> [Scene; 3] {
    [
        ("起動直後", "— BPM", |label| Fixture::new(label)),
        ("カラオケだけ", "— BPM", with_karaoke),
        ("カラオケと 120 BPM", "120 BPM", |label| {
            let mut fixture = with_karaoke(label);
            fixture.set_bpm(0.0, 120.0);
            fixture
        }),
    ]
}

#[test]
fn a4_the_menu_opens_the_same_window_at_the_same_place() {
    for (name, button, scene) in scenes_for_the_menu() {
        let mut by_button = scene("tw-a4-button");
        by_button.open_tempo_window(button);
        let expected = by_button.tempo_window_rect();

        let mut by_menu = scene("tw-a4-menu");
        assert!(!by_menu.tempo_window_open(), "{name}: 閉じている");
        by_menu.open_tempo_window_from_the_menu();
        assert!(by_menu.tempo_window_open(), "{name}: メニューで開く");
        assert_eq!(by_menu.tempo_window_rect(), expected, "{name}: 同じ位置");
        for text in [button, "4/4"] {
            assert_eq!(
                by_menu.part(Role::Button, text).accesskit_node().toggled(),
                Some(Toggled::True),
                "{name}: {text} が選択中の見た目"
            );
        }
    }
}

#[test]
fn a4_the_menu_opens_the_window_while_playing() {
    let mut fixture = with_karaoke("tw-a4-playing");
    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    assert!(fixture.session().is_playing(), "前提: 再生中");

    fixture.choose_menu_item_stepping("解析", MENU_ITEM);

    assert!(fixture.tempo_window_open());
    assert!(fixture.session().is_playing(), "再生が続く");
}

#[test]
fn a5_the_menu_keeps_an_open_window_and_brings_it_to_the_front() {
    let mut fixture = with_karaoke("tw-a5-front");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    let first = fixture.tempo_window_rect();
    let title = first.center_top() + vec2(0.0, 12.0);
    fixture.drag(title, title + vec2(120.0, 60.0));
    let moved = fixture.tempo_window_rect();
    assert_ne!(moved, first, "前提: 動かした");
    let front = fixture.harness.ctx.top_layer_id();
    assert!(front.is_some());

    // すでに前にあるときに選んでも、開いたままで動かない
    fixture.open_tempo_window_from_the_menu();
    assert_eq!(fixture.tempo_window_count(), 1);
    assert_eq!(fixture.tempo_window_rect(), moved);
    assert_eq!(fixture.harness.ctx.top_layer_id(), front);

    // 別のウィンドウを手前に開いてから選ぶと、前に出る
    fixture.click_menu("ヘルプ");
    fixture.press("ライセンス表記");
    assert_ne!(
        fixture.harness.ctx.top_layer_id(),
        front,
        "前提: 後ろになる"
    );
    fixture.open_tempo_window_from_the_menu();
    assert_eq!(fixture.tempo_window_count(), 1);
    assert_eq!(fixture.tempo_window_rect(), moved, "位置は変わらない");
    assert_eq!(fixture.harness.ctx.top_layer_id(), front, "前に出る");
}

#[test]
fn a5_the_menu_commits_a_typed_bpm() {
    let mut fixture = Fixture::new("tw-a5-commit");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    fixture.type_tempo("90");
    assert_eq!(fixture.bpms(), [120.0], "前提: まだ確定していない");

    fixture.open_tempo_window_from_the_menu();

    assert!(fixture.tempo_window_open(), "開いたまま");
    assert_eq!(fixture.bpms(), [90.0]);
}

#[test]
fn a6_a_window_opened_from_the_menu_closes_from_each_control() {
    let mut fixture = Fixture::new("tw-a6");
    fixture.set_bpm(0.0, 120.0);
    for close in ["120 BPM", "4/4", "Close window"] {
        fixture.open_tempo_window_from_the_menu();
        assert!(fixture.tempo_window_open(), "{close}: メニューで開く");
        fixture.click_button(close);
        assert!(!fixture.tempo_window_open(), "{close} で閉じる");
        // BPM のボタンは、閉じていれば開き、開いていれば閉じる
        fixture.open_tempo_window("120 BPM");
        fixture.press("120 BPM");
        assert!(!fixture.tempo_window_open(), "もう一度押すと閉じる");
    }
}
