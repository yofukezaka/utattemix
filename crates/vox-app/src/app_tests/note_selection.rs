//! 音符の選択の状態のテスト (feature doc f051 の `### SelectionState`、検証項目 NS10〜NS12)。
//!
//! 期待値は feature doc の表の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、10 秒の歌ってみた
//! ボーカル、音符 A (識別子 1) と B (識別子 2))。 この段階では選ぶ操作 (クリックなど) がないため、テストは
//! `VoxApp::note_selection_mut` で選んでいる音符を置く。

use std::collections::BTreeSet;

use vox_core::{NoteId, TrackId};

use super::vocal_editor::{RATE, note, note_a, note_b};
use super::*;
use crate::interaction::TimeSelection;

fn ids(values: &[u64]) -> BTreeSet<NoteId> {
    values.iter().copied().map(NoteId).collect()
}

impl Fixture {
    /// 選んでいる音符の識別子。
    fn selected_note_ids(&self) -> BTreeSet<NoteId> {
        self.app().selection_state().notes.ids().clone()
    }

    /// 起点の音符。
    fn anchor(&self) -> Option<NoteId> {
        self.app().selection_state().notes.anchor()
    }

    /// 選んでいる音符を、画面の操作を通さずに置いて、1 フレーム描く。
    fn set_note_selection(&mut self, set: impl FnOnce(&mut crate::selection::NoteSelection)) {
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
    fixture.wait_jobs();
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
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.anchor(), None);
    assert_eq!(fixture.app().selection_state().notes.target(), None);
}
