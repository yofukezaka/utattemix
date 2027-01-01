//! 2 つの歌のキーの差 (移調量) の推定。
//!
//! 歌ごとに、音符の高さを 1200 セントを 1 周とする輪に畳んで長さで重み付けした分布を作り、ガウス窓で
//! ならす。 お手本の分布をずらしながら自分の歌の分布との相関係数を求め、半音ごとの最大を点数にする。
//! オクターブは、長さで重み付けした高さの中央値の差に最も近いものにする。 自信がなく、隣の半音との間で迷うときは、
//! 相手の値と、歌の高さがどちらに近いかの割合を付ける。

use vox_model::{Cents, TransposeSemitones};

/// 推定に要る、歌ごとの使える音符の数。
const MIN_NOTES: usize = 20;
/// 分布をならすガウス窓の標準偏差 (セント)。
const KERNEL_SIGMA_CENTS: f64 = 25.0;
/// ガウス窓を掛ける片側の幅 (セント)。 標準偏差の 10 倍より外は、丸めの誤差より小さい。
const KERNEL_REACH_CENTS: usize = 10 * KERNEL_SIGMA_CENTS as usize;
/// 半音の点数に使うずれの、片側の幅 (セント、両端を含む)。
const SEMITONE_REACH_CENTS: i32 = 50;
/// 返す移調量の範囲 (半音)。
const MIN_SEMITONES: i32 = TransposeSemitones::MIN;
const MAX_SEMITONES: i32 = TransposeSemitones::MAX;
/// 「自信がある」とする、1 位と 2 位の点数の差の下限。
const MIN_SCORE_MARGIN: f64 = 0.10;
/// 「自信がある」とする、答えと中央値の差との離れ方の上限 (セント)。
const MAX_MEDIAN_DISTANCE_CENTS: f64 = 400.0;
/// この差以下の点数は同じとみなす。
const SCORE_TOLERANCE: f64 = 1e-9;
/// この差以下の、中央値の差との離れ方は同じとみなす (セント)。
const DISTANCE_TOLERANCE_CENTS: f64 = 1e-6;
/// 重みの合計に対してこの割合以内なら、ちょうど半分とみなす。
const HALF_WEIGHT_TOLERANCE: f64 = 1e-9;
/// 平均を引いた後の二乗和が、引く前のこの割合以下の分布は、平らとみなす。
const FLAT_ENERGY_RATIO: f64 = 1e-12;
/// 1 周のセント。 分布の刻みは 1 セント。
const BINS: usize = 1200;
/// 1 周の半音の数。
const SEMITONE_CLASSES: i32 = 12;

/// 推定に使う音符 1 つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransposeNote {
    pub center: Cents,
    pub seconds: f64,
}

/// 自信がないときに迷う相手。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransposeRival {
    /// 迷う相手の移調量。 1 位の隣の半音
    pub semitones: i32,
    /// 相手の割合 (%、1〜50)。 1 位の割合は 100 − percent。 歌の高さがどちらに近いかを表し、当たる確率ではない
    pub percent: i32,
}

/// 移調量 (自分の歌 − お手本) の推定の結果。 `rival` は、自信がなく、隣の半音との間で迷うときだけ付く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransposeEstimate {
    Estimated {
        semitones: i32,
        confident: bool,
        rival: Option<TransposeRival>,
    },
    TooFewNotes,
}

/// 半音のずれの候補 1 つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransposeCandidate {
    pub semitones: i32,
    pub score: f64,
    /// 点数になったずれと semitones × 100 の差 (−50〜50)。 同点 (1e-9 以内) なら 0 に近いほう、負のほう
    pub offset_cents: i32,
}

/// 推定の結果と内訳。
#[derive(Debug, Clone, PartialEq)]
pub struct TransposeDetails {
    pub estimate: TransposeEstimate,
    /// 良い順の 12 個。 推定できないときは空
    pub candidates: Vec<TransposeCandidate>,
    /// 重み付きの中央値の差 (自分の歌 − お手本)。 推定できないときは None
    pub median_difference: Option<Cents>,
}

/// お手本と自分の歌の音符から、移調量を推定する。
///
/// 高さか長さが有限でない音符と、長さが 0 以下の音符は、数えない。 使える音符がどちらかで
/// 20 個に満たなければ「推定できない」。 同じ入力からは、音符を渡す順によらず、ビット単位で
/// 同じ結果を返す。
pub fn estimate_transpose_semitones(
    reference: &[TransposeNote],
    own: &[TransposeNote],
) -> TransposeEstimate {
    estimate_transpose_semitones_with_details(reference, own).estimate
}

/// `estimate_transpose_semitones` の結果と、内訳を返す。
pub fn estimate_transpose_semitones_with_details(
    reference: &[TransposeNote],
    own: &[TransposeNote],
) -> TransposeDetails {
    let reference = usable_notes(reference);
    let own = usable_notes(own);
    if reference.len() < MIN_NOTES || own.len() < MIN_NOTES {
        return TransposeDetails {
            estimate: TransposeEstimate::TooFewNotes,
            candidates: Vec::new(),
            median_difference: None,
        };
    }
    let difference = weighted_median(&own) - weighted_median(&reference);
    let correlations = correlations(&distribution(&reference), &distribution(&own));
    let candidates = ranked_candidates(&correlations, difference);
    let top = candidates[0];
    let confident = is_confident(
        top.score - candidates[1].score,
        distance_from(top.semitones, difference),
    );
    TransposeDetails {
        estimate: TransposeEstimate::Estimated {
            semitones: top.semitones,
            confident,
            rival: rival_of(&candidates, difference),
        },
        candidates,
        median_difference: Some(Cents(difference)),
    }
}

/// 使える音符を高さ、長さの順に並べ、長さを最長で割った列 (長さの合計があふれないように)。
fn usable_notes(notes: &[TransposeNote]) -> Vec<TransposeNote> {
    let mut usable: Vec<TransposeNote> = notes
        .iter()
        .filter(|note| note.center.0.is_finite() && note.seconds.is_finite() && note.seconds > 0.0)
        .copied()
        .collect();
    usable.sort_by(|a, b| {
        a.center
            .0
            .total_cmp(&b.center.0)
            .then(a.seconds.total_cmp(&b.seconds))
    });
    let longest = usable.iter().fold(0.0, |max, note| note.seconds.max(max));
    for note in &mut usable {
        note.seconds /= longest;
    }
    usable
}

/// 高さの順に並んだ音符の、長さで重み付けした高さの中央値 (セント)。 空なら 0.0。
fn weighted_median(notes: &[TransposeNote]) -> f64 {
    let total: f64 = notes.iter().map(|note| note.seconds).sum();
    let half = total / 2.0;
    let tolerance = total * HALF_WEIGHT_TOLERANCE;
    let mut passed = 0.0;
    let mut rest = notes.iter();
    while let Some(note) = rest.next() {
        passed += note.seconds;
        if passed > half + tolerance {
            return note.center.0;
        }
        if passed >= half - tolerance {
            let next = rest.next().unwrap_or(note);
            // 半分ずつを足す (大きな高さであふれないため)。
            return note.center.0 / 2.0 + next.center.0 / 2.0;
        }
    }
    0.0
}

/// 音符の高さを 1 周に畳んで長さで重み付けし、ガウス窓でならした分布。 平均を引いて二乗和を 1 に
/// そろえる (内積が相関係数になる)。 平らな分布はすべて 0。
fn distribution(notes: &[TransposeNote]) -> Vec<f64> {
    let mut weights = vec![0.0; BINS];
    for note in notes {
        let bin = note.center.0.round().rem_euclid(BINS as f64) as usize % BINS;
        weights[bin] += note.seconds;
    }
    let kernel: Vec<f64> = (0..=2 * KERNEL_REACH_CENTS)
        .map(|i| {
            let cents = i as f64 - KERNEL_REACH_CENTS as f64;
            (-0.5 * (cents / KERNEL_SIGMA_CENTS).powi(2)).exp()
        })
        .collect();
    let mut smoothed = vec![0.0; BINS];
    for (bin, &weight) in weights.iter().enumerate() {
        if weight == 0.0 {
            continue;
        }
        let first = bin + BINS - KERNEL_REACH_CENTS;
        for (offset, &gain) in kernel.iter().enumerate() {
            smoothed[(first + offset) % BINS] += weight * gain;
        }
    }

    let raw_energy: f64 = smoothed.iter().map(|value| value * value).sum();
    let mean = smoothed.iter().sum::<f64>() / BINS as f64;
    for value in &mut smoothed {
        *value -= mean;
    }
    let energy: f64 = smoothed.iter().map(|value| value * value).sum();
    if energy <= raw_energy * FLAT_ENERGY_RATIO {
        return vec![0.0; BINS];
    }
    let norm = energy.sqrt();
    for value in &mut smoothed {
        *value /= norm;
    }
    smoothed
}

/// お手本の分布を `shift` セント上へずらしたときの、自分の歌の分布との相関係数 (添字が `shift`)。
fn correlations(reference: &[f64], own: &[f64]) -> Vec<f64> {
    (0..BINS)
        .map(|shift| {
            own[shift..]
                .iter()
                .chain(&own[..shift])
                .zip(reference)
                .map(|(a, b)| a * b)
                .sum()
        })
        .collect()
}

/// 12 の半音のずれを、良い順に並べる。
fn ranked_candidates(correlations: &[f64], difference: f64) -> Vec<TransposeCandidate> {
    let mut remaining: Vec<TransposeCandidate> = (0..SEMITONE_CLASSES)
        .map(|class| {
            let (score, offset_cents) = semitone_score(correlations, class);
            TransposeCandidate {
                semitones: nearest_octave(class, difference),
                score,
                offset_cents,
            }
        })
        .collect();
    let mut ranked = Vec::with_capacity(remaining.len());
    while let Some(index) = best_candidate(&remaining, difference) {
        ranked.push(remaining.remove(index));
    }
    ranked
}

/// 半音のずれの前後の相関係数の最大と、その位置 (半音との差。 セント)。
fn semitone_score(correlations: &[f64], class: i32) -> (f64, i32) {
    let center = class * (BINS as i32 / SEMITONE_CLASSES);
    let at = |offset: i32| correlations[(center + offset).rem_euclid(BINS as i32) as usize];
    let offsets = -SEMITONE_REACH_CENTS..=SEMITONE_REACH_CENTS;
    let score = offsets.clone().map(at).fold(f64::NEG_INFINITY, f64::max);
    // 同じ大きさなら、並びで先の負のほうが残る。
    let offset_cents = offsets
        .filter(|&offset| at(offset) >= score - SCORE_TOLERANCE)
        .min_by_key(|offset| offset.abs())
        .unwrap_or(0);
    (score, offset_cents)
}

/// 移調量と中央値の差との離れ方 (セント)。
fn distance_from(semitones: i32, difference: f64) -> f64 {
    (f64::from(semitones) * 100.0 - difference).abs()
}

/// `class` (0〜11) の半音のずれになる移調量のうち、中央値の差に最も近いもの。
/// 同じ近さなら、0 に近いほう、負のほう。
fn nearest_octave(class: i32, difference: f64) -> i32 {
    let octaves = (MIN_SEMITONES..=MAX_SEMITONES)
        .filter(|semitones| semitones.rem_euclid(SEMITONE_CLASSES) == class);
    let nearest = octaves
        .clone()
        .map(|semitones| distance_from(semitones, difference))
        .fold(f64::INFINITY, f64::min);
    // 同じ大きさなら、並びで先の負のほうが残る。
    octaves
        .filter(|&semitones| {
            distance_from(semitones, difference) <= nearest + DISTANCE_TOLERANCE_CENTS
        })
        .min_by_key(|semitones| semitones.abs())
        .unwrap_or(class)
}

/// いちばん良い候補の位置。 点数が高いもののうち、中央値の差に近いもの、0 に近いもの、
/// 負のものの順に選ぶ。 空なら `None`。
fn best_candidate(candidates: &[TransposeCandidate], difference: f64) -> Option<usize> {
    let highest = candidates
        .iter()
        .map(|candidate| candidate.score)
        .fold(f64::NEG_INFINITY, f64::max);
    let tied = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.score >= highest - SCORE_TOLERANCE);
    let nearest = tied
        .clone()
        .map(|(_, candidate)| distance_from(candidate.semitones, difference))
        .fold(f64::INFINITY, f64::min);
    tied.filter(|(_, candidate)| {
        distance_from(candidate.semitones, difference) <= nearest + DISTANCE_TOLERANCE_CENTS
    })
    .min_by_key(|(_, candidate)| (candidate.semitones.abs(), candidate.semitones))
    .map(|(index, _)| index)
}

/// 良い順の候補 `candidates` と中央値の差 `difference` (セント) から、迷う相手を決める。
/// 付けるのは、自信がない理由が点数の差だけで、1 位の端数が 0 でなく、2 位が端数の符号の側の隣の半音 (範囲の中) のときだけ。
fn rival_of(candidates: &[TransposeCandidate], difference: f64) -> Option<TransposeRival> {
    let [top, second, ..] = candidates else {
        return None;
    };
    let neighbor = if top.offset_cents > 0 {
        top.semitones + 1
    } else {
        top.semitones - 1
    };
    let between_the_two = !has_clear_margin(top.score - second.score)
        && is_near_median(distance_from(top.semitones, difference))
        && top.offset_cents != 0
        && (MIN_SEMITONES..=MAX_SEMITONES).contains(&neighbor)
        && second.semitones == neighbor;
    between_the_two.then(|| TransposeRival {
        semitones: neighbor,
        percent: top.offset_cents.abs(),
    })
}

/// 1 位と 2 位の点数の差 `margin` と、答えと中央値の差との離れ方 `distance` (セント) が、
/// どちらも条件を満たすか。
fn is_confident(margin: f64, distance: f64) -> bool {
    has_clear_margin(margin) && is_near_median(distance)
}

/// 1 位と 2 位の点数の差が、「自信がある」とできるほどあるか。
fn has_clear_margin(margin: f64) -> bool {
    margin >= MIN_SCORE_MARGIN - SCORE_TOLERANCE
}

/// 答えと中央値の差との離れ方が、「自信がある」とできるほど小さいか。
fn is_near_median(distance: f64) -> bool {
    distance <= MAX_MEDIAN_DISTANCE_CENTS + DISTANCE_TOLERANCE_CENTS
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEPS: [f64; 24] = [
        0.0, 200.0, 400.0, 400.0, 200.0, 0.0, 700.0, 700.0, 900.0, 700.0, 400.0, 200.0, 0.0, 0.0,
        200.0, 400.0, 500.0, 400.0, 200.0, 0.0, -500.0, -300.0, 0.0, 0.0,
    ];

    fn note(center: f64, seconds: f64) -> TransposeNote {
        TransposeNote {
            center: Cents(center),
            seconds,
        }
    }

    /// 旋律のすべての高さに `cents` を足した列。
    fn shifted(cents: f64) -> Vec<TransposeNote> {
        STEPS
            .iter()
            .map(|step| note(6000.0 + step + cents, 0.5))
            .collect()
    }

    fn melody() -> Vec<TransposeNote> {
        shifted(0.0)
    }

    /// 6000 から 100 セント刻みの 24 個。
    fn chromatic(cents: f64) -> Vec<TransposeNote> {
        (0..24)
            .map(|i| note(6000.0 + 100.0 * f64::from(i) + cents, 0.5))
            .collect()
    }

    fn estimated(semitones: i32, confident: bool) -> TransposeEstimate {
        TransposeEstimate::Estimated {
            semitones,
            confident,
            rival: None,
        }
    }

    fn rival(semitones: i32, percent: i32) -> Option<TransposeRival> {
        Some(TransposeRival { semitones, percent })
    }

    /// 自信がなく、迷う相手がある推定値。
    fn unsure(semitones: i32, other: i32, percent: i32) -> TransposeEstimate {
        TransposeEstimate::Estimated {
            semitones,
            confident: false,
            rival: rival(other, percent),
        }
    }

    /// 1 位 (`top` 半音、点数 0.9、端数 `offset`) と、2 位 (`second` 半音、点数 `score`)。
    fn top_two(top: i32, offset: i32, second: i32, score: f64) -> [TransposeCandidate; 2] {
        let first = TransposeCandidate {
            semitones: top,
            score: 0.9,
            offset_cents: offset,
        };
        [first, candidate(second, score)]
    }

    fn details(reference: &[TransposeNote], own: &[TransposeNote]) -> TransposeDetails {
        estimate_transpose_semitones_with_details(reference, own)
    }

    fn semitones_of(estimate: TransposeEstimate) -> Option<i32> {
        match estimate {
            TransposeEstimate::Estimated { semitones, .. } => Some(semitones),
            TransposeEstimate::TooFewNotes => None,
        }
    }

    fn candidate(semitones: i32, score: f64) -> TransposeCandidate {
        TransposeCandidate {
            semitones,
            score,
            offset_cents: 0,
        }
    }

    /// `best_candidate` が選んだ候補の半音の数。
    fn best(candidates: &[TransposeCandidate], difference: f64) -> Option<i32> {
        best_candidate(candidates, difference)
            .and_then(|index| candidates.get(index))
            .map(|found| found.semitones)
    }

    #[test]
    fn the_estimate_is_own_minus_reference() {
        for (cents, semitones) in [
            (-1200.0, -12),
            (-300.0, -3),
            (-100.0, -1),
            (0.0, 0),
            (100.0, 1),
            (300.0, 3),
            (700.0, 7),
            (1200.0, 12),
        ] {
            assert_eq!(
                estimate_transpose_semitones(&melody(), &shifted(cents)),
                estimated(semitones, true),
                "{cents}"
            );
        }
    }

    #[test]
    fn the_estimate_stays_in_the_range() {
        for (cents, semitones, confident) in [
            (-2400.0, -24, true),
            (2400.0, 24, true),
            (2500.0, 13, false),
            (-2500.0, -13, false),
            (3000.0, 18, false),
            (-3000.0, -18, false),
        ] {
            assert_eq!(
                estimate_transpose_semitones(&melody(), &shifted(cents)),
                estimated(semitones, confident),
                "{cents}"
            );
        }
    }

    #[test]
    fn the_nearest_semitone_is_chosen() {
        for (cents, semitones) in [
            (49.0, 0),
            (50.0, 0),
            (51.0, 1),
            (-49.0, 0),
            (-50.0, 0),
            (-51.0, -1),
            (149.0, 1),
            (150.0, 1),
            (151.0, 2),
            (-149.0, -1),
            (-150.0, -1),
            (-151.0, -2),
        ] {
            let estimate = estimate_transpose_semitones(&melody(), &shifted(cents));
            assert_eq!(semitones_of(estimate), Some(semitones), "{cents}");
        }
    }

    #[test]
    fn the_offset_is_the_distance_from_the_semitone() {
        for (cents, expected) in [(330.0, (3, 30)), (-330.0, (-3, -30))] {
            let found = details(&melody(), &shifted(cents))
                .candidates
                .first()
                .map(|top| (top.semitones, top.offset_cents));
            assert_eq!(found, Some(expected), "{cents}");
        }
    }

    #[test]
    fn a_shift_near_the_middle_of_two_semitones_is_not_confident() {
        for (cents, expected) in [
            (0.0, estimated(0, true)),
            (20.0, estimated(0, true)),
            (-20.0, estimated(0, true)),
            (45.0, unsure(0, 1, 45)),
            (-45.0, unsure(0, -1, 45)),
        ] {
            assert_eq!(
                estimate_transpose_semitones(&melody(), &shifted(cents)),
                expected,
                "{cents}"
            );
        }
        for (cents, second) in [(45.0, 1), (-45.0, -1)] {
            let found = details(&melody(), &shifted(cents))
                .candidates
                .get(1)
                .map(|candidate| candidate.semitones);
            assert_eq!(found, Some(second), "{cents}");
        }
    }

    #[test]
    fn longer_notes_weigh_more() {
        for (unshifted_seconds, shifted_seconds, semitones) in [(0.1, 1.0, 3), (1.0, 0.1, 0)] {
            let own: Vec<TransposeNote> = [(0.0, unshifted_seconds), (300.0, shifted_seconds)]
                .iter()
                .flat_map(|&(cents, seconds)| {
                    shifted(cents)
                        .into_iter()
                        .map(move |n| TransposeNote { seconds, ..n })
                })
                .collect();
            let estimate = estimate_transpose_semitones(&melody(), &own);
            assert_eq!(semitones_of(estimate), Some(semitones), "{shifted_seconds}");
        }
    }

    #[test]
    fn the_order_of_the_notes_does_not_matter() {
        let reference = melody();
        let own: Vec<TransposeNote> = shifted(330.0)
            .into_iter()
            .zip(0..)
            .map(|(n, i)| TransposeNote {
                seconds: 0.1 + 0.07 * f64::from(i % 11) + 0.013 * f64::from(i),
                ..n
            })
            .collect();
        let expected = details(&reference, &own);
        assert_eq!(semitones_of(expected.estimate), Some(3));
        assert_eq!(details(&reference, &own), expected);

        let reversed = |notes: &[TransposeNote]| notes.iter().rev().copied().collect::<Vec<_>>();
        assert_eq!(details(&reversed(&reference), &reversed(&own)), expected);

        let rotated = |notes: &[TransposeNote]| {
            let mut notes = notes.to_vec();
            notes.rotate_left(7);
            notes
        };
        assert_eq!(details(&rotated(&reference), &rotated(&own)), expected);
    }

    #[test]
    fn equal_scores_are_decided_by_the_fixed_order() {
        for (cents, semitones, other) in [
            (0.0, 0, None),
            (300.0, 3, None),
            (-300.0, -3, None),
            // 端数はどちらも −50。 2 位が端数の側の隣になるのは、−250 のときだけ
            (250.0, 2, None),
            (-250.0, -2, rival(-3, 50)),
        ] {
            assert_eq!(
                estimate_transpose_semitones(&chromatic(0.0), &chromatic(cents)),
                TransposeEstimate::Estimated {
                    semitones,
                    confident: false,
                    rival: other,
                },
                "{cents}"
            );
        }
    }

    #[test]
    fn equal_offsets_are_the_nearest_to_zero_then_negative() {
        // ずれが半音の真ん中の歌は、どの半音も前後 50 セントの両端が同じ点数。
        let halfway = details(&chromatic(0.0), &chromatic(250.0));
        let offsets: Vec<i32> = halfway.candidates.iter().map(|c| c.offset_cents).collect();
        assert_eq!(offsets, vec![-50; 12]);

        let flat: Vec<TransposeNote> = (0..240)
            .map(|i| note(6000.0 + 5.0 * f64::from(i), 0.5))
            .collect();
        let offsets: Vec<i32> = details(&flat, &flat)
            .candidates
            .iter()
            .map(|c| c.offset_cents)
            .collect();
        assert_eq!(offsets, vec![0; 12]);
    }

    #[test]
    fn equal_candidates_follow_the_median_then_zero_then_negative() {
        for (pair, difference, semitones) in [
            ([(5, 0.5), (2, 0.5)], 200.0, 2),
            ([(-1, 0.5), (3, 0.5)], 100.0, -1),
            ([(-3, 0.5), (3, 0.5)], 0.0, -3),
            ([(3, 0.5), (-3, 0.5)], 0.0, -3),
            ([(5, 0.500_000_002), (2, 0.5)], 200.0, 5),
            ([(5, 0.500_000_000_5), (2, 0.5)], 200.0, 2),
        ] {
            let candidates = pair.map(|(semitones, score)| candidate(semitones, score));
            assert_eq!(best(&candidates, difference), Some(semitones), "{pair:?}");
        }
        assert_eq!(best_candidate(&[], 0.0), None);
    }

    #[test]
    fn the_octave_nearest_to_the_medians_is_chosen() {
        for (class, difference, semitones) in [
            (6, 0.0, -6),
            (0, 600.0, 0),
            (0, -600.0, 0),
            (0, 601.0, 12),
            (0, 1800.0, 12),
            (0, -1800.0, -12),
            (0, 9999.0, 24),
            (1, 2500.0, 13),
            (11, -100.0, -1),
        ] {
            assert_eq!(
                nearest_octave(class, difference),
                semitones,
                "{class} {difference}"
            );
        }
    }

    #[test]
    fn flat_distributions_do_not_break_the_estimate() {
        let flat: Vec<TransposeNote> = (0..240)
            .map(|i| note(6000.0 + 5.0 * f64::from(i), 0.5))
            .collect();
        for (reference, own) in [(&flat, &flat), (&flat, &melody()), (&melody(), &flat)] {
            let found = details(reference, own);
            let scores: Vec<f64> = found.candidates.iter().map(|c| c.score).collect();
            assert_eq!(scores, vec![0.0; 12]);
            assert!(matches!(
                found.estimate,
                TransposeEstimate::Estimated {
                    confident: false,
                    ..
                }
            ));
        }
        assert_eq!(
            estimate_transpose_semitones(&flat, &flat),
            estimated(0, false)
        );
    }

    #[test]
    fn too_few_notes_cannot_be_estimated() {
        let melody = melody();
        assert_eq!(
            estimate_transpose_semitones(&melody[..20], &melody[..20]),
            estimated(0, true)
        );
        for (reference_count, own_count) in [(19, 20), (20, 19), (0, 20), (20, 0), (0, 0)] {
            let found = details(&melody[..reference_count], &melody[..own_count]);
            assert_eq!(
                found,
                TransposeDetails {
                    estimate: TransposeEstimate::TooFewNotes,
                    candidates: Vec::new(),
                    median_difference: None,
                },
                "{reference_count} {own_count}"
            );
        }
    }

    #[test]
    fn a_confident_estimate_needs_both_conditions() {
        assert!(is_confident(0.10, 400.0));
        assert!(!is_confident(0.0999, 400.0));
        assert!(!is_confident(0.10, 400.1));
        // 0.9 − 0.8 は 0.1 よりわずかに小さい。
        assert!(is_confident(0.9 - 0.8, 0.0));
    }

    #[test]
    fn the_distance_limit_has_a_small_slack() {
        assert!(is_confident(0.10, 400.000_000_5));
        assert!(!is_confident(0.10, 400.000_002));
    }

    #[test]
    fn the_rival_needs_only_the_margin_to_be_short() {
        // (2 位の点数, 中央値の差, 相手)。 1 位は 0 半音 (点数 0.9、端数 +30)、2 位は +1 半音
        for (score, difference, expected) in [
            // 点数の差が 0.0999 と 0.10
            (0.8001, 0.0, rival(1, 30)),
            (0.8, 0.0, None),
            // 中央値の差との離れ方が 400 と 400.1 セント
            (0.8001, 400.0, rival(1, 30)),
            (0.8001, 400.1, None),
            (0.8001, -400.0, rival(1, 30)),
            (0.8001, -400.1, None),
            // 点数の差は足りていて、離れ方だけが外れる
            (0.5, 400.1, None),
        ] {
            assert_eq!(
                rival_of(&top_two(0, 30, 1, score), difference),
                expected,
                "{score} {difference}"
            );
        }
        assert_eq!(rival_of(&[], 0.0), None);
    }

    #[test]
    fn the_rival_share_is_the_size_of_the_offset() {
        // (端数, 2 位の値, 相手)。 1 位は 0 半音
        for (offset, second, expected) in [
            (1, 1, rival(1, 1)),
            (-1, -1, rival(-1, 1)),
            (30, 1, rival(1, 30)),
            (-30, -1, rival(-1, 30)),
            (50, 1, rival(1, 50)),
            (-50, -1, rival(-1, 50)),
            (0, 1, None),
            (0, -1, None),
        ] {
            assert_eq!(
                rival_of(&top_two(0, offset, second, 0.8001), 0.0),
                expected,
                "{offset} {second}"
            );
        }
    }

    #[test]
    fn the_rival_is_the_neighbor_on_the_side_of_the_offset() {
        // (端数, 2 位の値)。 1 位は 0 半音
        for (offset, second) in [
            // 5 度違い
            (30, 7),
            (-30, -5),
            // 端数と反対の側の隣
            (30, -1),
            (-30, 1),
            // 隣と同じ音名で、オクターブが違う
            (30, 13),
            (30, -11),
            (-30, 11),
        ] {
            assert_eq!(
                rival_of(&top_two(0, offset, second, 0.8001), 0.0),
                None,
                "{offset} {second}"
            );
        }
    }

    #[test]
    fn a_neighbor_outside_the_range_is_not_a_rival() {
        // (1 位の値, 端数, 2 位の値, 相手)
        for (top, offset, second, expected) in [
            (-24, -30, -25, None),
            (-24, 30, -23, rival(-23, 30)),
            (24, 30, 25, None),
            (24, -30, 23, rival(23, 30)),
        ] {
            let difference = f64::from(top) * 100.0;
            assert_eq!(
                rival_of(&top_two(top, offset, second, 0.8001), difference),
                expected,
                "{top} {offset}"
            );
        }
    }

    #[test]
    fn a_song_between_two_semitones_has_the_rival_of_its_side() {
        for (cents, expected) in [
            (45.0, unsure(0, 1, 45)),
            (-45.0, unsure(0, -1, 45)),
            (245.0, unsure(2, 3, 45)),
            (-255.0, unsure(-3, -2, 45)),
            (-300.0, estimated(-3, true)),
        ] {
            assert_eq!(
                estimate_transpose_semitones(&melody(), &shifted(cents)),
                expected,
                "{cents}"
            );
        }
        assert_eq!(
            estimate_transpose_semitones(&melody()[..19], &shifted(45.0)),
            TransposeEstimate::TooFewNotes
        );
    }

    #[test]
    fn the_kernel_width_sets_the_score_of_the_neighboring_semitones() {
        // 手計算: 窓の自己相関は 50 セント離れて e^(−1) = 0.368、平均を引く補正で約 0.317
        // (標準偏差 20 セントなら約 0.160)。
        let notes = vec![note(6000.0, 0.5); 20];
        let candidates = details(&notes, &notes).candidates;
        for semitones in [1, -1] {
            let score = candidates
                .iter()
                .find(|found| found.semitones == semitones)
                .map(|found| found.score);
            assert!(
                score.is_some_and(|score| (score - 0.317).abs() <= 0.001),
                "{semitones}: {score:?}"
            );
        }
    }

    #[test]
    fn an_unclear_octave_is_not_confident() {
        for (highest_raised, semitones, confident, median) in
            [(6000.0, 0, false, 500.0), (6200.0, 12, true, 850.0)]
        {
            let own: Vec<TransposeNote> = melody()
                .into_iter()
                .map(|n| {
                    if n.center.0 <= highest_raised {
                        note(n.center.0 + 1200.0, n.seconds)
                    } else {
                        n
                    }
                })
                .collect();
            let found = details(&melody(), &own);
            assert_eq!(found.estimate, estimated(semitones, confident), "{median}");
            assert_eq!(found.median_difference, Some(Cents(median)));
        }
    }

    #[test]
    fn the_weighted_median_averages_at_exactly_half() {
        for (notes, expected) in [
            (vec![(0.0, 1.0), (100.0, 1.0)], 50.0),
            (vec![(0.0, 1.0), (100.0, 1.0), (200.0, 1.0)], 100.0),
            (vec![(0.0, 1.0), (100.0, 3.0)], 100.0),
            (vec![(0.0, 2.0), (100.0, 1.0), (300.0, 1.0)], 50.0),
        ] {
            let notes: Vec<TransposeNote> = notes
                .iter()
                .map(|&(center, seconds)| note(center, seconds))
                .collect();
            assert_eq!(weighted_median(&notes), expected, "{notes:?}");
        }
    }

    #[test]
    fn huge_pitches_do_not_overflow_the_median() {
        let notes = [note(1e308, 1.0), note(1e308, 1.0)];
        assert_eq!(weighted_median(&notes), 1e308);
    }

    #[test]
    fn the_half_weight_has_a_slack_relative_to_the_total() {
        // 余裕は合計の 1e-9 倍。 半分からのずれは、2 つの長さの差の半分。
        for (first, second, expected) in [
            (1.0, 1.000_000_002, 50.0),
            (1.000_000_002, 1.0, 50.0),
            (1.0, 1.000_000_008, 100.0),
            (1.000_000_008, 1.0, 0.0),
            // 合計が大きければ、余裕も大きい。
            (1_000.0, 1_000.000_002, 50.0),
        ] {
            let notes = [note(0.0, first), note(100.0, second)];
            assert_eq!(weighted_median(&notes), expected, "{first} {second}");
        }
    }

    #[test]
    fn unusable_notes_are_ignored() {
        let unusable = [
            note(f64::NAN, 0.5),
            note(f64::INFINITY, 0.5),
            note(6100.0, f64::NAN),
            note(6100.0, f64::INFINITY),
            note(6100.0, 0.0),
            note(6100.0, -1.0),
        ];
        let with_unusable = |notes: &[TransposeNote]| [&unusable, notes, &unusable].concat();

        let expected = details(&melody(), &melody());
        assert_eq!(expected.estimate, estimated(0, true));
        assert_eq!(
            details(&with_unusable(&melody()), &with_unusable(&melody())),
            expected
        );

        let few = with_unusable(&melody()[..19]);
        assert_eq!(
            estimate_transpose_semitones(&few, &melody()),
            TransposeEstimate::TooFewNotes
        );
        assert_eq!(
            estimate_transpose_semitones(&melody(), &few),
            TransposeEstimate::TooFewNotes
        );
    }

    #[test]
    fn a_single_pitch_song_is_compared_by_its_pitch() {
        let reference = vec![note(6000.0, 0.5); 20];
        let own = vec![note(6300.0, 0.5); 20];
        let estimate = estimate_transpose_semitones(&reference, &own);
        assert_eq!(semitones_of(estimate), Some(3));
    }

    #[test]
    fn huge_lengths_stay_finite() {
        let huge = |notes: Vec<TransposeNote>| {
            notes
                .into_iter()
                .map(|n| note(n.center.0, 1e308))
                .collect::<Vec<_>>()
        };
        let found = details(&huge(melody()), &huge(shifted(300.0)));
        assert_eq!(semitones_of(found.estimate), Some(3));
        assert_eq!(found.candidates.len(), 12);
        assert!(found.candidates.iter().all(|c| c.score.is_finite()));
    }
}
