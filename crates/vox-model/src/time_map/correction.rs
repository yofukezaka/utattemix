//! タイミングの自動補正で、音符ごとの動く量を限界の中で決める (design doc `### 補正の計画` の手順 1・2)。
//! 狙いは呼び出し側がまとまりごとに決めて渡す。 手順 3〜5 は `decide_offsets` が行う。 解がないときは、今の動く量が
//! そろっていないまとまりを今のままに加え (手順 1 の 6)、手順 2 から 1 回だけやり直す。 版は変えず、書く自動の値を
//! 返す。 計算量は音符の数に比例する (配置の材料を解析のフレームから求める分を除く)。

use std::ops::Range;

use crate::{FrameCount, NoteId, OutputSpan, TrackFrame};

use super::layout::layout_track;
use super::offsets::{OffsetRange, decide_offsets};
use super::params::{TimeMapParams, lengths};
use super::quantized::quantized_placements;
use super::resolve::{GapLimits, NoteLimits, PlacementSolver, span_of};
use super::{TimeMapInput, notes_are_in_order, notes_of, settled_value};

/// 一緒に動かす音符の組と、その狙い。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuantizeCluster {
    /// トラックの全音符の列の中の位置。
    pub notes: Range<usize>,
    /// 動く量の狙い (フレーム)。 `None` は今のまま (無音の音符、対象でない音符。 手順 1 の 1・2)。
    pub aim: Option<i64>,
}

/// 計画の後の音符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedNote {
    pub id: NoteId,
    /// 計画の後の動く量 (P1 の開始 − `src` の開始)。
    pub offset: i64,
    /// 今のままにしたか。
    pub held: bool,
}

/// `plan_quantizes` の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuantizePlan {
    /// 今の値から変わる音符だけの、書く自動の値 (`None` は消す)。
    pub quantizes: Vec<(NoteId, Option<OutputSpan>)>,
    /// 全音符。 元音源時刻の順。
    pub notes: Vec<PlannedNote>,
}

/// まとまりごとの狙いから、書く自動の値を決める。 `input` の `manual` は読むだけで、手で決めた音符の聞こえる
/// 位置を保つ限界に使う。
///
/// 解析のフレームの値がない、音符が元音源時刻の順でない、`clusters` が全音符を順に過不足なく分けていないときは
/// `None` (計画を求められない)。 解き直しても条件を満たす配置がないときも `None` にする (守り。 順に並んだ音符では
/// 起きない)。
pub fn plan_quantizes(input: &TimeMapInput, clusters: &[QuantizeCluster]) -> Option<QuantizePlan> {
    let mut problem = build_problem(input, clusters)?;
    let offsets = match problem.decide(clusters) {
        Some(offsets) => offsets,
        None => {
            problem.hold_uneven(clusters);
            problem.decide(clusters)?
        }
    };
    let notes = problem.solver.notes();
    let values: Vec<Option<OutputSpan>> = notes
        .iter()
        .enumerate()
        .map(|(i, note)| {
            let start = TrackFrame(saturate(i128::from(note.src.start.0) + offsets[i]));
            if problem.held[i] {
                // 値の開始が P1 とずれていると、隣が動いて空いた場所へ今のままの音符が跳ぶので、1 段目を解く前に
                // 今の置かれた位置に合わせる。 長さの希望は変えない。
                problem.quantizes[i].map(|value| OutputSpan { start, ..value })
            } else {
                (offsets[i] != 0).then(|| OutputSpan {
                    start,
                    len: FrameCount(note.src.len().0),
                })
            }
        })
        .collect();
    // 書いた版の P1 に、値を合わせる (`settle_quantizes` と同じ直し)。
    let homes = quantized_placements(notes, problem.solver.gaps(), input.source_len.0, &values);
    let quantizes = notes
        .iter()
        .zip(values)
        .zip(homes)
        .zip(&problem.quantizes)
        .filter_map(|(((note, value), home), &before)| {
            let settled = value.and_then(|value| settled_value(value, span_of(home), note.src));
            (settled != before).then_some((note.id, settled))
        })
        .collect();
    let notes = notes
        .iter()
        .zip(offsets)
        .zip(problem.held)
        .map(|((note, offset), held)| PlannedNote {
            id: note.id,
            offset: saturate(offset),
            held,
        })
        .collect();
    Some(QuantizePlan { quantizes, notes })
}

fn saturate(value: i128) -> i64 {
    value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// 手順 2 の限界を組むのに使うものと、値を書くのに使うもの。
struct Problem {
    /// 配置の材料と P1。
    solver: PlacementSolver,
    /// 音符ごとの、今の自動の値。
    quantizes: Vec<Option<OutputSpan>>,
    /// 今のままにする音符。
    held: Vec<bool>,
    track: Track,
    /// 今の動く量。
    current: Vec<i128>,
}

/// `decide_offsets` に渡す条件。
struct Limits {
    own: Vec<OffsetRange>,
    steps: Vec<OffsetRange>,
    targets: Vec<i128>,
}

impl Problem {
    /// 今のままにする音符を固定して、手順 2 の限界を並べる。 どの限界も、今の値を含むまで広げる。
    fn limits(&self, clusters: &[QuantizeCluster]) -> Limits {
        let (track, held, current) = (&self.track, &self.held, &self.current);
        let mut own = own_limits(track, held);
        for ((range, &current), &held) in own.iter_mut().zip(current).zip(held) {
            *range = if held {
                OffsetRange {
                    lo: current,
                    hi: current,
                }
            } else {
                widened(*range, current)
            };
        }
        let mut steps: Vec<OffsetRange> = (1..current.len())
            .map(|next| widened(step_limit(track, next), current[next] - current[next - 1]))
            .collect();
        let mut targets = current.clone();
        for cluster in clusters {
            // まとまりは全部が今のままか、どれも今のままでないかのどちらか。
            let Some(aim) = cluster.aim.filter(|_| !held[cluster.notes.start]) else {
                continue;
            };
            targets[cluster.notes.clone()].fill(i128::from(aim));
            for step in &mut steps[cluster.notes.start..cluster.notes.end - 1] {
                *step = OffsetRange { lo: 0, hi: 0 };
            }
        }
        Limits {
            own,
            steps,
            targets,
        }
    }

    /// 手順 3〜5。 取りうる範囲が空になる音符があれば `None` (解がない)。
    fn decide(&self, clusters: &[QuantizeCluster]) -> Option<Vec<i128>> {
        let limits = self.limits(clusters);
        decide_offsets(&limits.own, &limits.steps, &limits.targets)
    }

    /// 解がないときだけ使う (手順 1 の 6)。 今の動く量がそろっていないまとまりを今のままにする。 解がなくなるのは
    /// このようなまとまりがあるときだけで、そろっていれば今の配置がすべての条件を満たす。
    fn hold_uneven(&mut self, clusters: &[QuantizeCluster]) {
        for cluster in clusters {
            let members = &self.current[cluster.notes.clone()];
            if members.windows(2).any(|pair| pair[0] != pair[1]) {
                self.held[cluster.notes.clone()].fill(true);
            }
        }
    }
}

/// 配置の材料と、今の版の 2 つの配置。 どの列も元音源時刻の順の音符ごと。
struct Track {
    notes: Vec<NoteLimits>,
    /// `gaps[i]` は `notes[i]` の前の間、最後は終わりの間。
    gaps: Vec<GapLimits>,
    source_len: u64,
    /// 長さの下限と上限。
    bounds: Vec<(i128, i128)>,
    /// 手で決めた音符か。
    hand: Vec<bool>,
    /// 仕上がりの配置 (M0)。
    heard: Vec<OutputSpan>,
}

impl Track {
    fn src_start(&self, i: usize) -> i128 {
        i128::from(self.notes[i].src.start.0)
    }

    /// 音符 `i` と `i - 1` が、つながるか短い間を挟むか。
    fn follows(&self, i: usize) -> bool {
        self.gaps[i].keeps_len()
    }
}

fn build_problem(input: &TimeMapInput, clusters: &[QuantizeCluster]) -> Option<Problem> {
    let notes = notes_of(input);
    let frames = input.frames?;
    if !notes_are_in_order(&notes) || !divides(clusters, notes.len()) {
        return None;
    }
    let source_len = input.source_len.0;
    let layout = layout_track(
        &notes,
        frames,
        source_len,
        &lengths(input.params, input.sample_rate),
    );
    let solver = PlacementSolver::from_layout(&notes, &layout, source_len);
    let manuals: Vec<Option<OutputSpan>> = notes.iter().map(|note| note.timing.manual).collect();
    let heard = solver.solve(&manuals);
    let track = Track {
        notes: solver.notes().to_vec(),
        gaps: solver.gaps().to_vec(),
        source_len,
        bounds: solver
            .notes()
            .iter()
            .zip(&layout.notes)
            .map(|(note, layout)| len_bounds(note, layout.vowel_len(), input.params))
            .collect(),
        hand: manuals.iter().map(Option::is_some).collect(),
        heard,
    };
    // 今の動く量。
    let current: Vec<i128> = solver
        .home()
        .iter()
        .enumerate()
        .map(|(i, home)| i128::from(home.start.0) - track.src_start(i))
        .collect();
    let held = held_notes(&track, &manuals, solver.home(), clusters);
    let quantizes = notes.iter().map(|note| note.timing.quantize).collect();
    Some(Problem {
        solver,
        quantizes,
        held,
        track,
        current,
    })
}

/// `clusters` が `count` 個の音符を、順に過不足なく分けているか。 空のまとまりは認めない。
fn divides(clusters: &[QuantizeCluster], count: usize) -> bool {
    let mut next = 0;
    for cluster in clusters {
        if cluster.notes.start != next || cluster.notes.end <= next {
            return false;
        }
        next = cluster.notes.end;
    }
    next == count
}

/// 音符の長さの下限と上限。 出だしと有声でない部分は変わらず、母音は伸縮の判定の範囲に収める。 下限は最短の長さ
/// より短くしない。 端数は、下限を切り上げ、上限を切り捨てる。 伸ばせない音符はもとの長さ。
fn len_bounds(note: &NoteLimits, vowel: u64, params: &TimeMapParams) -> (i128, i128) {
    let len = i128::from(note.src.len().0);
    if !note.stretchable {
        return (len, len);
    }
    let fixed = len - i128::from(vowel);
    let shortest = fixed.saturating_add((params.stretch_min * vowel as f64).ceil() as i128);
    let longest = fixed.saturating_add((params.stretch_max * vowel as f64).floor() as i128);
    (shortest.max(i128::from(note.min_len)), longest)
}

/// 今のままにする音符 (手順 1 の 1〜5。 6 は解がないときに `Problem::hold_uneven` が足す)。 まとまりの 1 つでも
/// 今のままなら全部を今のままにする。
fn held_notes(
    track: &Track,
    manuals: &[Option<OutputSpan>],
    home: &[OutputSpan],
    clusters: &[QuantizeCluster],
) -> Vec<bool> {
    let count = track.notes.len();
    let mut held = vec![false; count];
    // 無音の音符と対象でない音符。
    for cluster in clusters.iter().filter(|cluster| cluster.aim.is_none()) {
        held[cluster.notes.clone()].fill(true);
    }
    for i in 0..count {
        if track.hand[i] {
            continue;
        }
        // 手で決めた音符のすぐ後ろと、ずれている音符。
        let after_hand = i > 0 && track.hand[i - 1] && track.follows(i);
        held[i] |= after_hand || track.heard[i].start != home[i].start;
    }
    hold_around_unmet(track, manuals, &mut held);
    for cluster in clusters {
        let members = &mut held[cluster.notes.clone()];
        if members.contains(&true) {
            members.fill(true);
        }
    }
    held
}

/// 値のとおりに置けていない手で決めた音符から、前と後ろへ、開始が固定される最初の音符 (手で決めた音符を
/// 1 つも含まない続く列の音符) までを今のままにする。
fn hold_around_unmet(track: &Track, manuals: &[Option<OutputSpan>], held: &mut [bool]) {
    let count = track.notes.len();
    // 同じ続く列に、手で決めた音符があるか。
    let mut in_hand_column = track.hand.clone();
    for i in 1..count {
        in_hand_column[i] |= track.follows(i) && in_hand_column[i - 1];
    }
    for i in (1..count).rev() {
        in_hand_column[i - 1] |= track.follows(i) && in_hand_column[i];
    }
    let unmet: Vec<bool> = manuals
        .iter()
        .zip(&track.heard)
        .map(|(manual, heard)| manual.is_some_and(|manual| manual != *heard))
        .collect();
    let mut walk = |order: &mut dyn Iterator<Item = usize>| {
        let mut walking = false;
        for i in order {
            walking |= unmet[i];
            if walking {
                held[i] = true;
                walking = in_hand_column[i];
            }
        }
    };
    walk(&mut (0..count));
    walk(&mut (0..count).rev());
}

/// 限界のない範囲。
const ANY: OffsetRange = OffsetRange {
    lo: i128::MIN,
    hi: i128::MAX,
};

/// `range` を `value` を含むまで広げる。
fn widened(range: OffsetRange, value: i128) -> OffsetRange {
    OffsetRange {
        lo: range.lo.min(value),
        hi: range.hi.max(value),
    }
}

/// 1 つの音符の動く量の限界。 曲の頭と終わり、手で決めた音符を含む並びの外側の音符。 今の値は含めていない。
fn own_limits(track: &Track, held: &[bool]) -> Vec<OffsetRange> {
    let count = track.notes.len();
    let mut own = vec![ANY; count];
    if count == 0 {
        return own;
    }
    let total = i128::from(track.source_len);
    // 曲の頭。 間が 0 フレームなら動かない。
    let head = track.gaps[0];
    own[0] = if head.keeps_len() {
        OffsetRange { lo: 0, hi: 0 }
    } else {
        OffsetRange {
            lo: i128::from(head.limit_len) - track.src_start(0),
            hi: i128::MAX,
        }
    };
    // 曲の終わり。
    let last = count - 1;
    let tail = track.gaps[count];
    let (shortest, longest) = track.bounds[last];
    if tail.keeps_len() {
        // 終わりを固定する。
        let end = total - track.src_start(last);
        own[last].lo = own[last].lo.max(end - longest);
        own[last].hi = own[last].hi.min(end - shortest);
    } else {
        // 最後の音符を縮めない。
        let len = i128::from(track.notes[last].src.len().0);
        let limit = total - i128::from(tail.limit_len) - len - track.src_start(last);
        own[last].hi = own[last].hi.min(limit);
    }
    limit_beside_hand(track, held, &mut own);
    own
}

/// 手で決めた音符 B を含む並び (B と、B から前と後ろへ、つながるか短い間を挟んで続く、今のままとする手で
/// 決めていない音符) は聞こえる位置を保つので、並びの端を、外側の音符の限界にする。
fn limit_beside_hand(track: &Track, held: &[bool], own: &mut [OffsetRange]) {
    let count = track.notes.len();
    let in_row = |i: usize| held[i] && !track.hand[i];
    // 今のままとせず、手で決めてもいない音符。
    let free = |i: usize| !held[i] && !track.hand[i];
    for hand in (0..count).filter(|&i| track.hand[i]) {
        let mut first = hand;
        while first > 0 && track.follows(first) && in_row(first - 1) {
            first -= 1;
        }
        let mut last = hand;
        while last + 1 < count && track.follows(last + 1) && in_row(last + 1) {
            last += 1;
        }
        if first > 0 && free(first - 1) {
            let a = first - 1;
            let gap = i128::from(track.gaps[first].shortest_len());
            let y = i128::from(track.heard[first].start.0);
            let (shortest, longest) = track.bounds[a];
            let base = y - gap - track.src_start(a);
            own[a].hi = own[a].hi.min(base - shortest);
            if track.follows(first) {
                own[a].lo = own[a].lo.max(base - longest);
            }
        }
        if last + 1 < count && free(last + 1) {
            let d = last + 1;
            let gap = i128::from(track.gaps[d].shortest_len());
            let x = i128::from(track.heard[last].start.0);
            let base = x + gap - track.src_start(d);
            if last != hand {
                let (shortest, longest) = track.bounds[last];
                own[d].lo = own[d].lo.max(base + shortest);
                if track.follows(d) {
                    own[d].hi = own[d].hi.min(base + longest);
                }
            } else if !track.follows(d) {
                // 手で決めた音符の聞こえる終わりから。
                let len = i128::from(track.heard[last].len.0);
                own[d].lo = own[d].lo.max(base + len);
            }
        }
    }
}

/// 隣どうしの限界。 音符 `next` と前の音符の、動く量の差の範囲。 今の値は含めていない。
fn step_limit(track: &Track, next: usize) -> OffsetRange {
    let previous = next - 1;
    let (shortest, longest) = track.bounds[previous];
    let gap = i128::from(track.gaps[next].shortest_len());
    let base = gap - (track.src_start(next) - track.src_start(previous));
    OffsetRange {
        lo: shortest + base,
        hi: if track.follows(next) {
            longest + base
        } else {
            i128::MAX
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::fixture::*;
    use super::super::layout::layout_track;
    use super::super::params::{TimeMapParams, lengths};
    use super::super::{resolve_quantized_time_map, resolve_time_map};
    use super::*;
    use crate::{AnalysisFrames, FrameClass, FrameCount, Note, Phrase, TrackFrame};

    fn span(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    fn valued(mut note: Note, start: i64, len: u64) -> Note {
        note.timing.quantize = Some(span(start, len));
        note
    }

    /// 番号 1 からの音符の列。
    fn song(ranges: &[(u64, u64)]) -> Vec<Note> {
        ranges
            .iter()
            .enumerate()
            .map(|(i, &(start, end))| note(i as u64 + 1, start, end))
            .collect()
    }

    fn placed_by_hand(notes: &mut [Note], index: usize, start: i64, len: u64) {
        notes[index] = with_manual(notes[index].clone(), start, len);
    }

    fn cluster(notes: Range<usize>, aim: i64) -> QuantizeCluster {
        QuantizeCluster {
            notes,
            aim: Some(aim),
        }
    }

    /// 音符ごとに 1 つのまとまり。
    fn each(aims: &[i64]) -> Vec<QuantizeCluster> {
        aims.iter()
            .enumerate()
            .map(|(i, &aim)| cluster(i..i + 1, aim))
            .collect()
    }

    fn input<'a>(
        phrases: &'a [Arc<Phrase>],
        frames: Option<&'a AnalysisFrames>,
        n: u64,
        params: &'a TimeMapParams,
    ) -> TimeMapInput<'a> {
        TimeMapInput {
            phrases,
            frames,
            source_len: FrameCount(n),
            sample_rate: SAMPLE_RATE,
            params,
        }
    }

    fn plan_with(
        notes: &[Note],
        frames: &AnalysisFrames,
        n: u64,
        clusters: &[QuantizeCluster],
    ) -> Option<QuantizePlan> {
        let phrases = phrases(notes.to_vec());
        let params = TimeMapParams::default();
        plan_quantizes(&input(&phrases, Some(frames), n, &params), clusters)
    }

    fn frames_of(notes: &[Note], n: u64) -> AnalysisFrames {
        let ranges: Vec<(u64, u64)> = notes.iter().map(|x| (x.src.start.0, x.src.end.0)).collect();
        standard_frames(&ranges, n)
    }

    /// 音符の中が `Voiced`、間が `Silence` の標準のフレームで計画する。
    fn plan(notes: &[Note], n: u64, clusters: &[QuantizeCluster]) -> Option<QuantizePlan> {
        plan_with(notes, &frames_of(notes, n), n, clusters)
    }

    /// 動く量の列。
    fn offsets(plan: &Option<QuantizePlan>) -> Option<Vec<i64>> {
        plan.as_ref()
            .map(|p| p.notes.iter().map(|x| x.offset).collect())
    }

    fn held(plan: &Option<QuantizePlan>) -> Option<Vec<bool>> {
        plan.as_ref()
            .map(|p| p.notes.iter().map(|x| x.held).collect())
    }

    /// (音符の番号, 書く値の (開始, 長さ))。
    type Written = Vec<(u64, Option<(i64, u64)>)>;

    fn written(plan: &Option<QuantizePlan>) -> Option<Written> {
        plan.as_ref().map(|p| {
            p.quantizes
                .iter()
                .map(|&(id, value)| (id.0, value.map(|v| (v.start.0, v.len.0))))
                .collect()
        })
    }

    /// 自動の値を消した版。
    fn cleared(notes: &[Note]) -> Vec<Note> {
        let mut notes = notes.to_vec();
        notes.iter_mut().for_each(|x| x.timing.quantize = None);
        notes
    }

    /// 計画を書いた版の P1 の (開始, 長さ)。
    fn placed(notes: &[Note], n: u64, clusters: &[QuantizeCluster]) -> Vec<(i64, u64)> {
        let Some(plan) = plan(notes, n, clusters) else {
            return Vec::new();
        };
        let notes = applied(notes, &plan);
        let frames = frames_of(&notes, n);
        let phrases = phrases(notes);
        let params = TimeMapParams::default();
        resolve_quantized_time_map(&input(&phrases, Some(&frames), n, &params))
            .notes()
            .iter()
            .map(|x| (x.span.start.0, x.span.len.0))
            .collect()
    }

    /// 仕上がりの配置の (開始, 長さ)。
    fn heard(notes: &[Note], n: u64) -> Vec<(i64, u64)> {
        let frames = frames_of(notes, n);
        let phrases = phrases(notes.to_vec());
        let params = TimeMapParams::default();
        resolve_time_map(&input(&phrases, Some(&frames), n, &params))
            .notes()
            .iter()
            .map(|x| (x.span.start.0, x.span.len.0))
            .collect()
    }

    /// (値を消した配置, かけ直す前の配置) の 1 つめの音符と、(かけ直し, 直接) の動く量。
    type Rerun = ((i64, u64), (i64, u64), Option<Vec<i64>>, Option<Vec<i64>>);

    /// 1 つめの狙い `first` をかけた後で 2 つめの音符を手で `hand` に置き、狙い `second` でかけ直す。
    fn rerun_after_hand(ranges: &[(u64, u64)], first: &[i64], hand: i64, second: &[i64]) -> Rerun {
        let fresh = song(ranges);
        let plan_first = plan(&fresh, 3000, &each(first)).expect("解がある");
        let mut once = applied(&fresh, &plan_first);
        placed_by_hand(&mut once, 1, hand, 300);
        let direct = cleared(&once);
        (
            heard(&direct, 3000)[0],
            heard(&once, 3000)[0],
            offsets(&plan(&once, 3000, &each(second))),
            offsets(&plan(&direct, 3000, &each(second))),
        )
    }

    #[test]
    fn a_rerun_matches_up_to_the_longest_length_of_the_cleared_placement() {
        // 母音 250 の音符の長さは 175〜550。 A につながる B を手で後ろに置くと、A は伸びる。
        let scene = |hand| rerun_after_hand(&[(1000, 1300), (1300, 1600)], &[40, 0], hand, &[0, 0]);
        // 値を消した配置の長さが上限ちょうど。 かけ直しと直接の結果は同じ。
        assert_eq!(
            scene(1550),
            ((1000, 550), (1040, 510), Some(vec![0, 0]), Some(vec![0, 0]))
        );
        // 1 フレーム外。 直接は今の 0 にとどまり、かけ直しは限界の 1 で止まる。
        assert_eq!(
            scene(1551),
            ((1000, 551), (1040, 511), Some(vec![1, 0]), Some(vec![0, 0]))
        );
    }

    #[test]
    fn a_rerun_matches_down_to_the_shortest_length_before_the_rerun() {
        // 間 100 の G は 10。 1 度目で A を 20 動かすと、手で置いた B との間で A の聞こえる長さが縮む。
        let scene =
            |hand| rerun_after_hand(&[(1000, 1300), (1400, 1700)], &[20, 0], hand, &[100, 0]);
        // かけ直す前の長さが下限ちょうど。
        assert_eq!(
            scene(1205),
            (
                (1000, 195),
                (1020, 175),
                Some(vec![20, 0]),
                Some(vec![20, 0])
            )
        );
        // 1 フレーム外。 かけ直しは今の 20 に残り、直接は限界の 19 で止まる。
        assert_eq!(
            scene(1204),
            (
                (1000, 194),
                (1020, 174),
                Some(vec![20, 0]),
                Some(vec![19, 0])
            )
        );
    }

    #[test]
    fn a_rerun_matches_up_to_the_longest_length_before_the_rerun() {
        // 1 度目で A を 40 早めると、手で後ろに置いた B につながる A は、その分も伸びる。
        let scene =
            |hand| rerun_after_hand(&[(1000, 1300), (1300, 1600)], &[-40, 0], hand, &[-100, 0]);
        // かけ直す前の長さが上限ちょうど。
        assert_eq!(
            scene(1510),
            (
                (1000, 510),
                (960, 550),
                Some(vec![-40, 0]),
                Some(vec![-40, 0])
            )
        );
        // 1 フレーム外。 かけ直しは今の -40 に残り、直接は限界の -39 で止まる。
        assert_eq!(
            scene(1511),
            (
                (1000, 511),
                (960, 551),
                Some(vec![-40, 0]),
                Some(vec![-39, 0])
            )
        );
    }

    #[test]
    fn notes_within_limits_reach_their_aims() {
        let notes = song(&[(1000, 1300), (1600, 1900)]);
        let result = plan(&notes, 3000, &each(&[40, -30]));
        assert_eq!(offsets(&result), Some(vec![40, -30]));
        assert_eq!(held(&result), Some(vec![false, false]));
        assert_eq!(
            written(&result),
            Some(vec![(1, Some((1040, 300))), (2, Some((1570, 300)))])
        );
    }

    #[test]
    fn a_note_with_zero_aim_loses_its_old_value() {
        let notes = vec![valued(note(1, 1000, 1300), 1040, 300)];
        let result = plan(&notes, 3000, &each(&[0]));
        assert_eq!(offsets(&result), Some(vec![0]));
        assert_eq!(written(&result), Some(vec![(1, None)]));
        // 値が変わらない音符は返さない。
        let result = plan(&notes, 3000, &each(&[40]));
        assert_eq!(offsets(&result), Some(vec![40]));
        assert_eq!(written(&result), Some(Vec::new()));
    }

    #[test]
    fn clusters_move_together_and_connected_notes_absorb() {
        // 3 つめは短く、2 つめと同じまとまり。
        let notes = song(&[(1000, 1300), (1300, 1600), (1600, 1650)]);
        let clusters = [cluster(0..1, 0), cluster(1..3, 40)];
        let result = plan(&notes, 3000, &clusters);
        assert_eq!(offsets(&result), Some(vec![0, 40, 40]));
        assert_eq!(
            written(&result),
            Some(vec![(2, Some((1340, 300))), (3, Some((1640, 50)))])
        );
        assert_eq!(
            placed(&notes, 3000, &clusters),
            [(1000, 340), (1340, 300), (1640, 50)]
        );
    }

    #[test]
    fn a_note_shrinks_to_half_its_vowel_and_stretches_to_twice() {
        // 前の音符は狙い 0 で動かず、後ろの音符の開始が前の音符の長さを決める。
        let moved = |len: u64, aim: i64| {
            let notes = song(&[(1000, 1000 + len), (1000 + len, 1600 + len)]);
            offsets(&plan(&notes, 3000, &each(&[0, aim])))
        };
        // 母音 250: 長さは 175〜550。
        assert_eq!(moved(300, -125), Some(vec![0, -125]));
        assert_eq!(moved(300, -126), Some(vec![0, -125]));
        assert_eq!(moved(300, 250), Some(vec![0, 250]));
        assert_eq!(moved(300, 251), Some(vec![0, 250]));
        // 母音 251: 下限は端数を切り上げて 176、上限は 552。
        assert_eq!(moved(301, -125), Some(vec![0, -125]));
        assert_eq!(moved(301, -126), Some(vec![0, -125]));
        assert_eq!(moved(301, 251), Some(vec![0, 251]));
        assert_eq!(moved(301, 252), Some(vec![0, 251]));
        // 母音 70: 半分の長さは 85 で、最短の長さ 100 が下限になる。
        assert_eq!(moved(120, -20), Some(vec![0, -20]));
        assert_eq!(moved(120, -21), Some(vec![0, -20]));
    }

    #[test]
    fn the_vowel_includes_the_voiced_consonant() {
        // くっついた境の手前に有声の子音 [260, 300) がある。 母音は 250 のままで、下限は 175。
        let frames = with_f0(
            &frames(&[(120, FrameClass::Voiced, -10.0)], 5),
            &[(52..60, 5900.0)],
        );
        let notes = song(&[(0, 300), (300, 600)]);
        let moved = |aim| offsets(&plan_with(&notes, &frames, 600, &each(&[0, aim])));
        assert_eq!(moved(-125), Some(vec![0, -125]));
        assert_eq!(moved(-126), Some(vec![0, -125]));
    }

    #[test]
    fn a_long_gap_stops_at_its_limit() {
        // 間 100 の G は 10。 手前の音符は下限の 175 まで縮める。
        let notes = song(&[(1000, 1300), (1400, 1700)]);
        let moved = |a, b| offsets(&plan(&notes, 3000, &each(&[a, b])));
        assert_eq!(moved(215, 0), Some(vec![215, 0]));
        assert_eq!(moved(216, 0), Some(vec![215, 0]));
        assert_eq!(moved(0, -215), Some(vec![0, -215]));
        assert_eq!(moved(0, -216), Some(vec![0, -215]));
        assert_eq!(
            placed(&notes, 3000, &each(&[0, -215])),
            [(1000, 175), (1185, 300)]
        );
        // 長い間の手前の音符は、後ろが遠ざかっても伸びる限界がない。
        assert_eq!(moved(0, 900), Some(vec![0, 900]));
    }

    #[test]
    fn a_short_gap_is_kept_and_the_next_length_is_not() {
        let moved = |b_src: u64, aim| {
            let notes = song(&[(1000, 1300), (b_src, b_src + 300)]);
            offsets(&plan(&notes, 3000, &each(&[0, aim])))
        };
        // 間 10 は短い間で、手前の音符の長さは 175〜550。
        assert_eq!(moved(1310, 251), Some(vec![0, 250]));
        assert_eq!(moved(1310, -126), Some(vec![0, -125]));
        // 間 11 は長い間で、G の 10 まで縮み、伸びる限界はない。
        assert_eq!(moved(1311, 251), Some(vec![0, 251]));
        assert_eq!(moved(1311, -126), Some(vec![0, -126]));
        assert_eq!(moved(1311, -127), Some(vec![0, -126]));
    }

    #[test]
    fn head_and_tail_gaps_of_zero_and_one_frame() {
        let head =
            |start: u64, aim| offsets(&plan(&song(&[(start, start + 300)]), 3000, &each(&[aim])));
        assert_eq!(head(0, 10), Some(vec![0]));
        assert_eq!(head(0, -10), Some(vec![0]));
        // 1 フレームの間の G は 1。
        assert_eq!(head(1, -1), Some(vec![0]));
        assert_eq!(head(1, 10), Some(vec![10]));
        // 長い頭の間の G は 5。
        assert_eq!(head(1000, -995), Some(vec![-995]));
        assert_eq!(head(1000, -996), Some(vec![-995]));
        let tail = |n: u64, aim| offsets(&plan(&song(&[(1600, 1900)]), n, &each(&[aim])));
        // 0 フレーム: 終わりを固定し、長さは 175〜550。
        assert_eq!(tail(1900, 125), Some(vec![125]));
        assert_eq!(tail(1900, 126), Some(vec![125]));
        assert_eq!(tail(1900, -250), Some(vec![-250]));
        assert_eq!(tail(1900, -251), Some(vec![-250]));
        // 1 フレーム: G は 1 で、最後の音符を縮めないので後ろへは動けない。
        assert_eq!(tail(1901, 1), Some(vec![0]));
        assert_eq!(tail(1901, -10), Some(vec![-10]));
    }

    #[test]
    fn the_last_note_is_not_shortened() {
        // 長い終わりの間の G は 10。
        let moved = |aim| offsets(&plan(&song(&[(1600, 1900)]), 3000, &each(&[aim])));
        assert_eq!(moved(1090), Some(vec![1090]));
        assert_eq!(moved(1091), Some(vec![1090]));
    }

    #[test]
    fn the_earlier_of_two_approaching_notes_wins() {
        let notes = song(&[(1000, 1300), (1400, 1700)]);
        let result = plan(&notes, 3000, &each(&[200, -200]));
        assert_eq!(offsets(&result), Some(vec![200, -15]));
    }

    #[test]
    fn unstretchable_notes_tie_the_next_cluster() {
        // 長さ 40 は出だしだけなので伸ばせない。 つながる場合と短い間の場合。
        for b in [1040, 1050] {
            let notes = song(&[(1000, 1040), (b, b + 300)]);
            let moved = |a, b| offsets(&plan(&notes, 3000, &each(&[a, b])));
            assert_eq!(moved(30, 30), Some(vec![30, 30]), "{b}");
            assert_eq!(moved(30, 10), Some(vec![10, 10]), "{b}");
            assert_eq!(moved(-10, -30), Some(vec![-10, -10]), "{b}");
            assert_eq!(moved(30, -30), Some(vec![0, 0]), "{b}");
            assert_eq!(moved(30, 0), Some(vec![0, 0]), "{b}");
            assert_eq!(moved(0, 30), Some(vec![0, 0]), "{b}");
        }
    }

    #[test]
    fn notes_right_after_a_hand_placed_note_are_held() {
        // 3 つめは短く、2 つめと同じまとまり。
        let scene = |b: u64| {
            let mut notes = song(&[(1000, 1300), (b, b + 300), (b + 300, b + 350)]);
            placed_by_hand(&mut notes, 0, 1000, 300);
            plan(&notes, 3000, &[cluster(0..1, 20), cluster(1..3, 40)])
        };
        for b in [1300, 1310] {
            assert_eq!(held(&scene(b)), Some(vec![false, true, true]), "{b}");
            assert_eq!(offsets(&scene(b)), Some(vec![20, 0, 0]), "{b}");
            assert_eq!(
                written(&scene(b)),
                Some(vec![(1, Some((1020, 300)))]),
                "{b}"
            );
        }
        // 長い間の向こうは、今のままにならない。
        assert_eq!(held(&scene(1400)), Some(vec![false, false, false]));
        assert_eq!(offsets(&scene(1400)), Some(vec![20, 40, 40]));
    }

    #[test]
    fn displaced_notes_are_held_on_both_sides() {
        // 前側: 伸ばせない音符が、手で決めた音符に引かれて一緒にずれる。
        let before = |hand: i64| {
            let mut notes = song(&[(1000, 1040), (1040, 1340)]);
            placed_by_hand(&mut notes, 1, hand, 300);
            plan(&notes, 3000, &each(&[30, 30]))
        };
        assert_eq!(held(&before(1039)), Some(vec![true, false]));
        assert_eq!(offsets(&before(1039)), Some(vec![0, 0]));
        assert_eq!(held(&before(1040)), Some(vec![false, false]));
        // 今のままでなくても、聞こえる開始 1040 の手前は長さ 40 が残る所までなので、動かない。
        assert_eq!(offsets(&before(1040)), Some(vec![0, 0]));
        // 後ろ側: 手で決めた音符が伸び、伸ばせない音符の向こうの音符の開始が押される。
        let after = |hand_len: u64| {
            let mut notes = song(&[(1000, 1300), (1300, 1340), (1340, 1640)]);
            placed_by_hand(&mut notes, 0, 1000, hand_len);
            plan(&notes, 3000, &each(&[0, 30, 30]))
        };
        assert_eq!(held(&after(301)), Some(vec![false, true, true]));
        assert_eq!(held(&after(300)), Some(vec![false, true, false]));
    }

    #[test]
    fn an_unmet_hand_placed_note_holds_up_to_the_first_free_column() {
        let ranges = [
            (200, 500),
            (600, 900),
            (1000, 1300),
            (1400, 1700),
            (1800, 2100),
        ];
        let scene = |start: i64, len: u64| {
            let mut notes = song(&ranges);
            placed_by_hand(&mut notes, 2, start, len);
            held(&plan(&notes, 3000, &each(&[10; 5])))
        };
        let holds = Some(vec![false, true, true, true, false]);
        // 開始だけが置けない (710 より前へは行けない)。
        assert_eq!(scene(700, 300), holds);
        // 長さだけが置けない (最短は 100)。
        assert_eq!(scene(1000, 99), holds);
        // 置けていれば、どれも今のままにしない。
        assert_eq!(scene(710, 300), Some(vec![false; 5]));
        assert_eq!(scene(1000, 100), Some(vec![false; 5]));
    }

    #[test]
    fn the_walk_passes_columns_with_hand_placed_notes() {
        let mut notes = song(&[
            (200, 500),
            (600, 900),
            (1000, 1300),
            (1400, 1700),
            (1700, 2000),
            (2100, 2400),
            (2500, 2800),
        ]);
        placed_by_hand(&mut notes, 2, 1000, 99);
        placed_by_hand(&mut notes, 4, 1700, 300);
        let result = plan(&notes, 3000, &each(&[10; 7]));
        assert_eq!(
            held(&result),
            Some(vec![false, true, true, true, true, true, false])
        );
    }

    #[test]
    fn neighbors_keep_their_distance_from_heard_hand_placed_notes() {
        // 前の音符: 聞こえる開始の手前で、下限の長さと間が残る所まで。
        let before = |b: u64, hand: i64, aim: i64| {
            let mut notes = song(&[(1000, 1300), (b, b + 300)]);
            placed_by_hand(&mut notes, 1, hand, 300);
            offsets(&plan(&notes, 3000, &each(&[aim, 0]))).map(|x| x[0])
        };
        // 長い間 (G 10): 1200 − 175 − 10 − 1000 = 15。
        assert_eq!(before(1400, 1200, 15), Some(15));
        assert_eq!(before(1400, 1200, 16), Some(15));
        // 短い間 10: 1210 − 175 − 10 − 1000 = 25、1500 − 550 − 10 − 1000 = −60。
        assert_eq!(before(1310, 1210, 100), Some(25));
        assert_eq!(before(1310, 1500, -100), Some(-60));
        // つながる: 1200 − 175 − 1000 = 25、1500 − 550 − 1000 = −50。
        assert_eq!(before(1300, 1200, 100), Some(25));
        assert_eq!(before(1300, 1500, -100), Some(-50));

        // 手で決めた音符のすぐ後ろ (長い間): 聞こえる終わり 1400 + G 10 = 1410 まで。
        let mut notes = song(&[(1000, 1300), (1500, 1800)]);
        placed_by_hand(&mut notes, 0, 1000, 400);
        let after = |aim| offsets(&plan(&notes, 3000, &each(&[0, aim]))).map(|x| x[1]);
        assert_eq!(after(-90), Some(-90));
        assert_eq!(after(-200), Some(-90));

        // 並びの最後が今のままの音符 (聞こえる開始 1450)。 長い間: 1450 + 175 + 10 = 1635 まで。
        let mut notes = song(&[(1000, 1300), (1300, 1600), (1700, 2000)]);
        placed_by_hand(&mut notes, 0, 1000, 450);
        let result = plan(&notes, 3000, &each(&[0, 0, -200]));
        assert_eq!(offsets(&result), Some(vec![0, 0, -65]));
        // つながる: D の開始は、聞こえる開始 + 下限と上限の間。
        let coupled = |hand_len: u64, aim: i64| {
            let mut notes = song(&[(1000, 1300), (1300, 1600), (1600, 1900)]);
            placed_by_hand(&mut notes, 0, 1000, hand_len);
            offsets(&plan(&notes, 3000, &each(&[0, 0, aim]))).map(|x| x[2])
        };
        // 1400 + 175 − 1600 = −25。
        assert_eq!(coupled(400, -100), Some(-25));
        // 1200 + 550 − 1600 = 150。
        assert_eq!(coupled(200, 200), Some(150));
        // 並びの最後と D の間が短い間 (10): D の開始は、聞こえる開始 + 10 + 下限と上限の間。
        let short = |hand_len: u64, aim: i64| {
            let mut notes = song(&[(1000, 1300), (1300, 1600), (1610, 1910)]);
            placed_by_hand(&mut notes, 0, 1000, hand_len);
            offsets(&plan(&notes, 3000, &each(&[0, 0, aim]))).map(|x| x[2])
        };
        // 1400 + 10 + 175 − 1610 = −25。
        assert_eq!(short(400, -100), Some(-25));
        // 1200 + 10 + 550 − 1610 = 150。
        assert_eq!(short(200, 200), Some(150));
    }

    #[test]
    fn hand_placed_neighbors_are_not_limited() {
        // 前の音符も手で決めた音符なら、聞こえる位置は手の値で決まるので、限界を当てない。
        let mut notes = song(&[(1000, 1300), (1400, 1700)]);
        placed_by_hand(&mut notes, 0, 1000, 190);
        placed_by_hand(&mut notes, 1, 1200, 300);
        let result = plan(&notes, 3000, &each(&[100, 0]));
        assert_eq!(offsets(&result), Some(vec![100, 0]));
    }

    #[test]
    fn values_that_disagree_with_p1_are_settled() {
        // 値の開始 1350 は限界の外で、P1 では 1290 に置かれる。 今のままの音符でも値を直す。
        let notes = vec![valued(note(1, 1000, 1300), 1350, 300), note(2, 1400, 1700)];
        let clusters = [
            QuantizeCluster {
                notes: 0..1,
                aim: None,
            },
            cluster(1..2, 0),
        ];
        let result = plan(&notes, 3000, &clusters);
        assert_eq!(offsets(&result), Some(vec![290, 0]));
        assert_eq!(held(&result), Some(vec![true, false]));
        assert_eq!(written(&result), Some(vec![(1, Some((1290, 300)))]));
    }

    #[test]
    fn a_held_note_stays_put_when_its_neighbor_moves() {
        // 上と同じ版で B を 40 動かすと A の後ろが空く。 A は今のままなので、値の開始 1350 の方へは動かない。
        let notes = vec![valued(note(1, 1000, 1300), 1350, 300), note(2, 1400, 1700)];
        let clusters = [unaimed(0..1), cluster(1..2, 40)];
        let result = plan(&notes, 3000, &clusters);
        assert_eq!(offsets(&result), Some(vec![290, 40]));
        assert_eq!(held(&result), Some(vec![true, false]));
        assert_eq!(
            written(&result),
            Some(vec![(1, Some((1290, 300))), (2, Some((1440, 300)))])
        );
        assert_eq!(
            placed(&notes, 3000, &clusters),
            vec![(1290, 140), (1440, 300)]
        );
    }

    #[test]
    fn an_uneven_cluster_against_a_hand_placed_note_is_held() {
        // 1・2 つめは一緒に動く。 1 つめは曲の頭 (0 フレーム) で動けない。 2 つめは 299 にあり、
        // 後ろの手で決めた音符が聞こえる位置 y との間に下限 175 と G 10 を残すには y − 485 以下。
        // y が 484 だと動く量をそろえられないので、そろっていないまとまりを今のままにする。
        let scene = |hand: i64| {
            let mut notes = song(&[(0, 300), (300, 600), (700, 1000)]);
            notes[1] = valued(notes[1].clone(), 299, 300);
            placed_by_hand(&mut notes, 2, hand, 300);
            plan(&notes, 3000, &[cluster(0..2, 0), cluster(2..3, 0)])
        };
        assert_eq!(offsets(&scene(484)), Some(vec![0, -1, 0]));
        assert_eq!(held(&scene(484)), Some(vec![true, true, false]));
        assert_eq!(written(&scene(484)), Some(Vec::new()));
        // そろえられるときは今のままにしない。
        assert_eq!(offsets(&scene(485)), Some(vec![0, 0, 0]));
        assert_eq!(held(&scene(485)), Some(vec![false, false, false]));
        assert_eq!(written(&scene(485)), Some(vec![(2, None)]));
    }

    /// 狙いを持たないまとまり。
    fn unaimed(notes: Range<usize>) -> QuantizeCluster {
        QuantizeCluster { notes, aim: None }
    }

    #[test]
    fn uneven_clusters_are_held_when_there_is_no_solution() {
        // 1 つめは曲の頭 (0 フレーム)、2 つめは伸ばせない短い音符。 2・3 つめは前の補正で 20 動いている。
        let notes = vec![
            note(1, 0, 300),
            valued(note(2, 300, 340), 320, 40),
            valued(note(3, 340, 640), 360, 300),
        ];
        let result = plan(&notes, 3000, &[cluster(0..2, 20), unaimed(2..3)]);
        assert_eq!(offsets(&result), Some(vec![0, 20, 20]));
        assert_eq!(held(&result), Some(vec![true, true, true]));
        assert_eq!(written(&result), Some(Vec::new()));
    }

    #[test]
    fn clusters_that_stay_even_move_while_uneven_ones_are_held() {
        // 1・3 つめは伸ばせない短い音符。 3・4 つめは前の補正で 20 動いている。 5 つめは離れている。
        let notes = vec![
            note(1, 960, 1000),
            note(2, 1000, 1300),
            valued(note(3, 1300, 1340), 1320, 40),
            valued(note(4, 1340, 1640), 1360, 300),
            note(5, 2000, 2300),
        ];
        let clusters = [
            unaimed(0..1),
            cluster(1..3, 0),
            unaimed(3..4),
            cluster(4..5, 40),
        ];
        let result = plan(&notes, 3000, &clusters);
        assert_eq!(offsets(&result), Some(vec![0, 0, 20, 20, 40]));
        assert_eq!(held(&result), Some(vec![true, true, true, true, false]));
        assert_eq!(written(&result), Some(vec![(5, Some((2040, 300)))]));
    }

    #[test]
    fn the_limit_beside_a_fixed_note_allows_zero_to_the_frame() {
        // A の下限は 175、長い間の G は 10。 手で決めた B の聞こえる開始が y なら、A の限界は y − 1185。
        let hand = |y: i64, valued_before: bool| {
            let mut notes = song(&[(1000, 1300), (1400, 1700)]);
            if valued_before {
                notes[0] = valued(notes[0].clone(), 900, 300);
            }
            placed_by_hand(&mut notes, 1, y, 300);
            offsets(&plan(&notes, 3000, &each(&[0, 0]))).map(|x| x[0])
        };
        // 前の補正で -100 の A を狙い 0 に戻す。 限界が 0 を許せば戻り、1 フレームの差で許さなければ残る。
        assert_eq!(hand(1185, true), Some(0));
        assert_eq!(hand(1184, true), Some(-1));
        // 今の動く量が 0 なら、限界を 0 まで広げる。
        assert_eq!(hand(1184, false), Some(0));
        // 今のままの B (無音) が P1 の開始 b にあれば、A の限界は b − 1185。
        let kept = |b: i64| {
            let notes = vec![
                valued(note(1, 1000, 1300), 900, 300),
                valued(note(2, 1400, 1700), b, 300),
            ];
            offsets(&plan(&notes, 3000, &[cluster(0..1, 0), unaimed(1..2)])).map(|x| x[0])
        };
        assert_eq!(kept(1185), Some(0));
        assert_eq!(kept(1184), Some(-1));
    }

    #[test]
    fn a_rerun_beside_a_hand_placed_note_can_stay_at_the_limit() {
        // design doc の例。 B の聞こえる開始 1150 は、A の下限と G を残せない。
        let mut notes = song(&[(1000, 1300), (1400, 1700)]);
        placed_by_hand(&mut notes, 1, 1150, 300);
        let direct = plan(&notes, 3000, &each(&[0, 0]));
        assert_eq!(offsets(&direct), Some(vec![0, 0]));
        assert_eq!(written(&direct), Some(Vec::new()));
        let first = plan(&notes, 3000, &each(&[-100, 0]));
        assert_eq!(written(&first), Some(vec![(1, Some((900, 300)))]));
        let once = applied(&notes, &first.expect("解がある"));
        let again = plan(&once, 3000, &each(&[0, 0]));
        assert_eq!(offsets(&again), Some(vec![-35, 0]));
        assert_eq!(held(&again), Some(vec![false, false]));
        assert_eq!(written(&again), Some(vec![(1, Some((965, 300)))]));
    }

    #[test]
    fn a_rerun_after_a_hand_move_keeps_the_note_beyond_the_limit() {
        // A を 20 動かした後で、B を手で 1185 に置く。 A の聞こえる長さは 155 になり、下限の 175 の外である。
        let fresh = song(&[(1000, 1300), (1400, 1700)]);
        let first = plan(&fresh, 3000, &each(&[20, 0]));
        assert_eq!(written(&first), Some(vec![(1, Some((1020, 300)))]));
        let mut once = applied(&fresh, &first.expect("解がある"));
        placed_by_hand(&mut once, 1, 1185, 300);
        let again = plan(&once, 3000, &each(&[100, 0]));
        assert_eq!(offsets(&again), Some(vec![20, 0]));
        assert_eq!(held(&again), Some(vec![false, false]));
        // 値を消してからだと、下限の長さになる 0 までしか行けない。
        let direct = plan(&cleared(&once), 3000, &each(&[100, 0]));
        assert_eq!(offsets(&direct), Some(vec![0, 0]));
    }

    #[test]
    fn a_rerun_after_a_split_keeps_the_short_piece() {
        // A [1000,1600) と C に 0・-275 をかけると、A の長さは下限の 325 になる。
        let whole = song(&[(1000, 1600), (1600, 1900)]);
        let first = plan(&whole, 3000, &each(&[0, -275]));
        assert_eq!(offsets(&first), Some(vec![0, -275]));
        assert_eq!(written(&first), Some(vec![(2, Some((1325, 300)))]));
        // A を 1300 で分けた後の版 (分割の計画が書く値)。 後ろの片の長さ 150 は、下限の 175 の外である。
        let split = vec![
            valued(note(1, 1000, 1300), 1000, 175),
            valued(note(2, 1300, 1600), 1175, 150),
            valued(note(3, 1600, 1900), 1325, 300),
        ];
        let rerun = |notes: &[Note]| offsets(&plan(notes, 3000, &each(&[0, 0, -275])));
        assert_eq!(rerun(&split), Some(vec![0, 0, -150]));
        assert_eq!(rerun(&cleared(&split)), Some(vec![0, 0, -125]));
        // C を手で 1500 に置いても同じで、C の聞こえる位置は変わらない。
        let mut moved = split.clone();
        placed_by_hand(&mut moved, 2, 1500, 300);
        assert_eq!(rerun(&moved), Some(vec![0, 0, -150]));
        assert_eq!(rerun(&cleared(&moved)), Some(vec![0, 0, -125]));
    }

    #[test]
    fn a_rerun_can_move_a_note_that_a_fresh_plan_holds() {
        // A の出だしの後は有声でないので、A は伸ばせない。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (50, FrameClass::Voiced, -10.0),
                (30, FrameClass::Unvoiced, -20.0),
                (420, FrameClass::Voiced, -10.0),
                (1500, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let fresh = song(&[(1000, 1080), (1080, 1500)]);
        let first = plan_with(&fresh, &frames, 3000, &each(&[-50, -50]));
        assert_eq!(
            written(&first),
            Some(vec![(1, Some((950, 80))), (2, Some((1030, 420)))])
        );
        let mut once = applied(&fresh, &first.expect("解がある"));
        placed_by_hand(&mut once, 1, 1030, 420);
        let again = plan_with(&once, &frames, 3000, &each(&[0, 0]));
        assert_eq!(offsets(&again), Some(vec![-50, -50]));
        assert_eq!(held(&again), Some(vec![false, false]));
        // 値を消した版では、A は手で決めた B に引かれてずれているので今のままになる。
        let direct = plan_with(&cleared(&once), &frames, 3000, &each(&[0, 0]));
        assert_eq!(offsets(&direct), Some(vec![0, 0]));
        assert_eq!(held(&direct), Some(vec![true, false]));
    }

    #[test]
    fn no_frames_or_bad_clusters_have_no_plan() {
        let notes = song(&[(1000, 1300), (1400, 1700)]);
        let params = TimeMapParams::default();
        let ordered = phrases(notes.clone());
        assert_eq!(
            plan_quantizes(&input(&ordered, None, 3000, &params), &each(&[0, 0])),
            None
        );
        let bad: [Vec<QuantizeCluster>; 6] = [
            Vec::new(),
            vec![cluster(0..1, 0)],
            vec![cluster(1..2, 0)],
            vec![cluster(0..2, 0), cluster(1..2, 0)],
            vec![cluster(0..3, 0)],
            vec![cluster(0..1, 0), cluster(1..1, 0), cluster(1..2, 0)],
        ];
        for clusters in bad {
            assert_eq!(plan(&notes, 3000, &clusters), None, "{clusters:?}");
        }
        assert_eq!(
            offsets(&plan(&notes, 3000, &[cluster(0..2, 0)])),
            Some(vec![0, 0])
        );
        // フレーズの間で順が違う。
        let frames = frames_of(&notes, 3000);
        let reversed: Vec<Arc<Phrase>> = [notes[1].clone(), notes[0].clone()]
            .into_iter()
            .flat_map(|x| phrases(vec![x]))
            .collect();
        assert_eq!(
            plan_quantizes(
                &input(&reversed, Some(&frames), 3000, &params),
                &each(&[0, 0])
            ),
            None
        );
    }

    #[test]
    fn an_empty_track_has_an_empty_plan() {
        assert_eq!(
            plan(&[], 1000, &[]),
            Some(QuantizePlan {
                quantizes: Vec::new(),
                notes: Vec::new(),
            })
        );
        assert_eq!(plan(&[], 1000, &each(&[0])), None);
    }

    #[test]
    fn steps_always_contain_zero() {
        let params = TimeMapParams::default();
        let lengths = lengths(&params, SAMPLE_RATE);
        let mut rng = Rng(0x1F83_D9AB_FB41_BD6B);
        let (mut built, mut with_consonant, mut checked) = (0, 0, 0);
        for round in 0..400 {
            let scene = random_scene(&mut rng);
            let analysis = scene.build_frames();
            let paints: Vec<_> = (0..analysis.len())
                .step_by(5)
                .map(|start| (start..start + 5, 5800.0 + rng.below(401) as f64))
                .collect();
            let analysis = with_f0(&analysis, &paints);
            let mut notes = build_notes(&scene.notes);
            for note in &mut notes {
                if rng.below(3) == 0 {
                    let start = note.src.start.0 as i64 + rng.below(401) as i64 - 200;
                    *note = valued(note.clone(), start, note.src.len().0);
                }
            }
            let clusters: Vec<QuantizeCluster> = (0..notes.len())
                .map(|i| QuantizeCluster {
                    notes: i..i + 1,
                    aim: (rng.below(4) != 0).then(|| rng.below(401) as i64 - 200),
                })
                .collect();
            let refs: Vec<&Note> = notes.iter().collect();
            with_consonant += layout_track(&refs, &analysis, scene.source_len(), &lengths)
                .notes
                .iter()
                .filter(|x| x.voiced_consonant_len > 0)
                .count();
            let count = notes.len();
            let phrases = phrases(notes);
            let problem = build_problem(
                &input(&phrases, Some(&analysis), scene.source_len(), &params),
                &clusters,
            );
            assert!(problem.is_some(), "round {round}");
            let Some(problem) = problem else { continue };
            built += 1;
            let steps = problem.limits(&clusters).steps;
            assert_eq!(steps.len(), count.saturating_sub(1), "round {round}");
            for step in &steps {
                assert!(step.lo <= 0 && 0 <= step.hi, "round {round}: {step:?}");
                checked += 1;
            }
        }
        assert_eq!(built, 400);
        assert!(with_consonant >= 20, "{with_consonant}");
        assert!(checked >= 500, "{checked}");
    }
}
