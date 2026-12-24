//! 分割と結合の操作の計画。 design doc (Phase 3 の 2 回目) の `### 操作の共通の決まり: 操作の計画`。
//!
//! 版と解析のフレームの値から、コマンドと、コマンドが書く `timing.manual` の値を決める。 基準にするのは、今の版の
//! 時間マップ (M0) である。 音符の端は、操作を当てた版を `PlacementSolver` で解いて調べ、別の式では求めない。

use std::collections::HashSet;

use vox_model::{
    FrameCount, NoteId, OutputSpan, PlacementSolver, SourceFrame, TimeMap, TimeMapInput,
    TrackFrame, TrackId, VocalAnalysis,
};

use crate::command::Command;
use crate::note_edit;

/// トラック `track` の音符 `note` を `at` で分けるコマンド。 `analysis` はトラックの解析結果で、`input` は
/// その時間マップの材料と M0 (解析のフレームの値があるときだけ)。
///
/// 手で決めた音符がないトラックでは、値を書かないコマンドで、`input` は見ない。 あるトラックでは、すべての音符の
/// 端の出力時刻が変わらないときだけコマンドを返し、`input` がなければ返さない。
pub(crate) fn plan_split(
    track: TrackId,
    analysis: &VocalAnalysis,
    input: Option<(&TimeMapInput, &TimeMap)>,
    note: NoteId,
    at: SourceFrame,
) -> Option<Command> {
    let command = |timings| Command::SplitNote {
        track,
        note,
        at,
        timings,
        quantizes: None,
    };
    if !has_hand_placed(analysis) {
        return note_edit::split_note(analysis, note, at, None, None).map(|_| command(None));
    }

    let (input, m0) = input?;
    let index = m0.notes().iter().position(|placed| placed.id == note)?;
    // 分けた 2 つの端は、もとの音符の M0 の始まり、`at` を M0 で写して丸めた境、M0 の終わり
    let boundary = m0.output_at(at.0 as f64).round() as i64;
    let ends = split_span(m0.notes()[index].span, TrackFrame(boundary));
    let mut expected: Vec<OutputSpan> = m0.notes().iter().map(|placed| placed.span).collect();
    expected.splice(index..=index, ends);
    let keeps_ends = |timings| {
        note_edit::split_note(analysis, note, at, timings, None)
            .and_then(|edited| solve_spans(input, &edited))
            .is_some_and(|spans| spans == expected)
    };
    // 値を渡さない分割は、手で決めた音符には使えない (`split_note` が拒む)
    if keeps_ends(None) {
        return Some(command(None));
    }
    keeps_ends(Some(ends)).then(|| command(Some(ends)))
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
/// 手で決めた音符がないトラックでは、値を書かないコマンドで、`input` は見ない。 あるトラックでは、列を前から 1 つずつ
/// まとめ、どの列も規則 1〜4 か「結合の例外」を満たすときだけコマンドを返し、`input` がなければ `None`。 どちらも
/// 満たせない列があれば、残りの列は調べずに `MergeDecision::MovesHandPlacedNote` を返す。 手で決めた音符を含む列には、
/// 必ず値を付ける (付けないと、コマンドはその音符で列を切る)。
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
    let command = |timings| Command::MergeNotes {
        track,
        notes,
        timings,
        quantizes: Vec::new(),
    };
    if !has_hand_placed(analysis) {
        return note_edit::merge_notes(analysis, &selected, &[], &[])
            .map(|_| MergeDecision::Merge(command(Vec::new())));
    }

    let (input, m0) = input?;
    let runs = note_edit::merge_runs(analysis, &selected);
    if runs.is_empty() {
        return None;
    }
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
    for run in runs {
        let Some((merged, timing)) = merge_run(input, &current, &run)? else {
            return Some(MergeDecision::MovesHandPlacedNote);
        };
        timings.extend(timing.map(|timing| (run[0], timing)));
        current = merged;
    }
    // 版を作るのは 1 回だけ。 作れない値があれば、コマンドを返さない
    note_edit::merge_notes(analysis, &selected, &timings, &[])?;
    Some(MergeDecision::Merge(command(timings)))
}

/// 列を前からまとめていく途中の版。 版そのものは作らず、解くのに使うものだけを持つ。
struct Joined {
    solver: PlacementSolver,
    /// 音符ごとの手の値。
    manuals: Vec<Option<OutputSpan>>,
    /// 配置。 次にまとめる列の M0 になる。
    spans: Vec<OutputSpan>,
}

/// `current` の列 `run` をまとめた版と、まとめた音符に書く値。 版を解く材料を作れなければ `None`。 規則 1〜4 も
/// 「結合の例外」も満たせなければ、内側が `None`。
fn merge_run(
    input: &TimeMapInput,
    current: &Joined,
    run: &[NoteId],
) -> Option<Option<(Joined, Option<OutputSpan>)>> {
    let notes = current.solver.notes();
    let index = notes.iter().position(|note| note.id == run[0])?;
    let range = index..index + run.len();
    let hand_placed = current.manuals[range.clone()].iter().any(Option::is_some);
    // 規則 1: まとめた音符の端は、列の最初の始まりから最後の終わりまで
    let start = current.spans[index].start;
    let tail = current.spans[range.end - 1];
    let end = tail.start.0.saturating_add_unsigned(tail.len.0);
    let value = OutputSpan {
        start,
        len: FrameCount(u64::try_from(end.saturating_sub(start.0)).ok()?),
    };
    let mut expected = current.spans.clone();
    expected.splice(range.clone(), [value]);
    let solver = current.solver.join_notes(range.clone(), input, None)?;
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

/// 解析結果を `edited` にした版の、音符ごとの端 (元音源時刻の順)。 ほかの材料は `input` のものを使う。
fn solve_spans(input: &TimeMapInput, edited: &VocalAnalysis) -> Option<Vec<OutputSpan>> {
    let solver = PlacementSolver::new(&TimeMapInput {
        phrases: &edited.phrases,
        ..input.clone()
    })?;
    let manuals: Vec<Option<OutputSpan>> = edited
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| note.timing.manual)
        .collect();
    Some(solver.solve(&manuals))
}
