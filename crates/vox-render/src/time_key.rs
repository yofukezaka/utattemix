//! 時間を変えるレンダリングと間のレンダリングのキャッシュキー。
//!
//! キーは、結果を決める値そのもの (`derive(Hash, Eq)`) で、内容のハッシュではない。 今の `RenderKey` と同じ方式。
//! 時間マップの部分は、要素の範囲の出力に効く区分と音符の位置を、範囲の始まりからの相対で持つ。 フレーズを
//! 丸ごと同じ量だけずらしても、キーは変わらない。 `timing.manual` の有無はキーに入れない (解決した結果が
//! 同じなら同じキーになる)。

use std::sync::Arc;

use vox_model::{
    AnalysisHash, FrameCount, OutputSpan, Phrase, PitchMarksHash, SegmentKind, SourceHash,
    SourceRange, TimeMap, TimeSegment,
};

use crate::cache::{NoteKey, note_keys};
use crate::gap_render::widened_material;
use crate::renderer::frames_in_ms;
use crate::time_plan::joint_frames;
use crate::time_render::is_unchanged_span;
use crate::{SourceKeyed, TimeRenderParams};

/// 時間を変えるレンダリング (`PsolaTimeRenderer`) の結果のキー。 レンダリングの結果を決める値だけを持つ。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TimeRenderKey {
    source: SourceHash,
    analysis: AnalysisHash,
    pitch_marks: PitchMarksHash,
    /// 元音源の範囲 (絶対)。
    range: SourceRange,
    /// フレーズごとの、目標のカーブを求める範囲 (絶対)。 足りないフレーズは `range`。
    targets: Vec<SourceRange>,
    output_len: u64,
    sample_rate: u32,
    method: &'static str,
    /// フレーズごとの、音符の値。
    phrases: Vec<Vec<NoteKey>>,
    map: TimeMapPart,
    params: ParamsKey,
}

impl TimeRenderKey {
    /// `phrases` は要素に含まれるフレーズ (元音源時刻の順)、`targets` はそのフレーズごとの目標の範囲、`range` は
    /// 要素の元音源の範囲、`output` は要素の出力の位置、`time_map` はトラック全体の時間マップ。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: SourceHash,
        analysis: AnalysisHash,
        pitch_marks: PitchMarksHash,
        phrases: &[Arc<Phrase>],
        targets: &[SourceRange],
        range: SourceRange,
        output: OutputSpan,
        time_map: &TimeMap,
        params: &TimeRenderParams,
        sample_rate: u32,
        method: &'static str,
    ) -> TimeRenderKey {
        TimeRenderKey {
            source,
            analysis,
            pitch_marks,
            range,
            targets: (0..phrases.len())
                .map(|index| targets.get(index).copied().unwrap_or(range))
                .collect(),
            output_len: output.len.0,
            sample_rate,
            method,
            phrases: phrases.iter().map(|phrase| note_keys(phrase)).collect(),
            map: TimeMapPart::new(time_map, phrases, range, output, params, sample_rate),
            params: ParamsKey::new(params),
        }
    }
}

impl SourceKeyed for TimeRenderKey {
    fn source(&self) -> SourceHash {
        self.source
    }
}

/// 間のレンダリング (`render_gap`) の結果のキー。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GapKey {
    source: SourceHash,
    region: SourceRange,
    /// 素材の範囲 (広げた後。 音源の長さで切ったもの)。 `render_gap` が使う範囲と同じ。
    material: SourceRange,
    output_len: u64,
    params: ParamsKey,
    sample_rate: u32,
    method: &'static str,
}

impl GapKey {
    /// `source_frames` は音源のフレーム数 (`source.frames()` と同じ値を渡す)。 素材の範囲を、`render_gap` と同じ広げ方 (`widened_material`) で
    /// 広げた後の範囲にするのに使う。 `material` は延ばす区分が持つ、素材を広げてよい範囲 (縮める区分は `None`)。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: SourceHash,
        source_frames: FrameCount,
        region: SourceRange,
        material: Option<SourceRange>,
        output_len: u64,
        params: &TimeRenderParams,
        sample_rate: u32,
        method: &'static str,
    ) -> GapKey {
        let frames = usize::try_from(source_frames.0).unwrap_or(usize::MAX);
        let repeat_min = frames_in_ms(sample_rate, u64::from(params.repeat_min_ms));
        let widened = widened_material(region, material, repeat_min, frames);
        GapKey {
            source,
            region,
            material: SourceRange {
                start: vox_model::SourceFrame(widened.start as u64),
                end: vox_model::SourceFrame(widened.end as u64),
            },
            output_len,
            params: ParamsKey::new(params),
            sample_rate,
            method,
        }
    }
}

impl SourceKeyed for GapKey {
    fn source(&self) -> SourceHash {
        self.source
    }
}

/// 出力に効く数値。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ParamsKey {
    joint_ms: u32,
    repeat_min_ms: u32,
    repeat_max_ms: u32,
}

impl ParamsKey {
    fn new(params: &TimeRenderParams) -> ParamsKey {
        ParamsKey {
            joint_ms: params.joint_ms,
            repeat_min_ms: params.repeat_min_ms,
            repeat_max_ms: params.repeat_max_ms,
        }
    }
}

/// 時間マップのうち、要素の出力に効く部分。 元音源の側は要素の元音源の範囲の始まりからの相対、出力の側は要素の
/// 出力の始まりからの相対で持つ。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TimeMapPart {
    /// 要素の範囲に重なる区分。
    segments: Vec<SegmentKey>,
    /// 要素に含まれる音符の解決した位置 `(出力の始まりからの相対の開始, 長さ)`。
    notes: Vec<(i64, u64)>,
    /// フレーズごとに、まとめた要素の中で今の経路の結果に置き換える (端数が届かない所を写す) か。 レンダラーと同じ判定
    /// (`is_unchanged_span`) で、フレーズが 2 つ以上の要素で、そのフレーズの区分がすべて 1:1 でずれがちょうど 0 のとき。
    /// 区分の `shift` は相対の位置に含まれるので、ずれ 0 と丸ごとのずれはここで区別する。 フレーズが 1 つの要素では
    /// 常に偽にして、丸ごとずらしてもキーを変えない。
    overwritten: Vec<bool>,
    next: NextKey,
}

/// 時間マップの区分 1 つ。 `Identity` の `shift` は、相対の位置の差に含まれるので入れない。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SegmentKey {
    source_start: i64,
    source_len: u64,
    output_start: i64,
    output_len: u64,
    /// `Identity` 0・`VowelStretch` 1・`GapShrink` 2・`GapExtend` 3。
    kind: u8,
    /// `GapExtend` の素材を広げてよい範囲 `(元音源の範囲の始まりからの相対の開始, 長さ)`。
    material: Option<(i64, u64)>,
}

/// 要素に含まれる最後の音符の、次の音符までの間。 音符の直後の部分の長さに効く。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum NextKey {
    /// 次の音符がない (音源の終わりまで)。
    End,
    /// 次の音符までの間。 つなぎの長さを超える間は、つなぎの長さ + 1 にそろえる (超えていれば、長さは結果に効かない)。
    /// `known` は、次の音符の位置が時間マップから求まったか。
    Gap { len: u64, known: bool },
}

impl TimeMapPart {
    fn new(
        time_map: &TimeMap,
        phrases: &[Arc<Phrase>],
        range: SourceRange,
        output: OutputSpan,
        params: &TimeRenderParams,
        sample_rate: u32,
    ) -> TimeMapPart {
        let segments = time_map
            .segments()
            .iter()
            .filter(|segment| {
                segment.source.start.0 < range.end.0 && range.start.0 < segment.source.end.0
            })
            .map(|segment| SegmentKey::new(segment, range, output))
            .collect();
        let notes = phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .filter_map(|note| time_map.note(note.id))
            .map(|resolved| {
                (
                    resolved.span.start.0.saturating_sub(output.start.0),
                    resolved.span.len.0,
                )
            })
            .collect();
        let overwritten = phrases
            .iter()
            .map(|phrase| {
                let span = phrase.notes().first().zip(phrase.notes().last());
                phrases.len() >= 2
                    && span.is_some_and(|(first, last)| {
                        is_unchanged_span(time_map.segments(), first.src.start.0, last.src.end.0)
                    })
            })
            .collect();
        TimeMapPart {
            segments,
            notes,
            overwritten,
            next: next_key(
                time_map,
                phrases,
                range,
                joint_frames(sample_rate, params.joint_ms),
            ),
        }
    }
}

impl SegmentKey {
    /// 1:1 の区分は、要素の範囲に収まる部分だけを持つ (範囲の外の長さで、キーを変えない)。 ほかの区分は、
    /// 計画が区分の境で範囲を切るので、全体を持つ。
    fn new(segment: &TimeSegment, range: SourceRange, output: OutputSpan) -> SegmentKey {
        let (kind, material) = match &segment.kind {
            SegmentKind::Identity { .. } => (0, None),
            SegmentKind::VowelStretch => (1, None),
            SegmentKind::GapShrink => (2, None),
            SegmentKind::GapExtend { material } => (
                3,
                Some((
                    relative(material.start.0, range.start.0),
                    material.end.0.saturating_sub(material.start.0),
                )),
            ),
        };
        let (mut source_start, mut source_end) = (segment.source.start.0, segment.source.end.0);
        let mut output_start = segment.output.start.0;
        let mut output_len = segment.output.len.0;
        if kind == 0 {
            let clipped_start = source_start.max(range.start.0);
            let clipped_end = source_end.min(range.end.0).max(clipped_start);
            output_start =
                output_start.saturating_add(to_i64(clipped_start.saturating_sub(source_start)));
            output_len = clipped_end - clipped_start;
            source_start = clipped_start;
            source_end = clipped_end;
        }
        SegmentKey {
            source_start: relative(source_start, range.start.0),
            source_len: source_end.saturating_sub(source_start),
            output_start: output_start.saturating_sub(output.start.0),
            output_len,
            kind,
            material,
        }
    }
}

/// 要素に含まれる最後の音符の次の音符までの間を、レンダリングと同じ手順 (時間マップの音符の列から、次の音符の
/// 出だしの出力の位置を元音源の位置に戻す) で求める。
fn next_key(
    time_map: &TimeMap,
    phrases: &[Arc<Phrase>],
    range: SourceRange,
    joint: u64,
) -> NextKey {
    let Some(last) = phrases.last().and_then(|phrase| phrase.notes().last()) else {
        return NextKey::End;
    };
    let end = last.src.end.0;
    let notes = time_map.notes();
    let Some(position) = notes.iter().position(|note| note.id == last.id) else {
        return NextKey::Gap {
            len: range.end.0.saturating_sub(end).min(joint + 1),
            known: false,
        };
    };
    let Some(next) = notes.get(position + 1) else {
        return NextKey::End;
    };
    let output_start = next.span.start.0;
    let next_start = time_map
        .segments()
        .iter()
        .find(|segment| {
            segment.output.start.0 <= output_start
                && output_start
                    < segment
                        .output
                        .start
                        .0
                        .saturating_add(to_i64(segment.output.len.0))
        })
        .and_then(|segment| match segment.kind {
            SegmentKind::Identity { shift } => {
                u64::try_from(output_start.saturating_sub(shift.0)).ok()
            }
            _ => None,
        });
    match next_start {
        Some(start) => NextKey::Gap {
            len: start.saturating_sub(end).min(joint + 1),
            known: true,
        },
        None => NextKey::Gap {
            len: range.end.0.saturating_sub(end).min(joint + 1),
            known: false,
        },
    }
}

/// `value` の、`origin` からの相対。
fn relative(value: u64, origin: u64) -> i64 {
    to_i64(value).saturating_sub(to_i64(origin))
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use vox_model::{
        AnalysisFrames, Cents, FrameClass, Note, NoteId, PitchMarks, SourceFrame, TimeMapInput,
        TrackFrame, resolve_time_map,
    };
    use vox_testkit::{formant_voice, silence};

    use super::*;
    use crate::test_fixture::{
        PITCH, RATE, VecSource, note, painted_frames, range_of, without_short_gaps,
    };
    use crate::{
        GapRenderInput, PhraseRenderInput, PlannedSegment, PsolaRenderer, PsolaTimeRenderer,
        RenderKey, TimePlanInput, TimePlannedKind, TimePlannedSegment, TimeRenderInput,
        TimeVoiceRenderer, VoiceRenderer, plan_segments, plan_time_segments, render_gap,
    };

    /// トラックの長さ (サンプル数)。 240 サンプルのフレーム 2000 個分。
    const TRACK_LEN: u64 = 480_000;
    const METHOD: &str = "psola-time-1";

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    fn span_of(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    /// 開始位置・長さの値 `manual` と、音高の編集 `edited` を持つ音符。
    fn timed_note(id: u64, start: u64, end: u64, manual: Option<(i64, u64)>, edited: bool) -> Note {
        let mut note = note(start, end);
        note.id = NoteId(id);
        if edited {
            note.center.manual = Some(Cents(6100.0));
        }
        note.timing.manual = manual.map(|(start, len)| span_of(start, len));
        note
    }

    fn phrase_of(notes: Vec<Note>) -> Arc<Phrase> {
        Arc::new(Phrase::new(notes).unwrap())
    }

    /// 無音の中に、`voiced` のフレームの範囲だけ有声の、`frame_count` フレームの解析のフレームの値。
    fn frames_of(
        frame_count: usize,
        voiced: impl IntoIterator<Item = Range<usize>>,
    ) -> AnalysisFrames {
        let paints: Vec<(Range<usize>, FrameClass, f32)> = voiced
            .into_iter()
            .map(|frames| (frames, FrameClass::Voiced, -10.0))
            .collect();
        painted_frames(frame_count, (FrameClass::Silence, -60.0), &paints)
    }

    /// 時間マップ。 1 つ目と 2 つ目のフレーズの間 (120) が 2 つ目の位置に合わせて延びる場面を使うので、短い間なしにする
    /// (既定の上限では短い間になり、間の長さが変わらず 1 つ目の母音が伸び縮みする)。
    fn resolved(phrases: &[Arc<Phrase>], frames: &AnalysisFrames, total: u64) -> TimeMap {
        let map_params = without_short_gaps();
        resolve_time_map(&TimeMapInput {
            phrases,
            frames: Some(frames),
            source_len: FrameCount(total),
            sample_rate: RATE,
            params: &map_params,
        })
    }

    /// トラックのフレーズと、その時間マップ・計画。
    struct Track {
        time_map: TimeMap,
        plan: Vec<TimePlannedSegment>,
    }

    fn track(phrases: &[Arc<Phrase>], frames: &AnalysisFrames, total: u64) -> Track {
        let time_map = resolved(phrases, frames, total);
        let params = TimeRenderParams::default();
        let plan = plan_time_segments(&TimePlanInput {
            phrases,
            time_map: &time_map,
            frames: Some(frames),
            source_frames: FrameCount(total),
            sample_rate: RATE,
            params: &params,
        });
        Track { time_map, plan }
    }

    fn time_render_key_with(
        element: &TimePlannedSegment,
        time_map: &TimeMap,
        params: &TimeRenderParams,
    ) -> TimeRenderKey {
        let TimePlannedKind::TimeRender { phrases, targets } = &element.kind else {
            panic!("時間を変えるレンダリングの要素でない: {element:?}");
        };
        TimeRenderKey::new(
            hash(1),
            AnalysisHash([2; 32]),
            PitchMarksHash([3; 32]),
            phrases,
            targets,
            element.source,
            element.output,
            time_map,
            params,
            RATE,
            METHOD,
        )
    }

    impl Track {
        /// 計画のただ 1 つの時間を変えるレンダリングの要素。
        fn block(&self) -> &TimePlannedSegment {
            let blocks: Vec<&TimePlannedSegment> = self
                .plan
                .iter()
                .filter(|element| matches!(element.kind, TimePlannedKind::TimeRender { .. }))
                .collect();
            assert_eq!(blocks.len(), 1, "{:?}", self.plan);
            blocks[0]
        }

        fn key(&self) -> TimeRenderKey {
            time_render_key_with(self.block(), &self.time_map, &TimeRenderParams::default())
        }

        /// 1 つ目の音符の終わりから 2 つ目の音符の始まりまでの、出力の間の長さ。
        fn first_gap(&self) -> i64 {
            let notes = self.time_map.notes();
            notes[1].span.start.0 - (notes[0].span.start.0 + to_i64(notes[0].span.len.0))
        }
    }

    /// 1 つ目のフレーズ [96000, 108000) は `p1_manual` で母音を伸ばす。 2 つ目のフレーズ [108120, 120120) は `p2_manual`
    /// で動かす。 間 (120) はつなぎの長さ (240) 以下なので、1 つ目の時間を変えるレンダリングの範囲に入る。
    /// 3 つ目のフレーズ [300000, 312000) は `p3_manual` で動かす (なしなら動かさない)。
    fn three_phrases(
        p1_manual: (i64, u64),
        p2_manual: (i64, u64),
        p3_manual: Option<(i64, u64)>,
    ) -> Track {
        let phrases = vec![
            phrase_of(vec![timed_note(1, 96_000, 108_000, Some(p1_manual), false)]),
            phrase_of(vec![timed_note(
                2,
                108_120,
                120_120,
                Some(p2_manual),
                false,
            )]),
            phrase_of(vec![timed_note(3, 300_000, 312_000, p3_manual, false)]),
        ];
        let frames = frames_of(2_000, [400..450, 451..501, 1_250..1_300]);
        track(&phrases, &frames, TRACK_LEN)
    }

    /// 1 つ目 [96000, 108000) を伸ばし、2 つ目を 110640 へ動かす (間は 120 から 240 へ延びる)。 `unvoiced` のフレームは
    /// 有声でない。
    fn track_with_unvoiced(unvoiced: Option<Range<usize>>) -> Track {
        let phrases = vec![
            phrase_of(vec![timed_note(
                1,
                96_000,
                108_000,
                Some((96_000, 14_400)),
                false,
            )]),
            phrase_of(vec![timed_note(
                2,
                108_120,
                120_120,
                Some((110_640, 12_000)),
                false,
            )]),
        ];
        let mut paints = vec![
            (400..450, FrameClass::Voiced, -10.0),
            (451..501, FrameClass::Voiced, -10.0),
        ];
        if let Some(frames) = unvoiced {
            paints.push((frames, FrameClass::Unvoiced, -30.0));
        }
        let frames = painted_frames(2_000, (FrameClass::Silence, -60.0), &paints);
        track(&phrases, &frames, TRACK_LEN)
    }

    #[test]
    fn a_change_of_the_segments_alone_changes_the_key() {
        // 1 つ目の終わりの手前のフレーム (449) が有声でないと、母音を伸縮する所が手前で終わる。 音符の位置も、
        // 要素の範囲も、出力の長さも同じで、区分だけが違う
        let plain = track_with_unvoiced(None);
        let broken = track_with_unvoiced(Some(449..450));
        assert_eq!(
            [plain.first_gap(), broken.first_gap()],
            [240, 240],
            "間は 120 から 240 へ延びる"
        );
        assert_ne!(plain.time_map.segments(), broken.time_map.segments());
        let spans = |track: &Track| {
            track
                .time_map
                .notes()
                .iter()
                .map(|note| (note.span.start.0, note.span.len.0))
                .collect::<Vec<_>>()
        };
        assert_eq!(spans(&plain), spans(&broken));
        assert_eq!(plain.block().source, broken.block().source);
        assert_eq!(plain.block().output, broken.block().output);
        assert_ne!(plain.key(), broken.key());
    }

    fn segment(source: (u64, u64), output: (i64, u64), kind: SegmentKind) -> TimeSegment {
        TimeSegment {
            source: range_of(source.0, source.1),
            output: span_of(output.0, output.1),
            kind,
        }
    }

    fn segment_key(segment: &TimeSegment) -> SegmentKey {
        SegmentKey::new(segment, range_of(1_000, 2_000), span_of(5_000, 1_000))
    }

    #[test]
    fn a_gap_segment_key_follows_its_kind_and_material() {
        use vox_model::FrameOffset;

        let extend = |material: (u64, u64)| {
            segment_key(&segment(
                (1_000, 2_000),
                (5_000, 1_500),
                SegmentKind::GapExtend {
                    material: range_of(material.0, material.1),
                },
            ))
        };
        assert_eq!(extend((900, 2_100)), extend((900, 2_100)));
        assert_ne!(extend((900, 2_100)), extend((901, 2_100)));
        assert_ne!(extend((900, 2_100)), extend((900, 2_101)));
        // 相対の位置は、範囲の始まりを基準にする
        assert_eq!(extend((900, 2_100)).material, Some((-100, 1_200)));

        // 同じ位置で種類が違う区分
        let of_kind = |kind| segment_key(&segment((1_000, 2_000), (5_000, 1_000), kind));
        let kinds = [
            of_kind(SegmentKind::Identity {
                shift: FrameOffset(4_000),
            }),
            of_kind(SegmentKind::VowelStretch),
            of_kind(SegmentKind::GapShrink),
            of_kind(SegmentKind::GapExtend {
                material: range_of(1_000, 2_000),
            }),
        ];
        for (index, key) in kinds.iter().enumerate() {
            for other in &kinds[index + 1..] {
                assert_ne!(key, other);
            }
        }
    }

    #[test]
    fn an_identity_segment_key_ignores_what_is_outside_the_range() {
        use vox_model::FrameOffset;

        // 範囲 [1000, 2000) の出力 [5000, 6000) に、1:1 (ずれ 4000) の区分が、範囲の外へ広がっていても、
        // 範囲の中の部分だけがキーに入る
        let identity = |source: (u64, u64), shift: i64| {
            segment_key(&segment(
                source,
                (source.0 as i64 + shift, source.1 - source.0),
                SegmentKind::Identity {
                    shift: FrameOffset(shift),
                },
            ))
        };
        let inside = identity((1_000, 2_000), 4_000);
        assert_eq!(identity((0, 3_000), 4_000), inside);
        assert_eq!(identity((500, 2_500), 4_000), inside);
        assert_eq!(
            inside,
            SegmentKey {
                source_start: 0,
                source_len: 1_000,
                output_start: 0,
                output_len: 1_000,
                kind: 0,
                material: None,
            }
        );
        // 範囲の中の出力の位置が違えば、別のキー (ずれは相対の位置に含まれる)
        assert_ne!(identity((1_000, 2_000), 4_001), inside);
        // 範囲の途中から始まる区分は、範囲の始まりからの相対
        assert_eq!(identity((1_300, 2_500), 4_000).source_start, 300);
        assert_eq!(identity((1_300, 2_500), 4_000).output_start, 300);
        assert_eq!(identity((1_300, 2_500), 4_000).source_len, 700);
    }

    /// くっついた 3 つのフレーズ P1 [96000, 108000)・P2 [108000, 120000)・P3 [120000, 132000) を、まとめた 1 つの
    /// 要素にする。 P1 は母音を 14400 に伸ばし、P2 は縮んで吸収する。 P3 の `timing.manual` は、全体を `shift` 動かす
    /// だけ (長さは変えない)。 `shift` が 0 なら P3 は時間の編集がなく、端数が届かない所は今の経路の結果を写す。
    fn merged_phrases(shift: i64) -> Vec<Arc<Phrase>> {
        vec![
            phrase_of(vec![timed_note(
                1,
                96_000,
                108_000,
                Some((96_000 + shift, 14_400)),
                false,
            )]),
            phrase_of(vec![timed_note(2, 108_000, 120_000, None, false)]),
            phrase_of(vec![timed_note(
                3,
                120_000,
                132_000,
                Some((120_000 + shift, 12_000)),
                false,
            )]),
        ]
    }

    fn merged_track(shift: i64) -> Track {
        let frames = frames_of(2_000, std::iter::once(380..560));
        let track = track(&merged_phrases(shift), &frames, TRACK_LEN);
        let TimePlannedKind::TimeRender { phrases, .. } = &track.block().kind else {
            unreachable!()
        };
        assert_eq!(phrases.len(), 3, "{:?}", track.plan);
        assert_eq!(track.block().source, range_of(95_040, 132_960));
        track
    }

    #[test]
    fn a_merged_element_keeps_apart_the_zero_shift_and_a_whole_shift() {
        // まとめた要素は、時間の編集がないフレーズの、端数が届かない所を今の経路の結果で置き換える。 置き換えるのは
        // 区分がずれ 0 のときだけなので、ずれ 0 と丸ごと動かしたものは、範囲も出力の長さも同じでも別のキー。
        // 丸ごと動かす量が違うものは、同じキー
        let unmoved = merged_track(0);
        let by_1440 = merged_track(1_440);
        let by_2880 = merged_track(2_880);
        assert_eq!(unmoved.block().output.len, by_1440.block().output.len);
        assert_ne!(unmoved.key(), by_1440.key());
        assert_ne!(unmoved.key(), by_2880.key());
        assert_ne!(by_1440.block().output.start, by_2880.block().output.start);
        assert_eq!(by_1440.key(), by_2880.key());
    }

    #[test]
    fn a_neighbour_edit_that_changes_my_segments_changes_the_key() {
        // 1 つ目の後ろのつなぎ以下の間 (時間を変えるレンダリングの範囲に入る) は、2 つ目のフレーズの位置で長さが変わる
        let base = three_phrases((96_000, 14_400), (110_520, 12_000), None);
        let later = three_phrases((96_000, 14_400), (110_640, 12_000), None);
        let much_later = three_phrases((96_000, 14_400), (110_760, 12_000), None);
        assert_eq!(
            [base.first_gap(), later.first_gap(), much_later.first_gap()],
            [120, 240, 360],
            "間の長さは 2 つ目の位置で変わる"
        );
        assert_ne!(base.key(), later.key());
        assert_ne!(base.key(), much_later.key());
        assert_ne!(later.key(), much_later.key());
        // 要素の元音源の範囲は同じ
        assert_eq!(base.block().source, later.block().source);
        assert_eq!(base.block().source, much_later.block().source);

        // 離れた 3 つ目のフレーズの編集は、1 つ目の範囲の出力に効かない
        let far = three_phrases((96_000, 14_400), (110_520, 12_000), Some((301_440, 12_000)));
        assert_eq!(far.block().source, base.block().source);
        assert_eq!(far.key(), base.key());
    }

    #[test]
    fn a_whole_shift_keeps_the_key() {
        // 1 つ目と 2 つ目のフレーズを丸ごと同じ量だけ動かす。 要素の出力の位置は変わるが、区分と音符の位置は、
        // 要素の始まりからの相対で同じ
        let shifted =
            |shift: i64| three_phrases((96_000 + shift, 14_400), (110_520 + shift, 12_000), None);
        let by_1440 = shifted(1_440);
        let by_2880 = shifted(2_880);
        assert_ne!(
            by_1440.block().output.start,
            by_2880.block().output.start,
            "出力の位置は違う"
        );
        assert_eq!(by_1440.block().source, by_2880.block().source);
        assert_eq!(by_1440.key(), by_2880.key());
        // 同じ量のずれでも、伸縮する量が違えば別のキー
        let longer = three_phrases(
            (96_000 + 1_440, 14_640),
            (110_520 + 1_440 + 240, 12_000),
            None,
        );
        assert_ne!(longer.key(), by_1440.key());
    }

    #[test]
    fn equal_resolved_maps_give_equal_keys() {
        // 2 つ目のフレーズを 110400 に置くと、1 つ目の長さは 14280 に縮められる。 1 つ目の `timing.manual` の長さが
        // 14400 でも 14280 でも、解決した結果は同じで、キーも同じ
        let requested = three_phrases((96_000, 14_400), (110_400, 12_000), None);
        let resolved_value = three_phrases((96_000, 14_280), (110_400, 12_000), None);
        let spans = |track: &Track| {
            track
                .time_map
                .notes()
                .iter()
                .map(|note| (note.span.start.0, note.span.len.0))
                .collect::<Vec<_>>()
        };
        assert_eq!(spans(&requested), spans(&resolved_value));
        assert_eq!(
            requested.time_map.segments(),
            resolved_value.time_map.segments()
        );
        assert_eq!(requested.key(), resolved_value.key());
        // 解決した結果が違えば、別のキー
        let other = three_phrases((96_000, 14_280), (110_520, 12_000), None);
        assert_ne!(spans(&other), spans(&requested));
        assert_ne!(other.key(), requested.key());
    }

    #[test]
    fn different_params_or_material_give_different_keys() {
        let track = three_phrases((96_000, 14_400), (110_520, 12_000), None);
        let element = track.block();
        let key_of =
            |params: &TimeRenderParams| time_render_key_with(element, &track.time_map, params);
        let base = key_of(&TimeRenderParams::default());
        assert_eq!(base, key_of(&TimeRenderParams::default()));
        for changed in [
            TimeRenderParams {
                joint_ms: 6,
                ..TimeRenderParams::default()
            },
            TimeRenderParams {
                repeat_min_ms: 21,
                ..TimeRenderParams::default()
            },
            TimeRenderParams {
                repeat_max_ms: 51,
                ..TimeRenderParams::default()
            },
        ] {
            assert_ne!(key_of(&changed), base, "{changed:?}");
        }

        // 入力のほかの値
        let params = TimeRenderParams::default();
        let TimePlannedKind::TimeRender { phrases, targets } = &element.kind else {
            panic!("{element:?}");
        };
        let build = |source: u8,
                     targets: &[SourceRange],
                     range: SourceRange,
                     output: OutputSpan,
                     rate: u32,
                     method: &'static str| {
            TimeRenderKey::new(
                hash(source),
                AnalysisHash([2; 32]),
                PitchMarksHash([3; 32]),
                phrases,
                targets,
                range,
                output,
                &track.time_map,
                &params,
                rate,
                method,
            )
        };
        let same = build(1, targets, element.source, element.output, RATE, METHOD);
        assert_eq!(same, base);
        assert_ne!(
            build(2, targets, element.source, element.output, RATE, METHOD),
            base
        );
        let mut other_targets = targets.clone();
        other_targets[0].end.0 += 1;
        assert_ne!(
            build(
                1,
                &other_targets,
                element.source,
                element.output,
                RATE,
                METHOD
            ),
            base
        );
        let mut other_range = element.source;
        other_range.end.0 += 1;
        assert_ne!(
            build(1, targets, other_range, element.output, RATE, METHOD),
            base
        );
        let mut other_output = element.output;
        other_output.len.0 += 1;
        assert_ne!(
            build(1, targets, element.source, other_output, RATE, METHOD),
            base
        );
        assert_ne!(
            build(1, targets, element.source, element.output, 44_100, METHOD),
            base
        );
        assert_ne!(
            build(
                1,
                targets,
                element.source,
                element.output,
                RATE,
                "psola-time-2"
            ),
            base
        );
        // `targets` が足りないフレーズは `range` を目標にするので、`range` を並べたものと同じキー
        let all_range = vec![element.source; phrases.len()];
        assert_eq!(
            build(1, &all_range, element.source, element.output, RATE, METHOD),
            build(1, &[], element.source, element.output, RATE, METHOD)
        );
    }

    /// 音符の値を変えるとキーが変わる。
    #[test]
    fn a_note_value_changes_the_key() {
        let key_with_center = |manual: Option<f64>| {
            let mut first = timed_note(1, 96_000, 108_000, Some((96_000, 14_400)), false);
            first.center.manual = manual.map(Cents);
            let phrases = vec![phrase_of(vec![first])];
            let frames = frames_of(2_000, std::iter::once(400..450));
            track(&phrases, &frames, TRACK_LEN).key()
        };
        assert_eq!(key_with_center(None), key_with_center(None));
        assert_ne!(key_with_center(Some(6_100.0)), key_with_center(None));
    }

    /// 1 つ目のフレーズ [96000, 108000) を伸ばし、2 つ目のフレーズを、間 `gap` を保って後ろへ動かした (間は変わらない)。
    fn track_with_gap(gap: u64) -> Track {
        let phrases = vec![
            phrase_of(vec![timed_note(
                1,
                96_000,
                108_000,
                Some((96_000, 14_400)),
                false,
            )]),
            phrase_of(vec![timed_note(
                2,
                108_000 + gap,
                120_000 + gap,
                Some((110_400 + gap as i64, 12_000)),
                false,
            )]),
        ];
        let frames = frames_of(2_000, [400..450, 450..500, 600..650]);
        track(&phrases, &frames, TRACK_LEN)
    }

    // 範囲の終わりの先の音符までの間は、つなぎの長さ (240) 以下なら音符の直後の部分の長さに効くので、キーに入る。
    // つなぎの長さを超える間は、同じ扱いなので、キーは同じ。
    #[test]
    fn the_gap_to_the_next_note_changes_the_key_only_up_to_the_joint() {
        let at_joint = track_with_gap(240);
        let after_joint = track_with_gap(241);
        // 範囲も出力の長さも同じ (間を 1:1 で写す)
        assert_eq!(at_joint.block().source, after_joint.block().source);
        assert_eq!(at_joint.block().output.len, after_joint.block().output.len);
        assert_ne!(at_joint.key(), after_joint.key());

        // 間が 1920 以上なら、のりしろは 20 ms (960) で、範囲が同じになる。 つなぎの長さを超えた間は区別しない
        let long = track_with_gap(2_000);
        let longer = track_with_gap(3_000);
        assert_eq!(long.block().source, longer.block().source);
        assert_eq!(long.block().source.end.0, 108_960);
        assert_eq!(long.key(), longer.key());
    }

    // --- 結果が同じキー ---

    /// 長さ `len` の、母音 (220 Hz) とそのピッチマーク。 音源の位置 `at` から置く。
    fn voice_at(samples: &mut [f32], marks: &mut Vec<SourceFrame>, at: usize, len: usize) {
        let vowel = formant_voice(RATE, len, |_| PITCH, |_| 1.0);
        samples[at..at + len].copy_from_slice(&vowel.samples);
        marks.extend(
            vowel
                .cycle_starts
                .iter()
                .map(|start| SourceFrame((start + at) as u64)),
        );
    }

    #[test]
    fn the_same_key_renders_the_same_samples() {
        // 音源とフレーズは同じで、フレーズを丸ごと動かす量だけが違う 2 つ。 要素の出力の位置は違うが、キーは同じ
        let total = 96_000_usize;
        let mut samples = silence(total);
        let mut marks = Vec::new();
        voice_at(&mut samples, &mut marks, 24_000, 12_000);
        let source = VecSource(samples);
        let marks = PitchMarks::new(hash(1), AnalysisHash([2; 32]), RATE, 1, marks).unwrap();
        let frames = frames_of(total / 240, std::iter::once(100..150));
        let params = TimeRenderParams::default();
        let render = |shift: i64| {
            let phrases = vec![phrase_of(vec![timed_note(
                1,
                24_000,
                36_000,
                Some((24_000 + shift, 14_400)),
                false,
            )])];
            let track = track(&phrases, &frames, total as u64);
            let element = track.block();
            let TimePlannedKind::TimeRender { phrases, targets } = &element.kind else {
                panic!("{element:?}");
            };
            let rendered = PsolaTimeRenderer.render(&TimeRenderInput {
                source: &source,
                phrases,
                targets,
                time_map: &track.time_map,
                output: element.output,
                range: element.source,
                frames: &frames,
                pitch_marks: &marks,
                params: &params,
            });
            (track.key(), element.output.start.0, rendered.samples)
        };
        let (first_key, first_start, first) = render(1_440);
        let (second_key, second_start, second) = render(2_880);
        assert_ne!(first_start, second_start);
        assert_eq!(first_key, second_key);
        assert_eq!(first.len(), 14_640);
        assert!(first.iter().any(|&x| x != 0.0));
        let bits = |data: &[f32]| data.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&first), bits(&second));
    }

    #[test]
    fn the_same_key_renders_the_same_samples_in_a_merged_element() {
        // まとめた要素 (時間の編集がない後ろのフレーズを含む)。 同じキーのものは、ビット単位で同じ結果。
        // ずれ 0 のものは、端数が届かない所を置き換える (音を作り直す編集があれば今の経路の結果、なければ元のサンプル)
        // のでキーが違う。 このフレーズには音を作り直す編集がなく、元のサンプルを写すので、結果は同じ (キーは別のまま)
        let total = TRACK_LEN as usize;
        let mut samples = silence(total);
        let mut marks = Vec::new();
        voice_at(&mut samples, &mut marks, 91_200, 40_800);
        let source = VecSource(samples);
        let marks = PitchMarks::new(hash(1), AnalysisHash([2; 32]), RATE, 1, marks).unwrap();
        let frames = frames_of(total / 240, std::iter::once(380..560));
        let params = TimeRenderParams::default();
        let render = |shift: i64| {
            let phrases = merged_phrases(shift);
            let track = track(&phrases, &frames, total as u64);
            let element = track.block();
            let TimePlannedKind::TimeRender { phrases, targets } = &element.kind else {
                panic!("{element:?}");
            };
            assert_eq!(phrases.len(), 3, "{:?}", track.plan);
            let rendered = PsolaTimeRenderer.render(&TimeRenderInput {
                source: &source,
                phrases,
                targets,
                time_map: &track.time_map,
                output: element.output,
                range: element.source,
                frames: &frames,
                pitch_marks: &marks,
                params: &params,
            });
            let bits: Vec<u32> = rendered.samples.iter().map(|x| x.to_bits()).collect();
            (track.key(), bits)
        };
        let (key_0, bits_0) = render(0);
        let (key_1440, bits_1440) = render(1_440);
        let (key_2880, bits_2880) = render(2_880);
        assert_eq!(bits_0.len(), 37_920);
        assert_eq!(key_1440, key_2880);
        assert_eq!(bits_1440, bits_2880);
        assert_ne!(key_0, key_1440);
        assert_eq!(bits_0, bits_1440);
    }

    fn pattern(len: usize) -> Vec<f32> {
        (0..len)
            .map(|index| ((index * 7_919 + 13) % 1_000) as f32 / 1_000.0 - 0.5)
            .collect()
    }

    fn gap_key(
        region: SourceRange,
        material: Option<SourceRange>,
        output_len: u64,
        params: &TimeRenderParams,
    ) -> GapKey {
        GapKey::new(
            hash(1),
            FrameCount(10_000),
            region,
            material,
            output_len,
            params,
            RATE,
            "gap-1",
        )
    }

    fn gap_samples(
        source: &VecSource,
        region: SourceRange,
        material: Option<SourceRange>,
        output_len: u64,
        params: &TimeRenderParams,
    ) -> Vec<u32> {
        render_gap(&GapRenderInput {
            source,
            region,
            material,
            output_len,
            params,
        })
        .iter()
        .map(|x| x.to_bits())
        .collect()
    }

    #[test]
    fn gap_keys_use_the_widened_material() {
        let source = VecSource(pattern(10_000));
        let params = TimeRenderParams::default();
        // 区間 600 は繰り返す長さの下限 (20 ms = 960) より短い。 素材 (2000..5000) と (2500..4500) は、
        // どちらも 2820..3780 に広がるので、同じキー、同じ音
        let region = range_of(3_000, 3_600);
        let wide = Some(range_of(2_000, 5_000));
        let narrower = Some(range_of(2_500, 4_500));
        assert_eq!(
            gap_key(region, wide, 3_000, &params),
            gap_key(region, narrower, 3_000, &params)
        );
        assert_eq!(
            gap_samples(&source, region, wide, 3_000, &params),
            gap_samples(&source, region, narrower, 3_000, &params)
        );
        // 素材が小さく、広げた後が違えば、別のキーで別の音
        let small = Some(range_of(3_000, 3_700));
        let smaller = Some(range_of(3_000, 3_800));
        assert_ne!(
            gap_key(region, small, 3_000, &params),
            gap_key(region, smaller, 3_000, &params)
        );
        assert_ne!(
            gap_samples(&source, region, small, 3_000, &params),
            gap_samples(&source, region, smaller, 3_000, &params)
        );
        // 区間が下限以上なら広げないので、素材の有無は結果もキーも変えない
        let long = range_of(3_000, 4_200);
        assert_eq!(
            gap_key(long, None, 3_000, &params),
            gap_key(long, Some(range_of(0, 9_000)), 3_000, &params)
        );
        assert_eq!(
            gap_samples(&source, long, None, 3_000, &params),
            gap_samples(&source, long, Some(range_of(0, 9_000)), 3_000, &params)
        );
        // 区間を含まない素材は使わない (広げない)
        assert_eq!(
            gap_key(region, None, 3_000, &params),
            gap_key(region, Some(range_of(6_000, 9_000)), 3_000, &params)
        );
    }

    #[test]
    fn gap_keys_follow_every_value_that_changes_the_sound() {
        let params = TimeRenderParams::default();
        let region = range_of(3_000, 3_600);
        let material = Some(range_of(2_000, 5_000));
        let base = gap_key(region, material, 3_000, &params);
        assert_eq!(base, gap_key(region, material, 3_000, &params));
        assert_ne!(
            base,
            gap_key(range_of(3_000, 3_601), material, 3_000, &params)
        );
        assert_ne!(base, gap_key(region, material, 3_001, &params));
        for changed in [
            TimeRenderParams {
                joint_ms: 6,
                ..params
            },
            TimeRenderParams {
                repeat_min_ms: 21,
                ..params
            },
            TimeRenderParams {
                repeat_max_ms: 51,
                ..params
            },
        ] {
            assert_ne!(
                base,
                gap_key(region, material, 3_000, &changed),
                "{changed:?}"
            );
        }
        let build = |source: u8, rate: u32, method: &'static str| {
            GapKey::new(
                hash(source),
                FrameCount(10_000),
                region,
                material,
                3_000,
                &params,
                rate,
                method,
            )
        };
        assert_eq!(base, build(1, RATE, "gap-1"));
        assert_ne!(base, build(2, RATE, "gap-1"));
        assert_ne!(base, build(1, 44_100, "gap-1"));
        assert_ne!(base, build(1, RATE, "gap-2"));
        // 素材の範囲は音源の長さで切る。 音源が短いと広げ方が変わる
        let short_source = GapKey::new(
            hash(1),
            FrameCount(3_300),
            region,
            material,
            3_000,
            &params,
            RATE,
            "gap-1",
        );
        assert_ne!(base, short_source);
    }

    // --- 丸ごとずれる要素は今のキー ---

    #[test]
    fn a_shifted_render_keeps_the_current_key() {
        // フレーズ [96000, 108000) は音高だけを変える。 丸ごと動かす量が 1440 でも 2880 でも、計画は `Render` で、
        // 今のキー (のりしろを止めたので、書き出す範囲と目標の範囲を分けた `with_target`) は同じ
        let frames = frames_of(2_000, std::iter::once(400..450));
        let render_key_for = |shift: i64| {
            let phrases = vec![phrase_of(vec![timed_note(
                1,
                96_000,
                108_000,
                Some((96_000 + shift, 12_000)),
                true,
            )])];
            let track = track(&phrases, &frames, TRACK_LEN);
            let render: Vec<&TimePlannedSegment> = track
                .plan
                .iter()
                .filter(|element| matches!(element.kind, TimePlannedKind::Render { .. }))
                .collect();
            assert_eq!(render.len(), 1, "{:?}", track.plan);
            let element = render[0];
            let TimePlannedKind::Render { phrase, target } = &element.kind else {
                unreachable!()
            };
            let key = RenderKey::with_target(
                hash(1),
                AnalysisHash([2; 32]),
                PitchMarksHash([3; 32]),
                phrase,
                element.source,
                *target,
                RATE,
                "psola-1",
            );
            (key, element.output.start.0, element.source)
        };
        let (key_1440, start_1440, range_1440) = render_key_for(1_440);
        let (key_2880, start_2880, range_2880) = render_key_for(2_880);
        assert_eq!(start_1440 - range_1440.start.0 as i64, 1_440);
        assert_eq!(start_2880 - range_2880.start.0 as i64, 2_880);
        assert_eq!(range_1440, range_2880);
        assert_eq!(key_1440, key_2880);

        // ずれがなければ、のりしろを止めない (範囲 = 目標) ので、今の `RenderKey::new` と同じキー
        let (key_0, start_0, range_0) = render_key_for(0);
        assert_eq!(start_0, range_0.start.0 as i64);
        let phrase = phrase_of(vec![timed_note(
            1,
            96_000,
            108_000,
            Some((96_000, 12_000)),
            true,
        )]);
        let current = RenderKey::new(
            hash(1),
            AnalysisHash([2; 32]),
            PitchMarksHash([3; 32]),
            &phrase,
            range_0,
            RATE,
            "psola-1",
        );
        assert_eq!(key_0, current);
        assert_ne!(key_0, key_1440, "のりしろを止めたので範囲が違う");
    }

    // --- 声が途切れた後に、音高だけを変えた音符が境まで続く場合 (V10) ---

    /// くっついた 2 つのフレーズ。 1 つ目は、母音を伸ばす音符 A [96000, 108000) と、音高を変える音符 B [108000, 120000)
    /// (A の伸びを吸収して縮む)。 B の最後のフレームは有声でない。 2 つ目は [120000, 132000) で、
    /// 時間の編集がない。 `second_edited` なら音高を変える。
    fn broken_voice_phrases(second_edited: bool) -> (Vec<Arc<Phrase>>, AnalysisFrames) {
        let phrases = vec![
            phrase_of(vec![
                timed_note(1, 96_000, 108_000, Some((96_000, 14_400)), false),
                timed_note(2, 108_000, 120_000, None, true),
            ]),
            phrase_of(vec![timed_note(3, 120_000, 132_000, None, second_edited)]),
        ];
        let mut paints = vec![(400..550, FrameClass::Voiced, -10.0)];
        // B の最後のフレーム (499) で、声が途切れる。 母音を伸縮した所は、その手前で終わる
        paints.push((499..500, FrameClass::Unvoiced, -30.0));
        let frames = painted_frames(600, (FrameClass::Silence, -60.0), &paints);
        (phrases, frames)
    }

    #[test]
    fn a_pitch_only_note_after_the_voice_stops_leaves_the_next_phrase_as_it_is() {
        const TOTAL: u64 = 144_000;
        for second_edited in [true, false] {
            let (phrases, frames) = broken_voice_phrases(second_edited);
            let track = track(&phrases, &frames, TOTAL);
            let time_map = &track.time_map;
            assert!(time_map.has_time_edit());

            // 1 つ目のフレーズは時間を変えるレンダリング。 2 つ目のフレーズとはまとめない
            let time_render: Vec<&TimePlannedSegment> = track
                .plan
                .iter()
                .filter(|element| matches!(element.kind, TimePlannedKind::TimeRender { .. }))
                .collect();
            assert_eq!(time_render.len(), 1, "{:?}", track.plan);
            let TimePlannedKind::TimeRender {
                phrases: merged, ..
            } = &time_render[0].kind
            else {
                unreachable!()
            };
            assert_eq!(merged.len(), 1, "{:?}", track.plan);

            // 2 つ目のフレーズは別の要素。 音高の編集があれば `Render`、なければ `Source`
            let second_note = phrases[1].notes()[0].src;
            let covering: Vec<&TimePlannedSegment> = track
                .plan
                .iter()
                .filter(|element| {
                    element.source.start.0 < second_note.end.0
                        && second_note.start.0 < element.source.end.0
                })
                .collect();
            assert_eq!(covering.len(), 1, "{:?}", track.plan);
            let element = covering[0];
            if !second_edited {
                assert!(
                    matches!(element.kind, TimePlannedKind::Source),
                    "{element:?}"
                );
                continue;
            }
            let TimePlannedKind::Render { phrase, target } = &element.kind else {
                panic!("{element:?}");
            };
            assert!(Arc::ptr_eq(phrase, &phrases[1]));

            // 今の入口の `plan_segments` の、同じフレーズの要素と、範囲もキーも結果も同じ
            let current = plan_segments(&phrases, FrameCount(TOTAL), RATE)
                .into_iter()
                .find_map(|segment| match segment {
                    PlannedSegment::Render { phrase, range }
                        if Arc::ptr_eq(&phrase, &phrases[1]) =>
                    {
                        Some(range)
                    }
                    _ => None,
                })
                .expect("今の計画の 2 つ目のフレーズ");
            assert_eq!(element.source, current);
            assert_eq!(*target, current);
            let key_of = |range| {
                RenderKey::new(
                    hash(1),
                    AnalysisHash([2; 32]),
                    PitchMarksHash([3; 32]),
                    phrase,
                    range,
                    RATE,
                    "psola-1",
                )
            };
            let new_key = RenderKey::with_target(
                hash(1),
                AnalysisHash([2; 32]),
                PitchMarksHash([3; 32]),
                phrase,
                element.source,
                *target,
                RATE,
                "psola-1",
            );
            assert_eq!(new_key, key_of(current));

            let mut samples = silence(TOTAL as usize);
            let mut marks = Vec::new();
            voice_at(&mut samples, &mut marks, 96_000, 36_000);
            let source = VecSource(samples);
            let marks = PitchMarks::new(hash(1), AnalysisHash([2; 32]), RATE, 1, marks).unwrap();
            let render = |range: SourceRange| {
                PsolaRenderer
                    .render(&PhraseRenderInput {
                        source: &source,
                        phrase,
                        range,
                        target: range,
                        frames: &frames,
                        pitch_marks: &marks,
                    })
                    .samples
                    .iter()
                    .map(|x| x.to_bits())
                    .collect::<Vec<_>>()
            };
            assert_eq!(render(element.source), render(current));
        }
    }
}
