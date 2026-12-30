//! 原曲を窓に分け、窓ごとに、カラオケで合う位置の候補を求める。

use crate::AnalysisProgress;

use super::chroma::Chroma;
use super::parallel::map_in_chunks;
use super::tuning::{
    CANDIDATE_MAX, CANDIDATE_RELATIVE_MIN, CANDIDATE_SCORE_MIN, CHROMA_FRAME_SECONDS,
    COARSE_FRAMES, RATIO_LIMIT, RATIO_STEPS, WINDOW_FRAMES, WINDOW_HOP_FRAMES,
    WINDOW_MIN_ACTIVE_FRAMES, WINDOW_MIN_LAST_HOP_FRAMES,
};

/// 探索を区切る窓の数。 区切りごとにキャンセルを確かめ、進捗を報告する。
const CHUNK_WINDOWS: usize = 8;
/// 候補の間隔を比べるときの、位置の丸めの誤差の許し (秒)。
const POSITION_ROUNDING: f64 = 1e-9;

/// 原曲の窓。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Window {
    /// 始まりの、原曲の音高クラスのフレーム。
    pub(crate) start: usize,
    /// 窓の中央の、原曲の秒。
    pub(crate) center: f64,
}

/// 窓を当てる位置の候補。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Candidate {
    /// 窓の番号。
    pub(crate) window: usize,
    /// 窓の中央に当たる、カラオケの秒。
    pub(crate) position: f64,
    /// 速さの比 (カラオケの時間 ÷ 原曲の時間)。
    pub(crate) ratio: f64,
    /// 似ている度合い (−1 以上 1 以下)。
    pub(crate) score: f64,
}

/// 長さ `frames` の原曲の窓。
pub(crate) fn windows_of(frames: usize) -> Vec<Window> {
    let Some(last) = frames.checked_sub(WINDOW_FRAMES) else {
        return Vec::new();
    };
    let mut starts: Vec<usize> = (0..=last).step_by(WINDOW_HOP_FRAMES).collect();
    // 曲の終わりにちょうど終わる窓。 直前の窓に近いと、位置の 0.1 秒の刻みで進みの比が範囲を外れ、
    // 直前の窓が続きから抜けるので、足さない
    if starts
        .last()
        .is_some_and(|&start| last - start >= WINDOW_MIN_LAST_HOP_FRAMES)
    {
        starts.push(last);
    }
    starts
        .into_iter()
        .map(|start| Window {
            start,
            center: (start + WINDOW_FRAMES / 2) as f64 * CHROMA_FRAME_SECONDS,
        })
        .collect()
}

/// 音名の回転 (原曲の音名 `c` が、カラオケの音名 `(c + r) % 12` に当たる `r`) を、曲全体で 1 つ
/// 決める。 キャンセルなら `None`。
///
/// 粗い列で、回転ごとに、窓の一番高い度合いの合計を比べる。 同じ合計なら小さい回転。 進捗は 0.0 から
/// 1.0 を報告する。
pub(crate) fn choose_rotation(
    song: &Chroma,
    karaoke: &Chroma,
    windows: &[Window],
    progress: &dyn AnalysisProgress,
) -> Option<usize> {
    let coarse_song = coarse(song);
    let coarse_karaoke = coarse(karaoke);
    let best_of_windows = map_in_chunks(
        windows.len(),
        CHUNK_WINDOWS,
        progress,
        || (),
        |(), index| {
            let window = &windows[index];
            let mut best = [0.0_f64; 12];
            if active_frames(song, window) < WINDOW_MIN_ACTIVE_FRAMES {
                return best;
            }
            let first = window.start / COARSE_FRAMES;
            let range = first..first + WINDOW_FRAMES / COARSE_FRAMES;
            let active = coarse_song.active[range.clone()]
                .iter()
                .filter(|active| **active)
                .count()
                .max(1);
            for (rotation, slot) in best.iter_mut().enumerate() {
                let found = search_positions(
                    &coarse_song.frames[range.clone()],
                    &coarse_karaoke.frames,
                    rotation,
                );
                let sum = found.iter().map(|(sum, _)| *sum).fold(0.0, f32::max);
                *slot = f64::from(sum) / active as f64;
            }
            best
        },
    )?;
    // 番号の順に 1 スレッドで足す
    let mut totals = [0.0_f64; 12];
    for best in best_of_windows {
        for (total, score) in totals.iter_mut().zip(best) {
            *total += score;
        }
    }
    let mut chosen = 0;
    for (rotation, total) in totals.iter().enumerate() {
        if *total > totals[chosen] {
            chosen = rotation;
        }
    }
    Some(chosen)
}

/// 窓ごとの候補を、度合いの高い順に返す。 添字は窓。 キャンセルなら `None`。
///
/// 無音でないフレームが窓の半分に満たない窓は、候補を持たない。 進捗は 0.0 から 1.0 を報告する。
pub(crate) fn window_candidates(
    song: &Chroma,
    karaoke: &Chroma,
    windows: &[Window],
    rotation: usize,
    beat_seconds: f64,
    progress: &dyn AnalysisProgress,
) -> Option<Vec<Vec<Candidate>>> {
    map_in_chunks(
        windows.len(),
        CHUNK_WINDOWS,
        progress,
        || (),
        |(), index| {
            let window = &windows[index];
            let active = active_frames(song, window);
            if active < WINDOW_MIN_ACTIVE_FRAMES {
                return Vec::new();
            }
            let frames = &song.frames[window.start..window.start + WINDOW_FRAMES];
            let reach = reach_of(WINDOW_FRAMES) as f64;
            let all = search_positions(frames, &karaoke.frames, rotation)
                .into_iter()
                .enumerate()
                .map(|(slot, (sum, ratio))| Candidate {
                    window: index,
                    position: (slot as f64 - reach) * CHROMA_FRAME_SECONDS,
                    ratio,
                    score: f64::from(sum) / active as f64,
                })
                .collect();
            select_candidates(all, beat_seconds)
        },
    )
}

/// 窓の中の、無音でないフレームの数。
fn active_frames(song: &Chroma, window: &Window) -> usize {
    song.active[window.start..window.start + WINDOW_FRAMES]
        .iter()
        .filter(|active| **active)
        .count()
}

/// 速さの比。 1.0 に近い順なので、同じ度合いなら 1.0 に近い比が残る。
fn speed_ratios() -> Vec<f64> {
    let mut steps: Vec<i32> = (-RATIO_STEPS..=RATIO_STEPS).collect();
    steps.sort_by_key(|step| step.abs());
    steps
        .into_iter()
        .map(|step| (f64::from(step) / f64::from(RATIO_STEPS) * RATIO_LIMIT.ln()).exp())
        .collect()
}

/// 長さ `length` の窓が、中央から届くカラオケのフレームの数の上限。
fn reach_of(length: usize) -> usize {
    (RATIO_LIMIT * length as f64 / 2.0).ceil() as usize
}

/// 窓 `window` を、`karaoke` のすべての位置に、すべての速さの比で当てる。 位置ごとに、フレームの内積の
/// 和の一番高い値と、その比を返す。 添字 `j` は、窓の中央がカラオケのフレーム `j − reach_of(長さ)` の
/// 始まりに当たる位置。 カラオケの外は 0 として足す。
fn search_positions(
    window: &[[f32; 12]],
    karaoke: &[[f32; 12]],
    rotation: usize,
) -> Vec<(f32, f64)> {
    let (length, columns) = (window.len(), karaoke.len());
    let reach = reach_of(length);
    // 内積の表。 行は窓のフレーム、列はカラオケのフレーム
    let mut table = Vec::with_capacity(length * columns);
    for frame in window {
        let shifted: [f32; 12] = std::array::from_fn(|c| frame[(c + 12 - rotation) % 12]);
        table.extend(
            karaoke
                .iter()
                .map(|other| shifted.iter().zip(other).map(|(a, b)| a * b).sum::<f32>()),
        );
    }
    let mut best = vec![(f32::NEG_INFINITY, 1.0); columns + 2 * reach];
    let mut sums = vec![0.0_f32; columns + 2 * reach];
    for ratio in speed_ratios() {
        sums.fill(0.0);
        for row in 0..length {
            // 位置がカラオケのフレーム `p` の始まりのとき、窓のフレーム `row` の真ん中が入るフレームは
            // `p + offset`
            let offset = (ratio * (row as f64 + 0.5 - length as f64 / 2.0)).floor() as isize;
            let first = (reach as isize - offset) as usize;
            let values = &table[row * columns..(row + 1) * columns];
            for (sum, value) in sums[first..first + columns].iter_mut().zip(values) {
                *sum += value;
            }
        }
        for (slot, sum) in best.iter_mut().zip(&sums) {
            if *sum > slot.0 {
                *slot = (*sum, ratio);
            }
        }
    }
    best
}

/// 位置の全部の候補から、残すものを度合いの高い順に選ぶ。
fn select_candidates(mut all: Vec<Candidate>, beat_seconds: f64) -> Vec<Candidate> {
    // 安定な並べ替えなので、同じ度合いなら、渡された順 (位置の小さい順) になる
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let Some(best) = all.first().map(|candidate| candidate.score) else {
        return Vec::new();
    };
    let lowest = CANDIDATE_SCORE_MIN.max(CANDIDATE_RELATIVE_MIN * best);
    let mut chosen: Vec<Candidate> = Vec::new();
    for candidate in all {
        if chosen.len() == CANDIDATE_MAX || candidate.score < lowest {
            break;
        }
        let apart = |other: &Candidate| {
            (other.position - candidate.position).abs() >= beat_seconds - POSITION_ROUNDING
        };
        if chosen.iter().all(apart) {
            chosen.push(candidate);
        }
    }
    chosen
}

/// `COARSE_FRAMES` フレームずつ平均し、長さ 1 にそろえ直した、粗い列。 無音のフレームは平均に入れず、
/// 有音が 1 つもなければ無音。
fn coarse(chroma: &Chroma) -> Chroma {
    let (frames, active) = chroma
        .frames
        .chunks(COARSE_FRAMES)
        .zip(chroma.active.chunks(COARSE_FRAMES))
        .map(|(frames, active)| {
            let mut sum = [0.0_f32; 12];
            // 無音のフレームはすべて 0 なので、足しても変わらない
            for frame in frames {
                sum.iter_mut().zip(frame).for_each(|(s, x)| *s += x);
            }
            let length = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
            if active.contains(&true) && length > 0.0 {
                (sum.map(|x| x / length), true)
            } else {
                ([0.0; 12], false)
            }
        })
        .unzip();
    Chroma { frames, active }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::test_support::{CancelAfterReport, Cancelled, NoProgress, Recording};
    use crate::song_alignment::chroma::chroma_of;

    /// 平均を引いて、長さを 1 にする。
    fn unit(mut values: [f32; 12]) -> [f32; 12] {
        let mean = values.iter().sum::<f32>() / 12.0;
        values.iter_mut().for_each(|x| *x -= mean);
        let length = values.iter().map(|x| x * x).sum::<f32>().sqrt();
        values.map(|x| x / length)
    }

    fn sounding(frames: Vec<[f32; 12]>) -> Chroma {
        let active = vec![true; frames.len()];
        Chroma { frames, active }
    }

    /// 乱数の音名の列。 すべて有音。
    fn random_chroma(seed: u64, frames: usize) -> Chroma {
        let values = vox_testkit::noise(seed, 1.0, frames * 12);
        let (chunks, _) = values.as_chunks::<12>();
        sounding(chunks.iter().map(|chunk| unit(*chunk)).collect())
    }

    /// 音名を `rotation` だけ上げた列。
    fn rotated(chroma: &Chroma, rotation: usize) -> Chroma {
        Chroma {
            frames: chroma
                .frames
                .iter()
                .map(|frame| std::array::from_fn(|c| frame[(c + 12 - rotation) % 12]))
                .collect(),
            active: chroma.active.clone(),
        }
    }

    fn concat(parts: &[&Chroma]) -> Chroma {
        Chroma {
            frames: parts.iter().flat_map(|p| p.frames.clone()).collect(),
            active: parts.iter().flat_map(|p| p.active.clone()).collect(),
        }
    }

    fn part(chroma: &Chroma, range: std::ops::Range<usize>) -> Chroma {
        Chroma {
            frames: chroma.frames[range.clone()].to_vec(),
            active: chroma.active[range].to_vec(),
        }
    }

    fn rotation_of(song: &Chroma, karaoke: &Chroma) -> Option<usize> {
        choose_rotation(song, karaoke, &windows_of(song.frames.len()), &NoProgress)
    }

    fn candidates_of(song: &Chroma, karaoke: &Chroma, beat_seconds: f64) -> Vec<Vec<Candidate>> {
        let windows = windows_of(song.frames.len());
        window_candidates(song, karaoke, &windows, 0, beat_seconds, &NoProgress).unwrap_or_default()
    }

    #[test]
    fn windows_are_placed_every_fifty_frames_and_one_ends_at_the_end() {
        let starts = |frames| {
            windows_of(frames)
                .iter()
                .map(|w| w.start)
                .collect::<Vec<_>>()
        };
        assert_eq!(starts(300), vec![0, 50, 100]);
        assert_eq!(starts(320), vec![0, 50, 100, 120]);
        assert_eq!(starts(200), vec![0]);
        assert_eq!(starts(199), Vec::<usize>::new());
    }

    #[test]
    fn the_window_at_the_end_is_added_only_a_second_or_more_after_the_previous_one() {
        let starts = |frames| {
            windows_of(frames)
                .iter()
                .map(|w| w.start)
                .collect::<Vec<_>>()
        };
        assert_eq!(starts(309), vec![0, 50, 100]);
        assert_eq!(starts(310), vec![0, 50, 100, 110]);
    }

    #[test]
    fn the_center_of_a_window_is_the_middle_of_its_twenty_seconds() {
        let centers: Vec<f64> = windows_of(320).iter().map(|w| w.center).collect();
        assert_eq!(centers, vec![10.0, 15.0, 20.0, 22.0]);
    }

    #[test]
    fn coarse_frames_average_the_sounding_frames_of_every_four() {
        let note = |class: usize| {
            let mut values = [0.0; 12];
            values[class] = 1.0;
            unit(values)
        };
        let silent = [0.0; 12];
        let found = coarse(&Chroma {
            frames: vec![
                note(0),
                note(4),
                silent,
                silent,
                silent,
                silent,
                silent,
                silent,
                note(7),
            ],
            active: vec![true, true, false, false, false, false, false, false, true],
        });
        assert_eq!(found.active, vec![true, false, true]);
        // (C + E) の平均を長さ 1 にする
        let mut expected = [-0.129_099_4_f32; 12];
        expected[0] = 0.645_497_2;
        expected[4] = 0.645_497_2;
        for (value, expected) in found.frames[0].iter().zip(expected) {
            assert!((value - expected).abs() < 1e-6, "{:?}", found.frames[0]);
        }
        assert_eq!(found.frames[1], silent);
        for (value, expected) in found.frames[2].iter().zip(note(7)) {
            assert!((value - expected).abs() < 1e-6, "{:?}", found.frames[2]);
        }
    }

    #[test]
    fn the_rotation_of_a_rotated_and_shifted_karaoke_is_found() {
        let song = random_chroma(1, 400);
        for rotation in 0..12 {
            let karaoke = concat(&[&random_chroma(2, 37), &rotated(&song, rotation)]);
            assert_eq!(rotation_of(&song, &karaoke), Some(rotation));
        }
    }

    #[test]
    fn the_smaller_rotation_is_chosen_when_the_sums_are_equal() {
        // 6 半音ごとに同じ値の列は、回転 2 と 8 が同じ度合いになる
        let mut song = random_chroma(3, 300);
        for frame in &mut song.frames {
            *frame = unit(std::array::from_fn(|c| frame[c % 6]));
        }
        assert_eq!(rotation_of(&song, &rotated(&song, 8)), Some(2));
    }

    #[test]
    fn the_rotation_is_chosen_by_the_sum_over_all_the_windows() {
        // 最初の窓だけは回転 3 に、後ろの多くの窓は回転 5 に合う
        let song = random_chroma(4, 1000);
        let karaoke = concat(&[
            &rotated(&part(&song, 0..200), 3),
            &rotated(&part(&song, 200..1000), 5),
        ]);
        assert_eq!(rotation_of(&song, &karaoke), Some(5));
    }

    #[test]
    fn a_shifted_karaoke_is_found_at_the_shift_with_a_ratio_of_one() {
        let song = random_chroma(5, 400);
        let karaoke = concat(&[&random_chroma(6, 37), &song]);
        let found = candidates_of(&song, &karaoke, 0.5);
        assert_eq!(found.len(), 5);
        for (index, candidates) in found.iter().enumerate() {
            let best = candidates.first().copied();
            let center = 10.0 + 5.0 * index as f64;
            assert!(
                best.is_some_and(|c| c.window == index
                    && (c.position - (center + 3.7)).abs() < 0.05
                    && c.ratio == 1.0
                    && c.score >= 0.99),
                "{index}: {best:?}"
            );
        }
    }

    #[test]
    fn the_rotation_is_applied_to_the_candidates() {
        let song = random_chroma(7, 200);
        let karaoke = rotated(&song, 5);
        let best = |rotation| {
            let windows = windows_of(200);
            window_candidates(&song, &karaoke, &windows, rotation, 0.5, &NoProgress)
                .and_then(|found| found.first()?.first().copied())
        };
        assert!(best(5).is_some_and(|c| c.score >= 0.99), "{:?}", best(5));
        assert!(best(7).is_none_or(|c| c.score < 0.5), "{:?}", best(7));
    }

    #[test]
    fn the_middle_of_each_window_frame_decides_its_karaoke_frame() {
        // 中央がカラオケのフレーム 20、比 1.25 のとき、窓のフレーム i の真ん中 (i + 0.5) は、
        // 下のフレームに入る
        let window = random_chroma(18, 10);
        let mut karaoke = vec![[0.0; 12]; 40];
        let positions = [14, 15, 16, 18, 19, 20, 21, 23, 24, 25];
        for (frame, position) in window.frames.iter().zip(positions) {
            karaoke[position] = *frame;
        }
        let found = search_positions(&window.frames, &karaoke, 0);
        // 添字 27 は、中央がフレーム 20 の位置 (窓の届くフレームは 7)
        assert!(
            found.get(27).is_some_and(|(sum, _)| *sum > 9.99),
            "{:?}",
            found.get(27)
        );
    }

    #[test]
    fn a_stretched_karaoke_is_found_with_its_ratio() {
        let song = random_chroma(8, 600);
        for ratio in [0.80, 1.25] {
            let length = (600.0 * ratio) as usize;
            let karaoke = sounding(
                (0..length)
                    .map(|k| song.frames[((k as f64 + 0.5) / ratio) as usize])
                    .collect(),
            );
            let found = candidates_of(&song, &karaoke, 0.5);
            assert_eq!(found.len(), 9);
            for (index, candidates) in found.iter().enumerate() {
                let best = candidates.first().copied();
                let center = 10.0 + 5.0 * index as f64;
                assert!(
                    best.is_some_and(|c| (c.ratio / ratio - 1.0).abs() < 0.021
                        && (c.position - center * ratio).abs() < 0.2),
                    "比 {ratio}、窓 {index}: {best:?}"
                );
            }
        }
    }

    #[test]
    fn the_ratio_closest_to_one_is_kept_when_the_scores_are_equal() {
        // 同じ音が続く曲は、どの比でも同じ度合いになる
        let song = sounding(vec![random_chroma(9, 1).frames[0]; 200]);
        let karaoke = sounding(vec![song.frames[0]; 600]);
        let found = candidates_of(&song, &karaoke, 0.5);
        // 中央が 12.5 秒以上の位置は、どの比でも窓がカラオケに収まる
        let inside: Vec<Candidate> = found
            .iter()
            .flatten()
            .filter(|c| c.position >= 12.5)
            .copied()
            .collect();
        assert!(!inside.is_empty(), "{found:?}");
        assert!(inside.iter().all(|c| c.ratio == 1.0), "{inside:?}");
    }

    #[test]
    fn frames_outside_the_karaoke_count_as_zero() {
        // カラオケは、原曲の最初の 5 秒がない
        let song = random_chroma(10, 200);
        let found = candidates_of(&song, &part(&song, 50..200), 0.5);
        let best = found.first().and_then(|candidates| candidates.first());
        assert!(
            best.is_some_and(|c| (c.position - 5.0).abs() < 0.05 && (c.score - 0.75).abs() < 0.01),
            "{best:?}"
        );
    }

    #[test]
    fn a_window_needs_at_least_half_of_its_frames_sounding() {
        // 無音のフレームは 0。 有音のフレームだけで割るので、合えば度合いは 1
        let candidates_with = |sounding_frames: usize| {
            let mut song = random_chroma(11, 200);
            for index in sounding_frames..200 {
                song.frames[index] = [0.0; 12];
                song.active[index] = false;
            }
            candidates_of(&song, &song.clone(), 0.5)
        };
        let enough = candidates_with(100);
        let best = enough.first().and_then(|candidates| candidates.first());
        assert!(best.is_some_and(|c| c.score > 0.99), "{best:?}");
        assert_eq!(candidates_with(99), vec![Vec::new()]);
    }

    #[test]
    fn a_window_with_less_than_half_of_its_frames_sounding_does_not_choose_the_rotation() {
        let rotation_with = |sounding_frames: usize| {
            let mut song = random_chroma(11, 200);
            for index in sounding_frames..200 {
                song.frames[index] = [0.0; 12];
                song.active[index] = false;
            }
            rotation_of(&song, &rotated(&song, 5))
        };
        assert_eq!(rotation_with(100), Some(5));
        assert_eq!(rotation_with(99), Some(0));
    }

    #[test]
    fn every_two_candidates_are_at_least_a_beat_apart() {
        // 30 フレーム (3 秒) で繰り返す列は、合う位置が多い
        let pattern = random_chroma(12, 30);
        let song = sounding((0..200).map(|i| pattern.frames[i % 30]).collect());
        let karaoke = sounding((0..600).map(|i| pattern.frames[i % 30]).collect());
        for beat in [0.5, 4.0] {
            let found = candidates_of(&song, &karaoke, beat);
            let candidates = found.first().cloned().unwrap_or_default();
            assert!(candidates.len() >= 5, "{beat}: {}", candidates.len());
            for (i, a) in candidates.iter().enumerate() {
                for b in &candidates[i + 1..] {
                    assert!((a.position - b.position).abs() > beat - 1e-6, "{a:?} {b:?}");
                    assert!(a.score >= b.score, "{a:?} {b:?}");
                }
            }
        }
    }

    fn candidate(frame: usize, score: f64) -> Candidate {
        Candidate {
            window: 0,
            position: frame as f64 * 0.1,
            ratio: 1.0,
            score,
        }
    }

    fn scores(all: Vec<Candidate>, beat_seconds: f64) -> Vec<f64> {
        select_candidates(all, beat_seconds)
            .iter()
            .map(|c| c.score)
            .collect()
    }

    #[test]
    fn a_candidate_exactly_a_beat_away_is_kept_and_a_closer_one_is_not() {
        // 137 と 142 フレームは 0.5 秒 (丸めで、わずかに短くなる値を含む)
        for first in 0..300 {
            let apart = |frames| {
                let all = vec![candidate(first, 0.9), candidate(first + frames, 0.8)];
                scores(all, 0.5).len()
            };
            assert_eq!(apart(5), 2, "{first}");
            assert_eq!(apart(4), 1, "{first}");
        }
    }

    #[test]
    fn candidates_below_the_score_or_the_ratio_to_the_best_are_dropped() {
        // 最高が 0.25 なら、0.7 倍は 0.175 なので、下限は 0.2
        let low = vec![
            candidate(0, 0.19),
            candidate(100, 0.25),
            candidate(200, 0.2),
        ];
        assert_eq!(scores(low, 0.5), vec![0.25, 0.2]);
        // 最高が 1.0 なら、下限は 0.7
        let high = vec![
            candidate(0, 0.699),
            candidate(100, 1.0),
            candidate(200, 0.701),
        ];
        assert_eq!(scores(high, 0.5), vec![1.0, 0.701]);
        assert_eq!(scores(vec![candidate(0, 0.19)], 0.5), Vec::<f64>::new());
        assert_eq!(scores(Vec::new(), 0.5), Vec::<f64>::new());
    }

    #[test]
    fn at_most_twenty_four_candidates_with_the_highest_scores_are_kept() {
        let all: Vec<Candidate> = (0..30)
            .map(|i| candidate(i * 100, 0.8 + 0.005 * i as f64))
            .collect();
        let kept = select_candidates(all, 0.5);
        assert_eq!(kept.len(), 24);
        assert_eq!(kept.first().map(|c| c.position), Some(290.0));
        assert_eq!(kept.last().map(|c| c.position), Some(60.0));
    }

    #[test]
    fn very_different_lengths_do_not_read_outside_the_series() {
        let long = random_chroma(13, 6000);
        let short = part(&long, 5000..5200);
        // 原曲が 10 分、カラオケが 20 秒
        assert_eq!(rotation_of(&long, &short), Some(0));
        let found = candidates_of(&long, &short, 0.5);
        assert_eq!(found.len(), 117);
        let best = found.get(100).and_then(|candidates| candidates.first());
        assert!(
            best.is_some_and(|c| (c.position - 10.0).abs() < 0.05 && c.score > 0.99),
            "{best:?}"
        );
        // 原曲が 20 秒、カラオケが 10 分
        assert_eq!(rotation_of(&short, &long), Some(0));
        let found = candidates_of(&short, &long, 0.5);
        let best = found.first().and_then(|candidates| candidates.first());
        assert!(
            best.is_some_and(|c| (c.position - 510.0).abs() < 0.05 && c.score > 0.99),
            "{best:?}"
        );
        // 空のカラオケ
        let empty = Chroma::default();
        assert_eq!(candidates_of(&short, &empty, 0.5), vec![Vec::new()]);
        assert_eq!(rotation_of(&short, &empty), Some(0));
    }

    #[test]
    fn a_cancelled_search_returns_none() {
        let song = random_chroma(14, 200);
        let windows = windows_of(200);
        assert_eq!(choose_rotation(&song, &song, &windows, &Cancelled), None);
        let during = CancelAfterReport::default();
        assert_eq!(choose_rotation(&song, &song, &windows, &during), None);
        assert_eq!(
            window_candidates(&song, &song, &windows, 0, 0.5, &Cancelled),
            None
        );
        let during = CancelAfterReport::default();
        assert_eq!(
            window_candidates(&song, &song, &windows, 0, 0.5, &during),
            None
        );
    }

    #[test]
    fn progress_of_the_searches_does_not_decrease_and_ends_at_one() {
        let song = random_chroma(15, 1000);
        let windows = windows_of(1000);
        let rotation = Recording::default();
        let _ = choose_rotation(&song, &song, &windows, &rotation);
        let candidates = Recording::default();
        let _ = window_candidates(&song, &song, &windows, 0, 0.5, &candidates);
        for reports in [rotation.0.into_inner(), candidates.0.into_inner()] {
            assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
            assert!(
                reports.windows(2).all(|pair| pair[0] <= pair[1]),
                "{reports:?}"
            );
        }
    }

    #[test]
    fn the_results_do_not_depend_on_the_number_of_threads() {
        let pcm = vox_testkit::noise(16, 0.3, 480_000);
        let run = |threads: usize| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .expect("スレッドプールを作れる");
            pool.install(|| {
                let song = chroma_of(&pcm, &NoProgress).unwrap_or_default();
                let karaoke = concat(&[&random_chroma(17, 37), &song]);
                (
                    rotation_of(&song, &karaoke),
                    candidates_of(&song, &karaoke, 0.5),
                    song,
                )
            })
        };
        let single = run(1);
        assert_eq!(single.0, Some(0));
        assert_eq!(single.1.len(), 5);
        assert_eq!(single, run(4));
    }
}
