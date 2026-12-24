//! 歌い出しを試した結果の保持の場所。 ドキュメントの版の外にあり、Undo/Redo で変わらない (ADR 0045)。
//! トラックと音源の組ごとに 1 つ持つ。

use std::collections::BTreeMap;
use std::sync::Arc;

use vox_model::{Document, SourceHash, TrackId, VocalAlignment};

#[derive(Debug, Default)]
pub(crate) struct VocalAlignmentStore {
    entries: BTreeMap<(TrackId, SourceHash), VocalAlignment>,
}

impl VocalAlignmentStore {
    /// 読んだプロジェクトの結果から作る。
    pub(crate) fn from_load(results: Vec<VocalAlignment>) -> VocalAlignmentStore {
        let mut store = VocalAlignmentStore::default();
        for result in results {
            store.set(result);
        }
        store
    }

    /// 結果を持つ。 同じ組の結果があれば置き換える。
    pub(crate) fn set(&mut self, result: VocalAlignment) {
        self.entries.insert((result.track, result.source), result);
    }

    pub(crate) fn get(&self, track: TrackId, source: SourceHash) -> Option<&VocalAlignment> {
        self.entries.get(&(track, source))
    }

    /// 識別子が `track` の結果を、音源によらず消す。
    pub(crate) fn remove_track(&mut self, track: TrackId) {
        self.entries.retain(|(id, _), _| *id != track);
    }

    /// `versions` のどれかの版のトラックにある組の結果 (保存するもの)。 トラックの識別子、音源のハッシュの順。
    pub(crate) fn referenced_by(&self, versions: &[Arc<Document>]) -> Vec<VocalAlignment> {
        self.entries
            .iter()
            .filter(|((id, source), _)| {
                versions.iter().any(|version| {
                    version
                        .tracks()
                        .iter()
                        .any(|track| track.id == *id && track.source == *source)
                })
            })
            .map(|(_, result)| result.clone())
            .collect()
    }
}
