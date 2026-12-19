//! MP3 の最初のフレームにある総フレーム数のヘッダー (Xing/Info・VBRI) を、元ファイルから判定する。
//!
//! symphonia 0.6.1 の MP3 のデマルチプレクサーが最初のフレームとして読むフレームを、元ファイルから
//! 同じ規則で見つけ、そのフレームに総フレーム数を持つタグがあるかを「ある / ない / 判定できない」で返す。
//! 判定の 3 つの結果の定義は `docs/superpowers/specs/2026-12-19-mp3-without-header-length-design.md` の
//! `### ヘッダーの判定の共有`、条件は `docs/superpowers/specs/2026-12-19-f092-corrupt-mp3-detection.md` の
//! `### 判定の対象`・`### symphonia の挙動の確認` にある。 f092 (壊れた MP3 の検出) と f093 が同じ判定を使う。
//!
//! 最初のフレームの選び方は symphonia と同じ 2 段にする (写した箇所は各関数の doc に書く)。
//! 1. probe が MP3 の印を探す範囲で、先頭の ID3v2 を読み飛ばし、フレームの候補の位置を決める。
//! 2. その位置から、MP3 のリーダーの `read_mpeg_frame_strict` と同じに、次のフレームのヘッダーが
//!    似ていることを確かめて最初のフレームを決める。
//!
//! 読み位置は戻さない (呼び出し側が戻す)。 ファイル全体をメモリに載せない (持つのは固定長の読み取りの窓と、1 フレーム)。

use std::io::{ErrorKind, SeekFrom};

use crate::decode::ReadSeek;
use crate::error::{DecodeError, SinkError};

/// 総フレーム数を持つタグの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderKind {
    Xing,
    Info,
    Vbri,
}

/// 最初のフレームのタグが持つ総フレーム数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeaderFrames {
    pub kind: HeaderKind,
    /// タグに書かれた MPEG のフレーム数。
    pub frames: u32,
    /// 1 フレームのサンプル数 (MPEG-1 Layer III で 1152、MPEG-2/2.5 で 576)。
    pub samples_per_frame: u32,
}

impl HeaderFrames {
    /// symphonia が `Track::num_frames` に入れた値と、タグのフレーム数が食い違わないか。
    ///
    /// Xing/Info は「フレーム数 × 1 フレームのサンプル数 − 遅延 − パディング」(0 で止める。
    /// `None` は 0)、VBRI は「フレーム数 × 1 フレームのサンプル数」が `num_frames` と一致すれば真。
    /// `num_frames` が `None` なら偽。
    /// symphonia 0.6.1 `demuxer.rs` 414-458 行の式。
    pub(crate) fn agrees_with(
        &self,
        num_frames: Option<u64>,
        delay: Option<u32>,
        padding: Option<u32>,
    ) -> bool {
        let Some(num_frames) = num_frames else {
            return false;
        };
        let total = u64::from(self.frames) * u64::from(self.samples_per_frame);
        let expected = match self.kind {
            HeaderKind::Xing | HeaderKind::Info => {
                let discard = u64::from(delay.unwrap_or(0)) + u64::from(padding.unwrap_or(0));
                total.saturating_sub(discard)
            }
            HeaderKind::Vbri => total,
        };
        expected == num_frames
    }
}

/// 最初のフレームのタグの判定の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameCountHeader {
    /// タグ全体を最初のフレームの中で読み切れ、総フレーム数がある。
    Present(HeaderFrames),
    /// タグがない、総フレーム数の印のない Xing/Info、またはタグの欄がフレームに収まらない。
    Absent,
    /// 最初のフレームそのものを元ファイルから見つけられない、または読めない。
    Undeterminable,
}

/// `start` から読み、symphonia が最初のフレームとして読むフレームの、総フレーム数を持つタグを判定する。
///
/// 読み取りのエラー (`Interrupted` 以外) は `DecodeError::Io`。 `check_cancel` は、元ファイルを読む操作の
/// 前ごとに呼ぶ。 `Err` を返したら、それ以上読まずに `DecodeError::Sink` で返す。
/// 最初のフレームを読み切る前にファイルの終わりに達したときは `Undeterminable` で、エラーにしない。
pub(crate) fn read_frame_count_header(
    src: &mut dyn ReadSeek,
    start: u64,
    check_cancel: &mut dyn FnMut() -> Result<(), SinkError>,
) -> Result<FrameCountHeader, DecodeError> {
    let mut window = SourceWindow::new(src, check_cancel);
    let Some(candidate) = find_first_frame_candidate(&mut window, start)? else {
        return Ok(FrameCountHeader::Undeterminable);
    };
    let Some((header, frame)) = read_first_frame_strict(&mut window, candidate)? else {
        return Ok(FrameCountHeader::Undeterminable);
    };
    Ok(classify_first_frame(&header, &frame))
}

/// 読み込まれた長さと比べる、ヘッダーの長さ (`Track::num_frames`)。 比べないときは `None`。
///
/// 判定が `Present` で、タグのフレーム数が `num_frames` と食い違わない (`HeaderFrames::agrees_with`) ときだけ
/// `Some(num_frames)`。 `Absent`・`Undeterminable`・食い違う `Present` は `None` (symphonia の見積もりの長さは信用しない)。
pub(crate) fn expected_length(
    header: &FrameCountHeader,
    num_frames: Option<u64>,
    delay: Option<u32>,
    padding: Option<u32>,
) -> Option<u64> {
    match header {
        FrameCountHeader::Present(frames) if frames.agrees_with(num_frames, delay, padding) => {
            num_frames
        }
        _ => None,
    }
}

/// 末尾のトリム (`Packet::trim_end`) を外すか。
///
/// `Absent` は真 (symphonia の見積もりの長さは信用しない)。 `Present` は、タグのフレーム数が `num_frames` と
/// 食い違う (`HeaderFrames::agrees_with` が偽) ときだけ真。 食い違わない `Present` と `Undeterminable` は偽。
pub(crate) fn drops_trim_end(
    header: &FrameCountHeader,
    num_frames: Option<u64>,
    delay: Option<u32>,
    padding: Option<u32>,
) -> bool {
    match header {
        FrameCountHeader::Absent => true,
        FrameCountHeader::Present(frames) => !frames.agrees_with(num_frames, delay, padding),
        FrameCountHeader::Undeterminable => false,
    }
}

// ---- 元ファイルの読み取り ----

/// 一度に読む長さ (バイト)。
const CHUNK_LEN: usize = 65_536;

/// 元ファイルの位置を指定して 1 バイトずつ・数バイトずつ読むための窓。 固定長の塊を 1 つだけ持つ。
/// 塊を読み込む操作 (位置の移動と読み取り) の前に `check_cancel` を呼ぶ。
struct SourceWindow<'a> {
    src: &'a mut dyn ReadSeek,
    check_cancel: &'a mut dyn FnMut() -> Result<(), SinkError>,
    chunk: Vec<u8>,
    /// `chunk` の先頭の、元ファイルの位置。
    chunk_start: u64,
    /// ファイルの終わりが分かっていれば、その位置 (ファイルの長さ)。
    end: Option<u64>,
}

impl<'a> SourceWindow<'a> {
    fn new(
        src: &'a mut dyn ReadSeek,
        check_cancel: &'a mut dyn FnMut() -> Result<(), SinkError>,
    ) -> Self {
        SourceWindow {
            src,
            check_cancel,
            chunk: Vec::new(),
            chunk_start: 0,
            end: None,
        }
    }

    /// `pos` のバイト。 ファイルの終わり以降なら `None`。
    fn byte(&mut self, pos: u64) -> Result<Option<u8>, DecodeError> {
        if self.end.is_some_and(|end| pos >= end) {
            return Ok(None);
        }
        if pos < self.chunk_start || pos >= self.chunk_start + self.chunk.len() as u64 {
            self.load_chunk(pos)?;
        }
        Ok(pos
            .checked_sub(self.chunk_start)
            .and_then(|offset| self.chunk.get(offset as usize))
            .copied())
    }

    /// `pos` から `len` バイト。 ファイルの終わりまでに足りなければ `None`。
    fn bytes(&mut self, pos: u64, len: usize) -> Result<Option<Vec<u8>>, DecodeError> {
        let mut out = Vec::with_capacity(len);
        for offset in 0..len as u64 {
            match self.byte(pos + offset)? {
                Some(byte) => out.push(byte),
                None => return Ok(None),
            }
        }
        Ok(Some(out))
    }

    /// `pos` からの 4 バイトを big endian で。 足りなければ `None`。
    fn word(&mut self, pos: u64) -> Result<Option<u32>, DecodeError> {
        Ok(self
            .bytes(pos, 4)?
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])))
    }

    fn load_chunk(&mut self, pos: u64) -> Result<(), DecodeError> {
        (self.check_cancel)()?;
        self.src.seek(SeekFrom::Start(pos))?;
        self.chunk.resize(CHUNK_LEN, 0);
        let mut filled = 0;
        while filled < CHUNK_LEN {
            match self.src.read(&mut self.chunk[filled..]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => {
                    self.chunk.clear();
                    return Err(error.into());
                }
            }
        }
        self.chunk.truncate(filled);
        self.chunk_start = pos;
        if filled < CHUNK_LEN {
            self.end = Some(pos + filled as u64);
        }
        Ok(())
    }
}

// ---- フレームヘッダー (symphonia-bundle-mp3 0.6.1 `header.rs`) ----

const MPEG_HEADER_LEN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MpegVersion {
    Mpeg1,
    Mpeg2,
    Mpeg2p5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MpegLayer {
    Layer1,
    Layer2,
    Layer3,
}

/// フレームヘッダーのうち、判定に使う値。
#[derive(Debug, Clone, Copy)]
struct FrameHeader {
    version: MpegVersion,
    layer: MpegLayer,
    sample_rate: u32,
    is_mono: bool,
    has_crc: bool,
    /// ヘッダーの 4 バイトを除いた、フレームの本体の長さ。
    frame_size: usize,
}

impl FrameHeader {
    fn channel_count(&self) -> usize {
        if self.is_mono { 1 } else { 2 }
    }

    /// ヘッダーと CRC (あれば) の長さ。 `common.rs` 199-202 行。
    fn header_size(&self) -> usize {
        MPEG_HEADER_LEN + if self.has_crc { 2 } else { 0 }
    }

    /// サイド情報の長さ。 `common.rs` 205-212 行。
    fn side_info_len(&self) -> usize {
        match (self.version, self.is_mono) {
            (MpegVersion::Mpeg1, true) => 17,
            (MpegVersion::Mpeg1, false) => 32,
            (_, true) => 9,
            (_, false) => 17,
        }
    }

    /// 1 フレームのサンプル数 (Layer III)。 `common.rs` 155-161 行。
    fn samples_per_frame(&self) -> u32 {
        match self.version {
            MpegVersion::Mpeg1 => 1152,
            _ => 576,
        }
    }
}

const BIT_RATES_MPEG1_L1: [u32; 15] = [
    0, 32_000, 64_000, 96_000, 128_000, 160_000, 192_000, 224_000, 256_000, 288_000, 320_000,
    352_000, 384_000, 416_000, 448_000,
];
const BIT_RATES_MPEG1_L2: [u32; 15] = [
    0, 32_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000, 128_000, 160_000, 192_000, 224_000,
    256_000, 320_000, 384_000,
];
const BIT_RATES_MPEG1_L3: [u32; 15] = [
    0, 32_000, 40_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000, 128_000, 160_000, 192_000,
    224_000, 256_000, 320_000,
];
const BIT_RATES_MPEG2_L1: [u32; 15] = [
    0, 32_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000, 128_000, 144_000, 160_000, 176_000,
    192_000, 224_000, 256_000,
];
const BIT_RATES_MPEG2_L23: [u32; 15] = [
    0, 8_000, 16_000, 24_000, 32_000, 40_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000,
    128_000, 144_000, 160_000,
];

/// 同期の 11 bit が立っているか。 `header.rs` 73-75 行。
fn is_synced(word: u32) -> bool {
    word & 0xffe0_0000 == 0xffe0_0000
}

/// ヘッダーが有効でありうるかの簡易な確かめ。 `header.rs` 51-70 行。
fn check_header(word: u32) -> bool {
    // 版 (0x1 は不可)、Layer (0x0 は不可)、ビットレート (0xf は不可)、サンプルレート (0x3 は不可)
    (word >> 19) & 0x3 != 0x1
        && (word >> 17) & 0x3 != 0x0
        && (word >> 12) & 0xf != 0xf
        && (word >> 10) & 0x3 != 0x3
}

/// ヘッダーの 4 バイトを読む。 無効なら `None`。 `header.rs` 102-235 行。
/// フリービットレート (ビットレート欄 0) と、Layer II の許されない組み合わせも無効にする。
fn parse_frame_header(word: u32) -> Option<FrameHeader> {
    let version = match (word & 0x18_0000) >> 19 {
        0b00 => MpegVersion::Mpeg2p5,
        0b10 => MpegVersion::Mpeg2,
        0b11 => MpegVersion::Mpeg1,
        _ => return None,
    };
    let layer = match (word & 0x6_0000) >> 17 {
        0b01 => MpegLayer::Layer3,
        0b10 => MpegLayer::Layer2,
        0b11 => MpegLayer::Layer1,
        _ => return None,
    };
    let bitrate_index = ((word & 0xf000) >> 12) as usize;
    let bitrate = match (bitrate_index, version, layer) {
        (0b0000 | 0b1111, _, _) => return None,
        (i, MpegVersion::Mpeg1, MpegLayer::Layer1) => BIT_RATES_MPEG1_L1[i],
        (i, MpegVersion::Mpeg1, MpegLayer::Layer2) => BIT_RATES_MPEG1_L2[i],
        (i, MpegVersion::Mpeg1, MpegLayer::Layer3) => BIT_RATES_MPEG1_L3[i],
        (i, _, MpegLayer::Layer1) => BIT_RATES_MPEG2_L1[i],
        (i, _, _) => BIT_RATES_MPEG2_L23[i],
    };
    let sample_rate = match ((word & 0xc00) >> 10, version) {
        (0b00, MpegVersion::Mpeg1) => 44_100,
        (0b01, MpegVersion::Mpeg1) => 48_000,
        (0b10, MpegVersion::Mpeg1) => 32_000,
        (0b00, MpegVersion::Mpeg2) => 22_050,
        (0b01, MpegVersion::Mpeg2) => 24_000,
        (0b10, MpegVersion::Mpeg2) => 16_000,
        (0b00, MpegVersion::Mpeg2p5) => 11_025,
        (0b01, MpegVersion::Mpeg2p5) => 12_000,
        (0b10, MpegVersion::Mpeg2p5) => 8_000,
        _ => return None,
    };
    // モード: 0b11 だけがモノラル (ステレオ・ジョイント・デュアルモノは 2 チャンネル)
    let is_mono = (word & 0xc0) >> 6 == 0b11;
    // Layer II の、チャンネルの形式とビットレートの許されない組み合わせ
    if layer == MpegLayer::Layer2 {
        let invalid = if is_mono {
            matches!(bitrate, 224_000 | 256_000 | 320_000 | 384_000)
        } else {
            matches!(bitrate, 32_000 | 48_000 | 56_000 | 80_000)
        };
        if invalid {
            return None;
        }
    }
    let has_padding = word & 0x200 != 0;
    let has_crc = word & 0x1_0000 == 0;
    let factor = match (layer, version) {
        (MpegLayer::Layer1, _) => 12,
        (MpegLayer::Layer2, _) | (MpegLayer::Layer3, MpegVersion::Mpeg1) => 144,
        (MpegLayer::Layer3, _) => 72,
    };
    // Layer I のスロットは 4 バイト、ほかは 1 バイト
    let slot_size = if layer == MpegLayer::Layer1 { 4 } else { 1 };
    let frame_size_slots = (factor * bitrate / sample_rate) as usize + usize::from(has_padding);
    let frame_size = (frame_size_slots * slot_size).saturating_sub(MPEG_HEADER_LEN);
    Some(FrameHeader {
        version,
        layer,
        sample_rate,
        is_mono,
        has_crc,
        frame_size,
    })
}

/// 同期の語が、`header` に似たヘッダーか。 版・Layer・サンプルレート・チャンネル数が同じ。
/// `demuxer.rs` 643-656 行。
fn is_frame_header_similar(header: &FrameHeader, word: u32) -> bool {
    parse_frame_header(word).is_some_and(|candidate| {
        header.version == candidate.version
            && header.layer == candidate.layer
            && header.sample_rate == candidate.sample_rate
            && header.channel_count() == candidate.channel_count()
    })
}

// ---- 第 1 段: probe が MP3 のフレームの候補を探す ----

/// probe が 1 回の探索で読む上限 (バイト)。 symphonia-core 0.6.1 `probe.rs` 304 行
/// (`ProbeOptions::max_probe_depth` の既定、1 MiB)。 ID3v2 を読み飛ばすたびに数え直す。
const PROBE_LIMIT: u64 = 1024 * 1024;

/// probe が最初に MP3 のフレームとして選ぶ位置を返す。 見つからなければ `None`。
///
/// symphonia-core 0.6.1 `probe.rs` の `Probe::probe` (429-472 行)・`next` (548-598 行)・`find_reader` (667-720 行)・
/// `score` (723-745 行) を写す。 1 バイトずつ 2 バイトの窓を進め、窓が MP3 の印 (`0xFF` と版・Layer の有効な組の
/// 2 バイト目、`demuxer.rs` 90-137 行) か `ID3` に当たったとき、
/// - `ID3`: ID3v2 を読み飛ばし、そこから探索をやり直す (数えも戻す)。 footer は読み飛ばさない
///   (symphonia の `read_id3v2` は footer を読まず、footer の `3DI` と後ろは次の探索が読み飛ばす)。
/// - MP3 の印: `MpaReader::score` (`demuxer.rs` 50-79 行) を通れば、その位置を返す。
///
/// 探索の途中でファイルの終わりに達する・上限を超える・ID3v2 が読めないときは `None`
/// (probe は失敗し、MP3 と判定されない)。
/// FLAC・Ogg・APE の印の候補は読まない。 それらが先にある入力は、MP3 のコンテナと判定されない。
fn find_first_frame_candidate(
    window: &mut SourceWindow<'_>,
    start: u64,
) -> Result<Option<u64>, DecodeError> {
    let mut segment_start = start;
    'segments: loop {
        let mut pos = segment_start;
        let mut count: u64 = 0;
        let mut pair: u16 = 0;
        loop {
            let Some(byte) = window.byte(pos)? else {
                return Ok(None);
            };
            pos += 1;
            pair = (pair << 8) | u16::from(byte);
            count += 1;
            if count > PROBE_LIMIT {
                return Ok(None);
            }
            // 窓が 2 バイトそろうまでは印を探さない
            if count < 2 {
                continue;
            }
            let candidate = pos - 2;
            let [first, second] = pair.to_be_bytes();
            if first == b'I' && second == b'D' {
                if window.byte(pos)? == Some(b'3') {
                    match id3v2_end(window, candidate)? {
                        Some(end) => {
                            segment_start = end;
                            continue 'segments;
                        }
                        None => return Ok(None),
                    }
                }
            } else if is_mpeg_marker(first, second) && scores_as_mpeg(window, candidate)? {
                return Ok(Some(candidate));
            }
        }
    }
}

/// MP3 (Layer I・II・III) の印の 2 バイトか。 `demuxer.rs` 90-137 行の 18 通り
/// (`0xFF`、同期の 3 bit、版が 0b00・0b10・0b11、Layer が 0b01〜0b11、CRC の有無は問わない)。
fn is_mpeg_marker(first: u8, second: u8) -> bool {
    first == 0xFF
        && second & 0xE0 == 0xE0
        && (second >> 3) & 0x3 != 0x1
        && (second >> 1) & 0x3 != 0x0
}

/// `MpaReader::score` (`demuxer.rs` 50-79 行): 候補のヘッダーが有効で、フレームの本体の後ろに
/// 同期した有効なヘッダーが続くか。 読めない (ファイルの終わり) ときは偽。
fn scores_as_mpeg(window: &mut SourceWindow<'_>, candidate: u64) -> Result<bool, DecodeError> {
    let Some(first) = window.word(candidate)? else {
        return Ok(false);
    };
    let Some(header) = parse_frame_header(first) else {
        return Ok(false);
    };
    let next = candidate + (MPEG_HEADER_LEN + header.frame_size) as u64;
    let Some(second) = window.word(next)? else {
        return Ok(false);
    };
    Ok(is_synced(second) && parse_frame_header(second).is_some())
}

/// `candidate` から始まる ID3v2 の、後ろの位置 (ヘッダー 10 バイト + 本体の大きさ)。 symphonia の
/// `read_id3v2` (symphonia-metadata 0.6.1 `id3v2/mod.rs` 103-160、361-392 行) が読み終える位置。
/// ヘッダーを読めない・版が範囲外・v2.2 の圧縮のときは、symphonia の probe が失敗するので `None`。
fn id3v2_end(window: &mut SourceWindow<'_>, candidate: u64) -> Result<Option<u64>, DecodeError> {
    let Some(header) = window.bytes(candidate, 10)? else {
        return Ok(None);
    };
    let (major, minor, flags) = (header[3], header[4], header[5]);
    if major == 0xFF || minor == 0xFF || !(2..=4).contains(&major) {
        return Ok(None);
    }
    if major == 2 && flags & 0x40 != 0 {
        return Ok(None);
    }
    // 大きさは syncsafe (各バイトの下位 7 bit) で 28 bit
    let size = header[6..10]
        .iter()
        .fold(0u64, |size, &byte| (size << 7) | u64::from(byte & 0x7F));
    Ok(Some(candidate + 10 + size))
}

// ---- 第 2 段: MP3 のリーダーが最初のフレームを決める ----

/// ヘッダーの語に同期する。 戻り値は語と、語の後ろの位置。 ファイルの終わりに達したら `None`。
/// `header.rs` 78-100 行の `sync_frame` を写す。
fn sync_frame(window: &mut SourceWindow<'_>, pos: u64) -> Result<Option<(u32, u64)>, DecodeError> {
    let mut sync = 0u32;
    let mut pos = pos;
    loop {
        while !is_synced(sync) {
            let Some(byte) = window.byte(pos)? else {
                return Ok(None);
            };
            pos += 1;
            sync = (sync << 8) | u32::from(byte);
        }
        if check_header(sync) {
            return Ok(Some((sync, pos)));
        }
        let Some(byte) = window.byte(pos)? else {
            return Ok(None);
        };
        pos += 1;
        sync = (sync << 8) | u32::from(byte);
    }
}

/// `pos` から最初のフレームを決める。 戻り値はヘッダーと、ヘッダーを含むフレームのバイト列。
/// フレームを読み切れない (ファイルの終わり) ときは `None`。
///
/// `read_mpeg_frame_strict` (`demuxer.rs` 584-640 行) を写す。
/// 無効なヘッダーを読み飛ばして次の同期を探し (`read_mpeg_frame`)、フレームを読んだ後、次のヘッダーの語が
/// 読めれば、それが同期していて似ていることを確かめる。 通らなければフレームの 2 バイト目から探し直す。
/// 次のヘッダーの語が読めない (ファイルの終わり) ときは確かめずに受け入れる。
///
/// この段は symphonia と同じく読む範囲に上限がない (不合格のフレームの 2 バイト目から探し直し続ける)。
/// 止まるのはファイルの終わり、キャンセル (`SourceWindow` が塊を読む前に確かめる)、読み取りのエラー (`DecodeError::Io`) のときだけ。
fn read_first_frame_strict(
    window: &mut SourceWindow<'_>,
    mut pos: u64,
) -> Result<Option<(FrameHeader, Vec<u8>)>, DecodeError> {
    loop {
        let (header, word, body_pos) = loop {
            let Some((sync, after_word)) = sync_frame(window, pos)? else {
                return Ok(None);
            };
            pos = after_word;
            if let Some(header) = parse_frame_header(sync) {
                break (header, sync, after_word);
            }
        };
        let Some(body) = window.bytes(body_pos, header.frame_size)? else {
            return Ok(None);
        };
        let next_pos = body_pos + header.frame_size as u64;
        if let Some(next_word) = window.word(next_pos)?
            && (!is_synced(next_word) || !is_frame_header_similar(&header, next_word))
        {
            // 乱数に同期しただけとみなし、このフレームの 2 バイト目から探し直す
            pos = body_pos - MPEG_HEADER_LEN as u64 + 1;
            continue;
        }
        let mut frame = Vec::with_capacity(MPEG_HEADER_LEN + body.len());
        frame.extend_from_slice(&word.to_be_bytes());
        frame.extend_from_slice(&body);
        return Ok(Some((header, frame)));
    }
}

// ---- タグの判定 (symphonia-bundle-mp3 0.6.1 `demuxer.rs`) ----

const XING_TAG_ID: &[u8; 4] = b"Xing";
const INFO_TAG_ID: &[u8; 4] = b"Info";
const VBRI_TAG_ID: &[u8; 4] = b"VBRI";

/// 最初のフレームのタグを判定する。 `try_new` (414-472 行) と同じ順で、Xing/Info を読み、
/// 読めなければ VBRI を読む。 Xing/Info が読めたら、総フレーム数の印がなくても VBRI は読まない。
fn classify_first_frame(header: &FrameHeader, frame: &[u8]) -> FrameCountHeader {
    if let Some(tag) = read_info_tag(frame, header) {
        return match tag.frames {
            Some(frames) => FrameCountHeader::Present(HeaderFrames {
                kind: tag.kind,
                frames,
                samples_per_frame: header.samples_per_frame(),
            }),
            None => FrameCountHeader::Absent,
        };
    }
    match read_vbri_tag(frame, header) {
        Some(frames) => FrameCountHeader::Present(HeaderFrames {
            kind: HeaderKind::Vbri,
            frames,
            samples_per_frame: header.samples_per_frame(),
        }),
        None => FrameCountHeader::Absent,
    }
}

struct InfoTag {
    kind: HeaderKind,
    /// 総フレーム数。 flags の印がなければ `None`。
    frames: Option<u32>,
}

fn be_u32(buf: &[u8], at: usize) -> Option<u32> {
    let bytes = buf.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Xing/Info のタグを読む。 `try_read_info_tag` (761-765 行)。 タグがない、または欄がフレームに
/// 収まらないときは `None` (symphonia は読めなかったエラーを `None` にする)。
///
/// 条件は `is_maybe_info_tag` (942-968 行): Layer III で、フレームの先頭から 4 + サイド情報の長さ (CRC を
/// 含めない) の位置に `Xing`・`Info` と、続く 4 バイト (flags) があり、ヘッダー (と CRC) の後ろからその位置
/// までがすべて 0。 欄の読み取りは `try_read_info_tag_inner` (767-935 行): flags の順にフレーム数・バイト数・
/// TOC (100)・品質を読む。 どれかが収まらなければ `None`。
///
/// その後ろの LAME 拡張 (820-899 行) は読まない。 symphonia は、残りが 24 バイト以上のときだけ最初の 24 バイトを、
/// さらに 12 バイト以上残っているときだけ続きの 12 バイト (タグの CRC の 2 バイトを含む) を読むので、読み取りが
/// 収まらずにタグ全体が `None` になる経路がない。 拡張の有無・長さ・エンコーダー名・タグの CRC は判定に影響せず、
/// 遅延とパディングは呼び出し側が `Track::delay`・`Track::padding` から受け取る (`agrees_with`)。
fn read_info_tag(frame: &[u8], header: &FrameHeader) -> Option<InfoTag> {
    const MIN_XING_TAG_LEN: usize = 8;

    if header.layer != MpegLayer::Layer3 {
        return None;
    }
    let offset = MPEG_HEADER_LEN + header.side_info_len();
    if frame.len() < offset + MIN_XING_TAG_LEN {
        return None;
    }
    let kind = match &frame[offset..offset + 4] {
        id if id == XING_TAG_ID => HeaderKind::Xing,
        id if id == INFO_TAG_ID => HeaderKind::Info,
        _ => return None,
    };
    if frame[header.header_size()..offset].iter().any(|&b| b != 0) {
        return None;
    }

    let tag = &frame[offset..];
    let flags = be_u32(tag, 4)?;
    let mut cursor = 8usize;
    let mut frames = None;
    if flags & 0x1 != 0 {
        frames = Some(be_u32(tag, cursor)?);
        cursor += 4;
    }
    if flags & 0x2 != 0 {
        be_u32(tag, cursor)?;
        cursor += 4;
    }
    if flags & 0x4 != 0 {
        if tag.len() < cursor + 100 {
            return None;
        }
        cursor += 100;
    }
    if flags & 0x8 != 0 {
        be_u32(tag, cursor)?;
    }

    Some(InfoTag { kind, frames })
}

/// VBRI のタグのフレーム数を読む。 タグがなければ `None`。
///
/// 条件は `try_read_vbri_tag_inner` (986-1020 行) と `is_maybe_vbri_tag` (1023-1046 行): Layer III で、
/// フレームの長さがヘッダーの 4 + 32 バイトの後ろに 26 バイト以上あり、その位置に `VBRI`、ヘッダー (と CRC)
/// の後ろからその位置までがすべて 0、版が 1。 版 (2)、遅延 (2)、品質 (2)、バイト数 (4)、フレーム数 (4) の順。
fn read_vbri_tag(frame: &[u8], header: &FrameHeader) -> Option<u32> {
    const VBRI_TAG_OFFSET: usize = MPEG_HEADER_LEN + 32;
    const MIN_VBRI_TAG_LEN: usize = 26;

    if header.layer != MpegLayer::Layer3 {
        return None;
    }
    if frame.len() < VBRI_TAG_OFFSET + MIN_VBRI_TAG_LEN {
        return None;
    }
    if &frame[VBRI_TAG_OFFSET..VBRI_TAG_OFFSET + 4] != VBRI_TAG_ID {
        return None;
    }
    if frame[header.header_size()..VBRI_TAG_OFFSET]
        .iter()
        .any(|&b| b != 0)
    {
        return None;
    }
    let version = u16::from_be_bytes([frame[VBRI_TAG_OFFSET + 4], frame[VBRI_TAG_OFFSET + 5]]);
    if version != 1 {
        return None;
    }
    be_u32(frame, VBRI_TAG_OFFSET + 4 + 2 + 2 + 2 + 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MPEG-1 Layer III、44100 Hz、モノラル、CRC なしのヘッダー。
    fn mono_header() -> FrameHeader {
        parse_frame_header(0xFFFB_90C0).expect("有効なヘッダー")
    }

    /// 長さ `len` のフレーム。 サイド情報の直後 (21 バイト目) に総フレーム数 10 の Info (flags は `flags`)、
    /// 続けて `encoder` から始まる LAME 拡張の形の 0 以外のバイトを、フレームの終わりまで置く。
    /// flags の印のある欄は、フレーム数 (10)、バイト数 (0)、TOC (0)、品質 (0) の順。 収まらない分は切る。
    fn info_frame(len: usize, flags: u32, encoder: Option<&[u8; 9]>) -> Vec<u8> {
        let mut frame = vec![0u8; len];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0xC0]);
        let mut fields = b"Info".to_vec();
        fields.extend_from_slice(&flags.to_be_bytes());
        if flags & 0x1 != 0 {
            fields.extend_from_slice(&10u32.to_be_bytes());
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
        if let Some(encoder) = encoder {
            fields.extend_from_slice(encoder);
            fields.resize(fields.len() + 40, 0x55);
        }
        let end = (21 + fields.len()).min(len);
        frame[21..end].copy_from_slice(&fields[..end - 21]);
        frame
    }

    fn classify(frame: &[u8]) -> FrameCountHeader {
        classify_first_frame(&mono_header(), frame)
    }

    fn info_10() -> FrameCountHeader {
        FrameCountHeader::Present(HeaderFrames {
            kind: HeaderKind::Info,
            frames: 10,
            samples_per_frame: 1152,
        })
    }

    #[test]
    fn lame_extension_never_changes_the_result() {
        // symphonia は LAME 拡張 (36 バイト。 タグの CRC の 2 バイトを含む) を、残りが 24 バイト以上、
        // 続きは 12 バイト以上のときだけ読むので、拡張の長さ・エンコーダー名・ヘッダーの CRC の有無で
        // 判定が変わらない (実在のフレームでの突き合わせは `mp3_header_tests` の
        // `lame_extension_length_agrees_with_symphonia`)。 欄 (flags 1) の終わりは 21 + 12 = 33 バイト
        let encoders: [Option<&[u8; 9]>; 4] =
            [None, Some(b"LAME3.100"), Some(b"Lavf58.76"), Some(&[0; 9])];
        for header_word in [0xFFFB_90C0u32, 0xFFFA_90C0] {
            let header = parse_frame_header(header_word).expect("有効なヘッダー");
            for len in [33, 34, 56, 57, 58, 68, 69, 70, 71, 72, 73] {
                for encoder in encoders {
                    let mut frame = info_frame(len, 0x1, encoder);
                    frame[..4].copy_from_slice(&header_word.to_be_bytes());
                    assert_eq!(
                        classify_first_frame(&header, &frame),
                        info_10(),
                        "ヘッダー {header_word:#x}、長さ {len}、エンコーダー {encoder:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn tag_fields_must_fit_exactly_in_the_frame() {
        // 欄の終わりがフレームの終わりにちょうど収まれば `Present`、1 バイト足りなければ `Absent`。
        // 欄は 21 バイト目から、識別子 4 + flags 4 + 印のある欄 (フレーム数 4、バイト数 4、TOC 100、品質 4)
        assert_eq!(classify(&info_frame(33, 0x1, None)), info_10());
        assert_eq!(
            classify(&info_frame(32, 0x1, None)),
            FrameCountHeader::Absent
        );
        assert_eq!(classify(&info_frame(37, 0x1 | 0x2, None)), info_10());
        assert_eq!(
            classify(&info_frame(36, 0x1 | 0x2, None)),
            FrameCountHeader::Absent
        );
        assert_eq!(classify(&info_frame(133, 0x1 | 0x4, None)), info_10());
        assert_eq!(
            classify(&info_frame(132, 0x1 | 0x4, None)),
            FrameCountHeader::Absent
        );
        assert_eq!(classify(&info_frame(37, 0x1 | 0x8, None)), info_10());
        assert_eq!(
            classify(&info_frame(36, 0x1 | 0x8, None)),
            FrameCountHeader::Absent
        );
        // 総フレーム数の印だけのフレーム数の欄が収まらない (flags の欄までしかない) ときも `Absent`
        assert_eq!(
            classify(&info_frame(29, 0x1, None)),
            FrameCountHeader::Absent
        );
    }

    #[test]
    fn header_fields_follow_symphonia() {
        // 候補のヘッダー (版・Layer・ビットレート・サンプルレート・モードから決まる値)
        let mpeg1 = parse_frame_header(0xFFFB_90C0).expect("MPEG-1 Layer III");
        assert_eq!(mpeg1.frame_size, 413); // 417 - 4
        assert_eq!(mpeg1.samples_per_frame(), 1152);
        assert_eq!(mpeg1.side_info_len(), 17);
        let mpeg2 = parse_frame_header(0xFFF3_80C0).expect("MPEG-2 Layer III");
        assert_eq!(mpeg2.frame_size, 204); // 208 - 4
        assert_eq!(mpeg2.samples_per_frame(), 576);
        assert_eq!(mpeg2.side_info_len(), 9);
        // 無効: フリービットレート、ビットレート 15、サンプルレート 3、版 1、Layer 0
        assert!(parse_frame_header(0xFFFB_00C0).is_none());
        assert!(parse_frame_header(0xFFFB_F0C0).is_none());
        assert!(parse_frame_header(0xFFFB_9CC0).is_none());
        assert!(parse_frame_header(0xFFEB_90C0).is_none());
        assert!(parse_frame_header(0xFFF9_90C0).is_none());
        // Layer II のモノラルで許されないビットレート (224 kbps)
        assert!(parse_frame_header(0xFFFD_C0C0).is_none());
    }
}
