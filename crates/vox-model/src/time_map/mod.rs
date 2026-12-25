//! 音符の開始位置と長さの値から、元音源時刻と出力時刻の対応 (時間マップ) を求める純粋な関数。
//!
//! 開始位置補正は受け取らない。 出力時刻は開始位置補正を足す前の値。

use std::sync::Arc;

use crate::{
    AnalysisFrames, FrameCount, FrameOffset, Note, NoteId, OutputSpan, Phrase, SourceFrame,
    SourceRange, TrackFrame,
};

mod correction;
mod layout;
mod offsets;
mod params;
mod quantized;
mod resolve;
mod segments;
mod voiced_consonant;

#[cfg(test)]
mod correction_proptests;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod full_propagation;
#[cfg(test)]
mod previous_rules;
#[cfg(test)]
mod proptests;

pub use correction::{PlannedNote, QuantizeCluster, QuantizePlan, plan_quantizes};
pub use offsets::{OffsetRange, decide_offsets};
pub use params::TimeMapParams;
pub use resolve::{GapLimits, Linear, LinearSpan, NoteLimits, PlacementSolver};

/// `resolve_time_map` の入力。
#[derive(Debug, Clone, PartialEq)]
pub struct TimeMapInput<'a> {
    /// トラックの全フレーズ。
    pub phrases: &'a [Arc<Phrase>],
    /// 解析のフレームの値。 `None` なら恒等の時間マップを返す。
    pub frames: Option<&'a AnalysisFrames>,
    /// 音源の長さ (N)。
    pub source_len: FrameCount,
    /// 音源のサンプルレート (Hz)。 数値の組のミリ秒をフレーム数にするのに使う。
    pub sample_rate: u32,
    /// 数値の組。 既定値は `TimeMapParams::default()`。
    pub params: &'a TimeMapParams,
}

/// 区分の種類。
#[derive(Debug, Clone, PartialEq)]
pub enum SegmentKind {
    /// 1:1 で写す。 `shift` は出力時刻 − 元音源時刻。
    Identity { shift: FrameOffset },
    /// 母音の伸縮。
    VowelStretch,
    /// 間を縮める。
    GapShrink,
    /// 間を延ばす。 `material` は素材を広げてよい範囲。
    GapExtend { material: SourceRange },
}

/// 元音源時刻の範囲と出力時刻の範囲の対応。 `output.start` は開始位置補正を足す前の出力時刻。
#[derive(Debug, Clone, PartialEq)]
pub struct TimeSegment {
    pub source: SourceRange,
    pub output: OutputSpan,
    pub kind: SegmentKind,
}

/// 母音の伸縮比と、判定の範囲を外れたか。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VowelStretch {
    /// 伸ばし部分の、出力の長さ ÷ もとの長さ。
    pub ratio: f64,
    pub out_of_range: bool,
}

/// 解決した後の音符。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedNote {
    pub id: NoteId,
    pub span: OutputSpan,
    /// 解決した開始位置が `manual` の開始位置と違う。
    pub start_differs: bool,
    /// 解決した長さが `manual` の長さと違う。
    pub len_differs: bool,
    /// 伸ばせない音符と恒等の時間マップでは `None`。
    pub stretch: Option<VowelStretch>,
}

/// 時間マップ。
#[derive(Debug, Clone, PartialEq)]
pub struct TimeMap {
    segments: Vec<TimeSegment>,
    notes: Vec<ResolvedNote>,
}

impl TimeMap {
    pub fn segments(&self) -> &[TimeSegment] {
        &self.segments
    }

    pub fn notes(&self) -> &[ResolvedNote] {
        &self.notes
    }

    pub fn note(&self, id: NoteId) -> Option<&ResolvedNote> {
        self.notes.iter().find(|note| note.id == id)
    }

    /// 元音源時刻 → 出力時刻 (どちらも端数つきのフレーム。 開始位置補正を足す前)。
    ///
    /// 区分の列の外 (0 より前、N 以降、NaN。 列が空 (N = 0) ならすべての時刻) の時刻は、そのまま返す。
    pub fn output_at(&self, source: f64) -> f64 {
        map_time(&self.segments, source, source_side, output_side)
    }

    /// 昇順の元音源時刻の列を、区分の位置を進めながら 1 回の走査で出力時刻へ写す。 結果は 1 つずつの `output_at` と
    /// ビット単位で同じで、手間は値の数と区分の数の和に比例する (二分探索は最初の値の 1 回だけ)。 解析のフレームのように、
    /// 多くの値をまとめて写すときに使う。
    ///
    /// `sources` は、NaN を除いて小さい順 (同じ値の繰り返しを含む) に並んでいること。 戻る値があると、その値は正しく写らないことがある。
    pub fn outputs_at_ascending(
        &self,
        sources: impl Iterator<Item = f64>,
    ) -> impl Iterator<Item = f64> {
        let segments = &self.segments;
        // 直前の値を含むか、その後ろにある最初の区分。 最初の値を写すまで決まらない。
        let mut cursor = None;
        sources.map(move |source| {
            let mut index =
                cursor.unwrap_or_else(|| first_segment_after(segments, source, source_side));
            while segments
                .get(index)
                .is_some_and(|segment| ends_by(segment, source, source_side))
            {
                index += 1;
            }
            cursor = Some(index);
            map_in_segment(segments.get(index), source, source_side, output_side)
        })
    }

    /// 出力時刻 (開始位置補正を足す前) → 元音源時刻。 `output_at` の逆で、外の時刻はそのまま返す。
    pub fn source_at(&self, output: f64) -> f64 {
        map_time(&self.segments, output, output_side, source_side)
    }

    /// 時間の編集 (1:1 でずれが 0 以外の区分、または伸縮・縮める・延ばす区分) があるか。
    pub fn has_time_edit(&self) -> bool {
        self.segments.iter().any(is_time_edit)
    }

    /// 元音源時刻の `range` と重なる区分に、時間の編集があるか。 空の範囲はどの区分とも重ならない。
    pub fn has_time_edit_in(&self, range: SourceRange) -> bool {
        self.segments.iter().any(|segment| {
            segment.source.start < range.end
                && range.start < segment.source.end
                && range.start < range.end
                && is_time_edit(segment)
        })
    }

    /// 恒等の区分の列 ([0, N) を 1:1 で写す 1 区分。 N が 0 なら空)。
    fn identity_segments(source_len: u64) -> Vec<TimeSegment> {
        if source_len == 0 {
            Vec::new()
        } else {
            vec![TimeSegment {
                source: SourceRange {
                    start: SourceFrame(0),
                    end: SourceFrame(source_len),
                },
                output: OutputSpan {
                    start: TrackFrame(0),
                    len: FrameCount(source_len),
                },
                kind: SegmentKind::Identity {
                    shift: FrameOffset(0),
                },
            }]
        }
    }

    /// 印をすべて偽にする (手の値を読まない時間マップ)。
    fn without_flags(mut self) -> TimeMap {
        for note in &mut self.notes {
            note.start_differs = false;
            note.len_differs = false;
        }
        self
    }

    /// 恒等の時間マップ。 `notes` は元音源時刻の範囲を [0, N) で切った位置にそのまま置く。
    fn identity(notes: &[&Note], source_len: u64) -> TimeMap {
        let segments = TimeMap::identity_segments(source_len);
        let notes = notes
            .iter()
            .map(|note| {
                let start = note.src.start.0.min(source_len);
                let end = note.src.end.0.min(source_len);
                let span = OutputSpan {
                    // `start` は `source_len` 以下なので `i64` に収まらない場合だけ限界に止める。
                    start: TrackFrame(i64::try_from(start).unwrap_or(i64::MAX)),
                    len: FrameCount(end.saturating_sub(start)),
                };
                // 印は手で決めた音符だけが持ち、`manual` との比較で決まる (恒等でも同じ)。
                ResolvedNote {
                    id: note.id,
                    span,
                    start_differs: note
                        .timing
                        .manual
                        .is_some_and(|manual| manual.start != span.start),
                    len_differs: note
                        .timing
                        .manual
                        .is_some_and(|manual| manual.len != span.len),
                    stretch: None,
                }
            })
            .collect();
        TimeMap { segments, notes }
    }
}

fn is_time_edit(segment: &TimeSegment) -> bool {
    !matches!(
        segment.kind,
        SegmentKind::Identity {
            shift: FrameOffset(0)
        }
    )
}

/// 区分の元音源時刻の側の (始まり, 長さ)。
fn source_side(segment: &TimeSegment) -> (f64, f64) {
    (segment.source.start.0 as f64, segment.source.len().0 as f64)
}

/// 区分の出力時刻の側の (始まり, 長さ)。
fn output_side(segment: &TimeSegment) -> (f64, f64) {
    (segment.output.start.0 as f64, segment.output.len.0 as f64)
}

/// `time` を、`from` の側の時刻から `to` の側の時刻へ写す。 区分はどちらの側でも順に隙間なく並び、
/// 長さが 1 以上なので、`time` を含む区分 (始まりを含み終わりを含まない) は多くても 1 つ。
fn map_time(
    segments: &[TimeSegment],
    time: f64,
    from: fn(&TimeSegment) -> (f64, f64),
    to: fn(&TimeSegment) -> (f64, f64),
) -> f64 {
    let index = first_segment_after(segments, time, from);
    map_in_segment(segments.get(index), time, from, to)
}

/// 区分が `from` の側で `time` 以前に終わるか (`time` を含まず、手前にある)。
fn ends_by(segment: &TimeSegment, time: f64, from: fn(&TimeSegment) -> (f64, f64)) -> bool {
    let (start, len) = from(segment);
    start + len <= time
}

/// `time` 以前に終わらない最初の区分の位置 (二分探索)。
fn first_segment_after(
    segments: &[TimeSegment],
    time: f64,
    from: fn(&TimeSegment) -> (f64, f64),
) -> usize {
    segments.partition_point(|segment| ends_by(segment, time, from))
}

/// `time` 以前に終わらない最初の区分 `segment` で `time` を写す。 区分が `time` を含まなければ、そのまま返す。
fn map_in_segment(
    segment: Option<&TimeSegment>,
    time: f64,
    from: fn(&TimeSegment) -> (f64, f64),
    to: fn(&TimeSegment) -> (f64, f64),
) -> f64 {
    // NaN はどの区分にも含まれない (比較がすべて偽)。
    let Some(segment) = segment.filter(|segment| from(segment).0 <= time) else {
        return time;
    };
    let (from_start, from_len) = from(segment);
    let (to_start, to_len) = to(segment);
    // 長さが同じ区分は、区分を作る側 (`segments.rs` の `Builder::resized`) が必ず 1:1 にするので、長さで見分けてよい。
    if from_len == to_len {
        // 1:1 の区分はずれを足すだけにする。 ずれが 0 なら足さず、渡した値をビット単位で保つ (-0.0 も)。
        let shift = to_start - from_start;
        if shift == 0.0 { time } else { time + shift }
    } else {
        to_start + (time - from_start) * to_len / from_len
    }
}

/// 手で決めた音符の値が `src` と同じか (開始位置と長さのどちらも)。
///
/// `vox_core` の `track_plan` の `has_timing_edit` (再生と書き出しの計画) が同じ条件を持つ。 片方を変えるときは、
/// もう片方も合わせる (あちらは P1 を求められないので、自動の値があるだけで時間の編集とみなす)。
fn manual_equals_src(note: &Note) -> bool {
    note.timing.manual.is_none_or(|manual| {
        u64::try_from(manual.start.0) == Ok(note.src.start.0) && manual.len == note.src.len()
    })
}

/// 音符が元音源時刻の順で、重ならないか (前の音符の終わりが次の音符の開始以下)。 1 つのフレーズの中は
/// `Phrase::new` が保証するが、フレーズの間は保証されない。
fn notes_are_in_order(notes: &[&Note]) -> bool {
    notes
        .windows(2)
        .all(|pair| pair[0].src.end <= pair[1].src.start)
}

/// トラックの全音符。
fn notes_of<'a>(input: &TimeMapInput<'a>) -> Vec<&'a Note> {
    input
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .collect()
}

/// 自動の値 (`timing.quantize`) を持つ音符があるか。
fn has_quantize(notes: &[&Note]) -> bool {
    notes.iter().any(|note| note.timing.quantize.is_some())
}

/// 解決した配置の時間マップ。 `layout` と `placements` は `notes` と同じ順。
fn placed_map(
    params: &TimeMapParams,
    notes: &[&Note],
    layout: &layout::TrackLayout,
    placements: &[resolve::Placement],
    source_len: u64,
) -> TimeMap {
    debug_assert_eq!(notes.len(), placements.len());
    debug_assert_eq!(notes.len(), layout.notes.len());
    let resolved = notes
        .iter()
        .zip(placements)
        .zip(&layout.notes)
        .map(|((note, placement), note_layout)| ResolvedNote {
            id: note.id,
            span: resolve::span_of(*placement),
            start_differs: placement.start_differs(note),
            len_differs: placement.len_differs(note),
            stretch: segments::stretch_of(
                note_layout,
                placement,
                params.stretch_min,
                params.stretch_max,
            ),
        })
        .collect();
    TimeMap {
        segments: segments::build_segments(layout, placements, source_len),
        notes: resolved,
    }
}

/// 時間マップを求める。 自動の値だけで決まる配置 (P1) をもとの位置として、手の値を入れた配置にする
/// (design doc `### 時間マップの 2 段`)。
///
/// 次のどれかなら恒等の時間マップを返す。
/// - `frames` が `None`
/// - 自動の値がどの音符にもなく、すべての `manual` が `src` と同じ (解析のフレームの値を読まない)
/// - P1 がすべて `src` と同じで、すべての `manual` が `src` と同じ
/// - 音符が元音源時刻の順でない、または重なる (フレーズの間で起こりうる壊れた入力。 音を変えない)
pub fn resolve_time_map(input: &TimeMapInput) -> TimeMap {
    let notes = notes_of(input);
    let source_len = input.source_len.0;
    let Some(frames) = input.frames else {
        return TimeMap::identity(&notes, source_len);
    };
    let manuals_at_src = notes.iter().all(|note| manual_equals_src(note));
    if (manuals_at_src && !has_quantize(&notes)) || !notes_are_in_order(&notes) {
        return TimeMap::identity(&notes, source_len);
    }
    let lengths = params::lengths(input.params, input.sample_rate);
    let layout = layout::layout_track(&notes, frames, source_len, &lengths);
    let solver = PlacementSolver::from_layout(&notes, &layout, source_len);
    if manuals_at_src && solver.home_is_source() {
        return TimeMap::identity(&notes, source_len);
    }
    let placements = solver.solve_placements(&notes);
    placed_map(input.params, &notes, &layout, &placements, source_len)
}

/// `timing.manual` をないものとした時間マップ。 音符は P1 (自動の値だけで決まる配置) に置かれ、印はすべて偽。
/// P1 がすべて `src` と同じとき、`frames` が `None` のとき、音符が元音源時刻の順でないときは恒等の時間マップ。
pub fn resolve_quantized_time_map(input: &TimeMapInput) -> TimeMap {
    let notes = notes_of(input);
    let source_len = input.source_len.0;
    if let Some(frames) = input.frames
        && has_quantize(&notes)
        && notes_are_in_order(&notes)
    {
        let lengths = params::lengths(input.params, input.sample_rate);
        let layout = layout::layout_track(&notes, frames, source_len, &lengths);
        let solver = PlacementSolver::from_layout(&notes, &layout, source_len);
        if !solver.home_is_source() {
            let placements: Vec<resolve::Placement> = solver
                .home()
                .iter()
                .map(|home| resolve::Placement {
                    start: resolve::to_u64(i128::from(home.start.0)),
                    len: home.len.0,
                })
                .collect();
            return placed_map(input.params, &notes, &layout, &placements, source_len)
                .without_flags();
        }
    }
    TimeMap::identity(&notes, source_len).without_flags()
}

/// 保存した自動の値を P1 に合わせる (design doc `### 保存する値`)。 P1 の開始が値の開始と違う音符は、開始だけを
/// P1 の開始に直す (長さは希望の長さなので変えない)。 直した値が `src` の開始と長さと同じなら消す (はじめから
/// 同じ値も消す)。 直した値で求める P1 は、直す前と同じになる。
///
/// 戻り値は直す音符だけで、`None` は値を消す。 解析のフレームの値がないとき、音符が元音源時刻の順でないときは空。
/// 値と比べる「`src` の開始と長さ」は、音源の長さで切った `src` のもの (`NoteLimits::src`)。
pub fn settle_quantizes(input: &TimeMapInput) -> Vec<(NoteId, Option<OutputSpan>)> {
    let notes = notes_of(input);
    if !has_quantize(&notes) {
        return Vec::new();
    }
    let Some(solver) = PlacementSolver::new(input) else {
        return Vec::new();
    };
    notes
        .iter()
        .zip(solver.home())
        .zip(solver.notes())
        .filter_map(|((note, home), limits)| {
            let value = note.timing.quantize?;
            let settled = settled_value(value, *home, limits.src);
            (settled != Some(value)).then_some((note.id, settled))
        })
        .collect()
}

/// 開始を P1 の開始 (`home`) に直した自動の値。 `src` の開始と長さと同じになれば `None`。
fn settled_value(value: OutputSpan, home: OutputSpan, src: SourceRange) -> Option<OutputSpan> {
    let settled = OutputSpan {
        start: home.start,
        len: value.len,
    };
    (settled != resolve::source_span(src)).then_some(settled)
}

#[cfg(test)]
mod tests {
    use super::fixture::*;
    use super::*;
    use crate::{Cents, CurveOverride, CurveSpan, FrameClass};

    fn span(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    fn source_range(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// 恒等の 1 区分 [0, n)。
    fn identity_segment(n: u64) -> TimeSegment {
        TimeSegment {
            source: source_range(0, n),
            output: span(0, n),
            kind: SegmentKind::Identity {
                shift: FrameOffset(0),
            },
        }
    }

    fn resolve(
        notes: Vec<crate::Note>,
        frames: Option<&crate::AnalysisFrames>,
        source_len: u64,
    ) -> TimeMap {
        let phrases = phrases(notes);
        let params = TimeMapParams::default();
        resolve_time_map(&TimeMapInput {
            phrases: &phrases,
            frames,
            source_len: FrameCount(source_len),
            sample_rate: SAMPLE_RATE,
            params: &params,
        })
    }

    /// 恒等を確かめる 2 つ目の音符の始まり。 1 つ目の終わり (1300) とくっつく境と、短い間 (10。 上限ちょうど) を
    /// 挟む境。
    const SECOND_STARTS: [u64; 2] = [1300, 1310];

    #[test]
    fn identity_when_no_manual() {
        for start in SECOND_STARTS {
            let frames = standard_frames(&[(1000, 1300), (start, 1600)], 3000);
            let map = resolve(
                vec![note(1, 1000, 1300), note(2, start, 1600)],
                Some(&frames),
                3000,
            );
            let second = span(start as i64, 1600 - start);
            assert_eq!(map.segments(), &[identity_segment(3000)], "{start}");
            assert!(!map.has_time_edit(), "{start}");
            assert_eq!(map.notes().len(), 2);
            assert_eq!(map.notes()[0].span, span(1000, 300), "{start}");
            assert_eq!(map.notes()[1].span, second, "{start}");
            for resolved in map.notes() {
                assert!(!resolved.start_differs, "{start}");
                assert!(!resolved.len_differs, "{start}");
                assert_eq!(resolved.stretch, None, "{start}");
            }
            assert_eq!(map.note(NoteId(2)).map(|n| n.span), Some(second));
            assert_eq!(map.note(NoteId(9)), None);
        }
    }

    #[test]
    fn identity_when_manual_equals_src() {
        for start in SECOND_STARTS {
            let frames = standard_frames(&[(1000, 1300), (start, 1600)], 3000);
            let map = resolve(
                vec![
                    with_manual(note(1, 1000, 1300), 1000, 300),
                    with_manual(note(2, start, 1600), start as i64, 1600 - start),
                ],
                Some(&frames),
                3000,
            );
            assert_eq!(map.segments(), &[identity_segment(3000)], "{start}");
            assert!(!map.has_time_edit(), "{start}");
            assert_eq!(map.notes()[0].span, span(1000, 300), "{start}");
            let second = span(start as i64, 1600 - start);
            assert_eq!(map.notes()[1].span, second, "{start}");
            assert!(
                map.notes()
                    .iter()
                    .all(|n| !n.start_differs && !n.len_differs),
                "{start}"
            );
            // 恒等の時間マップなので伸縮比は持たない (解決を通ると伸ばせる音符は比 1.0 を持つ)。
            assert!(map.notes().iter().all(|n| n.stretch.is_none()), "{start}");
        }
    }

    #[test]
    fn resolved_notes_carry_the_resolved_span_and_flags() {
        // A・B・C がくっつき、B (手で決めた音符) を後ろへ 100 動かす。
        let frames = standard_frames(&[(1000, 1300), (1300, 1600), (1600, 1900)], 3000);
        let map = resolve(
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1300, 1600), 1400, 300),
                note(3, 1600, 1900),
            ],
            Some(&frames),
            3000,
        );
        let spans: Vec<OutputSpan> = map.notes().iter().map(|n| n.span).collect();
        assert_eq!(
            spans,
            vec![span(1000, 400), span(1400, 300), span(1700, 200)]
        );
        assert!(
            map.notes()
                .iter()
                .all(|n| !n.start_differs && !n.len_differs)
        );
        assert_eq!(map.note(NoteId(2)).map(|n| n.span), Some(span(1400, 300)));
        // 限界で止まると、手で決めた音符の印が真になる。 B を 2691 へ動かすと 2690 で止まる。
        let frames = standard_frames(&[(1600, 1900)], 3000);
        let map = resolve(
            vec![with_manual(note(1, 1600, 1900), 2691, 300)],
            Some(&frames),
            3000,
        );
        assert_eq!(map.notes()[0].span, span(2690, 300));
        assert!(map.notes()[0].start_differs);
        assert!(!map.notes()[0].len_differs);
    }

    #[test]
    fn identity_when_notes_across_phrases_overlap() {
        // 2 つのフレーズで、後ろのフレーズの B [1200,1500) が前のフレーズの A [1000,1300) と重なる
        // (壊れた入力)。 音を変えず、恒等の時間マップを返す。 印は manual との比較で決まる。
        let frames = standard_frames(&[(1000, 1500)], 3000);
        let map = resolve_in_phrases(
            vec![
                vec![with_manual(note(1, 1000, 1300), 1100, 300)],
                vec![with_manual(note(2, 1200, 1500), 1200, 400)],
            ],
            Some(&frames),
            3000,
        );
        assert_eq!(map.segments(), &[identity_segment(3000)]);
        assert!(!map.has_time_edit());
        assert_eq!(map.notes()[0].span, span(1000, 300));
        assert_eq!(map.notes()[1].span, span(1200, 300));
        assert!(map.notes()[0].start_differs && !map.notes()[0].len_differs);
        assert!(!map.notes()[1].start_differs && map.notes()[1].len_differs);
        // 前の音符の終わりと次の音符の開始が同じ (くっつく) なら重ならない。 解決を通る。
        let touching = resolve_in_phrases(
            vec![
                vec![note(1, 1000, 1300)],
                vec![with_manual(note(2, 1300, 1600), 1400, 300)],
            ],
            Some(&standard_frames(&[(1000, 1600)], 3000)),
            3000,
        );
        assert!(touching.has_time_edit());
    }

    #[test]
    fn the_boundary_at_the_time_is_used() {
        // 1000 Hz・ホップ 5 の有声 [0,900)、無音 [900,1200)。 [235,300) に谷。
        let analysis = with_f0(
            &frames(
                &[
                    (180, FrameClass::Voiced, -10.0),
                    (60, FrameClass::Silence, -60.0),
                ],
                5,
            ),
            &[(47..60, 5900.0)],
        );
        let segments =
            |notes: Vec<crate::Note>| resolve(notes, Some(&analysis), 1200).segments().to_vec();
        let stretched = |source_end: u64, out_len: u64| TimeSegment {
            source: source_range(50, source_end),
            output: span(50, out_len),
            kind: SegmentKind::VowelStretch,
        };
        // 後ろの音符を +40 した 2 つの音符の、前の音符の母音の区分と、その次の 1:1 の区分の始まり。
        let pair = |boundary: u64| {
            vec![
                note(1, 0, boundary),
                with_manual(
                    note(2, boundary, 600),
                    i64::try_from(boundary).unwrap() + 40,
                    600 - boundary,
                ),
            ]
        };
        // 境を谷の中へ直す (280)、谷の所で分割する (270)。 その境で探し直し、[235, 境) が 1:1 になる。
        for boundary in [270, 280, 300] {
            let found = segments(pair(boundary));
            assert_eq!(found[1], stretched(235, 225), "境 {boundary}");
            assert_eq!(found[2].source.start, SourceFrame(235), "境 {boundary}");
        }
        // 境を谷より手前へ直す (200)。 谷がないので、母音の全体が伸びる。
        assert_eq!(segments(pair(200))[1], stretched(200, 190));
        // 結合した 1 つの音符では、もとの境は対象でない。 母音の全体が伸びる。
        let merged = segments(vec![with_manual(note(1, 0, 600), 0, 640)]);
        assert_eq!(merged[1], stretched(600, 590));
        // 無音化、中心音高の手での変更、描いたカーブは区分を変えない。
        let base = segments(pair(300));
        for (first, second) in [(true, false), (false, true), (true, true)] {
            let mut notes = pair(300);
            notes[0].muted = first;
            notes[1].muted = second;
            assert_eq!(segments(notes), base, "無音化 {first}、{second}");
        }
        let mut notes = pair(300);
        for note in &mut notes {
            note.center.manual = Some(Cents(7000.0));
            let points = vec![
                (note.src.start, Cents(300.0)),
                (SourceFrame(note.src.end.0 - 1), Cents(-300.0)),
            ];
            note.curve_override =
                CurveOverride::new(vec![CurveSpan::new(points).unwrap()], note.src);
            assert!(note.curve_override.is_some());
        }
        assert_eq!(segments(notes), base);
    }

    #[test]
    fn identity_without_frames() {
        let map = resolve(
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1300, 1600), 1400, 300),
            ],
            None,
            3000,
        );
        assert_eq!(map.segments(), &[identity_segment(3000)]);
        assert!(!map.has_time_edit());
        // 印は manual との比較で決まる。 B は manual (1400,300) で、開始が違い、長さは同じ。
        assert_eq!(map.notes()[0].span, span(1000, 300));
        assert!(!map.notes()[0].start_differs);
        assert!(!map.notes()[0].len_differs);
        assert_eq!(map.notes()[1].span, span(1300, 300));
        assert!(map.notes()[1].start_differs);
        assert!(!map.notes()[1].len_differs);
    }

    #[test]
    fn identity_flags_compare_the_manual_start_and_len_with_the_resolved_span() {
        // 長さだけ違う、負の開始位置、巨大な長さ。 panic せず、違う側だけが真になる。
        let map = resolve(
            vec![
                with_manual(note(1, 1000, 1300), 1000, 301),
                with_manual(note(2, 1300, 1600), -5, 300),
                with_manual(note(3, 1600, 1900), 1600, u64::MAX),
                with_manual(note(4, 1900, 2000), i64::MIN, 0),
            ],
            None,
            3000,
        );
        let flags: Vec<(bool, bool)> = map
            .notes()
            .iter()
            .map(|n| (n.start_differs, n.len_differs))
            .collect();
        assert_eq!(
            flags,
            vec![(false, true), (true, false), (false, true), (true, true)]
        );
    }

    #[test]
    fn identity_for_empty_track() {
        let empty = resolve(Vec::new(), None, 0);
        assert!(empty.segments().is_empty());
        assert!(!empty.has_time_edit());
        assert!(empty.notes().is_empty());
        let frames = standard_frames(&[], 10);
        let ten = resolve(Vec::new(), Some(&frames), 10);
        assert_eq!(ten.segments(), &[identity_segment(10)]);
        assert!(!ten.has_time_edit());
    }

    #[test]
    fn has_time_edit_in_is_false_for_identity() {
        let frames = standard_frames(&[(1000, 1300), (1300, 1600)], 3000);
        let map = resolve(
            vec![note(1, 1000, 1300), note(2, 1300, 1600)],
            Some(&frames),
            3000,
        );
        assert!(!map.has_time_edit_in(source_range(0, 3000)));
    }

    #[test]
    fn source_ends_past_the_track_are_clipped_to_the_track_length() {
        let map = resolve(vec![note(1, 1000, 1300)], None, 1100);
        assert_eq!(map.segments(), &[identity_segment(1100)]);
        assert_eq!(map.notes()[0].span, span(1000, 100));
    }

    #[test]
    fn manual_equals_src_compares_start_and_len_on_both_sides_of_the_boundary() {
        let base = note(1, 1000, 1300);
        assert!(manual_equals_src(&base));
        assert!(manual_equals_src(&with_manual(base.clone(), 1000, 300)));
        assert!(!manual_equals_src(&with_manual(base.clone(), 999, 300)));
        assert!(!manual_equals_src(&with_manual(base.clone(), 1001, 300)));
        assert!(!manual_equals_src(&with_manual(base.clone(), 1000, 299)));
        assert!(!manual_equals_src(&with_manual(base.clone(), 1000, 301)));
        assert!(!manual_equals_src(&with_manual(base, -1000, 300)));
    }

    #[test]
    fn has_time_edit_follows_the_segments() {
        let shifted = TimeSegment {
            source: source_range(100, 200),
            output: span(110, 100),
            kind: SegmentKind::Identity {
                shift: FrameOffset(10),
            },
        };
        let map = TimeMap {
            segments: vec![
                TimeSegment {
                    source: source_range(0, 100),
                    output: span(0, 100),
                    kind: SegmentKind::Identity {
                        shift: FrameOffset(0),
                    },
                },
                shifted,
                TimeSegment {
                    source: source_range(200, 300),
                    output: span(210, 100),
                    kind: SegmentKind::Identity {
                        shift: FrameOffset(10),
                    },
                },
            ],
            notes: Vec::new(),
        };
        assert!(map.has_time_edit());
        // ずれのない区分だけの範囲は偽。 ずれのある区分に 1 フレームでも重なれば真。
        assert!(!map.has_time_edit_in(source_range(0, 100)));
        assert!(map.has_time_edit_in(source_range(0, 101)));
        assert!(map.has_time_edit_in(source_range(199, 200)));
        assert!(map.has_time_edit_in(source_range(299, 400)));
        assert!(!map.has_time_edit_in(source_range(300, 400)));
        // 空の範囲はどの区分とも重ならない。
        assert!(!map.has_time_edit_in(source_range(150, 150)));
    }

    /// W1 の場面。 N = 3000、A [1000,1300)、B [1300,1600)、C [1600,1900) はくっつき、C と D [2000,2300) の
    /// 間は 100。 B を (1400, 300)、D を (1950, 300) にする。
    ///
    /// 区分の境は規則から手で求めた値。
    /// - 出だし 50 は 1:1。 B の開始が 1400 なので A の長さは 400 で、母音 [1050,1300) の 250 は 350 に伸びる
    /// - B は長さがもとのまま、ずれ +100。 C の出だし [1600,1650) も同じずれ
    /// - C は手で決めていないので終わりは 1900 のまま。 開始が 1700 なので母音 [1650,1900) の 250 は 150 に縮む
    /// - C と D の間は、直後の部分 (つなぎ 5) が [1900,1905)。 残りの [1905,2000) は全部静かで、D の開始
    ///   1950 に届くように 95 から 45 に縮む
    /// - D は長さがもとのまま、ずれ -50。 直後の部分 [2300,2305) も同じずれ
    /// - 終わりの間の残り [2305,3000) の 695 は、N = 3000 に届くように 745 に延びる
    fn w1_scene() -> TimeMap {
        let frames = standard_frames(&[(1000, 1900), (2000, 2300)], 3000);
        let map = resolve(
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1300, 1600), 1400, 300),
                note(3, 1600, 1900),
                with_manual(note(4, 2000, 2300), 1950, 300),
            ],
            Some(&frames),
            3000,
        );
        let segment = |(start, end): (u64, u64), (out_start, out_len), kind| TimeSegment {
            source: source_range(start, end),
            output: span(out_start, out_len),
            kind,
        };
        let identity = |shift| SegmentKind::Identity {
            shift: FrameOffset(shift),
        };
        let extend = SegmentKind::GapExtend {
            material: source_range(2305, 3000),
        };
        assert_eq!(
            map.segments(),
            &[
                segment((0, 1050), (0, 1050), identity(0)),
                segment((1050, 1300), (1050, 350), SegmentKind::VowelStretch),
                segment((1300, 1650), (1400, 350), identity(100)),
                segment((1650, 1900), (1750, 150), SegmentKind::VowelStretch),
                segment((1900, 1905), (1900, 5), identity(0)),
                segment((1905, 2000), (1905, 45), SegmentKind::GapShrink),
                segment((2000, 2305), (1950, 305), identity(-50)),
                segment((2305, 3000), (2255, 745), extend),
            ]
        );
        map
    }

    /// 割り切れない値の丸めの差だけを許して比べる。
    fn assert_near(actual: f64, expected: f64, from: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "{from} は {expected} に写るはずが {actual}"
        );
    }

    #[test]
    fn w1_output_at_maps_every_kind_of_segment_around_its_boundaries() {
        let map = w1_scene();
        // (元音源時刻, 出力時刻)。 境の 1 フレーム前、境ちょうど、1 フレーム後と、区分の中の点。
        let cases = [
            (500.0, 500.0),
            // 1:1 (ずれ 0) と、母音を伸ばす (250 → 350) の境。
            (1049.0, 1049.0),
            (1050.0, 1050.0),
            (1051.0, 1051.4),
            (1175.0, 1225.0),
            // 母音を伸ばす区分と、1:1 (ずれ +100) の境。
            (1299.0, 1398.6),
            (1300.0, 1400.0),
            (1301.0, 1401.0),
            (1450.0, 1550.0),
            // 1:1 (ずれ +100) と、母音を縮める (250 → 150) の境。
            (1649.0, 1749.0),
            (1650.0, 1750.0),
            (1651.0, 1750.6),
            (1775.0, 1825.0),
            // 母音を縮める区分と、1:1 (ずれ 0) の境。
            (1899.0, 1899.4),
            (1900.0, 1900.0),
            (1901.0, 1901.0),
            // 1:1 (ずれ 0) と、間を縮める (95 → 45) の境。
            (1904.0, 1904.0),
            (1905.0, 1905.0),
            (1906.0, 1905.0 + 45.0 / 95.0),
            (1924.0, 1914.0),
            // 間を縮める区分と、1:1 (ずれ -50) の境。
            (1999.0, 1950.0 - 45.0 / 95.0),
            (2000.0, 1950.0),
            (2001.0, 1951.0),
            (2150.0, 2100.0),
            // 1:1 (ずれ -50) と、間を延ばす (695 → 745) の境。
            (2304.0, 2254.0),
            (2305.0, 2255.0),
            (2306.0, 2255.0 + 745.0 / 695.0),
            (2444.0, 2404.0),
            (2999.0, 3000.0 - 745.0 / 695.0),
        ];
        for (source, output) in cases {
            assert_near(map.output_at(source), output, source);
        }
    }

    #[test]
    fn w1_source_at_maps_every_kind_of_segment_around_its_boundaries() {
        let map = w1_scene();
        // (出力時刻, 元音源時刻)。 境の 1 フレーム前、境ちょうど、1 フレーム後と、区分の中の点。
        let cases = [
            (500.0, 500.0),
            // 1:1 (ずれ 0) と、母音を伸ばす (250 → 350) の境。
            (1049.0, 1049.0),
            (1050.0, 1050.0),
            (1051.0, 1050.0 + 250.0 / 350.0),
            (1225.0, 1175.0),
            // 母音を伸ばす区分と、1:1 (ずれ +100) の境。
            (1399.0, 1300.0 - 250.0 / 350.0),
            (1400.0, 1300.0),
            (1401.0, 1301.0),
            (1550.0, 1450.0),
            // 1:1 (ずれ +100) と、母音を縮める (250 → 150) の境。
            (1749.0, 1649.0),
            (1750.0, 1650.0),
            (1751.0, 1650.0 + 250.0 / 150.0),
            (1825.0, 1775.0),
            // 母音を縮める区分と、1:1 (ずれ 0) の境。
            (1899.0, 1900.0 - 250.0 / 150.0),
            (1900.0, 1900.0),
            (1901.0, 1901.0),
            // 1:1 (ずれ 0) と、間を縮める (95 → 45) の境。
            (1904.0, 1904.0),
            (1905.0, 1905.0),
            (1906.0, 1905.0 + 95.0 / 45.0),
            (1914.0, 1924.0),
            // 間を縮める区分と、1:1 (ずれ -50) の境。
            (1949.0, 2000.0 - 95.0 / 45.0),
            (1950.0, 2000.0),
            (1951.0, 2001.0),
            (2100.0, 2150.0),
            // 1:1 (ずれ -50) と、間を延ばす (695 → 745) の境。
            (2254.0, 2304.0),
            (2255.0, 2305.0),
            (2256.0, 2305.0 + 695.0 / 745.0),
            (2404.0, 2444.0),
            (2999.0, 3000.0 - 695.0 / 745.0),
        ];
        for (output, source) in cases {
            assert_near(map.source_at(output), source, output);
        }
    }

    /// `outputs_at_ascending` の結果が、1 つずつの `output_at` とビット単位で同じことを確かめる。
    fn assert_same_as_output_at(map: &TimeMap, sources: &[f64]) {
        let actual: Vec<u64> = map
            .outputs_at_ascending(sources.iter().copied())
            .map(f64::to_bits)
            .collect();
        let expected: Vec<u64> = sources
            .iter()
            .map(|&source| map.output_at(source).to_bits())
            .collect();
        assert_eq!(actual, expected, "{sources:?}");
    }

    #[test]
    fn w1_outputs_at_ascending_matches_output_at_around_every_boundary_and_outside() {
        let map = w1_scene();
        let boundaries: Vec<f64> = map
            .segments()
            .iter()
            .map(|segment| segment.source.start.0 as f64)
            .chain([3000.0])
            .collect();
        let around: Vec<f64> = boundaries
            .iter()
            .flat_map(|&at| [at - 1.0, at - 0.25, at, at + 0.25, at + 1.0])
            .collect();
        let mut sources = vec![f64::NEG_INFINITY, -100.0, -0.0, 0.0, 0.0];
        sources.extend(&around);
        sources.extend([3100.0, f64::INFINITY]);
        sources.sort_by(f64::total_cmp);
        assert_same_as_output_at(&map, &sources);
        // 最初の値が途中の区分にある (そこから始める) 場面と、1 歩で区分を飛び越す場面
        for first in &around {
            assert_same_as_output_at(&map, &[*first, *first, 2150.0_f64.max(*first), 3000.0]);
        }
        // 列の外だけ、空の列
        assert_same_as_output_at(&map, &[-2.0, -1.0]);
        assert_same_as_output_at(&map, &[3000.0, 4000.0]);
        assert_same_as_output_at(&map, &[]);
        // NaN はそのまま返し、後ろの値の写りを変えない
        assert_same_as_output_at(&map, &[f64::NAN, 1175.0, f64::NAN, 2150.0]);
    }

    #[test]
    fn w1_outputs_at_ascending_of_a_map_without_segments_returns_the_values() {
        let map = resolve(Vec::new(), None, 0);
        assert!(map.segments().is_empty());
        assert_same_as_output_at(&map, &[-1.0, -0.0, 0.0, 5.0]);
    }

    #[test]
    fn w1_note_ends_map_exactly_to_the_resolved_ends() {
        let map = w1_scene();
        // (src の開始と終わり, 解決した後の開始と終わり)。
        let ends = [
            ((1000.0, 1300.0), (1000.0, 1400.0)),
            ((1300.0, 1600.0), (1400.0, 1700.0)),
            ((1600.0, 1900.0), (1700.0, 1900.0)),
            ((2000.0, 2300.0), (1950.0, 2250.0)),
        ];
        assert_eq!(map.notes().len(), ends.len());
        for (resolved, ((src_start, src_end), (out_start, out_end))) in map.notes().iter().zip(ends)
        {
            assert_eq!(resolved.span.start.0 as f64, out_start);
            assert_eq!(out_start + resolved.span.len.0 as f64, out_end);
            assert_eq!(map.output_at(src_start), out_start);
            assert_eq!(map.output_at(src_end), out_end);
            assert_eq!(map.source_at(out_start), src_start);
            assert_eq!(map.source_at(out_end), src_end);
        }
    }

    #[test]
    fn w1_times_outside_the_segments_are_returned_as_they_are() {
        // N = 3000。 0 より前、N ちょうど、N より後ろは渡した値のまま。 0 は最初の区分の始まりで 0。
        let map = w1_scene();
        for time in [-10.5, 0.0, 3000.0, 3010.5, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(map.output_at(time), time);
            assert_eq!(map.source_at(time), time);
        }
        assert!(map.output_at(f64::NAN).is_nan());
        assert!(map.source_at(f64::NAN).is_nan());
        // 区分の列が空 (N = 0)。
        let empty = resolve(Vec::new(), None, 0);
        for time in [-10.5, 0.0, 10.5] {
            assert_eq!(empty.output_at(time), time);
            assert_eq!(empty.source_at(time), time);
        }
    }

    #[test]
    fn w1_identity_map_returns_the_same_bits() {
        let map = resolve(vec![note(1, 1000, 1300)], None, 3000);
        assert!(!map.has_time_edit());
        for time in [-0.0, 0.0, 0.1, 1.0 / 3.0, 1000.7, 2_999.999_999] {
            let time: f64 = time;
            assert_eq!(map.output_at(time).to_bits(), time.to_bits(), "{time}");
            assert_eq!(map.source_at(time).to_bits(), time.to_bits(), "{time}");
        }
    }

    // ---- 自動の値 (`timing.quantize`) と 2 段の時間マップ ----

    /// `timing.quantize` を (`start`, `len`) にした音符。
    fn with_quantize(mut note: crate::Note, start: i64, len: u64) -> crate::Note {
        note.timing.quantize = Some(span(start, len));
        note
    }

    /// 解決した後の音符の (開始, 長さ)。
    fn spans_of(map: &TimeMap) -> Vec<(i64, u64)> {
        map.notes()
            .iter()
            .map(|note| (note.span.start.0, note.span.len.0))
            .collect()
    }

    /// 印 (開始位置, 長さ) の列。
    fn flags_of(map: &TimeMap) -> Vec<(bool, bool)> {
        map.notes()
            .iter()
            .map(|note| (note.start_differs, note.len_differs))
            .collect()
    }

    /// A [1000,1300) と、くっついた B [1300,1600)。 N = 3000。 `a`・`b` は A・B に値を書く。
    fn glued_pair(
        a: impl Fn(crate::Note) -> crate::Note,
        b: impl Fn(crate::Note) -> crate::Note,
    ) -> (Vec<crate::Note>, crate::AnalysisFrames) {
        let frames = standard_frames(&[(1000, 1300), (1300, 1600)], 3000);
        (vec![a(note(1, 1000, 1300)), b(note(2, 1300, 1600))], frames)
    }

    fn with_solver<T>(
        notes: Vec<crate::Note>,
        frames: Option<&crate::AnalysisFrames>,
        source_len: u64,
        read: impl FnOnce(&TimeMapInput) -> T,
    ) -> T {
        let phrases = phrases(notes);
        let params = TimeMapParams::default();
        read(&TimeMapInput {
            phrases: &phrases,
            frames,
            source_len: FrameCount(source_len),
            sample_rate: SAMPLE_RATE,
            params: &params,
        })
    }

    fn home_of(
        notes: Vec<crate::Note>,
        frames: &crate::AnalysisFrames,
        source_len: u64,
    ) -> Vec<OutputSpan> {
        with_solver(notes, Some(frames), source_len, |input| {
            PlacementSolver::new(input)
                .expect("順に並んだ音符")
                .home()
                .to_vec()
        })
    }

    fn quantized_map(
        notes: Vec<crate::Note>,
        frames: Option<&crate::AnalysisFrames>,
        source_len: u64,
    ) -> TimeMap {
        with_solver(notes, frames, source_len, resolve_quantized_time_map)
    }

    fn settled(
        notes: Vec<crate::Note>,
        frames: Option<&crate::AnalysisFrames>,
        source_len: u64,
    ) -> Vec<(NoteId, Option<OutputSpan>)> {
        with_solver(notes, frames, source_len, settle_quantizes)
    }

    #[test]
    fn home_is_the_source_position_without_quantizes() {
        let (notes, frames) = glued_pair(|note| with_manual(note, 1100, 300), |note| note);
        assert_eq!(
            home_of(notes, &frames, 3000),
            [span(1000, 300), span(1300, 300)]
        );
        // 音源の長さで切る。
        let frames = standard_frames(&[(1000, 1100)], 1100);
        assert_eq!(
            home_of(vec![note(1, 1000, 1300)], &frames, 1100),
            [span(1000, 100)]
        );
    }

    #[test]
    fn home_is_the_placement_of_the_quantizes() {
        // B を後ろへ動かすと、くっついた A が伸びる。 手の値は読まない。
        let (notes, frames) = glued_pair(
            |note| with_manual(note, 900, 300),
            |note| with_quantize(note, 1350, 300),
        );
        assert_eq!(
            home_of(notes, &frames, 3000),
            [span(1000, 350), span(1350, 300)]
        );
    }

    #[test]
    fn quantize_only_notes_are_placed_at_p1() {
        let (notes, frames) = glued_pair(|note| note, |note| with_quantize(note, 1350, 300));
        let map = resolve(notes, Some(&frames), 3000);
        assert_eq!(spans_of(&map), [(1000, 350), (1350, 300)]);
        assert_eq!(flags_of(&map), [(false, false), (false, false)]);
        assert!(map.has_time_edit());
        assert_eq!(map.output_at(1300.0), 1350.0);
    }

    #[test]
    fn a_note_with_both_values_sits_at_the_manual() {
        let (notes, frames) = glued_pair(
            |note| note,
            |note| with_manual(with_quantize(note, 1350, 300), 1400, 300),
        );
        let map = resolve(notes, Some(&frames), 3000);
        assert_eq!(spans_of(&map), [(1000, 400), (1400, 300)]);
        assert_eq!(flags_of(&map), [(false, false), (false, false)]);
    }

    #[test]
    fn an_auto_neighbor_stretches_from_p1() {
        // B は自動の値だけ (1350, 300)。 P1 は A (1000, 350)、B (1350, 300) (終わりは 1650)。
        let scene = |a_manual: Option<(i64, u64)>| {
            let (notes, frames) = glued_pair(
                |note| match a_manual {
                    Some((start, len)) => with_manual(note, start, len),
                    None => note,
                },
                |note| with_quantize(note, 1350, 300),
            );
            spans_of(&resolve(notes, Some(&frames), 3000))
        };
        // 後ろへ: B の始まりは A の終わりに付き、終わりは P1 の 1650 のまま。
        assert_eq!(scene(Some((1100, 300))), [(1100, 300), (1400, 250)]);
        // 前へ。
        assert_eq!(scene(Some((900, 300))), [(900, 300), (1200, 450)]);
        // 最短の長さ 100 ちょうどと、その 1 フレーム先 (B は最短のままずれる)。
        assert_eq!(scene(Some((1000, 550))), [(1000, 550), (1550, 100)]);
        assert_eq!(scene(Some((1000, 551))), [(1000, 551), (1551, 100)]);
        // 手の値を消すと P1。
        assert_eq!(scene(None), [(1000, 350), (1350, 300)]);
    }

    #[test]
    fn an_unstretchable_neighbor_keeps_its_p1_len() {
        // B [1300,1340) は伸ばせない。 P1 は A (1000, 350)、B (1350, 40)。
        let frames = standard_frames(&[(1000, 1300), (1300, 1340)], 3000);
        let scene = |a_manual: Option<(i64, u64)>| {
            let mut a = note(1, 1000, 1300);
            if let Some((start, len)) = a_manual {
                a = with_manual(a, start, len);
            }
            let notes = vec![a, with_quantize(note(2, 1300, 1340), 1350, 40)];
            spans_of(&resolve(notes, Some(&frames), 3000))
        };
        assert_eq!(scene(None), [(1000, 350), (1350, 40)]);
        assert_eq!(scene(Some((1100, 300))), [(1100, 300), (1400, 40)]);
        assert_eq!(scene(Some((900, 300))), [(900, 300), (1200, 40)]);
    }

    #[test]
    fn a_manual_equal_to_src_but_not_to_p1_is_a_time_edit() {
        // A の手の値は `src` のまま、P1 の A は (1000, 350)。 B は A に付き、終わりは P1 の 1650。
        let scene = |a_manual: (i64, u64)| {
            let (notes, frames) = glued_pair(
                |note| with_manual(note, a_manual.0, a_manual.1),
                |note| with_quantize(note, 1350, 300),
            );
            resolve(notes, Some(&frames), 3000)
        };
        let map = scene((1000, 300));
        assert!(map.has_time_edit());
        assert_eq!(spans_of(&map), [(1000, 300), (1300, 350)]);
        assert_eq!(flags_of(&map), [(false, false), (false, false)]);
        // 手の値が P1 と同じなら、P1 と同じ配置。
        let same = scene((1000, 350));
        assert_eq!(spans_of(&same), [(1000, 350), (1350, 300)]);
        assert_eq!(flags_of(&same), [(false, false), (false, false)]);
    }

    #[test]
    fn identity_when_p1_and_every_manual_stay_at_src() {
        let frames = standard_frames(&[(0, 300), (300, 600)], 3000);
        let notes = |a_manual: Option<(i64, u64)>| {
            // 曲の頭の間が 0 フレームなので A は動けない。 B の値は `src` と同じ。
            let mut a = with_quantize(note(1, 0, 300), 10, 300);
            if let Some((start, len)) = a_manual {
                a = with_manual(a, start, len);
            }
            vec![a, with_quantize(note(2, 300, 600), 300, 300)]
        };
        for a_manual in [None, Some((0, 300))] {
            let map = resolve(notes(a_manual), Some(&frames), 3000);
            assert_eq!(map.segments(), &[identity_segment(3000)], "{a_manual:?}");
            assert_eq!(spans_of(&map), [(0, 300), (300, 300)]);
            // 恒等の時間マップは伸縮比を持たない。
            assert!(
                map.notes().iter().all(|note| note.stretch.is_none()),
                "{a_manual:?}"
            );
            let quantized = quantized_map(notes(a_manual), Some(&frames), 3000);
            assert_eq!(quantized.segments(), &[identity_segment(3000)]);
            assert_eq!(spans_of(&quantized), [(0, 300), (300, 300)]);
        }
    }

    #[test]
    fn the_quantized_map_ignores_the_manuals() {
        let (notes, frames) = glued_pair(
            |note| with_manual(note, 900, 300),
            |note| with_quantize(note, 1350, 300),
        );
        let map = quantized_map(notes, Some(&frames), 3000);
        assert_eq!(spans_of(&map), [(1000, 350), (1350, 300)]);
        assert_eq!(flags_of(&map), [(false, false), (false, false)]);
        // `manual` のない版の時間マップと、区分まで同じ。
        let (without, frames) = glued_pair(|note| note, |note| with_quantize(note, 1350, 300));
        assert_eq!(map, resolve(without, Some(&frames), 3000));
    }

    #[test]
    fn the_quantized_map_is_identity_without_frames_or_quantizes() {
        let (notes, frames) = glued_pair(|note| with_manual(note, 900, 300), |note| note);
        for (case, frames) in [("値なし", Some(&frames)), ("フレームなし", None)] {
            let map = quantized_map(notes.clone(), frames, 3000);
            assert_eq!(map.segments(), &[identity_segment(3000)], "{case}");
            assert_eq!(spans_of(&map), [(1000, 300), (1300, 300)], "{case}");
            assert_eq!(flags_of(&map), [(false, false), (false, false)], "{case}");
        }
        let (notes, _) = glued_pair(
            |note| with_manual(note, 900, 300),
            |note| with_quantize(note, 1350, 300),
        );
        let map = quantized_map(notes, None, 3000);
        assert_eq!(map.segments(), &[identity_segment(3000)]);
        assert_eq!(flags_of(&map), [(false, false), (false, false)]);
    }

    #[test]
    fn settle_rewrites_only_the_start_of_a_value_that_p1_moves() {
        // 曲の頭の間の G は 5。 (0, 500) は (5, 500) になる。 長さは希望の長さのまま。
        let frames = standard_frames(&[(1000, 1300)], 3000);
        let of = |start, len| {
            settled(
                vec![with_quantize(note(1, 1000, 1300), start, len)],
                Some(&frames),
                3000,
            )
        };
        assert_eq!(of(0, 500), [(NoteId(1), Some(span(5, 500)))]);
        assert_eq!(of(0, 300), [(NoteId(1), Some(span(5, 300)))]);
        // 限界の中の値は直さない。 長さが希望より短く置かれても直さない。
        assert_eq!(of(1100, 300), []);
        assert_eq!(of(2000, 1500), []);
    }

    #[test]
    fn settle_removes_values_that_are_the_source_position() {
        // 曲の頭の間が 0 フレームなので、開始は 0 に戻る。
        let frames = standard_frames(&[(0, 300)], 3000);
        let of = |start, len| {
            settled(
                vec![with_quantize(note(1, 0, 300), start, len)],
                Some(&frames),
                3000,
            )
        };
        assert_eq!(of(10, 300), [(NoteId(1), None)]);
        // 開始が戻っても長さが違えば、開始だけを直す。
        assert_eq!(of(10, 350), [(NoteId(1), Some(span(0, 350)))]);
        // はじめから `src` と同じ値。
        assert_eq!(of(0, 300), [(NoteId(1), None)]);
    }

    #[test]
    fn settle_skips_notes_without_a_value_and_keeps_the_others() {
        // A は値なし、B は手の値と、限界の外の自動の値 (短くできる最短の A が 100 なので 1100 まで)。
        let (notes, frames) = glued_pair(
            |note| note,
            |note| with_manual(with_quantize(note, 900, 300), 1500, 300),
        );
        assert_eq!(
            settled(notes.clone(), Some(&frames), 3000),
            [(NoteId(2), Some(span(1100, 300)))]
        );
        // 解析のフレームの値がないとき、順でないときは、何も直さない。
        assert_eq!(settled(notes.clone(), None, 3000), []);
        let broken: Vec<_> = [notes[1].clone(), notes[0].clone()]
            .into_iter()
            .flat_map(|note| phrases(vec![note]))
            .collect();
        let params = TimeMapParams::default();
        let input = TimeMapInput {
            phrases: &broken,
            frames: Some(&frames),
            source_len: FrameCount(3000),
            sample_rate: SAMPLE_RATE,
            params: &params,
        };
        assert_eq!(settle_quantizes(&input), []);
    }
}
