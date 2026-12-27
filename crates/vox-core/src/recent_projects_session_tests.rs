//! `Session` が持つ最近使ったプロジェクトの一覧のテスト。 ID は feature doc f150 の `## テスト` (P1、P8、P9、P11)
//! と、実装計画の Review Focus 1。 期待値は literal で書く。 一覧を読み書きする部品のテストは
//! `recent_projects_tests`。

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::autosave_tests::{AutosaveRig, s};
use crate::project_tests::{
    Rig, RigOptions, open_failed, opened, project_events, rewrite_json, save_failed, saved,
};
use crate::recent_projects::{
    RECENT_PROJECTS_FILE, RecentOp, RecentProjects, RecentProjectsWriter, RecentWriteError,
    read_recent_projects,
};
use crate::settings_store::{RealSettingsFs, SettingsFs};
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_doubles::stop::StopHandle;
use crate::test_support::{FakeSettingsFs, settings_dir_beside};
use crate::{ProjectOpenFailure, SaveError, Session, SessionEvent};

fn recent(rig: &Rig) -> Vec<PathBuf> {
    rig.session.recent_projects().to_vec()
}

fn settings_dir(rig: &Rig) -> PathBuf {
    settings_dir_beside(&rig.tmp.cache_dir())
}

/// 書き込みが終わるのを待ってから、設定フォルダのファイルから読んだ一覧。
fn stored(rig: &mut Rig) -> Vec<PathBuf> {
    rig.session.wait_recent_writes_for_test();
    read_recent_projects(&settings_dir(rig), &RealSettingsFs)
        .entries()
        .to_vec()
}

/// 止めた処理を、テストが途中で落ちても再開させる。 再開しないと、止まった処理が戻らず、テストが終わらない。
struct ReleaseOnDrop(Arc<StopHandle>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// 指定の名前のファイルを読むと、そのファイルへのリネームが成功するまでは指定のバイト列を、その後は実際の
/// 中身を返す設定フォルダのファイル操作。 ほかは実ファイル。 一覧を書くワーカーは操作ごとにファイルを読み直すので、
/// 書き直された後も壊れた中身を返すと、先に加えた項目が消える。
struct BrokenUntilReplacedFs {
    file_name: &'static str,
    bytes: Vec<u8>,
    replaced: AtomicBool,
}

impl SettingsFs for BrokenUntilReplacedFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if path.file_name().is_some_and(|name| name == self.file_name)
            && !self.replaced.load(Ordering::SeqCst)
        {
            return Ok(self.bytes.clone());
        }
        RealSettingsFs.read(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealSettingsFs.rename(from, to)?;
        if to.file_name().is_some_and(|name| name == self.file_name) {
            self.replaced.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

// ---- P1: 保存と開くの成功で加わる ----

#[test]
fn p1_a_successful_save_adds_the_project_to_the_front() {
    let mut rig = Rig::new();
    assert_eq!(recent(&rig), Vec::<PathBuf>::new());

    let p0 = rig.p0();

    assert_eq!(recent(&rig), vec![p0.clone()]);
    // 同じ場所への保存は、先頭のまま 1 件
    assert_eq!(rig.save(&p0), vec![saved(&p0)]);
    assert_eq!(recent(&rig), vec![p0]);
}

#[test]
fn p1_save_as_to_a_new_place_keeps_the_old_place_and_puts_the_new_one_first() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let other = rig.dir("other.voxproj");

    assert_eq!(rig.save(&rig.dir("other")), vec![saved(&other)]);

    assert_eq!(recent(&rig), vec![other, p0]);
}

#[test]
fn p1_a_successful_open_adds_the_project() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let mut rig = Rig::new();

    let events = rig.open(&s4);

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(recent(&rig), vec![s4]);
}

#[test]
fn p1_an_open_without_history_adds_the_project() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    std::fs::write(s4.join("history.bin"), b"broken").unwrap();
    let mut rig = Rig::new();

    let events = rig.open(&s4);

    assert_eq!(
        project_events(&events),
        vec![opened(&s4), SessionEvent::ProjectOpenedWithoutHistory]
    );
    assert_eq!(recent(&rig), vec![s4]);
}

#[test]
fn p1_opening_another_project_puts_it_before_the_saved_one() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let mut rig = Rig::new();
    let p0 = rig.p0();

    rig.open(&s4);

    assert_eq!(recent(&rig), vec![s4, p0]);
}

#[test]
fn p1_failed_opens_do_not_add() {
    let mut writer = Rig::new();
    let newer = writer.s4_project();
    rewrite_json(&newer, "project.json", |json| {
        json["schema_version"] = 10.into()
    });
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let missing = rig.dir("missing.voxproj");
    let empty = rig.dir("empty.voxproj");
    std::fs::create_dir_all(&empty).unwrap();

    let events = rig.open(&missing);
    assert_eq!(
        project_events(&events),
        vec![open_failed(&missing, ProjectOpenFailure::FolderNotFound)]
    );
    let events = rig.open(&empty);
    assert_eq!(
        project_events(&events),
        vec![open_failed(&empty, ProjectOpenFailure::CannotOpen)]
    );
    let events = rig.open(&newer);
    assert_eq!(
        project_events(&events),
        vec![open_failed(&newer, ProjectOpenFailure::NewerVersion)]
    );
    // フォルダの名前が `.voxproj` で終わらない
    assert_eq!(rig.session.open_project(rig.dir("plain")), None);
    rig.session.poll();

    assert_eq!(recent(&rig), vec![p0.clone()]);
    assert_eq!(stored(&mut rig), vec![p0]);
}

#[test]
fn p1_cancelling_the_open_job_does_not_add() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    let stop = fs.stop(Op::OpenRead, "s4src.wav");
    let _release = ReleaseOnDrop(Arc::clone(&stop));

    let id = rig.start_open(&s4);
    stop.wait_arrived();
    rig.session.cancel_job(id);
    stop.release();
    let events = rig.wait_open();

    assert_eq!(project_events(&events), vec![]);
    assert_eq!(recent(&rig), vec![p0]);
}

#[test]
fn p1_a_failed_save_does_not_add() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    fs.fail(
        Op::Rename,
        &format!("other.voxproj{}project.json.tmp", std::path::MAIN_SEPARATOR),
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    let other = rig.dir("other.voxproj");

    let events = rig.save(&rig.dir("other"));

    assert_eq!(events, vec![save_failed(&other, SaveError::WriteFailed)]);
    assert_eq!(recent(&rig), vec![p0]);
}

#[test]
fn p1_an_autosave_does_not_add() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25; 4]);
    rig.set_volume(-3.0);

    rig.tick_at(s(60));

    assert_eq!(rig.count(), 1);
    assert_eq!(rig.session().recent_projects(), &[] as &[PathBuf]);
}

// ---- P8: 次の起動でも残る ----

#[test]
fn p8_the_list_comes_back_in_a_new_session_with_the_same_settings_folder() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let other = rig.dir("other.voxproj");
    rig.save(&rig.dir("other"));
    rig.session.wait_recent_writes_for_test();

    let restarted = Session::new(crate::test_support::config(rig.tmp.cache_dir()));

    assert_eq!(restarted.recent_projects(), [other, p0]);
}

// ---- 一覧の操作 ----

#[test]
fn remove_and_clear_change_the_list_at_once_and_the_file_after_the_write() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let other = rig.dir("other.voxproj");
    rig.save(&rig.dir("other"));
    let third = rig.dir("third.voxproj");
    rig.save(&rig.dir("third"));
    assert_eq!(recent(&rig), vec![third.clone(), other.clone(), p0.clone()]);

    rig.session.remove_recent_project(&other);
    assert_eq!(recent(&rig), vec![third, p0]);
    assert_eq!(
        stored(&mut rig),
        vec![rig.dir("third.voxproj"), rig.dir("p0.voxproj")]
    );

    rig.session.clear_recent_projects();
    assert_eq!(recent(&rig), Vec::<PathBuf>::new());
    assert_eq!(stored(&mut rig), Vec::<PathBuf>::new());
}

// ---- P9: 一覧のエラーを出さない ----

#[test]
fn p9_a_broken_file_starts_empty_and_save_and_open_work_as_usual() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = Arc::new(BrokenUntilReplacedFs {
        file_name: RECENT_PROJECTS_FILE,
        bytes: b"{ broken".to_vec(),
        replaced: AtomicBool::new(false),
    });
    let mut rig = Rig::with(RigOptions {
        settings_fs: Some(fs),
        ..RigOptions::default()
    });
    assert_eq!(recent(&rig), Vec::<PathBuf>::new());

    let p0 = rig.p0();
    let events = rig.open(&s4);

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(recent(&rig), vec![s4.clone(), p0.clone()]);
    // 取り込みの時期によって誤りが隠れないように、書き込みの完了を待って結果を取り込んだ後も確かめる
    rig.session.wait_recent_writes_for_test();
    rig.session.poll();
    assert_eq!(recent(&rig), vec![s4, p0]);
}

#[test]
fn p9_an_unwritable_settings_folder_keeps_the_list_in_memory_without_errors() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);
    let mut rig = Rig::with(RigOptions {
        settings_fs: Some(Arc::clone(&fs) as Arc<dyn SettingsFs>),
        ..RigOptions::default()
    });
    assert_eq!(recent(&rig), Vec::<PathBuf>::new());

    let p0 = rig.p0();
    let events = rig.open(&s4);
    rig.session.wait_recent_writes_for_test();
    let after = rig.session.poll();

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(after, vec![]);
    assert_eq!(recent(&rig), vec![s4.clone(), p0.clone()]);
    // 書けるように戻す前に、別の書き手が項目 X を加える
    let x = rig.dir("x.voxproj");
    fs.set_fail_create_dir_all(false);
    let other_writer = RecentProjectsWriter::new(
        settings_dir(&rig),
        Arc::new(RealSettingsFs),
        RecentProjects::default(),
    );
    other_writer.submit(RecentOp::Add(x.clone()));
    other_writer.wait_idle();
    drop(other_writer);
    assert_eq!(
        read_recent_projects(&settings_dir(&rig), &RealSettingsFs).entries(),
        std::slice::from_ref(&x)
    );

    // 書けた後の次の書き込みで、書けなかった分も書く。 その結果を取り込むと、X も一覧に入る
    rig.session
        .remove_recent_project(&rig.dir("nothing.voxproj"));
    assert_eq!(stored(&mut rig), vec![s4.clone(), p0.clone(), x.clone()]);
    assert_eq!(recent(&rig), vec![s4, p0, x]);
}

// ---- P11: ほかのファイルを変えない ----

/// フォルダの下のファイルの中身 (相対パス → バイト列)。 `skip` に合うファイル名は除く。
fn snapshot(dir: &Path, skip: &str) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|name| name != skip) {
                let relative = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                files.insert(relative, std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

#[test]
fn p11_list_operations_do_not_change_settings_json_or_the_project_files() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    rig.session.wait_recent_writes_for_test();
    let settings_before = snapshot(&settings_dir(&rig), RECENT_PROJECTS_FILE);
    let project_before = snapshot(&p0, "");

    let other = rig.dir("other.voxproj");
    std::fs::create_dir_all(&other).unwrap();
    rig.session.remove_recent_project(&other);
    rig.session.remove_recent_project(&p0);
    rig.session.clear_recent_projects();
    rig.session.wait_recent_writes_for_test();

    assert_eq!(
        snapshot(&settings_dir(&rig), RECENT_PROJECTS_FILE),
        settings_before
    );
    assert_eq!(snapshot(&p0, ""), project_before);
    assert!(!other.join("project.json").exists());
}

// ---- Review Focus 1: 保存の途中の「一覧をすべて消す」 ----

#[test]
fn clearing_during_a_save_leaves_only_the_saved_project_after_the_save() {
    let mut rig = Rig::new();
    rig.p0();
    let other = rig.dir("other.voxproj");
    rig.start_save(&rig.dir("other"), false);

    rig.session.clear_recent_projects();
    assert_eq!(recent(&rig), Vec::<PathBuf>::new());
    let events = rig.wait_save();

    assert_eq!(events, vec![saved(&other)]);
    assert_eq!(recent(&rig), vec![other.clone()]);
    assert_eq!(stored(&mut rig), vec![other.clone()]);
    assert_eq!(recent(&rig), vec![other]);
}

// ---- 書き込みの結果の取り込み ----

fn list_with(paths: &[&Path]) -> RecentProjects {
    let mut list = RecentProjects::default();
    for path in paths.iter().rev() {
        list.add(path);
    }
    list
}

#[test]
fn a_result_does_not_replace_the_list_while_later_operations_are_still_in_flight() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    rig.session.wait_recent_writes_for_test();
    let other = rig.dir("other.voxproj");
    rig.save(&rig.dir("other"));
    rig.session.wait_recent_writes_for_test();
    assert_eq!(recent(&rig), vec![other.clone(), p0.clone()]);

    // まだ 2 件の結果が戻っていないとき、1 件目の結果 (他の操作を当てる前の一覧) では置き換えない
    rig.session
        .apply_recent_result_for_test(2, Ok(list_with(&[p0.as_path()])));
    assert_eq!(recent(&rig), vec![other.clone(), p0.clone()]);

    // 最後の結果が戻ったときは、読み直した一覧で置き換える
    rig.session
        .apply_recent_result_for_test(1, Ok(list_with(&[p0.as_path()])));
    assert_eq!(recent(&rig), vec![p0]);
}

#[test]
fn a_failed_write_keeps_the_current_list() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    rig.session.wait_recent_writes_for_test();

    rig.session
        .apply_recent_result_for_test(1, Err(RecentWriteError));

    assert_eq!(recent(&rig), vec![p0]);
}

// ---- 読めないときに上書きしない (feature doc f171。 ID は `## 検証項目`) ----

/// 切り替えのある間、`recent_projects.json` の読み出しだけを `error` で失敗させる設定フォルダのファイル操作。
/// ほかは実ファイル。
struct UnreadableListFs {
    unreadable: AtomicBool,
    error: fn() -> io::Error,
}

impl UnreadableListFs {
    fn new(error: fn() -> io::Error) -> Arc<UnreadableListFs> {
        Arc::new(UnreadableListFs {
            unreadable: AtomicBool::new(false),
            error,
        })
    }

    fn set_unreadable(&self, value: bool) {
        self.unreadable.store(value, Ordering::SeqCst);
    }
}

impl SettingsFs for UnreadableListFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if path
            .file_name()
            .is_some_and(|name| name == RECENT_PROJECTS_FILE)
            && self.unreadable.load(Ordering::SeqCst)
        {
            return Err((self.error)());
        }
        RealSettingsFs.read(path)
    }
}

/// Windows の共有違反 (OS エラー 32)。
fn sharing_violation() -> io::Error {
    io::Error::from_raw_os_error(32)
}

fn permission_denied() -> io::Error {
    io::Error::from(io::ErrorKind::PermissionDenied)
}

fn rig_with_settings_fs(fs: &Arc<UnreadableListFs>) -> Rig {
    Rig::with(RigOptions {
        settings_fs: Some(Arc::clone(fs) as Arc<dyn SettingsFs>),
        ..RigOptions::default()
    })
}

/// 同じ設定フォルダのまま、`fs` を使う新しいセッションに差し替える (起動し直し)。
fn restart(rig: &mut Rig, fs: &Arc<UnreadableListFs>) {
    let mut config = crate::test_support::config(rig.tmp.cache_dir());
    config.output = Arc::new(rig.fake.clone());
    config.settings_fs = Arc::clone(fs) as Arc<dyn SettingsFs>;
    rig.session = Session::new(config);
    rig.session.wait_audio_idle();
}

#[test]
fn an_unreadable_list_keeps_the_previous_entries_on_screen_and_in_the_file() {
    let fs = UnreadableListFs::new(sharing_violation);
    let mut rig = rig_with_settings_fs(&fs);
    let p0 = rig.p0();
    assert_eq!(stored(&mut rig), vec![p0.clone()]);

    fs.set_unreadable(true);
    let other = rig.dir("other.voxproj");
    let events = rig.save(&rig.dir("other"));

    assert_eq!(events, vec![saved(&other)]);
    assert_eq!(recent(&rig), vec![other.clone(), p0.clone()]);
    rig.session.wait_recent_writes_for_test();
    assert_eq!(rig.session.poll(), vec![]);
    assert_eq!(recent(&rig), vec![other.clone(), p0.clone()]);
    assert_eq!(stored(&mut rig), vec![p0.clone()]);

    fs.set_unreadable(false);
    let third = rig.dir("third.voxproj");
    assert_eq!(rig.save(&rig.dir("third")), vec![saved(&third)]);

    assert_eq!(
        stored(&mut rig),
        vec![third.clone(), other.clone(), p0.clone()]
    );
    assert_eq!(recent(&rig), vec![third, other, p0]);
}

#[test]
fn remove_and_clear_during_an_unreadable_list_stay_on_screen_and_are_written_later() {
    for clear in [false, true] {
        let fs = UnreadableListFs::new(permission_denied);
        let mut rig = rig_with_settings_fs(&fs);
        let p0 = rig.p0();
        let other = rig.dir("other.voxproj");
        rig.save(&rig.dir("other"));
        assert_eq!(
            stored(&mut rig),
            vec![other.clone(), p0.clone()],
            "clear={clear}"
        );

        fs.set_unreadable(true);
        if clear {
            rig.session.clear_recent_projects();
        } else {
            rig.session.remove_recent_project(&other);
        }
        let shown = if clear { vec![] } else { vec![p0.clone()] };
        assert_eq!(recent(&rig), shown, "clear={clear}");
        rig.session.wait_recent_writes_for_test();
        assert_eq!(rig.session.poll(), vec![], "clear={clear}");
        assert_eq!(recent(&rig), shown, "clear={clear}");
        assert_eq!(
            stored(&mut rig),
            vec![other.clone(), p0.clone()],
            "clear={clear}"
        );

        fs.set_unreadable(false);
        let third = rig.dir("third.voxproj");
        rig.save(&rig.dir("third"));

        let expected = if clear { vec![third] } else { vec![third, p0] };
        assert_eq!(stored(&mut rig), expected, "clear={clear}");
        assert_eq!(recent(&rig), expected, "clear={clear}");
    }
}

#[test]
fn a_list_unreadable_at_startup_comes_back_with_the_next_operation() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    // 読めない間に何もしない場合と、プロジェクトを開く場合
    for open_while_unreadable in [false, true] {
        let case = format!("open_while_unreadable={open_while_unreadable}");
        let mut rig = Rig::new();
        let p0 = rig.p0();
        assert_eq!(stored(&mut rig), vec![p0.clone()], "{case}");
        let fs = UnreadableListFs::new(permission_denied);
        fs.set_unreadable(true);

        restart(&mut rig, &fs);

        assert_eq!(recent(&rig), Vec::<PathBuf>::new(), "{case}");
        if open_while_unreadable {
            let events = rig.open(&s4);
            assert_eq!(project_events(&events), vec![opened(&s4)], "{case}");
            rig.session.wait_recent_writes_for_test();
            assert_eq!(rig.session.poll(), vec![], "{case}");
            assert_eq!(recent(&rig), vec![s4.clone()], "{case}");
            assert_eq!(stored(&mut rig), vec![p0.clone()], "{case}");
        }

        fs.set_unreadable(false);
        let other = rig.dir("other.voxproj");
        assert_eq!(rig.save(&rig.dir("other")), vec![saved(&other)], "{case}");

        let expected = if open_while_unreadable {
            vec![other, s4.clone(), p0]
        } else {
            vec![other, p0]
        };
        assert_eq!(stored(&mut rig), expected, "{case}");
        assert_eq!(recent(&rig), expected, "{case}");
    }
}
