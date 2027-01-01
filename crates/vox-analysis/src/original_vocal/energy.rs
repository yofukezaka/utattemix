//! 相互相関の値の、前後 40 ms の二乗和。 声を加工した原曲では、一番高い山が時間の幅に散るので、和で比べる。

/// 和の前後の幅。 区切り (0.5 ms) の数で 40 ms。 f252 の初期値。
const HALF_WIDTH_BLOCKS: usize = 80;
/// 2 番目の和は、一番大きい和からこの区切りの数 (300 ms) 以上離れた所とする。 f252 の初期値。
const SECOND_DISTANCE_BLOCKS: usize = 600;

/// 二乗和を求める 2 つの位置。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct EnergyPeaks {
    /// 和が一番大きい位置の、値の番号。
    pub(super) best: usize,
    pub(super) best_energy: f64,
    /// `best` から 300 ms 以上離れた中で一番大きい和。
    pub(super) second_energy: f64,
}

/// `values` の、区切り (`step` サンプル = 0.5 ms) の境目ごとに、前後 40 ms の二乗和を求め、一番大きい所と、
/// そこから 300 ms 以上離れた中で一番大きい和を返す。
pub(super) fn strongest_energies(values: &[f32], step: usize) -> EnergyPeaks {
    // cumulative[b] は、区切り 0..b の二乗和
    let mut cumulative = vec![0.0_f64];
    let mut total = 0.0;
    for block in values.chunks(step) {
        total += block
            .iter()
            .map(|&value| f64::from(value).powi(2))
            .sum::<f64>();
        cumulative.push(total);
    }
    let blocks = cumulative.len() - 1;
    // 境目 `center` の前後の和。 列の外は 0 とみなす
    let energy = |center: usize| {
        cumulative[(center + HALF_WIDTH_BLOCKS).min(blocks)]
            - cumulative[center.saturating_sub(HALF_WIDTH_BLOCKS)]
    };
    // 同じ和なら番号の小さいほう
    let highest = |excluded: Option<usize>| {
        (0..blocks)
            .filter(|center| {
                excluded.is_none_or(|best| center.abs_diff(best) >= SECOND_DISTANCE_BLOCKS)
            })
            .fold((0, 0.0_f64), |top, center| {
                let sum = energy(center);
                if sum > top.1 { (center, sum) } else { top }
            })
    };
    let (best, best_energy) = highest(None);
    let (_, second_energy) = highest(Some(best));
    EnergyPeaks {
        best: best * step,
        best_energy,
        second_energy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 長さ `len` の、`spikes` の番号だけに値がある列。
    fn spiked(len: usize, spikes: &[(usize, f32)]) -> Vec<f32> {
        let mut values = vec![0.0; len];
        for &(index, value) in spikes {
            values[index] = value;
        }
        values
    }

    fn peaks(best: usize, best_energy: f64, second_energy: f64) -> EnergyPeaks {
        EnergyPeaks {
            best,
            best_energy,
            second_energy,
        }
    }

    #[test]
    fn the_squares_within_forty_milliseconds_of_a_boundary_are_summed() {
        // 6 サンプルごとの区切り。 前後 80 区切りの和。 1 つだけの山は、79 区切り前の境目から和に入る
        let single = spiked(30_000, &[(6000, 1.0)]);
        assert_eq!(strongest_energies(&single, 6), peaks(921 * 6, 1.0, 0.0));
        // 479 サンプル離れた 2 つの山は、和が足されて、1 つの大きな山より大きくなる。 負の値でも同じ
        for value in [0.75, -0.75] {
            let pair = spiked(30_000, &[(3000, 1.0), (15_000, value), (15_479, value)]);
            assert_eq!(
                strongest_energies(&pair, 6),
                peaks(15_000, 1.125, 1.0),
                "{value}"
            );
        }
    }

    #[test]
    fn a_window_holds_one_hundred_and_sixty_blocks() {
        // 区切りの差 159 は 1 つの和に入り、160 は入らない
        let inside = spiked(30_000, &[(6000, 0.5), (6000 + 159 * 6, 0.5)]);
        assert_eq!(strongest_energies(&inside, 6).best_energy, 0.5);
        let outside = spiked(30_000, &[(6000, 0.5), (6000 + 160 * 6, 0.5)]);
        assert_eq!(strongest_energies(&outside, 6).best_energy, 0.25);
    }

    #[test]
    fn the_second_sum_is_at_least_three_hundred_milliseconds_away() {
        // 大きい山は区切り 2000 で、その一番大きい和は境目 1921。 小さい山の和に入る境目のうち、
        // 一番遠いものとの差が 599 なら数えず、600 なら数える
        let second = |block: usize| {
            let values = spiked(30_000, &[(2000 * 6, 1.0), (block * 6, 0.5)]);
            let found = strongest_energies(&values, 6);
            assert_eq!((found.best, found.best_energy), (1921 * 6, 1.0), "{block}");
            found.second_energy
        };
        // 後ろの側。 区切り b の山が入る境目は b − 79 から b + 80 まで
        assert_eq!(second(2440), 0.0);
        assert_eq!(second(2441), 0.25);
        // 前の側
        assert_eq!(second(1401), 0.0);
        assert_eq!(second(1400), 0.25);
    }

    #[test]
    fn a_peak_at_either_end_is_summed_with_what_there_is() {
        let first = spiked(6000, &[(0, 1.0)]);
        assert_eq!(strongest_energies(&first, 6), peaks(0, 1.0, 0.0));
        let last = spiked(6000, &[(5999, 1.0)]);
        assert_eq!(strongest_energies(&last, 6), peaks(920 * 6, 1.0, 0.0));
        // 最後の区切りが半端でも数える
        let partial = spiked(5999, &[(5998, 1.0)]);
        assert_eq!(strongest_energies(&partial, 6), peaks(920 * 6, 1.0, 0.0));
    }

    #[test]
    fn the_block_length_is_the_given_step() {
        // 32 kHz では 16 サンプルごと
        let values = spiked(32_000, &[(16_000, 1.0)]);
        assert_eq!(strongest_energies(&values, 16), peaks(921 * 16, 1.0, 0.0));
    }

    #[test]
    fn nothing_has_no_energy() {
        assert_eq!(strongest_energies(&[], 6), peaks(0, 0.0, 0.0));
        assert_eq!(strongest_energies(&[0.0; 6000], 6), peaks(0, 0.0, 0.0));
    }

    #[test]
    fn equal_sums_take_the_smaller_index() {
        let values = spiked(30_000, &[(6000, 1.0), (24_000, 1.0)]);
        assert_eq!(strongest_energies(&values, 6), peaks(921 * 6, 1.0, 1.0));
    }
}
