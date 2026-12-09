//! 不変のドキュメント。

use std::sync::Arc;

use crate::{SourceHash, Track, TrackId, TrackRole};

/// プロジェクトの編集状態を表す不変の値。変更は新しい版を作る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    tracks: Vec<Arc<Track>>,
    next_track_id: TrackId,
}

impl Document {
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            next_track_id: TrackId(1),
        }
    }

    pub fn tracks(&self) -> &[Arc<Track>] {
        &self.tracks
    }

    pub fn next_track_id(&self) -> TrackId {
        self.next_track_id
    }

    /// トラックを末尾に加えた新しい版を返す。既存のトラックの `Arc` は共有する。
    pub fn with_track_added(&self, role: TrackRole, source: SourceHash, name: String) -> Document {
        let track = Track {
            id: self.next_track_id,
            role,
            source,
            name,
        };
        let mut tracks = self.tracks.clone();
        tracks.push(Arc::new(track));
        Document {
            tracks,
            next_track_id: TrackId(self.next_track_id.0 + 1),
        }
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
    fn add_track_shares_existing_track_arc_with_previous_version() {
        let first = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "a".to_string());
        let second = first.with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string());
        assert!(Arc::ptr_eq(&first.tracks()[0], &second.tracks()[0]));
    }
}
