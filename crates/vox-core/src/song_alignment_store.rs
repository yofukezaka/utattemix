//! 曲の位置合わせを試した結果の保持の場所。 ドキュメントの版の外にあり、Undo/Redo で変わらない (ADR 0045 と同じ考え方)。
//! 曲ごとに 1 つ持つ。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vox_model::{Document, SongAlignmentRecord, SourceHash};

use crate::original_group::own_song;
use crate::registry::SourceRegistry;

#[derive(Debug, Default)]
pub(crate) struct SongAlignmentStore {
    entries: BTreeMap<SourceHash, SongAlignmentRecord>,
}

impl SongAlignmentStore {
    /// 読んだプロジェクトの結果から作る。
    pub(crate) fn from_load(results: Vec<SongAlignmentRecord>) -> SongAlignmentStore {
        let mut store = SongAlignmentStore::default();
        for record in results {
            store.set(record);
        }
        store
    }

    /// 結果を持つ。 同じ曲の結果があれば置き換える。
    pub(crate) fn set(&mut self, record: SongAlignmentRecord) {
        self.entries.insert(record.song, record);
    }

    pub(crate) fn get(&self, song: &SourceHash) -> Option<&SongAlignmentRecord> {
        self.entries.get(song)
    }

    pub(crate) fn remove(&mut self, song: &SourceHash) {
        self.entries.remove(song);
    }

    /// `versions` のどれかの版にある曲の結果 (保存するもの)。 曲のハッシュの順。
    pub(crate) fn referenced_by(
        &self,
        versions: &[Arc<Document>],
        registry: &SourceRegistry,
    ) -> Vec<SongAlignmentRecord> {
        // 結果がないときは、版を走査しない
        if self.entries.is_empty() {
            return Vec::new();
        }
        let songs: BTreeSet<SourceHash> = versions
            .iter()
            .flat_map(|version| version.tracks())
            .filter_map(|track| own_song(track, registry))
            .collect();
        self.entries
            .iter()
            .filter(|(song, _)| songs.contains(song))
            .map(|(_, record)| record.clone())
            .collect()
    }
}

#[cfg(test)]
#[path = "song_alignment_store_tests.rs"]
mod tests;
