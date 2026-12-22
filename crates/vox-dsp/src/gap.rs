//! 間 (ブレスや息の静かな所) の伸縮。 声のない所を削る・繰り返して延ばす。
//!
//! どちらも波形の周期を探さない。 つなぎは等パワー (`sin`・`cos` の 1/4 周期) で重ねる。
//! 雑音と無音の間は相関が低く、線形のつなぎだと音量が落ち込むため。
//! つなぎの長さと繰り返す長さは引数で受け、既定値は持たない。

use std::f64::consts::FRAC_PI_2;

/// つなぎの前の音を絞る重み。 `k` はつなぎの中の位置 (0 以上 `joint` 未満)。
fn fade_out(k: usize, joint: usize) -> f64 {
    ((k + 1) as f64 / (joint + 1) as f64 * FRAC_PI_2).cos()
}

/// つなぎの後ろの音を出す重み。 `fade_out` と二乗の和が 1 になる。
fn fade_in(k: usize, joint: usize) -> f64 {
    ((k + 1) as f64 / (joint + 1) as f64 * FRAC_PI_2).sin()
}

/// SplitMix64 の 1 歩。
fn splitmix(state: u64) -> u64 {
    let mut z = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 間を削る。
///
/// `region` (最も静かな所のサンプル) の頭 `h = ceil(out_len / 2)` と尻 `out_len − h` を残す。 境では、頭の最後の
/// `j` サンプルと、尻の手前の `j` サンプル (`region` の中で頭の続きより後ろ) を等パワーで重ねる。
/// `j = min(joint, h − 1, out_len − h, 削る量)`。 出力の両端は `region[0]` と `region[len − 1]` のまま。
/// 出力の長さは `out_len` ちょうど (0 なら空、`region` が空なら 0 で埋める)。 `out_len` が `region` 以上のときは、
/// `region` に最後のサンプルを足して `out_len` にする (削る部品の対象外の入力)。
pub fn gap_shrink(region: &[f32], out_len: usize, joint: usize) -> Vec<f32> {
    if out_len == 0 {
        return Vec::new();
    }
    let Some(&last) = region.last() else {
        return vec![0.0; out_len];
    };
    if out_len == 1 {
        return vec![region[0]];
    }
    let len = region.len();
    if out_len >= len {
        let mut out = region.to_vec();
        out.resize(out_len, last);
        return out;
    }
    let head = out_len.div_ceil(2);
    let tail = out_len - head;
    let joint = joint.min(head - 1).min(tail).min(len - out_len);
    let mut out = Vec::with_capacity(out_len);
    out.extend_from_slice(&region[..head - joint]);
    let before_tail = len - tail - joint;
    for k in 0..joint {
        let from_head = f64::from(region[head - joint + k]) * fade_out(k, joint);
        let from_tail = f64::from(region[before_tail + k]) * fade_in(k, joint);
        out.push((from_head + from_tail) as f32);
    }
    out.extend_from_slice(&region[len - tail..]);
    out
}

/// 間を延ばす。
///
/// `region` (最も静かな所のサンプル) を頭と尻の半分に分け、間に `material` (素材を広げてよい範囲のサンプル)
/// から切り出した塊を並べて `out_len` サンプルにする。 塊の長さは `repeat` (下限と上限のサンプル数) の範囲、
/// 開始位置は `material` の中。 長さと開始位置は、入力 (`region.len()`・`material.len()`・`out_len`・塊の番号) から
/// 作る SplitMix64 の値で決めるので、同じ入力なら同じ結果で、周期が規則的にならない。
/// 隣り合う塊と頭・尻は、等パワーで重ねる。 つなぎは `joint` と、塊の長さの下限 (下の `material` が短いときは
/// `material` の長さ) の半分、頭と尻の長さ − 1 の最も小さいもの (頭と尻の両端のサンプルを重みなしで残すため)。
/// 出力の両端は `region[0]` と `region[len − 1]` のまま。
///
/// `material` が `repeat.0` より短ければ、`material` の全体を塊として繰り返す。 `material` が空なら `region` を
/// 素材にする。 どちらも空なら 0 で埋める。 `out_len` が `region` 以下のときは `gap_shrink` と同じ。
pub fn gap_extend(
    region: &[f32],
    material: &[f32],
    out_len: usize,
    joint: usize,
    repeat: (usize, usize),
) -> Vec<f32> {
    if out_len == 0 {
        return Vec::new();
    }
    let region = if region.is_empty() { material } else { region };
    if region.is_empty() {
        return vec![0.0; out_len];
    }
    let material = if material.is_empty() {
        region
    } else {
        material
    };
    let len = region.len();
    if out_len == 1 {
        return vec![region[0]];
    }
    if len >= 2 && out_len <= len {
        return gap_shrink(region, out_len, joint);
    }
    if len == 1 && out_len == 2 {
        return vec![region[0]; 2];
    }
    // 頭と尻。 長さ 1 の region は、同じサンプルを頭と尻の両方に使う。
    let head_len = len.div_ceil(2);
    let tail_len = if len == 1 { 1 } else { len - head_len };
    let tail = &region[len - tail_len..];
    let (low, high) = chunk_range(repeat, material.len());
    let joint = joint.min(head_len - 1).min(tail_len - 1).min(low / 2);

    // 塊を並べる。 最後の塊の終わりが、尻の頭から `joint` サンプル重なる位置 `target_end` に来る。
    let target_end = out_len - tail_len + joint;
    let mut chunks: Vec<(usize, usize, usize)> = Vec::new(); // (出力の中の開始、素材の中の開始、長さ)
    let mut position = head_len;
    let seed = splitmix(splitmix(splitmix(len as u64) ^ material.len() as u64) ^ out_len as u64);
    while position < target_end {
        let start = position - joint;
        let need = target_end - start;
        let draw = splitmix(seed ^ chunks.len() as u64);
        let mut size = if need <= high {
            need
        } else {
            let mut size = low + (draw % (high - low + 1) as u64) as usize;
            if need + joint - size < low {
                // 残りが下限より短くなるときは、残りが下限になるように (できなければ半分に) 切る。
                size = (need + joint).saturating_sub(low);
                if size < low {
                    size = (need + joint) / 2;
                }
            }
            size
        };
        size = size.max(1);
        let source = (splitmix(draw) % (material.len() - size + 1) as u64) as usize;
        chunks.push((start, source, size));
        position = start + size;
    }

    let mut mixed = vec![0.0_f64; out_len];
    // 頭: 最後の `joint` サンプルを絞る。
    for (i, &sample) in region[..head_len].iter().enumerate() {
        let weight = if i + joint >= head_len {
            fade_out(i + joint - head_len, joint)
        } else {
            1.0
        };
        mixed[i] += f64::from(sample) * weight;
    }
    // 塊: 頭の `joint` サンプルを出し、最後の `joint` サンプルを絞る。
    for &(start, source, size) in &chunks {
        for i in 0..size {
            let mut weight = 1.0;
            if i < joint {
                weight *= fade_in(i, joint);
            }
            if i + joint >= size {
                weight *= fade_out(i + joint - size, joint);
            }
            mixed[start + i] += f64::from(material[source + i]) * weight;
        }
    }
    // 尻: 頭の `joint` サンプルを出す。
    let tail_start = out_len - tail_len;
    for (i, &sample) in tail.iter().enumerate() {
        let weight = if i < joint { fade_in(i, joint) } else { 1.0 };
        mixed[tail_start + i] += f64::from(sample) * weight;
    }
    mixed.into_iter().map(|x| x as f32).collect()
}

/// 塊の長さの下限と上限。 `material` が下限より短ければ全体を 1 つの塊にする。 上限は `material` の長さまで。
fn chunk_range(repeat: (usize, usize), material_len: usize) -> (usize, usize) {
    let low = repeat.0.max(1);
    let high = repeat.1.max(low);
    if material_len < low {
        (material_len, material_len)
    } else {
        (low, high.min(material_len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_testkit::{formant_voice, noise};

    const JOINT: usize = 240;
    const REPEAT: (usize, usize) = (960, 2400);

    /// 10 ms (480 サンプル) の窓を 5 ms (240 サンプル) ずつ進めた RMS (dB)。
    fn window_levels(samples: &[f32]) -> Vec<f64> {
        let mut levels = Vec::new();
        let mut start = 0;
        while start + 480 <= samples.len() {
            let sum: f64 = samples[start..start + 480]
                .iter()
                .map(|x| f64::from(*x) * f64::from(*x))
                .sum();
            let rms = (sum / 480.0).sqrt();
            levels.push(20.0 * rms.max(1e-12).log10());
            start += 240;
        }
        levels
    }

    /// S6 の音量の基準: 出力の窓の RMS が、元の窓の RMS の最小 − 3 dB 以上、最大 + 3 dB 以下。
    fn assert_loudness_matches(out: &[f32], source: &[f32]) {
        let source_levels = window_levels(source);
        let lowest = source_levels.iter().cloned().fold(f64::INFINITY, f64::min);
        let highest = source_levels
            .iter()
            .cloned()
            .fold(f64::NEG_INFINITY, f64::max);
        let out_levels = window_levels(out);
        assert!(!out_levels.is_empty());
        for (i, level) in out_levels.iter().enumerate() {
            assert!(
                *level >= lowest - 3.0 && *level <= highest + 3.0,
                "window {i}: {level} dB is outside [{}, {}]",
                lowest - 3.0,
                highest + 3.0
            );
        }
    }

    fn assert_ends_kept(out: &[f32], region: &[f32]) {
        assert_eq!(out[0].to_bits(), region[0].to_bits());
        assert_eq!(
            out[out.len() - 1].to_bits(),
            region[region.len() - 1].to_bits()
        );
    }

    fn rms(samples: &[f32]) -> f64 {
        let sum: f64 = samples.iter().map(|x| f64::from(*x).powi(2)).sum();
        (sum / samples.len() as f64).sqrt()
    }

    /// 雑音 (振幅 0.01) に、200 Hz の声を −20 dB (RMS が雑音の 0.1 倍) で混ぜた素材。
    fn quiet_voice_in_noise(frames: usize) -> Vec<f32> {
        let background = noise(7, 0.01, frames);
        let cents = 6900.0 + 1200.0 * (200.0_f64 / 440.0).log2();
        let voice = formant_voice(48000, frames, |_| cents, |_| 1.0).samples;
        let scale = 0.1 * rms(&background) / rms(&voice);
        background
            .iter()
            .zip(&voice)
            .map(|(n, v)| *n + (f64::from(*v) * scale) as f32)
            .collect()
    }

    #[test]
    fn shrink_noise() {
        // 雑音だけの素材と、小さい声の混じる雑音の素材 (S6)
        let regions = [noise(7, 0.01, 4800), quiet_voice_in_noise(4800)];
        for region in &regions {
            for out_len in [1200, 4799] {
                let out = gap_shrink(region, out_len, JOINT);
                assert_eq!(out.len(), out_len);
                assert_ends_kept(&out, region);
                assert_loudness_matches(&out, region);
            }
        }
    }

    #[test]
    fn shrink_to_one_sample() {
        let region = noise(7, 0.01, 4800);
        assert_eq!(gap_shrink(&region, 1, JOINT), vec![region[0]]);
        assert_eq!(gap_shrink(&region, 2, JOINT), vec![region[0], region[4799]]);
    }

    #[test]
    fn shrink_keeps_head_and_tail_far_from_the_joint() {
        let region = noise(7, 0.01, 4800);
        let out = gap_shrink(&region, 1200, JOINT);
        assert_eq!(out.len(), 1200);
        // 頭の 600 サンプルのうち、つなぎ (240) を除く先頭 360 と、尻の 600 サンプルは元のまま。
        assert_eq!(out[..360], region[..360]);
        assert_eq!(out[600..], region[4200..]);
    }

    #[test]
    fn extend_noise() {
        let region = noise(7, 0.01, 4800);
        for out_len in [9600, 48000] {
            let out = gap_extend(&region, &region, out_len, JOINT, REPEAT);
            assert_eq!(out.len(), out_len);
            assert_ends_kept(&out, &region);
            assert_loudness_matches(&out, &region);
        }
    }

    #[test]
    fn extend_length_boundary() {
        let region = noise(7, 0.01, 4800);
        for out_len in [4799, 4800, 4801, 4802] {
            let out = gap_extend(&region, &region, out_len, JOINT, REPEAT);
            assert_eq!(out.len(), out_len);
            assert_ends_kept(&out, &region);
            assert!(out.iter().all(|x| x.is_finite()));
        }
        assert_eq!(gap_extend(&region, &region, 4800, JOINT, REPEAT), region);
    }

    #[test]
    fn extend_noise_with_a_quiet_voice() {
        let material = quiet_voice_in_noise(4800);
        let out = gap_extend(&material, &material, 48000, JOINT, REPEAT);
        assert_eq!(out.len(), 48000);
        assert_loudness_matches(&out, &material);
        let energy: f64 = out.iter().map(|x| f64::from(*x).powi(2)).sum();
        let mut worst = f64::NEG_INFINITY;
        for lag in 960..=2400 {
            let sum: f64 = (0..out.len() - lag)
                .map(|i| f64::from(out[i]) * f64::from(out[i + lag]))
                .sum();
            worst = worst.max(sum / energy);
        }
        assert!(worst < 0.5, "autocorrelation peak {worst} at 20-50 ms lags");
    }

    #[test]
    fn silence_stays_silent() {
        let region = vec![0.0_f32; 4800];
        for out_len in [1200, 4799, 4801, 48000] {
            let out = if out_len < 4800 {
                gap_shrink(&region, out_len, JOINT)
            } else {
                gap_extend(&region, &region, out_len, JOINT, REPEAT)
            };
            assert_eq!(out.len(), out_len);
            assert!(out.iter().all(|x| *x == 0.0));
        }
    }

    #[test]
    fn degenerate_gaps() {
        let region = noise(7, 0.01, 4800);
        let one = [0.25_f32];
        for out_len in [0, 1, 2, 3, 100, 5000, 20000] {
            for material_len in [0, 1, 239, 240, 241, 959, 960, 961] {
                let material = noise(3, 0.01, material_len);
                for r in [&region[..], &one[..], &[][..]] {
                    let out = gap_extend(r, &material, out_len, JOINT, REPEAT);
                    assert_eq!(out.len(), out_len);
                    assert!(out.iter().all(|x| x.is_finite()));
                }
            }
            for r in [&region[..], &one[..], &[][..]] {
                let out = gap_shrink(r, out_len, JOINT);
                assert_eq!(out.len(), out_len);
                assert!(out.iter().all(|x| x.is_finite()));
            }
        }
        // 取り得ない引数 (上限が下限より小さい、つなぎが長すぎる) でも panic しない。
        let out = gap_extend(&region, &region, 9000, 100_000, (2400, 960));
        assert_eq!(out.len(), 9000);
        let out = gap_shrink(&region, 100, 100_000);
        assert_eq!(out.len(), 100);
    }

    #[test]
    fn single_sample_material_repeats_that_sample() {
        let region = [0.5_f32, 0.25, 0.125, 0.0625];
        let out = gap_extend(&region, &[0.75], 10, 0, REPEAT);
        assert_eq!(
            out,
            vec![0.5, 0.25, 0.75, 0.75, 0.75, 0.75, 0.75, 0.75, 0.125, 0.0625]
        );
    }

    #[test]
    fn extend_keeps_the_ends_of_short_regions() {
        let material = noise(3, 0.01, 4800);
        // 481 は尻の長さ − 1 (239) がつなぎ (240) を抑える。 482 は抑えない。
        for len in [2, 3, 240, 481, 482] {
            let region = noise(5, 0.01, len);
            for out_len in [len + 1, len + 2, len + 240, 3000, 20000] {
                let out = gap_extend(&region, &material, out_len, JOINT, REPEAT);
                assert_eq!(out.len(), out_len, "region {len}, out {out_len}");
                assert_ends_kept(&out, &region);
                assert!(out.iter().all(|x| x.is_finite()));
            }
        }
    }

    #[test]
    fn crossfade_weights_keep_the_power() {
        for joint in [1, 2, 240, 1200] {
            for k in 0..joint {
                let (fade_out, fade_in) = (fade_out(k, joint), fade_in(k, joint));
                assert!(
                    (fade_out * fade_out + fade_in * fade_in - 1.0).abs() < 1e-12,
                    "joint {joint}, k {k}"
                );
            }
        }
        // 真ん中で両方が 1/sqrt(2) (線形なら 0.5 になる所)。
        assert!((fade_out(119, 239) - 0.5_f64.sqrt()).abs() < 1e-12);
        assert!((fade_in(119, 239) - 0.5_f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn gaps_are_deterministic() {
        let region = noise(7, 0.01, 4800);
        let a = gap_extend(&region, &region, 30000, JOINT, REPEAT);
        let b = gap_extend(&region, &region, 30000, JOINT, REPEAT);
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        let c = gap_shrink(&region, 1500, JOINT);
        let d = gap_shrink(&region, 1500, JOINT);
        assert!(c.iter().zip(&d).all(|(x, y)| x.to_bits() == y.to_bits()));
    }
}
