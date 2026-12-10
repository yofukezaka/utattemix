//! `scan_ogg_pages` のテスト。 判定の規則は
//! `docs/superpowers/specs/2026-12-10-f011-corrupt-flac-ogg-detection.md` の `### Ogg の判定` にある。

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use crate::ogg_scan::{OggVerdict, scan_ogg_pages};
use crate::test_ogg::{
    BOS, EOS, FIVE_BYTES, FailingReader, concat, ogg_page, ogg_page_with_body, refresh_crc,
    small_page, stream,
};

fn scan(bytes: Vec<u8>) -> OggVerdict {
    scan_ogg_pages(&mut Cursor::new(bytes)).expect("読み取りは失敗しない")
}

#[test]
fn o1_single_stream_is_intact() {
    assert_eq!(scan(concat(&stream(1, 3))), OggVerdict::Intact);
    // BOS のページの sequence は 0 でなくてよい
    let shifted = [
        small_page(BOS, 1, 5),
        small_page(0, 1, 6),
        small_page(EOS, 1, 7),
    ];
    assert_eq!(scan(concat(&shifted)), OggVerdict::Intact);
}

#[test]
fn o1_zero_segments_and_large_pages_are_intact() {
    let big_body = vec![0x5A; 255 * 255];
    let big_segments = vec![255u8; 255];
    let pages = [
        small_page(BOS, 1, 0),
        ogg_page(0, 1, 1, 0, &[], &[]),
        ogg_page(0, 1, 2, 0, &big_segments, &big_body),
        small_page(EOS, 1, 3),
    ];
    assert_eq!(scan(concat(&pages)), OggVerdict::Intact);
}

#[test]
fn o1_oggs_inside_a_body_is_intact() {
    let pages = [
        small_page(BOS, 1, 0),
        ogg_page_with_body(0, 1, 1, b"xxOggS\0\0yy"),
        small_page(EOS, 1, 2),
    ];
    assert_eq!(scan(concat(&pages)), OggVerdict::Intact);
}

#[test]
fn o2_crc() {
    let pages = stream(1, 3);
    // 本体の 1 バイトを変える (CRC 欄はそのまま)。 本体は 28 バイト目から (segment table は 1 バイト)
    let mut body_changed = pages.clone();
    body_changed[1][28] ^= 0x01;
    assert_eq!(scan(concat(&body_changed)), OggVerdict::Corrupt);
    // CRC 欄の 1 バイトだけを変える
    let mut crc_changed = pages.clone();
    crc_changed[1][22] ^= 0x01;
    assert_eq!(scan(concat(&crc_changed)), OggVerdict::Corrupt);
    // 本体を変えて組み立て直したものは壊れていない
    let mut rebuilt = pages.clone();
    rebuilt[1] = ogg_page_with_body(0, 1, 1, b"changed");
    assert_eq!(scan(concat(&rebuilt)), OggVerdict::Intact);
}

#[test]
fn o3_sequence() {
    let with_second_sequence =
        |sequence: u32| concat(&[small_page(BOS, 1, 10), small_page(EOS, 1, sequence)]);
    assert_eq!(scan(with_second_sequence(11)), OggVerdict::Intact);
    assert_eq!(scan(with_second_sequence(12)), OggVerdict::Corrupt);
    assert_eq!(scan(with_second_sequence(10)), OggVerdict::Corrupt);
    assert_eq!(scan(with_second_sequence(9)), OggVerdict::Corrupt);
}

#[test]
fn o4_bos() {
    let no_bos_first = [
        small_page(0, 1, 0),
        small_page(0, 1, 1),
        small_page(EOS, 1, 2),
    ];
    assert_eq!(scan(concat(&no_bos_first)), OggVerdict::Corrupt);
    let bos_second = [
        small_page(BOS, 1, 0),
        small_page(BOS, 1, 1),
        small_page(EOS, 1, 2),
    ];
    assert_eq!(scan(concat(&bos_second)), OggVerdict::Corrupt);
}

#[test]
fn o5_truncated() {
    let pages = stream(1, 3);
    let whole = concat(&pages);
    let last_start = pages[0].len() + pages[1].len();
    assert_eq!(scan(whole.clone()), OggVerdict::Intact);
    // (a) ヘッダーの途中
    assert_eq!(scan(whole[..last_start + 10].to_vec()), OggVerdict::Corrupt);
    // (b) segment table の途中 (segment が 1 個あるページで table を 0 バイトだけ残す)
    assert_eq!(scan(whole[..last_start + 27].to_vec()), OggVerdict::Corrupt);
    // (c) 本体の途中
    assert_eq!(scan(whole[..whole.len() - 1].to_vec()), OggVerdict::Corrupt);
}

#[test]
fn o6_eos() {
    let pages = stream(1, 3);
    // 最後のページの EOS を外す
    let mut without_eos_flag = pages.clone();
    without_eos_flag[2] = ogg_page_with_body(0, 1, 2, b"vox-test\x02");
    assert_eq!(scan(concat(&without_eos_flag)), OggVerdict::Corrupt);
    // EOS のページを丸ごと除く
    assert_eq!(scan(concat(&pages[..2])), OggVerdict::Corrupt);
    // EOS のページの後に同じ serial の sequence + 1 のページ
    let mut after_eos = pages.clone();
    after_eos.push(small_page(0, 1, 3));
    assert_eq!(scan(concat(&after_eos)), OggVerdict::Corrupt);
}

#[test]
fn o7_bytes_between_pages() {
    let pages = stream(1, 3);
    let with_gap = |gap: &[u8]| {
        let mut bytes = pages[0].clone();
        bytes.extend_from_slice(gap);
        bytes.extend_from_slice(&pages[1]);
        bytes.extend_from_slice(&pages[2]);
        bytes
    };
    assert_eq!(scan(with_gap(&[])), OggVerdict::Intact);
    assert_eq!(scan(with_gap(&[0x00])), OggVerdict::Corrupt);
    // version を 1 にしたもの (CRC は組み立て直す)
    let mut version_one = pages.clone();
    version_one[1][4] = 1;
    refresh_crc(&mut version_one[1]);
    assert_eq!(scan(concat(&version_one)), OggVerdict::Corrupt);
    // header type に 0x08 を立てたもの (CRC は組み立て直す)
    let mut reserved_bit = pages.clone();
    reserved_bit[1][5] |= 0x08;
    refresh_crc(&mut reserved_bit[1]);
    assert_eq!(scan(concat(&reserved_bit)), OggVerdict::Corrupt);
}

#[test]
fn o8_chain_and_multiplex() {
    let mut chain = stream(1, 2);
    chain.extend(stream(2, 2));
    assert_eq!(scan(concat(&chain)), OggVerdict::Intact);
    let multiplexed = [
        small_page(BOS, 1, 0),
        small_page(BOS, 2, 0),
        small_page(0, 1, 1),
        small_page(0, 2, 1),
        small_page(EOS, 1, 2),
        small_page(EOS, 2, 2),
    ];
    assert_eq!(scan(concat(&multiplexed)), OggVerdict::Intact);
}

#[test]
fn o9_one_bad_serial() {
    let skipped_sequence = [
        small_page(BOS, 1, 0),
        small_page(BOS, 2, 0),
        small_page(0, 1, 1),
        small_page(0, 2, 2),
        small_page(EOS, 1, 2),
        small_page(EOS, 2, 3),
    ];
    assert_eq!(scan(concat(&skipped_sequence)), OggVerdict::Corrupt);
    let serial_two_not_ended = [
        small_page(BOS, 1, 0),
        small_page(BOS, 2, 0),
        small_page(0, 1, 1),
        small_page(0, 2, 1),
        small_page(EOS, 1, 2),
        small_page(0, 2, 2),
    ];
    assert_eq!(scan(concat(&serial_two_not_ended)), OggVerdict::Corrupt);
}

#[test]
fn o10_leading_bytes() {
    let mut with_junk = FIVE_BYTES.to_vec();
    with_junk.extend(concat(&stream(1, 3)));
    assert_eq!(scan(with_junk), OggVerdict::Intact);
    let mut with_id3v2 = b"ID3".to_vec();
    with_id3v2.extend_from_slice(&[0x04, 0x00, 0x00]);
    with_id3v2.extend_from_slice(&[0, 0, 0, 10]);
    with_id3v2.extend_from_slice(&[0; 10]);
    with_id3v2.extend(concat(&stream(1, 3)));
    assert_eq!(scan(with_id3v2), OggVerdict::Intact);
}

#[test]
fn o10_leading_bytes_across_the_search_buffer() {
    // 先頭のバイトが長く、`OggS` が 65536 バイトの境目をまたぐ位置から始まる
    for junk_len in [65_534usize, 65_535, 65_536, 70_000] {
        let mut bytes = vec![0u8; junk_len];
        bytes.extend(concat(&stream(1, 3)));
        assert_eq!(scan(bytes), OggVerdict::Intact, "junk_len = {junk_len}");
    }
}

#[test]
fn o11_leading_bytes_and_missing_page() {
    let pages = stream(1, 4);
    let mut bytes = FIVE_BYTES.to_vec();
    bytes.extend_from_slice(&pages[0]);
    bytes.extend_from_slice(&pages[2]);
    bytes.extend_from_slice(&pages[3]);
    assert_eq!(scan(bytes), OggVerdict::Corrupt);
}

#[test]
fn o12_broken_candidates_before_the_start() {
    let mut broken_pages = Vec::new();
    for sequence in 0..2 {
        let mut page = small_page(BOS, 9, sequence);
        page[22] ^= 0x01;
        broken_pages.push(page);
    }
    // 壊れたページの次が、BOS でないページから始まる列
    let mut starts_without_bos = FIVE_BYTES.to_vec();
    starts_without_bos.extend(concat(&broken_pages));
    starts_without_bos.extend(small_page(0, 1, 1));
    starts_without_bos.extend(small_page(EOS, 1, 2));
    assert_eq!(scan(starts_without_bos), OggVerdict::Corrupt);
    // 壊れたページの次が正しい列
    let mut starts_with_stream = FIVE_BYTES.to_vec();
    starts_with_stream.extend(concat(&broken_pages));
    starts_with_stream.extend(concat(&stream(1, 3)));
    assert_eq!(scan(starts_with_stream), OggVerdict::Intact);
}

#[test]
fn o13_trailing_bytes() {
    let with_tail = |tail: &[u8]| {
        let mut bytes = concat(&stream(1, 3));
        bytes.extend_from_slice(tail);
        bytes
    };
    let mut id3v1 = b"TAG".to_vec();
    id3v1.extend_from_slice(&[0; 125]);
    let mut apev2 = b"APETAGEX".to_vec();
    apev2.extend_from_slice(&[0; 24]);
    assert_eq!(scan(with_tail(&id3v1)), OggVerdict::Intact);
    assert_eq!(scan(with_tail(&apev2)), OggVerdict::Intact);
    assert_eq!(scan(with_tail(&[0x00])), OggVerdict::Intact);
    assert_eq!(scan(with_tail(b"Og")), OggVerdict::Intact);
    // EOS を外した列の後ろのタグは、ページ以外のバイトとして壊れている
    let pages = stream(1, 3);
    let mut without_eos = pages[0].clone();
    without_eos.extend_from_slice(&pages[1]);
    without_eos.extend(ogg_page_with_body(0, 1, 2, b"vox-test\x02"));
    without_eos.extend_from_slice(&id3v1);
    assert_eq!(scan(without_eos), OggVerdict::Corrupt);
    // 全ストリームが EOS で終わった後の、`OggS` で始まる不完全なページ
    let incomplete = small_page(0, 5, 0)[..20].to_vec();
    assert_eq!(scan(with_tail(&incomplete)), OggVerdict::Corrupt);
}

#[test]
fn no_complete_page_is_intact() {
    assert_eq!(scan(Vec::new()), OggVerdict::Intact);
    assert_eq!(scan(b"not an ogg file".to_vec()), OggVerdict::Intact);
}

#[test]
fn w3_read_error_during_scan() {
    let mut reader = FailingReader {
        inner: Cursor::new(concat(&stream(1, 3))),
        remaining: 50,
    };
    let error = scan_ogg_pages(&mut reader).expect_err("読み取りのエラーは返す");
    assert_eq!(error.kind(), io::ErrorKind::Other);
}

/// 1 回目の読み取りが `Interrupted` で、その後は正常に読める読み手。
struct InterruptedOnce {
    inner: Cursor<Vec<u8>>,
    interrupted: bool,
}

impl Read for InterruptedOnce {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.interrupted {
            self.interrupted = true;
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        self.inner.read(buf)
    }
}

impl Seek for InterruptedOnce {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn interrupted_reads_are_retried() {
    let mut reader = InterruptedOnce {
        inner: Cursor::new(concat(&stream(1, 3))),
        interrupted: false,
    };
    assert_eq!(
        scan_ogg_pages(&mut reader).expect("Interrupted は読み直す"),
        OggVerdict::Intact
    );
}
