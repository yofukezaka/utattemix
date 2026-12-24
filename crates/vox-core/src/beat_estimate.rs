//! `自動` の推定。 design doc (Phase 3 の 4 回目) の `### 線と推定` の「`自動`」。
//!
//! 4 分音符の中の 16 分の 4 つの位置ごとの使われ方、線からのばらつき、全体の偏り、拍と無関係な音の割合を、
//! まとまりの先頭の補正前の位置から繰り返し求め、まとまりごとに確信が最も高い線を返す。

use std::f64::consts::TAU;

use vox_model::{BeatResolution, Grid, ResolutionLine, Seconds};

/// 候補にする線の数。 補正前の位置以前と、より後ろで、それぞれこの本数。
const CANDIDATES_EACH_SIDE: usize = 4;

/// 推定の数値。 時間は秒。
///
/// 前提: 範囲は (下限, 上限) の順で下限 <= 上限、`bias_limit` は 0 以上、どの値も有限とする。
#[derive(Debug, Clone, PartialEq)]
pub struct EstimateSettings {
    /// 推定に要るまとまりの数。
    pub min_clusters: usize,
    /// 狙う線の確信がこれ以上のまとまりを動かす。
    pub min_confidence: f64,
    /// 4 分音符の中の 4 つの位置の使われ方の初期値 (4 分の頭から順)。
    pub weights: [f64; 4],
    /// 線からのばらつき (標準偏差) の初期値。
    pub spread: f64,
    /// 全体の偏りの初期値。 正は線より後ろ。
    pub bias: f64,
    /// 拍と無関係な音の割合の初期値。
    pub unrelated: f64,
    /// 使われ方を更新するとき、位置ごとの確信の和に足す数。
    pub weight_prior: f64,
    /// 偏りを収める幅 (前後とも)。
    pub bias_limit: f64,
    /// ばらつきを収める範囲。
    pub spread_range: (f64, f64),
    /// 無関係の割合を収める範囲。
    pub unrelated_range: (f64, f64),
    /// 確信を求めて値を更新する回数。
    pub iterations: usize,
}

impl Default for EstimateSettings {
    fn default() -> Self {
        EstimateSettings {
            min_clusters: 20,
            min_confidence: 0.7,
            weights: [0.4, 0.1, 0.4, 0.1],
            spread: 0.04,
            bias: 0.0,
            unrelated: 0.1,
            weight_prior: 2.0,
            bias_limit: 0.04,
            spread_range: (0.012, 0.07),
            unrelated_range: (0.02, 0.5),
            iterations: 40,
        }
    }
}

/// 推定した値。 時間は秒。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatEstimate {
    /// 4 分音符の中の 4 つの位置の使われ方。 合計は 1。
    pub weights: [f64; 4],
    /// 線からのばらつき (標準偏差)。
    pub spread: f64,
    /// 全体の偏り。 正は線より後ろ。
    pub bias: f64,
    /// 拍と無関係な音の割合。
    pub unrelated: f64,
}

impl BeatEstimate {
    fn is_finite(&self) -> bool {
        self.weights
            .iter()
            .chain([&self.spread, &self.bias, &self.unrelated])
            .all(|value| value.is_finite())
    }
}

/// 候補の線の 1 本。
struct Candidate {
    line: Seconds,
    /// 4 分音符の中の位置。
    position: usize,
    /// 補正前の位置 − 線 (秒)。
    difference: f64,
}

/// まとまり 1 つの候補の線。
struct Candidates {
    /// 早い順。
    lines: Vec<Candidate>,
    /// 補正前の位置の 4 分音符の長さ (秒)。
    quarter: f64,
}

impl Candidates {
    fn new(at: Seconds, lines: &[ResolutionLine], quarter: Seconds) -> Candidates {
        Candidates {
            lines: lines
                .iter()
                .map(|line| Candidate {
                    line: line.at,
                    position: line.index.rem_euclid(4) as usize,
                    difference: at.0 - line.at.0,
                })
                .collect(),
            quarter: quarter.0,
        }
    }

    /// 候補ごとの確信。
    fn confidences(&self, estimate: &BeatEstimate) -> Vec<f64> {
        let density = |difference: f64| {
            let deviation = (difference - estimate.bias) / estimate.spread;
            (-0.5 * deviation * deviation).exp() / (estimate.spread * TAU.sqrt())
        };
        let weights: Vec<f64> = self
            .lines
            .iter()
            .map(|candidate| {
                (1.0 - estimate.unrelated)
                    * estimate.weights[candidate.position]
                    * density(candidate.difference)
            })
            .collect();
        let total = weights.iter().sum::<f64>() + estimate.unrelated / self.quarter;
        weights.into_iter().map(|weight| weight / total).collect()
    }

    /// 確信が最も高い線と、その確信。 確信が同じなら後ろの線。
    fn likeliest(&self, confidences: &[f64]) -> Option<(Seconds, f64)> {
        // `max_by` は、同じ大きさなら後のものを返す
        self.lines
            .iter()
            .zip(confidences)
            .map(|(candidate, &confidence)| (candidate.line, confidence))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// すべてのまとまりと候補の確信から、次の値を求める。 有限でない値が出たら `None`。
fn updated(
    clusters: &[Candidates],
    confidences: &[Vec<f64>],
    settings: &EstimateSettings,
) -> Option<BeatEstimate> {
    let found = || {
        clusters
            .iter()
            .zip(confidences)
            .flat_map(|(cluster, confidences)| cluster.lines.iter().zip(confidences))
    };
    let mut weights = [settings.weight_prior; 4];
    let (mut total, mut difference_sum) = (0.0, 0.0);
    for (candidate, &confidence) in found() {
        weights[candidate.position] += confidence;
        total += confidence;
        difference_sum += confidence * candidate.difference;
    }
    let weight_sum: f64 = weights.iter().sum();
    // 確信がすべて 0 なら 0 / 0 になり、`clamp` は NaN のまま返す
    let bias = (difference_sum / total).clamp(-settings.bias_limit, settings.bias_limit);
    let square_sum: f64 = found()
        .map(|(candidate, &confidence)| confidence * (candidate.difference - bias).powi(2))
        .sum();
    let (low, high) = settings.spread_range;
    let spread = (square_sum / total).sqrt().clamp(low, high);
    let (low, high) = settings.unrelated_range;
    let unrelated = (1.0 - total / clusters.len() as f64).clamp(low, high);
    let estimate = BeatEstimate {
        weights: weights.map(|weight| weight / weight_sum),
        spread,
        bias,
        unrelated,
    };
    estimate.is_finite().then_some(estimate)
}

/// 推定の結果。
pub(crate) struct Estimation {
    /// 最後の更新の後の値。
    pub(crate) estimate: BeatEstimate,
    /// 渡した位置と同じ順の、確信が最も高い線とその確信。 位置がなければ `None`。 確信は、最後の更新の前の値で
    /// 求めたもの。
    pub(crate) likeliest: Vec<Option<(Seconds, f64)>>,
}

/// まとまりの先頭の補正前の位置から推定する。 `positions` はまとまりの順で、無音のまとまりは `None`。
/// 無音でないまとまりが足りないか、途中で有限でない値が出たら `None`。
pub(crate) fn estimate_lines(
    positions: &[Option<Seconds>],
    grid: &Grid,
    settings: &EstimateSettings,
) -> Option<Estimation> {
    let lines = grid.resolution_lines(BeatResolution::Auto);
    let clusters: Vec<Candidates> = positions
        .iter()
        .flatten()
        .map(|&at| {
            let around = lines.around(at, CANDIDATES_EACH_SIDE);
            Candidates::new(at, &around, grid.quarter_at(at))
        })
        .collect();
    if clusters.len() < settings.min_clusters {
        return None;
    }
    let mut estimate = BeatEstimate {
        weights: settings.weights,
        spread: settings.spread,
        bias: settings.bias,
        unrelated: settings.unrelated,
    };
    let mut confidences = vec![Vec::new(); clusters.len()];
    for _ in 0..settings.iterations {
        confidences = clusters
            .iter()
            .map(|cluster| cluster.confidences(&estimate))
            .collect();
        estimate = updated(&clusters, &confidences, settings)?;
    }
    let mut found = clusters
        .iter()
        .zip(&confidences)
        .map(|(cluster, confidences)| cluster.likeliest(confidences));
    // `clusters` は `positions` の `Some` から順に作ったので、数は同じ
    let likeliest = positions
        .iter()
        .map(|position| position.and_then(|_| found.next().flatten()))
        .collect();
    Some(Estimation {
        estimate,
        likeliest,
    })
}
