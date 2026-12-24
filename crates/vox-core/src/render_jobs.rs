//! レンダリングのジョブ。 ワーカープールでレンダラー (`Renderers`) を動かし、結果をチャンネルで UI スレッドに返す。
//!
//! レンダリングはジョブの一覧 (`JobKind`) に入れず、ステータス表示に行を出さない。 失敗 (panic を含む) は結果の `Err` で
//! 返し、ログに残す。

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use vox_model::{AnalysisFrames, FrameCount, OutputSpan, PitchMarks, SourceHash, SourceRange};
use vox_render::{
    GapRenderInput, PhraseRenderInput, RenderedSegment, SourceKeyed, SourceSamples,
    TimeRenderInput, TimeRenderParams, VoiceRenderer,
};

use crate::logging::{inherit, log_panic, panic_message};
use crate::render_work::{ElementKey, ElementWork, Renderers};
use crate::worker_pool::WorkerPool;

/// レンダリングのジョブ 1 つの入力。
pub(crate) struct RenderRequest {
    pub key: ElementKey,
    /// このジョブを出したときの再生の版番号。 結果と一緒に返る。
    pub version: u64,
    pub source: Arc<dyn SourceSamples>,
    pub work: ElementWork,
    /// 要素の元音源の範囲。
    pub range: SourceRange,
    /// 要素の出力の位置。 結果のサンプルは `output.len × チャンネル数`。
    pub output: OutputSpan,
    pub frames: Arc<AnalysisFrames>,
    pub pitch_marks: Arc<PitchMarks>,
}

/// レンダリングのジョブ 1 つの結果。
pub(crate) struct RenderDone {
    pub key: ElementKey,
    /// このジョブを出したときの再生の版番号。
    pub version: u64,
    pub result: Result<Arc<RenderedSegment>, String>,
}

/// レンダリングのジョブの発行と、結果の受け取り。 UI スレッドが持つ。
pub(crate) struct RenderJobs {
    pool: Arc<WorkerPool>,
    renderers: Renderers,
    sender: Sender<(u64, RenderDone)>,
    receiver: Receiver<(u64, RenderDone)>,
    epoch: u64,
    /// 動いているジョブ。 キーごとに、レンダリングの範囲と、出したときの再生の版番号を持つ。
    in_flight: HashMap<ElementKey, (SourceRange, u64)>,
    started: u64,
    /// 今の世代の結果を `try_recv` で受けた回数 (テスト用)。
    received: u64,
}

impl RenderJobs {
    pub(crate) fn new(pool: Arc<WorkerPool>, renderer: Arc<dyn VoiceRenderer>) -> RenderJobs {
        let (sender, receiver) = crossbeam_channel::unbounded();
        RenderJobs {
            pool,
            renderers: Renderers {
                voice: renderer,
                ..Renderers::default()
            },
            sender,
            receiver,
            epoch: 0,
            in_flight: HashMap::new(),
            started: 0,
            received: 0,
        }
    }

    /// `request` のジョブをプールに出す。 同じキーのジョブが動いている間は、出さない。 プールを作れなければ、出さずに
    /// 失敗の結果を `try_recv` で受けられるようにする。
    pub(crate) fn submit(&mut self, request: RenderRequest) {
        if self.in_flight.contains_key(&request.key) {
            return;
        }
        self.in_flight
            .insert(request.key.clone(), (request.range, request.version));
        self.started += 1;
        let epoch = self.epoch;
        let sender = self.sender.clone();
        let Some(pool) = self.pool.get() else {
            tracing::error!("render job could not start: worker pool unavailable");
            let done = RenderDone {
                key: request.key,
                version: request.version,
                result: Err("ワーカープールを作れません".to_owned()),
            };
            let _ = sender.send((epoch, done));
            return;
        };
        let renderers = self.renderers.clone();
        pool.spawn(inherit(move || {
            let done = run_render(&renderers, request);
            // 受け手 (`RenderJobs`) が先に捨てられていたら、結果は要らない
            let _ = sender.send((epoch, done));
        }));
    }

    #[cfg(test)]
    pub(crate) fn is_in_flight(&self, key: &ElementKey) -> bool {
        self.in_flight.contains_key(key)
    }

    /// ソース `source` の動いているジョブの範囲のどれかが、`range` と重なるか。 端が接するだけ (一方の終わりが
    /// 他方の始まりと等しい) は重ならない。 別のソースのジョブとは、範囲が重なっても重ならない。
    pub(crate) fn overlaps_in_flight(&self, source: SourceHash, range: &SourceRange) -> bool {
        self.in_flight.iter().any(|(key, (running, _))| {
            key.source() == source && running.start < range.end && range.start < running.end
        })
    }

    /// 再生の版番号 `version` で出した、動いているジョブがあるか。
    pub(crate) fn has_version_in_flight(&self, version: u64) -> bool {
        self.in_flight
            .values()
            .any(|(_, job_version)| *job_version == version)
    }

    /// 今の世代の結果を 1 つ受ける。 古い世代の結果は捨てて次を見る。 受けたキーは `in_flight` から外す。
    pub(crate) fn try_recv(&mut self) -> Option<RenderDone> {
        while let Ok((epoch, done)) = self.receiver.try_recv() {
            if epoch != self.epoch {
                continue;
            }
            self.in_flight.remove(&done.key);
            self.received += 1;
            return Some(done);
        }
        None
    }

    /// 世代を進める。 出したジョブの結果は、以後 `try_recv` が返さず、同じキーのジョブをまた出せる。
    /// ドキュメントの差し替えで呼ぶ。
    pub(crate) fn new_epoch(&mut self) {
        self.epoch += 1;
        self.in_flight.clear();
    }

    /// 今までに出したジョブの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn started(&self) -> u64 {
        self.started
    }

    /// 今の世代の結果を受けた回数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn received(&self) -> u64 {
        self.received
    }

    /// ジョブを動かすワーカープールを替える (テスト用。 動いているジョブは、前のプールで動き続ける)。
    #[cfg(test)]
    pub(crate) fn set_pool(&mut self, pool: Arc<WorkerPool>) {
        self.pool = pool;
    }

    /// 今のレンダラー。
    pub(crate) fn renderers(&self) -> &Renderers {
        &self.renderers
    }

    /// 3 種のレンダラーを差し替える (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_renderers(&mut self, renderers: Renderers) {
        self.renderers = renderers;
    }

    /// フレーズのレンダリングの手法を差し替える (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_renderer(&mut self, renderer: Arc<dyn VoiceRenderer>) {
        self.renderers.voice = renderer;
    }
}

/// ワーカーのスレッドで 1 つのジョブを動かす。 panic は捕まえ、ログに残して失敗の結果にする。
pub(crate) fn run_render(renderers: &Renderers, request: RenderRequest) -> RenderDone {
    let RenderRequest {
        key,
        version,
        source,
        work,
        range,
        output,
        frames,
        pitch_marks,
    } = request;
    let channels = usize::from(source.channels());
    let outcome = catch_unwind(AssertUnwindSafe(|| match &work {
        ElementWork::Phrase { phrase, target } => renderers.voice.render(&PhraseRenderInput {
            source: source.as_ref(),
            phrase,
            range,
            target: *target,
            frames: &frames,
            pitch_marks: &pitch_marks,
        }),
        ElementWork::Time {
            phrases,
            targets,
            time_map,
        } => {
            let made = renderers.time.render(&TimeRenderInput {
                source: source.as_ref(),
                phrases,
                targets,
                time_map,
                output,
                range,
                frames: &frames,
                pitch_marks: &pitch_marks,
                params: &TimeRenderParams::default(),
            });
            RenderedSegment {
                range,
                samples: made.samples,
            }
        }
        ElementWork::Gap { material } => RenderedSegment {
            range,
            samples: (renderers.gap)(&GapRenderInput {
                source: source.as_ref(),
                region: range,
                material: *material,
                output_len: output.len.0,
                params: &TimeRenderParams::default(),
            }),
        },
    }));
    let result = match outcome {
        // 失敗の結果は、受けた側 (`SegmentPlanner::poll_renders`) がログに残す
        Ok(rendered) => {
            check_rendered(&rendered, range, output.len, channels).map(|()| Arc::new(rendered))
        }
        Err(payload) => {
            log_panic("render", payload.as_ref());
            Err(panic_message(payload.as_ref())
                .unwrap_or("panic")
                .to_owned())
        }
    };
    RenderDone {
        key,
        version,
        result,
    }
}

/// 結果の範囲が要求した範囲で、サンプルの数が `出力のフレーム数 × チャンネル数` と等しいか。 合わなければ、読む側
/// (`fill`・`frame_at`) が足りない部分を無音にしてしまうので、結果として使わない。
fn check_rendered(
    rendered: &RenderedSegment,
    range: SourceRange,
    output_len: FrameCount,
    channels: usize,
) -> Result<(), String> {
    if rendered.range != range {
        return Err(format!(
            "レンダリング結果の範囲 {:?} が要求した範囲 {range:?} と違います",
            rendered.range
        ));
    }
    let frames = usize::try_from(output_len.0).unwrap_or(usize::MAX);
    let expected = frames.saturating_mul(channels);
    if rendered.samples.len() != expected {
        return Err(format!(
            "レンダリング結果のサンプル数 {} が要求した {expected} と違います",
            rendered.samples.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use vox_model::{
        AnalysisHash, Cents, CurveOverride, CurveSpan, FrameClass, FrameCount, Layered, Note,
        NoteId, OutputSpan, Phrase, PitchMarksHash, SourceFrame, SourceHash, TimeMap, TimeMapInput,
        TimeMapParams, TimingLayers, TrackFrame, resolve_time_map,
    };
    use vox_render::{
        GapKey, GapRenderInput, PhraseRenderInput, PsolaRenderer, PsolaTimeRenderer, RenderKey,
        TimeRenderInput, TimeRenderKey, TimeRenderParams, TimeRenderedSegment, TimeVoiceRenderer,
        render_gap,
    };
    use vox_testkit::formant_voice;

    use super::*;

    const WAIT_LIMIT: Duration = Duration::from_secs(10);

    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    fn note(start: u64, end: u64) -> Note {
        let layered = |base| Layered {
            base,
            auto: None,
            manual: None,
        };
        Note {
            id: NoteId(1),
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
                base: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(end - start),
                },
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    fn phrase(note: Note) -> Arc<Phrase> {
        Arc::new(Phrase::new(vec![note]).expect("1 音符"))
    }

    fn make_key(phrase: &Phrase, range: SourceRange, method: &'static str) -> RenderKey {
        RenderKey::new(
            SourceHash([1; 32]),
            AnalysisHash([2; 32]),
            PitchMarksHash([3; 32]),
            phrase,
            range,
            48_000,
            method,
        )
    }

    struct VecSource {
        samples: Vec<f32>,
    }

    // SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す。
    // チャンネル数が 1 で、`frames()` が `Vec` の長さなので、長さは `frames() × channels()` になる。
    unsafe impl SourceSamples for VecSource {
        fn interleaved(&self) -> &[f32] {
            &self.samples
        }
        fn channels(&self) -> u16 {
            1
        }
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn frames(&self) -> FrameCount {
            FrameCount(self.samples.len() as u64)
        }
    }

    fn tiny_frames(rate: u32) -> Arc<AnalysisFrames> {
        Arc::new(
            AnalysisFrames::new(
                rate,
                240,
                1,
                vec![None],
                vec![None],
                vec![0.0],
                vec![-60.0],
                vec![FrameClass::Silence],
            )
            .expect("1 フレーム"),
        )
    }

    fn empty_marks() -> Arc<PitchMarks> {
        Arc::new(
            PitchMarks::new(
                SourceHash([1; 32]),
                AnalysisHash([2; 32]),
                48_000,
                1,
                Vec::new(),
            )
            .expect("空のマーク"),
        )
    }

    /// 4 フレームの入力。 `range` を変えると別のキーになる。
    fn request_with(samples: Vec<f32>, range: SourceRange) -> RenderRequest {
        let phrase = phrase(note(range.start.0, range.end.0));
        RenderRequest {
            key: ElementKey::Phrase(make_key(&phrase, range, "probe-1")),
            version: 1,
            source: Arc::new(VecSource { samples }),
            work: ElementWork::Phrase {
                phrase,
                target: range,
            },
            range,
            output: output_at(range.start.0, range.end.0 - range.start.0),
            frames: tiny_frames(48_000),
            pitch_marks: empty_marks(),
        }
    }

    fn request(samples: &[f32]) -> RenderRequest {
        request_with(samples.to_vec(), span(0, samples.len() as u64))
    }

    /// テスト用の `VoiceRenderer`。 入力のサンプルに 2.0 を掛ける。 `panics` なら panic する。 `gate` があれば、
    /// 受け取るまで (最大 `WAIT_LIMIT`) 待つ。 呼ばれたスレッドの名前を記録する。
    struct ProbeRenderer {
        panics: bool,
        gate: Option<Receiver<()>>,
        thread_names: Mutex<Vec<Option<String>>>,
    }

    impl ProbeRenderer {
        fn doubling() -> Arc<ProbeRenderer> {
            Arc::new(ProbeRenderer {
                panics: false,
                gate: None,
                thread_names: Mutex::new(Vec::new()),
            })
        }

        fn panicking() -> Arc<ProbeRenderer> {
            Arc::new(ProbeRenderer {
                panics: true,
                gate: None,
                thread_names: Mutex::new(Vec::new()),
            })
        }

        fn gated() -> (Arc<ProbeRenderer>, Sender<()>) {
            let (sender, receiver) = crossbeam_channel::unbounded();
            let renderer = Arc::new(ProbeRenderer {
                panics: false,
                gate: Some(receiver),
                thread_names: Mutex::new(Vec::new()),
            });
            (renderer, sender)
        }

        fn thread_names(&self) -> Vec<Option<String>> {
            self.thread_names.lock().expect("ロック").clone()
        }
    }

    impl VoiceRenderer for ProbeRenderer {
        fn method(&self) -> &'static str {
            "probe-1"
        }

        fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
            self.thread_names
                .lock()
                .expect("ロック")
                .push(std::thread::current().name().map(str::to_owned));
            if let Some(gate) = &self.gate {
                let _ = gate.recv_timeout(WAIT_LIMIT);
            }
            assert!(!self.panics, "レンダラーの panic (テスト)");
            let samples = input.source.interleaved();
            RenderedSegment {
                range: input.range,
                samples: samples.iter().map(|sample| sample * 2.0).collect(),
            }
        }
    }

    /// 結果を受けるまで待つ。 `WAIT_LIMIT` を過ぎたら `None`。
    fn wait_done(jobs: &mut RenderJobs) -> Option<RenderDone> {
        let deadline = Instant::now() + WAIT_LIMIT;
        while Instant::now() < deadline {
            if let Some(done) = jobs.try_recv() {
                return Some(done);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    #[test]
    fn a_result_comes_back_through_the_channel() {
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), ProbeRenderer::doubling());
        let request = request(&[0.5, -0.25, 1.0, 0.0]);
        let key = request.key.clone();

        jobs.submit(request);
        assert!(jobs.is_in_flight(&key));
        let done = wait_done(&mut jobs);

        assert!(done.is_some(), "結果が返らない");
        let done = done.expect("結果");
        assert!(done.key == key);
        let rendered = done.result.expect("成功");
        assert_eq!(rendered.samples, vec![1.0, -0.5, 2.0, 0.0]);
        assert_eq!(rendered.range, span(0, 4));
        assert!(!jobs.is_in_flight(&key));
    }

    #[test]
    fn the_same_key_is_not_submitted_twice_while_in_flight() {
        let (renderer, gate) = ProbeRenderer::gated();
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), renderer);
        let samples = [0.5, -0.25, 1.0, 0.0];

        jobs.submit(request(&samples));
        jobs.submit(request(&samples));
        assert_eq!(jobs.started(), 1);

        gate.send(()).expect("ゲートを開ける");
        let first = wait_done(&mut jobs);
        assert!(first.is_some(), "結果が返らない");
        assert!(!jobs.is_in_flight(&first.expect("結果").key));

        gate.send(()).expect("ゲートを開ける");
        jobs.submit(request(&samples));
        assert_eq!(jobs.started(), 2);
        let second = wait_done(&mut jobs);
        assert!(second.is_some(), "2 回目の結果が返らない");
        // 同じキーの結果は 1 件ずつしか返らない
        assert!(jobs.try_recv().is_none());
    }

    #[test]
    fn a_panic_becomes_a_failed_result() {
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), ProbeRenderer::panicking());

        jobs.submit(request(&[0.5, -0.25, 1.0, 0.0]));
        let done = wait_done(&mut jobs);

        assert!(done.is_some(), "結果が返らない");
        let message = done.expect("結果").result.err();
        assert_eq!(message.as_deref(), Some("レンダラーの panic (テスト)"));
        // プールは動き続け、次のジョブも受けられる
        jobs.set_renderer(ProbeRenderer::doubling());
        jobs.submit(request_with(vec![1.0, 2.0], span(0, 2)));
        let next = wait_done(&mut jobs);
        assert!(next.is_some(), "panic の後のジョブの結果が返らない");
        assert_eq!(
            next.expect("結果").result.expect("成功").samples,
            vec![2.0, 4.0]
        );
    }

    #[test]
    fn results_from_an_older_epoch_are_dropped() {
        // スレッド 1 本のプールは、出した順に動かす。 古い版の結果が先に届き、次の版の結果が後に届く
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), ProbeRenderer::doubling());
        let old = request_with(vec![1.0, 1.0], span(0, 2));
        let old_key = old.key.clone();
        jobs.submit(old);
        jobs.new_epoch();
        assert!(!jobs.is_in_flight(&old_key));
        let current = request_with(vec![3.0, 3.0, 3.0], span(0, 3));
        let current_key = current.key.clone();
        jobs.submit(current);

        let done = wait_done(&mut jobs);

        assert!(done.is_some(), "結果が返らない");
        let done = done.expect("結果");
        assert!(done.key == current_key);
        assert_eq!(done.result.expect("成功").samples, vec![6.0, 6.0, 6.0]);
        assert!(jobs.try_recv().is_none());
        assert_eq!(jobs.started(), 2);
    }

    #[test]
    fn a_new_epoch_allows_the_same_key_again() {
        let (renderer, gate) = ProbeRenderer::gated();
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), renderer);
        let samples = [1.0, 1.0];

        jobs.submit(request(&samples));
        jobs.new_epoch();
        jobs.submit(request(&samples));

        assert_eq!(jobs.started(), 2);
        gate.send(()).expect("ゲートを開ける");
        gate.send(()).expect("ゲートを開ける");
        assert!(wait_done(&mut jobs).is_some(), "結果が返らない");
        assert!(jobs.try_recv().is_none());
    }

    #[test]
    fn a_job_overlaps_a_range_that_shares_a_frame_but_not_one_that_only_touches() {
        let (renderer, gate) = ProbeRenderer::gated();
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), renderer);
        assert!(
            !jobs.overlaps_in_flight(SourceHash([1; 32]), &span(10, 20)),
            "ジョブがない"
        );

        jobs.submit(request_with(vec![0.5; 10], span(10, 20)));

        // 重なる: 一方の端が内側、両端が内側、包む、同じ
        assert!(
            jobs.overlaps_in_flight(SourceHash([1; 32]), &span(15, 25)),
            "後ろにはみ出す"
        );
        assert!(
            jobs.overlaps_in_flight(SourceHash([1; 32]), &span(5, 11)),
            "1 フレームだけ重なる (前)"
        );
        assert!(
            jobs.overlaps_in_flight(SourceHash([1; 32]), &span(19, 30)),
            "1 フレームだけ重なる (後)"
        );
        assert!(
            jobs.overlaps_in_flight(SourceHash([1; 32]), &span(12, 14)),
            "内側"
        );
        assert!(
            jobs.overlaps_in_flight(SourceHash([1; 32]), &span(5, 25)),
            "包む"
        );
        assert!(
            jobs.overlaps_in_flight(SourceHash([1; 32]), &span(10, 20)),
            "同じ"
        );
        // 重ならない: 端が接するだけ、離れている
        assert!(
            !jobs.overlaps_in_flight(SourceHash([1; 32]), &span(0, 10)),
            "前に接する"
        );
        assert!(
            !jobs.overlaps_in_flight(SourceHash([1; 32]), &span(20, 30)),
            "後ろに接する"
        );
        assert!(
            !jobs.overlaps_in_flight(SourceHash([1; 32]), &span(0, 5)),
            "前に離れている"
        );
        assert!(
            !jobs.overlaps_in_flight(SourceHash([1; 32]), &span(25, 30)),
            "後ろに離れている"
        );

        // 別のソースのジョブとは、範囲が重なっても重ならない
        assert!(!jobs.overlaps_in_flight(SourceHash([9; 32]), &span(10, 20)));

        // 終わったジョブは、動いていないので重ならない
        gate.send(()).expect("ゲートを開ける");
        assert!(wait_done(&mut jobs).is_some(), "結果が返らない");
        assert!(!jobs.overlaps_in_flight(SourceHash([1; 32]), &span(10, 20)));
    }

    #[test]
    fn the_version_of_a_job_comes_back_with_its_result() {
        let (renderer, gate) = ProbeRenderer::gated();
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), renderer);
        let mut job = request_with(vec![0.5; 4], span(0, 4));
        job.version = 7;

        jobs.submit(job);
        assert!(jobs.has_version_in_flight(7));
        assert!(!jobs.has_version_in_flight(6));
        gate.send(()).expect("ゲートを開ける");
        let done = wait_done(&mut jobs);

        assert!(done.is_some(), "結果が返らない");
        assert_eq!(done.expect("結果").version, 7);
        assert!(!jobs.has_version_in_flight(7));
    }

    #[test]
    fn s4_rendering_runs_on_the_worker_pool_threads() {
        let renderer = ProbeRenderer::doubling();
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(2), renderer.clone());

        jobs.submit(request(&[0.5, -0.25, 1.0, 0.0]));
        assert!(wait_done(&mut jobs).is_some(), "結果が返らない");

        let names = renderer.thread_names();
        assert_eq!(names.len(), 1);
        let name = names[0].clone().expect("プールのスレッドには名前がある");
        assert!(name.starts_with("analysis-pool-"), "{name}");
        let current = std::thread::current();
        assert!(Some(name.as_str()) != current.name());
    }

    const RATE: u32 = 48_000;
    const HOP: usize = 240;
    const TOTAL: usize = 9_600;

    /// 全フレームが有声で、母音のピッチマークがあるフレーズの入力。 中心音高を 200 セント上げる。
    fn psola_request() -> RenderRequest {
        let vowel = formant_voice(RATE, TOTAL, |_| 5_700.0, |_| 1.0);
        let class = vec![FrameClass::Voiced; TOTAL / HOP];
        let frames = AnalysisFrames::new(
            RATE,
            HOP as u32,
            1,
            vec![Some(Cents(5_700.0)); class.len()],
            vec![Some(Cents(0.0)); class.len()],
            vec![0.5; class.len()],
            vec![-20.0; class.len()],
            class,
        )
        .expect("解析のフレームの値");
        let marks = PitchMarks::new(
            SourceHash([1; 32]),
            AnalysisHash([2; 32]),
            RATE,
            1,
            vowel
                .cycle_starts
                .iter()
                .map(|start| SourceFrame(*start as u64))
                .collect(),
        )
        .expect("狭義に増えるマーク");
        let mut raised = note(2_400, 7_200);
        raised.center.manual = Some(Cents(5_900.0));
        let phrase = phrase(raised);
        let range = span(0, TOTAL as u64);
        RenderRequest {
            key: ElementKey::Phrase(make_key(&phrase, range, "psola-1")),
            version: 1,
            source: Arc::new(VecSource {
                samples: vowel.samples,
            }),
            work: ElementWork::Phrase {
                phrase,
                target: range,
            },
            range,
            output: output_at(0, TOTAL as u64),
            frames: Arc::new(frames),
            pitch_marks: Arc::new(marks),
        }
    }

    fn bits(rendered: &RenderedSegment) -> Vec<u32> {
        rendered
            .samples
            .iter()
            .map(|sample| sample.to_bits())
            .collect()
    }

    /// プールのスレッドの数が `threads` のとき、同じ入力を 2 回出して得た結果。
    fn render_twice_on(threads: usize) -> Vec<Arc<RenderedSegment>> {
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(threads), Arc::new(PsolaRenderer));
        let mut results = Vec::new();
        for _ in 0..2 {
            jobs.submit(psola_request());
            let done = wait_done(&mut jobs);
            assert!(done.is_some(), "結果が返らない");
            results.push(done.expect("結果").result.expect("成功"));
        }
        results
    }

    #[test]
    fn s13_rendering_is_the_same_for_one_and_many_threads() {
        let mut all = render_twice_on(1);
        all.extend(render_twice_on(4));

        assert_eq!(all.len(), 4);
        let first = bits(&all[0]);
        assert_eq!(first.len(), TOTAL);
        // 4 つの結果がビット単位で同じ
        for rendered in &all[1..] {
            assert_eq!(bits(rendered), first);
        }
        // レンダリングが実際に音を変えている (母音の中)
        let vowel = formant_voice(RATE, TOTAL, |_| 5_700.0, |_| 1.0);
        let differing = vowel
            .samples
            .iter()
            .zip(&all[0].samples)
            .filter(|(source, rendered)| source.to_bits() != rendered.to_bits())
            .count();
        assert!(differing > 1_000, "{differing}");
    }

    // ---- 3 種の要素 ----

    fn output_at(start: u64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start as i64),
            len: FrameCount(len),
        }
    }

    /// `phrases` のとおりの、長さ `source_len` の音源の時間マップ。
    fn time_map_of(phrases: &[Arc<Phrase>], frames: &AnalysisFrames, source_len: u64) -> TimeMap {
        resolve_time_map(&TimeMapInput {
            phrases,
            frames: Some(frames),
            source_len: FrameCount(source_len),
            sample_rate: RATE,
            params: &TimeMapParams::default(),
        })
    }

    /// `request` を時間を変えるフレーズの要素にする (`range` と `output` は要素の範囲)。
    fn into_time_request(
        mut request: RenderRequest,
        phrases: Vec<Arc<Phrase>>,
        range: SourceRange,
        output: OutputSpan,
    ) -> RenderRequest {
        let source_len = request.source.frames().0;
        let time_map = Arc::new(time_map_of(&phrases, &request.frames, source_len));
        let targets = vec![range; phrases.len()];
        request.key = ElementKey::Time(TimeRenderKey::new(
            SourceHash([1; 32]),
            AnalysisHash([2; 32]),
            PitchMarksHash([3; 32]),
            &phrases,
            &targets,
            range,
            output,
            &time_map,
            &TimeRenderParams::default(),
            RATE,
            "time-probe-1",
        ));
        request.work = ElementWork::Time {
            phrases,
            targets,
            time_map,
        };
        request.range = range;
        request.output = output;
        request
    }

    /// `request` を間の要素にする (`range` は間の元音源の範囲)。
    fn into_gap_request(
        mut request: RenderRequest,
        range: SourceRange,
        material: Option<SourceRange>,
        output: OutputSpan,
    ) -> RenderRequest {
        request.key = ElementKey::Gap(GapKey::new(
            SourceHash([1; 32]),
            request.source.frames(),
            range,
            material,
            output.len.0,
            &TimeRenderParams::default(),
            RATE,
            "gap-probe-1",
        ));
        request.work = ElementWork::Gap { material };
        request.range = range;
        request.output = output;
        request
    }

    /// 決まった数のサンプルを返す、時間を変えるレンダラー。
    struct FixedLength(usize);

    impl TimeVoiceRenderer for FixedLength {
        fn method(&self) -> &'static str {
            "fixed-1"
        }

        fn render(&self, input: &TimeRenderInput<'_>) -> TimeRenderedSegment {
            TimeRenderedSegment {
                output: input.output,
                samples: vec![0.25; self.0],
            }
        }
    }

    /// 時間と間のレンダラーが、どちらも `samples` 個のサンプルを返すレンダラーの組。
    fn fixed_renderers(samples: usize) -> Renderers {
        Renderers {
            time: Arc::new(FixedLength(samples)),
            gap: Arc::new(move |_: &GapRenderInput<'_>| vec![0.25; samples]),
            ..Renderers::default()
        }
    }

    fn submit_and_wait(jobs: &mut RenderJobs, request: RenderRequest) -> RenderDone {
        jobs.submit(request);
        let done = wait_done(jobs);
        assert!(done.is_some(), "結果が返らない");
        done.expect("結果")
    }

    /// `request` を出し、同じ音源の範囲と重なるジョブとして数えられることを確かめてから、成功した結果を返す。
    fn result_of(jobs: &mut RenderJobs, request: RenderRequest) -> Arc<RenderedSegment> {
        let range = request.range;
        jobs.submit(request);
        assert!(jobs.overlaps_in_flight(SourceHash([1; 32]), &range));
        assert!(!jobs.overlaps_in_flight(SourceHash([9; 32]), &range));
        let done = wait_done(jobs);
        assert!(done.is_some(), "結果が返らない");
        let result = done.expect("結果").result;
        assert_eq!(result.as_ref().err(), None, "成功する");
        result.expect("成功")
    }

    fn sample_bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    #[test]
    fn each_kind_of_work_matches_a_direct_call() {
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), Arc::new(PsolaRenderer));

        // フレーズ: 書き出す範囲と、目標のカーブを求める範囲を分ける。 描いた区間の端のつなぎは範囲の内側の
        // フレームだけに入るので、目標の範囲が違うと音が変わる
        let mut request = psola_request();
        let mut drawn = note(2_400, 7_200);
        let points = CurveSpan::new(vec![
            (SourceFrame(2_640), Cents(200.0)),
            (SourceFrame(4_800), Cents(200.0)),
        ])
        .expect("2 点の区間");
        drawn.curve_override =
            Some(CurveOverride::new(vec![points], span(2_400, 7_200)).expect("音符の中"));
        let drawn = phrase(drawn);
        let (range, target) = (span(2_400, 7_440), span(0, TOTAL as u64));
        let direct_toward = |target| {
            PsolaRenderer.render(&PhraseRenderInput {
                source: request.source.as_ref(),
                phrase: &drawn,
                range,
                target,
                frames: &request.frames,
                pitch_marks: &request.pitch_marks,
            })
        };
        let (direct, own) = (direct_toward(target), direct_toward(range));
        assert!(sample_bits(&direct.samples) != sample_bits(&own.samples));
        request.key = ElementKey::Phrase(make_key(&drawn, range, "psola-1"));
        request.work = ElementWork::Phrase {
            phrase: Arc::clone(&drawn),
            target,
        };
        request.range = range;
        request.output = output_at(2_400, 5_040);
        let made = result_of(&mut jobs, request);
        assert_eq!(made.range, range);
        assert!(sample_bits(&made.samples) == sample_bits(&direct.samples));

        // 時間を変えるフレーズ: 後ろへ動かして短くした音符
        let mut moved = note(2_400, 7_200);
        moved.center.manual = Some(Cents(5_900.0));
        moved.timing.manual = Some(output_at(2_880, 4_320));
        let phrases = vec![phrase(moved)];
        let (range, output) = (span(1_200, 8_400), output_at(1_440, 7_200 - 480));
        let request = into_time_request(psola_request(), phrases.clone(), range, output);
        let time_map = time_map_of(&phrases, &request.frames, TOTAL as u64);
        let direct = PsolaTimeRenderer.render(&TimeRenderInput {
            source: request.source.as_ref(),
            phrases: &phrases,
            targets: &[range],
            time_map: &time_map,
            output,
            range,
            frames: &request.frames,
            pitch_marks: &request.pitch_marks,
            params: &TimeRenderParams::default(),
        });
        let made = result_of(&mut jobs, request);
        assert_eq!(made.range, range);
        assert_eq!(made.samples.len(), 6_720);
        assert!(sample_bits(&made.samples) == sample_bits(&direct.samples));

        // 間: 延ばす。 素材の範囲も渡る
        let (region, material) = (span(7_200, 7_680), Some(span(4_800, 8_400)));
        let request = into_gap_request(psola_request(), region, material, output_at(7_200, 4_800));
        let direct = render_gap(&GapRenderInput {
            source: request.source.as_ref(),
            region,
            material,
            output_len: 4_800,
            params: &TimeRenderParams::default(),
        });
        let made = result_of(&mut jobs, request);
        assert_eq!(made.range, region);
        assert_eq!(made.samples.len(), 4_800);
        assert!(sample_bits(&made.samples) == sample_bits(&direct));
    }

    #[test]
    fn a_time_or_gap_result_of_the_wrong_length_is_a_failure() {
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), ProbeRenderer::doubling());
        // モノラルで、出力は 6 フレーム
        let (range, output) = (span(0, 4), output_at(0, 6));
        for samples in [6, 5, 7] {
            jobs.set_renderers(fixed_renderers(samples));
            let phrases = vec![phrase(note(0, 4))];
            let time = into_time_request(request(&[0.0; 4]), phrases, range, output);
            let gap = into_gap_request(request(&[0.0; 4]), range, None, output);
            for made in [time, gap] {
                let result = submit_and_wait(&mut jobs, made).result;
                if samples == 6 {
                    assert_eq!(result.as_ref().err(), None, "出力の長さと同じ結果は成功");
                    let rendered = result.expect("成功");
                    assert_eq!(rendered.samples, vec![0.25; 6]);
                    assert_eq!(rendered.range, range);
                } else {
                    assert_eq!(
                        result.err(),
                        Some(format!(
                            "レンダリング結果のサンプル数 {samples} が要求した 6 と違います"
                        ))
                    );
                }
            }
        }
    }

    /// 2 チャンネルの音源。
    struct StereoSource {
        samples: Vec<f32>,
    }

    // SAFETY: `&self` からは `Vec` を変えられず、`interleaved` は毎回同じ `Vec` の中身を返す。
    // チャンネル数が 2 で、テストが渡す長さは偶数なので、長さは `frames() × channels()` になる。
    unsafe impl SourceSamples for StereoSource {
        fn interleaved(&self) -> &[f32] {
            &self.samples
        }
        fn channels(&self) -> u16 {
            2
        }
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn frames(&self) -> FrameCount {
            FrameCount(self.samples.len() as u64 / 2)
        }
    }

    #[test]
    fn a_stereo_time_result_is_checked_by_output_length() {
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), ProbeRenderer::doubling());
        // 元音源は 100 フレーム、出力は 150 フレーム
        let (range, output) = (span(0, 100), output_at(0, 150));
        // 300: 出力の長さ × 2。 200: 元音源の長さ × 2。 150: チャンネル数を掛け忘れた数
        for samples in [300, 200, 150] {
            jobs.set_renderers(fixed_renderers(samples));
            let mut stereo = request(&[0.0; 4]);
            stereo.source = Arc::new(StereoSource {
                samples: vec![0.0; 200],
            });
            let phrases = vec![phrase(note(0, 100))];
            let made = into_time_request(stereo, phrases, range, output);
            let result = submit_and_wait(&mut jobs, made).result;
            if samples == 300 {
                assert_eq!(result.as_ref().err(), None, "出力の長さ × 2 は成功");
                assert_eq!(result.expect("成功").samples.len(), 300);
            } else {
                assert_eq!(
                    result.err(),
                    Some(format!(
                        "レンダリング結果のサンプル数 {samples} が要求した 300 と違います"
                    ))
                );
            }
        }
    }

    #[test]
    fn a_panicking_gap_is_a_failure() {
        let mut jobs = RenderJobs::new(WorkerPool::with_threads(1), ProbeRenderer::doubling());
        jobs.set_renderers(Renderers {
            gap: Arc::new(|_: &GapRenderInput<'_>| panic!("間の panic (テスト)")),
            ..Renderers::default()
        });
        let (range, output) = (span(0, 4), output_at(0, 4));

        let made = into_gap_request(request(&[0.0; 4]), range, None, output);
        let done = submit_and_wait(&mut jobs, made);

        assert_eq!(done.result.err().as_deref(), Some("間の panic (テスト)"));
        // プールは動き続ける
        jobs.set_renderers(fixed_renderers(4));
        let made = into_gap_request(request(&[0.0; 4]), range, None, output);
        assert!(submit_and_wait(&mut jobs, made).result.is_ok());
    }
}
