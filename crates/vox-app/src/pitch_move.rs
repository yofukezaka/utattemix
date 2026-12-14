//! 音符を動かす量 (セントの差) の計算。 egui の型を持たない純粋な関数だけを置く。
//!
//! 動かせる量の範囲を求め、ドラッグの量を範囲に収める。 半音の位置は 100 セントの整数倍で、
//! ちょうど中間は上へ丸める。

/// 半音のセント数。
const SEMITONE_CENTS: f64 = 100.0;
/// 1 オクターブのセント数。 音符は、基準の音高から上下に 1 オクターブまで動かせる。
const OCTAVE_CENTS: f64 = 1200.0;

/// 動かせる量 (セントの差) の範囲。 両端を含む。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveRange {
    pub low: f64,
    pub high: f64,
}

/// 選んだ音符すべてを動かせる量の範囲。 `notes` は `(base, start)` の列で、各音符の
/// `[base - 1200 - start, base + 1200 - start]` の共通部分を返す。
/// 空の `notes` を渡すと (-inf, +inf) を返す。
pub fn move_range(notes: &[(f64, f64)]) -> MoveRange {
    notes.iter().fold(
        MoveRange {
            low: f64::NEG_INFINITY,
            high: f64::INFINITY,
        },
        |range, &(base, start)| MoveRange {
            low: range.low.max(base - OCTAVE_CENTS - start),
            high: range.high.min(base + OCTAVE_CENTS - start),
        },
    )
}

/// 範囲に入る半音の位置のうち、`grabbed_start + mouse_diff` に最も近い位置への量を返す。
/// 中間では上へ丸める。 範囲に入る半音の位置がなければ `None` (範囲が空のときも `None`)。
pub fn snapped_drag_amount(grabbed_start: f64, mouse_diff: f64, range: MoveRange) -> Option<f64> {
    let first = ((grabbed_start + range.low) / SEMITONE_CENTS).ceil();
    let last = ((grabbed_start + range.high) / SEMITONE_CENTS).floor();
    if first > last {
        return None;
    }
    let nearest = ((grabbed_start + mouse_diff) / SEMITONE_CENTS).round();
    Some(nearest.clamp(first, last) * SEMITONE_CENTS - grabbed_start)
}

/// 半音に合わせないときの量。 範囲に収める。
/// 範囲が空 (low > high) のときは、動かさない (0 を返す)。
pub fn free_amount(mouse_diff: f64, range: MoveRange) -> f64 {
    if range.low > range.high {
        return 0.0;
    }
    mouse_diff.max(range.low).min(range.high)
}

/// 今の値 `reference` より上 (`up` が偽なら下) で最も近い半音の位置への量。 範囲の外なら `None`。
pub fn next_semitone_amount(reference: f64, up: bool, range: MoveRange) -> Option<f64> {
    let position = reference / SEMITONE_CENTS;
    let target = if up {
        position.floor() + 1.0
    } else {
        position.ceil() - 1.0
    };
    let amount = target * SEMITONE_CENTS - reference;
    (range.low..=range.high).contains(&amount).then_some(amount)
}

/// 100 セント・10 セントの動き `step` を範囲に収める。
/// 範囲が空 (low > high) のときは、動かさない (0 を返す)。
pub fn clamped_step(step: f64, range: MoveRange) -> f64 {
    if range.low > range.high {
        return 0.0;
    }
    step.max(range.low).min(range.high)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(low: f64, high: f64) -> MoveRange {
        MoveRange { low, high }
    }

    #[test]
    fn move_range_of_one_note_is_one_octave_each_way() {
        assert_eq!(move_range(&[(6000.0, 6000.0)]), range(-1200.0, 1200.0));
    }

    #[test]
    fn move_range_is_the_intersection_of_the_notes() {
        assert_eq!(
            move_range(&[(6000.0, 6000.0), (6400.0, 7550.0)]),
            range(-1200.0, 50.0)
        );
    }

    #[test]
    fn snapped_drag_rounds_to_the_nearest_semitone_and_the_midpoint_goes_up() {
        let r = range(-1200.0, 1200.0);
        let cases = [
            (49.0, 0.0),
            (50.0, 100.0),
            (51.0, 100.0),
            (-49.0, 0.0),
            (-50.0, 0.0),
            (-51.0, -100.0),
        ];
        for (mouse_diff, expected) in cases {
            assert_eq!(
                snapped_drag_amount(6000.0, mouse_diff, r),
                Some(expected),
                "mouse_diff = {mouse_diff}"
            );
        }
    }

    #[test]
    fn snapped_drag_stays_on_the_last_semitone_inside_the_range() {
        let r = range(-1200.0, 1200.0);
        assert_eq!(snapped_drag_amount(6000.0, 1249.0, r), Some(1200.0));
        assert_eq!(snapped_drag_amount(6000.0, 1251.0, r), Some(1200.0));
        assert_eq!(snapped_drag_amount(6000.0, -1249.0, r), Some(-1200.0));
        assert_eq!(snapped_drag_amount(6000.0, -1251.0, r), Some(-1200.0));
    }

    #[test]
    fn snapped_drag_is_none_when_no_semitone_is_in_the_range() {
        assert_eq!(snapped_drag_amount(6030.0, 0.0, range(-20.0, 20.0)), None);
    }

    #[test]
    fn free_amount_passes_a_value_inside_the_range() {
        assert_eq!(free_amount(37.5, range(-1200.0, 1200.0)), 37.5);
    }

    #[test]
    fn free_amount_clamps_to_the_range() {
        assert_eq!(free_amount(80.0, range(-1200.0, 50.0)), 50.0);
        assert_eq!(free_amount(-80.0, range(-50.0, 1200.0)), -50.0);
    }

    #[test]
    fn next_semitone_from_a_semitone_is_one_semitone_away() {
        let r = range(-1200.0, 1200.0);
        assert_eq!(next_semitone_amount(6000.0, true, r), Some(100.0));
        assert_eq!(next_semitone_amount(6000.0, false, r), Some(-100.0));
    }

    #[test]
    fn next_semitone_from_between_semitones_goes_to_the_adjacent_one() {
        let r = range(-1200.0, 1200.0);
        assert_eq!(next_semitone_amount(6001.0, true, r), Some(99.0));
        assert_eq!(next_semitone_amount(6001.0, false, r), Some(-1.0));
    }

    #[test]
    fn next_semitone_is_none_outside_the_range() {
        assert_eq!(
            next_semitone_amount(6000.0, true, range(-1200.0, 50.0)),
            None
        );
        assert_eq!(
            next_semitone_amount(6000.0, false, range(-50.0, 1200.0)),
            None
        );
    }

    #[test]
    fn next_semitone_includes_the_ends_of_the_range() {
        assert_eq!(
            next_semitone_amount(6000.0, true, range(-1200.0, 100.0)),
            Some(100.0)
        );
        assert_eq!(
            next_semitone_amount(6000.0, true, range(-1200.0, 99.0)),
            None
        );
        assert_eq!(
            next_semitone_amount(6000.0, false, range(-100.0, 1200.0)),
            Some(-100.0)
        );
        assert_eq!(
            next_semitone_amount(6000.0, false, range(-99.0, 1200.0)),
            None
        );
    }

    #[test]
    fn free_amount_is_zero_when_the_range_is_empty() {
        // 範囲が空 (low > high) のときは動かさない。 `high` (負) を返すと、上へ動かしたのに下へ動く
        assert_eq!(free_amount(80.0, range(60.0, -60.0)), 0.0);
        assert_eq!(free_amount(-80.0, range(60.0, -60.0)), 0.0);
        assert_eq!(free_amount(0.0, range(60.0, -60.0)), 0.0);
    }

    #[test]
    fn clamped_step_is_zero_when_the_range_is_empty() {
        assert_eq!(clamped_step(100.0, range(60.0, -60.0)), 0.0);
        assert_eq!(clamped_step(-100.0, range(60.0, -60.0)), 0.0);
        assert_eq!(clamped_step(10.0, range(60.0, -60.0)), 0.0);
    }

    #[test]
    fn clamped_step_limits_the_step_to_the_range() {
        assert_eq!(clamped_step(100.0, range(-1200.0, 50.0)), 50.0);
        assert_eq!(clamped_step(10.0, range(-1200.0, 5.0)), 5.0);
        assert_eq!(clamped_step(100.0, range(-1200.0, 1200.0)), 100.0);
        assert_eq!(clamped_step(-100.0, range(-50.0, 1200.0)), -50.0);
    }
}
