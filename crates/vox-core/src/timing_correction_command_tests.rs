//! 補正の 4 つのコマンドが書く、タイミングの値と記録のテスト (f139 の V8 のコマンドの部分と、補正の数)。
//! 期待値は literal。 コマンドは渡された値を書くだけなので、値は限界や線と合っていなくてよい。
//! 目標の高さは C 長調で 6040 -> 6000、6140 -> 6200。

use crate::PitchStrength;
use std::sync::Arc;

use crate::pitch_correction_tests::{
    Fixture, applied, apply_all, apply_notes, auto_of, build_doc, c_major, clear_notes, cover,
    curved, hash, held, ids, manual, muted, note, note_of, phrase_arcs, record, rejected, some,
    track_notes,
};
use crate::{
    AutoPitchRecord, BeatResolution, Cents, Command, Document, FrameCount, MusicalKey, Note,
    NoteId, OutputSpan, Seconds, TempoSection, TempoSections, TimingCorrection, TimingRecord,
    TimingRecordChange, TrackCorrection, TrackFrame, TrackId, TrackRole, pitch_correction_counts,
};

const T1: TrackId = TrackId(1);
const T2: TrackId = TrackId(2);

// ---- 組み立て ----

fn span(start: i64, len: u64) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

/// BPM `bpm` の区切り 1 つと、細かさ `resolution` のタイミングの記録。
fn timing_record(bpm: f64, resolution: BeatResolution) -> TimingRecord {
    let section = TempoSection {
        start: None,
        bpm,
        bar_start: Seconds(0.0),
        on_detected_beats: false,
    };
    TimingRecord::new(
        some(TempoSections::new(vec![section]), "区切り"),
        resolution,
    )
}

fn old_timing() -> TimingRecord {
    timing_record(120.0, BeatResolution::Eighth)
}

fn new_timing() -> TimingRecord {
    timing_record(90.0, BeatResolution::Sixteenth)
}

/// 曲のキー (C 長調) で補正した記録。 トラックごとのタイミングの記録を指定する。
fn recorded(
    entries: &[(TrackId, Option<TimingRecord>)],
    reanalyzed: bool,
) -> Option<AutoPitchRecord> {
    Some(AutoPitchRecord {
        tracks: entries
            .iter()
            .map(|(id, timing)| {
                let correction = TrackCorrection {
                    key: Some(c_major()),
                    timing: timing.clone(),
                };
                (*id, correction)
            })
            .collect(),
        reanalyzed,
    })
}

fn quantized(mut note: Note, value: OutputSpan) -> Note {
    note.timing.quantize = Some(value);
    note
}

fn timed_by_hand(mut note: Note, value: OutputSpan) -> Note {
    note.timing.manual = Some(value);
    note
}

fn auto_pitched(mut note: Note, value: f64) -> Note {
    note.center.auto = Some(Cents(value));
    note
}

fn quantize_of(doc: &Document, track: TrackId, id: u64) -> Option<OutputSpan> {
    note_of(doc, track, id).timing.quantize
}

fn record_change(timing: TimingRecord) -> TimingRecordChange {
    TimingRecordChange::Set(Some(timing))
}

fn values(quantizes: &[(u64, Option<OutputSpan>)], record: TimingRecordChange) -> TimingCorrection {
    TimingCorrection {
        quantizes: quantizes
            .iter()
            .map(|&(id, value)| (NoteId(id), value))
            .collect(),
        record,
    }
}

fn apply_all_timed(amount: f64, timings: Vec<(TrackId, TimingCorrection)>) -> Command {
    Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(amount),
        timings,
    }
}

fn apply_notes_timed(track: TrackId, notes: &[u64], timing: TimingCorrection) -> Command {
    Command::ApplyPitchCorrectionToNotes {
        track,
        notes: ids(notes),
        amount: 1.0,
        timing: Some(timing),
    }
}

fn clear_notes_timed(
    track: TrackId,
    notes: &[u64],
    quantizes: &[(u64, Option<OutputSpan>)],
) -> Command {
    Command::ClearPitchCorrectionOfNotes {
        track,
        notes: ids(notes),
        quantizes: values(quantizes, TimingRecordChange::Keep).quantizes,
    }
}

/// 歌ってみたボーカル 2 つ (トラック 1 は音符 1・2、トラック 2 は音符 11) で、曲のキーが C 長調。
fn two_tracks() -> Document {
    build_doc(
        hash(1),
        vec![
            cover(vec![vec![note(1, 6040.0), note(2, 6140.0)]]),
            cover(vec![vec![note(11, 6040.0)]]),
        ],
    )
    .with_key(Some(c_major()))
}

// ---- 1 回の操作 ----

#[test]
fn apply_writes_pitch_and_timing_in_one_version() {
    let mut fixture = Fixture::new("timing-apply-all");
    let doc = fixture.install(
        build_doc(
            fixture.source,
            vec![
                cover(vec![vec![note(1, 6040.0), note(2, 6140.0)]]),
                cover(vec![vec![note(11, 6040.0)]]),
            ],
        )
        .with_key(Some(c_major())),
    );
    let command = apply_all_timed(
        1.0,
        vec![
            (
                T1,
                values(
                    &[(1, Some(span(10_100, 4800)))],
                    record_change(old_timing()),
                ),
            ),
            (
                T2,
                values(
                    &[(11, Some(span(110_200, 4700)))],
                    record_change(new_timing()),
                ),
            ),
        ],
    );
    // 履歴が 1 段だけ増え、1 回の Undo で音高とタイミングの両方が戻る
    let after = fixture.assert_one_step_and_one_undo(command, &doc);

    assert_eq!(auto_of(&after, T1, 1), Some(6000.0));
    assert_eq!(auto_of(&after, T1, 2), Some(6200.0));
    assert_eq!(auto_of(&after, T2, 11), Some(6000.0));
    assert_eq!(quantize_of(&after, T1, 1), Some(span(10_100, 4800)));
    assert_eq!(quantize_of(&after, T1, 2), None, "値を渡さない音符");
    assert_eq!(quantize_of(&after, T2, 11), Some(span(110_200, 4700)));
    let both = [(T1, Some(old_timing())), (T2, Some(new_timing()))];
    assert_eq!(after.auto_pitch(), recorded(&both, false).as_ref());
}

#[test]
fn a_track_without_a_registered_source_still_gets_the_given_timing_values() {
    // 音源の登録簿にあるのは `hash(1)` だけ。 トラック 2 は音高を変えないが、渡された値は書く
    let doc = build_doc(
        hash(9),
        vec![cover(vec![vec![note(11, 6040.0), note(12, 6040.0)]])],
    )
    .with_key(Some(c_major()));
    let command = apply_all_timed(
        1.0,
        vec![(
            T1,
            values(
                &[(11, Some(span(110_200, 4800)))],
                record_change(new_timing()),
            ),
        )],
    );
    let new = applied(&command, &doc);
    assert_eq!(auto_of(&new, T1, 11), None);
    assert_eq!(quantize_of(&new, T1, 11), Some(span(110_200, 4800)));
    assert_eq!(quantize_of(&new, T1, 12), None);
    assert_eq!(
        new.auto_pitch(),
        recorded(&[(T1, Some(new_timing()))], false).as_ref()
    );
}

// ---- 値を渡さない ----

#[test]
fn without_timing_values_the_quantize_and_the_record_stay() {
    let notes = vec![
        quantized(auto_pitched(note(1, 6040.0), 6020.0), span(10_100, 4800)),
        quantized(note(2, 6140.0), span(20_200, 4700)),
    ];
    let doc = build_doc(hash(1), vec![cover(vec![notes])])
        .with_key(Some(c_major()))
        .with_auto_pitch(recorded(&[(T1, Some(old_timing()))], true));
    let assert_quantizes_stay = |new: &Document| {
        assert_eq!(quantize_of(new, T1, 1), Some(span(10_100, 4800)));
        assert_eq!(quantize_of(new, T1, 2), Some(span(20_200, 4700)));
    };

    let full = applied(&apply_all(1.0), &doc);
    assert_quantizes_stay(&full);
    assert_eq!(auto_of(&full, T1, 1), Some(6000.0));
    assert_eq!(auto_of(&full, T1, 2), Some(6200.0));
    assert_eq!(
        full.auto_pitch(),
        recorded(&[(T1, Some(old_timing()))], false).as_ref()
    );

    let selected = applied(&apply_notes(T1, &[2], 1.0), &doc);
    assert_quantizes_stay(&selected);
    assert_eq!(auto_of(&selected, T1, 1), Some(6020.0));
    assert_eq!(auto_of(&selected, T1, 2), Some(6200.0));
    assert_eq!(selected.auto_pitch(), doc.auto_pitch());

    let cleared = applied(&clear_notes(T1, &[1]), &doc);
    assert_quantizes_stay(&cleared);
    assert_eq!(auto_of(&cleared, T1, 1), None);
    assert_eq!(cleared.auto_pitch(), doc.auto_pitch());
}

// ---- 全体の取り消し ----

/// カーブを描いた音符、無音の音符、手で決めた音符。 `pitch` は音高の自動の値、`timing` はタイミングの自動の値を持たせるか。
fn three_kinds(first_id: u64, pitch: bool, timing: bool) -> Vec<Note> {
    let kinds = [
        curved(note(first_id, 6040.0)),
        muted(note(first_id + 1, 6040.0)),
        timed_by_hand(
            manual(note(first_id + 2, 6040.0), 6050.0),
            span(5_000, 4800),
        ),
    ];
    kinds
        .into_iter()
        .map(|mut note| {
            if pitch {
                note.center.auto = Some(Cents(6020.0));
            }
            if timing {
                note.timing.quantize = Some(span(note.id.0 as i64 * 10_000 + 100, 4800));
            }
            note
        })
        .collect()
}

/// `doc` の音符から、音高とタイミングの自動の値だけを消したもの。
fn without_autos(doc: &Document, track: TrackId) -> Vec<Note> {
    track_notes(doc, track)
        .into_iter()
        .map(|mut note| {
            note.center.auto = None;
            note.timing.quantize = None;
            note
        })
        .collect()
}

#[test]
fn clear_all_removes_every_quantize_and_the_record() {
    let version = |pitch: bool, timing: bool, entry: Option<AutoPitchRecord>| {
        build_doc(
            hash(1),
            vec![
                cover(vec![three_kinds(1, pitch, timing)]),
                cover(vec![three_kinds(11, pitch, timing)]),
            ],
        )
        .with_auto_pitch(entry)
    };
    let entry = || recorded(&[(T1, Some(old_timing()))], false);
    for (name, doc) in [
        ("音高の値だけ", version(true, false, None)),
        ("タイミングの値だけ", version(false, true, None)),
        ("両方と記録", version(true, true, entry())),
    ] {
        let new = applied(&Command::ClearPitchCorrection, &doc);
        for track in [T1, T2] {
            assert_eq!(
                track_notes(&new, track),
                without_autos(&doc, track),
                "{name}: {track:?}"
            );
        }
        assert_eq!(new.auto_pitch(), None, "{name}");
    }

    // 記録だけの版は記録を消し、トラックは変えない
    let record_only = version(false, false, entry());
    let new = applied(&Command::ClearPitchCorrection, &record_only);
    assert_eq!(new.auto_pitch(), None);
    assert!(Arc::ptr_eq(&record_only.tracks()[0], &new.tracks()[0]));
    assert!(Arc::ptr_eq(&record_only.tracks()[1], &new.tracks()[1]));
}

#[test]
fn clear_all_is_one_history_step_and_one_undo_for_pitch_and_timing() {
    let entry = || recorded(&[(T1, Some(old_timing()))], false);
    // (名前, ラベル, 音高の値, タイミングの値, 記録)
    for (name, label, pitch, timing, record) in [
        ("両方と記録", "timing-clear-all", true, true, entry()),
        (
            "タイミングの値だけ",
            "timing-clear-values",
            false,
            true,
            None,
        ),
        ("記録だけ", "timing-clear-record", false, false, entry()),
    ] {
        let mut fixture = Fixture::new(label);
        let doc = fixture.install(
            build_doc(
                fixture.source,
                vec![cover(vec![three_kinds(1, pitch, timing)])],
            )
            .with_auto_pitch(record),
        );
        let after = fixture.assert_one_step_and_one_undo(Command::ClearPitchCorrection, &doc);
        assert_eq!(auto_of(&after, T1, 1), None, "{name}");
        assert_eq!(quantize_of(&after, T1, 1), None, "{name}");
        assert_eq!(after.auto_pitch(), None, "{name}");
    }
}

// ---- 選んだ音符 ----

#[test]
fn apply_to_notes_writes_values_of_unselected_notes_and_the_record() {
    let doc = build_doc(
        hash(1),
        vec![cover(vec![
            vec![note(1, 6040.0), note(2, 6040.0)],
            vec![quantized(note(3, 6040.0), span(30_300, 4800))],
            vec![note(4, 6040.0)],
        ])],
    )
    .with_key(Some(c_major()));
    let timing = values(
        &[(2, Some(span(20_200, 4700))), (3, None)],
        record_change(old_timing()),
    );
    let new = applied(&apply_notes_timed(T1, &[1], timing), &doc);

    // 音高は選んだ音符だけ、タイミングは渡した音符だけが変わる
    assert_eq!(auto_of(&new, T1, 1), Some(6000.0));
    assert_eq!(auto_of(&new, T1, 2), None);
    assert_eq!(auto_of(&new, T1, 3), None);
    assert_eq!(quantize_of(&new, T1, 1), None);
    assert_eq!(quantize_of(&new, T1, 2), Some(span(20_200, 4700)));
    assert_eq!(quantize_of(&new, T1, 3), None);
    assert!(Arc::ptr_eq(
        &phrase_arcs(&doc, T1)[2],
        &phrase_arcs(&new, T1)[2]
    ));
    assert_eq!(
        new.auto_pitch(),
        recorded(&[(T1, Some(old_timing()))], false).as_ref()
    );
}

#[test]
fn record_keep_and_set() {
    let previous = recorded(&[(T1, Some(old_timing())), (T2, Some(old_timing()))], false);
    let doc = two_tracks().with_auto_pitch(previous);
    let records = |first: Option<TimingRecord>, second: Option<TimingRecord>| {
        recorded(&[(T1, first), (T2, second)], false)
    };
    let cases = [
        (
            TimingRecordChange::Keep,
            records(Some(old_timing()), Some(old_timing())),
        ),
        (
            record_change(new_timing()),
            records(Some(new_timing()), Some(old_timing())),
        ),
        (
            TimingRecordChange::Set(None),
            records(None, Some(old_timing())),
        ),
    ];
    for (change, expected) in cases {
        // 全体の補正。 値を渡さないトラック 2 の記録は残る
        let full = applied(
            &apply_all_timed(1.0, vec![(T1, values(&[], change.clone()))]),
            &doc,
        );
        assert_eq!(full.auto_pitch(), expected.as_ref(), "全体 {change:?}");
        // 選んだ音符の補正
        let selected = applied(
            &apply_notes_timed(T1, &[1], values(&[], change.clone())),
            &doc,
        );
        assert_eq!(selected.auto_pitch(), expected.as_ref(), "選択 {change:?}");
    }

    // 記録がまったくない版。 `Keep` は「なし」、`Set` は足すトラックの記録に入る
    let bare = two_tracks();
    let keep = values(&[], TimingRecordChange::Keep);
    let full = applied(&apply_all_timed(1.0, vec![(T1, keep)]), &bare);
    assert_eq!(full.auto_pitch(), records(None, None).as_ref());
    let set = values(&[], record_change(new_timing()));
    let selected = applied(&apply_notes_timed(T1, &[1], set.clone()), &bare);
    assert_eq!(
        selected.auto_pitch(),
        recorded(&[(T1, Some(new_timing()))], false).as_ref()
    );
    // 音符が変わらず、記録だけが変わるときも、新しい版になる
    let again = applied(
        &apply_notes_timed(T1, &[1], values(&[], record_change(old_timing()))),
        &selected,
    );
    assert_eq!(
        again.auto_pitch(),
        recorded(&[(T1, Some(old_timing()))], false).as_ref()
    );
    // 何も変わらなければ版は増えない
    rejected(&apply_notes_timed(T1, &[1], set), &selected);
}

#[test]
fn clear_of_notes_writes_the_given_values_and_keeps_the_record() {
    let notes = vec![
        quantized(auto_pitched(note(1, 6040.0), 6020.0), span(10_100, 4800)),
        quantized(auto_pitched(note(2, 6040.0), 6020.0), span(20_100, 4800)),
        quantized(note(3, 6040.0), span(30_100, 4800)),
    ];
    let doc = build_doc(hash(1), vec![cover(vec![notes])])
        .with_auto_pitch(recorded(&[(T1, Some(old_timing()))], true));
    let command = clear_notes_timed(T1, &[1], &[(1, None), (2, Some(span(20_200, 4700)))]);
    let new = applied(&command, &doc);

    assert_eq!(auto_of(&new, T1, 1), None);
    assert_eq!(quantize_of(&new, T1, 1), None);
    assert_eq!(auto_of(&new, T1, 2), Some(6020.0), "選んでいない音符の音高");
    assert_eq!(quantize_of(&new, T1, 2), Some(span(20_200, 4700)));
    assert_eq!(note_of(&new, T1, 3), note_of(&doc, T1, 3));
    assert_eq!(new.auto_pitch(), doc.auto_pitch());
}

// ---- 不正な値 ----

#[test]
fn a_bad_timing_value_changes_nothing() {
    // トラック 3 は解析のない歌ってみたボーカル、4 は解析を持つカラオケ
    let doc = build_doc(
        hash(1),
        vec![
            cover(vec![vec![
                auto_pitched(note(1, 6040.0), 6020.0),
                note(2, 6040.0),
            ]]),
            cover(vec![vec![note(11, 6040.0)]]),
            (TrackRole::CoverVocal, None),
            (TrackRole::Karaoke, Some(vec![vec![note(21, 6040.0)]])),
        ],
    );
    let good = |id: u64| (id, Some(span(100, 4800)));
    let keep =
        |quantizes: &[(u64, Option<OutputSpan>)]| values(quantizes, record_change(new_timing()));

    // 対照: 正しい値は適用できる
    applied(&apply_all_timed(1.0, vec![(T1, keep(&[good(1)]))]), &doc);
    applied(&apply_notes_timed(T1, &[1], keep(&[good(2)])), &doc);
    applied(&clear_notes_timed(T1, &[1], &[good(2)]), &doc);

    // 値が不正 (長さ 0、ドキュメントにない音符、別のトラックの音符、音符の重複)
    let bad_values: [&[(u64, Option<OutputSpan>)]; 4] = [
        &[(1, Some(span(100, 4800))), (2, Some(span(100, 0)))],
        &[(1, Some(span(100, 4800))), (99, None)],
        &[(1, Some(span(100, 4800))), (11, None)],
        &[(2, Some(span(100, 4800))), (2, None)],
    ];
    for bad in bad_values {
        rejected(&apply_all_timed(1.0, vec![(T1, keep(bad))]), &doc);
        rejected(&apply_notes_timed(T1, &[1], keep(bad)), &doc);
        rejected(&clear_notes_timed(T1, &[1], bad), &doc);
    }

    // 対象でないトラック (ドキュメントにない、解析がない、カラオケ)。 ほかのトラックの値が正しくても何もしない
    for track in [TrackId(99), TrackId(3), TrackId(4)] {
        let command = apply_all_timed(1.0, vec![(T1, keep(&[good(1)])), (track, keep(&[]))]);
        rejected(&command, &doc);
    }
    // トラックの重複
    let command = apply_all_timed(1.0, vec![(T1, keep(&[good(1)])), (T1, keep(&[good(2)]))]);
    rejected(&command, &doc);
}

// ---- 音高はタイミングによらない ----

#[test]
fn pitch_values_do_not_depend_on_the_timing_values() {
    let notes = vec![
        note(1, 6040.0),
        manual(note(2, 6140.0), 6150.0),
        muted(note(3, 6040.0)),
        held(muted(auto_pitched(note(4, 6040.0), 6020.0))),
        muted(auto_pitched(note(5, 6040.0), 6020.0)),
    ];
    let doc = build_doc(hash(1), vec![cover(vec![notes])]).with_key(Some(c_major()));
    let all_notes: Vec<(u64, Option<OutputSpan>)> = (1..=5)
        .map(|id| (id, Some(span(id as i64 * 7, 100))))
        .collect();
    let other: Vec<(u64, Option<OutputSpan>)> = vec![(2, Some(span(9_999, 1))), (4, None)];
    let pitches = |doc: &Document| -> Vec<(Option<Cents>, Option<Cents>, bool)> {
        track_notes(doc, T1)
            .iter()
            .map(|n| (n.center.auto, n.center.manual, n.pitch_correction_held))
            .collect()
    };
    let full = |quantizes: &[(u64, Option<OutputSpan>)]| {
        let timing = values(quantizes, record_change(new_timing()));
        pitches(&applied(&apply_all_timed(1.0, vec![(T1, timing)]), &doc))
    };
    let selected = |quantizes: &[(u64, Option<OutputSpan>)]| {
        let timing = values(quantizes, record_change(new_timing()));
        pitches(&applied(&apply_notes_timed(T1, &[1, 2, 5], timing), &doc))
    };
    let plain_full = pitches(&applied(&apply_all(1.0), &doc));
    let plain_selected = pitches(&applied(&apply_notes(T1, &[1, 2, 5], 1.0), &doc));
    for quantizes in [&all_notes, &other] {
        assert_eq!(full(quantizes), plain_full);
        assert_eq!(selected(quantizes), plain_selected);
    }
}

// ---- 補正の数 ----

#[test]
fn clearable_counts_notes_with_pitch_or_timing_values() {
    let value = span(100, 4800);
    let notes = vec![
        auto_pitched(note(1, 6040.0), 6020.0),
        quantized(note(2, 6040.0), value),
        quantized(auto_pitched(note(3, 6040.0), 6020.0), value),
        note(4, 6040.0),
        // 音高の補正の値がなく、手で決めた高さを持つ。 `clearable_kept` は音高の補正の値を持つ音符だけを数える
        quantized(manual(note(5, 6040.0), 6050.0), value),
        auto_pitched(manual(note(6, 6040.0), 6050.0), 6020.0),
    ];
    let doc = build_doc(hash(1), vec![cover(vec![notes])]);
    let counts = pitch_correction_counts(&doc);
    assert_eq!(counts.clearable, 5);
    assert_eq!(counts.clearable_kept, 1);
}

#[test]
fn can_clear_needs_a_pitch_value_a_timing_value_or_a_record() {
    let key: Option<MusicalKey> = None;
    let of = |notes: Vec<Note>| build_doc(hash(1), vec![cover(vec![notes])]);
    let can_clear = |doc: &Document| pitch_correction_counts(doc).can_clear(doc);

    assert!(!can_clear(&of(vec![note(1, 6040.0)])), "値も記録もない");
    assert!(
        can_clear(&of(vec![auto_pitched(note(1, 6040.0), 6020.0)])),
        "音高だけ"
    );
    assert!(
        can_clear(&of(vec![quantized(note(1, 6040.0), span(100, 4800))])),
        "タイミングだけ"
    );
    let record_only = of(vec![note(1, 6040.0)]).with_auto_pitch(record(&[(T1, key)], false));
    assert!(can_clear(&record_only), "記録だけ");
}
