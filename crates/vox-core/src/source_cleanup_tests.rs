//! 中に置く音源 (f223) の掃除のテスト。 同期は `StopHandle` と `poll` で取り、時間では待たない。 掃除を止めるのは、
//! 一覧の先頭になる名前の `.tmp` の削除で、そのほかのファイルはまだ調べていない。
// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use vox_io::{PcmPins, RealFileOps};
use vox_model::{FrameCount, Source, SourceHash};
use vox_testkit::wav_f32;

use crate::autosave_tests::{AutosaveRig, entries, s};
use crate::files_in_use::FilesInUse;
use crate::generated_intake::AcceptedSource;
use crate::generated_intake_tests::{
    accept, add_track, assert_reopens_with_the_sound, intake_of, place,
};
use crate::project_sources_recovery_tests::crashed_copy;
use crate::project_sources_tests::{
    file_name, generated_project, place_of, rig_with, sound, source_in,
};
use crate::project_tests::{Rig, generated_mark, opened, project_events, save_failed, saved};
use crate::recovery_tests::{App, Writer};
use crate::registry::{MissingKind, SourceRegistry};
use crate::source_cleanup::{CleanupThread, SourceCleanup, run_cleanup};
use crate::source_holds::{RegisteredPlaces, SourceHolds};
use crate::test_doubles::autosave_fs::{Op as AutosaveOp, ScriptAutosaveFs};
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_support::{
    Capture, L1_SAMPLES, TempDir, WAIT_LIMIT, l1_wav, load_and_wait, wait_idle,
};
use crate::{Command, SaveError, Session, SessionEvent, TrackId, TrackRole};

// ---- 治具 ----

/// 掃除が終わり、次に始める予定もなくなるまで `poll` し、その間の出来事を返す。
pub(crate) fn wait_cleanups(session: &mut Session) -> Vec<SessionEvent> {
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    loop {
        events.extend(session.poll());
        if session.source_cleanups_idle_for_test() {
            return events;
        }
        assert!(Instant::now() < deadline, "掃除が終わらない");
        std::thread::yield_now();
    }
}

/// 条件が成り立つまで `poll` する (掃除は待たない)。
fn poll_while(session: &mut Session, what: &str, mut busy: impl FnMut(&Session) -> bool) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        session.poll();
        if !busy(session) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::yield_now();
    }
}

/// 保存が終わるまで `poll` する (掃除は待たない)。
fn finish_save(rig: &mut Rig) -> Vec<SessionEvent> {
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while rig.session.is_saving() {
        events.extend(rig.session.poll());
        assert!(Instant::now() < deadline, "保存が終わらない");
        std::thread::yield_now();
    }
    events.extend(rig.session.poll());
    events
}

/// 自動保存の書き込みが終わるまで `poll` する (掃除は待たない)。
fn finish_autosave(rig: &mut AutosaveRig) {
    poll_while(
        &mut rig.rig.session,
        "自動保存が終わらない",
        |session| session.autosave_in_flight(),
    );
    rig.rig.session.poll();
}

/// 掃除が一覧の最初に消すファイルの名前。
fn junk_first() -> String {
    format!("{}.wav.tmp", "0".repeat(64))
}

/// 掃除が一覧の最後に消すファイルの名前。
fn junk_last() -> String {
    format!("{}.wav.tmp", "f".repeat(64))
}

/// `dir` に `name` のファイルを置いて、その場所を返す。
fn put(dir: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, b"x").unwrap();
    path
}

/// 自分のセッションの `sources\`。
fn own_sources(rig: &mut AutosaveRig) -> PathBuf {
    rig.folder().join("sources")
}

/// `fs` を使う、自動保存つきのセッション。
fn autosaving(fs: &Arc<ScriptFs>, auto_fs: &Arc<ScriptAutosaveFs>) -> AutosaveRig {
    AutosaveRig::start(rig_with(fs), Arc::clone(auto_fs), 0, "autosave")
}

/// 名前を変える (自動保存の契機になる変更で、音は変わらない)。
fn change(rig: &mut Rig, name: &str) {
    assert!(rig.session.apply(Command::SetName {
        track: TrackId(1),
        name: name.to_string(),
    }));
}

fn addition(hash: SourceHash) -> Command {
    Command::AddTrack {
        role: TrackRole::CoverVocal,
        source: hash,
        name: "sep".to_string(),
    }
}

/// `bytes` を分離の結果として置いて、登録する。
fn place_bytes(rig: &mut Rig, bytes: &[u8]) -> AcceptedSource {
    let intake = intake_of(&rig.session);
    let wav = rig.tmp.write("sep.wav", bytes);
    let result = place(&mut rig.session, &intake, &wav);
    accept(&mut rig.session, result)
}

/// 分離の結果を置いて、トラックを加える。
fn add_generated(rig: &mut Rig, bytes: &[u8]) -> SourceHash {
    let accepted = place_bytes(rig, bytes);
    add_track(&mut rig.session, accepted.source.hash);
    accepted.source.hash
}

/// 残ったセッションを復旧して、強制の自動保存と掃除が終わるまで待つ。
fn recover_only(app: &mut App) {
    let leftover = app.only();
    app.recover(&leftover);
    app.settle();
}

// ---- 消すものの判断 ----

#[test]
fn f223_t10_only_source_files_that_nothing_protects_are_removed() {
    let tmp = TempDir::new("cleanup-names");
    let folder = tmp.path().join("sources");
    let name = |byte: &str| format!("{}.wav", byte.repeat(32));
    let kept = put(&folder, &name("01"));
    put(&folder, &name("02"));
    let ordinary = put(&folder, &name("03"));
    let reading = put(&folder, &name("04"));
    for other in [
        name("05"),
        format!("{}.tmp", name("06")),
        name("AB"),
        "note.txt".to_string(),
        "separation-1.wav".to_string(),
        "separation-2.wav".to_string(),
    ] {
        put(&folder, &other);
    }
    std::fs::create_dir(folder.join("x")).unwrap();

    let holds = SourceHolds::default();
    let _source = holds.hold_source(SourceHash([2; 32]));
    let _file = holds.hold_file(&folder.join("separation-1.wav"));
    let mut registry = SourceRegistry::new();
    let source = Source {
        hash: SourceHash([3; 32]),
        path: ordinary,
        sample_rate: 48000,
        channels: 1,
        frames: FrameCount(1),
        generated: None,
    };
    let missing = MissingKind::NotFound {
        path: source.path.clone(),
    };
    let pin = Arc::new(PcmPins::new()).pin(tmp.path(), source.hash);
    registry.register_missing(source, missing, pin);
    let places = RegisteredPlaces::default();
    places.replace(&registry, &[]);
    let files_in_use = FilesInUse::default();
    let _reading = files_in_use.reading(&reading);
    let mut job = SourceCleanup {
        folder: folder.clone(),
        lock: folder.clone(),
        kept: HashSet::from([SourceHash([1; 32])]),
        separation_files: false,
        holds,
        places,
        files_in_use,
        fs: Arc::new(RealFileOps),
    };

    run_cleanup(&job);

    let mut left = vec![
        name("01"),
        name("02"),
        name("03"),
        name("04"),
        name("AB"),
        "note.txt".to_string(),
        "separation-1.wav".to_string(),
        "separation-2.wav".to_string(),
        "x".to_string(),
    ];
    left.sort();
    assert_eq!(entries(&folder), left, "プロジェクトの側");
    assert!(kept.exists());

    job.separation_files = true;
    run_cleanup(&job);

    left.retain(|name| name != "separation-2.wav");
    assert_eq!(entries(&folder), left, "セッションの側");
}

// ---- プロジェクトの側 ----

#[test]
fn f223_t10_a_save_removes_only_the_files_no_version_references() {
    let mut rig = AutosaveRig::new();
    let project = rig.rig.dir("m.voxproj");
    let b = wav_f32(1, 48000, &[0.25]);
    add_generated(&mut rig.rig, &l1_wav());
    assert!(
        rig.rig
            .session
            .apply(Command::RemoveTrack { track: TrackId(1) })
    );
    add_generated(&mut rig.rig, &b);
    assert!(rig.rig.session.undo(), "`b` はやり直す版だけが使う");
    assert_eq!(rig.rig.save(&project), vec![saved(&project)]);
    let sources = project.join("sources");
    let unreferenced = format!("{}.wav", "05".repeat(32));
    let upper = format!("{}.wav", "AB".repeat(32));
    for name in [
        unreferenced.as_str(),
        &junk_first(),
        "note.txt",
        &upper,
        "separation-1.wav",
    ] {
        put(&sources, name);
    }
    std::fs::create_dir(sources.join("x")).unwrap();

    assert_eq!(rig.rig.save(&project), vec![saved(&project)]);

    let mut left = vec![
        file_name(&l1_wav()),
        file_name(&b),
        "note.txt".to_string(),
        upper,
        "separation-1.wav".to_string(),
        "x".to_string(),
    ];
    left.sort();
    assert_eq!(entries(&sources), left);
}

#[test]
fn f223_t10_a_file_is_removed_after_the_last_version_using_it_leaves_the_history() {
    let mut rig = AutosaveRig::new();
    let project = rig.rig.dir("m.voxproj");
    let file = source_in(&project, &l1_wav());
    add_generated(&mut rig.rig, &l1_wav());
    rig.rig.save(&project);

    assert!(rig.rig.session.undo());
    rig.rig.save(&project);
    assert!(file.exists(), "やり直す版が使う");

    rig.rig.add_track(&[0.25]);
    assert!(file.exists(), "保存までは消さない");
    rig.rig.save(&project);
    assert!(!file.exists(), "どの版も使わない");
}

#[test]
fn f223_t10_a_file_only_the_last_autosave_references_is_kept_until_it_stops() {
    let mut rig = AutosaveRig::new();
    let project = rig.rig.dir("m.voxproj");
    let file = source_in(&project, &l1_wav());
    add_generated(&mut rig.rig, &l1_wav());
    rig.rig.save(&project);
    change(&mut rig.rig, "changed");
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    assert!(rig.rig.session.undo());
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.25]);

    rig.rig.save(&project);
    assert!(file.exists(), "最後の自動保存が参照する");

    rig.tick_at(s(120));
    assert_eq!(rig.count(), 2);
    assert!(file.exists(), "次の保存までは消さない");
    rig.rig.save(&project);
    assert!(!file.exists(), "自動保存も参照しない");
}

#[test]
fn f223_t10_a_file_the_autosave_being_written_references_is_kept() {
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&auto_fs));
    let project = rig.rig.dir("m.voxproj");
    add_generated(&mut rig.rig, &l1_wav());
    rig.rig.save(&project);
    change(&mut rig.rig, "changed");
    let stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    rig.tick_without_waiting(s(60));
    stop.wait_arrived();
    assert!(rig.rig.session.undo());
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.25]);

    rig.rig.start_save(&project, false);
    finish_save(&mut rig.rig);
    poll_while(&mut rig.rig.session, "掃除が終わらない", |session| {
        session.project_cleanup_running_for_test()
    });

    assert!(source_in(&project, &l1_wav()).exists());
    stop.release();
    rig.settle();
}

#[test]
fn f223_t11_overwriting_another_project_removes_its_sources_unless_they_are_read_here() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Read {
        No,
        InHistory,
        OutOfHistory,
        AsASecondPlace,
    }
    for read in [
        Read::No,
        Read::InHistory,
        Read::OutOfHistory,
        Read::AsASecondPlace,
    ] {
        let g = generated_project();
        let theirs = source_in(&g.project, &l1_wav());
        let mut rig = Rig::new();
        if read == Read::AsASecondPlace {
            let user = rig.tmp.write("u.wav", &l1_wav());
            load_and_wait(&mut rig.session, TrackRole::CoverVocal, &user);
        }
        if read != Read::No {
            load_and_wait(&mut rig.session, TrackRole::CoverVocal, &theirs);
        }
        if matches!(read, Read::OutOfHistory | Read::AsASecondPlace) {
            while rig.session.undo() {}
        }
        if read != Read::InHistory {
            rig.add_track(&[0.25]);
        }

        assert_eq!(
            rig.save_with(&g.project, true),
            vec![saved(&g.project)],
            "{read:?}"
        );

        assert_eq!(theirs.exists(), read != Read::No, "{read:?}");
        if read == Read::InHistory {
            assert_eq!(sound(&mut rig), L1_SAMPLES);
        }
    }
}

#[test]
fn f223_a_version_dropped_during_the_save_keeps_its_source_in_the_saved_project() {
    let fs = ScriptFs::new();
    let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
    let project = rig.rig.dir("m.voxproj");
    let hash = add_generated(&mut rig.rig, &l1_wav());
    assert!(rig.rig.session.undo());
    let stop = fs.stop(Op::CreateNew, &format!("{}.tmp", file_name(&l1_wav())));
    rig.rig.start_save(&project, false);
    stop.wait_arrived();

    // やり直す版をなくす
    rig.rig.add_track(&[0.25]);
    stop.release();
    assert_eq!(finish_save(&mut rig.rig), vec![saved(&project)]);
    wait_cleanups(&mut rig.rig.session);

    let mut reader = Rig::new();
    assert_eq!(
        project_events(&reader.open(&project)),
        vec![opened(&project)]
    );
    assert!(reader.session.redo());
    assert_eq!(reader.session.registry().missing(&hash), None);
    assert_eq!(sound(&mut reader), L1_SAMPLES);
}

#[test]
fn f223_a_source_of_a_held_addition_is_kept_by_a_save_during_the_drag() {
    let mut rig = AutosaveRig::new();
    let project = rig.rig.dir("m.voxproj");
    let hash = add_generated(&mut rig.rig, &l1_wav());
    rig.rig.save(&project);
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.25]);
    assert!(rig.rig.session.begin_transaction());
    assert!(!rig.rig.session.apply(addition(hash)), "追加は保留する");

    rig.rig.save(&project);

    assert!(source_in(&project, &l1_wav()).exists());
}

#[test]
fn f223_a_failed_removal_is_logged_and_does_not_fail_the_save() {
    let capture = Capture::start();
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.add_track(&[0.25]);
    let project = rig.dir("m.voxproj");
    rig.save(&project);
    let junk = put(&project.join("sources"), &junk_first());
    fs.fail(
        Op::RemoveFile,
        &junk_first(),
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    assert_eq!(rig.save(&project), vec![saved(&project)]);

    assert!(junk.exists());
    assert_eq!(fs.count(Op::RemoveFile, &junk_first()), 1);
    assert!(
        !fs.called_from(Op::RemoveFile, &junk_first())
            .contains(&std::thread::current().id()),
        "UI スレッドでは消さない"
    );
    assert_eq!(capture.lines("source file not removed").len(), 1);
}

#[test]
fn f223_a_panic_of_the_cleanup_is_logged_and_does_not_fail_the_save() {
    let capture = Capture::start();
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.add_track(&[0.25]);
    let project = rig.dir("m.voxproj");
    rig.save(&project);
    put(&project.join("sources"), &junk_first());
    fs.panic(Op::RemoveFile, &junk_first());

    assert_eq!(rig.save(&project), vec![saved(&project)]);

    assert_eq!(capture.lines("source_cleanup").len(), 1);
    // 排他は手放しているので、次の保存もできる
    assert_eq!(rig.save(&project), vec![saved(&project)]);
}

#[test]
fn f223_a_queued_project_cleanup_does_not_start_during_a_save() {
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.add_track(&[0.25]);
    let a = rig.dir("a.voxproj");
    let b = rig.dir("b.voxproj");
    rig.save(&a);
    rig.save(&b);
    put(&a.join("sources"), &junk_first());
    let junk = put(&b.join("sources"), &junk_last());
    let cleanup = fs.stop(Op::RemoveFile, &junk_first());
    rig.start_save(&a, true);
    finish_save(&mut rig);
    cleanup.wait_arrived();
    // 掃除の最中の保存の成功は、次の掃除を待たせる
    rig.start_save(&b, true);
    finish_save(&mut rig);
    // project.json のない空でないフォルダへの、失敗する保存を止める
    let other = rig.dir("other.voxproj");
    put(&other, "note.txt");
    let save = fs.stop(Op::Exists, other.join("project.json").to_str().unwrap());
    rig.start_save(&other, false);
    save.wait_arrived();

    cleanup.release();
    // 1 回目で前の掃除が終わる。 2 回目の始めの `poll` で片付けるので、次を始めるなら、ここで始まる
    for _ in 0..2 {
        poll_while(&mut rig.session, "掃除が終わらない", |session| {
            session.project_cleanup_running_for_test()
        });
    }

    assert!(junk.exists(), "保存の最中は始めない");
    assert_eq!(fs.count(Op::RemoveFile, &junk_last()), 0);
    save.release();
    assert_eq!(
        finish_save(&mut rig),
        vec![save_failed(&other, SaveError::NotAProjectFolder)]
    );
    wait_cleanups(&mut rig.session);
    assert!(!junk.exists(), "保存が終わった後に始める");
}

#[test]
fn f223_an_opened_project_is_not_swapped_in_while_the_project_is_cleaned() {
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.add_track(&[0.25]);
    rig.add_track(&[0.5]);
    let a = rig.dir("a.voxproj");
    rig.save(&a);
    let g = generated_project();
    put(&a.join("sources"), &junk_first());
    let cleanup = fs.stop(Op::RemoveFile, &junk_first());
    rig.start_save(&a, false);
    finish_save(&mut rig);
    cleanup.wait_arrived();

    rig.start_open(&g.project);
    poll_while(
        &mut rig.session,
        "開くジョブが終わらない",
        |session| !session.has_pending_replacement(),
    );
    rig.session.poll();

    assert!(rig.session.has_pending_replacement());
    assert_eq!(rig.track_count(), 2);
    assert!(rig.session.has_running_jobs(), "反映を待つ間は実行中");
    cleanup.release();
    assert_eq!(project_events(&rig.wait_open()), vec![opened(&g.project)]);
    assert_eq!(rig.track_count(), 1);
}

#[test]
fn replace_now_does_nothing_while_the_project_is_cleaned() {
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.add_track(&[0.25]);
    rig.add_track(&[0.5]);
    let a = rig.dir("a.voxproj");
    rig.save(&a);
    let g = generated_project();
    put(&a.join("sources"), &junk_first());
    let cleanup = fs.stop(Op::RemoveFile, &junk_first());
    rig.start_save(&a, false);
    finish_save(&mut rig);
    cleanup.wait_arrived();
    rig.session.hold_replacement(true);
    rig.start_open(&g.project);
    poll_while(
        &mut rig.session,
        "開くジョブが終わらない",
        |session| !session.has_pending_replacement(),
    );

    assert!(!rig.session.can_replace_now());
    assert_eq!(rig.session.replace_now(), vec![]);
    assert!(rig.session.has_pending_replacement(), "中身は残す");
    assert_eq!(rig.track_count(), 2);

    cleanup.release();
    wait_cleanups(&mut rig.session);
    assert!(rig.session.can_replace_now());
    let events = rig.session.replace_now();
    assert_eq!(project_events(&events), vec![opened(&g.project)]);
    assert_eq!(rig.track_count(), 1);
}

#[test]
fn f223_a_file_of_the_project_being_opened_is_not_removed() {
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.add_track(&[0.25]);
    let a = rig.dir("a.voxproj");
    rig.save(&a);
    let theirs = put(&a.join("sources"), &file_name(&l1_wav()));
    std::fs::write(&theirs, l1_wav()).unwrap();
    // 別のプロジェクト B が、A の `sources\` のファイルをふつうの音源として読んでいる
    let mut writer = Rig::new();
    load_and_wait(&mut writer.session, TrackRole::CoverVocal, &theirs);
    let b = writer.dir("b.voxproj");
    writer.save(&b);
    put(&a.join("sources"), &junk_first());
    let cleanup = fs.stop(Op::RemoveFile, &junk_first());
    rig.start_save(&a, false);
    finish_save(&mut rig);
    cleanup.wait_arrived();

    rig.start_open(&b);
    poll_while(
        &mut rig.session,
        "開くジョブが終わらない",
        |session| !session.has_pending_replacement(),
    );
    cleanup.release();
    rig.wait_open();
    wait_cleanups(&mut rig.session);

    assert!(theirs.exists());
    assert_eq!(sound(&mut rig), L1_SAMPLES);
}

#[test]
fn f223_a_file_being_loaded_is_not_removed() {
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.add_track(&[0.25]);
    let a = rig.dir("a.voxproj");
    rig.save(&a);
    let file = put(&a.join("sources"), &file_name(&l1_wav()));
    std::fs::write(&file, l1_wav()).unwrap();
    let stop = fs.stop_read_after(file.to_str().unwrap(), 8);
    rig.session
        .start_load(TrackRole::CoverVocal, file.to_path_buf());
    stop.wait_arrived();

    rig.save(&a);

    assert!(file.exists());
    stop.release();
    wait_idle(&mut rig.session);
    assert_eq!(rig.track_count(), 2);
}

// ---- 写している途中 ----

#[test]
fn f223_t10_a_file_being_copied_by_a_save_is_kept_by_the_session_cleanup() {
    let fs = ScriptFs::new();
    let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
    let project = rig.rig.dir("m.voxproj");
    add_generated(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());
    let junk = put(&own_sources(&mut rig), &junk_first());
    let stop = fs.stop(Op::OpenRead, own.to_str().unwrap());
    rig.rig.start_save(&project, false);
    stop.wait_arrived();
    // どの版も自動保存も、この音源を使わない状態にする
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.25]);

    rig.tick_without_waiting(s(60));
    finish_autosave(&mut rig);
    poll_while(&mut rig.rig.session, "掃除が終わらない", |session| {
        session.source_cleanup_running()
    });

    assert!(!junk.exists(), "掃除は動いた");
    assert!(own.exists(), "写し元は残る");
    stop.release();
    assert_eq!(finish_save(&mut rig.rig), vec![saved(&project)]);
    wait_cleanups(&mut rig.rig.session);
    assert_eq!(
        std::fs::read(source_in(&project, &l1_wav())).ok(),
        Some(l1_wav())
    );
}

// ---- セッションの側 ----

#[test]
fn f223_t10_a_result_held_by_the_caller_is_kept_until_it_is_dropped() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25]);
    let accepted = place_bytes(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());

    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    assert!(own.exists(), "反映待ち");

    drop(accepted);
    change(&mut rig.rig, "changed");
    rig.tick_at(s(120));
    assert!(!own.exists(), "返した後");
}

#[test]
fn f223_the_session_copy_is_removed_by_the_autosave_that_has_the_project_place() {
    let mut rig = AutosaveRig::new();
    let project = rig.rig.dir("m.voxproj");
    let hash = add_generated(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);

    rig.rig.save(&project);
    assert!(own.exists(), "保存の直後は残る");

    change(&mut rig.rig, "changed");
    rig.tick_at(s(120));

    assert!(!own.exists());
    assert_eq!(place_of(&rig.rig, &hash), source_in(&project, &l1_wav()));
    assert_eq!(sound(&mut rig.rig), L1_SAMPLES);
    let mut app = crashed_copy(&rig.folder());
    recover_only(&mut app);
    assert_eq!(app.session().registry().missing(&hash), None);
    assert_eq!(sound(&mut app.rig.rig), L1_SAMPLES);
}

#[test]
fn f223_an_autosave_started_before_the_save_does_not_remove_the_session_copy() {
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&auto_fs));
    let project = rig.rig.dir("m.voxproj");
    rig.rig.add_track(&[0.25]);
    rig.rig.save(&project);
    add_generated(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());
    let stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    rig.tick_without_waiting(s(60));
    stop.wait_arrived();

    rig.rig.save(&project);
    stop.release();
    rig.settle();

    assert_eq!(rig.count(), 1);
    assert!(own.exists());
}

#[test]
fn f223_a_session_copy_made_during_the_autosave_is_not_removed_by_it() {
    let g = generated_project();
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&auto_fs));
    rig.rig.open(&g.project);
    change(&mut rig.rig, "changed");
    let stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    rig.tick_without_waiting(s(60));
    stop.wait_arrived();
    // 自動保存が書いた場所はプロジェクト。 その後に、読む場所がセッションになる
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    drop(place_bytes(&mut rig.rig, &l1_wav()));
    let own = source_in(&rig.folder(), &l1_wav());
    assert_eq!(place_of(&rig.rig, &g.hash), own);

    stop.release();
    rig.settle();

    assert!(own.exists());
}

#[test]
fn f223_a_source_added_after_the_autosave_started_is_kept() {
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&auto_fs));
    rig.rig.add_track(&[0.25]);
    let stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    rig.tick_without_waiting(s(60));
    stop.wait_arrived();
    // この自動保存は、この音源を参照しない
    add_generated(&mut rig.rig, &l1_wav());

    stop.release();
    rig.settle();

    assert_eq!(rig.count(), 1);
    assert!(source_in(&rig.folder(), &l1_wav()).exists());
}

#[test]
fn f223_t10_a_session_file_the_autosave_references_is_kept() {
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::with_fs(Arc::clone(&auto_fs));
    add_generated(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());
    let stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    rig.tick_without_waiting(s(60));
    stop.wait_arrived();
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.25]);

    stop.release();
    rig.settle();

    assert!(own.exists());
}

#[test]
fn f223_t9_a_source_dropped_after_the_autosave_survives_a_crash_right_after_the_save() {
    for in_project in [false, true] {
        let mut rig = AutosaveRig::new();
        let project = rig.rig.dir("m.voxproj");
        let hash = add_generated(&mut rig.rig, &l1_wav());
        if in_project {
            rig.rig.save(&project);
            change(&mut rig.rig, "changed");
        }
        rig.tick_at(s(60));
        assert_eq!(rig.count(), 1);
        let own = source_in(&rig.folder(), &l1_wav());
        assert_eq!(own.exists(), !in_project, "{in_project}");
        while rig.rig.session.undo() {}
        rig.rig.add_track(&[0.25]);

        rig.rig.save(&project);

        let mut app = crashed_copy(&rig.folder());
        recover_only(&mut app);
        assert_eq!(
            app.session().registry().missing(&hash),
            None,
            "{in_project}"
        );
        assert_eq!(sound(&mut app.rig.rig), L1_SAMPLES, "{in_project}");
    }
}

#[test]
fn f223_a_source_of_a_held_addition_is_kept_by_an_autosave_during_the_drag() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25]);
    let accepted = place_bytes(&mut rig.rig, &l1_wav());
    let hash = accepted.source.hash;
    let own = source_in(&rig.folder(), &l1_wav());
    assert!(rig.rig.session.begin_transaction());
    assert!(!rig.rig.session.apply(addition(hash)), "追加は保留する");
    drop(accepted);
    // ドラッグの最中に、同じ内容の読み込みが終わる
    let user = rig.rig.tmp.write("u.wav", &l1_wav());
    load_and_wait(&mut rig.rig.session, TrackRole::CoverVocal, &user);
    let junk = put(&own_sources(&mut rig), &junk_first());

    rig.tick_at(s(60));

    assert!(!junk.exists(), "掃除は動いた");
    assert!(own.exists());
    rig.rig.session.commit_transaction();
    assert_eq!(rig.rig.track_count(), 3);
}

#[test]
fn f223_a_result_accepted_and_added_while_the_session_is_cleaned_is_kept() {
    let fs = ScriptFs::new();
    let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
    rig.rig.add_track(&[0.25]);
    let intake = intake_of(&rig.rig.session);
    let wav = rig.rig.tmp.write("sep.wav", &l1_wav());
    let result = place(&mut rig.rig.session, &intake, &wav);
    put(&own_sources(&mut rig), &junk_first());
    let stop = fs.stop(Op::RemoveFile, &junk_first());
    rig.tick_without_waiting(s(60));
    finish_autosave(&mut rig);
    stop.wait_arrived();

    let accepted = accept(&mut rig.rig.session, result);
    let hash = accepted.source.hash;
    add_track(&mut rig.rig.session, hash);
    drop(accepted);
    stop.release();
    wait_cleanups(&mut rig.rig.session);

    assert!(source_in(&rig.folder(), &l1_wav()).exists());
}

/// 版を持つが、トラックはない状態にする (自動保存の契機になり、後で加える音源だけが鳴る)。
fn make_empty_and_changed(rig: &mut Rig) {
    rig.add_track(&[0.25]);
    let track = rig.session.document().tracks()[0].id;
    assert!(rig.session.apply(Command::RemoveTrack { track }));
}

#[test]
fn f223_a_result_held_when_the_session_cleanup_starts_is_kept_after_it_is_added() {
    for accept_first in [true, false] {
        let fs = ScriptFs::new();
        let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
        let project = rig.rig.dir("m.voxproj");
        make_empty_and_changed(&mut rig.rig);
        let intake = intake_of(&rig.rig.session);
        let wav = rig.rig.tmp.write("sep.wav", &l1_wav());
        let result = place(&mut rig.rig.session, &intake, &wav);
        let (accepted, waiting) = if accept_first {
            (Some(accept(&mut rig.rig.session, result)), None)
        } else {
            (None, Some(result))
        };
        put(&own_sources(&mut rig), &junk_first());
        let stop = fs.stop(Op::RemoveFile, &junk_first());
        rig.tick_without_waiting(s(60));
        finish_autosave(&mut rig);
        stop.wait_arrived();

        let accepted = accepted
            .or_else(|| waiting.map(|result| accept(&mut rig.rig.session, result)))
            .unwrap();
        let hash = accepted.source.hash;
        add_track(&mut rig.rig.session, hash);
        drop(accepted);
        stop.release();
        wait_cleanups(&mut rig.rig.session);

        assert!(
            source_in(&rig.folder(), &l1_wav()).exists(),
            "{accept_first}"
        );
        rig.rig.save(&project);
        assert_reopens_with_the_sound(&project, &hash);
    }
}

#[test]
fn f223_a_result_held_when_the_project_cleanup_starts_is_kept_after_it_is_added() {
    for accept_first in [true, false] {
        let fs = ScriptFs::new();
        let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
        let project = rig.rig.dir("m.voxproj");
        add_generated(&mut rig.rig, &l1_wav());
        rig.rig.save(&project);
        let file = source_in(&project, &l1_wav());
        // どの版も使わない状態にしてから、同じ内容の結果を受け取る (今あるファイルを使う)
        assert!(rig.rig.session.undo());
        make_empty_and_changed(&mut rig.rig);
        let intake = intake_of(&rig.rig.session);
        let wav = rig.rig.tmp.write("sep.wav", &l1_wav());
        let result = place(&mut rig.rig.session, &intake, &wav);
        let (accepted, waiting) = if accept_first {
            (Some(accept(&mut rig.rig.session, result)), None)
        } else {
            (None, Some(result))
        };
        put(&project.join("sources"), &junk_first());
        let stop = fs.stop(Op::RemoveFile, &junk_first());
        rig.rig.start_save(&project, false);
        finish_save(&mut rig.rig);
        stop.wait_arrived();

        let accepted = accepted
            .or_else(|| waiting.map(|result| accept(&mut rig.rig.session, result)))
            .unwrap();
        assert_eq!(accepted.source.path, file);
        let hash = accepted.source.hash;
        add_track(&mut rig.rig.session, hash);
        drop(accepted);
        stop.release();
        wait_cleanups(&mut rig.rig.session);

        assert!(file.exists(), "{accept_first}");
        rig.rig.save(&project);
        assert_reopens_with_the_sound(&project, &hash);
    }
}

#[test]
fn f223_a_waiting_session_cleanup_keeps_what_the_autosave_being_written_references() {
    let fs = ScriptFs::new();
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = autosaving(&fs, &auto_fs);
    make_empty_and_changed(&mut rig.rig);
    let accepted = place_bytes(&mut rig.rig, &l1_wav());
    let hash = accepted.source.hash;
    let own = source_in(&rig.folder(), &l1_wav());
    // 1 つ目の掃除は、この音源を調べた後に止める
    put(&own_sources(&mut rig), &junk_last());
    let cleanup = fs.stop(Op::RemoveFile, &junk_last());
    rig.tick_without_waiting(s(60));
    finish_autosave(&mut rig);
    cleanup.wait_arrived();
    // 掃除の最中の自動保存の成功で、次の掃除が待つ。 その自動保存は、この音源を参照しない
    make_empty_and_changed(&mut rig.rig);
    rig.tick_without_waiting(s(120));
    finish_autosave(&mut rig);
    add_track(&mut rig.rig.session, hash);
    drop(accepted);
    // 次の自動保存は、この音源を参照する。 書いている途中で、版から外す
    let autosave = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    rig.tick_without_waiting(s(180));
    autosave.wait_arrived();
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.5]);
    let junk = put(&own_sources(&mut rig), &junk_first());

    cleanup.release();
    // 1 回目で 1 つ目の掃除が終わり、2 回目の始めの `poll` で待っていた掃除が始まる
    for _ in 0..2 {
        poll_while(&mut rig.rig.session, "掃除が終わらない", |session| {
            session.source_cleanup_running()
        });
    }

    assert!(!junk.exists(), "待っていた掃除は動いた");
    assert!(own.exists());
    autosave.release();
    rig.settle();
    assert_eq!(rig.count(), 3);
    let mut app = crashed_copy(&rig.folder());
    recover_only(&mut app);
    assert_eq!(app.session().registry().missing(&hash), None);
    assert_eq!(sound(&mut app.rig.rig), L1_SAMPLES);
}

#[test]
fn f223_a_session_file_loaded_while_the_session_is_cleaned_is_kept() {
    let fs = ScriptFs::new();
    let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
    rig.rig.add_track(&[0.25]);
    drop(place_bytes(&mut rig.rig, &l1_wav()));
    let own = source_in(&rig.folder(), &l1_wav());
    put(&own_sources(&mut rig), &junk_first());
    let stop = fs.stop(Op::RemoveFile, &junk_first());
    rig.tick_without_waiting(s(60));
    finish_autosave(&mut rig);
    stop.wait_arrived();

    load_and_wait(&mut rig.rig.session, TrackRole::CoverVocal, &own);
    stop.release();
    wait_cleanups(&mut rig.rig.session);

    assert_eq!(rig.rig.track_count(), 2);
    assert!(own.exists());
}

#[test]
fn f223_t14_a_source_removed_by_the_cleanup_is_placed_again_and_saved() {
    let mut rig = AutosaveRig::new();
    let project = rig.rig.dir("m.voxproj");
    let hash = add_generated(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.25]);
    rig.tick_at(s(60));
    assert!(!own.exists(), "掃除で消える");
    let relinks = rig.rig.session.relink_count_for_test();

    let accepted = place_bytes(&mut rig.rig, &l1_wav());

    assert_eq!(accepted.source.path, own);
    assert_eq!(accepted.source.generated, Some(generated_mark()));
    assert!(own.exists());
    assert_eq!(rig.rig.session.relink_count_for_test(), relinks + 1);
    while rig.rig.session.undo() {}
    add_track(&mut rig.rig.session, hash);
    rig.rig.save(&project);
    assert_reopens_with_the_sound(&project, &hash);
}

#[test]
fn f223_t14_the_saved_result_placed_again_opens_with_the_sound() {
    let mut rig = AutosaveRig::new();
    let project = rig.rig.dir("m.voxproj");
    add_generated(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());
    while rig.rig.session.undo() {}
    assert!(rig.rig.session.new_project());
    rig.rig.add_track(&[0.25]);
    rig.tick_at(s(60));
    assert!(!own.exists(), "掃除で消える");
    assert!(rig.rig.session.new_project());

    let hash = add_generated(&mut rig.rig, &l1_wav());
    rig.rig.save(&project);

    assert_reopens_with_the_sound(&project, &hash);
}

#[test]
fn f223_t16_separation_files_survive_every_cleanup_until_they_are_returned() {
    let mut rig = AutosaveRig::new();
    let first = rig.rig.dir("first.voxproj");
    let second = rig.rig.dir("second.voxproj");
    let intake = intake_of(&rig.rig.session);
    assert!(intake.create_folder().is_ok());
    let input = intake.separation_file();
    let output = intake.separation_file();
    let files = [input.path().to_path_buf(), output.path().to_path_buf()];
    for file in &files {
        std::fs::write(file, b"x").unwrap();
    }
    // 番号は 1 から振るので、0 はどのテストも登録しない
    let unregistered = put(&own_sources(&mut rig), "separation-0.wav");
    let kept = |step: &str| {
        for file in &files {
            assert!(file.exists(), "{step}: {}", file.display());
        }
    };

    rig.rig.add_track(&[0.25]);
    rig.tick_at(s(60));
    kept("自動保存");
    assert!(!unregistered.exists(), "登録していないものは消える");

    rig.rig.save(&first);
    change(&mut rig.rig, "a");
    rig.tick_at(s(120));
    kept("保存");

    rig.rig.save(&second);
    change(&mut rig.rig, "b");
    rig.tick_at(s(180));
    kept("名前を付けて保存");

    assert!(rig.rig.session.new_project());
    rig.rig.add_track(&[0.5]);
    rig.tick_at(s(240));
    kept("新規");

    rig.rig.open(&first);
    change(&mut rig.rig, "c");
    rig.tick_at(s(300));
    kept("開く");
    assert_eq!(rig.count(), 5);

    drop(input);
    drop(output);
    kept("返した直後");
    change(&mut rig.rig, "d");
    rig.tick_at(s(360));
    for file in &files {
        assert!(!file.exists(), "返した後: {}", file.display());
    }
}

#[test]
fn f223_a_source_of_the_previous_project_is_removed_after_new_and_an_autosave() {
    let mut rig = AutosaveRig::new();
    add_generated(&mut rig.rig, &l1_wav());
    let own = source_in(&rig.folder(), &l1_wav());
    rig.tick_at(s(60));
    assert!(rig.rig.session.new_project());
    rig.rig.add_track(&[0.25]);
    assert!(own.exists(), "次の自動保存までは残る");

    rig.tick_at(s(120));

    assert_eq!(rig.count(), 2);
    assert!(!own.exists());
}

#[test]
fn f223_the_sources_of_the_saved_project_survive_a_new_project_while_it_is_cleaned() {
    let fs = ScriptFs::new();
    let g = generated_project();
    let mut rig = rig_with(&fs);
    rig.open(&g.project);
    put(&g.project.join("sources"), &junk_first());
    let cleanup = fs.stop(Op::RemoveFile, &junk_first());
    rig.start_save(&g.project, false);
    assert_eq!(finish_save(&mut rig), vec![saved(&g.project)]);
    cleanup.wait_arrived();

    assert!(rig.session.new_project());
    cleanup.release();
    wait_cleanups(&mut rig.session);

    assert!(source_in(&g.project, &l1_wav()).exists());
    assert_reopens_with_the_sound(&g.project, &g.hash);
}

// ---- 掃除のスレッド ----

#[test]
fn f223_the_next_cleanup_is_not_taken_while_one_is_running() {
    let tmp = TempDir::new("cleanup-thread");
    let folder = tmp.path().join("sources");
    put(&folder, &junk_first());
    let fs = ScriptFs::new();
    let stop = fs.stop(Op::RemoveFile, &junk_first());
    let mut thread = CleanupThread::<u32>::default();
    thread.wanted = Some(1);
    assert_eq!(thread.take_wanted(), Some(1));
    thread.start(SourceCleanup {
        folder: folder.clone(),
        lock: folder.clone(),
        kept: HashSet::new(),
        separation_files: false,
        holds: SourceHolds::default(),
        places: RegisteredPlaces::default(),
        files_in_use: FilesInUse::default(),
        fs,
    });
    stop.wait_arrived();

    thread.wanted = Some(2);
    thread.wanted = Some(3);

    assert_eq!(thread.take_wanted(), None, "動いている間は始めない");
    stop.release();
    thread.wait();
    assert_eq!(thread.take_wanted(), Some(3), "後の依頼で 1 回だけ");
    assert_eq!(thread.take_wanted(), None);
}

#[test]
fn f223_autosaves_during_a_cleanup_are_followed_by_one_more_cleanup() {
    let fs = ScriptFs::new();
    let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
    rig.rig.add_track(&[0.25]);
    put(&own_sources(&mut rig), &junk_first());
    put(&own_sources(&mut rig), &junk_last());
    let stop = fs.stop(Op::RemoveFile, &junk_first());
    fs.fail(
        Op::RemoveFile,
        &junk_last(),
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    rig.tick_without_waiting(s(60));
    finish_autosave(&mut rig);
    stop.wait_arrived();
    assert!(rig.rig.session.source_cleanup_running());

    for (at, name) in [(120, "a"), (180, "b")] {
        change(&mut rig.rig, name);
        rig.tick_without_waiting(s(at));
        finish_autosave(&mut rig);
    }
    assert_eq!(rig.count(), 3);
    assert!(rig.rig.session.source_cleanup_running());
    assert_eq!(fs.count(Op::RemoveFile, &junk_last()), 0);

    stop.release();
    wait_cleanups(&mut rig.rig.session);

    assert_eq!(fs.count(Op::RemoveFile, &junk_last()), 2);
    assert!(!rig.rig.session.source_cleanup_running());
}

#[test]
fn f223_the_shutdown_waits_for_the_cleanup_of_the_session() {
    let fs = ScriptFs::new();
    let mut rig = autosaving(&fs, &ScriptAutosaveFs::new());
    rig.rig.add_track(&[0.25]);
    put(&own_sources(&mut rig), &junk_first());
    let stop = fs.stop(Op::RemoveFile, &junk_first());
    rig.tick_without_waiting(s(60));
    finish_autosave(&mut rig);
    stop.wait_arrived();

    std::thread::scope(|scope| {
        scope.spawn(|| stop.release());
        rig.session().shutdown_autosave();
    });

    assert!(rig.rig.session.source_cleanups_idle_for_test());
    assert_eq!(entries(&rig.root), Vec::<String>::new());
}

#[test]
fn f223_no_cleanup_starts_after_the_shutdown_began() {
    let fs = ScriptFs::new();
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = autosaving(&fs, &auto_fs);
    rig.rig.add_track(&[0.25]);
    let junk = put(&own_sources(&mut rig), &junk_first());
    let stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    rig.tick_without_waiting(s(60));
    stop.wait_arrived();

    rig.session().begin_shutdown_autosave();
    stop.release();
    finish_autosave(&mut rig);
    wait_cleanups(&mut rig.rig.session);

    assert_eq!(rig.count(), 1);
    assert_eq!(fs.count(Op::RemoveFile, &junk_first()), 0);
    assert!(junk.exists());
}

// ---- 復旧 ----

/// 中に置く音源を持つプロジェクトを開いて自動保存した、残ったセッション 1 つを持つアプリ。
fn recovering_app(
    auto_fs: Arc<ScriptAutosaveFs>,
) -> (crate::project_sources_tests::Generated, App) {
    let g = generated_project();
    let mut rig = AutosaveRig::new();
    rig.rig.open(&g.project);
    change(&mut rig.rig, "changed");
    rig.tick_at(s(60));
    let mut writer = Writer::from_rig(rig);
    let base = TempDir::new("cleanup-recovery");
    writer.leftover(
        &base.path().join("autosave"),
        "1000-42",
        1000,
        Some(&g.project),
    );
    let app = App::start_with(base, vec![writer], auto_fs, Default::default());
    (g, app)
}

#[test]
fn f223_the_sources_of_the_recovered_session_are_kept_in_the_project_before_an_autosave() {
    let auto_fs = ScriptAutosaveFs::new();
    // 強制の自動保存は失敗するので、成功した自動保存は元のセッションのものだけ
    auto_fs.fail(AutosaveOp::WriteFile, "history.bin.tmp");
    let (g, mut app) = recovering_app(auto_fs);
    recover_only(&mut app);
    assert_eq!(app.rig.count(), 0);
    while app.session().undo() {}
    assert_eq!(app.rig.rig.track_count(), 0);
    app.rig.rig.add_track(&[0.25]);

    assert_eq!(app.rig.rig.save(&g.project), vec![saved(&g.project)]);

    assert!(source_in(&g.project, &l1_wav()).exists());
}

#[test]
fn f223_an_autosave_being_written_at_the_recovery_does_not_drop_the_sources_of_the_original() {
    let auto_fs = ScriptAutosaveFs::new();
    let (g, mut app) = recovering_app(Arc::clone(&auto_fs));
    // 差し替える前の内容の、ふつうの自動保存の書き込みを止める
    app.rig.rig.add_track(&[0.5]);
    let normal = auto_fs.stop(AutosaveOp::SyncFile, "history.bin.tmp");
    app.rig.tick_without_waiting(s(60));
    normal.wait_arrived();
    let leftover = app.only();
    app.recover(&leftover);
    app.poll_until("復旧で開けない", |session| !session.is_opening());
    // 強制の自動保存は、次の書き込みで止める (止まっている自動保存は、この操作を過ぎている)
    let forced = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    // 強制の自動保存を始める前に、元のセッションの音源を使う版をなくす
    while app.session().undo() {}
    app.rig.rig.add_track(&[0.25]);
    normal.release();
    app.poll_until("強制の自動保存が始まらない", |session| {
        session.autosave_count() == 1 && session.autosave_in_flight()
    });
    forced.wait_arrived();
    let junk = put(&g.project.join("sources"), &junk_first());

    app.rig.rig.start_save(&g.project, false);
    finish_save(&mut app.rig.rig);
    poll_while(
        &mut app.rig.rig.session,
        "掃除が終わらない",
        |session| session.project_cleanup_running_for_test(),
    );

    assert!(!junk.exists(), "掃除は動いた");
    assert!(source_in(&g.project, &l1_wav()).exists());
    {
        // ここで異常終了すると、元のセッションをもう一度復旧する
        let mut again = crashed_copy(&leftover.folder);
        recover_only(&mut again);
        assert_eq!(again.session().registry().missing(&g.hash), None);
        assert_eq!(sound(&mut again.rig.rig), L1_SAMPLES);
    }
    forced.release();
    app.settle();
    assert_eq!(app.rig.count(), 2);
    app.rig.rig.save(&g.project);
    assert!(
        !source_in(&g.project, &l1_wav()).exists(),
        "強制の自動保存の後"
    );
}

#[test]
fn f223_the_session_is_cleaned_after_the_forced_autosave_of_a_recovery() {
    let (_g, mut app) = recovering_app(ScriptAutosaveFs::new());
    let junk = put(&app.rig.folder().join("sources"), &junk_first());

    recover_only(&mut app);

    assert_eq!(app.rig.count(), 1);
    assert!(!junk.exists());
}
