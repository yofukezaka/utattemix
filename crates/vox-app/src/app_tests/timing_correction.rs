//! タイミングの補正の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f141-timing-correction-ui.md` の検証項目 Z1・Z2・Z5・Z6・Z8 のうち、ガイドの ①-3 と
//! 「補正」メニュー)。
//!
//! 場面は `app_tests/time_map_view.rs` と同じ (48000 Hz、音源 10 秒、100 px/秒、ホップ 240) に、カラオケ音源と
//! 120 BPM (起点 0 秒) を置いたもの。 8 分の線は 12000 フレーム (250 ms)、16 分の線は 6000 フレームおき。
//! 時刻は ms で書き、48 を掛けてフレームにする。

use std::sync::Arc;

use egui::Shape;
use egui::accesskit::{Role, Toggled};
use vox_core::{BeatResolution, Note};

use super::auto_correction::{
    APPLY, APPLY_ALL, APPLY_PARENT, CLEAR, CLEAR_PARENT, Kind, plain, rows_of,
};
use super::time_map_view::{assert_bodies, quantized, scene};
use super::timing_drag::{hand, note_of, timed, voiced};
use super::vocal_editor::{RATE, note, note_fill};
use super::*;
use crate::auto_correction::{CorrectionRequest, CorrectionStrength, TimingStrength};

/// ガイドの ① の手順 3 (0 から)。
const STEP: usize = 2;
const TIMING_LABEL: &str = "タイミングの強さ";
const TIMING_ITEMS: [&str; 4] = ["しない", "弱い", "ふつう", "強い"];
const NO_TEMPO: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";
const CANNOT_ESTIMATE: &str = "音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください";
const ONE_PITCH: &str = "1 個の音符の音の高さを補正しました";
const ONE_TIMING: &str = "1 個の音符のタイミングを補正しました";

/// 共通の場面にカラオケ音源を足したもの (テンポはなし)。 歌ってみたボーカルはトラック 0。
fn without_tempo(label: &str, notes: Vec<Note>, ranges: &[(usize, usize)]) -> Fixture {
    let mut fixture = scene(label, notes, Some(voiced(ranges)));
    let path = fixture.tmp.write("karaoke.wav", &silent_wav(10, &[]));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs_and_reopen();
    fixture
}

/// `without_tempo` に 120 BPM を置いたもの。
fn with_tempo(label: &str, notes: Vec<Note>, ranges: &[(usize, usize)]) -> Fixture {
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
    /// 画面の部品を通さずに、自動補正の細かさを置く。
    fn set_resolution(&mut self, resolution: BeatResolution) {
        self.harness
            .state_mut()
            .set_correction_resolution_for_test(resolution);
        self.harness.run();
    }

    /// ①-3 のタイミングの強さの項目 `item` を押す。
    fn choose_timing(&mut self, item: &str) {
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
fn quantize_of(fixture: &Fixture, id: u64) -> Option<(i64, u64)> {
    note_of(fixture, id)
        .timing
        .quantize
        .map(|span| (span.start.0, span.len.0))
}

#[track_caller]
fn auto_of(fixture: &Fixture, id: u64) -> Option<f64> {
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
    // `補正の強さ` の行の下から、`補正する` の行の上まで。 右ペインの幅では 4 つの項目が折り返すので、行をつないで読む
    let below: Vec<(Role, String)> = rows
        .iter()
        .skip(pitch.map_or(0, |index| index + 1))
        .take_while(|row| row.first() != Some(&(Role::Button, APPLY.to_string())))
        .flatten()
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
        assert_eq!(fixture.app().correction_percent(), 80);
    }
    // 逆に、補正の強さを変えても、タイミングの強さは変わらない
    fixture.press_step("弱い");
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Weak
    );
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Strong);
}

#[test]
fn z1_timing_strength_survives_new_and_open_but_not_restart() {
    let mut fixture = Fixture::correction_fixture("z1-keep", &[plain(&[Kind::Plain])]);
    fixture.choose_timing("強い");
    let song = fixture.save_as("song");
    fixture.assert_correction_values_not_persisted(&song);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Strong);
    fixture.open_dir(&song);
    assert_eq!(fixture.app().timing_strength(), TimingStrength::Strong);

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
        fixture.press_step(item);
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
    assert_eq!(fixture.step_sentences(), [ONE_PITCH]);

    fixture.choose_timing("ふつう");
    fixture.press_step(APPLY);
    let applied = Arc::clone(fixture.session().document());
    let history = fixture.history();
    fixture.press_step(CLEAR);
    assert_eq!(quantize_of(&fixture, 1), None);
    assert_eq!(auto_of(&fixture, 1), None);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(
        fixture.step_sentences(),
        ["1 個の音符の補正を取り消しました"]
    );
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
    fixture.choose_correction_child(APPLY_PARENT, APPLY_ALL);
    assert_eq!(quantize_of(&fixture, 1), Some((48_960, 14_400)));
    assert_eq!(fixture.step_sentences(), [ONE_PITCH, ONE_TIMING]);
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
        [
            "4 個の音符の音の高さを補正しました",
            "2 個の音符のタイミングを補正しました。手で動かした 1 個はそのままです",
        ]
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
    for sentence in [ONE_PITCH, NO_TEMPO] {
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
    assert_eq!(fixture.step_sentences(), [ONE_PITCH, NO_TEMPO]);
    assert_eq!(quantize_of(&fixture, 1), None);

    fixture.set_tempo_120();
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), [ONE_PITCH, ONE_TIMING]);
    assert_eq!(quantize_of(&fixture, 1), Some((50_400, 14_400)));
}

#[test]
fn z6_auto_with_few_notes_asks_for_a_resolution_and_applying_again_corrects() {
    let mut fixture = with_tempo("z6-few", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), [ONE_PITCH, CANNOT_ESTIMATE]);
    assert_eq!(quantize_of(&fixture, 1), None);

    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), [ONE_PITCH, ONE_TIMING]);
    assert_eq!(quantize_of(&fixture, 1), Some((53_400, 14_400)));
}

/// トラック 0 は 8 分の線の上に並ぶ 20 個の音符 (11 個目だけ 30 ms 後ろ) で、`自動` で推定できる。 トラック 1 は
/// `second` の音符で、推定できない。
fn two_vocal_scene(label: &str, second: Vec<Note>) -> Fixture {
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
            "21 個の音符の音の高さを補正しました",
            ONE_TIMING,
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
        ["20 個の音符の音の高さを補正しました", ONE_TIMING]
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
fn z8_the_three_clear_controls_work_with_only_a_timing_value() {
    for parent in [
        None,
        Some((APPLY_PARENT, CLEAR)),
        Some((CLEAR_PARENT, "自動補正")),
    ] {
        let mut fixture = timing_only_scene("z8-timing-only");
        let before = Arc::clone(fixture.session().document());
        match parent {
            None => {
                assert!(fixture.step_button_enabled(CLEAR), "①-3");
                fixture.press_step(CLEAR);
            }
            Some((parent, child)) => {
                assert!(
                    fixture.correction_child_enabled(parent, child),
                    "{parent} > {child}"
                );
                fixture.choose_correction_child(parent, child);
            }
        }
        assert_eq!(quantize_of(&fixture, 1), None, "{parent:?}");
        assert_eq!(
            fixture.step_sentences(),
            ["1 個の音符の補正を取り消しました"],
            "{parent:?}"
        );
        fixture.ctrl_z();
        assert!(**fixture.session().document() == *before, "{parent:?}");
    }
}

#[test]
fn z8_the_three_clear_controls_are_disabled_without_any_value_or_record() {
    let mut fixture = with_tempo("z8-nothing", vec![timed(1, 1100, 1400)], &[(1100, 1400)]);
    assert!(!fixture.step_button_enabled(CLEAR));
    assert!(!fixture.correction_child_enabled(APPLY_PARENT, CLEAR));
    assert!(!fixture.correction_child_enabled(CLEAR_PARENT, "自動補正"));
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
