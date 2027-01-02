//! 手で決めた、自分の音符とお手本の音符の対応を変える決まりと、選べるかの判定。 分割、結合、解析し直しでの
//! 行の扱いも置く。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use vox_model::{Document, NoteId, NoteMatch, NoteMatches, Track, TrackId, VocalAnalysis};

use crate::command::{change, cover_vocal_analysis, selected_note_set};
use crate::reference_vocal::used_reference_vocal;
use crate::registry::SourceRegistry;

/// 選んだ音符の行に入れる相手。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteMatchTarget {
    /// 1 つ以上の相手。 順と重なりは問わない。
    Partners(Vec<NoteId>),
    /// 「対応させない」。
    Unmatched,
}

/// 対応を決められない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteMatchRefusal {
    /// 指定が不正。
    Invalid,
    /// どの行も変わらない。
    Unchanged,
    /// 手で決めた対応の順番が入れ替わる。
    Crossed,
}

/// `track` の音符 `notes` の、使うお手本への行を `target` にした版。 ほかの行は変えない。
///
/// 理由は `Invalid`、`Unchanged`、`Crossed` の順で判定する。
/// - `Invalid`: `track` が解析結果のある歌ってみたボーカルでない、使うお手本がない、ない音符がある、相手の列が空、
///   使うお手本にも選んだ音符の今の行にもない相手がある
/// - `Unchanged`: どの行も変わらない
/// - `Crossed`: 選んでいない音符の行と、順番が入れ替わる
///
/// 使うお手本が未解析でも `Invalid` にせず、渡せる相手が今の行にあるものだけになる (「対応させない」は決められる)。
pub fn plan_note_matches(
    document: &Document,
    registry: &SourceRegistry,
    track: TrackId,
    notes: &[NoteId],
    target: &NoteMatchTarget,
) -> Result<Document, NoteMatchRefusal> {
    let selection =
        Selection::new(document, registry, track, notes).ok_or(NoteMatchRefusal::Invalid)?;
    let positions = source_positions(selection.reference.analysis.as_ref());
    let mut partners = match target {
        NoteMatchTarget::Partners(partners) => {
            let kept = selection.current_partners();
            let known = |id| positions.contains_key(id) || kept.contains(id);
            if partners.is_empty() || !partners.iter().all(known) {
                return Err(NoteMatchRefusal::Invalid);
            }
            partners.clone()
        }
        NoteMatchTarget::Unmatched => Vec::new(),
    };
    // 音符ごとに繰り返さないよう、先に並べ替えて重なりを除く
    partners.sort_unstable();
    partners.dedup();
    let reference = selection.reference.id;
    let table = selection
        .notes
        .iter()
        .fold(selection.table.clone(), |table, &note| {
            table.with(note, reference, partners.clone())
        });
    let next =
        change(document, track, |t| t.note_matches = table).ok_or(NoteMatchRefusal::Unchanged)?;
    if selection.crosses(&partners, &positions) {
        return Err(NoteMatchRefusal::Crossed);
    }
    Ok(next)
}

/// `track` の音符 `notes` の、使うお手本への行を消した版。 `plan_note_matches` が `Invalid` にするトラック、お手本、
/// 音符のときと、消す行がないときは `None`。
pub(crate) fn reset_note_matches(
    document: &Document,
    registry: &SourceRegistry,
    track: TrackId,
    notes: &[NoteId],
) -> Option<Document> {
    let selection = Selection::new(document, registry, track, notes)?;
    let table = selection
        .notes
        .iter()
        .fold(selection.table.clone(), |table, &note| {
            table.without(note, selection.reference.id)
        });
    change(document, track, |t| t.note_matches = table)
}

/// `track` の音符のうち、手の対応の行にあるもの。 自分の表の音符と、ほかのトラックの表で `track` を指す行の相手。
/// 今は効かない行も数える。 解析し直すときは、これを含むフレーズを残す。
pub(crate) fn matched_notes(document: &Document, track: TrackId) -> HashSet<NoteId> {
    let mut matched = HashSet::new();
    for holder in document.tracks() {
        for row in holder.note_matches.rows() {
            if holder.id == track {
                matched.insert(row.note);
            }
            if row.reference == track {
                matched.extend(row.partners.iter().copied());
            }
        }
    }
    matched
}

/// 音符 `note` を分けた後の表。 後ろの音符 `back` は、`note` と同じ行を持つ。
pub(crate) fn split_matches(matches: &NoteMatches, note: NoteId, back: NoteId) -> NoteMatches {
    matches
        .rows()
        .iter()
        .filter(|row| row.note == note)
        .fold(matches.clone(), |table, row| {
            table.with(back, row.reference, row.partners.clone())
        })
}

/// 音符を結合した後の表。 `groups` は、まとめた範囲ごとの識別子で、先頭が残る音符。
///
/// 行は範囲ごと、お手本のトラックごとに決める。 相手のある行があれば、その相手の和集合。 なければ、範囲のすべての
/// 音符が「対応させない」のときだけ「対応させない」。 ほかは行なし。
pub(crate) fn merge_matches(matches: &NoteMatches, groups: &[Vec<NoteId>]) -> NoteMatches {
    // 範囲の数だけ表を走査しないように、音符から範囲を引いて 1 回で集める
    let group_of: HashMap<NoteId, usize> = groups
        .iter()
        .enumerate()
        .flat_map(|(group, notes)| notes.iter().map(move |&note| (note, group)))
        .collect();
    let mut rows = Vec::with_capacity(matches.rows().len());
    // (範囲, お手本) ごとの、相手の和集合と「対応させない」の行の数
    let mut joined: BTreeMap<(usize, TrackId), (BTreeSet<NoteId>, usize)> = BTreeMap::new();
    for row in matches.rows() {
        let Some(&group) = group_of.get(&row.note) else {
            rows.push(row.clone());
            continue;
        };
        let (partners, unmatched) = joined.entry((group, row.reference)).or_default();
        partners.extend(row.partners.iter().copied());
        *unmatched += usize::from(row.partners.is_empty());
    }
    if joined.is_empty() {
        return matches.clone();
    }
    for ((group, reference), (partners, unmatched)) in joined {
        let notes = &groups[group];
        if !partners.is_empty() || unmatched == notes.len() {
            rows.push(NoteMatch {
                note: notes[0],
                reference,
                partners: partners.into_iter().collect(),
            });
        }
    }
    NoteMatches::new(rows).expect("範囲の行は先頭の音符にまとめるので、同じ組は 1 つ")
}

/// 手の対応を変える対象。
struct Selection<'d> {
    /// 歌ってみたボーカルの解析結果。
    analysis: &'d VocalAnalysis,
    /// 歌ってみたボーカルの手の対応の表。
    table: &'d NoteMatches,
    /// 使うお手本。
    reference: &'d Track,
    /// 選んだ自分の音符。
    notes: HashSet<NoteId>,
}

impl<'d> Selection<'d> {
    /// `track` が解析結果のある歌ってみたボーカルでない、使うお手本がない、ない音符があるときは `None`。
    fn new(
        document: &'d Document,
        registry: &SourceRegistry,
        track: TrackId,
        notes: &[NoteId],
    ) -> Option<Selection<'d>> {
        let analysis = cover_vocal_analysis(document, track)?;
        let own = document.tracks().iter().find(|other| other.id == track)?;
        Some(Selection {
            analysis,
            table: &own.note_matches,
            reference: used_reference_vocal(document, registry)?,
            notes: selected_note_set(analysis, notes)?,
        })
    }

    /// 選んだ音符の、使うお手本への今の行にある相手。
    fn current_partners(&self) -> HashSet<NoteId> {
        self.notes
            .iter()
            .filter_map(|&note| self.table.partners(note, self.reference.id))
            .flatten()
            .copied()
            .collect()
    }

    /// 選んだ音符の行を `partners` にすると、選んでいない音符の行と順番が入れ替わるか。 `positions` はお手本の音符の位置。
    /// お手本にある相手がない行と、自分の音符がない行は比べない。
    fn crosses(&self, partners: &[NoteId], positions: &HashMap<NoteId, usize>) -> bool {
        let Some((first, last)) = first_and_last(partners, positions) else {
            return false;
        };
        let own = source_positions(Some(self.analysis));
        let selected = self.notes.iter().filter_map(|note| own.get(note).copied());
        let (Some(earliest), Some(latest)) = (selected.clone().min(), selected.max()) else {
            return false;
        };
        self.table
            .rows()
            .iter()
            .filter(|row| row.reference == self.reference.id && !self.notes.contains(&row.note))
            .filter_map(|row| {
                Some((
                    *own.get(&row.note)?,
                    first_and_last(&row.partners, positions)?,
                ))
            })
            .any(|(position, (row_first, row_last))| {
                // 選んだ音符より前の行は相手が後ろに、後の行は相手が前に、はみ出してはいけない
                (position < latest && (row_first > first || row_last > last))
                    || (position > earliest && (row_first < first || row_last < last))
            })
    }
}

/// 音符の、元音源での順 (フレーズの並び) の位置。 解析結果がなければ空。
fn source_positions(analysis: Option<&VocalAnalysis>) -> HashMap<NoteId, usize> {
    analysis
        .into_iter()
        .flat_map(|analysis| &analysis.phrases)
        .flat_map(|phrase| phrase.notes())
        .enumerate()
        .map(|(position, note)| (note.id, position))
        .collect()
}

/// 相手の、最初と最後の位置。 位置のある相手がなければ `None`。
fn first_and_last(
    partners: &[NoteId],
    positions: &HashMap<NoteId, usize>,
) -> Option<(usize, usize)> {
    let found = partners.iter().filter_map(|id| positions.get(id).copied());
    Some((found.clone().min()?, found.max()?))
}
