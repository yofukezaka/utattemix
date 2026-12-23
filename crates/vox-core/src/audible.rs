//! 音が出るトラックの判定。 再生の `rebuild` と書き出しで共有する。

use std::sync::Arc;

use vox_model::Track;

/// 音が出るトラックか (ソロが 1 つでもあれば、ソロでミュートでないトラック。 なければ、ミュートでないトラック) を返す関数。
pub(crate) fn audible_in(tracks: &[Arc<Track>]) -> impl Fn(&Track) -> bool + use<> {
    let any_solo = tracks.iter().any(|track| track.solo);
    move |track: &Track| (!any_solo || track.solo) && !track.mute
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
            key: TrackKey::default(),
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
}
