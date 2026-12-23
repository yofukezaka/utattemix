//! 再生用スナップショットのトラックごとのセグメントの列の計画 (feature doc f048 の `### スナップショットの作り方`)。
//!
//! - 編集値を持つフレーズのないトラック (解析結果のないトラック、歌ってみたボーカル以外のトラックを含む) は、音源の全体を
//!   参照する 1 つの要素の列にする。
//! - 解析結果を持つ歌ってみたボーカルは `plan_segments` で計画し、レンダリングするフレーズの結果を、使用中の結果・
//!   LRU のキャッシュの順に引く。 なければ、ワーカープールにレンダリングのジョブを出す。
//! - レンダリング待ちのフレーズは、変わったフレーズ (切り替えの単位) ごとに、できた順に鳴らす列へ替える。 待ちの間は、その
//!   単位の直前の要素を鳴らし続ける。 直前の列がなければ、待ちを音源を参照する要素にした列を使う。 列の要素は、
//!   どの版 (再生の版番号) の計画の要素かを持ち、新しい版の要素を、古い番号の版のジョブの結果で置き換えない。
//!
//! UI スレッドが行うのは、計画とキャッシュの参照とジョブの発行だけで、レンダリングはしない。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use vox_engine::{PlaybackSegment, SegmentContent, SegmentSamples, TrackPlayback};
use vox_model::{
    FrameCount, OutputSpan, Phrase, PitchMarksHash, SourceFrame, SourceHash, SourceRange, Track,
    TrackFrame, TrackId, TrackRole, VocalAnalysis,
};
use vox_render::{
    PlannedSegment, PsolaRenderer, RenderCache, RenderKey, RenderedSegment, SourceSamples,
    VoiceRenderer, plan_segments,
};

use crate::analysis_store::AnalysisStore;
use crate::pitch_mark_store::PitchMarkStore;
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
    /// 失敗した (音源を参照する要素にする)。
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
    /// 結果を出せない間の置き場 (音源を参照する) か。 置き場の版は、置き場を作った計画の版で、同じ版のジョブの結果
    /// (ピッチマークが後から届いて出したジョブ) には替わるが、古い番号の版のジョブの結果には替わらない。
    placeholder: bool,
}

impl ColumnElement {
    /// 版 `version` の計画の要素の結果に替えてよいか。
    fn replaceable_by(&self, version: u64) -> bool {
        self.version < version || (self.placeholder && self.version == version)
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
}

/// ある版の計画の要素 1 つ。
#[derive(Clone)]
struct PlanElement {
    range: SourceRange,
    kind: PlanKind,
}

#[derive(Clone)]
enum PlanKind {
    /// 音源をそのまま参照する。
    Source,
    /// レンダリングする範囲だが、解析のフレームの値かピッチマークがないので、音源を参照する (置き場)。
    Unavailable,
    /// レンダリングする。 `key` は `phrase` と `inputs` と要素の範囲から作った値。 `phrase` の `Arc` を持つので、次の計画が
    /// 同じ `Arc` のフレーズを見つければ、そのフレーズの値は変わっていない (持っている間は、`Arc` が指す値の持ち主は別の
    /// 値で置き換えられない)。
    Render {
        key: Arc<ElementKey>,
        phrase: Arc<Phrase>,
        inputs: KeyInputs,
    },
}

/// レンダリングのキーの、フレーズと範囲以外の入力。
#[derive(Clone, Copy, PartialEq)]
struct KeyInputs {
    source: SourceHash,
    analysis: vox_model::AnalysisHash,
    pitch_marks: PitchMarksHash,
    sample_rate: u32,
    method: &'static str,
}

/// 列の計画と、レンダリング結果の置き場。
pub(crate) struct SegmentPlanner {
    /// 音源を参照するセグメントの台帳。
    source_segments: SourceSegments,
    /// レンダリング結果の LRU。
    render_cache: RenderCache<ElementKey>,
    jobs: RenderJobs,
    renderer: Arc<dyn VoiceRenderer>,
    /// 今のドキュメントの版で失敗したジョブのキー。 版が変わったら空にする。
    failed: HashSet<ElementKey>,
    /// 使用中の結果。 今の列の `Rendered` の要素と、計画に使った結果。 キャッシュから外れた結果も、使っている間は
    /// ここにあり、出し直さない。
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
        let renderer: Arc<dyn VoiceRenderer> = Arc::new(PsolaRenderer);
        SegmentPlanner {
            source_segments: SourceSegments::new(),
            render_cache: RenderCache::new(),
            jobs: RenderJobs::new(pool, Arc::clone(&renderer)),
            renderer,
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

    /// 計画の終わり。 使用中の結果を、今の列 `columns` (トラックごと) の `Rendered` の要素と、この計画で引き当てた結果
    /// だけに絞る (列にない古い結果は、キャッシュに残っていれば使える)。 列のないトラックの版つきの要素と、動いている
    /// ジョブのない版の計画を捨てる。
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
        self.in_use
            .retain(|_, view| in_columns.contains(&Arc::as_ptr(view).cast::<()>()));
        for (key, view) in self.touched.drain() {
            self.in_use.insert(key, view);
        }
        self.received.clear();
        let tracks: HashSet<TrackId> = columns.iter().map(|(track, _)| *track).collect();
        self.columns.retain(|track, _| tracks.contains(track));
        self.version_plans.retain(|(track, version), _| {
            tracks.contains(track) && self.jobs.has_version_in_flight(*version)
        });
        self.completed.clear();
    }

    /// トラック `track` の列を計画する。 `prior` は、同じソースの直前の列。 登録簿にソースがなければ `None`。
    ///
    /// 最新の版の計画を求め、鳴らしている列の単位ごとに、その単位の要素がそろった版の要素に替える (終わったジョブを
    /// 出した版の計画、続けて最新の版の計画の順)。 その後、最新の版の待ちのうち、重なるジョブが動いていないものの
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
        let previous = self
            .columns
            .get(&track.id)
            .map_or(&[][..], |column| column.plan.as_slice());
        let plan = self.plan_elements(
            track.source,
            analysis,
            &handle,
            frames.is_some() && marks.is_some(),
            marks.as_ref().map(|(_, hash)| *hash),
            previous,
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
            for element in &plan {
                if let PlanKind::Render { key, phrase, .. } = &element.kind
                    && matches!(self.lookup(key, &handle), Lookup::Pending)
                    && !self.jobs.overlaps_in_flight(track.source, &element.range)
                {
                    self.jobs.submit(RenderRequest {
                        key: ElementKey::clone(key),
                        version: latest,
                        source: Arc::clone(&handle.data),
                        work: ElementWork::Phrase {
                            phrase: Arc::clone(phrase),
                            target: element.range,
                        },
                        range: element.range,
                        output: span_of(element.range),
                        frames: Arc::clone(frames),
                        pitch_marks: Arc::clone(marks),
                    });
                }
            }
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
            },
        );
        Some(published)
    }

    /// 最新の版の計画の要素。 レンダリングするフレーズは、解析のフレームの値とピッチマークがそろっているとき
    /// (`renderable`。 そろっていれば `marks_hash` がある) だけ、結果を引くキーを持つ。
    ///
    /// `previous` はこのトラックの前の計画。 同じ `Arc` のフレーズが、同じ範囲と同じ入力で前の計画にあれば、その
    /// キーを使い回す (キーは作り直さない)。
    fn plan_elements(
        &self,
        source: SourceHash,
        analysis: &VocalAnalysis,
        handle: &SourceHandle,
        renderable: bool,
        marks_hash: Option<PitchMarksHash>,
        previous: &[PlanElement],
    ) -> Vec<PlanElement> {
        plan_segments(&analysis.phrases, handle.frames, handle.sample_rate)
            .into_iter()
            .map(|planned| match planned {
                PlannedSegment::Source(range) => PlanElement {
                    range,
                    kind: PlanKind::Source,
                },
                PlannedSegment::Render { phrase, range } => match marks_hash.filter(|_| renderable)
                {
                    Some(marks_hash) => {
                        let inputs = KeyInputs {
                            source,
                            analysis: analysis.frames,
                            pitch_marks: marks_hash,
                            sample_rate: handle.sample_rate,
                            method: self.renderer.method(),
                        };
                        let key = self
                            .reusable_key(previous, &phrase, range, inputs)
                            .unwrap_or_else(|| {
                                Arc::new(ElementKey::Phrase(new_render_key(
                                    inputs.source,
                                    inputs.analysis,
                                    inputs.pitch_marks,
                                    &phrase,
                                    range,
                                    inputs.sample_rate,
                                    inputs.method,
                                )))
                            });
                        PlanElement {
                            range,
                            kind: PlanKind::Render {
                                key,
                                phrase,
                                inputs,
                            },
                        }
                    }
                    None => PlanElement {
                        range,
                        kind: PlanKind::Unavailable,
                    },
                },
            })
            .collect()
    }

    /// 前の計画 `previous` に、`phrase` と同じ `Arc` のフレーズが、同じ範囲・同じ入力のキーでいれば、そのキー。
    fn reusable_key(
        &self,
        previous: &[PlanElement],
        phrase: &Arc<Phrase>,
        range: SourceRange,
        inputs: KeyInputs,
    ) -> Option<Arc<ElementKey>> {
        #[cfg(test)]
        if !self.reuse_keys {
            return None;
        }
        previous.iter().find_map(|element| match &element.kind {
            PlanKind::Render {
                key,
                phrase: before,
                inputs: before_inputs,
            } if element.range == range
                && *before_inputs == inputs
                && Arc::ptr_eq(before, phrase) =>
            {
                Some(Arc::clone(key))
            }
            _ => None,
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
                    SourceRange {
                        start: SourceFrame(0),
                        end: SourceFrame(handle.frames.0),
                    },
                    Arc::clone(&handle.view),
                ),
                version: PLACEHOLDER_VERSION,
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
                placeholder: true,
            })
            .collect()
    }

    /// 鳴らしている列 `elements` を、版 `version` の計画 `plan` と比べ、計画の要素がすべてそろった単位のうち、単位の中の
    /// どの要素の版も `version` より古い単位を、計画の要素に替える。
    fn switch_ready_units(
        &mut self,
        elements: &mut Vec<ColumnElement>,
        plan: &[PlanElement],
        version: u64,
        handle: &SourceHandle,
    ) {
        // 音源を参照する要素は、どこで分けても同じ音なので、計画の要素の境で分けて、その境も単位の境にできるようにする
        split_sources(elements, plan);
        let playing: Vec<SourceRange> = elements
            .iter()
            .map(|element| range_of(&element.segment))
            .collect();
        let planned: Vec<SourceRange> = plan.iter().map(|element| element.range).collect();
        let mut switched = Vec::with_capacity(elements.len());
        let (mut playing_from, mut plan_from) = (0, 0);
        for unit in switch_units(&playing, &planned) {
            let playing_to = playing_from
                + elements[playing_from..]
                    .iter()
                    .take_while(|element| range_of(&element.segment).end <= unit.end)
                    .count();
            let plan_to = plan_from
                + plan[plan_from..]
                    .iter()
                    .take_while(|element| element.range.end <= unit.end)
                    .count();
            let current = &elements[playing_from..playing_to];
            let replacement = if current
                .iter()
                .all(|element| element.replaceable_by(version))
            {
                self.realize_all(&plan[plan_from..plan_to], version, handle)
            } else {
                None
            };
            match replacement {
                Some(replacement) => switched.extend(replacement),
                None => switched.extend(current.iter().cloned()),
            }
            playing_from = playing_to;
            plan_from = plan_to;
        }
        switched.extend(elements[playing_from..].iter().cloned());
        *elements = coalesce_sources(switched);
    }

    /// 計画の要素 `plan` を、版 `version` の列の要素にする。 結果を待っている要素があれば `None`。
    fn realize_all(
        &mut self,
        plan: &[PlanElement],
        version: u64,
        handle: &SourceHandle,
    ) -> Option<Vec<ColumnElement>> {
        if plan.is_empty() {
            return None;
        }
        plan.iter()
            .map(|element| {
                let source = |placeholder| ColumnElement {
                    segment: source_segment(element.range, Arc::clone(&handle.view)),
                    version,
                    placeholder,
                };
                match &element.kind {
                    PlanKind::Source => Some(source(false)),
                    PlanKind::Unavailable => Some(source(true)),
                    PlanKind::Render { key, .. } => match self.lookup(key, handle) {
                        Lookup::Ready(view) => Some(ColumnElement {
                            segment: PlaybackSegment {
                                span: span_of(element.range),
                                content: SegmentContent::Rendered(view),
                            },
                            version,
                            placeholder: false,
                        }),
                        Lookup::Failed => Some(source(false)),
                        Lookup::Pending => None,
                    },
                }
            })
            .collect()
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
        self.renderer = Arc::clone(&renderers.voice);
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
    /// `RenderKey::new` を呼んだ数 (テストのときだけ。 計画は呼び出したスレッドで動く)。
    pub(crate) static RENDER_KEY_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 再生の計画のレンダリングのキーを作る。 作った数をテストのときだけ数える。
fn new_render_key(
    source: SourceHash,
    analysis: vox_model::AnalysisHash,
    pitch_marks: PitchMarksHash,
    phrase: &Phrase,
    range: SourceRange,
    sample_rate: u32,
    method: &'static str,
) -> RenderKey {
    #[cfg(test)]
    RENDER_KEY_BUILDS.with(|builds| builds.set(builds.get() + 1));
    RenderKey::new(
        source,
        analysis,
        pitch_marks,
        phrase,
        range,
        sample_rate,
        method,
    )
}

/// 範囲 `range` (元音源時刻。 vox-core の列はずれがないので、出力時刻と同じ値) の出力時刻の範囲。
fn span_of(range: SourceRange) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(range.start.0 as i64),
        len: FrameCount(range.end.0 - range.start.0),
    }
}

/// 要素 `segment` の出力時刻の範囲を、同じ値の `SourceRange` で返す (vox-core の列はずれがないので、元音源時刻と同じ値)。
pub(crate) fn range_of(segment: &PlaybackSegment) -> SourceRange {
    SourceRange {
        start: SourceFrame(segment.output_start()),
        end: SourceFrame(segment.output_end()),
    }
}

/// 音源の全体 `samples` の `range` を、ずれなしで参照する要素。
fn source_segment(range: SourceRange, samples: Arc<dyn SegmentSamples>) -> PlaybackSegment {
    PlaybackSegment {
        span: span_of(range),
        content: SegmentContent::Source {
            samples,
            source_start: range.start,
        },
    }
}

/// `elements` のうち音源を参照する要素を、`plan` の要素の境で分ける (版はそのまま)。
fn split_sources(elements: &mut Vec<ColumnElement>, plan: &[PlanElement]) {
    let mut split = Vec::with_capacity(elements.len());
    for element in elements.drain(..) {
        if !matches!(element.segment.content, SegmentContent::Source { .. }) {
            split.push(element);
            continue;
        }
        let range = range_of(&element.segment);
        let mut start = range.start;
        for boundary in plan.iter().map(|planned| planned.range.end) {
            if start < boundary && boundary < range.end {
                split.push(piece_of(&element, start, boundary));
                start = boundary;
            }
        }
        split.push(piece_of(&element, start, range.end));
    }
    *elements = split;
}

/// 音源を参照する要素 `element` の、`[start, end)` の部分。
fn piece_of(element: &ColumnElement, start: SourceFrame, end: SourceFrame) -> ColumnElement {
    let SegmentContent::Source {
        samples,
        source_start,
    } = &element.segment.content
    else {
        debug_assert!(false, "音源を参照する要素だけを渡す");
        return element.clone();
    };
    let head = start.0 - element.segment.output_start();
    ColumnElement {
        segment: PlaybackSegment {
            span: span_of(SourceRange { start, end }),
            content: SegmentContent::Source {
                samples: Arc::clone(samples),
                source_start: SourceFrame(source_start.0 + head),
            },
        },
        version: element.version,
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

/// 切り替えの単位: 鳴らしている列 `current` の要素の範囲と、ある版の計画 `planned` の要素の範囲の、両方で要素の境になる位置で
/// 区切った範囲を、順に返す。 どちらも、音源の全体を隙間も重なりもなく順に覆う前提。
fn switch_units(current: &[SourceRange], planned: &[SourceRange]) -> Vec<SourceRange> {
    let mut units = Vec::new();
    let (mut from_current, mut from_planned) = (0, 0);
    let Some(mut start) = current.first().map(|range| range.start) else {
        return units;
    };
    while from_current < current.len() && from_planned < planned.len() {
        let (current_end, planned_end) = (current[from_current].end, planned[from_planned].end);
        match current_end.cmp(&planned_end) {
            std::cmp::Ordering::Equal => {
                units.push(SourceRange {
                    start,
                    end: current_end,
                });
                start = current_end;
                from_current += 1;
                from_planned += 1;
            }
            std::cmp::Ordering::Less => from_current += 1,
            std::cmp::Ordering::Greater => from_planned += 1,
        }
    }
    units
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    fn spans(bounds: &[u64]) -> Vec<SourceRange> {
        bounds
            .windows(2)
            .map(|pair| span(pair[0], pair[1]))
            .collect()
    }

    #[test]
    fn units_are_the_elements_when_both_lists_have_the_same_boundaries() {
        let units = switch_units(&spans(&[0, 10, 20]), &spans(&[0, 10, 20]));

        assert_eq!(units, vec![span(0, 10), span(10, 20)]);
    }

    #[test]
    fn a_boundary_only_one_list_has_does_not_split_a_unit() {
        // 計画の境 10・20 は、列にはない
        assert_eq!(
            switch_units(&spans(&[0, 30]), &spans(&[0, 10, 20, 30])),
            vec![span(0, 30)]
        );
        // 列の境 10・20 は、計画にはない
        assert_eq!(
            switch_units(&spans(&[0, 10, 20, 30]), &spans(&[0, 30])),
            vec![span(0, 30)]
        );
    }

    #[test]
    fn an_element_that_shifted_joins_its_neighbours_into_one_unit() {
        // 境 10 は両方にあり、境 20・25 は片方にしかない。 20..25 をまたぐ範囲 10..40 が 1 つの単位になる
        let units = switch_units(&spans(&[0, 10, 20, 30, 40]), &spans(&[0, 10, 25, 40]));

        assert_eq!(units, vec![span(0, 10), span(10, 40)]);
    }

    #[test]
    fn units_follow_the_boundaries_both_lists_share() {
        let current = spans(&[0, 5, 12, 20, 30, 40]);
        let planned = spans(&[0, 5, 8, 12, 15, 30, 40]);

        let units = switch_units(&current, &planned);

        // 5・12・30・40 が両方にある (20 は列だけ、8・15 は計画だけ)
        assert_eq!(
            units,
            vec![span(0, 5), span(5, 12), span(12, 30), span(30, 40)]
        );
    }

    #[test]
    fn a_single_element_each_is_one_unit() {
        assert_eq!(
            switch_units(&spans(&[0, 48_000]), &spans(&[0, 48_000])),
            vec![span(0, 48_000)]
        );
    }

    #[test]
    fn no_elements_make_no_units() {
        assert!(switch_units(&[], &[]).is_empty());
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
        ColumnElement {
            segment,
            version: 1,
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
}
