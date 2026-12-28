//! お手本なしのピッチ補正のコマンドの実装と、補正の数。
//!
//! 補正のコマンドは、範囲のすべての音符の `center.auto` を書き、補正の保留の印と、前の補正の後に手を入れた音符の
//! `center.manual` の固定も書く (`write_correction`)。 取り消しのコマンドは、範囲のすべての音符の `center.auto` と印を消す。
//! 一部のコマンドは補正の記録も書く。
//! 全体の補正と上書きは、音の高さを補正しない指定 (`PitchStrength::Off`) では、補正の値を書く代わりに `center.auto` と印を
//! 消す。
//! 上書きの 2 つのコマンドは、補正のコマンドと同じ関数で、書く前に手の値を消す (`ManualEdits::Clear`)。
//! タイミングの自動の値 (`timing.quantize`) と記録は、呼び出し元が渡した値を音高と同じ 1 回の書き換えで書くだけで、
//! 限界の判定はしない。 全体の取り消しだけは、値を受け取らずにすべて消す。
//! 補正のコマンドが寄せる目標の高さは、`pitch_target_centers` でトラックの全音符から 1 回だけ求める。
//! 変わった音符を含むフレーズとトラックの `Arc` だけを作り直し (`replace_notes`)、
//! 複数のトラックにかけるときは、トラックごとの結果をドキュメントの版に順に重ねる。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use vox_model::{
    AutoPitchRecord, Cents, Document, MusicalKey, Note, NoteId, OutputSpan, TimingRecord, Track,
    TrackCorrection, TrackId, TrackRole, VocalAnalysis, corrected_center, pitch_target_centers,
};

use crate::command::{
    NoteTargets, TimingCorrection, TimingRecordChange, cover_vocal_analysis, replace_notes,
    selected_note_set, track_sample_rate,
};
use crate::note_edit::clear_manual_edits;
use crate::registry::SourceRegistry;

/// 補正の数。 すべての歌ってみたボーカルのトラックの音符を数える。 補正は範囲のすべての音符に `center.auto` を書くので、
/// 補正の `notes` は範囲のすべての音符の数 (結果の行の N)、`hand_edited` はそのうち手で直した音符 (`Note::is_hand_edited`) の数 (M) である。
/// 取り消しの `clearable` は `center.auto` か `timing.quantize` を持つ音符の数 (N)、`clearable_kept` は `center.auto` を持つ音符のうち
/// 補正の保留の印か `center.manual` を持つ音符の数 (M。 高さがそのまま残る音符の数) である。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PitchCorrectionCounts {
    /// 範囲のすべての音符の数。
    pub notes: usize,
    /// `notes` のうち、手で直した音符 (`Note::is_hand_edited` が真) の数。
    pub hand_edited: usize,
    /// `center.auto` か `timing.quantize` を持つ音符の数。
    pub clearable: usize,
    /// `center.auto` を持つ音符のうち、補正の保留の印か `center.manual` を持つ音符の数。
    pub clearable_kept: usize,
}

impl PitchCorrectionCounts {
    /// 取り消しを押せるか。 消せる補正の値か、補正の記録があるとき。
    pub fn can_clear(&self, doc: &Document) -> bool {
        self.clearable >= 1 || doc.auto_pitch().is_some()
    }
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
            if note.center.auto.is_some() || note.timing.quantize.is_some() {
                counts.clearable += 1;
            }
            if note.center.auto.is_some()
                && (note.pitch_correction_held || note.center.manual.is_some())
            {
                counts.clearable_kept += 1;
            }
        }
    }
    counts
}

/// トラック `track` の解析結果の音符に、音の高さの補正の値 (`center.auto`) を持つものがあるか。
pub fn has_pitch_correction(track: &Track) -> bool {
    track.analysis.as_ref().is_some_and(has_pitch_values)
}

/// `has_pitch_correction` を解析結果で調べるもの。
fn has_pitch_values(analysis: &VocalAnalysis) -> bool {
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .any(|note| note.center.auto.is_some())
}

/// 上書きで消す手の値を持つ音符 (`Note::has_overwritable_edit`) の数。 解析結果を持つすべての歌ってみたボーカルの
/// トラックを数える。
pub fn overwritable_note_count(doc: &Document) -> usize {
    analyzed_cover_tracks(doc)
        .into_iter()
        .filter_map(|track| cover_vocal_analysis(doc, track))
        .flat_map(|analysis| &analysis.phrases)
        .flat_map(|phrase| phrase.notes())
        .filter(|note| note.has_overwritable_edit())
        .count()
}

/// `overwritable_note_count` を、トラック `track` の `notes` の音符だけで数えたもの。 知らない音符は数えず、トラックが
/// 歌ってみたボーカルでないか解析結果がなければ 0。
pub fn overwritable_note_count_of(
    doc: &Document,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
) -> usize {
    let Some(analysis) = cover_vocal_analysis(doc, track) else {
        return 0;
    };
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .filter(|note| notes.contains(&note.id) && note.has_overwritable_edit())
        .count()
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
/// `pub(crate)` なのは、手の値と補正の音高の値を消す `note_edit::clear_manual_edits` も使うためと、`write_correction` と同じく
/// `note_targets_tests` の凍結した写しから使うため。
pub(crate) fn clear_correction(note: &mut Note) {
    note.center.auto = None;
    note.pitch_correction_held = false;
}

/// 全体の補正と上書きの、音の高さの扱い。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PitchStrength {
    /// 音の高さを補正しない (`しない`)。 前の補正の値を消す。 `Amount(0.0)` とは別である (`Amount(0.0)` は、解析値と
    /// 同じ高さを `center.auto` に書く)。
    Off,
    /// 補正率。 0.0 以上 1.0 以下に寄せる。 有限でなければ、コマンドは何もしない。
    Amount(f64),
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

/// 書く自動の値を、音符で引く形にする。
type Quantizes = HashMap<NoteId, Option<OutputSpan>>;

/// `values` を検査して `Quantizes` にする。 長さ 0 の値、トラックにない音符、音符の重複が 1 つでもあれば `None`。
fn checked_quantizes(
    analysis: &VocalAnalysis,
    values: &[(NoteId, Option<OutputSpan>)],
) -> Option<Quantizes> {
    if values.is_empty() {
        return Some(Quantizes::new());
    }
    if values
        .iter()
        .any(|(_, value)| value.is_some_and(|span| span.len.0 == 0))
    {
        return None;
    }
    let listed: Vec<NoteId> = values.iter().map(|(id, _)| *id).collect();
    if selected_note_set(analysis, &listed)?.len() != listed.len() {
        return None;
    }
    Some(values.iter().copied().collect())
}

/// `quantizes` に `note` の値があれば、自動の値にする。
fn write_quantize(note: &mut Note, quantizes: &Quantizes) {
    if let Some(value) = quantizes.get(&note.id) {
        note.timing.quantize = *value;
    }
}

/// `change` を施した後のタイミングの記録。 `current` は今の記録。
fn changed_timing(
    change: &TimingRecordChange,
    current: Option<TimingRecord>,
) -> Option<TimingRecord> {
    match change {
        TimingRecordChange::Keep => current,
        TimingRecordChange::Set(record) => record.clone(),
    }
}

/// `ApplyPitchCorrection` の 1 つのトラックの、検査の済んだタイミングの値。
struct TrackTiming<'a> {
    quantizes: Quantizes,
    record: &'a TimingRecordChange,
}

/// `timings` を検査してトラックで引く形にする。 対象 (`targets`) でないトラック、トラックの重複、不正な値
/// (`checked_quantizes`) が 1 つでもあれば `None`。
fn checked_timings<'a>(
    doc: &Document,
    targets: &[TrackId],
    timings: &'a [(TrackId, TimingCorrection)],
) -> Option<HashMap<TrackId, TrackTiming<'a>>> {
    let mut checked = HashMap::new();
    for (id, timing) in timings {
        if !targets.contains(id) {
            return None;
        }
        let track_timing = TrackTiming {
            quantizes: checked_quantizes(cover_vocal_analysis(doc, *id)?, &timing.quantizes)?,
            record: &timing.record,
        };
        if checked.insert(*id, track_timing).is_some() {
            return None;
        }
    }
    Some(checked)
}

/// 補正を書く前に、対象の音符の手の値をどうするか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManualEdits {
    /// 残す (ふつうの補正)。
    Keep,
    /// 消してから書く (上書き)。 補正できない (音源が登録簿にない) トラックでは消さない。
    Clear,
}

/// 音の高さを補正しないときに、`note` の補正の音高の値を消す。 上書きでは手の値も消す。
fn remove_pitch(note: &mut Note, manual_edits: ManualEdits) {
    match manual_edits {
        ManualEdits::Keep => clear_correction(note),
        ManualEdits::Clear => clear_manual_edits(note),
    }
}

/// `note` に、手の値を `manual_edits` のとおりにしてから、補正の値 `new_auto` を書く。
fn write_target(note: &mut Note, new_auto: Cents, manual_edits: ManualEdits) {
    if manual_edits == ManualEdits::Clear {
        clear_manual_edits(note);
    }
    write_correction(note, new_auto);
}

/// `ApplyPitchCorrection` と `OverwriteManualEdits`。 音源が登録簿にないトラックは、音符の長さを測れないので音高を
/// 求めない (渡されたタイミングの値は書く)。 `PitchStrength::Off` は音源が要らないので、そのトラックの補正の値も消す。
/// ただし、`Off` の上書きは、手の値を消せないそのトラックを何も変えず (渡されたタイミングの値も書かない)、記録の項目も
/// 前のものを残す。 対象がそのトラックだけなら、何もしない。
pub(crate) fn apply_to_all(
    doc: &Document,
    registry: &SourceRegistry,
    pitch: PitchStrength,
    timings: &[(TrackId, TimingCorrection)],
    manual_edits: ManualEdits,
) -> Option<Document> {
    let amount = match pitch {
        PitchStrength::Off => None,
        PitchStrength::Amount(amount) => Some(normalized_amount(amount)?),
    };
    let tracks = analyzed_cover_tracks(doc);
    let has_notes = tracks.iter().any(|&id| {
        cover_vocal_analysis(doc, id).is_some_and(|analysis| !analysis.phrases.is_empty())
    });
    if !has_notes {
        return None;
    }
    let timings = checked_timings(doc, &tracks, timings)?;
    let targets: Vec<TrackId> = tracks
        .iter()
        .copied()
        .filter(|&id| {
            amount.is_some()
                || manual_edits == ManualEdits::Keep
                || track_sample_rate(doc, registry, id).is_some()
        })
        .collect();
    if targets.is_empty() {
        return None;
    }
    let changed = fold_tracks(doc, &targets, |base, id, analysis| {
        let centers = amount.and_then(|amount| {
            let sample_rate = track_sample_rate(base, registry, id)?;
            let centers = target_centers(analysis, sample_rate, effective_key(base, id));
            Some((amount, centers))
        });
        let quantizes = timings.get(&id).map(|timing| &timing.quantizes);
        // 音の高さを求められず、タイミングの値もないトラックは、書くものがない
        if amount.is_some() && centers.is_none() && quantizes.is_none_or(HashMap::is_empty) {
            return None;
        }
        replace_notes(base, id, analysis, NoteTargets::All, |note| {
            if amount.is_none() {
                remove_pitch(note, manual_edits);
            } else if let Some((amount, centers)) = &centers {
                let new_auto = corrected_center(note.center.base, centers[&note.id], *amount);
                write_target(note, new_auto, manual_edits);
            }
            if let Some(quantizes) = quantizes {
                write_quantize(note, quantizes);
            }
        })
    });
    let previous = |id: TrackId| doc.auto_pitch().and_then(|record| record.tracks.get(&id));
    let record = AutoPitchRecord {
        tracks: tracks
            .iter()
            .filter_map(|&id| {
                if !targets.contains(&id) {
                    return previous(id).map(|correction| (id, correction.clone()));
                }
                let previous_timing = previous(id).and_then(|correction| correction.timing.clone());
                let timing = match timings.get(&id) {
                    Some(timing) => changed_timing(timing.record, previous_timing),
                    None => previous_timing,
                };
                let correction = TrackCorrection {
                    key: effective_key(doc, id),
                    timing,
                };
                Some((id, correction))
            })
            .collect(),
        reanalyzed: false,
    };
    // 音の高さを補正せず、書いた後にどこにも補正の値がなければ、記録は残さない (消すものがないのに取り消せないように)
    let written = changed.as_ref().unwrap_or(doc);
    let keeps_record = amount.is_some() || pitch_correction_counts(written).clearable >= 1;
    with_record(doc, changed, keeps_record.then_some(record))
}

/// `ClearPitchCorrection`。
pub(crate) fn clear_all(doc: &Document) -> Option<Document> {
    let tracks = analyzed_cover_tracks(doc);
    let changed = fold_tracks(doc, &tracks, |base, id, analysis| {
        replace_notes(base, id, analysis, NoteTargets::All, |note| {
            clear_correction(note);
            note.timing.quantize = None;
        })
    });
    with_record(doc, changed, None)
}

/// 選んだ音符のコマンドの検査。 歌ってみたボーカルで解析結果を持つトラック `track` があり、`notes` が空でなく、
/// すべてドキュメントにあるときの解析結果。 補正の計画も、同じ条件で計画を作らない。
pub(crate) fn selected_analysis<'a>(
    doc: &'a Document,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
) -> Option<&'a VocalAnalysis> {
    let analysis = cover_vocal_analysis(doc, track)?;
    if notes.is_empty() {
        return None;
    }
    // 選んだ音符ごとに全体を探さないよう、全音符の識別子は 1 回だけたどる
    let listed: Vec<NoteId> = notes.iter().copied().collect();
    selected_note_set(analysis, &listed)?;
    Some(analysis)
}

/// `ApplyPitchCorrectionToNotes` と `OverwriteManualEditsOfNotes`。
pub(crate) fn apply_to_notes(
    doc: &Document,
    registry: &SourceRegistry,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
    amount: f64,
    timing: Option<&TimingCorrection>,
    manual_edits: ManualEdits,
) -> Option<Document> {
    let amount = normalized_amount(amount)?;
    let analysis = selected_analysis(doc, track, notes)?;
    let sample_rate = track_sample_rate(doc, registry, track)?;
    let quantizes = match timing {
        Some(timing) => checked_quantizes(analysis, &timing.quantizes)?,
        None => Quantizes::new(),
    };
    let centers = target_centers(analysis, sample_rate, effective_key(doc, track));
    let targets: HashSet<NoteId> = notes.iter().chain(quantizes.keys()).copied().collect();
    let changed = replace_notes(doc, track, analysis, NoteTargets::Only(&targets), |note| {
        if notes.contains(&note.id) {
            let new_auto = corrected_center(note.center.base, centers[&note.id], amount);
            write_target(note, new_auto, manual_edits);
        }
        write_quantize(note, &quantizes);
    });
    let mut record = record_including(doc, track);
    // 音の高さの補正の値がないトラックには、前のキーで寄せた高さがないので、キーを改める (手の値を消す前の版で調べる)
    if !has_pitch_values(analysis)
        && let Some(correction) = record.tracks.get_mut(&track)
    {
        correction.key = effective_key(doc, track);
    }
    if let Some(timing) = timing
        && let Some(correction) = record.tracks.get_mut(&track)
    {
        correction.timing = changed_timing(&timing.record, correction.timing.take());
    }
    with_record(doc, changed, Some(record))
}

/// `ClearPitchCorrectionOfNotes`。 補正の記録は変えない。
pub(crate) fn clear_notes(
    doc: &Document,
    track: TrackId,
    notes: &BTreeSet<NoteId>,
    quantizes: &[(NoteId, Option<OutputSpan>)],
) -> Option<Document> {
    let analysis = selected_analysis(doc, track, notes)?;
    let quantizes = checked_quantizes(analysis, quantizes)?;
    let targets: HashSet<NoteId> = notes.iter().chain(quantizes.keys()).copied().collect();
    replace_notes(doc, track, analysis, NoteTargets::Only(&targets), |note| {
        if notes.contains(&note.id) {
            clear_correction(note);
        }
        write_quantize(note, &quantizes);
    })
}
