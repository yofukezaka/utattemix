//! まとまり (一緒に動かす音符の組) と、まとまりごとの合わせる位置。 design doc (Phase 3 の 4 回目) の
//! `### 言葉` と `### 線と推定`。

use std::ops::Range;

use vox_model::{
    BeatResolution, Grid, Note, ResolutionLine, SAME_TIME_SECONDS, Seconds, TrackTimebase,
};

use crate::beat_estimate::estimate_lines;
use crate::{BeatEstimate, EstimateSettings};

/// 前の音符とまとまる短い音符は、長さがこの分の 1 秒 (100 ms) 未満。
const SHORT_NOTES_PER_SECOND: u64 = 10;
/// 狙う位置との差がこれ (秒) 未満のまとまりは動かさない。
const STAY_BELOW_SECONDS: f64 = 0.01;
/// `自動` で、推定した歌全体の偏りを残す幅 (秒。 前後とも)。
const KEPT_BIAS_SECONDS: f64 = 0.02;

/// 一緒に動かす音符の組。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteCluster {
    /// 渡した音符の列の中の位置。
    pub notes: Range<usize>,
    /// 無音の音符のまとまりか。
    pub muted: bool,
}

/// まとまりの狙い。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BeatTarget {
    /// 合わせる位置の出力時刻。
    At(Seconds),
    /// 動かさない。
    Stay,
    /// 狙いなし。 無音の音符のまとまりだけ。
    NoAim,
}

/// まとまり 1 つと、その狙い。
#[derive(Debug, Clone, PartialEq)]
pub struct ClusterTarget {
    pub cluster: NoteCluster,
    pub target: BeatTarget,
    /// 狙う線の確からしさ。 `自動` で推定できたときの、無音でないまとまりだけ `Some`。
    pub confidence: Option<f64>,
}

/// トラック全体の結果。 `Found` でないとき、無音でないまとまりはすべて `Stay`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetStatus {
    Found,
    NoTempo,
    CannotEstimate,
}

/// トラックの、まとまりごとの狙い。
#[derive(Debug, Clone, PartialEq)]
pub struct BeatTargets {
    pub status: TargetStatus,
    pub clusters: Vec<ClusterTarget>,
    /// `自動` で推定できたときだけ `Some`。
    pub estimate: Option<BeatEstimate>,
}

/// 音符の列 (元音源時刻の順) をまとまりに分ける。
pub fn note_clusters(notes: &[&Note], sample_rate: u32) -> Vec<NoteCluster> {
    let mut end = 0;
    notes
        .chunk_by(|previous, note| joins(previous, note, sample_rate))
        .map(|members| {
            let start = end;
            end += members.len();
            NoteCluster {
                notes: start..end,
                muted: members[0].muted,
            }
        })
        .collect()
}

/// `note` が、直前の音符 `previous` と同じまとまりに入るか。
fn joins(previous: &Note, note: &Note, sample_rate: u32) -> bool {
    // 無音の音符と手で決めた音符は、前と後ろの両方でまとまりを切る
    let stands_alone = |note: &Note| note.muted || note.timing.manual.is_some();
    previous.src.end == note.src.start
        && note.src.len().0.saturating_mul(SHORT_NOTES_PER_SECOND) < u64::from(sample_rate)
        && !stands_alone(previous)
        && !stands_alone(note)
}

/// まとまりの狙いと確信。
type Aim = (BeatTarget, Option<f64>);

/// まとまりごとの、合わせる位置を求める。 `notes` は元音源時刻の順とする。
///
/// 合わせる位置 (狙う位置) は、`自動` では狙う線に、推定した歌全体の偏りを ±20 ms に収めた値を足した時刻、ほかの細かさでは
/// 狙う線そのもの。 `estimate` の偏りは、収める前の値を返す。
/// 補正前の位置は、まとまりの先頭の音符の `src` の始まりに開始位置補正を足した出力時刻で、`timing` の値は見ない。
/// `settings` は `自動` の推定だけが使う。
pub fn beat_targets(
    notes: &[&Note],
    timebase: TrackTimebase,
    grid: Option<&Grid>,
    resolution: BeatResolution,
    settings: &EstimateSettings,
) -> BeatTargets {
    let clusters = note_clusters(notes, timebase.sample_rate());
    // まとまりの順の、先頭の補正前の位置。 無音のまとまりは `None`
    let positions: Vec<Option<Seconds>> = clusters
        .iter()
        .map(|cluster| {
            (!cluster.muted)
                .then(|| timebase.seconds_at_source(notes[cluster.notes.start].src.start))
        })
        .collect();
    // `aims` は `positions` と同じ順
    let (status, estimate, aims) = match grid {
        None => (TargetStatus::NoTempo, None, stay_all(&positions)),
        Some(grid) if resolution == BeatResolution::Auto => auto_aims(&positions, grid, settings),
        Some(grid) => {
            let lines = grid.resolution_lines(resolution);
            let aims = aims_at(&positions, |at| {
                let target = nearest_line(&lines.around(at, 1), at)
                    .map_or(BeatTarget::Stay, |line| aim(line, at));
                (target, None)
            });
            (TargetStatus::Found, None, aims)
        }
    };
    let clusters = clusters
        .into_iter()
        .zip(aims)
        .map(|(cluster, (target, confidence))| ClusterTarget {
            cluster,
            target,
            confidence,
        })
        .collect();
    BeatTargets {
        status,
        clusters,
        estimate,
    }
}

/// 位置ごとの狙いを `aim_at` で決める。 位置のない (無音の) まとまりは狙いなし。
fn aims_at(positions: &[Option<Seconds>], aim_at: impl Fn(Seconds) -> Aim) -> Vec<Aim> {
    positions
        .iter()
        .map(|position| position.map_or((BeatTarget::NoAim, None), &aim_at))
        .collect()
}

/// 無音でないまとまりを、すべて動かさない。
fn stay_all(positions: &[Option<Seconds>]) -> Vec<Aim> {
    aims_at(positions, |_| (BeatTarget::Stay, None))
}

/// `自動` の結果、推定の値、位置ごとの狙い。
fn auto_aims(
    positions: &[Option<Seconds>],
    grid: &Grid,
    settings: &EstimateSettings,
) -> (TargetStatus, Option<BeatEstimate>, Vec<Aim>) {
    let Some(estimation) = estimate_lines(positions, grid, settings) else {
        return (TargetStatus::CannotEstimate, None, stay_all(positions));
    };
    let kept_bias = estimation
        .estimate
        .bias
        .clamp(-KEPT_BIAS_SECONDS, KEPT_BIAS_SECONDS);
    let aims = positions
        .iter()
        .zip(estimation.likeliest)
        .map(|(position, found)| {
            position.map_or((BeatTarget::NoAim, None), |at| {
                likely_aim(at, found, settings.min_confidence, kept_bias)
            })
        })
        .collect();
    (TargetStatus::Found, Some(estimation.estimate), aims)
}

/// 補正前の位置 `at` のまとまりの、確信が最も高い線 `found` による狙い。 確信が足りなければ動かさず、足りれば
/// 線から `kept_bias` 秒の位置に合わせる。
fn likely_aim(
    at: Seconds,
    found: Option<(Seconds, f64)>,
    min_confidence: f64,
    kept_bias: f64,
) -> Aim {
    let target = match found {
        Some((line, confidence)) if confidence >= min_confidence => {
            aim(Seconds(line.0 + kept_bias), at)
        }
        _ => BeatTarget::Stay,
    };
    (target, found.map(|(_, confidence)| confidence))
}

/// 早い順の `lines` のうち、`at` に最も近い線の時刻。 同じ距離なら後ろの線。
fn nearest_line(lines: &[ResolutionLine], at: Seconds) -> Option<Seconds> {
    let distance = |line: Seconds| (line.0 - at.0).abs();
    lines.iter().map(|line| line.at).reduce(|nearest, later| {
        if distance(later) <= distance(nearest) + SAME_TIME_SECONDS {
            later
        } else {
            nearest
        }
    })
}

/// 補正前の位置 `at` のまとまりを `goal` に合わせるときの狙い。 差が小さければ動かさない。
fn aim(goal: Seconds, at: Seconds) -> BeatTarget {
    // ちょうど 10 ms の差は、時刻の丸めで小さく出ても動かす
    if (goal.0 - at.0).abs() < STAY_BELOW_SECONDS - SAME_TIME_SECONDS {
        BeatTarget::Stay
    } else {
        BeatTarget::At(goal)
    }
}
