//! vox-testkit が組み立てた WAV を vox-io の公開の読み込みの入口 (`DefaultDecoder`) で読むテスト (feature doc の K3)。
//!
//! 6 つの形 (f32・16 bit・24 bit × モノラル・ステレオ) それぞれで、チャンネル数、サンプルレート、フレーム数、
//! サンプルを確かめる。 期待値は literal で、サンプルの比較は `to_bits()` で行う (-0.0 と 0.0、非正規化数を区別する)。

// 24 bit の最大値の値 (0.99999988079071044921875) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use std::fs;

use vox_io::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, SinkError};
use vox_testkit::{TempDir, wav_f32, wav_pcm16, wav_pcm24};

/// 受け取ったサンプルをそのまま集める受け手。
struct Collect {
    samples: Vec<f32>,
}

impl DecodeSink for Collect {
    fn format(&mut self, _format: AudioFormat) -> Result<(), SinkError> {
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// `bytes` を一時フォルダのファイルに書き、`DefaultDecoder` で読んで形式とサンプルを返す。
fn decode(label: &str, bytes: &[u8]) -> (AudioFormat, Vec<f32>) {
    let dir = TempDir::new(label);
    let path = dir.path().join("in.wav");
    fs::write(&path, bytes).expect("書ける");
    let mut file = fs::File::open(&path).expect("開ける");
    let len = file.metadata().expect("長さを読める").len();
    let mut sink = Collect {
        samples: Vec::new(),
    };
    let format = DefaultDecoder
        .decode(&mut file, len, &mut sink)
        .expect("デコードできる");
    (format, sink.samples)
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// 形式、フレーム数、サンプルを確かめる。
fn assert_decoded(label: &str, bytes: &[u8], channels: u16, frames: usize, expected: &[f32]) {
    let (format, samples) = decode(label, bytes);
    assert_eq!(format.channels, channels, "{label}: チャンネル数");
    assert_eq!(format.sample_rate, 48000, "{label}: サンプルレート");
    assert_eq!(
        samples.len() / usize::from(channels),
        frames,
        "{label}: フレーム数"
    );
    assert_eq!(bits(&samples), bits(expected), "{label}: サンプル");
}

const PCM16: [i16; 6] = [-32768, -1, 0, 1, 32767, 16384];
const PCM16_EXPECTED: [f32; 6] = [
    -1.0,
    -0.000030517578125,
    0.0,
    0.000030517578125,
    0.999969482421875,
    0.5,
];

const PCM24: [i32; 6] = [-8388608, -1, 0, 1, 8388607, 4194304];
const PCM24_EXPECTED: [f32; 6] = [
    -1.0,
    -1.1920928955078125e-7,
    0.0,
    1.1920928955078125e-7,
    0.99999988079071044921875,
    0.5,
];

fn f32_samples() -> [f32; 6] {
    [0.25, -0.0, 1.0, -1.0, f32::from_bits(1), 0.5]
}

#[test]
fn k3_pcm16_mono() {
    assert_decoded(
        "k3-pcm16-mono",
        &wav_pcm16(1, 48000, &PCM16),
        1,
        6,
        &PCM16_EXPECTED,
    );
}

#[test]
fn k3_pcm16_stereo() {
    assert_decoded(
        "k3-pcm16-stereo",
        &wav_pcm16(2, 48000, &PCM16),
        2,
        3,
        &PCM16_EXPECTED,
    );
}

#[test]
fn k3_pcm24_mono() {
    assert_decoded(
        "k3-pcm24-mono",
        &wav_pcm24(1, 48000, &PCM24),
        1,
        6,
        &PCM24_EXPECTED,
    );
}

#[test]
fn k3_pcm24_stereo() {
    assert_decoded(
        "k3-pcm24-stereo",
        &wav_pcm24(2, 48000, &PCM24),
        2,
        3,
        &PCM24_EXPECTED,
    );
}

#[test]
fn k3_f32_mono() {
    let samples = f32_samples();
    assert_decoded("k3-f32-mono", &wav_f32(1, 48000, &samples), 1, 6, &samples);
}

#[test]
fn k3_f32_stereo() {
    let samples = f32_samples();
    assert_decoded(
        "k3-f32-stereo",
        &wav_f32(2, 48000, &samples),
        2,
        3,
        &samples,
    );
}
