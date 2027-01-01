//! 曲の位置合わせを試した結果の置き場所のテスト。

use std::sync::Arc;

use vox_model::{
    Document, Seconds, SongAlignmentFound, SongAlignmentRecord, SourceHash, TrackRole,
};

use crate::song_alignment_store::SongAlignmentStore;
use crate::test_support::{TestRegistry, mark_source_from, registry_with};

fn hash(byte: u8) -> SourceHash {
    SourceHash([byte; 32])
}

fn record(song: u8, original: f64) -> SongAlignmentRecord {
    SongAlignmentRecord {
        song: hash(song),
        karaoke: hash(9),
        original: Seconds(original),
        found: Some(SongAlignmentFound {
            position: Seconds(0.25),
            partial: true,
            tempo_differs: false,
        }),
    }
}

/// 音源 1〜5 を持つ登録簿。 音源 5 は音源 4 の曲から分離した印を持つ。
fn registry(label: &str) -> TestRegistry {
    let sources: Vec<(u8, u32, u64)> = (1..=5).map(|byte| (byte, 48000, 10)).collect();
    let mut registry = registry_with(label, &sources);
    mark_source_from(&mut registry.registry, 5, 4);
    registry
}

fn version(tracks: &[(TrackRole, u8)]) -> Arc<Document> {
    Arc::new(
        tracks
            .iter()
            .fold(Document::new(), |document, &(role, byte)| {
                document.with_track_added(role, hash(byte), "t".to_string())
            }),
    )
}

#[test]
fn set_replaces_the_result_of_the_same_song_and_remove_drops_it() {
    let mut store = SongAlignmentStore::default();
    store.set(record(1, 1.0));
    store.set(record(2, 2.0));
    store.set(record(1, 3.0));
    assert_eq!(store.get(&hash(1)), Some(&record(1, 3.0)));
    assert_eq!(store.get(&hash(2)), Some(&record(2, 2.0)));
    store.remove(&hash(1));
    assert_eq!(store.get(&hash(1)), None);
    assert_eq!(store.get(&hash(2)), Some(&record(2, 2.0)));
}

#[test]
fn from_load_keeps_every_result() {
    let store = SongAlignmentStore::from_load(vec![record(2, 2.0), record(1, 1.0)]);
    assert_eq!(store.get(&hash(1)), Some(&record(1, 1.0)));
    assert_eq!(store.get(&hash(2)), Some(&record(2, 2.0)));
}

#[test]
fn referenced_by_returns_the_songs_of_every_version_in_hash_order() {
    let registry = registry("song-store-referenced");
    let store = SongAlignmentStore::from_load(vec![
        record(4, 4.0),
        record(3, 3.0),
        record(2, 2.0),
        record(1, 1.0),
    ]);
    // 曲 1 は最初の版だけ、曲 2 は Redo の側の版だけ、曲 4 は分離した 1 本だけ。 曲 3 はカラオケと歌ってみた
    // ボーカルの音源なので、どの版にもない
    let versions = [
        version(&[(TrackRole::OriginalMix, 1)]),
        version(&[
            (TrackRole::Karaoke, 3),
            (TrackRole::CoverVocal, 3),
            (TrackRole::OriginalVocal, 5),
        ]),
        version(&[(TrackRole::OriginalMix, 2)]),
    ];
    assert_eq!(
        store.referenced_by(&versions, &registry.registry),
        [record(1, 1.0), record(2, 2.0), record(4, 4.0)]
    );
    assert_eq!(
        store.referenced_by(&versions[1..2], &registry.registry),
        [record(4, 4.0)]
    );
}
