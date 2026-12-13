//! ミキサーへの設定の反映のテスト (feature doc の G1、G3、G5、G7、O4、O7 と、O6 のプロジェクトの長さ)。
//!
//! 期待値は literal で書く。 無音のフレームは数値で比べ、-0.0 と 0.0 を等しいとみなす。

// feature doc の表の値 (例: 0.0000152587890625) と、1 つだけの範囲の `vec![0..95_000]` をそのまま書く
#![allow(clippy::excessive_precision, clippy::single_range_in_vec_init)]

use crate::snapshot::{PlaybackSnapshot, TrackMix, TrackPlayback};
use crate::test_support::{Rig, left, mono_track, numbered_track, right, track, with_mix};
use vox_model::{FrameCount, FrameOffset};

/// 音量・パンが既定でミュートでない係数に、フェードと開始位置補正を足したもの。
fn mix(fade_in: u64, fade_out: u64, offset: i64) -> TrackMix {
    TrackMix::new(
        0.0,
        0.0,
        true,
        FrameCount(fade_in),
        FrameCount(fade_out),
        FrameOffset(offset),
    )
}

/// 0 から `frames` フレームを再生して読み、(左, 右) を返す。
fn play_from_zero(rig: &mut Rig, frames: usize) -> (Vec<f32>, Vec<f32>) {
    rig.play(0);
    let out = rig.read(frames);
    (left(&out), right(&out))
}

fn first_frame(output_rate: u32, tracks: Vec<TrackPlayback>) -> (f32, f32) {
    let mut rig = Rig::new(output_rate, tracks);
    let (l, r) = play_from_zero(&mut rig, 1);
    (l[0], r[0])
}

fn gain_only(gain: f32) -> TrackMix {
    TrackMix {
        left_gain: gain,
        right_gain: gain,
        ..TrackMix::UNITY
    }
}

// ---- TrackMix::new ----

#[test]
fn track_mix_new_gives_unity_for_the_default_settings() {
    assert_eq!(
        TrackMix::new(0.0, 0.0, true, FrameCount(0), FrameCount(0), FrameOffset(0)),
        TrackMix::UNITY
    );
    assert_eq!(TrackMix::UNITY.left_gain.to_bits(), 1.0_f32.to_bits());
    assert_eq!(TrackMix::UNITY.right_gain.to_bits(), 1.0_f32.to_bits());
}

#[test]
fn track_mix_new_computes_the_volume_coefficient() {
    let minus_60 = TrackMix::new(
        -60.0,
        0.0,
        true,
        FrameCount(0),
        FrameCount(0),
        FrameOffset(0),
    );
    assert!((f64::from(minus_60.left_gain) - 0.001).abs() <= 1e-9);
    assert_eq!(minus_60.left_gain, minus_60.right_gain);
    let plus_6 = TrackMix::new(6.0, 0.0, true, FrameCount(0), FrameCount(0), FrameOffset(0));
    assert!((f64::from(plus_6.left_gain) - 1.99526231).abs() <= 1e-6);
    let minus_6 = TrackMix::new(
        -6.0,
        0.0,
        true,
        FrameCount(0),
        FrameCount(0),
        FrameOffset(0),
    );
    assert!((f64::from(minus_6.right_gain) - 0.50118723).abs() <= 1e-6);
}

#[test]
fn track_mix_new_computes_the_pan_coefficients() {
    let cases = [
        (0.0, 1.0_f32, 1.0_f32),
        (-1.0, 1.0, 0.0),
        (1.0, 0.0, 1.0),
        (0.5, 0.5, 1.0),
        (-0.25, 1.0, 0.75),
    ];
    for (pan, expected_left, expected_right) in cases {
        let mix = TrackMix::new(0.0, pan, true, FrameCount(0), FrameCount(0), FrameOffset(0));
        assert_eq!(mix.left_gain.to_bits(), expected_left.to_bits(), "{pan}");
        assert_eq!(mix.right_gain.to_bits(), expected_right.to_bits(), "{pan}");
    }
}

#[test]
fn track_mix_new_silences_an_inaudible_track_and_keeps_the_other_fields() {
    let inaudible = TrackMix::new(
        -6.0,
        0.5,
        false,
        FrameCount(7),
        FrameCount(9),
        FrameOffset(-3),
    );
    assert_eq!(inaudible.left_gain, 0.0);
    assert_eq!(inaudible.right_gain, 0.0);
    assert_eq!(
        (
            inaudible.fade_in.0,
            inaudible.fade_out.0,
            inaudible.offset.0
        ),
        (7, 9, -3)
    );
    let audible = TrackMix::new(
        -6.0,
        0.5,
        true,
        FrameCount(7),
        FrameCount(9),
        FrameOffset(-3),
    );
    assert!(audible.left_gain > 0.0);
    assert!(audible.right_gain > 0.0);
    assert_eq!(
        (audible.fade_in.0, audible.fade_out.0, audible.offset.0),
        (7, 9, -3)
    );
}

// ---- G1: 音量 ----

#[test]
fn g1_volume_scales_both_channels() {
    let at = |db: f64| {
        let track = with_mix(
            mono_track(1, vec![0.5]),
            TrackMix::new(db, 0.0, true, FrameCount(0), FrameCount(0), FrameOffset(0)),
        );
        first_frame(48000, vec![track])
    };
    let (l, r) = at(0.0);
    assert_eq!(l.to_bits(), 0.5_f32.to_bits());
    assert_eq!(r.to_bits(), 0.5_f32.to_bits());
    let (l, r) = at(-60.0);
    assert!((f64::from(l) - 0.0005).abs() <= 1e-9, "{l}");
    assert!((f64::from(r) - 0.0005).abs() <= 1e-9, "{r}");
    let (l, r) = at(6.0);
    assert!((f64::from(l) - 0.99763115).abs() <= 1e-6, "{l}");
    assert!((f64::from(r) - 0.99763115).abs() <= 1e-6, "{r}");
}

#[test]
fn g1_the_coefficients_are_applied_after_the_resampler() {
    // 44100 Hz → 48000 Hz。 一定値 0.5 に 0.5 倍の係数を掛けると、先頭と終端から離れたフレームは 0.25。
    let track = with_mix(track(1, vec![0.5; 44100], 1, 44100), gain_only(0.5));
    let mut rig = Rig::new(48000, vec![track]);
    let (l, r) = play_from_zero(&mut rig, 30000);
    assert!((l[20000] - 0.25).abs() <= 1e-4, "{}", l[20000]);
    assert!((r[20000] - 0.25).abs() <= 1e-4, "{}", r[20000]);
}

// ---- G3: パン ----

#[test]
fn g3_mono_pan_scales_each_side() {
    let cases = [
        (0.0, (0.5_f32, 0.5_f32)),
        (-1.0, (0.5, 0.0)),
        (1.0, (0.0, 0.5)),
        (0.5, (0.25, 0.5)),
        (-0.25, (0.5, 0.375)),
    ];
    for (pan, (expected_left, expected_right)) in cases {
        let track = with_mix(
            mono_track(1, vec![0.5]),
            TrackMix::new(0.0, pan, true, FrameCount(0), FrameCount(0), FrameOffset(0)),
        );
        let (l, r) = first_frame(48000, vec![track]);
        assert_eq!(l, expected_left, "pan {pan} left");
        assert_eq!(r, expected_right, "pan {pan} right");
    }
}

#[test]
fn g3_stereo_pan_does_not_mix_the_channels() {
    for (pan, (expected_left, expected_right)) in
        [(0.5, (0.25_f32, -0.5_f32)), (-0.5, (0.5, -0.25))]
    {
        let track = with_mix(
            track(1, vec![0.5, -0.5], 2, 48000),
            TrackMix::new(0.0, pan, true, FrameCount(0), FrameCount(0), FrameOffset(0)),
        );
        let (l, r) = first_frame(48000, vec![track]);
        assert_eq!(l, expected_left, "pan {pan} left");
        assert_eq!(r, expected_right, "pan {pan} right");
    }
}

// ---- G5: フェード ----

#[test]
fn g5_fade_in_and_fade_out_ramp_the_ends() {
    // 出力 8000 Hz、8000 Hz、10 サンプルがすべて 1.0。 フェードイン・アウトとも 4 サンプル (0.5 ms)。
    let track = with_mix(track(1, vec![1.0; 10], 1, 8000), mix(4, 4, 0));
    let mut rig = Rig::new(8000, vec![track]);
    let (l, r) = play_from_zero(&mut rig, 10);
    let expected = [0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 0.75, 0.5, 0.25, 0.0];
    assert_eq!(l, expected);
    assert_eq!(r, expected);
}

#[test]
fn g5_without_fades_every_sample_is_unchanged() {
    let track = with_mix(track(1, vec![1.0; 10], 1, 8000), mix(0, 0, 0));
    let mut rig = Rig::new(8000, vec![track]);
    let (l, _) = play_from_zero(&mut rig, 10);
    assert_eq!(l, [1.0; 10]);
}

#[test]
fn g5_a_sample_in_both_fades_gets_both_factors() {
    // 長さ 4、フェードイン 4、フェードアウト 4: i = 1 は 1/4 × 2/4、i = 2 は 2/4 × 1/4。
    let track = with_mix(track(1, vec![1.0; 4], 1, 8000), mix(4, 4, 0));
    let mut rig = Rig::new(8000, vec![track]);
    let (l, _) = play_from_zero(&mut rig, 4);
    assert_eq!(l, [0.0, 0.125, 0.125, 0.0]);
}

#[test]
fn g5_the_fade_covers_exactly_the_fade_length() {
    // フェードイン 1: i = 0 だけが 0.0。 フェードアウト 1: i = L - 1 だけが 0.0。
    let track = with_mix(track(1, vec![1.0; 4], 1, 8000), mix(1, 1, 0));
    let mut rig = Rig::new(8000, vec![track]);
    let (l, _) = play_from_zero(&mut rig, 4);
    assert_eq!(l, [0.0, 1.0, 1.0, 0.0]);
}

#[test]
fn g5_fades_follow_the_track_sample_not_the_output_time() {
    // 開始位置補正 +3 でも、フェードはトラックのサンプル番号に当たる。
    let track = with_mix(track(1, vec![1.0; 4], 1, 8000), mix(2, 2, 3));
    let mut rig = Rig::new(8000, vec![track]);
    let (l, _) = play_from_zero(&mut rig, 7);
    assert_eq!(l, [0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0]);
}

#[test]
fn g5_stereo_fade_applies_to_both_channels() {
    let track = with_mix(track(1, vec![1.0, -1.0, 1.0, -1.0], 2, 8000), mix(2, 0, 0));
    let mut rig = Rig::new(8000, vec![track]);
    let (l, r) = play_from_zero(&mut rig, 2);
    assert_eq!(l, [0.0, 0.5]);
    assert_eq!(r, [0.0, -0.5]);
}

// ---- G7: ミュート・ソロ (エンジンに渡す係数) ----

#[test]
fn g7_only_audible_tracks_are_mixed() {
    let cases: [([bool; 3], f32); 6] = [
        // (a) 設定なし
        ([true, true, true], 0.875),
        // (b) A をミュート
        ([false, true, true], 0.75),
        // (c) B をソロ
        ([false, true, false], 0.25),
        // (d) B をソロかつミュート
        ([false, false, false], 0.0),
        // (e) A と B をソロ
        ([true, true, false], 0.375),
        // (f) A を非表示: 係数を変えない (設定なしと同じ)
        ([true, true, true], 0.875),
    ];
    for (index, (audible, expected)) in cases.into_iter().enumerate() {
        let tracks = [0.125_f32, 0.25, 0.5]
            .into_iter()
            .zip(audible)
            .enumerate()
            .map(|(id, (value, audible))| {
                with_mix(
                    mono_track(id as u64 + 1, vec![value]),
                    TrackMix::new(
                        0.0,
                        0.0,
                        audible,
                        FrameCount(0),
                        FrameCount(0),
                        FrameOffset(0),
                    ),
                )
            })
            .collect();
        let (l, r) = first_frame(48000, tracks);
        assert_eq!(l, expected, "case {index}");
        assert_eq!(r, expected, "case {index}");
    }
}

// ---- O4: 開始位置補正 ----

#[test]
fn o4_positive_offset_delays_the_track() {
    let track = with_mix(numbered_track(), mix(0, 0, 100));
    let mut rig = Rig::new(48000, vec![track]);
    let (l, r) = play_from_zero(&mut rig, 101);
    assert!(l[..100].iter().all(|v| *v == 0.0));
    assert!(r[..100].iter().all(|v| *v == 0.0));
    assert_eq!(l[100].to_bits(), 0.0000152587890625_f32.to_bits());
    assert_eq!(r[100].to_bits(), 0.0000152587890625_f32.to_bits());
}

#[test]
fn o4_negative_offset_skips_the_head() {
    let track = with_mix(numbered_track(), mix(0, 0, -100));
    let mut rig = Rig::new(48000, vec![track]);
    let (l, _) = play_from_zero(&mut rig, 2);
    assert_eq!(l[0].to_bits(), 0.0015411376953125_f32.to_bits());
    assert_eq!(l[1].to_bits(), 0.001556396484375_f32.to_bits());
}

#[test]
fn o4_offset_zero_is_the_unmodified_signal() {
    let track = with_mix(numbered_track(), mix(0, 0, 0));
    let mut rig = Rig::new(48000, vec![track]);
    let (l, _) = play_from_zero(&mut rig, 3);
    assert_eq!(l[0].to_bits(), 0.0000152587890625_f32.to_bits());
    assert_eq!(l[2].to_bits(), 0.0000457763671875_f32.to_bits());
}

#[test]
fn o4_the_shifted_track_ends_at_frames_plus_offset() {
    // +100: 終端は 48100。 最後のフレーム 48099 はトラックのサンプル 47999 (48000 ÷ 65536)。
    let track = with_mix(numbered_track(), mix(0, 0, 100));
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(48099);
    let out = rig.read(1);
    assert_eq!(left(&out)[0].to_bits(), 0.732421875_f32.to_bits());
    assert!(!rig.is_playing());
    // -100: 終端は 47900。 最後のフレーム 47899 はトラックのサンプル 47999。
    let track = with_mix(numbered_track(), mix(0, 0, -100));
    let mut rig = Rig::new(48000, vec![track]);
    rig.play(47899);
    let out = rig.read(1);
    assert_eq!(left(&out)[0].to_bits(), 0.732421875_f32.to_bits());
    assert!(!rig.is_playing());
}

#[test]
fn o4_a_shifted_track_is_silent_after_its_own_end() {
    // 他のトラックが長くても、ずらしたトラックの終端 (47900) より後ろは鳴らさない。
    let shifted = with_mix(numbered_track(), mix(0, 0, -100));
    let long = mono_track(2, vec![0.25; 60000]);
    let mut rig = Rig::new(48000, vec![shifted, long]);
    rig.play(47899);
    let out = rig.read(2);
    assert_eq!(left(&out)[0].to_bits(), 0.982421875_f32.to_bits());
    assert_eq!(left(&out)[1], 0.25);
}

#[test]
fn o4_the_head_of_a_resampled_track_before_zero_is_not_played() {
    // 44100 Hz、前半 22050 フレームが 0.0、後半が 0.5 のトラックを -22050 にすると、出力のフレーム 0 から
    // トラックのサンプル 22050 以降 (0.5) が鳴り、終端は (44100 - 22050) × 48000 ÷ 44100 = 24000。
    let mut samples = vec![0.0_f32; 22050];
    samples.extend(vec![0.5_f32; 22050]);
    let first = with_mix(track(1, samples, 1, 44100), mix(0, 0, -22050));
    let mut rig = Rig::new(48000, vec![first]);
    let (l, _) = play_from_zero(&mut rig, 12000);
    assert!((l[6000] - 0.5).abs() <= 1e-3, "{}", l[6000]);
    assert!((l[11000] - 0.5).abs() <= 1e-3, "{}", l[11000]);
    assert_eq!(rig.handle.try_recv_error(), None);
    assert!(rig.is_playing());
    // 終端 24000 の手前のフレームはまだ鳴り、フレーム 24000 で止まる。
    let mut rig = Rig::new(
        48000,
        vec![with_mix(
            track(1, vec![0.5; 44100], 1, 44100),
            mix(0, 0, -22050),
        )],
    );
    rig.play(23990);
    rig.read(9);
    assert!(rig.is_playing());
    rig.read(1);
    assert!(!rig.is_playing());
}

// ---- O6: プロジェクトの長さ ----

#[test]
fn o6_project_end_follows_the_offset_and_is_clamped_at_zero() {
    let end_with = |offset: i64| {
        let snapshot = PlaybackSnapshot {
            tracks: vec![with_mix(numbered_track(), mix(0, 0, offset))],
        };
        snapshot.project_end(48000)
    };
    assert_eq!(end_with(48000), 96000);
    assert_eq!(end_with(-96000), 0);
    // 境界: 終端が 1 フレームだけ残る補正と、ちょうど 0 になる補正と、0 を下回る補正。
    assert_eq!(end_with(-47999), 1);
    assert_eq!(end_with(-48000), 0);
    assert_eq!(end_with(-48001), 0);
}

#[test]
fn o6_end_frame_converts_the_shifted_end_to_the_output_rate() {
    let end_of = |frames: usize, offset: i64| {
        with_mix(track(1, vec![0.5; frames], 1, 48000), mix(0, 0, offset)).end_frame(44100)
    };
    // (40 + 40) × 44100 ÷ 48000 = 73.5 は 74 に丸める。
    assert_eq!(end_of(40, 40), 74);
    // (80 - 40) × 44100 ÷ 48000 = 36.75 は 37。
    assert_eq!(end_of(80, -40), 37);
    // 補正で 0 以下になれば 0。
    assert_eq!(end_of(10, -10), 0);
    assert_eq!(end_of(10, -11), 0);
}

// ---- O7: 開始位置補正とフェードはリサンプルの前 ----

#[test]
fn o7_offset_and_fade_are_applied_before_the_resampler() {
    let track = with_mix(track(1, vec![0.5; 44100], 1, 44100), mix(44100, 0, 44100));
    let mut rig = Rig::new(48000, vec![track]);
    let (l, _) = play_from_zero(&mut rig, 72001);
    assert!(
        l[..=47000].iter().all(|v| v.abs() <= 1e-6),
        "the head is silent"
    );
    assert!(
        (0.2495..=0.2505).contains(&l[72000]),
        "frame 72000 is {}",
        l[72000]
    );
}

// ---- 先読みは開始位置補正を引いたトラックのサンプルを読む ----

#[test]
fn prefetch_ranges_follow_the_offset() {
    let long = |offset: i64| with_mix(mono_track(1, vec![0.25; 240_000]), mix(0, 0, offset));
    // 出力時刻 0..96000 (2 秒) は、+1000 ならトラックのサンプル 0..95000、-1000 なら 1000..97000。
    let mut rig = Rig::new(48000, vec![long(1000)]);
    rig.play(0);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![0..95_000]));
    let mut rig = Rig::new(48000, vec![long(-1000)]);
    rig.play(0);
    assert_eq!(rig.prefetcher.run_once(), Some(vec![1000..97_000]));
}

// ---- 係数の入れ替えでコールバックが確保しない ----

#[test]
fn changing_the_coefficients_in_a_snapshot_swap_does_not_allocate() {
    // `Rig::callback` が、コールバックの中の確保・解放を検出したらテストを失敗させる。
    let resampled = |version: u64, mix: TrackMix| {
        let mut track = with_mix(track(2, vec![0.5; 44100], 1, 44100), mix);
        track.input_version = version;
        track
    };
    let mut rig = Rig::new(48000, vec![numbered_track(), resampled(0, TrackMix::UNITY)]);
    rig.play(0);
    rig.read(256);
    // 音量・パン・ミュートの変更は、リサンプラーを差し替えない。
    rig.swap_without_resamplers(vec![
        with_mix(
            numbered_track(),
            TrackMix::new(
                -6.0,
                0.5,
                true,
                FrameCount(100),
                FrameCount(100),
                FrameOffset(50),
            ),
        ),
        resampled(
            0,
            TrackMix::new(
                -3.0,
                -0.5,
                true,
                FrameCount(0),
                FrameCount(0),
                FrameOffset(0),
            ),
        ),
    ]);
    rig.read(256);
    // 開始位置補正の変更は入力の版番号が変わり、新しいリサンプラーが差し替わる。
    rig.swap(vec![
        with_mix(
            numbered_track(),
            TrackMix::new(
                0.0,
                0.0,
                false,
                FrameCount(0),
                FrameCount(0),
                FrameOffset(-50),
            ),
        ),
        resampled(
            1,
            TrackMix::new(
                -3.0,
                -0.5,
                true,
                FrameCount(100),
                FrameCount(0),
                FrameOffset(441),
            ),
        ),
    ]);
    rig.read(256);
    assert_eq!(rig.handle.try_recv_error(), None);
}

#[test]
fn a_swap_that_only_changes_the_gains_keeps_the_resampler() {
    let resampled = |gain: f32| with_mix(track(1, vec![0.5; 44100], 1, 44100), gain_only(gain));
    let mut rig = Rig::new(48000, vec![resampled(1.0)]);
    rig.play(0);
    rig.read(256);
    let serial = rig.active_serial(1);
    assert!(serial.is_some());
    rig.swap_without_resamplers(vec![resampled(0.5)]);
    // 再生中の差し替えは、切り替えの 10 ms (480 フレーム) をかけて係数が変わる。 その後の 256 フレームを読む。
    rig.read(480);
    let out = left(&rig.read(256));
    // 差し替えた係数 (0.5) が鳴り、リサンプラーはそのまま。
    assert!((out[255] - 0.25).abs() <= 1e-3, "{}", out[255]);
    assert_eq!(rig.active_serial(1), serial);
}
