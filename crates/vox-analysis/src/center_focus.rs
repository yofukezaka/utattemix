//! お手本の解析の前処理。 ステレオの声から、左右で同じ成分を残してモノラルにする (中央を残す「弱」)。

use rayon::prelude::*;
use vox_dsp::ComplexStft;

/// 「弱」をかけた後の曲全体の RMS が `(L+R)/2` より小さくても、かける上限 (dB)。 ちょうどならかける。
pub(crate) const MAX_DROP_DB: f64 = 10.0;

/// 44.1 kHz と 48 kHz の STFT の窓の長さ。
const BASE_WINDOW_LEN: usize = 4096;
/// 窓の長さを決める基準のサンプルレート。
const BASE_SAMPLE_RATE: f64 = 44100.0;
/// 出力の区切りの長さ (hop の何倍か)。
const BLOCK_HOPS: usize = 128;
/// まとめて並列にする区切りの数。 まとまりごとにキャンセルを確かめる。
const GROUP_BLOCKS: usize = 32;
/// φ の分母に足す値。
const DENOMINATOR_FLOOR: f64 = 1e-12;

/// 「弱」をかけたかどうかの結果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CenterFocus {
    /// 「弱」をかけた音を返したか。
    pub applied: bool,
    /// かけた後の曲全体の RMS が、`(L+R)/2` より何 dB 小さいか。 モノラル、3 チャンネル以上、
    /// `(L+R)/2` の RMS が 0 のときは `None`。
    pub drop_db: Option<f64>,
}

/// チャンネルを交互に並べたサンプルから、左右で同じ成分を残したモノラルの音を作る。
///
/// ステレオは、φ = 2Re(L·R*) ÷ (|L|² + |R|²) の分子と分母を周波数と時刻の 3×3 で平均し、
/// φ² × (L+R)/2 を逆変換する。 左右の両方がちょうど 0 (有限でない値は 0) のフレームが 10 ms 以上続く区間は、
/// 逆変換の後に 0 にする。 変換の丸めと窓の広がりが無音の区間に漏れると、漏れは音量に関係なく有声と判定されて、
/// 音符が早く始まるためである。 曲全体の RMS が `(L+R)/2` より `max_drop_db` を超えて小さくなるときと、
/// ステレオでないときは、全チャンネルの平均を返す。 有限でないサンプルは 0 とみなし、返す値はすべて有限。
/// 返すサンプルの数は入力のフレームの数 (チャンネル数で割り切れない端数は捨てる)。
/// 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す。
///
/// `stop` はステレオの 32 区切りごとの前に、ここまでに済んだ割合 (0.0 以上 1.0 未満) を渡して呼ぶ。
/// `true` を返すと、計算をやめて `None` を返す。
///
/// # Panics
///
/// `channels` が 0 のとき。
pub(crate) fn focus_center(
    samples: &[f32],
    channels: u16,
    sample_rate: u32,
    max_drop_db: f64,
    stop: &mut dyn FnMut(f64) -> bool,
) -> Option<(Vec<f32>, CenterFocus)> {
    assert!(channels > 0, "channels は 1 以上にしてください");
    let mix = average_channels(samples, usize::from(channels));
    if channels != 2 {
        let focus = CenterFocus {
            applied: false,
            drop_db: None,
        };
        return Some((mix, focus));
    }
    let mut focused = focus_stereo(samples, sample_rate, stop)?;
    keep_digital_silence(samples, sample_rate, &mut focused);
    let focus = decide(energy(&mix), energy(&focused), max_drop_db);
    Some((if focus.applied { focused } else { mix }, focus))
}

/// 全チャンネルの平均。 有限でないサンプルは 0 とし、平均が有限でないときも 0 にする。
fn average_channels(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels == 1 {
        return samples
            .iter()
            .map(|&sample| finite_or_zero(sample))
            .collect();
    }
    samples
        .chunks_exact(channels)
        .map(|frame| {
            let sum: f32 = frame.iter().map(|&sample| finite_or_zero(sample)).sum();
            finite_or_zero(sum / channels as f32)
        })
        .collect()
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// ステレオの `samples` で、左右の両方が 0 のフレームが 10 ms 以上 (ちょうどを含む) 続く区間を、同じ長さの
/// モノラルの `focused` でも 0 にする。
fn keep_digital_silence(samples: &[f32], sample_rate: u32, focused: &mut [f32]) {
    let is_long = |run: usize| run as u64 * 100 >= u64::from(sample_rate);
    // 直前まで続いている、0 のフレームの数。
    let mut run = 0;
    for (index, frame) in samples.as_chunks::<2>().0.iter().enumerate() {
        if frame.iter().all(|&sample| finite_or_zero(sample) == 0.0) {
            run += 1;
            continue;
        }
        if is_long(run) {
            focused[index - run..index].fill(0.0);
        }
        run = 0;
    }
    if is_long(run) {
        let len = focused.len();
        focused[len - run..].fill(0.0);
    }
}

/// サンプルの 2 乗の和。 先頭から順に足す。
fn energy(samples: &[f32]) -> f64 {
    samples.iter().fold(0.0, |sum, &sample| {
        sum + f64::from(sample) * f64::from(sample)
    })
}

/// `(L+R)/2` のエネルギー `before` と、「弱」の後のエネルギー `after` から、かけるかを決める。
fn decide(before: f64, after: f64, max_drop_db: f64) -> CenterFocus {
    let drop_db = (before > 0.0).then(|| 10.0 * (before / after).log10());
    CenterFocus {
        applied: drop_db.is_some_and(|drop| drop <= max_drop_db),
        drop_db,
    }
}

/// STFT の窓の長さ。 窓の時間の長さが 44.1 kHz と 48 kHz に近くなる 2 の累乗。
fn window_len(sample_rate: u32) -> usize {
    let octaves = (f64::from(sample_rate) / BASE_SAMPLE_RATE).log2().round();
    (BASE_WINDOW_LEN as f64 * 2f64.powi(octaves as i32)) as usize
}

/// ステレオの音の全体に「弱」をかける。 出力を区切りに分け、区切りごとに独立して計算する。
fn focus_stereo(
    samples: &[f32],
    sample_rate: u32,
    stop: &mut dyn FnMut(f64) -> bool,
) -> Option<Vec<f32>> {
    let window = window_len(sample_rate);
    let hop = window / 4;
    let stft = ComplexStft::new(window, hop);
    let len = samples.len() / 2;
    let block_count = len.div_ceil(BLOCK_HOPS * hop);
    let mut focused = Vec::with_capacity(len);
    for group in (0..block_count).step_by(GROUP_BLOCKS) {
        if stop(group as f64 / block_count as f64) {
            return None;
        }
        let blocks: Vec<Vec<f32>> = (group..block_count.min(group + GROUP_BLOCKS))
            .into_par_iter()
            .map(|block| focus_block(samples, &stft, window, block))
            .collect();
        focused.extend(blocks.into_iter().flatten());
    }
    Some(focused)
}

/// 出力の区切り `block` (サンプル [block × 128 × hop, (block + 1) × 128 × hop)) の「弱」の音。
///
/// 前後に窓の半分の 0 を足した座標で、枠 t は t × hop から始まり、枠の数は 1 + 長さ ÷ hop。
/// 区切りを覆う枠だけを逆変換する。 3×3 の平均のために、その前後 1 枠もスペクトルにする。
fn focus_block(samples: &[f32], stft: &ComplexStft, window: usize, block: usize) -> Vec<f32> {
    let hop = window / 4;
    let pad = window / 2;
    let len = samples.len() / 2;
    let frame_count = 1 + len / hop;
    let start = block * BLOCK_HOPS * hop;
    let end = len.min(start + BLOCK_HOPS * hop);
    // 区切りに掛かる枠 [first, last) と、スペクトルにする枠 [context_first, context_last)
    let first = (block * BLOCK_HOPS).saturating_sub(1);
    let last = frame_count.min((block + 1) * BLOCK_HOPS + 2);
    let context_first = first.saturating_sub(1);
    let context_last = frame_count.min(last + 1);
    let analyzed = context_last - context_first;

    let origin = context_first * hop;
    let segment_len = (analyzed - 1) * hop + window;
    let spectrum_of = |side: usize| {
        let segment: Vec<f32> = (origin..origin + segment_len)
            .map(|position| match position.checked_sub(pad) {
                Some(frame) if frame < len => finite_or_zero(samples[2 * frame + side]),
                _ => 0.0,
            })
            .collect();
        stft.analyze(&segment, analyzed)
    };
    let left = spectrum_of(0);
    let right = spectrum_of(1);

    // 升ごとの φ の分子と分母
    let cells: Vec<(f64, f64)> = left
        .iter()
        .zip(&right)
        .map(|(l, r)| {
            let (l_re, l_im) = (f64::from(l.re), f64::from(l.im));
            let (r_re, r_im) = (f64::from(r.re), f64::from(r.im));
            (
                2.0 * (l_re * r_re + l_im * r_im),
                l_re * l_re + l_im * l_im + r_re * r_re + r_im * r_im,
            )
        })
        .collect();

    let bins = stft.bin_count();
    let mut spectrum = Vec::with_capacity((last - first) * bins);
    for frame in first - context_first..last - context_first {
        let rows = frame.saturating_sub(1)..analyzed.min(frame + 2);
        for bin in 0..bins {
            let columns = bin.saturating_sub(1)..bins.min(bin + 2);
            let (mut numerator, mut denominator) = (0.0, 0.0);
            for row in rows.clone() {
                for cell in &cells[row * bins + columns.start..row * bins + columns.end] {
                    numerator += cell.0;
                    denominator += cell.1;
                }
            }
            // 端では、ある升だけの平均
            let count = (rows.len() * columns.len()) as f64;
            let coherence =
                ((numerator / count) / (denominator / count + DENOMINATOR_FLOOR)).clamp(0.0, 1.0);
            let index = frame * bins + bin;
            spectrum.push((left[index] + right[index]) * 0.5 * (coherence * coherence) as f32);
        }
    }

    let offset = first * hop;
    let signal = stft.synthesize(&mut spectrum, end + pad - offset);
    signal[start + pad - offset..]
        .iter()
        .map(|&sample| finite_or_zero(sample))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;
    use std::ops::Range;
    use std::panic::catch_unwind;

    use vox_dsp::ComplexStft;

    use super::*;

    const NOT_APPLIED: CenterFocus = CenterFocus {
        applied: false,
        drop_db: None,
    };

    /// 上限 10 dB で、キャンセルせずにかける。
    fn run(samples: &[f32], channels: u16, sample_rate: u32) -> (Vec<f32>, CenterFocus) {
        focus_center(samples, channels, sample_rate, 10.0, &mut |_| false)
            .expect("キャンセルしていない")
    }

    fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
        left.iter().zip(right).flat_map(|(&l, &r)| [l, r]).collect()
    }

    /// 正弦波の和。 `parts` は (周波数 Hz、振幅)。
    fn sines(sample_rate: u32, len: usize, parts: &[(f64, f64)]) -> Vec<f32> {
        (0..len)
            .map(|n| {
                let t = n as f64 / f64::from(sample_rate);
                parts
                    .iter()
                    .map(|&(frequency, amplitude)| amplitude * (2.0 * PI * frequency * t).sin())
                    .sum::<f64>() as f32
            })
            .collect()
    }

    /// 440 Hz の倍音を持つ音。 長さ 1 でも無音にならないように、0 になる最初の所を飛ばす。
    fn voiced(sample_rate: u32, len: usize) -> Vec<f32> {
        vox_testkit::voice(sample_rate, len + 10, 8, |_| 6900.0, |_| 0.3).split_off(10)
    }

    /// 左右で違う所と同じ所がある、300000 フレームの左と右。 雑音で、φ が枠ごとに変わる。
    fn uneven_pair() -> (Vec<f32>, Vec<f32>) {
        let common = vox_testkit::noise(1, 0.05, 300_000);
        let side = |seed, parts: &[(f64, f64)]| -> Vec<f32> {
            sines(48000, 300_000, parts)
                .into_iter()
                .zip(&common)
                .zip(vox_testkit::noise(seed, 0.05, 300_000))
                .map(|((tone, &shared), own)| tone + shared + own)
                .collect()
        };
        (
            side(2, &[(440.0, 0.3), (554.37, 0.2)]),
            side(3, &[(440.0, 0.25), (659.26, 0.2)]),
        )
    }

    fn max_difference(actual: &[f32], expected: &[f32]) -> f32 {
        assert_eq!(actual.len(), expected.len());
        actual
            .iter()
            .zip(expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max)
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    /// `signal` に含まれる周波数 `frequency` の正弦波の振幅 (直交する 2 つの正弦波との積から)。
    fn amplitude(signal: &[f32], sample_rate: u32, frequency: f64) -> f64 {
        let (mut sine, mut cosine) = (0.0_f64, 0.0_f64);
        for (n, &value) in signal.iter().enumerate() {
            let phase = 2.0 * PI * frequency * n as f64 / f64::from(sample_rate);
            sine += f64::from(value) * phase.sin();
            cosine += f64::from(value) * phase.cos();
        }
        2.0 * sine.hypot(cosine) / signal.len() as f64
    }

    fn level_db(signal: &[f32]) -> f64 {
        let sum: f64 = signal.iter().map(|&v| f64::from(v) * f64::from(v)).sum();
        10.0 * (sum / signal.len() as f64).log10()
    }

    /// 曲全体を一度に変換する、素朴な「弱」(48 kHz の値)。
    fn single_pass(left: &[f32], right: &[f32]) -> Vec<f32> {
        let (window, hop, pad, bins) = (4096, 1024, 2048, 2049);
        let stft = ComplexStft::new(window, hop);
        let frames = 1 + left.len() / hop;
        let spectrum_of = |signal: &[f32]| {
            let mut padded = vec![0.0_f32; pad];
            padded.extend_from_slice(signal);
            stft.analyze(&padded, frames)
        };
        let (l, r) = (spectrum_of(left), spectrum_of(right));
        let mut output = Vec::with_capacity(frames * bins);
        for t in 0..frames {
            for f in 0..bins {
                let (mut numerator, mut denominator, mut count) = (0.0_f64, 0.0_f64, 0.0_f64);
                for u in t.saturating_sub(1)..=(t + 1).min(frames - 1) {
                    for g in f.saturating_sub(1)..=(f + 1).min(bins - 1) {
                        let (a, b) = (l[u * bins + g], r[u * bins + g]);
                        let (a_re, a_im) = (f64::from(a.re), f64::from(a.im));
                        let (b_re, b_im) = (f64::from(b.re), f64::from(b.im));
                        numerator += 2.0 * (a_re * b_re + a_im * b_im);
                        denominator += a_re * a_re + a_im * a_im + b_re * b_re + b_im * b_im;
                        count += 1.0;
                    }
                }
                let phi = ((numerator / count) / (denominator / count + 1e-12)).clamp(0.0, 1.0);
                output.push((l[t * bins + f] + r[t * bins + f]) * 0.5 * (phi * phi) as f32);
            }
        }
        stft.synthesize(&mut output, left.len() + pad)
            .split_off(pad)
    }

    #[test]
    fn window_follows_the_rate() {
        for (rate, expected) in [
            (8000, 1024),
            (22050, 2048),
            (44100, 4096),
            (48000, 4096),
            (96000, 8192),
            (384_000, 32768),
        ] {
            assert_eq!(window_len(rate), expected, "{rate} Hz");
        }
    }

    #[test]
    fn drop_is_compared_with_the_limit() {
        assert_eq!(MAX_DROP_DB, 10.0);
        assert_eq!(
            decide(10.0, 1.0, 10.0),
            CenterFocus {
                applied: true,
                drop_db: Some(10.0)
            }
        );
        let over = decide(10.0001, 1.0, 10.0);
        assert!(!over.applied, "{over:?}");
        assert!(over.drop_db.is_some_and(|db| db > 10.0 && db < 10.001));
        assert_eq!(
            decide(1.0, 0.0, 10.0),
            CenterFocus {
                applied: false,
                drop_db: Some(f64::INFINITY)
            }
        );
        assert_eq!(decide(0.0, 0.0, 10.0), NOT_APPLIED);
    }

    #[test]
    fn identical_channels_come_back_unchanged() {
        let cases = [1, 100, 4095, 4096, 4097, 140_000]
            .map(|len| (48000, len))
            .into_iter()
            .chain([(8000, 40000), (384_000, 40000)]);
        for (rate, len) in cases {
            let voice = voiced(rate, len);

            let (output, focus) = run(&interleave(&voice, &voice), 2, rate);

            assert!(focus.applied, "{rate} Hz, {len}: {focus:?}");
            assert_eq!(output.len(), len, "{rate} Hz");
            let worst = max_difference(&output, &voice);
            assert!(worst < 1e-4, "{rate} Hz, {len}: {worst}");
        }
    }

    #[test]
    fn block_borders_match_a_single_pass() {
        let (left, right) = uneven_pair();

        let (output, focus) = run(&interleave(&left, &right), 2, 48000);

        assert!(focus.applied, "{focus:?}");
        let worst = max_difference(&output, &single_pass(&left, &right));
        assert!(worst < 1e-5, "{worst}");
    }

    #[test]
    fn wide_chorus_is_reduced_and_the_center_is_kept() {
        let left = sines(48000, 96000, &[(440.0, 0.3), (554.37, 0.3)]);
        let right = sines(48000, 96000, &[(440.0, 0.3), (659.26, 0.3)]);
        let input = interleave(&left, &right);
        let original = input.clone();
        let mix: Vec<f32> = left
            .iter()
            .zip(&right)
            .map(|(l, r)| (l + r) * 0.5)
            .collect();

        let (output, focus) = run(&input, 2, 48000);

        assert!(focus.applied, "{focus:?}");
        assert_eq!(output.len(), 96000);
        assert_eq!(input, original);
        let change = |frequency| {
            let middle = 24000..72000;
            20.0 * (amplitude(&output[middle.clone()], 48000, frequency)
                / amplitude(&mix[middle], 48000, frequency))
            .log10()
        };
        assert!(change(440.0).abs() < 1.0, "{}", change(440.0));
        assert!(change(554.37) <= -6.0, "{}", change(554.37));
        assert!(change(659.26) <= -6.0, "{}", change(659.26));

        // 上限より大きく小さくなるときは、(L+R)/2 をそのまま返す
        let (unfocused, strict) =
            focus_center(&input, 2, 48000, 1.0, &mut |_| false).expect("キャンセルしていない");
        assert!(!strict.applied, "{strict:?}");
        assert_eq!(strict.drop_db, focus.drop_db);
        assert_eq!(bits(&unfocused), bits(&mix));
    }

    #[test]
    fn one_sided_voice_is_not_focused() {
        let voice = voiced(48000, 48000);
        let silence = vec![0.0_f32; 48000];

        let (output, focus) = run(&interleave(&voice, &silence), 2, 48000);

        assert!(!focus.applied, "{focus:?}");
        let half: Vec<f32> = voice.iter().map(|sample| sample * 0.5).collect();
        assert_eq!(bits(&output), bits(&half));
    }

    #[test]
    fn opposite_phase_and_silence_have_no_drop() {
        let voice = voiced(48000, 10000);
        let inverted: Vec<f32> = voice.iter().map(|sample| -sample).collect();
        let silence = vec![0.0_f32; 10000];
        for (left, right) in [(&voice, &inverted), (&silence, &silence)] {
            let (output, focus) = run(&interleave(left, right), 2, 48000);

            assert_eq!(focus, NOT_APPLIED);
            assert_eq!(output, silence);
        }
    }

    #[test]
    fn mono_and_three_channels_are_averaged() {
        let (mono, focus) = run(&[0.1, -0.2, 0.3], 1, 48000);
        assert_eq!(bits(&mono), bits(&[0.1, -0.2, 0.3]));
        assert_eq!(focus, NOT_APPLIED);

        let (three, focus) = run(&[0.3, 0.6, 0.9], 3, 48000);
        assert_eq!(three.len(), 1);
        assert!((three[0] - 0.6).abs() < 1e-6, "{three:?}");
        assert_eq!(focus, NOT_APPLIED);
    }

    #[test]
    fn zero_channels_panic() {
        assert!(catch_unwind(|| run(&[0.0; 4], 0, 48000)).is_err());
    }

    #[test]
    fn the_decision_is_made_once_for_the_whole_song() {
        let mut left = sines(48000, 48000, &[(554.37, 0.3)]);
        let mut right = sines(48000, 48000, &[(659.26, 0.3)]);
        let center = sines(48000, 48000, &[(440.0, 0.9)]);
        left.extend_from_slice(&center);
        right.extend_from_slice(&center);

        let (output, focus) = run(&interleave(&left, &right), 2, 48000);

        assert!(focus.applied, "{focus:?}");
        assert_eq!(output.len(), 96000);
        let mix: Vec<f32> = left
            .iter()
            .zip(&right)
            .map(|(l, r)| (l + r) * 0.5)
            .collect();
        let change = level_db(&output[..40000]) - level_db(&mix[..40000]);
        assert!(change <= -6.0, "{change}");
    }

    #[test]
    fn non_finite_and_huge_samples_stay_finite() {
        let voice = voiced(48000, 20000);
        let base = interleave(&voice, &voice);
        let with = |values: &[(usize, f32)]| {
            let mut input = base.clone();
            for &(index, value) in values {
                input[index] = value;
            }
            input
        };
        let broken = [
            (100, f32::NAN),
            (5001, f32::INFINITY),
            (9000, f32::NEG_INFINITY),
        ];
        let zeroed = broken.map(|(index, _)| (index, 0.0));
        // 片方だけと、左右の両方 (平均の途中で無限大になる)
        let huge = [(12000, f32::MAX), (16000, f32::MAX), (16001, f32::MAX)];
        for extra in [&huge[..0], &huge[..]] {
            let dirty = with(&[&broken[..], extra].concat());
            let clean = with(&[&zeroed[..], extra].concat());

            let (output, focus) = run(&dirty, 2, 48000);
            let (expected, expected_focus) = run(&clean, 2, 48000);

            assert_eq!(output.len(), 20000);
            assert!(output.iter().all(|sample| sample.is_finite()));
            assert_eq!(bits(&output), bits(&expected));
            assert_eq!(focus, expected_focus);
        }
        for channels in [1, 3] {
            let (output, _) = run(&[f32::NAN, f32::INFINITY, f32::MAX], channels, 48000);
            assert_eq!(output.len(), 3 / usize::from(channels));
            assert!(output.iter().all(|sample| sample.is_finite()), "{output:?}");
        }
    }

    #[test]
    fn huge_samples_on_both_channels_keep_the_focus() {
        let voice = voiced(48000, 20000);
        let mut input = interleave(&voice, &voice);
        // フレーム 8000 の左右の両方。 `(L+R)/2` では平均の途中で無限大になって 0 になるが、「弱」には残る。
        for index in [16000, 16001] {
            input[index] = f32::MAX;
        }

        let (output, focus) = run(&input, 2, 48000);

        assert!(focus.applied, "{focus:?}");
        assert_eq!(output.len(), 20000);
        assert!(output.iter().all(|sample| sample.is_finite()));
    }

    /// `uneven_pair` の先頭 `len` フレームの、`silent` の範囲を左右とも 0 にした音。
    fn with_silence(len: usize, silent: Range<usize>) -> (Vec<f32>, Vec<f32>) {
        let (mut left, mut right) = uneven_pair();
        left.truncate(len);
        right.truncate(len);
        left[silent.clone()].fill(0.0);
        right[silent].fill(0.0);
        (left, right)
    }

    fn is_silent(samples: &[f32]) -> bool {
        samples.iter().all(|&sample| sample == 0.0)
    }

    #[test]
    fn ten_ms_of_digital_silence_stays_silent() {
        // 48000 Hz の 10 ms は 480 サンプル。 曲の途中、最初、最後。
        for silent in [10_000..10_480, 0..480, 19_520..20_000] {
            let (left, right) = with_silence(20_000, silent.clone());

            let (output, focus) = run(&interleave(&left, &right), 2, 48000);

            assert!(focus.applied, "{silent:?}: {focus:?}");
            assert!(is_silent(&output[silent.clone()]), "{silent:?}");
            // 区間の外は、式の値のまま。
            let mut expected = single_pass(&left, &right);
            expected[silent.clone()].fill(0.0);
            let worst = max_difference(&output, &expected);
            assert!(worst < 1e-5, "{silent:?}: {worst}");
        }
    }

    #[test]
    fn non_finite_samples_count_as_digital_silence() {
        let (left, right) = with_silence(20_000, 10_000..10_480);
        let mut input = interleave(&left, &right);
        input[2 * 10_100] = f32::NAN;
        input[2 * 10_200 + 1] = f32::INFINITY;

        let (output, _) = run(&input, 2, 48000);

        assert!(is_silent(&output[10_000..10_480]));
    }

    #[test]
    fn a_shorter_or_one_sided_silence_keeps_the_formula() {
        // 479 サンプルは 10 ms に満たない。
        let short = with_silence(20_000, 10_000..10_479);
        // 片方だけが 0。
        let (mut left_only, right) = with_silence(20_000, 0..0);
        left_only[10_000..10_480].fill(0.0);
        let (left, mut right_only) = with_silence(20_000, 0..0);
        right_only[10_000..10_480].fill(0.0);
        for (name, (left, right)) in [
            ("479", short),
            ("左だけ", (left_only, right)),
            ("右だけ", (left, right_only)),
        ] {
            let (output, focus) = run(&interleave(&left, &right), 2, 48000);

            assert!(focus.applied, "{name}: {focus:?}");
            assert!(!is_silent(&output[10_000..10_479]), "{name}");
            let worst = max_difference(&output, &single_pass(&left, &right));
            assert!(worst < 1e-5, "{name}: {worst}");
        }
    }

    #[test]
    fn the_drop_is_measured_after_the_silence_is_restored() {
        let (left, right) = with_silence(20_000, 10_000..10_480);

        let (output, focus) = run(&interleave(&left, &right), 2, 48000);

        let sum = |samples: &[f32]| -> f64 {
            samples
                .iter()
                .map(|&v| f64::from(v) * f64::from(v))
                .sum::<f64>()
        };
        let mix: Vec<f32> = left
            .iter()
            .zip(&right)
            .map(|(l, r)| (l + r) * 0.5)
            .collect();
        let expected = 10.0 * (sum(&mix) / sum(&output)).log10();
        assert!(
            focus
                .drop_db
                .is_some_and(|drop| (drop - expected).abs() < 1e-12),
            "{focus:?}、出力から求めた値 {expected}"
        );
    }

    #[test]
    fn silence_across_a_block_border_does_not_depend_on_threads() {
        // 48000 Hz の区切りは 128 × 1024 = 131072 フレーム。 その前後 240 サンプルずつ。
        let (left, right) = with_silence(140_000, 130_832..131_312);
        let input = interleave(&left, &right);
        let with_threads = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| run(&input, 2, 48000))
        };

        let (single, _) = with_threads(1);
        let (many, _) = with_threads(4);

        assert!(is_silent(&single[130_832..131_312]));
        assert_eq!(bits(&single), bits(&many));
    }

    #[test]
    fn empty_and_partial_frames() {
        assert_eq!(run(&[], 2, 48000), (Vec::new(), NOT_APPLIED));

        // 端数の 5 つ目のサンプルは使わない
        let (output, focus) = run(&[0.5, 0.5, 0.25, 0.25, 0.9], 2, 48000);

        assert_eq!(output.len(), 2, "{focus:?}");
        let worst = max_difference(&output, &[0.5, 0.25]);
        assert!(worst < 1e-4, "{output:?}");
    }

    #[test]
    fn results_do_not_depend_on_threads() {
        let (left, right) = uneven_pair();
        let input = interleave(&left, &right);
        let with_threads = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| run(&input, 2, 48000))
        };

        let (single, single_focus) = with_threads(1);
        let (many, many_focus) = with_threads(4);

        assert_eq!(single.len(), 300_000);
        assert_eq!(bits(&single), bits(&many));
        assert_eq!(single_focus, many_focus);
    }

    #[test]
    fn stop_is_called_before_every_32_blocks() {
        // 8000 Hz の区切りは 128 × 256 = 32768 フレーム。 32 区切りと 1 フレーム
        let voice = voiced(8000, 32 * 32768 + 1);
        let input = interleave(&voice, &voice);
        let mut ratios = Vec::new();

        let (output, _) = focus_center(&input, 2, 8000, 10.0, &mut |done| {
            ratios.push(done);
            false
        })
        .expect("キャンセルしていない");

        assert_eq!(ratios, [0.0, 32.0 / 33.0]);
        let worst = max_difference(&output, &voice);
        assert!(worst < 1e-4, "{worst}");
        assert!(focus_center(&input, 2, 8000, 10.0, &mut |done| done > 0.0).is_none());
    }

    #[test]
    fn cancel_returns_none() {
        let voice = voiced(48000, 10000);

        let result = focus_center(&interleave(&voice, &voice), 2, 48000, 10.0, &mut |_| true);

        assert!(result.is_none());
    }
}
