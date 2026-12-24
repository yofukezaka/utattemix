//! お手本なしのピッチ補正のコマンドの実装と、補正の数。
//!
//! 補正のコマンドは、範囲のすべての音符の `center.auto` を書き、補正の保留の印と、前の補正の後に手を入れた音符の
//! `center.manual` の固定も書く (`write_correction`)。 取り消しのコマンドは、範囲のすべての音符の `center.auto` と印を消す。
//! 一部のコマンドは補正の記録も書く。
//! 補正のコマンドが寄せる目標の高さは、`pitch_target_centers` でトラックの全音符から 1 回だけ求める。
//! 変わった音符を含むフレーズとトラックの `Arc` だけを作り直し (`replace_notes`)、
//! 複数のトラックにかけるときは、トラックごとの結果をドキュメントの版に順に重ねる。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use vox_model::{
    AutoPitchRecord, Cents, Document, MusicalKey, Note, NoteId, TrackCorrection, TrackId,
    TrackRole, VocalAnalysis, corrected_center, pitch_target_centers,
};

use crate::command::{
    NoteTargets, cover_vocal_analysis, has_note, replace_notes, track_sample_rate,
};
use crate::registry::SourceRegistry;

/// 補正の数。 すべての歌ってみたボーカルのトラックの音符を数える。 補正は範囲のすべての音符に `center.auto` を書くので、
/// 補正の `notes` は範囲のすべての音符の数 (結果の行の N)、`hand_edited` はそのうち手で直した音符 (`Note::is_hand_edited`) の数 (M) である。
/// 取り消しの `clearable` は `center.auto` を持つ音符の数 (N)、`clearable_kept` はそのうち補正の保留の印か `center.manual` を持つ音符の数 (M) である。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PitchCorrectionCounts {
    /// 範囲のすべての音符の数。
    pub notes: usize,
    /// `notes` のうち、手で直した音符 (`Note::is_hand_edited` が真) の数。
    pub hand_edited: usize,
    /// `center.auto` を持つ音符の数。
    pub clearable: usize,
    /// `clearable` のうち、補正の保留の印か `center.manual` を持つ音符の数。
    pub clearable_kept: usize,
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
            counts.notes += 1;
            if note.is_hand_edited() {
                counts.hand_edited += 1;
            }
            if note.center.auto.is_some() {
                counts.clearable += 1;
                if note.pitch_correction_held || note.center.manual.is_some() {
                    counts.clearable_kept += 1;
                }
            }
        }
    }
    counts
}

/// `note` に補正の値を書く。 `center.auto` に `new_auto` を書き、補正の保留の印と `center.manual` を次の規則で決める。
/// 手で直していない音符 (`Note::is_hand_edited` が偽) と、`center.manual` を持つ音符は、印も `center.manual` も変えない。
/// 手で直した音符で `center.manual` がなければ、印がある音符は印を付けたまま、印がなく `center.auto` もない音符は印を付ける。
/// 印がなく `center.auto` がある音符 (前の補正の後に手を入れた音符) は、書き換える前の有効な中心音高 (前の `center.auto`) を
/// `center.manual` に書いてから新しい値を書く。 どの場合も、手で直した音符の画面と音は変わらない。
///
/// `pub(crate)` なのは、`note_targets_tests` の凍結した写し (対象を取らない `replace_notes`) が、コマンドと同じ書き方を
/// 使って結果を比べるため。
pub(crate) fn write_correction(note: &mut Note, new_auto: Cents) {
    if note.is_hand_edited() && note.center.manual.is_none() && !note.pitch_correction_held {
        if note.center.auto.is_some() {
            note.center.manual = Some(note.effective_center());
        } else {
            note.pitch_correction_held = true;
        }
    }
    note.center.auto = Some(new_auto);
    // 不変条件が崩れた音符 (手で直した音符でないのに印が真など) が、古い印を持ち越さないようにする
    note.settle_correction_hold();
}

/// `note` の補正の値を消す。 `center.auto` と補正の保留の印を消し、`center.manual` は残す。
///
/// `pub(crate)` なのは、音符を解析値に戻す編集 (`note_edit::reset_to_analysis`) も使うためと、`write_correction` と同じく
/// `note_targets_tests` の凍結した写しから使うため。
pub(crate) fn clear_correction(note: &mut Note) {
    note.center.auto = None;
    note.pitch_correction_held = false;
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
    if !tracks_changed && base.auto_pitch() == record.as_ref() {
        return None;
    }
    Some(base.with_auto_pitch(record))
}

/// トラック `track` の有効なキー (`TrackKey::effective`)。 呼び出し元は、ドキュメントにあるトラックだけを渡す
/// (トラックがなければ曲のキー)。
fn effective_key(doc: &Document, track: TrackId) -> Option<MusicalKey> {
    let song_key = doc.key();
    doc.tracks()
        .iter()
        .find(|candidate| candidate.id == track)
        .map_or(song_key, |found| found.key.effective(song_key))
}

/// `doc` の補正の記録 (なければ空で、再解析の印なし) に、`track` の記録がなければ今の有効なキーで足したもの。
/// `track` の記録があれば、そのキーもタイミングの記録も変えない。 足すときのタイミングの記録は `None` にする。
pub(crate) fn record_including(doc: &Document, track: TrackId) -> AutoPitchRecord {
    let mut record = doc.auto_pitch().cloned().unwrap_or(AutoPitchRecord {
        tracks: BTreeMap::new(),
        reanalyzed: false,
    });
    record
        .tracks
        .entry(track)
        .or_insert_with(|| TrackCorrection {
            key: effective_key(doc, track),
            timing: None,
        });
    record
}

/// トラックの全音符の目標の高さ。 音符の識別子で引く。 目標は、選んだ音符や今の補正の値によらず、全音符の解析値から決まる。
fn target_centers(
    analysis: &VocalAnalysis,
    sample_rate: u32,
    key: Option<MusicalKey>,
) -> HashMap<NoteId, Cents> {
    let notes = || analysis.phrases.iter().flat_map(|phrase| phrase.notes());
    notes()
        .map(|note| note.id)
        .zip(pitch_target_centers(notes(), sample_rate, key))
        .collect()
}

/// `ApplyPitchCorrection`。 音源が登録簿にないトラックは、音符の長さを測れないので変えない。
pub(crate) fn apply_to_all(
    doc: &Document,
    registry: &SourceRegistry,
    amount: f64,
) -> Option<Document> {
    let amount = normalized_amount(amount)?;
    let tracks = analyzed_cover_tracks(doc);
    let has_notes = tracks.iter().any(|&id| {
        cover_vocal_analysis(doc, id).is_some_and(|analysis| !analysis.phrases.is_empty())
    });
    if !has_notes {
        return None;
    }
    let changed = fold_tracks(doc, &tracks, |base, id, analysis| {
        let sample_rate = track_sample_rate(base, registry, id)?;
        let centers = target_centers(analysis, sample_rate, effective_key(base, id));
        replace_notes(base, id, analysis, NoteTargets::All, |note| {
            let new_auto = corrected_center(note.center.base, centers[&note.id], amount);
            write_correction(note, new_auto);
        })
    });
    with_record(
        doc,
        changed,
        Some(AutoPitchRecord {
            tracks: tracks
                .iter()
                .map(|&id| {
                    let correction = TrackCorrection {
                        key: effective_key(doc, id),
                        timing: None,
                    };
                    (id, correction)
                })
                .collect(),
            reanalyzed: false,
        }),
    )
}

/// `ClearPitchCorrection`。
pub(crate) fn clear_all(doc: &Document) -> Option<Document> {
    let tracks = analyzed_cover_tracks(doc);
    let changed = fold_tracks(doc, &tracks, |base, id, analysis| {
        replace_notes(base, id, analysis, NoteTargets::All, clear_correction)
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
    registry: &SourceRegistry,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
    amount: f64,
) -> Option<Document> {
    let amount = normalized_amount(amount)?;
    let analysis = selected_analysis(doc, track, notes)?;
    let sample_rate = track_sample_rate(doc, registry, track)?;
    let centers = target_centers(analysis, sample_rate, effective_key(doc, track));
    let targets: HashSet<NoteId> = notes.iter().copied().collect();
    let changed = replace_notes(doc, track, analysis, NoteTargets::Only(&targets), |note| {
        if notes.contains(&note.id) {
            let new_auto = corrected_center(note.center.base, centers[&note.id], amount);
            write_correction(note, new_auto);
        }
    });
    with_record(doc, changed, Some(record_including(doc, track)))
}

/// `ClearPitchCorrectionOfNotes`。 補正の記録は変えない。
pub(crate) fn clear_notes(
    doc: &Document,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
) -> Option<Document> {
    let analysis = selected_analysis(doc, track, notes)?;
    let targets: HashSet<NoteId> = notes.iter().copied().collect();
    replace_notes(doc, track, analysis, NoteTargets::Only(&targets), |note| {
        if notes.contains(&note.id) {
            clear_correction(note);
        }
    })
}
