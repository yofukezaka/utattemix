//! pYIN の HMM (隠れマルコフモデル) とビタビ。 フレームごとの F0 の候補から、有声・無声と音高の経路を決める。

use super::{CANDIDATE_PROGRESS_SHARE, CHUNK_FRAMES, Candidate};
use crate::AnalysisProgress;

/// 音高のビンの数。 3300 セント (55 Hz) から 9300 セント (1760 Hz) まで 20 セントおき。
pub(super) const BIN_COUNT: usize = 301;
/// 隣り合う音高のビンの間隔 (セント)。
const BIN_WIDTH_CENTS: f64 = 20.0;
/// 最初のビンの中心 (セント。 55 Hz)。
const FIRST_BIN_CENTS: f64 = 3300.0;
/// 1 回の遷移で動ける音高のビンの数 (±)。
const MAX_BIN_JUMP: usize = 12;
/// 遷移の行の長さ (`−MAX_BIN_JUMP..=MAX_BIN_JUMP`)。
const ROW_LEN: usize = 2 * MAX_BIN_JUMP + 1;

/// 状態の数 (有声のビンと無声のビン)。 状態の番号は、有声のビンが `0..BIN_COUNT`、無声のビンが `BIN_COUNT..2 * BIN_COUNT`。
const STATE_COUNT: usize = 2 * BIN_COUNT;
/// 有声・無声のままとどまる確率。
const STAY_PROBABILITY: f64 = 0.99;
/// 有声と無声が切り替わる確率。
const SWITCH_PROBABILITY: f64 = 0.01;
/// 有声のビンの観測に掛ける係数。 候補の確率の和のうち、有声の観測に回す割合。
const VOICED_OBSERVATION_SCALE: f64 = 0.5;
/// 後ろ向きの手がかりの符号で、1 つの有声・無声の側が使う値の数 (`2 * MAX_BIN_JUMP + 1`)。
const CODE_STRIDE: u8 = ROW_LEN as u8;

/// セントを、最も近い音高のビン (0..BIN_COUNT) にする。 範囲の外は端のビン。
pub(super) fn bin_of(cents: f64) -> usize {
    ((cents - FIRST_BIN_CENTS) / BIN_WIDTH_CENTS)
        .round()
        .clamp(0.0, (BIN_COUNT - 1) as f64) as usize
}

/// ビンの中心の音高 (セント)。
pub(super) fn bin_center(bin: usize) -> f64 {
    FIRST_BIN_CENTS + BIN_WIDTH_CENTS * bin as f64
}

/// 音高のビン `source` から動ける先への、遷移確率の対数。 添字 `d + MAX_BIN_JUMP` が、ビン `source + d` への値。
/// 距離 `d` の重みは `13 − |d|` (三角形) で、ビンの範囲の中の先だけで和が 1 になるように割る。
/// ビンの範囲の外への先は `f64::NEG_INFINITY`。
fn transition_row(source: usize) -> [f64; ROW_LEN] {
    let weight = |index: usize| (MAX_BIN_JUMP + 1 - index.abs_diff(MAX_BIN_JUMP)) as f64;
    let reachable = |index: usize| {
        // 先のビン `source + index − MAX_BIN_JUMP` が範囲の中か
        (source + index >= MAX_BIN_JUMP) && (source + index - MAX_BIN_JUMP < BIN_COUNT)
    };
    let total: f64 = (0..ROW_LEN)
        .filter(|&index| reachable(index))
        .map(weight)
        .sum();
    let mut row = [f64::NEG_INFINITY; ROW_LEN];
    for (index, slot) in row.iter_mut().enumerate() {
        if reachable(index) {
            *slot = (weight(index) / total).ln();
        }
    }
    row
}

/// 1 フレームの観測の対数確率を `out` (長さ `STATE_COUNT`) に書く。
///
/// 有声のビン b は、候補のうち最も近いビンが b のものの確率の和 × 0.5。
/// 無声のビンは `(1 − 0.5 × 候補の確率の和) / BIN_COUNT`。 確率 0 は `f64::NEG_INFINITY`。
fn observation(candidates: &[Candidate], mass: &mut [f64; BIN_COUNT], out: &mut [f64]) {
    mass.fill(0.0);
    let mut total = 0.0;
    for candidate in candidates {
        mass[bin_of(candidate.cents)] += candidate.probability;
        total += candidate.probability;
    }
    for (bin, &value) in mass.iter().enumerate() {
        out[bin] = if value > 0.0 {
            (VOICED_OBSERVATION_SCALE * value).ln()
        } else {
            f64::NEG_INFINITY
        };
    }
    let unvoiced = (1.0 - VOICED_OBSERVATION_SCALE * total).max(0.0) / BIN_COUNT as f64;
    let unvoiced = unvoiced.ln();
    out[BIN_COUNT..STATE_COUNT].fill(unvoiced);
}

/// フレームごとの候補から、ビタビで最も確からしい経路を求める。
///
/// 戻り値の i 番目は、i 番目のフレームが有声ならそのビン、無声なら `None`。
/// 256 フレームの区間の前ごとにキャンセルを確かめ (キャンセルなら `None`)、区間の後ごとに 0.9〜1.0 の進捗を報告する。
/// 同じ値のときは番号の小さい状態を選ぶ。 計算は順に行う (並列にしない)。
pub(super) fn decode(
    frames: &[Vec<Candidate>],
    progress: &dyn AnalysisProgress,
) -> Option<Vec<Option<usize>>> {
    if frames.is_empty() {
        return Some(Vec::new());
    }
    let rows: Vec<[f64; ROW_LEN]> = (0..BIN_COUNT).map(transition_row).collect();
    let stay = STAY_PROBABILITY.ln();
    let switch = SWITCH_PROBABILITY.ln();

    // 後ろ向きの手がかり: フレーム t (1 以上)・状態 s の、1 つ前のフレームの最良の状態。
    // `前の側 (0 か 1) × CODE_STRIDE + (前のビン − 今のビン + MAX_BIN_JUMP)` を 1 バイトで持つ (最大 49)
    let mut back = vec![0_u8; frames.len() * STATE_COUNT];
    let mut previous = vec![0.0_f64; STATE_COUNT];
    let mut current = vec![0.0_f64; STATE_COUNT];
    let mut observed = vec![0.0_f64; STATE_COUNT];
    let mut mass = [0.0_f64; BIN_COUNT];

    let uniform = (1.0 / STATE_COUNT as f64).ln();
    let mut done = 0;
    for chunk_start in (0..frames.len()).step_by(CHUNK_FRAMES) {
        if progress.is_cancelled() {
            return None;
        }
        let chunk_end = (chunk_start + CHUNK_FRAMES).min(frames.len());
        for time in chunk_start..chunk_end {
            observation(&frames[time], &mut mass, &mut observed);
            if time == 0 {
                for (slot, &value) in previous.iter_mut().zip(&observed) {
                    *slot = uniform + value;
                }
                continue;
            }
            for side in 0..2 {
                for bin in 0..BIN_COUNT {
                    let low = bin.saturating_sub(MAX_BIN_JUMP);
                    let high = (bin + MAX_BIN_JUMP).min(BIN_COUNT - 1);
                    let mut best = f64::NEG_INFINITY;
                    let mut best_code = (low + MAX_BIN_JUMP - bin) as u8;
                    for from_side in 0..2 {
                        let switching = if from_side == side { stay } else { switch };
                        for from in low..=high {
                            let value = previous[from_side * BIN_COUNT + from]
                                + switching
                                + rows[from][bin + MAX_BIN_JUMP - from];
                            if value > best {
                                best = value;
                                best_code = from_side as u8 * CODE_STRIDE
                                    + (from + MAX_BIN_JUMP - bin) as u8;
                            }
                        }
                    }
                    let state = side * BIN_COUNT + bin;
                    current[state] = best + observed[state];
                    back[time * STATE_COUNT + state] = best_code;
                }
            }
            std::mem::swap(&mut previous, &mut current);
        }
        done = chunk_end;
        let ratio = done as f64 / frames.len() as f64;
        progress
            .report((CANDIDATE_PROGRESS_SHARE + (1.0 - CANDIDATE_PROGRESS_SHARE) * ratio).min(1.0));
    }
    debug_assert_eq!(done, frames.len());

    // 最後のフレームの最良の状態 (同じ値なら番号の小さい状態) から、手がかりをたどる
    let mut state = 0;
    for (candidate, &value) in previous.iter().enumerate() {
        if value > previous[state] {
            state = candidate;
        }
    }
    let mut path = vec![None; frames.len()];
    for time in (0..frames.len()).rev() {
        path[time] = (state < BIN_COUNT).then_some(state);
        if time == 0 {
            break;
        }
        let code = back[time * STATE_COUNT + state];
        let bin = state % BIN_COUNT;
        let from_side = usize::from(code / CODE_STRIDE);
        let from = bin + usize::from(code % CODE_STRIDE) - MAX_BIN_JUMP;
        state = from_side * BIN_COUNT + from;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Quiet;

    impl AnalysisProgress for Quiet {
        fn report(&self, _fraction: f64) {}
        fn is_cancelled(&self) -> bool {
            false
        }
    }

    /// 候補が 1 つだけのフレーム。
    fn frame_at(cents: f64, probability: f64) -> Vec<Candidate> {
        vec![Candidate { cents, probability }]
    }

    #[test]
    fn bin_of_rounds_to_the_nearest_bin_and_clamps() {
        assert_eq!(bin_of(3300.0), 0);
        assert_eq!(bin_of(3309.0), 0);
        assert_eq!(bin_of(3311.0), 1);
        assert_eq!(bin_of(6900.0), 180);
        assert_eq!(bin_of(9300.0), 300);
        assert_eq!(bin_of(9290.0), 300);
        assert_eq!(bin_of(0.0), 0);
        assert_eq!(bin_of(20000.0), 300);
    }

    #[test]
    fn bin_center_is_the_cents_of_the_bin() {
        assert_eq!(bin_center(0), 3300.0);
        assert_eq!(bin_center(180), 6900.0);
        assert_eq!(bin_center(300), 9300.0);
    }

    #[test]
    fn transition_row_is_a_triangle_normalized_inside_the_range() {
        // 中ほどのビンは、重み 13 − |d| (d = −12..=12) の和 169 で割る
        let row = transition_row(150);
        assert!((row[MAX_BIN_JUMP].exp() - 13.0 / 169.0).abs() < 1e-12);
        assert!((row[0].exp() - 1.0 / 169.0).abs() < 1e-12);
        assert!((row[ROW_LEN - 1].exp() - 1.0 / 169.0).abs() < 1e-12);
        // 下端のビン 0 は、下側 (d < 0) への先がなく、重みの和 13 + 12 + … + 1 = 91 で割る
        let bottom = transition_row(0);
        for slot in &bottom[..MAX_BIN_JUMP] {
            assert_eq!(*slot, f64::NEG_INFINITY);
        }
        assert!((bottom[MAX_BIN_JUMP].exp() - 13.0 / 91.0).abs() < 1e-12);
        let sum: f64 = bottom.iter().map(|v| v.exp()).sum();
        assert!((sum - 1.0).abs() < 1e-12, "{sum}");
        // 上端のビン 300 は、上側への先がない
        let top = transition_row(300);
        for slot in &top[MAX_BIN_JUMP + 1..] {
            assert_eq!(*slot, f64::NEG_INFINITY);
        }
        let sum: f64 = top.iter().map(|v| v.exp()).sum();
        assert!((sum - 1.0).abs() < 1e-12, "{sum}");
        // ビン 11 は、下側に 11 ビンぶんだけ先がある (d = −12 の先がない)
        let near = transition_row(11);
        assert_eq!(near[0], f64::NEG_INFINITY);
        assert!(near[1].is_finite());
        // ビン 12 は d = −12 の先 (ビン 0) がある
        assert!(transition_row(12)[0].is_finite());
    }

    #[test]
    fn steady_candidates_give_a_voiced_path_at_their_bin() {
        let frames: Vec<Vec<Candidate>> = (0..50).map(|_| frame_at(6900.0, 0.9)).collect();
        let path = decode(&frames, &Quiet).expect("キャンセルされない");
        assert_eq!(path.len(), 50);
        assert!(path.iter().all(|bin| *bin == Some(180)), "{path:?}");
    }

    #[test]
    fn frames_without_candidates_are_unvoiced() {
        let frames: Vec<Vec<Candidate>> = vec![Vec::new(); 40];
        let path = decode(&frames, &Quiet).expect("キャンセルされない");
        assert_eq!(path, vec![None; 40]);
    }

    #[test]
    fn empty_input_gives_an_empty_path() {
        assert_eq!(decode(&[], &Quiet), Some(Vec::new()));
    }

    #[test]
    fn single_frame_island_stays_unvoiced_but_a_run_becomes_voiced() {
        // 切り替わりの確率 0.01 が 2 回かかるので、1 フレームだけの有声の候補は無声のまま、
        // 4 フレーム続けば有声になる
        let mut frames: Vec<Vec<Candidate>> = vec![Vec::new(); 20];
        frames[10] = frame_at(6900.0, 0.9);
        let path = decode(&frames, &Quiet).unwrap();
        assert!(path.iter().all(Option::is_none), "{path:?}");

        for frame in &mut frames[10..14] {
            *frame = frame_at(6900.0, 0.9);
        }
        let path = decode(&frames, &Quiet).unwrap();
        for (index, bin) in path.iter().enumerate() {
            assert_eq!(bin.is_some(), (10..14).contains(&index), "frame {index}");
        }
    }

    #[test]
    fn path_follows_a_slow_pitch_change() {
        // 1 フレームに 1 ビン (20 セント) ずつ上がる。 経路は各フレームの候補のビンを通る
        let frames: Vec<Vec<Candidate>> = (0..60)
            .map(|index| frame_at(5000.0 + 20.0 * index as f64, 0.9))
            .collect();
        let path = decode(&frames, &Quiet).unwrap();
        for (index, bin) in path.iter().enumerate() {
            assert_eq!(*bin, Some(85 + index), "frame {index}");
        }
    }

    #[test]
    fn candidate_probability_sum_over_one_does_not_break_the_path() {
        // 確率の和が丸めで 1 をわずかに超えても、無声の観測が負にならず、経路は有声
        let frames: Vec<Vec<Candidate>> = (0..10).map(|_| frame_at(6900.0, 1.0 + 1e-15)).collect();
        let path = decode(&frames, &Quiet).unwrap();
        assert!(path.iter().all(|bin| *bin == Some(180)), "{path:?}");
    }

    struct Recording {
        reports: RefCell<Vec<f64>>,
        calls: Cell<usize>,
        cancel_from: usize,
    }

    impl Recording {
        fn new(cancel_from: usize) -> Recording {
            Recording {
                reports: RefCell::new(Vec::new()),
                calls: Cell::new(0),
                cancel_from,
            }
        }
    }

    impl AnalysisProgress for Recording {
        fn report(&self, fraction: f64) {
            self.reports.borrow_mut().push(fraction);
        }
        fn is_cancelled(&self) -> bool {
            self.calls.set(self.calls.get() + 1);
            self.calls.get() >= self.cancel_from
        }
    }

    #[test]
    fn decode_checks_cancellation_every_256_frames_and_reports_progress_up_to_one() {
        // 600 フレームは 256 フレームの区間が 3 つ (256、256、88)。 区間の前ごとに確かめる
        let frames: Vec<Vec<Candidate>> = (0..600).map(|_| frame_at(6900.0, 0.9)).collect();
        let progress = Recording::new(usize::MAX);
        assert!(decode(&frames, &progress).is_some());
        assert_eq!(progress.calls.get(), 3);
        let reports = progress.reports.borrow();
        assert_eq!(reports.len(), 3, "{reports:?}");
        assert!(reports.iter().all(|r| *r > 0.9 && *r <= 1.0), "{reports:?}");
        assert!(reports.windows(2).all(|w| w[0] < w[1]), "{reports:?}");
        assert_eq!(*reports.last().unwrap(), 1.0);

        for cancel_from in 1..=3 {
            let progress = Recording::new(cancel_from);
            assert_eq!(decode(&frames, &progress), None, "{cancel_from} 回目");
            assert_eq!(progress.calls.get(), cancel_from);
        }
    }
}
