//! 開き終わったときの、切り替えの確認の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-30-f251-edit-during-open.md` の検証項目 T1〜T5)。
//!
//! 開くジョブは `ScriptFs` で音源の読み取りの前に止め、その間に編集する。 期待値は literal で書く。 「開く…」と
//! 「最近使ったプロジェクト」は、保存済みのプロジェクト「p0」(音量 0.0) の上で「other」(音量 2.0) を開く。
//! 復旧は、起動直後のドキュメントの上で残ったセッション (音量 -3.0) を開く。 開いている途中の編集は -6.0。

use std::ops::{Deref, DerefMut};

use eframe::egui::Key;
use egui::accesskit::Role;
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::{JobKind, Seconds, TrackId};

use super::autosave::{AutoFixture, recovering_scene, untitled_recovering_scene};
use super::edit_during_save::Entrance;
use super::project::{CONFIRM, make_project};
use super::*;
use vox_testkit::wav_f32;

const SAVE: &str = "保存する";
const DISCARD: &str = "保存しない";
const CANCEL: &str = "キャンセル";
const DISCARD_HINT: &str = "保存していない変更は消えて、元に戻せません";

/// 切り替えの確認の文。 `name` は開いているプロジェクトの名前。
fn question(name: &str) -> String {
    format!("「{name}」に切り替える前に、今のプロジェクトの変更を保存しますか?")
}

/// 開く入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// 「開く…」。
    Open,
    /// 「最近使ったプロジェクト」。
    Recent,
    /// 「復旧する」。 残ったセッションの元のプロジェクトは `song.voxproj`。
    Recover,
    /// 「復旧する」。 残ったセッションは、一度も保存していない。
    RecoverUntitled,
}

const WAYS: [Way; 4] = [Way::Open, Way::Recent, Way::Recover, Way::RecoverUntitled];

impl Way {
    /// 確認の文に出る、開くプロジェクトの名前。
    fn name(self) -> &'static str {
        match self {
            Way::Open | Way::Recent => "other.voxproj",
            Way::Recover => "song.voxproj",
            Way::RecoverUntitled => "無題",
        }
    }

    /// 切り替わった後の、先頭のトラックの音量。
    fn switched_volume(self) -> f64 {
        match self {
            Way::Open | Way::Recent => 2.0,
            Way::Recover | Way::RecoverUntitled => -3.0,
        }
    }

    fn is_recovery(self) -> bool {
        matches!(self, Way::Recover | Way::RecoverUntitled)
    }
}

/// 画面。 復旧は、自動保存を組み込んだ画面を使う。
enum Host {
    Plain(Box<Fixture>),
    Recovery(Box<AutoFixture>),
}

impl Deref for Host {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        match self {
            Host::Plain(fixture) => fixture,
            Host::Recovery(fixture) => fixture,
        }
    }
}

impl DerefMut for Host {
    fn deref_mut(&mut self) -> &mut Fixture {
        match self {
            Host::Plain(fixture) => fixture,
            Host::Recovery(fixture) => fixture,
        }
    }
}

/// 開くジョブを音源の読み取りの前で止めた場面。
struct Scene {
    fixture: Host,
    fs: Arc<ScriptFs>,
    open: Arc<StopHandle>,
}

impl Deref for Scene {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        &self.fixture
    }
}

impl DerefMut for Scene {
    fn deref_mut(&mut self) -> &mut Fixture {
        &mut self.fixture
    }
}

/// 「p0」(音量 0.0) に保存した画面。 「最近使ったプロジェクト」には、音量 2.0 で保存した「other」もある。
/// 編集履歴の、保存した版の 1 つ前の版は音量 -1.0。
fn saved_p0(label: &str) -> (Fixture, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    fixture.load_a();
    fixture.set_volume(2.0);
    fixture.save_as("other");
    fixture.set_volume(-1.0);
    fixture.set_volume(0.0);
    fixture.save_as("p0");
    (fixture, fs)
}

/// 「other」を `entrance` で開くジョブを始め、音源の読み取りの前で止める。 開く前の確認が出れば「保存しない」。
fn begin_opening(fixture: &mut Fixture, fs: &ScriptFs, entrance: Entrance) -> Arc<StopHandle> {
    let open = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.choose_entrance(entrance);
    if fixture.has_label(CONFIRM) {
        fixture.click_button(DISCARD);
    }
    open.wait_arrived();
    fixture.harness.run();
    open
}

impl Scene {
    /// 保存済みの「p0」で「other」を開いている途中 (まだ編集していない)。
    fn opening(label: &str) -> Scene {
        let (mut fixture, fs) = saved_p0(label);
        let open = begin_opening(&mut fixture, &fs, Entrance::Open);
        Scene {
            fixture: Host::Plain(Box::new(fixture)),
            fs,
            open,
        }
    }

    /// 「p0」で音量を -1.0、-3.0 と変えた後に、開く前の確認の「保存しない」で「other」を開いている途中。
    fn opening_after_discard(label: &str) -> Scene {
        let (mut fixture, fs) = saved_p0(label);
        fixture.set_volume(-1.0);
        fixture.set_volume(-3.0);
        let open = begin_opening(&mut fixture, &fs, Entrance::Open);
        Scene {
            fixture: Host::Plain(Box::new(fixture)),
            fs,
            open,
        }
    }

    /// `way` で開いている途中に、音量を -6.0 にした場面。
    fn edited(label: &str, way: Way) -> Scene {
        let mut scene = match way {
            Way::Open | Way::Recent => {
                let entrance = if way == Way::Open {
                    Entrance::Open
                } else {
                    Entrance::Recent
                };
                let (mut fixture, fs) = saved_p0(label);
                let open = begin_opening(&mut fixture, &fs, entrance);
                Scene {
                    fixture: Host::Plain(Box::new(fixture)),
                    fs,
                    open,
                }
            }
            Way::Recover | Way::RecoverUntitled => {
                let (mut fixture, fs, open) = if way == Way::Recover {
                    let (fixture, _folder, fs, open) = recovering_scene(label);
                    (fixture, fs, open)
                } else {
                    untitled_recovering_scene(label)
                };
                let a = fixture.write_a();
                make_project(fixture.tmp.path(), "other", &[&a], &[2.0]);
                // 復旧の最中に読み込んだトラックを、編集の対象にする
                fixture.start_load("カラオケ音源", &a);
                fixture.step_until("読み込みが終わらない", |f| {
                    !f.session()
                        .jobs()
                        .iter()
                        .any(|job| job.kind == JobKind::Load)
                });
                Scene {
                    fixture: Host::Recovery(Box::new(fixture)),
                    fs,
                    open,
                }
            }
        };
        scene.set_volume(-6.0);
        scene
    }

    /// 開くジョブを再開して、ジョブがなくなるまで描画する。
    #[track_caller]
    fn finish_opening(&mut self) {
        self.open.release();
        self.wait_jobs_and_reopen();
    }

    /// `edited` の後に開き終えて、切り替えの確認が出た場面。
    #[track_caller]
    fn asking(label: &str, way: Way) -> Scene {
        let mut scene = Scene::edited(label, way);
        scene.finish_opening();
        assert!(scene.has_label(&question(way.name())), "{way:?}: 確認");
        scene
    }

    /// 確認の答えの後に、切り替わって落ち着くまで描画する。
    #[track_caller]
    fn wait_switched(&mut self) {
        self.step_until("切り替わらない", |f| {
            let session = f.session();
            !session.is_saving()
                && !session.is_opening()
                && !session.recovery_in_progress()
                && !session.autosave_in_flight()
                && !session.has_running_jobs()
        });
        self.wait_reopen();
    }

    /// 開き終わったときに、切り替えずに確認を出すこと。 音量は `volume` のまま。
    #[track_caller]
    fn assert_asks(&mut self, volume: f64, what: &str) {
        self.finish_opening();
        assert!(self.has_label(&question("other.voxproj")), "{what}: 確認");
        assert!(self.session().has_pending_replacement(), "{what}");
        assert_eq!(self.volume(), volume, "{what}");
    }

    /// 開き終わったときに、確認を出さずに切り替わること。
    #[track_caller]
    fn assert_switches(&mut self, what: &str) {
        self.finish_opening();
        assert!(!self.has_label(&question("other.voxproj")), "{what}: 確認");
        assert!(!self.session().is_opening(), "{what}");
        assert_eq!(self.volume(), 2.0, "{what}");
        assert_eq!(
            self.project_line().as_deref(),
            Some("プロジェクト: other.voxproj"),
            "{what}"
        );
    }

    /// 編集を「元に戻す」で `count` 回戻す。
    #[track_caller]
    fn undo(&mut self, count: usize) {
        for _ in 0..count {
            assert!(self.session_mut().undo());
        }
        self.harness.run();
    }

    /// Ctrl+S で保存して、終わりを待つ。
    fn save(&mut self) {
        self.ctrl_s();
        self.wait_saved();
    }
}

/// `dir` を「開く…」で開き直して、先頭のトラックの音量を返す。
#[track_caller]
fn reopened_volume(fixture: &mut Fixture, dir: &Path) -> f64 {
    fixture.dialog.push_folder(Some(dir.to_path_buf()));
    fixture.file_item("開く…");
    if fixture.has_label(CONFIRM) {
        fixture.click_button(DISCARD);
    }
    fixture.wait_jobs_and_reopen();
    fixture.volume()
}

// ---- T1: 確認が出る ----

#[test]
fn t1_an_edit_while_opening_asks_before_switching() {
    for way in WAYS {
        let mut scene = Scene::edited("sc-t1", way);
        assert!(!scene.has_label(&question(way.name())), "{way:?}: 途中");

        scene.finish_opening();

        assert!(scene.has_label(&question(way.name())), "{way:?}: 確認");
        assert!(!scene.has_label(CONFIRM), "{way:?}");
        scene.harness.run_steps(5);
        assert_eq!(scene.volume(), -6.0, "{way:?}: 切り替えない");
        assert!(scene.session().has_pending_replacement(), "{way:?}");
        for button in [SAVE, DISCARD, CANCEL] {
            assert!(scene.has_button(button), "{way:?}: {button}");
        }
        assert_eq!(
            scene.tooltip_of(Role::Button, DISCARD),
            [DISCARD_HINT],
            "{way:?}"
        );
    }
}

// ---- T2: 保存する、保存しない ----

#[test]
fn t2_saving_writes_the_edit_and_switches() {
    for way in WAYS {
        let mut scene = Scene::asking("sc-t2-save", way);
        // 復旧の画面の今のドキュメントは、保存先がない
        let dir = if way.is_recovery() {
            let chosen = scene.tmp.path().join("chosen");
            scene.dialog.push_save(Some(chosen));
            scene.tmp.path().join("chosen.voxproj")
        } else {
            scene.tmp.path().join("p0.voxproj")
        };

        scene.click_button(SAVE);
        scene.wait_switched();

        assert!(!scene.has_label(&question(way.name())), "{way:?}");
        assert_eq!(scene.volume(), way.switched_volume(), "{way:?}");
        assert_eq!(reopened_volume(&mut scene, &dir), -6.0, "{way:?}");
    }
}

#[test]
fn t2_discarding_switches_without_saving() {
    for way in WAYS {
        let mut scene = Scene::asking("sc-t2-discard", way);
        let save_calls = scene.dialog.save_calls();

        scene.click_button(DISCARD);
        scene.wait_switched();

        assert!(!scene.has_label(&question(way.name())), "{way:?}");
        assert_eq!(scene.volume(), way.switched_volume(), "{way:?}");
        assert_eq!(scene.dialog.save_calls(), save_calls, "{way:?}");
        if !way.is_recovery() {
            let p0 = scene.tmp.path().join("p0.voxproj");
            assert_eq!(reopened_volume(&mut scene, &p0), 0.0, "{way:?}");
        }
    }
}

// ---- T3: キャンセルと Esc ----

#[test]
fn t3_cancel_and_escape_keep_the_edit() {
    for way in WAYS {
        for escape in [false, true] {
            let what = format!("{way:?} escape={escape}");
            let mut scene = Scene::asking("sc-t3", way);

            if escape {
                scene.harness.key_press(Key::Escape);
                scene.harness.run();
            } else {
                scene.click_button(CANCEL);
            }
            scene.harness.run_steps(10);

            assert!(!scene.has_label(&question(way.name())), "{what}");
            assert!(!scene.session().is_opening(), "{what}");
            assert!(!scene.session().has_pending_replacement(), "{what}");
            assert_eq!(scene.volume(), -6.0, "{what}");
            // 編集履歴が残る
            scene.undo(1);
            assert_eq!(scene.volume(), 0.0, "{what}: 元に戻す");
            assert!(scene.session_mut().redo(), "{what}");
            scene.harness.run();
            assert_eq!(scene.volume(), -6.0, "{what}: やり直す");
            // もう一度開ける
            let other = scene.tmp.path().join("other.voxproj");
            assert_eq!(reopened_volume(&mut scene, &other), 2.0, "{what}");
        }
    }
}

// ---- T4: 「保存しない」を選んでいないとき ----

#[test]
fn t4_an_edit_after_the_saved_version_asks() {
    let mut scene = Scene::opening("sc-t4-after");
    scene.set_volume(-6.0);
    scene.assert_asks(-6.0, "保存した版の後");
}

#[test]
fn t4_a_version_before_the_saved_version_asks() {
    let mut scene = Scene::opening("sc-t4-before");
    scene.undo(1);
    scene.assert_asks(-1.0, "保存した版の前");
}

#[test]
fn t4_undoing_back_to_the_saved_version_does_not_ask() {
    let mut scene = Scene::opening("sc-t4-undo");
    scene.set_volume(-6.0);
    scene.undo(1);
    assert_eq!(scene.volume(), 0.0);
    scene.assert_switches("保存した版に戻った");
}

#[test]
fn t4_saving_the_edit_while_opening_does_not_ask() {
    let mut scene = Scene::opening("sc-t4-saved");
    scene.set_volume(-6.0);
    scene.save();
    scene.assert_switches("保存し終えた");
}

#[test]
fn t4_a_value_put_back_by_hand_asks() {
    let mut scene = Scene::opening("sc-t4-manual");
    scene.set_volume(-6.0);
    scene.set_volume(0.0);
    scene.assert_asks(0.0, "値を手で戻した");
}

/// 「r.wav」のトラックを持つ「p0」を、`r.wav` を削除してから開き直した (参照切れの) 場面で、`edit` の後に
/// 「other」を開くジョブを始める。 開いている途中に再リンクする。
fn relink_while_opening(label: &str, edit: Option<f64>) -> Scene {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    let a = fixture.write_a();
    make_project(fixture.tmp.path(), "other", &[&a], &[2.0]);
    let bytes = wav_f32(1, 48000, &[0.25]);
    let r = fixture.tmp.write("r.wav", &bytes);
    fixture.load(&r);
    let p0 = fixture.save_as("p0");
    std::fs::remove_file(&r).unwrap();
    fixture.open_dir(&p0);
    assert!(!fixture.session().is_dirty(), "前提");
    if let Some(volume) = edit {
        fixture.set_volume(volume);
    }
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    let hash = fixture.track_at(0).source;
    let moved = fixture.tmp.write("moved.wav", &bytes);
    assert!(fixture.session_mut().start_relink(hash, moved).is_some());
    fixture.step_until("再リンクが終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Relink)
    });
    assert!(fixture.session().is_dirty(), "前提: 再リンクは変更");
    Scene {
        fixture: Host::Plain(Box::new(fixture)),
        fs,
        open,
    }
}

#[test]
fn t4_a_relink_while_opening_asks() {
    let mut scene = relink_while_opening("sc-t4-relink", None);
    scene.assert_asks(0.0, "再リンクした");
}

#[test]
fn t4_an_analysis_result_while_opening_asks() {
    let mut scene = Scene::opening("sc-t4-analysis");
    let version = scene.session().current_version_id();
    assert!(scene.session_mut().start_analysis(TrackId(1)).is_some());
    scene.step_until("解析が終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Analyze)
    });
    assert_ne!(
        scene.session().current_version_id(),
        version,
        "前提: 解析の結果が入った"
    );
    scene.assert_asks(0.0, "解析の結果");
}

#[test]
fn t4_an_unfinished_load_does_not_ask() {
    let mut scene = Scene::opening("sc-t4-load");
    let slow = scene.tmp.write("slow.wav", &l1_wav());
    let load = scene.fs.stop(Op::OpenRead, "slow.wav");
    let load = scene.guard(load);
    scene.start_load("カラオケ音源", &slow);
    load.wait_arrived();

    scene.open.release();
    scene.step_until("切り替わらず、確認も出ない", |f| {
        !f.session().is_opening() || f.has_label(&question("other.voxproj"))
    });

    assert!(!scene.has_label(&question("other.voxproj")));
    load.release();
    scene.wait_jobs_and_reopen();
    assert_eq!(scene.volume(), 2.0);
    assert_eq!(scene.track_count(), 1, "読み込みは中止する");
}

#[test]
fn t4_view_selection_and_loop_changes_do_not_ask() {
    let mut scene = Scene::opening("sc-t4-view");
    let (from, to) = (scene.ruler_pos(25.0), scene.ruler_pos(50.0));
    scene.drag(from, to);
    assert!(scene.app().selection().is_some(), "前提: 範囲選択");
    assert!(
        scene
            .session_mut()
            .set_loop_range(Some((Seconds(0.0), Seconds(0.5))))
    );
    scene.harness.run();
    scene.click_button("拡大");
    scene.assert_switches("表示と範囲だけ");
}

// ---- T5: 「保存しない」を選んだとき ----

#[test]
fn t5_no_change_after_discarding_does_not_ask() {
    let mut scene = Scene::opening_after_discard("sc-t5-same");
    scene.assert_switches("何も変えていない");
}

#[test]
fn t5_an_edit_after_discarding_asks() {
    let mut scene = Scene::opening_after_discard("sc-t5-edit");
    scene.set_volume(-6.0);
    scene.assert_asks(-6.0, "「保存しない」の時点の版の後");
}

#[test]
fn t5_undoing_back_to_the_discarded_version_does_not_ask() {
    let mut scene = Scene::opening_after_discard("sc-t5-undo");
    scene.set_volume(-6.0);
    scene.undo(1);
    assert_eq!(scene.volume(), -3.0);
    scene.assert_switches("「保存しない」の時点の版に戻った");
}

#[test]
fn t5_undoing_to_an_older_unsaved_version_asks() {
    let mut scene = Scene::opening_after_discard("sc-t5-older");
    scene.undo(1);
    scene.assert_asks(-1.0, "「保存しない」の時点の版の前");
}

#[test]
fn t5_undoing_to_the_saved_version_does_not_ask() {
    let mut scene = Scene::opening_after_discard("sc-t5-to-saved");
    scene.undo(2);
    assert_eq!(scene.volume(), 0.0);
    scene.assert_switches("保存した版まで戻った");
}

#[test]
fn t5_a_value_put_back_by_hand_asks() {
    let mut scene = Scene::opening_after_discard("sc-t5-manual");
    scene.set_volume(-6.0);
    scene.set_volume(-3.0);
    scene.assert_asks(-3.0, "値を手で戻した");
}

#[test]
fn t5_saving_after_discarding_does_not_ask() {
    let mut scene = Scene::opening_after_discard("sc-t5-saved");
    scene.set_volume(-6.0);
    scene.save();
    scene.assert_switches("途中で保存した");
}

#[test]
fn t5_returning_to_the_discarded_version_after_a_save_asks() {
    let mut scene = Scene::opening_after_discard("sc-t5-saved-undo");
    scene.set_volume(-6.0);
    scene.save();
    scene.undo(1);
    scene.assert_asks(-3.0, "保存の後に「保存しない」の時点の版に戻った");
}

#[test]
fn t5_a_relink_after_discarding_asks() {
    let mut scene = relink_while_opening("sc-t5-relink", Some(-3.0));
    scene.assert_asks(-3.0, "「保存しない」の後に再リンクした");
}
