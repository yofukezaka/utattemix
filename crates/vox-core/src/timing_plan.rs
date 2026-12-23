//! 音符の開始位置と長さを変える操作の計画。 design doc (Phase 3 の 2 回目) の `### 操作の共通の決まり: 書く値` と
//! `### 操作の共通の決まり: 動かせる範囲`。
//!
//! 基準にするのは、計画を作った時点の版の時間マップ (M0) である。 動かせる範囲は、δ を当てた版の配置が条件を
//! すべて満たす、0 を含む途切れない δ の範囲。 配置は δ の区分的な 1 次式なので、`PlacementSolver::solve_linear`
//! が返す「同じ式のまま進める幅」ごとに、条件が破れる最初の δ を式から求める。 二分探索のように途中を飛び越す
//! ことはなく、1 フレームずつ解くこともない。

use std::collections::HashSet;
use std::ops::RangeInclusive;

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
        TimingStep { delta, command }
    }
}

/// 望む δ に対して書くもの。
#[derive(Debug, Clone, PartialEq)]
pub struct TimingStep {
    /// 範囲に収めた δ (音源のレートのフレーム数)。
    pub delta: i64,
    /// 書く値を持つコマンド。 δ が 0 ならない。
    pub command: Option<Command>,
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
    let operation = Operation::new(solver, edit, selected, manuals, m0);

    // 基準の版 (δ = 0 の値を書いた版) が M0 と違えば、どちらの向きにも動かせない。
    let (lo, hi) = if operation.base_matches_m0() {
        (-operation.reach(-1), operation.reach(1))
    } else {
        (0, 0)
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

/// 1 つの操作の、押した時点の版と書く値の式。
struct Operation {
    solver: PlacementSolver,
    edit: TimingEdit,
    selected: Vec<bool>,
    /// 押した時点の版の `timing.manual`。
    manuals: Vec<Option<OutputSpan>>,
    /// M0 の開始位置と長さ。
    m0: Vec<OutputSpan>,
    /// この操作で値を書く音符の、値の式。
    writes: Vec<Option<Rule>>,
}

impl Operation {
    fn new(
        solver: PlacementSolver,
        edit: TimingEdit,
        selected: Vec<bool>,
        manuals: Vec<Option<OutputSpan>>,
        m0: Vec<OutputSpan>,
    ) -> Operation {
        debug_assert_eq!(solver.notes().len(), manuals.len());
        debug_assert_eq!(solver.notes().len(), m0.len());
        let mut operation = Operation {
            solver,
            edit,
            selected,
            manuals,
            m0,
            writes: Vec::new(),
        };
        operation.writes = (0..operation.m0.len())
            .map(|i| operation.written_rule(i))
            .collect();
        operation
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

    fn base_matches_m0(&self) -> bool {
        let values: Vec<Option<OutputSpan>> = (0..self.m0.len())
            .map(|i| self.rule(i).map(|rule| rule.span_at(0)))
            .collect();
        self.solver.solve(&values) == self.m0
    }

    /// `direction` (1 か -1) の向きに、0 から途切れずに条件を満たす δ の大きさ。 基準の版が M0 と同じときに呼ぶ。
    fn reach(&self, direction: i64) -> i64 {
        let mut distance: i64 = 0;
        loop {
            let delta = distance * direction;
            let values: Vec<Option<LinearSpan>> = (0..self.m0.len())
                .map(|i| self.rule(i).map(|rule| rule.linear_at(delta, direction)))
                .collect();
            let (spans, width) = self.solver.solve_linear(&values);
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
            distance = next;
        }
    }

    /// `spans` (δ が `delta + direction * u` のときの配置) が、動かせる範囲の条件を満たさなくなる最初の u。
    fn first_broken(&self, delta: i64, direction: i64, spans: &[LinearSpan]) -> Option<u64> {
        let mut conditions = Conditions::default();
        for (i, span) in spans.iter().enumerate() {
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
                    conditions.equal(start, moved(m0_start));
                    if let Some(rule) = self.writes[i]
                        && self.keeps_len_on_move(i)
                    {
                        let longest = m0_len.max(rule.len_at(0));
                        conditions.at_most(Moving::fixed(m0_len), len);
                        conditions.at_most(len, Moving::fixed(longest));
                    }
                }
                TimingEdit::Move => {}
                TimingEdit::RightEdge if self.selected[i] => {
                    conditions.equal(end, moved(m0_end));
                    if !self.follows_selected(i) {
                        conditions.equal(start, Moving::fixed(m0_start));
                    }
                }
                // 書き換える C。
                TimingEdit::RightEdge if self.writes[i].is_some() => {
                    conditions.equal(end, Moving::fixed(m0_end));
                }
                TimingEdit::RightEdge => {}
            }
            // 書き換えない手で決めた音符の開始は、値から遠ざからない。
            if self.writes[i].is_none()
                && let Some(manual) = self.manuals[i]
            {
                let value = i128::from(manual.start.0);
                let distance = (m0_start - value).abs();
                conditions.at_most(Moving::fixed(value - distance), start);
                conditions.at_most(start, Moving::fixed(value + distance));
            }
        }
        conditions.broken
    }

    /// 本体を動かすときに、解決した長さを M0 の長さより短くしない音符か。 すぐ後ろに、選んでいない、手で決めて
    /// いない音符が、つながるか短い間を挟んで続くものと、曲の終わりとの間が 0 フレームのもの。
    fn keeps_len_on_move(&self, i: usize) -> bool {
        let next = i + 1;
        let next_is_auto =
            next == self.m0.len() || (!self.selected[next] && self.manuals[next].is_none());
        next_is_auto && self.solver.gaps()[next].keeps_len()
    }
}
