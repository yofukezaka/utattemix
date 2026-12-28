//! カラオケのテンポとキーの判定の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f134-karaoke-analysis-job.md` の検証項目 J2・J5・J7〜J11・J13 と、実装計画の
//! Review Focus)。
//!
//! 判定は `GatedKaraokeAnalyzer` で止めて、決めた結果を返す。 期待値は design doc の `### 文言` の literal。

use eframe::egui::Key;
use egui::accesskit::Role;
use vox_core::test_estimator::GatedKaraokeAnalyzer;
use vox_core::{
    AnalysisFailure, Command, KeyAnalysis, KeyCandidate, KeyChoice, KeyMode, MusicalKey,
    TempoAnalysis, TempoSection, TempoSections, TrackId, TrackKey,
};

use super::guide::{must_part, one_note_wav};
use super::project::CONFIRM;
use super::*;
use crate::auto_correction::{KEY_CHANGED_NOTICE, REANALYZED_NOTICE};
use crate::guide::KaraokeStep;
use crate::messages::karaoke_analysis_failed_message;
use crate::test_shapes::text_styles;

const TITLE: &str = "カラオケ音源を読み込む";
const NEXT_TITLE: &str = "歌ってみたボーカルを読み込む";
const ANALYZE: &str = "テンポとキーを判定する";
const LOAD: &str = "読み込む…";
const NO_TEMPO: &str = "テンポを判定できませんでした。ツールバーの BPM を押して入力してください";
const NO_KEY_DETECTED: &str = "キーを判定できませんでした。キーの一覧から選んでください";
const RESULT: &str = "テンポ 114 BPM、キー E major";
const MENU_ITEM: &str = "テンポとキーを解析し直す";

// ---- 決めた結果 ----

fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
    MusicalKey::new(tonic, mode).expect("主音の番号は 0 以上 11 以下")
}

/// E major・C# minor・B major の 3 つの候補。
fn e_major() -> KeyAnalysis {
    let candidate = |tonic, mode, correlation| KeyCandidate {
        key: key(tonic, mode),
        correlation,
    };
    KeyAnalysis::Detected([
        candidate(4, KeyMode::Major, 0.9),
        candidate(1, KeyMode::Minor, 0.8),
        candidate(11, KeyMode::Major, 0.7),
    ])
}

/// (始まり, BPM) の区切りの列の判定結果。
fn sections(list: &[(Option<f64>, f64)]) -> TempoAnalysis {
    let sections = list
        .iter()
        .map(|&(start, bpm)| TempoSection {
            start: start.map(Seconds),
            bpm,
            bar_start: Seconds(start.unwrap_or(0.0)),
            on_detected_beats: false,
        })
        .collect();
    TempoAnalysis::Detected(TempoSections::new(sections).expect("区切りの条件を満たす"))
}

fn bpm(value: f64) -> TempoAnalysis {
    sections(&[(None, value)])
}

// ---- 治具 ----

impl Fixture {
    /// 判定を止める計算 (114 BPM、E major) を差したセッションで起動する。 `auto_analyze` は自動の解析と判定をするか。
    fn with_karaoke_gate(label: &str, auto_analyze: bool) -> (Fixture, Arc<GatedKaraokeAnalyzer>) {
        let gate = GatedKaraokeAnalyzer::new(bpm(114.0), e_major());
        let analyzer = Arc::clone(&gate);
        let fixture = Fixture::with_config(label, move |config, _| {
            config.karaoke_analyzer = Some(analyzer);
            config.auto_analyze = auto_analyze;
        });
        (fixture, gate)
    }

    /// カラオケ音源を読み込み、トラックが加わるまで描画する (判定のジョブは待たない)。
    #[track_caller]
    fn add_karaoke(&mut self, name: &str, level: i16) {
        let path = self.tmp.write(name, &wav_pcm16(1, 48000, &[level; 4800]));
        let count = self.track_count() + 1;
        self.start_load("カラオケ音源", &path);
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.track_count() < count {
            self.harness.step();
            assert!(Instant::now() < deadline, "読み込みが終わらない");
            std::thread::yield_now();
        }
        self.settle();
        self.harness.run();
    }

    /// カラオケ音源を読み込み、判定を放して反映を待つ。
    #[track_caller]
    fn add_analyzed_karaoke(&mut self, gate: &GatedKaraokeAnalyzer, name: &str, level: i16) {
        gate.release();
        self.add_karaoke(name, level);
        self.wait_jobs();
    }

    /// 識別子 `track` のトラックを削除する。
    #[track_caller]
    fn remove_track(&mut self, track: TrackId) {
        assert!(self.session_mut().apply(Command::RemoveTrack { track }));
        self.harness.run();
    }

    #[track_caller]
    fn apply_and_draw(&mut self, command: Command) {
        assert!(self.session_mut().apply(command), "操作が効く");
        self.harness.run();
    }

    /// ①-1 の、題のほかの文 (上から順)。
    fn karaoke_texts(&self) -> Vec<String> {
        self.guide_step_nodes(0)
            .into_iter()
            .filter(|(role, text, _, _)| *role == Role::Label && text != TITLE)
            .map(|(_, text, _, _)| text)
            .collect()
    }

    /// ①-1 の `テンポとキーを判定する` の (位置, 無効か)。 なければ `None`。
    fn analyze_button(&self) -> Option<(egui::Rect, bool)> {
        self.guide_step_part(0, Role::Button, ANALYZE)
    }

    /// ①-1 の文が `texts` で、`テンポとキーを判定する` の有無が `button` (有効か) で、文が描かれた文字としても出ていることを
    /// 確かめる。 直し方の文は 14 px の `#E6E8EE`、そのほかの文は 12 px の `#9AA1B2` で描く。
    #[track_caller]
    fn assert_step(&self, texts: &[&str], button: Option<bool>, what: &str) {
        assert_eq!(self.karaoke_texts(), texts, "{what}: 文");
        assert_eq!(
            self.analyze_button().map(|(_, disabled)| !disabled),
            button,
            "{what}: `テンポとキーを判定する`"
        );
        let painted = self.painted_texts_in(self.guide_area());
        for text in texts {
            assert!(
                painted.iter().any(|found| found == text),
                "{what}: 「{text}」が描かれている: {painted:?}"
            );
            let style = if [NO_TEMPO, NO_KEY_DETECTED].contains(text) {
                (14.0, Color32::from_rgb(0xE6, 0xE8, 0xEE))
            } else {
                (12.0, Color32::from_rgb(0x9A, 0xA1, 0xB2))
            };
            assert_eq!(
                text_styles(&self.harness, text),
                [style],
                "{what}: 「{text}」の大きさと色"
            );
        }
    }

    /// ①-1 が済みの印か。
    #[track_caller]
    fn assert_marker(&self, done: bool, what: &str) {
        let title = must_part(self.guide_part(Role::Label, TITLE)).0;
        let marked = self
            .done_marks()
            .iter()
            .any(|mark| (mark.y - title.center().y).abs() < 14.0);
        assert_eq!(marked, done, "{what}: 済みの印");
        assert_eq!(
            self.number_text_count(1),
            usize::from(!done),
            "{what}: 番号 1"
        );
    }

    fn painted_in_toolbar(&self) -> Vec<String> {
        let toolbar = must(self.app().layout().toolbar, "toolbar");
        self.painted_texts_in(toolbar.expand(1.0))
    }

    /// 「解析」を開き、「テンポとキーを解析し直す」が無効かを読んで、メニューを閉じる。
    #[track_caller]
    fn reanalyze_disabled(&mut self) -> bool {
        self.open_analysis_menu();
        let disabled = self.item_disabled(MENU_ITEM);
        self.click_menu("解析");
        disabled
    }

    /// 「解析」>「テンポとキーを解析し直す」を選ぶ。
    #[track_caller]
    fn choose_reanalyze_karaoke(&mut self) {
        self.open_analysis_menu();
        self.press_open_menu_item(MENU_ITEM);
    }
}

// ---- J2: 進み具合 ----

#[test]
fn j2_the_step_and_the_status_row_show_the_same_progress() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j2", true);
    fixture.assert_step(&[], None, "カラオケがない");

    fixture.add_karaoke("karaoke.wav", 100);
    gate.wait_entered(1);
    fixture.harness.run();
    fixture.assert_step(&["テンポとキーを判定しています… 0%"], None, "報告の前");
    assert!(fixture.has_label("テンポとキーを判定しています: karaoke 0%"));
    fixture.assert_marker(false, "判定中");

    gate.report(0.5, 0.0);
    fixture.harness.run();
    fixture.assert_step(
        &["テンポとキーを判定しています… 42%"],
        None,
        "テンポの段の半分",
    );
    assert!(fixture.has_label("テンポとキーを判定しています: karaoke 42%"));
    fixture.assert_marker(false, "判定中");

    gate.release();
    fixture.wait_jobs();
    fixture.assert_marker(true, "終わった");
    assert!(!fixture.has_label("テンポとキーを判定しています: karaoke 42%"));
}

#[test]
fn j2_cancelling_brings_back_the_done_mark() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j2-cancel", true);
    fixture.add_karaoke("karaoke.wav", 100);
    gate.wait_entered(1);
    fixture.harness.run();
    fixture.assert_marker(false, "判定中");

    fixture.click_button("キャンセル");
    fixture.wait_jobs();

    fixture.assert_step(&[], Some(true), "キャンセル");
    fixture.assert_marker(true, "キャンセル");
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
}

/// 進捗の 0 と 100 は、`guide::show` に直接渡して確かめる (100 はジョブでは止められない)。
#[test]
fn j2_show_writes_the_percent_of_analyzing_as_given() {
    for (percent, expected) in [
        (0_u8, "テンポとキーを判定しています… 0%"),
        (100, "テンポとキーを判定しています… 100%"),
    ] {
        let mut stage = crate::guide::GuideStage::Basic;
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
            .build_ui(move |ui| {
                let rect = ui.max_rect();
                crate::guide::show(
                    ui,
                    rect,
                    &mut stage,
                    crate::guide::GuideView {
                        cover: crate::guide::CoverVocalStep::NoVocal,
                        karaoke: KaraokeStep::Analyzing { percent },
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
                        export: crate::guide::ExportStep {
                            percent: None,
                            result: None,
                            enabled: true,
                        },
                        correction: crate::guide::CorrectionView {
                            key: vox_core::SongKey::default(),
                            strength: &mut strength,
                            timing_strength: &mut timing_strength,
                            apply: crate::availability::Availability::when(false, || None),
                            clear: crate::availability::Availability::when(false, || None),
                            result: Vec::new(),
                            notices: Vec::new(),
                        },
                    },
                );
            });
        harness.run();
        assert!(
            harness.query_by_label(expected).is_some(),
            "percent = {percent}"
        );
    }
}

// ---- J5: 反映 ----

#[test]
fn j5_the_result_shows_the_estimated_values_and_one_undo_returns_to_not_analyzed() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j5", true);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.assert_step(&[RESULT], None, "反映の後");
    let toolbar = fixture.painted_in_toolbar();
    for text in ["114 BPM 推定", "E major 推定"] {
        assert!(
            toolbar.iter().any(|found| found == text),
            "ツールバーに「{text}」: {toolbar:?}"
        );
    }
    // ①-3 のキーの選択の `推定` は残る
    let guide = fixture.painted_texts_in(fixture.guide_area());
    assert!(
        guide.iter().any(|found| found == "E major 推定"),
        "①-3 のキーの選択に `推定`: {guide:?}"
    );
    let node = fixture.toolbar_key_node();
    assert!(node.is_some(), "キーの選択がある");
    if let Some(node) = node {
        node.click();
    }
    fixture.harness.run_steps(3);
    let candidates: Vec<String> = fixture
        .popup_choices()
        .iter()
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| label.starts_with("推定 "))
        .collect();
    assert_eq!(
        candidates,
        ["推定 E major", "推定 C# minor", "推定 B major"]
    );
    // 描いた文字でも、見出しの下に 3 つの候補が可能性の高い順に並ぶ
    let painted: Vec<String> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text.galley.text().to_string()),
            _ => None,
        })
        .collect();
    let expected = ["推定", "E major", "C# minor", "B major", "すべてのキー"];
    assert!(
        painted
            .windows(expected.len())
            .any(|found| found == expected),
        "{painted:?}"
    );
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run_steps(3);

    fixture.click_button("元に戻す");

    fixture.assert_step(&[], Some(true), "反映を元に戻した");
    fixture.assert_marker(true, "反映を元に戻した");
}

#[test]
fn j5_the_analyze_button_starts_the_analysis_again() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j5-button", true);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);
    fixture.click_button("元に戻す");
    gate.hold();

    fixture.click_button(ANALYZE);

    gate.wait_entered(2);
    fixture.harness.run();
    fixture.assert_step(&["テンポとキーを判定しています… 0%"], None, "判定中");
    gate.release();
    fixture.wait_jobs();
    fixture.assert_step(&[RESULT], None, "やり直しの後");
}

// ---- J4・J5: 使うカラオケが替わるとき ----

#[test]
fn j4_the_remaining_karaoke_shows_the_analyze_button_after_the_analyzed_one_is_removed() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j4", true);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);
    fixture.add_karaoke("second.wav", 200);
    fixture.assert_step(&[RESULT], None, "2 つ目は判定しない");

    fixture.remove_track(TrackId(1));

    fixture.assert_step(&[], Some(true), "判定した方を消した");
    assert_eq!(gate.entered(), 1);
    gate.set_result(bpm(90.0), e_major());
    fixture.click_button(ANALYZE);
    fixture.wait_jobs();
    fixture.assert_step(
        &["テンポ 90 BPM、キー E major"],
        None,
        "残ったカラオケを判定した",
    );
    assert_eq!(gate.entered(), 2);
}

#[test]
fn j5_reloading_the_same_file_after_removing_the_karaoke_shows_the_result_again() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j5-reload", true);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);
    fixture.remove_track(TrackId(1));
    fixture.assert_step(&[], None, "消した");

    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    assert_eq!(gate.entered(), 2);
    fixture.assert_step(&[RESULT], None, "同じファイルを読み込み直した");
}

#[test]
fn an_unanalyzed_karaoke_with_only_manual_values_still_shows_only_the_button() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-manual-unanalyzed", false);
    fixture.add_karaoke("karaoke.wav", 100);

    fixture.apply_and_draw(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 120.0,
        keep_beats: false,
    });
    fixture.apply_and_draw(Command::SetKey {
        key: Some(key(4, KeyMode::Major)),
    });

    fixture.assert_step(&[], Some(true), "手の値だけ");
    let toolbar = fixture.painted_in_toolbar();
    for text in ["120 BPM", "E major"] {
        assert!(
            toolbar.iter().any(|found| found == text),
            "ツールバーに「{text}」: {toolbar:?}"
        );
    }
    assert_eq!(gate.entered(), 0);
}

// ---- J7: 知らせ ----

/// 補正済みの歌ってみたボーカル (キーなしで補正) があるところに、E major と判定するカラオケを読み込む前の場面。
/// `before` は、補正の前に行う操作。
fn corrected_vocal(label: &str, before: &[Command]) -> (Fixture, Arc<GatedKaraokeAnalyzer>) {
    let (mut fixture, gate) = Fixture::with_karaoke_gate(label, true);
    let path = fixture.tmp.write("vocal.wav", &one_note_wav());
    fixture.load(&path);
    fixture.wait_jobs();
    for command in before {
        fixture.apply_and_draw(command.clone());
    }
    fixture.click_button("補正する");
    assert!(
        fixture
            .session()
            .committed_document()
            .auto_pitch()
            .is_some(),
        "補正をかけた"
    );
    (fixture, gate)
}

fn has_key_notice(fixture: &Fixture) -> bool {
    assert!(!fixture.has_label(REANALYZED_NOTICE));
    fixture.has_label(KEY_CHANGED_NOTICE)
}

#[test]
fn j7_the_notice_appears_when_the_analysis_changes_the_effective_key() {
    let (mut fixture, gate) = corrected_vocal("ka-j7", &[]);
    assert!(!has_key_notice(&fixture), "判定の前");

    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    assert!(has_key_notice(&fixture), "判定でキーが変わった");
}

#[test]
fn j7_no_notice_when_the_effective_key_does_not_change() {
    let (mut fixture, gate) = corrected_vocal(
        "ka-j7-manual",
        &[Command::SetKey {
            key: Some(key(5, KeyMode::Major)),
        }],
    );

    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    assert!(
        fixture
            .session()
            .committed_document()
            .song_key()
            .detected
            .is_some(),
        "判定は入った"
    );
    assert!(!has_key_notice(&fixture));
}

#[test]
fn j7_no_notice_when_only_tracks_with_their_own_key_were_corrected() {
    let (mut fixture, gate) = corrected_vocal(
        "ka-j7-own",
        &[Command::SetTrackKey {
            track: TrackId(1),
            key: TrackKey::Own(KeyChoice::Key(key(5, KeyMode::Major))),
        }],
    );

    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    assert!(
        fixture
            .session()
            .committed_document()
            .song_key()
            .detected
            .is_some(),
        "判定は入った"
    );
    assert!(!has_key_notice(&fixture));
}

// ---- J8: 判定できないとき ----

#[test]
fn j8_an_undetectable_tempo_shows_two_lines_and_a_typed_bpm_fills_the_tempo_line() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j8-tempo", true);
    gate.set_result(TempoAnalysis::Undetectable, e_major());
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.assert_step(&[NO_TEMPO, "キー E major"], None, "テンポだけ判定できない");
    assert_eq!(fixture.error_messages(), Vec::<String>::new());

    fixture.open_tempo_window("— BPM");
    fixture.enter_tempo("120");

    fixture.assert_step(&["テンポ 120 BPM、キー E major"], None, "BPM を入れた");
}

#[test]
fn j8_an_undetectable_key_shows_two_lines() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j8-key", true);
    gate.set_result(bpm(114.0), KeyAnalysis::Undetectable);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.assert_step(
        &["テンポ 114 BPM", NO_KEY_DETECTED],
        None,
        "キーだけ判定できない",
    );
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
}

#[test]
fn j8_nothing_detected_shows_two_lines_until_the_project_is_reopened() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j8-none", true);
    gate.set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.assert_step(&[NO_TEMPO, NO_KEY_DETECTED], None, "両方判定できない");
    fixture.assert_marker(true, "両方判定できない");
    assert_eq!(fixture.error_messages(), Vec::<String>::new());

    fixture.open_tempo_window("— BPM");
    fixture.enter_tempo("120");
    fixture.assert_step(&["テンポ 120 BPM", NO_KEY_DETECTED], None, "BPM を入れた");

    // 消す判定値がなかったので、開き直すと未判定に戻る
    let dir = fixture.save_as("none");
    fixture.open_dir(&dir);
    fixture.assert_step(&[], Some(true), "開き直した");
}

#[test]
fn j8_erasing_the_previous_values_keeps_the_text_after_reopening_and_undo_returns_to_not_analyzed()
{
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j8-erase", true);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);
    fixture.remove_track(TrackId(1));
    gate.set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);

    fixture.add_analyzed_karaoke(&gate, "second.wav", 200);

    fixture.assert_step(&[NO_TEMPO, NO_KEY_DETECTED], None, "判定値を消した");
    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    let dir = fixture.save_as("erased");
    fixture.open_dir(&dir);
    fixture.assert_step(&[NO_TEMPO, NO_KEY_DETECTED], None, "開き直した");

    fixture.click_button("元に戻す");
    fixture.assert_step(&[], Some(true), "反映を元に戻した");
}

#[test]
fn j8_an_undone_erasing_reflection_shows_not_analyzed_in_the_same_run() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j8-undo", true);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);
    fixture.remove_track(TrackId(1));
    gate.set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
    fixture.add_analyzed_karaoke(&gate, "second.wav", 200);

    fixture.click_button("元に戻す");

    // この起動で両方とも判定できなかったが、前のカラオケの判定値が戻っている
    fixture.assert_step(&[], Some(true), "反映を元に戻した");
    assert!(
        fixture
            .painted_in_toolbar()
            .iter()
            .any(|text| text == "114 BPM 推定"),
        "判定値はツールバーに出る"
    );
}

// ---- J9: 結果の文 ----

#[test]
fn j9_manual_values_have_no_estimated_mark_and_win_over_detected_ones() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j9-manual", true);
    gate.set_result(bpm(100.0), e_major());
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.apply_and_draw(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 114.0,
        keep_beats: false,
    });
    fixture.assert_step(&["テンポ 114 BPM、キー E major"], None, "テンポだけ手の値");
    fixture.apply_and_draw(Command::SetKey {
        key: Some(key(4, KeyMode::Major)),
    });
    fixture.assert_step(&["テンポ 114 BPM、キー E major"], None, "両方手の値");
    fixture.apply_and_draw(Command::SetKey { key: None });
    fixture.assert_step(&["テンポ 114 BPM、キー キーなし"], None, "手のキーなし");
}

#[test]
fn j9_a_manual_no_key_counts_as_a_value_while_the_tempo_is_estimated() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j9-nokey", true);
    gate.set_result(bpm(114.0), KeyAnalysis::Undetectable);
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.apply_and_draw(Command::SetKey { key: None });

    fixture.assert_step(&["テンポ 114 BPM、キー キーなし"], None, "キーなし");
}

#[test]
fn j9_two_sections_show_the_smallest_and_the_largest_bpm() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j9-range", true);
    gate.set_result(sections(&[(None, 126.0), (Some(8.0), 114.0)]), e_major());
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.assert_step(
        &["テンポ 114〜126 BPM、キー E major"],
        None,
        "判定値の区切りが 2 つ",
    );

    // 同じ値を入れて手の値にする
    fixture.apply_and_draw(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 126.0,
        keep_beats: false,
    });
    fixture.assert_step(
        &["テンポ 114〜126 BPM、キー E major"],
        None,
        "手の値の区切りが 2 つ",
    );
}

#[test]
fn j9_sections_that_read_the_same_are_written_once() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j9-same", true);
    gate.set_result(
        sections(&[(None, 114.001), (Some(8.0), 114.002)]),
        e_major(),
    );
    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    fixture.assert_step(&[RESULT], None, "表示が同じ");
}

// ---- J10・J11: 手で始める ----

#[test]
fn j10_the_menu_starts_the_analysis_of_the_used_karaoke() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j10", false);
    assert!(fixture.reanalyze_disabled(), "カラオケがない");

    fixture.add_karaoke("karaoke.wav", 100);
    fixture.assert_step(&[], Some(true), "自動では始めない");
    assert!(!fixture.reanalyze_disabled(), "未判定");

    fixture.choose_reanalyze_karaoke();
    gate.wait_entered(1);
    fixture.harness.run();
    assert!(fixture.reanalyze_disabled(), "判定中");

    gate.release();
    fixture.wait_jobs();
    fixture.assert_step(&[RESULT], None, "判定の後");
    assert!(!fixture.reanalyze_disabled(), "判定済みでもやり直せる");
    fixture.choose_reanalyze_karaoke();
    fixture.wait_jobs();
    assert_eq!(gate.entered(), 2);
}

#[test]
fn j11_an_opened_project_waits_for_the_button_and_a_missing_source_disables_it() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j11", false);
    fixture.add_karaoke("karaoke.wav", 100);
    let dir = fixture.save_as("unanalyzed");

    fixture.open_dir(&dir);
    fixture.assert_step(&[], Some(true), "開いた");
    assert_eq!(gate.entered(), 0);

    std::fs::remove_file(fixture.tmp.path().join("karaoke.wav")).unwrap();
    fixture.open_dir(&dir);
    let hash = fixture.session().document().tracks()[0].source;
    assert!(
        fixture.session().missing_source(&hash).is_some(),
        "参照切れ"
    );
    fixture.assert_step(&[], Some(false), "参照切れ");
    assert!(fixture.reanalyze_disabled(), "参照切れ");
    let button = must_part(fixture.analyze_button()).0;
    fixture.click_at(button.center());
    assert!(fixture.session().jobs().is_empty());
}

#[test]
fn j11_the_analyze_button_cannot_be_pressed_while_a_confirmation_is_open() {
    let (mut fixture, _gate) = Fixture::with_karaoke_gate("ka-j11-confirm", false);
    fixture.add_karaoke("karaoke.wav", 100);
    let button = must_part(fixture.analyze_button()).0;
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));
    let dialog = fixture
        .harness
        .get_by_label("保存する")
        .rect()
        .union(fixture.harness.get_by_label("キャンセル").rect())
        .expand(16.0);
    assert!(
        !dialog.intersects(button),
        "ボタンがダイアログに隠れていない"
    );

    fixture.click_at(button.center());

    assert!(fixture.session().jobs().is_empty());
    assert!(fixture.has_label(CONFIRM));
}

#[test]
fn j11_the_analyze_button_is_disabled_while_closing() {
    let (mut fixture, _gate) = Fixture::with_karaoke_gate("ka-j11-closing", false);
    fixture.add_karaoke("karaoke.wav", 100);
    assert_eq!(
        fixture.analyze_button().map(|part| part.1),
        Some(false),
        "閉じる要求の前は有効"
    );
    // 未保存の変更があると確認のダイアログが出るので、保存してから閉じる
    fixture.save_as("saved");

    fixture.push_close();
    fixture.harness.step();
    let (button, disabled) = must_part(fixture.analyze_button());
    assert!(disabled, "閉じる要求の後は無効");
    fixture.click_at(button.center());
    assert!(fixture.session().jobs().is_empty());
}

#[test]
fn j11_a_press_in_the_frame_of_the_close_request_does_not_start() {
    let (mut fixture, _gate) = Fixture::with_karaoke_gate("ka-j11-frame", false);
    fixture.add_karaoke("karaoke.wav", 100);
    // 未保存の変更があると確認のダイアログが出るので、保存してから閉じる
    fixture.save_as("saved");
    let button = must_part(fixture.analyze_button()).0;
    let pos = button.center();
    fixture.frame_with(vec![pointer_moved(pos)]);
    fixture.frame_with(vec![primary_button(pos, true)]);
    fixture.push_close();
    fixture.frame_with(vec![primary_button(pos, false)]);

    assert!(fixture.session().jobs().is_empty());
    assert!(!fixture.session().has_running_jobs());
}

// ---- J13: 失敗 ----

#[test]
fn j13_the_failure_sentences_name_the_karaoke_and_the_cause() {
    for (failure, expected) in [
        (
            AnalysisFailure::SourceUnreadable,
            "「karaoke」のテンポとキーを判定できませんでした。音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「テンポとキーを解析し直す」でやり直してください。",
        ),
        (
            AnalysisFailure::UnsupportedSampleRate { sample_rate: 7999 },
            "「karaoke」のテンポとキーを判定できませんでした。この音源のサンプルレート（7999 Hz）には対応していません。",
        ),
        (
            AnalysisFailure::Internal,
            "「karaoke」のテンポとキーの判定に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「テンポとキーを解析し直す」でやり直してください。",
        ),
    ] {
        assert_eq!(
            karaoke_analysis_failed_message("karaoke", failure),
            expected
        );
    }
}

#[test]
fn j13_a_failed_analysis_shows_the_error_window_and_changes_nothing() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-j13", true);
    gate.set_panic(true);

    fixture.add_karaoke("karaoke.wav", 100);
    fixture.wait_jobs();

    assert_eq!(
        fixture.error_messages(),
        [
            "「karaoke」のテンポとキーの判定に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「テンポとキーを解析し直す」でやり直してください。"
        ]
    );
    assert_eq!(fixture.history(), 1);
    fixture.assert_step(&[], Some(true), "失敗");
    fixture.assert_marker(true, "失敗");
}

// ---- 入力の途中で判定が終わる ----

#[test]
fn a_bpm_being_typed_stays_when_the_analysis_finishes_and_becomes_the_manual_value() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-typing", true);
    fixture.add_karaoke("karaoke.wav", 100);
    gate.wait_entered(1);
    fixture.open_tempo_window("— BPM");
    fixture.type_tempo("120");

    gate.release();
    fixture.wait_jobs();
    assert_eq!(fixture.bpm_field_value(), "120", "打った文字は消えない");

    fixture.harness.key_press(Key::Enter);
    fixture.harness.run();
    assert_eq!(fixture.bpms(), [120.0]);
    assert!(fixture.manual_tempo(), "手の値になる");
}

// ---- 狭い右ペイン ----

/// ①-1 の文が、省略されずに折り返して全文描かれ、ガイドの内側にあり、`テンポとキーを判定する` と ①-2 の題に重ならないことを
/// 確かめる。
#[track_caller]
fn assert_wrapped_inside(fixture: &Fixture, texts: &[&str]) {
    let area = fixture.guide_area().expand(1e-3);
    let next_title = must_part(fixture.guide_part(Role::Label, NEXT_TITLE)).0;
    let load = must_part(fixture.guide_step_part(0, Role::Button, LOAD)).0;
    let mut bottom = load.bottom();
    for text in texts {
        let painted: Vec<(egui::Rect, usize, bool)> = fixture
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(painted) if painted.galley.text() == *text => Some((
                    painted.visual_bounding_rect(),
                    painted.galley.rows.len(),
                    painted
                        .galley
                        .rows
                        .iter()
                        .any(|row| row.text().ends_with('…')),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(painted.len(), 1, "「{text}」を描いた文字が 1 つ");
        let (rect, rows, truncated) = painted[0];
        assert!(rows >= 2, "「{text}」は折り返す: {rows} 行");
        assert!(!truncated, "「{text}」は省略しない");
        assert!(area.contains_rect(rect), "{rect:?} は {area:?} の内側");
        assert!(
            rect.top() >= bottom - 1e-3,
            "「{text}」{rect:?} は前の部品の下 ({bottom})"
        );
        bottom = rect.bottom();
    }
    if let Some((button, _)) = fixture.analyze_button() {
        assert!(area.contains_rect(button), "{button:?} は {area:?} の内側");
        assert!(
            button.top() >= bottom - 1e-3,
            "`テンポとキーを判定する` {button:?} は文の下 ({bottom})"
        );
        bottom = button.bottom();
    }
    assert!(
        next_title.top() >= bottom - 1e-3,
        "①-2 の題 {next_title:?} は ①-1 の下 ({bottom})"
    );
}

/// `テンポとキーを判定する` が、ボタンの中で折り返して全文を出し、ガイドの内側にあること。
#[track_caller]
fn assert_analyze_button_wraps(fixture: &Fixture) {
    let area = fixture.guide_area().expand(1e-3);
    let (button, _) = must_part(fixture.analyze_button());
    assert!(area.contains_rect(button), "{button:?} は {area:?} の内側");
    let painted: Vec<(egui::Rect, usize, String, bool)> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(painted) if painted.galley.text() == ANALYZE => Some((
                painted.visual_bounding_rect(),
                painted.galley.rows.len(),
                painted.galley.rows.iter().map(|row| row.text()).collect(),
                painted.galley.elided,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(painted.len(), 1, "ボタンの文字が 1 つ");
    let (text, rows, joined, elided) = painted[0].clone();
    assert!(rows >= 2, "折り返す: {rows} 行");
    assert_eq!(joined, ANALYZE, "全文");
    assert!(!elided, "省略しない");
    assert!(
        button.expand(0.5).contains_rect(text),
        "文字 {text:?} はボタン {button:?} の内側"
    );
}

#[test]
fn a_tempo_range_wraps_inside_the_narrowest_side_pane() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-narrow-range", true);
    gate.set_result(sections(&[(None, 126.0), (Some(8.0), 114.0)]), e_major());
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");

    fixture.add_analyzed_karaoke(&gate, "karaoke.wav", 100);

    assert_wrapped_inside(&fixture, &["テンポ 114〜126 BPM、キー E major"]);
}

#[test]
fn the_longest_texts_wrap_inside_the_narrowest_side_pane() {
    let (mut fixture, gate) = Fixture::with_karaoke_gate("ka-narrow", false);
    gate.set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");

    fixture.add_karaoke("karaoke.wav", 100);
    assert_wrapped_inside(&fixture, &[]);
    assert_analyze_button_wraps(&fixture);

    gate.release();
    fixture.click_button(ANALYZE);
    fixture.wait_jobs();
    assert_wrapped_inside(&fixture, &[NO_TEMPO, NO_KEY_DETECTED]);
}
