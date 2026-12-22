//! 書き出しの音の変換。 左右の平均、絶対値の最大、下げる量、16・24 bit の整数化とディザ。
//!
//! どれも、渡す区切りの大きさを変えても結果が変わらない。 サンプルの列はチャンネルを交互に並べた形とする。
//! 計算は f64 で行う。 f32 の値の 2^(N−1) 倍が正確に表せる。

use crate::random::splitmix_at;

/// ディザの乱数の種。 同じ内容と設定からいつも同じファイルになるように、固定する。
const DITHER_SEED: u64 = 0x7574_7461_7465_6D78;

/// 左右を交互に並べた列の、フレームごとの左右の平均を `out` の後ろに足す。 左右が同じ値なら、その値のまま。
///
/// `stereo` はフレームの単位で渡す (左右の間で切らない)。
pub fn mix_to_mono(stereo: &[f32], out: &mut Vec<f32>) {
    debug_assert!(stereo.len().is_multiple_of(2), "フレームの途中で切れている");
    out.extend(
        stereo
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[left, right]| ((f64::from(*left) + f64::from(*right)) / 2.0) as f32),
    );
}

/// 渡した範囲全体の、絶対値の最大。
#[derive(Default)]
pub struct PeakMeter {
    peak: f32,
}

impl PeakMeter {
    /// 範囲の続きを渡す。 有限でない値は数えない。
    pub fn push(&mut self, samples: &[f32]) {
        self.peak = samples
            .iter()
            .map(|x| x.abs())
            .filter(|x| x.is_finite())
            .fold(self.peak, f32::max);
    }

    /// ここまでに渡した値の、絶対値の最大。 何も渡していなければ 0。
    pub fn peak(&self) -> f32 {
        self.peak
    }
}

/// 音量を下げる量。 0.1 dB 単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attenuation {
    tenths_db: u32,
}

impl Attenuation {
    /// 最大 `peak` を 1.0 以下にする量。 `peak` が 1.0 以下 (または有限でない) なら下げない (`None`)。
    ///
    /// 量は、`peak` に係数をかけた f64 の積 (f32 に戻す前の値) が 1.0 以下になる、最も小さいもの。
    /// 積が 1.0 をわずかに超える量は、f32 に丸めると 1.0 になる場合でも選ばない。
    pub fn for_peak(peak: f32) -> Option<Attenuation> {
        if !peak.is_finite() || peak <= 1.0 {
            return None;
        }
        let peak = f64::from(peak);
        let fits = |tenths_db| peak * Attenuation { tenths_db }.gain() <= 1.0;
        // 対数で見当をつけ、前後を実際の掛け算 (丸める前の積) で確かめる
        let mut tenths_db = (200.0 * peak.log10()).ceil() as u32;
        while tenths_db > 1 && fits(tenths_db - 1) {
            tenths_db -= 1;
        }
        while !fits(tenths_db) {
            tenths_db += 1;
        }
        Some(Attenuation { tenths_db })
    }

    /// 下げる量を 0.1 dB の数で返す (61 なら 6.1 dB)。
    pub fn tenths_db(self) -> u32 {
        self.tenths_db
    }

    /// サンプルにかける係数。
    pub fn gain(self) -> f64 {
        10.0_f64.powf(-f64::from(self.tenths_db) / 200.0)
    }

    /// サンプルの列に係数をかける。
    pub fn apply(self, samples: &mut [f32]) {
        let gain = self.gain();
        for sample in samples {
            *sample = (f64::from(*sample) * gain) as f32;
        }
    }
}

/// 整数のビット深度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntDepth {
    Bits16,
    Bits24,
}

/// 値を 16・24 bit の整数にする。
pub struct Quantizer {
    /// 値にかける数。 2^(N−1)。
    scale: f64,
    channels: usize,
    dither: bool,
}

impl Quantizer {
    /// `channels` は交互に並んだチャンネルの数 (1 か 2)。
    pub fn new(depth: IntDepth, channels: u16, dither: bool) -> Quantizer {
        debug_assert!(matches!(channels, 1 | 2), "チャンネルは 1 か 2");
        let scale = match depth {
            IntDepth::Bits16 => 32_768.0,
            IntDepth::Bits24 => 8_388_608.0,
        };
        Quantizer {
            scale,
            channels: usize::from(channels.max(1)),
            dither,
        }
    }

    /// `interleaved` を整数にして `out` の後ろに足す。 `first_frame` は、先頭のフレームのファイルの中の番号。
    /// `interleaved` はフレームの単位で渡す (フレームの途中で切らない)。
    ///
    /// 値の 2^(N−1) 倍を最も近い整数 (真ん中の値は偶数の側) にし、整数の範囲に収める。 ディザがオンなら、
    /// 整数でない値にだけ、丸める前に乱数を足す。 NaN は 0、±∞ は範囲の端になる。
    pub fn quantize(&self, first_frame: u64, interleaved: &[f32], out: &mut Vec<i32>) {
        debug_assert!(
            interleaved.len().is_multiple_of(self.channels),
            "フレームの途中で切れている"
        );
        out.extend(interleaved.iter().enumerate().map(|(index, &sample)| {
            let mut value = f64::from(sample) * self.scale;
            if self.dither && value != value.round() {
                let frame = first_frame + (index / self.channels) as u64;
                value += dither_noise(frame, (index % self.channels) as u64);
            }
            // NaN は clamp を通り、整数への変換で 0 になる
            value.round_ties_even().clamp(-self.scale, self.scale - 1.0) as i32
        }));
    }
}

/// ディザの乱数。 整数 1 つ分を単位とする ±1 の三角分布 (−1 より大きく 1 より小さい)。
/// 固定の種と、フレーム番号とチャンネルだけから決まる。
fn dither_noise(frame: u64, channel: u64) -> f64 {
    let index = frame.wrapping_mul(4).wrapping_add(channel * 2);
    let uniform = |k: u64| {
        // 上の 53 bit を [0, 1) の値にする
        let bits = splitmix_at(DITHER_SEED, index.wrapping_add(k)) >> 11;
        bits as f64 / (1_u64 << 53) as f64
    };
    uniform(0) - uniform(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|x| x.to_bits()).collect()
    }

    fn quantized(depth: IntDepth, channels: u16, dither: bool, samples: &[f32]) -> Vec<i32> {
        let mut out = Vec::new();
        Quantizer::new(depth, channels, dither).quantize(0, samples, &mut out);
        out
    }

    fn peak_of(chunks: &[&[f32]]) -> f32 {
        let mut meter = PeakMeter::default();
        for chunk in chunks {
            meter.push(chunk);
        }
        meter.peak()
    }

    fn tenths_for(peak: f32) -> Option<u32> {
        Attenuation::for_peak(peak).map(Attenuation::tenths_db)
    }

    /// 16 bit の整数 1 つ分を単位とした値を、サンプルの値にする。
    fn lsb16(value: f64) -> f32 {
        (value / 32768.0) as f32
    }

    #[test]
    fn w1_mixes_left_and_right_into_their_average() {
        let mut out = Vec::new();
        mix_to_mono(&[0.5, -0.25], &mut out);
        assert_eq!(out, vec![0.125]);
        // out の後ろに足す
        mix_to_mono(&[1.0, 0.5], &mut out);
        assert_eq!(out, vec![0.125, 0.75]);
    }

    #[test]
    fn w1_equal_left_and_right_keep_their_bits() {
        for value in [0.1_f32, -0.0, f32::from_bits(1), f32::MAX] {
            let mut out = Vec::new();
            mix_to_mono(&[value, value], &mut out);
            assert_eq!(bits(&out), vec![value.to_bits()], "value {value:e}");
        }
    }

    #[test]
    fn peak_is_the_largest_absolute_value_over_all_chunks() {
        assert_eq!(peak_of(&[&[0.25, -0.75], &[0.5]]), 0.75);
    }

    #[test]
    fn w2_attenuation_rounds_up_to_tenths_of_a_decibel() {
        assert_eq!(tenths_for(1.0), None);
        let cases = [
            (1.0_f32.next_up(), 1),
            (1.0115794, 1),
            (1.011_579_4_f32.next_up(), 2),
            (2.0, 61),
        ];
        for (peak, tenths) in cases {
            assert_eq!(tenths_for(peak), Some(tenths), "peak {peak}");
            let Some(attenuation) = Attenuation::for_peak(peak) else {
                unreachable!("checked above");
            };
            let mut samples = [peak, -peak];
            attenuation.apply(&mut samples);
            assert!(
                samples[0] <= 1.0 && samples[1] >= -1.0,
                "peak {peak} stays at {samples:?}"
            );
            // 1 つ小さい量では、f32 に戻す前の積が 1.0 を超える
            let smaller = 10.0_f64.powf(-f64::from(tenths - 1) / 200.0);
            assert!(f64::from(peak) * smaller > 1.0, "peak {peak}");
        }
    }

    #[test]
    fn w2_gain_matches_the_amount() {
        assert_eq!(tenths_for(2.0), Some(61));
        let Some(attenuation) = Attenuation::for_peak(2.0) else {
            unreachable!("checked above");
        };
        assert!(
            (attenuation.gain() - 0.495_450_2).abs() < 1e-6,
            "gain {}",
            attenuation.gain()
        );
    }

    #[test]
    fn w3_attenuation_keeps_the_ratios() {
        let mut samples = [2.0_f32, -1.0, 0.5];
        assert_eq!(tenths_for(peak_of(&[&samples])), Some(61));
        let Some(attenuation) = Attenuation::for_peak(peak_of(&[&samples])) else {
            unreachable!("checked above");
        };
        attenuation.apply(&mut samples);
        assert!(
            (f64::from(samples[0]) - 0.990_900_4).abs() < 1e-6,
            "first sample {}",
            samples[0]
        );
        assert!((f64::from(samples[1] / samples[0]) + 0.5).abs() < 1e-6);
        assert!((f64::from(samples[2] / samples[0]) - 0.25).abs() < 1e-6);
        // 負の側が最大でも同じ量になる
        assert_eq!(tenths_for(peak_of(&[&[0.5, -2.0]])), Some(61));
    }

    #[test]
    fn w3_peak_is_measured_after_mixing_to_mono() {
        let stereo = [1.5_f32, -0.5];
        assert_eq!(tenths_for(peak_of(&[&stereo])), Some(36));
        let mut mono = Vec::new();
        mix_to_mono(&stereo, &mut mono);
        assert_eq!(mono, vec![0.5]);
        assert_eq!(tenths_for(peak_of(&[&mono])), None);
    }

    #[test]
    fn w4_exact_values_become_the_same_integers_with_and_without_dither() {
        let samples16 = [-1.0, 32767.0 / 32768.0, 0.0, 0.5, -0.0, 1.0];
        let samples24 = [-1.0, 8_388_607.0 / 8_388_608.0, 0.5, 1.0];
        for dither in [false, true] {
            assert_eq!(
                quantized(IntDepth::Bits16, 1, dither, &samples16),
                vec![-32768, 32767, 0, 16384, 0, 32767],
                "16 bit, dither {dither}"
            );
            assert_eq!(
                quantized(IntDepth::Bits24, 1, dither, &samples24),
                vec![-8_388_608, 8_388_607, 4_194_304, 8_388_607],
                "24 bit, dither {dither}"
            );
        }
    }

    #[test]
    fn w5_dither_changes_only_values_between_integers() {
        // 偶数番目のフレームはちょうど表せる値、奇数番目は整数の間の値
        let integers: Vec<i32> = (0..10_000).map(|i| i % 2001 - 1000).collect();
        let samples: Vec<f32> = integers
            .iter()
            .enumerate()
            .map(|(i, &k)| lsb16(f64::from(k) + if i % 2 == 0 { 0.0 } else { 0.25 }))
            .collect();
        let dithered = quantized(IntDepth::Bits16, 1, true, &samples);
        let plain = quantized(IntDepth::Bits16, 1, false, &samples);
        assert_eq!(dithered.len(), 10_000);
        assert_eq!(plain.len(), 10_000);
        for i in (0..10_000).step_by(2) {
            assert_eq!(dithered[i], integers[i], "frame {i}");
        }
        assert!((1..10_000).step_by(2).any(|i| dithered[i] != plain[i]));
    }

    #[test]
    fn w5_dithered_silence_stays_silent() {
        let out = quantized(IntDepth::Bits16, 1, true, &[0.0; 10_000]);
        assert_eq!(out, vec![0; 10_000]);
    }

    #[test]
    fn w5_dither_stays_inside_the_integer_range() {
        // 初めの 2 つは、乱数を足しても範囲の端まで。 後の 2 つは、乱数を足すと範囲を超えるので、端に収まる
        for (value, lowest, highest) in [
            (32766.5, 32766, 32767),
            (-32767.5, -32768, -32767),
            (32767.5, 32767, 32767),
            (-32767.75, -32768, -32767),
        ] {
            let out = quantized(IntDepth::Bits16, 1, true, &vec![lsb16(value); 10_000]);
            assert_eq!(out.len(), 10_000);
            assert!(
                out.iter().all(|x| (-32768..=32767).contains(x)),
                "value {value}"
            );
            // 端の近くまで乱数が足されている
            assert_eq!(out.iter().min(), Some(&lowest), "value {value}");
            assert_eq!(out.iter().max(), Some(&highest), "value {value}");
        }
    }

    #[test]
    fn w5_without_dither_halves_round_to_even() {
        let samples = [lsb16(2.5), lsb16(3.5), lsb16(-2.5)];
        assert_eq!(
            quantized(IntDepth::Bits16, 1, false, &samples),
            vec![2, 4, -2]
        );
    }

    #[test]
    fn w6_chunk_size_does_not_change_the_result() {
        // 10,007 フレームのステレオ。 どの値も整数の間
        let samples: Vec<f32> = (0..20_014)
            .map(|i| lsb16(f64::from(i % 601 - 300) + 0.3))
            .collect();
        let quantizer = Quantizer::new(IntDepth::Bits16, 2, true);
        let mut once = Vec::new();
        quantizer.quantize(0, &samples, &mut once);
        assert_eq!(once.len(), 20_014);
        for chunk_frames in [1, 7] {
            let mut chunked = Vec::new();
            for (index, chunk) in samples.chunks(chunk_frames * 2).enumerate() {
                quantizer.quantize((index * chunk_frames) as u64, chunk, &mut chunked);
            }
            assert_eq!(chunked, once, "chunks of {chunk_frames} frames");
        }
    }

    #[test]
    fn w6_left_and_right_get_different_noise() {
        let out = quantized(IntDepth::Bits16, 2, true, &vec![lsb16(0.3); 20_000]);
        assert_eq!(out.len(), 20_000);
        assert!(
            out.as_chunks::<2>()
                .0
                .iter()
                .any(|[left, right]| left != right)
        );
    }

    #[test]
    fn w6_dithered_output_is_fixed() {
        // 16 フレームのステレオ。 どの値も整数 0 と 1 の真ん中なので、出力は足した乱数の符号で決まる。
        // 期待値は、実装計画の式 (SplitMix64、番号はフレーム × 4 + チャンネル × 2 + k) を別に計算したもの。
        // 種か番号の式を変えると、同じ内容と設定から違うファイルになるので、ここで固定する
        let out = quantized(IntDepth::Bits16, 2, true, &[lsb16(0.5); 32]);
        #[rustfmt::skip]
        let expected = vec![
            1, 0,  0, 1,  1, 1,  0, 0,  0, 0,  1, 0,  0, 1,  0, 0,
            0, 0,  0, 1,  0, 0,  1, 1,  1, 1,  1, 0,  1, 1,  0, 0,
        ];
        assert_eq!(out, expected);
    }

    #[test]
    fn w6_dither_noise_is_triangular() {
        for channel in [0, 1] {
            let noise: Vec<f64> = (0..200_000)
                .map(|frame| dither_noise(frame, channel))
                .collect();
            let count = noise.len() as f64;
            let mean = noise.iter().sum::<f64>() / count;
            let variance = noise.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / count;
            let inner = noise.iter().filter(|x| x.abs() < 0.5).count() as f64 / count;
            assert!(mean.abs() <= 0.01, "mean {mean}");
            assert!(noise.iter().all(|x| *x > -1.0 && *x < 1.0));
            assert!((variance - 1.0 / 6.0).abs() <= 0.005, "variance {variance}");
            assert!((inner - 0.75).abs() <= 0.01, "inner ratio {inner}");
        }
    }

    #[test]
    fn non_finite_values_and_empty_input() {
        let samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        for dither in [false, true] {
            assert_eq!(
                quantized(IntDepth::Bits16, 1, dither, &samples),
                vec![0, 32767, -32768],
                "dither {dither}"
            );
            assert_eq!(
                quantized(IntDepth::Bits24, 1, dither, &samples),
                vec![0, 8_388_607, -8_388_608],
                "dither {dither}"
            );
        }
        assert_eq!(peak_of(&[&samples, &[-0.5]]), 0.5);
        assert_eq!(tenths_for(f32::NAN), None);
        assert_eq!(tenths_for(f32::INFINITY), None);

        let mut mono = Vec::new();
        mix_to_mono(&[], &mut mono);
        assert!(mono.is_empty());
        assert_eq!(peak_of(&[&[]]), 0.0);
        assert_eq!(tenths_for(0.0), None);
        assert!(quantized(IntDepth::Bits16, 2, true, &[]).is_empty());
    }
}
