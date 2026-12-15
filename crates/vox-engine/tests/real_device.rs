//! 実デバイスを使うテスト。 出力デバイスのない環境 (CI) では動かせないので、すべて `#[ignore]`。
//! `cargo test -p vox-engine -- --ignored` で、出力デバイスのある環境で実行する。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use vox_engine::{
    AudioOutput, CompareRoute, CpalOutput, Engine, EngineConfig, EngineMessage, MAX_OUTPUT_RATE,
    MIN_OUTPUT_RATE, PlaybackSnapshot, Resampler, ResamplerDelivery, SegmentSamples, StreamLayer,
    TrackMix, TrackPlayback, TransportCommand,
};
use vox_model::{FrameCount, TrackId};

// コールバックの中の確保・解放を検出する (`Engine::process` が `assert_no_alloc` で囲む)。 実デバイスのスレッドで
// 動くコールバックも、偽のデバイスのテストと同じ検査を受ける。 `assert_no_alloc::violation_count` はスレッドごとの
// 値で、テストのスレッドからはコールバックのスレッドの違反を読めない。 そこで、違反が増えた呼び出しを全スレッドの
// 合計として数える。
#[cfg(debug_assertions)]
mod violations {
    use std::alloc::{GlobalAlloc, Layout};
    use std::sync::atomic::{AtomicU64, Ordering};

    use assert_no_alloc::{AllocDisabler, violation_count};

    static TOTAL: AtomicU64 = AtomicU64::new(0);

    pub struct CountingAllocator(AllocDisabler);

    impl CountingAllocator {
        pub const fn new() -> Self {
            Self(AllocDisabler)
        }
    }

    // SAFETY: 確保・解放は `AllocDisabler` (システムのアロケーターへの委譲) にそのまま任せ、
    // 呼び出しの前後でスレッドごとの違反の数を比べて合計に足すだけ。
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let before = violation_count();
            let pointer = unsafe { self.0.alloc(layout) };
            if violation_count() != before {
                TOTAL.fetch_add(1, Ordering::SeqCst);
            }
            pointer
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            let before = violation_count();
            unsafe { self.0.dealloc(pointer, layout) };
            if violation_count() != before {
                TOTAL.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    pub fn total() -> u64 {
        TOTAL.load(Ordering::SeqCst)
    }
}

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: violations::CountingAllocator = violations::CountingAllocator::new();

/// これまでに、コールバックの中で起きた確保・解放の数 (リリースビルドでは検出しないので 0)。
fn callback_allocations() -> u64 {
    #[cfg(debug_assertions)]
    {
        violations::total()
    }
    #[cfg(not(debug_assertions))]
    {
        0
    }
}

/// モノラルの 1 秒分の傾斜 (フレーム i が i ÷ レート) のセグメント。
struct RampSegment {
    samples: Vec<f32>,
    sample_rate: u32,
}

impl SegmentSamples for RampSegment {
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

/// X1: 実際のオーディオ出力でシステムの既定のデバイスを開き、0.0 のサンプルを 0.5 秒出力して閉じる。
/// エラーなく終わる。
#[test]
#[ignore = "needs a real output device"]
fn x1_default_device_plays_silence_for_half_a_second_and_closes_without_error() {
    let output = CpalOutput::new();
    let devices = output.devices();
    let default = devices
        .iter()
        .find(|device| device.is_default)
        .expect("this machine has a default output device");
    let rate = default.default_sample_rate;

    let (engine, handle) = Engine::new(rate, EngineConfig::default());
    let failed = Arc::new(AtomicBool::new(false));
    let notifier = {
        let failed = Arc::clone(&failed);
        Arc::new(move || failed.store(true, Ordering::SeqCst))
    };
    let stream = output
        .open(None, rate, None, engine, notifier)
        .expect("the default device opens");
    assert_eq!(stream.device_name(), default.name);
    assert_eq!(stream.sample_rate(), rate);

    thread::sleep(Duration::from_millis(500));

    let _engine = stream.close();
    assert!(
        !failed.load(Ordering::SeqCst),
        "the device reported an error"
    );
    assert_eq!(handle.try_recv_error(), None);
}

/// 出力デバイスの一覧の取得: 既定のデバイスが 1 台あり、報告された値が範囲に入っている。
#[test]
#[ignore = "needs a real output device"]
fn real_device_list_has_one_default_with_values_in_range() {
    let devices = CpalOutput::new().devices();
    assert_eq!(devices.iter().filter(|device| device.is_default).count(), 1);
    for device in &devices {
        assert!(!device.name.is_empty());
        assert!(
            device
                .sample_rates
                .iter()
                .all(|rate| (MIN_OUTPUT_RATE..=MAX_OUTPUT_RATE).contains(rate)),
            "{device:?}"
        );
        assert!(device.sample_rates.is_sorted(), "{device:?}");
        assert!(device.default_sample_rate > 0, "{device:?}");
    }
}

/// 開けなかったときは、`Unusable` と、渡したエンジンが返る (範囲の外のレート、`build_output_stream` の失敗)。
#[test]
#[ignore = "needs a real output device"]
fn real_device_open_failures_give_the_engine_back() {
    let output = CpalOutput::new();
    let notifier: vox_engine::ErrorNotifier = Arc::new(|| {});
    let default_name = output
        .devices()
        .into_iter()
        .find(|device| device.is_default)
        .expect("this machine has a default output device")
        .name;

    // レートが範囲の外 (コールバックのクロージャを作る前)。
    let (engine, _handle) = Engine::new(48000, EngineConfig::default());
    let failure = output
        .open(None, 7999, None, engine, Arc::clone(&notifier))
        .err()
        .expect("7999 Hz is out of range");
    assert_eq!(
        failure.error,
        vox_engine::OpenError::Unusable {
            name: default_name.clone()
        }
    );

    // バッファサイズ 0 は cpal が `build_output_stream` で断る (クロージャが捨てられてエンジンが戻る)。
    let (engine, handle) = Engine::new(48000, EngineConfig::default());
    let failure = output
        .open(None, 48000, Some(0), engine, notifier)
        .err()
        .expect("a zero buffer size is rejected");
    assert_eq!(
        failure.error,
        vox_engine::OpenError::Unusable { name: default_name }
    );
    // 返ったエンジンは使える。
    let mut engine = failure.engine;
    engine.process(&mut [0.0_f32; 4], 2);
    assert_eq!(handle.try_recv_error(), None);
}

/// X2: 出力のサンプルレートと違うレートのトラックを、実デバイスのコールバックでリサンプルして再生する。
/// 再生位置が進み、リサンプラーが使われ、エラーも、コールバックの中の確保・解放もない。
#[test]
#[ignore = "needs a real output device"]
fn x2_a_resampled_track_plays_through_the_real_device_without_errors_or_allocations() {
    let output = CpalOutput::new();
    let default = output
        .devices()
        .into_iter()
        .find(|device| device.is_default)
        .expect("this machine has a default output device");
    let rate = default.default_sample_rate;
    // 出力と違うレートにして、リサンプルさせる
    let track_rate = if rate == 44100 { 48000 } else { 44100 };

    let (engine, handle) = Engine::new(rate, EngineConfig::default());
    let segment: Arc<dyn SegmentSamples> = Arc::new(RampSegment {
        samples: (0..track_rate)
            .map(|i| i as f32 / track_rate as f32)
            .collect(),
        sample_rate: track_rate,
    });
    handle.swap_snapshot(Arc::new(PlaybackSnapshot {
        tracks: vec![TrackPlayback {
            track: TrackId(1),
            segments: TrackPlayback::whole_source(segment),
            input_version: 1,
            mix: TrackMix::UNITY,
            uncorrected: None,
            compare: CompareRoute::Off,
        }],
    }));
    let delivery = ResamplerDelivery {
        track: TrackId(1),
        input_version: 1,
        track_rate,
        output_rate: rate,
        active: Some(Box::new(Resampler::new(track_rate, rate, 1))),
        spare: Some(Box::new(Resampler::new(track_rate, rate, 1))),
        layer: StreamLayer::Corrected,
    };
    assert!(
        handle
            .send_message(EngineMessage::Resamplers(delivery))
            .is_ok()
    );
    assert!(
        handle
            .send(TransportCommand::Play {
                range: None,
                start: 0
            })
            .is_ok()
    );

    let failed = Arc::new(AtomicBool::new(false));
    let notifier = {
        let failed = Arc::clone(&failed);
        Arc::new(move || failed.store(true, Ordering::SeqCst))
    };
    let violations_before = callback_allocations();
    let stream = output
        .open(None, rate, None, engine, notifier)
        .expect("the default device opens");

    // 0.2 秒分以上進むまで待つ (上限 5 秒)
    let target = u64::from(rate) / 5;
    let deadline = Instant::now() + Duration::from_secs(5);
    while handle.position() < target && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let position = handle.position();
    let playing = handle.is_playing();
    let resamplers = handle.resampler_count();

    let _engine = stream.close();
    assert!(
        position >= target,
        "the position did not advance: {position}"
    );
    assert!(playing);
    assert_eq!(resamplers, 1);
    assert!(
        !failed.load(Ordering::SeqCst),
        "the device reported an error"
    );
    assert_eq!(handle.try_recv_error(), None);
    assert_eq!(
        callback_allocations(),
        violations_before,
        "the callback allocated or freed"
    );
}
