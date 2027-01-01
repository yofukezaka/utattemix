//! 分離の結果のドキュメントへの反映 (f226)。 前の結果の見分けも、ここで決める。

use vox_model::{Document, SourceHash, Track, TrackId, TrackRole};

use crate::original_group::is_prepared_original_vocal;
use crate::registry::SourceRegistry;

/// 音源の印の分離元が `original` で、役割が `role` のトラック。
pub fn separated_tracks<'d>(
    document: &'d Document,
    registry: &SourceRegistry,
    original: &SourceHash,
    role: TrackRole,
) -> Vec<&'d Track> {
    document
        .tracks()
        .iter()
        .map(|track| &**track)
        .filter(|track| {
            track.role == role
                && registry
                    .get(&track.source)
                    .and_then(|source| source.generated.as_ref())
                    .is_some_and(|mark| mark.from == *original)
        })
        .collect()
}

/// 分離の反映で、オリジナルボーカルのトラックの音源がどう変わったか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VocalChange {
    /// 加わった。
    Added,
    /// 音源が替わった。 `from` は前の音源。
    Replaced { from: SourceHash },
    /// 変わらない。
    Unchanged,
}

/// 分離の結果のボーカルを使う、オリジナルボーカルのトラックと、その変わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeparatedVocal {
    pub track: TrackId,
    pub change: VocalChange,
}

/// 反映の後の版 `after` の、音源が `vocals` のオリジナルボーカルのトラックごとの、反映の前の版 `before` からの
/// 変わり方 (ドキュメントの順)。
pub(crate) fn separated_vocals(
    before: &Document,
    after: &Document,
    vocals: &SourceHash,
) -> Vec<SeparatedVocal> {
    after
        .tracks()
        .iter()
        .filter(|track| track.role == TrackRole::OriginalVocal && track.source == *vocals)
        .map(|track| {
            let change = match before.tracks().iter().find(|old| old.id == track.id) {
                None => VocalChange::Added,
                Some(old) if old.source != track.source => {
                    VocalChange::Replaced { from: old.source }
                }
                Some(_) => VocalChange::Unchanged,
            };
            SeparatedVocal {
                track: track.id,
                change,
            }
        })
        .collect()
}

/// 分離で作ったものではないオリジナルボーカルのトラックがあるか。
pub fn has_prepared_original_vocal(document: &Document, registry: &SourceRegistry) -> bool {
    document
        .tracks()
        .iter()
        .any(|track| is_prepared_original_vocal(track, registry))
}

/// トラックの音源が、分離で作ったものではないか。 印のない音源 (登録のない音源を含む) を別に用意したものとする。
pub(crate) fn is_prepared(track: &Track, registry: &SourceRegistry) -> bool {
    registry
        .get(&track.source)
        .is_none_or(|source| source.generated.is_none())
}

/// `Command::ApplySeparation` の適用。 変わるトラックがなければ `None`。
pub(crate) fn apply_separation(
    document: &Document,
    registry: &SourceRegistry,
    track: TrackId,
    source: SourceHash,
    vocals: SourceHash,
    instrumental: SourceHash,
) -> Option<Document> {
    let original = document
        .tracks()
        .iter()
        .find(|t| t.id == track && t.source == source && t.role == TrackRole::OriginalMix)?;
    registry.get(&vocals)?;
    registry.get(&instrumental)?;

    let results = [
        (TrackRole::OriginalVocal, vocals, "（ボーカル）"),
        (TrackRole::OriginalKaraoke, instrumental, "（カラオケ）"),
    ];
    let mut next = document.clone();
    let mut changed = false;
    for (role, result, suffix) in results {
        let previous = separated_tracks(document, registry, &source, role);
        if previous.is_empty() {
            next = next.with_track_added(role, result, format!("{}{suffix}", original.name));
            let mut added = (**next.tracks().last()?).clone();
            added.offset = original.offset;
            next = next.with_track_replaced(added)?;
            changed = true;
        }
        for old in previous.into_iter().filter(|old| old.source != result) {
            let mut replaced = old.clone();
            replaced.source = result;
            next = next.with_track_replaced(replaced)?;
            changed = true;
        }
    }
    changed.then_some(next)
}
