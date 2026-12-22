//! 開始位置と長さの解決。 design doc `### 時間マップ` の「開始位置と長さの決め方」。
//!
//! 音符の開始と終わりを 1 本の鎖 (開始 0、終わり 0、開始 1、終わり 1、…) の変数とみなし、
//! 隣どうしの差の範囲 (音符の長さ、くっついた隣は差 0、間は G 以上) と、動かない値 (手で決めていない
//! 音符の開始、曲の頭と終わり) の条件を、区間の伝播で解く。 鎖は木なので、前向きと後ろ向きの 2 回の
//! 伝播で、各変数が取りうる範囲が過不足なく求まる (手順 1 の範囲)。 手で決めた音符を前から順に、
//! `manual` の開始位置に最も近い値に決め、決めるたびに範囲を求め直す (手順 2)。 長さは、決めた開始位置の
//! 範囲の中で、希望の長さに最も近い値にする (手順 3)。

use crate::Note;

use super::layout::TrackLayout;

/// 解決した後の音符の開始位置と長さ (開始位置補正を足す前の出力時刻)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placement {
    pub start: u64,
    pub len: u64,
}

impl Placement {
    /// 手で決めた音符で、解決した開始位置が `manual` の開始位置と違うか。
    pub(crate) fn start_differs(&self, note: &Note) -> bool {
        note.timing
            .manual
            .is_some_and(|manual| i128::from(manual.start.0) != i128::from(self.start))
    }

    /// 手で決めた音符で、解決した長さが `manual` の長さと違うか。
    pub(crate) fn len_differs(&self, note: &Note) -> bool {
        note.timing
            .manual
            .is_some_and(|manual| manual.len.0 != self.len)
    }
}

/// 音符ごとの開始位置と長さを解決する。 `notes` は元音源時刻の順で、`layout` はその音符から作ったもの。
/// 戻り値は `notes` と同じ順。 手で決めた音符がどの値でも、panic も overflow もしない。
pub(crate) fn resolve_placements(
    notes: &[&Note],
    layout: &TrackLayout,
    source_len: u64,
) -> Vec<Placement> {
    // 呼び出し側は、`layout` を `notes` から作る。 件数が違うのは呼び出し側の誤り。
    debug_assert_eq!(notes.len(), layout.notes.len());
    let count = notes.len().min(layout.notes.len());
    if count == 0 {
        return Vec::new();
    }
    let problem = Problem::new(&notes[..count], layout, source_len);
    problem
        .solve()
        .unwrap_or_else(|| problem.identity_placements())
}

/// 鎖の無限大の代わり。 どの位置も [0, N] に収まるので、N 以上の差は制約にならない。
fn unbounded(source_len: u64) -> i128 {
    i128::from(source_len)
}

/// 鎖の変数の範囲。 変数 `2 * i` は音符 `i` の開始、`2 * i + 1` は終わり。
#[derive(Debug, Clone)]
struct Chain {
    lo: Vec<i128>,
    hi: Vec<i128>,
    /// `step_min[n] <= x[n] - x[n - 1] <= step_max[n]` (n >= 1)。
    step_min: Vec<i128>,
    step_max: Vec<i128>,
}

/// 伝播した後の範囲。 `forward_lo` は前向きの伝播だけの下限 (前の音符との条件だけを含む)。
#[derive(Debug, Clone)]
struct Bounds {
    forward_lo: Vec<i128>,
    lo: Vec<i128>,
    hi: Vec<i128>,
}

impl Chain {
    /// 範囲を伝播する。 空になった変数があれば `None`。
    fn bounds(&self) -> Option<Bounds> {
        let mut lo = self.lo.clone();
        let mut hi = self.hi.clone();
        for n in 1..lo.len() {
            lo[n] = lo[n].max(lo[n - 1].saturating_add(self.step_min[n]));
            hi[n] = hi[n].min(hi[n - 1].saturating_add(self.step_max[n]));
        }
        let forward_lo = lo.clone();
        for n in (1..lo.len()).rev() {
            lo[n - 1] = lo[n - 1].max(lo[n].saturating_sub(self.step_max[n]));
            hi[n - 1] = hi[n - 1].min(hi[n].saturating_sub(self.step_min[n]));
        }
        lo.iter()
            .zip(&hi)
            .all(|(low, high)| low <= high)
            .then_some(Bounds { forward_lo, lo, hi })
    }

    /// 変数 `index` を `value` に決める。
    fn fix(&mut self, index: usize, value: i128) {
        self.lo[index] = value;
        self.hi[index] = value;
    }
}

fn start_var(note: usize) -> usize {
    2 * note
}

fn end_var(note: usize) -> usize {
    2 * note + 1
}

/// 音符 1 つ分の入力。
struct NoteInfo {
    /// もとの開始位置、終わり、長さ。
    src_start: i128,
    src_end: i128,
    src_len: i128,
    min_len: i128,
    stretchable: bool,
    /// 手で決めた音符の `manual` の開始位置と、希望の長さ。 手で決めていなければ `None`。
    manual: Option<ManualWish>,
}

#[derive(Clone, Copy)]
struct ManualWish {
    start: i128,
    /// 希望の長さ。 最短の長さより短ければ最短の長さ、伸ばせない音符ならもとの長さ。
    desired_len: i128,
}

impl NoteInfo {
    fn is_manual(&self) -> bool {
        self.manual.is_some()
    }
}

struct Problem {
    infos: Vec<NoteInfo>,
    /// `glued[i]`: 音符 `i` の前の間が 0 フレーム (`i == infos.len()` は終わりの間)。
    glued: Vec<bool>,
    chain: Chain,
    source_len: u64,
}

impl Problem {
    fn new(notes: &[&Note], layout: &TrackLayout, source_len: u64) -> Problem {
        let count = notes.len();
        let infos: Vec<NoteInfo> = (0..count)
            .map(|i| {
                let note_layout = &layout.notes[i];
                let src_len = i128::from(
                    note_layout
                        .src
                        .end
                        .0
                        .saturating_sub(note_layout.src.start.0),
                );
                let min_len = i128::from(note_layout.min_len);
                let stretchable = note_layout.stretchable();
                let manual = notes[i].timing.manual.map(|manual| ManualWish {
                    start: i128::from(manual.start.0),
                    desired_len: if stretchable {
                        i128::from(manual.len.0).max(min_len)
                    } else {
                        src_len
                    },
                });
                NoteInfo {
                    src_start: i128::from(note_layout.src.start.0),
                    src_end: i128::from(note_layout.src.end.0),
                    src_len,
                    min_len,
                    stretchable,
                    manual,
                }
            })
            .collect();
        let glued: Vec<bool> = (0..=count)
            .map(|i| layout.gaps[i].src.start.0 >= layout.gaps[i].src.end.0)
            .collect();
        let chain = Self::build_chain(&infos, &glued, layout, source_len);
        Problem {
            infos,
            glued,
            chain,
            source_len,
        }
    }

    fn build_chain(
        infos: &[NoteInfo],
        glued: &[bool],
        layout: &TrackLayout,
        source_len: u64,
    ) -> Chain {
        let count = infos.len();
        let big = unbounded(source_len);
        let total = i128::from(source_len);
        let vars = 2 * count;
        let mut chain = Chain {
            lo: vec![0; vars],
            hi: vec![total; vars],
            step_min: vec![0; vars],
            step_max: vec![big; vars],
        };
        for (i, info) in infos.iter().enumerate() {
            let next_glued_manual = i + 1 < count && glued[i + 1] && infos[i + 1].is_manual();
            // 音符の長さの範囲。
            let (len_min, len_max) = match info.manual {
                _ if !info.stretchable => (info.src_len, info.src_len),
                None => (info.min_len, big),
                Some(_) if next_glued_manual => (info.min_len, big),
                Some(wish) if i + 1 < count && !glued[i + 1] => (info.min_len, wish.desired_len),
                Some(wish) => {
                    // くっついた手で決めていない音符、または曲の終わり: もとと希望の間。
                    (
                        info.src_len.min(wish.desired_len),
                        info.src_len.max(wish.desired_len),
                    )
                }
            };
            chain.step_min[end_var(i)] = len_min;
            chain.step_max[end_var(i)] = len_max;
            // 前の間。
            if i > 0 {
                let gap = if glued[i] {
                    (0, 0)
                } else {
                    (i128::from(layout.gaps[i].limit_len), big)
                };
                chain.step_min[start_var(i)] = gap.0;
                chain.step_max[start_var(i)] = gap.1;
            }
            // 動かない開始位置: 手で決めていない音符は、手で決めた音符のすぐ後ろにくっついた
            // 伸ばせるものだけが動く。
            let follows_manual = i > 0 && glued[i] && infos[i - 1].is_manual();
            if !info.is_manual() && !(follows_manual && info.stretchable) {
                chain.fix(start_var(i), info.src_start);
            }
            // 手で決めていない音符の終わりは、もとの位置より後ろへ動かない (次がくっついた手で決めた
            // 音符のときを除く)。
            if !info.is_manual() && !next_glued_manual {
                let cap = info.src_end;
                chain.hi[end_var(i)] = chain.hi[end_var(i)].min(cap);
            }
        }
        if count == 0 {
            return chain;
        }
        // 曲の頭と終わり。
        let head_limit = i128::from(layout.gaps[0].limit_len);
        chain.lo[0] = chain.lo[0].max(head_limit);
        if glued[0] {
            chain.hi[0] = 0;
        }
        let last = end_var(count - 1);
        chain.hi[last] =
            chain.hi[last].min(total.saturating_sub(i128::from(layout.gaps[count].limit_len)));
        if glued[count] {
            chain.lo[last] = total;
        }
        chain
    }

    /// もとの配置 (音源の長さで切ったもの)。
    fn identity_placements(&self) -> Vec<Placement> {
        self.infos
            .iter()
            .map(|info| Placement {
                start: to_u64(info.src_start),
                len: to_u64(info.src_len),
            })
            .collect()
    }

    /// くっついた次が手で決めていない、伸ばせない音符か、終わりの間が 0 フレームの最後の音符か。
    /// 終わりが動かない音符で、手順 4 の例外を当てる。
    fn has_fixed_end(&self, i: usize) -> bool {
        let count = self.infos.len();
        if i + 1 == count {
            self.glued[count]
        } else {
            self.glued[i + 1] && !self.infos[i + 1].is_manual() && !self.infos[i + 1].stretchable
        }
    }

    fn solve(&self) -> Option<Vec<Placement>> {
        let count = self.infos.len();
        let mut chain = self.chain.clone();
        let initial = chain.bounds()?;
        // 手順 1 の範囲の中の、`manual` の開始位置に最も近い値。 D の希望の位置。
        let hoped: Vec<Option<i128>> = self
            .infos
            .iter()
            .enumerate()
            .map(|(i, info)| {
                info.manual.map(|wish| {
                    clamp(
                        wish.start,
                        initial.lo[start_var(i)],
                        initial.hi[start_var(i)],
                    )
                })
            })
            .collect();
        for i in 0..count {
            let Some(wish) = self.infos[i].manual else {
                continue;
            };
            let bounds = chain.bounds()?;
            let start_var = start_var(i);
            let (start_lo, start_hi) = (bounds.lo[start_var], bounds.hi[start_var]);
            let start = if self.has_fixed_end(i) {
                self.start_for_fixed_end(i, wish, &bounds)
            } else {
                clamp(wish.start, start_lo, start_hi)
            };
            chain.fix(start_var, start);
            // 次がくっついた手で決めていない音符 (C) なら、長さをここで決める。
            let next_glued_auto =
                i + 1 < count && self.glued[i + 1] && !self.infos[i + 1].is_manual();
            if next_glued_auto && !self.has_fixed_end(i) {
                let end = self.end_with_hope(&chain, i, wish, &hoped)?;
                chain.fix(end_var(i), end);
            }
        }
        let bounds = chain.bounds()?;
        let mut placements = Vec::with_capacity(count);
        let mut cursor = 0i128;
        for (i, info) in self.infos.iter().enumerate() {
            let start = bounds.lo[start_var(i)];
            let end = match info.manual {
                Some(wish) => clamp(
                    start.saturating_add(wish.desired_len),
                    bounds.lo[end_var(i)],
                    bounds.hi[end_var(i)],
                ),
                None => bounds.hi[end_var(i)],
            };
            if start < cursor || end < start || end > i128::from(self.source_len) {
                return None;
            }
            cursor = end;
            placements.push(Placement {
                start: to_u64(start),
                len: to_u64(end - start),
            });
        }
        Some(placements)
    }

    /// 終わりが動かない音符の開始位置 (手順 4)。
    fn start_for_fixed_end(&self, i: usize, wish: ManualWish, bounds: &Bounds) -> i128 {
        let info = &self.infos[i];
        let (start_lo, start_hi) = (bounds.lo[start_var(i)], bounds.hi[start_var(i)]);
        let fixed_end = bounds.lo[end_var(i)];
        // `manual` の開始位置を、前の音符との条件だけに収めた位置。
        let candidate = wish.start.max(bounds.forward_lo[start_var(i)]);
        let len = fixed_end.saturating_sub(candidate);
        let (between_min, between_max) = (
            info.src_len.min(wish.desired_len),
            info.src_len.max(wish.desired_len),
        );
        if (start_lo..=start_hi).contains(&candidate) && (between_min..=between_max).contains(&len)
        {
            candidate
        } else {
            clamp(info.src_start, start_lo, start_hi)
        }
    }

    /// 音符 `i` (開始を決めた後) の終わり。 希望の長さから始め、次の手で決めた音符 D が希望の位置に
    /// 置けないなら、もとの長さへ近づける (手順 3)。
    fn end_with_hope(
        &self,
        chain: &Chain,
        i: usize,
        wish: ManualWish,
        hoped: &[Option<i128>],
    ) -> Option<i128> {
        let own = chain.bounds()?;
        let end_var = end_var(i);
        let (real_lo, real_hi) = (own.lo[end_var], own.hi[end_var]);
        let desired_end = own.lo[start_var(i)].saturating_add(wish.desired_len);
        let next_manual = (i + 1..self.infos.len()).find(|&j| self.infos[j].is_manual());
        let tentative = next_manual.and_then(|j| {
            let mut trial = chain.clone();
            trial.fix(start_var(j), hoped[j]?);
            trial.bounds()
        });
        Some(match (next_manual, tentative) {
            // D が希望の位置に置ける範囲で、希望の長さに最も近く。
            (_, Some(bounds)) => clamp(desired_end, bounds.lo[end_var], bounds.hi[end_var]),
            // D が希望の位置に置けない: もとの長さまで戻し、D は後ろへ送られる。
            (Some(_), None) => real_lo,
            (None, None) => clamp(desired_end, real_lo, real_hi),
        })
    }
}

fn clamp(value: i128, lo: i128, hi: i128) -> i128 {
    value.max(lo).min(hi)
}

fn to_u64(value: i128) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::super::layout::layout_track;
    use super::super::params::{TimeMapParams, lengths};
    use super::*;
    use crate::{AnalysisFrames, FrameClass};

    /// (開始位置, 長さ, 開始位置の印, 長さの印)。
    type Out = (u64, u64, bool, bool);

    /// (元の開始, 元の終わり, `manual` の (開始, 長さ))。
    type Spec = (u64, u64, Option<(i64, u64)>);

    fn build(spec: &[Spec]) -> Vec<Note> {
        spec.iter()
            .enumerate()
            .map(|(index, &(start, end, manual))| {
                let base = note(index as u64 + 1, start, end);
                match manual {
                    Some((manual_start, manual_len)) => with_manual(base, manual_start, manual_len),
                    None => base,
                }
            })
            .collect()
    }

    fn run_with(frames: &AnalysisFrames, notes: &[Note], n: u64) -> Vec<Out> {
        let refs: Vec<&Note> = notes.iter().collect();
        let lengths = lengths(&TimeMapParams::default(), SAMPLE_RATE);
        let layout = layout_track(&refs, frames, n, &lengths);
        let placements = resolve_placements(&refs, &layout, n);
        refs.iter()
            .zip(&placements)
            .map(|(note, placement)| {
                (
                    placement.start,
                    placement.len,
                    placement.start_differs(note),
                    placement.len_differs(note),
                )
            })
            .collect()
    }

    /// 音符の中が `Voiced`、間が `Silence` の標準のフレームで解決する。
    fn run(spec: &[Spec], n: u64) -> Vec<Out> {
        let ranges: Vec<(u64, u64)> = spec.iter().map(|&(start, end, _)| (start, end)).collect();
        run_with(&standard_frames(&ranges, n), &build(spec), n)
    }

    /// 手で決めていない音符 (開始, 終わり)。
    fn auto(start: u64, end: u64) -> Spec {
        (start, end, None)
    }

    /// 手で決めた音符 (開始, 終わり, manual の開始, manual の長さ)。
    fn manual(start: u64, end: u64, manual_start: i64, manual_len: u64) -> Spec {
        (start, end, Some((manual_start, manual_len)))
    }

    /// T1 の A・B・C・E。 B の `manual` だけ変える。
    fn glued_scene(b_manual: (i64, u64)) -> Vec<Spec> {
        vec![
            auto(1000, 1300),
            manual(1300, 1600, b_manual.0, b_manual.1),
            auto(1600, 1900),
            auto(2500, 2800),
        ]
    }

    #[test]
    fn glued_neighbors_absorb_the_move() {
        assert_eq!(
            run(&glued_scene((1400, 300)), 3000),
            vec![
                (1000, 400, false, false),
                (1400, 300, false, false),
                (1700, 200, false, false),
                (2500, 300, false, false),
            ]
        );
        assert_eq!(
            run(&glued_scene((1200, 300)), 3000),
            vec![
                (1000, 200, false, false),
                (1200, 300, false, false),
                (1500, 400, false, false),
                (2500, 300, false, false),
            ]
        );
    }

    #[test]
    fn one_frame_gap_does_not_shrink() {
        let scene = |b_manual: (i64, u64)| {
            vec![
                auto(1000, 1299),
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1600, 1900),
            ]
        };
        assert_eq!(
            run(&scene((1200, 300)), 3000),
            vec![
                (1000, 199, false, false),
                (1200, 300, false, false),
                (1500, 400, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1400, 300)), 3000),
            vec![
                (1000, 299, false, false),
                (1400, 300, false, false),
                (1700, 200, false, false),
            ]
        );
    }

    /// T2・T3 の A [1000,1300)、B [1400,1700)、C [1800,2100) (間 100、G 10)。
    fn gap_scene(b_manual: (i64, u64)) -> Vec<Spec> {
        vec![
            auto(1000, 1300),
            manual(1400, 1700, b_manual.0, b_manual.1),
            auto(1800, 2100),
        ]
    }

    #[test]
    fn gaps_absorb_first() {
        let c = (1800, 300, false, false);
        assert_eq!(
            run(&gap_scene((1490, 300)), 3000),
            vec![(1000, 300, false, false), (1490, 300, false, false), c]
        );
        assert_eq!(
            run(&gap_scene((1491, 300)), 3000),
            vec![(1000, 300, false, false), (1491, 299, false, true), c]
        );
        assert_eq!(
            run(&gap_scene((1310, 300)), 3000),
            vec![(1000, 300, false, false), (1310, 300, false, false), c]
        );
        assert_eq!(
            run(&gap_scene((1309, 300)), 3000),
            vec![(1000, 299, false, false), (1309, 300, false, false), c]
        );
    }

    #[test]
    fn stops_at_min_len() {
        let c = (1800, 300, false, false);
        let a = (1000, 300, false, false);
        assert_eq!(
            run(&gap_scene((1690, 300)), 3000),
            vec![a, (1690, 100, false, true), c]
        );
        assert_eq!(
            run(&gap_scene((1691, 300)), 3000),
            vec![a, (1690, 100, true, true), c]
        );
        assert_eq!(
            run(&gap_scene((1110, 300)), 3000),
            vec![(1000, 100, false, false), (1110, 300, false, false), c]
        );
        assert_eq!(
            run(&gap_scene((1109, 300)), 3000),
            vec![(1000, 100, false, false), (1110, 300, true, false), c]
        );
    }

    #[test]
    fn changing_len_moves_the_glued_next() {
        let e = (2500, 300, false, false);
        let a = (1000, 300, false, false);
        assert_eq!(
            run(&glued_scene((1300, 400)), 3000),
            vec![a, (1300, 400, false, false), (1700, 200, false, false), e]
        );
        assert_eq!(
            run(&glued_scene((1300, 500)), 3000),
            vec![a, (1300, 500, false, false), (1800, 100, false, false), e]
        );
        assert_eq!(
            run(&glued_scene((1300, 501)), 3000),
            vec![a, (1300, 500, false, true), (1800, 100, false, false), e]
        );
        assert_eq!(
            run(&glued_scene((1300, 200)), 3000),
            vec![a, (1300, 200, false, false), (1500, 400, false, false), e]
        );
        // B と C の間が 100 (C [1700,2000))。 間は G (10) まで縮み、それでも足りなければ B が縮む。
        let with_gap = |b_manual: (i64, u64)| {
            vec![
                auto(1000, 1300),
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1700, 2000),
            ]
        };
        let c = (1700, 300, false, false);
        assert_eq!(
            run(&with_gap((1300, 390)), 3000),
            vec![a, (1300, 390, false, false), c]
        );
        assert_eq!(
            run(&with_gap((1300, 391)), 3000),
            vec![a, (1300, 390, false, true), c]
        );
        assert_eq!(
            run(&with_gap((1300, 200)), 3000),
            vec![a, (1300, 200, false, false), c]
        );
    }

    #[test]
    fn manual_neighbors() {
        let scene = |a_manual: (i64, u64), b_manual: (i64, u64)| {
            vec![
                manual(1000, 1300, a_manual.0, a_manual.1),
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1600, 1900),
            ]
        };
        assert_eq!(
            run(&scene((1000, 300), (1250, 300)), 3000),
            vec![
                (1000, 250, false, true),
                (1250, 300, false, false),
                (1550, 350, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1000, 300), (1100, 300)), 3000),
            vec![
                (1000, 100, false, true),
                (1100, 300, false, false),
                (1400, 500, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1000, 300), (1099, 300)), 3000),
            vec![
                (1000, 100, false, true),
                (1100, 300, true, false),
                (1400, 500, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1000, 300), (1350, 300)), 3000),
            vec![
                (1000, 350, false, true),
                (1350, 300, false, false),
                (1650, 250, false, false),
            ]
        );
        assert_eq!(
            run(&scene((1100, 300), (1400, 300)), 3000),
            vec![
                (1100, 300, false, false),
                (1400, 300, false, false),
                (1700, 200, false, false),
            ]
        );
    }

    #[test]
    fn gap_between_manual_notes_extends_and_keeps_when_moved_together() {
        // 手で決めた A [1000,1300) と B [1400,1700) の間が 100。 B を離すと間が延び、A は変わらない。
        let scene = |a_manual: (i64, u64), b_manual: (i64, u64)| {
            vec![
                manual(1000, 1300, a_manual.0, a_manual.1),
                manual(1400, 1700, b_manual.0, b_manual.1),
            ]
        };
        assert_eq!(
            run(&scene((1000, 300), (1500, 300)), 3000),
            vec![(1000, 300, false, false), (1500, 300, false, false)]
        );
        // 同じ量 (+50) 動かすと、間は 100 のまま。
        assert_eq!(
            run(&scene((1050, 300), (1450, 300)), 3000),
            vec![(1050, 300, false, false), (1450, 300, false, false)]
        );
    }

    #[test]
    fn manual_next_is_sent_back_when_the_glued_middle_is_at_its_min() {
        // 例 1 の B [1000,1300)・C [1300,1600)・D [1600,1900)。 B は (1150,300)。 C は最短 100 で
        // [1450,1550) になり、D の開始は 1550 (希望が 1550 ならそのまま、1549 なら 1550 へ送られる)。
        let scene = |d_start: i64| {
            vec![
                manual(1000, 1300, 1150, 300),
                auto(1300, 1600),
                manual(1600, 1900, d_start, 300),
            ]
        };
        assert_eq!(
            run(&scene(1550), 3000),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1550, 300, false, false),
            ]
        );
        assert_eq!(
            run(&scene(1549), 3000),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1550, 300, true, false),
            ]
        );
    }

    /// 曲の頭の間 [0,1300)、手で決めた B [1300,1600)、くっついた C [1600, 1600 + c_len)。
    fn short_scene(c_len: u64, b_manual: (i64, u64)) -> Vec<Out> {
        run(
            &[
                manual(1300, 1600, b_manual.0, b_manual.1),
                auto(1600, 1600 + c_len),
            ],
            3000,
        )
    }

    #[test]
    fn short_neighbors() {
        // C が 50 以下 (出だしだけ) なら伸ばせず、B は動かない。
        assert_eq!(
            short_scene(50, (1299, 300)),
            vec![(1300, 300, true, false), (1600, 50, false, false)]
        );
        assert_eq!(
            short_scene(50, (1301, 300)),
            vec![(1300, 300, true, false), (1600, 50, false, false)]
        );
        // 51: 伸ばし部分が 1 フレームできるが、最短の長さがもとの長さと同じなので縮められない。
        assert_eq!(
            short_scene(51, (1301, 300)),
            vec![(1300, 300, true, false), (1600, 51, false, false)]
        );
        assert_eq!(
            short_scene(51, (1299, 300)),
            vec![(1299, 300, false, false), (1599, 52, false, false)]
        );
        // 101: 最短の長さが 100 なので、1 フレームだけ縮められる。
        assert_eq!(
            short_scene(101, (1301, 300)),
            vec![(1301, 300, false, false), (1601, 100, false, false)]
        );
        assert_eq!(
            short_scene(101, (1302, 300)),
            vec![(1301, 300, true, false), (1601, 100, false, false)]
        );
        for c_len in [99, 100] {
            assert_eq!(
                short_scene(c_len, (1301, 300)),
                vec![(1300, 300, true, false), (1600, c_len, false, false)],
                "C の長さ {c_len}"
            );
        }
    }

    #[test]
    fn track_ends_do_not_move() {
        // 曲の頭の間 [0,1000) (G 5)。
        let head = |manual_start: i64| run(&[manual(1000, 1300, manual_start, 300)], 3000);
        assert_eq!(head(5), vec![(5, 300, false, false)]);
        assert_eq!(head(4), vec![(5, 300, true, false)]);
        // 終わりの間 (G 10)。
        let tail = |manual_start: i64, manual_len: u64| {
            run(&[manual(1600, 1900, manual_start, manual_len)], 3000)
        };
        assert_eq!(tail(2690, 300), vec![(2690, 300, false, false)]);
        assert_eq!(tail(2691, 300), vec![(2690, 300, true, false)]);
        assert_eq!(tail(1600, 200), vec![(1600, 200, false, false)]);
        // 終わりの間が 0 フレーム: 音符の終わりは動かない。
        assert_eq!(
            run(&[manual(1600, 1900, 1650, 300)], 1900),
            vec![(1600, 300, true, false)]
        );
        // 曲の頭の間が 0 フレーム: 最初の音符の開始は動かない。
        assert_eq!(
            run(&[manual(0, 300, 10, 300)], 3000),
            vec![(0, 300, true, false)]
        );
        // 曲の頭の間が 1 フレーム: G は 1。
        assert_eq!(
            run(&[manual(1, 301, 0, 300)], 3000),
            vec![(1, 300, true, false)]
        );
        assert_eq!(
            run(&[manual(1, 301, 50, 300)], 3000),
            vec![(50, 300, false, false)]
        );
    }

    /// T9 の B [1000,1300)、C [1300,1600)、D [1600,1900)。 曲の頭の間 [0,1000)、N = 3000。
    fn overlap_scene(
        b_manual: (i64, u64),
        d_manual: Option<(i64, u64)>,
        d_range: (u64, u64),
    ) -> Vec<Spec> {
        vec![
            manual(1000, 1300, b_manual.0, b_manual.1),
            auto(1300, 1600),
            (d_range.0, d_range.1, d_manual),
        ]
    }

    #[test]
    fn limits_overlap_in_order() {
        // 例 1: C が最短になるので D が送られる。
        assert_eq!(
            run(
                &overlap_scene((1150, 300), Some((1500, 300)), (1600, 1900)),
                3000
            ),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1550, 300, true, false),
            ]
        );
        // 例 1 の B を長くしても、もとの長さまで戻した上で D が送られる (B が縮む分は D の希望に足りない)。
        assert_eq!(
            run(
                &overlap_scene((1150, 500), Some((1500, 300)), (1600, 1900)),
                3000
            ),
            vec![
                (1150, 300, false, true),
                (1450, 100, false, false),
                (1550, 300, true, false),
            ]
        );
        // 例 2: B の長さがもとの長さへ戻る。
        assert_eq!(
            run(
                &overlap_scene((1000, 500), Some((1550, 300)), (1600, 1900)),
                3000
            ),
            vec![
                (1000, 450, false, true),
                (1450, 100, false, false),
                (1550, 300, false, false),
            ]
        );
        // D が手で決めていない: D は動かないので B の開始が止まる。
        assert_eq!(
            run(&overlap_scene((1250, 300), None, (1600, 1900)), 3000),
            vec![
                (1200, 300, true, false),
                (1500, 100, false, false),
                (1600, 300, false, false),
            ]
        );
        assert_eq!(
            run(&overlap_scene((1000, 600), None, (1600, 1900)), 3000),
            vec![
                (1000, 500, false, true),
                (1500, 100, false, false),
                (1600, 300, false, false),
            ]
        );
        // C と D の間が 100 (D [1700,2000))。 間が G (10) まで縮み、D が送られる。
        assert_eq!(
            run(
                &overlap_scene((1150, 300), Some((1500, 300)), (1700, 2000)),
                3000
            ),
            vec![
                (1150, 300, false, false),
                (1450, 100, false, false),
                (1560, 300, true, false),
            ]
        );
    }

    #[test]
    fn limits_overlap_with_an_unstretchable_middle_note() {
        // 例 3: C の出だしより後ろ [1350,1600) が全部 Unvoiced で、伸ばせない (最短 300)。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (350, FrameClass::Voiced, -10.0),
                (250, FrameClass::Unvoiced, -30.0),
                (300, FrameClass::Voiced, -10.0),
                (1100, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let notes = build(&overlap_scene((990, 305), None, (1600, 1900)));
        assert_eq!(
            run_with(&frames, &notes, 3000),
            vec![
                (1000, 300, true, true),
                (1300, 300, false, false),
                (1600, 300, false, false),
            ]
        );
    }

    #[test]
    fn same_move_keeps_boundaries() {
        assert_eq!(
            run(
                &[
                    manual(1000, 1300, 1100, 300),
                    manual(1300, 1600, 1400, 300),
                    manual(1600, 1900, 1700, 300),
                ],
                3000
            ),
            vec![
                (1100, 300, false, false),
                (1400, 300, false, false),
                (1700, 300, false, false),
            ]
        );
    }

    #[test]
    fn extreme_manual_values_stay_inside_the_track() {
        let extremes: [(i64, u64); 6] = [
            (i64::MIN, 0),
            (i64::MIN, u64::MAX),
            (i64::MAX, 0),
            (i64::MAX, u64::MAX),
            (-1, 1),
            (3001, u64::MAX),
        ];
        for &(start, len) in &extremes {
            let out = run(
                &[
                    auto(1000, 1300),
                    manual(1300, 1600, start, len),
                    auto(1600, 1900),
                    manual(2000, 2300, start, len),
                ],
                3000,
            );
            assert_eq!(out.len(), 4, "manual ({start}, {len})");
            let mut cursor = 0;
            for &(placed_start, placed_len, _, _) in &out {
                assert!(placed_start >= cursor, "manual ({start}, {len}): {out:?}");
                cursor = placed_start + placed_len;
            }
            assert!(cursor <= 3000, "manual ({start}, {len}): {out:?}");
        }
    }

    #[test]
    fn extreme_manual_start_after_a_glued_auto_note_stops_at_its_min_len() {
        // A [1000,1300) (手で決めていない) の後ろにくっついた B [1300,1600) の `manual` が (i64::MIN, 0)。
        // A の最短の長さは出だし 50 + 残す母音 50 = 100 なので、B の開始は 1000 + 100 = 1100 で止まる。
        // 長さ 0 は B の最短の長さ 100 に直され、終わりの間は G (10) 以上なので縮まない。
        // どちらも `manual` と違うので、印は両方真になる。
        assert_eq!(
            run(&[auto(1000, 1300), manual(1300, 1600, i64::MIN, 0)], 3000),
            vec![(1000, 100, false, false), (1100, 100, true, true)]
        );
    }

    #[test]
    fn empty_input_and_overlapping_notes_do_not_panic() {
        assert!(run(&[], 3000).is_empty());
        assert_eq!(run(&[manual(10, 20, 5, 5)], 0).len(), 1);
        let overlapping = run(&[manual(100, 300, 150, 100), manual(200, 400, 0, 50)], 1000);
        assert_eq!(overlapping.len(), 2);
    }

    #[test]
    fn auto_notes_never_report_differences() {
        let out = run(&glued_scene((1400, 300)), 3000);
        assert_eq!(out.len(), 4);
        for index in [0, 2, 3] {
            assert!(!out[index].2 && !out[index].3, "音符 {index}: {out:?}");
        }
    }

    #[test]
    fn fixed_end_keeps_a_start_whose_len_is_between_the_orig_and_the_hoped() {
        // 終わりの間が 0 フレーム (N = 1900)。 動かない終わりまでの長さが、もとと希望の間なら、
        // `manual` の開始位置のまま。
        let at = |manual_start: i64, manual_len: u64| {
            run(&[manual(1600, 1900, manual_start, manual_len)], 1900)
        };
        assert_eq!(at(1650, 250), vec![(1650, 250, false, false)]);
        assert_eq!(at(1640, 260), vec![(1640, 260, false, false)]);
        // 1 フレーム外: もとの開始位置に最も近い位置で、長さは終わりに合わせる。
        assert_eq!(at(1641, 260), vec![(1600, 300, true, true)]);
        assert_eq!(at(1650, 300), vec![(1600, 300, true, false)]);
        // もとより長い希望: 310 まで。
        assert_eq!(at(1590, 310), vec![(1590, 310, false, false)]);
        assert_eq!(at(1589, 310), vec![(1600, 300, true, true)]);
    }

    #[test]
    fn unstretchable_manual_note_moves_rigidly() {
        // B の出だしより後ろが全部 Unvoiced で伸ばせない。 B は長さを変えずに動き、`manual` の長さは使われない。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (50, FrameClass::Voiced, -10.0),
                (250, FrameClass::Unvoiced, -30.0),
                (1700, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let notes = build(&[manual(1000, 1300, 1400, 100)]);
        assert_eq!(
            run_with(&frames, &notes, 3000),
            vec![(1400, 300, false, true)]
        );
    }

    /// 決まった列を返す小さな乱数 (xorshift)。
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, bound: u64) -> u64 {
            self.next() % bound
        }
    }

    fn random_manual(rng: &mut Rng, n: u64) -> Option<(i64, u64)> {
        let start = match rng.below(8) {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => -(rng.below(500) as i64),
            _ => rng.below(n + 500) as i64,
        };
        let len = match rng.below(8) {
            0 => 0,
            1 => u64::MAX,
            _ => rng.below(700),
        };
        (rng.below(3) != 0).then_some((start, len))
    }

    #[test]
    fn random_inputs_keep_the_invariants() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for round in 0..400 {
            let n = 50 + rng.below(3000);
            // 重ならない音符 (間が 0 のものを含む)。
            let mut spec: Vec<Spec> = Vec::new();
            let mut cursor = if rng.below(3) == 0 { 0 } else { rng.below(300) };
            for _ in 0..rng.below(7) {
                let len = 1 + rng.below(400);
                if cursor + len > n {
                    break;
                }
                spec.push((cursor, cursor + len, random_manual(&mut rng, n)));
                cursor += len + if rng.below(2) == 0 { 0 } else { rng.below(200) };
            }
            let mut runs = Vec::new();
            let mut total = 0;
            while total < n {
                let len = 1 + rng.below(40);
                let class = match rng.below(3) {
                    0 => FrameClass::Voiced,
                    1 => FrameClass::Unvoiced,
                    _ => FrameClass::Silence,
                };
                runs.push((len, class, -5.0 - rng.below(65) as f32));
                total += len;
            }
            let analysis = frames(&runs, 1);
            let notes = build(&spec);
            let refs: Vec<&Note> = notes.iter().collect();
            let lengths = lengths(&TimeMapParams::default(), SAMPLE_RATE);
            let layout = layout_track(&refs, &analysis, n, &lengths);
            // 重ならない音符なら、解は必ず見つかる (もとの配置へ逃げない)。
            let problem = Problem::new(&refs, &layout, n);
            let placements = problem
                .solve()
                .unwrap_or_else(|| panic!("round {round}: 解がない {spec:?} n {n}"));
            assert_eq!(placements, resolve_placements(&refs, &layout, n));
            assert_eq!(placements.len(), spec.len());
            let mut cursor = 0;
            for (i, placement) in placements.iter().enumerate() {
                let context = format!("round {round}: {spec:?} n {n} -> {placements:?}");
                assert!(placement.start >= cursor, "{context}");
                cursor = placement.start + placement.len;
                assert!(cursor <= n, "{context}");
                assert!(placement.len >= layout.notes[i].min_len, "{context}");
                if !layout.notes[i].stretchable() {
                    assert_eq!(placement.len, spec[i].1 - spec[i].0, "{context}");
                }
                // 手で決めていない音符で、手で決めた音符のすぐ後ろにくっついた伸ばせるもの以外は動かない。
                let follows_manual = i > 0
                    && spec[i - 1].2.is_some()
                    && spec[i - 1].1 == spec[i].0
                    && layout.notes[i].stretchable();
                if spec[i].2.is_none() && !follows_manual {
                    assert_eq!(placement.start, spec[i].0, "{context}");
                }
                if spec[i].2.is_none() && i + 1 < spec.len() && spec[i + 1].2.is_none() {
                    // 手で決めていない音符どうしの境は動かない。
                    if spec[i].1 == spec[i + 1].0 {
                        assert_eq!(placement.start + placement.len, spec[i + 1].0, "{context}");
                    }
                }
            }
            if let (Some(first), Some(last)) = (spec.first(), spec.last()) {
                if first.0 == 0 {
                    assert_eq!(placements[0].start, 0, "round {round}");
                }
                if last.1 == n {
                    let end = placements[spec.len() - 1];
                    assert_eq!(end.start + end.len, n, "round {round}");
                }
            }
            // 同じ入力から同じ結果。
            assert_eq!(placements, resolve_placements(&refs, &layout, n));
        }
    }
}
