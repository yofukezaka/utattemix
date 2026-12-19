//! 外部コマンドの ffmpeg で作った FLAC・MP3・OGG Vorbis を `DefaultDecoder` で読むテスト (X1〜X4 と、f093 の X1〜X3)。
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
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use vox_io::{
    AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, Flow, LoadEnv, LoadError,
    LoadObserver, LoadOutcome, LoadRequest, PcmPins, RealFileOps, SinkError, Stage, check_format,
    load_source,
};
use vox_testkit::{sine_pcm16, wav_pcm16};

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

/// 入力は 16 サンプル。 ffmpeg 9.1 の FLAC のエンコーダーは 16 (FLAC の最小のブロックサイズ) より短い入力を変換できない (4 と 15 は失敗した)。
#[test]
#[ignore = "ffmpeg が必要"]
fn x1_flac_from_ffmpeg() {
    let dir = TempDir::new("x1");
    let wav = dir.path("in.wav");
    fs::write(
        &wav,
        wav_pcm16(
            1,
            44100,
            &[0, 16384, -32768, 32767, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ),
    )
    .expect("書ける");
    let flac = dir.path("out.flac");
    ffmpeg_convert(&wav, &flac, &["-c:a", "flac"]);

    let decoded = decode_ok(&flac);

    assert_eq!(
        decoded.samples,
        [
            0.0,
            0.5,
            -1.0,
            0.999969482421875,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0
        ]
    );
    assert_eq!(decoded.format.sample_rate, 44100);
    assert_eq!(decoded.format.channels, 1);
}

/// X2〜X5 の入力: 1 kHz・振幅 0.5・1 秒・モノラル・44.1 kHz の 16 bit WAV。
fn x2_input_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &sine_pcm16(44100, 1000.0, 0.5, 44100))
}

#[test]
#[ignore = "ffmpeg が必要"]
fn x2_mp3_from_ffmpeg_removes_delay_and_padding() {
    let dir = TempDir::new("x2");
    let wav = dir.path("in.wav");
    fs::write(&wav, x2_input_wav()).expect("書ける");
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
    fs::write(&wav, x2_input_wav()).expect("書ける");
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
    fs::write(&wav, x2_input_wav()).expect("書ける");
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
    fs::write(&wav, x2_input_wav()).expect("書ける");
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

// ---- Ogg の走査の途中のキャンセル (f025 の C6・C7・C9) ----

/// `CollectSink` に、`check_cancel` の呼び出しを数える (常にキャンセルしない) 実装を足した受け手。
struct CheckCountingSink {
    inner: CollectSink,
    check_calls: usize,
}

impl CheckCountingSink {
    fn new() -> CheckCountingSink {
        CheckCountingSink {
            inner: CollectSink {
                format_calls: 0,
                samples_before_format: false,
                samples: Vec::new(),
                positions: Vec::new(),
            },
            check_calls: 0,
        }
    }
}

impl DecodeSink for CheckCountingSink {
    fn format(&mut self, f: AudioFormat) -> Result<(), SinkError> {
        self.inner.format(f)
    }

    fn samples(&mut self, interleaved: &[f32], bytes_read: u64) -> Result<(), SinkError> {
        self.inner.samples(interleaved, bytes_read)
    }

    fn check_cancel(&mut self) -> Result<(), SinkError> {
        self.check_calls += 1;
        Ok(())
    }
}

fn decode_counting_checks(path: &Path) -> (AudioFormat, CheckCountingSink) {
    let mut file = File::open(path).expect("ファイルを開ける");
    let len = file.metadata().expect("長さを読める").len();
    let mut sink = CheckCountingSink::new();
    let format = DefaultDecoder
        .decode(&mut file, len, &mut sink)
        .expect("デコードできる");
    (format, sink)
}

/// C9: probe が MP3 と判定する入力は、走査をしないため `check_cancel` を 1 回も呼ばず、結果は今と同じ (X2 と同じ期待値)。
#[test]
#[ignore = "ffmpeg が必要"]
fn c9_mp3_from_ffmpeg_does_not_call_check_cancel() {
    let dir = TempDir::new("c9-mp3");
    let wav = dir.path("in.wav");
    fs::write(&wav, x2_input_wav()).expect("書ける");
    let mp3 = dir.path("out.mp3");
    ffmpeg_convert(&wav, &mp3, &["-c:a", "libmp3lame", "-b:a", "192k"]);

    let (format, sink) = decode_counting_checks(&mp3);

    assert_eq!(sink.check_calls, 0);
    assert_eq!(
        format,
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
    assert_eq!(sink.inner.samples.len(), 44100);
    let frequency = zero_cross_frequency(&sink.inner.samples, 44100);
    assert!(
        (990.0..=1010.0).contains(&frequency),
        "周波数 {frequency} Hz"
    );
    let peak = max_abs(&sink.inner.samples);
    assert!((0.45..=0.55).contains(&peak), "振幅の最大 {peak}");
}

/// C7: `check_cancel` を実装しない受け手 (`CollectSink`) と、キャンセルしない `check_cancel` を実装した受け手で、
/// ffmpeg の Ogg Vorbis を読むと、形式もサンプルも同じになる。 後者は走査の途中で `check_cancel` を呼ぶ。
#[test]
#[ignore = "ffmpeg が必要"]
fn c7_ogg_vorbis_gives_the_same_result_with_and_without_check_cancel() {
    let dir = TempDir::new("c7-ogg");
    let wav = dir.path("in.wav");
    fs::write(&wav, x2_input_wav()).expect("書ける");
    let ogg = dir.path("out.ogg");
    ffmpeg_convert(&wav, &ogg, &["-c:a", "libvorbis", "-q:a", "6"]);

    let without_check_cancel = decode_ok(&ogg);
    let (format, with_check_cancel) = decode_counting_checks(&ogg);

    let expected_format = AudioFormat {
        sample_rate: 44100,
        channels: 1,
    };
    assert_eq!(without_check_cancel.format, expected_format);
    assert_eq!(format, expected_format);
    assert!(
        (43000..=46000).contains(&without_check_cancel.samples.len()),
        "フレーム数 {}",
        without_check_cancel.samples.len()
    );
    assert_eq!(
        without_check_cancel.samples,
        with_check_cancel.inner.samples
    );
    // 最初のページまでに 2 回と、終わりの 4 バイトの前に 1 回に、ページの読み取りの前ごとの確かめが加わる (ページは 3 つ以上)
    assert!(
        with_check_cancel.check_calls >= 5,
        "確かめの回数 {}",
        with_check_cancel.check_calls
    );
}

/// `Stage::Decode` の通知の割合を記録する、キャンセルしない通知。
struct DecodeFractions(Mutex<Vec<f64>>);

impl LoadObserver for DecodeFractions {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage == Stage::Decode {
            self.0.lock().unwrap().push(fraction);
        }
        Flow::Continue
    }
}

/// C6: ffmpeg の Ogg Vorbis を読み込むと、走査の間のデコードの段階の割合は 0 のままで、全体を通して減らず、最後は 1 になる。
#[test]
#[ignore = "ffmpeg が必要"]
fn c6_ogg_vorbis_load_reports_zero_during_the_scan_and_never_decreases() {
    let dir = TempDir::new("c6-ogg");
    let wav = dir.path("in.wav");
    fs::write(&wav, x2_input_wav()).expect("書ける");
    let ogg = dir.path("out.ogg");
    ffmpeg_convert(&wav, &ogg, &["-c:a", "libvorbis", "-q:a", "6"]);
    let request = LoadRequest {
        path: ogg,
        cache_dir: dir.path("cache"),
        job_id: 1,
        pcm_created: Arc::new(AtomicBool::new(false)),
    };
    let env = LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    };
    let observer = DecodeFractions(Mutex::new(Vec::new()));

    let result = load_source(&request, &env, &observer);

    assert!(
        matches!(result, Ok(LoadOutcome::Loaded { .. })),
        "{result:?}"
    );
    let fractions = observer.0.lock().unwrap().clone();
    // 読み込みの始まりの 0 と、走査の確かめ (5 回以上) の 0 が先頭に並ぶ
    let leading_zeros = fractions.iter().take_while(|f| **f == 0.0).count();
    assert!(
        leading_zeros >= 6,
        "先頭の 0 が {leading_zeros} 個: {fractions:?}"
    );
    assert!(
        fractions.windows(2).all(|w| w[0] <= w[1]),
        "減らない: {fractions:?}"
    );
    assert_eq!(fractions.last(), Some(&1.0));
}

// ---- 総フレーム数のヘッダーがある MP3 の欠けの検出 (f092 の X6・X7) ----

/// ffmpeg で作る MP3 の種類。 ヘッダーの種類と ID3v2 の有無の組。
struct Mp3Variant {
    label: &'static str,
    /// `-c:a` 以降の引数。
    args: &'static [&'static str],
    /// Xing/Info のタグ (総フレーム数) があるか。
    has_frame_count_header: bool,
    /// 切る長さ (バイト)。 少なくとも 3 フレーム分。 CBR は 3 * 418、VBR は 1 フレームの最大の長さ 1441 の 3 倍。
    cut_len: usize,
}

const MP3_VARIANTS: [Mp3Variant; 6] = [
    Mp3Variant {
        label: "cbr-id3v2",
        args: &["-c:a", "libmp3lame", "-b:a", "128k", "-id3v2_version", "3"],
        has_frame_count_header: true,
        cut_len: 3 * 418,
    },
    Mp3Variant {
        label: "cbr-no-id3v2",
        args: &[
            "-c:a",
            "libmp3lame",
            "-b:a",
            "128k",
            "-id3v2_version",
            "0",
            "-write_id3v1",
            "0",
        ],
        has_frame_count_header: true,
        cut_len: 3 * 418,
    },
    Mp3Variant {
        label: "vbr-id3v2",
        args: &["-c:a", "libmp3lame", "-q:a", "4", "-id3v2_version", "3"],
        has_frame_count_header: true,
        cut_len: 3 * 1441,
    },
    Mp3Variant {
        label: "vbr-no-id3v2",
        args: &[
            "-c:a",
            "libmp3lame",
            "-q:a",
            "4",
            "-id3v2_version",
            "0",
            "-write_id3v1",
            "0",
        ],
        has_frame_count_header: true,
        cut_len: 3 * 1441,
    },
    Mp3Variant {
        label: "no-tag-id3v2",
        args: &[
            "-c:a",
            "libmp3lame",
            "-b:a",
            "128k",
            "-write_xing",
            "0",
            "-id3v2_version",
            "3",
        ],
        has_frame_count_header: false,
        cut_len: 3 * 418,
    },
    Mp3Variant {
        label: "no-tag-no-id3v2",
        args: &[
            "-c:a",
            "libmp3lame",
            "-b:a",
            "128k",
            "-write_xing",
            "0",
            "-id3v2_version",
            "0",
            "-write_id3v1",
            "0",
        ],
        has_frame_count_header: false,
        cut_len: 3 * 418,
    },
];

/// 2 秒の正弦波の WAV から `variant` の MP3 を作り、バイト列を返す。 ID3v1 が末尾にないことを確かめる。
fn x6_mp3_bytes(dir: &TempDir, variant: &Mp3Variant) -> Vec<u8> {
    let wav = dir.path("in2s.wav");
    fs::write(
        &wav,
        wav_pcm16(1, 44100, &sine_pcm16(44100, 1000.0, 0.5, 88200)),
    )
    .expect("書ける");
    let mp3 = dir.path(&format!("{}.mp3", variant.label));
    ffmpeg_convert(&wav, &mp3, variant.args);
    let bytes = fs::read(&mp3).expect("読める");
    assert!(bytes.len() > 128, "{}: 短すぎる", variant.label);
    assert_ne!(
        &bytes[bytes.len() - 128..bytes.len() - 125],
        b"TAG",
        "{}: ffmpeg が末尾に ID3v1 を書いた",
        variant.label
    );
    bytes
}

/// 読み込みの入口で `bytes` を読む。
fn load_mp3_bytes(dir: &TempDir, file_name: &str, bytes: &[u8]) -> Result<LoadOutcome, LoadError> {
    let path = dir.path(file_name);
    fs::write(&path, bytes).expect("書ける");
    let request = LoadRequest {
        path,
        cache_dir: dir.path("cache"),
        job_id: 1,
        pcm_created: Arc::new(AtomicBool::new(false)),
    };
    let env = LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    };
    load_source(&request, &env, &DecodeFractions(Mutex::new(Vec::new())))
}

/// X6: ffmpeg の MP3 (CBR・VBR、ID3v2 の有無、タグなし) がすべて読める (`Corrupt` にならない)。
#[test]
#[ignore = "ffmpeg が必要"]
fn x6_mp3_from_ffmpeg_is_not_corrupt() {
    let dir = TempDir::new("x6");
    for variant in &MP3_VARIANTS {
        let bytes = x6_mp3_bytes(&dir, variant);
        let path = dir.path(&format!("x6-{}.mp3", variant.label));
        fs::write(&path, &bytes).expect("書ける");

        let decoded = decode_ok(&path);

        assert_eq!(decoded.format.sample_rate, 44100, "{}", variant.label);
        assert_eq!(decoded.format.channels, 1, "{}", variant.label);
        if variant.has_frame_count_header {
            assert_eq!(
                decoded.samples.len(),
                88200,
                "{}: gapless で遅延とパディングを除いた 2 秒",
                variant.label
            );
        } else {
            // タグがないと遅延とパディングを除けない。 2 秒より 3 フレーム (1152 サンプル) まで長い
            assert!(
                (88200..=88200 + 3 * 1152).contains(&decoded.samples.len()),
                "{}: {}",
                variant.label,
                decoded.samples.len()
            );
        }
        let result = load_mp3_bytes(&dir, &format!("x6-load-{}.mp3", variant.label), &bytes);
        assert!(
            matches!(result, Ok(LoadOutcome::Loaded { .. })),
            "{}: {result:?}",
            variant.label
        );
    }
}

/// X7: Xing/Info のタグのある MP3 は、末尾を 3 フレーム以上切ると `DecodeFailed`。 タグなしのものは同じだけ切っても読める。
#[test]
#[ignore = "ffmpeg が必要"]
fn x7_truncated_mp3_with_a_frame_count_header_is_decode_failed() {
    let dir = TempDir::new("x7");
    for variant in &MP3_VARIANTS {
        let bytes = x6_mp3_bytes(&dir, variant);
        let cut = &bytes[..bytes.len() - variant.cut_len];

        let result = load_mp3_bytes(&dir, &format!("x7-{}.mp3", variant.label), cut);

        if variant.has_frame_count_header {
            assert!(
                matches!(result, Err(LoadError::DecodeFailed { .. })),
                "{}: {result:?}",
                variant.label
            );
        } else {
            assert!(
                matches!(result, Ok(LoadOutcome::Loaded { .. })),
                "{}: {result:?}",
                variant.label
            );
        }
    }
}

// ---- f093: 総フレーム数のヘッダーがない MP3 を末尾まで読み込む (X1〜X3) ----

/// symphonia を直接開いたときの `Track::num_frames` と `Track::delay` (ヘッダーがなければ見積もりの長さ)。
fn symphonia_track(path: &Path) -> (Option<u64>, Option<u32>) {
    let file = File::open(path).expect("ファイルを開ける");
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .expect("symphonia が開ける");
    let track = format
        .default_track(TrackType::Audio)
        .expect("音声のトラックがある");
    (track.num_frames, track.delay)
}

/// 読み込まれたフレーム数 (チャンネルあたり)。
fn frame_count(decoded: &Decoded) -> usize {
    decoded.samples.len() / usize::from(decoded.format.channels)
}

/// 前提の確かめ: タグなしの MP3 を symphonia で直接開いた `Track::num_frames` (見積もり) が、読み込まれた長さより短い。
/// 見積もりが足りている入力は、修正の前でも通ってしまい、この修正を確かめられない。
/// 長さの期待値を確かめた後で呼ぶ (修正の前は、読み込まれた長さが見積もりに切られて、先に長さの期待値で落ちる)。
fn assert_estimate_was_short(label: &str, path: &Path, decoded: &Decoded) {
    let (estimate, _) = symphonia_track(path);
    let estimate = estimate.expect("タグなしでも見積もりがある");
    assert!(
        estimate < frame_count(decoded) as u64,
        "{label}: 前提が成り立たない。 見積もり {estimate} は読み込まれた長さ {} より短いはず",
        frame_count(decoded)
    );
}

/// f093 の X1 の入力: 48 kHz ステレオ・30 秒。 先頭 2 秒が振幅 0.9 の 1 kHz、続く 28 秒が振幅 0.01 の 1 kHz。
fn x1_input_wav() -> Vec<u8> {
    let mut mono = sine_pcm16(48000, 1000.0, 0.9, 2 * 48000);
    mono.extend(sine_pcm16(48000, 1000.0, 0.01, 28 * 48000));
    let stereo: Vec<i16> = mono.iter().flat_map(|&s| [s, s]).collect();
    wav_pcm16(2, 48000, &stereo)
}

/// f093 の X2・X3 の入力: 44.1 kHz モノラル・10 秒の 1 kHz・振幅 0.5。
fn x2_long_input_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &sine_pcm16(44100, 1000.0, 0.5, 10 * 44100))
}

/// f093 の X1: 先頭が大きな音で続きが小さな音の 30 秒をタグなしで作ると、見積もりが短くなっても末尾まで読める。
/// タグなしの [遅延, 遅延 + タグありの長さ) が、タグありの出力とビット単位で一致する。
#[test]
#[ignore = "ffmpeg が必要"]
fn x1_untagged_loud_then_quiet_mp3_reads_to_the_end() {
    let dir = TempDir::new("f093-x1");
    let wav = dir.path("in.wav");
    fs::write(&wav, x1_input_wav()).expect("書ける");
    let tagged = dir.path("tagged.mp3");
    ffmpeg_convert(&wav, &tagged, &["-c:a", "libmp3lame", "-q:a", "0"]);
    let tagged_decoded = decode_ok(&tagged);
    let (_, delay) = symphonia_track(&tagged);
    let delay = delay.expect("タグありの LAME 拡張に遅延がある") as usize;
    let tagged_len = frame_count(&tagged_decoded);

    for (label, id3v2_version) in [("no-tag-id3v2", "3"), ("no-tag-no-id3v2", "0")] {
        let untagged = dir.path(&format!("{label}.mp3"));
        ffmpeg_convert(
            &wav,
            &untagged,
            &[
                "-c:a",
                "libmp3lame",
                "-q:a",
                "0",
                "-write_xing",
                "0",
                "-id3v2_version",
                id3v2_version,
            ],
        );

        let decoded = decode_ok(&untagged);

        assert!(
            frame_count(&decoded) >= tagged_len + delay,
            "{label}: 読み込まれた長さ {} はタグありの長さ {tagged_len} + 遅延 {delay} 以上のはず",
            frame_count(&decoded)
        );
        let channels = usize::from(decoded.format.channels);
        assert_eq!(
            decoded.samples[delay * channels..(delay + tagged_len) * channels],
            tagged_decoded.samples[..],
            "{label}: タグなしの [遅延, 遅延 + タグありの長さ) はタグありの出力と一致する"
        );
        assert_estimate_was_short(label, &untagged, &decoded);
    }
}

/// f093 の X2: 44.1 kHz モノラル 10 秒をビットレート 96k・160k・192k のタグなしで作ると、読み込まれた長さが
/// 元の長さ + 遅延以上になる。
#[test]
#[ignore = "ffmpeg が必要"]
fn x2_untagged_mp3_at_several_bitrates_reads_to_the_end() {
    let dir = TempDir::new("f093-x2");
    let wav = dir.path("in.wav");
    fs::write(&wav, x2_long_input_wav()).expect("書ける");

    for bitrate in ["96k", "160k", "192k"] {
        let tagged = dir.path(&format!("tagged-{bitrate}.mp3"));
        ffmpeg_convert(&wav, &tagged, &["-c:a", "libmp3lame", "-b:a", bitrate]);
        let (_, delay) = symphonia_track(&tagged);
        let delay = delay.expect("タグありの LAME 拡張に遅延がある") as usize;
        let untagged = dir.path(&format!("untagged-{bitrate}.mp3"));
        ffmpeg_convert(
            &wav,
            &untagged,
            &["-c:a", "libmp3lame", "-b:a", bitrate, "-write_xing", "0"],
        );

        let decoded = decode_ok(&untagged);

        assert!(
            frame_count(&decoded) >= 441000 + delay,
            "{bitrate}: 読み込まれた長さ {} は元の長さ 441000 + 遅延 {delay} 以上のはず",
            frame_count(&decoded)
        );
        assert_estimate_was_short(bitrate, &untagged, &decoded);
    }
}

/// f093 の X3: 総フレーム数のヘッダーのあるものは、今までどおり元の長さになる (VBR の 30 秒と CBR の 10 秒)。
#[test]
#[ignore = "ffmpeg が必要"]
fn x3_tagged_mp3_keeps_the_original_length() {
    let dir = TempDir::new("f093-x3");
    let vbr_wav = dir.path("in-vbr.wav");
    fs::write(&vbr_wav, x1_input_wav()).expect("書ける");
    let vbr = dir.path("vbr.mp3");
    ffmpeg_convert(&vbr_wav, &vbr, &["-c:a", "libmp3lame", "-q:a", "0"]);
    let cbr_wav = dir.path("in-cbr.wav");
    fs::write(&cbr_wav, x2_long_input_wav()).expect("書ける");
    let cbr = dir.path("cbr.mp3");
    ffmpeg_convert(&cbr_wav, &cbr, &["-c:a", "libmp3lame", "-b:a", "128k"]);

    assert_eq!(frame_count(&decode_ok(&vbr)), 1_440_000, "VBR 30 秒");
    assert_eq!(frame_count(&decode_ok(&cbr)), 441_000, "CBR 10 秒");
}
