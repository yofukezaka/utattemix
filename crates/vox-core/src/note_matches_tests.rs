//! 手の対応を決める 2 つのコマンドと、選べるかの判定のテスト。

use std::sync::Arc;

use vox_model::{
    AnalysisHash, Document, NoteId, NoteMatches, Phrase, Track, TrackId, TrackRole, VocalAnalysis,
};

use crate::original_group_tests::{Fixture, fixture};
use crate::test_support::base_note;
use crate::{Command, NoteMatchRefusal, NoteMatchTarget, plan_note_matches};

/// 自分の歌。
const T1: TrackId = TrackId(1);
/// 使うお手本。
const T2: TrackId = TrackId(2);
/// 使わないほうのお手本。
const T3: TrackId = TrackId(3);

/// お手本の音符。 元音源での順に P1〜P4 で、識別子の順とは違う。
const P1: u64 = 7;
const P2: u64 = 3;
const P3: u64 = 9;
const P4: u64 = 1;

/// お手本にない識別子。
const GONE: u64 = 50;

const CROSSED: Result<(), NoteMatchRefusal> = Err(NoteMatchRefusal::Crossed);
const INVALID: Result<(), NoteMatchRefusal> = Err(NoteMatchRefusal::Invalid);
const UNCHANGED: Result<(), NoteMatchRefusal> = Err(NoteMatchRefusal::Unchanged);

fn ids(values: &[u64]) -> Vec<NoteId> {
    values.iter().copied().map(NoteId).collect()
}

/// フレーズごとの識別子の列を、元音源での順に並べた解析結果。
fn analysis(phrases: &[&[u64]]) -> VocalAnalysis {
    let mut start = 0;
    let phrases = phrases
        .iter()
        .map(|phrase| {
            let notes = phrase
                .iter()
                .map(|&id| {
                    start += 100;
                    base_note(id, start, start + 50)
                })
                .collect();
            Arc::new(Phrase::new(notes).expect("フレーズ"))
        })
        .collect();
    VocalAnalysis {
        frames: AnalysisHash([1; 32]),
        phrases,
        next_note_id: NoteId(100),
    }
}

/// 自分の歌 T1 (元音源での順に音符 1、2、3、5、4)、使うお手本 T2、使わないお手本 T3 (どちらも P1〜P4)、
/// カラオケ T4、オリジナル音源 T5、オリジナルカラオケ T6、未解析の歌ってみたボーカル T7。 手の対応も履歴もない。
fn matching() -> Fixture {
    let mut fx = fixture(
        "note-matches",
        &[1, 2, 3, 4, 5, 6, 7].map(|byte| (byte, 48000)),
        &[],
        &[
            (TrackRole::CoverVocal, 1),
            (TrackRole::OriginalVocal, 2),
            (TrackRole::OriginalVocal, 3),
            (TrackRole::Karaoke, 4),
            (TrackRole::OriginalMix, 5),
            (TrackRole::OriginalKaraoke, 6),
            (TrackRole::CoverVocal, 7),
        ],
    );
    fx.edit_track(T1, |track| {
        track.analysis = Some(analysis(&[&[1, 2], &[3], &[5, 4]]));
    });
    for reference in [T2, T3] {
        fx.edit_track(reference, |track| {
            track.analysis = Some(analysis(&[&[P1, P2], &[P3, P4]]));
        });
    }
    fx
}

fn set(notes: &[u64], partners: &[u64]) -> Command {
    Command::SetNoteMatches {
        track: T1,
        notes: ids(notes),
        target: NoteMatchTarget::Partners(ids(partners)),
    }
}

fn unmatched(notes: &[u64]) -> Command {
    Command::SetNoteMatches {
        track: T1,
        notes: ids(notes),
        target: NoteMatchTarget::Unmatched,
    }
}

fn reset(notes: &[u64]) -> Command {
    Command::ResetNoteMatches {
        track: T1,
        notes: ids(notes),
    }
}

/// 表の行。 (音符, お手本のトラック, 相手)。
type Row = (u64, u64, Vec<u64>);

impl Fixture {
    /// トラックを直に変える (履歴は空にする)。
    fn edit_track(&mut self, id: TrackId, edit: impl FnOnce(&mut Track)) {
        let mut track = self.track_ref(id).clone();
        edit(&mut track);
        let document = self
            .document()
            .with_track_replaced(track)
            .expect("置き換える");
        self.session.reset_for_test(document);
    }

    fn track_ref(&self, id: TrackId) -> &Track {
        self.document()
            .tracks()
            .iter()
            .find(|track| track.id == id)
            .expect("トラックがある")
    }

    /// `id` のトラックの手の対応を `rows` にする (履歴は空にする)。
    fn preset_rows(&mut self, id: TrackId, rows: &[(u64, TrackId, &[u64])]) {
        let table = rows.iter().fold(
            NoteMatches::default(),
            |table, &(note, reference, partners)| {
                table.with(NoteId(note), reference, ids(partners))
            },
        );
        self.edit_track(id, |track| track.note_matches = table);
    }

    /// 自分の歌の音符か、お手本の音符を無音 (使わない) にする (履歴は空にする)。
    fn mute_notes(&mut self, id: TrackId, notes: &[u64]) {
        self.edit_track(id, |track| {
            let analysis = track.analysis.as_mut().expect("解析結果");
            for phrase in &mut analysis.phrases {
                let mut edited = phrase.notes().to_vec();
                for note in &mut edited {
                    note.muted |= notes.contains(&note.id.0);
                }
                *phrase = Arc::new(Phrase::new(edited).expect("フレーズ"));
            }
        });
    }

    /// 自分の歌の表の行。
    fn rows(&self) -> Vec<Row> {
        self.track_ref(T1)
            .note_matches
            .rows()
            .iter()
            .map(|row| {
                let partners = row.partners.iter().map(|id| id.0).collect();
                (row.note.0, row.reference.0, partners)
            })
            .collect()
    }

    fn plan_on(
        &self,
        track: TrackId,
        notes: &[u64],
        target: &NoteMatchTarget,
    ) -> Result<(), NoteMatchRefusal> {
        plan_note_matches(
            self.document(),
            self.session.registry(),
            track,
            &ids(notes),
            target,
        )
        .map(|_| ())
    }

    /// 自分の歌の `notes` に `partners` を選べるか。 コマンドが版を変えるかどうかも、同じ答えになることを確かめる。
    fn judge(&self, notes: &[u64], partners: &[u64]) -> Result<(), NoteMatchRefusal> {
        let judged = self.plan_on(T1, notes, &NoteMatchTarget::Partners(ids(partners)));
        let applied = set(notes, partners).apply_to(self.document(), self.session.registry());
        assert_eq!(
            applied.is_some(),
            judged.is_ok(),
            "音符 {notes:?} に {partners:?}"
        );
        judged
    }

    /// 版も履歴も変わらないことを確かめる。
    fn assert_ignored(&mut self, command: Command) {
        let label = format!("{command:?}");
        let before = self.document().clone();
        let history = self.history();
        assert!(!self.apply(command), "{label}");
        assert_eq!(self.history(), history, "{label}");
        assert_eq!(*self.document(), before, "{label}");
    }

    /// 適用して、履歴が 1 増え、`undo` 1 回で行がすべて戻り、`redo` で `expected` になることを確かめる。
    fn assert_one_step(&mut self, command: Command, expected: &[Row]) {
        let label = format!("{command:?}");
        let before = self.rows();
        let history = self.history();
        self.must_apply(command);
        assert_eq!(self.rows(), expected, "{label}");
        assert_eq!(self.history(), history + 1, "{label}");
        assert!(self.session.undo(), "{label}");
        assert_eq!(self.rows(), before, "{label}: undo");
        assert!(self.session.redo(), "{label}");
        assert_eq!(self.rows(), expected, "{label}: redo");
    }
}

// ---- 行を入れる、消す ----

#[test]
fn set_writes_a_row_for_each_selected_note_and_undo_restores_them_all() {
    for notes in [&[1][..], &[1, 2, 4]] {
        for (command, stored) in [
            (set(notes, &[P2]), vec![3]),
            (set(notes, &[P3, P1]), vec![7, 9]),
            (unmatched(notes), vec![]),
        ] {
            let mut fx = matching();
            let expected: Vec<Row> = notes.iter().map(|&n| (n, 2, stored.clone())).collect();
            fx.assert_one_step(command, &expected);
        }
    }
}

#[test]
fn reset_removes_the_rows_of_the_selected_notes_and_undo_restores_them_all() {
    let rows: &[(u64, TrackId, &[u64])] = &[
        (1, T2, &[P1]),
        (1, T3, &[P1]),
        (2, T2, &[]),
        (3, T2, &[P3]),
        (4, T2, &[P3, P4]),
    ];
    for (notes, expected) in [
        (
            &[1][..],
            vec![
                (1, 3, vec![7]),
                (2, 2, vec![]),
                (3, 2, vec![9]),
                (4, 2, vec![1, 9]),
            ],
        ),
        (&[1, 2, 4], vec![(1, 3, vec![7]), (3, 2, vec![9])]),
    ] {
        let mut fx = matching();
        fx.preset_rows(T1, rows);
        fx.assert_one_step(reset(notes), &expected);
    }
}

#[test]
fn the_same_partners_in_any_order_are_the_same_row_and_add_no_history() {
    let mut fx = matching();
    fx.must_apply(set(&[1], &[P3, P1]));
    assert_eq!(fx.rows(), [(1, 2, vec![7, 9])]);
    for partners in [&[P3, P1][..], &[P1, P3, P1], &[P1, P3]] {
        assert_eq!(fx.judge(&[1], partners), UNCHANGED, "{partners:?}");
        fx.assert_ignored(set(&[1], partners));
    }

    let mut repeated = matching();
    repeated.must_apply(set(&[1], &[P1, P3, P1]));
    assert_eq!(repeated.rows(), [(1, 2, vec![7, 9])]);

    fx.must_apply(unmatched(&[1]));
    assert_eq!(fx.history(), 2);
    assert_eq!(fx.plan_on(T1, &[1], &NoteMatchTarget::Unmatched), UNCHANGED);
    fx.assert_ignored(unmatched(&[1]));
}

#[test]
fn a_muted_own_note_and_a_muted_partner_can_be_matched() {
    let mut fx = matching();
    fx.mute_notes(T1, &[2]);
    fx.mute_notes(T2, &[P2]);
    fx.assert_one_step(set(&[2], &[P2]), &[(2, 2, vec![3])]);
}

// ---- 何も変えない ----

#[test]
fn a_track_that_is_not_an_analyzed_cover_vocal_changes_nothing() {
    let mut fx = matching();
    let row: &[(u64, TrackId, &[u64])] = &[(1, T2, &[P1]), (7, T2, &[P1])];
    for track in [2, 4, 5, 6, 7].map(TrackId) {
        fx.preset_rows(track, row);
    }
    // カラオケ、オリジナルの 3 つの役割、ないトラック、未解析の歌ってみたボーカル
    for track in [4, 2, 5, 6, 99, 7].map(TrackId) {
        for target in [
            NoteMatchTarget::Partners(ids(&[P2])),
            NoteMatchTarget::Unmatched,
        ] {
            // T2 にある音符の識別子を渡しても、対象にしない
            let notes = if track == T2 { [7] } else { [1] };
            assert_eq!(fx.plan_on(track, &notes, &target), INVALID, "{track:?}");
            fx.assert_ignored(Command::SetNoteMatches {
                track,
                notes: ids(&notes),
                target,
            });
            fx.assert_ignored(Command::ResetNoteMatches {
                track,
                notes: ids(&notes),
            });
        }
    }
}

#[test]
fn a_missing_note_empty_partners_or_an_unknown_partner_changes_nothing() {
    let mut fx = matching();
    fx.preset_rows(T1, &[(1, T2, &[P1])]);

    assert_eq!(fx.judge(&[1, 99], &[P2]), INVALID);
    assert_eq!(
        fx.plan_on(T1, &[1, 99], &NoteMatchTarget::Unmatched),
        INVALID
    );
    fx.assert_ignored(unmatched(&[1, 99]));
    fx.assert_ignored(reset(&[1, 99]));

    // 空の列と、お手本にない相手 (5 は自分の歌にだけある)
    for partners in [&[][..], &[GONE], &[P2, GONE], &[5]] {
        assert_eq!(fx.judge(&[1], partners), INVALID, "{partners:?}");
        fx.assert_ignored(set(&[1], partners));
    }

    // 行のない音符だけを戻す
    fx.assert_ignored(reset(&[2, 3]));

    // 音符を 1 つも選んでいない
    assert_eq!(fx.judge(&[], &[P2]), UNCHANGED);
    assert_eq!(fx.plan_on(T1, &[], &NoteMatchTarget::Unmatched), UNCHANGED);
    fx.assert_ignored(set(&[], &[P2]));
    fx.assert_ignored(reset(&[]));
}

#[test]
fn nothing_changes_without_a_reference_vocal() {
    let mut fx = matching();
    fx.preset_rows(T1, &[(1, T2, &[P1])]);
    fx.must_apply(Command::RemoveTrack { track: T2 });
    fx.must_apply(Command::RemoveTrack { track: T3 });

    assert_eq!(fx.judge(&[1], &[P2]), INVALID);
    assert_eq!(fx.plan_on(T1, &[1], &NoteMatchTarget::Unmatched), INVALID);
    fx.assert_ignored(unmatched(&[1]));
    fx.assert_ignored(reset(&[1]));
    assert_eq!(fx.rows(), [(1, 2, vec![7])]);
}

#[test]
fn an_unanalyzed_reference_still_takes_the_current_partners_unmatched_and_reset() {
    let mut fx = matching();
    fx.edit_track(T2, |track| track.analysis = None);
    fx.preset_rows(T1, &[(1, T2, &[P1])]);

    // 相手に渡せるのは、選んだ音符の今の行にあるものだけ
    assert_eq!(fx.judge(&[1], &[P2]), INVALID);
    assert_eq!(fx.judge(&[2], &[P1]), INVALID);
    assert_eq!(fx.judge(&[1, 2], &[P1]), Ok(()));
    fx.assert_one_step(unmatched(&[1]), &[(1, 2, vec![])]);
    fx.assert_one_step(reset(&[1]), &[]);
}

// ---- もうない相手 ----

#[test]
fn a_partner_that_is_gone_stays_only_for_a_selection_that_already_has_it() {
    let mut fx = matching();
    fx.preset_rows(T1, &[(1, T2, &[P2, GONE]), (2, T3, &[GONE])]);

    // 音符 2 は、使うお手本への行を持たない (使わないお手本への行の相手は渡せない)
    assert_eq!(fx.judge(&[2], &[P2, GONE]), INVALID);

    assert_eq!(fx.judge(&[1], &[P2, GONE, P3]), Ok(()));
    fx.assert_one_step(
        set(&[1], &[P2, GONE, P3]),
        &[(1, 2, vec![3, 9, 50]), (2, 3, vec![50])],
    );

    fx.preset_rows(T1, &[(1, T2, &[P2, GONE])]);
    fx.assert_one_step(
        set(&[1, 2], &[P2, GONE, P3]),
        &[(1, 2, vec![3, 9, 50]), (2, 2, vec![3, 9, 50])],
    );
}

// ---- 順番の決まり ----

#[test]
fn partners_that_cross_the_row_of_another_note_are_refused() {
    let mut fx = matching();
    // 前後の行の相手と同じときと、1 つ越えたとき
    fx.preset_rows(T1, &[(2, T2, &[P2])]);
    assert_eq!(fx.judge(&[1], &[P1]), Ok(()));
    assert_eq!(fx.judge(&[1], &[P2]), Ok(()));
    assert_eq!(fx.judge(&[1], &[P3]), CROSSED);
    assert_eq!(fx.judge(&[3], &[P2]), Ok(()));
    assert_eq!(fx.judge(&[3], &[P3]), Ok(()));
    assert_eq!(fx.judge(&[3], &[P1]), CROSSED);
    fx.assert_ignored(set(&[3], &[P1]));

    // 相手の最初だけ、最後だけが越えたとき
    fx.preset_rows(T1, &[(2, T2, &[P2, P3])]);
    assert_eq!(fx.judge(&[1], &[P1, P4]), CROSSED, "最後だけ");
    assert_eq!(fx.judge(&[1], &[P1, P3]), Ok(()));
    assert_eq!(fx.judge(&[1], &[P3]), CROSSED, "最初だけ");
    assert_eq!(fx.judge(&[3], &[P1, P3]), CROSSED, "最初だけ");
    assert_eq!(fx.judge(&[3], &[P2]), CROSSED, "最後だけ");
    assert_eq!(fx.judge(&[3], &[P2, P3]), Ok(()));
}

#[test]
fn the_order_of_own_notes_is_the_source_order_not_the_id_order() {
    let mut fx = matching();
    // 元音源での順は、音符 5 が先で、音符 4 が後
    fx.preset_rows(T1, &[(4, T2, &[P2])]);
    assert_eq!(fx.judge(&[5], &[P1]), Ok(()));
    assert_eq!(fx.judge(&[5], &[P3]), CROSSED);

    fx.preset_rows(T1, &[(5, T2, &[P2])]);
    assert_eq!(fx.judge(&[4], &[P3]), Ok(()));
    assert_eq!(fx.judge(&[4], &[P1]), CROSSED);
}

#[test]
fn muted_partners_still_count_for_the_order() {
    for muted in [&[P3][..], &[P1], &[P1, P3]] {
        let mut fx = matching();
        fx.mute_notes(T2, muted);
        fx.preset_rows(T1, &[(1, T2, &[P1, P3])]);
        assert_eq!(fx.judge(&[2], &[P2]), CROSSED, "{muted:?}");
        assert_eq!(fx.judge(&[2], &[P3, P4]), Ok(()), "{muted:?}");
    }
}

#[test]
fn rows_without_a_position_are_not_counted() {
    // 「対応させない」、別のお手本への行、もうない相手だけの行、自分の音符がない行
    let ignored: [(u64, TrackId, &[u64]); 4] = [
        (2, T2, &[]),
        (2, T3, &[P3]),
        (2, T2, &[GONE]),
        (99, T2, &[P4]),
    ];
    for row in ignored {
        let mut fx = matching();
        fx.preset_rows(T1, &[row]);
        assert_eq!(fx.judge(&[1], &[P4]), Ok(()), "{row:?}");
        assert_eq!(fx.judge(&[3], &[P1]), Ok(()), "{row:?}");
    }
}

#[test]
fn only_the_partners_that_exist_decide_the_first_and_the_last() {
    let mut fx = matching();
    fx.preset_rows(T1, &[(2, T2, &[P2, GONE])]);
    assert_eq!(fx.judge(&[1], &[P2]), Ok(()));
    assert_eq!(fx.judge(&[1], &[P3]), CROSSED);
    assert_eq!(fx.judge(&[3], &[P2]), Ok(()));
    assert_eq!(fx.judge(&[3], &[P1]), CROSSED);

    // 入れる相手の側も、もうない相手を数えない
    fx.preset_rows(T1, &[(1, T2, &[GONE]), (2, T2, &[P2])]);
    assert_eq!(fx.judge(&[1], &[P2, GONE]), Ok(()));
    assert_eq!(fx.judge(&[1], &[P3, GONE]), CROSSED);
    assert_eq!(fx.judge(&[1, 3], &[GONE]), Ok(()));
}

#[test]
fn the_row_of_a_muted_own_note_counts() {
    let mut fx = matching();
    fx.mute_notes(T1, &[2]);
    fx.preset_rows(T1, &[(2, T2, &[P2])]);
    assert_eq!(fx.judge(&[1], &[P3]), CROSSED);
    assert_eq!(fx.judge(&[3], &[P1]), CROSSED);
}

#[test]
fn a_row_between_the_selected_notes_is_compared_with_both_sides() {
    let mut fx = matching();
    fx.preset_rows(T1, &[(2, T2, &[P2])]);
    assert_eq!(fx.judge(&[1, 3], &[P2]), Ok(()));
    for partners in [&[P1][..], &[P3], &[P1, P3]] {
        assert_eq!(fx.judge(&[1, 3], partners), CROSSED, "{partners:?}");
    }
}

#[test]
fn the_old_rows_of_the_selected_notes_are_not_compared() {
    let mut fx = matching();
    fx.preset_rows(T1, &[(1, T2, &[P3]), (3, T2, &[P1])]);
    assert_eq!(fx.judge(&[1, 3], &[P2]), Ok(()));
}

#[test]
fn unchanged_rows_are_reported_before_a_crossing() {
    let mut fx = matching();
    // ファイルから開いた、順番が入れ替わった行
    fx.preset_rows(T1, &[(1, T2, &[P3]), (2, T2, &[P2])]);
    assert_eq!(fx.judge(&[1], &[P3]), UNCHANGED);
    assert_eq!(fx.judge(&[1], &[P4]), CROSSED);
    // 選んでいない行どうしの入れ替わりは見ない
    assert_eq!(fx.judge(&[3], &[P4]), Ok(()));
}

// ---- お手本が 2 本 ----

#[test]
fn only_the_rows_to_the_used_reference_change() {
    let mut fx = matching();
    // 使わないお手本への行は、順番の判定にも数えない
    fx.preset_rows(T1, &[(1, T3, &[P4]), (2, T3, &[P1])]);
    let others = [(1, 3, vec![1]), (2, 3, vec![7])];
    let with_used =
        |partners: Vec<u64>| vec![(1, 2, partners), others[0].clone(), others[1].clone()];

    fx.must_apply(set(&[1], &[P3]));
    assert_eq!(fx.rows(), with_used(vec![9]));
    fx.must_apply(unmatched(&[1]));
    assert_eq!(fx.rows(), with_used(vec![]));
    fx.must_apply(reset(&[1]));
    assert_eq!(fx.rows(), others);
    // 使わないお手本への行しかない音符は、戻すものがない
    fx.assert_ignored(reset(&[1, 2]));
}

#[test]
fn a_reference_that_becomes_used_gets_its_own_row() {
    let mut fx = matching();
    fx.must_apply(set(&[1], &[P1]));
    fx.must_apply(Command::RemoveTrack { track: T2 });

    fx.must_apply(set(&[1], &[P2]));
    assert_eq!(fx.rows(), [(1, 2, vec![7]), (1, 3, vec![3])]);

    fx.must_apply(reset(&[1]));
    assert_eq!(fx.rows(), [(1, 2, vec![7])]);
}

// ---- ほかへの影響 ----

#[test]
fn the_commands_keep_the_phrases_shared() {
    let mut fx = matching();
    let phrases = |fx: &Fixture| -> Vec<Arc<Phrase>> {
        [T1, T2]
            .iter()
            .flat_map(|&id| {
                fx.track_ref(id)
                    .analysis
                    .as_ref()
                    .expect("解析")
                    .phrases
                    .clone()
            })
            .collect()
    };
    let before = phrases(&fx);
    assert_eq!(before.len(), 5);
    for command in [set(&[1], &[P1]), unmatched(&[2]), reset(&[1])] {
        fx.must_apply(command);
        let after = phrases(&fx);
        assert_eq!(after.len(), before.len());
        assert!(
            before.iter().zip(&after).all(|(a, b)| Arc::ptr_eq(a, b)),
            "フレーズは作り直さない"
        );
    }
}

#[test]
fn the_commands_are_not_settings_and_keep_the_alignment_reports() {
    let mut fx = matching();
    fx.preset_rows(T1, &[(2, T2, &[P2])]);
    let before: Document = fx.document().clone();
    for command in [set(&[1], &[P1]), unmatched(&[1]), reset(&[2])] {
        assert_eq!(command.setting_target(), None, "{command:?}");
        assert!(!command.clears_alignment_reports(), "{command:?}");

        assert!(fx.session.begin_transaction());
        fx.session.update_transaction(command.clone());
        fx.session.update_transaction_from_base(command.clone());
        assert_eq!(*fx.document(), before, "{command:?}");
        assert!(!fx.session.commit_transaction(), "{command:?}");
        assert_eq!(fx.history(), 0, "{command:?}");
    }
}
