//! 時間を変える計画: 時間マップとフレーズから、出力時刻の [0, N) を覆う要素の列を作る。

use std::sync::Arc;

use vox_model::{AnalysisFrames, FrameCount, OutputSpan, Phrase, SourceRange, TimeMap, TrackFrame};

use crate::plan::{PlannedSegment, plan_segments};

/// 時間を変えるレンダリングの数値。 出力に効く値はここの 1 か所に置き、関数は引数で受ける
/// (f114 で候補を比べるため)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeRenderParams {
    /// つなぎの長さ (ミリ秒)。
    pub joint_ms: u32,
    /// 間を延ばすときに繰り返す長さの下限 (ミリ秒)。
    pub repeat_min_ms: u32,
    /// 間を延ばすときに繰り返す長さの上限 (ミリ秒)。
    pub repeat_max_ms: u32,
}

impl Default for TimeRenderParams {
    fn default() -> Self {
        Self {
            joint_ms: 5,
            repeat_min_ms: 20,
            repeat_max_ms: 50,
        }
    }
}

/// `plan_time_segments` の入力。
pub struct TimePlanInput<'a> {
    /// トラックの全フレーズ。 元音源時刻の順で、隣り合うフレーズは重ならない。
    pub phrases: &'a [Arc<Phrase>],
    /// `resolve_time_map` で求めた時間マップ。
    pub time_map: &'a TimeMap,
    /// 解析のフレームの値。
    pub frames: Option<&'a AnalysisFrames>,
    /// 音源の長さ (N)。
    pub source_frames: FrameCount,
    /// 音源のサンプルレート (Hz)。
    pub sample_rate: u32,
    pub params: &'a TimeRenderParams,
}

/// 計画の 1 要素の種類。
#[derive(Debug, Clone, PartialEq)]
pub enum TimePlannedKind {
    /// 音源をそのまま (ずれつきで) 参照する。 元音源の始まりは `TimePlannedSegment::source.start`。
    Source,
    /// 今の `psola-1` の経路。 目標のカーブは `target`、書き出す範囲は `TimePlannedSegment::source`。
    Render {
        phrase: Arc<Phrase>,
        target: SourceRange,
    },
    /// 時間を変えるレンダリング。 `targets` はフレーズごとの今の候補の範囲。
    TimeRender {
        phrases: Vec<Arc<Phrase>>,
        targets: Vec<SourceRange>,
    },
    /// フレーズの間。 `material` は延ばす区分だけが持つ、素材を広げてよい範囲。
    Gap {
        region: SourceRange,
        material: Option<SourceRange>,
    },
}

/// 計画の 1 要素。
#[derive(Debug, Clone, PartialEq)]
pub struct TimePlannedSegment {
    /// 開始位置補正を足す前の出力時刻での位置。
    pub output: OutputSpan,
    /// 対応する元音源時刻の範囲。
    pub source: SourceRange,
    pub kind: TimePlannedKind,
}

/// 出力時刻の [0, N) を隙間も重なりもなく覆う要素の列を、出力時刻の順に作る。
///
/// 時間の編集がないとき (`TimeMap::has_time_edit` が偽のとき) は、`plan_segments` と同じ範囲・同じ中身の列を返す。
/// `Source` と `Render` は、出力の位置が元音源時刻の範囲と同じで、`Render` の目標の範囲 `target` は書き出す範囲
/// `source` と同じ。 時間の編集があるときの計画 (ずれの参照、時間を変えるレンダリング、間) は、このあと足す。
/// 今は時間マップ・解析のフレームの値・数値を読まず、時間の編集があっても同じ列を返す。
///
/// 前提と、前提が破られたときの扱いは `plan_segments` と同じ。
pub fn plan_time_segments(input: &TimePlanInput<'_>) -> Vec<TimePlannedSegment> {
    plan_segments(input.phrases, input.source_frames, input.sample_rate)
        .into_iter()
        .map(|segment| match segment {
            PlannedSegment::Source(range) => TimePlannedSegment {
                output: identity_span(range),
                source: range,
                kind: TimePlannedKind::Source,
            },
            PlannedSegment::Render { phrase, range } => TimePlannedSegment {
                output: identity_span(range),
                source: range,
                kind: TimePlannedKind::Render {
                    phrase,
                    target: range,
                },
            },
        })
        .collect()
}

/// 元音源時刻の範囲と同じ位置・長さの出力の範囲。
fn identity_span(range: SourceRange) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(i64::try_from(range.start.0).unwrap_or(i64::MAX)),
        len: FrameCount(range.end.0.saturating_sub(range.start.0)),
    }
}

#[cfg(test)]
mod tests {
    use vox_model::{Cents, NoteId, TimeMapInput, TimeMapParams, resolve_time_map};

    use super::*;
    use crate::test_fixture::{RATE, note, range_of, voiced_frames};

    const TOTAL: u64 = 480_000;

    /// 音を作り直す編集のある・ない・ある、の順の 3 フレーズ。 `manual` を `with_manual` で全音符に付ける。
    fn track(with_manual: impl Fn(u64, u64) -> Option<OutputSpan>) -> Vec<Arc<Phrase>> {
        let build = |id, start, end, edited: bool| {
            let mut note = note(start, end);
            note.id = NoteId(id);
            if edited {
                note.center.manual = Some(Cents(6100.0));
            }
            note.timing.manual = with_manual(start, end);
            Arc::new(Phrase::new(vec![note]).unwrap())
        };
        vec![
            build(1, 100_000, 110_000, true),
            build(2, 200_000, 210_000, false),
            build(3, 300_000, 310_000, true),
        ]
    }

    /// (名前, フレーズ, 解析のフレームの値)
    type Case<'a> = (&'a str, Vec<Arc<Phrase>>, Option<&'a AnalysisFrames>);

    fn span_of(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    fn time_plan(
        phrases: &[Arc<Phrase>],
        frames: Option<&AnalysisFrames>,
        source_len: u64,
    ) -> Vec<TimePlannedSegment> {
        let map_params = TimeMapParams::default();
        let time_map = resolve_time_map(&TimeMapInput {
            phrases,
            frames,
            source_len: FrameCount(source_len),
            sample_rate: RATE,
            params: &map_params,
        });
        assert!(!time_map.has_time_edit(), "時間の編集がない入力");
        let params = TimeRenderParams::default();
        plan_time_segments(&TimePlanInput {
            phrases,
            time_map: &time_map,
            frames,
            source_frames: FrameCount(source_len),
            sample_rate: RATE,
            params: &params,
        })
    }

    /// 列が出力時刻の順に [0, total) を隙間も重なりもなく覆い、`Source` と `Render` は元音源の範囲の長さが
    /// 出力の長さと同じ。
    fn assert_tiles_output(plan: &[TimePlannedSegment], total: u64) {
        let mut cursor = 0i64;
        for segment in plan {
            assert_eq!(segment.output.start.0, cursor, "{plan:?}");
            assert!(segment.output.len.0 > 0, "{plan:?}");
            if matches!(
                segment.kind,
                TimePlannedKind::Source | TimePlannedKind::Render { .. }
            ) {
                assert_eq!(
                    segment.source.end.0 - segment.source.start.0,
                    segment.output.len.0,
                    "{plan:?}"
                );
            }
            cursor += i64::try_from(segment.output.len.0).unwrap();
        }
        assert_eq!(cursor, i64::try_from(total).unwrap(), "{plan:?}");
    }

    #[test]
    fn default_params_hold_the_numbers_of_the_design() {
        let params = TimeRenderParams::default();
        assert_eq!(params.joint_ms, 5);
        assert_eq!(params.repeat_min_ms, 20);
        assert_eq!(params.repeat_max_ms, 50);
    }

    #[test]
    fn without_time_edits_the_plan_matches_plan_segments() {
        let frames = voiced_frames(2_000, 400..450);
        // `manual` がない、`manual` が `src` と同じ、解析のフレームの値がない (`manual` は `src` と違う)
        let cases: [Case; 3] = [
            ("manual なし", track(|_, _| None), Some(&frames)),
            (
                "manual が src と同じ",
                track(|start, end| Some(span_of(start as i64, end - start))),
                Some(&frames),
            ),
            (
                "フレームの値なし",
                track(|start, end| Some(span_of(start as i64 + 1_000, end - start))),
                None,
            ),
        ];
        for (name, phrases, frames) in cases {
            let expected = plan_segments(&phrases, FrameCount(TOTAL), RATE);
            let plan = time_plan(&phrases, frames, TOTAL);
            assert_eq!(plan.len(), expected.len(), "{name}: {plan:?}");
            assert!(plan.len() >= 5, "{name}: 3 フレーズと、その前後の音源");
            for (planned, expected) in plan.iter().zip(&expected) {
                match expected {
                    PlannedSegment::Source(range) => {
                        assert_eq!(planned.kind, TimePlannedKind::Source, "{name}");
                        assert_eq!(planned.source, *range, "{name}");
                    }
                    PlannedSegment::Render { phrase, range } => {
                        assert_eq!(
                            planned.kind,
                            TimePlannedKind::Render {
                                phrase: Arc::clone(phrase),
                                target: *range,
                            },
                            "{name}"
                        );
                        assert_eq!(planned.source, *range, "{name}");
                    }
                }
                assert_eq!(
                    planned.output,
                    span_of(
                        planned.source.start.0 as i64,
                        planned.source.end.0 - planned.source.start.0
                    ),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn the_plan_tiles_the_output() {
        let frames = voiced_frames(2_000, 400..450);
        let phrases = track(|_, _| None);
        let plan = time_plan(&phrases, Some(&frames), TOTAL);
        assert_tiles_output(&plan, TOTAL);
        // 編集のない中央のフレーズは、前後の `Render` の間で 1 つの `Source` になる
        let kinds: Vec<&str> = plan
            .iter()
            .map(|segment| match segment.kind {
                TimePlannedKind::Source => "source",
                TimePlannedKind::Render { .. } => "render",
                TimePlannedKind::TimeRender { .. } => "time_render",
                TimePlannedKind::Gap { .. } => "gap",
            })
            .collect();
        assert_eq!(
            kinds,
            ["source", "render", "source", "render", "source"],
            "{plan:?}"
        );
    }

    #[test]
    fn an_empty_track_is_one_source_element_and_a_zero_length_source_is_empty() {
        let plan = time_plan(&[], None, TOTAL);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].kind, TimePlannedKind::Source);
        assert_eq!(plan[0].source, range_of(0, TOTAL));
        assert_eq!(plan[0].output, span_of(0, TOTAL));
        assert_tiles_output(&plan, TOTAL);
        assert!(time_plan(&[], None, 0).is_empty());
    }
}
