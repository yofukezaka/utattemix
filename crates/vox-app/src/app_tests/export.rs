//! 書き出しの設定画面、「ファイル」メニューとガイドの ④-1 の入口、書き出しの開始と上書きの確認、進み具合と結果の
//! 画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f149-export-ui.md` の検証項目 V1〜V12 と、
//! 実装計画の Review Focus)。
//!
//! 期待値は design doc の `### 文言` の literal。 ただし使用中の音源の文の 1 文目は、実装計画の
//! 「実装計画で決めたこと」の literal。

use std::collections::BTreeMap;
use std::thread::ThreadId;

use egui::accesskit::{Role, Toggled};
use egui::{Key, Rect};
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::test_doubles::stop::StopSignal;
use vox_core::test_estimator::{GatedKaraokeAnalyzer, GatedVocalAligner};
use vox_core::{
    AlignmentReport, AlignmentSearch, Command, ExportFailure, FrameOffset, JobId, JobKind,
    JobStatus, KeyAnalysis, KeyCandidate, KeyMode, MusicalKey, NoAlignment, ReportOutcome,
    SessionEvent, TempoAnalysis, TempoSection, TempoSections, TrackId, ViewSettings,
};
use vox_testkit::wav_f32;

use super::autosave::stopped_write_scene;
use super::disabled_reasons_notes::{blocked, open};
use super::guide::two_note_wav;
use super::loop_range::one_second_fixture;
use super::project::{CONFIRM, file_names, make_project};
use super::timing_nudge::rows_below_name;
use super::*;
use crate::export_window::{BitDepth, ExportView, ExportWindow};
use crate::guide::{CoverVocalStep, ExportStep, GuideStage, KaraokeStep};
use crate::test_shapes::text_styles;

pub(super) const TITLE: &str = "MIX 音源を書き出す";
const MENU: &str = "MIX 音源を書き出す…";
pub(super) const EXPORT: &str = "書き出す…";
const CLOSE: &str = "閉じる";
const RANGE: &str = "範囲";
const RATE: &str = "サンプルレート";
pub(super) const DEPTH: &str = "ビット深度";
const CHANNELS: &str = "チャンネル";
const DITHER: &str = "小さな音のざらつきを抑える（ディザ）";

const NO_AUDIBLE: &str = "音が出るトラックがないため、書き出せません。 音源を読み込むか、トラックのミュートを外してください。";
const TOO_MANY: &str = "音が出るトラックが多すぎるため、書き出せません。 使わないトラックをミュートして、256 本以下にしてください。";
const EMPTY_RANGE: &str = "書き出す範囲の長さが 0 秒のため、書き出せません。 トラックの開始位置が曲の頭より前に行き過ぎていないか、読み込んだ音源が空でないか確かめてください。";
const TOO_LARGE: &str = "ファイルが WAV の上限の 4 GB を超えるため、書き出せません。 範囲を短くするか、サンプルレートかビット深度を下げてください。";
const ONLY_ORIGINAL: &str = "書き出せるトラックがありません。 オリジナルのトラックは、書き出す音源に入りません。 カラオケ音源か歌ってみたボーカルを読み込んでください。";
const ORIGINAL_NOTICE: &str = "オリジナルは書き出されません";

fn missing(name: &str) -> String {
    format!(
        "「{name}」の音源が見つからないか、読み込めないため、書き出せません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください。 使わないトラックなら、ミュートしてください。"
    )
}

fn analyzing(name: &str) -> String {
    format!("「{name}」の解析がまだ終わっていません。 終わってから書き出すのをおすすめします。")
}

/// 書き出しの設定画面の中のラベル (上から)。 画面がなければ失敗する。
#[track_caller]
fn window_labels<S>(harness: &Harness<'_, S>) -> Vec<String> {
    let window = harness.query_by_role_and_label(Role::Window, TITLE);
    assert!(window.is_some(), "書き出しの設定画面が開いている");
    let mut labels: Vec<(f32, String)> = window
        .into_iter()
        .flat_map(|window| window.children_recursive().collect::<Vec<_>>())
        .filter(|node| node.accesskit_node().role() == Role::Label)
        .filter_map(|node| Some((node.rect().top(), node_text(&node)?)))
        .collect();
    labels.sort_by(|a, b| a.0.total_cmp(&b.0));
    labels.into_iter().map(|(_, text)| text).collect()
}

impl Fixture {
    /// 「ファイル」>「MIX 音源を書き出す…」を選ぶ (再生中でも使える)。
    #[track_caller]
    pub(super) fn open_export(&mut self) {
        self.click_menu("ファイル");
        let item = self.menu_item(MENU);
        assert!(item.is_some(), "「{MENU}」の項目がある");
        if let Some(item) = item {
            item.click();
        }
        self.harness.run_steps(3);
    }

    pub(super) fn export_window_count(&self) -> usize {
        self.harness
            .query_all_by_role_and_label(Role::Window, TITLE)
            .count()
    }

    /// 書き出しの設定画面の中の、役割が `role` で文言が `text` のノード。
    pub(super) fn export_node(&self, role: Role, text: &str) -> Option<egui_kittest::Node<'_>> {
        self.harness
            .query_by_role_and_label(Role::Window, TITLE)?
            .children_recursive()
            .find(|node| {
                node.accesskit_node().role() == role && node_text(node).as_deref() == Some(text)
            })
    }

    /// 書き出しの設定画面の中のラベル (上から)。 画面がなければ失敗する。
    #[track_caller]
    fn export_labels(&self) -> Vec<String> {
        window_labels(&self.harness)
    }

    #[track_caller]
    pub(super) fn export_button_disabled(&self, label: &str) -> bool {
        let button = self.export_node(Role::Button, label);
        assert!(button.is_some(), "画面に「{label}」のボタンがある");
        button.is_some_and(|button| button.accesskit_node().is_disabled())
    }

    #[track_caller]
    pub(super) fn press_export_button(&mut self, label: &str) {
        let button = self.export_node(Role::Button, label);
        assert!(button.is_some(), "画面に「{label}」のボタンがある");
        if let Some(button) = button {
            button.click();
        }
        self.harness.run_steps(3);
    }

    /// 書き出せない理由がないこと (`書き出す…` が有効)。
    #[track_caller]
    fn assert_can_export(&self, what: &str) {
        assert!(!self.export_button_disabled(EXPORT), "{what}");
        let refused: Vec<String> = self
            .export_labels()
            .into_iter()
            .filter(|label| label.contains("書き出せません"))
            .collect();
        assert_eq!(refused, Vec::<String>::new(), "{what}");
    }

    /// 書き出せない理由が `reason` だけで、`書き出す…` が無効であること。
    #[track_caller]
    fn assert_refused(&self, reason: &str, what: &str) {
        assert!(self.export_button_disabled(EXPORT), "{what}");
        let refused: Vec<String> = self
            .export_labels()
            .into_iter()
            .filter(|label| label.contains("書き出せません"))
            .collect();
        assert_eq!(refused, [reason], "{what}");
    }

    /// コンボボックス `combo` に選ばれている文言。
    #[track_caller]
    pub(super) fn selected(&self, combo: &str) -> String {
        let text = self.combo_text(combo);
        assert!(text.is_some(), "「{combo}」の選択がある");
        text.unwrap_or_default()
    }

    /// コンボボックス `combo` の選択肢の (文言, 選べるか)。 開いた一覧は閉じる。
    #[track_caller]
    fn choice_states(&mut self, combo: &str) -> Vec<(String, bool)> {
        self.combo_choices(combo);
        let states = self
            .popup_choices()
            .into_iter()
            .map(|node| {
                let access = node.accesskit_node();
                (access.label().unwrap_or_default(), !access.is_disabled())
            })
            .collect();
        self.harness.key_press(Key::Escape);
        self.harness.run_steps(3);
        states
    }

    /// コンボボックス `combo` で、文言 `choice` の選択肢を選ぶ。
    #[track_caller]
    pub(super) fn choose_export(&mut self, combo: &str, choice: &str) {
        let choices = self.combo_choices(combo);
        let target = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(choice));
        assert!(
            target.is_some(),
            "{combo} の選択肢に「{choice}」がある: {choices:?}"
        );
        if let Some(target) = target {
            target.click();
        }
        self.harness.run_steps(3);
    }

    /// ディザのチェックの (状態, 選べるか)。
    #[track_caller]
    fn dither(&self) -> (Option<Toggled>, bool) {
        let check = self.export_node(Role::CheckBox, DITHER);
        assert!(check.is_some(), "ディザのチェックがある");
        check.map_or((None, false), |check| {
            let access = check.accesskit_node();
            (access.toggled(), !access.is_disabled())
        })
    }

    #[track_caller]
    fn click_dither(&mut self) {
        let check = self.export_node(Role::CheckBox, DITHER);
        assert!(check.is_some(), "ディザのチェックがある");
        if let Some(check) = check {
            check.click();
        }
        self.harness.run_steps(3);
    }

    /// 画面の操作を通さずに、範囲選択を置いて描き直す。
    pub(super) fn select_range(&mut self, start: f64, end: f64) {
        self.harness
            .state_mut()
            .put_selection_for_test(Seconds(start), Seconds(end));
        self.harness.run_steps(3);
    }

    /// 画面の操作を通さずにコマンドを適用して描き直す。
    #[track_caller]
    fn edit_and_draw(&mut self, command: Command) {
        assert!(self.session_mut().apply(command), "操作が効く");
        self.harness.run_steps(3);
    }

    /// 長さ 100 フレーム、8000 Hz の音源を、役割 `role_item` で読み込む。
    pub(super) fn load_short(&mut self, role_item: &str, name: &str) {
        let path = self.tmp.write(name, &wav_pcm16(1, 8000, &[1000; 100]));
        self.start_load(role_item, &path);
        self.wait_jobs_and_reopen();
    }

    /// 設定フォルダのファイルの (名前, 中身)。
    fn settings_files(&self) -> BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(self.tmp.path().join("settings"))
            .map(|entries| {
                entries
                    .map(|entry| {
                        let entry = entry.unwrap();
                        (
                            entry.file_name().to_string_lossy().into_owned(),
                            std::fs::read(entry.path()).unwrap(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

// ---- V1: 入口 ----

#[test]
fn v1_the_menu_opens_one_window_and_brings_it_to_the_front() {
    let mut fixture = Fixture::new("ex-v1");
    fixture.show_detail();
    fixture.load_and_select("sine.wav", 8000, 80000);
    assert_eq!(fixture.export_window_count(), 0);

    fixture.open_export();
    assert_eq!(fixture.export_window_count(), 1);
    let front = fixture.harness.ctx.top_layer_id();
    assert!(front.is_some());

    // 別のウィンドウを手前に開いてから、もう一度選ぶ
    fixture.click_menu("ヘルプ");
    fixture.press("ライセンス表記");
    assert_ne!(fixture.harness.ctx.top_layer_id(), front);
    fixture.open_export();
    assert_eq!(fixture.export_window_count(), 1);
    assert_eq!(fixture.harness.ctx.top_layer_id(), front);

    // 開いたまま、再生が始まり、音量を変えられる
    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    assert!(fixture.session().is_playing());
    let start = fixture.volume_slider_at(0.5);
    let end = fixture.volume_slider_at(0.75);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run_steps(2);
    fixture.harness.hover_at(end);
    fixture.harness.run_steps(2);
    fixture.harness.drop_at(end);
    fixture.harness.run_steps(2);
    let volume = fixture.track_at(0).volume_db;
    assert!((volume - -10.5).abs() < 0.5, "音量: {volume}");
    assert!(fixture.session().is_playing());
    assert_eq!(fixture.export_window_count(), 1);
}

#[test]
fn the_window_shows_the_fixed_texts_from_top_to_bottom() {
    let mut fixture = Fixture::new("ex-texts");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();

    // コンボボックスの名前もラベルとして並ぶ。 並びは feature doc の `### 設定画面` の順
    assert_eq!(fixture.export_labels(), [RANGE, RATE, DEPTH, CHANNELS]);
    let dither = fixture
        .export_node(Role::CheckBox, DITHER)
        .map(|n| n.rect());
    let export = fixture.export_node(Role::Button, EXPORT).map(|n| n.rect());
    let close = fixture.export_node(Role::Button, CLOSE).map(|n| n.rect());
    let (Some(dither), Some(export), Some(close)) = (dither, export, close) else {
        panic!("ディザ・ボタンがある");
    };
    assert!(dither.bottom() <= export.top());
    assert!(export.right() <= close.left());

    assert_eq!(
        fixture.choice_states(DEPTH),
        [
            ("24 bit".to_string(), true),
            ("16 bit".to_string(), true),
            ("32 bit float".to_string(), true),
        ]
    );
    assert_eq!(
        fixture.choice_states(CHANNELS),
        [
            ("ステレオ".to_string(), true),
            ("モノラル".to_string(), true),
        ]
    );
}

// ---- V2: 既定値と、覚える値 ----

#[test]
fn v2_the_choices_start_at_the_defaults_and_stay_until_the_app_closes() {
    let assert_defaults = |fixture: &Fixture| {
        assert_eq!(fixture.selected(RANGE), "曲全体");
        assert_eq!(fixture.selected(RATE), "ボーカル音源に合わせる（8 kHz）");
        assert_eq!(fixture.selected(DEPTH), "24 bit");
        assert_eq!(fixture.selected(CHANNELS), "ステレオ");
        assert_eq!(fixture.dither(), (Some(Toggled::False), true));
    };
    let mut fixture = Fixture::new("ex-v2");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    let saved = fixture.save_as("p0");
    // 「最近使ったプロジェクト」は別のスレッドが書く
    let recent = fixture.tmp.path().join("settings/recent_projects.json");
    let deadline = Instant::now() + WAIT_LIMIT;
    while !recent.exists() {
        fixture.harness.step();
        assert!(
            Instant::now() < deadline,
            "最近使ったプロジェクトが書かれない"
        );
        std::thread::yield_now();
    }
    let settings = fixture.settings_files();
    assert!(settings.contains_key("recent_projects.json"));

    fixture.open_export();
    assert_defaults(&fixture);

    fixture.choose_export(RATE, "48 kHz");
    fixture.choose_export(DEPTH, "16 bit");
    fixture.choose_export(CHANNELS, "モノラル");
    fixture.click_dither();
    let assert_changed = |fixture: &Fixture, what: &str| {
        assert_eq!(fixture.selected(RATE), "48 kHz", "{what}");
        assert_eq!(fixture.selected(DEPTH), "16 bit", "{what}");
        assert_eq!(fixture.selected(CHANNELS), "モノラル", "{what}");
        assert_eq!(fixture.dither(), (Some(Toggled::False), true), "{what}");
    };
    assert_changed(&fixture, "変えた直後");

    fixture.press_export_button(CLOSE);
    assert_eq!(fixture.export_window_count(), 0);
    fixture.open_export();
    assert_changed(&fixture, "閉じて開いた後");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    fixture.open_export();
    assert_changed(&fixture, "新規の後");

    fixture.dialog.push_folder(Some(saved));
    fixture.file_item("開く…");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    // 題の横の閉じるボタンでも閉じる
    fixture.click_button("Close window");
    assert_eq!(fixture.export_window_count(), 0);
    fixture.open_export();
    assert_changed(&fixture, "開くの後");

    assert_eq!(fixture.settings_files(), settings);

    let mut restarted = Fixture::new("ex-v2-restart");
    restarted.load_short("歌ってみたボーカル", "v.wav");
    restarted.open_export();
    assert_defaults(&restarted);
}

// ---- V3: ディザ ----

#[test]
fn v3_the_dither_is_remembered_for_each_depth() {
    let on = (Some(Toggled::True), true);
    let off = (Some(Toggled::False), true);
    let mut fixture = Fixture::new("ex-v3");
    fixture.open_export();
    assert_eq!(fixture.dither(), off, "24 bit の既定");
    fixture.choose_export(DEPTH, "16 bit");
    assert_eq!(fixture.dither(), on, "16 bit の既定");

    fixture.click_dither();
    assert_eq!(fixture.dither(), off, "16 bit で外す");
    fixture.choose_export(DEPTH, "24 bit");
    assert_eq!(fixture.dither(), off, "24 bit は変わらない");
    fixture.click_dither();
    assert_eq!(fixture.dither(), on, "24 bit で付ける");
    fixture.choose_export(DEPTH, "16 bit");
    assert_eq!(fixture.dither(), off, "16 bit は外したまま");
    fixture.click_dither();
    fixture.choose_export(DEPTH, "24 bit");
    assert_eq!(fixture.dither(), on, "24 bit は付けたまま");

    fixture.choose_export(DEPTH, "32 bit float");
    assert_eq!(fixture.dither(), (Some(Toggled::False), false));
    // 無効のチェックは押しても変わらない
    fixture.click_dither();
    assert_eq!(fixture.dither(), (Some(Toggled::False), false));
    fixture.choose_export(DEPTH, "24 bit");
    assert_eq!(fixture.dither(), on, "24 bit の値は残る");
    fixture.choose_export(DEPTH, "16 bit");
    assert_eq!(fixture.dither(), on, "16 bit の値は残る");
}

// ---- V4: 範囲 ----

fn states(expected: &[(&str, bool)]) -> Vec<(String, bool)> {
    expected
        .iter()
        .map(|&(text, enabled)| (text.to_string(), enabled))
        .collect()
}

#[test]
fn v4_the_ranges_can_be_chosen_only_when_they_exist() {
    // 長さ 1 秒、8000 Hz のボーカル
    let mut fixture = one_second_fixture("ex-v4");
    fixture.open_export();
    let none = [("曲全体", true), ("選択範囲", false), ("ループ範囲", false)];
    assert_eq!(fixture.choice_states(RANGE), states(&none));

    fixture.select_range(1.0, 2.0);
    assert_eq!(
        fixture.choice_states(RANGE),
        states(&none),
        "曲の終わりちょうどから始まる"
    );
    // 1 フレーム (1/8000 秒) 前から
    fixture.select_range(0.999875, 2.0);
    assert_eq!(
        fixture.choice_states(RANGE),
        states(&[
            ("曲全体", true),
            ("選択範囲（0:01.000〜0:01.000）", true),
            ("ループ範囲", false),
        ])
    );

    // 選んだ後に消すと曲全体に戻り、もう一度作っても戻らない
    fixture.select_range(0.2, 0.5);
    fixture.choose_export(RANGE, "選択範囲（0:00.200〜0:00.500）");
    assert_eq!(fixture.selected(RANGE), "選択範囲（0:00.200〜0:00.500）");
    // 選んだまま引き直すと、時刻が変わる
    fixture.drag_ruler_x(60.0, 80.0);
    assert_eq!(fixture.selected(RANGE), "選択範囲（0:00.600〜0:00.800）");
    let outside = fixture.ruler_pos(90.0);
    fixture.click_at(outside);
    assert_eq!(fixture.app().selection(), None);
    assert_eq!(fixture.selected(RANGE), "曲全体");
    fixture.select_range(0.2, 0.5);
    assert_eq!(fixture.selected(RANGE), "曲全体");

    // 画面を閉じている間に消えても同じ
    fixture.choose_export(RANGE, "選択範囲（0:00.200〜0:00.500）");
    fixture.press_export_button(CLOSE);
    fixture.click_at(outside);
    assert_eq!(fixture.app().selection(), None);
    fixture.select_range(0.2, 0.5);
    fixture.open_export();
    assert_eq!(fixture.selected(RANGE), "曲全体");

    // ループ範囲は、ループ再生がオフでも選べる
    fixture.put_loop_range(0.2, 0.5);
    assert!(!fixture.session().is_looping());
    fixture.choose_export(RANGE, "ループ範囲（0:00.200〜0:00.500）");
    assert_eq!(fixture.selected(RANGE), "ループ範囲（0:00.200〜0:00.500）");
    assert!(fixture.session_mut().set_loop_range(None));
    fixture.harness.run_steps(3);
    assert_eq!(fixture.selected(RANGE), "曲全体");
    fixture.put_loop_range(0.2, 0.5);
    assert_eq!(fixture.selected(RANGE), "曲全体");
}

#[test]
fn v4_turning_the_loop_on_moves_the_selection_to_the_loop_range() {
    let mut fixture = one_second_fixture("ex-v4-loop");
    fixture.select_range(0.25, 0.5);
    fixture.open_export();
    fixture.choose_export(RANGE, "選択範囲（0:00.250〜0:00.500）");

    fixture.press("ループ再生");

    assert!(fixture.session().is_looping());
    assert_eq!(fixture.selected(RANGE), "曲全体");
    assert_eq!(
        fixture.choice_states(RANGE),
        states(&[
            ("曲全体", true),
            ("選択範囲", false),
            ("ループ範囲（0:00.250〜0:00.500）", true),
        ])
    );
}

// ---- V5: 合わせるレート ----

#[test]
fn v5_the_matched_rate_shows_its_value() {
    let cases = [
        (
            Some("歌ってみたボーカル"),
            "ボーカル音源に合わせる（8 kHz）",
        ),
        (
            Some("カラオケ音源"),
            "最初のトラックの音源に合わせる（8 kHz）",
        ),
        (None, "最初のトラックの音源に合わせる"),
    ];
    for (role, label) in cases {
        let mut fixture = Fixture::new("ex-v5");
        if let Some(role) = role {
            fixture.load_short(role, "v.wav");
        }
        fixture.open_export();
        assert_eq!(fixture.selected(RATE), label);
        let choices: Vec<(String, bool)> = [
            label,
            "44.1 kHz",
            "48 kHz",
            "88.2 kHz",
            "96 kHz",
            "176.4 kHz",
            "192 kHz",
        ]
        .into_iter()
        .map(|text| (text.to_string(), true))
        .collect();
        assert_eq!(fixture.choice_states(RATE), choices);
    }
}

// ---- f222: オリジナルのトラック ----

// f222: オリジナルのトラックは書き出さないので、先に読み込んでミュートを外していても、合わせるレートを決めない
#[test]
fn t7_the_original_track_does_not_decide_the_rate() {
    let mut fixture = Fixture::new("ex-t9");
    fixture.load_short("オリジナル音源", "original.wav");
    // オリジナルはミュートして加わるので外す
    let original = fixture.track_id(0);
    assert!(fixture.session_mut().apply(vox_core::Command::SetMute {
        track: original,
        on: false,
    }));
    let karaoke = fixture
        .tmp
        .write("karaoke.wav", &wav_pcm16(1, 16_000, &[1000; 200]));
    fixture.start_load("カラオケ音源", &karaoke);
    fixture.wait_jobs_and_reopen();

    fixture.open_export();
    assert_eq!(
        fixture.selected(RATE),
        "最初のトラックの音源に合わせる（16 kHz）"
    );
}

impl Fixture {
    /// 長さ `frames` フレーム、8000 Hz の音源を、役割「オリジナル音源」で読み込む (ミュートして加わる)。
    fn load_original(&mut self, frames: usize) {
        let path = self
            .tmp
            .write("o.wav", &wav_pcm16(1, 8000, &vec![500; frames]));
        self.start_load("オリジナル音源", &path);
        self.wait_jobs_and_reopen();
    }
}

#[test]
fn an_audible_original_track_shows_the_notice_and_keeps_the_button() {
    let mut fixture = Fixture::new("ex-original-notice");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.load_original(100);
    let original = fixture.track_id(1);
    fixture.open_export();
    let shown = |fixture: &Fixture| {
        fixture
            .export_labels()
            .contains(&ORIGINAL_NOTICE.to_string())
    };
    assert!(!shown(&fixture), "ミュートのオリジナル");

    fixture.edit_and_draw(Command::SetMute {
        track: original,
        on: false,
    });
    assert!(shown(&fixture), "{:?}", fixture.export_labels());
    fixture.assert_can_export("オリジナルが聴こえる");

    fixture.edit_and_draw(Command::SetMute {
        track: original,
        on: true,
    });
    assert!(!shown(&fixture), "ミュートに戻す");
}

#[test]
fn the_original_notice_sits_between_the_recommendation_and_the_reason() {
    // 3 つを直接渡す
    let mut harness = alone(&["理由"], true);
    harness.state_mut().view.analyzing = vec!["勧め".to_string()];
    harness.state_mut().view.original_audible = true;
    harness.run();
    assert_eq!(
        window_labels(&harness),
        [
            RANGE,
            RATE,
            DEPTH,
            CHANNELS,
            "勧め",
            ORIGINAL_NOTICE,
            "理由"
        ]
    );

    // 画面の操作で 3 つがそろう: 解析の途中の歌ってみた、ミュートを外したオリジナル、長さのない範囲
    let (mut fixture, gate) = Fixture::with_gate("ex-original-order", false);
    fixture.load_voice("v.wav");
    fixture.load_original(100);
    let (voice, original) = (fixture.track_id(0), fixture.track_id(1));
    fixture.edit_and_draw(Command::SetMute {
        track: original,
        on: false,
    });
    fixture.edit_and_draw(Command::SetOffset {
        track: voice,
        samples: FrameOffset(-1_000_000),
    });
    assert!(fixture.session_mut().start_analysis(voice).is_some());
    fixture.wait_started(&gate);
    fixture.open_export();
    assert_eq!(
        fixture.export_labels(),
        [
            RANGE.to_string(),
            RATE.to_string(),
            DEPTH.to_string(),
            CHANNELS.to_string(),
            analyzing("v"),
            ORIGINAL_NOTICE.to_string(),
            EMPTY_RANGE.to_string(),
        ]
    );
    gate.release();
    fixture.wait_jobs();
}

#[test]
fn a_range_that_only_the_original_track_reaches_cannot_be_chosen() {
    const NO_SELECTION_IN_SONG: &str = "タイムラインで、曲の中の範囲を選ぶと使えます";
    const NO_LOOP_IN_SONG: &str = "曲の中にループ範囲を決めると使えます";
    // 歌ってみたは 1 秒、オリジナルは 2 秒 (どちらも 8000 Hz)
    let mut fixture = one_second_fixture("ex-original-range");
    fixture.load_original(16_000);
    fixture.open_export();

    // 1 フレーム (1/8000 秒) 前から
    fixture.select_range(0.999875, 1.5);
    fixture.put_loop_range(0.999875, 1.5);
    assert_eq!(fixture.export_range_shown("選択範囲"), open());
    assert_eq!(fixture.export_range_shown("ループ範囲"), open());
    fixture.select_range(1.0, 1.5);
    fixture.put_loop_range(1.0, 1.5);
    assert_eq!(
        fixture.export_range_shown("選択範囲"),
        blocked(NO_SELECTION_IN_SONG)
    );
    assert_eq!(
        fixture.export_range_shown("ループ範囲"),
        blocked(NO_LOOP_IN_SONG)
    );

    fixture.select_range(0.2, 0.5);
    fixture.choose_export(RANGE, "選択範囲（0:00.200〜0:00.500）");
    fixture.select_range(1.2, 1.5);
    assert_eq!(fixture.selected(RANGE), "曲全体", "選択範囲");

    fixture.put_loop_range(0.2, 0.5);
    fixture.choose_export(RANGE, "ループ範囲（0:00.200〜0:00.500）");
    fixture.put_loop_range(1.2, 1.5);
    assert_eq!(fixture.selected(RANGE), "曲全体", "ループ範囲");
}

#[test]
fn only_original_tracks_show_their_own_reason() {
    let mut fixture = Fixture::new("ex-original-only");
    fixture.load_original(100);
    fixture.open_export();
    let assert_only_original = |fixture: &Fixture, notices: &[&str]| {
        assert!(fixture.export_button_disabled(EXPORT));
        let labels = fixture.export_labels();
        // 名前の 4 つの後が、勧めと理由の欄
        assert_eq!(labels[4..], *notices);
    };
    assert_only_original(&fixture, &[ONLY_ORIGINAL]);

    let original = fixture.track_id(0);
    fixture.edit_and_draw(Command::SetMute {
        track: original,
        on: false,
    });
    assert_only_original(&fixture, &[ORIGINAL_NOTICE, ONLY_ORIGINAL]);
}

// ---- V7: 書き出せない理由 ----

#[test]
fn v7_no_audible_track_disables_the_button() {
    let mut fixture = Fixture::new("ex-v7-none");
    fixture.open_export();
    fixture.assert_refused(NO_AUDIBLE, "トラックがない");

    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.assert_can_export("読み込んだ後");

    let track = fixture.track_id(0);
    fixture.edit_and_draw(Command::SetMute { track, on: true });
    fixture.assert_refused(NO_AUDIBLE, "ミュート");
    fixture.edit_and_draw(Command::SetMute { track, on: false });
    fixture.assert_can_export("ミュートを外す");
}

/// 音源のファイルを消した `count` 本のトラックを持つプロジェクトを開く。 トラックの名前は `s0`、`s1`、…。
fn open_with_missing_sources(fixture: &mut Fixture, count: usize, removed: usize) {
    let paths: Vec<PathBuf> = (0..count)
        .map(|index| {
            fixture.tmp.write(
                &format!("s{index}.wav"),
                &silent_wav(1, &[(0, index as i16 + 1)]),
            )
        })
        .collect();
    let sources: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let project = make_project(fixture.tmp.path(), "p", &sources, &[]);
    for path in &paths[..removed] {
        std::fs::remove_file(path).unwrap();
    }
    fixture.dialog.push_folder(Some(project));
    fixture.file_item("開く…");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), count);
}

#[test]
fn v7_a_missing_source_disables_the_button() {
    let mut fixture = Fixture::new("ex-v7-missing");
    open_with_missing_sources(&mut fixture, 2, 1);
    fixture.open_export();
    fixture.assert_refused(&missing("s0"), "参照切れ");

    fixture.edit_and_draw(Command::SetMute {
        track: TrackId(1),
        on: true,
    });
    fixture.assert_can_export("参照切れのトラックをミュート");
}

#[test]
fn many_missing_tracks_keep_the_buttons_on_the_screen() {
    let mut fixture = Fixture::new("ex-v7-many-missing");
    open_with_missing_sources(&mut fixture, 30, 30);
    fixture.open_export();

    let reasons: Vec<String> = fixture
        .export_labels()
        .into_iter()
        .filter(|label| label.contains("書き出せません"))
        .collect();
    let expected: Vec<String> = (0..30).map(|index| missing(&format!("s{index}"))).collect();
    assert_eq!(reasons, expected);
    let screen: Rect = fixture.harness.ctx.content_rect();
    for label in [EXPORT, CLOSE] {
        let rect = fixture
            .export_node(Role::Button, label)
            .map(|node| node.rect());
        assert!(
            rect.is_some_and(|rect| screen.contains_rect(rect)),
            "{label}: {rect:?} は {screen:?} の中"
        );
    }
    // 理由の欄は高さ 140 px まで。 ディザのチェックとボタンの間は、欄の上の 4 px、欄、ボタンの行の上の 24 px になる
    let dither = fixture
        .export_node(Role::CheckBox, DITHER)
        .map(|n| n.rect());
    let export = fixture.export_node(Role::Button, EXPORT).map(|n| n.rect());
    let (Some(dither), Some(export)) = (dither, export) else {
        panic!("ディザのチェックとボタンがある");
    };
    let between = export.top() - dither.bottom();
    assert!((167.0..=169.0).contains(&between), "間の高さ: {between}");
}

#[test]
fn v7_a_range_of_no_length_disables_the_button() {
    let mut fixture = Fixture::new("ex-v7-empty");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();
    let track = fixture.track_id(0);

    fixture.edit_and_draw(Command::SetOffset {
        track,
        samples: FrameOffset(-100),
    });
    fixture.assert_refused(EMPTY_RANGE, "終わりが曲の頭ちょうど");
    fixture.edit_and_draw(Command::SetOffset {
        track,
        samples: FrameOffset(-99),
    });
    fixture.assert_can_export("終わりが 1 フレーム後ろ");
}

#[test]
fn v7_a_file_over_4_gb_disables_the_button() {
    let mut fixture = Fixture::new("ex-v7-large");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    let track = fixture.track_id(0);
    // 開始位置を上限の 3600 秒にする。 32 bit float のステレオは、192 kHz で 4 GB を超え、44.1 kHz で超えない
    fixture.edit_and_draw(Command::SetOffset {
        track,
        samples: FrameOffset(28_800_000),
    });
    fixture.open_export();
    fixture.choose_export(DEPTH, "32 bit float");

    fixture.choose_export(RATE, "192 kHz");
    fixture.assert_refused(TOO_LARGE, "192 kHz");
    fixture.choose_export(RATE, "44.1 kHz");
    fixture.assert_can_export("44.1 kHz");
}

#[test]
fn v7_more_than_256_tracks_disable_the_button() {
    let mut fixture = Fixture::new("ex-v7-tracks");
    fixture.load_short("カラオケ音源", "k.wav");
    let source = fixture.track_at(0).source;
    let add = |fixture: &mut Fixture| {
        assert!(fixture.session_mut().apply(Command::AddTrack {
            role: TrackRole::Karaoke,
            source,
            name: "copy".to_string(),
        }));
    };
    for _ in 1..256 {
        add(&mut fixture);
    }
    assert_eq!(fixture.track_count(), 256);
    fixture.open_export();
    fixture.assert_can_export("256 本");

    add(&mut fixture);
    fixture.harness.run_steps(3);
    fixture.assert_refused(TOO_MANY, "257 本");
}

fn assert_recommends(fixture: &Fixture, name: &str) {
    assert!(
        fixture.export_labels().contains(&analyzing(name)),
        "{:?}",
        fixture.export_labels()
    );
    fixture.assert_can_export("解析の途中");
}

fn assert_no_recommendation(fixture: &Fixture) {
    let recommendations: Vec<String> = fixture
        .export_labels()
        .into_iter()
        .filter(|label| label.contains("おすすめします"))
        .collect();
    assert_eq!(recommendations, Vec::<String>::new());
}

#[test]
fn v7_a_running_analysis_only_recommends_waiting() {
    // 音符の解析
    let (mut fixture, gate) = Fixture::with_gate("ex-v7-notes", false);
    fixture.load_voice("v.wav");
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().start_analysis(track).is_some());
    fixture.wait_started(&gate);
    fixture.open_export();
    assert_recommends(&fixture, "v");
    gate.release();
    fixture.wait_jobs();
    assert_no_recommendation(&fixture);

    // テンポとキーの判定
    let key = |tonic| KeyCandidate {
        key: MusicalKey::new(tonic, KeyMode::Major).expect("主音の番号は 0 以上 11 以下"),
        correlation: 0.9,
    };
    let sections = TempoSections::new(vec![TempoSection {
        start: None,
        bpm: 114.0,
        bar_start: Seconds(0.0),
        on_detected_beats: false,
    }])
    .expect("区切りの条件を満たす");
    let judge = GatedKaraokeAnalyzer::new(
        TempoAnalysis::Detected(sections),
        KeyAnalysis::Detected([key(4), key(11), key(9)]),
    );
    let analyzer = Arc::clone(&judge);
    let mut fixture = Fixture::with_config("ex-v7-judge", move |config, _| {
        config.karaoke_analyzer = Some(analyzer);
    });
    fixture.load_short("カラオケ音源", "k.wav");
    assert!(fixture.session_mut().start_karaoke_analysis().is_some());
    judge.wait_entered(1);
    fixture.open_export();
    assert_recommends(&fixture, "k");
    judge.release();
    fixture.wait_jobs();
    assert_no_recommendation(&fixture);

    // 歌い出しの探索
    let aligner = GatedVocalAligner::new(AlignmentSearch::NotFound(NoAlignment::TooFewNotes));
    let search = Arc::clone(&aligner);
    let mut fixture = Fixture::with_config("ex-v7-align", move |config, _| {
        config.vocal_aligner = Some(search);
    });
    fixture.load_short("カラオケ音源", "k.wav");
    let path = fixture.tmp.write("v.wav", &two_note_wav());
    fixture.load(&path);
    let vocal = fixture.track_id(1);
    assert!(fixture.session_mut().start_analysis(vocal).is_some());
    fixture.wait_jobs();
    assert!(fixture.session_mut().start_vocal_alignment(vocal).is_some());
    aligner.wait_entered(1);
    fixture.open_export();
    assert_recommends(&fixture, "v");
    aligner.release();
    fixture.wait_jobs();
    assert_no_recommendation(&fixture);
}

// ---- モーダルと終了の待ち ----

#[test]
fn the_window_does_not_respond_while_a_modal_or_the_shutdown_is_in_progress() {
    let assert_responds = |fixture: &Fixture, responds: bool, what: &str| {
        for label in [EXPORT, CLOSE] {
            assert_eq!(
                fixture.export_button_disabled(label),
                !responds,
                "{what}: {label}"
            );
        }
    };

    // 確認のダイアログ
    let mut fixture = Fixture::new("ex-modal");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();
    assert_responds(&fixture, true, "確認の前");
    fixture.file_item("新規プロジェクト");
    assert!(fixture.has_label(CONFIRM));
    assert_responds(&fixture, false, "確認の間");
    fixture.press_export_button(CLOSE);
    assert_eq!(fixture.export_window_count(), 1);
    fixture.press_export_button(EXPORT);
    assert_eq!(fixture.dialog.export_calls(), 0, "確認の間は始めない");
    fixture.click_button("キャンセル");
    assert!(!fixture.has_label(CONFIRM));
    assert_responds(&fixture, true, "確認の後");

    // 終了の待ち
    let (mut fixture, stop) = stopped_write_scene("ex-shutdown");
    fixture.open_export();
    assert_responds(&fixture, true, "閉じる要求の前");
    fixture.push_close();
    fixture.harness.step();
    fixture.harness.run_steps(2);
    assert_responds(&fixture, false, "終了の待ち");
    fixture.press_export_button(CLOSE);
    assert_eq!(fixture.export_window_count(), 1);
    assert!(fixture.session().autosave_in_flight());
    stop.release();
}

// ---- 画面だけ: `書き出す…` を押したことを返すか ----

pub(super) struct Alone {
    window: ExportWindow,
    pub(super) view: ExportView,
    pressed: usize,
}

pub(super) fn alone(refusal: &[&str], enabled: bool) -> Harness<'static, Alone> {
    let builder = with_app_fonts(Harness::builder().with_size(INITIAL_SIZE));
    let state = Alone {
        window: ExportWindow::default(),
        view: ExportView {
            selection: None,
            loop_range: None,
            match_rate: None,
            analyzing: Vec::new(),
            original_audible: false,
            refusal: refusal.iter().map(|text| text.to_string()).collect(),
            enabled,
        },
        pressed: 0,
    };
    let mut harness = builder.build_ui_state(
        |ui, state: &mut Alone| {
            if state.window.show(ui.ctx(), &state.view) {
                state.pressed += 1;
            }
        },
        state,
    );
    let ctx = harness.ctx.clone();
    harness.state_mut().window.open(&ctx);
    harness.run();
    harness
}

#[test]
fn the_button_reports_a_press_only_when_it_can_export() {
    let cases: [(&[&str], bool, usize); 3] =
        [(&[], true, 1), (&["理由"], true, 0), (&[], false, 0)];
    for (refusal, enabled, expected) in cases {
        let mut harness = alone(refusal, enabled);
        let button = harness.query_by_role_and_label(Role::Button, EXPORT);
        assert!(button.is_some(), "「{EXPORT}」がある");
        if let Some(button) = button {
            button.click();
        }
        harness.run();
        assert_eq!(harness.state().pressed, expected, "{refusal:?} {enabled}");
        assert!(harness.state().window.is_open());
    }
}

/// 操作できなくなる前から開いていた選択肢の一覧は、別の層なので押せてしまう。 押しても値を変えない。
#[test]
fn a_list_opened_before_the_window_is_disabled_cannot_change_the_value() {
    for (enabled, expected) in [(true, BitDepth::Int16), (false, BitDepth::Int24)] {
        let mut harness = alone(&[], true);
        let combo = harness.root().children_recursive().find(|node| {
            node.accesskit_node().role() == Role::ComboBox
                && node.accesskit_node().label().as_deref() == Some(DEPTH)
        });
        assert!(combo.is_some(), "「{DEPTH}」がある");
        if let Some(combo) = combo {
            combo.click();
        }
        harness.run();

        harness.state_mut().view.enabled = enabled;
        harness.run();
        let item = harness.query_by_role_and_label(Role::Button, "16 bit");
        assert!(item.is_some(), "一覧が開いたまま: {enabled}");
        if let Some(item) = item {
            item.click();
        }
        harness.run();

        assert_eq!(harness.state().window.choices.depth, expected, "{enabled}");
    }
}

// ---- 書き出しの開始と上書きの確認 ----

pub(super) const OFFSET_SAMPLES: &str = "サンプル数";
pub(super) const OVERWRITE: &str = "上書きする";
pub(super) const CANCEL: &str = "キャンセル";

const ALREADY_RUNNING: &str = "書き出しの途中です。 終わるまで、次の書き出しは始められません。";

pub(super) fn overwrite_question(name: &str) -> String {
    format!("「{name}」はすでにあります。 上書きしますか？")
}

pub(super) fn source_in_use(dest: &Path) -> String {
    format!(
        "「{}」は、Utattemix で使っている音源です。 元の音源を守るため、上書きできません。 別の名前を付けてください。",
        dest.display()
    )
}

/// 書き出した WAV の見出しと、24 bit のサンプル (チャンネルを交互に並べた整数)。
pub(super) struct Written {
    channels: u16,
    rate: u32,
    pub(super) bits: u16,
    samples: Vec<i32>,
}

impl Written {
    pub(super) fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }
}

#[track_caller]
pub(super) fn read_wav(path: &Path) -> Written {
    let bytes = std::fs::read(path);
    assert!(bytes.is_ok(), "{} を読める", path.display());
    let bytes = bytes.unwrap_or_default();
    assert_eq!(bytes.get(0..4), Some(&b"RIFF"[..]));
    assert_eq!(bytes.get(8..12), Some(&b"WAVE"[..]));
    let mut written = Written {
        channels: 0,
        rate: 0,
        bits: 0,
        samples: Vec::new(),
    };
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..at + 8 + size];
        if id == b"fmt " {
            written.channels = u16::from_le_bytes(body[2..4].try_into().unwrap());
            written.rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            written.bits = u16::from_le_bytes(body[14..16].try_into().unwrap());
        }
        if id == b"data" {
            written.samples = body
                .as_chunks::<3>()
                .0
                .iter()
                .map(|s| i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8)
                .collect();
        }
        at += 8 + size + size % 2;
    }
    written
}

/// フォルダの直下のファイル (フォルダは除く) の名前。
pub(super) fn top_files(dir: &Path) -> Vec<String> {
    file_names(dir)
        .into_iter()
        .filter(|name| dir.join(name).is_file())
        .collect()
}

/// 書き出しの一時ファイルか。
fn is_export_tmp(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        name.starts_with("utattemix-export-") && name.ends_with(".tmp")
    })
}

/// 書き出しの一時ファイルの作成と置き換え、場所の問い合わせを、失敗させる・止める偽のファイル操作。
/// 止める規則は、`StopSignal` の最初の呼び出しだけに効く。
#[derive(Default)]
pub(super) struct ExportFs {
    fail_create: AtomicBool,
    fail_rename: AtomicBool,
    pub(super) stop_create: Mutex<Option<Arc<StopSignal>>>,
    /// `try_exists` を失敗させる。
    pub(super) fail_try_exists: AtomicBool,
    pub(super) stop_try_exists: Mutex<Option<Arc<StopSignal>>>,
    /// `canonicalize` を失敗させる。
    pub(super) fail_canonicalize: AtomicBool,
    /// `canonicalize` を panic させる。
    pub(super) panic_canonicalize: AtomicBool,
    /// この名前のファイルの `canonicalize` を止める。
    pub(super) stop_canonicalize: Mutex<Option<(String, Arc<StopSignal>)>>,
    /// `try_exists` と `canonicalize` を呼んだパスと、呼んだスレッド。
    queries: Mutex<Vec<(PathBuf, ThreadId)>>,
}

impl ExportFs {
    /// `try_exists` と `canonicalize` を呼んだパスと、呼んだスレッドを、呼ばれた順に返す。
    pub(super) fn queries(&self) -> Vec<(PathBuf, ThreadId)> {
        self.queries.lock().unwrap().clone()
    }

    fn record_query(&self, path: &Path) {
        let query = (path.to_path_buf(), std::thread::current().id());
        self.queries.lock().unwrap().push(query);
    }
}

impl FileOps for ExportFs {
    fn try_exists(&self, path: &Path) -> io::Result<bool> {
        self.record_query(path);
        let stop = self.stop_try_exists.lock().unwrap().clone();
        if let Some(stop) = stop {
            stop.fire();
        }
        if self.fail_try_exists.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.try_exists(path)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.record_query(path);
        let stop = self.stop_canonicalize.lock().unwrap().clone();
        if let Some((name, stop)) = stop
            && path.file_name().is_some_and(|file| file == name.as_str())
        {
            stop.fire();
        }
        assert!(
            !self.panic_canonicalize.load(Ordering::SeqCst),
            "場所の問い合わせの panic (テスト)"
        );
        if self.fail_canonicalize.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.canonicalize(path)
    }

    fn create_new(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        if is_export_tmp(path) {
            let stop = self.stop_create.lock().unwrap().clone();
            if let Some(stop) = stop {
                stop.fire();
            }
            if self.fail_create.load(Ordering::SeqCst) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
        }
        RealFileOps.create_new(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if is_export_tmp(from) && self.fail_rename.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        RealFileOps.rename(from, to)
    }
}

impl Fixture {
    /// 書き出し先のダイアログの答えに `answer` を積んで、`書き出す…` を押す。
    #[track_caller]
    pub(super) fn export_to(&mut self, answer: Option<PathBuf>) {
        self.dialog.push_export(answer);
        self.press_export_button(EXPORT);
    }

    /// `export_to` と同じく始めるが、ポインタを動かさずに押す。 ポインタのクリックは、入力欄のフォーカスを外し、
    /// 引いているスライダーを動かすので、入力中の値と引いている途中の値を確かめるときに使う。
    #[track_caller]
    fn export_to_without_pointer(&mut self, answer: Option<PathBuf>) {
        self.dialog.push_export(answer);
        let button = self.export_node(Role::Button, EXPORT);
        assert!(button.is_some(), "画面に「{EXPORT}」のボタンがある");
        if let Some(button) = button {
            button.click_accesskit();
        }
        self.harness.run_steps(3);
    }

    /// `name` のファイルの上書きの確認が出るまで描く。
    #[track_caller]
    pub(super) fn wait_for_overwrite_question(&mut self, name: &str) {
        self.step_until(
            &format!("{name} の上書きの確認が出ない"),
            |fixture| fixture.asks_to_overwrite(name),
        );
    }

    /// 上書きの確認が `name` のファイルについて出ているか。
    pub(super) fn asks_to_overwrite(&self, name: &str) -> bool {
        self.has_label(&overwrite_question(name))
    }

    /// 長さ 1 秒、8000 Hz の、値が 1000 の歌ってみたボーカルを読み込む。
    fn load_second(&mut self) {
        let path = self.tmp.write("v.wav", &wav_pcm16(1, 8000, &[1000; 8000]));
        self.load(&path);
    }
}

#[test]
fn v4_the_file_has_the_length_of_the_chosen_range() {
    let mut fixture = Fixture::new("ex-v4-file");
    fixture.load_second();
    fixture.open_export();

    fixture.select_range(0.25, 0.75);
    fixture.choose_export(RANGE, "選択範囲（0:00.250〜0:00.750）");
    let selection = fixture.tmp.path().join("selection.wav");
    fixture.export_to(Some(selection.clone()));
    fixture.wait_jobs();

    fixture.put_loop_range(0.25, 0.75);
    fixture.open_export();
    fixture.choose_export(RANGE, "ループ範囲（0:00.250〜0:00.750）");
    let looped = fixture.tmp.path().join("loop.wav");
    fixture.export_to(Some(looped.clone()));
    fixture.wait_jobs();

    for path in [selection, looped] {
        let written = read_wav(&path);
        assert_eq!(
            (written.channels, written.rate, written.bits),
            (2, 8000, 24),
            "{}",
            path.display()
        );
        assert_eq!(written.frames(), 4000, "{}", path.display());
    }
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
}

#[test]
fn v6_a_value_being_typed_is_exported() {
    let mut fixture = Fixture::new("ex-v6-typed");
    fixture.show_detail_with_room();
    fixture.load_and_select("v.wav", 8000, 100);
    fixture.open_export();
    // Enter を押さないで、開始位置を 400 フレーム後ろにする
    fixture.replace_text(OFFSET_SAMPLES, "400");
    assert_eq!(fixture.track_at(0).offset.0, 0, "確定する前");

    let mix = fixture.tmp.path().join("mix.wav");
    fixture.export_to_without_pointer(Some(mix.clone()));
    fixture.wait_jobs();

    let written = read_wav(&mix);
    assert_eq!(written.frames(), 500);
    assert_eq!(written.samples[798..802], [0, 0, 256_000, 256_000]);
    assert_eq!(fixture.track_at(0).offset.0, 400);
}

#[test]
fn v6_a_drag_in_progress_is_committed() {
    let mut fixture = Fixture::new("ex-v6-drag");
    fixture.show_detail();
    fixture.load_and_select("v.wav", 8000, 100);
    fixture.open_export();
    // 音量のスライダーを -20 dB の位置まで引き、離さない
    let start = fixture.volume_slider_at(60.0 / 66.0);
    let end = fixture.volume_slider_at(40.0 / 66.0);
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run_steps(2);
    fixture.harness.hover_at(end);
    fixture.harness.run_steps(2);
    assert_eq!(
        fixture.session().committed_document().tracks()[0].volume_db,
        0.0,
        "引いている間は確定していない"
    );
    assert!(fixture.track_at(0).volume_db < -19.0);

    let mix = fixture.tmp.path().join("mix.wav");
    fixture.export_to_without_pointer(Some(mix.clone()));
    fixture.wait_jobs();

    let volume = fixture.session().committed_document().tracks()[0].volume_db;
    assert!((volume - -20.0).abs() < 0.01, "確定した音量: {volume}");
    let sample = read_wav(&mix).samples.first().copied().unwrap_or_default();
    assert!((sample - 25_600).abs() <= 2, "-20 dB のサンプル: {sample}");
    fixture.harness.drop_at(end);
    fixture.harness.run_steps(2);
}

#[test]
fn v6_the_content_does_not_change_while_the_overwrite_question_is_open() {
    let mut fixture = Fixture::new("ex-v6-content");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();
    let mix = fixture.tmp.write("mix.wav", b"old");
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    fixture.wait_for_overwrite_question("mix.wav");

    let track = fixture.track_id(0);
    fixture.edit_and_draw(Command::SetVolume { track, db: -20.0 });
    fixture.click_button(OVERWRITE);
    fixture.wait_jobs();

    assert_eq!(read_wav(&mix).samples.first(), Some(&256_000));
}

#[test]
fn v10_the_dialog_gets_the_default_name() {
    let mut fixture = Fixture::new("ex-v10-name");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();
    fixture.export_to(None);
    assert_eq!(fixture.dialog.export_names(), ["無題.wav"]);

    fixture.save_as("曲");
    fixture.open_export();
    fixture.export_to(None);
    assert_eq!(fixture.dialog.export_names(), ["無題.wav", "曲.wav"]);
}

#[test]
fn v10_a_missing_extension_is_added_and_an_existing_file_is_confirmed() {
    let mut fixture = Fixture::new("ex-v10-ext");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();
    let dir = fixture.tmp.path().to_path_buf();
    let mix = fixture.tmp.write("mix.wav", b"old");

    // `キャンセル` と Esc は、中身を変えず、設定画面に戻る
    for by_escape in [false, true] {
        fixture.export_to(Some(dir.join("mix")));
        fixture.wait_for_overwrite_question("mix.wav");
        if by_escape {
            fixture.harness.key_press(Key::Escape);
            fixture.harness.run();
        } else {
            fixture.click_button(CANCEL);
        }
        assert!(!fixture.asks_to_overwrite("mix.wav"), "Esc: {by_escape}");
        assert_eq!(std::fs::read(&mix).unwrap(), b"old", "Esc: {by_escape}");
        assert_eq!(fixture.export_window_count(), 1, "Esc: {by_escape}");
        assert!(!fixture.session().has_running_jobs(), "Esc: {by_escape}");
    }

    fixture.export_to(Some(dir.join("mix")));
    fixture.wait_for_overwrite_question("mix.wav");
    fixture.click_button(OVERWRITE);
    fixture.wait_jobs();
    assert_eq!(read_wav(&mix).frames(), 100);
    assert_eq!(fixture.export_window_count(), 0);

    // 足した名前のファイルがなければ、確認なし
    fixture.open_export();
    fixture.export_to(Some(dir.join("new")));
    assert!(!fixture.asks_to_overwrite("new.wav"));
    fixture.wait_jobs();
    assert_eq!(read_wav(&dir.join("new.wav")).frames(), 100);

    // `.wav` で終わる名前は、OS が確かめるので、アプリは確かめない
    for name in ["mix.WAV", "mix.wav"] {
        std::fs::write(&mix, b"old").unwrap();
        fixture.open_export();
        fixture.export_to(Some(dir.join(name)));
        assert!(!fixture.asks_to_overwrite(name), "{name}");
        fixture.wait_jobs();
        assert_eq!(read_wav(&mix).frames(), 100, "{name}");
    }

    // ほかの拡張子は、後ろに `.wav` を足す
    let mp3 = fixture.tmp.write("mix.mp3", b"mp3");
    fixture.open_export();
    fixture.export_to(Some(mp3.clone()));
    fixture.wait_jobs();
    assert_eq!(read_wav(&dir.join("mix.mp3.wav")).frames(), 100);
    assert_eq!(std::fs::read(&mp3).unwrap(), b"mp3");
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
}

#[test]
fn a_destination_that_cannot_be_checked_is_confirmed() {
    let mut fixture = Fixture::new("ex-v10-unknown");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();
    // Windows のファイル名に使えない文字があると、あるかを調べるとエラーになる
    fixture.export_to(Some(fixture.tmp.path().join("a|b")));
    fixture.wait_for_overwrite_question("a|b.wav");
    assert!(!fixture.session().has_running_jobs());
}

#[test]
fn the_question_holds_a_project_replacement() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("ex-hold", Arc::clone(&fs));
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.save_as("p0");
    let other = fixture.tmp.write("s.wav", &silent_wav(1, &[]));
    let project = make_project(fixture.tmp.path(), "p1", &[&other], &[]);
    let stop = fixture.guard(fs.stop(Op::OpenRead, "s.wav"));
    fixture.dialog.push_folder(Some(project));
    fixture.file_item("開く…");
    stop.wait_arrived();

    fixture.open_export();
    fixture.tmp.write("mix.wav", b"old");
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    // 開くジョブは止まったままなので、ジョブの完了は待てない
    fixture.wait_for_overwrite_question("mix.wav");
    stop.release();
    fixture.wait_jobs();
    fixture.harness.run_steps(3);
    assert_eq!(fixture.track_at(0).name, "v", "確認の間は差し替わらない");

    fixture.click_button(CANCEL);
    fixture.wait_reopen();
    assert_eq!(fixture.track_at(0).name, "s", "確認を閉じると差し替わる");
}

#[test]
fn closing_discards_the_overwrite_question() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("ex-close", Arc::clone(&fs));
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.save_as("p0");
    fixture.set_volume(-3.0);
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    fixture.file_item("保存");
    stop.wait_arrived();
    // 保存の最中の閉じる要求は、保存が終わるのを待つ
    fixture.request_close();
    fixture.open_export();
    let mix = fixture.tmp.write("mix.wav", b"old");
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    fixture.wait_for_overwrite_question("mix.wav");

    stop.release();
    fixture.wait_saved();
    fixture.harness.run_steps(3);
    assert!(!fixture.asks_to_overwrite("mix.wav"), "閉じると決めた");
    assert_eq!(std::fs::read(&mix).unwrap(), b"old");
}

#[test]
fn v10_cancelling_the_dialog_writes_nothing() {
    let mut fixture = Fixture::new("ex-v10-cancel");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.open_export();
    let files = top_files(fixture.tmp.path());

    fixture.export_to(None);

    assert_eq!(fixture.dialog.export_calls(), 1);
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.export_window_count(), 1);
    assert_eq!(top_files(fixture.tmp.path()), files);
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
}

#[test]
fn a_refusal_after_committing_the_input_opens_no_dialog() {
    let mut fixture = Fixture::new("ex-refused-input");
    fixture.show_detail_with_room();
    fixture.load_and_select("v.wav", 8000, 100);
    fixture.open_export();
    // 終わりが曲の頭ちょうどになる値を、確定しないで入れる
    fixture.replace_text(OFFSET_SAMPLES, "-100");
    fixture.assert_can_export("確定する前");

    fixture.export_to_without_pointer(Some(fixture.tmp.path().join("mix.wav")));

    assert_eq!(fixture.dialog.export_calls(), 0);
    assert_eq!(fixture.export_window_count(), 1);
    fixture.assert_refused(EMPTY_RANGE, "確定した後");
}

#[test]
fn v11_a_source_in_use_is_refused() {
    let mut fixture = Fixture::new("ex-v11-source");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    let source = fixture.tmp.path().join("v.wav");
    let bytes = std::fs::read(&source).unwrap();
    fixture.open_export();

    fixture.export_to(Some(source.clone()));

    assert_eq!(fixture.error_messages(), [source_in_use(&source)]);
    assert_eq!(fixture.export_window_count(), 1);
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(std::fs::read(&source).unwrap(), bytes);

    // `.wav` を足した名前でも、上書きの確認を挟まずに、同じく断る
    fixture.export_to(Some(fixture.tmp.path().join("v")));
    assert!(!fixture.asks_to_overwrite("v.wav"));
    assert_eq!(
        fixture.error_messages(),
        [source_in_use(&source), source_in_use(&source)]
    );
    assert_eq!(fixture.export_window_count(), 1);
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
}

#[test]
fn v11_a_queued_drop_is_refused() {
    let mut fixture = Fixture::stopping("ex-v11-drop");
    let first = fixture.write_dummy("first.wav");
    fixture.start_load("歌ってみたボーカル", &first);
    fixture.wait_jobs_started(1);
    fixture.stop(0).wait_arrived();
    fixture.stop(0).release();
    fixture.wait_jobs_and_reopen();
    let a = fixture.write_dummy("a.wav");
    let b = fixture.write_dummy("b.wav");
    fixture.drop_files(&[&a, &b], None);
    fixture.wait_jobs_started(2);
    fixture.stop(1).wait_arrived();
    fixture.open_export();

    fixture.export_to(Some(b.clone()));

    assert_eq!(fixture.error_messages(), [source_in_use(&b)]);
    assert_eq!(fixture.export_window_count(), 1);
    assert_eq!(
        fixture.session().jobs().len(),
        1,
        "読み込みだけが動いている"
    );
    assert_eq!(std::fs::read(&b).unwrap(), b"b.wav");

    // 待っていたファイルは、そのまま読み込まれる
    fixture.stop(1).release();
    fixture.wait_jobs_started(3);
    fixture.stop(2).wait_arrived();
    fixture.stop(2).release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 3);
}

#[test]
fn v11_each_failure_is_shown() {
    let fs = Arc::new(ExportFs::default());
    let files = Arc::clone(&fs);
    let mut fixture = Fixture::with_config("ex-v11-fail", move |config, _| config.fs = files);
    fixture.load_short("歌ってみたボーカル", "v.wav");
    let mix = fixture.tmp.path().join("mix.wav");
    let write = format!(
        "「{}」に書き出せませんでした。 保存先に書き込めるか、ディスクの空き容量を確かめてください。",
        mix.display()
    );
    let replace = format!(
        "「{}」を置き換えられませんでした。 ほかのアプリで開いていれば閉じて、もう一度書き出してください。 元のファイルは変わっていません。",
        mix.display()
    );

    fs.fail_create.store(true, Ordering::SeqCst);
    fixture.open_export();
    fixture.export_to(Some(mix.clone()));
    fixture.wait_jobs();
    assert_eq!(fixture.error_messages(), std::slice::from_ref(&write));

    fs.fail_create.store(false, Ordering::SeqCst);
    fs.fail_rename.store(true, Ordering::SeqCst);
    fixture.tmp.write("mix.wav", b"old");
    fixture.open_export();
    fixture.assert_can_export("失敗の後");
    fixture.export_to(Some(mix.clone()));
    fixture.wait_jobs();
    assert_eq!(fixture.error_messages(), [write, replace]);
    assert_eq!(std::fs::read(&mix).unwrap(), b"old");
    assert!(
        !top_files(fixture.tmp.path())
            .iter()
            .any(|name| name.ends_with(".tmp"))
    );

    fs.fail_rename.store(false, Ordering::SeqCst);
    fixture.open_export();
    fixture.export_to(Some(mix.clone()));
    fixture.wait_jobs();
    assert_eq!(read_wav(&mix).frames(), 100);
    assert_eq!(fixture.error_messages().len(), 2);

    // ファイル操作で起こせない原因は、出来事を直接渡す
    let dest = Path::new(r"C:\a\mix.wav");
    let cases = [
        (
            ExportFailure::MissingAnalysis {
                track_name: "歌".to_string(),
            },
            "「歌」の解析のデータがないため、編集した音を作れません。 「解析」→「音符を解析し直す」でやり直してから、もう一度書き出してください。",
        ),
        (
            ExportFailure::RenderFailed {
                track_name: "歌".to_string(),
                at: Seconds(61.5),
            },
            "「歌」の 1:01.500 付近の音を作れなかったため、書き出しを中止しました。 その付近の音符を選び、「編集」→「音符を解析値に戻す」を試してから、もう一度書き出してください。",
        ),
        (
            ExportFailure::SourceInUse,
            "「C:\\a\\mix.wav」は、Utattemix で使っている音源です。 元の音源を守るため、上書きできません。 別の名前を付けてください。",
        ),
        (
            ExportFailure::Other,
            "書き出しの途中で問題が起きたため、中止しました。 ほかのアプリを閉じてから、もう一度書き出してください。",
        ),
    ];
    for (failure, message) in cases {
        let ctx = fixture.harness.ctx.clone();
        fixture.harness.state_mut().handle_event_for_test(
            &ctx,
            SessionEvent::ExportFailed {
                path: dest.to_path_buf(),
                failure,
            },
        );
        fixture.harness.run_steps(3);
        assert_eq!(
            fixture.error_messages().last().map(String::as_str),
            Some(message)
        );
    }
}

#[test]
fn starting_closes_the_window_and_a_second_export_is_refused() {
    let fs = Arc::new(ExportFs::default());
    let files = Arc::clone(&fs);
    let mut fixture = Fixture::with_config("ex-running", move |config, _| config.fs = files);
    fixture.load_short("歌ってみたボーカル", "v.wav");
    let (signal, handle) = StopSignal::new();
    *fs.stop_create.lock().unwrap() = Some(signal);
    let stop = fixture.guard(handle);
    let mix = fixture.tmp.path().join("mix.wav");
    fixture.open_export();

    fixture.export_to(Some(mix.clone()));
    assert_eq!(fixture.export_window_count(), 0, "始まると閉じる");
    stop.wait_arrived();

    fixture.open_export();
    assert!(fixture.export_button_disabled(EXPORT));
    assert!(
        fixture
            .export_labels()
            .contains(&ALREADY_RUNNING.to_string()),
        "{:?}",
        fixture.export_labels()
    );
    fixture.press_export_button(EXPORT);
    assert_eq!(fixture.dialog.export_calls(), 1);
    assert_eq!(
        fixture.session().jobs().len(),
        1,
        "動いている書き出しは続く"
    );

    stop.release();
    fixture.wait_jobs();
    assert_eq!(read_wav(&mix).frames(), 100);
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
}

#[test]
fn the_selection_stays_chosen_after_closing_and_reopening() {
    let mut fixture = one_second_fixture("ex-reopen-range");
    fixture.select_range(0.2, 0.5);
    fixture.open_export();
    fixture.choose_export(RANGE, "選択範囲（0:00.200〜0:00.500）");

    fixture.press_export_button(CLOSE);
    assert_eq!(fixture.export_window_count(), 0);
    fixture.open_export();

    assert_eq!(fixture.selected(RANGE), "選択範囲（0:00.200〜0:00.500）");
}

// ---- ④-1、ステータス表示、結果 ----

pub(super) const EXPORT_STAGE: &str = "⏵ ④ 書き出し";
const STEP_TITLE: &str = "MIX 音源を書き出す";
const OPEN_FOLDER: &str = "フォルダを開く";
const EXPORTING: &str = "書き出しています";

/// ④-1 の結果の文。 ステータス表示は、これに句点を足した文になる。
pub(super) fn written_summary(name: &str) -> String {
    format!("「{name}」に書き出しました")
}

/// 書き出しのファイル操作を差し替えた画面。 長さ 100 フレームの歌ってみたボーカルを読み込み、④ を開く。
pub(super) fn export_stage_fixture(label: &str) -> (Fixture, Arc<ExportFs>) {
    let fs = Arc::new(ExportFs::default());
    let files = Arc::clone(&fs);
    let mut fixture = Fixture::with_config(label, move |config, _| config.fs = files);
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.click_button(EXPORT_STAGE);
    (fixture, fs)
}

impl Fixture {
    /// ④-1 の手順の行から下の、ラベルの文言 (上から)。 `任意` は ② の見出しの行のものなので除く。
    #[track_caller]
    fn export_step_texts(&self) -> Vec<String> {
        self.guide_nodes()
            .into_iter()
            .filter(|(role, text, _, _)| *role == Role::Label && text != "任意")
            .map(|(_, text, _, _)| text)
            .collect()
    }

    /// ④-1 のボタンを、ポインタで押す。
    #[track_caller]
    fn press_guide_button(&mut self, label: &str) {
        let button = self.guide_part(Role::Button, label);
        assert!(button.is_some(), "ガイドに「{label}」のボタンがある");
        if let Some((rect, disabled)) = button {
            assert!(!disabled, "ガイドの「{label}」は押せる");
            self.click_at(rect.center());
        }
        self.harness.run_steps(3);
    }

    /// `mix` に書き出し始める (ファイルメニューから)。 完了は待たない。
    #[track_caller]
    fn start_export_to(&mut self, mix: &Path) {
        self.open_export();
        self.export_to(Some(mix.to_path_buf()));
    }

    /// `mix` に書き出して、完了まで描く。
    #[track_caller]
    fn export_and_wait(&mut self, mix: &Path) {
        self.start_export_to(mix);
        self.wait_jobs();
        self.harness.run_steps(3);
    }

    /// 結果の行 (`「` で始まる行) が、④-1 は `expected` だけ、ステータス表示は `expected` に句点を足した文だけ
    /// であること。 `None` なら、どちらにもなく、`フォルダを開く` もないこと。
    #[track_caller]
    pub(super) fn assert_result(&self, expected: Option<&str>, what: &str) {
        let guide: Vec<String> = self
            .export_step_texts()
            .into_iter()
            .filter(|text| text.starts_with('「'))
            .collect();
        let status: Vec<String> = rows_below_name(self)
            .into_iter()
            .filter(|text| text.starts_with('「'))
            .collect();
        let expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
        assert_eq!(guide, expected, "{what}: ④-1");
        let expected_status: Vec<String> =
            expected.iter().map(|text| format!("{text}。")).collect();
        assert_eq!(status, expected_status, "{what}: ステータス表示");
        assert_eq!(
            self.guide_part(Role::Button, OPEN_FOLDER).is_some(),
            !expected.is_empty(),
            "{what}: 「{OPEN_FOLDER}」"
        );
    }

    /// (④-1 の進み具合の行, ステータス表示の書き出し中の行)。
    #[track_caller]
    pub(super) fn progress_rows(&self) -> (Vec<String>, Vec<String>) {
        let guide = self
            .export_step_texts()
            .into_iter()
            .filter(|text| text.starts_with(EXPORTING))
            .collect();
        let status = rows_below_name(self)
            .into_iter()
            .filter(|text| text.starts_with(EXPORTING))
            .collect();
        (guide, status)
    }

    /// ④-1 の番号は 1 のままで、済みの印がないこと。
    #[track_caller]
    fn assert_export_step_keeps_the_number(&self, what: &str) {
        assert_eq!(self.number_text_count(1), 1, "{what}: 番号 1");
        assert_eq!(self.done_marks(), [], "{what}: 済みの印");
    }
}

#[test]
fn v1_the_guide_button_opens_the_same_window() {
    let (mut fixture, fs) = export_stage_fixture("ex-v1-guide");
    assert_eq!(fixture.export_step_texts(), [STEP_TITLE]);
    fixture.assert_export_step_keeps_the_number("書き出しの前");

    fixture.press_guide_button(MENU);
    assert_eq!(fixture.export_window_count(), 1);
    assert!(fixture.export_node(Role::Button, EXPORT).is_some());
    let front = fixture.harness.ctx.top_layer_id();

    // 別のウィンドウを手前に開いてから、もう一度押すと、1 つのまま前に出る
    fixture.click_menu("ヘルプ");
    fixture.press("ライセンス表記");
    assert_ne!(fixture.harness.ctx.top_layer_id(), front);
    fixture.press_guide_button(MENU);
    assert_eq!(fixture.export_window_count(), 1);
    assert_eq!(fixture.harness.ctx.top_layer_id(), front);

    // 書き出しの途中でも開く
    let (signal, handle) = StopSignal::new();
    *fs.stop_create.lock().unwrap() = Some(signal);
    let stop = fixture.guard(handle);
    fixture.export_to(Some(fixture.tmp.path().join("mix.wav")));
    assert_eq!(fixture.export_window_count(), 0);
    stop.wait_arrived();
    fixture.harness.run_steps(3);
    fixture.assert_export_step_keeps_the_number("書き出しの途中");
    fixture.press_guide_button(MENU);
    assert_eq!(fixture.export_window_count(), 1);
    assert!(
        fixture
            .export_labels()
            .contains(&ALREADY_RUNNING.to_string())
    );

    stop.release();
    fixture.wait_jobs();
    fixture.harness.run_steps(3);
    fixture.assert_result(Some(&written_summary("mix.wav")), "完了");
    fixture.assert_export_step_keeps_the_number("結果が出た後");
}

#[test]
fn v8_the_guide_and_the_status_show_the_same_percent() {
    let (mut fixture, fs) = export_stage_fixture("ex-v8");
    let (signal, handle) = StopSignal::new();
    *fs.stop_create.lock().unwrap() = Some(signal);
    let stop = fixture.guard(handle);
    let mix = fixture.tmp.path().join("mix.wav");
    fixture.start_export_to(&mix);
    stop.wait_arrived();
    fixture.harness.run_steps(3);

    let (guide, status) = fixture.progress_rows();
    let percent = guide
        .first()
        .and_then(|row| row.strip_prefix("書き出しています… "))
        .and_then(|rest| rest.strip_suffix('%'))
        .and_then(|digits| digits.parse::<u8>().ok());
    // ジョブの進み具合が動いた値 (0 の決め打ちと区別する)
    assert!(
        percent.is_some_and(|percent| percent > 0 && percent < 100),
        "④-1: {guide:?}"
    );
    let percent = percent.unwrap_or_default();
    assert_eq!(guide, [format!("書き出しています… {percent}%")]);
    assert_eq!(status, [format!("書き出しています: mix.wav {percent}%")]);
    fixture.assert_result(None, "書き出しの途中");

    fixture.click_button(CANCEL);
    stop.release();
    fixture.wait_jobs();
    fixture.harness.run_steps(3);

    assert_eq!(fixture.progress_rows(), (Vec::new(), Vec::new()));
    fixture.assert_result(None, "キャンセルの後");
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    assert!(!mix.exists());
    assert_eq!(top_files(fixture.tmp.path()), ["v.wav"]);
}

/// `guide::show` に ④-1 の値を直接渡して描く。 返すのは、(画面, `書き出す` が押された回数, `フォルダを開く` が
/// 押された回数)。
fn guide_alone(
    percent: Option<u8>,
    result: Option<&str>,
    enabled: bool,
) -> Harness<'static, (usize, usize)> {
    let result = result.map(str::to_string);
    let mut stage = GuideStage::Export;
    let mut snap = true;
    let mut beat = true;
    let mut unit = vox_core::SnapUnit::default();
    let mut strength = crate::auto_correction::CorrectionStrength::default();
    let mut timing_strength = crate::auto_correction::TimingStrength::default();
    let scale = crate::note_section::ScaleView {
        availability: crate::availability::Availability::when(false, || None),
        modulation_percent: 100,
        drift_percent: 100,
    };
    let mut harness = Harness::builder()
        .with_size(vec2(400.0, 400.0))
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, pressed: &mut (usize, usize)| {
                let rect = ui.max_rect();
                let output = crate::guide::show(
                    ui,
                    rect,
                    &mut stage,
                    crate::guide::GuideView {
                        cover: CoverVocalStep::NoVocal,
                        karaoke: KaraokeStep::NoKaraoke,
                        karaoke_analysis: crate::availability::Availability::ENABLED,
                        notes_analysis: crate::availability::Availability::ENABLED,
                        alignment: Default::default(),
                        alignment_availability: crate::availability::Availability::ENABLED,
                        correction_done: false,
                        load_enabled: true,
                        snap_to_semitone: &mut snap,
                        snap_to_beat: &mut beat,
                        snap_unit: &mut unit,
                        scale: &scale,
                        export: ExportStep {
                            percent,
                            result: result.clone(),
                            enabled,
                        },
                        original: Default::default(),
                        correction: crate::guide::CorrectionView {
                            strength: &mut strength,
                            timing_strength: &mut timing_strength,
                            apply: crate::availability::Availability::when(false, || None),
                            clear: crate::availability::Availability::when(false, || None),
                            result: None,
                            notices: Vec::new(),
                        },
                    },
                );
                pressed.0 += usize::from(output.export_requested);
                pressed.1 += usize::from(output.open_export_folder);
            },
            (0, 0),
        );
    harness.run();
    harness
}

// ---- f203 J17・J25: ④-1 の文 ----

#[test]
fn j17_the_export_step_starts_with_the_button() {
    let (fixture, _fs) = export_stage_fixture("ex-j17-first");
    let below_title: Vec<(Role, String)> = fixture
        .guide_nodes()
        .into_iter()
        .map(|(role, text, _, _)| (role, text))
        .skip_while(|(role, text)| !(*role == Role::Label && text == STEP_TITLE))
        .skip(1)
        .collect();
    assert_eq!(below_title, [(Role::Button, MENU.to_string())]);
}

#[test]
fn j25_the_export_step_writes_the_progress_and_the_result_in_small_weak_text() {
    let cases = [
        (Some(42_u8), None, "書き出しています… 42%"),
        (None, Some("結果の文"), "結果の文"),
    ];
    for (percent, result, text) in cases {
        let harness = guide_alone(percent, result, true);
        assert_eq!(
            text_styles(&harness, text),
            [(12.0, Color32::from_rgb(0x9A, 0xA1, 0xB2))],
            "{text}"
        );
    }
}

#[test]
fn v8_the_guide_writes_the_percent_as_given() {
    for (percent, expected) in [
        (0_u8, "書き出しています… 0%"),
        (100, "書き出しています… 100%"),
    ] {
        let harness = guide_alone(Some(percent), None, true);
        assert!(
            harness.query_by_label(expected).is_some(),
            "percent = {percent}"
        );
        assert!(harness.query_by_label(OPEN_FOLDER).is_none());
    }
}

#[test]
fn the_export_step_buttons_respond_only_when_enabled() {
    for (enabled, expected) in [(true, 1), (false, 0)] {
        let mut harness = guide_alone(None, Some("結果"), enabled);
        for (label, index) in [(MENU, 0), (OPEN_FOLDER, 1)] {
            let button = harness.query_by_role_and_label(Role::Button, label);
            assert!(button.is_some(), "「{label}」がある");
            if let Some(button) = button {
                assert_eq!(button.accesskit_node().is_disabled(), !enabled, "{label}");
                button.click();
            }
            harness.run();
            let pressed = [harness.state().0, harness.state().1];
            assert_eq!(pressed[index], expected, "{label}: enabled = {enabled}");
        }
    }
}

#[test]
fn v9_the_result_is_shown_until_the_next_export_or_a_replacement() {
    let (mut fixture, fs) = export_stage_fixture("ex-v9");
    let saved = fixture.save_as("p0");
    let first = fixture.tmp.path().join("mix.wav");
    fixture.export_and_wait(&first);
    let result = written_summary("mix.wav");
    fixture.assert_result(Some(&result), "完了");

    // 編集と「元に戻す」では残る
    let track = fixture.track_id(0);
    fixture.edit_and_draw(Command::SetVolume { track, db: -20.0 });
    fixture.assert_result(Some(&result), "編集");
    fixture.click_menu("編集");
    let undo = fixture.menu_item("元に戻す");
    assert!(undo.is_some(), "「元に戻す」の項目がある");
    if let Some(undo) = undo {
        undo.click();
    }
    fixture.harness.run_steps(3);
    assert_eq!(fixture.track_at(0).volume_db, 0.0, "元に戻った");
    fixture.assert_result(Some(&result), "元に戻す");

    // 次の書き出しの開始で消える
    let (signal, handle) = StopSignal::new();
    *fs.stop_create.lock().unwrap() = Some(signal);
    let stop = fixture.guard(handle);
    fixture.start_export_to(&fixture.tmp.path().join("second.wav"));
    stop.wait_arrived();
    fixture.harness.run_steps(3);
    fixture.assert_result(None, "次の書き出しの開始");
    stop.release();
    fixture.wait_jobs();
    fixture.harness.run_steps(3);
    *fs.stop_create.lock().unwrap() = None;
    fixture.assert_result(Some(&written_summary("second.wav")), "2 つ目の完了");

    // 新規で消える
    fixture.file_item("新規プロジェクト");
    if fixture.has_label(CONFIRM) {
        fixture.click_button("保存しない");
    }
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    fixture.assert_result(None, "新規");

    // 開くで消える
    fixture.load_short("歌ってみたボーカル", "w.wav");
    fixture.export_and_wait(&first);
    fixture.assert_result(Some(&result), "開く前");
    fixture.dialog.push_folder(Some(saved));
    fixture.file_item("開く…");
    if fixture.has_label(CONFIRM) {
        fixture.click_button("保存しない");
    }
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_at(0).name, "v", "開いた");
    fixture.assert_result(None, "開く");

    // 復旧で消える
    fixture.export_and_wait(&first);
    fixture.assert_result(Some(&result), "復旧の前");
    let ctx = fixture.harness.ctx.clone();
    fixture.harness.state_mut().handle_event_for_test(
        &ctx,
        SessionEvent::ProjectRecovered {
            project_path: None,
            view: ViewSettings::default(),
        },
    );
    fixture.harness.run_steps(3);
    fixture.assert_result(None, "復旧");

    // 失敗した後には残らない
    fixture.export_and_wait(&first);
    fixture.assert_result(Some(&result), "失敗の前");
    fs.fail_create.store(true, Ordering::SeqCst);
    fixture.export_and_wait(&first);
    assert_eq!(fixture.error_messages().len(), 1, "失敗は「エラー」に出る");
    fixture.assert_result(None, "失敗の後");
}

#[test]
fn v9_the_attenuation_is_shown_only_when_lowered() {
    let cases = [
        (1.0_f32, "24 bit", "「mix.wav」に書き出しました"),
        (
            1.01,
            "24 bit",
            "「mix.wav」に書き出しました。 音が割れないように、全体の音量を 0.1 dB 下げました",
        ),
        (1.01, "32 bit float", "「mix.wav」に書き出しました"),
    ];
    for (peak, depth, expected) in cases {
        let mut fixture = Fixture::new("ex-v9-level");
        let path = fixture.tmp.write("v.wav", &wav_f32(1, 8000, &[peak; 100]));
        fixture.load(&path);
        fixture.click_button(EXPORT_STAGE);
        fixture.open_export();
        fixture.choose_export(DEPTH, depth);
        let mix = fixture.tmp.path().join("mix.wav");
        fixture.export_to(Some(mix));
        fixture.wait_jobs();
        fixture.harness.run_steps(3);
        fixture.assert_result(Some(expected), &format!("{peak} {depth}"));
    }
}

#[test]
fn v9_an_export_that_ends_after_a_replacement_is_shown() {
    let (mut fixture, fs) = export_stage_fixture("ex-v9-after");
    let (signal, handle) = StopSignal::new();
    *fs.stop_create.lock().unwrap() = Some(signal);
    let stop = fixture.guard(handle);
    fixture.start_export_to(&fixture.tmp.path().join("mix.wav"));
    stop.wait_arrived();

    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存しない");
    assert_eq!(fixture.track_count(), 0, "差し替わった");
    fixture.assert_result(None, "終わる前");

    stop.release();
    fixture.wait_jobs();
    fixture.wait_reopen();
    fixture.assert_result(Some(&written_summary("mix.wav")), "差し替えた後の完了");
}

#[test]
fn v12_the_folder_button_opens_the_folder_of_the_file() {
    let os = FakeOs::default();
    let features = os.clone();
    let mut fixture = Fixture::with_parts(
        "ex-v12",
        |_, _| {},
        |_, _| {},
        move |app| app.with_os_features(Box::new(features)),
    );
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.click_button(EXPORT_STAGE);
    let folder = fixture.tmp.path().join("out");
    std::fs::create_dir(&folder).unwrap();
    fixture.export_and_wait(&folder.join("mix.wav"));
    assert_eq!(os.opened(), Vec::<PathBuf>::new(), "押すまで開かない");

    fixture.press_guide_button(OPEN_FOLDER);
    assert_eq!(os.opened(), std::slice::from_ref(&folder));
    assert_eq!(fixture.error_messages(), Vec::<String>::new());

    os.fail_folder.store(true, Ordering::SeqCst);
    fixture.press_guide_button(OPEN_FOLDER);
    assert_eq!(os.opened(), [folder.clone(), folder.clone()]);
    assert_eq!(
        fixture.error_messages(),
        [format!(
            "「{}」を開けませんでした。 フォルダが移動または削除されていないか確かめてください。",
            folder.display()
        )]
    );
    fixture.assert_result(Some(&written_summary("mix.wav")), "開けなくても結果は残る");
}

#[test]
fn the_narrowest_side_pane_and_a_long_name_keep_the_export_step_complete() {
    let (mut fixture, _fs) = export_stage_fixture("ex-narrow");
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    let name = format!("{}.wav", "a".repeat(80));
    fixture.export_and_wait(&fixture.tmp.path().join(&name));

    let result = written_summary(&name);
    fixture.assert_result(Some(&result), "長い名前");
    let side = must(fixture.app().layout().side_pane, "side_pane");
    for (role, label) in [
        (Role::Button, MENU),
        (Role::Label, result.as_str()),
        (Role::Button, OPEN_FOLDER),
    ] {
        let part = fixture.guide_part(role, label).map(|(rect, _)| rect);
        assert!(
            part.is_some_and(|rect| side.left() <= rect.left() && rect.right() <= side.right()),
            "{label}: {part:?} は {side:?} の中"
        );
    }
    // 描いた文字も、右ペインの中にあって、省略されない
    let area = fixture.guide_area();
    let painted: Vec<(String, Rect, bool)> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if area.contains(text.pos) => Some((
                text.galley.text().to_string(),
                text.visual_bounding_rect(),
                text.galley.elided,
            )),
            _ => None,
        })
        .collect();
    let height = painted
        .iter()
        .find(|(text, _, _)| *text == result)
        .map(|(_, rect, _)| rect.height());
    // 12 px の 1 行は 20 px より低い
    assert!(
        height.is_some_and(|height| height > 20.0),
        "結果は折り返す: {height:?}"
    );
    for label in [MENU, result.as_str(), OPEN_FOLDER] {
        let found = painted.iter().find(|(text, _, _)| text == label);
        assert!(
            found.is_some_and(|(_, rect, elided)| !elided && rect.right() <= side.right()),
            "{label}: {found:?}"
        );
    }
}

#[test]
fn the_status_keeps_the_notice_the_result_and_the_job_rows() {
    let notice = "動かせる所まで動かしました。".repeat(4);
    let result = format!("{}。", written_summary(&format!("{}.wav", "a".repeat(60))));
    let reports = [AlignmentReport {
        track: TrackId(1),
        track_name: "歌".to_string(),
        outcome: ReportOutcome::NotFound,
    }];
    let jobs = [JobStatus {
        id: JobId(1),
        kind: JobKind::Export,
        file_name: "mix.wav".to_string(),
        percent: 42,
    }];
    let project = crate::status::ProjectStatus {
        name: "無題".to_string(),
        dirty: false,
        saving: None,
        history_lost: false,
        autosave: None,
    };
    let report_text = crate::messages::alignment_report_text(&reports[0]);
    let expected = [
        "プロジェクト: 無題".to_string(),
        notice.clone(),
        report_text,
        result.clone(),
        "書き出しています: mix.wav 42%".to_string(),
        "キャンセル".to_string(),
    ];
    let shown = notice.clone();
    let shown_result = result.clone();
    let mut harness = Harness::builder()
        .with_size(vec2(300.0, 600.0))
        .allow_missing_glyphs()
        .build_ui(move |ui| {
            egui::Panel::bottom("status").show(ui, |ui| {
                crate::status::show(
                    ui,
                    &[],
                    &jobs,
                    &project,
                    Some(shown.as_str()),
                    &reports,
                    Some(shown_result.as_str()),
                )
            });
        });
    harness.run();

    let nodes: Vec<(String, Rect)> = expected
        .iter()
        .filter_map(|text| {
            let node = harness.query_by_label(text)?;
            Some((text.clone(), node.rect()))
        })
        .collect();
    assert_eq!(
        nodes.iter().map(|(text, _)| text).collect::<Vec<_>>(),
        expected.iter().collect::<Vec<_>>(),
        "どの行もある"
    );
    let screen = harness.ctx.content_rect();
    // 名前の行からジョブの行まで、上から順に重ならずに並ぶ (`キャンセル` はジョブの行の中)
    for pair in nodes[..5].windows(2) {
        assert!(pair[0].1.bottom() <= pair[1].1.top(), "{pair:?}");
    }
    for (text, rect) in &nodes {
        assert!(screen.contains_rect(*rect), "{text}: {rect:?} は画面の中");
    }
}

// ---- 書き出しの流れの残り ----

#[test]
fn a_range_that_leaves_the_song_on_commit_returns_to_the_whole_song() {
    // 長さ 1 秒、8000 Hz のボーカル
    let mut fixture = one_second_fixture("ex-range-gone");
    fixture.show_detail_with_room();
    fixture.click_row(0);
    fixture.open_export();
    fixture.select_range(0.5, 1.0);
    fixture.choose_export(RANGE, "選択範囲（0:00.500〜0:01.000）");
    // 曲の終わりが 0.25 秒になる値を、確定しないで入れる
    fixture.replace_text(OFFSET_SAMPLES, "-6000");
    assert_eq!(fixture.track_at(0).offset.0, 0, "確定する前");

    fixture.export_to_without_pointer(Some(fixture.tmp.path().join("mix.wav")));

    assert_eq!(fixture.track_at(0).offset.0, -6000, "確定した");
    assert_eq!(fixture.dialog.export_calls(), 0);
    assert!(!fixture.session().has_running_jobs());
    assert_eq!(fixture.selected(RANGE), "曲全体");
    fixture.assert_can_export("曲全体に戻った後は、理由がない");
}

/// 保存済みで未保存の変更があるプロジェクトで、`operation` のメニューを選んで「保存する」を押し、保存を書き込みの
/// 前で止める。 その間に書き出して、上書きの確認を出す。 返すのは、(画面, 保存を再開する手, 書き出し先)。
fn asking_to_overwrite_while_saving(
    label: &str,
    operation: impl FnOnce(&mut Fixture),
) -> (Fixture, Arc<StopHandle>, PathBuf) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.save_as("p0");
    fixture.set_volume(-3.0);
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    operation(&mut fixture);
    assert!(fixture.has_label(CONFIRM));
    fixture.click_button("保存する");
    stop.wait_arrived();
    fixture.open_export();
    let mix = fixture.tmp.write("mix.wav", b"old");
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    fixture.wait_for_overwrite_question("mix.wav");
    (fixture, stop, mix)
}

#[test]
fn a_new_project_after_saving_waits_for_the_overwrite_question() {
    for overwrite in [false, true] {
        let (mut fixture, stop, mix) = asking_to_overwrite_while_saving("ex-wait-new", |fixture| {
            fixture.file_item("新規プロジェクト");
        });

        stop.release();
        fixture.wait_saved();
        fixture.harness.run_steps(3);
        assert!(fixture.asks_to_overwrite("mix.wav"), "確認は出たまま");
        assert_eq!(fixture.track_count(), 1, "確認の間は差し替わらない");

        fixture.click_button(if overwrite { OVERWRITE } else { CANCEL });
        fixture.wait_jobs();
        fixture.wait_reopen();
        assert_eq!(fixture.track_count(), 0, "確認を閉じると新規になる");
        if overwrite {
            assert_eq!(read_wav(&mix).frames(), 100);
        } else {
            assert_eq!(std::fs::read(&mix).unwrap(), b"old");
        }
        assert_eq!(fixture.error_messages(), Vec::<String>::new());
    }
}

#[test]
fn opening_after_saving_waits_for_the_overwrite_question() {
    let (mut fixture, stop, _mix) = asking_to_overwrite_while_saving("ex-wait-open", |fixture| {
        fixture.file_item("開く…");
    });
    let calls = fixture.dialog.folder_calls();

    stop.release();
    fixture.wait_saved();
    fixture.harness.run_steps(3);
    assert!(fixture.asks_to_overwrite("mix.wav"), "確認は出たまま");
    assert_eq!(
        fixture.dialog.folder_calls(),
        calls,
        "確認の間はフォルダの選択を開かない"
    );

    fixture.click_button(CANCEL);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.dialog.folder_calls(), calls + 1, "確認の後に開く");
}

#[test]
fn a_close_just_after_the_question_closes_drops_the_waiting_new_project() {
    let (mut fixture, stop, _mix) = asking_to_overwrite_while_saving("ex-wait-race", |fixture| {
        fixture.file_item("新規プロジェクト");
    });
    stop.release();
    fixture.wait_saved();
    fixture.harness.run_steps(3);

    // 確認を閉じた次のフレームに、閉じる要求が届く (閉じていなければ、閉じる要求は断られて下の確かめが落ちる)
    let cancel = fixture.query_part(Role::Button, CANCEL);
    assert!(cancel.is_some(), "確認の「{CANCEL}」がある");
    if let Some(cancel) = cancel {
        cancel.click_accesskit();
    }
    fixture.harness.step();
    fixture.push_close();
    fixture.harness.step();

    assert!(fixture.app().shutting_down_for_test(), "終了まで進む");
    assert_eq!(fixture.track_count(), 1, "閉じる途中は差し替えない");
}

#[test]
fn closing_after_saving_does_not_leave_the_overwrite_question() {
    let (mut fixture, stop, mix) = asking_to_overwrite_while_saving("ex-wait-close", |fixture| {
        fixture.request_close();
    });

    stop.release();
    fixture.wait_saved();
    fixture.harness.run_steps(3);

    assert!(!fixture.asks_to_overwrite("mix.wav"), "閉じると決めた");
    assert!(fixture.app().shutting_down_for_test(), "終了まで進む");
    assert_eq!(std::fs::read(&mix).unwrap(), b"old");
}

#[test]
fn a_close_chosen_while_saving_drops_the_new_project_waiting_for_the_question() {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("ex-wait-later-close", Arc::clone(&fs));
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.save_as("p0");
    fixture.set_volume(-3.0);
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存する");
    stop.wait_arrived();
    // 保存の最中に編集して閉じる操作をし、続けて書き出しの上書きの確認を出す
    fixture.set_volume(-6.0);
    fixture.request_close();
    fixture.open_export();
    fixture.tmp.write("mix.wav", b"old");
    fixture.export_to(Some(fixture.tmp.path().join("mix")));
    fixture.wait_for_overwrite_question("mix.wav");

    stop.release();
    fixture.wait_saved();
    fixture.harness.run_steps(3);
    // 終了の確認を `キャンセル` して、書き出しの確認も閉じる
    assert!(fixture.has_label(CONFIRM), "終了の確認が出る");
    fixture.click_button(CANCEL);
    assert!(!fixture.has_label(CONFIRM));
    assert!(fixture.asks_to_overwrite("mix.wav"));
    fixture.click_button(CANCEL);
    fixture.wait_reopen();

    assert_eq!(fixture.track_count(), 1, "待っていた新規は走らない");
    assert_eq!(fixture.volume(), -6.0, "保存の後の編集が残る");
    assert!(fixture.session().is_dirty());
}
