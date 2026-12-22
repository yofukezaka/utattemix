//! vox-io が書いた WAV を、別の読み手 (外部コマンドの ffmpeg と ffprobe) で読むテスト (f145 の W11)。
//!
//! ffmpeg が PATH にない環境では `#[ignore]` のため通常の `cargo test` では動かない。
//! `cargo test -p vox-io --test ffmpeg_wav_output -- --ignored` で実行する。
//! 書いたファイルは一時フォルダに置き、テストの終わりに消す。

// 24 bit の最大値の値 (0.99999988079071044921875) などをそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use std::fs;
use std::path::Path;
use std::process::Command;

use vox_io::{RealFileOps, WavExportError, WavFormat, WavSamples, WavSpec, export_wav};
use vox_testkit::TempDir;

/// コマンドを実行して、成功したときの標準出力を返す。
fn run(program: &str, args: &[&str], path: &Path, tail: &[&str]) -> Vec<u8> {
    let out = Command::new(program)
        .args(args)
        .arg(path)
        .args(tail)
        .output()
        .unwrap_or_else(|e| panic!("{program} を起動できない (PATH にありますか): {e}"));
    assert!(
        out.status.success(),
        "{program} が失敗した: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
#[ignore = "ffmpeg が必要"]
fn w11_ffmpeg_reads_the_written_files() {
    let int16 = [-32768, 32767, 0, 16384, -1, 1];
    let int16_read: [f32; 6] = [
        -1.0,
        0.999969482421875,
        0.0,
        0.5,
        -0.000030517578125,
        0.000030517578125,
    ];
    let int24 = [-8388608, 8388607, 0, 4194304, -1, 1];
    let int24_read: [f32; 6] = [
        -1.0,
        0.99999988079071044921875,
        0.0,
        0.5,
        -1.1920928955078125e-7,
        1.1920928955078125e-7,
    ];
    let float: [f32; 6] = [1.5, -2.0, f32::MIN_POSITIVE, -0.0, 0.25, -0.5];

    let dir = TempDir::new("ffmpeg-wav-output");
    for (format, codec, samples, expected) in [
        (
            WavFormat::Int16,
            "pcm_s16le",
            WavSamples::Int(&int16),
            int16_read,
        ),
        (
            WavFormat::Int24,
            "pcm_s24le",
            WavSamples::Int(&int24),
            int24_read,
        ),
        (
            WavFormat::Float32,
            "pcm_f32le",
            WavSamples::Float(&float),
            float,
        ),
    ] {
        for channels in [1u16, 2] {
            // どちらも 3 フレーム (24 bit のモノラルには詰め物が入る)
            let count = 3 * usize::from(channels);
            let label = format!("{format:?} {channels}ch");
            let samples = match samples {
                WavSamples::Int(values) => WavSamples::Int(&values[..count]),
                WavSamples::Float(values) => WavSamples::Float(&values[..count]),
            };
            let wav = dir.path().join(format!("{format:?}-{channels}.wav"));
            let spec = WavSpec {
                sample_rate: 44100,
                channels,
                format,
                frames: 3,
            };
            let result: Result<(), WavExportError<()>> = export_wav(
                &RealFileOps,
                &wav,
                &spec,
                |writer| {
                    writer.write(samples)?;
                    Ok(())
                },
                || Ok(()),
                &|path, error| panic!("後始末の失敗は起きないはず: {path:?} {error}"),
            );
            assert!(result.is_ok(), "{label}: {result:?}");

            let probe = run(
                "ffprobe",
                &[
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=codec_name,sample_rate,channels",
                    "-of",
                    "csv=p=0",
                ],
                &wav,
                &[],
            );
            assert_eq!(
                String::from_utf8_lossy(&probe).trim(),
                format!("{codec},44100,{channels}"),
                "{label}: 形式"
            );

            let raw = dir.path().join(format!("{format:?}-{channels}.raw"));
            run(
                "ffmpeg",
                &["-y", "-hide_banner", "-loglevel", "error", "-i"],
                &wav,
                &[
                    "-f",
                    "f32le",
                    "-c:a",
                    "pcm_f32le",
                    raw.to_str().expect("UTF-8 のパス"),
                ],
            );
            let read: Vec<u32> = fs::read(&raw)
                .expect("ffmpeg の出力を読める")
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| u32::from_le_bytes(*bytes))
                .collect();
            let expected: Vec<u32> = expected[..count].iter().map(|v| v.to_bits()).collect();
            assert_eq!(read, expected, "{label}: 値");
        }
    }
}
