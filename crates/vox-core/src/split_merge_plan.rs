//! 分割と結合の操作の計画。 design doc (Phase 3 の 2 回目) の `### 操作の共通の決まり: 操作の計画` と、design doc
//! (Phase 3 の 4 回目) の `### 分割・結合・発音位置の修正・ドラッグ`。
//!
//! 版と解析のフレームの値から、コマンドと、コマンドが書く `timing.quantize` と `timing.manual` の値を決める。 段は
//! 2 つある。
//! - 自動の値の段: トラックに自動の値があるときだけ行う。 自動の値だけで決まる配置 (P1) で触った音符の新しい端を
//!   写し、その値にする。 触った音符の端が写した値と、ほかの音符の端が前の P1 と一致しなければ、操作できない。
//!   触らない音符の、P1 とずれた自動の値は、操作の前の版で P1 に合わせる (`settled_untouched`)。
//! - 手の値の段: 自動の値を決めた版に当てる。 基準にするのは、今の版の時間マップ (M0) である。
//!
//! 音符の端は、操作を当てた版を `PlacementSolver` で解いて調べ、別の式では求めない。

use std::collections::HashSet;

use vox_model::{
    FrameCount, NoteId, OutputSpan, PlacementSolver, SourceFrame, SourceRange, TimeMap,
    TimeMapInput, TrackFrame, TrackId, VocalAnalysis, resolve_quantized_time_map, settle_quantizes,
};

use crate::command::Command;
use crate::note_edit;

/// トラック `track` の音符 `note` を `at` で分けるコマンド。 `analysis` はトラックの解析結果で、`input` は
/// その時間マップの材料と M0 (解析のフレームの値があるときだけ)。
///
/// 自動の値も手で決めた音符もないトラックでは、値を書かないコマンドで、`input` は見ない。 どちらかがあるトラックでは、
/// すべての音符の端の出力時刻が変わらないときだけコマンドを返し、`input` がなければ返さない。 自動の値があるトラック
/// では、分けた 2 つの自動の値 (値なしも含む) をコマンドに必ず持たせる。
pub(crate) fn plan_split(
    track: TrackId,
    analysis: &VocalAnalysis,
    input: Option<(&TimeMapInput, &TimeMap)>,
    note: NoteId,
    at: SourceFrame,
) -> Option<Command> {
    let command = |timings, quantizes, settled| Command::SplitNote {
        track,
        note,
        at,
        timings,
        quantizes,
        settled,
    };
    let quantized = has_quantize(analysis);
    if !quantized && !has_hand_placed(analysis) {
        return note_edit::split_note(analysis, note, at, None, None, &[])
            .map(|_| command(None, None, Vec::new()));
    }

    let (input, m0) = input?;
    let quantizes = if quantized {
        Some(split_quantizes(analysis, input, note, at)?)
    } else {
        None
    };
    let settled = settled_untouched(input, &HashSet::from([note]));
    let index = m0.notes().iter().position(|placed| placed.id == note)?;
    // 分けた 2 つの端は、もとの音符の M0 の始まり、`at` を M0 で写して丸めた境、M0 の終わり
    let boundary = m0.output_at(at.0 as f64).round() as i64;
    let ends = split_span(m0.notes()[index].span, TrackFrame(boundary));
    let mut expected: Vec<OutputSpan> = m0.notes().iter().map(|placed| placed.span).collect();
    expected.splice(index..=index, ends);
    let keeps_ends = |timings| {
        note_edit::split_note(analysis, note, at, timings, quantizes, &[])
            .and_then(|edited| solve_spans(input, &edited))
            .is_some_and(|spans| spans == expected)
    };
    // 値を渡さない分割は、手で決めた音符には使えない (`split_note` が拒む)
    if keeps_ends(None) {
        return Some(command(None, quantizes, settled));
    }
    keeps_ends(Some(ends)).then(|| command(Some(ends), quantizes, settled))
}

/// 分割の自動の値の段。 分けた 2 つの音符の自動の値。 P1 の端を保てないときと、長さ 0 の端ができるときは `None`。
fn split_quantizes(
    analysis: &VocalAnalysis,
    input: &TimeMapInput,
    note: NoteId,
    at: SourceFrame,
) -> Option<[Option<OutputSpan>; 2]> {
    let current = PlacementSolver::new(input)?;
    let index = current
        .notes()
        .iter()
        .position(|limits| limits.id == note)?;
    let src = current.notes()[index].src;
    if at <= src.start || src.end <= at {
        return None;
    }
    let p1 = resolve_quantized_time_map(input);
    let boundary = p1.output_at(at.0 as f64).round() as i64;
    let ends = split_span(current.home()[index], TrackFrame(boundary));
    if ends.iter().any(|end| end.len.0 == 0) {
        return None;
    }
    let [front, back] = ends;
    let quantizes = [
        quantize_of(
            front,
            SourceRange {
                start: src.start,
                end: at,
            },
        ),
        quantize_of(
            back,
            SourceRange {
                start: at,
                end: src.end,
            },
        ),
    ];
    let mut expected = current.home().to_vec();
    expected.splice(index..=index, ends);
    // P1 は手の値に依らない。 手の値を持つ音符も分けられるように、端を仮の手の値として渡す
    let edited = note_edit::split_note(analysis, note, at, Some(ends), Some(quantizes), &[])?;
    let kept = solver_of(input, &edited)?.home() == expected;
    kept.then_some(quantizes)
}

/// 触らない音符の、P1 とずれた自動の値の直し (`settle_quantizes`)。 操作の前の版で求め、触る音符 `touched` を除く。
/// 自動の値の段を通る操作は触らない音符の P1 を変えないので、前の版の値でよい。 自動の値がなければ空。
pub(crate) fn settled_untouched(
    input: &TimeMapInput,
    touched: &HashSet<NoteId>,
) -> Vec<(NoteId, Option<OutputSpan>)> {
    let mut settled = settle_quantizes(input);
    settled.retain(|(id, _)| !touched.contains(id));
    settled
}

/// 結合の計画の結果。
#[derive(Debug, Clone, PartialEq)]
pub enum MergeDecision {
    /// 結合できる。 適用するコマンド。
    Merge(Command),
    /// まとめられる列はあるが、後ろの手で決めた音符が値の位置から遠ざかるか、曲の終わりとの間が 0 フレームで、
    /// まとめた音符自身を書く位置に置けないため、結合できない。
    MovesHandPlacedNote,
}

/// トラック `track` の音符 `notes` のうち、接して並ぶ列を 1 つずつにまとめる計画。 `analysis` と `input` は
/// `plan_split` と同じ。 `notes` の中の知らない識別子はコマンドに入れない。 まとめる列がなければ `None`。
///
/// 自動の値も手で決めた音符もないトラックでは、値を書かないコマンドで、`input` は見ない。 どちらかがあるトラックでは、
/// `input` がなければ `None`。
///
/// 自動の値があるトラックでは、まず、すべての列に自動の値の段を当てる。 端を保てない列があれば `None`。 列ごとの
/// 自動の値 (値なしも含む) をコマンドに必ず持たせる。
///
/// 次に手の値の段で、列を前から 1 つずつまとめ、どの列も規則 1〜4 か「結合の例外」を満たすときだけコマンドを返す。
/// どちらも満たせない列があれば、残りの列は調べずに `MergeDecision::MovesHandPlacedNote` を返す。 手で決めた音符を
/// 含む列には、必ず手の値を付ける (付けないと、コマンドはその音符で列を切る)。
pub(crate) fn plan_merge(
    track: TrackId,
    analysis: &VocalAnalysis,
    input: Option<(&TimeMapInput, &TimeMap)>,
    notes: &[NoteId],
) -> Option<MergeDecision> {
    let known: HashSet<NoteId> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| note.id)
        .collect();
    let notes: Vec<NoteId> = notes
        .iter()
        .copied()
        .filter(|id| known.contains(id))
        .collect();
    let selected: HashSet<NoteId> = notes.iter().copied().collect();
    let command = |timings, quantizes, settled| Command::MergeNotes {
        track,
        notes,
        timings,
        quantizes,
        settled,
    };
    let quantized = has_quantize(analysis);
    if !quantized && !has_hand_placed(analysis) {
        return note_edit::merge_notes(analysis, &selected, &[], &[], &[])
            .map(|_| MergeDecision::Merge(command(Vec::new(), Vec::new(), Vec::new())));
    }

    let (input, m0) = input?;
    let runs = note_edit::merge_runs(analysis, &selected);
    if runs.is_empty() {
        return None;
    }
    // 自動の値の段は手の値に依らない。 後ろの列の失敗を `MovesHandPlacedNote` にしないように、先にすべて調べる
    let quantizes = if quantized {
        merge_quantizes(input, &runs)?
    } else {
        Vec::new()
    };
    let mut current = Joined {
        solver: PlacementSolver::new(input)?,
        manuals: analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .map(|note| note.timing.manual)
            .collect(),
        spans: m0.notes().iter().map(|note| note.span).collect(),
    };
    let mut timings = Vec::new();
    for (number, run) in runs.iter().enumerate() {
        let quantize = quantizes.get(number).and_then(|&(_, value)| value);
        let Some((merged, timing)) = merge_run(input, &current, run, quantize)? else {
            return Some(MergeDecision::MovesHandPlacedNote);
        };
        timings.extend(timing.map(|timing| (run[0], timing)));
        current = merged;
    }
    let touched = runs.iter().flatten().copied().collect();
    let settled = settled_untouched(input, &touched);
    // 版を作るのは 1 回だけ。 作れない値があれば、コマンドを返さない
    note_edit::merge_notes(analysis, &selected, &timings, &quantizes, &settled)?;
    Some(MergeDecision::Merge(command(timings, quantizes, settled)))
}

/// 結合の自動の値の段。 列を前から 1 つずつまとめ、(列の先頭の音符の識別子, まとめた音符の自動の値) を返す。
/// P1 の端を保てない列があれば `None`。
fn merge_quantizes(
    input: &TimeMapInput,
    runs: &[Vec<NoteId>],
) -> Option<Vec<(NoteId, Option<OutputSpan>)>> {
    let mut solver = PlacementSolver::new(input)?;
    let mut quantizes = Vec::with_capacity(runs.len());
    for run in runs {
        let index = solver.notes().iter().position(|note| note.id == run[0])?;
        let range = index..index + run.len();
        let value = union_of(&solver.home()[range.clone()])?;
        let src = SourceRange {
            start: solver.notes()[index].src.start,
            end: solver.notes()[range.end - 1].src.end,
        };
        let quantize = quantize_of(value, src);
        let mut expected = solver.home().to_vec();
        expected.splice(range.clone(), [value]);
        solver = solver.join_notes(range, input, quantize)?;
        if solver.home() != expected {
            return None;
        }
        quantizes.push((run[0], quantize));
    }
    Some(quantizes)
}

/// 列を前からまとめていく途中の版。 版そのものは作らず、解くのに使うものだけを持つ。
struct Joined {
    solver: PlacementSolver,
    /// 音符ごとの手の値。
    manuals: Vec<Option<OutputSpan>>,
    /// 配置。 次にまとめる列の M0 になる。
    spans: Vec<OutputSpan>,
}

/// `current` の列 `run` をまとめた版と、まとめた音符に書く手の値。 `quantize` は、まとめた音符の自動の値。
/// 版を解く材料を作れなければ `None`。 規則 1〜4 も「結合の例外」も満たせなければ、内側が `None`。
fn merge_run(
    input: &TimeMapInput,
    current: &Joined,
    run: &[NoteId],
    quantize: Option<OutputSpan>,
) -> Option<Option<(Joined, Option<OutputSpan>)>> {
    let notes = current.solver.notes();
    let index = notes.iter().position(|note| note.id == run[0])?;
    let range = index..index + run.len();
    let hand_placed = current.manuals[range.clone()].iter().any(Option::is_some);
    // 規則 1: まとめた音符の端は、列の最初の始まりから最後の終わりまで
    let value = union_of(&current.spans[range.clone()])?;
    let mut expected = current.spans.clone();
    expected.splice(range.clone(), [value]);
    let solver = current.solver.join_notes(range.clone(), input, quantize)?;
    let mut manuals = current.manuals.clone();
    manuals.splice(range, [None]);

    // 手で決めた音符を含む列は値を書く (規則 2)。 ほかは、書かずに済めば書かない (規則 3)
    let timings = [(!hand_placed).then_some(None), Some(Some(value))];
    for timing in timings.into_iter().flatten() {
        manuals[index] = timing;
        let spans = solver.solve(&manuals);
        if spans == expected || is_merge_exception(&manuals, &expected, &spans, index) {
            let merged = Joined {
                solver,
                manuals,
                spans,
            };
            return Some(Some((merged, timing)));
        }
    }
    Some(None)
}

/// design doc の「結合の例外」。 `manuals` はまとめた版の手の値、`spans` はその配置、`expected` は規則 1・4 の端で、
/// `index` はまとめた音符の番号。
///
/// まとめた音符のほかの手で決めた音符のうち、開始が M0 から動いた最も前のもの (R) が、値の位置へ近づく向きに動いて
/// 越えず、R がまとめた音符より後ろなら、まとめた音符の開始とそれより前の端が M0 と同じであること。
fn is_merge_exception(
    manuals: &[Option<OutputSpan>],
    expected: &[OutputSpan],
    spans: &[OutputSpan],
    index: usize,
) -> bool {
    let moved = manuals
        .iter()
        .zip(expected.iter().zip(spans))
        .enumerate()
        .filter(|&(position, _)| position != index)
        .find_map(|(position, (manual, (before, after)))| {
            let value = manual.as_ref()?.start;
            (before.start != after.start).then_some((position, before.start, after.start, value))
        });
    let Some((position, from, to, value)) = moved else {
        return false;
    };
    let toward_value = (from.0.min(value.0)..=from.0.max(value.0)).contains(&to.0);
    let keeps_front =
        || spans[index].start == expected[index].start && spans[..index] == expected[..index];
    toward_value && (position < index || keeps_front())
}

/// 自動の値を持つ音符が 1 つでもあるか。
pub(crate) fn has_quantize(analysis: &VocalAnalysis) -> bool {
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .any(|note| note.timing.quantize.is_some())
}

/// 元音源の範囲が `src` の音符を、出力の `end` に置くための自動の値。 開始も長さも `src` と同じなら、値は要らない
/// (`None`)。 `src` は、音源の長さで切ったもの (`NoteLimits::src`)。
pub(crate) fn quantize_of(end: OutputSpan, src: SourceRange) -> Option<OutputSpan> {
    let same = i128::from(end.start.0) == i128::from(src.start.0) && end.len == src.len();
    (!same).then_some(end)
}

/// 続いて並ぶ端 `spans` の、最初の始まりから最後の終わりまで。 `spans` が空か、終わりが始まりより前なら `None`。
fn union_of(spans: &[OutputSpan]) -> Option<OutputSpan> {
    let (head, tail) = (spans.first()?, spans.last()?);
    let end = tail.start.0.saturating_add_unsigned(tail.len.0);
    Some(OutputSpan {
        start: head.start,
        len: FrameCount(u64::try_from(end.saturating_sub(head.start.0)).ok()?),
    })
}

/// 手で決めた音符が 1 つでもあるか。
pub(crate) fn has_hand_placed(analysis: &VocalAnalysis) -> bool {
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .any(|note| note.timing.manual.is_some())
}

/// `span` を `boundary` で分けた前後。 `boundary` が始まりか終わりなら、片方の長さが 0 になる。
pub(crate) fn split_span(span: OutputSpan, boundary: TrackFrame) -> [OutputSpan; 2] {
    let end = span.start.0.saturating_add_unsigned(span.len.0);
    let len = |from: i64, to: i64| FrameCount(u64::try_from(to.saturating_sub(from)).unwrap_or(0));
    [
        OutputSpan {
            start: span.start,
            len: len(span.start.0, boundary.0),
        },
        OutputSpan {
            start: boundary,
            len: len(boundary.0, end),
        },
    ]
}

/// 解析結果を `edited` にした版の口。 ほかの材料は `input` のものを使う。
fn solver_of(input: &TimeMapInput, edited: &VocalAnalysis) -> Option<PlacementSolver> {
    PlacementSolver::new(&TimeMapInput {
        phrases: &edited.phrases,
        ..input.clone()
    })
}

/// 解析結果を `edited` にした版の、音符ごとの端 (元音源時刻の順)。 ほかの材料は `input` のものを使う。
fn solve_spans(input: &TimeMapInput, edited: &VocalAnalysis) -> Option<Vec<OutputSpan>> {
    let solver = solver_of(input, edited)?;
    let manuals: Vec<Option<OutputSpan>> = edited
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| note.timing.manual)
        .collect();
    Some(solver.solve(&manuals))
}
