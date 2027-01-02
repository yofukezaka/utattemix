//! f144 (書き出しの音を作る計算) の、範囲を決めて混ぜる処理のテスト (検証項目 M2・M3・M4・M6・M7・M12 の混ぜる段と、
//! 有限でない値のログ)。
//!
//! 書き出しは、`export` が曲全体を作る。 再生の出力は `Loaded::play_from_the_start` (先頭から 100 フレームずつ
//! コールバックを呼んで集めたもの) で、書き出しと同じ 48000 Hz で作る。

use std::ops::Range;
use std::sync::Arc;

use vox_engine::ExportBlock;
use vox_model::{FrameOffset, NoteId, Seconds, TrackId, TrackRole, VocalAnalysis};
use vox_render::{PhraseRenderInput, RenderedSegment, VoiceRenderer};
use vox_testkit::{noise, wav_f32};

use crate::audible::export_tracks;
use crate::export_audio::{ExportContent, ExportMix, frames_in, song_end};
use crate::export_audio_tests::{content_of, push, render};
use crate::null_tests::{Loaded, Output, assert_bit_identical};
use crate::project_tests::Rig as ProjectRig;
use crate::recovery_tests::downgrade_to_v9;
use crate::render_playback_tests::{
    RATE, Rig, TOTAL, analysis_frames_with, equal_manuals, phrases_with, raise,
};
use crate::test_support::{Capture, TempDir, config, load_and_wait, wait_idle};
use crate::timed_playback_tests::{expected_timed, marked, moved, moved_b, show_and_wait};
use crate::{
    Command, CompareTarget, ExistingDest, ExportChannels, ExportFormat, ExportSettings,
    NoteMatchTarget, RateChoice, ReportOutcome, Session,
};

// ---- 治具 ----

/// 範囲の終わりまで作り、左右に分ける。
fn collect(mix: &mut ExportMix) -> Output {
    let mut out = Output {
        left: Vec::new(),
        right: Vec::new(),
    };
    while let Some(block) = mix.next_block().expect("混ぜられる") {
        if let ExportBlock::Audio(audio) = block {
            out.left.extend(audio.iter().step_by(2));
            out.right.extend(audio.iter().skip(1).step_by(2));
        }
    }
    out
}

/// 版の曲の終わり。
fn end_of(session: &Session, rate: u32) -> u64 {
    let tracks = export_tracks(session.committed_document());
    song_end(&tracks, session.registry(), rate)
}

/// 版の、秒の範囲 (`None` は曲全体) のフレームの範囲。
fn range_of(session: &Session, range: Option<(Seconds, Seconds)>, rate: u32) -> Option<Range<u64>> {
    frames_in(range, end_of(session, rate), rate)
}

/// 版の曲全体のフレームの範囲。
#[track_caller]
fn whole_range(session: &Session, rate: u32) -> Range<u64> {
    let range = range_of(session, None, rate);
    assert_ne!(range, None, "曲全体の範囲がある");
    range.unwrap_or_default()
}

/// 写し取った内容の `range` を `rate` で書き出す。
#[track_caller]
fn export_of(content: ExportContent, rate: u32, range: Range<u64>) -> Output {
    let mix = render(content).mix(rate, range);
    assert_eq!(mix.as_ref().err(), None, "混ぜる口を作れる");
    collect(&mut mix.expect("直前で確かめた"))
}

/// 版の曲全体を書き出す。
#[track_caller]
fn export(session: &Session) -> Output {
    export_of(content_of(session), RATE, whole_range(session, RATE))
}

#[track_caller]
fn assert_same_output(actual: &Output, expected: &Output, what: &str) {
    assert_bit_identical(&actual.left, &expected.left, &format!("{what} (左)"));
    assert_bit_identical(&actual.right, &expected.right, &format!("{what} (右)"));
}

/// 左右とも、すべてのサンプルが `left`・`right` で、長さが `len`。
#[track_caller]
fn assert_constant(out: &Output, len: usize, left: f32, right: f32, what: &str) {
    assert_eq!(out.left, vec![left; len], "{what} (左)");
    assert_eq!(out.right, vec![right; len], "{what} (右)");
}

#[track_caller]
fn apply(session: &mut Session, command: Command) {
    assert!(session.apply(command), "コマンドを適用できる");
}

/// 値がすべて `value` で `frames` フレームの、モノラルのトラックを足す。
fn add_constant(
    tmp: &TempDir,
    loaded: &mut Loaded,
    name: &str,
    value: f32,
    frames: usize,
) -> TrackId {
    let path = tmp.write(name, &wav_f32(1, RATE, &vec![value; frames]));
    load_and_wait(&mut loaded.session, TrackRole::CoverVocal, &path);
    let tracks = loaded.session.document().tracks();
    tracks[tracks.len() - 1].id
}

/// 値がすべて `value` で 100 フレームの、モノラルのトラックを読み込んだセッション。
fn constant(tmp: &TempDir, value: f32) -> Loaded {
    Loaded::start(tmp, "a.wav", &wav_f32(1, RATE, &[value; 100]), 100, None)
}

/// 音量 -3 dB、パン 0.5、フェードイン 2000・フェードアウト 3000 フレーム、開始位置補正 `offset` を当てる。
#[track_caller]
fn apply_settings(rig: &mut Rig, offset: i64) {
    let track = rig.loaded.track;
    for command in [
        Command::SetVolume { track, db: -3.0 },
        Command::SetPan { track, pan: 0.5 },
        Command::SetFadeIn {
            track,
            samples: 2_000,
        },
        Command::SetFadeOut {
            track,
            samples: 3_000,
        },
        Command::SetOffset {
            track,
            samples: FrameOffset(offset),
        },
    ] {
        apply(&mut rig.loaded.session, command);
    }
    rig.wait_jobs_finished();
}

// ---- M2 ----

#[test]
fn m2_the_export_matches_the_playback() {
    // 音符 1 を +100 セント、B を 1200 フレーム後ろへ、音符 5 の終わりを 1200 フレーム短く
    let edited = phrases_with(|note| {
        raise(1, 100.0)(moved(&[(3, 1_200, 0), (4, 1_200, 0), (5, 0, -1_200)])(note))
    });
    // 音符 5 は最短の長さ (4800 フレーム) なので縮まない。 長さの編集が効く版は、後ろが空いている音符 6 を延ばす
    let lengthened = phrases_with(moved(&[(6, 0, 1_200)]));
    for (what, phrases, offset, length) in [
        ("設定なし", &edited, None, 48_000),
        ("補正 +700", &edited, Some(700), 48_700),
        ("補正 -700", &edited, Some(-700), 47_300),
        ("長さの編集", &lengthened, None, 48_000),
    ] {
        let tmp = TempDir::new("export-mix");
        let mut rig = marked(&tmp);
        show_and_wait(&mut rig, phrases.clone());
        if let Some(offset) = offset {
            apply_settings(&mut rig, offset);
        }

        let mut played = rig.loaded.play_from_the_start(100, offset.unwrap_or(0));
        let exported = export(&rig.loaded.session);

        assert_eq!(exported.left.len(), length, "{what}: 長さ");
        played.left.truncate(length);
        played.right.truncate(length);
        assert_same_output(&exported, &played, what);
        assert!(
            exported.left.iter().any(|sample| *sample != 0.0),
            "{what}: 前提: 無音でない"
        );
        let common = length.min(rig.samples.len());
        assert!(
            exported.left[..common] != rig.samples[..common],
            "{what}: 前提: 元の音と違う"
        );
    }
}

#[test]
fn m2_the_export_matches_the_playback_at_another_rate() {
    let tmp = TempDir::new("export-mix");
    let mut rig = marked(&tmp);
    show_and_wait(
        &mut rig,
        phrases_with(|note| raise(1, 100.0)(moved_b(1_200)(note))),
    );
    apply_settings(&mut rig, 700);
    rig.loaded
        .session
        .set_sample_rate(RateChoice::Fixed(44_100));
    rig.loaded.session.wait_audio_idle();
    assert_eq!(
        rig.loaded.session.output_rate(),
        44_100,
        "前提: 再生のレート"
    );
    // (48000 + 700) × 44100 ÷ 48000 = 44743.125
    rig.loaded.frames = 44_743;

    let played = rig.loaded.play_from_the_start(100, 0);
    let range = whole_range(&rig.loaded.session, 44_100);
    let exported = export_of(content_of(&rig.loaded.session), 44_100, range);

    assert_eq!(exported.left.len(), 44_743);
    assert_same_output(&exported, &played, "44100 Hz");
    assert!(
        exported.left.iter().any(|sample| *sample != 0.0),
        "前提: 無音でない"
    );
    assert!(exported.left != rig.samples[..44_743], "前提: 元の音と違う");
}

/// 左右の違うステレオの音源を読み込んだ `Rig`。 左は `Rig` のモノラルの音源と同じで、右は左の半分に雑音を足した値。
fn stereo_rig(tmp: &TempDir) -> Rig {
    let (left, marks) = {
        let tmp = TempDir::new("export-mix-mono");
        let rig = Rig::new(&tmp);
        (rig.samples.clone(), rig.marks.clone())
    };
    let interleaved: Vec<f32> = left
        .iter()
        .zip(noise(2, 0.05, TOTAL))
        .flat_map(|(left, noise)| [*left, left * 0.5 + noise])
        .collect();
    let path = tmp.write("stereo.wav", &wav_f32(2, RATE, &interleaved));
    let mut loaded = Loaded::load_with(tmp, &path, TOTAL, None, false);
    let source = loaded.session.document().tracks()[0].source;
    let frames = analysis_frames_with(0.5);
    let analysis = loaded.session.insert_analysis_frames(frames.clone());
    Rig {
        loaded,
        source,
        analysis,
        samples: left,
        marks,
        frames,
        events: Vec::new(),
    }
}

#[test]
fn m2_a_stereo_edited_track_matches_the_playback() {
    let tmp = TempDir::new("export-mix");
    let mut rig = stereo_rig(&tmp);
    rig.insert_marks();
    show_and_wait(
        &mut rig,
        phrases_with(|note| raise(3, 100.0)(moved_b(1_200)(note))),
    );

    let played = rig.loaded.play_from_the_start(100, 0);
    let exported = export(&rig.loaded.session);

    assert_eq!(exported.left.len(), 48_000);
    assert!(exported.left != exported.right, "前提: 左右が違う");
    assert!(exported.left != rig.samples, "前提: 元の音と違う");
    assert_same_output(&exported, &played, "ステレオ");
}

#[test]
fn m2_silent_tracks_only_change_the_sign_of_zero() {
    let tmp = TempDir::new("export-mix");
    let mut rig = marked(&tmp);
    let karaoke = tmp.write("karaoke.wav", &wav_f32(1, RATE, &noise(7, 0.3, 50_000)));
    load_and_wait(&mut rig.loaded.session, TrackRole::Karaoke, &karaoke);
    let karaoke = rig.loaded.session.document().tracks()[1].id;
    apply(
        &mut rig.loaded.session,
        Command::SetMute {
            track: karaoke,
            on: true,
        },
    );
    let track = rig.loaded.track;
    apply(
        &mut rig.loaded.session,
        Command::SetOffset {
            track,
            samples: FrameOffset(700),
        },
    );
    show_and_wait(&mut rig, phrases_with(raise(3, 100.0)));
    // ミュートのトラックが曲の終わりになる
    rig.loaded.frames = 50_000;

    let played = rig.loaded.play_from_the_start(100, 0);
    let exported = export(&rig.loaded.session);

    for (what, actual, expected) in [
        ("左", &exported.left, &played.left),
        ("右", &exported.right, &played.right),
    ] {
        assert_eq!(actual.len(), 50_000, "{what}: 長さ");
        assert_eq!(expected.len(), 50_000, "{what}: 前提: 再生の長さ");
        let different: Vec<usize> = (0..50_000)
            .filter(|&frame| {
                let (a, e) = (actual[frame], expected[frame]);
                !(a.to_bits() == e.to_bits() || (a == 0.0 && e == 0.0))
            })
            .take(5)
            .collect();
        assert_eq!(different, Vec::<usize>::new(), "{what}: 違うフレーム");
        assert!(actual.iter().any(|sample| *sample != 0.0), "{what}: 無音");
    }
}

// ---- M3 ----

#[test]
fn m3_only_audible_tracks_are_mixed() {
    let tmp = TempDir::new("export-mix");
    let mut loaded = constant(&tmp, 0.25);
    let second = add_constant(&tmp, &mut loaded, "b.wav", 0.5, 100);
    let third = add_constant(&tmp, &mut loaded, "c.wav", 0.125, 100);
    let session = &mut loaded.session;

    apply(
        session,
        Command::SetMute {
            track: second,
            on: true,
        },
    );
    assert_constant(&export(session), 100, 0.375, 0.375, "ソロなし");

    apply(
        session,
        Command::SetSolo {
            track: third,
            on: true,
        },
    );
    assert_constant(&export(session), 100, 0.125, 0.125, "3 本目だけソロ");

    apply(
        session,
        Command::SetSolo {
            track: third,
            on: false,
        },
    );
    apply(
        session,
        Command::SetSolo {
            track: second,
            on: true,
        },
    );
    assert_constant(&export(session), 100, 0.0, 0.0, "ソロでミュート");
}

#[test]
fn m3_track_settings_are_applied() {
    // パン
    let tmp = TempDir::new("export-mix");
    let mut loaded = constant(&tmp, 0.5);
    let track = loaded.track;
    apply(&mut loaded.session, Command::SetPan { track, pan: 0.5 });
    assert_constant(&export(&loaded.session), 100, 0.25, 0.5, "パン");

    // フェードイン
    let tmp = TempDir::new("export-mix");
    let mut loaded = constant(&tmp, 0.5);
    let track = loaded.track;
    apply(
        &mut loaded.session,
        Command::SetFadeIn { track, samples: 4 },
    );
    let played = loaded.play_from_the_start(100, 0);
    let exported = export(&loaded.session);
    assert_eq!(exported.left.len(), 100);
    assert!(exported.left[0] < 0.5, "前提: フェードが効く");
    assert_bit_identical(&exported.left[..5], &played.left[..5], "フェードイン (左)");
    assert_bit_identical(
        &exported.right[..5],
        &played.right[..5],
        "フェードイン (右)",
    );

    // 正の開始位置補正
    let tmp = TempDir::new("export-mix");
    let mut loaded = constant(&tmp, 0.5);
    let track = loaded.track;
    apply(
        &mut loaded.session,
        Command::SetOffset {
            track,
            samples: FrameOffset(10),
        },
    );
    let exported = export(&loaded.session);
    let expected: Vec<f32> = [vec![0.0; 10], vec![0.5; 100]].concat();
    assert_eq!(exported.left, expected, "補正 +10");
    assert_eq!(exported.right, expected, "補正 +10");

    // 負の開始位置補正
    let tmp = TempDir::new("export-mix");
    let mut loaded = constant(&tmp, 0.5);
    let track = loaded.track;
    apply(
        &mut loaded.session,
        Command::SetOffset {
            track,
            samples: FrameOffset(-10),
        },
    );
    assert_constant(&export(&loaded.session), 90, 0.5, 0.5, "補正 -10");
}

// ---- M4 ----

#[test]
fn m4_comparing_does_not_change_the_export() {
    let tmp = TempDir::new("export-mix");
    let mut rig = marked(&tmp);
    let track = rig.loaded.track;
    apply(&mut rig.loaded.session, Command::SetPan { track, pan: 0.5 });
    show_and_wait(&mut rig, phrases_with(raise(3, 100.0)));
    let plain = export(&rig.loaded.session);
    assert_eq!(plain.left.len(), 48_000);
    assert!(plain.left != plain.right, "前提: パンが効く");

    for (what, split) in [("補正前を聴く", false), ("左右で比較", true)] {
        rig.loaded
            .session
            .set_compare_target(CompareTarget::Uncorrected);
        rig.loaded.session.set_split_compare(split);
        rig.wait_jobs_finished();
        let played = rig.loaded.play_from_the_start(100, 0);
        assert!(
            played.left != plain.left || played.right != plain.right,
            "{what}: 前提: 再生の音は比較で変わる"
        );

        assert_same_output(&export(&rig.loaded.session), &plain, what);
    }
}

// ---- M6 ----

/// (秒の範囲, 期待するフレームの範囲)。
type RangeCase = (Option<(f64, f64)>, Option<Range<u64>>);

#[test]
fn m6_seconds_are_rounded_separately_and_cut_at_the_end() {
    let tmp = TempDir::new("export-mix");
    let rig = Rig::new(&tmp);
    let cases: [RangeCase; 10] = [
        (None, Some(0..48_000)),
        // 187.5 フレームは 188
        (Some((0.0, 0.003_906_25)), Some(0..188)),
        (Some((0.003_906_25, 0.011_718_75)), Some(188..563)),
        (Some((0.0, 1.0)), Some(0..48_000)),
        (Some((0.0, 2.0)), Some(0..48_000)),
        (Some((0.5, 0.5)), None),
        (Some((1.0, 2.0)), None),
        (Some((1.5, 2.0)), None),
        (Some((0.5, 0.5 + 1.0 / 48_000.0)), Some(24_000..24_001)),
        // 0.6 フレームと 1.2 フレームは、どちらも 1 (長さの 0.6 フレームは丸めない)
        (Some((0.6 / 48_000.0, 1.2 / 48_000.0)), None),
    ];
    for (seconds, expected) in cases {
        let range = seconds.map(|(from, to)| (Seconds(from), Seconds(to)));
        assert_eq!(
            range_of(&rig.loaded.session, range, 48_000),
            expected,
            "{seconds:?}"
        );
    }
}

#[test]
fn m6_the_song_end_counts_silent_tracks() {
    let tmp = TempDir::new("export-mix");
    let mut loaded = constant(&tmp, 0.5);
    let voice = loaded.track;
    let long = add_constant(&tmp, &mut loaded, "b.wav", 0.25, 1_000);
    for command in [
        Command::SetMute {
            track: long,
            on: true,
        },
        Command::SetOffset {
            track: long,
            samples: FrameOffset(500),
        },
    ] {
        apply(&mut loaded.session, command);
    }

    assert_eq!(end_of(&loaded.session, 48_000), 1_500);
    assert_eq!(
        end_of(&loaded.session, 96_000),
        3_000,
        "書き出しのレートで数える"
    );
    assert_eq!(range_of(&loaded.session, None, 48_000), Some(0..1_500));
    let exported = export(&loaded.session);
    let expected: Vec<f32> = [vec![0.5; 100], vec![0.0; 1_400]].concat();
    assert_eq!(exported.left, expected);
    assert_eq!(exported.right, expected);

    // すべてのトラックが、曲の頭より前で終わる
    for (track, offset) in [(voice, -100), (long, -1_000)] {
        apply(
            &mut loaded.session,
            Command::SetOffset {
                track,
                samples: FrameOffset(offset),
            },
        );
    }
    assert_eq!(end_of(&loaded.session, 48_000), 0);
    assert_eq!(range_of(&loaded.session, None, 48_000), None);
}

#[test]
fn m6_a_range_at_another_rate_equals_the_same_part_of_the_whole() {
    let tmp = TempDir::new("export-mix");
    let rig = Rig::new(&tmp);
    let content = content_of(&rig.loaded.session);
    assert_eq!(range_of(&rig.loaded.session, None, 44_100), Some(0..44_100));
    let audio = render(content);
    let whole = collect(&mut audio.mix(44_100, 0..44_100).expect("混ぜられる"));
    assert_eq!(whole.left.len(), 44_100);
    assert!(
        whole.left != rig.samples[..44_100],
        "44100 Hz にリサンプルされる"
    );

    let mut mix = audio.mix(44_100, 5_000..12_345).expect("混ぜられる");
    // 範囲の前は、曲の頭から作って捨てる
    assert!(matches!(mix.next_block(), Ok(Some(ExportBlock::Skipped))));
    let part = collect(&mut mix);

    assert_eq!(part.left.len(), 7_345);
    assert_bit_identical(&part.left, &whole.left[5_000..12_345], "左");
    assert_bit_identical(&part.right, &whole.right[5_000..12_345], "右");
}

// ---- M7 ----

/// `out` の左右の `range` が、音源 `source` の同じ所とビット単位で同じ。
#[track_caller]
fn assert_source_at(out: &Output, source: &[f32], range: Range<usize>, what: &str) {
    assert_eq!(out.left.len(), source.len(), "{what}: 長さ");
    assert_bit_identical(
        &out.left[range.clone()],
        &source[range.clone()],
        &format!("{what} (左 {range:?})"),
    );
    assert_bit_identical(
        &out.right[range.clone()],
        &source[range.clone()],
        &format!("{what} (右 {range:?})"),
    );
}

#[test]
fn m7_unedited_parts_are_the_source() {
    let tmp = TempDir::new("export-mix");
    let mut rig = marked(&tmp);
    let source = rig.samples.clone();

    // 音高の編集: レンダリングの範囲 [18240, 29760) の外が同じ
    show_and_wait(&mut rig, phrases_with(raise(3, 100.0)));
    let out = export(&rig.loaded.session);
    assert_source_at(&out, &source, 0..18_240, "音高");
    assert_source_at(&out, &source, 29_760..48_000, "音高");
    assert!(
        out.left[18_240..29_760] != source[18_240..29_760],
        "前提: 編集した所は違う"
    );

    // B を動かす: A と C の部分が同じ
    show_and_wait(&mut rig, phrases_with(moved_b(1_200)));
    let out = export(&rig.loaded.session);
    assert_source_at(&out, &source, 0..14_400, "移動");
    assert_source_at(&out, &source, 33_600..48_000, "移動");
    assert!(out.left != source, "前提: 動かした所は違う");

    for (what, phrases) in [
        ("編集なし", phrases_with(|note| note)),
        ("補正率 0%", phrases_with(equal_manuals)),
    ] {
        show_and_wait(&mut rig, phrases);
        let out = export(&rig.loaded.session);
        assert_source_at(&out, &source, 0..48_000, what);
    }
}

// ---- M12 と、混ぜる口 ----

#[test]
fn m12_mixing_can_stop_between_blocks() {
    let tmp = TempDir::new("export-mix");
    let rig = Rig::new(&tmp);
    let audio = render(content_of(&rig.loaded.session));
    let mix = audio.mix(48_000, 0..48_000);
    assert_eq!(mix.as_ref().err(), None);
    let mut mix = mix.expect("直前で確かめた");
    assert_eq!(mix.progress(), (0, 48_000));

    assert!(matches!(mix.next_block(), Ok(Some(ExportBlock::Audio(_)))));

    assert_eq!(mix.progress(), (4_096, 48_000));
    drop(mix);
}

#[test]
fn mixing_again_gives_the_same_sound() {
    let tmp = TempDir::new("export-mix");
    let rig = Rig::new(&tmp);
    let audio = render(content_of(&rig.loaded.session));
    let mixed = |range: Range<u64>| collect(&mut audio.mix(48_000, range).expect("混ぜられる"));

    for _ in 0..2 {
        let whole = mixed(0..48_000);
        assert_bit_identical(&whole.left, &rig.samples, "曲全体");
        let part = mixed(5_000..12_345);
        assert_bit_identical(&part.left, &rig.samples[5_000..12_345], "範囲");
        let one = mixed(24_000..24_001);
        assert_bit_identical(&one.left, &rig.samples[24_000..24_001], "1 フレーム");
    }
}

// ---- 写し取った内容 ----

#[test]
fn the_content_is_unchanged_by_later_edits() {
    let tmp = TempDir::new("export-mix");
    let mut rig = marked(&tmp);
    let phrases = phrases_with(raise(3, 100.0));
    let expected = expected_timed(&rig, &phrases);
    assert!(expected != rig.samples, "前提: 元の音と違う");
    show_and_wait(&mut rig, phrases);
    let content = content_of(&rig.loaded.session);
    let range = whole_range(&rig.loaded.session, 48_000);
    assert_eq!(range, 0..48_000);

    show_and_wait(&mut rig, phrases_with(raise(5, 200.0)));
    let track = rig.loaded.track;
    apply(&mut rig.loaded.session, Command::RemoveTrack { track });
    assert!(rig.loaded.session.new_project(), "差し替えられる");

    let audio = render(content);
    let out = collect(&mut audio.mix(48_000, range).expect("混ぜられる"));
    assert_bit_identical(&out.left, &expected, "左");
    assert_bit_identical(&out.right, &expected, "右");
}

#[test]
fn the_content_without_renders_is_unchanged_by_later_edits() {
    let tmp = TempDir::new("export-mix");
    let mut rig = Rig::new(&tmp);
    push(&mut rig, phrases_with(raise(3, 100.0)));
    let unchanged = content_of(&rig.loaded.session);
    let content = content_of(&rig.loaded.session);
    assert!(content.finished.is_empty(), "前提: レンダリングがない");
    assert!(
        rig.loaded
            .session
            .pitch_marks(&rig.source, &rig.analysis)
            .is_none(),
        "前提: ピッチマークがない"
    );
    let range = whole_range(&rig.loaded.session, RATE);
    let expected = export_of(unchanged, RATE, range.clone());
    assert!(expected.left != rig.samples, "前提: 元の音と違う");

    let track = rig.loaded.track;
    apply(&mut rig.loaded.session, Command::RemoveTrack { track });
    assert!(rig.loaded.session.new_project(), "差し替えられる");

    assert_same_output(&export_of(content, RATE, range), &expected, "差し替えの後");
}

// ---- M10 (ログ) ----

/// すべてのサンプルが NaN の結果を返すレンダラー。
struct NanRenderer;

impl VoiceRenderer for NanRenderer {
    fn method(&self) -> &'static str {
        "nan-1"
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        let frames = (input.range.end.0 - input.range.start.0) as usize;
        RenderedSegment {
            range: input.range,
            samples: vec![f32::NAN; frames * usize::from(input.source.channels())],
        }
    }
}

#[test]
fn non_finite_samples_are_logged_once() {
    let capture = Capture::start();
    let tmp = TempDir::new("export-mix");
    let mut rig = marked(&tmp);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(NanRenderer));
    let session = &mut rig.loaded.session;
    let mut new = (**session.committed_document()).clone();
    new = new
        .with_track_analysis(
            rig.loaded.track,
            Some(vox_model::VocalAnalysis {
                frames: rig.analysis,
                phrases: phrases_with(raise(3, 100.0)),
                next_note_id: vox_model::NoteId(100),
            }),
        )
        .expect("トラックがある");
    session.push_version_for_test(new);

    // 範囲 [18240, 29760) は、4096 フレームの区切りの 4 つにまたがる
    let out = export(&rig.loaded.session);

    let mut expected = rig.samples.clone();
    expected[18_240..29_760].fill(0.0);
    assert_eq!(out.left, expected);
    assert_eq!(out.right, expected);
    let lines = capture.lines("export replaced non-finite samples");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("WARN"), "{lines:?}");
}

// ---- f222: オリジナルのトラックは書き出さない (T5・T6) ----

/// 値がすべて `value` で `frames` フレームの、役割 `role` のモノラルのトラックを足し、ミュートを外す。
#[track_caller]
fn add_unmuted(
    tmp: &TempDir,
    session: &mut Session,
    name: &str,
    role: TrackRole,
    value: f32,
    frames: usize,
) -> TrackId {
    let path = tmp.write(name, &wav_f32(1, RATE, &vec![value; frames]));
    load_and_wait(session, role, &path);
    let track = session
        .document()
        .tracks()
        .last()
        .expect("トラックが加わる");
    let (id, muted) = (track.id, track.mute);
    // オリジナルのトラックはミュートして加わる
    if muted {
        apply(
            session,
            Command::SetMute {
                track: id,
                on: false,
            },
        );
    }
    id
}

/// ミュートを外したオリジナルの 3 役割を、歌ってみたの 2 倍の長さで足しても、書き出す音は長さもビットも変わらない。
#[test]
fn t5_unmuted_original_tracks_do_not_change_the_export() {
    let tmp = TempDir::new("export-original");
    let mut loaded = constant(&tmp, 0.125);
    let session = &mut loaded.session;
    add_unmuted(&tmp, session, "k.wav", TrackRole::Karaoke, 0.25, 100);
    let without = export(session);
    assert_constant(&without, 100, 0.375, 0.375, "オリジナルを足す前");

    for (name, role) in [
        ("mix.wav", TrackRole::OriginalMix),
        ("vocal.wav", TrackRole::OriginalVocal),
        ("inst.wav", TrackRole::OriginalKaraoke),
    ] {
        add_unmuted(&tmp, session, name, role, 0.5, 200);
    }
    let muted: Vec<bool> = session.document().tracks().iter().map(|t| t.mute).collect();
    assert_eq!(muted, [false; 5], "前提: どれもミュートでない");

    let with = export(session);

    assert_constant(&with, 100, 0.375, 0.375, "オリジナルを足した後");
    assert_same_output(&with, &without, "オリジナルの有無");
}

/// 版 9 の形で保存した、オリジナルがミュートでないプロジェクトを開いて書き出しても同じ。
#[test]
fn t5_a_v9_project_with_unmuted_originals_exports_without_them() {
    let mut writer = ProjectRig::new();
    for (name, role, value, frames) in [
        ("v.wav", TrackRole::CoverVocal, 0.125, 100),
        ("k.wav", TrackRole::Karaoke, 0.25, 100),
        ("mix.wav", TrackRole::OriginalMix, 0.5, 200),
        ("vocal.wav", TrackRole::OriginalVocal, 0.5, 200),
    ] {
        add_unmuted(&writer.tmp, &mut writer.session, name, role, value, frames);
    }
    writer.save(&writer.dir("v9"));
    downgrade_to_v9(&writer.dir("v9.voxproj"));
    let mut rig = ProjectRig::new();
    rig.open(&writer.dir("v9.voxproj"));
    let muted: Vec<bool> = rig
        .session
        .document()
        .tracks()
        .iter()
        .map(|t| t.mute)
        .collect();
    assert_eq!(muted, [false; 4], "前提: 開いても、ミュートでないまま");

    let out = export(&rig.session);

    assert_constant(&out, 100, 0.375, 0.375, "版 9 のプロジェクト");
}

/// ソロとミュートは、オリジナルを除いた後のトラックに当てる。
#[test]
fn t6_solo_on_an_original_track_does_not_silence_the_export() {
    let tmp = TempDir::new("export-original");
    let mut loaded = constant(&tmp, 0.125);
    let voice = loaded.track;
    let session = &mut loaded.session;
    add_unmuted(&tmp, session, "k.wav", TrackRole::Karaoke, 0.25, 100);
    let original = add_unmuted(&tmp, session, "o.wav", TrackRole::OriginalMix, 0.5, 100);
    let solo = |track, on| Command::SetSolo { track, on };

    apply(session, solo(original, true));
    assert_constant(&export(session), 100, 0.375, 0.375, "オリジナルをソロ");

    apply(session, solo(voice, true));
    assert_constant(&export(session), 100, 0.125, 0.125, "歌ってみたもソロ");

    apply(session, solo(voice, false));
    apply(
        session,
        Command::SetMute {
            track: voice,
            on: true,
        },
    );
    assert_constant(
        &export(session),
        100,
        0.25,
        0.25,
        "歌ってみたをミュートし、オリジナルをソロ",
    );
}

// ---- オリジナルの組を動かす (#497) ----

#[test]
fn t8_moving_the_group_does_not_change_the_export() {
    let tmp = TempDir::new("export-mix-group");
    let mut session = Session::new(config(tmp.cache_dir()));
    for (role, value) in [
        (TrackRole::Karaoke, 0.125),
        (TrackRole::CoverVocal, 0.25),
        (TrackRole::OriginalMix, 0.375),
        (TrackRole::OriginalVocal, 0.5),
    ] {
        let path = tmp.write(&format!("{value}.wav"), &wav_f32(1, RATE, &[value; 1_000]));
        load_and_wait(&mut session, role, &path);
    }
    let ids: Vec<TrackId> = session.document().tracks().iter().map(|t| t.id).collect();
    for &track in &ids[2..] {
        apply(&mut session, Command::SetMute { track, on: false });
    }
    let before = exported(&mut session, &tmp, "before.wav");

    apply(
        &mut session,
        Command::SetOffset {
            track: ids[2],
            samples: FrameOffset(480),
        },
    );
    let offsets: Vec<i64> = session
        .document()
        .tracks()
        .iter()
        .map(|t| t.offset.0)
        .collect();
    assert_eq!(offsets, [0, 0, 480, 480], "前提: 組の 2 本が動く");

    let after = exported(&mut session, &tmp, "after.wav");
    assert!(before == after, "書き出した WAV のバイト列が違う");
}

// ---- 手の対応 (#502) ----

/// 版のトラックの開始位置。
fn offsets_of(session: &Session) -> Vec<i64> {
    let tracks = session.committed_document().tracks();
    tracks.iter().map(|track| track.offset.0).collect()
}

/// 手の対応の 2 つのコマンドは、再生の音と書き出したファイルを変えず、音を作り直さない。 トラックの開始位置と、歌い出しの
/// 結果の行も変えない。
#[test]
fn t13_the_hand_match_commands_change_no_sound() {
    let tmp = TempDir::new("export-mix-matches");
    let mut rig = marked(&tmp);
    let own = rig.loaded.track;
    // お手本のボーカルと、その解析結果
    let path = tmp.write("reference.wav", &wav_f32(1, RATE, &[0.25; 1_000]));
    load_and_wait(&mut rig.loaded.session, TrackRole::OriginalVocal, &path);
    let document = rig.loaded.session.document();
    let reference = document.tracks()[1].id;
    let analysis = VocalAnalysis {
        frames: rig.analysis,
        phrases: phrases_with(|note| note),
        next_note_id: NoteId(100),
    };
    let next = document.with_track_analysis(reference, Some(analysis));
    rig.loaded
        .session
        .push_version_for_test(next.expect("トラックがある"));
    // 音符 1 を +100 セント、音符 6 を 1200 フレーム長く
    show_and_wait(
        &mut rig,
        phrases_with(|note| raise(1, 100.0)(moved(&[(6, 0, 1_200)])(note))),
    );
    apply_settings(&mut rig, 700);
    rig.loaded
        .session
        .report_alignment_for_test(own, ReportOutcome::InPlace);

    let played = rig.loaded.play_from_the_start(100, 700);
    let written = exported(&mut rig.loaded.session, &tmp, "before.wav");
    let started = rig.started();
    let reports = rig.loaded.session.alignment_reports().to_vec();
    assert_eq!(reports.len(), 1, "前提");
    assert_eq!(offsets_of(&rig.loaded.session), [700, 0], "前提");
    assert!(started > 0, "前提: 直した音を作っている");

    for command in [
        Command::SetNoteMatches {
            track: own,
            notes: vec![NoteId(1), NoteId(2)],
            target: NoteMatchTarget::Partners(vec![NoteId(3), NoteId(4)]),
        },
        Command::SetNoteMatches {
            track: own,
            notes: vec![NoteId(6)],
            target: NoteMatchTarget::Unmatched,
        },
        Command::ResetNoteMatches {
            track: own,
            notes: vec![NoteId(1), NoteId(2), NoteId(6)],
        },
    ] {
        let label = format!("{command:?}");
        apply(&mut rig.loaded.session, command);
        rig.wait_jobs_finished();

        let session = &rig.loaded.session;
        assert_eq!(session.alignment_reports(), reports, "{label}: 結果の行");
        assert_eq!(offsets_of(session), [700, 0], "{label}: 開始位置");
        assert_eq!(rig.started(), started, "{label}: レンダリングのジョブ");
        assert_same_output(&rig.loaded.play_from_the_start(100, 700), &played, &label);
        let after = exported(&mut rig.loaded.session, &tmp, "after.wav");
        assert!(after == written, "{label}: 書き出した WAV のバイト列が違う");
    }
}

/// 書き出した WAV のバイト列。
#[track_caller]
fn exported(session: &mut Session, tmp: &TempDir, name: &str) -> Vec<u8> {
    let settings = ExportSettings {
        rate: RateChoice::MatchCoverVocal,
        format: ExportFormat::Float32,
        channels: ExportChannels::Stereo,
    };
    let prepared = session
        .prepare_export(&settings, None)
        .expect("内容を決められる");
    let dest = tmp.path().join(name);
    let started = session.start_export(prepared, dest.clone(), ExistingDest::Overwrite);
    assert!(started.is_ok(), "書き出しを始められる");
    wait_idle(session);
    std::fs::read(dest).expect("書き出したファイルを読める")
}
