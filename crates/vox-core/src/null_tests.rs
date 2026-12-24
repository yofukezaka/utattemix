//! ヌルテスト (feature doc f018 の N1〜N6)。 WAV ファイルを読み込んでから、偽のデバイスのコールバックを呼んで
//! 出力を集め、元のサンプルとビット単位で一致するかを確かめる。 原則 2「編集していない部分は、元の音と
//! ビット単位で同一に再生される」を、ファイルの読み込みからエンジンの出力まで通して確かめる (書き出しは Phase 3)。
//!
//! 比較はすべて `to_bits()` で行う。 `-0.0` と `0.0`、非正規化数の違いを見逃さないため。
//! 信号は 48000 Hz、4097 フレーム。 偽のデバイスの既定のレートは 44100 Hz だが、出力のレートは既定の
//! 「ボーカル音源に合わせる」で 48000 Hz になり、リサンプルは入らない (読み込みの後に確かめる)。
// 期待値はサンプルの値を正確に書いた小数 (変換規則の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::path::Path;
use std::sync::Arc;

use vox_engine::{DeviceInfo, FakeOutput, fake_device};
use vox_testkit::{noise, wav_f32, wav_pcm16, wav_pcm24};

use crate::segment_planner::range_of;
use crate::test_support::{CountingDecoder, TempDir, config, example_analysis, load_and_wait};
use crate::{Command, FrameOffset, Seconds, Session, SessionEvent, TrackId, TrackRole};

const RATE: u32 = 48000;
const FRAMES: usize = 4097;

// ---- 信号 ----

/// 4097 フレームのモノラルの f32。 乱数波形の要所を、符号つきのゼロ・非正規化数・最大値・最小値に置き換える。
fn mono_f32() -> Vec<f32> {
    let mut samples = noise(1, 0.5, FRAMES);
    for (index, value) in [
        (0, -0.0),
        (1, f32::from_bits(1)),
        (2, -f32::from_bits(1)),
        (3, f32::MIN_POSITIVE / 2.0),
        (2048, 1.0),
        (4095, -1.0),
        (4096, -0.0),
    ] {
        samples[index] = value;
    }
    samples
}

/// 4097 フレームのステレオの f32 の右 (`mono_f32` が左)。
fn right_f32() -> Vec<f32> {
    let mut samples = noise(2, 0.5, FRAMES);
    samples[0] = 1.0;
    samples[4096] = f32::from_bits(1);
    samples
}

fn interleave<T: Copy>(left: &[T], right: &[T]) -> Vec<T> {
    left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect()
}

/// `table` を `shift` つずらして繰り返した 4097 個。
fn cycled<T: Copy>(table: &[T; 6], shift: usize) -> Vec<T> {
    (0..FRAMES).map(|i| table[(i + shift) % 6]).collect()
}

const PCM16: [i16; 6] = [-32768, -1, 0, 1, 32767, 16384];
/// `PCM16` を読み込んだ結果 (変換規則 `÷ 32768`)。
const PCM16_EXPECTED: [f32; 6] = [
    -1.0,
    -0.000030517578125,
    0.0,
    0.000030517578125,
    0.999969482421875,
    0.5,
];
const PCM24: [i32; 6] = [-8388608, -1, 0, 1, 8388607, 4194304];
/// `PCM24` を読み込んだ結果 (変換規則 `÷ 8388608`)。
const PCM24_EXPECTED: [f32; 6] = [
    -1.0,
    -1.1920928955078125e-7,
    0.0,
    1.1920928955078125e-7,
    0.99999988079071044921875,
    0.5,
];

// ---- 比較 ----

/// 長さかビットが最初に違うフレームの番号。 一致すれば `None`。
fn first_mismatch(actual: &[f32], expected: &[f32]) -> Option<usize> {
    if actual.len() != expected.len() {
        return Some(actual.len().min(expected.len()));
    }
    actual
        .iter()
        .zip(expected)
        .position(|(a, e)| a.to_bits() != e.to_bits())
}

#[track_caller]
pub(crate) fn assert_bit_identical(actual: &[f32], expected: &[f32], what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}: 長さ");
    if let Some(index) = first_mismatch(actual, expected) {
        panic!(
            "{what}: フレーム {index} がビット単位で違う: {:e} ({:#010x}) != {:e} ({:#010x})",
            actual[index],
            actual[index].to_bits(),
            expected[index],
            expected[index].to_bits(),
        );
    }
}

/// 出力が「何も鳴らしていない」まま通らないように、0 でないサンプルがあることを確かめる。
#[track_caller]
fn assert_not_silent(samples: &[f32], what: &str) {
    assert!(
        samples.iter().any(|s| s.to_bits() & 0x7FFF_FFFF != 0),
        "{what}: 出力がすべて 0"
    );
}

// ---- 治具 ----

/// 出力 (左右に分けたもの)。
pub(crate) struct Output {
    pub(crate) left: Vec<f32>,
    pub(crate) right: Vec<f32>,
}

/// 既定のサンプルレートが 44100 Hz で、44100・48000 Hz に対応する偽のデバイス。 トラックを読む前の出力は
/// 44100 Hz なので、読んだ後に 48000 Hz になっていれば、「ボーカル音源に合わせる」が働いたと分かる。
fn device_defaulting_to_44100() -> DeviceInfo {
    DeviceInfo {
        default_sample_rate: 44100,
        ..fake_device("既定のデバイス", true)
    }
}

/// 偽のデバイスと、読み込んだ 1 本のトラックを持つセッション。 セッションが `TempDir` より先に
/// 捨てられるよう、`TempDir` はテストが先に作って借りる (Windows では、開いているファイルがあると
/// 一時フォルダを消せない)。
pub(crate) struct Loaded {
    pub(crate) session: Session,
    pub(crate) fake: FakeOutput,
    pub(crate) track: TrackId,
    pub(crate) frames: usize,
}

impl Loaded {
    /// `tmp` の下に `name` で WAV を書き (すでにあれば上書きする)、同じ一時フォルダのキャッシュを使う
    /// セッションに歌ってみたボーカルとして読み込む。
    pub(crate) fn start(
        tmp: &TempDir,
        name: &str,
        wav: &[u8],
        frames: usize,
        decoder: Option<Arc<CountingDecoder>>,
    ) -> Loaded {
        let path = tmp.write(name, wav);
        Loaded::load(tmp, &path, frames, decoder)
    }

    fn load(
        tmp: &TempDir,
        path: &Path,
        frames: usize,
        decoder: Option<Arc<CountingDecoder>>,
    ) -> Loaded {
        Loaded::load_with(tmp, path, frames, decoder, false)
    }

    /// `load` と同じ。 `auto_analyze` なら、読み込みの後の自動の解析まで終えた状態にする。
    pub(crate) fn load_with(
        tmp: &TempDir,
        path: &Path,
        frames: usize,
        decoder: Option<Arc<CountingDecoder>>,
        auto_analyze: bool,
    ) -> Loaded {
        let fake = FakeOutput::new(vec![device_defaulting_to_44100()]);
        let mut session_config = config(tmp.cache_dir());
        session_config.output = Arc::new(fake.clone());
        session_config.auto_analyze = auto_analyze;
        if let Some(decoder) = decoder {
            session_config.decoder = decoder;
        }
        let mut session = Session::new(session_config);
        session.wait_audio_idle();
        assert_eq!(session.output_rate(), 44100, "読む前の出力のレート");
        let (_, events) = load_and_wait(&mut session, TrackRole::CoverVocal, path);
        let track = events
            .iter()
            .find_map(|event| match event {
                SessionEvent::TrackAdded(id) => Some(*id),
                _ => None,
            })
            .expect("トラックが加わる");
        let mut loaded = Loaded {
            session,
            fake,
            track,
            frames,
        };
        loaded.pump();
        assert_eq!(loaded.session.output_rate(), RATE, "出力のレート");
        loaded
    }

    /// ワーカーの結果を待つ。
    pub(crate) fn pump(&mut self) {
        self.session.poll();
        self.session.wait_audio_idle();
        self.session.poll();
    }

    /// トラックの開始位置補正を `frames` フレームにして、再生に反映されるのを待つ。
    fn set_offset(&mut self, frames: i64) {
        let applied = self.session.apply(Command::SetOffset {
            track: self.track,
            samples: FrameOffset(frames),
        });
        assert_eq!(applied, frames != 0, "補正 {frames}");
        self.pump();
    }

    /// 先頭へシークして再生し、`buffer` フレームずつコールバックを呼んで、トラックの長さ + 正の補正の
    /// フレーム数だけ集める。
    pub(crate) fn play_from_the_start(&mut self, buffer: usize, offset: i64) -> Output {
        self.pump();
        self.session.seek(Seconds(0.0));
        self.fake.callback(0).expect("ストリームを開いている");
        self.session.play();
        let target = self.frames + usize::try_from(offset.max(0)).unwrap();
        let mut left = Vec::with_capacity(target + buffer);
        let mut right = Vec::with_capacity(target + buffer);
        while left.len() < target {
            let out = self.fake.callback(buffer).expect("ストリームを開いている");
            assert_eq!(out.len(), buffer * 2);
            left.extend(out.iter().step_by(2));
            right.extend(out.iter().skip(1).step_by(2));
        }
        left.truncate(target);
        right.truncate(target);
        Output { left, right }
    }
}

/// 既定のバッファ (100 フレーム) で、補正なしの再生を集める。
fn play(tmp: &TempDir, name: &str, wav: &[u8]) -> Output {
    Loaded::start(tmp, name, wav, FRAMES, None).play_from_the_start(100, 0)
}

// ---- N1: 32-bit float ----

#[test]
fn n1_f32_mono_is_bit_identical() {
    let tmp = TempDir::new("null");
    let source = mono_f32();

    let out = play(&tmp, "mono.wav", &wav_f32(1, RATE, &source));

    assert_bit_identical(&out.left, &source, "左");
    assert_bit_identical(&out.right, &source, "右");
    assert_not_silent(&out.left, "左");
}

#[test]
fn n1_f32_stereo_is_bit_identical() {
    let tmp = TempDir::new("null");
    let (left, right) = (mono_f32(), right_f32());

    let out = play(
        &tmp,
        "stereo.wav",
        &wav_f32(2, RATE, &interleave(&left, &right)),
    );

    assert_bit_identical(&out.left, &left, "左");
    assert_bit_identical(&out.right, &right, "右");
    assert_not_silent(&out.right, "右");
}

// ---- N2: 整数 PCM ----

#[test]
fn n2_pcm16_mono_and_stereo_are_bit_identical() {
    let tmp = TempDir::new("null");
    let expected = cycled(&PCM16_EXPECTED, 0);
    let expected_right = cycled(&PCM16_EXPECTED, 1);

    let mono = play(&tmp, "mono.wav", &wav_pcm16(1, RATE, &cycled(&PCM16, 0)));
    assert_bit_identical(&mono.left, &expected, "モノラルの左");
    assert_bit_identical(&mono.right, &expected, "モノラルの右");

    let stereo = play(
        &tmp,
        "stereo.wav",
        &wav_pcm16(2, RATE, &interleave(&cycled(&PCM16, 0), &cycled(&PCM16, 1))),
    );
    assert_bit_identical(&stereo.left, &expected, "ステレオの左");
    assert_bit_identical(&stereo.right, &expected_right, "ステレオの右");
    assert_not_silent(&stereo.right, "ステレオの右");
}

#[test]
fn n2_pcm24_mono_and_stereo_are_bit_identical() {
    let tmp = TempDir::new("null");
    let expected = cycled(&PCM24_EXPECTED, 0);
    let expected_right = cycled(&PCM24_EXPECTED, 1);

    let mono = play(&tmp, "mono.wav", &wav_pcm24(1, RATE, &cycled(&PCM24, 0)));
    assert_bit_identical(&mono.left, &expected, "モノラルの左");
    assert_bit_identical(&mono.right, &expected, "モノラルの右");

    let stereo = play(
        &tmp,
        "stereo.wav",
        &wav_pcm24(2, RATE, &interleave(&cycled(&PCM24, 0), &cycled(&PCM24, 1))),
    );
    assert_bit_identical(&stereo.left, &expected, "ステレオの左");
    assert_bit_identical(&stereo.right, &expected_right, "ステレオの右");
    assert_not_silent(&stereo.right, "ステレオの右");
}

// ---- N3: 開始位置補正 ----

#[test]
fn n3_offset_shifts_the_output_by_whole_frames() {
    let source = mono_f32();
    for offset in [0_i64, 1, -1, 100, -100] {
        let tmp = TempDir::new("null");
        let mut loaded =
            Loaded::start(&tmp, "offset.wav", &wav_f32(1, RATE, &source), FRAMES, None);
        loaded.set_offset(offset);

        let out = loaded.play_from_the_start(100, offset);

        let shift = offset.unsigned_abs() as usize;
        let (from_source, to_output, count) = if offset >= 0 {
            // 出力 [i + offset] = 元 [i] (i = 0..4097)
            (0, shift, FRAMES)
        } else {
            // 出力 [i] = 元 [i + |offset|] (i = 0..4097 - |offset|)
            (shift, 0, FRAMES - shift)
        };
        for (what, channel) in [("左", &out.left), ("右", &out.right)] {
            assert_bit_identical(
                &channel[to_output..to_output + count],
                &source[from_source..from_source + count],
                &format!("補正 {offset} の{what}"),
            );
            // 元のないフレームは鳴らない (0 でないサンプルは、元の音だけ)
            let silent: Vec<f32> = if offset >= 0 {
                channel[..shift].to_vec()
            } else {
                channel[count..].to_vec()
            };
            assert_eq!(silent.len(), shift, "補正 {offset} の{what}の無音の長さ");
            assert!(
                silent.iter().all(|s| *s == 0.0),
                "補正 {offset} の{what}の無音の区間が鳴っている"
            );
        }
        assert_not_silent(&out.left, "左");
    }
}

// ---- N4: バッファの大きさとキャッシュ ----

#[test]
fn n4_the_buffer_size_does_not_change_the_output() {
    let tmp = TempDir::new("null");
    let source = mono_f32();
    let mut loaded = Loaded::start(&tmp, "buffer.wav", &wav_f32(1, RATE, &source), FRAMES, None);

    let mut first: Option<Vec<f32>> = None;
    for buffer in [1, 64, 100, 4096, 4097, 16384] {
        let out = loaded.play_from_the_start(buffer, 0);

        assert_bit_identical(&out.left, &source, &format!("バッファ {buffer} の左"));
        assert_bit_identical(&out.right, &source, &format!("バッファ {buffer} の右"));
        match &first {
            None => first = Some(out.left),
            Some(first) => {
                assert_bit_identical(&out.left, first, &format!("バッファ {buffer} と 1 の左"));
            }
        }
    }
}

#[test]
fn n4_the_second_load_uses_the_cache_and_is_bit_identical() {
    let source = mono_f32();
    assert_second_load_uses_the_cache(&wav_f32(1, RATE, &source), &source, &source);
}

#[test]
fn n4_the_second_load_of_a_stereo_file_uses_the_cache_and_is_bit_identical() {
    let (left, right) = (mono_f32(), right_f32());
    assert_second_load_uses_the_cache(&wav_f32(2, RATE, &interleave(&left, &right)), &left, &right);
}

/// `wav` を 2 回読み込み、2 回目はデコードせずキャッシュを使い、左右が `left`・`right` とビット一致することを確かめる。
#[track_caller]
fn assert_second_load_uses_the_cache(wav: &[u8], left: &[f32], right: &[f32]) {
    let tmp = TempDir::new("null");
    let path = tmp.write("cache.wav", wav);

    // 1 回目: デコードしてキャッシュを作る
    let first_decoder = CountingDecoder::new();
    let first = {
        let mut loaded = Loaded::load(&tmp, &path, FRAMES, Some(first_decoder.clone()));
        loaded.play_from_the_start(100, 0)
    };
    assert_eq!(first_decoder.count(), 1, "1 回目はデコードする");
    let cache_files = tmp.pcm_files();
    assert_eq!(cache_files.len(), 1, "{cache_files:?}");

    // 2 回目: 同じキャッシュフォルダの別のセッション。 デコードせず、キャッシュを使う
    let second_decoder = CountingDecoder::new();
    let mut loaded = Loaded::load(&tmp, &path, FRAMES, Some(second_decoder.clone()));
    let second = loaded.play_from_the_start(100, 0);

    assert_eq!(second_decoder.count(), 0, "2 回目はデコードしない");
    assert_eq!(
        tmp.pcm_files(),
        cache_files,
        "キャッシュのファイルは増えない"
    );
    assert_bit_identical(&second.left, left, "2 回目の左");
    assert_bit_identical(&second.right, right, "2 回目の右");
    assert_bit_identical(&second.left, &first.left, "1 回目と 2 回目の左");
    assert_bit_identical(&second.right, &first.right, "1 回目と 2 回目の右");
}

// ---- N5: 比較が働くこと ----

#[test]
fn n5_a_volume_change_is_detected() {
    let tmp = TempDir::new("null");
    let source = mono_f32();
    let mut loaded = Loaded::start(&tmp, "volume.wav", &wav_f32(1, RATE, &source), FRAMES, None);

    // 音量 0 dB では一致する
    let unity = loaded.play_from_the_start(100, 0);
    assert_eq!(first_mismatch(&unity.left, &source), None);

    // -0.01 dB (係数は約 0.99885) にすると、ビットが違うフレームができる
    assert!(loaded.session.apply(Command::SetVolume {
        track: loaded.track,
        db: -0.01,
    }));
    let quieter = loaded.play_from_the_start(100, 0);

    assert!(
        first_mismatch(&quieter.left, &source).is_some(),
        "音量を変えても一致のまま"
    );
    assert_ne!(quieter.left[5].to_bits(), source[5].to_bits());
    assert_not_silent(&quieter.left, "音量を変えた左");
}

// ---- V12 (f029): 解析結果は再生に影響しない ----

/// 再生用スナップショットの各トラックの値 (トラックの識別子、入力の版番号、ミキサーの係数、元のフレーム数とレート)。
fn playback_values(session: &Session) -> Vec<(u64, u64, vox_engine::TrackMix, u64, u32)> {
    session
        .playback()
        .snapshot()
        .tracks
        .iter()
        .map(|track| {
            (
                track.track.0,
                track.input_version,
                track.mix,
                track.frames().0,
                track.sample_rate(),
            )
        })
        .collect()
}

#[test]
fn notes_do_not_change_the_playback() {
    // 解析結果の音符の `src` (最大 19200) が収まる長さ (48000 フレーム) の歌ってみたボーカル
    const LONG: usize = 48000;
    let tmp = TempDir::new("null");
    let wav = wav_f32(1, RATE, &noise(1, 0.5, LONG));
    let mut plain = Loaded::start(&tmp, "plain.wav", &wav, LONG, None);
    let mut noted = Loaded::start(&tmp, "noted.wav", &wav, LONG, None);
    let with_analysis = noted
        .session
        .document()
        .with_track_analysis(noted.track, Some(example_analysis()))
        .expect("トラックがある");
    noted.session.reset_for_test(with_analysis);
    // 前提: 音符を持つドキュメントと持たないドキュメント
    assert_eq!(plain.session.document().tracks()[0].analysis, None);
    assert_eq!(
        noted.session.document().tracks()[0].analysis,
        Some(example_analysis())
    );

    // 同じ編集 (音量と開始位置補正) をして、再生が新しい版に追従した後を比べる
    for loaded in [&mut plain, &mut noted] {
        assert!(loaded.session.apply(Command::SetVolume {
            track: loaded.track,
            db: -6.0,
        }));
        loaded.set_offset(100);
    }

    let plain_values = playback_values(&plain.session);
    assert_eq!(plain_values.len(), 1);
    assert_eq!(plain_values[0].1, 2, "読み込みと開始位置補正で 2");
    assert_eq!(playback_values(&noted.session), plain_values);
    let plain_out = plain.play_from_the_start(100, 100);
    let noted_out = noted.play_from_the_start(100, 100);
    assert_bit_identical(&noted_out.left, &plain_out.left, "左");
    assert_bit_identical(&noted_out.right, &plain_out.right, "右");
    assert_not_silent(&noted_out.left, "左");
}

#[test]
fn an_analysis_only_change_keeps_the_playback_input_and_the_output() {
    const LONG: usize = 48000;
    let tmp = TempDir::new("null");
    let source = noise(1, 0.5, LONG);
    let mut loaded = Loaded::start(&tmp, "analysis.wav", &wav_f32(1, RATE, &source), LONG, None);
    let without = (**loaded.session.document()).clone();
    let with = without
        .with_track_analysis(loaded.track, Some(example_analysis()))
        .expect("トラックがある");
    // 前提: 2 つのドキュメントは解析結果だけが違う
    assert_eq!(without.tracks()[0].analysis, None);
    assert_eq!(with.tracks()[0].analysis, Some(example_analysis()));
    let before = playback_values(&loaded.session);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].1, 1, "読み込みで 1");

    // 解析結果なし → あり
    loaded.session.notify_playback_for_test(&without, &with);
    assert_eq!(playback_values(&loaded.session), before, "なし → あり");
    // 解析結果あり → なし
    loaded.session.notify_playback_for_test(&with, &without);
    assert_eq!(playback_values(&loaded.session), before, "あり → なし");

    let out = loaded.play_from_the_start(100, 0);
    assert_bit_identical(&out.left, &source, "左");
    assert_bit_identical(&out.right, &source, "右");
    assert_not_silent(&out.left, "左");
}

// ---- J15 (f032): 解析の結果を反映した後の再生 ----

#[test]
fn j15_playback_after_analysis_is_bit_identical() {
    use vox_testkit::{SynthNote, note_sequence};
    // 2 つの音符を持つ 1 秒の歌声 (解析で音符ができる長さと高さ)
    const LONG: usize = 48000;
    let tmp = TempDir::new("null");
    let source = note_sequence(
        RATE,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    );
    assert_eq!(source.len(), LONG);
    let path = tmp.write("analyzed.wav", &wav_f32(1, RATE, &source));

    // 読み込みの後に、自動の解析の結果が反映された状態
    let mut loaded = Loaded::load_with(&tmp, &path, LONG, None, true);

    let analysis = loaded.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果を反映している");
    assert!(!analysis.phrases.is_empty(), "音符がある");
    assert_eq!(loaded.session.history_len(), 2, "読み込みと解析");
    // 解析の結果は再生用スナップショットの入力に使わない: 入力の版番号は読み込みの 1 のまま
    let values = playback_values(&loaded.session);
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].1, 1, "読み込みで 1");
    let out = loaded.play_from_the_start(100, 0);
    assert_bit_identical(&out.left, &source, "左");
    assert_bit_identical(&out.right, &source, "右");
    assert_not_silent(&out.left, "左");
}

// ---- SM12 (f053): 分割した音符を含むフレーズの再生 ----

#[test]
fn sm12_playback_of_a_split_note_is_bit_identical_to_the_source() {
    use vox_model::SourceFrame;
    use vox_testkit::{SynthNote, note_sequence};
    const LONG: usize = 48000;
    let tmp = TempDir::new("null");
    let source = note_sequence(
        RATE,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    );
    assert_eq!(source.len(), LONG);
    let path = tmp.write("split.wav", &wav_f32(1, RATE, &source));
    let mut loaded = Loaded::load_with(&tmp, &path, LONG, None, true);

    // 解析で見つかった最初の音符を、真ん中で分ける
    let analysis = loaded.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果を反映している");
    let note = analysis.phrases[0].notes()[0].clone();
    let at = SourceFrame((note.src.start.0 + note.src.end.0) / 2);
    assert!(note.src.start < at && at < note.src.end);
    let notes_before: usize = analysis.phrases.iter().map(|p| p.notes().len()).sum();
    assert!(loaded.session.apply(Command::SplitNote {
        track: loaded.track,
        note: note.id,
        at,
        timings: None,
        quantizes: None,
        settled: Vec::new(),
    }));
    let split = loaded.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果がある");
    let notes_split: usize = split.phrases.iter().map(|p| p.notes().len()).sum();
    assert_eq!(notes_split, notes_before + 1, "音符が 1 つ増える");
    assert!(
        split
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .any(|note| note.boundaries_edited)
    );

    // 再解析する: 分割した音符のフレーズは残る
    assert!(loaded.session.start_analysis(loaded.track).is_some());
    crate::test_support::wait_idle(&mut loaded.session);
    let reanalyzed = loaded.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果がある");
    let kept = split
        .phrases
        .iter()
        .find(|phrase| phrase.notes().iter().any(|note| note.boundaries_edited))
        .expect("分割したフレーズ");
    assert!(
        reanalyzed
            .phrases
            .iter()
            .any(|phrase| std::sync::Arc::ptr_eq(phrase, kept)),
        "分割したフレーズは再解析の後も残る"
    );

    // レンダリングは起きず、再生の列は音源の全体を参照する 1 要素
    assert_plays_the_source_without_rendering(&mut loaded, &source);
}

/// レンダリングのジョブが 1 つも始まらず、トラックの再生の列が `0..48000` の `Source` の 1 要素で、再生の出力が
/// `source` とビット単位で同じであること。
#[track_caller]
fn assert_plays_the_source_without_rendering(loaded: &mut Loaded, source: &[f32]) {
    loaded.pump();
    assert_eq!(loaded.session.render_jobs_started_for_test(), 0);
    assert_plays_the_source(loaded, source);
}

/// トラックの再生の列が `0..48000` の `Source` の 1 要素で、再生の出力が `source` とビット単位で同じであること。
/// ジョブの数は見ない。
#[track_caller]
fn assert_plays_the_source(loaded: &mut Loaded, source: &[f32]) {
    use vox_engine::SegmentContent;
    use vox_model::{SourceFrame, SourceRange};

    loaded.pump();
    let track = &loaded.session.playback().snapshot().tracks[0];
    assert_eq!(track.segments.len(), 1, "再生の列の要素の数");
    assert_eq!(
        range_of(&track.segments[0]),
        SourceRange {
            start: SourceFrame(0),
            end: SourceFrame(48000),
        }
    );
    assert!(matches!(
        track.segments[0].content,
        SegmentContent::Source { .. }
    ));

    // 再生の出力は元の音源とビット単位で同じ
    let out = loaded.play_from_the_start(100, 0);
    assert_bit_identical(&out.left, source, "左");
    assert_bit_identical(&out.right, source, "右");
    assert_not_silent(&out.left, "左");
}

#[test]
fn sm12_playback_of_merged_notes_is_the_source_without_rendering() {
    use vox_model::NoteId;
    use vox_testkit::{SynthNote, note_sequence};
    const LONG: usize = 48000;
    let tmp = TempDir::new("null");
    let source = note_sequence(
        RATE,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    );
    let path = tmp.write("merge.wav", &wav_f32(1, RATE, &source));
    let mut loaded = Loaded::load_with(&tmp, &path, LONG, None, true);

    // 中心音高の違う 2 つの音符 (解析の結果をそのまま使うので、手で直した値はない)
    let analysis = loaded.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果を反映している");
    let notes: Vec<_> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter().cloned())
        .collect();
    assert_eq!(notes.len(), 2, "音符が 2 つ");
    assert_ne!(notes[0].center.base, notes[1].center.base);
    assert_eq!(
        notes[0].src.end, notes[1].src.start,
        "2 つの音符は接している"
    );
    let ids: Vec<NoteId> = notes.iter().map(|note| note.id).collect();

    assert!(loaded.session.apply(Command::MergeNotes {
        track: loaded.track,
        notes: ids,
        timings: Vec::new(),
        quantizes: Vec::new(),
        settled: Vec::new(),
    }));
    let merged = loaded.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果がある");
    let merged_notes: Vec<_> = merged
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .collect();
    assert_eq!(merged_notes.len(), 1, "結合して 1 つ");
    assert!(merged_notes[0].boundaries_edited);

    assert_plays_the_source_without_rendering(&mut loaded, &source);
}

// ---- VA2 (f054): 揺れ・ふらつきの倍率を 100% に戻した後の再生 ----

/// 2 つの音符を持つ 1 秒の歌声を自動の解析まで終えて読み込む。 音源と、解析で見つかったすべての音符の識別子を返す。
fn load_analyzed_two_notes(
    tmp: &TempDir,
    name: &str,
) -> (Loaded, Vec<f32>, Vec<vox_model::NoteId>) {
    use vox_testkit::{SynthNote, note_sequence};
    const LONG: usize = 48000;
    let source = note_sequence(
        RATE,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    );
    let path = tmp.write(name, &wav_f32(1, RATE, &source));
    let loaded = Loaded::load_with(tmp, &path, LONG, None, true);
    let ids: Vec<vox_model::NoteId> = loaded.session.document().tracks()[0]
        .analysis
        .as_ref()
        .expect("解析の結果を反映している")
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter().map(|note| note.id))
        .collect();
    assert_eq!(ids.len(), 2, "音符が 2 つ");
    (loaded, source, ids)
}

#[test]
fn va2_scale_back_to_one_plays_the_source_without_rendering() {
    use crate::NoteScaleKind;
    let tmp = TempDir::new("null");
    for (kind, name) in [
        (NoteScaleKind::Modulation, "va2-modulation.wav"),
        (NoteScaleKind::Drift, "va2-drift.wav"),
    ] {
        let (mut loaded, source, ids) = load_analyzed_two_notes(&tmp, name);
        let set_scale = |loaded: &mut Loaded, scale: f64| {
            assert!(
                loaded.session.apply(Command::SetNoteScale {
                    track: loaded.track,
                    kind,
                    notes: ids.clone(),
                    scale,
                }),
                "{kind:?} を {scale} にする"
            );
            loaded.pump();
        };
        // 150% にする: 音を作り直すジョブが出る (ジョブは `apply` の中で出る)。 その基準の値を取り、ジョブの結果が届くまで
        // 待つ (動いているジョブがあると、同じ範囲の新しいジョブは出ないので、100% でジョブが出ても見逃す)
        set_scale(&mut loaded, 1.5);
        let jobs_at_150 = loaded.session.render_jobs_started_for_test();
        assert!(jobs_at_150 >= 1, "{kind:?}: 150% では作り直す");
        let deadline = std::time::Instant::now() + crate::test_support::WAIT_LIMIT;
        while loaded.session.render_results_received_for_test() < jobs_at_150 {
            loaded.session.poll();
            assert!(std::time::Instant::now() < deadline, "ジョブが終わらない");
            std::thread::yield_now();
        }
        // 100% に戻す: ジョブは増えない
        set_scale(&mut loaded, 1.0);
        assert_eq!(
            loaded.session.render_jobs_started_for_test(),
            jobs_at_150,
            "{kind:?}: 100% に戻してもジョブを出さない"
        );
        // 100% に戻した後は、手動編集を持たない
        assert!(
            loaded.session.document().tracks()[0]
                .analysis
                .as_ref()
                .expect("解析の結果がある")
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .all(|note| !note.has_manual_edit()),
            "{kind:?}: 手動編集がない"
        );
        // 100% に戻した後の再生は、音源のまま
        assert_plays_the_source(&mut loaded, &source);
    }
}

#[test]
fn va2_ninety_nine_and_one_hundred_one_percent_render() {
    use crate::NoteScaleKind;
    let tmp = TempDir::new("null");
    for (kind, scale, name) in [
        (NoteScaleKind::Modulation, 0.99, "va2-mod-99.wav"),
        (NoteScaleKind::Modulation, 1.01, "va2-mod-101.wav"),
        (NoteScaleKind::Drift, 0.99, "va2-drift-99.wav"),
        (NoteScaleKind::Drift, 1.01, "va2-drift-101.wav"),
    ] {
        let (mut loaded, _source, ids) = load_analyzed_two_notes(&tmp, name);
        assert_eq!(loaded.session.render_jobs_started_for_test(), 0, "前提");
        assert!(loaded.session.apply(Command::SetNoteScale {
            track: loaded.track,
            kind,
            notes: ids,
            scale,
        }));
        loaded.pump();
        assert!(
            loaded.session.render_jobs_started_for_test() >= 1,
            "{kind:?} {scale}: 作り直す"
        );
    }
}

// ---- CD9 (f055): 描いたカーブを消した後の再生 ----

/// CD9: 描いたカーブを消すと、ほかに編集値がなければ、再生の出力が元の音とビット単位で同じになり、レンダリングのジョブは出ない。
/// 描いたカーブを持つ音符が 0 個のときは、何も変わらない (`apply` は `false`)。 ジョブを出し直さないことを確かめるので、
/// 描いたときのジョブの結果が届くまで待ってから基準を取る (VA2 と同じ。 待たないと、範囲の重なるジョブが出ず、誤って合格する)。
#[test]
fn cd9_clearing_curves_plays_the_source() {
    let tmp = TempDir::new("null");
    let (mut loaded, source, ids) = load_analyzed_two_notes(&tmp, "cd9.wav");
    let track = loaded.track;
    let note = loaded.session.document().tracks()[0]
        .analysis
        .as_ref()
        .expect("解析の結果がある")
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .find(|note| note.id == ids[0])
        .expect("音符がある")
        .clone();
    // 点は、音符の中に収まる、`HOP` (240) の倍数の時刻。 音高は、音符の解析値より 300 セント高い一定の値
    let first = note.src.start.0.div_ceil(240) * 240 + 2400;
    let last = note.src.end.0 / 240 * 240 - 2400;
    assert!(last > first + 4800, "音符が短い: {first}..{last}");
    let points: Vec<_> = (first..=last)
        .step_by(240)
        .map(|frame| {
            (
                vox_model::SourceFrame(frame),
                vox_model::Cents(note.center.base.0 + 300.0),
            )
        })
        .collect();
    let clear = Command::ClearNoteCurves {
        track,
        notes: vec![ids[0]],
    };

    // 描いたカーブを持つ音符が 0 個: 消せない。 ジョブは出ない
    assert!(!loaded.session.apply(clear.clone()), "消すものがない");
    assert_plays_the_source_without_rendering(&mut loaded, &source);

    // 描く: 音を作り直すジョブが出る。 その結果が届くまで待ち、出力が音源と違うことを確かめる
    assert!(loaded.session.apply(Command::DrawNoteCurve {
        track,
        note: ids[0],
        points,
    }));
    loaded.pump();
    assert!(
        loaded.session.render_jobs_started_for_test() >= 1,
        "描くと作り直す"
    );
    let deadline = std::time::Instant::now() + crate::test_support::WAIT_LIMIT;
    while loaded.session.render_results_received_for_test()
        < loaded.session.render_jobs_started_for_test()
    {
        loaded.session.poll();
        assert!(std::time::Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    loaded.pump();
    // 待った後の値を基準にする (待つ間に、結果を受けて出るジョブがあっても、消した後に増えないことを確かめる)
    let jobs_after_drawing = loaded.session.render_jobs_started_for_test();
    let drawn = loaded.play_from_the_start(100, 0);
    assert!(
        first_mismatch(&drawn.left, &source).is_some(),
        "描いた後の出力は、音源と違う"
    );

    // 消す: ジョブは増えず、再生の出力は音源とビット単位で同じ
    assert!(loaded.session.apply(clear.clone()), "描いたカーブを消す");
    loaded.pump();
    assert_eq!(
        loaded.session.render_jobs_started_for_test(),
        jobs_after_drawing,
        "消してもジョブを出さない"
    );
    assert!(
        loaded.session.document().tracks()[0]
            .analysis
            .as_ref()
            .expect("解析の結果がある")
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .all(|note| note.curve_override.is_none() && !note.has_manual_edit()),
        "描いたカーブも手動編集もない"
    );
    assert_plays_the_source(&mut loaded, &source);
    // もう消すものがない
    assert!(!loaded.session.apply(clear), "消すものがない");
}

// ---- P12 (f046): ピッチマークを求めた後の再生 ----

#[test]
fn p12_playback_is_bit_identical_before_and_after_the_pitch_marks_are_found() {
    use vox_testkit::{SynthNote, note_sequence};
    const LONG: usize = 48000;
    let tmp = TempDir::new("null");
    let source = note_sequence(
        RATE,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    );
    let path = tmp.write("pitch-marked.wav", &wav_f32(1, RATE, &source));
    // 自動の解析なし: 解析の前の再生
    let mut loaded = Loaded::load_with(&tmp, &path, LONG, None, false);
    let before = loaded.play_from_the_start(100, 0);
    assert_bit_identical(&before.left, &source, "解析の前の左");
    assert_not_silent(&before.left, "解析の前の左");
    let history_len = loaded.session.history_len();
    let values_before = playback_values(&loaded.session);

    assert!(loaded.session.start_analysis(loaded.track).is_some());
    crate::test_support::wait_idle(&mut loaded.session);

    // 前提: 解析の結果とピッチマークがある
    let track = &loaded.session.document().tracks()[0];
    let frames = track.analysis.as_ref().expect("解析の結果がある").frames;
    assert!(
        loaded
            .session
            .pitch_marks(&track.source, &frames)
            .is_some_and(|(marks, _)| !marks.marks().is_empty())
    );
    assert_eq!(loaded.session.history_len(), history_len + 1);
    // 再生用のスナップショットの入力は変わらない (ピッチマークは再生に使わない)
    assert_eq!(playback_values(&loaded.session), values_before);
    let after = loaded.play_from_the_start(100, 0);
    assert_bit_identical(&after.left, &source, "解析の後の左");
    assert_bit_identical(&after.right, &source, "解析の後の右");
    assert_bit_identical(&after.left, &before.left, "解析の前後の左");
}
