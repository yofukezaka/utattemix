//! 音符のコマンドの対象を絞る変更のテスト (f086 の N1〜N3)。
//! `ClearNoteCurves` の検索の回数 (N1)、`replace_notes` が対象を含まないフレーズを複製しないこと (N2)、
//! 13 のコマンドの結果が、対象を取らない今までの `replace_notes` (凍結した写し) と同じこと (N3)。

use std::collections::{BTreeSet, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use vox_model::{CurveOverride, CurveSpan, corrected_center, correction_target};

use crate::command::{
    NOTE_ID_VISITS, NOTE_SEQUENCE_CLONES, NoteTargets, cover_vocal_analysis, replace_notes,
};
use crate::pitch_correction::{clear_correction, selected_analysis, write_correction};
use crate::test_support::{TestRegistry, key_of, registry_with};
use crate::{
    AnalysisHash, Cents, Command, Document, FrameCount, KeyMode, Layered, MusicalKey, Note, NoteId,
    NoteScaleKind, OutputSpan, Phrase, SourceFrame, SourceHash, SourceRange, TimingCorrection,
    TimingLayers, TimingRecordChange, TrackFrame, TrackId, TrackRole, VocalAnalysis,
};

const T1: TrackId = TrackId(1);

/// `Option` の中身。 `None` ならテストを失敗させる。
fn some<T>(value: Option<T>, what: &str) -> T {
    assert!(value.is_some(), "{what}");
    value.unwrap()
}

fn unit_layer() -> Layered<f64> {
    Layered {
        base: 1.0,
        auto: None,
        manual: None,
    }
}

/// 元音源 `id * 10_000` から 4800 フレームの音符。 解析値の中心音高は `base`。
fn note(id: u64, base: f64) -> Note {
    let start = id * 10_000;
    let end = start + 4800;
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Layered {
            base: Cents(base),
            auto: None,
            manual: None,
        },
        modulation_scale: unit_layer(),
        drift_scale: unit_layer(),
        gain_db: Layered {
            base: 0.0,
            auto: None,
            manual: None,
        },
        confidence: 0.75,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(end - start),
            },
            quantize: None,
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

fn curved(mut note: Note) -> Note {
    let start = note.src.start.0;
    let span = some(
        CurveSpan::new(vec![
            (SourceFrame(start + 100), Cents(0.0)),
            (SourceFrame(start + 200), Cents(10.0)),
        ]),
        "区間",
    );
    note.curve_override = Some(some(CurveOverride::new(vec![span], note.src), "カーブ"));
    note
}

/// 補正の保留の印を付けた、手で直した (ミュートした) 音符。 不変条件を満たす。
fn held_muted(mut note: Note) -> Note {
    note.muted = true;
    note.center.auto = Some(Cents(note.center.base.0 + 10.0));
    note.pitch_correction_held = true;
    note
}

fn analysis_of(phrases: Vec<Vec<Note>>) -> VocalAnalysis {
    let next = phrases
        .iter()
        .flatten()
        .map(|note| note.id.0)
        .max()
        .unwrap_or(0)
        + 1;
    VocalAnalysis {
        frames: AnalysisHash([0xab; 32]),
        phrases: phrases
            .into_iter()
            .map(|notes| Arc::new(some(Phrase::new(notes), "フレーズ")))
            .collect(),
        next_note_id: NoteId(next),
    }
}

/// 歌ってみたボーカルのトラック 1 を持つドキュメント。 キーは C 長調。
fn doc_with(phrases: Vec<Vec<Note>>) -> Document {
    let doc = Document::new()
        .with_track_added(TrackRole::CoverVocal, SourceHash([1; 32]), "a".to_string())
        .with_key(Some(key_of(0, KeyMode::Major)));
    some(
        doc.with_track_analysis(T1, Some(analysis_of(phrases))),
        "解析結果の設定",
    )
}

/// 手で直した中心音高 (`manual`) を持つ音符。
fn with_manual(mut note: Note, value: f64) -> Note {
    note.center.manual = Some(Cents(value));
    note
}

/// 開始位置と長さの手の値 (`timing.manual`) を持つ音符。
fn with_timing(mut note: Note) -> Note {
    note.timing.manual = Some(timing_of(note.id.0));
    note
}

/// 開始位置と長さの自動の値 (`timing.quantize`) を持つ音符。
fn with_quantize(mut note: Note) -> Note {
    note.timing.quantize = Some(timing_of(note.id.0));
    note
}

/// 音符 `id` に書く開始位置と長さ。
fn timing_of(id: u64) -> OutputSpan {
    OutputSpan {
        start: TrackFrame((id * 10_000) as i64 + 100),
        len: FrameCount(4000),
    }
}

/// フレーズ 3 つ: [1, 2]・[3, 4]・[5]。 音符 1 は描いたカーブと手動の中心音高付き、音符 2 と 5 は保留の印付き (手で直した)、
/// 音符 3 は描いたカーブとタイミングの自動の値付き、音符 4 は手動の中心音高と手の開始位置・長さ付き。
fn standard_doc() -> Document {
    doc_with(vec![
        vec![
            with_manual(curved(note(1, 6010.0)), 6050.0),
            held_muted(note(2, 6130.0)),
        ],
        vec![
            with_quantize(curved(note(3, 6290.0))),
            with_timing(with_manual(note(4, 6410.0), 6400.0)),
        ],
        vec![held_muted(note(5, 6570.0))],
    ])
}

fn registry() -> TestRegistry {
    registry_with("nt", &[(1, 48000, 48000)])
}

fn analysis_in(doc: &Document) -> &VocalAnalysis {
    some(cover_vocal_analysis(doc, T1), "解析結果")
}

fn note_of(doc: &Document, id: u64) -> Note {
    some(
        analysis_in(doc)
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().to_vec())
            .find(|note| note.id == NoteId(id)),
        "音符",
    )
}

fn set_of(ids: &[u64]) -> HashSet<NoteId> {
    ids.iter().map(|id| NoteId(*id)).collect()
}

/// フレーズごとに、`old` の同じ位置のフレーズと `Arc` のポインタが同じか。
fn sharing(old: &Document, new: &Document) -> Vec<bool> {
    analysis_in(new)
        .phrases
        .iter()
        .zip(&analysis_in(old).phrases)
        .map(|(new_phrase, old_phrase)| Arc::ptr_eq(new_phrase, old_phrase))
        .collect()
}

fn reset_counters() {
    NOTE_ID_VISITS.with(|visits| visits.set(0));
    NOTE_SEQUENCE_CLONES.with(|clones| clones.set(0));
}

fn sequence_clones() -> usize {
    NOTE_SEQUENCE_CLONES.with(|clones| clones.get())
}

// ---- N1: ClearNoteCurves の検索 ----

/// 音符 `1..=count` を 1 つのフレーズに持ち、すべてが描いたカーブを持つドキュメント。
fn curved_bulk_doc(count: u64) -> Document {
    doc_with(vec![
        (1..=count)
            .map(|id| {
                let mut base = note(id, 6000.0);
                base.src = SourceRange {
                    start: SourceFrame((id - 1) * 1000),
                    end: SourceFrame(id * 1000),
                };
                base.timing.base.start = TrackFrame(((id - 1) * 1000) as i64);
                base.timing.base.len = FrameCount(1000);
                curved(base)
            })
            .collect(),
    ])
}

fn clear_curves(ids: &[u64]) -> Command {
    Command::ClearNoteCurves {
        track: T1,
        notes: ids.iter().map(|id| NoteId(*id)).collect(),
    }
}

#[test]
fn clear_note_curves_visits_ids_in_proportion_to_the_sum() {
    let doc = curved_bulk_doc(200);
    let reg = registry();
    // 後ろの 100 個を選ぶ。 音符ごとに全体を探すと 15,050 回を超える
    let ids: Vec<u64> = (101..=200).collect();
    reset_counters();
    let applied = clear_curves(&ids).apply_to(&doc, &reg.registry);
    let visits = NOTE_ID_VISITS.with(|visits| visits.get());
    let applied = some(applied, "カーブを消す");
    // 全音符数 200 + 選んだ数 100 + 対象かの判定 200 = 500。 定数倍の余裕を見て 1200
    assert!(visits <= 1200, "識別子を見た回数 {visits}");
    assert!(note_of(&applied, 101).curve_override.is_none());
    assert!(note_of(&applied, 200).curve_override.is_none());
    assert!(note_of(&applied, 100).curve_override.is_some());
}

#[test]
fn the_selected_note_check_visits_ids_in_proportion_to_the_sum() {
    let doc = curved_bulk_doc(200);
    // 後ろの 100 個を選ぶ。 選んだ音符ごとに全体を探すと 15,050 回になる
    let notes: BTreeSet<NoteId> = (101..=200).map(NoteId).collect();
    reset_counters();
    let found = selected_analysis(&doc, T1, &notes).is_some();
    let visits = NOTE_ID_VISITS.with(|visits| visits.get());
    assert!(found, "どの音符もある");
    // 全音符数 200 + 選んだ数 100 = 300。 定数倍の余裕を見て 600
    assert!(visits <= 600, "識別子を見た回数 {visits}");
}

/// 1 つでもない識別子があるとき、選んだ音符がないときは、解析結果を返さない。
#[test]
fn the_selected_note_check_rejects_an_empty_or_unknown_selection() {
    let doc = standard_doc();
    let check = |ids: &[u64]| {
        let notes: BTreeSet<NoteId> = ids.iter().map(|id| NoteId(*id)).collect();
        selected_analysis(&doc, T1, &notes).is_some()
    };
    assert!(check(&[1, 5]), "対照");
    assert!(!check(&[]));
    assert!(!check(&[1, 6]));
    assert!(!check(&[6]));
}

#[test]
fn clear_note_curves_clears_only_the_selected_curves() {
    let doc = standard_doc();
    let reg = registry();
    let applied = some(clear_curves(&[3]).apply_to(&doc, &reg.registry), "消す");
    assert!(note_of(&applied, 3).curve_override.is_none());
    assert!(note_of(&applied, 1).curve_override.is_some());
    // 同じ識別子が重なった選択は 1 つとして扱う
    let twice = some(
        clear_curves(&[3, 3, 1, 3]).apply_to(&doc, &reg.registry),
        "重なった選択",
    );
    assert!(note_of(&twice, 3).curve_override.is_none());
    assert!(note_of(&twice, 1).curve_override.is_none());
}

#[test]
fn clear_note_curves_is_none_when_any_note_is_missing() {
    let doc = standard_doc();
    let reg = registry();
    // 選んだ音符がすべてあれば適用できる
    assert!(
        clear_curves(&[1, 3])
            .apply_to(&doc, &reg.registry)
            .is_some()
    );
    // 1 つでもなければ、ほかがあっても None
    assert!(
        clear_curves(&[1, 99])
            .apply_to(&doc, &reg.registry)
            .is_none()
    );
    assert!(
        clear_curves(&[99, 1])
            .apply_to(&doc, &reg.registry)
            .is_none()
    );
    assert!(
        clear_curves(&[1, 3, 5, 6])
            .apply_to(&doc, &reg.registry)
            .is_none()
    );
}

#[test]
fn clear_note_curves_with_an_empty_selection_changes_nothing() {
    let doc = standard_doc();
    let reg = registry();
    assert!(clear_curves(&[]).apply_to(&doc, &reg.registry).is_none());
}

// ---- N2: 対象を含まないフレーズを複製しない ----

/// 音符 1 の揺れの倍率を 50% にする編集 (音符 1 だけを変える)。
fn halve_note_one(note: &mut Note) {
    if note.id == NoteId(1) {
        note.modulation_scale.manual = Some(0.5);
    }
}

#[test]
fn only_keeps_the_phrases_without_targets_as_the_same_arc_without_cloning_them() {
    let doc = standard_doc();
    let targets = set_of(&[1]);
    reset_counters();
    let replaced = replace_notes(
        &doc,
        T1,
        analysis_in(&doc),
        NoteTargets::Only(&targets),
        halve_note_one,
    );
    let clones = sequence_clones();
    let replaced = some(replaced, "音符 1 が変わる");
    assert_eq!(sharing(&doc, &replaced), vec![false, true, true]);
    assert_eq!(clones, 1, "対象を含むフレーズの数だけ複製する");
    assert_eq!(note_of(&replaced, 1).modulation_scale.manual, Some(0.5));
}

#[test]
fn only_clones_every_phrase_that_has_a_target() {
    let doc = standard_doc();
    let targets = set_of(&[2, 5]);
    reset_counters();
    let replaced = replace_notes(
        &doc,
        T1,
        analysis_in(&doc),
        NoteTargets::Only(&targets),
        |note| {
            if targets.contains(&note.id) {
                note.modulation_scale.manual = Some(0.5);
            }
        },
    );
    let clones = sequence_clones();
    let replaced = some(replaced, "音符 2・5 が変わる");
    assert_eq!(sharing(&doc, &replaced), vec![false, true, false]);
    assert_eq!(clones, 2);
}

#[test]
fn only_returns_none_without_a_change_in_the_target_phrases() {
    let doc = standard_doc();
    let targets = set_of(&[4]);
    reset_counters();
    let replaced = replace_notes(
        &doc,
        T1,
        analysis_in(&doc),
        NoteTargets::Only(&targets),
        |_| {},
    );
    let clones = sequence_clones();
    assert!(replaced.is_none());
    assert_eq!(clones, 1, "対象を含むフレーズだけ見る");
}

#[test]
fn all_clones_every_phrase() {
    let doc = standard_doc();
    reset_counters();
    let replaced = replace_notes(&doc, T1, analysis_in(&doc), NoteTargets::All, |_| {});
    let clones = sequence_clones();
    assert!(replaced.is_none());
    assert_eq!(clones, 3);
}

/// 全体の取り消しは、消す値を持つ音符がないフレーズの `Arc` をそのまま使う。
#[test]
fn clear_all_keeps_the_phrases_without_values_as_the_same_arc() {
    let doc = doc_with(vec![
        vec![held_muted(note(1, 6010.0))],
        vec![
            with_manual(curved(note(2, 6130.0)), 6050.0),
            with_timing(note(3, 6290.0)),
        ],
        vec![with_quantize(note(4, 6410.0))],
        vec![note(5, 6570.0)],
    ]);
    let cleared = some(
        Command::ClearPitchCorrection.apply_to(&doc, &registry().registry),
        "補正の値を消す",
    );
    assert_eq!(sharing(&doc, &cleared), vec![false, true, false, true]);
    assert_eq!(note_of(&cleared, 1).center.auto, None);
    assert_eq!(note_of(&cleared, 4).timing.quantize, None);
}

// ---- 飛ばす前提の確かめ (debug のビルドだけ) ----

/// panic のメッセージ。 `&str` でも `String` でもなければ空。
#[cfg(debug_assertions)]
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}

/// `replace_notes` の飛ばす前提の確かめ (`debug_assert!`) が panic したこと。
#[cfg(debug_assertions)]
#[track_caller]
fn assert_skip_assertion_panicked(result: std::thread::Result<Option<Document>>, what: &str) {
    let Err(payload) = result else {
        panic!("{what}: panic しなかった");
    };
    let message = panic_message(payload.as_ref());
    assert!(
        message.contains("NoteTargets::Only で飛ばした"),
        "{what}: 別の panic: {message}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn debug_build_panics_when_the_edit_changes_a_note_outside_the_targets() {
    let doc = standard_doc();
    let targets = set_of(&[1]);
    // 対象でない音符 5 (飛ばすフレーズ) まで変える誤った呼び出し
    let result = catch_unwind(AssertUnwindSafe(|| {
        replace_notes(
            &doc,
            T1,
            analysis_in(&doc),
            NoteTargets::Only(&targets),
            |note| note.modulation_scale.manual = Some(0.5),
        )
    }));
    assert_skip_assertion_panicked(result, "前提が崩れた呼び出しを debug で検出する");
}

#[cfg(debug_assertions)]
#[test]
fn debug_build_panics_when_the_hold_invariant_of_a_skipped_note_is_broken() {
    // 音符 5 は印が真なのに、手で直していない (不変条件が崩れた入力)。 飛ばすと印が残ってしまう
    let mut broken = note(5, 6570.0);
    broken.center.auto = Some(Cents(6580.0));
    broken.pitch_correction_held = true;
    let doc = doc_with(vec![vec![note(1, 6010.0)], vec![broken]]);
    let targets = set_of(&[1]);
    let result = catch_unwind(AssertUnwindSafe(|| {
        replace_notes(
            &doc,
            T1,
            analysis_in(&doc),
            NoteTargets::Only(&targets),
            halve_note_one,
        )
    }));
    assert_skip_assertion_panicked(result, "印の不変条件が崩れた入力を debug で知らせる");
}

#[cfg(debug_assertions)]
#[test]
fn debug_build_accepts_an_edit_that_changes_only_the_targets() {
    let doc = standard_doc();
    let targets = set_of(&[1]);
    let replaced = replace_notes(
        &doc,
        T1,
        analysis_in(&doc),
        NoteTargets::Only(&targets),
        halve_note_one,
    );
    assert!(replaced.is_some());
}

// ---- N3: 凍結した写しとの比較 ----

/// この変更の前の `replace_notes` (対象を取らない) の写し。
fn frozen_replace_notes(
    doc: &Document,
    id: TrackId,
    analysis: &VocalAnalysis,
    edit: impl Fn(&mut Note),
) -> Option<Document> {
    let mut changed = false;
    let phrases = analysis
        .phrases
        .iter()
        .map(|phrase| {
            let mut notes = phrase.notes().to_vec();
            let mut phrase_changed = false;
            for note in &mut notes {
                let before = note.clone();
                edit(note);
                note.settle_correction_hold();
                if *note != before {
                    phrase_changed = true;
                }
            }
            if !phrase_changed {
                return Arc::clone(phrase);
            }
            changed = true;
            Arc::new(
                Phrase::new(notes)
                    .expect("音符の元音源の範囲は変えないので、フレーズの条件を満たす"),
            )
        })
        .collect();
    if !changed {
        return None;
    }
    doc.with_track_analysis(
        id,
        Some(VocalAnalysis {
            phrases,
            ..analysis.clone()
        }),
    )
}

/// 13 のコマンドと、同じ編集を凍結した写しで施した結果。 `all` は対象が全音符のコマンド (補正の記録だけが変わることがある)。
struct Case {
    name: &'static str,
    command: Command,
    frozen: fn(&Document) -> Option<Document>,
    all: bool,
}

fn frozen_set_centers(doc: &Document) -> Option<Document> {
    let centers: [(NoteId, f64); 3] = [
        (NoteId(1), 6110.0),
        (NoteId(4), 9999.0),
        (NoteId(5), 6570.0),
    ];
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        let Some((_, value)) = centers.iter().find(|(id, _)| *id == note.id) else {
            return;
        };
        let base = note.center.base.0;
        note.center.manual = Some(Cents(value.clamp(base - 1200.0, base + 1200.0)));
    })
}

fn frozen_reset_centers(doc: &Document) -> Option<Document> {
    let targets = set_of(&[1, 4, 5]);
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if targets.contains(&note.id) {
            note.center.manual = None;
        }
    })
}

fn frozen_set_scale(doc: &Document) -> Option<Document> {
    let targets = set_of(&[3, 5]);
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if targets.contains(&note.id) {
            note.modulation_scale.manual = Some(0.5);
        }
    })
}

fn frozen_clear_curves(doc: &Document) -> Option<Document> {
    let targets = set_of(&[1, 4]);
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if targets.contains(&note.id) {
            note.curve_override = None;
        }
    })
}

fn frozen_apply_to_notes(doc: &Document) -> Option<Document> {
    let targets = set_of(&[1, 3]);
    let key = doc.key();
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if targets.contains(&note.id) {
            let base = note.center.base;
            write_correction(
                note,
                corrected_center(base, correction_target(base, key), 0.5),
            );
        }
    })
}

fn frozen_clear_of_notes(doc: &Document) -> Option<Document> {
    let targets = set_of(&[2, 3]);
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if targets.contains(&note.id) {
            clear_correction(note);
        }
    })
}

fn frozen_apply_all(doc: &Document) -> Option<Document> {
    let key = doc.key();
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        let base = note.center.base;
        write_correction(
            note,
            corrected_center(base, correction_target(base, key), 0.5),
        );
    })
}

fn frozen_clear_all(doc: &Document) -> Option<Document> {
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        clear_correction(note);
        note.timing.quantize = None;
    })
}

fn frozen_set_timings(doc: &Document) -> Option<Document> {
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if [3, 5].contains(&note.id.0) {
            note.timing.manual = Some(timing_of(note.id.0));
        }
    })
}

fn frozen_reset_timings(doc: &Document) -> Option<Document> {
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if [4, 5].contains(&note.id.0) {
            note.timing.manual = None;
        }
    })
}

fn frozen_reset_to_analysis(doc: &Document) -> Option<Document> {
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if [2, 3].contains(&note.id.0) {
            note.center.manual = None;
            note.center.auto = None;
            note.pitch_correction_held = false;
            note.modulation_scale.manual = None;
            note.drift_scale.manual = None;
            note.curve_override = None;
            note.muted = false;
            note.timing.manual = None;
            note.timing.quantize = None;
        }
    })
}

/// 上書きが消す値を消してから、補正の値を書く。
fn frozen_overwrite(note: &mut Note, key: Option<MusicalKey>) {
    note.center.manual = None;
    note.center.auto = None;
    note.pitch_correction_held = false;
    note.modulation_scale.manual = None;
    note.drift_scale.manual = None;
    note.curve_override = None;
    note.timing.manual = None;
    let base = note.center.base;
    write_correction(
        note,
        corrected_center(base, correction_target(base, key), 0.5),
    );
}

fn frozen_overwrite_all(doc: &Document) -> Option<Document> {
    let key = doc.key();
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        frozen_overwrite(note, key);
    })
}

fn frozen_overwrite_of_notes(doc: &Document) -> Option<Document> {
    let targets = set_of(&[1, 3]);
    let key = doc.key();
    frozen_replace_notes(doc, T1, analysis_in(doc), |note| {
        if targets.contains(&note.id) {
            frozen_overwrite(note, key);
        }
    })
}

fn note_ids(ids: &[u64]) -> Vec<NoteId> {
    ids.iter().map(|id| NoteId(*id)).collect()
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "SetNoteCenters",
            command: Command::SetNoteCenters {
                track: T1,
                centers: vec![
                    (NoteId(1), Cents(6110.0)),
                    (NoteId(4), Cents(9999.0)),
                    (NoteId(5), Cents(6570.0)),
                ],
            },
            frozen: frozen_set_centers,
            all: false,
        },
        Case {
            name: "ResetNoteCenters",
            command: Command::ResetNoteCenters {
                track: T1,
                notes: note_ids(&[1, 4, 5]),
            },
            frozen: frozen_reset_centers,
            all: false,
        },
        Case {
            name: "SetNoteScale",
            command: Command::SetNoteScale {
                track: T1,
                kind: NoteScaleKind::Modulation,
                notes: note_ids(&[3, 5]),
                scale: 0.5,
            },
            frozen: frozen_set_scale,
            all: false,
        },
        Case {
            name: "ClearNoteCurves",
            command: clear_curves(&[1, 4]),
            frozen: frozen_clear_curves,
            all: false,
        },
        Case {
            name: "ApplyPitchCorrectionToNotes",
            command: Command::ApplyPitchCorrectionToNotes {
                track: T1,
                notes: [NoteId(1), NoteId(3)].into_iter().collect(),
                amount: 0.5,
                timing: None,
            },
            frozen: frozen_apply_to_notes,
            all: false,
        },
        Case {
            name: "ClearPitchCorrectionOfNotes",
            command: Command::ClearPitchCorrectionOfNotes {
                track: T1,
                notes: [NoteId(2), NoteId(3)].into_iter().collect(),
                quantizes: Vec::new(),
            },
            frozen: frozen_clear_of_notes,
            all: false,
        },
        Case {
            name: "ApplyPitchCorrection",
            command: Command::ApplyPitchCorrection {
                amount: 0.5,
                timings: Vec::new(),
            },
            frozen: frozen_apply_all,
            all: true,
        },
        Case {
            name: "ClearPitchCorrection",
            command: Command::ClearPitchCorrection,
            frozen: frozen_clear_all,
            all: true,
        },
        Case {
            name: "SetNoteTimings",
            command: Command::SetNoteTimings {
                track: T1,
                timings: vec![(NoteId(3), timing_of(3)), (NoteId(5), timing_of(5))],
            },
            frozen: frozen_set_timings,
            all: false,
        },
        Case {
            name: "ResetNoteTimings",
            command: Command::ResetNoteTimings {
                track: T1,
                notes: note_ids(&[4, 5]),
            },
            frozen: frozen_reset_timings,
            all: false,
        },
        Case {
            name: "ResetNotesToAnalysis",
            command: Command::ResetNotesToAnalysis {
                track: T1,
                notes: note_ids(&[2, 3]),
                quantizes: Vec::new(),
            },
            frozen: frozen_reset_to_analysis,
            all: false,
        },
        Case {
            name: "OverwriteManualEdits",
            command: Command::OverwriteManualEdits {
                amount: 0.5,
                timings: Vec::new(),
            },
            frozen: frozen_overwrite_all,
            all: true,
        },
        Case {
            name: "OverwriteManualEditsOfNotes",
            command: Command::OverwriteManualEditsOfNotes {
                track: T1,
                notes: [NoteId(1), NoteId(3)].into_iter().collect(),
                amount: 0.5,
                timing: TimingCorrection {
                    quantizes: Vec::new(),
                    record: TimingRecordChange::Keep,
                },
            },
            frozen: frozen_overwrite_of_notes,
            all: false,
        },
    ]
}

/// コマンドの結果が、凍結した写しの結果と同じ (値・`Arc` を共有するフレーズ・`None`)。
#[track_caller]
fn assert_same_as_frozen(case: &Case, doc: &Document, scenario: &str) {
    let reg = registry();
    let actual = case.command.apply_to(doc, &reg.registry);
    let frozen = (case.frozen)(doc);
    let name = case.name;
    if frozen.is_some() {
        assert!(
            actual.is_some(),
            "{name} {scenario}: 写しは Some なのに None"
        );
    }
    match (&actual, &frozen) {
        (None, None) => {}
        (Some(actual), Some(frozen)) => {
            assert_eq!(
                analysis_in(actual),
                analysis_in(frozen),
                "{name} {scenario}: 値"
            );
            assert_eq!(
                sharing(doc, actual),
                sharing(doc, frozen),
                "{name} {scenario}: Arc の共有"
            );
        }
        (Some(actual), None) => {
            // 全音符のコマンドは、補正の記録だけを変えて Some になることがある。 音符は変わらない
            assert!(case.all, "{name} {scenario}: 写しは None なのに Some");
            assert_eq!(analysis_in(actual), analysis_in(doc), "{name} {scenario}");
            assert!(
                sharing(doc, actual).iter().all(|shared| *shared),
                "{name} {scenario}"
            );
        }
        (None, Some(_)) => {} // 上で確かめた
    }
}

#[test]
fn thirteen_commands_match_the_frozen_replace_notes_when_values_change() {
    let doc = standard_doc();
    for case in cases() {
        assert_same_as_frozen(&case, &doc, "値が変わる");
    }
}

#[test]
fn thirteen_commands_match_the_frozen_replace_notes_when_values_do_not_change() {
    let reg = registry();
    for case in cases() {
        // 1 回適用した版に、もう一度同じコマンドを適用する (どのコマンドも 2 回目は音符を変えない)
        let once = case.command.apply_to(&standard_doc(), &reg.registry);
        let once = some(once, case.name);
        assert_same_as_frozen(&case, &once, "値が変わらない");
        let twice = case.command.apply_to(&once, &reg.registry);
        assert!(
            twice
                .as_ref()
                .is_none_or(|twice| analysis_in(twice) == analysis_in(&once)),
            "{}: 2 回目は音符を変えない",
            case.name
        );
    }
}

#[test]
fn thirteen_commands_change_only_the_phrases_with_targets() {
    // 凍結した写しと同じ形なので、対象を含まないフレーズ (や、対象の音符が変わらないフレーズ) の `Arc` が残ることを、
    // 13 のコマンドすべてで literal でも確かめる。 `standard_doc` のフレーズは [1, 2]・[3, 4]・[5]。
    let doc = standard_doc();
    let reg = registry();
    let expected: [(&str, [bool; 3]); 13] = [
        // 1・4・5 の値がどれも変わる
        ("SetNoteCenters", [false, false, false]),
        // 5 は手動値がなく変わらない
        ("ResetNoteCenters", [false, false, true]),
        // 3 と 5 だけが対象
        ("SetNoteScale", [true, false, false]),
        // 4 はカーブがなく、3 は対象でない
        ("ClearNoteCurves", [false, true, true]),
        // 1 と 3 だけが対象
        ("ApplyPitchCorrectionToNotes", [false, false, true]),
        // 3 は補正の値がなく、5 は対象でない
        ("ClearPitchCorrectionOfNotes", [false, true, true]),
        ("ApplyPitchCorrection", [false, false, false]),
        // 補正の値を持つのは 2 と 5、タイミングの自動の値を持つのは 3
        ("ClearPitchCorrection", [false, false, false]),
        // 3 と 5 だけが対象
        ("SetNoteTimings", [true, false, false]),
        // 5 は手の値がなく変わらない
        ("ResetNoteTimings", [true, false, true]),
        // 2 と 3 だけが対象
        ("ResetNotesToAnalysis", [false, false, true]),
        ("OverwriteManualEdits", [false, false, false]),
        // 1 と 3 だけが対象
        ("OverwriteManualEditsOfNotes", [false, false, true]),
    ];
    let cases = cases();
    assert_eq!(cases.len(), expected.len());
    for (case, (name, shared)) in cases.iter().zip(expected) {
        assert_eq!(case.name, name);
        let applied = some(case.command.apply_to(&doc, &reg.registry), name);
        assert_eq!(sharing(&doc, &applied), shared.to_vec(), "{name}");
    }
}
