//! デコーダーの共通の口。 形式を判定し、`DecodeSink` にサンプルを渡す。

use std::io::{self, Read, Seek, SeekFrom};

use crate::error::{DecodeError, LoadError, SinkError};
use crate::{symphonia_decoder, wav};

/// 音声の形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

/// 読み取りと位置の移動ができる入力。
///
/// symphonia の `MediaSource` に包むため `Send + Sync` を要求する (デコードは呼び出したスレッドの中で完結する)。
pub trait ReadSeek: Read + Seek + Send + Sync {}
impl<T: Read + Seek + Send + Sync> ReadSeek for T {}

/// デコード結果の受け手。
pub trait DecodeSink {
    /// 形式が分かった時点で 1 回呼ぶ。 ここで形式の検査を行える。
    fn format(&mut self, f: AudioFormat) -> Result<(), SinkError>;
    /// インターリーブした 32-bit float のサンプルを渡す。 `bytes_read` は元ファイルを読み終えたバイト位置。
    fn samples(&mut self, interleaved: &[f32], bytes_read: u64) -> Result<(), SinkError>;
    /// キャンセルが要求されていれば `Err(SinkError::Cancelled)` を返す。 デコーダーは時間のかかる前処理の途中で呼ぶ。
    /// `format` の前にも呼ばれうる。 既定の実装は常に `Ok(())` (キャンセルしない)。
    fn check_cancel(&mut self) -> Result<(), SinkError> {
        Ok(())
    }
}

/// 音声ファイルのデコーダー。
///
/// 実装が守る契約:
/// - 対応しない形式は、`sink.format` を呼ぶ前に `DecodeError::Unsupported` を返す (サンプルをデコードしない)。
/// - チャンネル数 0 の形式は、`sink.format` を呼ぶ前に弾く (`Unsupported` か `Corrupt`)。
/// - `sink.format` は形式が分かった時点で 1 回だけ呼び、`sink.samples` はその後にだけ呼ぶ。
/// - `sink.samples` の `bytes_read` は、元ファイルの読み取り位置 (バイト) とし、減らさず `len` 以下にする。
/// - `sink.check_cancel` は `sink.format` の前にも呼んでよい。
/// - `sink.check_cancel` が `Err` を返したら、それ以上読まずに `DecodeError::Sink` でそのエラーを返す。
pub trait Decoder: Send + Sync {
    /// `src` の先頭からデコードする。 `len` は元ファイルのバイト数。
    fn decode(
        &self,
        src: &mut dyn ReadSeek,
        len: u64,
        sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError>;
}

/// WAV は自前のパーサー、それ以外は symphonia で読む既定のデコーダー。
pub struct DefaultDecoder;

impl Decoder for DefaultDecoder {
    fn decode(
        &self,
        src: &mut dyn ReadSeek,
        len: u64,
        sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError> {
        if is_wav(src)? {
            wav::decode_wav(src, len, sink)
        } else {
            symphonia_decoder::decode_symphonia(src, len, sink)
        }
    }
}

/// 先頭 12 バイトが `RIFF`….`WAVE` かを調べ、読み位置を先頭に戻す。 内容で判定し、拡張子は使わない。
fn is_wav(src: &mut dyn ReadSeek) -> Result<bool, DecodeError> {
    let mut head = [0u8; 12];
    let mut filled = 0;
    while filled < head.len() {
        match src.read(&mut head[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(DecodeError::Io(e)),
        }
    }
    src.seek(SeekFrom::Start(0))?;
    Ok(filled == head.len() && &head[0..4] == b"RIFF" && &head[8..12] == b"WAVE")
}

/// 受け付けるサンプルレートの下限と上限 (Hz)。
pub(crate) const MIN_SAMPLE_RATE: u32 = 8000;
pub(crate) const MAX_SAMPLE_RATE: u32 = 384000;

/// 形式の検査。 チャンネル数 0 は `DecodeFailed`、3 以上は `UnsupportedChannels`、
/// サンプルレートが 8000 Hz 以上 384000 Hz 以下の外なら `UnsupportedSampleRate`。 この順に確かめる。
pub fn check_format(file_name: &str, f: &AudioFormat) -> Result<(), LoadError> {
    if f.channels == 0 {
        return Err(LoadError::DecodeFailed {
            file_name: file_name.to_string(),
        });
    }
    if f.channels > 2 {
        return Err(LoadError::UnsupportedChannels {
            file_name: file_name.to_string(),
            channels: f.channels,
        });
    }
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&f.sample_rate) {
        return Err(LoadError::UnsupportedSampleRate {
            file_name: file_name.to_string(),
            sample_rate: f.sample_rate,
        });
    }
    Ok(())
}
