//! 開始位置と長さの解決。 design doc `### 時間マップ` の「開始位置と長さの決め方」。
//!
//! 音符の開始と終わりを 1 本の鎖 (開始 0、終わり 0、開始 1、終わり 1、…) の変数とみなし、
//! 隣どうしの差の範囲 (音符の長さ、くっついているか短い間を挟む隣は差がもとの間の長さ、短い間より長い間は
//! G 以上) と、動かない値 (手で決めていない音符の開始、曲の頭と終わり) の条件を、区間の伝播で解く。
//! 鎖は木なので、前向きと後ろ向きの 2 回の伝播で、各変数が取りうる範囲が過不足なく求まる (手順 1 の範囲)。
//! 手で決めた音符を前から順に、`manual` の開始位置に最も近い値に決める (手順 2)。 長さは、決めた開始位置の
//! 範囲の中で、希望の長さに最も近い値にする (手順 3)。
//!
//! 値を決めるたびに鎖の全体を伝播し直すことはしない。 変数 n の範囲は、手前の条件から決まる範囲と、後ろの
//! 条件から決まる範囲の重なりである。 値は前から順に決めるので、後ろの条件は最初に 1 回求めたもののままで、
//! 手前の条件は決めながら 1 つずつ先へ伝える。 このため、1 回の解きは音符の数に比例する。
//!
//! 解き方は数の型 (`Arith`) だけを差し替えて 2 通りに使う。 値そのもの (`Exact`) と、δ に比例して動く値
//! (`Tracked`) である。 `Tracked` は、比較のたびに、その結果が変わらない δ の幅を狭めていく。

use std::ops::Range;

use crate::{FrameCount, Note, NoteId, OutputSpan, SourceRange, TrackFrame};

use super::layout::layout_gap;
use super::layout::{NoteLayout, TrackLayout, layout_note, layout_track};
use super::params::lengths;
use super::{TimeMapInput, notes_are_in_order};

/// δ に比例して動く値。 δ が t のとき `at + slope * t`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Linear {
    pub at: i64,
    pub slope: i64,
}

/// δ に比例して動く開始位置と長さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinearSpan {
    pub start: Linear,
    pub len: Linear,
}

/// 音符の配置の材料。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteLimits {
    pub id: NoteId,
    /// 元音源時刻の範囲 (音源の長さで切ったもの)。
    pub src: SourceRange,
    /// 最短の長さ。
    pub min_len: u64,
    /// 母音の伸ばし部分があるか。
    pub stretchable: bool,
}

/// 間の配置の材料。 `limit_len` は縮む限界 (G)。 `is_short` は短い間。
///
/// 長さが変わらない間は、くっついた隣 (`len == 0`) と短い間 (`is_short`) である (`keeps_len`)。 曲の頭と終わりの
/// 間は `is_short` にならないので、0 フレームのときだけ長さが変わらない。 長さが変わらない間は `len` のまま扱い、
/// `limit_len` は使わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapLimits {
    pub len: u64,
    pub limit_len: u64,
    pub is_short: bool,
}

impl NoteLimits {
    fn new(id: NoteId, layout: &NoteLayout) -> NoteLimits {
        NoteLimits {
            id,
            src: layout.src,
            min_len: layout.min_len,
            stretchable: layout.stretchable(),
        }
    }
}

impl GapLimits {
    /// 長さが変わらない間か。
    pub fn keeps_len(&self) -> bool {
        self.len == 0 || self.is_short
    }

    /// 解決した後の間が、これより短くならない長さ。 長さが変わらない間は `len`、ほかは `limit_len`。
    pub fn shortest_len(&self) -> u64 {
        if self.keeps_len() {
            self.len
        } else {
            self.limit_len
        }
    }
}

/// 解決した後の音符の開始位置と長さ (開始位置補正を足す前の出力時刻)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placement {
    pub start: u64,
    pub len: u64,
}

impl Placement {
    /// 手で決めた音符で、解決した開始位置が `manual` の開始位置と違うか。
    pub(crate) fn start_differs(&self, note: &Note) -> bool {
        note.timing
            .manual
            .is_some_and(|manual| i128::from(manual.start.0) != i128::from(self.start))
    }

    /// 手で決めた音符で、解決した長さが `manual` の長さと違うか。
    pub(crate) fn len_differs(&self, note: &Note) -> bool {
        note.timing
            .manual
            .is_some_and(|manual| manual.len.0 != self.len)
    }
}

/// 音符ごとの開始位置と長さを解決する。 `notes` は元音源時刻の順で、`layout` はその音符から作ったもの。
/// 戻り値は `notes` と同じ順。 手で決めた音符がどの値でも、panic も overflow もしない。
pub(crate) fn resolve_placements(
    notes: &[&Note],
    layout: &TrackLayout,
    source_len: u64,
) -> Vec<Placement> {
    // 呼び出し側は、`layout` を `notes` から作る。 件数が違うのは呼び出し側の誤り。
    debug_assert_eq!(notes.len(), layout.notes.len());
    let solver = PlacementSolver::from_layout(notes, layout, source_len);
    let manuals: Vec<Option<OutputSpan>> = notes.iter().map(|note| note.timing.manual).collect();
    solver.solve_exact(&manuals)
}

/// 解き方が使う数。 解き方のコードは 1 つで、比較と足し引きはすべてここを通す。
trait Arith {
    type Value: Copy;

    /// δ によらない値。
    fn constant(value: i128) -> Self::Value;
    fn add(left: Self::Value, right: Self::Value) -> Self::Value;
    fn sub(left: Self::Value, right: Self::Value) -> Self::Value;
    fn max(&mut self, left: Self::Value, right: Self::Value) -> Self::Value;
    fn min(&mut self, left: Self::Value, right: Self::Value) -> Self::Value;
    /// `left <= right`。
    fn le(&mut self, left: Self::Value, right: Self::Value) -> bool;
    /// `left < right`。
    fn lt(&mut self, left: Self::Value, right: Self::Value) -> bool;

    fn clamp(&mut self, value: Self::Value, lo: Self::Value, hi: Self::Value) -> Self::Value {
        let raised = self.max(value, lo);
        self.min(raised, hi)
    }
}

/// 値そのもの。
struct Exact;

impl Arith for Exact {
    type Value = i128;

    fn constant(value: i128) -> i128 {
        value
    }

    fn add(left: i128, right: i128) -> i128 {
        left.saturating_add(right)
    }

    fn sub(left: i128, right: i128) -> i128 {
        left.saturating_sub(right)
    }

    fn max(&mut self, left: i128, right: i128) -> i128 {
        left.max(right)
    }

    fn min(&mut self, left: i128, right: i128) -> i128 {
        left.min(right)
    }

    fn le(&mut self, left: i128, right: i128) -> bool {
        left <= right
    }

    fn lt(&mut self, left: i128, right: i128) -> bool {
        left < right
    }
}

/// δ が t (整数、0 以上) のとき `at + slope * t` の値。
#[derive(Debug, Clone, Copy)]
struct Moving {
    at: i128,
    slope: i128,
}

/// δ に比例して動く値で解く。 分岐は δ = 0 のものを取る。
struct Tracked {
    /// ここまでの比較の結果が、0 からこの値までのどの δ でも δ = 0 と同じになる。
    width: u64,
}

impl Tracked {
    /// 比較の結果が `last` (0 以上) の δ までしか保たれないことを記録する。
    fn holds_until(&mut self, last: i128) {
        self.width = self.width.min(u64::try_from(last).unwrap_or(u64::MAX));
    }

    /// `left - right`。
    fn difference(left: Moving, right: Moving) -> (i128, i128) {
        let difference = Self::sub(left, right);
        (difference.at, difference.slope)
    }
}

impl Arith for Tracked {
    type Value = Moving;

    fn constant(value: i128) -> Moving {
        Moving {
            at: value,
            slope: 0,
        }
    }

    fn add(left: Moving, right: Moving) -> Moving {
        Moving {
            at: left.at.saturating_add(right.at),
            slope: left.slope.saturating_add(right.slope),
        }
    }

    fn sub(left: Moving, right: Moving) -> Moving {
        Moving {
            at: left.at.saturating_sub(right.at),
            slope: left.slope.saturating_sub(right.slope),
        }
    }

    // `max` と `min` は、差が 0 になる δ では、どちらを選んでも値が同じなので、その δ まで含める。
    // δ = 0 で差が 0 なら、δ が増えたときに選ぶべき方を傾きで選ぶので、幅は狭まらない。
    fn max(&mut self, left: Moving, right: Moving) -> Moving {
        let (at, slope) = Self::difference(left, right);
        if at > 0 {
            if slope < 0 {
                self.holds_until(at / -slope);
            }
            left
        } else if at < 0 {
            if slope > 0 {
                self.holds_until(-at / slope);
            }
            right
        } else if slope >= 0 {
            left
        } else {
            right
        }
    }

    fn min(&mut self, left: Moving, right: Moving) -> Moving {
        let (at, slope) = Self::difference(left, right);
        if at < 0 {
            if slope > 0 {
                self.holds_until(-at / slope);
            }
            left
        } else if at > 0 {
            if slope < 0 {
                self.holds_until(at / -slope);
            }
            right
        } else if slope <= 0 {
            left
        } else {
            right
        }
    }

    fn le(&mut self, left: Moving, right: Moving) -> bool {
        let (at, slope) = Self::difference(left, right);
        let holds = at <= 0;
        if holds && slope > 0 {
            self.holds_until(-at / slope);
        } else if !holds && slope < 0 {
            self.holds_until((at - 1) / -slope);
        }
        holds
    }

    fn lt(&mut self, left: Moving, right: Moving) -> bool {
        let (at, slope) = Self::difference(left, right);
        let holds = at < 0;
        if holds && slope > 0 {
            self.holds_until((-at - 1) / slope);
        } else if !holds && slope < 0 {
            self.holds_until(at / -slope);
        }
        holds
    }
}

/// 両端を含む範囲。
#[derive(Debug, Clone, Copy)]
struct Interval<V> {
    lo: V,
    hi: V,
}

impl<V: Copy> Interval<V> {
    fn fixed(value: V) -> Interval<V> {
        Interval {
            lo: value,
            hi: value,
        }
    }
}

fn intersect<A: Arith>(
    arith: &mut A,
    left: Interval<A::Value>,
    right: Interval<A::Value>,
) -> Interval<A::Value> {
    Interval {
        lo: arith.max(left.lo, right.lo),
        hi: arith.min(left.hi, right.hi),
    }
}

/// `own` のうち、前の変数の範囲 `previous` と差の範囲 `step` を満たす部分。
fn after<A: Arith>(
    arith: &mut A,
    own: Interval<A::Value>,
    previous: Interval<A::Value>,
    step: Interval<A::Value>,
) -> Interval<A::Value> {
    let reach = Interval {
        lo: A::add(previous.lo, step.lo),
        hi: A::add(previous.hi, step.hi),
    };
    intersect(arith, own, reach)
}

/// `own` のうち、後ろの変数の範囲 `next` と差の範囲 `step` (後ろの変数との差) を満たす部分。
fn before<A: Arith>(
    arith: &mut A,
    own: Interval<A::Value>,
    next: Interval<A::Value>,
    step: Interval<A::Value>,
) -> Interval<A::Value> {
    let reach = Interval {
        lo: A::sub(next.lo, step.hi),
        hi: A::sub(next.hi, step.lo),
    };
    intersect(arith, own, reach)
}

fn is_empty<A: Arith>(arith: &mut A, range: Interval<A::Value>) -> bool {
    !arith.le(range.lo, range.hi)
}

/// 鎖の変数の条件。 変数 `2 * i` は音符 `i` の開始、`2 * i + 1` は終わり。
struct Chain<V> {
    /// 変数ごとの範囲。
    base: Vec<Interval<V>>,
    /// `step[n].lo <= x[n] - x[n - 1] <= step[n].hi` (n >= 1)。
    ///
    /// 変数の範囲を「手前の条件から決まる範囲」と「後ろの条件から決まる範囲」の重なりとして求められるのは、
    /// すべての差で `lo <= hi` のときだけである (空の差があると、重なりが空でないのに解がないことがある)。
    /// 今それが成り立つのは、次のため (N は音源の長さ)。
    /// - 音符の長さ: 下限はもとの長さ、最短の長さ、もとと希望の小さい方のどれかで、上限は順にもとの長さ、N か
    ///   希望の長さ、大きい方である。 最短の長さはもとの長さ以下 (もとの長さは N 以下)、希望の長さは最短の長さ以上。
    /// - 間の長さ: 変わらない間は下限と上限が同じ。 ほかは下限が `limit_len` で、間の長さ (N 以下) を超えず、
    ///   上限が N。
    step: Vec<Interval<V>>,
}

fn start_var(note: usize) -> usize {
    2 * note
}

fn end_var(note: usize) -> usize {
    2 * note + 1
}

/// 手で決めた音符の希望。
#[derive(Debug, Clone, Copy)]
struct Wish<V> {
    start: V,
    /// 希望の長さ。 最短の長さより短ければ最短の長さ、伸ばせない音符ならもとの長さ。
    desired_len: V,
}

/// 音符の値 (`timing.manual`) だけを差し替えて、開始位置と長さを何度も解く。 配置の材料は 1 回だけ求める。
#[derive(Debug, Clone)]
pub struct PlacementSolver {
    notes: Vec<NoteLimits>,
    /// 件数は音符 + 1。
    gaps: Vec<GapLimits>,
    source_len: u64,
}

impl PlacementSolver {
    /// 解析のフレームの値がないとき、音符が元音源時刻の順でないか重なるときは `None`。
    pub fn new(input: &TimeMapInput) -> Option<PlacementSolver> {
        let notes: Vec<&Note> = input
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().iter())
            .collect();
        let frames = input.frames?;
        if !notes_are_in_order(&notes) {
            return None;
        }
        let lengths = lengths(input.params, input.sample_rate);
        let source_len = input.source_len.0;
        let layout = layout_track(&notes, frames, source_len, &lengths);
        Some(PlacementSolver::from_layout(&notes, &layout, source_len))
    }

    fn from_layout(notes: &[&Note], layout: &TrackLayout, source_len: u64) -> PlacementSolver {
        let notes: Vec<NoteLimits> = notes
            .iter()
            .zip(&layout.notes)
            .map(|(note, note_layout)| NoteLimits::new(note.id, note_layout))
            .collect();
        let gaps = layout
            .gaps
            .iter()
            .take(notes.len() + 1)
            .map(|gap| GapLimits {
                len: gap.src.end.0.saturating_sub(gap.src.start.0),
                limit_len: gap.limit_len,
                is_short: gap.is_short,
            })
            .collect();
        PlacementSolver {
            notes,
            gaps,
            source_len,
        }
    }

    /// `notes()` の `range` の、くっついて続く音符を 1 つにまとめた版の口。 まとめた版から `new` で作ったものと
    /// 同じ材料になる。 まとめた音符は先頭の識別子を持つ。 まとめた音符の材料だけを求め直し、内側の間 (どれも
    /// 0 フレーム) を除いて、ほかはこの口のものを使う。
    ///
    /// `input` はこの口を作ったものを渡す (`frames`・`params`・`sample_rate` を読み、`phrases` は読まない)。
    /// 解析のフレームの値がないとき、`range` が空か音符の外、内側の間が 0 フレームでないときは `None`。
    pub fn join_notes(&self, range: Range<usize>, input: &TimeMapInput) -> Option<PlacementSolver> {
        debug_assert_eq!(
            self.source_len, input.source_len.0,
            "口を作ったのと違う入力"
        );
        let frames = input.frames?;
        let members = self.notes.get(range.clone())?;
        let (head, tail) = (members.first()?, members.last()?);
        // `gaps[i]` は `notes[i]` の前の間
        let inner = range.start + 1..range.end;
        if self.gaps.get(inner.clone())?.iter().any(|gap| gap.len != 0) {
            return None;
        }
        let src = SourceRange {
            start: head.src.start,
            end: tail.src.end,
        };
        let lengths = lengths(input.params, input.sample_rate);
        let merged = NoteLimits::new(head.id, &layout_note(frames, src, &lengths));
        let mut joined = self.clone();
        joined.notes.splice(range, [merged]);
        joined.gaps.drain(inner);
        Some(joined)
    }

    /// 音符 `index` の始まりを元音源時刻 `at` に動かした版の口。 つながった前の音符 (間が 0 フレーム) は終わりも
    /// `at` にする。 動かした版から `new` で作ったものと同じ材料になる。 触る音符と前の間の材料だけを求め直し、
    /// ほかはこの口のものを使う。
    ///
    /// `input` はこの口を作ったものを渡す (`frames`・`params`・`sample_rate` を読み、`phrases` は読まない)。
    /// 解析のフレームの値がないとき、ない音符、`at` が音符の終わり以後、つながった前の音符の始まり以前、
    /// 間のある前の音符の終わりより前のときは `None`。
    pub fn move_note_start(
        &self,
        index: usize,
        at: crate::SourceFrame,
        input: &TimeMapInput,
    ) -> Option<PlacementSolver> {
        debug_assert_eq!(
            self.source_len, input.source_len.0,
            "口を作ったのと違う入力"
        );
        let frames = input.frames?;
        let note = self.notes.get(index)?;
        let at = crate::SourceFrame(at.0.min(self.source_len));
        if at >= note.src.end {
            return None;
        }
        // 前の間の始まり。 つながっていれば `at` で、前の音符も終わりが変わる
        let previous = index.checked_sub(1).map(|previous| &self.notes[previous]);
        let joined = previous.filter(|_| self.gaps[index].len == 0);
        let gap_start = match (joined, previous) {
            (Some(previous), _) if at <= previous.src.start => return None,
            (Some(_), _) => at,
            (None, Some(previous)) if at < previous.src.end => return None,
            (None, Some(previous)) => previous.src.end,
            (None, None) => crate::SourceFrame(0),
        };
        let lengths = lengths(input.params, input.sample_rate);
        let remade = |id: NoteId, start: crate::SourceFrame, end: crate::SourceFrame| {
            NoteLimits::new(
                id,
                &layout_note(frames, SourceRange { start, end }, &lengths),
            )
        };
        let gap = layout_gap(
            frames,
            SourceRange {
                start: gap_start,
                end: at,
            },
            index > 0,
            true,
            &lengths,
        );
        let mut moved = self.clone();
        moved.notes[index] = remade(note.id, at, note.src.end);
        if let Some(previous) = joined {
            moved.notes[index - 1] = remade(previous.id, previous.src.start, at);
        }
        moved.gaps[index] = GapLimits {
            len: at.0.saturating_sub(gap_start.0),
            limit_len: gap.limit_len,
            is_short: gap.is_short,
        };
        Some(moved)
    }

    /// 元音源時刻の順の音符。
    pub fn notes(&self) -> &[NoteLimits] {
        &self.notes
    }

    /// `gaps()[i]` は `notes()[i]` の前の間、最後は終わりの間 (件数は音符 + 1)。
    pub fn gaps(&self) -> &[GapLimits] {
        &self.gaps
    }

    /// `manuals` は `notes()` と同じ順と件数。
    pub fn solve(&self, manuals: &[Option<OutputSpan>]) -> Vec<OutputSpan> {
        self.solve_exact(manuals)
            .into_iter()
            .map(|placement| OutputSpan {
                start: TrackFrame(i64::try_from(placement.start).unwrap_or(i64::MAX)),
                len: FrameCount(placement.len),
            })
            .collect()
    }

    /// 値が δ に比例して動くときの、δ = 0 の解と、その解が同じ式のまま正しい最大の δ (0 以上)。
    /// 正しい幅より短いことはあるが、長いことはない。 `manuals` は `notes()` と同じ順と件数。
    ///
    /// - δ は 0 以上の向きだけである。 負の向きに動かすときは、傾きの符号を逆にして渡す (返る傾きも、逆にした
    ///   δ に対する値になる)。
    /// - 途中で `len` が負になる δ は、長さ 0 を渡した `solve` と同じ扱いになる。
    /// - `u64` の長さが `i64::MAX` を超える値は、`i64::MAX` に収めて渡す。
    pub fn solve_linear(&self, manuals: &[Option<LinearSpan>]) -> (Vec<LinearSpan>, u64) {
        debug_assert_eq!(manuals.len(), self.notes.len());
        let mut arith = Tracked { width: u64::MAX };
        let moving = |linear: Linear| Moving {
            at: i128::from(linear.at),
            slope: i128::from(linear.slope),
        };
        let wishes: Vec<Option<Wish<Moving>>> = (0..self.notes.len())
            .map(|i| {
                manuals.get(i).copied().flatten().map(|manual| {
                    self.wish(&mut arith, i, moving(manual.start), moving(manual.len))
                })
            })
            .collect();
        // `i64` を超える値は、位置が `i64` を超える長さの音源でしか現れない。
        let saturate = |value: i128| value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
        let linear = |value: Moving| Linear {
            at: saturate(value.at),
            slope: saturate(value.slope),
        };
        let spans = self
            .place(&mut arith, &wishes)
            .into_iter()
            .map(|(start, len)| LinearSpan {
                start: linear(start),
                len: linear(len),
            })
            .collect();
        (spans, arith.width)
    }

    fn solve_exact(&self, manuals: &[Option<OutputSpan>]) -> Vec<Placement> {
        debug_assert_eq!(manuals.len(), self.notes.len());
        let mut arith = Exact;
        let wishes: Vec<Option<Wish<i128>>> = (0..self.notes.len())
            .map(|i| {
                manuals.get(i).copied().flatten().map(|manual| {
                    let start = i128::from(manual.start.0);
                    self.wish(&mut arith, i, start, i128::from(manual.len.0))
                })
            })
            .collect();
        self.place(&mut arith, &wishes)
            .into_iter()
            .map(|(start, len)| Placement {
                start: to_u64(start),
                len: to_u64(len),
            })
            .collect()
    }

    fn wish<A: Arith>(
        &self,
        arith: &mut A,
        i: usize,
        start: A::Value,
        len: A::Value,
    ) -> Wish<A::Value> {
        let note = &self.notes[i];
        let desired_len = if note.stretchable {
            arith.max(len, A::constant(i128::from(note.min_len)))
        } else {
            A::constant(self.src_len(i))
        };
        Wish { start, desired_len }
    }

    fn src_start(&self, i: usize) -> i128 {
        i128::from(self.notes[i].src.start.0)
    }

    fn src_len(&self, i: usize) -> i128 {
        let src = self.notes[i].src;
        i128::from(src.end.0.saturating_sub(src.start.0))
    }

    /// 音符 `i` の前の間 (`i == notes.len()` は終わりの間) が長さを変えないとき、その長さ。
    /// くっついていれば `Some(0)`、短い間ならもとの長さ、ほかは `None`。 曲の頭と終わりは、0 フレームの
    /// ときだけ `Some(0)`。
    fn coupled(&self, i: usize) -> Option<i128> {
        let gap = &self.gaps[i];
        gap.keeps_len().then_some(i128::from(gap.len))
    }

    /// 次が、くっついているか短い間を挟む、手で決めていない伸ばせない音符か、終わりの間が 0 フレームの
    /// 最後の音符か。 終わりが動かない音符で、手順 4 の例外を当てる。
    fn has_fixed_end<V>(&self, i: usize, wishes: &[Option<Wish<V>>]) -> bool {
        let count = self.notes.len();
        if i + 1 == count {
            self.coupled(count).is_some()
        } else {
            self.coupled(i + 1).is_some()
                && wishes[i + 1].is_none()
                && !self.notes[i + 1].stretchable
        }
    }

    /// 音符ごとの (開始位置, 長さ)。 条件を満たす解がなければ、もとの配置。
    fn place<A: Arith>(
        &self,
        arith: &mut A,
        wishes: &[Option<Wish<A::Value>>],
    ) -> Vec<(A::Value, A::Value)> {
        if self.notes.is_empty() {
            return Vec::new();
        }
        self.try_place(arith, wishes).unwrap_or_else(|| {
            (0..self.notes.len())
                .map(|i| (A::constant(self.src_start(i)), A::constant(self.src_len(i))))
                .collect()
        })
    }

    fn build_chain<A: Arith>(
        &self,
        arith: &mut A,
        wishes: &[Option<Wish<A::Value>>],
    ) -> Chain<A::Value> {
        let count = self.notes.len();
        let total = A::constant(i128::from(self.source_len));
        // 鎖の無限大の代わり。 どの位置も [0, N] に収まるので、N 以上の差は制約にならない。
        let big = total;
        let zero = A::constant(0);
        let vars = 2 * count;
        let mut chain = Chain {
            base: vec![
                Interval {
                    lo: zero,
                    hi: total
                };
                vars
            ],
            step: vec![Interval { lo: zero, hi: big }; vars],
        };
        for (i, note) in self.notes.iter().enumerate() {
            let src_len = A::constant(self.src_len(i));
            let min_len = A::constant(i128::from(note.min_len));
            let next_coupled_manual =
                i + 1 < count && self.coupled(i + 1).is_some() && wishes[i + 1].is_some();
            // 音符の長さの範囲。
            chain.step[end_var(i)] = match wishes[i] {
                _ if !note.stretchable => Interval::fixed(src_len),
                None => Interval {
                    lo: min_len,
                    hi: big,
                },
                Some(_) if next_coupled_manual => Interval {
                    lo: min_len,
                    hi: big,
                },
                Some(wish) if i + 1 < count && self.coupled(i + 1).is_none() => Interval {
                    lo: min_len,
                    hi: wish.desired_len,
                },
                // 次がくっついているか短い間を挟む手で決めていない音符、または曲の終わり:
                // もとと希望の間。
                Some(wish) => Interval {
                    lo: arith.min(src_len, wish.desired_len),
                    hi: arith.max(src_len, wish.desired_len),
                },
            };
            // 前の間。
            if i > 0 {
                chain.step[start_var(i)] = match self.coupled(i) {
                    Some(len) => Interval::fixed(A::constant(len)),
                    None => Interval {
                        lo: A::constant(i128::from(self.gaps[i].limit_len)),
                        hi: big,
                    },
                };
            }
            // 動かない開始位置: 手で決めていない音符は、手で決めた音符のすぐ後ろに、くっついているか
            // 短い間を挟んで続く伸ばせるものだけが動く。
            let follows_manual = i > 0 && self.coupled(i).is_some() && wishes[i - 1].is_some();
            if wishes[i].is_none() && !(follows_manual && note.stretchable) {
                chain.base[start_var(i)] = Interval::fixed(A::constant(self.src_start(i)));
            }
            // 手で決めていない音符の終わりは、もとの位置より後ろへ動かない (次が、くっついているか
            // 短い間を挟む手で決めた音符のときを除く)。
            if wishes[i].is_none() && !next_coupled_manual {
                let cap = A::constant(i128::from(note.src.end.0));
                chain.base[end_var(i)].hi = arith.min(chain.base[end_var(i)].hi, cap);
            }
        }
        // 曲の頭と終わり。
        let head_limit = A::constant(i128::from(self.gaps[0].limit_len));
        chain.base[0].lo = arith.max(chain.base[0].lo, head_limit);
        if self.coupled(0).is_some() {
            chain.base[0].hi = zero;
        }
        let last = end_var(count - 1);
        let tail_end = A::sub(total, A::constant(i128::from(self.gaps[count].limit_len)));
        chain.base[last].hi = arith.min(chain.base[last].hi, tail_end);
        if self.coupled(count).is_some() {
            chain.base[last].lo = total;
        }
        chain
    }

    /// 手順 1〜4。 音符は 1 つ以上。 条件を満たす解がなければ `None`。
    fn try_place<A: Arith>(
        &self,
        arith: &mut A,
        wishes: &[Option<Wish<A::Value>>],
    ) -> Option<Vec<(A::Value, A::Value)>> {
        let count = self.notes.len();
        let chain = self.build_chain(arith, wishes);
        let vars = 2 * count;
        // 変数とその後ろの条件だけから決まる範囲。 値は前から順に決めるので、まだ決めていない変数では
        // 変わらない。
        let mut suffix = chain.base.clone();
        for n in (1..vars).rev() {
            suffix[n - 1] = before(arith, suffix[n - 1], suffix[n], chain.step[n]);
        }
        // 手順 1 の範囲の中の、`manual` の開始位置に最も近い値。 D の希望の位置。
        let mut hoped: Vec<Option<A::Value>> = vec![None; count];
        let mut range = suffix[0];
        for n in 0..vars {
            if n > 0 {
                range = after(arith, suffix[n], range, chain.step[n]);
            }
            if is_empty(arith, range) {
                return None;
            }
            if n == start_var(n / 2)
                && let Some(wish) = wishes[n / 2]
            {
                hoped[n / 2] = Some(arith.clamp(wish.start, range.lo, range.hi));
            }
        }
        // 変数とその手前の条件だけから決まる範囲 (決めた値を含む)。 前から順に求める。
        let mut prefix = chain.base.clone();
        for i in 0..count {
            let (start_var, end_var) = (start_var(i), end_var(i));
            if start_var > 0 {
                prefix[start_var] = after(
                    arith,
                    prefix[start_var],
                    prefix[start_var - 1],
                    chain.step[start_var],
                );
            }
            let open_start = prefix[start_var];
            let open_end = after(arith, chain.base[end_var], open_start, chain.step[end_var]);
            let Some(wish) = wishes[i] else {
                prefix[end_var] = open_end;
                continue;
            };
            let start_range = intersect(arith, open_start, suffix[start_var]);
            let fixed_end = self.has_fixed_end(i, wishes);
            let start = if fixed_end {
                let end_range = intersect(arith, open_end, suffix[end_var]);
                self.start_for_fixed_end(arith, i, wish, open_start.lo, start_range, end_range.lo)
            } else {
                arith.clamp(wish.start, start_range.lo, start_range.hi)
            };
            prefix[start_var] = Interval::fixed(start);
            prefix[end_var] = after(
                arith,
                chain.base[end_var],
                prefix[start_var],
                chain.step[end_var],
            );
            // 次が、くっついているか短い間を挟む手で決めていない音符 (C) なら、長さをここで決める。
            let next_coupled_auto =
                i + 1 < count && self.coupled(i + 1).is_some() && wishes[i + 1].is_none();
            if next_coupled_auto && !fixed_end {
                // 終わりの範囲。
                let own = intersect(arith, prefix[end_var], suffix[end_var]);
                // 次の手で決めた音符 D と、その希望の位置。
                let next_manual = (i + 1..count).find_map(|j| hoped[j].map(|at| (j, at)));
                let desired_end = A::add(start, wish.desired_len);
                // 希望の長さから始め、D が希望の位置に置けないなら、もとの長さへ近づける (手順 3)。
                let end = match next_manual {
                    None => arith.clamp(desired_end, own.lo, own.hi),
                    Some((j, at)) => {
                        match end_range_with_start_at(
                            arith,
                            &chain,
                            &suffix,
                            prefix[end_var],
                            (i, j),
                            at,
                        ) {
                            // D が希望の位置に置ける範囲で、希望の長さに最も近く。
                            Some(range) => arith.clamp(desired_end, range.lo, range.hi),
                            // D が希望の位置に置けない: もとの長さまで戻し、D は後ろへ送られる。
                            None => own.lo,
                        }
                    }
                };
                prefix[end_var] = Interval::fixed(end);
            }
        }
        // 後ろで決めた値を手前へ伝えて、すべての変数の範囲にする。
        for n in (1..vars).rev() {
            prefix[n - 1] = before(arith, prefix[n - 1], prefix[n], chain.step[n]);
        }
        if prefix.iter().any(|&range| is_empty(arith, range)) {
            return None;
        }
        let total = A::constant(i128::from(self.source_len));
        let mut placements = Vec::with_capacity(count);
        let mut cursor = A::constant(0);
        for (i, wish) in wishes.iter().enumerate().take(count) {
            let start = prefix[start_var(i)].lo;
            let range = prefix[end_var(i)];
            let end = match wish {
                Some(wish) => arith.clamp(A::add(start, wish.desired_len), range.lo, range.hi),
                None => range.hi,
            };
            if arith.lt(start, cursor) || arith.lt(end, start) || arith.lt(total, end) {
                return None;
            }
            cursor = end;
            placements.push((start, A::sub(end, start)));
        }
        Some(placements)
    }

    /// 終わりが動かない音符の開始位置 (手順 4)。 `forward_lo` は前の音符との条件だけを含む下限。
    fn start_for_fixed_end<A: Arith>(
        &self,
        arith: &mut A,
        i: usize,
        wish: Wish<A::Value>,
        forward_lo: A::Value,
        start_range: Interval<A::Value>,
        fixed_end: A::Value,
    ) -> A::Value {
        // `manual` の開始位置を、前の音符との条件だけに収めた位置。
        let candidate = arith.max(wish.start, forward_lo);
        let len = A::sub(fixed_end, candidate);
        let src_len = A::constant(self.src_len(i));
        let between_min = arith.min(src_len, wish.desired_len);
        let between_max = arith.max(src_len, wish.desired_len);
        if arith.le(start_range.lo, candidate)
            && arith.le(candidate, start_range.hi)
            && arith.le(between_min, len)
            && arith.le(len, between_max)
        {
            candidate
        } else {
            let src_start = A::constant(self.src_start(i));
            arith.clamp(src_start, start_range.lo, start_range.hi)
        }
    }
}

/// 音符 `j` の開始を `at` に決めたときに、手前の音符 `i` の終わりが取れる範囲。 置けなければ `None`。
/// `open_end` は、手前の条件から決まる音符 `i` の終わりの範囲。 鎖は書き換えない。
fn end_range_with_start_at<A: Arith>(
    arith: &mut A,
    chain: &Chain<A::Value>,
    suffix: &[Interval<A::Value>],
    open_end: Interval<A::Value>,
    (i, j): (usize, usize),
    at: A::Value,
) -> Option<Interval<A::Value>> {
    let (from, to) = (end_var(i), start_var(j));
    if !arith.le(suffix[to].lo, at) || !arith.le(at, suffix[to].hi) {
        return None;
    }
    let mut range = Interval::fixed(at);
    for n in (from + 1..=to).rev() {
        let own = if n - 1 == from {
            open_end
        } else {
            chain.base[n - 1]
        };
        range = before(arith, own, range, chain.step[n]);
        if is_empty(arith, range) {
            return None;
        }
    }
    Some(range)
}

fn to_u64(value: i128) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::super::full_propagation::resolve_placements_full;
    use super::super::layout::layout_track;
    use super::super::params::{TimeMapParams, lengths};
    use super::super::resolve_time_map;
    use super::*;
    use crate::{AnalysisFrames, FrameClass, FrameCount, TrackFrame};

    /// (開始位置, 長さ, 開始位置の印, 長さの印)。
    type Out = (u64, u64, bool, bool);

    fn run_with(frames: &AnalysisFrames, notes: &[Note], n: u64) -> Vec<Out> {
        solve_with(frames, notes, n, &TimeMapParams::default())
    }

    fn solve_with(
        frames: &AnalysisFrames,
        notes: &[Note],
        n: u64,
        params: &TimeMapParams,
    ) -> Vec<Out> {
        let refs: Vec<&Note> = notes.iter().collect();
        let lengths = lengths(params, SAMPLE_RATE);
        let layout = layout_track(&refs, frames, n, &lengths);
        let placements = resolve_placements(&refs, &layout, n);
        refs.iter()
            .zip(&placements)
            .map(|(note, placement)| {
                (
                    placement.start,
                    placement.len,
                    placement.start_differs(note),
                    placement.len_differs(note),
                )
            })
            .collect()
    }

    /// 音符の中が `Voiced`、間が `Silence` の標準のフレームで解決する。
    fn run(spec: &[NoteSpec], n: u64) -> Vec<Out> {
        run_params(spec, n, &TimeMapParams::default())
    }

    /// `run` と同じで、数値の組を受ける。
    fn run_params(spec: &[NoteSpec], n: u64, params: &TimeMapParams) -> Vec<Out> {
        let ranges: Vec<(u64, u64)> = spec.iter().map(|&(start, end, _)| (start, end)).collect();
        solve_with(&standard_frames(&ranges, n), &build_notes(spec), n, params)
    }

    /// 手で決めていない音符 (開始, 終わり)。
    fn auto(start: u64, end: u64) -> NoteSpec {
        (start, end, None)
    }

    /// 手で決めた音符 (開始, 終わり, manual の開始, manual の長さ)。
    fn manual(start: u64, end: u64, manual_start: i64, manual_len: u64) -> NoteSpec {
        (start, end, Some((manual_start, manual_len)))
    }

    /// T1 の A・B・C・E。 B の `manual` だけ変える。
    fn glued_scene(b_manual: (i64, u64)) -> Vec<NoteSpec> {
        vec![
            auto(1000, 1300),
            manual(1300, 1600, b_manual.0, b_manual.1),
            auto(1600, 1900),
            auto(2500, 2800),
        ]
    }

    #[test]
    fn glued_neighbors_absorb_the_move() {
        assert_eq!(
            run(&glued_scene((1400, 300)), 3000),
            vec![
                (1000, 400, false, false),
                (1400, 300, false, false),
                (1700, 200, false, false),
                (2500, 300, false, false),
            ]
        );
        assert_eq!(
            run(&glued_scene((1200, 300)), 3000),
            vec![
                (1000, 200, false, false),
                (1200, 300, false, false),
                (1500, 400, false, false),
                (2500, 300, false, false),
            ]
        );
    }

    #[test]
    fn one_frame_gap_does_not_shrink() {
        // 上限 0 (短い間なし) では、1 フレームの間も短い間より長い間の規則に従う。 既定の上限では
        // `short_gaps_keep_their_length_when_the_middle_note_moves` のとおりになる。
        let params = TimeMapParams {
            short_gap_max_ms: 0,
            ..TimeMapParams::default()
        };
        let scene = |b_manual: (i64, u64)| {
            vec![
                auto(1000, 1299),
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1600, 1900),
            ]
        };
        assert_eq!(
            run_params(&scene((1200, 300)), 3000, &params),
            vec![
                (1000, 199, false, false),
                (1200, 300, false, false),
                (1500, 400, false, false),
            ]
        );
        assert_eq!(
            run_params(&scene((1400, 300)), 3000, &params),
            vec![
                (1000, 299, false, false),
                (1400, 300, false, false),
                (1700, 200, false, false),
            ]
        );
    }

    /// T2・T3 の A [1000,1300)、B [1400,1700)、C [1800,2100) (間 100、G 10)。
    fn gap_scene(b_manual: (i64, u64)) -> Vec<NoteSpec> {
        vec![
            auto(1000, 1300),
            manual(1400, 1700, b_manual.0, b_manual.1),
            auto(1800, 2100),
        ]
    }

    #[test]
    fn gaps_absorb_first() {
        let c = (1800, 300, false, false);
        assert_eq!(
            run(&gap_scene((1490, 300)), 3000),
            vec![(1000, 300, false, false), (1490, 300, false, false), c]
        );
        assert_eq!(
            run(&gap_scene((1491, 300)), 3000),
            vec![(1000, 300, false, false), (1491, 299, false, true), c]
        );
        assert_eq!(
            run(&gap_scene((1310, 300)), 3000),
            vec![(1000, 300, false, false), (1310, 300, false, false), c]
        );
        assert_eq!(
            run(&gap_scene((1309, 300)), 3000),
            vec![(1000, 299, false, false), (1309, 300, false, false), c]
        );
    }

    #[test]
    fn stops_at_min_len() {
        let c = (1800, 300, false, false);
        let a = (1000, 300, false, false);
        assert_eq!(
            run(&gap_scene((1690, 300)), 3000),
            vec![a, (1690, 100, false, true), c]
        );
        assert_eq!(
            run(&gap_scene((1691, 300)), 3000),
            vec![a, (1690, 100, true, true), c]
        );
        assert_eq!(
            run(&gap_scene((1110, 300)), 3000),
            vec![(1000, 100, false, false), (1110, 300, false, false), c]
        );
        assert_eq!(
            run(&gap_scene((1109, 300)), 3000),
            vec![(1000, 100, false, false), (1110, 300, true, false), c]
        );
    }

    #[test]
    fn changing_len_moves_the_glued_next() {
        let e = (2500, 300, false, false);
        let a = (1000, 300, false, false);
        assert_eq!(
            run(&glued_scene((1300, 400)), 3000),
            vec![a, (1300, 400, false, false), (1700, 200, false, false), e]
        );
        assert_eq!(
            run(&glued_scene((1300, 500)), 3000),
            vec![a, (1300, 500, false, false), (1800, 100, false, false), e]
        );
        assert_eq!(
            run(&glued_scene((1300, 501)), 3000),
            vec![a, (1300, 500, false, true), (1800, 100, false, false), e]
        );
        assert_eq!(
            run(&glued_scene((1300, 200)), 3000),
            vec![a, (1300, 200, false, false), (1500, 400, false, false), e]
        );
        // B と C の間が 100 (C [1700,2000))。 間は G (10) まで縮み、それでも足りなければ B が縮む。
        let with_gap = |b_manual: (i64, u64)| {
            vec![
                auto(1000, 1300),
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1700, 2000),
            ]
        };
        let c = (1700, 300, false, false);
        assert_eq!(
            run(&with_gap((1300, 390)), 3000),
            vec![a, (1300, 390, false, false), c]
        );
        assert_eq!(
            run(&with_gap((1300, 391)), 3000),
            vec![a, (1300, 390, false, true), c]
        );
        assert_eq!(
            run(&with_gap((1300, 200)), 3000),
            vec![a, (1300, 200, false, false), c]
        );
    }

    #[test]
    fn manual_neighbors() {
        let scene = |a_manual: (i64, u64), b_manual: (i64, u64)| {
            vec![
                manual(1000, 1300, a_manual.0, a_manual.1),
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1600, 1900),
            ]
        };
        assert_eq!(
            run(&scene((1000, 300), (1250, 300)), 3000),
            vec![
                (1000, 250, false, true),
                (1250, 300, false, false),
                (1550, 350, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1000, 300), (1100, 300)), 3000),
            vec![
                (1000, 100, false, true),
                (1100, 300, false, false),
                (1400, 500, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1000, 300), (1099, 300)), 3000),
            vec![
                (1000, 100, false, true),
                (1100, 300, true, false),
                (1400, 500, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1000, 300), (1350, 300)), 3000),
            vec![
                (1000, 350, false, true),
                (1350, 300, false, false),
                (1650, 250, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1100, 300), (1400, 300)), 3000),
            vec![
                (1100, 300, false, false),
                (1400, 300, false, false),
                (1700, 200, false, false),
            ]
        );
    }

    #[test]
    fn gap_between_manual_notes_extends_and_keeps_when_moved_together() {
        // 手で決めた A [1000,1300) と B [1400,1700) の間が 100。 B を離すと間が延び、A は変わらない。
        let scene = |a_manual: (i64, u64), b_manual: (i64, u64)| {
            vec![
                manual(1000, 1300, a_manual.0, a_manual.1),
                manual(1400, 1700, b_manual.0, b_manual.1),
            ]
        };
        assert_eq!(
            run(&scene((1000, 300), (1500, 300)), 3000),
            vec![(1000, 300, false, false), (1500, 300, false, false)]
        );
        // 同じ量 (+50) 動かすと、間は 100 のまま。
        assert_eq!(
            run(&scene((1050, 300), (1450, 300)), 3000),
            vec![(1050, 300, false, false), (1450, 300, false, false)]
        );
    }

    #[test]
    fn manual_next_is_sent_back_when_the_glued_middle_is_at_its_min() {
        // 例 1 の B [1000,1300)・C [1300,1600)・D [1600,1900)。 B は (1150,300)。 C は最短 100 で
        // [1450,1550) になり、D の開始は 1550 (希望が 1550 ならそのまま、1549 なら 1550 へ送られる)。
        let scene = |d_start: i64| {
            vec![
                manual(1000, 1300, 1150, 300),
                auto(1300, 1600),
                manual(1600, 1900, d_start, 300),
            ]
        };
        assert_eq!(
            run(&scene(1550), 3000),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1550, 300, false, false),
            ]
        );
        assert_eq!(
            run(&scene(1549), 3000),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1550, 300, true, false),
            ]
        );
    }

    /// 曲の頭の間 [0,1300)、手で決めた B [1300,1600)、くっついた C [1600, 1600 + c_len)。
    fn short_scene(c_len: u64, b_manual: (i64, u64)) -> Vec<Out> {
        run(
            &[
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1600, 1600 + c_len),
            ],
            3000,
        )
    }

    #[test]
    fn short_neighbors() {
        // C が 50 以下 (出だしだけ) なら伸ばせず、B は動かない。
        assert_eq!(
            short_scene(50, (1299, 300)),
            vec![(1300, 300, true, false), (1600, 50, false, false)]
        );
        assert_eq!(
            short_scene(50, (1301, 300)),
            vec![(1300, 300, true, false), (1600, 50, false, false)]
        );
        // 51: 伸ばし部分が 1 フレームできるが、最短の長さがもとの長さと同じなので縮められない。
        assert_eq!(
            short_scene(51, (1301, 300)),
            vec![(1300, 300, true, false), (1600, 51, false, false)]
        );
        assert_eq!(
            short_scene(51, (1299, 300)),
            vec![(1299, 300, false, false), (1599, 52, false, false)]
        );
        // 101: 最短の長さが 100 なので、1 フレームだけ縮められる。
        assert_eq!(
            short_scene(101, (1301, 300)),
            vec![(1301, 300, false, false), (1601, 100, false, false)]
        );
        assert_eq!(
            short_scene(101, (1302, 300)),
            vec![(1301, 300, true, false), (1601, 100, false, false)]
        );
        for c_len in [99, 100] {
            assert_eq!(
                short_scene(c_len, (1301, 300)),
                vec![(1300, 300, true, false), (1600, c_len, false, false)],
                "C の長さ {c_len}"
            );
        }
    }

    #[test]
    fn track_ends_do_not_move() {
        // 曲の頭の間 [0,1000) (G 5)。
        let head = |manual_start: i64| run(&[manual(1000, 1300, manual_start, 300)], 3000);
        assert_eq!(head(5), vec![(5, 300, false, false)]);
        assert_eq!(head(4), vec![(5, 300, true, false)]);
        // 終わりの間 (G 10)。
        let tail = |manual_start: i64, manual_len: u64| {
            run(&[manual(1600, 1900, manual_start, manual_len)], 3000)
        };
        assert_eq!(tail(2690, 300), vec![(2690, 300, false, false)]);
        assert_eq!(tail(2691, 300), vec![(2690, 300, true, false)]);
        assert_eq!(tail(1600, 200), vec![(1600, 200, false, false)]);
        // 終わりの間が 0 フレーム: 音符の終わりは動かない。
        assert_eq!(
            run(&[manual(1600, 1900, 1650, 300)], 1900),
            vec![(1600, 300, true, false)]
        );
        // 曲の頭の間が 0 フレーム: 最初の音符の開始は動かない。
        assert_eq!(
            run(&[manual(0, 300, 10, 300)], 3000),
            vec![(0, 300, true, false)]
        );
        // 曲の頭の間が 1 フレーム: G は 1。
        assert_eq!(
            run(&[manual(1, 301, 0, 300)], 3000),
            vec![(1, 300, true, false)]
        );
        assert_eq!(
            run(&[manual(1, 301, 50, 300)], 3000),
            vec![(50, 300, false, false)]
        );
    }

    /// T9 の B [1000,1300)、C [1300,1600)、D [1600,1900)。 曲の頭の間 [0,1000)、N = 3000。
    fn overlap_scene(
        b_manual: (i64, u64),
        d_manual: Option<(i64, u64)>,
        d_range: (u64, u64),
    ) -> Vec<NoteSpec> {
        vec![
            manual(1000, 1300, b_manual.0, b_manual.1),
            auto(1300, 1600),
            (d_range.0, d_range.1, d_manual),
        ]
    }

    #[test]
    fn limits_overlap_in_order() {
        // 例 1: C が最短になるので D が送られる。
        assert_eq!(
            run(
                &overlap_scene((1150, 300), Some((1500, 300)), (1600, 1900)),
                3000
            ),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1550, 300, true, false),
            ]
        );
        // 例 1 の B を長くしても、もとの長さまで戻した上で D が送られる (B が縮む分は D の希望に足りない)。
        assert_eq!(
            run(
                &overlap_scene((1150, 500), Some((1500, 300)), (1600, 1900)),
                3000
            ),
            vec![
                (1150, 300, false, true),
                (1450, 100, false, false),
                (1550, 300, true, false),
            ]
        );
        // 例 2: B の長さがもとの長さへ戻る。
        assert_eq!(
            run(
                &overlap_scene((1000, 500), Some((1550, 300)), (1600, 1900)),
                3000
            ),
            vec![
                (1000, 450, false, true),
                (1450, 100, false, false),
                (1550, 300, false, false),
            ]
        );
        // D が手で決めていない: D は動かないので B の開始が止まる。
        assert_eq!(
            run(&overlap_scene((1250, 300), None, (1600, 1900)), 3000),
            vec![
                (1200, 300, true, false),
                (1500, 100, false, false),
                (1600, 300, false, false),
            ]
        );
        assert_eq!(
            run(&overlap_scene((1000, 600), None, (1600, 1900)), 3000),
            vec![
                (1000, 500, false, true),
                (1500, 100, false, false),
                (1600, 300, false, false),
            ]
        );
        // C と D の間が 100 (D [1700,2000))。 間が G (10) まで縮み、D が送られる。
        assert_eq!(
            run(
                &overlap_scene((1150, 300), Some((1500, 300)), (1700, 2000)),
                3000
            ),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1560, 300, true, false),
            ]
        );
    }

    #[test]
    fn limits_overlap_with_an_unstretchable_middle_note() {
        // 例 3: C の出だしより後ろ [1350,1600) が全部 Unvoiced で、伸ばせない (最短 300)。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (350, FrameClass::Voiced, -10.0),
                (250, FrameClass::Unvoiced, -30.0),
                (300, FrameClass::Voiced, -10.0),
                (1100, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let notes = build_notes(&overlap_scene((990, 305), None, (1600, 1900)));
        assert_eq!(
            run_with(&frames, &notes, 3000),
            vec![
                (1000, 300, true, true),
                (1300, 300, false, false),
                (1600, 300, false, false),
            ]
        );
    }

    #[test]
    fn same_move_keeps_boundaries() {
        assert_eq!(
            run(
                &[
                    manual(1000, 1300, 1100, 300),
                    manual(1300, 1600, 1400, 300),
                    manual(1600, 1900, 1700, 300),
                ],
                3000
            ),
            vec![
                (1100, 300, false, false),
                (1400, 300, false, false),
                (1700, 300, false, false),
            ]
        );
    }

    #[test]
    fn extreme_manual_values_stay_inside_the_track() {
        let extremes: [(i64, u64); 6] = [
            (i64::MIN, 0),
            (i64::MIN, u64::MAX),
            (i64::MAX, 0),
            (i64::MAX, u64::MAX),
            (-1, 1),
            (3001, u64::MAX),
        ];
        for &(start, len) in &extremes {
            let out = run(
                &[
                    auto(1000, 1300),
                    manual(1300, 1600, start, len),
                    auto(1600, 1900),
                    manual(2000, 2300, start, len),
                ],
                3000,
            );
            assert_eq!(out.len(), 4, "manual ({start}, {len})");
            let mut cursor = 0;
            for &(placed_start, placed_len, _, _) in &out {
                assert!(placed_start >= cursor, "manual ({start}, {len}): {out:?}");
                cursor = placed_start + placed_len;
            }
            assert!(cursor <= 3000, "manual ({start}, {len}): {out:?}");
        }
    }

    #[test]
    fn extreme_manual_start_after_a_glued_auto_note_stops_at_its_min_len() {
        // A [1000,1300) (手で決めていない) の後ろにくっついた B [1300,1600) の `manual` が (i64::MIN, 0)。
        // A の最短の長さは出だし 50 + 残す母音 50 = 100 なので、B の開始は 1000 + 100 = 1100 で止まる。
        // 長さ 0 は B の最短の長さ 100 に直され、終わりの間は G (10) 以上なので縮まない。
        // どちらも `manual` と違うので、印は両方真になる。
        assert_eq!(
            run(&[auto(1000, 1300), manual(1300, 1600, i64::MIN, 0)], 3000),
            vec![(1000, 100, false, false), (1100, 100, true, true)]
        );
    }

    #[test]
    fn empty_input_and_overlapping_notes_do_not_panic() {
        assert!(run(&[], 3000).is_empty());
        assert_eq!(run(&[manual(10, 20, 5, 5)], 0).len(), 1);
        let overlapping = run(&[manual(100, 300, 150, 100), manual(200, 400, 0, 50)], 1000);
        assert_eq!(overlapping.len(), 2);
    }

    /// A [1000,1300)、B [1300+g,1600+g)、C [1600+2g,1900+2g) (間はどちらも g)。 B だけ手で決める。
    fn evenly_gapped(g: u64, b_manual: (i64, u64)) -> Vec<NoteSpec> {
        vec![
            auto(1000, 1300),
            manual(1300 + g, 1600 + g, b_manual.0, b_manual.1),
            auto(1600 + 2 * g, 1900 + 2 * g),
        ]
    }

    #[test]
    fn short_gaps_keep_their_length_when_the_middle_note_moves() {
        /// (間, B の `manual`, [A, B, C] の結果)。
        type Case = (u64, (i64, u64), [Out; 3]);
        let cases: [Case; 6] = [
            (
                1,
                (1401, 300),
                [
                    (1000, 400, false, false),
                    (1401, 300, false, false),
                    (1702, 200, false, false),
                ],
            ),
            (
                10,
                (1410, 300),
                [
                    (1000, 400, false, false),
                    (1410, 300, false, false),
                    (1720, 200, false, false),
                ],
            ),
            (
                1,
                (1201, 300),
                [
                    (1000, 200, false, false),
                    (1201, 300, false, false),
                    (1502, 400, false, false),
                ],
            ),
            (
                10,
                (1210, 300),
                [
                    (1000, 200, false, false),
                    (1210, 300, false, false),
                    (1520, 400, false, false),
                ],
            ),
            // 11 は短い間より長い間。 間が先に縮み (G は 10)、C は動かない。
            (
                11,
                (1411, 300),
                [
                    (1000, 300, false, false),
                    (1411, 201, false, true),
                    (1622, 300, false, false),
                ],
            ),
            (
                11,
                (1211, 300),
                [
                    (1000, 201, false, false),
                    (1211, 300, false, false),
                    (1622, 300, false, false),
                ],
            ),
        ];
        for (g, b_manual, expected) in cases {
            assert_eq!(
                run(&evenly_gapped(g, b_manual), 3000),
                expected.to_vec(),
                "間 {g}、B {b_manual:?}"
            );
        }
    }

    #[test]
    fn a_short_gap_on_one_side_only_couples_that_side() {
        let a = (1000, 300, false, false);
        // 前の間は長く、後ろの間 g だけ変える。 B を前へ動かす。
        let behind = |g: u64| {
            run(
                &[
                    auto(1000, 1300),
                    manual(1500, 1800, 1420, 300),
                    auto(1800 + g, 2100 + g),
                ],
                3000,
            )
        };
        let b = (1420, 300, false, false);
        assert_eq!(behind(5), vec![a, b, (1725, 380, false, false)]);
        assert_eq!(behind(10), vec![a, b, (1730, 380, false, false)]);
        assert_eq!(behind(11), vec![a, b, (1811, 300, false, false)]);
        // 前の間 g だけ変え、後ろの間は長い。 B を後ろへ 40 動かす。
        let front = |g: u64, b_start: i64| {
            run(
                &[
                    auto(1000, 1300),
                    manual(1300 + g, 1600 + g, b_start, 300),
                    auto(1700 + g, 2000 + g),
                ],
                3000,
            )
        };
        let longer_a = (1000, 340, false, false);
        assert_eq!(
            front(5, 1345),
            vec![
                longer_a,
                (1345, 300, false, false),
                (1705, 300, false, false)
            ]
        );
        assert_eq!(
            front(10, 1350),
            vec![
                longer_a,
                (1350, 300, false, false),
                (1710, 300, false, false)
            ]
        );
        assert_eq!(
            front(11, 1351),
            vec![a, (1351, 300, false, false), (1711, 300, false, false)]
        );
    }

    #[test]
    fn changing_len_moves_the_note_after_a_short_gap() {
        let a = (1000, 300, false, false);
        // 間 10: B [1310,1610)、C [1620,1920)。
        let at_10 = |b_manual: (i64, u64)| run(&evenly_gapped(10, b_manual), 3000);
        assert_eq!(
            at_10((1310, 400)),
            vec![a, (1310, 400, false, false), (1720, 200, false, false)]
        );
        assert_eq!(
            at_10((1310, 500)),
            vec![a, (1310, 500, false, false), (1820, 100, false, false)]
        );
        // C が最短の 100 なので、B は 500 で止まる。
        assert_eq!(
            at_10((1310, 501)),
            vec![a, (1310, 500, false, true), (1820, 100, false, false)]
        );
        assert_eq!(
            at_10((1310, 200)),
            vec![a, (1310, 200, false, false), (1520, 400, false, false)]
        );
        assert_eq!(
            run(&evenly_gapped(1, (1301, 400)), 3000),
            vec![a, (1301, 400, false, false), (1702, 200, false, false)]
        );
    }

    #[test]
    fn manual_neighbors_across_a_short_gap() {
        // A [1000,1300)・B [1310,1610) は手で決め、C [1620,1920) は手で決めていない。 間はどれも 10。
        let scene = |b_start: i64| {
            run(
                &[
                    manual(1000, 1300, 1000, 300),
                    manual(1310, 1610, b_start, 300),
                    auto(1620, 1920),
                ],
                3000,
            )
        };
        assert_eq!(
            scene(1260),
            vec![
                (1000, 250, false, true),
                (1260, 300, false, false),
                (1570, 350, false, false),
            ]
        );
        assert_eq!(
            scene(1360),
            vec![
                (1000, 350, false, true),
                (1360, 300, false, false),
                (1670, 250, false, false),
            ]
        );
        assert_eq!(
            scene(1110),
            vec![
                (1000, 100, false, true),
                (1110, 300, false, false),
                (1420, 500, false, false),
            ]
        );
        // A の最短の長さ 100 より手前へは動かせない。
        assert_eq!(
            scene(1109),
            vec![
                (1000, 100, false, true),
                (1110, 300, true, false),
                (1420, 500, false, false),
            ]
        );
    }

    #[test]
    fn an_unstretchable_manual_note_moves_together_across_a_short_gap() {
        // A [1000,1050) は伸ばせない。 B [1060,1360)。
        let scene = |a_start: i64| {
            run(
                &[
                    manual(1000, 1050, a_start, 50),
                    manual(1060, 1360, 1110, 300),
                ],
                3000,
            )
        };
        assert_eq!(
            scene(1000),
            vec![(1000, 50, false, false), (1060, 300, true, false)]
        );
        assert_eq!(
            scene(1050),
            vec![(1050, 50, false, false), (1110, 300, false, false)]
        );
        // 長さ 51 の A は伸ばせる。
        assert_eq!(
            run(
                &[manual(1000, 1051, 1000, 51), manual(1061, 1361, 1111, 300),],
                3000
            ),
            vec![(1000, 101, false, true), (1111, 300, false, false)]
        );
    }

    #[test]
    fn an_unstretchable_auto_note_before_a_short_gap_holds_the_start() {
        // A [1000,1050) は伸ばせない。 B [1060,1360) の開始は動かない。
        let a = (1000, 50, false, false);
        let scene = |b_manual: (i64, u64)| {
            run(
                &[auto(1000, 1050), manual(1060, 1360, b_manual.0, b_manual.1)],
                3000,
            )
        };
        assert_eq!(scene((1110, 300)), vec![a, (1060, 300, true, false)]);
        assert_eq!(scene((1010, 300)), vec![a, (1060, 300, true, false)]);
        assert_eq!(scene((1110, 200)), vec![a, (1060, 200, true, false)]);
    }

    #[test]
    fn an_unstretchable_auto_note_after_a_short_gap_holds_the_end() {
        // B [1300,1600)、C [1610,1660) は伸ばせない。
        let c = (1610, 50, false, false);
        let scene = |b_manual: (i64, u64)| {
            run(
                &[manual(1300, 1600, b_manual.0, b_manual.1), auto(1610, 1660)],
                3000,
            )
        };
        assert_eq!(scene((1299, 300)), vec![(1300, 300, true, false), c]);
        assert_eq!(scene((1301, 300)), vec![(1300, 300, true, false), c]);
        assert_eq!(scene((1310, 290)), vec![(1310, 290, false, false), c]);
        assert_eq!(scene((1310, 291)), vec![(1300, 300, true, true), c]);
    }

    #[test]
    fn a_stretchable_note_after_a_short_gap_shrinks_down_to_its_min_len() {
        // B [1300,1600)、C [1610, 1610 + 長さ)。
        let scene = |c_len: u64, b_start: i64| {
            run(
                &[manual(1300, 1600, b_start, 300), auto(1610, 1610 + c_len)],
                3000,
            )
        };
        assert_eq!(
            scene(100, 1301),
            vec![(1300, 300, true, false), (1610, 100, false, false)]
        );
        assert_eq!(
            scene(101, 1301),
            vec![(1301, 300, false, false), (1611, 100, false, false)]
        );
        assert_eq!(
            scene(101, 1302),
            vec![(1301, 300, true, false), (1611, 100, false, false)]
        );
    }

    #[test]
    fn limits_overlap_in_order_across_short_gaps() {
        // B [1000,1300)、C [1310,1610) (手で決めていない)、D [1620,1920)。 間はどちらも 10。
        let scene = |b_manual: (i64, u64), d_manual: Option<(i64, u64)>| {
            run(
                &[
                    manual(1000, 1300, b_manual.0, b_manual.1),
                    auto(1310, 1610),
                    (1620, 1920, d_manual),
                ],
                3000,
            )
        };
        // C が最短になるので D が送られる。
        assert_eq!(
            scene((1150, 300), Some((1520, 300))),
            vec![
                (1150, 300, false, false),
                (1460, 100, false, false),
                (1570, 300, true, false),
            ]
        );
        // B の長さがもとの長さへ戻る。
        assert_eq!(
            scene((1000, 500), Some((1570, 300))),
            vec![
                (1000, 450, false, true),
                (1460, 100, false, false),
                (1570, 300, false, false),
            ]
        );
        // D が手で決めていない: D は動かないので B の開始が止まる。
        assert_eq!(
            scene((1250, 300), None),
            vec![
                (1200, 300, true, false),
                (1510, 100, false, false),
                (1620, 300, false, false),
            ]
        );
        // C が最短にならなければ D へは伝わらない。
        assert_eq!(
            scene((1100, 300), None),
            vec![
                (1100, 300, false, false),
                (1410, 200, false, false),
                (1620, 300, false, false),
            ]
        );
    }

    #[test]
    fn auto_notes_across_a_short_gap_do_not_move() {
        assert_eq!(
            run(
                &[
                    auto(1000, 1300),
                    auto(1310, 1610),
                    manual(2000, 2300, 2100, 300),
                ],
                3000
            ),
            vec![
                (1000, 300, false, false),
                (1310, 300, false, false),
                (2100, 300, false, false),
            ]
        );
    }

    #[test]
    fn head_and_tail_gaps_up_to_the_limit_still_stretch() {
        // 曲の頭の間 10 (上限ちょうど。 G 5)。
        let head = |manual_start: i64| run(&[manual(10, 310, manual_start, 300)], 3000);
        assert_eq!(head(5), vec![(5, 300, false, false)]);
        assert_eq!(head(4), vec![(5, 300, true, false)]);
        assert_eq!(head(100), vec![(100, 300, false, false)]);
        // 終わりの間 10 (上限ちょうど。 G 10 なので縮まない)。 前へ動かすと間が延び、後ろへは動かない。
        let limit = |manual_start: i64| run(&[manual(1600, 1900, manual_start, 300)], 1910);
        assert_eq!(limit(1590), vec![(1590, 300, false, false)]);
        assert_eq!(limit(1601), vec![(1600, 300, true, false)]);
        // 終わりの間 50 (上限より長い間。 G 10)。
        let tail = |manual_start: i64| run(&[manual(1600, 1900, manual_start, 300)], 1950);
        assert_eq!(tail(1640), vec![(1640, 300, false, false)]);
        assert_eq!(tail(1641), vec![(1640, 300, true, false)]);
        // 終わりの間 1 (G 1)。
        let one = |manual_start: i64| run(&[manual(1600, 1900, manual_start, 300)], 1901);
        assert_eq!(one(1590), vec![(1590, 300, false, false)]);
        assert_eq!(one(1601), vec![(1600, 300, true, false)]);
    }

    #[test]
    fn auto_notes_never_report_differences() {
        let out = run(&glued_scene((1400, 300)), 3000);
        assert_eq!(out.len(), 4);
        for index in [0, 2, 3] {
            assert!(!out[index].2 && !out[index].3, "音符 {index}: {out:?}");
        }
    }

    #[test]
    fn fixed_end_keeps_a_start_whose_len_is_between_the_orig_and_the_hoped() {
        // 終わりの間が 0 フレーム (N = 1900)。 動かない終わりまでの長さが、もとと希望の間なら、
        // `manual` の開始位置のまま。
        let at = |manual_start: i64, manual_len: u64| {
            run(&[manual(1600, 1900, manual_start, manual_len)], 1900)
        };
        assert_eq!(at(1650, 250), vec![(1650, 250, false, false)]);
        assert_eq!(at(1640, 260), vec![(1640, 260, false, false)]);
        // 1 フレーム外: もとの開始位置に最も近い位置で、長さは終わりに合わせる。
        assert_eq!(at(1641, 260), vec![(1600, 300, true, true)]);
        assert_eq!(at(1650, 300), vec![(1600, 300, true, false)]);
        // もとより長い希望: 310 まで。
        assert_eq!(at(1590, 310), vec![(1590, 310, false, false)]);
        assert_eq!(at(1589, 310), vec![(1600, 300, true, true)]);
    }

    #[test]
    fn unstretchable_manual_note_moves_rigidly() {
        // B の出だしより後ろが全部 Unvoiced で伸ばせない。 B は長さを変えずに動き、`manual` の長さは使われない。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (50, FrameClass::Voiced, -10.0),
                (250, FrameClass::Unvoiced, -30.0),
                (1700, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let notes = build_notes(&[manual(1000, 1300, 1400, 100)]);
        assert_eq!(
            run_with(&frames, &notes, 3000),
            vec![(1400, 300, false, true)]
        );
    }

    fn input<'a>(
        phrases: &'a [std::sync::Arc<crate::Phrase>],
        frames: Option<&'a AnalysisFrames>,
        source_len: u64,
        params: &'a TimeMapParams,
    ) -> TimeMapInput<'a> {
        TimeMapInput {
            phrases,
            frames,
            source_len: FrameCount(source_len),
            sample_rate: SAMPLE_RATE,
            params,
        }
    }

    fn manuals_of(notes: &[Note]) -> Vec<Option<OutputSpan>> {
        notes.iter().map(|note| note.timing.manual).collect()
    }

    fn span_of(placement: &Placement) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(i64::try_from(placement.start).unwrap_or(i64::MAX)),
            len: FrameCount(placement.len),
        }
    }

    fn without_manual(notes: &[Note]) -> Vec<Note> {
        notes
            .iter()
            .map(|note| {
                let mut note = note.clone();
                note.timing.manual = None;
                note
            })
            .collect()
    }

    /// 音符 1〜12 個の場面。 `manual_mode` が 0 なら手の値なし、1 なら約半分、2 なら全部の音符に手の値がある。
    /// 手の値は、負・巨大・隣と重なる値を混ぜる。 短い (伸ばせない) 音符も混ぜる。
    fn dense_scene(rng: &mut Rng, manual_mode: u64) -> RandomScene {
        let mut notes = Vec::new();
        let mut cursor = if rng.below(3) == 0 { 0 } else { rng.below(300) };
        let count = 1 + rng.below(12);
        for index in 0..count {
            if index > 0 {
                cursor += match rng.below(5) {
                    0 | 1 => 0,
                    2 => 1 + rng.below(10),
                    3 => 11,
                    _ => 11 + rng.below(200),
                };
            }
            let len = if rng.below(4) == 0 {
                1 + rng.below(110)
            } else {
                1 + rng.below(400)
            };
            let has_manual = match manual_mode {
                0 => false,
                1 => rng.below(2) == 0,
                _ => true,
            };
            let manual = has_manual.then(|| {
                let start = match rng.below(12) {
                    0 => i64::MIN,
                    1 => i64::MAX,
                    2 => -(rng.below(5000) as i64),
                    // 隣の音符と重なる値。
                    3 | 4 => cursor as i64 - rng.below(900) as i64,
                    5 => cursor as i64 + rng.below(900) as i64,
                    6 => cursor as i64,
                    _ => cursor as i64 + rng.below(201) as i64 - 100,
                };
                let manual_len = match rng.below(10) {
                    0 => 0,
                    1 => u64::MAX,
                    2 => len,
                    _ => rng.below(700),
                };
                (start, manual_len)
            });
            notes.push((cursor, cursor + len, manual));
            cursor += len;
        }
        let tail = if rng.below(3) == 0 { 0 } else { rng.below(300) };
        let source_len = (cursor + tail).max(1) as usize;
        let mut cells = Vec::with_capacity(source_len);
        while cells.len() < source_len {
            let len = 1 + rng.below(60) as usize;
            let class = match rng.below(5) {
                0..=2 => FrameClass::Voiced,
                3 => FrameClass::Unvoiced,
                _ => FrameClass::Silence,
            };
            let db = -5.0 - rng.below(65) as f32;
            cells.resize((cells.len() + len).min(source_len), (class, db));
        }
        RandomScene { notes, cells }
    }

    #[test]
    fn solve_matches_resolve_time_map() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        let params = TimeMapParams::default();
        for round in 0..1500 {
            let mut scene = random_scene(&mut rng);
            // 4 回に 1 回は、手の値のある音符の値を `src` と同じにする (時間マップは恒等を返す)。
            if round % 4 == 0 {
                for (start, end, manual) in &mut scene.notes {
                    if manual.is_some() {
                        *manual = Some((*start as i64, *end - *start));
                    }
                }
            }
            let n = scene.source_len();
            let analysis = scene.build_frames();
            let notes = build_notes(&scene.notes);
            let phrases = phrases(notes.clone());
            let input = input(&phrases, Some(&analysis), n, &params);
            let map = resolve_time_map(&input);
            let expected: Vec<OutputSpan> = map.notes().iter().map(|note| note.span).collect();
            let solver = PlacementSolver::new(&input);
            assert!(solver.is_some(), "round {round}");
            let solved = solver.map(|solver| solver.solve(&manuals_of(&notes)));
            assert_eq!(solved, Some(expected), "round {round}: {:?}", scene.notes);
        }
    }

    #[test]
    fn joined_notes_match_the_solver_of_the_joined_version() {
        let mut rng = Rng(0x0BAD_5EED_1234_5677);
        let params = TimeMapParams::default();
        let mut joins = 0;
        for round in 0..1500 {
            let mut scene = random_scene(&mut rng);
            // 続く列ができるように、半分の隣どうしをくっつける。
            for i in 1..scene.notes.len() {
                if rng.below(2) == 0 {
                    scene.notes[i].0 = scene.notes[i - 1].1;
                }
            }
            // 5 回に 1 回は、音源を短くする (後ろの音符は音源の長さで切られる)。
            let n = match round % 5 {
                0 => (scene.source_len() * 3 / 4).max(1),
                _ => scene.source_len(),
            };
            let hop = [1, 5][round % 2];
            let runs: Vec<(u64, FrameClass, f32)> = scene
                .cells
                .iter()
                .step_by(hop as usize)
                .map(|&(class, db)| (1, class, db))
                .collect();
            let analysis = frames(&runs, hop);
            let notes = build_notes(&scene.notes);
            let track = phrases(notes.clone());
            let source = input(&track, Some(&analysis), n, &params);
            let solver = PlacementSolver::new(&source).expect("順に並んだ音符");
            for start in 0..notes.len() {
                for end in start + 2..=notes.len() {
                    let joined = solver.join_notes(start..end, &source);
                    let touching =
                        (start + 1..end).all(|i| scene.notes[i - 1].1 == scene.notes[i].0);
                    // 音源の外に出た音符どうしは、切った後で接することがある。
                    let touching_after_cut = (start + 1..end)
                        .all(|i| scene.notes[i - 1].1.min(n) == scene.notes[i].0.min(n));
                    if !touching_after_cut {
                        assert!(joined.is_none(), "round {round} {start}..{end}");
                        continue;
                    }
                    if !touching {
                        continue;
                    }
                    let mut merged = notes.clone();
                    merged[start].src.end = merged[end - 1].src.end;
                    merged.drain(start + 1..end);
                    let track = phrases(merged);
                    let expected =
                        PlacementSolver::new(&input(&track, Some(&analysis), n, &params))
                            .expect("順に並んだ音符");
                    assert!(joined.is_some(), "round {round} {start}..{end}");
                    let Some(joined) = joined else { continue };
                    assert_eq!(
                        (joined.notes(), joined.gaps()),
                        (expected.notes(), expected.gaps()),
                        "round {round} {start}..{end}: {:?}",
                        scene.notes
                    );
                    joins += 1;
                }
            }
        }
        assert!(joins > 1000, "まとめた回数が少ない: {joins}");
    }

    #[test]
    fn join_notes_needs_frames_and_touching_notes() {
        let params = TimeMapParams::default();
        let analysis = standard_frames(&[(1000, 1300), (1300, 1600), (1700, 2000)], 3000);
        let track = phrases(build_notes(&[
            (1000, 1300, None),
            (1300, 1600, None),
            (1700, 2000, None),
        ]));
        let source = input(&track, Some(&analysis), 3000, &params);
        let solver = PlacementSolver::new(&source).expect("順に並んだ音符");
        let joined = solver.join_notes(0..2, &source);
        assert!(joined.is_some(), "くっついた 2 つ");
        let Some(joined) = joined else { return };
        let ids: Vec<NoteId> = joined.notes().iter().map(|note| note.id).collect();
        assert_eq!(ids, [NoteId(1), NoteId(3)]);
        assert_eq!(joined.gaps().len(), 3);
        // 間のある音符、空の範囲、音符の外。
        for range in [1..3, 1..1, 2..4] {
            assert!(
                solver.join_notes(range.clone(), &source).is_none(),
                "{range:?}"
            );
        }
        let no_frames = input(&track, None, 3000, &params);
        assert!(solver.join_notes(0..2, &no_frames).is_none());
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "口を作ったのと違う入力")]
    fn join_notes_notices_another_input() {
        let params = TimeMapParams::default();
        let analysis = standard_frames(&[(1000, 1300), (1300, 1600)], 3000);
        let track = phrases(build_notes(&[(1000, 1300, None), (1300, 1600, None)]));
        let solver = PlacementSolver::new(&input(&track, Some(&analysis), 3000, &params))
            .expect("順に並んだ音符");
        solver.join_notes(0..2, &input(&track, Some(&analysis), 2999, &params));
    }

    #[test]
    fn solve_matches_the_full_propagation() {
        let mut rng = Rng(0xC0FF_EE00_DEAD_BEE7);
        let params = TimeMapParams::default();
        for round in 0..6000 {
            let scene = dense_scene(&mut rng, round % 3);
            let n = scene.source_len();
            let analysis = scene.build_frames();
            let notes = build_notes(&scene.notes);
            let refs: Vec<&Note> = notes.iter().collect();
            let layout = layout_track(&refs, &analysis, n, &lengths(&params, SAMPLE_RATE));
            let expected = resolve_placements_full(&refs, &layout, n);
            let context = format!("round {round}: {:?} n {n}", scene.notes);
            assert_eq!(resolve_placements(&refs, &layout, n), expected, "{context}");
            // 手の値を持たない版から作った解き手に、値を差し替えて解かせる。
            let phrases = phrases(without_manual(&notes));
            let solver = PlacementSolver::new(&input(&phrases, Some(&analysis), n, &params));
            assert!(solver.is_some(), "{context}");
            let solved = solver.map(|solver| solver.solve(&manuals_of(&notes)));
            let expected: Vec<OutputSpan> = expected.iter().map(span_of).collect();
            assert_eq!(solved, Some(expected), "{context}");
        }
    }

    fn saturate(value: i128) -> i64 {
        value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
    }

    /// δ が `t` のときの値。
    fn value_at(linear: Linear, t: u64) -> i128 {
        i128::from(linear.at) + i128::from(linear.slope) * i128::from(t)
    }

    fn span_at(linear: LinearSpan, t: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(saturate(value_at(linear.start, t))),
            len: FrameCount(u64::try_from(value_at(linear.len, t).max(0)).unwrap_or(u64::MAX)),
        }
    }

    /// `solve_linear` の結果が、返った幅の中の δ で、値を入れ直した `solve` と一致することを確かめる。
    fn assert_linear_holds(
        solver: &PlacementSolver,
        manuals: &[Option<LinearSpan>],
        context: &str,
    ) {
        let (spans, width) = solver.solve_linear(manuals);
        assert_eq!(spans.len(), manuals.len(), "{context}");
        let limit = width.min(1_000_000);
        let near_ends = (0..=limit.min(48)).chain(limit.saturating_sub(8)..=limit);
        for t in near_ends.chain([1.min(limit), limit / 3, limit / 2]) {
            let values: Vec<Option<OutputSpan>> = manuals
                .iter()
                .map(|manual| manual.map(|manual| span_at(manual, t)))
                .collect();
            let predicted: Vec<OutputSpan> = spans.iter().map(|&span| span_at(span, t)).collect();
            assert_eq!(
                predicted,
                solver.solve(&values),
                "{context}: δ = {t} (幅 {width}) {manuals:?}"
            );
        }
    }

    #[test]
    fn solve_linear_holds_until_its_bound() {
        let mut rng = Rng(0x5EED_5EED_5EED_5EED);
        let params = TimeMapParams::default();
        for round in 0..3000 {
            let scene = dense_scene(&mut rng, 1 + round % 2);
            let n = scene.source_len();
            let analysis = scene.build_frames();
            let notes = build_notes(&scene.notes);
            let phrases = phrases(notes.clone());
            let solver = PlacementSolver::new(&input(&phrases, Some(&analysis), n, &params));
            assert!(solver.is_some(), "round {round}");
            let Some(solver) = solver else { continue };
            // 同じ傾き (まとめて動かす) と、音符ごとに違う傾きを混ぜる。
            let shared =
                (round % 3 != 0).then(|| (rng.below(3) as i64 - 1, rng.below(3) as i64 - 1));
            let manuals: Vec<Option<LinearSpan>> = notes
                .iter()
                .map(|note| {
                    let (start_slope, len_slope) = shared
                        .unwrap_or_else(|| (rng.below(3) as i64 - 1, rng.below(3) as i64 - 1));
                    note.timing.manual.map(|manual| LinearSpan {
                        start: Linear {
                            at: manual.start.0,
                            slope: start_slope,
                        },
                        len: Linear {
                            at: i64::try_from(manual.len.0).unwrap_or(i64::MAX),
                            slope: len_slope,
                        },
                    })
                })
                .collect();
            let context = format!("round {round}: {:?} n {n}", scene.notes);
            assert_linear_holds(&solver, &manuals, &context);
        }
    }

    #[test]
    fn solve_linear_does_not_panic_on_extreme_values() {
        let params = TimeMapParams::default();
        let analysis = standard_frames(&[(1000, 1300), (1300, 1600), (1700, 2000)], 3000);
        let phrases = phrases(build_notes(&[
            (1000, 1300, None),
            (1300, 1600, None),
            (1700, 2000, None),
        ]));
        let solver = PlacementSolver::new(&input(&phrases, Some(&analysis), 3000, &params));
        assert!(solver.is_some());
        let Some(solver) = solver else { return };
        let ends = [i64::MIN, -1, 0, 1, i64::MAX];
        for at in ends {
            for slope in ends {
                let linear = Linear { at, slope };
                let span = LinearSpan {
                    start: linear,
                    len: linear,
                };
                let manuals = [Some(span), None, Some(span)];
                assert_linear_holds(&solver, &manuals, &format!("at {at} slope {slope}"));
            }
        }
    }

    #[test]
    fn solve_linear_reports_the_whole_width_of_one_formula() {
        let params = TimeMapParams::default();
        let analysis = standard_frames(&[(1000, 1300)], 3000);
        let phrases = phrases(build_notes(&[(1000, 1300, None)]));
        let solver = PlacementSolver::new(&input(&phrases, Some(&analysis), 3000, &params));
        assert!(solver.is_some());
        let Some(solver) = solver else { return };
        let fixed = |at| Linear { at, slope: 0 };
        let moving = |at| Linear { at, slope: 1 };
        let span = |start, len| LinearSpan { start, len };
        // 終わりの間の G は 10 なので、開始は 2690 まで (`track_ends_do_not_move`)。 そこまで同じ式。
        assert_eq!(
            solver.solve_linear(&[Some(span(moving(1000), fixed(300)))]),
            (vec![span(moving(1000), fixed(300))], 1690)
        );
        // 止まった後は、どこまで進んでも同じ値。
        assert_eq!(
            solver.solve_linear(&[Some(span(moving(2691), fixed(300)))]),
            (vec![span(fixed(2690), fixed(300))], u64::MAX)
        );
    }

    #[test]
    fn a_gap_keeps_its_len_when_touching_or_short() {
        let gap = |len, is_short| GapLimits {
            len,
            limit_len: 1,
            is_short,
        };
        assert!(gap(0, false).keeps_len());
        assert!(gap(10, true).keeps_len());
        assert!(!gap(11, false).keeps_len());
    }

    #[test]
    fn a_gap_is_never_shorter_than_its_len_when_it_keeps_it_and_than_its_limit_otherwise() {
        let gap = |len, is_short| GapLimits {
            len,
            limit_len: 3,
            is_short,
        };
        assert_eq!(gap(0, false).shortest_len(), 0);
        assert_eq!(gap(10, true).shortest_len(), 10);
        assert_eq!(gap(11, false).shortest_len(), 3);
    }

    #[test]
    fn solve_linear_reports_the_width_across_glued_and_short_gaps() {
        let params = TimeMapParams::default();
        let fixed = |at| Linear { at, slope: 0 };
        let up = |at| Linear { at, slope: 1 };
        let down = |at| Linear { at, slope: -1 };
        let span = |start, len| LinearSpan { start, len };
        let solve = |spec: &[NoteSpec], manuals: &[Option<LinearSpan>]| {
            let ranges: Vec<(u64, u64)> =
                spec.iter().map(|&(start, end, _)| (start, end)).collect();
            let analysis = standard_frames(&ranges, 3000);
            let phrases = phrases(build_notes(spec));
            let solver = PlacementSolver::new(&input(&phrases, Some(&analysis), 3000, &params));
            solver.map(|solver| solver.solve_linear(manuals))
        };
        // くっついた A・B・C の B を後ろへ。 C が最短の 100 になる δ = 200 まで同じ式。
        let glued = [(1000, 1300, None), (1300, 1600, None), (1600, 1900, None)];
        assert_eq!(
            solve(&glued, &[None, Some(span(up(1300), fixed(300))), None]),
            Some((
                vec![
                    span(fixed(1000), up(300)),
                    span(up(1300), fixed(300)),
                    span(up(1600), down(300)),
                ],
                200
            ))
        );
        // 同じ場面で B を前へ。 A が最短の 100 になる δ = 200 まで。
        assert_eq!(
            solve(&glued, &[None, Some(span(down(1300), fixed(300))), None]),
            Some((
                vec![
                    span(fixed(1000), down(300)),
                    span(down(1300), fixed(300)),
                    span(down(1600), up(300)),
                ],
                200
            ))
        );
        // 間 10 (短い間) は長さを保つので、くっついた場面と同じ幅。
        let short = [(1000, 1300, None), (1310, 1610, None), (1620, 1920, None)];
        assert_eq!(
            solve(&short, &[None, Some(span(up(1310), fixed(300))), None]),
            Some((
                vec![
                    span(fixed(1000), up(300)),
                    span(up(1310), fixed(300)),
                    span(up(1620), down(300)),
                ],
                200
            ))
        );
        // くっついた 2 音符をまとめて後ろへ。 終わりの間が G (10) になる δ = 1390 まで。
        assert_eq!(
            solve(
                &glued[..2],
                &[
                    Some(span(up(1000), fixed(300))),
                    Some(span(up(1300), fixed(300)))
                ]
            ),
            Some((
                vec![span(up(1000), fixed(300)), span(up(1300), fixed(300))],
                1390
            ))
        );
        // 短い間を挟む 3 音符をまとめて後ろへ。 δ = 2990 − 1920 = 1070 まで。
        assert_eq!(
            solve(
                &short,
                &[
                    Some(span(up(1000), fixed(300))),
                    Some(span(up(1310), fixed(300))),
                    Some(span(up(1620), fixed(300)))
                ]
            ),
            Some((
                vec![
                    span(up(1000), fixed(300)),
                    span(up(1310), fixed(300)),
                    span(up(1620), fixed(300)),
                ],
                1070
            ))
        );
    }

    #[test]
    fn solver_is_none_without_frames_or_order() {
        let params = TimeMapParams::default();
        let analysis = standard_frames(&[(1000, 1300), (1400, 1700)], 3000);
        let ordered = phrases(build_notes(&[(1000, 1300, None), (1400, 1700, None)]));
        let solver = PlacementSolver::new(&input(&ordered, Some(&analysis), 3000, &params));
        assert!(solver.is_some());
        let Some(solver) = solver else { return };
        let note_limits = |id, start, end| NoteLimits {
            id: NoteId(id),
            src: SourceRange {
                start: crate::SourceFrame(start),
                end: crate::SourceFrame(end),
            },
            min_len: 100,
            stretchable: true,
        };
        assert_eq!(
            solver.notes(),
            [note_limits(1, 1000, 1300), note_limits(2, 1400, 1700)]
        );
        let gap = |len, limit_len| GapLimits {
            len,
            limit_len,
            is_short: false,
        };
        assert_eq!(solver.gaps(), [gap(1000, 5), gap(100, 10), gap(1300, 10)]);

        assert!(PlacementSolver::new(&input(&ordered, None, 3000, &params)).is_none());
        // フレーズの間で、順が逆か重なる。
        for spec in [[(1400, 1700), (1000, 1300)], [(1000, 1300), (1299, 1700)]] {
            let broken: Vec<_> = spec
                .iter()
                .enumerate()
                .flat_map(|(i, &(start, end))| phrases(vec![note(i as u64 + 1, start, end)]))
                .collect();
            let solver = PlacementSolver::new(&input(&broken, Some(&analysis), 3000, &params));
            assert!(solver.is_none(), "{spec:?}");
        }
        // 音符がなくても作れる。
        let empty = PlacementSolver::new(&input(&[], Some(&analysis), 3000, &params));
        assert_eq!(empty.map(|solver| solver.gaps().len()), Some(1));
    }

    /// 3000 音符すべてに手の値がある場面の時間。 release で実行する
    /// (`cargo test -p vox-model --release measure_solver -- --ignored --nocapture`)。
    #[test]
    #[ignore = "速さの計測"]
    fn measure_solver_with_3000_manual_notes() {
        let params = TimeMapParams::default();
        // (場面の名前, 音符の間)。 くっついた場面は、値の変化が鎖の端まで伝わる。
        for (name, gap) in [("くっつく", 0u64), ("間 100", 100)] {
            let spec: Vec<NoteSpec> = (0..3000u64)
                .map(|i| {
                    let start = 1000 + i * (300 + gap);
                    (start, start + 300, Some((start as i64 + 20, 300)))
                })
                .collect();
            let n = 1000 + 3000 * (300 + gap) + 1000;
            let ranges: Vec<(u64, u64)> =
                spec.iter().map(|&(start, end, _)| (start, end)).collect();
            let analysis = standard_frames(&ranges, n);
            let notes = build_notes(&spec);
            let refs: Vec<&Note> = notes.iter().collect();
            let layout = layout_track(&refs, &analysis, n, &lengths(&params, SAMPLE_RATE));
            let phrases = phrases(notes.clone());
            let solver = PlacementSolver::new(&input(&phrases, Some(&analysis), n, &params));
            assert!(solver.is_some());
            let Some(solver) = solver else { continue };
            let manuals = manuals_of(&notes);
            let linear: Vec<Option<LinearSpan>> = manuals
                .iter()
                .map(|manual| {
                    manual.map(|manual| LinearSpan {
                        start: Linear {
                            at: manual.start.0,
                            slope: 1,
                        },
                        len: Linear { at: 300, slope: 0 },
                    })
                })
                .collect();

            let started = std::time::Instant::now();
            let expected = resolve_placements_full(&refs, &layout, n);
            let before = started.elapsed();
            let started = std::time::Instant::now();
            let solved = solver.solve(&manuals);
            let after = started.elapsed();
            let started = std::time::Instant::now();
            let (_, width) = solver.solve_linear(&linear);
            let linear_time = started.elapsed();
            assert_eq!(solved, expected.iter().map(span_of).collect::<Vec<_>>());
            eprintln!(
                "{name}: 前 (全体の伝播) {before:?}、solve {after:?}、solve_linear {linear_time:?} (幅 {width})"
            );
        }
    }

    type Compare = fn(&mut Tracked, Moving, Moving) -> bool;
    type Pick = fn(&mut Tracked, Moving, Moving) -> Moving;

    /// 4 つの比較が記録する幅は、結果が δ = 0 と同じでいる最後の δ (過不足なし)。
    #[test]
    fn tracked_comparisons_record_the_last_unchanged_delta() {
        // 右辺は 0 に固定し、左辺の値と傾きを小さい範囲で全部試す。 差が 0 になる δ は 20 以下。
        for at in -20i128..=20 {
            for slope in -3i128..=3 {
                let left = Moving { at, slope };
                let zero = Moving { at: 0, slope: 0 };
                let value = |t: u64| at + slope * i128::from(t);
                type Boolean = (Compare, fn(i128) -> bool);
                let booleans: [Boolean; 2] = [(Tracked::le, |d| d <= 0), (Tracked::lt, |d| d < 0)];
                for (compare, expected) in booleans {
                    let mut arith = Tracked { width: u64::MAX };
                    let outcome = compare(&mut arith, left, zero);
                    let last = (0..100).take_while(|&t| expected(value(t)) == outcome);
                    let last = last.last().filter(|&t| t < 99).unwrap_or(u64::MAX);
                    assert_eq!(outcome, expected(at), "{at} {slope}");
                    assert_eq!(arith.width, last, "{at} {slope}");
                }
                type Choice = (Pick, fn(i128, i128) -> i128);
                let picks: [Choice; 2] = [(Tracked::max, i128::max), (Tracked::min, i128::min)];
                for (pick, expected) in picks {
                    let mut arith = Tracked { width: u64::MAX };
                    let picked = pick(&mut arith, left, zero);
                    let holds =
                        |t: u64| picked.at + picked.slope * i128::from(t) == expected(value(t), 0);
                    let last = (0..100).take_while(|&t| holds(t)).last();
                    let last = last.filter(|&t| t < 99).unwrap_or(u64::MAX);
                    assert_eq!(arith.width, last, "{at} {slope}");
                }
            }
        }
    }

    fn random_manual(rng: &mut Rng, n: u64) -> Option<(i64, u64)> {
        let start = match rng.below(8) {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => -(rng.below(500) as i64),
            _ => rng.below(n + 500) as i64,
        };
        let len = match rng.below(8) {
            0 => 0,
            1 => u64::MAX,
            _ => rng.below(700),
        };
        (rng.below(3) != 0).then_some((start, len))
    }

    #[test]
    fn random_inputs_keep_the_invariants() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for round in 0..400 {
            let n = 50 + rng.below(3000);
            // 重ならない音符 (間が 0 のものを含む)。
            let mut spec: Vec<NoteSpec> = Vec::new();
            let mut cursor = if rng.below(3) == 0 { 0 } else { rng.below(300) };
            for _ in 0..rng.below(7) {
                let len = 1 + rng.below(400);
                if cursor + len > n {
                    break;
                }
                spec.push((cursor, cursor + len, random_manual(&mut rng, n)));
                cursor += len + if rng.below(2) == 0 { 0 } else { rng.below(200) };
            }
            let mut runs = Vec::new();
            let mut total = 0;
            while total < n {
                let len = 1 + rng.below(40);
                let class = match rng.below(3) {
                    0 => FrameClass::Voiced,
                    1 => FrameClass::Unvoiced,
                    _ => FrameClass::Silence,
                };
                runs.push((len, class, -5.0 - rng.below(65) as f32));
                total += len;
            }
            let analysis = frames(&runs, 1);
            let notes = build_notes(&spec);
            let refs: Vec<&Note> = notes.iter().collect();
            let lengths = lengths(&TimeMapParams::default(), SAMPLE_RATE);
            let layout = layout_track(&refs, &analysis, n, &lengths);
            // 重ならない音符なら、解は必ず見つかる (もとの配置へ逃げない)。
            let solver = PlacementSolver::from_layout(&refs, &layout, n);
            let wishes: Vec<Option<Wish<i128>>> = notes
                .iter()
                .enumerate()
                .map(|(i, note)| {
                    note.timing.manual.map(|manual| {
                        let start = i128::from(manual.start.0);
                        solver.wish(&mut Exact, i, start, i128::from(manual.len.0))
                    })
                })
                .collect();
            assert!(
                spec.is_empty() || solver.try_place(&mut Exact, &wishes).is_some(),
                "round {round}: 解がない {spec:?} n {n}"
            );
            let placements = resolve_placements(&refs, &layout, n);
            assert_eq!(placements.len(), spec.len());
            let mut cursor = 0;
            for (i, placement) in placements.iter().enumerate() {
                let context = format!("round {round}: {spec:?} n {n} -> {placements:?}");
                assert!(placement.start >= cursor, "{context}");
                cursor = placement.start + placement.len;
                assert!(cursor <= n, "{context}");
                assert!(placement.len >= layout.notes[i].min_len, "{context}");
                if !layout.notes[i].stretchable() {
                    assert_eq!(placement.len, spec[i].1 - spec[i].0, "{context}");
                }
                // 手で決めていない音符で、手で決めた音符のすぐ後ろに、くっついているか短い間 (10 以下) を
                // 挟んで続く伸ばせるもの以外は動かない。
                let follows_manual = i > 0
                    && spec[i - 1].2.is_some()
                    && spec[i].0 - spec[i - 1].1 <= 10
                    && layout.notes[i].stretchable();
                if spec[i].2.is_none() && !follows_manual {
                    assert_eq!(placement.start, spec[i].0, "{context}");
                }
                if spec[i].2.is_none() && i + 1 < spec.len() && spec[i + 1].2.is_none() {
                    // 手で決めていない音符どうしの境は動かない。
                    if spec[i].1 == spec[i + 1].0 {
                        assert_eq!(placement.start + placement.len, spec[i + 1].0, "{context}");
                    }
                }
            }
            if let (Some(first), Some(last)) = (spec.first(), spec.last()) {
                if first.0 == 0 {
                    assert_eq!(placements[0].start, 0, "round {round}");
                }
                if last.1 == n {
                    let end = placements[spec.len() - 1];
                    assert_eq!(end.start + end.len, n, "round {round}");
                }
            }
            // 同じ入力から同じ結果。
            assert_eq!(placements, resolve_placements(&refs, &layout, n));
        }
    }
}
