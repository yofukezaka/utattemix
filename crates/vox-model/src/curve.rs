//! 音符の上に手で描いたピッチカーブ (`CurveOverride`) とその区間 (`CurveSpan`)。

use crate::{Cents, SourceFrame, SourceRange};

/// 描いたカーブの 1 つの連続した区間。 点は (元音源時刻, 有効な中心音高からの相対値) の列。
///
/// 点は 2 つ以上で、元音源時刻が狭義に増え、相対値は有限。 `src` の範囲の検査は、音符に載せる `CurveOverride::new` が行う。
#[derive(Debug, Clone, PartialEq)]
pub struct CurveSpan {
    points: Vec<(SourceFrame, Cents)>,
}

impl CurveSpan {
    /// 点の列から区間を作る。 点が 2 つ未満、元音源時刻が狭義に増えない、相対値が有限でない列は `None`。
    pub fn new(points: Vec<(SourceFrame, Cents)>) -> Option<CurveSpan> {
        if points.len() < 2 {
            return None;
        }
        let increasing = points.windows(2).all(|pair| pair[0].0 < pair[1].0);
        let finite = points.iter().all(|(_, relative)| relative.0.is_finite());
        (increasing && finite).then_some(CurveSpan { points })
    }

    pub fn points(&self) -> &[(SourceFrame, Cents)] {
        &self.points
    }
}

/// 音符に描いたピッチカーブ。 区間は元音源時刻の順に並び、互いに離れている。
#[derive(Debug, Clone, PartialEq)]
pub struct CurveOverride {
    spans: Vec<CurveSpan>,
}

impl CurveOverride {
    /// 区間の列からカーブを作る。 空の列、`src` (始まり以上、終わり未満) の外に点がある列、
    /// 区間が元音源時刻の順でない列、前の区間の最後の点が次の区間の最初の点以上 (重なるか接する) の列は `None`。
    pub fn new(spans: Vec<CurveSpan>, src: SourceRange) -> Option<CurveOverride> {
        if spans.is_empty() {
            return None;
        }
        // 区間の点は狭義に増えるので、最初の点と最後の点が範囲の中なら、すべての点が範囲の中にある
        let inside = spans.iter().all(|span| {
            let points = span.points();
            points[0].0 >= src.start && points[points.len() - 1].0 < src.end
        });
        let separated = spans.windows(2).all(|pair| {
            let previous_last = pair[0].points()[pair[0].points().len() - 1].0;
            previous_last < pair[1].points()[0].0
        });
        (inside && separated).then_some(CurveOverride { spans })
    }

    pub fn spans(&self) -> &[CurveSpan] {
        &self.spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(frame: u64, cents: f64) -> (SourceFrame, Cents) {
        (SourceFrame(frame), Cents(cents))
    }

    /// 検査を通さずに作った区間 (`CurveOverride::new` のテストを `CurveSpan::new` から切り離す)。
    fn raw_span(frames: &[u64]) -> CurveSpan {
        CurveSpan {
            points: frames.iter().map(|&frame| point(frame, 0.0)).collect(),
        }
    }

    fn src() -> SourceRange {
        SourceRange {
            start: SourceFrame(1000),
            end: SourceFrame(2000),
        }
    }

    #[test]
    fn curve_span_needs_two_increasing_finite_points() {
        // 点の数
        assert!(CurveSpan::new(Vec::new()).is_none());
        assert!(CurveSpan::new(vec![point(10, 0.0)]).is_none());
        let two = CurveSpan::new(vec![point(10, 0.0), point(11, -5.5)]);
        assert!(two.is_some());
        assert_eq!(
            two.unwrap().points(),
            [point(10, 0.0), point(11, -5.5)].as_slice()
        );
        let three = CurveSpan::new(vec![point(10, 0.0), point(20, 30.0), point(40, -30.0)]);
        assert!(three.is_some());
        // 時刻が狭義に増える
        assert!(CurveSpan::new(vec![point(10, 0.0), point(10, 0.0)]).is_none());
        assert!(CurveSpan::new(vec![point(11, 0.0), point(10, 0.0)]).is_none());
        assert!(CurveSpan::new(vec![point(10, 0.0), point(20, 0.0), point(20, 1.0)]).is_none());
        assert!(CurveSpan::new(vec![point(10, 0.0), point(30, 0.0), point(20, 1.0)]).is_none());
        // 相対値は有限
        assert!(CurveSpan::new(vec![point(10, f64::NAN), point(20, 0.0)]).is_none());
        assert!(CurveSpan::new(vec![point(10, 0.0), point(20, f64::NAN)]).is_none());
        assert!(CurveSpan::new(vec![point(10, 0.0), point(20, f64::INFINITY)]).is_none());
        assert!(CurveSpan::new(vec![point(10, f64::NEG_INFINITY), point(20, 0.0)]).is_none());
    }

    #[test]
    fn curve_override_checks_range_order_and_gaps() {
        // 空
        assert!(CurveOverride::new(Vec::new(), src()).is_none());
        // 範囲の両端: `src.start` と `src.end - 1` は範囲の中
        let inside = CurveOverride::new(vec![raw_span(&[1000, 1999])], src());
        assert!(inside.is_some());
        assert_eq!(
            inside.unwrap().spans(),
            [raw_span(&[1000, 1999])].as_slice()
        );
        // `src.end` は外、`src.start - 1` は外
        assert!(CurveOverride::new(vec![raw_span(&[1000, 2000])], src()).is_none());
        assert!(CurveOverride::new(vec![raw_span(&[999, 1500])], src()).is_none());
        // 区間が接する (前の最後の点 = 次の最初の点) は不正、1 フレーム離れるのは正しい
        assert!(
            CurveOverride::new(
                vec![raw_span(&[1000, 1200]), raw_span(&[1200, 1400])],
                src()
            )
            .is_none()
        );
        assert!(
            CurveOverride::new(
                vec![raw_span(&[1000, 1200]), raw_span(&[1201, 1400])],
                src()
            )
            .is_some()
        );
        // 重なる
        assert!(
            CurveOverride::new(
                vec![raw_span(&[1000, 1200]), raw_span(&[1199, 1400])],
                src()
            )
            .is_none()
        );
        assert!(
            CurveOverride::new(
                vec![raw_span(&[1000, 1200]), raw_span(&[1100, 1400])],
                src()
            )
            .is_none()
        );
        // 順が逆
        assert!(
            CurveOverride::new(
                vec![raw_span(&[1500, 1600]), raw_span(&[1000, 1200])],
                src()
            )
            .is_none()
        );
        // 2 つ目の区間が範囲の外
        assert!(
            CurveOverride::new(
                vec![raw_span(&[1000, 1200]), raw_span(&[1300, 2000])],
                src()
            )
            .is_none()
        );
    }
}
