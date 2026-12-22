//! 声の時間伸縮。 音高と長さを 1 回の PSOLA で同時に変える。

use crate::psola::{MAX_RATIO, MIN_RATIO, MIN_WINDOW_SUM, is_usable, overlap_add, window_widths};

/// [`psola_stretch`] の入力。
pub struct StretchInput<'a> {
    /// 元の信号 (1 チャンネル)。
    pub signal: &'a [f32],
    /// 分析のピッチマーク (狭義に増える。 `signal.len()` 未満)。
    pub marks: &'a [usize],
    /// 出力のサンプル i に当たる元の位置 (`signal` の中の小数の位置。 単調に増える)。 出力の長さはこの長さ。
    pub source_positions: &'a [f64],
    /// 出力のサンプル i の移調の比 (周波数の比)。 足りない分は 1。
    pub ratios: &'a [f64],
    /// 前の区間から持ち越した位相のずれ (後ろの元のサンプルを何サンプル後ろへずらすか)。
    pub carry_in: f64,
}

/// [`psola_stretch`] の出力。
pub struct StretchOutput {
    /// 伸縮した信号。 長さは `source_positions.len()`。
    pub samples: Vec<f32>,
    /// 次の区間へ持ち越す位相のずれ (後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか)。
    pub carry_out: f64,
    /// 各合成の周期の補正の比 `1 + c_k`。
    pub cycle_ratios: Vec<f64>,
}

/// 音高と長さを 1 回で変える PSOLA。
///
/// 出力のサンプル i は、元の位置 `source_positions[i]` の音を、周波数の比 `ratios[i]` で移調したもの。
/// 出力の長さは `source_positions.len()`。
///
/// 1. 分析のマーク `m_j` の切り出しは、`psola_shift` と同じ非対称の Hann 窓
///    (左の幅 `m_j − m_{j−1}`、右の幅 `m_{j+1} − m_j`。 端のマークは内側の幅を両側に使う)。
/// 2. 合成の位置 `τ_k` (出力の中の小数の位置) の始まりは、`source_positions[0]` 以下で最も近い分析のマーク
///    `m_a` を使い、`τ_0 = (m_a − s_0) + carry_in` (出力の 0 より前でもよい)。 `carry_in` は半周期に収める
///    (NaN は 0)。 `τ_k` に置く切り出しは、元の位置 `s = source_positions[round(τ_k)]` (範囲外は端の値) に最も
///    近い分析のマーク (同じ距離なら前)。 伸ばすときは同じ切り出しが繰り返し選ばれ、縮めるときは飛ばされる。
///    次の位置は `τ_{k+1} = τ_k + D_j / ratio(τ_k) × (1 + c_k)` (`D_j` は `j` の前方の間隔)。
///    `c_k` は端数の吸収の補正で、今は 0。 窓の左の端が出力の終わりに届くまで置く。
/// 3. 出力のサンプルは、`max(窓の和, min(1, そのサンプルの比))` で割る。 比が 1 未満のとき、窓の和の平均は比に
///    当たるので、重ならない切り出しも窓をかけたまま並び、周期が `1 / 比` 倍になる。 窓の和が 0 の継ぎ目も、
///    割る数は比なので 0 のままで、絞った両隣と連続する。 割る数が 1e-6 以下のサンプル (比が 1 以上で、
///    窓の和が 1e-6 以下) は、`source_positions` の位置の元のサンプル (線形補間) を使う。
///
/// `carry_out` は、出力の終わりを越えた軌道の先読み。 終わりを越えて最初の `τ_k` に、元の位置が続く向き
/// (`s_end = source_positions[out_len − 1] + 1` から 1 サンプルごとに 1 サンプル進む) で最も近い分析のマークを
/// 当てたときの、軌道と分析のマークの位相の差 (後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか。
/// 符号つき、半周期以内)。 今は吸収をせず、この差をそのまま返す。 `cycle_ratios` はすべて 1。
///
/// 移調の比は `[0.5, 2.0]` に収める。 有限の正の数でない比 (NaN・0・負・無限大) と、足りない比は 1。
/// 元の位置は `[0, signal.len() − 1]` に収める (有限でない位置は、前の位置)。
///
/// マークが 2 つ未満、狭義に増えていない、`signal` の外にあるときは、重ね合わせをせず、出力を `source_positions`
/// の位置の元のサンプルの線形補間にする (`carry_out` は 0、`cycle_ratios` は空)。 panic しない。
/// 同じ入力からビット単位で同じ結果を返す。
pub fn psola_stretch(input: &StretchInput) -> StretchOutput {
    let signal = input.signal;
    let marks = input.marks;
    let out_len = input.source_positions.len();
    let positions = clean_positions(input.source_positions, signal.len());
    // 重ね合わせの結果がないサンプルは、元のサンプルの線形補間を使う
    let mut samples: Vec<f32> = positions
        .iter()
        .map(|&position| interpolate(signal, position))
        .collect();
    if out_len == 0 || !is_usable(marks, signal.len()) {
        return StretchOutput {
            samples,
            carry_out: 0.0,
            cycle_ratios: Vec::new(),
        };
    }

    // 窓が出力の 0 より前へはみ出す分の余白 (最大の間隔。 窓の幅はこれ以下)
    let pad = marks
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .max()
        .unwrap_or(1);
    let mut accumulated = vec![0.0_f64; pad + out_len];
    let mut window_sum = vec![0.0_f64; pad + out_len];

    let first_source = positions[0];
    let first_mark = nearest_mark_at_or_before(marks, first_source);
    let half_period = forward_interval(marks, first_mark) / 2.0;
    let carry_in = if input.carry_in.is_nan() {
        0.0
    } else {
        input.carry_in.clamp(-half_period, half_period)
    };
    let end_source = positions[out_len - 1] + 1.0;
    let out_len_f = out_len as f64;

    let mut position = (marks[first_mark] as f64 - first_source) + carry_in;
    let mut carry_out = None;
    let mut cycle_ratios = Vec::new();
    loop {
        if carry_out.is_none() && position >= out_len_f {
            carry_out = Some(trajectory_offset(marks, position - out_len_f + end_source));
        }
        let index = (position.round().max(0.0) as usize).min(out_len - 1);
        let mark = nearest_mark(marks, positions[index]);
        let placed = position.round() as i64;
        let (left, right) = window_widths(marks, mark);
        // 窓の左の端が出力の終わりに届くまで置く
        if placed - left as i64 >= out_len as i64 {
            break;
        }
        // 窓が出力の 0 より前で終わる切り出しは、出力に入らない
        let synthesis = placed + pad as i64;
        debug_assert!(right <= pad);
        if synthesis >= 0 {
            overlap_add(
                signal,
                marks,
                mark,
                synthesis as usize,
                &mut accumulated,
                &mut window_sum,
            );
        }
        // 端数の吸収の補正 c_k。 今は 0
        let correction = 0.0_f64;
        let ratio = clean_ratio(input.ratios.get(index).copied());
        position += forward_interval(marks, mark) / ratio * (1.0 + correction);
        cycle_ratios.push(1.0 + correction);
    }

    for (index, slot) in samples.iter_mut().enumerate() {
        // 比が 1 未満のときは、窓の和が比 (窓の和の平均) を下回らないように割る。 窓が重ならない
        // 切り出しが、窓の和で 1 点ずつ割られて元の 2 周期へ戻り、音高が変わらなくなるのを防ぐ。
        // 比が 1 以上のときは、窓の和が 1 以上なので割る数は変わらない
        let floor = clean_ratio(input.ratios.get(index).copied()).min(1.0);
        let divisor = window_sum[pad + index].max(floor);
        // 割る数が 1e-6 以下のサンプルだけ、元のサンプルを使う。 比が 1 未満なら、窓の和が 0 でも割る数は比
        // なので、元のサンプルへ切り替えず、絞った両隣と連続する 0 になる
        if divisor > MIN_WINDOW_SUM {
            *slot = (accumulated[pad + index] / divisor) as f32;
        }
    }
    StretchOutput {
        samples,
        carry_out: carry_out.unwrap_or(0.0),
        cycle_ratios,
    }
}

/// 元の位置を `[0, len − 1]` に収める。 有限でない位置は前の位置 (最初は 0)。
fn clean_positions(positions: &[f64], len: usize) -> Vec<f64> {
    let upper = len.saturating_sub(1) as f64;
    let mut previous = 0.0_f64;
    positions
        .iter()
        .map(|&position| {
            if position.is_finite() {
                previous = position.clamp(0.0, upper);
            }
            previous
        })
        .collect()
}

/// `signal` の小数の位置 `position` (`[0, len − 1]` の内側) の線形補間。 空の信号は 0。
fn interpolate(signal: &[f32], position: f64) -> f32 {
    if signal.is_empty() {
        return 0.0;
    }
    let base = (position.floor() as usize).min(signal.len() - 1);
    let next = (base + 1).min(signal.len() - 1);
    let fraction = position - base as f64;
    let (a, b) = (f64::from(signal[base]), f64::from(signal[next]));
    (a + (b - a) * fraction) as f32
}

/// 移調の比。 有限の正の数でない比は 1、ほかは `[0.5, 2.0]` に収める。
fn clean_ratio(ratio: Option<f64>) -> f64 {
    match ratio {
        Some(ratio) if ratio.is_finite() && ratio > 0.0 => ratio.clamp(MIN_RATIO, MAX_RATIO),
        _ => 1.0,
    }
}

/// マーク `index` の前方の間隔 (最後のマークでは前の間隔)。
fn forward_interval(marks: &[usize], index: usize) -> f64 {
    if index + 1 < marks.len() {
        (marks[index + 1] - marks[index]) as f64
    } else {
        (marks[index] - marks[index - 1]) as f64
    }
}

/// `position` 以下で最も近い分析のマーク (なければ最初のマーク)。
fn nearest_mark_at_or_before(marks: &[usize], position: f64) -> usize {
    marks
        .partition_point(|&mark| mark as f64 <= position)
        .saturating_sub(1)
}

/// `position` に最も近い分析のマーク (同じ距離なら前)。
fn nearest_mark(marks: &[usize], position: f64) -> usize {
    let after = marks.partition_point(|&mark| mark as f64 <= position);
    if after == 0 {
        0
    } else if after == marks.len() {
        marks.len() - 1
    } else if position - marks[after - 1] as f64 <= marks[after] as f64 - position {
        after - 1
    } else {
        after
    }
}

/// 終わりを越えた軌道の位置に当たる元の位置 `source` と、最も近い分析のマークの位相の差
/// (`source` − マーク)。 後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか。 半周期以内に収める。
fn trajectory_offset(marks: &[usize], source: f64) -> f64 {
    let mark = nearest_mark(marks, source);
    let half_period = forward_interval(marks, mark) / 2.0;
    (source - marks[mark] as f64).clamp(-half_period, half_period)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_testkit::harmonic;

    const PERIOD: usize = 240;

    /// 48 kHz の 200 Hz (周期 240)、倍音 10 個。
    fn tone() -> Vec<f32> {
        harmonic(48000, 200.0, 10, 0.3, 16800)
    }

    /// 周期 240 の倍数のマーク (信号の長さ 16800 未満)。
    fn tone_marks() -> Vec<usize> {
        (0..70).map(|i| i * PERIOD).collect()
    }

    /// 元の区間 [2400, 2400 + source_len) を `out_len` サンプルに写す元の位置。
    fn linear_positions(source_len: usize, out_len: usize) -> Vec<f64> {
        (0..out_len)
            .map(|i| 2400.0 + i as f64 * source_len as f64 / out_len as f64)
            .collect()
    }

    fn stretch(
        signal: &[f32],
        marks: &[usize],
        positions: &[f64],
        ratios: &[f64],
        carry_in: f64,
    ) -> StretchOutput {
        psola_stretch(&StretchInput {
            signal,
            marks,
            source_positions: positions,
            ratios,
            carry_in,
        })
    }

    /// 正のゼロ交差 (前が負、後が 0 以上) の間隔の中央値 (中央の半分だけ見る)。
    fn median_crossing_interval(samples: &[f32]) -> usize {
        let crossings: Vec<usize> = (1..samples.len())
            .filter(|&i| samples[i - 1] < 0.0 && samples[i] >= 0.0)
            .collect();
        let quarter = crossings.len() / 4;
        let middle = &crossings[quarter..crossings.len() - quarter];
        let mut gaps: Vec<usize> = middle.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(gaps.len() > 4, "crossings {crossings:?}");
        gaps.sort_unstable();
        gaps[gaps.len() / 2]
    }

    /// 中央の 8000 サンプルの、遅れ `lag` での正規化自己相関。
    fn correlation_at(samples: &[f32], lag: usize) -> f64 {
        let middle = &samples[2000..10000];
        let (mut cross, mut head, mut tail) = (0.0_f64, 0.0_f64, 0.0_f64);
        for i in 0..middle.len() - lag {
            let (a, b) = (f64::from(middle[i]), f64::from(middle[i + lag]));
            cross += a * b;
            head += a * a;
            tail += b * b;
        }
        cross / (head * tail).sqrt().max(1e-12)
    }

    /// 正規化自己相関が最大になる遅れ (サンプル)。 遅れ 40〜799 で見る。
    fn best_lag(samples: &[f32]) -> usize {
        (40..800)
            .map(|lag| (lag, correlation_at(samples, lag)))
            .fold(
                (0, f64::MIN),
                |best, item| {
                    if item.1 > best.1 { item } else { best }
                },
            )
            .0
    }

    fn same_bits(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    #[test]
    fn output_has_the_requested_length() {
        let signal = tone();
        let marks = tone_marks();
        for out_len in [24000_usize, 6000] {
            let positions = linear_positions(12000, out_len);
            let output = stretch(&signal, &marks, &positions, &vec![1.0; out_len], 0.0);
            assert_eq!(output.samples.len(), out_len);
            assert!(output.samples.iter().all(|x| x.is_finite()));
        }
    }

    #[test]
    fn unit_map_reproduces_the_signal() {
        let signal = tone();
        let marks = tone_marks();
        let positions: Vec<f64> = (0..12000).map(|i| 2400.0 + i as f64).collect();
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 12000], 0.0);
        assert_eq!(output.samples.len(), 12000);
        let largest = output
            .samples
            .iter()
            .zip(&signal[2400..14400])
            .fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(largest <= 1e-4, "largest difference {largest}");
        assert!(signal[2400..14400].iter().any(|x| x.abs() > 0.1));
    }

    #[test]
    fn stretched_tone_keeps_the_period() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 24000);
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 24000], 0.0);
        assert_eq!(output.samples.len(), 24000);
        let gap = median_crossing_interval(&output.samples);
        assert!((239..=241).contains(&gap), "median interval {gap}");
    }

    #[test]
    fn ratio_changes_the_period() {
        let signal = tone();
        let marks = tone_marks();
        let positions: Vec<f64> = (0..12000).map(|i| 2400.0 + i as f64).collect();
        // 比 2.0 は周期 120、比 0.5 は 480、境界の内側の 0.6 は 400
        for (ratio, expected) in [(2.0, 120_usize), (0.5, 480), (0.6, 400)] {
            let output = stretch(&signal, &marks, &positions, &vec![ratio; 12000], 0.0);
            assert_eq!(output.samples.len(), 12000);
            let lag = best_lag(&output.samples);
            assert!(
                (expected - 1..=expected + 1).contains(&lag),
                "ratio {ratio}: period {lag}"
            );
        }
        // 比 2.0 は、正のゼロ交差の間隔でも 120
        let output = stretch(&signal, &marks, &positions, &vec![2.0; 12000], 0.0);
        let gap = median_crossing_interval(&output.samples);
        assert!((119..=121).contains(&gap), "median interval {gap}");
        // 比 0.5 は、周期 480 の波形に正のゼロ交差が 2 回ずつ (240 おき) あるので、ゼロ交差の間隔では測れない。
        // 遅れ 480 の相関が高く、遅れ 240 の相関は明らかに低い (元の 240 の周期のままではない)
        let output = stretch(&signal, &marks, &positions, &vec![0.5; 12000], 0.0);
        let at_period = correlation_at(&output.samples, 480);
        let at_half = correlation_at(&output.samples, 240);
        assert!(at_period > 0.99, "correlation at 480: {at_period}");
        assert!(at_half < 0.9, "correlation at 240: {at_half}");
    }

    #[test]
    fn ratios_are_limited_to_half_and_double() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 18000);
        for (outside, limit) in [(0.3, 0.5), (3.0, 2.0)] {
            let at_limit = stretch(&signal, &marks, &positions, &vec![limit; 18000], 0.0);
            let beyond = stretch(&signal, &marks, &positions, &vec![outside; 18000], 0.0);
            assert_eq!(at_limit.samples.len(), 18000);
            assert!(
                same_bits(&beyond.samples, &at_limit.samples),
                "ratio {outside}"
            );
            // 境界の内側の値は丸められない
            let inside = limit * if limit < 1.0 { 1.2 } else { 0.9 };
            let moved = stretch(&signal, &marks, &positions, &vec![inside; 18000], 0.0);
            assert!(
                !same_bits(&moved.samples, &at_limit.samples),
                "ratio {inside}"
            );
        }
    }

    /// 山を中心にした (cos 位相の) 200 Hz、倍音 10 個。 周期 240 のマークが山に当たる。
    fn peak_tone() -> Vec<f32> {
        (0..16800)
            .map(|i| {
                let phase = 2.0 * std::f64::consts::PI * 200.0 * i as f64 / 48000.0;
                (1..=10)
                    .map(|k| 0.3 / k as f64 * (k as f64 * phase).cos())
                    .sum::<f64>() as f32
            })
            .collect()
    }

    fn largest_second_difference(samples: &[f32]) -> f32 {
        samples
            .windows(3)
            .fold(0.0_f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
    }

    #[test]
    fn ratio_one_half_has_no_spike_at_the_seams() {
        // 比 0.5 で間隔が一定のマークは、隣の窓がちょうど接する点で窓の和が 0 になる。
        // そこで元のサンプルへ切り替えると、絞った両隣の間に 1 点だけ突出する
        let signal = peak_tone();
        let marks = tone_marks();
        let positions: Vec<f64> = (0..12000).map(|i| 2400.0 + i as f64).collect();
        let output = stretch(&signal, &marks, &positions, &vec![0.5; 12000], 0.0);
        assert_eq!(output.samples.len(), 12000);
        let original = largest_second_difference(&signal[2400..14400]);
        let stretched = largest_second_difference(&output.samples);
        assert!(original > 0.005, "original {original}");
        assert!(
            stretched <= original * 1.1,
            "second difference {stretched} > {original} x 1.1"
        );
    }

    #[test]
    fn invalid_ratios_are_one() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 18000);
        let reference = stretch(&signal, &marks, &positions, &vec![1.0; 18000], 0.0);
        assert_eq!(reference.samples.len(), 18000);
        for bad in [f64::NAN, 0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY] {
            let output = stretch(&signal, &marks, &positions, &vec![bad; 18000], 0.0);
            assert!(
                same_bits(&output.samples, &reference.samples),
                "ratio {bad}"
            );
        }
        // 足りない比も 1
        let short = stretch(&signal, &marks, &positions, &[], 0.0);
        assert!(same_bits(&short.samples, &reference.samples));
    }

    #[test]
    fn degenerate_inputs_return_finite_output() {
        // 値がそのまま位置になる信号: 線形補間の期待値は位置そのもの
        let ramp: Vec<f32> = (0..5000).map(|i| i as f32).collect();
        let positions: Vec<f64> = (0..1000).map(|i| 100.0 + i as f64 * 0.5).collect();
        let unusable: [&[usize]; 4] = [&[], &[1000], &[500, 500, 600], &[100, 200, 5000]];
        for marks in unusable {
            let output = stretch(&ramp, marks, &positions, &[], 0.0);
            assert_eq!(output.samples.len(), 1000);
            for (i, sample) in output.samples.iter().enumerate() {
                assert_eq!(*sample, (100.0 + i as f64 * 0.5) as f32, "marks {marks:?}");
            }
            assert_eq!(output.carry_out, 0.0);
            assert!(output.cycle_ratios.is_empty());
        }
        // 伸ばす区間が 1 周期 (240) より短い
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(100, 1000);
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 1000], 0.0);
        assert_eq!(output.samples.len(), 1000);
        assert!(output.samples.iter().all(|x| x.is_finite()));
        // 出力の長さ 0
        let output = stretch(&signal, &marks, &[], &[], 0.0);
        assert!(output.samples.is_empty());
        assert!(output.carry_out.is_finite());
    }

    #[test]
    fn extreme_values_do_not_panic() {
        let signal = tone();
        let marks = tone_marks();
        let positions = [f64::NAN, -5.0, 1e300, f64::INFINITY, 2400.0, 99999.0];
        for carry_in in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300] {
            let output = stretch(&signal, &marks, &positions, &[], carry_in);
            assert_eq!(output.samples.len(), 6);
            assert!(output.samples.iter().all(|x| x.is_finite()));
            assert!(output.carry_out.is_finite());
        }
        let empty = stretch(&[], &[], &positions, &[], 0.0);
        assert_eq!(empty.samples, vec![0.0; 6]);
    }

    #[test]
    fn same_input_same_bits() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 17000);
        let ratios: Vec<f64> = (0..17000).map(|i| 1.0 + i as f64 / 34000.0).collect();
        let first = stretch(&signal, &marks, &positions, &ratios, 17.5);
        let second = stretch(&signal, &marks, &positions, &ratios, 17.5);
        assert_eq!(first.samples.len(), 17000);
        assert!(same_bits(&first.samples, &second.samples));
        assert_eq!(first.carry_out.to_bits(), second.carry_out.to_bits());
        assert!(!first.cycle_ratios.is_empty());
        assert_eq!(first.cycle_ratios.len(), second.cycle_ratios.len());
        assert!(
            first
                .cycle_ratios
                .iter()
                .zip(&second.cycle_ratios)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn carry_out_is_the_phase_offset_of_the_trajectory() {
        let signal = tone();
        let marks = tone_marks();
        let positions: Vec<f64> = (0..12000).map(|i| 2400.0 + i as f64).collect();
        let ratios = vec![1.0; 12000];
        // 周期が合う: 持ち越しは 0
        let aligned = stretch(&signal, &marks, &positions, &ratios, 0.0);
        assert_eq!(aligned.carry_out, 0.0);
        // 受け取った持ち越しは、そのまま次へ渡る (どちらの向きも、半周期 120 の内側)
        for carry_in in [90.0, -90.0, 0.0] {
            let output = stretch(&signal, &marks, &positions, &ratios, carry_in);
            assert_eq!(output.carry_out, carry_in, "carry_in {carry_in}");
        }
        // 端数が残る: 元 [2400, 14400) を 24089 サンプルへ (周期 240 の 100.37 倍)
        let positions: Vec<f64> = (0..24089).map(|i| 2400.0 + i as f64 * 0.5).collect();
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 24089], 0.0);
        assert_eq!(output.samples.len(), 24089);
        assert!(
            (output.carry_out + 44.0).abs() < 1e-9,
            "{}",
            output.carry_out
        );
        assert!(output.carry_out.abs() <= 120.0);
    }

    #[test]
    fn cycle_ratios_are_one_without_absorption() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 24089);
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 24089], 0.0);
        // 周期 240 で 24089 サンプル: 周期の数は 100 を超える
        assert!(
            output.cycle_ratios.len() > 100,
            "{}",
            output.cycle_ratios.len()
        );
        assert!(output.cycle_ratios.iter().all(|&r| r == 1.0));
    }
}
