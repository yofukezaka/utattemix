//! 音が出るトラックの判定。 再生の `rebuild` と書き出しで共有する。

use std::sync::Arc;

use vox_model::{Document, Track};

/// 音が出るトラックか (ソロが 1 つでもあれば、ソロでミュートでないトラック。 なければ、ミュートでないトラック) を返す関数。
pub(crate) fn audible_in(tracks: &[Arc<Track>]) -> impl Fn(&Track) -> bool + use<> {
    let any_solo = tracks.iter().any(|track| track.solo);
    move |track: &Track| (!any_solo || track.solo) && !track.mute
}

/// 書き出しの対象のトラック。 オリジナルのトラック (`TrackRole::is_original`) を除いたもの (ドキュメントの順)。
/// 書き出しは、この列だけに `audible_in` を当てる。 当ててから除くと、オリジナルのソロで全部が無音になる。
pub(crate) fn export_tracks(document: &Document) -> Vec<Arc<Track>> {
    document
        .tracks()
        .iter()
        .filter(|track| !track.role.is_original())
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use vox_model::{FrameCount, FrameOffset, SourceHash, TrackId, TrackKey, TrackRole};

    use super::*;

    /// (ミュート, ソロ) の並びと、トラックごとの音が出るか。
    type Case = (&'static [(bool, bool)], &'static [bool]);

    fn track(mute: bool, solo: bool) -> Track {
        Track {
            id: TrackId(1),
            role: TrackRole::Karaoke,
            source: SourceHash([1; 32]),
            name: String::new(),
            volume_db: 0.0,
            pan: 0.0,
            fade_in: FrameCount(0),
            fade_out: FrameCount(0),
            mute,
            solo,
            visible: true,
            offset: FrameOffset(0),
            offset_by_hand: false,
            follows_original: true,
            key: TrackKey::default(),
            note_matches: Default::default(),
            analysis: None,
        }
    }

    #[test]
    fn audible_follows_mute_and_solo() {
        let cases: [Case; 4] = [
            (&[(false, false), (true, false)], &[true, false]),
            (&[(false, false), (false, true)], &[false, true]),
            (&[(false, false), (true, true)], &[false, false]),
            (
                &[(false, true), (true, true), (false, true)],
                &[true, false, true],
            ),
        ];
        for (settings, expected) in cases {
            let tracks: Vec<Arc<Track>> = settings
                .iter()
                .map(|&(mute, solo)| Arc::new(track(mute, solo)))
                .collect();
            let audible = audible_in(&tracks);

            let actual: Vec<bool> = tracks.iter().map(|track| audible(track)).collect();

            assert_eq!(actual, expected, "{settings:?}");
        }
    }

    #[test]
    fn export_tracks_drop_the_original_roles_and_keep_the_order() {
        let roles = [
            TrackRole::CoverVocal,
            TrackRole::OriginalMix,
            TrackRole::Karaoke,
            TrackRole::OriginalVocal,
            TrackRole::OriginalKaraoke,
            TrackRole::CoverVocal,
        ];
        let mut document = Document::new();
        for (index, role) in (1..).zip(roles) {
            document = document.with_track_added(role, SourceHash([index; 32]), String::new());
        }

        let ids: Vec<TrackId> = export_tracks(&document)
            .iter()
            .map(|track| track.id)
            .collect();

        assert_eq!(ids, [TrackId(1), TrackId(3), TrackId(6)]);
    }
}
