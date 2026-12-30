//! 原曲の形 (レートとチャンネル数) とモデルの形の間の変換と、2 つの出力の作成。
//!
//! 原曲の形の音は交互に並べた列で、チャンネル数は 1 か 2。 モデルの形は 44.1 kHz のステレオ。

use vox_dsp::{INPUT_BUFFER_FRAMES, RESAMPLER_INPUT_LIMIT, StreamResampler};

const MODEL_SAMPLE_RATE: u32 = 44_100;
/// リサンプラーから 1 回に取り出すフレーム数。 要る入力がリサンプラーのバッファに収まる小ささにする。
const RESAMPLE_CHUNK_FRAMES: usize = 4096;
/// 16 bit の 1 段は 1 ÷ この値。
const PCM16_SCALE: f64 = 32_768.0;

/// 2 つの出力。 原曲と同じ形の 16 bit。
pub struct Stems {
    pub vocals: Vec<i16>,
    pub instrumental: Vec<i16>,
}

/// 有限でない値を 0 にする。
pub fn sanitize(interleaved: &mut [f32]) {
    for sample in interleaved {
        if !sample.is_finite() {
            *sample = 0.0;
        }
    }
}

/// モデルに渡す値。 有限でない値は 0 にし、大きすぎる値は後の計算があふれないように収める。
fn bounded(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-RESAMPLER_INPUT_LIMIT, RESAMPLER_INPUT_LIMIT)
    } else {
        0.0
    }
}

/// レートを変えて、頭をそろえた `frames` フレームを作る。 `read` は入力の n 番目のフレームを書き
/// (入力の終わりの後は 0)、`write` は出力の n 番目のフレームを受け取る。
fn resample(
    source_rate: u32,
    target_rate: u32,
    channels: u16,
    frames: usize,
    mut read: impl FnMut(usize, &mut [f32]),
    mut write: impl FnMut(usize, &[f32]),
) {
    let width = usize::from(channels);
    let mut resampler =
        StreamResampler::new(source_rate, target_rate, channels, INPUT_BUFFER_FRAMES);
    // 半フレームのずれも残さないように、入力の前に無音を足し、その分の出力を捨てる
    let (lead, skip) = resampler.alignment_frames();
    let total = skip + frames;
    let mut consumed: usize = 0;
    for start in (0..total).step_by(RESAMPLE_CHUNK_FRAMES) {
        resampler
            .render(
                RESAMPLE_CHUNK_FRAMES.min(total - start),
                |buffer, _| {
                    for frame in buffer.chunks_exact_mut(width) {
                        match consumed.checked_sub(lead) {
                            Some(index) => read(index, frame),
                            None => frame.fill(0.0),
                        }
                        consumed += 1;
                    }
                },
                |offset, samples| {
                    for (index, frame) in samples.chunks_exact(width).enumerate() {
                        if let Some(position) = (start + offset + index).checked_sub(skip) {
                            write(position, frame);
                        }
                    }
                },
            )
            .expect("the input for one chunk fits the input buffer");
    }
}

/// 原曲を 44.1 kHz のステレオにする。 モノラルは左右に同じ音を入れる。
pub fn to_model_input(interleaved: &[f32], sample_rate: u32, channels: u16) -> [Vec<f32>; 2] {
    let width = usize::from(channels);
    let frames = interleaved.len() / width;
    let length =
        (frames as u64 * u64::from(MODEL_SAMPLE_RATE)).div_ceil(u64::from(sample_rate)) as usize;
    let mut sides = [vec![0.0; length], vec![0.0; length]];
    let mut write = |index: usize, frame: &[f32]| {
        sides[0][index] = bounded(frame[0]);
        sides[1][index] = bounded(frame[width - 1]);
    };
    if sample_rate == MODEL_SAMPLE_RATE {
        for (index, frame) in interleaved.chunks_exact(width).enumerate() {
            write(index, frame);
        }
    } else {
        let read = |index: usize, slot: &mut [f32]| match interleaved
            .get(index * width..(index + 1) * width)
        {
            Some(frame) => slot.copy_from_slice(frame),
            None => slot.fill(0.0),
        };
        resample(
            sample_rate,
            MODEL_SAMPLE_RATE,
            channels,
            length,
            read,
            write,
        );
    }
    sides
}

/// 44.1 kHz のステレオのボーカルを、原曲のレートとチャンネル数の `frames` フレームにする。
/// モノラルは左右の平均。
pub fn from_model_output(
    vocals: &[Vec<f32>; 2],
    sample_rate: u32,
    channels: u16,
    frames: usize,
) -> Vec<f32> {
    let width = usize::from(channels);
    let mut interleaved = vec![0.0; frames * width];
    let read = |index: usize, slot: &mut [f32]| {
        let [left, right] =
            [0, 1].map(|channel: usize| vocals[channel].get(index).copied().unwrap_or(0.0));
        match slot {
            [mono] => *mono = (left + right) * 0.5,
            _ => slot.copy_from_slice(&[left, right]),
        }
    };
    if sample_rate == MODEL_SAMPLE_RATE {
        for (index, slot) in interleaved.chunks_exact_mut(width).enumerate() {
            read(index, slot);
        }
    } else {
        let write = |index: usize, frame: &[f32]| {
            interleaved[index * width..][..width].copy_from_slice(frame);
        };
        resample(
            MODEL_SAMPLE_RATE,
            sample_rate,
            channels,
            frames,
            read,
            write,
        );
    }
    interleaved
}

/// 最も近い整数 (真ん中は偶数) にして、16 bit の端に収める。
fn to_pcm16(sample: f64) -> i16 {
    (sample * PCM16_SCALE)
        .round_ties_even()
        .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
}

/// ボーカルと、原曲から丸めた後のボーカルを引いたカラオケを作る。 2 つを足すと原曲に戻るようにするため。
///
/// # Panics
///
/// `mix` と `vocals` の長さが違うとき。
pub fn make_stems(mix: &[f32], vocals: &[f32]) -> Stems {
    assert_eq!(
        mix.len(),
        vocals.len(),
        "mix and vocals must have the same length"
    );
    let vocals: Vec<i16> = vocals.iter().map(|&v| to_pcm16(f64::from(v))).collect();
    let instrumental = mix
        .iter()
        .zip(&vocals)
        .map(|(&original, &vocal)| to_pcm16(f64::from(original) - f64::from(vocal) / PCM16_SCALE))
        .collect();
    Stems {
        vocals,
        instrumental,
    }
}
