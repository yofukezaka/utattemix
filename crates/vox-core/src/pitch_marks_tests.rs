//! ピッチマーク (feature doc f046) のセッションのテスト。 保持の場所はドキュメントの版の外にあり、加えても版・
//! Undo・「未保存の変更あり」が変わらない。 期待値は literal。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use vox_model::{AnalysisHash, PitchMarks, PitchMarksHash, SourceFrame, SourceHash};

use crate::Session;
use crate::pitch_mark_job::PitchMarkJobHook;
use crate::project_tests::f030::saved_f_and_g;
use crate::project_tests::{Rig, opened};
use crate::test_doubles::stop::Gate;
use crate::test_support::WAIT_LIMIT;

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

/// ピッチマークだけを求めるジョブの本体の始めで、最初の `blocked` 個のジョブを止めておく差し込み (テスト用)。
/// 開けるまで止まり、落とすときに開ける (止まったジョブがセッションを落とす邪魔をしない)。
/// 治具 (`Rig`) より後に作ると、先に落ちる。
pub(crate) struct JobHold {
    gate: Arc<Gate>,
    arrived: Arc<AtomicUsize>,
    blocked: usize,
}

impl JobHold {
    pub(crate) fn first(blocked: usize) -> JobHold {
        JobHold {
            gate: Gate::new(),
            arrived: Arc::new(AtomicUsize::new(0)),
            blocked,
        }
    }

    fn hook(&self) -> PitchMarkJobHook {
        let gate = Arc::clone(&self.gate);
        let arrived = Arc::clone(&self.arrived);
        let blocked = self.blocked;
        Arc::new(move || {
            if arrived.fetch_add(1, Ordering::SeqCst) < blocked {
                gate.wait_open();
            }
        })
    }

    /// 次のジョブから、本体の始めで止める。
    pub(crate) fn install(&self, session: &mut Session) {
        session.set_pitch_mark_job_hook_for_test(Some(self.hook()));
    }

    /// 本体の始めに `count` 個のジョブが届くまで待つ。
    pub(crate) fn wait_arrived(&self, count: usize) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.arrived.load(Ordering::SeqCst) < count {
            assert!(
                Instant::now() < deadline,
                "ジョブが本体の始めに届かない: {count}"
            );
            std::thread::yield_now();
        }
    }

    /// 止めていたジョブを進める。
    pub(crate) fn release(&self) {
        self.gate.open();
    }
}

impl Drop for JobHold {
    fn drop(&mut self) {
        self.gate.open();
    }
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
    use crate::autosave_tests::{AutosaveRig, entries, s};
    use crate::project_tests::f030::{
        F, G, H, Spec, analysis_names, hash_of, load_f_and_g, name_of, rig_with_f_and_g, sorted,
    };
    use crate::project_tests::{RigOptions, read_bytes, read_json, saved};
    use crate::test_doubles::autosave_fs::ScriptAutosaveFs;
    use serde_json::json;

    /// 解析 `spec` の組 (音源は `source`) のピッチマーク (48000 Hz、求め方の版 2) のファイルの全バイトを、feature doc の表の順に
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
        pitch_bytes_with_version(source, spec, sample_rate, 2, values)
    }

    /// `pitch_bytes_with_rate` の、求め方の版 (ヘッダーのオフセット 16 の u32) も選べる形。
    pub(super) fn pitch_bytes_with_version(
        source: SourceHash,
        spec: Spec,
        sample_rate: u32,
        method_version: u32,
        values: &[u64],
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXPMRK1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&method_version.to_le_bytes());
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
            2,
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
    pub(super) fn saved_with_marks() -> (Rig, PathBuf, SourceHash) {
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
    pub(super) fn open_cleanly(dir: &Path) -> Rig {
        let mut reader = Rig::new();
        let events = reader.open(dir);
        assert_eq!(project_events(&events), vec![opened(dir)]);
        assert!(!reader.session.opened_without_history());
        reader
    }

    pub(super) fn assert_found(
        reader: &Rig,
        source: SourceHash,
        spec: crate::project_tests::f030::Spec,
    ) {
        let found = reader.session.pitch_marks(&source, &hash_of(spec));
        assert!(found.is_some(), "引ける");
    }

    pub(super) fn assert_not_found(
        reader: &Rig,
        source: SourceHash,
        spec: crate::project_tests::f030::Spec,
    ) {
        assert!(
            reader
                .session
                .pitch_marks(&source, &hash_of(spec))
                .is_none(),
            "引けない"
        );
    }

    /// `project.json` の `pitch_marks` を `hexes` (この順) にする。
    pub(super) fn set_listed(dir: &Path, hexes: &[String]) {
        rewrite_json(dir, "project.json", |project| {
            project["pitch_marks"] = json!(hexes);
        });
    }

    /// `bytes` を、内容の blake3 の名前で `analysis\` に書き、その名前の 16 進を返す。
    pub(super) fn put_pitch_file(dir: &Path, bytes: &[u8]) -> String {
        let hex = blake3::hash(bytes).to_hex().to_string();
        std::fs::write(dir.join("analysis").join(format!("{hex}.bin")), bytes).unwrap();
        hex
    }

    /// 開いて、編集履歴が書き手と同じで、Undo でき、未保存の変更がないことを確かめ、開いた治具を返す。
    pub(super) fn open_and_check_history(dir: &Path, writer: &Rig) -> Rig {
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
        // ピッチマークだけを求めるジョブを自動で始める設定で、始まったジョブを止めておく (動いている間を確かめる)
        let mut reader = Rig::with(RigOptions {
            auto_analyze: true,
            ..RigOptions::default()
        });
        let hold = super::JobHold::first(2);
        hold.install(&mut reader.session);

        let events = reader.open(&dir);
        hold.wait_arrived(2);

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
        // 組ごとにジョブが動いているが、ステータス表示に何も出ない
        assert_eq!(
            reader.session.running_job_kinds_for_test(),
            vec![crate::JobKind::PitchMarks, crate::JobKind::PitchMarks]
        );
        assert!(
            reader.session.jobs().is_empty(),
            "ステータス表示に何も出ない"
        );
        hold.release();
        assert_eq!(
            crate::test_support::wait_idle(&mut reader.session),
            Vec::<SessionEvent>::new()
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
        assert_eq!(marks.method_version(), 2);
        // 0.1 秒から 0.9 秒の 2 つの音符 (440 Hz と 494 Hz) の声。 マークは音源の中に狭義に増えて並ぶ。
        // 期待値は、この入力 (PCM と、pYIN が有声とした区間 4560 以上 43680 未満、フレームごとの F0 の周期 109 → 107 → 98 → 97) から、
        // 求め方 (版 2: 最初は区間の始まりから 1 周期の最大値、以後は直前の 1 周期との正規化相関が最大の候補。 最大が 0 以下なら
        // 予測) を別に書いた計算 (Python。 本番のコードは使わない) で求めた値で、本番のコードの結果と一致することを確かめた。
        // 先頭の 3 つ [4560, 4669, 4778]: 区間の始まり 4560 は声の始まり (4800) より前で、最初の 109 サンプルは 0 なので、
        // 最大値は先頭の 4560。 次の 2 つは、直前の 1 周期の窓が 0 で相関がすべて 0 になるため、109 おきの予測に置く。
        // 末尾の 3 つ [43477, 43574, 43671]: 声の終わり (43200) の後のマーク。 pYIN のフレームが切り出す区間は、
        // フレームの時刻より前から始まるので、声が終わった後のフレーム 180・181 も Voiced になる。
        // その区間の波形は 0 で、候補の窓の相関がすべて 0 になるため、マークは予測に置かれ、間隔は先のマークの周期
        // T = 97 になる。 最後のマーク 43671 の次の予測 43768 は区間の終わり 43680 以降なので終わる。
        let values: Vec<u64> = marks.marks().iter().map(|mark| mark.0).collect();
        assert_eq!(values.len(), 382);
        assert_eq!(values[..3], [4560, 4669, 4778]);
        assert_eq!(values[values.len() - 3..], [43477, 43574, 43671]);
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
            crate::analyze_job::AnalysisSubject {
                track: fx.track,
                source,
                role: crate::TrackRole::CoverVocal,
            },
            output,
            Some(vec![SourceFrame(10), SourceFrame(10)]),
        );

        assert_eq!(fx.session.history_len(), 2, "解析は反映する");
        let (source, frames) = pair_of(&fx);
        assert!(fx.session.pitch_marks(&source, &frames).is_none());
    }
}

// ---- ピッチマークだけを求めるジョブ (Task 7。 P8 のジョブの段、P9、P11 の後半、P13) ----

mod pitch_mark_job {
    use std::path::{Path, PathBuf};

    use super::opening::{
        assert_found, assert_not_found, put_pitch_file, saved_with_marks, set_listed,
    };
    use super::saving::{
        MARKS_F, MARKS_G, pitch_bytes, pitch_bytes_with_rate, pitch_bytes_with_version, pitch_hex,
        pitch_name, source_of,
    };
    use super::*;
    use crate::project_tests::f030::{
        F, G, H, Spec, analysis_names, document_with, frames_of, hash_of, name_of,
        rig_with_f_and_g, saved_f_and_g, sorted,
    };
    use crate::project_tests::{
        RigOptions, history_header, project_events, read_json, rewrite_json, saved,
    };
    use crate::recovery_tests::{downgrade_to_v1, downgrade_to_v2};
    use crate::test_support::{Capture, l1_wav, load_and_wait, wait_idle};
    use crate::{JobKind, SessionEvent, TrackRole};
    use vox_testkit::wav_f32;

    /// 解析のフレームの値 F・G・H の組のピッチマークを、48000 フレームの一定の音 (0.25) から求めた値。
    /// フレーム 0 だけが有声 (ホップ 480)。 F は 440 Hz (周期 109、探索幅 ±27) で、一定の音はどの候補の窓も同じ
    /// 形で相関がすべて 1.0 (0.25 の和は f64 で正確) になり、同じ値は先頭 (範囲の下端) を採るため、間隔は 109 − 27 = 82。
    /// G は 466.16 Hz (周期 103、±25) で間隔 78。 H は 493.88 Hz (周期 97、±24) で間隔 73。
    /// (期待値は、この入力で求めたものを手で検算した値。 アルゴリズムを変えたら見直す)
    const JOB_MARKS_F: [u64; 6] = [0, 82, 164, 246, 328, 410];
    const JOB_MARKS_G: [u64; 6] = [0, 78, 156, 234, 312, 390];
    const JOB_MARKS_H: [u64; 7] = [0, 73, 146, 219, 292, 365, 438];

    /// ピッチマークを自動で求める設定のセッション。
    fn auto_rig() -> Rig {
        Rig::with(RigOptions {
            auto_analyze: true,
            ..RigOptions::default()
        })
    }

    fn pitch_job_count(rig: &Rig) -> usize {
        rig.session.started_job_count_for_test(JobKind::PitchMarks)
    }

    /// 組 (`source`、`spec`) のピッチマークがあり、列が `expected`、ファイルのハッシュが、その列を feature doc の表の順に
    /// 並べたファイルの blake3 であることを確かめる。
    fn assert_marks(rig: &Rig, source: SourceHash, spec: Spec, expected: &[u64]) {
        let found = rig.session.pitch_marks(&source, &hash_of(spec));
        assert!(found.is_some(), "{spec:?} の組を引ける");
        let (marks, hash) = found.unwrap();
        let values: Vec<u64> = marks.marks().iter().map(|mark| mark.0).collect();
        assert_eq!(values, expected);
        assert_eq!(marks.sample_rate(), 48000);
        assert_eq!(marks.method_version(), 2);
        assert_eq!(*marks.source(), source);
        assert_eq!(*marks.analysis(), hash_of(spec));
        assert_eq!(hash.to_string(), pitch_hex(source, spec, expected));
    }

    /// F の組のピッチマークのファイルを使えなくする原因 (P8 の (a)〜(e))。
    #[derive(Debug, Clone, Copy)]
    enum Cause {
        /// (a) ファイルを消す。
        Deleted,
        /// (b) 1 バイト書き換える。
        OneByteChanged,
        /// (c) ヘッダーの組をどの版も参照しないもの (H) にする。
        UnreferencedPair,
        /// (d) サンプルレートを音源と違える。
        WrongSampleRate,
        /// (e) 最後のマークを音源のフレーム数と等しくする。
        LastMarkAtFrameCount,
    }

    fn break_f_file(dir: &Path, source: SourceHash, cause: Cause) {
        let old = pitch_hex(source, F, &MARKS_F);
        let old_path = dir.join("analysis").join(format!("{old}.bin"));
        let bytes = match cause {
            Cause::Deleted => {
                std::fs::remove_file(&old_path).unwrap();
                return;
            }
            Cause::OneByteChanged => {
                let mut bytes = std::fs::read(&old_path).unwrap();
                let last = bytes.len() - 1;
                bytes[last] ^= 0x01;
                std::fs::write(&old_path, bytes).unwrap();
                return;
            }
            Cause::UnreferencedPair => pitch_bytes(source, H, &[5]),
            Cause::WrongSampleRate => pitch_bytes_with_rate(source, F, 44100, &MARKS_F),
            Cause::LastMarkAtFrameCount => pitch_bytes(source, F, &[100, 48000]),
        };
        std::fs::remove_file(&old_path).unwrap();
        let new = put_pitch_file(dir, &bytes);
        let listed: Vec<String> =
            serde_json::from_value(read_json(dir, "project.json")["pitch_marks"].clone()).unwrap();
        set_listed(
            dir,
            &listed
                .into_iter()
                .map(|hex| if hex == old { new.clone() } else { hex })
                .collect::<Vec<_>>(),
        );
    }

    /// F の組のファイルを `cause` で使えなくしたプロジェクトを、ピッチマークを自動で求める設定で開き、F の組だけにジョブが
    /// 始まり、完了すると F の組が (求めた値で) 引け、G の組はファイルの値のままで、編集履歴・Undo の段・「未保存の
    /// 変更あり」が変わらないことを確かめる。
    fn assert_the_job_fills_the_pair_of_a_broken_file(cause: Cause) {
        let (writer, dir, source) = saved_with_marks();
        break_f_file(&dir, source, cause);
        let mut reader = auto_rig();

        let events = reader.open(&dir);

        assert_eq!(project_events(&events), vec![opened(&dir)], "{cause:?}");
        assert!(!reader.session.opened_without_history());
        assert_eq!(pitch_job_count(&reader), 1, "{cause:?}: F の組の 1 つだけ");
        let history_len = reader.session.history_len();
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );

        let events = wait_idle(&mut reader.session);

        assert_eq!(events, Vec::<SessionEvent>::new(), "{cause:?}");
        assert_marks(&reader, source, F, &JOB_MARKS_F);
        assert_marks(&reader, source, G, &MARKS_G);
        assert_eq!(pitch_job_count(&reader), 1, "{cause:?}: 求め直さない");
        assert_eq!(reader.session.history_len(), history_len, "{cause:?}");
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(reader.session.can_undo(), "{cause:?}");
        assert!(!reader.session.is_dirty(), "{cause:?}");
        assert!(reader.session.jobs().is_empty());
    }

    #[test]
    fn p8_a_deleted_file_starts_a_job_for_that_pair_only() {
        assert_the_job_fills_the_pair_of_a_broken_file(Cause::Deleted);
    }

    #[test]
    fn p8_a_changed_file_starts_a_job_for_that_pair_only() {
        assert_the_job_fills_the_pair_of_a_broken_file(Cause::OneByteChanged);
    }

    #[test]
    fn p8_a_file_of_an_unreferenced_pair_starts_a_job_for_the_pair_it_replaced_only() {
        assert_the_job_fills_the_pair_of_a_broken_file(Cause::UnreferencedPair);
        // H はどの版も参照しないので、ジョブの対象にならない
        let (_writer, dir, source) = saved_with_marks();
        break_f_file(&dir, source, Cause::UnreferencedPair);
        let mut reader = auto_rig();
        reader.open(&dir);
        wait_idle(&mut reader.session);
        assert_not_found(&reader, source, H);
    }

    #[test]
    fn p8_a_file_of_another_sample_rate_starts_a_job_for_that_pair() {
        assert_the_job_fills_the_pair_of_a_broken_file(Cause::WrongSampleRate);
    }

    #[test]
    fn p8_a_file_whose_last_mark_is_at_the_frame_count_starts_a_job_for_that_pair() {
        assert_the_job_fills_the_pair_of_a_broken_file(Cause::LastMarkAtFrameCount);
    }

    #[test]
    fn p8_a_file_whose_last_mark_is_below_the_frame_count_is_used_and_starts_no_job() {
        let (writer, dir, source) = saved_with_marks();
        // F の組のファイルを、最後のマークがフレーム数 − 1 のものにする (捨てない)
        let old = pitch_hex(source, F, &MARKS_F);
        std::fs::remove_file(dir.join("analysis").join(format!("{old}.bin"))).unwrap();
        let new = put_pitch_file(&dir, &pitch_bytes(source, F, &[100, 47999]));
        let listed: Vec<String> =
            serde_json::from_value(read_json(&dir, "project.json")["pitch_marks"].clone()).unwrap();
        set_listed(
            &dir,
            &listed
                .into_iter()
                .map(|hex| if hex == old { new.clone() } else { hex })
                .collect::<Vec<_>>(),
        );
        let mut reader = auto_rig();

        reader.open(&dir);
        wait_idle(&mut reader.session);

        assert_eq!(pitch_job_count(&reader), 0);
        assert_marks(&reader, source, F, &[100, 47999]);
        assert_marks(&reader, source, G, &MARKS_G);
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
    }

    #[test]
    fn p8_both_files_deleted_starts_one_job_per_pair_and_none_when_both_are_kept() {
        let (_writer, dir, source) = saved_with_marks();
        // 2 つとも使える: ジョブは始まらない
        let mut kept = auto_rig();
        kept.open(&dir);
        wait_idle(&mut kept.session);
        assert_eq!(pitch_job_count(&kept), 0);
        assert_marks(&kept, source, F, &MARKS_F);
        assert_marks(&kept, source, G, &MARKS_G);

        // 2 つとも消す: 組ごとに 1 つ
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, G, &MARKS_G))).unwrap();
        let mut reader = auto_rig();
        reader.open(&dir);
        assert_eq!(pitch_job_count(&reader), 2);
        wait_idle(&mut reader.session);
        assert_marks(&reader, source, F, &JOB_MARKS_F);
        assert_marks(&reader, source, G, &JOB_MARKS_G);
        assert_eq!(pitch_job_count(&reader), 2);
    }

    #[test]
    fn p8_no_job_starts_when_the_automatic_start_is_disabled() {
        let (_writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let mut reader = Rig::new();

        reader.open(&dir);
        wait_idle(&mut reader.session);

        assert_eq!(pitch_job_count(&reader), 0);
        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    // ---- f066: 求め方の版 (M6、M7、M8) ----

    /// F の組のファイル (版 2、`MARKS_F`) を消し、`bytes` を内容の blake3 の名前で書いて `pitch_marks` の同じ位置に
    /// 並べ替え、その名前の 16 進を返す。
    fn replace_f_file(dir: &Path, source: SourceHash, bytes: &[u8]) -> String {
        replace_file(dir, &pitch_hex(source, F, &MARKS_F), bytes)
    }

    /// G の組のファイル (版 2、`MARKS_G`) を消し、`bytes` を内容の blake3 の名前で書いて `pitch_marks` の同じ位置に
    /// 並べ替え、その名前の 16 進を返す。
    fn replace_g_file(dir: &Path, source: SourceHash, bytes: &[u8]) -> String {
        replace_file(dir, &pitch_hex(source, G, &MARKS_G), bytes)
    }

    fn replace_file(dir: &Path, old: &str, bytes: &[u8]) -> String {
        std::fs::remove_file(dir.join("analysis").join(format!("{old}.bin"))).unwrap();
        let new = put_pitch_file(dir, bytes);
        let listed: Vec<String> =
            serde_json::from_value(read_json(dir, "project.json")["pitch_marks"].clone()).unwrap();
        assert!(listed.iter().any(|hex| hex == old), "前提: 並んでいた");
        set_listed(
            dir,
            &listed
                .into_iter()
                .map(|hex| if hex == old { new.clone() } else { hex })
                .collect::<Vec<_>>(),
        );
        new
    }

    #[test]
    fn m6_the_job_and_the_saved_file_record_method_version_2() {
        let (_writer, dir, source) = saved_with_marks();
        break_f_file(&dir, source, Cause::Deleted);
        let mut reader = auto_rig();
        reader.open(&dir);
        assert_eq!(pitch_job_count(&reader), 1);
        wait_idle(&mut reader.session);
        let found = reader.session.pitch_marks(&source, &hash_of(F));
        assert!(found.is_some(), "ジョブが F の組を求めた");
        assert_eq!(found.unwrap().0.method_version(), 2);

        // 保存したファイルのヘッダーの求め方の版 (オフセット 16 の u32)
        assert_eq!(reader.save(&dir), vec![saved(&dir)]);

        let file = std::fs::read(
            dir.join("analysis")
                .join(pitch_name(source, F, &JOB_MARKS_F)),
        )
        .unwrap();
        assert_eq!(&file[..8], b"VOXPMRK1");
        assert_eq!(file[16..20], 2u32.to_le_bytes());
    }

    #[test]
    fn m7_a_method_version_1_file_is_recomputed_on_open_and_replaced_on_save() {
        let (writer, dir, source) = saved_with_marks();
        let version_1 = pitch_bytes_with_version(source, F, 48000, 1, &MARKS_F);
        let version_1_hex = replace_f_file(&dir, source, &version_1);
        assert_ne!(
            version_1_hex,
            pitch_hex(source, F, &MARKS_F),
            "前提: 版 2 と別のファイル"
        );
        let version_1_path = dir.join("analysis").join(format!("{version_1_hex}.bin"));
        let version_1_before = std::fs::read(&version_1_path).unwrap();
        let project_json = dir.join("project.json");
        let project_before = std::fs::read(&project_json).unwrap();
        assert_eq!(version_1_before[16..20], 1u32.to_le_bytes());
        let mut reader = auto_rig();
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);

        let events = reader.open(&dir);

        // 開いた直後 (ジョブの完了の前): F は引けず、F の組のジョブが 1 つ始まっている。 G は版 2 のまま引ける
        assert_eq!(project_events(&events), vec![opened(&dir)]);
        assert!(!reader.session.opened_without_history());
        assert_eq!(pitch_job_count(&reader), 1);
        hold.wait_arrived(1);
        // 求め直しの最中も、ステータス表示に行は出ず、動いているジョブとして数えられる
        assert_eq!(reader.session.jobs(), Vec::new());
        assert!(reader.session.has_running_jobs());
        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
        let history_len = reader.session.history_len();
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(reader.session.can_undo());
        assert!(!reader.session.is_dirty());

        hold.release();
        let events = wait_idle(&mut reader.session);

        // 完了の後: F を版 2 で引ける。 版・Undo・未保存の変更あり は変わらず、ステータスの行もない
        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_marks(&reader, source, F, &JOB_MARKS_F);
        assert_marks(&reader, source, G, &MARKS_G);
        assert_eq!(pitch_job_count(&reader), 1, "G の組は求め直さない");
        assert_eq!(reader.session.history_len(), history_len);
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(reader.session.can_undo());
        assert!(!reader.session.is_dirty());
        assert!(reader.session.jobs().is_empty());
        // 開いてジョブが終わっただけでは、版 1 のファイルも `project.json` も変わらない
        assert_eq!(std::fs::read(&version_1_path).unwrap(), version_1_before);
        assert_eq!(std::fs::read(&project_json).unwrap(), project_before);

        // 保存すると、版 2 のファイルが `analysis\` にあって `pitch_marks` に並び、版 1 のファイルはない
        assert_eq!(reader.save(&dir), vec![saved(&dir)]);
        let mut listed = vec![
            pitch_hex(source, F, &JOB_MARKS_F),
            pitch_hex(source, G, &MARKS_G),
        ];
        listed.sort();
        assert_eq!(
            read_json(&dir, "project.json")["pitch_marks"],
            serde_json::json!(listed)
        );
        assert_eq!(
            analysis_names(&dir),
            sorted(vec![
                name_of(F),
                name_of(G),
                pitch_name(source, F, &JOB_MARKS_F),
                pitch_name(source, G, &MARKS_G),
            ])
        );
        assert!(!version_1_path.exists(), "版 1 のファイルは掃除で消える");
        let saved_file = std::fs::read(dir.join("analysis").join(pitch_name(
            source,
            F,
            &JOB_MARKS_F,
        )))
        .unwrap();
        assert_eq!(saved_file, pitch_bytes(source, F, &JOB_MARKS_F));
        assert_eq!(saved_file[16..20], 2u32.to_le_bytes());
    }

    #[test]
    fn m8_method_version_2_and_3_files_are_used_without_a_job() {
        let (writer, dir, source) = saved_with_marks();
        // F は版 2 (保存したまま)。 G は今より新しい版 3 のファイルにする
        let version_3 = pitch_bytes_with_version(source, G, 48000, 3, &MARKS_G);
        let version_3_hex = replace_g_file(&dir, source, &version_3);
        let mut reader = auto_rig();

        reader.open(&dir);
        wait_idle(&mut reader.session);

        assert_eq!(pitch_job_count(&reader), 0);
        assert_marks(&reader, source, F, &MARKS_F);
        let found_g = reader.session.pitch_marks(&source, &hash_of(G));
        assert!(found_g.is_some(), "版 3 のファイルも引ける");
        let (marks_g, hash_g) = found_g.unwrap();
        assert_eq!(marks_g.method_version(), 3);
        let values: Vec<u64> = marks_g.marks().iter().map(|mark| mark.0).collect();
        assert_eq!(values, MARKS_G);
        assert_eq!(hash_g.to_string(), version_3_hex);
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(!reader.session.is_dirty());
    }

    // ---- P9: 版 1・版 2 のプロジェクトと自動保存 ----

    /// 版 2 のプロジェクト (編集履歴の 2 つの版が別の解析のフレームの値を参照し、ピッチマークのファイルを持たない)。
    fn v2_project() -> (Rig, PathBuf, SourceHash) {
        let (writer, dir) = saved_f_and_g();
        let source = source_of(&writer);
        downgrade_to_v2(&dir);
        // 前提: 版 2 の形で、ピッチマークのファイルも並びもない
        let project = read_json(&dir, "project.json");
        assert_eq!(project["schema_version"], serde_json::json!(2));
        assert!(project.get("pitch_marks").is_none());
        assert_eq!(&history_header(&dir)[8..], &[2, 0, 0, 0]);
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
        (writer, dir, source)
    }

    #[test]
    fn p9_a_v2_project_opens_as_v3_starts_a_job_per_pair_and_keeps_the_document_and_history() {
        let (writer, dir, source) = v2_project();
        let mut reader = auto_rig();

        let events = reader.open(&dir);

        assert_eq!(project_events(&events), vec![opened(&dir)]);
        assert!(!reader.session.opened_without_history());
        assert_eq!(pitch_job_count(&reader), 2, "F と G の組ごとに 1 つ");
        let document = Arc::clone(reader.session.document());
        let history_len = reader.session.history_len();
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(!reader.session.is_dirty());

        let events = wait_idle(&mut reader.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_marks(&reader, source, F, &JOB_MARKS_F);
        assert_marks(&reader, source, G, &JOB_MARKS_G);
        // ドキュメントの版・音符 (版の中身)・Undo の段・「未保存の変更あり」は、前後で変わらない
        assert!(Arc::ptr_eq(&document, reader.session.document()));
        assert_eq!(reader.session.history_len(), history_len);
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(reader.session.can_undo());
        assert!(!reader.session.is_dirty());

        // 保存すると版 12 で書かれ、ピッチマークのファイルができる
        let saved_dir = reader.dir("v3.voxproj");
        assert_eq!(reader.save(&saved_dir), vec![saved(&saved_dir)]);
        let project = read_json(&saved_dir, "project.json");
        assert_eq!(project["schema_version"], serde_json::json!(12));
        let mut listed = vec![
            pitch_hex(source, F, &JOB_MARKS_F),
            pitch_hex(source, G, &JOB_MARKS_G),
        ];
        listed.sort();
        assert_eq!(project["pitch_marks"], serde_json::json!(listed));
        assert_eq!(&history_header(&saved_dir)[8..], &[12, 0, 0, 0]);
        assert_eq!(
            analysis_names(&saved_dir),
            sorted(vec![
                name_of(F),
                name_of(G),
                pitch_name(source, F, &JOB_MARKS_F),
                pitch_name(source, G, &JOB_MARKS_G),
            ])
        );
        assert_eq!(
            std::fs::read(
                saved_dir
                    .join("analysis")
                    .join(pitch_name(source, F, &JOB_MARKS_F))
            )
            .unwrap(),
            pitch_bytes(source, F, &JOB_MARKS_F)
        );

        // 保存したものを開くと、ジョブなしで両方を引ける
        let mut again = auto_rig();
        again.open(&saved_dir);
        assert_eq!(pitch_job_count(&again), 0);
        assert_marks(&again, source, F, &JOB_MARKS_F);
        assert_marks(&again, source, G, &JOB_MARKS_G);
    }

    #[test]
    fn p9_a_v1_project_opens_as_v3_and_starts_no_job_because_it_has_no_analysis() {
        // カラオケのトラックだけ (解析結果を持たず、自動の解析も始まらない)
        let mut writer = Rig::new();
        let path = writer.tmp.write("karaoke.wav", &l1_wav());
        load_and_wait(&mut writer.session, TrackRole::Karaoke, &path);
        let document = (**writer.session.document()).clone();
        writer.session.reset_for_test(document);
        let dir = writer.dir("v1.voxproj");
        assert_eq!(writer.save(&dir), vec![saved(&dir)]);
        downgrade_to_v1(&dir);
        assert_eq!(read_json(&dir, "project.json")["schema_version"], 1);
        let mut reader = auto_rig();

        let events = reader.open(&dir);
        wait_idle(&mut reader.session);

        assert_eq!(project_events(&events), vec![opened(&dir)]);
        assert!(!reader.session.opened_without_history());
        assert_eq!(pitch_job_count(&reader), 0);
        assert!(!reader.session.is_dirty());
        // 保存すると版 12 になる
        let saved_dir = reader.dir("v3.voxproj");
        assert_eq!(reader.save(&saved_dir), vec![saved(&saved_dir)]);
        assert_eq!(
            read_json(&saved_dir, "project.json")["schema_version"],
            serde_json::json!(12)
        );
        assert_eq!(
            read_json(&saved_dir, "project.json")["pitch_marks"],
            serde_json::json!([])
        );
    }

    // ---- P13: 見えないジョブ、失敗、差し替え、参照切れ ----

    #[test]
    fn p13_a_running_pitch_mark_job_shows_no_row_but_counts_as_running() {
        let (_writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let mut reader = auto_rig();
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);

        reader.open(&dir);
        hold.wait_arrived(1);

        // 動いているのは、ピッチマークだけを求めるジョブ 1 つ
        assert_eq!(
            reader.session.running_job_kinds_for_test(),
            vec![JobKind::PitchMarks]
        );
        assert!(reader.session.has_running_jobs());
        assert_eq!(reader.session.jobs(), Vec::new());
        assert_not_found(&reader, source, F);

        hold.release();
        let events = wait_idle(&mut reader.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_marks(&reader, source, F, &JOB_MARKS_F);
        assert_eq!(reader.session.jobs(), Vec::new());
    }

    /// F の組だけにジョブが始まる、F のファイルを消したプロジェクトを、`fault` を差し込んだセッションで開き、失敗を
    /// ログに 1 行だけ残して、出来事・ドキュメント・編集履歴を変えず、F の組を引けないままにすることを確かめる。 その後に
    /// 同じプロジェクトを開き直すと、もう一度始まって引ける。
    fn assert_a_failed_job_is_silent_and_retried_only_after_reopening(
        fault: impl FnOnce(&mut Session),
        expect_panic_line: bool,
    ) {
        let capture = Capture::start();
        let (writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let mut reader = auto_rig();
        fault(&mut reader.session);

        let events = reader.open(&dir);
        let after_open = events;
        let events = wait_idle(&mut reader.session);

        assert_eq!(project_events(&after_open), vec![opened(&dir)]);
        assert!(
            !after_open
                .iter()
                .chain(&events)
                .any(|event| matches!(event, SessionEvent::AnalysisFailed { .. })),
            "失敗を画面に出さない"
        );
        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_eq!(pitch_job_count(&reader), 1);
        assert_not_found(&reader, source, F);
        assert_marks(&reader, source, G, &MARKS_G);
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert!(!reader.session.is_dirty());
        assert!(reader.session.jobs().is_empty());
        // ログに warn が 1 行
        let failed = capture.lines("job failed");
        assert_eq!(failed.len(), 1, "{failed:?}");
        for needle in [" WARN ", "kind=pitch_marks", "error=PitchMarksFailed"] {
            assert!(
                failed[0].contains(needle),
                "{needle:?} がない: {}",
                failed[0]
            );
        }
        assert_eq!(
            capture.lines("panic caught").len(),
            usize::from(expect_panic_line)
        );
        assert!(
            capture
                .lines("job completed")
                .iter()
                .all(|line| !line.contains("kind=pitch_marks")),
            "ピッチマークのジョブは完了しない"
        );

        // 何度 poll しても、求め直さない
        for _ in 0..5 {
            reader.session.poll();
        }
        assert_eq!(pitch_job_count(&reader), 1);

        // 開き直すと、もう一度始まる (差し込みをやめると完了する)
        reader.session.set_pitch_mark_job_hook_for_test(None);
        reader.session.set_pitch_mark_pcm_unreadable_for_test(false);
        reader.open(&dir);
        assert_eq!(pitch_job_count(&reader), 2);
        wait_idle(&mut reader.session);
        assert_marks(&reader, source, F, &JOB_MARKS_F);
    }

    #[test]
    fn p13_an_unreadable_pcm_fails_silently_and_is_retried_only_after_reopening() {
        assert_a_failed_job_is_silent_and_retried_only_after_reopening(
            |session| session.set_pitch_mark_pcm_unreadable_for_test(true),
            false,
        );
    }

    #[test]
    fn p13_a_panic_fails_silently_and_is_retried_only_after_reopening() {
        assert_a_failed_job_is_silent_and_retried_only_after_reopening(
            |session| {
                session.set_pitch_mark_job_hook_for_test(Some(Arc::new(|| {
                    panic!("ピッチマークのジョブのテスト用の panic")
                })));
            },
            true,
        );
    }

    /// 解析 F・G を持つ 1 つ目の音源 (`f030.wav`) のトラックと、解析 H を持つ 2 つ目の音源 (`second.wav`、48000 フレーム) の
    /// トラックのプロジェクトを保存し、2 つ目の音源のファイルを消す。 `(書き手, 保存先, 1 つ目の音源, 2 つ目の音源,
    /// 2 つ目の音源のファイルの内容)`。 ピッチマークのファイルは持たない。
    fn project_with_a_deleted_second_source() -> (Rig, PathBuf, SourceHash, SourceHash, Vec<u8>) {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        let first = source_of(&rig);
        let second_bytes = wav_f32(1, 48000, &[0.5; 48000]);
        let (second_path, second_id) = rig.add_file("second.wav", &second_bytes);
        let second = rig.session.document().tracks()[1].source;
        rig.session.insert_analysis_frames(frames_of(H));
        let with_h = document_with(rig.session.document(), second_id, H);
        rig.session.push_version_for_test(with_h);
        let dir = rig.dir("two.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        std::fs::remove_file(second_path).unwrap();
        (rig, dir, first, second, second_bytes)
    }

    #[test]
    fn p13_a_pair_of_a_missing_source_starts_no_job_until_the_source_is_relinked() {
        let (writer, dir, first, second, second_bytes) = project_with_a_deleted_second_source();
        let mut reader = auto_rig();

        let ev = reader.open(&dir);
        assert_eq!(project_events(&ev), vec![opened(&dir)]);
        wait_idle(&mut reader.session);

        // 1 つ目の音源の組 (F、G) だけジョブが始まる。 参照切れの 2 つ目の音源の組 (H) は始まらない
        assert!(reader.session.missing_source(&second).is_some());
        assert_eq!(pitch_job_count(&reader), 2);
        assert_marks(&reader, first, F, &JOB_MARKS_F);
        assert_marks(&reader, first, G, &JOB_MARKS_G);
        assert_not_found(&reader, second, H);

        // 再リンクが完了すると始まる
        let copy = reader.tmp.write("second_copy.wav", &second_bytes);
        assert!(reader.session.start_relink(second, copy).is_some());
        let events = wait_idle(&mut reader.session);

        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::RelinkCompleted { .. })),
            "{events:?}"
        );
        assert_eq!(pitch_job_count(&reader), 3);
        assert_marks(&reader, second, H, &JOB_MARKS_H);
        // 再リンクの前後で、編集履歴は変わらない
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
    }

    #[test]
    fn p13_a_pair_of_a_missing_source_still_uses_the_marks_file_that_matches_project_json() {
        let (mut writer, _) = rig_with_f_and_g(RigOptions::default());
        let source = source_of(&writer);
        writer
            .session
            .insert_pitch_marks(super::saving::marks_for(source, F, &MARKS_F));
        writer
            .session
            .insert_pitch_marks(super::saving::marks_for(source, G, &MARKS_G));
        let dir = writer.dir("song.voxproj");
        assert_eq!(writer.save(&dir), vec![saved(&dir)]);
        // 音源のファイルを消す (参照切れ)
        let path = writer.session.registry().get(&source).unwrap().path.clone();
        std::fs::remove_file(path).unwrap();
        let mut reader = auto_rig();

        reader.open(&dir);
        wait_idle(&mut reader.session);

        assert!(reader.session.missing_source(&source).is_some());
        // project.json の音源の項目 (サンプルレート・フレーム数) と合えば、開くときに使う。 ジョブは始まらない
        assert_marks(&reader, source, F, &MARKS_F);
        assert_marks(&reader, source, G, &MARKS_G);
        assert_eq!(pitch_job_count(&reader), 0);
    }

    #[test]
    fn p13_a_failed_pair_is_not_asked_again_by_a_relink_of_another_source_but_a_relinked_one_is() {
        let (_writer, dir, first, second, second_bytes) = project_with_a_deleted_second_source();
        let mut reader = auto_rig();
        // 1 つ目の音源の組 (F、G) のジョブは PCM を読めず失敗する
        reader.session.set_pitch_mark_pcm_unreadable_for_test(true);
        reader.open(&dir);
        wait_idle(&mut reader.session);
        assert_eq!(pitch_job_count(&reader), 2);
        assert_not_found(&reader, first, F);
        assert_not_found(&reader, first, G);
        // 2 つ目の音源の組 (H) は、以前に失敗したことにする (その音源の再リンクで、求め直す対象に戻る)
        reader
            .session
            .record_pitch_marks_failure(second, hash_of(H));
        reader.session.set_pitch_mark_pcm_unreadable_for_test(false);

        let copy = reader.tmp.write("second_copy.wav", &second_bytes);
        assert!(reader.session.start_relink(second, copy).is_some());
        wait_idle(&mut reader.session);

        // 再リンクした音源の組 (H) だけが始まる。 失敗した F・G は、別の音源の再リンクでは求め直さない
        assert_eq!(pitch_job_count(&reader), 3);
        assert_marks(&reader, second, H, &JOB_MARKS_H);
        assert_not_found(&reader, first, F);
        assert_not_found(&reader, first, G);

        // 開き直すと、F・G を求め直す
        reader.open(&dir);
        assert_eq!(pitch_job_count(&reader), 5);
        wait_idle(&mut reader.session);
        assert_marks(&reader, first, F, &JOB_MARKS_F);
        assert_marks(&reader, first, G, &JOB_MARKS_G);
    }

    #[test]
    fn p13_a_pair_with_a_running_job_does_not_start_a_second_job() {
        let (_writer, dir, first, second, second_bytes) = project_with_a_deleted_second_source();
        let mut reader = auto_rig();
        let hold = JobHold::first(2);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(2);
        assert_eq!(pitch_job_count(&reader), 2, "F と G が動いている");

        // 別の音源の再リンクが完了しても、動いている F・G のジョブは重ならない
        let copy = reader.tmp.write("second_copy.wav", &second_bytes);
        assert!(reader.session.start_relink(second, copy).is_some());
        let deadline = Instant::now() + WAIT_LIMIT;
        while pitch_job_count(&reader) < 3 {
            reader.session.poll();
            assert!(
                Instant::now() < deadline,
                "再リンクの後に H のジョブが始まらない"
            );
            std::thread::yield_now();
        }
        assert_eq!(pitch_job_count(&reader), 3, "H の 1 つだけが増える");

        hold.release();
        wait_idle(&mut reader.session);
        assert_eq!(pitch_job_count(&reader), 3);
        assert_marks(&reader, first, F, &JOB_MARKS_F);
        assert_marks(&reader, first, G, &JOB_MARKS_G);
        assert_marks(&reader, second, H, &JOB_MARKS_H);
    }

    #[test]
    fn p13_reopening_the_same_project_keeps_only_the_new_jobs_result() {
        let capture = Capture::start();
        let (_writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let mut reader = auto_rig();
        // 最初のジョブだけを止めておく
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(1);
        assert_eq!(pitch_job_count(&reader), 1);

        // 同じプロジェクトを開き直す。 古いジョブはキャンセルを要求され、新しいジョブが始まって完了する
        reader.open(&dir);
        assert_eq!(pitch_job_count(&reader), 2);
        let deadline = Instant::now() + WAIT_LIMIT;
        while reader.session.pitch_marks(&source, &hash_of(F)).is_none() {
            reader.session.poll();
            assert!(Instant::now() < deadline, "新しいジョブの結果が入らない");
            std::thread::yield_now();
        }
        // 古いジョブはまだ止まっている。 完了したのは新しいジョブだけ
        let completed = capture.lines("job completed");
        let completed_pitch: Vec<&String> = completed
            .iter()
            .filter(|line| line.contains("kind=pitch_marks"))
            .collect();
        assert_eq!(completed_pitch.len(), 1, "{completed:?}");
        assert_marks(&reader, source, F, &JOB_MARKS_F);

        hold.release();
        wait_idle(&mut reader.session);

        // 古いジョブは何も反映せず、キャンセルとして終わる
        let cancelled = capture.lines("job cancelled");
        assert_eq!(
            cancelled
                .iter()
                .filter(|line| line.contains("kind=pitch_marks"))
                .count(),
            1,
            "{cancelled:?}"
        );
        let completed = capture.lines("job completed");
        assert_eq!(
            completed
                .iter()
                .filter(|line| line.contains("kind=pitch_marks"))
                .count(),
            1,
            "{completed:?}"
        );
        assert_marks(&reader, source, F, &JOB_MARKS_F);
        assert_eq!(pitch_job_count(&reader), 2);
    }

    #[test]
    fn p13_a_result_of_a_job_started_before_reopening_does_not_enter_the_new_store() {
        let (_writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let mut reader = auto_rig();
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(1);
        // 開き直す前に、音源のファイルを消す。 開き直したプロジェクトでは参照切れで、新しいジョブは始まらない。
        // F の組は新しいドキュメントの版が参照する
        let path = reader.session.registry().get(&source).unwrap().path.clone();
        std::fs::remove_file(path).unwrap();

        reader.open(&dir);
        assert!(reader.session.missing_source(&source).is_some());
        assert_eq!(pitch_job_count(&reader), 1, "新しいジョブは始まらない");
        hold.release();
        wait_idle(&mut reader.session);

        // 古いジョブが計算を終えても、新しい保持の場所には入らない
        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    #[test]
    fn p13_a_result_of_a_job_started_before_a_new_project_is_dropped_as_an_unreferenced_pair() {
        // 新規プロジェクトのドキュメントはどのトラックも持たず、組を参照しない。 そのため、古いジョブの結果は参照確認で捨てられる
        // (キャンセル要求だけを確かめるのは、同じ組を参照する別のプロジェクトを開く次のテスト)
        let (_writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let mut reader = auto_rig();
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(1);

        assert!(reader.session.new_project());
        hold.release();
        let events = wait_idle(&mut reader.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_not_found(&reader, source, F);
        assert_not_found(&reader, source, G);
        assert_eq!(pitch_job_count(&reader), 1);
        assert_eq!(reader.session.document().tracks().len(), 0);
    }

    #[test]
    fn p13_a_result_of_a_job_started_before_opening_another_project_that_references_the_pair_is_not_applied()
     {
        let (mut writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        // 同じ音源と解析 F・G を参照する別のプロジェクト。 F の組のファイルがなく、音源の参照切れのため、新しいジョブは始まらない
        let other = writer.dir("other.voxproj");
        assert_eq!(writer.save(&other), vec![saved(&other)]);
        std::fs::remove_file(other.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let gone = writer.dir("gone.wav");
        rewrite_json(&other, "project.json", |project| {
            project["sources"][0]["path"] = serde_json::json!(gone.to_string_lossy());
        });
        let mut reader = auto_rig();
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(1);
        assert_eq!(pitch_job_count(&reader), 1, "A の F の組");

        reader.open(&other);
        assert!(reader.session.missing_source(&source).is_some());
        assert_eq!(pitch_job_count(&reader), 1, "新しいジョブは始まらない");
        hold.release();
        wait_idle(&mut reader.session);

        // 古いジョブが計算を終えても、F の組 (新しいドキュメントの版が参照する) は入らない。 G はファイルの値
        assert_not_found(&reader, source, F);
        assert_found(&reader, source, G);
    }

    #[test]
    fn p13_a_result_for_a_pair_that_no_version_references_any_more_is_dropped() {
        let (_writer, dir, source) = saved_with_marks();
        // G の組のファイルを消す。 G を参照するのは、編集履歴の新しい側の版
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, G, &MARKS_G))).unwrap();
        let mut reader = auto_rig();
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(1);
        assert_eq!(pitch_job_count(&reader), 1, "G の組");

        // Undo して新しい版を作ると、G を参照する版 (Redo の先) が捨てられる
        assert!(reader.session.undo());
        reader.set_volume(-3.0);
        hold.release();
        let events = wait_idle(&mut reader.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_not_found(&reader, source, G);
        assert_found(&reader, source, F);
        assert_eq!(pitch_job_count(&reader), 1);
    }

    #[test]
    fn p13_marks_that_do_not_increase_are_not_stored() {
        let (_writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        // ジョブを始めずに (設定を無効にして) 開く
        let mut reader = Rig::new();
        reader.open(&dir);
        assert_not_found(&reader, source, F);

        // 狭義に増えない列 (起きないはずの入力) は、加えない。 版・Undo の段は変わらない
        let history_len = reader.session.history_len();
        reader.session.complete_pitch_marks(
            source,
            hash_of(F),
            48000,
            vec![SourceFrame(10), SourceFrame(10)],
        );

        assert_not_found(&reader, source, F);
        assert_eq!(reader.session.history_len(), history_len);
        assert!(!reader.session.is_dirty());
        // 増える列は加える (同じ呼び出しで、組が参照されていれば入る)
        reader.session.complete_pitch_marks(
            source,
            hash_of(F),
            48000,
            vec![SourceFrame(10), SourceFrame(11)],
        );
        let found = reader.session.pitch_marks(&source, &hash_of(F));
        assert!(found.is_some());
        assert_eq!(
            found.unwrap().0.marks(),
            &[SourceFrame(10), SourceFrame(11)]
        );
    }

    #[test]
    fn p13_a_relink_starts_jobs_only_for_the_pairs_of_the_relinked_source() {
        let (_writer, dir, first, second, second_bytes) = project_with_a_deleted_second_source();
        let mut reader = auto_rig();
        // 1 つ目の音源の組 (F、G) のジョブを、キャンセルして終える (ピッチマークも失敗の記録もない組にする)
        let hold = JobHold::first(2);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(2);
        let ids: Vec<_> = reader
            .session
            .job_host()
            .statuses()
            .iter()
            .map(|status| status.id)
            .collect();
        assert_eq!(ids.len(), 2);
        for id in ids {
            reader.session.cancel_job(id);
        }
        hold.release();
        wait_idle(&mut reader.session);
        assert_eq!(pitch_job_count(&reader), 2);
        assert_not_found(&reader, first, F);
        assert_not_found(&reader, first, G);

        // 2 つ目の音源を再リンクすると、その音源の組 (H) だけが始まる。 F・G は、ピッチマークがなくても始まらない
        let copy = reader.tmp.write("second_copy.wav", &second_bytes);
        assert!(reader.session.start_relink(second, copy).is_some());
        wait_idle(&mut reader.session);

        assert_eq!(pitch_job_count(&reader), 3, "H の 1 つだけが増える");
        assert_marks(&reader, second, H, &JOB_MARKS_H);
        assert_not_found(&reader, first, F);
        assert_not_found(&reader, first, G);
    }

    #[test]
    fn p13_closing_the_window_cancels_a_running_job_and_applies_nothing() {
        let capture = Capture::start();
        let (_writer, dir, source) = saved_with_marks();
        std::fs::remove_file(dir.join("analysis").join(pitch_name(source, F, &MARKS_F))).unwrap();
        let mut reader = auto_rig();
        let hold = JobHold::first(1);
        hold.install(&mut reader.session);
        reader.open(&dir);
        hold.wait_arrived(1);
        assert_eq!(pitch_job_count(&reader), 1);

        // 止まっていたジョブを進めてから、ウィンドウを閉じる。 閉じる処理は、終わるのを待ち、結果を捨てる
        hold.release();
        reader.session.cancel_all_and_wait();
        let events = reader.session.poll();

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert!(!reader.session.has_running_jobs());
        assert_not_found(&reader, source, F);
        let pitch_lines = |message: &str| {
            capture
                .lines(message)
                .into_iter()
                .filter(|line| line.contains("kind=pitch_marks"))
                .count()
        };
        assert_eq!(pitch_lines("job cancelled"), 1);
        assert_eq!(pitch_lines("job completed"), 0);
    }
}
