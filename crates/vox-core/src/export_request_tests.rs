//! 書き出しの設定、断る条件、内容の決定のテスト (f146 の X1・X7・X9・X10)。 期待値は literal。
//!
//! 事前の判定 (`export_refusal`) と内容の決定 (`prepare_export`) が同じ理由を返すことは、`assert_refusal` が
//! どの場合も確かめる (the_check_and_the_preparation_agree)。

use std::path::{Path, PathBuf};

use crossbeam_channel::{Receiver, unbounded};
use vox_dsp::IntDepth;
use vox_io::{WavFormat, WavSpec};
use vox_model::{FrameOffset, Seconds, TrackId, TrackRole};
use vox_testkit::wav_f32;

use crate::analysis_job_tests::Fixture;
use crate::job::{JobContext, JobDefinition, JobKind, JobOutcome};
use crate::project_tests::Rig;
use crate::test_support::{TempDir, load_and_wait, wait_idle};
use crate::{
    Command, ExportChannels, ExportFormat, ExportMatchRate, ExportRateSource, ExportRefusal,
    ExportSettings, JobId, PreparedExport, RateChoice, Session, SessionEvent,
};

// ---- 治具 ----

/// 24 bit・ステレオで、レートが `rate` の設定。
fn settings(rate: RateChoice) -> ExportSettings {
    ExportSettings {
        rate,
        format: ExportFormat::Int24 { dither: false },
        channels: ExportChannels::Stereo,
    }
}

/// 32 bit float で、レートが `rate`、チャンネルが `channels` の設定。
fn float_settings(rate: u32, channels: ExportChannels) -> ExportSettings {
    ExportSettings {
        rate: RateChoice::Fixed(rate),
        format: ExportFormat::Float32,
        channels,
    }
}

/// 値がすべて `value` で `frames` フレーム、`rate` Hz のモノラルのトラックを足す。
fn add(rig: &mut Rig, role: TrackRole, rate: u32, value: f32, frames: usize) -> TrackId {
    rig.files += 1;
    let name = format!("e{}.wav", rig.files);
    let path = rig
        .tmp
        .write(&name, &wav_f32(1, rate, &vec![value; frames]));
    load_and_wait(&mut rig.session, role, &path);
    let tracks = rig.session.document().tracks();
    tracks[tracks.len() - 1].id
}

#[track_caller]
fn apply(session: &mut Session, command: Command) {
    assert!(session.apply(command), "コマンドを適用できる");
}

#[track_caller]
fn mute(session: &mut Session, track: TrackId, on: bool) {
    apply(session, Command::SetMute { track, on });
}

#[track_caller]
fn solo(session: &mut Session, track: TrackId, on: bool) {
    apply(session, Command::SetSolo { track, on });
}

#[track_caller]
fn set_offset(session: &mut Session, track: TrackId, samples: i64) {
    apply(
        session,
        Command::SetOffset {
            track,
            samples: FrameOffset(samples),
        },
    );
}

fn seconds(from: f64, to: f64) -> Option<(Seconds, Seconds)> {
    Some((Seconds(from), Seconds(to)))
}

/// 断る理由が `expected` で、事前の判定と内容の決定で同じであること。
#[track_caller]
fn assert_refusal(
    session: &Session,
    settings: &ExportSettings,
    range: Option<(Seconds, Seconds)>,
    expected: Option<ExportRefusal>,
    what: &str,
) {
    assert_eq!(
        session.export_refusal(settings, range),
        expected,
        "{what}: 事前の判定"
    );
    assert_eq!(
        session.prepare_export(settings, range).err(),
        expected,
        "{what}: 内容の決定"
    );
}

#[track_caller]
fn prepared(
    session: &Session,
    settings: &ExportSettings,
    range: Option<(Seconds, Seconds)>,
) -> PreparedExport {
    let prepared = session.prepare_export(settings, range);
    assert_eq!(prepared.as_ref().err(), None, "内容を決められる");
    match prepared {
        Ok(prepared) => prepared,
        Err(error) => unreachable!("直前で確かめた: {error:?}"),
    }
}

/// 参照切れのトラックを作る。 `writer` に `rates_and_frames` の歌ってみたボーカルを読み込んで保存し、
/// `missing` 番目 (0 始まり) の音源のファイルを消して、新しい治具で開く。 返すパスは読み込んだ順。
fn open_with_missing(
    writer: &mut Rig,
    rates_and_frames: &[(u32, usize)],
    missing: &[usize],
) -> (Rig, Vec<PathBuf>) {
    let mut paths = Vec::new();
    for (index, &(rate, frames)) in rates_and_frames.iter().enumerate() {
        let value = 0.1 * (index + 1) as f32;
        let (path, _) = writer.add_file(
            &format!("s{index}.wav"),
            &wav_f32(1, rate, &vec![value; frames]),
        );
        paths.push(path);
    }
    writer.save(&writer.dir("m"));
    for &index in missing {
        std::fs::remove_file(&paths[index]).unwrap();
    }
    let mut rig = Rig::new();
    rig.open(&writer.dir("m.voxproj"));
    (rig, paths)
}

/// 放すまで終わらない、種類が書き出しのジョブ。
struct HeldExport {
    release: Receiver<()>,
}

impl JobDefinition for HeldExport {
    type Output = ();

    fn kind(&self) -> JobKind {
        JobKind::Export
    }

    fn row_name(&self) -> String {
        "held.wav".to_string()
    }

    fn log_path(&self) -> &Path {
        Path::new("held.wav")
    }

    fn thread_prefix(&self) -> &'static str {
        "held-export"
    }

    fn stages(&self) -> Vec<f64> {
        vec![1.0]
    }

    fn run(&self, _ctx: &JobContext) {
        let _ = self.release.recv();
    }

    fn on_panic(&self) {}

    fn on_spawn_failed(&self) {}

    fn outcome(&self, _output: &()) -> JobOutcome {
        JobOutcome::Completed
    }

    fn apply(
        &self,
        _id: JobId,
        _output: (),
        _session: &mut Session,
        _events: &mut Vec<SessionEvent>,
    ) {
    }
}

// ---- X1: 合わせるレート ----

#[test]
fn x1_the_rate_follows_the_first_cover_vocal() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::Karaoke, 48000, 0.1, 100);
    let first = add(&mut rig, TrackRole::CoverVocal, 44100, 0.2, 100);
    add(&mut rig, TrackRole::CoverVocal, 96000, 0.3, 100);
    let expected = Some(ExportMatchRate {
        rate: 44100,
        source: ExportRateSource::CoverVocal,
    });

    assert_eq!(rig.session.export_match_rate(), expected);
    mute(&mut rig.session, first, true);
    assert_eq!(
        rig.session.export_match_rate(),
        expected,
        "ミュートでも同じ"
    );
    let settings = settings(RateChoice::MatchCoverVocal);
    assert_eq!(
        prepared(&rig.session, &settings, None).spec.sample_rate,
        44100
    );
}

#[test]
fn x1_a_missing_cover_vocal_still_decides_the_rate() {
    let mut writer = Rig::new();
    let (mut rig, _) = open_with_missing(&mut writer, &[(32000, 100), (48000, 100)], &[0]);
    let expected = Some(ExportMatchRate {
        rate: 32000,
        source: ExportRateSource::CoverVocal,
    });

    assert_eq!(rig.session.export_match_rate(), expected);
    mute(&mut rig.session, TrackId(1), true);
    assert_eq!(rig.session.export_match_rate(), expected);
    let settings = settings(RateChoice::MatchCoverVocal);
    assert_eq!(
        prepared(&rig.session, &settings, None).spec.sample_rate,
        32000
    );
}

#[test]
fn x1_without_a_cover_vocal_the_first_audible_track_is_used() {
    let mut rig = Rig::new();
    assert_eq!(rig.session.export_match_rate(), None, "トラックがない");
    let first = add(&mut rig, TrackRole::Karaoke, 32000, 0.1, 100);
    let second = add(&mut rig, TrackRole::Karaoke, 22050, 0.2, 100);
    mute(&mut rig.session, first, true);
    let audible = |rate| {
        Some(ExportMatchRate {
            rate,
            source: ExportRateSource::FirstAudible,
        })
    };

    assert_eq!(rig.session.export_match_rate(), audible(22050));
    let settings = settings(RateChoice::MatchCoverVocal);
    assert_eq!(
        prepared(&rig.session, &settings, None).spec.sample_rate,
        22050,
        "選択肢にないレートもそのまま使う"
    );

    mute(&mut rig.session, first, false);
    assert_eq!(rig.session.export_match_rate(), audible(32000));
    solo(&mut rig.session, second, true);
    assert_eq!(rig.session.export_match_rate(), audible(22050), "ソロ");
    solo(&mut rig.session, second, false);
    mute(&mut rig.session, first, true);
    mute(&mut rig.session, second, true);
    assert_eq!(
        rig.session.export_match_rate(),
        None,
        "音が出るトラックがない"
    );
}

// ---- X7: 音が出るトラックと参照切れ ----

#[test]
fn x7_no_audible_track_is_refused() {
    let mut rig = Rig::new();
    let matching = settings(RateChoice::MatchCoverVocal);
    let fixed = settings(RateChoice::Fixed(48000));
    let refused = Some(ExportRefusal::NoAudibleTrack);
    assert_refusal(&rig.session, &matching, None, refused.clone(), "0 本");
    assert_refusal(&rig.session, &fixed, None, refused.clone(), "0 本 (固定)");

    let track = add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    mute(&mut rig.session, track, true);
    assert_refusal(&rig.session, &matching, None, refused.clone(), "ミュート");
    assert_refusal(&rig.session, &fixed, None, refused, "ミュート (固定)");

    mute(&mut rig.session, track, false);
    assert_refusal(&rig.session, &matching, None, None, "ミュートを外す");
}

#[test]
fn x7_only_audible_missing_sources_are_refused() {
    let mut writer = Rig::new();
    let (mut rig, _) = open_with_missing(
        &mut writer,
        &[(48000, 100), (48000, 100), (48000, 100)],
        &[0, 1],
    );
    let settings = settings(RateChoice::MatchCoverVocal);
    let missing = |ids: &[u64]| {
        Some(ExportRefusal::MissingSources(
            ids.iter().map(|&id| TrackId(id)).collect(),
        ))
    };

    assert_refusal(&rig.session, &settings, None, missing(&[1, 2]), "2 本");
    mute(&mut rig.session, TrackId(1), true);
    assert_refusal(
        &rig.session,
        &settings,
        None,
        missing(&[2]),
        "1 本はミュート",
    );
    mute(&mut rig.session, TrackId(2), true);
    assert_refusal(&rig.session, &settings, None, None, "どちらもミュート");
    mute(&mut rig.session, TrackId(1), false);
    mute(&mut rig.session, TrackId(2), false);
    solo(&mut rig.session, TrackId(3), true);
    assert_refusal(
        &rig.session,
        &settings,
        None,
        None,
        "ソロでないので音が出ない",
    );
}

#[test]
fn a_missing_track_does_not_extend_the_song() {
    let mut writer = Rig::new();
    let (mut rig, _) = open_with_missing(&mut writer, &[(48000, 100), (48000, 1000)], &[1]);
    let settings = settings(RateChoice::Fixed(48000));
    mute(&mut rig.session, TrackId(2), true);
    set_offset(&mut rig.session, TrackId(1), -100);

    assert_refusal(
        &rig.session,
        &settings,
        None,
        Some(ExportRefusal::EmptyRange),
        "参照切れは曲の終わりに数えない",
    );
}

// ---- X9: 本数、範囲、大きさ ----

#[test]
fn x9_more_than_256_audible_tracks_are_refused() {
    let mut rig = Rig::new();
    let first = add(&mut rig, TrackRole::Karaoke, 48000, 0.001, 100);
    let source = rig.session.document().tracks()[0].source;
    let add_copy = |session: &mut Session| {
        apply(
            session,
            Command::AddTrack {
                role: TrackRole::Karaoke,
                source,
                name: "copy".to_string(),
            },
        );
    };
    for _ in 1..256 {
        add_copy(&mut rig.session);
    }
    assert_eq!(rig.track_count(), 256, "前提");
    // 書き出しのレートは音源と同じ
    let settings = settings(RateChoice::Fixed(48000));
    assert_refusal(&rig.session, &settings, None, None, "256 本");

    add_copy(&mut rig.session);
    assert_refusal(
        &rig.session,
        &settings,
        None,
        Some(ExportRefusal::TooManyTracks),
        "257 本",
    );
    mute(&mut rig.session, first, true);
    assert_refusal(&rig.session, &settings, None, None, "1 本がミュート");
}

#[test]
fn x9_an_empty_range_is_refused() {
    let mut rig = Rig::new();
    let track = add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    let settings = settings(RateChoice::Fixed(48000));
    let empty = Some(ExportRefusal::EmptyRange);

    set_offset(&mut rig.session, track, -100);
    assert_refusal(&rig.session, &settings, None, empty.clone(), "頭ちょうど");
    set_offset(&mut rig.session, track, -99);
    assert_refusal(&rig.session, &settings, None, None, "1 フレーム後ろ");
    assert_eq!(
        prepared(&rig.session, &settings, None).span(),
        (48000, 0..1)
    );

    set_offset(&mut rig.session, track, 0);
    let after_the_end = seconds(1.0, 2.0);
    assert_refusal(
        &rig.session,
        &settings,
        after_the_end,
        empty.clone(),
        "曲の終わりより後ろ",
    );
    assert_refusal(
        &rig.session,
        &settings,
        seconds(0.001, 0.001),
        empty,
        "始まりと終わりが同じ",
    );

    // ミュート中のトラックも、曲の終わりに数える
    let long = add(&mut rig, TrackRole::CoverVocal, 48000, 0.2, 200);
    mute(&mut rig.session, long, true);
    set_offset(&mut rig.session, track, -100);
    assert_refusal(&rig.session, &settings, None, None, "ミュートのトラック");
    assert_eq!(
        prepared(&rig.session, &settings, None).span(),
        (48000, 0..200)
    );
}

/// 開始位置補正の上限 (3600 秒) を超える長さを作るため、コマンドを通さずに版を積む。
#[track_caller]
fn push_offset(session: &mut Session, offset: i64) {
    let document = session.committed_document();
    let mut track = (*document.tracks()[0]).clone();
    track.offset = FrameOffset(offset);
    let next = document.with_track_replaced(track).expect("トラックがある");
    session.push_version_for_test(next);
}

#[test]
fn x9_too_large_files_are_refused() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    let stereo = float_settings(48000, ExportChannels::Stereo);

    // 曲の長さは 100 + 開始位置補正
    push_offset(&mut rig.session, 536_870_804);
    assert_refusal(&rig.session, &stereo, None, None, "上限まで");
    assert_eq!(
        prepared(&rig.session, &stereo, None).spec.frames,
        536_870_904
    );
    push_offset(&mut rig.session, 536_870_805);
    assert_refusal(
        &rig.session,
        &stereo,
        None,
        Some(ExportRefusal::TooLarge),
        "上限の 1 フレーム先",
    );
    let mono = float_settings(48000, ExportChannels::Mono);
    assert_refusal(&rig.session, &mono, None, None, "モノラルは半分の大きさ");
}

#[test]
fn x9_a_byte_rate_beyond_32_bits_is_refused_without_a_panic() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    let at = |rate| float_settings(rate, ExportChannels::Stereo);
    let too_large = Some(ExportRefusal::TooLarge);

    // 1 秒のバイト数は レート × 8。 2^32 − 1 までが見出しに入る
    assert_refusal(&rig.session, &at(536_870_911), None, None, "上限まで");
    assert_refusal(
        &rig.session,
        &at(536_870_912),
        None,
        too_large.clone(),
        "1 つ先",
    );
    assert_refusal(&rig.session, &at(u32::MAX), None, too_large, "最大");
    let empty = Some(ExportRefusal::EmptyRange);
    assert_refusal(&rig.session, &at(0), None, empty.clone(), "レート 0");
    assert_refusal(
        &rig.session,
        &at(0),
        seconds(0.0, 1.0),
        empty,
        "レート 0 の範囲",
    );
}

// ---- 順と、書き出し中 ----

#[test]
fn the_first_reason_wins() {
    // 音が出ない と 空の範囲
    let mut rig = Rig::new();
    let track = add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    mute(&mut rig.session, track, true);
    assert_refusal(
        &rig.session,
        &settings(RateChoice::Fixed(48000)),
        seconds(1.0, 1.0),
        Some(ExportRefusal::NoAudibleTrack),
        "音が出ない と 空の範囲",
    );

    // 参照切れ と 257 本、その後で 257 本 と 空の範囲
    let mut writer = Rig::new();
    let (mut rig, _) = open_with_missing(&mut writer, &[(48000, 100), (48000, 100)], &[0]);
    let source = rig.session.document().tracks()[1].source;
    for _ in 0..256 {
        apply(
            &mut rig.session,
            Command::AddTrack {
                role: TrackRole::CoverVocal,
                source,
                name: "copy".to_string(),
            },
        );
    }
    let fixed = settings(RateChoice::Fixed(48000));
    assert_refusal(
        &rig.session,
        &fixed,
        None,
        Some(ExportRefusal::MissingSources(vec![TrackId(1)])),
        "参照切れ と 257 本",
    );
    mute(&mut rig.session, TrackId(1), true);
    assert_refusal(
        &rig.session,
        &fixed,
        seconds(1.0, 1.0),
        Some(ExportRefusal::TooManyTracks),
        "257 本 と 空の範囲",
    );

    // 書き出し中 と 音が出ない と 空の範囲
    let mut rig = Rig::new();
    let track = add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    mute(&mut rig.session, track, true);
    let (release, held) = unbounded::<()>();
    rig.session.start_job(HeldExport { release: held });
    assert_refusal(
        &rig.session,
        &settings(RateChoice::Fixed(48000)),
        seconds(1.0, 1.0),
        Some(ExportRefusal::AlreadyRunning),
        "書き出し中 と 音が出ない",
    );
    drop(release);
    wait_idle(&mut rig.session);

    // 空の範囲 と 大きさ
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    assert_refusal(
        &rig.session,
        &float_settings(u32::MAX, ExportChannels::Stereo),
        seconds(1.0, 1.0),
        Some(ExportRefusal::EmptyRange),
        "空の範囲 と 大きさ",
    );
}

#[test]
fn a_running_export_refuses_until_its_result_is_received() {
    let mut rig = Rig::new();
    let (release, held) = unbounded::<()>();
    let fixed = settings(RateChoice::Fixed(48000));
    let running = Some(ExportRefusal::AlreadyRunning);

    let id = rig.session.start_job(HeldExport { release: held });
    // 音が出るトラックがない場合より先
    assert_refusal(&rig.session, &fixed, None, running.clone(), "書き出し中");
    rig.session.cancel_job(id);
    assert_refusal(
        &rig.session,
        &fixed,
        None,
        running.clone(),
        "キャンセルの後",
    );
    drop(release);
    assert_refusal(&rig.session, &fixed, None, running, "結果を受け取る前");

    wait_idle(&mut rig.session);
    assert_refusal(
        &rig.session,
        &fixed,
        None,
        Some(ExportRefusal::NoAudibleTrack),
        "結果を受け取った後",
    );
}

// ---- X10: 解析の途中のトラック ----

#[test]
fn x10_only_audible_tracks_being_analyzed_are_returned() {
    let tmp = TempDir::new("export-request");
    let mut fx = Fixture::new();
    let path = tmp.write("k.wav", &wav_f32(1, 48000, &[0.25; 100]));
    load_and_wait(&mut fx.session, TrackRole::Karaoke, &path);
    let karaoke = TrackId(2);
    let none: Vec<TrackId> = Vec::new();
    assert_eq!(fx.session.analyzing_export_tracks(), none, "解析の前");

    assert!(fx.session.start_analysis(fx.track).is_some());
    assert_eq!(fx.session.analyzing_export_tracks(), vec![TrackId(1)]);
    mute(&mut fx.session, TrackId(1), true);
    assert_eq!(fx.session.analyzing_export_tracks(), none, "ミュート");
    mute(&mut fx.session, TrackId(1), false);
    solo(&mut fx.session, karaoke, true);
    assert_eq!(fx.session.analyzing_export_tracks(), none, "ソロでない");
    solo(&mut fx.session, karaoke, false);
    assert_eq!(fx.session.analyzing_export_tracks(), vec![TrackId(1)]);
    assert_refusal(
        &fx.session,
        &settings(RateChoice::MatchCoverVocal),
        None,
        None,
        "解析の途中でも断らない",
    );

    fx.release_and_wait();
    assert_eq!(fx.session.analyzing_export_tracks(), none, "解析の後");
}

// ---- 決めた内容 ----

#[test]
fn the_prepared_export_holds_what_was_decided() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 48000);
    let settings = ExportSettings {
        rate: RateChoice::Fixed(48000),
        format: ExportFormat::Int16 { dither: true },
        channels: ExportChannels::Mono,
    };

    let part = prepared(&rig.session, &settings, seconds(0.25, 0.75));

    assert_eq!(
        part.spec,
        WavSpec {
            sample_rate: 48000,
            channels: 1,
            format: WavFormat::Int16,
            frames: 24000,
        }
    );
    assert_eq!(part.span(), (48000, 12000..36000));
    assert_eq!(part.format, ExportFormat::Int16 { dither: true });
    assert_eq!(part.content.audible_tracks(), 1);

    let to_the_end = prepared(&rig.session, &settings, seconds(0.5, 10.0));
    assert_eq!(to_the_end.span(), (48000, 24000..48000), "曲の終わりで切る");

    let int24 = prepared(
        &rig.session,
        &self::settings(RateChoice::Fixed(48000)),
        None,
    );
    assert_eq!(int24.spec.format, WavFormat::Int24);
    assert_eq!(int24.spec.channels, 2);
    let float = float_settings(48000, ExportChannels::Stereo);
    assert_eq!(
        prepared(&rig.session, &float, None).spec.format,
        WavFormat::Float32
    );
}

#[test]
fn the_formats_map_to_the_integer_depth() {
    let cases = [
        (
            ExportFormat::Int16 { dither: true },
            Some((IntDepth::Bits16, true)),
        ),
        (
            ExportFormat::Int16 { dither: false },
            Some((IntDepth::Bits16, false)),
        ),
        (
            ExportFormat::Int24 { dither: true },
            Some((IntDepth::Bits24, true)),
        ),
        (ExportFormat::Float32, None),
    ];
    for (format, expected) in cases {
        assert_eq!(format.int_depth(), expected, "{format:?}");
    }
}

#[test]
fn the_prepared_export_holds_every_registered_place() {
    let mut writer = Rig::new();
    let (mut rig, paths) = open_with_missing(&mut writer, &[(48000, 100), (48000, 100)], &[0]);
    mute(&mut rig.session, TrackId(1), true);
    let (added, _) = rig.add_file("c.wav", &wav_f32(1, 48000, &[0.5; 100]));
    let (undone, _) = rig.add_file("d.wav", &wav_f32(1, 48000, &[0.6; 100]));
    assert!(rig.session.undo());
    assert_eq!(rig.track_count(), 3, "前提: 4 本目は元に戻した");

    let settings = settings(RateChoice::Fixed(48000));
    let mut sources = prepared(&rig.session, &settings, None).sources;

    sources.sort();
    let mut expected = vec![paths[0].clone(), paths[1].clone(), added, undone];
    expected.sort();
    assert_eq!(sources, expected);
}

#[test]
fn the_committed_document_is_checked() {
    let mut rig = Rig::new();
    let track = add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    assert!(rig.session.begin_transaction());
    rig.session
        .update_transaction(Command::SetMute { track, on: true });
    assert!(
        rig.session.document().tracks()[0].mute,
        "前提: 仮の版はミュート"
    );
    let settings = settings(RateChoice::MatchCoverVocal);

    assert_refusal(&rig.session, &settings, None, None, "確定した版");
    assert_eq!(
        prepared(&rig.session, &settings, None)
            .content
            .audible_tracks(),
        1
    );
    assert_eq!(
        rig.session.export_match_rate().map(|matched| matched.rate),
        Some(48000)
    );
}

#[test]
fn the_match_rate_ignores_a_mute_in_the_draft() {
    let mut rig = Rig::new();
    let first = add(&mut rig, TrackRole::Karaoke, 44100, 0.1, 100);
    add(&mut rig, TrackRole::Karaoke, 48000, 0.2, 100);
    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(Command::SetMute {
        track: first,
        on: true,
    });
    assert!(
        rig.session.document().tracks()[0].mute,
        "前提: 仮の版はミュート"
    );

    assert_eq!(
        rig.session.export_match_rate(),
        Some(ExportMatchRate {
            rate: 44100,
            source: ExportRateSource::FirstAudible,
        })
    );
}

#[test]
fn the_analyzing_tracks_ignore_a_mute_in_the_draft() {
    let mut fx = Fixture::new();
    assert!(fx.session.start_analysis(fx.track).is_some());
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction(Command::SetMute {
        track: fx.track,
        on: true,
    });
    assert!(
        fx.session.document().tracks()[0].mute,
        "前提: 仮の版はミュート"
    );

    assert_eq!(fx.session.analyzing_export_tracks(), vec![fx.track]);

    fx.session.discard_transaction();
    fx.release_and_wait();
}

#[test]
fn the_prepared_export_holds_a_loaded_file_with_the_same_content() {
    let mut rig = Rig::new();
    let (first, _) = rig.add_file("a.wav", &wav_f32(1, 48000, &[0.5; 100]));
    let (second, _) = rig.add_file("same.wav", &wav_f32(1, 48000, &[0.5; 100]));

    let settings = settings(RateChoice::Fixed(48000));
    let mut sources = prepared(&rig.session, &settings, None).sources;

    sources.sort();
    assert_eq!(sources, vec![first, second]);
}
