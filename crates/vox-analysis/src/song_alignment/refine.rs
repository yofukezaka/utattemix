//! 発音の強さの曲線を重ねて、原曲とカラオケの時刻の組を細かく直す。

use std::ops::Range;

use crate::OnsetEnvelope;
use crate::alignment::{smooth, value_at};
use crate::stats::median;

use super::ROUNDING;
use super::tuning::{
    REFINE_COARSE_LAG_SECONDS, REFINE_CORRELATION_MIN, REFINE_FINE_LAG_SECONDS,
    REFINE_HALF_WINDOW_SECONDS, REFINE_LINE_TOLERANCE_SECONDS, REFINE_NEIGHBOR_POINTS,
    REFINE_POINT_STEP_SECONDS, REFINE_SIDE_POINTS, REFINE_SMOOTHING_FRAMES, TIME_POINT_MIN,
};

/// 原曲の時刻と、それに当たるカラオケの時刻 (秒)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MatchedPoint {
    pub(crate) song: f64,
    pub(crate) karaoke: f64,
}

/// 原曲の `span_seconds` の中に点を置き、点ごとのカラオケの時刻を、発音の強さを重ねて求める。
///
/// `predict` は、原曲の秒に当たるカラオケの秒の見込み。 1 回目は見込みに沿って広く探し、2 回目は
/// 1 回目の答えから引き直した線 (`neighbor_lines`) に沿って、点ごとに狭く合わせ直し、相関が最も
/// 高い答えを採る。 その点の 1 回目の答えは、残る点が `TIME_POINT_MIN` に満たずにやり直すときだけ、
/// 線に加える。 いつも加えると、誤った 1 回目の答えが残り、テンポが同じ曲が「テンポが違う」になる
/// ことがある。 線を 1 本も引けないのは点が 2 以下のときで、そのときもやり直しになる。 合わない点は
/// 返さないので、点の数は置いた数より少ないことがある。 返す点は `song` も `karaoke` も増える。
pub(crate) fn refine_points(
    song: &OnsetEnvelope,
    karaoke: &OnsetEnvelope,
    span_seconds: Range<f64>,
    predict: &dyn Fn(f64) -> f64,
) -> Vec<MatchedPoint> {
    let times = point_times(span_seconds);
    let (song, karaoke) = (Curve::of(song), Curve::of(karaoke));

    let reach = lag_steps(REFINE_COARSE_LAG_SECONDS);
    let columns: Vec<Vec<f64>> = times
        .iter()
        .map(|&time| correlations(&song, &karaoke, time, predict, reach))
        .collect();
    let first: Vec<MatchedPoint> = times
        .iter()
        .enumerate()
        .map(|(index, &time)| {
            let (_, position) = peak_of(&average_neighbors(&columns, index));
            MatchedPoint {
                song: time,
                karaoke: predict(time) + lag_seconds(position, reach),
            }
        })
        .collect();

    let reach = lag_steps(REFINE_FINE_LAG_SECONDS);
    // `with_own` は、線に加えて、点の 1 回目の答えに沿っても合わせ直す
    let second_pass = |with_own: bool| {
        let second: Vec<MatchedPoint> = first
            .iter()
            .enumerate()
            .filter_map(|(index, point)| {
                // 予測に沿って合わせた (相関、カラオケの秒)。 使える山がなければ `None`
                let matched = |predicted: &dyn Fn(f64) -> f64| {
                    let column = correlations(&song, &karaoke, point.song, predicted, reach);
                    let lag = accepted_lag(&column, reach)?;
                    Some((column[peak_of(&column).0], predicted(point.song) + lag))
                };
                // 自分の 1 回目のずれだけ動かした見込み
                let offset = point.karaoke - predict(point.song);
                let own = with_own
                    .then(|| matched(&|seconds| predict(seconds) + offset))
                    .flatten();
                let best = neighbor_lines(&first, index)
                    .iter()
                    .filter_map(|line| matched(&|seconds| line.at(seconds)))
                    .chain(own)
                    // 相関が同じなら、先の見込み (線が先)
                    .reduce(|best, next| if next.0 > best.0 { next } else { best });
                best.map(|(_, karaoke)| MatchedPoint {
                    song: point.song,
                    karaoke,
                })
            })
            .collect();
        keep_increasing(drop_outliers(&second))
    };
    let points = second_pass(false);
    // 端の誤った点に線が引かれて、正しい 1 回目の答えを失うと、点が足りなくなる
    if points.len() < TIME_POINT_MIN {
        second_pass(true)
    } else {
        points
    }
}

/// 点を置く原曲の時刻。 範囲の始まり + 4 秒から 5 秒おきに置き、最後に終わり − 4 秒を置く。
fn point_times(span_seconds: Range<f64>) -> Vec<f64> {
    let first = span_seconds.start + REFINE_HALF_WINDOW_SECONDS;
    let last = span_seconds.end - REFINE_HALF_WINDOW_SECONDS;
    if last < first - ROUNDING {
        return Vec::new();
    }
    let mut times: Vec<f64> = (0..)
        .map(|index| first + f64::from(index) * REFINE_POINT_STEP_SECONDS)
        .take_while(|&time| time < last - ROUNDING)
        .collect();
    times.push(last);
    times
}

/// ならした発音の強さの平方根。
struct Curve {
    values: Vec<f64>,
    /// 最初のフレームの時刻 (秒)。
    start: f64,
}

impl Curve {
    fn of(envelope: &OnsetEnvelope) -> Curve {
        let roots: Vec<f64> = envelope.values().iter().map(|value| value.sqrt()).collect();
        Curve {
            values: smooth(&roots, REFINE_SMOOTHING_FRAMES),
            start: envelope.time_of(0).0,
        }
    }

    /// 時刻 `seconds` の、フレームの位置 (小数)。
    fn position(&self, seconds: f64) -> f64 {
        (seconds - self.start) / OnsetEnvelope::FRAME_SECONDS
    }
}

/// `seconds` 秒の幅に入る、ずれのフレーム数。
fn lag_steps(seconds: f64) -> usize {
    (seconds / OnsetEnvelope::FRAME_SECONDS + ROUNDING) as usize
}

/// 片側 `reach` フレームの列の位置 `position` が表す、ずれの秒。
fn lag_seconds(position: f64, reach: usize) -> f64 {
    (position - reach as f64) * OnsetEnvelope::FRAME_SECONDS
}

/// 原曲の `time` の前後の曲線と、`predict` で移したカラオケの曲線の相関を、ずれ `-reach..=reach`
/// フレームの順に返す。 曲線の外は 0。
fn correlations(
    song: &Curve,
    karaoke: &Curve,
    time: f64,
    predict: &dyn Fn(f64) -> f64,
    reach: usize,
) -> Vec<f64> {
    let first = song.position(time - REFINE_HALF_WINDOW_SECONDS).round();
    let count = lag_steps(2.0 * REFINE_HALF_WINDOW_SECONDS) + 1;
    let (own, bases): (Vec<f64>, Vec<f64>) = (0..count)
        .map(|index| {
            let frame = first + index as f64;
            let seconds = song.start + frame * OnsetEnvelope::FRAME_SECONDS;
            (
                value_at(&song.values, frame),
                karaoke.position(predict(seconds)),
            )
        })
        .unzip();
    let own = centered(&own);
    let reach = reach as isize;
    (-reach..=reach)
        .map(|lag| {
            let other: Vec<f64> = bases
                .iter()
                .map(|base| value_at(&karaoke.values, base + lag as f64))
                .collect();
            correlation(&own, &centered(&other))
        })
        .collect()
}

/// 平均を引いた列。 一定の列は、丸めの誤差が残らず、すべて 0 になる。
fn centered(values: &[f64]) -> Vec<f64> {
    let origin = values.first().copied().unwrap_or(0.0);
    let sum: f64 = values.iter().map(|value| value - origin).sum();
    let mean = origin + sum / values.len() as f64;
    values.iter().map(|value| value - mean).collect()
}

/// 平均を引いた列どうしの正規化相関。 どちらかに変化がなければ 0。
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let norm = (dot(a, a) * dot(b, b)).sqrt();
    if norm > 0.0 { dot(a, b) / norm } else { 0.0 }
}

/// 点 `index` と、その前後の点の番号の範囲。
fn neighborhood(index: usize, len: usize) -> Range<usize> {
    index.saturating_sub(REFINE_NEIGHBOR_POINTS)..(index + REFINE_NEIGHBOR_POINTS + 1).min(len)
}

/// 点 `index` と前後の点の相関の列の平均。
fn average_neighbors(columns: &[Vec<f64>], index: usize) -> Vec<f64> {
    let near = &columns[neighborhood(index, columns.len())];
    (0..columns[index].len())
        .map(|lag| near.iter().map(|column| column[lag]).sum::<f64>() / near.len() as f64)
        .collect()
}

/// 列の一番高い値の添字 (同じなら先) と、両隣との放物線で補った位置。
fn peak_of(column: &[f64]) -> (usize, f64) {
    let index =
        (1..column.len()).fold(0, |best, i| if column[i] > column[best] { i } else { best });
    let around = index
        .checked_sub(1)
        .and_then(|before| column.get(before..index + 2));
    let shift = match around {
        Some(&[a, b, c]) if a - 2.0 * b + c < 0.0 => 0.5 * (a - c) / (a - 2.0 * b + c),
        _ => 0.0,
    };
    (index, index as f64 + shift)
}

/// 列の山が使えれば、そのずれの秒。 相関が下限に満たない山と、探した幅の端の山は使わない。
fn accepted_lag(column: &[f64], reach: usize) -> Option<f64> {
    let (index, position) = peak_of(column);
    let inside = index > 0 && index + 1 < column.len();
    (inside && column[index] >= REFINE_CORRELATION_MIN).then(|| lag_seconds(position, reach))
}

/// 原曲の秒からカラオケの秒への直線。
#[derive(Debug, Clone, Copy)]
struct Line {
    slope: f64,
    intercept: f64,
}

impl Line {
    fn at(self, song: f64) -> f64 {
        self.slope * song + self.intercept
    }
}

/// 点 `index` の近くの点から引いた線。 前後の点 (自分を除く)、前の近い点だけ、後ろの近い点だけの順に、
/// 引けるものを返す。 片側だけの線があるので、速さの比が変わる所でも、片側の線は正しい点に沿う。
fn neighbor_lines(points: &[MatchedPoint], index: usize) -> Vec<Line> {
    let near = neighborhood(index, points.len());
    let before = &points[near.start..index];
    let after = &points[index + 1..near.end];
    let nearest_before = &before[before.len().saturating_sub(REFINE_SIDE_POINTS)..];
    let nearest_after = &after[..after.len().min(REFINE_SIDE_POINTS)];
    [
        line_through(&[before, after].concat(), 2),
        line_through(nearest_before, REFINE_SIDE_POINTS),
        line_through(nearest_after, REFINE_SIDE_POINTS),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// 点の列に沿う線。 傾きは 2 点ごとの傾きの中央値、切片はその傾きでの切片の中央値。 点が `min`
/// (2 以上) に満たなければ `None`。
fn line_through(points: &[MatchedPoint], min: usize) -> Option<Line> {
    if points.len() < min {
        return None;
    }
    let slopes: Vec<f64> = points
        .iter()
        .enumerate()
        .flat_map(|(i, a)| {
            points[i + 1..]
                .iter()
                .map(move |b| (b.karaoke - a.karaoke) / (b.song - a.song))
        })
        .collect();
    let slope = median(&slopes);
    let intercepts: Vec<f64> = points
        .iter()
        .map(|point| point.karaoke - slope * point.song)
        .collect();
    Some(Line {
        slope,
        intercept: median(&intercepts),
    })
}

/// 近くの点のどの線からも大きく外れる点を除く。 線は、除く前の点から引く。 線を引けない点は残す。
fn drop_outliers(points: &[MatchedPoint]) -> Vec<MatchedPoint> {
    points
        .iter()
        .enumerate()
        .filter(|&(index, point)| {
            let lines = neighbor_lines(points, index);
            lines.is_empty()
                || lines.iter().any(|line| {
                    (point.karaoke - line.at(point.song)).abs()
                        <= REFINE_LINE_TOLERANCE_SECONDS + ROUNDING
                })
        })
        .map(|(_, point)| *point)
        .collect()
}

/// 前に残した点よりカラオケの時刻が進まない点を除く。
fn keep_increasing(mut points: Vec<MatchedPoint>) -> Vec<MatchedPoint> {
    let mut last = f64::NEG_INFINITY;
    points.retain(|point| {
        let increases = point.karaoke > last;
        if increases {
            last = point.karaoke;
        }
        increases
    });
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onset_envelope::envelope_of;
    use crate::progress::test_support::NoProgress;

    const RATE: f64 = 12_000.0;

    /// `seconds` 秒の中の、間隔が 0.2〜0.7 秒の乱数のクリックの時刻。
    fn click_times(seed: u64, seconds: f64) -> Vec<f64> {
        let mut times = Vec::new();
        let mut time = 0.1;
        for random in vox_testkit::noise(seed, 1.0, 1000) {
            if time >= seconds {
                break;
            }
            times.push(time);
            time += 0.45 + 0.25 * f64::from(random);
        }
        times
    }

    /// 時刻 `times` に 10 ms の雑音を置いた、`seconds` 秒の音の発音の強さ。
    fn clicks(times: &[f64], seconds: f64) -> OnsetEnvelope {
        let mut pcm = vec![0.0_f32; (seconds * RATE) as usize];
        let burst = vox_testkit::noise(99, 0.5, 120);
        for time in times {
            let start = (time * RATE).round() as usize;
            for (offset, value) in burst.iter().enumerate() {
                if let Some(slot) = pcm.get_mut(start + offset) {
                    *slot = *value;
                }
            }
        }
        envelope_of(&pcm, &NoProgress).expect("キャンセルしない")
    }

    fn moved(times: &[f64], ratio: f64, offset: f64) -> Vec<f64> {
        times.iter().map(|time| ratio * time + offset).collect()
    }

    fn songs(points: &[MatchedPoint]) -> Vec<f64> {
        points.iter().map(|point| point.song).collect()
    }

    /// どの点のカラオケの時刻も `ratio × 原曲の時刻 + offset` から `tolerance` 以内。
    fn assert_on_line(points: &[MatchedPoint], ratio: f64, offset: f64, tolerance: f64) {
        for point in points {
            let error = point.karaoke - (ratio * point.song + offset);
            assert!(error.abs() <= tolerance, "{point:?}: {error}");
        }
    }

    /// 0〜60 秒の範囲に置く点の時刻。
    const POINTS: [f64; 12] = [
        4.0, 9.0, 14.0, 19.0, 24.0, 29.0, 34.0, 39.0, 44.0, 49.0, 54.0, 56.0,
    ];

    #[test]
    fn a_shifted_copy_is_found_within_3ms_from_a_prediction_off_by_120ms() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        let karaoke = clicks(&moved(&times, 1.0, 1.234), 62.0);
        for wrong in [0.12, -0.12] {
            let found = refine_points(&song, &karaoke, 0.0..60.0, &|s| s + 1.234 + wrong);
            assert_eq!(songs(&found), POINTS, "予測の誤り {wrong}");
            assert_on_line(&found, 1.0, 1.234, 0.003);
        }
    }

    #[test]
    fn a_copy_with_another_tempo_is_found_within_5ms() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        let karaoke = clicks(&moved(&times, 1.1, 1.234), 69.0);
        let found = refine_points(&song, &karaoke, 0.0..60.0, &|s| 1.1 * s + 1.354);
        assert_eq!(songs(&found), POINTS);
        assert_on_line(&found, 1.1, 1.234, 0.005);
    }

    #[test]
    fn a_prediction_with_a_wrong_slope_is_redrawn_from_the_first_answers() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        let karaoke = clicks(&moved(&times, 1.0, 1.234), 62.0);
        // 見込みの傾きが 0.6% 大きく、誤りは点ごとに −0.156〜+0.156 秒
        let found = refine_points(&song, &karaoke, 0.0..60.0, &|s| 1.006 * s + 1.054);
        assert_eq!(songs(&found), POINTS);
        assert_on_line(&found, 1.0, 1.234, 0.003);
    }

    #[test]
    fn a_right_first_answer_is_kept_when_the_lines_are_pulled_by_wrong_ends() {
        let times = click_times(1, 40.0);
        let song = clicks(&times, 40.0);
        let karaoke = clicks(&moved(&times, 1.0, 1.234), 42.0);
        // 見込みは中ほどが正しく、端が 0.18〜0.63 秒ずれる。 端の 1 回目の答えは見込みのままになり、
        // そこから引く線は、中ほどの点でも 60 ms を超えて外れる
        let errors = [
            (4.0, 0.63),
            (9.0, 0.18),
            (14.0, 0.0),
            (24.0, 0.0),
            (29.0, -0.36),
            (31.0, -0.6),
        ];
        let predict = |seconds: f64| {
            let error = errors
                .windows(2)
                .find(|pair| seconds <= pair[1].0)
                .map_or(-0.6, |pair| {
                    let ((from, a), (to, b)) = (pair[0], pair[1]);
                    a + (b - a) * ((seconds - from) / (to - from)).max(0.0)
                });
            seconds + 1.234 + error
        };
        let found = refine_points(&song, &karaoke, 0.0..35.0, &predict);
        let kept = songs(&found);
        for expected in [14.0, 19.0, 24.0] {
            assert!(kept.contains(&expected), "{expected}: {found:?}");
        }
        assert_on_line(&found, 1.0, 1.234, 0.003);
    }

    #[test]
    fn extra_clicks_on_one_side_do_not_move_the_points() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        let mut both = moved(&times, 1.0, 1.234);
        let extra = click_times(2, 60.0);
        both.extend(extra.iter().take(times.len() / 2).map(|time| time * 2.0));
        let karaoke = clicks(&both, 62.0);
        let found = refine_points(&song, &karaoke, 0.0..60.0, &|s| s + 1.354);
        assert_eq!(songs(&found), POINTS);
        assert_on_line(&found, 1.0, 1.234, 0.005);
    }

    #[test]
    fn silence_on_either_side_gives_no_points() {
        let times = click_times(1, 60.0);
        let sound = clicks(&times, 60.0);
        let silence = clicks(&[], 60.0);
        assert_eq!(refine_points(&sound, &silence, 0.0..60.0, &|s| s), []);
        assert_eq!(refine_points(&silence, &sound, 0.0..60.0, &|s| s), []);
        // 同じ音どうしなら点が出る (上の 2 つが、常に空を返すためではない)
        let found = refine_points(&sound, &sound, 0.0..60.0, &|s| s);
        assert_eq!(songs(&found), POINTS);
    }

    #[test]
    fn points_in_an_unrelated_stretch_are_not_returned() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        // カラオケの、原曲の 25〜35 秒に当たる所だけを、無関係のクリックにする
        let stretch = 26.234..36.234;
        let mut other: Vec<f64> = moved(&times, 1.0, 1.234)
            .into_iter()
            .filter(|time| !stretch.contains(time))
            .collect();
        other.extend(
            click_times(3, 60.0)
                .into_iter()
                .filter(|time| stretch.contains(time)),
        );
        let karaoke = clicks(&other, 62.0);
        let found = refine_points(&song, &karaoke, 0.0..60.0, &|s| s + 1.354);
        let kept = songs(&found);
        // 前後 4 秒がすべて無関係な点
        assert!(!kept.contains(&29.0), "{kept:?}");
        // 前後 4 秒が無関係な所にかからない点
        for expected in [4.0, 9.0, 14.0, 19.0, 39.0, 44.0, 49.0, 54.0, 56.0] {
            assert!(kept.contains(&expected), "{expected}: {kept:?}");
        }
        assert_on_line(&found, 1.0, 1.234, 0.005);
    }

    #[test]
    fn points_are_placed_every_5_seconds_and_4_seconds_before_the_end() {
        assert_eq!(point_times(0.0..60.0), POINTS);
        // 終わり − 4 秒がすでにあれば足さない
        assert_eq!(point_times(0.0..13.0), [4.0, 9.0]);
        assert_eq!(point_times(10.0..25.0), [14.0, 19.0, 21.0]);
        // 8 秒ちょうどは 1 点、満たなければ空
        assert_eq!(point_times(10.0..18.0), [14.0]);
        assert_eq!(point_times(10.0..17.9), []);
        assert_eq!(point_times(0.0..0.0), []);
    }

    #[test]
    fn a_column_is_averaged_over_up_to_4_points_on_each_side() {
        let columns: Vec<Vec<f64>> = (0..11).map(|i| vec![f64::from(i), 1.0]).collect();
        // 端は、ある点だけで平均する: 0〜4、1〜9、6〜10
        assert_eq!(average_neighbors(&columns, 0), [2.0, 1.0]);
        assert_eq!(average_neighbors(&columns, 5), [5.0, 1.0]);
        assert_eq!(average_neighbors(&columns, 10), [8.0, 1.0]);
    }

    #[test]
    fn a_peak_is_refined_with_a_parabola() {
        // 放物線 1 − (x − 1.25)² の値
        let (index, position) = peak_of(&[-0.5625, 0.9375, 0.4375]);
        assert_eq!(index, 1);
        assert!((position - 1.25).abs() < 1e-12, "{position}");
        // 端の山は補わない。 同じ高さなら先のもの
        assert_eq!(peak_of(&[0.5, 0.5, 0.1]), (0, 0.0));
        assert_eq!(peak_of(&[0.1, 0.2, 0.3]), (2, 2.0));
    }

    #[test]
    fn a_weak_peak_or_a_peak_at_the_edge_is_not_accepted() {
        // 前後 2 フレーム (8 ms) の列の、中央から 1 フレーム先の山は +4 ms
        let lag = accepted_lag(&[0.0, 0.0, 0.1, 0.2, 0.1], 2);
        assert!(
            lag.is_some_and(|lag| (lag - 0.004).abs() < 1e-12),
            "0.2 ちょうどは使う: {lag:?}"
        );
        assert_eq!(accepted_lag(&[0.0, 0.0, 0.1, 0.1999, 0.1], 2), None);
        assert_eq!(accepted_lag(&[0.9, 0.5, 0.1, 0.0, 0.0], 2), None);
        assert_eq!(accepted_lag(&[0.0, 0.0, 0.1, 0.5, 0.9], 2), None);
    }

    #[test]
    fn a_point_more_than_20ms_off_the_line_of_its_neighbors_is_dropped() {
        let line = |off: f64| -> Vec<MatchedPoint> {
            (0..11)
                .map(|i| {
                    let song = 5.0 * f64::from(i);
                    let karaoke = 1.1 * song + 2.0 + if i == 5 { off } else { 0.0 };
                    MatchedPoint { song, karaoke }
                })
                .collect()
        };
        assert_eq!(drop_outliers(&line(0.0199)).len(), 11);
        assert_eq!(drop_outliers(&line(-0.02)).len(), 11);
        // 大きく外れた点があっても、線は引かれず、ほかの点は残る
        for off in [0.0201, -0.0201, 5.0] {
            let kept = songs(&drop_outliers(&line(off)));
            assert_eq!(
                kept,
                [0.0, 5.0, 10.0, 15.0, 20.0, 30.0, 35.0, 40.0, 45.0, 50.0]
            );
        }
        // 線を引けない (ほかの点が 1 つ以下の) ときは残す
        assert_eq!(drop_outliers(&line(1.0)[4..6]).len(), 2);
    }

    /// 原曲の時刻 `t` に当たるカラオケの時刻が `warp(t)` の 120 秒の組を、正しい見込みで合わせ、
    /// どの点も `tolerance` 以内で、点の間が 15 秒を超えないことを確かめる。
    fn assert_follows(warp: &dyn Fn(f64) -> f64, tolerance: f64) {
        let times = click_times(1, 120.0);
        let song = clicks(&times, 120.0);
        let moved: Vec<f64> = times.iter().map(|&time| warp(time)).collect();
        let karaoke = clicks(&moved, warp(120.0) + 2.0);
        let found = refine_points(&song, &karaoke, 0.0..120.0, warp);
        let worst = found
            .iter()
            .map(|point| (point.karaoke - warp(point.song)).abs())
            .fold(0.0, f64::max);
        assert!(worst <= tolerance, "誤差 {worst}: {found:?}");
        // 範囲の端 (最初の点の 4 秒と、最後の点の 116 秒) からの間も数える
        let mut ends = vec![4.0];
        ends.extend(songs(&found));
        ends.push(116.0);
        let gap = ends
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0, f64::max);
        assert!(gap <= 15.0, "点の間 {gap}: {:?}", songs(&found));
    }

    /// 60 秒から速さの比が 1.0 から `ratio` に変わる。
    fn turning(ratio: f64) -> impl Fn(f64) -> f64 {
        move |time| 1.234 + time.min(60.0) + ratio * (time - 60.0).max(0.0)
    }

    #[test]
    fn a_turn_to_a_slightly_faster_tempo_is_followed() {
        assert_follows(&turning(1.02), 0.01);
    }

    #[test]
    fn a_turn_to_a_much_faster_tempo_is_followed() {
        assert_follows(&turning(1.1), 0.01);
    }

    #[test]
    fn a_tempo_that_drifts_by_5_percent_is_followed() {
        // 比は 0 秒の 1.0 から 120 秒の 1.05 まで、なだらかに変わる
        assert_follows(&|time| 1.234 + time + 0.05 * time * time / 240.0, 0.015);
    }

    #[test]
    fn points_on_both_sides_of_a_turn_are_not_outliers() {
        let points: Vec<MatchedPoint> = (0..21)
            .map(|i| {
                let song = 5.0 * f64::from(i);
                let karaoke = song + 0.1 * (song - 50.0).max(0.0);
                MatchedPoint { song, karaoke }
            })
            .collect();
        assert_eq!(songs(&drop_outliers(&points)), songs(&points));
    }

    #[test]
    fn a_side_line_needs_3_points_on_its_side() {
        // 10 番目の点から傾きが変わる列
        let points: Vec<MatchedPoint> = (0..21)
            .map(|i| {
                let song = 5.0 * f64::from(i);
                let karaoke = song + 0.1 * (song - 50.0).max(0.0);
                MatchedPoint { song, karaoke }
            })
            .collect();
        let count = |len: usize, index: usize| neighbor_lines(&points[..len], index).len();
        // 前後の線は 2 点、片側の線はその側の 3 点から
        assert_eq!(count(2, 0), 0);
        assert_eq!(count(3, 1), 1);
        assert_eq!(count(11, 0), 2);
        assert_eq!(count(11, 2), 2);
        assert_eq!(count(11, 3), 3);
        assert_eq!(count(11, 7), 3);
        assert_eq!(count(11, 8), 2);
        // 前後、前、後ろの順
        let slopes: Vec<f64> = neighbor_lines(&points, 10)
            .iter()
            .map(|line| line.slope)
            .collect();
        assert_eq!(slopes.len(), 3);
        assert!((slopes[1] - 1.0).abs() < 1e-9, "{slopes:?}");
        assert!((slopes[2] - 1.1).abs() < 1e-9, "{slopes:?}");
    }

    #[test]
    fn a_side_line_uses_the_3_nearest_points_of_its_side() {
        // 曲がった列では、2 点の傾きは原曲の時刻の和になり、どの点で引いたかが傾きに出る
        let points: Vec<MatchedPoint> = (0..21)
            .map(|i| {
                let song = 5.0 * f64::from(i);
                MatchedPoint {
                    song,
                    karaoke: song * song,
                }
            })
            .collect();
        let slopes: Vec<f64> = neighbor_lines(&points, 10)
            .iter()
            .map(|line| line.slope)
            .collect();
        // 前後は 30〜45 秒と 55〜70 秒の 8 点、前は 35・40・45 秒、後ろは 55・60・65 秒
        assert_eq!(slopes, [100.0, 80.0, 120.0]);
    }

    #[test]
    fn points_confused_by_shifted_copies_are_found_from_their_neighbors() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        // 本物のクリックに、点の前後 4 秒ごとに違うずれの写しを重ねる。 点ごとの相関では写しの
        // ずれを選ぶことがあるが、隣の点と平均すると本物のずれが残る
        let mut mixed = moved(&times, 1.0, 1.234);
        let shifts = [0.15, -0.12, 0.2, -0.18, 0.09, -0.22];
        for (point, shift) in POINTS[..11].iter().zip(shifts.iter().cycle()) {
            let around = point - 4.0..point + 4.0;
            mixed.extend(
                times
                    .iter()
                    .filter(|time| around.contains(time))
                    .map(|time| time + 1.234 + shift),
            );
        }
        mixed.sort_by(f64::total_cmp);
        let karaoke = clicks(&mixed, 62.0);
        let found = refine_points(&song, &karaoke, 0.0..60.0, &|s| s + 1.234);
        assert_eq!(songs(&found), POINTS);
        assert_on_line(&found, 1.0, 1.234, 0.005);
    }

    #[test]
    fn a_point_whose_surroundings_alone_are_shifted_is_dropped() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        // 29 秒の点の前後 2.5 秒だけ、40 ms 遅らせる
        let patch = 27.734..32.734;
        let shifted: Vec<f64> = moved(&times, 1.0, 1.234)
            .into_iter()
            .map(|time| {
                if patch.contains(&time) {
                    time + 0.04
                } else {
                    time
                }
            })
            .collect();
        let karaoke = clicks(&shifted, 62.0);
        let found = refine_points(&song, &karaoke, 0.0..60.0, &|s| s + 1.234);
        assert_eq!(
            songs(&found),
            [
                4.0, 9.0, 14.0, 19.0, 24.0, 34.0, 39.0, 44.0, 49.0, 54.0, 56.0
            ]
        );
        assert_on_line(&found, 1.0, 1.234, 0.005);
    }

    #[test]
    fn a_prediction_is_searched_a_quarter_second_to_each_side() {
        let times = click_times(1, 60.0);
        let song = clicks(&times, 60.0);
        let karaoke = clicks(&moved(&times, 1.0, 1.234), 62.0);
        let found = |wrong: f64| refine_points(&song, &karaoke, 0.0..60.0, &|s| s + 1.234 + wrong);
        for wrong in [0.24, -0.24] {
            let found = found(wrong);
            assert_eq!(songs(&found), POINTS, "予測の誤り {wrong}");
            assert_on_line(&found, 1.0, 1.234, 0.003);
        }
        for wrong in [0.3, -0.3, 0.4, -0.4] {
            let found = found(wrong);
            let right: Vec<&MatchedPoint> = found
                .iter()
                .filter(|point| (point.karaoke - point.song - 1.234).abs() <= 0.005)
                .collect();
            assert!(right.is_empty(), "予測の誤り {wrong}: {right:?}");
        }
    }

    #[test]
    fn a_point_whose_karaoke_time_does_not_advance_is_dropped() {
        let points: Vec<MatchedPoint> =
            [(1.0, 1.0), (2.0, 2.0), (3.0, 2.0), (4.0, 1.5), (5.0, 3.0)]
                .into_iter()
                .map(|(song, karaoke)| MatchedPoint { song, karaoke })
                .collect();
        assert_eq!(songs(&keep_increasing(points)), [1.0, 2.0, 5.0]);
    }
}
