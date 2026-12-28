//! タイミングの補正の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f141-timing-correction-ui.md` の検証項目 Z1〜Z11)。 ガイドの ①-3、「補正」
//! メニュー、「詳細」の「自動補正」の欄、ホバーの文、線とずれた知らせ、補正した位置の描画と再生。
//!
//! 場面は `app_tests/time_map_view.rs` と同じ (48000 Hz、音源 10 秒、100 px/秒、ホップ 240) に、カラオケ音源と
//! 120 BPM (起点 0 秒) を置いたもの。 8 分の線は 12000 フレーム (250 ms)、16 分の線は 6000 フレームおき。
//! 時刻は ms で書き、48 を掛けてフレームにする。

use std::sync::Arc;

use egui::accesskit::{Role, Toggled};
use egui::{Key, Shape};
use vox_core::{
    BeatResolution, Command, FakeOutput, FrameCount, FrameOffset, KeyMode, MusicalKey, Note,
    NoteId, OutputSpan, PitchMarks, Seconds, SnapUnit, SourceFrame, TrackFrame,
};

use super::audio::{read_left, speakers};
use super::auto_correction::{APPLY, APPLY_ITEM, CLEAR, CLEAR_SELECTED, Kind, plain, rows_of};
use super::guide::must_part;
use super::note_selection::at;
use super::time_map_view::{assert_bodies, manual_line_ranges, quantized, scene};
use super::timing_drag::{BODY_Y, hand, lone, note_of, span, timed, timing_of, voiced};
use super::timing_nudge::rows_below_name;
use super::vocal_editor::{RATE, SCROLL_NOTCHES, near, note, note_fill};
use super::*;
use crate::auto_correction::{
    CorrectionRequest, CorrectionStrength, KEY_CHANGED_NOTICE, REANALYZED_NOTICE, TimingStrength,
};

/// ガイドの ① の手順 3 (0 から)。
const STEP: usize = 2;
const TIMING_LABEL: &str = "タイミングの強さ";
const TIMING_ITEMS: [&str; 4] = ["しない", "弱い", "ふつう", "強い"];
const NO_TEMPO: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";
const CANNOT_ESTIMATE: &str = "音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください";
/// ①-3 の結果の文 (音の高さだけと、タイミングも)。
const STEP_PITCH: &str = "音の高さ 1 個を補正しました";
const STEP_BOTH: &str = "音の高さ 1 個、タイミング 1 個を補正しました";
/// ステータス表示に出す文。
const ONE_TIMING: &str = "1 個の音符のタイミングを補正しました";

/// 共通の場面にカラオケ音源を足したもの (テンポはなし)。 歌ってみたボーカルはトラック 0。
pub(super) fn without_tempo(label: &str, notes: Vec<Note>, ranges: &[(usize, usize)]) -> Fixture {
    let mut fixture = scene(label, notes, Some(voiced(ranges)));
    let path = fixture.tmp.write("karaoke.wav", &silent_wav(10, &[]));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs_and_reopen();
    fixture
}

/// `without_tempo` に 120 BPM を置いたもの。
pub(super) fn with_tempo(label: &str, notes: Vec<Note>, ranges: &[(usize, usize)]) -> Fixture {
    let mut fixture = without_tempo(label, notes, ranges);
    fixture.set_tempo_120();
    fixture
}

/// 1100〜1400 ms (52800 フレームから 14400 フレーム)、中心 6040 セントの音符 1 つ。 8 分の線では 48000 (100 ms 前)、
/// 16 分の線では 54000 (25 ms 後ろ) が最も近い。 補正前の中心の半音は 6000。
fn off_line_scene(label: &str) -> Fixture {
    let mut fixture = with_tempo(
        label,
        vec![note(1, 52_800, 14_400, 6040.0, 1.0)],
        &[(1100, 1400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    fixture
}

impl Fixture {
    /// ガイドを出したまま、画面の部品を通さずに自動補正の細かさを置く。
    pub(super) fn set_resolution(&mut self, resolution: BeatResolution) {
        self.harness
            .state_mut()
            .set_correction_resolution_for_test(resolution);
        self.harness.run();
    }

    /// ①-3 のタイミングの強さの項目 `item` を押す。
    pub(super) fn choose_timing(&mut self, item: &str) {
        self.press_step(&format!("{TIMING_LABEL}: {item}"));
    }

    /// タイミングの強さの 4 つの項目の、選んでいる状態 (左から順)。
    fn timing_toggles(&self) -> Vec<Option<Toggled>> {
        let nodes = self.guide_step_nodes(STEP);
        TIMING_ITEMS
            .into_iter()
            .map(|item| {
                let name = format!("{TIMING_LABEL}: {item}");
                assert!(
                    nodes.iter().any(|(_, text, _, _)| *text == name),
                    "「{name}」の部品がある"
                );
                self.harness
                    .query_by_role_and_label(Role::Button, &name)
                    .and_then(|node| node.accesskit_node().toggled())
            })
            .collect()
    }
}

/// 音符 `id` の、タイミングの自動の値 (開始, 長さ)。
#[track_caller]
pub(super) fn quantize_of(fixture: &Fixture, id: u64) -> Option<(i64, u64)> {
    note_of(fixture, id)
        .timing
        .quantize
        .map(|span| (span.start.0, span.len.0))
}

#[track_caller]
pub(super) fn auto_of(fixture: &Fixture, id: u64) -> Option<f64> {
    note_of(fixture, id).center.auto.map(|cents| cents.0)
}

// ---- Z1: ①-3 のタイミングの強さ ----

#[test]
fn z1_timing_strength_sits_directly_below_the_pitch_strength_and_starts_at_normal() {
    let fixture = Fixture::new("z1-layout");
    let rows = rows_of(fixture.guide_step_nodes(STEP));
    let pitch = rows
        .iter()
        .position(|row| row.first() == Some(&(Role::Label, "補正の強さ".to_string())));
    assert!(pitch.is_some(), "補正の強さの行がある: {rows:?}");
    // `補正の強さ` の行の下の `タイミングの強さ` の行から、`補正する` の行の上まで。 右ペインの幅では、どちらの 4 つの
    // 項目も折り返すので、行をつないで読む
    let below: Vec<(Role, String)> = rows
        .iter()
        .skip(pitch.map_or(0, |index| index + 1))
        .take_while(|row| row.first() != Some(&(Role::Button, APPLY.to_string())))
        .flatten()
        .skip_while(|part| **part != (Role::Label, TIMING_LABEL.to_string()))
        .cloned()
        .collect();
    assert_eq!(
        below,
        [
            (Role::Label, TIMING_LABEL.to_string()),
            (Role::Button, "タイミングの強さ: しない".to_string()),
            (Role::Button, "タイミングの強さ: 弱い".to_string()),
            (Role::Button, "タイミングの強さ: ふつう".to_string()),
            (Role::Button, "タイミングの強さ: 強い".to_string()),
        ]
    );
    assert_eq!(
        fixture.timing_toggles(),
        [
            Toggled::False,
            Toggled::False,
            Toggled::True,
            Toggled::False
        ]
        .map(Some)
    );
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Normal);
    // 見た目の文言は項目の名前のまま
    let painted = fixture.painted_texts();
    for item in TIMING_ITEMS {
        assert!(
            painted.iter().any(|text| text == item),
            "{item}: {painted:?}"
        );
    }
    assert!(
        !painted
            .iter()
            .any(|text| text.starts_with("タイミングの強さ:")),
        "{painted:?}"
    );
}

#[test]
fn z1_choosing_a_timing_strength_changes_nothing_else() {
    let mut fixture = Fixture::correction_fixture("z1-choose", &[plain(&[Kind::Plain])]);
    let document = Arc::clone(fixture.session().document());
    let history = fixture.history();
    for (item, expected, toggles) in [
        ("しない", TimingStrength::Off, [true, false, false, false]),
        ("弱い", TimingStrength::Weak, [false, true, false, false]),
        (
            "ふつう",
            TimingStrength::Normal,
            [false, false, true, false],
        ),
        ("強い", TimingStrength::Strong, [false, false, false, true]),
    ] {
        fixture.choose_timing(item);
        assert_eq!(fixture.app().timing_strength(), expected, "{item}");
        assert_eq!(
            fixture.timing_toggles(),
            toggles.map(|on| Some(Toggled::from(on))),
            "{item}"
        );
        assert!(
            Arc::ptr_eq(&document, fixture.session().document()),
            "{item}: 版が変わらない"
        );
        assert_eq!(fixture.history(), history);
        assert_eq!(
            fixture.app().correction_strength(),
            CorrectionStrength::Normal
        );
        assert_eq!(fixture.app().correction_percent(), 50);
    }
    // 逆に、補正の強さを変えても、タイミングの強さは変わらない
    fixture.press_step("補正の強さ: 弱い");
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Weak
    );
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Strong);
}

#[test]
fn z1_timing_strength_survives_new_and_open_but_not_restart() {
    let mut fixture = Fixture::correction_fixture("z1-keep", &[plain(&[Kind::Plain])]);
    // 保存の確認で探す語 (`weak`・`弱い`) に合う値にする
    fixture.choose_timing("弱い");
    let song = fixture.save_as("song");
    fixture.assert_correction_values_not_persisted(&song);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Weak);
    fixture.open_dir(&song);
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Weak);

    let restarted = fixture.restart_with_same_settings("z1-keep-restart");
    assert_eq!(restarted.app().timing_strength(), TimingStrength::Normal);
}

// ---- Z2: 全体の補正と取り消し ----

#[test]
fn z2_each_timing_strength_moves_the_note_and_one_undo_returns_both_values() {
    for (item, timing) in [
        ("しない", None),
        ("弱い", Some((51_360, 14_400))),
        ("ふつう", Some((50_400, 14_400))),
        ("強い", Some((48_960, 14_400))),
    ] {
        let mut fixture = off_line_scene("z2-strength");
        fixture.choose_timing(item);
        let before = Arc::clone(fixture.session().document());
        let history = fixture.history();
        fixture.press_step(APPLY);
        assert_eq!(quantize_of(&fixture, 1), timing, "{item}");
        // 音の高さは、`補正の強さ` (ふつう = 80%) のまま
        assert_eq!(auto_of(&fixture, 1), Some(6008.0), "{item}");
        assert_eq!(fixture.history(), history + 1, "{item}");
        fixture.ctrl_z();
        assert!(**fixture.session().document() == *before, "{item}");
    }
}

#[test]
fn z2_the_same_item_names_keep_their_own_ratios() {
    // 補正の強さ: 弱い 50% (6040 → 6020)、強い 100% (→ 6000)。 タイミングの強さ: 弱い 30%、強い 80%
    for (item, center, timing) in [
        ("弱い", 6020.0, (51_360, 14_400)),
        ("強い", 6000.0, (48_960, 14_400)),
    ] {
        let mut fixture = off_line_scene("z2-same-name");
        fixture.press_step(&format!("補正の強さ: {item}"));
        fixture.choose_timing(item);
        fixture.press_step(APPLY);
        assert_eq!(auto_of(&fixture, 1), Some(center), "{item}");
        assert_eq!(quantize_of(&fixture, 1), Some(timing), "{item}");
    }
}

#[test]
fn z2_applying_again_without_timing_removes_only_the_timing_and_clear_removes_both() {
    let mut fixture = off_line_scene("z2-again");
    fixture.press_step(APPLY);
    assert_eq!(quantize_of(&fixture, 1), Some((50_400, 14_400)));

    fixture.choose_timing("しない");
    let history = fixture.history();
    fixture.press_step(APPLY);
    assert_eq!(quantize_of(&fixture, 1), None);
    assert_eq!(auto_of(&fixture, 1), Some(6008.0));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.step_sentences(), [STEP_PITCH]);

    fixture.choose_timing("ふつう");
    fixture.press_step(APPLY);
    let applied = Arc::clone(fixture.session().document());
    let history = fixture.history();
    fixture.press_step(CLEAR);
    assert_eq!(quantize_of(&fixture, 1), None);
    assert_eq!(auto_of(&fixture, 1), None);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.step_sentences(), ["1 個の補正を取り消しました"]);
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *applied, "両方が戻る");
}

#[test]
fn z2_the_resolution_chooses_the_line_to_aim_at() {
    let mut fixture = off_line_scene("z2-resolution");
    fixture.press_step(APPLY);
    assert_eq!(quantize_of(&fixture, 1), Some((50_400, 14_400)), "8分");
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.press_step(APPLY);
    assert_eq!(quantize_of(&fixture, 1), Some((53_400, 14_400)), "16分");
}

#[test]
fn z2_the_menu_applies_the_timing_strength_of_step_3() {
    let mut fixture = off_line_scene("z2-menu");
    fixture.choose_timing("強い");
    fixture.choose_correction_item(APPLY_ITEM);
    assert_eq!(quantize_of(&fixture, 1), Some((48_960, 14_400)));
    assert_eq!(fixture.step_sentences(), [STEP_BOTH]);
}

// ---- Z5: 結果の行 ----

#[test]
fn z5_the_count_in_the_result_matches_the_notes_that_moved_on_screen() {
    // 1・3 は線から 100 ms 後ろ、2 は線の上、4 は手で動かした音符
    let mut fixture = with_tempo(
        "z5-count",
        vec![
            timed(1, 1100, 1400),
            timed(2, 2000, 2300),
            timed(3, 3100, 3400),
            hand(timed(4, 4100, 4400), 4150, 300),
        ],
        &[(1100, 1400), (2000, 2300), (3100, 3400), (4100, 4400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    assert_bodies(
        &fixture,
        note_fill(),
        &[
            (110.0, 140.0, 33.5),
            (200.0, 230.0, 33.5),
            (310.0, 340.0, 33.5),
            (415.0, 445.0, 33.5),
        ],
    );
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        ["音の高さ 4 個、タイミング 2 個を補正しました"]
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で動かした 1 個の位置は、そのままです")
    );
    // 画面で動いたのは 2 個
    assert_bodies(
        &fixture,
        note_fill(),
        &[
            (105.0, 135.0, 33.5),
            (200.0, 230.0, 33.5),
            (305.0, 335.0, 33.5),
            (415.0, 445.0, 33.5),
        ],
    );
}

#[test]
fn z5_long_sentences_wrap_in_the_narrowest_pane() {
    let mut fixture = without_tempo("z5-narrow", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.press_step(APPLY);
    fixture.narrow_side_pane();
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let painted: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text),
            _ => None,
        })
        .collect();
    for sentence in [STEP_PITCH, NO_TEMPO] {
        let found: Vec<_> = painted
            .iter()
            .filter(|text| text.galley.text() == sentence)
            .collect();
        assert_eq!(found.len(), 1, "「{sentence}」を描いた文字が 1 つ");
        let galley = &found[0].galley;
        assert!(!galley.elided, "「{sentence}」は省略しない");
        assert!(
            found[0].visual_bounding_rect().right() <= side.right() + 1e-3,
            "「{sentence}」は右ペインの内側"
        );
        if sentence == NO_TEMPO {
            assert!(galley.rows.len() >= 2, "最小の幅では折り返す");
        }
    }
}

// ---- Z6: タイミングを補正できないときの文 ----

#[test]
fn z6_without_a_tempo_the_sentence_asks_for_it_and_applying_again_corrects() {
    let mut fixture = without_tempo("z6-tempo", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.set_resolution(BeatResolution::Eighth);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), [STEP_PITCH, NO_TEMPO]);
    assert_eq!(quantize_of(&fixture, 1), None);

    fixture.set_tempo_120();
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), [STEP_BOTH]);
    assert_eq!(quantize_of(&fixture, 1), Some((50_400, 14_400)));
}

#[test]
fn z6_auto_with_few_notes_asks_for_a_resolution_and_applying_again_corrects() {
    let mut fixture = with_tempo("z6-few", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), [STEP_PITCH, CANNOT_ESTIMATE]);
    assert_eq!(quantize_of(&fixture, 1), None);

    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), [STEP_BOTH]);
    assert_eq!(quantize_of(&fixture, 1), Some((53_400, 14_400)));
}

/// トラック 0 は 8 分の線の上に並ぶ 20 個の音符 (11 個目だけ 30 ms 後ろ) で、`自動` で推定できる。 トラック 1 は
/// `second` の音符で、推定できない。
pub(super) fn two_vocal_scene(label: &str, second: Vec<Note>) -> Fixture {
    let mut fixture = Fixture::new(label);
    for name in ["cover0.wav", "cover1.wav"] {
        fixture.load_wav(name, RATE, RATE as usize * 10);
    }
    fixture.calibrate_default(Some(1000.0));
    let ranges: Vec<(usize, usize)> = (0..20)
        .map(|index| {
            let start = 500 + 250 * index + if index == 10 { 30 } else { 0 };
            (start, start + 200)
        })
        .collect();
    let first = ranges
        .iter()
        .zip(1..)
        .map(|(&(start, end), id)| timed(id, start as i64, end as i64))
        .collect();
    fixture.install_analysis_on(0, first, Some(voiced(&ranges)));
    fixture.install_analysis_on(1, second, Some(voiced(&[(1100, 1400)])));
    fixture.set_tempo_120();
    fixture
}

#[test]
fn z6_only_the_track_that_cannot_be_estimated_is_named() {
    let mut fixture = two_vocal_scene("z6-partial", vec![timed(1, 1100, 1400)]);
    fixture.press_step(APPLY);
    let named = format!("「cover1」は、{CANNOT_ESTIMATE}");
    assert_eq!(
        fixture.step_sentences(),
        [
            "音の高さ 21 個、タイミング 1 個を補正しました",
            named.as_str(),
        ]
    );
}

#[test]
fn z6_a_track_without_notes_is_not_named() {
    let mut fixture = two_vocal_scene("z6-empty-track", Vec::new());
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        ["音の高さ 20 個、タイミング 1 個を補正しました"]
    );
}

// ---- Z8: タイミングの値だけを持つ版 (全体) ----

/// 音符 1 つがタイミングの自動の値だけを持つ版 (補正の記録はない)。
fn timing_only_scene(label: &str) -> Fixture {
    let fixture = with_tempo(
        label,
        vec![quantized(timed(1, 1100, 1400), 50_400, 14_400)],
        &[(1100, 1400)],
    );
    assert!(fixture.session().document().auto_pitch().is_none(), "前提");
    fixture
}

#[test]
fn z8_the_two_clear_controls_work_with_only_a_timing_value() {
    // `None` は ①-3 のボタン、`Some` は「補正」メニューの項目
    for item in [None, Some(CLEAR)] {
        let mut fixture = timing_only_scene("z8-timing-only");
        let before = Arc::clone(fixture.session().document());
        match item {
            None => {
                assert!(fixture.step_button_enabled(CLEAR), "①-3");
                fixture.press_step(CLEAR);
            }
            Some(item) => {
                assert!(fixture.correction_item_enabled(item), "{item}");
                fixture.choose_correction_item(item);
            }
        }
        assert_eq!(quantize_of(&fixture, 1), None, "{item:?}");
        assert_eq!(
            fixture.step_sentences(),
            ["1 個の補正を取り消しました"],
            "{item:?}"
        );
        fixture.ctrl_z();
        assert!(**fixture.session().document() == *before, "{item:?}");
    }
}

#[test]
fn z8_the_two_clear_controls_are_disabled_without_any_value_or_record() {
    let mut fixture = with_tempo("z8-nothing", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    assert!(!fixture.step_button_enabled(CLEAR));
    assert!(!fixture.correction_item_enabled(CLEAR));
}

#[test]
fn z8_nothing_runs_during_a_transaction_or_while_closing() {
    let mut fixture = timing_only_scene("z8-blocked");
    fixture.set_resolution(BeatResolution::Sixteenth);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    assert!(fixture.session_mut().begin_transaction());
    for request in [CorrectionRequest::Apply, CorrectionRequest::Clear] {
        fixture.harness.state_mut().run_correction(request);
        assert!(**fixture.session().document() == *before, "{request:?}");
        assert_eq!(fixture.app().correction_result_text(), None);
    }
    fixture.session_mut().discard_transaction();

    for request in [CorrectionRequest::Apply, CorrectionRequest::Clear] {
        let ctx = fixture.harness.ctx.clone();
        fixture
            .harness
            .state_mut()
            .run_menu_correction_for_test(&ctx, request, true);
        assert!(**fixture.session().document() == *before, "{request:?}");
        assert_eq!(fixture.app().correction_result_text(), None);
    }
    assert_eq!(fixture.history(), history);
}

// ---- 「詳細」の自動補正の欄 ----

const RESOLUTION: &str = "細かさ";
const RESOLUTION_ITEMS: [&str; 6] = ["自動", "4分", "8分", "8分3連", "16分", "16分3連"];
const RESOLUTION_TOOLTIP: &str = "歌を合わせる拍の細かさです。自動では、曲全体の歌い方から決めます。3 連の曲では、8分3連か16分3連を選んでください";
const APPLY_SELECTED: &str = "選択を補正";
const RESET_TO_ANALYSIS: &str = "音符を解析値に戻す";
const ONE_TIMING_AND_HAND: &str =
    "1 個の音符のタイミングを補正しました。手で動かした 1 個はそのままです";

impl Fixture {
    /// 「詳細」の細かさの一覧を開き、項目 `name` をポインターで押して選ぶ。
    #[track_caller]
    fn choose_resolution(&mut self, name: &str) {
        let choices = self.combo_choices(RESOLUTION);
        assert!(
            choices.iter().any(|text| text == name),
            "一覧に「{name}」がある: {choices:?}"
        );
        let item = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name))
            .map(|node| node.rect().center());
        if let Some(item) = item {
            self.click_at(item);
        }
        self.harness.run_steps(3);
    }

    /// 「詳細」のタイミングの強さのスライダー。
    #[track_caller]
    fn timing_slider(&self) -> egui_kittest::Node<'_> {
        let node = self.side_node(Role::Slider, TIMING_LABEL);
        assert!(node.is_some(), "タイミングの強さのスライダーがある");
        node.unwrap_or_else(|| self.harness.root())
    }

    fn timing_slider_value(&self) -> Option<f64> {
        self.side_node(Role::Slider, TIMING_LABEL)
            .and_then(|node| node.accesskit_node().numeric_value())
    }

    /// タイミングの強さのスライダーを、読み上げの経路で `percent` にする。
    #[track_caller]
    fn set_timing_percent(&mut self, percent: f64) {
        self.timing_slider().set_value_accesskit(percent);
        self.harness.run();
    }

    /// タイミングの強さのスライダーにフォーカスして、キー `key` を `times` 回押す。
    #[track_caller]
    fn press_key_on_timing_slider(&mut self, key: Key, times: usize) {
        self.timing_slider().focus();
        self.harness.run();
        for _ in 0..times {
            self.harness.key_press(key);
            self.harness.run();
        }
    }
}

/// まとまり {1, 2} (2 は 50 ms の短い音符) と、離れた音符 3 の場面。 どの先頭も 16 分の線の 25 ms 手前にある。
/// 音符 1 は 1100〜1400 ms (52800 フレーム)、2 は 1400〜1450 ms、3 は 3100〜3400 ms (148800 フレーム)。
fn cluster_scene(label: &str) -> Fixture {
    let notes = vec![
        note(1, 52_800, 14_400, 6040.0, 1.0),
        note(2, 67_200, 2_400, 6040.0, 1.0),
        note(3, 148_800, 14_400, 6040.0, 1.0),
    ];
    with_tempo(label, notes, &[(1100, 1450), (3100, 3400)])
}

/// `off_line_scene` の音符 1 を選び、「詳細」を出して、細かさを 16 分にし、補正率を 80% にしたもの。 「詳細」の値
/// (80%・起動時の 50%) は、①-3 の起動時の値 (ふつう) と同じ割合になる。
fn selected_one(label: &str) -> Fixture {
    let mut fixture = off_line_scene(label);
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.set_percent(80.0);
    fixture
}

// ---- Z3: 細かさ ----

#[test]
fn z3_the_resolution_has_six_items_starts_at_auto_and_has_a_tooltip() {
    let mut fixture = off_line_scene("z3-items");
    fixture.set_resolution(BeatResolution::Auto);
    fixture.show_detail();
    assert_eq!(fixture.combo_text(RESOLUTION).as_deref(), Some("自動"));
    assert_eq!(fixture.combo_choices(RESOLUTION), RESOLUTION_ITEMS);
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run_steps(3);

    let tooltips = |fixture: &Fixture| {
        let painted = fixture.painted_texts();
        painted
            .iter()
            .filter(|text| *text == RESOLUTION_TOOLTIP)
            .count()
    };
    assert_eq!(tooltips(&fixture), 0);
    let combo = fixture.combo_node(RESOLUTION);
    assert!(combo.is_some(), "細かさの選択がある");
    if let Some(combo) = combo {
        combo.hover();
    }
    fixture.harness.run_steps(10);
    assert_eq!(tooltips(&fixture), 1);
}

#[test]
fn z3_each_item_chooses_its_resolution_without_any_selection_or_history() {
    let mut fixture = off_line_scene("z3-each");
    fixture.show_detail();
    assert!(fixture.selected_note_ids().is_empty(), "前提");
    let document = Arc::clone(fixture.session().document());
    let history = fixture.history();
    for (name, expected) in [
        ("4分", BeatResolution::Quarter),
        ("8分", BeatResolution::Eighth),
        ("8分3連", BeatResolution::EighthTriplet),
        ("16分", BeatResolution::Sixteenth),
        ("16分3連", BeatResolution::SixteenthTriplet),
        ("自動", BeatResolution::Auto),
    ] {
        fixture.choose_resolution(name);
        assert_eq!(fixture.app().correction_resolution(), expected, "{name}");
        assert_eq!(fixture.combo_text(RESOLUTION).as_deref(), Some(name));
    }
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
}

#[test]
fn z3_the_resolution_chosen_in_detail_aims_step_3_at_that_line() {
    for (name, expected) in [("8分", (50_400, 14_400)), ("16分", (53_400, 14_400))] {
        let mut fixture = off_line_scene("z3-step3");
        fixture.set_resolution(BeatResolution::Auto);
        fixture.show_detail();
        fixture.choose_resolution(name);
        fixture.show_guide();
        fixture.press_step(APPLY);
        assert_eq!(quantize_of(&fixture, 1), Some(expected), "{name}");
    }
}

#[test]
fn z3_the_resolution_and_the_snap_unit_do_not_change_each_other() {
    let mut fixture = lone("z3-snap");
    fixture.set_tempo_120();
    fixture.set_snap_unit(SnapUnit::Eighth);
    fixture.show_detail();
    fixture.choose_resolution("4分");
    assert_eq!(fixture.app().vocal_editor().snap_unit, SnapUnit::Eighth);
    // 本体を 24 px 右へ (吸い付かなければ開始は 1240 ms)。 吸い付く線は 8 分のままなので、1250 ms の線に合う
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let near_eighth = at(&fixture, 139.0, BODY_Y);
    fixture.move_to(near_eighth);
    // 細かさの 4 分には従わない。 4 分の線は 1000 ms と 1500 ms
    assert_eq!(timing_of(&fixture, 1), span(1250, 300));
    fixture.release_with(near_eighth, NONE);
    fixture.harness.run();

    fixture.set_snap_unit(SnapUnit::Sixteenth);
    assert_eq!(
        fixture.app().correction_resolution(),
        BeatResolution::Quarter
    );
    assert_eq!(fixture.combo_text(RESOLUTION).as_deref(), Some("4分"));
}

#[test]
fn z3_the_resolution_survives_new_and_open_but_not_restart() {
    let mut fixture = Fixture::correction_fixture("z3-keep", &[plain(&[Kind::Plain])]);
    fixture.show_detail();
    fixture.choose_resolution("16分3連");
    let song = fixture.save_as("song");
    fixture.assert_words_not_persisted(&song, &["sixteenth", "16分3連", "resolution"]);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(
        fixture.app().correction_resolution(),
        BeatResolution::SixteenthTriplet
    );
    assert_eq!(fixture.combo_text(RESOLUTION).as_deref(), Some("16分3連"));
    fixture.open_dir(&song);
    assert_eq!(
        fixture.app().correction_resolution(),
        BeatResolution::SixteenthTriplet
    );

    let restarted = fixture.restart_with_same_settings("z3-keep-restart");
    assert_eq!(
        restarted.app().correction_resolution(),
        BeatResolution::Auto
    );
}

// ---- Z4: タイミングの強さと、選んだ音符の補正 ----

#[test]
fn z4_the_timing_slider_runs_from_0_to_100_in_1_percent_steps_and_starts_at_50() {
    let mut fixture = off_line_scene("z4-slider");
    fixture.show_detail();
    let history = fixture.history();
    assert_eq!(fixture.timing_slider_value(), Some(50.0));
    assert!(fixture.side_part(Role::Label, "50%").is_some());

    fixture.press_key_on_timing_slider(Key::ArrowRight, 1);
    assert_eq!(fixture.app().timing_percent(), 51);
    assert!(fixture.side_part(Role::Label, "51%").is_some());
    fixture.press_key_on_timing_slider(Key::ArrowLeft, 2);
    assert_eq!(fixture.app().timing_percent(), 49);

    fixture.set_timing_percent(0.0);
    fixture.press_key_on_timing_slider(Key::ArrowLeft, 1);
    assert_eq!(fixture.app().timing_percent(), 0);
    assert!(fixture.side_part(Role::Label, "0%").is_some());
    fixture.set_timing_percent(100.0);
    fixture.press_key_on_timing_slider(Key::ArrowRight, 1);
    assert_eq!(fixture.app().timing_percent(), 100);
    assert!(fixture.side_part(Role::Label, "100%").is_some());

    assert_eq!(fixture.history(), history, "履歴は増えない");
    assert_eq!(fixture.app().correction_percent(), 50);
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Normal);
}

#[test]
fn z4_the_timing_percent_survives_new_and_open_but_not_restart() {
    let mut fixture = Fixture::correction_fixture("z4-keep", &[plain(&[Kind::Plain])]);
    fixture.show_detail();
    fixture.set_timing_percent(30.0);
    let song = fixture.save_as("song");
    fixture.assert_correction_values_not_persisted(&song);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.app().timing_percent(), 30);
    fixture.open_dir(&song);
    assert_eq!(fixture.timing_slider_value(), Some(30.0));

    let restarted = fixture.restart_with_same_settings("z4-keep-restart");
    assert_eq!(restarted.app().timing_percent(), 50);
}

#[test]
fn s1_a_click_near_the_middle_of_the_timing_strength_gives_50() {
    let mut fixture = off_line_scene("s1-timing");
    fixture.show_detail();
    fixture.assert_a_click_near_the_middle_snaps_to_50(TIMING_LABEL, |fixture| {
        fixture.app().timing_percent()
    });
}

#[test]
fn z4_applying_to_the_head_corrects_its_pitch_and_the_timing_of_its_cluster() {
    let mut fixture = cluster_scene("z4-head");
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.press_step(APPLY);
    let step_rows = fixture.app().correction_result_text();
    assert_eq!(
        [1, 2, 3].map(|id| quantize_of(&fixture, id)),
        [
            Some((53_400, 14_400)),
            Some((67_800, 2_400)),
            Some((149_400, 14_400))
        ],
        "前提: ①-3 は ふつう (50%)"
    );

    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.set_percent(30.0);
    fixture.set_timing_percent(100.0);
    let history = fixture.history();
    fixture.press_detail(APPLY_SELECTED);
    // 100% は線ちょうど。 短い音符 2 も同じ量だけ動く。 音符 3 は ①-3 のまま
    assert_eq!(
        [1, 2, 3].map(|id| quantize_of(&fixture, id)),
        [
            Some((54_000, 14_400)),
            Some((68_400, 2_400)),
            Some((149_400, 14_400))
        ]
    );
    assert_eq!(
        [1, 2, 3].map(|id| auto_of(&fixture, id)),
        [Some(6028.0), Some(6008.0), Some(6008.0)]
    );
    assert_eq!(fixture.history(), history + 1);

    // 0% はタイミングの値を消し、音高は補正する
    fixture.set_timing_percent(0.0);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(
        [1, 2, 3].map(|id| quantize_of(&fixture, id)),
        [None, None, Some((149_400, 14_400))]
    );
    assert_eq!(auto_of(&fixture, 1), Some(6028.0));

    assert_eq!(fixture.app().timing_strength(), TimingStrength::Normal);
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Normal
    );
    assert_eq!(fixture.app().correction_result_text(), step_rows);
}

#[test]
fn z4_applying_to_a_short_tail_note_alone_keeps_the_timing() {
    let mut fixture = cluster_scene("z4-tail");
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.show_detail();
    fixture.select_notes_of(0, &[2]);
    // 音の高さは 80% にする (6040 → 6008)
    fixture.set_percent(80.0);
    fixture.set_timing_percent(100.0);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!([1, 2, 3].map(|id| quantize_of(&fixture, id)), [None; 3]);
    assert_eq!(
        [1, 2, 3].map(|id| auto_of(&fixture, id)),
        [None, Some(6008.0), None]
    );
}

// ---- Z7: 選んだ音符の補正の結果の行 (ステータス表示) ----

#[test]
fn z7_the_result_is_shown_in_the_status_and_replaced_by_the_next_one() {
    let mut fixture = off_line_scene("z7-replace");
    fixture.set_resolution(BeatResolution::Auto);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    assert_eq!(rows_below_name(&fixture), [""; 0], "前提");
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(rows_below_name(&fixture), [CANNOT_ESTIMATE]);
    assert_eq!(fixture.app().correction_result_text(), None);

    // 細かさを変えただけでは消えず、次の補正の結果で置き換わる
    fixture.choose_resolution("16分");
    assert_eq!(rows_below_name(&fixture), [CANNOT_ESTIMATE]);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(rows_below_name(&fixture), [ONE_TIMING]);
}

#[test]
fn z7_without_a_tempo_the_status_asks_for_it_and_0_percent_shows_nothing() {
    let mut fixture = without_tempo("z7-tempo", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(rows_below_name(&fixture), [NO_TEMPO]);

    // 版が変わらない 0% の補正でも、前の文は消え、何も出ない
    fixture.set_timing_percent(0.0);
    assert_eq!(rows_below_name(&fixture), [NO_TEMPO]);
    let document = Arc::clone(fixture.session().document());
    fixture.press_detail(APPLY_SELECTED);
    assert!(
        Arc::ptr_eq(&document, fixture.session().document()),
        "前提: 版は変わらない"
    );
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn z7_the_counts_name_the_moved_and_the_hand_placed_notes() {
    let mut fixture = with_tempo(
        "z7-count",
        vec![timed(1, 1100, 1400), hand(timed(2, 4100, 4400), 4150, 300)],
        &[(1100, 1400), (4100, 4400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2]);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(rows_below_name(&fixture), [ONE_TIMING_AND_HAND]);
}

/// ステータス表示の文を消す操作。
#[derive(Debug, Clone, Copy)]
enum Dismissal {
    ClearSelected,
    StepApplySameVersion,
    MenuApplySameVersion,
    StepClear,
    OtherEdit,
    Selection,
}

#[test]
fn z7_the_result_disappears_at_the_decided_operations() {
    use Dismissal::{
        ClearSelected, MenuApplySameVersion, OtherEdit, Selection, StepApplySameVersion, StepClear,
    };
    for dismissal in [
        ClearSelected,
        StepApplySameVersion,
        MenuApplySameVersion,
        StepClear,
        OtherEdit,
        Selection,
    ] {
        let mut fixture = selected_one("z7-dismiss");
        fixture.press_detail(APPLY_SELECTED);
        assert_eq!(rows_below_name(&fixture), [ONE_TIMING], "{dismissal:?}");
        let history = fixture.history();
        match dismissal {
            ClearSelected => fixture.press_detail(CLEAR_SELECTED),
            StepApplySameVersion => {
                fixture.show_guide();
                assert_eq!(rows_below_name(&fixture), [ONE_TIMING], "切り替えでは残る");
                fixture.press_step(APPLY);
                assert_eq!(fixture.history(), history, "前提: 版は変わらない");
            }
            MenuApplySameVersion => {
                fixture.choose_correction_item(APPLY_ITEM);
                assert_eq!(fixture.history(), history, "前提: 版は変わらない");
            }
            StepClear => {
                fixture.show_guide();
                fixture.press_step(CLEAR);
            }
            OtherEdit => {
                let track = fixture.track_id(0);
                assert!(
                    fixture
                        .session_mut()
                        .apply(Command::SetVolume { track, db: -6.0 })
                );
                fixture.harness.run();
            }
            Selection => fixture.select_notes_of(0, &[]),
        }
        fixture.harness.run_steps(3);
        assert_eq!(rows_below_name(&fixture), [""; 0], "{dismissal:?}");
    }
}

#[test]
fn z7_the_result_disappears_when_the_target_track_changes() {
    let mut fixture = two_vocal_scene("z7-target", vec![timed(1, 1100, 1400)]);
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.show_detail();
    fixture.click_row(0);
    fixture.select_notes_of(0, &[1]);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(rows_below_name(&fixture).len(), 1, "前提");
    fixture.click_row(1);
    fixture.harness.run_steps(3);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

// ---- Z8: タイミングの値だけを持つ版 (選んだ音符) ----

#[test]
fn z8_the_selected_clear_and_the_reset_work_with_only_a_timing_value() {
    let mut fixture = timing_only_scene("z8-selected");
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    let before = Arc::clone(fixture.session().document());
    assert!(fixture.detail_button_enabled(CLEAR_SELECTED));
    fixture.press_detail(CLEAR_SELECTED);
    assert_eq!(quantize_of(&fixture, 1), None);
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *before, "1 回で戻る");

    fixture.select_notes_of(0, &[1]);
    assert!(!fixture.edit_item_disabled(RESET_TO_ANALYSIS));
    fixture.edit_menu(RESET_TO_ANALYSIS);
    assert_eq!(quantize_of(&fixture, 1), None);
}

#[test]
fn z8_selecting_only_the_head_clears_the_value_of_the_short_tail_note() {
    // まとまりの後ろの短い音符だけが自動の値を持つ
    let mut fixture = with_tempo(
        "z8-tail-value",
        vec![
            timed(1, 1100, 1400),
            quantized(timed(2, 1400, 1450), 67_800, 2_400),
        ],
        &[(1100, 1450)],
    );
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    assert!(fixture.detail_button_enabled(CLEAR_SELECTED));
    fixture.press_detail(CLEAR_SELECTED);
    assert_eq!(quantize_of(&fixture, 2), None);
}

#[test]
fn z8_the_selected_clear_is_disabled_when_only_the_head_outside_the_selection_has_a_value() {
    let mut fixture = with_tempo(
        "z8-head-value",
        vec![
            quantized(timed(1, 1100, 1400), 53_400, 14_400),
            timed(2, 1400, 1450),
        ],
        &[(1100, 1450)],
    );
    fixture.show_detail();
    fixture.select_notes_of(0, &[2]);
    assert!(!fixture.detail_button_enabled(CLEAR_SELECTED));
}

#[test]
fn z8_the_selected_operations_do_nothing_during_a_transaction() {
    let mut fixture = timing_only_scene("z8-selected-transaction");
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    assert!(fixture.session_mut().begin_transaction());
    let app = fixture.harness.state_mut();
    assert!(!app.apply_correction_to_selected_notes());
    assert!(!app.clear_correction_of_selected_notes());
    // 確定する。 最中に保留されたコマンドがあれば、ここで適用される
    fixture.session_mut().commit_transaction();
    fixture.harness.run_steps(3);
    assert!(**fixture.session().document() == *before);
    assert_eq!(fixture.history(), history);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

// ---- 矢印キー ----

#[test]
fn the_arrows_move_the_selected_note_while_the_timing_slider_has_focus() {
    let mut fixture = lone("z4-arrows");
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.press_key_on_timing_slider(Key::ArrowRight, 1);
    assert_eq!(timing_of(&fixture, 1), span(1010, 300));
    assert_eq!(fixture.timing_slider_value(), Some(50.0));
    fixture.press_key_on_timing_slider(Key::ArrowLeft, 1);
    assert_eq!(timing_of(&fixture, 1), span(1000, 300));
    assert_eq!(fixture.timing_slider_value(), Some(50.0));
}

// ---- 欄の並びと幅 ----

#[test]
fn the_section_lists_the_rate_the_resolution_the_timing_and_the_buttons_from_the_top() {
    let mut fixture = off_line_scene("z4-layout");
    fixture.show_detail();
    // `50%` をタイミングの強さの行の値だけにする
    fixture.set_percent(80.0);
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let heading = must_part(fixture.side_part(Role::Label, "自動補正")).0;
    let rate = must_part(fixture.side_part(Role::Slider, "補正率")).0;
    let resolution_name = must_part(fixture.side_part(Role::Label, RESOLUTION)).0;
    let resolution = fixture.combo_node(RESOLUTION).map(|node| node.rect());
    let resolution = must(resolution, "細かさ");
    let timing_name = must_part(fixture.side_part(Role::Label, TIMING_LABEL)).0;
    let timing = must_part(fixture.side_part(Role::Slider, TIMING_LABEL)).0;
    let value = must_part(fixture.side_part(Role::Label, "50%")).0;
    let apply = must_part(fixture.side_part(Role::Button, APPLY_SELECTED)).0;
    let clear = must_part(fixture.side_part(Role::Button, CLEAR_SELECTED)).0;
    assert!(heading.bottom() <= rate.top());
    assert!(rate.bottom() <= resolution.top(), "{rate:?} {resolution:?}");
    assert!((resolution_name.center().y - resolution.center().y).abs() <= 6.0);
    assert!(resolution_name.right() <= resolution.left());
    assert!(resolution.bottom() <= timing.top(), "{resolution:?}");
    assert!((timing_name.center().y - timing.center().y).abs() <= 6.0);
    assert!((value.center().y - timing.center().y).abs() <= 6.0);
    assert!(timing_name.right() <= timing.left() && timing.right() <= value.left());
    assert!(timing_name.bottom() <= apply.top() && timing.bottom() <= apply.top());
    // 2 つのボタンは、既定の幅では左から 1 行に並ぶ
    assert!(
        (apply.top() - clear.top()).abs() <= 0.5 && apply.right() <= clear.left(),
        "{apply:?} {clear:?}"
    );
    // 欄の余白 8 px を残して、右ペインの下端に収まる
    assert!(clear.bottom() <= side.bottom() - 8.0, "{clear:?} {side:?}");
}

/// 「詳細」は、右ペインを最小の幅にすると横にはみ出してよい (#417)。 既定の幅では値まで欄に入り、最小の幅ではボタンの
/// 一部が見えて押せる。
#[test]
fn the_section_fits_the_default_pane_and_stays_pressable_in_the_narrowest_one() {
    let mut fixture = off_line_scene("z4-narrow");
    fixture.show_detail();
    fixture.set_percent(100.0);
    fixture.set_timing_percent(100.0);
    fixture.choose_resolution("16分3連");
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let resolution = fixture.combo_node(RESOLUTION).map(|node| node.rect());
    let mut parts = vec![(RESOLUTION, must(resolution, "細かさ"))];
    for (role, label) in [
        (Role::Slider, "補正率"),
        (Role::Slider, TIMING_LABEL),
        (Role::Label, TIMING_LABEL),
        (Role::Button, APPLY_SELECTED),
        (Role::Button, CLEAR_SELECTED),
    ] {
        parts.push((label, must_part(fixture.side_part(role, label)).0));
    }
    // 「音符」の欄にも `100%` があるので、「自動補正」の欄の中の文字に絞る
    let top = must_part(fixture.side_part(Role::Label, "自動補正"))
        .0
        .top();
    let values: Vec<egui::Rect> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == "100%" => Some(text.visual_bounding_rect()),
            _ => None,
        })
        .filter(|rect| rect.center().y > top)
        .collect();
    assert_eq!(values.len(), 2, "2 つの値");
    parts.extend(values.into_iter().map(|rect| ("100%", rect)));
    for (label, rect) in parts {
        // 欄の内側の余白 8 px まで
        assert!(
            rect.right() <= side.right() - 8.0 + 0.5,
            "「{label}」の右端は欄の内側: {rect:?} {side:?}"
        );
    }

    fixture.select_notes_for_scale(&[1], Some(1));
    fixture.narrow_side_pane();
    let side = must(fixture.app().layout().side_pane, "side_pane");
    // 補正してから取り消す。 どちらも、ボタンの見える部分を押すと履歴が 1 つ増える
    for label in [APPLY_SELECTED, CLEAR_SELECTED] {
        let button = must_part(fixture.side_part(Role::Button, label)).0;
        let visible = button.intersect(side);
        assert!(
            visible.is_positive(),
            "「{label}」の一部が見える: {button:?} {side:?}"
        );
        let history = fixture.history();
        fixture.click_at(visible.center());
        fixture.harness.run_steps(3);
        assert_eq!(fixture.history(), history + 1, "「{label}」を押せる");
    }
}

// ---- Z9: ホバーの文 ----

impl Fixture {
    /// 右の領域の左端から `x` px の、中心 6000 セントの音符の本体へポインターを置いた後のホバーの文。
    fn hover_texts_on_body(&mut self, x: f32) -> Vec<String> {
        let pos = at(self, x, BODY_Y);
        self.hover(pos);
        self.painted_texts()
            .into_iter()
            .filter(|text| text.starts_with("元の高さ"))
            .collect()
    }
}

#[test]
fn z9_the_hover_text_names_the_shift_only_for_the_note_moved_by_the_correction() {
    // 1 は 8 分の線 (1000 ms) の 100 ms 後ろ、2 は線の上 (2000 ms)、3 は手で動かした音符
    let mut fixture = with_tempo(
        "z9-hover",
        vec![
            timed(1, 1100, 1400),
            timed(2, 2000, 2300),
            hand(timed(3, 4100, 4400), 4150, 300),
        ],
        &[(1100, 1400), (2000, 2300), (4100, 4400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    assert_eq!(
        fixture.hover_texts_on_body(125.0),
        ["元の高さ C4"],
        "補正の前"
    );
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.hover_texts_on_body(120.0),
        ["元の高さ C4 → C4\nタイミング -50 ms"]
    );
    assert_eq!(fixture.hover_texts_on_body(215.0), ["元の高さ C4 → C4"]);
    assert_eq!(
        fixture.hover_texts_on_body(430.0),
        ["元の高さ C4 → C4\n手で直した音符"]
    );

    // 自動で動いた音符も、手で動かすと `タイミング` の行は出なくなる
    fixture.select_notes_of(0, &[1]);
    fixture.harness.key_press(Key::ArrowRight);
    fixture.harness.run();
    assert_eq!(timing_of(&fixture, 1), span(1060, 300), "前提");
    assert_eq!(
        fixture.hover_texts_on_body(121.0),
        ["元の高さ C4 → C4\n手で直した音符"]
    );
}

#[test]
fn z9_a_note_only_stretched_for_its_neighbor_has_no_timing_line() {
    // 1 は線の上 (1000 ms) から始まり、接する 2 が 1400 ms から 1450 ms へ動くので、1 は伸びる
    let mut fixture = with_tempo(
        "z9-stretched",
        vec![timed(1, 1000, 1400), timed(2, 1400, 1700)],
        &[(1000, 1700)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    fixture.press_step(APPLY);
    assert_bodies(
        &fixture,
        note_fill(),
        &[(100.0, 145.0, 33.5), (145.0, 175.0, 33.5)],
    );
    assert_eq!(fixture.hover_texts_on_body(120.0), ["元の高さ C4 → C4"]);
    assert_eq!(
        fixture.hover_texts_on_body(160.0),
        ["元の高さ C4 → C4\nタイミング +50 ms"]
    );
}

#[test]
fn z9_a_note_pushed_by_its_neighbor_has_no_timing_line() {
    // 手で 50 ms 後ろへ動かした 1 に接する 2 は、左端が 1450 ms へ動くが、自動の値はない
    let mut fixture = with_tempo(
        "z9-pushed",
        vec![hand(timed(1, 1000, 1400), 1050, 400), timed(2, 1400, 1700)],
        &[(1000, 1700)],
    );
    assert_bodies(
        &fixture,
        note_fill(),
        &[(105.0, 145.0, 33.5), (145.0, 170.0, 33.5)],
    );
    assert_eq!(fixture.hover_texts_on_body(160.0), ["元の高さ C4"]);
}

// ---- Z10: 線とずれた知らせ ----

const TIMING_OFF: &str = "テンポか開始位置が変わりました。かけ直してください";

/// `off_line_scene` を ①-3 で補正して、結果の行だけが出ている状態。
fn corrected_scene(label: &str) -> Fixture {
    let mut fixture = off_line_scene(label);
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        [STEP_BOTH],
        "補正の直後は知らせがない"
    );
    fixture
}

/// 拍の線と補正した位置がずれる操作。
#[derive(Debug, Clone, Copy)]
enum LineChange {
    /// 小節の頭 (拍の位置) を、線の間隔の整数倍でない量だけ動かす。
    BarStart,
    Tempo,
    KaraokeOffset,
    VocalOffset,
}

impl Fixture {
    /// トラック `index` (0 は歌ってみたボーカル、1 はカラオケ音源) の開始位置補正を `samples` にするコマンド。
    fn offset_command(&self, index: usize, samples: i64) -> Command {
        Command::SetOffset {
            track: self.track_id(index),
            samples: FrameOffset(samples),
        }
    }

    #[track_caller]
    fn change_lines(&mut self, change: LineChange) {
        let command = match change {
            // 50 ms。 この場面の線の間隔は 250 ms (8 分) なので、線がずれる
            LineChange::BarStart => Command::SetBarStart { at: Seconds(0.05) },
            LineChange::Tempo => Command::SetTempoBpm {
                at: Seconds(0.0),
                bpm: 100.0,
                keep_beats: false,
            },
            // どちらも 50 ms。 この場面のカラオケ音源は 8000 Hz、歌ってみたボーカルは 48000 Hz
            LineChange::KaraokeOffset => self.offset_command(1, 400),
            LineChange::VocalOffset => self.offset_command(0, 2400),
        };
        assert!(self.session_mut().apply(command), "{change:?}");
        self.harness.run();
    }
}

/// 知らせを消す操作。
#[derive(Debug, Clone, Copy)]
enum NoticeDismissal {
    ApplyAgain,
    Clear,
    Undo,
}

#[test]
fn z10_the_notice_appears_when_the_lines_move_and_disappears_when_applied_cleared_or_undone() {
    for change in [
        LineChange::BarStart,
        LineChange::Tempo,
        LineChange::KaraokeOffset,
        LineChange::VocalOffset,
    ] {
        for dismissal in [
            NoticeDismissal::ApplyAgain,
            NoticeDismissal::Clear,
            NoticeDismissal::Undo,
        ] {
            let case = format!("{change:?} {dismissal:?}");
            let mut fixture = corrected_scene("z10-notice");
            let values = (quantize_of(&fixture, 1), auto_of(&fixture, 1));
            fixture.change_lines(change);
            assert_eq!(fixture.step_sentences(), [STEP_BOTH, TIMING_OFF], "{case}");
            assert_eq!(
                (quantize_of(&fixture, 1), auto_of(&fixture, 1)),
                values,
                "{case}: 自動ではかけ直さない"
            );
            let expected: &[&str] = match dismissal {
                NoticeDismissal::ApplyAgain => {
                    fixture.press_step(APPLY);
                    &[STEP_BOTH]
                }
                NoticeDismissal::Clear => {
                    fixture.press_step(CLEAR);
                    &["1 個の補正を取り消しました"]
                }
                NoticeDismissal::Undo => {
                    fixture.ctrl_z();
                    &[]
                }
            };
            assert_eq!(fixture.step_sentences(), expected, "{case}");
        }
    }
}

#[test]
fn z10_the_notice_sits_between_the_key_and_the_reanalysis_notices() {
    let mut fixture = corrected_scene("z10-order");
    let mut record = fixture.session().document().auto_pitch().cloned();
    if let Some(record) = &mut record {
        record.reanalyzed = true;
    }
    fixture.set_record(record);
    fixture.set_key(MusicalKey::new(2, KeyMode::Major));
    fixture.change_lines(LineChange::Tempo);
    assert_eq!(
        fixture.step_sentences(),
        [STEP_BOTH, KEY_CHANGED_NOTICE, TIMING_OFF, REANALYZED_NOTICE,]
    );
}

#[test]
fn z10_the_notice_does_not_change_until_the_transaction_is_committed() {
    let mut fixture = corrected_scene("z10-transaction");
    let checks = fixture.app().timing_off_checks();
    assert!(fixture.session_mut().begin_transaction());
    let command = fixture.offset_command(0, 2400);
    fixture.session_mut().update_transaction(command);
    fixture.harness.run();
    assert_eq!(fixture.step_sentences(), [STEP_BOTH], "途中");
    assert_eq!(fixture.app().timing_off_checks(), checks);

    assert!(fixture.session_mut().commit_transaction());
    fixture.harness.run();
    assert_eq!(
        fixture.step_sentences(),
        [STEP_BOTH, TIMING_OFF],
        "確定した後"
    );
    assert_eq!(fixture.app().timing_off_checks(), checks + 1);
}

#[test]
fn z10_the_lines_are_compared_once_for_each_committed_version() {
    let mut fixture = corrected_scene("z10-reuse");
    let checks = fixture.app().timing_off_checks();
    fixture.harness.run_steps(5);
    assert_eq!(fixture.app().timing_off_checks(), checks);

    fixture.change_lines(LineChange::Tempo);
    fixture.harness.run_steps(5);
    assert_eq!(fixture.app().timing_off_checks(), checks + 1);
    assert_eq!(fixture.step_sentences(), [STEP_BOTH, TIMING_OFF]);
}

/// まとまりの後ろの短い音符だけを別の細かさで補正しても、タイミングは変わらないので、記録の細かさも変えない (#385)。
#[test]
fn z10_correcting_only_a_short_tail_note_with_another_resolution_raises_no_notice() {
    let mut fixture = cluster_scene("z10-tail");
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.press_step(APPLY);
    let rows = ["音の高さ 3 個、タイミング 3 個を補正しました"];
    assert_eq!(fixture.step_sentences(), rows, "前提");
    fixture.show_detail();
    fixture.select_notes_of(0, &[2]);
    fixture.choose_resolution("8分");
    fixture.press_detail(APPLY_SELECTED);
    fixture.show_guide();
    assert_eq!(fixture.step_sentences(), rows, "線を動かす前");

    // ボーカルを 16 分の線 1 本分 (125 ms = 6000 フレーム) 後ろへ。 音符は 16 分の線に合ったまま
    let command = fixture.offset_command(0, 6000);
    assert!(fixture.session_mut().apply(command));
    fixture.harness.run();
    assert_eq!(fixture.step_sentences(), rows, "線が合ったままの動かし方");

    // 同じ場面で、線からずれる量 (175 ms) を動かせば知らせる
    let command = fixture.offset_command(0, 8400);
    assert!(fixture.session_mut().apply(command));
    fixture.harness.run();
    assert_eq!(
        fixture.step_sentences(),
        [rows[0], TIMING_OFF],
        "ずれる動かし方"
    );
}

// ---- Z11: 補正した位置の描画と再生 ----

#[test]
fn z11_a_note_moved_by_the_correction_is_drawn_there_without_the_hand_edit_line() {
    let mut fixture = with_tempo(
        "z11-draw",
        vec![timed(1, 1100, 1400), hand(timed(2, 4100, 4400), 4150, 300)],
        &[(1100, 1400), (4100, 4400)],
    );
    fixture.set_resolution(BeatResolution::Eighth);
    assert_bodies(
        &fixture,
        note_fill(),
        &[(110.0, 140.0, 33.5), (415.0, 445.0, 33.5)],
    );
    fixture.press_step(APPLY);
    assert_bodies(
        &fixture,
        note_fill(),
        &[(105.0, 135.0, 33.5), (415.0, 445.0, 33.5)],
    );
    // 白い線は、手で動かした音符 2 だけに付く
    let lines = manual_line_ranges(&fixture);
    assert!(
        matches!(lines[..], [(left, right)] if near(left, 415.0) && near(right, 445.0)),
        "{lines:?}"
    );
}

#[test]
fn z11_the_sound_starts_from_the_corrected_position() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("z11-audio", &fake, None);
    // 番号付きの信号 (48000 フレーム。 フレーム i の値が (i + 1) ÷ 65536) と、無音のカラオケ音源
    fixture.load_numbered("歌ってみたボーカル");
    let path = fixture.tmp.write("karaoke.wav", &silent_wav(10, &[]));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs_and_reopen();
    fixture.set_lower_height_for_scene();
    fixture.calibrate_default(Some(1000.0));
    // 300 ms (14400 フレーム) からの音符。 中心は半音の上なので、音の高さの補正では音が変わらない
    fixture.install_analysis(vec![timed(1, 300, 500)], Some(voiced(&[(300, 500)])));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    // ずらした音源を参照するには、ピッチマークがいる
    let track = fixture.track_at(0);
    let analysis = track.analysis.as_ref().expect("解析結果").frames;
    let marks: Vec<SourceFrame> = (0..240).map(|i| SourceFrame(i * 200)).collect();
    let marks = PitchMarks::new(track.source, analysis, RATE, 1, marks).expect("増える列");
    fixture.session_mut().insert_pitch_marks(marks);
    fixture.set_tempo_120();
    fixture.set_resolution(BeatResolution::Eighth);

    fixture.press_step(APPLY);
    // 8 分の線 (250 ms) へ 50% 寄せて、275 ms (13200 フレーム) から
    assert_eq!(quantize_of(&fixture, 1), Some((13_200, 9_600)));
    let map = fixture
        .session()
        .time_map(fixture.track_id(0))
        .expect("時間マップ");
    assert_eq!(
        map.note(NoteId(1)).map(|note| note.span),
        Some(OutputSpan {
            start: TrackFrame(13_200),
            len: FrameCount(9_600),
        })
    );
    assert_eq!(map.output_at(14_400.0), 13_200.0);

    let deadline = Instant::now() + Duration::from_secs(30);
    while fixture.session().render_results_received_for_test()
        < fixture.session().render_jobs_started_for_test()
    {
        fixture.harness.step();
        assert!(Instant::now() < deadline, "レンダリングが終わらない");
        std::thread::yield_now();
    }
    fixture.session_mut().play();
    fixture.session_mut().wait_audio_idle();
    let out = read_left(&fake, 28800);

    // 音符は出力の 13200〜22800。 つなぎを避けた中ほどは、元の 1200 フレーム後ろの音
    let expected: Vec<f32> = (16800..21600).map(|i| (i + 1) as f32 / 65536.0).collect();
    let actual = &out[15600..20400];
    let mismatch = actual
        .iter()
        .zip(&expected)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(
        mismatch,
        None,
        "出力の 15600 からは、元の 16800 からの音。 出力の先頭の値 {}",
        actual[0] * 65536.0
    );
}
