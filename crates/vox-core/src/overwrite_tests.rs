//! 手で直した値を消して補正し直す (上書き) テスト (f143 の F1・F2、F5〜F9、何もしない条件、受け入れ条件 2)。
//!
//! 曲の組み立ては `correction_plan_tests` と共通で、8192 Hz、120 BPM、C 長調。 16 分の線は 1024 フレーム、8 分の線は
//! 2048 フレームごと。 解析値の中心音高は 6040 セントで、目標は 6000。 期待値は literal で書く。

use crate::PitchStrength;
use std::collections::BTreeSet;

use vox_model::TrackRole;

use crate::correction_plan::{OverwritePlan, plan_overwrite, plan_overwrite_of_notes};
use crate::correction_plan_tests::{
    Fixture, KARAOKE, OTHER, Song, VOCAL, cluster_notes, note, result, span, timed_by_hand,
    timing_record,
};
use crate::note_edit::clear_manual_edits;
use crate::pitch_correction_tests::{
    build_doc, cover, curved, hash, ids, manual, muted, note_of, some, track_notes,
};
use crate::{
    BeatResolution, Cents, Command, Document, Note, NoteId, OutputSpan, TimingCorrection,
    TimingRecordChange, TimingSettings, TimingStatus, TrackId, overwritable_note_count,
    overwritable_note_count_of, pitch_correction_counts,
};

use BeatResolution::{Auto, Eighth, Sixteenth};
use TimingStatus::{CannotEstimate, Corrected, NoFrames, NoTempo, ZeroStrength};

// ---- 組み立て ----

fn modulated(mut note: Note) -> Note {
    note.modulation_scale.manual = Some(0.5);
    note
}

fn drifted(mut note: Note) -> Note {
    note.drift_scale.manual = Some(0.25);
    note
}

/// 上書きで消す 5 つの手の値をすべて持たせた音符。
fn all_by_hand(note: Note, value: OutputSpan) -> Note {
    timed_by_hand(curved(drifted(modulated(manual(note, 6100.0)))), value)
}

/// (中心音高, カーブの有無, 揺れ, ふらつき, 開始位置と長さ) の手の値。
type HandValues = (
    Option<f64>,
    bool,
    Option<f64>,
    Option<f64>,
    Option<(i64, u64)>,
);

const NO_HAND: HandValues = (None, false, None, None, None);

fn hand_values(note: &Note) -> HandValues {
    (
        note.center.manual.map(|cents| cents.0),
        note.curve_override.is_some(),
        note.modulation_scale.manual,
        note.drift_scale.manual,
        note.timing.manual.map(|v| (v.start.0, v.len.0)),
    )
}

fn hands(doc: &Document, track: TrackId) -> Vec<HandValues> {
    track_notes(doc, track).iter().map(hand_values).collect()
}

fn settings(strength: f64, resolution: BeatResolution) -> TimingSettings {
    TimingSettings {
        strength,
        resolution,
    }
}

fn plan_all(
    song: &Song,
    amount: f64,
    strength: f64,
    resolution: BeatResolution,
) -> Option<OverwritePlan> {
    plan_overwrite(
        &song.doc,
        &song.reg.registry,
        &song.store,
        PitchStrength::Amount(amount),
        settings(strength, resolution),
    )
}

fn plan_selected(
    song: &Song,
    track: TrackId,
    notes: &[u64],
    amount: f64,
    strength: f64,
    resolution: BeatResolution,
) -> Option<OverwritePlan> {
    plan_overwrite_of_notes(
        &song.doc,
        &song.reg.registry,
        &song.store,
        track,
        &ids(notes),
        amount,
        settings(strength, resolution),
    )
}

/// 全体の上書きをかける。
fn overwrite(
    song: &mut Song,
    amount: f64,
    strength: f64,
    resolution: BeatResolution,
) -> OverwritePlan {
    let plan = some(
        plan_all(song, amount, strength, resolution),
        "全体の上書きの計画",
    );
    song.apply(&plan.correction.command);
    plan
}

/// 選んだ音符の上書きをかける。
fn overwrite_notes(
    song: &mut Song,
    track: TrackId,
    notes: &[u64],
    amount: f64,
    strength: f64,
    resolution: BeatResolution,
) -> OverwritePlan {
    let plan = some(
        plan_selected(song, track, notes, amount, strength, resolution),
        "選んだ音符の上書きの計画",
    );
    song.apply(&plan.correction.command);
    plan
}

fn keep_timing() -> TimingCorrection {
    TimingCorrection {
        quantizes: Vec::new(),
        record: TimingRecordChange::Keep,
    }
}

// ---- F1・F2: 手で直した音符の数 ----

/// 音符 `id` の元の値だけの音符。 音符どうしは離れる。
fn plain(id: u64) -> Note {
    note(id, id * 8192, id * 8192 + 1600)
}

#[test]
fn f2_each_note_with_a_hand_value_is_counted_once() {
    let value = span(100, 1600);
    let edited = vec![
        manual(plain(1), 6100.0),
        curved(plain(2)),
        modulated(plain(3)),
        drifted(plain(4)),
        timed_by_hand(plain(5), value),
        all_by_hand(plain(6), value),
        plain(7),
    ];
    let original = vec![manual(plain(1), 6100.0)];
    let doc = build_doc(
        hash(1),
        vec![
            cover(vec![edited]),
            cover(vec![vec![manual(plain(1), 6100.0)]]),
            (TrackRole::OriginalVocal, Some(vec![original])),
            (TrackRole::CoverVocal, None),
        ],
    );
    let (first, second, original) = (TrackId(1), TrackId(2), TrackId(3));
    assert_eq!(overwritable_note_count(&doc), 7);
    let count = |track, notes: &[u64]| overwritable_note_count_of(&doc, track, &ids(notes));
    assert_eq!(count(first, &[1, 2, 3, 4, 5, 6, 7]), 6);
    assert_eq!(count(first, &[6]), 1, "5 つ持つ音符は 1 個");
    assert_eq!(count(first, &[1, 99]), 1, "知らない音符は数えない");
    assert_eq!(count(first, &[7]), 0);
    assert_eq!(count(first, &[]), 0);
    assert_eq!(count(second, &[1]), 1);
    assert_eq!(count(original, &[1]), 0, "オリジナルのボーカル");
    assert_eq!(count(TrackId(4), &[1]), 0, "解析結果がない");
    assert_eq!(count(TrackId(9), &[1]), 0, "ないトラック");
}

#[test]
fn f1_notes_with_only_other_values_are_not_counted() {
    let mut boundaries = plain(2);
    boundaries.boundaries_edited = true;
    let mut gain = plain(3);
    gain.gain_db.manual = Some(-3.0);
    let mut pitch = plain(4);
    pitch.center.auto = Some(Cents(6000.0));
    let mut timing = plain(5);
    timing.timing.quantize = Some(span(100, 1600));
    let mut held = muted(plain(6));
    held.center.auto = Some(Cents(6000.0));
    held.pitch_correction_held = true;
    let others = vec![muted(plain(1)), boundaries, gain, pitch, timing, held];
    let notes: BTreeSet<NoteId> = ids(&[1, 2, 3, 4, 5, 6, 7]);
    for (extra, expected) in [(plain(7), 0), (manual(plain(7), 6100.0), 1)] {
        let mut all = others.clone();
        all.push(extra);
        let doc = build_doc(hash(1), vec![cover(vec![all])]);
        assert_eq!(overwritable_note_count(&doc), expected);
        assert_eq!(
            overwritable_note_count_of(&doc, TrackId(1), &notes),
            expected
        );
    }
}

// ---- 消す値と残す値 ----

#[test]
fn clear_manual_edits_removes_the_hand_values_and_the_pitch_value() {
    let mut before = all_by_hand(muted(plain(1)), span(100, 1600));
    before.center.auto = Some(Cents(6000.0));
    before.pitch_correction_held = true;
    before.timing.quantize = Some(span(200, 1600));
    before.boundaries_edited = true;
    before.gain_db.manual = Some(-3.0);
    let mut after = before.clone();
    clear_manual_edits(&mut after);
    let mut expected = before.clone();
    expected.center.manual = None;
    expected.center.auto = None;
    expected.pitch_correction_held = false;
    expected.modulation_scale.manual = None;
    expected.drift_scale.manual = None;
    expected.curve_override = None;
    expected.timing.manual = None;
    assert_eq!(after, expected);
}

// ---- F5: 手の値を持たない曲にふつうの補正をかけたのと同じ ----

/// 16 分の線から ±217・±480 フレームの、離れた 1600 フレームの音符 7 つ。 `hand` が真の音符は手の値を持つ
/// (1: 音高、2: カーブ、3: 揺れ、4: ふらつき、5: 開始位置と長さ、7: 5 つとも。 6 は手つかず)。
fn f5_notes(hand: impl Fn(u64) -> bool) -> Vec<Note> {
    let bounds = [
        (7975, 9575),
        (16601, 18201),
        (24096, 25696),
        (33248, 34848),
        (40743, 42343),
        (49369, 50969),
        (56864, 58464),
    ];
    bounds
        .into_iter()
        .zip(1u64..)
        .map(|((start, end), id)| {
            let base = note(id, start, end);
            if !hand(id) {
                return base;
            }
            match id {
                1 => manual(base, 6100.0),
                2 => curved(base),
                3 => modulated(base),
                4 => drifted(base),
                5 => timed_by_hand(base, span(41100, 1800)),
                7 => all_by_hand(base, span(56000, 1500)),
                _ => base,
            }
        })
        .collect()
}

#[test]
fn f5_overwriting_all_equals_correcting_a_song_without_the_hand_values() {
    for previous in [false, true] {
        let mut overwritten = Song::new("ow-f5", vec![f5_notes(|_| true)]);
        let mut reference = Song::new("ow-f5-plain", vec![f5_notes(|_| false)]);
        if previous {
            overwritten.correct(0.5, Eighth);
            reference.correct(0.5, Eighth);
            assert_eq!(overwritten.values(VOCAL)[0], Some((8084, 1600)));
            assert_eq!(overwritten.pitches(VOCAL), [Some(6000.0); 7]);
        }
        let plan = overwrite(&mut overwritten, 1.0, 1.0, Sixteenth);
        reference.correct(1.0, Sixteenth);
        assert!(matches!(
            plan.correction.command,
            Command::OverwriteManualEdits { .. }
        ));
        assert_eq!(
            track_notes(&overwritten.doc, VOCAL),
            track_notes(&reference.doc, VOCAL),
            "{previous}"
        );
        assert_eq!(overwritten.doc.auto_pitch(), reference.doc.auto_pitch());
        assert_eq!(
            overwritten.values(VOCAL),
            [8192, 16384, 24576, 32768, 40960, 49152, 57344].map(|start| Some((start, 1600))),
            "{previous}"
        );
        assert_eq!(overwritten.pitches(VOCAL), [Some(6000.0); 7]);
        assert_eq!(hands(&overwritten.doc, VOCAL), [NO_HAND; 7]);
        for note in track_notes(&overwritten.doc, VOCAL) {
            assert!(!note.pitch_correction_held, "{previous} {}", note.id.0);
        }
    }
}

#[test]
fn f5_overwriting_selected_notes_equals_correcting_them_without_the_hand_values() {
    let selected = [1, 3, 5, 6, 7];
    for previous in [false, true] {
        let mut overwritten = Song::new("ow-f5-sel", vec![f5_notes(|_| true)]);
        let mut reference = Song::new("ow-f5-sel-plain", vec![f5_notes(|id| id == 2 || id == 4)]);
        if previous {
            overwritten.correct(0.5, Eighth);
            reference.correct(0.5, Eighth);
        }
        let plan = overwrite_notes(&mut overwritten, VOCAL, &selected, 0.5, 1.0, Sixteenth);
        reference.correct_notes(VOCAL, &selected, 1.0, Sixteenth);
        assert!(matches!(
            plan.correction.command,
            Command::OverwriteManualEditsOfNotes { .. }
        ));
        assert_eq!(
            track_notes(&overwritten.doc, VOCAL),
            track_notes(&reference.doc, VOCAL),
            "{previous}"
        );
        assert_eq!(overwritten.doc.auto_pitch(), reference.doc.auto_pitch());
        let unselected = |value| previous.then_some(value);
        assert_eq!(
            overwritten.values(VOCAL),
            [
                Some((8192, 1600)),
                unselected((16492, 1600)),
                Some((24576, 1600)),
                unselected((33008, 1600)),
                Some((40960, 1600)),
                Some((49152, 1600)),
                Some((57344, 1600)),
            ],
            "{previous}"
        );
        let kept = previous.then_some(6000.0);
        let half = Some(6020.0);
        assert_eq!(
            overwritten.pitches(VOCAL),
            [half, kept, half, kept, half, half, half],
            "{previous}"
        );
        assert_eq!(
            hands(&overwritten.doc, VOCAL),
            [
                NO_HAND,
                (None, true, None, None, None),
                NO_HAND,
                (None, false, None, Some(0.25), None),
                NO_HAND,
                NO_HAND,
                NO_HAND,
            ],
        );
    }
}

#[test]
fn f5_a_center_fixed_by_correcting_twice_is_removed() {
    let mut song = Song::new("ow-f5-fixed", vec![vec![note(1, 7975, 9575)]]);
    let first = some(song.plan_with(0.5, 1.0, Sixteenth), "1 回目の補正");
    song.apply(&first.command);
    song.edit(VOCAL, |note| note.modulation_scale.manual = Some(0.5));
    song.correct(1.0, Sixteenth);
    let fixed = note_of(&song.doc, VOCAL, 1);
    assert_eq!(fixed.center.manual, Some(Cents(6020.0)), "固定されている");

    overwrite(&mut song, 1.0, 1.0, Sixteenth);
    let after = note_of(&song.doc, VOCAL, 1);
    assert_eq!(after.center.manual, None);
    assert_eq!(after.center.auto, Some(Cents(6000.0)));
    assert_eq!(after.effective_center(), Cents(6000.0));
    assert_eq!(after.modulation_scale.manual, None);
    assert!(!after.pitch_correction_held);
}

// ---- F6: 残す値と無音の音符 ----

#[test]
fn f6_muted_notes_lose_the_hand_values_and_keep_the_rest() {
    let mut first = all_by_hand(muted(note(1, 7975, 9575)), span(8300, 1600));
    first.center.auto = Some(Cents(6025.0));
    first.timing.quantize = Some(span(8100, 1600));
    first.boundaries_edited = true;
    first.gain_db.manual = Some(-3.0);
    let second = timed_by_hand(
        manual(muted(note(2, 16601, 18201)), 6100.0),
        span(16900, 1600),
    );
    let third = manual(note(3, 24096, 25696), 6100.0);
    let mut song = Song::new("ow-f6", vec![vec![first.clone(), second.clone(), third]]);
    let plan = overwrite(&mut song, 1.0, 1.0, Sixteenth);
    assert_eq!(plan.correction.tracks, [result(VOCAL, Corrected, 1, 0)]);

    let mut expected = first;
    expected.center.manual = None;
    expected.center.auto = Some(Cents(6000.0));
    expected.pitch_correction_held = true;
    expected.modulation_scale.manual = None;
    expected.drift_scale.manual = None;
    expected.curve_override = None;
    expected.timing.manual = None;
    assert_eq!(note_of(&song.doc, VOCAL, 1), expected);
    let mut expected = second;
    expected.center.manual = None;
    expected.center.auto = Some(Cents(6000.0));
    expected.pitch_correction_held = true;
    expected.timing.manual = None;
    assert_eq!(note_of(&song.doc, VOCAL, 2), expected);
    // 開始は、手の値の位置ではなく、前の自動の値か `src` の位置
    assert_eq!(song.heard_start(VOCAL, 1), 8100);
    assert_eq!(song.heard_start(VOCAL, 2), 16601);
    assert_eq!(song.values(VOCAL)[2], Some((24576, 1600)));
    assert_eq!(pitch_correction_counts(&plan.cleared).hand_edited, 2);
}

// ---- F7: 1 つの履歴 ----

fn session_notes() -> Vec<Note> {
    vec![
        manual(note(1, 7975, 9575), 6100.0),
        timed_by_hand(modulated(note(2, 16601, 18201)), span(16700, 1600)),
    ]
}

#[test]
fn f7_an_overwrite_is_one_history_entry_that_undoes_and_redoes() {
    for selected in [None, Some([1, 2])] {
        let mut fixture = Fixture::new("ow-f7");
        let before = fixture.install_notes(fixture.source, session_notes());
        let session = &mut fixture.session;
        let timing = settings(1.0, Sixteenth);
        let plan = match selected {
            None => session.plan_overwrite(PitchStrength::Amount(1.0), timing),
            Some(notes) => session.plan_overwrite_of_notes(VOCAL, &ids(&notes), 1.0, timing),
        };
        let plan = some(plan, "上書きの計画");
        assert_eq!(**session.document(), before, "計画は版を変えない");
        assert_eq!(session.history_len(), 0);
        assert_eq!(hands(&plan.cleared, VOCAL), [NO_HAND; 2]);

        assert!(session.apply(plan.correction.command));
        assert_eq!(session.history_len(), 1);
        let after = (**session.document()).clone();
        assert_eq!(hands(&after, VOCAL), [NO_HAND; 2]);
        let first = note_of(&after, VOCAL, 1);
        assert_eq!(first.center.auto, Some(Cents(6000.0)));
        assert_eq!(first.timing.quantize, Some(span(8192, 1600)));

        assert!(session.undo());
        assert_eq!(**session.document(), before);
        assert!(session.redo());
        assert_eq!(**session.document(), after);
    }
}

#[test]
fn there_is_no_overwrite_plan_during_a_transaction() {
    let mut fixture = Fixture::new("ow-transaction");
    fixture.install_notes(fixture.source, session_notes());
    let session = &mut fixture.session;
    let plans = |session: &crate::Session| {
        let timing = settings(1.0, Sixteenth);
        (
            session
                .plan_overwrite(PitchStrength::Amount(1.0), timing)
                .is_some(),
            session
                .plan_overwrite_of_notes(VOCAL, &ids(&[1]), 1.0, timing)
                .is_some(),
        )
    };
    assert_eq!(plans(session), (true, true), "対照");
    assert!(session.begin_transaction());
    assert_eq!(plans(session), (false, false));
}

// ---- F8: 対象と強さ ----

/// 1 は音高を手で直し、2 は手で決めた (音高と揺れも直した)、3 は手つかず。
fn neighbor_notes() -> Vec<Note> {
    vec![
        manual(note(1, 7975, 9575), 6100.0),
        timed_by_hand(
            manual(modulated(note(2, 16601, 18201)), 6150.0),
            span(16700, 1600),
        ),
        note(3, 24096, 25696),
    ]
}

#[test]
fn f8_all_notes_are_corrected_with_the_given_amount_and_strength() {
    let mut song = Song::new("ow-f8-all", vec![neighbor_notes()]);
    let plan = overwrite(&mut song, 0.5, 0.5, Sixteenth);
    assert_eq!(plan.correction.tracks, [result(VOCAL, Corrected, 3, 0)]);
    assert_eq!(
        song.values(VOCAL),
        [Some((8084, 1600)), Some((16492, 1600)), Some((24336, 1600))]
    );
    assert_eq!(song.pitches(VOCAL), [Some(6020.0); 3]);
    assert_eq!(hands(&song.doc, VOCAL), [NO_HAND; 3]);
}

#[test]
fn f8_an_unselected_hand_placed_neighbor_is_not_changed() {
    let mut song = Song::new("ow-f8-neighbor", vec![neighbor_notes()]);
    let neighbor = note_of(&song.doc, VOCAL, 2);
    let plan = overwrite_notes(&mut song, VOCAL, &[1, 3], 0.5, 0.5, Sixteenth);
    assert_eq!(plan.correction.tracks, [result(VOCAL, Corrected, 2, 0)]);
    assert_eq!(note_of(&song.doc, VOCAL, 2), neighbor);
    assert_eq!(
        song.values(VOCAL),
        [Some((8084, 1600)), None, Some((24336, 1600))]
    );
    assert_eq!(song.pitches(VOCAL), [Some(6020.0), None, Some(6020.0)]);
    assert_eq!(hand_values(&note_of(&song.doc, VOCAL, 1)), NO_HAND);
    assert_eq!(pitch_correction_counts(&plan.cleared).hand_edited, 1);
}

#[test]
fn f8_overwriting_one_of_two_joined_hand_placed_notes_keeps_the_other_in_place() {
    // 手で決めた位置が間なくつながった 2 つの音符 (1 の終わりと 2 の始まりが 10600)
    let joined = || {
        vec![
            timed_by_hand(note(1, 8672, 10272), span(9000, 1600)),
            timed_by_hand(note(2, 10272, 11872), span(10600, 1600)),
        ]
    };
    // (上書きする音符, 隣の音符, 隣の手の値, 隣の聞こえる開始)
    for (label, target, neighbor, value, heard) in [
        ("ow-f8-joined-first", 1, 2, span(10600, 1600), 10600),
        ("ow-f8-joined-second", 2, 1, span(9000, 1600), 9000),
    ] {
        let mut song = Song::new(label, vec![joined()]);
        assert_eq!(song.heard_start(VOCAL, neighbor), heard, "前提 {label}");
        overwrite_notes(&mut song, VOCAL, &[target], 1.0, 1.0, Sixteenth);
        assert_eq!(
            note_of(&song.doc, VOCAL, target).timing.manual,
            None,
            "{label}"
        );
        assert_eq!(
            note_of(&song.doc, VOCAL, neighbor).timing.manual,
            Some(value),
            "{label}"
        );
        assert_eq!(song.heard_start(VOCAL, neighbor), heard, "{label}");
    }
}

#[test]
fn f8_selecting_only_a_trailing_short_note_clears_it_without_moving_it() {
    let mut song = Song::new("ow-f8-tail", vec![cluster_notes()]);
    song.correct(1.0, Sixteenth);
    song.edit(VOCAL, |note| {
        if note.id == NoteId(2) {
            note.center.manual = Some(Cents(6100.0));
            note.timing.manual = Some(span(9900, 640));
        }
    });
    assert_eq!(song.heard_start(VOCAL, 2), 9900);
    let before = track_notes(&song.doc, VOCAL);
    let plan = overwrite_notes(&mut song, VOCAL, &[2], 1.0, 0.5, Sixteenth);
    assert_eq!(plan.correction.tracks, [result(VOCAL, Corrected, 0, 0)]);
    assert_eq!(
        song.values(VOCAL),
        [Some((8192, 1600)), Some((9792, 640)), Some((16384, 1600))]
    );
    assert_eq!(hands(&song.doc, VOCAL), [NO_HAND; 3]);
    assert_eq!(song.pitches(VOCAL), [Some(6000.0); 3]);
    assert_eq!(song.heard_start(VOCAL, 2), 9792);
    assert_eq!(note_of(&song.doc, VOCAL, 1), before[0]);
    assert_eq!(note_of(&song.doc, VOCAL, 3), before[2]);
}

#[test]
fn f8_the_counts_of_the_cleared_version_cover_every_track() {
    let hand = |id, start| timed_by_hand(note(id, start, start + 1600), span(start as i64, 1600));
    let first = vec![hand(1, 7975), muted(manual(note(2, 16601, 18201), 6100.0))];
    let second = vec![
        hand(1, 7975),
        muted(curved(note(2, 16601, 18201))),
        muted(note(3, 24096, 25696)),
    ];
    let song = Song::new("ow-f8-counts", vec![first, second]);
    let ordinary = song.plan(1.0, Sixteenth);
    assert_eq!(
        ordinary.tracks,
        [
            result(VOCAL, Corrected, 0, 1),
            result(OTHER, Corrected, 0, 1)
        ]
    );
    let plan = some(plan_all(&song, 1.0, 1.0, Sixteenth), "全体の上書きの計画");
    assert_eq!(
        plan.correction.tracks,
        [
            result(VOCAL, Corrected, 1, 0),
            result(OTHER, Corrected, 1, 0)
        ]
    );
    assert_eq!(pitch_correction_counts(&plan.cleared).hand_edited, 3);
}

// ---- F9: タイミングを補正しないとき ----

/// 1 は音高を手で直し、2 は手で決めた音符。
fn f9_song(label: &str, previous: bool) -> Song {
    let notes = vec![
        note(1, 7975, 9575),
        note(2, 16600, 18200),
        note(3, 24096, 25696),
    ];
    let mut song = Song::new(label, vec![notes]);
    if previous {
        let first = some(song.plan_with(0.5, 1.0, Sixteenth), "前の補正");
        song.apply(&first.command);
        assert_eq!(
            song.values(VOCAL),
            [Some((8192, 1600)), Some((16384, 1600)), Some((24576, 1600))]
        );
    }
    song.edit(VOCAL, |note| {
        if note.id == NoteId(1) {
            note.center.manual = Some(Cents(6100.0));
        }
        if note.id == NoteId(2) {
            note.timing.manual = Some(span(16800, 1600));
        }
    });
    song
}

#[test]
fn f9_without_a_timing_correction_the_hand_and_auto_timing_values_are_removed() {
    let cases = [
        ("0%", 0.0, Sixteenth, Some(0.0), ZeroStrength),
        ("テンポなし", 1.0, Sixteenth, None, NoTempo),
        ("推定できない", 1.0, Auto, Some(0.0), CannotEstimate),
    ];
    for previous in [false, true] {
        for (name, strength, resolution, bar_start, status) in cases {
            let what = format!("{name}、前の値 {previous}");
            let mut song = f9_song("ow-f9", previous);
            song.set_tempo(bar_start);
            let plan = overwrite(&mut song, 1.0, strength, resolution);
            assert_eq!(
                plan.correction.tracks,
                [result(VOCAL, status, 0, 0)],
                "{what}"
            );
            assert_eq!(song.values(VOCAL), [None, None, None], "{what}");
            assert_eq!(hands(&song.doc, VOCAL), [NO_HAND; 3], "{what}");
            assert_eq!(song.pitches(VOCAL), [Some(6000.0); 3], "{what}");
            assert_eq!(song.record(VOCAL), None, "{what}");
        }
    }
}

#[test]
fn f9_overwriting_selected_notes_at_zero_percent_keeps_the_values_of_the_others() {
    let mut song = f9_song("ow-f9-sel-zero", true);
    song.edit(VOCAL, |note| {
        if note.id == NoteId(3) {
            note.center.manual = Some(Cents(6150.0));
            note.timing.manual = Some(span(24700, 1600));
        }
    });
    let unselected = note_of(&song.doc, VOCAL, 3);
    let plan = overwrite_notes(&mut song, VOCAL, &[1, 2], 1.0, 0.0, Sixteenth);
    assert_eq!(plan.correction.tracks, [result(VOCAL, ZeroStrength, 0, 0)]);
    assert_eq!(
        song.values(VOCAL),
        [None, None, Some((24576, 1600))],
        "選んだ音符の自動の値は消え、ほかは残る"
    );
    assert_eq!(
        hands(&song.doc, VOCAL),
        [
            NO_HAND,
            NO_HAND,
            (Some(6150.0), false, None, None, Some((24700, 1600))),
        ]
    );
    assert_eq!(
        song.pitches(VOCAL),
        [Some(6000.0), Some(6000.0), Some(6020.0)]
    );
    assert_eq!(note_of(&song.doc, VOCAL, 3), unselected);
}

#[test]
fn f9_one_percent_writes_the_auto_values() {
    for previous in [false, true] {
        let mut song = f9_song("ow-f9-one", previous);
        let plan = overwrite(&mut song, 1.0, 0.01, Sixteenth);
        assert_eq!(plan.correction.tracks, [result(VOCAL, Corrected, 3, 0)]);
        assert_eq!(
            song.values(VOCAL),
            [Some((7977, 1600)), Some((16598, 1600)), Some((24101, 1600))],
            "{previous}"
        );
        assert_eq!(hands(&song.doc, VOCAL), [NO_HAND; 3]);
        assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
    }
}

#[test]
fn f9_auto_cannot_estimate_19_clusters_and_can_estimate_20() {
    for (count, status) in [(19u64, CannotEstimate), (20, Corrected)] {
        // 4 分の線の 409 フレーム後ろに始まる、離れた音符。 1 は音高、2 は開始位置を手で直す
        let mut notes: Vec<Note> = (1..=count)
            .map(|id| note(id, 4096 * id + 409, 4096 * id + 2009))
            .collect();
        notes[0] = manual(notes[0].clone(), 6100.0);
        notes[1] = timed_by_hand(notes[1].clone(), span(8700, 1600));
        let mut song = Song::new("ow-f9-19", vec![notes]);
        let plan = overwrite(&mut song, 1.0, 1.0, Auto);
        let moved = if status == Corrected { 20 } else { 0 };
        assert_eq!(
            plan.correction.tracks,
            [result(VOCAL, status, moved, 0)],
            "{count}"
        );
        // `自動` では、線の 163.84 フレーム後ろを狙う
        let expected: Vec<_> = (1..=count)
            .map(|id| (status == Corrected).then(|| (4096 * id as i64 + 164, 1600)))
            .collect();
        assert_eq!(song.values(VOCAL), expected, "{count}");
        assert_eq!(hands(&song.doc, VOCAL)[..2], [NO_HAND; 2], "{count}");
    }
}

#[test]
fn f9_without_the_analysis_frames_only_the_pitch_is_corrected() {
    for selected in [false, true] {
        let mut song = f9_song("ow-f9-frames", true);
        song.lose_frames(VOCAL);
        song.set_tempo(Some(0.03125));
        let values = song.values(VOCAL);
        let plan = if selected {
            overwrite_notes(&mut song, VOCAL, &[1], 1.0, 1.0, Sixteenth)
        } else {
            overwrite(&mut song, 1.0, 1.0, Sixteenth)
        };
        assert_eq!(plan.correction.tracks, [result(VOCAL, NoFrames, 0, 0)]);
        assert_eq!(song.values(VOCAL), values, "{selected}");
        assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
        if selected {
            assert_eq!(
                hands(&song.doc, VOCAL),
                [
                    NO_HAND,
                    (None, false, None, None, Some((16800, 1600))),
                    NO_HAND
                ],
            );
            assert_eq!(
                song.pitches(VOCAL),
                [Some(6000.0), Some(6020.0), Some(6020.0)]
            );
        } else {
            assert_eq!(hands(&song.doc, VOCAL), [NO_HAND; 3]);
            assert_eq!(song.pitches(VOCAL), [Some(6000.0); 3]);
        }
    }
}

// ---- 何もしない条件 ----

#[test]
fn there_is_no_overwrite_plan_without_a_target() {
    let song = Song::new("ow-none-plan", vec![neighbor_notes()]);
    assert!(plan_all(&song, 1.0, 1.0, Sixteenth).is_some(), "対照");
    assert!(
        plan_selected(&song, VOCAL, &[1], 1.0, 1.0, Sixteenth).is_some(),
        "対照"
    );
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for (amount, strength) in [(bad, 1.0), (1.0, bad)] {
            assert_eq!(plan_all(&song, amount, strength, Sixteenth), None);
            assert_eq!(
                plan_selected(&song, VOCAL, &[1], amount, strength, Sixteenth),
                None
            );
        }
    }
    for (track, notes) in [
        (VOCAL, &[][..]),
        (VOCAL, &[1, 99][..]),
        (KARAOKE, &[1][..]),
        (OTHER, &[1][..]),
    ] {
        assert_eq!(
            plan_selected(&song, track, notes, 1.0, 1.0, Sixteenth),
            None,
            "{track:?} {notes:?}"
        );
    }
}

#[test]
fn an_overwrite_command_with_a_bad_value_changes_nothing() {
    let song = Song::new("ow-none-command", vec![neighbor_notes()]);
    let apply = |command: Command| command.apply_to(&song.doc, &song.reg.registry);
    let value = Some(span(80, 1600));
    let correction = |quantizes: &[(u64, Option<OutputSpan>)]| TimingCorrection {
        quantizes: quantizes
            .iter()
            .map(|&(id, value)| (NoteId(id), value))
            .collect(),
        record: TimingRecordChange::Keep,
    };
    let all = |amount, timings: Vec<(TrackId, TimingCorrection)>| Command::OverwriteManualEdits {
        pitch: PitchStrength::Amount(amount),
        timings,
    };
    let selected = |track, notes: &[u64], amount, timing| Command::OverwriteManualEditsOfNotes {
        track,
        notes: ids(notes),
        amount,
        timing,
    };
    let good = || correction(&[(1, value)]);
    assert!(apply(all(1.0, vec![(VOCAL, good())])).is_some(), "対照");
    assert!(apply(selected(VOCAL, &[1], 1.0, good())).is_some(), "対照");

    let bad = [
        ("長さ 0", correction(&[(1, Some(span(80, 0)))])),
        ("音符の重複", correction(&[(1, value), (1, value)])),
        ("知らない音符", correction(&[(99, value)])),
    ];
    for (name, timing) in bad {
        assert_eq!(
            apply(all(1.0, vec![(VOCAL, timing.clone())])),
            None,
            "{name}"
        );
        assert_eq!(apply(selected(VOCAL, &[1], 1.0, timing)), None, "{name}");
    }
    assert_eq!(apply(all(1.0, vec![(KARAOKE, good())])), None, "対象でない");
    assert_eq!(
        apply(all(1.0, vec![(VOCAL, good()), (VOCAL, good())])),
        None,
        "トラックの重複"
    );
    assert_eq!(apply(all(f64::NAN, Vec::new())), None);
    assert_eq!(apply(selected(VOCAL, &[1], f64::NAN, keep_timing())), None);
    for (track, notes) in [
        (VOCAL, &[][..]),
        (VOCAL, &[1, 99][..]),
        (KARAOKE, &[1][..]),
        (OTHER, &[1][..]),
    ] {
        assert_eq!(
            apply(selected(track, notes, 1.0, keep_timing())),
            None,
            "{track:?} {notes:?}"
        );
    }
}

#[test]
fn the_same_overwrite_twice_changes_nothing_the_second_time() {
    for selected in [false, true] {
        let mut notes = neighbor_notes();
        notes.push(muted(manual(note(4, 33248, 34848), 6100.0)));
        let mut song = Song::new("ow-twice", vec![notes]);
        let plan = if selected {
            overwrite_notes(&mut song, VOCAL, &[1, 4], 1.0, 1.0, Sixteenth)
        } else {
            overwrite(&mut song, 1.0, 1.0, Sixteenth)
        };
        let again = plan
            .correction
            .command
            .apply_to(&song.doc, &song.reg.registry);
        assert_eq!(again, None, "{selected}");
        // 補正後の版から求め直した計画でも、何も変わらない
        let replanned = if selected {
            plan_selected(&song, VOCAL, &[1, 4], 1.0, 1.0, Sixteenth)
        } else {
            plan_all(&song, 1.0, 1.0, Sixteenth)
        };
        let replanned = some(replanned, "求め直した計画");
        let again = replanned
            .correction
            .command
            .apply_to(&song.doc, &song.reg.registry);
        assert_eq!(again, None, "求め直した {selected}");
    }
}

#[test]
fn a_track_without_a_registered_source_keeps_its_hand_values() {
    let mut song = Song::new("ow-source", vec![neighbor_notes(), neighbor_notes()]);
    let found = song.doc.tracks().iter().find(|t| t.id == OTHER);
    let mut track = (**some(found, "トラック")).clone();
    track.source = hash(9);
    song.doc = some(song.doc.with_track_replaced(track), "置き換え");
    let before = track_notes(&song.doc, OTHER);
    assert_eq!(plan_selected(&song, OTHER, &[1], 1.0, 1.0, Sixteenth), None);
    let command = Command::OverwriteManualEditsOfNotes {
        track: OTHER,
        notes: ids(&[1]),
        amount: 1.0,
        timing: keep_timing(),
    };
    assert_eq!(command.apply_to(&song.doc, &song.reg.registry), None);

    let plan = overwrite(&mut song, 1.0, 1.0, Sixteenth);
    assert_eq!(plan.correction.tracks, [result(VOCAL, Corrected, 3, 0)]);
    assert_eq!(track_notes(&plan.cleared, OTHER), before);
    assert_eq!(hands(&plan.cleared, VOCAL), [NO_HAND; 3]);
    assert_eq!(track_notes(&song.doc, OTHER), before);
    assert_eq!(hands(&song.doc, VOCAL), [NO_HAND; 3]);
}

#[test]
fn an_overwrite_is_a_user_operation_outside_transactions() {
    let commands = [
        Command::OverwriteManualEdits {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new(),
        },
        Command::OverwriteManualEditsOfNotes {
            track: VOCAL,
            notes: ids(&[1]),
            amount: 1.0,
            timing: keep_timing(),
        },
    ];
    for command in commands {
        assert_eq!(command.setting_target(), None, "{command:?}");
        assert!(command.clears_alignment_reports(), "{command:?}");
    }
}

// ---- 受け入れ条件 2: ふつうの補正は手の値を変えない ----

#[test]
fn an_ordinary_correction_keeps_the_five_hand_values() {
    let expected: [HandValues; 7] = [
        (Some(6100.0), false, None, None, None),
        (None, true, None, None, None),
        (None, false, Some(0.5), None, None),
        (None, false, None, Some(0.25), None),
        (None, false, None, None, Some((41100, 1800))),
        NO_HAND,
        (
            Some(6100.0),
            true,
            Some(0.5),
            Some(0.25),
            Some((56000, 1500)),
        ),
    ];
    let mut song = Song::new("ow-ordinary", vec![f5_notes(|_| true)]);
    song.correct(1.0, Sixteenth);
    assert_eq!(hands(&song.doc, VOCAL), expected);
    let mut song = Song::new("ow-ordinary-sel", vec![f5_notes(|_| true)]);
    song.correct_notes(VOCAL, &[1, 2, 3, 4, 5, 6, 7], 1.0, Sixteenth);
    assert_eq!(hands(&song.doc, VOCAL), expected);
}

// ---- f211: 音の高さを補正しない上書き ----

#[test]
fn overwrite_off_clears_manual_edits_and_only_corrects_timing() {
    // 無音の音符は、手の値がすべてあり、残る値 (無音、境界の印、音量) も持つ
    let mut first = all_by_hand(muted(note(1, 7975, 9575)), span(8300, 1600));
    first.boundaries_edited = true;
    first.gain_db.manual = Some(-3.0);
    let second = all_by_hand(note(2, 16601, 18201), span(16900, 1600));
    let mut song = Song::new("ow-off", vec![vec![first, second]]);
    let previous = some(song.plan_with(0.5, 0.5, Eighth), "前の補正");
    song.apply(&previous.command);
    let before = track_notes(&song.doc, VOCAL);
    assert_eq!(before[0].center.auto, Some(Cents(6020.0)), "前の補正がある");

    let plan = plan_overwrite(
        &song.doc,
        &song.reg.registry,
        &song.store,
        PitchStrength::Off,
        settings(1.0, Sixteenth),
    );
    let plan = some(plan, "全体の上書きの計画");
    assert!(matches!(
        plan.correction.command,
        Command::OverwriteManualEdits {
            pitch: PitchStrength::Off,
            ..
        }
    ));
    assert_eq!(plan.correction.tracks, [result(VOCAL, Corrected, 1, 0)]);
    song.apply(&plan.correction.command);

    let mut expected = before;
    for note in &mut expected {
        note.center.manual = None;
        note.center.auto = None;
        note.pitch_correction_held = false;
        note.modulation_scale.manual = None;
        note.drift_scale.manual = None;
        note.curve_override = None;
        note.timing.manual = None;
    }
    expected[1].timing.quantize = Some(span(16384, 1600));
    assert_eq!(track_notes(&song.doc, VOCAL), expected);
    assert_eq!(song.record(VOCAL), Some(timing_record(0.0, Sixteenth)));
}
