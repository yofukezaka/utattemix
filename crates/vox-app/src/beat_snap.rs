//! 横のドラッグで、つかんだ端を拍の線に吸い付かせる計算 (feature doc
//! `docs/superpowers/specs/2026-12-22-f142-beat-snap.md`)。 格子、細かさ、つかんだ端の位置、ポインターの横の差、拡大率、
//! 動かせる範囲から、合う線と合わせる量を返す。 egui には依存しない。

use std::iter::successors;
use std::ops::RangeInclusive;

use vox_core::{BeatResolution, Grid, Seconds, TrackFrame, TrackTimebase};

/// 吸い付く距離 (px)。 ちょうどを含む。
pub const SNAP_DISTANCE_PX: f64 = 8.0;
/// 吸い付く線の間隔の下限 (px)。 ちょうどは足りる。
pub const MIN_LINE_SPACING_PX: f64 = 24.0;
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
/// 距離は、範囲に収める前の位置から画面の px で測る。 合わせる量が `range` の中にあり、`SNAP_DISTANCE_PX` 以内の線のうち、
/// 最も近いもの (同じ距離なら後ろの線) を返す。
pub fn snap(
    grid: &Grid,
    resolution: BeatResolution,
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
    // 区切りで使う細かさ。 選んだ細かさから、線の間隔が下限以上になるまで粗くする。 4 分でも足りなければ `None`
    let level_in = |section: usize| {
        let quarter_px = grid.beat_seconds(section) * quarter_per_beat * pixels_per_second;
        successors(Some(resolution), |&level| coarser(level)).find(|level| {
            quarter_px / f64::from(level.lines_per_quarter()) >= MIN_LINE_SPACING_PX - ROUNDING_PX
        })
    };
    // 範囲にかかる区切りが使う細かさの線だけを列挙する (使わない細かい線は、数が多くなりうる)
    let mut levels: Vec<BeatResolution> = Vec::new();
    for section in grid.section_at(window.start)..=grid.section_at(window.end) {
        if let Some(level) = level_in(section)
            && !levels.contains(&level)
        {
            levels.push(level);
        }
    }
    let candidates: Vec<(f64, BeatSnap)> = levels
        .into_iter()
        .flat_map(|level| {
            grid.lines_in(window.clone(), level)
                .into_iter()
                .filter(move |line| level_in(line.section) == Some(level))
        })
        .filter_map(|line| {
            let delta = edge.timebase.frame_at(line.at).0.saturating_sub(edge.at.0);
            let distance = (line.at.0 - wanted).abs() * pixels_per_second;
            (range.contains(&delta) && distance <= SNAP_DISTANCE_PX + ROUNDING_PX).then_some((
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

/// `resolution` の 1 段粗い細かさ。 4 分より粗いものはない。
fn coarser(resolution: BeatResolution) -> Option<BeatResolution> {
    match resolution {
        BeatResolution::Auto | BeatResolution::Sixteenth => Some(BeatResolution::Eighth),
        BeatResolution::SixteenthTriplet => Some(BeatResolution::EighthTriplet),
        BeatResolution::Eighth | BeatResolution::EighthTriplet => Some(BeatResolution::Quarter),
        BeatResolution::Quarter => None,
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

    /// 48000 フレーム (100 px/秒で 100 px) の端を `dx` px 動かしたときの、`自動`・100 px/秒の結果。
    fn auto_at_100(grid: &Grid, dx: f64, range: RangeInclusive<i64>) -> Option<(i64, f64)> {
        snap(grid, BeatResolution::Auto, edge(48_000), dx, 100.0, range)
            .map(|found| (found.delta, found.line.0))
    }

    /// 48000 フレーム (1 秒) の端を、拡大率 `pixels_per_second` で、出力時刻 `target` 秒へ動かしたときに合う線の秒。
    fn line_near(
        grid: &Grid,
        resolution: BeatResolution,
        pixels_per_second: f64,
        target: f64,
    ) -> Option<f64> {
        let dx = (target - 1.0) * pixels_per_second;
        snap(grid, resolution, edge(48_000), dx, pixels_per_second, WIDE).map(|found| found.line.0)
    }

    /// `line_near` の結果が `expected` (秒。 なければ合わない) か。
    #[track_caller]
    fn assert_near(
        grid: &Grid,
        resolution: BeatResolution,
        pixels_per_second: f64,
        target: f64,
        expected: Option<f64>,
    ) {
        let actual = line_near(grid, resolution, pixels_per_second, target);
        let same = match (actual, expected) {
            (Some(actual), Some(expected)) => (actual - expected).abs() < 1e-9,
            (None, None) => true,
            _ => false,
        };
        assert!(
            same,
            "{resolution:?} {pixels_per_second} px/秒 {target} 秒: {actual:?} は {expected:?} のはず"
        );
    }

    #[test]
    fn i1_a_line_8_px_away_attracts_and_just_outside_does_not() {
        let grid = grid_120();
        // 線は 25 px おき。 端を 117 px へ: 125 px の線まで 8 px
        assert_eq!(auto_at_100(&grid, 17.0, WIDE), Some((12_000, 1.25)));
        assert_eq!(auto_at_100(&grid, 16.9375, WIDE), None);
        // 反対側から。 133 px は 125 px の線まで 8 px
        assert_eq!(auto_at_100(&grid, 33.0, WIDE), Some((12_000, 1.25)));
        assert_eq!(auto_at_100(&grid, 33.0625, WIDE), None);
    }

    #[test]
    fn i1_a_tie_goes_to_the_later_line() {
        let grid = two_sections();
        // 207 px は、200 px の線からも 214 px の線からも 7 px
        assert_eq!(auto_at_100(&grid, 107.0, WIDE), Some((54_720, 2.14)));
        // 206.5 px は、200 px の線の方が近い
        assert_eq!(auto_at_100(&grid, 106.5, WIDE), Some((48_000, 2.0)));
    }

    #[test]
    fn i4_a_line_at_the_range_end_is_a_candidate_and_one_frame_outside_is_not() {
        let grid = grid_120();
        // 120 px。 125 px の線 (+12000 フレーム) まで 5 px
        assert_eq!(
            auto_at_100(&grid, 20.0, -48_000..=12_000),
            Some((12_000, 1.25))
        );
        assert_eq!(auto_at_100(&grid, 20.0, -48_000..=11_999), None);
        // 80 px。 75 px の線 (-12000 フレーム) まで 5 px
        assert_eq!(
            auto_at_100(&grid, -20.0, -12_000..=48_000),
            Some((-12_000, 0.75))
        );
        assert_eq!(auto_at_100(&grid, -20.0, -11_999..=48_000), None);
    }

    #[test]
    fn i4_the_line_on_the_other_side_attracts_when_the_nearest_is_out_of_range() {
        let grid = two_sections();
        // 207.5 px は 214 px の線 (+54720) が近い (6.5 px)。 範囲の外なら、200 px の線 (+48000。 7.5 px)
        assert_eq!(
            auto_at_100(&grid, 107.5, -48_000..=54_720),
            Some((54_720, 2.14))
        );
        assert_eq!(
            auto_at_100(&grid, 107.5, -48_000..=54_719),
            Some((48_000, 2.0))
        );
    }

    #[test]
    fn i5_the_spacing_limit_is_24_px() {
        let grid = grid_120();
        let auto = BeatResolution::Auto;
        // 16 分 (0.125 秒) は、192 px/秒で 24 px
        assert_near(&grid, auto, 192.0, 1.125, Some(1.125));
        // 191 px/秒では 24 px に足りず、8 分 (1.0・1.25 秒) になる。 1.125 秒は、どちらからも 23.875 px
        assert_near(&grid, auto, 191.0, 1.125, None);
        assert_near(&grid, auto, 191.0, 1.25, Some(1.25));
        // 4 分 (0.5 秒) は、48 px/秒で 24 px。 47 px/秒では、4 分でも足りない
        assert_near(&grid, auto, 48.0, 1.5, Some(1.5));
        assert_near(&grid, auto, 47.0, 1.5, None);
    }

    #[test]
    fn i5_each_resolution_uses_its_own_lines_and_order() {
        use BeatResolution::{Auto, Eighth, EighthTriplet, Quarter, Sixteenth, SixteenthTriplet};
        let grid = grid_120();
        // 1 秒からの位置。 16 分 1.125、16 分 3 連 1.0833…、8 分 3 連 1.1666…、8 分 1.25、4 分 1.5
        let sixteenth_triplet = 1.0 + 1.0 / 12.0;
        let eighth_triplet = 1.0 + 1.0 / 6.0;

        // 十分に拡大すると、選んだ細かさの線
        for resolution in [Auto, Sixteenth] {
            assert_near(&grid, resolution, 1000.0, 1.125, Some(1.125));
            assert_near(&grid, resolution, 1000.0, sixteenth_triplet, None);
        }
        assert_near(
            &grid,
            SixteenthTriplet,
            1000.0,
            sixteenth_triplet,
            Some(sixteenth_triplet),
        );
        assert_near(&grid, SixteenthTriplet, 1000.0, 1.125, None);
        assert_near(&grid, Eighth, 1000.0, 1.25, Some(1.25));
        assert_near(&grid, Eighth, 1000.0, 1.125, None);
        assert_near(
            &grid,
            EighthTriplet,
            1000.0,
            eighth_triplet,
            Some(eighth_triplet),
        );
        assert_near(&grid, EighthTriplet, 1000.0, 1.125, None);
        assert_near(&grid, Quarter, 1000.0, 1.5, Some(1.5));
        assert_near(&grid, Quarter, 1000.0, 1.25, None);

        // 1 段粗くする。 16 分は 8 分 (100 px/秒)
        for resolution in [Auto, Sixteenth] {
            assert_near(&grid, resolution, 100.0, 1.25, Some(1.25));
            assert_near(&grid, resolution, 100.0, eighth_triplet, None);
        }
        // 16 分 3 連は 8 分 3 連 (200 px/秒)。 8 分でない
        assert_near(
            &grid,
            SixteenthTriplet,
            200.0,
            eighth_triplet,
            Some(eighth_triplet),
        );
        assert_near(&grid, SixteenthTriplet, 200.0, 1.25, None);
        // 8 分は 4 分 (60 px/秒)
        assert_near(&grid, Eighth, 60.0, 1.5, Some(1.5));
        assert_near(&grid, Eighth, 60.0, 1.25, None);
        // 8 分 3 連は 4 分 (100 px/秒)
        assert_near(&grid, EighthTriplet, 100.0, 1.5, Some(1.5));
        assert_near(&grid, EighthTriplet, 100.0, eighth_triplet, None);
        // 4 分より粗くしない (47 px/秒)
        assert_near(&grid, Quarter, 47.0, 1.5, None);

        // 2 段粗くする。 16 分と 16 分 3 連は 4 分
        for resolution in [Auto, Sixteenth] {
            assert_near(&grid, resolution, 60.0, 1.5, Some(1.5));
            assert_near(&grid, resolution, 60.0, 1.25, None);
        }
        assert_near(&grid, SixteenthTriplet, 100.0, 1.5, Some(1.5));
        assert_near(&grid, SixteenthTriplet, 100.0, eighth_triplet, None);
    }

    #[test]
    fn i5_sections_choose_their_resolution_separately() {
        // 120 BPM の区切りと、4 秒からの 60 BPM の区切り。 100 px/秒では、前は 8 分 (25 px)、後ろは 16 分 (25 px)
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(4.0), 60.0, 4.0)]);
        let auto = BeatResolution::Auto;
        assert_near(&grid, auto, 100.0, 1.125, None);
        assert_near(&grid, auto, 100.0, 1.25, Some(1.25));
        assert_near(&grid, auto, 100.0, 4.25, Some(4.25));
        // 後ろの区切りの 8 分 (4.5 秒) も 16 分の線
        assert_near(&grid, auto, 100.0, 4.5, Some(4.5));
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
            let found = snap(&grid, BeatResolution::Quarter, edge, dx, 100.0, WIDE);
            assert_eq!(
                found.map(|found| found.delta),
                Some(delta),
                "補正 {offset}、{dx} px"
            );
        }
    }
}
