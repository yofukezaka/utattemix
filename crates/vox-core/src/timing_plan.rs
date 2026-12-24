//! 音符の開始位置と長さを変える操作の計画。 design doc (Phase 3 の 2 回目) の `### 操作の共通の決まり: 書く値` と
//! `### 操作の共通の決まり: 動かせる範囲`。
//!
//! 基準にするのは、計画を作った時点の版の時間マップ (M0) である。 動かせる範囲は、δ を当てた版の配置が条件を
//! すべて満たす、0 を含む途切れない δ の範囲。 配置は δ の区分的な 1 次式なので、`PlacementSolver::solve_linear`
//! が返す「同じ式のまま進める幅」ごとに、条件が破れる最初の δ を式から求める。 二分探索のように途中を飛び越す
//! ことはなく、1 フレームずつ解くこともない。
//!
//! どの音符も跳ばないことも条件である。 跳ぶとは、隣り合う δ の配置で、どれかの音符の開始か終わりが 1 フレーム
//! より大きく動くことをいい、範囲は跳ぶ手前で終わる。 ほかの条件を満たす間は、式が同じ幅の中の開始と終わりの
//! 傾きは -1〜1 なので跳ばない。 このため、幅の境目で、手前の幅の最後の配置と次の幅の最初の配置を比べるだけで
//! よい。
//!
//! 止まった原因 (design doc の `### 理由の文の一覧`) は、範囲の端から止めた向きへもう 1 フレーム動かした版を解き、
//! 満たされなかった条件がある選んだ音符のまとまりごとに、隣から鎖 (もう吸収できない、手で決めていない音符の
//! 並び) をたどった先の音符か間を調べて決める。 右端では、列の先頭が伸び縮みできないことを、ほかの原因より
//! 先に返す。

use std::collections::HashSet;
use std::ops::{Range, RangeInclusive};

use vox_model::{
    FrameCount, Linear, LinearSpan, NoteId, OutputSpan, PlacementSolver, TimeMap, TimeMapInput,
    TrackFrame, TrackId,
};

use crate::command::Command;

/// 開始位置と長さを変える操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingEdit {
    /// 本体のドラッグと ← / →。
    Move,
    /// 右端のドラッグ。
    RightEdge,
}

/// 押した時点の版から 1 回作り、ドラッグが終わるまで使う。
#[derive(Debug, Clone)]
pub struct TimingPlan {
    track: TrackId,
    /// 値を書く音符と、その値の式。 音符の順。
    writes: Vec<(NoteId, Rule)>,
    /// 動かせる δ の下限 (0 以下) と上限 (0 以上)。
    lo: i64,
    hi: i64,
    /// 下限と上限で止まった原因。
    stop_lo: Option<TimingStop>,
    stop_hi: Option<TimingStop>,
}

impl TimingPlan {
    /// 動かせる δ の範囲 (両端を含み、0 を含む)。
    pub fn range(&self) -> RangeInclusive<i64> {
        self.lo..=self.hi
    }

    /// 望む δ を範囲に収め、書くコマンドを返す。 収めた δ が 0 なら、押した時点の版のままなのでコマンドはない。
    pub fn step(&self, desired: i64) -> TimingStep {
        let delta = desired.clamp(self.lo, self.hi);
        let command = (delta != 0).then(|| Command::SetNoteTimings {
            track: self.track,
            timings: self
                .writes
                .iter()
                .map(|(note, rule)| (*note, rule.span_at(delta)))
                .collect(),
        });
        let stop = if desired < self.lo {
            self.stop_lo
        } else if desired > self.hi {
            self.stop_hi
        } else {
            None
        };
        TimingStep {
            delta,
            command,
            stop,
        }
    }
}

/// 望む δ に対して書くもの。
#[derive(Debug, Clone, PartialEq)]
pub struct TimingStep {
    /// 範囲に収めた δ (音源のレートのフレーム数)。
    pub delta: i64,
    /// 書く値を持つコマンド。 δ が 0 ならない。
    pub command: Option<Command>,
    /// 望む δ が範囲の外のとき、止まった原因。
    pub stop: Option<TimingStop>,
}

/// 原因の音符が、選んだ音符の前か後ろか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteSide {
    Before,
    After,
}

/// design doc の `### 理由の文の一覧` の行。 並びは優先の数の順。 右端では 11・12 を先に当てる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingStop {
    /// 1: 後ろの鎖の先が、選んだ次の列の先頭で、鎖に伸ばせない音符がある (右端)。
    NextNotStretchable,
    /// 2: 前の鎖の先が、手で決めた、伸ばせない音符。
    PreviousNotStretchable,
    /// 3: 後ろの鎖の先の、手で決めた音符の位置で止まった。
    NextFixedByHand,
    /// 4: 後ろの音符が短くて、受け止められない。
    NextAtMinimum,
    /// 5: 前の鎖の先の、手で決めた音符が、最短の長さになった。
    PreviousAtMinimum,
    /// 6: 後ろの鎖の先の間をこれ以上縮められない (本体、← / →)。
    GapToNextMove,
    /// 7: 後ろの鎖の先の間をこれ以上縮められない (右端)。 間の向こうが、選んだ次の列の先頭の場合を含む。
    GapToNextRightEdge,
    /// 8: 前の鎖の先の間をこれ以上縮められない。
    GapToPrevious,
    /// 9: 前の鎖の先の、曲の頭との間をこれ以上縮められない。
    HeadGap,
    /// 10: 後ろの鎖の先の、曲の終わりとの間をこれ以上縮められない。
    TailGap,
    /// 11: 列の先頭が、伸ばせない音符。
    SelectedNotStretchable,
    /// 12: 列の先頭が、最短の長さになった。
    SelectedAtMinimum,
    /// 13: 値の位置に置けずにいる手で決めた音符が、動かすと位置を変える (本体、← / →)。
    DisplacedNoteMove(NoteSide),
    /// 14: 13 と同じ (右端)。
    DisplacedNoteRightEdge(NoteSide),
}

impl TimingStop {
    /// design doc の表の優先の数。
    fn priority(self) -> u8 {
        match self {
            TimingStop::NextNotStretchable => 1,
            TimingStop::PreviousNotStretchable => 2,
            TimingStop::NextFixedByHand => 3,
            TimingStop::NextAtMinimum => 4,
            TimingStop::PreviousAtMinimum => 5,
            TimingStop::GapToNextMove => 6,
            TimingStop::GapToNextRightEdge => 7,
            TimingStop::GapToPrevious => 8,
            TimingStop::HeadGap => 9,
            TimingStop::TailGap => 10,
            TimingStop::SelectedNotStretchable => 11,
            TimingStop::SelectedAtMinimum => 12,
            TimingStop::DisplacedNoteMove(_) => 13,
            TimingStop::DisplacedNoteRightEdge(_) => 14,
        }
    }
}

/// `input` のトラックの音符 `notes` を動かす計画を作る。 `m0` は `input` の時間マップ。
///
/// 解析のフレームの値がない、音符が元音源時刻の順でない、`notes` が空か知らない音符を含むときは `None`。
pub(crate) fn plan_timing(
    track: TrackId,
    input: &TimeMapInput,
    m0: &TimeMap,
    notes: &[NoteId],
    edit: TimingEdit,
) -> Option<TimingPlan> {
    let solver = PlacementSolver::new(input)?;
    let wanted: HashSet<NoteId> = notes.iter().copied().collect();
    let known: HashSet<NoteId> = solver.notes().iter().map(|note| note.id).collect();
    if wanted.is_empty() || !wanted.is_subset(&known) {
        return None;
    }
    let selected = solver
        .notes()
        .iter()
        .map(|note| wanted.contains(&note.id))
        .collect();
    let manuals = input
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| note.timing.manual)
        .collect();
    let m0 = m0.notes().iter().map(|note| note.span).collect();
    let operation = Operation::new(solver, input.source_len.0, edit, selected, manuals, m0);

    // 基準の版 (δ = 0 の値を書いた版) が M0 と違えば、どちらの向きにも動かせない。
    let base = operation.spans_at(0);
    let (lo, hi, stop_lo, stop_hi) = if base == operation.m0 {
        let (lo, hi) = (-operation.reach(-1), operation.reach(1));
        (lo, hi, operation.stop(lo, -1), operation.stop(hi, 1))
    } else {
        let displaced = operation.displaced_stop(&base, &operation.m0);
        // 右端の 11・12 は、ここでも 14 より先。 長さは M0 で見る。
        let stop = |direction| {
            operation
                .column_heads_stop(&operation.m0, direction)
                .or(displaced)
        };
        (0, 0, stop(-1), stop(1))
    };
    let writes = operation
        .solver
        .notes()
        .iter()
        .zip(&operation.writes)
        .filter_map(|(note, rule)| rule.map(|rule| (note.id, rule)))
        .collect();
    Some(TimingPlan {
        track,
        writes,
        lo,
        hi,
        stop_lo,
        stop_hi,
    })
}

/// 音符の値を δ から作る式。 δ が 1 増えるごとに、開始位置は `start_slope`、長さは `len_slope` 増える。
#[derive(Debug, Clone, Copy)]
struct Rule {
    start: i64,
    start_slope: i64,
    len: u64,
    len_slope: i64,
}

impl Rule {
    /// δ によらない値。
    fn keep(value: OutputSpan) -> Rule {
        Rule {
            start: value.start.0,
            start_slope: 0,
            len: value.len.0,
            len_slope: 0,
        }
    }

    fn start_at(&self, delta: i64) -> i64 {
        self.start
            .saturating_add(self.start_slope.saturating_mul(delta))
    }

    /// 長さ。 範囲の外の δ では負になりうる。
    fn len_at(&self, delta: i64) -> i128 {
        i128::from(self.len) + i128::from(self.len_slope) * i128::from(delta)
    }

    /// δ で書く値。
    fn span_at(&self, delta: i64) -> OutputSpan {
        let len = self.len_at(delta).clamp(0, i128::from(u64::MAX));
        OutputSpan {
            start: TrackFrame(self.start_at(delta)),
            len: FrameCount(u64::try_from(len).unwrap_or(u64::MAX)),
        }
    }

    /// δ が `delta + direction * u` (u は 0 以上) のときの値を、u の式にしたもの。 `solve_linear` に渡す。
    fn linear_at(&self, delta: i64, direction: i64) -> LinearSpan {
        LinearSpan {
            start: Linear {
                at: self.start_at(delta),
                slope: self.start_slope * direction,
            },
            len: Linear {
                at: saturate(self.len_at(delta)),
                slope: self.len_slope * direction,
            },
        }
    }
}

fn saturate(value: i128) -> i64 {
    value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// u が 0 以上の整数のときの `at + slope * u`。 `i64` の値を数回足し引きするだけなので、桁はあふれない。
#[derive(Debug, Clone, Copy)]
struct Moving {
    at: i128,
    slope: i128,
}

impl Moving {
    fn fixed(at: i128) -> Moving {
        Moving { at, slope: 0 }
    }

    fn plus(self, other: Moving) -> Moving {
        Moving {
            at: self.at + other.at,
            slope: self.slope + other.slope,
        }
    }
}

impl From<Linear> for Moving {
    fn from(value: Linear) -> Moving {
        Moving {
            at: i128::from(value.at),
            slope: i128::from(value.slope),
        }
    }
}

/// 調べた条件のどれかが破れる最初の u。
#[derive(Debug, Default)]
struct Conditions {
    broken: Option<u64>,
}

impl Conditions {
    /// `left <= right`。
    fn at_most(&mut self, left: Moving, right: Moving) {
        let at = left.at - right.at;
        let slope = left.slope - right.slope;
        let first = if at > 0 {
            0
        } else if slope > 0 {
            u64::try_from(-at / slope + 1).unwrap_or(u64::MAX)
        } else {
            return;
        };
        self.broken = Some(self.broken.map_or(first, |broken| broken.min(first)));
    }

    /// `left == right`。
    fn equal(&mut self, left: Moving, right: Moving) {
        self.at_most(left, right);
        self.at_most(right, left);
    }
}

/// u (0 以上の整数) のうち、`[0, until)` と `[from, ∞)`。 値の位置に置けずにいた手で決めた音符が値の側へ戻るのに
/// 伴って、同じ続く列の開始が動いてよい範囲。
#[derive(Debug, Clone, Copy)]
struct Exempt {
    until: u64,
    from: u64,
}

impl Exempt {
    const NONE: Exempt = Exempt {
        until: 0,
        from: u64::MAX,
    };

    /// `now` が、`m0` から見て `value` の側にある u を足す。 `value` が `m0` と同じなら、足すものはない。
    fn add(&mut self, now: Moving, m0: i128, value: i128) {
        let side = (value - m0).signum();
        let at = (now.at - m0) * side;
        let slope = now.slope * side;
        let frames = |u: i128| u64::try_from(u).unwrap_or(u64::MAX);
        if at > 0 {
            let until = if slope < 0 {
                frames((at - slope - 1) / -slope)
            } else {
                u64::MAX
            };
            self.until = self.until.max(until);
        } else if slope > 0 {
            self.from = self.from.min(frames(-at / slope + 1));
        }
    }

    /// この範囲の外で、`start` が `m0` と違う最初の u。
    fn first_moved(self, start: Moving, m0: i128) -> Option<u64> {
        let mut u = self.until;
        let at_m0 = |u: u64| {
            let moved = start.slope.saturating_mul(i128::from(u));
            start.at.saturating_add(moved) == m0
        };
        if at_m0(u) {
            if start.slope == 0 {
                return None;
            }
            u = u.saturating_add(1);
        }
        (u < self.from).then_some(u)
    }
}

/// 選んだ音符を 1 つも含まない続く列。
struct OtherColumn {
    notes: Range<usize>,
    /// M0 の開始位置か長さが値と違う、手で決めた音符。
    displaced: Vec<usize>,
}

/// 音符 1 つの条件。
struct NoteConditions {
    /// 選んだ音符が、操作のとおりに動く。
    moves: Conditions,
    /// 動かない位置が動かない (書き換えない手で決めた音符の開始、列の先頭の開始、書き換える C の終わり)。
    stays: Conditions,
}

/// まとまりの片側で、動きを妨げているもの。
struct SideStop {
    cause: TimingStop,
    /// 原因が指す音符 (間の原因では、間の向こうの音符)。 曲の端の原因にはない。
    neighbor: Option<usize>,
}

/// 範囲の端と、そこから止めた向きへもう 1 フレーム動かした版。
///
/// どのまとまりが動けなかったかは 1 フレーム先の版の条件で調べ、長さや間が限界にあるかは端の版で調べる。
/// 1 フレーム先では、終わりが動かない手で決めた音符が元の位置へ跳び (時間マップの手順 4)、最短だった音符が最短で
/// なくなることがあるためである。
struct Beyond {
    /// 止めた向き (1 か -1)。
    direction: i64,
    /// 範囲の端の配置。
    before: Vec<OutputSpan>,
    /// その 1 フレーム先の配置。
    spans: Vec<OutputSpan>,
    /// 操作のとおりに動かなかった音符。
    stuck: Vec<bool>,
    /// 動かないはずの位置が動いた音符。
    pushed: Vec<bool>,
}

fn end_of(span: OutputSpan) -> i128 {
    i128::from(span.start.0) + i128::from(span.len.0)
}

/// 隣り合う δ の配置 `before` と `after` の間で、どれかの音符の開始か終わりが 1 フレームより大きく動くか。
pub(crate) fn jumps(before: &[OutputSpan], after: &[OutputSpan]) -> bool {
    before.iter().zip(after).any(|(&before, &after)| {
        before.start.0.abs_diff(after.start.0) > 1 || end_of(before).abs_diff(end_of(after)) > 1
    })
}

/// `solve_linear` の結果の、u (返った幅以下) のときの配置。
fn spans_after(spans: &[LinearSpan], u: u64) -> Vec<OutputSpan> {
    let value = |linear: Linear| {
        let moving = Moving::from(linear);
        moving
            .at
            .saturating_add(moving.slope.saturating_mul(i128::from(u)))
    };
    spans
        .iter()
        .map(|span| OutputSpan {
            start: TrackFrame(saturate(value(span.start))),
            len: FrameCount(u64::try_from(value(span.len).max(0)).unwrap_or(u64::MAX)),
        })
        .collect()
}

/// 1 つの操作の、押した時点の版と書く値の式。
struct Operation {
    solver: PlacementSolver,
    /// 音源の長さ (曲の終わりの位置)。
    source_len: u64,
    edit: TimingEdit,
    selected: Vec<bool>,
    /// 押した時点の版の `timing.manual`。
    manuals: Vec<Option<OutputSpan>>,
    /// M0 の開始位置と長さ。
    m0: Vec<OutputSpan>,
    /// この操作で値を書く音符の、値の式。
    writes: Vec<Option<Rule>>,
    /// 本体を動かすときに、解決した長さを M0 の長さより短くしない音符。
    keeps_len_on_move: Vec<bool>,
    /// 選んだ音符を含まない続く列。 開始を M0 から動かさない条件を当てる。
    other_columns: Vec<OtherColumn>,
}

impl Operation {
    fn new(
        solver: PlacementSolver,
        source_len: u64,
        edit: TimingEdit,
        selected: Vec<bool>,
        manuals: Vec<Option<OutputSpan>>,
        m0: Vec<OutputSpan>,
    ) -> Operation {
        debug_assert_eq!(solver.notes().len(), manuals.len());
        debug_assert_eq!(solver.notes().len(), m0.len());
        let mut operation = Operation {
            solver,
            source_len,
            edit,
            selected,
            manuals,
            m0,
            writes: Vec::new(),
            keeps_len_on_move: Vec::new(),
            other_columns: Vec::new(),
        };
        operation.writes = (0..operation.m0.len())
            .map(|i| operation.written_rule(i))
            .collect();
        operation.keeps_len_on_move = operation.notes_that_keep_len_on_move();
        operation.other_columns = operation.columns_without_selection();
        operation
    }

    /// 本体を動かすときに、長さを M0 の長さより縮めない音符。 後ろに音符が、つながるか短い間を挟んで続くものと、
    /// 曲の終わりとの間が 0 フレームのもののうち、同じ続く列の後ろに、選んだ音符も手で決めた音符もないもの。
    fn notes_that_keep_len_on_move(&self) -> Vec<bool> {
        let count = self.m0.len();
        let mut keeps = vec![false; count];
        // 同じ続く列の後ろに、選んだ音符か手で決めた音符がある。
        let mut held_behind = false;
        for i in (0..count).rev() {
            let next = i + 1;
            let continues = self.solver.gaps()[next].keeps_len();
            if next < count {
                held_behind = continues
                    && (held_behind || self.selected[next] || self.manuals[next].is_some());
            }
            keeps[i] = continues && !held_behind;
        }
        keeps
    }

    fn columns_without_selection(&self) -> Vec<OtherColumn> {
        let count = self.m0.len();
        let gaps = self.solver.gaps();
        let mut columns = Vec::new();
        let mut head = 0;
        while head < count {
            let end = (head + 1..count)
                .find(|&i| !gaps[i].keeps_len())
                .unwrap_or(count);
            if !self.selected[head..end].contains(&true) {
                let displaced = (head..end)
                    .filter(|&i| self.manuals[i].is_some_and(|manual| manual != self.m0[i]))
                    .collect();
                columns.push(OtherColumn {
                    notes: head..end,
                    displaced,
                });
            }
            head = end;
        }
        columns
    }

    /// 音符 `i` が、選んだ音符のすぐ後ろに、つながるか短い間を挟んで続くか。
    fn follows_selected(&self, i: usize) -> bool {
        i > 0 && self.selected[i - 1] && self.solver.gaps()[i].keeps_len()
    }

    /// 音符 `i` に書く値の式 (design doc の「書く値」の表)。 書かなければ `None`。
    fn written_rule(&self, i: usize) -> Option<Rule> {
        let m0 = self.m0[i];
        // M0 の開始 + δ、長さは `len` のまま。
        let shifted = |len: u64| Rule {
            start: m0.start.0,
            start_slope: 1,
            len,
            len_slope: 0,
        };
        match self.edit {
            TimingEdit::Move => self.selected[i]
                .then(|| shifted(self.manuals[i].map_or(m0.len.0, |manual| manual.len.0))),
            TimingEdit::RightEdge => match (self.selected[i], self.follows_selected(i)) {
                // 列の 2 つ目以降。
                (true, true) => Some(shifted(m0.len.0)),
                // 列の先頭。
                (true, false) => Some(Rule {
                    start: m0.start.0,
                    start_slope: 0,
                    len: m0.len.0,
                    len_slope: 1,
                }),
                // 列のすぐ後ろの、手で決めた C。
                (false, true) if self.manuals[i].is_some() => Some(Rule {
                    len_slope: -1,
                    ..shifted(m0.len.0)
                }),
                (false, _) => None,
            },
        }
    }

    /// 音符 `i` の値の式。 この操作で書かない手で決めた音符は、押した時点の値のまま。
    fn rule(&self, i: usize) -> Option<Rule> {
        self.writes[i].or_else(|| self.manuals[i].map(Rule::keep))
    }

    /// δ の値を書いた版の配置。
    fn spans_at(&self, delta: i64) -> Vec<OutputSpan> {
        let values: Vec<Option<OutputSpan>> = (0..self.m0.len())
            .map(|i| self.rule(i).map(|rule| rule.span_at(delta)))
            .collect();
        self.solver.solve(&values)
    }

    /// `direction` (1 か -1) の向きに、0 から途切れずに条件を満たす δ の大きさ。 基準の版が M0 と同じときに呼ぶ。
    fn reach(&self, direction: i64) -> i64 {
        let mut distance: i64 = 0;
        // 手前の幅の、最後の δ の配置。
        let mut previous: Option<Vec<OutputSpan>> = None;
        loop {
            let delta = distance * direction;
            let values: Vec<Option<LinearSpan>> = (0..self.m0.len())
                .map(|i| self.rule(i).map(|rule| rule.linear_at(delta, direction)))
                .collect();
            let (spans, width) = self.solver.solve_linear(&values);
            // この幅の最初で跳ぶなら、手前の幅の最後の δ で止まる。
            if previous.is_some_and(|previous| jumps(&previous, &spans_after(&spans, 0))) {
                return distance - 1;
            }
            let broken = self.first_broken(delta, direction, &spans);
            if let Some(broken) = broken.filter(|&broken| broken <= width) {
                let broken = i64::try_from(broken).unwrap_or(i64::MAX);
                return distance.saturating_add(broken).saturating_sub(1).max(0);
            }
            // 幅が 0 でも 1 フレームは進む。 選んだ音符の位置は [0, N] を出られないので、必ずどこかで破れる。
            let Some(next) = distance
                .checked_add_unsigned(width)
                .and_then(|end| end.checked_add(1))
            else {
                return i64::MAX;
            };
            previous = Some(spans_after(&spans, width));
            distance = next;
        }
    }

    /// `spans` (δ が `delta + direction * u` のときの配置) が、動かせる範囲の条件を満たさなくなる最初の u。
    fn first_broken(&self, delta: i64, direction: i64, spans: &[LinearSpan]) -> Option<u64> {
        spans
            .iter()
            .enumerate()
            .flat_map(|(i, &span)| {
                let conditions = self.note_conditions(i, delta, direction, span);
                [conditions.moves.broken, conditions.stays.broken]
            })
            .flatten()
            .chain(self.other_column_moves(spans).map(|(_, u)| u))
            .min()
    }

    /// 選んだ音符を含まない続く列の、手で決めていない音符のうち、開始が M0 から動いてはいけないときに動くものと、
    /// その最初の u。 手で決めた音符の直後の伸ばせる音符は、前の音符の終わりに従って動くので除く。
    fn other_column_moves<'a>(
        &'a self,
        spans: &'a [LinearSpan],
    ) -> impl Iterator<Item = (usize, u64)> + 'a {
        self.other_columns.iter().flat_map(move |column| {
            let mut exempt = Exempt::NONE;
            for &i in &column.displaced {
                if let Some(value) = self.manuals[i] {
                    let m0 = self.m0[i];
                    exempt.add(
                        spans[i].start.into(),
                        i128::from(m0.start.0),
                        i128::from(value.start.0),
                    );
                    exempt.add(
                        spans[i].len.into(),
                        i128::from(m0.len.0),
                        i128::from(value.len.0),
                    );
                }
            }
            column.notes.clone().filter_map(move |i| {
                let follows_hand_note = i > column.notes.start
                    && self.manuals[i - 1].is_some()
                    && self.solver.notes()[i].stretchable;
                if self.manuals[i].is_some() || follows_hand_note {
                    return None;
                }
                let m0_start = i128::from(self.m0[i].start.0);
                let first = exempt.first_moved(spans[i].start.into(), m0_start)?;
                Some((i, first))
            })
        })
    }

    /// 音符 `i` の、動かせる範囲の条件。 `span` は δ が `delta + direction * u` のときの位置。
    fn note_conditions(
        &self,
        i: usize,
        delta: i64,
        direction: i64,
        span: LinearSpan,
    ) -> NoteConditions {
        let mut moves = Conditions::default();
        let mut stays = Conditions::default();
        let start = Moving::from(span.start);
        let len = Moving::from(span.len);
        let end = start.plus(len);
        let m0_start = i128::from(self.m0[i].start.0);
        let m0_len = i128::from(self.m0[i].len.0);
        let m0_end = m0_start + m0_len;
        // M0 の位置 + δ。
        let moved = |at: i128| Moving {
            at: at + i128::from(delta),
            slope: i128::from(direction),
        };
        match self.edit {
            TimingEdit::Move if self.selected[i] => {
                moves.equal(start, moved(m0_start));
                if let Some(rule) = self.writes[i]
                    && self.keeps_len_on_move[i]
                {
                    let longest = m0_len.max(rule.len_at(0));
                    moves.at_most(Moving::fixed(m0_len), len);
                    moves.at_most(len, Moving::fixed(longest));
                }
            }
            TimingEdit::Move => {}
            TimingEdit::RightEdge if self.selected[i] => {
                moves.equal(end, moved(m0_end));
                if !self.follows_selected(i) {
                    stays.equal(start, Moving::fixed(m0_start));
                }
            }
            // 書き換える C。
            TimingEdit::RightEdge if self.writes[i].is_some() => {
                stays.equal(end, Moving::fixed(m0_end));
            }
            TimingEdit::RightEdge => {}
        }
        // 書き換えない手で決めた音符の開始は、値から遠ざからず、値の位置を通り越さない (M0 の開始と値の
        // 開始の間、両端を含む)。
        if self.writes[i].is_none()
            && let Some(manual) = self.manuals[i]
        {
            let value = i128::from(manual.start.0);
            stays.at_most(Moving::fixed(m0_start.min(value)), start);
            stays.at_most(start, Moving::fixed(m0_start.max(value)));
        }
        NoteConditions { moves, stays }
    }

    /// `direction` の向きの端 `edge` で止まった原因。 基準の版が M0 と同じときに呼ぶ。
    fn stop(&self, edge: i64, direction: i64) -> Option<TimingStop> {
        let delta = edge.checked_add(direction)?;
        let beyond = self.beyond(edge, delta, direction);
        if let Some(cause) = self.column_heads_stop(&beyond.before, direction) {
            return Some(cause);
        }
        let units = self.units();
        let mut causes = Vec::new();
        // 隣の音符が付いて来られる向きの原因。 ほかの原因がないときだけ使う。
        let mut weak_causes = Vec::new();
        for (k, unit) in units.iter().enumerate() {
            let (first, last) = (*unit.start(), *unit.end());
            let stuck = unit.clone().any(|i| beyond.stuck[i]);
            // 動かないはずの音符が動いたときは、その手前か後ろの、最も近いまとまりが押した (引いた) もの。
            let next_first = units
                .get(k + 1)
                .map_or(self.m0.len() - 1, |next| *next.start());
            let previous_end = k.checked_sub(1).map_or(0, |k| *units[k].end() + 1);
            let mut add = |found: Option<SideStop>| {
                if let Some(SideStop { cause, neighbor }) = found {
                    if neighbor.is_some_and(|i| self.may_follow(&beyond, i)) {
                        weak_causes.push(cause);
                    } else {
                        causes.push(cause);
                    }
                }
            };
            if stuck || (last + 1..=next_first).any(|i| beyond.pushed[i]) {
                add(self.next_side_stop(&beyond, last, stuck));
            }
            if self.edit == TimingEdit::Move
                && (stuck || (previous_end..first).any(|i| beyond.pushed[i]))
            {
                add(self.previous_side_stop(&beyond, first, stuck));
            }
        }
        // 付いて来られる隣どうしでは、前へ動かす向きの後ろの手で決めた音符は付いて来る側で、止めているのは前の
        // 側である。
        let follows = |cause: &TimingStop| direction < 0 && *cause == TimingStop::NextFixedByHand;
        causes
            .into_iter()
            .min_by_key(|cause| cause.priority())
            .or_else(|| {
                weak_causes
                    .into_iter()
                    .min_by_key(|cause| (follows(cause), cause.priority()))
            })
            .or_else(|| self.fixed_song_end_stop(&beyond, &units))
            .or_else(|| self.displaced_stop(&beyond.spans, &beyond.before))
    }

    /// 本体を前へ動かすとき、ほかに原因がなく、止まったまとまりの後ろが、0 フレームの曲の終わりまで手で決めていない
    /// 伸ばせない音符だけなら (0 個を含む)、曲の終わりを原因にする。 まとまりの最後の音符は終わりが動かないので、
    /// 前の音符が前へ動けないと、開始だけを早めることもできない。
    fn fixed_song_end_stop(
        &self,
        beyond: &Beyond,
        units: &[RangeInclusive<usize>],
    ) -> Option<TimingStop> {
        if self.edit != TimingEdit::Move || beyond.direction > 0 {
            return None;
        }
        let count = self.m0.len();
        let gaps = self.solver.gaps();
        let ends_fixed = |last: usize| {
            gaps[count].len == 0
                && (last + 1..count).all(|i| {
                    gaps[i].keeps_len()
                        && self.rule(i).is_none()
                        && !self.solver.notes()[i].stretchable
                })
        };
        units
            .iter()
            .any(|unit| unit.clone().any(|i| beyond.stuck[i]) && ends_fixed(*unit.end()))
            .then_some(TimingStop::TailGap)
    }

    /// 音符 `i` が、動かす向きの曲の端の間が縮む限界にあって、もう動けないか。 前へは先頭の音符が、後ろへは最後の
    /// 音符が当たる。 後ろへは、限界にあっても縮んで開始を譲れるので、もう縮まないときに限る。
    fn is_at_song_edge(&self, beyond: &Beyond, i: usize) -> bool {
        let gaps = self.solver.gaps();
        let span = beyond.before[i];
        if beyond.direction < 0 {
            return i == 0 && i128::from(span.start.0) <= i128::from(gaps[0].shortest_len());
        }
        let end = i128::from(span.start.0) + i128::from(span.len.0);
        i + 1 == self.m0.len()
            && end >= i128::from(self.source_len) - i128::from(gaps[i + 1].shortest_len())
            && self.is_at_floor_before_end(beyond, i)
    }

    /// 本体を動かすとき、音符 `i` が、止めた向きへまだ付いて来られる手で決めた音符か。 値の位置が止めた向きの
    /// 先にあり、値の位置を越えてもいないもの。 動いていないのは、ほかで止まっているためのことがある。
    fn may_follow(&self, beyond: &Beyond, i: usize) -> bool {
        if self.edit != TimingEdit::Move || i >= self.m0.len() || self.writes[i].is_some() {
            return false;
        }
        self.manuals[i].is_some_and(|manual| {
            let ahead = i128::from(manual.start.0) - i128::from(beyond.before[i].start.0);
            !self.is_at_song_edge(beyond, i)
                && !beyond.pushed[i]
                && ahead.signum() == i128::from(beyond.direction)
        })
    }

    /// 端 `edge` と、その 1 フレーム先の `delta` の版。
    fn beyond(&self, edge: i64, delta: i64, direction: i64) -> Beyond {
        let spans = self.spans_at(delta);
        let fixed = |value: i64| Linear {
            at: value,
            slope: 0,
        };
        let still: Vec<LinearSpan> = spans
            .iter()
            .map(|span| LinearSpan {
                start: fixed(span.start.0),
                len: fixed(i64::try_from(span.len.0).unwrap_or(i64::MAX)),
            })
            .collect();
        let mut stuck = Vec::with_capacity(spans.len());
        let mut pushed = Vec::with_capacity(spans.len());
        for (i, &span) in still.iter().enumerate() {
            let conditions = self.note_conditions(i, delta, direction, span);
            stuck.push(conditions.moves.broken == Some(0));
            pushed.push(conditions.stays.broken == Some(0));
        }
        for (i, first) in self.other_column_moves(&still) {
            pushed[i] |= first == 0;
        }
        Beyond {
            direction,
            before: self.spans_at(edge),
            spans,
            stuck,
            pushed,
        }
    }

    /// 一緒に動く、選んだ音符の続き。 右端では列。
    fn units(&self) -> Vec<RangeInclusive<usize>> {
        let mut units: Vec<RangeInclusive<usize>> = Vec::new();
        for i in (0..self.m0.len()).filter(|&i| self.selected[i]) {
            let joins = match self.edit {
                TimingEdit::Move => i > 0 && self.selected[i - 1],
                TimingEdit::RightEdge => self.follows_selected(i),
            };
            match units.last_mut() {
                Some(unit) if joins => *unit = *unit.start()..=i,
                _ => units.push(i..=i),
            }
        }
        units
    }

    fn is_at_min(&self, beyond: &Beyond, i: usize) -> bool {
        beyond.before[i].len.0 <= self.solver.notes()[i].min_len
    }

    /// 曲の終わりの手前の音符 `i` が、それ以上縮まないか。 手で決めた最後の音符は、もとの長さと値の長さ (この
    /// 操作で書く音符は、書いた長さ) の短い方までしか縮まない。 もとの長さは P1 (自動の値だけで決まる配置) の長さ。
    fn is_at_floor_before_end(&self, beyond: &Beyond, i: usize) -> bool {
        let note = self.solver.notes()[i];
        let home_len = self.solver.home()[i].len.0;
        let written = self.rule(i).map_or(home_len, |rule| rule.span_at(0).len.0);
        !note.stretchable || beyond.before[i].len.0 <= home_len.min(written).max(note.min_len)
    }

    /// 音符 `i` が、それ以上縮まないか (後ろに音符があるとき)。
    fn is_at_floor(&self, beyond: &Beyond, i: usize) -> bool {
        !self.solver.notes()[i].stretchable || self.is_at_min(beyond, i)
    }

    /// 本体を前へ動かすとき、まとまりの最後の音符 `last` が、後ろへまだ伸びられるか。 書いた長さより短く置かれて
    /// いる音符は、後ろが固定されていても、M0 の長さと書く長さの長い方まで伸びながら前へ動ける。
    fn has_room_to_grow(&self, beyond: &Beyond, last: usize) -> bool {
        self.edit == TimingEdit::Move
            && beyond.direction < 0
            && self.solver.notes()[last].stretchable
            && self.writes[last].is_some_and(|rule| {
                beyond.before[last].len.0 < self.m0[last].len.0.max(rule.span_at(0).len.0)
            })
    }

    /// 音符 `i` が鎖に入るか。 選んでおらず、手で決めておらず、もう吸収できない (伸ばせないか、動かす向きに
    /// 押されて最短になっている) 音符。 `pressed` は、その側の音符が押される向きに動かすこと。 続いているかは
    /// 呼ぶ側で調べる。
    fn is_in_chain(&self, beyond: &Beyond, i: usize, pressed: bool) -> bool {
        !self.selected[i]
            && self.manuals[i].is_none()
            && (!self.solver.notes()[i].stretchable || (pressed && self.is_at_min(beyond, i)))
    }

    /// まとまりの最後の音符 `last` の後ろで、動きを妨げているもの。 鎖をたどった先で決める。
    fn next_side_stop(&self, beyond: &Beyond, last: usize, stuck: bool) -> Option<SideStop> {
        let forward = beyond.direction > 0;
        let count = self.m0.len();
        let gaps = self.solver.gaps();
        // 鎖の先の音符。 曲の終わりなら `count`。
        let tip = (last + 1..count)
            .find(|&i| !(gaps[i].keeps_len() && self.is_in_chain(beyond, i, forward)))
            .unwrap_or(count);
        let chain = last + 1..tip;
        let gap = gaps[tip];
        let end = end_of(beyond.before[tip - 1]);
        if tip == count {
            let source_len = i128::from(self.source_len);
            let used_up = if gap.keeps_len() {
                stuck && !self.has_room_to_grow(beyond, last)
            } else {
                forward
                    && source_len - end <= i128::from(gap.limit_len)
                    && (self.edit == TimingEdit::RightEdge
                        || !chain.is_empty()
                        || self.is_at_floor_before_end(beyond, last))
            };
            return used_up.then_some(SideStop {
                cause: TimingStop::TailGap,
                neighbor: None,
            });
        }
        let at_tip = |cause| SideStop {
            cause,
            neighbor: Some(tip),
        };
        // 右端では、`tip` が別の列の選んだ音符のことがある。
        if !gap.keeps_len() {
            let used_up = forward
                && i128::from(beyond.before[tip].start.0) - end <= i128::from(gap.limit_len);
            let cause = match self.edit {
                TimingEdit::Move => {
                    // 鎖がなく、最後の音符がまだ縮めるうちは、縮みながら動ける。
                    let held = !chain.is_empty()
                        || self.is_at_floor(beyond, last)
                        || (tip..count)
                            .take_while(|&i| i == tip || gaps[i].keeps_len())
                            .any(|i| beyond.pushed[i]);
                    (used_up && held).then_some(TimingStop::GapToNextMove)
                }
                TimingEdit::RightEdge => used_up.then_some(TimingStop::GapToNextRightEdge),
            };
            return cause.map(at_tip);
        }
        if self.selected[tip] {
            // 本体では一緒に動く。 右端では、次の列の先頭の開始が動かないので、鎖が行き場を失う。
            let squeezed = self.edit == TimingEdit::RightEdge && !chain.is_empty();
            let mut chain = chain;
            let cause = if chain.any(|i| !self.solver.notes()[i].stretchable) {
                TimingStop::NextNotStretchable
            } else {
                TimingStop::NextAtMinimum
            };
            return squeezed.then_some(at_tip(cause));
        }
        // 手で決めていない音符が鎖の先なら、まだ吸収できる。
        self.manuals[tip]?;
        let stretchable = self.solver.notes()[tip].stretchable;
        let at_min = forward && self.is_at_min(beyond, tip);
        let cause = match self.edit {
            TimingEdit::Move => {
                let unmoved = beyond.spans[tip].start == beyond.before[tip].start;
                // まとまりが後ろの音符に当たっている。 伸び縮みできない音符は、どちらの向きでも当たる。
                let against = !self.solver.notes()[last].stretchable
                    || (forward && self.is_at_min(beyond, last));
                if beyond.pushed[tip] || (against && unmoved) {
                    Some(TimingStop::NextFixedByHand)
                } else {
                    (at_min && against).then_some(TimingStop::NextAtMinimum)
                }
            }
            TimingEdit::RightEdge if !chain.is_empty() => Some(TimingStop::NextFixedByHand),
            TimingEdit::RightEdge => (at_min || !stretchable).then_some(TimingStop::NextAtMinimum),
        };
        cause.map(at_tip)
    }

    /// まとまりの最初の音符 `first` の前で、本体の動きを妨げているもの。 鎖をたどった先で決める。
    fn previous_side_stop(&self, beyond: &Beyond, first: usize, stuck: bool) -> Option<SideStop> {
        let backward = beyond.direction < 0;
        let gaps = self.solver.gaps();
        // 鎖の最初の音符。 鎖がなければ `first`。 鎖の先は、その前の間か音符。
        let mut head = first;
        while head > 0 && gaps[head].keeps_len() && self.is_in_chain(beyond, head - 1, backward) {
            head -= 1;
        }
        let gap = gaps[head];
        let start = i128::from(beyond.before[head].start.0);
        let Some(tip) = head.checked_sub(1) else {
            let used_up = if gap.keeps_len() {
                stuck
            } else {
                stuck && backward && start <= i128::from(gap.limit_len)
            };
            return used_up.then_some(SideStop {
                cause: TimingStop::HeadGap,
                neighbor: None,
            });
        };
        let at_tip = |cause| SideStop {
            cause,
            neighbor: Some(tip),
        };
        if !gap.keeps_len() {
            let used_up = backward
                && start - end_of(beyond.before[tip]) <= i128::from(gap.limit_len)
                && self.is_at_floor(beyond, tip);
            return used_up.then_some(at_tip(TimingStop::GapToPrevious));
        }
        // 選んだ音符は一緒に動く。 手で決めていない音符が鎖の先なら、まだ吸収できる。
        if self.selected[tip] {
            return None;
        }
        self.manuals[tip]?;
        if !self.solver.notes()[tip].stretchable {
            let held = beyond.pushed[tip] || beyond.spans[tip].start == beyond.before[tip].start;
            return held.then_some(at_tip(TimingStop::PreviousNotStretchable));
        }
        (backward && self.is_at_min(beyond, tip)).then_some(at_tip(TimingStop::PreviousAtMinimum))
    }

    /// 右端の操作で、どれかの列の先頭が伸び縮みできないこと (11・12)。 ほかのどの原因より先に返す。 `spans` は、
    /// 長さを見る版 (基準の版が M0 と違うときは M0、同じときは範囲の端の版)。 本体の操作では `None`。
    fn column_heads_stop(&self, spans: &[OutputSpan], direction: i64) -> Option<TimingStop> {
        if self.edit != TimingEdit::RightEdge {
            return None;
        }
        let heads: Vec<usize> = self.units().iter().map(|unit| *unit.start()).collect();
        let notes = self.solver.notes();
        if heads.iter().any(|&head| !notes[head].stretchable) {
            return Some(TimingStop::SelectedNotStretchable);
        }
        // 縮める向きだけ。
        (direction < 0
            && heads
                .iter()
                .any(|&head| spans[head].len.0 <= notes[head].min_len))
        .then_some(TimingStop::SelectedAtMinimum)
    }

    /// 値の位置に置けずにいる手で決めた音符が、`spans` で位置を変えるときの原因 (13・14)。 開始が M0 か `edge` の
    /// どちらかから変わる音符を原因にする。 `edge` は、基準の版が M0 と違うときは M0、同じときは範囲の端の版。
    /// 端の版とも比べるのは、値の側へ動いていた音符が、1 フレーム先で M0 の位置へ跳んで戻ることがあるためである。
    fn displaced_stop(&self, spans: &[OutputSpan], edge: &[OutputSpan]) -> Option<TimingStop> {
        let selected: Vec<usize> = (0..self.m0.len()).filter(|&i| self.selected[i]).collect();
        let causes = (0..self.m0.len()).filter(|&i| {
            self.writes[i].is_none()
                && self.manuals[i].is_some_and(|manual| manual.start != self.m0[i].start)
                && (spans[i].start != self.m0[i].start || spans[i].start != edge[i].start)
        });
        // (番号の差, 後ろか) の最小。 番号の差は、間に挟まる音符の数より 1 大きい。 同じ近さなら前。
        let (_, after) = causes
            .flat_map(|cause| {
                selected
                    .iter()
                    .map(move |&note| (cause.abs_diff(note), cause > note))
            })
            .min()?;
        let side = if after {
            NoteSide::After
        } else {
            NoteSide::Before
        };
        Some(match self.edit {
            TimingEdit::Move => TimingStop::DisplacedNoteMove(side),
            TimingEdit::RightEdge => TimingStop::DisplacedNoteRightEdge(side),
        })
    }
}
