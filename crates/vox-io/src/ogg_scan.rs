//! Ogg のページを走査して、壊れたファイルを判定する。
//!
//! 判定の規則は `docs/superpowers/specs/2026-12-10-f011-corrupt-flac-ogg-detection.md` の
//! `### Ogg のページの形式` と `### Ogg の判定` にある。
//! 走査はファイル全体をメモリに載せない。 持つのは 1 ページ (最大 65307 バイト) と、
//! 最初のページを探すための固定長の探索用バッファだけである。

use std::collections::HashMap;
use std::io::{self, ErrorKind, SeekFrom};

use symphonia::core::checksum::Crc32;
use symphonia::core::io::Monitor;

use crate::decode::ReadSeek;
use crate::error::SinkError;

/// 走査の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OggVerdict {
    /// 壊れていると分かる箇所がなかった。 完全なページが 1 つもない場合も含む。
    Intact,
    /// ページの CRC・番号の連続・終わりの印などのどれかに当たった。
    Corrupt,
}

const CAPTURE_PATTERN: &[u8; 4] = b"OggS";
/// ヘッダー (capture pattern から segment の数まで) の長さ。
const HEADER_LEN: usize = 27;
/// CRC 欄の位置。
const CRC_RANGE: std::ops::Range<usize> = 22..26;
const HEADER_TYPE_BOS: u8 = 0x02;
const HEADER_TYPE_EOS: u8 = 0x04;
/// header type の予約ビット。 1 つでも立っていればページとしない。
const HEADER_TYPE_RESERVED: u8 = 0xF8;
/// 1 ページの最大の長さ: ヘッダー 27 + segment table 255 + 本体 255 × 255。
const MAX_PAGE_LEN: usize = HEADER_LEN + 255 + 255 * 255;
/// 最初のページを探すときに一度に読む長さ。
const SEARCH_LEN: usize = 65_536;

/// CRC まで確かめた完全なページの、判定に使う値。
struct Page {
    header_type: u8,
    serial: u32,
    sequence: u32,
    /// ページ全体の長さ (バイト)。
    len: u64,
}

/// serial ごとの状態。
struct StreamState {
    /// 直前のページの sequence。
    sequence: u32,
    /// EOS のページを見たか。
    ended: bool,
}

#[derive(Default)]
struct Streams {
    states: HashMap<u32, StreamState>,
    /// まだ EOS で終わっていない serial の数。
    open: usize,
}

impl Streams {
    /// ページを serial の状態に当てはめる。 BOS から番号の連続で並んでいなければ `false`。
    fn accept(&mut self, page: &Page) -> bool {
        let is_bos = page.header_type & HEADER_TYPE_BOS != 0;
        let is_eos = page.header_type & HEADER_TYPE_EOS != 0;
        match self.states.get_mut(&page.serial) {
            None => {
                if !is_bos {
                    return false;
                }
                self.states.insert(
                    page.serial,
                    StreamState {
                        sequence: page.sequence,
                        ended: is_eos,
                    },
                );
                if !is_eos {
                    self.open += 1;
                }
                true
            }
            Some(state) => {
                if state.ended || is_bos || page.sequence != state.sequence.wrapping_add(1) {
                    return false;
                }
                state.sequence = page.sequence;
                if is_eos {
                    state.ended = true;
                    self.open -= 1;
                }
                true
            }
        }
    }

    fn all_ended(&self) -> bool {
        self.open == 0
    }
}

/// `scan_ogg_pages_checked` の失敗。
#[derive(Debug)]
pub(crate) enum ScanError {
    /// 読み取りのエラー (`Interrupted` 以外)。
    Io(io::Error),
    /// 確かめの手段が `Err` を返した。 それ以上は元ファイルを読まない。
    Sink(SinkError),
}

impl From<io::Error> for ScanError {
    fn from(error: io::Error) -> Self {
        ScanError::Io(error)
    }
}

impl From<SinkError> for ScanError {
    fn from(error: SinkError) -> Self {
        ScanError::Sink(error)
    }
}

/// `scan_ogg_pages_checked` を、キャンセルを確かめない (常に続ける) `check` で呼ぶ。
/// 読み取りのエラーは `io::Error` で返す。
/// 走査の単体テストだけが使う (デコーダーは `scan_ogg_pages_checked` を使う)。
#[cfg(test)]
pub(crate) fn scan_ogg_pages(src: &mut dyn ReadSeek) -> io::Result<OggVerdict> {
    match scan_ogg_pages_checked(src, &mut || Ok(())) {
        Ok(verdict) => Ok(verdict),
        Err(ScanError::Io(error)) => Err(error),
        Err(ScanError::Sink(error)) => unreachable!("常に Ok を返す確かめが止めた: {error}"),
    }
}

/// 入力の先頭 (位置 0) から Ogg のページを走査し、壊れているかを判定する。
///
/// 読み位置は戻さない (呼び出し側が戻す)。 `Interrupted` は読み直し、
/// それ以外の読み取りのエラーは `ScanError::Io` で返す。
///
/// `check` は、元ファイルを読むひとまとまりの操作の直前ごとに呼ぶ。 `check` が `Err` を返したら、
/// それ以上読まずに `ScanError::Sink` で返す。
pub(crate) fn scan_ogg_pages_checked(
    src: &mut dyn ReadSeek,
    check: &mut dyn FnMut() -> Result<(), SinkError>,
) -> Result<OggVerdict, ScanError> {
    let mut page_buf = Vec::with_capacity(MAX_PAGE_LEN);
    let Some((mut pos, mut page)) = find_first_page(src, &mut page_buf, check)? else {
        return Ok(OggVerdict::Intact);
    };
    let mut streams = Streams::default();
    loop {
        if !streams.accept(&page) {
            return Ok(OggVerdict::Corrupt);
        }
        pos += page.len;
        if streams.all_ended() {
            check()?;
            if !starts_with_capture_pattern(src, pos)? {
                return Ok(OggVerdict::Intact);
            }
        }
        check()?;
        match read_page(src, pos, &mut page_buf)? {
            Some(next) => page = next,
            None => return Ok(OggVerdict::Corrupt),
        }
    }
}

/// 位置 0 から 1 バイトずつ進め、最初に始まる完全なページとその位置を返す。 なければ `None`。
/// 探索の読み取り 1 回の前と、候補のページを読む前ごとに `check` を呼ぶ。
fn find_first_page(
    src: &mut dyn ReadSeek,
    page_buf: &mut Vec<u8>,
    check: &mut dyn FnMut() -> Result<(), SinkError>,
) -> Result<Option<(u64, Page)>, ScanError> {
    let mut chunk = vec![0u8; SEARCH_LEN];
    let mut base = 0u64;
    loop {
        check()?;
        seek_to(src, base)?;
        let len = fill(src, &mut chunk)?;
        for offset in 0..len.saturating_sub(CAPTURE_PATTERN.len() - 1) {
            if chunk[offset..offset + CAPTURE_PATTERN.len()] != CAPTURE_PATTERN[..] {
                continue;
            }
            let candidate = base + offset as u64;
            check()?;
            if let Some(page) = read_page(src, candidate, page_buf)? {
                return Ok(Some((candidate, page)));
            }
        }
        if len < SEARCH_LEN {
            return Ok(None);
        }
        // 次のチャンクは末尾の 3 バイトと重ねる。 境目をまたぐ `OggS` を見逃さないため。
        base += (len - (CAPTURE_PATTERN.len() - 1)) as u64;
    }
}

/// `pos` から始まる位置のバイトが `OggS` で始まるか。 4 バイトに満たなければ `false`。
fn starts_with_capture_pattern(src: &mut dyn ReadSeek, pos: u64) -> io::Result<bool> {
    let mut bytes = [0u8; 4];
    seek_to(src, pos)?;
    let read = fill(src, &mut bytes)?;
    Ok(read == bytes.len() && bytes == *CAPTURE_PATTERN)
}

/// `pos` から完全なページを読む。 ページの形でない、ファイルの終わりで途切れた、CRC が合わない
/// のどれかなら `None`。
fn read_page(src: &mut dyn ReadSeek, pos: u64, page_buf: &mut Vec<u8>) -> io::Result<Option<Page>> {
    seek_to(src, pos)?;
    page_buf.clear();
    page_buf.resize(HEADER_LEN, 0);
    if fill(src, page_buf)? < HEADER_LEN {
        return Ok(None);
    }
    let is_page_start = page_buf[..4] == CAPTURE_PATTERN[..]
        && page_buf[4] == 0
        && page_buf[5] & HEADER_TYPE_RESERVED == 0;
    if !is_page_start {
        return Ok(None);
    }
    let segment_count = usize::from(page_buf[26]);
    page_buf.resize(HEADER_LEN + segment_count, 0);
    if fill(src, &mut page_buf[HEADER_LEN..])? < segment_count {
        return Ok(None);
    }
    let body_len: usize = page_buf[HEADER_LEN..].iter().map(|&b| usize::from(b)).sum();
    let table_end = page_buf.len();
    page_buf.resize(table_end + body_len, 0);
    if fill(src, &mut page_buf[table_end..])? < body_len {
        return Ok(None);
    }

    let stored_crc = u32::from_le_bytes(page_buf[CRC_RANGE].try_into().expect("4 バイト"));
    page_buf[CRC_RANGE].fill(0);
    let mut crc = Crc32::new(0);
    crc.process_buf_bytes(page_buf);
    if crc.crc() != stored_crc {
        return Ok(None);
    }
    Ok(Some(Page {
        header_type: page_buf[5],
        serial: u32::from_le_bytes(page_buf[14..18].try_into().expect("4 バイト")),
        sequence: u32::from_le_bytes(page_buf[18..22].try_into().expect("4 バイト")),
        len: page_buf.len() as u64,
    }))
}

fn seek_to(src: &mut dyn ReadSeek, pos: u64) -> io::Result<()> {
    src.seek(SeekFrom::Start(pos)).map(|_| ())
}

/// `buf` が埋まるか、ファイルの終わり (読み取りが 0 バイト) に達するまで読み、読めた長さを返す。
/// `Interrupted` は読み直す。
fn fill(src: &mut dyn ReadSeek, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match src.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}
