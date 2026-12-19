//! 音符の選択の状態と操作のテスト (feature doc f051 の `### SelectionState`、`### 音符の選択の操作`、検証項目 NS1〜NS5・
//! NS8〜NS12)。 キーと「編集」メニュー (`### キーと「編集」メニュー`、NS6・NS7、NS5 の Esc) も、ここで確かめる。
//!
//! 期待値は feature doc の表の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、10 秒の歌ってみた
//! ボーカル、音符 A (識別子 1) と B (識別子 2))。 音符の位置は右の領域の左上から測った px で書く
//! (A は x 100〜200・y 33.5〜49.5、B は x 300〜350・y 14.5〜30.5)。 選ぶ操作は、修飾キーつきのイベントを
//! 直接入れて行う。 状態を置くだけのテストは `VoxApp::note_selection_mut` で選んでいる音符を置く。

use std::collections::BTreeSet;
use std::sync::Arc;

use egui::epaint::RectShape;
use egui::{Event, Key, Rect, Shape, Stroke, StrokeKind};
use vox_core::{NoteId, TrackId};

use super::vocal_editor::{
    NOTE_OUTLINE, RATE, near, note, note_a, note_b, note_fill, note_rects, outline_of, rect_near,
    weak_note_fill,
};
use super::*;
use crate::interaction::TimeSelection;

pub(super) fn ids(values: &[u64]) -> BTreeSet<NoteId> {
    values.iter().copied().map(NoteId).collect()
}

impl Fixture {
    /// 選んでいる音符の識別子。
    pub(super) fn selected_note_ids(&self) -> BTreeSet<NoteId> {
        self.app().selection_state().notes.ids().clone()
    }

    /// 起点の音符。
    pub(super) fn anchor(&self) -> Option<NoteId> {
        self.app().selection_state().notes.anchor()
    }

    /// 修飾キー `mods` を押したまま `pos` を押す (1 フレーム)。
    pub(super) fn press_with(&mut self, pos: Pos2, mods: Modifiers) {
        self.frame_with(vec![
            pointer_moved(pos),
            primary_button_with(pos, true, mods),
        ]);
    }

    /// ポインターを `pos` へ動かす (1 フレーム)。
    pub(super) fn move_to(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos)]);
    }

    /// `pos` で離す (1 フレーム)。 離すときの修飾キーは、押したときとは別に `mods` で指定する。
    pub(super) fn release_with(&mut self, pos: Pos2, mods: Modifiers) {
        self.frame_with(vec![
            pointer_moved(pos),
            primary_button_with(pos, false, mods),
        ]);
    }

    /// 修飾キー `mods` を押したまま `pos` をクリックする (押して離す。 動かさない)。
    pub(super) fn click_with(&mut self, pos: Pos2, mods: Modifiers) {
        self.press_with(pos, mods);
        self.release_with(pos, mods);
        self.harness.run();
    }

    /// 修飾キー `mods` を押したまま `from` から `to` へドラッグして離す。
    fn drag_with(&mut self, from: Pos2, to: Pos2, mods: Modifiers) {
        self.press_with(from, mods);
        self.move_to(to);
        self.release_with(to, mods);
        self.harness.run();
    }

    /// 範囲の四角 (塗りが選択色の alpha 40) の `(切る範囲, 四角)`。
    pub(super) fn band_shapes(&self) -> Vec<(Rect, RectShape)> {
        fn collect(shape: &Shape, clip: Rect, out: &mut Vec<(Rect, RectShape)>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|inner| collect(inner, clip, out)),
                Shape::Rect(rect) if rect.fill == band_fill() => out.push((clip, rect.clone())),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &self.harness.output().shapes {
            collect(&clipped.shape, clipped.clip_rect, &mut out);
        }
        out
    }

    /// 修飾キー `mods` つきの `key` の押下を、1 つのフレームに入れて処理させる。 そのフレームの処理のあとにも、
    /// その押下が入力に残っているか (アプリも部品も消費しなかったか) を返す。 そのあと、落ち着くまで描く。
    pub(super) fn press_key_in_one_frame(&mut self, mods: Modifiers, key: Key) -> bool {
        self.frame_with(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: mods,
        }]);
        let remains = self.harness.ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(event, Event::Key { key: pressed, pressed: true, .. } if *pressed == key)
            })
        });
        self.harness.run();
        remains
    }

    /// 選んでいる音符を、画面の操作を通さずに置いて、1 フレーム描く。
    pub(super) fn set_note_selection(
        &mut self,
        set: impl FnOnce(&mut crate::selection::NoteSelection),
    ) {
        set(self.harness.state_mut().note_selection_mut());
        self.harness.run();
    }
}

// ---- NS10: 3 つの選択が 1 つの値から読める ----

#[test]
fn ns10_the_three_selections_are_read_from_one_selection_state() {
    let mut fixture = Fixture::vocal_fixture("ns10");
    let track = fixture.track_id(0);
    fixture.click_row(0);
    let (from, to) = (fixture.ruler_pos(25.0), fixture.ruler_pos(50.0));
    fixture.drag(from, to);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(1));
        notes.toggle(track, NoteId(2));
    });

    let state = fixture.app().selection_state();
    assert_eq!(state.track, Some(TrackId(1)));
    assert_eq!(
        state.time,
        Some(TimeSelection {
            start_sec: Seconds(0.25),
            end_sec: Seconds(0.5),
        })
    );
    assert_eq!(state.notes.target(), Some(TrackId(1)));
    assert_eq!(state.notes.ids(), &ids(&[1, 2]));
    assert_eq!(state.notes.anchor(), Some(NoteId(2)));
    // 既存の読み出し口も、同じ値を返す
    assert_eq!(fixture.app().selected_track(), Some(TrackId(1)));
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.25), Seconds(0.5)))
    );
}

// ---- NS11: 表示対象の変更と Undo ----

#[test]
fn ns11_changing_the_target_clears_and_undo_drops_missing_ids() {
    // 歌ってみたボーカルが 2 つ。 どちらにも識別子 1・2 の音符がある
    let mut fixture = Fixture::vocal_fixture("ns11");
    fixture.load_wav("cover2.wav", RATE, RATE as usize * 10);
    fixture.install_analysis_on(1, vec![note_a(), note_b()], None);

    fixture.click_row(0);
    let first = must_track(&fixture);
    fixture.set_note_selection(|notes| {
        notes.select_only(first, NoteId(1));
        notes.toggle(first, NoteId(2));
    });
    assert_eq!(fixture.app().selection_state().notes.target(), Some(first));
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));

    // 表示対象を変えると、同じ識別子の音符が相手にあっても、空になり起点もなくなる
    fixture.click_row(1);
    let second = must_track(&fixture);
    assert_ne!(first, second);
    assert_eq!(fixture.app().selection_state().notes.target(), Some(second));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);
}

#[test]
fn ns11_b_undo_to_a_version_without_the_note_drops_its_id_and_an_anchor_on_it() {
    // 1 つ目の版: 音符 1・2。 2 つ目の版: 音符 1・2・3
    let mut fixture = Fixture::vocal_fixture("ns11b");
    fixture.install_analysis(
        vec![note_a(), note_b(), note(3, 192_000, 24_000, 6200.0, 1.0)],
        None,
    );
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(1));
        notes.toggle(track, NoteId(2));
        notes.toggle(track, NoteId(3));
    });
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    assert_eq!(fixture.anchor(), Some(NoteId(3)));

    // 音符 3 がない版に戻る: 識別子 3 と、その音符だった起点が外れ、残る 1・2 の選択は保たれる
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), None);

    // やり直しても、外れた音符は選び直されない
    assert!(fixture.session_mut().redo());
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), None);
}

#[test]
fn ns11_c_undo_keeps_an_anchor_that_is_still_in_the_version() {
    let mut fixture = Fixture::vocal_fixture("ns11c");
    fixture.install_analysis(
        vec![note_a(), note_b(), note(3, 192_000, 24_000, 6200.0, 1.0)],
        None,
    );
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(3));
        notes.toggle(track, NoteId(2));
        notes.toggle(track, NoteId(1));
    });
    assert_eq!(fixture.anchor(), Some(NoteId(1)));

    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
}

#[test]
fn ns11_d_removing_the_target_track_empties_the_selection() {
    let mut fixture = Fixture::vocal_fixture("ns11d");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    fixture
        .session_mut()
        .apply(vox_core::Command::RemoveTrack { track });
    fixture.harness.run();
    assert_eq!(fixture.app().selection_state().notes.target(), None);
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);
    // トラックが戻っても、選択は戻らない
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
}

/// 今選んでいるトラック。
fn must_track(fixture: &Fixture) -> TrackId {
    fixture
        .app()
        .selected_track()
        .expect("トラック一覧でトラックを選んでいる")
}

// ---- NS12: 新規・開く・復旧 ----

#[test]
fn ns12_new_open_and_recover_clear_the_note_selection() {
    let mut fixture = Fixture::vocal_fixture("ns12");
    let track = fixture.track_id(0);
    let saved = fixture.save_as("ns12");

    // 開く: 開いた後のドキュメントにも、同じトラック識別子 (1) と同じ音符の識別子 (1・2) がある。 それでも空になる
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(1));
        notes.toggle(track, NoteId(2));
    });
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    fixture.dialog.push_folder(Some(saved));
    fixture.file_item("開く…");
    fixture.wait_jobs_and_reopen();
    let opened = fixture.session().document().tracks()[0]
        .analysis
        .as_ref()
        .map(|analysis| analysis.phrases.len());
    assert_eq!(opened, Some(2), "開いたドキュメントに音符が 2 つある");
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);

    // 新規プロジェクト
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);
    assert_eq!(fixture.app().selection_state().notes.target(), None);
}

// ---- 選ぶ操作の共通 ----

/// 選んだ音符の輪郭の色 (`#5BB8FF`)。
const SELECTED: Color32 = Color32::from_rgb(0x5B, 0xB8, 0xFF);

/// 範囲の四角の塗り (選択色の alpha 40)。
fn band_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0x5B, 0xB8, 0xFF, 40)
}

/// 音符 C (識別子 3): 5.0〜5.5 秒 (x 500〜550)、A と同じ高さ (y 33.5〜49.5)。
pub(super) fn note_c() -> vox_core::Note {
    note(3, 240_000, 24_000, 6000.0, 1.0)
}

/// 共通の場面に音符 C を足した場面 (A・B・C は識別子 1・2・3、元音源時刻の順)。
pub(super) fn three_notes_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(vec![note_a(), note_b(), note_c()], None);
    fixture
}

/// 右の領域の位置 (x, y) の対。
pub(super) fn at(fixture: &Fixture, x: f32, y: f32) -> Pos2 {
    fixture.vocal_pos(x, y)
}

// ---- NS1: クリックで 1 つだけ選ぶ ----

#[test]
fn ns1_clicking_a_note_body_selects_only_it() {
    let mut fixture = Fixture::vocal_fixture("ns1");
    // 本体 (A: x 100〜200、y 33.5〜49.5) の中心。 1 つ選び、起点になる
    let pos = at(&fixture, 150.0, 41.5);
    fixture.click_with(pos, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
    assert_eq!(
        fixture.app().selection_state().notes.target(),
        Some(TrackId(1))
    );
}

#[test]
fn ns1_the_edges_of_the_body_are_inclusive_and_one_pixel_outside_is_empty() {
    let mut fixture = Fixture::vocal_fixture("ns1-edges");
    // 端の 1 px 内側は A を選び、1 px 外側は何も選ばない (B を選んだ状態から空になる)。 左右と上下のそれぞれ
    let cases: [(f32, f32, &[u64]); 8] = [
        (101.0, 41.5, &[1]),
        (99.0, 41.5, &[]),
        (199.0, 41.5, &[1]),
        (201.0, 41.5, &[]),
        (150.0, 34.5, &[1]),
        (150.0, 32.5, &[]),
        (150.0, 48.5, &[1]),
        (150.0, 50.5, &[]),
    ];
    for (x, y, expected) in cases {
        let track = fixture.track_id(0);
        fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
        let pos = at(&fixture, x, y);
        fixture.click_with(pos, NONE);
        assert_eq!(fixture.selected_note_ids(), ids(expected), "({x}, {y})");
    }
}

#[test]
fn ns1_a_click_replaces_a_selection_of_two_notes_with_one() {
    let mut fixture = Fixture::vocal_fixture("ns1-two");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(1));
        notes.toggle(track, NoteId(2));
    });
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    // B (x 300〜350、y 14.5〜30.5) を押すと、B だけになる
    let pos = at(&fixture, 325.0, 22.5);
    fixture.click_with(pos, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));
}

// ---- NS2: Ctrl+クリック ----

#[test]
fn ns2_ctrl_click_toggles_and_sets_the_anchor() {
    let mut fixture = Fixture::vocal_fixture("ns2");
    let (a, b) = (at(&fixture, 150.0, 41.5), at(&fixture, 325.0, 22.5));
    // 選んでいない A を加える
    fixture.click_with(a, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
    // 選んでいない B も加わり、起点は B
    fixture.click_with(b, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));
    // 選んでいる A を外す。 外しても、起点は A になる
    fixture.click_with(a, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
}

// ---- NS3: Shift+クリック ----

#[test]
fn ns3_shift_click_selects_the_range_from_the_anchor() {
    let mut fixture = three_notes_fixture("ns3");
    let a = at(&fixture, 150.0, 41.5);
    let b = at(&fixture, 325.0, 22.5);
    let c = at(&fixture, 525.0, 41.5);
    // 起点 A から C へ: A・B・C。 起点は変わらない
    fixture.click_with(a, NONE);
    fixture.click_with(c, SHIFT);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
    // 起点 C から A へ (起点より前): A・B・C。 ほかの選択は外れる (起点 C から B へは B・C だけ)
    fixture.click_with(c, NONE);
    fixture.click_with(a, SHIFT);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    assert_eq!(fixture.anchor(), Some(NoteId(3)));
    fixture.click_with(b, SHIFT);
    assert_eq!(fixture.selected_note_ids(), ids(&[2, 3]));
    assert_eq!(fixture.anchor(), Some(NoteId(3)));
}

#[test]
fn ns3_shift_click_without_an_anchor_is_the_same_as_a_click() {
    let mut fixture = three_notes_fixture("ns3-no-anchor");
    let (a, b) = (at(&fixture, 150.0, 41.5), at(&fixture, 325.0, 22.5));
    assert_eq!(fixture.anchor(), None);
    fixture.click_with(b, SHIFT);
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));
    // 空いた場所のクリックで起点がなくなった後も、クリックと同じ
    let empty = at(&fixture, 20.0, 5.0);
    fixture.click_with(empty, NONE);
    assert_eq!(fixture.anchor(), None);
    fixture.click_with(a, SHIFT);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
}

// ---- NS4: 範囲のドラッグ ----

/// 右の領域の `from` から `to` へドラッグしたあとで、A (識別子 1) が選ばれているか。 ドラッグの前に B だけを選ぶ。
fn drag_selects_a(fixture: &mut Fixture, from: (f32, f32), to: (f32, f32)) -> bool {
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    let (from, to) = (at(fixture, from.0, from.1), at(fixture, to.0, to.1));
    fixture.drag_with(from, to, NONE);
    let selected = fixture.selected_note_ids();
    assert!(
        selected == ids(&[1]) || selected == ids(&[]),
        "{selected:?}: 置き換えで B は残らない"
    );
    selected == ids(&[1])
}

#[test]
fn ns4_dragging_a_rectangle_selects_touching_notes() {
    let mut fixture = Fixture::vocal_fixture("ns4");
    assert!(fixture.vocal_area().height() > 100.0, "領域は十分に高い");
    // 左の辺 (x = 100): 四角の右端が 100 (接する)・101 (1 px かかる) は選び、99 (1 px 離れる) は選ばない
    for (right, expected) in [(100.0, true), (101.0, true), (99.0, false)] {
        assert_eq!(
            drag_selects_a(&mut fixture, (50.0, 40.0), (right, 45.0)),
            expected,
            "右端 {right}"
        );
    }
    // 右の辺 (x = 200)
    for (left, expected) in [(200.0, true), (199.0, true), (201.0, false)] {
        assert_eq!(
            drag_selects_a(&mut fixture, (250.0, 40.0), (left, 45.0)),
            expected,
            "左端 {left}"
        );
    }
    // 上の辺 (y = 33.5): 四角の下端が 33.5 (接する)・34.5 (1 px かかる) は選び、32.5 は選ばない
    for (bottom, expected) in [(33.5, true), (34.5, true), (32.5, false)] {
        assert_eq!(
            drag_selects_a(&mut fixture, (120.0, 5.0), (150.0, bottom)),
            expected,
            "下端 {bottom}"
        );
    }
    // 下の辺 (y = 49.5)
    for (top, expected) in [(49.5, true), (48.5, true), (50.5, false)] {
        assert_eq!(
            drag_selects_a(&mut fixture, (120.0, 80.0), (150.0, top)),
            expected,
            "上端 {top}"
        );
    }
}

#[test]
fn ns4_a_rectangle_covering_the_whole_body_and_one_covering_part_select_it() {
    let mut fixture = three_notes_fixture("ns4-cover");
    // A をすべて含む四角 (B・C は離れている)
    assert!(drag_selects_a(&mut fixture, (80.0, 20.0), (220.0, 60.0)));
    // 一部だけを含む四角 (A の右の半分)
    assert!(drag_selects_a(&mut fixture, (150.0, 20.0), (260.0, 60.0)));
    // 3 つにまたがる四角は、すべてを選ぶ
    fixture.drag_with(at(&fixture, 50.0, 5.0), at(&fixture, 600.0, 70.0), NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
}

#[test]
fn ns4_the_modifiers_decide_between_replacing_and_adding() {
    let mut fixture = Fixture::vocal_fixture("ns4-mods");
    let track = fixture.track_id(0);
    // A を含む四角。 ドラッグの前に B を選び (起点も B)、修飾キーごとの結果を見る
    let cases = [
        (NONE, ids(&[1])),
        (SHIFT, ids(&[1])),
        (ALT, ids(&[1])),
        (ALT_SHIFT, ids(&[1])),
        (CTRL, ids(&[1, 2])),
        (CTRL_SHIFT, ids(&[1, 2])),
        (CTRL_ALT, ids(&[1, 2])),
    ];
    for (mods, expected) in cases {
        fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
        let (from, to) = (at(&fixture, 80.0, 20.0), at(&fixture, 220.0, 60.0));
        fixture.drag_with(from, to, mods);
        assert_eq!(fixture.selected_note_ids(), expected, "{mods:?}");
        // 起点は変えない
        assert_eq!(fixture.anchor(), Some(NoteId(2)), "{mods:?}");
    }
}

#[test]
fn ns4_the_modifiers_are_read_when_pressed_not_when_released() {
    let mut fixture = Fixture::vocal_fixture("ns4-press-mods");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    // Ctrl を押して押し、離すときは何も押さない: 加える
    let (from, to) = (at(&fixture, 80.0, 20.0), at(&fixture, 220.0, 60.0));
    fixture.press_with(from, CTRL);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    // 何も押さずに押し、離すときに Ctrl: 置き換える
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    fixture.press_with(from, NONE);
    fixture.move_to(to);
    fixture.release_with(to, CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

#[test]
fn ns4_the_rectangle_is_painted_while_dragging_and_cut_at_the_area() {
    let mut fixture = Fixture::vocal_fixture("ns4-band");
    let area = fixture.vocal_area();
    let from = at(&fixture, 120.0, 5.0);
    fixture.press_with(from, NONE);
    // 押しただけでは、四角はない
    assert!(fixture.band_shapes().is_empty());
    // 動かすと、押した点と今の点を対角にする四角が、1 px の選択色の輪郭と alpha 40 の塗りで描かれる
    let to = at(&fixture, 260.0, 60.0);
    fixture.move_to(to);
    let bands = fixture.band_shapes();
    assert_eq!(bands.len(), 1);
    let (clip, band) = &bands[0];
    assert!(
        rect_near(band.rect, Rect::from_two_pos(from, to)),
        "{:?}",
        band.rect
    );
    assert_eq!(band.stroke, Stroke::new(1.0, SELECTED));
    assert_eq!(band.stroke_kind, StrokeKind::Inside);
    assert_eq!(band.fill, band_fill());
    assert_eq!(*clip, area, "領域で切って描く");
    // 左上へ動かしても、対角の四角になる
    let to_left_up = at(&fixture, 60.0, 2.0);
    fixture.move_to(to_left_up);
    let bands = fixture.band_shapes();
    assert_eq!(bands.len(), 1);
    assert!(rect_near(
        bands[0].1.rect,
        Rect::from_two_pos(from, to_left_up)
    ));
    // 離すと消える
    fixture.release_with(to_left_up, NONE);
    fixture.harness.run();
    assert!(fixture.band_shapes().is_empty());
}

#[test]
fn ns4_the_drag_continues_outside_the_area_and_the_rectangle_is_cut_there() {
    let mut fixture = Fixture::vocal_fixture("ns4-outside");
    let area = fixture.vocal_area();
    // A の上で左へ、領域の左の外 (左の列を越えて) まで動かす。 押した点は空いた場所 (A の上の端より上)
    let from = at(&fixture, 150.0, 10.0);
    fixture.press_with(from, NONE);
    let outside = Pos2::new(area.left() - 30.0, area.top() + 40.0);
    fixture.move_to(outside);
    let bands = fixture.band_shapes();
    assert_eq!(bands.len(), 1, "領域の外へ出ても四角を描く");
    assert!(rect_near(
        bands[0].1.rect,
        Rect::from_two_pos(from, outside)
    ));
    assert_eq!(bands[0].0, area, "四角は領域の端で切る");
    fixture.release_with(outside, NONE);
    fixture.harness.run();
    // 四角 (x −30〜150 の領域の左) は A (x 100〜200) にかかる
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    // 領域の下の外 (下段の下) まで動かしても、続く
    let from = at(&fixture, 320.0, 5.0);
    fixture.press_with(from, NONE);
    let below = Pos2::new(area.left() + 330.0, area.bottom() + 20.0);
    fixture.move_to(below);
    assert_eq!(fixture.band_shapes().len(), 1);
    fixture.release_with(below, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));
}

#[test]
fn ns4_a_press_anywhere_cancels_a_drag_whose_release_was_lost() {
    let mut fixture = Fixture::vocal_fixture("ns4-lost-release");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    // 空いた場所を押し、離すイベントが届かない
    let from = at(&fixture, 80.0, 20.0);
    fixture.press_with(from, NONE);
    // 右の領域の外 (左の列) を押すと、残っていた押下は取り消される
    let keys = must(
        fixture.app().layout().vocal_editor_keys,
        "vocal_editor_keys",
    );
    fixture.press_with(keys.center(), NONE);
    // そのあとに右の領域へ動かしても、古い押した点からの四角は描かれず、離しても選択は変わらない
    let to = at(&fixture, 220.0, 60.0);
    fixture.move_to(to);
    assert!(fixture.band_shapes().is_empty());
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));
}

// ---- NS5: 空いた場所のクリックと閾値 ----

#[test]
fn ns5_an_empty_click_clears_and_modified_empty_clicks_change_nothing() {
    let mut fixture = Fixture::vocal_fixture("ns5");
    let track = fixture.track_id(0);
    let empty = at(&fixture, 20.0, 5.0);
    let select_both = |fixture: &mut Fixture| {
        fixture.set_note_selection(|notes| {
            notes.select_only(track, NoteId(1));
            notes.toggle(track, NoteId(2));
        });
    };
    // Ctrl・Shift・Ctrl+Shift のクリックでは変わらない (起点も)
    for mods in [CTRL, SHIFT, CTRL_SHIFT, ALT] {
        select_both(&mut fixture);
        fixture.click_with(empty, mods);
        assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]), "{mods:?}");
        assert_eq!(fixture.anchor(), Some(NoteId(2)), "{mods:?}");
    }
    // 修飾キーなしのクリックで空になり、起点もなくなる
    select_both(&mut fixture);
    fixture.click_with(empty, NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);
}

#[test]
fn ns5_three_pixels_is_a_click_and_four_pixels_is_a_drag() {
    let mut fixture = Fixture::vocal_fixture("ns5-threshold");
    let track = fixture.track_id(0);
    let from = at(&fixture, 20.0, 5.0);
    // 水平と垂直のそれぞれ。 3 px はクリック (空にし、起点もなくす・四角は描かない)、
    // 4 px はドラッグ (四角を描き、音符がなくても起点は変えない)
    for (dx, dy) in [(3.0, 0.0), (0.0, 3.0), (4.0, 0.0), (0.0, 4.0)] {
        let is_drag = dx + dy >= 4.0;
        fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
        fixture.press_with(from, NONE);
        fixture.move_to(Pos2::new(from.x + dx, from.y + dy));
        assert_eq!(
            fixture.band_shapes().len(),
            usize::from(is_drag),
            "({dx}, {dy}) の動きの四角"
        );
        fixture.release_with(Pos2::new(from.x + dx, from.y + dy), NONE);
        fixture.harness.run();
        assert_eq!(fixture.selected_note_ids(), ids(&[]), "({dx}, {dy})");
        assert_eq!(
            fixture.anchor(),
            if is_drag { Some(NoteId(2)) } else { None },
            "({dx}, {dy}) の起点"
        );
    }
}

// ---- NS5 (Esc)・NS6 (Ctrl+A)・NS7 (「編集」メニュー) ----

/// 識別子 1 と 2 を選び、起点を 2 にする。
fn select_a_and_b(fixture: &mut Fixture) {
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(1));
        notes.toggle(track, NoteId(2));
    });
}

#[test]
fn ns5_escape_clears_the_note_selection() {
    let mut fixture = Fixture::vocal_fixture("ns5-esc");
    select_a_and_b(&mut fixture);
    assert_eq!(fixture.anchor(), Some(NoteId(2)));
    // 修飾キーつきの Esc は、完全一致ではないので効かず、キーも残る
    for mods in [CTRL, SHIFT, ALT, CTRL_SHIFT] {
        assert!(
            fixture.press_key_in_one_frame(mods, Key::Escape),
            "{mods:?}"
        );
        assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]), "{mods:?}");
        assert_eq!(fixture.anchor(), Some(NoteId(2)), "{mods:?}");
    }
    // 修飾キーなしの Esc: 空になり、起点もなくなる。 表示対象は変わらない。 キーは消費される
    assert!(!fixture.press_key_in_one_frame(NONE, Key::Escape));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);
    assert_eq!(
        fixture.app().selection_state().notes.target(),
        Some(TrackId(1))
    );
}

#[test]
fn ns5_escape_is_not_consumed_in_text_edit_mixer_or_without_target() {
    // 文字の入力欄にフォーカスがあるとき
    let mut fixture = Fixture::vocal_fixture("ns5-esc-text");
    select_a_and_b(&mut fixture);
    fixture.show_detail();
    fixture.click_row(0);
    fixture.focus_field("名前");
    fixture.press_key_in_one_frame(NONE, Key::Escape);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));

    // 下段がミキサーのタブのとき
    let mut fixture = Fixture::vocal_fixture("ns5-esc-mixer");
    select_a_and_b(&mut fixture);
    fixture.click_button("ミキサー");
    assert!(fixture.press_key_in_one_frame(NONE, Key::Escape));
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));

    // 表示対象がないとき
    let mut fixture = Fixture::new("ns5-esc-none");
    assert!(fixture.press_key_in_one_frame(NONE, Key::Escape));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
}

#[test]
fn ns5_escape_closes_an_open_menu_and_keeps_the_note_selection() {
    let mut fixture = Fixture::vocal_fixture("ns5-esc-menu");
    select_a_and_b(&mut fixture);
    let closed = fixture.menu_count();
    fixture.click_menu("編集");
    assert!(fixture.menu_count() > closed, "メニューが開いている");
    // 開いているメニューの Esc は、メニューを閉じるだけで、音符の選択は変えない
    fixture.press_key_in_one_frame(NONE, Key::Escape);
    assert_eq!(fixture.menu_count(), closed, "メニューが閉じた");
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));
    // 閉じたあとの Esc は、選択を解除する
    fixture.press_key_in_one_frame(NONE, Key::Escape);
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
}

/// 音符 B (識別子 2) を無音化したもの。
fn muted_note_b() -> vox_core::Note {
    let mut note = note_b();
    note.muted = true;
    note
}

#[test]
fn ns6_ctrl_a_selects_every_note_including_muted_ones() {
    let mut fixture = Fixture::vocal_fixture("ns6");
    fixture.install_analysis(vec![note_a(), muted_note_b(), note_c()], None);
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    // 完全一致ではない Ctrl+Shift+A・Ctrl+Alt+A・Shift+A・A は効かず、キーも残る
    for mods in [CTRL_SHIFT, CTRL_ALT, SHIFT, NONE] {
        assert!(fixture.press_key_in_one_frame(mods, Key::A), "{mods:?}");
        assert_eq!(fixture.selected_note_ids(), ids(&[2]), "{mods:?}");
    }
    // Ctrl+A: 無音化した音符 (識別子 2) を含む 3 つすべて。 起点は変わらず、キーは消費される
    assert!(!fixture.press_key_in_one_frame(CTRL, Key::A));
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));
    assert_eq!(
        fixture.app().selection_state().notes.target(),
        Some(TrackId(1))
    );
}

#[test]
fn ns6_ctrl_a_is_not_consumed_in_text_edit_mixer_or_without_target() {
    // 文字の入力欄にフォーカスがあるとき (入力欄が自分のために Ctrl+A を使う。 選択は変わらない)
    let mut fixture = three_notes_fixture("ns6-text");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    fixture.show_detail();
    fixture.click_row(0);
    fixture.focus_field("名前");
    fixture.press_key_in_one_frame(CTRL, Key::A);
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));
    assert_eq!(fixture.anchor(), Some(NoteId(2)));

    // 下段がミキサーのタブのとき
    let mut fixture = three_notes_fixture("ns6-mixer");
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    fixture.click_button("ミキサー");
    assert!(fixture.press_key_in_one_frame(CTRL, Key::A));
    assert_eq!(fixture.selected_note_ids(), ids(&[2]));

    // 表示対象がないとき
    let mut fixture = Fixture::new("ns6-none");
    assert!(fixture.press_key_in_one_frame(CTRL, Key::A));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.app().selection_state().notes.target(), None);
}

#[test]
fn ns7_select_all_notes_menu_item() {
    const ITEM: &str = "すべての音符を選択";
    let mut fixture = Fixture::vocal_fixture_without_analysis("ns7");
    // 音符が 0 個 (解析結果がない・フレーズがない) では無効
    for analysis_notes in [None, Some(vec![])] {
        if let Some(notes) = analysis_notes {
            fixture.install_analysis(notes, None);
        }
        fixture.click_menu("編集");
        assert!(fixture.item_disabled(ITEM));
        fixture.click_menu("編集");
    }
    // 1 個で有効。 `Ctrl+A` の表記を持つ。 ほかの音符の 3 つの項目は無効のまま
    fixture.install_analysis(vec![note_a()], None);
    fixture.click_menu("編集");
    assert!(!fixture.item_disabled(ITEM));
    let rect = must(fixture.menu_item(ITEM).map(|node| node.rect()), ITEM);
    assert!(
        fixture
            .painted_texts_in(rect)
            .contains(&"Ctrl+A".to_string()),
        "項目の行に Ctrl+A の表記がある"
    );
    for other in ["音符を分割", "音符を結合", "音符を無音化"] {
        assert!(fixture.item_disabled(other), "{other}");
    }
    fixture.click_menu("編集");

    // 押すと Ctrl+A と同じ結果 (選んでいる音符・起点・表示対象) になる
    fixture.install_analysis(vec![note_a(), note_b()], None);
    let track = fixture.track_id(0);
    let state = |fixture: &Fixture| {
        let notes = &fixture.app().selection_state().notes;
        (notes.ids().clone(), notes.anchor(), notes.target())
    };
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    fixture.edit_menu(ITEM);
    let by_menu = state(&fixture);
    assert_eq!(
        by_menu,
        (ids(&[1, 2]), Some(NoteId(1)), Some(TrackId(1))),
        "メニューの結果"
    );
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    assert!(!fixture.press_key_in_one_frame(CTRL, Key::A));
    assert_eq!(state(&fixture), by_menu, "Ctrl+A の結果");
}

// ---- NS8: 版も履歴も変えない ----

#[test]
fn ns8_selection_changes_neither_the_version_nor_the_history() {
    let mut fixture = three_notes_fixture("ns8");
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    let can_undo = fixture.session().can_undo();
    let (a, b, c) = (
        at(&fixture, 150.0, 41.5),
        at(&fixture, 325.0, 22.5),
        at(&fixture, 525.0, 41.5),
    );
    let empty = at(&fixture, 20.0, 5.0);
    fixture.click_with(a, NONE);
    fixture.click_with(b, CTRL);
    fixture.click_with(c, SHIFT);
    fixture.click_with(empty, CTRL);
    fixture.drag_with(at(&fixture, 50.0, 5.0), at(&fixture, 600.0, 70.0), NONE);
    fixture.drag_with(at(&fixture, 50.0, 5.0), at(&fixture, 120.0, 70.0), CTRL);
    fixture.click_with(empty, NONE);
    // Ctrl+A・Esc・「編集」メニューの「すべての音符を選択」
    fixture.press_key_in_one_frame(CTRL, Key::A);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    fixture.press_key_in_one_frame(NONE, Key::Escape);
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    fixture.edit_menu("すべての音符を選択");
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    assert!(Arc::ptr_eq(&before, fixture.session().document()));
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.session().can_undo(), can_undo);
}

// ---- NS9: 選んだ音符の見た目 ----

#[test]
fn ns9_selected_notes_look_different() {
    let mut fixture = Fixture::vocal_fixture("ns9");
    let area = fixture.vocal_area();
    // 選んでいないとき: A (信頼度 0.5) は 1 px の実線 (`#FF9F45`)、B (0.49) は輪郭なしの薄い塗りと破線
    let normal = note_rects(&fixture, note_fill());
    assert_eq!(normal.len(), 1);
    assert_eq!(
        outline_of(&fixture, &normal[0]).stroke,
        Stroke::new(1.0, NOTE_OUTLINE)
    );
    let weak = note_rects(&fixture, weak_note_fill());
    assert_eq!(weak.len(), 1);
    assert_eq!(weak[0].stroke, Stroke::NONE);
    let outline = Stroke::new(1.0, NOTE_OUTLINE);
    let dashes = |fixture: &Fixture| {
        fixture
            .segments()
            .into_iter()
            .filter(|(points, stroke)| *stroke == outline && points[0].y >= area.top())
            .count()
    };
    assert!(dashes(&fixture) > 0, "B の輪郭は破線");

    // A と B を選ぶ: どちらも、塗りはそのままで、輪郭が 2 px の選択色の実線になる
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| {
        notes.select_only(track, NoteId(1));
        notes.toggle(track, NoteId(2));
    });
    let selected_stroke = Stroke::new(2.0, SELECTED);
    let normal = note_rects(&fixture, note_fill());
    assert_eq!(normal.len(), 1);
    let normal_outline = outline_of(&fixture, &normal[0]);
    assert_eq!(normal_outline.stroke, selected_stroke);
    assert_eq!(normal_outline.stroke_kind, StrokeKind::Inside);
    let weak = note_rects(&fixture, weak_note_fill());
    assert_eq!(weak.len(), 1);
    let weak_outline = outline_of(&fixture, &weak[0]);
    assert_eq!(weak_outline.stroke, selected_stroke);
    assert_eq!(weak_outline.stroke_kind, StrokeKind::Inside);
    assert_eq!(dashes(&fixture), 0, "選んだ音符は破線をやめて実線にする");
    // 位置と大きさは変わらない
    let expected_a = Rect::from_min_max(
        Pos2::new(area.left() + 100.0, area.top() + 33.5),
        Pos2::new(area.left() + 200.0, area.top() + 49.5),
    );
    assert!(rect_near(normal[0].rect, expected_a));
    assert!(near(weak[0].rect.height(), 16.0));

    // A だけを選ぶと、B は元の見た目 (破線) に戻る
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    let weak = note_rects(&fixture, weak_note_fill());
    assert_eq!(weak[0].stroke, Stroke::NONE);
    assert!(dashes(&fixture) > 0);
    let normal = note_rects(&fixture, note_fill());
    assert_eq!(outline_of(&fixture, &normal[0]).stroke, selected_stroke);
}

// ---- 選んだトラックを変えるクリックの同じフレーム ----

#[test]
fn ns11_e_a_track_list_click_refreshes_the_note_selection_in_the_same_frame() {
    // 歌ってみたボーカルが 2 つ。 どちらにも識別子 1・2 の音符がある
    let mut fixture = Fixture::vocal_fixture("ns11e");
    fixture.load_wav("cover2.wav", RATE, RATE as usize * 10);
    fixture.install_analysis_on(1, vec![note_a(), note_b()], None);
    fixture.click_row(0);
    let first = must_track(&fixture);
    fixture.set_note_selection(|notes| {
        notes.select_only(first, NoteId(1));
        notes.toggle(first, NoteId(2));
    });
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));

    // 2 つ目の行をクリックした 1 フレームのあとで、選んだ音符はもう空で、表示対象は 2 つ目になっている
    let list = must(fixture.app().layout().track_list, "track_list");
    let tops = fixture.app().layout().track_list_row_tops.clone();
    let pos = Pos2::new(list.left() + 100.0, tops[1] + 40.0);
    // (動かす・押す・離すを 1 つのフレームに入れる。 `step` だけでは、キューのイベントごとにフレームが進む)
    fixture.frame_with(vec![
        pointer_moved(pos),
        primary_button_with(pos, true, NONE),
        primary_button_with(pos, false, NONE),
    ]);
    let second = must_track(&fixture);
    assert_ne!(first, second);
    assert_eq!(fixture.app().selection_state().notes.target(), Some(second));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);
    // そのフレームの描画にも、選んだ音符の輪郭はない
    let selected = Stroke::new(2.0, SELECTED);
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .all(|shape| shape.stroke != selected),
        "前の表示対象の選択が、新しい表示対象の音符に描かれない"
    );
}
