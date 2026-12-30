//! 直した点から、テンポが同じか違うかを決め、違うときは点の列を間引く。

use vox_model::Seconds;

use crate::stats::median;

use super::refine::MatchedPoint;
use super::tuning::{
    RATIO_LIMIT, SAME_TEMPO_TOLERANCE_SECONDS, THINNING_TOLERANCE_SECONDS, TIME_POINT_MIN,
};

/// 境界の値を比べるときの、浮動小数の丸めの誤差の許し。
const ROUNDING: f64 = 1e-9;

/// 原曲とカラオケの時間の対応の 1 点。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimePoint {
    /// 原曲の元音源の秒。
    pub source: Seconds,
    /// 対応した後の秒 (カラオケの秒 − 相対の位置)。
    pub mapped: Seconds,
}

/// 原曲とカラオケの時間の関係。 値は「カラオケの秒 − 原曲の秒」。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TimeRelation {
    /// テンポが同じ。
    Constant(f64),
    /// テンポが違う。 `points` は最初の点で対応の前と後が同じになる。
    Varying {
        position: f64,
        points: Vec<TimePoint>,
    },
}

/// 直した点から時間の関係を決める。 点が足りなければ `None`。
///
/// すべての点のずれが中央値の近くならテンポが同じ、そうでなければ違うとする。 点は原曲の順で、
/// カラオケの時刻も増えること。
pub(crate) fn time_relation(points: &[MatchedPoint]) -> Option<TimeRelation> {
    if points.len() < TIME_POINT_MIN {
        return None;
    }
    let offsets: Vec<f64> = points
        .iter()
        .map(|point| point.karaoke - point.song)
        .collect();
    let middle = median(&offsets);
    let same = offsets
        .iter()
        .all(|offset| (offset - middle).abs() <= SAME_TEMPO_TOLERANCE_SECONDS + ROUNDING);
    if same {
        return Some(TimeRelation::Constant(middle));
    }
    let position = offsets[0];
    let points = thinned(points)
        .into_iter()
        .enumerate()
        .map(|(order, index)| {
            let point = points[index];
            // 最初の点は、丸めの誤差が出ないように原曲の時刻をそのまま使う
            let mapped = if order == 0 {
                point.song
            } else {
                point.karaoke - position
            };
            TimePoint {
                source: Seconds(point.song),
                mapped: Seconds(mapped),
            }
        })
        .collect();
    Some(TimeRelation::Varying { position, points })
}

/// 点の列を間引いて、残す点の番号を順に返す (Douglas–Peucker)。
///
/// 最初と最後を残し、残した点を結ぶ直線から外れすぎる点がなくなるまで、最も外れた点を足す。 足すと
/// 傾きが速さの比の範囲から外れる点は足さない。
fn thinned(points: &[MatchedPoint]) -> Vec<usize> {
    let slope = |from: usize, to: usize| {
        (points[to].karaoke - points[from].karaoke) / (points[to].song - points[from].song)
    };
    let in_range = |from: usize, to: usize| {
        let range = 1.0 / RATIO_LIMIT - ROUNDING..=RATIO_LIMIT + ROUNDING;
        range.contains(&slope(from, to))
    };
    let mut kept = vec![0, points.len() - 1];
    loop {
        let mut farthest: Option<(usize, f64)> = None;
        for pair in kept.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            for index in from + 1..to {
                let straight = points[from].karaoke
                    + slope(from, to) * (points[index].song - points[from].song);
                let distance = (points[index].karaoke - straight).abs();
                if distance > THINNING_TOLERANCE_SECONDS + ROUNDING
                    && farthest.is_none_or(|(_, most)| distance > most)
                    && in_range(from, index)
                    && in_range(index, to)
                {
                    farthest = Some((index, distance));
                }
            }
        }
        let Some((index, _)) = farthest else {
            return kept;
        };
        kept.insert(kept.partition_point(|&other| other < index), index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (原曲の時刻、カラオケの時刻) の一覧の点。
    fn matched(entries: impl IntoIterator<Item = (f64, f64)>) -> Vec<MatchedPoint> {
        entries
            .into_iter()
            .map(|(song, karaoke)| MatchedPoint { song, karaoke })
            .collect()
    }

    /// ずれが `offsets` の、5 秒おきの点。
    fn shifted(offsets: &[f64]) -> Vec<MatchedPoint> {
        matched(offsets.iter().enumerate().map(|(i, offset)| {
            let song = 5.0 * i as f64;
            (song, song + offset)
        }))
    }

    fn constant(points: &[MatchedPoint]) -> f64 {
        let found = time_relation(points);
        assert!(
            matches!(found, Some(TimeRelation::Constant(_))),
            "テンポが同じではない: {found:?}"
        );
        match found {
            Some(TimeRelation::Constant(offset)) => offset,
            _ => unreachable!(),
        }
    }

    fn varying(points: &[MatchedPoint]) -> (f64, Vec<TimePoint>) {
        let found = time_relation(points);
        assert!(
            matches!(found, Some(TimeRelation::Varying { .. })),
            "テンポが違うとされていない: {found:?}"
        );
        match found {
            Some(TimeRelation::Varying { position, points }) => (position, points),
            _ => unreachable!(),
        }
    }

    /// 点の列を (対応の前、後) の組にする。
    fn pairs(points: &[TimePoint]) -> Vec<(f64, f64)> {
        points
            .iter()
            .map(|point| (point.source.0, point.mapped.0))
            .collect()
    }

    fn assert_pairs(actual: &[TimePoint], expected: &[(f64, f64)]) {
        let actual = pairs(actual);
        assert_eq!(actual.len(), expected.len(), "{actual:?} != {expected:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!(
                (a.0 - e.0).abs() < 1e-9 && (a.1 - e.1).abs() < 1e-9,
                "{actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn offsets_within_30ms_of_the_median_are_the_same_tempo() {
        for spread in [0.0299, 0.03] {
            let found = constant(&shifted(&[1.0 - spread, 1.0, 1.0 + spread]));
            assert!((found - 1.0).abs() < 1e-9, "{found}");
        }
        let (position, _) = varying(&shifted(&[1.0 - 0.0301, 1.0, 1.0 + 0.0301]));
        assert!((position - 0.9699).abs() < 1e-9, "{position}");
        // 片側だけが外れても、テンポが違う
        varying(&shifted(&[1.0, 1.0, 1.0301]));
        varying(&shifted(&[0.9699, 1.0, 1.0]));
    }

    #[test]
    fn the_median_offset_weighs_every_point_equally() {
        let found = constant(&shifted(&[1.020, 1.000, 1.001]));
        assert!((found - 1.001).abs() < 1e-9, "{found}");
    }

    #[test]
    fn fewer_than_3_points_decide_nothing() {
        assert_eq!(time_relation(&shifted(&[1.0, 1.0])), None);
        assert_eq!(time_relation(&[]), None);
        assert!(time_relation(&shifted(&[1.0, 1.0, 1.0])).is_some());
    }

    #[test]
    fn a_straight_line_needs_only_its_ends() {
        let points = matched((0..20).map(|i| {
            let song = 4.0 + 5.0 * f64::from(i);
            (song, 1.05 * song + 1.0)
        }));
        let (position, thinned) = varying(&points);
        // 最初の点のずれは 1.05 × 4 + 1 − 4
        assert!((position - 1.2).abs() < 1e-9, "{position}");
        assert_pairs(&thinned, &[(4.0, 4.0), (99.0, 103.75)]);
        // 最初の点の 2 つの値は、ビット単位で同じ
        assert_eq!(thinned[0].source, thinned[0].mapped);
    }

    #[test]
    fn a_change_of_tempo_keeps_one_point_at_the_turn() {
        let points = matched((0..21).map(|i| {
            let song = 5.0 * f64::from(i);
            let karaoke = if i <= 10 {
                song + 2.0
            } else {
                52.0 + 1.1 * (song - 50.0)
            };
            (song, karaoke)
        }));
        let (_, thinned) = varying(&points);
        assert_eq!(thinned.len(), 3, "{thinned:?}");
        assert!((45.0..=55.0).contains(&thinned[1].source.0), "{thinned:?}");
        for pair in thinned.windows(2) {
            assert!(pair[0].source.0 < pair[1].source.0, "{thinned:?}");
            assert!(pair[0].mapped.0 < pair[1].mapped.0, "{thinned:?}");
        }
    }

    #[test]
    fn a_point_is_kept_only_beyond_10ms_from_the_straight_line() {
        let points = |off: f64| {
            matched((0..11).map(|i| {
                let song = 5.0 * f64::from(i);
                (song, 1.05 * song + if i == 5 { off } else { 0.0 })
            }))
        };
        for off in [0.0099, -0.0099, 0.01] {
            assert_pairs(&varying(&points(off)).1, &[(0.0, 0.0), (50.0, 52.5)]);
        }
        assert_pairs(
            &varying(&points(0.0101)).1,
            &[(0.0, 0.0), (25.0, 26.2601), (50.0, 52.5)],
        );
        assert_pairs(
            &varying(&points(-0.0101)).1,
            &[(0.0, 0.0), (25.0, 26.2399), (50.0, 52.5)],
        );
    }

    #[test]
    fn a_point_that_would_make_a_slope_out_of_range_is_not_added() {
        let count = |middle: f64, end: f64| {
            let points = matched([(0.0, 0.0), (10.0, middle), (20.0, end)]);
            varying(&points).1.len()
        };
        // 前の区間の傾きの上限 1.25 と、後の区間の傾きの上限 1.25
        assert_eq!(count(12.5, 21.0), 3);
        assert_eq!(count(12.51, 21.0), 2);
        assert_eq!(count(8.5, 21.0), 3);
        assert_eq!(count(8.49, 21.0), 2);
        // 下限 0.80
        assert_eq!(count(8.0, 19.0), 3);
        assert_eq!(count(7.99, 19.0), 2);
        assert_eq!(count(11.0, 19.0), 3);
        assert_eq!(count(11.01, 19.0), 2);
    }
}
