//! 音程の半音からのずれの推定。 音符分割の HMM の音高の状態をずらす量を、トラックの有声のフレームの
//! F0 から 1 つ求める。
//!
//! 各フレームの F0 の端数 (100 セントで割った余り) をそのまま円周平均すると、半振幅が約 38 セントを超える
//! ビブラートで推定が 50 セント反転する。 そこで、連続した有声の区間ごとに F0 を移動平均で平滑し、平滑値が
//! 前後の窓の中であまり動かない「安定したフレーム」だけの端数を、100 セントを 1 周とする角度として円周平均する。
//! 選択肢と試作の結果は `docs/thoughts/2026-12-12-f042-tuning-offset-estimator.md` に記録している。

use std::f64::consts::PI;

use vox_model::Cents;

use crate::stats::frames_within;

/// 平滑 (中心の移動平均) の、中心から片側の長さ (ms)。 区間の端では窓を区間の中に切り詰める。
const SMOOTH_HALF_MS: u64 = 200;
/// 安定の判定の窓の、中心から片側の長さ (ms)。 窓が区間に収まるフレームだけを数える。
const STABLE_HALF_MS: u64 = 250;
/// 安定の判定の窓の中の平滑値の、最大 − 最小の上限 (セント)。
const STABLE_RANGE_CENTS: f64 = 20.0;
/// 安定したフレームの長さの下限 (ms)。 これ未満ならずれを 0 とする。
const MIN_STABLE_MS: u64 = 100;
/// 合成ベクトルの長さ (安定したフレーム 1 つあたり) の下限。 これ未満なら向きが定まらないとして、ずれを 0 とする。
const MIN_RESULTANT: f64 = 0.3;

/// 安定したフレームの端数の、円周の上の和。
#[derive(Debug, Clone, Copy, PartialEq)]
struct FractionSums {
    /// 角度の cos の和。
    cos: f64,
    /// 角度の sin の和。
    sin: f64,
    /// 安定したフレームの数。
    count: usize,
}

/// 音程の半音からのずれを推定する (セント。 -50 を超え +50 以下)。
///
/// `f0` は解析のフレームごとの F0 (有声のフレームだけが持つ)。 有声のフレームがないとき、安定したフレームが
/// 100 ms 未満のとき、合成ベクトルが短くて向きが定まらないときは 0.0。 フレームの順に逐次に求めるので、
/// スレッドの数によらずビット単位で同じ値になる。
pub(crate) fn estimate_tuning_offset(f0: &[Option<Cents>], hop: usize, sample_rate: u32) -> f64 {
    let sums = stable_fraction_sums(f0, hop, sample_rate);
    offset_from_sums(sums, frames_within(MIN_STABLE_MS, hop, sample_rate))
}

/// 連続した有声の区間ごとに F0 を平滑し、安定したフレームの端数 (100 セントで割った余り) を、100 セントを
/// 1 周とする角度として足す。
///
/// 平滑は中心の移動平均 (前後 `SMOOTH_HALF_MS`。 区間の端では窓を区間の中に切り詰める)。 安定したフレームは、
/// 前後 `STABLE_HALF_MS` の窓が区間に収まり、窓の中の平滑値の最大 − 最小が `STABLE_RANGE_CENTS` 以下のフレーム。
fn stable_fraction_sums(f0: &[Option<Cents>], hop: usize, sample_rate: u32) -> FractionSums {
    let smooth_half = frames_within(SMOOTH_HALF_MS, hop, sample_rate);
    let stable_half = frames_within(STABLE_HALF_MS, hop, sample_rate);
    let mut sums = FractionSums {
        cos: 0.0,
        sin: 0.0,
        count: 0,
    };
    let mut start = 0;
    while start < f0.len() {
        if f0[start].is_none() {
            start += 1;
            continue;
        }
        let end = start
            + f0[start..]
                .iter()
                .take_while(|frame| frame.is_some())
                .count();
        let values: Vec<f64> = f0[start..end]
            .iter()
            .map(|frame| frame.expect("有声の区間").0)
            .collect();
        let smoothed = smooth(&values, smooth_half);
        add_stable_fractions(&smoothed, stable_half, &mut sums);
        start = end;
    }
    sums
}

/// 中心の移動平均。 `index` の値は `values[index − half..=index + half]` の平均 (区間の外は含めない)。
fn smooth(values: &[f64], half: usize) -> Vec<f64> {
    (0..values.len())
        .map(|index| {
            let window = &values[index.saturating_sub(half)..values.len().min(index + half + 1)];
            window.iter().sum::<f64>() / window.len() as f64
        })
        .collect()
}

/// 平滑値 `smoothed` (連続した有声の区間 1 つ) の安定したフレームの端数を `sums` に足す。
fn add_stable_fractions(smoothed: &[f64], half: usize, sums: &mut FractionSums) {
    if smoothed.len() < 2 * half + 1 {
        return;
    }
    for index in half..smoothed.len() - half {
        let window = &smoothed[index - half..=index + half];
        let (low, high) = window
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                (low.min(*value), high.max(*value))
            });
        if high - low <= STABLE_RANGE_CENTS {
            let angle = 2.0 * PI * smoothed[index].rem_euclid(100.0) / 100.0;
            sums.cos += angle.cos();
            sums.sin += angle.sin();
            sums.count += 1;
        }
    }
}

/// 端数の和からずれを求める。 安定したフレームが `min_count` 未満、または合成ベクトルの長さ (フレーム 1 つ
/// あたり) が `MIN_RESULTANT` 未満なら 0.0。 値は -50 を超え +50 以下 (`atan2` が -50 以下を返したら 100 を足す)。
fn offset_from_sums(sums: FractionSums, min_count: usize) -> f64 {
    if sums.count == 0 || sums.count < min_count {
        return 0.0;
    }
    let resultant = sums.cos.hypot(sums.sin) / sums.count as f64;
    if resultant < MIN_RESULTANT {
        return 0.0;
    }
    let offset = sums.sin.atan2(sums.cos) * 100.0 / (2.0 * PI);
    if offset <= -50.0 {
        offset + 100.0
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: usize = 240;
    const SAMPLE_RATE: u32 = 48000;
    /// 解析のフレームのレート (Hz)。
    const FRAME_RATE: f64 = 200.0;

    /// 円周 (100 セント) の上の距離。
    fn circ(estimate: f64, truth: f64) -> f64 {
        ((estimate - truth + 50.0).rem_euclid(100.0) - 50.0).abs()
    }

    /// (中心の音高, フレーム数, ビブラートの有無) の列から F0 の列を作る。 先頭は無声 20 フレーム (0.1 s)、
    /// 音の間は無声 8 フレーム (40 ms)。 ビブラートは `amplitude × sin(2π × 5.5 × t)` (t は音の始まりから
    /// の秒)。 すべての音に `offset` を足す。
    fn sequence(parts: &[(f64, usize, bool)], offset: f64, amplitude: f64) -> Vec<Option<Cents>> {
        let mut f0: Vec<Option<Cents>> = vec![None; 20];
        for (index, (base, count, vibrato)) in parts.iter().enumerate() {
            if index > 0 {
                f0.extend(std::iter::repeat_n(None, 8));
            }
            for frame in 0..*count {
                let t = frame as f64 / FRAME_RATE;
                let swing = if *vibrato {
                    amplitude * (2.0 * PI * 5.5 * t).sin()
                } else {
                    0.0
                };
                f0.push(Some(Cents(base + offset + swing)));
            }
        }
        f0
    }

    /// 安定 0.8 s、ビブラート 0.8 s、安定 0.8 s、ビブラート 0.8 s の音の列。
    fn mixed(offset: f64, amplitude: f64) -> Vec<Option<Cents>> {
        sequence(
            &[
                (6900.0, 160, false),
                (7100.0, 160, true),
                (7200.0, 160, false),
                (6700.0, 160, true),
            ],
            offset,
            amplitude,
        )
    }

    fn estimate(f0: &[Option<Cents>]) -> f64 {
        estimate_tuning_offset(f0, HOP, SAMPLE_RATE)
    }

    fn assert_in_range(estimate: f64) {
        assert!(estimate > -50.0 && estimate <= 50.0, "範囲の外: {estimate}");
    }

    #[test]
    fn t1_estimates_the_offset_of_a_mixed_sequence() {
        for offset in [0.0, 49.0, -49.0] {
            let found = estimate(&mixed(offset, 30.0));
            assert!(circ(found, offset) <= 2.0, "d = {offset}: {found}");
            assert_in_range(found);
        }
    }

    #[test]
    fn t1_the_seam_at_plus_minus_50_points_to_the_same_states() {
        let found = estimate(&mixed(50.0, 40.0));
        assert!(circ(found, 50.0) <= 2.0, "d = 50: {found}");
        assert_in_range(found);
        for offset in [45.0, -45.0] {
            let found = estimate(&mixed(offset, 40.0));
            assert!(circ(found, offset) <= 2.0, "d = {offset}: {found}");
        }
    }

    #[test]
    fn t1_a_wide_vibrato_does_not_flip_the_estimate() {
        // 振れ幅 80・90・98 セント (100 セント未満) の 1.2 s の音。
        for offset in [0.0, 49.0] {
            for amplitude in [40.0, 45.0, 49.0] {
                let f0 = sequence(&[(6900.0, 240, true)], offset, amplitude);
                let found = estimate(&f0);
                assert!(
                    circ(found, offset) <= 2.0,
                    "d = {offset}, A = {amplitude}: {found}"
                );
            }
        }
    }

    #[test]
    fn t1_no_voiced_frames_give_zero() {
        assert_eq!(estimate(&[]), 0.0);
        assert_eq!(estimate(&vec![None; 100]), 0.0);
    }

    #[test]
    fn t1_an_undefined_direction_gives_zero() {
        // 端数が 0・25・50・75 セントの 4 つの安定した音 (各 0.8 s): 安定したフレームは下限 (20 フレーム) を
        // 超えるが、合成ベクトルが打ち消し合う。
        let f0 = sequence(
            &[
                (6900.0, 160, false),
                (6925.0, 160, false),
                (6950.0, 160, false),
                (6975.0, 160, false),
            ],
            0.0,
            0.0,
        );
        assert!(stable_fraction_sums(&f0, HOP, SAMPLE_RATE).count >= 20);
        assert_eq!(estimate(&f0), 0.0);
    }

    #[test]
    fn stable_frames_need_a_window_inside_the_run() {
        // 200 フレーム/s では前後 50 フレームの窓で、窓が区間に収まるフレームは n − 100 個。
        // 下限は 20 フレーム (100 ms)。 119 フレームの区間は 19 個、120 フレームは 20 個。
        let short = vec![Some(Cents(6920.0)); 119];
        assert_eq!(estimate(&short), 0.0);
        let long = vec![Some(Cents(6920.0)); 120];
        let found = estimate(&long);
        assert!((found - 20.0).abs() <= 1e-9, "{found}");
    }

    #[test]
    fn stability_threshold_is_20_cents_over_the_window() {
        // 6900 + s × k の直線 (k はフレームの番号、200 フレーム)。 窓 (101 フレーム) の幅は 100 × s で、
        // 20 セントの境目は s = 0.2。 平滑の窓が区間の端で切り詰められるので、端の近くは傾きが緩くなり、
        // s = 0.208 でも安定になる。
        let count_of = |slope: f64| {
            let f0: Vec<Option<Cents>> = (0..200)
                .map(|k| Some(Cents(6900.0 + slope * k as f64)))
                .collect();
            stable_fraction_sums(&f0, HOP, SAMPLE_RATE).count
        };
        // 窓が区間に収まる 50〜149 の 100 フレームは、幅 19.2 ですべて安定。
        assert_eq!(count_of(0.192), 100);
        // 幅 20.8 で、内側の一部は不安定 (端の近くの 66 フレームだけが安定)。
        assert_eq!(count_of(0.208), 66);
    }

    #[test]
    fn the_seam_at_minus_50_is_returned_as_plus_50() {
        // 角度がちょうど −π (cos < 0、sin = −0.0) のとき atan2 は −50 を返すので、+50 にする。
        let on_the_seam = FractionSums {
            cos: -100.0,
            sin: -0.0,
            count: 100,
        };
        assert_eq!(offset_from_sums(on_the_seam, 20), 50.0);
        // 継ぎ目のすぐ内側 (sin < 0) は、−50 を超える値のまま (−100 / 6.28 ≒ −49.84)。
        let inside = FractionSums {
            cos: -100.0,
            sin: -1.0,
            count: 100,
        };
        let found = offset_from_sums(inside, 20);
        assert!((found - -49.841).abs() <= 1e-3, "{found}");
        // 反対側のすぐ内側 (sin > 0) は +49.84。
        let other_side = FractionSums {
            cos: -100.0,
            sin: 1.0,
            count: 100,
        };
        let found = offset_from_sums(other_side, 20);
        assert!((found - 49.841).abs() <= 1e-3, "{found}");
    }

    #[test]
    fn resultant_threshold_is_0_3() {
        let sums_of = |resultant: f64| FractionSums {
            cos: resultant * 100.0 * (0.4 * PI).cos(),
            sin: resultant * 100.0 * (0.4 * PI).sin(),
            count: 100,
        };
        // 向きは 0.4π = 20 セント。
        let found = offset_from_sums(sums_of(0.31), 20);
        assert!((found - 20.0).abs() <= 1e-9, "{found}");
        assert_eq!(offset_from_sums(sums_of(0.29), 20), 0.0);
    }
}
