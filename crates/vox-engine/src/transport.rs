//! トランスポートの状態機械。再生・一時停止・停止・シーク・ループ・ループ範囲と、再生位置を扱う。

/// UI からエンジンへ送るトランスポートの操作。フレーム番号はすべて出力のサンプルレートでの値。
///
/// 再生しない場合 (トラックがない、始点が終端以降、a ≥ b) の判定は vox-core が行い、エンジンには送らない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportCommand {
    /// 再生を始める。`range` は「再生」を押した時点で決めた範囲 [a, b)、`start` は再生を始める位置。
    Play {
        range: Option<(u64, u64)>,
        start: u64,
    },
    Pause,
    Stop,
    Seek(u64),
    SetLoop(bool),
    /// ループ範囲 [a, b) を決める (フレーム番号は出力のサンプルレートでの値)。 `None` で消す。 再生中でも受け付け、
    /// 再生は止めない。 範囲選択の再生・再生位置・ループのオン・オフは変えない。
    SetLoopRange(Option<(u64, u64)>),
    /// 範囲選択の再生をやめて、今の位置から続ける。 再生中でも受け付け、再生は止めない。 再生位置・再生の開始位置
    /// (停止で戻る位置)・ループとループ範囲は変えない (`Seek` は再生中だと再生の開始位置を変えるので使えない)。
    ClearPlayRange,
    /// 1 件で、停止・再生位置 0・再生の開始位置 0・範囲選択なしにする (ループとループ範囲は変えない)。
    /// ドキュメントの差し替えで使う。
    Reset,
}

/// トランスポートの状態の全体。 出力のサンプルレートが変わるとき (ストリームの開き直し) に、フレーム番号の値を
/// 変換して戻すために、取り出して `Engine::restore_transport` で戻す。 フレーム番号はすべて出力のサンプルレートでの値。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TransportState {
    pub playing: bool,
    pub position: u64,
    pub play_start: u64,
    /// 再生中の再生の範囲 [a, b)。 範囲なしは `None`。
    pub range: Option<(u64, u64)>,
    pub looping: bool,
    /// ループ範囲 [a, b)。 範囲なしは `None`。
    pub loop_range: Option<(u64, u64)>,
}

/// 再生中かどうか、再生位置、再生の開始位置、範囲選択、ループ、ループ範囲を持つ状態機械。
#[derive(Debug, Clone, Default)]
pub struct Transport {
    playing: bool,
    position: u64,
    play_start: u64,
    range: Option<(u64, u64)>,
    looping: bool,
    loop_range: Option<(u64, u64)>,
    /// ループの折り返しが起きたときの折り返し先 (`take_wrap` で取り出すまで残る)。
    wrapped_to: Option<u64>,
}

impl Transport {
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn play_start(&self) -> u64 {
        self.play_start
    }

    /// 状態の全体を取り出す。
    pub fn state(&self) -> TransportState {
        TransportState {
            playing: self.playing,
            position: self.position,
            play_start: self.play_start,
            range: self.range,
            looping: self.looping,
            loop_range: self.loop_range,
        }
    }

    /// 状態の全体を `state` にする。
    pub fn restore(&mut self, state: TransportState) {
        *self = Transport {
            playing: state.playing,
            position: state.position,
            play_start: state.play_start,
            range: state.range,
            looping: state.looping,
            loop_range: state.loop_range,
            wrapped_to: None,
        };
    }

    /// 操作を適用する。
    pub fn apply(&mut self, command: TransportCommand) {
        match command {
            TransportCommand::Play { range, start } => {
                // 再生中の「再生」は何もしない。空の範囲 (a ≥ b) は vox-core が送らないが、念のため無視する。
                if self.playing || range.is_some_and(|(a, b)| a >= b) {
                    return;
                }
                self.playing = true;
                self.position = start;
                self.play_start = start;
                self.range = range;
            }
            TransportCommand::Pause => self.playing = false,
            TransportCommand::Stop => {
                self.playing = false;
                self.position = self.play_start;
            }
            TransportCommand::Seek(target) => {
                self.position = target;
                if self.playing {
                    // 再生中のシークは範囲選択を消し、再生の開始位置もシーク先にする。
                    self.range = None;
                    self.play_start = target;
                }
            }
            TransportCommand::SetLoop(enabled) => self.looping = enabled,
            TransportCommand::SetLoopRange(range) => self.loop_range = range,
            TransportCommand::ClearPlayRange => self.range = None,
            TransportCommand::Reset => {
                self.playing = false;
                self.position = 0;
                self.play_start = 0;
                self.range = None;
                self.wrapped_to = None;
            }
        }
    }

    /// 次に再生する連続した区間 (出力のフレーム番号の始点とフレーム数) を返し、再生位置を進める。
    ///
    /// 最大 `want` フレーム。終端・範囲の終点に達していれば、ループなら折り返し、なければ止めて `None`。
    /// ループ範囲があるときの終点と折り返し先は、再生位置を見て `limits` の表に従う。
    /// 終端・終点の判定はフレーム単位で、区間の最後のフレームで達した場合も、その呼び出しの中で
    /// (次の呼び出しを待たずに) 折り返すか止める。 範囲なしの終端は呼び出しごとに渡される最新の
    /// `project_end` を使い、範囲ありの終点 b は押した時点の値を使い続ける。 範囲 [a, b) の b のフレームは
    /// 再生しない。
    pub fn next_chunk(&mut self, want: usize, project_end: u64) -> Option<(u64, usize)> {
        if !self.playing || want == 0 {
            return None;
        }
        let (limit, wrap_to) = self.limits(project_end);
        // シークや終端の短縮で、すでに終点以降にいる場合。
        if self.position >= limit && !self.resolve_end(limit, wrap_to) {
            return None;
        }
        let from = self.position;
        let frames = (want as u64).min(limit - from) as usize;
        self.position += frames as u64;
        // 最後のフレームで終点に達した場合も、ここで折り返すか止める。
        if self.position >= limit {
            self.resolve_end(limit, wrap_to);
        }
        Some((from, frames))
    }

    /// 再生位置が終点 `limit` 以降にあるときの扱い。 ループなら `wrap_to` に折り返す (折り返しを記録する)。
    /// 再生を続けるなら `true`、止めた (再生位置を止めた後の位置にした) なら `false`。
    fn resolve_end(&mut self, limit: u64, wrap_to: u64) -> bool {
        if self.looping {
            self.position = wrap_to;
            self.wrapped_to = Some(wrap_to);
        }
        if self.position >= limit {
            self.playing = false;
            self.position = position_after_stop(self.range, limit);
            return false;
        }
        true
    }

    /// 再生の終点と、ループの折り返し先。 再生位置を見て、上から最初に当てはまるもので決める。
    ///
    /// | 状態 | 終点 | 折り返し先 |
    /// | --- | --- | --- |
    /// | 範囲選択の再生中 | 選択範囲の終わり b | 範囲の始め a |
    /// | ループ再生がオフ | `project_end` | 0 (折り返さず止まる) |
    /// | 有効なループ範囲がない | `project_end` | 0 |
    /// | 再生位置が範囲の終わりより前 | min(範囲の終わり, `project_end`) | 範囲の始め |
    /// | 再生位置が範囲の終わり以降 | `project_end` | 範囲の始め |
    ///
    /// 範囲の終わりは `project_end` で切って比べる。 有効なループ範囲は、ループ再生がオンで、
    /// 始めが終わりより前で、始めが `project_end` より前のもの。
    pub fn limits(&self, project_end: u64) -> (u64, u64) {
        if let Some((a, b)) = self.range {
            return (b, a);
        }
        match self.effective_loop_range(project_end) {
            Some((a, end)) if self.position < end => (end, a),
            Some((a, _)) => (project_end, a),
            None => (project_end, 0),
        }
    }

    /// 折り返した後の終点。 折り返し先から再生を続けたときの終点で、先読みが 2 つ目の範囲を切るのに使う。
    pub fn wrap_limit(&self, project_end: u64) -> u64 {
        match (self.range, self.effective_loop_range(project_end)) {
            (Some((_, b)), _) => b,
            (None, Some((_, end))) => end,
            (None, None) => project_end,
        }
    }

    /// 今効くループ範囲 (始め, 曲の終わりで切った終わり)。 範囲選択の再生中、ループ再生がオフ、範囲がない、
    /// 範囲が有効でない (始め ≥ 終わり、または始め ≥ `project_end`) ときは `None`。
    fn effective_loop_range(&self, project_end: u64) -> Option<(u64, u64)> {
        if self.range.is_some() || !self.looping {
            return None;
        }
        self.loop_range
            .filter(|&(a, b)| a < b && a < project_end)
            .map(|(a, b)| (a, b.min(project_end)))
    }

    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// 前回呼んだ後にループの折り返しが起きていれば、その折り返し先を返して記録を消す。
    pub fn take_wrap(&mut self) -> Option<u64> {
        self.wrapped_to.take()
    }
}

/// 終点に達して止めたときの再生位置。範囲ありなら範囲の始点、範囲なしなら終端。
fn position_after_stop(range: Option<(u64, u64)>, limit: u64) -> u64 {
    match range {
        Some((a, _)) => a,
        None => limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT_END: u64 = 1000;
    const WANT: usize = 64;

    type Chunk = Option<(u64, usize)>;

    /// `next_chunk` を `calls` 回呼んだ結果を並べる。
    fn run_with_end(transport: &mut Transport, calls: usize, project_end: u64) -> Vec<Chunk> {
        (0..calls)
            .map(|_| transport.next_chunk(WANT, project_end))
            .collect()
    }

    fn run(transport: &mut Transport, calls: usize) -> Vec<Chunk> {
        run_with_end(transport, calls, PROJECT_END)
    }

    /// ループ範囲とループのオン・オフを決めて、範囲選択なしで `start` から再生を始めた状態。
    fn playing_loop(loop_range: Option<(u64, u64)>, looping: bool, start: u64) -> Transport {
        let mut transport = Transport::default();
        transport.apply(TransportCommand::SetLoop(looping));
        transport.apply(TransportCommand::SetLoopRange(loop_range));
        transport.apply(TransportCommand::Play { range: None, start });
        transport
    }

    /// 返った区間 (None を除く) の終わりの位置。
    fn end_of(chunk: Chunk) -> u64 {
        let (from, frames) = chunk.expect("a chunk");
        from + frames as u64
    }

    /// 区間を並べたとき、抜けも重なりもない (始めが、前の区間の終わりか戻り先である) ことを確かめ、
    /// 戻り先に戻った回数を返す。
    fn count_wraps(chunks: &[Chunk], limit: u64, wrap_to: u64) -> usize {
        let mut wraps = 0;
        for pair in chunks.windows(2) {
            let (from, _) = pair[1].expect("a chunk");
            let previous_end = end_of(pair[0]);
            if previous_end == limit {
                assert_eq!(
                    from, wrap_to,
                    "after {previous_end} the chunk must start at {wrap_to}"
                );
                wraps += 1;
            } else {
                assert_eq!(from, previous_end, "the chunks must be contiguous");
            }
            assert!(end_of(pair[1]) <= limit, "a chunk must not pass {limit}");
        }
        wraps
    }

    /// 範囲選択 [100, 150) の再生を、ループのオン・オフと開始位置を変えて行う。
    fn selection_play(
        looping: bool,
        start: u64,
        loop_range: Option<(u64, u64)>,
    ) -> (Vec<Chunk>, bool, u64) {
        let mut transport = Transport::default();
        transport.apply(TransportCommand::SetLoop(looping));
        transport.apply(TransportCommand::SetLoopRange(loop_range));
        transport.apply(TransportCommand::Play {
            range: Some((100, 150)),
            start,
        });
        let chunks = run(&mut transport, 4);
        (chunks, transport.is_playing(), transport.position())
    }

    /// L5: ループ範囲を足す前の、範囲選択の再生の挙動。 表にして固定した (ループ範囲を足す前の実装で確かめた値)。
    #[allow(clippy::type_complexity)]
    fn selection_table() -> Vec<(bool, u64, Vec<Chunk>, bool, u64)> {
        vec![
            // ループなし: 範囲の終わりで止まり、位置は範囲の始めに戻る。
            (
                false,
                100,
                vec![Some((100, 50)), None, None, None],
                false,
                100,
            ),
            (
                false,
                120,
                vec![Some((120, 30)), None, None, None],
                false,
                100,
            ),
            // ループあり: 範囲の始めに折り返し続ける。
            (
                true,
                100,
                vec![
                    Some((100, 50)),
                    Some((100, 50)),
                    Some((100, 50)),
                    Some((100, 50)),
                ],
                true,
                100,
            ),
            (
                true,
                120,
                vec![
                    Some((120, 30)),
                    Some((100, 50)),
                    Some((100, 50)),
                    Some((100, 50)),
                ],
                true,
                100,
            ),
        ]
    }

    #[test]
    fn l5_selection_playback_matches_the_pinned_table() {
        for (looping, start, chunks, playing, position) in selection_table() {
            assert_eq!(
                selection_play(looping, start, None),
                (chunks, playing, position),
                "looping {looping} start {start}"
            );
        }
    }

    #[test]
    fn l5_selection_playback_ignores_the_loop_range() {
        for loop_range in [
            Some((200, 400)),
            Some((0, 1000)),
            Some((120, 130)),
            Some((100, 150)),
            Some((1000, 1100)),
        ] {
            for (looping, start, chunks, playing, position) in selection_table() {
                assert_eq!(
                    selection_play(looping, start, loop_range),
                    (chunks, playing, position),
                    "looping {looping} start {start} loop range {loop_range:?}"
                );
            }
        }
    }

    #[test]
    fn l1_a_loop_range_wraps_at_its_end_without_gaps() {
        // 範囲の始めちょうどから始める。 最初の 1 周を具体値で確かめる。
        let mut transport = playing_loop(Some((200, 400)), true, 200);
        let first = run(&mut transport, 5);
        assert_eq!(
            first,
            vec![
                Some((200, 64)),
                Some((264, 64)),
                Some((328, 64)),
                Some((392, 8)),
                Some((200, 64)),
            ]
        );
        // 3 回戻っても、区間は抜けも重なりもない。
        let mut transport = playing_loop(Some((200, 400)), true, 200);
        let chunks = run(&mut transport, 14);
        assert_eq!(count_wraps(&chunks, 400, 200), 3);
        assert!(transport.is_playing());
    }

    #[test]
    fn l1_the_last_frame_before_the_end_is_played_and_the_end_frame_is_not() {
        let mut transport = playing_loop(Some((200, 400)), true, 200);
        let chunks = run(&mut transport, 4);
        assert_eq!(end_of(chunks[3]), 400, "399 is the last frame played");
        assert_eq!(
            transport.position(),
            200,
            "400 wraps to 200 in the same call"
        );
    }

    #[test]
    fn l1_starting_before_the_range_wraps_at_its_end() {
        let mut transport = playing_loop(Some((200, 400)), true, 50);
        let chunks = run(&mut transport, 10);
        assert_eq!(
            &chunks[..8],
            &[
                Some((50, 64)),
                Some((114, 64)),
                Some((178, 64)),
                Some((242, 64)),
                Some((306, 64)),
                Some((370, 30)),
                Some((200, 64)),
                Some((264, 64)),
            ]
        );
        assert_eq!(count_wraps(&chunks[5..], 400, 200), 1);
    }

    #[test]
    fn l2_starting_at_the_range_end_plays_to_the_song_end_then_loops_the_range() {
        let mut transport = playing_loop(Some((200, 400)), true, 400);
        let chunks = run(&mut transport, 15);
        assert_eq!(chunks[0], Some((400, 64)));
        // 曲の終わり 1000 まで行く。
        let to_end = 1 + (1000 - 400 - 1) / 64;
        assert_eq!(end_of(chunks[to_end - 1]), 1000);
        assert_eq!(chunks[to_end - 1], Some((976, 24)));
        // 1000 で 200 に戻り、その後は範囲を繰り返す。
        assert_eq!(chunks[to_end], Some((200, 64)));
        assert_eq!(&chunks[to_end..to_end + 4], &run_range_lap());
        assert_eq!(chunks[to_end + 4], Some((200, 64)));
    }

    fn run_range_lap() -> [Chunk; 4] {
        [
            Some((200, 64)),
            Some((264, 64)),
            Some((328, 64)),
            Some((392, 8)),
        ]
    }

    #[test]
    fn l2_starting_one_frame_before_the_end_wraps_at_the_end() {
        let mut transport = playing_loop(Some((200, 400)), true, 399);
        let chunks = run(&mut transport, 3);
        assert_eq!(
            chunks,
            vec![Some((399, 1)), Some((200, 64)), Some((264, 64))]
        );
    }

    #[test]
    fn l3_with_the_loop_off_a_range_does_not_apply() {
        let mut transport = playing_loop(Some((200, 400)), false, 200);
        let chunks = run(&mut transport, 14);
        let played: Vec<Chunk> = chunks.iter().copied().take_while(Option::is_some).collect();
        assert_eq!(played[0], Some((200, 64)));
        assert_eq!(end_of(*played.last().unwrap()), 1000);
        assert_eq!(played.len(), 13, "200..1000 in 64-frame chunks");
        for pair in played.windows(2) {
            assert_eq!(pair[1].unwrap().0, end_of(pair[0]), "contiguous");
        }
        assert!(!transport.is_playing());
        assert_eq!(transport.position(), 1000);
    }

    #[test]
    fn l3_turning_the_loop_off_while_playing_stops_at_the_song_end() {
        let mut transport = playing_loop(Some((200, 400)), true, 200);
        assert_eq!(run(&mut transport, 3).len(), 3);
        assert_eq!(transport.position(), 392);
        transport.apply(TransportCommand::SetLoop(false));
        let chunks = run(&mut transport, 12);
        assert_eq!(chunks[0], Some((392, 64)), "it does not wrap at 400");
        let played: Vec<Chunk> = chunks.iter().copied().take_while(Option::is_some).collect();
        assert_eq!(end_of(*played.last().unwrap()), 1000);
        assert!(!transport.is_playing());
    }

    #[test]
    fn l3_turning_the_loop_on_while_playing_follows_the_range() {
        let mut transport = playing_loop(Some((200, 400)), false, 200);
        assert_eq!(run(&mut transport, 2).len(), 2);
        assert_eq!(transport.position(), 328);
        transport.apply(TransportCommand::SetLoop(true));
        let chunks = run(&mut transport, 3);
        assert_eq!(
            chunks,
            vec![Some((328, 64)), Some((392, 8)), Some((200, 64))]
        );
    }

    #[test]
    fn l4_a_range_that_passes_the_song_end_wraps_at_the_song_end() {
        let mut transport = playing_loop(Some((800, 1200)), true, 800);
        let chunks = run(&mut transport, 8);
        assert_eq!(chunks[2], Some((928, 64)));
        assert_eq!(chunks[3], Some((992, 8)));
        assert_eq!(chunks[4], Some((800, 64)));
        assert_eq!(count_wraps(&chunks, 1000, 800), 1);
    }

    #[test]
    fn l4_a_range_that_ends_exactly_at_the_song_end_wraps_at_the_song_end() {
        let mut transport = playing_loop(Some((800, 1000)), true, 936);
        let chunks = run(&mut transport, 4);
        assert_eq!(
            chunks,
            vec![
                Some((936, 64)),
                Some((800, 64)),
                Some((864, 64)),
                Some((928, 64))
            ]
        );
        assert_eq!(count_wraps(&chunks, 1000, 800), 1);
    }

    #[test]
    fn l4_a_range_that_starts_at_or_after_the_song_end_is_not_valid() {
        for range in [(1000, 1100), (1200, 1300)] {
            let mut transport = playing_loop(Some(range), true, 936);
            let chunks = run(&mut transport, 3);
            assert_eq!(
                chunks,
                vec![Some((936, 64)), Some((0, 64)), Some((64, 64))],
                "range {range:?}"
            );
        }
    }

    #[test]
    fn l4_shrinking_the_song_invalidates_the_range_and_growing_it_back_restores_it() {
        let mut transport = playing_loop(Some((400, 600)), true, 0);
        let loop_range = transport.state().loop_range;
        // 曲の終わりを 300 に縮める (範囲の始めより短い): 範囲は効かず、曲の頭に戻る。
        let shrunk = run_with_end(&mut transport, 6, 300);
        assert_eq!(
            shrunk,
            vec![
                Some((0, 64)),
                Some((64, 64)),
                Some((128, 64)),
                Some((192, 64)),
                Some((256, 44)),
                Some((0, 64)),
            ]
        );
        assert_eq!(
            transport.state().loop_range,
            loop_range,
            "the value is kept"
        );
        // 1000 に戻すと、また効く。
        let mut transport = playing_loop(Some((400, 600)), true, 0);
        run_with_end(&mut transport, 2, 300);
        transport.apply(TransportCommand::Seek(536));
        let grown = run(&mut transport, 3);
        assert_eq!(
            grown,
            vec![Some((536, 64)), Some((400, 64)), Some((464, 64))]
        );
        assert_eq!(transport.state().loop_range, loop_range);
    }

    #[test]
    fn l4_a_range_that_starts_before_the_shortened_song_end_wraps_there() {
        let mut transport = playing_loop(Some((200, 400)), true, 200);
        let chunks = run_with_end(&mut transport, 3, 300);
        assert_eq!(
            chunks,
            vec![Some((200, 64)), Some((264, 36)), Some((200, 64))]
        );
    }

    #[test]
    fn l8_changing_the_range_while_playing_follows_the_table_from_the_position() {
        // 位置 300 で再生中に範囲を変える。 終わり以降 (300, 299) は曲の終わりまで行く。
        for range in [(200, 300), (200, 299)] {
            let mut transport = playing_loop(None, true, 300);
            transport.apply(TransportCommand::SetLoopRange(Some(range)));
            let chunks = run(&mut transport, 13);
            assert_eq!(chunks[0], Some((300, 64)), "range {range:?}");
            assert_eq!(chunks[10], Some((940, 60)), "range {range:?}");
            assert_eq!(chunks[11], Some((200, 64)), "range {range:?}");
            assert!(transport.is_playing());
        }
        // 301 は、301 で 200 に戻る。
        let mut transport = playing_loop(None, true, 300);
        transport.apply(TransportCommand::SetLoopRange(Some((200, 301))));
        let chunks = run(&mut transport, 3);
        assert_eq!(
            chunks,
            vec![Some((300, 1)), Some((200, 64)), Some((264, 37))]
        );
        assert!(transport.is_playing());
    }

    #[test]
    fn l8_clearing_the_range_makes_a_plain_loop() {
        let mut transport = playing_loop(Some((200, 400)), true, 300);
        transport.apply(TransportCommand::SetLoopRange(None));
        let chunks = run(&mut transport, 13);
        assert_eq!(chunks[0], Some((300, 64)));
        assert_eq!(chunks[10], Some((940, 60)));
        assert_eq!(chunks[11], Some((0, 64)), "it wraps to the song start");
        assert!(transport.is_playing());
    }

    #[test]
    fn l8_a_range_set_before_the_position_waits_until_the_position_enters_it() {
        // 位置 100 で範囲 [200, 400) にする: 範囲の始めまで進んでから範囲に入る。
        let mut transport = playing_loop(None, true, 100);
        transport.apply(TransportCommand::SetLoopRange(Some((200, 400))));
        let chunks = run(&mut transport, 6);
        assert_eq!(
            chunks,
            vec![
                Some((100, 64)),
                Some((164, 64)),
                Some((228, 64)),
                Some((292, 64)),
                Some((356, 44)),
                Some((200, 64)),
            ]
        );
    }

    #[test]
    fn l8_changing_the_range_does_not_touch_the_other_state() {
        let mut transport = Transport::default();
        transport.apply(TransportCommand::SetLoop(true));
        transport.apply(TransportCommand::Play {
            range: Some((100, 150)),
            start: 120,
        });
        run(&mut transport, 1);
        let before = transport.state();
        transport.apply(TransportCommand::SetLoopRange(Some((200, 400))));
        assert_eq!(
            transport.state(),
            TransportState {
                loop_range: Some((200, 400)),
                ..before
            }
        );
        transport.apply(TransportCommand::SetLoopRange(None));
        assert_eq!(transport.state(), before);
    }

    #[test]
    fn focus2_stop_returns_to_the_play_start_and_ignores_the_range() {
        let mut transport = playing_loop(Some((200, 400)), true, 50);
        run(&mut transport, 8);
        transport.apply(TransportCommand::Stop);
        assert!(!transport.is_playing());
        assert_eq!(transport.position(), 50);
    }

    #[test]
    fn focus2_the_loop_on_never_stops_at_the_range_end() {
        let mut transport = playing_loop(Some((200, 400)), true, 200);
        let chunks = run(&mut transport, 200);
        assert!(chunks.iter().all(Option::is_some));
        assert!(transport.is_playing());
    }

    #[test]
    fn focus2_clearing_the_range_with_the_loop_on_loops_the_whole_song() {
        let mut transport = playing_loop(Some((200, 400)), true, 960);
        transport.apply(TransportCommand::SetLoopRange(None));
        let chunks = run(&mut transport, 3);
        assert_eq!(chunks, vec![Some((960, 40)), Some((0, 64)), Some((64, 64))]);
        assert!(transport.is_playing());
    }

    #[test]
    fn focus2_the_loop_off_with_a_range_stops_at_the_song_end_with_the_position_there() {
        let mut transport = playing_loop(Some((200, 400)), false, 960);
        let chunks = run(&mut transport, 3);
        assert_eq!(chunks, vec![Some((960, 40)), None, None]);
        assert!(!transport.is_playing());
        assert_eq!(transport.position(), 1000);
    }

    /// 終わりの位置と戻り先の表 (design doc の表) を、状態ごとに確かめる。
    #[test]
    fn the_limits_follow_the_table() {
        struct Row {
            range: Option<(u64, u64)>,
            looping: bool,
            loop_range: Option<(u64, u64)>,
            position: u64,
            expected: (u64, u64),
            wrap_limit: u64,
        }
        let rows = [
            // 範囲選択の再生中は、選択範囲が優先される。
            Row {
                range: Some((100, 150)),
                looping: true,
                loop_range: Some((200, 400)),
                position: 120,
                expected: (150, 100),
                wrap_limit: 150,
            },
            Row {
                range: Some((100, 150)),
                looping: false,
                loop_range: Some((200, 400)),
                position: 120,
                expected: (150, 100),
                wrap_limit: 150,
            },
            // ループ再生がオフ: 曲の終わりで止まる。
            Row {
                range: None,
                looping: false,
                loop_range: Some((200, 400)),
                position: 50,
                expected: (1000, 0),
                wrap_limit: 1000,
            },
            // 有効なループ範囲がない。
            Row {
                range: None,
                looping: true,
                loop_range: None,
                position: 50,
                expected: (1000, 0),
                wrap_limit: 1000,
            },
            Row {
                range: None,
                looping: true,
                loop_range: Some((1000, 1100)),
                position: 50,
                expected: (1000, 0),
                wrap_limit: 1000,
            },
            Row {
                range: None,
                looping: true,
                loop_range: Some((300, 300)),
                position: 50,
                expected: (1000, 0),
                wrap_limit: 1000,
            },
            // 再生位置が範囲の終わりより前。
            Row {
                range: None,
                looping: true,
                loop_range: Some((200, 400)),
                position: 50,
                expected: (400, 200),
                wrap_limit: 400,
            },
            Row {
                range: None,
                looping: true,
                loop_range: Some((200, 400)),
                position: 399,
                expected: (400, 200),
                wrap_limit: 400,
            },
            Row {
                range: None,
                looping: true,
                loop_range: Some((800, 1200)),
                position: 900,
                expected: (1000, 800),
                wrap_limit: 1000,
            },
            // 範囲の終わりが曲の終わりちょうど。
            Row {
                range: None,
                looping: true,
                loop_range: Some((800, 1000)),
                position: 900,
                expected: (1000, 800),
                wrap_limit: 1000,
            },
            // 再生位置が範囲の終わり以降。
            Row {
                range: None,
                looping: true,
                loop_range: Some((200, 400)),
                position: 400,
                expected: (1000, 200),
                wrap_limit: 400,
            },
            Row {
                range: None,
                looping: true,
                loop_range: Some((200, 400)),
                position: 700,
                expected: (1000, 200),
                wrap_limit: 400,
            },
            // 範囲の終わりが曲の終わり以降: 曲の終わりで切って比べる。
            Row {
                range: None,
                looping: true,
                loop_range: Some((800, 1200)),
                position: 1000,
                expected: (1000, 800),
                wrap_limit: 1000,
            },
        ];
        for row in rows {
            let mut transport = Transport::default();
            transport.restore(TransportState {
                playing: true,
                position: row.position,
                play_start: 0,
                range: row.range,
                looping: row.looping,
                loop_range: row.loop_range,
            });
            let context = format!(
                "range {:?} looping {} loop range {:?} position {}",
                row.range, row.looping, row.loop_range, row.position
            );
            assert_eq!(transport.limits(PROJECT_END), row.expected, "{context}");
            assert_eq!(
                transport.wrap_limit(PROJECT_END),
                row.wrap_limit,
                "{context}"
            );
        }
    }

    #[test]
    fn restoring_the_state_brings_back_the_loop_range() {
        let mut transport = Transport::default();
        transport.apply(TransportCommand::SetLoopRange(Some((200, 400))));
        let state = transport.state();
        assert_eq!(state.loop_range, Some((200, 400)));
        let mut other = Transport::default();
        other.restore(state);
        assert_eq!(other.state(), state);
    }

    #[test]
    fn reset_keeps_the_loop_range() {
        let mut transport = playing_loop(Some((200, 400)), true, 250);
        transport.apply(TransportCommand::Reset);
        assert_eq!(transport.state().loop_range, Some((200, 400)));
    }

    #[test]
    fn clearing_the_play_range_while_playing_keeps_the_position_and_the_play_start() {
        let mut transport = Transport::default();
        transport.apply(TransportCommand::SetLoop(true));
        transport.apply(TransportCommand::SetLoopRange(Some((200, 400))));
        transport.apply(TransportCommand::Play {
            range: Some((100, 5000)),
            start: 100,
        });
        run(&mut transport, 1);
        let before = transport.state();
        assert_eq!(before.position, 164);
        assert_eq!(before.play_start, 100);
        transport.apply(TransportCommand::ClearPlayRange);
        assert_eq!(
            transport.state(),
            TransportState {
                range: None,
                ..before
            }
        );
        assert!(transport.is_playing());
    }

    #[test]
    fn after_clearing_the_play_range_the_loop_range_decides_the_end() {
        let mut transport = Transport::default();
        transport.apply(TransportCommand::SetLoop(true));
        transport.apply(TransportCommand::SetLoopRange(Some((200, 400))));
        transport.apply(TransportCommand::Play {
            range: Some((100, 5000)),
            start: 100,
        });
        transport.apply(TransportCommand::ClearPlayRange);
        // 位置 100 は範囲の終わり (400) より前: 400 で 200 に戻る。
        let chunks = run(&mut transport, 6);
        assert_eq!(chunks[0], Some((100, 64)));
        assert_eq!(count_wraps(&chunks, 400, 200), 1);
        assert!(transport.is_playing());
    }

    #[test]
    fn stopping_after_clearing_the_play_range_returns_to_the_original_play_start() {
        let mut transport = Transport::default();
        transport.apply(TransportCommand::Play {
            range: Some((100, 5000)),
            start: 100,
        });
        run(&mut transport, 1);
        transport.apply(TransportCommand::ClearPlayRange);
        transport.apply(TransportCommand::Stop);
        assert_eq!(transport.position(), 100);
    }
}
