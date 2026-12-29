//! 「元に戻す」「やり直す」を、ほかの操作と届いた順に行うこと (f215。 design doc の `### スライダーの操作の順`)。
//! `O…` はその操作の順の表、`P…` は feature doc の検証項目の番号である。
//!
//! 操作の順の表の並びは、1 回の描画に全部を届けた場合と、出来事ごとに別の描画に分けて届けた場合 (`ONE_FRAME`) の
//! 両方を見る。

use egui::{Key, pos2};

use super::note_selection::{at, ids};
use super::percent_press::{ONE_FRAME, PERCENT, down, moved, spot, up};
use super::slider_focus::{ALL, NONE, RIGHT, Which, key_event, scene};
use super::slider_keys::{end_pos, middle_steps};
use super::timing_drag::{BODY_Y, lone, note_of, timing_of};
use super::vocal_editor::RATE;
use super::*;

/// 「詳細」とトラック一覧の音量。
const VOLUMES: [Which; 2] = [Which::Volume, Which::ListVolume];

fn undo() -> Event {
    key_event(CTRL, Key::Z)
}

fn redo_y() -> Event {
    key_event(CTRL, Key::Y)
}

fn redo_shift_z() -> Event {
    key_event(CTRL_SHIFT, Key::Z)
}

/// 音符 1 を選んだ場面で、`which` に枠を付けてから、`which` の値を `values` の順に変える (値を変えるごとに履歴が
/// 1 つ増える)。
fn framed(label: &str, which: Which, values: &[f64]) -> Fixture {
    let mut fixture = scene(label, which);
    fixture.click_knob(which);
    for &value in values {
        fixture.set_slider(which, value);
    }
    fixture.assert_frame_on(which, "前提");
    fixture
}

// ---- O2・O12〜O19: 届いた順の結果 ----

#[test]
fn o2_undo_after_an_arrow_returns_the_volume() {
    for which in VOLUMES {
        for one_frame in ONE_FRAME {
            let mut fixture = framed("f215-o2", which, &[-3.0]);
            fixture.deliver(vec![key_event(NONE, RIGHT), undo()], one_frame);
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.volume(), -3.0, "{what}");
            fixture.ctrl_y();
            assert_eq!(fixture.volume(), -2.5, "{what}: 戻したのは → の操作");
        }
    }
}

#[test]
fn o12_an_arrow_after_tab_is_dropped() {
    for which in ALL {
        for one_frame in ONE_FRAME {
            let mut fixture = framed("f215-o12", which, &[middle_steps(which).0]);
            let value = fixture.slider_value(which);
            fixture.deliver(
                vec![key_event(NONE, Key::Tab), key_event(NONE, RIGHT)],
                one_frame,
            );
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), value, "{what}");
        }
    }
}

#[test]
fn o13_undo_after_an_arrow_on_a_percent_slider_undoes_the_song() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-o13", which);
            fixture.set_slider(Which::Volume, -3.0);
            fixture.click_knob(which);
            fixture.set_slider(which, 50.0);
            fixture.deliver(vec![key_event(NONE, RIGHT), undo()], one_frame);
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.slider_value(which), 51.0, "{what}");
            assert_eq!(fixture.volume(), 0.0, "{what}");
        }
    }
}

#[test]
fn o14_undo_after_an_arrow_at_the_end_undoes_the_previous_step() {
    // (→ の前の値、→ と Ctrl+Z の後の値)。 6.0 は上の端で、→ では何も変わらない
    for (from, expected) in [(6.0, -3.0), (5.5, 5.5)] {
        for one_frame in ONE_FRAME {
            let mut fixture = framed("f215-o14", Which::Volume, &[-3.0, from]);
            fixture.deliver(vec![key_event(NONE, RIGHT), undo()], one_frame);
            let what = format!("{from} 1 回の描画: {one_frame}");
            assert_eq!(fixture.volume(), expected, "{what}");
            fixture.ctrl_y();
            assert_eq!(fixture.volume(), 6.0, "{what}: やり直し");
        }
    }
}

#[test]
fn o15_undo_after_a_click_returns_the_volume() {
    for one_frame in ONE_FRAME {
        let mut fixture = scene("f215-o15", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        let pos = end_pos(&fixture, Which::Volume, true);
        fixture.deliver(vec![moved(pos), down(pos), up(pos), undo()], one_frame);
        let what = format!("1 回の描画: {one_frame}");
        assert_eq!(fixture.volume(), -3.0, "{what}");
        fixture.ctrl_y();
        assert_eq!(fixture.volume(), 6.0, "{what}: 戻したのはクリックの操作");
    }
}

#[test]
fn o16_undo_after_a_release_undoes_the_drag() {
    for one_frame in ONE_FRAME {
        let mut fixture = scene("f215-o16-volume", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        let from = fixture.knob_pos(Which::Volume);
        let to = end_pos(&fixture, Which::Volume, true);
        fixture.send_events(vec![moved(from), down(from)]);
        fixture.send_events(vec![moved(to)]);
        assert_eq!(fixture.volume(), 6.0, "前提: ドラッグの途中");
        fixture.deliver(vec![up(to), undo()], one_frame);
        assert_eq!(fixture.volume(), -3.0, "音量 1 回の描画: {one_frame}");

        let mut fixture = scene("f215-o16-note", Which::Volume);
        let from = at(&fixture, 115.0, BODY_Y);
        let to = at(&fixture, 130.0, BODY_Y);
        fixture.send_events(vec![moved(from), down(from)]);
        fixture.send_events(vec![moved(to)]);
        assert!(timing_of(&fixture, 1).is_some(), "前提: ドラッグの途中");
        fixture.deliver(vec![up(to), undo()], one_frame);
        assert_eq!(timing_of(&fixture, 1), None, "音符 1 回の描画: {one_frame}");
    }
}

#[test]
fn o17_an_arrow_after_undo_steps_from_the_undone_value() {
    for one_frame in ONE_FRAME {
        let mut fixture = framed("f215-o17", Which::Volume, &[-3.0, -10.0]);
        fixture.deliver(vec![undo(), key_event(NONE, RIGHT)], one_frame);
        assert_eq!(fixture.volume(), -2.5, "1 回の描画: {one_frame}");
    }
}

#[test]
fn o18_two_undos_in_one_frame_go_back_two_steps() {
    for one_frame in ONE_FRAME {
        let mut fixture = framed("f215-o18", Which::Volume, &[-3.0, -10.0, -20.0]);
        fixture.deliver(vec![undo(), undo()], one_frame);
        assert_eq!(fixture.volume(), -3.0, "1 回の描画: {one_frame}");
    }
}

#[test]
fn o19_undo_and_redo_in_one_frame_return_to_the_start() {
    for redo in [redo_y(), redo_shift_z()] {
        for one_frame in ONE_FRAME {
            let mut fixture = framed("f215-o19", Which::Volume, &[-3.0, -10.0]);
            let history = fixture.history();
            fixture.deliver(vec![undo(), redo.clone()], one_frame);
            let what = format!("{redo:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.volume(), -10.0, "{what}");
            assert_eq!(fixture.history(), history, "{what}: 履歴の数");
            assert!(!fixture.session().can_redo(), "{what}: 履歴の位置は末尾");
        }
    }
}

// ---- P7: 「元に戻す」で変わった後の曲に効く ----

/// 2 つ目のトラックの読み込みを最後の操作にし、そのトラックを選んで音量に枠を付けた場面。 返すのは、場面と、
/// 1 つ目と 2 つ目のトラック。
fn with_a_second_track_loaded(label: &str) -> (Fixture, vox_core::TrackId, vox_core::TrackId) {
    let mut fixture = scene(label, Which::Volume);
    fixture.load_wav("second.wav", RATE, RATE as usize * 10);
    let (first, second) = (fixture.track_id(0), fixture.track_id(1));
    fixture.select_row(second);
    fixture.click_knob(Which::Volume);
    fixture.assert_frame_on(Which::Volume, "前提");
    assert_eq!(
        [0, 1].map(|index| fixture.track_at(index).volume_db),
        [0.0, 0.0],
        "前提"
    );
    (fixture, first, second)
}

/// トラック `id` の一覧の音量の、右端の内側 (値は上端になる)。 一覧の境界から 5 px 以内を左で押すと、後の出来事が
/// 次の描画に回る (`border_press`) ので、部品の右端から 4 px 内側にする。
#[track_caller]
fn list_volume_end(fixture: &Fixture, id: vox_core::TrackId) -> Pos2 {
    let rect = fixture
        .app()
        .layout()
        .track_volume_sliders
        .iter()
        .find(|shown| shown.track == id)
        .map(|shown| shown.slider.rect)
        .expect("一覧の音量");
    pos2(rect.right() - 4.0, rect.center().y)
}

#[test]
fn p7_inputs_after_undoing_the_load_do_nothing_to_the_removed_track() {
    for case in ["→", "一覧の音量の押し"] {
        let (mut fixture, _, second) = with_a_second_track_loaded("f215-p7-removed");
        let events = if case == "→" {
            vec![undo(), key_event(NONE, RIGHT)]
        } else {
            let pos = list_volume_end(&fixture, second);
            vec![undo(), moved(pos), down(pos), up(pos)]
        };
        fixture.send_events(events);
        assert_eq!(fixture.track_count(), 1, "{case}: 読み込みを戻した");
        assert_eq!(fixture.volume(), 0.0, "{case}: 残ったトラック");
        fixture.ctrl_y();
        assert_eq!(fixture.track_count(), 2, "{case}: やり直せる");
        assert_eq!(
            [0, 1].map(|index| fixture.track_at(index).volume_db),
            [0.0, 0.0],
            "{case}: やり直しの後"
        );
    }
}

#[test]
fn p7_a_press_after_undoing_the_load_acts_on_the_remaining_track() {
    let (mut fixture, first, _) = with_a_second_track_loaded("f215-p7-remaining");
    let pos = list_volume_end(&fixture, first);
    fixture.send_events(vec![undo(), moved(pos), down(pos), up(pos)]);
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(fixture.volume(), 6.0);
}

#[test]
fn p7_a_ruler_press_after_undo_uses_the_shortened_song() {
    for one_frame in ONE_FRAME {
        // 4 秒の曲に、20 秒のトラックを足す。 時間ルーラーは 100 px/秒で、左端が 0 秒
        let mut fixture = Fixture::vocal_fixture_of_seconds("f215-p7-ruler", 4);
        fixture.load_wav("long.wav", RATE, RATE as usize * 20);
        let what = format!("1 回の描画: {one_frame}");
        let click = fixture.ruler_pos(800.0);
        fixture.deliver(
            vec![undo(), moved(click), down(click), up(click)],
            one_frame,
        );
        assert_eq!(fixture.track_count(), 1, "{what}: 読み込みを戻した");
        // クリックの再生位置は、曲の長さで切らない (別々の描画に分けて届けたときと同じ)
        assert_eq!(fixture.session().playhead_seconds().0, 8.0, "{what}");
        // ドラッグで動かすループ範囲の端は、短くなった曲の終わりで止まる
        fixture.ctrl_y();
        assert_eq!(fixture.track_count(), 2, "前提: やり直した");
        let range = (Seconds(1.0), Seconds(2.0));
        assert!(fixture.session_mut().set_loop_range(Some(range)), "前提");
        fixture.harness.run();
        let (from, to) = (fixture.ruler_pos(200.0), fixture.ruler_pos(800.0));
        fixture.deliver(
            vec![undo(), moved(from), down(from), moved(to), up(to)],
            one_frame,
        );
        assert_eq!(
            fixture.session().loop_range(),
            Some((Seconds(1.0), Seconds(4.0))),
            "{what}"
        );
    }
}

#[test]
fn p7_a_note_press_after_undoing_a_split_selects_the_restored_note() {
    for one_frame in ONE_FRAME {
        let mut fixture = lone("f215-p7-split");
        fixture.harness.hover_at(at(&fixture, 115.0, BODY_Y));
        fixture.harness.run();
        fixture.harness.key_press(Key::S);
        fixture.harness.run();
        assert_eq!(fixture.selected_note_ids().len(), 2, "前提: 分けた");
        // 分割で生まれた後ろの音符の位置
        let pos = at(&fixture, 122.0, BODY_Y);
        fixture.deliver(vec![undo(), moved(pos), down(pos), up(pos)], one_frame);
        let what = format!("1 回の描画: {one_frame}");
        assert_eq!(fixture.selected_note_ids(), ids(&[1]), "{what}");
    }
}

// ---- P8: ほかのショートカットと一緒に届く ----

#[test]
fn p8_save_with_undo_only_saves() {
    let save = || key_event(CTRL, Key::S);
    for events in [[save(), undo()], [undo(), save()]] {
        let mut fixture = scene("f215-p8-save", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        fixture.dialog.push_save(None);
        fixture.send_events(events.to_vec());
        assert_eq!(fixture.dialog.save_calls(), 1, "{events:?}");
        assert_eq!(fixture.volume(), -3.0, "{events:?}");
    }
    // 「元に戻す」をした後の「やり直す」
    for events in [[save(), redo_y()], [redo_y(), save()]] {
        let mut fixture = scene("f215-p8-save-redo", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        fixture.ctrl_z();
        assert_eq!(fixture.volume(), 0.0, "前提: {events:?}");
        fixture.dialog.push_save(None);
        fixture.send_events(events.to_vec());
        assert_eq!(fixture.dialog.save_calls(), 1, "{events:?}");
        assert_eq!(fixture.volume(), 0.0, "{events:?}");
    }
}

#[test]
fn p8_undo_with_space_does_not_start_the_playback() {
    let space = || key_event(NONE, Key::Space);
    for events in [[undo(), space()], [space(), undo()]] {
        let mut fixture = scene("f215-p8-space", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        fixture.send_events(events.to_vec());
        assert!(!fixture.session().is_playing(), "{events:?}");
        assert_eq!(fixture.volume(), 0.0, "{events:?}");
    }
    // 「元に戻す」をした後の「やり直す」
    for events in [[redo_y(), space()], [space(), redo_y()]] {
        let mut fixture = scene("f215-p8-space-redo", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        fixture.ctrl_z();
        assert_eq!(fixture.volume(), 0.0, "前提: {events:?}");
        fixture.send_events(events.to_vec());
        assert!(!fixture.session().is_playing(), "{events:?}");
        assert_eq!(fixture.volume(), -3.0, "{events:?}");
    }
}

#[test]
fn p8_undo_with_an_up_arrow_only_undoes() {
    let higher = || key_event(NONE, Key::ArrowUp);
    for events in [[undo(), higher()], [higher(), undo()]] {
        let mut fixture = scene("f215-p8-up", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        fixture.send_events(events.to_vec());
        assert_eq!(fixture.volume(), 0.0, "{events:?}");
        assert_eq!(note_of(&fixture, 1).center.manual, None, "{events:?}");
        assert!(fixture.session().can_redo(), "{events:?}: 音量をやり直せる");
    }
    // 「元に戻す」をした後の「やり直す」
    for events in [[redo_y(), higher()], [higher(), redo_y()]] {
        let mut fixture = scene("f215-p8-up-redo", Which::Volume);
        fixture.set_slider(Which::Volume, -3.0);
        fixture.ctrl_z();
        assert_eq!(fixture.volume(), 0.0, "前提: {events:?}");
        fixture.send_events(events.to_vec());
        assert_eq!(fixture.volume(), -3.0, "{events:?}");
        assert_eq!(note_of(&fixture, 1).center.manual, None, "{events:?}");
        assert!(
            !fixture.session().can_redo(),
            "{events:?}: 音量をやり直した"
        );
    }
}

// ---- P9: 「元に戻す」が曲に効かない場面 ----

#[test]
fn p9_undo_does_nothing_while_the_confirm_dialog_shows() {
    let mut fixture = scene("f215-p9-confirm", Which::Volume);
    fixture.set_slider(Which::Volume, -3.0);
    fixture.push_close();
    fixture.harness.run_steps(3);
    assert!(fixture.has_label("キャンセル"), "前提: 確認の画面");
    fixture.send_events(vec![undo()]);
    assert_eq!(fixture.volume(), -3.0);
}

#[test]
fn p9_undo_does_nothing_during_a_volume_drag() {
    let mut fixture = scene("f215-p9-drag", Which::Volume);
    fixture.set_slider(Which::Volume, -3.0);
    let from = fixture.knob_pos(Which::Volume);
    let to = end_pos(&fixture, Which::Volume, true);
    fixture.send_events(vec![moved(from), down(from)]);
    fixture.send_events(vec![moved(to)]);
    fixture.send_events(vec![undo()]);
    assert_eq!(fixture.volume(), 6.0, "ドラッグの途中");
    fixture.send_events(vec![up(to)]);
    assert_eq!(fixture.volume(), 6.0, "離した後");
    fixture.ctrl_z();
    assert_eq!(fixture.volume(), -3.0, "戻るのはドラッグの操作");
}

#[test]
fn p9_undo_while_typing_reverts_only_the_field() {
    let mut fixture = scene("f215-p9-field", Which::Volume);
    fixture.set_slider(Which::Volume, -3.0);
    fixture.replace_text("音量", "-10");
    assert_eq!(fixture.field_value("音量"), "-10", "前提");
    let history = fixture.history();
    fixture.send_events(vec![undo()]);
    assert_eq!(fixture.field_value("音量"), "-3.0", "欄の文字は戻る");
    assert_eq!(fixture.volume(), -3.0);
    assert_eq!(fixture.history(), history);
    assert!(!fixture.session().can_redo(), "曲は戻らない");
}

#[test]
fn p9_one_undo_after_a_slider_press_that_leaves_a_field_undoes_the_song() {
    for which in PERCENT {
        // 先頭にもう 1 つ、欄に入力中の Ctrl+Z を置いた並びでも、曲が戻るのは 1 つ
        for typing_undo in [false, true] {
            let mut fixture = scene("f215-p9-leave", which);
            fixture.set_slider(Which::Volume, -3.0);
            fixture.set_slider(Which::Volume, -10.0);
            fixture.focus_field("名前");
            assert!(fixture.harness.ctx.text_edit_focused(), "前提: 入力中");
            let pos = spot(&fixture, which, 20);
            let mut events = vec![moved(pos), down(pos), up(pos), undo()];
            if typing_undo {
                events.insert(0, undo());
            }
            fixture.send_events(events);
            let what = format!("{which:?} 先頭の Ctrl+Z: {typing_undo}");
            assert_eq!(fixture.volume(), -3.0, "{what}");
            assert_eq!(fixture.slider_value(which), 20.0, "{what}");
        }
    }
}

#[test]
fn p9_undo_after_a_press_on_a_field_undoes_the_song() {
    let mut fixture = scene("f215-p9-enter", Which::Volume);
    fixture.set_slider(Which::Volume, -3.0);
    assert!(
        !fixture.harness.ctx.text_edit_focused(),
        "前提: 入力していない"
    );
    let pos = fixture.field("名前").rect().center();
    fixture.send_events(vec![moved(pos), down(pos), up(pos), undo()]);
    assert_eq!(fixture.volume(), 0.0);
}

// ---- P18: 2 本を押している最中の「元に戻す」 ----

#[test]
fn p18_undo_while_a_percent_slider_is_held_undoes_the_song_and_keeps_the_press() {
    for which in PERCENT {
        for one_frame in ONE_FRAME {
            let mut fixture = scene("f215-p18-held", which);
            fixture.set_slider(Which::Volume, -3.0);
            let from = spot(&fixture, which, 20);
            let to = spot(&fixture, which, 80);
            fixture.deliver(vec![moved(from), down(from), undo()], one_frame);
            let what = format!("{which:?} 1 回の描画: {one_frame}");
            assert_eq!(fixture.volume(), 0.0, "{what}");
            assert_eq!(fixture.slider_value(which), 20.0, "{what}");
            fixture.send_events(vec![moved(to)]);
            assert_eq!(fixture.slider_value(which), 80.0, "{what}: 続けて動かす");
            fixture.send_events(vec![up(to)]);
        }
    }
}
