//! 保存に続く操作の前に、残った変更を確かめる画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-25-f187-edit-during-save.md` の検証項目 D1〜D3、D6〜D11)。
//!
//! 保存は `ScriptFs` で書き込みの途中に止め、その間に編集する。 期待値は literal で書く。 音量は、保存する内容が
//! -3 dB、保存の最中の編集が -6 dB、2 回目の保存の最中の編集が -9 dB。

use eframe::egui::Key;
use egui::accesskit::Role;
use vox_core::test_estimator::GatedEstimator;
use vox_core::{Pyin, TrackId};

use super::project::{CONFIRM, Op, ScriptFs, accepts_close, make_project};
use super::*;

pub(super) const SAVE: &str = "保存する";
const DISCARD: &str = "保存しない";
pub(super) const CANCEL: &str = "キャンセル";
const OVERWRITE: &str = "上書きする";

/// 続きの操作の入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entrance {
    New,
    Open,
    Recent,
    MenuQuit,
    WindowClose,
}

const ENTRANCES: [Entrance; 5] = [
    Entrance::New,
    Entrance::Open,
    Entrance::Recent,
    Entrance::MenuQuit,
    Entrance::WindowClose,
];

/// 新規・開くが閉じるまで待つ画面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    ExportOverwrite,
    ManualOverwrite,
}

const DIALOGS: [Dialog; 2] = [Dialog::ExportOverwrite, Dialog::ManualOverwrite];

impl Dialog {
    /// 画面の問いの文。
    fn question(self) -> &'static str {
        match self {
            Dialog::ExportOverwrite => "「mix.wav」はすでにあります。 上書きしますか？",
            Dialog::ManualOverwrite => "手で直した音符も補正しますか？",
        }
    }
}

/// 続きの操作が進んだかを見る値。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Progress {
    pub(super) folder_calls: usize,
    pub(super) tracks: usize,
    /// 先頭のトラックの音量。
    pub(super) volume: Option<f64>,
    pub(super) quitting: bool,
    pub(super) opening: bool,
}

/// まだ何も進んでいない (音量が `volume` のトラックが 1 つ)。
pub(super) fn stayed(volume: f64) -> Progress {
    Progress {
        folder_calls: 0,
        tracks: 1,
        volume: Some(volume),
        quitting: false,
        opening: false,
    }
}

/// 「p0」に保存してから、音量を -3 dB にした場面。 「最近使ったプロジェクト」には、音量 2 dB で保存した
/// 「other」もある。
pub(super) fn saved_scene(label: &str) -> (Fixture, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    fixture.load_a();
    fixture.set_volume(2.0);
    fixture.save_as("other");
    fixture.save_as("p0");
    fixture.set_volume(-3.0);
    (fixture, fs)
}

/// 一度も保存していない、音量 -3 dB のトラックの場面。 別のセッションで作った「other」(音量 2 dB) と
/// 「song」のフォルダがある。
pub(super) fn untitled_scene(label: &str) -> (Fixture, Arc<ScriptFs>, PathBuf) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    let a = fixture.load_a();
    make_project(fixture.tmp.path(), "other", &[&a], &[2.0]);
    let song = make_project(fixture.tmp.path(), "song", &[&a], &[]);
    fixture.set_volume(-3.0);
    (fixture, fs, song)
}

/// 手で直した音符を持つ長さ 10 秒のボーカル (一度も保存していない、音量 -3 dB)。 始めの確認の「保存する」は
/// 「saved」に保存する。 別のセッションで作った「other」(音量 2 dB) のフォルダがある。
fn edited_vocal_scene(label: &str) -> (Fixture, Arc<ScriptFs>) {
    let (mut fixture, fs) = super::overwrite_manual::scripted_fixture(label, |tmp| {
        let a = tmp.write("a.wav", &l1_wav());
        make_project(tmp.path(), "other", &[&a], &[2.0]);
    });
    fixture.set_volume(-3.0);
    let saved_dir = fixture.tmp.path().join("saved");
    fixture.dialog.push_save(Some(saved_dir));
    (fixture, fs)
}

impl Fixture {
    /// 入口 `entrance` の操作を始める。 「開く…」は、後で出るフォルダの選択が「other」を返すようにする。
    pub(super) fn choose_entrance(&mut self, entrance: Entrance) {
        match entrance {
            Entrance::New => self.file_item("新規プロジェクト"),
            Entrance::Open => {
                let other = self.tmp.path().join("other.voxproj");
                self.dialog.push_folder(Some(other));
                self.file_item("開く…");
            }
            Entrance::Recent => self.choose_recent("other.voxproj"),
            Entrance::MenuQuit => self.file_item("終了"),
            Entrance::WindowClose => {
                self.request_close();
            }
        }
    }

    /// 次の保存を、`project.json.tmp` の `op` の前で止める。 同じ `op` の止める規則は先に加えたものが効くため、
    /// 2 回目の保存は別の操作で止める。
    fn stop_save(&self, fs: &ScriptFs, op: Op) -> Arc<StopHandle> {
        self.guard(fs.stop(op, "project.json.tmp"))
    }

    /// 出ている確認で「保存する」を押し、保存を `op` の前で止める。
    #[track_caller]
    pub(super) fn press_save_and_stop(&mut self, fs: &ScriptFs, op: Op) -> Arc<StopHandle> {
        let stop = self.stop_save(fs, op);
        self.click_button(SAVE);
        stop.wait_arrived();
        self.harness.run();
        stop
    }

    /// 入口の操作を始め、確認で「保存する」を選んで、保存を書き込みの前で止める。
    #[track_caller]
    pub(super) fn save_then(&mut self, fs: &ScriptFs, entrance: Entrance) -> Arc<StopHandle> {
        self.choose_entrance(entrance);
        assert!(self.has_label(CONFIRM), "{entrance:?}: 始めの確認");
        self.press_save_and_stop(fs, Op::CreateNew)
    }

    /// 続きの操作のない保存 (Ctrl+S) を、書き込みの前で止める。
    #[track_caller]
    pub(super) fn start_plain_save(&mut self, fs: &ScriptFs) -> Arc<StopHandle> {
        let stop = self.stop_save(fs, Op::CreateNew);
        self.ctrl_s();
        stop.wait_arrived();
        self.harness.run();
        stop
    }

    /// 止めた保存を再開して、終わりを待つ。
    #[track_caller]
    pub(super) fn finish_save(&mut self, stop: &StopHandle) {
        stop.release();
        self.wait_saved();
        self.harness.run_steps(3);
    }

    /// 書き出し先の上書きの確認か、「手で直した音符も補正する…」の画面を開く。
    #[track_caller]
    fn open_dialog(&mut self, dialog: Dialog) {
        match dialog {
            Dialog::ExportOverwrite => {
                self.open_export();
                self.tmp.write("mix.wav", b"old");
                let dest = self.tmp.path().join("mix");
                self.dialog.push_export(Some(dest));
                self.press_export_button("書き出す…");
            }
            Dialog::ManualOverwrite => self.open_overwrite(),
        }
        assert!(self.has_label(dialog.question()), "{dialog:?}: 画面が開く");
    }

    pub(super) fn progress(&self) -> Progress {
        let tracks = self.session().document().tracks();
        Progress {
            folder_calls: self.dialog.folder_calls(),
            tracks: tracks.len(),
            volume: tracks.first().map(|track| track.volume_db),
            quitting: self.app().shutting_down_for_test(),
            opening: self.session().is_opening(),
        }
    }

    /// 入口の操作が進んだことを確かめる。
    #[track_caller]
    pub(super) fn assert_went_on(&mut self, entrance: Entrance) {
        match entrance {
            Entrance::New => {
                self.wait_reopen();
                assert_eq!(self.track_count(), 0, "{entrance:?}");
                assert_eq!(self.dialog.folder_calls(), 0, "{entrance:?}");
            }
            Entrance::Open | Entrance::Recent => {
                self.wait_jobs_and_reopen();
                let calls = usize::from(entrance == Entrance::Open);
                assert_eq!(self.dialog.folder_calls(), calls, "{entrance:?}");
                assert_eq!(self.volume(), 2.0, "{entrance:?}");
            }
            Entrance::MenuQuit | Entrance::WindowClose => {
                assert!(self.app().shutting_down_for_test(), "{entrance:?}");
            }
        }
    }

    /// `dir` を「開く…」で開き直して、音量を返す。
    #[track_caller]
    fn reopened_volume(&mut self, dir: &Path) -> f64 {
        self.dialog.push_folder(Some(dir.to_path_buf()));
        self.file_item("開く…");
        self.wait_jobs_and_reopen();
        self.volume()
    }
}

// ---- D1・D7: 保存の後に進むか ----

#[test]
fn d1_an_edit_during_the_save_asks_again_before_going_on() {
    for entrance in ENTRANCES {
        let (mut fixture, fs) = saved_scene("es-d1");
        let stop = fixture.save_then(&fs, entrance);
        fixture.set_volume(-6.0);
        assert!(!fixture.has_label(CONFIRM), "{entrance:?}: 保存の最中");

        fixture.finish_save(&stop);

        assert!(fixture.has_label(CONFIRM), "{entrance:?}: 保存の後の確認");
        fixture.harness.run_steps(5);
        assert_eq!(fixture.progress(), stayed(-6.0), "{entrance:?}");
        assert!(fixture.has_label(CONFIRM), "{entrance:?}");
    }
}

#[test]
fn d7_no_change_during_the_save_goes_on_without_asking() {
    for entrance in ENTRANCES {
        let (mut fixture, fs) = saved_scene("es-d7-same");
        let stop = fixture.save_then(&fs, entrance);

        fixture.finish_save(&stop);

        assert!(!fixture.has_label(CONFIRM), "{entrance:?}");
        fixture.assert_went_on(entrance);
    }
}

// ---- D2・D11: 出し直した確認の答え ----

/// 一度も保存していない (`saved` が偽) か、「p0」に保存したことのある場面で、新規のための保存の最中に
/// 音量を -6 dB にして、出し直した確認まで進める。 返すのは、(画面, 保存先)。
#[track_caller]
fn asked_again(saved: bool, label: &str) -> (Fixture, PathBuf) {
    let (mut fixture, fs, dir) = if saved {
        let (fixture, fs) = saved_scene(label);
        let dir = fixture.tmp.path().join("p0.voxproj");
        (fixture, fs, dir)
    } else {
        let (fixture, fs, _song) = untitled_scene(label);
        fixture
            .dialog
            .push_save(Some(fixture.tmp.path().join("new")));
        let dir = fixture.tmp.path().join("new.voxproj");
        (fixture, fs, dir)
    };
    let stop = fixture.save_then(&fs, Entrance::New);
    fixture.set_volume(-6.0);
    fixture.finish_save(&stop);
    assert!(fixture.has_label(CONFIRM), "{saved}: 出し直した確認");
    (fixture, dir)
}

#[test]
fn d2_saving_again_writes_the_edit_and_goes_on() {
    for saved in [false, true] {
        let (mut fixture, dir) = asked_again(saved, "es-d2-save");

        fixture.click_button(SAVE);
        fixture.wait_saved();
        fixture.wait_reopen();

        assert!(!fixture.has_label(CONFIRM), "{saved}");
        assert_eq!(fixture.track_count(), 0, "{saved}: 新規に進む");
        // 「名前を付けて保存」(2 回) か、始めの確認の「保存する」(1 回) で聞いた回数のまま
        let calls = if saved { 2 } else { 1 };
        assert_eq!(fixture.dialog.save_calls(), calls, "{saved}: 聞き直さない");
        assert_eq!(fixture.reopened_volume(&dir), -6.0, "{saved}");
    }
}

#[test]
fn d2_discarding_goes_on_and_keeps_the_first_save() {
    for saved in [false, true] {
        let (mut fixture, dir) = asked_again(saved, "es-d2-discard");

        fixture.click_button(DISCARD);
        fixture.wait_reopen();

        assert!(!fixture.has_label(CONFIRM), "{saved}");
        assert_eq!(fixture.track_count(), 0, "{saved}: 新規に進む");
        assert_eq!(fixture.reopened_volume(&dir), -3.0, "{saved}: 1 回目の保存");
    }
}

#[test]
fn d2_cancel_and_escape_stay_and_nothing_runs_later() {
    for entrance in [
        Entrance::New,
        Entrance::Open,
        Entrance::MenuQuit,
        Entrance::WindowClose,
    ] {
        for escape in [false, true] {
            let (mut fixture, fs) = saved_scene("es-d2-cancel");
            let stop = fixture.save_then(&fs, entrance);
            fixture.set_volume(-6.0);
            fixture.finish_save(&stop);
            assert!(fixture.has_label(CONFIRM), "{entrance:?} {escape}");
            let history = fixture.history();

            if escape {
                fixture.harness.key_press(Key::Escape);
                fixture.harness.run();
            } else {
                fixture.click_button(CANCEL);
            }
            fixture.harness.run_steps(5);

            assert!(!fixture.has_label(CONFIRM), "{entrance:?} {escape}");
            assert_eq!(fixture.progress(), stayed(-6.0), "{entrance:?} {escape}");
            assert_eq!(fixture.history(), history, "{entrance:?} {escape}");
            assert!(fixture.session().is_dirty(), "{entrance:?} {escape}");

            fixture.ctrl_s();
            fixture.wait_saved();
            fixture.harness.run_steps(5);
            assert!(!fixture.session().is_dirty(), "保存し直せた");
            assert!(!fixture.has_label(CONFIRM), "{entrance:?} {escape}");
            assert_eq!(fixture.progress(), stayed(-6.0), "{entrance:?} {escape}");
        }
    }
}

// ---- D3: 2 回目の保存 ----

#[test]
fn d3_an_edit_during_the_second_save_asks_again() {
    for edited in [true, false] {
        let (mut fixture, fs) = saved_scene("es-d3");
        let stop = fixture.save_then(&fs, Entrance::New);
        fixture.set_volume(-6.0);
        fixture.finish_save(&stop);
        assert!(fixture.has_label(CONFIRM), "{edited}: 2 回目の確認");

        let second = fixture.press_save_and_stop(&fs, Op::Rename);
        if edited {
            fixture.set_volume(-9.0);
        }
        fixture.finish_save(&second);

        assert_eq!(fixture.has_label(CONFIRM), edited, "3 回目の確認");
        if edited {
            fixture.harness.run_steps(5);
            assert_eq!(fixture.progress(), stayed(-9.0));
        } else {
            fixture.assert_went_on(Entrance::New);
        }
    }
}

#[test]
fn a_failed_second_save_drops_the_operation() {
    let (mut fixture, fs) = saved_scene("es-second-fail");
    let stop = fixture.save_then(&fs, Entrance::New);
    fixture.set_volume(-6.0);
    fixture.finish_save(&stop);
    assert!(fixture.has_label(CONFIRM), "2 回目の確認");

    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    fixture.click_button(SAVE);
    fixture.wait_saved();
    fixture.harness.run_steps(5);

    assert_eq!(fixture.error_messages().len(), 1, "保存の失敗");
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.progress(), stayed(-6.0));

    // 後の保存が成功しても、元の操作は走らない
    fixture.ctrl_s();
    fixture.wait_saved();
    fixture.harness.run_steps(5);
    assert!(!fixture.session().is_dirty(), "保存し直せた");
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.progress(), stayed(-6.0));
}

// ---- D6: 開いている画面 ----

#[test]
fn d6_new_and_open_wait_for_the_dialogs() {
    for entrance in [Entrance::New, Entrance::Open] {
        for dialog in DIALOGS {
            for edited in [false, true] {
                let what = format!("{entrance:?} {dialog:?} {edited}");
                let (mut fixture, fs) = edited_vocal_scene("es-d6");
                let stop = fixture.save_then(&fs, entrance);
                let volume = if edited {
                    fixture.set_volume(-6.0);
                    -6.0
                } else {
                    -3.0
                };
                fixture.open_dialog(dialog);

                fixture.finish_save(&stop);
                fixture.harness.run_steps(5);

                assert!(fixture.has_label(dialog.question()), "{what}: 閉じない");
                assert!(!fixture.has_label(CONFIRM), "{what}");
                assert_eq!(fixture.progress(), stayed(volume), "{what}: 進まない");

                fixture.click_button(CANCEL);
                fixture.harness.run_steps(3);

                assert_eq!(fixture.has_label(CONFIRM), edited, "{what}: 閉じた後");
                if edited {
                    assert_eq!(fixture.progress(), stayed(volume), "{what}");
                } else {
                    fixture.assert_went_on(entrance);
                }
            }
        }
    }
}

#[test]
fn d6_overwriting_manual_edits_asks_after_the_dialog() {
    for entrance in [Entrance::New, Entrance::Open] {
        let (mut fixture, fs) = edited_vocal_scene("es-d6-overwrite");
        let stop = fixture.save_then(&fs, entrance);
        fixture.open_dialog(Dialog::ManualOverwrite);
        fixture.finish_save(&stop);
        let question = Dialog::ManualOverwrite.question();
        assert!(fixture.has_label(question), "{entrance:?}: 閉じない");

        fixture.click_button("消して補正する");
        fixture.harness.run_steps(3);

        assert!(fixture.has_label(CONFIRM), "{entrance:?}");
        assert_eq!(fixture.progress(), stayed(-3.0), "{entrance:?}");
    }
}

#[test]
fn d6_closing_asks_before_the_dialogs_and_cancel_returns() {
    for dialog in DIALOGS {
        for edited in [true, false] {
            let what = format!("{dialog:?} {edited}");
            let (mut fixture, fs) = edited_vocal_scene("es-d6-close");
            let stop = fixture.save_then(&fs, Entrance::WindowClose);
            if edited {
                fixture.set_volume(-6.0);
            }
            fixture.open_dialog(dialog);

            fixture.finish_save(&stop);

            if !edited {
                assert!(!fixture.has_label(CONFIRM), "{what}");
                assert!(!fixture.has_label(dialog.question()), "{what}: 捨てる");
                assert!(fixture.app().shutting_down_for_test(), "{what}: 終了");
                continue;
            }
            assert!(fixture.has_label(CONFIRM), "{what}: 終了の確認が先");
            assert!(!fixture.has_label(dialog.question()), "{what}");
            assert_eq!(fixture.progress(), stayed(-6.0), "{what}");

            fixture.click_button(CANCEL);
            fixture.harness.run_steps(3);
            assert!(!fixture.has_label(CONFIRM), "{what}");
            assert!(fixture.has_label(dialog.question()), "{what}: 元の画面");
            assert_eq!(fixture.progress(), stayed(-6.0), "{what}");

            fixture.click_button(CANCEL);
            fixture.harness.run_steps(3);
            assert!(!fixture.has_label(CONFIRM), "{what}: 後から走らない");
            assert_eq!(fixture.progress(), stayed(-6.0), "{what}");
        }
    }
}

// ---- D7: 解析の結果と、元に戻す ----

/// 解析を止める推定器と `ScriptFs` を差し、歌声を読み込んで音符の解析を始めた場面。 次の保存先は「saved」。
pub(super) fn analyzing_scene(label: &str) -> (Fixture, Arc<ScriptFs>, Arc<GatedEstimator>) {
    let fs = ScriptFs::new();
    let gate = GatedEstimator::new(Pyin::new());
    let estimator = Arc::clone(&gate);
    let mut fixture = Fixture::with_config(label, |config, _| {
        config.fs = fs.clone();
        config.analysis_estimator = Some(estimator);
        config.auto_analyze = false;
    });
    fixture.load_voice("vocal.wav");
    fixture.choose_notes();
    fixture.wait_started(&gate);
    let saved_dir = fixture.tmp.path().join("saved");
    fixture.dialog.push_save(Some(saved_dir));
    (fixture, fs, gate)
}

#[test]
fn d7_a_result_during_the_save_asks_and_an_unfinished_one_does_not() {
    // 保存の最中に音符の解析の結果が入る
    let (mut fixture, fs, gate) = analyzing_scene("es-d7-result");
    let stop = fixture.save_then(&fs, Entrance::New);
    gate.release();
    fixture.wait_jobs();
    assert!(
        fixture.analysis_of(TrackId(1)).is_some(),
        "前提: 結果が入った"
    );
    assert!(fixture.session().is_saving(), "前提: 保存の最中");
    fixture.finish_save(&stop);
    assert!(fixture.has_label(CONFIRM), "結果が入れば確認");
    assert_eq!(fixture.track_count(), 1);

    // 解析が終わっていない
    let (mut fixture, fs, gate) = analyzing_scene("es-d7-analyzing");
    let stop = fixture.save_then(&fs, Entrance::New);
    fixture.finish_save(&stop);
    assert!(!fixture.has_label(CONFIRM), "終わっていない解析は数えない");
    assert_eq!(fixture.track_count(), 0, "新規に進む");
    gate.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 0, "結果は入らない");
    assert!(!fixture.session().is_dirty());

    // 読み込みが終わっていない
    let fs = ScriptFs::new();
    let (hook, stops) = stopping_hook();
    let mut fixture = Fixture::with_config("es-d7-loading", |config, _| {
        config.fs = fs.clone();
        config.decoder = Arc::new(HalfwayDecoder);
        config.observer_hook = Some(hook);
    });
    fixture.stops = stops;
    let a = fixture.write_a();
    fixture.start_load("歌ってみたボーカル", &a);
    fixture.step_until("読み込みが始まらない", |f| {
        !f.stops.lock().unwrap().is_empty()
    });
    fixture.stop(0).release();
    fixture.wait_jobs_and_reopen();
    let b = fixture.tmp.write("b.wav", &l1_wav());
    fixture.start_load("歌ってみたボーカル", &b);
    fixture.step_until("読み込みが始まらない", |f| {
        f.stops.lock().unwrap().len() >= 2
    });
    let loading = fixture.stop(1);
    loading.wait_arrived();
    let saved_dir = fixture.tmp.path().join("saved");
    fixture.dialog.push_save(Some(saved_dir));
    let stop = fixture.save_then(&fs, Entrance::New);
    fixture.finish_save(&stop);
    assert!(
        !fixture.has_label(CONFIRM),
        "終わっていない読み込みは数えない"
    );
    assert_eq!(fixture.track_count(), 0, "新規に進む");
    loading.release();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 0, "結果は入らない");
}

#[test]
fn d7_undoing_to_the_saved_version_does_not_ask() {
    let (mut fixture, fs) = saved_scene("es-d7-undo");
    let stop = fixture.save_then(&fs, Entrance::New);
    fixture.set_volume(-6.0);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.volume(), -3.0, "前提");

    fixture.finish_save(&stop);

    assert!(!fixture.has_label(CONFIRM));
    fixture.assert_went_on(Entrance::New);
}

// ---- D8: ふつうの保存の最中の終了 ----

#[test]
fn d8_closing_during_a_plain_save_checks_the_edits() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Edit {
        BeforeChoosing,
        AfterChoosing,
        Never,
    }
    for entrance in [Entrance::WindowClose, Entrance::MenuQuit] {
        for edit in [Edit::BeforeChoosing, Edit::AfterChoosing, Edit::Never] {
            let what = format!("{entrance:?} {edit:?}");
            let (mut fixture, fs) = saved_scene("es-d8");
            let stop = fixture.start_plain_save(&fs);
            if edit == Edit::BeforeChoosing {
                fixture.set_volume(-6.0);
            }
            fixture.choose_entrance(entrance);
            assert!(!fixture.has_label(CONFIRM), "{what}: 保存の最中");
            assert!(!fixture.app().shutting_down_for_test(), "{what}");
            if edit == Edit::AfterChoosing {
                fixture.set_volume(-6.0);
            }

            fixture.finish_save(&stop);

            if edit == Edit::Never {
                assert!(!fixture.has_label(CONFIRM), "{what}");
                fixture.assert_went_on(entrance);
            } else {
                assert!(fixture.has_label(CONFIRM), "{what}");
                assert_eq!(fixture.progress(), stayed(-6.0), "{what}");
            }
        }
    }
}

// ---- D9: 後から選んだ終了 ----

#[test]
fn d9_closing_drops_the_new_or_open_operation() {
    for entrance in [Entrance::New, Entrance::Open] {
        for close in [Entrance::WindowClose, Entrance::MenuQuit] {
            for edited in [false, true] {
                let what = format!("{entrance:?} {close:?} {edited}");
                let (mut fixture, fs) = saved_scene("es-d9");
                let stop = fixture.save_then(&fs, entrance);
                fixture.choose_entrance(close);
                if edited {
                    fixture.set_volume(-6.0);
                }

                fixture.finish_save(&stop);

                if !edited {
                    assert!(!fixture.has_label(CONFIRM), "{what}");
                    let quit = Progress {
                        quitting: true,
                        ..stayed(-3.0)
                    };
                    assert_eq!(fixture.progress(), quit, "{what}: 終了だけ");
                    continue;
                }
                assert_eq!(fixture.label_count(CONFIRM), 1, "{what}");
                assert_eq!(fixture.progress(), stayed(-6.0), "{what}");
                fixture.click_button(CANCEL);
                fixture.harness.run_steps(5);
                assert!(!fixture.has_label(CONFIRM), "{what}: 後から走らない");
                assert_eq!(fixture.progress(), stayed(-6.0), "{what}");
            }
        }
    }
}

#[test]
fn d9_a_close_just_after_the_dialog_closes_drops_the_waiting_operation() {
    for entrance in [Entrance::New, Entrance::Open] {
        for dialog in DIALOGS {
            // 「保存しない」で終了に進むことで、出ている確認が終了のものだと確かめる
            for answer in [CANCEL, DISCARD] {
                let what = format!("{entrance:?} {dialog:?} {answer}");
                let (mut fixture, fs) = edited_vocal_scene("es-d9-dialog");
                let stop = fixture.save_then(&fs, entrance);
                fixture.set_volume(-6.0);
                fixture.open_dialog(dialog);
                fixture.finish_save(&stop);

                // 画面を閉じた次のフレームに、閉じる要求が届く
                let cancel = fixture.query_part(Role::Button, CANCEL);
                assert!(cancel.is_some(), "{what}: 画面の「{CANCEL}」がある");
                if let Some(cancel) = cancel {
                    cancel.click_accesskit();
                }
                fixture.harness.step();
                fixture.push_close();
                fixture.harness.step();
                fixture.harness.run();

                assert_eq!(fixture.label_count(CONFIRM), 1, "{what}");
                assert_eq!(fixture.progress(), stayed(-6.0), "{what}");
                fixture.click_button(answer);
                fixture.harness.run_steps(5);

                assert!(!fixture.has_label(CONFIRM), "{what}: 確認は 1 回");
                let expected = Progress {
                    quitting: answer == DISCARD,
                    ..stayed(-6.0)
                };
                assert_eq!(fixture.progress(), expected, "{what}");
            }
        }
    }
}

#[test]
fn d9_closing_twice_asks_once() {
    for plain in [false, true] {
        let (mut fixture, fs) = saved_scene("es-d9-twice");
        let stop = if plain {
            let stop = fixture.start_plain_save(&fs);
            fixture.request_close();
            stop
        } else {
            fixture.save_then(&fs, Entrance::WindowClose)
        };
        fixture.set_volume(-6.0);
        let commands = fixture.request_close();
        assert!(!accepts_close(&commands), "{plain}: {commands:?}");

        fixture.finish_save(&stop);

        assert_eq!(fixture.label_count(CONFIRM), 1, "{plain}");
        fixture.click_button(CANCEL);
        fixture.harness.run_steps(5);
        assert!(!fixture.has_label(CONFIRM), "{plain}: また出ない");
        assert_eq!(fixture.progress(), stayed(-6.0), "{plain}");
    }
}

// ---- D10: 保存の失敗と取りやめ ----

#[test]
fn d10_failure_and_cancel_drop_the_operation_but_not_a_later_close() {
    // 保存の失敗
    for entrance in [Entrance::New, Entrance::Open, Entrance::WindowClose] {
        for close_later in [false, true] {
            let what = format!("失敗 {entrance:?} {close_later}");
            let (mut fixture, fs) = saved_scene("es-d10-fail");
            fs.fail(
                Op::Rename,
                "project.json.tmp",
                io::ErrorKind::PermissionDenied,
                1,
            );
            // 「p0」と「other」の保存より後の保存だけが失敗する
            let stop = fixture.save_then(&fs, entrance);
            if close_later {
                fixture.request_close();
            }

            fixture.finish_save(&stop);
            fixture.harness.run_steps(5);

            assert_eq!(fixture.error_messages().len(), 1, "{what}: 保存の失敗");
            assert_eq!(fixture.has_label(CONFIRM), close_later, "{what}");
            assert_eq!(fixture.progress(), stayed(-3.0), "{what}");
            if close_later {
                fixture.click_button(CANCEL);
                fixture.harness.run_steps(5);
                assert!(!fixture.has_label(CONFIRM), "{what}: 後から走らない");
                assert_eq!(fixture.progress(), stayed(-3.0), "{what}");
            }
        }
    }

    // 別のプロジェクトへの上書きの確認と、その取りやめ
    for entrance in [Entrance::New, Entrance::Open, Entrance::WindowClose] {
        for close_later in [false, true] {
            for answer in [CANCEL, OVERWRITE] {
                let what = format!("上書き {entrance:?} {close_later} {answer}");
                let (mut fixture, _fs, song) = untitled_scene("es-d10-overwrite");
                fixture.dialog.push_save(Some(song.clone()));
                fixture.choose_entrance(entrance);
                let save = fixture.query_part(Role::Button, SAVE);
                assert!(save.is_some(), "{what}: 始めの確認");
                if let Some(save) = save {
                    save.click_accesskit();
                }
                fixture.harness.step();
                assert!(fixture.session().is_saving(), "{what}: 前提");
                // 上書きの確認の画面が出る前に終了を選ぶ
                if close_later {
                    fixture.push_close();
                    fixture.harness.step();
                }
                let question = format!(
                    "「{}」には別のプロジェクトがあります。上書きしますか?",
                    song.display()
                );
                fixture.step_until(&format!("{what}: 上書きの確認が出ない"), |f| {
                    f.has_label(&question)
                });
                fixture.harness.run_steps(5);
                assert!(!fixture.has_label(CONFIRM), "{what}: 確認の間は進まない");
                assert_eq!(fixture.progress(), stayed(-3.0), "{what}");

                fixture.click_button(answer);
                fixture.wait_saved();
                fixture.harness.run_steps(5);

                if answer == CANCEL {
                    assert_eq!(fixture.has_label(CONFIRM), close_later, "{what}");
                    assert_eq!(fixture.progress(), stayed(-3.0), "{what}");
                    if close_later {
                        fixture.click_button(CANCEL);
                        fixture.harness.run_steps(5);
                        assert!(!fixture.has_label(CONFIRM), "{what}");
                        assert_eq!(fixture.progress(), stayed(-3.0), "{what}");
                    }
                } else {
                    assert!(!fixture.has_label(CONFIRM), "{what}");
                    let went_on = if close_later {
                        Entrance::WindowClose
                    } else {
                        entrance
                    };
                    fixture.assert_went_on(went_on);
                }
            }
        }
    }
}

// ---- 描画のない間 (最小化など) ----

#[test]
fn a_save_finishing_without_drawing_still_asks() {
    let (mut fixture, fs) = saved_scene("es-no-draw");
    let stop = fixture.save_then(&fs, Entrance::New);
    fixture.set_volume(-6.0);

    stop.release();
    let ctx = fixture.harness.ctx.clone();
    let deadline = Instant::now() + WAIT_LIMIT;
    while fixture.session().is_saving() {
        fixture.harness.state_mut().logic_pass(&ctx, None);
        assert!(Instant::now() < deadline, "保存が終わらない");
        std::thread::yield_now();
    }
    for _ in 0..3 {
        fixture.harness.state_mut().logic_pass(&ctx, None);
    }
    assert_eq!(fixture.progress(), stayed(-6.0), "描画がない間は進まない");

    fixture.harness.run();

    assert!(fixture.has_label(CONFIRM), "描画が戻ると確認が出る");
    assert_eq!(fixture.progress(), stayed(-6.0));
}
