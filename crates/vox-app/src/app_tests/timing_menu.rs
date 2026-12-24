//! 音符のメニューの「後ろのつながった音符も選ぶ」「タイミングを元に戻す」と、「編集」メニューの「音符を解析値に戻す」の
//! 画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f122-timing-keys-and-menu.md` の検証項目 K8〜K10)。
//! K7 の選択の計算は `selection.rs`、K12 の結合できない配置との組み合わせは `app_tests/split_merge_mute.rs`。
//!
//! 場面は `app_tests/timing_drag.rs` と同じ (48000 Hz、音源 10 秒、100 px/秒)。 時刻は ms で書き、48 を掛けて
//! フレームにする。 1 px = 10 ms。

use std::sync::Arc;

use egui::Key;
use vox_core::{Cents, Command, FrameCount, Note, NoteId, OutputSpan, SourceFrame, TrackFrame};

use super::note_selection::{at, ids};
use super::time_map_view::{manual_line_ranges, scene};
use super::timing_drag::{
    BODY_Y, frames_of_ms, hand, lone, note_of, resolved, span, timed, timing_of, voiced,
};
use super::*;

const SELECT_CONNECTED: &str = "後ろのつながった音符も選ぶ";
const RESET_TIMING: &str = "タイミングを元に戻す";
const RESET_TO_ANALYSIS: &str = "音符を解析値に戻す";

impl Fixture {
    /// 右の領域の x (本体の高さ) で音符のメニューを開き、`label` が無効かを読んで、Esc で閉じる。
    #[track_caller]
    fn note_menu_item_disabled(&mut self, x: f32, label: &str) -> bool {
        self.open_note_menu_at(at(self, x, BODY_Y));
        let disabled = self.item_disabled(label);
        self.press_key_in_one_frame(NONE, Key::Escape);
        self.harness.run();
        disabled
    }

    /// 右の領域の x (本体の高さ) で音符のメニューを開き、`label` を押す。
    fn press_note_menu_item_at(&mut self, x: f32, label: &str) {
        self.open_note_menu_at(at(self, x, BODY_Y));
        self.press_note_menu_item(label);
    }
}

// ---- K8: 後ろのつながった音符も選ぶ ----

/// 1・2・3 (1000〜1900 ms。 x 100〜190) がくっつき、間が空いて 4 (2000〜2300 ms。 x 200〜230)。 フレーズは 1 音符ずつ。
fn chain_scene(label: &str) -> Fixture {
    scene(
        label,
        vec![
            timed(1, 1000, 1300),
            timed(2, 1300, 1600),
            timed(3, 1600, 1900),
            timed(4, 2000, 2300),
        ],
        Some(voiced(&[(1000, 1900), (2000, 2300)])),
    )
}

#[test]
fn k8_selecting_the_notes_behind_changes_only_the_selection_and_keeps_the_anchor() {
    let mut fixture = chain_scene("k8-select");
    fixture.select_notes_of(0, &[1]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();

    assert!(!fixture.note_menu_item_disabled(115.0, SELECT_CONNECTED));
    fixture.press_note_menu_item_at(115.0, SELECT_CONNECTED);

    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
    assert!(
        Arc::ptr_eq(&before, fixture.session().document()),
        "版が変わらない"
    );
    assert_eq!(fixture.history(), history);
    // もう加えるものはない
    assert!(fixture.note_menu_item_disabled(115.0, SELECT_CONNECTED));
}

#[test]
fn k8_the_item_is_disabled_when_there_is_nothing_to_add() {
    // 列の末尾の音符、全部の選択 (重ねて数えない)、列の先頭と途中から末尾まで
    let cases: [(&str, &[u64], f32); 3] = [
        ("k8-last", &[3], 175.0),
        ("k8-all", &[1, 2, 3, 4], 115.0),
        ("k8-whole-chain", &[1, 2, 3], 115.0),
    ];
    for (label, selected, x) in cases {
        let mut fixture = chain_scene(label);
        fixture.select_notes_of(0, selected);
        assert!(
            fixture.note_menu_item_disabled(x, SELECT_CONNECTED),
            "{label}"
        );
    }
}

// ---- K9: タイミングを元に戻す ----

/// 1 は手で (1100 ms, 300 ms) にして音高も手で直した音符、2 は手で (2100 ms, 300 ms) にした音符、3 は値のない音符。
/// 本体の中心の x は、順に 125・225・315。
fn reset_timing_scene(label: &str) -> Fixture {
    let mut first = hand(timed(1, 1000, 1300), 1100, 300);
    first.center.manual = Some(Cents(6010.0));
    scene(
        label,
        vec![
            first,
            hand(timed(2, 2000, 2300), 2100, 300),
            timed(3, 3000, 3300),
        ],
        Some(voiced(&[(1000, 1300), (2000, 2300), (3000, 3300)])),
    )
}

#[test]
fn k9_resetting_the_timing_keeps_the_other_values_and_the_other_notes() {
    let mut fixture = reset_timing_scene("k9-reset");
    fixture.select_notes_of(0, &[1]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();

    fixture.press_note_menu_item_at(125.0, RESET_TIMING);

    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(note_of(&fixture, 1).center.manual, Some(Cents(6010.0)));
    assert_eq!(timing_of(&fixture, 2), span(2100, 300));
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *before, "元に戻す");
}

#[test]
fn k9_the_item_needs_a_selected_note_with_a_hand_placed_timing() {
    let mut without = reset_timing_scene("k9-none");
    without.select_notes_of(0, &[3]);
    let before = Arc::clone(without.session().document());
    let history = without.history();
    without.open_note_menu_at(at(&without, 315.0, BODY_Y));
    assert!(without.item_disabled(RESET_TIMING));
    without.press_note_menu_item(RESET_TIMING);
    assert!(Arc::ptr_eq(&before, without.session().document()));
    assert_eq!(without.history(), history);

    let mut mixed = reset_timing_scene("k9-mixed");
    mixed.select_notes_of(0, &[2, 3]);
    assert!(!mixed.note_menu_item_disabled(315.0, RESET_TIMING));
}

#[test]
fn k9_a_hand_value_equal_to_the_analyzed_position_can_be_reset() {
    let mut fixture = scene(
        "k9-same",
        vec![hand(timed(1, 1000, 1300), 1000, 300)],
        Some(voiced(&[(1000, 1300)])),
    );
    fixture.select_notes_of(0, &[1]);
    fixture.press_note_menu_item_at(115.0, RESET_TIMING);
    assert_eq!(timing_of(&fixture, 1), None);
}

#[test]
fn k9_the_item_works_without_the_analysis_frames() {
    let mut fixture = scene(
        "k9-no-frames",
        vec![hand(timed(1, 1000, 1300), 1100, 300)],
        None,
    );
    fixture.select_notes_of(0, &[1]);
    // x 120 は、元の位置 (x 100〜130) と手の値 (x 110〜140) のどちらの本体の上でもある
    fixture.press_note_menu_item_at(120.0, RESET_TIMING);
    assert_eq!(timing_of(&fixture, 1), None);
}

// ---- K10: 音符を解析値に戻す ----

/// 1 (1000〜1300 ms) は、音高 (手と補正)・揺れ・ふらつき・カーブ・無音・タイミングをすべて変えた音符。 2 (2000〜2300 ms) は
/// 補正の値だけを持つ音符。 3 (3000〜3300 ms) は何も変えていない音符。
fn edited_scene(label: &str) -> Fixture {
    let mut all = hand(timed(1, 1000, 1300), 1100, 300);
    all.center.auto = Some(Cents(6005.0));
    all.center.manual = Some(Cents(6010.0));
    all.modulation_scale.manual = Some(0.5);
    all.drift_scale.manual = Some(0.5);
    all.muted = true;
    let mut corrected = timed(2, 2000, 2300);
    corrected.center.auto = Some(Cents(6005.0));
    let mut fixture = scene(
        label,
        vec![all, corrected, timed(3, 3000, 3300)],
        Some(voiced(&[(1000, 1300), (2000, 2300), (3000, 3300)])),
    );
    let track = fixture.track_id(0);
    let applied = fixture.session_mut().apply(Command::DrawNoteCurve {
        track,
        note: NoteId(1),
        points: vec![
            (SourceFrame(50_000), Cents(6020.0)),
            (SourceFrame(51_000), Cents(6030.0)),
        ],
    });
    assert!(applied, "描いたカーブを付けられる");
    fixture.harness.run();
    fixture
}

#[test]
fn k10_every_changed_value_goes_back_to_the_analyzed_value_in_one_step() {
    let mut fixture = edited_scene("k10-all");
    assert!(note_of(&fixture, 1).curve_override.is_some(), "前提");
    fixture.select_notes_of(0, &[1, 2, 3]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();

    fixture.edit_menu(RESET_TO_ANALYSIS);

    assert_eq!(note_of(&fixture, 1), timed(1, 1000, 1300));
    assert_eq!(note_of(&fixture, 2), timed(2, 2000, 2300));
    assert_eq!(note_of(&fixture, 3), timed(3, 3000, 3300));
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *before, "元に戻す");
}

#[test]
fn k10_a_note_with_only_a_correction_value_can_be_reset() {
    let mut fixture = edited_scene("k10-auto-only");
    fixture.select_notes_of(0, &[2]);
    assert!(!fixture.edit_item_disabled(RESET_TO_ANALYSIS));
    fixture.edit_menu(RESET_TO_ANALYSIS);
    assert_eq!(note_of(&fixture, 2), timed(2, 2000, 2300));
    // 選んでいない音符は変わらない
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
}

#[test]
fn k10_the_item_is_disabled_when_no_selected_note_would_change() {
    let mut fixture = edited_scene("k10-unchanged");
    fixture.select_notes_of(0, &[3]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    fixture.click_menu("編集");
    assert!(fixture.item_disabled(RESET_TO_ANALYSIS));
    let item = fixture.menu_item(RESET_TO_ANALYSIS);
    assert!(item.is_some(), "項目がある");
    if let Some(item) = item {
        item.click();
    }
    fixture.harness.run();
    assert!(Arc::ptr_eq(&before, fixture.session().document()));
    assert_eq!(fixture.history(), history);
}

#[test]
fn k10_split_and_onset_edited_notes_keep_their_range_mark_and_white_line() {
    // 分割した音符。 x 115 (1150 ms = 55200 フレーム) で分ける
    let mut split = lone("k10-split");
    split.hover(at(&split, 115.0, BODY_Y));
    split.press_key_in_one_frame(NONE, Key::S);
    let notes = split.selected_note_ids();
    assert_eq!(notes.len(), 2, "前提");
    let track = split.track_id(0);
    let notes: Vec<NoteId> = notes.into_iter().collect();
    assert!(split.session_mut().apply(Command::SetNotesMuted {
        track,
        notes: notes.clone(),
        muted: true,
    }));
    split.harness.run();
    split.edit_menu(RESET_TO_ANALYSIS);
    for (id, src) in [(notes[0], (48_000, 55_200)), (notes[1], (55_200, 62_400))] {
        let note = note_of(&split, id.0);
        assert_eq!((note.src.start.0, note.src.end.0), src);
        assert!(note.boundaries_edited, "{id:?}");
        assert!(!note.muted, "{id:?}");
    }
    assert_eq!(manual_line_ranges(&split), [(100.0, 115.0), (115.0, 130.0)]);

    // 発音位置を直した音符: 境界の印を持ち、`src` が解析した位置 (1000〜1300 ms) より後ろから始まる
    let mut onset = timed(1, 1050, 1300);
    onset.boundaries_edited = true;
    onset.muted = true;
    let mut fixture = scene("k10-onset", vec![onset], Some(voiced(&[(1000, 1300)])));
    fixture.select_notes_of(0, &[1]);
    fixture.edit_menu(RESET_TO_ANALYSIS);
    let note = note_of(&fixture, 1);
    assert_eq!(
        (note.src.start.0, note.src.end.0),
        (frames_of_ms(1050) as u64, frames_of_ms(1300) as u64)
    );
    assert!(note.boundaries_edited);
    assert!(!note.muted);
    assert_eq!(manual_line_ranges(&fixture), [(105.0, 130.0)]);
}

#[test]
fn k10_the_item_works_without_the_analysis_frames() {
    let mut muted = timed(1, 1000, 1300);
    muted.muted = true;
    let mut fixture = scene("k10-no-frames", vec![muted], None);
    fixture.select_notes_of(0, &[1]);
    assert!(!fixture.edit_item_disabled(RESET_TO_ANALYSIS));
    fixture.edit_menu(RESET_TO_ANALYSIS);
    assert_eq!(note_of(&fixture, 1), timed(1, 1000, 1300));
}

// ---- タイミングの自動の値 (`docs/superpowers/specs/2026-12-22-f137-quantize-layer.md` の N7・N8) ----

/// `made` に、開始位置と長さの自動の値 (`timing.quantize`) を持たせた音符。
pub(super) fn auto(mut made: Note, start_ms: i64, len_ms: i64) -> Note {
    made.timing.quantize = Some(OutputSpan {
        start: TrackFrame(frames_of_ms(start_ms)),
        len: FrameCount(frames_of_ms(len_ms) as u64),
    });
    made
}

pub(super) fn quantize_of(fixture: &Fixture, id: u64) -> Option<(i64, u64)> {
    note_of(fixture, id)
        .timing
        .quantize
        .map(|span| (span.start.0, span.len.0))
}

/// くっついた 1 (1000〜1300 ms) と 2 (1300〜1600 ms)。 自動の値で、1 は 800 ms から、2 は 950 ms から始まる。
/// 1 の値がなければ 1 は 1000 ms に戻り、2 は 1 の最短の長さ (100 ms) の後ろの 1100 ms より前に置けない。
fn limited_scene(label: &str, with_frames: bool) -> Fixture {
    scene(
        label,
        vec![
            auto(timed(1, 1000, 1300), 800, 300),
            auto(timed(2, 1300, 1600), 950, 300),
        ],
        with_frames.then(|| voiced(&[(1000, 1600)])),
    )
}

#[test]
fn n8_resetting_rewrites_the_quantize_of_the_neighbor_that_the_limit_stops() {
    let mut fixture = limited_scene("n8-limit", true);
    assert_eq!(resolved(&fixture, 1), span(800, 150), "前提");
    assert_eq!(resolved(&fixture, 2), span(950, 300), "前提");
    fixture.select_notes_of(0, &[1]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();

    fixture.edit_menu(RESET_TO_ANALYSIS);

    assert_eq!(note_of(&fixture, 1), timed(1, 1000, 1300));
    assert_eq!(quantize_of(&fixture, 2), span(1100, 300));
    assert_eq!(resolved(&fixture, 2), span(1100, 300), "値と置かれる位置");
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *before, "元に戻す");
}

#[test]
fn n8_a_note_with_only_a_quantize_can_be_reset() {
    let mut fixture = limited_scene("n8-only", true);
    fixture.select_notes_of(0, &[2]);
    let history = fixture.history();
    assert!(!fixture.edit_item_disabled(RESET_TO_ANALYSIS));

    fixture.edit_menu(RESET_TO_ANALYSIS);

    assert_eq!(note_of(&fixture, 2), timed(2, 1300, 1600));
    assert_eq!(quantize_of(&fixture, 1), span(800, 300));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn n8_without_the_analysis_frames_only_the_selected_quantize_is_cleared() {
    let mut fixture = limited_scene("n8-no-frames", false);
    fixture.select_notes_of(0, &[1]);
    assert!(!fixture.edit_item_disabled(RESET_TO_ANALYSIS));

    fixture.edit_menu(RESET_TO_ANALYSIS);

    assert_eq!(note_of(&fixture, 1), timed(1, 1000, 1300));
    assert_eq!(quantize_of(&fixture, 2), span(950, 300));
}

#[test]
fn n8_the_reset_plan_is_kept_while_the_edit_menu_is_open() {
    let mut fixture = limited_scene("n8-plan-kept", true);
    fixture.select_notes_of(0, &[1]);
    assert_eq!(fixture.app().reset_plan_builds(), 0, "前提");
    fixture.click_menu("編集");
    fixture.harness.run_steps(5);
    assert_eq!(
        fixture.app().reset_plan_builds(),
        1,
        "開いている間は作り直さない"
    );

    fixture.select_notes_of(0, &[2]);
    fixture.harness.run_steps(5);
    assert_eq!(
        fixture.app().reset_plan_builds(),
        2,
        "選択が変わると作り直す"
    );

    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetNotesMuted {
        track,
        notes: vec![NoteId(1)],
        muted: true,
    }));
    fixture.harness.run_steps(5);
    assert_eq!(fixture.app().reset_plan_builds(), 3, "版が変わると作り直す");
    assert!(!fixture.item_disabled(RESET_TO_ANALYSIS));
}

#[test]
fn n7_resetting_the_timing_keeps_the_quantize_and_goes_back_to_p1() {
    let mut fixture = scene(
        "n7-reset",
        vec![hand(auto(timed(1, 1000, 1300), 1200, 300), 1500, 300)],
        Some(voiced(&[(1000, 1300)])),
    );
    assert_eq!(resolved(&fixture, 1), span(1500, 300), "前提");
    fixture.select_notes_of(0, &[1]);

    fixture.press_note_menu_item_at(165.0, RESET_TIMING);

    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(quantize_of(&fixture, 1), span(1200, 300));
    assert_eq!(resolved(&fixture, 1), span(1200, 300));
}
