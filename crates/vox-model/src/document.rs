//! 不変のドキュメント。

use std::sync::Arc;

use crate::{
    AutoPitchRecord, FrameCount, FrameOffset, MusicalKey, Phrase, SourceHash, Track, TrackId,
    TrackRole, VocalAnalysis,
};

#[cfg(test)]
thread_local! {
    /// テストのときだけ。 `same_content` がフレーズの値を比べた回数。
    static PHRASE_VALUE_COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// プロジェクトの編集状態を表す不変の値。変更は新しい版を作る。
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    tracks: Vec<Arc<Track>>,
    next_track_id: TrackId,
    key: Option<MusicalKey>,
    auto_pitch: Option<AutoPitchRecord>,
}

impl Document {
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            next_track_id: TrackId(1),
            key: None,
            auto_pitch: None,
        }
    }

    /// 保存したプロジェクトを読み込むときの組み立て。 トラックの並びと次に振る識別子をそのまま持つ。
    /// 呼び出し側が、識別子が 1 以上で重ならないこと、`next_track_id` が最大の識別子より大きいことを確かめておく。
    pub fn from_parts(tracks: Vec<Arc<Track>>, next_track_id: TrackId) -> Document {
        Document {
            tracks,
            next_track_id,
            key: None,
            auto_pitch: None,
        }
    }

    pub fn tracks(&self) -> &[Arc<Track>] {
        &self.tracks
    }

    pub fn next_track_id(&self) -> TrackId {
        self.next_track_id
    }

    /// 楽曲のキー。 未設定 (キーなし) なら `None`。
    pub fn key(&self) -> Option<MusicalKey> {
        self.key
    }

    /// 自動ピッチ補正の記録。 補正していなければ `None`。
    pub fn auto_pitch(&self) -> Option<AutoPitchRecord> {
        self.auto_pitch
    }

    /// キーを `key` に置き換えた新しい版を返す。 トラックの `Arc` はすべて共有し、補正の記録は変えない。
    pub fn with_key(&self, key: Option<MusicalKey>) -> Document {
        Document {
            key,
            ..self.clone()
        }
    }

    /// 自動ピッチ補正の記録を `record` に置き換えた新しい版を返す。 トラックの `Arc` はすべて共有し、キーは変えない。
    pub fn with_auto_pitch(&self, record: Option<AutoPitchRecord>) -> Document {
        Document {
            auto_pitch: record,
            ..self.clone()
        }
    }

    /// トラックを末尾に加えた新しい版を返す。既存のトラックの `Arc` は共有する。
    pub fn with_track_added(&self, role: TrackRole, source: SourceHash, name: String) -> Document {
        let track = Track {
            id: self.next_track_id,
            role,
            source,
            name,
            volume_db: 0.0,
            pan: 0.0,
            fade_in: FrameCount(0),
            fade_out: FrameCount(0),
            mute: false,
            solo: false,
            visible: true,
            offset: FrameOffset(0),
            analysis: None,
        };
        let mut tracks = self.tracks.clone();
        tracks.push(Arc::new(track));
        Document {
            tracks,
            next_track_id: TrackId(self.next_track_id.0 + 1),
            key: self.key,
            auto_pitch: self.auto_pitch,
        }
    }

    /// 識別子 `id` のトラックを取り除いた新しい版を返す。 `next_track_id` は変えない (識別子を再利用しない)。
    /// そのトラックがなければ `None`。
    pub fn with_track_removed(&self, id: TrackId) -> Option<Document> {
        let position = self.tracks.iter().position(|track| track.id == id)?;
        let mut tracks = self.tracks.clone();
        tracks.remove(position);
        Some(Document {
            tracks,
            next_track_id: self.next_track_id,
            key: self.key,
            auto_pitch: self.auto_pitch,
        })
    }

    /// `track` と同じ識別子のトラックを `track` に置き換えた新しい版を返す (並びの位置は変えない)。
    /// そのトラックがなければ `None`。
    pub fn with_track_replaced(&self, track: Track) -> Option<Document> {
        let position = self.tracks.iter().position(|old| old.id == track.id)?;
        let mut tracks = self.tracks.clone();
        tracks[position] = Arc::new(track);
        Some(Document {
            tracks,
            next_track_id: self.next_track_id,
            key: self.key,
            auto_pitch: self.auto_pitch,
        })
    }

    /// 識別子 `id` のトラックの解析結果を `analysis` に置き換えた新しい版を返す。
    /// ほかのトラックの `Arc` と、渡された `VocalAnalysis` のフレーズの `Arc` は共有する。
    /// そのトラックがなければ `None`。
    pub fn with_track_analysis(
        &self,
        id: TrackId,
        analysis: Option<VocalAnalysis>,
    ) -> Option<Document> {
        let track = self.tracks.iter().find(|track| track.id == id)?;
        let mut replaced = (**track).clone();
        replaced.analysis = analysis;
        self.with_track_replaced(replaced)
    }

    /// `other` と値が等しいか。 `==` と同じ結果を返す。
    ///
    /// トラックと、解析結果の中のフレーズは、`Arc` のポインタが同じならその中を比べずに等しいとする。
    /// ポインタが違うときは値で比べる (短絡は等しいときの近道だけ)。 ポインタが同じなら等しいと言えるのは、
    /// ドキュメントの浮動小数点の値がどれも有限で、有限なら `x == x` だから。
    /// ドラッグの更新で毎回、変わっていないトラックとフレーズの全音符を比べないために使う。
    ///
    /// ポインタが同じなら同じ実体なので、等しいとする方が呼び出し側にとって正しい (`==` が NaN で偽になるのは、
    /// 同じ実体を「違う」と言う誤りになる)。 有限でない値を持つ項目をドキュメントに足すときは、この前提を見直す。
    pub fn same_content(&self, other: &Document) -> bool {
        // 項目を足したら、ここで受け取る形が合わなくなり、比べ漏れをコンパイルで知らせる。
        let Document {
            tracks,
            next_track_id,
            key,
            auto_pitch,
        } = self;
        *next_track_id == other.next_track_id
            && *key == other.key
            && *auto_pitch == other.auto_pitch
            && tracks.len() == other.tracks.len()
            && tracks
                .iter()
                .zip(&other.tracks)
                .all(|(left, right)| Arc::ptr_eq(left, right) || same_track_content(left, right))
    }
}

/// `left` と `right` のトラックの値が等しいか (`Track` の `==` と同じ結果)。 解析結果の中のフレーズは `Arc` で短絡する。
fn same_track_content(left: &Track, right: &Track) -> bool {
    // 項目を足したら、ここで受け取る形が合わなくなり、比べ漏れをコンパイルで知らせる。
    let Track {
        id,
        role,
        source,
        name,
        volume_db,
        pan,
        fade_in,
        fade_out,
        mute,
        solo,
        visible,
        offset,
        analysis,
    } = left;
    *id == right.id
        && *role == right.role
        && *source == right.source
        && *name == right.name
        && *volume_db == right.volume_db
        && *pan == right.pan
        && *fade_in == right.fade_in
        && *fade_out == right.fade_out
        && *mute == right.mute
        && *solo == right.solo
        && *visible == right.visible
        && *offset == right.offset
        && match (analysis, &right.analysis) {
            (Some(left), Some(right)) => same_analysis_content(left, right),
            (None, None) => true,
            _ => false,
        }
}

/// `left` と `right` の解析結果の値が等しいか (`VocalAnalysis` の `==` と同じ結果)。 フレーズは `Arc` で短絡する。
fn same_analysis_content(left: &VocalAnalysis, right: &VocalAnalysis) -> bool {
    // 項目を足したら、ここで受け取る形が合わなくなり、比べ漏れをコンパイルで知らせる。
    let VocalAnalysis {
        frames,
        phrases,
        next_note_id,
    } = left;
    *frames == right.frames
        && *next_note_id == right.next_note_id
        && phrases.len() == right.phrases.len()
        && phrases
            .iter()
            .zip(&right.phrases)
            .all(|(left, right)| Arc::ptr_eq(left, right) || same_phrase_value(left, right))
}

/// フレーズの値を比べる。 テストのときは、比べた回数を数える。
fn same_phrase_value(left: &Phrase, right: &Phrase) -> bool {
    #[cfg(test)]
    PHRASE_VALUE_COMPARISONS.with(|count| count.set(count.get() + 1));
    left == right
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::analysis::fixtures;
    use crate::{AnalysisHash, KeyMode, NoteId, Phrase};

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    #[test]
    fn new_document_has_no_tracks_and_next_id_one() {
        let doc = Document::new();
        assert!(doc.tracks().is_empty());
        assert_eq!(doc.next_track_id(), TrackId(1));
    }

    #[test]
    fn add_three_tracks_assigns_ids_1_2_3_in_append_order() {
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, hash(1), "a".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string())
            .with_track_added(TrackRole::OriginalMix, hash(3), "c".to_string());
        let ids: Vec<u64> = doc.tracks().iter().map(|t| t.id.0).collect();
        assert_eq!(ids, vec![1, 2, 3]);
        let names: Vec<&str> = doc.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["a", "b", "c"]);
        assert_eq!(doc.tracks()[1].role, TrackRole::CoverVocal);
        assert_eq!(doc.tracks()[2].source, hash(3));
        assert_eq!(doc.next_track_id(), TrackId(4));
    }

    #[test]
    fn add_track_keeps_previous_version_unchanged() {
        let first = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "a".to_string());
        let _second = first.with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string());
        assert_eq!(first.tracks().len(), 1);
        assert_eq!(first.next_track_id(), TrackId(2));
    }

    #[test]
    fn added_track_has_the_default_settings() {
        let doc = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "a".to_string());
        let track = &doc.tracks()[0];
        assert_eq!(track.volume_db.to_bits(), 0.0_f64.to_bits());
        assert_eq!(track.pan.to_bits(), 0.0_f64.to_bits());
        assert_eq!(track.fade_in, FrameCount(0));
        assert_eq!(track.fade_out, FrameCount(0));
        assert!(!track.mute);
        assert!(!track.solo);
        assert!(track.visible);
        assert_eq!(track.offset, FrameOffset(0));
    }

    fn three_tracks() -> Document {
        Document::new()
            .with_track_added(TrackRole::Karaoke, hash(1), "x".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(2), "y".to_string())
            .with_track_added(TrackRole::OriginalMix, hash(3), "z".to_string())
    }

    #[test]
    fn remove_track_drops_only_that_track_and_keeps_next_id() {
        let doc = three_tracks();
        let removed = doc.with_track_removed(TrackId(2));
        assert!(removed.is_some(), "存在するトラックは取り除ける");
        let removed = removed.unwrap();
        let names: Vec<&str> = removed.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["x", "z"]);
        assert_eq!(removed.next_track_id(), TrackId(4));
        assert_eq!(doc.tracks().len(), 3);
        assert!(Arc::ptr_eq(&doc.tracks()[0], &removed.tracks()[0]));
    }

    #[test]
    fn remove_unknown_track_is_none() {
        assert!(three_tracks().with_track_removed(TrackId(9)).is_none());
        assert!(Document::new().with_track_removed(TrackId(1)).is_none());
    }

    #[test]
    fn replace_track_keeps_position_and_shares_the_others() {
        let doc = three_tracks();
        let mut changed = (*doc.tracks()[1]).clone();
        changed.name = "w".to_string();
        let replaced = doc.with_track_replaced(changed);
        assert!(replaced.is_some(), "存在するトラックは置き換えられる");
        let replaced = replaced.unwrap();
        let names: Vec<&str> = replaced.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["x", "w", "z"]);
        assert_eq!(doc.tracks()[1].name, "y");
        assert!(Arc::ptr_eq(&doc.tracks()[0], &replaced.tracks()[0]));
        assert!(Arc::ptr_eq(&doc.tracks()[2], &replaced.tracks()[2]));
        assert_eq!(replaced.next_track_id(), TrackId(4));
    }

    #[test]
    fn replace_unknown_track_is_none() {
        let doc = three_tracks();
        let mut ghost = (*doc.tracks()[0]).clone();
        ghost.id = TrackId(9);
        assert!(doc.with_track_replaced(ghost).is_none());
    }

    #[test]
    fn from_parts_keeps_the_track_order_and_the_next_id() {
        let source = three_tracks();
        let tracks: Vec<Arc<Track>> = vec![source.tracks()[2].clone(), source.tracks()[0].clone()];
        let doc = Document::from_parts(tracks, TrackId(7));
        let names: Vec<&str> = doc.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["z", "x"]);
        assert_eq!(doc.next_track_id(), TrackId(7));
        assert!(Arc::ptr_eq(&doc.tracks()[1], &source.tracks()[0]));
    }

    #[test]
    fn from_parts_of_no_tracks_with_next_id_one_equals_a_new_document() {
        assert_eq!(
            Document::from_parts(Vec::new(), TrackId(1)),
            Document::new()
        );
        assert_ne!(
            Document::from_parts(Vec::new(), TrackId(2)),
            Document::new()
        );
    }

    fn sample_analysis() -> VocalAnalysis {
        let first = fixtures::expect_some(Phrase::new(vec![fixtures::note1()]), "フレーズ 1");
        let second = fixtures::expect_some(Phrase::new(vec![fixtures::note2()]), "フレーズ 2");
        VocalAnalysis {
            frames: AnalysisHash([0xab; 32]),
            phrases: vec![Arc::new(first), Arc::new(second)],
            next_note_id: NoteId(3),
        }
    }

    #[test]
    fn with_track_analysis_shares_other_tracks_and_given_phrases() {
        let doc = three_tracks();
        let analysis = sample_analysis();
        let replaced = fixtures::expect_some(
            doc.with_track_analysis(TrackId(2), Some(analysis.clone())),
            "存在するトラックは置き換えられる",
        );
        // ほかのトラックの Arc は共有される。
        assert!(Arc::ptr_eq(&doc.tracks()[0], &replaced.tracks()[0]));
        assert!(Arc::ptr_eq(&doc.tracks()[2], &replaced.tracks()[2]));
        // 渡したフレーズの Arc は共有される。
        let stored =
            fixtures::expect_some(replaced.tracks()[1].analysis.as_ref(), "解析結果が置かれる");
        assert_eq!(stored.phrases.len(), 2);
        for (given, kept) in analysis.phrases.iter().zip(&stored.phrases) {
            assert!(Arc::ptr_eq(given, kept));
        }
        assert_eq!(stored.frames, analysis.frames);
        assert_eq!(stored.next_note_id, NoteId(3));
        // 置き換えたのは解析結果だけで、並びと元の版は変わらない。
        let names: Vec<&str> = replaced.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["x", "y", "z"]);
        assert_eq!(replaced.next_track_id(), TrackId(4));
        assert_eq!(doc.tracks()[1].analysis, None);
        // 解析結果を取り除くこともできる。
        let cleared = fixtures::expect_some(
            replaced.with_track_analysis(TrackId(2), None),
            "存在するトラックは置き換えられる",
        );
        assert_eq!(cleared.tracks()[1].analysis, None);
    }

    #[test]
    fn with_track_analysis_of_an_unknown_track_is_none() {
        assert!(
            three_tracks()
                .with_track_analysis(TrackId(9), Some(sample_analysis()))
                .is_none()
        );
        assert!(
            Document::new()
                .with_track_analysis(TrackId(1), None)
                .is_none()
        );
    }

    #[test]
    fn added_track_has_no_analysis() {
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        assert_eq!(doc.tracks()[0].analysis, None);
    }

    #[test]
    fn add_track_shares_existing_track_arc_with_previous_version() {
        let first = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "a".to_string());
        let second = first.with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string());
        assert!(Arc::ptr_eq(&first.tracks()[0], &second.tracks()[0]));
    }

    fn a_minor() -> MusicalKey {
        let key = MusicalKey::new(9, KeyMode::Minor);
        assert!(key.is_some());
        key.unwrap()
    }

    fn record() -> AutoPitchRecord {
        AutoPitchRecord {
            key: Some(a_minor()),
            reanalyzed: true,
        }
    }

    #[test]
    fn document_key_and_auto_pitch_default_to_none() {
        let new = Document::new();
        assert_eq!(new.key(), None);
        assert_eq!(new.auto_pitch(), None);
        let parts = Document::from_parts(Vec::new(), TrackId(1));
        assert_eq!(parts.key(), None);
        assert_eq!(parts.auto_pitch(), None);
    }

    #[test]
    fn with_key_shares_tracks_and_keeps_auto_pitch() {
        let base = three_tracks().with_auto_pitch(Some(record()));
        let keyed = base.with_key(Some(a_minor()));
        assert_eq!(keyed.key(), Some(a_minor()));
        assert_eq!(keyed.auto_pitch(), Some(record()));
        assert_eq!(base.key(), None, "元の版は変わらない");
        assert_eq!(keyed.next_track_id(), base.next_track_id());
        assert_eq!(keyed.tracks().len(), 3);
        for (old, new) in base.tracks().iter().zip(keyed.tracks()) {
            assert!(Arc::ptr_eq(old, new));
        }
        assert_eq!(keyed.with_key(None).key(), None);
    }

    #[test]
    fn with_auto_pitch_shares_tracks_and_keeps_key() {
        let base = three_tracks().with_key(Some(a_minor()));
        let recorded = base.with_auto_pitch(Some(record()));
        assert_eq!(recorded.auto_pitch(), Some(record()));
        assert_eq!(recorded.key(), Some(a_minor()));
        assert_eq!(base.auto_pitch(), None, "元の版は変わらない");
        for (old, new) in base.tracks().iter().zip(recorded.tracks()) {
            assert!(Arc::ptr_eq(old, new));
        }
        assert_eq!(recorded.with_auto_pitch(None).auto_pitch(), None);
    }

    #[test]
    fn track_edits_keep_the_key_and_the_auto_pitch_record() {
        let base = three_tracks()
            .with_key(Some(a_minor()))
            .with_auto_pitch(Some(record()));
        let added = base.with_track_added(TrackRole::Karaoke, hash(4), "w".to_string());
        let mut changed = (*base.tracks()[1]).clone();
        changed.name = "w".to_string();
        let replaced = base.with_track_replaced(changed);
        assert!(replaced.is_some());
        let removed = base.with_track_removed(TrackId(2));
        assert!(removed.is_some());
        let analyzed = base.with_track_analysis(TrackId(1), None);
        assert!(analyzed.is_some());
        let versions = [
            added,
            replaced.unwrap(),
            removed.unwrap(),
            analyzed.unwrap(),
        ];
        for doc in versions {
            assert_eq!(doc.key(), Some(a_minor()));
            assert_eq!(doc.auto_pitch(), Some(record()));
        }
    }

    /// トラック 3 つで、2 番目に `sample_analysis` を持つ。 キーと補正の記録も置く。
    fn analyzed_document() -> Document {
        let analyzed = fixtures::expect_some(
            three_tracks().with_track_analysis(TrackId(2), Some(sample_analysis())),
            "解析結果を置く",
        );
        analyzed
            .with_key(Some(a_minor()))
            .with_auto_pitch(Some(record()))
    }

    /// 値は同じで、トラックとフレーズの `Arc` をすべて新しく作った版。
    fn deep_copy(doc: &Document) -> Document {
        let tracks: Vec<Arc<Track>> = doc
            .tracks()
            .iter()
            .map(|track| {
                let mut copy = (**track).clone();
                if let Some(analysis) = &mut copy.analysis {
                    analysis.phrases = analysis
                        .phrases
                        .iter()
                        .map(|phrase| Arc::new((**phrase).clone()))
                        .collect();
                }
                Arc::new(copy)
            })
            .collect();
        let mut copy = Document::from_parts(tracks, doc.next_track_id());
        copy = copy.with_key(doc.key());
        copy.with_auto_pitch(doc.auto_pitch())
    }

    /// 2 番目のトラックを `edit` で変えて新しい `Arc` に置いた版 (ほかのトラックの `Arc` は共有する)。
    fn with_second_track_edited(doc: &Document, edit: impl FnOnce(&mut Track)) -> Document {
        let mut track = (*doc.tracks()[1]).clone();
        edit(&mut track);
        fixtures::expect_some(
            doc.with_track_replaced(track),
            "2 番目のトラックを置き換える",
        )
    }

    fn phrase_value_comparisons() -> usize {
        PHRASE_VALUE_COMPARISONS.with(Cell::get)
    }

    fn reset_phrase_value_comparisons() {
        PHRASE_VALUE_COMPARISONS.with(|count| count.set(0));
    }

    /// `same_content` が `==` と同じ結果を返し、向きを入れ替えても変わらないことを確かめる。
    #[track_caller]
    fn assert_same_content_matches_eq(left: &Document, right: &Document, expected: bool) {
        assert_eq!(left == right, expected, "== の結果");
        assert_eq!(left.same_content(right), expected, "same_content の結果");
        assert_eq!(right.same_content(left), expected, "逆向きの結果");
    }

    #[test]
    fn same_content_is_true_for_the_same_arcs() {
        let doc = analyzed_document();
        let shared = doc.clone();
        assert!(Arc::ptr_eq(&doc.tracks()[1], &shared.tracks()[1]));
        assert_same_content_matches_eq(&doc, &shared, true);
        assert_same_content_matches_eq(&doc, &doc, true);
        assert_same_content_matches_eq(&Document::new(), &Document::new(), true);
    }

    #[test]
    fn same_content_is_true_for_different_arcs_with_equal_values() {
        let doc = analyzed_document();
        let copy = deep_copy(&doc);
        assert!(!Arc::ptr_eq(&doc.tracks()[1], &copy.tracks()[1]));
        assert_same_content_matches_eq(&doc, &copy, true);
    }

    #[test]
    fn same_content_is_false_when_a_track_value_differs() {
        let doc = analyzed_document();
        let renamed = with_second_track_edited(&doc, |track| track.name = "w".to_string());
        assert_same_content_matches_eq(&doc, &renamed, false);
        let louder = with_second_track_edited(&doc, |track| track.volume_db = 3.0);
        assert_same_content_matches_eq(&doc, &louder, false);
        let no_analysis = with_second_track_edited(&doc, |track| track.analysis = None);
        assert_same_content_matches_eq(&doc, &no_analysis, false);
        let other_frames = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.frames = AnalysisHash([0xcd; 32]);
            }
        });
        assert_same_content_matches_eq(&doc, &other_frames, false);
        let other_next_note = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.next_note_id = NoteId(9);
            }
        });
        assert_same_content_matches_eq(&doc, &other_next_note, false);
    }

    #[test]
    fn same_content_is_false_when_a_note_value_in_a_phrase_differs() {
        let doc = analyzed_document();
        let edited = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                let mut note = analysis.phrases[1].notes()[0].clone();
                note.muted = true;
                let phrase = fixtures::expect_some(Phrase::new(vec![note]), "フレーズ");
                analysis.phrases[1] = Arc::new(phrase);
            }
        });
        // 1 つ目のフレーズの `Arc` は共有したまま、2 つ目だけが違う。
        let before = doc.tracks()[1].analysis.as_ref();
        let after = edited.tracks()[1].analysis.as_ref();
        assert!(matches!((before, after), (Some(b), Some(a))
            if Arc::ptr_eq(&b.phrases[0], &a.phrases[0]) && !Arc::ptr_eq(&b.phrases[1], &a.phrases[1])));
        assert_same_content_matches_eq(&doc, &edited, false);
    }

    #[test]
    fn same_content_is_false_when_the_phrase_count_differs() {
        let doc = analyzed_document();
        let fewer = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.phrases.pop();
            }
        });
        assert_same_content_matches_eq(&doc, &fewer, false);
    }

    #[test]
    fn same_content_is_false_when_the_track_count_differs() {
        let doc = analyzed_document();
        let more = doc.with_track_added(TrackRole::Karaoke, hash(9), "n".to_string());
        assert_same_content_matches_eq(&doc, &more, false);
        let fewer = fixtures::expect_some(doc.with_track_removed(TrackId(3)), "取り除く");
        assert_same_content_matches_eq(&doc, &fewer, false);
    }

    #[test]
    fn same_content_is_false_when_a_top_level_value_differs() {
        let doc = analyzed_document();
        assert_same_content_matches_eq(&doc, &doc.with_key(None), false);
        assert_same_content_matches_eq(&doc, &doc.with_auto_pitch(None), false);
        let other_next_id = Document::from_parts(doc.tracks().to_vec(), TrackId(9));
        let same_next_id = Document::from_parts(doc.tracks().to_vec(), doc.next_track_id());
        assert_same_content_matches_eq(&doc, &other_next_id.with_key(doc.key()), false);
        assert_same_content_matches_eq(
            &doc,
            &same_next_id
                .with_key(doc.key())
                .with_auto_pitch(doc.auto_pitch()),
            true,
        );
    }

    #[test]
    fn same_content_does_not_compare_phrases_of_shared_tracks_or_shared_phrases() {
        let doc = analyzed_document();
        // トラックの `Arc` が同じなら、フレーズの値を比べない。
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&doc.clone()));
        assert_eq!(phrase_value_comparisons(), 0);
        // トラックの `Arc` は違うが、フレーズの `Arc` が同じなら、フレーズの値を比べない。
        let replaced = with_second_track_edited(&doc, |_| {});
        assert!(!Arc::ptr_eq(&doc.tracks()[1], &replaced.tracks()[1]));
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&replaced));
        assert_eq!(phrase_value_comparisons(), 0);
    }

    #[test]
    fn same_content_compares_only_the_phrases_with_a_different_arc() {
        let doc = analyzed_document();
        // フレーズの `Arc` が違えば値で比べる (短絡は等しいときの近道だけ)。
        let copy = deep_copy(&doc);
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&copy));
        assert_eq!(phrase_value_comparisons(), 2);
        // 2 つ目だけ別の `Arc` なら、その 1 つだけを比べる。
        let one_copied = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.phrases[1] = Arc::new((*analysis.phrases[1]).clone());
            }
        });
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&one_copied));
        assert_eq!(phrase_value_comparisons(), 1);
    }
}
