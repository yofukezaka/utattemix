//! テスト用の、これまでの規則 (手で決めていない音符は、手で決めた音符のすぐ後ろのものだけが動く) の解き方。
//! 手で決めた音符がすべて値のとおりに置けている版で、今の規則の配置がこれと同じになることを突き合わせるために
//! 残す。 本番のコードからは使わない。

use crate::Note;

use super::layout::TrackLayout;
use super::resolve::Placement;

/// これまでの規則の `resolve_placements`。
pub(super) fn resolve_placements_previous(
    notes: &[&Note],
    layout: &TrackLayout,
    source_len: u64,
) -> Vec<Placement> {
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
    /// `coupled[i]`: 音符 `i` の前の間が長さを変えないとき、その長さ (`i == infos.len()` は終わりの間)。
    /// くっついていれば `Some(0)`、短い間ならもとの長さ、ほかは `None`。 曲の頭と終わりは、0 フレームの
    /// ときだけ `Some(0)`。
    coupled: Vec<Option<i128>>,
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
        let coupled: Vec<Option<i128>> = (0..=count)
            .map(|i| {
                let gap = &layout.gaps[i];
                let len = gap.src.end.0.saturating_sub(gap.src.start.0);
                (len == 0 || gap.is_short).then_some(i128::from(len))
            })
            .collect();
        let chain = Self::build_chain(&infos, &coupled, layout, source_len);
        Problem {
            infos,
            coupled,
            chain,
            source_len,
        }
    }

    fn build_chain(
        infos: &[NoteInfo],
        coupled: &[Option<i128>],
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
            let next_coupled_manual =
                i + 1 < count && coupled[i + 1].is_some() && infos[i + 1].is_manual();
            // 音符の長さの範囲。
            let (len_min, len_max) = match info.manual {
                _ if !info.stretchable => (info.src_len, info.src_len),
                None => (info.min_len, big),
                Some(_) if next_coupled_manual => (info.min_len, big),
                Some(wish) if i + 1 < count && coupled[i + 1].is_none() => {
                    (info.min_len, wish.desired_len)
                }
                Some(wish) => {
                    // 次がくっついているか短い間を挟む手で決めていない音符、または曲の終わり:
                    // もとと希望の間。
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
                let gap = match coupled[i] {
                    Some(len) => (len, len),
                    None => (i128::from(layout.gaps[i].limit_len), big),
                };
                chain.step_min[start_var(i)] = gap.0;
                chain.step_max[start_var(i)] = gap.1;
            }
            // 動かない開始位置: 手で決めていない音符は、手で決めた音符のすぐ後ろに、くっついているか
            // 短い間を挟んで続く伸ばせるものだけが動く。
            let follows_manual = i > 0 && coupled[i].is_some() && infos[i - 1].is_manual();
            if !info.is_manual() && !(follows_manual && info.stretchable) {
                chain.fix(start_var(i), info.src_start);
            }
            // 手で決めていない音符の終わりは、もとの位置より後ろへ動かない (次が、くっついているか
            // 短い間を挟む手で決めた音符のときを除く)。
            if !info.is_manual() && !next_coupled_manual {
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
        if coupled[0].is_some() {
            chain.hi[0] = 0;
        }
        let last = end_var(count - 1);
        chain.hi[last] =
            chain.hi[last].min(total.saturating_sub(i128::from(layout.gaps[count].limit_len)));
        if coupled[count].is_some() {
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

    /// 次が、くっついているか短い間を挟む、手で決めていない伸ばせない音符か、終わりの間が 0 フレームの
    /// 最後の音符か。 終わりが動かない音符で、手順 4 の例外を当てる。
    fn has_fixed_end(&self, i: usize) -> bool {
        let count = self.infos.len();
        if i + 1 == count {
            self.coupled[count].is_some()
        } else {
            self.coupled[i + 1].is_some()
                && !self.infos[i + 1].is_manual()
                && !self.infos[i + 1].stretchable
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
            // 次が、くっついているか短い間を挟む手で決めていない音符 (C) なら、長さをここで決める。
            let next_coupled_auto =
                i + 1 < count && self.coupled[i + 1].is_some() && !self.infos[i + 1].is_manual();
            if next_coupled_auto && !self.has_fixed_end(i) {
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
