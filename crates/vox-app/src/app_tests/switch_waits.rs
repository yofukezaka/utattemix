//! 切り替えが、ほかの確認の画面、復旧、終了、読み直しと重なるときの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-30-f251-edit-during-open.md` の検証項目 T10〜T19)。
//!
//! 開くジョブは `ScriptFs` で音源の読み取りの前に、保存は書き込みの前に、読み直しは `project.json` の読み取りの前に
//! 止める。 期待値は literal で書く。 音量は、保存済みの「p0」が 0.0、開く「other」が 2.0、開いている途中の編集が
//! -6.0、その後の編集が -9.0。 復旧する内容は -3.0 と -6.0 の 2 トラック。

use eframe::egui::Key;
use vox_core::JobKind;
use vox_core::test_doubles::project_fs::{Op, ScriptFs};

use super::autosave::{lock_is_free, recovering_scene, recovery_scene};
use super::edit_during_save::{Entrance, untitled_scene};
use super::overwrite_manual::scripted_fixture;
use super::project::{CONFIRM, accepts_close, cannot_open_message, json_field, make_project};
use super::source_not_saved::{LEAD_MESSAGE, generated_project};
use super::switch_confirm::{
    CANCEL, DISCARD, SAVE, Scene, Way, begin_opening, overwrite_project_question, question,
    reopened_volume, saved_p0,
};
use super::*;

const CLOSE_ENTRANCES: [Entrance; 2] = [Entrance::WindowClose, Entrance::MenuQuit];

/// 開いている途中の操作をする時点の、開くジョブの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// 音源の読み取りの前で止まっている。
    Running,
    /// 開き終えて、切り替えを待っている。
    Waiting,
}

const OPENINGS: [Opening; 2] = [Opening::Running, Opening::Waiting];

impl Scene {
    /// 開くジョブを再開して、切り替えを待つ状態まで進める。
    #[track_caller]
    fn finish_reading(&mut self) {
        self.open.release();
        self.wait_jobs_and_reopen();
        assert!(
            self.session().has_pending_replacement(),
            "切り替えを待っている"
        );
    }

    /// Esc (「キャンセル」と同じ) で、出ている確認を閉じる。 ジョブの行にも「キャンセル」があるため、ボタンは押さない。
    fn escape(&mut self) {
        self.harness.key_press(Key::Escape);
        self.harness.run();
        self.harness.run_steps(3);
    }

    /// 時間ルーラーで範囲を選ぶ。 範囲選択は差し替わると消えるので、開くのをやめて今のプロジェクトに残った場合と
    /// 見分けられる。
    #[track_caller]
    fn select_range(&mut self) {
        let (from, to) = (self.ruler_pos(25.0), self.ruler_pos(50.0));
        self.drag(from, to);
        assert!(self.app().selection().is_some(), "前提: 範囲選択");
    }

    fn shutting_down(&self) -> bool {
        self.app().shutting_down_for_test()
    }
}

const EXPORT_QUESTION: &str = "「mix.wav」はすでにあります。 上書きしますか？";

/// 「mix.wav」がすでにある場所へ、書き出しを始める。
#[track_caller]
fn start_export_over_mix(fixture: &mut Fixture) {
    fixture.open_export();
    fixture.tmp.write("mix.wav", b"old");
    let dest = fixture.tmp.path().join("mix");
    fixture.dialog.push_export(Some(dest));
    fixture.press_export_button("書き出す…");
}

// ---- T10: ほかの確認の画面を待つ ----

/// 開いている途中に出せる、閉じるのを待つ画面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Closing,
    ProjectOverwrite,
    ExportOverwrite,
    ManualOverwrite,
}

const DIALOGS: [Dialog; 4] = [
    Dialog::Closing,
    Dialog::ProjectOverwrite,
    Dialog::ExportOverwrite,
    Dialog::ManualOverwrite,
];

/// 手で直した音符を持つ長さ 10 秒のボーカル (音量 0.0) を「p0」に保存してから、「other」を開いている途中の場面。
/// 別のプロジェクト「song」もある。 `discard` なら、音量を -3.0 にして、開く前の確認の「保存しない」で開く。
#[track_caller]
fn dialog_scene(discard: bool) -> Scene {
    let (mut fixture, fs) = scripted_fixture("sw-t10", |tmp| {
        let a = tmp.write("a.wav", &l1_wav());
        make_project(tmp.path(), "other", &[&a], &[2.0]);
        make_project(tmp.path(), "song", &[&a], &[]);
    });
    fixture.save_as("p0");
    if discard {
        fixture.set_volume(-3.0);
    }
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    Scene::plain(fixture, fs, open)
}

/// `dialog` を開いて、その画面の問いの文を返す。
#[track_caller]
fn show_dialog(scene: &mut Scene, dialog: Dialog) -> String {
    let asked = match dialog {
        Dialog::Closing => {
            scene.request_close();
            CONFIRM.to_string()
        }
        Dialog::ProjectOverwrite => {
            let song = scene.tmp.path().join("song.voxproj");
            scene.dialog.push_save(Some(song.clone()));
            scene.file_item("名前を付けて保存…");
            let asked = overwrite_project_question(&song);
            scene.step_until("上書きの確認が出ない", |f| f.has_label(&asked));
            asked
        }
        Dialog::ExportOverwrite => {
            start_export_over_mix(scene);
            scene.wait_for_overwrite_question("mix.wav");
            EXPORT_QUESTION.to_string()
        }
        Dialog::ManualOverwrite => {
            scene.open_overwrite();
            "手で直した音符も補正しますか？".to_string()
        }
    };
    assert!(scene.has_label(&asked), "{dialog:?}: 画面が開く");
    asked
}

#[test]
fn t10_the_switch_waits_until_the_other_dialog_is_closed() {
    for dialog in DIALOGS {
        for edited in [true, false] {
            let what = format!("{dialog:?} {edited}");
            // 終了の確認は、未保存の変更がないと出ないので、「保存しない」で開き始める
            let discard = dialog == Dialog::Closing && !edited;
            let mut scene = dialog_scene(discard);
            if edited {
                scene.set_volume(-6.0);
            }
            let volume = scene.volume();
            let asked = show_dialog(&mut scene, dialog);

            scene.finish_reading();
            scene.harness.run_steps(5);

            assert!(scene.has_label(&asked), "{what}: 閉じない");
            assert!(!scene.has_label(&question("other.voxproj")), "{what}");
            assert!(scene.session().has_pending_replacement(), "{what}");
            assert_eq!(scene.volume(), volume, "{what}: 切り替えない");

            scene.escape();

            assert!(!scene.has_label(&asked), "{what}: 閉じた");
            assert_eq!(
                scene.has_label(&question("other.voxproj")),
                edited,
                "{what}: 閉じた後"
            );
            if edited {
                assert_eq!(scene.volume(), -6.0, "{what}");
            } else {
                scene.wait_switched();
                assert_eq!(scene.volume(), 2.0, "{what}: 切り替わる");
            }
        }
    }
}

#[test]
fn t10_the_error_window_does_not_hold_the_switch() {
    for edited in [true, false] {
        let mut scene = Scene::opening("sw-t10-error");
        let missing = scene.tmp.path().join("missing.wav");
        scene.start_load("カラオケ音源", &missing);
        scene.step_until("エラーが出ない", |f| !f.error_messages().is_empty());
        if edited {
            scene.set_volume(-6.0);
            scene.assert_asks(-6.0, "エラーのウィンドウがある");
        } else {
            scene.assert_switches("エラーのウィンドウがある");
        }
        assert_eq!(scene.error_messages().len(), 1, "{edited}");
    }
}

// ---- T11: 順番を待つ書き出し先の確認 ----

/// 「キャンセル」で切り替えの確認を閉じると、待っていた書き出し先の確認が出る。
#[track_caller]
fn assert_switch_question_first(scene: &mut Scene) {
    assert!(scene.has_label(&question("other.voxproj")), "切り替えが先");
    assert!(!scene.asks_to_overwrite("mix.wav"));
    scene.harness.run_steps(5);
    assert!(!scene.asks_to_overwrite("mix.wav"));

    scene.escape();

    assert!(!scene.has_label(&question("other.voxproj")));
    assert!(scene.asks_to_overwrite("mix.wav"), "書き出し先の確認");
    assert_eq!(scene.volume(), -6.0);
}

#[test]
fn t11_the_switch_question_comes_before_a_waiting_export_question() {
    let mut scene = Scene::opening("sw-t11");
    let fs = Arc::clone(&scene.fs);
    let save = scene.start_plain_save(&fs);
    scene.set_volume(-6.0);
    scene.open.release();
    scene.step_until("開き終わらない", |f| {
        f.session().has_pending_replacement()
    });
    // 保存を待つ間に、上書きの確認が要ると分かる
    start_export_over_mix(&mut scene);
    scene.step_until("書き出しのジョブが終わらない", |f| {
        !f.session().has_running_jobs()
    });
    scene.harness.run_steps(5);
    assert!(!scene.asks_to_overwrite("mix.wav"), "順番を待つ");
    assert!(!scene.has_label(&question("other.voxproj")), "保存の最中");

    scene.finish_save(&save);
    scene.wait_jobs();

    assert_switch_question_first(&mut scene);
}

#[test]
fn t11_results_arriving_in_the_same_frame_ask_about_the_switch_first() {
    let mut scene = Scene::opening("sw-t11-frame");
    scene.set_volume(-6.0);
    let checking = scene.fs.stop(Op::TryExists, "mix.wav");
    let checking = scene.guard(checking);
    start_export_over_mix(&mut scene);
    checking.wait_arrived();
    assert_eq!(scene.session().delivered_job_count_for_test(), 0, "前提");

    // 描画せずに再開して、2 つの結果がそろってから描画する
    scene.open.release();
    checking.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while scene.session().delivered_job_count_for_test() < 2 {
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    scene.harness.step();
    scene.harness.run();

    assert_switch_question_first(&mut scene);
}

// ---- T12: 復旧の「キャンセル」と保存の失敗 ----

/// 復旧の途中に、音源を読み込んで音量を -6.0 にし、開き終えて切り替えの確認が出た場面。 返すのは、画面、元の
/// セッションのフォルダ、ファイル操作。
#[track_caller]
fn asking_in_a_recovery(label: &str) -> (super::autosave::AutoFixture, PathBuf, Arc<ScriptFs>) {
    let (mut fixture, folder, fs, open) = recovering_scene(label);
    edit_during_the_recovery(&mut fixture);
    open.release();
    fixture.wait_jobs_and_reopen();
    assert!(fixture.has_label(&question("song.voxproj")), "確認");
    (fixture, folder, fs)
}

/// 復旧の最中に `a.wav` を読み込んで、音量を -6.0 にする。
fn edit_during_the_recovery(fixture: &mut Fixture) {
    let a = fixture.write_a();
    fixture.start_load("カラオケ音源", &a);
    fixture.step_until("読み込みが終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Load)
    });
    fixture.set_volume(-6.0);
}

fn volumes(fixture: &Fixture) -> Vec<f64> {
    fixture
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.volume_db)
        .collect()
}

#[test]
fn t12_an_abandoned_recovery_keeps_the_autosave() {
    for save_fails in [false, true] {
        let what = format!("save_fails={save_fails}");
        let (mut fixture, folder, fs) = asking_in_a_recovery("sw-t12");

        if save_fails {
            fs.fail(
                Op::Rename,
                "project.json.tmp",
                io::ErrorKind::PermissionDenied,
                1,
            );
            let saved = fixture.tmp.path().join("saved");
            fixture.dialog.push_save(Some(saved));
            fixture.click_button(SAVE);
            fixture.wait_saved();
        } else {
            fixture.click_button(CANCEL);
        }
        fixture.harness.run_steps(5);

        assert!(!fixture.has_label(&question("song.voxproj")), "{what}");
        assert!(!fixture.session().recovery_in_progress(), "{what}");
        assert!(!fixture.session().is_opening(), "{what}");
        assert_eq!(volumes(&fixture), [-6.0], "{what}: 今のまま");
        assert_eq!(
            fixture.error_messages().len(),
            usize::from(save_fails),
            "{what}"
        );
        assert!(folder.join("project.json").exists(), "{what}: 元のフォルダ");
        assert!(lock_is_free(&folder.join("session.lock")), "{what}");
        assert!(!fixture.proposal_shown(), "{what}: この起動では出さない");

        let next = fixture.restart("sw-t12-next");
        assert!(next.proposal_shown(), "{what}: また提案される");
    }
}

#[test]
fn t12_saving_or_discarding_switches_to_the_recovered_content() {
    for answer in [SAVE, DISCARD] {
        let mut scene = Scene::asking("sw-t12-switch", Way::Recover);
        if answer == SAVE {
            let saved = scene.tmp.path().join("saved");
            scene.dialog.push_save(Some(saved));
        }

        scene.click_button(answer);
        scene.wait_switched();

        assert_eq!(volumes(&scene), [-3.0, -6.0], "{answer}");
        assert_eq!(
            scene.project_line().as_deref(),
            Some("プロジェクト: song.voxproj (未保存の変更あり)"),
            "{answer}"
        );
        assert!(!scene.session().recovery_in_progress(), "{answer}");
    }
}

// ---- T13: 復旧の前の変更と、元の場所への保存 ----

#[test]
fn t13_changes_made_before_recovering_are_asked_about() {
    let mut fixture = recovery_scene("sw-t13-before", Vec::new());
    // 提案の表示中は画面から操作できないため、読み込みはセッションの API で行う
    let a = fixture.write_a();
    fixture.session_mut().start_load(TrackRole::CoverVocal, a);
    fixture.wait_jobs_and_reopen();
    assert!(fixture.session().is_dirty(), "前提: 未保存の変更");

    fixture.recover();
    fixture.step_until("確認が出ない", |f| {
        f.has_label(&question("song.voxproj"))
    });

    assert_eq!(volumes(&fixture), [0.0], "切り替えない");
}

#[test]
fn t13_saving_to_the_original_place_does_not_read_it_again() {
    let (mut fixture, _folder, _fs, open) = recovering_scene("sw-t13-save");
    edit_during_the_recovery(&mut fixture);
    let song = fixture.tmp.path().join("song");
    fixture.dialog.push_save(Some(song));
    let song = fixture.tmp.path().join("song.voxproj");
    fixture.ctrl_s();
    fixture.wait_saved();
    assert_eq!(json_field(&song, "volume_db"), "-6.0", "前提: 保存した");

    open.release();
    // 切り替えた後の、強制の自動保存の終わりまで待つ
    fixture.wait_recovered_and_reopen();

    assert!(!fixture.has_label(&question("song.voxproj")));
    assert!(!fixture.session().is_opening());
    assert_eq!(volumes(&fixture), [-3.0, -6.0], "復旧した内容");
    // 復旧として開いたので、プロジェクトは元の場所で、未保存のまま
    assert_eq!(
        fixture.project_line().as_deref(),
        Some("プロジェクト: song.voxproj (未保存の変更あり)")
    );
}

// ---- T14: 終了をやめた後 ----

/// 終了のやめ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quit {
    /// 終了の確認の「キャンセル」。
    Cancelled,
    /// 終了の保存の失敗。
    SaveFailed,
    /// 保存先を選ばない。
    NoFolder,
}

const QUITS: [Quit; 3] = [Quit::Cancelled, Quit::SaveFailed, Quit::NoFolder];

/// 「other」を開いている途中に音量を -6.0 にした場面。 `NoFolder` では、今のプロジェクトは一度も保存していない。
#[track_caller]
fn edited_before_quitting(quit: Quit) -> Scene {
    let mut scene = if quit == Quit::NoFolder {
        let (mut fixture, fs, _song) = untitled_scene("sw-t14-untitled");
        let open = begin_opening(&mut fixture, &fs, Entrance::Open);
        Scene::plain(fixture, fs, open)
    } else {
        Scene::opening("sw-t14")
    };
    scene.set_volume(-6.0);
    scene
}

/// 終了を選んで、終了の確認を `quit` で閉じ、終了をやめる。 `Waiting` なら、確認の間に開き終える。
#[track_caller]
fn quit_and_stay(scene: &mut Scene, entrance: Entrance, quit: Quit, opening: Opening) {
    scene.choose_entrance(entrance);
    assert!(scene.has_label(CONFIRM), "終了の確認");
    if opening == Opening::Waiting {
        scene.finish_reading();
    }
    match quit {
        Quit::Cancelled => scene.escape(),
        Quit::SaveFailed => {
            scene.fs.fail(
                Op::Rename,
                "project.json.tmp",
                io::ErrorKind::PermissionDenied,
                1,
            );
            scene.click_button(SAVE);
            scene.wait_saved();
        }
        Quit::NoFolder => {
            scene.dialog.push_save(None);
            scene.click_button(SAVE);
        }
    }
    scene.harness.run_steps(3);
    assert!(!scene.has_label(CONFIRM), "閉じた");
    assert!(!scene.shutting_down(), "終了しない");
}

#[test]
fn t14_a_cancelled_quit_leaves_the_question_about_the_edit() {
    for quit in QUITS {
        for entrance in CLOSE_ENTRANCES {
            for opening in OPENINGS {
                let what = format!("{quit:?} {entrance:?} {opening:?}");
                let mut scene = edited_before_quitting(quit);
                quit_and_stay(&mut scene, entrance, quit, opening);

                scene.open.release();
                scene.wait_jobs_and_reopen();

                assert!(scene.has_label(&question("other.voxproj")), "{what}");
                assert!(scene.session().has_pending_replacement(), "{what}");
                assert_eq!(scene.volume(), -6.0, "{what}");
                assert!(!scene.shutting_down(), "{what}");
                let errors = usize::from(quit == Quit::SaveFailed);
                assert_eq!(scene.error_messages().len(), errors, "{what}");
            }
        }
    }
}

#[test]
fn t14_only_cancelling_a_quit_after_discarding_does_not_ask() {
    for entrance in CLOSE_ENTRANCES {
        for opening in OPENINGS {
            let what = format!("{entrance:?} {opening:?}");
            let mut scene = Scene::opening_after_discard("sw-t14-discard");
            quit_and_stay(&mut scene, entrance, Quit::Cancelled, opening);

            // `Waiting` では、終了の確認を閉じたときに切り替わっている
            scene.open.release();
            scene.wait_switched();

            assert!(!scene.has_label(&question("other.voxproj")), "{what}");
            assert_eq!(scene.volume(), 2.0, "{what}: 切り替わる");
        }
    }
}

// ---- T15: 切り替えの確認と終了 ----

#[test]
fn t15_a_quit_is_not_accepted_while_asked() {
    for entrance in CLOSE_ENTRANCES {
        let mut scene = Scene::asking("sw-t15-asked", Way::Open);

        if entrance == Entrance::WindowClose {
            let commands = scene.request_close();
            assert!(!accepts_close(&commands), "{commands:?}");
        } else {
            scene.click_menu("ファイル");
            scene.harness.run();
            assert!(scene.menu_item("終了").is_none(), "メニューは開かない");
        }
        scene.harness.run_steps(5);

        assert_eq!(
            scene.label_count(&question("other.voxproj")),
            1,
            "{entrance:?}"
        );
        assert!(!scene.has_label(CONFIRM), "{entrance:?}");
        assert!(!scene.shutting_down(), "{entrance:?}");
        assert_eq!(scene.volume(), -6.0, "{entrance:?}");
    }
}

#[test]
fn t15_a_quit_during_the_save_ends_without_switching() {
    for entrance in CLOSE_ENTRANCES {
        let mut scene = Scene::asking("sw-t15-save", Way::Open);
        let fs = Arc::clone(&scene.fs);
        let save = scene.press_save_and_stop(&fs, Op::CreateNew);

        scene.choose_entrance(entrance);
        assert!(!scene.shutting_down(), "{entrance:?}: 保存の最中");
        scene.finish_save(&save);

        assert!(scene.shutting_down(), "{entrance:?}: 終了");
        assert!(!scene.has_label(&question("other.voxproj")), "{entrance:?}");
        assert!(!scene.has_label(CONFIRM), "{entrance:?}");
        assert_eq!(scene.volume(), -6.0, "{entrance:?}: 切り替えない");
        let p0 = scene.tmp.path().join("p0.voxproj");
        assert_eq!(json_field(&p0, "volume_db"), "-6.0", "{entrance:?}");
    }
}

#[test]
fn t15_an_edit_during_that_save_asks_the_closing_question() {
    for entrance in CLOSE_ENTRANCES {
        let mut scene = Scene::asking("sw-t15-edit", Way::Open);
        let fs = Arc::clone(&scene.fs);
        let save = scene.press_save_and_stop(&fs, Op::CreateNew);

        scene.choose_entrance(entrance);
        scene.set_volume(-9.0);
        scene.finish_save(&save);
        scene.wait_jobs();

        assert!(scene.has_label(CONFIRM), "{entrance:?}: 終了の確認");
        assert!(!scene.has_label(&question("other.voxproj")), "{entrance:?}");
        assert!(!scene.shutting_down(), "{entrance:?}");

        // 終了をやめても、後から切り替えない
        scene.escape();
        scene.harness.run_steps(10);
        assert!(!scene.has_label(&question("other.voxproj")), "{entrance:?}");
        assert!(!scene.session().is_opening(), "{entrance:?}");
        assert_eq!(scene.volume(), -9.0, "{entrance:?}");
    }
}

// ---- T16〜T19: 読み直し ----

/// 「p0」(音量 0.0) を、「開く…」か「最近使ったプロジェクト」で開き直している途中の場面。 音源の読み取りの前で
/// 止める (`project.json` は読み終えている)。
#[track_caller]
fn reopening_p0(label: &str, entrance: Entrance) -> Scene {
    let (mut fixture, fs) = saved_p0(label);
    let open = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    if entrance == Entrance::Recent {
        fixture.choose_recent("p0.voxproj");
    } else {
        let p0 = fixture.tmp.path().join("p0.voxproj");
        fixture.dialog.push_folder(Some(p0));
        fixture.file_item("開く…");
    }
    open.wait_arrived();
    fixture.harness.run();
    Scene::plain(fixture, fs, open)
}

/// `reopening_p0` の後に音量を -6.0 にして保存し、始まった読み直しを `project.json` の読み取りの前で止めた場面。
/// 返すのは、場面と、読み直しを再開する手。
#[track_caller]
fn rereading_p0(label: &str, entrance: Entrance) -> (Scene, Arc<StopHandle>) {
    let mut scene = reopening_p0(label, entrance);
    assert_eq!(
        scene.labels_starting_with("プロジェクトを開いています: "),
        ["プロジェクトを開いています: p0.voxproj 50%"],
        "前提: 1 回目の読み取り"
    );
    scene.set_volume(-6.0);
    let fs = Arc::clone(&scene.fs);
    let save = scene.start_plain_save(&fs);
    let read = scene.guard(fs.stop(Op::OpenRead, "project.json"));
    scene.finish_save(&save);
    read.wait_arrived();
    scene.harness.run();
    (scene, read)
}

#[test]
fn t16_reopening_the_current_project_switches_to_the_saved_content() {
    for opening in OPENINGS {
        let mut scene = reopening_p0("sw-t16", Entrance::Recent);
        scene.set_volume(-6.0);
        scene.select_range();

        if opening == Opening::Running {
            scene.save();
            scene.open.release();
        } else {
            // 読み終えて、保存を待っている間に保存が終わる
            let fs = Arc::clone(&scene.fs);
            let save = scene.start_plain_save(&fs);
            scene.open.release();
            scene.step_until("開き終わらない", |f| {
                f.session().has_pending_replacement()
            });
            scene.finish_save(&save);
        }
        scene.wait_jobs_and_reopen();

        assert!(!scene.has_label(&question("p0.voxproj")), "{opening:?}");
        assert!(!scene.session().is_opening(), "{opening:?}");
        assert_eq!(scene.app().selection(), None, "{opening:?}: 差し替わった");
        assert_eq!(scene.volume(), -6.0, "{opening:?}");
        assert!(!scene.session().is_dirty(), "{opening:?}");
        // 続けて保存して開き直しても、残っている
        scene.save();
        let p0 = scene.tmp.path().join("p0.voxproj");
        assert_eq!(reopened_volume(&mut scene, &p0), -6.0, "{opening:?}");
    }
}

#[test]
fn t17_saving_from_the_question_reads_it_again() {
    let mut scene = reopening_p0("sw-t17", Entrance::Open);
    scene.set_volume(-6.0);
    scene.select_range();
    scene.finish_reading();
    assert!(scene.has_label(&question("p0.voxproj")), "確認");

    scene.click_button(SAVE);
    scene.wait_switched();

    assert!(!scene.has_label(&question("p0.voxproj")));
    assert_eq!(scene.app().selection(), None, "差し替わった");
    assert_eq!(scene.volume(), -6.0);
    assert!(!scene.session().is_dirty());
    let p0 = scene.tmp.path().join("p0.voxproj");
    assert_eq!(reopened_volume(&mut scene, &p0), -6.0);
}

/// 中に置く音源の「lead」と「chorus」を持つ「p」を開き、「lead」のファイルを消して音量を -3.0 にしてから、「p」を
/// 開き直している途中の場面。 欠けた「lead」の次の「chorus」の読み取りの前で止める。
#[track_caller]
fn reopening_a_project_with_a_lost_source() -> Scene {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs("sw-t17-quit", Arc::clone(&fs));
    let tracks = [
        (
            TrackRole::CoverVocal,
            "lead.wav",
            wav_pcm16(1, 44100, &[0, 8192, -8192, 0]),
        ),
        (
            TrackRole::CoverVocal,
            "chorus.wav",
            wav_pcm16(1, 44100, &[0, 4096, -4096, 0]),
        ),
    ];
    let (p, sources) = generated_project(fixture.tmp.path(), &tracks);
    assert!(fixture.session_mut().open_project(p.clone()).is_some());
    fixture.wait_jobs_and_reopen();
    std::fs::remove_file(&sources[0].1).unwrap();
    fixture.set_volume(-3.0);

    let chorus = sources[1].1.file_name().unwrap().to_str().unwrap();
    let open = fixture.guard(fs.stop(Op::OpenRead, chorus));
    fixture.dialog.push_folder(Some(p));
    fixture.file_item("開く…");
    fixture.click_button(DISCARD);
    open.wait_arrived();
    fixture.harness.run();
    Scene::plain(fixture, fs, open)
}

#[test]
fn t17_a_cancelled_quit_after_the_save_reads_it_again() {
    for entrance in CLOSE_ENTRANCES {
        for opening in OPENINGS {
            let what = format!("{entrance:?} {opening:?}");
            let mut scene = reopening_a_project_with_a_lost_source();
            scene.set_volume(-6.0);
            scene.select_range();

            scene.choose_entrance(entrance);
            assert!(scene.has_label(CONFIRM), "{what}: 終了の確認");
            if opening == Opening::Waiting {
                scene.finish_reading();
            }
            scene.click_button(SAVE);
            scene.wait_saved();
            scene.open.release();
            scene.wait_switched();

            assert_eq!(scene.error_messages(), [LEAD_MESSAGE], "{what}");
            assert!(!scene.shutting_down(), "{what}: 終了しない");
            assert!(!scene.has_label(CONFIRM), "{what}");
            assert!(!scene.has_label(&question("p.voxproj")), "{what}");
            assert_eq!(scene.app().selection(), None, "{what}: 差し替わった");
            assert_eq!(scene.volume(), -6.0, "{what}: 保存した内容");
            assert!(!scene.session().is_dirty(), "{what}");
            assert_eq!(
                scene.project_line().as_deref(),
                Some("プロジェクト: p.voxproj"),
                "{what}"
            );
        }
    }
}

#[test]
fn t18_the_rereading_shows_one_row_from_zero_and_is_still_opening() {
    let (mut scene, read) = rereading_p0("sw-t18", Entrance::Open);

    assert_eq!(
        scene.labels_starting_with("プロジェクトを開いています: "),
        ["プロジェクトを開いています: p0.voxproj 0%"]
    );
    scene.click_label("ファイル");
    assert!(scene.file_item_disabled("新規プロジェクト"));
    assert!(scene.file_item_disabled("開く…"));
    scene.click_label("ファイル");
    scene.open_recent_menu();
    assert_eq!(scene.submenu_disabled(), ["p0.voxproj", "other.voxproj"]);
    scene.escape();
    scene.escape();

    // 読み直しの間の編集は、聞かれる
    scene.set_volume(-9.0);
    read.release();
    scene.open.release();
    scene.wait_jobs_and_reopen();

    assert!(scene.has_label(&question("p0.voxproj")));
    assert_eq!(scene.volume(), -9.0);
}

#[test]
fn t18_the_row_of_the_rereading_can_be_cancelled() {
    let (mut scene, read) = rereading_p0("sw-t18-cancel", Entrance::Open);
    scene.set_volume(-9.0);

    scene.click_button(CANCEL);
    read.release();
    scene.open.release();
    scene.wait_jobs_and_reopen();
    scene.harness.run_steps(5);

    assert!(!scene.has_label(&question("p0.voxproj")));
    assert!(!scene.session().is_opening());
    assert_eq!(scene.volume(), -9.0);
    assert!(
        scene
            .labels_starting_with("プロジェクトを開いています: ")
            .is_empty()
    );
    assert_eq!(
        scene.project_line().as_deref(),
        Some("プロジェクト: p0.voxproj (未保存の変更あり)")
    );
}

#[test]
fn t18_another_save_during_the_rereading_switches_to_that_content() {
    let (mut scene, read) = rereading_p0("sw-t18-again", Entrance::Open);
    scene.set_volume(-9.0);
    scene.select_range();

    // 保存は、読み直しがフォルダを手放すのを待つ。 キャンセルした 1 回目の開くジョブは、止めたままにする
    scene.ctrl_s();
    read.release();
    scene.wait_saved();
    scene.open.release();
    scene.wait_jobs_and_reopen();

    assert!(!scene.has_label(&question("p0.voxproj")));
    assert!(!scene.session().is_opening());
    assert_eq!(scene.app().selection(), None, "差し替わった");
    assert_eq!(scene.volume(), -9.0);
    assert!(!scene.session().is_dirty());
    let p0 = scene.tmp.path().join("p0.voxproj");
    assert_eq!(reopened_volume(&mut scene, &p0), -9.0);
}

#[test]
fn t19_a_failed_rereading_stays_in_the_current_project() {
    for entrance in [Entrance::Open, Entrance::Recent] {
        let what = format!("{entrance:?}");
        let (mut scene, read) = rereading_p0("sw-t19", entrance);
        scene.set_volume(-9.0);
        let p0 = scene.tmp.path().join("p0.voxproj");
        if entrance == Entrance::Open {
            std::fs::write(p0.join("project.json"), b"broken").unwrap();
        } else {
            std::fs::remove_dir_all(&p0).unwrap();
        }

        read.release();
        scene.open.release();
        scene.wait_jobs_and_reopen();

        let missing = format!(
            "「{}」が見つかりません。 移動したか、外付けのドライブを外していないか確かめてください。 一覧から消しますか？",
            p0.display()
        );
        if entrance == Entrance::Open {
            assert_eq!(scene.error_messages(), [cannot_open_message(&p0)], "{what}");
            assert!(!scene.has_label(&missing), "{what}");
        } else {
            assert!(scene.error_messages().is_empty(), "{what}");
            assert!(scene.has_label(&missing), "{what}: 一覧から消すかの確認");
        }
        assert!(!scene.session().is_opening(), "{what}");
        assert!(!scene.has_label(&question("p0.voxproj")), "{what}");
        assert_eq!(scene.volume(), -9.0, "{what}");
        assert_eq!(
            scene.project_line().as_deref(),
            Some("プロジェクト: p0.voxproj (未保存の変更あり)"),
            "{what}"
        );
    }
}
