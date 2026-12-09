//! ドキュメントを変更するコマンド。 適用すると新しい版のドキュメントができる。

use vox_model::{Document, SourceHash, TrackRole};

/// ドキュメントを変更する操作の単位 (Undo/Redo の単位でもある。 Undo/Redo は f005)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// トラックを一覧の末尾に加える。 読み込みの完了で使う最初のコマンド。
    AddTrack {
        role: TrackRole,
        source: SourceHash,
        name: String,
    },
}

impl Command {
    /// `doc` にコマンドを適用した新しい版を返す。 `doc` は変わらない。
    pub(crate) fn apply_to(&self, doc: &Document) -> Document {
        match self {
            Command::AddTrack { role, source, name } => {
                doc.with_track_added(*role, *source, name.clone())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_model::TrackId;

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    #[test]
    fn add_track_appends_a_track_with_the_next_id_and_leaves_the_old_version_unchanged() {
        let old = Document::new();
        let command = Command::AddTrack {
            role: TrackRole::CoverVocal,
            source: hash(7),
            name: "song".to_string(),
        };
        let new = command.apply_to(&old);
        assert_eq!(new.tracks().len(), 1);
        assert_eq!(new.tracks()[0].id, TrackId(1));
        assert_eq!(new.tracks()[0].role, TrackRole::CoverVocal);
        assert_eq!(new.tracks()[0].source, hash(7));
        assert_eq!(new.tracks()[0].name, "song");
        assert_eq!(new.next_track_id(), TrackId(2));
        assert!(old.tracks().is_empty());
        assert_eq!(old.next_track_id(), TrackId(1));
    }

    #[test]
    fn add_track_twice_appends_in_order() {
        let first = Command::AddTrack {
            role: TrackRole::Karaoke,
            source: hash(1),
            name: "a".to_string(),
        };
        let second = Command::AddTrack {
            role: TrackRole::OriginalMix,
            source: hash(1),
            name: "b".to_string(),
        };
        let doc = second.apply_to(&first.apply_to(&Document::new()));
        let names: Vec<&str> = doc.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(doc.tracks()[1].id, TrackId(2));
    }
}
