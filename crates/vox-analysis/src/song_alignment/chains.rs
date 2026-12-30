//! 窓ごとの候補をつないだ続きと、選んだ続きと競合する続き。

use std::ops::Range;

use crate::stats::median;

use super::ROUNDING;
use super::tuning::{
    CHAIN_MAX, CHROMA_FRAME_SECONDS, COMPETITOR_OVERLAP_RATIO, COMPETITOR_SCORE_FACTOR,
    LINK_MAX_WINDOWS, LINK_TOLERANCE_PER_SKIPPED_SECONDS, LINK_TOLERANCE_SECONDS, RATIO_LIMIT,
    WINDOW_FRAMES,
};
use super::windows::{Candidate, Window};

/// 1 本の線に乗る候補の続き。 `nodes` は窓の順。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chain {
    pub(crate) nodes: Vec<Candidate>,
}

impl Chain {
    /// 原曲の秒 `song_seconds` に当たる、カラオケの秒。
    ///
    /// 候補の間は直線、外は端の候補の比で延ばす。
    pub(crate) fn position_at(&self, windows: &[Window], song_seconds: f64) -> f64 {
        let center = |node: &Candidate| windows[node.window].center;
        let after = self
            .nodes
            .partition_point(|node| center(node) < song_seconds);
        let before = after.checked_sub(1).and_then(|index| self.nodes.get(index));
        match (before, self.nodes.get(after)) {
            (Some(a), Some(b)) => {
                let part = (song_seconds - center(a)) / (center(b) - center(a));
                a.position + part * (b.position - a.position)
            }
            (Some(end), None) | (None, Some(end)) => {
                end.position + (song_seconds - center(end)) * end.ratio
            }
            // 候補のない続きは作らない
            (None, None) => song_seconds,
        }
    }

    /// 窓の中央が `span` (原曲の音高クラスのフレーム) に入る候補だけの続き。
    pub(crate) fn within(&self, windows: &[Window], span: &Range<usize>) -> Chain {
        let inside =
            |node: &&Candidate| span.contains(&(windows[node.window].start + WINDOW_FRAMES / 2));
        Chain {
            nodes: self.nodes.iter().filter(inside).copied().collect(),
        }
    }

    /// 窓の全体が `span` (原曲の音高クラスのフレーム) に入る候補だけの続き。
    pub(crate) fn entirely_within(&self, windows: &[Window], span: &Range<usize>) -> Chain {
        let inside = |node: &&Candidate| {
            let start = windows[node.window].start;
            span.start <= start && start + WINDOW_FRAMES <= span.end
        };
        Chain {
            nodes: self.nodes.iter().filter(inside).copied().collect(),
        }
    }

    /// 候補の度合いの平均。 候補がなければ `None`。
    pub(crate) fn mean_score(&self) -> Option<f64> {
        let sum: f64 = self.nodes.iter().map(|node| node.score).sum();
        (!self.nodes.is_empty()).then(|| sum / self.nodes.len() as f64)
    }

    /// 最初の窓の始まりから、最後の窓の終わりまでの、原曲の音高クラスのフレーム。
    pub(crate) fn window_frames(&self, windows: &[Window]) -> Range<usize> {
        match (self.nodes.first(), self.nodes.last()) {
            (Some(first), Some(last)) => {
                windows[first.window].start..windows[last.window].start + WINDOW_FRAMES
            }
            _ => 0..0,
        }
    }
}

/// 選んだ続きと競合する続きを、比べた値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Competitor {
    /// 重なる窓での「競合 − 選んだ続き」の位置の差の中央値 (秒)。
    pub(crate) position_difference: f64,
    /// `A / C − 1`。 `A` は選んだ続き、`C` は競合の、重なる窓での度合いの和。
    pub(crate) margin: f64,
    /// 選んだ続きが競合を引き離せていない (`A < 1.1 × C`)。
    pub(crate) wins: bool,
}

/// 長い順の続きを、取り出した順に、最大 `CHAIN_MAX` 本返す。 添字は窓。
///
/// 原曲の時間で一番長いもの (同じなら度合いの和が高いもの、さらに同じなら原曲で先のもの) を取り出し、
/// その道から 1 拍未満の候補を除いて繰り返す。
pub(crate) fn longest_chains(
    candidates: &[Vec<Candidate>],
    windows: &[Window],
    beat_seconds: f64,
) -> Vec<Chain> {
    let mut remaining = candidates.to_vec();
    let mut chains = Vec::new();
    while chains.len() < CHAIN_MAX {
        let Some(chain) = longest_chain(&remaining, windows) else {
            break;
        };
        remaining = apart_from(&remaining, &chain, windows, beat_seconds);
        chains.push(chain);
    }
    chains
}

/// 道 `chain` から 1 拍以上離れた候補だけを残す。 離れは、候補の窓の中央で測る。
fn apart_from(
    candidates: &[Vec<Candidate>],
    chain: &Chain,
    windows: &[Window],
    beat_seconds: f64,
) -> Vec<Vec<Candidate>> {
    candidates
        .iter()
        .zip(windows)
        .map(|(list, window)| {
            let path = chain.position_at(windows, window.center);
            list.iter()
                .filter(|c| (c.position - path).abs() >= beat_seconds - ROUNDING)
                .copied()
                .collect()
        })
        .collect()
}

/// 候補 `from` から、後ろの窓の候補 `to` へ、飛びなくつなげるか。
fn links(from: &Candidate, to: &Candidate, windows: &[Window]) -> bool {
    let skipped = to.window - from.window - 1;
    let song = windows[to.window].center - windows[from.window].center;
    let karaoke = to.position - from.position;
    let expected = song * (from.ratio + to.ratio) / 2.0;
    let tolerance = LINK_TOLERANCE_SECONDS + LINK_TOLERANCE_PER_SKIPPED_SECONDS * skipped as f64;
    // 位置は 0.1 秒刻みなので、進みは、速さの比の範囲を 1 刻みまで超えてよい。 超えを許さないと、比が
    // 範囲の端の曲で、刻みの丸めのたびに続きが切れる
    let slack = CHROMA_FRAME_SECONDS + ROUNDING;
    (karaoke - expected).abs() <= tolerance + ROUNDING
        && (song / RATIO_LIMIT - slack..=song * RATIO_LIMIT + slack).contains(&karaoke)
}

/// 窓 `to.window` の候補 `to` へつながる、前の窓の候補と、その (窓、添字)。
fn predecessors<'a>(
    candidates: &'a [Vec<Candidate>],
    to: &'a Candidate,
    windows: &'a [Window],
) -> impl Iterator<Item = (usize, usize)> + 'a {
    (to.window.saturating_sub(LINK_MAX_WINDOWS)..to.window).flat_map(move |window| {
        candidates[window]
            .iter()
            .enumerate()
            .filter(move |(_, from)| links(from, to, windows))
            .map(move |(index, _)| (window, index))
    })
}

/// (窓、添字) の候補から、`previous` で前をたどった続き。
fn trace(
    candidates: &[Vec<Candidate>],
    end: (usize, usize),
    previous: impl Fn(usize, usize) -> Option<(usize, usize)>,
) -> Chain {
    let mut nodes: Vec<Candidate> =
        std::iter::successors(Some(end), |&(window, index)| previous(window, index))
            .map(|(window, index)| candidates[window][index])
            .collect();
    nodes.reverse();
    Chain { nodes }
}

/// 一番長い続き。 候補がなければ `None`。
fn longest_chain(candidates: &[Vec<Candidate>], windows: &[Window]) -> Option<Chain> {
    /// ある候補で終わる続きのうち、一番よいもの。
    #[derive(Clone, Copy)]
    struct Tail {
        /// 最初の窓の始まりのフレーム。
        start: usize,
        /// 度合いの和。
        sum: f64,
        previous: Option<(usize, usize)>,
    }
    let mut tails: Vec<Vec<Tail>> = Vec::with_capacity(candidates.len());
    // (長さ、和、終わりの候補)。 終わりの窓の順に見るので、長さと和が同じなら、原曲で先のものが残る
    let mut longest: Option<(usize, f64, (usize, usize))> = None;
    for (window, list) in candidates.iter().enumerate() {
        let mut of_window = Vec::with_capacity(list.len());
        for (index, candidate) in list.iter().enumerate() {
            let mut best = Tail {
                start: windows[window].start,
                sum: candidate.score,
                previous: None,
            };
            for (p, i) in predecessors(candidates, candidate, windows) {
                let from = tails[p][i];
                let sum = from.sum + candidate.score;
                // 終わりは同じなので、始まりが先なほど長い
                if from.start < best.start || (from.start == best.start && sum > best.sum) {
                    best = Tail {
                        start: from.start,
                        sum,
                        previous: Some((p, i)),
                    };
                }
            }
            let length = windows[window].start - best.start;
            if longest.is_none_or(|(l, sum, _)| length > l || (length == l && best.sum > sum)) {
                longest = Some((length, best.sum, (window, index)));
            }
            of_window.push(best);
        }
        tails.push(of_window);
    }
    let (.., end) = longest?;
    Some(trace(candidates, end, |window, index| {
        tails[window][index].previous
    }))
}

/// 選んだ続きと競合する続きのうち、最も強いもの。
///
/// 競合は、選んだ道から 1 拍以上離れた候補だけの続きで、窓の範囲の重なりが選んだ続きの窓の範囲の
/// 半分以上あり、両方の範囲に入る窓があるもの。 その窓での `Σ(1.1 × C − A)` が最大のものを返す。
pub(crate) fn closest_competitor(
    chosen: &Chain,
    candidates: &[Vec<Candidate>],
    windows: &[Window],
    beat_seconds: f64,
) -> Option<Competitor> {
    /// ある始まりの窓から、ある候補で終わる続きのうち、一番強いもの。
    #[derive(Clone, Copy)]
    struct Path {
        /// 両方の範囲に入る窓での `Σ(1.1 × C − A)`。
        gain: f64,
        /// 同じ窓での `C`。
        sum: f64,
        previous: Option<(usize, usize)>,
    }
    let first = chosen.nodes.first()?.window;
    let last = chosen.nodes.last()?.window;
    let chosen_frames = chosen.window_frames(windows);
    // 選んだ続きの、窓ごとの度合い。 候補のない窓は 0
    let mut own = vec![0.0; windows.len()];
    for node in &chosen.nodes {
        own[node.window] = node.score;
    }
    let others = apart_from(candidates, chosen, windows, beat_seconds);
    // 添字は、窓、候補、始まりの窓
    let mut paths: Vec<Vec<Vec<Option<Path>>>> = Vec::with_capacity(others.len());
    let mut strongest: Option<(Path, usize, usize, usize)> = None;
    for (window, list) in others.iter().enumerate() {
        let shared = (first..=last).contains(&window);
        let mut of_window = Vec::with_capacity(list.len());
        for (index, candidate) in list.iter().enumerate() {
            let (gain, sum) = if shared {
                (
                    COMPETITOR_SCORE_FACTOR * candidate.score - own[window],
                    candidate.score,
                )
            } else {
                (0.0, 0.0)
            };
            let mut of_start: Vec<Option<Path>> = vec![None; window + 1];
            of_start[window] = Some(Path {
                gain,
                sum,
                previous: None,
            });
            for (p, i) in predecessors(&others, candidate, windows) {
                // またいだ窓は、競合の度合いが 0
                let skipped: f64 = own[p + 1..window].iter().sum();
                for (slot, from) in of_start.iter_mut().zip(&paths[p][i]) {
                    let Some(from) = from else { continue };
                    let extended = from.gain - skipped + gain;
                    if slot.is_none_or(|best| extended > best.gain) {
                        *slot = Some(Path {
                            gain: extended,
                            sum: from.sum + sum,
                            previous: Some((p, i)),
                        });
                    }
                }
            }
            for (start, path) in of_start.iter().enumerate() {
                let Some(path) = path else { continue };
                let overlap = (windows[window].start + WINDOW_FRAMES)
                    .min(chosen_frames.end)
                    .saturating_sub(windows[start].start.max(chosen_frames.start));
                let enough =
                    overlap as f64 >= COMPETITOR_OVERLAP_RATIO * chosen_frames.len() as f64;
                let has_shared = start.max(first) <= window.min(last);
                if enough && has_shared && strongest.is_none_or(|(s, ..)| path.gain > s.gain) {
                    strongest = Some((*path, window, index, start));
                }
            }
            of_window.push(of_start);
        }
        paths.push(of_window);
    }
    let (path, window, index, start) = strongest?;
    let competitor = trace(&others, (window, index), |window, index| {
        paths[window][index][start]?.previous
    });
    let shared = start.max(first)..=window.min(last);
    let chosen_sum: f64 = own[shared.clone()].iter().sum();
    let differences: Vec<f64> = windows[shared]
        .iter()
        .map(|w| competitor.position_at(windows, w.center) - chosen.position_at(windows, w.center))
        .collect();
    Some(Competitor {
        position_difference: median(&differences),
        margin: chosen_sum / path.sum - 1.0,
        // ちょうど 10% 高いときは、丸めの誤差があっても勝ちにしない
        wins: chosen_sum < COMPETITOR_SCORE_FACTOR * path.sum - ROUNDING,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song_alignment::windows::windows_of;

    /// 窓 `window` の中央から `offset` 秒ずれた位置の候補 (比は 1.0)。
    fn candidate(windows: &[Window], window: usize, offset: f64, score: f64) -> Candidate {
        Candidate {
            window,
            position: windows[window].center + offset,
            ratio: 1.0,
            score,
        }
    }

    /// (窓、ずれ、度合い) の一覧から、窓ごとの候補を作る。
    fn lists(windows: &[Window], entries: &[(usize, f64, f64)]) -> Vec<Vec<Candidate>> {
        let mut lists = vec![Vec::new(); windows.len()];
        for &(window, offset, score) in entries {
            lists[window].push(candidate(windows, window, offset, score));
        }
        lists
    }

    #[test]
    fn the_mean_score_averages_the_candidates_and_is_none_without_any() {
        let windows = windows_of(2000);
        let mixed = chain(&windows, &[(0, 0.0, 0.5), (1, 0.0, 0.6), (2, 0.0, 1.0)]);
        assert!(
            mixed
                .mean_score()
                .is_some_and(|mean| (mean - 0.7).abs() < 1e-9)
        );
        assert_eq!(chain(&windows, &[]).mean_score(), None);
    }

    #[test]
    fn only_the_windows_that_do_not_stick_out_of_the_span_are_entirely_within_it() {
        // 窓は 200 フレームで、50 フレームおき。 窓 1 は 50..250、窓 3 は 150..350
        let windows = windows_of(2000);
        let whole = chain(&windows, &run(0..6, 0.0, 0.8));
        let windows_in = |span| chain_windows(&[whole.entirely_within(&windows, &span)]).concat();
        assert_eq!(windows_in(50..350), [1, 2, 3]);
        assert_eq!(windows_in(51..350), [2, 3]);
        assert_eq!(windows_in(50..349), [1, 2]);
        assert_eq!(windows_in(50..249), [0; 0]);
    }

    /// 窓 `range` のすべてに、同じずれと度合いの候補。
    fn run(range: Range<usize>, offset: f64, score: f64) -> Vec<(usize, f64, f64)> {
        range.map(|window| (window, offset, score)).collect()
    }

    fn chain(windows: &[Window], entries: &[(usize, f64, f64)]) -> Chain {
        Chain {
            nodes: entries
                .iter()
                .map(|&(window, offset, score)| candidate(windows, window, offset, score))
                .collect(),
        }
    }

    /// 続きごとの、(窓の番号の列)。
    fn chain_windows(chains: &[Chain]) -> Vec<Vec<usize>> {
        chains
            .iter()
            .map(|chain| chain.nodes.iter().map(|node| node.window).collect())
            .collect()
    }

    /// 2 つの候補 (窓 0 と `second_window`) がつながるか。 2 つ目の位置は
    /// 1 つ目より `advance` 秒先で、比は両方 `ratio`。
    fn linked(second_window: usize, advance: f64, ratio: f64) -> bool {
        let windows = windows_of(600);
        let first = Candidate {
            window: 0,
            position: 10.1,
            ratio,
            score: 0.8,
        };
        let second = Candidate {
            window: second_window,
            position: 10.1 + advance,
            ratio,
            score: 0.8,
        };
        let mut candidates = vec![Vec::new(); windows.len()];
        candidates[0].push(first);
        candidates[second_window].push(second);
        let found = longest_chains(&candidates, &windows, 0.5);
        found.first().is_some_and(|chain| chain.nodes.len() == 2)
    }

    #[test]
    fn neighboring_windows_link_within_three_tenths_of_a_second() {
        // 窓の間は 5 秒
        for sign in [1.0, -1.0] {
            assert!(linked(1, 5.0 + sign * 0.29, 1.0), "{sign}");
            assert!(linked(1, 5.0 + sign * 0.3, 1.0), "{sign}");
            assert!(!linked(1, 5.0 + sign * 0.31, 1.0), "{sign}");
        }
    }

    #[test]
    fn each_window_skipped_adds_a_tenth_of_a_second_to_the_tolerance() {
        for sign in [1.0, -1.0] {
            assert!(linked(2, 10.0 + sign * 0.39, 1.0), "{sign}");
            assert!(!linked(2, 10.0 + sign * 0.41, 1.0), "{sign}");
            assert!(linked(3, 15.0 + sign * 0.49, 1.0), "{sign}");
            assert!(!linked(3, 15.0 + sign * 0.51, 1.0), "{sign}");
        }
    }

    #[test]
    fn windows_more_than_three_apart_do_not_link() {
        assert!(linked(3, 15.0, 1.0));
        assert!(!linked(4, 20.0, 1.0));
    }

    #[test]
    fn the_advance_must_be_between_the_limits_of_the_speed_ratio_give_or_take_a_position_step() {
        // 5 秒の 0.80 倍は 4.0 秒、1.25 倍は 6.25 秒。 位置は 0.1 秒刻みなので、その分を許す
        assert!(linked(1, 4.0, 0.80));
        assert!(linked(1, 6.25, 1.25));
        assert!(linked(1, 3.9, 0.80));
        assert!(linked(1, 6.35, 1.25));
        assert!(!linked(1, 3.89, 0.80));
        assert!(!linked(1, 6.36, 1.25));
    }

    #[test]
    fn only_the_windows_with_their_center_in_the_span_are_kept() {
        let windows = windows_of(600);
        let found = chain(&windows, &run(0..6, 0.0, 0.8));
        let kept = |span| chain_windows(&[found.within(&windows, &span)]).concat();
        // 窓 w は 50w から 50w + 200 のフレームで、中央は 50w + 100
        assert_eq!(kept(0..300), [0, 1, 2, 3]);
        assert_eq!(kept(0..301), [0, 1, 2, 3, 4]);
        assert_eq!(kept(100..300), [0, 1, 2, 3]);
        assert_eq!(kept(101..300), [1, 2, 3]);
    }

    #[test]
    fn the_expected_advance_uses_the_mean_of_the_two_ratios() {
        let windows = windows_of(600);
        let first = Candidate {
            window: 0,
            position: 10.0,
            ratio: 1.0,
            score: 0.8,
        };
        // 平均の比は 1.1 で、見込みの進みは 5.5 秒
        let second = |advance: f64| Candidate {
            window: 1,
            position: 10.0 + advance,
            ratio: 1.2,
            score: 0.8,
        };
        let nodes = |advance| {
            let mut candidates = vec![Vec::new(); windows.len()];
            candidates[0].push(first);
            candidates[1].push(second(advance));
            longest_chains(&candidates, &windows, 0.5)
                .first()
                .map(|chain| chain.nodes.len())
        };
        assert_eq!(nodes(5.75), Some(2));
        assert_eq!(nodes(6.0), Some(1));
        assert_eq!(nodes(5.25), Some(2));
        assert_eq!(nodes(5.1), Some(1));
    }

    #[test]
    fn a_series_with_a_jump_is_split_into_two_chains() {
        let windows = windows_of(850);
        assert_eq!(windows.len(), 14);
        let entries = [run(0..8, 40.0, 0.8), run(8..14, 10.0, 0.8)].concat();
        let found = longest_chains(&lists(&windows, &entries), &windows, 0.5);
        assert_eq!(
            chain_windows(&found),
            vec![(0..8).collect::<Vec<_>>(), (8..14).collect::<Vec<_>>()]
        );
    }

    #[test]
    fn the_longest_chain_in_song_time_comes_first_even_with_a_smaller_sum() {
        let windows = windows_of(850);
        let entries = [run(0..3, 0.0, 1.0), run(5..11, 20.0, 0.3)].concat();
        let found = longest_chains(&lists(&windows, &entries), &windows, 0.5);
        assert_eq!(
            chain_windows(&found),
            vec![(5..11).collect::<Vec<_>>(), vec![0, 1, 2]]
        );
    }

    #[test]
    fn chains_of_the_same_length_are_ordered_by_the_sum_of_scores() {
        let windows = windows_of(850);
        let entries = [run(0..3, 0.0, 0.7), run(5..8, 20.0, 0.8)].concat();
        let found = longest_chains(&lists(&windows, &entries), &windows, 0.5);
        assert_eq!(chain_windows(&found), vec![vec![5, 6, 7], vec![0, 1, 2]]);
    }

    #[test]
    fn chains_of_the_same_length_and_sum_are_ordered_by_the_song_time() {
        let windows = windows_of(850);
        let entries = [run(5..8, 20.0, 0.75), run(0..3, 0.0, 0.75)].concat();
        let found = longest_chains(&lists(&windows, &entries), &windows, 0.5);
        assert_eq!(chain_windows(&found), vec![vec![0, 1, 2], vec![5, 6, 7]]);
    }

    #[test]
    fn a_node_takes_the_predecessor_that_makes_the_longer_chain() {
        // 窓 0 と窓 1 の候補はつながらず、どちらも窓 2 につながる
        let windows = windows_of(300);
        let entries = [(0, -0.2, 0.3), (1, 0.2, 0.9), (2, 0.0, 0.5)];
        let found = longest_chains(&lists(&windows, &entries), &windows, 0.5);
        assert_eq!(chain_windows(&found), vec![vec![0, 2]]);
    }

    #[test]
    fn a_node_takes_the_predecessor_with_the_larger_sum_when_the_length_is_the_same() {
        let windows = windows_of(300);
        let entries = [(0, -0.2, 0.3), (0, 0.2, 0.9), (1, 0.0, 0.5)];
        let found = longest_chains(&lists(&windows, &entries), &windows, 0.5);
        let scores: Vec<f64> = found
            .first()
            .map(|chain| chain.nodes.iter().map(|node| node.score).collect())
            .unwrap_or_default();
        assert_eq!(scores, vec![0.9, 0.5]);
    }

    #[test]
    fn at_most_four_chains_are_taken() {
        let windows = windows_of(1500);
        let entries = [
            run(0..5, 0.0, 0.8),
            run(5..9, 20.0, 0.8),
            run(10..13, 40.0, 0.8),
            run(15..17, 60.0, 0.8),
            run(20..21, 80.0, 0.8),
        ]
        .concat();
        let found = longest_chains(&lists(&windows, &entries), &windows, 0.5);
        assert_eq!(found.len(), 4);
        assert_eq!(chain_windows(&found).first(), Some(&vec![0, 1, 2, 3, 4]));
        assert_eq!(chain_windows(&found).last(), Some(&vec![15, 16]));
    }

    #[test]
    fn candidates_within_a_beat_of_a_taken_path_are_not_used_again() {
        // 2 つ目の候補の列は、1 つ目の道 (ずれ 3.7) から `distance` 秒
        let windows = windows_of(400);
        let count = |distance: f64| {
            let entries = [run(0..5, 3.7, 0.9), run(0..3, 3.7 + distance, 0.8)].concat();
            longest_chains(&lists(&windows, &entries), &windows, 0.5).len()
        };
        assert_eq!(count(0.4), 1);
        assert_eq!(count(0.5), 2);
        assert_eq!(count(-0.4), 1);
        assert_eq!(count(-0.5), 2);
    }

    #[test]
    fn no_candidate_makes_no_chain() {
        let windows = windows_of(400);
        let empty = vec![Vec::new(); windows.len()];
        assert_eq!(longest_chains(&empty, &windows, 0.5), Vec::new());
        assert_eq!(
            longest_chains(&lists(&windows, &[(1, 0.0, 0.5)]), &windows, 0.5).len(),
            1
        );
    }

    #[test]
    fn the_position_is_linear_between_the_nodes_and_extended_with_the_end_ratios() {
        // 窓の中央は 10、15、20 秒
        let windows = windows_of(300);
        let node = |window: usize, position: f64, ratio: f64| Candidate {
            window,
            position,
            ratio,
            score: 0.8,
        };
        let chain = Chain {
            nodes: vec![node(0, 12.0, 0.8), node(2, 23.0, 1.25)],
        };
        for (song, expected) in [
            (10.0, 12.0),
            (12.5, 14.75),
            (15.0, 17.5),
            (20.0, 23.0),
            (5.0, 8.0),
            (28.0, 33.0),
        ] {
            let found = chain.position_at(&windows, song);
            assert!((found - expected).abs() < 1e-9, "{song}: {found}");
        }
        let single = Chain {
            nodes: vec![node(1, 20.0, 1.25)],
        };
        for (song, expected) in [(15.0, 20.0), (11.0, 15.0), (19.0, 25.0)] {
            let found = single.position_at(&windows, song);
            assert!((found - expected).abs() < 1e-9, "{song}: {found}");
        }
    }

    #[test]
    fn the_window_frames_run_from_the_first_start_to_the_last_end() {
        let windows = windows_of(320);
        let found = chain(&windows, &[(1, 0.0, 0.8), (3, 0.0, 0.8)]);
        assert_eq!(found.window_frames(&windows), 50..320);
    }

    /// 窓 0 から 8 に度合い 0.8 の選んだ続き (ずれ 0) と、ずれ `offset` で度合い `score` の競合。
    fn compared(offset: f64, score: f64) -> Option<Competitor> {
        let windows = windows_of(600);
        let chosen = chain(&windows, &run(0..9, 0.0, 0.8));
        let entries = [run(0..9, 0.0, 0.8), run(0..9, offset, score)].concat();
        closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5)
    }

    #[test]
    fn a_competitor_wins_when_the_chosen_sum_is_less_than_ten_percent_higher() {
        let found = compared(4.0, 0.8 / 1.11);
        assert!(
            found.is_some_and(|c| !c.wins
                && (c.margin - 0.11).abs() < 1e-9
                && (c.position_difference - 4.0).abs() < 1e-9),
            "{found:?}"
        );
        let found = compared(-3.0, 0.8 / 1.09);
        assert!(
            found.is_some_and(|c| c.wins
                && (c.margin - 0.09).abs() < 1e-9
                && (c.position_difference + 3.0).abs() < 1e-9),
            "{found:?}"
        );
    }

    #[test]
    fn the_position_difference_is_the_median_over_the_shared_windows() {
        let windows = windows_of(600);
        let chosen = chain(&windows, &run(0..9, 0.0, 0.8));
        let difference = |offsets: &[f64]| {
            let entries: Vec<(usize, f64, f64)> = offsets
                .iter()
                .enumerate()
                .map(|(window, &offset)| (window, offset, 0.8))
                .collect();
            let entries = [run(0..9, 0.0, 0.8), entries].concat();
            closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5)
                .map(|c| c.position_difference)
        };
        // 平均は 2.36、中央値は 2.3
        let found = difference(&[2.0, 2.2, 2.3, 2.5, 2.8]);
        assert!(found.is_some_and(|d| (d - 2.3).abs() < 1e-9), "{found:?}");
        let found = difference(&[2.0, 2.2, 2.3, 2.5]);
        assert!(found.is_some_and(|d| (d - 2.25).abs() < 1e-9), "{found:?}");
    }

    #[test]
    fn the_competitor_with_the_largest_shortfall_is_reported() {
        let windows = windows_of(600);
        let chosen = chain(&windows, &run(0..9, 0.0, 0.8));
        let entries = [
            run(0..9, 0.0, 0.8),
            run(0..9, 4.0, 0.5),
            run(0..9, 8.0, 0.75),
        ]
        .concat();
        let found = closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5);
        assert!(
            found.is_some_and(|c| (c.position_difference - 8.0).abs() < 1e-9),
            "{found:?}"
        );
    }

    #[test]
    fn a_window_without_a_candidate_on_one_side_counts_as_zero_for_it() {
        let windows = windows_of(500);
        // 競合は窓 3 がない。 A = 5.6、C = 6.0 (窓 3 を両方から除くと A = 4.8)。
        // 窓 3 の両側の得は、どちらも窓 3 の損より大きいので、またいだ続きが一番強い
        let chosen = chain(&windows, &run(0..7, 0.0, 0.8));
        let entries = [
            run(0..7, 0.0, 0.8),
            run(0..3, 4.0, 1.0),
            run(4..7, 4.0, 1.0),
        ]
        .concat();
        let found = closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5);
        assert!(
            found.is_some_and(|c| c.wins && (c.margin - (5.6 / 6.0 - 1.0)).abs() < 1e-9),
            "{found:?}"
        );
        // 選んだ続きは窓 2 がない。 A = 3.2、C = 4.0
        let entries = [run(0..2, 0.0, 0.8), run(3..5, 0.0, 0.8)].concat();
        let chosen = chain(&windows, &entries);
        let entries = [entries, run(0..5, 4.0, 0.8)].concat();
        let found = closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5);
        assert!(
            found.is_some_and(|c| c.wins && (c.margin - (3.2 / 4.0 - 1.0)).abs() < 1e-9),
            "{found:?}"
        );
    }

    #[test]
    fn a_competitor_must_overlap_at_least_half_of_the_chosen_windows() {
        // 選んだ続きの窓の範囲は 80 秒 (800 フレーム)
        let windows = windows_of(1000);
        let chosen = chain(&windows, &run(0..13, 0.0, 0.8));
        assert_eq!(chosen.window_frames(&windows), 0..800);
        let found_with = |competitor_windows: Range<usize>| {
            let entries = [run(0..13, 0.0, 0.8), run(competitor_windows, 4.0, 0.8)].concat();
            closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5).is_some()
        };
        // 40 秒と 35 秒
        assert!(found_with(0..5));
        assert!(!found_with(0..4));
    }

    /// 窓 4 から 12 (フレーム 200..800) に度合い 0.8 の選んだ続き (ずれ 0) と、窓 `competitor_windows` に
    /// ずれ 4.0 秒の競合。 競合の度合いは 0.8 / 1.11。
    fn compared_overhanging(competitor_windows: Range<usize>) -> Option<Competitor> {
        let windows = windows_of(1000);
        let chosen = chain(&windows, &run(4..13, 0.0, 0.8));
        assert_eq!(chosen.window_frames(&windows), 200..800);
        let entries = [
            run(4..13, 0.0, 0.8),
            run(competitor_windows, 4.0, 0.8 / 1.11),
        ]
        .concat();
        closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5)
    }

    #[test]
    fn a_competitor_reaching_before_the_chosen_windows_is_compared_inside_them() {
        let found = compared_overhanging(0..8);
        assert!(
            found.is_some_and(|c| !c.wins && (c.margin - 0.11).abs() < 1e-9),
            "{found:?}"
        );
    }

    #[test]
    fn the_overlap_of_a_competitor_reaching_before_is_counted_from_the_chosen_start() {
        // 重なりは 300 と 250 フレーム (下限は 300)
        assert!(compared_overhanging(0..7).is_some());
        assert_eq!(compared_overhanging(0..6), None);
    }

    #[test]
    fn a_competitor_reaching_after_the_chosen_windows_is_compared_inside_them() {
        // 重なりは 350 フレーム
        let found = compared_overhanging(9..17);
        assert!(
            found.is_some_and(|c| !c.wins && (c.margin - 0.11).abs() < 1e-9),
            "{found:?}"
        );
        // 重なりは 300 と 250 フレーム
        assert!(compared_overhanging(10..17).is_some());
        assert_eq!(compared_overhanging(11..17), None);
    }

    #[test]
    fn a_competitor_that_is_strong_from_the_middle_is_compared_from_there() {
        // 窓 0 から数えると A / C は 10.4 / 8.6 で競合が負けるが、窓 6 からは同じ度合い
        let windows = windows_of(800);
        let chosen = chain(&windows, &run(0..13, 0.0, 0.8));
        let entries = [
            run(0..13, 0.0, 0.8),
            run(0..6, 4.0, 0.5),
            run(6..13, 4.0, 0.8),
        ]
        .concat();
        let found = closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5);
        assert!(
            found.is_some_and(|c| c.wins && c.margin.abs() < 1e-9),
            "{found:?}"
        );
    }

    #[test]
    fn the_position_difference_ignores_the_windows_outside_the_chosen_ones() {
        let windows = windows_of(700);
        let chosen = chain(&windows, &run(6..11, 0.0, 0.8));
        // 競合の窓 0 から 5 は、選んだ続きの外
        let difference = |outside: [f64; 6]| {
            let before: Vec<(usize, f64, f64)> = outside
                .iter()
                .enumerate()
                .map(|(window, &offset)| (window, offset, 0.8))
                .collect();
            let entries = [run(6..11, 0.0, 0.8), before, run(6..11, 4.0, 0.8)].concat();
            closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5)
                .map(|c| c.position_difference)
        };
        for outside in [[4.0; 6], [5.5, 5.25, 5.0, 4.75, 4.5, 4.25]] {
            let found = difference(outside);
            assert!(
                found.is_some_and(|d| (d - 4.0).abs() < 1e-9),
                "{outside:?}: {found:?}"
            );
        }
    }

    #[test]
    fn a_chosen_sum_exactly_ten_percent_higher_is_not_beaten() {
        let windows = windows_of(200);
        let wins_with = |own: f64| {
            let chosen = chain(&windows, &[(0, 0.0, own)]);
            let entries = [(0, 0.0, own), (0, 4.0, 0.8)];
            closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5).map(|c| c.wins)
        };
        assert_eq!(wins_with(0.88), Some(false));
        assert_eq!(wins_with(0.879), Some(true));
    }

    #[test]
    fn a_candidate_closer_than_a_beat_to_the_chosen_path_is_not_a_competitor() {
        let windows = windows_of(600);
        let chosen = chain(&windows, &run(0..9, 3.7, 0.8));
        let found_with = |offset: f64| {
            let entries = [run(0..9, 3.7, 0.8), run(0..9, offset, 0.8)].concat();
            closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5).is_some()
        };
        for sign in [1.0, -1.0] {
            assert!(!found_with(3.7 + sign * 0.4), "{sign}");
            assert!(found_with(3.7 + sign * 0.5), "{sign}");
        }
    }

    #[test]
    fn a_chain_in_another_section_of_the_song_is_not_a_competitor() {
        let windows = windows_of(1000);
        let chosen = chain(&windows, &run(0..9, 0.0, 0.8));
        let found_with = |other: Range<usize>| {
            let entries = [run(0..9, 0.0, 0.8), run(other, 30.0, 0.8)].concat();
            closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5).is_some()
        };
        assert!(!found_with(9..17));
        assert!(found_with(0..9));
    }

    #[test]
    fn a_competitor_with_no_window_in_common_is_not_compared() {
        // 窓 1 と窓 2 の範囲は 150 フレーム重なるが、両方に入る窓はない
        let windows = windows_of(400);
        let chosen = chain(&windows, &[(1, 0.0, 0.8)]);
        let found_with = |window: usize| {
            let entries = [(1, 0.0, 0.8), (window, 4.0, 0.8)];
            closest_competitor(&chosen, &lists(&windows, &entries), &windows, 0.5).is_some()
        };
        assert!(!found_with(2));
        assert!(found_with(1));
    }
}
