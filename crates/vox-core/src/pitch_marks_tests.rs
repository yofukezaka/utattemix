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
    pub(super) fn pitch_bytes(source: SourceHash, spec: Spec, values: &[u64]) -> Vec<u8> {
        pitch_bytes_with_rate(source, spec, 48000, values)
    }

    /// `pitch_bytes` の、サンプルレートを選べる形。
    pub(super) fn pitch_bytes_with_rate(
        source: SourceHash,
        spec: Spec,
        sample_rate: u32,
        values: &[u64],
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXPMRK1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&source.0);
        bytes.extend_from_slice(&hash_of(spec).0);
        bytes.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    pub(super) fn pitch_hex(source: SourceHash, spec: Spec, values: &[u64]) -> String {
        blake3::hash(&pitch_bytes(source, spec, values))
            .to_hex()
            .to_string()
    }

    pub(super) fn pitch_name(source: SourceHash, spec: Spec, values: &[u64]) -> String {
        format!("{}.bin", pitch_hex(source, spec, values))
    }

    pub(super) fn marks_for(source: SourceHash, spec: Spec, values: &[u64]) -> PitchMarks {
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

    pub(super) const MARKS_F: [u64; 3] = [100, 209, 318];
    pub(super) const MARKS_G: [u64; 2] = [7, 8];
    const MARKS_H: [u64; 1] = [5];

    pub(super) fn source_of(rig: &Rig) -> SourceHash {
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

// ---- 開く (Task 5。 P8 のセッションの段) ----

mod opening {
    use super::saving::{
        MARKS_F, MARKS_G, marks_for, pitch_bytes, pitch_bytes_with_rate, pitch_hex, pitch_name,
        source_of,
    };
    use super::*;
    use crate::SessionEvent;
    use crate::project_tests::f030::{
        F, G, analysis_names, hash_of, name_of, rig_with_f_and_g, sorted,
    };
    use crate::project_tests::f033::{corrupt_last_byte, path_of};
    use crate::project_tests::{
        RigOptions, project_events, read_bytes, read_json, rewrite_json, saved,
    };
    use serde_json::json;
    use std::path::{Path, PathBuf};

    /// F と G のピッチマークを加えて `song.voxproj` に保存した書き手と、保存先と、トラックの音源。
    fn saved_with_marks() -> (Rig, PathBuf, SourceHash) {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        let source = source_of(&rig);
        rig.session
            .insert_pitch_marks(marks_for(source, F, &MARKS_F));
        rig.session
            .insert_pitch_marks(marks_for(source, G, &MARKS_G));
        let dir = rig.dir("song.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        (rig, dir, source)
    }

    /// `dir` を別のセッションで開く。 開く出来事が `opened` だけ (編集履歴なしの出来事も失敗もない) であることを確かめる。
    fn open_cleanly(dir: &Path) -> Rig {
        let mut reader = Rig::new();
        let events = reader.open(dir);
        assert_eq!(project_events(&events), vec![opened(dir)]);
        assert!(!reader.session.opened_without_history());
        reader
    }

    fn assert_found(reader: &Rig, source: SourceHash, spec: crate::project_tests::f030::Spec) {
        let found = reader.session.pitch_marks(&source, &hash_of(spec));
        assert!(found.is_some(), "引ける");
    }

    fn assert_not_found(reader: &Rig, source: SourceHash, spec: crate::project_tests::f030::Spec) {
        assert!(
            reader
                .session
                .pitch_marks(&source, &hash_of(spec))
                .is_none(),
            "引けない"
        );
    }

    /// `project.json` の `pitch_marks` を `hexes` (この順) にする。
    fn set_listed(dir: &Path, hexes: &[String]) {
        rewrite_json(dir, "project.json", |project| {
            project["pitch_marks"] = json!(hexes);
        });
    }

    /// `bytes` を、内容の blake3 の名前で `analysis\` に書き、その名前の 16 進を返す。
    fn put_pitch_file(dir: &Path, bytes: &[u8]) -> String {
        let hex = blake3::hash(bytes).to_hex().to_string();
        std::fs::write(dir.join("analysis").join(format!("{hex}.bin")), bytes).unwrap();
        hex
    }

    /// 開いて、編集履歴が書き手と同じで、Undo でき、未保存の変更がないことを確かめ、開いた治具を返す。
    fn open_and_check_history(dir: &Path, writer: &Rig) -> Rig {
        let reader = open_cleanly(dir);
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(reader.session.can_undo());
        assert!(!reader.session.is_dirty());
        reader
    }

    #[test]
    fn p8_opening_finds_the_marks_of_both_pairs_and_keeps_the_history() {
        let (writer, dir, source) = saved_with_marks();

        let reader = open_and_check_history(&dir, &writer);

        let found_f = reader.session.pitch_marks(&source, &hash_of(F));
        assert!(found_f.is_some());
        let (marks_f, hash_f) = found_f.unwrap();
        assert_eq!(*marks_f, marks_for(source, F, &MARKS_F));
        assert_eq!(
            hash_f.to_string(),
            pitch_hex(source, F, &MARKS_F),
            "ファイルのハッシュ"
        );
        let found_g = reader.session.pitch_marks(&source, &hash_of(G));
        assert!(found_g.is_some());
        assert_eq!(*found_g.unwrap().0, marks_for(source, G, &MARKS_G));
    }

    #[test]
    fn p8_a_missing_file_drops_only_that_pair() {
        let (writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();

        let reader = open_and_check_history(&dir, &writer);

        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    #[test]
    fn p8_a_file_with_one_byte_changed_drops_only_that_pair() {
        let (writer, dir, source) = saved_with_marks();
        let path = dir.join("analysis").join(pitch_name(source, F, &MARKS_F));
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        std::fs::write(&path, bytes).unwrap();

        let reader = open_and_check_history(&dir, &writer);

        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    #[test]
    fn p8_a_pair_that_no_version_references_is_dropped() {
        let (writer, dir, source) = saved_with_marks();
        // 正しい形の H の組のファイルを、名前を blake3 に合わせて `pitch_marks` に並べる。 H はどの版も参照しない
        let hex = put_pitch_file(
            &dir,
            &pitch_bytes(source, crate::project_tests::f030::H, &[5]),
        );
        let mut listed: Vec<String> =
            serde_json::from_value(read_json(&dir, "project.json")["pitch_marks"].clone()).unwrap();
        listed.push(hex);
        set_listed(&dir, &listed);

        let reader = open_and_check_history(&dir, &writer);

        assert_not_found(&reader, source, crate::project_tests::f030::H);
        assert_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    #[test]
    fn p8_a_file_whose_sample_rate_differs_from_the_source_is_dropped() {
        let (writer, dir, source) = saved_with_marks();
        let old = pitch_hex(source, F, &MARKS_F);
        std::fs::remove_file(dir.join("analysis").join(format!("{old}.bin"))).unwrap();
        // トラックの音源は 48000 Hz。 F の組を 44100 Hz のファイルにする
        let new = put_pitch_file(&dir, &pitch_bytes_with_rate(source, F, 44100, &MARKS_F));
        let listed: Vec<String> =
            serde_json::from_value(read_json(&dir, "project.json")["pitch_marks"].clone()).unwrap();
        set_listed(
            &dir,
            &listed
                .into_iter()
                .map(|hex| if hex == old { new.clone() } else { hex })
                .collect::<Vec<_>>(),
        );

        let reader = open_and_check_history(&dir, &writer);

        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    #[test]
    fn p8_the_last_mark_must_be_below_the_source_frame_count() {
        let (writer, dir, source) = saved_with_marks();
        let listed_old: Vec<String> =
            serde_json::from_value(read_json(&dir, "project.json")["pitch_marks"].clone()).unwrap();
        for (spec, values) in [(F, &MARKS_F[..]), (G, &MARKS_G[..])] {
            std::fs::remove_file(
                dir.join("analysis")
                    .join(format!("{}.bin", pitch_hex(source, spec, values))),
            )
            .unwrap();
        }
        // トラックの音源は 48000 フレーム。 F の組は最後のマークが 47999 (使う)、G の組は 48000 (捨てる)
        let kept = put_pitch_file(&dir, &pitch_bytes(source, F, &[100, 47999]));
        let dropped = put_pitch_file(&dir, &pitch_bytes(source, G, &[7, 48000]));
        assert_eq!(listed_old.len(), 2);
        set_listed(&dir, &[kept.clone(), dropped]);

        let reader = open_and_check_history(&dir, &writer);

        let found = reader.session.pitch_marks(&source, &hash_of(F));
        assert!(found.is_some(), "47999 は使う");
        let (marks, hash) = found.unwrap();
        assert_eq!(marks.marks(), &[SourceFrame(100), SourceFrame(47999)]);
        assert_eq!(hash.to_string(), kept);
        assert_not_found(&reader, source, G);
    }

    #[test]
    fn p8_a_valid_file_under_a_name_that_is_not_its_blake3_is_dropped() {
        let (writer, dir, source) = saved_with_marks();
        let old = pitch_hex(source, F, &MARKS_F);
        std::fs::remove_file(dir.join("analysis").join(format!("{old}.bin"))).unwrap();
        // 中身は正しい (デコードできる) F の組のファイルを、blake3 と違う 64 桁の名前で置く
        let wrong = "c".repeat(64);
        assert_ne!(wrong, old);
        std::fs::write(
            dir.join("analysis").join(format!("{wrong}.bin")),
            pitch_bytes(source, F, &MARKS_F),
        )
        .unwrap();
        let listed: Vec<String> =
            serde_json::from_value(read_json(&dir, "project.json")["pitch_marks"].clone()).unwrap();
        set_listed(
            &dir,
            &listed
                .into_iter()
                .map(|hex| if hex == old { wrong.clone() } else { hex })
                .collect::<Vec<_>>(),
        );

        let reader = open_and_check_history(&dir, &writer);

        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    #[test]
    fn p8_a_pair_listed_twice_uses_the_first_file_in_either_order() {
        let (writer, dir, source) = saved_with_marks();
        let long = put_pitch_file(&dir, &pitch_bytes(source, F, &[100, 209, 318]));
        let short = put_pitch_file(&dir, &pitch_bytes(source, F, &[100, 209]));
        assert_ne!(long, short);

        set_listed(&dir, &[long.clone(), short.clone()]);
        let reader = open_and_check_history(&dir, &writer);
        let found = reader.session.pitch_marks(&source, &hash_of(F));
        assert!(found.is_some());
        assert_eq!(found.unwrap().0.marks().len(), 3, "列の最初のもの");

        set_listed(&dir, &[short, long]);
        let reader = open_and_check_history(&dir, &writer);
        let found = reader.session.pitch_marks(&source, &hash_of(F));
        assert!(found.is_some());
        assert_eq!(found.unwrap().0.marks().len(), 2, "列の最初のもの");
    }

    #[test]
    fn p8_opening_and_saving_again_keeps_the_pitch_marks_files_and_lists_them() {
        let (writer, dir, source) = saved_with_marks();
        let mut reader = open_and_check_history(&dir, &writer);
        let (name_f, name_g) = (
            pitch_name(source, F, &MARKS_F),
            pitch_name(source, G, &MARKS_G),
        );
        let mut listed = vec![
            pitch_hex(source, F, &MARKS_F),
            pitch_hex(source, G, &MARKS_G),
        ];
        listed.sort();

        // 開いたフォルダへそのまま保存し直す
        assert_eq!(reader.save(&dir), vec![saved(&dir)]);
        assert_eq!(
            analysis_names(&dir),
            sorted(vec![name_of(F), name_of(G), name_f.clone(), name_g.clone()])
        );
        assert_eq!(
            read_json(&dir, "project.json")["pitch_marks"],
            json!(listed)
        );
        assert_eq!(
            read_bytes(&dir.join("analysis"), &name_f),
            pitch_bytes(source, F, &MARKS_F)
        );

        // 別のフォルダへ保存しても同じ
        let other = reader.dir("copy.voxproj");
        assert_eq!(reader.save(&other), vec![saved(&other)]);
        assert_eq!(
            analysis_names(&other),
            sorted(vec![name_of(F), name_of(G), name_f, name_g])
        );
        assert_eq!(
            read_json(&other, "project.json")["pitch_marks"],
            json!(listed)
        );

        // 保存し直したものを開くと、もう一度引ける
        let again = open_and_check_history(&other, &reader);
        assert_found(&again, source, F);
        assert_found(&again, source, G);
    }

    #[test]
    fn p8_a_broken_analysis_file_of_an_old_version_drops_the_history_and_that_versions_marks() {
        let (writer, dir, source) = saved_with_marks();
        // 古い版 (F) だけが参照する解析結果のファイルを壊す。 解析結果のファイルを捨てて編集履歴を捨てた後の
        // ドキュメント (G だけを参照する) で、ピッチマークの参照を決める
        corrupt_last_byte(&path_of(&dir, F));
        let mut reader = Rig::new();

        let events = reader.open(&dir);

        assert_eq!(
            project_events(&events),
            vec![opened(&dir), SessionEvent::ProjectOpenedWithoutHistory]
        );
        assert!(reader.session.opened_without_history());
        assert!(!reader.session.can_undo());
        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
        // 前提: 書き手は編集履歴を持っている (開いた側が捨てたのは壊れたファイルのため)
        assert!(writer.session.can_undo());
    }

    #[test]
    fn p8_opening_does_not_report_a_dropped_file() {
        let (writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, G, &MARKS_G))).unwrap();
        let mut reader = Rig::new();

        let events = reader.open(&dir);

        assert_eq!(project_events(&events), vec![opened(&dir)]);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, SessionEvent::ProjectOpenedWithoutHistory))
        );
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(
            reader.session.jobs().is_empty(),
            "ステータス表示に何も出ない"
        );
    }
}

// ---- 解析のジョブ (Task 6。 P12) ----

mod analysis_job {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use vox_analysis::{AnalysisProgress, Pyin, analyze_vocal};
    use vox_model::{AnalysisHash, NoteId, SourceFrame, SourceHash, VocalAnalysis};

    use crate::analysis_job_tests::{Fixture, voice_samples};
    use crate::project_tests::f030::{F, frames_of, hash_of};
    use crate::test_support::{WAIT_LIMIT, wait_idle};
    use crate::{JobKind, SessionEvent};

    /// ピッチマークの段の始めで止まる処理。 入ったことを知らせ、`release` されるまで待つ。
    struct StageGate {
        entered: AtomicBool,
        released: Mutex<bool>,
        changed: Condvar,
    }

    impl StageGate {
        fn new() -> Arc<StageGate> {
            Arc::new(StageGate {
                entered: AtomicBool::new(false),
                released: Mutex::new(false),
                changed: Condvar::new(),
            })
        }

        /// ジョブのスレッドで呼ぶ。
        fn enter(&self) {
            self.entered.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + WAIT_LIMIT;
            let mut released = self.released.lock().unwrap_or_else(|e| e.into_inner());
            while !*released {
                assert!(Instant::now() < deadline, "止めた段が解放されない");
                released = self
                    .changed
                    .wait_timeout(released, Duration::from_millis(5))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        }

        fn release(&self) {
            *self.released.lock().unwrap_or_else(|e| e.into_inner()) = true;
            self.changed.notify_all();
        }

        fn wait_entered(&self) {
            let deadline = Instant::now() + WAIT_LIMIT;
            while !self.entered.load(Ordering::SeqCst) {
                assert!(
                    Instant::now() < deadline,
                    "ピッチマークの段に入らない (解析のジョブが段の始めの処理を呼ばない)"
                );
                std::thread::yield_now();
            }
        }
    }

    struct NoProgress;

    impl AnalysisProgress for NoProgress {
        fn report(&self, _fraction: f64) {}

        fn is_cancelled(&self) -> bool {
            false
        }
    }

    /// 解析を放し、ピッチマークの段の始めで止まる状態にしたフィクスチャ。
    fn fixture_stopped_at_the_pitch_mark_stage() -> (Fixture, Arc<StageGate>) {
        let mut fx = Fixture::new();
        let stage = StageGate::new();
        let hook_stage = Arc::clone(&stage);
        fx.session
            .set_pitch_mark_stage_hook_for_test(Some(Arc::new(move || hook_stage.enter())));
        fx.gate.release();
        assert!(fx.session.start_analysis(fx.track).is_some());
        stage.wait_entered();
        (fx, stage)
    }

    /// 最後に commit した版の、トラックの (音源、解析のフレームの値) の組。
    fn pair_of(fx: &Fixture) -> (SourceHash, AnalysisHash) {
        let track = &fx.session.committed_document().tracks()[0];
        let analysis = track.analysis.as_ref();
        assert!(analysis.is_some(), "解析の結果を反映している");
        (track.source, analysis.unwrap().frames)
    }

    #[test]
    fn p12_the_job_applies_after_the_pitch_mark_stage_and_not_before() {
        let (mut fx, stage) = fixture_stopped_at_the_pitch_mark_stage();
        assert_eq!(fx.session.history_len(), 1, "読み込みだけ");
        let jobs = fx.session.jobs();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].kind, JobKind::Analyze);
        assert_eq!(jobs[0].file_name, "vocal");
        assert_eq!(
            jobs[0].percent, 99,
            "音符の段が終わり、ピッチマークの段の始め: {jobs:?}"
        );
        assert!(!fx.track_analysis_is_some(), "poll するまで反映しない");

        stage.release();
        let events = wait_idle(&mut fx.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_eq!(fx.session.history_len(), 2, "解析の 1 版");
        assert!(fx.track_analysis_is_some());
        assert!(fx.session.jobs().is_empty());
    }

    #[test]
    fn p12_completing_the_analysis_stores_the_pitch_marks_of_the_pair_in_one_version() {
        let mut fx = Fixture::new();
        fx.gate.release();
        assert_eq!(fx.session.history_len(), 1, "読み込みだけ");
        assert!(fx.session.start_analysis(fx.track).is_some());

        let events = wait_idle(&mut fx.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_eq!(fx.session.history_len(), 2, "版が 1 つだけ増える");
        let (source, frames) = pair_of(&fx);
        let found = fx.session.pitch_marks(&source, &frames);
        assert!(found.is_some(), "組のピッチマークを引ける");
        let (marks, _) = found.unwrap();
        assert_eq!(*marks.source(), source);
        assert_eq!(*marks.analysis(), frames);
        assert_eq!(marks.sample_rate(), 48000);
        assert_eq!(marks.method_version(), 1);
        // 0.1 秒から 0.9 秒の 2 つの音符 (440 Hz と 494 Hz) の声。 マークは音源の中に狭義に増えて並ぶ
        // (期待値は、この入力で一度求めた値。 アルゴリズムを変えたら見直す)。
        // 末尾の 3 つ [43954, 44026, 44098] は、声の終わり (43200) の後のマーク。 pYIN のフレームは中心窓なので、
        // 声が終わった後のフレーム 180〜183 も Voiced になる。 その区間の波形は 0 で、「同じ値は先頭を採る」ため
        // マークは探索範囲の下端に置かれ、間隔は T の 3/4 (97 − 24 = 73) になる。 不具合ではない
        let values: Vec<u64> = marks.marks().iter().map(|mark| mark.0).collect();
        assert_eq!(values.len(), 384);
        assert_eq!(values[..3], [5133, 5242, 5352]);
        assert_eq!(values[values.len() - 3..], [43954, 44026, 44098]);
        assert!(fx.session.jobs().is_empty());
    }

    #[test]
    fn p12_reanalysis_stores_the_pitch_marks_of_the_new_pair() {
        let mut fx = Fixture::new();
        fx.gate.release();
        // 前提: 別の解析のフレームの値 (F) を持つ版から解析し直す
        let source = fx.session.committed_document().tracks()[0].source;
        let analyzed = (**fx.session.committed_document())
            .clone()
            .with_track_analysis(
                fx.track,
                Some(VocalAnalysis {
                    frames: hash_of(F),
                    phrases: Vec::new(),
                    next_note_id: NoteId(1),
                }),
            )
            .expect("トラックがある");
        fx.session.insert_analysis_frames(frames_of(F));
        fx.session.reset_for_test(analyzed);
        assert!(fx.session.pitch_marks(&source, &hash_of(F)).is_none());

        assert!(fx.session.start_analysis(fx.track).is_some());
        let events = wait_idle(&mut fx.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        let (source, frames) = pair_of(&fx);
        assert_ne!(frames, hash_of(F), "新しい解析のフレームの値");
        assert!(fx.session.pitch_marks(&source, &frames).is_some());
        assert!(
            fx.session.pitch_marks(&source, &hash_of(F)).is_none(),
            "前の組には加わらない"
        );
    }

    #[test]
    fn p12_cancelling_in_the_pitch_mark_stage_leaves_the_document_and_history_unchanged() {
        let (mut fx, stage) = fixture_stopped_at_the_pitch_mark_stage();
        let before = Arc::clone(fx.session.committed_document());
        let history_len = fx.session.history_len();
        let id = fx.session.jobs()[0].id;

        fx.session.cancel_job(id);
        stage.release();
        let events = wait_idle(&mut fx.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_eq!(fx.session.history_len(), history_len);
        assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
        assert!(!fx.track_analysis_is_some());
        assert!(fx.session.jobs().is_empty());
    }

    #[test]
    fn p12_the_note_stage_weighs_99_percent_and_the_pitch_mark_stage_1_percent() {
        let mut fx = Fixture::new();
        // 推定器の推定を終えた後 (F0 の段の終わり。 全体の 0.80) で止める
        fx.gate.set_late(true);
        assert!(fx.session.start_analysis(fx.track).is_some());
        let deadline = Instant::now() + WAIT_LIMIT;
        while !fx.gate.inner_done() {
            assert!(Instant::now() < deadline, "推定器が推定を終えない");
            std::thread::yield_now();
        }

        let jobs = fx.session.jobs();
        assert_eq!(jobs.len(), 1);
        // 0.80 × 0.99 = 0.792 → 79 (音符の段だけの重みなら 80)
        assert_eq!(jobs[0].percent, 79, "{jobs:?}");

        fx.gate.release();
        wait_idle(&mut fx.session);
    }

    #[test]
    fn p12_marks_that_do_not_increase_do_not_stop_the_analysis_from_being_applied() {
        let mut fx = Fixture::new();
        let output = analyze_vocal(&voice_samples(), 48000, &Pyin::new(), &NoProgress)
            .expect("キャンセルしない解析は結果を返す");
        let source = fx.session.committed_document().tracks()[0].source;

        // 狭義に増えない列 (起きないはずの入力)
        fx.session.complete_analysis(
            fx.track,
            source,
            output,
            vec![SourceFrame(10), SourceFrame(10)],
        );

        assert_eq!(fx.session.history_len(), 2, "解析は反映する");
        let (source, frames) = pair_of(&fx);
        assert!(fx.session.pitch_marks(&source, &frames).is_none());
    }
}
