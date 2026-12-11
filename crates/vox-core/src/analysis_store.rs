//! セッションが持つ、解析のフレームの値の保持の場所。 ソースの登録簿と同じく、ドキュメントの版の外にあり、
//! Undo/Redo で変わらない。

use std::collections::HashMap;
use std::sync::Arc;

use vox_io::project::AnalysisLoad;
use vox_io::{analysis_hash, encode_analysis_frames};
use vox_model::{AnalysisFrames, AnalysisHash, Document};

/// 解析のフレームの値の保持の場所 (ハッシュ → `AnalysisFrames`)。
///
/// 手放すのは、ドキュメントを差し替える `Session::install` が別の保持の場所に入れ替えるときだけ。 版を作る
/// (Undo の先を捨てる) ときには手放さない。 解析のジョブ (f032) は、値を加えてから、そのハッシュを参照する版を
/// 作るので、版を作るたびに手放すと、加えたばかりでまだ参照されていない値を捨てうるためである。
#[derive(Debug, Default, Clone)]
pub(crate) struct AnalysisStore {
    entries: HashMap<AnalysisHash, Arc<AnalysisFrames>>,
}

impl AnalysisStore {
    /// `hash` の値。 持っていなければ `None`。
    pub(crate) fn get(&self, hash: &AnalysisHash) -> Option<Arc<AnalysisFrames>> {
        self.entries.get(hash).cloned()
    }

    /// `frames` を加え、ファイルのバイト列の `analysis_hash` を返す。 同じハッシュがあれば加えない。
    pub(crate) fn insert(&mut self, frames: AnalysisFrames) -> AnalysisHash {
        let hash = analysis_hash(&encode_analysis_frames(&frames));
        self.entries.entry(hash).or_insert_with(|| Arc::new(frames));
        hash
    }

    /// 開くジョブが読んだ (名前のハッシュを確かめ済みの) 値だけを持つ保持の場所。
    pub(crate) fn from_load(load: AnalysisLoad) -> AnalysisStore {
        AnalysisStore {
            entries: load
                .frames
                .into_iter()
                .map(|(hash, frames)| (hash, Arc::new(frames)))
                .collect(),
        }
    }

    /// `versions` のどれかのトラックが参照する値の複製 (`Arc` の複製だけ。 古い版から順、初めて参照した順)。
    /// 保存と自動保存のワーカーに渡す。 持っていないハッシュは含めない。
    pub(crate) fn referenced_by(&self, versions: &[Arc<Document>]) -> Vec<Arc<AnalysisFrames>> {
        referenced_hashes(versions)
            .iter()
            .filter_map(|hash| self.entries.get(hash).map(Arc::clone))
            .collect()
    }
}

/// `versions` のどれかのトラックが参照する解析結果のハッシュ (重複なし。 古い版から順、初めて参照した順)。
/// 保持の場所が持っているかは問わない。
pub(crate) fn referenced_hashes(versions: &[Arc<Document>]) -> Vec<AnalysisHash> {
    let mut hashes: Vec<AnalysisHash> = Vec::new();
    for version in versions {
        for track in version.tracks() {
            if let Some(analysis) = &track.analysis
                && !hashes.contains(&analysis.frames)
            {
                hashes.push(analysis.frames);
            }
        }
    }
    hashes
}
