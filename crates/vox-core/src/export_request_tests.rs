//! 書き出しの設定、断る条件、内容の決定のテスト (f146 の X1・X7・X9・X10)。 期待値は literal。
//!
//! 事前の判定 (`export_refusal`) と内容の決定 (`prepare_export`) が同じ理由を返すことは、`assert_refusal` が
//! どの場合も確かめる (the_check_and_the_preparation_agree)。

use std::path::{Path, PathBuf};

use crossbeam_channel::{Receiver, unbounded};
use vox_dsp::IntDepth;
use vox_io::{WavFormat, WavSpec};
use vox_model::{FrameOffset, Seconds, TrackId, TrackRole, VOLUME_DB_MIN};
use vox_testkit::wav_f32;

use crate::analysis_job_tests::Fixture;
use crate::job::{JobContext, JobDefinition, JobKind, JobOutcome};
use crate::project_tests::Rig;
use crate::test_support::{TempDir, load_and_wait, wait_idle};
use crate::vocal_alignment_flow_tests::Flow;
use crate::{
    Command, ExistingDest, ExportChannels, ExportFormat, ExportMatchRate, ExportRateSource,
    ExportRefusal, ExportSettings, JobId, PreparedExport, RateChoice, Session, SessionEvent,
    StartExportError,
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
    let tracks: Vec<(TrackRole, u32, usize)> = rates_and_frames
        .iter()
        .map(|&(rate, frames)| (TrackRole::CoverVocal, rate, frames))
        .collect();
    open_tracks_with_missing(writer, &tracks, missing)
}

/// `open_with_missing` と同じで、トラックの役割も選ぶ。 ミュートして加わるトラックは、ミュートを外してから保存する。
fn open_tracks_with_missing(
    writer: &mut Rig,
    tracks: &[(TrackRole, u32, usize)],
    missing: &[usize],
) -> (Rig, Vec<PathBuf>) {
    let mut paths = Vec::new();
    for (index, &(role, rate, frames)) in tracks.iter().enumerate() {
        let value = 0.1 * (index + 1) as f32;
        let path = writer.tmp.write(
            &format!("s{index}.wav"),
            &wav_f32(1, rate, &vec![value; frames]),
        );
        load_and_wait(&mut writer.session, role, &path);
        let added = &writer.session.document().tracks()[index];
        if added.mute {
            let track = added.id;
            mute(&mut writer.session, track, false);
        }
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

#[test]
fn x10_a_running_karaoke_judgement_is_returned() {
    let mut flow = Flow::new();
    let karaoke = flow.karaoke(100);
    // 判定するのは使うカラオケ (最初の 1 本) だけ
    flow.karaoke(101);
    let none: Vec<TrackId> = Vec::new();

    assert_eq!(flow.session.analyzing_export_tracks(), vec![karaoke]);
    mute(&mut flow.session, karaoke, true);
    assert_eq!(flow.session.analyzing_export_tracks(), none, "ミュート");
    mute(&mut flow.session, karaoke, false);
    assert_eq!(flow.session.analyzing_export_tracks(), vec![karaoke]);

    flow.finish_judgement();
    assert_eq!(flow.session.analyzing_export_tracks(), none, "判定の後");
}

#[test]
fn x10_a_running_vocal_alignment_is_returned() {
    let mut flow = Flow::new();
    let karaoke = flow.karaoke(100);
    let vocal = flow.vocal(200);
    flow.wait_analyzed(vocal);
    assert!(flow.waiting(vocal), "前提: 探索は判定を待っている");
    assert_eq!(
        flow.session.analyzing_export_tracks(),
        vec![karaoke],
        "待っているだけのボーカルは含めない"
    );

    flow.finish_judgement();
    assert_eq!(flow.searches(), 1, "前提: 探索が始まる");
    assert_eq!(flow.session.analyzing_export_tracks(), vec![vocal]);

    flow.finish_searches();
    assert_eq!(
        flow.session.analyzing_export_tracks(),
        Vec::<TrackId>::new(),
        "探索の後"
    );
}

#[test]
fn x10_a_track_with_two_running_jobs_is_returned_once() {
    let mut flow = Flow::new();
    // ボーカルを先に並べる
    let vocal = flow.vocal(200);
    flow.wait_analyzed(vocal);
    let karaoke = flow.karaoke(100);
    flow.finish_judgement();
    assert_eq!(flow.searches(), 1, "前提: 探索が始まる");
    // 探索を止めたまま、ボーカルの解析し直しと、カラオケの判定し直しを始める
    flow.estimator.hold(200);
    let entered = flow.estimator.entered(200);
    assert!(flow.session.start_analysis(vocal).is_some());
    flow.sync_analysis(200, entered + 1);
    assert!(flow.session.start_karaoke_analysis().is_some());
    flow.sync_judge();
    assert!(flow.session.analysis_running(vocal), "前提: 解析中");
    assert!(
        flow.session.vocal_alignment_percent(vocal).is_some(),
        "前提: 探索中"
    );
    assert!(
        flow.session.karaoke_analysis_percent().is_some(),
        "前提: 判定中"
    );

    assert_eq!(flow.session.analyzing_export_tracks(), vec![vocal, karaoke]);

    flow.estimator.release(200);
    flow.finish_judgement();
    flow.finish_searches();
    assert_eq!(
        flow.session.analyzing_export_tracks(),
        Vec::<TrackId>::new(),
        "すべて終わった後"
    );
}

// ---- 範囲 ----

#[test]
fn a_range_is_clipped_at_the_song_end() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 48000);
    let clip = |from: f64, to: f64| {
        rig.session
            .clip_export_range(RateChoice::Fixed(48000), (Seconds(from), Seconds(to)))
    };

    assert_eq!(clip(0.5, 2.0), seconds(0.5, 1.0), "終わりを切る");
    assert_eq!(clip(0.25, 0.75), seconds(0.25, 0.75), "曲の中はそのまま");
    assert_eq!(clip(1.0, 2.0), None, "曲の終わりから後ろ");
    assert_eq!(
        clip(47999.0 / 48000.0, 2.0),
        seconds(47999.0 / 48000.0, 1.0),
        "1 フレーム残る"
    );
}

#[test]
fn the_range_is_judged_at_the_chosen_rate() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 48000);
    // 8000 Hz では曲の終わりのフレームに丸まり、192000 Hz では手前に残る始まり
    let from = 1.0 - 0.4 / 8000.0;
    let range = (Seconds(from), Seconds(2.0));

    assert_eq!(
        rig.session
            .clip_export_range(RateChoice::Fixed(8000), range),
        None
    );
    assert_eq!(
        rig.session
            .clip_export_range(RateChoice::Fixed(192000), range),
        seconds(from, 1.0)
    );

    let mut low = Rig::new();
    add(&mut low, TrackRole::CoverVocal, 8000, 0.1, 8000);
    assert_eq!(
        low.session
            .clip_export_range(RateChoice::MatchCoverVocal, range),
        None,
        "ボーカル音源に合わせたレートで判定する"
    );
}

#[test]
fn the_range_survives_a_mute_that_leaves_no_rate() {
    let mut rig = Rig::new();
    let track = add(&mut rig, TrackRole::Karaoke, 32000, 0.1, 32000);
    mute(&mut rig.session, track, true);
    assert_eq!(rig.session.export_match_rate(), None, "前提: レートがない");
    let clip = |session: &Session, from: f64, to: f64| {
        session.clip_export_range(RateChoice::MatchCoverVocal, (Seconds(from), Seconds(to)))
    };

    assert_eq!(clip(&rig.session, 0.0, 0.5), seconds(0.0, 0.5));
    // 48000 Hz で判定する。 曲の終わりの 0.51 フレーム手前は残り、0.49 フレーム手前は終わりに丸まる
    let kept = 1.0 - 0.51 / 48000.0;
    assert_eq!(clip(&rig.session, kept, 2.0), seconds(kept, 1.0));
    assert_eq!(clip(&rig.session, 1.0 - 0.49 / 48000.0, 2.0), None);

    let (release, held) = unbounded::<()>();
    rig.session.start_job(HeldExport { release: held });
    assert_eq!(
        clip(&rig.session, 0.5, 2.0),
        seconds(0.5, 1.0),
        "書き出しの最中"
    );
    drop(release);
    wait_idle(&mut rig.session);

    // 参照切れのトラックは、長くても曲の終わりに数えない
    let mut writer = Rig::new();
    let (rig, _) = open_with_missing(&mut writer, &[(48000, 48000), (48000, 96000)], &[1]);
    assert_eq!(
        clip(&rig.session, 0.5, 2.0),
        seconds(0.5, 1.0),
        "参照切れがある"
    );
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

// ---- f222: 書き出しの対象はオリジナルを除いたトラック (T7・T8・T11) ----

/// `add` で足して、ミュートを外す。 `role` にはオリジナルの役割だけを渡す (ミュートして加わるのはオリジナルのトラック
/// だけで、ほかの役割ではミュートを外す操作が失敗する)。
#[track_caller]
fn add_unmuted_original(
    rig: &mut Rig,
    role: TrackRole,
    rate: u32,
    value: f32,
    frames: usize,
) -> TrackId {
    let track = add(rig, role, rate, value, frames);
    mute(&mut rig.session, track, false);
    track
}

#[test]
fn t7_an_original_track_does_not_extend_the_export_length() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    add_unmuted_original(&mut rig, TrackRole::OriginalMix, 48000, 0.2, 200);
    let settings = settings(RateChoice::Fixed(48000));

    assert_eq!(
        prepared(&rig.session, &settings, None).span(),
        (48000, 0..100)
    );
    let at = |frame: f64| frame / 48000.0;
    let clip = |from: f64, to: f64| {
        rig.session.clip_export_range(
            RateChoice::Fixed(48000),
            (Seconds(at(from)), Seconds(at(to))),
        )
    };
    assert_eq!(clip(100.0, 150.0), None, "書き出すトラックの終わりから後ろ");
    assert_eq!(
        clip(99.0, 150.0),
        seconds(at(99.0), at(100.0)),
        "1 フレーム残る"
    );
    assert_refusal(
        &rig.session,
        &settings,
        seconds(at(100.0), at(150.0)),
        Some(ExportRefusal::EmptyRange),
        "オリジナルしかない所",
    );
    assert_eq!(
        rig.session.project_seconds(),
        Seconds(at(200.0)),
        "再生の曲の長さは、オリジナルも数える"
    );
}

#[test]
fn t7_an_original_track_does_not_decide_the_export_rate() {
    let mut rig = Rig::new();
    let original = add_unmuted_original(&mut rig, TrackRole::OriginalMix, 32000, 0.1, 100);
    assert_eq!(rig.session.export_match_rate(), None, "オリジナルだけ");
    add(&mut rig, TrackRole::Karaoke, 44100, 0.2, 100);
    let expected = Some(ExportMatchRate {
        rate: 44100,
        source: ExportRateSource::FirstAudible,
    });
    let settings = settings(RateChoice::MatchCoverVocal);

    assert_eq!(rig.session.export_match_rate(), expected);
    assert_eq!(
        prepared(&rig.session, &settings, None).spec.sample_rate,
        44100
    );
    solo(&mut rig.session, original, true);
    assert_eq!(
        rig.session.export_match_rate(),
        expected,
        "オリジナルをソロにしても同じ"
    );
}

#[test]
fn t7_original_tracks_do_not_count_toward_the_track_limit() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::Karaoke, 48000, 0.001, 100);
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
    add_unmuted_original(&mut rig, TrackRole::OriginalMix, 48000, 0.002, 100);
    assert_eq!(rig.track_count(), 257, "前提");
    let settings = settings(RateChoice::Fixed(48000));
    assert_refusal(
        &rig.session,
        &settings,
        None,
        None,
        "カラオケ 256 本とオリジナル 1 本",
    );

    add_copy(&mut rig.session);
    assert_refusal(
        &rig.session,
        &settings,
        None,
        Some(ExportRefusal::TooManyTracks),
        "カラオケ 257 本",
    );
}

#[test]
fn t7_a_missing_original_source_does_not_refuse_the_export() {
    let tracks = [
        (TrackRole::Karaoke, 48000, 100),
        (TrackRole::OriginalMix, 48000, 100),
    ];
    let settings = settings(RateChoice::Fixed(48000));

    let mut writer = Rig::new();
    let (rig, _) = open_tracks_with_missing(&mut writer, &tracks, &[1]);
    assert!(!rig.session.document().tracks()[1].mute, "前提");
    assert_refusal(
        &rig.session,
        &settings,
        None,
        None,
        "オリジナルだけが参照切れ",
    );

    let mut writer = Rig::new();
    let (rig, _) = open_tracks_with_missing(&mut writer, &tracks, &[0, 1]);
    assert_refusal(
        &rig.session,
        &settings,
        None,
        Some(ExportRefusal::MissingSources(vec![TrackId(1)])),
        "カラオケも参照切れ",
    );
}

#[test]
fn t7_a_soloed_original_track_is_not_listed_as_analyzing() {
    let tmp = TempDir::new("export-original");
    let mut fx = Fixture::new();
    let path = tmp.write("o.wav", &wav_f32(1, 48000, &[0.25; 100]));
    load_and_wait(&mut fx.session, TrackRole::OriginalMix, &path);
    let original = TrackId(2);
    mute(&mut fx.session, original, false);
    solo(&mut fx.session, original, true);

    assert!(fx.session.start_analysis(fx.track).is_some());

    assert_eq!(fx.session.analyzing_export_tracks(), vec![fx.track]);
    fx.release_and_wait();
}

#[test]
fn t7_the_file_of_an_original_track_is_not_overwritten() {
    let mut rig = Rig::new();
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.1, 100);
    let path = rig
        .tmp
        .write("original.wav", &wav_f32(1, 48000, &[0.5; 100]));
    load_and_wait(&mut rig.session, TrackRole::OriginalMix, &path);
    let content = prepared(&rig.session, &settings(RateChoice::Fixed(48000)), None);

    let started = rig
        .session
        .start_export(content, path, ExistingDest::Overwrite);

    assert_eq!(started.err(), Some(StartExportError::SourceInUse));
}

#[test]
fn t8_only_original_tracks_are_refused_with_their_own_reason() {
    let mut rig = Rig::new();
    let matching = settings(RateChoice::MatchCoverVocal);
    let fixed = settings(RateChoice::Fixed(48000));
    let none_audible = Some(ExportRefusal::NoAudibleTrack);
    let only_original = Some(ExportRefusal::OnlyOriginalTracks);
    assert_refusal(&rig.session, &matching, None, none_audible.clone(), "0 本");

    let original = add_unmuted_original(&mut rig, TrackRole::OriginalMix, 48000, 0.1, 100);
    for (settings, what) in [(&matching, "合わせる"), (&fixed, "固定")] {
        assert_refusal(&rig.session, settings, None, only_original.clone(), what);
    }
    mute(&mut rig.session, original, true);
    assert_refusal(
        &rig.session,
        &matching,
        None,
        only_original.clone(),
        "ミュートのオリジナルだけ",
    );
    assert_refusal(
        &rig.session,
        &fixed,
        seconds(1.0, 1.0),
        only_original,
        "空の範囲より先",
    );

    let (release, held) = unbounded::<()>();
    rig.session.start_job(HeldExport { release: held });
    assert_refusal(
        &rig.session,
        &matching,
        None,
        Some(ExportRefusal::AlreadyRunning),
        "書き出しの途中が先",
    );
    drop(release);
    wait_idle(&mut rig.session);

    let voice = add(&mut rig, TrackRole::CoverVocal, 48000, 0.2, 100);
    mute(&mut rig.session, voice, true);
    assert_refusal(
        &rig.session,
        &matching,
        None,
        none_audible,
        "歌ってみたがミュート",
    );
}

#[test]
fn t11_an_audible_original_track_is_reported() {
    let mut rig = Rig::new();
    let karaoke = add(&mut rig, TrackRole::Karaoke, 48000, 0.1, 100);
    add(&mut rig, TrackRole::CoverVocal, 48000, 0.2, 100);
    assert!(
        !rig.session.has_audible_original(),
        "カラオケと歌ってみただけ"
    );
    let original = add(&mut rig, TrackRole::OriginalMix, 48000, 0.3, 100);
    let session = &mut rig.session;

    assert!(!session.has_audible_original(), "ミュートのオリジナル");
    mute(session, original, false);
    assert!(session.has_audible_original(), "ミュートを外す");
    solo(session, karaoke, true);
    assert!(!session.has_audible_original(), "カラオケだけソロ");
    solo(session, original, true);
    assert!(session.has_audible_original(), "オリジナルもソロ");
    solo(session, karaoke, false);
    assert!(session.has_audible_original(), "カラオケのソロだけ解く");
    mute(session, original, true);
    assert!(!session.has_audible_original(), "ミュート");

    mute(session, original, false);
    apply(
        session,
        Command::SetVolume {
            track: original,
            db: VOLUME_DB_MIN,
        },
    );
    assert!(session.has_audible_original(), "音量が最小でも数える");
}

#[test]
fn t11_the_audible_original_follows_the_committed_version() {
    let mut rig = Rig::new();
    let original = add_unmuted_original(&mut rig, TrackRole::OriginalVocal, 48000, 0.1, 100);
    let session = &mut rig.session;
    for (on, before, after) in [(true, true, false), (false, false, true)] {
        assert!(session.begin_transaction());
        session.update_transaction(Command::SetMute {
            track: original,
            on,
        });
        assert_eq!(session.document().tracks()[0].mute, on, "前提: 仮の版");
        assert_eq!(session.has_audible_original(), before, "確定の前: {on}");
        assert!(session.commit_transaction());
        assert_eq!(session.has_audible_original(), after, "確定の後: {on}");
    }
}

#[test]
fn t11_a_missing_original_source_is_not_audible() {
    let mut writer = Rig::new();
    let (rig, _) =
        open_tracks_with_missing(&mut writer, &[(TrackRole::OriginalMix, 48000, 100)], &[0]);
    assert!(!rig.session.document().tracks()[0].mute, "前提");
    assert!(!rig.session.has_audible_original(), "参照切れだけ");

    let mut writer = Rig::new();
    let (rig, _) = open_tracks_with_missing(
        &mut writer,
        &[
            (TrackRole::OriginalMix, 48000, 100),
            (TrackRole::OriginalKaraoke, 48000, 100),
        ],
        &[0],
    );
    assert!(
        rig.session.has_audible_original(),
        "参照切れと、鳴るオリジナル 1 本"
    );
}
