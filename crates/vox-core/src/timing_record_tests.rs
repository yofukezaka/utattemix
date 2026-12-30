//! タイミングの記録と、線とずれたかの判定のテスト (f139 の V12〜V14 の判定の部分)。
//!
//! 基本は 48 kHz、120 BPM、起点はカラオケのトラックで、開始位置補正はどちらも 0、ボーカルの長さは 4.1 秒。
//! 16 分の線は 0.125 秒ごとに 0 から 4.0 秒まで並ぶ。 期待値は literal で書く。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vox_io::PcmPins;
use vox_testkit::wav_pcm16;

use crate::command::TimingRecordChange;
use crate::pitch_correction_tests::{analysis_of, hash, note_at, some};
use crate::test_support::{TempDir, TestRegistry, config, load_and_wait, registry_with};
use crate::timing_record::{
    compared_seconds, current_record, has_timing_off_the_lines, record_after_selected,
    record_is_off,
};
use crate::{
    AutoPitchRecord, BeatResolution, Command, Document, Estimated, FrameCount, FrameOffset,
    MissingKind, Note, OutputSpan, Seconds, Session, SongTempo, Source, SourceHash, TempoOrigin,
    TempoSection, TempoSections, TimeSignature, TimingRecord, Track, TrackCorrection, TrackFrame,
    TrackId, TrackRole,
};

const KARAOKE: TrackId = TrackId(1);
const VOCAL: TrackId = TrackId(2);
const OTHER_VOCAL: TrackId = TrackId(3);

/// ハッシュ 1 は 48000 Hz で 4.1 秒。
fn registry(label: &str) -> TestRegistry {
    registry_with(label, &[(1, 48000, 196_800)])
}

// ---- 組み立て ----

fn section(start: Option<f64>, bpm: f64, bar_start: f64) -> TempoSection {
    TempoSection {
        start: start.map(Seconds),
        bpm,
        bar_start: Seconds(bar_start),
        on_detected_beats: false,
    }
}

/// 120 BPM で、小節の頭が `bar_start` の区切り 1 つ。
fn plain(bar_start: f64) -> Vec<TempoSection> {
    vec![section(None, 120.0, bar_start)]
}

fn sections(list: &[TempoSection]) -> TempoSections {
    some(TempoSections::new(list.to_vec()), "区切り")
}

fn timing_record(list: &[TempoSection], resolution: BeatResolution) -> TimingRecord {
    TimingRecord::new(sections(list), resolution)
}

fn sixteenth(list: &[TempoSection]) -> TimingRecord {
    timing_record(list, BeatResolution::Sixteenth)
}

fn with_tempo(doc: &Document, origin: TempoOrigin, list: Option<&[TempoSection]>) -> Document {
    doc.with_tempo(SongTempo {
        origin,
        layers: Estimated {
            detected: None,
            manual: list.map(sections),
        },
        time_signature: TimeSignature::FourFour,
    })
}

/// カラオケと、音符 `notes` を持つ歌ってみたボーカルのドキュメント。 テンポは `list`。
fn doc_of(source: SourceHash, list: &[TempoSection], notes: Vec<Note>) -> Document {
    let doc = Document::new()
        .with_track_added(TrackRole::Karaoke, source, "k".to_string())
        .with_track_added(TrackRole::CoverVocal, source, "v".to_string());
    let doc = some(
        doc.with_track_analysis(VOCAL, Some(analysis_of(vec![notes]))),
        "解析結果",
    );
    with_tempo(&doc, TempoOrigin::Track(KARAOKE), Some(list))
}

fn tempo_doc(list: &[TempoSection]) -> Document {
    doc_of(hash(1), list, vec![still_note()])
}

fn base_doc() -> Document {
    tempo_doc(&plain(0.0))
}

fn without_tempo(doc: &Document) -> Document {
    with_tempo(doc, TempoOrigin::Track(KARAOKE), None)
}

fn with_offset(doc: &Document, id: TrackId, offset: i64) -> Document {
    let found = doc.tracks().iter().find(|track| track.id == id);
    let mut track = (**some(found, "トラック")).clone();
    track.offset = FrameOffset(offset);
    some(doc.with_track_replaced(track), "置き換え")
}

fn track(doc: &Document, id: TrackId) -> &Track {
    let found = doc.tracks().iter().find(|track| track.id == id);
    some(found.map(|track| &**track), "トラック")
}

/// 元音源の 48000 フレームから始まる、自動の値のない音符。
fn still_note() -> Note {
    note_at(1, 48000, 52800, 6000.0)
}

fn span(start: i64, len: u64) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

fn quantized(mut note: Note, value: OutputSpan) -> Note {
    note.timing.quantize = Some(value);
    note
}

fn timed_by_hand(mut note: Note, value: OutputSpan) -> Note {
    note.timing.manual = Some(value);
    note
}

/// 自動の値で開始が動いている音符。
fn moved_note() -> Note {
    quantized(still_note(), span(48480, 4800))
}

fn with_records(doc: &Document, records: &[(TrackId, Option<TimingRecord>)]) -> Document {
    let tracks: BTreeMap<_, _> = records
        .iter()
        .map(|(id, timing)| {
            let correction = TrackCorrection {
                key: None,
                timing: timing.clone(),
            };
            (*id, correction)
        })
        .collect();
    doc.with_auto_pitch(Some(AutoPitchRecord {
        tracks,
        reanalyzed: false,
    }))
}

fn is_off(reg: &TestRegistry, doc: &Document, record: &TimingRecord) -> bool {
    record_is_off(doc, &reg.registry, track(doc, VOCAL), record)
}

/// 今のテンポが `now`、記録の区切りが `recorded` のときに、ずれているか。 細かさは 16 分。
fn differs(reg: &TestRegistry, now: &[TempoSection], recorded: &[TempoSection]) -> bool {
    is_off(reg, &tempo_doc(now), &sixteenth(recorded))
}

fn applied(reg: &TestRegistry, doc: &Document, command: Command) -> Document {
    some(command.apply_to(doc, &reg.registry), "ドキュメントが変わる")
}

fn set_offset(id: TrackId, samples: i64) -> Command {
    Command::SetOffset {
        track: id,
        samples: FrameOffset(samples),
    }
}

fn set_bpm(bpm: f64) -> Command {
    Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm,
        keep_beats: false,
    }
}

fn set_bar_start(at: f64) -> Command {
    Command::SetBarStart { at: Seconds(at) }
}

// ---- 今の線の記録 ----

#[test]
fn the_current_record_holds_the_sections_in_vocal_source_seconds() {
    let reg = registry("timing-record-current");
    let marked = [
        TempoSection {
            on_detected_beats: true,
            ..section(None, 120.0, 0.5)
        },
        section(Some(8.0), 90.0, 8.0),
    ];
    // カラオケの開始位置補正は 48000 (起点は 1.0 秒)
    let doc = with_offset(&tempo_doc(&marked), KARAOKE, 48000);
    let cases = [(-24000, 2.0, 9.5), (0, 1.5, 9.0), (96000, -0.5, 7.0)];
    for (vocal_offset, bar_start, second_start) in cases {
        let doc = with_offset(&doc, VOCAL, vocal_offset);
        let found = current_record(
            &doc,
            &reg.registry,
            track(&doc, VOCAL),
            BeatResolution::Auto,
        );
        let expected = sixteenth(&[
            section(None, 120.0, bar_start),
            section(Some(second_start), 90.0, second_start),
        ]);
        assert_eq!(found, Some(expected), "{vocal_offset}");
    }
}

#[test]
fn there_is_no_current_record_without_a_tempo_an_origin_or_a_source() {
    let reg = registry("timing-record-none");
    let record_of = |doc: &Document| {
        current_record(
            doc,
            &reg.registry,
            track(doc, VOCAL),
            BeatResolution::Eighth,
        )
    };
    let eighth = timing_record(&plain(0.0), BeatResolution::Eighth);
    assert_eq!(record_of(&base_doc()), Some(eighth), "対照");
    assert_eq!(record_of(&without_tempo(&base_doc())), None, "テンポなし");
    let no_origin = with_tempo(
        &base_doc(),
        TempoOrigin::Track(TrackId(99)),
        Some(&plain(0.0)),
    );
    assert_eq!(record_of(&no_origin), None, "起点のトラックなし");
    let unregistered = doc_of(hash(9), &plain(0.0), vec![still_note()]);
    assert_eq!(record_of(&unregistered), None, "音源なし");
    // 起点が大きすぎると、区切りの始まりが区別できなくなる
    let broken = with_tempo(
        &base_doc(),
        TempoOrigin::Fixed(Seconds(1e300)),
        Some(&[
            section(None, 120.0, 0.0),
            section(Some(2.0), 90.0, 2.0),
            section(Some(4.0), 90.0, 4.0),
        ]),
    );
    assert_eq!(record_of(&broken), None, "壊れた値");
}

// ---- 線とずれたか ----

#[test]
fn moving_the_lines_puts_the_record_off_and_moving_them_back_clears_it() {
    let reg = registry("timing-record-move");
    let record = sixteenth(&plain(0.0));
    let base = base_doc();
    assert!(!is_off(&reg, &base, &record), "補正の直後");
    let cases = [
        ("BPM", set_bpm(121.0), set_bpm(120.0)),
        ("小節の頭", set_bar_start(0.01), set_bar_start(0.0)),
        (
            "カラオケの開始位置",
            set_offset(KARAOKE, 480),
            set_offset(KARAOKE, 0),
        ),
        (
            "ボーカルの開始位置",
            set_offset(VOCAL, 480),
            set_offset(VOCAL, 0),
        ),
    ];
    for (name, forward, back) in cases {
        let moved = applied(&reg, &base, forward);
        assert!(is_off(&reg, &moved, &record), "{name}");
        let restored = applied(&reg, &moved, back);
        assert!(!is_off(&reg, &restored, &record), "{name} を戻す");
    }
    assert!(is_off(&reg, &without_tempo(&base), &record), "テンポを消す");
}

#[test]
fn a_difference_of_1ms_is_off_and_a_smaller_one_is_not() {
    let reg = registry("timing-record-1ms");
    let cases = [
        (0.001, true),
        (0.000998, false),
        (0.0009, false),
        (-0.0009, false),
        (-0.001, true),
    ];
    for (bar_start, expected) in cases {
        let found = differs(&reg, &plain(0.0), &plain(bar_start));
        assert_eq!(found, expected, "{bar_start}");
    }
    // 48 フレームは 1 ms、43 フレームは約 0.9 ms
    let record = sixteenth(&plain(0.0));
    for (offset, expected) in [(48, true), (43, false), (-43, false), (-48, true)] {
        let doc = with_offset(&base_doc(), VOCAL, offset);
        assert_eq!(is_off(&reg, &doc, &record), expected, "{offset}");
    }
}

#[test]
fn a_line_without_a_partner_on_either_side_is_off() {
    let reg = registry("timing-record-count");
    // 本数は同じ (内側に 31 本ずつ) で、位置がずれる
    let slower = [section(None, 119.5, 0.0)];
    assert!(differs(&reg, &plain(0.0), &slower), "同じ本数");
    // 本数も違う
    let faster = [section(None, 121.0, 0.0)];
    assert!(differs(&reg, &plain(0.0), &faster), "違う本数");
    // 後半の線が倍。 少ないほうの線はすべて相手があるので、多いほうから調べて分かる
    let doubled = [section(None, 120.0, 0.0), section(Some(2.0), 240.0, 2.0)];
    assert!(differs(&reg, &plain(0.0), &doubled), "記録の線が多い");
    assert!(differs(&reg, &doubled, &plain(0.0)), "今の線が多い");
    assert!(!differs(&reg, &doubled, &doubled), "同じ線");
}

#[test]
fn a_line_within_1ms_of_an_end_does_not_count() {
    let reg = registry("timing-record-ends");
    // 終わり (4.1 秒) の近くに、片方にだけ線がある
    let near_end = |at: f64| [section(None, 120.0, 0.0), section(Some(at), 120.0, at)];
    for (at, expected) in [(4.0991, false), (4.0989, true)] {
        assert_eq!(differs(&reg, &plain(0.0), &near_end(at)), expected, "{at}");
        assert_eq!(differs(&reg, &near_end(at), &plain(0.0)), expected, "{at}");
    }
    // 始まりの近くに、片方にだけ線がある
    let near_start = |at: f64| [section(None, 120.0, at), section(Some(0.05), 120.0, 0.1)];
    for (at, expected) in [(0.0009, false), (0.0011, true)] {
        assert_eq!(
            differs(&reg, &plain(0.1), &near_start(at)),
            expected,
            "{at}"
        );
        assert_eq!(
            differs(&reg, &near_start(at), &plain(0.1)),
            expected,
            "{at}"
        );
    }
}

#[test]
fn a_line_near_an_end_can_still_be_the_partner_of_an_inner_line() {
    let reg = registry("timing-record-partner");
    // 0.0012 秒の線の相手は、端から 1 ms 以内の 0.0005 秒の線
    assert!(!differs(&reg, &plain(0.0005), &plain(0.0012)));
    assert!(!differs(&reg, &plain(0.0012), &plain(0.0005)));
    assert!(differs(&reg, &plain(0.0), &plain(0.0012)), "対照");
}

#[test]
fn changes_that_keep_the_lines_do_not_put_the_record_off() {
    let reg = registry("timing-record-kept");
    let record = sixteenth(&plain(0.0));
    let both = applied(&reg, &base_doc(), set_offset(KARAOKE, 480));
    assert!(is_off(&reg, &both, &record), "カラオケだけ動かした対照");
    let both = applied(&reg, &both, set_offset(VOCAL, 480));
    assert!(!is_off(&reg, &both, &record), "同じ量だけ動かす");

    // 0.125 秒は 16 分の線の間隔で、4 分の線の間隔の整数倍ではない
    let shifted = applied(&reg, &base_doc(), set_bar_start(0.125));
    assert!(
        !is_off(&reg, &shifted, &record),
        "小節の頭を線の間隔だけ動かす"
    );
    let quarter = timing_record(&plain(0.0), BeatResolution::Quarter);
    assert!(is_off(&reg, &shifted, &quarter), "記録の細かさで比べる");

    let signature = Command::SetTimeSignature {
        time_signature: TimeSignature::ThreeFour,
    };
    let signature = applied(&reg, &base_doc(), signature);
    assert!(!is_off(&reg, &signature, &record), "拍子だけを変える");
}

#[test]
fn a_line_exactly_half_an_interval_before_the_next_section_is_kept_after_moving_both_tracks() {
    let reg = registry("timing-record-half");
    // 16 分の線の間隔は 0.125 秒。 2.0 秒の線は、次の区切りの最初の線 (2.0625 秒) のちょうど半分手前で、残る
    let two = |second: f64| {
        [
            section(None, 120.0, 0.0),
            section(Some(second), 120.0, second),
        ]
    };
    // カラオケ 0.41 秒、ボーカル 0.44 秒の開始位置補正で補正し、両方を 0.7 秒動かす。 補正した側は、区切りの
    // 時刻の丸めで、間が半分をわずかに下回る
    let base = with_offset(&tempo_doc(&two(2.0625)), KARAOKE, 19680);
    let base = with_offset(&base, VOCAL, 21120);
    let record = current_record(
        &base,
        &reg.registry,
        track(&base, VOCAL),
        BeatResolution::Sixteenth,
    );
    let record = some(record, "記録");
    let moved = applied(&reg, &base, set_offset(KARAOKE, 53280));
    assert!(is_off(&reg, &moved, &record), "カラオケだけ動かした対照");
    let moved = applied(&reg, &moved, set_offset(VOCAL, 54720));
    assert!(!is_off(&reg, &moved, &record), "同じ量だけ動かす");

    // 半分より近くなると 2.0 秒の線がなくなり、記録の線の相手がなくなる
    assert!(
        differs(&reg, &two(2.0624), &two(2.0625)),
        "半分の線も比べる"
    );
}

#[test]
fn moving_tracks_of_different_sample_rates_by_the_same_time_keeps_the_lines() {
    // ハッシュ 1 は 48000 Hz、ハッシュ 2 は 44100 Hz で、どちらも 4.1 秒
    let reg = registry_with(
        "timing-record-rates",
        &[(1, 48000, 196_800), (2, 44100, 180_810)],
    );
    // 0.1 秒と 0.3 秒の開始位置補正で補正し、どちらも 0.7 秒後ろへ動かす
    let cases = [
        (hash(1), hash(2), [4800, 13230], [38400, 44100]),
        (hash(2), hash(1), [4410, 14400], [35280, 48000]),
    ];
    for (karaoke, vocal, before, after) in cases {
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, karaoke, "k".to_string())
            .with_track_added(TrackRole::CoverVocal, vocal, "v".to_string());
        let doc = with_tempo(&doc, TempoOrigin::Track(KARAOKE), Some(&plain(0.0)));
        let doc = with_offset(&with_offset(&doc, KARAOKE, before[0]), VOCAL, before[1]);
        let record = current_record(
            &doc,
            &reg.registry,
            track(&doc, VOCAL),
            BeatResolution::Sixteenth,
        );
        let record = some(record, "記録");
        let moved = applied(&reg, &doc, set_offset(KARAOKE, after[0]));
        assert!(is_off(&reg, &moved, &record), "カラオケだけ動かした対照");
        let moved = applied(&reg, &moved, set_offset(VOCAL, after[1]));
        assert!(!is_off(&reg, &moved, &record), "{before:?} -> {after:?}");
    }
}

#[test]
fn a_vocal_without_a_registered_source_is_not_off() {
    let reg = registry("timing-record-unregistered");
    let record = sixteenth(&plain(0.0));
    let registered = doc_of(hash(1), &plain(0.01), vec![still_note()]);
    assert!(is_off(&reg, &registered, &record), "対照");
    let unregistered = doc_of(hash(9), &plain(0.01), vec![still_note()]);
    assert!(!is_off(&reg, &unregistered, &record));
    assert!(!is_off(&reg, &without_tempo(&unregistered), &record));
}

#[test]
fn a_record_is_off_when_the_origin_cannot_be_found() {
    let reg = registry("timing-record-origin");
    let record = sixteenth(&plain(0.0));
    let no_origin = with_tempo(
        &base_doc(),
        TempoOrigin::Track(TrackId(99)),
        Some(&plain(0.0)),
    );
    assert!(is_off(&reg, &no_origin, &record));
}

#[test]
fn huge_values_that_cancel_each_other_are_compared_as_their_sum() {
    let reg = registry("timing-record-huge-values");
    // 起点と小節の頭が打ち消し合って、線は 0 秒から並ぶ
    let doc = with_tempo(&base_doc(), TempoOrigin::Fixed(Seconds(1e300)), None);
    let doc = with_tempo(&doc, doc.tempo().origin, Some(&plain(-1e300)));
    assert!(!is_off(&reg, &doc, &sixteenth(&plain(0.0))));
    assert!(is_off(&reg, &doc, &sixteenth(&plain(0.01))));
}

#[test]
fn only_the_first_day_of_an_impossibly_long_vocal_is_compared() {
    // 壊れたプロジェクトファイルの長さでも、線の列が際限なく大きくならない。 90000 秒の音源
    let reg = missing_source_registry("timing-record-huge-length", 4_320_000_000);
    let doc = base_doc();
    let changed_from = |at: f64| {
        let list = [section(None, 120.0, 0.0), section(Some(at), 121.0, at)];
        timing_record(&list, BeatResolution::Quarter)
    };
    assert!(is_off(&reg, &doc, &changed_from(86_300.0)));
    assert!(!is_off(&reg, &doc, &changed_from(86_500.0)));
}

/// ハッシュ 1 を、48000 Hz で `frames` フレームの参照切れの音源として登録した登録簿。
/// 壊れたプロジェクトファイルの長さを再現する。
fn missing_source_registry(label: &str, frames: u64) -> TestRegistry {
    let mut reg = registry_with(label, &[]);
    let pins = Arc::new(PcmPins::new());
    let source = Source {
        hash: hash(1),
        path: PathBuf::from("missing.wav"),
        sample_rate: 48000,
        channels: 1,
        frames: FrameCount(frames),
        generated: None,
    };
    let kind = MissingKind::NotFound {
        path: source.path.clone(),
    };
    let pin = pins.pin(Path::new("cache"), source.hash);
    reg.registry.register_missing(source, kind, pin);
    reg
}

/// `bpm` の区切り 1 つ。
fn at_bpm(bpm: f64) -> Vec<TempoSection> {
    vec![section(None, bpm, 0.0)]
}

#[test]
fn the_compared_length_is_also_limited_by_the_number_of_lines() {
    use BeatResolution::{Quarter, SixteenthTriplet};
    // 最後の区切りだけが壊れた BPM
    let partly_huge = [section(None, 120.0, 0.0), section(Some(9.0), 1e300, 9.0)];
    let cases = [
        // ふつうの曲は、ボーカルの長さのまま
        (at_bpm(120.0), at_bpm(120.0), SixteenthTriplet, 300.0, 300.0),
        // 300 BPM の 16 分 3 連は 1/30 秒ごとで、100 万本は約 9.3 時間
        (
            at_bpm(300.0),
            at_bpm(300.0),
            SixteenthTriplet,
            33_000.0,
            33_000.0,
        ),
        (
            at_bpm(300.0),
            at_bpm(300.0),
            SixteenthTriplet,
            90_000.0,
            33_333.333_333,
        ),
        // 線の間隔が広ければ 24 時間まで
        (at_bpm(120.0), at_bpm(120.0), Quarter, 1e14, 86_400.0),
        (at_bpm(5e-324), at_bpm(5e-324), Quarter, 1e14, 86_400.0),
        // 4 分音符は 1 ms で下げ止まり、16 分 3 連は 1/6000 秒ごと。 片方の区切りだけでも抑える
        (
            at_bpm(1e300),
            at_bpm(1e300),
            SixteenthTriplet,
            1e14,
            166.666_667,
        ),
        (
            at_bpm(1e300),
            at_bpm(120.0),
            SixteenthTriplet,
            1e14,
            166.666_667,
        ),
        (
            at_bpm(120.0),
            at_bpm(1e300),
            SixteenthTriplet,
            1e14,
            166.666_667,
        ),
        (
            partly_huge.to_vec(),
            at_bpm(120.0),
            SixteenthTriplet,
            1e14,
            166.666_667,
        ),
    ];
    for (recorded, current, resolution, length, expected) in cases {
        let recorded = timing_record(&recorded, resolution);
        let current = timing_record(&current, resolution);
        let found = compared_seconds(&recorded, &current, length);
        assert!(
            (found - expected).abs() < 1e-5,
            "{found} と {expected}: {recorded:?} {current:?} {length}"
        );
    }
}

#[test]
fn a_difference_is_found_only_within_the_line_limit() {
    // 300 BPM の 16 分 3 連は、約 33000 秒で 100 万本になる。 90000 秒の音源
    let reg = missing_source_registry("timing-record-line-limit", 4_320_000_000);
    let doc = tempo_doc(&at_bpm(300.0));
    let changed_from = |at: f64| {
        let list = [section(None, 300.0, 0.0), section(Some(at), 301.0, at)];
        timing_record(&list, BeatResolution::SixteenthTriplet)
    };
    assert!(is_off(&reg, &doc, &changed_from(33_000.0)), "上限の中");
    assert!(!is_off(&reg, &doc, &changed_from(33_700.0)), "上限の外");
}

#[test]
fn huge_bpm_and_length_are_compared_without_running_out_of_memory() {
    // 抑えないと、線の列が 5 億本を超える
    let reg = missing_source_registry("timing-record-huge-bpm", u64::MAX);
    let record = |bpm: f64| timing_record(&at_bpm(bpm), BeatResolution::SixteenthTriplet);
    let huge = tempo_doc(&at_bpm(1e300));
    let ordinary = tempo_doc(&at_bpm(120.0));
    assert!(!is_off(&reg, &huge, &record(1e300)), "両方");
    assert!(is_off(&reg, &ordinary, &record(1e300)), "記録だけ");
    assert!(is_off(&reg, &huge, &record(120.0)), "今の区切りだけ");
}

// ---- 知らせるか ----

#[test]
fn only_a_track_with_a_note_moved_by_the_auto_value_is_reported() {
    let reg = registry("timing-record-report");
    // 今の線と 10 ms ずれた記録
    let old = sixteenth(&plain(0.01));
    let report = |notes: Vec<Note>, records: &[(TrackId, Option<TimingRecord>)]| {
        let doc = with_records(&doc_of(hash(1), &plain(0.0), notes), records);
        has_timing_off_the_lines(&doc, &reg.registry)
    };
    let off = [(VOCAL, Some(old.clone()))];
    assert!(report(vec![moved_note()], &off), "動いた音符が 1 つ");
    assert!(!report(vec![still_note()], &off), "動いた音符がない");
    let by_hand = timed_by_hand(moved_note(), span(48960, 4800));
    assert!(!report(vec![by_hand], &off), "手で決めた音符だけ");
    let longer = quantized(still_note(), span(48000, 5000));
    assert!(!report(vec![longer], &off), "長さだけが違う");
    assert!(!report(vec![moved_note()], &[(VOCAL, None)]), "記録がない");
    let other = [(OTHER_VOCAL, Some(old.clone()))];
    assert!(!report(vec![moved_note()], &other), "別のトラックの記録");
    let current = [(VOCAL, Some(sixteenth(&plain(0.0))))];
    assert!(!report(vec![moved_note()], &current), "線がずれていない");

    let no_correction = doc_of(hash(1), &plain(0.0), vec![moved_note()]);
    assert!(!has_timing_off_the_lines(&no_correction, &reg.registry));
}

#[test]
fn any_one_track_off_the_lines_is_reported() {
    let reg = registry("timing-record-any");
    let doc = base_doc().with_track_added(TrackRole::CoverVocal, hash(1), "w".to_string());
    let doc = some(
        doc.with_track_analysis(OTHER_VOCAL, Some(analysis_of(vec![vec![moved_note()]]))),
        "解析結果",
    );
    let records = |second: TimingRecord| {
        [
            (VOCAL, Some(sixteenth(&plain(0.0)))),
            (OTHER_VOCAL, Some(second)),
        ]
    };
    let off = with_records(&doc, &records(sixteenth(&plain(0.01))));
    assert!(has_timing_off_the_lines(&off, &reg.registry));
    let kept = with_records(&doc, &records(sixteenth(&plain(0.0))));
    assert!(!has_timing_off_the_lines(&kept, &reg.registry));
}

#[test]
fn the_session_judges_the_last_committed_version() {
    let tmp = TempDir::new("timing-record-session");
    let path = tmp.write("source.wav", &wav_pcm16(1, 48000, &vec![0i16; 96_000]));
    let mut session = Session::new(config(tmp.cache_dir()));
    load_and_wait(&mut session, TrackRole::CoverVocal, &path);
    let source = session.document().tracks()[0].source;
    let doc = with_records(
        &doc_of(source, &plain(0.0), vec![moved_note()]),
        &[(VOCAL, Some(sixteenth(&plain(0.0))))],
    );
    session.reset_for_test(doc);
    assert!(!session.timing_is_off_the_lines(), "補正の直後");

    assert!(session.begin_transaction());
    session.update_transaction(set_offset(VOCAL, 480));
    assert!(!session.timing_is_off_the_lines(), "操作の途中");
    assert!(session.commit_transaction());
    assert!(session.timing_is_off_the_lines(), "確定した後");
    assert!(session.undo());
    assert!(!session.timing_is_off_the_lines(), "元に戻す");
    assert!(session.redo());
    assert!(session.timing_is_off_the_lines(), "やり直す");
}

// ---- 選んだ音符だけの補正の後の記録 ----

/// 今の線 (120 BPM、小節の頭 0) で、記録が `recorded` のドキュメントでの書き換え。
fn after_selected(
    reg: &TestRegistry,
    recorded: Option<TimingRecord>,
    resolution: BeatResolution,
    others_moved: bool,
) -> TimingRecordChange {
    let doc = with_records(&base_doc(), &[(VOCAL, recorded)]);
    record_after_selected(
        &doc,
        &reg.registry,
        track(&doc, VOCAL),
        resolution,
        others_moved,
    )
}

fn set(list: &[TempoSection], resolution: BeatResolution) -> TimingRecordChange {
    TimingRecordChange::Set(Some(timing_record(list, resolution)))
}

#[test]
fn the_record_is_replaced_when_no_note_of_the_old_lines_remains() {
    let reg = registry("timing-record-replace");
    let off = timing_record(&plain(0.01), BeatResolution::Quarter);
    let kept = timing_record(&plain(0.5), BeatResolution::Quarter);
    for recorded in [None, Some(off), Some(kept)] {
        let found = after_selected(&reg, recorded.clone(), BeatResolution::Auto, false);
        let expected = set(&plain(0.0), BeatResolution::Sixteenth);
        assert_eq!(found, expected, "{recorded:?}");
    }
}

#[test]
fn a_missing_record_is_added_with_the_current_lines() {
    let reg = registry("timing-record-add");
    let expected = set(&plain(0.0), BeatResolution::EighthTriplet);
    let found = after_selected(&reg, None, BeatResolution::EighthTriplet, true);
    assert_eq!(found, expected);
    // 記録の項目そのものがないトラックも同じ
    let doc = base_doc();
    let found = record_after_selected(
        &doc,
        &reg.registry,
        track(&doc, VOCAL),
        BeatResolution::EighthTriplet,
        true,
    );
    assert_eq!(found, expected);
}

#[test]
fn a_record_off_the_lines_is_kept_while_its_notes_remain() {
    let reg = registry("timing-record-off");
    let off = timing_record(&plain(0.01), BeatResolution::Sixteenth);
    for resolution in [BeatResolution::Sixteenth, BeatResolution::Quarter] {
        let found = after_selected(&reg, Some(off.clone()), resolution, true);
        assert_eq!(found, TimingRecordChange::Keep, "{resolution:?}");
    }
    // 残る音符がなければ置き換える (対照)
    let found = after_selected(&reg, Some(off), BeatResolution::Sixteenth, false);
    assert_eq!(found, set(&plain(0.0), BeatResolution::Sixteenth));
}

#[test]
fn a_record_on_the_lines_takes_the_finest_common_resolution() {
    use BeatResolution::{Eighth, EighthTriplet, Quarter, Sixteenth, SixteenthTriplet};
    let reg = registry("timing-record-common");
    let all = [Quarter, Eighth, EighthTriplet, Sixteenth, SixteenthTriplet];
    // 行は記録の細かさ、列は今の細かさ (`all` の順)。 `None` は変えない
    let table = [
        (Quarter, [None, None, None, None, None]),
        (Eighth, [Some(Quarter), None, Some(Quarter), None, None]),
        (
            EighthTriplet,
            [Some(Quarter), Some(Quarter), None, Some(Quarter), None],
        ),
        (
            Sixteenth,
            [
                Some(Quarter),
                Some(Eighth),
                Some(Quarter),
                None,
                Some(Eighth),
            ],
        ),
        (
            SixteenthTriplet,
            [
                Some(Quarter),
                Some(Eighth),
                Some(EighthTriplet),
                Some(Eighth),
                None,
            ],
        ),
    ];
    // 小節の頭を 0.5 秒にしても、どの細かさの線も今の線と同じ。 書く区切りは記録のもの
    let recorded_at = plain(0.5);
    for (recorded, row) in table {
        for (current, common) in all.into_iter().zip(row) {
            let record = timing_record(&recorded_at, recorded);
            let expected = common.map_or(TimingRecordChange::Keep, |resolution| {
                set(&recorded_at, resolution)
            });
            let found = after_selected(&reg, Some(record), current, true);
            assert_eq!(found, expected, "{recorded:?} と {current:?}");
        }
    }
    // `自動` は 16 分
    let record = timing_record(&recorded_at, SixteenthTriplet);
    let found = after_selected(&reg, Some(record), BeatResolution::Auto, true);
    assert_eq!(found, set(&recorded_at, Eighth));
}

#[test]
fn the_record_is_kept_without_a_tempo() {
    let reg = registry("timing-record-no-tempo");
    let found = |doc: &Document, others_moved: bool| {
        record_after_selected(
            doc,
            &reg.registry,
            track(doc, VOCAL),
            BeatResolution::Eighth,
            others_moved,
        )
    };
    let recorded = [(VOCAL, Some(sixteenth(&plain(0.0))))];
    let doc = with_records(&without_tempo(&base_doc()), &recorded);
    for others_moved in [false, true] {
        assert_eq!(found(&doc, others_moved), TimingRecordChange::Keep);
    }
    let with_tempo = with_records(&base_doc(), &recorded);
    assert_eq!(
        found(&with_tempo, false),
        set(&plain(0.0), BeatResolution::Eighth)
    );
}
