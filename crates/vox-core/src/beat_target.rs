//! まとまり (一緒に動かす音符の組) と、まとまりごとの合わせる線。 design doc (Phase 3 の 4 回目) の
//! `### 言葉` と `### 線と推定`。

use std::ops::Range;

use vox_model::{
    BeatResolution, Grid, Note, ResolutionLine, SAME_TIME_SECONDS, Seconds, TrackTimebase,
};

use crate::beat_estimate::estimate_lines;
use crate::{BeatEstimate, EstimateSettings};

/// 前の音符とまとまる短い音符は、長さがこの分の 1 秒 (100 ms) 未満。
const SHORT_NOTES_PER_SECOND: u64 = 10;
/// 狙う線との差がこれ (秒) 未満のまとまりは動かさない。
const STAY_BELOW_SECONDS: f64 = 0.02;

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
    /// 合わせる線の出力時刻。
    Line(Seconds),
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

/// トラックの狙う線。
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

/// まとまりごとの、合わせる線を求める。 `notes` は元音源時刻の順とする。
///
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
    // 無音でないまとまりの、先頭の補正前の位置
    let positions: Vec<Seconds> = clusters
        .iter()
        .filter(|cluster| !cluster.muted)
        .map(|cluster| timebase.seconds_at_source(notes[cluster.notes.start].src.start))
        .collect();
    let unaimed = || vec![(BeatTarget::Stay, None); positions.len()];
    // `aims` は `positions` と同じ順の、狙いと確信
    let (status, estimate, aims) = match grid {
        None => (TargetStatus::NoTempo, None, unaimed()),
        Some(grid) if resolution == BeatResolution::Auto => {
            match estimate_lines(&positions, grid, settings) {
                None => (TargetStatus::CannotEstimate, None, unaimed()),
                Some(estimation) => {
                    let aims = positions
                        .iter()
                        .zip(estimation.likeliest)
                        .map(|(&at, found)| match found {
                            Some((line, confidence)) if confidence >= settings.min_confidence => {
                                (aim(line, at), Some(confidence))
                            }
                            _ => (BeatTarget::Stay, found.map(|(_, confidence)| confidence)),
                        })
                        .collect();
                    (TargetStatus::Found, Some(estimation.estimate), aims)
                }
            }
        }
        Some(grid) => {
            let lines = grid.resolution_lines(resolution);
            let aims = positions
                .iter()
                .map(|&at| {
                    let target = nearest_line(&lines.around(at, 1), at)
                        .map_or(BeatTarget::Stay, |line| aim(line, at));
                    (target, None)
                })
                .collect();
            (TargetStatus::Found, None, aims)
        }
    };
    let mut aims = aims.into_iter();
    let clusters = clusters
        .into_iter()
        .map(|cluster| {
            let (target, confidence) = if cluster.muted {
                (BeatTarget::NoAim, None)
            } else {
                aims.next().unwrap_or((BeatTarget::Stay, None))
            };
            ClusterTarget {
                cluster,
                target,
                confidence,
            }
        })
        .collect();
    BeatTargets {
        status,
        clusters,
        estimate,
    }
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

/// 補正前の位置 `at` のまとまりを `line` に合わせるときの狙い。 差が小さければ動かさない。
fn aim(line: Seconds, at: Seconds) -> BeatTarget {
    // ちょうど 20 ms の差は、時刻の丸めで小さく出ても動かす
    if (line.0 - at.0).abs() < STAY_BELOW_SECONDS - SAME_TIME_SECONDS {
        BeatTarget::Stay
    } else {
        BeatTarget::Line(line)
    }
}
