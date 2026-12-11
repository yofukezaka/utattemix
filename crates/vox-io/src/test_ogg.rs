//! テスト用の Ogg のページのバイト列を作る補助関数。

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use symphonia::core::checksum::Crc32;
use symphonia::core::io::Monitor;

use crate::error::SinkError;
use crate::test_flac::BuiltFlac;

pub(crate) const BOS: u8 = 0x02;
pub(crate) const EOS: u8 = 0x04;

/// CRC 欄を正しく埋めた 1 ページ。 `segments` は segment table、`body` は本体をそのまま入れる。
pub(crate) fn ogg_page(
    header_type: u8,
    serial: u32,
    sequence: u32,
    granule: u64,
    segments: &[u8],
    body: &[u8],
) -> Vec<u8> {
    // segment の数は 1 バイトで書く。 255 を超えると黙って切り捨てるため、ここで止める
    assert!(segments.len() <= 255, "segment の数は 255 以下");
    let mut page = b"OggS".to_vec();
    page.push(0); // version
    page.push(header_type);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&sequence.to_le_bytes());
    page.extend_from_slice(&[0, 0, 0, 0]); // CRC 欄 (計算のために 0)
    page.push(segments.len() as u8);
    page.extend_from_slice(segments);
    page.extend_from_slice(body);
    refresh_crc(&mut page);
    page
}

/// ページの CRC 欄を、今のページの内容から計算し直して書き込む。
pub(crate) fn refresh_crc(page: &mut [u8]) {
    page[22..26].copy_from_slice(&[0, 0, 0, 0]);
    let mut crc = Crc32::new(0);
    crc.process_buf_bytes(page);
    page[22..26].copy_from_slice(&crc.crc().to_le_bytes());
}

/// 本体の長さから segment table を作ったページ。 255 ごとに区切り、最後は 255 未満にする。 granule は 0。
pub(crate) fn ogg_page_with_body(
    header_type: u8,
    serial: u32,
    sequence: u32,
    body: &[u8],
) -> Vec<u8> {
    assert!(
        body.len() / 255 < 255,
        "本体は 254 × 255 + 254 バイト以下 (segment の数が 255 以下)"
    );
    let mut segments = vec![255u8; body.len() / 255];
    segments.push((body.len() % 255) as u8);
    ogg_page(header_type, serial, sequence, 0, &segments, body)
}

/// ページ (や途中のバイト列) を順につないだバイト列。
pub(crate) fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.iter().flatten().copied().collect()
}

/// 本体 1 バイトの小さなページ。
pub(crate) fn small_page(header_type: u8, serial: u32, sequence: u32) -> Vec<u8> {
    ogg_page_with_body(header_type, serial, sequence, b"x")
}

/// 最初のページの前に置く、`OggS` を含まない 5 バイト。
pub(crate) const FIVE_BYTES: [u8; 5] = [0x00, 0x11, 0x22, 0x33, 0x44];

/// `stream(1, 3)` の 3 つ目の sequence を 3 にしたもの (2 つ目と 3 つ目の間で sequence を飛ばす。 O3)。
pub(crate) fn skipped_sequence_stream() -> Vec<u8> {
    let mut pages = stream(1, 3);
    pages[2] = ogg_page_with_body(EOS, 1, 3, b"vox-test\x02");
    concat(&pages)
}

/// `stream(1, 3)` の 1 つ目と 2 つ目の間に `0x00` を 1 バイト入れたもの (O7)。
pub(crate) fn byte_between_pages_stream() -> Vec<u8> {
    let pages = stream(1, 3);
    concat(&[
        pages[0].clone(),
        vec![0x00],
        pages[1].clone(),
        pages[2].clone(),
    ])
}

/// 先頭の 5 バイトの後に、`stream(1, 4)` の 2 つ目のページを欠いた列 (O11)。
pub(crate) fn leading_bytes_and_missing_page() -> Vec<u8> {
    let pages = stream(1, 4);
    concat(&[
        FIVE_BYTES.to_vec(),
        pages[0].clone(),
        pages[2].clone(),
        pages[3].clone(),
    ])
}

/// 先頭から `remaining` バイトを読んだ後、読むたびに `ErrorKind::Other` を返す読み手。
pub(crate) struct FailingReader {
    pub inner: Cursor<Vec<u8>>,
    pub remaining: usize,
}

impl Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Err(io::Error::from(io::ErrorKind::Other));
        }
        let len = buf.len().min(self.remaining);
        let read = self.inner.read(&mut buf[..len])?;
        self.remaining -= read;
        Ok(read)
    }
}

impl Seek for FailingReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// 1 つの serial のページ列。 最初が BOS、最後が EOS、sequence は 0 から 1 ずつ。
/// 本体は `b"vox-test"` にページ番号の 1 バイトを足したもの。
pub(crate) fn stream(serial: u32, pages: usize) -> Vec<Vec<u8>> {
    (0..pages)
        .map(|index| {
            let mut header_type = 0;
            if index == 0 {
                header_type |= BOS;
            }
            if index == pages - 1 {
                header_type |= EOS;
            }
            let mut body = b"vox-test".to_vec();
            body.push(index as u8);
            ogg_page_with_body(header_type, serial, index as u32, &body)
        })
        .collect()
}

/// 最大の長さ (65,307 バイト) のページ。 segment 255 個がすべて 255 で、本体 65,025 バイトを
/// `fill` で埋める。
pub(crate) fn max_len_page(header_type: u8, serial: u32, sequence: u32, fill: u8) -> Vec<u8> {
    let page = ogg_page(
        header_type,
        serial,
        sequence,
        0,
        &[255u8; 255],
        &vec![fill; 255 * 255],
    );
    assert_eq!(page.len(), 65_307, "最大の長さのページ");
    page
}

/// `OggS` を含まない `len` バイト。
pub(crate) fn bytes_without_capture_pattern(len: usize) -> Vec<u8> {
    vec![0u8; len]
}

/// ページにならない `OggS` の候補 (`OggS` の後の version が 0 でない) を `count` 個並べたもの。
pub(crate) fn bad_version_candidates(count: usize) -> Vec<u8> {
    b"OggS\x01".repeat(count)
}

/// `CountingReader` が数える値。 読み手と、確かめを行う側で共有する。
#[derive(Default)]
pub(crate) struct ReadStats {
    bytes: AtomicU64,
    largest_request: AtomicU64,
}

impl ReadStats {
    /// ここまでに元ファイルから読んだバイト数の累計 (seek して読み直した分も数える)。
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// 前回の呼び出し以降の読み取りで、渡されたバッファの長さの最大。 呼ぶと 0 に戻る。
    pub(crate) fn take_largest_request(&self) -> u64 {
        self.largest_request.swap(0, Ordering::Relaxed)
    }
}

/// 読んだバイト数と、読み取りのバッファの長さを数える読み手。
pub(crate) struct CountingReader {
    inner: Cursor<Vec<u8>>,
    stats: Arc<ReadStats>,
}

impl CountingReader {
    pub(crate) fn new(bytes: Vec<u8>) -> (CountingReader, Arc<ReadStats>) {
        let stats = Arc::new(ReadStats::default());
        let reader = CountingReader {
            inner: Cursor::new(bytes),
            stats: Arc::clone(&stats),
        };
        (reader, stats)
    }
}

impl Read for CountingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.stats.bytes.fetch_add(read as u64, Ordering::Relaxed);
        self.stats
            .largest_request
            .fetch_max(buf.len() as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl Seek for CountingReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// `cancel_at` 回目の呼び出しで `Err(SinkError::Cancelled)` を返す確かめ。
/// キャンセルした時点の読んだバイト数の累計を覚え、その後に読んだ量を調べられる。
pub(crate) struct CancelAtCheck {
    cancel_at: usize,
    calls: usize,
    stats: Arc<ReadStats>,
    bytes_at_cancel: Option<u64>,
}

impl CancelAtCheck {
    pub(crate) fn new(cancel_at: usize, stats: Arc<ReadStats>) -> CancelAtCheck {
        CancelAtCheck {
            cancel_at,
            calls: 0,
            stats,
            bytes_at_cancel: None,
        }
    }

    pub(crate) fn check(&mut self) -> Result<(), SinkError> {
        self.calls += 1;
        if self.calls == self.cancel_at {
            self.bytes_at_cancel = Some(self.stats.bytes());
            return Err(SinkError::Cancelled);
        }
        Ok(())
    }

    /// 呼ばれた回数。
    pub(crate) fn calls(&self) -> usize {
        self.calls
    }

    /// キャンセルを返した後に読んだバイト数。 まだキャンセルしていなければ `None`。
    pub(crate) fn bytes_read_after_cancel(&self) -> Option<u64> {
        self.bytes_at_cancel
            .map(|at_cancel| self.stats.bytes() - at_cancel)
    }
}

/// Ogg FLAC の最初のパケット (51 バイトの識別ヘッダー)。 STREAMINFO は `built` のもの。
pub(crate) fn ogg_flac_id_packet(built: &BuiltFlac) -> Vec<u8> {
    let mut id_packet = vec![0x7F];
    id_packet.extend_from_slice(b"FLAC");
    id_packet.extend_from_slice(&[1, 0]); // マッピングの版
    id_packet.extend_from_slice(&[0, 0]); // 続くヘッダーパケットの数 (不明)
    id_packet.extend_from_slice(b"fLaC");
    // STREAMINFO のブロックのヘッダー 4 バイトと本体 34 バイト
    id_packet.extend_from_slice(&built.bytes[4..4 + 38]);
    assert_eq!(id_packet.len(), 51);
    id_packet
}
