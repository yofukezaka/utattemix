//! 偽のオーディオ出力 (`FakeOutput`)。 テストがコールバックを直接呼ぶ。
//!
//! vox-core・vox-app のテストも使うので、feature で隠さず常に公開する (依存を足さない小さなコードで、
//! 使わなければリンクされない)。
//!
//! - デバイスの一覧は `set_devices` で、いつでも差し替えられる。
//! - `set_open_fails`・`set_channels` で、開くのを失敗させる・2 チャンネルに対応しないデバイスにする。
//! - `block_opens` で `open` をテストが `release_opens` するまで止める (`wait_until_open_blocked` で、
//!   止まったことを待てる。 時間に頼らない)。
//! - `callback` で、開いているストリームのコールバックを直接呼ぶ (デバイスのスレッドは使わない)。
//! - `report_error` で、開いているストリームにデバイスのエラーを報告させる。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use crate::engine::Engine;
use crate::output::{
    AudioOutput, DeviceInfo, ErrorNotifier, OpenError, OpenFailure, OutputStream,
    is_valid_output_rate,
};

/// 偽のデバイスの `DeviceInfo` (44100・48000 Hz、バッファサイズの範囲 64〜4096、既定は 48000 Hz・512)。
pub fn fake_device(name: &str, is_default: bool) -> DeviceInfo {
    DeviceInfo {
        name: name.to_string(),
        is_default,
        sample_rates: vec![44100, 48000],
        buffer_range: Some((64, 4096)),
        default_sample_rate: 48000,
        default_buffer: 512,
    }
}

/// `FakeOutput::open` の呼び出しの記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    pub device: Option<String>,
    pub rate: u32,
    pub buffer: Option<u32>,
}

/// `wait_until_open_blocked` が待つ上限。 止まったテストを失敗させるためだけの値。
const OPEN_BLOCK_WAIT_LIMIT: Duration = Duration::from_secs(10);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 開いているストリームの状態。 ストリームと `FakeOutput` (弱い参照) が共有する。
struct StreamShared {
    engine: Mutex<Option<Engine>>,
    on_error: ErrorNotifier,
    /// `report_error` で通知済みか (1 つのストリームにつき高々 1 回)。
    notified: AtomicBool,
}

struct State {
    devices: Vec<DeviceInfo>,
    open_fails: bool,
    /// 続けて失敗させる `open` の残りの回数 (`fail_next_opens`)。
    fail_opens_left: usize,
    channels: usize,
    gate_closed: bool,
    /// `release_opens` のたびに増やす。 止まっている `open` は、この値が変わったら再開する
    /// (解放の直後に `block_opens` で止め直しても、すでに止まっていた `open` は再開する)。
    release_generation: u64,
    blocked: usize,
    requests: Vec<OpenRequest>,
    current: Weak<StreamShared>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    attempts: AtomicUsize,
    closed: AtomicUsize,
}

/// 偽のオーディオ出力。 `clone` した値は同じ状態を共有する (片方を `AudioOutput` としてワーカーに渡し、
/// もう片方をテストが操作する)。
#[derive(Clone)]
pub struct FakeOutput {
    shared: Arc<Shared>,
}

impl FakeOutput {
    /// デバイスの一覧が `devices` の、2 チャンネルで開ける偽の出力。
    pub fn new(devices: Vec<DeviceInfo>) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    devices,
                    open_fails: false,
                    fail_opens_left: 0,
                    channels: 2,
                    gate_closed: false,
                    release_generation: 0,
                    blocked: 0,
                    requests: Vec::new(),
                    current: Weak::new(),
                }),
                changed: Condvar::new(),
                attempts: AtomicUsize::new(0),
                closed: AtomicUsize::new(0),
            }),
        }
    }

    /// デバイスの一覧を差し替える (開いているストリームはそのまま)。
    pub fn set_devices(&self, devices: Vec<DeviceInfo>) {
        lock(&self.shared.state).devices = devices;
    }

    /// `true` の間、`open` はデバイスがあっても `OpenError::Unusable` で失敗する。
    pub fn set_open_fails(&self, fails: bool) {
        lock(&self.shared.state).open_fails = fails;
    }

    /// デバイスが対応するチャンネル数。 2 以外では、`open` は `OpenError::Unusable` で失敗する。
    pub fn set_channels(&self, channels: usize) {
        lock(&self.shared.state).channels = channels;
    }

    /// これ以降の `open` を、`release_opens` が呼ばれるまで止める。
    pub fn block_opens(&self) {
        lock(&self.shared.state).gate_closed = true;
    }

    /// 止めていた `open` を再開し、以降の `open` も止めない。
    pub fn release_opens(&self) {
        let mut state = lock(&self.shared.state);
        state.gate_closed = false;
        state.release_generation += 1;
        drop(state);
        self.shared.changed.notify_all();
    }

    /// `open` が 1 件以上止まるまで待つ (時間でなく状態の変化で待つ)。 `OPEN_BLOCK_WAIT_LIMIT` 待っても止まらなければ
    /// パニックする (開く操作が呼ばれない回帰で、テストが戻らなくなるのを防ぐ)。
    ///
    /// `release_opens` の直後に `block_opens` で止め直すときは、先に止まっていた `open` が再開して終わるのを
    /// (開いたストリームや `open_attempts` で) 待ってから止め直す。 再開は別のスレッドで非同期に進むため、
    /// 待たずに呼ぶと、まだ数に残っている再開前の `open` を「止まった」と見てしまう。
    pub fn wait_until_open_blocked(&self) {
        assert!(
            self.wait_until_open_blocked_for(OPEN_BLOCK_WAIT_LIMIT),
            "開く操作が止まらない (呼ばれていない)"
        );
    }

    /// `wait_until_open_blocked` の待つ上限を指定する版。 止まったら `true`、上限まで止まらなければ `false`。
    pub fn wait_until_open_blocked_for(&self, limit: Duration) -> bool {
        let state = lock(&self.shared.state);
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, limit, |state| state.blocked == 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.blocked > 0
    }

    /// これ以降の `open` のうち、続く `count` 回を `OpenError::Unusable` で失敗させる (その後は元に戻る)。
    pub fn fail_next_opens(&self, count: usize) {
        lock(&self.shared.state).fail_opens_left = count;
    }

    /// `open` を呼ばれた回数 (止まっている間・失敗した分も数える)。
    pub fn open_attempts(&self) -> usize {
        self.shared.attempts.load(Ordering::SeqCst)
    }

    /// `open` の引数の記録 (呼ばれた順)。
    pub fn open_requests(&self) -> Vec<OpenRequest> {
        lock(&self.shared.state).requests.clone()
    }

    /// ストリームが開いているか (閉じたか捨てたストリームは開いていない)。
    pub fn is_open(&self) -> bool {
        self.current_stream().is_some()
    }

    /// 閉じた (または捨てた) ストリームの数。
    pub fn closed_count(&self) -> usize {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// 開いているストリームに、デバイスのエラーを報告させる (`open` に渡された通知を呼ぶ)。
    /// 通知は 1 つのストリームにつき高々 1 回 (実デバイスと同じ)。 今回通知したら `true`。
    /// ストリームが開いていない場合と、通知済みの場合は `false`。
    pub fn report_error(&self) -> bool {
        match self.current_stream() {
            Some(stream) if !stream.notified.swap(true, Ordering::SeqCst) => {
                (stream.on_error)();
                true
            }
            _ => false,
        }
    }

    /// 開いているストリームのコールバックを、2 チャンネルで `frames` フレーム分呼び、出力を返す。
    /// ストリームが開いていなければ `None`。
    pub fn callback(&self, frames: usize) -> Option<Vec<f32>> {
        self.callback_with_channels(frames, 2)
    }

    /// `callback` のチャンネル数を指定する版 (デバイスが 2 以外のチャンネル数でコールバックを呼ぶ場合)。
    pub fn callback_with_channels(&self, frames: usize, channels: usize) -> Option<Vec<f32>> {
        let stream = self.current_stream()?;
        let mut out = vec![0.0_f32; frames * channels];
        let mut engine = lock(&stream.engine);
        engine.as_mut()?.process(&mut out, channels);
        Some(out)
    }

    fn current_stream(&self) -> Option<Arc<StreamShared>> {
        lock(&self.shared.state).current.upgrade()
    }
}

impl AudioOutput for FakeOutput {
    fn devices(&self) -> Vec<DeviceInfo> {
        lock(&self.shared.state).devices.clone()
    }

    fn open(
        &self,
        device: Option<&str>,
        rate: u32,
        buffer: Option<u32>,
        engine: Engine,
        on_error: ErrorNotifier,
    ) -> Result<Box<dyn OutputStream>, Box<OpenFailure>> {
        self.shared.attempts.fetch_add(1, Ordering::SeqCst);
        let mut state = lock(&self.shared.state);
        state.requests.push(OpenRequest {
            device: device.map(str::to_string),
            rate,
            buffer,
        });
        if state.gate_closed {
            let parked_at = state.release_generation;
            state.blocked += 1;
            self.shared.changed.notify_all();
            while state.release_generation == parked_at {
                state = self
                    .shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            state.blocked -= 1;
        }

        // 名前のデバイスがあればそれを、なければシステムの既定のデバイスを使う。
        let chosen = device
            .and_then(|name| state.devices.iter().find(|info| info.name == name))
            .or_else(|| state.devices.iter().find(|info| info.is_default))
            .or_else(|| state.devices.first());
        let Some(chosen) = chosen else {
            return Err(Box::new(OpenFailure {
                error: OpenError::NoDevice,
                engine,
            }));
        };
        let name = chosen.name.clone();
        let fail_this_open = state.fail_opens_left > 0;
        state.fail_opens_left = state.fail_opens_left.saturating_sub(1);
        if fail_this_open || state.open_fails || state.channels != 2 || !is_valid_output_rate(rate)
        {
            return Err(Box::new(OpenFailure {
                error: OpenError::Unusable { name },
                engine,
            }));
        }

        let stream = Arc::new(StreamShared {
            engine: Mutex::new(Some(engine)),
            on_error,
            notified: AtomicBool::new(false),
        });
        state.current = Arc::downgrade(&stream);
        Ok(Box::new(FakeStream {
            shared: stream,
            fake: Arc::clone(&self.shared),
            device_name: name,
            rate,
        }))
    }
}

struct FakeStream {
    shared: Arc<StreamShared>,
    fake: Arc<Shared>,
    device_name: String,
    rate: u32,
}

impl OutputStream for FakeStream {
    fn device_name(&self) -> &str {
        &self.device_name
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn close(self: Box<Self>) -> Engine {
        lock(&self.shared.engine)
            .take()
            .expect("the engine is in the stream until it is closed")
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        self.fake.closed.fetch_add(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    // 番号付きの信号の値 (例: 0.0000457763671875) をそのまま literal で書く
    #![allow(clippy::excessive_precision)]

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;
    use crate::engine::{Engine, EngineConfig};
    use crate::queues::EngineError;
    use crate::test_support::{numbered_track, snapshot};
    use crate::transport::TransportCommand;

    fn silent_notifier() -> ErrorNotifier {
        Arc::new(|| {})
    }

    fn counting_notifier() -> (ErrorNotifier, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);
        let notifier: ErrorNotifier = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        (notifier, count)
    }

    fn engine() -> Engine {
        Engine::new(48000, EngineConfig::default()).0
    }

    fn two_devices() -> FakeOutput {
        FakeOutput::new(vec![
            fake_device("Speakers", false),
            fake_device("Headphones", true),
        ])
    }

    #[test]
    fn fake_device_has_the_documented_values() {
        assert_eq!(
            fake_device("Speakers", true),
            DeviceInfo {
                name: "Speakers".to_string(),
                is_default: true,
                sample_rates: vec![44100, 48000],
                buffer_range: Some((64, 4096)),
                default_sample_rate: 48000,
                default_buffer: 512,
            }
        );
    }

    #[test]
    fn devices_returns_the_configured_list_and_follows_swaps() {
        let output = two_devices();
        let names: Vec<String> = output.devices().into_iter().map(|d| d.name).collect();
        assert_eq!(names, vec!["Speakers", "Headphones"]);

        output.set_devices(vec![fake_device("USB", true)]);
        let names: Vec<String> = output.devices().into_iter().map(|d| d.name).collect();
        assert_eq!(names, vec!["USB"]);

        output.set_devices(Vec::new());
        assert!(output.devices().is_empty());
    }

    #[test]
    fn clones_share_the_same_state() {
        let output = two_devices();
        let other = output.clone();
        other.set_devices(vec![fake_device("USB", true)]);
        assert_eq!(output.devices().len(), 1);
    }

    #[test]
    fn open_attempts_count_every_attempt_including_failures() {
        let output = two_devices();
        assert_eq!(output.open_attempts(), 0);
        let stream = output
            .open(None, 48000, None, engine(), silent_notifier())
            .unwrap();
        assert_eq!(output.open_attempts(), 1);
        drop(stream);

        output.set_open_fails(true);
        assert!(
            output
                .open(None, 48000, None, engine(), silent_notifier())
                .is_err()
        );
        assert_eq!(output.open_attempts(), 2);

        output.set_devices(Vec::new());
        assert!(
            output
                .open(None, 48000, None, engine(), silent_notifier())
                .is_err()
        );
        assert_eq!(output.open_attempts(), 3);
    }

    #[test]
    fn open_requests_record_the_arguments_of_each_attempt() {
        let output = two_devices();
        let first = output
            .open(
                Some("Speakers"),
                44100,
                Some(256),
                engine(),
                silent_notifier(),
            )
            .unwrap();
        drop(first);
        let second = output
            .open(None, 48000, None, engine(), silent_notifier())
            .unwrap();
        drop(second);
        assert_eq!(
            output.open_requests(),
            vec![
                OpenRequest {
                    device: Some("Speakers".to_string()),
                    rate: 44100,
                    buffer: Some(256),
                },
                OpenRequest {
                    device: None,
                    rate: 48000,
                    buffer: None,
                },
            ]
        );
    }

    #[test]
    fn open_with_no_devices_returns_no_device_and_gives_the_engine_back() {
        let output = FakeOutput::new(Vec::new());
        let (engine, handle) = Engine::new(48000, EngineConfig::default());
        let failure = output
            .open(None, 48000, None, engine, silent_notifier())
            .err()
            .unwrap();
        assert_eq!(failure.error, OpenError::NoDevice);
        assert!(!output.is_open());
        // 返ってきたエンジンは使える (操作を取り込んで再生位置を進める)。
        let mut returned = failure.engine;
        handle
            .send(TransportCommand::Play {
                range: None,
                start: 0,
            })
            .unwrap();
        handle.swap_snapshot(snapshot(vec![numbered_track()]));
        returned.process(&mut [0.0; 8], 2);
        assert_eq!(handle.position(), 4);
    }

    #[test]
    fn open_picks_the_named_device_the_default_or_falls_back_to_the_default() {
        let output = two_devices();
        let named = output
            .open(Some("Speakers"), 48000, None, engine(), silent_notifier())
            .unwrap();
        assert_eq!(named.device_name(), "Speakers");
        drop(named);

        let default = output
            .open(None, 48000, None, engine(), silent_notifier())
            .unwrap();
        assert_eq!(default.device_name(), "Headphones");
        drop(default);

        let missing = output
            .open(Some("Unplugged"), 48000, None, engine(), silent_notifier())
            .unwrap();
        assert_eq!(missing.device_name(), "Headphones");
        assert_eq!(missing.sample_rate(), 48000);
    }

    #[test]
    fn open_fail_switch_returns_unusable_with_the_device_name_and_the_engine() {
        let output = two_devices();
        output.set_open_fails(true);
        let failure = output
            .open(Some("Speakers"), 48000, None, engine(), silent_notifier())
            .err()
            .unwrap();
        assert_eq!(
            failure.error,
            OpenError::Unusable {
                name: "Speakers".to_string()
            }
        );
        assert!(!output.is_open());

        output.set_open_fails(false);
        assert!(
            output
                .open(Some("Speakers"), 48000, None, engine(), silent_notifier())
                .is_ok()
        );
    }

    #[test]
    fn device_with_one_channel_is_unusable_and_two_channels_open() {
        let output = two_devices();
        output.set_channels(1);
        let failure = output
            .open(None, 48000, None, engine(), silent_notifier())
            .err()
            .unwrap();
        assert_eq!(
            failure.error,
            OpenError::Unusable {
                name: "Headphones".to_string()
            }
        );

        output.set_channels(2);
        assert!(
            output
                .open(None, 48000, None, engine(), silent_notifier())
                .is_ok()
        );
    }

    #[test]
    fn output_rate_range_is_checked_on_both_sides_of_each_edge() {
        let output = two_devices();
        for (rate, ok) in [
            (7999, false),
            (8000, true),
            (384_000, true),
            (384_001, false),
        ] {
            let result = output.open(None, rate, None, engine(), silent_notifier());
            assert_eq!(result.is_ok(), ok, "rate {rate}");
        }
    }

    #[test]
    fn blocked_open_waits_until_the_test_releases_it() {
        let output = two_devices();
        output.block_opens();
        let worker = {
            let output = output.clone();
            thread::spawn(move || {
                output
                    .open(None, 48000, None, engine(), silent_notifier())
                    .map_err(|failure| failure.error)
            })
        };
        output.wait_until_open_blocked();
        // 止まっている間は、試みの回数に数えるが、ストリームはまだ開いていない。
        assert_eq!(output.open_attempts(), 1);
        assert!(!output.is_open());
        output.release_opens();
        let stream = worker.join().unwrap().unwrap();
        assert_eq!(stream.device_name(), "Headphones");
        assert!(output.is_open());
    }

    #[test]
    fn waiting_for_a_blocked_open_gives_up_at_the_limit_when_none_is_parked() {
        let output = two_devices();
        output.block_opens();
        assert!(!output.wait_until_open_blocked_for(Duration::from_millis(50)));
    }

    #[test]
    fn waiting_for_a_blocked_open_returns_true_once_one_is_parked() {
        let output = two_devices();
        output.block_opens();
        let worker = {
            let output = output.clone();
            thread::spawn(move || {
                output
                    .open(None, 48000, None, engine(), silent_notifier())
                    .map(|_| ())
                    .map_err(|failure| failure.error)
            })
        };
        assert!(output.wait_until_open_blocked_for(Duration::from_secs(10)));
        output.release_opens();
        assert_eq!(worker.join().unwrap(), Ok(()));
    }

    #[test]
    fn fail_next_opens_fails_exactly_that_many_opens_then_recovers() {
        let output = two_devices();
        output.fail_next_opens(2);
        let attempt = |output: &FakeOutput| {
            output
                .open(None, 48000, None, engine(), silent_notifier())
                .map(|_| ())
                .map_err(|failure| failure.error)
        };
        let unusable = Err(OpenError::Unusable {
            name: "Headphones".to_string(),
        });
        assert_eq!(attempt(&output), unusable);
        assert_eq!(attempt(&output), unusable);
        assert_eq!(attempt(&output), Ok(()));
        assert_eq!(output.open_attempts(), 3);
    }

    #[test]
    fn callback_runs_the_engine_with_the_requested_frames_and_channels() {
        let output = two_devices();
        let (engine, handle) = Engine::new(48000, EngineConfig::default());
        let _stream = output
            .open(None, 48000, None, engine, silent_notifier())
            .unwrap();
        handle.swap_snapshot(snapshot(vec![numbered_track()]));
        handle
            .send(TransportCommand::Play {
                range: None,
                start: 0,
            })
            .unwrap();
        let out = output.callback(3).unwrap();
        assert_eq!(
            out,
            vec![
                0.0000152587890625,
                0.0000152587890625,
                0.000030517578125,
                0.000030517578125,
                0.0000457763671875,
                0.0000457763671875,
            ]
        );
        assert_eq!(handle.position(), 3);
    }

    #[test]
    fn callback_with_one_channel_reaches_the_engine_as_an_abnormal_callback() {
        let output = two_devices();
        let (engine, handle) = Engine::new(48000, EngineConfig::default());
        let _stream = output
            .open(None, 48000, None, engine, silent_notifier())
            .unwrap();
        let out = output.callback_with_channels(4, 1).unwrap();
        assert_eq!(out, vec![0.0; 4]);
        assert_eq!(handle.try_recv_error(), Some(EngineError::WrongChannels));
    }

    #[test]
    fn callback_returns_none_while_no_stream_is_open() {
        let output = two_devices();
        assert_eq!(output.callback(4), None);
        let stream = output
            .open(None, 48000, None, engine(), silent_notifier())
            .unwrap();
        assert_eq!(output.callback(4), Some(vec![0.0; 8]));
        let _engine = stream.close();
        assert_eq!(output.callback(4), None);
    }

    #[test]
    fn close_returns_the_engine_that_keeps_its_state() {
        let output = two_devices();
        let (engine, handle) = Engine::new(48000, EngineConfig::default());
        let stream = output
            .open(None, 48000, None, engine, silent_notifier())
            .unwrap();
        handle.swap_snapshot(snapshot(vec![numbered_track()]));
        handle
            .send(TransportCommand::Play {
                range: None,
                start: 0,
            })
            .unwrap();
        output.callback(2).unwrap();
        assert!(output.is_open());
        assert_eq!(output.closed_count(), 0);

        let mut returned = stream.close();
        assert!(!output.is_open());
        assert_eq!(output.closed_count(), 1);
        // 返ってきたエンジンは、続きから再生する。
        let mut out = [0.0_f32; 2];
        returned.process(&mut out, 2);
        assert_eq!(out, [0.0000457763671875, 0.0000457763671875]);
    }

    #[test]
    fn dropping_a_stream_closes_it() {
        let output = two_devices();
        let stream = output
            .open(None, 48000, None, engine(), silent_notifier())
            .unwrap();
        assert!(output.is_open());
        drop(stream);
        assert!(!output.is_open());
        assert_eq!(output.closed_count(), 1);
    }

    #[test]
    fn report_error_notifies_an_open_stream_at_most_once() {
        let output = two_devices();
        assert!(!output.report_error());

        let (notifier, count) = counting_notifier();
        let stream = output.open(None, 48000, None, engine(), notifier).unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 0);
        assert!(output.report_error());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        // 同じストリームには、2 回目は通知しない。
        assert!(!output.report_error());
        assert_eq!(count.load(Ordering::SeqCst), 1);

        // 開き直した新しいストリームには、また 1 回通知する。
        drop(stream);
        let (notifier, count) = counting_notifier();
        let _next = output.open(None, 48000, None, engine(), notifier).unwrap();
        assert!(output.report_error());
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn blocking_again_right_after_a_release_does_not_keep_the_parked_open_waiting() {
        let output = two_devices();
        output.block_opens();
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = {
            let output = output.clone();
            thread::spawn(move || {
                let result = output.open(None, 48000, None, engine(), silent_notifier());
                sender.send(result.is_ok()).unwrap();
            })
        };
        output.wait_until_open_blocked();
        output.release_opens();
        output.block_opens();
        // 解放の前から止まっていた open は、解放の直後に止め直しても再開する (失敗のときだけ 10 秒待つ)。
        let opened = receiver.recv_timeout(std::time::Duration::from_secs(10));
        assert_eq!(opened, Ok(true));
        worker.join().unwrap();
        // 止め直した後の新しい open は止まる。
        let second = {
            let output = output.clone();
            thread::spawn(move || {
                output
                    .open(None, 48000, None, engine(), silent_notifier())
                    .is_ok()
            })
        };
        output.wait_until_open_blocked();
        assert_eq!(output.open_attempts(), 2);
        output.release_opens();
        assert!(second.join().unwrap());
    }

    #[test]
    fn report_error_does_not_reach_a_closed_stream() {
        let output = two_devices();
        let (notifier, count) = counting_notifier();
        let stream = output.open(None, 48000, None, engine(), notifier).unwrap();
        let _engine = stream.close();
        assert!(!output.report_error());
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }
}
