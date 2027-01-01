//! オリジナルのトラックの組。 組は保存せず、ドキュメントと音源の登録から毎回求める。

use vox_model::{Document, FrameOffset, Seconds, SourceHash, Track, TrackId, TrackRole};

use crate::registry::SourceRegistry;
use crate::separation_result::is_prepared;
use crate::tempo_edit;

/// オリジナルのトラックが入る組。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginalGroup {
    /// 曲の組 (原曲の音源のハッシュで表す)。
    Song(SourceHash),
    /// 単独。
    Single(TrackId),
}

/// トラックの組。 オリジナルの 3 つの役割でなければ `None`。
pub fn original_group(
    document: &Document,
    registry: &SourceRegistry,
    track: &Track,
) -> Option<OriginalGroup> {
    if !track.role.is_original() {
        return None;
    }
    if let Some(song) = own_song(track, registry) {
        return Some(OriginalGroup::Song(song));
    }
    // 別に用意したボーカルで連動がオンなら、一覧で一番上の、曲が決まるトラックの曲
    let follows = track.follows_original && is_prepared_original_vocal(track, registry);
    let topmost = follows
        .then(|| {
            document
                .tracks()
                .iter()
                .find_map(|other| own_song(other, registry))
        })
        .flatten();
    Some(topmost.map_or(OriginalGroup::Single(track.id), OriginalGroup::Song))
}

/// トラックだけで決まる曲 (オリジナル音源は自分の音源、分離の印のあるオリジナルボーカルとオリジナルカラオケは
/// 分離元)。 ほかは `None`。
pub(crate) fn own_song(track: &Track, registry: &SourceRegistry) -> Option<SourceHash> {
    match track.role {
        TrackRole::OriginalMix => Some(track.source),
        TrackRole::OriginalVocal | TrackRole::OriginalKaraoke => registry
            .get(&track.source)
            .and_then(|source| source.generated.as_ref())
            .map(|mark| mark.from),
        TrackRole::Karaoke | TrackRole::CoverVocal => None,
    }
}

/// 曲の組の開始位置。 その曲のトラックがなければ `None`。
pub fn group_start(
    document: &Document,
    registry: &SourceRegistry,
    song: &SourceHash,
) -> Option<Seconds> {
    tempo_edit::track_offset_seconds(group_start_track(document, registry, song)?, registry)
}

/// 曲の組の開始位置を決めるトラック。 その曲のトラックがなければ `None`。
pub(crate) fn group_start_track<'a>(
    document: &'a Document,
    registry: &SourceRegistry,
    song: &SourceHash,
) -> Option<&'a Track> {
    let mut tracks = document
        .tracks()
        .iter()
        .filter(|track| own_song(track, registry) == Some(*song));
    // オリジナル音源を先にし、なければ分離の印のあるもの。 同じ種類では一覧で一番上
    let top = tracks
        .clone()
        .find(|track| track.role == TrackRole::OriginalMix)
        .or_else(|| tracks.next())?;
    Some(top)
}

/// 別に用意したボーカル (分離の印のないオリジナルボーカル) か。
pub fn is_prepared_original_vocal(track: &Track, registry: &SourceRegistry) -> bool {
    track.role == TrackRole::OriginalVocal && is_prepared(track, registry)
}

/// 加えたトラック `track` で、版 `before` にはなかった曲が始まるなら、その曲。 前の「曲の時間の対応」と「試した結果」は、
/// この曲の分を消す。
pub(crate) fn started_song(
    before: &Document,
    registry: &SourceRegistry,
    track: &Track,
) -> Option<SourceHash> {
    let song = own_song(track, registry)?;
    before
        .tracks()
        .iter()
        .all(|other| own_song(other, registry) != Some(song))
        .then_some(song)
}

/// 版 `next` の末尾にトラックを加え、オリジナルのトラックを加えるときの規則 (開始位置、手の印、前の対応) を当てる。
/// 加える前の状態は、コマンドを当てる前の版 `before` で見る (1 つのコマンドで 2 本加えるときは `next` と違う)。
///
/// 入る組の曲のトラックが `before` にあれば、組の開始位置に、自分のレートで丸めて限度に収めて加え、曲が決まるトラックには
/// その曲のトラックの手の印を写す。 なければ開始位置 0 で、曲が始まるときは前の対応を消す。
pub(crate) fn add_track(
    before: &Document,
    next: &Document,
    registry: &SourceRegistry,
    role: TrackRole,
    source: SourceHash,
    name: String,
) -> Option<Document> {
    let added = next.with_track_added(role, source, name);
    let track = added.tracks().last()?;
    if let Some(song) = started_song(before, registry, track) {
        return Some(added.without_song_map(&song));
    }
    let Some(OriginalGroup::Song(song)) = original_group(&added, registry, track) else {
        return Some(added);
    };
    let Some(start) = group_start(before, registry, &song) else {
        return Some(added);
    };
    let rate = registry.get(&source)?.sample_rate;
    let limit = FrameOffset::limit(rate);
    let mut placed = (**track).clone();
    placed.offset =
        FrameOffset((start.0 * f64::from(rate)).round() as i64).clamp(FrameOffset(-limit.0), limit);
    // 別に用意したボーカルの手の印は数えず、別に用意したボーカルには写さない
    placed.offset_by_hand = own_song(track, registry).is_some()
        && before
            .tracks()
            .iter()
            .any(|other| other.offset_by_hand && own_song(other, registry) == Some(song));
    added.with_track_replaced(placed)
}

/// 組 `group` の全部を、`target` の開始位置補正が `samples` になる量だけ、秒で同じ量ずつ動かし、手の印を付ける。
/// 組の 1 本が限度に当たる量で全部を止める。 `target` の値が変わらない、または組のどれかの音源が登録簿になければ
/// `None`。
pub(crate) fn move_group(
    document: &Document,
    registry: &SourceRegistry,
    group: OriginalGroup,
    target: &Track,
    samples: FrameOffset,
) -> Option<Document> {
    let members = document
        .tracks()
        .iter()
        .filter(|track| original_group(document, registry, track) == Some(group))
        .map(|track| Some((&**track, registry.get(&track.source)?.sample_rate)))
        .collect::<Option<Vec<_>>>()?;
    let target_rate = registry.get(&target.source)?.sample_rate;
    let wanted = (samples.0 as f64 - target.offset.0 as f64) / f64::from(target_rate);
    // 組のどの 1 本も限度を超えない、動く量 (秒) の範囲。 開いたときの実物のレートが保存した値と違うと、開始位置が
    // 限度の外になりうるので、範囲は必ず 0 を含める
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    for &(track, rate) in &members {
        let limit = FrameOffset::limit(rate).0;
        low = low.max(((-limit - track.offset.0) as f64 / f64::from(rate)).min(0.0));
        high = high.min(((limit - track.offset.0) as f64 / f64::from(rate)).max(0.0));
    }
    let delta = wanted.clamp(low, high);
    let moved = |track: &Track, rate: u32| {
        // 量が収まっていれば、渡したトラックは渡された値そのものにする
        let offset = if track.id == target.id && delta == wanted {
            samples
        } else {
            FrameOffset(track.offset.0 + (delta * f64::from(rate)).round() as i64)
        };
        let limit = FrameOffset::limit(rate);
        offset.clamp(FrameOffset(-limit.0), limit)
    };
    if moved(target, target_rate) == target.offset {
        return None;
    }
    let mut next = document.clone();
    for &(track, rate) in &members {
        let mut new = track.clone();
        new.offset = moved(track, rate);
        // 丸めで位置が動かないトラックにも、印は付ける
        new.offset_by_hand |= track.id == target.id || own_song(track, registry).is_some();
        if new != *track {
            next = next.with_track_replaced(new)?;
        }
    }
    Some(next)
}
