//! 書き出しの音を作る。 UI スレッドで書き出す内容 (`ExportContent`) を写し取り、別のスレッドで足りないレンダリングを
//! 作って、書き出し専用の列 (`ExportAudio`) にする。 列は、範囲を決めて `ExportMix` で少しずつ混ぜる。 混ぜる式と
//! リサンプルは、vox-engine の `ExportMixer` が持つ。
//!
//! 計画の要素とキーは、再生と同じ `track_plan` で作る。 再生の比較の設定と、待ちの間の置き場 (直前の音と、元の位置の
//! 音源) は使わない。 作れない要素があれば、元の音で代えずに失敗にする。

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, Sender};
use rayon::ThreadPool;
use vox_analysis::{AnalysisProgress, PITCH_MARK_METHOD_VERSION, estimate_pitch_marks};
use vox_engine::{
    CompareRoute, ExportBlock, ExportMixError, ExportMixer, PlaybackSegment, SegmentContent,
    SegmentSamples, TrackMix, TrackPlayback, track_end_frame,
};
use vox_io::PcmMap;
use vox_model::{
    AnalysisFrames, Document, FrameCount, FrameOffset, PitchMarks, PitchMarksHash, Seconds,
    SourceFrame, SourceHash, SourceRange, TimeMap, TimeMapInput, TimeMapParams, TrackFrame,
    TrackId, VocalAnalysis, resolve_time_map,
};
use vox_render::{RenderedSegment, Segment, SourceSamples};

use crate::analysis_store::AnalysisStore;
use crate::analyze_job::to_mono;
use crate::audible::audible_in;
use crate::logging::{inherit, log_panic, panic_message};
use crate::pitch_mark_store::PitchMarkStore;
use crate::plan_elements::{PlanElement, PlanKind};
use crate::playback::{Playback, seconds_to_frames};
use crate::registry::SourceRegistry;
use crate::render_jobs::{RenderRequest, run_render};
use crate::render_work::{ElementKey, Renderers};
use crate::segment_planner::{push_merging_sources, source_segment};
use crate::source_adapter::{PcmSource, RenderedView, SegmentView};
use crate::track_plan::{TrackPlanInput, plan_track_elements, planned_analysis};
use crate::worker_pool::WorkerPool;

/// 結果を待つ間に、中止を確かめる間隔。
const CANCEL_POLL: Duration = Duration::from_millis(10);

/// 進み具合のうち、ピッチマークを求める分の終わり。 残りがレンダリング。
const MARKS_SHARE: f64 = 0.2;

/// 音が出るトラック 1 つの、写し取った内容。
pub(crate) struct ContentTrack {
    id: TrackId,
    name: String,
    source: SourceHash,
    pcm: Arc<PcmMap>,
    /// レンダリングの計画に使う解析結果 (`planned_analysis`)。
    analysis: Option<VocalAnalysis>,
    frames: Option<Arc<AnalysisFrames>>,
    /// ピッチマーク。 写し取った時点でなければ、`ExportContent::plan` が求めて入れる。
    marks: Option<(Arc<PitchMarks>, PitchMarksHash)>,
    mix: TrackMix,
}

/// 音が出ないトラックの、曲の終わりを求めるための値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SilentTrack {
    pub frames: FrameCount,
    pub offset: FrameOffset,
    pub sample_rate: u32,
}

/// 書き出す内容。 写し取った後の編集・解析の反映・トラックの削除・プロジェクトの差し替えで変わらない。
pub struct ExportContent {
    /// 音が出るトラック (並びの順)。
    tracks: Vec<ContentTrack>,
    /// 音が出ないトラック (参照切れは含まない)。
    pub(crate) silent: Vec<SilentTrack>,
    /// すでにあるレンダリングの結果。 計画の後は、計画で使うものと、作ったもの。
    pub(crate) finished: HashMap<ElementKey, Arc<RenderedSegment>>,
    renderers: Renderers,
    pub(crate) pool: Arc<WorkerPool>,
}

/// 音が出るトラックのうち、参照切れのもの (並びの順)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingExportSources(pub Vec<TrackId>);

/// 書き出し専用の列を作れない理由。 `at` は曲の頭からの時刻。
#[derive(Debug, Clone, PartialEq)]
pub enum ExportAudioError {
    /// 編集があるのに、解析のフレームの値がない。
    MissingAnalysis {
        track: TrackId,
        name: String,
        at: Seconds,
    },
    /// 音を作れなかった。 同時に動かした複数のレンダリングが失敗したときは、先に終わったものを持つ (並びの順の
    /// 最初とは限らない)。
    RenderFailed {
        track: TrackId,
        name: String,
        at: Seconds,
    },
    Cancelled,
}

/// 書き出し専用の列。 音がすべてそろっている。
#[derive(Clone)]
pub struct ExportAudio {
    /// 音が出るトラックの列 (並びの順)。
    pub(crate) tracks: Arc<[TrackPlayback]>,
}

impl ContentTrack {
    /// トラックの出力時刻 `output` の、曲の頭からの時刻 (曲の頭より前は 0)。
    fn at(&self, output: TrackFrame) -> Seconds {
        let frame = output.0.saturating_add(self.mix.offset.0).max(0);
        Seconds(frame as f64 / f64::from(self.pcm.sample_rate()))
    }

    /// 計画の要素のうち、最初の `Fallback` の時刻。
    fn first_fallback(&self, plan: &[PlanElement]) -> Option<Seconds> {
        plan.iter()
            .find(|element| matches!(element.kind, PlanKind::Fallback { .. }))
            .map(|element| self.at(element.output.start))
    }

    fn missing_analysis(&self, at: Seconds) -> ExportAudioError {
        ExportAudioError::MissingAnalysis {
            track: self.id,
            name: self.name.clone(),
            at,
        }
    }

    /// 音を作れなかった。 理由 `reason` はログに残す (トラックの名前は書かない)。
    fn render_failed(&self, at: Seconds, reason: &str) -> ExportAudioError {
        tracing::warn!(error = %reason, "export render failed");
        ExportAudioError::RenderFailed {
            track: self.id,
            name: self.name.clone(),
            at,
        }
    }

    fn data(&self) -> Arc<dyn SourceSamples> {
        Arc::new(PcmSource(Arc::clone(&self.pcm)))
    }

    /// 版の計画の要素。 前の計画は渡さない。
    fn planned(
        &self,
        analysis: &VocalAnalysis,
        time_map: &Arc<TimeMap>,
        renderers: &Renderers,
    ) -> Vec<PlanElement> {
        plan_track_elements(&TrackPlanInput {
            source: self.source,
            analysis,
            source_frames: self.pcm.frames(),
            sample_rate: self.pcm.sample_rate(),
            frames: self.frames.as_deref(),
            marks_hash: self.marks.as_ref().map(|(_, hash)| *hash),
            time_map,
            renderers,
            previous: &[],
        })
    }

    /// 計画 `plan` (解析結果のないトラックは `None`) の要素の列。 レンダリングする要素の結果は `finished` から引く。
    fn column(
        &self,
        plan: Option<&[PlanElement]>,
        finished: &HashMap<ElementKey, Arc<RenderedSegment>>,
    ) -> Result<Arc<[PlaybackSegment]>, ExportAudioError> {
        let data = self.data();
        let (channels, sample_rate) = (data.channels(), data.sample_rate());
        let whole = SourceRange {
            start: SourceFrame(0),
            end: SourceFrame(data.frames().0),
        };
        let view: Arc<dyn SegmentSamples> =
            Arc::new(SegmentView::new(Arc::new(Segment::new(data, whole))));
        let Some(plan) = plan else {
            return Ok(TrackPlayback::whole_source(view));
        };
        let mut merged = Vec::with_capacity(plan.len());
        for element in plan {
            let rendered = match &element.kind {
                PlanKind::Source => None,
                PlanKind::Render { key, .. } => match finished.get(key.as_ref()) {
                    Some(rendered) => Some(Arc::clone(rendered)),
                    // `render_missing` がすべて作るので、ここには来ない
                    None => {
                        let at = self.at(element.output.start);
                        return Err(self.render_failed(at, "result not found"));
                    }
                },
                // `plan` が失敗にするので、ここには来ない
                PlanKind::Fallback { .. } => {
                    let at = self.at(element.output.start);
                    return Err(self.render_failed(at, "fallback element"));
                }
            };
            let segment = match rendered {
                Some(rendered) => PlaybackSegment {
                    span: element.output,
                    content: SegmentContent::Rendered(Arc::new(RenderedView::new(
                        rendered,
                        channels,
                        sample_rate,
                    ))),
                },
                None => source_segment(element.output, element.source.start, Arc::clone(&view)),
            };
            push_merging_sources(&mut merged, segment);
        }
        Ok(Arc::from(merged))
    }
}

/// 書き出すフレームの範囲。 `end` は曲の終わりのフレーム番号。 `range` の `None` は曲全体。 秒は始まりと終わりを別々に
/// 四捨五入し、曲の終わりで切る。 空なら `None`。
pub(crate) fn frames_in(
    range: Option<(Seconds, Seconds)>,
    end: u64,
    rate: u32,
) -> Option<Range<u64>> {
    let (from, to) = match range {
        Some((from, to)) => (
            seconds_to_frames(from, rate),
            seconds_to_frames(to, rate).min(end),
        ),
        None => (0, end),
    };
    (from < to).then_some(from..to)
}

/// 中止が求められていれば、`Cancelled`。
fn check_cancel(progress: &dyn AnalysisProgress) -> Result<(), ExportAudioError> {
    if progress.is_cancelled() {
        Err(ExportAudioError::Cancelled)
    } else {
        Ok(())
    }
}

impl ExportContent {
    /// 版 `document` から写し取る。 レンダリングの結果とレンダラーは、再生 `playback` のものを `Arc` で写し取る。
    pub(crate) fn capture(
        document: &Document,
        registry: &SourceRegistry,
        analysis: &AnalysisStore,
        pitch_marks: &PitchMarkStore,
        playback: &Playback,
        pool: Arc<WorkerPool>,
    ) -> Result<ExportContent, MissingExportSources> {
        let audible = audible_in(document.tracks());
        let mut tracks = Vec::new();
        let mut silent = Vec::new();
        let mut missing = Vec::new();
        for track in document.tracks() {
            let pcm = registry.pcm(&track.source);
            if !audible(track) {
                // 参照切れのトラックは、再生と同じく曲の終わりに数えない
                if let Some(pcm) = pcm {
                    silent.push(SilentTrack {
                        frames: pcm.frames(),
                        offset: track.offset,
                        sample_rate: pcm.sample_rate(),
                    });
                }
                continue;
            }
            let Some(pcm) = pcm else {
                missing.push(track.id);
                continue;
            };
            let planned = planned_analysis(track);
            tracks.push(ContentTrack {
                id: track.id,
                name: track.name.clone(),
                source: track.source,
                pcm,
                analysis: planned.cloned(),
                frames: planned.and_then(|planned| analysis.get(&planned.frames)),
                marks: planned.and_then(|planned| pitch_marks.get(&track.source, &planned.frames)),
                mix: TrackMix::new(
                    track.volume_db,
                    track.pan,
                    true,
                    track.fade_in,
                    track.fade_out,
                    track.offset,
                ),
            });
        }
        if !missing.is_empty() {
            return Err(MissingExportSources(missing));
        }
        let sources: HashSet<SourceHash> = tracks.iter().map(|track| track.source).collect();
        Ok(ExportContent {
            tracks,
            silent,
            finished: playback.finished_renders(&sources),
            renderers: playback.renderers(),
            pool,
        })
    }

    /// 音が出るトラックの数。
    pub fn audible_tracks(&self) -> usize {
        self.tracks.len()
    }

    /// 書き出しのレート `rate` での曲の終わり (音が出ないトラックも含む)。
    pub fn song_end(&self, rate: u32) -> u64 {
        let audible = self.tracks.iter().map(|track| {
            let pcm = &track.pcm;
            track_end_frame(pcm.frames(), track.mix.offset, pcm.sample_rate(), rate)
        });
        let silent = self
            .silent
            .iter()
            .map(|track| track_end_frame(track.frames, track.offset, track.sample_rate, rate));
        audible.chain(silent).max().unwrap_or(0)
    }

    /// 書き出すフレームの範囲。 `frames_in` の、曲の終わりを `song_end` にしたもの。
    pub fn frame_range(&self, range: Option<(Seconds, Seconds)>, rate: u32) -> Option<Range<u64>> {
        frames_in(range, self.song_end(rate), rate)
    }

    /// 音が出るトラックごとの計画の要素 (解析結果のないトラックは `None`)。 返す計画に `Fallback` の要素はない。
    ///
    /// ピッチマークがないために `Fallback` になるトラックは、ピッチマークを求めて計画し直す。 解析のフレームの値がなければ
    /// 失敗にする。 進み具合は 0.0 から `MARKS_SHARE` までを報告する。
    pub(crate) fn plan(
        &mut self,
        progress: &dyn AnalysisProgress,
    ) -> Result<Vec<Option<Vec<PlanElement>>>, ExportAudioError> {
        let mut plans = Vec::with_capacity(self.tracks.len());
        // ピッチマークを求めるトラックの番号、時間マップ、最初の `Fallback` の時刻
        let mut unmarked = Vec::new();
        for (index, track) in self.tracks.iter().enumerate() {
            check_cancel(progress)?;
            let Some(analysis) = &track.analysis else {
                plans.push(None);
                continue;
            };
            let time_map = Arc::new(resolve_time_map(&TimeMapInput {
                phrases: &analysis.phrases,
                frames: track.frames.as_deref(),
                source_len: track.pcm.frames(),
                sample_rate: track.pcm.sample_rate(),
                params: &TimeMapParams::default(),
            }));
            let plan = track.planned(analysis, &time_map, &self.renderers);
            if let Some(at) = track.first_fallback(&plan) {
                if track.frames.is_none() {
                    return Err(track.missing_analysis(at));
                }
                unmarked.push((index, time_map, at));
            }
            plans.push(Some(plan));
        }

        // 同じ (音源, 解析) の組は、1 回だけ求める
        let pairs = unmarked
            .iter()
            .filter_map(|(index, _, _)| {
                let track = &self.tracks[*index];
                let analysis = track.analysis.as_ref()?;
                Some((track.source, analysis.frames))
            })
            .collect::<HashSet<_>>()
            .len();
        let mut estimated = PitchMarkStore::default();
        let mut done = 0;
        for (index, time_map, at) in unmarked {
            check_cancel(progress)?;
            let track = &self.tracks[index];
            let (Some(analysis), Some(frames)) = (&track.analysis, &track.frames) else {
                continue;
            };
            if !estimated.contains(&track.source, &analysis.frames) {
                let report = |fraction: f64| {
                    // 割ってから掛ける。 掛けてから割ると、丸めで最後の報告が `MARKS_SHARE` を超え、次の報告で戻る
                    progress.report(MARKS_SHARE * ((f64::from(done) + fraction) / pairs as f64));
                };
                let Some(pool) = self.pool.get() else {
                    return Err(track.render_failed(at, "worker pool unavailable"));
                };
                let marks = match estimate_in_pool(&pool, &track.pcm, frames, progress, report) {
                    Ok(marks) => marks,
                    Err(MarkingError::Cancelled) => return Err(ExportAudioError::Cancelled),
                    Err(MarkingError::Failed(reason)) => {
                        return Err(track.render_failed(at, &reason));
                    }
                };
                let Some(marks) = PitchMarks::new(
                    track.source,
                    analysis.frames,
                    track.pcm.sample_rate(),
                    PITCH_MARK_METHOD_VERSION,
                    marks,
                ) else {
                    return Err(track.render_failed(at, "pitch marks are not strictly increasing"));
                };
                estimated.insert(marks);
                done += 1;
            }
            let marks = estimated.get(&track.source, &analysis.frames);
            self.tracks[index].marks = marks;
            let track = &self.tracks[index];
            if let Some(analysis) = &track.analysis {
                let plan = track.planned(analysis, &time_map, &self.renderers);
                if track.first_fallback(&plan).is_some() {
                    return Err(track.render_failed(at, "fallback element"));
                }
                plans[index] = Some(plan);
            }
        }
        Ok(plans)
    }

    /// 足りない音を作る。 UI スレッドとプールのスレッドの外で呼ぶ。 音がそろうか、失敗・中止まで戻らない。
    pub fn render(
        mut self,
        progress: &dyn AnalysisProgress,
    ) -> Result<ExportAudio, ExportAudioError> {
        progress.report(0.0);
        let plans = self.plan(progress)?;
        // 計画で使わない結果は、ここで手放す
        let used: HashSet<&ElementKey> = plans
            .iter()
            .flatten()
            .flatten()
            .filter_map(|element| match &element.kind {
                PlanKind::Render { key, .. } => Some(key.as_ref()),
                _ => None,
            })
            .collect();
        self.finished.retain(|key, _| used.contains(key));
        progress.report(MARKS_SHARE);
        self.render_missing(&plans, progress)?;

        let mut columns = Vec::with_capacity(self.tracks.len());
        for (version, (track, plan)) in (1..).zip(self.tracks.iter().zip(&plans)) {
            columns.push(TrackPlayback {
                track: track.id,
                segments: track.column(plan.as_deref(), &self.finished)?,
                input_version: version,
                mix: track.mix,
                uncorrected: None,
                compare: CompareRoute::Off,
            });
        }
        progress.report(1.0);
        Ok(ExportAudio {
            tracks: Arc::from(columns),
        })
    }

    /// 計画 `plans` の要素のうち、結果がないものをプールで作り、`finished` に入れる。 同じキーは 1 回だけ作る。
    ///
    /// 同時に出すのはプールのスレッドの半分までにして、残りを再生のジョブに空けておく。 中止と失敗では、動いている
    /// ジョブを待たずに戻る (後から届く結果は、受け手がないので捨てられる)。 同時に動いている複数が失敗するときは、
    /// 先に終わったものの失敗を返す。
    fn render_missing(
        &mut self,
        plans: &[Option<Vec<PlanElement>>],
        progress: &dyn AnalysisProgress,
    ) -> Result<(), ExportAudioError> {
        let mut queue = VecDeque::new();
        let mut queued: HashSet<&ElementKey> = HashSet::new();
        for (index, (track, plan)) in self.tracks.iter().zip(plans).enumerate() {
            let (Some(plan), Some(frames), Some((marks, _))) = (plan, &track.frames, &track.marks)
            else {
                continue;
            };
            let data = track.data();
            for element in plan {
                let PlanKind::Render { key, work, .. } = &element.kind else {
                    continue;
                };
                if self.finished.contains_key(key.as_ref()) || !queued.insert(key.as_ref()) {
                    continue;
                }
                let request = RenderRequest {
                    key: ElementKey::clone(key),
                    // 再生の版番号。 書き出しは使わない
                    version: 0,
                    source: Arc::clone(&data),
                    work: work.clone(),
                    range: element.source,
                    output: element.output,
                    frames: Arc::clone(frames),
                    pitch_marks: Arc::clone(marks),
                };
                queue.push_back((index, track.at(element.output.start), request));
            }
        }
        let Some((first, at, _)) = queue.front() else {
            return Ok(());
        };
        let Some(pool) = self.pool.get() else {
            return Err(self.tracks[*first].render_failed(*at, "worker pool unavailable"));
        };
        let limit = (pool.current_num_threads() / 2).max(1);
        let total: u64 = queue
            .iter()
            .map(|(_, _, request)| request.output.len.0)
            .sum();
        let (sender, receiver) = crossbeam_channel::unbounded();
        let mut running = 0;
        let mut made = 0;
        loop {
            while running < limit
                && let Some((index, at, request)) = queue.pop_front()
            {
                check_cancel(progress)?;
                let renderers = self.renderers.clone();
                let sender = sender.clone();
                let len = request.output.len.0;
                pool.spawn(inherit(move || {
                    let done = run_render(&renderers, request);
                    // 中止か失敗で受け手が先に戻っていたら、結果は要らない
                    let _ = sender.send((index, at, len, done));
                }));
                running += 1;
            }
            if running == 0 {
                return Ok(());
            }
            check_cancel(progress)?;
            // 送り手 (`sender`) を持っているので、失敗は時間切れだけ
            let Ok((index, at, len, done)) = receiver.recv_timeout(CANCEL_POLL) else {
                continue;
            };
            running -= 1;
            match done.result {
                Ok(rendered) => {
                    self.finished.insert(done.key, rendered);
                }
                Err(reason) => return Err(self.tracks[index].render_failed(at, &reason)),
            }
            made += len;
            progress.report(MARKS_SHARE + (1.0 - MARKS_SHARE) * (made as f64 / total as f64));
        }
    }
}

impl ExportAudio {
    /// `frames` (書き出しのレート `rate` のフレーム番号) を混ぜる。 何回でも作れて、同じ音になる。 `frames` を
    /// `ExportContent::frame_range` で求めるときは、ここと同じ `rate` を渡す。
    pub fn mix(&self, rate: u32, frames: Range<u64>) -> Result<ExportMix, ExportMixError> {
        Ok(ExportMix {
            mixer: ExportMixer::new(Arc::clone(&self.tracks), rate, frames)?,
            block: Vec::new(),
            logged: false,
        })
    }
}

/// `ExportMixer` を包み、有限でない値を 0 にしたことを、最初の 1 回だけログに残す。
pub struct ExportMix {
    mixer: ExportMixer,
    /// 返す区切りの中身。 `ExportMixer` の区切りを借りたままでは、0 にした数を読めないので、写して返す。
    block: Vec<f32>,
    logged: bool,
}

impl ExportMix {
    /// 次の区切り。 範囲の終わりまで作ったら `None`。
    pub fn next_block(&mut self) -> Result<Option<ExportBlock<'_>>, ExportMixError> {
        let skipped = match self.mixer.next_block()? {
            None => return Ok(None),
            Some(ExportBlock::Skipped) => true,
            Some(ExportBlock::Audio(audio)) => {
                self.block.clear();
                self.block.extend_from_slice(audio);
                false
            }
        };
        if !self.logged && self.mixer.non_finite_samples() > 0 {
            self.logged = true;
            tracing::warn!("export replaced non-finite samples with zero");
        }
        Ok(Some(if skipped {
            ExportBlock::Skipped
        } else {
            ExportBlock::Audio(&self.block)
        }))
    }

    /// (済んだフレーム数, 全体のフレーム数)。 範囲の前を捨てる分も数える。
    pub fn progress(&self) -> (u64, u64) {
        self.mixer.progress()
    }
}

/// プールの中のピッチマークの計算から、待っているスレッドに送るもの。
enum Marking {
    Progress(f64),
    Done(Result<Option<Vec<SourceFrame>>, String>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MarkingError {
    Cancelled,
    /// 計算が panic した。
    Failed(String),
}

/// プールの中で動く計算の進捗の口。 報告は待っているスレッドに送り、中止は旗で受ける。
struct PoolProgress {
    sender: Sender<Marking>,
    cancel: Arc<AtomicBool>,
}

impl AnalysisProgress for PoolProgress {
    fn report(&self, fraction: f64) {
        let _ = self.sender.send(Marking::Progress(fraction));
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// 音源 `pcm` のピッチマークをプールの中で求める。 待つ間は中止を確かめ、計算の進み具合を `report` に渡す。
fn estimate_in_pool(
    pool: &ThreadPool,
    pcm: &Arc<PcmMap>,
    frames: &Arc<AnalysisFrames>,
    progress: &dyn AnalysisProgress,
    report: impl Fn(f64),
) -> Result<Vec<SourceFrame>, MarkingError> {
    let (pcm, frames) = (Arc::clone(pcm), Arc::clone(frames));
    run_in_pool(pool, progress, report, move |inner| {
        let mono = to_mono(pcm.samples(), pcm.channels());
        estimate_pitch_marks(&mono, pcm.sample_rate(), &frames, inner)
    })
}

/// ピッチマークの計算 `compute` をプールの中で動かし、結果を待つ。 待つ間に中止が求められたら、計算の側にも伝えて、
/// 終わるのを待たずに戻る。 `compute` に渡す口の進み具合は `report` に渡す。 `compute` の `None` は中止。
pub(crate) fn run_in_pool(
    pool: &ThreadPool,
    progress: &dyn AnalysisProgress,
    report: impl Fn(f64),
    compute: impl FnOnce(&dyn AnalysisProgress) -> Option<Vec<SourceFrame>> + Send + 'static,
) -> Result<Vec<SourceFrame>, MarkingError> {
    let (sender, receiver) = crossbeam_channel::unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let inner = PoolProgress {
        sender,
        cancel: Arc::clone(&cancel),
    };
    pool.spawn(inherit(move || {
        let outcome = catch_unwind(AssertUnwindSafe(|| compute(&inner)));
        let result = outcome.map_err(|payload| {
            log_panic("pitch_marks", payload.as_ref());
            panic_message(payload.as_ref())
                .unwrap_or("panic")
                .to_owned()
        });
        let _ = inner.sender.send(Marking::Done(result));
    }));
    loop {
        if progress.is_cancelled() {
            cancel.store(true, Ordering::SeqCst);
            return Err(MarkingError::Cancelled);
        }
        match receiver.recv_timeout(CANCEL_POLL) {
            Ok(Marking::Progress(fraction)) => report(fraction),
            Ok(Marking::Done(Ok(Some(marks)))) => return Ok(marks),
            Ok(Marking::Done(Ok(None))) => return Err(MarkingError::Cancelled),
            Ok(Marking::Done(Err(reason))) => return Err(MarkingError::Failed(reason)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(MarkingError::Failed("pitch mark task ended".to_owned()));
            }
        }
    }
}
