//! 不変のドキュメント。

use std::sync::Arc;

use crate::{
    AutoPitchRecord, FrameCount, FrameOffset, MusicalKey, SourceHash, Track, TrackId, TrackRole,
    VocalAnalysis,
};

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
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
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
}
