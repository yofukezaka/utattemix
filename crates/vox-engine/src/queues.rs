//! UI とエンジンの間で受け渡す値の型 (UI → エンジンのメッセージと、エンジン → UI のエラー)。

use std::fmt;

use rtrb::{Producer, PushError};

use crate::resample::{ResamplerDelivery, ResamplerReuse};
use crate::transport::TransportCommand;

/// UI からエンジンへ、キュー (rtrb) で送る 1 件。 送った順にエンジンが取り出す。
pub enum EngineMessage {
    /// トランスポートの操作。
    Transport(TransportCommand),
    /// トラックのリサンプラーと予備の受け渡し。
    Resamplers(ResamplerDelivery),
    /// エンジンが持っているリサンプラーを、新しい入力の版番号の流れに使い回す指示。
    ReuseResamplers(ResamplerReuse),
}

impl fmt::Debug for EngineMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineMessage::Transport(command) => f.debug_tuple("Transport").field(command).finish(),
            EngineMessage::Resamplers(delivery) => f
                .debug_struct("Resamplers")
                .field("track", &delivery.track)
                .field("input_version", &delivery.input_version)
                .field("track_rate", &delivery.track_rate)
                .field("output_rate", &delivery.output_rate)
                .field("active", &delivery.active.is_some())
                .field("spare", &delivery.spare.is_some())
                .finish(),
            EngineMessage::ReuseResamplers(reuse) => {
                f.debug_tuple("ReuseResamplers").field(reuse).finish()
            }
        }
    }
}

/// オーディオコールバックの異常。 エラーのキューで UI に知らせる (1 回の異常につき 1 件)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineError {
    /// 出力のバッファのチャンネル数が 2 でない。
    WrongChannels,
    /// 出力のフレーム数が上限 (`MAX_CALLBACK_FRAMES`) を超える。
    TooManyFrames,
    /// リサンプラーに必要な入力のフレーム数が入力のバッファの大きさを超える。
    ResamplerInputOverflow,
}

/// エンジン (オーディオコールバック) 側の、エラーのキューの送り口。
///
/// キューが満杯で送れない知らせは、事前に確保した 1 件分の保留の場所に置き、次のコールバックで
/// 送り直す。 保留の場所にすでに知らせがあれば、新しい知らせは捨てる (UI が最初の知らせでストリームを
/// 閉じるため、閉じるまでに 2 件目は要らない)。
pub(crate) struct ErrorSender {
    producer: Producer<EngineError>,
    pending: Option<EngineError>,
}

impl ErrorSender {
    pub(crate) fn new(producer: Producer<EngineError>) -> Self {
        Self {
            producer,
            pending: None,
        }
    }

    /// 保留の場所の知らせを、キューへ送り直す。
    pub(crate) fn flush(&mut self) {
        if let Some(error) = self.pending.take()
            && let Err(PushError::Full(error)) = self.producer.push(error)
        {
            self.pending = Some(error);
        }
    }

    /// 異常 1 回につき 1 回呼ぶ。
    pub(crate) fn report(&mut self, error: EngineError) {
        self.flush();
        if self.pending.is_some() {
            return;
        }
        if let Err(PushError::Full(error)) = self.producer.push(error) {
            self.pending = Some(error);
        }
    }
}
