//! 分割の操作の計画。 design doc (Phase 3 の 2 回目) の `### 操作の共通の決まり: 操作の計画`。
//!
//! 版と解析のフレームの値から、コマンドと、コマンドが書く `timing.manual` の値を決める。 基準にするのは、今の版の
//! 時間マップ (M0) である。 音符の端は、操作を当てた版を `PlacementSolver` で解いて調べ、別の式では求めない。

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
    };
    let hand_placed = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .any(|note| note.timing.manual.is_some());
    if !hand_placed {
        return note_edit::split_note(analysis, note, at, None).map(|_| command(None));
    }

    let (input, m0) = input?;
    let index = m0.notes().iter().position(|placed| placed.id == note)?;
    // 分けた 2 つの端は、もとの音符の M0 の始まり、`at` を M0 で写して丸めた境、M0 の終わり
    let boundary = m0.output_at(at.0 as f64).round() as i64;
    let ends = split_span(m0.notes()[index].span, TrackFrame(boundary));
    let mut expected: Vec<OutputSpan> = m0.notes().iter().map(|placed| placed.span).collect();
    expected.splice(index..=index, ends);
    let keeps_ends = |timings| {
        note_edit::split_note(analysis, note, at, timings)
            .and_then(|edited| solve_spans(input, &edited))
            .is_some_and(|spans| spans == expected)
    };
    // 値を渡さない分割は、手で決めた音符には使えない (`split_note` が拒む)
    if keeps_ends(None) {
        return Some(command(None));
    }
    keeps_ends(Some(ends)).then(|| command(Some(ends)))
}

/// `span` を `boundary` で分けた前後。 `boundary` が始まりか終わりなら、片方の長さが 0 になる。
fn split_span(span: OutputSpan, boundary: TrackFrame) -> [OutputSpan; 2] {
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
