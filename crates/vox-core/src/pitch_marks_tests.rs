//! ピッチマーク (feature doc f046) のセッションのテスト。 保持の場所はドキュメントの版の外にあり、加えても版・
//! Undo・「未保存の変更あり」が変わらない。 期待値は literal。

use std::sync::Arc;

use vox_model::{AnalysisHash, PitchMarks, PitchMarksHash, SourceFrame, SourceHash};

use crate::project_tests::f030::saved_f_and_g;
use crate::project_tests::{Rig, opened};

const SOURCE: SourceHash = SourceHash([1; 32]);
const ANALYSIS: AnalysisHash = AnalysisHash([2; 32]);
/// `sample_marks` のファイルの blake3 (`vox-io` の `pitch_marks_file` のテストと同じ値)。
const SAMPLE_HASH_HEX: &str = "f9ba368b40728549edc6baed634201b1dd2fe936e4f9bb73cd952c48ade9c85f";

fn marks_of(values: &[u64]) -> PitchMarks {
    let marks = PitchMarks::new(
        SOURCE,
        ANALYSIS,
        48000,
        1,
        values.iter().map(|&value| SourceFrame(value)).collect(),
    );
    assert!(marks.is_some(), "狭義に増える列");
    marks.unwrap()
}

/// 音源 `[1; 32]`、解析 `[2; 32]`、48000 Hz、版 1、マーク `[100, 209, 318]`。
fn sample_marks() -> PitchMarks {
    marks_of(&[100, 209, 318])
}

fn sample_hash() -> PitchMarksHash {
    let hash = PitchMarksHash::from_hex(SAMPLE_HASH_HEX);
    assert!(hash.is_some(), "64 桁の小文字");
    hash.unwrap()
}

#[test]
fn insert_pitch_marks_returns_the_file_hash_and_the_pair_can_be_looked_up() {
    let mut rig = Rig::new();
    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_none());

    let hash = rig.session.insert_pitch_marks(sample_marks());

    assert_eq!(hash, sample_hash());
    let found = rig.session.pitch_marks(&SOURCE, &ANALYSIS);
    assert!(found.is_some());
    let (marks, found_hash) = found.unwrap();
    assert_eq!(*marks, sample_marks());
    assert_eq!(found_hash, sample_hash());
    // 組の片方だけが同じものは引けない
    assert!(
        rig.session
            .pitch_marks(&SOURCE, &AnalysisHash([3; 32]))
            .is_none()
    );
    assert!(
        rig.session
            .pitch_marks(&SourceHash([3; 32]), &ANALYSIS)
            .is_none()
    );
}

#[test]
fn inserting_the_same_pair_again_keeps_the_first_marks_and_returns_their_hash() {
    let mut rig = Rig::new();
    let first = rig.session.insert_pitch_marks(sample_marks());
    // 同じ組で中身の違う値
    let second = rig.session.insert_pitch_marks(marks_of(&[100]));

    assert_eq!(first, sample_hash());
    assert_eq!(second, sample_hash());
    let (marks, hash) = rig.session.pitch_marks(&SOURCE, &ANALYSIS).unwrap();
    assert_eq!(*marks, sample_marks());
    assert_eq!(hash, sample_hash());
}

#[test]
fn inserting_pitch_marks_changes_neither_the_versions_nor_undo_nor_the_unsaved_state() {
    // 保存した直後 (未保存の変更なし)。 2 つの版があり、Undo できる
    let (mut rig, _dir) = saved_f_and_g();
    assert!(!rig.session.is_dirty());
    assert!(rig.session.can_undo());
    assert!(!rig.session.can_redo());
    let history_len = rig.session.history_len();
    assert_eq!(history_len, 1);
    let version = Arc::clone(rig.session.committed_document());

    rig.session.insert_pitch_marks(sample_marks());

    assert!(!rig.session.is_dirty());
    assert!(rig.session.can_undo());
    assert!(!rig.session.can_redo());
    assert_eq!(rig.session.history_len(), history_len);
    assert!(Arc::ptr_eq(&version, rig.session.committed_document()));

    // Undo/Redo をしても、保持の場所は変わらない
    assert!(rig.session.undo());
    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_some());
    assert!(rig.session.redo());
    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_some());
}

#[test]
fn a_new_project_empties_the_pitch_mark_store() {
    let mut rig = Rig::new();
    rig.session.insert_pitch_marks(sample_marks());
    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_some());

    assert!(rig.session.new_project());

    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_none());
    // 空になった後でも加えられる
    assert_eq!(
        rig.session.insert_pitch_marks(sample_marks()),
        sample_hash()
    );
    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_some());
}

#[test]
fn opening_a_project_replaces_the_pitch_mark_store() {
    let (mut rig, dir) = saved_f_and_g();
    rig.session.insert_pitch_marks(sample_marks());
    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_some());

    let events = rig.open(&dir);

    assert!(events.contains(&opened(&dir)), "開ける: {events:?}");
    assert!(rig.session.pitch_marks(&SOURCE, &ANALYSIS).is_none());
}

// ---- 保存・自動保存 (Task 4。 P6 のセッションの段、P11 の前半) ----

mod saving {
    use super::*;
    use crate::autosave_tests::{AutosaveRig, ScriptAutosaveFs, entries, s};
    use crate::project_tests::f030::{
        F, G, H, Spec, analysis_names, hash_of, load_f_and_g, name_of, rig_with_f_and_g, sorted,
    };
    use crate::project_tests::{RigOptions, read_bytes, read_json, saved};
    use serde_json::json;

    /// 解析 `spec` の組 (音源は `source`) のピッチマーク (48000 Hz、版 1) のファイルの全バイトを、feature doc の表の順に
    /// literal の値から組み立てる。
    fn pitch_bytes(source: SourceHash, spec: Spec, values: &[u64]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXPMRK1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&48000u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&source.0);
        bytes.extend_from_slice(&hash_of(spec).0);
        bytes.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    fn pitch_hex(source: SourceHash, spec: Spec, values: &[u64]) -> String {
        blake3::hash(&pitch_bytes(source, spec, values))
            .to_hex()
            .to_string()
    }

    fn pitch_name(source: SourceHash, spec: Spec, values: &[u64]) -> String {
        format!("{}.bin", pitch_hex(source, spec, values))
    }

    fn marks_for(source: SourceHash, spec: Spec, values: &[u64]) -> PitchMarks {
        let marks = PitchMarks::new(
            source,
            hash_of(spec),
            48000,
            1,
            values.iter().map(|&value| SourceFrame(value)).collect(),
        );
        assert!(marks.is_some(), "狭義に増える列");
        marks.unwrap()
    }

    const MARKS_F: [u64; 3] = [100, 209, 318];
    const MARKS_G: [u64; 2] = [7, 8];
    const MARKS_H: [u64; 1] = [5];

    fn source_of(rig: &Rig) -> SourceHash {
        rig.session.document().tracks()[0].source
    }

    #[test]
    fn saving_writes_the_pitch_marks_of_the_pairs_the_versions_reference_and_lists_them_ascending()
    {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        let source = source_of(&rig);
        rig.session
            .insert_pitch_marks(marks_for(source, F, &MARKS_F));
        rig.session
            .insert_pitch_marks(marks_for(source, G, &MARKS_G));
        // どの版も参照しない組 (H) のピッチマークは書かない
        rig.session
            .insert_pitch_marks(marks_for(source, H, &MARKS_H));
        let dir = rig.dir("song.voxproj");

        assert_eq!(rig.save(&dir), vec![saved(&dir)]);

        let (name_f, name_g) = (
            pitch_name(source, F, &MARKS_F),
            pitch_name(source, G, &MARKS_G),
        );
        assert_eq!(
            analysis_names(&dir),
            sorted(vec![name_of(F), name_of(G), name_f.clone(), name_g.clone()])
        );
        assert_eq!(
            read_bytes(&dir.join("analysis"), &name_f),
            pitch_bytes(source, F, &MARKS_F)
        );
        assert_eq!(
            read_bytes(&dir.join("analysis"), &name_g),
            pitch_bytes(source, G, &MARKS_G)
        );
        let mut listed = vec![
            pitch_hex(source, F, &MARKS_F),
            pitch_hex(source, G, &MARKS_G),
        ];
        listed.sort();
        assert_eq!(
            read_json(&dir, "project.json")["pitch_marks"],
            json!(listed)
        );
        assert_eq!(rig.session.history_len(), 1);
    }

    #[test]
    fn saving_without_pitch_marks_lists_none_and_writes_none() {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        let dir = rig.dir("song.voxproj");

        assert_eq!(rig.save(&dir), vec![saved(&dir)]);

        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
        assert_eq!(read_json(&dir, "project.json")["pitch_marks"], json!([]));
    }

    #[test]
    fn saving_removes_the_pitch_marks_file_of_a_pair_that_no_version_references_any_more() {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        let source = source_of(&rig);
        rig.session
            .insert_pitch_marks(marks_for(source, F, &MARKS_F));
        rig.session
            .insert_pitch_marks(marks_for(source, G, &MARKS_G));
        let dir = rig.dir("song.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        let (name_f, name_g) = (
            pitch_name(source, F, &MARKS_F),
            pitch_name(source, G, &MARKS_G),
        );
        assert_eq!(
            analysis_names(&dir),
            sorted(vec![name_of(F), name_of(G), name_f.clone(), name_g.clone()]),
            "前提: 4 つのファイルがある"
        );

        // Undo して新しい版を作ると、G を参照する版 (Redo の先) が捨てられる
        assert!(rig.session.undo());
        rig.set_volume(-3.0);
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);

        assert_eq!(
            analysis_names(&dir),
            sorted(vec![name_of(F), name_f.clone()]),
            "G の解析結果と G の組のピッチマークのファイルは消え、F のものは残る"
        );
        assert_eq!(
            read_json(&dir, "project.json")["pitch_marks"],
            json!([pitch_hex(source, F, &MARKS_F)])
        );
    }

    // ---- 自動保存 (P11 の前半) ----

    fn autosaving_f_and_g() -> AutosaveRig {
        let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
        // 自動保存を組み込んだ後に編集履歴を作る (自動保存から見て変更がある)
        load_f_and_g(&mut rig.rig);
        rig
    }

    #[test]
    fn p11_autosave_writes_the_pitch_marks_files_and_lists_them_in_project_json() {
        let mut rig = autosaving_f_and_g();
        let source = source_of(&rig.rig);
        rig.session()
            .insert_pitch_marks(marks_for(source, F, &MARKS_F));
        rig.session()
            .insert_pitch_marks(marks_for(source, G, &MARKS_G));
        rig.session()
            .insert_pitch_marks(marks_for(source, H, &MARKS_H));

        rig.tick_at(s(60));

        assert_eq!(rig.count(), 1);
        let folder = rig.folder();
        let (name_f, name_g) = (
            pitch_name(source, F, &MARKS_F),
            pitch_name(source, G, &MARKS_G),
        );
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G), name_f.clone(), name_g.clone()]),
            "どの版も参照しない H の組は書かない"
        );
        assert_eq!(
            read_bytes(&folder.join("analysis"), &name_f),
            pitch_bytes(source, F, &MARKS_F)
        );
        let mut listed = vec![
            pitch_hex(source, F, &MARKS_F),
            pitch_hex(source, G, &MARKS_G),
        ];
        listed.sort();
        assert_eq!(
            read_json(&folder, "project.json")["pitch_marks"],
            json!(listed)
        );
        assert_eq!(
            entries(&folder),
            vec![
                "analysis",
                "history.bin",
                "project.json",
                "session.json",
                "session.lock"
            ]
        );
    }

    #[test]
    fn inserting_pitch_marks_alone_does_not_start_an_autosave_and_the_next_one_writes_them() {
        let mut rig = autosaving_f_and_g();
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        let folder = rig.folder();
        let source = source_of(&rig.rig);
        assert_eq!(read_json(&folder, "project.json")["pitch_marks"], json!([]));

        // ピッチマークだけを加えても、次の間隔で書き込みは始まらない (変更がない)
        rig.session()
            .insert_pitch_marks(marks_for(source, F, &MARKS_F));
        rig.tick_at(s(120));
        assert_eq!(rig.count(), 1, "自動保存の契機にならない");
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![name_of(F), name_of(G)])
        );
        assert_eq!(read_json(&folder, "project.json")["pitch_marks"], json!([]));

        // 別の変更で次の自動保存が始まると、そこで書く
        rig.set_volume(-3.0);
        rig.tick_at(s(180));
        assert_eq!(rig.count(), 2);
        assert_eq!(
            analysis_names(&folder),
            sorted(vec![
                name_of(F),
                name_of(G),
                pitch_name(source, F, &MARKS_F)
            ])
        );
        assert_eq!(
            read_json(&folder, "project.json")["pitch_marks"],
            json!([pitch_hex(source, F, &MARKS_F)])
        );
    }
}
