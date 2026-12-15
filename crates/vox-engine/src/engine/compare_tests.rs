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

// ---- A4: 再生中の比較の切り替え ----
//
// 切り替えの間のトラックの出力は、「古い形と古い係数で出した音 × (1 − r) + 新しい形と新しい係数で出した音 × r」
// (r = 経過 ÷ 長さ。 経過 0 は古い音そのもの、長さ以上は新しい音そのもの)。 古い音・新しい音は、補正後と補正前の
// 流れを「補正後だけのトラック」に流して求めた (係数 1.0 の) 音に、形と係数を当てて組み立てる。

/// 切り替えを始める出力のフレーム。 256 フレームごとのコールバックの境から外れた位置にして、
/// 切り替えが 2 つのコールバックにまたがるようにする。
const SWITCH_AT: usize = 1000;

/// 切り替えのあとに読むフレーム数 (切り替えの長さ 480 より長い)。
const AFTER_FRAMES: usize = 1024;

/// 補正後と補正前の 2 つの音源 (トラックのサンプルレート `rate`、チャンネル数 `channels`)。
struct Scene {
    rate: u32,
    channels: u16,
    corrected: Vec<f32>,
    uncorrected: Vec<f32>,
}

fn scene(rate: u32, channels: u16) -> Scene {
    let make = |frequency: f64, amplitude: f64| -> Vec<f32> {
        let mono = sine(rate, frequency, amplitude, 6000);
        if channels == 2 {
            mono.into_iter()
                .flat_map(|value| [value, -value * 0.5])
                .collect()
        } else {
            mono
        }
    };
    Scene {
        rate,
        channels,
        corrected: make(1000.0, 0.5),
        uncorrected: make(330.0, 0.25),
    }
}

fn scene_mix(left_gain: f32, right_gain: f32) -> TrackMix {
    TrackMix {
        left_gain,
        right_gain,
        ..TrackMix::UNITY
    }
}

/// 出力の形 `compare` で流すトラック。 `Off` は補正前の列を持たない。
fn scene_track(scene: &Scene, compare: CompareRoute, mix: TrackMix) -> TrackPlayback {
    let base = with_mix(
        track(1, scene.corrected.clone(), scene.channels, scene.rate),
        mix,
    );
    if compare == CompareRoute::Off {
        base
    } else {
        with_uncorrected(base, scene.uncorrected.clone(), compare)
    }
}

type Stereo = (Vec<f32>, Vec<f32>);

/// 係数 1.0 の `Off` のトラックに `samples` を流し、出力のフレーム `SWITCH_AT` から `AFTER_FRAMES` フレームを
/// 読んだ (左, 右)。 `start` から再生を始めて、切り替えのあるリグと同じコールバックの区切りで読む。
fn stream_of(scene: &Scene, samples: &[f32], start: usize) -> Stereo {
    let mut rig = Rig::new(
        48000,
        vec![track(1, samples.to_vec(), scene.channels, scene.rate)],
    );
    rig.play(start as u64);
    if start < SWITCH_AT {
        rig.read(SWITCH_AT - start);
    }
    let out = rig.read(AFTER_FRAMES);
    (left(&out), right(&out))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Dest {
    Both,
    Left,
    Right,
}

/// 流れの値 `stream` を、足し先 `dest` と係数 `gains` で出力に当てた (左, 右)。 `Left`・`Right` は左右の平均。
fn routed(stream: &Stereo, dest: Dest, gains: (f32, f32)) -> Stereo {
    let count = stream.0.len();
    let mut out = (vec![0.0; count], vec![0.0; count]);
    for k in 0..count {
        let (l, r) = (stream.0[k], stream.1[k]);
        let mean = (l + r) * 0.5;
        match dest {
            Dest::Both => {
                out.0[k] = l * gains.0;
                out.1[k] = r * gains.1;
            }
            Dest::Left => out.0[k] = mean * gains.0,
            Dest::Right => out.1[k] = mean * gains.1,
        }
    }
    out
}

fn add(total: &mut Stereo, part: &Stereo) {
    for (a, b) in total.0.iter_mut().zip(&part.0) {
        *a += b;
    }
    for (a, b) in total.1.iter_mut().zip(&part.1) {
        *a += b;
    }
}

/// 形 `compare`、係数 `mix` のトラックの出力。 補正前の流れは、出力のフレーム `uncorrected_start` から読み始めたもの。
fn expected_output(
    scene: &Scene,
    compare: CompareRoute,
    mix: TrackMix,
    uncorrected_start: usize,
) -> Stereo {
    let gains = (mix.left_gain, mix.right_gain);
    let (corrected_dest, uncorrected_dest) = match compare {
        CompareRoute::Split => (Dest::Right, Dest::Left),
        _ => (Dest::Both, Dest::Both),
    };
    let mut total = routed(
        &stream_of(scene, &scene.corrected, 0),
        corrected_dest,
        gains,
    );
    if compare != CompareRoute::Off {
        let uncorrected = stream_of(scene, &scene.uncorrected, uncorrected_start);
        add(&mut total, &routed(&uncorrected, uncorrected_dest, gains));
    }
    total
}

/// 再生中に (`before` の形と係数) から (`after` の形と係数) へ差し替えたとき、出力が古い音から新しい音へ
/// 10 ms で線形に変わり、再生が止まらず位置が飛ばないこと。
fn assert_switch(
    scene: &Scene,
    before: (CompareRoute, TrackMix),
    after: (CompareRoute, TrackMix),
) -> Vec<f32> {
    let label = format!(
        "{} Hz x{}: {:?} -> {:?}",
        scene.rate, scene.channels, before.0, after.0
    );
    // 補正前の流れが新しく現れるときは、切り替えの位置から読み始める。 すでに流れているときは、続きから。
    let new_start = if before.0 == CompareRoute::Off {
        SWITCH_AT
    } else {
        0
    };
    let old = expected_output(scene, before.0, before.1, 0);
    let new = expected_output(scene, after.0, after.1, new_start);

    let mut rig = Rig::new(48000, vec![scene_track(scene, before.0, before.1)]);
    rig.play(0);
    rig.read(SWITCH_AT);
    rig.swap(vec![scene_track(scene, after.0, after.1)]);
    assert!(rig.is_playing(), "{label}: stopped");
    assert_eq!(rig.position(), SWITCH_AT as u64, "{label}: position jumped");
    let out = rig.read(AFTER_FRAMES);
    assert!(rig.is_playing(), "{label}: stopped");
    assert_eq!(
        rig.position(),
        (SWITCH_AT + AFTER_FRAMES) as u64,
        "{label}: position"
    );
    for (name, actual, old, new) in [
        ("left", left(&out), &old.0, &new.0),
        ("right", right(&out), &old.1, &new.1),
    ] {
        for t in 0..AFTER_FRAMES {
            let expected = match t {
                0 => old[t],
                480.. => new[t],
                _ => {
                    let ratio = t as f32 / 480.0;
                    old[t] * (1.0 - ratio) + new[t] * ratio
                }
            };
            assert!(
                (actual[t] - expected).abs() <= TOLERANCE,
                "{label}: {name} frame {t}: {} vs {expected} (old {}, new {})",
                actual[t],
                old[t],
                new[t]
            );
        }
    }
    out
}

const ALL_CHANGES: [(CompareRoute, CompareRoute); 6] = [
    (CompareRoute::Off, CompareRoute::Overlay),
    (CompareRoute::Overlay, CompareRoute::Off),
    (CompareRoute::Overlay, CompareRoute::Split),
    (CompareRoute::Split, CompareRoute::Overlay),
    (CompareRoute::Off, CompareRoute::Split),
    (CompareRoute::Split, CompareRoute::Off),
];

fn assert_every_change(scene: &Scene, before: TrackMix, after: TrackMix) {
    for (from, to) in ALL_CHANGES {
        assert_switch(scene, (from, before), (to, after));
    }
}

#[test]
fn a4_a_route_change_blends_the_old_and_new_outputs_linearly() {
    let mix = scene_mix(0.5, 0.25);
    assert_every_change(&scene(48000, 1), mix, mix);
}

#[test]
fn a4_a_route_change_of_a_resampled_track_blends_the_old_and_new_outputs_linearly() {
    let mix = scene_mix(0.5, 0.25);
    assert_every_change(&scene(44100, 1), mix, mix);
}

#[test]
fn a4_a_route_change_of_a_stereo_track_blends_the_old_and_new_outputs_linearly() {
    let mix = scene_mix(0.5, 0.25);
    assert_every_change(&scene(48000, 2), mix, mix);
    assert_every_change(&scene(44100, 2), mix, mix);
}

#[test]
fn a4_a_route_change_together_with_a_gain_change_blends_each_side_with_its_own_gains() {
    for rate in [48000, 44100] {
        assert_every_change(&scene(rate, 1), scene_mix(0.5, 0.25), scene_mix(0.75, 1.0));
    }
}

#[test]
fn a4_the_first_frame_is_the_old_output_and_the_frames_from_the_length_on_are_the_new_output() {
    let scene = scene(48000, 1);
    let mix = scene_mix(0.5, 0.25);
    let out = assert_switch(
        &scene,
        (CompareRoute::Off, mix),
        (CompareRoute::Overlay, mix),
    );
    let old = expected_output(&scene, CompareRoute::Off, mix, 0);
    let new = expected_output(&scene, CompareRoute::Overlay, mix, SWITCH_AT);
    // 古い音は補正後だけで、補正前は 0 を足さない。 ビット単位で同じ。
    assert_eq!(bits(&left(&out)[..1]), bits(&old.0[..1]));
    assert_eq!(bits(&right(&out)[..1]), bits(&old.1[..1]));
    // 480 フレーム目以降は新しい音だけ。 比較なしと同じ足し方 (補正後、補正前の順) なので、ビット単位で同じ。
    assert_eq!(bits(&left(&out)[480..]), bits(&new.0[480..]));
    assert_eq!(bits(&right(&out)[480..]), bits(&new.1[480..]));
}

#[test]
fn a4_a_resampled_split_track_that_is_muted_and_unmuted_sounds_in_both_channels_again() {
    let split = |gain: f32| {
        let mut split = resampled_overlay(gain);
        split.compare = CompareRoute::Split;
        split
    };
    let mut stuck = Vec::new();
    // 再生位置を変えて、切り替えの窓が入力のどこで終わっても、切り替えが終わり、次のスナップショットが採用されること。
    for k in 0..40 {
        let mut rig = Rig::new(48000, vec![split(1.0)]);
        rig.play(0);
        rig.read(3000 + k * 37);
        rig.swap(vec![split(0.0)]);
        rig.read(4096);
        assert!(rig.engine.switch.is_none(), "{k}: the mute did not finish");
        rig.swap(vec![split(1.0)]);
        let out = rig.read(4096);
        // 左は補正前 (0.25)、右は補正後 (0.5)。
        let (lefts, rights) = (left(&out), right(&out));
        if (lefts[4000] - 0.25).abs() > 1e-3 || (rights[4000] - 0.5).abs() > 1e-3 {
            stuck.push((k, lefts[4000], rights[4000]));
        }
        assert!(
            rig.engine.switch.is_none(),
            "{k}: the unmute did not finish"
        );
    }
    assert!(stuck.is_empty(), "unmute not adopted at {stuck:?}");
}

#[test]
fn a4_changing_only_the_split_flag_of_off_tracks_does_not_switch() {
    // 比較なしのとき、左右で比較の切り替えで作り直したスナップショットは、どのトラックも `Off` で中身も同じ。
    let off = |samples: Vec<f32>| with_mix(mono_track(1, samples), scene_mix(0.5, 0.25));
    let samples = ramp(3000, 0.0003);
    let rebuilt = off(samples.clone());
    assert!(!rebuilt.needs_crossfade(&off(samples.clone())));
    let mut rig = Rig::new(48000, vec![off(samples.clone())]);
    rig.play(0);
    let mut out = rig.read(700);
    rig.swap(vec![rebuilt]);
    assert!(rig.engine.switch.is_none(), "a switch started");
    out.extend(rig.read(1000));
    let mut reference = Rig::new(48000, vec![off(samples)]);
    reference.play(0);
    let expected = reference.read(700 + 1000);
    assert_eq!(bits(&out), bits(&expected));
}

#[test]
fn a4_the_uncorrected_resampler_of_a_removed_stream_is_released_when_the_switch_ends() {
    let scene = scene(44100, 1);
    let mix = scene_mix(0.5, 0.25);
    let mut rig = Rig::new(48000, vec![scene_track(&scene, CompareRoute::Overlay, mix)]);
    rig.play(0);
    rig.read(SWITCH_AT);
    assert_eq!(rig.engine.bank.active_count(), 2);
    rig.swap(vec![scene_track(&scene, CompareRoute::Off, mix)]);
    // 補正前の流れは、切り替えの間は消えていく音のために残す。
    assert!(rig.engine.switch.is_some());
    assert_eq!(rig.engine.bank.active_count(), 1);
    assert_eq!(rig.engine.bank.fading_count(), 1);
    rig.read(AFTER_FRAMES);
    assert!(rig.engine.switch.is_none());
    assert_eq!(rig.engine.bank.active_count(), 1);
    assert_eq!(rig.engine.bank.fading_count(), 0);
}

#[test]
fn a4_the_uncorrected_resampler_of_a_removed_stream_is_released_when_nothing_is_playing() {
    let scene = scene(44100, 1);
    let mix = scene_mix(0.5, 0.25);
    let mut rig = Rig::new(48000, vec![scene_track(&scene, CompareRoute::Overlay, mix)]);
    assert_eq!(rig.engine.bank.active_count(), 2);
    rig.swap(vec![scene_track(&scene, CompareRoute::Off, mix)]);
    assert!(rig.engine.switch.is_none());
    assert_eq!(rig.engine.bank.active_count(), 1);
    assert_eq!(rig.engine.bank.fading_count(), 0);
}

/// 44100 Hz の、補正後 0.5・補正前 0.25 のトラック。 `compare` が `Off` なら補正前の列を持たない。
fn resampled_with(compare: CompareRoute) -> TrackPlayback {
    let mut overlay = resampled_overlay(1.0);
    if compare == CompareRoute::Off {
        overlay.uncorrected = None;
    }
    overlay.compare = compare;
    overlay
}

#[test]
fn a4_a_redelivered_uncorrected_resampler_is_used_after_the_fade_out_ends() {
    let overlay = resampled_with(CompareRoute::Overlay);
    let mut rig = Rig::new(48000, vec![overlay.clone()]);
    rig.play(0);
    rig.read(SWITCH_AT);
    // 補正前をやめる。 切り替えの間、消えていく音のために古いリサンプラーが残る。
    rig.swap(vec![resampled_with(CompareRoute::Off)]);
    assert!(rig.engine.switch.is_some());
    // 切り替えが終わる前に、補正前をもう一度選ぶ (UI は、同じ鍵の新しいリサンプラーを送る)。
    rig.deliver_layer(&overlay, StreamLayer::Uncorrected, true, true);
    rig.swap_without_resamplers(vec![overlay]);
    let out = left(&rig.read(8192));
    assert!(rig.engine.switch.is_none(), "the switch did not finish");
    assert!(
        rig.engine.current.tracks[0].has_layer(StreamLayer::Uncorrected),
        "the next snapshot was never adopted"
    );
    assert!((out[8000] - 0.75).abs() < 1e-3, "{}", out[8000]);
}

#[test]
fn a4_an_overlay_off_overlay_round_trip_sounds_again() {
    let mut rig = Rig::new(48000, vec![resampled_with(CompareRoute::Overlay)]);
    rig.play(0);
    rig.read(SWITCH_AT);
    rig.swap(vec![resampled_with(CompareRoute::Off)]);
    let off = left(&rig.read(4096));
    assert!((off[4000] - 0.5).abs() < 1e-3, "{}", off[4000]);
    rig.swap(vec![resampled_with(CompareRoute::Overlay)]);
    let overlay = left(&rig.read(4096));
    assert!((overlay[4000] - 0.75).abs() < 1e-3, "{}", overlay[4000]);
}
