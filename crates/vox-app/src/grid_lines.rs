//! 小節と拍の線と小節番号。 格子 (`Grid`) の規則はそのままに、画面で狭いところを間引いて位置を決め、描く。
//!
//! x は表示の左端を 0 とする px。 タイムラインとボーカル編集は横軸が同じなので、同じ列を使う。

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};
use vox_core::{Grid, Seconds};

use crate::time_axis::TimeAxis;

/// 拍の線の色 (`from_white_alpha(18)` と同じ値)。 太さは 1 px。 半透明の白なので、どの背景でも同じ濃さの差になる。
pub const BEAT_LINE_COLOR: Color32 = Color32::from_rgba_premultiplied(18, 18, 18, 18);
/// 小節の頭の線の色 (`from_white_alpha(56)` と同じ値)。 拍より濃い。
pub const BAR_LINE_COLOR: Color32 = Color32::from_rgba_premultiplied(56, 56, 56, 56);

/// 線の太さ (px)。
const LINE_WIDTH: f32 = 1.0;
/// 線どうしの間隔の下限 (px)。
const MIN_LINE_INTERVAL_PX: f64 = 10.0;
/// 小節番号どうしの間隔の下限 (px)。
const MIN_NUMBER_INTERVAL_PX: f64 = 48.0;
/// 番号の間隔の計算の丸めで、ちょうどの間隔が下限を割らないように許す幅 (px)。
const ROUNDING_PX: f64 = 1e-6;
/// 間引きの上限。 2 の累乗が、これを超える区切りは出さない。
const MAX_THINNING: u64 = 1 << 52;

/// 線 1 本。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridLine {
    /// 表示の左端からの px。
    pub x: f64,
    /// 小節の頭の線か。
    pub bar: bool,
}

/// 表示の中の線。 x は 0 以上、表示幅未満。
pub fn visible_grid_lines(grid: &Grid, axis: &TimeAxis) -> Vec<GridLine> {
    let range = axis.x_to_time(0.0)..axis.x_to_time(axis.width_px);
    let mut lines = Vec::new();
    for section in 0..grid.section_count() {
        // 拍を引かない区切りでは、拍の列を作らない (数が範囲の長さに比例する)
        let beats = if grid.beat_seconds(section) * axis.pixels_per_second >= MIN_LINE_INTERVAL_PX {
            grid.section_beats_in(section, range.clone())
        } else if let Some(every) = thinning(grid, section, axis, MIN_LINE_INTERVAL_PX) {
            grid.section_bars_in(section, range.clone(), every)
        } else {
            continue;
        };
        lines.extend(
            beats
                .into_iter()
                .map(|beat| GridLine {
                    x: axis.time_to_x(beat.at),
                    bar: beat.beat == 1,
                })
                .filter(|line| line.x >= 0.0 && line.x < axis.width_px),
        );
    }
    lines
}

/// 表示の中の小節番号の (x, 番号)。 x は番号の付く小節の頭の位置で、表示幅未満。 文字の一部が見えるように、
/// 表示の左の外の番号も返す。
///
/// 番号を省くかどうかは、後ろの区切りに残る番号で決まる。 近い番号の連なりは、区切りを 1 つ進むたびに 48 px
/// 未満ずつ右へ伸びる (区切り 1 つにつき 1 回まで) ので、右は表示の外の 48 px × 区切りの数まで調べる。 区切りの
/// 中の番号は 48 px 以上あくので、調べる番号の数は、表示幅と区切りの数に比例する範囲に収まる。
pub fn visible_bar_numbers(grid: &Grid, axis: &TimeAxis) -> Vec<(f64, u32)> {
    let right_margin_px = MIN_NUMBER_INTERVAL_PX * grid.section_count() as f64;
    let range =
        axis.x_to_time(-MIN_NUMBER_INTERVAL_PX)..axis.x_to_time(axis.width_px + right_margin_px);
    let mut numbers = Vec::new();
    // 後ろの区切りに残した番号のうち、いちばん前の出力時刻の秒
    let mut next_at = f64::INFINITY;
    for section in (0..grid.section_count()).rev() {
        let Some(every) = thinning(grid, section, axis, MIN_NUMBER_INTERVAL_PX) else {
            continue;
        };
        let kept: Vec<(Seconds, u32)> = grid
            .section_bars_in(section, range.clone(), every)
            .into_iter()
            .filter_map(|head| head.bar.map(|bar| (head.at, bar)))
            // 間隔は x の差でなく時刻の差から求める (表示の位置による丸めの違いが、省くかどうかに出ない)
            .filter(|&(at, _)| {
                (next_at - at.0) * axis.pixels_per_second >= MIN_NUMBER_INTERVAL_PX - ROUNDING_PX
            })
            .collect();
        if let Some(&(at, _)) = kept.first() {
            next_at = at.0;
        }
        numbers.extend(
            kept.into_iter()
                .rev()
                .map(|(at, bar)| (axis.time_to_x(at), bar)),
        );
    }
    numbers.reverse();
    numbers.retain(|&(x, _)| x < axis.width_px);
    numbers
}

/// 区切り `section` の小節の頭を、間隔が `min_px` 以上になるように何小節おきにするか。 1 から倍にしていく。
/// 2^52 を超えるなら `None` (その区切りは出さない)。
fn thinning(grid: &Grid, section: usize, axis: &TimeAxis, min_px: f64) -> Option<u64> {
    let bar_px = grid.bar_seconds(section) * axis.pixels_per_second;
    let mut every = 1_u64;
    while bar_px * (every as f64) < min_px {
        if every >= MAX_THINNING {
            return None;
        }
        every *= 2;
    }
    Some(every)
}

/// `area` の左端を x = 0 として、上端から下端まで線を引く。
pub fn paint_lines(painter: &Painter, area: Rect, lines: &[GridLine]) {
    painter.extend(lines.iter().map(|line| {
        let x = area.left() + line.x as f32;
        let color = if line.bar {
            BAR_LINE_COLOR
        } else {
            BEAT_LINE_COLOR
        };
        Shape::line_segment(
            [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
            Stroke::new(LINE_WIDTH, color),
        )
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_core::{TempoSection, TempoSections, TimeSignature};

    fn section(start: Option<f64>, bpm: f64, bar_start: f64) -> TempoSection {
        TempoSection {
            start: start.map(Seconds),
            bpm,
            bar_start: Seconds(bar_start),
            on_detected_beats: false,
        }
    }

    fn grid_with(list: &[TempoSection], origin: f64, time_signature: TimeSignature) -> Grid {
        let sections = TempoSections::new(list.to_vec()).expect("区切りの条件を満たす");
        Grid::new(&sections, Seconds(origin), time_signature)
    }

    /// 起点 0 秒、4/4 の格子。
    fn grid(list: &[TempoSection]) -> Grid {
        grid_with(list, 0.0, TimeSignature::FourFour)
    }

    fn axis(start_sec: f64, pixels_per_second: f64, width_px: f64) -> TimeAxis {
        TimeAxis {
            start_sec: Seconds(start_sec),
            pixels_per_second,
            width_px,
        }
    }

    /// (x, 小節の頭か) の列が `expected` と同じか。 x は 1e-6 px の誤差を許す。
    #[track_caller]
    fn assert_lines(actual: &[GridLine], expected: &[(f64, bool)]) {
        let listed: Vec<(f64, bool)> = actual.iter().map(|line| (line.x, line.bar)).collect();
        let same = listed.len() == expected.len()
            && listed
                .iter()
                .zip(expected)
                .all(|(a, e)| (a.0 - e.0).abs() < 1e-6 && a.1 == e.1);
        assert!(same, "actual   {listed:?}\nexpected {expected:?}");
    }

    #[track_caller]
    fn assert_numbers(actual: &[(f64, u32)], expected: &[(f64, u32)]) {
        let same = actual.len() == expected.len()
            && actual
                .iter()
                .zip(expected)
                .all(|(a, e)| (a.0 - e.0).abs() < 1e-6 && a.1 == e.1);
        assert!(same, "actual   {actual:?}\nexpected {expected:?}");
    }

    /// 小節の頭だけの線の列。
    fn bars(xs: &[f64]) -> Vec<(f64, bool)> {
        xs.iter().map(|&x| (x, true)).collect()
    }

    // ---- B5: 線の間引き (120 BPM 4/4 は、拍が 0.5 秒、小節が 2 秒) ----

    #[test]
    fn b5_beats_are_drawn_while_the_beat_is_10_px_or_more() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        // 拍 10 px ちょうど。 右端の 100 px は含まない
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 20.0, 100.0)),
            &[
                (0.0, true),
                (10.0, false),
                (20.0, false),
                (30.0, false),
                (40.0, true),
                (50.0, false),
                (60.0, false),
                (70.0, false),
                (80.0, true),
                (90.0, false),
            ],
        );
        // 拍が 10 px をわずかに下回る: 小節の頭だけ
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 19.9, 100.0)),
            &bars(&[0.0, 39.8, 79.6]),
        );
    }

    #[test]
    fn b5_bar_heads_are_thinned_by_powers_of_two_below_10_px() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        // 小節 10 px ちょうど: すべての小節の頭
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 5.0, 35.0)),
            &bars(&[0.0, 10.0, 20.0, 30.0]),
        );
        // 小節 9.8 px: 小節 1・3・5・7
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 4.9, 65.0)),
            &bars(&[0.0, 19.6, 39.2, 58.8]),
        );
        // 小節 1 px: 16 小節おき (8 小節では 8 px)
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 0.5, 40.0)),
            &bars(&[0.0, 16.0, 32.0]),
        );
    }

    #[test]
    fn b5_unnumbered_bar_heads_are_thinned_counting_back_from_bar_1() {
        // 起点 10 秒、小節の頭は起点の 1 秒後: 小節 1 は 11 秒。 番号のない頭は 9・7・5・3・1 秒で、
        // 2 小節おきでは 7・3 秒
        let grid = grid_with(&[section(None, 120.0, 1.0)], 10.0, TimeSignature::FourFour);
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 4.9, 100.0)),
            &bars(&[14.7, 34.3, 53.9, 73.5, 93.1]),
        );
    }

    #[test]
    fn b5_each_section_is_thinned_by_its_own_tempo() {
        // 12 px/秒: 120 BPM の区切りは拍 6 px (小節 24 px)、60 BPM の区切りは拍 12 px
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(10.0), 60.0, 10.0)]);
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 12.0, 180.0)),
            &[
                (0.0, true),
                (24.0, true),
                (48.0, true),
                (72.0, true),
                (96.0, true),
                (120.0, true),
                (132.0, false),
                (144.0, false),
                (156.0, false),
                (168.0, true),
            ],
        );
    }

    #[test]
    fn b5_lines_left_of_the_view_are_not_listed() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.25, 100.0, 120.0)),
            &[(25.0, false), (75.0, false)],
        );
    }

    // ---- B7: 小節番号の間引き ----

    #[test]
    fn b7_numbers_are_thinned_below_48_px() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        // 小節 48 px ちょうど: すべての番号。 右端より右の番号は出さない
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 24.0, 200.0)),
            &[(0.0, 1), (48.0, 2), (96.0, 3), (144.0, 4), (192.0, 5)],
        );
        // 小節 47.8 px: 1・3・5
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 23.9, 200.0)),
            &[(0.0, 1), (95.6, 3), (191.2, 5)],
        );
    }

    #[test]
    fn b7_numbers_start_48_px_left_of_the_view() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        // 番号の左端が表示の左の外にあっても、文字の一部は見える
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(2.0, 24.0, 60.0)),
            &[(-48.0, 1), (0.0, 2), (48.0, 3)],
        );
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(2.1, 24.0, 60.0)),
            &[(-2.4, 2), (45.6, 3)],
        );
    }

    #[test]
    fn b7_numbers_48_px_apart_at_a_section_boundary_are_both_kept() {
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(10.0), 120.0, 10.0)]);
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 24.0, 260.0)),
            &[
                (0.0, 1),
                (48.0, 2),
                (96.0, 3),
                (144.0, 4),
                (192.0, 5),
                (240.0, 6),
            ],
        );
    }

    #[test]
    fn b7_the_earlier_number_is_omitted_when_closer_than_48_px() {
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(9.99), 120.0, 9.99)]);
        // 8 秒 (192 px) と 9.99 秒 (239.76 px) は 47.76 px
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 24.0, 260.0)),
            &[(0.0, 1), (48.0, 2), (96.0, 3), (144.0, 4), (239.76, 6)],
        );
        // 後ろの区切りの番号が表示の右の外にあっても、同じように省く
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 24.0, 230.0)),
            &[(0.0, 1), (48.0, 2), (96.0, 3), (144.0, 4)],
        );
    }

    #[test]
    fn b7_an_omitted_number_does_not_hide_the_one_before_it() {
        // 2 つ目の区切り (9.5〜10 秒) の番号は、3 つ目の区切りの番号まで 12 px なので省く。 その前の 8 秒の番号は、
        // 残った 10 秒の番号まで 48 px あるので残る
        let grid = grid(&[
            section(None, 120.0, 0.0),
            section(Some(9.5), 120.0, 9.5),
            section(Some(10.0), 120.0, 10.0),
        ]);
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 24.0, 260.0)),
            &[
                (0.0, 1),
                (48.0, 2),
                (96.0, 3),
                (144.0, 4),
                (192.0, 5),
                (240.0, 7),
            ],
        );
    }

    #[test]
    fn b7_a_chain_of_close_numbers_is_followed_beyond_48_px_right_of_the_view() {
        // 番号は 95・140・180 px。 2 つ目は 3 つ目に 40 px で近いので省き、1 つ目は残った 180 px まで 48 px 以上ある
        let grid = grid(&[
            section(None, 120.0, 0.95),
            section(Some(1.4), 120.0, 1.4),
            section(Some(1.8), 120.0, 1.8),
        ]);
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 100.0, 100.0)),
            &[(95.0, 1)],
        );
    }

    #[test]
    fn b7_rounding_of_the_times_does_not_omit_a_number_48_px_apart() {
        // 起点 6.01 秒では、境をはさむ 2 つの番号の間隔が、計算の上で 47.99999999999996 px になる
        let grid = grid_with(
            &[section(None, 120.0, 0.0), section(Some(10.0), 120.0, 10.0)],
            6.01,
            TimeSignature::FourFour,
        );
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 24.0, 400.0)),
            &[
                (144.24, 1),
                (192.24, 2),
                (240.24, 3),
                (288.24, 4),
                (336.24, 5),
                (384.24, 6),
            ],
        );
    }

    #[test]
    fn b7_each_section_thins_its_numbers_by_its_own_bar_width() {
        // 12 px/秒: 前の区切りは小節 24 px (2 小節おき)、後の区切りは 48 px (すべて)。 境の手前の 5 (96 px) は、
        // 6 (120 px) に近すぎるので省く
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(10.0), 60.0, 10.0)]);
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 12.0, 240.0)),
            &[(0.0, 1), (48.0, 3), (120.0, 6), (168.0, 7), (216.0, 8)],
        );
    }

    // ---- 極端な値 ----

    #[test]
    fn extreme_bpm_gives_lines_and_numbers_proportional_to_the_width() {
        // 1e300 は、4 分音符が下限の 1 ms になる: 小節 0.4 px なので、線は 32 小節おき (12.8 px)、番号は 128 小節おき
        let fast = grid(&[section(None, 1e300, 0.0)]);
        let view = axis(0.0, 100.0, 1000.0);
        let lines = visible_grid_lines(&fast, &view);
        assert_eq!(lines.len(), 79);
        assert_lines(&lines[..2], &bars(&[0.0, 12.8]));
        let numbers = visible_bar_numbers(&fast, &view);
        assert_eq!(numbers.len(), 20);
        assert_numbers(&numbers[..2], &[(0.0, 1), (51.2, 129)]);
        // 最小の正の数は、拍の長さが上限になる
        let slow = grid(&[section(None, f64::MIN_POSITIVE, 0.0)]);
        assert_lines(&visible_grid_lines(&slow, &view), &[(0.0, true)]);
        assert_numbers(&visible_bar_numbers(&slow, &view), &[(0.0, 1)]);
    }

    #[test]
    fn a_ten_minute_song_stays_within_the_width_at_both_zoom_limits() {
        let grid = grid_with(&[section(None, 400.0, 0.0)], 0.0, TimeSignature::SixEight);
        // 0.5 px/秒: 小節 0.225 px なので 64 小節おき (14.4 px)
        let far = visible_grid_lines(&grid, &axis(0.0, 0.5, 3840.0));
        assert_eq!(far.len(), 267);
        // 65536 px/秒: 拍が表示幅より広い
        let near = axis(0.0, 65536.0, 3840.0);
        assert_lines(&visible_grid_lines(&grid, &near), &[(0.0, true)]);
        for start in [0.0, 300.0, 599.9] {
            for pixels_per_second in [0.5, 65536.0] {
                let view = axis(start, pixels_per_second, 3840.0);
                let lines = visible_grid_lines(&grid, &view);
                assert!(
                    lines.len() <= 385,
                    "{start} {pixels_per_second}: {}",
                    lines.len()
                );
                let numbers = visible_bar_numbers(&grid, &view);
                assert!(
                    numbers.len() <= 82,
                    "{start} {pixels_per_second}: {}",
                    numbers.len()
                );
            }
        }
    }

    #[test]
    fn a_section_needing_more_than_2_to_52_bars_has_no_lines_or_numbers() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        // 小節 2 秒 × 5 ÷ 2^52 px/秒: 2^52 小節おきで 10 px ちょうど
        let two_to_52 = 4_503_599_627_370_496.0;
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 5.0 / two_to_52, 25.0)),
            &bars(&[0.0, 10.0, 20.0]),
        );
        assert_lines(
            &visible_grid_lines(&grid, &axis(0.0, 4.9 / two_to_52, 25.0)),
            &[],
        );
        // 番号は 48 px
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 24.0 / two_to_52, 40.0)),
            &[(0.0, 1)],
        );
        assert_numbers(
            &visible_bar_numbers(&grid, &axis(0.0, 23.9 / two_to_52, 40.0)),
            &[],
        );
    }
}
