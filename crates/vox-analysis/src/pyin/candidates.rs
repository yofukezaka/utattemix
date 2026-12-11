//! pYIN の 1 フレームぶんの F0 の候補。 累積平均正規化差分から、閾値ごとの最初の極小を候補にする。

use std::sync::OnceLock;

/// 閾値の数。 閾値は `0.01 × k` (k = 1..=100)。
const THRESHOLD_COUNT: usize = 100;
/// 閾値を引いた分布 Beta(α, β) の α。 確率密度は `x^(α−1) (1−x)^(β−1)`。
const BETA_ALPHA: i32 = 2;
/// 閾値を引いた分布 Beta(α, β) の β。
const BETA_BETA: i32 = 18;
/// どの閾値でも谷が見つからなかった分の重みに掛け、`d'` が最小の τ に足す係数。
const FALLBACK_SCALE: f64 = 0.01;
/// 候補の音高の下限 (セント。 55 Hz)。
const MIN_CENTS: f64 = 3300.0;
/// 候補の音高の上限 (セント。 1760 Hz)。
const MAX_CENTS: f64 = 9300.0;

/// F0 の候補 1 つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Candidate {
    /// 音高 (セント。 `6900 + 1200 × log2(f / 440)`)。 常に 3300 セント (55 Hz) 以上 9300 セント (1760 Hz) 以下で、有限。
    /// 遅れの範囲が外へ丸められる分と、放物線補間で動く分は、この範囲に収める。
    pub cents: f64,
    /// この候補が F0 である確率 (0.0 より大きい)。 そのフレームの候補の確率の和は、丸めの誤差の範囲で 1.0 以下。
    /// 使う側で 0.0〜1.0 に収める。
    pub probability: f64,
}

/// 差分関数 `d` から累積平均正規化差分 `d'` を `out` に書く。
///
/// `d'(0) = 1`、`d'(τ) = d(τ) / ((1/τ) Σ_{j=1}^{τ} d(j))`。 累積の和が 0 のときは `d'(τ) = 1` とする (0 で割らない)。
///
/// # Panics
///
/// `d` と `out` の長さが違うとき。
pub(crate) fn cumulative_mean_normalized(d: &[f64], out: &mut [f64]) {
    assert_eq!(d.len(), out.len(), "d and out must have the same length");
    let Some(first) = out.first_mut() else {
        return;
    };
    *first = 1.0;
    let mut running_sum = 0.0;
    for lag in 1..d.len() {
        running_sum += d[lag];
        out[lag] = if running_sum > 0.0 {
            d[lag] * lag as f64 / running_sum
        } else {
            1.0
        };
    }
}

/// k 番目 (1 始まり) の閾値。
fn threshold(k: usize) -> f64 {
    0.01 * k as f64
}

/// 閾値ごとの重み (Beta(2, 18) の確率密度を各閾値で求め、和が 1 になるように割ったもの)。
/// 添字は `k − 1`。 ベータ関数の定数は割ると消えるので計算しない。
fn threshold_weights() -> &'static [f64; THRESHOLD_COUNT] {
    static WEIGHTS: OnceLock<[f64; THRESHOLD_COUNT]> = OnceLock::new();
    WEIGHTS.get_or_init(|| {
        let mut weights = [0.0; THRESHOLD_COUNT];
        for (index, slot) in weights.iter_mut().enumerate() {
            let x = threshold(index + 1);
            *slot = x.powi(BETA_ALPHA - 1) * (1.0 - x).max(0.0).powi(BETA_BETA - 1);
        }
        let total: f64 = weights.iter().sum();
        for slot in &mut weights {
            *slot /= total;
        }
        weights
    })
}

/// `lag` から `d'` が増えに転じるまで (`upper` まで) 進めた、極小の位置。
fn walk_to_local_minimum(d_prime: &[f64], mut lag: usize, upper: usize) -> usize {
    while lag < upper && d_prime[lag + 1] < d_prime[lag] {
        lag += 1;
    }
    lag
}

/// `values` の 3 点 (`lag − 1`・`lag`・`lag + 1`) による放物線の頂点の位置。
///
/// 3 点が揃い、`lag` が極小 (両隣以下) で、放物線の分母が正のときだけ `Some` (頂点は `lag ± 0.5` の中)。
fn parabolic_vertex(values: &[f64], lag: usize) -> Option<f64> {
    if lag == 0 || lag + 1 >= values.len() {
        return None;
    }
    let (left, middle, right) = (values[lag - 1], values[lag], values[lag + 1]);
    let denominator = 2.0 * (left - 2.0 * middle + right);
    (middle <= left && middle <= right && denominator > 0.0)
        .then(|| lag as f64 + (left - right) / denominator)
}

/// 極小の位置 `lag` を、放物線補間で小数にする。
///
/// 補間は、累積平均で割る前の差分関数 `d` (`difference`) の 3 点で行う。 `d'` は τ が大きいほど累積平均の分母が
/// 変わるため、谷の左右が非対称になり、1 周期のサンプル数が少ないとき (8000 Hz の 1000 Hz で 8 サンプル) に
/// 谷の位置を数セントから十数セントずらす。 `d` は周期的な信号で谷の左右がほぼ対称。
/// `d` が `lag` で極小でないとき (`d'` の谷と `d` の谷がずれるとき) は、`d'` の 3 点の補間にする。
/// どちらも使えないときは、整数の `lag` のまま。
fn refine_lag(d_prime: &[f64], difference: &[f64], lag: usize) -> f64 {
    parabolic_vertex(difference, lag)
        .or_else(|| parabolic_vertex(d_prime, lag))
        .unwrap_or(lag as f64)
}

/// `d'` の `tau_min..=tau_max` から、F0 の候補を遅れ (τ) の小さい順に返す。
///
/// 閾値 `0.01 × k` (k = 1..=100) ごとに、`d'` が閾値未満になる最初の τ から増えに転じるまで進めた極小を候補にし、
/// その閾値の重みを足す。 どの閾値でも見つからない分の重みの和の 0.01 倍は、`d'` が最小の τ (同じ値なら小さい τ) に足す。
/// 同じ τ の候補は確率を合わせる。 候補の τ は放物線補間で小数にする (補間は差分関数 `difference` の 3 点。 `refine_lag` を参照)。
/// `difference` は `d'` の元の差分関数 `d` で、`d_prime` と同じ長さ。
/// 範囲が空 (`tau_min > tau_max`、または `d_prime` が `tau_min` に届かない) なら空を返す。
/// 重みが 0 の閾値 (1.0) だけで見つかった谷は、確率 0 の候補を作らない。
/// 候補の音高は 3300 セント (55 Hz) 以上 9300 セント (1760 Hz) 以下に収める。
///
/// # Panics
///
/// `tau_min` が 0 のとき (debug ビルドのみ。 周波数が無限大になる)。 `tau_min` は 1 以上でなければならない。
pub(crate) fn frame_candidates(
    d_prime: &[f64],
    difference: &[f64],
    tau_min: usize,
    tau_max: usize,
    sample_rate: u32,
) -> Vec<Candidate> {
    debug_assert!(tau_min >= 1, "tau_min must be at least 1");
    let upper = tau_max.min(d_prime.len().saturating_sub(1));
    if d_prime.is_empty() || tau_min > upper {
        return Vec::new();
    }
    let weights = threshold_weights();

    // 閾値を 1 回の走査で割り当てる。 大きい閾値ほど早く下回るので、割り当て済みの k は
    // `lowest_found..=THRESHOLD_COUNT` の連続した範囲になる (`first_lag[k − 1]` が k の最初の τ)
    let mut first_lag = [0_usize; THRESHOLD_COUNT];
    let mut lowest_found = THRESHOLD_COUNT + 1;
    let mut best_lag = tau_min;
    let mut best_value = d_prime[tau_min];
    for (lag, &value) in d_prime.iter().enumerate().take(upper + 1).skip(tau_min) {
        if value < best_value {
            best_value = value;
            best_lag = lag;
        }
        while lowest_found > 1 && value < threshold(lowest_found - 1) {
            lowest_found -= 1;
            first_lag[lowest_found - 1] = lag;
        }
        if lowest_found == 1 {
            break;
        }
    }

    // 同じ τ の候補は確率を合わせる (整数の τ で合わせてから補間する)
    let mut merged: Vec<(usize, f64)> = Vec::new();
    // 重みが 0 の閾値 (1.0) だけで見つかった谷は、確率 0 の候補を作らない
    let mut add = |lag: usize, probability: f64| {
        if probability <= 0.0 {
            return;
        }
        match merged.iter_mut().find(|(l, _)| *l == lag) {
            Some((_, total)) => *total += probability,
            None => merged.push((lag, probability)),
        }
    };
    let mut previous: Option<(usize, usize)> = None;
    for k in lowest_found..=THRESHOLD_COUNT {
        let start = first_lag[k - 1];
        let lag = match previous {
            Some((previous_start, previous_lag)) if previous_start == start => previous_lag,
            _ => walk_to_local_minimum(d_prime, start, upper),
        };
        previous = Some((start, lag));
        add(lag, weights[k - 1]);
    }
    if lowest_found > 1 {
        let not_found: f64 = weights[..lowest_found - 1].iter().sum();
        add(best_lag, FALLBACK_SCALE * not_found);
    }

    merged.sort_by_key(|&(lag, _)| lag);
    merged
        .into_iter()
        .map(|(lag, probability)| {
            let frequency = f64::from(sample_rate) / refine_lag(d_prime, difference, lag);
            Candidate {
                cents: (6900.0 + 1200.0 * (frequency / 440.0).log2()).clamp(MIN_CENTS, MAX_CENTS),
                probability,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_mean_normalized_matches_hand_computed_values() {
        let mut out = [0.0; 5];
        cumulative_mean_normalized(&[0.0, 4.0, 8.0, 4.0, 0.0], &mut out);
        for (got, want) in out.iter().zip([1.0, 1.0, 4.0 / 3.0, 0.75, 0.0]) {
            assert!((got - want).abs() < 1e-12, "{got} != {want}");
        }
    }

    #[test]
    fn zero_difference_does_not_divide_by_zero() {
        let mut out = [0.0; 4];
        cumulative_mean_normalized(&[0.0, 0.0, 0.0, 0.0], &mut out);
        assert_eq!(out, [1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn single_symmetric_dip_gives_one_candidate_at_its_lag() {
        // τ = 10 に深さ 0.05 の対称な谷。 sample_rate 1000 なら 100 Hz = 6900 + 1200 × log2(100 / 440) セント
        let mut d_prime = vec![1.0; 21];
        d_prime[9] = 0.5;
        d_prime[10] = 0.05;
        d_prime[11] = 0.5;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!((c[0].cents - 4_334.995_771_5).abs() < 1e-6);
        assert!(c[0].probability > 0.70 && c[0].probability < 0.80);
    }

    /// 谷が 1 つだけの `d'` (谷の底は τ = 10) を作る。 まわりの値は 1.0、隣は 0.5。
    fn dip_at_ten(depth: f64) -> Vec<f64> {
        let mut d_prime = vec![1.0; 21];
        d_prime[9] = 0.5;
        d_prime[10] = depth;
        d_prime[11] = 0.5;
        d_prime
    }

    #[test]
    fn dip_just_below_a_threshold_is_found_by_that_threshold() {
        // 閾値は 0.01 × k。 深さ 0.0499 は k = 5 (0.05) 以上で見つかり、k = 1..=4 の重みの 0.01 倍だけが最小の τ に足される
        let c = frame_candidates(&dip_at_ten(0.0499), &dip_at_ten(0.0499), 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].probability - 0.794_662_304_3).abs() < 1e-9,
            "{}",
            c[0].probability
        );
    }

    #[test]
    fn dip_just_above_a_threshold_is_not_found_by_that_threshold() {
        // 深さ 0.0501 は k = 6 (0.06) 以上で見つかる。 k = 1..=5 は見つからず、その重みの 0.01 倍だけが足される
        let c = frame_candidates(&dip_at_ten(0.0501), &dip_at_ten(0.0501), 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].probability - 0.723_676_678_6).abs() < 1e-9,
            "{}",
            c[0].probability
        );
    }

    #[test]
    fn dip_equal_to_a_threshold_is_not_found_by_that_threshold() {
        // 閾値は「未満」。 深さ 0.05 は k = 5 (0.01 × 5 = 0.05 ちょうど) では見つからず、k = 6 以上で見つかる
        let c = frame_candidates(&dip_at_ten(0.05), &dip_at_ten(0.05), 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].probability - 0.723_676_678_6).abs() < 1e-9,
            "{}",
            c[0].probability
        );
    }

    #[test]
    fn no_dip_gives_only_the_fallback_at_the_smallest_value() {
        // すべて 1.0 の d' はどの閾値 (最大 1.0) でも「未満」にならない。 確率は全重みの和 (1.0) の 0.01 倍で、
        // 同じ値のときは最小の τ (tau_min = 2。 sample_rate 1000 なら 500 Hz) に足される
        let c = frame_candidates(&[1.0; 21], &[1.0; 21], 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!((c[0].probability - 0.01).abs() < 1e-12);
        assert!((c[0].cents - 7_121.309_485_4).abs() < 1e-6);
    }

    #[test]
    fn two_dips_give_two_candidates_in_lag_order() {
        // τ = 6 の深さ 0.155 (k = 16 以上で見つかる) と、τ = 14 の深さ 0.025 (k = 3 以上で見つかる)。
        // k = 3..=15 は先に τ = 14 の谷が閾値を下回り、k = 1・2 は見つからず、その重みの 0.01 倍が最小の τ = 14 に足される
        let mut d_prime = vec![1.0; 21];
        d_prime[5] = 0.9;
        d_prime[6] = 0.155;
        d_prime[7] = 0.9;
        d_prime[13] = 0.9;
        d_prime[14] = 0.025;
        d_prime[15] = 0.9;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 1000);
        assert_eq!(c.len(), 2);
        // τ の小さい順 = 音高の高い順
        assert!((c[0].cents - 5_219.354_484_5).abs() < 1e-6);
        assert!((c[1].cents - 3_752.483_578_9).abs() < 1e-6);
        assert!((c[0].probability - 0.183_184_275_1).abs() < 1e-9);
        assert!((c[1].probability - 0.740_024_363_6).abs() < 1e-9);
    }

    #[test]
    fn walk_goes_down_the_slope_to_the_local_minimum() {
        // 閾値を最初に下回るのは τ = 8 (0.4) だが、そこから d' が増えに転じる τ = 10 (0.02) まで進める
        let mut d_prime = vec![1.0; 21];
        d_prime[8] = 0.4;
        d_prime[9] = 0.2;
        d_prime[10] = 0.02;
        d_prime[11] = 0.4;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 1000);
        // 谷の途中 (τ = 8・9) の候補は残らず、τ = 10 の 1 つにまとまる。 補間の移動量は (0.2 − 0.4) / (2 (0.2 − 0.04 + 0.4)) で τ = 9.8214...
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 4_366.190_021_7).abs() < 1e-6,
            "{}",
            c[0].cents
        );
        // k = 1・2 (閾値 0.01・0.02) は見つからず、その重みの 0.01 倍だけが足される
        assert!(
            (c[0].probability - 0.923_208_638_7).abs() < 1e-9,
            "{}",
            c[0].probability
        );
    }

    #[test]
    fn parabolic_interpolation_shifts_the_lag() {
        // a = 0.2、b = 0.05、c = 0.5 の谷。 補間の移動量は (a − c) / (2 (a − 2b + c)) = −0.25 なので τ = 9.75 (1000 / 9.75 Hz)
        let mut d_prime = vec![1.0; 21];
        d_prime[9] = 0.2;
        d_prime[10] = 0.05;
        d_prime[11] = 0.5;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 4_378.826_822_7).abs() < 1e-6,
            "{}",
            c[0].cents
        );
    }

    #[test]
    fn interpolation_uses_the_difference_function_when_it_has_a_local_minimum() {
        // 累積平均で割った `d'` は谷の左右で非対称になり、補間が谷の位置をずらす。 補間は割る前の `d` の 3 点で行う。
        // `d'` は τ = 10 を中心に対称 (0.5、0.05、0.5) で、`d` は (4、1、3) の谷。
        // 移動量は (4 − 3) / (2 (4 − 2 + 3)) = 0.1 なので τ = 10.1 (1000 / 10.1 Hz)
        let mut d_prime = vec![1.0; 21];
        d_prime[9] = 0.5;
        d_prime[10] = 0.05;
        d_prime[11] = 0.5;
        let mut difference = vec![5.0; 21];
        difference[9] = 4.0;
        difference[10] = 1.0;
        difference[11] = 3.0;
        let c = frame_candidates(&d_prime, &difference, 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 4_317.769_419_9).abs() < 1e-6,
            "{}",
            c[0].cents
        );
    }

    #[test]
    fn interpolation_falls_back_to_the_normalized_difference_when_d_has_no_local_minimum() {
        // `d` が τ = 10 で極小でない (右下がり) ときは、`d'` の 3 点 (0.2、0.05、0.5) の補間 (τ = 9.75) にする
        let mut d_prime = vec![1.0; 21];
        d_prime[9] = 0.2;
        d_prime[10] = 0.05;
        d_prime[11] = 0.5;
        let mut difference = vec![5.0; 21];
        difference[9] = 3.0;
        difference[10] = 2.0;
        difference[11] = 1.0;
        let c = frame_candidates(&d_prime, &difference, 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 4_378.826_822_7).abs() < 1e-6,
            "{}",
            c[0].cents
        );
    }

    #[test]
    fn flat_bottom_keeps_the_integer_lag() {
        // a = b = c (放物線の分母が 0) のときは整数の τ のまま。 τ = tau_min = 2 の 500 Hz
        let mut d_prime = vec![0.05; 21];
        d_prime[0] = 1.0;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 7_121.309_485_4).abs() < 1e-6,
            "{}",
            c[0].cents
        );
        assert!(c[0].cents.is_finite());
    }

    #[test]
    fn minimum_outside_the_search_range_is_not_interpolated_toward() {
        // tau_min = 2 の左隣 (τ = 1) が 0.0 で、τ = 2 (0.04) の谷ではない。 谷でないので整数の τ = 2 のまま (500 Hz)
        let mut d_prime = vec![1.0; 21];
        d_prime[1] = 0.0;
        d_prime[2] = 0.04;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 1000);
        assert!(!c.is_empty());
        assert!(
            (c[0].cents - 7_121.309_485_4).abs() < 1e-6,
            "{}",
            c[0].cents
        );
    }

    #[test]
    fn dip_at_the_last_lag_does_not_read_past_the_end() {
        // τ = tau_max = 20 (配列の最後) の谷は、右隣がないので整数の τ のまま (sample_rate 2000 なら 2000 / 20 = 100 Hz)
        let mut d_prime = vec![1.0; 21];
        d_prime[19] = 0.5;
        d_prime[20] = 0.05;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 2000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 4_334.995_771_5).abs() < 1e-6,
            "{}",
            c[0].cents
        );
    }

    #[test]
    fn cents_above_the_upper_limit_are_clamped_to_1760_hz() {
        // 8000 Hz では tau_min = 4 (2000 Hz = 約 9521 セント)。 1760 Hz = 9300 セントに収める
        let mut d_prime = vec![1.0; 147];
        d_prime[3] = 0.5;
        d_prime[4] = 0.05;
        d_prime[5] = 0.5;
        let c = frame_candidates(&d_prime, &d_prime, 4, 146, 8000);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].cents, 9300.0);
    }

    #[test]
    fn interpolation_past_the_upper_limit_is_clamped_to_1760_hz() {
        // 44100 Hz では tau_min = 25 (1764 Hz)。 τ = 25 の谷を補間で小さい側へ (τ = 24.75、約 1782 Hz) 動かしても 9300 セント
        let mut d_prime = vec![1.0; 803];
        d_prime[24] = 0.2;
        d_prime[25] = 0.05;
        d_prime[26] = 0.5;
        let c = frame_candidates(&d_prime, &d_prime, 25, 802, 44100);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].cents, 9300.0);
    }

    #[test]
    fn cents_below_the_lower_limit_are_clamped_to_55_hz() {
        // 44100 Hz では tau_max = 802 (約 54.99 Hz = 約 3299.6 セント)。 55 Hz = 3300 セントに収める
        let mut d_prime = vec![1.0; 803];
        d_prime[801] = 0.5;
        d_prime[802] = 0.05;
        let c = frame_candidates(&d_prime, &d_prime, 25, 802, 44100);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].cents, 3300.0);
    }

    #[test]
    fn cents_inside_the_range_are_not_changed_by_the_clamp() {
        // 44100 Hz の τ = 100 は 441 Hz = 約 6903.93 セント
        let mut d_prime = vec![1.0; 803];
        d_prime[99] = 0.5;
        d_prime[100] = 0.05;
        d_prime[101] = 0.5;
        let c = frame_candidates(&d_prime, &d_prime, 25, 802, 44100);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 6_903.930_158_4).abs() < 1e-6,
            "{}",
            c[0].cents
        );
    }

    #[test]
    fn dip_found_only_by_the_zero_weight_threshold_gives_no_candidate() {
        // 閾値 1.0 (k = 100) の重みは 0。 τ = 6 の深さ 0.995 は k = 100 でしか見つからないので、確率 0.0 の候補を作らない。
        // τ = 14 の深さ 0.5 は k = 51 以上で見つかる
        let mut d_prime = vec![1.0; 21];
        d_prime[6] = 0.995;
        d_prime[14] = 0.5;
        let c = frame_candidates(&d_prime, &d_prime, 2, 20, 1000);
        assert_eq!(c.len(), 1);
        assert!(
            (c[0].cents - 3_752.483_578_9).abs() < 1e-6,
            "{}",
            c[0].cents
        );
        assert!(c[0].probability > 0.0);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "tau_min")]
    fn zero_tau_min_is_rejected_in_debug_builds() {
        let _ = frame_candidates(&[1.0; 21], &[1.0; 21], 0, 20, 1000);
    }
}
