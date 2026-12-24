//! 隣どうしの差の範囲を持つ列で、音符ごとの動く量を決める純粋な計算 (design doc `### 補正の計画` の
//! 手順 3〜5)。 時間マップの型は知らない。 時間マップの 1 段目 (`quantized.rs`) と、後の補正の計画が使う。

/// 両端を含む範囲。 `lo > hi` は空。 限界のない側は `i128::MIN`・`i128::MAX` を渡してよい。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetRange {
    pub lo: i128,
    pub hi: i128,
}

impl OffsetRange {
    fn is_empty(self) -> bool {
        self.lo > self.hi
    }

    /// 重なる部分。 どちらかが空なら空。
    pub(super) fn intersect(self, other: OffsetRange) -> OffsetRange {
        OffsetRange {
            lo: self.lo.max(other.lo),
            hi: self.hi.min(other.hi),
        }
    }

    /// 値が `self` の音符の、次の音符が取れる値の範囲。 `step` は次との差の範囲。
    fn next(self, step: OffsetRange) -> OffsetRange {
        OffsetRange {
            lo: self.lo.saturating_add(step.lo),
            hi: self.hi.saturating_add(step.hi),
        }
    }

    /// 値が `self` の音符の、前の音符が取れる値の範囲。 `step` は前との差の範囲。
    fn previous(self, step: OffsetRange) -> OffsetRange {
        OffsetRange {
            lo: self.lo.saturating_sub(step.hi),
            hi: self.hi.saturating_sub(step.lo),
        }
    }

    /// 範囲の中の、`value` に最も近い値。 空の範囲では意味を持たない。
    fn nearest(self, value: i128) -> i128 {
        value.max(self.lo).min(self.hi)
    }
}

/// 後ろの音符の範囲を、前の音符へ 1 回伝える。
fn narrow_backward(ranges: &mut [OffsetRange], steps: &[OffsetRange]) {
    for i in (1..ranges.len()).rev() {
        ranges[i - 1] = ranges[i - 1].intersect(ranges[i].previous(steps[i - 1]));
    }
}

/// 音符ごとの動く量 x_i を決める。 `own[i]` は x_i の範囲、`steps[i]` は x_{i+1} − x_i の範囲 (件数は音符 − 1)、
/// `targets[i]` は狙い。 動かさない音符は、狙いを 0 にする。 計算量は音符の数に比例する。
///
/// x_i は、条件をすべて満たす値の範囲 H_i の中で、0 に最も近い値と狙いに最も近い値の間から、前の音符を優先して、
/// 狙いに最も近く決める。 H_i が空なら `None`。
///
/// どの `steps` も 0 を含むこと (すべての音符を同じだけ動かさずに置く配置が、隣どうしの条件を満たすこと)。
/// 含まないと、H_i が空でなくても、間に条件を満たす値がなく `None` になることがある。
pub fn decide_offsets(
    own: &[OffsetRange],
    steps: &[OffsetRange],
    targets: &[i128],
) -> Option<Vec<i128>> {
    // 件数が違うのは呼び出し側の誤り。
    debug_assert_eq!(own.len(), targets.len());
    debug_assert_eq!(own.len().saturating_sub(1), steps.len());
    if steps.iter().any(|step| step.is_empty()) {
        return None;
    }
    // H_i。 前向きと後ろ向きに 1 回ずつ伝える。 空になった範囲は、この後も空のままである。
    let mut ranges = own.to_vec();
    for i in 1..ranges.len() {
        ranges[i] = ranges[i].intersect(ranges[i - 1].next(steps[i - 1]));
    }
    narrow_backward(&mut ranges, steps);
    if ranges.iter().any(|range| range.is_empty()) {
        return None;
    }
    // 0 に最も近い値と、狙いに最も近い値の間に絞り、後ろからもう 1 回伝える。
    for (range, &target) in ranges.iter_mut().zip(targets) {
        let (zero, wished) = (range.nearest(0), range.nearest(target));
        *range = OffsetRange {
            lo: zero.min(wished),
            hi: zero.max(wished),
        };
    }
    narrow_backward(&mut ranges, steps);
    let mut offsets: Vec<i128> = Vec::with_capacity(ranges.len());
    for (i, (&range, &target)) in ranges.iter().zip(targets).enumerate() {
        let range = match offsets.last() {
            Some(&previous) => range.intersect(
                OffsetRange {
                    lo: previous,
                    hi: previous,
                }
                .next(steps[i - 1]),
            ),
            None => range,
        };
        if range.is_empty() {
            return None;
        }
        offsets.push(range.nearest(target));
    }
    Some(offsets)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn range(lo: i128, hi: i128) -> OffsetRange {
        OffsetRange { lo, hi }
    }

    /// 限界のない範囲。
    const ANY: OffsetRange = OffsetRange {
        lo: i128::MIN,
        hi: i128::MAX,
    };

    /// 下限だけがある差の範囲。
    fn at_least(lo: i128) -> OffsetRange {
        range(lo, i128::MAX)
    }

    #[test]
    fn offsets_reach_targets_when_nothing_limits() {
        assert_eq!(
            decide_offsets(&[ANY, ANY, ANY], &[ANY, ANY], &[5, -7, 0]),
            Some(vec![5, -7, 0])
        );
        assert_eq!(
            decide_offsets(&[range(-10, 10)], &[], &[10]),
            Some(vec![10])
        );
        assert_eq!(decide_offsets(&[], &[], &[]), Some(Vec::new()));
    }

    #[test]
    fn the_earlier_note_wins_when_two_approach() {
        // 2 つが近づき合い、差は -5 までしか縮まない。 前の音符が 5 進み、後ろは動けない。
        assert_eq!(
            decide_offsets(&[range(0, 10), range(-10, 0)], &[at_least(-5)], &[10, -10]),
            Some(vec![5, 0])
        );
    }

    #[test]
    fn rigid_step_moves_both_or_neither() {
        let rigid = [range(0, 0)];
        assert_eq!(
            decide_offsets(&[range(0, 10), range(0, 10)], &rigid, &[10, 10]),
            Some(vec![10, 10])
        );
        assert_eq!(
            decide_offsets(&[range(0, 10), range(0, 0)], &rigid, &[10, 0]),
            Some(vec![0, 0])
        );
        assert_eq!(
            decide_offsets(&[range(0, 10), range(-10, 0)], &rigid, &[10, -10]),
            Some(vec![0, 0])
        );
    }

    #[test]
    fn an_empty_range_returns_none() {
        // 範囲そのものが空。
        assert_eq!(decide_offsets(&[range(1, 0)], &[], &[0]), None);
        // 伝播すると空になる (後ろの音符は前の音符より手前へ行けない)。
        assert_eq!(
            decide_offsets(&[range(5, 10), range(-10, -5)], &[at_least(0)], &[0, 0]),
            None
        );
        // 差の範囲が空。
        assert_eq!(
            decide_offsets(&[range(0, 10), range(0, 10)], &[range(5, 3)], &[0, 0]),
            None
        );
    }

    #[test]
    fn zero_outside_the_range_is_the_nearest_value() {
        let decide = |own, target| decide_offsets(&[own], &[], &[target]);
        assert_eq!(decide(range(3, 8), 0), Some(vec![3]));
        assert_eq!(decide(range(3, 8), -10), Some(vec![3]));
        assert_eq!(decide(range(3, 8), 5), Some(vec![5]));
        assert_eq!(decide(range(3, 8), 20), Some(vec![8]));
        assert_eq!(decide(range(-8, -3), 0), Some(vec![-3]));
        assert_eq!(decide(range(-8, -3), -20), Some(vec![-8]));
        // 0 が H の外の音符に、後ろの音符の下限が押される。
        assert_eq!(
            decide_offsets(&[range(3, 8), range(-10, 10)], &[at_least(0)], &[0, 0]),
            Some(vec![3, 3])
        );
    }

    #[test]
    fn a_step_that_excludes_zero_never_yields_a_violation() {
        // 前提 (どの差の範囲も 0 を含む) の外。 幅を絞った範囲に解がないので、破る値を返さず `None`。
        assert_eq!(
            decide_offsets(&[range(-10, 10), range(-10, 10)], &[range(5, 5)], &[0, 0]),
            None
        );
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let ends = [i128::MIN, i128::from(i64::MIN), 0, i128::MAX];
        for target in ends {
            for step in [ANY, range(0, 0), range(i128::MIN, 0), range(0, i128::MAX)] {
                let own = [ANY, range(i128::MIN, 0), range(0, i128::MAX)];
                let decided = decide_offsets(&own, &[step, step], &[target; 3]);
                assert!(decided.is_some(), "target {target} step {step:?}");
            }
        }
    }

    /// `options` から `len` 個を選ぶ、すべての並び。
    fn every<T: Copy>(options: &[T], len: usize) -> impl Iterator<Item = Vec<T>> + '_ {
        let count = options.len().pow(u32::try_from(len).expect("小さい数"));
        (0..count).map(move |code| {
            let mut code = code;
            (0..len)
                .map(|_| {
                    let value = options[code % options.len()];
                    code /= options.len();
                    value
                })
                .collect()
        })
    }

    /// -3..=3 の全候補のうち、条件をすべて満たすもの。
    fn all_solutions(own: &[OffsetRange], steps: &[OffsetRange]) -> Vec<Vec<i128>> {
        let values: Vec<i128> = (-3..=3).collect();
        every(&values, own.len())
            .filter(|x| {
                x.iter().zip(own).all(|(&v, r)| r.lo <= v && v <= r.hi)
                    && x.windows(2)
                        .zip(steps)
                        .all(|(pair, s)| s.lo <= pair[1] - pair[0] && pair[1] - pair[0] <= s.hi)
            })
            .collect()
    }

    /// 参照の実装。 全候補の解から、0 と狙いに最も近い値の間にあるもののうち、前の音符から順に狙いに近いものを選ぶ。
    fn reference(solutions: &[Vec<i128>], targets: &[i128]) -> Option<Vec<i128>> {
        let nearest = |i: usize, value: i128| {
            solutions
                .iter()
                .map(|x| x[i])
                .min_by_key(|&v| (v - value).abs())
        };
        let mut boxes = Vec::with_capacity(targets.len());
        for (i, &target) in targets.iter().enumerate() {
            let (z, c) = (nearest(i, 0)?, nearest(i, target)?);
            boxes.push((z.min(c), z.max(c)));
        }
        let distances = |x: &&Vec<i128>| -> [i128; 4] {
            let mut distances = [0; 4];
            for ((slot, &v), &target) in distances.iter_mut().zip(x.iter()).zip(targets) {
                *slot = (v - target).abs();
            }
            distances
        };
        solutions
            .iter()
            .filter(|x| {
                x.iter()
                    .zip(&boxes)
                    .all(|(&v, &(lo, hi))| lo <= v && v <= hi)
            })
            .min_by_key(distances)
            .cloned()
    }

    /// 音符 `count` 個の総当たり。 比べた組の数を返す。
    fn compare_every(
        count: usize,
        own_options: &[OffsetRange],
        step_options: &[OffsetRange],
        target_options: &[i128],
    ) -> usize {
        let mut compared = 0;
        for own in every(own_options, count) {
            for steps in every(step_options, count - 1) {
                let solutions = all_solutions(&own, &steps);
                for targets in every(target_options, count) {
                    assert_eq!(
                        decide_offsets(&own, &steps, &targets),
                        reference(&solutions, &targets),
                        "own {own:?} steps {steps:?} targets {targets:?}"
                    );
                    compared += 1;
                }
            }
        }
        compared
    }

    /// -3..=3 の中のすべての範囲。
    fn all_ranges() -> Vec<OffsetRange> {
        (-3..=3)
            .flat_map(|lo| (lo..=3).map(move |hi| range(lo, hi)))
            .collect()
    }

    /// -3..=3 の中の、0 を含むすべての差の範囲。
    fn all_steps() -> Vec<OffsetRange> {
        all_ranges()
            .into_iter()
            .filter(|r| r.lo <= 0 && 0 <= r.hi)
            .collect()
    }

    #[test]
    fn offsets_match_the_reference_on_every_case_of_one_and_two_notes() {
        let targets: Vec<i128> = (-3..=3).collect();
        let ranges = all_ranges();
        let steps = all_steps();
        assert_eq!(compare_every(1, &ranges, &steps, &targets), 196);
        assert_eq!(compare_every(2, &ranges, &steps, &targets), 614_656);
    }

    #[test]
    fn offsets_match_the_reference_on_three_and_four_notes() {
        let own = [
            range(-3, 3),
            range(-3, 0),
            range(0, 3),
            range(0, 0),
            range(1, 3),
            range(-3, -2),
        ];
        let steps = [
            range(-3, 3),
            range(0, 0),
            range(-1, 0),
            range(0, 1),
            range(0, 3),
            range(-3, 0),
        ];
        assert_eq!(compare_every(3, &own, &steps, &[-3, -1, 0, 2, 3]), 972_000);
        let own = [range(-3, 3), range(0, 0), range(-3, 0), range(1, 3)];
        let steps = [range(-3, 3), range(0, 0), range(0, 2), range(-1, 0)];
        assert_eq!(compare_every(4, &own, &steps, &[-3, 0, 2]), 1_327_104);
    }

    /// 値の集合で求めた H_i (範囲の伝播を使わない)。
    fn reachable(own: &[OffsetRange], steps: &[OffsetRange]) -> Vec<Vec<i128>> {
        let mut sets: Vec<Vec<i128>> = own.iter().map(|r| (r.lo..=r.hi).collect()).collect();
        let joins = |step: &OffsetRange, previous: i128, next: i128| {
            step.lo <= next - previous && next - previous <= step.hi
        };
        for i in 1..sets.len() {
            let previous = sets[i - 1].clone();
            sets[i].retain(|&v| previous.iter().any(|&u| joins(&steps[i - 1], u, v)));
        }
        for i in (1..sets.len()).rev() {
            let next = sets[i].clone();
            sets[i - 1].retain(|&u| next.iter().any(|&v| joins(&steps[i - 1], u, v)));
        }
        sets
    }

    /// (音符ごとの範囲, 差の範囲, 狙い)。 差の範囲は 0 を含む。 範囲はまれに空。
    fn case_strategy() -> impl Strategy<Value = (Vec<OffsetRange>, Vec<OffsetRange>, Vec<i128>)> {
        let own = prop_oneof![
            12 => (-20i128..=20, 0i128..=25).prop_map(|(lo, len)| range(lo, (lo + len).min(20))),
            1 => (-20i128..=20, -20i128..=20).prop_map(|(lo, hi)| range(lo, hi)),
        ];
        let step = (
            -10i128..=0,
            prop_oneof![3 => 0i128..=10, 1 => Just(i128::MAX)],
        )
            .prop_map(|(lo, hi)| range(lo, hi));
        (1usize..=8).prop_flat_map(move |count| {
            (
                prop::collection::vec(own.clone(), count),
                prop::collection::vec(step.clone(), count - 1),
                prop::collection::vec(-30i128..=30, count),
            )
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 4000, failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn offsets_keep_every_condition((own, steps, targets) in case_strategy()) {
            let sets = reachable(&own, &steps);
            let decided = decide_offsets(&own, &steps, &targets);
            if sets.iter().any(Vec::is_empty) {
                prop_assert_eq!(decided, None);
                return Ok(());
            }
            prop_assert!(decided.is_some(), "H が空でないのに None");
            let Some(x) = decided else { return Ok(()) };
            prop_assert_eq!(x.len(), own.len());
            for i in 0..x.len() {
                prop_assert!(own[i].lo <= x[i] && x[i] <= own[i].hi, "own {}: {:?}", i, x);
                let nearest = |value: i128| {
                    sets[i].iter().copied().min_by_key(|v| (v - value).abs()).unwrap_or(0)
                };
                let (z, c) = (nearest(0), nearest(targets[i]));
                prop_assert!(z.min(c) <= x[i] && x[i] <= z.max(c), "z {} c {}: {:?}", z, c, x);
            }
            for i in 1..x.len() {
                let difference = x[i] - x[i - 1];
                prop_assert!(
                    steps[i - 1].lo <= difference && difference <= steps[i - 1].hi,
                    "step {}: {:?}", i, x
                );
            }
        }
    }
}
