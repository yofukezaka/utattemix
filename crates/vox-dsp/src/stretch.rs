//! 声の時間伸縮。 音高と長さを 1 回の PSOLA で同時に変える。

use crate::psola::{MAX_RATIO, MIN_RATIO, downshift_gain, is_usable, overlap_add, window_widths};

/// [`psola_stretch`] の入力。
pub struct StretchInput<'a> {
    /// 元の信号 (1 チャンネル)。
    pub signal: &'a [f32],
    /// 分析のピッチマーク (狭義に増える。 `signal.len()` 未満)。
    pub marks: &'a [usize],
    /// 出力のサンプル i に当たる元の位置 (`signal` の中の小数の位置。 単調に増える)。 出力の長さはこの長さ。
    pub source_positions: &'a [f64],
    /// 出力のサンプル i の移調の比 (周波数の比)。 足りない分は 1。
    pub ratios: &'a [f64],
    /// 前の区間から持ち越した位相のずれ (後ろの元のサンプルを何サンプル後ろへずらすか)。
    pub carry_in: f64,
}

/// [`psola_stretch`] の出力。
pub struct StretchOutput {
    /// 伸縮した信号。 長さは `source_positions.len()`。
    pub samples: Vec<f32>,
    /// 次の区間へ持ち越す位相のずれ (後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか)。
    pub carry_out: f64,
    /// 各合成の周期の補正の比 `1 + c_k`。
    pub cycle_ratios: Vec<f64>,
}

/// 音高と長さを 1 回で変える PSOLA。
///
/// 出力のサンプル i は、元の位置 `source_positions[i]` の音を、周波数の比 `ratios[i]` で移調したもの。
/// 出力の長さは `source_positions.len()`。
///
/// 1. 分析のマーク `m_j` の切り出しは、`psola_shift` と同じ非対称の Hann 窓
///    (左の幅 `m_j − m_{j−1}`、右の幅 `m_{j+1} − m_j`。 端のマークは内側の幅を両側に使う)。
/// 2. 合成の位置 `τ_k` (出力の中の小数の位置) の始まりは、`source_positions[0]` 以下で最も近い分析のマーク
///    `m_a` を使い、`τ_0 = (m_a − s_0) + carry_in` (出力の 0 より前でもよい)。 `carry_in` は半周期に収める
///    (NaN は 0)。 `τ_k` に置く切り出しは、元の位置 `s = source_positions[round(τ_k)]` (範囲外は端の値) に最も
///    近い分析のマーク (同じ距離なら前)。 伸ばすときは同じ切り出しが繰り返し選ばれ、縮めるときは飛ばされる。
///    次の位置は `τ_{k+1} = τ_k + D_j / ratio(τ_k) × (1 + c)` (`D_j` は `j` の前方の間隔)。
///    窓の左の端が出力の終わりに届くまで置く。
/// 3. 各合成の位置に切り出しを足すとき、切り出しの値に倍率 ([`downshift_gain`]) を掛ける。 倍率の比は、その切り出しから
///    次の切り出しまでの間隔を決める移調の比 (`ratios` の値) で、周期の端数の吸収の補正 `1 + c` は含めない。
///    比が 1 以上なら倍率は 1 なので、時間だけを変えた音符には掛からない。 窓の値には倍率を掛けない。
/// 4. 出力のサンプルは、`max(窓の和, 1)` で割る。 比が 1 未満のとき、窓の和は 1 を下回るので、重ならない切り出しも
///    窓をかけたまま並び (素の Hann の切り出しの重ね合わせ)、周期が `1 / 比` 倍になる。 窓の和が 0 の継ぎ目も、
///    割る数は 1 なので 0 のままで、絞った両隣と連続する。 合成の経路では元のサンプルへ切り替えない。
///    元のサンプルの線形補間を使うのは、マークが使えないときだけ。 比が 1 未満の音量は、窓の和の平均が比に
///    当たるので、おおむね比に比例して下がる (0.5 で約 −3.5 dB、0.9 で約 −1 dB) が、3 の倍率が補う。
///    割る数が比によらないので、比が移る区間でも割る数と間隔の比が食い違わない。 下げた声の波形の山は、
///    比 0.5 で倍率 (約 1.59 倍) の分だけ高くなる。 音量 (RMS) を保つためである。
///
/// 始まりで `τ_0` が 0 より後ろ (`carry_in` が正) のときは、同じ規則 (最も近いマーク、間隔 `D_j / ratio × (1 + c)`。
/// `j` と `ratio` は前の切り出しのもの) で `τ_0` より前へ、`τ ≤ 0` になるまで切り出しを足す。 出力の頭が最初の窓の左半分だけで覆われて、音量がへこむのを防ぐ。
///
/// **周期の端数**: 終わりの継ぎ目の音を決める切り出し (補正なしの軌道で、後ろの元の位置 `m` が
/// `s_end` に最も近い切り出し。 `s_end` は元の位置が続く向きの、出力の終わりの次の元の位置で、
/// `source_positions[out_len − 1]` に最後の 1 サンプルの進み (1 つだけなら 1) を足したもの) が、丸めた置く位置 `p` で
/// `s_end + (p − out_len)` と分析のマークが一致すると、後ろの元のサンプルと位相が合う。
/// 補正なしの軌道が届く位置とこの位置の差 `d` (半周期以内。 `carry_in` を受けた始まりの差も含む) を、すべての周期へ
/// 同じ補正 `c` で配って減らす。 1 周期あたりの補正は 8 セント (`2^(8/1200)`) 以内。 `c` は、補正した軌道を
/// 数回たどり直して、継ぎ目の切り出しの、丸めた置く位置での差が最も小さくなるものを選ぶ。 配りきれない残りを
/// `carry_out` として返す (後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか。 符号つき、半周期以内。
/// 比が一定で周期が合えば 0、比が移る区間を含むと 1 サンプル以内)。 後ろの元の信号を `round(carry_out)` だけ後ろへずらして続けると、継ぎ目の位相が合う。
/// `cycle_ratios` は各合成の周期の補正の比 `1 + c`。
///
/// 移調の比は `[0.5, 2.0]` に収める。 有限の正の数でない比 (NaN・0・負・無限大) と、足りない比は 1。
/// 元の位置は `[0, signal.len() − 1]` に収める (有限でない位置は、前の位置)。
///
/// マークが 2 つ未満、狭義に増えていない、`signal` の外にあるときは、重ね合わせをせず、出力を `source_positions`
/// の位置の元のサンプルの線形補間にする (`carry_out` は 0、`cycle_ratios` は空)。 panic しない。
/// 同じ入力からビット単位で同じ結果を返す。
pub fn psola_stretch(input: &StretchInput) -> StretchOutput {
    let signal = input.signal;
    let marks = input.marks;
    let out_len = input.source_positions.len();
    let positions = clean_positions(input.source_positions, signal.len());
    if out_len == 0 || !is_usable(marks, signal.len()) {
        // マークが使えないときだけ、元のサンプルの線形補間を使う
        return StretchOutput {
            samples: positions
                .iter()
                .map(|&position| interpolate(signal, position))
                .collect(),
            carry_out: 0.0,
            cycle_ratios: Vec::new(),
        };
    }

    // 窓が出力の 0 より前へはみ出す分の余白 (最大の間隔。 窓の幅はこれ以下)
    let pad = marks
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .max()
        .unwrap_or(1);
    let mut accumulated = vec![0.0_f64; pad + out_len];
    let mut window_sum = vec![0.0_f64; pad + out_len];

    let first_source = positions[0];
    let first_mark = nearest_mark_at_or_before(marks, first_source);
    let half_period = forward_interval(marks, first_mark) / 2.0;
    let carry_in = if input.carry_in.is_nan() {
        0.0
    } else {
        input.carry_in.clamp(-half_period, half_period)
    };
    let route = Route {
        marks,
        positions: &positions,
        ratios: input.ratios,
        start: (marks[first_mark] as f64 - first_source) + carry_in,
        // 元の位置が続く向きの、出力の終わりの次の元の位置 (最後の 1 サンプルの進みで外挿する)
        end_source: positions[out_len - 1]
            + if out_len >= 2 {
                positions[out_len - 1] - positions[out_len - 2]
            } else {
                1.0
            },
    };
    let trajectory = route.absorb_fraction();

    for cycle in &trajectory.cycles {
        let placed = cycle.position.round() as i64;
        // 窓が出力の 0 より前で終わる切り出しは、出力に入らない
        let synthesis = placed + pad as i64;
        debug_assert!(window_widths(marks, cycle.mark).1 <= pad);
        if synthesis >= 0 {
            overlap_add(
                signal,
                marks,
                cycle.mark,
                synthesis as usize,
                &mut accumulated,
                &mut window_sum,
                downshift_gain(route.transposition_ratio(cycle.position)),
            );
        }
    }

    // 窓の和が 1 を下回る (比が 1 未満の) ときは、1 で割る。 窓が重ならない切り出しが、窓の和で 1 点ずつ
    // 割られて元の 2 周期へ戻り、音高が変わらなくなるのを防ぐ。 平らな窓の形にもならないので、倍音の漏れが
    // 素の Hann と同じになる (比 0.5 の包絡の上乗せが 4.08 dB から 0.55 dB)。 下がる音量は、切り出しに
    // 掛けた倍率が補う (窓の和には倍率を入れない)
    let samples = (0..out_len)
        .map(|index| {
            let divisor = window_sum[pad + index].max(1.0);
            (accumulated[pad + index] / divisor) as f32
        })
        .collect();
    StretchOutput {
        samples,
        carry_out: trajectory.carry_out,
        cycle_ratios: vec![1.0 + trajectory.correction; trajectory.cycles.len()],
    }
}

/// 1 周期あたりの補正の上限 (セント)。 整数の位置に置く丸めの揺れ (40 ms の窓で約 0.9 セント) が足されても、
/// 10 セント未満に収まる余裕を持たせる。
const MAX_CORRECTION_CENTS: f64 = 8.0;
/// 補正を探し直す回数。
const SOLVE_ITERATIONS: usize = 12;
/// これ以下の差 (サンプル) は 0 とみなす (浮動小数点の丸め)。
const NEGLIGIBLE_OFFSET: f64 = 1e-6;
/// 前へ足す切り出しの位置を、前の切り出しのマークの間隔で戻り直す最大の回数。
const PREVIOUS_ITERATIONS: usize = 3;

/// 置く切り出し 1 つ。
struct Cycle {
    /// 合成の位置 `τ_k` (出力の中の小数の位置)。
    position: f64,
    /// 分析のマークの番号。
    mark: usize,
}

/// 補正 `c` でたどった合成の位置の列と、終わりの差。
struct Trajectory {
    /// 置く切り出し (先頭は、`τ_0 > 0` のときに足した前の切り出し)。
    cycles: Vec<Cycle>,
    /// 補正の割合 `c` (各周期の長さに `1 + c` をかけた)。
    correction: f64,
    /// 終わりの継ぎ目の音を決める周期の番号 (`τ_0` を 0 番目とする)。
    anchor: usize,
    /// その周期の、丸めた置く位置での軌道と分析のマークの位相の差 (半周期以内)。
    carry_out: f64,
    /// その周期の、丸める前の位置での差 (補正を探すのに使う)。
    offset: f64,
    /// 始まりから、その周期までの長さ。
    span: f64,
}

/// 合成の位置をたどるのに必要な入力。
struct Route<'a> {
    marks: &'a [usize],
    positions: &'a [f64],
    ratios: &'a [f64],
    /// `τ_0`。
    start: f64,
    /// 出力の終わりの次の元の位置。
    end_source: f64,
}

impl Route<'_> {
    /// 位置 `position` に当たる元の位置の添字。
    fn index_at(&self, position: f64) -> usize {
        (position.round().max(0.0) as usize).min(self.positions.len() - 1)
    }

    /// 位置 `position` に置く切り出しの移調の比。 その切り出しから次の切り出しまでの間隔を決める比で、
    /// 周期の端数の吸収の補正 `1 + c` は含まない。 倍率 ([`downshift_gain`]) の比に使う。
    fn transposition_ratio(&self, position: f64) -> f64 {
        clean_ratio(self.ratios.get(self.index_at(position)).copied())
    }

    /// 出力の位置 `position` に切り出しを置いたときの、後ろの元のサンプルとの位相の差。
    fn offset_at(&self, position: f64) -> f64 {
        let out_len = self.positions.len() as f64;
        trajectory_offset(self.marks, position - out_len + self.end_source)
    }

    /// 終わりの継ぎ目の音を決める周期。 補正なしの軌道で、後ろの元の位置に合うマークが `end_source` に
    /// 最も近い周期 (同じ距離なら前)。 その周期を位相の合う位置へ動かすと、出力の終わりに最も近くなる。
    fn pick_anchor(&self, visited: &[f64]) -> usize {
        let out_len = self.positions.len() as f64;
        let distance = |&position: &f64| {
            let source = position - out_len + self.end_source;
            (self.marks[nearest_mark(self.marks, source)] as f64 - self.end_source).abs()
        };
        visited
            .iter()
            .map(distance)
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(step, _)| step)
    }

    /// 位置 `position` の切り出し (マーク `mark`) の 1 つ前の切り出し。 間隔は、前の切り出しのマークの
    /// 前方の間隔 `D_j / ratio × (1 + c)` (`ratio` は前の切り出しの位置の比)。 前の切り出しのマークは
    /// 前の位置で決まるので、`mark` の間隔で戻った位置のマークの間隔で戻り直す (最大 `PREVIOUS_ITERATIONS` 回)。
    /// 返す切り出しのマークは、最後の位置に最も近いマーク。
    fn previous_cycle(&self, position: f64, mark: usize, correction: f64) -> Cycle {
        let mut previous = Cycle { position, mark };
        for _ in 0..PREVIOUS_ITERATIONS {
            let ratio = clean_ratio(self.ratios.get(self.index_at(previous.position)).copied());
            let stepped =
                position - forward_interval(self.marks, previous.mark) / ratio * (1.0 + correction);
            let found = nearest_mark(self.marks, self.positions[self.index_at(stepped)]);
            let settled = found == previous.mark;
            previous = Cycle {
                position: stepped,
                mark: found,
            };
            if settled {
                break;
            }
        }
        previous
    }

    /// 補正 `correction` ですべての周期をたどる。 差を測る周期は `anchor` 番目で、`None` なら補正なしの軌道から選ぶ。
    /// 補正で周期の位置が動いても、同じ番号の周期で測る (補正に対して差が連続になる)。
    fn trace(&self, correction: f64, anchor: Option<usize>) -> Trajectory {
        let out_len = self.positions.len();
        let mut position = self.start;
        let mut cycles = Vec::new();
        let mut visited = Vec::new();
        loop {
            let index = self.index_at(position);
            let mark = nearest_mark(self.marks, self.positions[index]);
            let placed = position.round() as i64;
            let (left, _) = window_widths(self.marks, mark);
            let step = visited.len();
            visited.push(position);
            // 窓の左の端が出力の終わりに届くまで置く。 差を測る周期までは進める
            if placed - left as i64 >= out_len as i64 {
                if anchor.is_none_or(|target| step >= target) {
                    break;
                }
            } else {
                cycles.push(Cycle { position, mark });
            }
            let ratio = clean_ratio(self.ratios.get(index).copied());
            position += forward_interval(self.marks, mark) / ratio * (1.0 + correction);
        }
        // τ_0 が 0 より後ろなら、窓が出力の 0 を覆うまで前へ足す
        let mut leading = Vec::new();
        let mut position = self.start;
        let mut mark = nearest_mark(self.marks, self.positions[self.index_at(position)]);
        while position > 0.0 {
            let previous = self.previous_cycle(position, mark, correction);
            position = previous.position;
            mark = previous.mark;
            leading.push(previous);
        }
        leading.reverse();
        leading.append(&mut cycles);

        let anchor = anchor.unwrap_or_else(|| self.pick_anchor(&visited));
        let anchor_position = visited[anchor.min(visited.len() - 1)];
        Trajectory {
            cycles: leading,
            correction,
            anchor,
            carry_out: self.offset_at(anchor_position.round()),
            offset: self.offset_at(anchor_position),
            span: anchor_position - self.start,
        }
    }

    /// 継ぎ目の差が最も小さくなる補正 (1 周期あたり 8 セント以内) の軌道を返す。
    fn absorb_fraction(&self) -> Trajectory {
        let limit = MAX_CORRECTION_CENTS / 1200.0;
        let (lowest, highest) = ((-limit).exp2() - 1.0, limit.exp2() - 1.0);
        let mut best = self.trace(0.0, None);
        let target = Some(best.anchor);
        let (mut correction, mut offset, mut span) = (0.0_f64, best.offset, best.span);
        for _ in 0..SOLVE_ITERATIONS {
            if best.carry_out.abs() <= NEGLIGIBLE_OFFSET {
                break;
            }
            // 差を測る周期の位置は、補正に `span / (1 + c)` の割合で比例する
            let next =
                (correction - offset * (1.0 + correction) / span.max(1.0)).clamp(lowest, highest);
            if next == correction {
                break;
            }
            let candidate = self.trace(next, target);
            (correction, offset, span) = (next, candidate.offset, candidate.span);
            if candidate.carry_out.abs() < best.carry_out.abs() {
                best = candidate;
            }
        }
        if best.carry_out.abs() <= NEGLIGIBLE_OFFSET {
            best.carry_out = 0.0;
        }
        best
    }
}

/// 元の位置を `[0, len − 1]` に収める。 有限でない位置は前の位置 (最初は 0)。
fn clean_positions(positions: &[f64], len: usize) -> Vec<f64> {
    let upper = len.saturating_sub(1) as f64;
    let mut previous = 0.0_f64;
    positions
        .iter()
        .map(|&position| {
            if position.is_finite() {
                previous = position.clamp(0.0, upper);
            }
            previous
        })
        .collect()
}

/// `signal` の小数の位置 `position` (`[0, len − 1]` の内側) の線形補間。 空の信号は 0。
fn interpolate(signal: &[f32], position: f64) -> f32 {
    if signal.is_empty() {
        return 0.0;
    }
    let base = (position.floor() as usize).min(signal.len() - 1);
    let next = (base + 1).min(signal.len() - 1);
    let fraction = position - base as f64;
    let (a, b) = (f64::from(signal[base]), f64::from(signal[next]));
    (a + (b - a) * fraction) as f32
}

/// 移調の比。 有限の正の数でない比は 1、ほかは `[0.5, 2.0]` に収める。
fn clean_ratio(ratio: Option<f64>) -> f64 {
    match ratio {
        Some(ratio) if ratio.is_finite() && ratio > 0.0 => ratio.clamp(MIN_RATIO, MAX_RATIO),
        _ => 1.0,
    }
}

/// マーク `index` の前方の間隔 (最後のマークでは前の間隔)。
fn forward_interval(marks: &[usize], index: usize) -> f64 {
    if index + 1 < marks.len() {
        (marks[index + 1] - marks[index]) as f64
    } else {
        (marks[index] - marks[index - 1]) as f64
    }
}

/// マーク `index` の後方の間隔 (最初のマークでは前方の間隔)。
fn backward_interval(marks: &[usize], index: usize) -> f64 {
    if index > 0 {
        (marks[index] - marks[index - 1]) as f64
    } else {
        forward_interval(marks, index)
    }
}

/// `position` 以下で最も近い分析のマーク (なければ最初のマーク)。
fn nearest_mark_at_or_before(marks: &[usize], position: f64) -> usize {
    marks
        .partition_point(|&mark| mark as f64 <= position)
        .saturating_sub(1)
}

/// `position` に最も近い分析のマーク (同じ距離なら前)。
fn nearest_mark(marks: &[usize], position: f64) -> usize {
    let after = marks.partition_point(|&mark| mark as f64 <= position);
    if after == 0 {
        0
    } else if after == marks.len() {
        marks.len() - 1
    } else if position - marks[after - 1] as f64 <= marks[after] as f64 - position {
        after - 1
    } else {
        after
    }
}

/// 終わりを越えた軌道の位置に当たる元の位置 `source` と、最も近い分析のマークの位相の差
/// (`source` − マーク)。 後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか。 半周期以内に収める。
/// 半周期は、マークの後ろ (`source` がマーク以上) では前方の間隔の半分、マークの手前では後方の間隔の半分。
fn trajectory_offset(marks: &[usize], source: f64) -> f64 {
    let mark = nearest_mark(marks, source);
    let interval = if source < marks[mark] as f64 {
        backward_interval(marks, mark)
    } else {
        forward_interval(marks, mark)
    };
    let half_period = interval / 2.0;
    (source - marks[mark] as f64).clamp(-half_period, half_period)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_testkit::harmonic;

    const PERIOD: usize = 240;

    /// 48 kHz の 200 Hz (周期 240)、倍音 10 個。
    fn tone() -> Vec<f32> {
        harmonic(48000, 200.0, 10, 0.3, 16800)
    }

    /// 周期 240 の倍数のマーク (信号の長さ 16800 未満)。
    fn tone_marks() -> Vec<usize> {
        (0..70).map(|i| i * PERIOD).collect()
    }

    /// 元の区間 [2400, 2400 + source_len) を `out_len` サンプルに写す元の位置。
    fn linear_positions(source_len: usize, out_len: usize) -> Vec<f64> {
        (0..out_len)
            .map(|i| 2400.0 + i as f64 * source_len as f64 / out_len as f64)
            .collect()
    }

    fn stretch(
        signal: &[f32],
        marks: &[usize],
        positions: &[f64],
        ratios: &[f64],
        carry_in: f64,
    ) -> StretchOutput {
        psola_stretch(&StretchInput {
            signal,
            marks,
            source_positions: positions,
            ratios,
            carry_in,
        })
    }

    /// 正のゼロ交差 (前が負、後が 0 以上) の間隔の中央値 (中央の半分だけ見る)。
    fn median_crossing_interval(samples: &[f32]) -> usize {
        let crossings: Vec<usize> = (1..samples.len())
            .filter(|&i| samples[i - 1] < 0.0 && samples[i] >= 0.0)
            .collect();
        let quarter = crossings.len() / 4;
        let middle = &crossings[quarter..crossings.len() - quarter];
        let mut gaps: Vec<usize> = middle.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(gaps.len() > 4, "crossings {crossings:?}");
        gaps.sort_unstable();
        gaps[gaps.len() / 2]
    }

    /// 中央の 8000 サンプルの、遅れ `lag` での正規化自己相関。
    fn correlation_at(samples: &[f32], lag: usize) -> f64 {
        let middle = &samples[2000..10000];
        let (mut cross, mut head, mut tail) = (0.0_f64, 0.0_f64, 0.0_f64);
        for i in 0..middle.len() - lag {
            let (a, b) = (f64::from(middle[i]), f64::from(middle[i + lag]));
            cross += a * b;
            head += a * a;
            tail += b * b;
        }
        cross / (head * tail).sqrt().max(1e-12)
    }

    /// 正規化自己相関が最大になる遅れ (サンプル)。 遅れ 40〜799 で見る。
    fn best_lag(samples: &[f32]) -> usize {
        (40..800)
            .map(|lag| (lag, correlation_at(samples, lag)))
            .fold(
                (0, f64::MIN),
                |best, item| {
                    if item.1 > best.1 { item } else { best }
                },
            )
            .0
    }

    fn same_bits(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    #[test]
    fn output_has_the_requested_length() {
        let signal = tone();
        let marks = tone_marks();
        for out_len in [24000_usize, 6000] {
            let positions = linear_positions(12000, out_len);
            let output = stretch(&signal, &marks, &positions, &vec![1.0; out_len], 0.0);
            assert_eq!(output.samples.len(), out_len);
            assert!(output.samples.iter().all(|x| x.is_finite()));
        }
    }

    #[test]
    fn unit_map_reproduces_the_signal() {
        let signal = tone();
        let marks = tone_marks();
        let positions: Vec<f64> = (0..12000).map(|i| 2400.0 + i as f64).collect();
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 12000], 0.0);
        assert_eq!(output.samples.len(), 12000);
        let largest = output
            .samples
            .iter()
            .zip(&signal[2400..14400])
            .fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(largest <= 1e-4, "largest difference {largest}");
        assert!(signal[2400..14400].iter().any(|x| x.abs() > 0.1));
    }

    #[test]
    fn stretched_tone_keeps_the_period() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 24000);
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 24000], 0.0);
        assert_eq!(output.samples.len(), 24000);
        let gap = median_crossing_interval(&output.samples);
        assert!((239..=241).contains(&gap), "median interval {gap}");
    }

    #[test]
    fn ratio_changes_the_period() {
        let signal = tone();
        let marks = tone_marks();
        let positions: Vec<f64> = (0..12000).map(|i| 2400.0 + i as f64).collect();
        // 比 2.0 は周期 120、比 0.5 は 480、境界の内側の 0.6 は 400
        for (ratio, expected) in [(2.0, 120_usize), (0.5, 480), (0.6, 400)] {
            let output = stretch(&signal, &marks, &positions, &vec![ratio; 12000], 0.0);
            assert_eq!(output.samples.len(), 12000);
            let lag = best_lag(&output.samples);
            assert!(
                (expected - 1..=expected + 1).contains(&lag),
                "ratio {ratio}: period {lag}"
            );
        }
        // 比 2.0 は、正のゼロ交差の間隔でも 120
        let output = stretch(&signal, &marks, &positions, &vec![2.0; 12000], 0.0);
        let gap = median_crossing_interval(&output.samples);
        assert!((119..=121).contains(&gap), "median interval {gap}");
        // 比 0.5 は、周期 480 の波形に正のゼロ交差が 2 回ずつ (240 おき) あるので、ゼロ交差の間隔では測れない。
        // 遅れ 480 の相関が高く、遅れ 240 の相関は明らかに低い (元の 240 の周期のままではない)
        let output = stretch(&signal, &marks, &positions, &vec![0.5; 12000], 0.0);
        let at_period = correlation_at(&output.samples, 480);
        let at_half = correlation_at(&output.samples, 240);
        assert!(at_period > 0.99, "correlation at 480: {at_period}");
        assert!(at_half < 0.9, "correlation at 240: {at_half}");
    }

    #[test]
    fn ratios_are_limited_to_half_and_double() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 18000);
        for (outside, limit) in [(0.3, 0.5), (3.0, 2.0)] {
            let at_limit = stretch(&signal, &marks, &positions, &vec![limit; 18000], 0.0);
            let beyond = stretch(&signal, &marks, &positions, &vec![outside; 18000], 0.0);
            assert_eq!(at_limit.samples.len(), 18000);
            assert!(
                same_bits(&beyond.samples, &at_limit.samples),
                "ratio {outside}"
            );
            // 境界の内側の値は丸められない
            let inside = limit * if limit < 1.0 { 1.2 } else { 0.9 };
            let moved = stretch(&signal, &marks, &positions, &vec![inside; 18000], 0.0);
            assert!(
                !same_bits(&moved.samples, &at_limit.samples),
                "ratio {inside}"
            );
        }
    }

    /// 山を中心にした (cos 位相の) 200 Hz、倍音 10 個。 周期 240 のマークが山に当たる。
    fn peak_tone() -> Vec<f32> {
        (0..16800)
            .map(|i| {
                let phase = 2.0 * std::f64::consts::PI * 200.0 * i as f64 / 48000.0;
                (1..=10)
                    .map(|k| 0.3 / k as f64 * (k as f64 * phase).cos())
                    .sum::<f64>() as f32
            })
            .collect()
    }

    fn largest_second_difference(samples: &[f32]) -> f32 {
        samples
            .windows(3)
            .fold(0.0_f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
    }

    #[test]
    fn ratio_one_half_has_no_spike_at_the_seams() {
        // 比 0.5 で間隔が一定のマークは、隣の窓がちょうど接する点で窓の和が 0 になる。
        // そこで元のサンプルへ切り替えると、絞った両隣の間に 1 点だけ突出する
        let signal = peak_tone();
        let marks = tone_marks();
        let positions: Vec<f64> = (0..12000).map(|i| 2400.0 + i as f64).collect();
        let output = stretch(&signal, &marks, &positions, &vec![0.5; 12000], 0.0);
        assert_eq!(output.samples.len(), 12000);
        let original = largest_second_difference(&signal[2400..14400]);
        // 比 0.5 の切り出しには倍率が掛かり、波形全体が倍率の分だけ大きくなる。 倍率で割ってから比べる
        // 比 0.5 の倍率 `downshift_gain(0.5)`
        let gain = 1.586_773_715_306_733_4_f64 as f32;
        let stretched = largest_second_difference(&output.samples) / gain;
        assert!(original > 0.005, "original {original}");
        assert!(
            stretched <= original * 1.1,
            "second difference {stretched} > {original} x 1.1"
        );
    }

    fn rms(samples: &[f32]) -> f64 {
        (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn lowering_keeps_the_volume() {
        // 下げた声 (合成の母音) の音量 (RMS) が、元の声の同じ範囲と 1.5 dB 以内。
        // 倍率がないと、比 0.5 で約 −3.5 dB
        let voice = vox_testkit::formant_voice(
            48_000,
            38_400,
            |_| 6900.0 + 1200.0 * (200.0_f64 / 440.0).log2(),
            |_| 1.0,
        );
        let positions: Vec<f64> = (0..24000).map(|i| 4800.0 + i as f64).collect();
        let source = rms(&voice.samples[7200..26400]);
        for shift_cents in [-100.0_f64, -299.0, -300.0, -301.0, -600.0, -1100.0, -1200.0] {
            let ratio = (shift_cents / 1200.0).exp2();
            let output = stretch(
                &voice.samples,
                &voice.cycle_starts,
                &positions,
                &vec![ratio; 24000],
                0.0,
            );
            let difference = 20.0 * (rms(&output.samples[2400..21600]) / source).log10();
            assert!(
                difference.abs() <= 1.5,
                "shift {shift_cents}: volume difference {difference} dB"
            );
        }
    }

    /// サンプルのビット列 (リトルエンディアン) の FNV-1a 64。
    fn fnv1a(bytes: impl IntoIterator<Item = u8>) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    }

    #[test]
    fn time_only_stretch_is_unchanged() {
        // 移調の比が 1 (足りない比) で長さだけを変えた音符は、倍率が掛からず、倍率を足す前と同じ出力になる。
        // 値は、倍率を足す前の計算 (HEAD 299c76d) で測った。 端数の吸収の補正 `1 + c` を倍率の比に含めると、
        // 端数が残る長さ (45089・28889) で変わる
        let voice = vox_testkit::formant_voice(
            48_000,
            38_400,
            |_| 6900.0 + 1200.0 * (200.0_f64 / 440.0).log2(),
            |_| 1.0,
        );
        assert_eq!(voice.cycle_starts.len(), 160);
        // (出力の長さ, samples の FNV-1a, samples の RMS, carry_out のビット列, cycle_ratios の個数, cycle_ratios の FNV-1a)
        let cases: [(usize, u64, f64, u64, usize, u64); 6] = [
            (
                19200,
                0x641b_609c_a954_6f5a,
                0.113_166_812_572_700_53,
                0,
                81,
                0xe6cd_f3f5_1f18_f2b8,
            ),
            (
                38400,
                0x416e_6938_2201_26e8,
                0.113_171_456_773_087_54,
                0,
                161,
                0x3ae2_5d00_0f49_c7b8,
            ),
            (
                76800,
                0x8170_9d5c_4a5e_0a9d,
                0.113_071_136_716_716_05,
                0,
                321,
                0x9053_8bde_c04f_f98c,
            ),
            (
                45089,
                0x4247_17ae_1378_1df8,
                0.113_179_125_401_125_47,
                0xbfd2_fd2a_b68a_0000,
                189,
                0xbd12_b9c1_383c_0204,
            ),
            (
                28889,
                0xa7d0_671e_c916_66d0,
                0.112_856_699_964_138_57,
                0,
                121,
                0xd18e_c084_42a5_5ee0,
            ),
            (
                30000,
                0x937d_42f3_eb34_a1b9,
                0.113_171_456_771_655_55,
                0,
                126,
                0xd4bd_cfea_8af3_2c85,
            ),
        ];
        for (out_len, samples_hash, samples_rms, carry_bits, cycle_count, cycles_hash) in cases {
            let positions: Vec<f64> = (0..out_len)
                .map(|i| i as f64 * (38_400.0 / out_len as f64))
                .collect();
            let output = stretch(&voice.samples, &voice.cycle_starts, &positions, &[], 0.0);
            let label = format!("out_len {out_len}");
            assert_eq!(
                fnv1a(
                    output
                        .samples
                        .iter()
                        .flat_map(|s| s.to_bits().to_le_bytes())
                ),
                samples_hash,
                "{label}: samples"
            );
            assert_eq!(rms(&output.samples), samples_rms, "{label}: rms");
            assert_eq!(output.carry_out.to_bits(), carry_bits, "{label}: carry_out");
            assert_eq!(output.cycle_ratios.len(), cycle_count, "{label}: cycles");
            assert_eq!(
                fnv1a(
                    output
                        .cycle_ratios
                        .iter()
                        .flat_map(|r| r.to_bits().to_le_bytes())
                ),
                cycles_hash,
                "{label}: cycle_ratios"
            );
        }
    }

    #[test]
    fn invalid_ratios_are_one() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 18000);
        let reference = stretch(&signal, &marks, &positions, &vec![1.0; 18000], 0.0);
        assert_eq!(reference.samples.len(), 18000);
        for bad in [f64::NAN, 0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY] {
            let output = stretch(&signal, &marks, &positions, &vec![bad; 18000], 0.0);
            assert!(
                same_bits(&output.samples, &reference.samples),
                "ratio {bad}"
            );
        }
        // 足りない比も 1
        let short = stretch(&signal, &marks, &positions, &[], 0.0);
        assert!(same_bits(&short.samples, &reference.samples));
    }

    #[test]
    fn degenerate_inputs_return_finite_output() {
        // 値がそのまま位置になる信号: 線形補間の期待値は位置そのもの
        let ramp: Vec<f32> = (0..5000).map(|i| i as f32).collect();
        let positions: Vec<f64> = (0..1000).map(|i| 100.0 + i as f64 * 0.5).collect();
        let unusable: [&[usize]; 4] = [&[], &[1000], &[500, 500, 600], &[100, 200, 5000]];
        for marks in unusable {
            let output = stretch(&ramp, marks, &positions, &[], 0.0);
            assert_eq!(output.samples.len(), 1000);
            for (i, sample) in output.samples.iter().enumerate() {
                assert_eq!(*sample, (100.0 + i as f64 * 0.5) as f32, "marks {marks:?}");
            }
            assert_eq!(output.carry_out, 0.0);
            assert!(output.cycle_ratios.is_empty());
        }
        // 伸ばす区間が 1 周期 (240) より短い
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(100, 1000);
        let output = stretch(&signal, &marks, &positions, &vec![1.0; 1000], 0.0);
        assert_eq!(output.samples.len(), 1000);
        assert!(output.samples.iter().all(|x| x.is_finite()));
        // 出力の長さ 0
        let output = stretch(&signal, &marks, &[], &[], 0.0);
        assert!(output.samples.is_empty());
        assert!(output.carry_out.is_finite());
    }

    #[test]
    fn extreme_values_do_not_panic() {
        let signal = tone();
        let marks = tone_marks();
        let positions = [f64::NAN, -5.0, 1e300, f64::INFINITY, 2400.0, 99999.0];
        for carry_in in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300] {
            let output = stretch(&signal, &marks, &positions, &[], carry_in);
            assert_eq!(output.samples.len(), 6);
            assert!(output.samples.iter().all(|x| x.is_finite()));
            assert!(output.carry_out.is_finite());
        }
        let empty = stretch(&[], &[], &positions, &[], 0.0);
        assert_eq!(empty.samples, vec![0.0; 6]);
    }

    #[test]
    fn same_input_same_bits() {
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 17000);
        let ratios: Vec<f64> = (0..17000).map(|i| 1.0 + i as f64 / 34000.0).collect();
        let first = stretch(&signal, &marks, &positions, &ratios, 17.5);
        let second = stretch(&signal, &marks, &positions, &ratios, 17.5);
        assert_eq!(first.samples.len(), 17000);
        assert!(same_bits(&first.samples, &second.samples));
        assert_eq!(first.carry_out.to_bits(), second.carry_out.to_bits());
        assert!(!first.cycle_ratios.is_empty());
        assert_eq!(first.cycle_ratios.len(), second.cycle_ratios.len());
        assert!(
            first
                .cycle_ratios
                .iter()
                .zip(&second.cycle_ratios)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    /// 周期の比 `ratio` のずれ (セント)。
    fn cents(ratio: f64) -> f64 {
        1200.0 * ratio.log2()
    }

    /// 2 つの信号の差の RMS。
    fn rms_difference(a: &[f32], b: &[f32]) -> f64 {
        let sum: f64 = a
            .iter()
            .zip(b)
            .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
            .sum();
        (sum / a.len() as f64).sqrt()
    }

    /// 元 `source_len` サンプルを `out_len` サンプルに写した、比 1 の伸縮。
    fn stretch_region(source_len: usize, out_len: usize, carry_in: f64) -> StretchOutput {
        let positions = linear_positions(source_len, out_len);
        stretch(
            &tone(),
            &tone_marks(),
            &positions,
            &vec![1.0; out_len],
            carry_in,
        )
    }

    #[test]
    fn matching_period_returns_zero_and_leaves_the_cycles_alone() {
        // 元 50 周期 (12000) をそのまま 50 周期へ: 周期が合う
        let output = stretch_region(12000, 12000, 0.0);
        assert_eq!(output.samples.len(), 12000);
        assert_eq!(output.carry_out, 0.0);
        assert!(output.cycle_ratios.len() > 50);
        assert!(output.cycle_ratios.iter().all(|&r| r == 1.0));
        // 元 50 周期を 96 周期へ (比 1.92): 出力の長さも周期の整数倍。 最後のサンプルの元の位置が
        // 整数でなく、0.48 サンプルの差が出るので、それを吸収する (補正は 0.1 セントより小さい)
        let output = stretch_region(12000, 23040, 0.0);
        assert_eq!(output.carry_out, 0.0);
        assert!(output.cycle_ratios.iter().all(|&r| cents(r).abs() < 0.1));
    }

    #[test]
    fn carry_out_is_within_half_period() {
        // 周期 240 の 100 周期 + 0.37 周期 (24089) と、+ 0.5 周期 (24120)。 半周期ちょうども収まる。
        // 短い区間 (元 4 周期。 吸収できるのは約 12 サンプル) の 8 周期 + 0.37 周期 (2009) と + 0.5 周期 (2040) も同じ
        for (source_len, out_len) in [(12000, 24089), (12000, 24120), (960, 2009), (960, 2040)] {
            let output = stretch_region(source_len, out_len, 0.0);
            assert_eq!(output.samples.len(), out_len);
            assert!(
                output.carry_out.abs() <= 120.0,
                "out_len {out_len}: carry_out {}",
                output.carry_out
            );
        }
    }

    #[test]
    fn long_region_absorbs_to_zero() {
        // 100 周期 × 0.464% × 240 = 約 111 サンプルまで吸収できる。 差は 0.37 周期 = 88.8 サンプル弱 (88.5)
        let output = stretch_region(12000, 24089, 0.0);
        assert_eq!(output.carry_out, 0.0);
        // 短い区間 (元 4 周期 → 出力 8 周期 + 0.37 周期 = 2009): 吸収できるのは約 9 サンプル (約 1920 × 0.464%)。
        // 差は 88.5 サンプル遅れ側なので、79.5 サンプル前後が残る
        let output = stretch_region(960, 2009, 0.0);
        assert_eq!(output.samples.len(), 2009);
        assert_ne!(output.carry_out, 0.0);
        assert!(
            (-81.0..-78.0).contains(&output.carry_out),
            "carry_out {}",
            output.carry_out
        );
    }

    #[test]
    fn cycle_ratios_stay_under_10_cents() {
        // 長い区間: 補正は 88.5 サンプル / 約 24000 サンプル = 約 0.37% (約 6.4 セント) で、上限には届かない
        let output = stretch_region(12000, 24089, 0.0);
        assert!(output.cycle_ratios.len() > 100);
        let largest = output
            .cycle_ratios
            .iter()
            .fold(0.0_f64, |m, &r| m.max(cents(r).abs()));
        assert!(
            (6.0..7.0).contains(&largest),
            "largest {largest} cents (expected about 6.4)"
        );
        // 短い区間: 上限 8 セントまで使い、10 セントを超えない
        let output = stretch_region(960, 2009, 0.0);
        assert!(output.cycle_ratios.len() > 8);
        for &ratio in &output.cycle_ratios {
            let shift = cents(ratio);
            assert!((7.9..8.1).contains(&shift.abs()), "{shift} cents");
        }
        // 受け取った差を減らす向きも、10 セント未満
        for carry_in in [100.0, -100.0] {
            let output = stretch_region(12000, 12000, carry_in);
            for &ratio in &output.cycle_ratios {
                assert!(cents(ratio).abs() < 10.0, "carry_in {carry_in}: {ratio}");
            }
        }
    }

    #[test]
    fn carry_in_is_absorbed() {
        // 100 サンプルの差は、100 周期 (24000) あれば吸収できる (上限 約 111 サンプル)
        let output = stretch_region(12000, 24000, 100.0);
        assert_eq!(output.carry_out, 0.0);
        let output = stretch_region(12000, 24000, -100.0);
        assert_eq!(output.carry_out, 0.0);
        // 50 周期 (12000) では約 56 サンプル (12000 × 0.464%) しか吸収できず、44 サンプル前後が残る (符号は差のまま)
        let output = stretch_region(12000, 12000, 100.0);
        assert!(
            (43.0..46.0).contains(&output.carry_out),
            "carry_out {}",
            output.carry_out
        );
        // -100 は始まりが 100 サンプル早く、終わりまでに周期が 1 つ増える (12240 サンプル × 0.464% = 57 サンプル)
        let output = stretch_region(12000, 12000, -100.0);
        assert!(
            (-46.0..-42.0).contains(&output.carry_out),
            "carry_out {}",
            output.carry_out
        );
        // 4 周期 (960) ではほとんど吸収できない
        let output = stretch_region(960, 960, 100.0);
        assert_ne!(output.carry_out, 0.0);
        assert!(output.carry_out.abs() <= 120.0);
        assert!(
            (90.0..100.0).contains(&output.carry_out),
            "carry_out {}",
            output.carry_out
        );
    }

    #[test]
    fn carry_in_aligns_the_start() {
        let signal = tone();
        let output = stretch_region(12000, 12000, 60.0);
        // 出力の位置 [0, 240) に当たる元の信号は [2400, 2640)。 60 サンプル後ろへずらすと [2340, 2580)
        let shifted = &signal[2340..2580];
        let unshifted = &signal[2400..2640];
        let shifted_error = rms_difference(&output.samples[..240], shifted);
        let unshifted_error = rms_difference(&output.samples[..240], unshifted);
        assert!(
            shifted_error < unshifted_error * 0.5,
            "shifted {shifted_error}, unshifted {unshifted_error}"
        );
    }

    #[test]
    fn carry_in_is_clamped() {
        // 半周期 (120) を超える差は 120 に収める。 NaN は 0
        for (given, clamped) in [(1000.0, 120.0), (-1000.0, -120.0), (f64::NAN, 0.0)] {
            let output = stretch_region(12000, 12000, given);
            let reference = stretch_region(12000, 12000, clamped);
            assert!(
                same_bits(&output.samples, &reference.samples),
                "carry_in {given}"
            );
            assert_eq!(output.carry_out.to_bits(), reference.carry_out.to_bits());
        }
        // 境界の内側の 119 は 120 と違う出力
        let inside = stretch_region(12000, 12000, 119.0);
        let edge = stretch_region(12000, 12000, 120.0);
        assert!(!same_bits(&inside.samples, &edge.samples));
    }

    /// 元の信号の 2 階差の絶対値の最大 (母音の中)。
    fn original_second_difference() -> f32 {
        largest_second_difference(&tone()[240..16560])
    }

    #[test]
    fn end_seam_follows_the_returned_carry() {
        // 出力の後ろへ、後ろの元の信号を `round(carry_out)` だけ後ろへずらして続ける。 継ぎ目の前後 480 サンプルの
        // 2 階差の最大が、元の信号の 1.1 倍以下 (位相が 1 サンプルずれると 8 倍近くになる)
        let signal = tone();
        let base = original_second_difference();
        assert!(base > 0.005, "base {base}");
        let cases = [
            (12000, 12000, -60.0),
            (12000, 12000, -30.0),
            (12000, 12000, -90.0),
            (12000, 24089, 0.0),
            (12000, 24000, 0.0),
            (12000, 24000, -100.0),
            (12000, 24000, 50.0),
        ];
        for (source_len, out_len, carry_in) in cases {
            let output = stretch_region(source_len, out_len, carry_in);
            let shift = output.carry_out.round() as i64;
            let end = 2400 + source_len as i64;
            let mut joined: Vec<f32> = output.samples[out_len - 480..].to_vec();
            joined.extend((0..480).map(|p| signal[(end + p - shift) as usize]));
            let seam = largest_second_difference(&joined);
            assert!(
                seam <= base * 1.1,
                "{source_len} -> {out_len}, carry_in {carry_in}: carry_out {}, seam {seam} > {base} x 1.1",
                output.carry_out
            );
        }
    }

    #[test]
    fn start_seam_follows_the_carry_in() {
        // 前の元の信号を `carry_in` だけ後ろへずらして続けた信号の後ろへ、出力をつなぐ
        let signal = tone();
        let base = original_second_difference();
        for carry_in in [60_i64, 100] {
            let output = stretch_region(12000, 12000, carry_in as f64);
            let mut joined: Vec<f32> = (-480..0)
                .map(|p| signal[(2400 + p - carry_in) as usize])
                .collect();
            joined.extend_from_slice(&output.samples[..480]);
            let seam = largest_second_difference(&joined);
            assert!(
                seam <= base * 1.1,
                "carry_in {carry_in}: seam {seam} > {base} x 1.1"
            );
        }
    }

    #[test]
    fn ramped_ratio_with_whole_cycles_returns_a_phase_difference_of_at_most_one_sample() {
        // 比が両端で 1、内側で 2 の出力 (両端の 1920 サンプルで周波数の比が直線に移る)。 周期の数は
        // ((12000 − 3840) × 2 + 1920 × 3) / 240 = 92 で整数なので、周期が合う。 比が移る区間は周期が 1 つごとに
        // 変わり、補正の探し直しが少ないと数サンプルの差が残る
        let signal = tone();
        let marks = tone_marks();
        let positions = linear_positions(12000, 12000);
        let ratios: Vec<f64> = (0..12000_usize)
            .map(|i| 1.0 + (i.min(11999 - i) as f64 / 1920.0).min(1.0))
            .collect();
        let output = stretch(&signal, &marks, &positions, &ratios, 0.0);
        assert!(
            output.carry_out.abs() <= 1.0,
            "carry_out {}",
            output.carry_out
        );
    }

    /// 間隔が 216 と 264 で交互になるマーク (0, 216, 480, 696, 960, 1176, 1440, ...)。
    fn uneven_marks() -> Vec<usize> {
        let mut marks = vec![0_usize];
        for i in 0..20 {
            let last = *marks.last().unwrap();
            marks.push(last + if i % 2 == 0 { 216 } else { 264 });
        }
        marks
    }

    #[test]
    fn trajectory_offset_uses_the_backward_interval_before_a_mark() {
        let marks = uneven_marks();
        assert_eq!(&marks[..5], &[0, 216, 480, 696, 960]);
        // マーク 480 (後方の間隔 264、前方の間隔 216) の 130 サンプル手前。 最も近いのは 480 で、
        // 差 −130 は後方の半周期 132 に収まる (前方の半周期 108 で切ってはいけない)
        assert_eq!(trajectory_offset(&marks, 350.0), -130.0);
        // マークの後ろは、前方の半周期 (108) に収まる差のまま
        assert_eq!(trajectory_offset(&marks, 580.0), 100.0);
        // 最初のマークの手前は前方の間隔を使い、最後のマークの後ろは前の間隔を使う
        assert_eq!(trajectory_offset(&marks, -20.0), -20.0);
        let last = *marks.last().unwrap() as f64;
        assert_eq!(trajectory_offset(&marks, last + 500.0), 132.0);
    }

    #[test]
    fn leading_cycle_steps_back_by_the_previous_mark_interval() {
        // 元の位置は 490 から 2 サンプルずつ進む。 τ_0 = (480 − 490) + 108 = 98。 そこに置く切り出しは
        // 元の位置 686 に最も近いマーク 696 (前方の間隔 264)。 1 つ前の切り出しは元の位置の先頭 490 に最も近いマーク
        // 480 (前方の間隔 216) なので、位置は 98 − 216 = −118 (今のマークの間隔 264 で戻る −166 ではない)
        let marks = uneven_marks();
        let positions: Vec<f64> = (0..200).map(|i| 490.0 + 2.0 * i as f64).collect();
        let route = Route {
            marks: &marks,
            positions: &positions,
            ratios: &[],
            start: 98.0,
            end_source: 892.0,
        };
        let trajectory = route.trace(0.0, None);
        let first = &trajectory.cycles[0];
        let second = &trajectory.cycles[1];
        assert_eq!((first.position, first.mark), (-118.0, 2));
        assert_eq!((second.position, second.mark), (98.0, 3));
    }
}
