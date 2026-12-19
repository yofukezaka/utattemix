//! 目標のピッチカーブの、窓で計算する作り直しの前の実装 (テストの比較対象)。
//!
//! `target.rs` の `outside_curve` と `drawn.rs` の `apply` (とその補助) を、作り直す前のまま写したもの。
//! 本番のコードの補助を共有すると、作り直したときに両側が同じだけ変わり、比べる意味がなくなる。
//! このため、ここは `crate::target`・`crate::drawn` を使わず、`vox_model` の型だけに依存する。
//! 本番のコードではなく、`#[cfg(test)]` のテストのコードである。 窓の計算の結果が、この全体の長さの計算と
//! ビット単位で同じであることを、`target.rs` のテストで確かめる。

use vox_model::{AnalysisFrames, FrameClass, Note, Phrase, SourceFrame, SourceRange};

/// 境界のつなぎの長さの上限 (ミリ秒)。
const RAMP_MS: u64 = 50;

/// 区間の端のつなぎの長さ (ミリ秒)。
const EDGE_RAMP_MS: u64 = 30;

/// 作り直す前の `pitch_shift_curve_in`。 全体の長さの変化量を返す。
#[allow(dead_code)] // 次のコミットのテストが使う
pub(crate) fn reference_pitch_shift_curve_in(
    phrase: &Phrase,
    frames: &AnalysisFrames,
    range: SourceRange,
) -> Vec<f64> {
    let mut curve = outside_curve(phrase, frames);
    apply(&mut curve, phrase, frames, range);
    curve
}

/// f047 の式による、描いた区間の外の変化量。
fn outside_curve(phrase: &Phrase, frames: &AnalysisFrames) -> Vec<f64> {
    let mut curve = vec![0.0; frames.len()];
    let hop = u64::from(frames.hop());
    let ramp_max = (u64::from(frames.sample_rate()) * RAMP_MS / 1000) as f64;
    let blocks = blocks(phrase.notes());
    for (index, block) in blocks.iter().enumerate() {
        let note = block.note;
        let (start, end) = (block.start, block.end);
        let first = frame_index(start.div_ceil(hop));
        let last = frame_index(end.div_ceil(hop)).min(frames.len());
        let previous = index
            .checked_sub(1)
            .map(|previous| &blocks[previous])
            .filter(|previous| previous.end == start);
        let next = blocks.get(index + 1).filter(|next| next.start == end);
        // 音符と音符の外の有声のフレームの境界にだけ、音符の内側につなぎを置く
        let voiced_before = first > 0 && frames.class().get(first - 1) == Some(&FrameClass::Voiced);
        let voiced_after = frames.class().get(last) == Some(&FrameClass::Voiced);
        let half_length = block.span() / 2.0;
        let start_width = previous.map_or(ramp_max.min(half_length), |previous| {
            ramp_max.min(half_length).min(previous.span() / 2.0)
        });
        let end_width = next.map_or(ramp_max.min(half_length), |next| {
            ramp_max.min(half_length).min(next.span() / 2.0)
        });
        let (start_time, end_time) = (start as f64, end as f64);
        for (frame, slot) in curve.iter_mut().enumerate().take(last).skip(first) {
            if frames.class()[frame] != FrameClass::Voiced {
                continue;
            }
            let time = (frame as u64 * hop) as f64;
            let own = shift(note, frames, frame);
            *slot = if start_width > 0.0 && time <= start_time + start_width {
                match previous {
                    Some(previous) => lerp(
                        shift(previous.note, frames, frame),
                        own,
                        (time - start_time + start_width) / (2.0 * start_width),
                    ),
                    None if voiced_before => own * ((time - start_time) / start_width),
                    None => own,
                }
            } else if end_width > 0.0 && time >= end_time - end_width {
                match next {
                    Some(next) => lerp(
                        own,
                        shift(next.note, frames, frame),
                        (time - end_time + end_width) / (2.0 * end_width),
                    ),
                    None if voiced_after => own * ((end_time - time) / end_width),
                    None => own,
                }
            } else {
                own
            };
        }
    }
    curve
}

/// 接して並び、目標の式に使う値が同じ音符の列 (塊)。
struct Block<'a> {
    /// 塊の始まり (音源のフレーム)。
    start: u64,
    /// 塊の終わり (音源のフレーム)。
    end: u64,
    /// 塊の目標の式に使う音符。 塊の中の音符はどれも同じ値を返すので、先頭の音符とする。
    note: &'a Note,
}

impl Block<'_> {
    fn span(&self) -> f64 {
        (self.end - self.start) as f64
    }
}

/// `notes` を塊に分ける。 前の `src.end` が次の `src.start` に等しく、`same_target_values` が
/// 真の音符は、同じ塊に入れる。
fn blocks(notes: &[Note]) -> Vec<Block<'_>> {
    let mut blocks: Vec<Block<'_>> = Vec::new();
    let mut previous: Option<&Note> = None;
    for note in notes {
        match (blocks.last_mut(), previous) {
            (Some(block), Some(previous))
                if previous.src.end == note.src.start && same_target_values(previous, note) =>
            {
                block.end = note.src.end.0;
            }
            _ => blocks.push(Block {
                start: note.src.start.0,
                end: note.src.end.0,
                note,
            }),
        }
        previous = Some(note);
    }
    blocks
}

/// 目標の式に使う 4 つの値 (中心音高の解析値と有効値、揺れの倍率とドリフトの倍率の有効値) がすべて等しいか。
fn same_target_values(left: &Note, right: &Note) -> bool {
    left.center.base == right.center.base
        && left.effective_center() == right.effective_center()
        && left.modulation_scale.effective() == right.modulation_scale.effective()
        && left.drift_scale.effective() == right.drift_scale.effective()
}

/// `note` の式による、フレーム `frame` の変化量 (目標 − F0)。
fn shift(note: &Note, frames: &AnalysisFrames, frame: usize) -> f64 {
    let f0 = frames.f0()[frame].map_or(0.0, |cents| cents.0);
    let drift = frames.drift()[frame].map_or(0.0, |cents| cents.0);
    let modulation = f0 - note.center.base.0 - drift;
    (note.effective_center().0 - note.center.base.0)
        + drift * (note.drift_scale.effective() - 1.0)
        + modulation * (note.modulation_scale.effective() - 1.0)
}

fn lerp(from: f64, to: f64, amount: f64) -> f64 {
    from + (to - from) * amount
}

fn frame_index(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// `curve` (f047 の式による変化量) に、`phrase` の描いた区間とつなぎを当てる。 `range` はレンダリングの範囲で、
/// 区間の端のつなぎは範囲の内側のフレームだけに入れる。
fn apply(curve: &mut [f64], phrase: &Phrase, frames: &AnalysisFrames, range: SourceRange) {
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
            layer.ramp(index, span, &window);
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
    points: &'a [(SourceFrame, vox_model::Cents)],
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

    /// 区間の両端のつなぎ。 区間の目標と区間の外の目標の間を、時刻ごとの重み `weight(t)` (0 なら外、1 なら区間の目標) で
    /// つなぐ。 重みは、始まりのつなぎの重みと終わりのつなぎの重みの小さい方。
    /// - 始まり: 窓の始まり `w0 = max(s - R, r_first)` から `R` かけて 0 から 1 へ。
    /// - 終わり: 窓の終わり `w1 = min(e + R, r_last)` へ向かって `R` かけて 1 から 0 へ。
    fn ramp(&mut self, index: usize, span: &Span<'_>, window: &Window) {
        let (start, end) = (span.first(), span.last());
        let w0 = (start - window.edge).max(window.first);
        let w1 = (end + window.edge).min(window.last);
        let weight = |time: i64| {
            let rising = ((time - w0) as f64 / window.edge as f64).clamp(0.0, 1.0);
            let falling = ((w1 - time) as f64 / window.edge as f64).clamp(0.0, 1.0);
            rising.min(falling)
        };
        // 区間の内側 (範囲の内側のフレームだけ)
        for frame in self.frames_in(start.max(window.first), end.min(window.last)) {
            let weight = weight(self.time(frame));
            if self.owner[frame] != Some(index) || weight >= 1.0 {
                continue;
            }
            if let (Some(f0), Some(base)) = (self.voiced_f0(frame), self.drawn[frame]) {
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
                if time < w0 || self.owner[frame].is_some() || self.joined[frame] {
                    break;
                }
                let Some(f0) = self.voiced_f0(frame) else {
                    break;
                };
                if time <= window.last {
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
                if time > w1 || self.owner[frame].is_some() || self.joined[frame] {
                    break;
                }
                let Some(f0) = self.voiced_f0(frame) else {
                    break;
                };
                if time >= window.first {
                    self.fade(frame, held, f0, weight(time));
                }
            }
        }
    }

    /// 区間の外の目標から `base` (目標の音高) へ、重み `weight` (0 なら外、1 なら `base`) で移る。
    fn fade(&mut self, frame: usize, base: f64, f0: f64, weight: f64) {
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
