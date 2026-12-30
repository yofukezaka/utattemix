//! 歌い出しの合う位置の計算 (f127)。 カラオケの発音の強さの曲線と、ボーカルの始まりの時刻の列から、
//! ボーカルを動かすと合う位置を求める。 トラックやセッションは知らない。
//!
//! 曲線の平方根をならして平均 0・標準偏差 1 にし、始まりの列をずらしながら、音符の始まりでの平均と
//! 有声の区間の始まりでの平均の和 (得点) を求める。 得点の山を、始まりの数から見込まれるばらつきの幅で
//! 割った値 (合い具合) で、合う・合わないを決める。

use vox_model::Seconds;

use crate::OnsetEnvelope;
use crate::karaoke_tuning::{
    ALIGN_FIT_MIN, ALIGN_MAX_OTHERS, ALIGN_MIN_NOTES, ALIGN_MIN_SEPARATION_SECONDS,
    ALIGN_SMOOTHING_FRAMES, ALIGN_STEP_SECONDS,
};

/// 前後に探す幅 (秒)。 合意要件の値で、測定では変えない。
const MAX_SHIFT_SECONDS: f64 = 0.300;
/// 動かす最小のずれの大きさ (秒。 ちょうどなら動かす)。 合意要件の値で、測定では変えない。
const MIN_MOVE_SECONDS: f64 = 0.030;
/// ならしのガウス窓を打ち切る位置 (標準偏差の倍数)。
const SMOOTHING_CUT_SIGMAS: f64 = 4.0;

/// ボーカルを動かせる範囲 (秒)。 両端を含む。 後ろへ動かす向きが正。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShiftRange {
    pub earliest: Seconds,
    pub latest: Seconds,
}

impl ShiftRange {
    /// 前後 300 ms。
    pub const FULL: ShiftRange = ShiftRange {
        earliest: Seconds(-MAX_SHIFT_SECONDS),
        latest: Seconds(MAX_SHIFT_SECONDS),
    };
}

/// 得点の山。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignmentPeak {
    /// ボーカルを動かす量。
    pub shift: Seconds,
    /// 合い具合。
    pub fit: f64,
}

/// 合う位置の探索の結果。
#[derive(Debug, Clone, PartialEq)]
pub enum AlignmentSearch {
    /// 合う位置があった。 `others` は合い具合の高い順に最大 2 つ。
    Found {
        best: AlignmentPeak,
        others: Vec<AlignmentPeak>,
    },
    /// 合う位置がない。
    NotFound(NoAlignment),
}

/// 合う位置がない理由。 2 つ以上が当てはまるときは、上にある理由を返す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NoAlignment {
    /// 音符の始まりが足りない。
    TooFewNotes,
    /// 有声の区間の始まりがない。
    NoVoicedStart,
    /// 曲線に変化がない (無音など)。
    FlatEnvelope,
    /// 範囲の中に、得点の山がない。
    NoPeak,
    /// 最も高い山の合い具合が基準に満たない。
    LowFit(AlignmentPeak),
}

/// ボーカルの始まりがカラオケの発音に合う位置を、`range` の中から探す。
///
/// 始まりの時刻は、カラオケの元音源時刻に直した秒。 順は問わない。 曲の外の時刻と有限でない時刻は、
/// 得点には 0 として数え、始まりの数には含める。 返す位置と合い具合は丸めない。 `range` を狭めても、
/// その中の山の位置と合い具合は変わらない。
///
/// `range` は、前後 300 ms (`ShiftRange::FULL`) 以内を渡す想定。 それより広い範囲を渡すと、幅に比例して
/// 時間とメモリを使う。
///
/// # Panics
///
/// `range` の端が有限でないか、`earliest` が `latest` より後のとき。
pub fn search_alignment(
    envelope: &OnsetEnvelope,
    note_starts: &[Seconds],
    voiced_starts: &[Seconds],
    range: ShiftRange,
) -> AlignmentSearch {
    let (earliest, latest) = (range.earliest.0, range.latest.0);
    assert!(
        earliest.is_finite() && latest.is_finite() && earliest <= latest,
        "範囲の端は有限にして、earliest を latest 以下にしてください"
    );
    if note_starts.len() < ALIGN_MIN_NOTES {
        return AlignmentSearch::NotFound(NoAlignment::TooFewNotes);
    }
    if voiced_starts.is_empty() {
        return AlignmentSearch::NotFound(NoAlignment::NoVoicedStart);
    }
    let Some(curve) = Curve::of(envelope) else {
        return AlignmentSearch::NotFound(NoAlignment::FlatEnvelope);
    };
    let notes = sorted_times(note_starts);
    let voiced = sorted_times(voiced_starts);
    let score = |shift: f64| curve.mean_at(&notes, shift) + curve.mean_at(&voiced, shift);

    // 得点を求める位置は、0 を含む間隔の倍数にする。 狭い範囲でも前後 300 ms の全体を調べ、外側へ 1〜2 点
    // 余分に求める (範囲の端をまたぐ平らな所も、両側が下がるかを確かめられる)。
    let first = (earliest.min(-MAX_SHIFT_SECONDS) / ALIGN_STEP_SECONDS).floor() as i64 - 1;
    let last = (latest.max(MAX_SHIFT_SECONDS) / ALIGN_STEP_SECONDS).ceil() as i64 + 1;
    let scores: Vec<f64> = (first..=last)
        .map(|step| score(step as f64 * ALIGN_STEP_SECONDS))
        .collect();

    let peaks = peak_positions(&scores)
        .into_iter()
        .map(|position| (first as f64 + position) * ALIGN_STEP_SECONDS)
        .filter(|shift| (earliest..=latest).contains(shift))
        .map(|shift| AlignmentPeak {
            shift: Seconds(shift),
            fit: fit_of(score(shift), notes.len(), voiced.len()),
        })
        .collect();
    conclude(peaks)
}

/// 動かすべきずれか。 丸める前の大きさが 30 ms 以上なら真。
pub fn is_worth_moving(shift: Seconds) -> bool {
    shift.0.abs() >= MIN_MOVE_SECONDS
}

/// 始まりの時刻を順に並べる (和が、渡した列の順で変わらないようにする)。
fn sorted_times(starts: &[Seconds]) -> Vec<f64> {
    let mut times: Vec<f64> = starts.iter().map(|start| start.0).collect();
    times.sort_by(f64::total_cmp);
    times
}

/// 平方根をならして、平均 0・標準偏差 1 にした曲線。
struct Curve {
    values: Vec<f64>,
    /// 最初のフレームの時刻 (秒)。
    start: f64,
}

impl Curve {
    /// 曲線が空か、ならした曲線に変化がなければ `None`。
    fn of(envelope: &OnsetEnvelope) -> Option<Curve> {
        let roots: Vec<f64> = envelope.values().iter().map(|value| value.sqrt()).collect();
        let mut values = smooth(&roots, ALIGN_SMOOTHING_FRAMES);
        // 平均と標準偏差は、最初の値との差から求める (一定の曲線の標準偏差が、丸めで 0 でなくならない)。
        let origin = *values.first()?;
        let count = values.len() as f64;
        let mean = origin + values.iter().map(|value| value - origin).sum::<f64>() / count;
        let variance = values
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / count;
        let deviation = variance.sqrt();
        if deviation == 0.0 {
            return None;
        }
        for value in &mut values {
            *value = (*value - mean) / deviation;
        }
        Some(Curve {
            values,
            start: envelope.time_of(0).0,
        })
    }

    /// 時刻 `time` (秒) の値。 フレームの間は直線で補う。 曲線の外と、有限でない時刻は 0。
    fn at(&self, time: f64) -> f64 {
        value_at(
            &self.values,
            (time - self.start) / OnsetEnvelope::FRAME_SECONDS,
        )
    }

    /// `times` を `shift` 秒ずらした時刻の値の平均。
    fn mean_at(&self, times: &[f64], shift: f64) -> f64 {
        times.iter().map(|time| self.at(time + shift)).sum::<f64>() / times.len() as f64
    }
}

/// 列の位置 `position` (添字。 小数) の値。 間は直線で補う。 列の外と、有限でない位置は 0。
pub(crate) fn value_at(values: &[f64], position: f64) -> f64 {
    let end = values.len().saturating_sub(1) as f64;
    if !(0.0..=end).contains(&position) {
        return 0.0;
    }
    let index = position as usize;
    let Some(&value) = values.get(index) else {
        return 0.0;
    };
    let next = values.get(index + 1).copied().unwrap_or(value);
    value + (next - value) * (position - index as f64)
}

/// 標準偏差 `sigma` (添字の数) のガウス窓でならす。 端は、ある分の重みの和で割る。
pub(crate) fn smooth(values: &[f64], sigma: f64) -> Vec<f64> {
    let radius = (SMOOTHING_CUT_SIGMAS * sigma).round() as usize;
    let weights: Vec<f64> = (0..=radius)
        .map(|distance| (-0.5 * (distance as f64 / sigma).powi(2)).exp())
        .collect();
    values
        .iter()
        .enumerate()
        .map(|(center, &own)| {
            let from = center.saturating_sub(radius);
            let to = (center + radius + 1).min(values.len());
            let (sum, total) = (from..to).fold((0.0, 0.0), |(sum, total), index| {
                let weight = weights[index.abs_diff(center)];
                // 中央の値との差を足す (一定の値の列が、丸めで変わらない)
                (sum + weight * (values[index] - own), total + weight)
            });
            own + sum / total
        })
        .collect()
}

/// 得点の列の山の位置 (添字。 小数)。 両隣より高い点は 3 点の放物線の頂点、同じ得点が続く所は、両側が
/// どちらも低いときだけ真ん中。 列の端まで上がり続ける所は山にしない。
fn peak_positions(scores: &[f64]) -> Vec<f64> {
    let mut positions = Vec::new();
    let mut begin = 0;
    for run in scores.chunk_by(|a, b| a == b) {
        let end = begin + run.len() - 1;
        if begin > 0
            && let (Some(&before), Some(&after)) = (scores.get(begin - 1), scores.get(end + 1))
            && before < run[0]
            && after < run[0]
        {
            positions.push(if run.len() == 1 {
                begin as f64 + 0.5 * (before - after) / (before - 2.0 * run[0] + after)
            } else {
                (begin + end) as f64 / 2.0
            });
        }
        begin = end + 1;
    }
    positions
}

/// 合い具合: 得点を、始まりの数から見込まれるばらつきの幅で割った値。
fn fit_of(score: f64, notes: usize, voiced: usize) -> f64 {
    score / (1.0 / notes as f64 + 1.0 / voiced as f64).sqrt()
}

/// 範囲の中の山から、結果を決める。
fn conclude(mut peaks: Vec<AlignmentPeak>) -> AlignmentSearch {
    // 合い具合の高い順。 同じなら、ずれの小さい方、次に前へ動かす方
    peaks.sort_by(|a, b| {
        b.fit
            .total_cmp(&a.fit)
            .then_with(|| a.shift.0.abs().total_cmp(&b.shift.0.abs()))
            .then_with(|| a.shift.0.total_cmp(&b.shift.0))
    });
    let mut peaks = peaks.into_iter();
    let Some(best) = peaks.next() else {
        return AlignmentSearch::NotFound(NoAlignment::NoPeak);
    };
    if best.fit < ALIGN_FIT_MIN {
        return AlignmentSearch::NotFound(NoAlignment::LowFit(best));
    }
    let mut others: Vec<AlignmentPeak> = Vec::new();
    for peak in peaks.take_while(|peak| peak.fit >= ALIGN_FIT_MIN) {
        if others.len() == ALIGN_MAX_OTHERS {
            break;
        }
        let apart = std::iter::once(&best)
            .chain(&others)
            .all(|chosen| (peak.shift.0 - chosen.shift.0).abs() >= ALIGN_MIN_SEPARATION_SECONDS);
        if apart {
            others.push(peak);
        }
    }
    AlignmentSearch::Found { best, others }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(shift: f64, fit: f64) -> AlignmentPeak {
        AlignmentPeak {
            shift: Seconds(shift),
            fit,
        }
    }

    fn assert_near(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?} != {expected:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-12, "{actual:?} != {expected:?}");
        }
    }

    /// 長さ `len` で、`from` から `to` の前までが 1、ほかが 0 の曲線。
    fn block(len: usize, from: usize, to: usize) -> OnsetEnvelope {
        let mut values = vec![0.0; len];
        values[from..to].fill(1.0);
        OnsetEnvelope::from_values(values)
    }

    /// 結果が持つ最も高い山 (合う位置があった場合と、合い具合が足りない場合)。
    fn highest(result: &AlignmentSearch) -> AlignmentPeak {
        assert!(
            matches!(
                result,
                AlignmentSearch::Found { .. } | AlignmentSearch::NotFound(NoAlignment::LowFit(_))
            ),
            "山がある: {result:?}"
        );
        match result {
            AlignmentSearch::Found { best, .. } => *best,
            AlignmentSearch::NotFound(NoAlignment::LowFit(peak)) => *peak,
            AlignmentSearch::NotFound(_) => unreachable!("直前で確かめた"),
        }
    }

    #[test]
    fn the_curve_is_smoothed_with_a_gaussian_of_three_frames_cut_at_twelve() {
        let mut values = vec![0.0; 100];
        values[50] = 1.0;
        let smoothed = smooth(&values, ALIGN_SMOOTHING_FRAMES);
        assert_eq!(smoothed.len(), 100);
        let center = smoothed[50];
        assert!(center > 0.13 && center < 0.14, "{center}");
        // 3 フレーム (標準偏差) 先は exp(−0.5)、12 フレーム先は exp(−8)
        assert!((smoothed[53] / center - 0.606_530_659_712_633_4).abs() < 1e-12);
        assert!((smoothed[47] / center - 0.606_530_659_712_633_4).abs() < 1e-12);
        assert!((smoothed[62] / center - 0.000_335_462_627_902_511_8).abs() < 1e-12);
        assert!(smoothed[38] > 0.0);
        assert_eq!(smoothed[63], 0.0);
        assert_eq!(smoothed[37], 0.0);
        assert!((smoothed.iter().sum::<f64>() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn the_smoothing_at_the_edges_divides_by_the_weights_that_exist() {
        assert_near(&smooth(&[2.0; 30], ALIGN_SMOOTHING_FRAMES), &[2.0; 30]);
        // 先頭の 1 だけの列: 中央の重み 1 を、ある分の重み (距離 k = 0〜12 の exp(−k²/18)) の和
        // 4.259835582759 で割る
        let mut values = vec![0.0; 100];
        values[0] = 1.0;
        let smoothed = smooth(&values, ALIGN_SMOOTHING_FRAMES);
        assert_eq!(smoothed.len(), 100);
        assert!(
            (smoothed[0] - 0.234_750_844_386_431).abs() < 1e-12,
            "{}",
            smoothed[0]
        );
    }

    #[test]
    fn the_curve_is_the_standardized_square_root_of_the_envelope() {
        let mut values = vec![0.0; 1000];
        values[200] = 9.0;
        values[700] = 1.0;
        let curve = Curve::of(&OnsetEnvelope::from_values(values));
        assert!(curve.is_some());
        let curve = curve.expect("直前で確かめた");
        assert_eq!(curve.values.len(), 1000);
        assert!((curve.start - 0.008).abs() < 1e-12);
        let mean = curve.values.iter().sum::<f64>() / 1000.0;
        let variance = curve.values.iter().map(|z| z * z).sum::<f64>() / 1000.0;
        assert!(mean.abs() < 1e-12, "{mean}");
        assert!((variance - 1.0).abs() < 1e-12, "{variance}");
        // 平方根にしてからならすので、9 と 1 の山の高さの比は 3
        let floor = curve.values[0];
        let ratio = (curve.values[200] - floor) / (curve.values[700] - floor);
        assert!((ratio - 3.0).abs() < 1e-9, "{ratio}");
    }

    #[test]
    fn a_curve_without_change_has_no_standardized_values() {
        for values in [Vec::new(), vec![0.7], vec![0.0; 500], vec![0.7; 500]] {
            let len = values.len();
            let envelope = OnsetEnvelope::from_values(values);
            assert!(Curve::of(&envelope).is_none(), "長さ {len}");
            let starts = [Seconds(1.0); 20];
            assert_eq!(
                search_alignment(&envelope, &starts, &starts, ShiftRange::FULL),
                AlignmentSearch::NotFound(NoAlignment::FlatEnvelope),
                "長さ {len}"
            );
        }
    }

    #[test]
    fn the_curve_is_linear_between_frames_and_zero_outside() {
        let curve = Curve {
            values: vec![1.0, 3.0, -1.0],
            start: 0.008,
        };
        assert!((curve.at(0.008) - 1.0).abs() < 1e-9);
        assert!((curve.at(0.009) - 1.5).abs() < 1e-9);
        assert!((curve.at(0.012) - 3.0).abs() < 1e-9);
        assert!((curve.at(0.015) - 0.0).abs() < 1e-9);
        assert_eq!(curve.at(0.0161), 0.0);
        assert_eq!(curve.at(0.0079), 0.0);
        for time in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(curve.at(time), 0.0, "{time}");
        }
    }

    #[test]
    fn a_point_above_both_neighbors_is_a_peak_at_the_top_of_the_parabola() {
        assert_near(&peak_positions(&[0.0, 1.0, 2.0, 1.0, 0.0]), &[2.0]);
        // 0.5 × (1 − 2) ÷ (1 − 2 × 3 + 2) = 1/6
        assert_near(
            &peak_positions(&[0.0, 1.0, 3.0, 2.0, 0.0]),
            &[2.0 + 1.0 / 6.0],
        );
        assert_near(
            &peak_positions(&[0.0, 2.0, 3.0, 1.0, 0.0]),
            &[2.0 - 1.0 / 6.0],
        );
        assert_near(&peak_positions(&[0.0, 1.0, 0.0, 1.0, 0.0]), &[1.0, 3.0]);
    }

    #[test]
    fn a_flat_top_is_a_peak_only_when_both_sides_are_lower() {
        assert_near(&peak_positions(&[0.0, 2.0, 2.0, 2.0, 0.0]), &[2.0]);
        assert_near(&peak_positions(&[0.0, 2.0, 2.0, 1.0]), &[1.5]);
        for scores in [
            // 上がる途中と、下がる途中の平らな所
            &[0.0, 1.0, 1.0, 2.0][..],
            &[2.0, 1.0, 1.0, 0.0],
            // 端まで続く平らな所
            &[0.0, 1.0, 1.0],
            &[1.0, 1.0, 0.0],
            &[1.0, 1.0, 1.0],
            // 上がり続ける、下がり続ける
            &[0.0, 1.0, 2.0],
            &[2.0, 1.0, 0.0],
            &[],
            &[1.0],
            &[0.0, 1.0],
        ] {
            assert!(peak_positions(scores).is_empty(), "{scores:?}");
        }
        // 平らな所の後ろの山は数える
        assert_near(
            &peak_positions(&[0.0, 1.0, 1.0, 2.0, 0.0]),
            &[3.0 - 1.0 / 6.0],
        );
    }

    #[test]
    fn the_fit_is_the_score_divided_by_the_spread_expected_from_the_counts() {
        // √(1/20 + 1/5) = 0.5
        assert_eq!(fit_of(2.25, 20, 5), 4.5);
        // √(1/40 + 1/10) = √0.125
        assert!((fit_of(1.0, 40, 10) - 2.828_427_124_746_19).abs() < 1e-12);
    }

    #[test]
    fn a_peak_fits_from_exactly_four_and_a_half() {
        assert_eq!(
            conclude(vec![peak(0.1, 4.5)]),
            AlignmentSearch::Found {
                best: peak(0.1, 4.5),
                others: Vec::new(),
            }
        );
        assert_eq!(
            conclude(vec![peak(0.1, 4.499_999_9), peak(-0.1, 3.0)]),
            AlignmentSearch::NotFound(NoAlignment::LowFit(peak(0.1, 4.499_999_9)))
        );
        assert_eq!(
            conclude(Vec::new()),
            AlignmentSearch::NotFound(NoAlignment::NoPeak)
        );
    }

    fn others_of(peaks: &[AlignmentPeak]) -> Vec<AlignmentPeak> {
        let result = conclude(peaks.to_vec());
        assert!(
            matches!(result, AlignmentSearch::Found { .. }),
            "合う位置がある: {result:?}"
        );
        let AlignmentSearch::Found { others, .. } = result else {
            unreachable!("直前で確かめた");
        };
        others
    }

    #[test]
    fn another_candidate_is_at_least_sixty_milliseconds_from_the_best() {
        let best = peak(0.0, 9.0);
        for shift in [0.060, -0.060] {
            assert_eq!(others_of(&[best, peak(shift, 8.0)]), [peak(shift, 8.0)]);
        }
        for shift in [0.0599, -0.0599] {
            assert_eq!(others_of(&[best, peak(shift, 8.0)]), []);
        }
    }

    #[test]
    fn another_candidate_fits_at_least_four_and_a_half() {
        let best = peak(0.0, 9.0);
        assert_eq!(others_of(&[best, peak(0.1, 4.5)]), [peak(0.1, 4.5)]);
        assert_eq!(others_of(&[best, peak(0.1, 4.499_999_9)]), []);
    }

    #[test]
    fn at_most_two_other_candidates_are_returned_from_the_highest_fit() {
        let best = peak(0.0, 9.0);
        let (first, second, third) = (peak(0.2, 8.0), peak(-0.2, 7.0), peak(0.1, 6.0));
        assert_eq!(others_of(&[best]), []);
        assert_eq!(others_of(&[first, best]), [first]);
        assert_eq!(others_of(&[second, best, first]), [first, second]);
        assert_eq!(others_of(&[third, second, first, best]), [first, second]);
    }

    #[test]
    fn a_candidate_close_to_a_chosen_candidate_is_left_out() {
        let best = peak(0.0, 9.0);
        let chosen = peak(0.1, 8.0);
        // 最良とは 150 ms 離れていても、選んだ候補とは 50 ms しか離れていない
        let close = peak(0.15, 7.0);
        let far = peak(-0.1, 6.0);
        assert_eq!(others_of(&[best, chosen, close, far]), [chosen, far]);
    }

    #[test]
    fn peaks_of_the_same_fit_are_ordered_by_the_smaller_then_the_earlier_shift() {
        let peaks = [peak(0.2, 9.0), peak(0.1, 9.0), peak(-0.1, 9.0)];
        assert_eq!(
            conclude(peaks.to_vec()),
            AlignmentSearch::Found {
                best: peak(-0.1, 9.0),
                others: vec![peak(0.1, 9.0), peak(0.2, 9.0)],
            }
        );
    }

    #[test]
    fn a_score_that_keeps_rising_to_the_end_of_the_range_is_not_a_peak() {
        // 平方根が直線で増える (減る) 曲線。 始まりは曲の中ほどの 2 秒
        let rising: Vec<f64> = (0..1000).map(|i| f64::from(i * i)).collect();
        let falling: Vec<f64> = rising.iter().rev().copied().collect();
        let starts = [Seconds(2.0); 20];
        for values in [rising, falling] {
            let envelope = OnsetEnvelope::from_values(values);
            assert_eq!(
                search_alignment(&envelope, &starts, &starts, ShiftRange::FULL),
                AlignmentSearch::NotFound(NoAlignment::NoPeak)
            );
        }
    }

    #[test]
    fn starts_outside_the_song_still_count_and_lower_the_score() {
        let envelope = block(1000, 500, 501);
        // フレーム 500 の時刻
        let inside = Seconds(2.008);
        let outside = Seconds(100.0);
        let all = highest(&search_alignment(
            &envelope,
            &[inside; 20],
            &[inside; 4],
            ShiftRange::FULL,
        ));
        let mut notes = [inside; 20];
        notes[10..].fill(outside);
        let voiced = [inside, inside, outside, outside];
        let half = highest(&search_alignment(
            &envelope,
            &notes,
            &voiced,
            ShiftRange::FULL,
        ));
        assert!(all.shift.0.abs() < 1e-9, "{all:?}");
        assert!(half.shift.0.abs() < 1e-9, "{half:?}");
        // 数は 20 と 4 のままなので、得点が半分になった分だけ、合い具合も半分になる
        assert!(all.fit > 9.0, "{all:?}");
        assert!((half.fit / all.fit - 0.5).abs() < 1e-9, "{half:?} {all:?}");
    }

    #[test]
    fn the_score_adds_the_average_at_the_note_starts_and_at_the_voiced_starts() {
        let envelope = block(1000, 500, 501);
        // フレーム 500 の時刻
        let inside = Seconds(2.008);
        let outside = Seconds(100.0);
        let search = |note: Seconds, voiced: Seconds| {
            highest(&search_alignment(
                &envelope,
                &[note; 20],
                &[voiced; 4],
                ShiftRange::FULL,
            ))
        };
        let both = search(inside, inside);
        // 片方の種類がすべて曲の外なら、その種類の平均が 0 になり、始まりの数の違いによらず半分になる
        for (note, voiced) in [(inside, outside), (outside, inside)] {
            let one = search(note, voiced);
            assert!(one.shift.0.abs() < 1e-9, "{one:?}");
            assert!((one.fit / both.fit - 0.5).abs() < 1e-9, "{one:?} {both:?}");
        }
    }

    #[test]
    fn the_fit_is_taken_at_the_refined_position_between_the_grid_points() {
        let envelope = block(1000, 500, 501);
        // フレーム 500 と 501 の真ん中。 山の頂点は、4 ms の格子の点の間の −2 ms
        let starts = Seconds(2.010);
        let found = highest(&search_alignment(
            &envelope,
            &[starts; 20],
            &[starts; 5],
            ShiftRange::FULL,
        ));
        assert!((found.shift.0 + 0.002).abs() < 1e-9, "{found:?}");
        // フレーム 500 の標準化した値の 4 倍。 両隣の格子の点 (フレームの間) の値なら 53.24…
        assert!(
            (found.fit - 54.733_767_041_379_37).abs() < 1e-9,
            "{found:?}"
        );
    }

    #[test]
    fn a_flat_top_across_the_end_of_a_narrow_range_is_the_same_peak_as_in_the_full_range() {
        // 平らな所はフレーム 482〜518 (2.008 秒の前後 72 ms)
        let envelope = block(1000, 470, 531);
        let notes = [Seconds(2.008); 20];
        let voiced = [Seconds(2.008); 5];
        let search = |earliest, latest| {
            search_alignment(
                &envelope,
                &notes,
                &voiced,
                ShiftRange {
                    earliest: Seconds(earliest),
                    latest: Seconds(latest),
                },
            )
        };
        let full = highest(&search(-0.3, 0.3));
        assert!(full.shift.0.abs() <= 0.004, "{full:?}");
        let narrow = highest(&search(-0.02, 0.1));
        assert_eq!(narrow.shift.0.to_bits(), full.shift.0.to_bits());
        assert_eq!(narrow.fit.to_bits(), full.fit.to_bits());
    }
}
