//! WAV の自前のパーサー。
//!
//! 受け付ける形式は feature doc `### 読み込み` のとおり。 16 bit・24 bit の整数 PCM、32 bit の浮動小数点、
//! および `WAVE_FORMAT_EXTENSIBLE` の組み合わせ (整数 PCM のコンテナ C と有効ビット数 V、IEEE float のコンテナ 32 bit)。
//! チャンクを順に読み、`fmt ` の後の `data` を読む。 `data` の後のチャンクは読まない。

use std::io::{self, SeekFrom};

use crate::decode::{AudioFormat, DecodeSink, ReadSeek};
use crate::error::DecodeError;

/// `DecodeSink::samples` を 1 回呼ぶごとに渡す最大のフレーム数。
const FRAMES_PER_CALL: usize = 4096;

const FORMAT_TAG_PCM: u16 = 1;
const FORMAT_TAG_FLOAT: u16 = 3;
const FORMAT_TAG_EXTENSIBLE: u16 = 0xFFFE;

/// `fmt ` の本体の最小のバイト数と、`WAVE_FORMAT_EXTENSIBLE` の本体のバイト数。
const FMT_MIN_BYTES: u64 = 16;
const FMT_EXTENSIBLE_BYTES: u64 = 40;

/// サブフォーマットの GUID のうち、先頭 2 バイト (形式の番号) を除いた 14 バイト。
const SUBFORMAT_GUID_SUFFIX: [u8; 14] = [
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

#[derive(Debug, Clone, Copy)]
enum SampleKind {
    /// 整数 PCM。 コンテナの値を `shift` ビット算術右シフトして有効ビット数 `valid_bits` の値にし、2^(V−1) で割る。
    Int {
        container_bytes: usize,
        shift: u32,
        valid_bits: u32,
    },
    /// 32 bit 浮動小数点。 値を変えない。
    Float32,
}

impl SampleKind {
    fn container_bytes(self) -> usize {
        match self {
            SampleKind::Int {
                container_bytes, ..
            } => container_bytes,
            SampleKind::Float32 => 4,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Fmt {
    format: AudioFormat,
    kind: SampleKind,
}

/// 先頭から WAV をデコードする。 先頭が `RIFF`….`WAVE` でなければ `Unsupported`。
pub(crate) fn decode_wav(
    src: &mut dyn ReadSeek,
    len: u64,
    sink: &mut dyn DecodeSink,
) -> Result<AudioFormat, DecodeError> {
    let mut header = [0u8; 12];
    read_exact(src, &mut header).map_err(|e| match e {
        DecodeError::Corrupt => DecodeError::Unsupported,
        other => other,
    })?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(DecodeError::Unsupported);
    }

    let mut fmt: Option<Fmt> = None;
    loop {
        let mut chunk_header = [0u8; 8];
        read_exact(src, &mut chunk_header)?;
        let size = u64::from(u32::from_le_bytes([
            chunk_header[4],
            chunk_header[5],
            chunk_header[6],
            chunk_header[7],
        ]));
        match &chunk_header[0..4] {
            b"fmt " => {
                if fmt.is_some() {
                    return Err(DecodeError::Corrupt);
                }
                let parsed = parse_fmt(src, size)?;
                if parsed.format.channels == 0 {
                    return Err(DecodeError::Corrupt);
                }
                sink.format(parsed.format)?;
                fmt = Some(parsed);
            }
            b"data" => {
                let fmt = fmt.ok_or(DecodeError::Corrupt)?;
                return decode_data(src, len, size, fmt, sink);
            }
            _ => skip(src, size, size)?,
        }
    }
}

/// `fmt ` チャンクの本体を読み、形式を決める。 対応しない形式は `Unsupported`。
fn parse_fmt(src: &mut dyn ReadSeek, size: u64) -> Result<Fmt, DecodeError> {
    if size < FMT_MIN_BYTES {
        return Err(DecodeError::Corrupt);
    }
    let read_len = size.min(FMT_EXTENSIBLE_BYTES);
    let mut buf = vec![0u8; read_len as usize];
    read_exact(src, &mut buf)?;
    // 読み残した本体とパディングを飛ばす
    skip(src, size - read_len, size)?;

    let tag = u16::from_le_bytes([buf[0], buf[1]]);
    let channels = u16::from_le_bytes([buf[2], buf[3]]);
    let sample_rate = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    let bits = u16::from_le_bytes([buf[14], buf[15]]);

    let kind = match tag {
        FORMAT_TAG_PCM => match bits {
            16 | 24 => int_kind(bits, bits)?,
            _ => return Err(DecodeError::Unsupported),
        },
        FORMAT_TAG_FLOAT => float_kind(bits)?,
        FORMAT_TAG_EXTENSIBLE => {
            if size < FMT_EXTENSIBLE_BYTES {
                return Err(DecodeError::Corrupt);
            }
            let valid_bits = u16::from_le_bytes([buf[18], buf[19]]);
            let sub_tag = u16::from_le_bytes([buf[24], buf[25]]);
            if buf[26..40] != SUBFORMAT_GUID_SUFFIX {
                return Err(DecodeError::Unsupported);
            }
            match sub_tag {
                FORMAT_TAG_PCM => int_kind(bits, valid_bits)?,
                FORMAT_TAG_FLOAT => float_kind(bits)?,
                _ => return Err(DecodeError::Unsupported),
            }
        }
        _ => return Err(DecodeError::Unsupported),
    };
    Ok(Fmt {
        format: AudioFormat {
            sample_rate,
            channels,
        },
        kind,
    })
}

/// 整数 PCM のコンテナ C と有効ビット数 V の組み合わせを確かめる。
/// C が 16 なら V は 8 以上 16 以下、C が 24 なら V は 8 以上 24 以下、C が 32 なら V は 8 以上 24 以下。
fn int_kind(container_bits: u16, valid_bits: u16) -> Result<SampleKind, DecodeError> {
    let max_valid = match container_bits {
        16 => 16,
        24 | 32 => 24,
        _ => return Err(DecodeError::Unsupported),
    };
    if !(8..=max_valid).contains(&valid_bits) {
        return Err(DecodeError::Unsupported);
    }
    Ok(SampleKind::Int {
        container_bytes: usize::from(container_bits / 8),
        shift: u32::from(container_bits - valid_bits),
        valid_bits: u32::from(valid_bits),
    })
}

fn float_kind(container_bits: u16) -> Result<SampleKind, DecodeError> {
    if container_bits == 32 {
        Ok(SampleKind::Float32)
    } else {
        Err(DecodeError::Unsupported)
    }
}

/// `data` チャンクの本体を `FRAMES_PER_CALL` フレームずつ読んで `sink` に渡す。
fn decode_data(
    src: &mut dyn ReadSeek,
    len: u64,
    data_size: u64,
    fmt: Fmt,
    sink: &mut dyn DecodeSink,
) -> Result<AudioFormat, DecodeError> {
    let data_start = src.stream_position()?;
    if data_start + data_size > len {
        return Err(DecodeError::Corrupt);
    }
    let channels = usize::from(fmt.format.channels);
    let sample_bytes = fmt.kind.container_bytes();
    let frame_bytes = (channels * sample_bytes) as u64;
    // 端数のバイト (1 フレームに満たない末尾) は読まない
    let total_frames = data_size / frame_bytes;

    let mut raw = vec![0u8; FRAMES_PER_CALL * channels * sample_bytes];
    let mut samples: Vec<f32> = Vec::with_capacity(FRAMES_PER_CALL * channels);
    let mut done_frames = 0u64;
    while done_frames < total_frames {
        let frames = (total_frames - done_frames).min(FRAMES_PER_CALL as u64) as usize;
        let byte_len = frames * channels * sample_bytes;
        read_exact(src, &mut raw[..byte_len])?;
        samples.clear();
        samples.extend(
            raw[..byte_len]
                .chunks_exact(sample_bytes)
                .map(|bytes| to_f32(fmt.kind, bytes)),
        );
        done_frames += frames as u64;
        sink.samples(&samples, data_start + done_frames * frame_bytes)?;
    }
    Ok(fmt.format)
}

/// コンテナの 1 サンプル (リトルエンディアン) を 32-bit float にする。
fn to_f32(kind: SampleKind, bytes: &[u8]) -> f32 {
    match kind {
        SampleKind::Float32 => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        SampleKind::Int {
            container_bytes,
            shift,
            valid_bits,
        } => {
            let value: i32 = match container_bytes {
                2 => i32::from(i16::from_le_bytes([bytes[0], bytes[1]])),
                3 => {
                    // 24 bit を符号拡張する
                    i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) >> 8
                }
                _ => i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            };
            // 詰め物の下位ビットを捨てて V bit の値にし、2^(V-1) で割る。 どちらも f32 で正確に表せる
            (value >> shift) as f32 / (1u32 << (valid_bits - 1)) as f32
        }
    }
}

/// `skip_len` バイトと、チャンクの本体の大きさ `chunk_size` が奇数のときの 1 バイトのパディングを飛ばす。
fn skip(src: &mut dyn ReadSeek, skip_len: u64, chunk_size: u64) -> Result<(), DecodeError> {
    let total = skip_len + (chunk_size & 1);
    if total > 0 {
        src.seek(SeekFrom::Current(total as i64))?;
    }
    Ok(())
}

/// `buf` を満たすまで読む。 ファイルの終わりに達したら `Corrupt`。
fn read_exact(src: &mut dyn ReadSeek, buf: &mut [u8]) -> Result<(), DecodeError> {
    match src.read_exact(buf) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Err(DecodeError::Corrupt),
        Err(e) => Err(DecodeError::Io(e)),
    }
}
