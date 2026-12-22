//! テスト用の補助。番号付きの信号、偽のデバイス (コールバックを直接呼ぶ) など。

use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use vox_model::{FrameCount, OutputSpan, SourceFrame, TrackFrame, TrackId};

use crate::engine::{Engine, EngineConfig, EngineHandle};
use crate::prefetch::Prefetcher;
use crate::queues::EngineMessage;
use crate::resample::{Resampler, ResamplerDelivery};
use crate::snapshot::{
    CompareRoute, PlaybackSegment, PlaybackSnapshot, SegmentContent, SegmentSamples, StreamLayer,
    TrackMix, TrackPlayback,
};
use crate::transport::TransportCommand;

/// 偽のデバイスが 1 回に読むフレーム数の既定値。
pub const CALLBACK_FRAMES: usize = 256;

/// メモリ上のサンプルを持つ偽のセグメント。
pub struct TestSegment {
    samples: Vec<f32>,
    channels: u16,
    sample_rate: u32,
}

impl SegmentSamples for TestSegment {
    fn interleaved(&self) -> &[f32] {
        &self.samples
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frames(&self) -> FrameCount {
        FrameCount((self.samples.len() / usize::from(self.channels)) as u64)
    }
}

/// 解放されたスレッドを記録するセグメント (回収スレッドで解放されることを確かめる)。
pub struct ProbeSegment {
    samples: Vec<f32>,
    sample_rate: u32,
    dropped_on: Arc<Mutex<Option<ThreadId>>>,
    /// 解放されたスレッドの名前 (必要なテストだけが渡す)。
    dropped_name: Option<Arc<Mutex<Option<String>>>>,
}

impl SegmentSamples for ProbeSegment {
    fn interleaved(&self) -> &[f32] {
        &self.samples
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn frames(&self) -> FrameCount {
        FrameCount(self.samples.len() as u64)
    }
}

impl Drop for ProbeSegment {
    fn drop(&mut self) {
        // 名前を記録してから ID を記録する。 ID の置き場を待つテスト (s10) が、ID を見た時点で
        // 名前の記録が終わっているようにするため (ID が記録されていれば名前の記録は終わっているが、
        // 逆は言えない)。 名前の置き場がないとき (`probe_track`) は ID だけを記録し、
        // 名前のないスレッドで解放されたときは名前に `None` を記録する。
        // 名前のロックは ID のロックを取る前に放す (別の文にして guard を先に drop する)。
        if let Some(name) = &self.dropped_name {
            *name.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                thread::current().name().map(str::to_owned);
        }
        *self
            .dropped_on
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(thread::current().id());
    }
}

/// 解放されたスレッドを記録する、48000 Hz、モノラルのトラックと、その記録の置き場。
pub fn probe_track(id: u64, samples: Vec<f32>) -> (TrackPlayback, Arc<Mutex<Option<ThreadId>>>) {
    let dropped_on = Arc::new(Mutex::new(None));
    let track = TrackPlayback {
        track: TrackId(id),
        segments: TrackPlayback::whole_source(Arc::new(ProbeSegment {
            samples,
            sample_rate: 48000,
            dropped_on: Arc::clone(&dropped_on),
            dropped_name: None,
        })),
        input_version: 0,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    };
    (track, dropped_on)
}

/// `samples` (インターリーブ、`channels` チャンネル、`sample_rate` Hz) の全体を `Source` の 1 要素で覆う列。
pub fn whole_segments(
    samples: Vec<f32>,
    channels: u16,
    sample_rate: u32,
) -> Arc<[PlaybackSegment]> {
    TrackPlayback::whole_source(Arc::new(TestSegment {
        samples,
        channels,
        sample_rate,
    }))
}

/// 列の 1 つの要素の中身 (サンプルはインターリーブ)。
pub enum Element {
    /// 音源の全体のサンプル (フレーム番号は元音源時刻)。 `span` の部分が読まれる (`source_start` は `span.start` と同じで、ずれは 0)。
    Source(Vec<f32>),
    /// レンダリング結果のサンプル (`span` の長さだけ。 先頭が `span.start`)。
    Rendered(Vec<f32>),
}

/// 識別子 `id`、入力の版番号 0 のトラック。 列は `elements` の `(開始, 終了, 中身)` を並べたもの。
pub fn list_track(
    id: u64,
    elements: Vec<(u64, u64, Element)>,
    channels: u16,
    sample_rate: u32,
) -> TrackPlayback {
    let segments: Vec<PlaybackSegment> = elements
        .into_iter()
        .map(|(start, end, element)| {
            let make = |samples| -> Arc<dyn SegmentSamples> {
                Arc::new(TestSegment {
                    samples,
                    channels,
                    sample_rate,
                })
            };
            PlaybackSegment {
                span: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(end - start),
                },
                content: match element {
                    Element::Source(samples) => SegmentContent::Source {
                        samples: make(samples),
                        source_start: SourceFrame(start),
                    },
                    Element::Rendered(samples) => SegmentContent::Rendered(make(samples)),
                },
            }
        })
        .collect();
    TrackPlayback {
        track: TrackId(id),
        segments: Arc::from(segments),
        input_version: 0,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    }
}

/// 音源 `samples` の全体を、`parts` の各組 (出力の始まり, 長さ, 元音源の始まり) の `Source` の要素で並べた列。
/// 出力時刻の順に隙間なく並べる組を渡す (列の前提は呼び出し側が守る)。 元音源の始まりは、出力の始まりと違ってよい。
pub fn shifted_source_segments(
    samples: Arc<dyn SegmentSamples>,
    parts: &[(u64, u64, u64)],
) -> Arc<[PlaybackSegment]> {
    let segments: Vec<PlaybackSegment> = parts
        .iter()
        .map(|&(output_start, len, source_start)| PlaybackSegment {
            span: OutputSpan {
                start: TrackFrame(output_start as i64),
                len: FrameCount(len),
            },
            content: SegmentContent::Source {
                samples: Arc::clone(&samples),
                source_start: SourceFrame(source_start),
            },
        })
        .collect();
    Arc::from(segments)
}

/// `samples` (インターリーブ、`sample_rate` Hz) を `shifted_source_segments` の列にしたトラック (識別子 `id`)。
pub fn shifted_track(
    id: u64,
    samples: Vec<f32>,
    channels: u16,
    sample_rate: u32,
    parts: &[(u64, u64, u64)],
) -> TrackPlayback {
    let samples: Arc<dyn SegmentSamples> = Arc::new(TestSegment {
        samples,
        channels,
        sample_rate,
    });
    TrackPlayback {
        track: TrackId(id),
        segments: shifted_source_segments(samples, parts),
        input_version: 0,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    }
}

/// 期待値の配列。 `parts` (出力の始まり, 長さ, 元音源の始まり) の順に、`interleaved` (`channels` チャンネル) の
/// 元音源の部分をコピーしてつなぐ。 音源の外は 0.0。 長さは、最後の組の終わりのフレーム数 × `channels`。
pub fn shifted_frames(interleaved: &[f32], channels: usize, parts: &[(u64, u64, u64)]) -> Vec<f32> {
    let total = parts
        .iter()
        .map(|&(output_start, len, _)| output_start + len)
        .max()
        .unwrap_or(0) as usize;
    let mut out = vec![0.0_f32; total * channels];
    for &(output_start, len, source_start) in parts {
        for k in 0..len as usize {
            for channel in 0..channels {
                let from = (source_start as usize + k) * channels + channel;
                if let Some(&value) = interleaved.get(from) {
                    out[(output_start as usize + k) * channels + channel] = value;
                }
            }
        }
    }
    out
}

/// 解放されたスレッドの ID と名前を記録する、48000 Hz、モノラルのセグメントと、その記録の置き場。
#[allow(clippy::type_complexity)]
pub fn probe_segment(
    samples: Vec<f32>,
) -> (
    Arc<dyn SegmentSamples>,
    Arc<Mutex<Option<ThreadId>>>,
    Arc<Mutex<Option<String>>>,
) {
    let dropped_on = Arc::new(Mutex::new(None));
    let dropped_name = Arc::new(Mutex::new(None));
    let segment: Arc<dyn SegmentSamples> = Arc::new(ProbeSegment {
        samples,
        sample_rate: 48000,
        dropped_on: Arc::clone(&dropped_on),
        dropped_name: Some(Arc::clone(&dropped_name)),
    });
    (segment, dropped_on, dropped_name)
}

/// 条件が成り立つまで (最大 10 秒) 待つ。 成り立てば `true`。
pub fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(1));
    }
    condition()
}

/// 識別子 `id` のトラック。入力の版番号は 0。
pub fn track(id: u64, samples: Vec<f32>, channels: u16, sample_rate: u32) -> TrackPlayback {
    track_v(id, samples, channels, sample_rate, 0)
}

/// 識別子 `id`、入力の版番号 `input_version` のトラック。
pub fn track_v(
    id: u64,
    samples: Vec<f32>,
    channels: u16,
    sample_rate: u32,
    input_version: u64,
) -> TrackPlayback {
    TrackPlayback {
        track: TrackId(id),
        segments: TrackPlayback::whole_source(Arc::new(TestSegment {
            samples,
            channels,
            sample_rate,
        })),
        input_version,
        mix: TrackMix::UNITY,
        uncorrected: None,
        compare: CompareRoute::Off,
    }
}

/// `track` の係数を `mix` にしたトラック。
pub fn with_mix(mut track: TrackPlayback, mix: TrackMix) -> TrackPlayback {
    track.mix = mix;
    track
}

/// 長さ `frames` で、`impulses` のフレームだけが 1.0 (ほかは 0.0) のモノラルのサンプル。
pub fn impulses(frames: usize, impulses: &[usize]) -> Vec<f32> {
    let mut samples = vec![0.0; frames];
    for index in impulses {
        samples[*index] = 1.0;
    }
    samples
}

/// 絶対値が最大のフレームの番号 (同じ値なら最初のもの)。
pub fn argmax_abs(values: &[f32]) -> usize {
    let mut best = 0;
    for (index, value) in values.iter().enumerate() {
        if value.abs() > values[best].abs() {
            best = index;
        }
    }
    best
}

/// 48000 Hz、モノラルのトラック。
pub fn mono_track(id: u64, samples: Vec<f32>) -> TrackPlayback {
    track(id, samples, 1, 48000)
}

/// 番号付きの信号 (48000 フレーム。フレーム i のサンプルは (i + 1) ÷ 65536) のサンプル。
pub fn numbered_samples() -> Vec<f32> {
    (0..48000_u32).map(|i| (i + 1) as f32 / 65536.0).collect()
}

/// 番号付きの信号のトラック (識別子 1、48000 Hz、モノラル)。
pub fn numbered_track() -> TrackPlayback {
    mono_track(1, numbered_samples())
}

pub fn snapshot(tracks: Vec<TrackPlayback>) -> Arc<PlaybackSnapshot> {
    Arc::new(PlaybackSnapshot { tracks })
}

/// 左チャンネルだけを取り出す。
pub fn left(interleaved: &[f32]) -> Vec<f32> {
    interleaved
        .as_chunks::<2>()
        .0
        .iter()
        .map(|frame| frame[0])
        .collect()
}

/// 右チャンネルだけを取り出す。
pub fn right(interleaved: &[f32]) -> Vec<f32> {
    interleaved
        .as_chunks::<2>()
        .0
        .iter()
        .map(|frame| frame[1])
        .collect()
}

/// リサンプラーを渡し済みかどうかを区別する値 (トラックの識別子、流れ、入力の版番号、トラックのレート、出力のレート)。
type DeliveryKey = (TrackId, StreamLayer, u64, u32, u32);

/// `track` に補正前の列 `samples` (インターリーブ。 補正後と同じチャンネル数・レート) と出力の形 `route` を持たせる。
pub fn with_uncorrected(
    mut track: TrackPlayback,
    samples: Vec<f32>,
    route: CompareRoute,
) -> TrackPlayback {
    track.uncorrected = Some(whole_segments(
        samples,
        track.channels(),
        track.sample_rate(),
    ));
    track.compare = route;
    track
}

/// コールバックを直接呼ぶ偽のデバイスと、UI 側の操作口。
pub struct Rig {
    pub engine: Engine,
    pub handle: EngineHandle,
    pub prefetcher: Prefetcher,
    output_rate: u32,
    provided: Vec<DeliveryKey>,
}

impl Rig {
    /// 出力のサンプルレート `output_rate` で、`tracks` のスナップショットを渡した状態にする。
    /// リサンプルするトラックには、UI 側として新しいリサンプラーと予備を渡す。
    pub fn new(output_rate: u32, tracks: Vec<TrackPlayback>) -> Self {
        Self::with_config(output_rate, tracks, EngineConfig::default())
    }

    /// `new` と同じで、キューの容量などの設定を指定する。
    pub fn with_config(output_rate: u32, tracks: Vec<TrackPlayback>, config: EngineConfig) -> Self {
        let mut rig = Self::empty(output_rate, config);
        rig.swap(tracks);
        rig
    }

    /// スナップショットを何も渡していない状態。
    pub fn empty(output_rate: u32, config: EngineConfig) -> Self {
        let (engine, handle) = Engine::new(output_rate, config);
        let prefetcher = handle.prefetcher();
        Self {
            engine,
            handle,
            prefetcher,
            output_rate,
            provided: Vec::new(),
        }
    }

    /// コールバックを 1 回呼ぶ。 コールバックの中で確保・解放が検出されたらテストを失敗させる。
    pub fn callback(&mut self, buffer: &mut [f32], channels: usize) {
        #[cfg(debug_assertions)]
        let before = assert_no_alloc::violation_count();
        self.engine.process(buffer, channels);
        #[cfg(debug_assertions)]
        assert_eq!(
            assert_no_alloc::violation_count(),
            before,
            "the callback allocated or freed memory"
        );
    }

    /// UI 側として、まだ渡していないリサンプルするトラックに新しいリサンプラーと予備を渡す。
    /// スナップショットがもう持たない流れは「渡し済み」から外す (vox-core と同じ。 その流れがまた現れたら、新しく渡す)。
    pub fn provide(&mut self, tracks: &[TrackPlayback]) {
        let output_rate = self.output_rate;
        self.provided.retain(|(id, layer, version, rate, out)| {
            *out == output_rate
                && tracks.iter().any(|track| {
                    track.track == *id
                        && track.has_layer(*layer)
                        && track.input_version == *version
                        && track.sample_rate() == *rate
                })
        });
        for track in tracks {
            let rate = track.sample_rate();
            if rate == self.output_rate {
                continue;
            }
            for layer in [StreamLayer::Corrected, StreamLayer::Uncorrected] {
                if !track.has_layer(layer) {
                    continue;
                }
                let key = (
                    track.track,
                    layer,
                    track.input_version,
                    rate,
                    self.output_rate,
                );
                if self.provided.contains(&key) {
                    continue;
                }
                self.provided.push(key);
                self.deliver_layer(track, layer, true, true);
            }
        }
    }

    /// `track` の補正後の流れの新しいリサンプラー (`active`) か予備 (`spare`) をエンジンに渡す。
    pub fn deliver(&mut self, track: &TrackPlayback, active: bool, spare: bool) {
        self.deliver_layer(track, StreamLayer::Corrected, active, spare);
    }

    /// `track` の流れ `layer` の新しいリサンプラー (`active`) か予備 (`spare`) をエンジンに渡す。
    pub fn deliver_layer(
        &mut self,
        track: &TrackPlayback,
        layer: StreamLayer,
        active: bool,
        spare: bool,
    ) {
        let rate = track.sample_rate();
        let channels = track.channels();
        let make = || Box::new(Resampler::new(rate, self.output_rate, channels));
        self.send_delivery(ResamplerDelivery {
            track: track.track,
            layer,
            input_version: track.input_version,
            track_rate: rate,
            output_rate: self.output_rate,
            active: active.then(make),
            spare: spare.then(make),
        });
    }

    /// `delivery` を UI→エンジンのキューで送り、エンジンに受け取らせる。
    pub fn send_delivery(&mut self, delivery: ResamplerDelivery) {
        self.handle
            .send_message(EngineMessage::Resamplers(delivery))
            .expect("the queue is not full");
        self.apply_pending();
    }

    /// UI 側として、`track` の予備を補充する。
    pub fn refill_spare(&mut self, track: &TrackPlayback) {
        self.deliver(track, false, true);
    }

    /// リサンプラーを渡さずに、スナップショットだけを差し替える。
    pub fn swap_without_resamplers(&mut self, tracks: Vec<TrackPlayback>) {
        self.handle.swap_snapshot(snapshot(tracks));
        self.apply_pending();
    }

    /// エンジンのトラックの今のリサンプラーの通し番号。
    pub fn active_serial(&self, track: u64) -> Option<u64> {
        self.engine.active_serial(TrackId(track))
    }

    /// 番号付きの信号のトラック 1 つ (48000 Hz) で、出力 48000 Hz。
    pub fn numbered() -> Self {
        Self::new(48000, vec![numbered_track()])
    }

    /// 0 フレームのコールバックを呼んで、送った操作とスナップショットをエンジンに取り込ませる。
    pub fn apply_pending(&mut self) {
        self.callback(&mut [], 2);
    }

    /// 操作を送り、エンジンに取り込ませる。
    pub fn send(&mut self, command: TransportCommand) {
        self.handle.send(command).expect("the queue is not full");
        self.apply_pending();
    }

    /// スナップショットを差し替え、エンジンに取り込ませる。
    /// リサンプルするトラックには、UI 側として新しいリサンプラーと予備を渡す。
    pub fn swap(&mut self, tracks: Vec<TrackPlayback>) {
        self.provide(&tracks);
        self.handle.swap_snapshot(snapshot(tracks));
        self.apply_pending();
    }

    /// 範囲なしで `start` から再生する。
    pub fn play(&mut self, start: u64) {
        self.send(TransportCommand::Play { range: None, start });
    }

    /// 範囲 [a, b) を決めて a から再生する。
    pub fn play_range(&mut self, a: u64, b: u64) {
        self.send(TransportCommand::Play {
            range: Some((a, b)),
            start: a,
        });
    }

    /// 256 フレームずつコールバックを呼び、合計 `frames` フレームを読む (最後の 1 回だけ残りのフレーム数)。
    /// 戻り値は 2 チャンネルのインターリーブ。
    pub fn read(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * 2);
        let mut remaining = frames;
        while remaining > 0 {
            let n = remaining.min(CALLBACK_FRAMES);
            let mut buffer = vec![0.0_f32; n * 2];
            self.callback(&mut buffer, 2);
            out.extend_from_slice(&buffer);
            remaining -= n;
        }
        out
    }

    /// 1 回のコールバックで `frames` フレームを読む。戻り値は 2 チャンネルのインターリーブ。
    pub fn read_one_callback(&mut self, frames: usize) -> Vec<f32> {
        let mut buffer = vec![0.0_f32; frames * 2];
        self.callback(&mut buffer, 2);
        buffer
    }

    pub fn position(&self) -> u64 {
        self.handle.position()
    }

    pub fn is_playing(&self) -> bool {
        self.handle.is_playing()
    }
}

mod tests {
    use super::*;

    /// 名前付きのスレッドで `value` を解放し、そのスレッドの ID を返す。
    fn drop_on_named_thread<T: Send + 'static>(value: T) -> ThreadId {
        let handle = thread::Builder::new()
            .name("probe-drop".into())
            .spawn(move || drop(value))
            .expect("spawn the drop thread");
        let id = handle.thread().id();
        handle.join().expect("the drop does not panic");
        id
    }

    #[test]
    fn p1_the_name_is_recorded_before_the_id() {
        let (segment, dropped_on, dropped_name) = probe_segment(vec![0.0; 4]);
        // ID の置き場のロックを持ったまま解放させる。 解放が ID を先に書くなら、ここで待って名前を書かない。
        let id_guard = dropped_on.lock().expect("lock the id slot");
        let handle = thread::Builder::new()
            .name("probe-drop".into())
            .spawn(move || drop(segment))
            .expect("spawn the drop thread");
        let drop_thread_id = handle.thread().id();
        let name_recorded = wait_until(|| {
            dropped_name
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_deref()
                == Some("probe-drop")
        });
        // アサートの前にロックを放してスレッドを終わらせる (失敗してもスレッドを残さない)。
        drop(id_guard);
        handle.join().expect("the drop does not panic");
        assert!(
            name_recorded,
            "the name must be recorded while the id is still unrecorded"
        );
        assert_eq!(
            *dropped_on.lock().expect("lock the id slot"),
            Some(drop_thread_id)
        );
    }

    #[test]
    fn p1_without_a_name_slot_only_the_id_is_recorded() {
        let (track, dropped_on) = probe_track(1, vec![0.0; 4]);
        let drop_thread_id = drop_on_named_thread(track);
        assert_eq!(
            *dropped_on.lock().expect("lock the id slot"),
            Some(drop_thread_id)
        );
    }

    /// `lock` を別スレッドが持ったまま panic して poisoned にする。
    fn poison<T: Send + 'static>(lock: &Arc<Mutex<T>>) {
        let lock = Arc::clone(lock);
        let result = thread::spawn(move || {
            let _guard = lock.lock().expect("lock before poisoning");
            panic!("poison the lock on purpose");
        })
        .join();
        assert!(result.is_err(), "the poisoning thread must panic");
    }

    #[test]
    fn p2_poisoned_locks_do_not_stop_the_records() {
        for (poison_id, poison_name) in [(false, true), (true, false), (true, true)] {
            let (segment, dropped_on, dropped_name) = probe_segment(vec![0.0; 4]);
            if poison_id {
                poison(&dropped_on);
            }
            if poison_name {
                poison(&dropped_name);
            }
            let drop_thread_id = drop_on_named_thread(segment);
            assert_eq!(
                *dropped_on
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
                Some(drop_thread_id),
                "id with poison_id={poison_id} poison_name={poison_name}"
            );
            assert_eq!(
                dropped_name
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .as_deref(),
                Some("probe-drop"),
                "name with poison_id={poison_id} poison_name={poison_name}"
            );
        }
    }
}
