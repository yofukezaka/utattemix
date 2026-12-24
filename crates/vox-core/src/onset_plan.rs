//! 発音位置 (音符の始まり) を動かす操作の計画。 design doc (Phase 3 の 2 回目) の `### 操作の共通の決まり: 操作の計画`
//! と `### 理由の文の一覧` の発音位置の表。
//!
//! 基準にするのは、計画を作った時点の版の時間マップ (M0) である。 動かした量から目標の境を決め、限界の内側で、
//! 今の位置から境を 1 つずつ外へ調べて、触る音符の端の聞こえる位置を保てる所まで動かす。 調べるのは要る所までで、
//! 調べた端は向きごとに覚える。 途切れた先でまた保てる所があっても、飛び越えない。

use std::sync::Arc;

use vox_model::{
    AnalysisFrames, FrameCount, NoteId, OutputSpan, PlacementSolver, SourceFrame, TimeMap,
    TimeMapInput, TimeMapParams, TrackFrame, TrackId, VocalAnalysis,
};

use crate::command::Command;
use crate::split_merge_plan::{has_hand_placed, split_span};

/// design doc の発音位置の表の行。 並びは優先の数の順。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnsetStop {
    /// 1: つながった前の音符が、解析の 1 フレームになった。
    PreviousNoteTooShort,
    /// 2: その音符自身が、解析の 1 フレームになった。
    NoteTooShort,
    /// 3: 間のある前の音符の終わりに届いた。
    PreviousNoteEnd,
    /// 4: 曲の頭に届いた。
    SongStart,
    /// 5: 音符の端の聞こえる位置を保てない。
    MovesHeardPosition,
}

/// 動かした量に対して書くもの。
#[derive(Debug, Clone, PartialEq)]
pub struct OnsetStep {
    /// 音符の始まり (元音源時刻)。 限界と、端を保てる範囲に収めた位置。
    pub at: SourceFrame,
    /// `at` が今の始まりと違うときの `Command::MoveNoteOnset`。
    pub command: Option<Command>,
    /// 目標が `at` より先のとき、止まった理由。
    pub stop: Option<OnsetStop>,
}

/// 押した時点の版から 1 回作り、ドラッグが終わるまで使う。
#[derive(Debug, Clone)]
pub struct OnsetPlan {
    track: TrackId,
    note: NoteId,
    /// 今の始まり。
    start: u64,
    /// 解析のフレームの間隔。
    hop: u64,
    m0: TimeMap,
    /// M0 での、音符の始まりの出力時刻。
    output_start: i64,
    /// 前と後ろの向き。
    earlier: Reach,
    later: Reach,
    /// 端を保てるかを調べる材料。 トラックに手で決めた音符がなければ `None` (調べず、値も書かない)。
    check: Option<Check>,
}

/// 1 つの向きの限界と、調べた端。
#[derive(Debug, Clone, Copy)]
struct Reach {
    /// この向きで動かせる限界。 今の位置より内側にはならない。
    limit: u64,
    /// 限界の理由。
    stop: OnsetStop,
    /// 今の位置から順に調べて、端を保てた最後の位置。
    reached: u64,
    /// `reached` の次の境で端を保てなかったか。
    blocked: bool,
}

impl Reach {
    fn new(limit: u64, stop: OnsetStop, start: u64) -> Reach {
        Reach {
            limit,
            stop,
            reached: start,
            blocked: false,
        }
    }
}

/// 端を保てるかを解いて調べる材料。
#[derive(Debug, Clone)]
struct Check {
    solver: PlacementSolver,
    frames: Arc<AnalysisFrames>,
    params: TimeMapParams,
    sample_rate: u32,
    source_len: FrameCount,
    /// 押した時点の版の `timing.manual`。
    manuals: Vec<Option<OutputSpan>>,
    /// M0 の開始位置と長さ。
    spans: Vec<OutputSpan>,
    /// 触る音符 (つながった前の音符と、押した音符) の番号。 後ろが押した音符。
    first: usize,
    index: usize,
    ids: Vec<NoteId>,
}

/// トラック `track` の音符 `note` の始まりを動かす計画を作る。 `analysis` はトラックの解析結果、`input` は
/// その時間マップの材料、`m0` は時間マップ、`frames` は `input.frames` と同じ解析のフレームの値。
///
/// ない音符、解析のフレームの値がないとき、手で決めた音符があるのに音符が元音源時刻の順でないときは `None`。
pub(crate) fn plan_onset(
    track: TrackId,
    analysis: &VocalAnalysis,
    frames: Arc<AnalysisFrames>,
    input: &TimeMapInput,
    m0: &TimeMap,
    note: NoteId,
) -> Option<OnsetPlan> {
    let notes: Vec<_> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .collect();
    let index = notes.iter().position(|candidate| candidate.id == note)?;
    let target = notes[index];
    let (start, end) = (target.src.start.0, target.src.end.0);
    let hop = u64::from(frames.hop());
    let previous = index.checked_sub(1).map(|previous| notes[previous]);
    let joined = previous.filter(|previous| previous.src.end == target.src.start);

    // 前の限界と理由
    let (first_allowed, stop) = match (joined, previous) {
        (Some(previous), _) => (
            previous
                .src
                .start
                .0
                .saturating_add(hop)
                .div_ceil(hop)
                .saturating_mul(hop),
            OnsetStop::PreviousNoteTooShort,
        ),
        (None, Some(previous)) => (previous.src.end.0, OnsetStop::PreviousNoteEnd),
        (None, None) => (0, OnsetStop::SongStart),
    };
    let earlier = Reach::new(first_allowed.min(start), stop, start);
    // 後ろの限界。 音符が 1 フレーム残る、最も後ろの境
    let last_allowed = end.saturating_sub(hop) / hop * hop;
    let later = Reach::new(last_allowed.max(start), OnsetStop::NoteTooShort, start);

    let check = if has_hand_placed(analysis) {
        let first = if joined.is_some() { index - 1 } else { index };
        Some(Check {
            solver: PlacementSolver::new(input)?,
            frames,
            params: *input.params,
            sample_rate: input.sample_rate,
            source_len: input.source_len,
            manuals: notes.iter().map(|note| note.timing.manual).collect(),
            spans: m0.notes().iter().map(|note| note.span).collect(),
            first,
            index,
            ids: notes[first..=index].iter().map(|note| note.id).collect(),
        })
    } else {
        None
    };
    Some(OnsetPlan {
        track,
        note,
        start,
        hop,
        output_start: m0.notes().get(index)?.span.start.0,
        m0: m0.clone(),
        earlier,
        later,
        check,
    })
}

impl OnsetPlan {
    /// 押した時点の版で、音符の始まりの出力時刻を `delta` フレーム動かした結果。
    pub fn step(&mut self, delta: i64) -> OnsetStep {
        let start = self.start;
        let target = self.target(delta);
        let start_position = i64::try_from(start).unwrap_or(i64::MAX);
        if target == start_position {
            return OnsetStep {
                at: SourceFrame(start),
                command: None,
                stop: None,
            };
        }
        let later = target > start_position;
        let reach = if later { self.later } else { self.earlier };
        // 目標を限界に収める
        let limit = i64::try_from(reach.limit).unwrap_or(i64::MAX);
        let goal = if later {
            target.min(limit)
        } else {
            target.max(limit)
        };
        // `goal` は今の位置と限界の間なので、負にならない
        let goal = u64::try_from(goal).unwrap_or(0);
        let at = self.advance(later, goal);
        let stop = (i64::try_from(at).unwrap_or(i64::MAX) != target).then_some(if at == goal {
            reach.stop
        } else {
            OnsetStop::MovesHeardPosition
        });
        let command = (at != start)
            .then(|| self.kept_timings(at))
            .flatten()
            .map(|timings| Command::MoveNoteOnset {
                track: self.track,
                note: self.note,
                at: SourceFrame(at),
                timings,
                quantizes: Vec::new(),
                settled: Vec::new(),
            });
        OnsetStep {
            at: SourceFrame(at),
            command,
            stop,
        }
    }

    /// `delta` の目標の境。 0 は今の始まり。 ほかは、M0 の出力時刻を元音源時刻に写して、最も近い境に丸める
    /// (ちょうど中間は後ろ)。 曲の頭より前は負の倍数。
    fn target(&self, delta: i64) -> i64 {
        if delta == 0 {
            return i64::try_from(self.start).unwrap_or(i64::MAX);
        }
        let output = self.output_start.saturating_add(delta);
        let source = self.m0.source_at(output as f64);
        let hop = self.hop as f64;
        ((source / hop + 0.5).floor() as i64).saturating_mul(i64::try_from(self.hop).unwrap_or(1))
    }

    /// 今の位置から `goal` (限界の内側) へ、端を保てる所まで進んだ位置。
    fn advance(&mut self, later: bool, goal: u64) -> u64 {
        if self.check.is_none() {
            return goal;
        }
        loop {
            let reach = if later { self.later } else { self.earlier };
            let covered = if later {
                goal <= reach.reached
            } else {
                goal >= reach.reached
            };
            if covered {
                return goal;
            }
            if reach.blocked {
                return reach.reached;
            }
            // 次の境。 `goal` (限界) が境でなければ、最後は `goal`
            let next = if later {
                (reach.reached / self.hop + 1)
                    .saturating_mul(self.hop)
                    .min(goal)
            } else {
                (reach.reached.saturating_sub(1) / self.hop * self.hop).max(goal)
            };
            let keeps = self.kept_timings(next).is_some();
            let reach = if later {
                &mut self.later
            } else {
                &mut self.earlier
            };
            if keeps {
                reach.reached = next;
            } else {
                reach.blocked = true;
            }
        }
    }

    /// 始まりを `at` にするときに書く値。 端を保てなければ `None`。
    fn kept_timings(&self, at: u64) -> Option<Vec<(NoteId, OutputSpan)>> {
        match &self.check {
            Some(check) => check.kept_timings(&self.m0, SourceFrame(at)),
            None => Some(Vec::new()),
        }
    }
}

impl Check {
    /// 始まりを `at` にした版を解いて、触る音符の端と、ほかの音符の端が保てるなら、書く値を返す。
    fn kept_timings(&self, m0: &TimeMap, at: SourceFrame) -> Option<Vec<(NoteId, OutputSpan)>> {
        let (first, index) = (self.first, self.index);
        // 触る音符の端は [M0 の始まり, 境] と [境, M0 の終わり] (間のある前の音符は触らない)
        let boundary = TrackFrame(m0.output_at(at.0 as f64).round() as i64);
        let head = self.spans[first].start;
        let tail = self.spans[index];
        let tail_end = tail.start.0.saturating_add_unsigned(tail.len.0);
        let whole = OutputSpan {
            start: head,
            len: FrameCount(u64::try_from(tail_end.saturating_sub(head.0)).unwrap_or(0)),
        };
        let [front, back] = split_span(whole, boundary);
        let ends: &[OutputSpan] = if first == index {
            &[back]
        } else {
            &[front, back]
        };
        if ends.iter().any(|span| span.len.0 == 0) {
            return None;
        }
        let mut expected = self.spans.clone();
        expected.splice(first..=index, ends.iter().copied());

        let input = TimeMapInput {
            phrases: &[],
            frames: Some(&self.frames),
            source_len: self.source_len,
            sample_rate: self.sample_rate,
            params: &self.params,
        };
        let solver = self
            .solver
            .move_note_start(index, at, &input, [None, None])?;
        let mut manuals = self.manuals.clone();
        // 手で決めた音符を触るなら値を書く。 ほかは、書かずに済めば書かない
        let hand = manuals[first..=index].iter().any(Option::is_some);
        for write in [(!hand).then_some(false), Some(true)].into_iter().flatten() {
            for (slot, span) in manuals[first..=index].iter_mut().zip(ends) {
                *slot = write.then_some(*span);
            }
            if solver.solve(&manuals) == expected {
                return Some(if write {
                    self.ids.iter().copied().zip(ends.iter().copied()).collect()
                } else {
                    Vec::new()
                });
            }
        }
        None
    }
}
