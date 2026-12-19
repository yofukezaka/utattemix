//! `read_frame_count_header` と `HeaderFrames::agrees_with` のテスト。 検証項目は
//! `docs/superpowers/specs/2026-12-19-f092-corrupt-mp3-detection.md` の `### 判定の対象` と
//! 実装計画の Task 1 の H1〜H10。 期待値は feature doc と、入力から数えた literal。
//!
//! 入力の MP3 は `test_mp3` で組み立てる (音声ファイルは使わない)。 `Present` の期待は
//! 「最初のフレームのタグの総フレーム数」の literal で、symphonia の読み方との一致は H7 が確かめる。

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::error::{DecodeError, SinkError};
use crate::mp3_header::{FrameCountHeader, HeaderFrames, HeaderKind, read_frame_count_header};
use crate::test_mp3::{
    FrameKind, Id3v2Spec, LameSpec, Mp3Spec, TagSpec, XingId, build_mp3, silent_frame, tag_frame,
};

/// 位置 0 から、キャンセルしない確かめで判定する。
fn read(bytes: &[u8]) -> FrameCountHeader {
    read_from(bytes, 0)
}

fn read_from(bytes: &[u8], start: u64) -> FrameCountHeader {
    let mut src = Cursor::new(bytes);
    read_frame_count_header(&mut src, start, &mut || Ok(())).expect("読み取りは成功する")
}

fn present(kind: HeaderKind, frames: u32, samples_per_frame: u32) -> FrameCountHeader {
    FrameCountHeader::Present(HeaderFrames {
        kind,
        frames,
        samples_per_frame,
    })
}

/// 同じバイト列を symphonia で開いたときの `Track::num_frames`・`delay`・`padding`。
fn symphonia_track_values(bytes: &[u8]) -> (Option<u64>, Option<u32>, Option<u32>) {
    let source = Cursor::new(bytes.to_vec());
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .expect("symphonia は合成した MP3 を開ける");
    let track = format
        .default_track(TrackType::Audio)
        .expect("音声のトラックがある");
    (track.num_frames, track.delay, track.padding)
}

fn mp3_with(tag: TagSpec, audio_frames: usize) -> Vec<u8> {
    build_mp3(&Mp3Spec {
        tag,
        audio_frames,
        ..Mp3Spec::default()
    })
    .bytes
}

// ---- H1〜H3: ある ----

#[test]
fn info_tag_with_frame_count_is_present() {
    let bytes = mp3_with(TagSpec::info(10), 10);
    assert_eq!(read(&bytes), present(HeaderKind::Info, 10, 1152));
}

#[test]
fn xing_and_vbri_tags_are_present() {
    let xing = mp3_with(TagSpec::xing(10), 10);
    assert_eq!(read(&xing), present(HeaderKind::Xing, 10, 1152));
    let vbri = mp3_with(TagSpec::vbri(10), 10);
    assert_eq!(read(&vbri), present(HeaderKind::Vbri, 10, 1152));
}

#[test]
fn mpeg2_info_tag_has_576_samples_per_frame() {
    let bytes = build_mp3(&Mp3Spec {
        frame: FrameKind::Mpeg2Mono22050Kbps64,
        tag: TagSpec::info(10),
        audio_frames: 10,
        ..Mp3Spec::default()
    })
    .bytes;
    assert_eq!(read(&bytes), present(HeaderKind::Info, 10, 576));
}

#[test]
fn lame_extension_after_the_frame_count_is_present() {
    // LAME 拡張は遅延・パディングを持つだけで、判定の結果は変わらない
    let tag = TagSpec::info(10).with_lame(LameSpec::for_delay_and_padding(1105, 1008));
    let bytes = mp3_with(tag, 10);
    assert_eq!(read(&bytes), present(HeaderKind::Info, 10, 1152));
}

// ---- H4: ない ----

#[test]
fn no_tag_or_no_frame_count_flag_is_absent() {
    // タグのフレームのないもの
    assert_eq!(read(&mp3_with(TagSpec::None, 10)), FrameCountHeader::Absent);
    // 総フレーム数の印のない Info
    let no_flag = TagSpec::Xing {
        id: XingId::Info,
        flags: 0x0,
        frames: 10,
        lame: None,
    };
    assert_eq!(read(&mp3_with(no_flag, 10)), FrameCountHeader::Absent);
    // 総フレーム数以外の印だけの Xing
    let bytes_only = TagSpec::Xing {
        id: XingId::Xing,
        flags: 0x2,
        frames: 10,
        lame: None,
    };
    assert_eq!(read(&mp3_with(bytes_only, 10)), FrameCountHeader::Absent);
    // 版が 1 でない VBRI
    let vbri_v2 = TagSpec::Vbri {
        version: 2,
        frames: 10,
    };
    assert_eq!(read(&mp3_with(vbri_v2, 10)), FrameCountHeader::Absent);
}

#[test]
fn a_tag_after_nonzero_side_info_is_not_a_tag() {
    // サイド情報に 0 でないバイトがあれば、Info の文字があってもタグではない (symphonia の `is_maybe_info_tag`)
    let mut bytes = mp3_with(TagSpec::info(10), 10);
    bytes[10] = 1;
    assert_eq!(read(&bytes), FrameCountHeader::Absent);
    // VBRI も、ヘッダーと VBRI の間に 0 でないバイトがあればタグではない
    let mut bytes = mp3_with(TagSpec::vbri(10), 10);
    bytes[10] = 1;
    assert_eq!(read(&bytes), FrameCountHeader::Absent);
}

// ---- H5: 欄がフレームに収まらない ----

#[test]
fn tag_fields_overflowing_the_frame_are_absent() {
    // 96 バイトのフレーム (MPEG-1、48000 Hz、32 kbps、モノラル)。 Xing は 4 + 17 の位置から
    // 4 (識別子) + 4 (flags) + 4 (フレーム数) + 4 (バイト数) + 100 (TOC) の欄を持ち、終わりが 137 バイトになる
    let overflowing = TagSpec::Xing {
        id: XingId::Xing,
        flags: 0x1 | 0x2 | 0x4,
        frames: 10,
        lame: None,
    };
    let bytes = build_mp3(&Mp3Spec {
        frame: FrameKind::Mpeg1Mono48000Kbps32,
        tag: overflowing,
        audio_frames: 10,
        ..Mp3Spec::default()
    })
    .bytes;
    assert_eq!(read(&bytes), FrameCountHeader::Absent);

    // 同じフレームで総フレーム数の印だけなら、欄の終わりは 33 バイトで収まる
    let fitting = build_mp3(&Mp3Spec {
        frame: FrameKind::Mpeg1Mono48000Kbps32,
        tag: TagSpec::xing(10),
        audio_frames: 10,
        ..Mp3Spec::default()
    })
    .bytes;
    assert_eq!(read(&fitting), present(HeaderKind::Xing, 10, 1152));
}

// ---- H6: ID3v2 ----

#[test]
fn id3v2_tags_are_skipped() {
    let plain = Id3v2Spec {
        body_len: 200,
        footer: false,
    };
    let with_footer = Id3v2Spec {
        body_len: 200,
        footer: true,
    };
    for id3v2 in [
        vec![plain],
        vec![with_footer],
        vec![plain, with_footer],
        vec![with_footer, plain],
    ] {
        let bytes = build_mp3(&Mp3Spec {
            tag: TagSpec::info(10),
            audio_frames: 10,
            id3v2: id3v2.clone(),
            ..Mp3Spec::default()
        })
        .bytes;
        assert_eq!(
            read(&bytes),
            present(HeaderKind::Info, 10, 1152),
            "ID3v2: {id3v2:?}"
        );
    }
}

#[test]
fn reading_starts_at_the_given_position() {
    let first = build_mp3(&Mp3Spec {
        tag: TagSpec::info(99),
        audio_frames: 3,
        ..Mp3Spec::default()
    })
    .bytes;
    let second = mp3_with(TagSpec::info(20), 20);
    let bytes = [first.clone(), second].concat();
    assert_eq!(read_from(&bytes, 0), present(HeaderKind::Info, 99, 1152));
    assert_eq!(
        read_from(&bytes, first.len() as u64),
        present(HeaderKind::Info, 20, 1152)
    );
}

// ---- H7: 最初のフレームの選び方 ----

/// 偽のフレーム (有効なヘッダーと、別のフレーム数 99 の Info) だけのバイト列。
fn fake_info_frame() -> Vec<u8> {
    tag_frame(FrameKind::Mpeg1Mono44100Kbps128, &TagSpec::info(99))
}

#[test]
fn the_first_frame_is_chosen_as_symphonia_does() {
    // ID3v2 の後ろに偽のフレーム (Info の 99)。 直後は 0 のバイトで、似ている次のヘッダーがない。
    // その後ろに本物の Info (20) のフレームと音声のフレームが続く
    let real = build_mp3(&Mp3Spec {
        tag: TagSpec::info(20),
        audio_frames: 20,
        ..Mp3Spec::default()
    })
    .bytes;
    let prefix = build_mp3(&Mp3Spec {
        id3v2: vec![Id3v2Spec {
            body_len: 64,
            footer: false,
        }],
        ..Mp3Spec::default()
    })
    .bytes;
    let bytes = [prefix, fake_info_frame(), vec![0u8; 8], real].concat();

    let result = read(&bytes);
    assert_eq!(result, present(HeaderKind::Info, 20, 1152));

    // symphonia も本物を選ぶ (`Track::num_frames` が `agrees_with` を通る)
    let FrameCountHeader::Present(header) = result else {
        panic!("Present のはず: {result:?}");
    };
    let (num_frames, delay, padding) = symphonia_track_values(&bytes);
    assert_eq!(num_frames, Some(23040));
    assert!(header.agrees_with(num_frames, delay, padding));
}

#[test]
fn a_frame_followed_by_a_dissimilar_header_is_not_the_first_frame() {
    // 偽のフレームの直後に、有効だが似ていない (サンプルレートが違う) ヘッダーのフレームを置く。
    // symphonia は偽のフレームの次のヘッダーが似ていないので偽のフレームを捨て、
    // 次のフレームも次が似ていないので捨て、本物を選ぶ
    let real = build_mp3(&Mp3Spec {
        tag: TagSpec::info(20),
        audio_frames: 20,
        ..Mp3Spec::default()
    })
    .bytes;
    let dissimilar = silent_frame(FrameKind::Mpeg1Mono48000Kbps32);
    let bytes = [fake_info_frame(), dissimilar, real].concat();

    let result = read(&bytes);
    assert_eq!(result, present(HeaderKind::Info, 20, 1152));

    let FrameCountHeader::Present(header) = result else {
        panic!("Present のはず: {result:?}");
    };
    let (num_frames, delay, padding) = symphonia_track_values(&bytes);
    assert_eq!(num_frames, Some(23040));
    assert!(header.agrees_with(num_frames, delay, padding));
}

// ---- H8: 判定できない ----

#[test]
fn undeterminable_when_the_first_frame_cannot_be_read() {
    let built = build_mp3(&Mp3Spec {
        tag: TagSpec::info(10),
        audio_frames: 10,
        ..Mp3Spec::default()
    });
    // 最初のフレームの途中で終わる
    assert_eq!(
        read(&built.cut_inside_frame(0, 200)),
        FrameCountHeader::Undeterminable
    );
    // 最初のフレームだけで、次のフレームのヘッダーを確かめられない (symphonia の probe も MP3 と判定しない)
    assert_eq!(
        read(&built.cut_inside_frame(0, 417)),
        FrameCountHeader::Undeterminable
    );
    // 同期のないバイト列
    assert_eq!(read(&[0u8; 5000]), FrameCountHeader::Undeterminable);
    assert_eq!(read(&[]), FrameCountHeader::Undeterminable);
}

/// 先頭に 0 を `offset` バイト置いた MP3。
fn mp3_after_zeros(offset: usize) -> Vec<u8> {
    [vec![0u8; offset], mp3_with(TagSpec::info(10), 10)].concat()
}

#[test]
fn the_search_for_the_first_frame_stops_at_the_probe_limit() {
    // symphonia の probe は、1 バイトずつ 1048576 バイトまで同期を探す (`max_probe_depth`)。
    // 2 バイトの窓の始まりが 1048574 バイト目までなら見つかり、1048575 バイト目では見つからない
    assert_eq!(
        read(&mp3_after_zeros(1_048_574)),
        present(HeaderKind::Info, 10, 1152)
    );
    assert_eq!(
        read(&mp3_after_zeros(1_048_575)),
        FrameCountHeader::Undeterminable
    );
}

/// 読んだバイト数を数える入力。
struct CountingReader {
    inner: Cursor<Vec<u8>>,
    bytes_read: u64,
}

impl Read for CountingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes_read += n as u64;
        Ok(n)
    }
}

impl Seek for CountingReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn the_search_does_not_read_the_whole_file() {
    // 同期のない 4 MiB。 探す範囲 (1 MiB) の先は読まない
    let mut src = CountingReader {
        inner: Cursor::new(vec![0u8; 4 * 1024 * 1024]),
        bytes_read: 0,
    };
    let result = read_frame_count_header(&mut src, 0, &mut || Ok(())).expect("成功する");
    assert_eq!(result, FrameCountHeader::Undeterminable);
    // 1 MiB と、読み取りの単位 (64 KiB) の端数の分まで
    assert!(
        src.bytes_read <= 1_048_576 + 65_536,
        "読んだバイト数 {}",
        src.bytes_read
    );
}

// ---- H9: agrees_with ----

#[test]
fn agrees_with_follows_the_track_values() {
    let info = HeaderFrames {
        kind: HeaderKind::Info,
        frames: 10,
        samples_per_frame: 1152,
    };
    // Info: フレーム数 × 1152 − 遅延 − パディング
    assert!(info.agrees_with(Some(11520 - 529 - 7), Some(529), Some(7)));
    assert!(!info.agrees_with(Some(11520), Some(529), Some(7)));
    assert!(!info.agrees_with(None, Some(529), Some(7)));
    // 遅延とパディングが None なら 0
    assert!(info.agrees_with(Some(11520), None, None));
    assert!(info.agrees_with(Some(11520 - 529), Some(529), None));
    assert!(info.agrees_with(Some(11520 - 7), None, Some(7)));

    // Xing も Info と同じ式
    let xing = HeaderFrames {
        kind: HeaderKind::Xing,
        ..info
    };
    assert!(xing.agrees_with(Some(11520 - 529 - 7), Some(529), Some(7)));

    // VBRI: フレーム数 × 1152 (遅延とパディングを引かない)
    let vbri = HeaderFrames {
        kind: HeaderKind::Vbri,
        ..info
    };
    assert!(vbri.agrees_with(Some(11520), Some(529), Some(7)));
    assert!(!vbri.agrees_with(Some(11520 - 529 - 7), Some(529), Some(7)));

    // 0 で止める
    let empty = HeaderFrames {
        kind: HeaderKind::Info,
        frames: 0,
        samples_per_frame: 1152,
    };
    assert!(empty.agrees_with(Some(0), Some(529), None));

    // 1 フレーム 576 サンプル
    let mpeg2 = HeaderFrames {
        kind: HeaderKind::Info,
        frames: 10,
        samples_per_frame: 576,
    };
    assert!(mpeg2.agrees_with(Some(5760), None, None));
    assert!(!mpeg2.agrees_with(Some(11520), None, None));
}

// ---- H10: 読み取りのエラーとキャンセル ----

/// 読み取りか位置の移動のどちらかが失敗する入力。
struct FailingReader {
    fail_read: bool,
    fail_seek: bool,
}

impl Read for FailingReader {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        if self.fail_read {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        } else {
            Ok(0)
        }
    }
}

impl Seek for FailingReader {
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        if self.fail_seek {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        } else {
            Ok(0)
        }
    }
}

#[test]
fn io_errors_and_cancel_are_reported() {
    for (fail_read, fail_seek) in [(true, false), (false, true)] {
        let mut src = FailingReader {
            fail_read,
            fail_seek,
        };
        let result = read_frame_count_header(&mut src, 0, &mut || Ok(()));
        match result {
            Err(DecodeError::Io(error)) => {
                assert_eq!(error.kind(), io::ErrorKind::PermissionDenied)
            }
            other => panic!("Io のはず (read: {fail_read}, seek: {fail_seek}): {other:?}"),
        }
    }

    // 確かめが Err を返したら、それ以上読まずに `Sink(Cancelled)` を返す
    let bytes = mp3_with(TagSpec::info(10), 10);
    let mut src = CountingReader {
        inner: Cursor::new(bytes),
        bytes_read: 0,
    };
    let result = read_frame_count_header(&mut src, 0, &mut || Err(SinkError::Cancelled));
    assert!(
        matches!(result, Err(DecodeError::Sink(SinkError::Cancelled))),
        "Sink(Cancelled) のはず: {result:?}"
    );
    assert_eq!(src.bytes_read, 0);
}

#[test]
fn cancel_is_checked_before_every_read() {
    // 同期のない 4 MiB を探す間に、確かめを何度も呼ぶ。 3 回目で止めると、そこから先は読まない
    let mut src = CountingReader {
        inner: Cursor::new(vec![0u8; 4 * 1024 * 1024]),
        bytes_read: 0,
    };
    let mut calls = 0;
    let result = read_frame_count_header(&mut src, 0, &mut || {
        calls += 1;
        if calls >= 3 {
            Err(SinkError::Cancelled)
        } else {
            Ok(())
        }
    });
    assert!(
        matches!(result, Err(DecodeError::Sink(SinkError::Cancelled))),
        "Sink(Cancelled) のはず: {result:?}"
    );
    assert_eq!(calls, 3);
    // 2 回の読み取りは完了し、3 回目の前で止まる
    assert!(
        src.bytes_read <= 2 * 65_536,
        "読んだバイト数 {}",
        src.bytes_read
    );
}

// ---- 組み立ての補助 ----

#[test]
fn built_mp3_helpers_cut_whole_frames_and_partial_frames() {
    let built = build_mp3(&Mp3Spec {
        tag: TagSpec::info(10),
        audio_frames: 10,
        id3v2: vec![Id3v2Spec {
            body_len: 90,
            footer: false,
        }],
        ..Mp3Spec::default()
    });
    // ID3v2 は 10 + 90 バイト。 11 フレーム (タグのフレームと音声のフレーム 10) が 417 バイトずつ続く
    assert_eq!(built.bytes.len(), 100 + 11 * 417);
    assert_eq!(built.frames.len(), 11);
    assert_eq!(built.frames[0], 100..517);
    assert_eq!(built.frames[10], 100 + 10 * 417..100 + 11 * 417);
    // フレームを除く
    assert_eq!(built.without_last_frames(2).len(), 100 + 9 * 417);
    assert_eq!(built.without_last_frames(0), built.bytes);
    let middle = built.without_frames(3..5);
    assert_eq!(middle.len(), 100 + 9 * 417);
    assert_eq!(
        middle[..built.frames[3].start],
        built.bytes[..built.frames[3].start]
    );
    assert_eq!(
        middle[built.frames[3].start..],
        built.bytes[built.frames[5].start..]
    );
    // フレームの途中で切る
    assert_eq!(built.cut_inside_frame(10, 100).len(), 100 + 10 * 417 + 100);
    // 最初のフレームはどれも Info の 10
    assert_eq!(
        read(&built.without_last_frames(3)),
        present(HeaderKind::Info, 10, 1152)
    );
}

#[test]
fn frame_kinds_match_their_headers() {
    for (kind, len, samples, rate) in [
        (FrameKind::Mpeg1Mono44100Kbps128, 417, 1152, 44100),
        (FrameKind::Mpeg2Mono22050Kbps64, 208, 576, 22050),
        (FrameKind::Mpeg1Mono48000Kbps32, 96, 1152, 48000),
    ] {
        assert_eq!(kind.frame_len(), len);
        assert_eq!(kind.samples_per_frame(), samples);
        assert_eq!(kind.sample_rate(), rate);
        // symphonia が、同じ長さ・サンプルレートのフレームとして読む
        let bytes = build_mp3(&Mp3Spec {
            frame: kind,
            tag: TagSpec::info(5),
            audio_frames: 5,
            ..Mp3Spec::default()
        })
        .bytes;
        let (num_frames, _, _) = symphonia_track_values(&bytes);
        assert_eq!(num_frames, Some(u64::from(5 * samples)));
    }
}

// ---- LAME 拡張の長さによらないこと ----

#[test]
fn lame_extension_length_agrees_with_symphonia() {
    // MPEG-2 Layer III、24000 Hz、56 kbps、モノラルの 168 バイトのフレーム (パディングありで 169)。
    // Xing/Info の欄 (flags の組み合わせ) と LAME 拡張 (なし、`LAME`、`Lavf`) の組み合わせで、欄の終わりから
    // フレームの終わりまでの残りが 36 バイトちょうど・1 バイト少ない・多いものなどを作り、
    // symphonia が読んだ `Track` の値と突き合わせる。 symphonia はどれも総フレーム数を読み、遅延とパディングを
    // LAME 拡張から取る (`LAME`・`Lavf` のとき)。 CRC ありのヘッダーも同じ
    let lame = |encoder: [u8; 9]| LameSpec {
        encoder,
        delay_field: 0,
        padding_field: 529,
    };
    let encoders = [None, Some(lame(*b"LAME3.100")), Some(lame(*b"Lavf58.76"))];
    let mut compared = 0;
    for padded in [false, true] {
        for with_crc in [false, true] {
            for flags in [0x1, 0x3, 0x5, 0x7, 0x9, 0xB, 0xD, 0xF] {
                for encoder in encoders {
                    let built = build_mp3(&Mp3Spec {
                        frame: FrameKind::Mpeg2Mono24000Kbps56,
                        tag: TagSpec::Xing {
                            id: XingId::Xing,
                            flags,
                            frames: 5,
                            lame: encoder,
                        },
                        audio_frames: 5,
                        padded,
                        ..Mp3Spec::default()
                    });
                    let mut bytes = built.bytes.clone();
                    if with_crc {
                        // 保護ビット (2 バイト目の最下位) を 0 にして、CRC ありのヘッダーにする。
                        // CRC の 2 バイトはサイド情報と同じく 0 で、フレームの長さは変わらない
                        for frame in &built.frames {
                            bytes[frame.start + 1] &= 0xFE;
                        }
                    }
                    let label = format!(
                        "padded {padded}, crc {with_crc}, flags {flags:#x}, encoder {encoder:?}"
                    );
                    let (num_frames, delay, padding) = symphonia_track_values(&bytes);
                    // symphonia が総フレーム数をタグから読んでいる (見積もりではない)
                    let expected = 5 * 576 - u64::from(delay.unwrap_or(0) + padding.unwrap_or(0));
                    assert_eq!(num_frames, Some(expected), "symphonia: {label}");
                    assert_eq!(
                        read(&bytes),
                        present(HeaderKind::Xing, 5, 576),
                        "vox-io: {label}"
                    );
                    let FrameCountHeader::Present(header) = read(&bytes) else {
                        unreachable!()
                    };
                    assert!(header.agrees_with(num_frames, delay, padding), "{label}");
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(compared, 96);
}

#[test]
fn padded_frame_is_one_byte_longer() {
    let built = build_mp3(&Mp3Spec {
        frame: FrameKind::Mpeg2Mono24000Kbps56,
        tag: TagSpec::xing(5),
        audio_frames: 2,
        padded: true,
        ..Mp3Spec::default()
    });
    assert_eq!(built.frames[0].len(), 169);
    assert_eq!(built.bytes.len(), 3 * 169);
    assert_eq!(read(&built.bytes), present(HeaderKind::Xing, 5, 576));
}
