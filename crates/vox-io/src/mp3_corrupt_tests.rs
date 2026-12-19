//! 総フレーム数のヘッダー (Xing/Info・VBRI) がある壊れた MP3 の検出のテスト。 `DefaultDecoder` と読み込みの入口を通す。
//! 検証項目は `docs/superpowers/specs/2026-12-19-f092-corrupt-mp3-detection.md` の M1〜M8、M10、M11 と、
//! 比べる長さを決める関数 (`expected_length`) の単体テスト。 期待値は feature doc と、入力から数えた literal。
//!
//! 入力はテストのコードで組み立てた MP3 のバイト列 (`test_mp3`)。 音声のフレームは 20 個 (タグのフレームを含めない) を既定とし、
//! 1 フレームは 1152 サンプル (MPEG-2 は 576) で、20 フレームの長さは 23040 サンプル。

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, check_format};
use crate::error::{DecodeError, LoadError, SinkError};
use crate::fs_ops::RealFileOps;
use crate::load::{LoadEnv, LoadOutcome, LoadRequest, load_source};
use crate::mp3_header::{FrameCountHeader, HeaderFrames, HeaderKind, expected_length};
use crate::pins::PcmPins;
use crate::progress::{Flow, LoadObserver, Stage};
use crate::test_mp3::{
    BuiltMp3, FrameKind, Id3v2Spec, LameSpec, Mp3Spec, TagSpec, XingId, build_mp3,
};
use crate::test_support::TempDir;

// ---- 入力 ----

/// 音声のフレーム 20 個に、フレーム数 20 のタグ `tag` を付けた MP3。
fn mp3_with(frame: FrameKind, tag: TagSpec) -> BuiltMp3 {
    build_mp3(&Mp3Spec {
        frame,
        tag,
        audio_frames: 20,
        ..Mp3Spec::default()
    })
}

/// MPEG-1・44100 Hz・モノラル、フレーム数 20 の Info。
fn info20() -> BuiltMp3 {
    mp3_with(FrameKind::Mpeg1Mono44100Kbps128, TagSpec::info(20))
}

/// 総フレーム数の印のない Info (フラグ 0)。 symphonia は総フレーム数のヘッダーがないものとして扱う。
fn info_without_count_flag() -> TagSpec {
    TagSpec::Xing {
        id: XingId::Info,
        flags: 0,
        frames: 0,
        lame: None,
    }
}

/// タグのフレームのない MP3 (音声のフレーム 20)。
fn no_tag() -> BuiltMp3 {
    mp3_with(FrameKind::Mpeg1Mono44100Kbps128, TagSpec::None)
}

// ---- 読み込み ----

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

/// `DefaultDecoder` で読む。
fn decode(bytes: &[u8]) -> Result<Decoded, DecodeError> {
    let mut sink = CheckingSink {
        file_name: "m.mp3",
        samples: Vec::new(),
    };
    let format = DefaultDecoder.decode(
        &mut Cursor::new(bytes.to_vec()),
        bytes.len() as u64,
        &mut sink,
    )?;
    Ok(Decoded {
        format,
        samples: sink.samples,
    })
}

/// 読めることを確かめて、読み込まれたサンプル数 (モノラルなのでフレーム数) を返す。
fn length_of(label: &str, bytes: &[u8]) -> usize {
    let result = decode(bytes).map(|decoded| decoded.samples.len());
    assert!(result.is_ok(), "{label}: 読み込めるはずだが {result:?}");
    result.unwrap_or_default()
}

/// `DecodeError::Corrupt` になることを確かめる。
fn assert_corrupt(label: &str, bytes: &[u8]) {
    let result = decode(bytes).map(|decoded| decoded.samples.len());
    assert!(
        matches!(result, Err(DecodeError::Corrupt)),
        "{label}: Corrupt のはずだが {result:?} (Ok はサンプル数)"
    );
}

/// symphonia を直接開いたときの `Track::num_frames`。
fn symphonia_num_frames(bytes: &[u8]) -> Option<u64> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .expect("symphonia が開ける");
    format
        .default_track(TrackType::Audio)
        .expect("音声のトラックがある")
        .num_frames
}

// ---- 読み込みの入口 ----

struct Silent;

impl LoadObserver for Silent {
    fn progress(&self, _stage: Stage, _fraction: f64) -> Flow {
        Flow::Continue
    }
}

struct Scene {
    tmp: TempDir,
}

impl Scene {
    fn new(label: &str) -> Scene {
        let scene = Scene {
            tmp: TempDir::new(label),
        };
        std::fs::create_dir_all(scene.tmp.path().join("src")).unwrap();
        scene
    }

    fn write(&self, file_name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.tmp.path().join("src").join(file_name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn request(&self, path: &Path) -> LoadRequest {
        LoadRequest {
            path: path.to_path_buf(),
            cache_dir: self.tmp.path().join("cache"),
            job_id: 1,
            pcm_created: Arc::new(AtomicBool::new(false)),
        }
    }

    /// `pcm` フォルダの中の、`.pcm` か `.pcm.tmp` で終わるファイル名。 フォルダがなければ空。
    fn leftover_cache_files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.tmp.path().join("cache").join("pcm")) else {
            return Vec::new();
        };
        entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".pcm") || name.ends_with(".pcm.tmp"))
            .collect()
    }
}

fn default_env() -> LoadEnv {
    LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    }
}

/// 読み込みが `DecodeFailed` になり、`.pcm` と `.pcm.tmp` を残さないことを確かめる。
fn assert_load_decode_failed(label: &str, bytes: &[u8]) {
    let scene = Scene::new(label);
    let path = scene.write("m.mp3", bytes);

    let result = load_source(&scene.request(&path), &default_env(), &Silent);

    assert_eq!(
        result.err(),
        Some(LoadError::DecodeFailed {
            file_name: "m.mp3".to_string()
        }),
        "{label}"
    );
    assert_eq!(
        scene.leftover_cache_files(),
        Vec::<String>::new(),
        "{label}"
    );
}

/// 読み込みが成功することを確かめる。
fn assert_load_loaded(label: &str, bytes: &[u8]) {
    let scene = Scene::new(label);
    let path = scene.write("m.mp3", bytes);

    let result = load_source(&scene.request(&path), &default_env(), &Silent);

    assert!(
        matches!(result, Ok(LoadOutcome::Loaded { .. })),
        "{label}: {result:?}"
    );
}

// ---- テスト ----

#[test]
fn m1_intact_info_mp3_reads_the_header_length() {
    let built = info20();

    let decoded = decode(&built.bytes).expect("読める");

    assert_eq!(
        decoded.format,
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
    assert_eq!(decoded.samples.len(), 23040);
    assert_load_loaded("m1", &built.bytes);
}

#[test]
fn m2_missing_frames_beyond_one_frame_are_corrupt() {
    let built = info20();
    // 末尾の 2 フレーム (差 2304)
    let tail_cut = built.without_last_frames(2);
    // 途中 (音声の 5・6 番目) の 2 フレーム (差 2304)
    let middle_cut = built.without_frames(5..7);

    assert_corrupt("tail", &tail_cut);
    assert_corrupt("middle", &middle_cut);
    assert_load_decode_failed("m2-tail", &tail_cut);
    assert_load_decode_failed("m2-middle", &middle_cut);
}

#[test]
fn m3_the_boundary_is_1152_samples() {
    // 遅延・パディングなしの Info (20) から最後の 1 フレームを除いたもの (差 1152)
    let built = info20();
    assert_eq!(
        length_of("one frame short", &built.without_last_frames(1)),
        21888
    );
    // 最後のフレームの途中 (200 バイト目) で切ったもの (差 1152)
    let last_frame = built.frames.len() - 1;
    assert_eq!(
        length_of(
            "cut inside the last frame",
            &built.cut_inside_frame(last_frame, 200)
        ),
        21888
    );

    // LAME 拡張 (遅延 529、パディング 1151) の Info (20) から最後の 2 フレームを除いたもの (差 2 * 1152 - 1151 = 1153)
    let lame = mp3_with(
        FrameKind::Mpeg1Mono44100Kbps128,
        TagSpec::info(20).with_lame(LameSpec::for_delay_and_padding(529, 1151)),
    );
    assert_eq!(length_of("lame intact", &lame.bytes), 21360);
    assert_corrupt("lame two frames short", &lame.without_last_frames(2));
}

#[test]
fn m4_lame_delay_and_padding_are_trimmed_before_comparing() {
    let built = mp3_with(
        FrameKind::Mpeg1Mono44100Kbps128,
        TagSpec::info(20).with_lame(LameSpec::for_delay_and_padding(529, 300)),
    );

    // 20 * 1152 - 529 - 300
    assert_eq!(length_of("intact", &built.bytes), 22211);
    // 最後のフレームを除いたもの (差 1152 - 300 = 852)
    assert_eq!(
        length_of("one frame short", &built.without_last_frames(1)),
        21359
    );
}

#[test]
fn m5_xing_and_vbri_are_checked_too() {
    for (label, tag) in [("xing", TagSpec::xing(20)), ("vbri", TagSpec::vbri(20))] {
        let built = mp3_with(FrameKind::Mpeg1Mono44100Kbps128, tag);

        assert_eq!(length_of(label, &built.bytes), 23040, "{label}");
        assert_corrupt(label, &built.without_last_frames(2));
    }
}

#[test]
fn m6_a_leading_id3v2_tag_does_not_hide_the_header() {
    let built = build_mp3(&Mp3Spec {
        tag: TagSpec::info(20),
        audio_frames: 20,
        id3v2: vec![Id3v2Spec {
            body_len: 100,
            footer: false,
        }],
        ..Mp3Spec::default()
    });

    assert_eq!(length_of("intact", &built.bytes), 23040);
    assert_corrupt("two frames short", &built.without_last_frames(2));
    assert_load_loaded("m6", &built.bytes);
}

#[test]
fn m7_files_without_a_frame_count_header_are_not_checked() {
    // タグのフレームのないもの (音声のフレーム 20)、総フレーム数の印のない Info (音声のフレーム 20)
    let materials = [
        ("no tag", no_tag()),
        (
            "info without count flag",
            mp3_with(FrameKind::Mpeg1Mono44100Kbps128, info_without_count_flag()),
        ),
    ];
    for (label, built) in &materials {
        assert_eq!(length_of(label, &built.bytes), 23040, "{label}");
        assert_eq!(
            length_of(label, &built.without_last_frames(2)),
            18 * 1152,
            "{label}: 末尾の 2 フレームを除いたもの"
        );
    }

    // symphonia の見積もりが実際の長さより 1152 を超えて大きくなる素材: 末尾にフレームでない 0 のバイトを 4 * 417 付ける。
    // タグのないものは、最初の 17 フレームの平均の長さ 417 でファイルの残り (20 * 417 + 4 * 417 バイト) を割った 24 フレームになる。
    // 印のない Info は、最初のフレームを Xing/Info のタグとして読むため見積もらず、`Track::num_frames` は `None` になる
    // (総フレーム数を持たない Info を `Track::num_frames` が `Some` かで見分ける誤りは、タグのないものが捕らえる)
    let expected_estimates = [Some(24 * 1152), None];
    for ((label, built), expected_estimate) in materials.iter().zip(expected_estimates) {
        let mut padded = built.bytes.clone();
        padded.extend(std::iter::repeat_n(0u8, 4 * 417));

        let num_frames = symphonia_num_frames(&padded);

        assert_eq!(
            num_frames, expected_estimate,
            "{label}: symphonia の見積もり"
        );
        if let Some(num_frames) = num_frames {
            assert!(
                num_frames - 23040 > 1152,
                "{label}: 前提: 見積もり {num_frames} と読み込まれた長さ 23040 の差が 1152 を超える"
            );
        }
        assert_eq!(length_of(label, &padded), 23040, "{label}");
    }
}

#[test]
fn m8_same_length_damage_is_not_detected() {
    let built = info20();
    let mut bytes = built.bytes.clone();
    // 音声の 10 番目のフレーム (タグのフレームが 0 番目) のサイド情報 (4 + 17 バイト) より後を変える
    let frame = &built.frames[10];
    for byte in &mut bytes[frame.start + 21..frame.end] {
        *byte = 0x55;
    }

    assert_eq!(length_of("damaged", &bytes), 23040);
}

#[test]
fn m10_mpeg2_uses_the_same_1152_threshold() {
    let built = mp3_with(FrameKind::Mpeg2Mono22050Kbps64, TagSpec::info(20));

    // 20 * 576
    assert_eq!(length_of("intact", &built.bytes), 11520);
    // 2 フレーム除いたもの (差 1152)
    assert_eq!(
        length_of("two frames short", &built.without_last_frames(2)),
        10368
    );
    // 3 フレーム除いたもの (差 1728)
    assert_corrupt("three frames short", &built.without_last_frames(3));
}

// ---- キャンセル ----

/// `cancel_at` 回目 (1 始まり) の `check_cancel` で `Err(SinkError::Cancelled)` を返し、呼び出しを数える受け手。
struct CancelAt {
    cancel_at: usize,
    check_calls: usize,
    format_calls: usize,
    sample_calls: usize,
}

impl DecodeSink for CancelAt {
    fn format(&mut self, _f: AudioFormat) -> Result<(), SinkError> {
        self.format_calls += 1;
        Ok(())
    }

    fn samples(&mut self, _interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.sample_calls += 1;
        Ok(())
    }

    fn check_cancel(&mut self) -> Result<(), SinkError> {
        self.check_calls += 1;
        if self.check_calls == self.cancel_at {
            return Err(SinkError::Cancelled);
        }
        Ok(())
    }
}

fn decode_cancelling_at(
    bytes: &[u8],
    cancel_at: usize,
) -> (Result<AudioFormat, DecodeError>, CancelAt) {
    let mut sink = CancelAt {
        cancel_at,
        check_calls: 0,
        format_calls: 0,
        sample_calls: 0,
    };
    let result = DefaultDecoder.decode(
        &mut Cursor::new(bytes.to_vec()),
        bytes.len() as u64,
        &mut sink,
    );
    (result, sink)
}

#[test]
fn m11_cancel_during_the_header_check_is_cancelled() {
    // 1 つ目は小さな MP3。 2 つ目は、先頭の ID3v2 が元ファイルの読み取りの窓 (65,536 バイト) を超えるため、
    // 判定の読み取りが 2 回以上になる MP3
    let small = info20().bytes;
    let large = build_mp3(&Mp3Spec {
        tag: TagSpec::info(20),
        audio_frames: 20,
        id3v2: vec![Id3v2Spec {
            body_len: 70_000,
            footer: false,
        }],
        ..Mp3Spec::default()
    })
    .bytes;

    for (label, bytes, cancel_ats) in [("small", &small, vec![1]), ("large", &large, vec![1, 2])] {
        for cancel_at in cancel_ats {
            let (result, sink) = decode_cancelling_at(bytes, cancel_at);

            assert!(
                matches!(result, Err(DecodeError::Sink(SinkError::Cancelled))),
                "{label}: cancel_at = {cancel_at}: {result:?}"
            );
            assert_eq!(
                sink.check_calls, cancel_at,
                "{label}: cancel_at = {cancel_at}"
            );
            assert_eq!(sink.format_calls, 0, "{label}: cancel_at = {cancel_at}");
            assert_eq!(sink.sample_calls, 0, "{label}: cancel_at = {cancel_at}");
        }
    }
}

// ---- expected_length ----

fn present(kind: HeaderKind, frames: u32) -> FrameCountHeader {
    FrameCountHeader::Present(HeaderFrames {
        kind,
        frames,
        samples_per_frame: 1152,
    })
}

#[test]
fn expected_length_compares_only_agreeing_present_headers() {
    // 食い違わない Present は Some(num_frames)
    assert_eq!(
        expected_length(&present(HeaderKind::Info, 20), Some(23040), None, None),
        Some(23040)
    );
    // Xing/Info は遅延とパディングを引く。 VBRI は引かない
    assert_eq!(
        expected_length(
            &present(HeaderKind::Xing, 20),
            Some(22211),
            Some(529),
            Some(300)
        ),
        Some(22211)
    );
    assert_eq!(
        expected_length(
            &present(HeaderKind::Vbri, 20),
            Some(23040),
            Some(529),
            Some(300)
        ),
        Some(23040)
    );
    // 食い違う Present (symphonia の見積もりが入ったとき) は None
    assert_eq!(
        expected_length(&present(HeaderKind::Info, 20), Some(24 * 1152), None, None),
        None
    );
    // num_frames がなければ None
    assert_eq!(
        expected_length(&present(HeaderKind::Info, 20), None, None, None),
        None
    );
    // Absent と Undeterminable は常に None
    assert_eq!(
        expected_length(&FrameCountHeader::Absent, Some(23040), None, None),
        None
    );
    assert_eq!(
        expected_length(&FrameCountHeader::Undeterminable, Some(23040), None, None),
        None
    );
}
