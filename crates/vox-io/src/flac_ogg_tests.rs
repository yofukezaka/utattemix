//! 壊れた FLAC・Ogg Vorbis の検出のテスト。 `DefaultDecoder` と `check_format` を通す。 期待値は feature doc の表の literal。

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use crate::decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, ReadSeek, check_format};
use crate::error::{DecodeError, LoadError, SinkError};
use crate::test_flac::{BuiltFlac, FlacSpec, build_flac, corrupt_frame};
use crate::test_ogg::{
    BOS, EOS, FIVE_BYTES, FailingReader, byte_between_pages_stream, concat,
    leading_bytes_and_missing_page, ogg_page, ogg_page_with_body, skipped_sequence_stream, stream,
};

/// `DefaultDecoder` の結果。
struct Decoded {
    format: AudioFormat,
    samples: Vec<f32>,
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

/// `DefaultDecoder` で読み、エラーは読み込みの処理と同じ規則で `LoadError` にする。
fn load(file_name: &str, bytes: Vec<u8>) -> Result<Decoded, LoadError> {
    let len = bytes.len() as u64;
    let mut sink = CheckingSink {
        file_name,
        samples: Vec::new(),
    };
    match DefaultDecoder.decode(&mut Cursor::new(bytes), len, &mut sink) {
        Ok(format) => Ok(Decoded {
            format,
            samples: sink.samples,
        }),
        Err(DecodeError::Sink(SinkError::Load(e))) => Err(e),
        Err(DecodeError::Sink(SinkError::Cancelled)) => panic!("キャンセルは要求していない"),
        Err(DecodeError::Unsupported | DecodeError::Corrupt | DecodeError::Io(_)) => {
            Err(LoadError::DecodeFailed {
                file_name: file_name.to_string(),
            })
        }
    }
}

fn decode_failed(file_name: &str) -> LoadError {
    LoadError::DecodeFailed {
        file_name: file_name.to_string(),
    }
}

/// F1: モノラル、ブロック長 16、4 フレーム、ヘッダーの総サンプル数 64。
fn f1_spec() -> FlacSpec {
    FlacSpec {
        channels: 1,
        block_size: 16,
        frames: 4,
        total_samples_in_header: 64,
    }
}

fn f1() -> BuiltFlac {
    build_flac(&f1_spec(), &[])
}

/// F1 から `total_samples_in_header` だけ変えたもの。
fn with_total(total_samples_in_header: u64) -> BuiltFlac {
    build_flac(
        &FlacSpec {
            total_samples_in_header,
            ..f1_spec()
        },
        &[],
    )
}

fn corrupted(built: &BuiltFlac, frames: &[usize]) -> Vec<u8> {
    let mut bytes = built.bytes.clone();
    for &frame in frames {
        corrupt_frame(&mut bytes, built, frame);
    }
    bytes
}

fn truncated(built: &BuiltFlac, len: usize) -> Vec<u8> {
    built.bytes[..len].to_vec()
}

fn sample_count(file_name: &str, bytes: Vec<u8>) -> usize {
    match load(file_name, bytes) {
        Ok(d) => d.samples.len(),
        Err(e) => panic!("読み込めるはずだが {e:?}"),
    }
}

#[test]
fn f1_valid_flac_reads_all_frames() {
    let d = load("f1.flac", f1().bytes).unwrap();
    assert_eq!(
        d.format,
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
    // (n - 32) / 64 の 64 個。 16 bit の値 (n - 32) * 512 を 32768 で割ったもの
    #[rustfmt::skip]
    let expected: [f32; 64] = [
        -0.5, -0.484375, -0.46875, -0.453125, -0.4375, -0.421875, -0.40625, -0.390625,
        -0.375, -0.359375, -0.34375, -0.328125, -0.3125, -0.296875, -0.28125, -0.265625,
        -0.25, -0.234375, -0.21875, -0.203125, -0.1875, -0.171875, -0.15625, -0.140625,
        -0.125, -0.109375, -0.09375, -0.078125, -0.0625, -0.046875, -0.03125, -0.015625,
        0.0, 0.015625, 0.03125, 0.046875, 0.0625, 0.078125, 0.09375, 0.109375,
        0.125, 0.140625, 0.15625, 0.171875, 0.1875, 0.203125, 0.21875, 0.234375,
        0.25, 0.265625, 0.28125, 0.296875, 0.3125, 0.328125, 0.34375, 0.359375,
        0.375, 0.390625, 0.40625, 0.421875, 0.4375, 0.453125, 0.46875, 0.484375,
    ];
    assert_eq!(d.samples, expected);
}

#[test]
fn f2_corrupt_middle_frame_is_decode_failed() {
    let built = f1();
    let result = load("f2.flac", corrupted(&built, &[1]));
    assert_eq!(result.err(), Some(decode_failed("f2.flac")));
}

#[test]
fn f3_corrupt_first_frame_is_decode_failed() {
    let built = f1();
    let result = load("f3.flac", corrupted(&built, &[0]));
    assert_eq!(result.err(), Some(decode_failed("f3.flac")));
}

#[test]
fn f4_truncated_inside_last_frame_is_decode_failed() {
    let built = f1();
    let bytes = truncated(&built, built.frame_offsets[3] + 10);
    assert_eq!(load("f4.flac", bytes).err(), Some(decode_failed("f4.flac")));
}

#[test]
fn f5_truncated_at_last_frame_boundary_is_decode_failed() {
    let built = f1();
    let bytes = truncated(&built, built.frame_offsets[3]);
    assert_eq!(load("f5.flac", bytes).err(), Some(decode_failed("f5.flac")));
}

#[test]
fn f6_header_total_off_by_one_is_decode_failed() {
    assert_eq!(
        load("f6.flac", with_total(65).bytes).err(),
        Some(decode_failed("f6.flac"))
    );
    assert_eq!(
        load("f6.flac", with_total(63).bytes).err(),
        Some(decode_failed("f6.flac"))
    );
    assert_eq!(sample_count("f6.flac", with_total(64).bytes), 64);
}

#[test]
fn f7_unknown_total_samples() {
    let built = with_total(0);
    // (a) 壊していない
    assert_eq!(sample_count("f7a.flac", built.bytes.clone()), 64);
    // (b) 最後のフレームの境目で切る
    let bytes = truncated(&built, built.frame_offsets[3]);
    assert_eq!(sample_count("f7b.flac", bytes), 48);
    // (c) 最後のフレームの途中で切る
    let bytes = truncated(&built, built.frame_offsets[3] + 10);
    assert_eq!(sample_count("f7c.flac", bytes), 48);
    // (e) 最後のフレームを壊す
    assert_eq!(sample_count("f7e.flac", corrupted(&built, &[3])), 48);
    // (f) 最後の 2 つのフレームを壊す
    assert_eq!(sample_count("f7f.flac", corrupted(&built, &[2, 3])), 32);
    // (d) 途中のフレーム (後ろに壊れていないフレームが続く) を壊す
    assert_eq!(
        load("f7d.flac", corrupted(&built, &[1])).err(),
        Some(decode_failed("f7d.flac"))
    );
}

#[test]
fn f8_three_channel_corrupt_flac_is_unsupported_channels() {
    let built = build_flac(
        &FlacSpec {
            channels: 3,
            block_size: 16,
            frames: 4,
            total_samples_in_header: 64,
        },
        &[],
    );
    let result = load("f8.flac", corrupted(&built, &[1]));
    assert_eq!(
        result.err(),
        Some(LoadError::UnsupportedChannels {
            file_name: "f8.flac".to_string(),
            channels: 3
        })
    );
}

// ---- Ogg のページの走査 (W1〜W5) ----

/// `format` と `samples` の呼び出しを数える受け手。
#[derive(Default)]
struct CountingSink {
    format_calls: usize,
    sample_calls: usize,
}

impl DecodeSink for CountingSink {
    fn format(&mut self, _f: AudioFormat) -> Result<(), SinkError> {
        self.format_calls += 1;
        Ok(())
    }

    fn samples(&mut self, _interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.sample_calls += 1;
        Ok(())
    }
}

/// `DefaultDecoder` の `DecodeError` をそのまま見る。 `sink` が 1 度も呼ばれていないことも確かめる。
fn decode_error_of(reader: &mut dyn ReadSeek, len: u64) -> DecodeError {
    let mut sink = CountingSink::default();
    let result = DefaultDecoder.decode(reader, len, &mut sink);
    let error = result.expect_err("読み込めないはず");
    assert_eq!(sink.format_calls, 0, "format を呼ばない");
    assert_eq!(sink.sample_calls, 0, "samples を呼ばない");
    error
}

fn decode_bytes_error(bytes: Vec<u8>) -> DecodeError {
    let len = bytes.len() as u64;
    decode_error_of(&mut Cursor::new(bytes), len)
}

#[test]
fn w1_silently_skipped_ogg_corruption_is_corrupt() {
    assert!(matches!(
        decode_bytes_error(skipped_sequence_stream()),
        DecodeError::Corrupt
    ));
    assert!(matches!(
        decode_bytes_error(byte_between_pages_stream()),
        DecodeError::Corrupt
    ));
}

#[test]
fn w2_unrecognised_ogg_content_is_unsupported() {
    assert!(matches!(
        decode_bytes_error(concat(&stream(1, 3))),
        DecodeError::Unsupported
    ));
}

#[test]
fn w3_read_error_is_io() {
    let bytes = concat(&stream(1, 3));
    let len = bytes.len() as u64;
    let mut reader = FailingReader {
        inner: Cursor::new(bytes),
        remaining: 50,
    };
    assert!(matches!(
        decode_error_of(&mut reader, len),
        DecodeError::Io(_)
    ));
}

/// 位置 `fail_from` 以上 `fail_to` 未満から読もうとするとエラーを返す読み手 (その手前までは読める)。
struct FailingRegionReader {
    inner: Cursor<Vec<u8>>,
    fail_from: u64,
    fail_to: u64,
}

impl Read for FailingRegionReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.inner.position();
        if (self.fail_from..self.fail_to).contains(&pos) {
            return Err(io::Error::from(io::ErrorKind::Other));
        }
        // 失敗する範囲の手前で読みを区切る
        let limit = if pos < self.fail_from {
            usize::try_from(self.fail_from - pos).unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
        let len = buf.len().min(limit);
        self.inner.read(&mut buf[..len])
    }
}

impl Seek for FailingRegionReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn w3_read_error_during_scan_after_probe_is_io() {
    // 先頭の BOS のページは symphonia が認識する Ogg FLAC の識別ヘッダーで、2 ページ目の小さなパケット
    // (先頭の 0xFF は音声のパケットの印) で probe は終わる。 続く 3 ページが約 60000 バイトずつで、
    // 最後の EOS のページは小さい。 走査は 2 つ目の大きなページの途中 (80000 バイト目) で読み取りのエラーに当たる
    let big_body = vec![0x5A; 235 * 255];
    let pages = [
        ogg_page(BOS, 1, 0, 0, &[51], &ogg_flac_id_packet(&f1())),
        ogg_page_with_body(0, 1, 1, &[0xFF, 0xF8, 0x00, 0x00]),
        ogg_page(0, 1, 2, 0, &[255; 235], &big_body),
        ogg_page(0, 1, 3, 0, &[255; 235], &big_body),
        ogg_page(0, 1, 4, 0, &[255; 235], &big_body),
        ogg_page_with_body(EOS, 1, 5, b"x"),
    ];
    let bytes = concat(&pages);
    assert!(bytes.len() > 170_000);
    let len = bytes.len() as u64;
    let mut reader = FailingRegionReader {
        inner: Cursor::new(bytes),
        fail_from: 80_000,
        fail_to: 100_000,
    };
    assert!(matches!(
        decode_error_of(&mut reader, len),
        DecodeError::Io(_)
    ));
}

#[test]
fn w3_truncated_ogg_is_corrupt_not_io() {
    // O5 (c): 最後のページの本体の最後の 1 バイトを欠く
    let mut bytes = concat(&stream(1, 3));
    bytes.pop();
    assert!(matches!(decode_bytes_error(bytes), DecodeError::Corrupt));
}

#[test]
fn w4_leading_bytes_and_missing_page_is_corrupt() {
    // O11: 先頭の 5 バイトの後に、4 ページのうち 2 つ目を欠いた列
    let bytes = leading_bytes_and_missing_page();
    assert!(matches!(decode_bytes_error(bytes), DecodeError::Corrupt));
    // O10: 先頭の 5 バイトの後の壊れていない列は、Corrupt にならない
    let mut intact = FIVE_BYTES.to_vec();
    intact.extend(concat(&stream(1, 3)));
    assert!(matches!(
        decode_bytes_error(intact),
        DecodeError::Unsupported
    ));
}

#[test]
fn w5_ogg_like_bytes_in_flac_padding_still_read_as_flac() {
    // BOS も EOS もない、CRC の合う完全なページ。 走査にかければ壊れていると判定される
    let padding = ogg_page_with_body(0, 9, 3, b"x");
    let built = build_flac(&f1_spec(), &padding);
    assert_eq!(sample_count("w5.flac", built.bytes), 64);
}

/// Ogg FLAC の最初のパケット (51 バイトの識別ヘッダー)。 STREAMINFO は `built` のもの。
fn ogg_flac_id_packet(built: &BuiltFlac) -> Vec<u8> {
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

/// Ogg コンテナに入れた FLAC。 最初のパケット (51 バイトの識別ヘッダー) の後に、フレームを 1 つずつページに入れる。
/// `skip_from` 番目のフレームのページから後の sequence を 1 つ飛ばす。
fn ogg_flac(built: &BuiltFlac, skip_from: Option<usize>) -> Vec<u8> {
    let id_packet = ogg_flac_id_packet(built);
    let frame_count = built.frame_offsets.len();
    let mut pages = vec![ogg_page(BOS, 1, 0, 0, &[51], &id_packet)];
    for index in 0..frame_count {
        let start = built.frame_offsets[index];
        let end = built
            .frame_offsets
            .get(index + 1)
            .copied()
            .unwrap_or(built.bytes.len());
        let frame = &built.bytes[start..end];
        assert!(frame.len() < 255, "1 つの segment に収まる長さ");
        let mut sequence = index as u32 + 1;
        if skip_from.is_some_and(|skip| index >= skip) {
            sequence += 1;
        }
        let header_type = if index == frame_count - 1 { EOS } else { 0 };
        let granule = ((index + 1) * 16) as u64;
        pages.push(ogg_page(
            header_type,
            1,
            sequence,
            granule,
            &[frame.len() as u8],
            frame,
        ));
    }
    concat(&pages)
}

#[test]
fn review_focus_ogg_flac_reprobe_path() {
    let built = f1();
    // 壊れていない Ogg FLAC は、走査を通り (Intact)、probe をやり直し、組の確かめで Unsupported になる
    assert!(matches!(
        decode_bytes_error(ogg_flac(&built, None)),
        DecodeError::Unsupported
    ));
    // sequence を飛ばしたものは、組の確かめより前に Corrupt になる
    assert!(matches!(
        decode_bytes_error(ogg_flac(&built, Some(2))),
        DecodeError::Corrupt
    ));
}
