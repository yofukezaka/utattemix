//! テスト用の MP3 のバイト列を作る補助関数。
//!
//! フレームはサイド情報と本体をすべて 0 にした無音のフレーム (symphonia はエラーにせずデコードする)。
//! CRC なしで、パディングは既定でなし。 `Mp3Spec::padded` を立てると、すべてのフレームが 1 バイト長くなる。
//! フレームの長さは、1 つの種類 (`FrameKind`) と `padded` の組の中で一定にする。
//! 最初のフレームにタグ (Xing/Info・VBRI) を置け、先頭に ID3v2 の形のバイト列を置ける。

use std::io::Cursor;
use std::ops::Range;

use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, check_format};
use crate::error::{DecodeError, SinkError};

/// フレームヘッダーの値の組。 すべてモノラル・Layer III・CRC なし。 パディングは既定でなし (`header_padded` で立てる)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameKind {
    /// MPEG-1、44100 Hz、128 kbps。 フレームの長さ 417 バイト、1 フレーム 1152 サンプル。
    Mpeg1Mono44100Kbps128,
    /// MPEG-2、22050 Hz、64 kbps。 フレームの長さ 208 バイト、1 フレーム 576 サンプル。
    Mpeg2Mono22050Kbps64,
    /// MPEG-1、48000 Hz、32 kbps。 フレームの長さ 96 バイト、1 フレーム 1152 サンプル。
    Mpeg1Mono48000Kbps32,
    /// MPEG-2、24000 Hz、56 kbps。 フレームの長さ 168 バイト (パディングありで 169)、1 フレーム 576 サンプル。
    Mpeg2Mono24000Kbps56,
    /// MPEG-1、44100 Hz、320 kbps。 フレームの長さ 1044 バイト、1 フレーム 1152 サンプル。
    Mpeg1Mono44100Kbps320,
    /// MPEG-1、44100 Hz、32 kbps。 フレームの長さ 104 バイト、1 フレーム 1152 サンプル。
    Mpeg1Mono44100Kbps32,
    /// MPEG-2、22050 Hz、160 kbps。 フレームの長さ 522 バイト、1 フレーム 576 サンプル。
    Mpeg2Mono22050Kbps160,
    /// MPEG-2、22050 Hz、8 kbps。 フレームの長さ 26 バイト、1 フレーム 576 サンプル。
    Mpeg2Mono22050Kbps8,
    /// MPEG-1、48000 Hz、320 kbps。 フレームの長さ 960 バイト、1 フレーム 1152 サンプル。
    Mpeg1Mono48000Kbps320,
}

impl FrameKind {
    /// フレームヘッダーの 4 バイト。 `padded` ならパディングの bit (3 バイト目の 0x02) を立てる。
    pub(crate) fn header_padded(self, padded: bool) -> [u8; 4] {
        let mut header = self.base_header();
        if padded {
            header[2] |= 0x02;
        }
        header
    }

    fn base_header(self) -> [u8; 4] {
        match self {
            // 同期 11 bit + MPEG-1 + Layer III + CRC なし、ビットレート 128 kbps (9)・44100 Hz (0)、モノラル
            FrameKind::Mpeg1Mono44100Kbps128 => [0xFF, 0xFB, 0x90, 0xC0],
            // 同期 11 bit + MPEG-2 + Layer III + CRC なし、ビットレート 64 kbps (8)・22050 Hz (0)、モノラル
            FrameKind::Mpeg2Mono22050Kbps64 => [0xFF, 0xF3, 0x80, 0xC0],
            // 同期 11 bit + MPEG-1 + Layer III + CRC なし、ビットレート 32 kbps (1)・48000 Hz (1)、モノラル
            FrameKind::Mpeg1Mono48000Kbps32 => [0xFF, 0xFB, 0x14, 0xC0],
            // 同期 11 bit + MPEG-2 + Layer III + CRC なし、ビットレート 56 kbps (7)・24000 Hz (1)、モノラル
            FrameKind::Mpeg2Mono24000Kbps56 => [0xFF, 0xF3, 0x74, 0xC0],
            // MPEG-1・44100 Hz (0)、ビットレート 320 kbps (14)
            FrameKind::Mpeg1Mono44100Kbps320 => [0xFF, 0xFB, 0xE0, 0xC0],
            // MPEG-1・44100 Hz (0)、ビットレート 32 kbps (1)
            FrameKind::Mpeg1Mono44100Kbps32 => [0xFF, 0xFB, 0x10, 0xC0],
            // MPEG-2・22050 Hz (0)、ビットレート 160 kbps (14)
            FrameKind::Mpeg2Mono22050Kbps160 => [0xFF, 0xF3, 0xE0, 0xC0],
            // MPEG-2・22050 Hz (0)、ビットレート 8 kbps (1)
            FrameKind::Mpeg2Mono22050Kbps8 => [0xFF, 0xF3, 0x10, 0xC0],
            // MPEG-1・48000 Hz (1)、ビットレート 320 kbps (14)
            FrameKind::Mpeg1Mono48000Kbps320 => [0xFF, 0xFB, 0xE4, 0xC0],
        }
    }

    /// ヘッダーを含むフレームの長さ (バイト)。
    pub(crate) fn frame_len(self) -> usize {
        self.frame_len_padded(false)
    }

    /// ヘッダーを含むフレームの長さ (バイト)。 `padded` ならパディングの 1 バイトを足す。
    pub(crate) fn frame_len_padded(self, padded: bool) -> usize {
        let base = match self {
            FrameKind::Mpeg1Mono44100Kbps128 => 417,
            FrameKind::Mpeg2Mono22050Kbps64 => 208,
            FrameKind::Mpeg1Mono48000Kbps32 => 96,
            FrameKind::Mpeg2Mono24000Kbps56 => 168,
            FrameKind::Mpeg1Mono44100Kbps320 => 1044,
            FrameKind::Mpeg1Mono44100Kbps32 => 104,
            FrameKind::Mpeg2Mono22050Kbps160 => 522,
            FrameKind::Mpeg2Mono22050Kbps8 => 26,
            FrameKind::Mpeg1Mono48000Kbps320 => 960,
        };
        base + usize::from(padded)
    }

    /// サイド情報の長さ (バイト)。 MPEG-1 のモノラルは 17、MPEG-2 のモノラルは 9。
    pub(crate) fn side_info_len(self) -> usize {
        match self {
            FrameKind::Mpeg1Mono44100Kbps128
            | FrameKind::Mpeg1Mono48000Kbps32
            | FrameKind::Mpeg1Mono44100Kbps320
            | FrameKind::Mpeg1Mono44100Kbps32
            | FrameKind::Mpeg1Mono48000Kbps320 => 17,
            FrameKind::Mpeg2Mono22050Kbps64
            | FrameKind::Mpeg2Mono24000Kbps56
            | FrameKind::Mpeg2Mono22050Kbps160
            | FrameKind::Mpeg2Mono22050Kbps8 => 9,
        }
    }

    /// 1 フレームのサンプル数 (チャンネルあたり)。
    pub(crate) fn samples_per_frame(self) -> u32 {
        match self {
            FrameKind::Mpeg1Mono44100Kbps128
            | FrameKind::Mpeg1Mono48000Kbps32
            | FrameKind::Mpeg1Mono44100Kbps320
            | FrameKind::Mpeg1Mono44100Kbps32
            | FrameKind::Mpeg1Mono48000Kbps320 => 1152,
            FrameKind::Mpeg2Mono22050Kbps64
            | FrameKind::Mpeg2Mono24000Kbps56
            | FrameKind::Mpeg2Mono22050Kbps160
            | FrameKind::Mpeg2Mono22050Kbps8 => 576,
        }
    }

    /// サンプルレート (Hz)。
    pub(crate) fn sample_rate(self) -> u32 {
        match self {
            FrameKind::Mpeg1Mono44100Kbps128
            | FrameKind::Mpeg1Mono44100Kbps320
            | FrameKind::Mpeg1Mono44100Kbps32 => 44100,
            FrameKind::Mpeg2Mono22050Kbps64
            | FrameKind::Mpeg2Mono22050Kbps160
            | FrameKind::Mpeg2Mono22050Kbps8 => 22050,
            FrameKind::Mpeg1Mono48000Kbps32 | FrameKind::Mpeg1Mono48000Kbps320 => 48000,
            FrameKind::Mpeg2Mono24000Kbps56 => 24000,
        }
    }
}

/// Xing/Info のタグの識別子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum XingId {
    Xing,
    Info,
}

/// LAME 拡張 (Xing/Info のタグの後ろに続く 36 バイト)。 タグの CRC は 0 (symphonia は 0 を「確かめない」とみなす)。
///
/// trim の欄は symphonia の読み方に合わせる。 遅延 = 529 + `delay_field`、パディング = `padding_field` − 529 (0 で止める)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LameSpec {
    /// エンコーダー名 (9 バイト)。 先頭 4 バイトが `LAME`・`Lavf`・`Lavc` のときだけ symphonia は trim を使う。
    pub encoder: [u8; 9],
    /// trim の上位 12 bit。
    pub delay_field: u16,
    /// trim の下位 12 bit。
    pub padding_field: u16,
}

impl LameSpec {
    /// symphonia が `Track::delay`・`Track::padding` にする値 (遅延 ≥ 529) から、trim の欄を逆算する。
    pub(crate) fn for_delay_and_padding(delay: u32, padding: u32) -> Self {
        assert!(
            delay >= 529,
            "遅延は 529 以上 (trim の上位 12 bit は 0 以上)"
        );
        let delay_field = delay - 529;
        let padding_field = padding + 529;
        assert!(
            delay_field < 4096 && padding_field < 4096,
            "trim は 12 bit に収まる"
        );
        LameSpec {
            encoder: *b"LAME3.100",
            delay_field: delay_field as u16,
            padding_field: padding_field as u16,
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let trim = (u32::from(self.delay_field) << 12) | u32::from(self.padding_field);
        let mut out = Vec::with_capacity(36);
        out.extend_from_slice(&self.encoder); // エンコーダー名 9
        out.push(0); // revision
        out.push(0); // lowpass
        out.extend_from_slice(&[0; 4]); // replay gain の peak
        out.extend_from_slice(&[0; 2]); // radio replay gain
        out.extend_from_slice(&[0; 2]); // audiophile replay gain
        out.push(0); // encoding flags
        out.push(0); // abr
        out.extend_from_slice(&trim.to_be_bytes()[1..]); // trim 3 バイト
        out.push(0); // misc
        out.push(0); // mp3 gain
        out.extend_from_slice(&[0; 2]); // preset と surround
        out.extend_from_slice(&[0; 4]); // music length
        out.extend_from_slice(&[0; 2]); // music crc
        out.extend_from_slice(&[0; 2]); // タグの CRC (0)
        out
    }
}

/// 最初のフレーム (タグのフレーム) の指定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TagSpec {
    /// タグのフレームを置かない。 最初のフレームも音声のフレーム。
    None,
    /// Xing/Info のタグ。 サイド情報の直後に、識別子、`flags`、`flags` の印のある欄 (0x1 フレーム数、0x2 バイト数 (0)、
    /// 0x4 TOC (0 の 100 バイト)、0x8 品質 (0)) の順に置き、続けて `lame` を置く。
    /// 欄の終わりがフレームの長さを超えるときは、フレームの長さで切る。
    Xing {
        id: XingId,
        flags: u32,
        frames: u32,
        lame: Option<LameSpec>,
    },
    /// VBRI のタグ。 ヘッダーの 32 バイト後に、`VBRI`、版、遅延 (0)、品質 (0)、バイト数 (0)、フレーム数の順に置く。
    Vbri { version: u16, frames: u32 },
}

impl TagSpec {
    /// 総フレーム数の印だけを立てた Info のタグ。
    pub(crate) fn info(frames: u32) -> Self {
        TagSpec::Xing {
            id: XingId::Info,
            flags: 0x1,
            frames,
            lame: None,
        }
    }

    /// 総フレーム数の印だけを立てた Xing のタグ。
    pub(crate) fn xing(frames: u32) -> Self {
        TagSpec::Xing {
            id: XingId::Xing,
            flags: 0x1,
            frames,
            lame: None,
        }
    }

    /// 版 1 の VBRI のタグ。
    pub(crate) fn vbri(frames: u32) -> Self {
        TagSpec::Vbri { version: 1, frames }
    }

    /// Xing/Info のタグに LAME 拡張を付ける。 Xing/Info 以外はそのまま返す。
    pub(crate) fn with_lame(self, lame: LameSpec) -> Self {
        match self {
            TagSpec::Xing {
                id, flags, frames, ..
            } => TagSpec::Xing {
                id,
                flags,
                frames,
                lame: Some(lame),
            },
            other => other,
        }
    }
}

/// ID3v2 の形のバイト列の指定。 本体は 0 で埋める (パディングだけのタグ)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Id3v2Spec {
    /// 本体の長さ (バイト)。 ヘッダーの 10 バイトと footer は含まない。
    pub body_len: usize,
    /// footer (10 バイト) を付けるか。 付けるときは flags の 0x10 を立てる。
    pub footer: bool,
}

/// ID3v2.4 のタグのバイト列。
pub(crate) fn id3v2_bytes(spec: &Id3v2Spec) -> Vec<u8> {
    assert!(spec.body_len < 1 << 28, "syncsafe の 28 bit に収まる");
    let flags = if spec.footer { 0x10 } else { 0x00 };
    let size = spec.body_len as u32;
    let syncsafe = [
        ((size >> 21) & 0x7F) as u8,
        ((size >> 14) & 0x7F) as u8,
        ((size >> 7) & 0x7F) as u8,
        (size & 0x7F) as u8,
    ];
    let mut out = b"ID3".to_vec();
    out.extend_from_slice(&[4, 0, flags]);
    out.extend_from_slice(&syncsafe);
    out.resize(out.len() + spec.body_len, 0);
    if spec.footer {
        out.extend_from_slice(b"3DI");
        out.extend_from_slice(&[4, 0, flags]);
        out.extend_from_slice(&syncsafe);
    }
    out
}

/// 合成する MP3 の指定。
#[derive(Debug, Clone)]
pub(crate) struct Mp3Spec {
    pub frame: FrameKind,
    /// 最初のフレーム (タグのフレーム)。 `TagSpec::None` なら置かない。
    pub tag: TagSpec,
    /// 音声のフレームの数 (タグのフレームを含めない)。 `frame` の種類で並べる。 `audio_runs` が空でないときは使わない。
    pub audio_frames: usize,
    /// 音声のフレームを、種類 (ビットレート) と連続する数の組の並びで指定する。 空でなければ `audio_frames` の代わりに使う。
    /// 種類は `frame` と MPEG の版・サンプルレート・チャンネルの形式が同じものにする (symphonia が次のフレームを似ているとみなす条件)。
    pub audio_runs: Vec<(FrameKind, usize)>,
    /// 先頭に順に置く ID3v2 の形のバイト列。
    pub id3v2: Vec<Id3v2Spec>,
    /// すべてのフレームのヘッダーにパディングの bit を立て、フレームを 1 バイト長くする。
    pub padded: bool,
}

impl Default for Mp3Spec {
    /// MPEG-1 Layer III、44100 Hz、128 kbps、モノラル。 タグなし、音声のフレーム 0、ID3v2 なし。
    fn default() -> Self {
        Mp3Spec {
            frame: FrameKind::Mpeg1Mono44100Kbps128,
            tag: TagSpec::None,
            audio_frames: 0,
            audio_runs: Vec::new(),
            id3v2: Vec::new(),
            padded: false,
        }
    }
}

/// 組み立てた MP3 のバイト列と、各フレームのバイトの範囲。
#[derive(Debug, Clone)]
pub(crate) struct BuiltMp3 {
    pub bytes: Vec<u8>,
    /// MPEG のフレームごとのバイトの範囲。 タグのフレームがあれば 0 番目。 ID3v2 のバイト列は含まない。
    pub frames: Vec<Range<usize>>,
}

impl BuiltMp3 {
    /// フレームの番号 `removed` のフレームを除いたバイト列。
    pub(crate) fn without_frames(&self, removed: Range<usize>) -> Vec<u8> {
        assert!(
            removed.end <= self.frames.len(),
            "除くフレームの番号が範囲外"
        );
        if removed.is_empty() {
            return self.bytes.clone();
        }
        let start = self.frames[removed.start].start;
        let end = self.frames[removed.end - 1].end;
        let mut out = self.bytes[..start].to_vec();
        out.extend_from_slice(&self.bytes[end..]);
        out
    }

    /// 最後の `count` フレームを除いたバイト列 (末尾が切れたもの)。
    pub(crate) fn without_last_frames(&self, count: usize) -> Vec<u8> {
        assert!(count <= self.frames.len(), "除くフレームの数が範囲外");
        self.without_frames(self.frames.len() - count..self.frames.len())
    }

    /// フレームの番号 `frame_index` のフレームの先頭から `keep` バイトで切ったバイト列。
    pub(crate) fn cut_inside_frame(&self, frame_index: usize, keep: usize) -> Vec<u8> {
        let frame = &self.frames[frame_index];
        assert!(keep <= frame.len(), "切る位置がフレームの外");
        self.bytes[..frame.start + keep].to_vec()
    }
}

/// 無音のフレーム (ヘッダー以外が 0)。
pub(crate) fn silent_frame(kind: FrameKind) -> Vec<u8> {
    silent_frame_padded(kind, false)
}

/// 無音のフレーム。 `padded` ならパディングの bit を立て、1 バイト長くする。
pub(crate) fn silent_frame_padded(kind: FrameKind, padded: bool) -> Vec<u8> {
    let mut frame = vec![0u8; kind.frame_len_padded(padded)];
    frame[..4].copy_from_slice(&kind.header_padded(padded));
    frame
}

/// タグのフレーム。 `TagSpec::None` は無音のフレームと同じ。
pub(crate) fn tag_frame(kind: FrameKind, tag: &TagSpec) -> Vec<u8> {
    tag_frame_padded(kind, tag, false)
}

/// タグのフレーム。 `padded` ならパディングの bit を立て、1 バイト長くする。
pub(crate) fn tag_frame_padded(kind: FrameKind, tag: &TagSpec, padded: bool) -> Vec<u8> {
    let mut frame = silent_frame_padded(kind, padded);
    match *tag {
        TagSpec::None => {}
        TagSpec::Xing {
            id,
            flags,
            frames,
            lame,
        } => {
            let mut fields = match id {
                XingId::Xing => b"Xing".to_vec(),
                XingId::Info => b"Info".to_vec(),
            };
            fields.extend_from_slice(&flags.to_be_bytes());
            if flags & 0x1 != 0 {
                fields.extend_from_slice(&frames.to_be_bytes());
            }
            if flags & 0x2 != 0 {
                fields.extend_from_slice(&[0; 4]);
            }
            if flags & 0x4 != 0 {
                fields.extend_from_slice(&[0; 100]);
            }
            if flags & 0x8 != 0 {
                fields.extend_from_slice(&[0; 4]);
            }
            if let Some(lame) = lame {
                fields.extend_from_slice(&lame.bytes());
            }
            put_clipped(&mut frame, 4 + kind.side_info_len(), &fields);
        }
        TagSpec::Vbri { version, frames } => {
            let mut fields = b"VBRI".to_vec();
            fields.extend_from_slice(&version.to_be_bytes());
            fields.extend_from_slice(&[0; 2]); // 遅延
            fields.extend_from_slice(&[0; 2]); // 品質
            fields.extend_from_slice(&[0; 4]); // バイト数
            fields.extend_from_slice(&frames.to_be_bytes());
            put_clipped(&mut frame, 4 + 32, &fields);
        }
    }
    frame
}

/// `fields` を `frame` の `offset` から書く。 フレームの終わりを超える分は書かない。
fn put_clipped(frame: &mut [u8], offset: usize, fields: &[u8]) {
    let end = (offset + fields.len()).min(frame.len());
    frame[offset..end].copy_from_slice(&fields[..end - offset]);
}

/// 指定の MP3 を組み立てる。
pub(crate) fn build_mp3(spec: &Mp3Spec) -> BuiltMp3 {
    let mut bytes = Vec::new();
    for tag in &spec.id3v2 {
        bytes.extend_from_slice(&id3v2_bytes(tag));
    }
    let mut frames = Vec::new();
    let mut push_frame = |bytes: &mut Vec<u8>, frame: Vec<u8>| {
        let start = bytes.len();
        bytes.extend_from_slice(&frame);
        frames.push(start..bytes.len());
    };
    if spec.tag != TagSpec::None {
        push_frame(
            &mut bytes,
            tag_frame_padded(spec.frame, &spec.tag, spec.padded),
        );
    }
    if spec.audio_runs.is_empty() {
        for _ in 0..spec.audio_frames {
            push_frame(&mut bytes, silent_frame_padded(spec.frame, spec.padded));
        }
    } else {
        for &(kind, count) in &spec.audio_runs {
            for _ in 0..count {
                push_frame(&mut bytes, silent_frame_padded(kind, spec.padded));
            }
        }
    }
    BuiltMp3 { bytes, frames }
}

// ---- 読み込み (`DefaultDecoder` と symphonia を直接開く。 f092・f093 のテストが共通で使う) ----

/// `DefaultDecoder` の結果。
pub(crate) struct Decoded {
    pub(crate) format: AudioFormat,
    pub(crate) samples: Vec<f32>,
}

/// `format` で `check_format` を呼ぶ受け手 (読み込みの処理と同じ使い方)。
struct CheckingSink<'a> {
    file_name: &'a str,
    samples: Vec<f32>,
}

impl DecodeSink for CheckingSink<'_> {
    fn format(&mut self, f: AudioFormat) -> Result<(), SinkError> {
        check_format(self.file_name, &f)?;
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// `DefaultDecoder` で読む。
pub(crate) fn decode(bytes: &[u8]) -> Result<Decoded, DecodeError> {
    let mut sink = CheckingSink {
        file_name: "m.mp3",
        samples: Vec::new(),
    };
    let format = DefaultDecoder.decode(
        &mut Cursor::new(bytes.to_vec()),
        bytes.len() as u64,
        &mut sink,
    )?;
    Ok(Decoded {
        format,
        samples: sink.samples,
    })
}

/// 読めることを確かめて、読み込まれたサンプル数 (モノラルなのでフレーム数) を返す。
pub(crate) fn length_of(label: &str, bytes: &[u8]) -> usize {
    let result = decode(bytes).map(|decoded| decoded.samples.len());
    assert!(result.is_ok(), "{label}: 読み込めるはずだが {result:?}");
    result.unwrap_or_default()
}

/// symphonia を直接開いたときの `Track::num_frames`。
pub(crate) fn symphonia_num_frames(bytes: &[u8]) -> Option<u64> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .expect("symphonia が開ける");
    format
        .default_track(TrackType::Audio)
        .expect("音声のトラックがある")
        .num_frames
}
