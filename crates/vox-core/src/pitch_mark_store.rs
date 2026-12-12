//! セッションが持つ、ピッチマークの保持の場所。 ソースの登録簿・解析のフレームの値の保持の場所と同じく、
//! ドキュメントの版の外にあり、Undo/Redo で変わらない。

use std::collections::HashMap;
use std::sync::Arc;

use vox_io::{encode_pitch_marks, pitch_marks_hash};
use vox_model::{AnalysisHash, Document, PitchMarks, PitchMarksHash, SourceHash};

/// ピッチマークの保持の場所 ((音源のハッシュ、解析のフレームの値のハッシュ) → `PitchMarks` とそのファイルのハッシュ)。
///
/// 手放すのは、ドキュメントを差し替える `Session::install` が別の保持の場所に入れ替えるときだけ。 版を作る
/// (Undo の先を捨てる) ときには手放さない (`AnalysisStore` と同じ)。
#[derive(Debug, Default, Clone)]
pub(crate) struct PitchMarkStore {
    entries: HashMap<(SourceHash, AnalysisHash), (Arc<PitchMarks>, PitchMarksHash)>,
}

impl PitchMarkStore {
    /// 組の値と、そのファイルのハッシュ。 持っていなければ `None`。
    pub(crate) fn get(
        &self,
        source: &SourceHash,
        analysis: &AnalysisHash,
    ) -> Option<(Arc<PitchMarks>, PitchMarksHash)> {
        self.entries
            .get(&(*source, *analysis))
            .map(|(marks, hash)| (Arc::clone(marks), *hash))
    }

    /// `marks` を加え、ファイルのバイト列の `pitch_marks_hash` を返す。 同じ組があれば加えず、あるもののハッシュを返す。
    pub(crate) fn insert(&mut self, marks: PitchMarks) -> PitchMarksHash {
        let key = (*marks.source(), *marks.analysis());
        if let Some((_, hash)) = self.entries.get(&key) {
            return *hash;
        }
        let hash = pitch_marks_hash(&encode_pitch_marks(&marks));
        self.entries.insert(key, (Arc::new(marks), hash));
        hash
    }

    /// 組を持っているか。
    // 読み込みのジョブが始める前の確かめ (Task 7) が使う。
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) fn contains(&self, source: &SourceHash, analysis: &AnalysisHash) -> bool {
        self.entries.contains_key(&(*source, *analysis))
    }

    /// 開くジョブが読んだ (名前のハッシュを確かめ済みの) 値だけを持つ保持の場所。 同じ組が 2 つ以上あれば列の最初のもの。
    // 開くジョブ (Task 5) が使う。
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) fn from_load(loaded: Vec<(PitchMarks, PitchMarksHash)>) -> PitchMarkStore {
        let mut entries = HashMap::new();
        for (marks, hash) in loaded {
            entries
                .entry((*marks.source(), *marks.analysis()))
                .or_insert_with(|| (Arc::new(marks), hash));
        }
        PitchMarkStore { entries }
    }

    /// `versions` のどれかのトラックが参照する組の値 (`Arc` の複製だけ。 `PitchMarksHash` の昇順)。
    /// 保存と自動保存のワーカーに渡す。 持っていない組は含めない。
    // 保存・自動保存 (Task 4) が使う。
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) fn referenced_by(
        &self,
        versions: &[Arc<Document>],
    ) -> Vec<(Arc<PitchMarks>, PitchMarksHash)> {
        let mut referenced: Vec<(Arc<PitchMarks>, PitchMarksHash)> = Vec::new();
        for version in versions {
            for track in version.tracks() {
                let Some(analysis) = &track.analysis else {
                    continue;
                };
                if let Some((marks, hash)) = self.get(&track.source, &analysis.frames)
                    && !referenced.iter().any(|(_, listed)| *listed == hash)
                {
                    referenced.push((marks, hash));
                }
            }
        }
        referenced.sort_by_key(|(_, hash)| *hash);
        referenced
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_model::{NoteId, SourceFrame, TrackId, TrackRole, VocalAnalysis};

    const SOURCE: SourceHash = SourceHash([1; 32]);
    const ANALYSIS: AnalysisHash = AnalysisHash([2; 32]);
    /// `PitchMarks` (`SOURCE`・`ANALYSIS`、48000 Hz、版 1、`[100, 209, 318]`) のファイルの blake3
    /// (`vox-io` の `pitch_marks_file` のテストと同じ値)。
    const SAMPLE_HASH_HEX: &str =
        "f9ba368b40728549edc6baed634201b1dd2fe936e4f9bb73cd952c48ade9c85f";

    fn marks_of(source: SourceHash, analysis: AnalysisHash, values: &[u64]) -> PitchMarks {
        let marks = PitchMarks::new(
            source,
            analysis,
            48000,
            1,
            values.iter().map(|&value| SourceFrame(value)).collect(),
        );
        assert!(marks.is_some(), "狭義に増える列");
        marks.unwrap()
    }

    fn sample_marks() -> PitchMarks {
        marks_of(SOURCE, ANALYSIS, &[100, 209, 318])
    }

    /// `marks_of(SOURCE, AnalysisHash([3; 32]), &[7, 8])` のファイルの blake3 (外部で求めた literal)。
    const SECOND_HASH_HEX: &str =
        "106d21addd51b9be825a50a91b7c785f99d8bc6399e1c884e1eaacde0be931cb";

    fn hash_from_hex(text: &str) -> PitchMarksHash {
        let hash = PitchMarksHash::from_hex(text);
        assert!(hash.is_some(), "64 桁の小文字");
        hash.unwrap()
    }

    fn sample_hash() -> PitchMarksHash {
        hash_from_hex(SAMPLE_HASH_HEX)
    }

    /// 1 つのトラックが (`source`、`analysis`) を参照するドキュメント。
    fn document_referencing(source: SourceHash, analysis: AnalysisHash) -> Arc<Document> {
        let base = Document::new().with_track_added(TrackRole::CoverVocal, source, "t".to_string());
        let document = base.with_track_analysis(
            TrackId(1),
            Some(VocalAnalysis {
                frames: analysis,
                phrases: Vec::new(),
                next_note_id: NoteId(1),
            }),
        );
        assert!(document.is_some(), "トラックがある");
        Arc::new(document.unwrap())
    }

    /// 解析結果を持たないトラックだけのドキュメント。
    fn document_without_analysis(source: SourceHash) -> Arc<Document> {
        Arc::new(Document::new().with_track_added(TrackRole::CoverVocal, source, "t".to_string()))
    }

    #[test]
    fn insert_returns_the_blake3_hash_of_the_file_bytes() {
        let mut store = PitchMarkStore::default();
        assert_eq!(store.insert(sample_marks()), sample_hash());
    }

    #[test]
    fn get_finds_the_inserted_pair_only() {
        let mut store = PitchMarkStore::default();
        assert!(store.get(&SOURCE, &ANALYSIS).is_none());

        store.insert(sample_marks());

        let found = store.get(&SOURCE, &ANALYSIS);
        assert!(found.is_some());
        let (marks, hash) = found.unwrap();
        assert_eq!(*marks, sample_marks());
        assert_eq!(hash, sample_hash());
        // 組の片方だけが同じものは引けない
        assert!(store.get(&SOURCE, &AnalysisHash([3; 32])).is_none());
        assert!(store.get(&SourceHash([3; 32]), &ANALYSIS).is_none());
    }

    #[test]
    fn contains_is_true_only_for_the_inserted_pair() {
        let mut store = PitchMarkStore::default();
        assert!(!store.contains(&SOURCE, &ANALYSIS));

        store.insert(sample_marks());

        assert!(store.contains(&SOURCE, &ANALYSIS));
        assert!(!store.contains(&SOURCE, &AnalysisHash([3; 32])));
        assert!(!store.contains(&SourceHash([3; 32]), &ANALYSIS));
    }

    #[test]
    fn inserting_the_same_pair_twice_keeps_the_first_and_returns_its_hash() {
        let mut store = PitchMarkStore::default();
        let first = store.insert(sample_marks());
        // 同じ組で中身の違う値 (マークが 1 つ)。 加えずに、最初のもののハッシュを返す
        let second = store.insert(marks_of(SOURCE, ANALYSIS, &[100]));

        assert_eq!(first, sample_hash());
        assert_eq!(second, sample_hash());
        let (marks, hash) = store.get(&SOURCE, &ANALYSIS).unwrap();
        assert_eq!(*marks, sample_marks());
        assert_eq!(hash, sample_hash());
        assert_eq!(
            store
                .referenced_by(&[document_referencing(SOURCE, ANALYSIS)])
                .len(),
            1
        );
    }

    #[test]
    fn from_load_holds_the_given_values_and_keeps_the_first_of_a_pair() {
        let first = sample_marks();
        let first_hash = sample_hash();
        let other_hash = PitchMarksHash([9; 32]);
        let store = PitchMarkStore::from_load(vec![
            (first.clone(), first_hash),
            (marks_of(SOURCE, ANALYSIS, &[100]), other_hash),
            (marks_of(SOURCE, AnalysisHash([3; 32]), &[5]), other_hash),
        ]);

        let (marks, hash) = store.get(&SOURCE, &ANALYSIS).unwrap();
        assert_eq!(*marks, first);
        assert_eq!(hash, first_hash);
        let (second, second_hash) = store.get(&SOURCE, &AnalysisHash([3; 32])).unwrap();
        assert_eq!(second.marks(), &[SourceFrame(5)]);
        assert_eq!(second_hash, other_hash);
        assert!(!store.contains(&SourceHash([3; 32]), &ANALYSIS));
    }

    #[test]
    fn from_load_of_nothing_is_empty() {
        let store = PitchMarkStore::from_load(Vec::new());
        assert!(!store.contains(&SOURCE, &ANALYSIS));
        assert!(
            store
                .referenced_by(&[document_referencing(SOURCE, ANALYSIS)])
                .is_empty()
        );
    }

    #[test]
    fn referenced_by_returns_only_the_pairs_a_version_references() {
        let mut store = PitchMarkStore::default();
        store.insert(sample_marks());
        let other_analysis = AnalysisHash([3; 32]);
        store.insert(marks_of(SOURCE, other_analysis, &[7, 8]));

        // どの版も参照しない
        assert!(store.referenced_by(&[]).is_empty());
        assert!(
            store
                .referenced_by(&[document_without_analysis(SOURCE)])
                .is_empty()
        );
        assert!(
            store
                .referenced_by(&[document_referencing(SourceHash([4; 32]), ANALYSIS)])
                .is_empty()
        );
        assert!(
            store
                .referenced_by(&[document_referencing(SOURCE, AnalysisHash([4; 32]))])
                .is_empty()
        );

        // 1 つの組だけを参照する
        let referenced = store.referenced_by(&[document_referencing(SOURCE, ANALYSIS)]);
        assert_eq!(referenced.len(), 1);
        assert_eq!(*referenced[0].0, sample_marks());
        assert_eq!(referenced[0].1, sample_hash());
    }

    #[test]
    fn referenced_by_skips_a_referenced_pair_the_store_does_not_hold() {
        let mut store = PitchMarkStore::default();
        store.insert(sample_marks());

        let referenced = store.referenced_by(&[
            document_referencing(SOURCE, AnalysisHash([4; 32])),
            document_referencing(SOURCE, ANALYSIS),
        ]);

        assert_eq!(referenced.len(), 1);
        assert_eq!(referenced[0].1, sample_hash());
    }

    #[test]
    fn referenced_by_lists_each_pair_once_in_ascending_hash_order() {
        let mut store = PitchMarkStore::default();
        let other_analysis = AnalysisHash([3; 32]);
        store.insert(sample_marks());
        store.insert(marks_of(SOURCE, other_analysis, &[7, 8]));

        // 古い版から順に参照を並べても (同じ組を 2 回参照しても)、結果は昇順で重複しない
        let versions = [
            document_referencing(SOURCE, ANALYSIS),
            document_referencing(SOURCE, other_analysis),
            document_referencing(SOURCE, ANALYSIS),
        ];
        let reversed = [
            document_referencing(SOURCE, other_analysis),
            document_referencing(SOURCE, ANALYSIS),
        ];

        let hashes: Vec<PitchMarksHash> = store
            .referenced_by(&versions)
            .into_iter()
            .map(|(_, hash)| hash)
            .collect();
        let hashes_reversed: Vec<PitchMarksHash> = store
            .referenced_by(&reversed)
            .into_iter()
            .map(|(_, hash)| hash)
            .collect();

        // 16 進の昇順は 106d… (`[7, 8]` のもの)、f9ba… (`[100, 209, 318]` のもの) の順
        let ascending = vec![
            hash_from_hex(SECOND_HASH_HEX),
            hash_from_hex(SAMPLE_HASH_HEX),
        ];
        assert_eq!(hashes, ascending);
        assert_eq!(hashes_reversed, ascending);
    }
}
