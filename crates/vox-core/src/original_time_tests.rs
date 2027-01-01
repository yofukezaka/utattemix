//! オリジナルの時刻と出力時刻の変換のテスト。

use vox_model::{Seconds, SongMap, SongMapPoint, TrackId, TrackRole};

use crate::original_group_tests::{Fixture, fixture, follows, offset_to};
use crate::{Command, original_to_output, output_to_original};

const MIX: TrackRole = TrackRole::OriginalMix;
const VOCAL: TrackRole = TrackRole::OriginalVocal;
const INSTRUMENTAL: TrackRole = TrackRole::OriginalKaraoke;
const COVER: TrackRole = TrackRole::CoverVocal;
const KARAOKE: TrackRole = TrackRole::Karaoke;

const T1: TrackId = TrackId(1);
const T2: TrackId = TrackId(2);
const T3: TrackId = TrackId(3);
const T4: TrackId = TrackId(4);
const T5: TrackId = TrackId(5);
const T6: TrackId = TrackId(6);

fn hash(byte: u8) -> vox_model::SourceHash {
    vox_model::SourceHash([byte; 32])
}

/// 曲 `song` の、カラオケ (音源 9) に合わせた対応 `(10,10) (20,30)`。
fn song_map(song: u8) -> SongMap {
    let points = [(10.0, 10.0), (20.0, 30.0)]
        .map(|(source, mapped)| SongMapPoint {
            source: Seconds(source),
            mapped: Seconds(mapped),
        })
        .to_vec();
    SongMap::new(hash(song), hash(9), points).expect("対応")
}

/// 原曲 (T1)、分離した 2 本 (T2・T3)、別に用意したボーカル (T4)、カラオケ (T5、音源 9)、歌ってみたボーカル (T6)。
/// 組の開始位置は 2 秒、T4 は 3 秒、T6 は 0.5 秒。 48000 Hz。 対応はない。
fn without_map(label: &str) -> Fixture {
    let mut fx = fixture(
        label,
        &[1, 2, 3, 4, 8, 9].map(|byte| (byte, 48000)),
        &[(2, 1), (3, 1)],
        &[
            (MIX, 1),
            (VOCAL, 2),
            (INSTRUMENTAL, 3),
            (VOCAL, 4),
            (KARAOKE, 9),
            (COVER, 4),
        ],
    );
    fx.preset_offsets(&[96_000, 96_000, 96_000, 144_000, 0, 24_000]);
    fx
}

/// `without_map` に、曲 1 の対応を入れたもの。
fn with_map(label: &str) -> Fixture {
    let mut fx = without_map(label);
    fx.set_song_map(1);
    fx
}

impl Fixture {
    /// 対応を直に置く (履歴は空にする)。
    fn set_song_map(&mut self, song: u8) {
        let document = self.document().with_song_map(song_map(song));
        self.session.reset_for_test(document);
    }

    /// カラオケの音源を直に替える (履歴は空にする)。
    fn set_source(&mut self, track: TrackId, byte: u8) {
        let mut replaced = self.track(track);
        replaced.source = hash(byte);
        let document = self
            .document()
            .with_track_replaced(replaced)
            .expect("置き換える");
        self.session.reset_for_test(document);
    }

    fn track(&self, id: TrackId) -> vox_model::Track {
        let found = self.document().tracks().iter().find(|t| t.id == id);
        (**found.expect("トラックがある")).clone()
    }

    fn to_output(&self, track: TrackId, time: f64) -> Option<Seconds> {
        original_to_output(
            self.document(),
            self.session.registry(),
            &self.track(track),
            Seconds(time),
        )
    }

    fn to_original(&self, track: TrackId, output: f64) -> Option<Seconds> {
        output_to_original(
            self.document(),
            self.session.registry(),
            &self.track(track),
            Seconds(output),
        )
    }

    /// 元音源時刻 `time` が出力時刻 `output` になり、逆も成り立つ。
    #[track_caller]
    fn assert_pair(&self, track: TrackId, time: f64, output: f64) {
        assert_eq!(
            self.to_output(track, time),
            Some(Seconds(output)),
            "original_to_output {track:?} {time}"
        );
        assert_eq!(
            self.to_original(track, output),
            Some(Seconds(time)),
            "output_to_original {track:?} {output}"
        );
    }
}

#[test]
fn t10_the_same_moment_of_the_song_reaches_the_same_output_from_every_track_of_the_group() {
    let fx = with_map("ot-four");
    for (track, time) in [(T1, 15.0), (T2, 15.0), (T3, 15.0), (T4, 14.0)] {
        fx.assert_pair(track, time, 22.0);
    }
}

#[test]
fn t10_the_points_and_the_slopes_beyond_them() {
    let fx = with_map("ot-points");
    // 原曲の時刻と出力時刻。 最初の点、最後の点と、その外
    for (time, output) in [(5.0, 2.0), (10.0, 12.0), (20.0, 32.0), (25.0, 42.0)] {
        fx.assert_pair(T1, time, output);
        // 別に用意したボーカルは、組より 1 秒後ろ
        fx.assert_pair(T4, time - 1.0, output);
    }
}

#[test]
fn t10_without_a_map_to_apply_the_result_is_the_audible_position() {
    let fx = without_map("ot-no-map");
    fx.assert_pair(T1, 15.0, 17.0);
    fx.assert_pair(T4, 14.0, 17.0);

    // 違う曲の対応は当たらない
    let mut fx = without_map("ot-other-song");
    fx.set_song_map(6);
    fx.assert_pair(T1, 15.0, 17.0);

    // 連動がオフのボーカル
    let mut fx = with_map("ot-off");
    fx.must_apply(follows(T4, false));
    fx.assert_pair(T4, 14.0, 17.0);
    fx.assert_pair(T1, 15.0, 22.0);

    // カラオケの音源が違う。 同じ音源に戻すと、また当たる
    let mut fx = with_map("ot-other-karaoke");
    fx.set_source(T5, 8);
    fx.assert_pair(T1, 15.0, 17.0);
    fx.set_source(T5, 9);
    fx.assert_pair(T1, 15.0, 22.0);

    // カラオケがない
    let mut fx = with_map("ot-no-karaoke");
    fx.must_apply(Command::RemoveTrack { track: T5 });
    fx.assert_pair(T1, 15.0, 17.0);

    // 組に入らない歌ってみたボーカルとカラオケ
    let fx = with_map("ot-others");
    fx.assert_pair(T6, 15.0, 15.5);
    fx.assert_pair(T5, 15.0, 15.0);
}

#[test]
fn t10_only_the_first_karaoke_decides_whether_the_map_applies() {
    for (first, second, output) in [(8, 9, 15.0), (9, 8, 20.0)] {
        let mut fx = fixture(
            "ot-two-karaoke",
            &[1, 8, 9].map(|byte| (byte, 48000)),
            &[],
            &[(MIX, 1), (KARAOKE, first), (KARAOKE, second)],
        );
        fx.set_song_map(1);
        fx.assert_pair(T1, 15.0, output);
    }
}

#[test]
fn t10_moving_the_group_shifts_the_output_of_every_track_by_the_same_seconds() {
    let mut fx = with_map("ot-move");
    fx.must_apply(offset_to(T1, 144_000));
    for (track, time) in [(T1, 15.0), (T2, 15.0), (T3, 15.0), (T4, 14.0)] {
        fx.assert_pair(track, time, 23.0);
    }
}

#[test]
fn t10_an_unregistered_source_has_no_position() {
    let fx = fixture("ot-unregistered", &[], &[], &[(MIX, 1), (COVER, 4)]);
    for track in [T1, T2] {
        assert_eq!(fx.to_output(track, 1.0), None, "{track:?}");
        assert_eq!(fx.to_original(track, 1.0), None, "{track:?}");
    }
}
