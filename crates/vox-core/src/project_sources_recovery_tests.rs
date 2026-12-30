//! 中に置く音源 (f223) の、自動保存と復旧のテスト。 残ったセッションの作り方は `recovery_tests` と同じ。
//! 同期は `StopHandle` と `poll` で取り、時間では待たない。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::autosave::AutosaveStatus;
use crate::autosave_tests::{AutosaveRig, lock_is_free, s};
use crate::generated_intake::{PlaceError, PlacedSource};
use crate::generated_intake_tests::{
    accept, add_track, assert_reopens_with_the_sound, intake_of, place,
};
use crate::project_session::{is_folder_locked, lock_folder};
use crate::project_sources_tests::{
    Generated, corrupted, file_name, generated_project, generated_project_with, place_of,
    put_source, relink, rig_with, sound, source_in,
};
use crate::project_tests::{FailingDecoder, Rig, RigOptions, saved, write_generated_mark};
use crate::recovery_tests::{App, Writer, recovered, recovery_events};
use crate::test_doubles::autosave_fs::{Op as AutosaveOp, ScriptAutosaveFs};
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_doubles::stop::StopHandle;
use crate::test_support::{Capture, L1_SAMPLES, TempDir, WAIT_LIMIT, l1_wav, load_and_wait};
use crate::{Command, MissingKind, SessionEvent, TrackId, TrackRole};
use vox_model::SourceHash;
use vox_testkit::wav_f32;

// ---- 治具 ----

type PlaceResult = Result<PlacedSource, PlaceError>;

/// 写す途中の一時ファイルの名前。
fn tmp_name(bytes: &[u8]) -> String {
    format!("{}.tmp", file_name(bytes))
}

/// 名前を変える (自動保存の契機になる変更で、音は変わらない)。
fn change(rig: &mut Rig) {
    assert!(rig.session.apply(Command::SetName {
        track: TrackId(1),
        name: "changed".to_string(),
    }));
}

/// 中に置く音源を、参照切れの再リンクで別の場所 (`d`) から読んでいる、自動保存つきのセッション。
struct Relinked {
    g: Generated,
    fs: Arc<ScriptFs>,
    auto_fs: Arc<ScriptAutosaveFs>,
    rig: AutosaveRig,
    d: PathBuf,
}

fn relinked() -> Relinked {
    let g = generated_project();
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    let fs = ScriptFs::new();
    let auto_fs = ScriptAutosaveFs::new();
    let mut rig = AutosaveRig::start(rig_with(&fs), Arc::clone(&auto_fs), 0, "autosave");
    rig.rig.open(&g.project);
    let d = rig.rig.tmp.write("other/d.wav", &l1_wav());
    relink(&mut rig.rig, g.hash, &d);
    Relinked {
        g,
        fs,
        auto_fs,
        rig,
        d,
    }
}

/// 時刻を `ns` にして判定し、書き込みが終わるまで待って、その間の出来事を返す。
fn tick_collecting(rig: &mut AutosaveRig, ns: u64) -> Vec<SessionEvent> {
    rig.tick_without_waiting(ns);
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while rig.rig.session.autosave_in_flight() {
        events.extend(rig.rig.session.poll());
        assert!(Instant::now() < deadline, "自動保存の書き込みが終わらない");
        std::thread::yield_now();
    }
    events.extend(rig.rig.session.poll());
    events
}

/// `sources\` の下の `l1_wav` のファイルの状態。
#[derive(Debug, Clone, Copy)]
enum State {
    Absent,
    Correct,
    Corrupt,
    Unreadable,
}

/// `dir\sources\` を `state` にする。 `Unreadable` は、`fs` で開くのを失敗させる。
fn arrange(dir: &Path, state: State, fs: &ScriptFs) {
    let place = source_in(dir, &l1_wav());
    match state {
        State::Absent => {
            if place.exists() {
                std::fs::remove_file(&place).unwrap();
            }
        }
        State::Correct => put_source(dir, &l1_wav()),
        State::Corrupt => {
            put_source(dir, &l1_wav());
            std::fs::write(&place, corrupted()).unwrap();
        }
        State::Unreadable => {
            put_source(dir, &l1_wav());
            fs.fail(
                Op::OpenRead,
                place.to_str().unwrap(),
                io::ErrorKind::PermissionDenied,
                u64::MAX,
            );
        }
    }
}

/// 中に置く音源を持つプロジェクトを開いて自動保存した、残ったセッション 1 つ。
struct Prepared {
    g: Generated,
    writer: Writer,
    /// 残ったセッションを置く自動保存のフォルダの親。
    base: TempDir,
    /// 残ったセッションのフォルダ。
    origin: PathBuf,
}

/// `writer_rig` を自動保存して、残ったセッションにする。
fn leave_behind(g: Generated, writer_rig: AutosaveRig) -> Prepared {
    let mut writer = Writer::from_rig(writer_rig);
    let base = TempDir::new("sources-recovery");
    let origin = writer.leftover(
        &base.path().join("autosave"),
        "1000-42",
        1000,
        Some(&g.project),
    );
    Prepared {
        g,
        writer,
        base,
        origin,
    }
}

/// 残ったセッションの `sources\` を `session`、プロジェクトの `sources\` を `project` にしたもの。
fn prepared(session: State, project: State, fs: &ScriptFs) -> Prepared {
    let g = generated_project();
    let mut rig = AutosaveRig::new();
    rig.rig.open(&g.project);
    change(&mut rig.rig);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let prepared = leave_behind(g, rig);
    arrange(&prepared.origin, session, fs);
    arrange(&prepared.g.project, project, fs);
    prepared
}

/// プロジェクトの側が壊れ、再リンクした場所から自動保存がセッションに写した、残ったセッション。
fn prepared_by_relink() -> Prepared {
    let g = generated_project();
    std::fs::write(source_in(&g.project, &l1_wav()), corrupted()).unwrap();
    let mut rig = AutosaveRig::new();
    rig.rig.open(&g.project);
    let d = rig.rig.tmp.write("other/d.wav", &l1_wav());
    relink(&mut rig.rig, g.hash, &d);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    std::fs::remove_file(&d).unwrap();
    leave_behind(g, rig)
}

/// `app` が復旧の直後に異常終了したものとして、そのセッションを残ったセッションにして起動した別のアプリ。
fn crashed_again(app: &mut App) -> App {
    crashed_copy(&app.rig.folder())
}

/// 自動保存のセッションのフォルダ `folder` を持つアプリが異常終了したものとして、起動した別のアプリ。
pub(crate) fn crashed_copy(folder: &Path) -> App {
    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            // `session.lock` は元のアプリが排他で開いている
            if entry.file_name() == "session.lock" {
                continue;
            }
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let base = TempDir::new("sources-recovery-again");
    let to = base.path().join("autosave").join("2000-42");
    copy_dir(folder, &to);
    std::fs::write(to.join("session.lock"), b"").unwrap();
    App::start(base, Vec::new())
}

fn app_with(base: TempDir, writer: Writer, fs: &Arc<ScriptFs>) -> App {
    App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    )
}

/// 元のセッションのフォルダが、復旧できる中身のまま残っていて、どのプロセスも開いていないか。
fn assert_origin_kept(origin: &Path, label: &str) {
    assert!(origin.join("project.json").exists(), "{label}");
    assert_eq!(
        std::fs::read(source_in(origin, &l1_wav())).ok(),
        Some(l1_wav()),
        "{label}"
    );
    assert!(lock_is_free(&origin.join("session.lock")), "{label}");
}

/// `app` の登録簿の `hash` の読む場所。
fn app_place_of(app: &App, hash: &SourceHash) -> PathBuf {
    place_of(&app.rig.rig, hash)
}

// ---- 自動保存 ----

#[test]
fn f223_t5_the_autosave_copies_a_source_read_from_elsewhere_once_and_stays_clean() {
    let Relinked {
        g, fs, mut rig, d, ..
    } = relinked();
    // 保存で 1 回だけ読めないので、読む場所は `d` のまま、未保存の変更はなくなる
    fs.fail(Op::OpenRead, "d.wav", io::ErrorKind::PermissionDenied, 1);
    rig.rig.save(&g.project);
    assert!(!rig.rig.session.is_dirty());
    assert_eq!(place_of(&rig.rig, &g.hash), d);

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 1);
    let copy = source_in(&rig.folder(), &l1_wav());
    assert_eq!(std::fs::read(&copy).ok(), Some(l1_wav()));
    assert_eq!(place_of(&rig.rig, &g.hash), copy);
    assert!(rig.rig.session.files_in_use().is_same_place(&copy, &[]));
    assert!(!rig.rig.session.is_dirty());
    assert_eq!(fs.count(Op::CreateNew, &tmp_name(&l1_wav())), 1);

    change(&mut rig.rig);
    rig.tick_at(s(120));

    assert_eq!(rig.count(), 2);
    assert_eq!(fs.count(Op::CreateNew, &tmp_name(&l1_wav())), 1);
}

#[test]
fn f223_the_autosave_does_not_copy_a_source_read_from_the_saved_project() {
    let g = generated_project();
    let fs = ScriptFs::new();
    let mut rig = AutosaveRig::start(rig_with(&fs), ScriptAutosaveFs::new(), 0, "autosave");
    rig.rig.open(&g.project);
    change(&mut rig.rig);

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 1);
    assert_eq!(fs.count(Op::CreateNew, &tmp_name(&l1_wav())), 0);
    assert!(!rig.folder().join("sources").exists());
    assert_eq!(
        place_of(&rig.rig, &g.hash),
        source_in(&g.project, &l1_wav())
    );
}

#[test]
fn f223_a_place_that_changed_during_the_autosave_is_not_replaced() {
    let Relinked {
        g, fs, mut rig, d, ..
    } = relinked();
    let stop = fs.stop(Op::CreateNew, &tmp_name(&l1_wav()));
    let other = rig.rig.dir("other.wav");

    rig.tick_without_waiting(s(60));
    stop.wait_arrived();
    let sources = rig.folder().join("sources");
    let locked = is_folder_locked(&sources);
    let replaced = rig
        .rig
        .session
        .registry_mut_for_test()
        .set_place(&g.hash, &d, other.clone());
    stop.release();
    rig.settle();

    assert!(locked, "写しの間は `sources\\` の排他を持つ");
    assert!(!is_folder_locked(&sources));
    assert!(replaced, "読む場所を替えられる");
    assert_eq!(rig.count(), 1);
    assert_eq!(
        std::fs::read(source_in(&rig.folder(), &l1_wav())).ok(),
        Some(l1_wav())
    );
    assert_eq!(place_of(&rig.rig, &g.hash), other);
}

#[test]
fn f223_a_source_loaded_without_a_mark_during_the_autosave_is_not_moved_into_the_session() {
    let Relinked {
        g, fs, mut rig, d, ..
    } = relinked();
    let stop = fs.stop(Op::CreateNew, &tmp_name(&l1_wav()));

    rig.tick_without_waiting(s(60));
    stop.wait_arrived();
    assert!(rig.rig.session.new_project());
    load_and_wait(&mut rig.rig.session, TrackRole::CoverVocal, &d);
    stop.release();
    rig.settle();

    assert_eq!(place_of(&rig.rig, &g.hash), d);
}

#[test]
fn f223_a_source_the_autosave_cannot_copy_does_not_fail_it_and_the_others_are_copied() {
    for op in [Op::OpenRead, Op::CreateNew] {
        let g = generated_project_with(true);
        let second_wav = wav_f32(1, 48000, &[0.25]);
        let second = g.writer.session.document().tracks()[1].source;
        write_generated_mark(&g.project, &second);
        std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
        let fs = ScriptFs::new();
        let mut rig = AutosaveRig::start(rig_with(&fs), ScriptAutosaveFs::new(), 0, "autosave");
        rig.rig.open(&g.project);
        let d1 = rig.rig.tmp.write("other/d1.wav", &l1_wav());
        let d2 = rig.rig.tmp.write("other/d2.wav", &second_wav);
        relink(&mut rig.rig, g.hash, &d1);
        relink(&mut rig.rig, second, &d2);
        let failing = match op {
            Op::OpenRead => "d1.wav".to_string(),
            _ => tmp_name(&l1_wav()),
        };
        fs.fail(op, &failing, io::ErrorKind::PermissionDenied, u64::MAX);

        let events = tick_collecting(&mut rig, s(60));

        assert_eq!(events, Vec::new(), "{op:?}");
        assert_eq!(rig.rig.session.autosave_status(), AutosaveStatus::Ok);
        assert_eq!(rig.count(), 1, "{op:?}");
        assert_eq!(place_of(&rig.rig, &g.hash), d1, "{op:?}");
        assert_eq!(
            place_of(&rig.rig, &second),
            source_in(&rig.folder(), &second_wav),
            "{op:?}"
        );
    }
}

#[test]
fn f223_a_copied_source_is_read_from_the_session_even_when_the_autosave_files_fail() {
    let Relinked {
        g,
        auto_fs,
        mut rig,
        ..
    } = relinked();
    auto_fs.fail(AutosaveOp::WriteFile, "history.bin.tmp");

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 0);
    assert!(matches!(
        rig.rig.session.autosave_status(),
        AutosaveStatus::WriteFailed { .. }
    ));
    assert_eq!(
        place_of(&rig.rig, &g.hash),
        source_in(&rig.folder(), &l1_wav())
    );
}

// ---- 復旧 ----

#[test]
fn f223_t9_a_recovery_opens_with_the_same_sound_and_so_does_a_second_one() {
    use State::{Absent, Correct, Corrupt};

    /// 復旧の後の読む場所。
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Place {
        NewSession,
        Project,
    }

    let cases = [
        ("a", Some((Correct, Absent)), Place::NewSession),
        ("b", Some((Absent, Correct)), Place::Project),
        ("c", Some((Correct, Corrupt)), Place::NewSession),
        ("d", Some((Corrupt, Correct)), Place::Project),
        ("e", None, Place::NewSession),
    ];
    for (label, states, expected) in cases {
        let fs = ScriptFs::new();
        let Prepared {
            g,
            writer,
            base,
            origin,
        } = match states {
            Some((session, project)) => prepared(session, project, &fs),
            None => prepared_by_relink(),
        };
        let project_file = source_in(&g.project, &l1_wav());
        let project_before = std::fs::read(&project_file).ok();
        let mut app = app_with(base, writer, &fs);
        let leftover = app.only();

        app.recover(&leftover);
        let events = app.settle();

        assert_eq!(
            recovery_events(&events),
            vec![recovered(Some(&g.project))],
            "{label}"
        );
        assert_eq!(app.session().registry().missing(&g.hash), None, "{label}");
        assert_eq!(sound(&mut app.rig.rig), L1_SAMPLES, "{label}");
        assert!(!origin.exists(), "{label}");
        let own = app.rig.folder();
        match expected {
            Place::NewSession => {
                let copy = source_in(&own, &l1_wav());
                assert_eq!(std::fs::read(&copy).ok(), Some(l1_wav()), "{label}");
                assert_eq!(app_place_of(&app, &g.hash), copy, "{label}");
            }
            Place::Project => {
                assert!(!own.join("sources").exists(), "{label}");
                assert_eq!(app_place_of(&app, &g.hash), project_file, "{label}");
            }
        }
        assert_eq!(std::fs::read(&project_file).ok(), project_before, "{label}");

        let mut again = crashed_again(&mut app);
        let leftover = again.only();
        again.recover(&leftover);
        again.settle();

        assert_eq!(again.session().registry().missing(&g.hash), None, "{label}");
        assert_eq!(sound(&mut again.rig.rig), L1_SAMPLES, "{label}");
    }
}

#[test]
fn f223_the_original_session_is_kept_only_when_its_own_file_could_not_be_read() {
    use State::{Absent, Correct, Corrupt, Unreadable};

    let cases = [
        (Unreadable, Absent, true),
        (Unreadable, Corrupt, true),
        (Unreadable, Correct, false),
        (Corrupt, Unreadable, false),
        (Absent, Unreadable, false),
        (Corrupt, Absent, false),
        (Absent, Absent, false),
    ];
    for (session, project, kept) in cases {
        let label = format!("{session:?} {project:?}");
        let fs = ScriptFs::new();
        let Prepared {
            g: _g,
            writer,
            base,
            origin,
        } = prepared(session, project, &fs);
        let mut app = app_with(base, writer, &fs);
        let leftover = app.only();

        app.recover(&leftover);
        app.settle();

        assert_eq!(app.rig.count(), 1, "{label}");
        assert_eq!(origin.join("project.json").exists(), kept, "{label}");
        assert_eq!(source_in(&origin, &l1_wav()).exists(), kept, "{label}");
    }
}

/// 強制の自動保存の書き込みの最中の終わり方。
#[derive(Debug, Clone, Copy)]
enum Closing {
    /// 書き込みが終わって `poll` が結果を受け取る。
    Settled,
    /// 終了の手順で、書き込みが終わるまで `poll` してから 2 段目を呼ぶ。
    PolledThenShutdown,
    /// 書き込みの最中に `shutdown_autosave` を呼ぶ。
    ShutdownDuringWrite,
}

const CLOSINGS: [Closing; 3] = [
    Closing::Settled,
    Closing::PolledThenShutdown,
    Closing::ShutdownDuringWrite,
];

/// 復旧を始めて、強制の自動保存の書き込みを止めたところから、`closing` で終える。
fn finish_recovery(app: &mut App, write_stop: &Arc<StopHandle>, closing: Closing) {
    let leftover = app.only();
    app.recover(&leftover);
    app.poll_until("強制の自動保存が始まらない", |session| {
        session.autosave_in_flight()
    });
    write_stop.wait_arrived();
    match closing {
        Closing::Settled => {
            write_stop.release();
            app.settle();
        }
        Closing::PolledThenShutdown => {
            app.session().cancel_all_and_wait();
            app.session().begin_shutdown_autosave();
            write_stop.release();
            app.poll_until("強制の書き込みが終わらない", |session| {
                !session.autosave_in_flight()
            });
            app.session().shutdown_autosave();
        }
        Closing::ShutdownDuringWrite => {
            std::thread::scope(|scope| {
                scope.spawn(|| write_stop.release());
                app.session().shutdown_autosave();
            });
        }
    }
}

#[test]
fn f223_the_original_session_is_kept_when_its_source_cannot_be_copied() {
    for closing in CLOSINGS {
        let label = format!("{closing:?}");
        let fs = ScriptFs::new();
        let Prepared {
            g,
            writer,
            base,
            origin,
        } = prepared(State::Correct, State::Absent, &fs);
        fs.fail(
            Op::CreateNew,
            &tmp_name(&l1_wav()),
            io::ErrorKind::PermissionDenied,
            u64::MAX,
        );
        let auto_fs = ScriptAutosaveFs::new();
        let write_stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
        let mut app = App::start_with(
            base,
            vec![writer],
            auto_fs,
            RigOptions {
                fs: Some(fs.clone()),
                ..RigOptions::default()
            },
        );

        finish_recovery(&mut app, &write_stop, closing);

        assert_eq!(app.rig.count(), 1, "{label}");
        assert_eq!(app.session().autosave_status(), AutosaveStatus::Ok);
        assert_eq!(
            app_place_of(&app, &g.hash),
            source_in(&origin, &l1_wav()),
            "{label}"
        );
        assert!(!app.session().recovery_in_progress(), "{label}");
        assert_origin_kept(&origin, &label);
    }
}

#[test]
fn f223_the_original_session_is_kept_when_its_source_cannot_be_prepared() {
    for closing in CLOSINGS {
        let label = format!("{closing:?}");
        let fs = ScriptFs::new();
        let Prepared {
            g,
            writer,
            base,
            origin,
        } = prepared(State::Correct, State::Absent, &fs);
        let auto_fs = ScriptAutosaveFs::new();
        let write_stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
        let mut app = App::start_with(
            base,
            vec![writer],
            auto_fs,
            RigOptions {
                decoder: Some(Arc::new(FailingDecoder)),
                ..RigOptions::default()
            },
        );

        finish_recovery(&mut app, &write_stop, closing);

        assert_eq!(app.rig.count(), 1, "{label}");
        assert_eq!(
            app.session().registry().missing(&g.hash),
            Some(&MissingKind::Unreadable {
                path: source_in(&origin, &l1_wav())
            }),
            "{label}"
        );
        assert_origin_kept(&origin, &label);
    }
}

// ---- 復旧の直後の保存 ----

/// 復旧して、強制の自動保存の書き込みと、その後に始めた保存の `sources\` への写しを止めた状態。 保存は、元の
/// セッションのファイルを開く前で止まる。
struct SavingAfterRecovery {
    app: App,
    g: Generated,
    origin: PathBuf,
    out: PathBuf,
    write_stop: Arc<StopHandle>,
    save_stop: Arc<StopHandle>,
}

fn saving_after_recovery() -> SavingAfterRecovery {
    let fs = ScriptFs::new();
    let Prepared {
        g,
        writer,
        base,
        origin,
    } = prepared(State::Correct, State::Absent, &fs);
    let auto_fs = ScriptAutosaveFs::new();
    let write_stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    let mut app = App::start_with(
        base,
        vec![writer],
        auto_fs,
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();
    app.recover(&leftover);
    app.poll_until("強制の自動保存が始まらない", |session| {
        session.autosave_in_flight()
    });
    write_stop.wait_arrived();
    // 強制の自動保存が元のファイルを写した後に、保存の読み取りを止める
    let save_stop = fs.stop(
        Op::OpenRead,
        source_in(&origin, &l1_wav()).to_str().unwrap(),
    );
    let out = app.rig.rig.dir("out.voxproj");
    app.rig.rig.start_save(&out, false);
    save_stop.wait_arrived();
    SavingAfterRecovery {
        app,
        g,
        origin,
        out,
        write_stop,
        save_stop,
    }
}

/// 強制の自動保存の書き込みを再開させて、結果を受け取る (保存は止まったまま)。
fn finish_forced_write(app: &mut App, write_stop: &Arc<StopHandle>) {
    write_stop.release();
    app.poll_until("強制の書き込みが終わらない", |session| {
        !session.autosave_in_flight()
    });
}

#[test]
fn f223_the_original_session_is_removed_only_after_the_save_in_progress() {
    let SavingAfterRecovery {
        mut app,
        g,
        origin,
        out,
        write_stop,
        save_stop,
    } = saving_after_recovery();

    finish_forced_write(&mut app, &write_stop);

    assert!(app.session().is_saving());
    assert!(!app.session().recovery_in_progress());
    assert!(!app.session().leftover_cleanup_running());
    assert!(origin.join("project.json").exists());
    assert!(source_in(&origin, &l1_wav()).exists());

    save_stop.release();
    let events = app.rig.rig.wait_save();
    app.settle();

    assert_eq!(events, vec![saved(&out)]);
    assert!(!origin.exists());
    assert_eq!(
        std::fs::read(source_in(&out, &l1_wav())).ok(),
        Some(l1_wav())
    );
    let own = app.rig.folder();
    assert_eq!(app_place_of(&app, &g.hash), source_in(&own, &l1_wav()));
}

#[test]
fn f223_shutting_down_the_autosave_during_the_save_keeps_the_original_session() {
    for during_write in [false, true] {
        let label = format!("{during_write}");
        let SavingAfterRecovery {
            mut app,
            g: _g,
            origin,
            out: _out,
            write_stop,
            save_stop,
        } = saving_after_recovery();
        if during_write {
            std::thread::scope(|scope| {
                scope.spawn(|| write_stop.release());
                app.session().shutdown_autosave();
            });
        } else {
            finish_forced_write(&mut app, &write_stop);
            app.session().shutdown_autosave();
        }

        assert!(app.session().is_saving(), "{label}");
        assert_origin_kept(&origin, &label);

        save_stop.release();
        app.session().cancel_all_and_wait();
    }
}

#[test]
fn f223_closing_after_the_save_removes_the_original_session_that_was_waiting() {
    let SavingAfterRecovery {
        mut app,
        g: _g,
        origin,
        out: _out,
        write_stop,
        save_stop,
    } = saving_after_recovery();
    finish_forced_write(&mut app, &write_stop);
    assert!(origin.exists());

    // 終了では、保存の終わりを待ってから、`poll` せずに 2 段目まで進む
    save_stop.release();
    app.session().cancel_all_and_wait();
    app.session().shutdown_autosave();

    assert!(!origin.exists());
}

// ---- 参照がなくなって移さなかった音源 ----

#[test]
fn f223_a_source_no_version_uses_is_moved_out_of_the_original_session() {
    // 版が [空, 別の音源を追加, 中に置く音源を追加] のプロジェクト
    let mut writer = Rig::new();
    writer.add_track(&[0.25]);
    let (original, _) = writer.add_file("a.wav", &l1_wav());
    let hash = writer.session.document().tracks()[1].source;
    writer.save(&writer.dir("m"));
    let project = writer.dir("m.voxproj");
    write_generated_mark(&project, &hash);
    put_source(&project, &l1_wav());
    std::fs::remove_file(&original).unwrap();
    let g = Generated {
        writer,
        project,
        hash,
    };
    let mut rig = AutosaveRig::new();
    rig.rig.open(&g.project);
    change(&mut rig.rig);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let Prepared {
        g,
        writer,
        base,
        origin,
    } = leave_behind(g, rig);
    let fs = ScriptFs::new();
    arrange(&origin, State::Correct, &fs);
    arrange(&g.project, State::Absent, &fs);
    let auto_fs = ScriptAutosaveFs::new();
    let write_stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    let mut app = App::start_with(
        base,
        vec![writer],
        auto_fs,
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    // 通常の自動保存の書き込みの最中にして、強制の自動保存を待たせる
    app.rig.rig.add_track(&[0.5]);
    app.rig.tick_without_waiting(s(60));
    write_stop.wait_arrived();
    let leftover = app.only();
    app.recover(&leftover);
    app.poll_until("復旧で開けない", |session| !session.is_opening());

    // 強制の自動保存を始める前に、中に置く音源を使う版をなくす
    assert!(app.session().recovery_in_progress());
    assert!(app.session().undo());
    assert!(app.session().undo());
    app.rig.rig.set_volume(-3.0);
    write_stop.release();
    app.settle();

    let own = source_in(&app.rig.folder(), &l1_wav());
    assert!(!origin.exists());
    assert_eq!(app_place_of(&app, &g.hash), own);
    // どの版も使わないので、移した後の掃除 (`settle` が待つ) で消える
    assert!(!own.exists());
    // ファイルがなくなった場所を指していれば、読み込んだファイルへ替える
    let user = app.rig.rig.tmp.write("u.wav", &l1_wav());

    load_and_wait(app.session(), TrackRole::CoverVocal, &user);

    assert_eq!(app_place_of(&app, &g.hash), user);
}

/// 中に置く音源を `state` で元のセッションにだけ持つ残ったセッションを、通常の自動保存の書き込みの最中に復旧した
/// 状態 (強制の自動保存は、まだ始められない)。
struct Waiting {
    app: App,
    g: Generated,
    origin: PathBuf,
    fs: Arc<ScriptFs>,
    write_stop: Arc<StopHandle>,
}

fn waiting_for_forced_autosave(state: State) -> Waiting {
    let fs = ScriptFs::new();
    let Prepared {
        g,
        writer,
        base,
        origin,
    } = prepared(state, State::Absent, &fs);
    let auto_fs = ScriptAutosaveFs::new();
    let write_stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
    let mut app = App::start_with(
        base,
        vec![writer],
        auto_fs,
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    app.rig.rig.add_track(&[0.5]);
    app.rig.tick_without_waiting(s(60));
    write_stop.wait_arrived();
    let leftover = app.only();
    app.recover(&leftover);
    app.poll_until("復旧で開けない", |session| !session.is_opening());
    assert!(app.session().recovery_in_progress());
    Waiting {
        app,
        g,
        origin,
        fs,
        write_stop,
    }
}

/// 中に置く音源を使う版をなくす (元に戻して、別の編集をして、それも戻す)。
fn leave_unused(app: &mut App) {
    assert!(app.session().undo());
    assert!(app.session().undo());
    app.rig.rig.add_track(&[0.25]);
    assert!(app.session().undo());
    assert!(app.session().document().tracks().is_empty());
}

/// 分離の結果 `result` を登録してトラックを加え、保存して、開き直して鳴ることを確かめる。
fn accept_save_and_reopen(app: &mut App, result: PlaceResult) {
    let accepted = accept(app.session(), result);
    let hash = accepted.source.hash;
    add_track(app.session(), hash);
    let out = app.rig.rig.dir("out.voxproj");
    let events = app.rig.rig.save(&out);
    drop(accepted);
    assert_eq!(events, vec![saved(&out)]);
    assert_reopens_with_the_sound(&out, &hash);
}

/// 中に置く音源と同じ内容の分離の結果を置く。
fn place_the_same(app: &mut App) -> PlaceResult {
    let intake = intake_of(app.session());
    let wav = app.rig.rig.tmp.write("sep.wav", &l1_wav());
    place(app.session(), &intake, &wav)
}

#[test]
fn f223_a_result_found_in_the_original_session_survives_its_removal() {
    let mut w = waiting_for_forced_autosave(State::Correct);
    leave_unused(&mut w.app);
    let result = place_the_same(&mut w.app);
    // 元のセッションのファイルを使う
    assert_eq!(
        app_place_of(&w.app, &w.g.hash),
        source_in(&w.origin, &l1_wav())
    );

    w.write_stop.release();
    w.app.settle();
    assert!(!w.origin.exists());

    accept_save_and_reopen(&mut w.app, result);
}

#[test]
fn f223_a_result_placed_while_the_original_session_waits_for_a_save_survives_its_removal() {
    let mut w = waiting_for_forced_autosave(State::Correct);
    leave_unused(&mut w.app);
    let save_stop = w.fs.stop(Op::CreateNew, "project.json.tmp");
    let first = w.app.rig.rig.dir("first.voxproj");
    w.app.rig.rig.start_save(&first, false);
    save_stop.wait_arrived();
    w.write_stop.release();
    w.app.poll_until("強制の自動保存が終わらない", |session| {
        !session.recovery_in_progress()
    });
    assert!(w.app.session().is_saving());
    assert!(w.origin.exists());

    let result = place_the_same(&mut w.app);
    save_stop.release();
    w.app.rig.rig.wait_save();
    w.app.settle();
    assert!(!w.origin.exists());

    accept_save_and_reopen(&mut w.app, result);
}

#[test]
fn f223_the_original_session_is_kept_when_a_source_no_version_uses_cannot_be_moved() {
    let mut w = waiting_for_forced_autosave(State::Correct);
    w.fs.fail(
        Op::CreateNew,
        &tmp_name(&l1_wav()),
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    leave_unused(&mut w.app);

    w.write_stop.release();
    w.app.settle();

    assert_origin_kept(&w.origin, "");
    assert_eq!(
        app_place_of(&w.app, &w.g.hash),
        source_in(&w.origin, &l1_wav())
    );
}

#[test]
fn f223_the_forced_autosave_does_not_move_a_missing_source_no_version_uses() {
    let mut w = waiting_for_forced_autosave(State::Corrupt);
    assert!(w.app.session().missing_source(&w.g.hash).is_some());
    leave_unused(&mut w.app);

    w.write_stop.release();
    w.app.settle();

    assert!(!w.origin.exists());
}

#[test]
fn f223_the_forced_autosave_does_not_move_a_source_without_a_mark() {
    let mut w = waiting_for_forced_autosave(State::Correct);
    let other = wav_f32(1, 48000, &[0.125]);
    let inside = w.origin.join("sources").join("normal.wav");
    std::fs::write(&inside, &other).unwrap();
    load_and_wait(w.app.session(), TrackRole::CoverVocal, &inside);

    w.write_stop.release();
    w.app.settle();

    assert!(!source_in(&w.app.rig.folder(), &other).exists());
}

#[test]
fn f223_the_forced_autosave_does_not_move_an_unused_source_read_from_outside_the_original_session()
{
    let mut w = waiting_for_forced_autosave(State::Correct);
    leave_unused(&mut w.app);
    let user = w.app.rig.rig.tmp.write("u.wav", &l1_wav());
    load_and_wait(w.app.session(), TrackRole::CoverVocal, &user);
    assert!(w.app.session().undo());
    w.app.rig.rig.add_track(&[0.25]);

    w.write_stop.release();
    w.app.settle();

    assert!(!w.origin.exists());
    assert!(!source_in(&w.app.rig.folder(), &l1_wav()).exists());
    assert_eq!(app_place_of(&w.app, &w.g.hash), user);
}

#[test]
fn f223_the_normal_autosave_does_not_copy_a_source_no_version_uses() {
    let Relinked {
        g, fs, mut rig, d, ..
    } = relinked();
    assert!(rig.rig.session.undo());
    rig.rig.add_track(&[0.25]);

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 1);
    assert_eq!(fs.count(Op::CreateNew, &tmp_name(&l1_wav())), 0);
    assert_eq!(place_of(&rig.rig, &g.hash), d);
}

#[test]
fn f223_a_source_recovered_while_the_session_cleanup_waits_is_not_removed_by_it() {
    let fs = ScriptFs::new();
    let Prepared {
        g,
        writer,
        base,
        origin: _origin,
    } = prepared(State::Correct, State::Absent, &fs);
    let mut app = app_with(base, writer, &fs);
    // 復旧の前の自動保存で、自分のセッションのフォルダを作る
    app.rig.rig.add_track(&[0.5]);
    app.rig.tick_at(s(60));
    let own = app.rig.folder();
    // 次の自動保存の後の掃除は、残すものを決めてから、排他を取れるまで待つ
    let guard = lock_folder(&own.join("sources"));
    app.rig.set_volume(-3.0);
    app.rig.tick_without_waiting(s(120));
    app.poll_until("復旧の前の自動保存が終わらない", |session| {
        !session.autosave_in_flight()
    });
    assert!(app.session().source_cleanup_running());

    let leftover = app.only();
    app.recover(&leftover);
    app.poll_until("復旧で開けない", |session| !session.is_opening());

    assert!(app.session().source_holds_for_test().holds_source(&g.hash));

    drop(guard);
    app.settle();

    let copy = source_in(&own, &l1_wav());
    assert_eq!(std::fs::read(&copy).ok(), Some(l1_wav()));
    let mut again = crashed_again(&mut app);
    let leftover = again.only();
    again.recover(&leftover);
    again.settle();
    assert_eq!(again.session().registry().missing(&g.hash), None);
    assert_eq!(sound(&mut again.rig.rig), L1_SAMPLES);
}

// ---- ログ ----

const NOT_COPIED: &str = "autosave could not copy sources";
const ORIGIN_KEPT: &str = "original session kept";

#[test]
fn f223_the_autosave_logs_one_line_when_it_cannot_copy_a_source() {
    let Relinked { fs, mut rig, .. } = relinked();
    let capture = Capture::start();
    fs.fail(Op::OpenRead, "d.wav", io::ErrorKind::PermissionDenied, 1);

    rig.tick_at(s(60));

    assert_eq!(capture.lines(NOT_COPIED).len(), 1);

    // 写せたときは書かない
    change(&mut rig.rig);
    rig.tick_at(s(120));

    assert_eq!(rig.count(), 2);
    assert_eq!(capture.lines(NOT_COPIED).len(), 1);
}

#[test]
fn f223_keeping_the_original_session_is_logged_once() {
    for closing in CLOSINGS {
        for kept in [true, false] {
            let label = format!("{closing:?} {kept}");
            let fs = ScriptFs::new();
            let Prepared {
                g: _g,
                writer,
                base,
                origin,
            } = prepared(State::Correct, State::Absent, &fs);
            if kept {
                fs.fail(
                    Op::CreateNew,
                    &tmp_name(&l1_wav()),
                    io::ErrorKind::PermissionDenied,
                    u64::MAX,
                );
            }
            let auto_fs = ScriptAutosaveFs::new();
            let write_stop = auto_fs.stop(AutosaveOp::WriteFile, "history.bin.tmp");
            let mut app = App::start_with(
                base,
                vec![writer],
                auto_fs,
                RigOptions {
                    fs: Some(fs.clone()),
                    ..RigOptions::default()
                },
            );
            let capture = Capture::start();

            finish_recovery(&mut app, &write_stop, closing);

            assert_eq!(origin.exists(), kept, "{label}");
            assert_eq!(
                capture.lines(ORIGIN_KEPT).len(),
                usize::from(kept),
                "{label}"
            );
        }
    }
}

#[test]
fn f223_keeping_the_original_session_for_a_save_in_progress_is_logged_at_shutdown() {
    let SavingAfterRecovery {
        mut app,
        g: _g,
        origin,
        out: _out,
        write_stop,
        save_stop,
    } = saving_after_recovery();
    finish_forced_write(&mut app, &write_stop);
    let capture = Capture::start();

    app.session().shutdown_autosave();

    assert!(origin.exists());
    assert_eq!(capture.lines(ORIGIN_KEPT).len(), 1);
    save_stop.release();
    app.session().cancel_all_and_wait();
}
