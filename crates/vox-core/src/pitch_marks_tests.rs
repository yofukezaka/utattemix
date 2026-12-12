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
