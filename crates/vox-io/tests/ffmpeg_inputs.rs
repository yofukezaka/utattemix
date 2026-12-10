//! 外部コマンドの ffmpeg で作った FLAC・MP3・OGG Vorbis を `DefaultDecoder` で読むテスト (X1〜X4)。
//!
//! ffmpeg が PATH にない環境では `#[ignore]` のため通常の `cargo test` では動かない。
//! `cargo test -p vox-io -- --ignored` で実行する (ffmpeg が PATH にない場合は
//! `ffmpeg が PATH にありません` を含むメッセージで失敗する)。 生成した音声ファイルは一時フォルダに置き、テストの終わりに消す。

// feature doc の表の値 (0.999969482421875) をそのまま literal で書く
#![allow(clippy::excessive_precision)]

use std::fs::{self, File};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::process::Command;

use vox_io::{
    AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, LoadError, SinkError,
    check_format,
};

/// テストごとの一時フォルダ。 `Drop` で中身ごと消す。
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("vox-io-ffmpeg-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("一時フォルダを作れる");
        TempDir(path)
    }

    fn path(&self, file_name: &str) -> PathBuf {
        self.0.join(file_name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 16 bit 整数 PCM、モノラルの WAV のバイト列。
fn mono_wav16(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // チャンネル数
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes()); // ブロックサイズ
    bytes.extend_from_slice(&16u16.to_le_bytes()); // ビット数
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    bytes
}

/// X2 の入力: 44100 Hz、1 秒、1000 Hz、振幅 0.5 の正弦波。
fn sine_wav() -> Vec<u8> {
    let samples: Vec<i16> = (0..44100)
        .map(|n| {
            let phase = 2.0 * std::f64::consts::PI * 1000.0 * f64::from(n) / 44100.0;
            (0.5 * 32768.0 * phase.sin()).round() as i16
        })
        .collect();
    mono_wav16(44100, &samples)
}

/// ffmpeg で `input` を `output` に変換する。 `codec_args` は `-c:a` 以降の引数。
fn ffmpeg_convert(input: &Path, output: &Path, codec_args: &[&str]) {
    let result = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(input)
        .args(codec_args)
        .arg(output)
        .output();
    match result {
        Ok(out) => assert!(
            out.status.success(),
            "ffmpeg が失敗した: {}",
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            panic!(
                "ffmpeg が PATH にありません。 ffmpeg をインストールして PATH に追加してください"
            )
        }
        Err(e) => panic!("ffmpeg を起動できない: {e}"),
    }
}

/// `DefaultDecoder` の結果。
#[derive(Debug)]
struct Decoded {
    format: AudioFormat,
    samples: Vec<f32>,
    /// `samples` の呼び出しごとの `bytes_read`。
    positions: Vec<u64>,
    /// `format` を呼んだ回数。
    format_calls: usize,
    /// `format` より前に `samples` を呼んだか。
    samples_before_format: bool,
}

struct CollectSink {
    format_calls: usize,
    samples_before_format: bool,
    samples: Vec<f32>,
    positions: Vec<u64>,
}

impl DecodeSink for CollectSink {
    fn format(&mut self, _f: AudioFormat) -> Result<(), SinkError> {
        self.format_calls += 1;
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], bytes_read: u64) -> Result<(), SinkError> {
        if self.format_calls == 0 {
            self.samples_before_format = true;
        }
        self.samples.extend_from_slice(interleaved);
        self.positions.push(bytes_read);
        Ok(())
    }
}

fn decode_file(path: &Path) -> Result<Decoded, DecodeError> {
    let mut file = File::open(path).expect("ファイルを開ける");
    let len = file.metadata().expect("長さを読める").len();
    let mut sink = CollectSink {
        format_calls: 0,
        samples_before_format: false,
        samples: Vec::new(),
        positions: Vec::new(),
    };
    let format = DefaultDecoder.decode(&mut file, len, &mut sink)?;
    Ok(Decoded {
        format,
        samples: sink.samples,
        positions: sink.positions,
        format_calls: sink.format_calls,
        samples_before_format: sink.samples_before_format,
    })
}

/// 読み込みに成功したことを確かめて結果を返す。 ファイルの長さに対する `bytes_read` の規約も確かめる。
fn decode_ok(path: &Path) -> Decoded {
    let result = decode_file(path);
    assert_eq!(
        result.as_ref().err().map(ToString::to_string),
        None,
        "{} のデコードが失敗した",
        path.display()
    );
    let decoded = result.expect("直前の assert で成功を確かめた");
    let len = fs::metadata(path).expect("長さを読める").len();
    assert_eq!(decoded.format_calls, 1, "format は 1 回だけ呼ぶ");
    assert!(
        !decoded.samples_before_format,
        "format より前に samples を呼んだ"
    );
    assert!(
        decoded.positions.windows(2).all(|w| w[0] <= w[1]),
        "bytes_read は減らない: {:?}",
        decoded.positions
    );
    assert!(
        decoded.positions.iter().all(|&p| p <= len),
        "bytes_read はファイルの長さ {len} 以下: {:?}",
        decoded.positions
    );
    decoded
}

/// 上向きのゼロ交差 (前が負、今が 0 以上) の数から求めた周波数 (Hz)。
fn zero_cross_frequency(samples: &[f32], sample_rate: u32) -> f64 {
    let crossings = samples
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    crossings as f64 * f64::from(sample_rate) / samples.len() as f64
}

fn max_abs(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// X2 と X4 が共通で確かめる MP3 の期待値。
fn assert_x2_expectations(decoded: &Decoded) {
    assert_eq!(decoded.format.sample_rate, 44100);
    assert_eq!(decoded.format.channels, 1);
    assert_eq!(
        decoded.samples.len(),
        44100,
        "遅延とパディングを除いたフレーム数"
    );
    let frequency = zero_cross_frequency(&decoded.samples, 44100);
    assert!(
        (990.0..=1010.0).contains(&frequency),
        "周波数 {frequency} Hz"
    );
    let peak = max_abs(&decoded.samples);
    assert!((0.45..=0.55).contains(&peak), "振幅の最大 {peak}");
}

#[test]
#[ignore = "ffmpeg が必要"]
fn x1_flac_from_ffmpeg() {
    let dir = TempDir::new("x1");
    let wav = dir.path("in.wav");
    fs::write(&wav, mono_wav16(44100, &[0, 16384, -32768, 32767])).expect("書ける");
    let flac = dir.path("out.flac");
    ffmpeg_convert(&wav, &flac, &["-c:a", "flac"]);

    let decoded = decode_ok(&flac);

    assert_eq!(decoded.samples, [0.0, 0.5, -1.0, 0.999969482421875]);
    assert_eq!(decoded.format.sample_rate, 44100);
    assert_eq!(decoded.format.channels, 1);
}

#[test]
#[ignore = "ffmpeg が必要"]
fn x2_mp3_from_ffmpeg_removes_delay_and_padding() {
    let dir = TempDir::new("x2");
    let wav = dir.path("in.wav");
    fs::write(&wav, sine_wav()).expect("書ける");
    let mp3 = dir.path("out.mp3");
    ffmpeg_convert(&wav, &mp3, &["-c:a", "libmp3lame", "-b:a", "192k"]);

    let decoded = decode_ok(&mp3);

    assert_x2_expectations(&decoded);
}

#[test]
#[ignore = "ffmpeg が必要"]
fn x3_ogg_vorbis_from_ffmpeg() {
    let dir = TempDir::new("x3");
    let wav = dir.path("in.wav");
    fs::write(&wav, sine_wav()).expect("書ける");
    let ogg = dir.path("out.ogg");
    ffmpeg_convert(&wav, &ogg, &["-c:a", "libvorbis", "-q:a", "6"]);

    let decoded = decode_ok(&ogg);

    assert_eq!(decoded.format.sample_rate, 44100);
    assert_eq!(decoded.format.channels, 1);
    assert!(
        (43000..=46000).contains(&decoded.samples.len()),
        "フレーム数 {}",
        decoded.samples.len()
    );
    let frequency = zero_cross_frequency(&decoded.samples, 44100);
    assert!(
        (990.0..=1010.0).contains(&frequency),
        "周波数 {frequency} Hz"
    );
    let peak = max_abs(&decoded.samples);
    assert!((0.45..=0.55).contains(&peak), "振幅の最大 {peak}");
}

#[test]
#[ignore = "ffmpeg が必要"]
fn x4_mp3_with_wav_extension_is_read_as_mp3() {
    let dir = TempDir::new("x4");
    let wav = dir.path("in.wav");
    fs::write(&wav, sine_wav()).expect("書ける");
    let mp3 = dir.path("out.mp3");
    ffmpeg_convert(&wav, &mp3, &["-c:a", "libmp3lame", "-b:a", "192k"]);
    let renamed = dir.path("mp3inside.wav");
    fs::rename(&mp3, &renamed).expect("名前を変えられる");

    let decoded = decode_ok(&renamed);

    assert_x2_expectations(&decoded);
}

/// Ogg コンテナの FLAC は、対応する形式 (OGG Vorbis) ではないため、`format` を呼ばずに `Unsupported` を返す。
#[test]
#[ignore = "ffmpeg が必要"]
fn x5_ogg_flac_is_unsupported_before_format() {
    let dir = TempDir::new("x5");
    let wav = dir.path("in.wav");
    fs::write(&wav, sine_wav()).expect("書ける");
    let ogg_flac = dir.path("flac-in-ogg.ogg");
    ffmpeg_convert(&wav, &ogg_flac, &["-c:a", "flac", "-f", "ogg"]);
    let mut file = File::open(&ogg_flac).expect("ファイルを開ける");
    let len = file.metadata().expect("長さを読める").len();
    let mut sink = CollectSink {
        format_calls: 0,
        samples_before_format: false,
        samples: Vec::new(),
        positions: Vec::new(),
    };

    let result = DefaultDecoder.decode(&mut file, len, &mut sink);

    assert!(
        matches!(result, Err(DecodeError::Unsupported)),
        "{result:?}"
    );
    assert_eq!(sink.format_calls, 0, "format を呼ばない");
    assert!(sink.samples.is_empty());
}

/// `format` で `check_format` を呼ぶ受け手 (読み込みの処理と同じ使い方)。
struct CheckingSink;

impl DecodeSink for CheckingSink {
    fn format(&mut self, f: AudioFormat) -> Result<(), SinkError> {
        check_format("n5.ogg", &f)?;
        Ok(())
    }

    fn samples(&mut self, _interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        Ok(())
    }
}

fn decode_with_check(path: &Path) -> Result<AudioFormat, DecodeError> {
    let mut file = File::open(path).expect("ファイルを開ける");
    let len = file.metadata().expect("長さを読める").len();
    DefaultDecoder.decode(&mut file, len, &mut CheckingSink)
}

/// 3 チャンネルの WAV のバイト列 (16 bit、44100 Hz、1 秒、チャンネルごとに別の周波数)。
fn three_channel_wav() -> Vec<u8> {
    let frames = 44100u32;
    let data_len = frames * 3 * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&3u16.to_le_bytes()); // チャンネル数
    bytes.extend_from_slice(&44100u32.to_le_bytes());
    bytes.extend_from_slice(&(44100u32 * 6).to_le_bytes());
    bytes.extend_from_slice(&6u16.to_le_bytes()); // ブロックサイズ
    bytes.extend_from_slice(&16u16.to_le_bytes()); // ビット数
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for n in 0..frames {
        for frequency in [440.0f64, 660.0, 880.0] {
            let phase = 2.0 * std::f64::consts::PI * frequency * f64::from(n) / 44100.0;
            let sample = (0.3 * 32768.0 * phase.sin()).round() as i16;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
    }
    bytes
}

/// N5: 3 チャンネルの Ogg Vorbis は、そのままなら `UnsupportedChannels`、途中のページの本体を 1 バイト壊すと
/// `Corrupt` (読み込みでは `DecodeFailed`)。 ページの CRC が合わなくなるため、チャンネル数の確かめより前に決まる。
#[test]
#[ignore = "ffmpeg が必要"]
fn n5_three_channel_vorbis_with_a_corrupt_page() {
    let dir = TempDir::new("n5");
    let wav = dir.path("in.wav");
    fs::write(&wav, three_channel_wav()).expect("書ける");
    let ogg = dir.path("three.ogg");
    ffmpeg_convert(&wav, &ogg, &["-c:a", "libvorbis"]);

    // そのままのもの
    let result = decode_with_check(&ogg);
    assert!(
        matches!(
            result,
            Err(DecodeError::Sink(SinkError::Load(
                LoadError::UnsupportedChannels { channels: 3, .. }
            )))
        ),
        "{result:?}"
    );

    // ヘッダーのページ (先頭の 2 ページ) より後の、途中のページの本体の 1 バイトを XOR 0x01 する。
    // ページは先頭から ヘッダー 27 バイト + segment table + 本体 の長さで順にたどる
    let mut bytes = fs::read(&ogg).expect("読める");
    let mut pages: Vec<(usize, usize)> = Vec::new(); // (本体の始まり, 本体の長さ)
    let mut pos = 0;
    while pos + 27 <= bytes.len() && &bytes[pos..pos + 4] == b"OggS" {
        let segment_count = usize::from(bytes[pos + 26]);
        let table_end = pos + 27 + segment_count;
        let body_len: usize = bytes[pos + 27..table_end]
            .iter()
            .map(|&b| usize::from(b))
            .sum();
        pages.push((table_end, body_len));
        pos = table_end + body_len;
    }
    assert_eq!(pos, bytes.len(), "全体がページの列である");
    assert!(pages.len() >= 3, "ページが 3 つ以上ある: {}", pages.len());
    // 添字 max(2, 半分) のページから後ろで、本体が空でない最初のページ。 なければ添字 2 から
    let start_index = (pages.len() / 2).max(2).min(pages.len() - 1);
    let (body_start, body_len) = pages[start_index..]
        .iter()
        .chain(pages[2..start_index].iter())
        .copied()
        .find(|&(_, body_len)| body_len > 0)
        .expect("本体のあるページがある");
    assert!(body_start + body_len <= bytes.len());
    bytes[body_start] ^= 0x01;
    let broken = dir.path("three-broken.ogg");
    fs::write(&broken, &bytes).expect("書ける");

    let result = decode_with_check(&broken);
    assert!(matches!(result, Err(DecodeError::Corrupt)), "{result:?}");
}

/// WAV でも既知の形式でもない 9 バイトは、サンプルをデコードせず `Unsupported` を返す。
#[test]
fn not_audio_nine_bytes_is_unsupported() {
    let bytes = b"not audio".to_vec();
    let len = bytes.len() as u64;
    let mut sink = CollectSink {
        format_calls: 0,
        samples_before_format: false,
        samples: Vec::new(),
        positions: Vec::new(),
    };

    let result = DefaultDecoder.decode(&mut Cursor::new(bytes), len, &mut sink);

    assert!(
        matches!(result, Err(DecodeError::Unsupported)),
        "{result:?}"
    );
    assert_eq!(
        sink.format_calls, 0,
        "形式が分からないので format を呼ばない"
    );
    assert!(sink.samples.is_empty());
}
