//! オリジナルの組の決まりと、組を動かす操作、手の印、連動のオンとオフのテスト。

use std::sync::Arc;

use vox_io::PcmPins;
use vox_model::{
    Document, FrameCount, FrameOffset, GeneratedFrom, Seconds, SongAlignmentRecord, SongMap,
    SongMapPoint, Source, SourceHash, Track, TrackId, TrackRole,
};

use crate::registry::MissingKind;
use crate::test_support::{TempDir, config, example_analysis, mark_source_from, silent_source};
use crate::{
    Command, OriginalGroup, Session, group_start, is_prepared_original_vocal, original_group,
};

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

fn hash(byte: u8) -> SourceHash {
    SourceHash([byte; 32])
}

pub(crate) struct Fixture {
    // セッション (メモリマップを持つ) を、一時フォルダより先に解放する
    pub(crate) session: Session,
    tmp: TempDir,
}

/// `sources` は (音源の番号, サンプルレート)、`marks` は (分離の印を付ける音源, 分離元)、`tracks` は (役割, 音源)。
/// トラックの識別子は、順に 1 から。 履歴は空。
pub(crate) fn fixture(
    label: &str,
    sources: &[(u8, u32)],
    marks: &[(u8, u8)],
    tracks: &[(TrackRole, u8)],
) -> Fixture {
    let tmp = TempDir::new(label);
    let mut session = Session::new(config(tmp.cache_dir()));
    for &(byte, rate) in sources {
        let (source, pcm, peaks) = silent_source(&tmp, byte, rate, 1000);
        session.registry_mut_for_test().register(source, pcm, peaks);
    }
    for &(byte, from) in marks {
        mark_source_from(session.registry_mut_for_test(), byte, from);
    }
    let document = tracks
        .iter()
        .fold(Document::new(), |document, &(role, byte)| {
            document.with_track_added(role, hash(byte), "t".to_string())
        });
    session.reset_for_test(document);
    Fixture { session, tmp }
}

/// 原曲 (T1、音源 1)、分離したボーカル (T2、音源 2) とオリジナルカラオケ (T3、音源 3)、別に用意したボーカル
/// (T4、音源 4)。 すべて 48000 Hz。
fn one_song(label: &str) -> Fixture {
    fixture(
        label,
        &[(1, 48000), (2, 48000), (3, 48000), (4, 48000)],
        &[(2, 1), (3, 1)],
        &[(MIX, 1), (VOCAL, 2), (INSTRUMENTAL, 3), (VOCAL, 4)],
    )
}

/// `one_song` に、原曲 (T5、音源 5) と、その分離した 2 本 (T6・T7、音源 6・7) を足したもの。
fn two_songs(label: &str) -> Fixture {
    fixture(
        label,
        &[1, 2, 3, 4, 5, 6, 7].map(|byte| (byte, 48000)),
        &[(2, 1), (3, 1), (6, 5), (7, 5)],
        &[
            (MIX, 1),
            (VOCAL, 2),
            (INSTRUMENTAL, 3),
            (VOCAL, 4),
            (MIX, 5),
            (VOCAL, 6),
            (INSTRUMENTAL, 7),
        ],
    )
}

pub(crate) fn offset_to(track: TrackId, samples: i64) -> Command {
    Command::SetOffset {
        track,
        samples: FrameOffset(samples),
    }
}

pub(crate) fn follows(track: TrackId, on: bool) -> Command {
    Command::SetFollowsOriginal { track, on }
}

impl Fixture {
    pub(crate) fn document(&self) -> &Document {
        self.session.document()
    }

    /// トラックの順の、開始位置補正。
    pub(crate) fn offsets(&self) -> Vec<i64> {
        self.document()
            .tracks()
            .iter()
            .map(|t| t.offset.0)
            .collect()
    }

    /// トラックの順の、手の印。
    pub(crate) fn marks(&self) -> Vec<bool> {
        self.document()
            .tracks()
            .iter()
            .map(|t| t.offset_by_hand)
            .collect()
    }

    pub(crate) fn history(&self) -> usize {
        self.session.history_len()
    }

    fn group(&self, track: TrackId) -> Option<OriginalGroup> {
        let found = self
            .document()
            .tracks()
            .iter()
            .find(|t| t.id == track)
            .expect("トラックがある");
        original_group(self.document(), self.session.registry(), found)
    }

    fn start(&self, song: u8) -> Option<Seconds> {
        group_start(self.document(), self.session.registry(), &hash(song))
    }

    /// 開始位置補正を直に置く (履歴は空にする)。
    pub(crate) fn preset_offsets(&mut self, offsets: &[i64]) {
        let mut document = self.document().clone();
        let tracks = document.tracks().to_vec();
        assert_eq!(tracks.len(), offsets.len());
        for (track, &offset) in tracks.iter().zip(offsets) {
            let mut track = (**track).clone();
            track.offset = FrameOffset(offset);
            document = document.with_track_replaced(track).expect("置き換える");
        }
        self.session.reset_for_test(document);
    }

    pub(crate) fn apply(&mut self, command: Command) -> bool {
        self.session.apply(command)
    }

    /// 適用して、版が変わったことを確かめる。
    pub(crate) fn must_apply(&mut self, command: Command) {
        let label = format!("{command:?}");
        assert!(
            self.session.apply(command),
            "{label} はドキュメントを変える"
        );
    }

    /// 適用できない (版が変わらない) ことを確かめる。
    fn refused(&self, command: Command) -> bool {
        command
            .apply_to(self.document(), self.session.registry())
            .is_none()
    }
}

// ---- 組の決まり ----

#[test]
fn t0_the_group_of_each_track_follows_the_table() {
    let fx = fixture(
        "og-table",
        &[(1, 48000), (2, 48000), (3, 48000), (4, 48000)],
        &[(2, 1), (3, 1)],
        &[
            (MIX, 1),
            (VOCAL, 2),
            (INSTRUMENTAL, 3),
            (VOCAL, 4),
            (INSTRUMENTAL, 4),
            (COVER, 2),
            (KARAOKE, 3),
        ],
    );
    let song = Some(OriginalGroup::Song(hash(1)));
    assert_eq!(fx.group(T1), song);
    assert_eq!(fx.group(T2), song);
    assert_eq!(fx.group(T3), song);
    assert_eq!(fx.group(T4), song);
    // 分離の印のないオリジナルカラオケは単独
    assert_eq!(fx.group(T5), Some(OriginalGroup::Single(T5)));
    // 役割がオリジナルでなければ、分離の印があっても組はない
    assert_eq!(fx.group(TrackId(6)), None);
    assert_eq!(fx.group(TrackId(7)), None);
}

#[test]
fn t0_a_marked_source_joins_its_origin_as_a_vocal_and_its_own_song_as_a_mix() {
    let fx = fixture(
        "og-marked-roles",
        &[(1, 48000), (2, 48000)],
        &[(2, 1)],
        &[(VOCAL, 2), (MIX, 2)],
    );
    assert_eq!(fx.group(T1), Some(OriginalGroup::Song(hash(1))));
    assert_eq!(fx.group(T2), Some(OriginalGroup::Song(hash(2))));
}

#[test]
fn t0_a_prepared_vocal_joins_the_topmost_song_and_is_single_without_one() {
    let fx = fixture(
        "og-topmost",
        &[(1, 48000), (2, 48000), (3, 48000), (4, 48000)],
        &[(2, 1)],
        &[(VOCAL, 4), (MIX, 3), (VOCAL, 2)],
    );
    assert_eq!(fx.group(T1), Some(OriginalGroup::Song(hash(3))));
    // 分離した 1 本が原曲より上なら、その分離元の曲
    let fx = fixture(
        "og-topmost-separated",
        &[(1, 48000), (2, 48000), (3, 48000), (4, 48000)],
        &[(2, 1)],
        &[(VOCAL, 2), (MIX, 3), (VOCAL, 4)],
    );
    assert_eq!(fx.group(T3), Some(OriginalGroup::Song(hash(1))));
    let fx = fixture("og-no-song", &[(4, 48000)], &[], &[(VOCAL, 4)]);
    assert_eq!(fx.group(T1), Some(OriginalGroup::Single(T1)));
}

#[test]
fn t0_the_group_start_is_that_of_the_topmost_mix_then_of_the_topmost_separated_track() {
    let mut fx = fixture(
        "og-start",
        &[(1, 48000), (2, 44100), (3, 48000), (4, 48000)],
        &[(2, 1), (3, 1)],
        &[
            (VOCAL, 2),
            (INSTRUMENTAL, 3),
            (VOCAL, 4),
            (MIX, 1),
            (MIX, 1),
        ],
    );
    fx.preset_offsets(&[22_050, 96_000, 1, 24_000, 48_000]);
    // 原曲のうち一覧で一番上 (24000 / 48000 Hz)
    assert_eq!(fx.start(1), Some(Seconds(0.5)));
    fx.must_apply(Command::RemoveTrack { track: T4 });
    fx.must_apply(Command::RemoveTrack { track: T5 });
    // 原曲がなければ、分離の印のあるもののうち一番上 (22050 / 44100 Hz)
    assert_eq!(fx.start(1), Some(Seconds(0.5)));
    fx.must_apply(Command::RemoveTrack { track: T1 });
    assert_eq!(fx.start(1), Some(Seconds(2.0)));
    // 別に用意したボーカルだけでは、曲のトラックがない
    fx.must_apply(Command::RemoveTrack { track: T2 });
    assert_eq!(fx.start(1), None);
}

#[test]
fn t0_only_an_unmarked_original_vocal_is_a_prepared_vocal() {
    let fx = fixture(
        "og-prepared",
        &[(2, 48000), (4, 48000)],
        &[(2, 1)],
        &[
            (VOCAL, 4),
            (VOCAL, 2),
            (MIX, 4),
            (INSTRUMENTAL, 4),
            (COVER, 4),
        ],
    );
    let prepared: Vec<bool> = fx
        .document()
        .tracks()
        .iter()
        .map(|track| is_prepared_original_vocal(track, fx.session.registry()))
        .collect();
    assert_eq!(prepared, [true, false, false, false, false]);
}

// ---- T1: 組を動かす ----

#[test]
fn t1_moving_any_track_of_the_group_moves_all_and_one_undo_takes_them_back() {
    for track in [T1, T2, T3, T4] {
        let mut fx = one_song("og-move-all");
        fx.must_apply(offset_to(track, 480));
        assert_eq!(fx.offsets(), [480; 4], "{track:?}");
        assert_eq!(fx.history(), 1, "{track:?}");
        assert!(fx.session.undo());
        assert_eq!(fx.offsets(), [0; 4], "{track:?}");
        assert_eq!(fx.history(), 0, "{track:?}");
    }
}

#[test]
fn t1_missing_hidden_and_unmuted_tracks_move_too() {
    let mut fx = fixture(
        "og-move-states",
        &[(1, 48000), (2, 48000)],
        &[(2, 1)],
        &[(MIX, 1), (VOCAL, 2), (INSTRUMENTAL, 3)],
    );
    // 音源 3 は、分離の印のある参照切れ
    let path = fx.tmp.path().join("gone.wav");
    let pin = Arc::new(PcmPins::new()).pin(&fx.tmp.cache_dir(), hash(3));
    fx.session.registry_mut_for_test().register_missing(
        Source {
            hash: hash(3),
            path: path.clone(),
            sample_rate: 48000,
            channels: 1,
            frames: FrameCount(1000),
            generated: Some(GeneratedFrom {
                from: hash(1),
                model: "test-model".to_string(),
            }),
        },
        MissingKind::NotFound { path },
        pin,
    );
    fx.must_apply(Command::SetVisible {
        track: T2,
        visible: false,
    });
    fx.must_apply(Command::SetMute {
        track: T1,
        on: false,
    });
    fx.must_apply(offset_to(T1, 480));
    assert_eq!(fx.offsets(), [480; 3]);
}

#[test]
fn t1_tracks_of_different_rates_move_by_the_same_seconds() {
    let rates = |label| {
        fixture(
            label,
            &[(1, 48000), (2, 44100)],
            &[(2, 1)],
            &[(MIX, 1), (VOCAL, 2)],
        )
    };
    let mut fx = rates("og-rate-mix");
    fx.must_apply(offset_to(T1, 480));
    assert_eq!(fx.offsets(), [480, 441]);
    let mut fx = rates("og-rate-vocal");
    fx.must_apply(offset_to(T2, 441));
    assert_eq!(fx.offsets(), [480, 441]);
    // 1 / 48000 秒は 44100 Hz で 0.92 サンプル
    let mut fx = rates("og-rate-one");
    fx.must_apply(offset_to(T1, 1));
    assert_eq!(fx.offsets(), [1, 1]);
}

#[test]
fn t4_a_track_whose_move_rounds_to_zero_stays_and_one_undo_takes_the_rest_back() {
    let mut fx = fixture(
        "og-rate-zero",
        &[(1, 96000), (2, 44100)],
        &[(2, 1)],
        &[(MIX, 1), (VOCAL, 2)],
    );
    // 1 / 96000 秒は 44100 Hz で 0.46 サンプル
    fx.must_apply(offset_to(T1, 1));
    assert_eq!(fx.offsets(), [1, 0]);
    assert_eq!(fx.marks(), [true, true]);
    assert_eq!(fx.history(), 1);
    // すでに印があって動かないトラックがあっても、残りは動く
    fx.must_apply(offset_to(T1, 2));
    assert_eq!(fx.offsets(), [2, 0]);
    assert_eq!(fx.history(), 2);
    assert!(fx.session.undo());
    assert!(fx.session.undo());
    assert_eq!(fx.offsets(), [0, 0]);
    assert_eq!(fx.marks(), [false, false]);
}

#[test]
fn t1_moving_the_group_keeps_the_phrases_and_the_other_settings() {
    let mut fx = one_song("og-keeps");
    let mut document = fx.document().clone();
    for track in document.tracks().to_vec() {
        let mut track = (*track).clone();
        track.name = format!("name-{}", track.id.0);
        track.volume_db = -6.0;
        track.pan = 0.5;
        track.fade_in = FrameCount(1);
        track.fade_out = FrameCount(2);
        track.mute = false;
        track.solo = true;
        track.visible = false;
        if track.role == VOCAL {
            track.analysis = Some(example_analysis());
        }
        document = document.with_track_replaced(track).expect("置き換える");
    }
    fx.session.reset_for_test(document);
    let before = fx.document().tracks().to_vec();

    fx.must_apply(offset_to(T1, 480));

    let marks = [true, true, true, false];
    for ((old, new), mark) in before.iter().zip(fx.document().tracks()).zip(marks) {
        let expected = Track {
            offset: FrameOffset(480),
            offset_by_hand: mark,
            ..(**old).clone()
        };
        assert_eq!(**new, expected);
        let phrases = |track: &Track| {
            track
                .analysis
                .as_ref()
                .map_or_else(Vec::new, |analysis| analysis.phrases.clone())
        };
        let (old, new) = (phrases(old), phrases(new));
        assert_eq!(new.len(), old.len());
        assert!(old.iter().zip(&new).all(|(a, b)| Arc::ptr_eq(a, b)));
    }
}

// ---- T2: どの組が動くか ----

#[test]
fn t2_each_song_moves_alone_and_the_prepared_vocal_moves_with_the_topmost() {
    let mut fx = two_songs("og-two-songs");
    fx.must_apply(offset_to(T5, 480));
    assert_eq!(fx.offsets(), [0, 0, 0, 0, 480, 480, 480]);
    fx.must_apply(offset_to(T1, 100));
    assert_eq!(fx.offsets(), [100, 100, 100, 100, 480, 480, 480]);
    fx.must_apply(offset_to(T4, 200));
    assert_eq!(fx.offsets(), [200, 200, 200, 200, 480, 480, 480]);
}

#[test]
fn t2_two_prepared_vocals_without_a_song_move_alone() {
    let mut fx = fixture(
        "og-two-vocals",
        &[(4, 48000), (5, 48000)],
        &[],
        &[(VOCAL, 4), (VOCAL, 5)],
    );
    fx.must_apply(offset_to(T1, 480));
    assert_eq!(fx.offsets(), [480, 0]);
    fx.must_apply(offset_to(T2, 100));
    assert_eq!(fx.offsets(), [480, 100]);
}

#[test]
fn t2_two_tracks_of_the_same_mix_source_move_together() {
    let mut fx = fixture("og-same-mix", &[(1, 48000)], &[], &[(MIX, 1), (MIX, 1)]);
    fx.must_apply(offset_to(T2, 480));
    assert_eq!(fx.offsets(), [480, 480]);
}

#[test]
fn t2_without_the_mix_the_separated_tracks_and_the_vocal_stay_one_group() {
    let mut fx = one_song("og-no-mix");
    fx.must_apply(Command::RemoveTrack { track: T1 });
    fx.must_apply(offset_to(T2, 480));
    assert_eq!(fx.offsets(), [480; 3]);
}

#[test]
fn t2_after_removing_the_first_song_the_vocal_moves_with_the_next_one() {
    let mut fx = two_songs("og-remove-song");
    fx.must_apply(offset_to(T1, 100));
    for track in [T1, T2, T3] {
        fx.must_apply(Command::RemoveTrack { track });
    }
    // 消した時点では、位置は変わらない
    assert_eq!(fx.offsets(), [100, 0, 0, 0]);
    fx.must_apply(offset_to(T5, 480));
    assert_eq!(fx.offsets(), [580, 480, 480, 480]);
}

#[test]
fn t2_marking_a_source_later_moves_nothing_until_the_next_change() {
    let mut fx = fixture(
        "og-mark-later",
        &[(1, 48000), (2, 48000), (3, 48000)],
        &[],
        &[(MIX, 3), (MIX, 1), (VOCAL, 2)],
    );
    let before = Arc::clone(fx.session.document());
    mark_source_from(fx.session.registry_mut_for_test(), 2, 1);
    assert!(Arc::ptr_eq(&before, fx.session.document()));
    assert_eq!(fx.history(), 0);
    // 印の後は、分離元の曲の組になる
    fx.must_apply(offset_to(T2, 480));
    assert_eq!(fx.offsets(), [0, 480, 480]);
}

// ---- T3: 組でないトラック ----

#[test]
fn t3_cover_vocals_and_karaoke_move_no_original_track() {
    let mut fx = fixture(
        "og-others",
        &[(1, 48000), (2, 48000), (3, 48000)],
        &[(2, 1), (3, 1)],
        &[(MIX, 1), (VOCAL, 2), (COVER, 2), (KARAOKE, 3)],
    );
    fx.must_apply(offset_to(T3, 100));
    assert_eq!(fx.offsets(), [0, 0, 100, 0]);
    assert_eq!(fx.marks(), [false, false, true, false]);
    fx.must_apply(offset_to(T4, 200));
    assert_eq!(fx.offsets(), [0, 0, 100, 200]);
    assert_eq!(fx.marks(), [false, false, true, false]);
}

#[test]
fn t3_a_marked_source_used_as_the_mix_moves_as_its_own_song() {
    let mut fx = fixture(
        "og-marked-mix",
        &[(1, 48000), (2, 48000)],
        &[(2, 1)],
        &[(MIX, 1), (MIX, 2)],
    );
    fx.must_apply(offset_to(T2, 480));
    assert_eq!(fx.offsets(), [0, 480]);
    assert_eq!(fx.marks(), [false, true]);
}

// ---- T4: 限度 ----

#[test]
fn t4_the_whole_group_stops_at_the_limit_of_one_track() {
    // 48000 Hz の限度は 3600 秒 = 172800000 サンプル
    for (start, target, samples, end) in [
        ([172_799_999, 0], T2, 10, [172_800_000, 1]),
        ([172_799_999, 0], T1, 172_800_009, [172_800_000, 1]),
        ([-172_799_999, 0], T2, -10, [-172_800_000, -1]),
        ([-172_799_999, 0], T1, -172_800_009, [-172_800_000, -1]),
    ] {
        let mut fx = fixture(
            "og-limit",
            &[(1, 48000), (2, 48000)],
            &[(2, 1)],
            &[(MIX, 1), (VOCAL, 2)],
        );
        fx.preset_offsets(&start);
        fx.must_apply(offset_to(target, samples));
        assert_eq!(fx.offsets(), end, "{start:?} {target:?} {samples}");
    }
}

#[test]
fn t4_moving_further_at_the_limit_changes_no_offset_mark_or_history() {
    for (start, beyond) in [([172_800_000, 1], 11), ([-172_800_000, -1], -11)] {
        let mut fx = fixture(
            "og-at-limit",
            &[(1, 48000), (2, 48000)],
            &[(2, 1)],
            &[(MIX, 1), (VOCAL, 2)],
        );
        fx.preset_offsets(&start);
        assert!(!fx.apply(offset_to(T2, beyond)), "{start:?}");
        assert_eq!(fx.offsets(), start);
        assert_eq!(fx.marks(), [false, false]);
        assert_eq!(fx.history(), 0);
    }
}

#[test]
fn t4_the_limit_is_compared_in_seconds_across_rates() {
    let mut fx = fixture(
        "og-limit-rates",
        &[(1, 48000), (2, 44100)],
        &[(2, 1)],
        &[(MIX, 1), (VOCAL, 2)],
    );
    // 44100 Hz の限度は 158760000 サンプル
    fx.preset_offsets(&[0, 158_759_999]);
    fx.must_apply(offset_to(T1, 10));
    assert_eq!(fx.offsets(), [1, 158_760_000]);
}

#[test]
fn t4_tracks_that_are_not_aligned_move_as_they_are() {
    let mut fx = fixture(
        "og-unaligned",
        &[(1, 48000), (2, 48000)],
        &[(2, 1)],
        &[(MIX, 1), (VOCAL, 2)],
    );
    fx.preset_offsets(&[100, 250]);
    fx.must_apply(offset_to(T2, 300));
    assert_eq!(fx.offsets(), [150, 300]);
}

#[test]
fn t4_a_group_with_an_unregistered_source_does_not_move() {
    let fx = fixture(
        "og-unregistered",
        &[(1, 48000)],
        &[],
        &[(MIX, 1), (VOCAL, 9)],
    );
    assert!(fx.refused(offset_to(T1, 480)));
}

#[test]
fn t4_a_track_already_outside_the_limit_can_be_moved_without_a_panic() {
    // 48000 Hz の限度は 172800000 サンプル。 開いたときの実物のレートが保存した値と違うと、限度の外になりうる。
    // (始めの位置、動かすトラック、渡す値、版が変わるか、後の位置)
    for (start, target, samples, changed, end) in [
        ([400_000_000, 0], T1, 400_000_010, true, [172_800_000, 0]),
        ([400_000_000, 0], T1, 399_999_990, true, [172_800_000, -10]),
        ([400_000_000, 0], T2, 10, false, [400_000_000, 0]),
        ([400_000_000, 0], T2, -10, true, [172_800_000, -10]),
        ([-400_000_000, 0], T1, -400_000_010, true, [-172_800_000, 0]),
        (
            [-400_000_000, 0],
            T1,
            -399_999_990,
            true,
            [-172_800_000, 10],
        ),
        ([-400_000_000, 0], T2, -10, false, [-400_000_000, 0]),
        ([-400_000_000, 0], T2, 10, true, [-172_800_000, 10]),
    ] {
        let mut fx = fixture(
            "og-outside-limit",
            &[(1, 48000), (2, 48000)],
            &[(2, 1)],
            &[(MIX, 1), (VOCAL, 2)],
        );
        fx.preset_offsets(&start);
        let case = format!("{start:?} {target:?} {samples}");
        assert_eq!(fx.apply(offset_to(target, samples)), changed, "{case}");
        assert_eq!(fx.offsets(), end, "{case}");
    }
}

// ---- T5: 連動のオンとオフ ----

#[test]
fn t5_a_vocal_that_does_not_follow_moves_alone_and_stays_when_the_group_moves() {
    let mut fx = one_song("og-off");
    fx.must_apply(follows(T4, false));
    assert_eq!(fx.group(T4), Some(OriginalGroup::Single(T4)));
    fx.must_apply(offset_to(T4, 30));
    assert_eq!(fx.offsets(), [0, 0, 0, 30]);
    fx.must_apply(offset_to(T1, 10));
    assert_eq!(fx.offsets(), [10, 10, 10, 30]);
    // オンに戻すと、そのままの位置から組と動く
    fx.must_apply(follows(T4, true));
    fx.must_apply(offset_to(T1, 20));
    assert_eq!(fx.offsets(), [20, 20, 20, 40]);
}

#[test]
fn t5_switching_changes_no_offset_or_mark_and_one_undo_takes_it_back() {
    let mut fx = one_song("og-switch");
    fx.preset_offsets(&[0, 0, 0, 30]);
    fx.must_apply(follows(T4, false));
    assert!(!fx.document().tracks()[3].follows_original);
    assert_eq!(fx.offsets(), [0, 0, 0, 30]);
    assert_eq!(fx.marks(), [false; 4]);
    assert_eq!(fx.history(), 1);
    assert!(fx.session.undo());
    assert!(fx.document().tracks()[3].follows_original);
    assert_eq!(fx.history(), 0);
}

#[test]
fn t5_once_marked_the_vocal_follows_even_when_off_and_cannot_be_switched() {
    let mut fx = one_song("og-off-marked");
    fx.must_apply(follows(T4, false));
    mark_source_from(fx.session.registry_mut_for_test(), 4, 1);
    assert!(fx.refused(follows(T4, true)));
    assert!(fx.refused(follows(T4, false)));
    fx.must_apply(offset_to(T1, 480));
    assert_eq!(fx.offsets(), [480; 4]);
}

#[test]
fn t5_only_a_prepared_vocal_can_be_switched_and_only_to_another_value() {
    let fx = fixture(
        "og-switch-refused",
        &[(1, 48000), (2, 48000), (4, 48000)],
        &[(2, 1)],
        &[
            (MIX, 1),
            (VOCAL, 2),
            (INSTRUMENTAL, 4),
            (COVER, 4),
            (KARAOKE, 4),
            (VOCAL, 4),
        ],
    );
    for track in [T1, T2, T3, T4, T5, TrackId(99)] {
        assert!(fx.refused(follows(track, false)), "{track:?}");
    }
    assert!(fx.refused(follows(TrackId(6), true)));
    assert!(!fx.refused(follows(TrackId(6), false)));
}

#[test]
fn t5_switching_is_a_track_setting_that_clears_the_alignment_reports() {
    let command = follows(T4, false);
    assert_eq!(command.setting_target(), Some(T4));
    assert!(command.clears_alignment_reports());
}

// ---- T7: 手の印 ----

#[test]
fn t7_moving_a_song_track_marks_the_song_tracks_and_the_vocal_only_when_it_is_moved() {
    for (track, marks) in [
        (T1, [true, true, true, false]),
        (T2, [true, true, true, false]),
        (T3, [true, true, true, false]),
        (T4, [true, true, true, true]),
    ] {
        let mut fx = one_song("og-marks");
        fx.must_apply(offset_to(track, 1));
        assert_eq!(fx.marks(), marks, "{track:?}");
    }
}

#[test]
fn t7_a_single_vocal_marks_only_itself() {
    let mut fx = one_song("og-marks-off");
    fx.must_apply(follows(T4, false));
    fx.must_apply(offset_to(T4, 1));
    assert_eq!(fx.marks(), [false, false, false, true]);

    let mut fx = fixture(
        "og-marks-no-song",
        &[(4, 48000), (5, 48000)],
        &[],
        &[(VOCAL, 4), (VOCAL, 5)],
    );
    fx.must_apply(offset_to(T1, 1));
    assert_eq!(fx.marks(), [true, false]);
}

#[test]
fn t7_the_same_value_marks_nothing_and_adds_no_history() {
    for track in [T1, T4] {
        let mut fx = one_song("og-same-value");
        assert!(!fx.apply(offset_to(track, 0)));
        assert_eq!(fx.marks(), [false; 4]);
        assert_eq!(fx.history(), 0);
    }
}

#[test]
fn t7_a_drag_that_returns_to_the_start_leaves_no_history_or_mark() {
    let mut fx = one_song("og-drag-back");
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction_from_base(offset_to(T1, 480));
    assert_eq!(fx.offsets(), [480; 4]);
    fx.session.update_transaction_from_base(offset_to(T1, 0));
    assert!(!fx.session.commit_transaction());
    assert_eq!(fx.offsets(), [0; 4]);
    assert_eq!(fx.marks(), [false; 4]);
    assert_eq!(fx.history(), 0);

    assert!(fx.session.begin_transaction());
    fx.session.update_transaction_from_base(offset_to(T1, 480));
    assert_eq!(fx.marks(), [true, true, true, false]);
    fx.session.discard_transaction();
    assert_eq!(fx.offsets(), [0; 4]);
    assert_eq!(fx.marks(), [false; 4]);
    assert_eq!(fx.history(), 0);
}

// ---- T6: オリジナルのトラックを加える ----

fn add(role: TrackRole, byte: u8) -> Command {
    Command::AddTrack {
        role,
        source: hash(byte),
        name: "a".to_string(),
    }
}

impl Fixture {
    /// 手の印を直に置く (履歴は空にする)。
    pub(crate) fn preset_marks(&mut self, marks: &[bool]) {
        let mut document = self.document().clone();
        let tracks = document.tracks().to_vec();
        assert_eq!(tracks.len(), marks.len());
        for (track, &mark) in tracks.iter().zip(marks) {
            let mut track = (**track).clone();
            track.offset_by_hand = mark;
            document = document.with_track_replaced(track).expect("置き換える");
        }
        self.session.reset_for_test(document);
    }

    /// トラックを加えて、加わったトラックの開始位置と手の印を返し、元に戻す。
    fn added_then_undone(&mut self, role: TrackRole, byte: u8) -> (i64, bool) {
        self.must_apply(add(role, byte));
        let added = self.document().tracks().last().expect("加わったトラック");
        let placed = (added.offset.0, added.offset_by_hand);
        assert!(self.session.undo());
        placed
    }
}

/// 原曲 (T1、音源 1)。 音源 2 (48000 Hz) と 3 (44100 Hz) は音源 1 から分離した印を持ち、4 (48000 Hz) と
/// 5 (44100 Hz) は印がない。 音源 6 は違う曲。
fn adding(label: &str, tracks: &[(TrackRole, u8)]) -> Fixture {
    fixture(
        label,
        &[
            (1, 48000),
            (2, 48000),
            (3, 44100),
            (4, 48000),
            (5, 44100),
            (6, 48000),
        ],
        &[(2, 1), (3, 1)],
        tracks,
    )
}

#[test]
fn t6_a_track_joining_a_song_is_added_at_the_group_start_in_its_own_rate() {
    let mut fx = adding("og-add-start", &[(MIX, 1)]);
    fx.preset_offsets(&[480]);
    for (role, byte, offset) in [
        (MIX, 1, 480),
        (VOCAL, 2, 480),
        (VOCAL, 4, 480),
        (INSTRUMENTAL, 3, 441),
        (VOCAL, 5, 441),
    ] {
        assert_eq!(
            fx.added_then_undone(role, byte),
            (offset, false),
            "{role:?} {byte}"
        );
    }
    // 44100 Hz の 4.59 サンプルは、最も近い 5
    fx.preset_offsets(&[5]);
    assert_eq!(fx.added_then_undone(VOCAL, 5), (5, false));
    // 44100 Hz の 6.43 サンプルは、最も近い 6
    fx.preset_offsets(&[7]);
    assert_eq!(fx.added_then_undone(VOCAL, 5), (6, false));
}

#[test]
fn t6_the_hand_mark_of_the_group_is_copied_only_to_the_tracks_of_the_song() {
    let mut fx = adding("og-add-mark", &[(MIX, 1), (VOCAL, 4)]);
    fx.preset_marks(&[true, false]);
    for (role, byte, marked) in [
        (MIX, 1, true),
        (VOCAL, 2, true),
        (INSTRUMENTAL, 3, true),
        (VOCAL, 4, false),
    ] {
        assert_eq!(
            fx.added_then_undone(role, byte),
            (0, marked),
            "{role:?} {byte}"
        );
    }
    // 手の印が別に用意したボーカルだけにあるときは、付かない
    fx.preset_marks(&[false, true]);
    for (role, byte) in [(MIX, 1), (VOCAL, 2), (VOCAL, 4)] {
        assert_eq!(
            fx.added_then_undone(role, byte),
            (0, false),
            "{role:?} {byte}"
        );
    }
}

#[test]
fn t6_a_hand_mark_of_a_separated_track_alone_is_copied() {
    let mut fx = adding("og-add-mark-separated", &[(MIX, 1), (VOCAL, 2)]);
    fx.preset_marks(&[false, true]);
    for (role, byte, marked) in [(MIX, 1, true), (INSTRUMENTAL, 3, true), (VOCAL, 4, false)] {
        assert_eq!(
            fx.added_then_undone(role, byte),
            (0, marked),
            "{role:?} {byte}"
        );
    }
}

#[test]
fn t6_a_hand_mark_of_another_song_is_not_copied() {
    let mut fx = adding("og-add-mark-other-song", &[(MIX, 1), (MIX, 6)]);
    fx.preset_marks(&[false, true]);
    for (role, byte) in [(MIX, 1), (VOCAL, 2), (INSTRUMENTAL, 3)] {
        assert_eq!(
            fx.added_then_undone(role, byte),
            (0, false),
            "{role:?} {byte}"
        );
    }
}

#[test]
fn t6_a_track_that_joins_no_song_is_added_at_zero() {
    // 別に用意したボーカルだけがある所へ、原曲
    let mut fx = adding("og-add-prepared-only", &[(VOCAL, 4)]);
    fx.preset_offsets(&[480]);
    fx.preset_marks(&[true]);
    assert_eq!(fx.added_then_undone(MIX, 1), (0, false));

    // 違う曲の原曲、カラオケ、歌ってみたボーカル
    let mut fx = adding("og-add-others", &[(MIX, 1)]);
    fx.preset_offsets(&[480]);
    fx.preset_marks(&[true]);
    for (role, byte) in [(MIX, 6), (KARAOKE, 1), (COVER, 2)] {
        assert_eq!(
            fx.added_then_undone(role, byte),
            (0, false),
            "{role:?} {byte}"
        );
    }
}

#[test]
fn t6_the_position_of_the_added_track_is_kept_within_its_limit() {
    // 開いたときの実物のレートが違うと、今ある開始位置が限度 (前後 3600 秒) の外になりうる
    let mut fx = adding("og-add-limit", &[(MIX, 1)]);
    for (mix, added) in [
        // 3599 秒、3600 秒、3601 秒と、その逆向き
        (48000 * 3599, 44100 * 3599),
        (48000 * 3600, 44100 * 3600),
        (48000 * 3601, 44100 * 3600),
        (-48000 * 3599, -44100 * 3599),
        (-48000 * 3600, -44100 * 3600),
        (-48000 * 3601, -44100 * 3600),
    ] {
        fx.preset_offsets(&[mix]);
        assert_eq!(fx.added_then_undone(VOCAL, 5), (added, false), "{mix}");
    }
}

#[test]
fn t6_a_track_added_during_a_drag_takes_the_moved_group_start() {
    let mut fx = adding("og-add-drag", &[(MIX, 1)]);
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction_from_base(offset_to(T1, 480));
    assert!(!fx.apply(add(VOCAL, 4)), "確定まで保留する");
    assert_eq!(fx.offsets(), [480]);
    assert!(fx.session.commit_transaction());
    assert_eq!(fx.offsets(), [480, 480]);
}

// ---- T6: 前の対応と、試した結果 ----

fn song_map(song: u8) -> SongMap {
    let points = [(0.0, 0.0), (1.0, 1.5)]
        .map(|(source, mapped)| SongMapPoint {
            source: Seconds(source),
            mapped: Seconds(mapped),
        })
        .to_vec();
    SongMap::new(hash(song), hash(9), points).expect("対応")
}

fn tried(song: u8, original: f64) -> SongAlignmentRecord {
    SongAlignmentRecord {
        song: hash(song),
        karaoke: hash(9),
        original: Seconds(original),
        found: None,
    }
}

/// (名前、加える前のトラック、加えるトラック、曲 1 の対応と結果が残るか、曲 6 の結果が残るか)。
type AddCase = (
    &'static str,
    &'static [(TrackRole, u8)],
    (TrackRole, u8),
    bool,
    bool,
);

const ADD_CASES: [AddCase; 6] = [
    ("原曲を加える", &[(KARAOKE, 6)], (MIX, 1), false, true),
    ("分離したボーカルを加える", &[], (VOCAL, 2), false, true),
    (
        "分離した 1 本が残っている",
        &[(INSTRUMENTAL, 3)],
        (MIX, 1),
        true,
        true,
    ),
    ("原曲が残っている", &[(MIX, 1)], (MIX, 1), true, true),
    ("別に用意したボーカルを加える", &[], (VOCAL, 4), true, true),
    ("曲 6 を加える", &[], (MIX, 6), true, false),
];

#[test]
fn t6_starting_a_song_drops_its_map_and_one_undo_brings_it_back() {
    for (label, tracks, (role, byte), kept, _) in ADD_CASES {
        let mut fx = adding("og-add-map", tracks);
        let document = fx.document().with_song_map(song_map(1));
        fx.session.push_version_for_test(document);
        let count = fx.document().tracks().len();
        fx.must_apply(add(role, byte));
        assert_eq!(
            fx.document().song_map(&hash(1)),
            kept.then(|| song_map(1)).as_ref(),
            "{label}"
        );
        assert!(fx.session.undo());
        assert_eq!(fx.document().tracks().len(), count, "{label}");
        assert_eq!(
            fx.document().song_map(&hash(1)),
            Some(&song_map(1)),
            "{label}"
        );
    }
}

#[test]
fn t6_starting_a_song_drops_its_result_and_undo_and_redo_leave_results_alone() {
    for (label, tracks, (role, byte), kept_1, kept_6) in ADD_CASES {
        let mut fx = adding("og-add-result", tracks);
        fx.session.set_song_alignment(tried(1, 1.0));
        fx.session.set_song_alignment(tried(6, 6.0));
        assert_eq!(
            fx.session.song_alignment(&hash(1)),
            Some(&tried(1, 1.0)),
            "{label}: 加える前"
        );
        fx.must_apply(add(role, byte));
        let expected_1 = kept_1.then(|| tried(1, 1.0));
        let expected_6 = kept_6.then(|| tried(6, 6.0));
        let results = |fx: &Fixture| {
            (
                fx.session.song_alignment(&hash(1)).cloned(),
                fx.session.song_alignment(&hash(6)).cloned(),
            )
        };
        assert_eq!(
            results(&fx),
            (expected_1.clone(), expected_6.clone()),
            "{label}"
        );
        assert!(fx.session.undo());
        assert_eq!(results(&fx), (expected_1, expected_6), "{label}: undo");
        // やり直す前に入れた新しい結果は、消えない
        fx.session.set_song_alignment(tried(1, 2.0));
        assert!(fx.session.redo());
        assert_eq!(
            fx.session.song_alignment(&hash(1)),
            Some(&tried(1, 2.0)),
            "{label}: redo"
        );
    }
}
