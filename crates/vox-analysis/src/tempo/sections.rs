//! 途中でテンポが変わる所の区切り。
//!
//! 曲全体に当てはめた速さから、窓ごとの速さがずれ続けるときだけ境目を探す。 前後に当てはめ直して条件を
//! 満たせば区切り、前後の範囲でそれを繰り返す。 迷えば区切らない。
//!
//! 1 つの範囲で試す境目は 1 か所だけである。 中ほどだけ速さが変わって元に戻り、変わる部分が前後のどちらよりも
//! 長くない曲は、区切れないことがある。

use std::f64::consts::TAU;
use std::ops::Range;

use rayon::prelude::*;
use vox_model::{Seconds, TempoSection};

use super::downbeat::find_bar_start;
use super::periodicity::{BeatFit, fit_beat, fit_side_beat, halved};
use super::tuning::{
    BOUNDARY_MIN_WINDOWS, BOUNDARY_SEARCH_SECONDS, BOUNDARY_STEP_SECONDS, BOUNDARY_TIE_TOLERANCE,
    BPM_DIFFERENCE_TOLERANCE, DRIFT_MIN_SECONDS, HARMONIC_RATIOS, HARMONIC_TOLERANCE,
    SECTION_LENGTH_TOLERANCE, SECTION_MIN_BPM_DIFFERENCE, SECTION_MIN_SECONDS, SECTION_STEP_FRAMES,
    SECTION_WINDOW_FRAMES, SPLIT_GAIN_MIN,
};
use crate::{AnalysisProgress, OnsetEnvelope};

/// 1 小節の拍の数 (4/4 とみなす)。
const BEATS_PER_BAR: f64 = 4.0;

/// 区切りの候補の範囲と、その範囲に当てはめた拍。
struct Span {
    /// 曲線のフレームの範囲。
    frames: Range<usize>,
    /// 区間の始まりと終わりの時刻 (秒)。 区切りの位置か、曲線が 0 でない最初と最後。
    from: f64,
    to: f64,
    fit: BeatFit,
}

impl Span {
    fn length(&self) -> f64 {
        self.to - self.from
    }
}

/// 区切りの列。 `whole` は曲線の全体に当てはめた拍。 始まりの時刻の順に並ぶ。 キャンセルなら `None`
/// (範囲を区切る前にそのつど確かめる。 進捗は報告しない)。
///
/// 区切りが 1 つのときだけ、半分の速さのほうが合うかを調べて、合えば直す (`halved`)。 区切りを探し終えた
/// 後に直すのは、探すときの当てはめを変えると、区切るかどうかと区切りの位置が変わるため。 小節の頭は、直した
/// 速さで探す。
///
/// 区間の長さの条件は、区切るときの値 (最後に小節の頭へ合わせる前の値) で見る。 後ろの範囲がさらに区切れると
/// 当てはめが変わり、区切りの始まりが最大で半小節ほど動くので、合わせた後の区間が 30 秒を少し下回ることがある。
pub(crate) fn find_sections(
    envelope: &OnsetEnvelope,
    pcm_12k: &[f32],
    whole: &BeatFit,
    progress: &dyn AnalysisProgress,
) -> Option<Vec<TempoSection>> {
    let values = envelope.values();
    let sounding = |value: &f64| *value != 0.0;
    let first = values.iter().position(sounding).unwrap_or(0);
    let last = values.iter().rposition(sounding).unwrap_or(0);
    let mut spans = Vec::new();
    divide(
        envelope,
        pcm_12k,
        Span {
            frames: 0..values.len(),
            from: envelope.time_of(first).0,
            to: envelope.time_of(last).0,
            fit: *whole,
        },
        progress,
        &mut spans,
    )?;
    if let [span] = spans.as_mut_slice()
        && let Some(fit) = halved(envelope, span.frames.clone(), &span.fit)
    {
        span.fit = fit;
    }
    let sections = spans
        .into_iter()
        .enumerate()
        .map(|(i, span)| {
            let bar_start = find_bar_start(envelope, pcm_12k, span.frames, &span.fit);
            // 2 つ目以降は、後ろの区間の小節の頭を始まりにする
            let start = (i > 0).then(|| nearest_bar(bar_start, &span.fit, span.from));
            TempoSection {
                start: start.map(Seconds),
                bpm: 60.0 * span.fit.frequency,
                bar_start: Seconds(start.unwrap_or(bar_start)),
                on_detected_beats: true,
            }
        })
        .collect();
    Some(sections)
}

/// `span` を区切れるだけ区切り、区切れない範囲を前から順に `out` に足す。 キャンセルなら `None`。
fn divide(
    envelope: &OnsetEnvelope,
    pcm_12k: &[f32],
    span: Span,
    progress: &dyn AnalysisProgress,
    out: &mut Vec<Span>,
) -> Option<()> {
    if progress.is_cancelled() {
        return None;
    }
    match split(envelope, pcm_12k, &span) {
        Some((front, back)) => {
            divide(envelope, pcm_12k, front, progress, out)?;
            divide(envelope, pcm_12k, back, progress, out)?;
        }
        None => out.push(span),
    }
    Some(())
}

/// `span` の中の 1 か所の区切り。 区切らないなら `None`。
fn split(envelope: &OnsetEnvelope, pcm_12k: &[f32], span: &Span) -> Option<(Span, Span)> {
    let windows = local_ratios(envelope, span);
    let ratios: Vec<Option<f64>> = windows.iter().map(|&(_, ratio)| ratio).collect();
    if !keeps_drifting(&ratios) {
        return None;
    }
    let boundaries = pick_boundary(&windows, span.from, span.to)?;
    let start = place_start(envelope, pcm_12k, span, boundaries)?;
    let (front, back) = fit_sides(envelope, span, start)?;
    // 当てはめ直した後の小節の頭のうち、最も近いものを始まりにする
    let bar_start = find_bar_start(envelope, pcm_12k, back.frames.clone(), &back.fit);
    let start = nearest_bar(bar_start, &back.fit, start);
    let front = Span { to: start, ..front };
    let back = Span {
        from: start,
        ..back
    };
    is_worth_splitting(
        (front.length(), &front.fit),
        (back.length(), &back.fit),
        span.fit.coherence,
    )
    .then_some((front, back))
}

/// 窓ごとの (中央の時刻, `span` の速さに対する比)。 2 倍などの比は割る。 判定できない窓の比は `None`。
fn local_ratios(envelope: &OnsetEnvelope, span: &Span) -> Vec<(f64, Option<f64>)> {
    let starts: Vec<usize> = span
        .frames
        .clone()
        .step_by(SECTION_STEP_FRAMES)
        .take_while(|&start| start + SECTION_WINDOW_FRAMES <= span.frames.end)
        .collect();
    // 並列にするのは窓ごとの写像だけ。 順は `starts` のまま
    starts
        .into_par_iter()
        .map(|start| {
            let ratio = fit_beat(envelope, start..start + SECTION_WINDOW_FRAMES)
                .map(|fit| fold_ratio(fit.frequency / span.fit.frequency));
            let center = envelope.time_of(start + SECTION_WINDOW_FRAMES / 2).0;
            (center, ratio)
        })
        .collect()
}

/// `ratio` が `HARMONIC_RATIOS` のどれかから `HARMONIC_TOLERANCE` 以内なら、その倍率。
fn harmonic_of(ratio: f64) -> Option<f64> {
    HARMONIC_RATIOS
        .into_iter()
        .find(|harmonic| (ratio / harmonic - 1.0).abs() <= HARMONIC_TOLERANCE)
}

/// 2 倍・半分などの関係の比は、その倍率で割る。
fn fold_ratio(ratio: f64) -> f64 {
    ratio / harmonic_of(ratio).unwrap_or(1.0)
}

/// 窓の間隔ごとの拍の位置のずれ (秒) を積み上げた列の、最大と最小の差。 判定できない窓はずれを足さない。
fn drift_seconds(ratios: &[Option<f64>]) -> f64 {
    let step = SECTION_STEP_FRAMES as f64 * OnsetEnvelope::FRAME_SECONDS;
    let (mut lag, mut low, mut high) = (0.0_f64, 0.0_f64, 0.0_f64);
    for ratio in ratios {
        lag += ratio.map_or(0.0, |ratio| ratio - 1.0) * step;
        low = low.min(lag);
        high = high.max(lag);
    }
    high - low
}

/// 速さがずれ続けていて、境目を探すか。
fn keeps_drifting(ratios: &[Option<f64>]) -> bool {
    drift_seconds(ratios) > DRIFT_MIN_SECONDS
}

/// `from` から 1 秒おきの時刻のうち、前後の窓の比をそれぞれの中央値で代表させたときの、差の絶対値の和が
/// 最小になる時刻の範囲 (最初, 最後)。 最小の時刻が離れて何か所かにあるときは、最初のひと続き。 判定できない
/// 窓は数えず、前後のどちらかの判定できた窓が足りない時刻は除く。 `windows` は時刻の順。
fn pick_boundary(windows: &[(f64, Option<f64>)], from: f64, to: f64) -> Option<(f64, f64)> {
    let judged: Vec<(f64, f64)> = windows
        .iter()
        .filter_map(|&(center, ratio)| Some((center, ratio?)))
        .collect();
    let spread = |side: &[(f64, f64)]| {
        let mut ratios: Vec<f64> = side.iter().map(|&(_, ratio)| ratio).collect();
        ratios.sort_by(f64::total_cmp);
        let median = ratios[ratios.len() / 2];
        ratios
            .iter()
            .map(|ratio| (ratio - median).abs())
            .sum::<f64>()
    };
    // (時刻, 差の絶対値の和)
    let candidates: Vec<(f64, f64)> = (1..)
        .map(|k| from + f64::from(k) * BOUNDARY_STEP_SECONDS)
        .take_while(|&time| time < to)
        .filter_map(|time| {
            let (front, back) =
                judged.split_at(judged.partition_point(|&(center, _)| center < time));
            (front.len() >= BOUNDARY_MIN_WINDOWS && back.len() >= BOUNDARY_MIN_WINDOWS)
                .then(|| (time, spread(front) + spread(back)))
        })
        .collect();
    let lowest = candidates
        .iter()
        .map(|&(_, sum)| sum)
        .min_by(f64::total_cmp)?;
    let is_lowest = |candidate: &&(f64, f64)| candidate.1 <= lowest + BOUNDARY_TIE_TOLERANCE;
    let mut run = candidates
        .iter()
        .skip_while(|candidate| !is_lowest(candidate))
        .take_while(is_lowest);
    let first = run.next()?.0;
    let last = run.last().map_or(first, |candidate| candidate.0);
    Some((first, last))
}

/// `time` 以降で最初のフレームの番号。
fn frame_at(envelope: &OnsetEnvelope, time: f64) -> usize {
    ((time - envelope.time_of(0).0) / OnsetEnvelope::FRAME_SECONDS)
        .ceil()
        .max(0.0) as usize
}

/// `span` を `time` で分け、それぞれに拍を当てはめる。 どちらかが判定できなければ `None`。
fn fit_sides(envelope: &OnsetEnvelope, span: &Span, time: f64) -> Option<(Span, Span)> {
    let middle = frame_at(envelope, time).clamp(span.frames.start, span.frames.end);
    let side = |frames: Range<usize>, from, to| {
        let fit = fit_side_beat(envelope, frames.clone())?;
        Some(Span {
            frames,
            from,
            to,
            fit,
        })
    };
    Some((
        side(span.frames.start..middle, span.from, time)?,
        side(middle..span.frames.end, time, span.to)?,
    ))
}

/// 境目の範囲 `(earliest, latest)` の前後にある後ろの区間の小節の頭のうち、そこより前が前の拍に、後ろが
/// 後ろの拍に最もそろうもの。 前後の拍は、範囲の中央で分けて当てはめる。
fn place_start(
    envelope: &OnsetEnvelope,
    pcm_12k: &[f32],
    span: &Span,
    (earliest, latest): (f64, f64),
) -> Option<f64> {
    let (front, back) = fit_sides(envelope, span, (earliest + latest) / 2.0)?;
    let bar_start = find_bar_start(envelope, pcm_12k, back.frames, &back.fit);
    let bar = BEATS_PER_BAR / back.fit.frequency;
    let low = (earliest - BOUNDARY_SEARCH_SECONDS).max(span.from);
    let high = (latest + BOUNDARY_SEARCH_SECONDS).min(span.to);
    let first = ((low - bar_start) / bar).ceil() as i64;
    let last = ((high - bar_start) / bar).floor() as i64;
    (first..=last)
        .map(|k| {
            let time = bar_start + k as f64 * bar;
            let middle = frame_at(envelope, time).clamp(span.frames.start, span.frames.end);
            let score = agreement(envelope, span.frames.start..middle, &front.fit)
                + agreement(envelope, middle..span.frames.end, &back.fit);
            (time, score)
        })
        .reduce(|best, item| if item.1 > best.1 { item } else { best })
        .map(|(time, _)| time)
}

/// `Σ e·c`。 `c` は、当てはめた 8 分音符の位置で 1.5 になる、その速さと 2 倍の速さの余弦の和。
fn agreement(envelope: &OnsetEnvelope, frames: Range<usize>, fit: &BeatFit) -> f64 {
    frames
        .map(|i| {
            let phase = TAU * 2.0 * fit.frequency * (envelope.time_of(i).0 - fit.eighth_time);
            envelope.values()[i] * (phase.cos() + 0.5 * (2.0 * phase).cos())
        })
        .sum()
}

/// `bar_start` を小節の頭とする格子で、`time` に最も近い小節の頭。
fn nearest_bar(bar_start: f64, fit: &BeatFit, time: f64) -> f64 {
    let bar = BEATS_PER_BAR / fit.frequency;
    bar_start + ((time - bar_start) / bar).round() * bar
}

/// (区間の長さ, 当てはめた拍) の前後が、区切る条件を満たすか。 `coherence` は区切る前の範囲のそろい方。
fn is_worth_splitting(front: (f64, &BeatFit), back: (f64, &BeatFit), coherence: f64) -> bool {
    let ((front_length, front), (back_length, back)) = (front, back);
    let shortest = SECTION_MIN_SECONDS - SECTION_LENGTH_TOLERANCE;
    let ratio = back.frequency / front.frequency;
    let split_coherence = (front_length * front.coherence + back_length * back.coherence)
        / (front_length + back_length);
    front_length >= shortest
        && back_length >= shortest
        && (ratio - 1.0).abs() >= SECTION_MIN_BPM_DIFFERENCE - BPM_DIFFERENCE_TOLERANCE
        && harmonic_of(ratio).is_none()
        && split_coherence >= SPLIT_GAIN_MIN * coherence
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use vox_testkit::silence;

    #[test]
    fn a_ratio_near_double_half_or_one_and_a_half_is_divided_by_it() {
        for (ratio, expected) in [
            (2.0, 1.0),
            (2.019, 1.0095),
            (2.021, 2.021),
            (1.979, 1.979),
            (0.5, 1.0),
            (0.504, 1.008),
            (0.506, 0.506),
            (1.5, 1.0),
            (1.516, 1.516),
            (0.6667, 1.00005),
            (0.674, 0.674),
            (1.05, 1.05),
        ] {
            let found = fold_ratio(ratio);
            assert!((found - expected).abs() < 1e-9, "{ratio}: {found}");
        }
    }

    #[test]
    fn the_drift_is_the_width_of_the_accumulated_lag() {
        // 2.5 秒ごとに (比 − 1) を足す: 0, 0, 0.05, 0.1, 0.05
        let found = drift_seconds(&[1.0, 1.02, 1.02, 0.98].map(Some));
        assert!((found - 0.1).abs() < 1e-9, "{found}");
        // 負の側だけでも幅になる: 0, -0.05, -0.1
        let found = drift_seconds(&[0.98, 0.98].map(Some));
        assert!((found - 0.1).abs() < 1e-9, "{found}");
        // 判定できない窓は、ずれを足さない
        let found = drift_seconds(&[Some(1.02), None, Some(1.02)]);
        assert!((found - 0.1).abs() < 1e-9, "{found}");
    }

    /// 中心が 10 秒から 2.5 秒おきの窓。
    fn windows(ratios: &[f64]) -> Vec<(f64, Option<f64>)> {
        let judged: Vec<Option<f64>> = ratios.iter().copied().map(Some).collect();
        windows_with_gaps(&judged)
    }

    #[test]
    fn the_boundary_separates_the_two_speeds() {
        // 中心が 17.5 秒の窓までが前になる境目は 18、19、20 秒。 和が同じなので、この範囲を返す
        let found = windows(&[1.0, 1.0, 1.0, 1.0, 1.05, 1.05, 1.05, 1.05]);
        assert_eq!(pick_boundary(&found, 0.0, 40.0), Some((18.0, 20.0)));
    }

    /// `None` は判定できない窓。
    fn windows_with_gaps(ratios: &[Option<f64>]) -> Vec<(f64, Option<f64>)> {
        ratios
            .iter()
            .enumerate()
            .map(|(i, &ratio)| (10.0 + 2.5 * i as f64, ratio))
            .collect()
    }

    #[test]
    fn the_windows_that_cannot_be_judged_are_not_counted_for_the_boundary() {
        // 中心 20〜27.5 秒は判定できない。 17.5 秒の窓までが前になる境目 18〜30 秒は、和が同じ
        let (front, back) = (Some(1.0), Some(1.25));
        let found = windows_with_gaps(&[
            front, front, front, front, None, None, None, None, back, back, back, back,
        ]);
        assert_eq!(pick_boundary(&found, 0.0, 50.0), Some((18.0, 30.0)));
    }

    #[test]
    fn a_window_that_cannot_be_judged_is_not_one_of_the_three_of_a_side() {
        let (front, back) = (Some(1.0), Some(1.25));
        let found = windows_with_gaps(&[front, front, None, back, back, back]);
        assert_eq!(pick_boundary(&found, 0.0, 40.0), None);
        let found = windows_with_gaps(&[front, front, front, back, back, None]);
        assert_eq!(pick_boundary(&found, 0.0, 40.0), None);
    }

    #[test]
    fn sums_that_differ_only_by_rounding_are_the_same() {
        // 1.025 の窓を前にしても後ろにしても、和は 0.025 (丸めの差がある)。 16〜20 秒が同じ和
        let found = windows(&[1.0, 1.0, 1.0, 1.025, 1.05, 1.05, 1.05]);
        assert_eq!(pick_boundary(&found, 0.0, 40.0), Some((16.0, 20.0)));
    }

    #[test]
    fn each_side_of_the_boundary_has_three_windows_or_more() {
        // 速さの境は 2 個目と 3 個目の間だが、前は 3 個要る (中心 15 秒まで)。 境目は 16、17 秒
        let found = windows(&[1.0, 1.0, 1.05, 1.05, 1.05, 1.05, 1.05, 1.05]);
        assert_eq!(pick_boundary(&found, 0.0, 40.0), Some((16.0, 17.0)));
        assert_eq!(
            pick_boundary(&windows(&[1.0, 1.0, 1.05, 1.05, 1.05]), 0.0, 40.0),
            None
        );
    }

    fn fit_of(bpm: f64, coherence: f64) -> BeatFit {
        BeatFit {
            frequency: bpm / 60.0,
            eighth_time: 0.0,
            salience: 10.0,
            coherence,
            half_ratio: 0.0,
        }
    }

    /// (前の長さ, 前の BPM) と (後ろの長さ, 後ろの BPM) で、そろい方がはっきり高くなるとき。
    fn split_by(front: (f64, f64), back: (f64, f64)) -> bool {
        is_worth_splitting(
            (front.0, &fit_of(front.1, 0.8)),
            (back.0, &fit_of(back.1, 0.8)),
            0.4,
        )
    }

    #[test]
    fn both_sides_must_be_30_seconds_less_the_tolerance() {
        assert!(split_by((29.9001, 120.0), (60.0, 126.0)));
        assert!(!split_by((29.8999, 120.0), (60.0, 126.0)));
        assert!(split_by((60.0, 120.0), (29.9001, 126.0)));
        assert!(!split_by((60.0, 120.0), (29.8999, 126.0)));
    }

    #[test]
    fn the_bpm_must_differ_by_one_percent_less_the_tolerance() {
        // 0.95% が境
        assert!(split_by((60.0, 100.0), (60.0, 100.951)));
        assert!(!split_by((60.0, 100.0), (60.0, 100.949)));
        assert!(split_by((60.0, 100.0), (60.0, 99.049)));
        assert!(!split_by((60.0, 100.0), (60.0, 99.051)));
    }

    #[test]
    fn double_half_and_one_and_a_half_times_are_not_split() {
        for bpm in [160.0, 40.0, 120.0, 53.3333] {
            assert!(!split_by((60.0, 80.0), (60.0, bpm)), "{bpm}");
        }
        assert!(split_by((60.0, 80.0), (60.0, 162.0)));
    }

    #[test]
    fn the_coherence_must_rise_to_1_05_times_weighted_by_the_lengths() {
        // 長さで重み付けした平均は (30 × 0.9 + 90 × 0.5) ÷ 120 = 0.6
        let split = |whole| {
            is_worth_splitting(
                (30.0, &fit_of(120.0, 0.9)),
                (90.0, &fit_of(126.0, 0.5)),
                whole,
            )
        };
        // 0.6 ÷ 1.05 = 0.5714…
        assert!(split(0.5714));
        assert!(!split(0.5715));
    }

    /// 拍の長さ (フレーム) が `beats` の順に 15000 フレーム (60 秒) ずつの曲線。 拍の山が 8 分の裏の山より
    /// 強い。 山は幅 (標準偏差) 30 ms。 鋭い山では、遅い速さより 2 倍の速さが必ず選ばれる。
    fn accented_envelope(beats: [f64; 2]) -> OnsetEnvelope {
        let mut values = vec![0.0_f64; 30_000];
        for (from, beat) in [0.0, 15_000.0].into_iter().zip(beats) {
            for k in 0.. {
                let center = from + f64::from(k) * beat / 2.0;
                if center >= from + 15_000.0 {
                    break;
                }
                let height = if k % 2 == 0 { 4.0 } else { 1.0 };
                let nearest = center.round() as i64;
                for frame in nearest - 30..=nearest + 30 {
                    if let Some(value) = usize::try_from(frame).ok().and_then(|i| values.get_mut(i))
                    {
                        let distance = (frame as f64 - center) / 7.5;
                        *value += height * (-distance * distance / 2.0).exp();
                    }
                }
            }
        }
        OnsetEnvelope::from_values(values)
    }

    fn bpm_of(envelope: &OnsetEnvelope, frames: Range<usize>) -> Option<f64> {
        fit_beat(envelope, frames).map(|fit| 60.0 * fit.frequency)
    }

    fn span_of(frames: Range<usize>, bpm: f64, coherence: f64) -> Span {
        Span {
            from: frames.start as f64 * 0.004,
            to: frames.end as f64 * 0.004,
            frames,
            fit: fit_of(bpm, coherence),
        }
    }

    #[test]
    fn the_search_starts_when_the_drift_exceeds_0_1_seconds() {
        // 窓 2 個で 0.1 秒になる比は 1.02
        assert!(keeps_drifting(&[1.0201, 1.0201].map(Some)));
        assert!(!keeps_drifting(&[1.0199, 1.0199].map(Some)));
    }

    #[test]
    fn a_range_whose_windows_do_not_drift_from_its_speed_is_not_split() {
        // 180 BPM と 80 BPM は、範囲の速さを 120 BPM とすると 1.5 倍と 3 分の 2 倍で、ずれは 0。
        // 互いの比は 2 倍などでないので、きっかけがなければ区切られる
        let envelope = accented_envelope([250.0 / 3.0, 187.5]);
        let (front, back) = (
            bpm_of(&envelope, 0..15_000),
            bpm_of(&envelope, 15_000..30_000),
        );
        assert!(
            front.is_some_and(|bpm| (bpm - 180.0).abs() < 0.2),
            "{front:?}"
        );
        assert!(back.is_some_and(|bpm| (bpm - 80.0).abs() < 0.1), "{back:?}");
        let span = span_of(0..30_000, 120.0, 0.01);
        let found = split(&envelope, &silence(30_000 * 48), &span);
        assert!(found.is_none(), "区切らない");
    }

    #[test]
    fn a_window_that_cannot_be_judged_has_no_ratio() {
        // 前半の 20 秒だけに 125 BPM の 8 分音符の山がある。 範囲の速さは 100 BPM とする
        let mut values = vec![0.0; 10_000];
        for frame in (10..5000).step_by(60) {
            values[frame] = 2.0;
        }
        let envelope = OnsetEnvelope::from_values(values);
        let found = local_ratios(&envelope, &span_of(0..10_000, 100.0, 0.5));
        // 窓は 20 秒を 2.5 秒おき。 中央の時刻は 10.008 秒から
        assert_eq!(found.len(), 9);
        let (first, last) = (found[0], found[8]);
        assert!(
            (first.0 - 10.008).abs() < 1e-9 && first.1.is_some_and(|r| (r - 1.25).abs() < 1e-3),
            "{first:?}"
        );
        assert!(
            (last.0 - 30.008).abs() < 1e-9 && last.1.is_none(),
            "{last:?}"
        );
    }

    #[test]
    fn the_start_is_searched_from_before_the_first_to_after_the_last_of_the_tied_boundaries() {
        // 120 BPM から 150 BPM。 変わる時刻は 60 秒。 後ろの 1 小節は 1.6 秒
        let envelope = accented_envelope([125.0, 100.0]);
        let span = span_of(0..30_000, 135.0, 0.01);
        let pcm = silence(30_000 * 48);
        // 範囲の中央は 60 秒から 15 秒より遠く、先頭 (1 つ目) か末尾 (2 つ目) が 60 秒の近くにある
        for boundaries in [(56.0, 100.0), (20.0, 64.0)] {
            let start = place_start(&envelope, &pcm, &span, boundaries);
            assert!(
                start.is_some_and(|start| (start - 60.0).abs() <= 1.6),
                "{boundaries:?}: {start:?}"
            );
        }
    }

    #[test]
    fn a_change_to_double_speed_is_not_split() {
        // 80 BPM (拍が 187.5 フレーム) から 160 BPM
        let envelope = accented_envelope([187.5, 93.75]);
        let (front, back) = (
            bpm_of(&envelope, 0..15_000),
            bpm_of(&envelope, 15_000..30_000),
        );
        assert!(
            front.is_some_and(|bpm| (bpm - 80.0).abs() < 0.1),
            "{front:?}"
        );
        assert!(
            back.is_some_and(|bpm| (bpm - 160.0).abs() < 0.2),
            "{back:?}"
        );
        let whole = fit_beat(&envelope, 0..30_000);
        assert!(whole.is_some(), "全体も判定できる");
        let whole = whole.expect("直前で確かめた");
        let found = find_sections(
            &envelope,
            &silence(30_000 * 48),
            &whole,
            &CancelFrom::default(),
        );
        assert!(
            found.as_ref().is_some_and(|found| found.len() == 1),
            "{found:?}"
        );
    }

    /// `from` 回目に聞かれたときから、キャンセルを要求する進捗。 0 なら要求しない。
    #[derive(Default)]
    struct CancelFrom {
        from: u32,
        checks: Cell<u32>,
    }

    impl AnalysisProgress for CancelFrom {
        fn report(&self, _fraction: f64) {}

        fn is_cancelled(&self) -> bool {
            self.checks.set(self.checks.get() + 1);
            self.from > 0 && self.checks.get() >= self.from
        }
    }

    #[test]
    fn the_search_stops_at_the_next_range_after_a_cancellation() {
        // 120 BPM から 150 BPM。 区切りが入り、前後の範囲でも区切りを探す
        let envelope = accented_envelope([125.0, 100.0]);
        let pcm = silence(30_000 * 48);
        let whole = fit_beat(&envelope, 0..30_000);
        assert!(whole.is_some(), "全体を判定できる");
        let whole = whole.expect("直前で確かめた");
        let found = find_sections(&envelope, &pcm, &whole, &CancelFrom::default());
        assert!(
            found.as_ref().is_some_and(|found| found.len() == 2),
            "{found:?}"
        );
        // 2 回目 (区切った後の前の範囲) で要求すると、そこで打ち切る
        let progress = CancelFrom {
            from: 2,
            ..CancelFrom::default()
        };
        let found = find_sections(&envelope, &pcm, &whole, &progress);
        assert!(found.is_none(), "{found:?}");
        assert_eq!(progress.checks.get(), 2);
    }
}
