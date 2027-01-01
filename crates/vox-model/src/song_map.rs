//! 曲の時間の対応。 原曲の元音源の秒と、対応した後の秒の組を並べ、曲ごとに高々 1 つ持つ。

use std::sync::Arc;

use crate::{Seconds, SourceHash};

/// 曲の時間の対応の 1 点。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongMapPoint {
    pub source: Seconds,
    pub mapped: Seconds,
}

/// 曲の時間の対応。 中身は非公開で、条件に合わない列からは作れない。
#[derive(Debug, Clone, PartialEq)]
pub struct SongMap {
    song: SourceHash,
    karaoke: SourceHash,
    points: Arc<[SongMapPoint]>,
}

impl SongMap {
    /// 点が 2 つ以上で、どの値も有限で、原曲の秒も対応した秒も点ごとに増えるときだけ作る。
    /// 最初の点の 2 つの値は違ってよい。
    pub fn new(
        song: SourceHash,
        karaoke: SourceHash,
        points: Vec<SongMapPoint>,
    ) -> Option<SongMap> {
        let finite = points
            .iter()
            .all(|point| point.source.0.is_finite() && point.mapped.0.is_finite());
        let increasing = points
            .windows(2)
            .all(|pair| pair[0].source < pair[1].source && pair[0].mapped < pair[1].mapped);
        (points.len() >= 2 && finite && increasing).then(|| SongMap {
            song,
            karaoke,
            points: points.into(),
        })
    }

    /// 原曲の音源のハッシュ。
    pub fn song(&self) -> SourceHash {
        self.song
    }

    /// 合わせた相手のカラオケの音源のハッシュ。
    pub fn karaoke(&self) -> SourceHash {
        self.karaoke
    }

    pub fn points(&self) -> &[SongMapPoint] {
        &self.points
    }

    /// 原曲の元音源の秒を、対応した後の秒にする。 点の間は直線で、範囲の外は端の区間の傾きで延ばす。
    pub fn map(&self, source: Seconds) -> Seconds {
        self.interpolate(source, |point| point.source, |point| point.mapped)
    }

    /// `map` の逆。 どちらの秒も増えるだけなので、1 つに決まる。
    pub fn inverse(&self, mapped: Seconds) -> Seconds {
        self.interpolate(mapped, |point| point.mapped, |point| point.source)
    }

    /// `from` の軸の `at` を `to` の軸の値にする。 `at` 以下で最後の点 (なければ最初の点) を基準にするので、
    /// 点の上の値は丸めなしでその点の値になる。
    fn interpolate(
        &self,
        at: Seconds,
        from: impl Fn(&SongMapPoint) -> Seconds,
        to: impl Fn(&SongMapPoint) -> Seconds,
    ) -> Seconds {
        let anchor = self
            .points
            .partition_point(|point| from(point) <= at)
            .saturating_sub(1);
        // `new` が点を 2 つ以上にするので、区間は必ずある。
        let start = anchor.min(self.points.len() - 2);
        let (low, high) = (&self.points[start], &self.points[start + 1]);
        let slope = (to(high).0 - to(low).0) / (from(high).0 - from(low).0);
        let base = &self.points[anchor];
        Seconds(to(base).0 + (at.0 - from(base).0) * slope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    fn points(values: &[(f64, f64)]) -> Vec<SongMapPoint> {
        values
            .iter()
            .map(|(source, mapped)| SongMapPoint {
                source: Seconds(*source),
                mapped: Seconds(*mapped),
            })
            .collect()
    }

    fn built(values: &[(f64, f64)]) -> Option<SongMap> {
        SongMap::new(hash(1), hash(2), points(values))
    }

    #[test]
    fn song_map_needs_two_points_that_increase() {
        assert!(built(&[]).is_none(), "点 0 個");
        assert!(built(&[(0.0, 0.0)]).is_none(), "点 1 個");
        let made = built(&[(0.0, 0.0), (1.0, 1.0)]);
        assert!(made.is_some(), "点 2 個");
        let made = made.expect("点 2 個");
        assert_eq!(made.song(), hash(1));
        assert_eq!(made.karaoke(), hash(2));
        assert_eq!(made.points(), points(&[(0.0, 0.0), (1.0, 1.0)]).as_slice());

        assert!(built(&[(0.0, 0.0), (0.0, 1.0)]).is_none(), "原曲の秒が同じ");
        assert!(built(&[(0.0, 0.0), (1.0, 0.0)]).is_none(), "対応の秒が同じ");
        assert!(built(&[(1.0, 1.0), (0.0, 2.0)]).is_none(), "原曲の秒が減る");
        assert!(built(&[(0.0, 1.0), (1.0, 0.0)]).is_none(), "対応の秒が減る");
        // 3 点目以降の区間も増える必要がある。
        assert!(
            built(&[(0.0, 0.0), (1.0, 1.0), (2.0, 1.0)]).is_none(),
            "3 点目が増えない"
        );

        // 非有限の値は、増えるだけの位置に置いても作れない (4 か所のそれぞれ)。
        for (label, values) in [
            ("1 点目の原曲 -inf", [(f64::NEG_INFINITY, 0.0), (1.0, 1.0)]),
            ("1 点目の対応 -inf", [(0.0, f64::NEG_INFINITY), (1.0, 1.0)]),
            ("2 点目の原曲 +inf", [(0.0, 0.0), (f64::INFINITY, 1.0)]),
            ("2 点目の対応 +inf", [(0.0, 0.0), (1.0, f64::INFINITY)]),
            ("1 点目の原曲 NaN", [(f64::NAN, 0.0), (1.0, 1.0)]),
            ("1 点目の対応 NaN", [(0.0, f64::NAN), (1.0, 1.0)]),
            ("2 点目の原曲 NaN", [(0.0, 0.0), (f64::NAN, 1.0)]),
            ("2 点目の対応 NaN", [(0.0, 0.0), (1.0, f64::NAN)]),
        ] {
            assert!(built(&values).is_none(), "{label}");
        }
    }

    #[test]
    fn song_map_allows_a_first_point_with_different_values() {
        assert!(built(&[(1.0, 2.0), (3.0, 5.0)]).is_some());
    }

    #[test]
    fn song_map_is_linear_between_points_and_extends_the_end_slopes() {
        let made = built(&[(10.0, 10.0), (20.0, 30.0), (40.0, 40.0)]);
        assert!(made.is_some());
        let map = made.expect("対応を作れる");
        // (原曲の秒, 対応した秒)
        for (source, mapped) in [
            (10.0, 10.0),
            (15.0, 20.0),
            (20.0, 30.0),
            (30.0, 35.0),
            (40.0, 40.0),
            (0.0, -10.0),
            (60.0, 50.0),
        ] {
            assert_eq!(map.map(Seconds(source)), Seconds(mapped), "map({source})");
            assert_eq!(
                map.inverse(Seconds(mapped)),
                Seconds(source),
                "inverse({mapped})"
            );
        }
    }
}
