//! 再生用スナップショットのトラックごとのセグメントの列の計画 (feature doc f048 の `### スナップショットの作り方`)。
//!
//! - 編集値を持つフレーズのないトラック (解析結果のないトラック、歌ってみたボーカル以外のトラックを含む) は、音源の全体を
//!   参照する 1 つの要素の列にする。
//! - 解析結果を持つ歌ってみたボーカルは `plan_segments` で計画し、レンダリングするフレーズの結果を、使用中の結果・
//!   LRU のキャッシュの順に引く。 なければ、ワーカープールにレンダリングのジョブを出す。
//! - レンダリング待ちのフレーズがあるトラックは、直前の列を使い続ける。 直前の列がなければ、待ちを音源を参照する要素に
//!   した列を使う。
//!
//! UI スレッドが行うのは、計画とキャッシュの参照とジョブの発行だけで、レンダリングはしない。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use vox_engine::{PlaybackSegment, SegmentContent, SegmentSamples, TrackPlayback};
use vox_model::{
    AnalysisFrames, AnalysisHash, FrameCount, Phrase, PitchMarks, PitchMarksHash, SourceFrame,
    SourceHash, SourceRange, Track, TrackRole,
};
use vox_render::{
    PlannedSegment, PsolaRenderer, RenderCache, RenderKey, RenderedSegment, SourceSamples,
    VoiceRenderer, plan_segments,
};

use crate::analysis_store::AnalysisStore;
use crate::pitch_mark_store::PitchMarkStore;
use crate::registry::SourceRegistry;
use crate::render_jobs::{RenderJobs, RenderRequest};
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

/// レンダリングするフレーズの引き当ての結果。
enum Resolved {
    /// 結果がある。
    Ready(Arc<RenderedView>),
    /// レンダリングの結果を待っている (ジョブは出してある)。
    Pending,
    /// 音源を参照する (解析のフレームの値かピッチマークがない、または、失敗した)。
    Source,
}

/// 列の計画と、レンダリング結果の置き場。
pub(crate) struct SegmentPlanner {
    /// 音源を参照するセグメントの台帳。
    source_segments: SourceSegments,
    /// レンダリング結果の LRU。
    render_cache: RenderCache,
    jobs: RenderJobs,
    renderer: Arc<dyn VoiceRenderer>,
    /// 今のドキュメントの版で失敗したジョブのキー。 版が変わったら空にする。
    failed: HashSet<RenderKey>,
    /// 使用中の結果。 今の列の `Rendered` の要素と、計画に使った結果。 キャッシュから外れた結果も、使っている間は
    /// ここにあり、出し直さない。
    in_use: HashMap<RenderKey, Arc<RenderedView>>,
    /// 受けたばかりの結果。 次の計画が使い、計画の終わりに捨てる (キャッシュに入らなかった大きい結果を、その計画が使えるように)。
    received: HashMap<RenderKey, Arc<RenderedSegment>>,
    /// 今の計画で引き当てた結果。
    touched: HashMap<RenderKey, Arc<RenderedView>>,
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
        }
    }

    // ---- 版の区切り ----

    /// ドキュメントの版が変わった: 失敗したジョブのキーを忘れる (版が変われば、同じキーのジョブをまた出してよい)。
    pub(crate) fn begin_version(&mut self) {
        self.failed.clear();
    }

    /// ドキュメントを差し替える (開く、新規プロジェクト、復旧): 差し替えの前に出したジョブの結果を捨て、
    /// `keep` に含まれないソースの結果とセグメントを取り除く。
    pub(crate) fn replace_document(&mut self, keep: &HashSet<SourceHash>) {
        self.jobs.new_epoch();
        self.failed.clear();
        self.in_use.clear();
        self.received.clear();
        self.source_segments.retain_sources(keep);
        self.render_cache.retain_sources(keep);
    }

    // ---- 計画 ----

    /// 1 つの計画の始め。
    pub(crate) fn begin_plan(&mut self) {
        self.touched.clear();
    }

    /// 計画の終わり。 使用中の結果を、今の列 `columns` の `Rendered` の要素と、この計画で引き当てた結果だけに絞る
    /// (列にない古い結果は、キャッシュに残っていれば使える)。
    pub(crate) fn finish_plan<'a>(
        &mut self,
        columns: impl IntoIterator<Item = &'a Arc<[PlaybackSegment]>>,
    ) {
        let in_columns: HashSet<*const ()> = columns
            .into_iter()
            .flat_map(|segments| segments.iter())
            .filter_map(|segment| match &segment.content {
                SegmentContent::Rendered(samples) => Some(Arc::as_ptr(samples).cast::<()>()),
                SegmentContent::Source(_) => None,
            })
            .collect();
        self.in_use
            .retain(|_, view| in_columns.contains(&Arc::as_ptr(view).cast::<()>()));
        for (key, view) in self.touched.drain() {
            self.in_use.insert(key, view);
        }
        self.received.clear();
    }

    /// トラック `track` の列を計画する。 `prior` は、同じソースの直前の列。 登録簿にソースがなければ `None`。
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
            return self.whole_source(track.source, registry, prior);
        };
        let handle = self.source_handle(track.source, registry)?;
        let frames = inputs.analysis.get(&analysis.frames);
        let marks = inputs.pitch_marks.get(&track.source, &analysis.frames);
        let mut elements: Vec<PlaybackSegment> = Vec::new();
        let mut waiting = false;
        for planned in plan_segments(&analysis.phrases, handle.frames, handle.sample_rate) {
            let (range, content) = match planned {
                PlannedSegment::Source(range) => {
                    (range, SegmentContent::Source(Arc::clone(&handle.view)))
                }
                PlannedSegment::Render { phrase, range } => {
                    let resolved = match (&frames, &marks) {
                        (Some(frames), Some((marks, marks_hash))) => self.resolve(
                            Inputs {
                                source: track.source,
                                analysis: analysis.frames,
                                frames,
                                marks,
                                marks_hash: *marks_hash,
                            },
                            &handle,
                            &phrase,
                            range,
                        ),
                        _ => Resolved::Source,
                    };
                    let content = match resolved {
                        Resolved::Ready(view) => SegmentContent::Rendered(view),
                        Resolved::Pending => {
                            waiting = true;
                            SegmentContent::Source(Arc::clone(&handle.view))
                        }
                        Resolved::Source => SegmentContent::Source(Arc::clone(&handle.view)),
                    };
                    (range, content)
                }
            };
            push_merging_sources(&mut elements, PlaybackSegment { range, content });
        }
        if waiting && let Some(prior) = prior {
            return Some(Arc::clone(prior));
        }
        Some(reuse_or_new(prior, elements))
    }

    /// 音源の全体を参照する 1 要素の列。 直前の列がすでにそうなら、それを使い回す。
    fn whole_source(
        &mut self,
        source: SourceHash,
        registry: &SourceRegistry,
        prior: Option<&Arc<[PlaybackSegment]>>,
    ) -> Option<Arc<[PlaybackSegment]>> {
        if let Some(prior) = prior
            && prior.len() == 1
            && matches!(prior[0].content, SegmentContent::Source(_))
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

    /// レンダリングするフレーズの結果を、使用中の結果、受けたばかりの結果、キャッシュ、失敗の集合の順に引く。
    /// どれにもなく、ジョブも動いていなければ、ジョブを出す。
    fn resolve(
        &mut self,
        inputs: Inputs,
        handle: &SourceHandle,
        phrase: &Arc<Phrase>,
        range: SourceRange,
    ) -> Resolved {
        let key = RenderKey::new(
            inputs.source,
            inputs.analysis,
            inputs.marks_hash,
            phrase,
            range,
            handle.sample_rate,
            self.renderer.method(),
        );
        // 使用中の結果は、包み直さずそのまま使う (`same_content` は `Arc` のポインタで判定する)
        if let Some(view) = self.in_use.get(&key) {
            let view = Arc::clone(view);
            // 鳴らし続けている結果は、キャッシュでも最近使ったものにする (外れていれば何も起きない)
            let _ = self.render_cache.get(&key);
            self.touched.insert(key, Arc::clone(&view));
            return Resolved::Ready(view);
        }
        // 同じ計画の中で、別のトラックが引いた結果も、包み直さずそのまま使う
        if let Some(view) = self.touched.get(&key) {
            return Resolved::Ready(Arc::clone(view));
        }

        let rendered = match self.received.get(&key) {
            Some(rendered) => Some(Arc::clone(rendered)),
            None => self.render_cache.get(&key),
        };
        if let Some(rendered) = rendered {
            let view = Arc::new(RenderedView::new(
                rendered,
                handle.channels,
                handle.sample_rate,
            ));
            self.touched.insert(key, Arc::clone(&view));
            return Resolved::Ready(view);
        }
        if self.failed.contains(&key) {
            return Resolved::Source;
        }
        if !self.jobs.is_in_flight(&key) {
            self.jobs.submit(RenderRequest {
                key,
                source: Arc::clone(&handle.data),
                phrase: Arc::clone(phrase),
                range,
                frames: Arc::clone(inputs.frames),
                pitch_marks: Arc::clone(inputs.marks),
            });
        }
        Resolved::Pending
    }

    // ---- ジョブの結果 ----

    /// 終わったジョブの結果をすべて受ける。 成功した結果はキャッシュと、次の計画のために取っておき、失敗は
    /// ログに残して失敗の集合に入れる (画面には何も出さない)。 1 つでも受けたら真。
    pub(crate) fn poll_renders(&mut self) -> bool {
        let mut received = false;
        while let Some(done) = self.jobs.try_recv() {
            received = true;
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

    /// 今のドキュメントの版で失敗したジョブの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn failed_count(&self) -> usize {
        self.failed.len()
    }

    /// レンダリングの手法を差し替える (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_renderer(&mut self, renderer: Arc<dyn VoiceRenderer>) {
        self.jobs.set_renderer(Arc::clone(&renderer));
        self.renderer = renderer;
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

/// `resolve` が使う、1 つのトラックの引き当てに共通の値。
struct Inputs<'a> {
    source: SourceHash,
    analysis: AnalysisHash,
    frames: &'a Arc<AnalysisFrames>,
    marks: &'a Arc<PitchMarks>,
    marks_hash: PitchMarksHash,
}

/// 直前の要素が音源を参照し、`next` も音源を参照して隙間なく続くなら、1 つにまとめる。 そうでなければ並べる。
fn push_merging_sources(elements: &mut Vec<PlaybackSegment>, next: PlaybackSegment) {
    if let (Some(last), SegmentContent::Source(_)) = (elements.last_mut(), &next.content)
        && matches!(last.content, SegmentContent::Source(_))
        && last.range.end == next.range.start
    {
        last.range.end = next.range.end;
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
            .all(|(before, after)| before.range == after.range && before.same_content(after))
    {
        return Arc::clone(prior);
    }
    Arc::from(elements)
}
