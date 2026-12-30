//! 開き終わったときの、切り替えの確認の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-30-f251-edit-during-open.md` の検証項目 T1〜T9)。 T10 以降は `switch_waits.rs`。
//!
//! 開くジョブは `ScriptFs` で音源の読み取りの前に止め、その間に編集する。 期待値は literal で書く。 「開く…」と
//! 「最近使ったプロジェクト」は、保存済みのプロジェクト「p0」(音量 0.0) の上で「other」(音量 2.0) を開く。
//! 復旧は、起動直後のドキュメントの上で残ったセッション (音量 -3.0) を開く。 開いている途中の編集は -6.0。
//! 保存の最中の 1 回目の編集は -9.0、2 回目は -12.0。

use std::ops::{Deref, DerefMut};

use eframe::egui::{Key, vec2};
use egui::accesskit::Role;
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::test_estimator::GatedEstimator;
use vox_core::{JobKind, Seconds, TrackId};

use super::autosave::{AutoFixture, recovering_scene, untitled_recovering_scene};
use super::edit_during_save::{Entrance, analyzing_scene, untitled_scene};
use super::inspector::volume_ratio;
use super::note_selection::at;
use super::overwrite_manual::scripted_fixture;
use super::project::{CONFIRM, make_project, save_failed_message};
use super::source_not_saved::{LEAD_MESSAGE, LeadFile, lead_scene};
use super::*;
use vox_testkit::wav_f32;

pub(super) const SAVE: &str = "保存する";
pub(super) const DISCARD: &str = "保存しない";
pub(super) const CANCEL: &str = "キャンセル";
const DISCARD_HINT: &str = "保存していない変更は消えて、元に戻せません";

/// 切り替えの確認の文。 `name` は開いているプロジェクトの名前。
pub(super) fn question(name: &str) -> String {
    format!("「{name}」に切り替える前に、今のプロジェクトの変更を保存しますか?")
}

/// 開く入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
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
pub(super) enum Host {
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
pub(super) struct Scene {
    pub(super) fixture: Host,
    pub(super) fs: Arc<ScriptFs>,
    pub(super) open: Arc<StopHandle>,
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
pub(super) fn saved_p0(label: &str) -> (Fixture, Arc<ScriptFs>) {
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
pub(super) fn begin_opening(
    fixture: &mut Fixture,
    fs: &ScriptFs,
    entrance: Entrance,
) -> Arc<StopHandle> {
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
    pub(super) fn opening(label: &str) -> Scene {
        let (mut fixture, fs) = saved_p0(label);
        let open = begin_opening(&mut fixture, &fs, Entrance::Open);
        Scene::plain(fixture, fs, open)
    }

    /// 開くジョブを止めた、復旧でない画面の場面。
    pub(super) fn plain(fixture: Fixture, fs: Arc<ScriptFs>, open: Arc<StopHandle>) -> Scene {
        Scene {
            fixture: Host::Plain(Box::new(fixture)),
            fs,
            open,
        }
    }

    /// 「p0」で音量を -1.0、-3.0 と変えた後に、開く前の確認の「保存しない」で「other」を開いている途中。
    pub(super) fn opening_after_discard(label: &str) -> Scene {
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
    pub(super) fn edited(label: &str, way: Way) -> Scene {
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
    pub(super) fn finish_opening(&mut self) {
        self.open.release();
        self.wait_jobs_and_reopen();
    }

    /// `edited` の後に開き終えて、切り替えの確認が出た場面。
    #[track_caller]
    pub(super) fn asking(label: &str, way: Way) -> Scene {
        let mut scene = Scene::edited(label, way);
        scene.finish_opening();
        assert!(scene.has_label(&question(way.name())), "{way:?}: 確認");
        scene
    }

    /// 確認の答えの後に、切り替わって落ち着くまで描画する。
    #[track_caller]
    pub(super) fn wait_switched(&mut self) {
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
    pub(super) fn assert_asks(&mut self, volume: f64, what: &str) {
        self.finish_opening();
        assert!(self.has_label(&question("other.voxproj")), "{what}: 確認");
        assert!(self.session().has_pending_replacement(), "{what}");
        assert_eq!(self.volume(), volume, "{what}");
    }

    /// 開き終わったときに、確認を出さずに切り替わること。
    #[track_caller]
    pub(super) fn assert_switches(&mut self, what: &str) {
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

    /// 止めた保存を再開して、保存と、続く保存先の掃除の終わりを待つ (切り替えは掃除の終わりを待つ)。
    #[track_caller]
    fn finish_save_and_cleanup(&mut self, stop: &StopHandle) {
        self.finish_save(stop);
        self.wait_jobs();
    }

    /// Ctrl+S で保存して、終わりを待つ。
    pub(super) fn save(&mut self) {
        self.ctrl_s();
        self.wait_saved();
    }
}

/// `dir` を「開く…」で開き直して、先頭のトラックの音量を返す。
#[track_caller]
pub(super) fn reopened_volume(fixture: &mut Fixture, dir: &Path) -> f64 {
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

// ---- T2 の残り: 確認の間に解析が終わる ----

/// 解析を止めたまま「saved」に保存した画面で、「other」を開いている途中に音量を -6.0 にし、解析を止めたまま開き終えて、
/// 切り替えの確認が出た場面。 返すのは、場面と解析を止める推定器。
#[track_caller]
fn asking_during_an_analysis(label: &str) -> (Scene, Arc<GatedEstimator>) {
    let (mut fixture, fs, gate) = analyzing_scene(label);
    fixture.ctrl_s();
    fixture.wait_saved();
    let a = fixture.write_a();
    make_project(fixture.tmp.path(), "other", &[&a], &[2.0]);
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    let mut scene = Scene::plain(fixture, fs, open);
    scene.set_volume(-6.0);
    // 解析のジョブが残るので、ジョブがなくなるのは待たない
    scene.open.release();
    scene.step_until("確認が出ない", |f| {
        f.has_label(&question("other.voxproj"))
    });
    assert!(scene.analysis_of(TrackId(1)).is_none(), "前提: 解析の最中");
    (scene, gate)
}

/// 解析を再開して、結果が入るまで描画する。
#[track_caller]
fn finish_analysis(scene: &mut Scene, gate: &GatedEstimator) {
    gate.release();
    scene.step_until("解析が終わらない", |f| {
        !f.session()
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Analyze)
    });
}

#[test]
fn t2_an_analysis_finishing_under_the_question_does_not_change_the_answer() {
    for answer in [DISCARD, SAVE] {
        let (mut scene, gate) = asking_during_an_analysis("sc-t2-analysis");
        finish_analysis(&mut scene, &gate);
        assert!(
            scene.analysis_of(TrackId(1)).is_some(),
            "前提: 結果が入った"
        );
        assert_eq!(scene.label_count(&question("other.voxproj")), 1, "{answer}");
        assert_eq!(scene.volume(), -6.0, "{answer}: まだ切り替えない");

        scene.click_button(answer);
        scene.wait_switched();

        assert!(!scene.has_label(&question("other.voxproj")), "{answer}");
        assert_eq!(scene.volume(), 2.0, "{answer}");
        let saved = scene.tmp.path().join("saved.voxproj");
        let kept = reopened_volume(&mut scene, &saved);
        if answer == SAVE {
            assert_eq!(kept, -6.0);
            assert!(scene.analysis_of(TrackId(1)).is_some(), "解析の結果も保存");
        } else {
            assert_eq!(kept, 0.0);
            assert!(
                scene.analysis_of(TrackId(1)).is_none(),
                "解析の結果は捨てる"
            );
        }
    }
}

// ---- T5 の追加: 前の「保存しない」は残らない ----

/// 「p0」で音量を -3.0 にし、開く前の確認の「保存しない」で「other」を開き始めて、行の「キャンセル」でやめた場面。
#[track_caller]
fn cancelled_after_discarding(label: &str) -> (Fixture, Arc<ScriptFs>) {
    let (mut fixture, fs) = saved_p0(label);
    fixture.set_volume(-3.0);
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    fixture.click_button(CANCEL);
    open.release();
    fixture.wait_jobs_and_reopen();
    assert!(!fixture.session().is_opening(), "前提: 開くのをやめた");
    assert_eq!(fixture.volume(), -3.0, "前提");
    (fixture, fs)
}

/// `cancelled_after_discarding` の後に「other」を開き直して、`project.json` を読む前で止める。 初めの開くジョブの
/// 音源の読み取りを止めた規則が残るので、別の操作で止める。 開く前の確認が出れば「保存しない」。
#[track_caller]
fn open_again(mut fixture: Fixture, fs: Arc<ScriptFs>, asks: bool) -> Scene {
    let open = fixture.guard(fs.stop(Op::OpenRead, "project.json"));
    fixture.choose_entrance(Entrance::Open);
    assert_eq!(fixture.has_label(CONFIRM), asks, "開く前の確認");
    if asks {
        fixture.click_button(DISCARD);
    }
    open.wait_arrived();
    fixture.harness.run();
    Scene::plain(fixture, fs, open)
}

#[test]
fn t5_an_old_discard_does_not_apply_to_the_next_opening() {
    // 別の編集をして開き直すと、開く前の確認が出て、途中の編集にも聞く
    let (mut fixture, fs) = cancelled_after_discarding("sc-t5-again");
    fixture.set_volume(-9.0);
    let mut scene = open_again(fixture, fs, true);
    scene.set_volume(-6.0);
    scene.assert_asks(-6.0, "開き直しの途中の編集");

    // 保存した版に戻して開き直し (開く前は聞かない)、途中で前の「保存しない」の版に戻る
    let (mut fixture, fs) = cancelled_after_discarding("sc-t5-redo");
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert!(!fixture.session().is_dirty(), "前提: 保存した版");
    let mut scene = open_again(fixture, fs, false);
    assert!(scene.session_mut().redo());
    scene.harness.run();
    scene.assert_asks(-3.0, "前の「保存しない」の版");
}

// ---- T6: 自動の処理の結果 ----

/// 解析を止めたまま「saved」に保存した (未保存の変更がない) 画面で、「other」を開いている途中の場面。
#[track_caller]
fn opening_during_an_analysis(label: &str) -> (Scene, Arc<GatedEstimator>) {
    let (mut fixture, fs, gate) = analyzing_scene(label);
    fixture.ctrl_s();
    fixture.wait_saved();
    assert!(!fixture.session().is_dirty(), "前提: 保存済み");
    let a = fixture.write_a();
    make_project(fixture.tmp.path(), "other", &[&a], &[2.0]);
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    (Scene::plain(fixture, fs, open), gate)
}

#[test]
fn t6_a_result_that_arrives_before_the_opening_ends_asks() {
    let (mut scene, gate) = opening_during_an_analysis("sc-t6-in");
    finish_analysis(&mut scene, &gate);
    assert!(
        scene.analysis_of(TrackId(1)).is_some(),
        "前提: 結果が入った"
    );
    scene.assert_asks(0.0, "解析の結果");
}

#[test]
fn t6_a_result_not_in_yet_switches_without_asking() {
    let (mut scene, gate) = opening_during_an_analysis("sc-t6-out");

    scene.open.release();
    // 解析のジョブが止まったままでも、切り替わる
    scene.step_until("切り替わらず、確認も出ない", |f| {
        !f.session().is_opening() || f.has_label(&question("other.voxproj"))
    });

    assert!(!scene.has_label(&question("other.voxproj")));
    assert_eq!(scene.volume(), 2.0);
    gate.release();
    scene.wait_jobs_and_reopen();
    assert!(scene.analysis_of(TrackId(1)).is_none(), "結果は入らない");
    assert!(!scene.session().is_dirty());
}

// ---- T7: 入力とドラッグの確定 ----

/// 「p0」(音量 0.0、120 BPM) に保存し、トラックを選んで詳細を出してから、「other」を開いている途中の場面。
/// 未保存の変更はない。
#[track_caller]
fn opening_for_input(label: &str) -> Scene {
    let (mut fixture, fs) = saved_p0(label);
    fixture.set_bpm(0.0, 120.0);
    fixture.ctrl_s();
    fixture.wait_saved();
    fixture.show_detail();
    fixture.click_row(0);
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    let scene = Scene::plain(fixture, fs, open);
    assert!(!scene.session().is_dirty(), "前提: 保存済み");
    scene
}

/// `scene` の確認で「キャンセル」を選んで、今のプロジェクトに残る。
#[track_caller]
fn cancel_switch(scene: &mut Scene, what: &str) {
    scene.click_button(CANCEL);
    scene.harness.run_steps(5);
    assert!(!scene.has_label(&question("other.voxproj")), "{what}");
    assert!(!scene.session().is_opening(), "{what}");
}

#[test]
fn t7_a_typed_name_is_committed_and_asked_about() {
    let mut scene = opening_for_input("sc-t7-name");
    scene.replace_text("名前", "zz");
    assert_eq!(scene.track_at(0).name, "a", "前提: 確定していない");

    scene.finish_opening();

    assert!(scene.has_label(&question("other.voxproj")));
    assert_eq!(scene.track_at(0).name, "zz");
    cancel_switch(&mut scene, "名前");
    assert_eq!(scene.track_at(0).name, "zz", "やめた後も残る");
}

#[test]
fn t7_a_typed_bpm_is_committed_and_asked_about() {
    let mut scene = opening_for_input("sc-t7-bpm");
    scene.open_tempo_window("120 BPM");
    scene.type_tempo("150");
    assert_eq!(scene.bpms(), [120.0], "前提: 確定していない");

    scene.finish_opening();

    assert!(scene.has_label(&question("other.voxproj")));
    assert_eq!(scene.bpms(), [150.0]);
    cancel_switch(&mut scene, "BPM");
    assert_eq!(scene.bpms(), [150.0], "やめた後も残る");
}

/// 音量のスライダーを 0 dB から `db` の位置までドラッグする (押したままにする)。 押している位置を返す。
#[track_caller]
fn hold_volume_slider(fixture: &mut Fixture, db: f32) -> Pos2 {
    let start = fixture.volume_slider_at(volume_ratio(0.0));
    fixture.harness.hover_at(start);
    fixture.harness.drag_at(start);
    fixture.harness.run();
    let moved = fixture.volume_slider_at(volume_ratio(db));
    fixture.harness.hover_at(moved);
    fixture.harness.run();
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    moved
}

#[track_caller]
fn assert_about(actual: f64, expected: f64, what: &str) {
    assert!((actual - expected).abs() <= 0.5, "{what}: {actual}");
}

#[test]
fn t7_a_dragged_slider_is_committed_and_asked_about() {
    let mut scene = opening_for_input("sc-t7-slider");
    let held = hold_volume_slider(&mut scene, -15.0);

    scene.finish_opening();

    assert!(scene.has_label(&question("other.voxproj")));
    assert!(!scene.session().in_transaction(), "確定した");
    let committed = scene.volume();
    assert_about(committed, -15.0, "確定した値");
    assert!(scene.session().is_dirty());
    // 押したまま動かしても、離しても、値は変わらない
    let later = held + vec2(30.0, 0.0);
    scene.harness.hover_at(later);
    scene.harness.run();
    scene.harness.drop_at(later);
    scene.harness.run();
    assert_eq!(scene.volume(), committed);
    cancel_switch(&mut scene, "スライダー");
    assert_eq!(scene.volume(), committed, "やめた後も残る");
}

#[test]
fn t7_a_focused_field_without_a_change_does_not_ask() {
    let mut scene = opening_for_input("sc-t7-same-name");
    scene.focus_field("名前");
    scene.assert_switches("打っていない名前");

    let mut scene = opening_for_input("sc-t7-same-bpm");
    scene.open_tempo_window("120 BPM");
    scene.part(Role::TextInput, "BPM").click();
    scene.harness.run();
    scene.assert_switches("打っていない BPM");
}

/// 長さ 10 秒のボーカルと音符を持つ「p0」(100 px が 1 秒) に保存してから、「other」を開いている途中の場面。
#[track_caller]
fn opening_over_a_long_vocal(label: &str) -> Scene {
    let (mut fixture, fs) = scripted_fixture(label, |tmp| {
        let a = tmp.write("a.wav", &l1_wav());
        make_project(tmp.path(), "other", &[&a], &[2.0]);
    });
    fixture.save_as("p0");
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    Scene::plain(fixture, fs, open)
}

/// 曲の内容を変えないドラッグ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewDrag {
    /// 時間ルーラーの範囲選択。
    Selection,
    /// ループ範囲 (1.0〜3.0 秒) の左の端。
    LoopEdge,
    /// 音符を囲む四角。
    Marquee,
}

const VIEW_DRAGS: [ViewDrag; 3] = [ViewDrag::Selection, ViewDrag::LoopEdge, ViewDrag::Marquee];

/// `drag` を始めて、押したままにする。 離す位置を返す。
#[track_caller]
fn hold_view_drag(fixture: &mut Fixture, drag: ViewDrag) -> Pos2 {
    let (from, to) = match drag {
        ViewDrag::Selection => (fixture.ruler_pos(600.0), fixture.ruler_pos(800.0)),
        ViewDrag::LoopEdge => {
            fixture.put_loop_range(1.0, 3.0);
            (fixture.ruler_pos(100.0), fixture.ruler_pos(200.0))
        }
        // 音符 (1.0〜1.5 秒) を囲む
        ViewDrag::Marquee => {
            let bottom = fixture.vocal_area().height() - 2.0;
            (at(fixture, 10.0, 2.0), at(fixture, 260.0, bottom))
        }
    };
    fixture.press_with(from, Modifiers::NONE);
    fixture.move_to(to);
    fixture.harness.run();
    if drag == ViewDrag::Marquee {
        assert!(!fixture.band_shapes().is_empty(), "四角を描いている");
    }
    to
}

#[test]
fn t7_a_drag_that_does_not_change_the_song_does_not_ask() {
    for drag in VIEW_DRAGS {
        let mut scene = opening_over_a_long_vocal("sc-t7-view");
        hold_view_drag(&mut scene, drag);
        scene.assert_switches(&format!("{drag:?}"));
    }
}

#[test]
fn t7_a_drag_that_does_not_change_the_song_is_dropped_when_asking() {
    for drag in VIEW_DRAGS {
        let what = format!("{drag:?}");
        let mut scene = opening_over_a_long_vocal("sc-t7-view-drop");
        scene.set_volume(-6.0);
        let held = hold_view_drag(&mut scene, drag);

        scene.assert_asks(-6.0, &what);

        scene.release_with(held, Modifiers::NONE);
        scene.harness.run();
        cancel_switch(&mut scene, &what);
        assert_eq!(scene.app().selection(), None, "{what}");
        assert!(scene.selected_note_ids().is_empty(), "{what}");
        if drag == ViewDrag::LoopEdge {
            scene.assert_loop_range(1.0, 3.0);
        }
    }
}

#[test]
fn t7_typing_and_dragging_continue_while_waiting_for_a_save() {
    // 名前の入力
    let mut scene = opening_for_input("sc-t7-wait-name");
    let fs = Arc::clone(&scene.fs);
    let save = scene.start_plain_save(&fs);
    scene.open.release();
    scene.step_until("開き終わらない", |f| {
        f.session().has_pending_replacement()
    });
    scene.replace_text("名前", "zz");
    scene.harness.run_steps(5);
    assert_eq!(scene.track_at(0).name, "a", "待つ間は確定しない");
    // 欄を押し直さずに続けて打つ
    scene.frame_with(vec![Event::Text("y".to_string())]);
    scene.harness.run();

    scene.finish_save_and_cleanup(&save);

    assert!(scene.has_label(&question("other.voxproj")), "名前");
    assert_eq!(scene.track_at(0).name, "zzy", "最後の値");

    // スライダーのドラッグ
    let mut scene = opening_for_input("sc-t7-wait-slider");
    let fs = Arc::clone(&scene.fs);
    let save = scene.start_plain_save(&fs);
    scene.open.release();
    scene.step_until("開き終わらない", |f| {
        f.session().has_pending_replacement()
    });
    hold_volume_slider(&mut scene, -15.0);
    scene.harness.run_steps(5);
    assert!(scene.session().in_transaction(), "待つ間は確定しない");
    // 押したまま続けて動かす
    let last = scene.volume_slider_at(volume_ratio(-30.0));
    scene.harness.hover_at(last);
    scene.harness.run();

    scene.finish_save_and_cleanup(&save);

    assert!(scene.has_label(&question("other.voxproj")), "スライダー");
    assert!(!scene.session().in_transaction(), "確定した");
    assert_about(scene.volume(), -30.0, "最後の値");
}

// ---- T8: 「保存する」の後の編集 ----

#[test]
fn t8_an_edit_during_each_save_asks_again() {
    let mut scene = Scene::asking("sc-t8", Way::Open);
    let fs = Arc::clone(&scene.fs);
    let p0 = scene.tmp.path().join("p0.voxproj");
    let asked = question("other.voxproj");

    let first = scene.press_save_and_stop(&fs, Op::CreateNew);
    scene.set_volume(-9.0);
    assert!(!scene.has_label(&asked), "保存の最中");
    scene.finish_save_and_cleanup(&first);
    assert!(scene.has_label(&asked), "1 回目の保存の後");
    assert_eq!(scene.volume(), -9.0, "切り替えない");

    let second = scene.press_save_and_stop(&fs, Op::Rename);
    scene.set_volume(-12.0);
    scene.finish_save_and_cleanup(&second);
    assert!(scene.has_label(&asked), "2 回目の保存の後");
    assert_eq!(scene.volume(), -12.0, "切り替えない");

    scene.click_button(SAVE);
    scene.wait_switched();
    assert!(!scene.has_label(&asked), "編集しなければ聞かない");
    assert_eq!(scene.volume(), 2.0);
    assert_eq!(reopened_volume(&mut scene, &p0), -12.0);
}

#[test]
fn t8_an_edit_during_the_cleanup_asks() {
    for edited in [true, false] {
        let mut scene = Scene::asking("sc-t8-cleanup", Way::Open);
        let fs = Arc::clone(&scene.fs);
        // 保存の後の掃除が消すファイルを置いて、消す前で止める
        let junk = format!("{}.wav.tmp", "0".repeat(64));
        let sources = scene.tmp.path().join("p0.voxproj").join("sources");
        std::fs::create_dir_all(&sources).unwrap();
        std::fs::write(sources.join(&junk), b"x").unwrap();
        let cleanup = scene.guard(fs.stop(Op::RemoveFile, &junk));
        let asked = question("other.voxproj");

        scene.click_button(SAVE);
        // 掃除は、保存の結果を受け取る描画で始まる
        scene.wait_saved();
        cleanup.wait_arrived();
        scene.harness.run_steps(5);
        assert!(!scene.has_label(&asked), "{edited}: 掃除の最中");
        assert!(scene.session().has_pending_replacement(), "{edited}");
        assert_eq!(scene.volume(), -6.0, "{edited}: 切り替えない");
        if edited {
            scene.set_volume(-9.0);
            assert!(!scene.has_label(&asked), "掃除の最中");
        }
        cleanup.release();

        if edited {
            scene.step_until("確認が出ない", |f| f.has_label(&asked));
            assert_eq!(scene.volume(), -9.0);
        } else {
            scene.wait_switched();
            assert!(!scene.has_label(&asked));
            assert_eq!(scene.volume(), 2.0);
        }
    }
}

// ---- T9: 保存できなかったとき ----

/// 保存できない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unsaved {
    /// 保存の失敗。
    Failure,
    /// 保存先を選ばない。
    NoFolder,
    /// 別のプロジェクトへの上書きを取りやめる。
    OverwriteCancelled,
    /// 一部の音声を入れられない。
    SourceNotSaved,
}

const UNSAVED_WAYS: [Unsaved; 4] = [
    Unsaved::Failure,
    Unsaved::NoFolder,
    Unsaved::OverwriteCancelled,
    Unsaved::SourceNotSaved,
];

/// `how` で保存できない画面で、「other」を開いている途中に音量を -6.0 にした場面と、今のプロジェクトの表示の行。
#[track_caller]
fn opening_where_saving_fails(how: Unsaved) -> (Scene, &'static str) {
    let (mut fixture, fs, line) = match how {
        Unsaved::Failure => {
            let (fixture, fs) = saved_p0("sc-t9-fail");
            (fixture, fs, "プロジェクト: p0.voxproj (未保存の変更あり)")
        }
        Unsaved::NoFolder | Unsaved::OverwriteCancelled => {
            let (fixture, fs, _song) = untitled_scene("sc-t9-untitled");
            (fixture, fs, "プロジェクト: 無題 (未保存の変更あり)")
        }
        Unsaved::SourceNotSaved => {
            let (fixture, fs) = lead_scene("sc-t9-source", LeadFile::RemovedAfterOpening);
            (fixture, fs, "プロジェクト: p.voxproj (未保存の変更あり)")
        }
    };
    let open = begin_opening(&mut fixture, &fs, Entrance::Open);
    let mut scene = Scene::plain(fixture, fs, open);
    scene.set_volume(-6.0);
    (scene, line)
}

/// 次の保存を `how` で失敗させる準備。 保存先を選ぶ答えを積む。
fn prepare_unsaved(scene: &mut Scene, how: Unsaved) {
    match how {
        Unsaved::Failure => scene.fs.fail(
            Op::Rename,
            "project.json.tmp",
            io::ErrorKind::PermissionDenied,
            1,
        ),
        Unsaved::NoFolder => scene.dialog.push_save(None),
        Unsaved::OverwriteCancelled => {
            let song = scene.tmp.path().join("song.voxproj");
            scene.dialog.push_save(Some(song));
        }
        Unsaved::SourceNotSaved => {}
    }
}

/// 押した後の保存が終わるまで進める。 上書きの確認は「キャンセル」する。
#[track_caller]
fn finish_unsaved(scene: &mut Scene, how: Unsaved) {
    if how == Unsaved::OverwriteCancelled {
        let question = format!(
            "「{}」には別のプロジェクトがあります。上書きしますか?",
            scene.tmp.path().join("song.voxproj").display()
        );
        scene.step_until("上書きの確認が出ない", |f| f.has_label(&question));
        // ジョブの行にも「キャンセル」があるので、Esc で閉じる
        scene.harness.key_press(Key::Escape);
        scene.harness.run();
    }
    scene.wait_saved();
    scene.harness.run_steps(5);
}

/// `how` で出るエラーの文の数。
fn error_count(how: Unsaved) -> usize {
    match how {
        Unsaved::Failure | Unsaved::SourceNotSaved => 1,
        Unsaved::NoFolder | Unsaved::OverwriteCancelled => 0,
    }
}

#[test]
fn t9_a_save_that_did_not_finish_abandons_the_opening() {
    for how in UNSAVED_WAYS {
        let what = format!("{how:?}");
        let (mut scene, line) = opening_where_saving_fails(how);
        scene.finish_opening();
        let asked = question("other.voxproj");
        assert!(scene.has_label(&asked), "{what}: 確認");

        prepare_unsaved(&mut scene, how);
        scene.click_button(SAVE);
        finish_unsaved(&mut scene, how);

        assert!(!scene.has_label(&asked), "{what}");
        assert!(!scene.session().is_opening(), "{what}");
        assert!(!scene.session().has_pending_replacement(), "{what}");
        assert_eq!(scene.volume(), -6.0, "{what}");
        let errors = scene.error_messages();
        assert_eq!(errors.len(), error_count(how), "{what}: {errors:?}");
        if how == Unsaved::Failure {
            let p0 = scene.tmp.path().join("p0.voxproj");
            assert_eq!(errors, [save_failed_message(&p0)], "{what}");
        }
        if how == Unsaved::SourceNotSaved {
            assert_eq!(errors, [LEAD_MESSAGE], "{what}");
            // 保存はできている
            assert!(!scene.session().is_dirty(), "{what}");
        } else {
            assert_eq!(scene.project_line().as_deref(), Some(line), "{what}");
        }

        // 後からふつうに保存できても、切り替わらない
        let again = scene.tmp.path().join("again");
        if matches!(how, Unsaved::NoFolder | Unsaved::OverwriteCancelled) {
            scene.dialog.push_save(Some(again));
        }
        scene.save();
        scene.harness.run_steps(10);
        assert!(!scene.has_label(&asked), "{what}: 保存し直し");
        assert!(!scene.session().is_opening(), "{what}: 保存し直し");
        assert_eq!(scene.volume(), -6.0, "{what}: 保存し直し");
    }
}

#[test]
fn t9_an_unfinished_plain_save_keeps_the_opening() {
    for how in UNSAVED_WAYS {
        let what = format!("{how:?}");
        let (mut scene, _line) = opening_where_saving_fails(how);

        prepare_unsaved(&mut scene, how);
        scene.ctrl_s();
        finish_unsaved(&mut scene, how);
        assert!(scene.session().is_opening(), "{what}: 開くのは続く");
        assert_eq!(scene.error_messages().len(), error_count(how), "{what}");
        if how == Unsaved::SourceNotSaved {
            // 保存はできたので、その後の編集を残す
            scene.set_volume(-9.0);
        }

        let volume = scene.volume();
        scene.assert_asks(volume, &what);
    }
}
