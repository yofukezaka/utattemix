//! symphonia による FLAC・MP3・OGG Vorbis のデコード。
//!
//! 形式は内容で判定する (`Hint` に拡張子を与えない)。 デコーダーがエラーを返したパケットが 1 つでもあれば、
//! 壊れたパケットを飛ばさずに `Corrupt` で止める。 MP3 の LAME/Xing ヘッダーの遅延とパディングは、
//! `AudioDecoderOptions::gapless` (既定で true。 明示的に有効にする) でデコーダーが除く。
//! 使った API の確認先は `docs/adr/0003-decoder-symphonia.md` にある。

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use symphonia::core::codecs::audio::well_known::{CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_VORBIS};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::{FORMAT_ID_FLAC, FORMAT_ID_MP3, FORMAT_ID_OGG};
use symphonia::core::formats::{FormatId, FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use crate::decode::{AudioFormat, DecodeSink, ReadSeek};
use crate::error::DecodeError;

/// 読み取りの状態。 `Source` と呼び出し側で共有する。
#[derive(Default)]
struct SharedState {
    /// 元ファイルの読み取り位置。 `Source` が `read` と `seek` のたびに更新する。
    position: AtomicU64,
    /// 元ファイルの読み取りと位置の移動で起きた、`Interrupted` 以外のエラーのうち最初のもの。
    io_error: Mutex<Option<io::Error>>,
}

impl SharedState {
    fn record_error(&self, e: &io::Error) {
        if e.kind() == io::ErrorKind::Interrupted {
            return;
        }
        if let Ok(mut slot) = self.io_error.lock()
            && slot.is_none()
        {
            *slot = Some(io::Error::new(e.kind(), e.to_string()));
        }
    }

    fn take_error(&self) -> Option<io::Error> {
        self.io_error.lock().ok().and_then(|mut slot| slot.take())
    }
}

/// `ReadSeek` を symphonia の `MediaSource` にする薄い包み。 読み取り位置とエラーを記録する。
struct Source<'a> {
    inner: &'a mut dyn ReadSeek,
    len: u64,
    state: Arc<SharedState>,
}

impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.inner.read(buf) {
            Ok(n) => {
                self.state.position.fetch_add(n as u64, Ordering::Relaxed);
                Ok(n)
            }
            Err(e) => {
                self.state.record_error(&e);
                Err(e)
            }
        }
    }
}

impl Seek for Source<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self.inner.seek(pos) {
            Ok(p) => {
                self.state.position.store(p, Ordering::Relaxed);
                Ok(p)
            }
            Err(e) => {
                self.state.record_error(&e);
                Err(e)
            }
        }
    }
}

impl MediaSource for Source<'_> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

/// 受け付けるコンテナとコーデックの組。 OGG Vorbis、MP3、FLAC (ネイティブ) だけを読む。
/// Ogg コンテナの FLAC や Opus など、symphonia が読めてもこの組にないものは対応しない形式とする。
fn is_supported_pair(container: FormatId, codec: AudioCodecId) -> bool {
    (container == FORMAT_ID_OGG && codec == CODEC_ID_VORBIS)
        || (container == FORMAT_ID_MP3 && codec == CODEC_ID_MP3)
        || (container == FORMAT_ID_FLAC && codec == CODEC_ID_FLAC)
}

/// 形式を判定する段階 (probe とデコーダーの作成) のエラーを `DecodeError` にする。
/// 元ファイルの読み取りのエラーがあればそれを優先する。 内容が壊れていれば `Corrupt`、
/// ほかは (ファイルの終わりに達したものを含め) 対応しない形式として `Unsupported`。
fn map_probe_error(e: &Error, state: &SharedState) -> DecodeError {
    if let Some(io_error) = state.take_error() {
        return DecodeError::Io(io_error);
    }
    match e {
        Error::DecodeError(_) => DecodeError::Corrupt,
        _ => DecodeError::Unsupported,
    }
}

/// デコードの途中のエラーを `DecodeError` にする。 元ファイルの読み取りのエラーは `Io`、それ以外はすべて `Corrupt`。
fn map_decode_error(state: &SharedState) -> DecodeError {
    match state.take_error() {
        Some(io_error) => DecodeError::Io(io_error),
        None => DecodeError::Corrupt,
    }
}

/// 先頭に置いた `src` からデコードする。 WAV 以外 (FLAC・MP3・OGG Vorbis) のための入口。
///
/// 対応しない形式、対応しないコーデック、チャンネル数 0 は、`sink.format` を呼ぶ前に `Unsupported` を返す。
pub(crate) fn decode_symphonia(
    src: &mut dyn ReadSeek,
    len: u64,
    sink: &mut dyn DecodeSink,
) -> Result<AudioFormat, DecodeError> {
    let start = src.stream_position()?;
    let state = Arc::new(SharedState::default());
    state.position.store(start, Ordering::Relaxed);
    let source = Source {
        inner: src,
        len,
        state: Arc::clone(&state),
    };
    let stream = MediaSourceStream::new(Box::new(source), Default::default());

    // 拡張子のヒントは与えない。 内容で判定する
    let hint = Hint::new();
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| map_probe_error(&e, &state))?;

    let container = format.format_info().format;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::Unsupported)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(DecodeError::Unsupported)?;
    // コンテナとコーデックの組の検査。 format を呼ぶ前、デコーダーを作る前に行う
    if !is_supported_pair(container, params.codec) {
        return Err(DecodeError::Unsupported);
    }
    let sample_rate = params.sample_rate.ok_or(DecodeError::Unsupported)?;
    let channel_count = params
        .channels
        .as_ref()
        .map(|c| c.count())
        .ok_or(DecodeError::Unsupported)?;
    // チャンネル数 0 は format の前に弾く。 u16 に収まらない数は 3 以上として扱う (検査は sink が行う)
    if channel_count == 0 {
        return Err(DecodeError::Unsupported);
    }
    let audio_format = AudioFormat {
        sample_rate,
        channels: u16::try_from(channel_count).unwrap_or(u16::MAX),
    };

    // gapless: LAME/Xing ヘッダーのエンコーダーの遅延とパディングを除く
    let decoder_options = AudioDecoderOptions::default().gapless(true);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &decoder_options)
        .map_err(|e| map_probe_error(&e, &state))?;

    sink.format(audio_format)?;

    let mut interleaved: Vec<f32> = Vec::new();
    let mut reported: u64 = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(_) => return Err(map_decode_error(&state)),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = decoder
            .decode(&packet)
            .map_err(|_| map_decode_error(&state))?;
        // 途中でサンプルレートやチャンネル数が変わるファイルは扱わない
        if decoded.spec().rate() != sample_rate
            || decoded.spec().channels().count() != channel_count
        {
            return Err(DecodeError::Corrupt);
        }
        let sample_count = decoded.samples_interleaved();
        if sample_count == 0 {
            continue;
        }
        interleaved.resize(sample_count, 0.0);
        decoded.copy_to_slice_interleaved(&mut interleaved[..]);
        // 元ファイルの読み取り位置。 減らさず、ファイルの長さを超えない
        reported = reported.max(state.position.load(Ordering::Relaxed).min(len));
        sink.samples(&interleaved, reported)?;
    }
    Ok(audio_format)
}
