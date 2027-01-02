//! 手の対応を決める 2 つのコマンドと、選べるかの判定のテスト。 分割、結合、解析し直しと、ほかの操作で
//! 行がどう変わるかのテストも置く。

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use vox_analysis::AnalyzedNote;
use vox_model::{
    AnalysisHash, Cents, Document, FrameCount, Note, NoteId, NoteMatch, NoteMatches, OutputSpan,
    Phrase, SourceFrame, SourceHash, SourceRange, Track, TrackFrame, TrackId, TrackRole,
    VocalAnalysis,
};
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use crate::analysis_job_tests::{AutoFixture, release_and_wait_idle, wait_started};
use crate::original_group_tests::{Fixture, fixture};
use crate::test_support::base_note;
use crate::{
    Command, NoteMatchRefusal, NoteMatchTarget, PitchStrength, TimingCorrection,
    TimingRecordChange, plan_note_matches, used_reference_vocal,
};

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
    matching_with(&[])
}

/// `matching` の、分離の印 `marks` (音源, 分離元) を付けた形。 音源 8 は、どのトラックも使わない。
fn matching_with(marks: &[(u8, u8)]) -> Fixture {
    let mut fx = fixture(
        "note-matches",
        &[1, 2, 3, 4, 5, 6, 7, 8].map(|byte| (byte, 48000)),
        marks,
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

// ---- 分割 ----

fn split(note: u64, at: u64) -> Command {
    Command::SplitNote {
        track: T1,
        note: NoteId(note),
        at: SourceFrame(at),
        timings: None,
        quantizes: None,
        settled: Vec::new(),
    }
}

/// `id` のトラックのフレーズ。
fn phrases_of(document: &Document, id: TrackId) -> Vec<Arc<Phrase>> {
    let track = document.tracks().iter().find(|track| track.id == id);
    let analysis = track.expect("トラックがある").analysis.as_ref();
    analysis.expect("解析結果").phrases.clone()
}

/// `id` のトラックの音符。 (識別子, 元音源の始まり, 終わり)。
fn notes_of(document: &Document, id: TrackId) -> Vec<(u64, u64, u64)> {
    phrases_of(document, id)
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| (note.id.0, note.src.start.0, note.src.end.0))
        .collect()
}

fn note_ids(document: &Document, id: TrackId) -> Vec<u64> {
    notes_of(document, id).iter().map(|note| note.0).collect()
}

#[test]
fn splitting_a_note_gives_both_halves_the_same_rows() {
    let mut fx = matching();
    // 音符 1 は 100..150
    fx.preset_rows(T1, &[(1, T2, &[P1, P2]), (1, T3, &[])]);
    let before = fx.document().clone();

    fx.must_apply(split(1, 125));

    assert_eq!(note_ids(fx.document(), T1), [1, 100, 2, 3, 5, 4]);
    assert_eq!(
        fx.rows(),
        [
            (1, 2, vec![3, 7]),
            (1, 3, vec![]),
            (100, 2, vec![3, 7]),
            (100, 3, vec![]),
        ]
    );
    assert_eq!(fx.history(), 1);
    assert!(fx.session.undo());
    assert_eq!(*fx.document(), before);
}

#[test]
fn splitting_a_note_without_rows_adds_no_row() {
    let mut fx = matching();
    fx.must_apply(split(1, 125));
    assert_eq!(fx.rows(), []);

    // ほかの音符の行は変わらない
    let mut other = matching();
    other.preset_rows(T1, &[(2, T2, &[P2])]);
    other.must_apply(split(1, 125));
    assert_eq!(other.rows(), [(2, 2, vec![3])]);
}

// ---- 結合 ----

impl Fixture {
    /// 自分の歌を、列ごとに接して並ぶ音符にする (列の間は空く)。 履歴は空にする。
    fn contiguous(&mut self, runs: &[&[u64]]) {
        let mut start = 0;
        let phrases = runs
            .iter()
            .map(|run| {
                start += 100;
                let notes = run
                    .iter()
                    .map(|&id| {
                        start += 50;
                        base_note(id, start - 50, start)
                    })
                    .collect();
                Arc::new(Phrase::new(notes).expect("フレーズ"))
            })
            .collect();
        self.edit_track(T1, |track| {
            track.analysis = Some(VocalAnalysis {
                frames: AnalysisHash([1; 32]),
                phrases,
                next_note_id: NoteId(100),
            });
        });
    }
}

fn merge(notes: &[u64]) -> Command {
    Command::MergeNotes {
        track: T1,
        notes: ids(notes),
        timings: Vec::new(),
        quantizes: Vec::new(),
        settled: Vec::new(),
    }
}

#[test]
fn merging_notes_joins_their_rows() {
    // 音符 1 から順の、結合の前の行 (`None` は行なし、空は「対応させない」) と、結合した音符 1 の行
    type Before = &'static [Option<&'static [u64]>];
    let cases: [(Before, Option<Vec<u64>>); 13] = [
        (&[Some(&[3]), Some(&[7])], Some(vec![3, 7])),
        (&[Some(&[3, 7]), Some(&[7, 9])], Some(vec![3, 7, 9])),
        (&[Some(&[3]), Some(&[])], Some(vec![3])),
        (&[Some(&[]), Some(&[3])], Some(vec![3])),
        (&[Some(&[3]), None], Some(vec![3])),
        (&[None, Some(&[3])], Some(vec![3])),
        (&[Some(&[]), Some(&[])], Some(vec![])),
        (&[Some(&[]), None], None),
        (&[None, Some(&[])], None),
        (&[None, None], None),
        (&[Some(&[3]), None, Some(&[9])], Some(vec![3, 9])),
        (&[Some(&[]), Some(&[]), Some(&[])], Some(vec![])),
        (&[Some(&[]), None, Some(&[])], None),
    ];
    for (before, expected) in cases {
        let mut fx = matching();
        fx.contiguous(&[&[1, 2, 3]]);
        let notes: Vec<u64> = (1..=before.len() as u64).collect();
        let rows: Vec<(u64, TrackId, &[u64])> = notes
            .iter()
            .zip(before)
            .filter_map(|(&note, partners)| Some((note, T2, (*partners)?)))
            .collect();
        fx.preset_rows(T1, &rows);
        let document = fx.document().clone();

        fx.must_apply(merge(&notes));

        let kept: &[u64] = if before.len() == 2 { &[1, 3] } else { &[1] };
        assert_eq!(note_ids(fx.document(), T1), kept, "{before:?}");
        let expected: Vec<Row> = expected.into_iter().map(|p| (1, 2, p)).collect();
        assert_eq!(fx.rows(), expected, "{before:?}");
        assert_eq!(fx.history(), 1, "{before:?}");
        assert!(fx.session.undo(), "{before:?}");
        assert_eq!(*fx.document(), document, "{before:?}");
    }
}

#[test]
fn merging_decides_each_reference_and_each_run_separately() {
    let mut fx = matching();
    fx.contiguous(&[&[1, 2, 3], &[5, 6]]);
    // 音符 3 は選ばない
    fx.preset_rows(
        T1,
        &[
            (1, T2, &[P2]),
            (1, T3, &[]),
            (2, T2, &[P1]),
            (3, T2, &[P3]),
            (3, T3, &[]),
            (5, T2, &[]),
            (6, T2, &[]),
            (6, T3, &[P3]),
        ],
    );
    let document = fx.document().clone();

    fx.must_apply(merge(&[1, 2, 5, 6]));

    assert_eq!(note_ids(fx.document(), T1), [1, 3, 5]);
    assert_eq!(
        fx.rows(),
        [
            (1, 2, vec![3, 7]),
            (3, 2, vec![9]),
            (3, 3, vec![]),
            (5, 2, vec![]),
            (5, 3, vec![9]),
        ]
    );
    assert_eq!(fx.history(), 1);
    assert!(fx.session.undo());
    assert_eq!(*fx.document(), document);
}

#[test]
fn merging_a_run_cut_by_a_hand_placed_note_joins_the_rows_of_each_piece() {
    let mut fx = matching();
    fx.contiguous(&[&[1, 2, 3, 4, 5]]);
    fx.edit_note(T1, 3, |note| note.timing.manual = Some(note.timing.base));
    fx.preset_rows(T1, &[(2, T2, &[P2]), (3, T2, &[P1]), (5, T2, &[P3])]);

    fx.must_apply(merge(&[1, 2, 3, 4, 5]));

    assert_eq!(note_ids(fx.document(), T1), [1, 3, 4]);
    assert_eq!(
        fx.rows(),
        [(1, 2, vec![3]), (3, 2, vec![7]), (4, 2, vec![9])]
    );
}

// ---- 解析し直し ----

/// 音源の番号が `source` のトラックに、`spans` の範囲の新しい音符を反映した版。
fn reanalyzed(fx: &Fixture, track: TrackId, source: u8, spans: &[(u64, u64)]) -> Document {
    let notes = spans
        .iter()
        .map(|&(start, end)| AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Cents(6000.0),
            confidence: 1.0,
            tags: BTreeSet::new(),
        })
        .collect();
    Command::ApplyAnalysis {
        track,
        source: SourceHash([source; 32]),
        frames: AnalysisHash([2; 32]),
        notes,
    }
    .apply_to(fx.document(), fx.session.registry())
    .expect("反映できる")
}

/// (識別子, 始まり, 終わり) の列をフレーズごとに持つ解析結果。
fn placed(phrases: &[&[(u64, u64, u64)]], next: u64) -> VocalAnalysis {
    let phrases = phrases
        .iter()
        .map(|phrase| {
            let notes = phrase
                .iter()
                .map(|&(id, start, end)| base_note(id, start, end))
                .collect();
            Arc::new(Phrase::new(notes).expect("フレーズ"))
        })
        .collect();
    VocalAnalysis {
        frames: AnalysisHash([1; 32]),
        phrases,
        next_note_id: NoteId(next),
    }
}

/// 自分の歌の解析し直しの前 (48000 Hz)。 手で直した値はない。
fn before_reanalysis() -> Fixture {
    let mut fx = matching();
    fx.edit_track(T1, |track| {
        track.analysis = Some(placed(
            &[&[(1, 0, 4800), (2, 4800, 9600)], &[(3, 14400, 19200)]],
            4,
        ));
    });
    fx
}

#[test]
fn reanalysis_of_own_vocal_keeps_the_phrase_of_a_note_with_a_row() {
    // 使うお手本への行、「対応させない」の行、別のお手本への行
    let rows: [(u64, TrackId, &[u64]); 3] = [(2, T2, &[P1]), (2, T2, &[]), (2, T3, &[P1])];
    // 残すフレーズは 0..9600。 重なる新しい音符は、終わりの 1 フレーム手前からのものも入らない
    type Spans = &'static [(u64, u64)];
    type Notes = &'static [(u64, u64, u64)];
    let cases: [(Spans, Notes); 2] = [
        (
            &[(0, 9600), (9600, 12000), (14400, 19200)],
            &[
                (1, 0, 4800),
                (2, 4800, 9600),
                (4, 9600, 12000),
                (5, 14400, 19200),
            ],
        ),
        (
            &[(9599, 12000), (14400, 19200)],
            &[(1, 0, 4800), (2, 4800, 9600), (4, 14400, 19200)],
        ),
    ];
    for row in rows {
        for (spans, expected) in cases {
            let mut fx = before_reanalysis();
            fx.preset_rows(T1, &[row]);
            let old = phrases_of(fx.document(), T1);
            let table = fx.track_ref(T1).note_matches.clone();

            let next = reanalyzed(&fx, T1, 1, spans);

            assert_eq!(notes_of(&next, T1), expected, "{row:?} {spans:?}");
            assert!(Arc::ptr_eq(&phrases_of(&next, T1)[0], &old[0]), "{row:?}");
            assert_eq!(next.tracks()[0].note_matches, table, "{row:?}");
        }
    }
}

#[test]
fn reanalysis_drops_a_new_note_that_overlaps_the_start_of_a_matched_phrase() {
    let mut fx = before_reanalysis();
    fx.preset_rows(T1, &[(3, T2, &[P1])]);
    for (end, expected) in [
        (14400, vec![(4, 12000, 14400), (3, 14400, 19200)]),
        (14401, vec![(3, 14400, 19200)]),
    ] {
        let next = reanalyzed(&fx, T1, 1, &[(12000, end)]);
        assert_eq!(notes_of(&next, T1), expected, "{end}");
    }
}

#[test]
fn reanalysis_keeps_the_partners_of_every_cover_vocal_and_only_the_own_rows() {
    // 歌ってみたボーカル T1・T2 と、お手本 T3
    const COVER: TrackId = TrackId(2);
    const REFERENCE: TrackId = TrackId(3);
    let mut fx = fixture(
        "note-matches-reanalysis",
        &[1, 2, 3].map(|byte| (byte, 48000)),
        &[],
        &[
            (TrackRole::CoverVocal, 1),
            (TrackRole::CoverVocal, 2),
            (TrackRole::OriginalVocal, 3),
        ],
    );
    for cover in [T1, COVER] {
        fx.edit_track(cover, |track| {
            track.analysis = Some(placed(&[&[(1, 0, 4800)], &[(2, 9600, 14400)]], 20));
        });
    }
    // お手本の 2 つ目のフレーズの識別子は、T1 の表の自分の音符と同じ番号
    fx.edit_track(REFERENCE, |track| {
        track.analysis = Some(placed(
            &[&[(11, 0, 4800)], &[(1, 9600, 14400)], &[(12, 19200, 24000)]],
            20,
        ));
    });
    fx.preset_rows(T1, &[(1, REFERENCE, &[11])]);
    fx.preset_rows(COVER, &[(2, REFERENCE, &[12])]);

    let old = phrases_of(fx.document(), REFERENCE);
    let next = reanalyzed(
        &fx,
        REFERENCE,
        3,
        &[(0, 4800), (9600, 14400), (19200, 24000)],
    );
    assert_eq!(
        notes_of(&next, REFERENCE),
        [(11, 0, 4800), (20, 9600, 14400), (12, 19200, 24000)]
    );
    let new = phrases_of(&next, REFERENCE);
    assert!(Arc::ptr_eq(&new[0], &old[0]));
    assert!(Arc::ptr_eq(&new[2], &old[2]));

    for (cover, source, expected) in [
        (T1, 1, [(1, 0, 4800), (20, 9600, 14400)]),
        (COVER, 2, [(20, 0, 4800), (2, 9600, 14400)]),
    ] {
        let next = reanalyzed(&fx, cover, source, &[(0, 4800), (9600, 14400)]);
        assert_eq!(notes_of(&next, cover), expected, "{cover:?}");
    }
}

#[test]
fn reanalysis_of_an_unused_reference_keeps_the_phrase_of_a_partner() {
    let mut fx = matching();
    // T3 は使わないほうのお手本。 相手の P3 は 2 つ目のフレーズ (300..450) にある
    fx.preset_rows(T1, &[(1, T3, &[P3])]);
    let used = used_reference_vocal(fx.document(), fx.session.registry());
    assert_eq!(used.map(|track| track.id), Some(T2));
    let old = phrases_of(fx.document(), T3);

    let next = reanalyzed(&fx, T3, 3, &[(100, 250), (300, 450)]);

    assert_eq!(
        notes_of(&next, T3),
        [(100, 100, 250), (P3, 300, 350), (P4, 400, 450)]
    );
    assert!(Arc::ptr_eq(&phrases_of(&next, T3)[1], &old[1]));
}

/// 2 つの音符の歌声の WAV。 間が 0.3 秒あるので、別のフレーズになる。
fn two_phrases(cents: [f64; 2]) -> Vec<u8> {
    let samples = note_sequence(
        48000,
        1.3,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: cents[0],
            },
            SynthNote {
                start: 0.8,
                end: 1.2,
                cents: cents[1],
            },
        ],
    );
    wav_f32(1, 48000, &samples)
}

#[test]
fn a_row_set_while_an_analysis_runs_keeps_its_notes() {
    // 自分の歌 (行の音符は 1) と、お手本 (相手は 2) を、それぞれ解析し直す
    for (reference_side, expected) in [(false, [1, 3]), (true, [3, 2])] {
        let mut fx = AutoFixture::new();
        let own = fx.load(
            TrackRole::CoverVocal,
            "vocal.wav",
            &two_phrases([6900.0, 7100.0]),
        );
        let reference = fx.load(
            TrackRole::OriginalVocal,
            "reference.wav",
            &two_phrases([6000.0, 6400.0]),
        );
        assert_eq!(fx.release_and_wait(), []);
        let target = if reference_side { reference } else { own };
        assert_eq!(note_ids(fx.session.committed_document(), target), [1, 2]);
        fx.gate.hold();
        assert!(fx.session.start_analysis(target).is_some());
        wait_started(&fx.gate);

        assert!(fx.session.apply(Command::SetNoteMatches {
            track: own,
            notes: ids(&[1]),
            target: NoteMatchTarget::Partners(ids(&[2])),
        }));
        assert_eq!(release_and_wait_idle(&fx.gate, &mut fx.session), []);

        let document = fx.session.committed_document();
        assert_eq!(note_ids(document, target), expected, "{reference_side}");
        let holder = document.tracks().iter().find(|track| track.id == own);
        assert_eq!(
            holder.expect("トラックがある").note_matches.rows(),
            [NoteMatch {
                note: NoteId(1),
                reference,
                partners: ids(&[2]),
            }],
            "{reference_side}"
        );
    }
}

// ---- ほかの操作 ----

impl Fixture {
    /// トラックの音符 `note` を直に変える (履歴は空にする)。
    fn edit_note(&mut self, id: TrackId, note: u64, edit: impl Fn(&mut Note)) {
        self.edit_track(id, |track| {
            let analysis = track.analysis.as_mut().expect("解析結果");
            for phrase in &mut analysis.phrases {
                let mut edited = phrase.notes().to_vec();
                for target in &mut edited {
                    if target.id.0 == note {
                        edit(target);
                    }
                }
                *phrase = Arc::new(Phrase::new(edited).expect("フレーズ"));
            }
        });
    }

    /// 音符 1 の高さと音符 2 の時間を手で直して、`kept_rows` の行を置いた形にする。
    fn hand_edited(mut self) -> Fixture {
        self.edit_note(T1, 1, |note| note.center.manual = Some(Cents(6100.0)));
        self.edit_note(T1, 2, |note| note.timing.manual = Some(span(210, 50)));
        self.preset_rows(T1, &[(1, T2, &[P1]), (2, T2, &[]), (2, T3, &[P3])]);
        self
    }
}

fn span(start: i64, len: u64) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

/// `hand_edited` が置く行。
fn kept_rows() -> [Row; 3] {
    [(1, 2, vec![7]), (2, 2, vec![]), (2, 3, vec![9])]
}

#[test]
fn the_other_commands_keep_the_rows() {
    let commands = [
        Command::RemoveTrack { track: T2 },
        Command::ResetNotesToAnalysis {
            track: T1,
            notes: ids(&[1, 2]),
            quantizes: Vec::new(),
        },
        Command::OverwriteManualEdits {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
        Command::OverwriteManualEditsOfNotes {
            track: T1,
            notes: [NoteId(1), NoteId(2)].into_iter().collect(),
            amount: 1.0,
            timing: TimingCorrection {
                quantizes: Vec::new(),
                record: TimingRecordChange::Keep,
            },
        },
        Command::SetNotesMuted {
            track: T1,
            notes: ids(&[1, 2]),
            muted: true,
        },
        Command::SetNoteCenters {
            track: T1,
            centers: vec![(NoteId(1), Cents(6200.0)), (NoteId(2), Cents(6200.0))],
        },
        Command::SetNoteTimings {
            track: T1,
            timings: vec![(NoteId(1), span(110, 50))],
        },
    ];
    for command in commands {
        let label = format!("{command:?}");
        let mut fx = matching().hand_edited();
        fx.must_apply(command);
        assert_eq!(fx.rows(), kept_rows(), "{label}");
    }
}

#[test]
fn switching_the_used_reference_keeps_the_rows() {
    // T2・T3 は分離で作ったもの。 別に用意したボーカル (音源 8) を加えると、使うお手本が替わる
    let mut fx = matching_with(&[(2, 99), (3, 99)]).hand_edited();
    let used = |fx: &Fixture| {
        used_reference_vocal(fx.document(), fx.session.registry()).map(|track| track.id)
    };
    assert_eq!(used(&fx), Some(T2));

    fx.must_apply(Command::AddTrack {
        role: TrackRole::OriginalVocal,
        source: SourceHash([8; 32]),
        name: "prepared".to_string(),
    });

    assert_eq!(used(&fx), Some(TrackId(8)));
    assert_eq!(fx.rows(), kept_rows());
}

#[test]
fn removing_the_own_track_removes_its_rows_and_undo_brings_them_back() {
    let mut fx = matching().hand_edited();

    fx.must_apply(Command::RemoveTrack { track: T1 });

    let tracks = fx.document().tracks();
    let remaining: HashSet<TrackId> = tracks.iter().map(|track| track.id).collect();
    assert!(!remaining.contains(&T1));
    assert!(tracks.iter().all(|track| track.note_matches.is_empty()));
    assert!(fx.session.undo());
    assert_eq!(fx.rows(), kept_rows());
}
