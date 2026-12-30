//! 開いている途中のプロジェクトと同じ場所に保存したときの読み直しのテスト (feature doc f251 の T16〜T19 のうち
//! vox-core の部分)。
//! 同期は、`ScriptFs`・`StopHandle`・フォルダの排他と、状態の変化を待つ `poll` で取り、時間では待たない。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use vox_io::Stage;

use crate::project_session::{FolderGuard, lock_folder};
use crate::project_test_support::stop_job_hook;
use crate::project_tests::{
    Rig, RigOptions, open_failed, opened, project_events, save_failed, saved,
};
use crate::recovery_tests::{App, Writer, recovered, recovery_events};
use crate::test_doubles::autosave_fs::ScriptAutosaveFs;
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_doubles::stop::StopHandle;
use crate::test_support::{TempDir, WAIT_LIMIT};
use crate::{JobKind, JobStatus, ProjectOpenFailure, SaveError, Session, SessionEvent};

// ---- 治具 ----

/// 「P0」(音量 0.0、音源は `t1.wav`) を開いているアプリと、止める・失敗させる偽のファイル操作。
fn rig_with_p0() -> (Rig, PathBuf, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    (rig, p0, fs)
}

/// 条件が成り立つまで待つ。 `poll` は、`step` が行うときだけ行う。
fn step_until<T>(target: &mut T, what: &str, mut step: impl FnMut(&mut T) -> bool) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while !step(target) {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::yield_now();
    }
}

/// 読み終えた中身が差し替えを待つまで `poll` する (差し替えを保留していること)。
fn poll_until_waiting(session: &mut Session) {
    step_until(session, "開くジョブが終わらない", |session| {
        session.poll();
        session.has_pending_replacement()
    });
}

/// 保存の結果が届くまで、`poll` せずに待つ。
fn wait_save_delivered(rig: &mut Rig) {
    step_until(&mut rig.session, "保存が終わらない", |session| {
        session.delivered_save_count_for_test() > 0
    });
}

/// `dir` への保存を終わらせ、その `poll` で始まる読み直しを、`project.json` を読む前で止める。 返すフォルダの排他を
/// 捨てると読み始める。
fn save_and_hold_the_rereading(rig: &mut Rig, dir: &Path) -> (FolderGuard, Vec<SessionEvent>) {
    rig.start_save(dir, false);
    wait_save_delivered(rig);
    let guard = lock_folder(dir);
    let events = rig.session.poll();
    (guard, events)
}

/// 開き終わるまで待ち、それまでの出来事 `events` に続きを足して返す。
fn finish_open(rig: &mut Rig, mut events: Vec<SessionEvent>) -> Vec<SessionEvent> {
    events.extend(rig.wait_open());
    events
}

/// 開くジョブを始めた回数。
fn open_count(rig: &Rig) -> usize {
    rig.session.started_job_count_for_test(JobKind::OpenProject)
}

/// ステータス表示の、開くジョブの行。
fn open_rows(session: &Session) -> Vec<JobStatus> {
    session
        .jobs()
        .into_iter()
        .filter(|job| job.kind == JobKind::OpenProject)
        .collect()
}

// ---- 今開いているプロジェクトを開き直す (T16) ----

#[test]
fn a_save_after_project_json_was_read_is_read_again() {
    let (mut rig, p0, fs) = rig_with_p0();
    // 音源の読み取りで止める (`project.json` は読み終えている)
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);

    rig.start_save(&p0, false);
    let events = rig.wait_save();
    stop.release();
    let events = finish_open(&mut rig, events);

    assert_eq!(rig.volume(), 5.0);
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&p0)]);
    assert!(!rig.session.is_dirty());
    // 続けてもう一度保存して開き直しても、残っている
    rig.save(&p0);
    rig.open(&p0);
    assert_eq!(rig.volume(), 5.0);
}

#[test]
fn a_save_while_the_result_waits_is_read_again() {
    let (mut rig, p0, _fs) = rig_with_p0();
    rig.session.hold_replacement(true);
    rig.start_open(&p0);
    poll_until_waiting(&mut rig.session);
    rig.set_volume(5.0);

    rig.start_save(&p0, false);
    let events = rig.wait_save();
    rig.session.hold_replacement(false);
    let events = finish_open(&mut rig, events);

    assert_eq!(rig.volume(), 5.0);
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&p0)]);
    assert!(!rig.session.is_dirty());
}

#[test]
fn a_save_and_the_old_result_arriving_together_reads_again() {
    let (mut rig, p0, _fs) = rig_with_p0();
    rig.start_open(&p0);
    step_until(
        &mut rig.session,
        "開くジョブが終わらない",
        |session| session.job_host().delivered_count() == 1,
    );
    rig.set_volume(5.0);
    rig.start_save(&p0, false);
    wait_save_delivered(&mut rig);

    // 両方の結果が届いた後に、`poll` する
    let events = rig.session.poll();

    // 保存する前に読んだ内容には、差し替えない
    assert_eq!(rig.volume(), 5.0);
    let events = finish_open(&mut rig, events);
    assert_eq!(rig.volume(), 5.0);
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&p0)]);
    assert!(!rig.session.is_dirty());
}

#[test]
fn a_save_and_the_old_failure_arriving_together_reads_again() {
    let (mut rig, p0, _fs) = rig_with_p0();
    std::fs::write(p0.join("project.json"), b"broken").unwrap();
    rig.start_open(&p0);
    step_until(
        &mut rig.session,
        "開くジョブが終わらない",
        |session| session.job_host().delivered_count() == 1,
    );
    rig.set_volume(5.0);
    // 保存で、壊れた `project.json` を書き直す
    rig.start_save(&p0, false);
    wait_save_delivered(&mut rig);

    // 両方の結果が届いた後に、`poll` する
    let events = rig.session.poll();
    let events = finish_open(&mut rig, events);

    // 失敗は知らせず、読み直した内容に差し替える
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&p0)]);
    assert_eq!(rig.volume(), 5.0);
    assert!(!rig.session.is_dirty());
}

// ---- 同じ場所と違う場所 (T17) ----

#[test]
fn saving_as_the_opening_project_reads_it_again() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let (mut rig, _p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "s4src.wav");
    rig.start_open(&s4);
    stop.wait_arrived();
    rig.set_volume(5.0);

    // 名前を付けて保存で、開いている途中のプロジェクトへ上書きする
    rig.start_save(&s4, true);
    let events = rig.wait_save();
    stop.release();
    let events = finish_open(&mut rig, events);

    assert_eq!(rig.volume(), 5.0);
    assert_eq!(project_events(&events), vec![saved(&s4), opened(&s4)]);
}

#[test]
fn a_path_that_differs_only_in_case_is_the_same_place() {
    let (mut rig, p0, fs) = rig_with_p0();
    let upper = rig.dir("P0.VOXPROJ");
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);

    rig.start_save(&upper, false);
    let events = rig.wait_save();
    stop.release();
    let events = finish_open(&mut rig, events);

    assert_eq!(rig.volume(), 5.0);
    assert_eq!(project_events(&events), vec![saved(&upper), opened(&p0)]);
}

#[test]
fn a_save_to_another_place_does_not_read_again() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "s4src.wav");
    rig.start_open(&s4);
    stop.wait_arrived();
    rig.set_volume(5.0);

    rig.start_save(&p0, false);
    let events = rig.wait_save();
    stop.release();
    let events = finish_open(&mut rig, events);

    assert_eq!(open_count(&rig), 1);
    assert_eq!(rig.volume(), 3.0);
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&s4)]);
}

#[test]
fn a_save_to_another_place_while_the_result_waits_does_not_read_again() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let (mut rig, p0, _fs) = rig_with_p0();
    rig.session.hold_replacement(true);
    rig.start_open(&s4);
    poll_until_waiting(&mut rig.session);
    rig.set_volume(5.0);

    rig.start_save(&p0, false);
    let events = rig.wait_save();
    rig.session.hold_replacement(false);
    let events = finish_open(&mut rig, events);

    assert_eq!(open_count(&rig), 1);
    assert_eq!(rig.volume(), 3.0);
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&s4)]);
}

// ---- 読み直しの行 (T18) ----

#[test]
fn the_row_stays_single_and_restarts_from_zero() {
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    let first = rig.start_open(&p0);
    stop.wait_arrived();
    // (1 + 0) ÷ 2 × 100 = 50
    assert_eq!(open_rows(&rig.session)[0].percent, 50);
    rig.set_volume(5.0);

    // 古いジョブを止めたまま保存を終え、読み直しを `project.json` の前で止める
    let (guard, events) = save_and_hold_the_rereading(&mut rig, &p0);

    let rows = open_rows(&rig.session);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].file_name, "p0.voxproj");
    assert_eq!(rows[0].percent, 0);
    assert_ne!(rows[0].id, first);
    // 読み直しの間も、開いている途中
    assert!(rig.session.is_opening());
    assert!(!rig.session.new_project());
    assert!(rig.session.open_project(p0.clone()).is_none());

    // `poll` しない間、終わったジョブの行は残る。 進捗の整数を、読み始める前の 0 から 100 になるまで記録する
    let mut seen = vec![0];
    drop(guard);
    step_until(
        &mut rig.session,
        "進捗が 100 にならない",
        |session| {
            let percent = open_rows(session)[0].percent;
            if seen.last() != Some(&percent) {
                seen.push(percent);
            }
            percent == 100
        },
    );
    assert!(seen.windows(2).all(|pair| pair[0] <= pair[1]), "{seen:?}");

    stop.release();
    let events = finish_open(&mut rig, events);
    assert_eq!(rig.volume(), 5.0);
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&p0)]);
    assert_eq!(open_rows(&rig.session), Vec::<JobStatus>::new());
}

#[test]
fn the_row_of_the_new_reading_can_be_cancelled() {
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    let first = rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);
    let (guard, events) = save_and_hold_the_rereading(&mut rig, &p0);
    let row = open_rows(&rig.session)[0].clone();
    assert_ne!(row.id, first, "読み直しの行");

    rig.session.cancel_job(row.id);
    drop(guard);
    stop.release();
    let events = finish_open(&mut rig, events);

    assert_eq!(project_events(&events), vec![saved(&p0)]);
    assert_eq!(rig.volume(), 5.0);
    assert!(!rig.session.is_opening());
    // もう一度開ける
    let events = rig.open(&p0);
    assert_eq!(project_events(&events), vec![opened(&p0)]);
    assert_eq!(rig.volume(), 5.0);
}

#[test]
fn the_old_job_still_stopping_is_not_opening_after_the_switch() {
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);
    let (guard, mut events) = save_and_hold_the_rereading(&mut rig, &p0);
    // 読み直しの間は、開いている途中
    assert!(rig.session.is_opening());

    // 古いジョブを止めたまま、読み直した内容に切り替わるまで待つ
    drop(guard);
    step_until(
        &mut rig.session,
        "読み直した内容に切り替わらない",
        |session| {
            events.extend(session.poll());
            events.contains(&opened(&p0))
        },
    );

    // 前提: 古いジョブは、まだ止まる途中
    assert!(
        rig.session
            .running_job_kinds_for_test()
            .contains(&JobKind::OpenProject)
    );
    assert!(!rig.session.is_opening());
    assert!(rig.session.open_project(p0.clone()).is_some());
    stop.release();
    rig.wait_open();
}

#[test]
fn the_old_job_still_stopping_is_not_opening_after_the_row_is_cancelled() {
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);
    let (guard, _events) = save_and_hold_the_rereading(&mut rig, &p0);
    let row = open_rows(&rig.session)[0].clone();

    rig.session.cancel_job(row.id);
    drop(guard);
    step_until(
        &mut rig.session,
        "読み直しの行が消えない",
        |session| {
            session.poll();
            open_rows(session).is_empty()
        },
    );

    // 前提: 古いジョブは、まだ止まる途中
    assert!(
        rig.session
            .running_job_kinds_for_test()
            .contains(&JobKind::OpenProject)
    );
    assert!(!rig.session.is_opening());
    assert!(rig.session.open_project(p0.clone()).is_some());
    stop.release();
    rig.wait_open();
}

#[test]
fn a_second_save_during_the_reading_reads_once_more() {
    // ジョブは始めた順に、音源の読み込み (`p0`)、開く、読み直し
    let (hook, rereading) = stop_job_hook(2, Stage::Hash);
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        hook: Some(hook),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);
    rig.start_save(&p0, false);
    let mut events = rig.wait_save();
    assert_eq!(open_count(&rig), 2);
    rereading.wait_arrived();

    // 音量の上限は +6 dB なので、下げる側の値にする
    rig.set_volume(-7.0);
    rig.start_save(&p0, false);
    events.extend(rig.wait_save());
    rereading.release();
    stop.release();
    let events = finish_open(&mut rig, events);

    assert_eq!(rig.volume(), -7.0);
    assert_eq!(open_count(&rig), 3);
    assert_eq!(
        project_events(&events),
        vec![saved(&p0), saved(&p0), opened(&p0)]
    );
}

// ---- 読み直しの失敗と、読み直さない場合 (T19) ----

/// `p0` を開き直している途中に保存し、読み直しが読む前に `damage` を行う。 保存の後に、音量を 6.0 にして残す。
/// 開き終わるまでの出来事を返す。
fn reread_after(damage: impl FnOnce(&Path)) -> (Rig, PathBuf, Vec<SessionEvent>) {
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);
    let (guard, events) = save_and_hold_the_rereading(&mut rig, &p0);
    rig.set_volume(6.0);
    damage(&p0);
    drop(guard);
    stop.release();
    let events = finish_open(&mut rig, events);
    (rig, p0, events)
}

#[test]
fn a_failed_reading_reports_the_same_error() {
    let (rig, p0, events) = reread_after(|dir| {
        std::fs::write(dir.join("project.json"), b"broken").unwrap();
    });

    assert_eq!(
        project_events(&events),
        vec![saved(&p0), open_failed(&p0, ProjectOpenFailure::CannotOpen)]
    );
    assert_eq!(rig.volume(), 6.0);
    assert!(rig.session.is_dirty());
    assert!(!rig.session.is_opening());
}

#[test]
fn a_failed_reading_reports_folder_not_found() {
    let (rig, p0, events) = reread_after(|dir| {
        std::fs::remove_dir_all(dir).unwrap();
    });

    assert_eq!(
        project_events(&events),
        vec![
            saved(&p0),
            open_failed(&p0, ProjectOpenFailure::FolderNotFound)
        ]
    );
    assert_eq!(rig.volume(), 6.0);
    assert!(rig.session.is_dirty());
}

#[test]
fn a_failed_save_does_not_read_again() {
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    rig.start_open(&p0);
    stop.wait_arrived();
    rig.set_volume(5.0);
    fs.fail(
        Op::CreateNew,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    rig.start_save(&p0, false);
    let events = rig.wait_save();
    stop.release();
    let events = finish_open(&mut rig, events);

    assert_eq!(open_count(&rig), 1);
    assert_eq!(rig.volume(), 0.0);
    assert_eq!(
        project_events(&events),
        vec![save_failed(&p0, SaveError::WriteFailed), opened(&p0)]
    );
}

#[test]
fn saving_after_the_opening_ended_does_not_read_again() {
    // 開くのが失敗した後
    let (mut rig, p0, _fs) = rig_with_p0();
    std::fs::write(p0.join("project.json"), b"broken").unwrap();
    let events = rig.open(&p0);
    assert_eq!(
        project_events(&events),
        vec![open_failed(&p0, ProjectOpenFailure::CannotOpen)]
    );
    rig.set_volume(5.0);
    rig.save(&p0);
    assert_eq!(open_count(&rig), 1);
    assert!(!rig.session.is_opening());

    // キャンセルを要求して、ジョブがまだ止まる途中
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    let id = rig.start_open(&p0);
    stop.wait_arrived();
    rig.session.cancel_job(id);
    rig.set_volume(5.0);
    rig.start_save(&p0, false);
    let events = rig.wait_save();
    assert_eq!(open_count(&rig), 1);
    stop.release();
    let events = finish_open(&mut rig, events);
    assert_eq!(project_events(&events), vec![saved(&p0)]);
    assert_eq!(rig.volume(), 5.0);
}

// ---- 復旧 ----

/// 元のプロジェクトが `project_path` の残ったセッションを持つアプリで、復旧を始めて、音源の読み取りで止める。
fn app_recovering(base: TempDir, project_path: Option<&Path>) -> (App, Arc<StopHandle>) {
    let mut writer = Writer::new();
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, project_path);
    let fs = ScriptFs::new();
    let stop = fs.stop(Op::OpenRead, "sine.wav");
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();
    app.recover(&leftover);
    stop.wait_arrived();
    (app, stop)
}

#[test]
fn a_recovery_is_not_read_again() {
    let base = TempDir::new("reload-recovery");
    let song = base.path().join("song.voxproj");
    let (mut app, stop) = app_recovering(base, Some(&song));

    // 元のプロジェクトの場所に、今のプロジェクト (トラックなし) を保存する
    app.rig.rig.start_save(&song, false);
    let mut events = app.rig.rig.wait_save();
    assert_eq!(open_count(&app.rig.rig), 1);
    stop.release();
    events.extend(app.settle());

    // 復旧した内容 (音量 -3.0 と -6.0 の 2 トラック) になる
    assert_eq!(recovery_events(&events), vec![recovered(Some(&song))]);
    let volumes: Vec<f64> = app
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.volume_db)
        .collect();
    assert_eq!(volumes, [-3.0, -6.0]);
}

// ---- 開いているプロジェクトの名前 ----

#[test]
fn opening_name_is_the_row_name_while_reading_and_while_waiting() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let (mut rig, _p0, fs) = rig_with_p0();
    assert_eq!(rig.session.opening_name(), None);
    let stop = fs.stop(Op::OpenRead, "s4src.wav");
    rig.session.hold_replacement(true);

    rig.start_open(&s4);
    stop.wait_arrived();
    assert_eq!(rig.session.opening_name(), Some("s4.voxproj".to_string()));
    stop.release();
    poll_until_waiting(&mut rig.session);
    assert_eq!(rig.session.opening_name(), Some("s4.voxproj".to_string()));
    rig.session.hold_replacement(false);
    rig.wait_open();

    assert_eq!(rig.session.opening_name(), None);
}

#[test]
fn opening_name_is_untitled_for_a_recovery_of_work_never_saved() {
    let (mut app, stop) = app_recovering(TempDir::new("reload-untitled"), None);

    assert_eq!(app.session().opening_name(), Some("無題".to_string()));

    stop.release();
    app.settle();
}

#[test]
fn opening_name_is_none_after_a_cancel_even_while_the_job_is_stopping() {
    let (mut rig, p0, fs) = rig_with_p0();
    let stop = fs.stop(Op::OpenRead, "t1.wav");
    let id = rig.start_open(&p0);
    stop.wait_arrived();
    assert_eq!(rig.session.opening_name(), Some("p0.voxproj".to_string()));

    rig.session.cancel_job(id);

    assert_eq!(rig.session.opening_name(), None);
    stop.release();
    rig.wait_open();
}
