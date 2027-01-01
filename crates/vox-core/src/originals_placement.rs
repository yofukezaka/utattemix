//! オリジナルの組の開始位置と曲の時間の対応を、まとめて入れる。

use std::collections::HashMap;

use vox_model::{Document, FrameOffset, Seconds, SongMap, SourceHash, Track, TrackId};

use crate::original_group::{
    OriginalGroup, group_start, is_prepared_original_vocal, original_group,
};
use crate::registry::SourceRegistry;

/// 組の開始位置と、その曲の時間の対応。
#[derive(Debug, Clone, PartialEq)]
pub struct GroupPlacement {
    pub start: Seconds,
    /// `None` は前の対応を消す。
    pub song_map: Option<SongMap>,
}

/// 1 回の操作で入れる位置と対応。
#[derive(Debug, Clone, PartialEq)]
pub struct OriginalsPlacement {
    pub song: SourceHash,
    /// `None` は、組の開始位置も対応も変えない。
    pub group: Option<GroupPlacement>,
    /// 別に用意したボーカルと、組の開始位置からの相対の秒。
    pub vocals: Vec<(TrackId, Seconds)>,
}

/// 入れられない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementRefusal {
    OutOfRange,
    Unchanged,
    Invalid,
}

/// `placement` を当てた版。 手の印は変えない。
///
/// 組の開始位置を渡すと、曲が決まるトラックはその位置にそろえ、相対の位置のない別に用意したボーカルは組の開始位置の
/// 動いた秒だけ動かし、曲の時間の対応を置き換える。 渡さないと、相対の位置を渡したボーカルだけを、今の組の開始位置に
/// 足して置く。 秒は、各トラックのレートで最も近いサンプルに丸める。
///
/// 理由は `Invalid`、`OutOfRange`、`Unchanged` の順で判定する。
/// - `Invalid`: その曲のトラックがない、秒が有限でない、対応の曲が違う、`vocals` に重複か、その組に入っている別に
///   用意したボーカルでないトラックがある、組の音源が登録簿にない
/// - `OutOfRange`: 丸めた値が限度 (前後 3600 秒) を超えるトラックがある。 端には寄せない
/// - `Unchanged`: 位置も対応も変わらない
pub fn place_originals(
    document: &Document,
    registry: &SourceRegistry,
    placement: &OriginalsPlacement,
) -> Result<Document, PlacementRefusal> {
    let placed = placed_offsets(document, registry, placement).ok_or(PlacementRefusal::Invalid)?;
    let beyond_limit = placed.iter().any(|&(_, rate, offset)| {
        let limit = FrameOffset::limit(rate);
        offset < FrameOffset(-limit.0) || offset > limit
    });
    if beyond_limit {
        return Err(PlacementRefusal::OutOfRange);
    }
    let mut next = document.clone();
    for (track, _, offset) in placed {
        // 動かないトラックは、前の版と共有したままにする
        if offset == track.offset {
            continue;
        }
        let mut moved = track.clone();
        moved.offset = offset;
        next = next
            .with_track_replaced(moved)
            .ok_or(PlacementRefusal::Invalid)?;
    }
    if let Some(group) = &placement.group {
        next = match &group.song_map {
            Some(map) => next.with_song_map(map.clone()),
            None => next.without_song_map(&placement.song),
        };
    }
    if next.same_content(document) {
        return Err(PlacementRefusal::Unchanged);
    }
    Ok(next)
}

/// 位置を決めるトラックと、そのレートと、丸めた開始位置補正 (限度を超えることがある)。 指定が不正なら `None`。
fn placed_offsets<'a>(
    document: &'a Document,
    registry: &SourceRegistry,
    placement: &OriginalsPlacement,
) -> Option<Vec<(&'a Track, u32, FrameOffset)>> {
    let song = placement.song;
    let old_start = group_start(document, registry, &song)?;
    let new_start = placement.group.as_ref().map(|group| group.start);
    if let Some(group) = &placement.group {
        let other_song = group
            .song_map
            .as_ref()
            .is_some_and(|map| map.song() != song);
        if !group.start.0.is_finite() || other_song {
            return None;
        }
    }
    let mut relative = HashMap::new();
    for &(track, seconds) in &placement.vocals {
        if !seconds.0.is_finite() || relative.insert(track, seconds).is_some() {
            return None;
        }
    }

    let mut placed = Vec::new();
    for track in document.tracks() {
        if original_group(document, registry, track) != Some(OriginalGroup::Song(song)) {
            continue;
        }
        let rate = registry.get(&track.source)?.sample_rate;
        let samples = |seconds: f64| (seconds * f64::from(rate)).round() as i64;
        let prepared = is_prepared_original_vocal(track, registry);
        let offset = match (relative.remove(&track.id), new_start) {
            (Some(Seconds(from_start)), _) if prepared => {
                samples(new_start.unwrap_or(old_start).0 + from_start)
            }
            // 相対の位置を渡せるのは、別に用意したボーカルだけ
            (Some(_), _) => return None,
            (None, None) => continue,
            (None, Some(start)) if prepared => track
                .offset
                .0
                .saturating_add(samples(start.0 - old_start.0)),
            (None, Some(start)) => samples(start.0),
        };
        placed.push((&**track, rate, FrameOffset(offset)));
    }
    // 残った指定は、組に入っていないトラック
    relative.is_empty().then_some(placed)
}
