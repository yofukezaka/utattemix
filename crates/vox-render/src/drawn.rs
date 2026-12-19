//! 描いたピッチカーブ (`Note::curve_override`) の目標への反映。
//!
//! 先に f047 の式で求めた「区間の外の目標」(変化量) を受け取り、次の順に当てる。
//! 1. 描いた区間の中のフレーム (中心音高の有効値 + 相対値)
//! 2. 続く区間 (間のフレームが 0 個の組) の、音符の中心音高の差のつなぎ
//! 3. 近い 2 つの区間の間の線形のつなぎ
//! 4. 区間の端の 30 ms のつなぎ
//!
//! 時刻は音源のサンプルで数え、フレーム `n` の時刻は `n * hop`。
//!
//! 計算は、フレームの窓 (配列に持つフレームの範囲) で行う。 窓の外のフレームは、書き込まず、配列にも持たない。
//! ただし区間の端のつなぎは、窓の外のフレームの状態 (`owner`・`joined`) を見て止まる場所を決めるので、
//! それは区間の列から関数で求める。

use std::ops::Range;

use vox_model::{AnalysisFrames, Cents, FrameClass, Note, Phrase, SourceFrame, SourceRange};

use crate::target::{RAMP_MS, lerp};

/// 区間の端のつなぎの長さ (ミリ秒)。
const EDGE_RAMP_MS: u64 = 30;

/// `curve` (f047 の式による変化量。 フレーム `window` の分で、長さは `window.len()`) に、`phrase` の描いた区間と
/// つなぎを当てる。 `range` はレンダリングの範囲で、区間の端のつなぎは範囲の内側のフレームだけに入れる。
/// `window` の外のフレームには書かない。
pub(crate) fn apply(
    curve: &mut [f64],
    phrase: &Phrase,
    frames: &AnalysisFrames,
    range: SourceRange,
    window: Range<usize>,
) {
    let mut spans = collect_spans(phrase);
    if spans.is_empty() {
        return;
    }
    let hop = i64::from(frames.hop());
    let sample_rate = i64::from(frames.sample_rate());
    add_center_blends(&mut spans, hop, sample_rate * RAMP_MS as i64 / 1000);
    let outside = curve.to_vec();
    let mut layer = Layer {
        frames,
        hop,
        outside: &outside,
        curve,
        drawn: vec![None; window.len()],
        owner: vec![None; window.len()],
        joined: vec![false; window.len()],
        window,
    };
    #[cfg(test)]
    for len in [
        layer.outside.len(),
        layer.drawn.len(),
        layer.owner.len(),
        layer.joined.len(),
    ] {
        crate::target::record_work_len(len);
    }
    for (index, span) in spans.iter().enumerate() {
        layer.draw(index, span);
    }
    let edge = sample_rate * EDGE_RAMP_MS as i64 / 1000;
    let max_gap = 2 * edge;
    for pair in spans.windows(2) {
        layer.join(&pair[0], &pair[1], max_gap);
    }
    // 範囲が空、または 30 ms が 0 サンプルなら、端のつなぎは入れない
    let first = to_i64(range.start.0);
    let last = to_i64(range.end.0) - 1;
    if edge > 0 && last >= first {
        let limit = Limit { first, last, edge };
        for (index, span) in spans.iter().enumerate() {
            layer.ramp(index, span, &spans, max_gap, &limit);
        }
    }
}

/// 端のつなぎを入れてよい範囲。
struct Limit {
    /// レンダリングの範囲の最初のサンプル。
    first: i64,
    /// レンダリングの範囲の最後のサンプル。
    last: i64,
    /// つなぎの長さ (30 ms のサンプル数)。 1 以上。
    edge: i64,
}

/// 続く区間の間の、音符の中心音高のつなぎ。 `boundary` の前後 `half_width` で `from` から `to` へつなぐ。
struct Blend {
    boundary: i64,
    half_width: i64,
    from: f64,
    to: f64,
}

/// 描いた 1 つの区間。
struct Span<'a> {
    /// フレーズの中の、区間を持つ音符の位置。
    note_index: usize,
    note: &'a Note,
    points: &'a [(SourceFrame, Cents)],
    /// 音符の中心音高の有効値。
    center: f64,
    blends: Vec<Blend>,
}

impl Span<'_> {
    /// 区間の最初の点の時刻。
    fn first(&self) -> i64 {
        to_i64(self.points[0].0.0)
    }

    /// 区間の最後の点の時刻。
    fn last(&self) -> i64 {
        to_i64(self.points[self.points.len() - 1].0.0)
    }

    /// 時刻 `time` の、描いた区間の目標の音高 (セント)。 区間の外の時刻は端の値。
    fn target_at(&self, time: i64) -> f64 {
        let after = self
            .points
            .partition_point(|point| to_i64(point.0.0) <= time);
        let relative = match (after.checked_sub(1), self.points.get(after)) {
            (None, _) => self.points[0].1.0,
            (Some(before), None) => self.points[before].1.0,
            (Some(before), Some(next)) => {
                let (from, to) = (self.points[before], *next);
                let (from_time, to_time) = (to_i64(from.0.0), to_i64(to.0.0));
                lerp(
                    from.1.0,
                    to.1.0,
                    (time - from_time) as f64 / (to_time - from_time) as f64,
                )
            }
        };
        let mut center = self.center;
        for blend in &self.blends {
            let start = blend.boundary - blend.half_width;
            if (start..=blend.boundary + blend.half_width).contains(&time) {
                center = lerp(
                    blend.from,
                    blend.to,
                    (time - start) as f64 / (2 * blend.half_width) as f64,
                );
            }
        }
        center + relative
    }
}

fn collect_spans(phrase: &Phrase) -> Vec<Span<'_>> {
    let mut spans = Vec::new();
    for (note_index, note) in phrase.notes().iter().enumerate() {
        let Some(curve) = &note.curve_override else {
            continue;
        };
        for span in curve.spans() {
            spans.push(Span {
                note_index,
                note,
                points: span.points(),
                center: note.effective_center().0,
                blends: Vec::new(),
            });
        }
    }
    spans
}

/// 時刻が `lower` より後で `upper` より前のフレームの数 (フレームの時刻は `hop` の倍数)。
fn frames_between(lower: i64, upper: i64, hop: i64) -> i64 {
    let first = lower.div_euclid(hop) + 1;
    let after_last = upper.div_euclid(hop) + i64::from(upper.rem_euclid(hop) != 0);
    (after_last - first).max(0)
}

/// 近い 2 つの区間 (前の最後の点 `p` と次の最初の点 `q` が `q - p <= max_gap` で、間のフレームがある) なら
/// `Some((p, q))`。 `join` と `joined_at` が同じ条件で判定する。
fn joining_gap(previous: &Span<'_>, next: &Span<'_>, max_gap: i64, hop: i64) -> Option<(i64, i64)> {
    let (p, q) = (previous.last(), next.first());
    (q - p <= max_gap && frames_between(p, q, hop) != 0).then_some((p, q))
}

/// 続く区間 (別の音符にあり、間のフレームが 0 個の組) で、2 つの音符の中心音高の有効値が違うときに、
/// 境の前後の中心音高のつなぎを区間に足す。 つなぎの幅は、`blend_max` (50 ms) と 2 つの音符の長さの半分の最小。
fn add_center_blends(spans: &mut [Span<'_>], hop: i64, blend_max: i64) {
    for index in 1..spans.len() {
        let (before, after) = spans.split_at_mut(index);
        let (previous, next) = (&mut before[index - 1], &mut after[0]);
        let continuous = previous.note_index != next.note_index
            && frames_between(previous.last(), next.first(), hop) == 0
            && previous.center != next.center;
        if !continuous {
            continue;
        }
        let length = |note: &Note| to_i64(note.src.end.0) - to_i64(note.src.start.0);
        let half_width = blend_max
            .min(length(previous.note) / 2)
            .min(length(next.note) / 2);
        if half_width <= 0 {
            continue;
        }
        let boundary = to_i64(next.note.src.start.0);
        let (from, to) = (previous.center, next.center);
        for span in [&mut *previous, &mut *next] {
            span.blends.push(Blend {
                boundary,
                half_width,
                from,
                to,
            });
        }
    }
}

/// 目標を書き込む先と、フレームごとの状態。
struct Layer<'a> {
    frames: &'a AnalysisFrames,
    hop: i64,
    /// f047 の式による、区間の外の変化量 (書き換える前の値)。
    outside: &'a [f64],
    curve: &'a mut [f64],
    /// 描いた区間の中のフレームの目標の音高 (有声のフレームだけ)。
    drawn: Vec<Option<f64>>,
    /// フレームを含む描いた区間 (`spans` の位置)。
    owner: Vec<Option<usize>>,
    /// 2 つの区間の間の線形のつなぎに入ったフレーム。
    joined: Vec<bool>,
    /// 配列に持つフレームの範囲。 上の配列の長さは `window.len()` で、先頭が `window.start` のフレーム。
    window: Range<usize>,
}

impl Layer<'_> {
    fn time(&self, frame: usize) -> i64 {
        frame as i64 * self.hop
    }

    /// フレームの F0 (セント)。 有声でなければ `None`。
    fn voiced_f0(&self, frame: usize) -> Option<f64> {
        if self.frames.class().get(frame) != Some(&FrameClass::Voiced) {
            return None;
        }
        self.frames
            .f0()
            .get(frame)
            .copied()
            .flatten()
            .map(|cents| cents.0)
    }

    /// フレーム `frame` の、配列の中の位置。 窓の外なら `None`。
    fn slot(&self, frame: usize) -> Option<usize> {
        self.window
            .contains(&frame)
            .then(|| frame - self.window.start)
    }

    /// 時刻が `first..=last` のフレームの範囲 (窓の中に収める)。
    fn frames_in(&self, first: i64, last: i64) -> Range<usize> {
        let len = self.frames.len() as i64;
        let start = ((first.max(0) + self.hop - 1) / self.hop).min(len);
        let end = (last.div_euclid(self.hop) + 1).clamp(start, len);
        let start = (start as usize).max(self.window.start);
        let end = (end as usize).min(self.window.end).max(start);
        start..end
    }

    /// フレームを含む描いた区間 (`spans` の位置)。 窓の中は配列の値、窓の外は区間の列から求める。
    /// 区間が重なるときは、`draw` が後から書く、後の区間。
    fn owner_of(&self, spans: &[Span<'_>], frame: usize) -> Option<usize> {
        if let Some(slot) = self.slot(frame) {
            return self.owner[slot];
        }
        if frame >= self.frames.len() {
            return None;
        }
        let time = self.time(frame);
        spans
            .iter()
            .rposition(|span| (span.first()..=span.last()).contains(&time))
    }

    /// フレームが 2 つの区間の間の線形のつなぎに入っているか。 窓の中は配列の値、窓の外は区間の列から求める。
    fn joined_at(&self, spans: &[Span<'_>], max_gap: i64, frame: usize) -> bool {
        if let Some(slot) = self.slot(frame) {
            return self.joined[slot];
        }
        let time = self.time(frame);
        frame < self.frames.len()
            && spans.windows(2).any(|pair| {
                joining_gap(&pair[0], &pair[1], max_gap, self.hop)
                    .is_some_and(|(p, q)| p < time && time < q)
            })
    }

    /// 区間の中の有声のフレームの目標を、描いた値にする。
    fn draw(&mut self, index: usize, span: &Span<'_>) {
        for frame in self.frames_in(span.first(), span.last()) {
            let slot = frame - self.window.start;
            self.owner[slot] = Some(index);
            if let Some(f0) = self.voiced_f0(frame) {
                let target = span.target_at(self.time(frame));
                self.drawn[slot] = Some(target);
                self.curve[slot] = target - f0;
            }
        }
    }

    /// 近い 2 つの区間 (最後の点 `p` と次の最初の点 `q` が `q - p <= max_gap` で、間のフレームがある) の間を、
    /// 両端の値の間の線形にする。
    fn join(&mut self, previous: &Span<'_>, next: &Span<'_>, max_gap: i64) {
        let Some((p, q)) = joining_gap(previous, next, max_gap, self.hop) else {
            return;
        };
        let (from, to) = (previous.target_at(p), next.target_at(q));
        for frame in self.frames_in(p + 1, q - 1) {
            let time = self.time(frame);
            if time <= p || time >= q {
                continue;
            }
            let slot = frame - self.window.start;
            self.joined[slot] = true;
            if let Some(f0) = self.voiced_f0(frame) {
                self.curve[slot] = lerp(from, to, (time - p) as f64 / (q - p) as f64) - f0;
            }
        }
    }

    /// 区間の両端のつなぎ。 区間の目標と区間の外の目標の間を、時刻ごとの重み `weight(t)` (0 なら外、1 なら区間の目標) で
    /// つなぐ。 重みは、始まりのつなぎの重みと終わりのつなぎの重みの小さい方で、次のとおり。
    /// - 始まり: つなぎの区間の始まり `w0 = max(s - R, r_first)` から `R` かけて 0 から 1 へ。
    /// - 終わり: つなぎの区間の終わり `w1 = min(e + R, r_last)` へ向かって `R` かけて 1 から 0 へ。
    ///
    /// 普段は、始まりの側は `s` の手前、終わりの側は `e` の先だけが 1 未満で、区間の中は 1 (描いた値のまま) になる。
    /// 範囲の端が近いと、足りない分が区間の内側に入り、短い区間では 2 つのつなぎの区間が重なる。
    ///
    /// `spans` は全区間、`max_gap` は `join` の間隔の上限。 窓の外のフレームの `owner`・`joined` は、これらから求める。
    fn ramp(
        &mut self,
        index: usize,
        span: &Span<'_>,
        spans: &[Span<'_>],
        max_gap: i64,
        limit: &Limit,
    ) {
        let (start, end) = (span.first(), span.last());
        let w0 = (start - limit.edge).max(limit.first);
        let w1 = (end + limit.edge).min(limit.last);
        let weight = |time: i64| {
            let rising = ((time - w0) as f64 / limit.edge as f64).clamp(0.0, 1.0);
            let falling = ((w1 - time) as f64 / limit.edge as f64).clamp(0.0, 1.0);
            rising.min(falling)
        };
        // 区間の内側 (範囲の内側のフレームだけ)
        for frame in self.frames_in(start.max(limit.first), end.min(limit.last)) {
            let weight = weight(self.time(frame));
            let slot = frame - self.window.start;
            if self.owner[slot] != Some(index) || weight >= 1.0 {
                continue;
            }
            if let (Some(f0), Some(base)) = (self.voiced_f0(frame), self.drawn[slot]) {
                self.fade(frame, base, f0, weight);
            }
        }
        // 区間の外。 区間の端のフレームと同じ有声の区間にあるフレームだけ
        let before = start.max(0).div_euclid(self.hop) + i64::from(start.rem_euclid(self.hop) != 0);
        if let Ok(anchor) = usize::try_from(before)
            && self.voiced_f0(anchor).is_some()
        {
            let held = span.target_at(start);
            for frame in (0..anchor).rev() {
                let time = self.time(frame);
                if time < w0
                    || self.owner_of(spans, frame).is_some()
                    || self.joined_at(spans, max_gap, frame)
                {
                    break;
                }
                let Some(f0) = self.voiced_f0(frame) else {
                    break;
                };
                if time <= limit.last {
                    self.fade(frame, held, f0, weight(time));
                }
            }
        }
        if let Ok(anchor) = usize::try_from(end.div_euclid(self.hop))
            && self.voiced_f0(anchor).is_some()
        {
            let held = span.target_at(end);
            for frame in anchor + 1..self.frames.len() {
                let time = self.time(frame);
                if time > w1
                    || self.owner_of(spans, frame).is_some()
                    || self.joined_at(spans, max_gap, frame)
                {
                    break;
                }
                let Some(f0) = self.voiced_f0(frame) else {
                    break;
                };
                if time >= limit.first {
                    self.fade(frame, held, f0, weight(time));
                }
            }
        }
    }

    /// 区間の外の目標から `base` (目標の音高) へ、重み `weight` (0 なら外、1 なら `base`) で移る。
    /// 窓の外のフレームには書かない。
    fn fade(&mut self, frame: usize, base: f64, f0: f64, weight: f64) {
        let Some(slot) = self.slot(frame) else {
            return;
        };
        self.curve[slot] = if weight <= 0.0 {
            self.outside[slot]
        } else {
            lerp(self.outside[slot], base - f0, weight)
        };
    }
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
