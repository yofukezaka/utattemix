//! 横のドラッグで、つかんだ端を拍の線に吸い付かせる計算 (feature doc
//! `docs/superpowers/specs/2026-12-22-f142-beat-snap.md` と `2026-12-25-f179-snap-unit.md`、
//! `2026-12-25-f184-snap-coarsen-threshold.md`)。 格子、合わせる単位、つかんだ端の位置、ポインターの横の差、拡大率、
//! 動かせる範囲から、合う線と合わせる量を返す。 egui には依存しない。

use std::iter::successors;
use std::ops::RangeInclusive;

use vox_core::{Grid, Seconds, SnapUnit, TrackFrame, TrackTimebase};

/// 吸い付く距離の上限 (px)。 ちょうどを含む。
pub const SNAP_DISTANCE_PX: f64 = 8.0;
/// 吸い付く線の間隔の下限 (px)。 ちょうどは足りる。 `SNAP_DISTANCE_PX` と値は同じだが、距離ではなく線の間隔で、別の量。
pub const MIN_LINE_SPACING_PX: f64 = 8.0;
/// 吸い付く距離が `SNAP_DISTANCE_PX` になる線の間隔の下限 (px)。 ちょうどは足りる。 これより狭い線では、間隔の
/// 3 分の 1 にする。
const FULL_DISTANCE_SPACING_PX: f64 = 24.0;
/// 距離と間隔の比較に許す誤差 (px)。 `60 / BPM` などの丸めで、ちょうどの線が外れないようにする。
const ROUNDING_PX: f64 = 1e-6;

/// つかんだ端の、押した時点の聞こえる位置 (開始位置補正を含む出力時刻)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapEdge {
    pub timebase: TrackTimebase,
    pub at: TrackFrame,
}

/// 合った線と、そこへ合わせる量 (フレーム数)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatSnap {
    pub delta: i64,
    pub line: Seconds,
}

/// つかんだ端 `edge` を、ポインターの横の差 `pointer_dx_px` だけ動かした位置の近くの線に合わせる。 合う線がなければ `None`。
///
/// 使う単位は、テンポの区切りごとに、`unit` から始めて、線の間隔が `MIN_LINE_SPACING_PX` 以上になるまで粗くする。
/// 距離は、範囲に収める前の位置から画面の px で測る。 合わせる量が `range` の中にあり、線が属する区切りの吸い付く距離の
/// 中にある線のうち、最も近いもの (同じ距離なら後ろの線) を返す。
pub fn snap(
    grid: &Grid,
    unit: SnapUnit,
    edge: SnapEdge,
    pointer_dx_px: f64,
    pixels_per_second: f64,
    range: RangeInclusive<i64>,
) -> Option<BeatSnap> {
    let wanted = edge.timebase.seconds_at(edge.at).0 + pointer_dx_px / pixels_per_second;
    let reach = (SNAP_DISTANCE_PX + ROUNDING_PX) / pixels_per_second;
    let window = Seconds(wanted - reach)..Seconds(wanted + reach);
    // 4 分音符の長さと 1 拍の長さの比は拍子で決まり、区切りによらない
    let quarter_per_beat =
        grid.quarter_at(Seconds(wanted)).0 / grid.beat_seconds(grid.section_at(Seconds(wanted)));
    // 区切りで使う単位と、その線の吸い付く距離 (px)。 4 分でも間隔が足りなければ `None`
    let used_in = |section: usize| {
        let quarter_px = grid.beat_seconds(section) * quarter_per_beat * pixels_per_second;
        successors(Some(unit), |&used| coarser(used))
            .map(|used| (used, quarter_px / f64::from(used.lines_per_quarter())))
            .find(|&(_, spacing)| spacing >= MIN_LINE_SPACING_PX - ROUNDING_PX)
            .map(|(used, spacing)| {
                let distance = if spacing >= FULL_DISTANCE_SPACING_PX - ROUNDING_PX {
                    SNAP_DISTANCE_PX
                } else {
                    spacing / 3.0
                };
                (used, distance)
            })
    };
    // 範囲にかかる区切りが使う単位の線だけを列挙する (使わない細かい線は、数が多くなりうる)
    let mut units: Vec<SnapUnit> = Vec::new();
    for section in grid.section_at(window.start)..=grid.section_at(window.end) {
        if let Some((used, _)) = used_in(section)
            && !units.contains(&used)
        {
            units.push(used);
        }
    }
    let candidates: Vec<(f64, BeatSnap)> = units
        .into_iter()
        .flat_map(|listed| {
            grid.snap_lines_in(window.clone(), listed)
                .into_iter()
                .map(move |line| (listed, line))
        })
        .filter_map(|(listed, line)| {
            let (used, reach_px) = used_in(line.section)?;
            let delta = edge.timebase.frame_at(line.at).0.saturating_sub(edge.at.0);
            let distance = (line.at.0 - wanted).abs() * pixels_per_second;
            (used == listed && range.contains(&delta) && distance <= reach_px + ROUNDING_PX)
                .then_some((
                    distance,
                    BeatSnap {
                        delta,
                        line: line.at,
                    },
                ))
        })
        .collect();
    let nearest = candidates
        .iter()
        .map(|(distance, _)| *distance)
        .fold(f64::INFINITY, f64::min);
    candidates
        .into_iter()
        .filter(|(distance, _)| *distance <= nearest + ROUNDING_PX)
        .map(|(_, found)| found)
        .max_by(|a, b| a.line.0.total_cmp(&b.line.0))
}

/// `unit` の 1 段粗い単位。 4 分より粗いものはない。
fn coarser(unit: SnapUnit) -> Option<SnapUnit> {
    match unit {
        SnapUnit::ThirtySecond => Some(SnapUnit::Sixteenth),
        SnapUnit::Sixteenth => Some(SnapUnit::Eighth),
        SnapUnit::SixteenthTriplet => Some(SnapUnit::EighthTriplet),
        SnapUnit::Eighth | SnapUnit::EighthTriplet => Some(SnapUnit::Quarter),
        SnapUnit::Quarter => None,
    }
}

#[cfg(test)]
mod tests {
    use vox_core::{FrameOffset, TempoSection, TempoSections, TimeSignature};

    use super::*;

    const WIDE: RangeInclusive<i64> = -100_000_000..=100_000_000;

    fn section(start: Option<f64>, bpm: f64, bar_start: f64) -> TempoSection {
        TempoSection {
            start: start.map(Seconds),
            bpm,
            bar_start: Seconds(bar_start),
            on_detected_beats: false,
        }
    }

    /// 起点 0 秒、4/4 の格子。
    fn grid(list: &[TempoSection]) -> Grid {
        let sections = TempoSections::new(list.to_vec()).expect("区切りの条件を満たす");
        Grid::new(&sections, Seconds(0.0), TimeSignature::FourFour)
    }

    /// 120 BPM (小節の頭は 0 秒)。
    fn grid_120() -> Grid {
        grid(&[section(None, 120.0, 0.0)])
    }

    /// 120 BPM の区切り 2 つ。 2 つ目は 2.1 秒からで、小節の頭は 2.14 秒。 前の区切りの最後の 8 分の線は 2.0 秒、次の
    /// 区切りの最初の 8 分の線は 2.14 秒 (100 px/秒で 14 px 離れる)。
    fn two_sections() -> Grid {
        grid(&[section(None, 120.0, 0.0), section(Some(2.1), 120.0, 2.14)])
    }

    /// 48000 Hz、補正 0 の、フレーム `at` の端。
    fn edge(at: i64) -> SnapEdge {
        SnapEdge {
            timebase: TrackTimebase::new(48_000, FrameOffset(0)),
            at: TrackFrame(at),
        }
    }

    /// 48000 フレーム (100 px/秒で 100 px) の端を `dx` px 動かしたときの、`8分`・100 px/秒 (線の間隔 25 px、距離 8 px) の
    /// 結果。
    fn eighth_at_100(grid: &Grid, dx: f64, range: RangeInclusive<i64>) -> Option<(i64, f64)> {
        snap(grid, SnapUnit::Eighth, edge(48_000), dx, 100.0, range)
            .map(|found| (found.delta, found.line.0))
    }

    /// 48000 フレーム (1 秒) の端を、拡大率 `pixels_per_second` で、出力時刻 `target` 秒へ動かしたときに合う線の秒。
    fn line_near(grid: &Grid, unit: SnapUnit, pixels_per_second: f64, target: f64) -> Option<f64> {
        let dx = (target - 1.0) * pixels_per_second;
        snap(grid, unit, edge(48_000), dx, pixels_per_second, WIDE).map(|found| found.line.0)
    }

    /// `line_near` の結果が `expected` (秒。 なければ合わない) か。
    #[track_caller]
    fn assert_near(
        grid: &Grid,
        unit: SnapUnit,
        pixels_per_second: f64,
        target: f64,
        expected: Option<f64>,
    ) {
        let actual = line_near(grid, unit, pixels_per_second, target);
        let same = match (actual, expected) {
            (Some(actual), Some(expected)) => (actual - expected).abs() < 1e-9,
            (None, None) => true,
            _ => false,
        };
        assert!(
            same,
            "{unit:?} {pixels_per_second} px/秒 {target} 秒: {actual:?} は {expected:?} のはず"
        );
    }

    #[test]
    fn i1_a_line_8_px_away_attracts_and_just_outside_does_not() {
        let grid = grid_120();
        // 線は 25 px おき。 端を 117 px へ: 125 px の線まで 8 px
        assert_eq!(eighth_at_100(&grid, 17.0, WIDE), Some((12_000, 1.25)));
        assert_eq!(eighth_at_100(&grid, 16.9375, WIDE), None);
        // 反対側から。 133 px は 125 px の線まで 8 px
        assert_eq!(eighth_at_100(&grid, 33.0, WIDE), Some((12_000, 1.25)));
        assert_eq!(eighth_at_100(&grid, 33.0625, WIDE), None);
    }

    #[test]
    fn i1_a_tie_goes_to_the_later_line() {
        let grid = two_sections();
        // 207 px は、200 px の線からも 214 px の線からも 7 px
        assert_eq!(eighth_at_100(&grid, 107.0, WIDE), Some((54_720, 2.14)));
        // 206.5 px は、200 px の線の方が近い
        assert_eq!(eighth_at_100(&grid, 106.5, WIDE), Some((48_000, 2.0)));
    }

    #[test]
    fn i4_a_line_at_the_range_end_is_a_candidate_and_one_frame_outside_is_not() {
        let grid = grid_120();
        // 120 px。 125 px の線 (+12000 フレーム) まで 5 px
        assert_eq!(
            eighth_at_100(&grid, 20.0, -48_000..=12_000),
            Some((12_000, 1.25))
        );
        assert_eq!(eighth_at_100(&grid, 20.0, -48_000..=11_999), None);
        // 80 px。 75 px の線 (-12000 フレーム) まで 5 px
        assert_eq!(
            eighth_at_100(&grid, -20.0, -12_000..=48_000),
            Some((-12_000, 0.75))
        );
        assert_eq!(eighth_at_100(&grid, -20.0, -11_999..=48_000), None);
    }

    #[test]
    fn i4_the_line_on_the_other_side_attracts_when_the_nearest_is_out_of_range() {
        let grid = two_sections();
        // 207.5 px は 214 px の線 (+54720) が近い (6.5 px)。 範囲の外なら、200 px の線 (+48000。 7.5 px)
        assert_eq!(
            eighth_at_100(&grid, 107.5, -48_000..=54_720),
            Some((54_720, 2.14))
        );
        assert_eq!(
            eighth_at_100(&grid, 107.5, -48_000..=54_719),
            Some((48_000, 2.0))
        );
    }

    /// 16 分 3 連の最初の線 (1 秒の次) と、8 分 3 連の最初の線 (1 秒の次)。
    const SIXTEENTH_TRIPLET: f64 = 1.0 + 1.0 / 12.0;
    const EIGHTH_TRIPLET: f64 = 1.0 + 1.0 / 6.0;

    #[test]
    fn u1_each_unit_attracts_its_own_lines_and_not_finer_ones() {
        use SnapUnit::{Eighth, EighthTriplet, Quarter, Sixteenth, SixteenthTriplet, ThirtySecond};
        let grid = grid_120();
        for (unit, target, expected) in [
            (Quarter, 1.5, Some(1.5)),
            (Quarter, 1.25, None),
            (Eighth, 1.25, Some(1.25)),
            (Eighth, 1.125, None),
            (EighthTriplet, EIGHTH_TRIPLET, Some(EIGHTH_TRIPLET)),
            (EighthTriplet, SIXTEENTH_TRIPLET, None),
            (Sixteenth, 1.125, Some(1.125)),
            (Sixteenth, 1.0625, None),
            (SixteenthTriplet, SIXTEENTH_TRIPLET, Some(SIXTEENTH_TRIPLET)),
            (SixteenthTriplet, 1.125, None),
            (ThirtySecond, 1.0625, Some(1.0625)),
            (ThirtySecond, 1.03125, None),
        ] {
            assert_near(&grid, unit, 1000.0, target, expected);
        }
    }

    #[test]
    fn u2_each_unit_keeps_its_lines_down_to_8_px_and_then_gets_one_step_coarser() {
        use SnapUnit::{Eighth, EighthTriplet, Quarter, Sixteenth, SixteenthTriplet, ThirtySecond};
        let grid = grid_120();
        // (単位, 線の間隔が 8 px になる拡大率, その単位だけの線, 1 段粗くなるとその位置で合う線, 1 段粗い単位の線)
        for (unit, limit, own, at_own, coarser) in [
            (ThirtySecond, 128.0, 1.0625, None, Some(1.125)),
            (
                SixteenthTriplet,
                96.0,
                SIXTEENTH_TRIPLET,
                None,
                Some(EIGHTH_TRIPLET),
            ),
            (Sixteenth, 64.0, 1.125, None, Some(1.25)),
            // 4 分の線の間隔は 24 px をわずかに切り、距離 (3 分の 1) が 3 連の線の位置に届く
            (EighthTriplet, 48.0, EIGHTH_TRIPLET, Some(1.0), Some(1.5)),
            (Eighth, 32.0, 1.25, None, Some(1.5)),
            (Quarter, 16.0, 1.5, None, None),
        ] {
            assert_near(&grid, unit, limit, own, Some(own));
            assert_near(&grid, unit, limit - 0.1, own, at_own);
            if let Some(coarser) = coarser {
                assert_near(&grid, unit, limit - 0.1, coarser, Some(coarser));
            }
        }
    }

    #[test]
    fn u2_32nd_and_16th_triplets_get_coarser_step_by_step_down_to_quarters() {
        use SnapUnit::{SixteenthTriplet, ThirtySecond};
        let grid = grid_120();
        // 32分 → 16分 (64 px/秒以上) → 8分 (32 以上) → 4分 (16 以上) → なし
        for (pixels_per_second, target, expected) in [
            (64.0, 1.125, Some(1.125)),
            (64.0, 1.0625, None),
            (63.9, 1.125, None),
            (63.9, 1.25, Some(1.25)),
            (32.0, 1.25, Some(1.25)),
            (31.9, 1.25, None),
            (31.9, 1.5, Some(1.5)),
            (16.0, 1.5, Some(1.5)),
            (15.9, 1.5, None),
        ] {
            assert_near(&grid, ThirtySecond, pixels_per_second, target, expected);
        }
        // 16分3連 → 8分3連 (48 px/秒以上) → 4分 (16 以上。 8分は通らない) → なし
        for (pixels_per_second, target, expected) in [
            (48.0, EIGHTH_TRIPLET, Some(EIGHTH_TRIPLET)),
            (47.9, EIGHTH_TRIPLET, Some(1.0)),
            (47.9, 1.25, None),
            (47.9, 1.5, Some(1.5)),
            (16.0, 1.5, Some(1.5)),
            (15.9, 1.5, None),
        ] {
            assert_near(&grid, SixteenthTriplet, pixels_per_second, target, expected);
        }
    }

    #[test]
    fn u2_sections_choose_their_unit_separately() {
        use SnapUnit::{Sixteenth, ThirtySecond};
        // 120 BPM の区切りと、4 秒からの 60 BPM の区切り
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(4.0), 60.0, 4.0)]);
        // 64 px/秒の 16分: 前 (8 px) も後ろ (16 px) も 16 分
        assert_near(&grid, Sixteenth, 64.0, 1.125, Some(1.125));
        assert_near(&grid, Sixteenth, 64.0, 4.25, Some(4.25));
        // 63.9 px/秒の 16分: 前だけ 8 分になる
        assert_near(&grid, Sixteenth, 63.9, 1.125, None);
        assert_near(&grid, Sixteenth, 63.9, 1.25, Some(1.25));
        assert_near(&grid, Sixteenth, 63.9, 4.25, Some(4.25));
        // 100 px/秒の 32分: 前は 16 分 (12.5 px)、後ろは 32 分 (12.5 px)
        assert_near(&grid, ThirtySecond, 100.0, 1.0625, None);
        assert_near(&grid, ThirtySecond, 100.0, 1.125, Some(1.125));
        assert_near(&grid, ThirtySecond, 100.0, 4.125, Some(4.125));
    }

    #[test]
    fn u3_16th_lines_attract_down_to_a_third_of_the_zoom_of_24_px() {
        let grid = grid_120();
        assert_near(&grid, SnapUnit::Sixteenth, 64.0, 1.125, Some(1.125));
        assert_near(&grid, SnapUnit::Sixteenth, 63.9, 1.125, None);
    }

    #[test]
    fn u4_the_distance_is_a_third_of_the_spacing_under_24_px() {
        let grid = grid_120();
        // (拡大率, 距離 px)。 16 分の線の間隔は 24、18、12、8 px
        for (pixels_per_second, reach) in
            [(192.0, 8.0), (144.0, 6.0), (96.0, 4.0), (64.0, 8.0 / 3.0)]
        {
            for side in [-1.0, 1.0] {
                let at = |distance: f64| 1.125 + side * distance / pixels_per_second;
                let unit = SnapUnit::Sixteenth;
                assert_near(&grid, unit, pixels_per_second, at(reach), Some(1.125));
                assert_near(&grid, unit, pixels_per_second, at(reach + 0.01), None);
            }
        }
    }

    #[test]
    fn u5_each_line_attracts_within_the_distance_of_its_own_section() {
        // 120 BPM の区切り (100 px/秒の 16 分は 12.5 px おきで、距離は 12.5 / 3 px) の後に、4.05 秒からの 60 BPM の区切り
        // (16 分は 25 px おきで、距離は 8 px)
        let after = |bar_start: f64| {
            grid(&[
                section(None, 120.0, 0.0),
                section(Some(4.05), 60.0, bar_start),
            ])
        };
        let unit = SnapUnit::Sixteenth;
        // 400 px と 412 px の線
        let grid = after(4.12);
        // 405 px: 400 px の線は近いが距離の外で、412 px の線は距離の中
        assert_near(&grid, unit, 100.0, 4.05, Some(4.12));
        assert_near(&grid, unit, 100.0, 4.04, Some(4.0));
        // 404.9 px: ポインターは前の区切りにあるが、412 px の線は後ろの区切りの距離 (8 px) の中
        assert_near(&grid, unit, 100.0, 4.049, Some(4.12));
        // 400 px と 408 px の線。 404 px はどちらからも 4 px で、後ろの線
        assert_near(&after(4.08), unit, 100.0, 4.04, Some(4.08));
    }

    #[test]
    fn the_amount_is_the_line_rounded_to_the_nearest_frame() {
        // 44100 Hz、130 BPM の 4 分の線は 6/13 秒おきで、フレームの間にある。 6/13 秒 = 20353.85、18/13 秒 = 61061.54、
        // 24/13 秒 = 81415.38 フレーム
        let grid = grid(&[section(None, 130.0, 0.0)]);
        // 補正 +1000 の端 (元音源の 44100 フレーム) は 45100、補正 -1000 の端は 43100
        for (offset, at, dx, delta) in [
            (1_000, 45_100, 36.0, 15_962),
            (1_000, 45_100, -56.0, -24_746),
            (1_000, 45_100, 82.0, 36_315),
            (-1_000, 43_100, 41.0, 17_962),
        ] {
            let edge = SnapEdge {
                timebase: TrackTimebase::new(44_100, FrameOffset(offset)),
                at: TrackFrame(at),
            };
            let found = snap(&grid, SnapUnit::Quarter, edge, dx, 100.0, WIDE);
            assert_eq!(
                found.map(|found| found.delta),
                Some(delta),
                "補正 {offset}、{dx} px"
            );
        }
    }
}
