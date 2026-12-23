//! 再生用スナップショットのトラックごとのセグメントの列の計画 (feature doc f048 の `### スナップショットの作り方`)。
//!
//! - 編集値を持つフレーズも時間の編集もないトラック (解析結果のないトラック、歌ってみたボーカル以外のトラックを含む) は、
//!   音源の全体を参照する 1 つの要素の列にする。
//! - 解析結果を持つ歌ってみたボーカルは、時間マップ (`resolve_time_map`) と時間を変える計画 (`plan_time_segments`) で
//!   計画し、レンダリングする要素 (フレーズ、時間を変えるフレーズ、間) の結果を、使用中の結果・LRU のキャッシュの順に
//!   引く。 なければ、ワーカープールにレンダリングのジョブを、ひと続きごとにまとめて出す。
//! - 解析のフレームの値かピッチマークがないときと、レンダリングに失敗したときは、そのひと続きを元の位置の音源にする。
//! - レンダリング待ちの要素は、切り替えの単位ごとに、できた順に鳴らす列へ替える。 待ちの間は、その単位の直前の要素を
//!   鳴らし続ける。 直前の列がなければ、待ちを音源を参照する要素にした列を使う。 列の要素は、どの版 (再生の版番号) の
//!   計画の要素かを持ち、新しい版の要素を、古い番号の版のジョブの結果で置き換えない。
//!
//! UI スレッドが行うのは、計画とキャッシュの参照とジョブの発行だけで、レンダリングはしない。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use vox_engine::{PlaybackSegment, SegmentContent, SegmentSamples, TrackPlayback};
use vox_model::{
    AnalysisFrames, AnalysisHash, FrameCount, NoteId, OutputSpan, Phrase, PitchMarks,
    PitchMarksHash, SourceFrame, SourceHash, SourceRange, TimeMap, TimeMapInput, TimeMapParams,
    TimingLayers, Track, TrackFrame, TrackId, TrackRole, VocalAnalysis, resolve_time_map,
};
#[cfg(any(test, feature = "test-hooks"))]
use vox_render::VoiceRenderer;
use vox_render::{
    GAP_METHOD, GapKey, PsolaRenderer, RenderCache, RenderKey, RenderedSegment, SourceSamples,
    TimePlanInput, TimePlannedKind, TimeRenderKey, TimeRenderParams, plan_time_segments,
};

use crate::analysis_store::AnalysisStore;
use crate::pitch_mark_store::PitchMarkStore;
use crate::plan_elements::{
    Boundary, KeyInputs, PlanElement, PlanKind, runs, span_of, switch_units, with_fallbacks,
};
use crate::registry::SourceRegistry;
use crate::render_jobs::{RenderJobs, RenderRequest};
#[cfg(any(test, feature = "test-hooks"))]
use crate::render_work::Renderers;
use crate::render_work::{ElementKey, ElementWork};
use crate::source_adapter::{PcmSource, RenderedView, SegmentView};
use crate::source_segments::SourceSegments;
use crate::worker_pool::WorkerPool;

/// 計画に使う、セッションの保持の場所 (ドキュメントの版の外にある)。 `Session` が自分のフィールドへの参照から作る。
pub(crate) struct RenderInputs<'a> {
    pub analysis: &'a AnalysisStore,
    pub pitch_marks: &'a PitchMarkStore,
}

/// ソースを 1 つ読むのに要るものをまとめたもの。
struct SourceHandle {
    /// レンダリングのジョブに渡す、ソースのサンプル。
    data: Arc<dyn SourceSamples>,
    /// 音源の全体を参照するセグメント (エンジンが読む)。
    view: Arc<dyn SegmentSamples>,
    frames: FrameCount,
    sample_rate: u32,
    channels: u16,
}

/// レンダリングする要素の結果の引き当て。
enum Lookup {
    /// 結果がある。
    Ready(Arc<RenderedView>),
    /// 失敗した (ひと続きを元の位置の音源にする)。
    Failed,
    /// レンダリングの結果を待っている。
    Pending,
}

/// 直前の列がないときの全体の置き場と、列を持たない直前の列から作った要素の版番号。 どの版よりも古い。
const PLACEHOLDER_VERSION: u64 = 0;

/// 鳴らしている列の要素 1 つと、その要素の版 (その要素を作った計画の再生の版番号)。
#[derive(Clone)]
struct ColumnElement {
    segment: PlaybackSegment,
    version: u64,
    /// この要素が受け持つ元音源時刻の範囲。 `None` は、対応が分からないレンダリング結果 (版つきの要素を持たない直前の
    /// 列から来たもの)。
    source: Option<SourceRange>,
    /// 結果を出せない間の置き場 (音源を参照する) か。 置き場の版は、置き場を作った計画の版で、同じ版のジョブの結果
    /// (ピッチマークが後から届いて出したジョブ) には替わるが、古い番号の版のジョブの結果には替わらない。
    placeholder: bool,
}

impl ColumnElement {
    /// 版 `version` の計画の要素の結果に替えてよいか。 `failed` は、替える先に失敗で元の位置に戻す要素があること。 失敗の
    /// ときは、同じ版ですでに替わった要素も置き換える (ずれた音と元の位置の音はつながらないため)。
    fn replaceable_by(&self, version: u64, failed: bool) -> bool {
        self.version < version || (self.version == version && (self.placeholder || failed))
    }
}

/// トラックごとに持つ、鳴らしている列の、版つきの要素。 音源を参照する要素は、計画の要素ごとに別に持つ (隣と
/// まとめない。 まとめた列は `published`)。
struct TrackColumn {
    /// 要素から作って、再生に渡した列。
    published: Arc<[PlaybackSegment]>,
    elements: Vec<ColumnElement>,
    /// この列を作った計画の要素 (最新の版)。 次の計画が、変わっていないフレーズのレンダリングのキーを使い回すために引く。
    /// 要素が `Arc<Phrase>` を持つので、前の計画のフレーズと同じ `Arc` なら、そのフレーズの値は変わっていない。
    plan: Vec<PlanElement>,
    /// この列を作った計画の時間マップ。 次の計画が使い回すために引く。
    time_map: Option<TimeMapMemo>,
}

/// 時間マップと、それを決めた入力。 入力が同じなら、同じ `Arc` を使い回す。
///
/// 入力のうち音源の長さとサンプルレートは持たない。 同じトラックの列が生きている間は、音源が変わらないことが前提
/// (トラックの音源を差し替える操作はなく、プロジェクトを替えるときは列を捨てる)。
struct TimeMapMemo {
    analysis: AnalysisHash,
    has_frames: bool,
    notes: Vec<(NoteId, SourceRange, TimingLayers)>,
    map: Arc<TimeMap>,
}

/// 列の計画と、レンダリング結果の置き場。
pub(crate) struct SegmentPlanner {
    /// 音源を参照するセグメントの台帳。
    source_segments: SourceSegments,
    /// レンダリング結果の LRU。
    render_cache: RenderCache<ElementKey>,
    jobs: RenderJobs,
    /// 今のドキュメントの版で失敗したジョブのキー。 版が変わったら空にする。
    failed: HashSet<ElementKey>,
    /// 使用中の結果。 今の列の `Rendered` の要素と、計画に使った結果と、ジョブが動いている版の計画の結果。 キャッシュから
    /// 外れた結果も、使っている間はここにあり、出し直さない。
    in_use: HashMap<ElementKey, Arc<RenderedView>>,
    /// 受けたばかりの結果。 次の計画が使い、計画の終わりに捨てる (キャッシュに入らなかった大きい結果を、その計画が使えるように)。
    received: HashMap<ElementKey, Arc<RenderedSegment>>,
    /// 今の計画で引き当てた結果。
    touched: HashMap<ElementKey, Arc<RenderedView>>,
    /// 最新の再生の版番号 (`Playback` が `document_changed` のたびに振る番号)。
    latest_version: u64,
    /// トラックごとの、鳴らしている列の版つきの要素。
    columns: HashMap<TrackId, TrackColumn>,
    /// ジョブを出した版の計画 (トラックと版番号ごと)。 その版のジョブが動いている間だけ持つ。
    version_plans: HashMap<(TrackId, u64), Vec<PlanElement>>,
    /// 終わったジョブを出した版 (次の計画で、その版の計画との比べを行うために)。
    completed: BTreeSet<u64>,
    /// 前の計画のレンダリングのキーを使い回すか (テストで、毎回作り直す計画と比べるために切り替える)。
    #[cfg(test)]
    reuse_keys: bool,
}

impl SegmentPlanner {
    pub(crate) fn new(pool: Arc<WorkerPool>) -> SegmentPlanner {
        SegmentPlanner {
            source_segments: SourceSegments::new(),
            render_cache: RenderCache::new(),
            jobs: RenderJobs::new(pool, Arc::new(PsolaRenderer)),
            failed: HashSet::new(),
            in_use: HashMap::new(),
            received: HashMap::new(),
            touched: HashMap::new(),
            latest_version: 0,
            columns: HashMap::new(),
            version_plans: HashMap::new(),
            completed: BTreeSet::new(),
            #[cfg(test)]
            reuse_keys: true,
        }
    }

    // ---- 版の区切り ----

    /// ドキュメントの版が変わった (再生の版番号は `version`): 失敗したジョブのキーを忘れる (版が変われば、同じキーの
    /// ジョブをまた出してよい)。
    pub(crate) fn begin_version(&mut self, version: u64) {
        self.latest_version = version;
        self.failed.clear();
    }

    /// ドキュメントを差し替える (開く、新規プロジェクト、復旧): 差し替えの前に出したジョブの結果を捨て、
    /// `keep` に含まれないソースの結果とセグメントを取り除く。
    pub(crate) fn replace_document(&mut self, keep: &HashSet<SourceHash>) {
        self.jobs.new_epoch();
        self.failed.clear();
        self.in_use.clear();
        self.received.clear();
        self.columns.clear();
        self.version_plans.clear();
        self.completed.clear();
        self.source_segments.retain_sources(keep);
        self.render_cache.retain_sources(keep);
    }

    // ---- 計画 ----

    /// 1 つの計画の始め。
    pub(crate) fn begin_plan(&mut self) {
        self.touched.clear();
    }

    /// 計画の終わり。 列のないトラックの版つきの要素と、動いているジョブのない版の計画を捨てる。 使用中の結果は、今の列
    /// `columns` (トラックごと) の `Rendered` の要素、残した版の計画の要素、この計画で引き当てた結果だけに絞る (ほかの
    /// 古い結果は、キャッシュに残っていれば使える)。 版の計画の要素の結果を残すのは、その版の残りのジョブが終わるまで
    /// (間に版が変わると、古い版の結果は引かれず、キャッシュから外れていれば失われるため)。
    pub(crate) fn finish_plan<'a>(
        &mut self,
        columns: impl IntoIterator<Item = (TrackId, &'a Arc<[PlaybackSegment]>)>,
    ) {
        let columns: Vec<(TrackId, &Arc<[PlaybackSegment]>)> = columns.into_iter().collect();
        let in_columns: HashSet<*const ()> = columns
            .iter()
            .flat_map(|(_, segments)| segments.iter())
            .filter_map(|segment| match &segment.content {
                SegmentContent::Rendered(samples) => Some(Arc::as_ptr(samples).cast::<()>()),
                SegmentContent::Source { .. } => None,
            })
            .collect();
        let tracks: HashSet<TrackId> = columns.iter().map(|(track, _)| *track).collect();
        self.columns.retain(|track, _| tracks.contains(track));
        self.version_plans.retain(|(track, version), _| {
            tracks.contains(track) && self.jobs.has_version_in_flight(*version)
        });
        let awaited: HashSet<&ElementKey> = self
            .version_plans
            .values()
            .flatten()
            .filter_map(|element| match &element.kind {
                PlanKind::Render { key, .. } => Some(key.as_ref()),
                _ => None,
            })
            .collect();
        self.in_use.retain(|key, view| {
            awaited.contains(key) || in_columns.contains(&Arc::as_ptr(view).cast::<()>())
        });
        for (key, view) in self.touched.drain() {
            self.in_use.insert(key, view);
        }
        self.received.clear();
        self.completed.clear();
    }

    /// トラック `track` の列を計画する。 `prior` は、同じソースの直前の列。 登録簿にソースがなければ `None`。
    ///
    /// 最新の版の計画を求め、鳴らしている列の単位ごとに、その単位の要素がそろった版の要素に替える (終わったジョブを
    /// 出した版の計画、続けて最新の版の計画の順)。 その後、最新の版の待ちのうち、重なるジョブが動いていないひと続きの
    /// ジョブを出す。
    pub(crate) fn plan_track(
        &mut self,
        track: &Track,
        registry: &SourceRegistry,
        inputs: &RenderInputs,
        prior: Option<&Arc<[PlaybackSegment]>>,
    ) -> Option<Arc<[PlaybackSegment]>> {
        let analysis = track
            .analysis
            .as_ref()
            .filter(|_| track.role == TrackRole::CoverVocal);
        let Some(analysis) = analysis else {
            self.columns.remove(&track.id);
            return self.whole_source(track.source, registry, prior);
        };
        let handle = self.source_handle(track.source, registry)?;
        let frames = inputs.analysis.get(&analysis.frames);
        let marks = inputs.pitch_marks.get(&track.source, &analysis.frames);
        let latest = self.latest_version;
        let previous = self.columns.get(&track.id);
        let memo = time_map_memo(
            previous.and_then(|column| column.time_map.as_ref()),
            analysis,
            frames.as_deref(),
            &handle,
        );
        let plan = self.plan_elements(
            track.source,
            analysis,
            &handle,
            frames.as_deref(),
            marks.as_ref().map(|(_, hash)| *hash),
            &memo.map,
            previous.map_or(&[][..], |column| column.plan.as_slice()),
        );

        let mut elements = self.playing_elements(track.id, prior, &handle);
        let versions: Vec<u64> = self
            .completed
            .iter()
            .copied()
            .filter(|version| *version < latest)
            .chain(std::iter::once(latest))
            .collect();
        for version in versions {
            let earlier;
            let planned: &[PlanElement] = if version == latest {
                &plan
            } else if let Some(stored) = self.version_plans.get(&(track.id, version)) {
                earlier = stored.clone();
                &earlier
            } else {
                continue;
            };
            self.switch_ready_units(&mut elements, planned, version, &handle);
        }

        if let (Some(frames), Some((marks, _))) = (&frames, &marks) {
            self.submit_jobs(track.source, &plan, latest, &handle, frames, marks);
        }
        let planned_now = plan.clone();
        if plan
            .iter()
            .any(|element| matches!(element.kind, PlanKind::Render { .. }))
        {
            self.version_plans.insert((track.id, latest), plan);
        } else {
            self.version_plans.remove(&(track.id, latest));
        }

        let mut merged: Vec<PlaybackSegment> = Vec::new();
        for element in &elements {
            push_merging_sources(&mut merged, element.segment.clone());
        }
        let published = reuse_or_new(prior, merged);
        self.columns.insert(
            track.id,
            TrackColumn {
                published: Arc::clone(&published),
                elements,
                plan: planned_now,
                time_map: Some(memo),
            },
        );
        Some(published)
    }

    /// 版 `version` の計画 `plan` の待ちのジョブを、ひと続きごとにまとめて出す。 元音源の範囲が動いているジョブと重なる
    /// ひと続きは、1 つも出さない (要素ごとに出すと、版が続けて変わる間に要素ごとに違う版のジョブになり、どの版も
    /// そろわないことがある)。 失敗したキーを含むひと続きは元の位置の音源を鳴らすので、残りのジョブを出さない。
    fn submit_jobs(
        &mut self,
        source: SourceHash,
        plan: &[PlanElement],
        version: u64,
        handle: &SourceHandle,
        frames: &Arc<AnalysisFrames>,
        marks: &Arc<PitchMarks>,
    ) {
        for run in runs(plan) {
            let elements = &plan[run];
            let failed = elements.iter().any(|element| {
                matches!(&element.kind, PlanKind::Render { key, .. } if self.failed.contains(key.as_ref()))
            });
            if failed {
                continue;
            }
            // すべての要素の結果を引く (引いた結果は、ひと続きがそろうまで使用中として持つ)
            let mut pending = Vec::new();
            for element in elements {
                if let PlanKind::Render { key, work, .. } = &element.kind
                    && matches!(self.lookup(key, handle), Lookup::Pending)
                {
                    pending.push((element, key, work));
                }
            }
            let (Some(first), Some(last)) = (elements.first(), elements.last()) else {
                continue;
            };
            let range = SourceRange {
                start: first.source.start,
                end: last.source.end,
            };
            if self.jobs.overlaps_in_flight(source, &range) {
                continue;
            }
            for (element, key, work) in pending {
                self.jobs.submit(RenderRequest {
                    key: ElementKey::clone(key),
                    version,
                    source: Arc::clone(&handle.data),
                    work: work.clone(),
                    range: element.source,
                    output: element.output,
                    frames: Arc::clone(frames),
                    pitch_marks: Arc::clone(marks),
                });
            }
        }
    }

    /// 最新の版の計画の要素。 解析のフレームの値 `frames` とピッチマーク (`marks_hash`) がそろっているときは、
    /// レンダリングする要素が結果を引くキーを持つ。 そろわないときは、音源をそのまま参照するだけのひと続きのほかを、
    /// 元の位置の音源にする。 解析のフレームの値がなく、時間の編集がある (`src` と違う `timing.manual` を持つ) ときは、
    /// ひと続きの境が分からないので、全体を元の位置の音源にする。
    ///
    /// `previous` はこのトラックの前の計画。 同じ入力の要素が前の計画にあれば、そのキーを使い回す (`reusable_key`)。
    #[allow(clippy::too_many_arguments)]
    fn plan_elements(
        &self,
        source: SourceHash,
        analysis: &VocalAnalysis,
        handle: &SourceHandle,
        frames: Option<&AnalysisFrames>,
        marks_hash: Option<PitchMarksHash>,
        time_map: &Arc<TimeMap>,
        previous: &[PlanElement],
    ) -> Vec<PlanElement> {
        if frames.is_none() && has_timing_edit(&analysis.phrases) {
            let whole = source_range_from(SourceFrame(0), handle.frames);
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
            source_frames: handle.frames,
            sample_rate: handle.sample_rate,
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
                        sample_rate: handle.sample_rate,
                        method: self.method_of(&work),
                    };
                    let key = self
                        .reusable_key(previous, range, output.len, inputs, &work)
                        .unwrap_or_else(|| {
                            Arc::new(new_element_key(inputs, &work, range, output, handle.frames))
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
            let plain = matches!(element.kind, PlanKind::Source)
                && element.output == span_of(element.source);
            (!plain).then_some(false)
        })
    }

    /// `work` を作るレンダラーの手法の名前。
    fn method_of(&self, work: &ElementWork) -> &'static str {
        match work {
            ElementWork::Phrase { .. } => self.jobs.renderers().voice.method(),
            ElementWork::Time { .. } => self.jobs.renderers().time.method(),
            ElementWork::Gap { .. } => GAP_METHOD,
        }
    }

    /// 前の計画 `previous` に、元音源の範囲 `range`・入力 `inputs`・`work` が同じ要素があれば、そのキー。 フレーズは同じ
    /// `Arc` と同じ目標の範囲、時間を変えるフレーズは同じ `Arc` のフレーズと時間マップ、同じ目標の範囲と出力の長さ
    /// (`output_len`)。 間のキーは安く作れるので、毎回作る。
    fn reusable_key(
        &self,
        previous: &[PlanElement],
        range: SourceRange,
        output_len: FrameCount,
        inputs: KeyInputs,
        work: &ElementWork,
    ) -> Option<Arc<ElementKey>> {
        #[cfg(test)]
        if !self.reuse_keys {
            return None;
        }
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
            (element.source == range && *before_inputs == inputs && same_work)
                .then(|| Arc::clone(key))
        })
    }

    /// トラック `track` の、前の計画のすべてのレンダリングの要素のキー (テスト用)。
    #[cfg(test)]
    pub(crate) fn planned_element_keys(&self, track: TrackId) -> Vec<ElementKey> {
        self.columns.get(&track).map_or_else(Vec::new, |column| {
            column
                .plan
                .iter()
                .filter_map(|element| match &element.kind {
                    PlanKind::Render { key, .. } => Some(ElementKey::clone(key)),
                    _ => None,
                })
                .collect()
        })
    }

    /// トラック `track` の、前の計画の時間マップ (テスト用)。
    #[cfg(test)]
    pub(crate) fn planned_time_map(&self, track: TrackId) -> Option<Arc<TimeMap>> {
        let memo = self.columns.get(&track)?.time_map.as_ref()?;
        Some(Arc::clone(&memo.map))
    }

    /// トラック `track` の、鳴らしている列の版つきの要素の、出力の位置と元音源の範囲 (テスト用)。
    #[cfg(test)]
    pub(crate) fn playing_sources(&self, track: TrackId) -> Vec<(OutputSpan, Option<SourceRange>)> {
        self.columns.get(&track).map_or_else(Vec::new, |column| {
            column
                .elements
                .iter()
                .map(|element| (element.segment.span, element.source))
                .collect()
        })
    }

    /// 前の計画のレンダリングのキーを使い回すかを切り替える (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_key_reuse(&mut self, reuse: bool) {
        self.reuse_keys = reuse;
    }

    /// トラック `track` の、前の計画のレンダリングのキー (テスト用)。
    #[cfg(test)]
    pub(crate) fn planned_keys(&self, track: TrackId) -> Vec<RenderKey> {
        self.columns.get(&track).map_or_else(Vec::new, |column| {
            column
                .plan
                .iter()
                .filter_map(|element| match &element.kind {
                    PlanKind::Render { key, .. } => match key.as_ref() {
                        ElementKey::Phrase(key) => Some(key.clone()),
                        _ => None,
                    },
                    _ => None,
                })
                .collect()
        })
    }

    /// 今鳴らしている列の、版つきの要素。 直前の列がなければ、音源の全体を参照する置き場 1 つにする。 持っている要素が
    /// `prior` を作ったものでなければ、`prior` の要素を置き場の版にする。
    fn playing_elements(
        &self,
        track: TrackId,
        prior: Option<&Arc<[PlaybackSegment]>>,
        handle: &SourceHandle,
    ) -> Vec<ColumnElement> {
        let Some(prior) = prior else {
            return vec![ColumnElement {
                segment: source_segment(
                    span_of(source_range_from(SourceFrame(0), handle.frames)),
                    SourceFrame(0),
                    Arc::clone(&handle.view),
                ),
                version: PLACEHOLDER_VERSION,
                source: Some(source_range_from(SourceFrame(0), handle.frames)),
                placeholder: true,
            }];
        };
        if let Some(column) = self.columns.get(&track)
            && Arc::ptr_eq(&column.published, prior)
        {
            return column.elements.clone();
        }
        prior
            .iter()
            .map(|segment| ColumnElement {
                segment: segment.clone(),
                version: PLACEHOLDER_VERSION,
                source: match &segment.content {
                    SegmentContent::Source { source_start, .. } => {
                        Some(source_range_from(*source_start, segment.span.len))
                    }
                    SegmentContent::Rendered(_) => None,
                },
                placeholder: true,
            })
            .collect()
    }

    /// 鳴らしている列 `elements` を、版 `version` の計画 `plan` と比べ、計画の要素がすべてそろった単位のうち、単位の中の
    /// どの要素の版も `version` より古い単位を、計画の要素に替える。 失敗した要素を含むひと続きは、単位を比べる前に
    /// 計画のほうを元の位置の音源にし、同じ版の要素も替える。
    fn switch_ready_units(
        &mut self,
        elements: &mut Vec<ColumnElement>,
        plan: &[PlanElement],
        version: u64,
        handle: &SourceHandle,
    ) {
        let plan = with_fallbacks(plan, |element| match &element.kind {
            PlanKind::Fallback { failed } => Some(*failed),
            PlanKind::Render { key, .. } if self.failed.contains(key.as_ref()) => Some(true),
            _ => None,
        });
        // 音源を参照する要素は、どこで分けても同じ音なので、計画の要素の境で分けて、その境も単位の境にできるようにする
        split_sources(elements, &plan);
        let playing: Vec<(OutputSpan, Option<SourceRange>)> = elements
            .iter()
            .map(|element| (element.segment.span, element.source))
            .collect();
        let planned: Vec<(OutputSpan, SourceRange)> = plan
            .iter()
            .map(|element| (element.output, element.source))
            .collect();
        let mut switched = Vec::with_capacity(elements.len());
        let mut playing_from = 0;
        for (playing_unit, plan_unit) in switch_units(&playing, &planned) {
            playing_from = playing_unit.end;
            let current = &elements[playing_unit];
            let unit = &plan[plan_unit];
            let failed = unit
                .iter()
                .any(|element| matches!(element.kind, PlanKind::Fallback { failed: true }));
            let replacement = if current
                .iter()
                .all(|element| element.replaceable_by(version, failed))
            {
                self.realize_all(unit, version, handle)
            } else {
                None
            };
            match replacement {
                Some(replacement) => switched.extend(replacement),
                None => switched.extend(current.iter().cloned()),
            }
        }
        switched.extend(elements[playing_from..].iter().cloned());
        *elements = coalesce_sources(switched);
    }

    /// 計画の要素 `plan` を、版 `version` の列の要素にする。 結果を待っている要素があれば `None`。 そのときも、すべての
    /// 要素の結果を引く (引いた結果は使用中の結果になる。 最初の待ちで打ち切ると、先にできた後ろの要素の結果が、
    /// キャッシュにしか残らない)。
    fn realize_all(
        &mut self,
        plan: &[PlanElement],
        version: u64,
        handle: &SourceHandle,
    ) -> Option<Vec<ColumnElement>> {
        if plan.is_empty() {
            return None;
        }
        let realized: Vec<Option<ColumnElement>> = plan
            .iter()
            .map(|element| {
                let source = |placeholder| ColumnElement {
                    segment: source_segment(
                        element.output,
                        element.source.start,
                        Arc::clone(&handle.view),
                    ),
                    version,
                    source: Some(element.source),
                    placeholder,
                };
                match &element.kind {
                    PlanKind::Source => Some(source(false)),
                    // 解析の値がないための元の音は置き場で、同じ版のジョブの結果に替わる。 失敗は替えない
                    PlanKind::Fallback { failed } => Some(source(!failed)),
                    PlanKind::Render { key, .. } => match self.lookup(key, handle) {
                        Lookup::Ready(view) => Some(ColumnElement {
                            segment: PlaybackSegment {
                                span: element.output,
                                content: SegmentContent::Rendered(view),
                            },
                            version,
                            source: Some(element.source),
                            placeholder: false,
                        }),
                        // 失敗した要素は `with_fallbacks` で置き換え済みなので、ここには来ない
                        Lookup::Failed | Lookup::Pending => None,
                    },
                }
            })
            .collect();
        realized.into_iter().collect()
    }

    /// 音源の全体を参照する 1 要素の列。 直前の列がすでにそうなら、それを使い回す。
    pub(crate) fn whole_source(
        &mut self,
        source: SourceHash,
        registry: &SourceRegistry,
        prior: Option<&Arc<[PlaybackSegment]>>,
    ) -> Option<Arc<[PlaybackSegment]>> {
        if let Some(prior) = prior
            && prior.len() == 1
            && matches!(prior[0].content, SegmentContent::Source { .. })
        {
            return Some(Arc::clone(prior));
        }
        let handle = self.source_handle(source, registry)?;
        Some(TrackPlayback::whole_source(handle.view))
    }

    /// ソース全体のセグメントを、台帳から得て (なければ作って)、ジョブに渡すサンプルと一緒に返す。
    /// 登録簿にないソースなら `None`。
    fn source_handle(
        &mut self,
        source: SourceHash,
        registry: &SourceRegistry,
    ) -> Option<SourceHandle> {
        let pcm = registry.pcm(&source)?;
        let data: Arc<dyn SourceSamples> = Arc::new(PcmSource(pcm));
        let frames = data.frames();
        let range = SourceRange {
            start: SourceFrame(0),
            end: SourceFrame(frames.0),
        };
        let segment = self
            .source_segments
            .get_or_create(source, Arc::clone(&data), range);
        Some(SourceHandle {
            sample_rate: data.sample_rate(),
            channels: data.channels(),
            data,
            view: Arc::new(SegmentView::new(segment)),
            frames,
        })
    }

    /// レンダリングする要素の結果を、使用中の結果、受けたばかりの結果、キャッシュ、失敗の集合の順に引く。
    fn lookup(&mut self, key: &ElementKey, handle: &SourceHandle) -> Lookup {
        // 使用中の結果は、包み直さずそのまま使う (`same_content` は、`Rendered` どうしなら `Arc` のポインタと出力の始まりで判定する)
        if let Some(view) = self.in_use.get(key) {
            let view = Arc::clone(view);
            // 鳴らし続けている結果は、キャッシュでも最近使ったものにする (外れていれば何も起きない)
            let _ = self.render_cache.get(key);
            self.touched.insert(key.clone(), Arc::clone(&view));
            return Lookup::Ready(view);
        }
        // 同じ計画の中で、別のトラックが引いた結果も、包み直さずそのまま使う
        if let Some(view) = self.touched.get(key) {
            return Lookup::Ready(Arc::clone(view));
        }
        let rendered = match self.received.get(key) {
            Some(rendered) => Some(Arc::clone(rendered)),
            None => self.render_cache.get(key),
        };
        if let Some(rendered) = rendered {
            let view = Arc::new(RenderedView::new(
                rendered,
                handle.channels,
                handle.sample_rate,
            ));
            self.touched.insert(key.clone(), Arc::clone(&view));
            return Lookup::Ready(view);
        }
        if self.failed.contains(key) {
            return Lookup::Failed;
        }
        Lookup::Pending
    }

    // ---- ジョブの結果 ----

    /// 終わったジョブの結果をすべて受ける。 成功した結果はキャッシュと、次の計画のために取っておき、失敗は
    /// ログに残して失敗の集合に入れる (画面には何も出さない)。 1 つでも受けたら真。
    pub(crate) fn poll_renders(&mut self) -> bool {
        let mut received = false;
        while let Some(done) = self.jobs.try_recv() {
            received = true;
            self.completed.insert(done.version);
            match done.result {
                Ok(rendered) => {
                    self.render_cache
                        .insert(done.key.clone(), Arc::clone(&rendered));
                    self.received.insert(done.key, rendered);
                }
                Err(message) => {
                    tracing::warn!(error = %message, "render failed");
                    self.failed.insert(done.key);
                }
            }
        }
        received
    }

    // ---- 読み出し ----

    /// 音源を参照するセグメントを作った回数。
    pub(crate) fn render_count(&self) -> u64 {
        self.source_segments.render_count()
    }

    /// 音源を参照するセグメントの台帳にセグメントがあるソースの集合 (テスト用)。
    #[cfg(test)]
    pub(crate) fn cached_sources(&self) -> HashSet<SourceHash> {
        self.source_segments.cached_sources()
    }

    /// これまでに出したレンダリングのジョブの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn jobs_started(&self) -> u64 {
        self.jobs.started()
    }

    /// レンダリングのジョブの結果を受けた回数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn jobs_received(&self) -> u64 {
        self.jobs.received()
    }

    /// 今のドキュメントの版で失敗したジョブの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn failed_count(&self) -> usize {
        self.failed.len()
    }

    /// フレーズのレンダリングの手法を差し替える (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_renderer(&mut self, renderer: Arc<dyn VoiceRenderer>) {
        let renderers = Renderers {
            voice: renderer,
            ..self.jobs.renderers().clone()
        };
        self.set_renderers(renderers);
    }

    /// 3 種のレンダラーを差し替える (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_renderers(&mut self, renderers: Renderers) {
        self.jobs.set_renderers(renderers);
    }

    /// ジョブを動かすワーカープールを替える (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_pool(&mut self, pool: Arc<WorkerPool>) {
        self.jobs.set_pool(pool);
    }

    /// キャッシュの容量を替える。 キャッシュは空になる (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_cache_capacity(&mut self, bytes: usize) {
        self.render_cache = RenderCache::with_capacity(bytes);
    }
}

#[cfg(test)]
thread_local! {
    /// フレーズを持つキー (`RenderKey`・`TimeRenderKey`) を作った数 (テストのときだけ。 計画は呼び出したスレッドで動く)。
    pub(crate) static RENDER_KEY_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 再生の計画の要素 (元音源の範囲 `range`、出力の位置 `output`) のキーを作る。 フレーズを持つキーを作った数を、テストの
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

/// `src` と違う `timing.manual` を持つ音符があるか。
///
/// `vox_model` の時間マップが恒等にするかを決める条件 (非公開の `manual_equals_src`) と同じ。 片方を変えるときは、
/// もう片方も合わせる。
fn has_timing_edit(phrases: &[Arc<Phrase>]) -> bool {
    phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .any(|note| {
            note.timing.manual.is_some_and(|manual| {
                u64::try_from(manual.start.0) != Ok(note.src.start.0)
                    || manual.len != note.src.len()
            })
        })
}

/// `analysis` の時間マップ。 `previous` と入力が同じなら、その時間マップの `Arc` を使い回す (音高のドラッグで、
/// 時間マップを求め直さないように)。
fn time_map_memo(
    previous: Option<&TimeMapMemo>,
    analysis: &VocalAnalysis,
    frames: Option<&AnalysisFrames>,
    handle: &SourceHandle,
) -> TimeMapMemo {
    let notes: Vec<(NoteId, SourceRange, TimingLayers)> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| (note.id, note.src, note.timing))
        .collect();
    let has_frames = frames.is_some();
    let map = match previous {
        Some(memo)
            if memo.analysis == analysis.frames
                && memo.has_frames == has_frames
                && memo.notes == notes =>
        {
            Arc::clone(&memo.map)
        }
        _ => Arc::new(resolve_time_map(&TimeMapInput {
            phrases: &analysis.phrases,
            frames,
            source_len: handle.frames,
            sample_rate: handle.sample_rate,
            params: &TimeMapParams::default(),
        })),
    };
    TimeMapMemo {
        analysis: analysis.frames,
        has_frames,
        notes,
        map,
    }
}

/// 要素 `segment` の出力時刻の範囲を、同じ値の `SourceRange` で返す (テスト用。 ずれのない列では、元音源時刻の範囲と同じ)。
#[cfg(test)]
pub(crate) fn range_of(segment: &PlaybackSegment) -> SourceRange {
    SourceRange {
        start: SourceFrame(segment.output_start()),
        end: SourceFrame(segment.output_end()),
    }
}

/// 音源の全体 `samples` の `source_start` からを、出力時刻の範囲 `span` で参照する要素。
fn source_segment(
    span: OutputSpan,
    source_start: SourceFrame,
    samples: Arc<dyn SegmentSamples>,
) -> PlaybackSegment {
    PlaybackSegment {
        span,
        content: SegmentContent::Source {
            samples,
            source_start,
        },
    }
}

/// `start` から `len` の元音源時刻の範囲。
fn source_range_from(start: SourceFrame, len: FrameCount) -> SourceRange {
    SourceRange {
        start,
        end: SourceFrame(start.0 + len.0),
    }
}

/// `elements` のうち音源を参照する要素を、`plan` の要素の境のうち、その要素の対応が境の前後の元音源時刻の両方と一致する
/// 所で分ける (版はそのまま)。
fn split_sources(elements: &mut Vec<ColumnElement>, plan: &[PlanElement]) {
    let boundaries: Vec<Boundary> = plan
        .windows(2)
        .map(|pair| Boundary::between(pair[0].output, pair[0].source, pair[1].source))
        .collect();
    let mut split = Vec::with_capacity(elements.len());
    for element in elements.drain(..) {
        let SegmentContent::Source { source_start, .. } = element.segment.content else {
            split.push(element);
            continue;
        };
        let (first, end) = (element.segment.output_start(), element.segment.output_end());
        let mut start = first;
        for boundary in &boundaries {
            let Ok(at) = u64::try_from(boundary.output) else {
                continue;
            };
            if start < at && at < end {
                let mapped = source_start.0 + (at - first);
                if boundary.source_before == mapped && boundary.source_after == mapped {
                    split.push(piece_of(&element, start, at));
                    start = at;
                }
            }
        }
        split.push(piece_of(&element, start, end));
    }
    *elements = split;
}

/// 音源を参照する要素 `element` の、出力時刻 `[start, end)` の部分。
fn piece_of(element: &ColumnElement, start: u64, end: u64) -> ColumnElement {
    let SegmentContent::Source {
        samples,
        source_start,
    } = &element.segment.content
    else {
        debug_assert!(false, "音源を参照する要素だけを渡す");
        return element.clone();
    };
    let source_start = SourceFrame(source_start.0 + (start - element.segment.output_start()));
    let len = FrameCount(end - start);
    ColumnElement {
        segment: source_segment(
            OutputSpan {
                start: TrackFrame(start as i64),
                len,
            },
            source_start,
            Arc::clone(samples),
        ),
        version: element.version,
        source: Some(source_range_from(source_start, len)),
        placeholder: element.placeholder,
    }
}

/// `next` が `last` の続きか。 両方が音源を参照し、出力時刻 (`last` の終わりが `next` の始まり) と元音源時刻 (`last` の
/// 元音源の始まりに長さを足した位置が `next` の元音源の始まり) の両方で隙間なく続くときだけ真。 どちらかが飛ぶ・重なるなら、
/// 1 つの要素にすると読む位置が変わるので偽。
fn continues(last: &PlaybackSegment, next: &PlaybackSegment) -> bool {
    let (
        SegmentContent::Source {
            source_start: last_source,
            ..
        },
        SegmentContent::Source {
            source_start: next_source,
            ..
        },
    ) = (&last.content, &next.content)
    else {
        return false;
    };
    last.output_end() == next.output_start()
        && last_source.0.checked_add(last.span.len.0) == Some(next_source.0)
}

/// 隙間なく続く、音源を参照する要素で、版と置き場かどうかが同じものを 1 つにまとめる (分けた要素が増え続けないように)。
fn coalesce_sources(elements: Vec<ColumnElement>) -> Vec<ColumnElement> {
    let mut merged: Vec<ColumnElement> = Vec::with_capacity(elements.len());
    for element in elements {
        if let Some(last) = merged.last_mut()
            && last.version == element.version
            && last.placeholder == element.placeholder
            && continues(&last.segment, &element.segment)
        {
            last.segment.span.len =
                FrameCount(last.segment.span.len.0 + element.segment.span.len.0);
            last.source = last
                .source
                .map(|source| source_range_from(source.start, last.segment.span.len));
            continue;
        }
        merged.push(element);
    }
    merged
}

/// 直前の要素が音源を参照し、`next` も音源を参照して隙間なく続くなら、1 つにまとめる。 そうでなければ並べる。
fn push_merging_sources(elements: &mut Vec<PlaybackSegment>, next: PlaybackSegment) {
    if let Some(last) = elements.last_mut()
        && continues(last, &next)
    {
        last.span.len = FrameCount(last.span.len.0 + next.span.len.0);
        return;
    }
    elements.push(next);
}

/// `elements` が `prior` と要素ごとに同じ範囲・同じ中身なら `prior` を、そうでなければ `elements` の列を返す。
fn reuse_or_new(
    prior: Option<&Arc<[PlaybackSegment]>>,
    elements: Vec<PlaybackSegment>,
) -> Arc<[PlaybackSegment]> {
    if let Some(prior) = prior
        && prior.len() == elements.len()
        && prior
            .iter()
            .zip(&elements)
            .all(|(before, after)| before.span == after.span && before.same_content(after))
    {
        return Arc::clone(prior);
    }
    Arc::from(elements)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_model::{Cents, FrameClass, Layered, Note};
    use vox_render::{GapKey, TimeRenderParams};

    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// 中身を持たない音源 (要素の組み立てだけを確かめるテスト用)。
    struct EmptySamples;

    impl SegmentSamples for EmptySamples {
        fn interleaved(&self) -> &[f32] {
            &[]
        }
        fn channels(&self) -> u16 {
            1
        }
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn frames(&self) -> FrameCount {
            FrameCount(0)
        }
    }

    /// 出力時刻 `[output_start, output_start + len)` を、元音源時刻 `source_start` から参照する要素。
    fn source_part(
        samples: &Arc<dyn SegmentSamples>,
        output_start: u64,
        len: u64,
        source_start: u64,
    ) -> PlaybackSegment {
        PlaybackSegment {
            span: OutputSpan {
                start: TrackFrame(output_start as i64),
                len: FrameCount(len),
            },
            content: SegmentContent::Source {
                samples: Arc::clone(samples),
                source_start: SourceFrame(source_start),
            },
        }
    }

    fn element_of(segment: PlaybackSegment) -> ColumnElement {
        let source = match &segment.content {
            SegmentContent::Source { source_start, .. } => {
                Some(span(source_start.0, source_start.0 + segment.span.len.0))
            }
            SegmentContent::Rendered(_) => None,
        };
        ColumnElement {
            segment,
            version: 1,
            source,
            placeholder: false,
        }
    }

    /// 要素の (出力の始まり, 長さ, 元音源の始まり)。
    fn parts_of(segments: &[PlaybackSegment]) -> Vec<(u64, u64, u64)> {
        segments
            .iter()
            .map(|segment| {
                let SegmentContent::Source { source_start, .. } = &segment.content else {
                    panic!("音源を参照する要素だけを渡す");
                };
                (segment.output_start(), segment.span.len.0, source_start.0)
            })
            .collect()
    }

    #[test]
    fn coalesce_requires_both_times_to_continue() {
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);
        let coalesced = |parts: &[(u64, u64, u64)]| {
            let elements = parts
                .iter()
                .map(|&(output, len, source)| {
                    element_of(source_part(&samples, output, len, source))
                })
                .collect();
            let merged: Vec<PlaybackSegment> = coalesce_sources(elements)
                .into_iter()
                .map(|element| element.segment)
                .collect();
            parts_of(&merged)
        };

        // 出力時刻も元音源時刻も続く: 1 つにまとめる
        assert_eq!(
            coalesced(&[(0, 300, 0), (300, 700, 300)]),
            vec![(0, 1000, 0)]
        );
        // 出力時刻は続くが、元音源時刻が戻る (200)・先へ飛ぶ (301)・1 フレーム重なる (299): まとめない
        assert_eq!(
            coalesced(&[(0, 300, 0), (300, 700, 200)]),
            vec![(0, 300, 0), (300, 700, 200)]
        );
        assert_eq!(
            coalesced(&[(0, 300, 0), (300, 700, 301)]),
            vec![(0, 300, 0), (300, 700, 301)]
        );
        assert_eq!(
            coalesced(&[(0, 300, 0), (300, 700, 299)]),
            vec![(0, 300, 0), (300, 700, 299)]
        );
        // ずれのある要素どうしでも、両方続けば 1 つにまとめる (出力 300 から元音源 200 のずれ 100)
        assert_eq!(
            coalesced(&[(300, 100, 200), (400, 100, 300), (500, 100, 400)]),
            vec![(300, 300, 200)]
        );
        // 出力時刻に隙間があれば、元音源時刻が続いてもまとめない
        assert_eq!(
            coalesced(&[(0, 300, 0), (301, 699, 300)]),
            vec![(0, 300, 0), (301, 699, 300)]
        );
    }

    #[test]
    fn push_merging_requires_both_times_to_continue() {
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);
        let pushed = |first: (u64, u64, u64), next: (u64, u64, u64)| {
            let mut elements = vec![source_part(&samples, first.0, first.1, first.2)];
            push_merging_sources(&mut elements, source_part(&samples, next.0, next.1, next.2));
            parts_of(&elements)
        };

        assert_eq!(pushed((0, 300, 0), (300, 700, 300)), vec![(0, 1000, 0)]);
        assert_eq!(
            pushed((0, 300, 0), (300, 700, 200)),
            vec![(0, 300, 0), (300, 700, 200)]
        );
        assert_eq!(
            pushed((0, 300, 0), (300, 700, 301)),
            vec![(0, 300, 0), (300, 700, 301)]
        );
        assert_eq!(
            pushed((0, 300, 0), (300, 700, 299)),
            vec![(0, 300, 0), (300, 700, 299)]
        );
        assert_eq!(
            pushed((300, 100, 200), (400, 100, 300)),
            vec![(300, 200, 200)]
        );
        assert_eq!(
            pushed((0, 300, 0), (301, 699, 300)),
            vec![(0, 300, 0), (301, 699, 300)]
        );
    }

    #[test]
    fn reuse_keeps_shifted_columns() {
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);
        let column = |parts: &[(u64, u64, u64)]| -> Vec<PlaybackSegment> {
            parts
                .iter()
                .map(|&(output, len, source)| source_part(&samples, output, len, source))
                .collect()
        };
        let backward = [(0, 300, 0), (300, 400, 400), (700, 300, 700)];
        let prior = reuse_or_new(None, column(&backward));

        // 同じ列を作り直したら、前の列をそのまま使う
        let rebuilt = reuse_or_new(Some(&prior), column(&backward));
        assert!(Arc::ptr_eq(&prior, &rebuilt));
        // 元音源の始まりだけが違う列 (出力時刻の範囲は同じ) は、使い回さない
        let other = reuse_or_new(
            Some(&prior),
            column(&[(0, 300, 0), (300, 400, 200), (700, 300, 700)]),
        );
        assert!(!Arc::ptr_eq(&prior, &other));
        // 出力時刻の範囲だけが違う列も、使い回さない
        let resplit = reuse_or_new(
            Some(&prior),
            column(&[(0, 300, 0), (300, 399, 400), (699, 301, 699)]),
        );
        assert!(!Arc::ptr_eq(&prior, &resplit));
        // 同じずれのまま分け方を変えた列は、要素の範囲が違うので使い回さない
        let split = reuse_or_new(
            Some(&prior),
            column(&[
                (0, 300, 0),
                (300, 200, 400),
                (500, 200, 600),
                (700, 300, 700),
            ]),
        );
        assert!(!Arc::ptr_eq(&prior, &split));
    }

    // SAFETY: 中身のない置き場で、`interleaved` は毎回同じ空のスライスを返し、`frames()` も 0 なので長さが合う。
    unsafe impl SourceSamples for EmptySamples {
        fn interleaved(&self) -> &[f32] {
            &[]
        }
        fn channels(&self) -> u16 {
            1
        }
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn frames(&self) -> FrameCount {
            FrameCount(0)
        }
    }

    /// 出力時刻の範囲と元音源時刻の範囲を決めた、計画の要素。
    fn plan_element(output: (u64, u64), source: (u64, u64), kind: PlanKind) -> PlanElement {
        PlanElement {
            output: span_of(span(output.0, output.1)),
            source: span(source.0, source.1),
            kind,
        }
    }

    /// 間のレンダリングの要素。
    fn gap_element(output: (u64, u64), source: (u64, u64)) -> PlanElement {
        let key = Arc::new(ElementKey::Gap(GapKey::new(
            SourceHash([1; 32]),
            FrameCount(40),
            span(source.0, source.1),
            None,
            output.1 - output.0,
            &TimeRenderParams::default(),
            48_000,
            "test",
        )));
        let kind = PlanKind::Render {
            key,
            work: ElementWork::Gap { material: None },
            inputs: KeyInputs {
                source: SourceHash([1; 32]),
                analysis: vox_model::AnalysisHash([2; 32]),
                pitch_marks: PitchMarksHash([3; 32]),
                sample_rate: 48_000,
                method: "test",
            },
        };
        plan_element(output, source, kind)
    }

    /// 長さ 40 の音源を扱う計画と、その音源。
    fn planner_and_handle() -> (SegmentPlanner, SourceHandle) {
        let handle = SourceHandle {
            data: Arc::new(EmptySamples),
            view: Arc::new(EmptySamples),
            frames: FrameCount(40),
            sample_rate: 48_000,
            channels: 1,
        };
        (SegmentPlanner::new(WorkerPool::with_threads(1)), handle)
    }

    /// 版 `version` の、レンダリング結果の要素。
    fn rendered(output: (u64, u64), source: (u64, u64), version: u64) -> ColumnElement {
        ColumnElement {
            segment: PlaybackSegment {
                span: span_of(span(output.0, output.1)),
                content: SegmentContent::Rendered(Arc::new(EmptySamples)),
            },
            version,
            source: Some(span(source.0, source.1)),
            placeholder: false,
        }
    }

    /// 列の要素の (出力の始まり, 長さ, 元音源の範囲, レンダリング結果か, 版, 置き場か)。
    type Described = (u64, u64, Option<SourceRange>, bool, u64, bool);

    fn described(elements: &[ColumnElement]) -> Vec<Described> {
        elements
            .iter()
            .map(|element| {
                if let SegmentContent::Source { source_start, .. } = &element.segment.content {
                    // 音源を参照する要素の対応は、読む位置と同じ
                    assert!(
                        element
                            .source
                            .is_none_or(|source| source.start == *source_start)
                    );
                }
                (
                    element.segment.output_start(),
                    element.segment.span.len.0,
                    element.source,
                    matches!(element.segment.content, SegmentContent::Rendered(_)),
                    element.version,
                    element.placeholder,
                )
            })
            .collect()
    }

    /// 版 `version` の、音源の全体を参照する要素。 `placeholder` が真なら置き場。
    fn whole_column(version: u64, placeholder: bool) -> ColumnElement {
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);
        ColumnElement {
            version,
            placeholder,
            ..element_of(source_part(&samples, 0, 40, 0))
        }
    }

    #[test]
    fn split_sources_ignores_a_boundary_with_another_shift() {
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);
        // 境 10・30 はずれが 0、境 20 は元音源時刻が 25 (ずれ 5)
        let plan = [
            plan_element((0, 10), (0, 10), PlanKind::Source),
            plan_element((10, 20), (10, 25), PlanKind::Source),
            plan_element((20, 30), (25, 30), PlanKind::Source),
            plan_element((30, 40), (30, 40), PlanKind::Source),
        ];
        let split = |element: ColumnElement| {
            let mut elements = vec![element];
            split_sources(&mut elements, &plan);
            described(&elements)
        };
        let part = |start: u64, len: u64, source: u64| {
            (
                start,
                len,
                Some(span(source, source + len)),
                false,
                1,
                false,
            )
        };

        assert_eq!(
            split(element_of(source_part(&samples, 0, 40, 0))),
            vec![part(0, 10, 0), part(10, 20, 10), part(30, 10, 30)]
        );
        // ずれ 5 の要素は、対応が同じ境 20 (元音源時刻 25) でだけ分ける
        assert_eq!(
            split(element_of(source_part(&samples, 0, 40, 5))),
            vec![part(0, 20, 5), part(20, 20, 25)]
        );
        let shifted = [
            plan_element((0, 20), (0, 25), PlanKind::Source),
            plan_element((20, 40), (25, 40), PlanKind::Source),
        ];
        let mut elements = vec![element_of(source_part(&samples, 10, 20, 15))];
        split_sources(&mut elements, &shifted);
        assert_eq!(
            described(&elements),
            vec![part(10, 10, 15), part(20, 10, 25)]
        );
        // 出力の長さが 0 の要素が除かれて、境の前後の元音源が違う所では分けない
        let dropped = [
            plan_element((0, 20), (0, 20), PlanKind::Source),
            plan_element((20, 40), (25, 40), PlanKind::Source),
        ];
        let mut elements = vec![element_of(source_part(&samples, 0, 40, 0))];
        split_sources(&mut elements, &dropped);
        assert_eq!(described(&elements), vec![part(0, 40, 0)]);
    }

    #[test]
    fn coalesced_elements_keep_the_source_range_of_the_whole() {
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);

        let merged = coalesce_sources(vec![
            element_of(source_part(&samples, 300, 100, 200)),
            element_of(source_part(&samples, 400, 100, 300)),
        ]);

        assert_eq!(
            described(&merged),
            vec![(300, 200, Some(span(200, 400)), false, 1, false)]
        );
    }

    #[test]
    fn a_failure_also_replaces_an_element_of_the_same_version() {
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);
        let element = |placeholder| ColumnElement {
            version: 2,
            placeholder,
            ..element_of(source_part(&samples, 0, 10, 0))
        };

        assert!(element(false).replaceable_by(2, true));
        assert!(!element(false).replaceable_by(2, false));
        assert!(element(true).replaceable_by(2, false));
        // 失敗でも、新しい版の要素は古い版に戻さない
        assert!(!element(false).replaceable_by(1, true));
        assert!(element(false).replaceable_by(3, false));
    }

    #[test]
    fn a_late_failure_replaces_the_whole_shifted_run_before_comparing_units() {
        let (mut planner, handle) = planner_and_handle();
        // 境 25 (元音源 20) は新旧で同じなので、前の要素だけが版 2 に替わっている
        let plan = [
            plan_element((0, 10), (0, 10), PlanKind::Source),
            gap_element((10, 25), (10, 20)),
            gap_element((25, 40), (20, 40)),
        ];
        let PlanKind::Render { key, .. } = &plan[2].kind else {
            unreachable!("gap_element はレンダリングの要素を作る");
        };
        planner.failed.insert(ElementKey::clone(key));
        let mut elements = vec![
            ColumnElement {
                version: 2,
                ..element_of(source_part(&handle.view, 0, 10, 0))
            },
            rendered((10, 25), (10, 20), 2),
            rendered((25, 40), (20, 40), 1),
        ];

        planner.switch_ready_units(&mut elements, &plan, 2, &handle);

        assert_eq!(
            described(&elements),
            vec![(0, 40, Some(span(0, 40)), false, 2, false)]
        );
    }

    #[test]
    fn an_unavailable_element_puts_a_placeholder_over_the_whole_run() {
        let (mut planner, handle) = planner_and_handle();
        let plan = [
            plan_element((0, 10), (0, 10), PlanKind::Source),
            plan_element((10, 25), (10, 20), PlanKind::Fallback { failed: false }),
            gap_element((25, 40), (20, 40)),
        ];
        let mut elements = vec![whole_column(1, true)];

        planner.switch_ready_units(&mut elements, &plan, 2, &handle);

        assert_eq!(
            described(&elements),
            vec![
                (0, 10, Some(span(0, 10)), false, 2, false),
                (10, 30, Some(span(10, 40)), false, 2, true),
            ]
        );
    }

    #[test]
    fn a_shifted_source_element_reads_from_its_source_range() {
        let (mut planner, handle) = planner_and_handle();
        let plan = [plan_element((10, 20), (15, 25), PlanKind::Source)];

        let elements = planner.realize_all(&plan, 1, &handle).unwrap_or_default();

        assert_eq!(
            described(&elements),
            vec![(10, 10, Some(span(15, 25)), false, 1, false)]
        );
    }

    // ---- 時間マップで作る計画の規則 ----

    /// 48000 フレームの音源を扱う計画と、その音源 (中身は読まない)。
    fn planner_and_long_handle() -> (SegmentPlanner, SourceHandle) {
        let (planner, mut handle) = planner_and_handle();
        handle.frames = FrameCount(48_000);
        (planner, handle)
    }

    /// `[start, end)` の音符 1 つ (識別子 `id`) のフレーズ。 `shift` だけ後ろへ動かす値を `timing.manual` に持つ。
    fn timed_phrase(id: u64, start: u64, end: u64, shift: i64) -> Arc<Phrase> {
        let layered = |base| Layered {
            base,
            auto: None,
            manual: None,
        };
        let base = span_of(span(start, end));
        let note = Note {
            id: NoteId(id),
            src: span(start, end),
            center: Layered {
                base: Cents(5700.0),
                auto: None,
                manual: None,
            },
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 1.0,
            tags: BTreeSet::new(),
            timing: TimingLayers {
                base,
                manual: Some(OutputSpan {
                    start: TrackFrame(base.start.0 + shift),
                    len: base.len,
                }),
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        };
        Arc::new(Phrase::new(vec![note]).expect("1 音符"))
    }

    /// `voiced` の各範囲が有声の、48000 フレーム分の解析のフレームの値。
    fn voiced_frames(voiced: &[(u64, u64)]) -> AnalysisFrames {
        let class: Vec<FrameClass> = (0..200u64)
            .map(|frame| {
                if voiced
                    .iter()
                    .any(|&(start, end)| (start..end).contains(&(frame * 240)))
                {
                    FrameClass::Voiced
                } else {
                    FrameClass::Unvoiced
                }
            })
            .collect();
        let voiced = |value: f64| -> Vec<Option<Cents>> {
            class
                .iter()
                .map(|class| (*class == FrameClass::Voiced).then_some(Cents(value)))
                .collect()
        };
        let (f0, drift) = (voiced(5700.0), voiced(0.0));
        let len = class.len();
        AnalysisFrames::new(
            48_000,
            240,
            1,
            f0,
            drift,
            vec![0.5; len],
            vec![-20.0; len],
            class,
        )
        .expect("解析のフレームの値")
    }

    fn analysis_of(phrases: Vec<Arc<Phrase>>) -> VocalAnalysis {
        VocalAnalysis {
            frames: AnalysisHash([2; 32]),
            phrases,
            next_note_id: NoteId(100),
        }
    }

    /// `analysis` の計画の要素。
    fn elements_of(
        analysis: &VocalAnalysis,
        frames: Option<&AnalysisFrames>,
        marks: Option<PitchMarksHash>,
    ) -> Vec<PlanElement> {
        let (planner, handle) = planner_and_long_handle();
        let time_map = Arc::new(resolve_time_map(&TimeMapInput {
            phrases: &analysis.phrases,
            frames,
            source_len: handle.frames,
            sample_rate: handle.sample_rate,
            params: &TimeMapParams::default(),
        }));
        planner.plan_elements(
            SourceHash([1; 32]),
            analysis,
            &handle,
            frames,
            marks,
            &time_map,
            &[],
        )
    }

    fn kind_names(plan: &[PlanElement]) -> Vec<&'static str> {
        plan.iter()
            .map(|element| match element.kind {
                PlanKind::Source => "source",
                PlanKind::Fallback { failed: false } => "unavailable",
                PlanKind::Fallback { failed: true } => "failed",
                PlanKind::Render { .. } => "render",
            })
            .collect()
    }

    #[test]
    fn missing_frames_with_a_timing_edit_make_one_fallback_over_the_track() {
        let marks = Some(PitchMarksHash([3; 32]));
        for marks in [marks, None] {
            let moved = analysis_of(vec![timed_phrase(1, 19_200, 28_800, 960)]);
            let plan = elements_of(&moved, None, marks);

            assert_eq!(kind_names(&plan), vec!["unavailable"]);
            assert_eq!(plan[0].source, span(0, 48_000));
            assert_eq!(plan[0].output, span_of(span(0, 48_000)));
        }
        // `manual` が `src` と同じなら、時間の編集はない
        let unmoved = analysis_of(vec![timed_phrase(1, 19_200, 28_800, 0)]);
        let plan = elements_of(&unmoved, None, marks);
        assert_eq!(kind_names(&plan), vec!["source"]);
    }

    #[test]
    fn without_pitch_marks_every_run_that_is_not_a_plain_source_falls_back() {
        // 動かすのは真ん中のフレーズだけで、前後のフレーズはそのまま
        let analysis = analysis_of(vec![
            timed_phrase(1, 4_800, 9_600, 0),
            timed_phrase(2, 19_200, 28_800, 960),
            timed_phrase(3, 38_400, 43_200, 0),
        ]);
        let frames = voiced_frames(&[(4_800, 9_600), (19_200, 28_800), (38_400, 43_200)]);

        let ready = elements_of(&analysis, Some(&frames), Some(PitchMarksHash([3; 32])));
        // 前提: マークがあれば、間のレンダリングと、ずれた参照がある
        assert_eq!(
            kind_names(&ready),
            vec!["source", "render", "source", "render", "source"]
        );
        let plan = elements_of(&analysis, Some(&frames), None);

        // 間だけを作るひと続きも、元の位置の 1 要素になる
        assert_eq!(kind_names(&plan), vec!["source", "unavailable", "source"]);
        assert_eq!(plan[1].source.start, ready[1].source.start);
        assert_eq!(plan[1].source.end, ready[3].source.end);
        assert_eq!(plan[1].output, span_of(plan[1].source));
    }

    #[test]
    fn a_key_is_reused_only_for_the_same_inputs() {
        let (planner, _) = planner_and_handle();
        let phrase = timed_phrase(1, 10, 20, 0);
        let other_phrase = Arc::new(Phrase::clone(&phrase));
        let map_of = || {
            Arc::new(resolve_time_map(&TimeMapInput {
                phrases: std::slice::from_ref(&phrase),
                frames: None,
                source_len: FrameCount(40),
                sample_rate: 48_000,
                params: &TimeMapParams::default(),
            }))
        };
        // 中身が同じで別の `Arc` の時間マップ
        let (time_map, other_map) = (map_of(), map_of());
        let inputs = KeyInputs {
            source: SourceHash([1; 32]),
            analysis: AnalysisHash([2; 32]),
            pitch_marks: PitchMarksHash([3; 32]),
            sample_rate: 48_000,
            method: "test",
        };
        let other_inputs = KeyInputs {
            method: "other",
            ..inputs
        };
        let (range, other_range) = (span(10, 20), span(10, 21));
        let previous_with = |work: &ElementWork| {
            let element = gap_element((10, 25), (10, 20));
            let PlanKind::Render { key, .. } = element.kind else {
                unreachable!("gap_element はレンダリングの要素を作る");
            };
            [PlanElement {
                output: element.output,
                source: range,
                kind: PlanKind::Render {
                    key,
                    work: work.clone(),
                    inputs,
                },
            }]
        };
        let reused = |previous: &[PlanElement], range, len, inputs, work: &ElementWork| {
            planner
                .reusable_key(previous, range, FrameCount(len), inputs, work)
                .is_some()
        };

        let phrase_work = |phrase: &Arc<Phrase>, target| ElementWork::Phrase {
            phrase: Arc::clone(phrase),
            target,
        };
        let work = phrase_work(&phrase, range);
        let previous = previous_with(&work);
        assert!(reused(&previous, range, 15, inputs, &work));
        assert!(!reused(&previous, other_range, 15, inputs, &work));
        assert!(!reused(&previous, range, 15, other_inputs, &work));
        for changed in [
            phrase_work(&other_phrase, range),
            phrase_work(&phrase, other_range),
        ] {
            assert!(!reused(&previous, range, 15, inputs, &changed));
        }

        let time_work =
            |phrases: &[&Arc<Phrase>], target, time_map: &Arc<TimeMap>| ElementWork::Time {
                phrases: phrases.iter().map(|phrase| Arc::clone(phrase)).collect(),
                targets: vec![target; phrases.len()],
                time_map: Arc::clone(time_map),
            };
        let work = time_work(&[&phrase], range, &time_map);
        let previous = previous_with(&work);
        assert!(reused(&previous, range, 15, inputs, &work));
        assert!(!reused(&previous, other_range, 15, inputs, &work));
        assert!(!reused(&previous, range, 16, inputs, &work));
        assert!(!reused(&previous, range, 15, other_inputs, &work));
        for changed in [
            time_work(&[&other_phrase], range, &time_map),
            time_work(&[&phrase, &phrase], range, &time_map),
            time_work(&[&phrase], other_range, &time_map),
            time_work(&[&phrase], range, &other_map),
            phrase_work(&phrase, range),
        ] {
            assert!(!reused(&previous, range, 15, inputs, &changed));
        }

        // 間のキーは毎回作る
        let work = ElementWork::Gap { material: None };
        assert!(!reused(&previous_with(&work), range, 15, inputs, &work));
    }

    /// 音源そのままの 0..10 の後に、間を含むひと続きが 2 つ (間 2 つの 10..30 と、間 1 つの 30..40) ある計画。
    fn two_runs() -> [PlanElement; 4] {
        [
            plan_element((0, 10), (0, 10), PlanKind::Source),
            gap_element((10, 25), (10, 20)),
            gap_element((25, 30), (20, 30)),
            gap_element((30, 40), (30, 40)),
        ]
    }

    /// `two_runs` の待ちのジョブを出し、出したジョブの数を返す。
    fn submit_two_runs(planner: &mut SegmentPlanner, handle: &SourceHandle) -> u64 {
        let before = planner.jobs.started();
        let frames = Arc::new(voiced_frames(&[]));
        let marks = Arc::new(
            PitchMarks::new(
                SourceHash([1; 32]),
                AnalysisHash([2; 32]),
                48_000,
                1,
                Vec::new(),
            )
            .expect("空のマーク"),
        );
        planner.submit_jobs(SourceHash([1; 32]), &two_runs(), 2, handle, &frames, &marks);
        planner.jobs.started() - before
    }

    #[test]
    fn a_run_starts_no_job_while_a_job_of_its_range_is_running() {
        let (mut planner, handle) = planner_and_handle();
        assert_eq!(submit_two_runs(&mut planner, &handle), 3);

        // 1 つ目のひと続きの、後ろの間とは重ならない範囲のジョブが動いている
        let (mut planner, handle) = planner_and_handle();
        let running = gap_element((12, 15), (12, 15));
        let PlanKind::Render { key, work, .. } = &running.kind else {
            unreachable!("gap_element はレンダリングの要素を作る");
        };
        planner.jobs.submit(RenderRequest {
            key: ElementKey::clone(key),
            version: 1,
            source: Arc::clone(&handle.data),
            work: work.clone(),
            range: running.source,
            output: running.output,
            frames: Arc::new(voiced_frames(&[])),
            pitch_marks: Arc::new(
                PitchMarks::new(
                    SourceHash([1; 32]),
                    AnalysisHash([2; 32]),
                    48_000,
                    1,
                    Vec::new(),
                )
                .expect("空のマーク"),
            ),
        });

        // 2 つ目のひと続きのジョブだけを出す
        assert_eq!(submit_two_runs(&mut planner, &handle), 1);
    }

    #[test]
    fn a_run_with_a_failed_key_starts_no_more_jobs() {
        let (mut planner, handle) = planner_and_handle();
        let PlanKind::Render { key, .. } = &two_runs()[1].kind else {
            unreachable!("gap_element はレンダリングの要素を作る");
        };
        planner.failed.insert(ElementKey::clone(key));

        assert_eq!(submit_two_runs(&mut planner, &handle), 1);
    }

    #[test]
    fn an_untagged_rendered_element_has_an_unknown_source() {
        let (planner, handle) = planner_and_handle();
        let samples: Arc<dyn SegmentSamples> = Arc::new(EmptySamples);
        let prior: Arc<[PlaybackSegment]> = Arc::from(vec![
            source_part(&samples, 0, 10, 5),
            rendered((10, 40), (10, 40), 1).segment,
        ]);

        let elements = planner.playing_elements(TrackId(1), Some(&prior), &handle);

        assert_eq!(
            described(&elements),
            vec![
                (0, 10, Some(span(5, 15)), false, 0, true),
                (10, 30, None, true, 0, true),
            ]
        );
        let whole = planner.playing_elements(TrackId(1), None, &handle);
        assert_eq!(
            described(&whole),
            vec![(0, 40, Some(span(0, 40)), false, 0, true)]
        );
    }
}
