//! 書き出しの設定画面と、「ファイル」メニューの入口の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f149-export-ui.md` の検証項目 V1〜V5・V7 と、実装計画の Review Focus)。
//!
//! 期待値は design doc の `### 文言` の literal。

use std::collections::BTreeMap;

use egui::accesskit::{Role, Toggled};
use egui::{Key, Rect};
use vox_core::test_estimator::{GatedKaraokeAnalyzer, GatedVocalAligner};
use vox_core::{
    AlignmentSearch, Command, FrameOffset, KeyAnalysis, KeyCandidate, KeyMode, MusicalKey,
    NoAlignment, TempoAnalysis, TempoSection, TempoSections, TrackId,
};

use super::autosave::stopped_write_scene;
use super::guide::two_note_wav;
use super::loop_range::one_second_fixture;
use super::project::{CONFIRM, make_project};
use super::*;
use crate::export_window::{ExportView, ExportWindow};

const TITLE: &str = "MIX 音源を書き出す";
const MENU: &str = "MIX 音源を書き出す…";
const EXPORT: &str = "書き出す…";
const CLOSE: &str = "閉じる";
const RANGE: &str = "範囲";
const RATE: &str = "サンプルレート";
const DEPTH: &str = "ビット深度";
const CHANNELS: &str = "チャンネル";
const DITHER: &str = "小さな音のざらつきを抑える（ディザ）";

const INTRO: &str =
    "カラオケと歌を合わせた 1 つの WAV ファイルを作ります。 迷ったら、設定はそのままで大丈夫です。";
const RATE_NOTE: &str =
    "1 秒間の音を、どれだけ細かく記録するかです。 投稿先に指定がなければ、そのままで大丈夫です。";
const DEPTH_NOTE: &str = "音の大きさを、どれだけ細かく記録するかです。 迷ったら 24 bit のままにしてください。 16 bit は投稿先に指定されたとき、32 bit float はほかの音楽ソフトで続きを作るときに選びます。";
const DITHER_NOTE: &str = "とても小さな雑音を混ぜて、小さな音が荒く聞こえるのを防ぎます。 必要のない所には混ぜません。 迷ったらそのままで大丈夫です。";
const DITHER_NOTE_FLOAT: &str = "32 bit float では必要ありません。";

const NO_AUDIBLE: &str = "音が出るトラックがないため、書き出せません。 音源を読み込むか、トラックのミュートを外してください。";
const TOO_MANY: &str = "音が出るトラックが多すぎるため、書き出せません。 使わないトラックをミュートして、256 本以下にしてください。";
const EMPTY_RANGE: &str = "書き出す範囲の長さが 0 秒のため、書き出せません。 トラックの開始位置が曲の頭より前に行き過ぎていないか、読み込んだ音源が空でないか確かめてください。";
const TOO_LARGE: &str = "ファイルが WAV の上限の 4 GB を超えるため、書き出せません。 範囲を短くするか、サンプルレートかビット深度を下げてください。";

fn missing(name: &str) -> String {
    format!(
        "「{name}」の音源が見つからないか、読み込めないため、書き出せません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください。 使わないトラックなら、ミュートしてください。"
    )
}

fn analyzing(name: &str) -> String {
    format!("「{name}」の解析がまだ終わっていません。 終わってから書き出すのをおすすめします。")
}

impl Fixture {
    /// 「ファイル」>「MIX 音源を書き出す…」を選ぶ (再生中でも使える)。
    #[track_caller]
    fn open_export(&mut self) {
        self.click_menu("ファイル");
        let item = self.menu_item(MENU);
        assert!(item.is_some(), "「{MENU}」の項目がある");
        if let Some(item) = item {
            item.click();
        }
        self.harness.run_steps(3);
    }

    fn export_window_count(&self) -> usize {
        self.harness
            .query_all_by_role_and_label(Role::Window, TITLE)
            .count()
    }

    /// 書き出しの設定画面の中の、役割が `role` で文言が `text` のノード。
    fn export_node(&self, role: Role, text: &str) -> Option<egui_kittest::Node<'_>> {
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
        let window = self.harness.query_by_role_and_label(Role::Window, TITLE);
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

    #[track_caller]
    fn export_button_disabled(&self, label: &str) -> bool {
        let button = self.export_node(Role::Button, label);
        assert!(button.is_some(), "画面に「{label}」のボタンがある");
        button.is_some_and(|button| button.accesskit_node().is_disabled())
    }

    #[track_caller]
    fn press_export_button(&mut self, label: &str) {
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
    fn selected(&self, combo: &str) -> String {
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
    fn choose_export(&mut self, combo: &str, choice: &str) {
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
    fn select_range(&mut self, start: f64, end: f64) {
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
    fn load_short(&mut self, role_item: &str, name: &str) {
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
    assert_eq!(
        fixture.export_labels(),
        [
            INTRO,
            RANGE,
            RATE,
            RATE_NOTE,
            DEPTH,
            DEPTH_NOTE,
            CHANNELS,
            DITHER_NOTE,
        ]
    );
    let dither = fixture
        .export_node(Role::CheckBox, DITHER)
        .map(|n| n.rect());
    let note = fixture
        .export_node(Role::Label, DITHER_NOTE)
        .map(|n| n.rect());
    let export = fixture.export_node(Role::Button, EXPORT).map(|n| n.rect());
    let close = fixture.export_node(Role::Button, CLOSE).map(|n| n.rect());
    let (Some(dither), Some(note), Some(export), Some(close)) = (dither, note, export, close)
    else {
        panic!("ディザ・説明・ボタンがある");
    };
    assert!(dither.bottom() <= note.top());
    assert!(note.bottom() <= export.top());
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
            ("モノラル（左右を混ぜて 1 つにします）".to_string(), true),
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
    fixture.choose_export(CHANNELS, "モノラル（左右を混ぜて 1 つにします）");
    fixture.click_dither();
    let assert_changed = |fixture: &Fixture, what: &str| {
        assert_eq!(fixture.selected(RATE), "48 kHz", "{what}");
        assert_eq!(fixture.selected(DEPTH), "16 bit", "{what}");
        assert_eq!(
            fixture.selected(CHANNELS),
            "モノラル（左右を混ぜて 1 つにします）",
            "{what}"
        );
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
    assert!(
        fixture
            .export_node(Role::Label, DITHER_NOTE_FLOAT)
            .is_some()
    );
    assert!(fixture.export_node(Role::Label, DITHER_NOTE).is_none());
    // 無効のチェックは押しても変わらない
    fixture.click_dither();
    assert_eq!(fixture.dither(), (Some(Toggled::False), false));
    fixture.choose_export(DEPTH, "24 bit");
    assert_eq!(fixture.dither(), on, "24 bit の値は残る");
    assert!(fixture.export_node(Role::Label, DITHER_NOTE).is_some());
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
    // 理由の欄は高さ 140 px まで。 ディザの説明とボタンの間は、欄と上下の間だけになる
    let note = fixture
        .export_node(Role::Label, DITHER_NOTE)
        .map(|n| n.rect());
    let export = fixture.export_node(Role::Button, EXPORT).map(|n| n.rect());
    let (Some(note), Some(export)) = (note, export) else {
        panic!("ディザの説明とボタンがある");
    };
    let between = export.top() - note.bottom();
    assert!((140.0..=160.0).contains(&between), "間の高さ: {between}");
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

struct Alone {
    window: ExportWindow,
    view: ExportView,
    pressed: usize,
}

fn alone(refusal: &[&str], enabled: bool) -> Harness<'static, Alone> {
    let font = fonts::select_system_font(&fonts::default_font_dir());
    let symbol_font = fonts::read_symbol_font(&fonts::default_font_dir());
    let has_font = font.is_some() && symbol_font.is_some();
    let mut builder = Harness::builder()
        .with_size(INITIAL_SIZE)
        .with_context_setup(move |ctx| {
            let mut definitions = egui::FontDefinitions::default();
            fonts::add_system_font(&mut definitions, font.map(|f| f.bytes));
            fonts::add_symbol_font(&mut definitions, symbol_font);
            ctx.set_fonts(definitions);
        });
    if !has_font {
        builder = builder.allow_missing_glyphs();
    }
    let state = Alone {
        window: ExportWindow::default(),
        view: ExportView {
            selection: None,
            loop_range: None,
            match_rate: None,
            analyzing: Vec::new(),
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
