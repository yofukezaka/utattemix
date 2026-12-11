//! 発音の強さ。 音符分割の内部だけで使い、結果は返さず、保存も表示もしない。
//!
//! 3 つの特徴量を組み合わせる。 スペクトルフラックス (SuperFlux。 周波数方向に最大値のフィルターをかけた
//! 2 フレーム前との差を使うので、ビブラートの周波数の揺れで増えない)、音量の立ち上がり、有声確率の立ち上がり。

use std::borrow::Cow;

use rayon::prelude::*;
use vox_dsp::Stft;

/// STFT の振幅の対数圧縮の係数 `ln(1 + GAIN × 振幅)`。
const LOG_GAIN: f64 = 100.0;
/// フラックスと立ち上がりが比べる、何フレーム前か。
const LAG_FRAMES: usize = 2;
/// フラックスの最大値のフィルターの、周波数方向の片側の幅 (ビン)。
const MAX_FILTER_HALF_WIDTH: usize = 1;
/// 相対フラックスの平均を取る、片側のフレームの数。
const RELATIVE_HALF_WIDTH: usize = 20;
/// 相対フラックスが平均の何倍を超えた分から数えるか。
const RELATIVE_FACTOR: f64 = 1.5;
/// 音量の立ち上がりが 1.0 になる上昇 (dB)。
const LOUDNESS_RISE_SCALE_DB: f64 = 12.0;
/// 有声確率の立ち上がりが 1.0 になる上昇。
const VOICING_RISE_SCALE: f64 = 0.5;
/// 発音の強さの重み: 相対フラックス。
const FLUX_WEIGHT: f64 = 0.4;
/// 発音の強さの重み: 音量の立ち上がり。
const LOUDNESS_WEIGHT: f64 = 0.4;
/// 発音の強さの重み: 有声確率の立ち上がり。
const VOICING_WEIGHT: f64 = 0.2;
/// 発音位置の候補が「± 何フレームで最大」でなければならないか。
const PEAK_HALF_WIDTH: usize = 6;
/// 発音位置の候補の強さの下限 (この値以上)。
const CANDIDATE_THRESHOLD: f64 = 0.5;
/// STFT の窓の長さの下限 (秒)。 実際の長さはこれ以上の最小の 2 の冪のサンプル数。
const STFT_WINDOW_SECONDS: f64 = 0.040;
/// フラックスの計算を区切るフレームの数。 区切りごとにキャンセルを確かめる。
const CHUNK_FRAMES: usize = 1024;
/// 並列の計算の 1 つの仕事のフレームの数 (STFT の準備と、前の 2 フレームの計算し直しを割り引くため)。
const TASK_FRAMES: usize = 32;

/// 発音の強さ `s[n]` (0.0 以上 1.0 以下) を、発音位置の候補のフレームだけ値を持つ列として求める。
///
/// `s[n] = 0.4 f[n] + 0.4 e[n] + 0.2 v[n]`。 `f` は相対フラックス、`e` は音量の立ち上がり (2 フレーム前から
/// 12 dB で 1.0)、`v` は有声確率の立ち上がり (2 フレーム前から 0.5 で 1.0)。 候補は ± 6 フレームで最大かつ
/// `s[n] >= 0.5` のフレーム (同じ値なら番号の小さい方)。 候補でないフレームは 0.0。
/// 長さは `loudness_db` と同じ。 有限でないサンプルは 0 として扱う。
///
/// フラックスの STFT は `stop` の区切り (1024 フレームごと) の前に、済んだ割合 (0.0 以上 1.0 未満) を渡して
/// `stop` を呼ぶ。 `true` を返すと `None` を返す。
///
/// # Panics
///
/// `voiced_probability` の長さが `loudness_db` と違うとき、または `hop` が 0 のとき。
pub(crate) fn onset_strength(
    pcm: &[f32],
    sample_rate: u32,
    hop: usize,
    loudness_db: &[f32],
    voiced_probability: &[f32],
    stop: &mut dyn FnMut(f64) -> bool,
) -> Option<Vec<f64>> {
    assert_eq!(
        voiced_probability.len(),
        loudness_db.len(),
        "有声確率と音量は同じ長さにしてください"
    );
    assert!(hop >= 1, "hop は 1 以上にしてください");
    let cleaned: Cow<[f32]> = if pcm.iter().all(|sample| sample.is_finite()) {
        Cow::Borrowed(pcm)
    } else {
        Cow::Owned(
            pcm.iter()
                .map(|sample| if sample.is_finite() { *sample } else { 0.0 })
                .collect(),
        )
    };
    let flux = spectral_flux(&cleaned, sample_rate, hop, loudness_db.len(), stop)?;
    let relative = relative_flux(&flux);
    let loudness: Vec<f64> = loudness_db.iter().map(|value| f64::from(*value)).collect();
    let probability: Vec<f64> = voiced_probability
        .iter()
        .map(|value| f64::from(*value))
        .collect();
    let loudness_rise = rise(&loudness, LOUDNESS_RISE_SCALE_DB);
    let voicing_rise = rise(&probability, VOICING_RISE_SCALE);
    let strength: Vec<f64> = (0..loudness.len())
        .map(|n| {
            (FLUX_WEIGHT * relative[n]
                + LOUDNESS_WEIGHT * loudness_rise[n]
                + VOICING_WEIGHT * voicing_rise[n])
                .min(1.0)
        })
        .collect();
    Some(pick_candidates(&strength))
}

/// STFT の窓の長さ (サンプル数): `STFT_WINDOW_SECONDS` 以上の最小の 2 の冪。
fn stft_frame_len(sample_rate: u32) -> usize {
    let seconds_in_milli = (STFT_WINDOW_SECONDS * 1000.0).round() as u64;
    (u64::from(sample_rate) * seconds_in_milli)
        .div_ceil(1000)
        .next_power_of_two() as usize
}

/// フレームごとのスペクトルフラックス (SuperFlux)。
///
/// 振幅を `frame_len / 2` で割り、`L = ln(1 + 100 × 振幅)`。 `flux[n] = Σ_k max(0, L[n][k] −
/// max(L[n − 2][k − 1..=k + 1]))`。 `n < 2` は 0。 フレームごとの写像だけを並列にし、1 フレームの和は周波数の
/// 低い方から順に足す (スレッドの数で結果は変わらない)。
fn spectral_flux(
    pcm: &[f32],
    sample_rate: u32,
    hop: usize,
    frame_count: usize,
    stop: &mut dyn FnMut(f64) -> bool,
) -> Option<Vec<f64>> {
    let frame_len = stft_frame_len(sample_rate);
    let mut flux = vec![0.0_f64; frame_count];
    for start in (0..frame_count).step_by(CHUNK_FRAMES) {
        if stop(start as f64 / frame_count as f64) {
            return None;
        }
        let end = (start + CHUNK_FRAMES).min(frame_count);
        flux[start..end]
            .par_chunks_mut(TASK_FRAMES)
            .enumerate()
            .for_each(|(task, out)| {
                flux_block(pcm, frame_len, hop, start + task * TASK_FRAMES, out);
            });
    }
    Some(flux)
}

/// フレーム `first` から `out.len()` 個のフラックスを `out` に書く。 `n − 2` のフレームの STFT は、この仕事の
/// 中で計算し直す (3 フレームぶんの対数振幅だけを持つ)。
fn flux_block(pcm: &[f32], frame_len: usize, hop: usize, first: usize, out: &mut [f64]) {
    let mut stft = Stft::new(frame_len, hop);
    let bins = stft.bin_count();
    let scale = 1.0 / (frame_len / 2) as f64;
    let mut magnitudes = vec![0.0_f64; bins];
    let mut ring = [
        vec![0.0_f64; bins],
        vec![0.0_f64; bins],
        vec![0.0_f64; bins],
    ];
    let lead = first.min(LAG_FRAMES);
    for n in (first - lead)..(first + out.len()) {
        stft.magnitudes(pcm, n, &mut magnitudes);
        for (slot, magnitude) in ring[n % 3].iter_mut().zip(&magnitudes) {
            *slot = (1.0 + LOG_GAIN * magnitude * scale).ln();
        }
        if n >= first {
            out[n - first] = if n < LAG_FRAMES {
                0.0
            } else {
                flux_between(&ring[n % 3], &ring[(n + 3 - LAG_FRAMES) % 3])
            };
        }
    }
}

/// `current` が `previous` (を周波数方向に最大値のフィルターにかけたもの) を超えた分の和。
fn flux_between(current: &[f64], previous: &[f64]) -> f64 {
    let last = current.len() - 1;
    let mut sum = 0.0_f64;
    for (bin, value) in current.iter().enumerate() {
        let low = bin.saturating_sub(MAX_FILTER_HALF_WIDTH);
        let high = (bin + MAX_FILTER_HALF_WIDTH).min(last);
        let reference = previous[low..=high]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(*b));
        sum += (value - reference).max(0.0);
    }
    sum
}

/// 相対フラックス `min(1, max(0, flux[n] − 1.5 m[n]) / (m[n] + 1e-9))`。 `m[n]` は `flux` の ± 20 フレーム
/// (端では窓を切る) の平均。
pub(crate) fn relative_flux(flux: &[f64]) -> Vec<f64> {
    (0..flux.len())
        .map(|n| {
            let first = n.saturating_sub(RELATIVE_HALF_WIDTH);
            let last = (n + RELATIVE_HALF_WIDTH).min(flux.len() - 1);
            let mean = flux[first..=last].iter().sum::<f64>() / (last + 1 - first) as f64;
            ((flux[n] - RELATIVE_FACTOR * mean).max(0.0) / (mean + 1e-9)).min(1.0)
        })
        .collect()
}

/// 立ち上がり `min(1, max(0, v[n] − v[n − 2]) / scale)`。 `n < 2` は 0。
pub(crate) fn rise(values: &[f64], scale: f64) -> Vec<f64> {
    (0..values.len())
        .map(|n| {
            if n < LAG_FRAMES {
                0.0
            } else {
                ((values[n] - values[n - LAG_FRAMES]).max(0.0) / scale).min(1.0)
            }
        })
        .collect()
}

/// 強さの列から、発音位置の候補のフレームだけを残す (ほかは 0.0)。
///
/// 候補は、強さが `CANDIDATE_THRESHOLD` 以上で、前の 6 フレームのどれより大きく、後ろの 6 フレームのどれ以上でもある
/// フレーム (同じ値なら番号の小さい方が残る)。
pub(crate) fn pick_candidates(strength: &[f64]) -> Vec<f64> {
    (0..strength.len())
        .map(|n| {
            let value = strength[n];
            if value < CANDIDATE_THRESHOLD {
                return 0.0;
            }
            let before = n.saturating_sub(PEAK_HALF_WIDTH);
            let after = (n + PEAK_HALF_WIDTH).min(strength.len() - 1);
            let beats_earlier = strength[before..n].iter().all(|other| *other < value);
            let beats_later = strength[n + 1..=after].iter().all(|other| *other <= value);
            if beats_earlier && beats_later {
                value
            } else {
                0.0
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loudness::frame_loudness_db;
    use vox_testkit::voice;

    const SAMPLE_RATE: u32 = 48000;
    const HOP: usize = 240;

    /// PCM から、音量と有声確率 1.0 を使って発音位置の候補の強さを求める。
    fn candidates_of(pcm: &[f32]) -> Vec<f64> {
        let frame_count = pcm.len().div_ceil(HOP);
        let loudness = frame_loudness_db(pcm, HOP, frame_count, &mut |_| false);
        assert!(loudness.is_some(), "キャンセルしない");
        let loudness = loudness.expect("キャンセルしない");
        let probability = vec![1.0_f32; frame_count];
        let result = onset_strength(pcm, SAMPLE_RATE, HOP, &loudness, &probability, &mut |_| {
            false
        });
        assert!(result.is_some(), "キャンセルしない");
        result.expect("キャンセルしない")
    }

    fn candidate_frames(strength: &[f64]) -> Vec<usize> {
        strength
            .iter()
            .enumerate()
            .filter(|(_, s)| **s > 0.0)
            .map(|(n, _)| n)
            .collect()
    }

    #[test]
    fn steady_tone_has_no_candidates_after_the_start() {
        // 6900 セント、振幅 0.3、1 s。 先頭は無音からの立ち上がりなので、フレーム 9 以降を確かめる。
        let pcm = voice(SAMPLE_RATE, 48000, 8, |_| 6900.0, |_| 0.3);
        let strength = candidates_of(&pcm);
        assert_eq!(strength.len(), 200);
        let found = candidate_frames(&strength);
        assert!(
            found.iter().all(|n| *n < 9),
            "先頭以外に候補がある: {found:?}"
        );
    }

    #[test]
    fn restoring_the_level_from_one_tenth_gives_one_candidate() {
        // 0.3 s まで 0.3、0.3-0.5 s は 0.03 (0.1 倍)、0.5 s から 0.3 に戻る。 フレーム 100 が 0.5 s。
        let pcm = voice(
            SAMPLE_RATE,
            48000,
            8,
            |_| 6900.0,
            |i| {
                if (14400..24000).contains(&i) {
                    0.03
                } else {
                    0.3
                }
            },
        );
        let strength = candidates_of(&pcm);
        let found: Vec<usize> = candidate_frames(&strength)
            .into_iter()
            .filter(|n| *n >= 9)
            .collect();
        assert_eq!(found.len(), 1, "候補は 1 つ: {found:?}");
        assert!(
            (98..=106).contains(&found[0]),
            "候補は戻した位置の近く: {found:?}"
        );
        assert!(strength[found[0]] >= 0.5 && strength[found[0]] <= 1.0);
    }

    #[test]
    fn equal_candidates_pick_the_smaller_frame() {
        let mut strength = vec![0.0; 30];
        strength[3] = 0.6;
        strength[7] = 0.6;
        let picked = pick_candidates(&strength);
        assert_eq!(candidate_frames(&picked), vec![3]);
        assert_eq!(picked[3], 0.6);
    }

    #[test]
    fn a_larger_later_peak_wins_inside_the_window() {
        let mut strength = vec![0.0; 30];
        strength[3] = 0.6;
        strength[7] = 0.7;
        assert_eq!(candidate_frames(&pick_candidates(&strength)), vec![7]);
    }

    #[test]
    fn peaks_6_frames_apart_compete_and_7_frames_apart_do_not() {
        let mut strength = vec![0.0; 30];
        strength[3] = 0.6;
        strength[9] = 0.6;
        assert_eq!(candidate_frames(&pick_candidates(&strength)), vec![3]);
        strength[9] = 0.0;
        strength[10] = 0.6;
        assert_eq!(candidate_frames(&pick_candidates(&strength)), vec![3, 10]);
    }

    #[test]
    fn threshold_is_inclusive_at_0_5() {
        let mut strength = vec![0.0; 30];
        strength[5] = 0.5;
        strength[20] = 0.499;
        let picked = pick_candidates(&strength);
        assert_eq!(candidate_frames(&picked), vec![5]);
        assert_eq!(picked[5], 0.5);
    }

    #[test]
    fn relative_flux_is_the_excess_over_one_and_a_half_times_the_local_mean() {
        // 1.0 が続く中の 1 フレームだけ 2.0。 m = (40 + 2) / 41、f = (2 - 1.5 m) / m = 19 / 42。
        let mut flux = vec![1.0; 60];
        flux[30] = 2.0;
        let relative = relative_flux(&flux);
        assert!(
            (relative[30] - 19.0 / 42.0).abs() < 1e-6,
            "{}",
            relative[30]
        );
        // 一定の値は平均の 1.5 倍に届かないので 0。
        assert!(relative[10].abs() < 1e-6, "{}", relative[10]);
        // 値が大きくなると 1.0 に収まる。
        flux[30] = 100.0;
        assert_eq!(relative_flux(&flux)[30], 1.0);
        // 端では窓を切る (± 20 フレームのうち、ある分だけの平均)。 m = (2 + 20) / 21、f = 9 / 22。
        let mut edge = vec![1.0; 60];
        edge[0] = 2.0;
        assert!((relative_flux(&edge)[0] - 9.0 / 22.0).abs() < 1e-6);
    }

    #[test]
    fn rise_is_the_clamped_increase_over_two_frames_divided_by_the_scale() {
        // [0, 0, 6, 0, 30, -5] を尺度 12 で: n = 2: (6 - 0) / 12 = 0.5、n = 3: 減る → 0、
        // n = 4: (30 - 6) / 12 → 1.0 に収まる、n = 5: (-5 - 0) → 0。 n < 2 は 0。
        let rises = rise(&[0.0, 0.0, 6.0, 0.0, 30.0, -5.0], 12.0);
        assert_eq!(rises, vec![0.0, 0.0, 0.5, 0.0, 1.0, 0.0]);
        // 有声確率の尺度 0.5: 0.25 の上昇は 0.5。
        let rises = rise(&[0.0, 0.0, 0.25], 0.5);
        assert_eq!(rises[2], 0.5);
    }

    #[test]
    fn stft_window_is_the_smallest_power_of_two_of_at_least_40_ms() {
        // 8000 Hz: 320 → 512、44100 Hz: 1764 → 2048、48000 Hz: 1920 → 2048、
        // 96000 Hz: 3840 → 4096、384000 Hz: 15360 → 16384。
        assert_eq!(stft_frame_len(8000), 512);
        assert_eq!(stft_frame_len(44100), 2048);
        assert_eq!(stft_frame_len(48000), 2048);
        assert_eq!(stft_frame_len(96000), 4096);
        assert_eq!(stft_frame_len(384000), 16384);
    }

    #[test]
    fn stop_is_asked_before_every_1024_frames_and_none_is_returned_when_it_says_stop() {
        // 8000 Hz、ホップ 40、3000 フレーム: 区切りは 0、1024、2048 フレームの前。
        let frame_count = 3000;
        let pcm = vec![0.0_f32; frame_count * 40];
        let loudness = vec![-120.0_f32; frame_count];
        let probability = vec![0.0_f32; frame_count];
        let mut asked = Vec::new();
        let result = onset_strength(&pcm, 8000, 40, &loudness, &probability, &mut |done| {
            asked.push(done);
            false
        });
        assert_eq!(result, Some(vec![0.0; frame_count]));
        assert_eq!(asked, vec![0.0, 1024.0 / 3000.0, 2048.0 / 3000.0]);
        let mut calls = 0;
        let result = onset_strength(&pcm, 8000, 40, &loudness, &probability, &mut |_| {
            calls += 1;
            calls == 2
        });
        assert_eq!(result, None);
        assert_eq!(calls, 2);
    }

    #[test]
    fn non_finite_samples_are_treated_as_zero() {
        // 0.3 s まで 0.3、0.3-0.5 s は 0.03、0.5 s から 0.3 に戻る (フレーム 100 に候補がある)。 戻す位置の近く
        // (フレーム 101 の窓の中) に有限でないサンプルを置く。
        let mut pcm = voice(
            SAMPLE_RATE,
            48000,
            8,
            |_| 6900.0,
            |i| {
                if (14400..24000).contains(&i) {
                    0.03
                } else {
                    0.3
                }
            },
        );
        let mut cleaned = pcm.clone();
        for (index, value) in [
            (24200, f32::NAN),
            (24300, f32::INFINITY),
            (24301, f32::NEG_INFINITY),
        ] {
            pcm[index] = value;
            cleaned[index] = 0.0;
        }
        let frame_count = pcm.len().div_ceil(HOP);
        let loudness = frame_loudness_db(&cleaned, HOP, frame_count, &mut |_| false)
            .expect("キャンセルしない");
        let probability = vec![1.0_f32; frame_count];
        let run = |pcm: &[f32]| {
            onset_strength(pcm, SAMPLE_RATE, HOP, &loudness, &probability, &mut |_| {
                false
            })
            .expect("キャンセルしない")
        };
        let with_non_finite = run(&pcm);
        assert_eq!(with_non_finite, run(&cleaned));
        assert!(
            !candidate_frames(&with_non_finite)
                .into_iter()
                .filter(|n| *n >= 9)
                .collect::<Vec<_>>()
                .is_empty(),
            "戻した位置の候補が残る"
        );
        assert!(
            with_non_finite
                .iter()
                .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
        );
    }
}
