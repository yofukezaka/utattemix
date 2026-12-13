//! Ogg のページの走査の途中のキャンセルのテスト。 検証項目は
//! `docs/superpowers/specs/2026-12-11-f025-ogg-scan-cancel.md` の C1〜C3、C6、C7、C9、C10。
//! 期待値は feature doc と、入力から数えた literal。
//!
//! 走査の確かめの回数は、入力のページの数 N から次のように数える (`scan_ogg_pages_checked` の確かめの位置)。
//! - 最初のページが見つかるまで: 探索の読み取りごとに 1 回、`OggS` の候補ごとに 1 回
//! - 最初のページの後: ページごとの読み取りの前に N - 1 回、全ストリームが終わった後の 4 バイトの読み取りの前に 1 回

// feature doc の表の値 (例: 0.999969482421875) をそのまま literal で書く
#![allow(clippy::excessive_precision)]

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use symphonia::core::formats::FormatId;
use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::{FORMAT_ID_FLAC, FORMAT_ID_OGG};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::decode::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, ReadSeek};
use crate::error::{DecodeError, LoadError, SinkError};
use crate::fs_ops::{FileOps, RealFileOps};
use crate::load::{LoadEnv, LoadOutcome, LoadRequest, load_source};
use crate::ogg_scan::{OggVerdict, scan_ogg_pages};
use crate::pins::PcmPins;
use crate::progress::{Flow, LoadObserver, Stage};
use crate::test_flac::{FlacSpec, build_flac};
use crate::test_ogg::{
    BOS, EOS, bad_version_candidates, bytes_without_capture_pattern, concat, max_len_page,
    ogg_flac_id_packet, ogg_page, ogg_page_with_body, small_page,
};
use crate::test_support::TempDir;
use crate::test_wav::{fmt_plain, le_i16, wav};

// ---- 入力 ----

/// symphonia が Ogg FLAC の識別ヘッダーとして認識するページ (BOS) と、音声のパケットの印 (先頭の 0xFF) を持つ
/// 小さなページで始まり、小さなページが 2 つ続く 4 ページの Ogg (最後が EOS)。 probe はコンテナを Ogg と判定する。
/// 走査は 6 回確かめる (最初のページまで 2 回、ページの読み取りの前に 3 回、終わりの 4 バイトの前に 1 回)。
fn probe_ogg_stream() -> Vec<u8> {
    let mut pages = ogg_flac_header_pages();
    pages.push(ogg_page_with_body(0, 1, 2, b"x"));
    pages.push(ogg_page_with_body(EOS, 1, 3, b"x"));
    concat(&pages)
}

/// Ogg FLAC の識別ヘッダーのページ (sequence 0) と、音声のパケットの印の小さなページ (sequence 1)。
fn ogg_flac_header_pages() -> Vec<Vec<u8>> {
    let built = build_flac(&f1_spec(), &[]);
    vec![
        ogg_page(BOS, 1, 0, 0, &[51], &ogg_flac_id_packet(&built)),
        ogg_page_with_body(0, 1, 1, &[0xFF, 0xF8, 0x00, 0x00]),
    ]
}

/// モノラル、ブロック長 16、4 フレーム、ヘッダーの総サンプル数 64 の FLAC の指定。
fn f1_spec() -> FlacSpec {
    FlacSpec {
        channels: 1,
        block_size: 16,
        frames: 4,
        total_samples_in_header: 64,
    }
}

/// 65,536 バイトより長く、probe が失敗する Ogg (ページの本体を symphonia が認識しない)。
/// 4 ページ (BOS の小さなページ、最大の長さのページ 2 つ、EOS の小さなページ)。 走査は 6 回確かめる。
fn probe_failed_stream() -> Vec<u8> {
    concat(&[
        small_page(BOS, 1, 0),
        max_len_page(0, 1, 1, 0x11),
        max_len_page(0, 1, 2, 0x22),
        small_page(EOS, 1, 3),
    ])
}

/// 先頭に `OggS` を含まない 70,000 バイトを置いた `probe_ogg_stream`。 probe は先頭の余分なバイトを読み飛ばして
/// Ogg と判定する。 最初のページが見つかるまでに 3 回確かめ (探索の読み取り 2 回と候補 1 回)、走査は合わせて 7 回確かめる。
fn leading_bytes_then_probe_ogg() -> Vec<u8> {
    let mut bytes = bytes_without_capture_pattern(70_000);
    bytes.extend(probe_ogg_stream());
    bytes
}

/// ページにならない `OggS` の候補を 20 個置いた `probe_ogg_stream`。 probe は version の不正で失敗する。
/// 最初のページが見つかるまでに 22 回確かめ (探索の読み取り 1 回と候補 21 回)、走査は合わせて 26 回確かめる。
fn bad_candidates_then_probe_ogg() -> Vec<u8> {
    let mut bytes = bad_version_candidates(20);
    bytes.extend(probe_ogg_stream());
    bytes
}

/// symphonia の probe が判定したコンテナ。 失敗なら `None`。
fn probed_format(bytes: &[u8]) -> Option<FormatId> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .ok()
        .map(|format| format.format_info().format)
}

// ---- デコーダー単体 ----

/// `cancel_at` 回目 (1 始まり) の `check_cancel` で `Err(SinkError::Cancelled)` を返し、呼び出しを数える受け手。
#[derive(Default)]
struct CountingSink {
    cancel_at: Option<usize>,
    check_calls: usize,
    format_calls: usize,
    sample_calls: usize,
    samples: Vec<f32>,
}

impl DecodeSink for CountingSink {
    fn format(&mut self, _f: AudioFormat) -> Result<(), SinkError> {
        self.format_calls += 1;
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.sample_calls += 1;
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }

    fn check_cancel(&mut self) -> Result<(), SinkError> {
        self.check_calls += 1;
        if self.cancel_at == Some(self.check_calls) {
            return Err(SinkError::Cancelled);
        }
        Ok(())
    }
}

fn decode(
    reader: &mut dyn ReadSeek,
    len: u64,
    cancel_at: Option<usize>,
) -> (Result<AudioFormat, DecodeError>, CountingSink) {
    let mut sink = CountingSink {
        cancel_at,
        ..CountingSink::default()
    };
    let result = DefaultDecoder.decode(reader, len, &mut sink);
    (result, sink)
}

fn decode_bytes(
    bytes: &[u8],
    cancel_at: Option<usize>,
) -> (Result<AudioFormat, DecodeError>, CountingSink) {
    decode(
        &mut Cursor::new(bytes.to_vec()),
        bytes.len() as u64,
        cancel_at,
    )
}

fn is_cancelled(result: &Result<AudioFormat, DecodeError>) -> bool {
    matches!(result, Err(DecodeError::Sink(SinkError::Cancelled)))
}

/// 走査の `total_checks` 回の確かめのどれでキャンセルしても `DecodeError::Sink(SinkError::Cancelled)` になり、
/// `format` と `samples` を呼ばないこと、確かめの後ろ (`total_checks + 1` 回目) でキャンセルする受け手では
/// 走査の確かめではキャンセルにならず、キャンセルしない受け手と同じ結果 (`without_cancel`) になることを確かめる。
fn assert_every_scan_check_cancels(bytes: &[u8], total_checks: usize, without_cancel: &str) {
    let (result, sink) = decode_bytes(bytes, None);
    assert_eq!(
        format!("{:?}", result.expect_err("読み込めない入力")),
        without_cancel
    );
    assert_eq!(sink.check_calls, total_checks);
    assert_eq!(sink.format_calls, 0);

    for n in 1..=total_checks {
        let (result, sink) = decode_bytes(bytes, Some(n));
        assert!(is_cancelled(&result), "n = {n}: {result:?}");
        assert_eq!(sink.check_calls, n, "n = {n}: n 回目の後は確かめない");
        assert_eq!(sink.format_calls, 0, "n = {n}");
        assert_eq!(sink.sample_calls, 0, "n = {n}");
    }

    // 境界の反対側: 走査の確かめの回数より後でキャンセルする受け手は、走査ではキャンセルにならない
    let (result, sink) = decode_bytes(bytes, Some(total_checks + 1));
    assert_eq!(
        format!("{:?}", result.expect_err("読み込めない入力")),
        without_cancel
    );
    assert_eq!(sink.check_calls, total_checks);
}

#[test]
fn c1_cancelling_at_any_scan_check_of_a_probed_ogg_stops_the_decoder() {
    let bytes = probe_ogg_stream();
    assert_eq!(probed_format(&bytes), Some(FORMAT_ID_OGG));

    assert_every_scan_check_cancels(&bytes, 6, "Unsupported");
}

#[test]
fn c2_cancelling_at_any_scan_check_after_a_failed_probe_stops_the_decoder() {
    let bytes = probe_failed_stream();
    assert!(bytes.len() > 65_536, "{}", bytes.len());
    assert_eq!(probed_format(&bytes), None);

    assert_every_scan_check_cancels(&bytes, 6, "Unsupported");
}

#[test]
fn c3_cancelling_before_the_first_page_is_found_after_leading_bytes_with_a_probed_ogg() {
    let bytes = leading_bytes_then_probe_ogg();
    assert_eq!(probed_format(&bytes), Some(FORMAT_ID_OGG));

    // 1〜3 回目が最初のページが見つかる前の確かめ (探索の読み取り 2 回と候補 1 回)
    assert_every_scan_check_cancels(&bytes, 7, "Unsupported");
}

#[test]
fn c3_cancelling_before_the_first_page_is_found_among_bad_candidates_after_a_failed_probe() {
    let bytes = bad_candidates_then_probe_ogg();
    assert_eq!(probed_format(&bytes), None);

    // 1〜22 回目が最初のページが見つかる前の確かめ (探索の読み取り 1 回と、不正な候補 20 個と本物の候補 1 つ)
    assert_every_scan_check_cancels(&bytes, 26, "Corrupt");
}

// ---- 読み込み ----

/// `Stage::Decode` の通知を記録し、`cancel_on_decode_call` 回目 (1 始まり) の通知で `Flow::Cancel` を返す通知。
/// 1 回目は読み込みがデコーダーを呼ぶ前に通知する割合 0 で、走査の n 回目の確かめは n + 1 回目の通知になる。
struct DecodeRecorder {
    decode_fractions: Mutex<Vec<f64>>,
    cancel_on_decode_call: Option<usize>,
}

impl DecodeRecorder {
    /// 走査の `n` 回目の確かめでキャンセルする。
    fn cancel_at_scan_check(n: usize) -> DecodeRecorder {
        DecodeRecorder::cancel_on_decode_call(n + 1)
    }

    fn cancel_on_decode_call(call: usize) -> DecodeRecorder {
        DecodeRecorder {
            decode_fractions: Mutex::new(Vec::new()),
            cancel_on_decode_call: Some(call),
        }
    }

    fn never_cancel() -> DecodeRecorder {
        DecodeRecorder {
            decode_fractions: Mutex::new(Vec::new()),
            cancel_on_decode_call: None,
        }
    }

    fn decode_fractions(&self) -> Vec<f64> {
        self.decode_fractions.lock().unwrap().clone()
    }
}

impl LoadObserver for DecodeRecorder {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage != Stage::Decode {
            return Flow::Continue;
        }
        let mut fractions = self.decode_fractions.lock().unwrap();
        fractions.push(fraction);
        if Some(fractions.len()) == self.cancel_on_decode_call {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

/// 元ファイルを置く `src` と、キャッシュフォルダ `cache` (最初は存在しない) を持つ一時フォルダ。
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

    fn pcm_dir(&self) -> PathBuf {
        self.tmp.path().join("cache").join("pcm")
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
        let Ok(entries) = std::fs::read_dir(self.pcm_dir()) else {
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

fn decode_failed(file_name: &str) -> LoadError {
    LoadError::DecodeFailed {
        file_name: file_name.to_string(),
    }
}

/// 走査の `scan_check` 回目の確かめでキャンセルする通知で読み込むと、`LoadOutcome::Cancelled` で終わり、
/// `sink.format` を呼ばず (`pcm` フォルダを作らず)、`.pcm` と `.pcm.tmp` を残さないことを確かめる。
fn assert_load_cancelled_in_scan(label: &str, bytes: &[u8], scan_check: usize) {
    let scene = Scene::new(label);
    let path = scene.write("scan.ogg", bytes);
    let observer = DecodeRecorder::cancel_at_scan_check(scan_check);

    let result = load_source(&scene.request(&path), &default_env(), &observer);

    assert!(
        matches!(result, Ok(LoadOutcome::Cancelled)),
        "{label}: scan_check = {scan_check}: {result:?}"
    );
    // 読み込みの始まりの割合 0 と、走査の確かめごとの割合 0 の通知がちょうど scan_check 回
    assert_eq!(
        observer.decode_fractions(),
        vec![0.0; scan_check + 1],
        "{label}: scan_check = {scan_check}"
    );
    assert!(
        !scene.pcm_dir().exists(),
        "{label}: format を呼んでいない (pcm フォルダを作っていない)"
    );
    assert_eq!(scene.leftover_cache_files(), Vec::<String>::new());
}

/// 走査の確かめの回数 `total_checks` より後でキャンセルする通知で読み込むと、走査ではキャンセルにならず、
/// 走査の結果のとおり `DecodeFailed` で終わる。
fn assert_load_not_cancelled_after_scan(label: &str, bytes: &[u8], total_checks: usize) {
    let scene = Scene::new(label);
    let path = scene.write("scan.ogg", bytes);
    let observer = DecodeRecorder::cancel_at_scan_check(total_checks + 1);

    let result = load_source(&scene.request(&path), &default_env(), &observer);

    assert_eq!(
        result.err(),
        Some(decode_failed("scan.ogg")),
        "{label}: 走査の確かめではキャンセルにならない"
    );
    assert_eq!(observer.decode_fractions(), vec![0.0; total_checks + 1]);
    assert_eq!(scene.leftover_cache_files(), Vec::<String>::new());
}

#[test]
fn c1_load_cancelled_in_the_scan_of_a_probed_ogg_leaves_no_files() {
    let bytes = probe_ogg_stream();
    assert_eq!(probed_format(&bytes), Some(FORMAT_ID_OGG));

    // 走査の 2 回目 (最初のページの候補)、4 回目 (ページの読み取りの途中)、6 回目 (終わりの 4 バイトの前)
    for scan_check in [2, 4, 6] {
        assert_load_cancelled_in_scan("c1-cancel", &bytes, scan_check);
    }
    assert_load_not_cancelled_after_scan("c1-after", &bytes, 6);
}

#[test]
fn c2_load_cancelled_in_the_scan_after_a_failed_probe_leaves_no_files() {
    let bytes = probe_failed_stream();
    assert_eq!(probed_format(&bytes), None);

    for scan_check in [2, 4, 6] {
        assert_load_cancelled_in_scan("c2-cancel", &bytes, scan_check);
    }
    assert_load_not_cancelled_after_scan("c2-after", &bytes, 6);
}

#[test]
fn c3_load_cancelled_before_the_first_page_is_found_leaves_no_files() {
    // 先頭の余分なバイトの後に最初のページがあり、probe は Ogg と判定する。 最初のページが見つかる前の確かめは 1〜3 回目
    let leading = leading_bytes_then_probe_ogg();
    assert_eq!(probed_format(&leading), Some(FORMAT_ID_OGG));
    for scan_check in [1, 2, 3] {
        assert_load_cancelled_in_scan("c3-leading", &leading, scan_check);
    }
    assert_load_not_cancelled_after_scan("c3-leading-after", &leading, 7);

    // ページにならない候補の後に最初のページがあり、probe は失敗する。 最初のページが見つかる前の確かめは 1〜22 回目
    let candidates = bad_candidates_then_probe_ogg();
    assert_eq!(probed_format(&candidates), None);
    for scan_check in [1, 11, 22] {
        assert_load_cancelled_in_scan("c3-candidates", &candidates, scan_check);
    }
    assert_load_not_cancelled_after_scan("c3-candidates-after", &candidates, 26);
}

// ---- 進捗 (C6) ----

/// 走査の確かめ 2 回、形式、サンプル、確かめ、サンプルの順に受け手を呼ぶ偽のデコーダー。
/// サンプルの `bytes_read` は 1 回目が元ファイルの長さの半分、2 回目が元ファイルの長さ。
struct ScriptedDecoder;

impl Decoder for ScriptedDecoder {
    fn decode(
        &self,
        _src: &mut dyn ReadSeek,
        len: u64,
        sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError> {
        let format = AudioFormat {
            sample_rate: 44100,
            channels: 1,
        };
        sink.check_cancel()?;
        sink.check_cancel()?;
        sink.format(format)?;
        sink.samples(&[0.0, 0.5], len / 2)?;
        sink.check_cancel()?;
        sink.samples(&[-1.0, 0.25], len)?;
        Ok(format)
    }
}

fn scripted_env() -> LoadEnv {
    LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(ScriptedDecoder),
        pins: Arc::new(PcmPins::new()),
    }
}

#[test]
fn c6_check_cancel_notifies_the_last_decode_fraction_and_progress_never_decreases() {
    let scene = Scene::new("c6-progress");
    // 元ファイルは 100 バイト。 サンプルの通知は 50 ÷ 100 = 0.5 と 100 ÷ 100 = 1.0
    let path = scene.write("scripted.bin", &[0x41; 100]);
    let observer = DecodeRecorder::never_cancel();

    let result = load_source(&scene.request(&path), &scripted_env(), &observer);

    assert!(
        matches!(result, Ok(LoadOutcome::Loaded { .. })),
        "{result:?}"
    );
    // 読み込みの始まり 0、走査の確かめ 2 回 (0、0)、サンプル 0.5、確かめ (直前の 0.5)、サンプル 1.0、完了 1.0
    assert_eq!(
        observer.decode_fractions(),
        vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0]
    );
}

#[test]
fn c6_check_cancel_after_the_samples_started_cancels_and_removes_the_temp_file() {
    let scene = Scene::new("c6-cancel-after-samples");
    let path = scene.write("scripted.bin", &[0x41; 100]);
    // 5 回目の通知 (読み込みの始まり、確かめ 2 回、サンプル 1 回の次) が、サンプルの後の確かめ
    let observer = DecodeRecorder::cancel_on_decode_call(5);

    let result = load_source(&scene.request(&path), &scripted_env(), &observer);

    assert!(matches!(result, Ok(LoadOutcome::Cancelled)), "{result:?}");
    assert_eq!(observer.decode_fractions(), vec![0.0, 0.0, 0.0, 0.5, 0.5]);
    // 一時ファイルは `format` で作られている。 キャンセルで消える
    assert!(scene.pcm_dir().exists());
    assert_eq!(scene.leftover_cache_files(), Vec::<String>::new());
}

#[test]
fn c6_cancelling_at_the_first_scan_check_notifies_zero_and_leaves_no_pcm_folder() {
    let scene = Scene::new("c6-cancel-first-check");
    let path = scene.write("scripted.bin", &[0x41; 100]);
    // 2 回目の通知 (読み込みの始まりの次) が、走査の 1 回目の確かめ
    let observer = DecodeRecorder::cancel_on_decode_call(2);

    let result = load_source(&scene.request(&path), &scripted_env(), &observer);

    assert!(matches!(result, Ok(LoadOutcome::Cancelled)), "{result:?}");
    assert_eq!(observer.decode_fractions(), vec![0.0, 0.0]);
    assert!(!scene.pcm_dir().exists());
}

// ---- 既定の実装 (C7) と、走査をしない経路 (C9) ----

/// `check_cancel` を実装しない受け手。
#[derive(Default)]
struct PlainSink {
    format_calls: usize,
    samples: Vec<f32>,
}

impl DecodeSink for PlainSink {
    fn format(&mut self, _f: AudioFormat) -> Result<(), SinkError> {
        self.format_calls += 1;
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

#[test]
fn c7_a_sink_without_check_cancel_never_cancels_an_ogg_scan() {
    // 既定の `check_cancel` は常に `Ok(())`
    assert_eq!(PlainSink::default().check_cancel(), Ok(()));
    // 走査は何度確かめても止まらず、`Unsupported` で終わる (f011 の W2 と同じ結果)。 `format` と `samples` は呼ばない
    for bytes in [probe_ogg_stream(), probe_failed_stream()] {
        let mut sink = PlainSink::default();
        let result = DefaultDecoder.decode(
            &mut Cursor::new(bytes.clone()),
            bytes.len() as u64,
            &mut sink,
        );
        assert!(
            matches!(result, Err(DecodeError::Unsupported)),
            "{result:?}"
        );
        assert_eq!(sink.format_calls, 0);
        assert!(sink.samples.is_empty());
    }
}

#[test]
fn c9_wav_does_not_call_check_cancel() {
    let bytes = wav(
        fmt_plain(1, 1, 44100, 16),
        le_i16(&[0, 16384, -32768, 32767]),
    );

    let (result, sink) = decode_bytes(&bytes, Some(1));

    assert_eq!(
        result.expect("読み込める"),
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
    assert_eq!(sink.check_calls, 0);
    assert_eq!(sink.samples, [0.0, 0.5, -1.0, 0.999969482421875]);
}

#[test]
fn c9_flac_does_not_call_check_cancel() {
    let bytes = build_flac(&f1_spec(), &[]).bytes;
    assert_eq!(probed_format(&bytes), Some(FORMAT_ID_FLAC));

    let (result, sink) = decode_bytes(&bytes, Some(1));

    assert_eq!(
        result.expect("読み込める"),
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
    assert_eq!(sink.check_calls, 0);
    assert_eq!(sink.samples.len(), 64);
    assert_eq!(sink.samples[0], -0.5);
    assert_eq!(sink.samples[63], 0.484375);
}

#[test]
fn c9_flac_with_an_ogg_page_in_its_padding_does_not_call_check_cancel() {
    // f011 の W5: BOS も EOS もない、CRC の合う完全なページを FLAC のパディングに置いた入力。 走査にかければ壊れていると判定される
    let padding = ogg_page_with_body(0, 9, 3, b"x");
    let bytes = build_flac(&f1_spec(), &padding).bytes;
    assert_eq!(probed_format(&bytes), Some(FORMAT_ID_FLAC));
    assert_eq!(
        scan_ogg_pages(&mut Cursor::new(bytes.clone())).expect("読み取りは失敗しない"),
        OggVerdict::Corrupt
    );

    let (result, sink) = decode_bytes(&bytes, Some(1));

    assert_eq!(
        result.expect("FLAC として読める"),
        AudioFormat {
            sample_rate: 44100,
            channels: 1
        }
    );
    assert_eq!(sink.check_calls, 0);
    assert_eq!(sink.samples.len(), 64);
}

// ---- 読み取りのエラーとキャンセル (C10) ----

/// 位置 `fail_from` 以上 `fail_to` 未満から読もうとするとエラーを返す読み手 (その手前と先は読める)。
/// `armed` が偽の間はそのまま読める。 位置 0 への seek で `armed` が真になる
/// (読み込みは、ハッシュの計算の後、デコーダーを呼ぶ前に位置 0 へ戻す)。
/// probe がファイルの終わりの近くのページを読んでも、エラーの区間に当たらないようにする。
struct ReadErrorFrom {
    inner: Cursor<Vec<u8>>,
    fail_from: u64,
    fail_to: u64,
    armed: bool,
}

impl Read for ReadErrorFrom {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.armed {
            return self.inner.read(buf);
        }
        let position = self.inner.position();
        if (self.fail_from..self.fail_to).contains(&position) {
            return Err(io::Error::from(io::ErrorKind::Other));
        }
        // エラーの区間の手前で読みを区切る
        let limit = if position < self.fail_from {
            usize::try_from(self.fail_from - position).unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
        let len = buf.len().min(limit);
        self.inner.read(&mut buf[..len])
    }
}

impl Seek for ReadErrorFrom {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if pos == SeekFrom::Start(0) {
            self.armed = true;
        }
        self.inner.seek(pos)
    }
}

/// 元ファイルを `ReadErrorFrom` で開くファイル操作 (ほかの操作は実際のファイルシステム)。
struct ReadErrorFs;

impl FileOps for ReadErrorFs {
    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek + Send>> {
        Ok(Box::new(ReadErrorFrom {
            inner: Cursor::new(std::fs::read(path)?),
            fail_from: ERROR_FROM,
            fail_to: ERROR_TO,
            armed: false,
        }))
    }
}

/// probe が Ogg と判定する Ogg で、3 つ目から 5 つ目のページが約 60,000 バイトある 6 ページ (最後が EOS)。
/// ページは先頭から 0〜79、79〜111、111〜60,298、60,298〜120,485、120,485〜180,672、180,672〜180,701 バイト目。
/// 走査は、最初のページまでに 2 回、続くページの読み取りの前に 3 回の合わせて 5 回確かめ、5 回目の確かめの後に 4 つ目の
/// ページ (60,298〜120,485 バイト目) を読む。 80,000〜100,000 バイト目を読めなくすると、そのページの読み取りの途中で
/// エラーになる (6 回目の確かめには届かない)。
fn probe_ogg_with_big_pages() -> Vec<u8> {
    let big_body = vec![0x5A; 235 * 255];
    let mut pages = ogg_flac_header_pages();
    pages.push(ogg_page(0, 1, 2, 0, &[255; 235], &big_body));
    pages.push(ogg_page(0, 1, 3, 0, &[255; 235], &big_body));
    pages.push(ogg_page(0, 1, 4, 0, &[255; 235], &big_body));
    pages.push(ogg_page_with_body(EOS, 1, 5, b"x"));
    let bytes = concat(&pages);
    assert_eq!(bytes.len(), 180_701);
    bytes
}

/// 読めなくする区間 [80,000, 100,000)。
const ERROR_FROM: u64 = 80_000;
const ERROR_TO: u64 = 100_000;

fn decode_with_read_error(
    bytes: &[u8],
    cancel_at: Option<usize>,
) -> (Result<AudioFormat, DecodeError>, CountingSink) {
    let mut reader = ReadErrorFrom {
        inner: Cursor::new(bytes.to_vec()),
        fail_from: ERROR_FROM,
        fail_to: ERROR_TO,
        armed: true,
    };
    decode(&mut reader, bytes.len() as u64, cancel_at)
}

#[test]
fn c10_the_read_error_before_the_cancelling_check_is_io() {
    let bytes = probe_ogg_with_big_pages();
    assert_eq!(probed_format(&bytes), Some(FORMAT_ID_OGG));

    // 6 回目の確かめでキャンセルする受け手でも、エラーの読み取りは 5 回目の確かめの後にあり、6 回目の確かめに届かない
    let (result, sink) = decode_with_read_error(&bytes, Some(6));

    assert!(matches!(result, Err(DecodeError::Io(_))), "{result:?}");
    assert_eq!(sink.check_calls, 5);
    assert_eq!(sink.format_calls, 0);
}

#[test]
fn c10_the_cancelling_check_before_the_read_error_is_cancelled() {
    let bytes = probe_ogg_with_big_pages();

    // 5 回目の確かめがエラーの読み取りより前にある
    let (result, sink) = decode_with_read_error(&bytes, Some(5));

    assert!(is_cancelled(&result), "{result:?}");
    assert_eq!(sink.check_calls, 5);
    assert_eq!(sink.format_calls, 0);
}

#[test]
fn c10_load_with_a_read_error_before_the_cancelling_check_is_decode_failed() {
    let scene = Scene::new("c10-io");
    let bytes = probe_ogg_with_big_pages();
    let path = scene.write("scan.ogg", &bytes);
    let env = LoadEnv {
        fs: Arc::new(ReadErrorFs),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    };
    // 走査の 6 回目の確かめでキャンセルする通知。 6 回目の確かめには届かない
    let observer = DecodeRecorder::cancel_at_scan_check(6);

    let result = load_source(&scene.request(&path), &env, &observer);

    assert_eq!(result.err(), Some(decode_failed("scan.ogg")));
    // 読み込みの始まりの割合 0 と、走査の 5 回の確かめ
    assert_eq!(observer.decode_fractions(), vec![0.0; 6]);
    assert!(!scene.pcm_dir().exists());
    assert_eq!(scene.leftover_cache_files(), Vec::<String>::new());
}

#[test]
fn c10_load_with_the_cancelling_check_before_the_read_error_is_cancelled() {
    let scene = Scene::new("c10-cancelled");
    let bytes = probe_ogg_with_big_pages();
    let path = scene.write("scan.ogg", &bytes);
    let env = LoadEnv {
        fs: Arc::new(ReadErrorFs),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    };
    let observer = DecodeRecorder::cancel_at_scan_check(5);

    let result = load_source(&scene.request(&path), &env, &observer);

    assert!(matches!(result, Ok(LoadOutcome::Cancelled)), "{result:?}");
    assert_eq!(observer.decode_fractions(), vec![0.0; 6]);
    assert!(!scene.pcm_dir().exists());
    assert_eq!(scene.leftover_cache_files(), Vec::<String>::new());
}
