//! `plan_quantizes` の総当たりと性質テスト。

use std::ops::Range;
use std::sync::Arc;

use super::fixture::Rng;
use super::fixture::*;
use super::*;
use crate::{FrameClass, Note};
use proptest::prelude::*;

fn input<'a>(
    phrases: &'a [Arc<Phrase>],
    frames: &'a AnalysisFrames,
    n: u64,
    params: &'a TimeMapParams,
) -> TimeMapInput<'a> {
    TimeMapInput {
        phrases,
        frames: Some(frames),
        source_len: FrameCount(n),
        sample_rate: SAMPLE_RATE,
        params,
    }
}

fn span(start: i64, len: u64) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

fn each(aims: &[Option<i64>], clusters: &[Range<usize>]) -> Vec<QuantizeCluster> {
    clusters
        .iter()
        .zip(aims)
        .map(|(notes, &aim)| QuantizeCluster {
            notes: notes.clone(),
            aim,
        })
        .collect()
}

// ---- 総当たり ----

/// 総当たりの数値の組。 出だし 2、残す母音 1、短い間の上限 2 (フレーム)。
const SMALL: TimeMapParams = TimeMapParams {
    onset_ms: 2,
    vowel_keep_ms: 1,
    consonant_max_ms: 1,
    quiet_range_db: 6.0,
    joint_ms: 1,
    short_gap_max_ms: 2,
    voiced_consonant_max_ms: 0,
    stretch_min: 0.5,
    stretch_max: 2.0,
};

/// 参照の実装が調べる動く量の範囲。 前の値と狙いは -3〜3 なので、結果はこの中に収まる。
const REACH: i64 = 6;

/// 参照の実装が見る、今の版の配置。
struct Heard {
    src: Vec<(i64, i64)>,
    hand: Vec<bool>,
    /// 補正だけの配置 (P1) の開始。
    p: Vec<i64>,
    /// 仕上がりの配置 (M0) の (開始, 長さ)。
    m: Vec<(i64, i64)>,
    /// 手の値が値のとおりに置けていない。
    unmet: Vec<bool>,
    /// 長さの下限と上限。
    bounds: Vec<(i64, i64)>,
    /// (前の間が長さを変えないか, 間が縮まない長さ)。 最後は終わりの間。
    gaps: Vec<(bool, i64)>,
    n: i64,
}

/// `notes` (音符の中はすべて有声) の今の版。 長さの下限と上限は、ここで式を書き直す。 P1、M0、間の G は参照の実装で
/// 求め直さず、本番の `PlacementSolver` から入力として取る (参照の実装が比べるのは、その上の動く量の決め方だけ)。
fn heard_of(notes: &[Note], n: u64) -> Heard {
    let ranges: Vec<(u64, u64)> = notes.iter().map(|x| (x.src.start.0, x.src.end.0)).collect();
    let frames = standard_frames(&ranges, n);
    let phrases = phrases(notes.to_vec());
    let solver =
        PlacementSolver::new(&input(&phrases, &frames, n, &SMALL)).expect("順に並んだ音符");
    let manuals: Vec<Option<OutputSpan>> = notes.iter().map(|x| x.timing.manual).collect();
    let solved = solver.solve(&manuals);
    let onset = 2;
    Heard {
        src: ranges.iter().map(|&(s, e)| (s as i64, e as i64)).collect(),
        hand: manuals.iter().map(Option::is_some).collect(),
        p: solver.home().iter().map(|x| x.start.0).collect(),
        m: solved.iter().map(|x| (x.start.0, x.len.0 as i64)).collect(),
        unmet: manuals
            .iter()
            .zip(&solved)
            .map(|(manual, placed)| {
                manual.is_some_and(|v| v.start != placed.start || v.len != placed.len)
            })
            .collect(),
        bounds: ranges
            .iter()
            .map(|&(s, e)| {
                let len = (e - s) as i64;
                let vowel = len - onset;
                if vowel <= 0 {
                    (len, len)
                } else {
                    let half = onset + (vowel + 1) / 2;
                    (half.max(len.min(onset + 1)), onset + 2 * vowel)
                }
            })
            .collect(),
        gaps: solver
            .gaps()
            .iter()
            .map(|g| {
                let keeps = g.len == 0 || g.is_short;
                (keeps, if keeps { g.len } else { g.limit_len } as i64)
            })
            .collect(),
        n: n as i64,
    }
}

/// 参照の実装の、今のままにする音符。
fn reference_held(heard: &Heard, clusters: &[QuantizeCluster]) -> Vec<bool> {
    let count = heard.src.len();
    let joined = |a: usize, b: usize| (a.min(b) + 1..=a.max(b)).all(|k| heard.gaps[k].0);
    let in_hand_column = |i: usize| (0..count).any(|k| heard.hand[k] && joined(i, k));
    let mut held: Vec<bool> = (0..count)
        .map(|i| {
            let silent = clusters
                .iter()
                .any(|c| c.aim.is_none() && c.notes.contains(&i));
            let after_hand = i > 0 && heard.hand[i - 1] && heard.gaps[i].0;
            let moved = heard.m[i].0 != heard.p[i];
            // 置けていない音符からここまでの手前に、開始が固定される音符がない。
            let near_unmet = (0..count).any(|u| {
                heard.unmet[u]
                    && (u.min(i)..=u.max(i))
                        .filter(|&k| k != i)
                        .all(in_hand_column)
            });
            silent || (!heard.hand[i] && (after_hand || moved)) || near_unmet
        })
        .collect();
    for cluster in clusters {
        if cluster.notes.clone().any(|i| held[i]) {
            cluster.notes.clone().for_each(|i| held[i] = true);
        }
    }
    held
}

/// 動く量の組 `x` が、配置の条件をすべて満たすか。 どの限界も、今の値が外ならそこまで広げる。
fn satisfies(heard: &Heard, held: &[bool], clusters: &[QuantizeCluster], x: &[i64]) -> bool {
    let count = heard.src.len();
    let s: Vec<i64> = (0..count).map(|i| heard.src[i].0 + x[i]).collect();
    let at_least = |value: i64, limit: i64, now: i64| value >= limit.min(now);
    let at_most = |value: i64, limit: i64, now: i64| value <= limit.max(now);
    let p = &heard.p;
    if (0..count).any(|i| held[i] && s[i] != p[i]) {
        return false;
    }
    // 曲の頭。
    if !held[0] {
        let (keeps, gap) = heard.gaps[0];
        if keeps && !(at_least(s[0], 0, p[0]) && at_most(s[0], 0, p[0])) {
            return false;
        }
        if !keeps && !at_least(s[0], gap, p[0]) {
            return false;
        }
    }
    // 曲の終わり。
    let last = count - 1;
    if !held[last] {
        let (keeps, gap) = heard.gaps[count];
        let (lower, upper) = heard.bounds[last];
        let len = heard.src[last].1 - heard.src[last].0;
        if keeps
            && !(at_most(s[last], heard.n - lower, p[last])
                && at_least(s[last], heard.n - upper, p[last]))
        {
            return false;
        }
        if !keeps && !at_most(s[last], heard.n - gap - len, p[last]) {
            return false;
        }
    }
    // 隣どうし。
    for i in 0..last {
        let together = clusters
            .iter()
            .any(|c| c.notes.contains(&i) && c.notes.contains(&(i + 1)));
        if together && !held[i] {
            if x[i] != x[i + 1] {
                return false;
            }
            continue;
        }
        let (keeps, gap) = heard.gaps[i + 1];
        let (lower, upper) = heard.bounds[i];
        let (distance, now) = (s[i + 1] - s[i], p[i + 1] - p[i]);
        if !at_least(distance, lower + gap, now) || (keeps && !at_most(distance, upper + gap, now))
        {
            return false;
        }
    }
    // 手で決めた音符を含む並びの外側。
    for b in (0..count).filter(|&b| heard.hand[b]) {
        let member = |k: usize| held[k] && !heard.hand[k];
        let f = (0..=b)
            .find(|&j| (j..b).all(|k| member(k) && heard.gaps[k + 1].0))
            .unwrap_or(b);
        let l = (b..count)
            .rev()
            .find(|&j| (b + 1..=j).all(|k| member(k) && heard.gaps[k].0))
            .unwrap_or(b);
        if f > 0 && !held[f - 1] && !heard.hand[f - 1] {
            let a = f - 1;
            let (keeps, gap) = heard.gaps[f];
            let (lower, upper) = heard.bounds[a];
            let y = heard.m[f].0;
            if !at_most(s[a], y - lower - gap, p[a])
                || (keeps && !at_least(s[a], y - upper - gap, p[a]))
            {
                return false;
            }
        }
        if l < last && !held[l + 1] && !heard.hand[l + 1] {
            let d = l + 1;
            let (keeps, gap) = heard.gaps[d];
            let (start, len) = heard.m[l];
            if l == b {
                if !keeps && !at_least(s[d], start + len + gap, p[d]) {
                    return false;
                }
            } else {
                let (lower, upper) = heard.bounds[l];
                if !at_least(s[d], start + lower + gap, p[d])
                    || (keeps && !at_most(s[d], start + upper + gap, p[d]))
                {
                    return false;
                }
            }
        }
    }
    true
}

/// 条件を満たす動く量の組の全部。
fn all_solutions(heard: &Heard, held: &[bool], clusters: &[QuantizeCluster]) -> Vec<[i64; 3]> {
    let count = heard.src.len();
    let range = |i: usize| {
        if i >= count {
            0..=0
        } else if held[i] {
            let now = heard.p[i] - heard.src[i].0;
            now..=now
        } else {
            -REACH..=REACH
        }
    };
    let mut solutions = Vec::new();
    for x0 in range(0) {
        for x1 in range(1) {
            for x2 in range(2) {
                let x = [x0, x1, x2];
                if satisfies(heard, held, clusters, &x[..count]) {
                    solutions.push(x);
                }
            }
        }
    }
    solutions
}

/// 解の中で、0 と狙いを範囲に収めた値の間にあるものから、前の音符から順に狙いに近いものを選ぶ。
fn choose(solutions: &[[i64; 3]], targets: [i64; 3]) -> Option<[i64; 3]> {
    let mut boxes = [(0, 0); 3];
    for (i, slot) in boxes.iter_mut().enumerate() {
        let low = solutions.iter().map(|x| x[i]).min()?;
        let high = solutions.iter().map(|x| x[i]).max()?;
        let (zero, wished) = (0.clamp(low, high), targets[i].clamp(low, high));
        *slot = (zero.min(wished), zero.max(wished));
    }
    solutions
        .iter()
        .filter(|x| (0..3).all(|i| boxes[i].0 <= x[i] && x[i] <= boxes[i].1))
        .min_by_key(|x| [0, 1, 2].map(|i| (x[i] - targets[i]).abs()))
        .copied()
}

/// 参照の実装の、解がないときに今のままとする音符 (手順 1 の 6)。 今の動く量がそろっていないまとまりを足す。
fn reference_held_again(heard: &Heard, clusters: &[QuantizeCluster], held: &[bool]) -> Vec<bool> {
    let now = |i: usize| heard.p[i] - heard.src[i].0;
    let mut held = held.to_vec();
    for cluster in clusters {
        if cluster
            .notes
            .clone()
            .any(|i| now(i) != now(cluster.notes.start))
        {
            cluster.notes.clone().for_each(|i| held[i] = true);
        }
    }
    held
}

/// 参照の実装の答え。 今のままの音符の狙いは、今の動く量にする。
fn reference_choice(
    heard: &Heard,
    held: &[bool],
    given: &[QuantizeCluster],
    solutions: &[[i64; 3]],
) -> Option<(Vec<i64>, Vec<bool>)> {
    let mut targets = [0; 3];
    for cluster in given {
        for i in cluster.notes.clone() {
            targets[i] = match cluster.aim {
                Some(aim) if !held[i] => aim,
                _ => heard.p[i] - heard.src[i].0,
            };
        }
    }
    choose(solutions, targets).map(|x| (x[..heard.src.len()].to_vec(), held.to_vec()))
}

/// 1 つの版とまとまりについて、`aim_options` の狙いの全部の組で参照の実装と一致するか調べる。 調べた数と、
/// そろっていないまとまりを今のままにして解き直した数を返す。 `silent` のビットが立つまとまりは狙いを持たない。
fn compare_song(
    notes: &[Note],
    n: u64,
    clusters: &[Range<usize>],
    silent: usize,
    aim_options: &[i64],
) -> (usize, usize) {
    let ranges: Vec<(u64, u64)> = notes.iter().map(|x| (x.src.start.0, x.src.end.0)).collect();
    let frames = standard_frames(&ranges, n);
    let phrases = phrases(notes.to_vec());
    let heard = heard_of(notes, n);
    let loud: Vec<usize> = (0..clusters.len())
        .filter(|c| silent >> c & 1 == 0)
        .collect();
    let mut aims: Vec<Option<i64>> = (0..clusters.len())
        .map(|c| loud.contains(&c).then_some(0))
        .collect();
    let given = each(&aims, clusters);
    let held = reference_held(&heard, &given);
    let solutions = all_solutions(&heard, &held, &given);
    let held_again = reference_held_again(&heard, &given, &held);
    let solutions_again = all_solutions(&heard, &held_again, &given);
    let mut again = 0;
    let combinations = aim_options.len().pow(loud.len() as u32);
    for code in 0..combinations {
        let mut rest = code;
        for &c in &loud {
            aims[c] = Some(aim_options[rest % aim_options.len()]);
            rest /= aim_options.len();
        }
        let given = each(&aims, clusters);
        let expected = reference_choice(&heard, &held, &given, &solutions).or_else(|| {
            again += 1;
            reference_choice(&heard, &held_again, &given, &solutions_again)
        });
        let actual = plan_quantizes(&input(&phrases, &frames, n, &SMALL), &given).map(|plan| {
            (
                plan.notes.iter().map(|x| x.offset).collect::<Vec<_>>(),
                plan.notes.iter().map(|x| x.held).collect::<Vec<_>>(),
            )
        });
        assert_eq!(
            actual,
            expected,
            "{ranges:?} n {n} {:?} {given:?}",
            notes.iter().map(|x| x.timing).collect::<Vec<_>>()
        );
    }
    (combinations, again)
}

/// 手の値 (`src` の開始と長さからの差)。 `None` は手で決めていない。
type Edit = Option<(i64, i64)>;

/// 音符の長さ `lens`、間 `gaps` (件数は音符 + 1) の小さい曲。 `priors` は前の自動の値の開始の差。
fn small_song(
    lens: &[u64],
    gaps: &[u64],
    edits: &[Edit],
    priors: &[Option<i64>],
) -> (Vec<Note>, u64) {
    let mut cursor = 0;
    let mut notes = Vec::new();
    for (i, &len) in lens.iter().enumerate() {
        cursor += gaps[i];
        let mut made = note(i as u64 + 1, cursor, cursor + len);
        if let Some((start, grown)) = edits[i] {
            made = with_manual(
                made,
                cursor as i64 + start,
                len.saturating_add_signed(grown),
            );
        }
        made.timing.quantize = priors[i].map(|by| span(cursor as i64 + by, len));
        notes.push(made);
        cursor += len;
    }
    (notes, cursor + gaps[lens.len()])
}

/// `radix` 進数で `digits` 桁の、すべての並び。
fn every(radix: usize, digits: usize) -> impl Iterator<Item = Vec<usize>> {
    let count = radix.pow(u32::try_from(digits).expect("小さい数"));
    (0..count).map(move |code| {
        let mut code = code;
        (0..digits)
            .map(|_| {
                let digit = code % radix;
                code /= radix;
                digit
            })
            .collect()
    })
}

#[test]
fn small_songs_of_two_notes_match_the_reference() {
    // 長さ 2 は伸ばせない。 間は、くっつく、短い間の上限、上限 + 1、長い間。
    const LENS: [u64; 3] = [2, 5, 8];
    const GAPS: [u64; 4] = [0, 2, 3, 9];
    const EDITS: [Edit; 4] = [None, Some((-3, 0)), Some((3, 0)), Some((0, 3))];
    const PRIORS: [Option<i64>; 3] = [None, Some(-3), Some(3)];
    let aims: Vec<i64> = (-3..=3).collect();
    let (mut compared, mut again) = (0, 0);
    let mut add = |counts: (usize, usize)| {
        compared += counts.0;
        again += counts.1;
    };
    for len in every(LENS.len(), 2) {
        for between in GAPS {
            for (head, tail) in [(0, 0), (0, 4), (4, 0), (4, 4), (1, 1)] {
                for edit in every(EDITS.len(), 2) {
                    for prior in every(PRIORS.len(), 2) {
                        let lens: Vec<u64> = len.iter().map(|&i| LENS[i]).collect();
                        let edits: Vec<Edit> = edit.iter().map(|&i| EDITS[i]).collect();
                        let priors: Vec<Option<i64>> = prior.iter().map(|&i| PRIORS[i]).collect();
                        let (notes, n) = small_song(&lens, &[head, between, tail], &edits, &priors);
                        for silent in 0..4 {
                            add(compare_song(&notes, n, &[0..1, 1..2], silent, &aims));
                        }
                        let merged = std::iter::once(0..2).collect::<Vec<_>>();
                        add(compare_song(&notes, n, &merged, 0, &aims));
                    }
                }
            }
        }
    }
    assert_eq!(compared, 1_840_320);
    assert!(again > 0);
}

/// 音符 3 個の小さい曲のうち、1 つめと 2 つめの間が `first_gap` のものを順に `visit` に渡す。 手の値を持つ音符の
/// 組は `edited_sets`、前の自動の値を持つ音符の組は `valued_sets` (ビットが音符) で、値は組ごとに順に変える。
fn each_three_note_song(
    first_gap: u64,
    edited_sets: &[usize],
    valued_sets: &[usize],
    mut visit: impl FnMut(&[Note], u64),
) {
    const LENS: [u64; 2] = [2, 8];
    const GAPS: [u64; 4] = [0, 2, 3, 9];
    const EDITS: [Edit; 4] = [Some((-3, 0)), Some((3, 0)), Some((0, 3)), Some((0, -3))];
    const PRIORS: [i64; 4] = [3, -3, 1, -2];
    let mut round = 0;
    for len in every(LENS.len(), 3) {
        for between in GAPS {
            for (head, tail) in [(0, 0), (4, 4)] {
                for &edited in edited_sets {
                    for &valued in valued_sets {
                        round += 1;
                        let lens: Vec<u64> = len.iter().map(|&i| LENS[i]).collect();
                        let edits: Vec<Edit> = (0..3)
                            .map(|i| {
                                (edited >> i & 1 == 1)
                                    .then(|| EDITS[(round + i) % 4])
                                    .flatten()
                            })
                            .collect();
                        let priors: Vec<Option<i64>> = (0..3)
                            .map(|i| (valued >> i & 1 == 1).then(|| PRIORS[(round / 4 + i) % 4]))
                            .collect();
                        let gaps = [head, first_gap, between, tail];
                        let (notes, n) = small_song(&lens, &gaps, &edits, &priors);
                        visit(&notes, n);
                    }
                }
            }
        }
    }
}

/// 音符 3 個の総当たりのうち、1 つめと 2 つめの間が `first_gap` のもの。 まとまりは 1 音符ずつで、狙いは -3〜3 の
/// 全部の組。 手の値と前の自動の値は有無の全部の組。
fn compare_three_notes(first_gap: u64) -> usize {
    let aims: Vec<i64> = (-3..=3).collect();
    let all: Vec<usize> = (0..8).collect();
    let mut compared = 0;
    each_three_note_song(first_gap, &all, &all, |notes, n| {
        compared += compare_song(notes, n, &[0..1, 1..2, 2..3], 0, &aims).0;
    });
    compared
}

/// 音符 3 個で、まとまりが 2 音符以上のものと、狙いのないまとまりを持つ総当たり。 狙いは -3・0・3 で、手の値を持つ
/// 音符は 1 つまでに絞る。
#[test]
fn small_songs_of_three_notes_in_clusters_match_the_reference() {
    let aims = [-3, 0, 3];
    // (まとまり, 狙いを持たないまとまりのビット)。 1 音符ずつで全部に狙いがある組は、上の総当たりが調べる。
    let shapes: [(&[Range<usize>], Range<usize>); 4] = [
        (&[0..2, 2..3], 0..4),
        (&[0..1, 1..3], 0..4),
        (std::slice::from_ref(&(0..3)), 0..2),
        (&[0..1, 1..2, 2..3], 1..8),
    ];
    let (mut compared, mut again) = (0, 0);
    for first_gap in [0, 2, 3, 9] {
        let all: Vec<usize> = (0..8).collect();
        each_three_note_song(first_gap, &[0, 1, 2, 4], &all, |notes, n| {
            for (clusters, silent_sets) in &shapes {
                for silent in silent_sets.clone() {
                    let counts = compare_song(notes, n, clusters, silent, &aims);
                    compared += counts.0;
                    again += counts.1;
                }
            }
        });
    }
    assert_eq!(compared, 598_016);
    assert!(again > 0);
}

#[test]
fn small_songs_of_three_notes_touching_first_match_the_reference() {
    assert_eq!(compare_three_notes(0), 1_404_928);
}

#[test]
fn small_songs_of_three_notes_with_a_short_first_gap_match_the_reference() {
    assert_eq!(compare_three_notes(2), 1_404_928);
}

#[test]
fn small_songs_of_three_notes_with_a_first_gap_over_short_match_the_reference() {
    assert_eq!(compare_three_notes(3), 1_404_928);
}

#[test]
fn small_songs_of_three_notes_with_a_long_first_gap_match_the_reference() {
    assert_eq!(compare_three_notes(9), 1_404_928);
}

// ---- 性質テスト ----

/// まとまりの先頭の後ろに続く音符を、同じまとまりに入れる長さ (100 ms 未満)。
const SHORT_NOTE: u64 = 100;

/// 性質を確かめる 1 つの場面。
#[derive(Debug, Clone)]
struct Case {
    /// 手の値と、前の自動の値を持つ音符。
    notes: Vec<Note>,
    cells: Vec<(FrameClass, f32)>,
    silent: Vec<bool>,
    /// 音符が 2 個以上のまとまりで、先頭のものが真なら、選んでいないまとまり (狙いがない) にする。
    unselected: Vec<bool>,
    /// 音符ごとの狙い。 まとまりの先頭のものを使う。
    aims: Vec<i64>,
    /// 1 度かけるときの別の狙い。
    other_aims: Vec<i64>,
}

impl Case {
    fn n(&self) -> u64 {
        self.cells.len() as u64
    }

    fn frames(&self) -> AnalysisFrames {
        let runs: Vec<(u64, FrameClass, f32)> = self
            .cells
            .iter()
            .map(|&(class, db)| (1, class, db))
            .collect();
        frames(&runs, 1)
    }

    /// まとまりの作り方は design doc のとおり。 無音の音符と手で決めた音符は、前と後ろの両方で切る。
    fn clusters(&self, aims: &[i64]) -> Vec<QuantizeCluster> {
        let mut clusters: Vec<QuantizeCluster> = Vec::new();
        let alone = |i: usize| self.silent[i] || self.notes[i].timing.manual.is_some();
        for (i, note) in self.notes.iter().enumerate() {
            let follows = i > 0
                && self.notes[i - 1].src.end == note.src.start
                && note.src.len().0 < SHORT_NOTE
                && !alone(i)
                && !alone(i - 1);
            match clusters.last_mut() {
                Some(last) if follows => last.notes.end = i + 1,
                _ => clusters.push(QuantizeCluster {
                    notes: i..i + 1,
                    aim: (!self.silent[i]).then(|| aims[i]),
                }),
            }
        }
        for cluster in &mut clusters {
            if cluster.notes.len() > 1 && self.unselected[cluster.notes.start] {
                cluster.aim = None;
            }
        }
        clusters
    }
}

fn without_manuals(notes: &[Note]) -> Vec<Note> {
    let mut notes = notes.to_vec();
    notes.iter_mut().for_each(|x| x.timing.manual = None);
    notes
}

fn plan_case(
    case: &Case,
    notes: &[Note],
    frames: &AnalysisFrames,
    aims: &[i64],
) -> Option<QuantizePlan> {
    let params = TimeMapParams::default();
    let phrases = phrases(notes.to_vec());
    plan_quantizes(
        &input(&phrases, frames, case.n(), &params),
        &case.clusters(aims),
    )
}

fn spans(map: &TimeMap) -> Vec<(i64, u64)> {
    map.notes()
        .iter()
        .map(|x| (x.span.start.0, x.span.len.0))
        .collect()
}

/// 場面を通った道。
#[derive(Debug, Default)]
struct Seen {
    planned: usize,
    held: usize,
    moved: usize,
    hand_unmet: usize,
    /// 狙いのない、音符が 2 個以上のまとまりがある場面。
    unaimed_multi: usize,
    /// 今の動く量がそろっていないまとまりがある場面。
    uneven: usize,
    /// かけ直しを比べた回数 (値を消した版に 1 度かけた版から)。
    rerun: usize,
    /// かけ直しを比べた回数 (場面の版から。 前の値を作った後に手の値や無音が変わったものを含む)。
    rerun_from_case: usize,
    /// かけ直しを比べた場面のうち、手で決めた音符のあるもの。
    rerun_with_hand: usize,
}

/// 手順 2 の長さの下限と上限。 有声の長さをここで数えて、式を書き直す。 伸ばせない音符はもとの長さ。
fn len_range(case: &Case, note: &NoteLimits) -> (u64, u64) {
    let (start, end) = (note.src.start.0, note.src.end.0);
    if !note.stretchable {
        return (end - start, end - start);
    }
    let onset_end = end.min(start + 50);
    let vowel = case.cells[onset_end as usize..end as usize]
        .iter()
        .filter(|c| c.0 == FrameClass::Voiced)
        .count() as u64;
    let fixed = (end - start) - vowel;
    (
        (fixed + vowel.div_ceil(2)).max(note.min_len),
        fixed + 2 * vowel,
    )
}

/// 計画を書いた版が、守るべきことをすべて満たすか。 破った性質の名前と内容を返す。
fn check(case: &Case, seen: &mut Seen) -> Result<(), (&'static str, String)> {
    let params = TimeMapParams::default();
    let frames = case.frames();
    let n = case.n();
    let before = &case.notes;
    let Some(plan) = plan_case(case, before, &frames, &case.aims) else {
        // 場面の音符は順に並んでいるので、計画は必ず求まる。
        return Err(("計画が求まらない", format!("{case:?}")));
    };
    seen.planned += 1;
    let after = applied(before, &plan);
    let old_phrases = phrases(before.clone());
    let new_phrases = phrases(after.clone());
    let old_input = input(&old_phrases, &frames, n, &params);
    let new_input = input(&new_phrases, &frames, n, &params);
    let fail =
        |name: &'static str, detail: String| Err((name, format!("{detail}\n{case:?}\n{plan:?}")));

    let settled = settle_quantizes(&new_input);
    if !settled.is_empty() {
        return fail("値と P1 の不一致", format!("{settled:?}"));
    }

    let Some(old_solver) = PlacementSolver::new(&old_input) else {
        return Ok(());
    };
    let limits = old_solver.notes();
    let old_home: Vec<(i64, u64)> = old_solver
        .home()
        .iter()
        .map(|x| (x.start.0, x.len.0))
        .collect();
    let new_home = spans(&resolve_quantized_time_map(&new_input));
    let clusters = case.clusters(&case.aims);
    seen.unaimed_multi += usize::from(
        clusters
            .iter()
            .any(|c| c.aim.is_none() && c.notes.len() > 1),
    );
    seen.uneven += usize::from(clusters.iter().any(|c| {
        let offsets: Vec<i64> = c
            .notes
            .clone()
            .map(|i| old_home[i].0 - limits[i].src.start.0 as i64)
            .collect();
        offsets.windows(2).any(|p| p[0] != p[1])
    }));
    for (i, planned) in plan.notes.iter().enumerate() {
        let src = limits[i].src.start.0 as i64;
        let (current, offset) = (old_home[i].0 - src, planned.offset);
        if new_home[i].0 - src != offset {
            return fail("動く量と P1 の不一致", format!("{i}: {new_home:?}"));
        }
        if planned.held {
            seen.held += 1;
            if offset != current {
                return fail("今のままの音符が動く", format!("{i}: {current} → {offset}"));
            }
            continue;
        }
        seen.moved += usize::from(offset != 0);
        // 0・狙い・全音符の今の値の間にある (前の値がなければ、0 と狙いの間)。 前の値があると、今のままの
        // 音符や手で決めた音符の並びの限界が 0 を許さないことがあり、隣のまとまりを通して伝わる。
        let aim = clusters
            .iter()
            .find(|c| c.notes.contains(&i))
            .and_then(|c| c.aim)
            .unwrap_or(0);
        let (low, high) = old_home
            .iter()
            .zip(limits)
            .map(|(home, note)| home.0 - note.src.start.0 as i64)
            .chain([aim])
            .fold((0, 0), |(l, h), v| (l.min(v), h.max(v)));
        if offset < low || offset > high {
            return fail(
                "狙いを越える",
                format!("{i}: aim {aim} offset {offset} current {current}"),
            );
        }
    }
    for cluster in &clusters {
        let members = &plan.notes[cluster.notes.clone()];
        if members
            .windows(2)
            .any(|p| !p[0].held && p[0].offset != p[1].offset)
        {
            return fail("まとまりの中で動く量が違う", format!("{cluster:?}"));
        }
    }

    // 母音の伸縮比。
    for (i, note) in limits.iter().enumerate() {
        if !note.stretchable {
            continue;
        }
        let (shortest, longest) = len_range(case, note);
        let (old, new) = (old_home[i].1, new_home[i].1);
        // 今のままの音符は長さの希望を変えないので、上限を超える希望 (P1 とずれた版の値) があれば、隣が離れて
        // 空いた所へ希望まで伸びる。 後ろの間の長さが変わらなければ、長さは次の音符の開始で決まるので、当てない。
        let wished = before[i]
            .timing
            .quantize
            .filter(|_| plan.notes[i].held && !old_solver.gaps()[i + 1].keeps_len())
            .map_or(0, |value| value.len.0);
        if new < shortest.min(old) || new > longest.max(old).max(wished) {
            return fail(
                "母音の伸縮比",
                format!("{i}: {old} → {new} ({shortest}..={longest})"),
            );
        }
    }

    // 手で決めた音符の聞こえる位置。
    let heard_before = resolve_time_map(&old_input);
    let heard_after = resolve_time_map(&new_input);
    for (i, note) in before.iter().enumerate() {
        let Some(manual) = note.timing.manual else {
            continue;
        };
        let (old, new) = (spans(&heard_before)[i], spans(&heard_after)[i]);
        seen.hand_unmet += usize::from(old != (manual.start.0, manual.len.0));
        if old != new {
            return fail("手で決めた音符が動く", format!("{i}: {old:?} → {new:?}"));
        }
    }

    // 手の値をすべて消した版の仕上がりは P1。
    let bare_phrases = phrases(without_manuals(&after));
    let bare = resolve_time_map(&input(&bare_phrases, &frames, n, &params));
    if spans(&bare) != new_home {
        return fail(
            "手の値を消した版が P1 と違う",
            format!("{:?}", spans(&bare)),
        );
    }

    Ok(())
}

/// design doc の「前の補正との関係」の 2 種類の音符が、`notes` からの計画 `plan` にあるか。 今のままとする音符か、
/// かけ直す前の配置で長さが下限か上限の外にある音符 (手で決めていない音符は聞こえる長さと補正だけの配置の長さ、
/// 手で決めた音符は補正だけの配置の長さ)。
fn has_exempt_notes(
    case: &Case,
    notes: &[Note],
    frames: &AnalysisFrames,
    plan: &QuantizePlan,
) -> bool {
    if plan.notes.iter().any(|x| x.held) {
        return true;
    }
    let params = TimeMapParams::default();
    let phrases = phrases(notes.to_vec());
    let input = input(&phrases, frames, case.n(), &params);
    let Some(solver) = PlacementSolver::new(&input) else {
        return true;
    };
    let heard = spans(&resolve_time_map(&input));
    let home = spans(&resolve_quantized_time_map(&input));
    solver.notes().iter().enumerate().any(|(i, limits)| {
        let (shortest, longest) = len_range(case, limits);
        let outside = |len: u64| len < shortest || len > longest;
        outside(home[i].1) || (notes[i].timing.manual.is_none() && outside(heard[i].1))
    })
}

/// 自動の値を消した版に直接かけた版と、`before` (自動の値を持つ版) にかけ直した版が同じになる。 違ってよいのは
/// 2 種類の音符とその限界の影響を受ける音符だけなので、どちらかの計算に 2 種類の音符がある場面は比べない。 比べたら
/// 真。
fn check_rerun(case: &Case, before: &[Note]) -> Result<bool, (&'static str, String)> {
    let frames = case.frames();
    let mut fresh = case.notes.clone();
    fresh.iter_mut().for_each(|x| x.timing.quantize = None);
    let (Some(direct), Some(again)) = (
        plan_case(case, &fresh, &frames, &case.aims),
        plan_case(case, before, &frames, &case.aims),
    ) else {
        return Err(("計画が求まらない", format!("{case:?}")));
    };
    if has_exempt_notes(case, &fresh, &frames, &direct)
        || has_exempt_notes(case, before, &frames, &again)
    {
        return Ok(false);
    }
    let values = |notes: &[Note]| -> Vec<Option<OutputSpan>> {
        notes.iter().map(|x| x.timing.quantize).collect()
    };
    let direct = values(&applied(&fresh, &direct));
    let again = values(&applied(before, &again));
    if again == direct {
        return Ok(true);
    }
    Err((
        "かけ直しが前の補正による",
        format!(
            "before {:?}\nagain {again:?}\ndirect {direct:?}\n{case:?}",
            values(before)
        ),
    ))
}

/// かけ直しを 2 通りで確かめる。 値を消した版に別の狙いで 1 度かけた版からと、場面の版から。
fn check_reruns(case: &Case, seen: &mut Seen) -> Result<(), (&'static str, String)> {
    let frames = case.frames();
    let mut fresh = case.notes.clone();
    fresh.iter_mut().for_each(|x| x.timing.quantize = None);
    let Some(first) = plan_case(case, &fresh, &frames, &case.other_aims) else {
        return Err(("計画が求まらない", format!("{case:?}")));
    };
    let from_once = check_rerun(case, &applied(&fresh, &first))?;
    let from_case = check_rerun(case, &case.notes)?;
    seen.rerun += usize::from(from_once);
    seen.rerun_from_case += usize::from(from_case);
    if case.notes.iter().any(|x| x.timing.manual.is_some()) {
        seen.rerun_with_hand += usize::from(from_once) + usize::from(from_case);
    }
    Ok(())
}

/// 短い音符 (100 ms 未満) と、くっついた境が多い場面。 音符の中はすべて有声。
fn short_scene(rng: &mut Rng) -> RandomScene {
    let mut notes = Vec::new();
    let mut cursor = if rng.below(3) == 0 { 0 } else { rng.below(300) };
    for index in 0..2 + rng.below(6) {
        if index > 0 {
            cursor += match rng.below(8) {
                0..=4 => 0,
                5 => 1 + rng.below(10),
                6 => 11,
                _ => 12 + rng.below(150),
            };
        }
        let len = match rng.below(4) {
            0 => 1 + rng.below(50),
            1 | 2 => 51 + rng.below(49),
            _ => 100 + rng.below(300),
        };
        let manual = (rng.below(3) != 0).then(|| {
            let start = cursor as i64 + rng.below(401) as i64 - 200;
            (start, rng.below(700))
        });
        notes.push((cursor, cursor + len, manual));
        cursor += len;
    }
    let tail = if rng.below(3) == 0 { 0 } else { rng.below(300) };
    let source_len = (cursor + tail).max(1) as usize;
    let cells = vec![(FrameClass::Voiced, -10.0); source_len];
    RandomScene { notes, cells }
}

/// `random_scene` か `short_scene` から作る場面。 短い間、手で決めた音符、無音、選んでいないまとまり、前の自動の値を
/// 混ぜる。
fn random_case(rng: &mut Rng) -> Case {
    let scene = if rng.below(2) == 0 {
        random_scene_around(rng, 10)
    } else {
        short_scene(rng)
    };
    let mut notes = build_notes(&scene.notes);
    let mut cells = scene.cells.clone();
    // 半分の場面は、音符の中をすべて有声にする (長い母音を作る)。
    if rng.below(2) == 0 {
        for note in &notes {
            for cell in &mut cells[note.src.start.0 as usize..note.src.end.0 as usize] {
                *cell = (FrameClass::Voiced, -10.0);
            }
        }
    }
    let kept = 1 + rng.below(4);
    for note in &mut notes {
        if rng.below(kept + 1) != 0 {
            note.timing.manual = None;
        }
    }
    let count = notes.len();
    let silent: Vec<bool> = (0..count).map(|_| rng.below(8) == 0).collect();
    let unselected =
        |rng: &mut Rng| -> Vec<bool> { (0..count).map(|_| rng.below(2) == 0).collect() };
    let aims = |rng: &mut Rng| -> Vec<i64> {
        (0..count)
            .map(|_| match rng.below(8) {
                0 => 0,
                1 => rng.below(20001) as i64 - 10000,
                _ => rng.below(401) as i64 - 200,
            })
            .collect()
    };
    let mut case = Case {
        unselected: unselected(rng),
        silent: silent.clone(),
        aims: aims(rng),
        other_aims: aims(rng),
        notes,
        cells,
    };
    // 前の自動の値は、前の計画の結果にする (P1 と一致する)。 前の計画は、手の値と無音と選んだまとまりが今と違う
    // こともある。 まとまりの組み方が変わると、今の動く量がそろわないまとまりができる。
    let frames = case.frames();
    for _ in 0..rng.below(3) {
        let previous_aims = aims(rng);
        let mut previous = case.clone();
        previous.unselected = unselected(rng);
        if rng.below(2) == 0 {
            previous.silent = (0..count).map(|_| rng.below(8) == 0).collect();
        }
        let notes = if rng.below(2) == 0 {
            without_manuals(&case.notes)
        } else {
            case.notes.clone()
        };
        previous.notes = notes.clone();
        if let Some(plan) = plan_case(&previous, &notes, &frames, &previous_aims) {
            case.notes = applied(&case.notes, &plan);
        }
    }
    case
}

#[test]
fn random_scenes_keep_every_condition() {
    let mut rng = Rng(0x5BE0_CD19_137E_2179);
    let mut seen = Seen::default();
    for round in 0..3000 {
        let case = random_case(&mut rng);
        let result = check(&case, &mut seen).and_then(|()| check_reruns(&case, &mut seen));
        let failure = result.err();
        assert!(failure.is_none(), "round {round}: {failure:?}");
    }
    assert_eq!(seen.planned, 3000, "{seen:?}");
    assert!(seen.held >= 1000, "{seen:?}");
    assert!(seen.moved >= 1000, "{seen:?}");
    assert!(seen.hand_unmet >= 100, "{seen:?}");
    assert!(seen.unaimed_multi >= 100, "{seen:?}");
    assert!(seen.uneven >= 20, "{seen:?}");
    assert!(seen.rerun >= 100, "{seen:?}");
    assert!(seen.rerun_from_case >= 100, "{seen:?}");
    assert!(seen.rerun_with_hand >= 8, "{seen:?}");
}

/// 伸ばせる音符と伸ばせない短い音符がくっついて並び、手で決めた音符がない場面。 前の計画と今とで無音が違うので、
/// まとまりが組み替わり、今の動く量がそろわないまとまりができる。
fn regrouped_case(rng: &mut Rng) -> Case {
    let mut cursor = if rng.below(2) == 0 { 0 } else { rng.below(100) };
    let mut notes = Vec::new();
    let mut ranges = Vec::new();
    let count = 3 + rng.below(4);
    for i in 0..count {
        let len = if i > 0 && rng.below(2) == 0 {
            20 + rng.below(31)
        } else {
            100 + rng.below(200)
        };
        notes.push(note(i + 1, cursor, cursor + len));
        ranges.push((cursor, cursor + len));
        cursor += len;
    }
    let n = cursor + rng.below(2) * rng.below(100);
    let analysis = standard_frames(&ranges, n);
    let cells = cells_of(&analysis);
    let silent = |rng: &mut Rng| -> Vec<bool> { (0..count).map(|_| rng.below(3) == 0).collect() };
    let aims = |rng: &mut Rng| -> Vec<i64> {
        let all = rng.below(121) as i64 - 60;
        (0..count).map(|_| all).collect()
    };
    let mut case = Case {
        silent: silent(rng),
        unselected: vec![false; notes.len()],
        aims: aims(rng),
        other_aims: aims(rng),
        notes,
        cells,
    };
    let mut previous = case.clone();
    previous.silent = silent(rng);
    let previous_aims = aims(rng);
    if let Some(plan) = plan_case(&previous, &case.notes, &analysis, &previous_aims) {
        case.notes = applied(&case.notes, &plan);
    }
    case
}

/// まとまりが組み替わって解き直す場面でも、計画は求まり、守るべきことを満たす。
#[test]
fn regrouped_scenes_always_have_a_plan() {
    let mut rng = Rng(0x9B05_688C_2B3E_6C1F);
    let mut seen = Seen::default();
    // 解がなく、そろっていないまとまりを今のままにして解き直した場面。 手で決めた音符がないので、狙いのある
    // まとまりが今のままになるのは、解き直したときだけである。
    let mut solved_again = 0;
    for round in 0..3000 {
        let case = regrouped_case(&mut rng);
        let result = check(&case, &mut seen).and_then(|()| check_reruns(&case, &mut seen));
        let failure = result.err();
        assert!(failure.is_none(), "round {round}: {failure:?}");
        let frames = case.frames();
        let plan = plan_case(&case, &case.notes, &frames, &case.aims);
        assert!(plan.is_some(), "round {round}");
        let Some(plan) = plan else { continue };
        solved_again += usize::from(
            case.clusters(&case.aims)
                .iter()
                .any(|c| c.aim.is_some() && plan.notes[c.notes.start].held),
        );
    }
    assert_eq!(seen.planned, 3000, "{seen:?}");
    assert!(seen.uneven >= 100, "{seen:?}");
    assert!(solved_again >= 10, "{solved_again} {seen:?}");
}

/// `random_case` の前の自動の値を、P1 とずれた値に置き換えた場面 (壊れたファイルや、限界の数値を変えた版)。
fn shifted_case(rng: &mut Rng) -> Case {
    let mut case = random_case(rng);
    for note in &mut case.notes {
        if rng.below(2) == 0 {
            continue;
        }
        let start = match rng.below(10) {
            0 => i64::MIN,
            1 => i64::MAX,
            _ => note.src.start.0 as i64 + rng.below(801) as i64 - 400,
        };
        let len = match rng.below(10) {
            0 => 0,
            1 => u64::MAX,
            _ => rng.below(700),
        };
        note.timing.quantize = Some(span(start, len));
    }
    case
}

/// 前の自動の値が P1 とずれた版でも、書いた値と `offset` は P1 と一致し、手で決めた音符は動かない。
#[test]
fn scenes_with_values_off_p1_keep_every_condition() {
    let mut rng = Rng(0x1F83_D9AB_FB41_BD6B);
    let mut seen = Seen::default();
    for round in 0..3000 {
        let case = shifted_case(&mut rng);
        let failure = check(&case, &mut seen).err();
        assert!(failure.is_none(), "round {round}: {failure:?}");
    }
    assert_eq!(seen.planned, 3000, "{seen:?}");
    assert!(seen.held >= 1000, "{seen:?}");
    assert!(seen.moved >= 1000, "{seen:?}");
    assert!(seen.hand_unmet >= 100, "{seen:?}");
}

/// (前の間, 長さ, 手の値の (開始の差, 長さの差), 無音, 狙い, 別の狙い, 前の計画の狙い, 選んでいない)。
type NotePlan = (
    u64,
    u64,
    Option<(i64, i64)>,
    bool,
    i64,
    i64,
    Option<i64>,
    bool,
);

fn note_plan() -> impl Strategy<Value = NotePlan> {
    let aim = || prop_oneof![1 => Just(0i64), 6 => -200i64..=200, 1 => -3000i64..=3000];
    (
        prop_oneof![3 => Just(0u64), 3 => 1u64..=10, 1 => Just(11u64), 3 => 12u64..300],
        prop_oneof![1 => 1u64..=50, 2 => 51u64..100, 4 => 100u64..500],
        prop::option::weighted(0.25, (-200i64..=200, -200i64..=200)),
        prop::bool::weighted(0.1),
        aim(),
        aim(),
        prop::option::weighted(0.5, aim()),
        prop::bool::weighted(0.3),
    )
}

/// 音符の中を有声にした場面。 前の自動の値は、前の狙いを持つ音符だけを動かす計画の結果。
fn built_case(head: u64, plans: &[NotePlan], tail: u64) -> Case {
    let mut cursor = head;
    let mut notes = Vec::new();
    let mut ranges = Vec::new();
    for (i, &(gap, len, edit, ..)) in plans.iter().enumerate() {
        if i > 0 {
            cursor += gap;
        }
        let mut made = note(i as u64 + 1, cursor, cursor + len);
        if let Some((start, grown)) = edit {
            made = with_manual(
                made,
                cursor as i64 + start,
                len.saturating_add_signed(grown),
            );
        }
        notes.push(made);
        ranges.push((cursor, cursor + len));
        cursor += len;
    }
    let n = (cursor + tail).max(1);
    let analysis = standard_frames(&ranges, n);
    let cells = cells_of(&analysis);
    let mut case = Case {
        notes,
        cells,
        unselected: plans.iter().map(|p| p.7).collect(),
        silent: plans.iter().map(|p| p.3).collect(),
        aims: plans.iter().map(|p| p.4).collect(),
        other_aims: plans.iter().map(|p| p.5).collect(),
    };
    let mut previous = case.clone();
    previous.unselected = vec![false; plans.len()];
    previous.silent = plans.iter().map(|p| p.6.is_none()).collect();
    let previous_aims: Vec<i64> = plans.iter().map(|p| p.6.unwrap_or(0)).collect();
    if let Some(plan) = plan_case(&previous, &case.notes, &analysis, &previous_aims) {
        case.notes = applied(&case.notes, &plan);
    }
    case
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 2000,
        // 失敗の記録のファイル (proptest-regressions) をリポジトリに作らない
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn every_scene_keeps_every_condition(
        head in prop_oneof![Just(0u64), Just(1u64), 2u64..300],
        plans in prop::collection::vec(note_plan(), 0..=6),
        tail in prop_oneof![Just(0u64), Just(1u64), 2u64..300],
    ) {
        let case = built_case(head, &plans, tail);
        let mut seen = Seen::default();
        let checked = check(&case, &mut seen).and_then(|()| check_reruns(&case, &mut seen));
        prop_assert!(checked.is_ok(), "{:?}", checked);
    }
}

/// 手の値と自動の値と狙いが極端でも、panic せず、書いた値は P1 と一致する。
#[test]
fn extreme_values_are_settled_without_panic() {
    let ends = [
        (i64::MIN, 0),
        (i64::MIN, u64::MAX),
        (i64::MAX, 0),
        (i64::MAX, u64::MAX),
        (-1, 1),
        (3001, u64::MAX),
        // P1 とずれた値。
        (2000, 300),
    ];
    let ranges = [(1000, 1300), (1300, 1340), (1350, 1650), (2000, 2300)];
    let analysis = standard_frames(&ranges, 3000);
    let params = TimeMapParams::default();
    let mut planned = 0;
    // 音符は順に並んでいるので、値がどれでも計画は求まる。
    for value in ends {
        for hand in ends {
            for aim in [None, Some(i64::MIN), Some(0), Some(i64::MAX)] {
                for edited in 0..4 {
                    let mut notes: Vec<Note> = ranges
                        .iter()
                        .enumerate()
                        .map(|(i, &(s, e))| note(i as u64 + 1, s, e))
                        .collect();
                    for note in &mut notes {
                        note.timing.quantize = Some(span(value.0, value.1));
                    }
                    notes[edited] = with_manual(notes[edited].clone(), hand.0, hand.1);
                    let clusters = each(&[aim; 4], &[0..1, 1..2, 2..3, 3..4]);
                    let old = phrases(notes.clone());
                    let Some(plan) =
                        plan_quantizes(&input(&old, &analysis, 3000, &params), &clusters)
                    else {
                        continue;
                    };
                    planned += 1;
                    let new = phrases(applied(&notes, &plan));
                    assert_eq!(
                        settle_quantizes(&input(&new, &analysis, 3000, &params)),
                        [],
                        "{value:?} {hand:?} {aim:?} {edited}"
                    );
                }
            }
        }
    }
    assert_eq!(planned, 784);
}
