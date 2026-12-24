//! テスト用の、時間マップの開始位置と長さの規則の遅い解き方。 design doc `### 時間マップ` の文のとおりに、
//! 端ごと・音符ごとに続く列を毎回たどり、値を 1 つ決めるたびに鎖の全体を伝播し直す。 `resolve.rs` の結果との
//! 突き合わせに使う。 本番のコードからは使わない。
//!
//! 「もとの位置」「もとの長さ」は、自動の値だけで決まる配置 (P1) である (design doc `### 時間マップの 2 段`)。
//! 最短の長さ、短い間、G は `src` から求めたまま。

use crate::{Note, OutputSpan};

use super::layout::TrackLayout;
use super::quantized::quantized_placements;
use super::resolve::{GapLimits, NoteLimits, Placement};

/// 遅い解き方の `resolve_placements`。
pub(super) fn resolve_placements_full(
    notes: &[&Note],
    layout: &TrackLayout,
    source_len: u64,
) -> Vec<Placement> {
    let count = notes.len().min(layout.notes.len());
    if count == 0 {
        return Vec::new();
    }
    let song = Song::new(&notes[..count], layout, source_len);
    song.solve().unwrap_or_else(|| {
        song.infos
            .iter()
            .map(|info| placement(info.home_start, info.home_end))
            .collect()
    })
}

/// 手で決めた音符の値。
#[derive(Clone, Copy)]
struct Manual {
    start: i128,
    /// 希望の長さ。 最短の長さより短ければ最短の長さ、伸ばせない音符ならもとの長さ。
    len: i128,
}

struct Info {
    home_start: i128,
    home_end: i128,
    home_len: i128,
    min_len: i128,
    stretchable: bool,
    manual: Option<Manual>,
}

/// 音符の端。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

/// 鎖の条件。 変数 `2 * i` は音符 `i` の開始、`2 * i + 1` は終わり。
#[derive(Clone)]
struct Chain {
    lo: Vec<i128>,
    hi: Vec<i128>,
    /// `step_min[n] <= x[n] - x[n - 1] <= step_max[n]` (n >= 1)。
    step_min: Vec<i128>,
    step_max: Vec<i128>,
}

/// 伝播した後の、変数ごとの範囲。
struct Bounds {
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
        for n in (1..lo.len()).rev() {
            lo[n - 1] = lo[n - 1].max(lo[n].saturating_sub(self.step_max[n]));
            hi[n - 1] = hi[n - 1].min(hi[n].saturating_sub(self.step_min[n]));
        }
        lo.iter()
            .zip(&hi)
            .all(|(low, high)| low <= high)
            .then_some(Bounds { lo, hi })
    }

    fn fix(&mut self, index: usize, value: i128) {
        self.lo[index] = value;
        self.hi[index] = value;
    }

    /// `values` が全部の条件を満たすか。
    fn accepts(&self, values: &[i128]) -> bool {
        let in_range = (0..values.len()).all(|n| (self.lo[n]..=self.hi[n]).contains(&values[n]));
        let in_step = (1..values.len())
            .all(|n| (self.step_min[n]..=self.step_max[n]).contains(&(values[n] - values[n - 1])));
        in_range && in_step
    }
}

fn start_var(note: usize) -> usize {
    2 * note
}

fn end_var(note: usize) -> usize {
    2 * note + 1
}

struct Song {
    infos: Vec<Info>,
    /// `gap_len[i]` は音符 `i` の前の間の長さ (`i == infos.len()` は終わりの間)。
    gap_len: Vec<i128>,
    /// 縮む限界 (G)。
    gap_limit: Vec<i128>,
    /// 長さが変わらない間 (くっついた境と短い間。 曲の頭と終わりは 0 フレームのときだけ)。
    keeps: Vec<bool>,
    total: i128,
}

impl Song {
    fn new(notes: &[&Note], layout: &TrackLayout, source_len: u64) -> Song {
        let limits: Vec<NoteLimits> = notes
            .iter()
            .zip(&layout.notes)
            .map(|(note, note_layout)| NoteLimits {
                id: note.id,
                src: note_layout.src,
                min_len: note_layout.min_len,
                stretchable: note_layout.stretchable(),
            })
            .collect();
        let gap_limits: Vec<GapLimits> = layout.gaps[..=notes.len()]
            .iter()
            .map(|gap| GapLimits {
                len: gap.src.len().0,
                limit_len: gap.limit_len,
                is_short: gap.is_short,
            })
            .collect();
        let quantizes: Vec<Option<OutputSpan>> =
            notes.iter().map(|note| note.timing.quantize).collect();
        let home = quantized_placements(&limits, &gap_limits, source_len, &quantizes);
        let infos: Vec<Info> = notes
            .iter()
            .zip(&layout.notes)
            .zip(&home)
            .map(|((note, note_layout), home)| {
                let home_start = i128::from(home.start);
                let home_end = home_start + i128::from(home.len);
                let min_len = i128::from(note_layout.min_len);
                let stretchable = note_layout.stretchable();
                let manual = note.timing.manual.map(|manual| Manual {
                    start: i128::from(manual.start.0),
                    len: if stretchable {
                        i128::from(manual.len.0).max(min_len)
                    } else {
                        home_end - home_start
                    },
                });
                Info {
                    home_start,
                    home_end,
                    home_len: home_end - home_start,
                    min_len,
                    stretchable,
                    manual,
                }
            })
            .collect();
        let gaps = &layout.gaps[..=infos.len()];
        let gap_len: Vec<i128> = gaps
            .iter()
            .map(|gap| i128::from(gap.src.end.0.saturating_sub(gap.src.start.0)))
            .collect();
        let keeps = gaps
            .iter()
            .zip(&gap_len)
            .map(|(gap, &len)| len == 0 || gap.is_short)
            .collect();
        Song {
            infos,
            gap_len,
            gap_limit: gaps.iter().map(|gap| i128::from(gap.limit_len)).collect(),
            keeps,
            total: i128::from(source_len),
        }
    }

    fn count(&self) -> usize {
        self.infos.len()
    }

    /// 音符 `i` が、直前の音符と同じ続く列にあるか。
    fn joined(&self, i: usize) -> bool {
        i > 0 && i < self.count() && self.keeps[i]
    }

    fn ends_its_column(&self, k: usize) -> bool {
        !self.joined(k + 1)
    }

    /// 同じ続く列の、`k` より前の手で決めた音符 (近い順)。
    fn manuals_before(&self, k: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut i = k;
        while self.joined(i) {
            i -= 1;
            if self.infos[i].manual.is_some() {
                found.push(i);
            }
        }
        found
    }

    /// 同じ続く列の、`k` より後ろの手で決めた音符 (近い順)。
    fn manuals_after(&self, k: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut i = k;
        while self.joined(i + 1) {
            i += 1;
            if self.infos[i].manual.is_some() {
                found.push(i);
            }
        }
        found
    }

    fn all_unstretchable(&self, from: usize, until: usize) -> bool {
        (from..until).all(|i| !self.infos[i].stretchable)
    }

    /// 手で決めていない音符 `k` の端の、動ける向きと動く量の限りからの範囲。
    fn edge_range(&self, k: usize, edge: Edge) -> (i128, i128) {
        let info = &self.infos[k];
        let position = match edge {
            Edge::Start => info.home_start,
            Edge::End => info.home_end,
        };
        let before = self.manuals_before(k);
        let after = self.manuals_after(k);
        // 「この端からそこまで」は、開始の端ではその音符を含み、終わりの端では含まない。
        let rigid_next = after.iter().copied().find(|&d| {
            let from = if edge == Edge::Start { k } else { k + 1 };
            self.all_unstretchable(from, d)
        });
        // 「そこからこの端まで」は、開始の端ではその音符を含まず、終わりの端では含む。
        let rigid_prev = before.iter().copied().find(|&a| {
            let until = if edge == Edge::Start { k } else { k + 1 };
            self.all_unstretchable(a + 1, until)
        });
        let last_end = edge == Edge::End && self.ends_its_column(k);

        let right = !before.is_empty() || rigid_next.is_some();
        let left = !after.is_empty() || rigid_prev.is_some() || last_end;

        let mut hi = if right { self.total } else { position };
        if let Some(d) = rigid_next
            && before.is_empty()
        {
            let faces = edge == Edge::End && d == k + 1;
            if !faces && let Some(manual) = self.infos[d].manual {
                hi = position + (manual.start - self.infos[d].home_start).max(0);
            }
        }
        let mut lo = if left { 0 } else { position };
        if let Some(a) = rigid_prev
            && after.is_empty()
        {
            let faces = edge == Edge::Start && a + 1 == k;
            if !faces
                && !last_end
                && let Some(manual) = self.infos[a].manual
            {
                let hoped_end = manual.start.saturating_add(manual.len);
                lo = position - (self.infos[a].home_end.saturating_sub(hoped_end)).max(0);
            }
        }
        (lo, hi)
    }

    /// 長さの条件の範囲。
    fn len_range(&self, k: usize) -> (i128, i128) {
        let info = &self.infos[k];
        if !info.stretchable {
            return (info.home_len, info.home_len);
        }
        let Some(manual) = info.manual else {
            return (info.min_len, self.total);
        };
        if !self.manuals_after(k).is_empty() {
            (info.min_len, self.total)
        } else if k + 1 < self.count() && !self.joined(k + 1) {
            (info.min_len, manual.len)
        } else {
            (info.home_len.min(manual.len), info.home_len.max(manual.len))
        }
    }

    fn chain(&self) -> Chain {
        let vars = 2 * self.count();
        let mut chain = Chain {
            lo: vec![0; vars],
            hi: vec![self.total; vars],
            step_min: vec![0; vars],
            step_max: vec![self.total; vars],
        };
        for k in 0..self.count() {
            if self.infos[k].manual.is_none() {
                for (var, edge) in [(start_var(k), Edge::Start), (end_var(k), Edge::End)] {
                    let (lo, hi) = self.edge_range(k, edge);
                    chain.lo[var] = chain.lo[var].max(lo);
                    chain.hi[var] = chain.hi[var].min(hi);
                }
            }
            (chain.step_min[end_var(k)], chain.step_max[end_var(k)]) = self.len_range(k);
            if k > 0 {
                let (min, max) = if self.joined(k) {
                    (self.gap_len[k], self.gap_len[k])
                } else {
                    (self.gap_limit[k], self.total)
                };
                chain.step_min[start_var(k)] = min;
                chain.step_max[start_var(k)] = max;
            }
        }
        // 曲の頭と終わり。
        chain.lo[0] = chain.lo[0].max(self.gap_limit[0]);
        if self.keeps[0] {
            chain.hi[0] = 0;
        }
        let last = end_var(self.count() - 1);
        chain.hi[last] = chain.hi[last].min(self.total - self.gap_limit[self.count()]);
        if self.keeps[self.count()] {
            chain.lo[last] = self.total;
        }
        chain
    }

    /// 終わりが動けない手で決めた音符か (手順 4)。
    fn has_fixed_end(&self, k: usize) -> bool {
        self.keeps[self.count()]
            && (k + 1..self.count()).all(|j| {
                self.joined(j) && self.infos[j].manual.is_none() && !self.infos[j].stretchable
            })
    }

    /// 動かない終わりの位置。
    fn fixed_end(&self, k: usize) -> i128 {
        let notes: i128 = (k + 1..self.count()).map(|j| self.infos[j].home_len).sum();
        let gaps: i128 = (k + 1..=self.count()).map(|j| self.gap_len[j]).sum();
        self.total - notes - gaps
    }

    /// 音符 `k` の開始の下限。 `starts` は `k` より前の手で決めた音符の開始。
    fn start_floor(&self, chain: &Chain, k: usize, starts: &[Option<i128>]) -> i128 {
        let mut previous_end = None;
        let mut floor = 0;
        for j in 0..=k {
            // その音符の開始の限界。
            let limit = chain.lo[start_var(j)];
            floor = match previous_end {
                None => limit,
                Some(end) => limit.max(end + chain.step_min[start_var(j)]),
            };
            let tentative = match starts[j] {
                Some(start) => start,
                None if !self.manuals_before(j).is_empty() => floor,
                None => floor.max(self.infos[j].home_start),
            };
            previous_end = Some(tentative + chain.step_min[end_var(j)]);
        }
        floor
    }

    /// 手で決めた音符 `k` の開始を、`bounds` の範囲の中で決める。 `starts` は前の手で決めた音符の開始。
    fn choose_start(
        &self,
        chain: &Chain,
        bounds: &Bounds,
        k: usize,
        manual: Manual,
        starts: &[Option<i128>],
    ) -> i128 {
        let (lo, hi) = (bounds.lo[start_var(k)], bounds.hi[start_var(k)]);
        if !self.has_fixed_end(k) {
            return manual.start.max(lo).min(hi);
        }
        let info = &self.infos[k];
        let candidate = manual.start.max(self.start_floor(chain, k, starts));
        let len = self.fixed_end(k).saturating_sub(candidate);
        let between = info.home_len.min(manual.len)..=info.home_len.max(manual.len);
        if (lo..=hi).contains(&candidate) && between.contains(&len) {
            candidate
        } else {
            info.home_start.max(lo).min(hi)
        }
    }

    fn solve(&self) -> Option<Vec<Placement>> {
        let count = self.count();
        let base = self.chain();
        // 手順 1: 希望の位置。
        let range = base.bounds()?;
        let mut hoped: Vec<Option<i128>> = vec![None; count];
        for k in 0..count {
            if let Some(manual) = self.infos[k].manual {
                hoped[k] = Some(self.choose_start(&base, &range, k, manual, &hoped));
            }
        }
        // 手順 2〜4。
        let mut chain = base.clone();
        let mut starts: Vec<Option<i128>> = vec![None; count];
        for k in 0..count {
            let Some(manual) = self.infos[k].manual else {
                continue;
            };
            let bounds = chain.bounds()?;
            let start = self.choose_start(&base, &bounds, k, manual, &starts);
            chain.fix(start_var(k), start);
            starts[k] = Some(start);
            let next_is_joined_auto = self.joined(k + 1) && self.infos[k + 1].manual.is_none();
            if !next_is_joined_auto || self.has_fixed_end(k) {
                continue;
            }
            let own = chain.bounds()?;
            let end = end_var(k);
            let desired = start.saturating_add(manual.len);
            let next_manual = (k + 1..count).find(|&d| self.infos[d].manual.is_some());
            let value = match next_manual {
                None => desired.max(own.lo[end]).min(own.hi[end]),
                Some(d) => {
                    let mut trial = chain.clone();
                    trial.fix(start_var(d), hoped[d]?);
                    match trial.bounds() {
                        Some(bounds) => desired.max(bounds.lo[end]).min(bounds.hi[end]),
                        None => own.lo[end],
                    }
                }
            };
            chain.fix(end, value);
        }
        // 開始をすべて決めた後、残りの手で決めた音符の終わり。
        for (k, info) in self.infos.iter().enumerate() {
            if let (Some(manual), Some(start)) = (info.manual, starts[k]) {
                let bounds = chain.bounds()?;
                let end = end_var(k);
                let desired = start.saturating_add(manual.len);
                chain.fix(end, desired.max(bounds.lo[end]).min(bounds.hi[end]));
            }
        }
        // 手順 5: 手で決めていない音符の端は、それぞれもとの位置に最も近く。
        let bounds = chain.bounds()?;
        let values: Vec<i128> = (0..2 * count)
            .map(|n| {
                let info = &self.infos[n / 2];
                let position = if n % 2 == 0 {
                    info.home_start
                } else {
                    info.home_end
                };
                position.max(bounds.lo[n]).min(bounds.hi[n])
            })
            .collect();
        // 端ごとに決めた値が、まとめても条件を満たす (design doc の「手順 5 の答えは 1 つに決まる」)。
        assert!(chain.accepts(&values), "端ごとの値が条件を破る: {values:?}");
        Some(
            values
                .chunks(2)
                .map(|pair| placement(pair[0], pair[1]))
                .collect(),
        )
    }
}

fn placement(start: i128, end: i128) -> Placement {
    Placement {
        start: to_u64(start),
        len: to_u64(end - start),
    }
}

fn to_u64(value: i128) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(u64::MAX)
}
