//! カラオケの解析の前処理。 12 kHz への変換と、音量のそろえ方。 行き先のサンプルレートを指定する変換
//! (`resample_to`) は、頭合わせが 32 kHz の音を作るのにも使う。

use vox_dsp::{INPUT_BUFFER_FRAMES, RESAMPLER_INPUT_LIMIT, StreamResampler};

use crate::AnalysisProgress;
use crate::karaoke_tuning::{LEVEL_BLOCK_SAMPLES, LEVEL_GATE_RATIO, LEVEL_TARGET_RMS};

/// カラオケの解析のサンプルレート (Hz)。
pub(crate) const KARAOKE_SAMPLE_RATE: u32 = 12_000;
/// 1 回の変換で作る出力のフレーム数。 区切りごとにキャンセルを確かめ、進捗を報告する。
const RESAMPLE_CHUNK_FRAMES: usize = 4096;

/// `resample_to` で 12 kHz にする。
pub(crate) fn resample_karaoke(
    pcm: &[f32],
    sample_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<Vec<f32>> {
    resample_to(pcm, sample_rate, KARAOKE_SAMPLE_RATE, progress)
}

/// 有限でないサンプルを 0 に、大きさを `RESAMPLER_INPUT_LIMIT` 以下にして、`output_rate` にする。 長さは
/// `ceil(入力の長さ × output_rate / sample_rate)`。 キャンセルなら `None`。 `output_rate` の入力は、
/// サンプルレートを変換せずに写す。 進捗は 0.0 から 1.0 を報告する。
pub(crate) fn resample_to(
    pcm: &[f32],
    sample_rate: u32,
    output_rate: u32,
    progress: &dyn AnalysisProgress,
) -> Option<Vec<f32>> {
    progress.report(0.0);
    if progress.is_cancelled() {
        return None;
    }
    // 同じサンプルレートの入力は変換を通らないので、`StreamResampler` に任せず、ここで値を収める。
    let bounded = |sample: f32| {
        if sample.is_finite() {
            sample.clamp(-RESAMPLER_INPUT_LIMIT, RESAMPLER_INPUT_LIMIT)
        } else {
            0.0
        }
    };
    if sample_rate == output_rate {
        let output = pcm.iter().map(|sample| bounded(*sample)).collect();
        progress.report(1.0);
        return Some(output);
    }
    let length =
        (pcm.len() as u64 * u64::from(output_rate)).div_ceil(u64::from(sample_rate)) as usize;
    let mut resampler = StreamResampler::new(sample_rate, output_rate, 1, INPUT_BUFFER_FRAMES);
    // 入力が尽きた後は 0 を足す (リサンプラーの遅れの分の出力を作るため)。
    let mut input = pcm.iter();
    let mut output = vec![0.0_f32; length];
    for (chunk, slots) in output.chunks_mut(RESAMPLE_CHUNK_FRAMES).enumerate() {
        if progress.is_cancelled() {
            return None;
        }
        resampler
            .render(
                slots.len(),
                |buffer, _| {
                    for slot in buffer {
                        *slot = input.next().map_or(0.0, |sample| bounded(*sample));
                    }
                },
                |offset, samples| slots[offset..offset + samples.len()].copy_from_slice(samples),
            )
            .expect("4096 フレームの出力に要る入力は、入力のバッファに収まる");
        progress.report(((chunk * RESAMPLE_CHUNK_FRAMES + slots.len()) as f64) / length as f64);
    }
    progress.report(1.0);
    Some(output)
}

/// 音量をそろえる倍率。 すべて無音なら 0。
///
/// 0.1 秒のブロックの RMS のうち、最大のブロックの 1% 以上のものだけの二乗平均の平方根を、
/// `LEVEL_TARGET_RMS` にする。 直流のずれは、ブロックごとにそのブロックの平均を引いてから測ることで除く
/// (曲全体の平均を引くと、後ろに無音が付いただけで平均が変わり、倍率が変わる)。
/// 和はすべて番号の順に 1 スレッドで足す。
pub(crate) fn level_gain(pcm_12k: &[f32]) -> f64 {
    // ブロックごとの (二乗和, サンプル数)。 末尾の半端なブロックは、ある分だけで数える。
    let blocks: Vec<(f64, usize)> = pcm_12k
        .chunks(LEVEL_BLOCK_SAMPLES)
        .map(|block| {
            let sum: f64 = block.iter().map(|sample| f64::from(*sample)).sum();
            let mean = sum / block.len() as f64;
            let squares = block
                .iter()
                .map(|sample| (f64::from(*sample) - mean).powi(2))
                .sum();
            (squares, block.len())
        })
        .collect();
    let rms = |(squares, count): (f64, usize)| (squares / count as f64).sqrt();
    let loudest = blocks.iter().copied().map(rms).fold(0.0, f64::max);
    if loudest == 0.0 {
        return 0.0;
    }
    let (squares, count) = blocks
        .iter()
        .copied()
        .filter(|block| rms(*block) >= LEVEL_GATE_RATIO * loudest)
        .fold((0.0, 0), |(squares, count), block| {
            (squares + block.0, count + block.1)
        });
    LEVEL_TARGET_RMS / rms((squares, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::test_support::{Cancelled, NoProgress};

    fn resample(pcm: &[f32], sample_rate: u32) -> Vec<f32> {
        resample_karaoke(pcm, sample_rate, &NoProgress).unwrap_or_default()
    }

    #[test]
    fn output_length_is_the_rounded_up_ratio_of_the_input_length() {
        // 44100 × 12000 ÷ 44100 = 12000。 1 フレーム増えると 12000.27… → 12001
        assert_eq!(resample(&vec![0.0; 44_100], 44_100).len(), 12_000);
        assert_eq!(resample(&vec![0.0; 44_101], 44_100).len(), 12_001);
        assert_eq!(resample(&[], 44_100).len(), 0);
        // 8000 Hz → 12 kHz は 1.5 倍。 3 フレーム → 4.5 → 5
        assert_eq!(resample(&[0.0; 3], 8000).len(), 5);
    }

    #[test]
    fn twelve_kilohertz_input_is_copied_with_non_finite_samples_as_zero() {
        let input = [
            0.25,
            f32::NAN,
            -0.5,
            f32::INFINITY,
            f32::NEG_INFINITY,
            0.125,
        ];
        let output = resample(&input, 12_000);
        assert_eq!(output, vec![0.25, 0.0, -0.5, 0.0, 0.0, 0.125]);
    }

    #[test]
    fn samples_beyond_the_limit_are_clamped_and_loud_sounds_are_kept() {
        // ±1 を少し超える音と、±65536 までの値は変えない
        let input = [
            1.5,
            -1.5,
            65_536.0,
            -65_536.0,
            65_537.0,
            -65_537.0,
            1e38,
            f32::MIN,
        ];
        let output = resample(&input, 12_000);
        assert_eq!(
            output,
            vec![
                1.5, -1.5, 65_536.0, -65_536.0, 65_536.0, -65_536.0, 65_536.0, -65_536.0
            ]
        );
    }

    #[test]
    fn huge_finite_samples_do_not_stop_the_resampling() {
        let mut input = vec![0.0_f32; 4800];
        input[1000..1100].fill(1e38);
        input[2000..2100].fill(f32::MIN);
        // リサンプラーの中の panic も、下のアサーションの失敗にする
        let result = std::panic::catch_unwind(|| resample(&input, 48_000));
        assert!(
            result.as_ref().is_ok_and(
                |output| output.len() == 1200 && output.iter().all(|sample| sample.is_finite())
            ),
            "変換できる: {}",
            result.is_ok()
        );
    }

    #[test]
    fn a_resampled_sine_matches_the_sine_at_twelve_kilohertz() {
        // 1 秒の 1000 Hz。 中央の 0.5 秒 (3000 サンプル目から 9000 の手前) を比べる
        let output = resample(&vox_testkit::sine(48_000, 1000.0, 0.5, 48_000), 48_000);
        assert_eq!(output.len(), 12_000);
        let expected = vox_testkit::sine(12_000, 1000.0, 0.5, 12_000);
        for i in 3000..9000 {
            assert!(
                (output[i] - expected[i]).abs() < 0.01,
                "{i}: {} != {}",
                output[i],
                expected[i]
            );
        }
    }

    #[test]
    fn a_sine_can_be_resampled_to_thirty_two_kilohertz() {
        // 1 秒の 1000 Hz。 中央の 0.5 秒 (8000 サンプル目から 24000 の手前) を比べる
        let input = vox_testkit::sine(48_000, 1000.0, 0.5, 48_000);
        let output = resample_to(&input, 48_000, 32_000, &NoProgress).unwrap_or_default();
        assert_eq!(output.len(), 32_000);
        let expected = vox_testkit::sine(32_000, 1000.0, 0.5, 32_000);
        for i in 8000..24_000 {
            assert!(
                (output[i] - expected[i]).abs() < 0.01,
                "{i}: {} != {}",
                output[i],
                expected[i]
            );
        }
    }

    #[test]
    fn input_already_at_the_output_rate_is_copied() {
        let input = [0.25, f32::NAN, -0.5, 1e38];
        let output = resample_to(&input, 32_000, 32_000, &NoProgress);
        assert_eq!(output, Some(vec![0.25, 0.0, -0.5, 65_536.0]));
    }

    #[test]
    fn resampling_reports_increasing_progress_to_the_end() {
        struct Recording(std::cell::RefCell<Vec<f64>>);

        impl AnalysisProgress for Recording {
            fn report(&self, fraction: f64) {
                self.0.borrow_mut().push(fraction);
            }

            fn is_cancelled(&self) -> bool {
                false
            }
        }

        let progress = Recording(std::cell::RefCell::new(Vec::new()));
        let _ = resample_karaoke(&vec![0.0; 48_000], 48_000, &progress);
        let reports = progress.0.into_inner();
        assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
        assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
        assert!(
            reports.windows(2).all(|pair| pair[0] <= pair[1]),
            "{reports:?}"
        );
        // 出力の 4096 フレームごとに報告する (12000 フレームは 3 回に分かれる)
        assert!(reports.len() >= 4, "{reports:?}");
    }

    #[test]
    fn a_cancelled_resampling_returns_none() {
        assert_eq!(resample_karaoke(&[0.0; 100], 48_000, &Cancelled), None);
        assert_eq!(resample_karaoke(&[0.0; 100], 12_000, &Cancelled), None);
    }

    /// `+amplitude` と `-amplitude` を交互に並べた列 (平均が 0、RMS が `amplitude`)。
    fn square(amplitude: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| if i % 2 == 0 { amplitude } else { -amplitude })
            .collect()
    }

    fn assert_gain(pcm: &[f32], expected: f64) {
        let gain = level_gain(pcm);
        assert!(
            (gain - expected).abs() <= expected * 1e-6,
            "{gain} != {expected}"
        );
    }

    #[test]
    fn gain_brings_the_rms_to_a_tenth() {
        assert_gain(&square(0.2, 2400), 0.5);
        assert_gain(&square(0.8, 2400), 0.125);
    }

    #[test]
    fn gain_ignores_a_direct_current_offset() {
        let shifted: Vec<f32> = square(0.2, 2400).iter().map(|x| x + 0.25).collect();
        assert_gain(&shifted, 0.5);
    }

    #[test]
    fn each_block_is_measured_around_its_own_mean() {
        // ずれの違う 2 つのブロック。 どちらも、自分の平均の周りの RMS は 0.2
        let mut pcm: Vec<f32> = square(0.2, 1200).iter().map(|x| x + 0.25).collect();
        pcm.extend(square(0.2, 1200).iter().map(|x| x - 0.25));
        assert_gain(&pcm, 0.5);
    }

    #[test]
    fn gain_is_weighted_by_the_length_of_the_last_partial_block() {
        // 1200 サンプルの ±0.5 と 600 サンプルの ±0.1: 二乗平均は (1200 × 0.25 + 600 × 0.01) ÷ 1800 = 0.17
        let mut pcm = square(0.5, 1200);
        pcm.extend(square(0.1, 600));
        assert_gain(&pcm, 0.1 / 0.17_f64.sqrt());
    }

    #[test]
    fn blocks_below_one_percent_of_the_loudest_block_are_not_counted() {
        // 最大のブロックの RMS は 0.5 なので、下限は 0.005
        let mut included = square(0.5, 1200);
        included.extend(square(0.0051, 1200));
        assert_gain(&included, 0.1 / ((0.25_f64 + 0.0051 * 0.0051) / 2.0).sqrt());
        let mut excluded = square(0.5, 1200);
        excluded.extend(square(0.0049, 1200));
        assert_gain(&excluded, 0.2);
    }

    #[test]
    fn silence_has_no_gain() {
        assert_eq!(level_gain(&[]), 0.0);
        assert_eq!(level_gain(&[0.0; 3000]), 0.0);
        // 一定の値は、ブロックの平均を引くと無音になる
        assert_eq!(level_gain(&[0.1; 3000]), 0.0);
    }
}
