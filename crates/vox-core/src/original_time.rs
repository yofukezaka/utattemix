//! オリジナルのトラックの元音源時刻と出力時刻の変換。

use vox_model::{Document, Seconds, SongMap, Track};

use crate::original_group::{OriginalGroup, group_start, original_group};
use crate::registry::SourceRegistry;
use crate::tempo_edit;

/// トラック `track` の元音源時刻 `time` の出力時刻。 組の開始位置を基準に、曲の時間の対応を当てる。 組に入っていないか、
/// 当てる対応がなければ、聴こえる位置になる。
///
/// 音源が登録簿になければ `None`。 どの版で求めるかは呼ぶ側が渡す。
pub fn original_to_output(
    document: &Document,
    registry: &SourceRegistry,
    track: &Track,
    time: Seconds,
) -> Option<Seconds> {
    let position = Seconds(tempo_edit::track_offset_seconds(track, registry)?.0 + time.0);
    let Some(map) = applied_map(document, registry, track) else {
        return Some(position);
    };
    let start = group_start(document, registry, &map.song())?;
    Some(Seconds(start.0 + map.map(Seconds(position.0 - start.0)).0))
}

/// `original_to_output` の逆。 出力時刻 `output` に鳴る、トラック `track` の元音源時刻。
pub fn output_to_original(
    document: &Document,
    registry: &SourceRegistry,
    track: &Track,
    output: Seconds,
) -> Option<Seconds> {
    let offset = tempo_edit::track_offset_seconds(track, registry)?;
    let position = match applied_map(document, registry, track) {
        Some(map) => {
            let start = group_start(document, registry, &map.song())?;
            Seconds(start.0 + map.inverse(Seconds(output.0 - start.0)).0)
        }
        None => output,
    };
    Some(Seconds(position.0 - offset.0))
}

/// トラックに当てる対応。 組の曲の対応があり、合わせた相手が使うカラオケの音源のときだけ。
fn applied_map<'a>(
    document: &'a Document,
    registry: &SourceRegistry,
    track: &Track,
) -> Option<&'a SongMap> {
    let OriginalGroup::Song(song) = original_group(document, registry, track)? else {
        return None;
    };
    let karaoke = document.used_karaoke()?.source;
    document
        .song_map(&song)
        .filter(|map| map.karaoke() == karaoke)
}
