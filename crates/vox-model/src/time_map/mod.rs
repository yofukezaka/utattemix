//! 音符の開始位置と長さの値から、元音源時刻と出力時刻の対応 (時間マップ) を求める純粋な関数。
//!
//! 開始位置補正は受け取らない。 出力時刻は開始位置補正を足す前の値。

use std::sync::Arc;

use crate::{
    AnalysisFrames, FrameCount, FrameOffset, Note, NoteId, OutputSpan, Phrase, SourceFrame,
    SourceRange, TrackFrame,
};

mod layout;
mod params;
mod resolve;
mod segments;
mod voiced_consonant;

#[cfg(test)]
mod fixture;
#[cfg(test)]
mod proptests;

pub use params::TimeMapParams;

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

/// 手で決めた音符の値が `src` と同じか (開始位置と長さのどちらも)。
///
/// `vox_core` の再生の計画の `has_timing_edit` が同じ条件を持つ。 片方を変えるときは、もう片方も合わせる。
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

/// 時間マップを求める。
///
/// `manual` がどの音符にもない、`frames` が `None`、すべての `manual` が `src` と同じ、のどれかなら
/// 解析のフレームの値を読まずに恒等の時間マップを返す。 音符が元音源時刻の順でない、または重なる
/// (フレーズの間で起こりうる壊れた入力) ときも、音を変えず恒等の時間マップを返す。
pub fn resolve_time_map(input: &TimeMapInput) -> TimeMap {
    let notes: Vec<&Note> = input
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .collect();
    let source_len = input.source_len.0;
    let Some(frames) = input.frames else {
        return TimeMap::identity(&notes, source_len);
    };
    if notes.iter().all(|note| manual_equals_src(note)) || !notes_are_in_order(&notes) {
        return TimeMap::identity(&notes, source_len);
    }
    let lengths = params::lengths(input.params, input.sample_rate);
    let layout = layout::layout_track(&notes, frames, source_len, &lengths);
    let placements = resolve::resolve_placements(&notes, &layout, source_len);
    debug_assert_eq!(notes.len(), placements.len());
    debug_assert_eq!(notes.len(), layout.notes.len());
    let resolved = notes
        .iter()
        .zip(&placements)
        .zip(&layout.notes)
        .map(|((note, placement), note_layout)| ResolvedNote {
            id: note.id,
            span: OutputSpan {
                start: TrackFrame(i64::try_from(placement.start).unwrap_or(i64::MAX)),
                len: FrameCount(placement.len),
            },
            start_differs: placement.start_differs(note),
            len_differs: placement.len_differs(note),
            stretch: segments::stretch_of(
                note_layout,
                placement,
                input.params.stretch_min,
                input.params.stretch_max,
            ),
        })
        .collect();
    TimeMap {
        segments: segments::build_segments(&layout, &placements, source_len),
        notes: resolved,
    }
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
}
