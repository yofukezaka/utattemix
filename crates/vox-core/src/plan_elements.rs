//! 再生の計画の要素 (出力時刻の範囲と元音源時刻の範囲の両方を持つ) と、要素の列だけから決まる処理。 書き出しの音を
//! 作る処理 (`export_audio`) も、同じ要素を使う。
//!
//! ひと続き (run) は、計画の要素を、対応のずれが 0 の境で区切った 1 つ分。 切り替えの単位は、鳴らしている列と計画の
//! 両方で要素の境になり、出力時刻と元音源時刻の対応も一致する所で区切る。

use std::ops::Range;
use std::sync::Arc;

use vox_model::{
    AnalysisHash, FrameCount, OutputSpan, PitchMarksHash, SourceHash, SourceRange, TrackFrame,
};

use crate::render_work::{ElementKey, ElementWork};

/// ある版の計画の要素 1 つ。
#[derive(Clone)]
pub(crate) struct PlanElement {
    pub output: OutputSpan,
    pub source: SourceRange,
    pub kind: PlanKind,
}

#[derive(Clone)]
pub(crate) enum PlanKind {
    /// 音源をそのまま参照する。
    Source,
    /// 元の位置の音源の置き場。 `failed` が真ならレンダリングの失敗、偽なら解析のフレームの値かピッチマークがない。
    Fallback { failed: bool },
    /// レンダリングする。 `key` は `work` と `inputs` と要素の範囲から作った値。 `work` はフレーズの `Arc` を持つので、
    /// 次の計画が同じ `Arc` のフレーズを見つければ、そのフレーズの値は変わっていない (持っている間は、`Arc` が指す値の
    /// 持ち主は別の値で置き換えられない)。
    Render {
        key: Arc<ElementKey>,
        work: ElementWork,
        inputs: KeyInputs,
    },
}

/// レンダリングのキーの、フレーズと範囲以外の入力。
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct KeyInputs {
    pub source: SourceHash,
    pub analysis: AnalysisHash,
    pub pitch_marks: PitchMarksHash,
    pub sample_rate: u32,
    pub method: &'static str,
}

/// 境の対応。 計画は出力の長さが 0 の要素を除くので、前の要素の元音源の終わりと、後ろの要素の元音源の始まりは違う
/// ことがある。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Boundary {
    pub output: i64,
    pub source_before: u64,
    pub source_after: u64,
}

impl Boundary {
    /// 出力時刻 `before_output`・元音源時刻 `before` の要素と、その直後の、元音源時刻 `after` の要素の境。
    pub(crate) fn between(
        before_output: OutputSpan,
        before: SourceRange,
        after: SourceRange,
    ) -> Boundary {
        Boundary {
            output: end_of(before_output),
            source_before: before.end.0,
            source_after: after.start.0,
        }
    }

    /// 対応のずれが 0 か (出力時刻と、前後の元音源時刻がすべて同じ)。
    fn is_unshifted(self) -> bool {
        u64::try_from(self.output) == Ok(self.source_before)
            && self.source_before == self.source_after
    }
}

/// 出力時刻の範囲の終わり (含まない)。
fn end_of(output: OutputSpan) -> i64 {
    output.start.0 + output.len.0 as i64
}

/// 範囲 `range` (元音源時刻) を、ずれなしで置いたときの出力時刻の範囲。
pub(crate) fn span_of(range: SourceRange) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(range.start.0 as i64),
        len: FrameCount(range.end.0 - range.start.0),
    }
}

/// 計画のひと続きの、要素の番号の範囲 (順に、すべての要素を覆う)。
pub(crate) fn runs(plan: &[PlanElement]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut start = 0;
    for (index, pair) in plan.windows(2).enumerate() {
        if Boundary::between(pair[0].output, pair[0].source, pair[1].source).is_unshifted() {
            runs.push(start..index + 1);
            start = index + 1;
        }
    }
    if start < plan.len() {
        runs.push(start..plan.len());
    }
    runs
}

/// `is_fallback` が `Some(failed)` を返す要素を含むひと続きを、元の位置の `Fallback` 1 要素に替えた計画。 1 つのひと続きに
/// 失敗とそうでないものがあれば、失敗にする。
pub(crate) fn with_fallbacks(
    plan: &[PlanElement],
    is_fallback: impl Fn(&PlanElement) -> Option<bool>,
) -> Vec<PlanElement> {
    let mut replaced = Vec::with_capacity(plan.len());
    for run in runs(plan) {
        let elements = &plan[run];
        let Some(failed) = elements
            .iter()
            .filter_map(&is_fallback)
            .reduce(|left, right| left || right)
        else {
            replaced.extend_from_slice(elements);
            continue;
        };
        // ひと続きの始まりと終わりはずれが 0 なので、元音源の範囲がそのまま出力の範囲になる。 ひと続きの間の境がずれ 0
        // なのは `runs` の区切り方で、計画の両端のずれが 0 なのは `runs` ではなく時間マップが保証する
        let (first, last) = (&elements[0], &elements[elements.len() - 1]);
        debug_assert!(
            u64::try_from(first.output.start.0) == Ok(first.source.start.0)
                && u64::try_from(end_of(last.output)) == Ok(last.source.end.0),
            "ひと続きの両端は、出力時刻と元音源時刻が同じ"
        );
        let source = SourceRange {
            start: first.source.start,
            end: last.source.end,
        };
        replaced.push(PlanElement {
            output: span_of(source),
            source,
            kind: PlanKind::Fallback { failed },
        });
    }
    replaced
}

/// 切り替えの単位: 鳴らしている列 `playing` と、ある版の計画 `planned` の、両方で要素の境になり、境の対応も一致する所で
/// 区切り、(列の要素の番号の範囲, 計画の要素の番号の範囲) を順に返す。 列の始まりと終わりは必ず境。 どちらも、出力の
/// 全体を隙間も重なりもなく順に覆う前提。 対応が分からない (`None` の) 要素に接する境は、区切りにしない。
pub(crate) fn switch_units(
    playing: &[(OutputSpan, Option<SourceRange>)],
    planned: &[(OutputSpan, SourceRange)],
) -> Vec<(Range<usize>, Range<usize>)> {
    let mut units = Vec::new();
    let (mut playing_from, mut plan_from) = (0, 0);
    let (mut playing_at, mut plan_at) = (0, 0);
    while playing_at < playing.len() && plan_at < planned.len() {
        match end_of(playing[playing_at].0).cmp(&end_of(planned[plan_at].0)) {
            std::cmp::Ordering::Equal => {
                if shares_boundary(&playing[playing_at..], &planned[plan_at..]) {
                    units.push((playing_from..playing_at + 1, plan_from..plan_at + 1));
                    playing_from = playing_at + 1;
                    plan_from = plan_at + 1;
                }
                playing_at += 1;
                plan_at += 1;
            }
            std::cmp::Ordering::Less => playing_at += 1,
            std::cmp::Ordering::Greater => plan_at += 1,
        }
    }
    units
}

/// 先頭の要素の終わりの出力時刻がそろっている、残りの列 `playing` と残りの計画 `planned` が、その境を共有するか。
fn shares_boundary(
    playing: &[(OutputSpan, Option<SourceRange>)],
    planned: &[(OutputSpan, SourceRange)],
) -> bool {
    match (playing, planned) {
        ([_], [_]) => true,
        ([(output, Some(before)), (_, Some(after)), ..], [plan_before, plan_after, ..]) => {
            Boundary::between(*output, *before, *after)
                == Boundary::between(plan_before.0, plan_before.1, plan_after.1)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_model::SourceFrame;

    /// `[start, end)` の範囲。 出力時刻の範囲を書くのにも使う。
    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// (出力時刻の範囲, 元音源時刻の範囲)。
    type Part = ((u64, u64), (u64, u64));

    /// 境 `bounds` で区切った、ずれのない要素の並び。
    fn identity(bounds: &[u64]) -> Vec<Part> {
        bounds
            .windows(2)
            .map(|pair| ((pair[0], pair[1]), (pair[0], pair[1])))
            .collect()
    }

    fn column(parts: &[Part]) -> Vec<(OutputSpan, Option<SourceRange>)> {
        parts
            .iter()
            .map(|&(output, source)| {
                (
                    span_of(span(output.0, output.1)),
                    Some(span(source.0, source.1)),
                )
            })
            .collect()
    }

    fn planned(parts: &[Part]) -> Vec<(OutputSpan, SourceRange)> {
        parts
            .iter()
            .map(|&(output, source)| (span_of(span(output.0, output.1)), span(source.0, source.1)))
            .collect()
    }

    /// `switch_units` の単位を、出力時刻の範囲にする。 列の側と計画の側が同じ範囲を指すことも確かめる。
    fn unit_outputs(playing: &[Part], plan: &[Part]) -> Vec<SourceRange> {
        switch_units(&column(playing), &planned(plan))
            .into_iter()
            .map(|(from_column, from_plan)| {
                let in_column = span(
                    playing[from_column.start].0.0,
                    playing[from_column.end - 1].0.1,
                );
                let in_plan = span(plan[from_plan.start].0.0, plan[from_plan.end - 1].0.1);
                assert_eq!(in_column, in_plan);
                in_column
            })
            .collect()
    }

    #[test]
    fn units_are_the_elements_when_both_lists_have_the_same_boundaries() {
        let units = unit_outputs(&identity(&[0, 10, 20]), &identity(&[0, 10, 20]));

        assert_eq!(units, vec![span(0, 10), span(10, 20)]);
    }

    #[test]
    fn a_boundary_only_one_list_has_does_not_split_a_unit() {
        // 計画の境 10・20 は、列にはない
        assert_eq!(
            unit_outputs(&identity(&[0, 30]), &identity(&[0, 10, 20, 30])),
            vec![span(0, 30)]
        );
        // 列の境 10・20 は、計画にはない
        assert_eq!(
            unit_outputs(&identity(&[0, 10, 20, 30]), &identity(&[0, 30])),
            vec![span(0, 30)]
        );
    }

    #[test]
    fn an_element_that_shifted_joins_its_neighbours_into_one_unit() {
        // 境 10 は両方にあり、境 20・25 は片方にしかない。 20..25 をまたぐ範囲 10..40 が 1 つの単位になる
        let units = unit_outputs(&identity(&[0, 10, 20, 30, 40]), &identity(&[0, 10, 25, 40]));

        assert_eq!(units, vec![span(0, 10), span(10, 40)]);
    }

    #[test]
    fn units_follow_the_boundaries_both_lists_share() {
        let current = identity(&[0, 5, 12, 20, 30, 40]);
        let plan = identity(&[0, 5, 8, 12, 15, 30, 40]);

        let units = unit_outputs(&current, &plan);

        // 5・12・30・40 が両方にある (20 は列だけ、8・15 は計画だけ)
        assert_eq!(
            units,
            vec![span(0, 5), span(5, 12), span(12, 30), span(30, 40)]
        );
    }

    #[test]
    fn a_single_element_each_is_one_unit() {
        assert_eq!(
            unit_outputs(&identity(&[0, 48_000]), &identity(&[0, 48_000])),
            vec![span(0, 48_000)]
        );
    }

    #[test]
    fn no_elements_make_no_units() {
        assert!(switch_units(&[], &[]).is_empty());
    }

    #[test]
    fn units_need_both_times_to_match() {
        // 出力時刻の境 10・20 は両方にあるが、列の中の 1 要素の元音源がずれているので、そこでは分けられない
        let current = column(&[
            ((0, 10), (0, 10)),
            ((10, 20), (12, 22)),
            ((20, 30), (20, 30)),
        ]);
        let plan = planned(&identity(&[0, 10, 20, 30]));

        assert_eq!(switch_units(&current, &plan), vec![(0..3, 0..3)]);
    }

    #[test]
    fn a_shared_shifted_boundary_splits_units() {
        let shifted: [Part; 3] = [
            ((0, 10), (0, 10)),
            ((10, 20), (12, 22)),
            ((20, 30), (22, 32)),
        ];

        // 出力時刻 20 (ずれ 2) は、新旧で対応が同じなので境になる
        assert_eq!(
            switch_units(&column(&shifted), &planned(&shifted)),
            vec![(0..1, 0..1), (1..2, 1..2), (2..3, 2..3)]
        );
        // 後ろの要素の元音源の始まりだけが違う
        let after_differs = [shifted[0], shifted[1], ((20, 30), (23, 33))];
        assert_eq!(
            switch_units(&column(&shifted), &planned(&after_differs)),
            vec![(0..1, 0..1), (1..3, 1..3)]
        );
        // 前の要素の元音源の終わりだけが違う
        let before_differs = [shifted[0], ((10, 20), (12, 21)), shifted[2]];
        assert_eq!(
            switch_units(&column(&shifted), &planned(&before_differs)),
            vec![(0..1, 0..1), (1..3, 1..3)]
        );
    }

    #[test]
    fn an_unknown_source_does_not_make_a_boundary() {
        let mut current = column(&identity(&[0, 10, 20, 30, 40]));
        current[1].1 = None;
        let plan = planned(&identity(&[0, 10, 20, 30, 40]));

        // None に接する境 10・20 では分けず、30 では分ける
        assert_eq!(
            switch_units(&current, &plan),
            vec![(0..3, 0..3), (3..4, 3..4)]
        );
    }

    fn elements(parts: &[Part]) -> Vec<PlanElement> {
        planned(parts)
            .into_iter()
            .map(|(output, source)| PlanElement {
                output,
                source,
                kind: PlanKind::Source,
            })
            .collect()
    }

    /// 要素の (出力の始まり, 長さ, 元音源の始まり, 元音源の終わり, 種類)。
    fn described(plan: &[PlanElement]) -> Vec<(i64, u64, u64, u64, &'static str)> {
        plan.iter()
            .map(|element| {
                let kind = match element.kind {
                    PlanKind::Source => "source",
                    PlanKind::Fallback { failed: false } => "unavailable",
                    PlanKind::Fallback { failed: true } => "failed",
                    PlanKind::Render { .. } => "render",
                };
                (
                    element.output.start.0,
                    element.output.len.0,
                    element.source.start.0,
                    element.source.end.0,
                    kind,
                )
            })
            .collect()
    }

    /// ずれが 0 → 5 (間)、5 のまま (動いた要素)、5 → 0 (間) と変わる並び。
    const MOVED: [Part; 5] = [
        ((0, 10), (0, 10)),
        ((10, 20), (10, 25)),
        ((20, 30), (25, 35)),
        ((30, 40), (35, 40)),
        ((40, 50), (40, 50)),
    ];

    #[test]
    fn runs_break_only_where_the_shift_is_zero() {
        // 間の 2 要素の間の境だけがずれている (ずれ 5)
        let gaps = elements(&[
            ((0, 10), (0, 10)),
            ((10, 20), (10, 25)),
            ((20, 30), (25, 30)),
            ((30, 40), (30, 40)),
            ((40, 50), (40, 50)),
        ]);
        assert_eq!(runs(&gaps), vec![0..1, 1..3, 3..4, 4..5]);
        assert_eq!(runs(&elements(&MOVED)), vec![0..1, 1..4, 4..5]);
        // 出力の長さが 0 の要素が除かれた境: 前の終わりか後ろの始まりの片方だけがそろっても、区切らない
        assert_eq!(
            runs(&elements(&[((0, 10), (0, 10)), ((10, 20), (15, 20))])),
            vec![0..2]
        );
        assert_eq!(
            runs(&elements(&[((0, 10), (0, 15)), ((10, 20), (10, 20))])),
            vec![0..2]
        );
        // 時間の編集がなければ、要素 1 つがひと続き
        assert_eq!(
            runs(&elements(&identity(&[0, 10, 20, 30]))),
            vec![0..1, 1..2, 2..3]
        );
        assert!(runs(&[]).is_empty());
    }

    #[test]
    fn a_fallback_covers_the_whole_run_at_the_original_position() {
        let plan = elements(&MOVED);
        let hit = |at: i64, failed: bool| {
            move |element: &PlanElement| (element.output.start.0 == at).then_some(failed)
        };

        assert_eq!(
            described(&with_fallbacks(&plan, hit(20, false))),
            vec![
                (0, 10, 0, 10, "source"),
                (10, 30, 10, 40, "unavailable"),
                (40, 10, 40, 50, "source"),
            ]
        );
        // 1 つのひと続きに失敗とそうでないものがあれば、並びの順によらず失敗にする
        for (first, last) in [(true, false), (false, true)] {
            let both = with_fallbacks(&plan, |element| match element.output.start.0 {
                10 => Some(first),
                30 => Some(last),
                _ => None,
            });
            assert_eq!(
                described(&both),
                vec![
                    (0, 10, 0, 10, "source"),
                    (10, 30, 10, 40, "failed"),
                    (40, 10, 40, 50, "source"),
                ]
            );
        }
        assert_eq!(
            described(&with_fallbacks(&plan, |_| None)),
            described(&plan)
        );
    }
}
