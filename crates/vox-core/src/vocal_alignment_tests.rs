//! 歌い出しを試した結果 (f135) のセッションのテスト。 結果はドキュメントの版の外にあり、持っても版・Undo・
//! 「未保存の変更あり」が変わらない。 保存と復旧 (復旧は `recovery_tests`) で残る。 期待値は literal。

use serde_json::json;

use crate::autosave_tests::{AutosaveRig, s};
use crate::project_tests::{Rig, opened, read_json, saved};
use crate::test_doubles::autosave_fs::ScriptAutosaveFs;
use crate::{AlignmentOutcome, Seconds, SourceHash, TrackId, VocalAlignment};

/// 48000 Hz のトラックの中身。 `level` が違えば、音源のハッシュが違う。
fn samples(level: f32) -> [f32; 4] {
    [level; 4]
}

fn source_of(rig: &Rig, id: TrackId) -> SourceHash {
    rig.session
        .document()
        .tracks()
        .iter()
        .find(|track| track.id == id)
        .map(|track| track.source)
        .expect("トラックがある")
}

/// 組 (`track`, `source`) の、合う位置があった結果。
fn result_of(track: TrackId, source: SourceHash) -> VocalAlignment {
    VocalAlignment {
        track,
        source,
        karaoke: TrackId(9),
        karaoke_source: SourceHash([9; 32]),
        original: Seconds(0.5),
        outcome: AlignmentOutcome::Found {
            best: Seconds(-0.25),
            others: vec![Seconds(0.1)],
        },
    }
}

/// トラックを 1 つ加え、その結果を持たせる。
fn add_with_result(rig: &mut Rig, level: f32) -> VocalAlignment {
    let id = rig.add_track(&samples(level));
    let result = result_of(id, source_of(rig, id));
    rig.session.set_vocal_alignment(result.clone());
    result
}

fn stored(rig: &Rig, result: &VocalAlignment) -> Option<VocalAlignment> {
    rig.session
        .stored_vocal_alignment(result.track, result.source)
        .cloned()
}

#[test]
fn saving_and_opening_restores_the_results() {
    let mut rig = Rig::new();
    let first = add_with_result(&mut rig, 0.25);
    let id = rig.add_track(&samples(0.5));
    let second = VocalAlignment {
        outcome: AlignmentOutcome::NotFound,
        ..result_of(id, source_of(&rig, id))
    };
    rig.session.set_vocal_alignment(second.clone());
    let dir = rig.dir("song.voxproj");
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);

    let mut reader = Rig::new();
    assert!(reader.open(&dir).contains(&opened(&dir)));

    assert_eq!(stored(&reader, &first), Some(first.clone()));
    assert_eq!(stored(&reader, &second), Some(second));
}

#[test]
fn saving_under_another_name_keeps_the_results() {
    let mut rig = Rig::new();
    let result = add_with_result(&mut rig, 0.25);
    let first = rig.dir("first.voxproj");
    assert_eq!(rig.save(&first), vec![saved(&first)]);
    let second = rig.dir("second.voxproj");
    assert_eq!(rig.save(&second), vec![saved(&second)]);

    let mut reader = Rig::new();
    assert!(reader.open(&second).contains(&opened(&second)));

    assert_eq!(stored(&reader, &result), Some(result));
}

#[test]
fn a_result_of_the_same_pair_replaces_the_old_one() {
    let mut rig = Rig::new();
    let old = add_with_result(&mut rig, 0.25);
    let new = VocalAlignment {
        outcome: AlignmentOutcome::NotFound,
        ..old.clone()
    };

    rig.session.set_vocal_alignment(new.clone());

    assert_eq!(stored(&rig, &old), Some(new));
}

#[test]
fn setting_a_result_changes_neither_the_history_nor_the_unsaved_state() {
    let mut rig = Rig::new();
    let id = rig.add_track(&samples(0.25));
    let dir = rig.dir("song.voxproj");
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);
    let history_len = rig.session.history_len();
    let version = rig.session.current_version_id();
    let result = result_of(id, source_of(&rig, id));

    rig.session.set_vocal_alignment(result.clone());

    assert_eq!(stored(&rig, &result), Some(result));
    assert!(!rig.session.is_dirty());
    assert_eq!(rig.session.history_len(), history_len);
    assert_eq!(rig.session.current_version_id(), version);
}

#[test]
fn a_result_alone_does_not_start_an_autosave_and_the_next_one_writes_it() {
    let mut rig = AutosaveRig::start(Rig::new(), ScriptAutosaveFs::new(), 0, "autosave");
    let id = rig.rig.add_track(&samples(0.25));
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let result = result_of(id, source_of(&rig.rig, id));

    rig.session().set_vocal_alignment(result.clone());
    rig.tick_at(s(120));

    assert_eq!(rig.count(), 1, "自動保存の契機にならない");
    rig.set_volume(-3.0);
    rig.tick_at(s(180));
    assert_eq!(rig.count(), 2);
    assert_eq!(rig.read_project().project.vocal_alignments, vec![result]);
}

#[test]
fn a_pair_that_no_version_references_is_not_saved() {
    let mut rig = Rig::new();
    let kept = add_with_result(&mut rig, 0.25);
    // 識別子だけ、音源だけがどの版にもない組
    let other_id = result_of(TrackId(5), kept.source);
    let other_source = result_of(kept.track, SourceHash([7; 32]));
    rig.session.set_vocal_alignment(other_id);
    rig.session.set_vocal_alignment(other_source);
    let dir = rig.dir("song.voxproj");

    assert_eq!(rig.save(&dir), vec![saved(&dir)]);

    assert_eq!(
        read_json(&dir, "project.json")["vocal_alignments"],
        json!([{
            "track": 1,
            "source": kept.source.to_string(),
            "karaoke": 9,
            "karaoke_source": "0909090909090909090909090909090909090909090909090909090909090909",
            "original": 0.5,
            "found": { "best": -0.25, "others": [0.1] }
        }])
    );
}

#[test]
fn a_result_of_an_undone_track_is_saved_while_it_can_be_redone() {
    let mut rig = Rig::new();
    let result = add_with_result(&mut rig, 0.25);
    assert!(rig.session.undo());
    assert_eq!(rig.track_count(), 0);
    let dir = rig.dir("song.voxproj");
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);

    let mut reader = Rig::new();
    assert!(reader.open(&dir).contains(&opened(&dir)));
    assert!(reader.session.redo());

    assert_eq!(stored(&reader, &result), Some(result));
}

#[test]
fn a_result_is_no_longer_saved_after_the_redo_of_its_track_is_discarded() {
    let mut rig = Rig::new();
    rig.add_track(&samples(0.25));
    add_with_result(&mut rig, 0.5);
    assert!(rig.session.undo());
    // ほかの編集をすると、元に戻した 2 つ目の追加はやり直せなくなる
    rig.set_volume(-3.0);
    let dir = rig.dir("song.voxproj");

    assert_eq!(rig.save(&dir), vec![saved(&dir)]);

    assert_eq!(
        read_json(&dir, "project.json")["vocal_alignments"],
        json!([])
    );
}

#[test]
fn results_are_listed_in_the_order_of_track_and_source() {
    let mut rig = Rig::new();
    let first = rig.add_track(&samples(0.25));
    let second = rig.add_track(&samples(0.5));
    for id in [second, first] {
        let result = result_of(id, source_of(&rig, id));
        rig.session.set_vocal_alignment(result);
    }
    let dir = rig.dir("song.voxproj");

    assert_eq!(rig.save(&dir), vec![saved(&dir)]);

    let written = read_json(&dir, "project.json");
    let tracks: Vec<u64> = written["vocal_alignments"]
        .as_array()
        .expect("配列")
        .iter()
        .filter_map(|result| result["track"].as_u64())
        .collect();
    assert_eq!(tracks, vec![1, 2]);
}

#[test]
fn a_new_project_forgets_the_results() {
    let mut rig = Rig::new();
    let result = add_with_result(&mut rig, 0.25);
    assert_eq!(stored(&rig, &result), Some(result.clone()));

    assert!(rig.session.new_project());

    assert_eq!(stored(&rig, &result), None);
}

#[test]
fn opening_another_project_replaces_the_results() {
    let mut writer = Rig::new();
    writer.add_track(&samples(0.5));
    let dir = writer.dir("other.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    let mut rig = Rig::new();
    let result = add_with_result(&mut rig, 0.25);
    assert_eq!(stored(&rig, &result), Some(result.clone()));

    assert!(rig.open(&dir).contains(&opened(&dir)));

    assert_eq!(stored(&rig, &result), None);
}

#[test]
fn adding_a_cover_vocal_drops_the_old_results_of_the_same_track_id() {
    let mut rig = Rig::new();
    let result = add_with_result(&mut rig, 0.25);
    assert_eq!(stored(&rig, &result), Some(result.clone()));
    assert!(rig.session.undo());

    // 同じ中身の音源を加え直す。 識別子も音源も前と同じになる
    let id = rig.add_track(&samples(0.25));

    assert_eq!((id, source_of(&rig, id)), (result.track, result.source));
    assert_eq!(stored(&rig, &result), None);
}

#[test]
fn adding_a_cover_vocal_keeps_the_results_of_other_tracks() {
    let mut rig = Rig::new();
    let result = add_with_result(&mut rig, 0.25);

    rig.add_track(&samples(0.5));

    assert_eq!(stored(&rig, &result), Some(result));
}

#[test]
fn redoing_the_added_track_keeps_its_result() {
    let mut rig = Rig::new();
    let result = add_with_result(&mut rig, 0.25);
    assert!(rig.session.undo());

    assert!(rig.session.redo());

    assert_eq!(stored(&rig, &result), Some(result));
}
