//! 補正の強さの `しない` の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-29-f211-correction-strength-off.md` の検証項目 N4・N5・N7〜N15)。 コマンドが値と記録を
//! どう書くかは `vox-core` のテストが確かめる。
//!
//! feature doc `docs/superpowers/specs/2026-12-29-f220-correction-test-gaps.md` の検証項目 T3 (`しない` の上書きで残るもの)
//! も確かめる。
//!
//! 場面は `app_tests/timing_correction.rs` と同じ (48000 Hz、100 px/秒、120 BPM。 8 分の線は 12000 フレームおき)。
//! 期待値は feature doc と design doc の literal。

use std::sync::Arc;

use egui::accesskit::{Role, Toggled};
use vox_core::{
    AutoPitchRecord, BeatResolution, Command, FrameOffset, KeyChoice, KeyMode, MusicalKey, Note,
    NoteId, Pyin, SourceFrame, SourceHash, TrackCorrection, TrackKey,
};

use super::auto_correction::{APPLY, APPLY_ITEM, CLEAR, Kind, plain};
use super::autosave::Opts;
use super::autosave::a8_start;
use super::disabled_reasons_notes::{Shown, blocked, open};
use super::guide::must_part;
use super::guide::two_note_wav;
use super::time_map_view::quantized;
use super::timing_correction::{
    auto_of, off_line_scene, quantize_of, two_vocal_scene, with_tempo, without_tempo,
};
use super::timing_drag::{hand, note_of, timed};
use super::*;
use crate::auto_correction::{CorrectionRequest, CorrectionStrength, TimingStrength};

const ITEM: &str = "手で直した音符も補正する…";
const BOTH_OFF: &str = "補正の強さかタイミングの強さを選ぶと使えます";
const NO_VOCAL: &str = "歌ってみたボーカルを読み込むと使えます";
const ANALYZING: &str = "音符に分け終わると使えます";
const NOT_ANALYZED: &str = "「解析」→「音符を解析し直す」で音符に分けると使えます";
const NO_NOTES: &str = "このトラックには音符がありません";
const NO_TARGET: &str = "対象の音符がありません";
const CONFIRM_OVERWRITE: &str = "消して補正する";

const NO_TEMPO: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";
const CANNOT_ESTIMATE: &str = "音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください";
const KEY_CHANGED: &str = "キーが変わりました。かけ直してください";
const TIMING_OFF: &str = "テンポか開始位置が変わりました。かけ直してください";
const REANALYZED: &str = "解析し直しました。かけ直してください";

/// 手順 3 の番号。
const STEP_NUMBER: u8 = 3;

fn d_major() -> Option<MusicalKey> {
    MusicalKey::new(2, KeyMode::Major)
}

/// 2 つのボーカル (トラック 0 は 20 個、トラック 1 は 1 個) の場面で、細かさを 16 分にしてどちらも推定できるようにしたもの。
fn two_estimated_tracks(label: &str) -> Fixture {
    let mut fixture = two_vocal_scene(label, vec![timed(1, 1100, 1400)]);
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture
}

impl Fixture {
    /// ①-3 の補正の強さの項目 `item` を押す。
    #[track_caller]
    fn choose_correction(&mut self, item: &str) {
        self.press_step(&format!("補正の強さ: {item}"));
    }

    /// 補正の強さを `しない` にして、`補正する` を押す。
    #[track_caller]
    fn apply_without_pitch(&mut self) {
        self.choose_correction("しない");
        self.press_step(APPLY);
    }

    /// ①-3 が済みの印か (番号の文字を描いていない)。
    fn step_is_done(&self) -> bool {
        self.number_text_count(STEP_NUMBER) == 0
    }

    /// すべてのトラックの音符の、(音の高さの補正の値があるか、タイミングの補正の値があるか) の数。
    fn value_counts(&self) -> (usize, usize) {
        let document = self.session().committed_document();
        let notes: Vec<Note> = document
            .tracks()
            .iter()
            .filter_map(|track| track.analysis.as_ref())
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes().iter().cloned())
            .collect();
        (
            notes
                .iter()
                .filter(|note| note.center.auto.is_some())
                .count(),
            notes
                .iter()
                .filter(|note| note.timing.quantize.is_some())
                .count(),
        )
    }

    /// (`補正する`、`ボーカルを自動補正`) の (有効か, ホバーの行)。
    #[track_caller]
    fn apply_shown(&mut self) -> [Shown; 2] {
        [
            self.guide_shown(Role::Button, APPLY),
            self.menu_shown("補正", APPLY_ITEM),
        ]
    }

    /// 2 つの強さを `しない` にする。
    #[track_caller]
    fn choose_both_off(&mut self) {
        self.choose_correction("しない");
        self.choose_timing("しない");
    }
}

// ---- N4: 選ぶだけでは何も変わらない ----

#[test]
fn n4_choosing_off_changes_nothing_and_it_survives_new_and_open() {
    let mut fixture = Fixture::correction_fixture("co-n4", &[plain(&[Kind::Plain])]);
    let toggled = |fixture: &Fixture| {
        fixture
            .harness
            .query_by_role_and_label(Role::Button, "補正の強さ: しない")
            .and_then(|node| node.accesskit_node().toggled())
    };
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Normal
    );
    assert_eq!(toggled(&fixture), Some(Toggled::False));
    let document = Arc::clone(fixture.session().document());
    let history = fixture.history();

    fixture.choose_correction("しない");
    assert_eq!(fixture.app().correction_strength(), CorrectionStrength::Off);
    assert_eq!(toggled(&fixture), Some(Toggled::True));
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Normal);

    let song = fixture.save_as("song");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.app().correction_strength(), CorrectionStrength::Off);
    fixture.open_dir(&song);
    assert_eq!(fixture.app().correction_strength(), CorrectionStrength::Off);
}

#[test]
fn n4_recovering_keeps_off() {
    let (mut fixture, _folder) = a8_start("co-n4-recover", Opts::new());
    fixture
        .harness
        .state_mut()
        .set_correction_strength_for_test(CorrectionStrength::Off);
    fixture.harness.run();
    fixture.recover();
    fixture.wait_recovered_and_reopen();
    assert_eq!(fixture.track_count(), 2, "復旧した");
    assert_eq!(fixture.app().correction_strength(), CorrectionStrength::Off);
}

// ---- N5: 前の高さの補正を消して、タイミングだけを補正する ----

#[test]
fn n5_off_removes_the_pitch_values_of_every_track_in_one_undo() {
    let mut fixture = two_estimated_tracks("co-n5");
    fixture.press_step(APPLY);
    // タイミングの値は、位置が動く音符 (トラック 0 の 11 個目と、トラック 1 の音符) だけが持つ
    assert_eq!(fixture.value_counts(), (21, 2), "前提");
    // 表示していないトラックの値も消える
    let hidden = fixture.track_id(1);
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track: hidden,
        visible: false
    }));
    fixture.harness.run();
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();

    fixture.apply_without_pitch();
    assert_eq!(fixture.value_counts(), (0, 2));
    assert!(fixture.session().document().auto_pitch().is_some());
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *before);
}

// ---- N7: 補正率 0% とは別 ----

#[test]
fn n7_zero_percent_on_selected_notes_writes_values_and_record_even_with_off() {
    let mut fixture = Fixture::correction_fixture("co-n7", &[plain(&[Kind::Plain])]);
    fixture.choose_correction("しない");
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.set_percent(0.0);
    fixture.press_detail("選択を補正");
    assert_eq!(auto_of(&fixture, 1), Some(6040.0));
    assert!(fixture.session().document().auto_pitch().is_some());
}

// ---- N8: 結果の文、直し方の文、ホバー ----

#[test]
fn n8_without_a_tempo_there_is_only_the_fix_sentence_and_the_old_values_are_gone() {
    // テンポがない版で、前の補正の値 (高さとタイミング) と記録が残っている
    let mut before = quantized(timed(1, 1100, 1400), 50_400, 14_400);
    before.center.auto = Some(vox_core::Cents(6008.0));
    let mut fixture = without_tempo("co-n8-tempo", vec![before], &[(1100, 1400)]);
    let track = fixture.track_id(0);
    fixture.set_record(Some(AutoPitchRecord {
        tracks: [(
            track,
            TrackCorrection {
                key: None,
                timing: None,
            },
        )]
        .into(),
        reanalyzed: false,
    }));
    assert_eq!(fixture.value_counts(), (1, 1), "前提");

    fixture.apply_without_pitch();
    assert_eq!(fixture.step_sentences(), [NO_TEMPO]);
    assert_eq!(
        fixture.app().correction_result_text().as_deref(),
        Some(NO_TEMPO)
    );
    assert_eq!(fixture.app().correction_result_hint(), None);
    assert_eq!(fixture.value_counts(), (0, 0));
    assert!(!fixture.step_is_done());
}

#[test]
fn n8_when_no_track_can_be_estimated_there_is_only_the_fix_sentence() {
    let mut fixture = off_line_scene("co-n8-cannot");
    fixture.press_step(APPLY);
    assert_eq!(fixture.value_counts(), (1, 1), "前提");
    fixture.set_resolution(BeatResolution::Auto);
    fixture.apply_without_pitch();
    assert_eq!(fixture.step_sentences(), [CANNOT_ESTIMATE]);
    assert_eq!(fixture.app().correction_result_hint(), None);
    assert_eq!(fixture.value_counts(), (0, 0));
}

#[test]
fn n8_when_only_some_tracks_can_be_estimated_the_timing_count_comes_with_their_names() {
    let mut fixture = two_vocal_scene("co-n8-partial", vec![timed(1, 1100, 1400)]);
    fixture.apply_without_pitch();
    let named = format!("「cover1」は、{CANNOT_ESTIMATE}");
    assert_eq!(
        fixture.step_sentences(),
        ["タイミング 1 個を補正しました", named.as_str()]
    );
    assert_eq!(fixture.app().correction_result_hint(), None);
}

#[test]
fn n8_the_hover_names_only_the_positions_moved_by_hand() {
    let mut fixture = with_tempo(
        "co-n8-hand",
        vec![timed(1, 1100, 1400), hand(timed(2, 4100, 4400), 4150, 300)],
        &[(1100, 1400), (4100, 4400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    fixture.apply_without_pitch();
    assert_eq!(fixture.step_sentences(), ["タイミング 1 個を補正しました"]);
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で動かした 1 個の位置は、そのままです")
    );
    let pos = must_part(fixture.guide_part(Role::Label, "タイミング 1 個を補正しました"))
        .0
        .center();
    assert_eq!(
        fixture.tooltip_lines(pos),
        ["手で動かした 1 個の位置は、そのままです"]
    );
}

// ---- N9: 済みの印 ----

/// `しない` で補正して、タイミングの値だけを持つ版にした場面。
fn timing_only_done(label: &str) -> Fixture {
    let mut fixture = off_line_scene(label);
    fixture.apply_without_pitch();
    assert_eq!(fixture.value_counts(), (0, 1), "前提");
    fixture
}

#[test]
fn n9_a_timing_value_alone_marks_the_step_done_until_cleared_or_undone() {
    let mut fixture = off_line_scene("co-n9");
    assert!(!fixture.step_is_done());
    fixture.apply_without_pitch();
    assert!(fixture.step_is_done());
    fixture.ctrl_z();
    assert!(!fixture.step_is_done(), "元に戻す");

    let mut fixture = timing_only_done("co-n9-clear");
    fixture.press_step(CLEAR);
    assert!(!fixture.step_is_done(), "取り消し");
}

#[test]
fn n9_a_hand_note_alone_is_done_although_nothing_moved() {
    // 手で動かした音符だけは K に数えないが、タイミングの値を持つ
    let mut fixture = with_tempo(
        "co-n9-hand",
        vec![hand(timed(1, 4100, 4400), 4150, 300)],
        &[(4100, 4400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    fixture.apply_without_pitch();
    assert_eq!(fixture.step_sentences(), ["タイミング 0 個を補正しました"]);
    assert_eq!(fixture.value_counts(), (0, 1));
    assert!(fixture.step_is_done());
}

#[test]
fn n9_n10_a_note_on_the_line_leaves_no_value_so_the_step_keeps_its_number() {
    let mut fixture = with_tempo("co-n9-line", vec![timed(1, 1000, 1300)], &[(1000, 1300)]);
    fixture.set_resolution(BeatResolution::Eighth);
    fixture.apply_without_pitch();
    assert_eq!(fixture.step_sentences(), ["タイミング 0 個を補正しました"]);
    assert_eq!(fixture.value_counts(), (0, 0));
    assert!(!fixture.step_is_done());
    assert_eq!(fixture.session().document().auto_pitch(), None);
    assert!(!fixture.step_button_enabled(CLEAR));
}

#[test]
fn n9_reanalyzing_removes_the_mark_and_shows_the_notice_even_after_off() {
    let mut fixture = Fixture::with_estimator("co-n9-reanalyze", Arc::new(Pyin::new()));
    let path = fixture.tmp.write("voice.wav", &two_note_wav());
    fixture.load(&path);
    fixture.choose_notes();
    fixture.wait_jobs();
    let karaoke = fixture.tmp.write("karaoke.wav", &silent_wav(10, &[]));
    fixture.start_load("カラオケ音源", &karaoke);
    fixture.wait_jobs_and_reopen();
    fixture.set_tempo_120();
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.apply_without_pitch();
    assert!(fixture.step_is_done(), "前提");

    fixture.choose_notes();
    fixture.wait_jobs();
    assert!(!fixture.step_is_done());
    let sentences = fixture.step_sentences();
    assert_eq!(sentences.last().map(String::as_str), Some(REANALYZED));
    assert!(!sentences.iter().any(|text| text == KEY_CHANGED));
}

// ---- N10: 値が残らない補正 ----

#[test]
fn n10_when_no_value_remains_the_record_goes_and_clear_cannot_be_pressed() {
    let mut fixture = without_tempo("co-n10", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.press_step(APPLY);
    assert!(fixture.step_button_enabled(CLEAR), "前提");
    let history = fixture.history();

    fixture.apply_without_pitch();
    assert_eq!(fixture.value_counts(), (0, 0));
    assert_eq!(fixture.session().document().auto_pitch(), None);
    assert!(!fixture.step_button_enabled(CLEAR));
    assert!(!fixture.correction_item_enabled(CLEAR));
    assert!(!fixture.step_is_done());
    assert_eq!(fixture.history(), history + 1);

    // 何も変わらないので、履歴は増えない
    fixture.press_step(APPLY);
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn n10_with_a_timing_value_left_the_record_stays_and_pressing_again_adds_no_history() {
    let mut fixture = timing_only_done("co-n10-left");
    assert!(fixture.session().document().auto_pitch().is_some());
    assert!(fixture.step_button_enabled(CLEAR));
    let history = fixture.history();
    fixture.press_step(APPLY);
    assert_eq!(fixture.history(), history);
}

// ---- N11: キーの知らせ ----

#[test]
fn n11_no_key_notice_after_off_while_the_other_notices_appear() {
    let mut fixture = timing_only_done("co-n11");
    let summary = "タイミング 1 個を補正しました";
    fixture.set_key(d_major());
    assert_eq!(fixture.step_sentences(), [summary], "曲のキー");
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetTrackKey {
        track,
        key: TrackKey::Own(KeyChoice::from(MusicalKey::new(5, KeyMode::Major))),
    }));
    fixture.harness.run();
    assert_eq!(fixture.step_sentences(), [summary], "トラックのキー");

    // テンポか開始位置の変化の知らせは、`しない` でも出る
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track,
        samples: FrameOffset(1000)
    }));
    fixture.harness.run();
    assert_eq!(fixture.step_sentences(), [summary, TIMING_OFF]);
}

#[test]
fn n11_the_key_notice_appears_after_any_other_strength() {
    for item in ["弱", "中", "強"] {
        let mut fixture = off_line_scene("co-n11-other");
        fixture.choose_correction(item);
        fixture.press_step(APPLY);
        fixture.set_key(d_major());
        assert_eq!(
            fixture.step_sentences().last().map(String::as_str),
            Some(KEY_CHANGED),
            "{item}"
        );
    }
}

// ---- N9・N11: 保存して開き直した後も同じ ----

#[test]
fn n9_n11_the_mark_and_the_notices_are_the_same_after_saving_and_reopening() {
    let mut fixture = timing_only_done("co-reopen");
    let song = fixture.save_as("song");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert!(!fixture.step_is_done());
    fixture.open_dir(&song);
    assert!(fixture.step_is_done());
    fixture.set_key(d_major());
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
}

// ---- N12: 選んだ音符への補正の後 ----

/// (`しない` か `中`) で補正し、曲のキーを変えてから、音符を `選択を補正` した後の知らせ。
fn sentences_after_selected(label: &str, item: &str) -> Vec<String> {
    let mut fixture = off_line_scene(label);
    fixture.choose_correction(item);
    fixture.press_step(APPLY);
    fixture.set_key(d_major());
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.press_detail("選択を補正");
    assert!(auto_of(&fixture, 1).is_some(), "{item}: 値を書いている");
    fixture.show_guide();
    fixture.step_sentences()
}

#[test]
fn n12_correcting_selected_notes_shows_the_key_notice_only_if_values_were_there() {
    let without = sentences_after_selected("co-n12-off", "しない");
    assert!(
        !without.iter().any(|text| text == KEY_CHANGED),
        "{without:?}"
    );
    let with = sentences_after_selected("co-n12-normal", "中");
    assert!(with.iter().any(|text| text == KEY_CHANGED), "{with:?}");
}

// ---- N13: 両方が `しない` ----

#[test]
fn n13_both_off_blocks_apply_with_a_reason_and_either_one_opens_it() {
    let mut fixture = off_line_scene("co-n13");
    fixture.choose_both_off();
    assert_eq!(
        fixture.apply_shown(),
        [blocked(BOTH_OFF), blocked(BOTH_OFF)]
    );
    let document = Arc::clone(fixture.session().document());
    fixture.press_step(APPLY);
    fixture
        .harness
        .state_mut()
        .run_correction(CorrectionRequest::Apply);
    fixture.harness.run();
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.app().correction_result_text(), None);

    fixture.choose_correction("弱");
    assert_eq!(fixture.apply_shown(), [open(), open()]);
    fixture.choose_correction("しない");
    fixture.choose_timing("弱");
    assert_eq!(fixture.apply_shown(), [open(), open()]);
}

#[test]
fn n13_the_current_reasons_come_before_both_off() {
    // ボーカルなし
    let mut fixture = Fixture::new("co-n13-vocal");
    fixture.choose_both_off();
    assert_eq!(
        fixture.apply_shown(),
        [blocked(NO_VOCAL), blocked(NO_VOCAL)]
    );
    // 未解析
    fixture.load_wav("cover.wav", 48000, 48000);
    fixture.harness.run();
    assert_eq!(
        fixture.apply_shown(),
        [blocked(NOT_ANALYZED), blocked(NOT_ANALYZED)]
    );
    // 音符なし
    fixture.install_analysis(Vec::new(), None);
    fixture.harness.run();
    assert_eq!(
        fixture.apply_shown(),
        [blocked(NO_NOTES), blocked(NO_NOTES)]
    );
}

#[test]
fn n13_analyzing_comes_before_both_off() {
    let (mut fixture, gate) = Fixture::with_gate("co-n13-analyzing", true);
    fixture.choose_both_off();
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_started(&gate);
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.apply_shown(),
        [blocked(ANALYZING), blocked(ANALYZING)]
    );
    gate.release();
    fixture.wait_jobs();
}

// ---- N14: `しない` の上書き ----

/// 手で直した高さを持つ音符 1、手で動かした音符 2、線の上の無音の音符 3 の場面。
fn overwrite_scene(label: &str) -> Fixture {
    let mut first = timed(1, 1100, 1400);
    first.center.manual = Some(vox_core::Cents(6200.0));
    let second = hand(timed(2, 4100, 4400), 4150, 300);
    let mut third = timed(3, 6000, 6300);
    third.muted = true;
    let mut fixture = with_tempo(
        label,
        vec![first, second, third],
        &[(1100, 1400), (4100, 4400), (6000, 6300)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    fixture
}

#[test]
fn n14_overwriting_with_off_removes_hand_values_and_corrects_only_the_timing() {
    let mut fixture = overwrite_scene("co-n14");
    fixture.press_step(APPLY);
    assert_eq!(fixture.value_counts(), (3, 2), "前提");
    fixture.choose_correction("しない");
    let history = fixture.history();
    fixture.open_overwrite();
    fixture.click_button(CONFIRM_OVERWRITE);

    assert_eq!(fixture.value_counts(), (0, 2));
    let first = note_of(&fixture, 1);
    let second = note_of(&fixture, 2);
    assert_eq!(first.center.manual, None);
    assert_eq!(second.timing.manual, None);
    assert!(note_of(&fixture, 3).muted, "無音は残る");
    assert_eq!(quantize_of(&fixture, 2), Some((194_400, 14_400)));
    assert_eq!(fixture.step_sentences(), ["タイミング 2 個を補正しました"]);
    assert!(fixture.step_is_done());
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn n14_overwriting_does_nothing_when_both_are_off() {
    let mut fixture = overwrite_scene("co-n14-both");
    fixture.choose_both_off();
    let document = Arc::clone(fixture.session().document());
    fixture.harness.state_mut().overwrite_all_notes_for_test();
    fixture.harness.run();
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.app().correction_result_text(), None);
}

/// 音源が登録簿にないトラックは、上書きしても音符を変えない。 `しない` では、版と履歴も変わらない (ほかの強さでは、
/// 補正の記録だけが書かれる)。 結果の文は、ほかの強さの上書きと同じく、音符が変わらなくても出す。 `しない` では、動いた
/// 音符がないので K は 0。 画面の操作ではこの状態を作れないので、版を直接置く。
#[test]
fn n14_overwriting_leaves_the_notes_of_a_source_that_is_not_registered() {
    for (item, summary) in [
        ("中", "音の高さ 3 個、タイミング 0 個を補正しました"),
        ("しない", "タイミング 0 個を補正しました"),
    ] {
        let mut fixture = overwrite_scene("co-n14-unregistered");
        let mut track = (*fixture.track_at(0)).clone();
        track.source = SourceHash([9; 32]);
        let replaced = fixture.session().document().with_track_replaced(track);
        fixture
            .session_mut()
            .push_version_for_test(replaced.expect("トラックを置き換えられる"));
        fixture.harness.run();
        fixture.choose_correction(item);
        let document = Arc::clone(fixture.session().document());
        let history = fixture.history();
        fixture.open_overwrite();
        fixture.click_button(CONFIRM_OVERWRITE);

        assert!(
            document.tracks() == fixture.session().document().tracks(),
            "{item}"
        );
        if item == "しない" {
            assert!(Arc::ptr_eq(&document, fixture.session().document()));
            assert_eq!(fixture.history(), history);
        }
        assert_eq!(
            fixture.app().correction_result_text().as_deref(),
            Some(summary),
            "{item}"
        );
        assert!(!fixture.step_is_done(), "{item}");
    }
}

// ---- f220 T3: `しない` の上書きで残るもの ----

/// 手で直した高さ (音符 1) と位置 (音符 2) のほかに、上書きで残るものを持つ場面。 残るのは、音符 1 の音量 (-3 dB)、
/// 無音の音符 3、結合した音符 4 と 5、分割した音符 6、発音位置を 7050 ms へ直した音符 7、トラックの音量 (-6 dB)。
/// 分割、結合、発音位置の修正、トラックの音量は、画面の操作と同じコマンドで作る。 音符ごとの音量を変えるコマンドは
/// まだないので、解析結果に直接持たせる。
fn kept_edits_scene(label: &str) -> Fixture {
    let mut first = timed(1, 1100, 1400);
    first.center.manual = Some(vox_core::Cents(6200.0));
    first.gain_db.manual = Some(-3.0);
    let second = hand(timed(2, 2100, 2400), 2150, 300);
    let mut third = timed(3, 3000, 3300);
    third.muted = true;
    let notes = vec![
        first,
        second,
        third,
        timed(4, 4000, 4300),
        timed(5, 4300, 4600),
        timed(6, 5000, 5600),
        timed(7, 7000, 7300),
    ];
    let voiced = [
        (1100, 1400),
        (2100, 2400),
        (3000, 3300),
        (4000, 4600),
        (5000, 5600),
        (7000, 7300),
    ];
    let mut fixture = with_tempo(label, notes, &voiced);
    fixture.set_resolution(BeatResolution::Eighth);
    let track = fixture.track_id(0);
    for command in [
        Command::MergeNotes {
            track,
            notes: vec![NoteId(4), NoteId(5)],
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        },
        Command::SplitNote {
            track,
            note: NoteId(6),
            at: SourceFrame(254_400),
            timings: None,
            quantizes: None,
            settled: Vec::new(),
        },
        Command::MoveNoteOnset {
            track,
            note: NoteId(7),
            at: SourceFrame(338_400),
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        },
        Command::SetVolume { track, db: -6.0 },
    ] {
        assert!(fixture.session_mut().apply(command.clone()), "{command:?}");
    }
    fixture.harness.run();
    fixture
}

/// 上書きで変わらないもの。 音符の並び順の値。
struct Kept {
    /// (識別子, 元音源の始まり, 終わり)。 発音位置の修正と、分割・結合の並び。
    ranges: Vec<(u64, u64, u64)>,
    /// 分割・結合と発音位置の修正の印。
    edited: Vec<bool>,
    note_gains: Vec<Option<f64>>,
    track_volume: f64,
    muted: Vec<bool>,
}

fn kept_of(fixture: &Fixture) -> Kept {
    let track = fixture.track_at(0);
    let notes: Vec<Note> = track
        .analysis
        .iter()
        .flat_map(|analysis| analysis.phrases.iter())
        .flat_map(|phrase| phrase.notes().iter().cloned())
        .collect();
    Kept {
        ranges: notes
            .iter()
            .map(|note| (note.id.0, note.src.start.0, note.src.end.0))
            .collect(),
        edited: notes.iter().map(|note| note.boundaries_edited).collect(),
        note_gains: notes.iter().map(|note| note.gain_db.manual).collect(),
        track_volume: track.volume_db,
        muted: notes.iter().map(|note| note.muted).collect(),
    }
}

#[test]
fn t3_n14_overwriting_with_off_keeps_onsets_splits_merges_and_volumes() {
    let mut fixture = kept_edits_scene("co-t3");
    fixture.press_step(APPLY);
    fixture.choose_correction("しない");

    // 前提: 残るものは、どれも既定値でない
    let before = kept_of(&fixture);
    assert_eq!(
        before.ranges,
        [
            (1, 52_800, 67_200),
            (2, 100_800, 115_200),
            (3, 144_000, 158_400),
            (4, 192_000, 220_800),
            (6, 240_000, 254_400),
            (100, 254_400, 268_800),
            (7, 338_400, 350_400),
        ],
        "前提: 結合、分割、発音位置の修正"
    );
    assert_eq!(
        before.edited,
        [false, false, false, true, true, true, true],
        "前提"
    );
    assert_eq!(
        before.note_gains,
        [Some(-3.0), None, None, None, None, None, None],
        "前提"
    );
    assert_eq!(before.track_volume, -6.0, "前提");
    assert_eq!(
        before.muted,
        [false, false, true, false, false, false, false],
        "前提"
    );
    assert_eq!(
        note_of(&fixture, 1).center.manual,
        Some(vox_core::Cents(6200.0)),
        "前提"
    );
    assert!(note_of(&fixture, 2).timing.manual.is_some(), "前提");
    assert_eq!(fixture.value_counts().0, 7, "前提: 高さの補正の値がある");

    fixture.open_overwrite();
    fixture.click_button(CONFIRM_OVERWRITE);

    // 上書きは効いている
    assert_eq!(note_of(&fixture, 1).center.manual, None);
    assert_eq!(note_of(&fixture, 2).timing.manual, None);
    assert_eq!(
        fixture.value_counts().0,
        0,
        "`しない` の上書きは高さの補正の値を消す"
    );
    let after = kept_of(&fixture);
    assert_eq!(after.ranges, before.ranges, "発音位置、分割と結合の並び");
    assert_eq!(after.edited, before.edited, "分割・結合と発音位置の印");
    assert_eq!(after.note_gains, before.note_gains, "音符の音量");
    assert_eq!(after.track_volume, before.track_volume, "トラックの音量");
    assert_eq!(after.muted, before.muted, "無音");
}

// ---- N15: 確認の画面の理由 ----

/// 確認の画面の (`すべての音符` のラジオ、`消して補正する`) の (有効か, ホバーの行)。
fn all_and_confirm(fixture: &mut Fixture, all: &str) -> [Shown; 2] {
    [
        fixture.part_shown(Role::RadioButton, all),
        fixture.part_shown(Role::Button, CONFIRM_OVERWRITE),
    ]
}

const ALL_ONE: &str = "すべての音符（手で直した音符 1 個）";
const ALL_NONE: &str = "すべての音符（手で直した音符 0 個）";
const SELECTED_ONE: &str = "選んだ音符（手で直した音符 1 個）";

#[test]
fn n15_both_off_keeps_the_menu_item_and_blocks_only_all_notes() {
    let mut fixture = Fixture::correction_fixture("co-n15", &[plain(&[Kind::HandPitch])]);
    fixture.choose_both_off();
    assert_eq!(fixture.menu_shown("補正", ITEM), open());
    fixture.open_overwrite();
    // 選んだ音符がないので、`すべての音符` が選ばれた状態で開く
    assert_eq!(
        all_and_confirm(&mut fixture, ALL_ONE),
        [blocked(BOTH_OFF), blocked(BOTH_OFF)]
    );
    // 対象がなくなれば、対象の文を優先する
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
    fixture.harness.run_steps(3);
    assert_eq!(
        all_and_confirm(&mut fixture, ALL_NONE),
        [blocked(NO_TARGET), blocked(NO_TARGET)]
    );
}

#[test]
fn n15_the_selected_target_stays_usable_when_both_are_off() {
    let mut fixture = Fixture::correction_fixture("co-n15-selected", &[plain(&[Kind::HandPitch])]);
    fixture.choose_both_off();
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.open_overwrite();
    assert_eq!(
        fixture.part_shown(Role::RadioButton, ALL_ONE),
        blocked(BOTH_OFF)
    );
    assert_eq!(fixture.part_shown(Role::RadioButton, SELECTED_ONE), open());
    assert_eq!(fixture.part_shown(Role::Button, CONFIRM_OVERWRITE), open());
}

#[test]
fn n15_all_notes_is_usable_when_only_one_strength_is_off() {
    for off in ["補正の強さ", "タイミングの強さ"] {
        let mut fixture = Fixture::correction_fixture("co-n15-one", &[plain(&[Kind::HandPitch])]);
        if off == "補正の強さ" {
            fixture.choose_correction("しない");
        } else {
            fixture.choose_timing("しない");
        }
        fixture.open_overwrite();
        assert_eq!(
            all_and_confirm(&mut fixture, ALL_ONE),
            [open(), open()],
            "{off}"
        );
    }
}
