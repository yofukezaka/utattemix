//! 描いたピッチカーブ (`Note::curve_override`) の目標への反映。
//!
//! 先に f047 の式で求めた「区間の外の目標」(変化量) を受け取り、次の順に当てる。
//! 1. 描いた区間の中のフレーム (中心音高の有効値 + 相対値)
//! 2. 続く区間 (間のフレームが 0 個の組) の、音符の中心音高の差のつなぎ
//! 3. 近い 2 つの区間の間の線形のつなぎ
//! 4. 区間の端の 30 ms のつなぎ
//!
//! 時刻は音源のサンプルで数え、フレーム `n` の時刻は `n * hop`。

use vox_model::{AnalysisFrames, Cents, FrameClass, Note, Phrase, SourceFrame, SourceRange};

use crate::target::{RAMP_MS, lerp};

/// 区間の端のつなぎの長さ (ミリ秒)。
const EDGE_RAMP_MS: u64 = 30;

/// `curve` (f047 の式による変化量) に、`phrase` の描いた区間とつなぎを当てる。 `range` はレンダリングの範囲で、
/// 区間の端のつなぎは範囲の内側のフレームだけに入れる。
pub(crate) fn apply(
    curve: &mut [f64],
    phrase: &Phrase,
    frames: &AnalysisFrames,
    range: SourceRange,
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
        drawn: vec![None; frames.len()],
        owner: vec![None; frames.len()],
        joined: vec![false; frames.len()],
    };
    for (index, span) in spans.iter().enumerate() {
        layer.draw(index, span);
    }
    let edge = sample_rate * EDGE_RAMP_MS as i64 / 1000;
    for pair in spans.windows(2) {
        layer.join(&pair[0], &pair[1], 2 * edge);
    }
    // 範囲が空、または 30 ms が 0 サンプルなら、端のつなぎは入れない
    let first = to_i64(range.start.0);
    let last = to_i64(range.end.0) - 1;
    if edge > 0 && last >= first {
        let window = Window { first, last, edge };
        for (index, span) in spans.iter().enumerate() {
            layer.ramp_after(index, span, &window);
            layer.ramp_before(index, span, &window);
        }
    }
}

/// 端のつなぎを入れてよい範囲。
struct Window {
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
                center: note.center.effective().0,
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

    /// 時刻が `first..=last` のフレームの範囲 (配列の中に収める)。
    fn frames_in(&self, first: i64, last: i64) -> std::ops::Range<usize> {
        let len = self.frames.len() as i64;
        let start = ((first.max(0) + self.hop - 1) / self.hop).min(len);
        let end = (last.div_euclid(self.hop) + 1).clamp(start, len);
        start as usize..end as usize
    }

    /// 区間の中の有声のフレームの目標を、描いた値にする。
    fn draw(&mut self, index: usize, span: &Span<'_>) {
        for frame in self.frames_in(span.first(), span.last()) {
            self.owner[frame] = Some(index);
            if let Some(f0) = self.voiced_f0(frame) {
                let target = span.target_at(self.time(frame));
                self.drawn[frame] = Some(target);
                self.curve[frame] = target - f0;
            }
        }
    }

    /// 近い 2 つの区間 (最後の点 `p` と次の最初の点 `q` が `q - p <= max_gap` で、間のフレームがある) の間を、
    /// 両端の値の間の線形にする。
    fn join(&mut self, previous: &Span<'_>, next: &Span<'_>, max_gap: i64) {
        let (p, q) = (previous.last(), next.first());
        if q - p > max_gap || frames_between(p, q, self.hop) == 0 {
            return;
        }
        let (from, to) = (previous.target_at(p), next.target_at(q));
        for frame in self.frames_in(p + 1, q - 1) {
            let time = self.time(frame);
            if time <= p || time >= q {
                continue;
            }
            self.joined[frame] = true;
            if let Some(f0) = self.voiced_f0(frame) {
                self.curve[frame] = lerp(from, to, (time - p) as f64 / (q - p) as f64) - f0;
            }
        }
    }

    /// 区間の終わりの側のつなぎ。 窓 `(w0, w1]` で、区間の目標から区間の外の目標へ移る。
    fn ramp_after(&mut self, index: usize, span: &Span<'_>, window: &Window) {
        let end = span.last();
        let w1 = (end + window.edge).min(window.last);
        let w0 = w1 - window.edge;
        let Ok(anchor) = usize::try_from(end.div_euclid(self.hop)) else {
            return;
        };
        if self.voiced_f0(anchor).is_none() {
            return;
        }
        let held = span.target_at(end);
        // 区間の内側 (窓が範囲の端にかかるときの、足りない分)
        for frame in (0..=anchor).rev() {
            let time = self.time(frame);
            if time <= w0 {
                break;
            }
            if time > w1 {
                continue;
            }
            if self.owner[frame] != Some(index) || time < window.first {
                break;
            }
            let Some(f0) = self.voiced_f0(frame) else {
                break;
            };
            let Some(base) = self.drawn[frame] else {
                break;
            };
            self.fade_to_outside(frame, base, f0, (time - w0) as f64 / window.edge as f64);
        }
        // 区間の外
        for frame in anchor + 1..self.frames.len() {
            let time = self.time(frame);
            if time > w1 {
                break;
            }
            if self.owner[frame].is_some() || self.joined[frame] {
                break;
            }
            let Some(f0) = self.voiced_f0(frame) else {
                break;
            };
            if time < window.first {
                continue;
            }
            self.fade_to_outside(frame, held, f0, (time - w0) as f64 / window.edge as f64);
        }
    }

    /// 区間の始まりの側のつなぎ。 窓 `[w0, w1)` で、区間の外の目標から区間の目標へ移る。
    fn ramp_before(&mut self, index: usize, span: &Span<'_>, window: &Window) {
        let (start, end) = (span.first(), span.last());
        let w0 = (start - window.edge).max(window.first);
        let w1 = w0 + window.edge;
        let Ok(anchor) = usize::try_from((start.max(0) + self.hop - 1) / self.hop) else {
            return;
        };
        if self.voiced_f0(anchor).is_none() {
            return;
        }
        let held = span.target_at(start);
        // 区間の内側 (窓が範囲の端にかかるときの、足りない分)
        for frame in anchor..self.frames.len() {
            let time = self.time(frame);
            if time >= w1 || time > end {
                break;
            }
            if time < w0 {
                continue;
            }
            if self.owner[frame] != Some(index) || time > window.last {
                break;
            }
            let Some(f0) = self.voiced_f0(frame) else {
                break;
            };
            let Some(base) = self.drawn[frame] else {
                break;
            };
            self.fade_from_outside(frame, base, f0, (time - w0) as f64 / window.edge as f64);
        }
        // 区間の外
        for frame in (0..anchor.min(self.frames.len())).rev() {
            let time = self.time(frame);
            if time < w0 {
                break;
            }
            if self.owner[frame].is_some() || self.joined[frame] {
                break;
            }
            let Some(f0) = self.voiced_f0(frame) else {
                break;
            };
            if time > window.last {
                continue;
            }
            self.fade_from_outside(frame, held, f0, (time - w0) as f64 / window.edge as f64);
        }
    }

    /// `base` (目標の音高) から区間の外の目標へ、重み `weight` (0 なら `base`、1 なら外) で移る。
    fn fade_to_outside(&mut self, frame: usize, base: f64, f0: f64, weight: f64) {
        self.curve[frame] = if weight >= 1.0 {
            self.outside[frame]
        } else {
            lerp(base - f0, self.outside[frame], weight)
        };
    }

    /// 区間の外の目標から `base` へ、重み `weight` (0 なら外、1 なら `base`) で移る。
    fn fade_from_outside(&mut self, frame: usize, base: f64, f0: f64, weight: f64) {
        self.curve[frame] = if weight <= 0.0 {
            self.outside[frame]
        } else {
            lerp(self.outside[frame], base - f0, weight)
        };
    }
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
