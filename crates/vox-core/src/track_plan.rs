//! 1 つのトラックの計画の要素とキーを作る処理。 状態を持たない。 再生の `SegmentPlanner` と書き出しで共有し、同じ版の
//! 同じ入力からは、同じキー・同じ要素になる。

use std::sync::Arc;

use vox_model::{
    AnalysisFrames, FrameCount, OutputSpan, Phrase, PitchMarksHash, SourceFrame, SourceHash,
    SourceRange, TimeMap, Track, TrackRole, VocalAnalysis,
};
use vox_render::{
    GAP_METHOD, GapKey, RenderKey, TimePlanInput, TimePlannedKind, TimeRenderKey, TimeRenderParams,
    plan_time_segments,
};

use crate::plan_elements::{KeyInputs, PlanElement, PlanKind, span_of, with_fallbacks};
use crate::render_work::{ElementKey, ElementWork, Renderers};

/// 1 つのトラックの計画の入力。
pub(crate) struct TrackPlanInput<'a> {
    pub source: SourceHash,
    pub analysis: &'a VocalAnalysis,
    pub source_frames: FrameCount,
    pub sample_rate: u32,
    pub frames: Option<&'a AnalysisFrames>,
    pub marks_hash: Option<PitchMarksHash>,
    pub time_map: &'a Arc<TimeMap>,
    pub renderers: &'a Renderers,
    /// 前の計画。 同じ入力の要素のキーを使い回す。 なければ空。
    pub previous: &'a [PlanElement],
}

/// レンダリングの計画に使う解析結果 (歌ってみたボーカルだけが持つ)。
pub(crate) fn planned_analysis(track: &Track) -> Option<&VocalAnalysis> {
    track
        .analysis
        .as_ref()
        .filter(|_| track.role == TrackRole::CoverVocal)
}

/// 版のトラックの計画の要素。 解析のフレームの値 `frames` とピッチマーク (`marks_hash`) がそろっているときは、
/// レンダリングする要素が結果を引くキーを持つ。 そろわないときは、音源をそのまま参照するだけのひと続きのほかを、
/// 元の位置の音源にする。 解析のフレームの値がなく、時間の編集がある (`src` と違う `timing.manual` か、自動の値を持つ)
/// ときは、ひと続きの境が分からないので、全体を元の位置の音源にする。
///
/// 同じ入力の要素が前の計画 (`previous`) にあれば、そのキーを使い回す (`reusable_key`)。
pub(crate) fn plan_track_elements(input: &TrackPlanInput<'_>) -> Vec<PlanElement> {
    let TrackPlanInput {
        source,
        analysis,
        source_frames,
        sample_rate,
        frames,
        marks_hash,
        time_map,
        renderers,
        previous,
    } = *input;
    if frames.is_none() && has_timing_edit(&analysis.phrases) {
        let whole = SourceRange {
            start: SourceFrame(0),
            end: SourceFrame(source_frames.0),
        };
        return vec![PlanElement {
            output: span_of(whole),
            source: whole,
            kind: PlanKind::Fallback { failed: false },
        }];
    }
    let marks_hash = marks_hash.filter(|_| frames.is_some());
    let plan: Vec<PlanElement> = plan_time_segments(&TimePlanInput {
        phrases: &analysis.phrases,
        time_map,
        frames,
        source_frames,
        sample_rate,
        params: &TimeRenderParams::default(),
    })
    .into_iter()
    .map(|planned| {
        let (output, range) = (planned.output, planned.source);
        let kind = match (work_of(planned.kind, time_map), marks_hash) {
            (None, _) => PlanKind::Source,
            (Some(_), None) => PlanKind::Fallback { failed: false },
            (Some(work), Some(pitch_marks)) => {
                let inputs = KeyInputs {
                    source,
                    analysis: analysis.frames,
                    pitch_marks,
                    sample_rate,
                    method: method_of(renderers, &work),
                };
                let key =
                    reusable_key(previous, range, output.len, inputs, &work).unwrap_or_else(|| {
                        Arc::new(new_element_key(inputs, &work, range, output, source_frames))
                    });
                PlanKind::Render { key, work, inputs }
            }
        };
        PlanElement {
            output,
            source: range,
            kind,
        }
    })
    .collect();
    if marks_hash.is_some() {
        return plan;
    }
    with_fallbacks(&plan, |element| {
        let plain =
            matches!(element.kind, PlanKind::Source) && element.output == span_of(element.source);
        (!plain).then_some(false)
    })
}

/// `work` を作るレンダラーの手法の名前。
fn method_of(renderers: &Renderers, work: &ElementWork) -> &'static str {
    match work {
        ElementWork::Phrase { .. } => renderers.voice.method(),
        ElementWork::Time { .. } => renderers.time.method(),
        ElementWork::Gap { .. } => GAP_METHOD,
    }
}

/// 前の計画 `previous` に、元音源の範囲 `range`・入力 `inputs`・`work` が同じ要素があれば、そのキー。 フレーズは同じ
/// `Arc` と同じ目標の範囲、時間を変えるフレーズは同じ `Arc` のフレーズと時間マップ、同じ目標の範囲と出力の長さ
/// (`output_len`)。 間のキーは安く作れるので、毎回作る。
pub(crate) fn reusable_key(
    previous: &[PlanElement],
    range: SourceRange,
    output_len: FrameCount,
    inputs: KeyInputs,
    work: &ElementWork,
) -> Option<Arc<ElementKey>> {
    previous.iter().find_map(|element| {
        let PlanKind::Render {
            key,
            work: before,
            inputs: before_inputs,
        } = &element.kind
        else {
            return None;
        };
        let same_work = match (before, work) {
            (
                ElementWork::Phrase {
                    phrase: before,
                    target: before_target,
                },
                ElementWork::Phrase { phrase, target },
            ) => Arc::ptr_eq(before, phrase) && before_target == target,
            (
                ElementWork::Time {
                    phrases: before,
                    targets: before_targets,
                    time_map: before_map,
                },
                ElementWork::Time {
                    phrases,
                    targets,
                    time_map,
                },
            ) => {
                before.len() == phrases.len()
                    && before
                        .iter()
                        .zip(phrases)
                        .all(|(before, phrase)| Arc::ptr_eq(before, phrase))
                    && before_targets == targets
                    && element.output.len == output_len
                    && Arc::ptr_eq(before_map, time_map)
            }
            _ => false,
        };
        (element.source == range && *before_inputs == inputs && same_work).then(|| Arc::clone(key))
    })
}

#[cfg(test)]
thread_local! {
    /// フレーズを持つキー (`RenderKey`・`TimeRenderKey`) を作った数 (テストのときだけ。 計画は呼び出したスレッドで動く)。
    pub(crate) static RENDER_KEY_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 計画の要素 (元音源の範囲 `range`、出力の位置 `output`) のキーを作る。 フレーズを持つキーを作った数を、テストの
/// ときだけ数える。
fn new_element_key(
    inputs: KeyInputs,
    work: &ElementWork,
    range: SourceRange,
    output: OutputSpan,
    source_frames: FrameCount,
) -> ElementKey {
    #[cfg(test)]
    if !matches!(work, ElementWork::Gap { .. }) {
        RENDER_KEY_BUILDS.with(|builds| builds.set(builds.get() + 1));
    }
    match work {
        ElementWork::Phrase { phrase, target } => ElementKey::Phrase(RenderKey::with_target(
            inputs.source,
            inputs.analysis,
            inputs.pitch_marks,
            phrase,
            range,
            *target,
            inputs.sample_rate,
            inputs.method,
        )),
        ElementWork::Time {
            phrases,
            targets,
            time_map,
        } => ElementKey::Time(TimeRenderKey::new(
            inputs.source,
            inputs.analysis,
            inputs.pitch_marks,
            phrases,
            targets,
            range,
            output,
            time_map,
            &TimeRenderParams::default(),
            inputs.sample_rate,
            inputs.method,
        )),
        ElementWork::Gap { material } => ElementKey::Gap(GapKey::new(
            inputs.source,
            source_frames,
            range,
            *material,
            output.len.0,
            &TimeRenderParams::default(),
            inputs.sample_rate,
            inputs.method,
        )),
    }
}

/// 計画の要素の種類から、レンダリングに要る値。 音源をそのまま参照する要素は `None`。
fn work_of(kind: TimePlannedKind, time_map: &Arc<TimeMap>) -> Option<ElementWork> {
    match kind {
        TimePlannedKind::Source => None,
        TimePlannedKind::Render { phrase, target } => Some(ElementWork::Phrase { phrase, target }),
        TimePlannedKind::TimeRender { phrases, targets } => Some(ElementWork::Time {
            phrases,
            targets,
            time_map: Arc::clone(time_map),
        }),
        // 間の元音源の範囲は、要素の元音源の範囲と同じなので持たない
        TimePlannedKind::Gap {
            region: _,
            material,
        } => Some(ElementWork::Gap { material }),
    }
}

/// 自動の値 (`timing.quantize`) か、`src` と違う `timing.manual` を持つ音符があるか。
///
/// `timing.manual` の条件は、`vox_model` の時間マップが恒等にするかを決める条件 (非公開の `manual_equals_src`) と同じ。
/// 片方を変えるときは、もう片方も合わせる。 自動の値は、解析のフレームの値がないと置かれる位置 (P1) が分からないので、
/// 値があれば時間の編集とみなす。
fn has_timing_edit(phrases: &[Arc<Phrase>]) -> bool {
    phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .any(|note| {
            note.timing.quantize.is_some()
                || note.timing.manual.is_some_and(|manual| {
                    u64::try_from(manual.start.0) != Ok(note.src.start.0)
                        || manual.len != note.src.len()
                })
        })
}

#[cfg(test)]
mod tests {
    use vox_model::{AnalysisHash, FrameOffset, NoteId, TrackId, TrackKey};

    use super::*;

    #[test]
    fn only_a_cover_vocal_has_a_planned_analysis() {
        let analysis = VocalAnalysis {
            frames: AnalysisHash([2; 32]),
            phrases: Vec::new(),
            next_note_id: NoteId(1),
        };
        let track = |role, analysis| Track {
            id: TrackId(1),
            role,
            source: SourceHash([1; 32]),
            name: String::new(),
            volume_db: 0.0,
            pan: 0.0,
            fade_in: FrameCount(0),
            fade_out: FrameCount(0),
            mute: false,
            solo: false,
            visible: true,
            offset: FrameOffset(0),
            offset_by_hand: false,
            follows_original: true,
            key: TrackKey::default(),
            note_matches: Default::default(),
            analysis,
        };

        for role in [
            TrackRole::Karaoke,
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
            TrackRole::OriginalKaraoke,
        ] {
            let track = track(role, Some(analysis.clone()));
            assert_eq!(planned_analysis(&track), None, "{role:?}");
        }
        let cover = track(TrackRole::CoverVocal, Some(analysis.clone()));
        assert_eq!(planned_analysis(&cover), Some(&analysis));
        let unanalyzed = track(TrackRole::CoverVocal, None);
        assert_eq!(planned_analysis(&unanalyzed), None);
    }
}
