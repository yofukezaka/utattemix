//! 44.1 kHz のステレオを区間に分けてモデルに通し、ボーカルを作る。
//!
//! 曲は長いので、曲の長さに比例する領域は入力とボーカルの和だけにする。 曲の前後に足す反射は
//! 添字で読み、区間の重みの合計は添字から求める。

use vox_dsp::{Complex32, ComplexStft, reflect_pad, reflected_sample};

use crate::layout::{BINS, HOP, ModelLayout, N_FFT, OutputMeaning};

/// 区間のスペクトルを作る前に、前後に反射で足すサンプル数。
const SPECTRUM_PAD: usize = N_FFT / 2;

/// 分離の失敗。
#[derive(Debug)]
pub enum SeparateError<E> {
    /// モデルの実行の失敗。
    Model(E),
    /// モデルの出力の長さが違うか、有限でない値がある。
    BadOutput(String),
}

/// 曲の前後に反射で足すサンプル数。
fn song_pad(layout: &ModelLayout) -> usize {
    layout.segment - layout.step()
}

/// `frames` サンプルの曲を分ける区間の数。
pub fn segment_count(layout: &ModelLayout, frames: usize) -> usize {
    let total = frames + 2 * song_pad(layout);
    total.saturating_sub(layout.segment).div_ceil(layout.step()) + 1
}

/// 区間の中の `position` 番目の重み。 両端で直線に 0 へ下げる。
fn segment_weight(layout: &ModelLayout, position: usize) -> f32 {
    let from_edge = position.min(layout.segment - 1 - position);
    (from_edge as f32 / (layout.fade() - 1) as f32).min(1.0)
}

/// `count` 個の区間のうち、反射を足した列の `position` 番目に掛かるものの重みの合計。
fn weight_sum(layout: &ModelLayout, count: usize, position: usize) -> f32 {
    let step = layout.step();
    let first = (position + 1).saturating_sub(layout.segment).div_ceil(step);
    let last = (position / step).min(count - 1);
    (first..=last)
        .map(|index| segment_weight(layout, position - index * step))
        .sum()
}

/// 1 区間を分ける。
fn separate_segment<E>(
    stft: &ComplexStft,
    segment: [Vec<f32>; 2],
    layout: &ModelLayout,
    run: &mut dyn FnMut(Vec<f32>) -> Result<Vec<f32>, E>,
) -> Result<[Vec<f32>; 2], SeparateError<E>> {
    let frames = layout.frames();
    let mut spectra =
        segment.map(|signal| stft.analyze(&reflect_pad(&signal, SPECTRUM_PAD), frames));
    let length = 4 * BINS * frames;

    let mut input = vec![0.0; length];
    for (channel, spectrum) in spectra.iter().enumerate() {
        for (frame, bins) in spectrum.as_chunks::<BINS>().0.iter().enumerate() {
            for (bin, value) in bins.iter().enumerate() {
                let (real, imaginary) = layout.tensor_index(channel, bin, frame);
                input[real] = value.re;
                input[imaginary] = value.im;
            }
        }
    }

    let output = run(input).map_err(SeparateError::Model)?;
    if output.len() != length {
        return Err(SeparateError::BadOutput(format!(
            "the model returned {} values instead of {length}",
            output.len()
        )));
    }
    if !output.iter().all(|value| value.is_finite()) {
        return Err(SeparateError::BadOutput(
            "the model returned a value that is not finite".to_owned(),
        ));
    }

    for (channel, spectrum) in spectra.iter_mut().enumerate() {
        for (frame, bins) in spectrum.as_chunks_mut::<BINS>().0.iter_mut().enumerate() {
            for (bin, target) in bins.iter_mut().enumerate() {
                let (real, imaginary) = layout.tensor_index(channel, bin, frame);
                let value = Complex32::new(output[real], output[imaginary]);
                *target = match layout.output {
                    OutputMeaning::Mask => *target * value,
                    OutputMeaning::Spectrum => value,
                };
            }
        }
    }

    Ok(spectra.map(|mut spectrum| {
        stft.synthesize(&mut spectrum, SPECTRUM_PAD + layout.segment)
            .split_off(SPECTRUM_PAD)
    }))
}

/// 44.1 kHz のステレオ `mix` (有限の値) からボーカルを作る。 `run` はモデルの入力を受けて出力を返す。
/// `after_segment` は区間を 1 つ終えるたびに呼ぶ。
///
/// # Panics
///
/// `mix` の左右の長さが違うか、0 のとき。
pub fn separate_stereo<E>(
    mix: &[Vec<f32>; 2],
    layout: &ModelLayout,
    run: &mut dyn FnMut(Vec<f32>) -> Result<Vec<f32>, E>,
    after_segment: &mut dyn FnMut(),
) -> Result<[Vec<f32>; 2], SeparateError<E>> {
    let frames = mix[0].len();
    assert!(
        frames > 0 && mix[1].len() == frames,
        "mix must hold two channels of the same non-zero length"
    );
    let pad = song_pad(layout);
    let count = segment_count(layout, frames);
    let stft = ComplexStft::new(N_FFT, HOP);
    let mut vocals = [vec![0.0; frames], vec![0.0; frames]];
    for index in 0..count {
        let start = index * layout.step();
        let segment = std::array::from_fn(|channel| {
            (start..start + layout.segment)
                .map(|position| reflected_sample(&mix[channel], pad, position))
                .collect()
        });
        let separated = separate_segment(&stft, segment, layout, run)?;
        // 区間のうち、曲の中にある範囲だけを足す
        let first = pad.saturating_sub(start);
        let end = (pad + frames - start).min(layout.segment);
        for (sum, signal) in vocals.iter_mut().zip(&separated) {
            for position in first..end {
                sum[start + position - pad] += signal[position] * segment_weight(layout, position);
            }
        }
        after_segment();
    }
    for sum in &mut vocals {
        for (frame, value) in sum.iter_mut().enumerate() {
            *value /= weight_sum(layout, count, pad + frame);
        }
    }
    Ok(vocals)
}
