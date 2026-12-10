//! テスト用の Ogg のページのバイト列を作る補助関数。

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use symphonia::core::checksum::Crc32;
use symphonia::core::io::Monitor;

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
