//! 選択範囲をループ範囲へ反映する画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-25-f181-loop-from-selection.md` の検証項目 P1〜P10 と、実装計画の Review Focus)。
//!
//! 拡大率 100 px/秒。 曲は、`loop_fixture` が 20 秒、`one_second_fixture` が 1 秒。 音を聴くテストは、48000 Hz、
//! 1 秒の番号付きの信号 (フレーム i のサンプルが (i + 1) / 65536) を読み込む。 期待値は literal。

// 番号付きの信号の値 (例: 0.3662261962890625) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use vox_core::{BufferChoice, Command, FakeOutput};

use super::audio::{read_left, speakers};
use super::loop_range::{loop_fixture, one_second_fixture};
use super::selection_band::assert_continuous;
use super::*;
use crate::toolbar::ToolbarCommand;

const LOOP: &str = "ループ再生";
const LOOP_SELECTION: &str = "選択範囲をループ範囲にする";

/// 範囲を選ぶ操作と、ループ再生をオンにする操作の順。
#[derive(Debug, Clone, Copy)]
enum Order {
    SelectThenOn,
    OnThenSelect,
}

const ORDERS: [Order; 2] = [Order::SelectThenOn, Order::OnThenSelect];

/// 番号付きの信号を読み込んだ場面。
fn numbered_fixture(label: &str, fake: &FakeOutput) -> Fixture {
    let mut fixture = Fixture::with_audio(label, fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture
}

/// 送った操作をエンジンに取り込ませて、再生位置 (フレーム) を読む。
fn position(fixture: &Fixture, fake: &FakeOutput) -> u64 {
    fake.callback(0);
    fixture.session().playhead_frames()
}

/// `start` フレームから再生を始め、512 フレーム進める (再生位置は `start + 512` フレーム)。
fn play_from(fixture: &mut Fixture, fake: &FakeOutput, start: u32) {
    fixture
        .session_mut()
        .seek(Seconds(f64::from(start) / 48000.0));
    fixture.press("再生");
    fixture.settle();
    read_left(fake, 512);
}

/// 範囲 (0.25, 0.5) を選ぶ操作と、ループ再生をオンにする操作を、`order` の順に行う。
fn loop_the_second_quarter(fixture: &mut Fixture, order: Order) {
    match order {
        Order::SelectThenOn => {
            fixture.drag_ruler(25.0, 50.0);
            fixture.assert_selection(Some((0.25, 0.5)));
            fixture.press(LOOP);
        }
        Order::OnThenSelect => {
            fixture.press(LOOP);
            fixture.drag_ruler(25.0, 50.0);
        }
    }
    fixture.settle();
    fixture.assert_loop_range(0.25, 0.5);
    fixture.assert_selection(None);
    assert!(fixture.session().is_looping(), "{order:?}");
}

#[track_caller]
fn assert_playhead(fixture: &Fixture, expected: f64) {
    let actual = fixture.session().playhead_seconds().0;
    assert!(
        (actual - expected).abs() < 1e-9,
        "再生位置: actual {actual}, expected {expected}"
    );
}

/// 知らせ (エラーの文と、ステータス表示の知らせ)。
fn notices(fixture: &Fixture) -> (Vec<String>, String) {
    (
        fixture.error_messages(),
        format!("{:?}", fixture.session().status_notices()),
    )
}

// ---- P1: オンにすると、選択範囲がループ範囲になる ----

#[test]
fn p1_turning_the_loop_on_moves_the_selection_into_the_loop_range() {
    for from_menu in [false, true] {
        for previous in [None, Some((7.0, 9.0))] {
            let mut fixture = loop_fixture("lfs-p1");
            if let Some((start, end)) = previous {
                fixture.put_loop_range(start, end);
            }
            fixture.drag_ruler_x(200.0, 500.0);
            fixture.assert_selection(Some((2.0, 5.0)));

            if from_menu {
                fixture.choose_menu_check("再生", LOOP);
            } else {
                fixture.click_button(LOOP);
            }

            fixture.assert_loop_range(2.0, 5.0);
            fixture.assert_selection(None);
            assert!(
                !fixture.session().can_loop_selection(),
                "menu {from_menu}, {previous:?}"
            );
            assert!(fixture.session().is_looping());
            fixture.assert_loop_drawn(Some((200.0, 500.0)), &[200.0, 500.0], true);
            fixture.assert_selection_drawn(None, &[]);
        }
    }
}

// ---- P2・P5: 再生位置と音 ----

#[test]
fn p2_p5_while_not_playing_the_playhead_moves_to_the_start_and_playback_does_not_begin() {
    for order in ORDERS {
        for paused in [false, true] {
            let fake = FakeOutput::new(vec![speakers()]);
            let mut fixture = numbered_fixture("lfs-p2-stopped", &fake);
            if paused {
                fixture.session_mut().seek(Seconds(0.9));
                fixture.session_mut().play();
                fixture.session_mut().pause();
                fixture.settle();
            }
            assert_eq!(position(&fixture, &fake), if paused { 43200 } else { 0 });

            loop_the_second_quarter(&mut fixture, order);

            assert_eq!(
                position(&fixture, &fake),
                12000,
                "{order:?}, paused {paused}"
            );
            assert!(!fixture.session().is_playing());
            fixture.press("再生");
            fixture.settle();
            // フレーム 12000
            assert_eq!(read_left(&fake, 1)[0], 0.1831207275390625);
        }
    }
}

#[test]
fn p2_p5_while_playing_before_the_range_end_the_sound_continues_and_wraps_to_the_start() {
    for order in ORDERS {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = numbered_fixture("lfs-p2-before", &fake);
        // 範囲の終わり (フレーム 24000) の 1 つ前
        play_from(&mut fixture, &fake, 23487);
        assert_eq!(position(&fixture, &fake), 23999);

        loop_the_second_quarter(&mut fixture, order);

        assert!(fixture.session().is_playing(), "{order:?}");
        assert_eq!(position(&fixture, &fake), 23999);
        // フレーム 23999 の次は 12000
        assert_eq!(
            read_left(&fake, 2),
            [0.3662109375, 0.1831207275390625],
            "{order:?}"
        );
        assert!(fixture.session().is_playing());
    }
}

#[test]
fn p2_p5_while_playing_at_the_range_end_the_sound_goes_to_the_end_of_the_song_first() {
    for order in ORDERS {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = numbered_fixture("lfs-p2-after", &fake);
        play_from(&mut fixture, &fake, 23488);
        assert_eq!(position(&fixture, &fake), 24000);

        loop_the_second_quarter(&mut fixture, order);

        assert!(fixture.session().is_playing(), "{order:?}");
        assert_eq!(position(&fixture, &fake), 24000);
        // フレーム 24000〜47999 の 24000 フレームと、折り返した先の 12000
        let output = read_left(&fake, 24001);
        assert_eq!(output[0], 0.3662261962890625);
        assert_continuous(&output[..24000]);
        assert_eq!(output[23999], 0.732421875);
        assert_eq!(output[24000], 0.1831207275390625);
        assert!(fixture.session().is_playing());
    }
}

#[test]
fn p2_turning_the_loop_on_while_playing_the_selection_keeps_the_sound_going() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = numbered_fixture("lfs-p2-selection", &fake);
    fixture.drag_ruler(25.0, 50.0);
    fixture.press("再生");
    fixture.settle();
    let mut output = read_left(&fake, 512);

    fixture.press(LOOP);
    fixture.settle();

    fixture.assert_loop_range(0.25, 0.5);
    fixture.assert_selection(None);
    assert!(fixture.session().is_playing());
    output.extend(read_left(&fake, 11489));
    // フレーム 12000 から 23999 まで 1 フレームずつ続き、次が 12000
    assert_eq!(output.len(), 12001);
    assert_eq!(output[0], 0.1831207275390625);
    assert_continuous(&output[..12000]);
    assert_eq!(output[11999], 0.3662109375);
    assert_eq!(output[12000], 0.1831207275390625);
}

// ---- P3: 範囲選択なしでオンにする ----

#[test]
fn p3_turning_the_loop_on_without_a_selection_changes_neither_the_range_nor_the_position() {
    // (ループ範囲, 再生を始めるフレーム, 読むフレーム数, 最初の値, 折り返す前の最後の値, 折り返した先の値)
    for (range, start, frames, first, last, wrapped) in [
        // フレーム 47500 から 47999 まで進み、0 へ
        (
            None,
            46988,
            501,
            0.7248077392578125,
            0.732421875,
            0.0000152587890625,
        ),
        // フレーム 38000 から 38399 まで進み、9600 へ
        (
            Some((0.2, 0.8)),
            37488,
            401,
            0.5798492431640625,
            0.5859375,
            0.1464996337890625,
        ),
    ] {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = numbered_fixture("lfs-p3", &fake);
        if let Some((from, to)) = range {
            fixture.put_loop_range(from, to);
        }
        // 停止中。 0.9 秒は範囲の外にある
        fixture.session_mut().seek(Seconds(0.9));
        fixture.settle();
        fixture.press(LOOP);
        fixture.settle();
        assert!(fixture.session().is_looping());
        assert_eq!(position(&fixture, &fake), 43200, "{range:?}");
        fixture.press(LOOP);
        fixture.settle();

        play_from(&mut fixture, &fake, start);
        let before = position(&fixture, &fake);
        fixture.press(LOOP);
        fixture.settle();

        assert_eq!(fixture.loop_range_secs(), range);
        assert_eq!(position(&fixture, &fake), before, "{range:?}");
        let output = read_left(&fake, frames);
        assert_eq!(output[0], first, "{range:?}");
        assert_eq!(output[frames - 2], last, "{range:?}");
        assert_eq!(output[frames - 1], wrapped, "{range:?}");
    }
}

// ---- P4・P6: 短すぎる選択 ----

/// (始めの x, 終わりの x, 操作の後のループ範囲, 操作の後の再生位置, ループ範囲になるか)。 曲は 1 秒 (x = 100)。
type CutCase = (f32, f32, (f64, f64), f64, bool);
const CUT_CASES: [CutCase; 5] = [
    // 曲の終わりで切った長さが 0.1 秒ちょうど
    (90.0, 200.0, (0.9, 1.0), 0.9, true),
    (91.0, 200.0, (0.2, 0.8), 0.3, false),
    (50.0, 59.0, (0.2, 0.8), 0.3, false),
    // 曲の終わりより後ろだけ
    (150.0, 200.0, (0.2, 0.8), 0.3, false),
    (50.0, 60.0, (0.5, 0.6), 0.5, true),
];

/// 1 秒の曲で、ループ範囲 (0.2, 0.8) と再生位置 0.3 秒を置いた場面。
fn short_song_fixture(label: &str) -> Fixture {
    let mut fixture = one_second_fixture(label);
    fixture.put_loop_range(0.2, 0.8);
    fixture.session_mut().seek(Seconds(0.3));
    fixture.harness.run();
    assert_playhead(&fixture, 0.3);
    fixture
}

fn assert_cut_cases(order: Order) {
    for (from, to, range, playhead, looped) in CUT_CASES {
        let mut fixture = short_song_fixture("lfs-p4-p6");
        let before = match order {
            Order::SelectThenOn => {
                fixture.drag_ruler_x(from, to);
                assert!(fixture.app().selection().is_some(), "x {from}〜{to}");
                let before = (notices(&fixture), fixture.painted_texts());
                fixture.click_button(LOOP);
                before
            }
            Order::OnThenSelect => {
                fixture.click_button(LOOP);
                let before = (notices(&fixture), fixture.painted_texts());
                fixture.drag_ruler_x(from, to);
                before
            }
        };

        fixture.assert_loop_range(range.0, range.1);
        assert_playhead(&fixture, playhead);
        fixture.assert_selection(None);
        fixture.assert_selection_drawn(None, &[]);
        assert!(fixture.session().is_looping(), "x {from}〜{to}");
        assert_eq!(notices(&fixture), before.0, "x {from}〜{to}");
        // 再生位置が動かないときは、画面の文字も変わらない
        if !looped {
            assert_eq!(fixture.painted_texts(), before.1, "x {from}〜{to}");
        }
    }
}

#[test]
fn p4_turning_the_loop_on_with_a_short_selection_only_clears_the_selection() {
    assert_cut_cases(Order::SelectThenOn);
}

#[test]
fn p6_a_short_selection_made_while_looping_is_only_cleared() {
    assert_cut_cases(Order::OnThenSelect);
}

#[test]
fn p4_turning_the_loop_on_without_tracks_clears_the_selection() {
    let mut fixture = Fixture::new("lfs-p4-empty");
    fixture.drag_ruler_x(100.0, 300.0);
    assert!(fixture.app().selection().is_some());
    assert_playhead(&fixture, 0.0);
    let before = notices(&fixture);

    fixture.click_button(LOOP);

    assert!(fixture.session().is_looping());
    fixture.assert_selection(None);
    assert_eq!(fixture.loop_range_secs(), None);
    assert_eq!(notices(&fixture), before);
    assert_playhead(&fixture, 0.0);
}

#[test]
fn p4_a_short_selection_being_played_keeps_repeating_after_the_loop_is_turned_on() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = numbered_fixture("lfs-p4-playing", &fake);
    fixture.drag_ruler(25.0, 30.0);
    fixture.assert_selection(Some((0.25, 0.3)));
    fixture.press("再生");
    fixture.settle();
    read_left(&fake, 512);

    fixture.press(LOOP);
    fixture.settle();

    fixture.assert_selection(None);
    assert_eq!(fixture.loop_range_secs(), None);
    assert!(fixture.session().is_looping());
    assert!(fixture.session().is_playing());
    let output = read_left(&fake, 4289);
    // フレーム 12512 から。 14399 の次が 12000 で、次の周も同じ
    assert_eq!(output[0], 0.1909332275390625);
    assert_eq!(output[1887], 0.2197265625);
    assert_eq!(output[1888], 0.1831207275390625);
    assert_eq!(output[4288], 0.1831207275390625);
}

#[test]
fn p6_a_drag_of_zero_length_while_looping_changes_nothing_and_leaves_no_selection() {
    let mut fixture = loop_fixture("lfs-p6-zero");
    fixture.put_loop_range(1.0, 3.0);
    fixture.set_looping(true);
    let (from, via) = (fixture.ruler_pos(500.0), fixture.ruler_pos(700.0));

    fixture.drag_through(&[from, via, from]);

    fixture.assert_loop_range(1.0, 3.0);
    fixture.assert_selection(None);
    assert_playhead(&fixture, 0.0);
    assert!(fixture.session().is_looping());
}

// ---- P5: 離した時点で置き換わる ----

#[test]
fn p5_the_loop_range_is_replaced_only_on_release() {
    let mut fixture = loop_fixture("lfs-p5");
    fixture.put_loop_range(1.0, 3.0);
    fixture.set_looping(true);

    fixture.press_and_move_ruler(500.0, 700.0);
    fixture.assert_loop_range(1.0, 3.0);
    fixture.assert_loop_drawn(Some((100.0, 300.0)), &[100.0, 300.0], true);
    fixture.release_ruler(700.0);

    fixture.assert_loop_range(5.0, 7.0);
    fixture.assert_selection(None);
    fixture.assert_selection_drawn(None, &[]);
    fixture.assert_loop_drawn(Some((500.0, 700.0)), &[500.0, 700.0], true);
    assert_playhead(&fixture, 5.0);
}

// ---- P7: 端の近く、取りやめ、開き直し ----

#[test]
fn p7_only_a_drag_starting_near_a_loop_edge_moves_the_edge() {
    // (押す x, 離す x, 離した後のループ範囲, 再生位置)
    for (from, to, range, playhead) in [
        // 端から 5 px ちょうどは端の移動で、再生位置は動かない
        (105.0, 155.0, (1.5, 3.0), 0.0),
        (106.0, 200.0, (1.06, 2.0), 1.06),
        // 帯の中
        (150.0, 250.0, (1.5, 2.5), 1.5),
    ] {
        let mut fixture = loop_fixture("lfs-p7-edge");
        fixture.put_loop_range(1.0, 3.0);
        fixture.set_looping(true);

        fixture.drag_ruler_x(from, to);

        fixture.assert_loop_range(range.0, range.1);
        fixture.assert_selection(None);
        assert_playhead(&fixture, playhead);
    }
}

#[test]
fn p7_losing_the_window_focus_while_looping_keeps_the_range_and_leaves_no_selection() {
    let mut fixture = loop_fixture("lfs-p7-focus");
    fixture.put_loop_range(1.0, 3.0);
    fixture.set_looping(true);
    fixture.press_and_move_ruler(500.0, 700.0);

    fixture.frame_with(vec![Event::WindowFocused(false)]);
    fixture.harness.run();
    fixture.release_ruler(700.0);

    fixture.assert_loop_range(1.0, 3.0);
    fixture.assert_selection(None);
    fixture.assert_selection_drawn(None, &[]);
}

/// 止めている開き直し。 捨てるときに放す (途中で失敗しても、`Session` を捨てる処理がワーカーを待ち続けない)。
/// `Fixture` より後に作って、先に捨てる。
pub(super) struct BlockedReopen(FakeOutput);

impl Drop for BlockedReopen {
    fn drop(&mut self) {
        self.0.release_opens();
    }
}

/// バッファサイズの変更で始まる出力の開き直しを止める。 放すまで `settle` を呼ぶと戻らないので、描画だけ進める。
#[must_use]
pub(super) fn block_reopen(fixture: &mut Fixture, fake: &FakeOutput) -> BlockedReopen {
    fake.block_opens();
    let blocked = BlockedReopen(fake.clone());
    fixture
        .session_mut()
        .set_buffer_size(BufferChoice::Fixed(512));
    fake.wait_until_open_blocked();
    fixture.harness.run_steps(3);
    blocked
}

/// 開き直しを放して、終わるのを待つ。
pub(super) fn finish_reopen(fixture: &mut Fixture, blocked: BlockedReopen) {
    drop(blocked);
    fixture.settle();
}

#[test]
fn p7_turning_the_loop_on_during_a_reopen_leaves_no_selection() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = numbered_fixture("lfs-p7-reopen-on", &fake);
    let blocked = block_reopen(&mut fixture, &fake);

    fixture.press(LOOP);
    // ボタンの表示が読む値は、まだ変わらない
    assert!(!fixture.session().is_looping());
    fixture.drag_ruler(25.0, 50.0);

    fixture.assert_selection(None);
    fixture.assert_loop_range(0.25, 0.5);
    finish_reopen(&mut fixture, blocked);
    assert!(fixture.session().is_looping());
    assert_eq!(position(&fixture, &fake), 12000);
    fixture.press("再生");
    fixture.settle();
    let output = read_left(&fake, 12001);
    assert_eq!(output[0], 0.1831207275390625);
    assert_eq!(output[11999], 0.3662109375);
    assert_eq!(output[12000], 0.1831207275390625);
}

#[test]
fn p7_turning_the_loop_off_during_a_reopen_keeps_the_next_selection() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = numbered_fixture("lfs-p7-reopen-off", &fake);
    fixture.put_loop_range(0.6, 0.8);
    fixture.press(LOOP);
    fixture.settle();
    let blocked = block_reopen(&mut fixture, &fake);

    fixture.press(LOOP);
    assert!(fixture.session().is_looping());
    fixture.drag_ruler(25.0, 50.0);

    fixture.assert_selection(Some((0.25, 0.5)));
    fixture.assert_loop_range(0.6, 0.8);
    finish_reopen(&mut fixture, blocked);
    assert!(!fixture.session().is_looping());
    fixture.assert_selection(Some((0.25, 0.5)));
}

// ---- P8: オフの動き ----

#[test]
fn p8_turning_the_loop_off_keeps_the_selection() {
    let mut fixture = loop_fixture("lfs-p8-keep");
    fixture.set_looping(true);
    // オンの間の範囲選択は画面の操作では残らないので、直接置く
    fixture.put_selection(2.0, 4.0);

    fixture.click_button(LOOP);

    assert!(!fixture.session().is_looping());
    fixture.assert_selection(Some((2.0, 4.0)));
}

#[test]
fn p8_while_not_looping_a_selection_stays_and_plays_once() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = numbered_fixture("lfs-p8", &fake);
    fixture.put_loop_range(0.6, 0.8);
    fixture.press(LOOP);
    fixture.settle();
    fixture.press(LOOP);
    fixture.settle();
    fixture.assert_loop_drawn(Some((60.0, 80.0)), &[60.0, 80.0], false);

    fixture.drag_ruler(25.0, 50.0);
    fixture.assert_selection(Some((0.25, 0.5)));
    fixture.assert_loop_range(0.6, 0.8);
    assert!(!fixture.session().is_looping());

    fixture.press("再生");
    fixture.settle();
    let output = read_left(&fake, 12001);
    assert_eq!(output[0], 0.1831207275390625);
    assert_eq!(output[11999], 0.3662109375);
    assert_eq!(output[12000], 0.0);
    fixture.settle();
    assert!(!fixture.session().is_playing());
    assert_eq!(position(&fixture, &fake), 12000);

    assert!(!fixture.playback_item_disabled(LOOP_SELECTION));
    fixture.choose_menu_item_stepping("再生", LOOP_SELECTION);
    fixture.settle();
    fixture.assert_loop_range(0.25, 0.5);
    fixture.assert_selection(None);
    assert!(fixture.session().is_looping());
}

// ---- P9: 目盛りのクリック ----

#[test]
fn p9_clicking_the_ruler_while_looping_only_moves_the_playhead() {
    let mut fixture = loop_fixture("lfs-p9");
    fixture.put_loop_range(1.0, 3.0);
    fixture.set_looping(true);
    // 範囲の中と外
    for (x, playhead) in [(200.0, 2.0), (600.0, 6.0)] {
        let pos = fixture.ruler_pos(x);
        fixture.click_at(pos);
        fixture.assert_loop_range(1.0, 3.0);
        assert_playhead(&fixture, playhead);
        assert!(fixture.session().is_looping());
    }

    fixture.click_menu("再生");
    fixture.click_button("ループ範囲を消す");
    assert_eq!(fixture.loop_range_secs(), None);
}

// ---- P10: 履歴と保存 ----

#[test]
fn p10_looping_a_selection_does_not_touch_the_history_and_undo_does_not_change_the_loop() {
    let mut fixture = loop_fixture("lfs-p10");
    fixture.save_as("lfs-p10");
    let state = |fixture: &Fixture| {
        let session = fixture.session();
        (
            session.history_len(),
            session.is_dirty(),
            session.can_undo(),
        )
    };
    let before = state(&fixture);
    assert!(!before.1, "前提: 保存した直後");

    // P1 の操作
    fixture.drag_ruler_x(200.0, 500.0);
    fixture.click_button(LOOP);
    fixture.assert_loop_range(2.0, 5.0);
    assert_eq!(state(&fixture), before);
    // P5 の操作
    fixture.drag_ruler_x(600.0, 800.0);
    fixture.assert_loop_range(6.0, 8.0);
    assert_eq!(state(&fixture), before);

    let track = fixture.track_at(0).id;
    assert!(
        fixture
            .session_mut()
            .apply(Command::SetVolume { track, db: -6.0 })
    );
    fixture.harness.run();
    for command in [ToolbarCommand::Undo, ToolbarCommand::Redo] {
        fixture.harness.state_mut().run_toolbar_command(command);
        fixture.harness.run();
        fixture.assert_loop_range(6.0, 8.0);
        assert!(fixture.session().is_looping());
    }
}

// ---- 実装計画の Review Focus ----

#[test]
fn focus_a_selection_after_looping_the_selection_during_a_reopen_replaces_the_range() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = numbered_fixture("lfs-focus-menu", &fake);
    let blocked = block_reopen(&mut fixture, &fake);
    fixture.drag_ruler(25.0, 50.0);
    fixture.choose_menu_item_stepping("再生", LOOP_SELECTION);
    fixture.assert_loop_range(0.25, 0.5);
    assert!(!fixture.session().is_looping());

    fixture.drag_ruler(60.0, 90.0);

    fixture.assert_selection(None);
    fixture.assert_loop_range(0.6, 0.9);
    finish_reopen(&mut fixture, blocked);
    assert!(fixture.session().is_looping());
    assert_eq!(position(&fixture, &fake), 28800);
    fixture.press("再生");
    fixture.settle();
    let output = read_left(&fake, 14401);
    assert_eq!(output[0], 0.4394683837890625);
    assert_eq!(output[14399], 0.6591796875);
    assert_eq!(output[14400], 0.4394683837890625);
}

#[test]
fn focus_the_last_switch_during_a_reopen_decides_what_a_selection_does() {
    // (開き直しの前のオン・オフ, 最中の操作, 選んだ範囲がループ範囲になるか)
    for (looping, switches, looped) in [
        (false, &[true, false, true][..], true),
        (false, &[true, false][..], false),
        (true, &[false, true, false][..], false),
        (true, &[false, true][..], true),
    ] {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = numbered_fixture("lfs-focus-switches", &fake);
        fixture.put_loop_range(0.6, 0.8);
        fixture.set_looping(looping);
        let blocked = block_reopen(&mut fixture, &fake);
        for &switch in switches {
            fixture
                .harness
                .state_mut()
                .run_toolbar_command(ToolbarCommand::SetLoop(switch));
        }
        fixture.harness.run_steps(3);

        fixture.drag_ruler(25.0, 50.0);

        if looped {
            fixture.assert_selection(None);
            fixture.assert_loop_range(0.25, 0.5);
        } else {
            fixture.assert_selection(Some((0.25, 0.5)));
            fixture.assert_loop_range(0.6, 0.8);
        }
        finish_reopen(&mut fixture, blocked);
        assert_eq!(fixture.session().is_looping(), looped, "{switches:?}");
    }
}

#[test]
fn focus_turning_the_loop_on_during_a_new_drag_loops_the_range_on_release() {
    for previous in [None, Some((6.0, 8.0))] {
        let mut fixture = loop_fixture("lfs-focus-new-drag");
        if let Some((start, end)) = previous {
            fixture.put_selection(start, end);
        }
        fixture.press_and_move_ruler(200.0, 500.0);

        fixture
            .harness
            .state_mut()
            .run_toolbar_command(ToolbarCommand::SetLoop(true));
        fixture.harness.run();
        // 押している間にオンにした時点の範囲選択は、先にループ範囲になる
        assert_eq!(fixture.loop_range_secs(), previous);
        fixture.assert_selection(None);
        fixture.assert_selection_drawn(Some((200.0, 500.0)), &[200.0, 500.0]);
        fixture.release_ruler(500.0);

        fixture.assert_loop_range(2.0, 5.0);
        fixture.assert_selection(None);
        fixture.assert_selection_drawn(None, &[]);
    }
}

#[test]
fn focus_turning_the_loop_on_during_an_edge_drag_loops_the_selection_as_it_was() {
    let mut fixture = loop_fixture("lfs-focus-edge-drag");
    fixture.put_selection(2.0, 4.0);
    fixture.press_and_move_ruler(200.0, 300.0);

    fixture
        .harness
        .state_mut()
        .run_toolbar_command(ToolbarCommand::SetLoop(true));
    fixture.harness.run();
    fixture.assert_loop_range(2.0, 4.0);
    fixture.assert_selection(None);
    fixture.assert_selection_drawn(None, &[]);
    fixture.release_ruler(300.0);

    fixture.assert_loop_range(2.0, 4.0);
    fixture.assert_selection(None);
    fixture.assert_selection_drawn(None, &[]);
}

#[test]
fn focus_a_selection_past_the_end_of_the_song_is_cut_there() {
    let mut fixture = one_second_fixture("lfs-focus-end");
    fixture.click_button(LOOP);

    fixture.drag_ruler_x(50.0, 200.0);

    fixture.assert_loop_range(0.5, 1.0);
    fixture.assert_selection(None);
}
