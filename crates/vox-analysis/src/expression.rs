//! 音符の表現の分解: 中心音高 (安定した部分の中央値)、ドリフト (3 Hz 以下の低域通過)、タグ、信頼度。
//!
//! 解釈 (閾値の境界の扱い) は `docs/thoughts/2026-12-12-f028-expression-tag-interpretation.md` に記録している。

use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::ops::Range;

use vox_model::ExpressionTag;

use crate::stats::median;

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
/// 低域通過の前後に足す、奇の折り返しのフレーム数の上限。
const REFLECT_FRAMES: usize = 60;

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
    /// 音符のフレームごとのドリフト (セント。 `f0` と同じ長さ)。
    pub drift: Vec<f64>,
}

/// 音符のフレームごとの F0 (セント) と有声確率から、中心音高・ドリフト・タグ・信頼度を求める。
///
/// 中心音高は安定した部分 (先頭のしゃくりと末尾のフォールの部分を外した残り) の F0 の中央値。 ドリフトは
/// 「F0 − 中心音高」を 3 Hz の低域通過に通した値、モジュレーションは「F0 − 中心音高 − ドリフト」で、タグは
/// 中心音高とモジュレーションから決める。 `hop` は音源のサンプルレート `sample_rate` で数えたフレームの間隔。
///
/// 前提: `f0` は空でなく有限、`voiced_probability` は 0.0 以上 1.0 以下で `f0` と同じ長さ、`hop` は 1 以上、
/// `sample_rate` は 0 でない。
pub(crate) fn decompose(
    f0: &[f64],
    voiced_probability: &[f32],
    hop: usize,
    sample_rate: u32,
) -> Decomposition {
    let range = stable_range(f0, hop, sample_rate);
    // 安定した部分は空にならない (外すのは中央値より低いフレームだけ) が、空なら音符全体の中央値にする。
    let center = if range.is_empty() {
        median(f0)
    } else {
        median(&f0[range])
    };
    let frame_rate = f64::from(sample_rate) / hop as f64;
    let swing: Vec<f64> = f0.iter().map(|cents| cents - center).collect();
    let drift = zero_phase_lowpass(&swing, frame_rate);
    let modulation: Vec<f64> = swing
        .iter()
        .zip(&drift)
        .map(|(swing, drift)| swing - drift)
        .collect();

    let mut tags = BTreeSet::new();
    if has_vibrato(&modulation, frame_rate) {
        tags.insert(ExpressionTag::Vibrato);
    }
    if has_scoop(f0, center, frames_within(LEAD_WINDOW_MS, hop, sample_rate)) {
        tags.insert(ExpressionTag::Scoop);
    }
    if has_fall(f0, center, frames_within(TAIL_WINDOW_MS, hop, sample_rate)) {
        tags.insert(ExpressionTag::Fall);
    }
    Decomposition {
        center,
        confidence: mean_probability(voiced_probability).clamp(0.0, 1.0),
        tags,
        drift,
    }
}

/// `milliseconds` 以内のフレームの間隔の数 (切り捨て。 整数で数えるので境界が浮動小数点の誤差で動かない)。
fn frames_within(milliseconds: u64, hop: usize, sample_rate: u32) -> usize {
    let count = milliseconds * u64::from(sample_rate) / (1000 * hop as u64);
    usize::try_from(count).unwrap_or(usize::MAX)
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

/// 4 次 Butterworth の低域通過 (遮断 3 Hz。 レートは解析のフレームのレート `frame_rate`) を前向きと後ろ向きに
/// かける (位相ずれなし)。 端は奇の折り返し (2 x0 − x[i]) で min(60, 長さ − 1) フレームを足してからかけ、
/// 足した分を捨てる。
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
    let pad = REFLECT_FRAMES.min(values.len() - 1);
    let first = values[0];
    let last = values[values.len() - 1];
    let mut extended = Vec::with_capacity(values.len() + 2 * pad);
    extended.extend((1..=pad).rev().map(|i| 2.0 * first - values[i]));
    extended.extend_from_slice(values);
    extended.extend((1..=pad).map(|i| 2.0 * last - values[values.len() - 1 - i]));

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

    #[test]
    fn frames_within_rounds_down() {
        assert_eq!(frames_within(250, HOP, SAMPLE_RATE), 50);
        assert_eq!(frames_within(300, HOP, SAMPLE_RATE), 60);
        // 44100 Hz・hop 220: 250 ms は 50.11 フレーム。
        assert_eq!(frames_within(250, 220, 44100), 50);
        assert_eq!(frames_within(300, 441, 44100), 30);
        // フレームの間隔が 250 ms より長いと 0。
        assert_eq!(frames_within(250, 24000, 48000), 0);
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
        // 1 Hz・振れ幅 100 (1 周期の 201 フレーム)。 端から 0.2 s (40 フレーム) を除く内側は 0.5 セント未満
        // (測った値 0.19)、端 (最後のフレームが最大) も 1.5 セント未満 (測った値 0.99)。 奇の折り返しが 60 フレーム
        // (300 ms) あるので、端の過渡応答が小さい (折り返しが 12 フレームのときは右端の最後のフレームで 24 セント)。
        let input = sine_frames(201, 1.0, 100.0, 0, 200);
        let output = zero_phase_lowpass(&input, FRAME_RATE);
        for k in 0..201 {
            let error = (output[k] - input[k]).abs();
            let limit = if (40..=160).contains(&k) { 0.5 } else { 1.5 };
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
        let result = decompose(&[7000.0; 100], &[0.9; 100], HOP, SAMPLE_RATE);
        assert_eq!(result.center, 7000.0);
        assert_eq!(result.drift.len(), 100);
        assert!(result.drift.iter().all(|drift| drift.abs() < 1e-9));
        assert!(result.tags.is_empty());
        assert!((result.confidence - f64::from(0.9_f32)).abs() < 1e-12);
    }

    #[test]
    fn decompose_a_single_frame_note() {
        let result = decompose(&[6900.0], &[0.25], HOP, SAMPLE_RATE);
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
        let result = decompose(&f0, &[1.0; 100], HOP, SAMPLE_RATE);
        assert_eq!(result.center, 7000.0);
    }
}
