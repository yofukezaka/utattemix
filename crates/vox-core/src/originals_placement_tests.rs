//! 位置と対応を入れる操作のテスト。

use std::sync::Arc;

use vox_model::{Document, Seconds, SongMap, SongMapPoint, SourceHash, TrackId, TrackRole};

use crate::original_group_tests::{Fixture, fixture, follows};
use crate::{
    Command, GroupPlacement, OriginalsPlacement, PlacementRefusal, ReportOutcome, place_originals,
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
const T6: TrackId = TrackId(6);

/// 別に用意したボーカル。
const A: TrackId = T4;

/// 1 サンプル (48000 Hz) の秒。
const SAMPLE: f64 = 1.0 / 48000.0;

fn hash(byte: u8) -> SourceHash {
    SourceHash([byte; 32])
}

/// 曲 `song` の対応。 2 点目の対応した後の秒が `end`。
fn song_map(song: u8, end: f64) -> SongMap {
    let points = [(0.0, 0.0), (1.0, end)]
        .map(|(source, mapped)| SongMapPoint {
            source: Seconds(source),
            mapped: Seconds(mapped),
        })
        .to_vec();
    SongMap::new(hash(song), hash(9), points).expect("対応")
}

/// 曲 1 の、組の開始位置と対応とボーカルを入れる。
fn group_at(start: f64, map: Option<SongMap>, vocals: &[(TrackId, f64)]) -> OriginalsPlacement {
    OriginalsPlacement {
        group: Some(GroupPlacement {
            start: Seconds(start),
            song_map: map,
        }),
        ..vocals_only(vocals)
    }
}

/// 曲 1 の、ボーカルだけを入れる。
fn vocals_only(vocals: &[(TrackId, f64)]) -> OriginalsPlacement {
    OriginalsPlacement {
        song: hash(1),
        group: None,
        vocals: vocals
            .iter()
            .map(|&(track, seconds)| (track, Seconds(seconds)))
            .collect(),
    }
}

fn align(placement: OriginalsPlacement) -> Command {
    Command::AlignOriginals { placement }
}

impl Fixture {
    /// 入れた後の開始位置補正か、入れられない理由。 版は変えない。
    fn placed(&self, placement: &OriginalsPlacement) -> Result<Vec<i64>, PlacementRefusal> {
        place_originals(self.document(), self.session.registry(), placement).map(|document| {
            document
                .tracks()
                .iter()
                .map(|track| track.offset.0)
                .collect()
        })
    }

    /// 曲 1 の対応。
    fn map_of_song_1(&self) -> Option<&SongMap> {
        self.document().song_map(&hash(1))
    }

    /// 版を直に置き換える (履歴は空にする)。
    fn reset(&mut self, document: Document) {
        self.session.reset_for_test(document);
    }
}

/// 原曲 (T1)、分離した 2 本 (T2・T3)、別に用意したボーカル A (T4) と B (T5)。 48000 Hz。 開始位置は 0。
fn song_with_two_vocals(label: &str) -> Fixture {
    fixture(
        label,
        &[1, 2, 3, 4, 5].map(|byte| (byte, 48000)),
        &[(2, 1), (3, 1)],
        &[
            (MIX, 1),
            (VOCAL, 2),
            (INSTRUMENTAL, 3),
            (VOCAL, 4),
            (VOCAL, 5),
        ],
    )
}

// ---- T9: 入れる ----

#[test]
fn t9_placing_aligns_the_song_tracks_and_moves_the_vocals_and_one_undo_takes_it_back() {
    let mut fx = song_with_two_vocals("op-place");
    fx.preset_offsets(&[100, 200, 0, 500, 700]);
    let marks = [true, false, true, false, true];
    fx.preset_marks(&marks);

    fx.must_apply(align(group_at(1.0, Some(song_map(1, 1.5)), &[(A, 0.25)])));
    assert_eq!(fx.offsets(), [48_000, 48_000, 48_000, 60_000, 48_600]);
    assert_eq!(fx.map_of_song_1(), Some(&song_map(1, 1.5)));
    assert_eq!(fx.marks(), marks);
    assert_eq!(fx.history(), 1);

    assert!(fx.session.undo());
    assert_eq!(fx.offsets(), [100, 200, 0, 500, 700]);
    assert_eq!(fx.map_of_song_1(), None);
    assert_eq!(fx.marks(), marks);
    assert_eq!(fx.history(), 0);
}

#[test]
fn t9_without_a_group_only_the_listed_vocals_move_and_the_map_stays() {
    let mut fx = song_with_two_vocals("op-vocals-only");
    fx.preset_offsets(&[100, 200, 0, 500, 700]);
    fx.reset(fx.document().with_song_map(song_map(1, 1.5)));

    fx.must_apply(align(vocals_only(&[(A, 0.25)])));
    assert_eq!(fx.offsets(), [100, 200, 0, 12_100, 700]);
    assert_eq!(fx.map_of_song_1(), Some(&song_map(1, 1.5)));
    assert_eq!(fx.history(), 1);
}

#[test]
fn t9_a_change_of_the_map_alone_is_one_version_and_none_drops_the_previous_map() {
    let mut fx = song_with_two_vocals("op-map-only");
    fx.reset(fx.document().with_song_map(song_map(1, 1.5)));

    fx.must_apply(align(group_at(0.0, Some(song_map(1, 2.0)), &[])));
    assert_eq!(fx.map_of_song_1(), Some(&song_map(1, 2.0)));
    assert_eq!(fx.history(), 1);

    fx.must_apply(align(group_at(0.0, None, &[])));
    assert_eq!(fx.map_of_song_1(), None);
    assert_eq!(fx.offsets(), [0; 5]);
    assert_eq!(fx.history(), 2);
}

#[test]
fn t9_each_track_is_rounded_to_the_nearest_sample_of_its_own_rate() {
    let mut fx = fixture(
        "op-rates",
        &[(1, 48000), (2, 44100), (4, 44100), (5, 44100)],
        &[(2, 1)],
        &[(MIX, 1), (VOCAL, 2), (VOCAL, 4), (VOCAL, 5)],
    );
    fx.preset_offsets(&[0, 0, 0, 441]);
    assert_eq!(
        fx.placed(&group_at(1.0, None, &[(T3, 0.25)])),
        Ok(vec![48_000, 44_100, 55_125, 44_541])
    );
    // 1 / 48000 秒は 44100 Hz で 0.92 サンプル
    assert_eq!(
        fx.placed(&group_at(SAMPLE, None, &[])),
        Ok(vec![1, 1, 1, 442])
    );
    // 44100 Hz の 4.6 サンプルは 5、4.4 サンプルは 4
    for (samples, rounded) in [(4.6, 5), (4.4, 4)] {
        assert_eq!(
            fx.placed(&vocals_only(&[(T3, samples / 44_100.0)])),
            Ok(vec![0, 0, rounded, 441]),
            "{samples}"
        );
    }
}

/// 原曲 (T1、44100 Hz) が 100 サンプル、別に用意したボーカル (T2、48000 Hz) が 0。
fn mix_of_another_rate(label: &str) -> Fixture {
    let mut fx = fixture(
        label,
        &[(1, 44100), (4, 48000)],
        &[],
        &[(MIX, 1), (VOCAL, 4)],
    );
    fx.preset_offsets(&[100, 0]);
    fx
}

#[test]
fn t9_a_start_that_rounds_to_the_current_one_moves_no_vocal_of_another_rate() {
    let fx = mix_of_another_rate("op-snap-same");
    assert_eq!(
        fx.placed(&group_at(100.49 / 44_100.0, None, &[])),
        Err(PlacementRefusal::Unchanged)
    );
}

#[test]
fn t9_a_start_that_rounds_to_the_next_sample_moves_the_vocal_by_the_rounded_amount() {
    let fx = mix_of_another_rate("op-snap-next");
    assert_eq!(
        fx.placed(&group_at(100.51 / 44_100.0, None, &[])),
        Ok(vec![101, 1])
    );
}

#[test]
fn t9_the_relative_position_is_taken_from_the_rounded_group_start() {
    let mut fx = mix_of_another_rate("op-snap-relative");
    // 丸める前の組の開始位置 (48000 Hz で 109.38 サンプル) を基準にすると 110、丸めた後 (108.84 サンプル) なら 109
    let relative = [(T2, 0.2 * SAMPLE)];
    let placement = group_at(100.49 / 44_100.0, None, &relative);
    fx.must_apply(align(placement.clone()));
    assert_eq!(fx.offsets(), [100, 109]);
    for again in [placement, vocals_only(&relative)] {
        assert_eq!(
            fx.placed(&again),
            Err(PlacementRefusal::Unchanged),
            "{again:?}"
        );
    }
}

// ---- T9: 限度 ----

#[test]
fn t9_the_limit_itself_is_accepted_and_one_sample_beyond_is_out_of_range() {
    // 48000 Hz の限度は 3600 秒 = 172800000 サンプル
    let fx = song_with_two_vocals("op-limit");
    for sign in [1.0, -1.0] {
        let end = (sign * 172_800_000.0) as i64;
        // 丸めた値が限度なら入れる
        for start in [3600.0, 3600.0 + 0.4 * SAMPLE] {
            assert_eq!(
                fx.placed(&group_at(sign * start, None, &[])),
                Ok(vec![end; 5]),
                "{sign} {start}"
            );
        }
        assert_eq!(
            fx.placed(&group_at(sign * (3600.0 + SAMPLE), None, &[])),
            Err(PlacementRefusal::OutOfRange),
            "{sign}"
        );
    }
}

#[test]
fn t9_nothing_moves_when_any_track_would_be_beyond_the_limit() {
    let mut fx = song_with_two_vocals("op-limit-vocal");
    assert_eq!(
        fx.placed(&vocals_only(&[(A, 3600.0)])),
        Ok(vec![0, 0, 0, 172_800_000, 0])
    );
    for placement in [
        vocals_only(&[(A, 3600.0 + SAMPLE)]),
        vocals_only(&[(A, -3600.0 - SAMPLE)]),
        group_at(10.0, Some(song_map(1, 1.5)), &[(A, 3600.0)]),
        group_at(-10.0, None, &[(A, -3600.0)]),
        group_at(3600.0 + SAMPLE, None, &[]),
    ] {
        assert_eq!(
            fx.placed(&placement),
            Err(PlacementRefusal::OutOfRange),
            "{placement:?}"
        );
        let before = Arc::clone(fx.session.document());
        assert!(!fx.apply(align(placement)));
        assert!(Arc::ptr_eq(&before, fx.session.document()));
        assert_eq!(fx.history(), 0);
    }

    // 相対の位置のないボーカル (B) が、組と動いて限度を超える
    fx.preset_offsets(&[0, 0, 0, 0, 172_800_000]);
    assert_eq!(
        fx.placed(&group_at(SAMPLE, None, &[])),
        Err(PlacementRefusal::OutOfRange)
    );
}

// ---- T9: 何も変わらない ----

#[test]
fn t9_the_same_position_and_map_is_unchanged_and_one_sample_is_not() {
    let mut fx = song_with_two_vocals("op-unchanged");
    fx.preset_offsets(&[48_000; 5]);
    fx.reset(fx.document().with_song_map(song_map(1, 1.5)));

    for placement in [
        group_at(1.0, Some(song_map(1, 1.5)), &[]),
        group_at(1.0, Some(song_map(1, 1.5)), &[(A, 0.0)]),
        vocals_only(&[(A, 0.0)]),
        vocals_only(&[]),
    ] {
        assert_eq!(
            fx.placed(&placement),
            Err(PlacementRefusal::Unchanged),
            "{placement:?}"
        );
        assert!(!fx.apply(align(placement)));
        assert_eq!(fx.history(), 0);
    }

    let one_sample_later = group_at(1.0 + SAMPLE, Some(song_map(1, 1.5)), &[]);
    assert_eq!(fx.placed(&one_sample_later), Ok(vec![48_001; 5]));
}

// ---- T9: 不正 ----

/// 原曲 (T1、曲 1)、分離した 1 本 (T2)、別に用意したボーカル (T3)、違う曲の原曲 (T4、曲 6)、歌ってみたボーカル (T5)、
/// カラオケ (T6)。
fn for_invalid(label: &str) -> Fixture {
    fixture(
        label,
        &[1, 2, 4, 6].map(|byte| (byte, 48000)),
        &[(2, 1)],
        &[
            (MIX, 1),
            (VOCAL, 2),
            (VOCAL, 4),
            (MIX, 6),
            (COVER, 4),
            (KARAOKE, 4),
        ],
    )
}

#[test]
fn t9_invalid_placements_are_refused() {
    let mut fx = for_invalid("op-invalid");
    // 前提: 正しい指定は入る
    assert!(
        fx.placed(&group_at(1.0, Some(song_map(1, 1.5)), &[(T3, 0.25)]))
            .is_ok()
    );
    let of_song = |song: u8, placement: OriginalsPlacement| OriginalsPlacement {
        song: hash(song),
        ..placement
    };
    for (label, placement) in [
        ("曲のトラックがない", of_song(7, group_at(1.0, None, &[]))),
        ("曲のトラックがない (組なし)", of_song(7, vocals_only(&[]))),
        ("開始位置が NaN", group_at(f64::NAN, None, &[])),
        ("開始位置が +inf", group_at(f64::INFINITY, None, &[])),
        ("開始位置が -inf", group_at(f64::NEG_INFINITY, None, &[])),
        ("相対の位置が NaN", group_at(1.0, None, &[(T3, f64::NAN)])),
        ("相対の位置が +inf", vocals_only(&[(T3, f64::INFINITY)])),
        ("対応の曲が違う", group_at(1.0, Some(song_map(6, 1.5)), &[])),
        ("ボーカルが重複", vocals_only(&[(T3, 0.0), (T3, 0.25)])),
        ("原曲", vocals_only(&[(T1, 0.25)])),
        ("分離したボーカル", vocals_only(&[(T2, 0.25)])),
        ("歌ってみたボーカル", vocals_only(&[(T5, 0.25)])),
        ("カラオケ", vocals_only(&[(T6, 0.25)])),
        ("ないトラック", vocals_only(&[(TrackId(99), 0.25)])),
        ("違う曲のボーカル", of_song(6, vocals_only(&[(T3, 0.25)]))),
    ] {
        assert_eq!(
            fx.placed(&placement),
            Err(PlacementRefusal::Invalid),
            "{label}"
        );
        assert!(!fx.apply(align(placement)), "{label}");
    }

    fx.must_apply(follows(T3, false));
    assert_eq!(
        fx.placed(&vocals_only(&[(T3, 0.25)])),
        Err(PlacementRefusal::Invalid),
        "連動がオフ"
    );
}

#[test]
fn t9_an_unregistered_source_is_invalid() {
    // 原曲が登録簿にある曲の、別に用意したボーカルが登録簿にない
    let fx = fixture(
        "op-unregistered-vocal",
        &[(1, 48000)],
        &[],
        &[(MIX, 1), (VOCAL, 9)],
    );
    assert_eq!(
        fx.placed(&group_at(1.0, None, &[])),
        Err(PlacementRefusal::Invalid)
    );
    let fx = fixture("op-unregistered-mix", &[], &[], &[(MIX, 1)]);
    for placement in [group_at(1.0, None, &[]), vocals_only(&[])] {
        assert_eq!(
            fx.placed(&placement),
            Err(PlacementRefusal::Invalid),
            "{placement:?}"
        );
    }
}

#[test]
fn t9_invalid_is_judged_before_out_of_range_and_out_of_range_before_unchanged() {
    let mut fx = song_with_two_vocals("op-order");
    assert_eq!(
        fx.placed(&group_at(3601.0, None, &[(TrackId(99), 0.0)])),
        Err(PlacementRefusal::Invalid)
    );
    // 開いたときの実物のレートが違うと、今の位置が限度の外になりうる。 同じ位置を渡すと、変わらないが限度の外
    fx.preset_offsets(&[172_800_001; 5]);
    assert_eq!(
        fx.placed(&group_at(172_800_001.0 * SAMPLE, None, &[])),
        Err(PlacementRefusal::OutOfRange)
    );
}

// ---- コマンドの扱い ----

#[test]
fn t9_a_drag_does_not_take_the_command_and_it_keeps_the_alignment_reports() {
    let mut fx = fixture(
        "op-command",
        &[(1, 48000), (4, 48000)],
        &[],
        &[(MIX, 1), (COVER, 4)],
    );
    let command = align(group_at(1.0, Some(song_map(1, 1.5)), &[]));
    assert_eq!(command.setting_target(), None);
    assert!(!command.clears_alignment_reports());

    assert!(fx.session.begin_transaction());
    fx.session.update_transaction(command.clone());
    assert_eq!(fx.offsets(), [0, 0]);
    assert_eq!(fx.map_of_song_1(), None);
    assert!(!fx.session.commit_transaction());
    assert_eq!(fx.history(), 0);

    fx.session
        .report_alignment_for_test(T2, ReportOutcome::InPlace);
    assert_eq!(fx.session.alignment_reports().len(), 1, "前提");
    fx.must_apply(command);
    assert_eq!(fx.offsets(), [48_000, 0]);
    assert_eq!(fx.session.alignment_reports().len(), 1);
}
