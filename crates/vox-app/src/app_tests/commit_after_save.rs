//! 保存に続く操作の前に、入力とドラッグの途中を確定する画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-25-f187-edit-during-save.md` の検証項目 D4・D5・D7・D8・D10)。
//!
//! 保存は `ScriptFs` で書き込みの途中に止め、その間に入力かドラッグを始めて、そのまま保存を終える。 ドラッグは
//! 押したままにする。 期待値は literal で書く。

use eframe::egui::{Key, Pos2};
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::{AnalysisFrames, Note, TrackId};

use super::curve_draw::frames_voiced_in_a;
use super::edit_during_save::{
    CANCEL, Entrance, SAVE, analyzing_scene, saved_scene, untitled_scene,
};
use super::inspector::volume_ratio;
use super::note_selection::{at, ids};
use super::onset_edit::src_of;
use super::pitch_move::select_in_order;
use super::project::CONFIRM;
use super::timing_drag::{BODY_Y, note_of, timed, timing_of, voiced};
use super::vocal_editor::{SCROLL_NOTCHES, note_a, note_b};
use super::*;

/// 6100 セントの y と、6200 セントの y (右の領域の上端から)。
const Y_6100: f32 = 22.5;
const Y_6200: f32 = 3.5;

/// 音符 `notes` を持つ 10 秒のボーカルの場面 (一度も保存していない)。 次の保存先は「saved」。
fn note_scene(label: &str, notes: Vec<Note>, frames: AnalysisFrames) -> (Fixture, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs)).into_vocal_scene(10);
    fixture.install_analysis(notes, Some(frames));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let saved_dir = fixture.tmp.path().join("saved");
    fixture.dialog.push_save(Some(saved_dir));
    (fixture, fs)
}

/// 「p0」に保存した後に音量を -3 dB にし、「詳細」で先頭のトラックを選んだ場面。
fn selected_scene(label: &str) -> (Fixture, Arc<ScriptFs>) {
    let (mut fixture, fs) = saved_scene(label);
    fixture.show_detail();
    fixture.click_row(0);
    (fixture, fs)
}

impl Fixture {
    /// Esc で、出ている確認を閉じる。
    #[track_caller]
    fn escape_confirm(&mut self) {
        self.harness.key_press(Key::Escape);
        self.harness.run();
        assert!(!self.has_label(CONFIRM), "Esc で閉じる");
    }

    /// `press` で押し、`moves` へ順に動かす (離さない)。
    pub(super) fn hold_drag(&mut self, press: Pos2, moves: &[Pos2]) {
        self.press_with(press, NONE);
        for &pos in moves {
            self.move_to(pos);
        }
    }

    /// 音量のスライダーの `db` の位置。
    pub(super) fn volume_pos(&self, db: f32) -> Pos2 {
        self.volume_slider_at(volume_ratio(db))
    }

    fn track_name(&self) -> String {
        self.track_at(0).name.clone()
    }

    /// 音量を小数点以下 1 桁にした文字列。
    pub(super) fn volume_text(&self) -> String {
        format!("{:.1}", self.volume())
    }
}

// ---- D4: 入力の途中 ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Typed {
    Name,
    Volume,
    Bpm,
}

impl Typed {
    /// 欄の値を書き換える (確定はしない)。
    fn type_into(self, fixture: &mut Fixture) {
        match self {
            Typed::Name => fixture.replace_text("名前", "x"),
            Typed::Volume => fixture.replace_text("音量", "-12"),
            Typed::Bpm => fixture.type_tempo("150"),
        }
    }

    /// ドキュメントの値。
    fn value(self, fixture: &Fixture) -> String {
        match self {
            Typed::Name => fixture.track_name(),
            Typed::Volume => fixture.volume_text(),
            Typed::Bpm => format!("{:?}", fixture.bpms()),
        }
    }
}

/// `selected_scene` に、BPM を打つための 120 BPM と「テンポと拍子」の画面を足した場面。
fn typing_scene(label: &str) -> (Fixture, Arc<ScriptFs>) {
    let (mut fixture, fs) = selected_scene(label);
    fixture.set_tempo_120();
    fixture.open_tempo_window("120 BPM");
    (fixture, fs)
}

#[test]
fn d4_a_typed_value_is_committed_and_asked() {
    for (typed, before, after) in [
        (Typed::Name, "a", "x"),
        (Typed::Volume, "-3.0", "-12.0"),
        (Typed::Bpm, "[120.0]", "[150.0]"),
    ] {
        let (mut fixture, fs) = typing_scene("cs-d4");
        assert_eq!(typed.value(&fixture), before, "{typed:?}: 前提");
        let stop = fixture.save_then(&fs, Entrance::New);
        let history = fixture.history();
        typed.type_into(&mut fixture);
        assert_eq!(typed.value(&fixture), before, "{typed:?}: 打っている途中");

        fixture.finish_save(&stop);

        assert!(fixture.has_label(CONFIRM), "{typed:?}: 確認が出る");
        assert_eq!(typed.value(&fixture), after, "{typed:?}");
        assert_eq!(fixture.history(), history + 1, "{typed:?}");
        fixture.click_button(CANCEL);
        fixture.harness.run_steps(5);
        assert!(!fixture.has_label(CONFIRM), "{typed:?}");
        assert_eq!(typed.value(&fixture), after, "{typed:?}: 値が残る");
        assert_eq!(fixture.track_count(), 1, "{typed:?}: 新規に進まない");
        fixture.edit_menu("元に戻す");
        assert_eq!(typed.value(&fixture), before, "{typed:?}: 1 回で戻る");
    }
}

#[test]
fn d4_an_unchanged_or_unreadable_input_is_not_a_change() {
    for (typed, label, text) in [
        (Typed::Name, "名前", "a"),
        (Typed::Volume, "音量", "-3.0"),
        (Typed::Volume, "音量", "abc"),
        (Typed::Bpm, "BPM", "120"),
        (Typed::Bpm, "BPM", "abc"),
    ] {
        let what = format!("{typed:?} {text}");
        let (mut fixture, fs) = typing_scene("cs-d4-same");
        let stop = fixture.save_then(&fs, Entrance::New);
        if typed == Typed::Bpm {
            fixture.type_tempo(text);
        } else {
            fixture.replace_text(label, text);
        }

        fixture.finish_save(&stop);

        assert!(!fixture.has_label(CONFIRM), "{what}: 確認なし");
        fixture.assert_went_on(Entrance::New);
    }
}

// ---- D5: ドラッグの途中 ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Slider,
    Lane,
    Pitch,
    Timing,
    Onset,
    Curve,
}

/// ドラッグの場面。 `press` で押して `moves` へ動かし、確認を閉じた後は `further` へ動かして離す。
struct DragScene {
    fixture: Fixture,
    fs: Arc<ScriptFs>,
    press: Pos2,
    moves: Vec<Pos2>,
    further: Pos2,
}

impl Drag {
    fn scene(self) -> DragScene {
        match self {
            Drag::Slider => {
                let (fixture, fs) = selected_scene("cs-d5-slider");
                DragScene {
                    press: fixture.volume_pos(-3.0),
                    moves: vec![fixture.volume_pos(-12.0)],
                    further: fixture.volume_pos(-24.0),
                    fixture,
                    fs,
                }
            }
            Drag::Lane => {
                let (fixture, fs) = saved_scene("cs-d5-lane");
                DragScene {
                    press: fixture.lane_pos(100.0, 0),
                    moves: vec![fixture.lane_pos(150.0, 0)],
                    further: fixture.lane_pos(200.0, 0),
                    fixture,
                    fs,
                }
            }
            Drag::Pitch | Drag::Timing | Drag::Onset => {
                let (mut fixture, fs) = note_scene(
                    "cs-d5-note",
                    vec![timed(1, 1000, 1300)],
                    voiced(&[(1000, 1300)]),
                );
                // 音高は 1 半音 19 px、開始位置と始まりの線は 1 px = 10 ms
                let (from, to, further) = match self {
                    Drag::Pitch => (
                        (115.0, BODY_Y),
                        (115.0, BODY_Y - 19.0),
                        (115.0, BODY_Y - 38.0),
                    ),
                    Drag::Timing => ((115.0, BODY_Y), (135.0, BODY_Y), (155.0, BODY_Y)),
                    _ => {
                        fixture.turn_onsets_on();
                        ((100.0, 27.0), (110.0, 27.0), (120.0, 27.0))
                    }
                };
                DragScene {
                    press: at(&fixture, from.0, from.1),
                    moves: vec![at(&fixture, to.0, to.1)],
                    further: at(&fixture, further.0, further.1),
                    fixture,
                    fs,
                }
            }
            Drag::Curve => {
                let (mut fixture, fs) = note_scene(
                    "cs-d5-curve",
                    vec![note_a(), note_b()],
                    frames_voiced_in_a(),
                );
                fixture.turn_draw_on();
                DragScene {
                    press: at(&fixture, 120.0, BODY_Y),
                    moves: vec![at(&fixture, 130.0, Y_6100), at(&fixture, 140.0, Y_6100)],
                    further: at(&fixture, 160.0, Y_6200),
                    fixture,
                    fs,
                }
            }
        }
    }

    /// ドラッグが動かす値。
    fn value(self, fixture: &Fixture) -> String {
        match self {
            Drag::Slider => fixture.volume_text(),
            Drag::Lane => fixture.track_at(0).offset.0.to_string(),
            Drag::Pitch => format!("{:?}", note_of(fixture, 1).center.manual.map(|c| c.0)),
            Drag::Timing => format!("{:?}", timing_of(fixture, 1)),
            Drag::Onset => format!("{:?}", src_of(fixture, 1)),
            Drag::Curve => {
                let curve = fixture.curve_of(1).map(|spans| {
                    spans
                        .iter()
                        .map(|span| {
                            span.iter()
                                .map(|(frame, cents)| (frame.0, cents.0.round() as i64))
                                .collect::<Vec<_>>()
                        })
                        .collect::<Vec<_>>()
                });
                format!("{curve:?}")
            }
        }
    }

    /// (ドラッグの前の値, 確定する値)。
    fn expected(self) -> (&'static str, &'static str) {
        match self {
            Drag::Slider => ("-3.0", "-12.0"),
            Drag::Lane => ("0", "22050"),
            Drag::Pitch => ("None", "Some(6100.0)"),
            Drag::Timing => ("None", "Some((57600, 14400))"),
            Drag::Onset => ("(48000, 62400)", "(52800, 62400)"),
            Drag::Curve => ("None", "Some([[(57600, 0), (62400, 100), (67200, 100)]])"),
        }
    }
}

#[test]
fn d5_a_drag_is_committed_and_does_not_continue() {
    for drag in [
        Drag::Slider,
        Drag::Lane,
        Drag::Pitch,
        Drag::Timing,
        Drag::Onset,
        Drag::Curve,
    ] {
        let DragScene {
            mut fixture,
            fs,
            press,
            moves,
            further,
        } = drag.scene();
        let (before, after) = drag.expected();
        assert_eq!(drag.value(&fixture), before, "{drag:?}: 前提");
        let stop = fixture.save_then(&fs, Entrance::New);
        let history = fixture.history();
        fixture.hold_drag(press, &moves);
        assert!(fixture.session().in_transaction(), "{drag:?}: 前提");

        fixture.finish_save(&stop);

        assert!(fixture.has_label(CONFIRM), "{drag:?}: 確認が出る");
        assert!(!fixture.session().in_transaction(), "{drag:?}");
        assert_eq!(drag.value(&fixture), after, "{drag:?}");
        assert_eq!(fixture.history(), history + 1, "{drag:?}");

        fixture.escape_confirm();
        fixture.move_to(further);
        assert_eq!(drag.value(&fixture), after, "{drag:?}: 押したまま動かす");
        fixture.release_with(further, NONE);
        fixture.harness.run();
        assert_eq!(drag.value(&fixture), after, "{drag:?}: 離す");
        assert_eq!(fixture.history(), history + 1, "{drag:?}: 増えない");
        assert_eq!(fixture.track_count(), 1, "{drag:?}: 新規に進まない");
        fixture.edit_menu("元に戻す");
        assert_eq!(drag.value(&fixture), before, "{drag:?}: 1 回で戻る");
    }
}

#[test]
fn d5_a_press_or_a_returned_drag_is_not_a_change() {
    // 押しただけのスライダー (押した位置は今の値と違う -12 dB)
    let (mut fixture, fs) = selected_scene("cs-d5-press");
    let stop = fixture.save_then(&fs, Entrance::New);
    let press = fixture.volume_pos(-12.0);
    fixture.hold_drag(press, &[]);

    fixture.finish_save(&stop);

    assert!(!fixture.has_label(CONFIRM), "押しただけ");
    fixture.assert_went_on(Entrance::New);

    // 元の値に戻したドラッグ
    let (mut fixture, fs) = saved_scene("cs-d5-back");
    let stop = fixture.save_then(&fs, Entrance::New);
    let (press, away) = (fixture.lane_pos(100.0, 0), fixture.lane_pos(150.0, 0));
    fixture.hold_drag(press, &[away, press]);
    assert!(fixture.session().in_transaction(), "前提");

    fixture.finish_save(&stop);

    assert!(!fixture.has_label(CONFIRM), "元に戻したドラッグ");
    fixture.assert_went_on(Entrance::New);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RangeDrag {
    Selection,
    LoopEdge,
    NoteRect,
}

impl RangeDrag {
    /// 長さ 20 秒のトラック (範囲選択 2〜4 秒、ループ範囲 2〜6 秒) か、音符 2 を選んだボーカル編集の場面。
    fn scene(self) -> (Fixture, Arc<ScriptFs>) {
        match self {
            RangeDrag::Selection | RangeDrag::LoopEdge => {
                let fs = ScriptFs::new();
                let mut fixture = Fixture::with_fs("cs-d5-range", Arc::clone(&fs));
                fixture.load_long_tracks(1);
                fixture.calibrate_default(Some(1000.0));
                fixture.set_volume(-3.0);
                let saved_dir = fixture.tmp.path().join("saved");
                fixture.dialog.push_save(Some(saved_dir));
                if self == RangeDrag::Selection {
                    fixture.put_selection(2.0, 4.0);
                } else {
                    fixture.put_loop_range(2.0, 6.0);
                }
                (fixture, fs)
            }
            RangeDrag::NoteRect => {
                let (mut fixture, fs) = note_scene(
                    "cs-d5-rect",
                    vec![timed(1, 1000, 1300), timed(2, 1400, 1700)],
                    voiced(&[(1000, 1300), (1400, 1700)]),
                );
                fixture.set_volume(-3.0);
                select_in_order(&mut fixture, &[2]);
                (fixture, fs)
            }
        }
    }

    /// (押す位置, 動かす先)。 範囲選択は 6〜8 秒を選び直し、ループ範囲は始まりを 3 秒にし、四角は音符 1 を囲む。
    fn points(self, fixture: &Fixture) -> (Pos2, Pos2) {
        match self {
            RangeDrag::Selection => (fixture.ruler_pos(600.0), fixture.ruler_pos(800.0)),
            RangeDrag::LoopEdge => (fixture.ruler_pos(200.0), fixture.ruler_pos(300.0)),
            RangeDrag::NoteRect => (at(fixture, 60.0, 10.0), at(fixture, 135.0, 60.0)),
        }
    }

    /// ドラッグする前と同じである。
    #[track_caller]
    fn assert_unchanged(self, fixture: &Fixture) {
        match self {
            RangeDrag::Selection => fixture.assert_selection(Some((2.0, 4.0))),
            RangeDrag::LoopEdge => fixture.assert_loop_range(2.0, 6.0),
            RangeDrag::NoteRect => assert_eq!(fixture.selected_note_ids(), ids(&[2])),
        }
    }
}

#[test]
fn d5_range_drags_are_dropped() {
    for drag in [
        RangeDrag::Selection,
        RangeDrag::LoopEdge,
        RangeDrag::NoteRect,
    ] {
        for edited in [false, true] {
            let what = format!("{drag:?} {edited}");
            let (mut fixture, fs) = drag.scene();
            let stop = fixture.save_then(&fs, Entrance::New);
            if edited {
                fixture.set_volume(-6.0);
            }
            let (press, to) = drag.points(&fixture);
            fixture.hold_drag(press, &[to]);

            fixture.finish_save(&stop);

            assert_eq!(fixture.has_label(CONFIRM), edited, "{what}");
            if !edited {
                fixture.assert_went_on(Entrance::New);
                continue;
            }
            fixture.escape_confirm();
            drag.assert_unchanged(&fixture);
            fixture.release_with(to, NONE);
            fixture.harness.run();
            drag.assert_unchanged(&fixture);
        }
    }
}

// ---- D7: ドラッグの間に届いた結果 ----

#[test]
fn d7_a_result_held_by_a_drag_is_counted() {
    let (mut fixture, fs, gate) = analyzing_scene("cs-d7-held");
    let stop = fixture.save_then(&fs, Entrance::New);
    // 元の値に戻したドラッグ
    let (press, away) = (fixture.lane_pos(100.0, 0), fixture.lane_pos(150.0, 0));
    fixture.hold_drag(press, &[away, press]);
    assert!(fixture.session().in_transaction(), "前提");
    gate.release();
    fixture.wait_jobs();
    assert!(
        fixture.analysis_of(TrackId(1)).is_none(),
        "前提: 反映を待っている"
    );

    fixture.finish_save(&stop);

    assert!(fixture.has_label(CONFIRM), "結果を数える");
    fixture.click_button(CANCEL);
    fixture.harness.run_steps(5);
    assert!(fixture.analysis_of(TrackId(1)).is_some(), "結果が入る");
    assert_eq!(fixture.track_count(), 1);
}

// ---- D8: ふつうの保存の最中の終了の後の作業 ----

#[test]
fn d8_closing_during_a_plain_save_commits_later_work() {
    for entrance in [Entrance::WindowClose, Entrance::MenuQuit] {
        for typed in [true, false] {
            let what = format!("{entrance:?} {typed}");
            let (mut fixture, fs) = selected_scene("cs-d8");
            let stop = fixture.start_plain_save(&fs);
            fixture.choose_entrance(entrance);
            assert!(!fixture.has_label(CONFIRM), "{what}: 保存の最中");
            if typed {
                fixture.replace_text("名前", "x");
            } else {
                let (press, to) = (fixture.volume_pos(-3.0), fixture.volume_pos(-12.0));
                fixture.hold_drag(press, &[to]);
            }

            fixture.finish_save(&stop);

            assert!(fixture.has_label(CONFIRM), "{what}: 確認が出る");
            assert!(!fixture.app().shutting_down_for_test(), "{what}");
            if typed {
                assert_eq!(fixture.track_name(), "x", "{what}");
            } else {
                assert_eq!(fixture.volume_text(), "-12.0", "{what}");
                assert!(!fixture.session().in_transaction(), "{what}");
            }
        }
    }
}

// ---- D10: 続きの操作がないときと、保存の失敗と取りやめ ----

#[test]
fn d10_a_plain_save_leaves_the_work_in_progress() {
    // 名前の入力は続けて打てる
    let (mut fixture, fs) = selected_scene("cs-d10-plain-name");
    let stop = fixture.start_plain_save(&fs);
    fixture.replace_text("名前", "x");

    fixture.finish_save(&stop);
    fixture.harness.run_steps(5);

    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_name(), "a", "確定しない");
    assert_eq!(fixture.field_value("名前"), "x");
    fixture.field("名前").type_text("y");
    fixture.harness.run();
    assert_eq!(fixture.field_value("名前"), "xy");
    fixture.press_enter();
    assert_eq!(fixture.track_name(), "xy");

    // ドラッグは続けて動かせる
    let (mut fixture, fs) = selected_scene("cs-d10-plain-drag");
    let stop = fixture.start_plain_save(&fs);
    let history = fixture.history();
    let (press, to) = (fixture.volume_pos(-3.0), fixture.volume_pos(-12.0));
    fixture.hold_drag(press, &[to]);

    fixture.finish_save(&stop);
    fixture.harness.run_steps(5);

    assert!(!fixture.has_label(CONFIRM));
    assert!(fixture.session().in_transaction(), "確定しない");
    let further = fixture.volume_pos(-24.0);
    fixture.move_to(further);
    assert_eq!(fixture.volume_text(), "-24.0");
    fixture.release_with(further, NONE);
    fixture.harness.run();
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.volume_text(), "-24.0");
}

#[test]
fn d10_a_failed_save_leaves_the_work_in_progress() {
    // 新規のための保存の失敗: 名前の入力
    let (mut fixture, fs) = selected_scene("cs-d10-fail-name");
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    let stop = fixture.save_then(&fs, Entrance::New);
    fixture.replace_text("名前", "x");

    fixture.finish_save(&stop);
    fixture.harness.run_steps(5);

    assert_eq!(fixture.error_messages().len(), 1, "保存の失敗");
    assert!(!fixture.has_label(CONFIRM));
    assert_eq!(fixture.track_name(), "a", "確定しない");
    assert_eq!(fixture.field_value("名前"), "x");

    // 新規のための保存の失敗: ドラッグ
    let (mut fixture, fs) = selected_scene("cs-d10-fail-drag");
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    let stop = fixture.save_then(&fs, Entrance::New);
    let (press, to) = (fixture.volume_pos(-3.0), fixture.volume_pos(-12.0));
    fixture.hold_drag(press, &[to]);

    fixture.finish_save(&stop);
    fixture.harness.run_steps(5);

    assert_eq!(fixture.error_messages().len(), 1, "保存の失敗");
    assert!(!fixture.has_label(CONFIRM));
    assert!(fixture.session().in_transaction(), "確定しない");
    assert_eq!(fixture.volume_text(), "-12.0");

    // 別のプロジェクトへの上書きの取りやめ: ドラッグ。 入力は、上書きの確認の画面が出た時点で欄がフォーカスを
    // 失い、フォーカスが外れた欄を確定する規則で確定する (`d10_a_cancelled_overwrite_keeps_the_typed_name`)
    let (mut fixture, fs, song) = untitled_scene("cs-d10-overwrite");
    fixture.show_detail();
    fixture.click_row(0);
    fixture.dialog.push_save(Some(song.clone()));
    // 保存先にプロジェクトがあるかを調べる前で止めて、上書きの確認が出る前にドラッグを始める
    let stop = fixture.guard(fs.stop(Op::Exists, "project.json"));
    fixture.choose_entrance(Entrance::New);
    fixture.click_button(SAVE);
    stop.wait_arrived();
    fixture.harness.run();
    let (press, to) = (fixture.volume_pos(-3.0), fixture.volume_pos(-12.0));
    fixture.hold_drag(press, &[to]);
    stop.release();
    let question = format!(
        "「{}」には別のプロジェクトがあります。上書きしますか?",
        song.display()
    );
    fixture.step_until("上書きの確認が出ない", |f| f.has_label(&question));

    // ボタンを押したまま、Esc で取りやめる
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    fixture.wait_saved();
    fixture.harness.run_steps(5);

    assert!(!fixture.has_label(&question), "取りやめた");
    assert!(!fixture.has_label(CONFIRM));
    assert!(fixture.session().in_transaction(), "確定しない");
    assert_eq!(fixture.volume_text(), "-12.0");
    assert_eq!(fixture.track_count(), 1, "新規に進まない");
}

#[test]
fn d10_a_cancelled_overwrite_keeps_the_typed_name() {
    let (mut fixture, fs, song) = untitled_scene("cs-d10-overwrite-name");
    fixture.show_detail();
    fixture.click_row(0);
    fixture.dialog.push_save(Some(song.clone()));
    // 保存先にプロジェクトがあるかを調べる前で止めて、上書きの確認が出る前に名前を打つ
    let stop = fixture.guard(fs.stop(Op::Exists, "project.json"));
    fixture.choose_entrance(Entrance::New);
    fixture.click_button(SAVE);
    stop.wait_arrived();
    fixture.harness.run();
    let history = fixture.history();
    fixture.replace_text("名前", "x");
    assert_eq!(fixture.track_name(), "a", "前提: 打っている途中");
    stop.release();
    let question = format!(
        "「{}」には別のプロジェクトがあります。上書きしますか?",
        song.display()
    );
    fixture.step_until("上書きの確認が出ない", |f| f.has_label(&question));

    fixture.harness.key_press(Key::Escape);
    fixture.harness.run();
    fixture.wait_saved();
    fixture.harness.run_steps(5);

    assert!(!fixture.has_label(&question), "取りやめた");
    assert!(!fixture.has_label(CONFIRM), "確認は出ない");
    assert_eq!(fixture.track_count(), 1, "新規に進まない");
    assert_eq!(fixture.track_name(), "x", "打った値が確定して残る");
    assert_eq!(fixture.history(), history + 1);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.track_name(), "a", "1 回で戻る");
}

#[test]
fn d10_choosing_no_destination_keeps_the_typed_name() {
    let (mut fixture, _fs, _song) = untitled_scene("cs-d10-no-destination");
    fixture.show_detail();
    fixture.click_row(0);
    let history = fixture.history();
    fixture.replace_text("名前", "x");
    assert_eq!(fixture.track_name(), "a", "前提: 打っている途中");
    fixture.choose_entrance(Entrance::New);
    assert!(fixture.has_label(CONFIRM), "始めの確認");

    // 保存先の答えを積んでいないので、保存先は選ばれない
    fixture.click_button(SAVE);
    fixture.harness.run_steps(5);

    assert_eq!(fixture.dialog.save_calls(), 1, "前提: 保存先を聞いた");
    assert!(!fixture.has_label(CONFIRM), "確認は出ない");
    assert_eq!(fixture.track_count(), 1, "新規に進まない");
    assert_eq!(fixture.track_name(), "x", "打った値が残る");
    assert_eq!(fixture.history(), history + 1);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.track_name(), "a", "1 回で戻る");
}

#[test]
fn d10_a_close_after_a_failed_save_commits_the_input() {
    let (mut fixture, fs) = selected_scene("cs-d10-close");
    fixture.ctrl_s();
    fixture.wait_saved();
    assert!(!fixture.session().is_dirty(), "前提: 変更は入力だけ");
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    let stop = fixture.start_plain_save(&fs);
    fixture.request_close();
    fixture.replace_text("名前", "x");

    fixture.finish_save(&stop);

    assert_eq!(fixture.error_messages().len(), 1, "保存の失敗");
    assert!(fixture.has_label(CONFIRM), "確認が出る");
    assert!(!fixture.app().shutting_down_for_test());
    assert_eq!(fixture.track_name(), "x");
}
