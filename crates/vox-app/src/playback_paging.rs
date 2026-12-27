//! 再生中のページ送りの判定 (design doc `docs/superpowers/specs/2026-12-26-playback-paging-design.md`)。
//!
//! egui の型を持たない純粋なロジック。 操作の経路は印 (`note_*`) だけを付け、描画のたびに 1 回呼ぶ `update` が
//! 横軸の表示開始時刻を動かす。 拡大率は変えない。

use vox_core::Seconds;

use crate::time_axis::TimeAxis;

/// `update` が読む、その描画の再生と画面の状態。
#[derive(Debug, Clone, Copy)]
pub struct PagingInput {
    pub playhead: Seconds,
    pub playing: bool,
    pub looping: bool,
    /// 出力のストリームの開き直しの最中か。
    pub reopening: bool,
    /// マウスのボタンを押しているか。
    pub button_down: bool,
    pub project_len: Seconds,
}

/// 右端と左端の判定で許す丸めの誤差 (px)。 44100 Hz の 1 フレームは、既定の拡大率で 0.002 px なので、越えた直後は見逃さない。
const EDGE_TOLERANCE_PX: f64 = 1e-6;

/// 再生位置がこれを超えて前の時刻へ戻ったら、飛んだとみなす。 レートの変換の丸めを飛びと数えないためである。
const BACKWARD_TOLERANCE: Seconds = Seconds(0.001);

/// ページ送りの状態。
#[derive(Debug, Default)]
pub struct PlaybackPaging {
    /// 前の判定で再生していたか。
    playing: bool,
    /// 前の判定の再生位置。
    playhead: Seconds,
    /// 前の判定でループ再生がオンだったか。
    looping: bool,
    /// 手の操作で再生位置が見えなくなり、休んでいる。
    resting: bool,
    /// 再生を始めたか再生位置が飛んで、まだ表示を動かしていない。
    jumped: bool,
    /// 手の操作で表示が動いた印。
    moved_by_hand: bool,
    /// 再生位置を移した印。
    seeked: bool,
    /// 再生を始めた印。
    play_started: bool,
}

impl PlaybackPaging {
    /// 手の操作で表示が動いた。
    pub fn note_moved_by_hand(&mut self) {
        self.moved_by_hand = true;
    }

    /// 再生位置を移した。
    pub fn note_seek(&mut self) {
        self.seeked = true;
    }

    /// 再生を始めた。
    pub fn note_play_started(&mut self) {
        self.play_started = true;
    }

    /// 手の操作で再生位置が見えなくなり、ページ送りが休んでいるか。
    pub fn is_resting(&self) -> bool {
        self.resting
    }

    /// 休みを解き、`playhead` が左端に来るように表示を動かす (曲の終わりより先は表示しない)。 手の操作には数えない。
    pub fn return_to_playhead(
        &mut self,
        viewport: &mut TimeAxis,
        playhead: Seconds,
        project_len: Seconds,
    ) {
        self.resting = false;
        self.jumped = false;
        self.moved_by_hand = false;
        move_to(viewport, playhead, project_len);
    }

    /// 描画のたびに 1 回呼び、必要なら `viewport` の表示開始時刻を動かす。 手順の順序に意味がある。
    pub fn update(&mut self, viewport: &mut TimeAxis, input: PagingInput) {
        // 表示幅がない間は、印も状態も変えない
        if viewport.width_px <= 0.0 {
            return;
        }
        if !input.playing {
            *self = Self::default();
            return;
        }
        let started = std::mem::take(&mut self.play_started) || !self.playing;
        // 開き直しの最中の移動は、終わってから再生位置に効くので、印を残しておく
        let seeked = !input.reopening && std::mem::take(&mut self.seeked);
        let back = !started && self.playhead.0 - input.playhead.0 > BACKWARD_TOLERANCE.0;
        // ループ再生がオフで移動でもないのに戻ったのは、ふつうは自動で止まる瞬間である (再生位置は止まった後の値で、
        // 再生中かはまだ真)。 次の描画でも再生中なら動かす
        let unsure = back && !seeked && !self.looping && !input.looping;
        let moved_by_hand = std::mem::take(&mut self.moved_by_hand);
        self.playing = true;
        self.playhead = input.playhead;
        self.looping = input.looping;

        if started {
            self.resting = false;
        }
        if started || seeked || back {
            self.jumped = true;
        }
        if is_visible(viewport, input.playhead) {
            self.resting = false;
            self.jumped = false;
            return;
        }
        if moved_by_hand && !started {
            self.resting = true;
        }
        if self.resting {
            self.jumped = false;
            return;
        }
        if input.button_down || unsure {
            return;
        }
        if std::mem::take(&mut self.jumped) {
            move_to(viewport, input.playhead, input.project_len);
        } else if viewport.time_to_x(input.playhead) > viewport.width_px {
            viewport.scroll_by(viewport.view_sec(), input.project_len);
            if !is_visible(viewport, input.playhead) {
                move_to(viewport, input.playhead, input.project_len);
            }
        }
    }
}

/// `playhead` が表示の中 (両端を含む) にあるか。
fn is_visible(viewport: &TimeAxis, playhead: Seconds) -> bool {
    let x = viewport.time_to_x(playhead);
    (-EDGE_TOLERANCE_PX..=viewport.width_px + EDGE_TOLERANCE_PX).contains(&x)
}

/// `playhead` が左端に来るように表示を動かす (曲の終わりより先は表示しない)。
fn move_to(viewport: &mut TimeAxis, playhead: Seconds, project_len: Seconds) {
    viewport.start_sec = playhead;
    viewport.clamp(project_len);
}

#[cfg(test)]
mod tests {
    //! 表示幅 1000 px、100 px/秒 (1 画面 10 秒)、断らなければ曲は 60 秒。 期待値は literal。

    use super::*;

    /// 判定 1 件と、その入力と横軸。
    struct Scene {
        paging: PlaybackPaging,
        axis: TimeAxis,
        playing: bool,
        looping: bool,
        reopening: bool,
        button_down: bool,
        project_len: f64,
    }

    impl Scene {
        /// 表示開始時刻 `start`。 まだ一度も判定していないので、次の `at` は再生の始まりになる。
        fn new(start: f64) -> Scene {
            Scene {
                paging: PlaybackPaging::default(),
                axis: TimeAxis {
                    start_sec: Seconds(start),
                    pixels_per_second: 100.0,
                    width_px: 1000.0,
                },
                playing: true,
                looping: false,
                reopening: false,
                button_down: false,
                project_len: 60.0,
            }
        }

        /// 表示開始時刻 `start` で、見えている再生位置 `playhead` の再生がすでに始まっている場面。
        #[track_caller]
        fn playing_at(start: f64, playhead: f64) -> Scene {
            let mut scene = Scene::new(start);
            assert_eq!(scene.at(playhead), start, "始まりの位置は見えている");
            scene
        }

        /// 再生位置 `playhead` の描画を 1 回行い、表示開始時刻を返す。
        fn at(&mut self, playhead: f64) -> f64 {
            let input = PagingInput {
                playhead: Seconds(playhead),
                playing: self.playing,
                looping: self.looping,
                reopening: self.reopening,
                button_down: self.button_down,
                project_len: Seconds(self.project_len),
            };
            self.paging.update(&mut self.axis, input);
            self.axis.start_sec.0
        }

        /// 手で表示開始時刻を `start` に動かす (印を付ける)。
        fn move_by_hand(&mut self, start: f64) {
            self.axis.start_sec = Seconds(start);
            self.paging.note_moved_by_hand();
        }

        /// 表示開始時刻 0 のまま、再生位置が右の外の 12 秒になる手の操作をして、休む。
        #[track_caller]
        fn resting_right_of_view() -> Scene {
            let mut scene = Scene::playing_at(0.0, 5.0);
            scene.paging.note_moved_by_hand();
            assert_eq!(scene.at(12.0), 0.0, "休む");
            scene
        }
    }

    // ---- P1: 右端から出たら 1 画面分 ----

    #[test]
    fn p1_the_view_pages_only_after_the_playhead_passes_the_right_edge() {
        for (start, edge, past, paged) in [(0.0, 10.0, 10.001, 10.0), (5.0, 15.0, 15.001, 15.0)] {
            let mut scene = Scene::playing_at(start, start);
            assert_eq!(scene.at(edge), start, "右端ちょうど {edge}");
            assert_eq!(scene.at(past), paged, "越えた直後 {past}");
            assert_eq!(scene.axis.pixels_per_second, 100.0);
        }
    }

    #[test]
    fn p1_the_edges_allow_a_rounding_error_of_a_millionth_of_a_pixel() {
        // 右端: x = 1000.0000001 px は中、1000.000002 px は外
        let mut scene = Scene::playing_at(5.0, 5.0);
        assert_eq!(scene.at(15.000000001), 5.0);
        assert_eq!(scene.at(15.00000002), 15.0);
        // 左端: x = −0.0000001 px は中、−0.000002 px は外
        assert_eq!(Scene::new(20.0).at(19.999999999), 20.0);
        assert_eq!(Scene::new(20.0).at(19.99999998), 19.99999998);
    }

    // ---- P2: 曲の終わりより先を表示しない ----

    #[test]
    fn p2_paging_stops_at_the_end_of_the_song() {
        // 残りが 1 画面分より短い (5 秒) と、長い (15 秒)
        for (start, past, paged) in [(45.0, 55.001, 50.0), (35.0, 45.001, 45.0)] {
            let mut scene = Scene::playing_at(start, start);
            assert_eq!(scene.at(past), paged, "{start}");
        }
    }

    #[test]
    fn p2_a_song_that_fits_in_the_view_never_scrolls() {
        for len in [10.0, 9.0] {
            let mut scene = Scene::new(0.0);
            scene.project_len = len;
            for playhead in [0.0, 5.0, 9.999, 10.0, 10.001] {
                assert_eq!(scene.at(playhead), 0.0, "曲 {len} 秒、位置 {playhead}");
            }
            scene.paging.note_seek();
            assert_eq!(scene.at(12.0), 0.0, "曲 {len} 秒、飛んだ先");
        }
    }

    #[test]
    fn p2_starting_and_jumping_near_the_end_keep_the_view_inside_the_song() {
        for (playhead, expected) in [(49.0, 49.0), (51.0, 50.0)] {
            // 再生の始まり
            assert_eq!(Scene::new(0.0).at(playhead), expected, "始まり {playhead}");
            // 移した先
            let mut scene = Scene::playing_at(0.0, 5.0);
            scene.paging.note_seek();
            assert_eq!(scene.at(playhead), expected, "移動 {playhead}");
        }
        // 折り返しの先
        let mut scene = Scene::playing_at(50.0, 55.0);
        scene.looping = true;
        assert_eq!(scene.at(55.5), 50.0);
        assert_eq!(scene.at(49.0), 49.0);
        // 曲の終わりから 1 画面分より後ろへの折り返し。 表示の中から戻る折り返しでは表示の外にならないので、
        // ボタンを押している間に右端を大きく越えてから折り返す
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.looping = true;
        scene.button_down = true;
        assert_eq!(scene.at(55.0), 0.0);
        assert_eq!(scene.at(51.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(51.0), 50.0);
    }

    // ---- P3: 1 画面分で足りないとき ----

    #[test]
    fn p3_the_playhead_goes_to_the_left_edge_when_one_page_is_not_enough() {
        for (playhead, expected) in [(20.0, 10.0), (20.001, 20.001)] {
            let mut scene = Scene::playing_at(0.0, 9.9);
            assert_eq!(scene.at(playhead), expected, "{playhead}");
        }
    }

    // ---- P4: 手の操作 ----

    #[test]
    fn p4_a_hand_move_that_keeps_the_playhead_visible_does_not_rest() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.paging.note_moved_by_hand();
        assert_eq!(scene.at(5.0), 0.0);
        assert_eq!(scene.at(10.001), 10.0);
    }

    #[test]
    fn p4_a_hand_move_that_hides_the_playhead_rests() {
        // 再生位置が右の外
        let mut scene = Scene::resting_right_of_view();
        assert_eq!(scene.at(13.0), 0.0);
        // 左の外
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.move_by_hand(20.0);
        assert_eq!(scene.at(12.0), 20.0);
        assert_eq!(scene.at(31.0), 20.0, "先へ進んでも休んだまま");
    }

    // ---- f201: ボタンで再生位置へ戻る ----

    impl Scene {
        fn return_to(&mut self, playhead: f64) -> f64 {
            self.paging.return_to_playhead(
                &mut self.axis,
                Seconds(playhead),
                Seconds(self.project_len),
            );
            self.axis.start_sec.0
        }
    }

    #[test]
    fn f201_resting_is_reported_only_while_the_paging_rests() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        assert!(!scene.paging.is_resting(), "見えている");
        scene.move_by_hand(20.0);
        assert_eq!(scene.at(5.0), 20.0);
        assert!(scene.paging.is_resting(), "手で動かして見えない");
        scene.move_by_hand(0.0);
        assert_eq!(scene.at(5.0), 0.0);
        assert!(!scene.paging.is_resting(), "手で戻した");
    }

    #[test]
    fn f201_returning_shows_the_playhead_at_the_left_edge_and_pages_again() {
        let mut scene = Scene::resting_right_of_view();
        assert_eq!(scene.return_to(12.0), 12.0);
        assert!(!scene.paging.is_resting());
        assert_eq!(scene.at(12.0), 12.0);
        assert_eq!(scene.at(22.0), 12.0, "右端ちょうど");
        assert_eq!(scene.at(22.001), 22.0, "右端を越えた");
    }

    #[test]
    fn f201_returning_near_the_end_keeps_the_view_inside_the_song() {
        for (playhead, expected) in [(49.999, 49.999), (50.0, 50.0), (55.0, 50.0)] {
            let mut scene = Scene::resting_right_of_view();
            assert_eq!(scene.return_to(playhead), expected, "{playhead}");
        }
    }

    #[test]
    fn f201_returning_forgets_a_hand_move_not_yet_judged() {
        let mut scene = Scene::resting_right_of_view();
        scene.paging.note_moved_by_hand();
        assert_eq!(scene.return_to(12.0), 12.0);
        // 手の操作の印が残っていれば、表示の外の 30 秒で休んで 12 秒のままになる
        assert_eq!(scene.at(30.0), 22.0);
    }

    // ---- P5: 再開 ----

    #[test]
    fn p5_paging_resumes_when_the_playback_reaches_the_view() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.move_by_hand(20.0);
        assert_eq!(scene.at(18.0), 20.0);
        assert_eq!(scene.at(20.5), 20.0);
        assert_eq!(scene.at(30.001), 30.0);
    }

    #[test]
    fn p5_paging_resumes_when_the_view_is_moved_back_by_hand() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.move_by_hand(20.0);
        assert_eq!(scene.at(12.0), 20.0);
        scene.move_by_hand(5.0);
        assert_eq!(scene.at(12.0), 5.0);
        assert_eq!(scene.at(15.001), 15.0);
    }

    #[test]
    fn p5_paging_resumes_when_the_playhead_is_moved_into_the_view() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.move_by_hand(20.0);
        assert_eq!(scene.at(35.0), 20.0);
        scene.paging.note_seek();
        assert_eq!(scene.at(25.0), 20.0);
        assert_eq!(scene.at(30.001), 30.0);
    }

    #[test]
    fn p5_paging_resumes_when_the_loop_wraps_into_the_view() {
        let mut scene = Scene::resting_right_of_view();
        scene.looping = true;
        assert_eq!(scene.at(5.0), 0.0);
        assert_eq!(scene.at(10.001), 10.0);
    }

    #[test]
    fn p5_a_jump_outside_the_view_while_resting_does_not_move() {
        // 移動
        let mut scene = Scene::resting_right_of_view();
        scene.paging.note_seek();
        assert_eq!(scene.at(40.0), 0.0);
        assert_eq!(scene.at(41.0), 0.0);
        // 折り返し
        let mut scene = Scene::playing_at(20.0, 25.0);
        scene.looping = true;
        scene.move_by_hand(40.0);
        assert_eq!(scene.at(26.0), 40.0);
        assert_eq!(scene.at(3.0), 40.0);
        assert_eq!(scene.at(4.0), 40.0);
    }

    // ---- P6: 手の操作でない変化 ----

    #[test]
    fn p6_a_narrower_view_pages_only_when_the_playhead_falls_off_the_right_edge() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.axis.width_px = 800.0;
        assert_eq!(scene.at(8.0), 0.0);
        assert_eq!(scene.at(8.001), 8.0);
    }

    // ---- P7: ループ ----

    #[test]
    fn p7_a_loop_longer_than_the_view_is_followed_on_every_round() {
        let mut scene = Scene::playing_at(10.0, 14.0);
        scene.looping = true;
        for round in 1..=2 {
            assert_eq!(scene.at(2.0), 2.0, "{round} 周目の折り返し");
            assert_eq!(scene.at(11.0), 2.0, "{round} 周目");
            assert_eq!(scene.at(12.001), 12.0, "{round} 周目の右端");
            assert_eq!(scene.at(14.0), 12.0, "{round} 周目の終わり");
        }
    }

    #[test]
    fn p7_a_short_loop_inside_the_view_does_not_move() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.looping = true;
        assert_eq!(scene.at(3.0), 0.0);
        assert_eq!(scene.at(5.0), 0.0);
        assert_eq!(scene.at(3.0), 0.0);
    }

    #[test]
    fn p7_a_short_loop_across_a_page_boundary_settles_after_one_round() {
        let mut scene = Scene::playing_at(0.0, 9.5);
        scene.looping = true;
        assert_eq!(scene.at(10.001), 10.0);
        assert_eq!(scene.at(9.5), 9.5);
        for playhead in [10.001, 10.5, 9.5, 10.001, 10.5] {
            assert_eq!(scene.at(playhead), 9.5, "{playhead}");
        }
    }

    // ---- P9: 再生の始まり ----

    #[test]
    fn p9_starting_moves_only_when_the_playhead_is_outside() {
        assert_eq!(Scene::new(0.0).at(0.0), 0.0);
        assert_eq!(Scene::new(0.0).at(10.0), 0.0);
        assert_eq!(Scene::new(20.0).at(5.0), 5.0);
        assert_eq!(Scene::new(20.0).at(31.0), 31.0);
    }

    #[test]
    fn p9_starting_again_forgets_the_rest_of_the_previous_playback() {
        let mut scene = Scene::resting_right_of_view();
        scene.playing = false;
        assert_eq!(scene.at(12.0), 0.0);
        scene.playing = true;
        assert_eq!(scene.at(12.0), 12.0);
    }

    #[test]
    fn p9_a_hand_move_on_the_first_draw_does_not_stop_the_start() {
        let mut scene = Scene::new(0.0);
        scene.paging.note_moved_by_hand();
        assert_eq!(scene.at(31.0), 31.0);
        assert_eq!(scene.at(41.001), 41.0, "休んでいない");
    }

    #[test]
    fn p9_the_play_mark_alone_counts_as_a_start() {
        // 描画と描画の間に止まって、すぐ始めた。 前の判定も再生中
        let mut scene = Scene::resting_right_of_view();
        scene.paging.note_play_started();
        assert_eq!(scene.at(12.0), 12.0);
        assert_eq!(scene.at(22.001), 22.0, "印は残らない");
    }

    #[test]
    fn p9_reopening_the_output_keeps_the_rest() {
        let mut scene = Scene::resting_right_of_view();
        scene.reopening = true;
        assert_eq!(scene.at(12.0), 0.0);
        assert_eq!(scene.at(12.0), 0.0);
        scene.reopening = false;
        assert_eq!(scene.at(12.0), 0.0);
        assert_eq!(scene.at(13.0), 0.0);
    }

    // ---- P10: 停止中と一時停止中 ----

    #[test]
    fn p10_nothing_moves_while_not_playing() {
        let mut scene = Scene::new(0.0);
        scene.playing = false;
        assert_eq!(scene.at(50.0), 0.0);
        scene.paging.note_seek();
        assert_eq!(scene.at(40.0), 0.0);
        // 再生していた後に止まり、戻った位置が外でも動かない
        let mut scene = Scene::playing_at(20.0, 25.0);
        scene.playing = false;
        assert_eq!(scene.at(0.0), 20.0);
        assert_eq!(scene.at(0.0), 20.0);
    }

    // ---- P11・P12: ボタンを押している間 ----

    #[test]
    fn p12_a_start_while_the_button_is_held_goes_to_the_left_edge_on_release() {
        let mut scene = Scene::new(0.0);
        scene.button_down = true;
        assert_eq!(scene.at(15.0), 0.0);
        assert_eq!(scene.at(15.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(15.0), 15.0);
    }

    #[test]
    fn p12_a_jump_while_the_button_is_held_goes_to_the_left_edge_on_release() {
        // 移動
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.button_down = true;
        scene.paging.note_seek();
        assert_eq!(scene.at(15.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(15.0), 15.0);
        // 折り返し
        let mut scene = Scene::playing_at(20.0, 25.0);
        scene.looping = true;
        scene.button_down = true;
        assert_eq!(scene.at(15.0), 20.0);
        scene.button_down = false;
        assert_eq!(scene.at(15.0), 15.0);
    }

    #[test]
    fn p12_passing_the_right_edge_while_the_button_is_held_pages_on_release() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.button_down = true;
        assert_eq!(scene.at(12.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(12.0), 10.0);
    }

    #[test]
    fn p12_a_hand_move_while_the_button_is_held_rests_after_release() {
        // 右の外になる向きに手で動かす (休まなければ、離したときに動く)
        let mut scene = Scene::playing_at(20.0, 25.0);
        scene.button_down = true;
        scene.move_by_hand(0.0);
        assert_eq!(scene.at(26.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(26.0), 0.0);
    }

    #[test]
    fn p12_stopping_while_the_button_is_held_does_not_move_on_release() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.button_down = true;
        assert_eq!(scene.at(12.0), 0.0);
        scene.playing = false;
        assert_eq!(scene.at(12.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(12.0), 0.0);
    }

    #[test]
    fn p12_a_jump_is_forgotten_once_the_playhead_is_visible_again() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.button_down = true;
        scene.paging.note_seek();
        assert_eq!(scene.at(30.0), 0.0);
        scene.paging.note_seek();
        assert_eq!(scene.at(5.0), 0.0);
        assert_eq!(scene.at(12.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(12.0), 10.0);
    }

    #[test]
    fn p12_a_jump_hidden_by_a_hand_move_does_not_move_on_release() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.button_down = true;
        scene.paging.note_seek();
        assert_eq!(scene.at(15.0), 0.0);
        scene.paging.note_moved_by_hand();
        assert_eq!(scene.at(15.0), 0.0);
        scene.button_down = false;
        assert_eq!(scene.at(15.0), 0.0);
    }

    // ---- 移動の印と出力の開き直し ----

    #[test]
    fn a_seek_during_a_reopen_is_used_when_the_reopen_ends() {
        let mut scene = Scene::playing_at(0.0, 5.0);
        scene.reopening = true;
        scene.paging.note_seek();
        assert_eq!(scene.at(5.0), 0.0);
        assert_eq!(scene.at(5.0), 0.0);
        scene.reopening = false;
        // 前より後ろの時刻でも、右端から出たのではなく飛びとして扱う
        assert_eq!(scene.at(12.0), 12.0);
        assert_eq!(scene.at(22.001), 22.0, "印は残らない");
    }

    // ---- 自動で止まる瞬間 ----

    #[test]
    fn going_back_without_a_loop_waits_for_the_next_draw() {
        // 次の描画で止まっていれば、動かない
        let mut scene = Scene::playing_at(10.0, 14.0);
        assert_eq!(scene.at(2.0), 10.0);
        scene.playing = false;
        assert_eq!(scene.at(2.0), 10.0);
        // 次の描画でも再生中なら、動く
        let mut scene = Scene::playing_at(10.0, 14.0);
        assert_eq!(scene.at(2.0), 10.0);
        assert_eq!(scene.at(2.0), 2.0);
    }

    #[test]
    fn going_back_moves_at_once_when_the_loop_is_or_was_on() {
        for (before, now) in [(true, false), (false, true)] {
            let mut scene = Scene::new(10.0);
            scene.looping = before;
            assert_eq!(scene.at(14.0), 10.0);
            scene.looping = now;
            assert_eq!(scene.at(2.0), 2.0, "前 {before}、今 {now}");
        }
    }

    // ---- 戻りの 1 ms ----

    #[test]
    fn a_step_back_of_up_to_a_millisecond_is_not_a_jump() {
        // 0.5 ms の戻りは飛びでないので、右端から出たときの 1 画面分
        for (back_to, expected) in [(11.9995, 10.0), (11.998, 11.998)] {
            let mut scene = Scene::playing_at(0.0, 5.0);
            scene.button_down = true;
            assert_eq!(scene.at(12.0), 0.0);
            assert_eq!(scene.at(back_to), 0.0);
            scene.button_down = false;
            assert_eq!(scene.at(back_to), expected, "{back_to}");
        }
    }

    // ---- 表示幅 0 ----

    #[test]
    fn nothing_is_judged_while_the_view_has_no_width() {
        // その間に始まった再生は、幅が戻った描画で左端になる
        let mut scene = Scene::new(3.0);
        scene.axis.width_px = 0.0;
        assert_eq!(scene.at(15.0), 3.0);
        scene.axis.width_px = 1000.0;
        assert_eq!(scene.at(15.0), 15.0);
        // 休みも、その間は変わらない
        let mut scene = Scene::resting_right_of_view();
        scene.axis.width_px = 0.0;
        scene.playing = false;
        assert_eq!(scene.at(12.0), 0.0);
        scene.axis.width_px = 1000.0;
        scene.playing = true;
        assert_eq!(scene.at(13.0), 0.0);
    }
}
