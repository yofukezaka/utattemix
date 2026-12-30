//! 開くジョブの最中の終了の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-25-f187-edit-during-save.md` の検証項目 D13)。 保存で中に置く音源を
//! 写せなかったために終了をやめる場合 (f223) も同じに扱う。
//!
//! 開くジョブは `ScriptFs` で音源の読み取りの前に、保存は書き込みの前に止める。 期待値は literal で書く。 音量は、
//! 保存済みのプロジェクト「p0」の上の編集が -3 dB、保存の最中の編集が -6 dB、開く「other」が 2 dB。

use std::thread::JoinHandle;

use eframe::egui::Key;
use vox_core::JobKind;
use vox_core::test_doubles::project_fs::{Op, ScriptFs};

use super::autosave::{lock_is_free, recovering_scene};
use super::edit_during_save::{Entrance, Progress, saved_scene, stayed};
use super::project::CONFIRM;
use super::source_not_saved::{LEAD_MESSAGE, LeadFile, lead_scene};
use super::*;

const CLOSE_ENTRANCES: [Entrance; 2] = [Entrance::WindowClose, Entrance::MenuQuit];

/// 保存の後に終了を確かめる時点の、開くジョブの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// 音源の読み取りの前で止まっている。
    Running,
    /// 開き終えて、差し替えを待っている。
    Waiting,
}

const OPENINGS: [Opening; 2] = [Opening::Running, Opening::Waiting];

/// 終了の選び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// 終了の確認の「保存する」の保存を挟む。
    ClosingSave,
    /// Ctrl+S の保存の最中に終了を選ぶ。
    PlainSave,
}

const WAYS: [Way; 2] = [Way::ClosingSave, Way::PlainSave];

/// 「other」を開くジョブを始め、音源の読み取りの前で止める。
fn begin_opening(fixture: &mut Fixture, fs: &ScriptFs) -> Arc<StopHandle> {
    let open = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.choose_entrance(Entrance::Open);
    fixture.click_button("保存しない");
    open.wait_arrived();
    fixture.harness.run();
    open
}

/// 「p0」に保存した後に音量を -3 dB にして、「other」を開くジョブを止めた場面。
fn opening_scene(label: &str) -> (Fixture, Arc<ScriptFs>, Arc<StopHandle>) {
    let (mut fixture, fs) = saved_scene(label);
    let open = begin_opening(&mut fixture, &fs);
    (fixture, fs, open)
}

/// 開くジョブの後の、まだ差し替えも終了もしていない状態 (フォルダの選択は、開くジョブを始めるときの 1 回)。
fn kept(volume: f64, opening: bool) -> Progress {
    Progress {
        folder_calls: 1,
        opening,
        ..stayed(volume)
    }
}

/// 開くジョブを、少し後に別のスレッドから再開する。 終了はジョブが終わるのを UI スレッドで待つので、止めたままでは
/// 戻れない。 遅れは待っている最中に再開させるためのもので、先に再開されても結果は同じ。
fn release_later(stop: &Arc<StopHandle>) -> JoinHandle<()> {
    let stop = Arc::clone(stop);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        stop.release();
    })
}

impl Fixture {
    /// 終了を `way` で選び、保存を書き込みの前で止める。
    #[track_caller]
    fn close_and_stop_save(
        &mut self,
        fs: &ScriptFs,
        way: Way,
        entrance: Entrance,
    ) -> Arc<StopHandle> {
        match way {
            Way::ClosingSave => self.save_then(fs, entrance),
            Way::PlainSave => {
                let stop = self.start_plain_save(fs);
                self.choose_entrance(entrance);
                stop
            }
        }
    }

    /// 開くジョブを再開して、差し替えを待つ状態まで進める。
    #[track_caller]
    fn finish_opening(&mut self, open: &StopHandle) {
        open.release();
        self.step_until("開くジョブが完了しない", |f| {
            f.session().has_pending_replacement()
        });
    }

    /// 確認を Esc (「キャンセル」と同じ) で閉じる。 ジョブの行にも「キャンセル」があるため、ボタンは押さない。
    /// 開くジョブが止まっていれば再開して、ジョブが終わるまで待つ。
    #[track_caller]
    fn cancel_and_finish_jobs(&mut self, open: &StopHandle) {
        self.harness.key_press(Key::Escape);
        self.harness.run();
        open.release();
        self.wait_jobs_and_reopen();
        self.harness.run_steps(5);
    }

    /// 開くのをやめて、今のプロジェクトと編集が残っている。
    #[track_caller]
    fn assert_kept(&self, what: &str) {
        assert!(!self.has_label(CONFIRM), "{what}");
        assert_eq!(self.progress(), kept(-6.0, false), "{what}");
        assert_eq!(
            self.project_line().as_deref(),
            Some("プロジェクト: p0.voxproj (未保存の変更あり)"),
            "{what}"
        );
        assert!(self.error_messages().is_empty(), "{what}: エラーは出ない");
    }
}

/// 終了を `way` で選んで、保存の最中に -6 dB にし、保存の後の確認と「キャンセル」まで確かめる。
#[track_caller]
fn assert_edit_abandons_the_opening(way: Way, entrance: Entrance, opening: Opening) {
    let what = format!("{way:?} {entrance:?} {opening:?}");
    let (mut fixture, fs, open) = opening_scene("cwo-edit");
    let save = fixture.close_and_stop_save(&fs, way, entrance);
    fixture.set_volume(-6.0);
    if opening == Opening::Waiting {
        fixture.finish_opening(&open);
    }

    fixture.finish_save(&save);

    assert!(fixture.has_label(CONFIRM), "{what}: 保存の後の確認");
    // 動いているジョブは、結果を受け取るまで開いている最中に数える
    let still_opening = opening == Opening::Running;
    assert_eq!(fixture.progress(), kept(-6.0, still_opening), "{what}");

    fixture.cancel_and_finish_jobs(&open);

    fixture.assert_kept(&what);
}

#[test]
fn d13_an_edit_during_the_closing_save_abandons_the_opening() {
    for entrance in CLOSE_ENTRANCES {
        for opening in OPENINGS {
            assert_edit_abandons_the_opening(Way::ClosingSave, entrance, opening);
        }
    }
}

#[test]
fn d13_closing_during_a_plain_save_abandons_the_opening() {
    for entrance in CLOSE_ENTRANCES {
        for opening in OPENINGS {
            assert_edit_abandons_the_opening(Way::PlainSave, entrance, opening);
        }
    }
}

#[test]
fn d13_without_edits_the_app_closes_without_replacing() {
    for way in WAYS {
        for opening in OPENINGS {
            let what = format!("{way:?} {opening:?}");
            let (mut fixture, fs, open) = opening_scene("cwo-same");
            let save = fixture.close_and_stop_save(&fs, way, Entrance::WindowClose);
            let releaser = match opening {
                Opening::Running => Some(release_later(&open)),
                Opening::Waiting => {
                    fixture.finish_opening(&open);
                    None
                }
            };

            fixture.finish_save(&save);

            assert!(!fixture.has_label(CONFIRM), "{what}: 確認は出ない");
            let quit = Progress {
                quitting: true,
                ..kept(-3.0, false)
            };
            assert_eq!(fixture.progress(), quit, "{what}: 差し替えずに終了");
            if let Some(releaser) = releaser {
                releaser.join().unwrap();
            }
        }
    }
}

#[test]
fn d13_a_recovery_keeps_its_folder() {
    for opening in OPENINGS {
        let what = format!("{opening:?}");
        let (mut fixture, folder, fs, open) = recovering_scene("cwo-recover");
        // 復旧の最中に読み込んだトラックで、未保存の変更にする
        let path = fixture.write_a();
        fixture.start_load("カラオケ音源", &path);
        fixture.step_until("読み込みが終わらない", |f| {
            !f.session()
                .jobs()
                .iter()
                .any(|job| job.kind == JobKind::Load)
        });
        let saved_dir = fixture.tmp.path().join("saved");
        fixture.dialog.push_save(Some(saved_dir));
        fixture.request_close();
        assert!(fixture.has_label(CONFIRM), "{what}: 終了の確認");
        let save = fixture.press_save_and_stop(&fs, Op::CreateNew);
        fixture.set_volume(-6.0);
        if opening == Opening::Waiting {
            fixture.finish_opening(&open);
        }

        fixture.finish_save(&save);

        assert!(fixture.has_label(CONFIRM), "{what}: 保存の後の確認");
        fixture.cancel_and_finish_jobs(&open);

        assert!(!fixture.session().recovery_in_progress(), "{what}");
        assert!(!fixture.session().is_opening(), "{what}");
        assert_eq!(fixture.track_count(), 1, "{what}");
        assert_eq!(fixture.volume(), -6.0, "{what}");
        assert_eq!(
            fixture.project_line().as_deref(),
            Some("プロジェクト: saved.voxproj (未保存の変更あり)"),
            "{what}"
        );
        assert!(fixture.error_messages().is_empty(), "{what}");
        assert!(folder.join("project.json").exists(), "{what}: 元のフォルダ");
        assert!(lock_is_free(&folder.join("session.lock")), "{what}");

        let next = fixture.restart("cwo-recover-next");
        assert!(next.proposal_shown(), "{what}: また提案される");
    }
}

#[test]
fn d13_a_close_in_the_frame_the_save_ends_does_not_replace() {
    let (mut fixture, fs) = saved_scene("cwo-frame");
    // 保存の後の掃除のスレッドも `fs` を持つので、数える前に終わるのを待つ
    fixture.step_until("掃除が終わらない", |f| {
        f.session().source_cleanups_idle_for_test()
    });
    let idle = Arc::strong_count(&fs);
    let open = begin_opening(&mut fixture, &fs);
    let save = fixture.start_plain_save(&fs);
    fixture.set_volume(-6.0);
    fixture.finish_opening(&open);

    // 描画せずに、保存のスレッドが終わるのを待つ。 スレッドは `fs` を手放した直後に結果を送る
    // 結果が送られる前に次の描画になっても期待は同じ (同じフレームの経路を通らないだけ)
    assert!(Arc::strong_count(&fs) > idle, "前提: 保存のスレッドがある");
    save.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while Arc::strong_count(&fs) > idle {
        assert!(Instant::now() < deadline, "保存が終わらない");
        std::thread::yield_now();
    }
    std::thread::sleep(Duration::from_millis(200));
    fixture.push_close();
    fixture.harness.step();
    fixture.harness.run();

    assert_eq!(fixture.label_count(CONFIRM), 1, "確認が出る");
    assert_eq!(fixture.progress(), kept(-6.0, false), "差し替わらない");
}

#[test]
fn d13_a_close_during_a_failed_plain_save_abandons_the_opening() {
    for opening in OPENINGS {
        let what = format!("{opening:?}");
        let (mut fixture, fs, open) = opening_scene("cwo-plain-fail");
        fs.fail(
            Op::Rename,
            "project.json.tmp",
            io::ErrorKind::PermissionDenied,
            1,
        );
        let save = fixture.close_and_stop_save(&fs, Way::PlainSave, Entrance::WindowClose);
        fixture.set_volume(-6.0);
        if opening == Opening::Waiting {
            fixture.finish_opening(&open);
        }

        fixture.finish_save(&save);

        assert_eq!(fixture.error_messages().len(), 1, "{what}: 保存の失敗");
        assert!(fixture.has_label(CONFIRM), "{what}: 終了の確認");
        let still_opening = opening == Opening::Running;
        assert_eq!(fixture.progress(), kept(-6.0, still_opening), "{what}");

        fixture.cancel_and_finish_jobs(&open);

        assert!(!fixture.has_label(CONFIRM), "{what}");
        assert_eq!(
            fixture.progress(),
            kept(-6.0, false),
            "{what}: 差し替わらない"
        );
        assert_eq!(
            fixture.project_line().as_deref(),
            Some("プロジェクト: p0.voxproj (未保存の変更あり)"),
            "{what}"
        );
        assert_eq!(
            fixture.error_messages().len(),
            1,
            "{what}: 開くエラーは出ない"
        );
    }
}

#[test]
fn f006_a_failed_closing_save_still_replaces() {
    for opening in OPENINGS {
        let what = format!("{opening:?}");
        let (mut fixture, fs, open) = opening_scene("cwo-fail");
        fs.fail(
            Op::Rename,
            "project.json.tmp",
            io::ErrorKind::PermissionDenied,
            1,
        );
        let save = fixture.close_and_stop_save(&fs, Way::ClosingSave, Entrance::WindowClose);
        if opening == Opening::Waiting {
            fixture.finish_opening(&open);
        }

        fixture.finish_save(&save);
        open.release();
        fixture.wait_jobs_and_reopen();
        fixture.harness.run_steps(5);

        assert_eq!(fixture.error_messages().len(), 1, "{what}: 保存の失敗");
        assert!(!fixture.has_label(CONFIRM), "{what}");
        assert_eq!(fixture.progress(), kept(2.0, false), "{what}: 差し替わる");
        assert_eq!(
            fixture.project_line().as_deref(),
            Some("プロジェクト: other.voxproj"),
            "{what}"
        );
    }
}

/// 写せない音源のある「p」を開いて音量を -3 dB にしてから、「other」を開くジョブを止め、終了を `way` で選んで、
/// 保存を書き込みの前で止めた場面。 `edit` があれば、保存の最中に音量をその値にする。 保存を終えるまで進める。
#[track_caller]
fn stop_closing_for_an_unsaved_source(
    way: Way,
    entrance: Entrance,
    opening: Opening,
    edit: Option<f64>,
) -> (Fixture, Arc<StopHandle>) {
    let (mut fixture, fs) = lead_scene("cwo-source", LeadFile::RemovedAfterOpening);
    let open = begin_opening(&mut fixture, &fs);
    let save = fixture.close_and_stop_save(&fs, way, entrance);
    if let Some(volume) = edit {
        fixture.set_volume(volume);
    }
    if opening == Opening::Waiting {
        fixture.finish_opening(&open);
    }

    fixture.finish_save(&save);

    (fixture, open)
}

/// 開くジョブを再開して、終わるまで進める。
#[track_caller]
fn finish_jobs(fixture: &mut Fixture, open: &StopHandle) {
    open.release();
    fixture.wait_jobs_and_reopen();
    fixture.harness.run_steps(5);
}

#[test]
fn f223_an_edit_left_after_stopping_the_close_abandons_the_opening() {
    for way in WAYS {
        for entrance in CLOSE_ENTRANCES {
            for opening in OPENINGS {
                let what = format!("{way:?} {entrance:?} {opening:?}");
                let (mut fixture, open) =
                    stop_closing_for_an_unsaved_source(way, entrance, opening, Some(-6.0));

                finish_jobs(&mut fixture, &open);

                assert_eq!(fixture.error_messages(), [LEAD_MESSAGE], "{what}");
                assert!(!fixture.has_label(CONFIRM), "{what}");
                assert_eq!(fixture.progress(), kept(-6.0, false), "{what}");
                assert_eq!(
                    fixture.project_line().as_deref(),
                    Some("プロジェクト: p.voxproj (未保存の変更あり)"),
                    "{what}"
                );
            }
        }
    }
}

#[test]
fn f223_without_edits_stopping_the_close_still_replaces() {
    for way in WAYS {
        for entrance in CLOSE_ENTRANCES {
            for opening in OPENINGS {
                let what = format!("{way:?} {entrance:?} {opening:?}");
                let (mut fixture, open) =
                    stop_closing_for_an_unsaved_source(way, entrance, opening, None);

                finish_jobs(&mut fixture, &open);

                assert_eq!(fixture.error_messages(), [LEAD_MESSAGE], "{what}");
                assert!(!fixture.has_label(CONFIRM), "{what}");
                assert_eq!(fixture.progress(), kept(2.0, false), "{what}: 差し替わる");
                assert_eq!(
                    fixture.project_line().as_deref(),
                    Some("プロジェクト: other.voxproj"),
                    "{what}"
                );
            }
        }
    }
}

#[test]
fn f223_a_drag_left_when_the_close_stops_is_committed_and_abandons_the_opening() {
    for way in WAYS {
        for opening in OPENINGS {
            let what = format!("{way:?} {opening:?}");
            let (mut fixture, fs) = lead_scene("cwo-drag", LeadFile::RemovedAfterOpening);
            fixture.show_detail();
            fixture.click_row(0);
            let open = begin_opening(&mut fixture, &fs);
            let save = fixture.close_and_stop_save(&fs, way, Entrance::WindowClose);
            let (press, to) = (fixture.volume_pos(-3.0), fixture.volume_pos(-12.0));
            fixture.hold_drag(press, &[to]);
            assert!(fixture.session().in_transaction(), "{what}: 前提");
            if opening == Opening::Waiting {
                fixture.finish_opening(&open);
            }

            fixture.finish_save(&save);
            finish_jobs(&mut fixture, &open);

            assert_eq!(fixture.error_messages(), [LEAD_MESSAGE], "{what}");
            assert!(!fixture.session().in_transaction(), "{what}");
            assert_eq!(fixture.volume_text(), "-12.0", "{what}");
            assert_eq!(
                fixture.project_line().as_deref(),
                Some("プロジェクト: p.voxproj (未保存の変更あり)"),
                "{what}"
            );
        }
    }
}
