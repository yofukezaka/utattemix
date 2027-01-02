//! 分離の結果の反映 (f226 の「結果の反映」) のテスト。

use std::sync::Arc;

use vox_io::{PcmMap, PcmPins};
use vox_model::{
    Document, FrameCount, FrameOffset, GeneratedFrom, KeyChoice, Source, SourceHash, Track,
    TrackId, TrackKey, TrackRole,
};
use vox_testkit::wav_f32;

use crate::autosave_tests::AutosaveRig;
use crate::generated_intake_tests::{accept, intake_of, place_marked};
use crate::peaks::WaveformPeaks;
use crate::registry::MissingKind;
use crate::separation_result::{SeparatedVocal, VocalChange, separated_vocals};
use crate::test_support::{Silent, TempDir, TestRegistry, load_and_wait, registry_with};
use crate::{Command, Seconds, has_prepared_original_vocal, separated_tracks};

// ---- 治具 ----

/// 登録簿の音源の値。 `SONG` は分離元のオリジナル音源、`VOCALS` と `INSTRUMENTAL` は分離の結果、`NEW_*` は
/// 分離し直した結果、`OTHER_*` はそのほかの音源。 `UNREGISTERED` は登録しない。
const SONG: u8 = 1;
const VOCALS: u8 = 2;
const INSTRUMENTAL: u8 = 3;
const NEW_VOCALS: u8 = 4;
const NEW_INSTRUMENTAL: u8 = 5;
const OTHER_A: u8 = 6;
const OTHER_B: u8 = 7;
const OTHER_SONG: u8 = 9;
const UNREGISTERED: u8 = 200;

fn hash(byte: u8) -> SourceHash {
    SourceHash([byte; 32])
}

/// `byte` の音源に、分離元 `from` の印を付ける。
fn mark(registry: &mut TestRegistry, byte: u8, from: u8) {
    let source = registry.registry.get(&hash(byte)).unwrap().clone();
    let pcm = PcmMap::open(&source.path).expect("PCM のキャッシュファイルを開ける");
    let peaks = WaveformPeaks::build(pcm.samples(), 1, &Silent).expect("ピークを作れる");
    let marked = Source {
        generated: Some(GeneratedFrom {
            from: hash(from),
            model: "test-model".to_string(),
        }),
        ..source
    };
    registry.registry.adopt_generated(marked, pcm, peaks);
}

/// すべての音源を登録し、分離の結果 (元と分離し直し) に `SONG` の印を付けた登録簿。
fn registry(label: &str) -> TestRegistry {
    let sources: Vec<(u8, u32, u64)> = [
        SONG,
        VOCALS,
        INSTRUMENTAL,
        NEW_VOCALS,
        NEW_INSTRUMENTAL,
        OTHER_A,
        OTHER_B,
    ]
    .into_iter()
    .map(|byte| (byte, 48000, 1000))
    .collect();
    let mut registry = registry_with(label, &sources);
    for byte in [VOCALS, INSTRUMENTAL, NEW_VOCALS, NEW_INSTRUMENTAL] {
        mark(&mut registry, byte, SONG);
    }
    registry
}

fn track_of(doc: &Document, id: TrackId) -> Track {
    let track = doc.tracks().iter().find(|track| track.id == id);
    assert!(track.is_some(), "トラック {id:?} がある");
    (**track.unwrap()).clone()
}

fn edited(doc: &Document, id: TrackId, edit: impl FnOnce(&mut Track)) -> Document {
    let mut track = track_of(doc, id);
    edit(&mut track);
    doc.with_track_replaced(track).unwrap()
}

fn added(doc: Document, role: TrackRole, byte: u8, name: &str) -> Document {
    doc.with_track_added(role, hash(byte), name.to_string())
}

/// 名前 `song`、開始位置 480 のオリジナル音源 (識別子 1) だけの版。
fn song_document() -> Document {
    let doc = added(Document::new(), TrackRole::OriginalMix, SONG, "song");
    edited(&doc, TrackId(1), |t| t.offset = FrameOffset(480))
}

fn command(vocals: u8, instrumental: u8) -> Command {
    Command::ApplySeparation {
        track: TrackId(1),
        source: hash(SONG),
        vocals: hash(vocals),
        instrumental: hash(instrumental),
    }
}

fn applied(command: &Command, doc: &Document, registry: &TestRegistry) -> Document {
    let result = command.apply_to(doc, &registry.registry);
    assert!(result.is_some(), "{command:?} はドキュメントを変える");
    result.unwrap()
}

/// 分離で加わるトラックの期待値 (新しく読み込んだオリジナルのトラックと同じ設定)。
fn new_result(id: u64, role: TrackRole, byte: u8, name: &str, offset: i64) -> Track {
    Track {
        id: TrackId(id),
        role,
        source: hash(byte),
        name: name.to_string(),
        volume_db: 0.0,
        pan: 0.0,
        fade_in: FrameCount(0),
        fade_out: FrameCount(0),
        mute: true,
        solo: false,
        visible: true,
        offset: FrameOffset(offset),
        offset_by_hand: false,
        follows_original: true,
        key: TrackKey::default(),
        note_matches: Default::default(),
        analysis: None,
    }
}

fn tracks(doc: &Document) -> Vec<Track> {
    doc.tracks().iter().map(|t| (**t).clone()).collect()
}

/// `VOCALS` (識別子 2) と `INSTRUMENTAL` (識別子 3) を一度反映した版。
fn separated_document(registry: &TestRegistry) -> Document {
    applied(&command(VOCALS, INSTRUMENTAL), &song_document(), registry)
}

// ---- 反映 ----

#[test]
fn t1_adds_the_two_tracks_in_order_muted_at_the_same_offset() {
    let registry = registry("sep-t1");
    let doc = added(song_document(), TrackRole::CoverVocal, OTHER_A, "cover");

    let next = applied(&command(VOCALS, INSTRUMENTAL), &doc, &registry);

    let mut expected = tracks(&doc);
    expected.push(new_result(
        3,
        TrackRole::OriginalVocal,
        VOCALS,
        "song（ボーカル）",
        480,
    ));
    expected.push(new_result(
        4,
        TrackRole::OriginalKaraoke,
        INSTRUMENTAL,
        "song（カラオケ）",
        480,
    ));
    assert_eq!(tracks(&next), expected);
}

#[test]
fn the_added_tracks_take_the_start_of_the_topmost_mix_even_when_separated_from_the_lower_one() {
    let registry = registry("sep-top-mix");
    let doc = added(song_document(), TrackRole::OriginalMix, SONG, "lower");
    let doc = edited(&doc, TrackId(2), |t| t.offset = FrameOffset(960));
    let command = Command::ApplySeparation {
        track: TrackId(2),
        source: hash(SONG),
        vocals: hash(VOCALS),
        instrumental: hash(INSTRUMENTAL),
    };

    let next = applied(&command, &doc, &registry);

    let mut expected = tracks(&doc);
    expected.push(new_result(
        3,
        TrackRole::OriginalVocal,
        VOCALS,
        "lower（ボーカル）",
        480,
    ));
    expected.push(new_result(
        4,
        TrackRole::OriginalKaraoke,
        INSTRUMENTAL,
        "lower（カラオケ）",
        480,
    ));
    assert_eq!(tracks(&next), expected);
}

#[test]
fn the_added_tracks_take_the_hand_mark_of_the_mix_and_replaced_tracks_keep_theirs() {
    let registry = registry("sep-mark");
    let marked = |doc: &Document| {
        edited(doc, TrackId(1), |t| {
            t.offset = FrameOffset(960);
            t.offset_by_hand = true;
        })
    };
    let doc = marked(&song_document());

    let next = applied(&command(VOCALS, INSTRUMENTAL), &doc, &registry);

    let mut expected = tracks(&doc);
    for (id, role, byte, name) in [
        (2, TrackRole::OriginalVocal, VOCALS, "song（ボーカル）"),
        (
            3,
            TrackRole::OriginalKaraoke,
            INSTRUMENTAL,
            "song（カラオケ）",
        ),
    ] {
        expected.push(Track {
            offset_by_hand: true,
            ..new_result(id, role, byte, name, 960)
        });
    }
    assert_eq!(tracks(&next), expected);

    // 音源だけを替える反映では、位置も印も変わらない
    let doc = marked(&separated_document(&registry));
    let next = applied(&command(NEW_VOCALS, NEW_INSTRUMENTAL), &doc, &registry);
    let mut expected = tracks(&doc);
    expected[1].source = hash(NEW_VOCALS);
    expected[2].source = hash(NEW_INSTRUMENTAL);
    assert_eq!(tracks(&next), expected);
}

#[test]
fn t8_replaces_only_the_source_and_keeps_the_settings() {
    let registry = registry("sep-t8-replace");
    let mut doc = separated_document(&registry);
    for id in [TrackId(2), TrackId(3)] {
        doc = edited(&doc, id, |t| {
            t.name = format!("renamed {}", t.id.0);
            t.volume_db = -6.0;
            t.pan = 0.5;
            t.fade_in = FrameCount(10);
            t.fade_out = FrameCount(20);
            t.mute = false;
            t.solo = true;
            t.visible = false;
            t.offset = FrameOffset(960);
            t.offset_by_hand = true;
            t.key = TrackKey::Own(KeyChoice::NoKey);
        });
    }

    let next = applied(&command(NEW_VOCALS, NEW_INSTRUMENTAL), &doc, &registry);

    let mut expected = tracks(&doc);
    assert_eq!(expected.len(), 3);
    expected[1].source = hash(NEW_VOCALS);
    expected[2].source = hash(NEW_INSTRUMENTAL);
    assert_eq!(tracks(&next), expected);
}

#[test]
fn t8_adds_only_the_missing_one() {
    let registry = registry("sep-t8-missing");
    let separated = separated_document(&registry);

    // ボーカルを消した後
    let doc = separated
        .with_track_removed(TrackId(2), |_| Some(Seconds(0.0)))
        .unwrap();
    let next = applied(&command(NEW_VOCALS, NEW_INSTRUMENTAL), &doc, &registry);
    let mut expected = tracks(&doc);
    expected[1].source = hash(NEW_INSTRUMENTAL);
    expected.push(new_result(
        4,
        TrackRole::OriginalVocal,
        NEW_VOCALS,
        "song（ボーカル）",
        480,
    ));
    assert_eq!(tracks(&next), expected);

    // カラオケを消した後
    let doc = separated
        .with_track_removed(TrackId(3), |_| Some(Seconds(0.0)))
        .unwrap();
    let next = applied(&command(NEW_VOCALS, NEW_INSTRUMENTAL), &doc, &registry);
    let mut expected = tracks(&doc);
    expected[1].source = hash(NEW_VOCALS);
    expected.push(new_result(
        4,
        TrackRole::OriginalKaraoke,
        NEW_INSTRUMENTAL,
        "song（カラオケ）",
        480,
    ));
    assert_eq!(tracks(&next), expected);
}

#[test]
fn t8_replaces_every_matching_track() {
    let mut registry = registry("sep-t8-every");
    mark(&mut registry, OTHER_A, SONG);
    let doc = added(
        separated_document(&registry),
        TrackRole::OriginalVocal,
        OTHER_A,
        "second vocal",
    );

    let next = applied(&command(NEW_VOCALS, NEW_INSTRUMENTAL), &doc, &registry);

    let mut expected = tracks(&doc);
    assert_eq!(expected.len(), 4);
    expected[1].source = hash(NEW_VOCALS);
    expected[2].source = hash(NEW_INSTRUMENTAL);
    expected[3].source = hash(NEW_VOCALS);
    assert_eq!(tracks(&next), expected);
}

#[test]
fn t8_the_same_result_changes_nothing() {
    let registry = registry("sep-t8-same");
    let doc = separated_document(&registry);

    let next = command(VOCALS, INSTRUMENTAL).apply_to(&doc, &registry.registry);

    assert_eq!(next, None);
}

#[test]
fn t8_a_silent_song_with_one_file_for_both_roles() {
    let registry = registry("sep-t8-silent");
    let command = command(VOCALS, VOCALS);

    let doc = applied(&command, &song_document(), &registry);

    assert_eq!(
        tracks(&doc)[1..],
        [
            new_result(2, TrackRole::OriginalVocal, VOCALS, "song（ボーカル）", 480),
            new_result(
                3,
                TrackRole::OriginalKaraoke,
                VOCALS,
                "song（カラオケ）",
                480
            ),
        ]
    );
    assert_eq!(command.apply_to(&doc, &registry.registry), None);
}

#[test]
fn t8_another_song_is_not_touched() {
    let mut registry = registry("sep-t8-other");
    mark(&mut registry, OTHER_A, OTHER_SONG);
    mark(&mut registry, OTHER_B, OTHER_SONG);
    let doc = added(song_document(), TrackRole::OriginalVocal, OTHER_A, "x");
    let doc = added(doc, TrackRole::OriginalKaraoke, OTHER_B, "y");

    let next = applied(&command(VOCALS, INSTRUMENTAL), &doc, &registry);

    assert_eq!(next.tracks().len(), 5);
    assert!(Arc::ptr_eq(&next.tracks()[1], &doc.tracks()[1]));
    assert!(Arc::ptr_eq(&next.tracks()[2], &doc.tracks()[2]));
}

#[test]
fn t4_a_prepared_vocal_is_not_replaced() {
    let registry = registry("sep-t4");
    let doc = added(
        song_document(),
        TrackRole::OriginalVocal,
        OTHER_A,
        "prepared",
    );

    let next = applied(&command(VOCALS, INSTRUMENTAL), &doc, &registry);

    assert_eq!(next.tracks().len(), 4);
    assert!(Arc::ptr_eq(&next.tracks()[1], &doc.tracks()[1]));
    assert_eq!(next.tracks()[2].source, hash(VOCALS));
    assert_eq!(next.tracks()[3].source, hash(INSTRUMENTAL));
}

#[test]
fn a_missing_target_or_source_is_none() {
    let registry = registry("sep-none");
    let doc = added(song_document(), TrackRole::Karaoke, SONG, "karaoke");
    let with = |track, source, vocals, instrumental| {
        Command::ApplySeparation {
            track: TrackId(track),
            source: hash(source),
            vocals: hash(vocals),
            instrumental: hash(instrumental),
        }
        .apply_to(&doc, &registry.registry)
    };
    // 対照。 同じ版で、そろっていれば変わる
    assert!(with(1, SONG, VOCALS, INSTRUMENTAL).is_some());

    assert_eq!(with(99, SONG, VOCALS, INSTRUMENTAL), None, "トラックがない");
    assert_eq!(with(1, OTHER_A, VOCALS, INSTRUMENTAL), None, "音源が違う");
    assert_eq!(with(2, SONG, VOCALS, INSTRUMENTAL), None, "役割が違う");
    assert_eq!(
        with(1, SONG, UNREGISTERED, INSTRUMENTAL),
        None,
        "ボーカルの登録がない"
    );
    assert_eq!(
        with(1, SONG, VOCALS, UNREGISTERED),
        None,
        "カラオケの登録がない"
    );
}

#[test]
fn the_command_is_not_a_setting_and_keeps_the_alignment_reports() {
    let command = command(VOCALS, INSTRUMENTAL);

    assert_eq!(command.setting_target(), None);
    assert!(!command.clears_alignment_reports());
}

#[test]
fn separated_vocals_tells_added_replaced_and_unchanged() {
    // 識別子 2 は音源が替わる、3 は変わらない、4 はほかの音源、5・6 はほかの役割
    let doc = added(
        song_document(),
        TrackRole::OriginalVocal,
        VOCALS,
        "replaced",
    );
    let doc = added(doc, TrackRole::OriginalVocal, NEW_VOCALS, "unchanged");
    let doc = added(doc, TrackRole::OriginalVocal, OTHER_A, "other");
    let doc = added(doc, TrackRole::CoverVocal, NEW_VOCALS, "cover");
    let before = added(doc, TrackRole::OriginalKaraoke, NEW_VOCALS, "karaoke");
    let after = edited(&before, TrackId(2), |t| t.source = hash(NEW_VOCALS));
    let after = added(after, TrackRole::OriginalVocal, NEW_VOCALS, "added");

    assert_eq!(
        separated_vocals(&before, &after, &hash(NEW_VOCALS)),
        [
            SeparatedVocal {
                track: TrackId(2),
                change: VocalChange::Replaced { from: hash(VOCALS) },
            },
            SeparatedVocal {
                track: TrackId(3),
                change: VocalChange::Unchanged,
            },
            SeparatedVocal {
                track: TrackId(7),
                change: VocalChange::Added,
            },
        ]
    );
}

// ---- 前の結果と、別に用意したボーカル ----

#[test]
fn separated_tracks_are_those_of_the_origin_and_the_role() {
    let mut registry = registry("sep-find");
    mark(&mut registry, OTHER_A, OTHER_SONG);
    let doc = added(song_document(), TrackRole::OriginalVocal, VOCALS, "v");
    let doc = added(doc, TrackRole::OriginalKaraoke, INSTRUMENTAL, "k");
    let doc = added(doc, TrackRole::OriginalVocal, OTHER_A, "other song");
    let doc = added(doc, TrackRole::OriginalVocal, OTHER_B, "unmarked");
    let ids = |origin, role| -> Vec<u64> {
        separated_tracks(&doc, &registry.registry, &hash(origin), role)
            .iter()
            .map(|track| track.id.0)
            .collect()
    };

    assert_eq!(ids(SONG, TrackRole::OriginalVocal), [2]);
    assert_eq!(ids(SONG, TrackRole::OriginalKaraoke), [3]);
    assert_eq!(ids(OTHER_SONG, TrackRole::OriginalVocal), [4]);
    assert_eq!(ids(OTHER_SONG, TrackRole::OriginalKaraoke), [0u64; 0]);
}

#[test]
fn prepared_vocal_is_seen_even_when_muted_hidden_or_missing() {
    let mut registry = registry("sep-prepared");
    let tmp = TempDir::new("sep-prepared-missing");
    // 8 は印のない参照切れ、10 は印のある (分離でできた) 参照切れ
    for (byte, generated) in [
        (8, None),
        (
            10,
            Some(GeneratedFrom {
                from: hash(SONG),
                model: "test-model".to_string(),
            }),
        ),
    ] {
        registry.registry.register_missing(
            Source {
                hash: hash(byte),
                path: tmp.path().join("gone.wav"),
                sample_rate: 48000,
                channels: 1,
                frames: FrameCount(1000),
                generated,
            },
            MissingKind::NotFound {
                path: tmp.path().join("gone.wav"),
            },
            Arc::new(PcmPins::new()).pin(&tmp.cache_dir(), hash(byte)),
        );
        assert!(registry.registry.missing(&hash(byte)).is_some());
    }
    let seen = |doc: &Document| has_prepared_original_vocal(doc, &registry.registry);

    let muted = added(song_document(), TrackRole::OriginalVocal, OTHER_A, "p");
    assert!(muted.tracks()[1].mute);
    assert!(seen(&muted), "ミュート");
    let hidden = edited(&muted, TrackId(2), |t| t.visible = false);
    assert!(seen(&hidden), "非表示");
    let gone = added(song_document(), TrackRole::OriginalVocal, 8, "p");
    assert!(seen(&gone), "参照切れ");
    let both = added(
        separated_document(&registry),
        TrackRole::OriginalVocal,
        OTHER_A,
        "p",
    );
    assert!(seen(&both), "分離したものと用意したもの");

    assert!(!seen(&separated_document(&registry)), "印のあるものだけ");
    let gone_separated = added(song_document(), TrackRole::OriginalVocal, 10, "v");
    assert!(
        !seen(&gone_separated),
        "印のあるものは、参照切れでも数えない"
    );
    let others = added(song_document(), TrackRole::OriginalKaraoke, OTHER_A, "k");
    let others = added(others, TrackRole::CoverVocal, OTHER_B, "c");
    assert!(!seen(&others), "ほかの役割");
}

// ---- 再生 ----

#[test]
fn t8_the_replaced_source_is_heard() {
    let mut rig = AutosaveRig::new();
    let song = rig
        .rig
        .tmp
        .write("song.wav", &wav_f32(1, 48000, &[0.75; 4800]));
    load_and_wait(&mut rig.rig.session, TrackRole::OriginalMix, &song);
    let origin = rig.rig.session.document().tracks()[0].source;
    let intake = intake_of(&rig.rig.session);
    let mut accepted = Vec::new();
    for (name, value) in [
        ("v.wav", 0.25),
        ("i.wav", 0.125),
        ("new-v.wav", 0.5),
        ("new-i.wav", -0.5),
    ] {
        let wav = rig.rig.tmp.write(name, &wav_f32(1, 48000, &[value; 4800]));
        let mark = GeneratedFrom {
            from: origin,
            model: "test-model".to_string(),
        };
        let result = place_marked(&mut rig.rig.session, &intake, &wav, mark);
        accepted.push(accept(&mut rig.rig.session, result));
    }
    let results: Vec<SourceHash> = accepted.iter().map(|a| a.source.hash).collect();
    let apply = |rig: &mut AutosaveRig, vocals, instrumental| {
        assert!(rig.rig.session.apply(Command::ApplySeparation {
            track: TrackId(1),
            source: origin,
            vocals,
            instrumental,
        }));
    };
    let heard = |rig: &mut AutosaveRig, id: TrackId| {
        for other in [TrackId(2), TrackId(3)] {
            rig.rig.session.apply(Command::SetMute {
                track: other,
                on: other != id,
            });
        }
        rig.rig.session.stop();
        rig.rig.session.seek(Seconds(0.0));
        rig.rig.session.play();
        rig.rig.session.wait_audio_idle();
        // ミュートの切り替えは音量がなだらかに変わるので、変わり終えた後の 4 サンプルを読む
        rig.rig.read(2400).0[2396..].to_vec()
    };

    apply(&mut rig, results[0], results[1]);
    assert_eq!(heard(&mut rig, TrackId(2)), [0.25; 4]);
    assert_eq!(heard(&mut rig, TrackId(3)), [0.125; 4]);

    apply(&mut rig, results[2], results[3]);
    assert_eq!(rig.rig.session.document().tracks().len(), 3);
    assert_eq!(heard(&mut rig, TrackId(2)), [0.5; 4]);
    assert_eq!(heard(&mut rig, TrackId(3)), [-0.5; 4]);
}
