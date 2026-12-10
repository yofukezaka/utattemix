//! テスト用の補助。番号付きの信号、偽のデバイス (コールバックを直接呼ぶ) など。

use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use vox_model::{FrameCount, TrackId};

use crate::engine::{Engine, EngineConfig, EngineHandle};
use crate::prefetch::Prefetcher;
use crate::queues::EngineMessage;
use crate::resample::{Resampler, ResamplerDelivery};
use crate::snapshot::{PlaybackSnapshot, SegmentSamples, TrackMix, TrackPlayback};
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
        segment: Arc::new(ProbeSegment {
            samples,
            sample_rate: 48000,
            dropped_on: Arc::clone(&dropped_on),
        }),
        input_version: 0,
        mix: TrackMix::UNITY,
    };
    (track, dropped_on)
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
        segment: Arc::new(TestSegment {
            samples,
            channels,
            sample_rate,
        }),
        input_version,
        mix: TrackMix::UNITY,
    }
}

/// `track` の係数を `mix` にしたトラック。
pub fn with_mix(mut track: TrackPlayback, mix: TrackMix) -> TrackPlayback {
    track.mix = mix;
    track
}

/// 周波数 `frequency` (Hz)、振幅 `amplitude` の正弦波 (位相 0) の `frames` フレーム。
pub fn sine(sample_rate: u32, frequency: f64, amplitude: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| {
            let phase = 2.0 * std::f64::consts::PI * frequency * i as f64 / f64::from(sample_rate);
            (amplitude * phase.sin()) as f32
        })
        .collect()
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

/// リサンプラーを渡し済みかどうかを区別する値 (トラックの識別子、入力の版番号、トラックのレート、出力のレート)。
type DeliveryKey = (TrackId, u64, u32, u32);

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
    pub fn provide(&mut self, tracks: &[TrackPlayback]) {
        for track in tracks {
            let rate = track.segment.sample_rate();
            if rate == self.output_rate {
                continue;
            }
            let key = (track.track, track.input_version, rate, self.output_rate);
            if self.provided.contains(&key) {
                continue;
            }
            self.provided.push(key);
            self.deliver(track, true, true);
        }
    }

    /// `track` の新しいリサンプラー (`active`) か予備 (`spare`) をエンジンに渡す。
    pub fn deliver(&mut self, track: &TrackPlayback, active: bool, spare: bool) {
        let rate = track.segment.sample_rate();
        let channels = track.segment.channels();
        let make = || Box::new(Resampler::new(rate, self.output_rate, channels));
        self.send_delivery(ResamplerDelivery {
            track: track.track,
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
