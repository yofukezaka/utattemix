//! 比較して聴く (補正前を重ねる) のテスト (feature doc f078 の A1・A2。 リサンプルするトラックを含む)。
//!
//! 補正前の音を重ねたトラックの出力は、「補正後の列だけのトラック」の出力と、「補正前の列を補正後の列として
//! 同じ `TrackMix` で流すトラック」の出力の和になる。 足す順の丸めの分だけ誤差を許す。

use vox_model::{FrameCount, FrameOffset};
use vox_testkit::sine;

use crate::snapshot::{CompareRoute, StreamLayer, TrackMix, TrackPlayback};
use crate::test_support::{
    Element, Rig, left, list_track, mono_track, right, track, with_mix, with_uncorrected,
};
use crate::transport::TransportCommand;

const TOLERANCE: f32 = 1e-6;

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

/// 「補正後だけ」と「補正前だけ」の和と、重ねた出力の各サンプルの差の最大。
fn assert_sum(overlaid: &[f32], corrected_only: &[f32], uncorrected_only: &[f32]) {
    assert_eq!(overlaid.len(), corrected_only.len());
    assert_eq!(overlaid.len(), uncorrected_only.len());
    for (index, ((both, corrected), uncorrected)) in overlaid
        .iter()
        .zip(corrected_only)
        .zip(uncorrected_only)
        .enumerate()
    {
        let expected = corrected + uncorrected;
        assert!(
            (both - expected).abs() <= TOLERANCE,
            "sample {index}: {both} vs {corrected} + {uncorrected}"
        );
    }
}

/// 補正後の列が `corrected`、補正前の列が `uncorrected` のトラック (`Overlay`) と、補正後だけのトラック・
/// 補正前だけのトラック (どちらも `Off`) に、同じ操作をして出力を比べる。 `scenario` は再生の操作で、出力を返す。
fn check_overlay(
    corrected: TrackPlayback,
    uncorrected: Vec<f32>,
    scenario: impl Fn(&mut Rig) -> Vec<f32>,
) {
    let uncorrected_alone = {
        let mut alone = corrected.clone();
        alone.segments = crate::test_support::whole_segments(
            uncorrected.clone(),
            corrected.channels(),
            corrected.sample_rate(),
        );
        alone
    };
    let rate = corrected.sample_rate();
    let overlaid = with_uncorrected(corrected.clone(), uncorrected, CompareRoute::Overlay);
    let output_rate = 48000;
    let both = scenario(&mut Rig::new(output_rate, vec![overlaid]));
    let corrected_only = scenario(&mut Rig::new(output_rate, vec![corrected]));
    let uncorrected_only = scenario(&mut Rig::new(output_rate, vec![uncorrected_alone]));
    assert!(
        both.iter().any(|value| *value != 0.0),
        "silent output at {rate} Hz"
    );
    assert_sum(
        &left(&both),
        &left(&corrected_only),
        &left(&uncorrected_only),
    );
    assert_sum(
        &right(&both),
        &right(&corrected_only),
        &right(&uncorrected_only),
    );
}

fn play_and_read(frames: usize) -> impl Fn(&mut Rig) -> Vec<f32> {
    move |rig| {
        rig.play(0);
        rig.read(frames)
    }
}

/// 左右の係数・フェード・開始位置補正のある係数。
fn busy_mix() -> TrackMix {
    TrackMix {
        left_gain: 0.5,
        right_gain: 0.25,
        fade_in: FrameCount(100),
        fade_out: FrameCount(50),
        offset: FrameOffset(30),
    }
}

fn ramp(frames: usize, step: f32) -> Vec<f32> {
    (0..frames).map(|i| (i + 1) as f32 * step).collect()
}

// ---- A2: 補正前を重ねる (出力と同じレート) ----

#[test]
fn a2_overlay_adds_the_uncorrected_stream_with_the_same_gains() {
    let corrected = with_mix(
        mono_track(1, ramp(600, 0.001)),
        TrackMix::new(
            -6.0,
            0.5,
            true,
            FrameCount(0),
            FrameCount(0),
            FrameOffset(0),
        ),
    );
    check_overlay(corrected, ramp(600, -0.0007), play_and_read(800));
}

#[test]
fn a2_overlay_reads_the_uncorrected_stream_with_the_same_offset_and_fades() {
    let corrected = with_mix(mono_track(1, ramp(600, 0.001)), busy_mix());
    check_overlay(corrected, ramp(600, -0.0007), play_and_read(800));
}

#[test]
fn a2_overlay_reads_a_stereo_source_per_channel() {
    let stereo = |scale: f32| -> Vec<f32> {
        (0..600)
            .flat_map(|i| [(i + 1) as f32 * scale, -((i + 1) as f32) * scale * 0.5])
            .collect()
    };
    let corrected = with_mix(track(1, stereo(0.001), 2, 48000), busy_mix());
    check_overlay(corrected, stereo(-0.0007), play_and_read(800));
}

#[test]
fn a2_overlay_ignores_the_edits_in_the_corrected_list() {
    // 補正後の列は、先頭の半分が音源のまま、後ろの半分がレンダリングした結果 (別の値)。 補正前の列は音源のまま。
    let source: Vec<f32> = ramp(600, 0.001);
    let corrected = with_mix(
        list_track(
            1,
            vec![
                (0, 300, Element::Source(source.clone())),
                (300, 600, Element::Rendered(vec![0.125; 300])),
            ],
            1,
            48000,
        ),
        busy_mix(),
    );
    check_overlay(corrected, source, play_and_read(800));
}

#[test]
fn a2_overlay_keeps_the_streams_aligned_after_a_seek() {
    let corrected = with_mix(mono_track(1, ramp(2000, 0.0005)), busy_mix());
    check_overlay(corrected, ramp(2000, -0.0003), |rig| {
        rig.play(0);
        let mut out = rig.read(700);
        rig.send(TransportCommand::Seek(900));
        out.extend(rig.read(700));
        out
    });
}

// ---- A2: 補正前を重ねる (出力と違うレート) ----

#[test]
fn a2_overlay_resamples_the_uncorrected_stream_on_its_own_resampler() {
    let corrected = with_mix(
        track(1, sine(44100, 1000.0, 0.5, 4000), 1, 44100),
        busy_mix(),
    );
    check_overlay(
        corrected,
        sine(44100, 330.0, 0.25, 4000),
        play_and_read(3000),
    );
}

#[test]
fn a2_overlay_resamples_a_stereo_source_with_a_seek() {
    let stereo = |frequency: f64| -> Vec<f32> {
        sine(44100, frequency, 0.4, 6000)
            .into_iter()
            .flat_map(|value| [value, -value * 0.5])
            .collect()
    };
    let corrected = with_mix(track(1, stereo(800.0), 2, 44100), busy_mix());
    check_overlay(corrected, stereo(300.0), |rig| {
        rig.play(0);
        let mut out = rig.read(1500);
        rig.send(TransportCommand::Seek(2000));
        out.extend(rig.read(2500));
        out
    });
}

#[test]
fn a2_overlay_waits_for_the_uncorrected_resampler_before_adopting_the_snapshot() {
    let corrected = track(1, vec![0.5; 4410], 1, 44100);
    let overlaid = with_uncorrected(corrected.clone(), vec![0.25; 4410], CompareRoute::Overlay);
    let mut rig = Rig::new(48000, vec![mono_track(2, vec![0.125; 8000])]);
    rig.play(0);
    rig.read(256);
    // 補正後のリサンプラーだけを渡す。 補正前のリサンプラーが届くまでは、今のスナップショットで鳴らし続ける。
    rig.deliver_layer(&overlaid, StreamLayer::Corrected, true, true);
    rig.swap_without_resamplers(vec![mono_track(2, vec![0.125; 8000]), overlaid.clone()]);
    let waiting = left(&rig.read(256));
    assert!(waiting.iter().all(|value| (*value - 0.125).abs() < 1e-7));

    rig.deliver_layer(&overlaid, StreamLayer::Uncorrected, true, true);
    let adopted = left(&rig.read(2000));
    // 補正後 (0.5) と補正前 (0.25) と、もう 1 つのトラック (0.125) の和。
    assert!((adopted[1500] - 0.875).abs() < 0.01, "{}", adopted[1500]);
}

// ---- A2: 聞こえないトラックの補正前の音は足されない ----

fn silent_mix() -> TrackMix {
    TrackMix::new(
        0.0,
        0.0,
        false,
        FrameCount(0),
        FrameCount(0),
        FrameOffset(0),
    )
}

#[test]
fn a2_a_track_that_is_not_audible_adds_no_uncorrected_sound() {
    let corrected = with_mix(mono_track(1, ramp(600, -0.001)), silent_mix());
    let overlaid = with_uncorrected(corrected.clone(), ramp(600, 0.002), CompareRoute::Overlay);
    let mut with_compare = Rig::new(48000, vec![overlaid]);
    let mut without = Rig::new(48000, vec![corrected]);
    with_compare.play(0);
    without.play(0);
    assert_eq!(
        bits(&with_compare.read(800)),
        bits(&without.read(800)),
        "the output of a muted track must not change"
    );
}

#[test]
fn a2_a_resampled_track_that_is_not_audible_adds_no_uncorrected_sound() {
    let corrected = with_mix(
        track(1, sine(44100, 500.0, -0.5, 3000), 1, 44100),
        silent_mix(),
    );
    let overlaid = with_uncorrected(
        corrected.clone(),
        sine(44100, 900.0, 0.5, 3000),
        CompareRoute::Overlay,
    );
    let mut with_compare = Rig::new(48000, vec![overlaid]);
    let mut without = Rig::new(48000, vec![corrected]);
    with_compare.play(0);
    without.play(0);
    assert_eq!(
        bits(&with_compare.read(2000)),
        bits(&without.read(2000)),
        "the output of a muted track must not change"
    );
}

#[test]
fn a2_other_tracks_are_summed_unchanged() {
    let karaoke = mono_track(2, ramp(600, 0.0002));
    let overlaid = with_uncorrected(
        mono_track(1, ramp(600, 0.001)),
        ramp(600, -0.0007),
        CompareRoute::Overlay,
    );
    let read = |tracks: Vec<TrackPlayback>| {
        let mut rig = Rig::new(48000, tracks);
        rig.play(0);
        left(&rig.read(700))
    };
    let all = read(vec![overlaid, karaoke.clone()]);
    let vocal = read(vec![with_uncorrected(
        mono_track(1, ramp(600, 0.001)),
        ramp(600, -0.0007),
        CompareRoute::Overlay,
    )]);
    let others = read(vec![karaoke]);
    assert_sum(&all, &vocal, &others);
}

// ---- A1: 比較なしの出力は変わらない ----

#[test]
fn a1_an_off_track_is_added_bit_for_bit() {
    let samples = vec![0.0, -0.0, 0.5, -1.0, 1.5, 1.0e-40, 0.3];
    let off = with_mix(
        mono_track(1, samples.clone()),
        TrackMix {
            left_gain: 0.5,
            right_gain: 0.25,
            ..TrackMix::UNITY
        },
    );
    assert_eq!(off.compare, CompareRoute::Off);
    assert!(off.uncorrected.is_none());
    let mut rig = Rig::new(48000, vec![off]);
    rig.play(0);
    let out = rig.read(samples.len());
    let expected_left: Vec<f32> = samples.iter().map(|value| value * 0.5).collect();
    let expected_right: Vec<f32> = samples.iter().map(|value| value * 0.25).collect();
    assert_eq!(bits(&left(&out)), bits(&expected_left));
    assert_eq!(bits(&right(&out)), bits(&expected_right));
}

#[test]
fn a1_an_off_track_ignores_a_stray_uncorrected_list() {
    // `compare` が `Off` なら、`uncorrected` があっても足さない (vox-core は `Off` のときに載せない)。
    let mut off = mono_track(1, vec![0.5, 0.25]);
    off.uncorrected = Some(crate::test_support::whole_segments(
        vec![1.0, 1.0],
        1,
        48000,
    ));
    let mut rig = Rig::new(48000, vec![off]);
    rig.play(0);
    let out = rig.read(2);
    assert_eq!(bits(&left(&out)), bits(&[0.5, 0.25]));
}

// ---- 切り替えの間も、補正前の流れの係数は補正後と同じに変わる ----

/// 補正後 0.5、補正前 0.25 のトラック (係数 `gain`)。
fn constant_overlay(rate: u32, gain: f32) -> TrackPlayback {
    with_mix(
        with_uncorrected(
            track(1, vec![0.5; 20000], 1, rate),
            vec![0.25; 20000],
            CompareRoute::Overlay,
        ),
        TrackMix {
            left_gain: gain,
            right_gain: gain,
            ..TrackMix::UNITY
        },
    )
}

/// 再生中に係数を 1.0 から 0.5 へ変えたとき、切り替えの 480 フレームの間に、出力が段差なく変わること。
fn assert_gain_change_is_smooth(rate: u32) {
    let mut rig = Rig::new(48000, vec![constant_overlay(rate, 1.0)]);
    rig.play(0);
    rig.read(3000);
    rig.swap(vec![constant_overlay(rate, 0.5)]);
    let out = left(&rig.read(1024));
    // 補正後と補正前の和 (0.75) の係数が、480 フレームで 1.0 から 0.5 へ線形に変わる。 リサンプラーの揺れを許す。
    let limit = 0.75 * 0.5 / 480.0 + 1e-3;
    for k in 0..480 {
        let step = (out[k + 1] - out[k]).abs();
        assert!(step <= limit, "{rate} Hz step {k}: {step} > {limit}");
    }
    assert!((out[0] - 0.75).abs() < 1e-3, "{}", out[0]);
    assert!((out[900] - 0.375).abs() < 1e-3, "{}", out[900]);
}

#[test]
fn a2_a_gain_change_fades_the_uncorrected_stream_with_the_corrected_one() {
    assert_gain_change_is_smooth(48000);
}

#[test]
fn a2_a_gain_change_fades_the_resampled_uncorrected_stream_with_the_corrected_one() {
    assert_gain_change_is_smooth(44100);
}

// ---- 聞こえなくなった補正前の流れが、切り替えの窓を開けたままにしない ----

/// 44100 Hz の補正前を重ねたトラック (係数 `gain`。 補正後 0.5、補正前 0.25)。
fn resampled_overlay(gain: f32) -> TrackPlayback {
    with_mix(
        with_uncorrected(
            track(1, vec![0.5; 44100], 1, 44100),
            vec![0.25; 44100],
            CompareRoute::Overlay,
        ),
        TrackMix {
            left_gain: gain,
            right_gain: gain,
            ..TrackMix::UNITY
        },
    )
}

#[test]
fn a2_muting_and_unmuting_a_resampled_overlay_always_adopts_the_next_snapshot() {
    let mut stuck = Vec::new();
    // 再生位置を変えて、切り替えの窓が入力のどこで終わっても、次のスナップショットが採用されること。
    for k in 0..40 {
        let mut rig = Rig::new(48000, vec![resampled_overlay(1.0)]);
        rig.play(0);
        rig.read(3000 + k * 37);
        rig.swap(vec![resampled_overlay(0.0)]);
        rig.read(4096);
        rig.swap(vec![resampled_overlay(1.0)]);
        let out = left(&rig.read(4096));
        if out[4000] < 0.5 {
            stuck.push((k, out[4000]));
        }
    }
    assert!(stuck.is_empty(), "unmute not adopted at {stuck:?}");
}

// ---- A3: 左右で比較 (補正前を左、補正後を右) ----

/// 補正後の係数 (左 0.5、右 0.25)。 パンを使わない係数で、左右が違うので、どちらのチャンネルの係数を掛けたか分かる。
fn split_mix() -> TrackMix {
    TrackMix {
        left_gain: 0.5,
        right_gain: 0.25,
        ..TrackMix::UNITY
    }
}

#[test]
fn a3_split_sends_the_uncorrected_stereo_stream_to_the_left_and_the_corrected_one_to_the_right() {
    // 補正後 (l, r) = (0.5, 0.25), (-0.5, 0.75), (1.0, -0.5), (0.0, 0.125)
    let corrected = with_mix(
        track(
            1,
            vec![0.5, 0.25, -0.5, 0.75, 1.0, -0.5, 0.0, 0.125],
            2,
            48000,
        ),
        split_mix(),
    );
    // 補正前 (l, r) = (0.75, -0.25), (0.25, 0.25), (-1.0, 0.5), (0.5, 0.0)
    let split = with_uncorrected(
        corrected,
        vec![0.75, -0.25, 0.25, 0.25, -1.0, 0.5, 0.5, 0.0],
        CompareRoute::Split,
    );
    let mut rig = Rig::new(48000, vec![split]);
    rig.play(0);
    let out = rig.read(4);
    // 左 = (補正前の左 + 補正前の右) × 0.5 × 左の係数 (0.5)
    assert_eq!(bits(&left(&out)), bits(&[0.125, 0.125, -0.125, 0.125]));
    // 右 = (補正後の左 + 補正後の右) × 0.5 × 右の係数 (0.25)
    assert_eq!(
        bits(&right(&out)),
        bits(&[0.09375, 0.03125, 0.0625, 0.015625])
    );
}

#[test]
fn a3_split_gives_a_mono_track_different_left_and_right_values() {
    let corrected = with_mix(mono_track(1, vec![0.5, -0.25, 0.75, 0.125]), split_mix());
    let split = with_uncorrected(corrected, vec![0.25, 0.5, -0.5, 1.0], CompareRoute::Split);
    let mut rig = Rig::new(48000, vec![split]);
    rig.play(0);
    let out = rig.read(4);
    // 左 = 補正前 × 0.5、右 = 補正後 × 0.25
    assert_eq!(bits(&left(&out)), bits(&[0.125, 0.25, -0.25, 0.5]));
    assert_eq!(bits(&right(&out)), bits(&[0.125, -0.0625, 0.1875, 0.03125]));
}

/// 補正後 `corrected` (係数 `split_mix`) と補正前 `uncorrected` を `Split` で流した出力が、同じ操作で
/// 「補正後だけ」「補正前だけ」を `Off` で流した (係数は 1.0) 出力の、チャンネルを平均して係数を掛けた値になること。
/// 補正前だけ・補正後だけの出力はリサンプラーを通した値なので、リサンプルするトラックの値の確かめにもなる。
fn check_split(
    corrected: TrackPlayback,
    uncorrected: Vec<f32>,
    scenario: impl Fn(&mut Rig) -> Vec<f32>,
) {
    let unit = |mut track: TrackPlayback| {
        track.mix = TrackMix {
            left_gain: 1.0,
            right_gain: 1.0,
            ..corrected.mix
        };
        track
    };
    let output_rate = 48000;
    let corrected_alone = scenario(&mut Rig::new(output_rate, vec![unit(corrected.clone())]));
    let uncorrected_alone = scenario(&mut Rig::new(output_rate, {
        let mut alone = unit(corrected.clone());
        alone.segments = crate::test_support::whole_segments(
            uncorrected.clone(),
            corrected.channels(),
            corrected.sample_rate(),
        );
        vec![alone]
    }));
    let mut mixed = corrected.clone();
    mixed.mix = TrackMix {
        left_gain: 0.5,
        right_gain: 0.25,
        ..corrected.mix
    };
    let both = scenario(&mut Rig::new(
        output_rate,
        vec![with_uncorrected(mixed, uncorrected, CompareRoute::Split)],
    ));
    let mono = |stream: &[f32]| -> Vec<f32> {
        left(stream)
            .iter()
            .zip(right(stream))
            .map(|(l, r)| (l + r) * 0.5)
            .collect()
    };
    let expected_left: Vec<f32> = mono(&uncorrected_alone).iter().map(|v| v * 0.5).collect();
    let expected_right: Vec<f32> = mono(&corrected_alone).iter().map(|v| v * 0.25).collect();
    assert!(
        expected_left.iter().any(|value| value.abs() > 1e-3),
        "silent uncorrected side"
    );
    assert!(
        expected_right.iter().any(|value| value.abs() > 1e-3),
        "silent corrected side"
    );
    for (name, actual, expected) in [
        ("left", left(&both), expected_left),
        ("right", right(&both), expected_right),
    ] {
        assert_eq!(actual.len(), expected.len());
        for (index, (a, e)) in actual.iter().zip(&expected).enumerate() {
            assert!(
                (a - e).abs() <= TOLERANCE,
                "{name} sample {index}: {a} vs {e}"
            );
        }
    }
}

#[test]
fn a3_split_reads_the_streams_with_the_same_offset_and_fades() {
    check_split(
        with_mix(mono_track(1, ramp(600, 0.001)), busy_mix()),
        ramp(600, -0.0007),
        play_and_read(800),
    );
    let stereo = |scale: f32| -> Vec<f32> {
        (0..600)
            .flat_map(|i| [(i + 1) as f32 * scale, -((i + 1) as f32) * scale * 0.5])
            .collect()
    };
    check_split(
        with_mix(track(1, stereo(0.001), 2, 48000), busy_mix()),
        stereo(-0.0007),
        play_and_read(800),
    );
}

#[test]
fn a3_split_keeps_the_streams_aligned_after_a_seek() {
    check_split(
        with_mix(mono_track(1, ramp(2000, 0.0005)), busy_mix()),
        ramp(2000, -0.0003),
        |rig| {
            rig.play(0);
            let mut out = rig.read(700);
            rig.send(TransportCommand::Seek(900));
            out.extend(rig.read(700));
            out
        },
    );
}

#[test]
fn a3_split_resamples_a_mono_track_before_routing_it() {
    let corrected = with_mix(
        track(1, sine(44100, 1000.0, 0.5, 4000), 1, 44100),
        busy_mix(),
    );
    let uncorrected = sine(44100, 330.0, 0.25, 4000);
    check_split(corrected.clone(), uncorrected.clone(), play_and_read(3000));
    // 左右は違う値 (補正前は左だけ、補正後は右だけ)
    let split = with_uncorrected(corrected, uncorrected, CompareRoute::Split);
    let mut rig = Rig::new(48000, vec![split]);
    rig.play(0);
    let out = rig.read(3000);
    let differing = left(&out)
        .iter()
        .zip(right(&out))
        .filter(|(l, r)| (**l - *r).abs() > 1e-3)
        .count();
    assert!(differing > 1000, "{differing}");
}

#[test]
fn a3_split_resamples_a_stereo_track_with_a_seek() {
    let stereo = |frequency: f64| -> Vec<f32> {
        sine(44100, frequency, 0.4, 6000)
            .into_iter()
            .flat_map(|value| [value, -value * 0.5])
            .collect()
    };
    check_split(
        with_mix(track(1, stereo(800.0), 2, 44100), busy_mix()),
        stereo(300.0),
        |rig| {
            rig.play(0);
            let mut out = rig.read(1500);
            rig.send(TransportCommand::Seek(2000));
            out.extend(rig.read(2500));
            out
        },
    );
}

#[test]
fn a3_split_does_not_change_the_other_tracks() {
    let split_vocal = || {
        with_uncorrected(
            with_mix(mono_track(1, ramp(600, 0.001)), split_mix()),
            ramp(600, -0.0007),
            CompareRoute::Split,
        )
    };
    let karaoke = || {
        with_mix(
            track(2, ramp(1400, 0.0002), 2, 48000),
            TrackMix {
                left_gain: 0.75,
                right_gain: 0.5,
                ..TrackMix::UNITY
            },
        )
    };
    let read = |tracks: Vec<TrackPlayback>| {
        let mut rig = Rig::new(48000, tracks);
        rig.play(0);
        rig.read(700)
    };
    let all = read(vec![split_vocal(), karaoke()]);
    let vocal = read(vec![split_vocal()]);
    let others = read(vec![karaoke()]);
    assert_sum(&left(&all), &left(&vocal), &left(&others));
    assert_sum(&right(&all), &right(&vocal), &right(&others));
    // カラオケだけの出力は、比較の機能のない今までの足し方と同じ (左 0.75 倍、右 0.5 倍)
    let stereo_ramp = ramp(1400, 0.0002);
    let expected_left: Vec<f32> = (0..700).map(|i| stereo_ramp[2 * i] * 0.75).collect();
    let expected_right: Vec<f32> = (0..700).map(|i| stereo_ramp[2 * i + 1] * 0.5).collect();
    assert_sum(&left(&others), &expected_left, &[0.0; 700]);
    assert_sum(&right(&others), &expected_right, &[0.0; 700]);
}

/// 補正後 0.5、補正前 0.25 の `Split` のトラック (係数 `gain`)。
fn constant_split(rate: u32, gain: f32) -> TrackPlayback {
    let mut split = constant_overlay(rate, gain);
    split.compare = CompareRoute::Split;
    split
}

/// `Split` のトラックの係数を 1.0 から 0.5 へ変えたとき、切り替えの間も、左 (補正前) は 0.25 × 係数、右 (補正後) は
/// 0.5 × 係数のまま、段差なく変わること。
fn assert_split_gain_change_is_smooth(rate: u32) {
    let mut rig = Rig::new(48000, vec![constant_split(rate, 1.0)]);
    rig.play(0);
    let before = rig.read(3000);
    assert!((left(&before)[2999] - 0.25).abs() < 1e-3);
    assert!((right(&before)[2999] - 0.5).abs() < 1e-3);
    rig.swap(vec![constant_split(rate, 0.5)]);
    let out = rig.read(1024);
    let (lefts, rights) = (left(&out), right(&out));
    for k in 0..480 {
        let progress = k as f32 / 480.0;
        let gain = 1.0 - 0.5 * progress;
        assert!(
            (lefts[k] - 0.25 * gain).abs() < 2e-3,
            "{rate} Hz left {k}: {}",
            lefts[k]
        );
        assert!(
            (rights[k] - 0.5 * gain).abs() < 2e-3,
            "{rate} Hz right {k}: {}",
            rights[k]
        );
    }
    assert!((lefts[900] - 0.125).abs() < 1e-3, "{}", lefts[900]);
    assert!((rights[900] - 0.25).abs() < 1e-3, "{}", rights[900]);
}

#[test]
fn a3_a_gain_change_keeps_the_routing_while_it_fades() {
    assert_split_gain_change_is_smooth(48000);
}

#[test]
fn a3_a_gain_change_keeps_the_routing_of_a_resampled_track_while_it_fades() {
    assert_split_gain_change_is_smooth(44100);
}
