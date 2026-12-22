//! PSOLA (ピッチ同期の重ね合わせ) の部品。
//!
//! 有声の区間を、ピッチマークを中心にした 1 周期ごとの切り出しに分け、間隔を変えて重ね合わせる。
//! 音符の値・無声の扱い・無音化・のりしろは扱わない (vox-render の `PsolaRenderer` が扱う)。

use std::collections::VecDeque;
use std::f64::consts::PI;

/// 最初の合成のマークより前で、重ね合わせた窓の和がこの値以下のサンプルは、重ね合わせの結果でなく入力を使う。
const MIN_WINDOW_SUM: f64 = 1e-6;

/// 比の下限と上限。 下限は、窓の和が 0 になる隙間が必ずできる領域 (一定の間隔のマークで 0.5 未満) を避けるためで、
/// 下限以上なら隙間がないという意味ではない (`psola_shift_with_span` の doc を参照)。
pub(crate) const MIN_RATIO: f64 = 0.5;
pub(crate) const MAX_RATIO: f64 = 2.0;

/// 位相の合わせ直しで、1 マークあたりに補正できる量 (そのマークの間隔に対する割合)。
const MAX_CORRECTION: f64 = 0.05;

/// 持ち越しの補正を、上限まで上げるのにかける歩数 (1 歩目は上限の 1/4、2 歩目は 2/4、…)。
const CARRY_RAMP_STEPS: usize = 4;

/// `psola_shift` が位相の合わせ直しを集める、アンカーの手前の長さ (サンプル)。 48 kHz の 50 ms。
/// サンプルレートが違うときは、`psola_shift_with_span` に `サンプルレート × 50 / 1000` を渡す。
const DEFAULT_ALIGN_SPAN: usize = 2400;

/// 有声の区間 `signal` の音高を、マークごとの周波数の比 `ratios` で変えて `out` に書く。
/// 位相の合わせ直しの長さは 48 kHz の 50 ms (2400 サンプル)。 [`psola_shift_with_span`] を参照。
pub fn psola_shift(signal: &[f32], marks: &[usize], ratios: &[f64], out: &mut [f32]) {
    psola_shift_with_span(signal, marks, ratios, DEFAULT_ALIGN_SPAN, out);
}

/// 有声の区間 `signal` の音高を、マークごとの周波数の比 `ratios` で変えて `out` に書く。
///
/// `signal` は 1 チャンネルの有声の区間、`marks` はその中のピッチマークの位置 (狭義に増える。 `signal.len()` 未満)、
/// `ratios` はマークごとの周波数の比 (`2^(変化量 / 1200)`)、`out.len()` は `signal.len()` と同じ。
/// `align_span` は、位相の合わせ直し (手順 2b) の補正をアンカーの手前に集める長さ (サンプル。 通常は 50 ms)。
///
/// 1. 分析のマーク `m_i` の切り出しは、左の幅 `m_i − m_{i−1}`・右の幅 `m_{i+1} − m_i` の非対称な Hann 窓
///    (端のマークは内側の幅を両側に使う)。
/// 2. 合成の位置は f64 で積算する: `τ_0 = m_0`、`τ_{k+1} = τ_k + D_j / ratio_j`。 `j` は `round(τ_k)` に
///    最も近い分析のマーク (同じ距離なら前)、`D_j` は前方の間隔 `m_{j+1} − m_j` (最後のマークでは
///    `m_j − m_{j−1}`)。 切り出しを置く位置は `round(τ_k)` で、切り出しの窓の左の端が `signal.len()` に届くまで置く
///    (信号の終わりまで窓が途切れない)。 最後の分析のマークより後は、最後のマークの切り出しを使う。
///    - 2b. 位相の合わせ直し: 比がちょうど 1.0 のマークが 2 つ以上続く区間の最初のマーク (ただし最初のマークでない
///      もの) を「アンカー」とする。 編集した範囲を通った後に比が 1 に戻っても、`τ` が分析のマークから最大で間隔の
///      半分ずれたまま進み、元の音との重ね合わせで打ち消し合いや不連続が起きるので、`τ` がアンカーのマークにちょうど
///      重なるようにする。 補正しなければアンカーの手前で届く位置 (`τ` の最も近いマークが初めてアンカー以降になる位置)
///      と、そのマークの差を補正量とし、アンカーの手前 `align_span` サンプルの中の、比が 1 でないマークの間隔へ、
///      Hann の重みで配る。 1 マークあたりの補正は、そのマークの間隔の 5% まで。 上限を超えた分は、同じ窓の中の、
///      まだ上限に届いていないマークへ、Hann の重みの比で配り直す (窓が受け持てる量は、窓の中のマークの数 × 5%)。
///      補正すると `τ` の最も近いマークが入れ替わり、先読みした位置と実際に届く位置がずれるので、補正の配り方は、
///      窓の中の毎マーク、実際に進んだ `τ` から決め直す (差が窓の受け持てる量に収まれば、`τ` はアンカーにちょうど届く)。
///      窓の中のマークがすべて上限に届いても配りきれない分は、アンカーの後ろの
///      比が 1 のマーク (比がちょうど 1.0 のマークが 2 つ以上続く区間) で、毎回の間隔を `τ` と最も近いマークの差だけ
///      補正して持ち越す。 上限は同じ 5% だが、持ち越しの始まりは 4 歩かけて上限の 1/4、2/4、3/4、4/4 と上げる。 差が上限以内になったら、`τ` は分析のマークにちょうど重なる。 補正した後の
///      間隔も、比 `[0.5, 2.0]` の範囲 (`D/2` 以上 `2D` 以下) に収める。 比の値で進め方を切り替える特例ではなく、
///      比が 1.0 のマークの連続を、合わせ終える地点として使う。
/// 3. 各合成の位置に、`j` の切り出しを中心を合わせて足し、同じ位置に窓の値も足す。 切り出しには、その切り出しから
///    次の切り出しまでの間隔を決める比 (位相の合わせ直しの補正を含まない比) で求めた倍率 ([`downshift_gain`]) を
///    掛ける。 比が 1 以上なら 1。 窓の値には倍率を掛けない。
/// 4. 最初の合成のマーク (最初の分析のマークの位置) 以降は、`max(窓の和, 1)` で割る。 窓の和が 0 の隙間も、
///    重ね合わせた値 (0 に近い値) をそのまま使い、`signal` の値へ跳ばない。 比 0.5 付近でも、窓の和で割って窓が
///    打ち消されることがなく、音高が下がる。 最初のマークより前は、窓の和が 1e-6 より大きいサンプルを和で割る
///    (下限 1 を当てると声の頭が欠ける。 倍率は掛かる)。 和がそれ以下のサンプルは `signal` の値を使う。
///
/// 比は `[0.5, 2.0]` に収める。 一定の間隔のマークでは、比が 0.5 未満になると隣り合う窓の和が 0 になる隙間が
/// 必ずできる。 0.5 以上でも、マークの間隔が一定でないと、0.5〜0.6 付近で窓の和が 0 の隙間ができうる。 最初の
/// マーク以降の隙間は、上のとおり重ね合わせた値になるので、値が跳ばない。
/// 下げた声の波形の山は、比 0.5 で倍率 (約 1.59 倍) の分だけ高くなる。 音量 (RMS) を保つためである。
/// 有限の正の数でない比 (NaN・0・負・無限大) と、`ratios` がマークより短いときの足りない比は 1 として扱う。
///
/// マークが 2 つ未満、マークが狭義に増えていない、`signal` の外にある、`signal` と `out` の長さが違うときは、
/// 変換せずに `signal` を `out` に写す (長さが違うときは短い方の長さまで。 panic しない)。
/// 比が 1 のマークの連続の中では、マークの間隔によらず、`out` は `signal` と 1e-6 以内で一致する。 ただし、
/// 編集した範囲の後は、位相を合わせ終えた後から (窓の中で合わせ終えれば、アンカーの次のマークから。 持ち越しが
/// あれば、その分だけ後)。 最後のマークより後は、一致を求めない。
///
/// 同じ入力からビット単位で同じ結果を返す。
pub fn psola_shift_with_span(
    signal: &[f32],
    marks: &[usize],
    ratios: &[f64],
    align_span: usize,
    out: &mut [f32],
) {
    let copied = signal.len().min(out.len());
    out[..copied].copy_from_slice(&signal[..copied]);
    if signal.len() != out.len() || !is_usable(marks, signal.len()) {
        return;
    }
    let len = signal.len();
    let ratios = clean_ratios(ratios, marks.len());
    let mut accumulated = vec![0.0_f64; len];
    let mut window_sum = vec![0.0_f64; len];
    for (position, nearest) in synthesis_marks(marks, &ratios, len, align_span) {
        let placed = position.round() as usize;
        overlap_add(
            signal,
            marks,
            nearest,
            placed,
            &mut accumulated,
            &mut window_sum,
            downshift_gain(ratios[nearest]),
        );
    }
    // 最初の合成のマークは、最初の分析のマークの位置に置く
    let first_synthesis = marks[0];
    for (index, slot) in out.iter_mut().enumerate() {
        if index >= first_synthesis {
            // 窓の和が 0 の隙間も、重ね合わせた値 (0 に近い値) をそのまま使い、元のサンプルへ跳ばない。
            // 窓の和が 1 に満たない所を割って持ち上げることもしない
            *slot = (accumulated[index] / window_sum[index].max(1.0)) as f32;
        } else if window_sum[index] > MIN_WINDOW_SUM {
            // 最初のマークより前は、窓の和で割る (下限 1 を当てると声の頭が欠ける)
            *slot = (accumulated[index] / window_sum[index]) as f32;
        }
    }
}

/// マークごとの比。 足りない比と、有限の正の数でない比は 1、ほかは `[0.5, 2.0]` に収める。
fn clean_ratios(ratios: &[f64], count: usize) -> Vec<f64> {
    (0..count)
        .map(|index| {
            let ratio = ratios.get(index).copied().unwrap_or(1.0);
            if ratio.is_finite() && ratio > 0.0 {
                ratio.clamp(MIN_RATIO, MAX_RATIO)
            } else {
                1.0
            }
        })
        .collect()
}

/// マーク `index` の前方の間隔 (最後のマークでは前の間隔)。
fn interval(marks: &[usize], index: usize) -> f64 {
    if index + 1 < marks.len() {
        (marks[index + 1] - marks[index]) as f64
    } else {
        (marks[index] - marks[index - 1]) as f64
    }
}

/// `placed` に最も近い分析のマーク (同じ距離なら前)。 `nearest` から前へは戻らない。
fn nearest_mark(marks: &[usize], mut nearest: usize, placed: usize) -> usize {
    while nearest + 1 < marks.len()
        && placed.abs_diff(marks[nearest + 1]) < placed.abs_diff(marks[nearest])
    {
        nearest += 1;
    }
    nearest
}

/// 合成の位置 `τ_k` と、そこに置く切り出しの分析のマークの番号の列。
fn synthesis_marks(
    marks: &[usize],
    ratios: &[f64],
    len: usize,
    align_span: usize,
) -> Vec<(f64, usize)> {
    let last = marks.len() - 1;
    // 比がちょうど 1.0 のマークが 2 つ以上続く区間の中のマーク (最後のマークは除く)
    let in_run = run_flags(ratios);
    // アンカー: 比 1 の区間の最初のマーク (手前のマークの比は 1 でない)
    let anchors: Vec<usize> = (1..last)
        .filter(|&index| {
            ratios[index] == 1.0 && ratios[index + 1] == 1.0 && ratios[index - 1] != 1.0
        })
        .collect();
    let mut result = Vec::new();
    let mut position = marks[0] as f64;
    let mut nearest = 0;
    let mut anchor_index = 0;
    // 合わせ直しの計画 (これからの各ステップの補正量) と、その計画を立てたときの、アンカーで合わせる差
    let mut plan: VecDeque<f64> = VecDeque::new();
    let mut planned = 0.0_f64;
    let mut carry_steps = 0_usize;
    loop {
        let placed = position.round() as usize;
        nearest = nearest_mark(marks, nearest, placed);
        // 窓の左の端が信号の終わりに届くまで置く (終わりの手前で窓が途切れて元の信号へ飛ばないように)
        if placed.saturating_sub(window_widths(marks, nearest).0) >= len {
            break;
        }
        result.push((position, nearest));
        let step_interval = interval(marks, nearest);
        if nearest < last && in_run[nearest] {
            // 比 1 の区間: τ を最も近いマークへ、1 マークあたり間隔の 5% までの補正で近づける。
            // 補正は、始まりから CARRY_RAMP_STEPS 歩かけて上限まで上げる (急な寄り道を避ける)
            plan.clear();
            let error = position - marks[nearest] as f64;
            if error == 0.0 {
                carry_steps = 0;
                position = marks[nearest] as f64 + step_interval;
            } else {
                carry_steps += 1;
                let ramp = (carry_steps as f64 / CARRY_RAMP_STEPS as f64).min(1.0);
                let cap = MAX_CORRECTION * step_interval * ramp;
                if error.abs() <= cap {
                    carry_steps = 0;
                    position = marks[nearest] as f64 + step_interval;
                } else {
                    position += step_interval - error.signum() * cap;
                }
            }
            continue;
        }
        carry_steps = 0;
        while anchor_index < anchors.len() && anchors[anchor_index] <= nearest {
            anchor_index += 1;
            plan.clear();
        }
        // 計画は、窓の中の毎ステップ、実際に進んだ位置から立て直す。 補正すると最も近いマークが入れ替わり、
        // 先読みした軌道と実際の軌道がずれるので、最初の計画のままではアンカーにちょうど届かない。
        // ただし、立て直した差が、続けている計画の差から間隔の半分より離れているときは、先読みの届くマークが
        // 隣へ入れ替わっている (差が周期の半分に近いと起きる。 補正で変わる差は、多くても間隔の半分)。
        // そこで向きを変えると、それまでの補正が無駄になるので、続けている計画をそのまま進める
        if let Some(&anchor) = anchors.get(anchor_index)
            && align_span > 0
            && position >= marks[anchor] as f64 - align_span as f64
            && let Some((needed, corrections)) = plan_corrections(
                marks, ratios, &in_run, anchor, position, nearest, align_span,
            )
            && (plan.is_empty() || (needed - planned).abs() <= step_interval / 2.0)
        {
            plan = corrections;
            planned = needed;
        }
        // 続けている計画の補正は、前に予測した軌道の間隔で決めたものなので、最も近いマークが入れ替わったときの
        // ために、実際の間隔でも収める
        let correction = plan.pop_front().unwrap_or(0.0).clamp(
            -MAX_CORRECTION * step_interval,
            MAX_CORRECTION * step_interval,
        );
        let step = (step_interval / ratios[nearest] + correction)
            .clamp(step_interval * MIN_RATIO, step_interval * MAX_RATIO);
        position += step;
    }
    result
}

/// 比がちょうど 1.0 のマークが 2 つ以上続く区間の中のマーク (最後のマークは除く) に真を立てる。
fn run_flags(ratios: &[f64]) -> Vec<bool> {
    let last = ratios.len() - 1;
    (0..=last)
        .map(|index| {
            ratios[index] == 1.0
                && ((index < last && ratios[index + 1] == 1.0)
                    || (index > 0 && ratios[index - 1] == 1.0))
        })
        .collect()
}

/// アンカーの手前の、補正しなければ届く位置を先読みし、その位置を最も近いマークへ重ねるための差 (マーク − 位置) と、
/// 手前の各ステップの補正量 (先頭が現在のステップ)。 補正は `align_span` の中の比が 1 でないステップへ
/// Hann の重みで配り、1 ステップあたり間隔の 5% までとする。 上限を超えた分は、同じ窓の中の、まだ上限に
/// 届いていないステップへ配り直す ([`distribute`])。 補正できるステップがないときと、届くマークが比 1 の区間の
/// 中にないときは `None`。
fn plan_corrections(
    marks: &[usize],
    ratios: &[f64],
    in_run: &[bool],
    anchor: usize,
    mut position: f64,
    mut nearest: usize,
    align_span: usize,
) -> Option<(f64, VecDeque<f64>)> {
    let window_start = marks[anchor] as f64 - align_span as f64;
    // 各ステップの (重み, 間隔)
    let mut steps: Vec<(f64, f64)> = Vec::new();
    loop {
        nearest = nearest_mark(marks, nearest, position.round() as usize);
        if nearest >= anchor {
            break;
        }
        let step_interval = interval(marks, nearest);
        let ratio = ratios[nearest];
        let weight = if position >= window_start && ratio != 1.0 {
            0.5 - 0.5 * (2.0 * PI * (position - window_start) / align_span as f64).cos()
        } else {
            0.0
        };
        steps.push((weight, step_interval));
        position += step_interval / ratio;
    }
    let total: f64 = steps.iter().map(|(weight, _)| weight).sum();
    if total <= 0.0 || nearest + 1 >= marks.len() || !in_run[nearest] {
        return None;
    }
    let needed = marks[nearest] as f64 - position;
    Some((needed, distribute(needed, &steps).into()))
}

/// `needed` を、`steps` の各ステップ (重み, 間隔) へ重みの比で配る。 1 ステップあたり間隔の 5% までとし、
/// 上限を超えた分は、まだ上限に届いていないステップへ、重みの比で配り直す。 余りがなくなるか、重みのある
/// ステップがすべて上限に届くまで繰り返す。 余りが出る巡では少なくとも 1 ステップが新しく上限に届くので、
/// 繰り返しはステップの数までで終わる。 上限に届いていないステップの補正は、重みに比例したままになる。
/// 重みのあるステップがすべて上限に届いても残る分は、配らない (アンカーの後ろへ持ち越される)。
fn distribute(needed: f64, steps: &[(f64, f64)]) -> Vec<f64> {
    let mut corrections = vec![0.0_f64; steps.len()];
    let mut at_limit = vec![false; steps.len()];
    let mut remaining = needed;
    for _ in 0..steps.len() {
        let total: f64 = steps
            .iter()
            .zip(&at_limit)
            .filter(|(_, at_limit)| !**at_limit)
            .map(|((weight, _), _)| weight)
            .sum();
        if remaining == 0.0 || total <= 0.0 {
            break;
        }
        let mut excess = 0.0;
        for (index, &(weight, step_interval)) in steps.iter().enumerate() {
            if at_limit[index] || weight <= 0.0 {
                continue;
            }
            let cap = MAX_CORRECTION * step_interval;
            let wanted = corrections[index] + remaining * (weight / total);
            let limited = wanted.clamp(-cap, cap);
            if limited != wanted {
                at_limit[index] = true;
                excess += wanted - limited;
            }
            corrections[index] = limited;
        }
        remaining = excess;
    }
    corrections
}

/// マークが 2 つ以上で、狭義に増え、すべて `len` 未満か。
pub(crate) fn is_usable(marks: &[usize], len: usize) -> bool {
    marks.len() >= 2
        && marks.windows(2).all(|pair| pair[0] < pair[1])
        && marks[marks.len() - 1] < len
}

/// 分析のマーク `index` の窓の左と右の幅。 端のマークは内側の間隔を両側に使う。
pub(crate) fn window_widths(marks: &[usize], index: usize) -> (usize, usize) {
    if index == 0 {
        (marks[1] - marks[0], marks[1] - marks[0])
    } else if index == marks.len() - 1 {
        (
            marks[index] - marks[index - 1],
            marks[index] - marks[index - 1],
        )
    } else {
        (
            marks[index] - marks[index - 1],
            marks[index + 1] - marks[index],
        )
    }
}

/// 下げるときの倍率の上乗せ (dB)。 下げる量が `DOWNSHIFT_FULL_CENTS` 以上のときの値。
const DOWNSHIFT_EXTRA_DB: f64 = 1.0;
/// 上乗せが全量になる、下げる量 (セント)。 これより浅いときは、下げる量に比例して上乗せを減らす。
const DOWNSHIFT_FULL_CENTS: f64 = 300.0;

/// 下げるときの倍率。 [`overlap_add`] の `gain` に渡す。
///
/// 比 `ratio` が 1 以上なら 1。 1 未満なら `1 / √ratio × 10^(x / 20)`、`x = 1.0 dB × min(下げる量 / 300 セント, 1)`、
/// 下げる量は `−1200 × log2(ratio)` (セント)。 比は `[0.5, 2.0]` に収めてから使い、有限の正の数でない比は 1 とみなす。
pub(crate) fn downshift_gain(ratio: f64) -> f64 {
    if !ratio.is_finite() || ratio <= 0.0 {
        return 1.0;
    }
    let ratio = ratio.clamp(MIN_RATIO, MAX_RATIO);
    if ratio >= 1.0 {
        return 1.0;
    }
    let down_cents = -1200.0 * ratio.log2();
    let extra_db = DOWNSHIFT_EXTRA_DB * (down_cents / DOWNSHIFT_FULL_CENTS).min(1.0);
    10f64.powf(extra_db / 20.0) / ratio.sqrt()
}

/// 分析のマーク `index` の切り出しを、中心を `synthesis` に合わせて `accumulated` に足し、窓の値を `window_sum` に足す。
///
/// `accumulated` に足す値にだけ `gain` を掛ける。 `window_sum` には掛けない。
pub(crate) fn overlap_add(
    signal: &[f32],
    marks: &[usize],
    index: usize,
    synthesis: usize,
    accumulated: &mut [f64],
    window_sum: &mut [f64],
    gain: f64,
) {
    let center = marks[index];
    let (left, right) = window_widths(marks, index);
    let first = center.saturating_sub(left);
    let last = (center + right).min(signal.len() - 1);
    for (source, &sample) in signal.iter().enumerate().take(last + 1).skip(first) {
        let (distance, width) = if source < center {
            (center - source, left)
        } else {
            (source - center, right)
        };
        let weight = 0.5 + 0.5 * (PI * distance as f64 / width as f64).cos();
        // 合成のマークを中心にした位置。 範囲の外は捨てる
        let Some(target) = (synthesis + source).checked_sub(center) else {
            continue;
        };
        if target >= accumulated.len() {
            continue;
        }
        accumulated[target] += gain * weight * f64::from(sample);
        window_sum[target] += weight;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_testkit::{noise, pulse_train, sine};

    /// 200 セント上げる周波数の比 `2^(200/1200)`。
    fn up_200() -> f64 {
        2f64.powf(200.0 / 1200.0)
    }

    fn shift(signal: &[f32], marks: &[usize], ratios: &[f64]) -> Vec<f32> {
        let mut out = vec![0.0_f32; signal.len()];
        psola_shift(signal, marks, ratios, &mut out);
        out
    }

    /// 0.5 を超えるサンプルの位置。
    fn peaks(samples: &[f32]) -> Vec<usize> {
        (0..samples.len()).filter(|&i| samples[i] > 0.5).collect()
    }

    fn uniform_marks(period: usize, count: usize) -> Vec<usize> {
        (0..count).map(|i| i * period).collect()
    }

    fn assert_close(actual: &[f32], expected: &[f32], tolerance: f32, what: &str) {
        assert_eq!(actual.len(), expected.len(), "{what}: length");
        for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
            assert!((a - e).abs() <= tolerance, "{what}[{i}]: {a} != {e}");
        }
    }

    #[test]
    fn ratio_one_reproduces_the_input_between_the_first_and_last_marks() {
        let signal = noise(1, 0.5, 4800);
        let marks = uniform_marks(480, 10);
        let out = shift(&signal, &marks, &[1.0; 10]);
        assert!(signal.iter().any(|x| x.abs() > 0.1));
        assert_close(&out[0..=4320], &signal[0..=4320], 1e-6, "ratio 1");
    }

    #[test]
    fn raising_a_pulse_train_by_200_cents_gives_a_period_of_427_64() {
        // 480 / 2^(1/6) = 427.64。 位置は丸めて置くので、間隔は 427 か 428
        let signal = pulse_train(480, 1.0, 4800);
        let marks = uniform_marks(480, 10);
        let out = shift(&signal, &marks, &[up_200(); 10]);
        let found = peaks(&out);
        // 合成の位置は 427.64 おき。 最後の分析のマーク (4320) より後も信号の終わりまで置く
        assert_eq!(found.len(), 12, "{found:?}");
        assert_eq!(found[0], 0);
        for pair in found.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((427..=429).contains(&gap), "gap {gap} in {found:?}");
        }
        for &position in &found {
            assert!(out[position] > 0.8, "[{position}] = {}", out[position]);
        }
    }

    #[test]
    fn lowering_a_pulse_train_by_200_cents_gives_a_period_of_538_78() {
        // 480 × 2^(1/6) = 538.78。 位置は丸めて置くので、間隔は 538 か 539
        let signal = pulse_train(480, 1.0, 4800);
        let marks = uniform_marks(480, 10);
        let ratio = 1.0 / up_200();
        let out = shift(&signal, &marks, &[ratio; 10]);
        let found = peaks(&out);
        assert_eq!(found.len(), 9, "{found:?}");
        for pair in found.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((538..=540).contains(&gap), "gap {gap} in {found:?}");
        }
    }

    #[test]
    fn each_mark_uses_its_own_ratio() {
        // マーク 0〜4 は比 1 (間隔 480 のまま)、マーク 5〜9 は +200 セント (間隔 428)
        let signal = pulse_train(480, 1.0, 4800);
        let marks = uniform_marks(480, 10);
        let mut ratios = vec![1.0; 5];
        ratios.extend([up_200(); 5]);
        let found = peaks(&shift(&signal, &marks, &ratios));
        let first: Vec<usize> = found.iter().copied().take(7).collect();
        assert_eq!(first, [0, 480, 960, 1440, 1920, 2400, 2828], "{found:?}");
    }

    #[test]
    fn zero_or_one_mark_copies_the_input() {
        let signal = noise(2, 0.5, 1000);
        let none = shift(&signal, &[], &[]);
        assert_eq!(none, signal);
        let single = shift(&signal, &[500], &[1.5]);
        assert_eq!(single, signal);
    }

    #[test]
    fn two_marks_are_processed() {
        let signal = noise(3, 0.5, 1500);
        // 比 1 では入力のまま
        let same = shift(&signal, &[400, 900], &[1.0, 1.0]);
        assert_close(&same[0..=900], &signal[0..=900], 1e-6, "two marks, ratio 1");
        // 比 1.5 では変わる
        let moved = shift(&signal, &[400, 900], &[1.5, 1.5]);
        assert!(moved.iter().all(|x| x.is_finite()));
        let largest = moved
            .iter()
            .zip(&signal)
            .fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(largest > 0.1, "largest difference {largest}");
    }

    #[test]
    fn invalid_marks_copy_the_input_without_panicking() {
        let signal = noise(4, 0.5, 1000);
        // 狭義に増えていない
        assert_eq!(shift(&signal, &[100, 100, 500], &[1.5; 3]), signal);
        assert_eq!(shift(&signal, &[500, 100], &[1.5; 2]), signal);
        // 区間の外
        assert_eq!(shift(&signal, &[100, 1000], &[1.5; 2]), signal);
        // 空の信号
        let mut out: Vec<f32> = Vec::new();
        psola_shift(&[], &[], &[], &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn the_same_input_gives_the_same_bits() {
        let signal = noise(5, 0.5, 4800);
        let marks = uniform_marks(480, 10);
        let ratios = [up_200(); 10];
        let first = shift(&signal, &marks, &ratios);
        let second = shift(&signal, &marks, &ratios);
        assert!(first.iter().any(|x| x.abs() > 0.1));
        assert!(
            first
                .iter()
                .zip(&second)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn ratio_one_reproduces_the_input_with_uneven_marks() {
        let signal = noise(6, 0.5, 2900);
        let marks = [0, 470, 955, 1430, 1925, 2400];
        let out = shift(&signal, &marks, &[1.0; 6]);
        assert_close(&out[0..=2400], &signal[0..=2400], 1e-6, "uneven marks");
    }

    #[test]
    fn a_small_shift_keeps_the_average_period() {
        // 120 / 2^(50/1200) = 116.58。 毎周期を整数に丸めると 117 になる
        let signal = pulse_train(120, 1.0, 4800);
        let marks = uniform_marks(120, 40);
        let ratio = 2f64.powf(50.0 / 1200.0);
        let found = peaks(&shift(&signal, &marks, &[ratio; 40]));
        assert!(found.len() > 30, "{found:?}");
        let average = (found[found.len() - 1] - found[0]) as f64 / (found.len() - 1) as f64;
        assert!((average - 116.58).abs() < 0.1, "average {average}");
    }

    #[test]
    fn the_output_after_the_last_mark_has_no_jump() {
        // 周期 480 の正弦波。 最後のマークは 4320、信号の長さは 4800
        let signal = sine(48000, 100.0, 0.5, 4800);
        let marks = uniform_marks(480, 10);
        let largest_step = |samples: &[f32]| {
            samples
                .windows(2)
                .fold(0.0_f32, |m, pair| m.max((pair[1] - pair[0]).abs()))
        };
        let natural = largest_step(&signal);
        for ratio in [1.0, up_200(), 1.0 / up_200()] {
            let out = shift(&signal, &marks, &[ratio; 10]);
            let after = largest_step(&out[4320..]);
            assert!(after < 2.0 * natural, "ratio {ratio}: {after} vs {natural}");
            assert!(after < 1.0, "ratio {ratio}: {after}");
        }
    }

    #[test]
    fn the_last_mark_may_be_the_last_sample() {
        let signal = noise(7, 0.5, 1000);
        let marks = [0, 250, 500, 750, 999];
        let out = shift(&signal, &marks, &[1.0; 5]);
        assert_close(&out[0..=999], &signal[0..=999], 1e-6, "last sample");
        let moved = shift(&signal, &marks, &[up_200(); 5]);
        assert!(moved.iter().all(|x| x.is_finite()));
        assert_eq!(moved.len(), 1000);
    }

    #[test]
    fn mismatched_lengths_copy_what_fits() {
        let signal = noise(8, 0.5, 100);
        let marks = [0, 50];
        let mut longer = vec![9.0_f32; 120];
        psola_shift(&signal, &marks, &[1.5, 1.5], &mut longer);
        assert_eq!(&longer[..100], &signal[..]);
        assert!(longer[100..].iter().all(|x| *x == 9.0));
        let mut shorter = vec![9.0_f32; 60];
        psola_shift(&signal, &marks, &[1.5, 1.5], &mut shorter);
        assert_eq!(&shorter[..], &signal[..60]);
    }

    #[test]
    fn an_invalid_ratio_is_treated_as_one() {
        let signal = noise(9, 0.5, 4800);
        let marks = uniform_marks(480, 10);
        let reference = shift(&signal, &marks, &[1.0; 10]);
        for bad in [f64::NAN, 0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY] {
            let mut ratios = vec![1.0; 10];
            ratios[4] = bad;
            let out = shift(&signal, &marks, &ratios);
            assert!(
                out.iter()
                    .zip(&reference)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "ratio {bad}"
            );
        }
    }

    #[test]
    fn a_missing_ratio_is_treated_as_one() {
        let signal = noise(10, 0.5, 4800);
        let marks = uniform_marks(480, 10);
        let mut padded = vec![up_200(); 4];
        padded.extend([1.0; 6]);
        let reference = shift(&signal, &marks, &padded);
        let short = shift(&signal, &marks, &[up_200(); 4]);
        assert!(reference.iter().zip(&signal).any(|(a, b)| a != b));
        assert!(
            short
                .iter()
                .zip(&reference)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn ratios_are_limited_to_half_and_double() {
        let signal = pulse_train(480, 1.0, 4800);
        let marks = uniform_marks(480, 10);
        let same = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits());
        let at_half = shift(&signal, &marks, &[0.5; 10]);
        assert!(same(&shift(&signal, &marks, &[0.3; 10]), &at_half));
        let at_double = shift(&signal, &marks, &[2.0; 10]);
        assert!(same(&shift(&signal, &marks, &[5.0; 10]), &at_double));
        // 境界の内側の値は丸められない
        assert!(!same(&shift(&signal, &marks, &[0.6; 10]), &at_half));
        assert!(!same(&shift(&signal, &marks, &[1.9; 10]), &at_double));
    }

    /// 間隔が `period ± amplitude` で揺れるマーク。
    fn jittered_marks_by(period: usize, count: usize, amplitude: usize) -> Vec<usize> {
        let mut marks = vec![0];
        for k in 1..count {
            let jitter = (k * 7) % (2 * amplitude + 1);
            let previous = marks[k - 1];
            marks.push(previous + period + jitter - amplitude);
        }
        marks
    }

    /// 間隔が `period ± 5` で揺れるマーク。
    fn jittered_marks(period: usize, count: usize) -> Vec<usize> {
        jittered_marks_by(period, count, 5)
    }

    /// 比の列: `plateau_start` まで 1、`ramp_start` まで `cents`、`ramp_end` まで 0 への線形のつなぎ、その後 1。
    fn edit_ratios(
        marks: &[usize],
        cents: f64,
        plateau_start: usize,
        ramp_start: usize,
        ramp_end: usize,
    ) -> Vec<f64> {
        marks
            .iter()
            .map(|&mark| {
                let shift = if mark < plateau_start {
                    0.0
                } else if mark < ramp_start {
                    cents
                } else if mark < ramp_end {
                    cents * (1.0 - (mark - ramp_start) as f64 / (ramp_end - ramp_start) as f64)
                } else {
                    0.0
                };
                (shift / 1200.0).exp2()
            })
            .collect()
    }

    /// `end` までで、入力と 1e-6 以内で一致し続ける最初のサンプルの位置。
    fn settled_from(out: &[f32], signal: &[f32], end: usize) -> usize {
        let mut start = end + 1;
        while start > 0 && (out[start - 1] - signal[start - 1]).abs() <= 1e-6 {
            start -= 1;
        }
        start
    }

    /// 比 1 のマークが 2 つ続く最初のマーク (ただし先頭でない) の番号。
    fn first_anchor(ratios: &[f64]) -> usize {
        (1..ratios.len() - 1)
            .find(|&i| ratios[i] == 1.0 && ratios[i + 1] == 1.0 && ratios[i - 1] != 1.0)
            .expect("アンカー")
    }

    /// 補正せずに進めたときの、アンカーの手前で届く位置と最も近いマークの差。
    fn uncorrected_error(marks: &[usize], ratios: &[f64], anchor: usize) -> f64 {
        let mut position = marks[0] as f64;
        let mut nearest = 0;
        loop {
            nearest = nearest_mark(marks, nearest, position.round() as usize);
            if nearest >= anchor {
                return position - marks[nearest] as f64;
            }
            position += interval(marks, nearest) / ratios[nearest];
        }
    }

    const EDIT_CENTS: [f64; 4] = [5.0, 10.0, 50.0, -200.0];

    #[test]
    fn the_phase_is_realigned_after_an_edit_and_the_input_returns() {
        let marks = jittered_marks(240, 90);
        let last = marks[marks.len() - 1];
        let signal = noise(12, 0.5, last + 500);
        for cents in EDIT_CENTS {
            let ratios = edit_ratios(&marks, cents, 4800, 9600, 12000);
            let anchor = first_anchor(&ratios);
            let out = shift(&signal, &marks, &ratios);
            let before = uncorrected_error(&marks, &ratios, anchor);
            let settled = settled_from(&out, &signal, last);
            let largest = (settled..=last)
                .map(|i| (out[i] - signal[i]).abs())
                .fold(0.0_f32, f32::max);
            // 補正しなければ、合成の位置は分析のマークから 10 サンプル以上ずれて届く
            assert!(before.abs() > 10.0, "{cents} cents: before {before}");
            assert!(largest <= 1e-6, "{cents} cents: largest {largest}");
            // 編集の前の比 1 の区間も、アンカーの後も、入力と一致する
            assert!(
                settled <= marks[anchor] + 600,
                "{cents} cents: settled at {settled}, anchor at {}",
                marks[anchor]
            );
            assert!(settled > 9600, "{cents} cents: settled at {settled}");
            assert!(
                (0..4500).all(|i| (out[i] - signal[i]).abs() <= 1e-6),
                "{cents} cents: before the edit"
            );
        }
    }

    #[test]
    fn the_correction_is_within_5_percent_of_the_interval_per_mark() {
        let marks = jittered_marks(240, 90);
        let last = marks[marks.len() - 1];
        for cents in EDIT_CENTS {
            let ratios = edit_ratios(&marks, cents, 4800, 9600, 12000);
            let anchor = first_anchor(&ratios);
            let positions = synthesis_marks(&marks, &ratios, last + 500, DEFAULT_ALIGN_SPAN);
            let mut corrected = 0;
            for pair in positions.windows(2) {
                let (position, nearest) = pair[0];
                let step = pair[1].0 - position;
                let plain = interval(&marks, nearest) / ratios[nearest];
                let limit = 0.05 * interval(&marks, nearest);
                assert!(
                    (step - plain).abs() <= limit + 1e-9,
                    "{cents} cents at {position}: step {step}, plain {plain}"
                );
                if (step - plain).abs() > 1e-9 {
                    corrected += 1;
                    // 補正は、アンカーの手前の 2400 サンプルより前にはない
                    assert!(
                        position >= marks[anchor] as f64 - 2400.0,
                        "{cents} cents: corrected at {position}"
                    );
                }
            }
            assert!(corrected >= 2, "{cents} cents: {corrected} corrected steps");
        }
    }

    #[test]
    fn what_cannot_be_corrected_in_the_span_is_carried_behind_the_anchor() {
        // 周期 480 (100 Hz)、つなぎの長さ 960 サンプルで −200 セント。 手前の 2 マークの補正 (各 24) では足りない
        let marks = jittered_marks(480, 60);
        let last = marks[marks.len() - 1];
        let signal = noise(13, 0.5, last + 1000);
        let ratios = edit_ratios(&marks, -200.0, 4800, 9600, 10560);
        let anchor = first_anchor(&ratios);
        let positions = synthesis_marks(&marks, &ratios, last + 1000, 960);
        let carried = positions.windows(2).any(|pair| {
            let (position, nearest) = pair[0];
            let plain = interval(&marks, nearest) / ratios[nearest];
            position >= marks[anchor] as f64 && (pair[1].0 - position - plain).abs() > 1e-9
        });
        assert!(carried, "持ち越しがない");
        // 持ち越しの補正は、上限の 1/4、2/4、3/4 と段階的に上がり、上限に届く
        let fractions: Vec<f64> = positions
            .windows(2)
            .filter(|pair| pair[0].1 >= anchor)
            .map(|pair| {
                let (position, nearest) = pair[0];
                let plain = interval(&marks, nearest) / ratios[nearest];
                (pair[1].0 - position - plain).abs() / (0.05 * interval(&marks, nearest))
            })
            .take_while(|fraction| *fraction > 1e-9)
            .collect();
        assert!(fractions.len() >= 6, "{fractions:?}");
        for (step, limit) in [0.25, 0.5, 0.75].into_iter().enumerate() {
            assert!(
                fractions[step] <= limit + 1e-9,
                "step {step}: {fractions:?}"
            );
            // 各段は、その段の上限まで使う (最初から小さすぎる補正で引き延ばさない)
            assert!(fractions[step] > limit - 0.01, "step {step}: {fractions:?}");
        }
        assert!(fractions.iter().any(|f| *f > 0.99), "{fractions:?}");
        let mut out = vec![0.0_f32; signal.len()];
        psola_shift_with_span(&signal, &marks, &ratios, 960, &mut out);
        let settled = settled_from(&out, &signal, last);
        assert!(settled > marks[anchor] + 480, "settled at {settled}");
        assert!(settled + 480 < last, "settled at {settled}, last {last}");
    }

    #[test]
    fn the_correction_never_exceeds_5_percent_of_the_actual_interval() {
        // 補正は予測した軌道で決めるので、適用するときに最も近いマークが入れ替わっても、
        // 実際の間隔の 5% を超えない。 周期・揺れ・移調量・つなぎの長さ・補正の長さを振る
        let mut worst = 0.0_f64;
        let mut cases = 0;
        for period in [160_usize, 240, 480] {
            for amplitude in [period / 50, period / 20, period / 10] {
                let marks = jittered_marks_by(period, 120, amplitude);
                let len = marks[marks.len() - 1] + 500;
                for cents in [5.0, 10.0, 50.0, 100.0, 200.0, -50.0, -100.0, -200.0] {
                    for ramp in [480_usize, 960, 2400] {
                        let ratios = edit_ratios(&marks, cents, 4800, 9600, 9600 + ramp);
                        for span in [480_usize, 960, 2400] {
                            let positions = synthesis_marks(&marks, &ratios, len, span);
                            cases += 1;
                            for pair in positions.windows(2) {
                                let (position, nearest) = pair[0];
                                let actual = interval(&marks, nearest);
                                let difference =
                                    (pair[1].0 - position - actual / ratios[nearest]).abs();
                                worst = worst.max(difference / actual);
                                assert!(
                                    difference <= 0.05 * actual + 1e-9,
                                    "period {period} ±{amplitude}, {cents} cents, ramp {ramp}, span {span} at {position}: {difference} / {actual}"
                                );
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 648);
        // 上限に届くシナリオを含む (上限を緩めると、このテストは落ちる)
        assert!(worst > 0.049, "worst {worst}");
    }

    #[test]
    fn the_correction_is_spread_with_a_hann_weight() {
        // 間隔 100 のマーク、比 2^(10/1200) が 10 マーク続いてアンカー (マーク 10、位置 1000)。 補正の長さは 1000
        let marks: Vec<usize> = (0..30).map(|i| i * 100).collect();
        let ratio = (10.0_f64 / 1200.0).exp2();
        let mut ratios = vec![ratio; 10];
        ratios.extend([1.0; 20]);
        let in_run = run_flags(&ratios);
        let (_, plan) = plan_corrections(&marks, &ratios, &in_run, 10, 0.0, 0, 1000).expect("計画");
        assert_eq!(plan.len(), 10);
        // 重みは位置 u = τ / 1000 の Hann: 0.5 − 0.5 cos(2π u)。 補正は重みに比例する
        let weight = |step: usize| {
            let u = step as f64 * 100.0 / ratio / 1000.0;
            0.5 - 0.5 * (2.0 * PI * u).cos()
        };
        assert_eq!(plan[0], 0.0);
        let reference = plan[4] / weight(4);
        assert!(reference.abs() > 0.1, "reference {reference}");
        for (step, correction) in plan.iter().enumerate() {
            assert!(
                (correction - reference * weight(step)).abs() < 1e-9,
                "step {step}: {correction} != {}",
                reference * weight(step)
            );
        }
        // 中ほどが最も大きく、両端へ向かって小さくなる
        assert!(plan[2].abs() < plan[4].abs() && plan[8].abs() < plan[5].abs());
        // 補正の合計が、アンカーのマークとの差になる
        let total: f64 = plan.iter().sum();
        let arrival: f64 = (0..10).map(|_| 100.0 / ratio).sum();
        assert!((total - (1000.0 - arrival)).abs() < 1e-9, "{total}");
    }

    #[test]
    fn what_exceeds_the_limit_is_redistributed_within_the_span() {
        // 間隔 100 のマーク、比 2^(50/1200) が 10 マーク続いてアンカー (マーク 10、位置 1000)。 補正の長さは 1000。
        // アンカーまでの差は 1000 − 10 × 97.15 = 28.47 で、Hann の重みのままでは中ほどのステップが上限 (5) を超える
        let marks: Vec<usize> = (0..30).map(|i| i * 100).collect();
        let ratio = (50.0_f64 / 1200.0).exp2();
        let mut ratios = vec![ratio; 10];
        ratios.extend([1.0; 20]);
        let in_run = run_flags(&ratios);
        let (_, plan) = plan_corrections(&marks, &ratios, &in_run, 10, 0.0, 0, 1000).expect("計画");
        assert_eq!(plan.len(), 10);
        let weight = |step: usize| {
            let u = step as f64 * 100.0 / ratio / 1000.0;
            0.5 - 0.5 * (2.0 * PI * u).cos()
        };
        let arrival: f64 = (0..10).map(|_| 100.0 / ratio).sum();
        let needed = 1000.0 - arrival;
        let weights: f64 = (0..10).map(weight).sum();
        let limit = 0.05 * 100.0;
        assert!(
            needed * weight(5) / weights > limit,
            "上限を超えるステップがない: {}",
            needed * weight(5) / weights
        );
        // どのステップも上限以内で、上限に届いたステップと届いていないステップがある
        let capped: Vec<usize> = (0..10).filter(|&step| plan[step] >= limit).collect();
        let free: Vec<usize> = (0..10).filter(|&step| plan[step] < limit).collect();
        assert!(plan.iter().all(|c| c.abs() <= limit), "{plan:?}");
        assert!(capped.len() >= 2 && free.len() >= 3, "{plan:?}");
        // 補正の合計が、アンカーまでの差に等しい (上限を超えた分を、窓の中で配り直している)
        let total: f64 = plan.iter().sum();
        assert!(
            (total - needed).abs() < 1e-9,
            "total {total}, needed {needed}: {plan:?}"
        );
        // 上限に届いていないステップの補正は、Hann の重みに比例する
        assert_eq!(plan[0], 0.0);
        let reference = plan[free[1]] / weight(free[1]);
        for &step in &free {
            assert!(
                (plan[step] - reference * weight(step)).abs() < 1e-9,
                "step {step}: {} != {}",
                plan[step],
                reference * weight(step)
            );
        }
        // 上限に届いたステップは、同じ比例なら上限を超える
        for &step in &capped {
            assert!(reference * weight(step) >= limit, "step {step}: {plan:?}");
        }
    }

    #[test]
    fn the_redistribution_uses_all_the_steps_before_giving_up() {
        // 差が、窓の中のステップが受け持てる量 (重みのある 8 ステップ × 5 = 40) を超えると、重みのあるステップは
        // すべて上限に届く。 重みが 0 のステップ (窓の始まりのステップ) には配らない
        let marks: Vec<usize> = (0..30).map(|i| i * 100).collect();
        let ratio = (-100.0_f64 / 1200.0).exp2();
        let mut ratios = vec![ratio; 9];
        ratios.extend([1.0; 21]);
        let in_run = run_flags(&ratios);
        // 9 ステップ × 105.95 = 953.5。 最も近いマークは 10 (位置 1000) で、差は 46.5。 アンカーはマーク 9
        let (_, plan) = plan_corrections(&marks, &ratios, &in_run, 9, 0.0, 0, 900).expect("計画");
        assert_eq!(plan.len(), 9);
        assert_eq!(plan[0], 0.0);
        for (step, correction) in plan.iter().enumerate().skip(1) {
            assert_eq!(*correction, 5.0, "step {step}: {plan:?}");
        }
    }

    #[test]
    fn downshift_gain_is_one_at_and_above_ratio_one() {
        for ratio in [1.0, 1.0001, 2.0] {
            assert_eq!(downshift_gain(ratio), 1.0, "ratio {ratio}");
        }
    }

    #[test]
    fn downshift_gain_matches_the_formula() {
        // 比 0.5 (−1200 セント): x = 1 dB。 √2 × 10^(1/20)
        assert!((downshift_gain(0.5) - 1.586_773_715_306_733_4).abs() < 1e-12);
        // −300 セント: x = 1 dB。 2^(300/2400) × 10^(1/20)
        let at_300 = downshift_gain(2f64.powf(-300.0 / 1200.0));
        assert!((at_300 - 1.223_569_800_609_411_1).abs() < 1e-12, "{at_300}");
        // −150 セント: x = 0.5 dB。 2^(150/2400) × 10^(0.5/20)
        let at_150 = downshift_gain(2f64.powf(-150.0 / 1200.0));
        assert!((at_150 - 1.106_150_894_141_215_7).abs() < 1e-12, "{at_150}");
    }

    #[test]
    fn downshift_gain_is_continuous_around_one() {
        let gain = downshift_gain(1.0 - 1e-9);
        assert!((gain - 1.0).abs() < 1e-6, "{gain}");
        assert!(gain > 1.0, "{gain}");
    }

    #[test]
    fn invalid_ratios_get_no_gain() {
        for bad in [f64::NAN, 0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(downshift_gain(bad), 1.0, "ratio {bad}");
        }
    }

    #[test]
    fn downshift_gain_clamps_the_ratio_to_half() {
        assert_eq!(downshift_gain(0.1), downshift_gain(0.5));
        assert!(downshift_gain(0.1) > 1.5, "{}", downshift_gain(0.1));
    }

    #[test]
    fn overlap_add_scales_the_signal_but_not_the_window_sum() {
        let signal = noise(15, 0.5, 2000);
        let marks = uniform_marks(480, 4);
        let add = |gain: f64| {
            let mut accumulated = vec![0.0_f64; 2000];
            let mut window_sum = vec![0.0_f64; 2000];
            overlap_add(
                &signal,
                &marks,
                1,
                600,
                &mut accumulated,
                &mut window_sum,
                gain,
            );
            (accumulated, window_sum)
        };
        let (plain, plain_sum) = add(1.0);
        let (scaled, scaled_sum) = add(1.5);
        assert!(plain.iter().any(|x| x.abs() > 0.01));
        assert_eq!(plain_sum, scaled_sum);
        for (index, (a, b)) in plain.iter().zip(&scaled).enumerate() {
            assert!((b - 1.5 * a).abs() < 1e-15, "[{index}] {b} != 1.5 * {a}");
        }
    }

    #[test]
    fn the_realignment_finishes_by_the_anchor_at_220_and_400_hz() {
        // 220 Hz (周期 218 ± 5) と 400 Hz (周期 120 ± 3)。 比は 1 → r → 50 ms の線形のつなぎ → 1。
        // 編集の長さを振って、アンカーで合わせる差 (補正しなければ残る位相のずれ) を、周期の半分まで振る
        for (period, amplitude) in [(218_usize, 5_usize), (120, 3)] {
            let marks = jittered_marks_by(period, 60000 / period, amplitude);
            let last = marks[marks.len() - 1];
            let len = last + 500;
            let signal = noise(14, 0.5, len);
            for cents in [25.0, 50.0, -200.0] {
                // 窓が受け持てる量は、50 ms の窓の中のステップの数 × 5%。 220 Hz の −200 セントでは 1 ステップが
                // 230〜245 サンプルに伸び、窓に入るのは 9〜10 ステップ (周期の 45〜50%) なので、周期の 35% までの差で
                // 確かめる。 ほかの組み合わせは、すべての差 (周期の半分まで) で確かめる
                let limit = if period == 218 && cents < 0.0 {
                    0.35
                } else {
                    1.0
                };
                let mut largest_checked = 0.0_f64;
                for ramp_start in (9600_usize..26400).step_by(240) {
                    let what = format!("period {period}, {cents} cents, ramp from {ramp_start}");
                    let ratios = edit_ratios(&marks, cents, 4800, ramp_start, ramp_start + 2400);
                    let anchor = first_anchor(&ratios);
                    let before = uncorrected_error(&marks, &ratios, anchor);
                    let relative = before.abs() / period as f64;
                    if relative > limit {
                        continue;
                    }
                    largest_checked = largest_checked.max(relative);
                    let positions = synthesis_marks(&marks, &ratios, len, DEFAULT_ALIGN_SPAN);
                    // アンカーに届いた合成の位置が、アンカーのマークに重なる
                    let (arrival, nearest) = *positions
                        .iter()
                        .find(|(_, nearest)| *nearest >= anchor)
                        .expect("アンカーに届く");
                    assert_eq!(nearest, anchor, "{what}");
                    assert!(
                        (arrival - marks[anchor] as f64).abs() <= 1e-9,
                        "{what}: arrival {arrival}, anchor at {}, uncorrected {before}",
                        marks[anchor]
                    );
                    // アンカーより後ろへ補正を持ち越さない
                    for pair in positions.windows(2).filter(|pair| pair[0].1 >= anchor) {
                        let (position, nearest) = pair[0];
                        let plain = interval(&marks, nearest) / ratios[nearest];
                        assert!(
                            (pair[1].0 - position - plain).abs() <= 1e-9,
                            "{what}: carried at {position}"
                        );
                    }
                    // アンカーの次のマークから後は、出力が入力と一致する (時間がかかるので、5 通りに 1 通りで確かめる)
                    if ramp_start % 1200 != 0 {
                        continue;
                    }
                    let out = shift(&signal, &marks, &ratios);
                    let settled = settled_from(&out, &signal, last);
                    assert!(
                        settled <= marks[anchor + 1],
                        "{what}: settled at {settled}, anchor at {}",
                        marks[anchor]
                    );
                }
                // 上限に近い差 (ほかは、周期の半分に近い差) を含む
                assert!(
                    largest_checked > limit.min(0.5) - 0.05,
                    "period {period}, {cents} cents: largest {largest_checked}"
                );
            }
        }
    }

    // ---- 下げるときの割り方と倍率 (f159) ----

    /// 200 Hz (周期 240) の音高 (セント)。
    fn cents_200() -> f64 {
        6900.0 + 1200.0 * (200.0_f64 / 440.0).log2()
    }

    /// 200 Hz の合成の母音。 マークの正解は `cycle_starts` (間隔は 240 で一定)。
    fn formant_200(len: usize) -> vox_testkit::FormantVoice {
        vox_testkit::formant_voice(48_000, len, |_| cents_200(), |_| 1.0)
    }

    /// 周期 240 ± 2% (±4 サンプル) で揺らした 160 個のマーク (乱数の種 11)。
    fn jittered_marks_2_percent() -> Vec<usize> {
        let noise = noise(11, 1.0, 159);
        let mut marks = vec![0_usize];
        for k in 1..160 {
            let step = 240 + (f64::from(noise[k - 1]) * 4.8).trunc() as i64;
            marks.push((marks[k - 1] as i64 + step) as usize);
        }
        marks
    }

    fn rms(samples: &[f32]) -> f64 {
        (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    /// サンプルのビット列 (リトルエンディアン) の FNV-1a 64。
    fn fnv1a(samples: &[f32]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for sample in samples {
            for byte in sample.to_bits().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        hash
    }

    /// 変更の前の計算: 倍率 1、窓の和で割り、和が `MIN_WINDOW_SUM` 以下なら元のサンプル。
    /// 上げた声の「変更の前との差」を測る補助。 `psola_shift` と同じ位相の合わせ直しの長さを使う。
    fn shift_before(signal: &[f32], marks: &[usize], ratios: &[f64]) -> Vec<f32> {
        let len = signal.len();
        let ratios = clean_ratios(ratios, marks.len());
        let mut accumulated = vec![0.0_f64; len];
        let mut window_sum = vec![0.0_f64; len];
        for (position, nearest) in synthesis_marks(marks, &ratios, len, DEFAULT_ALIGN_SPAN) {
            overlap_add(
                signal,
                marks,
                nearest,
                position.round() as usize,
                &mut accumulated,
                &mut window_sum,
                1.0,
            );
        }
        let mut out = signal.to_vec();
        for (index, slot) in out.iter_mut().enumerate() {
            if window_sum[index] > MIN_WINDOW_SUM {
                *slot = (accumulated[index] / window_sum[index]) as f32;
            }
        }
        out
    }

    /// 2 階差の絶対値の最大。
    fn largest_second_difference(samples: &[f32]) -> f32 {
        samples.windows(3).fold(0.0_f32, |largest, w| {
            largest.max((w[2] - 2.0 * w[1] + w[0]).abs())
        })
    }

    /// 1 サンプルの差の絶対値の最大。
    fn largest_step(samples: &[f32]) -> f64 {
        samples
            .windows(2)
            .map(|pair| f64::from((pair[1] - pair[0]).abs()))
            .fold(0.0_f64, f64::max)
    }

    /// `range` の中の、遅れ `lag` の正規化自己相関。
    fn autocorrelation(samples: &[f32], range: std::ops::Range<usize>, lag: usize) -> f64 {
        let (mut cross, mut left, mut right) = (0.0_f64, 0.0_f64, 0.0_f64);
        for t in range {
            let (a, b) = (f64::from(samples[t]), f64::from(samples[t + lag]));
            cross += a * b;
            left += a * a;
            right += b * b;
        }
        cross / (left * right).sqrt().max(1e-12)
    }

    /// `lags` の中の最大の正規化自己相関。
    fn best_autocorrelation(
        samples: &[f32],
        range: std::ops::Range<usize>,
        lags: std::ops::RangeInclusive<usize>,
    ) -> f64 {
        lags.map(|lag| autocorrelation(samples, range.clone(), lag))
            .fold(f64::MIN, f64::max)
    }

    /// 変更の前の出力 (main e48035f と同じ計算) の記録: (マークが揺れるか, 比, FNV-1a, RMS)。
    /// 声は `formant_200(38_400)`。 一様なマークは `cycle_starts`、揺れるマークは `jittered_marks_2_percent`。
    const RECORDED_BEFORE: [(bool, f64, u64, f64); 6] = [
        (
            false,
            1.0001,
            0x6630_c891_e3c7_f050,
            0.113_170_133_824_768_66,
        ),
        (false, 2.0, 0xdd44_0baf_3252_c08b, 0.100_476_528_825_437_08),
        (
            false,
            1.122_462_048_309_373,
            0x4255_4713_a407_7666,
            0.100_550_780_115_438_97,
        ),
        (
            true,
            1.0001,
            0x9238_aeb1_1a6d_734d,
            0.113_169_044_055_331_17,
        ),
        (true, 2.0, 0x833a_553c_bab3_756e, 0.100_102_236_454_048_04),
        (
            true,
            1.122_462_048_309_373,
            0x70d1_c42f_1281_179e,
            0.086_772_967_408_007_72,
        ),
    ];

    #[test]
    fn the_before_helper_reproduces_the_recorded_outputs() {
        let voice = formant_200(38_400);
        assert_eq!(fnv1a(&voice.samples), 0x7d1c_cf40_cd13_ba5b);
        assert!((rms(&voice.samples) - 0.113_171_456_773_087_54).abs() < 1e-12);
        let jittered = jittered_marks_2_percent();
        assert_eq!(jittered[..8], [0, 239, 477, 718, 958, 1195, 1435, 1672]);
        assert_eq!(jittered[159], 38_217);
        for (is_jittered, ratio, checksum, expected_rms) in RECORDED_BEFORE {
            let marks = if is_jittered {
                &jittered
            } else {
                &voice.cycle_starts
            };
            let out = shift_before(&voice.samples, marks, &vec![ratio; marks.len()]);
            assert_eq!(fnv1a(&out), checksum, "jitter {is_jittered}, ratio {ratio}");
            assert!(
                (rms(&out) - expected_rms).abs() < 1e-12,
                "jitter {is_jittered}, ratio {ratio}: {}",
                rms(&out)
            );
        }
    }

    #[test]
    fn upshift_differs_from_before_by_at_most_minus_50_db() {
        let voice = formant_200(38_400);
        let jittered = jittered_marks_2_percent();
        let original = rms(&voice.samples);
        for (is_jittered, ratio, _, _) in RECORDED_BEFORE {
            let marks = if is_jittered {
                &jittered
            } else {
                &voice.cycle_starts
            };
            let ratios = vec![ratio; marks.len()];
            let now = shift(&voice.samples, marks, &ratios);
            let before = shift_before(&voice.samples, marks, &ratios);
            let difference: Vec<f32> = now.iter().zip(&before).map(|(a, b)| a - b).collect();
            let decibels = 20.0 * (rms(&difference).max(1e-30) / original).log10();
            assert!(
                decibels <= -50.0,
                "jitter {is_jittered}, ratio {ratio}: {decibels} dB"
            );
        }
    }

    #[test]
    fn ratio_one_half_lowers_the_pitch_with_even_marks() {
        let voice = formant_200(38_400);
        let marks = &voice.cycle_starts;
        let out = shift(&voice.samples, marks, &vec![0.5; marks.len()]);
        // 出力が入力と違う: 切り出しの中心から 30 サンプルの所 (窓の和は 1 つの窓の値) は、元の声に倍率と窓の値を
        // 掛けた値になる (中心は母音の位相 0 で値が 0 に近いので、離れた所で見る)。 マークの間隔は 240 前後で、
        // 合成の位置は分析のマークの 2 倍おきに置かれる
        let gain = downshift_gain(0.5);
        let range = 4_800..30_000;
        let ratios = vec![0.5; marks.len()];
        let mut largest_difference = 0.0_f64;
        let mut checked = 0;
        for (position, nearest) in synthesis_marks(marks, &ratios, 38_400, DEFAULT_ALIGN_SPAN) {
            let placed = position.round() as usize;
            if !range.contains(&placed) {
                continue;
            }
            let (_, right) = window_widths(marks, nearest);
            let window = 0.5 + 0.5 * (PI * 30.0 / right as f64).cos();
            let expected = gain * window * f64::from(voice.samples[marks[nearest] + 30]);
            let index = placed + 30;
            assert!(
                (f64::from(out[index]) - expected).abs() <= 1e-5,
                "[{index}] {} != {expected}",
                out[index]
            );
            largest_difference = largest_difference
                .max((f64::from(out[index]) - f64::from(voice.samples[index])).abs());
            checked += 1;
        }
        assert!(checked > 40, "{checked}");
        assert!(largest_difference > 0.03, "{largest_difference}");
        // 目標の周期は 480、もとの周期は 240
        let at_target = autocorrelation(&out, range.clone(), 480);
        let at_original = autocorrelation(&out, range, 240);
        assert!(
            at_target - at_original >= 0.2,
            "target {at_target}, original {at_original}"
        );
    }

    #[test]
    fn a_ramp_from_minus_1100_to_minus_1200_never_returns_to_the_original_pitch_or_jumps() {
        let voice = formant_200(38_400);
        // 間隔が揺れるマークでは、比 0.5 付近で窓の和が 0 の隙間ができうる
        let marks = jittered_marks_2_percent();
        let count = marks.len();
        let ratios: Vec<f64> = (0..count)
            .map(|k| (-(1100.0 + 100.0 * k as f64 / (count - 1) as f64) / 1200.0).exp2())
            .collect();
        assert_eq!(ratios[count - 1], 0.5);
        let out = shift(&voice.samples, &marks, &ratios);
        // 4800 から 2400 サンプルごとの範囲で、目標の周期 (453〜480) の自己相関が、もとの周期 (240) より明らかに高い
        for start in (4_800..=30_000).step_by(2_400) {
            let range = start..start + 2_400;
            let at_target = best_autocorrelation(&out, range.clone(), 400..=520);
            let at_original = best_autocorrelation(&out, range, 200..=280);
            assert!(
                at_target - at_original >= 0.2,
                "[{start}] target {at_target}, original {at_original}"
            );
        }
        // 切り出しの隙間で値が跳ばない: 1 サンプルの差の最大が、倍率を掛けた元の声の 1.1 倍以下
        let normal = downshift_gain(0.5) * largest_step(&voice.samples);
        let largest = largest_step(&out);
        assert!(
            largest <= 1.1 * normal,
            "largest step {largest}, normal {normal}"
        );
    }

    #[test]
    fn ratios_below_one_half_match_one_half() {
        let voice = formant_200(38_400);
        let marks = jittered_marks_2_percent();
        let same = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits());
        let at_half = shift(&voice.samples, &marks, &vec![0.5; marks.len()]);
        assert!(at_half.iter().any(|x| x.abs() > 0.1));
        for below in [0.49, 0.3, 0.1] {
            let out = shift(&voice.samples, &marks, &vec![below; marks.len()]);
            assert!(same(&out, &at_half), "ratio {below}");
        }
        // 境界の内側は、0.5 と違う
        let inside = shift(&voice.samples, &marks, &vec![0.51; marks.len()]);
        assert!(!same(&inside, &at_half));
    }

    #[test]
    fn the_voice_before_the_first_mark_keeps_its_head_and_has_no_step() {
        // 周期 240 の正弦波。 最初のマーク 660 は山 (sin(2π × 660 / 240) = −1)。 最初の切り出しの窓は 420 から
        let signal = sine(48_000, 200.0, 0.3, 9_600);
        let marks: Vec<usize> = (0..30).map(|k| 660 + 240 * k).collect();
        let ratio = 0.5;
        let gain = downshift_gain(ratio);
        let out = shift(&signal, &marks, &vec![ratio; marks.len()]);
        // 窓が届かない所は、元のサンプルのまま
        assert_eq!(out[..=420], signal[..=420]);
        // 最初のマークの前の窓が届く所は、窓の和で割るので頭が欠けず、元の声に倍率を掛けたものになる
        for index in 421..=660 {
            let expected = gain * f64::from(signal[index]);
            assert!(
                (f64::from(out[index]) - expected).abs() <= 1e-5,
                "[{index}] {} != {expected}",
                out[index]
            );
        }
        // 最初のマークの位置に段差がない: 前後の 1 サンプルの差の最大が、倍率を掛けた元の声の 1.1 倍以下で、
        // 前後 30 サンプルの RMS の差が 0.5 dB 以下
        let normal = gain * largest_step(&signal[420..900]);
        assert!(largest_step(&out[640..=680]) <= 1.1 * normal);
        let step = 20.0 * (rms(&out[660..690]) / rms(&out[630..660])).log10();
        assert!(step.abs() <= 0.5, "{step} dB");
        // 2 階差の最大 (折れ) が、同じ出力の通常部 (マークから離れた、窓が下がる切り出しの列) の 1.1 倍以下。 マークの前後
        // 30 サンプルで測る。 比 0.5 の切り出しは窓の山の上でも窓の曲がりが 2 階差に約 12% 加わるので、通常部は
        // 「倍率を掛けた元の声」ではなく、同じ窓の形の出力そのもので取る (倍率を掛けた元の声では、段差がなくても 1.1 倍を超える)
        let normal_bend = f64::from(largest_second_difference(&out[1_500..4_500]));
        let bend = f64::from(largest_second_difference(&out[630..=690]));
        assert!(
            bend <= 1.1 * normal_bend,
            "second difference {bend}, normal {normal_bend}"
        );
    }

    #[test]
    fn stereo_channels_keep_their_ratio() {
        let voice = formant_200(38_400);
        let left = voice.samples;
        let right: Vec<f32> = left.iter().map(|x| 0.3 * x).collect();
        let marks = jittered_marks_2_percent();
        for ratio in [1.0, 0.8, 0.5, 1.5] {
            let ratios = vec![ratio; marks.len()];
            let out_left = shift(&left, &marks, &ratios);
            let out_right = shift(&right, &marks, &ratios);
            assert!(out_left.iter().any(|x| x.abs() > 0.1));
            for (index, (l, r)) in out_left.iter().zip(&out_right).enumerate() {
                assert!(
                    (0.3 * l - r).abs() <= 1e-6,
                    "ratio {ratio} [{index}]: {l} {r}"
                );
            }
        }
    }
}
