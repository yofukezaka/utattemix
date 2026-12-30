//! 音符の表現の分解: 中心音高 (安定した部分の中央値)、ドリフト、タグ、信頼度。
//!
//! ドリフトは音符を 3 つの区間に分けて求める。 先頭のしゃくりと末尾のフォールの区間 (安定した部分から外した
//! フレーム) は「F0 − 中心音高」そのもので、安定した区間は、端の傾きを延ばした直線で前後を埋めた 3 Hz の
//! 低域通過に、境目の近くで前後の区間の値からのつなぎを足したもの。
//!
//! 音符の中に有声でないフレーム (隙間) があるときは、直線で埋めた列で区間・ドリフト・タグを求め (詰めてつなぐと
//! 揺れの周期がくずれるため)、中心音高と信頼度には有声のフレームだけを使う。
//!
//! 解釈 (閾値の境界の扱い) は `docs/thoughts/2026-12-12-f028-expression-tag-interpretation.md` に記録している。

use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::ops::Range;

use vox_model::{Cents, ExpressionTag};

use crate::stats::{frames_within, median};

/// 安定した部分から外す先頭の窓 (ms)。 この中の連続した、中心の候補 − 20 セント未満のフレームを外す。
const LEAD_WINDOW_MS: u64 = 250;
/// 安定した部分から外す末尾の窓 (ms)。 この中の連続した、中心の候補 − 50 セント未満のフレームを外す。
const TAIL_WINDOW_MS: u64 = 300;
/// 先頭の窓で外すフレームの F0 の、中心の候補との差 (セント)。
const LEAD_TRIM_CENTS: f64 = 20.0;
/// 末尾の窓で外すフレームの F0 の、中心の候補との差 (セント)。
const TAIL_TRIM_CENTS: f64 = 50.0;

/// ドリフトの低域通過の遮断周波数 (Hz)。
const DRIFT_CUTOFF_HZ: f64 = 3.0;
/// 低域通過の前後を直線で埋める長さ (ms。 200 フレーム/s で 60 フレーム)。
const EDGE_PAD_MS: u64 = 300;
/// 端の直線の短い当てはめ (一様重み) の長さ (ms。 200 フレーム/s で 36 フレーム)。
const EDGE_FIT_SHORT_MS: u64 = 180;
/// 端の直線の長い当てはめ (Hann 重み) の長さ (ms。 200 フレーム/s で 108 フレーム)。
const EDGE_FIT_LONG_MS: u64 = 540;
/// 短い当てはめの残差の二乗平均平方根 (セント) がこれ以下なら、短い当てはめだけを使う。
const EDGE_FIT_RESIDUAL_LOW_CENTS: f64 = 3.0;
/// 短い当てはめの残差の二乗平均平方根 (セント) がこれ以上なら、長い当てはめだけを使う。
const EDGE_FIT_RESIDUAL_HIGH_CENTS: f64 = 6.0;
/// 端の直線の当てはめに必要な最少のフレーム数。 これ未満なら、傾き 0・窓の平均とする。
const EDGE_FIT_MIN_FRAMES: usize = 4;
/// 区間の境目から、安定した区間のドリフトを前後の区間の値からつなぐ範囲 (ms)。
const BLEND_MS: u64 = 180;

/// ビブラートの半周期の振れ幅の下限 (セント。 山と谷の差)。
const VIBRATO_MIN_SWING_CENTS: f64 = 30.0;
/// ビブラートとみなす有効な半周期が続く数 (3 周期 = 極値 6 つ = 半周期 5 つ)。
const VIBRATO_MIN_HALF_SWINGS: usize = 5;

/// しゃくり: 最初のフレームの F0 の、中心音高との差 (セント。 これ以上低い)。
const SCOOP_START_BELOW_CENTS: f64 = 50.0;
/// しゃくり・フォール: 中心音高に戻ったとみなす差 (セント。 これ以内)。
const NEAR_CENTER_CENTS: f64 = 20.0;
/// フォール: 最後のフレームの F0 の、中心音高との差 (セント。 これ以上低い)。
const FALL_END_BELOW_CENTS: f64 = 100.0;

/// 1 つの音符の分解の結果。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Decomposition {
    /// 中心音高 (セント)。
    pub center: f64,
    /// 信頼度 (0.0 以上 1.0 以下)。
    pub confidence: f64,
    /// 表現のタグ。
    pub tags: BTreeSet<ExpressionTag>,
    /// 音符のフレームごとのドリフト (セント。 `f0` と同じ長さ)。 有声でないフレームの値は意味を持たない
    /// (呼ぶ側が捨てる)。
    pub drift: Vec<f64>,
}

/// 音符のフレームごとの F0 (セント。 有声でないフレームは `None`) と有声確率から、中心音高・ドリフト・タグ・
/// 信頼度を求める。
///
/// 中心音高は `note_center`、信頼度は有声のフレームの有声確率の平均。 以下の「F0」は、有声でないフレームを
/// `fill_gaps` で埋めた列。
///
/// ドリフトは「F0 − 中心音高」を区間ごとに求めた値 (`drift_by_parts`。 外した部分は「F0 − 中心音高」、安定した
/// 部分は 3 Hz の低域通過とつなぎ)、モジュレーションは「F0 − 中心音高 − ドリフト」で、タグは中心音高と
/// モジュレーションから決める。 `hop` は音源のサンプルレート `sample_rate` で数えたフレームの間隔。
///
/// 前提: `f0` は有声のフレームを 1 つ以上持ち、その値は有限。 `voiced_probability` は 0.0 以上 1.0 以下で `f0` と
/// 同じ長さ、`hop` は 1 以上、`sample_rate` は 0 でない。
pub(crate) fn decompose(
    f0: &[Option<Cents>],
    voiced_probability: &[f32],
    hop: usize,
    sample_rate: u32,
) -> Decomposition {
    let StableCenter {
        filled,
        range,
        center,
    } = stable_center(f0, hop, sample_rate);
    let frame_rate = f64::from(sample_rate) / hop as f64;
    let swing: Vec<f64> = filled.iter().map(|cents| cents - center).collect();
    let drift = drift_by_parts(
        &swing,
        range,
        frame_rate,
        frames_within(BLEND_MS, hop, sample_rate),
    );
    let modulation: Vec<f64> = swing
        .iter()
        .zip(&drift)
        .map(|(swing, drift)| swing - drift)
        .collect();

    let mut tags = BTreeSet::new();
    if has_vibrato(&modulation, frame_rate) {
        tags.insert(ExpressionTag::Vibrato);
    }
    if has_scoop(
        &filled,
        center,
        frames_within(LEAD_WINDOW_MS, hop, sample_rate),
    ) {
        tags.insert(ExpressionTag::Scoop);
    }
    if has_fall(
        &filled,
        center,
        frames_within(TAIL_WINDOW_MS, hop, sample_rate),
    ) {
        tags.insert(ExpressionTag::Fall);
    }
    let probabilities: Vec<f32> = f0
        .iter()
        .zip(voiced_probability)
        .filter(|(value, _)| value.is_some())
        .map(|(_, probability)| *probability)
        .collect();
    Decomposition {
        center,
        confidence: mean_probability(&probabilities).clamp(0.0, 1.0),
        tags,
        drift,
    }
}

/// 音符の中心音高: 安定した部分 (先頭のしゃくりと末尾のフォールの部分を外した残り) の、有声のフレームの F0 の
/// 中央値。
///
/// 前提は `decompose` と同じ。 有声のフレームがなければ 0.0。
pub(crate) fn note_center(f0: &[Option<Cents>], hop: usize, sample_rate: u32) -> f64 {
    stable_center(f0, hop, sample_rate).center
}

/// `stable_center` の結果。
struct StableCenter {
    /// `fill_gaps` で隙間を埋めた列。
    filled: Vec<f64>,
    /// `filled` の安定した部分の範囲。
    range: Range<usize>,
    /// 中心音高 (`note_center`)。
    center: f64,
}

/// 隙間を埋めた列と安定した部分の範囲を求め、中心音高と一緒に返す。
fn stable_center(f0: &[Option<Cents>], hop: usize, sample_rate: u32) -> StableCenter {
    let filled = fill_gaps(f0);
    let range = stable_range(&filled, hop, sample_rate);
    let voiced = |frames: &[Option<Cents>]| -> Vec<f64> {
        frames.iter().flatten().map(|cents| cents.0).collect()
    };
    let stable = voiced(&f0[range.clone()]);
    // 安定した部分に有声のフレームは必ずある (外すのは中央値より低いフレームだけ) が、なければ音符全体の
    // 中央値にする。
    let center = if stable.is_empty() {
        median(&voiced(f0))
    } else {
        median(&stable)
    };
    StableCenter {
        filled,
        range,
        center,
    }
}

/// 有声でないフレーム (`None`) を、前後の有声の値を直線で結んで埋めた F0 の列 (端は近い方の値)。
///
/// 有声のフレームの値はそのまま。 有声のフレームがなければ、すべて 0.0。
fn fill_gaps(f0: &[Option<Cents>]) -> Vec<f64> {
    let mut filled = Vec::with_capacity(f0.len());
    let mut previous: Option<(usize, f64)> = None;
    for (index, value) in f0.iter().enumerate() {
        let Some(Cents(here)) = *value else {
            continue;
        };
        match previous {
            None => filled.resize(index, here),
            Some((at, before)) => {
                let step = (here - before) / (index - at) as f64;
                filled.extend((1..index - at).map(|i| before + step * i as f64));
            }
        }
        filled.push(here);
        previous = Some((index, here));
    }
    filled.resize(f0.len(), previous.map_or(0.0, |(_, last)| last));
    filled
}

/// 安定した部分のフレームの範囲。
///
/// c0 = F0 の中央値。 先頭から、最初の 250 ms 以内 (フレーム 0 から `frames_within` まで) で連続する F0 < c0 − 20 の
/// フレームを外し、末尾から、最後の 300 ms 以内で連続する F0 < c0 − 50 のフレームを外す (最初に条件を満たさない
/// フレームで止める。 窓の中の離れたフレームは外さない)。
fn stable_range(f0: &[f64], hop: usize, sample_rate: u32) -> Range<usize> {
    if f0.is_empty() {
        return 0..0;
    }
    let c0 = median(f0);
    let lead_limit = frames_within(LEAD_WINDOW_MS, hop, sample_rate);
    let tail_limit = frames_within(TAIL_WINDOW_MS, hop, sample_rate);
    let start = f0
        .iter()
        .take(lead_limit.saturating_add(1))
        .take_while(|cents| **cents < c0 - LEAD_TRIM_CENTS)
        .count();
    // 先頭と末尾で同じフレームを数えない (中央値より低いフレームは半数以下なので、全体は外れない)。
    let end = f0.len()
        - f0[start..]
            .iter()
            .rev()
            .take(tail_limit.saturating_add(1))
            .take_while(|cents| **cents < c0 - TAIL_TRIM_CENTS)
            .count();
    start..end
}

/// 2 次のセクション (直接形 II 転置)。 係数は a0 で割ってある。
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    /// 遮断 `cutoff_hz`、Q = `q` の 2 次の低域通過を、サンプルレート `rate_hz` に双一次変換 (遮断周波数のひずみ補正つき) で作る。
    fn lowpass(cutoff_hz: f64, rate_hz: f64, q: f64) -> Biquad {
        let w0 = 2.0 * PI * cutoff_hz / rate_hz;
        let alpha = w0.sin() / (2.0 * q);
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha;
        Biquad {
            b0: (1.0 - cos_w0) / 2.0 / a0,
            b1: (1.0 - cos_w0) / a0,
            b2: (1.0 - cos_w0) / 2.0 / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// 入力の最初の値が前から続いていたとみなして (定常状態から) 全体にかける。
    fn run(&self, input: &[f64]) -> Vec<f64> {
        let Some(first) = input.first() else {
            return Vec::new();
        };
        // 直流のゲインが 1 なので、一定の入力 u の定常状態は y = u、z1 = (1 − b0) u、z2 = (b2 − a2) u。
        let mut z1 = (1.0 - self.b0) * first;
        let mut z2 = (self.b2 - self.a2) * first;
        input
            .iter()
            .map(|x| {
                let y = self.b0 * x + z1;
                z1 = self.b1 * x - self.a1 * y + z2;
                z2 = self.b2 * x - self.a2 * y;
                y
            })
            .collect()
    }
}

/// 端の直線の当てはめの窓の長さと、埋める長さ (フレーム数)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EdgeFrames {
    /// 短い当てはめの窓。
    short: usize,
    /// 長い当てはめの窓。
    long: usize,
    /// 低域通過の前後を埋める長さ。
    pad: usize,
}

impl EdgeFrames {
    /// フレームのレート `frame_rate` (Hz) で、`EDGE_FIT_SHORT_MS`・`EDGE_FIT_LONG_MS`・`EDGE_PAD_MS` を
    /// フレーム数にする (ms × レート / 1000 の切り捨て)。 数学的に整数になるときに、浮動小数点の誤差で 1 少なく
    /// ならないよう、切り捨ての前に 1e-9 を足す (整数で数える `frames_within` と同じ値になる。 割り算の商が整数でない
    /// ときの端数は、ホップが 1 万フレーム未満なら 1e-8 より大きいので、足した分で次の整数にはならない)。
    /// 窓は 1 フレーム以上。 200 フレーム/s で 36・108・60、100 フレーム/s で 18・54・30。
    fn at_rate(frame_rate: f64) -> EdgeFrames {
        let frames =
            |milliseconds: u64| (milliseconds as f64 * frame_rate / 1000.0 + 1e-9).floor() as usize;
        EdgeFrames {
            short: frames(EDGE_FIT_SHORT_MS).max(1),
            long: frames(EDGE_FIT_LONG_MS).max(1),
            pad: frames(EDGE_PAD_MS),
        }
    }
}

/// 4 次 Butterworth の低域通過 (遮断 3 Hz。 レートは解析のフレームのレート `frame_rate`) を前向きと後ろ向きに
/// かける (位相ずれなし)。 端は、端の傾きを延ばした直線 (`edge_line`) で 300 ms (200 フレーム/s で 60 フレーム)
/// を足してからかけ、足した分を捨てる。
///
/// 4 次は Q = 1 / (2 cos(π/8)) と Q = 1 / (2 cos(3π/8)) の 2 次の 2 つ。 前後でかけた後の振幅の比は
/// 1 / (1 + (f / 3)^8) (双一次変換のひずみ補正で、遮断の 3 Hz はどのレートでも 0.5)。
/// フレームのレートが遮断周波数の 2 倍以下なら、遮断より上の成分がないので、そのまま返す。
fn zero_phase_lowpass(values: &[f64], frame_rate: f64) -> Vec<f64> {
    if values.is_empty() {
        return Vec::new();
    }
    if frame_rate <= 2.0 * DRIFT_CUTOFF_HZ {
        return values.to_vec();
    }
    let sections = [
        Biquad::lowpass(DRIFT_CUTOFF_HZ, frame_rate, 1.0 / (2.0 * (PI / 8.0).cos())),
        Biquad::lowpass(
            DRIFT_CUTOFF_HZ,
            frame_rate,
            1.0 / (2.0 * (3.0 * PI / 8.0).cos()),
        ),
    ];
    let edge_frames = EdgeFrames::at_rate(frame_rate);
    let pad = edge_frames.pad;
    let start = edge_line(values, true, edge_frames);
    let end = edge_line(values, false, edge_frames);
    let mut extended = Vec::with_capacity(values.len() + 2 * pad);
    extended.extend(
        (1..=pad)
            .rev()
            .map(|i| start.value - start.slope * i as f64),
    );
    extended.extend_from_slice(values);
    extended.extend((1..=pad).map(|i| end.value - end.slope * i as f64));

    let pass = |input: Vec<f64>| {
        sections
            .iter()
            .fold(input, |signal, section| section.run(&signal))
    };
    let mut forward = pass(extended);
    forward.reverse();
    let mut backward = pass(forward);
    backward.reverse();
    backward[pad..pad + values.len()].to_vec()
}

/// 区間の端から延ばす直線。 端のフレームを x = 0、内側へ 1 フレーム進むごとに x を 1 増やしたときの、
/// 当てはめた直線 y = `value` + `slope` · x。 外側へ i フレーム延ばした値は `value` − `slope` · i。
#[derive(Debug, Clone, Copy, PartialEq)]
struct EdgeLine {
    /// 端 (x = 0) での値 (端のフレームの値ではなく、当てはめた直線の値)。
    value: f64,
    /// 内側へ進むときの 1 フレームあたりの傾き。
    slope: f64,
}

/// 区間 `values` の端 (`from_start` が真なら先頭、偽なら末尾。 末尾は内側へ向きを反転して数える) から延ばす直線。
///
/// 端から内側の短い窓 (一様重み、`edge_frames.short`) と長い窓 (Hann 重み、`edge_frames.long`) の、
/// 2 本の重み付き最小二乗の直線を作り、短い当てはめの残差の二乗平均平方根 r から
/// λ = clamp((6 − r) / (6 − 3), 0, 1) を求めて λ · 短 + (1 − λ) · 長 とする。 山・谷・中心を横切る位相によらず
/// ビブラートの端の傾きを小さくしつつ (短い当てはめは残差が大きいので長い当てはめに寄る)、1 Hz のような
/// ゆっくりした揺れの傾きを追う (残差が小さいので短い当てはめに寄る)。 窓の長さは区間の長さまで。
/// 窓が 4 フレーム未満なら傾き 0・窓の平均、1 フレームなら傾き 0・そのフレームの値。
fn edge_line(values: &[f64], from_start: bool, edge_frames: EdgeFrames) -> EdgeLine {
    let inward: Vec<f64> = if from_start {
        values.to_vec()
    } else {
        values.iter().rev().copied().collect()
    };
    let short_window = &inward[..edge_frames.short.min(inward.len())];
    let long_window = &inward[..edge_frames.long.min(inward.len())];
    let short = fit_line(short_window, false);
    let long = fit_line(long_window, true);
    let residual = residual_rms(short_window, short);
    let short_weight = ((EDGE_FIT_RESIDUAL_HIGH_CENTS - residual)
        / (EDGE_FIT_RESIDUAL_HIGH_CENTS - EDGE_FIT_RESIDUAL_LOW_CENTS))
        .clamp(0.0, 1.0);
    EdgeLine {
        value: short_weight * short.value + (1.0 - short_weight) * long.value,
        slope: short_weight * short.slope + (1.0 - short_weight) * long.slope,
    }
}

/// `window` (先頭が x = 0) への重み付き最小二乗の直線。 重みは、`hann` なら sin²(π (x + 0.5) / 窓の長さ)、
/// そうでなければ一様。 窓が `EDGE_FIT_MIN_FRAMES` 未満なら、傾き 0・窓の平均 (空なら 0)。
fn fit_line(window: &[f64], hann: bool) -> EdgeLine {
    let len = window.len();
    if len < EDGE_FIT_MIN_FRAMES {
        let mean = if len == 0 {
            0.0
        } else {
            window.iter().sum::<f64>() / len as f64
        };
        return EdgeLine {
            value: mean,
            slope: 0.0,
        };
    }
    let weights: Vec<f64> = (0..len)
        .map(|x| {
            if hann {
                (PI * (x as f64 + 0.5) / len as f64).sin().powi(2)
            } else {
                1.0
            }
        })
        .collect();
    let total: f64 = weights.iter().sum();
    let mean_x = weights
        .iter()
        .enumerate()
        .map(|(x, weight)| weight * x as f64)
        .sum::<f64>()
        / total;
    let mean_y = weights
        .iter()
        .zip(window)
        .map(|(weight, y)| weight * y)
        .sum::<f64>()
        / total;
    let mut covariance = 0.0;
    let mut variance = 0.0;
    for (x, (weight, y)) in weights.iter().zip(window).enumerate() {
        let dx = x as f64 - mean_x;
        covariance += weight * dx * (y - mean_y);
        variance += weight * dx * dx;
    }
    let slope = if variance > 0.0 {
        covariance / variance
    } else {
        0.0
    };
    EdgeLine {
        value: mean_y - slope * mean_x,
        slope,
    }
}

/// `window` (先頭が x = 0) と直線 `line` の差の二乗平均平方根。 窓が `EDGE_FIT_MIN_FRAMES` 未満なら 0。
fn residual_rms(window: &[f64], line: EdgeLine) -> f64 {
    if window.len() < EDGE_FIT_MIN_FRAMES {
        return 0.0;
    }
    let sum: f64 = window
        .iter()
        .enumerate()
        .map(|(x, y)| (y - (line.value + line.slope * x as f64)).powi(2))
        .sum();
    (sum / window.len() as f64).sqrt()
}

/// 安定した区間の低域通過の値 `lowpassed` の、境目に近いフレームを、前後の区間の値からつなぐ。
///
/// `lead` はしゃくりの区間の最後のフレームの swing、`tail` はフォールの区間の最初のフレームの swing (その
/// 区間がなければ `None`)。 境目に接するフレームを 0 とした番号 j の重みは w(j) = 1 − j / B (j ≥ B なら 0)、
/// drift[j] = lp[j] + w_lead(j) · (lead − lp[0]) + w_tail(j) · (tail − lp[n − 1])。 境目に接するフレームでは
/// ドリフトが隣の区間の swing と等しくなり、B フレームかけて低域通過の値へ戻る。 各側の B は
/// min(`blend_frames`, ceil(n / 2)) に制限し、2 つの重みの和が 1 を超えるフレームでは、両方を和で割る。
fn blend_edges(lowpassed: &mut [f64], lead: Option<f64>, tail: Option<f64>, blend_frames: usize) {
    let len = lowpassed.len();
    if len == 0 {
        return;
    }
    let blend = blend_frames.min(len.div_ceil(2));
    let ramp = |distance: usize| {
        if distance >= blend {
            0.0
        } else {
            1.0 - distance as f64 / blend as f64
        }
    };
    let lead_offset = lead.map(|swing| swing - lowpassed[0]);
    let tail_offset = tail.map(|swing| swing - lowpassed[len - 1]);
    for (index, value) in lowpassed.iter_mut().enumerate() {
        let mut lead_weight = if lead_offset.is_some() {
            ramp(index)
        } else {
            0.0
        };
        let mut tail_weight = if tail_offset.is_some() {
            ramp(len - 1 - index)
        } else {
            0.0
        };
        let sum = lead_weight + tail_weight;
        if sum > 1.0 {
            lead_weight /= sum;
            tail_weight /= sum;
        }
        *value +=
            lead_weight * lead_offset.unwrap_or(0.0) + tail_weight * tail_offset.unwrap_or(0.0);
    }
}

/// 音符のフレームごとの swing (F0 − 中心音高) から、区間ごとにドリフトを求める。
///
/// `range` は安定した区間 (空なら音符全体)。 その前 (しゃくり) と後 (フォール) の区間のドリフトは swing
/// そのもの。 安定した区間は、`zero_phase_lowpass` に `blend_edges` でつなぎを足したもの (`blend_frames` は
/// つなぎの範囲のフレーム数)。
fn drift_by_parts(
    swing: &[f64],
    range: Range<usize>,
    frame_rate: f64,
    blend_frames: usize,
) -> Vec<f64> {
    let range = if range.is_empty() {
        0..swing.len()
    } else {
        range
    };
    let mut drift = swing.to_vec();
    let mut stable = zero_phase_lowpass(&swing[range.clone()], frame_rate);
    let lead = (range.start > 0).then(|| swing[range.start - 1]);
    let tail = (range.end < swing.len()).then(|| swing[range.end]);
    blend_edges(&mut stable, lead, tail, blend_frames);
    drift[range].copy_from_slice(&stable);
    drift
}

/// 保存した `f32` の有声確率の平均 (逐次の和。 `f64` で足す)。 空なら 0.0。
fn mean_probability(voiced_probability: &[f32]) -> f64 {
    if voiced_probability.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for probability in voiced_probability {
        sum += f64::from(*probability);
    }
    sum / voiced_probability.len() as f64
}

/// モジュレーションの極値。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Extremum {
    /// 位置 (フレームの番号。 放物線の当てはめでフレーム未満まで求める)。
    position: f64,
    /// そのフレームの値。
    value: f64,
    /// 山なら真。
    is_peak: bool,
}

/// モジュレーションの極値 (山と谷が交互)。
///
/// 音符の最初と最後のフレームを除き、m[k] > m[k−1] かつ m[k] ≥ m[k+1] なら山、m[k] < m[k−1] かつ m[k] ≤ m[k+1] なら谷。
/// 山が続けば大きい方 (同じなら先)、谷が続けば小さい方 (同じなら先) を残す。
fn extrema(modulation: &[f64]) -> Vec<Extremum> {
    let mut found: Vec<Extremum> = Vec::new();
    for k in 1..modulation.len().saturating_sub(1) {
        let (before, here, after) = (modulation[k - 1], modulation[k], modulation[k + 1]);
        let is_peak = here > before && here >= after;
        let is_trough = here < before && here <= after;
        if !is_peak && !is_trough {
            continue;
        }
        let candidate = Extremum {
            position: k as f64 + parabola_offset(before, here, after),
            value: here,
            is_peak,
        };
        match found.last_mut() {
            Some(previous) if previous.is_peak == is_peak => {
                let better = if is_peak {
                    candidate.value > previous.value
                } else {
                    candidate.value < previous.value
                };
                if better {
                    *previous = candidate;
                }
            }
            _ => found.push(candidate),
        }
    }
    found
}

/// 3 点 (前・中央・後) に放物線を当てはめたときの頂点の、中央からのずれ (フレーム。 −0.5 以上 0.5 以下)。
fn parabola_offset(before: f64, here: f64, after: f64) -> f64 {
    let denominator = before - 2.0 * here + after;
    if denominator == 0.0 {
        return 0.0;
    }
    (0.5 * (before - after) / denominator).clamp(-0.5, 0.5)
}

/// ビブラートか。 隣り合う極値の組を半周期とし、振れ幅が 30 セント以上、長さが 1/16 s − hop/2 以上
/// 1/8 s + hop/2 以下 (フレームでは `frame_rate` / 16 − 0.5 以上 `frame_rate` / 8 + 0.5 以下) の有効な半周期が、
/// 5 つ以上続いたら真。
fn has_vibrato(modulation: &[f64], frame_rate: f64) -> bool {
    let shortest = frame_rate / 16.0 - 0.5;
    let longest = frame_rate / 8.0 + 0.5;
    let mut run = 0;
    for pair in extrema(modulation).windows(2) {
        let length = pair[1].position - pair[0].position;
        let valid = (pair[1].value - pair[0].value).abs() >= VIBRATO_MIN_SWING_CENTS
            && (shortest..=longest).contains(&length);
        run = if valid { run + 1 } else { 0 };
        if run >= VIBRATO_MIN_HALF_SWINGS {
            return true;
        }
    }
    false
}

/// しゃくりか。 最初のフレームの F0 ≤ 中心音高 − 50、かつ F0 ≥ 中心音高 − 20 になる最初のフレームが、最初の
/// フレームから `window_frames` フレーム以内。
fn has_scoop(f0: &[f64], center: f64, window_frames: usize) -> bool {
    let Some(first) = f0.first() else {
        return false;
    };
    if *first > center - SCOOP_START_BELOW_CENTS {
        return false;
    }
    f0.iter()
        .take(window_frames.saturating_add(1))
        .any(|cents| *cents >= center - NEAR_CENTER_CENTS)
}

/// フォールか。 最後のフレームの F0 ≤ 中心音高 − 100、かつ F0 ≥ 中心音高 − 20 である最後のフレームが、最後の
/// フレームから `window_frames` フレーム以内。
fn has_fall(f0: &[f64], center: f64, window_frames: usize) -> bool {
    let Some(last) = f0.last() else {
        return false;
    };
    if *last > center - FALL_END_BELOW_CENTS {
        return false;
    }
    f0.iter()
        .rev()
        .take(window_frames.saturating_add(1))
        .any(|cents| *cents >= center - NEAR_CENTER_CENTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const HOP: usize = 240;
    const SAMPLE_RATE: u32 = 48000;
    /// 解析のフレームのレート (Hz)。
    const FRAME_RATE: f64 = 200.0;

    /// すべて有声の F0 の列。
    fn voiced(values: &[f64]) -> Vec<Option<Cents>> {
        values.iter().map(|value| Some(Cents(*value))).collect()
    }

    fn range_of(f0: &[f64]) -> (usize, usize) {
        let range = stable_range(f0, HOP, SAMPLE_RATE);
        (range.start, range.end)
    }

    #[test]
    fn stable_range_of_a_flat_note_is_everything() {
        assert_eq!(range_of(&[7000.0; 100]), (0, 100));
        assert_eq!(range_of(&[7000.0]), (0, 1));
        assert_eq!(range_of(&[7000.0, 6000.0]), (0, 1));
    }

    #[test]
    fn stable_range_drops_the_leading_run_below_center_minus_20() {
        // 6900 が 50 フレーム、7000 が 50 フレーム: c0 = 6950、6900 < 6930。
        let mut f0 = vec![6900.0; 50];
        f0.extend([7000.0; 50]);
        assert_eq!(range_of(&f0), (50, 100));
    }

    #[test]
    fn stable_range_start_window_is_250_ms_inclusive() {
        // 6000 が 60 フレーム、7000 が 60 フレーム: c0 = 6500。 フレーム 0 から 50 (250 ms) までの 51 個を除く。
        let mut f0 = vec![6000.0; 60];
        f0.extend([7000.0; 60]);
        assert_eq!(range_of(&f0), (51, 120));
    }

    #[test]
    fn stable_range_end_window_is_300_ms_inclusive() {
        // 7000 が 70 フレーム、6000 が 70 フレーム: c0 = 6500。 末尾から 60 (300 ms) までの 61 個を除く。
        let mut f0 = vec![7000.0; 70];
        f0.extend([6000.0; 70]);
        assert_eq!(range_of(&f0), (0, 79));
    }

    #[test]
    fn stable_range_stops_at_the_first_frame_that_does_not_qualify() {
        // 6900 が 5 個、7000、6900 が 5 個、7000 が 40 個: c0 = 7000。 先頭の連続した 5 個だけを除く。
        let mut f0 = vec![6900.0; 5];
        f0.push(7000.0);
        f0.extend([6900.0; 5]);
        f0.extend([7000.0; 40]);
        assert_eq!(range_of(&f0), (5, 51));
        // 末尾も同じ: 7000 が 40 個、6900 が 5 個の前に 7000 が 1 個。
        let mut f0 = vec![7000.0; 40];
        f0.extend([6000.0; 5]);
        f0.push(7000.0);
        f0.extend([6000.0; 5]);
        assert_eq!(range_of(&f0), (0, 46));
    }

    #[test]
    fn stable_range_thresholds_are_strict() {
        // 先頭: c0 − 20 ちょうどは除かない、それより小さければ除く。
        let mut f0 = vec![6980.0; 5];
        f0.extend([7000.0; 45]);
        assert_eq!(range_of(&f0), (0, 50));
        let mut f0 = vec![6979.5; 5];
        f0.extend([7000.0; 45]);
        assert_eq!(range_of(&f0), (5, 50));
        // 末尾: c0 − 50 ちょうどは除かない、それより小さければ除く。
        let mut f0 = vec![7000.0; 45];
        f0.extend([6950.0; 5]);
        assert_eq!(range_of(&f0), (0, 50));
        let mut f0 = vec![7000.0; 45];
        f0.extend([6949.5; 5]);
        assert_eq!(range_of(&f0), (0, 45));
        // 末尾の閾値は先頭より深い: c0 − 30 の末尾は除かない。
        let mut f0 = vec![7000.0; 45];
        f0.extend([6970.0; 5]);
        assert_eq!(range_of(&f0), (0, 50));
    }

    /// 値の列から、周波数 `hz`・振れ幅 `swing` (山と谷の差) の正弦で `from` 以上 `until` 以下のフレームを揺らす。
    fn sine_frames(len: usize, hz: f64, swing: f64, from: usize, until: usize) -> Vec<f64> {
        (0..len)
            .map(|k| {
                if (from..=until).contains(&k) {
                    swing / 2.0 * (2.0 * PI * hz * (k - from) as f64 / FRAME_RATE).sin()
                } else {
                    0.0
                }
            })
            .collect()
    }

    /// 周波数 `hz` の正弦に低域通過をかけた結果と、`gain` 倍した入力の差の最大 (中ほどの 400 フレーム)。
    fn lowpass_error(hz: f64, frame_rate: f64, gain: f64) -> f64 {
        let input: Vec<f64> = (0..1200)
            .map(|k| (2.0 * PI * hz * k as f64 / frame_rate).sin())
            .collect();
        let output = zero_phase_lowpass(&input, frame_rate);
        assert_eq!(output.len(), input.len());
        (400..800)
            .map(|k| (output[k] - gain * input[k]).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn lowpass_has_the_butterworth_response_with_no_phase_shift() {
        // 前後でかけた後の振幅の比は 1 / (1 + (f / 3)^8): 1 Hz で 0.99985、3 Hz で 0.5、4 Hz で 0.0910、
        // 5.5 Hz で 0.00780、8 Hz で 0.00039。 双一次変換のひずみの分だけ許す。
        assert!(lowpass_error(1.0, 200.0, 0.99985) < 5e-4);
        assert!(lowpass_error(3.0, 200.0, 0.5) < 1e-6);
        assert!(lowpass_error(4.0, 200.0, 0.0910) < 2e-3);
        assert!(lowpass_error(5.5, 200.0, 0.00780) < 5e-4);
        assert!(lowpass_error(8.0, 200.0, 0.00039) < 5e-4);
    }

    #[test]
    fn lowpass_cutoff_follows_the_actual_frame_rate() {
        // フレームのレートが 100 Hz でも 200.45 Hz (44100 / 220) でも、3 Hz で 0.5。
        assert!(lowpass_error(3.0, 100.0, 0.5) < 1e-6);
        assert!(lowpass_error(3.0, 44100.0 / 220.0, 0.5) < 1e-6);
        // レートが 100 Hz なら 4 Hz は 200 Hz のときと近い値 (遮断が 3 Hz のまま)。
        assert!(lowpass_error(4.0, 100.0, 0.0910) < 1e-2);
    }

    #[test]
    fn lowpass_keeps_a_constant_and_short_inputs() {
        for len in [1, 2, 3, 5, 13, 14, 50] {
            let output = zero_phase_lowpass(&vec![123.5; len], FRAME_RATE);
            assert_eq!(output.len(), len);
            for (index, value) in output.iter().enumerate() {
                assert!(
                    (value - 123.5).abs() < 1e-9,
                    "長さ {len}、{index} 番目: {value}"
                );
            }
        }
        assert!(zero_phase_lowpass(&[], FRAME_RATE).is_empty());
    }

    #[test]
    fn lowpass_follows_a_slow_sway_with_no_phase_shift_and_a_bounded_edge_error() {
        // 1 Hz・振れ幅 100 (1 周期の 201 フレーム)。 端から 0.2 s (40 フレーム) を除く内側は 0.6 セント未満
        // (測った値 0.299)、端 (最後のフレームが最大) も 5.5 セント未満 (測った値 2.607)。 端は、奇の折り返しを
        // やめて、端の傾きを延ばした直線 (短い当てはめと長い当てはめを混ぜる) で埋めるので、奇の折り返しのとき
        // (内側 0.19、端 0.99) より大きい。
        let input = sine_frames(201, 1.0, 100.0, 0, 200);
        let output = zero_phase_lowpass(&input, FRAME_RATE);
        for k in 0..201 {
            let error = (output[k] - input[k]).abs();
            let limit = if (40..=160).contains(&k) { 0.6 } else { 5.5 };
            assert!(error < limit, "フレーム {k}: {} と {}", output[k], input[k]);
        }
    }

    #[test]
    fn mean_probability_is_the_sequential_mean_of_the_stored_values() {
        let expected = (0.5 + f64::from(0.7_f32) + f64::from(0.9_f32)) / 3.0;
        assert_eq!(mean_probability(&[0.5, 0.7, 0.9]), expected);
        assert_eq!(mean_probability(&[1.0]), 1.0);
        assert_eq!(mean_probability(&[]), 0.0);
    }

    #[test]
    fn extrema_are_interior_strict_on_the_left_and_inclusive_on_the_right() {
        let found = extrema(&[0.0, 1.0, 0.0, -1.0, 0.0]);
        assert_eq!(
            found
                .iter()
                .map(|e| (e.position, e.value, e.is_peak))
                .collect::<Vec<_>>(),
            vec![(1.0, 1.0, true), (3.0, -1.0, false)]
        );
        // 最初と最後のフレームは極値にならない。
        let found = extrema(&[3.0, 2.0, 3.0, 2.0, 3.0]);
        assert_eq!(
            found
                .iter()
                .map(|e| (e.position, e.is_peak))
                .collect::<Vec<_>>(),
            vec![(1.0, false), (2.0, true), (3.0, false)]
        );
        // 平らな頂上は最初のフレームだけが山 (放物線の当てはめで、時刻は頂上の真ん中の 1.5)。
        let found = extrema(&[0.0, 1.0, 1.0, 0.0]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].position, 1.5);
        // 平らな谷は最初のフレームだけが谷。
        let found = extrema(&[1.0, 0.0, 0.0, 1.0]);
        assert_eq!(found.len(), 1);
        assert!(!found[0].is_peak);
        assert_eq!(found[0].position, 1.5);
    }

    #[test]
    fn consecutive_peaks_keep_the_larger_and_the_earlier_on_a_tie() {
        // 山 (k = 1、値 1)、平らな上り、山 (k = 3、値 2): 大きい方を残す。
        let found = extrema(&[0.0, 1.0, 1.0, 2.0, 0.0]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value, 2.0);
        assert!((found[0].position - (3.0 - 1.0 / 6.0)).abs() < 1e-12);
        // 同じ値なら先を残す。
        let found = extrema(&[0.0, 2.0, 1.0, 1.0, 2.0, 0.0]);
        // k = 1 が山、k = 2 が谷、k = 4 が山 になるので、山と山は続かない。
        assert_eq!(found.len(), 3);
        // 谷が続く場合: 下りの平らな谷の後の谷 (小さい方を残す)。
        let found = extrema(&[3.0, 1.0, 1.0, 0.0, 3.0]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value, 0.0);
        assert!(!found[0].is_peak);
    }

    #[test]
    fn extremum_time_is_fitted_with_a_parabola() {
        // 頂点が 2.3 の放物線。
        let m: Vec<f64> = (0..6).map(|k| -(k as f64 - 2.3).powi(2)).collect();
        let found = extrema(&m);
        assert_eq!(found.len(), 1);
        assert!(
            (found[0].position - 2.3).abs() < 1e-12,
            "{}",
            found[0].position
        );
        assert_eq!(found[0].value, m[2]);
    }

    /// 山と谷を交互に (山が先) 置き、間を直線でつなぐ。 `gaps[0]` は前に足した 0 のフレームから最初の極値までの
    /// フレーム数、`gaps[i]` (i ≥ 1) は i − 1 番目から i 番目の極値までのフレーム数。 最後の極値の後ろに 0 のフレームを
    /// 1 つ足す。 隣り合う極値の差は 2 × `amplitude`。
    fn zigzag_spaced(gaps: &[usize], amplitude: f64) -> Vec<f64> {
        let mut m = vec![0.0];
        for (index, gap) in gaps.iter().enumerate() {
            let target = if index % 2 == 0 {
                amplitude
            } else {
                -amplitude
            };
            let from = if index == 0 { 0.0 } else { -target };
            for step in 1..=*gap {
                m.push(from + (target - from) * step as f64 / *gap as f64);
            }
        }
        m.push(0.0);
        m
    }

    /// 山と谷を交互に `count` 個、`half_frames` フレームおきに置く。
    fn zigzag(count: usize, half_frames: usize, amplitude: f64) -> Vec<f64> {
        zigzag_spaced(&vec![half_frames; count], amplitude)
    }

    #[test]
    fn vibrato_needs_five_valid_half_swings_in_a_row() {
        // 極値 6 つ (半周期 5 つ) で付く、極値 5 つ (半周期 4 つ) では付かない。
        assert!(has_vibrato(&zigzag(6, 18, 15.0), FRAME_RATE));
        assert!(!has_vibrato(&zigzag(5, 18, 15.0), FRAME_RATE));
        assert!(has_vibrato(&zigzag(12, 18, 15.0), FRAME_RATE));
    }

    #[test]
    fn vibrato_swing_must_be_at_least_30_cents() {
        // 振れ幅 (山と谷の差) 30 ちょうどは付く、29.98 は付かない。
        assert!(has_vibrato(&zigzag(8, 18, 15.0), FRAME_RATE));
        assert!(!has_vibrato(&zigzag(8, 18, 14.99), FRAME_RATE));
    }

    #[test]
    fn vibrato_half_period_is_12_to_25_frames_at_200_hz() {
        // 半周期の範囲は 1/16 s − hop/2 以上 1/8 s + hop/2 以下 = 12.0 以上 25.5 以下のフレーム。
        assert!(has_vibrato(&zigzag(8, 12, 15.0), FRAME_RATE));
        assert!(!has_vibrato(&zigzag(8, 11, 15.0), FRAME_RATE));
        assert!(has_vibrato(&zigzag(8, 25, 15.0), FRAME_RATE));
        assert!(!has_vibrato(&zigzag(8, 26, 15.0), FRAME_RATE));
    }

    #[test]
    fn vibrato_half_period_bounds_follow_the_frame_rate() {
        // フレームのレートが 100 Hz なら、1/16 s は 6.25 フレーム、1/8 s は 12.5 フレーム: 範囲は 5.75 以上 13.0 以下。
        assert!(has_vibrato(&zigzag(8, 6, 15.0), 100.0));
        assert!(!has_vibrato(&zigzag(8, 5, 15.0), 100.0));
        assert!(has_vibrato(&zigzag(8, 13, 15.0), 100.0));
        assert!(!has_vibrato(&zigzag(8, 14, 15.0), 100.0));
    }

    #[test]
    fn an_invalid_half_swing_breaks_the_run() {
        // 半周期 18 フレームが 4 つ、40 フレーム (長すぎる) が 1 つ、18 フレームが 4 つ: 5 つ続かないので付かない。
        let gaps = [18, 18, 18, 18, 18, 40, 18, 18, 18, 18];
        assert!(!has_vibrato(&zigzag_spaced(&gaps, 15.0), FRAME_RATE));
        // 40 を 18 にすると続く。
        let gaps = [18, 18, 18, 18, 18, 18, 18, 18, 18, 18];
        assert!(has_vibrato(&zigzag_spaced(&gaps, 15.0), FRAME_RATE));
    }

    #[test]
    fn vibrato_from_a_burst_of_whole_cycles() {
        // 5.5 Hz・振れ幅 100 の揺れを中心線から 3 周期 (フレーム 50 から 159) だけ入れる → 付く、2 周期 → 付かない。
        assert!(has_vibrato(
            &sine_frames(300, 5.5, 100.0, 50, 159),
            FRAME_RATE
        ));
        assert!(!has_vibrato(
            &sine_frames(300, 5.5, 100.0, 50, 122),
            FRAME_RATE
        ));
        assert!(!has_vibrato(&[0.0; 200], FRAME_RATE));
    }

    #[test]
    fn scoop_needs_a_low_start_that_rises_to_center_minus_20_within_the_window() {
        let center = 7000.0;
        let rise = |first: f64, reach_frame: usize, len: usize| -> Vec<f64> {
            (0..len)
                .map(|k| {
                    if k < reach_frame {
                        first + (6980.0 - first) * k as f64 / reach_frame as f64
                    } else {
                        7000.0
                    }
                })
                .collect()
        };
        // 最初のフレームが c − 50 ちょうどなら付く、それより高ければ付かない。
        assert!(has_scoop(&rise(6950.0, 10, 200), center, 50));
        assert!(!has_scoop(&rise(6950.5, 10, 200), center, 50));
        // c − 20 (6980) に達する最初のフレームが 50 (250 ms) なら付く、51 なら付かない。
        assert!(has_scoop(&rise(6900.0, 50, 200), center, 50));
        assert!(!has_scoop(&rise(6900.0, 51, 200), center, 50));
        // 窓の中に c − 20 に達するフレームがなければ付かない。
        assert!(!has_scoop(&[6900.0; 200], center, 50));
        // 短い音符 (窓より短い): 最後まで 6980 に達しなければ付かない、達すれば付く。
        assert!(!has_scoop(&[6900.0, 6950.0, 6960.0], center, 50));
        assert!(has_scoop(&[6900.0, 6950.0, 6980.0], center, 50));
    }

    #[test]
    fn fall_needs_a_low_end_after_the_last_frame_near_center_within_the_window() {
        let center = 7000.0;
        // 最後のフレームが last、その手前 (最後から `near` 個前) が 7000、間は 6979。
        let fall = |last: f64, near: usize| -> Vec<f64> {
            let mut f0 = vec![7000.0; 200];
            let len = f0.len();
            for value in &mut f0[len - near..] {
                *value = 6979.0;
            }
            f0[len - 1] = last;
            f0
        };
        // 最後のフレームが c − 100 ちょうどなら付く、それより高ければ付かない。
        assert!(has_fall(&fall(6900.0, 40), center, 60));
        assert!(!has_fall(&fall(6900.5, 40), center, 60));
        // c − 20 以上の最後のフレームが最後から 60 (300 ms) 前なら付く、61 前なら付かない。
        assert!(has_fall(&fall(6900.0, 60), center, 60));
        assert!(!has_fall(&fall(6900.0, 61), center, 60));
        // 窓の中に c − 20 以上のフレームがなければ付かない。
        assert!(!has_fall(&[6000.0; 200], center, 60));
    }

    #[test]
    fn decompose_a_flat_note() {
        let result = decompose(&voiced(&[7000.0; 100]), &[0.9; 100], HOP, SAMPLE_RATE);
        assert_eq!(result.center, 7000.0);
        assert_eq!(result.drift.len(), 100);
        assert!(result.drift.iter().all(|drift| drift.abs() < 1e-9));
        assert!(result.tags.is_empty());
        assert!((result.confidence - f64::from(0.9_f32)).abs() < 1e-12);
    }

    #[test]
    fn decompose_a_single_frame_note() {
        let result = decompose(&voiced(&[6900.0]), &[0.25], HOP, SAMPLE_RATE);
        assert_eq!(result.center, 6900.0);
        assert_eq!(result.drift, vec![0.0]);
        assert!(result.tags.is_empty());
        assert_eq!(result.confidence, 0.25);
    }

    #[test]
    fn decompose_uses_the_stable_part_for_the_center() {
        // 6900 が 50 フレーム、7000 が 50 フレーム: 単純な中央値は 6950。 安定した部分の 7000 が中心。
        let mut f0 = vec![6900.0; 50];
        f0.extend([7000.0; 50]);
        let result = decompose(&voiced(&f0), &[1.0; 100], HOP, SAMPLE_RATE);
        assert_eq!(result.center, 7000.0);
    }

    /// (値, 個数) の並びから F0 の列を作る。 値が `None` の区間は有声でない。
    fn runs(parts: &[(Option<f64>, usize)]) -> Vec<Option<Cents>> {
        parts
            .iter()
            .flat_map(|(value, count)| std::iter::repeat_n(value.map(Cents), *count))
            .collect()
    }

    #[test]
    fn gaps_are_filled_on_a_straight_line_and_the_ends_take_the_nearest_value() {
        let f0 = runs(&[
            (None, 2),
            (Some(6900.0), 1),
            (None, 3),
            (Some(7000.0), 1),
            (None, 2),
        ]);
        assert_eq!(
            fill_gaps(&f0),
            vec![
                6900.0, 6900.0, 6900.0, 6925.0, 6950.0, 6975.0, 7000.0, 7000.0, 7000.0
            ]
        );
    }

    #[test]
    fn a_gap_is_not_counted_in_center_and_confidence() {
        let f0 = runs(&[(Some(6900.0), 20), (None, 4), (Some(6900.0), 20)]);
        let probability: Vec<f32> = f0
            .iter()
            .map(|value| if value.is_some() { 0.8 } else { 0.1 })
            .collect();
        let result = decompose(&f0, &probability, HOP, SAMPLE_RATE);
        assert_eq!(result.center, 6900.0);
        assert!(
            (result.confidence - 0.8).abs() < 1e-6,
            "{}",
            result.confidence
        );
        assert_eq!(result.drift.len(), 44);
        for k in (0..20).chain(24..44) {
            assert!(result.drift[k].abs() < 1e-9, "{k}: {}", result.drift[k]);
        }
    }

    #[test]
    fn a_gap_keeps_the_period_of_a_vibrato() {
        // 200 フレームは 5.5 周期。 正弦で始めると正の半周期が 1 つ多く、中央値が寄るので、山から始める。
        let f0: Vec<Option<Cents>> = (0..200)
            .map(|k| {
                (!(100..108).contains(&k))
                    .then(|| Cents(6900.0 + 40.0 * (2.0 * PI * 5.5 * k as f64 / FRAME_RATE).cos()))
            })
            .collect();
        let probability: Vec<f32> = f0
            .iter()
            .map(|value| if value.is_some() { 0.9 } else { 0.0 })
            .collect();
        let result = decompose(&f0, &probability, HOP, SAMPLE_RATE);
        assert!(
            result.tags.contains(&ExpressionTag::Vibrato),
            "{:?}",
            result.tags
        );
        assert!((result.center - 6900.0).abs() <= 5.0, "{}", result.center);
    }

    #[test]
    fn voiced_frames_in_a_gap_count() {
        let f0 = runs(&[
            (Some(6900.0), 5),
            (None, 1),
            (Some(6940.0), 3),
            (None, 1),
            (Some(6900.0), 2),
        ]);
        assert_eq!(note_center(&f0, HOP, SAMPLE_RATE), 6900.0);
        // 先頭の 6900 は、しゃくりとして安定した部分から外れる。
        let f0 = runs(&[(Some(6900.0), 2), (None, 1), (Some(6940.0), 3)]);
        assert_eq!(note_center(&f0, HOP, SAMPLE_RATE), 6940.0);
    }

    #[test]
    fn interpolated_frames_are_not_counted_in_the_center() {
        // 有声の中央値は 6915。 隙間を埋めた 4 フレーム (6912・6909・6906・6903) まで数えると 6909 になる。
        let f0 = runs(&[(Some(6915.0), 3), (None, 4), (Some(6900.0), 2)]);
        assert_eq!(note_center(&f0, HOP, SAMPLE_RATE), 6915.0);
    }

    #[test]
    fn edge_frames_follow_the_frame_rate() {
        let frames = |rate: f64| {
            let edge = EdgeFrames::at_rate(rate);
            (edge.short, edge.long, edge.pad)
        };
        // 180 ms・540 ms・300 ms。
        assert_eq!(frames(200.0), (36, 108, 60));
        assert_eq!(frames(100.0), (18, 54, 30));
        // 44100 Hz・hop 220 (200.45 フレーム/s): 36.08・108.2・60.1 の切り捨て。
        assert_eq!(frames(44100.0 / 220.0), (36, 108, 60));
        // ms × サンプルレート / (1000 × hop) がちょうど整数になるホップでも、`frames_within` と同じ値
        // (浮動小数点の誤差で 1 少なくならない)。 22050 Hz・hop 567 は 180 ms で 7、540 ms で 21、300 ms で 11。
        assert_eq!(frames_within(180, 567, 22050), 7);
        assert_eq!(frames(22050.0 / 567.0), (7, 21, 11));
        // 44100 Hz・hop 567 は 180 ms で 14、540 ms で 42、300 ms で 23。
        assert_eq!(frames_within(180, 567, 44100), 14);
        assert_eq!(frames(44100.0 / 567.0), (14, 42, 23));
        // 窓は 1 フレーム以上 (埋める長さは 0 になりうる)。
        assert_eq!(frames(4.0), (1, 2, 1));
        assert_eq!(frames(1.0), (1, 1, 0));
    }

    #[test]
    fn edge_line_of_a_straight_line_is_exact() {
        let frames = EdgeFrames::at_rate(FRAME_RATE);
        let values: Vec<f64> = (0..200).map(|k| 10.0 + 0.5 * k as f64).collect();
        let start = edge_line(&values, true, frames);
        assert!((start.value - 10.0).abs() < 1e-9, "{start:?}");
        assert!((start.slope - 0.5).abs() < 1e-9, "{start:?}");
        // 末尾は内側 (値が小さくなる向き) へ数えるので、傾きの符号が逆。
        let end = edge_line(&values, false, frames);
        assert!((end.value - 109.5).abs() < 1e-9, "{end:?}");
        assert!((end.slope - -0.5).abs() < 1e-9, "{end:?}");
    }

    #[test]
    fn edge_line_of_short_inputs() {
        let frames = EdgeFrames::at_rate(FRAME_RATE);
        for from_start in [true, false] {
            let single = edge_line(&[3.0], from_start, frames);
            assert_eq!((single.value, single.slope), (3.0, 0.0));
            // 窓が 4 フレーム未満なら、平均と傾き 0。
            let three = edge_line(&[1.0, 2.0, 6.0], from_start, frames);
            assert!((three.value - 3.0).abs() < 1e-9, "{three:?}");
            assert_eq!(three.slope, 0.0);
        }
    }

    #[test]
    fn blend_edges_moves_from_the_boundary_value_to_the_lowpass_linearly() {
        let mut drift = vec![0.0; 100];
        blend_edges(&mut drift, Some(10.0), None, 36);
        assert!((drift[0] - 10.0).abs() < 1e-12, "{}", drift[0]);
        assert!((drift[18] - 5.0).abs() < 1e-12, "{}", drift[18]);
        assert!((drift[35] - 10.0 / 36.0).abs() < 1e-12, "{}", drift[35]);
        assert!(drift[36].abs() < 1e-12, "{}", drift[36]);
        assert!(drift[99].abs() < 1e-12, "{}", drift[99]);
        // 末尾側は、最後のフレームから内側へ同じ形。
        let mut drift = vec![0.0; 100];
        blend_edges(&mut drift, None, Some(-10.0), 36);
        assert!((drift[99] - -10.0).abs() < 1e-12, "{}", drift[99]);
        assert!((drift[81] - -5.0).abs() < 1e-12, "{}", drift[81]);
        assert!((drift[64] - -10.0 / 36.0).abs() < 1e-12, "{}", drift[64]);
        assert!(drift[63].abs() < 1e-12, "{}", drift[63]);
    }

    #[test]
    fn blend_edges_limits_each_side_to_half_and_normalizes() {
        let expected: [(usize, Vec<f64>); 3] = [
            (1, vec![-5.0]),
            (2, vec![10.0, -20.0]),
            (5, vec![10.0, 20.0 / 3.0, -10.0 / 3.0, -40.0 / 3.0, -20.0]),
        ];
        for (len, want) in expected {
            let mut drift = vec![0.0; len];
            blend_edges(&mut drift, Some(10.0), Some(-20.0), 36);
            assert_eq!(drift.len(), want.len());
            for (k, (got, want)) in drift.iter().zip(&want).enumerate() {
                assert!(
                    (got - want).abs() < 1e-12,
                    "長さ {len}、{k} 番目: {got} と {want}"
                );
            }
        }
    }

    /// `7000 + amp · sin(2π (hz · k / 200 + phase))` の `len` フレーム (セント)。
    fn vib(len: usize, amp: f64, hz: f64, phase: f64) -> Vec<f64> {
        (0..len)
            .map(|k| 7000.0 + amp * (2.0 * PI * (hz * k as f64 / FRAME_RATE + phase)).sin())
            .collect()
    }

    /// しゃくり (k < 40 で 7000 − 150 から直線で上がる)、5.5 Hz・振れ幅 `2 amp` の揺れ、フォール
    /// (最後の 51 フレームで 0 から −200 へ直線で下がる) を足した `len` フレーム。
    fn scoop_vibrato_fall(len: usize, amp: f64, phase: f64) -> Vec<f64> {
        let fall_start = len - 51;
        (0..len)
            .map(|k| {
                let scoop = if k < 40 {
                    -150.0 * (1.0 - k as f64 / 40.0)
                } else {
                    0.0
                };
                let fall = if k >= fall_start {
                    -200.0 * (k - fall_start) as f64 / 50.0
                } else {
                    0.0
                };
                7000.0
                    + amp * (2.0 * PI * (5.5 * k as f64 / FRAME_RATE + phase)).sin()
                    + scoop
                    + fall
            })
            .collect()
    }

    /// `decompose` の結果と、そこから求めた swing (F0 − 中心音高)・モジュレーション (swing − ドリフト)。
    struct Parts {
        center: f64,
        swing: Vec<f64>,
        drift: Vec<f64>,
        modulation: Vec<f64>,
    }

    impl Parts {
        /// 中心が 7000 の信号で、「中心音高 + ドリフト」が 7000 から外れた量。
        fn dev(&self, frame: usize) -> f64 {
            (self.center + self.drift[frame] - 7000.0).abs()
        }
    }

    fn parts_of(f0: &[f64]) -> Parts {
        let result = decompose(&voiced(f0), &vec![1.0; f0.len()], HOP, SAMPLE_RATE);
        let swing: Vec<f64> = f0.iter().map(|cents| cents - result.center).collect();
        let modulation = swing
            .iter()
            .zip(&result.drift)
            .map(|(swing, drift)| swing - drift)
            .collect();
        Parts {
            center: result.center,
            swing,
            drift: result.drift,
            modulation,
        }
    }

    /// 最大と最小の差。
    fn spread(values: &[f64]) -> f64 {
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        max - min
    }

    #[test]
    fn d1_scoop_and_fall_frames_take_the_swing_and_no_modulation() {
        // (振れ幅 A、安定した部分の開始、終了)。 範囲は stable_range の結果 (手で数えた値)。
        for (amp, start, end) in [(50.0, 34, 203), (0.0, 35, 202)] {
            let f0 = scoop_vibrato_fall(240, amp, 0.0);
            assert_eq!(range_of(&f0), (start, end), "A = {amp}: 安定した部分");
            let parts = parts_of(&f0);
            assert_eq!(parts.drift.len(), 240);
            for k in (0..start).chain(end..240) {
                assert!(
                    (parts.drift[k] - parts.swing[k]).abs() <= 1e-9,
                    "A = {amp}: フレーム {k}: ドリフト {}、swing {}",
                    parts.drift[k],
                    parts.swing[k]
                );
                assert!(
                    parts.modulation[k].abs() <= 1e-9,
                    "A = {amp}: フレーム {k}: モジュレーション {}",
                    parts.modulation[k]
                );
            }
            if amp > 0.0 {
                // つなぎの範囲 (境目から 36 フレーム) より内側では、揺れがモジュレーションに入る。
                let inner = &parts.modulation[start + 36..end - 36];
                assert!(
                    spread(inner) >= 70.0,
                    "A = {amp}: 内側のモジュレーションの幅 {}",
                    spread(inner)
                );
            }
        }
        // しゃくり・フォールのない音符では、どのフレームも区間に入らない。
        assert_eq!(range_of(&vib(200, 50.0, 5.5, 0.25)), (0, 200));
    }

    #[test]
    fn d1_trim_boundaries_are_the_f028_ones() {
        // 7000 が 95 フレーム (中央値 7000) と、先頭か末尾の 5 フレーム。
        let lead = |cents: f64| {
            let mut f0 = vec![7000.0; 100];
            f0[..5].fill(cents);
            f0
        };
        let tail = |cents: f64| {
            let mut f0 = vec![7000.0; 100];
            f0[95..].fill(cents);
            f0
        };
        let worst = |parts: &Parts, frames: Range<usize>| {
            frames
                .map(|k| (parts.drift[k] - parts.swing[k]).abs())
                .fold(0.0, f64::max)
        };
        // 中央値 − 20 ちょうどは区間に入らない (ドリフトは低域通過の値で、swing と離れる)。
        let parts = parts_of(&lead(6980.0));
        assert_eq!(range_of(&lead(6980.0)), (0, 100));
        assert!(worst(&parts, 0..5) > 1.0, "{}", worst(&parts, 0..5));
        // − 20.5 は区間に入り、ドリフト = swing。
        let parts = parts_of(&lead(6979.5));
        assert_eq!(range_of(&lead(6979.5)), (5, 100));
        assert!(worst(&parts, 0..5) <= 1e-9, "{}", worst(&parts, 0..5));
        // 末尾は − 50 ちょうどが区間に入らず、− 50.5 が入る。
        let parts = parts_of(&tail(6950.0));
        assert_eq!(range_of(&tail(6950.0)), (0, 100));
        assert!(worst(&parts, 95..100) > 1.0, "{}", worst(&parts, 95..100));
        let parts = parts_of(&tail(6949.5));
        assert_eq!(range_of(&tail(6949.5)), (0, 95));
        assert!(worst(&parts, 95..100) <= 1e-9, "{}", worst(&parts, 95..100));
    }

    #[test]
    fn d2_vibrato_crossing_phases_do_not_leave_the_swing_in_the_edge_drift() {
        // 中心を上りと下りで横切る位相で始まる・終わる音符 (f028 でも通る位相)。
        for (len, phase) in [
            (201, 0.0),
            (201, 0.5),
            (200, 0.0),
            (200, 0.5),
            (128, 0.0),
            (128, 0.5),
        ] {
            let f0 = vib(len, 50.0, 5.5, phase);
            assert_eq!(range_of(&f0), (0, len), "長さ {len}、位相 {phase}");
            let parts = parts_of(&f0);
            for (name, frames) in [("先頭", 0..36), ("末尾", len - 36..len)] {
                for k in frames.clone() {
                    assert!(
                        parts.dev(k) < 17.0,
                        "長さ {len}、位相 {phase}、{name}、フレーム {k}: dev {}",
                        parts.dev(k)
                    );
                    assert!(
                        parts.drift[k].abs() < 20.0,
                        "長さ {len}、位相 {phase}、{name}、フレーム {k}: |ドリフト| {}",
                        parts.drift[k].abs()
                    );
                }
                assert!(
                    spread(&parts.modulation[frames]) >= 60.0,
                    "長さ {len}、位相 {phase}、{name}: モジュレーションの幅"
                );
            }
        }
    }

    #[test]
    fn d2_a_one_hertz_sway_stays_in_the_drift() {
        for len in [201, 401] {
            let f0 = vib(len, 50.0, 1.0, 0.0);
            let parts = parts_of(&f0);
            for k in 0..len {
                assert!(
                    (parts.drift[k] - parts.swing[k]).abs() < 5.5,
                    "長さ {len}、フレーム {k}: ドリフト {}、swing {}",
                    parts.drift[k],
                    parts.swing[k]
                );
            }
        }
    }

    #[test]
    fn d6_peaks_and_untrimmed_troughs_at_the_edges_stay_out_of_the_drift() {
        // (名前、F0、先頭を確かめる、末尾を確かめる、dev の限界、|ドリフト| の限界)。
        // |ドリフト| の限界は、実装で測った最悪 (山と山 3.477、山で始まる 2.680 (先頭)・2.656 (末尾の深さ 50 の谷)、先頭の浅い谷 0.804、
        // 末尾の浅い谷 2.390) の約 2 倍を小数 1 桁に切り上げた値。 f028 (奇の折り返し) の最悪は 49.562、
        // 50.378、15.113、44.428 で、どの限界も超える。
        let cases = [
            ("山と山", vib(183, 50.0, 5.5, 0.25), true, true, 6.0, 7.0),
            (
                "山で始まる",
                vib(201, 50.0, 5.5, 0.25),
                true,
                true,
                6.0,
                5.4,
            ),
            (
                "先頭の浅い谷",
                vib(201, 15.0, 5.5, 0.75),
                true,
                false,
                2.5,
                1.7,
            ),
            (
                "末尾の浅い谷",
                vib(201, 45.0, 5.5, 0.25),
                false,
                true,
                7.0,
                4.8,
            ),
        ];
        for (name, f0, check_lead, check_tail, dev_limit, drift_limit) in cases {
            let len = f0.len();
            assert_eq!(range_of(&f0), (0, len), "{name}: 区間に入らない");
            let parts = parts_of(&f0);
            let mut frames = Vec::new();
            if check_lead {
                frames.extend(0..36);
            }
            if check_tail {
                frames.extend(len - 36..len);
            }
            for k in frames {
                assert!(
                    parts.dev(k) < dev_limit,
                    "{name}: フレーム {k}: dev {}",
                    parts.dev(k)
                );
                assert!(
                    parts.drift[k].abs() < drift_limit,
                    "{name}: フレーム {k}: |ドリフト| {}",
                    parts.drift[k].abs()
                );
            }
        }
    }

    #[test]
    fn d10_deep_troughs_become_scoop_and_fall_frames() {
        // 先頭: 深い谷で始まる。 フレーム 0〜6 が区間に入る。
        let f0 = vib(201, 50.0, 5.5, 0.75);
        assert_eq!(range_of(&f0), (7, 201));
        let parts = parts_of(&f0);
        for k in 0..7 {
            assert!(
                (parts.drift[k] - parts.swing[k]).abs() <= 1e-9,
                "先頭: フレーム {k}"
            );
            assert!(parts.modulation[k].abs() <= 1e-9, "先頭: フレーム {k}");
        }
        // 安定した区間の最初のフレーム (7) のドリフトは、区間の最後のフレーム (6) の swing から始まる。
        assert!((parts.drift[7] - parts.swing[6]).abs() <= 1e-9);
        assert!(parts.modulation[7].abs() > 0.01, "{}", parts.modulation[7]);
        for (k, drift) in parts.drift.iter().enumerate().take(201 - 36).skip(7 + 36) {
            assert!(
                drift.abs() < 8.0,
                "先頭: フレーム {k}: |ドリフト| {}",
                drift.abs()
            );
        }

        // 末尾: 深い谷で終わる。 フレーム 197〜200 が区間に入る。
        let f0 = vib(201, 60.0, 5.5, 0.25);
        assert_eq!(range_of(&f0), (0, 197));
        let parts = parts_of(&f0);
        for k in 197..201 {
            assert!(
                (parts.drift[k] - parts.swing[k]).abs() <= 1e-9,
                "末尾: フレーム {k}"
            );
            assert!(parts.modulation[k].abs() <= 1e-9, "末尾: フレーム {k}");
        }
        assert!((parts.drift[196] - parts.swing[197]).abs() <= 1e-9);
        assert!(
            parts.modulation[196].abs() > 0.01,
            "{}",
            parts.modulation[196]
        );
        for (k, drift) in parts.drift.iter().enumerate().take(197 - 36).skip(36) {
            assert!(
                drift.abs() < 8.0,
                "末尾: フレーム {k}: |ドリフト| {}",
                drift.abs()
            );
        }
    }

    #[test]
    fn d10_trough_depth_boundaries_decide_which_frames_are_scoop_and_fall() {
        // 先頭の深さの境界 (測った値): 振れ幅 20 は区間に入らず (0 フレーム)、25 は先頭の 4 フレームが入る。
        for (amp, scoop_frames) in [(20.0, 0), (25.0, 4)] {
            let f0 = vib(201, amp, 5.5, 0.75);
            assert_eq!(range_of(&f0).0, scoop_frames, "A = {amp}");
            let parts = parts_of(&f0);
            for k in 0..scoop_frames {
                assert!(
                    (parts.drift[k] - parts.swing[k]).abs() <= 1e-9,
                    "A = {amp}: フレーム {k}"
                );
                assert!(parts.modulation[k].abs() <= 1e-9, "A = {amp}: フレーム {k}");
            }
            if scoop_frames == 0 {
                // 区間に入らない谷のフレームでは、ドリフトが swing に固定されない。
                assert!(
                    parts.modulation[0].abs() > 1.0,
                    "A = {amp}: {}",
                    parts.modulation[0]
                );
            }
        }
        // 末尾の深さの境界: 振れ幅 50 は区間に入らず、55 は末尾の 3 フレームが入る。
        for (amp, fall_frames) in [(50.0, 0), (55.0, 3)] {
            let f0 = vib(201, amp, 5.5, 0.25);
            assert_eq!(range_of(&f0).1, 201 - fall_frames, "A = {amp}");
            let parts = parts_of(&f0);
            for k in 201 - fall_frames..201 {
                assert!(
                    (parts.drift[k] - parts.swing[k]).abs() <= 1e-9,
                    "A = {amp}: フレーム {k}"
                );
                assert!(parts.modulation[k].abs() <= 1e-9, "A = {amp}: フレーム {k}");
            }
            if fall_frames == 0 {
                assert!(
                    parts.modulation[200].abs() > 1.0,
                    "A = {amp}: {}",
                    parts.modulation[200]
                );
            }
        }
    }

    #[test]
    fn d3_the_drift_does_not_jump_at_the_boundaries() {
        for i in 0..48 {
            let phase = f64::from(i) / 48.0;
            let f0 = scoop_vibrato_fall(240, 50.0, phase);
            let (start, end) = range_of(&f0);
            assert!(start > 0 && end < 240, "位相 {i}/48: ({start}, {end})");
            let parts = parts_of(&f0);
            for (before, after) in [(start - 1, start), (end - 1, end)] {
                let drift_step = (parts.drift[after] - parts.drift[before]).abs();
                let f0_step = (f0[after] - f0[before]).abs();
                assert!(
                    drift_step <= f0_step + 1.0,
                    "位相 {i}/48: フレーム {before}→{after}: ドリフトの差 {drift_step}、F0 の差 {f0_step}"
                );
            }
            for k in start - 1..end {
                let step = (parts.drift[k + 1] - parts.drift[k]).abs();
                assert!(step < 6.0, "位相 {i}/48: フレーム {k}→{}: {step}", k + 1);
            }
            for k in (0..start).chain(end..240) {
                assert!(
                    parts.modulation[k].abs() <= 1e-9,
                    "位相 {i}/48: フレーム {k}: {}",
                    parts.modulation[k]
                );
            }
        }
    }

    #[test]
    fn d5_center_plus_drift_has_no_vibrato_inside_and_equals_f0_outside() {
        for i in 0..48 {
            let phase = f64::from(i) / 48.0;
            let f0 = scoop_vibrato_fall(240, 50.0, phase);
            let (start, end) = range_of(&f0);
            let parts = parts_of(&f0);
            for k in 76..=152 {
                assert!(
                    parts.dev(k) < 8.5,
                    "位相 {i}/48: フレーム {k}: dev {}",
                    parts.dev(k)
                );
            }
            for k in (0..start).chain(end..240) {
                assert!(
                    (parts.center + parts.drift[k] - f0[k]).abs() <= 1e-9,
                    "位相 {i}/48: フレーム {k}"
                );
            }
        }
    }

    #[test]
    fn short_stable_parts_stay_finite_and_continuous() {
        for stable_len in [1_usize, 2, 5, 20, 40, 72] {
            for i in 0..16 {
                let phase = f64::from(i) / 16.0;
                // 中心 7000 からの差 (swing)。 しゃくり 20 フレーム、安定した部分、フォール 30 フレーム。
                let mut swing: Vec<f64> = (0..20).map(|k| -150.0 + 6.5 * f64::from(k)).collect();
                swing.extend(
                    (0..stable_len)
                        .map(|j| 50.0 * (2.0 * PI * (5.5 * j as f64 / FRAME_RATE + phase)).sin()),
                );
                swing.extend((0..30).map(|k| -60.0 - 7.0 * f64::from(k)));
                let range = 20..20 + stable_len;
                let drift = drift_by_parts(&swing, range.clone(), FRAME_RATE, 36);
                assert_eq!(drift.len(), swing.len(), "長さ {stable_len}、位相 {i}/16");
                assert!(
                    drift.iter().all(|value| value.is_finite()),
                    "長さ {stable_len}、位相 {i}/16"
                );
                for k in (0..range.start).chain(range.end..swing.len()) {
                    assert!(
                        (drift[k] - swing[k]).abs() <= 1e-9,
                        "長さ {stable_len}、位相 {i}/16: フレーム {k}"
                    );
                }
                let allowance = if stable_len == 1 { 20.0 } else { 1.0 };
                for (before, after) in [(range.start - 1, range.start), (range.end - 1, range.end)]
                {
                    let drift_step = (drift[after] - drift[before]).abs();
                    let f0_step = (swing[after] - swing[before]).abs();
                    assert!(
                        drift_step <= f0_step + allowance,
                        "長さ {stable_len}、位相 {i}/16: フレーム {before}→{after}: ドリフトの差 {drift_step}、F0 の差 {f0_step}"
                    );
                }
            }
        }
    }
}
