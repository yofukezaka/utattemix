//! モデルの前後の音の計算。 モデルの代わりに、決まった計算をする偽物を使う。

use std::convert::Infallible;
use std::f64::consts::TAU;
use std::panic::{AssertUnwindSafe, catch_unwind};

use vox_dsp::{ComplexStft, reflect_pad};
use vox_model::SEPARATION_MODELS;
use vox_separator::convert::{from_model_output, make_stems, sanitize, to_model_input};
use vox_separator::layout::{ModelLayout, OutputMeaning, TensorOrder, layout_for};
use vox_separator::pipeline::{SeparateError, segment_count, separate_stereo};
use vox_testkit::{noise, sine_with_phase};

const DISTILLED: &str = "melband-roformer-distilled-1";
const FULL: &str = "melband-roformer-full-1";

/// 窓の長さ 2048 の 46 番目のビンに、ちょうど乗る周波数。
const BIN_46_HZ: f64 = 46.0 * 44100.0 / 2048.0;

fn layout(id: &str) -> &'static ModelLayout {
    let found = layout_for(id);
    assert!(found.is_some(), "no layout for {id}");
    found.unwrap()
}

/// 何も変えないモデルの出力。 マスクなら 1+0i、スペクトルなら入力そのもの。
fn identity(id: &str, input: Vec<f32>) -> Vec<f32> {
    if id == DISTILLED {
        [1.0, 0.0].repeat(input.len() / 2)
    } else {
        input
    }
}

fn separate(
    mix: &[Vec<f32>; 2],
    id: &str,
    mut model: impl FnMut(Vec<f32>) -> Vec<f32>,
) -> [Vec<f32>; 2] {
    let mut run = |input| Ok::<_, Infallible>(model(input));
    let vocals = separate_stereo(mix, layout(id), &mut run, &mut || {}).expect("the fake model");
    assert_eq!(vocals[0].len(), mix[0].len(), "{id} left length");
    assert_eq!(vocals[1].len(), mix[1].len(), "{id} right length");
    vocals
}

fn stereo_noise(frames: usize) -> [Vec<f32>; 2] {
    [noise(1, 0.5, frames), noise(2, 0.5, frames)]
}

fn worst_difference(actual: &[f32], expected: &[f32]) -> f32 {
    assert_eq!(actual.len(), expected.len());
    actual
        .iter()
        .zip(expected)
        .map(|(a, b)| (a - b).abs())
        // NaN を見逃さないように、max でなく順序の比較で畳む
        .fold(0.0, |worst, d| if d <= worst { worst } else { d })
}

fn assert_close(actual: &[Vec<f32>; 2], expected: &[Vec<f32>; 2], tolerance: f32, label: &str) {
    for channel in 0..2 {
        let worst = worst_difference(&actual[channel], &expected[channel]);
        assert!(worst <= tolerance, "{label} channel {channel}: {worst}");
    }
}

#[test]
fn layouts_hold_the_names_shapes_and_sizes_of_the_two_models() {
    let distilled = layout(DISTILLED);
    assert_eq!(distilled.id, DISTILLED);
    assert_eq!(distilled.input_name, "stft_repr");
    assert_eq!(distilled.output_name, "masks");
    assert_eq!(distilled.order, TensorOrder::BinChannelFrame);
    assert_eq!(distilled.output, OutputMeaning::Mask);
    assert_eq!(distilled.shape(), [1, 2050, 1100, 2]);
    assert_eq!(distilled.segment, 484_659);
    assert_eq!(distilled.step(), 440_599);
    assert_eq!(distilled.fade(), 48_465);
    assert_eq!(distilled.frames(), 1100);

    let full = layout(FULL);
    assert_eq!(full.id, FULL);
    assert_eq!(full.input_name, "mix_spec");
    assert_eq!(full.output_name, "stems_spec");
    assert_eq!(full.order, TensorOrder::ChannelPartBinFrame);
    assert_eq!(full.output, OutputMeaning::Spectrum);
    assert_eq!(full.shape(), [1, 4, 1025, 801]);
    assert_eq!(full.segment, 352_800);
    assert_eq!(full.step(), 320_727);
    assert_eq!(full.fade(), 35_280);
    assert_eq!(full.frames(), 801);
}

#[test]
fn tensor_index_follows_the_axis_order_of_each_model() {
    assert_eq!(layout(DISTILLED).tensor_index(1, 1, 2), (6604, 6605));
    assert_eq!(layout(FULL).tensor_index(1, 1, 2), (1_642_853, 2_463_878));
}

#[test]
fn every_model_in_the_list_has_a_layout() {
    assert!(!SEPARATION_MODELS.is_empty());
    for model in SEPARATION_MODELS {
        assert_eq!(layout_for(model.id).map(|found| found.id), Some(model.id));
    }
    assert_eq!(layout_for("distilled"), None);
}

#[test]
fn segment_count_changes_from_one_to_two_and_three_at_the_exact_lengths() {
    let distilled = layout(DISTILLED);
    assert_eq!(segment_count(distilled, 1), 1);
    assert_eq!(segment_count(distilled, 396_539), 1);
    assert_eq!(segment_count(distilled, 396_540), 2);
    assert_eq!(segment_count(distilled, 837_138), 2);
    assert_eq!(segment_count(distilled, 837_139), 3);
    let full = layout(FULL);
    assert_eq!(segment_count(full, 1), 1);
    assert_eq!(segment_count(full, 288_654), 1);
    assert_eq!(segment_count(full, 288_655), 2);
}

#[test]
fn an_unchanged_model_gives_back_the_mix_at_the_ends_and_the_seams() {
    let frames = 1_000_000;
    let mix = stereo_noise(frames);
    // 区間の頭と終わりが曲の中に来る位置
    let seams: [(&str, &[usize]); 2] = [
        (DISTILLED, &[396_539, 440_599, 837_138]),
        (FULL, &[288_654, 320_727, 609_381, 930_108]),
    ];
    for (id, seams) in seams {
        let vocals = separate(&mix, id, |input| identity(id, input));
        let around = seams.iter().flat_map(|&seam| [seam - 1, seam, seam + 1]);
        for index in [0, 1, frames - 2, frames - 1].into_iter().chain(around) {
            for channel in 0..2 {
                let difference = (vocals[channel][index] - mix[channel][index]).abs();
                assert!(difference <= 1e-4, "{id} {channel} {index}: {difference}");
            }
        }
        assert_close(&vocals, &mix, 1e-4, id);
    }
}

#[test]
fn songs_shorter_than_the_padding_or_a_segment_are_separated() {
    for id in [DISTILLED, FULL] {
        let segment = layout(id).segment;
        for frames in [1, 2, 1023, 1024, 1025, segment - 1, segment, segment + 1] {
            let mix = stereo_noise(frames);
            let vocals = separate(&mix, id, |input| identity(id, input));
            assert_close(&vocals, &mix, 1e-4, &format!("{id} {frames}"));
        }
    }
}

#[test]
fn silence_stays_silent() {
    for id in [DISTILLED, FULL] {
        for frames in [1000, layout(id).segment + 1] {
            let mix = [vec![0.0; frames], vec![0.0; frames]];
            let vocals = separate(&mix, id, |input| identity(id, input));
            assert_close(&vocals, &mix, 0.0, id);
        }
    }
}

#[test]
fn the_song_is_padded_by_reflection_before_it_is_cut_into_segments() {
    // 蒸留版の区間、進み、曲の前後に足す長さ (区間 − 進み)
    let (segment, step, pad) = (484_659, 440_599, 44_060);
    let stft = ComplexStft::new(2048, 441);
    // 足す長さより短い曲 (反射を繰り返す)、1 サンプル (無音を足す)、区間 2 つの曲
    for frames in [1, 1000, 500_000] {
        let mix = stereo_noise(frames);
        let mut inputs = Vec::new();
        separate(&mix, DISTILLED, |input| {
            inputs.push(input.clone());
            identity(DISTILLED, input)
        });
        assert_eq!(inputs.len(), if frames == 500_000 { 2 } else { 1 });
        for (channel, song) in mix.iter().enumerate() {
            let mut padded = reflect_pad(song, pad);
            padded.resize((inputs.len() - 1) * step + segment, 0.0);
            for (index, input) in inputs.iter().enumerate() {
                let cut = &padded[index * step..][..segment];
                let spectrum = stft.analyze(&reflect_pad(cut, 1024), 1100);
                let differing = spectrum
                    .iter()
                    .enumerate()
                    .filter(|&(element, value)| {
                        let (time, bin) = (element / 1025, element % 1025);
                        let real = ((2 * bin + channel) * 1100 + time) * 2;
                        (input[real], input[real + 1]) != (value.re, value.im)
                    })
                    .count();
                assert_eq!(differing, 0, "{frames} frames, segment {index}, {channel}");
            }
        }
    }
}

#[test]
fn after_segment_is_called_once_per_segment() {
    let mix = stereo_noise(400_000);
    let mut runs = 0;
    let mut finished = 0;
    let mut run = |input: Vec<f32>| {
        runs += 1;
        Ok::<_, Infallible>(identity(DISTILLED, input))
    };
    let result = separate_stereo(&mix, layout(DISTILLED), &mut run, &mut || finished += 1);
    assert!(result.is_ok());
    assert_eq!((runs, finished), (2, 2));
}

/// 左だけに `BIN_46_HZ` の振幅 0.5 の正弦波を置いた曲。 1 区間に収まる。
fn left_tone() -> [Vec<f32>; 2] {
    let frames = 100_000;
    [
        sine_with_phase(44100, BIN_46_HZ, 0.0, 0.5, frames),
        vec![0.0; frames],
    ]
}

/// 曲の両端の反射の影響を受けない範囲だけを比べる。
fn inner(signal: &[Vec<f32>; 2]) -> [Vec<f32>; 2] {
    std::array::from_fn(|c| signal[c][4096..signal[c].len() - 4096].to_vec())
}

#[test]
fn the_model_input_places_each_channel_where_its_layout_says() {
    // 時刻 200、ビン 46 の (左の実部, 左の虚部, 右の実部, 右の虚部) の位置
    let positions = [
        (DISTILLED, [202_800, 202_801, 205_000, 205_001], 4_510_000),
        (FULL, [37_046, 858_071, 1_679_096, 2_500_121], 3_284_100),
    ];
    for (id, [left_re, left_im, right_re, right_im], length) in positions {
        let mut captured = Vec::new();
        separate(&left_tone(), id, |input| {
            captured.clone_from(&input);
            identity(id, input)
        });
        assert_eq!(captured.len(), length, "{id}");
        // 周期のハン窓の和は 1024 なので、正弦波のビンの大きさは 0.5 × 1024 ÷ 2
        let magnitude = captured[left_re].hypot(captured[left_im]);
        assert!((magnitude - 256.0).abs() < 0.01, "{id}: {magnitude}");
        assert_eq!((captured[right_re], captured[right_im]), (0.0, 0.0), "{id}");
    }
}

#[test]
fn a_half_mask_halves_the_sound() {
    let mix = left_tone();
    let vocals = separate(&mix, DISTILLED, |input| [0.5, 0.0].repeat(input.len() / 2));
    let half = std::array::from_fn(|c| mix[c].iter().map(|v| v * 0.5).collect());
    assert_close(&vocals, &half, 1e-4, "half mask");
}

#[test]
fn an_imaginary_mask_advances_the_phase_by_90_degrees() {
    let mix = left_tone();
    let vocals = separate(&mix, DISTILLED, |input| [0.0, 1.0].repeat(input.len() / 2));
    let cosine = sine_with_phase(44100, BIN_46_HZ, TAU / 4.0, 0.5, mix[0].len());
    let expected = [cosine, vec![0.0; mix[1].len()]];
    assert_close(&inner(&vocals), &inner(&expected), 1e-3, "rotated");
}

#[test]
fn the_full_model_output_is_the_vocal_spectrum_itself() {
    let mix = left_tone();
    let silent = separate(&mix, FULL, |input| vec![0.0; input.len()]);
    let zeros = [vec![0.0; mix[0].len()], vec![0.0; mix[1].len()]];
    assert_close(&silent, &zeros, 0.0, "zero output");

    let halved = separate(&mix, FULL, |input| input.iter().map(|v| v * 0.5).collect());
    let half = std::array::from_fn(|c| mix[c].iter().map(|v| v * 0.5).collect());
    assert_close(&halved, &half, 1e-4, "halved output");
}

#[test]
fn a_model_output_with_a_nan_or_a_wrong_length_is_rejected() {
    let mix = stereo_noise(1000);
    let spoil: [fn(&mut Vec<f32>); 3] = [
        |output| output[12_345] = f32::NAN,
        |output| output.truncate(output.len() - 1),
        |output| output.push(0.0),
    ];
    for (case, spoil) in spoil.into_iter().enumerate() {
        let mut run = |mut output: Vec<f32>| {
            spoil(&mut output);
            Ok::<_, Infallible>(output)
        };
        let result = separate_stereo(&mix, layout(FULL), &mut run, &mut || {});
        assert!(
            matches!(result, Err(SeparateError::BadOutput(_))),
            "case {case}"
        );
    }
}

#[test]
fn a_model_failure_is_passed_through() {
    let mix = stereo_noise(1000);
    let mut run = |_| Err("out of memory");
    let result = separate_stereo(&mix, layout(FULL), &mut run, &mut || {});
    assert!(matches!(result, Err(SeparateError::Model("out of memory"))));
}

#[test]
fn an_empty_or_lopsided_mix_panics() {
    let layout = layout(DISTILLED);
    for mix in [
        [Vec::new(), Vec::new()],
        [vec![0.0; 2], vec![0.0; 1]],
        [vec![0.0; 1], vec![0.0; 2]],
    ] {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut run = |input| Ok::<_, Infallible>(identity(DISTILLED, input));
            separate_stereo(&mix, layout, &mut run, &mut || {}).is_ok()
        }));
        assert!(result.is_err(), "{} {}", mix[0].len(), mix[1].len());
    }
}

#[test]
fn sanitize_replaces_only_the_values_that_are_not_finite() {
    let mut samples = [1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -0.5];
    sanitize(&mut samples);
    assert_eq!(samples, [1.0, 0.0, 0.0, 0.0, 1e30, -0.5]);
}

#[test]
fn the_model_input_is_finite_and_bounded() {
    let samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, 0.5];
    let [left, right] = to_model_input(&samples, 44100, 1);
    let expected = [0.0, 0.0, 0.0, 65_536.0, -65_536.0, 0.5];
    assert_eq!(left, expected);
    assert_eq!(right, expected);
}

/// 原曲の形から、何も変えないモデルを通して、原曲の形のボーカルを作る。
fn through_identity(mix: &[f32], sample_rate: u32, channels: u16) -> Vec<f32> {
    let input = to_model_input(mix, sample_rate, channels);
    assert!(!input[0].is_empty(), "the model input is empty");
    let vocals = separate(&input, DISTILLED, |input| identity(DISTILLED, input));
    let frames = mix.len() / usize::from(channels);
    let output = from_model_output(&vocals, sample_rate, channels, frames);
    assert_eq!(output.len(), mix.len(), "{sample_rate} Hz, {channels} ch");
    output
}

#[test]
fn a_song_with_extreme_or_broken_samples_ends_with_finite_output() {
    for (sample_rate, channels) in [(44100, 2), (48000, 1), (384_000, 2)] {
        let mut mix = noise(3, 0.5, 20_000 * usize::from(channels));
        mix[10] = f32::NAN;
        mix[11] = f32::INFINITY;
        mix[12] = f32::NEG_INFINITY;
        mix[5000] = 1e30;
        mix[5001] = -f32::MAX;
        sanitize(&mut mix);
        let vocals = through_identity(&mix, sample_rate, channels);
        assert!(
            vocals.iter().all(|v| v.is_finite()),
            "{sample_rate} Hz, {channels} ch"
        );
        let stems = make_stems(&mix, &vocals);
        assert_eq!(stems.vocals.len(), mix.len());
        assert_eq!(stems.instrumental.len(), mix.len());
    }
}

#[test]
fn every_rate_and_channel_count_keeps_the_shape_of_the_original() {
    for sample_rate in [8000, 44100, 48000, 384_000] {
        for channels in [1u16, 2] {
            // 端数の出る長さ
            let frames = sample_rate as usize / 2 + 1;
            let mix = noise(4, 0.5, frames * usize::from(channels));
            let vocals = through_identity(&mix, sample_rate, channels);
            let stems = make_stems(&mix, &vocals);
            assert_eq!(stems.vocals.len(), mix.len());
            assert_eq!(stems.instrumental.len(), mix.len());
        }
    }
}

#[test]
fn the_model_input_covers_the_whole_song_at_44100_hz() {
    // 3 × 44100 ÷ 8000 = 16.5… の切り上げ
    let [left, right] = to_model_input(&[0.1, 0.2, 0.3], 8000, 1);
    assert_eq!((left.len(), right.len()), (17, 17));
    assert_eq!(
        to_model_input(&vec![0.0; 768_000], 384_000, 2)[0].len(),
        44_100
    );
}

#[test]
fn a_tone_keeps_its_position_through_the_rate_changes() {
    for sample_rate in [8000, 48000, 96_000, 384_000] {
        for channels in [1u16, 2] {
            let frames = sample_rate as usize;
            let tones =
                [0.0, 1.0].map(|phase| sine_with_phase(sample_rate, 1000.0, phase, 0.5, frames));
            let mix: Vec<f32> = (0..frames)
                .flat_map(|i| (0..usize::from(channels)).map(move |c| (i, c)))
                .map(|(i, c)| tones[c][i])
                .collect();
            let vocals = through_identity(&mix, sample_rate, channels);
            // 両端の 0.1 秒を除く
            let skip = frames / 10 * usize::from(channels);
            let inner = skip..mix.len() - skip;
            let power = |values: &mut dyn Iterator<Item = f64>| values.map(|v| v * v).sum::<f64>();
            let signal = power(&mut mix[inner.clone()].iter().map(|&v| f64::from(v)));
            let error = power(
                &mut inner
                    .clone()
                    .map(|i| f64::from(vocals[i]) - f64::from(mix[i])),
            );
            let decibels = 10.0 * (signal / error).log10();
            assert!(
                decibels >= 40.0,
                "{sample_rate} Hz, {channels} ch: {decibels} dB"
            );
        }
    }
}

#[test]
fn mono_is_duplicated_on_the_way_in_and_averaged_on_the_way_out() {
    let [left, right] = to_model_input(&[0.25, -0.5], 44100, 1);
    assert_eq!((left, right), (vec![0.25, -0.5], vec![0.25, -0.5]));
    let [left, right] = to_model_input(&[0.25, -0.5, 0.75, 1.0], 44100, 2);
    assert_eq!((left, right), (vec![0.25, 0.75], vec![-0.5, 1.0]));

    let vocals = [vec![0.25, 1.0], vec![0.75, -0.5]];
    assert_eq!(from_model_output(&vocals, 44100, 1, 2), [0.5, 0.25]);
    assert_eq!(
        from_model_output(&vocals, 44100, 2, 2),
        [0.25, 0.75, 1.0, -0.5]
    );
}

#[test]
fn the_instrumental_is_the_mix_minus_the_rounded_vocal_within_16_bits() {
    let mix = [0.5, 1.5, -1.5, 1.0, -1.0, 0.25];
    let vocals = [0.25, 0.0, 0.0, 0.0, 0.0, 1.5];
    let stems = make_stems(&mix, &vocals);
    assert_eq!(stems.vocals, [8192, 0, 0, 0, 0, 32767]);
    assert_eq!(
        stems.instrumental,
        [8192, 32767, -32768, 32767, -32768, -24575]
    );
}

#[test]
fn a_value_halfway_between_two_steps_rounds_to_the_even_one() {
    let step = 1.0 / 32768.0;
    let vocals = [0.5 * step, 1.5 * step, 2.5 * step, -1.5 * step, -2.0];
    let stems = make_stems(&[0.0; 5], &vocals);
    assert_eq!(stems.vocals, [0, 2, 2, -2, -32768]);
    assert_eq!(stems.instrumental, [0, -2, -2, 2, 32767]);
}

#[test]
fn the_two_outputs_add_up_to_the_mix_within_one_step() {
    let mix = noise(5, 0.9, 10_000);
    let vocals = noise(6, 0.09, 10_000);
    let stems = make_stems(&mix, &vocals);
    assert_eq!(stems.vocals.len(), mix.len());
    assert_eq!(stems.instrumental.len(), mix.len());
    for (i, &original) in mix.iter().enumerate() {
        let sum = (f64::from(stems.vocals[i]) + f64::from(stems.instrumental[i])) / 32768.0;
        let difference = (sum - f64::from(original)).abs();
        assert!(difference <= 1.0 / 32768.0, "{i}: {difference}");
    }
}
