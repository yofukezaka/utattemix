//! オーディオ出力の制御用のワーカー。
//!
//! デバイスの一覧の取得と、ストリームを開く・閉じる操作は、UI スレッドで行わず、このワーカーで要求を
//! 受けた順に 1 つずつ行う (アプリの起動時の最初の 1 回だけは、ウィンドウを出す前の起動処理として
//! UI スレッドで同じ処理を呼ぶ)。 結果は `Outcome` で UI (`Session`) に返す。
//!
//! ストリームを開いている間、エンジン (`Engine`) はストリームが持つ。 閉じるとワーカーに戻り、開き直すまで
//! ワーカーが持つ。 開き直しのたびにデバイスを探し直し、設定と合わせて開くデバイス・サンプルレート・
//! バッファサイズを決める (`resolve_output`)。 サンプルレートが変わるときは、出力のフレーム番号で持つ値
//! (再生位置・再生の開始位置・再生の範囲) を新しいレートに変換して、エンジンに戻す。
//!
//! ストリームを開く直前に、リサンプルが要るトラックのリサンプラーをエンジンに渡し (開いた最初のコールバックから
//! 鳴らすため)、閉じた古いストリームが残した異常の知らせを捨てる (新しいストリームのものと取り違えないため)。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use vox_engine::{
    AudioOutput, DeviceInfo, Engine, EngineHandle, EngineMessage, ErrorNotifier, OpenError,
    OpenFailure, OutputStream, Resampler, ResamplerDelivery, StreamLayer, Transport,
    TransportCommand, TransportState,
};
use vox_model::{Seconds, TrackId};

use crate::audio_settings::{
    AudioSettings, BufferChoice, DeviceChoice, RateChoice, ResolvedOutput, resolve_output,
};
use crate::playback::seconds_to_frames;

/// ストリームを開いていない間の出力のサンプルレートのうち、出力デバイスが 1 つもない場合と、決めたレートが
/// 範囲の外の場合の値。
pub(crate) const FALLBACK_CLOSED_RATE: u32 = 48000;

/// リサンプラーの受け渡しを送ったときの、トラックの入力の版番号・トラックのレート・出力のレート。
pub(crate) type DeliveryKey = (u64, u32, u32);

/// リサンプラーを作る (vox-core でリサンプラーを作る唯一の場所)。 `built` は、作った累計を数える口
/// (`Playback` ごとに 1 つ。 出力のワーカーとも共有する。 テストが「作らなかった」ことを確かめるのに使う)。
pub(crate) fn build_resampler(
    built: &AtomicU64,
    track_rate: u32,
    output_rate: u32,
    channels: u16,
) -> Box<Resampler> {
    built.fetch_add(1, Ordering::Relaxed);
    Box::new(Resampler::new(track_rate, output_rate, channels))
}

/// トラックが、出力のサンプルレート `output_rate` でリサンプラーを要るか。 チャンネル数が 1 か 2 で、
/// トラックのレートが 0 でなく、出力と違うとき。
pub(crate) fn needs_resampler(track_rate: u32, channels: u16, output_rate: u32) -> bool {
    track_rate != 0 && track_rate != output_rate && (1..=2).contains(&channels)
}

/// 出力のフレーム番号 `frame` を、レート `from` から `to` に変換する。
///
/// `frame × to` を整数 (128 bit) で求めて `from` で割り、商を四捨五入する (小数部がちょうど 0.5 のときは
/// 0 から遠い方に丸める)。 比を先に浮動小数点数で求めない。 `from` が 0 なら `frame` のまま。
pub(crate) fn convert_frames(frame: u64, from: u32, to: u32) -> u64 {
    if from == 0 || from == to {
        return frame;
    }
    let from = u128::from(from);
    let scaled = u128::from(frame) * u128::from(to);
    let quotient = scaled / from;
    let rounded = if (scaled % from) * 2 >= from {
        quotient + 1
    } else {
        quotient
    };
    u64::try_from(rounded).unwrap_or(u64::MAX)
}

/// 秒のループ範囲を、出力のレート `rate` のフレーム番号にする。 範囲なし、または丸めた後に始めが終わり以降になった
/// (空になった) ときは `None`。
pub(crate) fn loop_range_frames(
    range: Option<(Seconds, Seconds)>,
    rate: u32,
) -> Option<(u64, u64)> {
    let (from, to) = range?;
    let (from, to) = (seconds_to_frames(from, rate), seconds_to_frames(to, rate));
    (from < to).then_some((from, to))
}

/// トランスポートの状態のフレーム番号 (再生位置・再生の開始位置・再生の範囲) を、レート `from` から `to` に変換する。
/// ループ範囲 (`loop_range`) は変換せず、古いレートの値のまま残る。 呼び出し側が、秒の正本から新しいレートで作り直す
/// (`loop_range_frames`)。
pub(crate) fn convert_state(state: TransportState, from: u32, to: u32) -> TransportState {
    TransportState {
        position: convert_frames(state.position, from, to),
        play_start: convert_frames(state.play_start, from, to),
        range: state
            .range
            .map(|(a, b)| (convert_frames(a, from, to), convert_frames(b, from, to))),
        ..state
    }
}

/// 設定と出力デバイスの一覧からの結果に対する、ストリームを開いていない間の出力のサンプルレート。
/// 開けるならそのレート。 デバイスが 1 つもない場合と、決めたレートが範囲の外の場合は 48000。
pub(crate) fn closed_rate_of(resolved: &Result<ResolvedOutput, OpenError>) -> u32 {
    resolved
        .as_ref()
        .map_or(FALLBACK_CLOSED_RATE, |output| output.rate)
}

/// ワーカーが受ける要求。
pub(crate) enum Request {
    /// 設定どおりにストリームを開き直す (開いていれば閉じてから)。 起動時の最初の 1 回もこれ。
    Reopen(ReopenRequest),
    /// デバイスのエラーなどで、開いているストリームを閉じる。
    Close,
    /// デバイスの一覧を取り直す。
    RefreshDevices,
}

/// ストリームを開き直す要求。
pub(crate) struct ReopenRequest {
    pub(crate) settings: AudioSettings,
    /// 歌ってみたボーカルのトラックのサンプルレート (「ボーカル音源に合わせる」の合わせ先)。
    pub(crate) cover_rate: Option<u32>,
    /// ストリームを開いていないときに、エンジンに戻すトランスポートの状態 (`frame_rate` でのフレーム番号)。
    /// ストリームが開いているときは、エンジンから取り出した状態を使う。
    pub(crate) state: TransportState,
    /// ループ範囲 (秒。 正本)。 `state` のループ範囲は使わず、ここから、開き直したレートで作り直してエンジンに戻す。
    pub(crate) loop_range: Option<(Seconds, Seconds)>,
    pub(crate) frame_rate: u32,
    /// UI が送れずに手元に残していた操作 (今のストリームのレートでのフレーム番号)。 ストリームが開いて
    /// いるとき、閉じた後のエンジンに、送った操作の後に続けて取り込ませる。
    pub(crate) pending_transport: Vec<TransportCommand>,
    /// 前の開き直しの結果をまだ受け取らないうちに出した要求か。 この場合、`state` は前の結果を反映していない
    /// 古い写しなので、前の開き直しが失敗していれば、失敗で止まった状態を基準にする。
    pub(crate) chained: bool,
    /// 再生用スナップショットのトラック。 開き直したレートでリサンプルが要るトラックのリサンプラーを、
    /// ストリームを開く前にワーカーがエンジンへ渡す (開いた直後の最初のコールバックから鳴らすため)。
    pub(crate) tracks: Vec<TrackToResample>,
}

/// リサンプラーを作るための、再生用スナップショットのトラックの値。
pub(crate) struct TrackToResample {
    pub(crate) track: TrackId,
    pub(crate) input_version: u64,
    pub(crate) track_rate: u32,
    pub(crate) channels: u16,
}

/// 要求 1 件ごとに、ワーカーが返す結果。
pub(crate) enum Outcome {
    Opened(Opened),
    OpenFailed(OpenFailed),
    Closed,
    Devices(Vec<DeviceInfo>),
}

/// ストリームを開けた。
pub(crate) struct Opened {
    pub(crate) resolved: ResolvedOutput,
    /// 実際に開いたデバイスの名前。
    pub(crate) device_name: String,
    pub(crate) rate: u32,
    /// このストリームの通し番号 (デバイスのエラーの通知がどのストリームのものかを見分ける)。
    pub(crate) serial: u64,
    /// エンジンに戻した、トランスポートの状態 (`rate` でのフレーム番号)。
    pub(crate) state: TransportState,
    pub(crate) devices: Vec<DeviceInfo>,
    /// ワーカーがエンジンに渡したリサンプラーの受け渡し (トラックと、そのときの値)。
    pub(crate) delivered: Vec<(TrackId, DeliveryKey)>,
    /// ワーカーが渡した分を含む、エンジンのキューに送ったメッセージの累計。
    pub(crate) pushed: u64,
    /// そのうち、最後のトランスポートの操作までの累計 (これだけ取り込めば、送った操作はすべて反映済み)。
    pub(crate) transport_pushed: u64,
}

/// ストリームを開けなかった。 ストリームは開いていない状態になる。
pub(crate) struct OpenFailed {
    pub(crate) error: OpenError,
    /// 開こうとしたときの、サンプルレートの選択 (結果を受け取るまでに設定が変わっても、試した値を残す)。
    pub(crate) tried_rate: RateChoice,
    /// 開こうとしたときの、バッファサイズの選択。
    pub(crate) tried_buffer: BufferChoice,
    /// 開いていない間の出力のサンプルレート。
    pub(crate) closed_rate: u32,
    /// トランスポートの状態 (`closed_rate` でのフレーム番号。 再生は止まっている)。
    pub(crate) state: TransportState,
    pub(crate) devices: Vec<DeviceInfo>,
}

/// ワーカーが持つ、オーディオ出力の制御の状態。
pub(crate) struct OutputController {
    output: Arc<dyn AudioOutput>,
    /// エンジンの操作口。 リサンプラーを渡し、開き直す前のストリームが残した異常の知らせを捨てるために使う。
    handle: Arc<EngineHandle>,
    /// ストリームを開いていない間のエンジン。
    engine: Option<Engine>,
    stream: Option<Box<dyn OutputStream>>,
    /// エンジンの出力のサンプルレート。
    engine_rate: u32,
    /// 開いているストリームのサンプルレート。
    stream_rate: u32,
    attempts: Arc<AtomicUsize>,
    /// 直前の開き直しが失敗したときの、止まった状態と、そのフレーム番号のレート。 成功したら消す。
    failed_state: Option<(TransportState, u32)>,
    serial: u64,
    /// デバイスのエラーの通知の置き場 (値はエラーを報告したストリームの通し番号。 0 はなし)。
    error_flag: Arc<AtomicU64>,
    /// 作ったリサンプラーの累計の数え口 (`build_resampler`。 `Playback` と共有する)。
    resamplers_built: Arc<AtomicU64>,
}

impl OutputController {
    pub(crate) fn new(
        output: Arc<dyn AudioOutput>,
        engine: Engine,
        handle: Arc<EngineHandle>,
        engine_rate: u32,
        attempts: Arc<AtomicUsize>,
        error_flag: Arc<AtomicU64>,
        resamplers_built: Arc<AtomicU64>,
    ) -> OutputController {
        OutputController {
            output,
            handle,
            engine: Some(engine),
            stream: None,
            engine_rate,
            stream_rate: engine_rate,
            attempts,
            failed_state: None,
            serial: 0,
            error_flag,
            resamplers_built,
        }
    }

    pub(crate) fn handle(&mut self, request: Request) -> Outcome {
        match request {
            Request::Reopen(request) => self.reopen(request),
            Request::Close => {
                self.close();
                Outcome::Closed
            }
            Request::RefreshDevices => Outcome::Devices(self.output.devices()),
        }
    }

    /// 開いているストリームを閉じる。 エンジンに、UI が送っていた操作を取り込ませる。
    fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            self.engine = Some(stream.close());
        }
        if let Some(engine) = self.engine.as_mut() {
            engine.process(&mut [], 2);
        }
    }

    fn reopen(&mut self, request: ReopenRequest) -> Outcome {
        let ReopenRequest {
            settings,
            cover_rate,
            state,
            loop_range,
            frame_rate,
            pending_transport,
            chained,
            tracks,
        } = request;
        let tried_rate = settings.rate;
        let tried_buffer = settings.buffer;

        // ストリームを閉じ、エンジンの今の状態 (閉じた時点の再生位置など) を取り出す。 ストリームが
        // 開いていなければ、UI が持つ状態を使う。
        let was_open = self.stream.is_some();
        self.close();
        // 開き直す前のストリームが残した異常の知らせは、新しいストリームのものと取り違えないよう捨てる
        // (開き直しの間は UI が取り出さないので、取り合いにならない)
        while self.handle.try_recv_error().is_some() {}
        let Some(mut engine) = self.engine.take() else {
            // エンジンがない (ありえない) ときは、開けないものとして扱う
            return Outcome::OpenFailed(OpenFailed {
                error: OpenError::NoDevice,
                tried_rate,
                tried_buffer,
                closed_rate: FALLBACK_CLOSED_RATE,
                state: TransportState {
                    playing: false,
                    ..state
                },
                devices: self.output.devices(),
            });
        };
        // UI が送れずに手元に残していた操作は、取り出した状態に順に当てる (キューには送らない)
        let (mut state, state_rate) = if was_open {
            (engine.transport_state(), self.stream_rate)
        } else if let Some(failed) = self.failed_state.filter(|_| chained) {
            failed
        } else {
            (state, frame_rate)
        };
        if was_open || chained {
            let mut transport = Transport::default();
            transport.restore(state);
            for command in pending_transport {
                transport.apply(command);
            }
            state = transport.state();
        }

        let devices = self.output.devices();
        let resolved = resolve_output(&settings, &devices, cover_rate);
        let closed_rate = closed_rate_of(&resolved);
        let resolved = match resolved {
            Ok(resolved) => resolved,
            Err(error) => {
                self.engine = Some(engine);
                let state = stopped(TransportState {
                    loop_range: loop_range_frames(loop_range, closed_rate),
                    ..convert_state(state, state_rate, closed_rate)
                });
                self.failed_state = Some((state, closed_rate));
                return Outcome::OpenFailed(OpenFailed {
                    error,
                    tried_rate,
                    tried_buffer,
                    closed_rate,
                    state,
                    devices,
                });
            }
        };

        let rate = resolved.rate;
        let state = TransportState {
            loop_range: loop_range_frames(loop_range, rate),
            ..convert_state(state, state_rate, rate)
        };
        if self.engine_rate != rate {
            engine.set_output_rate(rate);
            self.engine_rate = rate;
        }
        engine.restore_transport(state);
        let transport_pushed = self.handle.processed_messages();
        let (delivered, pushed) = self.deliver_resamplers(&mut engine, tracks, rate);

        self.attempts.fetch_add(1, Ordering::SeqCst);
        self.serial += 1;
        let serial = self.serial;
        let flag = Arc::clone(&self.error_flag);
        let notifier: ErrorNotifier = Arc::new(move || flag.store(serial, Ordering::SeqCst));
        // 名前は、設定で選んだデバイスが一覧にあるときだけ渡す。 「システムの既定のデバイス」は、同じ名前の
        // 別のデバイスを開かないよう、名前を渡さない
        let device = match &settings.device {
            DeviceChoice::Named(name) if *name == resolved.device => Some(name.as_str()),
            _ => None,
        };
        match self
            .output
            .open(device, rate, resolved.buffer, engine, notifier)
        {
            Ok(stream) => {
                self.failed_state = None;
                let device_name = stream.device_name().to_string();
                self.stream_rate = rate;
                self.stream = Some(stream);
                Outcome::Opened(Opened {
                    resolved,
                    device_name,
                    rate,
                    serial,
                    state,
                    devices,
                    delivered,
                    pushed,
                    transport_pushed,
                })
            }
            Err(failure) => {
                let OpenFailure { error, engine } = *failure;
                self.engine = Some(engine);
                self.failed_state = Some((stopped(state), rate));
                Outcome::OpenFailed(OpenFailed {
                    error,
                    tried_rate,
                    tried_buffer,
                    closed_rate: rate,
                    state: stopped(state),
                    devices,
                })
            }
        }
    }
}

impl OutputController {
    /// `rate` でリサンプラーが要るトラックに、リサンプラーと予備を作ってエンジンのキューに送り、エンジンに
    /// 取り込ませる。 キューが満杯で送れなかったトラックは渡さない (UI が後で渡す)。 渡したトラックの
    /// 値と、キューに送ったメッセージの累計を返す。
    fn deliver_resamplers(
        &self,
        engine: &mut Engine,
        tracks: Vec<TrackToResample>,
        rate: u32,
    ) -> (Vec<(TrackId, DeliveryKey)>, u64) {
        let base = self.handle.processed_messages();
        let mut delivered = Vec::new();
        for source in tracks {
            if !needs_resampler(source.track_rate, source.channels, rate) {
                continue;
            }
            let message = EngineMessage::Resamplers(ResamplerDelivery {
                track: source.track,
                layer: StreamLayer::Corrected,
                input_version: source.input_version,
                track_rate: source.track_rate,
                output_rate: rate,
                active: Some(build_resampler(
                    &self.resamplers_built,
                    source.track_rate,
                    rate,
                    source.channels,
                )),
                spare: Some(build_resampler(
                    &self.resamplers_built,
                    source.track_rate,
                    rate,
                    source.channels,
                )),
            });
            if self.handle.send_message(message).is_err() {
                break;
            }
            delivered.push((
                source.track,
                (source.input_version, source.track_rate, rate),
            ));
        }
        if !delivered.is_empty() {
            engine.process(&mut [], 2);
        }
        let pushed = base + delivered.len() as u64;
        (delivered, pushed)
    }
}

/// 再生を止めた状態にする。
fn stopped(state: TransportState) -> TransportState {
    TransportState {
        playing: false,
        ..state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convert_frames_rounds_half_away_from_zero() {
        // 30000 × 44100 ÷ 48000 = 27562.5 は切り上がる
        assert_eq!(convert_frames(30000, 48000, 44100), 27563);
        // 1004 × 44100 ÷ 48000 = 922.425 は切り下がる、1003 × 44100 ÷ 48000 = 921.50625 は切り上がる
        assert_eq!(convert_frames(1004, 48000, 44100), 922);
        assert_eq!(convert_frames(1003, 48000, 44100), 922);
        // 1024 × 44100 ÷ 48000 = 940.8
        assert_eq!(convert_frames(1024, 48000, 44100), 941);
        // 1280 × 44100 ÷ 48000 = 1176 ちょうど
        assert_eq!(convert_frames(1280, 48000, 44100), 1176);
        // 24000 × 44100 ÷ 48000 = 22050 ちょうど
        assert_eq!(convert_frames(24000, 48000, 44100), 22050);
    }

    #[test]
    fn convert_frames_keeps_the_value_when_the_rates_are_equal_or_zero() {
        assert_eq!(convert_frames(12345, 48000, 48000), 12345);
        assert_eq!(convert_frames(12345, 0, 44100), 12345);
        assert_eq!(convert_frames(0, 48000, 44100), 0);
    }

    #[test]
    fn convert_frames_does_not_overflow_for_a_long_project_at_the_highest_rate() {
        // 10 分 (28800000 フレーム、48000 Hz) を 384000 Hz に変換すると 8 倍
        assert_eq!(convert_frames(28_800_000, 48000, 384_000), 230_400_000);
        assert_eq!(convert_frames(u64::MAX, 1, 384_000), u64::MAX);
    }

    #[test]
    fn convert_state_converts_every_frame_value_and_keeps_the_flags() {
        let state = TransportState {
            playing: true,
            position: 30000,
            play_start: 24000,
            range: Some((24000, 36000)),
            looping: true,
            loop_range: None,
        };
        assert_eq!(
            convert_state(state, 48000, 44100),
            TransportState {
                playing: true,
                position: 27563,
                play_start: 22050,
                range: Some((22050, 33075)),
                looping: true,
                loop_range: None,
            }
        );
    }
}
