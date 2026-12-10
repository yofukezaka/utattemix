//! トランスポートの状態機械。再生・一時停止・停止・シーク・ループと、再生位置を扱う。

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
    /// 1 件で、停止・再生位置 0・再生の開始位置 0・範囲なしにする (ループは変えない)。 ドキュメントの差し替えで使う。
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
}

/// 再生中かどうか、再生位置、再生の開始位置、範囲、ループを持つ状態機械。
#[derive(Debug, Clone, Default)]
pub struct Transport {
    playing: bool,
    position: u64,
    play_start: u64,
    range: Option<(u64, u64)>,
    looping: bool,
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

    /// 再生の終点 (範囲なしは `project_end`、範囲ありは b) と、ループの折り返し先 (範囲の始点 a、範囲なしは 0)。
    pub fn limits(&self, project_end: u64) -> (u64, u64) {
        match self.range {
            Some((a, b)) => (b, a),
            None => (project_end, 0),
        }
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
