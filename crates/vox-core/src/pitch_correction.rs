//! お手本なしのピッチ補正のコマンドの実装と、補正の数。
//!
//! どのコマンドも、音符では `center.auto` だけを書き、消す (一部のコマンドは補正の記録も書く)。
//! 変わった音符を含むフレーズとトラックの `Arc` だけを作り直し (`replace_notes`)、
//! 複数のトラックにかけるときは、トラックごとの結果をドキュメントの版に順に重ねる。

use std::collections::BTreeSet;

use vox_model::{
    AutoPitchRecord, Document, NoteId, TrackId, TrackRole, VocalAnalysis, corrected_center,
};

use crate::command::{cover_vocal_analysis, has_note, replace_notes};

/// 補正の数。 すべての歌ってみたボーカルのトラックの音符を数える。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PitchCorrectionCounts {
    /// 対象の音符 (`Note::is_pitch_correction_target` が真) の数。
    pub targets: usize,
    /// 対象でない音符の数。
    pub non_targets: usize,
    /// `center.auto` を持つ対象の音符の数。
    pub targets_with_auto: usize,
    /// `center.auto` を持ち、描いたカーブを持たない音符 (消せる補正の値) の数。
    pub clearable: usize,
}

/// ドキュメントの補正の数。 解析結果を持つすべての歌ってみたボーカルのトラックを数える。
/// 補正率 0.0 で書いた `center.auto` も、補正の値を持つものに数える。
pub fn pitch_correction_counts(doc: &Document) -> PitchCorrectionCounts {
    let mut counts = PitchCorrectionCounts::default();
    for track in doc.tracks() {
        if track.role != TrackRole::CoverVocal {
            continue;
        }
        let Some(analysis) = &track.analysis else {
            continue;
        };
        for note in analysis.phrases.iter().flat_map(|phrase| phrase.notes()) {
            let has_auto = note.center.auto.is_some();
            if note.is_pitch_correction_target() {
                counts.targets += 1;
                if has_auto {
                    counts.targets_with_auto += 1;
                }
            } else {
                counts.non_targets += 1;
            }
            if has_auto && !note.keeps_pitch_correction_on_clear() {
                counts.clearable += 1;
            }
        }
    }
    counts
}

/// 補正率を 0.0 以上 1.0 以下に寄せる。 有限でなければ `None`。
fn normalized_amount(amount: f64) -> Option<f64> {
    if !amount.is_finite() {
        return None;
    }
    let clamped = amount.clamp(0.0, 1.0);
    // `-0.0` は `0.0` として扱う
    Some(if clamped == 0.0 { 0.0 } else { clamped })
}

/// 解析結果を持つ歌ってみたボーカルのトラックの識別子。
fn analyzed_cover_tracks(doc: &Document) -> Vec<TrackId> {
    doc.tracks()
        .iter()
        .filter(|track| track.role == TrackRole::CoverVocal && track.analysis.is_some())
        .map(|track| track.id)
        .collect()
}

/// 各トラックに `per_track` を重ねた新しい版。 どのトラックも変わらなければ `None`。
fn fold_tracks(
    doc: &Document,
    tracks: &[TrackId],
    per_track: impl Fn(&Document, TrackId, &VocalAnalysis) -> Option<Document>,
) -> Option<Document> {
    let mut current: Option<Document> = None;
    for &id in tracks {
        let base = current.as_ref().unwrap_or(doc);
        let Some(analysis) = cover_vocal_analysis(base, id) else {
            continue;
        };
        if let Some(next) = per_track(base, id, analysis) {
            current = Some(next);
        }
    }
    current
}

/// `changed` (トラックを変えた版。 `None` なら `doc`) の補正の記録を `record` にした新しい版。
/// `changed` が `None` で、記録も変わらなければ `None`。
fn with_record(
    doc: &Document,
    changed: Option<Document>,
    record: Option<AutoPitchRecord>,
) -> Option<Document> {
    let tracks_changed = changed.is_some();
    let base = changed.as_ref().unwrap_or(doc);
    if !tracks_changed && base.auto_pitch() == record {
        return None;
    }
    Some(base.with_auto_pitch(record))
}

/// `ApplyPitchCorrection`。
pub(crate) fn apply_to_all(doc: &Document, amount: f64) -> Option<Document> {
    let amount = normalized_amount(amount)?;
    let tracks = analyzed_cover_tracks(doc);
    let has_notes = tracks.iter().any(|&id| {
        cover_vocal_analysis(doc, id).is_some_and(|analysis| !analysis.phrases.is_empty())
    });
    if !has_notes {
        return None;
    }
    let key = doc.key();
    let changed = fold_tracks(doc, &tracks, |base, id, analysis| {
        replace_notes(base, id, analysis, |note| {
            if note.is_pitch_correction_target() {
                note.center.auto = Some(corrected_center(note.center.base, key, amount));
            }
        })
    });
    with_record(
        doc,
        changed,
        Some(AutoPitchRecord {
            key,
            reanalyzed: false,
        }),
    )
}

/// `ClearPitchCorrection`。
pub(crate) fn clear_all(doc: &Document) -> Option<Document> {
    let tracks = analyzed_cover_tracks(doc);
    let changed = fold_tracks(doc, &tracks, |base, id, analysis| {
        replace_notes(base, id, analysis, |note| {
            if !note.keeps_pitch_correction_on_clear() {
                note.center.auto = None;
            }
        })
    });
    with_record(doc, changed, None)
}

/// 選んだ音符のコマンドの検査。 歌ってみたボーカルで解析結果を持つトラック `track` があり、`notes` が空でなく、
/// すべてドキュメントにあるときの解析結果。
fn selected_analysis<'a>(
    doc: &'a Document,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
) -> Option<&'a VocalAnalysis> {
    let analysis = cover_vocal_analysis(doc, track)?;
    if notes.is_empty() || !notes.iter().all(|&id| has_note(analysis, id)) {
        return None;
    }
    Some(analysis)
}

/// `ApplyPitchCorrectionToNotes`。
pub(crate) fn apply_to_notes(
    doc: &Document,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
    amount: f64,
) -> Option<Document> {
    let amount = normalized_amount(amount)?;
    let analysis = selected_analysis(doc, track, notes)?;
    let key = doc.key();
    let changed = replace_notes(doc, track, analysis, |note| {
        if notes.contains(&note.id) && note.is_pitch_correction_target() {
            note.center.auto = Some(corrected_center(note.center.base, key, amount));
        }
    });
    let record = doc.auto_pitch().or(Some(AutoPitchRecord {
        key,
        reanalyzed: false,
    }));
    with_record(doc, changed, record)
}

/// `ClearPitchCorrectionOfNotes`。 補正の記録は変えない。
pub(crate) fn clear_notes(
    doc: &Document,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
) -> Option<Document> {
    let analysis = selected_analysis(doc, track, notes)?;
    replace_notes(doc, track, analysis, |note| {
        if notes.contains(&note.id) && !note.keeps_pitch_correction_on_clear() {
            note.center.auto = None;
        }
    })
}
