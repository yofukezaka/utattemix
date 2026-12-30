//! WAV の形式と大きさ (f145 の W7、W8)、独自のチャンクを持つ直接の書き込みのテスト。 期待値は literal で書く。

// 24 bit の最大値の値 (0.99999988079071044921875) などをそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use std::fs;

use crate::decode::AudioFormat;
use crate::fs_ops::RealFileOps;
use crate::test_support::TempDir;
use crate::wav_export::{WavBodyError, WavExportError, export_wav, write_wav};
use crate::wav_export_tests::{bits, decode, export, no_leftover, spec};
use crate::wav_write::{WAV_MAX_FILE_SIZE, WavChunk, WavFormat, WavSamples, WavSpec};

// ---- 見出し ----

#[test]
fn header_bytes_of_16bit_stereo() {
    let dir = TempDir::new("wav-header-int16");
    let dest = dir.path().join("out.wav");
    let spec = WavSpec {
        sample_rate: 44100,
        channels: 2,
        format: WavFormat::Int16,
        frames: 1,
    };
    let result = export(&RealFileOps, &dest, &spec, WavSamples::Int(&[1, -2]));
    assert!(result.is_ok(), "{result:?}");
    let expected: [u8; 48] = [
        b'R', b'I', b'F', b'F', 40, 0, 0, 0, b'W', b'A', b'V', b'E', //
        b'f', b'm', b't', b' ', 16, 0, 0, 0, //
        1, 0, 2, 0, // 整数の PCM、2 チャンネル
        0x44, 0xAC, 0x00, 0x00, // 44100
        0x10, 0xB1, 0x02, 0x00, // 176400 バイト毎秒
        4, 0, 16, 0, // 1 フレーム 4 バイト、16 bit
        b'd', b'a', b't', b'a', 4, 0, 0, 0, //
        0x01, 0x00, 0xFE, 0xFF,
    ];
    assert_eq!(fs::read(&dest).ok(), Some(expected.to_vec()));
}

#[test]
fn header_bytes_of_float_mono() {
    let dir = TempDir::new("wav-header-float");
    let dest = dir.path().join("out.wav");
    let spec = spec(WavFormat::Float32, 1, 1);
    let result = export(&RealFileOps, &dest, &spec, WavSamples::Float(&[1.5]));
    assert!(result.is_ok(), "{result:?}");
    let expected: [u8; 62] = [
        b'R', b'I', b'F', b'F', 54, 0, 0, 0, b'W', b'A', b'V', b'E', //
        b'f', b'm', b't', b' ', 18, 0, 0, 0, //
        3, 0, 1, 0, // 浮動小数点、1 チャンネル
        0x80, 0xBB, 0x00, 0x00, // 48000
        0x00, 0xEE, 0x02, 0x00, // 192000 バイト毎秒
        4, 0, 32, 0, // 1 フレーム 4 バイト、32 bit
        0, 0, // 拡張の大きさ
        b'f', b'a', b'c', b't', 4, 0, 0, 0, 1, 0, 0, 0, // 1 フレーム
        b'd', b'a', b't', b'a', 4, 0, 0, 0, //
        0x00, 0x00, 0xC0, 0x3F,
    ];
    assert_eq!(fs::read(&dest).ok(), Some(expected.to_vec()));
}

// ---- W7: 今の読み込みとの往復 ----

const INT16: [i32; 10] = [-32768, 32767, 0, 16384, -1, 1, -16384, 8192, -8192, -32767];
const INT16_READ: [f32; 10] = [
    -1.0,
    0.999969482421875,
    0.0,
    0.5,
    -0.000030517578125,
    0.000030517578125,
    -0.5,
    0.25,
    -0.25,
    -0.999969482421875,
];

const INT24: [i32; 10] = [
    -8388608, 8388607, 0, 4194304, -1, 1, -4194304, 2097152, -2097152, -8388607,
];
const INT24_READ: [f32; 10] = [
    -1.0,
    0.99999988079071044921875,
    0.0,
    0.5,
    -1.1920928955078125e-7,
    1.1920928955078125e-7,
    -0.5,
    0.25,
    -0.25,
    -0.99999988079071044921875,
];

const FLOAT: [f32; 10] = [
    1.5,
    -2.0,
    f32::MIN_POSITIVE,
    -0.0,
    0.25,
    -0.5,
    1.0,
    -1.0,
    0.0,
    3.0,
];

#[test]
fn w7_every_format_reads_back_with_the_current_decoder() {
    let dir = TempDir::new("wav-w7");
    for format in [WavFormat::Int16, WavFormat::Int24, WavFormat::Float32] {
        for channels in [1u16, 2] {
            for frames in [1u64, 2, 3, 5] {
                let label = format!("{format:?} {channels}ch {frames}f");
                let dest = dir
                    .path()
                    .join(format!("{format:?}-{channels}-{frames}.wav"));
                let count = frames as usize * usize::from(channels);
                let (samples, expected) = match format {
                    WavFormat::Int16 => (WavSamples::Int(&INT16[..count]), &INT16_READ[..count]),
                    WavFormat::Int24 => (WavSamples::Int(&INT24[..count]), &INT24_READ[..count]),
                    WavFormat::Float32 => (WavSamples::Float(&FLOAT[..count]), &FLOAT[..count]),
                };
                let spec = WavSpec {
                    sample_rate: 44100,
                    channels,
                    format,
                    frames,
                };

                let result = export(&RealFileOps, &dest, &spec, samples);
                assert!(result.is_ok(), "{label}: {result:?}");
                // W8: 先に計算した大きさが、書いたファイルの大きさと一致する
                assert_eq!(
                    fs::metadata(&dest).ok().map(|m| m.len()),
                    spec.file_size(),
                    "{label}: 大きさ"
                );
                let decoded = decode(&dest);
                assert_eq!(
                    decoded.as_ref().map(|(format, _)| *format),
                    Some(AudioFormat {
                        sample_rate: 44100,
                        channels,
                    }),
                    "{label}: 形式"
                );
                assert_eq!(
                    decoded.map(|(_, samples)| bits(&samples)),
                    Some(bits(expected)),
                    "{label}: 値"
                );
            }
        }
    }
}

#[test]
fn w7_24bit_mono_with_an_odd_number_of_frames_ends_with_a_zero_pad_byte() {
    let dir = TempDir::new("wav-pad");
    // (フレーム数, ファイルの大きさ, data の大きさ, 詰め物)
    for (frames, len, data_len, padded) in [
        (1u64, 48usize, 3u32, true),
        (2, 50, 6, false),
        (3, 54, 9, true),
        (5, 60, 15, true),
    ] {
        let dest = dir.path().join(format!("{frames}.wav"));
        let samples = vec![-1i32; frames as usize];
        let spec = spec(WavFormat::Int24, 1, frames);
        let result = export(&RealFileOps, &dest, &spec, WavSamples::Int(&samples));
        assert!(result.is_ok(), "{result:?}");
        let bytes = fs::read(&dest).unwrap_or_default();
        assert_eq!(bytes.len(), len, "{frames} フレーム: 大きさ");
        assert_eq!(
            bytes[40..44],
            data_len.to_le_bytes(),
            "{frames} フレーム: data"
        );
        assert_eq!(
            bytes[4..8],
            (len as u32 - 8).to_le_bytes(),
            "{frames} フレーム: RIFF"
        );
        assert_eq!(
            bytes.last(),
            Some(if padded { &0u8 } else { &0xFF }),
            "{frames} フレーム: 末尾"
        );
    }
}

#[test]
fn large_data_written_in_uneven_pieces_is_the_same_as_in_one_piece() {
    let dir = TempDir::new("wav-pieces");
    // 24 bit ステレオ 30000 フレーム (180000 バイト)。 まとめて渡す大きさ (64 KiB) を何度も超える
    let samples: Vec<i32> = (0..60000).map(|i| i * 97 - 2_900_000).collect();
    let spec = spec(WavFormat::Int24, 2, 30000);
    let one = dir.path().join("one.wav");
    let pieces = dir.path().join("pieces.wav");

    let first = export(&RealFileOps, &one, &spec, WavSamples::Int(&samples));
    assert!(first.is_ok(), "{first:?}");
    let second: Result<(), WavExportError<&str>> = export_wav(
        &RealFileOps,
        &pieces,
        &spec,
        |writer| {
            let mut rest = &samples[..];
            for frames in [1usize, 7, 0, 4096, 11000, 1].into_iter().cycle() {
                if rest.is_empty() {
                    break;
                }
                let (head, tail) = rest.split_at((frames * 2).min(rest.len()));
                writer.write(WavSamples::Int(head))?;
                rest = tail;
            }
            Ok(())
        },
        || Ok(()),
        &no_leftover,
    );
    assert!(second.is_ok(), "{second:?}");

    assert!(fs::read(&one).ok() == fs::read(&pieces).ok(), "同じ内容");
    let expected: Vec<f32> = samples.iter().map(|&v| v as f32 / 8_388_608.0).collect();
    assert!(
        decode(&one).map(|(_, s)| bits(&s)) == Some(bits(&expected)),
        "値が順に並ぶ"
    );
}

// ---- W8: 大きさと上限 ----

#[test]
fn w8_file_size_matches_the_literal_sizes() {
    assert_eq!(spec(WavFormat::Int16, 2, 1).file_size(), Some(48));
    assert_eq!(spec(WavFormat::Int24, 1, 1).file_size(), Some(48));
    assert_eq!(spec(WavFormat::Float32, 1, 1).file_size(), Some(62));
    assert_eq!(spec(WavFormat::Int16, 1, 0).file_size(), Some(44));
    assert_eq!(spec(WavFormat::Float32, 2, 0).file_size(), Some(58));
}

#[test]
fn w8_file_size_is_none_above_the_limit() {
    assert_eq!(WAV_MAX_FILE_SIZE, 4_294_967_295);
    assert_eq!(
        spec(WavFormat::Int16, 2, 1_073_741_812).file_size(),
        Some(4_294_967_292)
    );
    assert_eq!(spec(WavFormat::Int16, 2, 1_073_741_813).file_size(), None);
    assert_eq!(
        spec(WavFormat::Int24, 1, 1_431_655_750).file_size(),
        Some(4_294_967_294)
    );
    assert_eq!(spec(WavFormat::Int24, 1, 1_431_655_751).file_size(), None);
    assert_eq!(spec(WavFormat::Int16, 2, u64::MAX).file_size(), None);
    assert_eq!(spec(WavFormat::Float32, 1, u64::MAX / 4).file_size(), None);
}

// ---- 独自のチャンクを持つ直接の書き込み ----

const CHUNK: WavChunk<'static> = WavChunk {
    id: *b"utsp",
    body: b"abc",
};

/// `samples` を 1 回で、`path` に直接書く。
fn write(
    path: &std::path::Path,
    spec: &WavSpec,
    chunk: Option<&WavChunk<'_>>,
    samples: WavSamples<'_>,
) -> Result<(), WavExportError<&'static str>> {
    write_wav(path, spec, chunk, |writer| {
        writer.write(samples)?;
        Ok(())
    })
}

#[test]
fn write_wav_puts_the_chunk_before_data() {
    let dir = TempDir::new("wav-chunk");
    let dest = dir.path().join("out.wav");
    // 長いファイルが先にあっても、後ろが残らずに上書きされる
    fs::write(&dest, [0x55u8; 100]).expect("書ける");

    let result = write(
        &dest,
        &spec(WavFormat::Int16, 1, 2),
        Some(&CHUNK),
        WavSamples::Int(&[1, -2]),
    );

    assert!(result.is_ok(), "{result:?}");
    let expected: [u8; 60] = [
        b'R', b'I', b'F', b'F', 52, 0, 0, 0, b'W', b'A', b'V', b'E', //
        b'f', b'm', b't', b' ', 16, 0, 0, 0, //
        1, 0, 1, 0, // 整数の PCM、1 チャンネル
        0x80, 0xBB, 0x00, 0x00, // 48000
        0x00, 0x77, 0x01, 0x00, // 96000 バイト毎秒
        2, 0, 16, 0, // 1 フレーム 2 バイト、16 bit
        b'u', b't', b's', b'p', 3, 0, 0, 0, b'a', b'b', b'c', 0, // 奇数なので詰め物
        b'd', b'a', b't', b'a', 4, 0, 0, 0, //
        0x01, 0x00, 0xFE, 0xFF,
    ];
    assert_eq!(fs::read(&dest).ok(), Some(expected.to_vec()));
}

#[test]
fn write_wav_puts_the_chunk_of_a_float_file_between_fact_and_data() {
    let dir = TempDir::new("wav-chunk-float");
    let dest = dir.path().join("out.wav");

    let result = write(
        &dest,
        &spec(WavFormat::Float32, 1, 1),
        Some(&CHUNK),
        WavSamples::Float(&[1.5]),
    );

    assert!(result.is_ok(), "{result:?}");
    let expected: [u8; 74] = [
        b'R', b'I', b'F', b'F', 66, 0, 0, 0, b'W', b'A', b'V', b'E', //
        b'f', b'm', b't', b' ', 18, 0, 0, 0, //
        3, 0, 1, 0, // 浮動小数点、1 チャンネル
        0x80, 0xBB, 0x00, 0x00, // 48000
        0x00, 0xEE, 0x02, 0x00, // 192000 バイト毎秒
        4, 0, 32, 0, // 1 フレーム 4 バイト、32 bit
        0, 0, // 拡張の大きさ
        b'f', b'a', b'c', b't', 4, 0, 0, 0, 1, 0, 0, 0, // 1 フレーム
        b'u', b't', b's', b'p', 3, 0, 0, 0, b'a', b'b', b'c', 0, // 奇数なので詰め物
        b'd', b'a', b't', b'a', 4, 0, 0, 0, //
        0x00, 0x00, 0xC0, 0x3F,
    ];
    assert_eq!(fs::read(&dest).ok(), Some(expected.to_vec()));
}

#[test]
fn write_wav_without_a_chunk_equals_export_wav() {
    let dir = TempDir::new("wav-no-chunk");
    for (format, samples) in [
        (WavFormat::Int16, WavSamples::Int(&INT16[..6])),
        (WavFormat::Float32, WavSamples::Float(&FLOAT[..6])),
    ] {
        let spec = spec(format, 2, 3);
        let exported = dir.path().join(format!("{format:?}-export.wav"));
        let written = dir.path().join(format!("{format:?}-write.wav"));

        let first = export(&RealFileOps, &exported, &spec, samples);
        let second = write(&written, &spec, None, samples);

        assert!(first.is_ok() && second.is_ok(), "{first:?} {second:?}");
        assert_eq!(
            fs::read(&written).ok(),
            fs::read(&exported).ok(),
            "{format:?}"
        );
    }
}

#[test]
fn a_file_with_a_chunk_is_read_by_the_decoder() {
    let dir = TempDir::new("wav-chunk-decode");
    for (format, samples, expected) in [
        (
            WavFormat::Int16,
            WavSamples::Int(&INT16[..6]),
            &INT16_READ[..6],
        ),
        (
            WavFormat::Float32,
            WavSamples::Float(&FLOAT[..6]),
            &FLOAT[..6],
        ),
    ] {
        let dest = dir.path().join(format!("{format:?}.wav"));

        let result = write(&dest, &spec(format, 2, 3), Some(&CHUNK), samples);

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(
            decode(&dest).map(|(_, samples)| bits(&samples)),
            Some(bits(expected)),
            "{format:?}"
        );
    }
}

#[test]
fn write_wav_reports_a_missing_folder() {
    let dir = TempDir::new("wav-chunk-folder");
    let dest = dir.path().join("missing").join("out.wav");

    let result = write(
        &dest,
        &spec(WavFormat::Int16, 1, 1),
        Some(&CHUNK),
        WavSamples::Int(&[1]),
    );

    assert!(
        matches!(result, Err(WavExportError::Write(_))),
        "{result:?}"
    );
}

#[test]
fn write_wav_counts_the_chunk_in_the_size_limit() {
    let dir = TempDir::new("wav-chunk-limit");
    let dest = dir.path().join("out.wav");
    let chunk = WavChunk {
        id: *b"utsp",
        body: b"ab",
    };
    let stop = |frames: u64| {
        write_wav(
            &dest,
            &spec(WavFormat::Int16, 2, frames),
            Some(&chunk),
            |_| Err(WavBodyError::Stopped("stop")),
        )
    };

    // どれもチャンクがなければ上限に収まる。 チャンクの 10 バイトを足すと超える
    for frames in [1_073_741_812, 1_073_741_811] {
        let result = stop(frames);
        assert!(
            matches!(result, Err(WavExportError::TooLarge)),
            "{frames}: {result:?}"
        );
        assert!(!dest.exists(), "{frames}");
    }
    // 1 フレーム少なければ収まるので、書き始める
    let result = stop(1_073_741_810);
    assert!(
        matches!(result, Err(WavExportError::Stopped("stop"))),
        "{result:?}"
    );
}

#[test]
fn write_wav_reports_a_frame_count_mismatch() {
    let dir = TempDir::new("wav-chunk-frames");

    let result = write(
        &dir.path().join("out.wav"),
        &spec(WavFormat::Int16, 1, 2),
        Some(&CHUNK),
        WavSamples::Int(&[1]),
    );

    assert!(
        matches!(
            result,
            Err(WavExportError::FrameCount {
                expected: 2,
                actual: 1
            })
        ),
        "{result:?}"
    );
}

#[test]
fn write_wav_returns_the_stop_reason() {
    let dir = TempDir::new("wav-chunk-stop");

    let result = write_wav(
        &dir.path().join("out.wav"),
        &spec(WavFormat::Int16, 1, 2),
        Some(&CHUNK),
        |_| Err(WavBodyError::Stopped("stop")),
    );

    assert!(
        matches!(result, Err(WavExportError::Stopped("stop"))),
        "{result:?}"
    );
}
