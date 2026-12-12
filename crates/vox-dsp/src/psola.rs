//! PSOLA (ピッチ同期の重ね合わせ) の部品。
//!
//! 有声の区間を、ピッチマークを中心にした 1 周期ごとの切り出しに分け、間隔を変えて重ね合わせる。
//! 音符の値・無声の扱い・無音化・のりしろは扱わない (vox-render の `PsolaRenderer` が扱う)。

use std::f64::consts::PI;

/// 重ね合わせた窓の和がこの値以下のサンプルは、重ね合わせの結果でなく入力を使う。
const MIN_WINDOW_SUM: f64 = 1e-6;

/// 有声の区間 `signal` の音高を、マークごとの周波数の比 `ratios` で変えて `out` に書く。
///
/// `signal` は 1 チャンネルの有声の区間、`marks` はその中のピッチマークの位置 (狭義に増える。 `signal.len()` 未満)、
/// `ratios` はマークごとの周波数の比 (`2^(変化量 / 1200)`)、`out.len()` は `signal.len()` と同じ。
///
/// 1. 分析のマーク `m_i` の切り出しは、左の幅 `m_i − m_{i−1}`・右の幅 `m_{i+1} − m_i` の非対称な Hann 窓
///    (端のマークは内側の幅を両側に使う)。
/// 2. 合成のマークは `t_0 = m_0`、`t_{k+1} = t_k + round(P(t_k) / ratio(t_k))`。 `P` と `ratio` は `t_k` に
///    最も近い分析のマークの局所周期 (両隣のマークの間隔の平均) と比。 `t_k` が最後の分析のマークを超えたら止める。
/// 3. 各合成のマークに、最も近い分析のマークの切り出しを中心を合わせて足し、同じ位置に窓の値も足す。
/// 4. 窓の和が 1e-6 より大きいサンプルは和で割る。 和がそれ以下のサンプルは `signal` の値を使う。
///
/// マークが 2 つ未満、マークが狭義に増えていない、`signal` の外にある、`signal` と `out` の長さが違うときは、
/// 変換せずに `signal` を `out` に写す (panic しない)。 比が有限の正の数でないマークは比 1 として扱う。
/// 比が 1 で、マークの間隔が一定のとき、`out` は `signal` と 1e-6 以内で一致する。
///
/// 同じ入力からビット単位で同じ結果を返す。
pub fn psola_shift(signal: &[f32], marks: &[usize], ratios: &[f64], out: &mut [f32]) {
    let copied = signal.len().min(out.len());
    out[..copied].copy_from_slice(&signal[..copied]);
    if signal.len() != out.len() || !is_usable(marks, signal.len()) {
        return;
    }
    let len = signal.len();
    let periods = local_periods(marks);
    let mut accumulated = vec![0.0_f64; len];
    let mut window_sum = vec![0.0_f64; len];
    let last_mark = marks[marks.len() - 1];
    let mut nearest = 0;
    let mut synthesis = marks[0];
    loop {
        while nearest + 1 < marks.len()
            && synthesis.abs_diff(marks[nearest + 1]) < synthesis.abs_diff(marks[nearest])
        {
            nearest += 1;
        }
        overlap_add(
            signal,
            marks,
            nearest,
            synthesis,
            &mut accumulated,
            &mut window_sum,
        );
        let ratio = ratios.get(nearest).copied().unwrap_or(1.0);
        let ratio = if ratio.is_finite() && ratio > 0.0 {
            ratio
        } else {
            1.0
        };
        let step = ((periods[nearest] / ratio).round() as usize).max(1);
        synthesis += step;
        if synthesis > last_mark {
            break;
        }
    }
    for (index, slot) in out.iter_mut().enumerate() {
        if window_sum[index] > MIN_WINDOW_SUM {
            *slot = (accumulated[index] / window_sum[index]) as f32;
        }
    }
}

/// マークが 2 つ以上で、狭義に増え、すべて `len` 未満か。
fn is_usable(marks: &[usize], len: usize) -> bool {
    marks.len() >= 2
        && marks.windows(2).all(|pair| pair[0] < pair[1])
        && marks[marks.len() - 1] < len
}

/// マークごとの局所周期 (両隣のマークの間隔の平均。 端は内側の間隔)。
fn local_periods(marks: &[usize]) -> Vec<f64> {
    let last = marks.len() - 1;
    (0..=last)
        .map(|index| {
            let before = if index > 0 {
                Some((marks[index] - marks[index - 1]) as f64)
            } else {
                None
            };
            let after = if index < last {
                Some((marks[index + 1] - marks[index]) as f64)
            } else {
                None
            };
            match (before, after) {
                (Some(before), Some(after)) => (before + after) / 2.0,
                (Some(only), None) | (None, Some(only)) => only,
                (None, None) => unreachable!("マークは 2 つ以上"),
            }
        })
        .collect()
}

/// 分析のマーク `index` の切り出しを、中心を `synthesis` に合わせて `accumulated` に足し、窓の値を `window_sum` に足す。
fn overlap_add(
    signal: &[f32],
    marks: &[usize],
    index: usize,
    synthesis: usize,
    accumulated: &mut [f64],
    window_sum: &mut [f64],
) {
    let center = marks[index];
    let (left, right) = if index == 0 {
        (marks[1] - marks[0], marks[1] - marks[0])
    } else if index == marks.len() - 1 {
        (center - marks[index - 1], center - marks[index - 1])
    } else {
        (center - marks[index - 1], marks[index + 1] - center)
    };
    let first = center.saturating_sub(left);
    let last = (center + right).min(signal.len() - 1);
    for (source, &sample) in signal.iter().enumerate().take(last + 1).skip(first) {
        let (distance, width) = if source < center {
            (center - source, left)
        } else {
            (source - center, right)
        };
        let weight = 0.5 + 0.5 * (PI * distance as f64 / width as f64).cos();
        // 合成のマークを中心にした位置。 範囲の外は捨てる
        let Some(target) = (synthesis + source).checked_sub(center) else {
            continue;
        };
        if target >= accumulated.len() {
            continue;
        }
        accumulated[target] += weight * f64::from(sample);
        window_sum[target] += weight;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_testkit::{noise, pulse_train};

    /// 200 セント上げる周波数の比 `2^(200/1200)`。
    fn up_200() -> f64 {
        2f64.powf(200.0 / 1200.0)
    }

    fn shift(signal: &[f32], marks: &[usize], ratios: &[f64]) -> Vec<f32> {
        let mut out = vec![0.0_f32; signal.len()];
        psola_shift(signal, marks, ratios, &mut out);
        out
    }

    /// 0.5 を超えるサンプルの位置。
    fn peaks(samples: &[f32]) -> Vec<usize> {
        (0..samples.len()).filter(|&i| samples[i] > 0.5).collect()
    }

    fn uniform_marks(period: usize, count: usize) -> Vec<usize> {
        (0..count).map(|i| i * period).collect()
    }

    fn assert_close(actual: &[f32], expected: &[f32], tolerance: f32, what: &str) {
        assert_eq!(actual.len(), expected.len(), "{what}: length");
        for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
            assert!((a - e).abs() <= tolerance, "{what}[{i}]: {a} != {e}");
        }
    }

    #[test]
    fn ratio_one_reproduces_the_input_between_the_first_and_last_marks() {
        let signal = noise(1, 0.5, 4800);
        let marks = uniform_marks(480, 10);
        let out = shift(&signal, &marks, &[1.0; 10]);
        assert!(signal.iter().any(|x| x.abs() > 0.1));
        assert_close(&out[0..=4320], &signal[0..=4320], 1e-6, "ratio 1");
    }

    #[test]
    fn raising_a_pulse_train_by_200_cents_gives_a_period_of_428() {
        // round(480 / 2^(1/6)) = round(427.64) = 428
        let signal = pulse_train(480, 1.0, 4800);
        let marks = uniform_marks(480, 10);
        let out = shift(&signal, &marks, &[up_200(); 10]);
        let found = peaks(&out);
        assert_eq!(found.len(), 11, "{found:?}");
        assert_eq!(found[0], 0);
        for pair in found.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((427..=429).contains(&gap), "gap {gap} in {found:?}");
        }
        for &position in &found {
            assert!(out[position] > 0.8, "[{position}] = {}", out[position]);
        }
    }

    #[test]
    fn lowering_a_pulse_train_by_200_cents_gives_a_period_of_539() {
        // round(480 × 2^(1/6)) = round(538.78) = 539
        let signal = pulse_train(480, 1.0, 4800);
        let marks = uniform_marks(480, 10);
        let ratio = 1.0 / up_200();
        let out = shift(&signal, &marks, &[ratio; 10]);
        let found = peaks(&out);
        assert_eq!(found.len(), 9, "{found:?}");
        for pair in found.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((538..=540).contains(&gap), "gap {gap} in {found:?}");
        }
    }

    #[test]
    fn each_mark_uses_its_own_ratio() {
        // マーク 0〜4 は比 1 (間隔 480 のまま)、マーク 5〜9 は +200 セント (間隔 428)
        let signal = pulse_train(480, 1.0, 4800);
        let marks = uniform_marks(480, 10);
        let mut ratios = vec![1.0; 5];
        ratios.extend([up_200(); 5]);
        let found = peaks(&shift(&signal, &marks, &ratios));
        let first: Vec<usize> = found.iter().copied().take(7).collect();
        assert_eq!(first, [0, 480, 960, 1440, 1920, 2400, 2828], "{found:?}");
    }

    #[test]
    fn zero_or_one_mark_copies_the_input() {
        let signal = noise(2, 0.5, 1000);
        let none = shift(&signal, &[], &[]);
        assert_eq!(none, signal);
        let single = shift(&signal, &[500], &[1.5]);
        assert_eq!(single, signal);
    }

    #[test]
    fn two_marks_are_processed() {
        let signal = noise(3, 0.5, 1500);
        // 比 1 では入力のまま
        let same = shift(&signal, &[400, 900], &[1.0, 1.0]);
        assert_close(&same, &signal, 1e-6, "two marks, ratio 1");
        // 比 1.5 では変わる
        let moved = shift(&signal, &[400, 900], &[1.5, 1.5]);
        assert!(moved.iter().all(|x| x.is_finite()));
        let largest = moved
            .iter()
            .zip(&signal)
            .fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(largest > 0.1, "largest difference {largest}");
    }

    #[test]
    fn invalid_marks_copy_the_input_without_panicking() {
        let signal = noise(4, 0.5, 1000);
        // 狭義に増えていない
        assert_eq!(shift(&signal, &[100, 100, 500], &[1.5; 3]), signal);
        assert_eq!(shift(&signal, &[500, 100], &[1.5; 2]), signal);
        // 区間の外
        assert_eq!(shift(&signal, &[100, 1000], &[1.5; 2]), signal);
        // 空の信号
        let mut out: Vec<f32> = Vec::new();
        psola_shift(&[], &[], &[], &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn the_same_input_gives_the_same_bits() {
        let signal = noise(5, 0.5, 4800);
        let marks = uniform_marks(480, 10);
        let ratios = [up_200(); 10];
        let first = shift(&signal, &marks, &ratios);
        let second = shift(&signal, &marks, &ratios);
        assert!(first.iter().any(|x| x.abs() > 0.1));
        assert!(
            first
                .iter()
                .zip(&second)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }
}
