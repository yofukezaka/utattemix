//! 選択の状態 (`SelectionState`)。 選んだトラック、時間の範囲、選んだ音符を 1 つの値で持つ。
//!
//! すべて UI 状態で、ドキュメントにも履歴にも入れず、保存しない。 選ぶ操作は履歴を積まない。

use std::collections::BTreeSet;

use vox_core::{Document, NoteId, SourceRange, TrackId};

use crate::interaction::TimeSelection;

/// 選んだトラック、時間の範囲、選んだ音符。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelectionState {
    /// トラック一覧で選んでいるトラック。
    pub track: Option<TrackId>,
    /// タイムラインの範囲選択 (範囲指定再生の範囲になる)。
    pub time: Option<TimeSelection>,
    /// ボーカル編集で選んでいる音符。
    pub notes: NoteSelection,
}

/// ボーカル編集で選んでいる音符。 表示対象のトラックの識別子 (`target`)、選んだ音符の識別子の集合 (`ids`)、
/// 起点の音符 (`anchor`。 最後にクリックした音符。 なければ `None`) を持つ。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoteSelection {
    target: Option<TrackId>,
    ids: BTreeSet<NoteId>,
    anchor: Option<NoteId>,
}

impl NoteSelection {
    /// 選んだ音符が属する表示対象のトラック。
    pub fn target(&self) -> Option<TrackId> {
        self.target
    }

    /// 選んだ音符の識別子。
    pub fn ids(&self) -> &BTreeSet<NoteId> {
        &self.ids
    }

    /// 起点の音符。
    pub fn anchor(&self) -> Option<NoteId> {
        self.anchor
    }

    /// `id` の音符を選んでいるか。
    pub fn contains(&self, id: NoteId) -> bool {
        self.ids.contains(&id)
    }

    /// `target` のトラックの `id` の音符だけを選び、起点にする。
    pub fn select_only(&mut self, target: TrackId, id: NoteId) {
        self.move_to(target);
        self.ids.clear();
        self.ids.insert(id);
        self.anchor = Some(id);
    }

    /// `target` のトラックの `id` の音符が選ばれていなければ加え、選ばれていれば外す。 どちらでも起点にする。
    pub fn toggle(&mut self, target: TrackId, id: NoteId) {
        self.move_to(target);
        if !self.ids.remove(&id) {
            self.ids.insert(id);
        }
        self.anchor = Some(id);
    }

    /// 起点から `to` までの、元音源時刻の順で間にある音符 (両端を含む) だけを選ぶ。 起点は変えない。
    /// 起点がない (または `document` の `target` のトラックにない) ときは `select_only` と同じ。
    /// `to` が `target` のトラックになければ何もしない。
    pub fn select_range(&mut self, target: TrackId, document: &Document, to: NoteId) {
        self.move_to(target);
        let ordered = notes_in_source_order(document, target);
        let Some(to_index) = ordered.iter().position(|id| *id == to) else {
            return;
        };
        let Some(anchor_index) = self
            .anchor
            .and_then(|anchor| ordered.iter().position(|id| *id == anchor))
        else {
            self.select_only(target, to);
            return;
        };
        let (first, last) = (anchor_index.min(to_index), anchor_index.max(to_index));
        self.ids = ordered[first..=last].iter().copied().collect();
    }

    /// 四角にかかった音符 `ids` だけを選ぶ。 起点は変えない。
    pub fn select_rect(&mut self, target: TrackId, ids: impl IntoIterator<Item = NoteId>) {
        self.move_to(target);
        self.ids = ids.into_iter().collect();
    }

    /// 四角にかかった音符 `ids` を、今の選択に加える。 起点は変えない。
    pub fn add_rect(&mut self, target: TrackId, ids: impl IntoIterator<Item = NoteId>) {
        self.move_to(target);
        self.ids.extend(ids);
    }

    /// `target` のトラックの `ids` の音符だけを選び、`anchor` を起点にする。 `anchor` は `ids` に含める必要はない
    /// (呼ぶ側が、選んだ音符から起点を決める)。
    pub fn select_notes(
        &mut self,
        target: TrackId,
        ids: impl IntoIterator<Item = NoteId>,
        anchor: NoteId,
    ) {
        self.move_to(target);
        self.ids = ids.into_iter().collect();
        self.anchor = Some(anchor);
    }

    /// `target` のトラックのすべての音符 (無音化したものを含む) を選ぶ。 起点は変えない。
    pub fn select_all(&mut self, target: TrackId, document: &Document) {
        self.move_to(target);
        self.ids = notes_in_source_order(document, target)
            .into_iter()
            .collect();
    }

    /// 選んだ音符の後ろにつながった音符のうち、まだ選んでいないもの (「後ろのつながった音符も選ぶ」で加える音符)。
    /// 元音源時刻の順に返す。 「つながった」は、元音源時刻の順で続く 2 つの音符の、前の `src.end` と次の `src.start` が
    /// 等しいこと (フレーズは見ない)。 `target` がないときは空。
    pub fn connected_after(&self, document: &Document) -> Vec<NoteId> {
        let Some(target) = self.target else {
            return Vec::new();
        };
        let mut added = Vec::new();
        // 直前の音符が、選んであるか加えたものなら、その終わり
        let mut chain_end = None;
        for (src, id) in note_ranges_in_source_order(document, target) {
            let selected = self.ids.contains(&id);
            let connected = chain_end == Some(src.start);
            if connected && !selected {
                added.push(id);
            }
            chain_end = (selected || connected).then_some(src.end);
        }
        added
    }

    /// `connected_after` の音符を選択に加える。 起点は変えない。
    pub fn extend_connected(&mut self, document: &Document) {
        let added = self.connected_after(document);
        self.ids.extend(added);
    }

    /// 選択を解除する (起点もなくす)。 `target` は変えない。
    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// ドキュメントの版か表示対象が変わったときの改め。 `target` が今の `target` と違えば、空にして
    /// (起点もなくして) `target` に付け替える。 同じなら、`document` の `target` のトラックにない識別子を外し、
    /// 起点がなくなっていれば起点もなくす。
    pub fn refresh(&mut self, document: &Document, target: Option<TrackId>) {
        if self.target != target {
            *self = NoteSelection {
                target,
                ids: BTreeSet::new(),
                anchor: None,
            };
            return;
        }
        let Some(target) = target else {
            return;
        };
        let present: BTreeSet<NoteId> = notes_in_source_order(document, target)
            .into_iter()
            .collect();
        self.ids.retain(|id| present.contains(id));
        self.anchor = self.anchor.filter(|id| present.contains(id));
    }

    /// 操作の対象のトラックを `target` にする。 今と違えば、空にして (起点もなくして) 付け替える。
    fn move_to(&mut self, target: TrackId) {
        if self.target != Some(target) {
            *self = NoteSelection {
                target: Some(target),
                ids: BTreeSet::new(),
                anchor: None,
            };
        }
    }
}

/// `document` の `track` の音符の識別子を、元音源時刻 (`src.start`、同じなら識別子) の順に返す。
/// トラックがない、解析結果がないときは空。
fn notes_in_source_order(document: &Document, track: TrackId) -> Vec<NoteId> {
    note_ranges_in_source_order(document, track)
        .into_iter()
        .map(|(_, id)| id)
        .collect()
}

/// `notes_in_source_order` の音符の、(元音源上の範囲, 識別子) の列。
fn note_ranges_in_source_order(document: &Document, track: TrackId) -> Vec<(SourceRange, NoteId)> {
    let Some(analysis) = document
        .tracks()
        .iter()
        .find(|candidate| candidate.id == track)
        .and_then(|track| track.analysis.as_ref())
    else {
        return Vec::new();
    };
    let mut notes: Vec<_> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| (note.src, note.id))
        .collect();
    notes.sort_by_key(|(src, id)| (src.start, *id));
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    use vox_core::{
        AnalysisHash, Cents, FrameCount, Layered, Note, OutputSpan, Phrase, SourceFrame,
        SourceHash, TimingLayers, TrackFrame, TrackRole, VocalAnalysis,
    };

    const TRACK: TrackId = TrackId(1);

    fn id(value: u64) -> NoteId {
        NoteId(value)
    }

    fn ids(values: &[u64]) -> BTreeSet<NoteId> {
        values.iter().copied().map(NoteId).collect()
    }

    /// 識別子 `id`、元音源の `start` から 10 フレームの音符。
    fn note(id: u64, start: u64) -> Note {
        Note {
            id: NoteId(id),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(start + 10),
            },
            center: Layered {
                base: Cents(6000.0),
                auto: None,
                manual: None,
            },
            modulation_scale: Layered {
                base: 1.0,
                auto: None,
                manual: None,
            },
            drift_scale: Layered {
                base: 1.0,
                auto: None,
                manual: None,
            },
            gain_db: Layered {
                base: 0.0,
                auto: None,
                manual: None,
            },
            confidence: 1.0,
            tags: BTreeSet::new(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(10),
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

    /// 歌ってみたボーカルのトラック (識別子 1) に、音符ごとに 1 つのフレーズを持たせたドキュメント。
    /// `(識別子, 元音源の開始)` の並びは、フレーズの並びのまま (元音源時刻の順でなくてもよい)。
    fn document(notes: &[(u64, u64)]) -> Document {
        let phrases = notes
            .iter()
            .map(|&(note_id, start)| {
                std::sync::Arc::new(Phrase::new(vec![note(note_id, start)]).expect("音符が 1 つ"))
            })
            .collect();
        Document::new()
            .with_track_added(TrackRole::CoverVocal, SourceHash([0; 32]), String::new())
            .with_track_analysis(
                TRACK,
                Some(VocalAnalysis {
                    frames: AnalysisHash([0; 32]),
                    phrases,
                    next_note_id: NoteId(100),
                }),
            )
            .expect("トラックがある")
    }

    /// 元音源の範囲を `[start, end)` にした音符を、`phrases` の識別子の並びのとおりにフレーズに分けたドキュメント。
    /// 音符の範囲は、識別子 1〜3 が 10〜40 でくっつき、間が 1 フレーム空いて、4・5 が 41〜61 でくっつく。
    fn two_chains(phrases: &[&[u64]]) -> Document {
        let range = |note_id: u64| match note_id {
            1 => (10, 20),
            2 => (20, 30),
            3 => (30, 40),
            4 => (41, 51),
            _ => (51, 61),
        };
        let phrases = phrases
            .iter()
            .map(|ids| {
                let notes = ids
                    .iter()
                    .map(|&note_id| {
                        let (start, end) = range(note_id);
                        let mut made = note(note_id, start);
                        made.src.end = SourceFrame(end);
                        made
                    })
                    .collect();
                std::sync::Arc::new(Phrase::new(notes).expect("順に並ぶ"))
            })
            .collect();
        Document::new()
            .with_track_added(TrackRole::CoverVocal, SourceHash([0; 32]), String::new())
            .with_track_analysis(
                TRACK,
                Some(VocalAnalysis {
                    frames: AnalysisHash([0; 32]),
                    phrases,
                    next_note_id: NoteId(100),
                }),
            )
            .expect("トラックがある")
    }

    /// 識別子 1・2・3・4 の音符が元音源時刻の順に並ぶドキュメント。
    fn four_notes() -> Document {
        document(&[(1, 0), (2, 100), (3, 200), (4, 300)])
    }

    fn selection(target: u64, selected: &[u64], anchor: Option<u64>) -> NoteSelection {
        NoteSelection {
            target: Some(TrackId(target)),
            ids: ids(selected),
            anchor: anchor.map(NoteId),
        }
    }

    #[test]
    fn contains_tells_whether_the_id_is_selected() {
        let notes = selection(1, &[2, 4], Some(2));
        assert!(notes.contains(id(2)));
        assert!(!notes.contains(id(3)));
        assert!(notes.contains(id(4)));
    }

    // ---- select_only ----

    #[test]
    fn select_only_selects_just_that_note_and_makes_it_the_anchor() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.select_only(TRACK, id(3));
        assert_eq!(notes, selection(1, &[3], Some(3)));
    }

    #[test]
    fn select_only_on_another_target_replaces_the_target() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.select_only(TrackId(2), id(5));
        assert_eq!(notes, selection(2, &[5], Some(5)));
    }

    // ---- select_notes ----

    #[test]
    fn select_notes_replaces_the_selection_and_sets_the_anchor() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.select_notes(TRACK, [id(3), id(5)], id(5));
        assert_eq!(notes, selection(1, &[3, 5], Some(5)));
    }

    #[test]
    fn select_notes_on_another_target_replaces_the_target() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.select_notes(TrackId(2), [id(7)], id(7));
        assert_eq!(notes, selection(2, &[7], Some(7)));
    }

    // ---- toggle ----

    #[test]
    fn toggle_adds_an_unselected_note_and_makes_it_the_anchor() {
        let mut notes = selection(1, &[1], Some(1));
        notes.toggle(TRACK, id(3));
        assert_eq!(notes, selection(1, &[1, 3], Some(3)));
    }

    #[test]
    fn toggle_removes_a_selected_note_and_still_makes_it_the_anchor() {
        let mut notes = selection(1, &[1, 3], Some(1));
        notes.toggle(TRACK, id(3));
        assert_eq!(notes, selection(1, &[1], Some(3)));
    }

    #[test]
    fn toggle_on_an_empty_selection_selects_the_note() {
        let mut notes = NoteSelection::default();
        notes.toggle(TRACK, id(2));
        assert_eq!(notes, selection(1, &[2], Some(2)));
    }

    // ---- select_range ----

    #[test]
    fn select_range_after_the_anchor_selects_both_ends_and_between_and_keeps_the_anchor() {
        let document = four_notes();
        let mut notes = selection(1, &[1, 4], Some(2));
        notes.select_range(TRACK, &document, id(4));
        assert_eq!(notes, selection(1, &[2, 3, 4], Some(2)));
    }

    #[test]
    fn select_range_before_the_anchor_selects_both_ends_and_between_and_keeps_the_anchor() {
        let document = four_notes();
        let mut notes = selection(1, &[4], Some(3));
        notes.select_range(TRACK, &document, id(1));
        assert_eq!(notes, selection(1, &[1, 2, 3], Some(3)));
    }

    #[test]
    fn select_range_on_the_anchor_itself_selects_only_it() {
        let document = four_notes();
        let mut notes = selection(1, &[1, 2, 3], Some(2));
        notes.select_range(TRACK, &document, id(2));
        assert_eq!(notes, selection(1, &[2], Some(2)));
    }

    #[test]
    fn select_range_without_an_anchor_is_the_same_as_a_click() {
        let document = four_notes();
        let mut notes = selection(1, &[1, 2], None);
        notes.select_range(TRACK, &document, id(3));
        assert_eq!(notes, selection(1, &[3], Some(3)));
    }

    #[test]
    fn select_range_follows_the_source_time_order_not_the_phrase_order() {
        // フレーズの並びは 識別子 3 (元音源 200)、1 (0)、2 (100)。 元音源時刻の順は 1、2、3
        let document = document(&[(3, 200), (1, 0), (2, 100)]);
        let mut notes = selection(1, &[1], Some(1));
        notes.select_range(TRACK, &document, id(3));
        assert_eq!(notes, selection(1, &[1, 2, 3], Some(1)));
    }

    #[test]
    fn select_range_to_a_note_that_is_not_in_the_track_changes_nothing() {
        let document = four_notes();
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.select_range(TRACK, &document, id(9));
        assert_eq!(notes, selection(1, &[1, 2], Some(2)));
    }

    // ---- select_rect・add_rect ----

    #[test]
    fn select_rect_replaces_the_selection_and_keeps_the_anchor() {
        let mut notes = selection(1, &[1, 2], Some(1));
        notes.select_rect(TRACK, [id(3), id(4)]);
        assert_eq!(notes, selection(1, &[3, 4], Some(1)));
    }

    #[test]
    fn select_rect_with_no_notes_empties_the_selection_and_keeps_the_anchor() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.select_rect(TRACK, []);
        assert_eq!(notes, selection(1, &[], Some(2)));
    }

    #[test]
    fn add_rect_adds_to_the_selection_and_keeps_the_anchor() {
        let mut notes = selection(1, &[1, 2], Some(1));
        notes.add_rect(TRACK, [id(2), id(4)]);
        assert_eq!(notes, selection(1, &[1, 2, 4], Some(1)));
    }

    // ---- select_all・clear ----

    #[test]
    fn select_all_selects_every_note_of_the_track_including_muted_ones_and_keeps_the_anchor() {
        let mut muted = note(2, 100);
        muted.muted = true;
        let phrases = vec![
            std::sync::Arc::new(Phrase::new(vec![note(1, 0), muted]).expect("順に並ぶ")),
            std::sync::Arc::new(Phrase::new(vec![note(3, 200)]).expect("音符が 1 つ")),
        ];
        let document = Document::new()
            .with_track_added(TrackRole::CoverVocal, SourceHash([0; 32]), String::new())
            .with_track_analysis(
                TRACK,
                Some(VocalAnalysis {
                    frames: AnalysisHash([0; 32]),
                    phrases,
                    next_note_id: NoteId(100),
                }),
            )
            .expect("トラックがある");
        let mut notes = selection(1, &[1], Some(1));
        notes.select_all(TRACK, &document);
        assert_eq!(notes, selection(1, &[1, 2, 3], Some(1)));
    }

    #[test]
    fn clear_empties_the_selection_and_the_anchor_but_keeps_the_target() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.clear();
        assert_eq!(notes, selection(1, &[], None));
    }

    // ---- connected_after・extend_connected (f122 K7) ----

    #[test]
    fn connected_after_takes_the_notes_behind_up_to_the_first_gap() {
        // (選ぶ音符, 加わる音符)
        let cases: [(&[u64], &[u64]); 7] = [
            (&[1], &[2, 3]),
            (&[1, 4], &[2, 3, 5]),
            (&[2], &[3]),
            (&[1, 2], &[3]),
            (&[3], &[]),
            (&[1, 2, 3, 4, 5], &[]),
            (&[], &[]),
        ];
        // フレーズは、全体で 1 つ、2 と 3 の間で切れる、元音源時刻の順と違う並びの 3 通り
        let layouts: [&[&[u64]]; 3] = [
            &[&[1, 2, 3, 4, 5]],
            &[&[1, 2], &[3, 4, 5]],
            &[&[4, 5], &[3], &[1], &[2]],
        ];
        for layout in layouts {
            let document = two_chains(layout);
            for (selected, added) in cases {
                let notes = selection(1, selected, None);
                let added: Vec<NoteId> = added.iter().copied().map(NoteId).collect();
                assert_eq!(
                    notes.connected_after(&document),
                    added,
                    "{selected:?} {layout:?}"
                );
            }
        }
    }

    #[test]
    fn extend_connected_adds_the_notes_behind_and_keeps_the_selection_and_the_anchor() {
        let document = two_chains(&[&[1, 2, 3, 4, 5]]);
        let mut notes = selection(1, &[1, 4], Some(4));
        notes.extend_connected(&document);
        assert_eq!(notes, selection(1, &[1, 2, 3, 4, 5], Some(4)));
    }

    // ---- refresh ----

    #[test]
    fn refresh_with_a_new_target_empties_the_selection_and_the_anchor() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.refresh(&four_notes(), Some(TrackId(2)));
        assert_eq!(notes, selection(2, &[], None));
    }

    #[test]
    fn refresh_with_no_target_empties_the_selection_and_the_target() {
        let mut notes = selection(1, &[1, 2], Some(2));
        notes.refresh(&four_notes(), None);
        assert_eq!(notes, NoteSelection::default());
    }

    #[test]
    fn refresh_drops_ids_that_are_not_in_the_document() {
        // 識別子 2 と 4 はドキュメントにある。 3 はない
        let document = document(&[(1, 0), (2, 100), (4, 300)]);
        let mut notes = selection(1, &[2, 3, 4], Some(2));
        notes.refresh(&document, Some(TRACK));
        assert_eq!(notes, selection(1, &[2, 4], Some(2)));
    }

    #[test]
    fn refresh_drops_the_anchor_when_the_note_is_gone_and_keeps_the_rest() {
        let document = document(&[(1, 0), (2, 100)]);
        let mut notes = selection(1, &[1, 2, 3], Some(3));
        notes.refresh(&document, Some(TRACK));
        assert_eq!(notes, selection(1, &[1, 2], None));
    }

    #[test]
    fn refresh_keeps_an_anchor_that_is_in_the_document_even_when_it_is_not_selected() {
        let mut notes = selection(1, &[2], Some(1));
        notes.refresh(&four_notes(), Some(TRACK));
        assert_eq!(notes, selection(1, &[2], Some(1)));
    }

    #[test]
    fn refresh_empties_the_selection_when_the_target_track_has_no_such_notes() {
        let mut notes = selection(1, &[1, 2], Some(1));
        notes.refresh(&Document::new(), Some(TRACK));
        assert_eq!(notes, selection(1, &[], None));
    }
}
