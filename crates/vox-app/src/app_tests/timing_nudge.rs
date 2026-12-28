//! ← / → (Shift つきは 1 ms) で音符の開始位置を動かす操作と、止まった理由の行の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f122-timing-keys-and-menu.md` の検証項目 K1〜K6)。
//!
//! 場面は `app_tests/timing_drag.rs` と同じ (48000 Hz、音源 10 秒、100 px/秒)。 時刻は ms で書き、48 を掛けて
//! フレームにする。 理由の文は、ステータス表示のプロジェクトの名前の行のすぐ下に出る。

use std::sync::Arc;

use egui::Key;
use vox_core::{AnalysisFrames, Cents, Document, FrameClass, NoteId};
use vox_testkit::wav_pcm16;

use super::note_selection::{at, ids};
use super::time_map_view::{moved, scene};
use super::timing_drag::{
    BODY_Y, R2, R3, R5, R6, R8, R9, R10, R13_AFTER, R13_BEFORE, after_rigid_hand, between_hands,
    displaced_in_front, frames_of_ms, gapped, hand, hand_third, lone, note_of, resolved,
    short_before_hand, short_between, span, timed, timing_of, voiced,
};
use super::vocal_editor::{RATE, note};
use super::*;

const LEFT: Key = Key::ArrowLeft;
const RIGHT: Key = Key::ArrowRight;

/// ステータス表示の、プロジェクトの名前の行より下の行 (上から順)。
#[track_caller]
pub(super) fn rows_below_name(fixture: &Fixture) -> Vec<String> {
    let area = must(fixture.app().layout().status, "status");
    let mut rows = fixture.painted_texts_in(area);
    assert!(
        rows.first()
            .is_some_and(|row| row.starts_with("プロジェクト: ")),
        "先頭はプロジェクトの名前の行: {rows:?}"
    );
    rows.remove(0);
    rows
}

/// 今の版と履歴の長さ。
fn snapshot(fixture: &Fixture) -> (Arc<Document>, usize) {
    (Arc::clone(fixture.session().document()), fixture.history())
}

#[track_caller]
fn assert_unchanged(fixture: &Fixture, before: &(Arc<Document>, usize), what: &str) {
    assert!(
        Arc::ptr_eq(&before.0, fixture.session().document()),
        "{what}: 版が変わった"
    );
    assert_eq!(fixture.history(), before.1, "{what}: 履歴");
}

/// `fixture` の先頭のトラックの音符 `notes` を選ぶ (起点は先頭)。
fn selected(mut fixture: Fixture, notes: &[u64]) -> Fixture {
    fixture.select_notes_of(0, notes);
    fixture
}

impl Fixture {
    /// 修飾キー `mods` つきの `key` を 1 回押す。
    fn tap(&mut self, mods: Modifiers, key: Key) {
        self.press_arrow(mods, key, false);
    }

    /// `presses` の押下を、順にまとめて 1 フレームに入れて処理させる (処理に時間がかかって、押下がたまった場合)。
    fn tap_in_one_frame(&mut self, presses: &[(Modifiers, Key)]) {
        self.frame_with(
            presses
                .iter()
                .map(|&(modifiers, key)| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                })
                .collect(),
        );
        // 再生が始まると描き直しが続くので、`run` でなく決まった回数だけ描く
        self.harness.run_steps(3);
    }

    /// `key` を `times` 回、1 回ごとに理由の行が出ていないことを確かめながら押す。
    #[track_caller]
    fn tap_silently(&mut self, key: Key, times: usize) {
        for count in 1..=times {
            self.tap(NONE, key);
            assert_eq!(rows_below_name(self), [""; 0], "{count} 回目");
        }
    }
}

// ---- K1: 量 ----

#[test]
fn k1_the_arrows_move_the_start_by_10_ms_and_with_shift_by_1_ms() {
    for (label, mods, key, expected) in [
        ("k1-right", NONE, RIGHT, span(1010, 300)),
        ("k1-left", NONE, LEFT, span(990, 300)),
        ("k1-shift-right", SHIFT, RIGHT, span(1001, 300)),
        ("k1-shift-left", SHIFT, LEFT, span(999, 300)),
    ] {
        let mut fixture = selected(lone(label), &[1]);
        assert!(!fixture.press_arrow(mods, key, false), "{label}: 消費する");
        assert_eq!(timing_of(&fixture, 1), expected, "{label}");
        assert_eq!(rows_below_name(&fixture), [""; 0], "{label}");
    }
}

/// 44100 Hz の音源の、音符 1 つ (1000〜1300 ms = 44100..57330 フレーム) の場面。 解析のフレームは 10 ms (ホップ 441) ごと。
fn lone_44100(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_wav("cover.wav", 44_100, 441_000);
    let len = 1000;
    let voiced = |i: usize| (100..130).contains(&i);
    let frames = AnalysisFrames::new(
        44_100,
        441,
        1,
        (0..len)
            .map(|i| voiced(i).then_some(Cents(6000.0)))
            .collect(),
        vec![None; len],
        vec![0.5; len],
        (0..len)
            .map(|i| if voiced(i) { -20.0 } else { -60.0 })
            .collect(),
        (0..len)
            .map(|i| {
                if voiced(i) {
                    FrameClass::Voiced
                } else {
                    FrameClass::Silence
                }
            })
            .collect(),
    )
    .expect("列の長さがそろっている");
    fixture.install_analysis(vec![note(1, 44_100, 13_230, 6000.0, 1.0)], Some(frames));
    selected(fixture, &[1])
}

#[test]
fn k1_milliseconds_become_the_nearest_frames_at_44100_hz() {
    for (label, mods, key, expected) in [
        ("k1-441-right", NONE, RIGHT, Some((44_541, 13_230))),
        ("k1-441-left", NONE, LEFT, Some((43_659, 13_230))),
        ("k1-44-right", SHIFT, RIGHT, Some((44_144, 13_230))),
        ("k1-44-left", SHIFT, LEFT, Some((44_056, 13_230))),
    ] {
        let mut fixture = lone_44100(label);
        fixture.tap(mods, key);
        assert_eq!(timing_of(&fixture, 1), expected, "{label}");
    }
}

#[test]
fn k1_every_selected_note_moves_by_the_same_amount() {
    let fixture = scene(
        "k1-two",
        vec![timed(1, 1000, 1300), timed(2, 2000, 2300)],
        Some(voiced(&[(1000, 1300), (2000, 2300)])),
    );
    let mut fixture = selected(fixture, &[1, 2]);
    fixture.tap(NONE, RIGHT);
    assert_eq!(timing_of(&fixture, 1), span(1010, 300));
    assert_eq!(timing_of(&fixture, 2), span(2010, 300));
}

// ---- K2: 履歴 ----

#[test]
fn k2_one_press_is_one_history_step_and_repeats_move_too() {
    let mut fixture = selected(lone("k2"), &[1]);
    let history = fixture.history();
    fixture.tap(NONE, RIGHT);
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();
    assert_eq!(timing_of(&fixture, 1), None, "元に戻す");

    fixture.tap(NONE, RIGHT);
    let history = fixture.history();
    for _ in 0..3 {
        fixture.press_arrow(NONE, RIGHT, true);
    }
    assert_eq!(fixture.history(), history + 3);
    assert_eq!(timing_of(&fixture, 1), span(1040, 300));
}

// ---- K3: 効かない条件 ----

#[test]
fn k3_without_a_selection_the_keys_are_not_consumed() {
    let mut fixture = lone("k3-none");
    let before = snapshot(&fixture);
    for mods in [NONE, SHIFT] {
        for key in [LEFT, RIGHT] {
            assert!(fixture.press_arrow(mods, key, false), "キーが残る");
        }
    }
    assert_unchanged(&fixture, &before, "選択なし");
}

#[test]
fn k3_nothing_moves_in_a_text_field_with_the_mixer_or_with_a_menu_open() {
    let mut text = selected(lone("k3-text"), &[1]);
    text.show_detail();
    text.click_row(0);
    text.focus_field("名前");
    let before = snapshot(&text);
    text.tap(NONE, RIGHT);
    assert_unchanged(&text, &before, "文字の入力中");
    assert_eq!(text.selected_note_ids(), ids(&[1]), "前提");

    let mut mixer = selected(lone("k3-mixer"), &[1]);
    mixer.click_button("ミキサー");
    let before = snapshot(&mixer);
    assert!(
        mixer.press_arrow(NONE, RIGHT, false),
        "ミキサーではキーが残る"
    );
    assert_unchanged(&mixer, &before, "ミキサー");

    let mut menu = selected(lone("k3-menu"), &[1]);
    menu.click_label("編集");
    assert!(egui::Popup::is_any_open(&menu.harness.ctx), "前提");
    let before = snapshot(&menu);
    menu.tap(NONE, RIGHT);
    menu.tap(NONE, LEFT);
    assert_unchanged(&menu, &before, "メニュー");
}

#[test]
fn k3_unassigned_modifiers_move_nothing() {
    let mut fixture = selected(lone("k3-modifiers"), &[1]);
    let before = snapshot(&fixture);
    for mods in [CTRL, ALT, CTRL_SHIFT, ALT_SHIFT] {
        for key in [LEFT, RIGHT] {
            fixture.tap(mods, key);
            assert_unchanged(&fixture, &before, &format!("{mods:?} {key:?}"));
        }
    }
}

#[test]
fn k3_an_arrow_during_a_drag_does_nothing() {
    let mut fixture = lone("k3-drag");
    let history = fixture.history();
    let press = at(&fixture, 115.0, BODY_Y);
    fixture.press_with(press, NONE);
    let to = at(&fixture, 125.0, BODY_Y);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    fixture.tap(NONE, RIGHT);
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(timing_of(&fixture, 1), span(1100, 300));
    assert_eq!(fixture.history(), history + 1, "履歴はドラッグの 1 段だけ");
}

#[test]
fn k3_a_focused_rate_slider_takes_the_arrows_while_notes_are_selected() {
    let mut fixture = selected(lone("k3-slider"), &[1]);
    fixture.show_detail();
    let before = snapshot(&fixture);
    fixture.press_key_on_rate_slider(RIGHT, 1);
    assert_eq!(fixture.rate_slider_value(), Some(51.0));
    assert_unchanged(&fixture, &before, "→");
    fixture.tap(SHIFT, RIGHT);
    assert_eq!(fixture.rate_slider_value(), Some(51.0));
    assert_unchanged(&fixture, &before, "Shift と →");
}

#[test]
fn k3_a_focused_rate_slider_moves_without_a_selection() {
    let mut fixture = lone("k3-slider-none");
    fixture.show_detail();
    let before = snapshot(&fixture);
    fixture.press_key_on_rate_slider(RIGHT, 1);
    assert_eq!(fixture.rate_slider_value(), Some(51.0));
    assert_unchanged(&fixture, &before, "選択なし");
}

#[test]
fn k3_arrows_piled_up_in_one_frame_move_once_and_never_reach_the_rate_slider() {
    for (label, presses, expected) in [
        (
            "k3-pile-same",
            &[(NONE, RIGHT), (NONE, RIGHT)][..],
            span(1010, 300),
        ),
        (
            "k3-pile-three",
            &[(NONE, RIGHT), (NONE, RIGHT), (NONE, RIGHT)][..],
            span(1010, 300),
        ),
        (
            "k3-pile-shift",
            &[(NONE, RIGHT), (SHIFT, RIGHT)][..],
            span(1010, 300),
        ),
        // 表で先にある ← の行を行う
        (
            "k3-pile-opposite",
            &[(NONE, RIGHT), (NONE, LEFT)][..],
            span(990, 300),
        ),
    ] {
        let mut fixture = selected(lone(label), &[1]);
        fixture.show_detail();
        let history = fixture.history();
        fixture.tap_in_one_frame(presses);
        assert_eq!(fixture.rate_slider_value(), Some(50.0), "{label}");
        assert_eq!(timing_of(&fixture, 1), expected, "{label}");
        assert_eq!(fixture.history(), history + 1, "{label}");
    }
}

#[test]
fn k3_arrows_piled_up_in_one_frame_all_reach_a_focused_rate_slider() {
    for (label, presses, value) in [
        (
            "k3-pile-focused-same",
            &[(NONE, RIGHT), (NONE, RIGHT)][..],
            52.0,
        ),
        (
            "k3-pile-focused-shift",
            &[(NONE, RIGHT), (SHIFT, RIGHT)][..],
            51.0,
        ),
        (
            "k3-pile-focused-opposite",
            &[(NONE, RIGHT), (NONE, LEFT)][..],
            50.0,
        ),
    ] {
        let mut fixture = selected(lone(label), &[1]);
        fixture.show_detail();
        fixture.press_key_on_rate_slider(RIGHT, 0);
        let before = snapshot(&fixture);
        fixture.tap_in_one_frame(presses);
        assert_eq!(fixture.rate_slider_value(), Some(value), "{label}");
        assert_unchanged(&fixture, &before, label);
    }
}

#[test]
fn k3_an_arrow_in_the_same_frame_as_a_pitch_key_is_dropped() {
    // 枠がある間の → は補正率を動かし、枠がなければ → は捨てる。 どちらでも開始位置は動かさない
    for (focused, value) in [(false, 50.0), (true, 51.0)] {
        let mut fixture = selected(lone("k3-with-up"), &[1]);
        fixture.show_detail();
        if focused {
            fixture.press_key_on_rate_slider(RIGHT, 0);
        }
        let history = fixture.history();
        fixture.tap_in_one_frame(&[(NONE, Key::ArrowUp), (NONE, RIGHT)]);
        assert_eq!(fixture.rate_slider_value(), Some(value));
        assert_eq!(timing_of(&fixture, 1), None, "開始位置は動かさない");
        assert_eq!(
            note_of(&fixture, 1).center.manual,
            Some(Cents(6100.0)),
            "↑ は行う"
        );
        assert_eq!(fixture.history(), history + 1);
    }
}

#[test]
fn k3_an_arrow_in_the_same_frame_as_space_is_dropped() {
    // 枠がある間の → は補正率を動かし、枠がなければ → は捨てる。 どちらでも音符は動かさない
    for (focused, value) in [(false, 50.0), (true, 51.0)] {
        let mut fixture = selected(lone("k3-with-space"), &[1]);
        fixture.show_detail();
        if focused {
            fixture.press_key_on_rate_slider(RIGHT, 0);
        }
        assert!(!fixture.session().is_playing(), "前提");
        let before = snapshot(&fixture);
        fixture.tap_in_one_frame(&[(NONE, Key::Space), (NONE, RIGHT)]);
        assert_eq!(fixture.rate_slider_value(), Some(value));
        assert!(fixture.session().is_playing(), "Space は行う");
        assert_unchanged(&fixture, &before, "Space と →");
    }
}

#[test]
fn k3_arrows_piled_up_in_one_frame_reach_the_rate_slider_without_a_selection() {
    let mut fixture = lone("k3-pile-none");
    fixture.show_detail();
    fixture.press_key_on_rate_slider(RIGHT, 0);
    let before = snapshot(&fixture);
    fixture.tap_in_one_frame(&[(NONE, RIGHT), (NONE, RIGHT)]);
    assert_eq!(fixture.rate_slider_value(), Some(52.0));
    assert_unchanged(&fixture, &before, "選択なし");
}

#[test]
fn k3_a_track_without_analysis_frames_does_not_change() {
    let fixture = scene("k3-no-frames", vec![timed(1, 1000, 1300)], None);
    let mut fixture = selected(fixture, &[1]);
    let before = snapshot(&fixture);
    for mods in [NONE, SHIFT] {
        for key in [LEFT, RIGHT] {
            fixture.tap(mods, key);
        }
    }
    assert_unchanged(&fixture, &before, "解析のフレームがない");
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

// ---- C14: 伸び縮みできない短い隣 ----

#[test]
fn c14_the_arrows_pass_a_short_neighbor() {
    let mut fixture = selected(short_between("c14-arrow"), &[1]);
    let history = fixture.history();
    fixture.tap(NONE, RIGHT);
    assert_eq!(timing_of(&fixture, 1), span(1010, 400));
    assert_eq!(resolved(&fixture, 2), span(1410, 40), "c がずれる");
    assert_eq!(resolved(&fixture, 3), span(1450, 390), "B が縮む");
    assert_eq!(timing_of(&fixture, 2), None);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(rows_below_name(&fixture), [""; 0]);

    // 続けて押すと、同じだけ続けて動く
    fixture.tap(NONE, RIGHT);
    assert_eq!(timing_of(&fixture, 1), span(1020, 400));
    assert_eq!(resolved(&fixture, 2), span(1420, 40), "c がずれる");
    assert_eq!(resolved(&fixture, 3), span(1460, 380), "B が縮む");
    assert_eq!(timing_of(&fixture, 2), None);
    assert_eq!(timing_of(&fixture, 3), None);
    assert_eq!(fixture.history(), history + 2);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn c14_the_left_arrow_passes_a_short_neighbor_in_front() {
    let mut fixture = selected(short_between("c14-arrow-front"), &[3]);
    let history = fixture.history();
    fixture.tap(NONE, LEFT);
    assert_eq!(timing_of(&fixture, 3), span(1430, 400));
    assert_eq!(resolved(&fixture, 2), span(1390, 40), "c がずれる");
    assert_eq!(resolved(&fixture, 1), span(1000, 390), "A が縮む");
    assert_eq!(timing_of(&fixture, 1), None);
    assert_eq!(timing_of(&fixture, 2), None);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

// ---- K4・K5: 限界と理由 ----

#[test]
fn k4_the_move_reaches_the_end_of_the_range_and_then_reports_the_reason() {
    let mut fixture = selected(hand_third("k4-later"), &[2]);
    let history = fixture.history();
    // 残りが量ちょうどの 20 回目まで、理由は出ない
    fixture.tap_silently(RIGHT, 20);
    assert_eq!(timing_of(&fixture, 2), span(1500, 300));
    assert_eq!(fixture.history(), history + 20);

    fixture.tap(NONE, RIGHT);
    assert_eq!(fixture.history(), history + 20, "残りが 0");
    assert_eq!(timing_of(&fixture, 2), span(1500, 300));
    assert_eq!(rows_below_name(&fixture), [R3]);
}

/// 2 の開始が、端の 1500 ms (72000 フレーム) の 479 フレーム手前にある場面。 3 は手で決めた 1600〜1900。
fn one_frame_short(label: &str) -> Fixture {
    let fixture = scene(
        label,
        vec![
            timed(1, 1000, 1300),
            moved(timed(2, 1300, 1600), 71_521, 5_279),
            hand(timed(3, 1600, 1900), 1600, 300),
        ],
        Some(voiced(&[(1000, 1900)])),
    );
    assert_eq!(resolved(&fixture, 2), Some((71_521, 5_279)), "前提");
    selected(fixture, &[2])
}

#[test]
fn k4_a_remainder_one_frame_short_moves_the_rest_and_reports_the_reason() {
    let mut fixture = one_frame_short("k4-479");
    let history = fixture.history();
    fixture.tap(NONE, RIGHT);
    assert_eq!(timing_of(&fixture, 2), Some((72_000, 5_279)));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(rows_below_name(&fixture), [R3]);
}

#[test]
fn k5_the_earlier_limit_reports_the_previous_note() {
    let mut fixture = selected(between_hands("k5-earlier"), &[2]);
    let history = fixture.history();
    fixture.tap_silently(LEFT, 20);
    assert_eq!(
        timing_of(&fixture, 2).map(|t| t.0),
        Some(frames_of_ms(1100))
    );
    assert_eq!(fixture.history(), history + 20);

    fixture.tap(NONE, LEFT);
    assert_eq!(fixture.history(), history + 20);
    assert_eq!(rows_below_name(&fixture), [R5]);
}

#[test]
fn k5_holding_a_key_against_the_limit_stops_the_history_and_keeps_one_row() {
    let mut fixture = selected(between_hands("k5-held"), &[2]);
    let history = fixture.history();
    fixture.tap(NONE, LEFT);
    for _ in 0..24 {
        fixture.press_arrow(NONE, LEFT, true);
    }
    assert_eq!(fixture.history(), history + 20);
    assert_eq!(rows_below_name(&fixture), [R5]);
    assert_eq!(fixture.label_count(R5), 1);
}

#[test]
fn k5_a_displaced_note_before_the_selection_stops_both_keys() {
    for (label, key) in [("k5-13-before-r", RIGHT), ("k5-13-before-l", LEFT)] {
        let mut fixture = selected(displaced_in_front(label), &[2]);
        let history = fixture.history();
        fixture.tap(NONE, key);
        assert_eq!(fixture.history(), history, "{label}");
        assert_eq!(rows_below_name(&fixture), [R13_BEFORE], "{label}");
    }
}

/// 2 (9530〜9630 ms に置かれる) の後ろに、手の値の位置 (9635) に置けずに 9640 にいる 3 がある場面。 2 は 100 ms で、
/// 3 との間は 10 ms。 2 を選ぶ。
fn displaced_behind(label: &str) -> Fixture {
    let fixture = scene(
        label,
        vec![
            hand(timed(1, 8810, 9235), 8810, 425),
            hand(timed(2, 9330, 9595), 9530, 285),
            hand(timed(3, 9655, 9875), 9635, 235),
            timed(4, 9885, 9915),
        ],
        Some(voiced(&[
            (8810, 9235),
            (9330, 9595),
            (9655, 9875),
            (9885, 9915),
        ])),
    );
    assert_eq!(resolved(&fixture, 2), span(9530, 100), "前提");
    assert_eq!(resolved(&fixture, 3), span(9640, 235), "前提");
    selected(fixture, &[2])
}

/// 1 (9755〜9855 ms) に、手の値 (開始 9650、長さ 105) の 2 (9855〜9955) が続き、5 ms の間の先の伸ばせない 3
/// (9960〜10000) が曲の終わりまで続く場面。 2 の終わりは動けないので、2 はもとの位置にいる。 1 を前へ動かすと 2 も
/// 前へ出るが、長さが 105 ms を超える (5 ms より先) と、もとの位置へ跳んで戻る。 後ろへは動かせない。 1 を選ぶ。
fn jumping_behind(label: &str) -> Fixture {
    let fixture = scene(
        label,
        vec![
            timed(1, 9755, 9855),
            hand(timed(2, 9855, 9955), 9650, 105),
            timed(3, 9960, 10000),
        ],
        Some(voiced(&[(9755, 9955), (9960, 10000)])),
    );
    assert_eq!(resolved(&fixture, 2), span(9855, 100), "前提");
    selected(fixture, &[1])
}

#[test]
fn k5_a_displaced_note_behind_the_selection_stops_the_keys() {
    // ← は、後ろの音符が跳ぶ手前の 5 ms だけ動いて、理由 13 (後ろ)
    let mut jumping = jumping_behind("k5-13-after-l");
    let history = jumping.history();
    jumping.tap(NONE, LEFT);
    assert_eq!(timing_of(&jumping, 1), span(9750, 100));
    assert_eq!(resolved(&jumping, 2), span(9850, 105));
    assert_eq!(jumping.history(), history + 1);
    assert_eq!(rows_below_name(&jumping), [R13_AFTER]);

    // → は、後ろの音符との間が足りないほうが先に当たるので、理由 13 ではなく理由 6 になる
    let mut gap = displaced_behind("k5-6-not-13-after-r");
    let history = gap.history();
    gap.tap(NONE, RIGHT);
    assert_eq!(gap.history(), history);
    assert_eq!(rows_below_name(&gap), [R6]);
}

#[test]
fn k5_the_move_stops_short_of_the_point_where_a_note_behind_jumps() {
    // `app_tests/timing_drag.rs` の `d12_a_displaced_note_behind_that_is_about_to_jump` の場面。 上限は 3359 フレーム
    let fixture = scene(
        "k5-13-jump",
        vec![
            hand(timed(1, 9170, 9420), 9170, 250),
            hand(timed(2, 9425, 9640), 9425, 215),
            hand(timed(3, 9755, 10000), 9510, 395),
        ],
        Some(voiced(&[(9170, 9420), (9425, 9640), (9755, 10000)])),
    );
    let mut fixture = selected(fixture, &[2]);
    let history = fixture.history();
    fixture.tap_silently(RIGHT, 6);
    assert_eq!(timing_of(&fixture, 2), Some((455_280, 10_320)));

    fixture.tap(NONE, RIGHT);
    assert_eq!(timing_of(&fixture, 2), Some((455_759, 10_320)));
    assert_eq!(fixture.history(), history + 7);
    assert_eq!(rows_below_name(&fixture), [R13_AFTER]);

    fixture.tap(NONE, RIGHT);
    assert_eq!(timing_of(&fixture, 2), Some((455_759, 10_320)));
    assert_eq!(fixture.history(), history + 7);
    assert_eq!(rows_below_name(&fixture), [R13_AFTER]);
}

/// 手で決めた伸ばせない 1 (1000〜1040 ms) に、2 (1040〜1340 ms) が続く場面。 2 を選ぶと、← も → も動かせない。
fn after_unstretchable(label: &str) -> Fixture {
    selected(after_rigid_hand(label), &[2])
}

/// 1・11・12・14 は右端のドラッグの理由で、キーでは出ない。 4 はキーでも起きるが、値の位置に置けずにいる最短の音符が
/// 要る。 ここでは確かめず、計画の照合 (vox-core) に任せる。
#[test]
fn k5_each_reason_is_reported_by_the_key_that_hits_it() {
    // (名前, 場面, キー, 理由が出る前に押す回数, 理由が出る回までに増える履歴の数, 理由)
    let cases: Vec<(&str, Fixture, Key, usize, usize, &str)> = vec![
        ("2-right", after_unstretchable("k5-2r"), RIGHT, 0, 0, R2),
        ("2-left", after_unstretchable("k5-2l"), LEFT, 0, 0, R2),
        // 短い 2 の先の 3 は手で決めてあるので、1 が 100 ms まで縮む 300 ms で止まる
        (
            "3",
            selected(short_before_hand("k5-3"), &[1]),
            RIGHT,
            30,
            30,
            R3,
        ),
        ("6", selected(gapped("k5-6"), &[2]), RIGHT, 29, 29, R6),
        (
            "8",
            selected(
                scene(
                    "k5-8",
                    vec![timed(1, 1000, 1040), timed(2, 1100, 1400)],
                    Some(voiced(&[(1000, 1040), (1100, 1400)])),
                ),
                &[2],
            ),
            LEFT,
            5,
            5,
            R8,
        ),
        // 残りの 5 ms だけ動くので、理由の出る回でも履歴が増える
        ("9", selected(lone("k5-9"), &[1]), LEFT, 99, 100, R9),
        (
            "10",
            selected(
                scene(
                    "k5-10",
                    vec![timed(1, 9000, 9300)],
                    Some(voiced(&[(9000, 9300)])),
                ),
                &[1],
            ),
            RIGHT,
            69,
            69,
            R10,
        ),
    ];
    for (label, mut fixture, key, silent, steps, reason) in cases {
        let history = fixture.history();
        fixture.tap_silently(key, silent);
        fixture.tap(NONE, key);
        assert_eq!(fixture.history(), history + steps, "{label}");
        assert_eq!(rows_below_name(&fixture), [reason], "{label}");
    }
}

// ---- K6: 置き換わりと消え方 ----

/// 2 を端まで後ろへ動かして、理由 3 が出ている場面。 履歴は 20 段増えている。
fn at_the_limit(label: &str) -> Fixture {
    let mut fixture = selected(hand_third(label), &[2]);
    for _ in 0..21 {
        fixture.tap(NONE, RIGHT);
    }
    assert_eq!(rows_below_name(&fixture), [R3], "前提");
    fixture
}

#[test]
fn k6_a_move_in_the_other_direction_removes_the_reason() {
    let mut fixture = at_the_limit("k6-back");
    fixture.tap(NONE, LEFT);
    assert_eq!(timing_of(&fixture, 2), span(1490, 300));
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn k6_the_next_key_replaces_the_reason() {
    let mut fixture = jumping_behind("k6-replace");
    fixture.tap(NONE, RIGHT);
    assert_eq!(rows_below_name(&fixture), [R3]);
    fixture.tap(NONE, LEFT);
    assert_eq!(rows_below_name(&fixture), [R13_AFTER]);
}

#[test]
fn k6_undo_a_click_and_escape_remove_the_reason() {
    let mut undo = at_the_limit("k6-undo");
    undo.ctrl_z();
    assert_eq!(rows_below_name(&undo), [""; 0], "元に戻す");

    let mut click = at_the_limit("k6-click");
    click.click_note(115.0, NONE);
    assert_eq!(click.selected_note_ids(), ids(&[1]), "前提");
    assert_eq!(rows_below_name(&click), [""; 0], "別の音符のクリック");

    let mut escape = at_the_limit("k6-escape");
    escape.harness.key_press(Key::Escape);
    escape.harness.run();
    assert_eq!(escape.selected_note_ids(), ids(&[]), "前提");
    assert_eq!(rows_below_name(&escape), [""; 0], "Esc");
}

#[test]
fn k6_selecting_another_track_removes_the_reason() {
    let mut fixture = after_unstretchable("k6-track");
    let path = fixture
        .tmp
        .write("cover2.wav", &wav_pcm16(1, RATE, &[1000; 4800]));
    fixture.load(&path);
    fixture.select_notes_of(0, &[2]);
    fixture.tap(NONE, RIGHT);
    assert_eq!(rows_below_name(&fixture), [R2], "前提");
    fixture.click_row(1);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn k6_the_reason_stays_over_later_frames_after_the_move_that_raised_it() {
    let mut fixture = one_frame_short("k6-stays");
    fixture.tap(NONE, RIGHT);
    for frame in 0..5 {
        fixture.harness.step();
        assert_eq!(rows_below_name(&fixture), [R3], "{frame}");
    }
}

#[test]
fn k6_a_removed_reason_does_not_come_back_with_the_same_version() {
    let mut fixture = at_the_limit("k6-redo");
    let version = Arc::clone(fixture.session().document());
    fixture.ctrl_z();
    assert_eq!(rows_below_name(&fixture), [""; 0], "前提");
    fixture.harness.key_press_modifiers(CTRL, Key::Y);
    fixture.harness.run();
    assert!(
        Arc::ptr_eq(&version, fixture.session().document()),
        "前提: 同じ版に戻る"
    );
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn k6_a_change_of_the_anchor_alone_keeps_the_reason() {
    let fixture = scene(
        "k6-anchor",
        vec![
            hand(timed(1, 1000, 1040), 1000, 40),
            timed(2, 1040, 1340),
            timed(3, 1340, 1640),
        ],
        Some(voiced(&[(1000, 1640)])),
    );
    let mut fixture = selected(fixture, &[2, 3]);
    fixture.tap(NONE, RIGHT);
    assert_eq!(rows_below_name(&fixture), [R2], "前提");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|selection| {
        selection.select_notes(track, [NoteId(2), NoteId(3)], NoteId(3));
    });
    assert_eq!(fixture.anchor(), Some(NoteId(3)), "前提");
    assert_eq!(rows_below_name(&fixture), [R2]);
}

// ---- K6: 行の位置 ----

#[test]
fn k6_the_reason_row_is_right_below_the_project_name_and_the_cancel_button_stays() {
    let (hook, stops) = stopping_hook();
    let mut fixture = Fixture::with_config("k6-row", move |config, _| {
        config.observer_hook = Some(hook);
    });
    fixture.stops = stops;
    let path = fixture
        .tmp
        .write("cover.wav", &wav_pcm16(1, RATE, &vec![1000; 480_000]));
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.stop(0).release();
    fixture.wait_jobs_and_reopen();
    fixture.install_analysis(
        vec![hand(timed(1, 1000, 1040), 1000, 40), timed(2, 1040, 1340)],
        Some(voiced(&[(1000, 1340)])),
    );
    fixture.select_notes_of(0, &[2]);
    let path = fixture.tmp.write("karaoke.wav", &l1_wav());
    fixture.start_load("カラオケ音源", &path);
    fixture.stop(1).wait_arrived();
    fixture.harness.run_steps(3);
    let cancel = fixture.harness.get_by_label("キャンセル").rect();

    fixture.tap(NONE, RIGHT);
    fixture.harness.run_steps(3);
    let rows = rows_below_name(&fixture);
    assert_eq!(rows.first().map(String::as_str), Some(R2), "{rows:?}");
    assert!(
        rows.get(1).is_some_and(|row| row.starts_with("読み込み中")),
        "理由の行の下にジョブの行: {rows:?}"
    );
    assert_eq!(fixture.harness.get_by_label("キャンセル").rect(), cancel);
    fixture.stop(1).release();
}

#[test]
fn k6_the_reason_row_does_not_move_the_vertical_position_of_the_vocal_editor() {
    let mut fixture = after_unstretchable("k6-centering");
    let name_only = fixture.status_height();
    let baseline = fixture.recenter();
    fixture.tap(NONE, RIGHT);
    assert_eq!(rows_below_name(&fixture), [R2], "前提");
    assert!(fixture.status_height() > name_only, "前提: 行が増える");
    let with_reason = fixture.recenter();
    assert!(
        (with_reason - baseline).abs() <= 0.0625,
        "縦の表示位置 {baseline} が {with_reason} になった"
    );
}
