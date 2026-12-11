//! `scan_ogg_pages` と `scan_ogg_pages_checked` のテスト。 判定の規則は
//! `docs/superpowers/specs/2026-12-10-f011-corrupt-flac-ogg-detection.md` の `### Ogg の判定` にある。

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use crate::error::SinkError;
use crate::ogg_scan::{OggVerdict, ScanError, scan_ogg_pages, scan_ogg_pages_checked};
use crate::test_ogg::{
    BOS, CancelAtCheck, CountingReader, EOS, FIVE_BYTES, FailingReader, bad_version_candidates,
    bytes_without_capture_pattern, concat, max_len_page, ogg_page, ogg_page_with_body, refresh_crc,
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

// ---- 確かめの間隔 (C4) と、確かめでのキャンセル (C5) ----

/// 連続する 2 回の確かめの間 (最初の読み取りの前から最初の確かめまで、最後の確かめから
/// 走査の終わりまでを含む) に読んだ区間。
struct Interval {
    bytes: u64,
    /// 区間に探索の 1 回の読み取り (バッファ 65,536 バイト) を含むか。
    has_search_read: bool,
}

/// `bytes` を確かめつきで走査し、確かめごとの区間を返す。 走査は壊れていないと判定する。
fn intervals_of(bytes: Vec<u8>) -> Vec<Interval> {
    let (mut reader, stats) = CountingReader::new(bytes);
    let mut intervals = Vec::new();
    let mut last_total = 0u64;
    let verdict = {
        let mut record = || -> Result<(), SinkError> {
            let total = stats.bytes();
            intervals.push(Interval {
                bytes: total - last_total,
                has_search_read: stats.take_largest_request() == 65_536,
            });
            last_total = total;
            Ok(())
        };
        scan_ogg_pages_checked(&mut reader, &mut record).expect("読み取りは失敗しない")
    };
    assert_eq!(verdict, OggVerdict::Intact);
    intervals.push(Interval {
        bytes: stats.bytes() - last_total,
        has_search_read: stats.take_largest_request() == 65_536,
    });
    intervals
}

/// どの区間も、探索の読み取りを含むなら 65,536 以下、含まないなら 65,307 以下。
fn assert_within_limits(name: &str, intervals: &[Interval]) {
    for (index, interval) in intervals.iter().enumerate() {
        let limit = if interval.has_search_read {
            65_536
        } else {
            65_307
        };
        assert!(
            interval.bytes <= limit,
            "{name}: 区間 {index} が {} バイト (上限 {limit}, 探索の読み取り {})",
            interval.bytes,
            interval.has_search_read
        );
    }
    assert!(intervals.len() >= 2, "{name}: 確かめが 1 回以上ある");
}

/// 上限ちょうどの区間 (ページ 1 つの 65,307 バイト) が実際にある。
fn assert_has_full_page_interval(name: &str, intervals: &[Interval]) {
    assert!(
        intervals
            .iter()
            .any(|interval| interval.bytes == 65_307 && !interval.has_search_read),
        "{name}: 65,307 バイトの区間がある"
    );
}

#[test]
fn c4_max_len_pages_stay_within_limits() {
    let pages = [
        max_len_page(BOS, 1, 0, 0x11),
        max_len_page(0, 1, 1, 0x22),
        max_len_page(EOS, 1, 2, 0x33),
    ];
    let intervals = intervals_of(concat(&pages));
    assert_within_limits("3 pages", &intervals);
    assert_has_full_page_interval("3 pages", &intervals);
    // 探索の読み取りは満杯 (ファイルは 195,921 バイトある) なので、65,536 バイトちょうどの区間もある
    assert!(
        intervals
            .iter()
            .any(|interval| interval.bytes == 65_536 && interval.has_search_read)
    );
}

#[test]
fn c4_chain_with_max_len_pages_stays_within_limits() {
    let pages = [
        max_len_page(BOS, 1, 0, 0x11),
        max_len_page(EOS, 1, 1, 0x22),
        max_len_page(BOS, 2, 0, 0x33),
        small_page(EOS, 2, 1),
    ];
    let intervals = intervals_of(concat(&pages));
    assert_within_limits("chain", &intervals);
    assert_has_full_page_interval("chain", &intervals);
}

#[test]
fn c4_long_leading_bytes_stay_within_limits() {
    let mut bytes = bytes_without_capture_pattern(70_000);
    bytes.extend(concat(&[
        max_len_page(BOS, 1, 0, 0x11),
        max_len_page(0, 1, 1, 0x22),
        max_len_page(EOS, 1, 2, 0x33),
    ]));
    let intervals = intervals_of(bytes);
    assert_within_limits("leading bytes", &intervals);
    assert_has_full_page_interval("leading bytes", &intervals);
    // 探索の読み取りが 2 回あり、それぞれが別の区間になる
    let full_search_reads = intervals
        .iter()
        .filter(|interval| interval.bytes == 65_536 && interval.has_search_read)
        .count();
    assert_eq!(full_search_reads, 2);
}

#[test]
fn c4_many_page_candidates_stay_within_limits() {
    // CRC が合わない最大の長さのページ 2 つ (どちらの `OggS` も最初の探索の読み取りの中にある)、
    // version が 0 でない `OggS` を 5,000 個、その後に正しい列
    let mut broken_first = max_len_page(BOS, 9, 0, 0x44);
    broken_first[22] ^= 0x01;
    let mut broken_second = max_len_page(BOS, 9, 1, 0x55);
    broken_second[22] ^= 0x01;
    let mut bytes = concat(&[broken_first, broken_second]);
    bytes.extend(bad_version_candidates(5_000));
    bytes.extend(concat(&stream(1, 3)));
    let intervals = intervals_of(bytes);
    assert_within_limits("candidates", &intervals);
    assert_has_full_page_interval("candidates", &intervals);
}

#[test]
fn c5_cancel_at_nth_check_stops_without_reading() {
    for cancel_at in 1..=3usize {
        let (mut reader, stats) = CountingReader::new(concat(&stream(1, 3)));
        let mut cancel = CancelAtCheck::new(cancel_at, stats);
        let result = scan_ogg_pages_checked(&mut reader, &mut || cancel.check());
        assert!(
            matches!(result, Err(ScanError::Sink(SinkError::Cancelled))),
            "cancel_at = {cancel_at}: {result:?}"
        );
        // n - 1 回目までは止まらず、n 回目で止まる
        assert_eq!(cancel.calls(), cancel_at, "cancel_at = {cancel_at}");
        // n 回目の後は元ファイルを読まない
        assert_eq!(
            cancel.bytes_read_after_cancel(),
            Some(0),
            "cancel_at = {cancel_at}"
        );
    }
}

#[test]
fn c5_cancel_before_the_four_byte_read_after_the_last_page_stops_without_reading() {
    // 1 ページ (BOS かつ EOS) の入力。 確かめは、探索の読み取りの前 (1 回目)、最初のページの候補 (2 回目)、
    // 全ストリームが終わった後の 4 バイトの読み取りの前 (3 回目) の 3 回
    let bytes = concat(&stream(1, 1));
    let (mut reader, stats) = CountingReader::new(bytes.clone());
    let mut cancel = CancelAtCheck::new(3, stats);
    let result = scan_ogg_pages_checked(&mut reader, &mut || cancel.check());
    assert!(
        matches!(result, Err(ScanError::Sink(SinkError::Cancelled))),
        "{result:?}"
    );
    assert_eq!(cancel.calls(), 3);
    assert_eq!(cancel.bytes_read_after_cancel(), Some(0));

    // 境界の反対側: 4 回目でキャンセルする確かめは、走査が 3 回で終わるため呼ばれず、壊れていないと判定される
    let (mut reader, stats) = CountingReader::new(bytes);
    let mut cancel = CancelAtCheck::new(4, stats);
    let result = scan_ogg_pages_checked(&mut reader, &mut || cancel.check());
    assert_eq!(result.expect("読み取りは失敗しない"), OggVerdict::Intact);
    assert_eq!(cancel.calls(), 3);
}
