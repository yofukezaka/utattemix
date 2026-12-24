//! テンポ・拍子・キー・判定の反映のコマンドのテスト (f124 の M2〜M8)。 期待値は literal で書く。
//! 操作の時刻 `at` は出力時刻の秒、区切りの `start`・`bar_start` は起点からの秒。

use vox_model::{Estimated, SongKey, SongTempo};
use vox_testkit::wav_pcm16;

use crate::project_tests::Rig;
use crate::test_support::{
    TempDir, TestRegistry, config, key_of, l1_wav, load_and_wait, registry_with,
};
use crate::{
    BeatResolution, Command, Document, FrameOffset, KeyChoice, KeyMode, MusicalKey, Seconds,
    Session, SourceHash, TempoOrigin, TempoSection, TempoSections, TimeSignature, TrackId,
    TrackKey, TrackRole, tempo_origin_seconds,
};

/// カラオケ (48000 Hz) の識別子。 `tracks` が最初に加える。
const KARAOKE: TrackId = TrackId(1);
/// 歌ってみたボーカルの識別子。
const VOCAL: TrackId = TrackId(2);

fn hash(byte: u8) -> SourceHash {
    SourceHash([byte; 32])
}

/// ハッシュ 1 は 48000 Hz、ハッシュ 2 は 44100 Hz のソース。
fn registry(label: &str) -> TestRegistry {
    registry_with(label, &[(1, 48000, 10), (2, 44100, 10)])
}

fn with_offset(doc: &Document, id: TrackId, offset: i64) -> Document {
    let found = doc.tracks().iter().find(|track| track.id == id);
    let mut track = (**found.expect("トラックがある")).clone();
    track.offset = FrameOffset(offset);
    doc.with_track_replaced(track).expect("置き換えられる")
}

/// カラオケ (ハッシュ 1、開始位置補正 `offset` フレーム) と歌ってみたボーカル (ハッシュ 2) のドキュメント。
fn tracks(offset: i64) -> Document {
    let doc = Document::new()
        .with_track_added(TrackRole::Karaoke, hash(1), "k".to_string())
        .with_track_added(TrackRole::CoverVocal, hash(2), "v".to_string());
    with_offset(&doc, KARAOKE, offset)
}

fn section(start: Option<f64>, bpm: f64, bar_start: f64, mark: bool) -> TempoSection {
    TempoSection {
        start: start.map(Seconds),
        bpm,
        bar_start: Seconds(bar_start),
        on_detected_beats: mark,
    }
}

fn sections(list: &[TempoSection]) -> TempoSections {
    TempoSections::new(list.to_vec()).expect("区切りの条件を満たす")
}

fn with_layers(
    doc: &Document,
    detected: Option<&[TempoSection]>,
    manual: Option<&[TempoSection]>,
) -> Document {
    doc.with_tempo(SongTempo {
        layers: Estimated {
            detected: detected.map(sections),
            manual: manual.map(sections),
        },
        ..doc.tempo().clone()
    })
}

fn manual_of(doc: &Document) -> Vec<TempoSection> {
    let manual = doc.tempo().layers.manual.as_ref();
    manual.map_or_else(Vec::new, |sections| sections.as_slice().to_vec())
}

fn detected_of(doc: &Document) -> Vec<TempoSection> {
    let detected = doc.tempo().layers.detected.as_ref();
    detected.map_or_else(Vec::new, |sections| sections.as_slice().to_vec())
}

/// 適用した結果 (`None` ならアサーションで落とす)。
#[track_caller]
fn applied(command: &Command, doc: &Document, reg: &TestRegistry) -> Document {
    let result = command.apply_to(doc, &reg.registry);
    assert!(result.is_some(), "{command:?} はドキュメントを変える");
    result.unwrap()
}

#[track_caller]
fn refused(command: &Command, doc: &Document, reg: &TestRegistry) {
    assert_eq!(command.apply_to(doc, &reg.registry), None, "{command:?}");
}

fn bpm(at: f64, bpm: f64) -> Command {
    Command::SetTempoBpm {
        at: Seconds(at),
        bpm,
        keep_beats: false,
    }
}

/// 半分・2 倍。
fn scaled_bpm(at: f64, bpm: f64) -> Command {
    Command::SetTempoBpm {
        at: Seconds(at),
        bpm,
        keep_beats: true,
    }
}

fn bar_start(at: f64) -> Command {
    Command::SetBarStart { at: Seconds(at) }
}

fn add_section(at: f64) -> Command {
    Command::AddTempoSection { at: Seconds(at) }
}

fn remove_section(at: f64) -> Command {
    Command::RemoveTempoSection { at: Seconds(at) }
}

fn signature(time_signature: TimeSignature) -> Command {
    Command::SetTimeSignature { time_signature }
}

fn candidates(tonic: u8) -> [MusicalKey; 3] {
    [
        key_of(tonic, KeyMode::Major),
        key_of(tonic, KeyMode::Minor),
        key_of(tonic + 1, KeyMode::Major),
    ]
}

fn analysis(tempo: Option<&[TempoSection]>, key: Option<[MusicalKey; 3]>) -> Command {
    analysis_of(KARAOKE, hash(1), tempo, key)
}

fn analysis_of(
    track: TrackId,
    source: SourceHash,
    tempo: Option<&[TempoSection]>,
    key: Option<[MusicalKey; 3]>,
) -> Command {
    Command::ApplyKaraokeAnalysis {
        track,
        source,
        tempo: tempo.map(sections),
        key,
    }
}

fn track_key(track: TrackId, key: TrackKey) -> Command {
    Command::SetTrackKey { track, key }
}

/// 48000 Hz、1000 フレームのカラオケを読み込んだセッション。 ソースは `hash` で参照する。
struct Fixture {
    // セッション (メモリマップを持つ) を、一時フォルダより先に解放する
    session: Session,
    source: SourceHash,
    _tmp: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Fixture {
        let tmp = TempDir::new(label);
        let path = tmp.write("source.wav", &wav_pcm16(1, 48000, &[0i16; 1000]));
        let mut session = Session::new(config(tmp.cache_dir()));
        load_and_wait(&mut session, TrackRole::Karaoke, &path);
        let source = session.document().tracks()[0].source;
        Fixture {
            session,
            source,
            _tmp: tmp,
        }
    }

    /// カラオケ (開始位置補正 `offset`) と歌ってみたボーカルの、履歴が空のドキュメントにする。
    fn reset(&mut self, offset: i64, edit: impl FnOnce(&Document) -> Document) {
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, self.source, "k".to_string())
            .with_track_added(TrackRole::CoverVocal, self.source, "v".to_string());
        let doc = edit(&with_offset(&doc, KARAOKE, offset));
        self.session.reset_for_test(doc);
    }

    fn origin(&self) -> Option<Seconds> {
        tempo_origin_seconds(self.session.document(), self.session.registry())
    }
}

// ---- 起点の出力時刻 (M3) ----

#[test]
fn m3_the_bar_time_moves_with_the_karaoke_offset() {
    let reg = registry("m3");
    let manual = [section(None, 120.0, 0.5, false)];
    // (カラオケの開始位置補正, 小節の頭の出力時刻)
    for (offset, bar_time) in [(-48000, -0.5), (0, 0.5), (48000, 1.5)] {
        let doc = with_layers(&tracks(0), None, Some(&manual));
        let before = doc.tempo().clone();
        let moved = if offset == 0 {
            doc
        } else {
            let command = Command::SetOffset {
                track: KARAOKE,
                samples: FrameOffset(offset),
            };
            applied(&command, &doc, &reg)
        };
        assert_eq!(moved.tempo(), &before, "{offset}");
        let origin = tempo_origin_seconds(&moved, &reg.registry);
        assert_eq!(
            origin.map(|origin| origin.0 + manual_of(&moved)[0].bar_start.0),
            Some(bar_time),
            "{offset}"
        );
    }
}

#[test]
fn m3_a_transaction_draft_uses_the_same_origin_rule() {
    let mut fixture = Fixture::new("m3-tx");
    let manual = [section(None, 120.0, 0.5, false)];
    fixture.reset(0, |doc| with_layers(doc, None, Some(&manual)));
    let before = fixture.session.document().tempo().clone();
    assert_eq!(fixture.origin(), Some(Seconds(0.0)));

    assert!(fixture.session.begin_transaction());
    fixture.session.update_transaction(Command::SetOffset {
        track: KARAOKE,
        samples: FrameOffset(24000),
    });
    assert_eq!(fixture.session.document().tempo(), &before);
    assert_eq!(fixture.origin(), Some(Seconds(0.5)));
}

#[test]
fn tempo_origin_seconds_of_a_fixed_origin_and_of_a_missing_track_or_source() {
    let reg = registry("origin");
    let origin_of = |origin: TempoOrigin, doc: Document| {
        let doc = doc.with_tempo(SongTempo {
            origin,
            ..SongTempo::default()
        });
        tempo_origin_seconds(&doc, &reg.registry)
    };
    assert_eq!(
        origin_of(TempoOrigin::Fixed(Seconds(2.5)), Document::new()),
        Some(Seconds(2.5))
    );
    assert_eq!(
        origin_of(TempoOrigin::Track(KARAOKE), tracks(-24000)),
        Some(Seconds(-0.5))
    );
    assert_eq!(
        origin_of(TempoOrigin::Track(TrackId(9)), tracks(48000)),
        None
    );
    let unregistered =
        Document::new().with_track_added(TrackRole::Karaoke, hash(9), "k".to_string());
    assert_eq!(origin_of(TempoOrigin::Track(KARAOKE), unregistered), None);
}

// ---- 起点の移し替え (M4) ----

#[test]
fn m4_removing_the_origin_karaoke_keeps_the_bar_time_and_undo_restores_it() {
    let mut fixture = Fixture::new("m4-remove");
    let tmp = TempDir::new("m4-remove-second");
    let path = tmp.write("second.wav", &wav_pcm16(1, 44100, &[1i16; 1000]));
    load_and_wait(&mut fixture.session, TrackRole::Karaoke, &path);
    let second = fixture.session.document().tracks()[1].source;
    assert_ne!(second, fixture.source);

    // 1 本目は 48000 Hz で +0.5 秒、2 本目は 44100 Hz で -0.25 秒
    let doc = Document::new()
        .with_track_added(TrackRole::Karaoke, fixture.source, "a".to_string())
        .with_track_added(TrackRole::Karaoke, second, "b".to_string());
    let doc = with_offset(&with_offset(&doc, TrackId(1), 24000), TrackId(2), -11025);
    let layer = [section(None, 120.0, 0.25, false)];
    fixture
        .session
        .reset_for_test(with_layers(&doc, Some(&layer), Some(&layer)));
    let bar_times = |fixture: &Fixture| {
        let doc = fixture.session.document();
        let origin = fixture.origin().map(|origin| origin.0);
        (
            origin.map(|origin| origin + detected_of(doc)[0].bar_start.0),
            origin.map(|origin| origin + manual_of(doc)[0].bar_start.0),
        )
    };
    assert_eq!(bar_times(&fixture), (Some(0.75), Some(0.75)));
    let before = (**fixture.session.document()).clone();

    assert!(
        fixture
            .session
            .apply(Command::RemoveTrack { track: KARAOKE })
    );
    let after = fixture.session.document();
    assert_eq!(after.tempo().origin, TempoOrigin::Track(TrackId(2)));
    assert_eq!(manual_of(after)[0].bar_start, Seconds(1.0));
    assert_eq!(bar_times(&fixture), (Some(0.75), Some(0.75)));

    assert!(fixture.session.apply(Command::SetOffset {
        track: TrackId(2),
        samples: FrameOffset(33075),
    }));
    assert_eq!(bar_times(&fixture), (Some(1.75), Some(1.75)));

    assert!(fixture.session.undo());
    assert!(fixture.session.undo());
    assert_eq!(**fixture.session.document(), before);
    assert_eq!(bar_times(&fixture), (Some(0.75), Some(0.75)));
}

#[test]
fn m4_adding_the_first_karaoke_is_undone_in_one_step_with_the_origin() {
    let mut fixture = Fixture::new("m4-add");
    let layer = [section(None, 120.0, 0.25, false)];
    let empty = with_layers(&Document::new(), None, Some(&layer));
    let empty = empty.with_tempo(SongTempo {
        origin: TempoOrigin::Fixed(Seconds(2.0)),
        ..empty.tempo().clone()
    });
    fixture.session.reset_for_test(empty.clone());

    assert!(fixture.session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source: fixture.source,
        name: "k".to_string(),
    }));
    let added = fixture.session.document();
    assert_eq!(added.tempo().origin, TempoOrigin::Track(KARAOKE));
    assert_eq!(manual_of(added)[0].bar_start, Seconds(2.25));
    assert_eq!(fixture.session.history_len(), 1);

    assert!(fixture.session.undo());
    assert_eq!(**fixture.session.document(), empty);
}

// ---- 判定値に戻す (M2) ----

#[test]
fn m2_reset_tempo_removes_only_the_manual_layer() {
    let reg = registry("m2-tempo");
    let detected = [section(None, 120.0, 0.0, true)];
    let manual = [section(None, 90.0, 0.5, false)];
    let base = applied(&signature(TimeSignature::ThreeFour), &tracks(0), &reg);

    let both = with_layers(&base, Some(&detected), Some(&manual));
    let reset = applied(&Command::ResetTempo, &both, &reg);
    assert_eq!(manual_of(&reset), []);
    assert_eq!(detected_of(&reset), detected);
    assert_eq!(reset.tempo().time_signature, TimeSignature::ThreeFour);

    refused(
        &Command::ResetTempo,
        &with_layers(&base, Some(&detected), None),
        &reg,
    );
    refused(
        &Command::ResetTempo,
        &with_layers(&base, None, Some(&manual)),
        &reg,
    );
    refused(&Command::ResetTempo, &base, &reg);
}

#[test]
fn m2_reset_key_removes_only_the_manual_key() {
    let reg = registry("m2-key");
    let detected = Some(candidates(4));
    let manual = Some(KeyChoice::NoKey);
    let with_key = |detected, manual| tracks(0).with_song_key(SongKey { detected, manual });

    let reset = applied(&Command::ResetKey, &with_key(detected, manual), &reg);
    assert_eq!(
        reset.song_key(),
        &SongKey {
            detected,
            manual: None
        }
    );
    refused(&Command::ResetKey, &with_key(detected, None), &reg);
    refused(&Command::ResetKey, &with_key(None, manual), &reg);
    refused(&Command::ResetKey, &with_key(None, None), &reg);
}

#[test]
fn set_key_to_the_effective_detected_key_makes_it_manual() {
    let reg = registry("setkey-detected");
    let doc = tracks(0).with_song_key(SongKey {
        detected: Some(candidates(4)),
        manual: None,
    });
    let same = Command::SetKey {
        key: Some(key_of(4, KeyMode::Major)),
    };
    let confirmed = applied(&same, &doc, &reg);
    assert_eq!(
        confirmed.song_key(),
        &SongKey {
            detected: Some(candidates(4)),
            manual: Some(KeyChoice::Key(key_of(4, KeyMode::Major))),
        }
    );
    // 手の値と同じキーは、何も変えない
    refused(&same, &confirmed, &reg);
    let other = Command::SetKey {
        key: Some(key_of(4, KeyMode::Minor)),
    };
    assert_eq!(
        applied(&other, &doc, &reg).song_key().manual,
        Some(KeyChoice::Key(key_of(4, KeyMode::Minor)))
    );
}

// ---- テンポの操作 (M6) ----

/// 起点 1.0 秒。 BPM 120 の区切りと、起点から 10.0 秒で始まる BPM 150 の区切り。
fn two_sections() -> [TempoSection; 2] {
    [
        section(None, 120.0, 0.0, false),
        section(Some(10.0), 150.0, 10.0, false),
    ]
}

fn two_section_doc() -> Document {
    with_layers(&tracks(48000), None, Some(&two_sections()))
}

/// (1 つ目の BPM, 2 つ目の BPM)
fn bpms_after(at: f64) -> (f64, f64) {
    let reg = registry("m6-bpms");
    let manual = manual_of(&applied(&bpm(at, 130.0), &two_section_doc(), &reg));
    assert_eq!(manual.len(), 2);
    (manual[0].bpm, manual[1].bpm)
}

#[test]
fn m6_the_operation_changes_only_the_section_at_the_position() {
    assert_eq!(bpms_after(11.0), (120.0, 130.0));
    assert_eq!(bpms_after(10.999), (130.0, 150.0));
    // 始まりの手前 1 µs までは、その区切りとみなす
    assert_eq!(bpms_after(10.999_999_5), (120.0, 130.0));
    assert_eq!(bpms_after(10.999_998), (130.0, 150.0));
}

#[test]
fn m6_a_position_just_at_a_section_start_survives_the_rounding_of_the_origin() {
    let reg = registry("m6-rounding");
    let manual = [
        section(None, 120.0, 0.0, false),
        section(Some(0.1), 150.0, 0.1, false),
    ];
    // 44100 Hz のカラオケで、起点は 1/3 秒と 1/4 秒。 1/4 秒は、引き戻した時刻が 0.09999999999999998 になる
    for offset in [14700, 11025] {
        let doc = Document::new().with_track_added(TrackRole::Karaoke, hash(2), "k".to_string());
        let doc = with_offset(&doc, KARAOKE, offset);
        let doc = with_layers(&doc, None, Some(&manual));
        let command = bpm(offset as f64 / 44100.0 + 0.1, 130.0);

        let changed = manual_of(&applied(&command, &doc, &reg));
        assert_eq!((changed[0].bpm, changed[1].bpm), (120.0, 130.0), "{offset}");
    }
}

#[test]
fn m6_the_bpm_input_is_clamped_to_the_range() {
    let reg = registry("m6-clamp");
    let doc = with_layers(&tracks(0), None, Some(&[section(None, 120.0, 0.0, false)]));
    for (input, expected) in [(19.99, 20.0), (20.0, 20.0), (400.0, 400.0), (400.01, 400.0)] {
        let changed = applied(&bpm(0.0, input), &doc, &reg);
        assert_eq!(manual_of(&changed)[0].bpm, expected, "{input}");
    }
}

#[test]
fn m6_halving_and_doubling_outside_the_range_is_none() {
    let reg = registry("m6-scale");
    let doc_of = |current: f64| {
        with_layers(
            &tracks(0),
            None,
            Some(&[section(None, current, 0.0, false)]),
        )
    };
    for (current, next) in [(200.0, 400.0), (40.0, 20.0)] {
        let changed = applied(&scaled_bpm(0.0, next), &doc_of(current), &reg);
        assert_eq!(manual_of(&changed)[0].bpm, next);
    }
    for (current, next) in [(200.1, 400.2), (39.9, 19.95)] {
        refused(&scaled_bpm(0.0, next), &doc_of(current), &reg);
    }
}

#[test]
fn m6_without_a_tempo_only_the_bpm_input_creates_one_section_at_the_origin() {
    let reg = registry("m6-none");
    let doc = tracks(48000);
    let created = applied(&bpm(5.0, 120.0), &doc, &reg);
    assert_eq!(manual_of(&created), [section(None, 120.0, 0.0, false)]);
    assert_eq!(detected_of(&created), []);
    assert_eq!(created.tempo().origin, TempoOrigin::Track(KARAOKE));
    assert_eq!(
        manual_of(&applied(&bpm(5.0, 10.0), &doc, &reg))[0].bpm,
        20.0
    );

    for command in [
        scaled_bpm(5.0, 120.0),
        bar_start(5.0),
        add_section(5.0),
        remove_section(5.0),
        Command::ResetTempo,
    ] {
        refused(&command, &doc, &reg);
    }
}

#[test]
fn m6_a_tempo_operation_on_a_detected_tempo_copies_it_to_the_manual_layer() {
    let reg = registry("m6-copy");
    let detected = [
        section(None, 120.0, 0.0, true),
        section(Some(10.0), 150.0, 10.0, true),
    ];
    let doc = with_layers(&tracks(0), Some(&detected), None);
    assert!(doc.tempo().layers.is_estimated());

    // 同じ値の確定でも、写しただけの手の値を作る。 印は残る
    let confirmed = applied(&bpm(0.0, 120.0), &doc, &reg);
    assert_eq!(manual_of(&confirmed), detected);
    assert_eq!(detected_of(&confirmed), detected);
    assert!(!confirmed.tempo().layers.is_estimated());
    // 手の値があるときの同じ値は、何も変えない
    refused(&bpm(0.0, 120.0), &confirmed, &reg);

    let changed = applied(&bpm(0.0, 100.0), &doc, &reg);
    assert_eq!(
        manual_of(&changed),
        [section(None, 100.0, 0.0, false), detected[1]]
    );
    assert_eq!(detected_of(&changed), detected);
}

#[test]
fn m6_add_tempo_section_copies_the_bpm_and_the_mark() {
    let reg = registry("m6-add");
    for (mark, bar) in [(true, 2.0), (false, 2.0625)] {
        let detected = [section(None, 120.0, 0.0, mark)];
        let doc =
            with_layers(&tracks(48000), Some(&detected), None).with_analyzed_karaoke(Some(KARAOKE));
        let added = applied(&add_section(3.0625), &doc, &reg);
        assert_eq!(
            manual_of(&added),
            [detected[0], section(Some(bar), 120.0, bar, mark)]
        );
    }
}

#[test]
fn m6_add_tempo_section_where_a_section_already_starts_is_none() {
    let reg = registry("m6-add-same");
    let doc = two_section_doc();
    refused(&add_section(11.0), &doc, &reg);
    refused(&add_section(11.000_000_5), &doc, &reg);
    refused(&add_section(10.999_999_5), &doc, &reg);
    assert_eq!(
        manual_of(&applied(&add_section(11.000_002), &doc, &reg)).len(),
        3
    );
    assert_eq!(
        manual_of(&applied(&add_section(10.999_998), &doc, &reg)).len(),
        3
    );
    // 最初の区切りは始まりを持たないので、小節の頭の位置にも足せる
    assert_eq!(
        manual_of(&applied(&add_section(1.0), &doc, &reg))[1],
        section(Some(0.0), 120.0, 0.0, false)
    );
}

#[test]
fn m6_set_bar_start_changes_only_the_section_at_the_position() {
    let reg = registry("m6-bar");
    let doc = two_section_doc();
    let moved = applied(&bar_start(11.5), &doc, &reg);
    assert_eq!(
        manual_of(&moved),
        [two_sections()[0], section(Some(10.0), 150.0, 10.5, false)]
    );
    // 今の小節の頭と同じ位置は、何も変えない
    refused(&bar_start(11.0), &doc, &reg);
}

#[test]
fn m6_set_bar_start_keeps_the_value_that_differs_only_by_the_rounding_of_the_origin() {
    let reg = registry("m6-bar-rounding");
    // 起点は 0.25 秒。 0.35 - 0.25 は 0.09999999999999998 になる
    let layer = [section(None, 120.0, 0.1, false)];
    let doc = with_layers(&tracks(12000), None, Some(&layer));
    refused(&bar_start(0.35), &doc, &reg);
    let moved = manual_of(&applied(&bar_start(0.351), &doc, &reg));
    assert!(
        (moved[0].bar_start.0 - 0.101).abs() < 1e-12,
        "{:?}",
        moved[0].bar_start
    );

    // 判定値だけのときは、手の値への写しで版ができる。 小節の頭は判定値のまま
    let detected = with_layers(&tracks(12000), Some(&layer), None);
    let copied = applied(&bar_start(0.35), &detected, &reg);
    assert_eq!(manual_of(&copied), layer);
}

#[test]
fn m6_remove_tempo_section_extends_the_previous_one() {
    let reg = registry("m6-remove");
    let doc = two_section_doc();
    let removed = applied(&remove_section(11.0), &doc, &reg);
    assert_eq!(manual_of(&removed), [two_sections()[0]]);
    refused(&remove_section(10.999), &doc, &reg);

    // 中の区切りを消すと、後ろの区切りは残る
    let three = [
        two_sections()[0],
        two_sections()[1],
        section(Some(20.0), 90.0, 20.0, false),
    ];
    let doc = with_layers(&tracks(48000), None, Some(&three));
    let removed = applied(&remove_section(11.0), &doc, &reg);
    assert_eq!(manual_of(&removed), [three[0], three[2]]);
}

#[test]
fn m6_the_time_signature_changes_only_the_time_signature() {
    let reg = registry("m6-signature");
    let detected = [section(None, 120.0, 0.25, true)];
    let doc = with_layers(&tracks(0), Some(&detected), None);
    let changed = applied(&signature(TimeSignature::SixEight), &doc, &reg);
    assert_eq!(changed.tempo().time_signature, TimeSignature::SixEight);
    assert_eq!(changed.tempo().layers, doc.tempo().layers);
    assert!(changed.tempo().layers.is_estimated());
    refused(&signature(TimeSignature::FourFour), &doc, &reg);
}

#[test]
fn m6_non_finite_values_and_a_missing_origin_are_none() {
    let reg = registry("m6-finite");
    let doc = two_section_doc();
    let empty = tracks(48000);
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for command in [
            bpm(value, 130.0),
            bpm(11.0, value),
            bar_start(value),
            add_section(value),
            remove_section(value),
        ] {
            refused(&command, &doc, &reg);
        }
        refused(&bpm(value, 130.0), &empty, &reg);
        refused(&bpm(0.0, value), &empty, &reg);
    }

    let missing = doc.with_tempo(SongTempo {
        origin: TempoOrigin::Track(TrackId(9)),
        ..doc.tempo().clone()
    });
    for command in [
        bpm(11.0, 130.0),
        bar_start(11.5),
        add_section(12.0),
        remove_section(11.0),
    ] {
        applied(&command, &doc, &reg);
        refused(&command, &missing, &reg);
    }
}

// ---- 小節の頭と吸い付き (M7) ----

/// 起点 0 秒。 判定値の区切りだけを持ち、使うカラオケを判定済み。
fn snap_doc(detected: &[TempoSection]) -> Document {
    with_layers(&tracks(0), Some(detected), None).with_analyzed_karaoke(Some(KARAOKE))
}

/// `SetBarStart` の後の、区切り `index` の小節の頭。
#[track_caller]
fn bar_after(doc: &Document, at: f64, index: usize) -> f64 {
    let reg = registry("m7-bar");
    manual_of(&applied(&bar_start(at), doc, &reg))[index]
        .bar_start
        .0
}

#[test]
fn m7_a_marked_section_snaps_to_the_nearest_eighth() {
    let marked = snap_doc(&[section(None, 120.0, 0.0, true)]);
    assert_eq!(bar_after(&marked, 1.124, 0), 1.0);
    assert_eq!(bar_after(&marked, 1.125, 0), 1.25);
    assert_eq!(bar_after(&marked, 1.126, 0), 1.25);

    let unmarked = snap_doc(&[section(None, 120.0, 0.0, false)]);
    assert_eq!(bar_after(&unmarked, 1.124, 0), 1.124);
}

#[test]
fn m7_the_snapped_position_stays_inside_the_section() {
    // 始まりより下になる位置は、始まりにそろえる
    let doc = snap_doc(&[
        section(None, 120.0, 0.0, true),
        section(Some(1.1), 120.0, 1.35, true),
    ]);
    assert_eq!(bar_after(&doc, 1.2, 1), 1.1);

    // 次の区切りの始まりより前の、最も近い位置は範囲の中
    let next_at = |start: f64| {
        snap_doc(&[
            section(None, 120.0, 0.0, true),
            section(Some(start), 120.0, start, true),
        ])
    };
    assert_eq!(bar_after(&next_at(2.1), 2.09, 0), 2.0);
    // 最も近い 2.25 は範囲の外なので、範囲の中で最も近い位置にする
    assert_eq!(bar_after(&next_at(2.2), 2.19, 0), 2.0);
    // 次の区切りの始まりと同じ位置は、範囲に含まない
    assert_eq!(bar_after(&next_at(2.25), 2.2, 0), 2.0);

    // 最も近い 1.0 は範囲の手前なので、範囲の中の 1.25 にする
    let after = snap_doc(&[
        section(None, 120.0, 0.0, true),
        section(Some(1.05), 120.0, 0.0, true),
    ]);
    assert_eq!(bar_after(&after, 1.1, 1), 1.25);

    // 始まりの手前 1 µs までの位置は範囲の中で、始まりにそろえる
    let just_before = snap_doc(&[
        section(None, 120.0, 0.0, true),
        section(Some(1.000_000_5), 120.0, 0.0, true),
    ]);
    assert_eq!(bar_after(&just_before, 1.05, 1), 1.000_000_5);

    // 範囲の中に 8 分音符の位置がなければ、そのままの位置
    let no_eighth = snap_doc(&[
        section(None, 120.0, 0.0, true),
        section(Some(1.05), 120.0, 0.0, true),
        section(Some(1.2), 120.0, 1.2, true),
    ]);
    assert_eq!(bar_after(&no_eighth, 1.1, 1), 1.1);
}

#[test]
fn m7_add_tempo_section_snaps_like_the_bar_start() {
    let reg = registry("m7-add");
    let doc = snap_doc(&[section(None, 120.0, 0.0, true)]);
    let added = manual_of(&applied(&add_section(1.126), &doc, &reg));
    assert_eq!(added[1], section(Some(1.25), 120.0, 1.25, true));
}

#[test]
fn m7_changing_the_bpm_removes_the_mark_but_scaling_and_confirming_keep_it() {
    let reg = registry("m7-mark");
    let doc = snap_doc(&[section(None, 120.0, 0.0, true)]);
    let mark_after = |command: Command| manual_of(&applied(&command, &doc, &reg))[0];

    assert_eq!(
        mark_after(bpm(0.0, 121.0)),
        section(None, 121.0, 0.0, false)
    );
    assert_eq!(
        mark_after(scaled_bpm(0.0, 60.0)),
        section(None, 60.0, 0.0, true)
    );
    assert_eq!(mark_after(bpm(0.0, 120.0)), section(None, 120.0, 0.0, true));
}

#[test]
fn m7_snapping_needs_the_used_karaoke_to_be_analyzed_or_no_karaoke() {
    let marked = [section(None, 120.0, 0.0, true)];
    let doc = with_layers(&tracks(0), Some(&marked), None);
    assert_eq!(bar_after(&doc, 1.124, 0), 1.124, "未判定");
    let replaced = doc.with_analyzed_karaoke(Some(TrackId(9)));
    assert_eq!(bar_after(&replaced, 1.124, 0), 1.124, "別のカラオケで判定");

    // カラオケがなければ吸い付く
    let without =
        with_layers(&Document::new(), Some(&marked), None).with_analyzed_karaoke(Some(KARAOKE));
    assert_eq!(bar_after(&without, 1.124, 0), 1.0);
    assert_eq!(
        bar_after(&without.with_analyzed_karaoke(None), 1.124, 0),
        1.0
    );
}

#[test]
fn m7_analyzing_another_karaoke_removes_only_the_marks_of_the_manual_layer() {
    let reg = registry("m7-replace");
    let detected = [section(None, 100.0, 0.0, true)];
    let manual = [
        section(None, 120.0, 0.25, true),
        section(Some(10.0), 150.0, 10.5, true),
    ];
    let doc = with_layers(&tracks(0), Some(&detected), Some(&manual))
        .with_analyzed_karaoke(Some(TrackId(9)));

    let analyzed = applied(&analysis(Some(&detected), None), &doc, &reg);
    assert_eq!(
        manual_of(&analyzed),
        [
            section(None, 120.0, 0.25, false),
            section(Some(10.0), 150.0, 10.5, false),
        ]
    );
    assert_eq!(detected_of(&analyzed), detected, "判定値の印は残る");
}

// ---- 判定の反映 (M5) ----

#[test]
fn m5_each_result_follows_the_reflection_table() {
    let reg = registry("m5-table");
    let old_tempo = [section(None, 120.0, 0.0, true)];
    let new_tempo = [section(None, 90.0, 0.5, true)];
    let manual = [section(None, 150.0, 0.25, true)];
    let manual_unmarked = [section(None, 150.0, 0.25, false)];
    let (old_key, new_key) = (candidates(4), candidates(9));
    let manual_key = Some(KeyChoice::Key(key_of(2, KeyMode::Major)));
    let own_key = TrackKey::Own(KeyChoice::NoKey);

    // 前に判定したカラオケ: 同じ、別、なし (初めての判定)
    for analyzed in [Some(KARAOKE), Some(TrackId(9)), None] {
        let same = analyzed == Some(KARAOKE);
        let mut doc = with_layers(&tracks(48000), Some(&old_tempo), Some(&manual))
            .with_song_key(SongKey {
                detected: Some(old_key),
                manual: manual_key,
            })
            .with_analyzed_karaoke(analyzed);
        let mut vocal = (*doc.tracks()[1]).clone();
        vocal.key = own_key;
        doc = doc.with_track_replaced(vocal).expect("置き換えられる");

        // 判定できたか (テンポ, キー)
        for (has_tempo, has_key) in [(true, true), (true, false), (false, true), (false, false)] {
            let command = analysis(
                has_tempo.then_some(&new_tempo[..]),
                has_key.then_some(new_key),
            );
            let label = format!("{analyzed:?} {has_tempo} {has_key}");
            if same && !has_tempo && !has_key {
                refused(&command, &doc, &reg);
                continue;
            }
            let result = applied(&command, &doc, &reg);

            let expected_tempo: &[TempoSection] = match (has_tempo, same) {
                (true, _) => &new_tempo,
                (false, true) => &old_tempo,
                (false, false) => &[],
            };
            let expected_key = match (has_key, same) {
                (true, _) => Some(new_key),
                (false, true) => Some(old_key),
                (false, false) => None,
            };
            let expected_manual = if same { &manual } else { &manual_unmarked };
            assert_eq!(detected_of(&result), expected_tempo, "{label}");
            assert_eq!(result.song_key().detected, expected_key, "{label}");
            assert_eq!(manual_of(&result), expected_manual, "{label}");
            assert_eq!(result.song_key().manual, manual_key, "{label}");
            assert_eq!(result.analyzed_karaoke(), Some(KARAOKE), "{label}");
            assert_eq!(result.tempo().origin, doc.tempo().origin, "{label}");
            assert_eq!(result.tracks(), doc.tracks(), "{label}");
        }
    }
}

#[test]
fn m5_the_same_values_make_a_version_only_when_the_karaoke_changes() {
    let reg = registry("m5-same");
    let tempo = [section(None, 120.0, 0.0, true)];
    let doc = with_layers(&tracks(0), Some(&tempo), None).with_song_key(SongKey {
        detected: Some(candidates(4)),
        manual: None,
    });
    let command = analysis(Some(&tempo), Some(candidates(4)));

    let other = doc.with_analyzed_karaoke(Some(TrackId(9)));
    let analyzed = applied(&command, &other, &reg);
    assert_eq!(analyzed.analyzed_karaoke(), Some(KARAOKE));
    assert_eq!(analyzed.tempo(), other.tempo());
    assert_eq!(analyzed.song_key(), other.song_key());

    refused(&command, &analyzed, &reg);
}

#[test]
fn m5_nothing_judged_erases_only_when_there_is_a_detected_value() {
    let reg = registry("m5-none");
    let tempo = [section(None, 120.0, 0.0, true)];
    let nothing = analysis(None, None);
    let other = tracks(0).with_analyzed_karaoke(Some(TrackId(9)));

    // 消す判定値 (テンポだけ、キーだけ) があれば、消して版を作る
    let tempo_only = with_layers(&other, Some(&tempo), None);
    let erased = applied(&nothing, &tempo_only, &reg);
    assert_eq!(detected_of(&erased), []);
    assert_eq!(erased.analyzed_karaoke(), Some(KARAOKE));
    let key_only = other.with_song_key(SongKey {
        detected: Some(candidates(4)),
        manual: None,
    });
    let erased = applied(&nothing, &key_only, &reg);
    assert_eq!(erased.song_key().detected, None);
    assert_eq!(erased.analyzed_karaoke(), Some(KARAOKE));

    // 判定値がなければ、判定に使ったカラオケも書き換えない (版を作らない)
    refused(&nothing, &other, &reg);
    refused(&nothing, &tracks(0), &reg);
}

#[test]
fn m5_a_result_of_another_track_or_source_is_refused() {
    let reg = registry("m5-refuse");
    let tempo = [section(None, 120.0, 0.0, true)];
    let second = tracks(0).with_track_added(TrackRole::Karaoke, hash(1), "k2".to_string());
    let key = Some(candidates(4));
    applied(
        &analysis_of(KARAOKE, hash(1), Some(&tempo), key),
        &second,
        &reg,
    );
    for (track, source) in [
        (TrackId(3), hash(1)),
        (VOCAL, hash(2)),
        (TrackId(9), hash(1)),
        // 同じ識別子でも、音源が違う (読み込みを元に戻して、別の音源を読み込んだ場合)
        (KARAOKE, hash(2)),
    ] {
        refused(
            &analysis_of(track, source, Some(&tempo), key),
            &second,
            &reg,
        );
    }
}

// ---- トラックのキー ----

#[test]
fn set_track_key_is_only_for_the_cover_vocal() {
    let reg = registry("trackkey");
    let doc = tracks(0).with_key(Some(key_of(4, KeyMode::Major)));
    let command = track_key(VOCAL, TrackKey::Own(KeyChoice::NoKey));

    let changed = applied(&command, &doc, &reg);
    assert_eq!(changed.tracks()[1].key, TrackKey::Own(KeyChoice::NoKey));
    assert_eq!(changed.song_key(), doc.song_key());
    refused(&command, &changed, &reg);
    refused(&track_key(VOCAL, TrackKey::SameAsSong), &doc, &reg);
    refused(
        &track_key(KARAOKE, TrackKey::Own(KeyChoice::NoKey)),
        &doc,
        &reg,
    );
    refused(
        &track_key(TrackId(9), TrackKey::Own(KeyChoice::NoKey)),
        &doc,
        &reg,
    );
}

// ---- 1 つの履歴 (M8) と、トランザクション ----

/// `full_state` のドキュメントを変える、加えたコマンド。
fn new_commands(source: SourceHash) -> Vec<Command> {
    let other = [section(None, 90.0, 0.0, true)];
    vec![
        bpm(2.0, 100.0),
        scaled_bpm(2.0, 240.0),
        bar_start(1.3),
        add_section(3.0),
        remove_section(12.0),
        Command::ResetTempo,
        signature(TimeSignature::ThreeFour),
        Command::ResetKey,
        analysis_of(KARAOKE, source, Some(&other), Some(candidates(9))),
        track_key(VOCAL, TrackKey::Own(KeyChoice::NoKey)),
    ]
}

/// 判定値と手の値の両方のテンポとキーを持つ状態にする。
fn full_state(doc: &Document) -> Document {
    with_layers(doc, Some(&two_sections()[..1]), Some(&two_sections()))
        .with_song_key(SongKey {
            detected: Some(candidates(4)),
            manual: Some(KeyChoice::NoKey),
        })
        .with_analyzed_karaoke(Some(KARAOKE))
}

#[test]
fn m8_each_new_command_is_one_undo_step() {
    let mut fixture = Fixture::new("m8");
    for command in new_commands(fixture.source) {
        fixture.reset(48000, full_state);
        let before = (**fixture.session.document()).clone();

        assert!(fixture.session.apply(command.clone()), "{command:?}");
        assert_eq!(fixture.session.history_len(), 1, "{command:?}");
        assert_ne!(**fixture.session.document(), before, "{command:?}");

        assert!(fixture.session.undo(), "{command:?}");
        assert_eq!(**fixture.session.document(), before, "{command:?}");
    }
}

#[test]
fn the_new_commands_are_not_setting_targets() {
    for command in new_commands(hash(1)) {
        assert_eq!(command.setting_target(), None, "{command:?}");
    }
}

// ---- 小節と拍の格子 (#259) ----

/// 範囲 [-1, 2) の拍の (出力時刻の秒, 小節番号, 拍の番号)。 テンポがなければアサーションで落とす。
#[track_caller]
fn grid_beats(session: &Session) -> Vec<(f64, Option<u32>, u32)> {
    let grid = session.grid();
    assert!(grid.is_some(), "テンポがあれば格子がある");
    grid.unwrap()
        .beats_in(Seconds(-1.0)..Seconds(2.0))
        .iter()
        .map(|beat| (beat.at.0, beat.bar, beat.beat))
        .collect()
}

#[test]
fn grid_is_none_without_a_tempo_and_follows_the_time_signature() {
    let mut fixture = Fixture::new("grid-none");
    fixture.reset(0, |doc| doc.clone());
    assert!(fixture.session.grid().is_none());

    assert!(fixture.session.apply(bpm(0.0, 120.0)));
    let bar_seconds = |session: &Session| session.grid().map(|grid| grid.bar_seconds(0));
    assert_eq!(bar_seconds(&fixture.session), Some(2.0));
    assert!(fixture.session.apply(signature(TimeSignature::ThreeFour)));
    assert_eq!(bar_seconds(&fixture.session), Some(1.5));
}

#[test]
fn grid_moves_with_the_karaoke_offset_in_the_draft_the_commit_and_undo() {
    let mut fixture = Fixture::new("grid-tx");
    let manual = [section(None, 120.0, 0.5, false)];
    fixture.reset(0, |doc| with_layers(doc, None, Some(&manual)));
    let before = vec![
        (-1.0, None, 2),
        (-0.5, None, 3),
        (0.0, None, 4),
        (0.5, Some(1), 1),
        (1.0, Some(1), 2),
        (1.5, Some(1), 3),
    ];
    // 開始位置補正 24000 フレーム = 0.5 秒
    let after = vec![
        (-1.0, None, 1),
        (-0.5, None, 2),
        (0.0, None, 3),
        (0.5, None, 4),
        (1.0, Some(1), 1),
        (1.5, Some(1), 2),
    ];
    assert_eq!(grid_beats(&fixture.session), before);

    assert!(fixture.session.begin_transaction());
    fixture.session.update_transaction(Command::SetOffset {
        track: KARAOKE,
        samples: FrameOffset(24000),
    });
    assert_eq!(grid_beats(&fixture.session), after);
    assert!(fixture.session.commit_transaction());
    assert_eq!(grid_beats(&fixture.session), after);
    assert!(fixture.session.undo());
    assert_eq!(grid_beats(&fixture.session), before);
}

#[test]
fn grid_is_some_while_the_source_of_the_origin_karaoke_is_missing() {
    let mut writer = Rig::new();
    let path = writer.tmp.write("k.wav", &l1_wav());
    load_and_wait(&mut writer.session, TrackRole::Karaoke, &path);
    let hash = writer.session.document().tracks()[0].source;
    assert!(writer.session.apply(bpm(0.0, 120.0)));
    writer.save(&writer.dir("m"));
    std::fs::remove_file(&path).unwrap();

    let mut rig = Rig::new();
    rig.open(&writer.dir("m.voxproj"));

    assert!(rig.session.missing_source(&hash).is_some());
    let karaoke = rig.session.document().tracks()[0].id;
    assert_eq!(
        rig.session.document().tempo().origin,
        TempoOrigin::Track(karaoke)
    );
    assert_eq!(
        grid_beats(&rig.session)[..3],
        [(-1.0, None, 3), (-0.5, None, 4), (0.0, Some(1), 1)]
    );
}

// ---- 細かさの線 (#265) ----

/// 範囲 [0, 1.9) の 4 分の線の出力時刻の秒。 テンポがなければアサーションで落とす。
#[track_caller]
fn quarter_lines(session: &Session) -> Vec<f64> {
    let grid = session.grid();
    assert!(grid.is_some(), "テンポがあれば格子がある");
    grid.unwrap()
        .lines_in(Seconds(0.0)..Seconds(1.9), BeatResolution::Quarter)
        .iter()
        .map(|line| line.at.0)
        .collect()
}

#[track_caller]
fn assert_times(actual: &[f64], expected: &[f64]) {
    let same = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (a - e).abs() < 1e-9);
    assert!(same, "actual   {actual:?}\nexpected {expected:?}");
}

#[test]
fn h3_the_lines_follow_the_manual_tempo_and_then_the_detected_one() {
    let mut fixture = Fixture::new("h3-layers");
    let detected = [section(None, 120.0, 0.0, false)];
    let manual = [section(None, 90.0, 0.0, false)];

    fixture.reset(0, |doc| with_layers(doc, Some(&detected), Some(&manual)));
    assert_times(
        &quarter_lines(&fixture.session),
        &[0.0, 2.0 / 3.0, 4.0 / 3.0],
    );

    fixture.reset(0, |doc| with_layers(doc, Some(&detected), None));
    assert_times(&quarter_lines(&fixture.session), &[0.0, 0.5, 1.0, 1.5]);

    fixture.reset(0, |doc| doc.clone());
    assert!(fixture.session.grid().is_none());
}

#[test]
fn h3_the_lines_move_with_the_karaoke_offset() {
    let mut fixture = Fixture::new("h3-offset");
    let manual = [section(None, 90.0, 0.0, false)];
    fixture.reset(0, |doc| with_layers(doc, None, Some(&manual)));
    assert_times(
        &quarter_lines(&fixture.session),
        &[0.0, 2.0 / 3.0, 4.0 / 3.0],
    );

    // 24000 フレーム = 0.5 秒
    assert!(fixture.session.apply(Command::SetOffset {
        track: KARAOKE,
        samples: FrameOffset(24000),
    }));
    assert_times(
        &quarter_lines(&fixture.session),
        &[0.5, 0.5 + 2.0 / 3.0, 0.5 + 4.0 / 3.0],
    );
}
