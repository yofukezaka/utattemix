//! 実デバイスのオーディオ出力 (cpal の WASAPI)。
//!
//! 出力は 2 チャンネル、32-bit float で開く。 WASAPI の共有モードは、ストリームの形式を
//! `AUTOCONVERTPCM` で変換するので、デバイスのミックス形式のチャンネル数が 2 でなくても開ける
//! (`cpal-0.18.2\src\host\wasapi\device.rs` の `build_output_stream_raw_inner`)。
//! 開けなかったとき (形式に対応しない、デバイスが外れた、使用中など) は `OpenError::Unusable`。
//!
//! コールバックのクロージャがエンジンを所有し、ロックなしで `Engine::process` を呼ぶ (`EngineHolder`)。
//! ログは出さない。 クロージャは、cpal のスレッドの終わり (`Stream` を捨てたときの `join` の中) か
//! `build_output_stream` の失敗のときに捨てられ、そのときエンジンを `EngineBack` に戻す。
//! どちらもコールバックの外なので、ここでのロックは許される。 `close` と、開けなかったときの
//! `OpenFailure` は、`Stream` を捨てた後に `EngineBack` からエンジンを取り出して返す。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, StreamConfig, SupportedBufferSize};

use crate::engine::Engine;
use crate::output::{
    AudioOutput, DeviceInfo, ErrorNotifier, MAX_OUTPUT_RATE, MIN_OUTPUT_RATE, OpenError,
    OpenFailure, OutputStream, is_valid_output_rate,
};

/// 範囲で報告されたサンプルレートから、一覧に入れる代表的なレート。
const STANDARD_RATES: [u32; 16] = [
    8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000, 176_400,
    192_000, 352_800, 384_000,
];

/// デバイスを有効にする処理を待つ上限。 超えたら開けなかったものとして扱う (ワーカーを止め続けない)。
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(5);

/// 名前が取れなかったデバイスの、エラーの文に使う名前。
const UNKNOWN_DEVICE_NAME: &str = "不明";

/// ストリームを開いている間の cpal のエラーが、デバイスの異常 (ストリームを閉じるべきもの) か。
///
/// 一時的な不具合は、ストリームが動き続けるので異常に数えない。
///
/// - `Xrun`: バッファの不足。 次のコールバックで続く。
/// - `RealtimeDenied`: 優先度が得られなかっただけで、音は出る。
/// - `DeviceChanged`: cpal の doc は「経路が切り替わり、ストリームは自動で付け替えられて動き続ける。
///   作り直しは要らない」とする (`cpal-0.18.2\src\error.rs` の `ErrorKind::DeviceChanged`)。 既定の
///   デバイスのストリームは、システムの既定のデバイスの変更に Windows の音声エンジンが追従する
///   (`src\host\wasapi\device.rs` の `activate_audio_interface_sync` の doc)。 ただし WASAPI では
///   既定のデバイスの変更を `DeviceChanged` でなく `DeviceNotAvailable` か `StreamInvalidated` で
///   報告し (`src\host\wasapi\stream.rs` の `default_device_change_error`)、それらは異常に数える。
pub(crate) fn is_fatal_error_kind(kind: cpal::ErrorKind) -> bool {
    !matches!(
        kind,
        cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied
    )
}

/// 対応するサンプルレートの範囲 (最小, 最大) の並びから、使えるサンプルレート (昇順、重複なし。
/// 8000 Hz 以上 384000 Hz 以下) の一覧を作る。 範囲は、両端と、範囲の中の代表的なレートを入れる。
pub(crate) fn sample_rates_of(ranges: &[(u32, u32)]) -> Vec<u32> {
    let mut rates = Vec::new();
    for &(min, max) in ranges {
        rates.push(min);
        rates.push(max);
        rates.extend(
            STANDARD_RATES
                .iter()
                .copied()
                .filter(|r| (min..=max).contains(r)),
        );
    }
    rates.retain(|rate| (MIN_OUTPUT_RATE..=MAX_OUTPUT_RATE).contains(rate));
    rates.sort_unstable();
    rates.dedup();
    rates
}

/// バッファサイズの範囲 (最小, 最大) の並びを、すべてを含む 1 つの範囲にまとめる。
///
/// 範囲の意味: ハードウェアのオフロードのデバイスでは、報告された上限・下限である。 ソフトウェアの
/// スタックでは、cpal は各サンプルレートについて「そのレートでのデバイスの周期のフレーム数」の
/// `Range { min: n, max: n }` を返すので、和集合は「そのデバイスが受け付ける範囲」ではなく、各レートの
/// 周期の最小から最大までである。 WASAPI の共有モードは、要求したバッファサイズを任意の長さで受け付け
/// (リングバッファの長さだけに効く。 コールバックの周期は変わらない)、UI の選択肢の目安としてこの範囲を
/// 使えば足りるので、実装は変えない (ADR 0011)。
pub(crate) fn buffer_range_of(ranges: &[(u32, u32)]) -> Option<(u32, u32)> {
    let min = ranges.iter().map(|range| range.0).min()?;
    let max = ranges.iter().map(|range| range.1).max()?;
    Some((min, max))
}

fn device_name(device: &cpal::Device) -> Option<String> {
    device
        .description()
        .ok()
        .map(|description| description.name().to_string())
}

/// 実デバイス (cpal の WASAPI) のオーディオ出力。
#[derive(Debug, Default, Clone, Copy)]
pub struct CpalOutput;

impl CpalOutput {
    pub fn new() -> Self {
        Self
    }
}

/// 1 台分の `DeviceInfo`。 名前が取れないデバイスは載せない。
fn describe(device: &cpal::Device, default_id: Option<&cpal::DeviceId>) -> Option<DeviceInfo> {
    let name = device_name(device)?;
    let is_default = default_id.is_some() && device.id().ok().as_ref() == default_id;
    let configs: Vec<_> = device
        .supported_output_configs()
        .map(|configs| {
            configs
                .filter(|config| config.sample_format() == SampleFormat::F32)
                .collect()
        })
        .unwrap_or_default();
    let rate_ranges: Vec<(u32, u32)> = configs
        .iter()
        .map(|config| (config.min_sample_rate(), config.max_sample_rate()))
        .collect();
    let buffer_ranges: Vec<(u32, u32)> = configs
        .iter()
        .filter_map(|config| match config.buffer_size() {
            SupportedBufferSize::Range { min, max } => Some((*min, *max)),
            SupportedBufferSize::Unknown => None,
        })
        .collect();
    let default_config = device.default_output_config().ok();
    let default_sample_rate = default_config
        .as_ref()
        .map_or(0, cpal::SupportedStreamConfig::sample_rate);
    let default_buffer = default_config
        .as_ref()
        .map_or(0, |config| match config.buffer_size() {
            SupportedBufferSize::Range { min, .. } => *min,
            SupportedBufferSize::Unknown => 0,
        });
    Some(DeviceInfo {
        name,
        is_default,
        sample_rates: sample_rates_of(&rate_ranges),
        buffer_range: buffer_range_of(&buffer_ranges),
        default_sample_rate,
        default_buffer,
    })
}

/// 名前のデバイス、なければシステムの既定のデバイス、それもなければ最初のデバイス。
fn find_device(host: &cpal::Host, wanted: Option<&str>) -> Option<(cpal::Device, String)> {
    let devices: Vec<cpal::Device> = host
        .output_devices()
        .map(Iterator::collect)
        .unwrap_or_default();
    let named = wanted.and_then(|wanted| {
        devices
            .iter()
            .find(|device| device_name(device).as_deref() == Some(wanted))
            .cloned()
    });
    let device = named
        .or_else(|| host.default_output_device())
        .or_else(|| devices.into_iter().next())?;
    let name = device_name(&device).unwrap_or_else(|| UNKNOWN_DEVICE_NAME.to_string());
    Some((device, name))
}

impl AudioOutput for CpalOutput {
    fn devices(&self) -> Vec<DeviceInfo> {
        let host = cpal::default_host();
        let default_id = host
            .default_output_device()
            .and_then(|device| device.id().ok());
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        devices
            .filter_map(|device| describe(&device, default_id.as_ref()))
            .collect()
    }

    fn open(
        &self,
        device: Option<&str>,
        rate: u32,
        buffer: Option<u32>,
        engine: Engine,
        on_error: ErrorNotifier,
    ) -> Result<Box<dyn OutputStream>, Box<OpenFailure>> {
        let host = cpal::default_host();
        let Some((device, name)) = find_device(&host, device) else {
            return Err(Box::new(OpenFailure {
                error: OpenError::NoDevice,
                engine,
            }));
        };
        let (mut holder, back) = EngineHolder::new(engine);
        let unusable = |back: &Mutex<Option<Engine>>| {
            Box::new(OpenFailure {
                error: OpenError::Unusable { name: name.clone() },
                engine: take_back(back),
            })
        };
        if !is_valid_output_rate(rate) {
            // コールバックのクロージャをまだ作っていない。 ここで置き場に戻す。
            drop(holder);
            return Err(unusable(&back));
        }

        let config = StreamConfig {
            channels: 2,
            sample_rate: rate,
            buffer_size: buffer.map_or(BufferSize::Default, BufferSize::Fixed),
        };
        let notified = AtomicBool::new(false);
        let built = device.build_output_stream::<f32, _, _>(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| holder.fill(data),
            move |error: cpal::Error| {
                if is_fatal_error_kind(error.kind()) && !notified.swap(true, Ordering::SeqCst) {
                    on_error();
                }
            },
            Some(ACTIVATION_TIMEOUT),
        );
        let stream = match built {
            Ok(stream) => stream,
            Err(_) => return Err(unusable(&back)),
        };
        if stream.play().is_err() {
            // ストリームを捨てて (コールバックのスレッドが終わって) から、エンジンを取り戻す。
            drop(stream);
            return Err(unusable(&back));
        }
        Ok(Box::new(CpalStream {
            stream: Some(stream),
            back,
            device_name: name,
            rate,
        }))
    }
}

/// エンジンを受け渡す置き場 (コールバックを持つ側が捨てられたとき、エンジンが戻ってくる)。
type EngineBack = Arc<Mutex<Option<Engine>>>;

/// コールバックのクロージャが所有するエンジン。 コールバックはロックなしで使う。 捨てられると (cpal の
/// スレッドの終わり、または `build_output_stream` の失敗。 どちらもコールバックの外) エンジンを `back` に戻す。
struct EngineHolder {
    engine: Option<Engine>,
    back: EngineBack,
}

impl EngineHolder {
    fn new(engine: Engine) -> (Self, EngineBack) {
        let back: EngineBack = Arc::new(Mutex::new(None));
        (
            Self {
                engine: Some(engine),
                back: Arc::clone(&back),
            },
            back,
        )
    }

    /// オーディオコールバック。 ロックを取らず、確保もしない。
    fn fill(&mut self, data: &mut [f32]) {
        match self.engine.as_mut() {
            Some(engine) => engine.process(data, 2),
            None => data.fill(0.0),
        }
    }
}

impl Drop for EngineHolder {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.take() {
            *self.back.lock().unwrap_or_else(PoisonError::into_inner) = Some(engine);
        }
    }
}

/// `back` に戻ってきたエンジンを取り出す (コールバックを持つ側が捨てられた後に呼ぶ)。
fn take_back(back: &Mutex<Option<Engine>>) -> Engine {
    back.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .expect("the engine returns to the back slot when the callback side is dropped")
}

struct CpalStream {
    /// `close` で捨てるまで `Some`。 捨てると、コールバックのスレッドが終わる。
    stream: Option<cpal::Stream>,
    back: EngineBack,
    device_name: String,
    rate: u32,
}

impl OutputStream for CpalStream {
    fn device_name(&self) -> &str {
        &self.device_name
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn close(mut self: Box<Self>) -> Engine {
        // ストリームを捨てると、コールバックのスレッドを止めて待つ。 その後にエンジンを取り出す。
        drop(self.stream.take());
        take_back(&self.back)
    }
}

#[cfg(test)]
mod tests {
    // 番号付きの信号の値 (例: 0.0000457763671875) をそのまま literal で書く
    #![allow(clippy::excessive_precision)]

    use cpal::ErrorKind;

    use super::*;

    #[test]
    fn xrun_device_changed_and_realtime_denied_are_not_fatal() {
        assert!(!is_fatal_error_kind(ErrorKind::Xrun));
        assert!(!is_fatal_error_kind(ErrorKind::DeviceChanged));
        assert!(!is_fatal_error_kind(ErrorKind::RealtimeDenied));
    }

    #[test]
    fn device_loss_and_invalidation_are_fatal() {
        assert!(is_fatal_error_kind(ErrorKind::DeviceNotAvailable));
        assert!(is_fatal_error_kind(ErrorKind::StreamInvalidated));
        assert!(is_fatal_error_kind(ErrorKind::BackendError));
        assert!(is_fatal_error_kind(ErrorKind::DeviceBusy));
        assert!(is_fatal_error_kind(ErrorKind::Other));
    }

    #[test]
    fn single_rates_are_sorted_and_deduplicated() {
        assert_eq!(
            sample_rates_of(&[(48000, 48000), (44100, 44100), (48000, 48000)]),
            vec![44100, 48000]
        );
    }

    #[test]
    fn rates_outside_8000_to_384000_are_dropped_on_both_sides_of_each_edge() {
        assert_eq!(
            sample_rates_of(&[
                (5512, 5512),
                (7999, 7999),
                (8000, 8000),
                (384_000, 384_000),
                (384_001, 384_001),
                (705_600, 705_600),
            ]),
            vec![8000, 384_000]
        );
    }

    #[test]
    fn a_wide_range_lists_the_standard_rates_inside_it() {
        assert_eq!(
            sample_rates_of(&[(8000, 384_000)]),
            vec![
                8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000,
                176_400, 192_000, 352_800, 384_000
            ]
        );
    }

    #[test]
    fn a_range_includes_its_own_ends_and_the_standard_rates_between_them() {
        assert_eq!(
            sample_rates_of(&[(30000, 50000)]),
            vec![30000, 32000, 44100, 48000, 50000]
        );
    }

    #[test]
    fn buffer_ranges_are_merged_into_one_covering_range() {
        assert_eq!(buffer_range_of(&[]), None);
        assert_eq!(buffer_range_of(&[(480, 480)]), Some((480, 480)));
        assert_eq!(
            buffer_range_of(&[(256, 256), (128, 512), (300, 400)]),
            Some((128, 512))
        );
    }

    // ---- エンジンの受け渡し (コールバックの中でロックを取らない) ----

    fn playing_engine() -> (Engine, crate::engine::EngineHandle) {
        let (engine, handle) = Engine::new(48000, crate::engine::EngineConfig::default());
        handle.swap_snapshot(crate::test_support::snapshot(vec![
            crate::test_support::numbered_track(),
        ]));
        handle
            .send(crate::transport::TransportCommand::Play {
                range: None,
                start: 0,
            })
            .unwrap();
        (engine, handle)
    }

    #[test]
    fn holder_fill_runs_the_engine_with_two_channels() {
        let (engine, handle) = playing_engine();
        let (mut holder, _back) = EngineHolder::new(engine);
        let mut out = [0.0_f32; 4];
        holder.fill(&mut out);
        assert_eq!(
            out,
            [
                0.0000152587890625,
                0.0000152587890625,
                0.000030517578125,
                0.000030517578125
            ]
        );
        assert_eq!(handle.position(), 2);
    }

    #[test]
    fn dropping_the_holder_returns_the_engine_with_its_state() {
        let (engine, handle) = playing_engine();
        let (mut holder, back) = EngineHolder::new(engine);
        holder.fill(&mut [0.0_f32; 4]);
        assert!(back.lock().unwrap().is_none());
        drop(holder);
        assert!(back.lock().unwrap().is_some());
        let mut returned = take_back(&back);
        let mut out = [0.0_f32; 2];
        returned.process(&mut out, 2);
        assert_eq!(out, [0.0000457763671875, 0.0000457763671875]);
        assert_eq!(handle.position(), 3);
    }

    #[test]
    fn dropping_a_holder_that_never_ran_returns_the_engine_too() {
        let (engine, _handle) = Engine::new(48000, crate::engine::EngineConfig::default());
        let (holder, back) = EngineHolder::new(engine);
        drop(holder);
        assert!(back.lock().unwrap().is_some());
    }
}
