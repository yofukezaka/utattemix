//! ループ範囲の再生のテスト (feature doc f147 の L4・L6・L7・L9・L10・L11 のうち vox-core の部分)。
//! 偽のデバイスのコールバックを直接呼んで、決まった順に駆動する (時間に頼って待たない)。
//! 曲は 48000 Hz、モノラルの番号付きの信号 (フレーム i のサンプルが (i + 1) ÷ 65536) で、長さ 3.0 s。
// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use crate::project_tests::Rig;
use crate::{Command, MIN_LOOP_RANGE_SECONDS, RateChoice, Seconds, TrackId};

/// 曲の長さ (フレーム)。 3.0 s、48000 Hz。
const SONG_FRAMES: usize = 144_000;
const RATE: u64 = 48_000;

/// 番号付きの信号のフレーム `frame` のサンプル。
fn sample(frame: usize) -> f32 {
    (frame + 1) as f32 / 65_536.0
}

fn s(seconds: f64) -> Seconds {
    Seconds(seconds)
}

fn range(from: f64, to: f64) -> Option<(Seconds, Seconds)> {
    Some((s(from), s(to)))
}

/// 3.0 s の番号付きの信号のトラックを 1 つ持つ治具。
fn song_rig() -> Rig {
    let mut rig = Rig::new();
    let samples: Vec<f32> = (0..SONG_FRAMES).map(sample).collect();
    rig.add_track(&samples);
    rig.session.wait_audio_idle();
    rig
}

/// コールバックを `frames` フレーム分進める (1 回のフレーム数を抑えるため、2048 フレームずつ)。
fn advance(rig: &Rig, frames: u64) {
    let mut remaining = frames;
    while remaining > 0 {
        let n = remaining.min(2048);
        rig.read(n as usize);
        remaining -= n;
    }
}

/// 送った操作をエンジンに取り込ませる。
fn apply(rig: &Rig) {
    rig.fake.callback(0);
}

fn playhead(rig: &Rig) -> u64 {
    rig.session.playhead_frames()
}

fn seek_to(rig: &mut Rig, seconds: f64) {
    rig.session.seek(s(seconds));
    apply(rig);
}

// ---- L6: 選択範囲をループ範囲にする ----

#[test]
fn l6_looping_the_selection_while_stopped_sets_the_range_and_moves_to_its_start() {
    let mut rig = song_rig();
    rig.session.set_selection(range(1.0, 2.0));
    assert!(!rig.session.is_looping());

    assert!(rig.session.can_loop_selection());
    assert!(rig.session.loop_selection());
    apply(&rig);

    assert_eq!(rig.session.loop_range(), range(1.0, 2.0));
    assert!(rig.session.is_looping());
    assert!(!rig.session.is_playing());
    assert_eq!(playhead(&rig), RATE);
}

#[test]
fn l6_looping_the_selection_while_paused_moves_to_its_start() {
    let mut rig = song_rig();
    seek_to(&mut rig, 0.5);
    rig.session.play();
    advance(&rig, 1024);
    rig.session.pause();
    apply(&rig);
    assert!(!rig.session.is_playing());
    rig.session.set_selection(range(1.0, 2.0));

    assert!(rig.session.loop_selection());
    apply(&rig);

    assert!(rig.session.is_looping());
    assert!(!rig.session.is_playing());
    assert_eq!(playhead(&rig), RATE);
}

#[test]
fn l6_looping_the_selection_while_playing_does_not_jump_and_follows_the_range() {
    let mut rig = song_rig();
    seek_to(&mut rig, 0.5);
    rig.session.play();
    advance(&rig, 1024);
    let before = playhead(&rig);
    assert_eq!(before, 24_000 + 1024);
    rig.session.set_selection(range(1.0, 2.0));

    assert!(rig.session.loop_selection());
    apply(&rig);

    assert!(rig.session.is_looping());
    assert!(rig.session.is_playing());
    assert_eq!(playhead(&rig), before);
    // 位置が範囲の始めより前なので、範囲の終わり (2.0 s) まで進んでから、範囲の始め (1.0 s) に戻る
    advance(&rig, 2 * RATE - before + 100);
    assert_eq!(playhead(&rig), RATE + 100);
    assert!(rig.session.is_playing());
    // 停止で戻る位置は、再生を始めた位置のまま
    rig.session.stop();
    apply(&rig);
    assert_eq!(playhead(&rig), 24_000);
}

#[test]
fn l6_looping_the_selection_while_playing_the_selection_stops_the_selection_play() {
    let mut rig = song_rig();
    rig.session.set_selection(range(1.0, 2.0));
    rig.session.play();
    advance(&rig, 1024);
    let before = playhead(&rig);
    assert_eq!(before, RATE + 1024);
    // 選択範囲の再生を始めた後に、選択範囲を広げてから、ループ範囲にする
    rig.session.set_selection(range(1.0, 2.5));

    assert!(rig.session.loop_selection());
    apply(&rig);

    assert_eq!(rig.session.loop_range(), range(1.0, 2.5));
    assert!(rig.session.is_looping());
    assert!(rig.session.is_playing());
    assert_eq!(playhead(&rig), before);
    // 選択範囲の終わり (2.0 s) では戻らず、ループ範囲の終わり (2.5 s) まで進む
    advance(&rig, 2 * RATE - before + 100);
    assert_eq!(playhead(&rig), 2 * RATE + 100);
    advance(&rig, RATE / 2 - 100);
    assert_eq!(playhead(&rig), RATE);
    // 停止で戻る位置は、選択範囲の再生を始めた位置のまま
    rig.session.stop();
    apply(&rig);
    assert_eq!(playhead(&rig), RATE);
}

#[test]
fn l6_looping_the_selection_while_playing_the_selection_keeps_the_play_start() {
    let mut rig = song_rig();
    rig.session.set_selection(range(1.0, 2.0));
    rig.session.play();
    advance(&rig, 2048);
    assert!(rig.session.loop_selection());
    apply(&rig);

    rig.session.stop();
    apply(&rig);

    assert_eq!(playhead(&rig), RATE);
}

// ---- L7: 曲の終わりで切る・長さの下限 ----

#[test]
fn l7_the_selection_is_cut_at_the_end_of_the_song() {
    let mut rig = song_rig();
    rig.session.set_selection(range(2.5, 4.0));

    assert!(rig.session.can_loop_selection());
    assert!(rig.session.loop_selection());

    assert_eq!(rig.session.loop_range(), range(2.5, 3.0));
}

#[test]
fn l7_a_selection_exactly_the_minimum_length_after_the_cut_is_accepted() {
    let mut rig = song_rig();
    rig.session.set_selection(range(2.9, 4.0));

    assert!(rig.session.can_loop_selection());
    assert!(rig.session.loop_selection());

    assert_eq!(rig.session.loop_range(), range(2.9, 3.0));
}

#[test]
fn l7_a_selection_shorter_than_the_minimum_after_the_cut_changes_nothing() {
    let mut rig = song_rig();
    seek_to(&mut rig, 0.25);
    rig.session.set_selection(range(2.9000001, 4.0));

    assert!(!rig.session.can_loop_selection());
    assert!(!rig.session.loop_selection());
    apply(&rig);

    assert_eq!(rig.session.loop_range(), None);
    assert!(!rig.session.is_looping());
    assert_eq!(playhead(&rig), 12_000);
}

#[test]
fn l7_without_a_selection_the_selection_cannot_be_looped() {
    let mut rig = song_rig();

    assert!(!rig.session.can_loop_selection());
    assert!(!rig.session.loop_selection());
    assert_eq!(rig.session.loop_range(), None);
}

#[test]
fn l7_without_tracks_the_selection_cannot_be_looped() {
    let mut rig = Rig::new();
    rig.session.set_selection(range(1.0, 2.0));

    assert!(!rig.session.can_loop_selection());
    assert!(!rig.session.loop_selection());
}

#[test]
fn l7_set_loop_range_accepts_the_minimum_length_and_rejects_shorter_ranges() {
    let mut rig = song_rig();

    assert!(!rig.session.set_loop_range(range(1.0, 1.0999999)));
    assert_eq!(rig.session.loop_range(), None);
    assert!(
        rig.session
            .set_loop_range(range(1.0, 1.0 + MIN_LOOP_RANGE_SECONDS))
    );
    assert_eq!(
        rig.session.loop_range(),
        range(1.0, 1.0 + MIN_LOOP_RANGE_SECONDS)
    );
    assert!(!rig.session.set_loop_range(range(0.0, 0.0999999)));
    assert!(rig.session.set_loop_range(range(0.0, 0.1)));
    assert_eq!(rig.session.loop_range(), range(0.0, 0.1));
    // 始めが終わり以降の範囲は受け付けない。 何も変わらない
    assert!(!rig.session.set_loop_range(range(2.0, 1.0)));
    assert!(!rig.session.set_loop_range(range(2.0, 2.0)));
    assert_eq!(rig.session.loop_range(), range(0.0, 0.1));
    // 消す
    assert!(rig.session.set_loop_range(None));
    assert_eq!(rig.session.loop_range(), None);
}

#[test]
fn l7_a_loop_range_may_extend_past_the_end_of_the_song() {
    let mut rig = song_rig();

    assert!(rig.session.set_loop_range(range(2.5, 4.0)));

    assert_eq!(rig.session.loop_range(), range(2.5, 4.0));
}

// ---- L4: 曲の終わりから再生する ----

/// 曲の終わり (3.0 s) に再生位置を置いて「再生」を押し、最初の 4 フレームの左を返す。
fn play_from_the_end(rig: &mut Rig) -> Vec<f32> {
    seek_to(rig, 3.0);
    assert_eq!(playhead(rig), SONG_FRAMES as u64);
    rig.session.play();
    rig.read(4).0
}

#[test]
fn l4_playing_from_the_end_starts_at_the_loop_range_start_when_looping() {
    let mut rig = song_rig();
    assert!(rig.session.set_loop_range(range(1.0, 2.0)));
    rig.session.set_loop(true);

    let out = play_from_the_end(&mut rig);

    assert_eq!(out[0], sample(48_000));
    assert!(rig.session.is_playing());
    // 再生を始めた位置も範囲の始めになる
    rig.session.stop();
    apply(&rig);
    assert_eq!(playhead(&rig), RATE);
}

#[test]
fn l4_playing_from_the_end_starts_at_the_head_without_a_loop_range() {
    let mut rig = song_rig();
    rig.session.set_loop(true);

    let out = play_from_the_end(&mut rig);

    assert_eq!(out[0], sample(0));
    rig.session.stop();
    apply(&rig);
    assert_eq!(playhead(&rig), 0);
}

#[test]
fn l4_playing_from_the_end_starts_at_the_head_when_the_loop_is_off() {
    let mut rig = song_rig();
    assert!(rig.session.set_loop_range(range(1.0, 2.0)));

    let out = play_from_the_end(&mut rig);

    assert_eq!(out[0], sample(0));
}

#[test]
fn l4_playing_from_the_end_starts_at_the_head_when_the_range_starts_at_the_end_of_the_song() {
    let mut rig = song_rig();
    assert!(rig.session.set_loop_range(range(3.0, 4.0)));
    rig.session.set_loop(true);

    let out = play_from_the_end(&mut rig);

    assert_eq!(out[0], sample(0));
}

#[test]
fn l4_playing_from_the_middle_does_not_move_to_the_range_start() {
    let mut rig = song_rig();
    assert!(rig.session.set_loop_range(range(2.0, 2.5)));
    rig.session.set_loop(true);
    seek_to(&mut rig, 0.5);
    rig.session.play();

    let out = rig.read(4).0;

    assert_eq!(out[0], sample(24_000));
}

#[test]
fn l4_removing_the_track_does_not_change_the_range_and_undo_makes_it_work_again() {
    let mut rig = song_rig();
    assert!(rig.session.set_loop_range(range(2.0, 2.5)));
    rig.session.set_loop(true);

    assert!(
        rig.session
            .apply(Command::RemoveTrack { track: TrackId(1) })
    );
    assert_eq!(rig.session.loop_range(), range(2.0, 2.5));
    assert!(rig.session.undo());
    assert_eq!(rig.session.loop_range(), range(2.0, 2.5));
    rig.session.wait_audio_idle();
    let out = play_from_the_end(&mut rig);
    assert_eq!(out[0], sample(96_000));
}

// ---- L9: 持つ場所と消える場面 ----

#[test]
fn l9_a_new_project_clears_the_range_and_keeps_the_loop_setting() {
    let mut rig = song_rig();
    assert!(rig.session.set_loop_range(range(1.0, 2.0)));
    rig.session.set_loop(true);

    assert!(rig.session.new_project());
    apply(&rig);

    assert_eq!(rig.session.loop_range(), None);
    assert!(rig.session.is_looping());
}

#[test]
fn l9_a_new_project_clears_the_range_in_the_engine_too() {
    let mut rig = song_rig();
    assert!(rig.session.set_loop_range(range(1.0, 1.25)));
    rig.session.set_loop(true);
    assert!(rig.session.new_project());
    // 新しいドキュメントに同じ長さの曲を読み込む。 範囲が残っていれば、範囲の始めに戻って 1.25 s で折り返す
    let samples: Vec<f32> = (0..SONG_FRAMES).map(sample).collect();
    rig.add_track(&samples);
    rig.session.wait_audio_idle();
    seek_to(&mut rig, 1.0);
    rig.session.play();

    advance(&rig, 12_000 + 100);

    assert_eq!(playhead(&rig), RATE + 12_100);
}

#[test]
fn l9_opening_a_project_clears_the_range_and_keeps_the_loop_setting() {
    let mut rig = Rig::new();
    let saved = rig.p0();
    assert!(rig.session.set_loop_range(range(1.0, 2.0)));
    rig.session.set_loop(true);

    rig.open(&saved);

    assert_eq!(rig.session.loop_range(), None);
    assert!(rig.session.is_looping());
}

#[test]
fn l9_opening_a_project_with_the_loop_off_keeps_it_off() {
    let mut rig = Rig::new();
    let saved = rig.p0();
    assert!(rig.session.set_loop_range(range(1.0, 2.0)));

    rig.open(&saved);

    assert_eq!(rig.session.loop_range(), None);
    assert!(!rig.session.is_looping());
}

#[test]
fn l9_undo_and_redo_do_not_change_the_range() {
    let mut rig = song_rig();
    rig.session
        .reset_for_test((**rig.session.document()).clone());
    rig.session.apply(Command::SetVolume {
        track: TrackId(1),
        db: -6.0,
    });
    assert!(rig.session.set_loop_range(range(1.0, 2.0)));

    assert!(rig.session.undo());
    assert_eq!(rig.session.loop_range(), range(1.0, 2.0));
    assert!(rig.session.redo());
    assert_eq!(rig.session.loop_range(), range(1.0, 2.0));
}

// ---- L10: プロジェクト・履歴・保存に入らない ----

#[test]
fn l10_changing_the_range_does_not_touch_the_history_or_the_dirty_mark() {
    let mut rig = song_rig();
    rig.session
        .reset_for_test((**rig.session.document()).clone());
    rig.save(&rig.dir("song"));
    let history = rig.session.history_len();
    let can_undo = rig.session.can_undo();
    assert!(!rig.session.is_dirty());

    assert!(rig.session.set_loop_range(range(1.0, 2.0)));
    rig.session.set_selection(range(0.0, 0.5));
    assert!(rig.session.loop_selection());
    assert!(rig.session.set_loop_range(None));

    assert_eq!(rig.session.history_len(), history);
    assert!(!rig.session.is_dirty());
    assert_eq!(rig.session.can_undo(), can_undo);
}

#[test]
fn l10_the_saved_files_are_the_same_before_and_after_setting_a_range() {
    let mut rig = Rig::new();
    let dir = rig.p0();
    let files = |dir: &std::path::Path| -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path()).unwrap(),
                )
            })
            .collect();
        files.sort();
        files
    };
    let before = files(&dir);
    assert!(!before.is_empty());

    assert!(rig.session.set_loop_range(range(1.0, 2.0)));
    rig.session.set_loop(true);
    let events = rig.save_with(&rig.dir("p0"), true);
    assert!(!events.is_empty());

    assert_eq!(files(&dir), before);
}

// ---- L11: 出力のレートの変更と開き直し ----

/// 3.0 s の曲で、範囲 [1.0 s, 1.25 s) のループを `rate` の出力で再生中にして、1.0 s の位置から 1024 フレーム進めた状態。
fn playing_in_a_range(rate: u32) -> Rig {
    let mut rig = Rig::new();
    rig.session.set_sample_rate(RateChoice::Fixed(rate));
    rig.session.wait_audio_idle();
    let samples: Vec<f32> = (0..SONG_FRAMES).map(sample).collect();
    rig.add_track(&samples);
    rig.session.wait_audio_idle();
    assert_eq!(rig.session.output_rate(), rate);
    assert!(rig.session.set_loop_range(range(1.0, 1.25)));
    rig.session.set_loop(true);
    seek_to(&mut rig, 1.0);
    rig.session.play();
    advance(&rig, 1024);
    assert!(rig.session.is_playing());
    rig
}

/// 再生中に、範囲の終わり (フレーム `end`) で戻ることを確かめる。 戻り先は範囲の始め (フレーム `start`)。
fn assert_wraps_at(rig: &Rig, start: u64, end: u64) {
    let position = playhead(rig);
    assert!(
        (start..end).contains(&position),
        "{position} is not in {start}..{end}"
    );
    advance(rig, end - position + 100);
    assert_eq!(playhead(rig), start + 100);
    assert!(rig.session.is_playing());
}

#[test]
fn l11_changing_the_output_rate_while_playing_rebuilds_the_range_in_the_new_rate() {
    for (from, to) in [(48_000_u32, 44_100_u32), (44_100, 48_000)] {
        let mut rig = playing_in_a_range(from);
        rig.session.set_sample_rate(RateChoice::Fixed(to));
        rig.session.wait_audio_idle();

        assert_eq!(rig.session.output_rate(), to);
        assert_eq!(rig.session.loop_range(), range(1.0, 1.25));
        assert!(rig.session.is_playing());
        let start = u64::from(to);
        assert_wraps_at(&rig, start, start * 5 / 4);
    }
}

#[test]
fn l11_changing_the_output_rate_while_stopped_rebuilds_the_range_in_the_new_rate() {
    let mut rig = playing_in_a_range(48_000);
    rig.session.stop();
    apply(&rig);
    rig.session.set_sample_rate(RateChoice::Fixed(44_100));
    rig.session.wait_audio_idle();
    assert_eq!(rig.session.loop_range(), range(1.0, 1.25));
    seek_to(&mut rig, 1.0);
    rig.session.play();

    assert_wraps_at(&rig, 44_100, 55_125);
}

#[test]
fn l11_a_range_set_during_a_reopen_arrives_after_the_reopen() {
    let mut rig = Rig::new();
    let samples: Vec<f32> = (0..SONG_FRAMES).map(sample).collect();
    rig.add_track(&samples);
    rig.session.wait_audio_idle();
    rig.session.set_loop(true);
    seek_to(&mut rig, 1.0);
    rig.session.play();
    advance(&rig, 1024);

    rig.fake.block_opens();
    rig.session.set_sample_rate(RateChoice::Fixed(44_100));
    rig.fake.wait_until_open_blocked();
    assert!(rig.session.set_loop_range(range(1.0, 1.25)));
    // 秒の正本は、受けた時点ですぐ変わる
    assert_eq!(rig.session.loop_range(), range(1.0, 1.25));
    rig.fake.release_opens();
    rig.session.wait_audio_idle();

    assert_eq!(rig.session.output_rate(), 44_100);
    assert_eq!(rig.session.loop_range(), range(1.0, 1.25));
    assert_wraps_at(&rig, 44_100, 55_125);
}

#[test]
fn l11_looping_the_selection_during_a_reopen_moves_to_its_start_after_the_reopen() {
    let mut rig = song_rig();
    seek_to(&mut rig, 0.25);
    rig.session.set_selection(range(1.0, 2.0));

    rig.fake.block_opens();
    rig.session.set_sample_rate(RateChoice::Fixed(44_100));
    rig.fake.wait_until_open_blocked();
    assert!(rig.session.loop_selection());
    assert_eq!(rig.session.loop_range(), range(1.0, 2.0));
    rig.fake.release_opens();
    rig.session.wait_audio_idle();
    apply(&rig);

    assert_eq!(rig.session.output_rate(), 44_100);
    assert!(rig.session.is_looping());
    assert!(!rig.session.is_playing());
    // 開き直した後に、新しいレートでの範囲の始めへ移る
    assert_eq!(playhead(&rig), 44_100);
}

#[test]
fn l11_a_range_cleared_during_a_reopen_is_cleared_after_the_reopen() {
    let mut rig = playing_in_a_range(48_000);

    rig.fake.block_opens();
    rig.session.set_sample_rate(RateChoice::Fixed(44_100));
    rig.fake.wait_until_open_blocked();
    assert!(rig.session.set_loop_range(None));
    rig.fake.release_opens();
    rig.session.wait_audio_idle();

    assert_eq!(rig.session.loop_range(), None);
    // 範囲は効かない。 位置は 1.25 s を越えて進む
    advance(&rig, 12_000);
    assert!(playhead(&rig) > 56_000, "{}", playhead(&rig));
}

// ---- f181: 直前の操作で決まったループ再生のオン・オフ ----

#[test]
fn f181_loop_requested_is_the_current_setting_without_a_reopen() {
    let mut rig = song_rig();

    rig.session.set_loop(true);
    assert!(rig.session.loop_requested());
    rig.session.set_loop(false);
    assert!(!rig.session.loop_requested());
}

#[test]
fn f181_loop_requested_follows_the_last_operation_during_a_reopen() {
    let mut rig = song_rig();
    rig.session.set_selection(range(1.0, 2.0));
    rig.fake.block_opens();
    rig.session.set_sample_rate(RateChoice::Fixed(44_100));
    rig.fake.wait_until_open_blocked();

    rig.session.set_loop(true);
    assert!(rig.session.loop_requested());
    // ボタンの表示が読む値は、開き直しが終わるまで変わらない
    assert!(!rig.session.is_looping());
    rig.session.set_loop(false);
    assert!(!rig.session.loop_requested());
    // 「選択範囲をループ範囲にする」でもオンになる。 最後に溜めた操作はオン・オフではない
    assert!(rig.session.loop_selection());
    assert!(rig.session.loop_requested());
    assert!(!rig.session.is_looping());
    rig.fake.release_opens();
    rig.session.wait_audio_idle();

    assert!(rig.session.loop_requested());
    assert!(rig.session.is_looping());
}

#[test]
fn f181_loop_requested_keeps_the_setting_from_before_a_reopen() {
    let mut rig = song_rig();
    rig.session.set_loop(true);
    rig.fake.block_opens();
    rig.session.set_sample_rate(RateChoice::Fixed(44_100));
    rig.fake.wait_until_open_blocked();

    assert!(rig.session.loop_requested());
    rig.session.set_loop(false);
    assert!(!rig.session.loop_requested());
    assert!(rig.session.is_looping());
    rig.fake.release_opens();
    rig.session.wait_audio_idle();

    assert!(!rig.session.loop_requested());
    assert!(!rig.session.is_looping());
}
