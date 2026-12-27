//! 書き出しのジョブのテスト (f146 の X1〜X6、X8、X9、X11〜X13)。 期待値は literal。
//!
//! 途中で止めるテストは、偽のファイル操作 (`ScriptFs`・`FakeFs`) か、ジョブの段の区切りの差し込み口で止める。
//! 時間は、止まったテストを失敗させる上限にだけ使う。

use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, bounded};
use vox_dsp::{IntDepth, Quantizer};
use vox_io::{AudioFormat, DecodeSink, Decoder, DefaultDecoder, FileOps, RealFileOps, SinkError};
use vox_model::{Seconds, TrackId, TrackRole};
use vox_render::PsolaRenderer;
use vox_testkit::{noise, wav_f32, wav_pcm16, wav_pcm24};

use crate::export_audio_tests::{UNKNOWN_ANALYSIS, push_tracks};
use crate::export_job::{ExportJob, ExportStep};
use crate::project_tests::{Rig, RigOptions, file_names, read_bytes};
use crate::recovery_tests::app_with_leftover;
use crate::render_playback_tests::{
    PanickingRenderer, Rig as EditRig, equal_manuals, phrases_with, raise,
};
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_doubles::stop::{StopHandle, StopSignal};
use crate::test_support::{Capture, FakeFs, TempDir, WAIT_LIMIT, wait_events, wait_idle};
use crate::timed_playback_tests::{marked, moved_b, show_and_wait};
use crate::{
    CacheUsage, Command, ExportChannels, ExportFailure, ExportFormat, ExportRefusal,
    ExportSettings, JobId, JobKind, PreparedExport, RateChoice, Session, SessionEvent,
    StartExportError,
};

// ---- 治具 ----

/// 内容を決めた後の変更。
type Change = fn(&mut Session);

/// 書き出しの一時ファイルの名前。
const TEMP_PATTERN: &str = "utattemix-export-*.tmp";

/// 「ロックを持っている間は戻らない」ことを確かめるときに待つ時間。
const BLOCKED_FOR: Duration = Duration::from_millis(200);

/// 書き出し先に先に置いておく中身 (失敗やキャンセルの後も残る)。
const ORIGINAL: &[u8] = b"original";

/// 「ボーカル音源に合わせる」レートの設定。
fn settings(format: ExportFormat, channels: ExportChannels) -> ExportSettings {
    ExportSettings {
        rate: RateChoice::MatchCoverVocal,
        format,
        channels,
    }
}

fn int24() -> ExportSettings {
    settings(
        ExportFormat::Int24 { dither: false },
        ExportChannels::Stereo,
    )
}

fn float() -> ExportSettings {
    settings(ExportFormat::Float32, ExportChannels::Stereo)
}

#[track_caller]
fn apply(session: &mut Session, command: Command) {
    assert!(session.apply(command), "コマンドを適用できる");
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

#[track_caller]
fn start(session: &mut Session, prepared: PreparedExport, dest: &Path) -> JobId {
    let started = session.start_export(prepared, dest.to_path_buf());
    assert_eq!(started.err(), None, "書き出しを始められる");
    started.unwrap_or(JobId(0))
}

/// 内容を決めて書き出し、終わるまでの出来事を返す。
#[track_caller]
fn export(
    session: &mut Session,
    settings: &ExportSettings,
    range: Option<(Seconds, Seconds)>,
    dest: &Path,
) -> Vec<SessionEvent> {
    let prepared = prepared(session, settings, range);
    start(session, prepared, dest);
    wait_idle(session)
}

fn completed(dest: &Path, attenuation_tenths_db: Option<u32>) -> SessionEvent {
    SessionEvent::ExportCompleted {
        path: dest.to_path_buf(),
        attenuation_tenths_db,
    }
}

fn failed(dest: &Path, failure: ExportFailure) -> SessionEvent {
    SessionEvent::ExportFailed {
        path: dest.to_path_buf(),
        failure,
    }
}

/// 下げずに書き出せて、書いたファイルの中身を返す。
#[track_caller]
fn written(
    session: &mut Session,
    settings: &ExportSettings,
    range: Option<(Seconds, Seconds)>,
    dest: &Path,
) -> Vec<u8> {
    assert_eq!(
        export(session, settings, range, dest),
        vec![completed(dest, None)]
    );
    std::fs::read(dest).expect("書き出したファイルを読める")
}

/// `tmp` の下の `out\out.wav` に `ORIGINAL` を置く。
fn existing_dest(tmp: &TempDir) -> PathBuf {
    tmp.write("out/out.wav", ORIGINAL)
}

/// 書き出し先が `ORIGINAL` のままで、フォルダにほかのファイルがない。
#[track_caller]
fn assert_untouched(dest: &Path) {
    assert_eq!(std::fs::read(dest).expect("読める"), ORIGINAL);
    assert_eq!(
        file_names(dest.parent().expect("親")),
        vec!["out.wav".to_string()],
        "一時ファイルを残さない"
    );
}

/// デコードしたサンプルを集める受け手。
#[derive(Default)]
struct Collect {
    format: Option<AudioFormat>,
    samples: Vec<f32>,
}

impl DecodeSink for Collect {
    fn format(&mut self, format: AudioFormat) -> Result<(), SinkError> {
        self.format = Some(format);
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// ファイルの中身を、アプリの読み込みと同じデコーダーで読む。 `(チャンネル数, サンプル)`。
#[track_caller]
fn decode(bytes: &[u8]) -> (u16, Vec<f32>) {
    let mut sink = Collect::default();
    let mut source = Cursor::new(bytes.to_vec());
    let decoded = DefaultDecoder.decode(&mut source, bytes.len() as u64, &mut sink);
    assert!(decoded.is_ok(), "読める");
    (sink.format.expect("形式").channels, sink.samples)
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// `step` の `nth` 回目の区切りで、キャンセルが要求されるまで止まる。 返すのは、止まった時に届く受け手と、
/// その後に差し込み口が呼ばれた回数。
fn wait_cancel_at(
    session: &mut Session,
    step: ExportStep,
    nth: usize,
) -> (Receiver<()>, Arc<AtomicUsize>) {
    let (sender, receiver) = bounded(1);
    let count = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let later = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&later);
    session.set_export_step_hook_for_test(Some(Arc::new(move |at, ctx| {
        if stopped.load(Ordering::SeqCst) {
            counted.fetch_add(1, Ordering::SeqCst);
        }
        if at == step && count.fetch_add(1, Ordering::SeqCst) + 1 == nth {
            stopped.store(true, Ordering::SeqCst);
            let _ = sender.send(());
            let deadline = Instant::now() + WAIT_LIMIT;
            while !ctx.is_cancelled() {
                assert!(Instant::now() < deadline, "キャンセルが要求されない");
                std::thread::yield_now();
            }
        }
    })));
    (receiver, later)
}

#[track_caller]
fn assert_arrived(receiver: &Receiver<()>) {
    assert_eq!(
        receiver.recv_timeout(WAIT_LIMIT),
        Ok(()),
        "止まる位置に届く"
    );
}

/// 書き出しの段の区切りで、テストが再開させるまで 1 回だけ止まる。
fn stop_at(session: &mut Session, step: ExportStep) -> Arc<StopHandle> {
    let (signal, handle) = StopSignal::new();
    session.set_export_step_hook_for_test(Some(Arc::new(move |at, _ctx| {
        if at == step {
            signal.fire();
        }
    })));
    handle
}

/// 段の区切りごとの、(段, 進み具合) を記録する。
fn record_steps(session: &mut Session) -> Arc<Mutex<Vec<(ExportStep, u8)>>> {
    let steps = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&steps);
    session.set_export_step_hook_for_test(Some(Arc::new(move |step, ctx| {
        recorded
            .lock()
            .expect("ロック")
            .push((step, ctx.percent_now()));
    })));
    steps
}

fn script_rig() -> (Rig, Arc<ScriptFs>) {
    let script = ScriptFs::new();
    let rig = Rig::with(RigOptions {
        fs: Some(script.clone()),
        ..Default::default()
    });
    (rig, script)
}

fn fs_rig(fs: FakeFs) -> Rig {
    Rig::with(RigOptions {
        fs: Some(Arc::new(fs)),
        ..Default::default()
    })
}

// ---- X1: レート ----

#[test]
fn x1_an_unlisted_rate_is_written() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &wav_pcm16(1, 22050, &[100; 200]));
    let dest = rig.tmp.path().join("out.wav");

    let bytes = written(&mut rig.session, &int24(), None, &dest);

    assert_eq!(&bytes[24..28], &22050_u32.to_le_bytes(), "見出しのレート");
    assert_eq!(decode(&bytes).1.len(), 400, "200 フレームのステレオ");
}

// ---- X2: ビット単位で同一 ----

#[test]
fn x2_an_unedited_source_survives_to_the_file() {
    let int16: [i16; 8] = [0, 1, -1, 16_384, -32_768, 32_767, 12_345, -23_456];
    let int24: [i32; 8] = [
        0, 1, -1, 4_194_304, -8_388_608, 8_388_607, 1_234_567, -7_654_321,
    ];
    let floats: [f32; 8] = [0.0, 1.0e-7, -0.333_333_34, 0.5, -1.0, 1.0, 1.25, -2.5];
    for channels in [1_u16, 2] {
        let sources = [
            (
                "16 bit",
                wav_pcm16(channels, 48000, &int16),
                vec![
                    ExportFormat::Int16 { dither: true },
                    ExportFormat::Int16 { dither: false },
                ],
            ),
            (
                "24 bit",
                wav_pcm24(channels, 48000, &int24),
                vec![
                    ExportFormat::Int24 { dither: true },
                    ExportFormat::Int24 { dither: false },
                ],
            ),
            (
                "32 bit float",
                wav_f32(channels, 48000, &floats),
                vec![ExportFormat::Float32],
            ),
        ];
        // モノラルにすると、2 チャンネルの音源は元と同じにならない
        let outputs: &[ExportChannels] = if channels == 1 {
            &[ExportChannels::Mono, ExportChannels::Stereo]
        } else {
            &[ExportChannels::Stereo]
        };
        for (what, wav, formats) in sources {
            let source = decode(&wav).1;
            for format in formats {
                for &output in outputs {
                    let what = format!("{what} {channels}ch {format:?} {output:?}");
                    let mut rig = Rig::new();
                    rig.add_file("a.wav", &wav);
                    let dest = rig.tmp.path().join("out.wav");

                    let bytes = written(&mut rig.session, &settings(format, output), None, &dest);

                    let (written_channels, samples) = decode(&bytes);
                    let expected: Vec<f32> = match (channels, output) {
                        (1, ExportChannels::Stereo) => {
                            source.iter().flat_map(|s| [*s, *s]).collect()
                        }
                        _ => source.clone(),
                    };
                    let expected_channels = match output {
                        ExportChannels::Mono => 1,
                        ExportChannels::Stereo => 2,
                    };
                    assert_eq!(written_channels, expected_channels, "{what}");
                    assert_eq!(bits(&samples), bits(&expected), "{what}");
                }
            }
        }
    }
}

/// `rig` の版を 16 bit・ディザありで書き出し、左右に分けて返す。
#[track_caller]
fn export_int16(rig: &mut EditRig, dest: &Path) -> (Vec<f32>, Vec<f32>) {
    let settings = settings(ExportFormat::Int16 { dither: true }, ExportChannels::Stereo);
    let bytes = written(&mut rig.loaded.session, &settings, None, dest);
    let samples = decode(&bytes).1;
    (
        samples.iter().step_by(2).copied().collect(),
        samples.iter().skip(1).step_by(2).copied().collect(),
    )
}

#[test]
fn x2_unedited_parts_survive_next_to_an_edit() {
    let tmp = TempDir::new("export-job");
    let mut rig = EditRig::pcm16(&tmp);
    rig.insert_marks();
    let source = rig.samples.clone();
    let dest = tmp.path().join("out.wav");
    #[track_caller]
    fn assert_source_at(out: &(Vec<f32>, Vec<f32>), source: &[f32], range: std::ops::Range<usize>) {
        assert_eq!(out.0.len(), source.len());
        assert_eq!(
            bits(&out.0[range.clone()]),
            bits(&source[range.clone()]),
            "左 {range:?}"
        );
        assert_eq!(
            bits(&out.1[range.clone()]),
            bits(&source[range.clone()]),
            "右 {range:?}"
        );
    }

    // 音高の編集: レンダリングの範囲 [18240, 29760) の外が同じ
    show_and_wait(&mut rig, phrases_with(raise(3, 100.0)));
    let out = export_int16(&mut rig, &dest);
    assert_source_at(&out, &source, 0..18_240);
    assert_source_at(&out, &source, 29_760..48_000);
    assert!(
        out.0[18_240..29_760] != source[18_240..29_760],
        "前提: 編集した所は違う"
    );

    // B を動かす: A と C の部分が同じ
    show_and_wait(&mut rig, phrases_with(moved_b(1_200)));
    let out = export_int16(&mut rig, &dest);
    assert_source_at(&out, &source, 0..14_400);
    assert_source_at(&out, &source, 33_600..48_000);
    assert!(out.0 != source, "前提: 動かした所は違う");

    for phrases in [phrases_with(|note| note), phrases_with(equal_manuals)] {
        show_and_wait(&mut rig, phrases);
        let out = export_int16(&mut rig, &dest);
        assert_source_at(&out, &source, 0..48_000);
    }
}

// ---- X3: 下げる量 ----

/// 値がすべて `a` と `b` の 2 本 (パン `pan`) を重ねて書き出す。 `(下げた量, 書いたサンプル)`。
#[track_caller]
fn export_pair(
    a: f32,
    b: f32,
    pan: f64,
    format: ExportFormat,
    channels: ExportChannels,
) -> (Option<u32>, Vec<f32>) {
    let mut rig = Rig::new();
    for value in [a, b] {
        let track = rig.add_track(&[value; 100]);
        if pan != 0.0 {
            apply(&mut rig.session, Command::SetPan { track, pan });
        }
    }
    let dest = rig.tmp.path().join("out.wav");
    let events = export(&mut rig.session, &settings(format, channels), None, &dest);
    let attenuation = match events.as_slice() {
        [
            SessionEvent::ExportCompleted {
                attenuation_tenths_db,
                ..
            },
        ] => *attenuation_tenths_db,
        other => panic!("完了だけが出る: {other:?}"),
    };
    let samples = decode(&std::fs::read(&dest).expect("読める")).1;
    (attenuation, samples)
}

#[track_caller]
fn assert_all_near(samples: &[f32], expected: f64, tolerance: f64) {
    assert!(!samples.is_empty());
    for &sample in samples {
        assert!(
            (f64::from(sample) - expected).abs() <= tolerance,
            "{sample} が {expected} と違う"
        );
    }
}

#[test]
fn x3_a_loud_mix_is_lowered() {
    use ExportChannels::{Mono, Stereo};
    let int24 = ExportFormat::Int24 { dither: false };
    let int16 = ExportFormat::Int16 { dither: true };

    // 最大 1.5 は、3.6 dB 下げると 1.5 × 10^(-0.18) = 0.99104017
    let (attenuation, samples) = export_pair(0.75, 0.75, 0.0, int24, Stereo);
    assert_eq!(attenuation, Some(36));
    assert_all_near(&samples, 0.991_040_17, 1.0e-6);
    assert!(samples.iter().all(|sample| sample.abs() <= 1.0));

    let (attenuation, samples) = export_pair(0.75, 0.75, 0.0, int16, Stereo);
    assert_eq!(attenuation, Some(36));
    assert_all_near(&samples, 0.991_040_17, 1.0 / 16_384.0);

    // ちょうど 1.0 では下げない
    let (attenuation, _) = export_pair(0.5, 0.5, 0.0, int24, Stereo);
    assert_eq!(attenuation, None);

    // わずかに超える
    let (attenuation, samples) = export_pair(0.5, 0.500_01, 0.0, int24, Stereo);
    assert_eq!(attenuation, Some(1));
    assert!(samples.iter().all(|sample| sample.abs() <= 1.0));

    // 32 bit float では下げない
    let (attenuation, samples) = export_pair(0.75, 0.75, 0.0, ExportFormat::Float32, Stereo);
    assert_eq!(attenuation, None);
    assert_eq!(samples, vec![1.5; 200]);

    // モノラルは、左右の平均にした後の値で測る。 左に寄せた 2 本は、左が 1.5、右が 0
    let (attenuation, _) = export_pair(0.75, 0.75, -1.0, int24, Stereo);
    assert_eq!(attenuation, Some(36));
    let (attenuation, samples) = export_pair(0.75, 0.75, -1.0, int24, Mono);
    assert_eq!(attenuation, None);
    assert_eq!(samples, vec![0.75; 100]);
    let (attenuation, samples) = export_pair(0.75, 0.75, 0.0, int24, Mono);
    assert_eq!(attenuation, Some(36));
    assert_all_near(&samples, 0.991_040_17, 1.0e-6);
}

// ---- X4: 決めた後の変更 ----

/// トラック 1 の解析を始め、結果が版に反映されるまで待つ。
fn reflect_analysis(session: &mut Session) {
    let before = session.current_version_id();
    assert!(
        session.start_analysis(TrackId(1)).is_some(),
        "解析を始められる"
    );
    let deadline = Instant::now() + WAIT_LIMIT;
    while session
        .jobs()
        .iter()
        .any(|job| job.kind == JobKind::Analyze)
    {
        session.poll();
        assert!(Instant::now() < deadline, "解析が終わらない");
        std::thread::yield_now();
    }
    assert_ne!(session.current_version_id(), before, "前提: 版が変わった");
    assert!(
        session.committed_document().tracks()[0].analysis.is_some(),
        "前提: 解析の結果が入った"
    );
}

/// 長さの違う雑音の 2 本を読み込む。
fn noise_tracks(rig: &mut Rig) {
    rig.add_track(&noise(1, 0.3, 5_000));
    rig.add_track(&noise(2, 0.3, 3_000));
}

#[test]
fn x4_later_changes_do_not_reach_the_file() {
    let settings = settings(ExportFormat::Int16 { dither: true }, ExportChannels::Stereo);
    let changes: [(&str, Change); 4] = [
        ("解析の結果の反映", reflect_analysis),
        ("音量", |session| {
            apply(
                session,
                Command::SetVolume {
                    track: TrackId(1),
                    db: -6.0,
                },
            )
        }),
        ("トラックの削除", |session| {
            apply(session, Command::RemoveTrack { track: TrackId(1) })
        }),
        ("新規プロジェクト", |session| {
            assert!(session.new_project())
        }),
    ];
    let reference = {
        let mut rig = Rig::new();
        noise_tracks(&mut rig);
        let dest = rig.tmp.path().join("out.wav");
        written(&mut rig.session, &settings, None, &dest)
    };

    for (what, change) in changes {
        // ジョブを始める前
        let mut rig = Rig::new();
        noise_tracks(&mut rig);
        let dest = rig.tmp.path().join("out.wav");
        let content = prepared(&rig.session, &settings, None);
        change(&mut rig.session);
        start(&mut rig.session, content, &dest);
        assert_eq!(wait_idle(&mut rig.session), vec![completed(&dest, None)]);
        assert!(
            std::fs::read(&dest).unwrap() == reference,
            "{what}: 始める前"
        );

        // ジョブを始めた後。 音を作る段と、一時ファイルを作るときで止める
        for stage in ["音を作る段", "一時ファイルを作るとき"] {
            let (mut rig, script) = script_rig();
            noise_tracks(&mut rig);
            let dest = rig.tmp.path().join("out.wav");
            let stop = if stage == "音を作る段" {
                stop_at(&mut rig.session, ExportStep::Render)
            } else {
                script.stop(Op::CreateNew, TEMP_PATTERN)
            };
            let content = prepared(&rig.session, &settings, None);
            start(&mut rig.session, content, &dest);
            stop.wait_arrived();
            change(&mut rig.session);
            stop.release();
            assert_eq!(
                wait_idle(&mut rig.session),
                vec![completed(&dest, None)],
                "{what}: {stage}"
            );
            assert!(
                std::fs::read(&dest).unwrap() == reference,
                "{what}: {stage}"
            );
        }
    }
}

/// `rig` の書き出しを書く段で止め、`swap` で差し替える。 書き出しは続いて完了し、書いたファイルが、差し替えなかった
/// ときと同じになる。
#[track_caller]
fn assert_the_export_survives<T>(
    app: &mut T,
    session: fn(&mut T) -> &mut Session,
    folder: &Path,
    swap: impl FnOnce(&mut T),
) {
    let reference_dest = folder.join("reference.wav");
    let reference = written(session(app), &float(), None, &reference_dest);
    let dest = folder.join("out.wav");
    let stop = stop_at(session(app), ExportStep::Write);
    let content = prepared(session(app), &float(), None);
    start(session(app), content, &dest);
    stop.wait_arrived();

    swap(app);

    stop.release();
    assert_eq!(wait_idle(session(app)), vec![completed(&dest, None)]);
    assert!(std::fs::read(&dest).unwrap() == reference, "書いたファイル");
}

#[test]
fn opening_a_project_does_not_stop_the_export() {
    let mut other = Rig::new();
    other.add_track(&[0.5; 100]);
    other.save(&other.dir("other"));
    let project = other.dir("other.voxproj");
    let mut rig = Rig::new();
    noise_tracks(&mut rig);
    let folder = rig.tmp.path().to_path_buf();

    assert_the_export_survives(
        &mut rig,
        |rig| &mut rig.session,
        &folder,
        |rig| {
            rig.open(&project);
            assert_eq!(
                rig.session.project_path(),
                Some(project.as_path()),
                "前提: 差し替えた"
            );
            assert_eq!(rig.track_count(), 1, "前提: 差し替えた");
        },
    );
}

#[test]
fn recovering_does_not_stop_the_export() {
    let mut app = app_with_leftover();
    noise_tracks(&mut app.rig.rig);
    let folder = app.rig.rig.tmp.path().to_path_buf();
    let leftover = app.only();

    assert_the_export_survives(
        &mut app,
        |app| &mut app.rig.rig.session,
        &folder,
        |app| {
            app.recover(&leftover);
            app.settle();
            let volumes: Vec<f64> = app
                .rig
                .rig
                .session
                .document()
                .tracks()
                .iter()
                .map(|track| track.volume_db)
                .collect();
            assert_eq!(volumes, vec![-3.0, -6.0], "前提: 復旧した内容に差し替えた");
        },
    );
}

// ---- X5: バックグラウンド、進み具合 ----

#[test]
fn x5_progress_never_goes_back_and_ends_at_100() {
    // 48000 フレームは、混ぜる区切り 12 個
    let cases = [(int24(), Some(60), 70), (float(), None, 66)];
    for (settings, first_measure, first_write) in cases {
        let mut rig = Rig::new();
        rig.add_track(&noise(3, 0.3, 48_000));
        let dest = rig.tmp.path().join("out.wav");
        let steps = record_steps(&mut rig.session);

        assert_eq!(
            export(&mut rig.session, &settings, None, &dest),
            vec![completed(&dest, None)]
        );

        let steps = steps.lock().expect("ロック").clone();
        let first_of = |step: ExportStep| {
            steps
                .iter()
                .find(|(at, _)| *at == step)
                .map(|(_, percent)| *percent)
        };
        assert_eq!(first_of(ExportStep::Measure), first_measure);
        assert_eq!(first_of(ExportStep::Write), Some(first_write));
        assert_eq!(first_of(ExportStep::Replace), Some(99), "置き換えの前");
        assert_eq!(steps.last(), Some(&(ExportStep::Done, 100)));
        let percents: Vec<u8> = steps.iter().map(|(_, percent)| *percent).collect();
        assert!(
            percents.windows(2).all(|pair| pair[0] <= pair[1]),
            "戻らない: {percents:?}"
        );
        assert!(
            percents[..percents.len() - 1].iter().all(|&p| p <= 99),
            "置き換えの前は 99 以下: {percents:?}"
        );
        let mut writing: Vec<u8> = steps
            .iter()
            .filter(|(at, _)| *at == ExportStep::Write)
            .map(|(_, percent)| *percent)
            .collect();
        writing.dedup();
        assert!(writing.len() > 10, "区切りごとに進む: {writing:?}");
    }
}

#[test]
fn x5_editing_and_playback_continue() {
    let mut rig = Rig::new();
    rig.add_track(&noise(3, 0.3, 48_000));
    let dest = rig.tmp.path().join("out.wav");
    let stop = stop_at(&mut rig.session, ExportStep::Write);
    let content = prepared(&rig.session, &float(), None);
    start(&mut rig.session, content, &dest);
    stop.wait_arrived();

    rig.set_volume(-6.0);
    rig.session.seek(Seconds(0.0));
    rig.fake.callback(0).expect("ストリームを開いている");
    rig.session.play();
    rig.session.wait_audio_idle();
    let before = rig.session.playhead_frames();
    let (left, _) = rig.read(1_000);
    assert!(left.iter().any(|sample| *sample != 0.0), "無音でない");
    assert!(rig.session.playhead_frames() > before, "再生が進む");

    stop.release();
    assert_eq!(wait_idle(&mut rig.session), vec![completed(&dest, None)]);
}

#[test]
fn x5_a_second_export_is_refused() {
    let mut rig = Rig::new();
    rig.add_track(&[0.25; 100]);
    let first = rig.tmp.path().join("first.wav");
    let second = rig.tmp.path().join("second.wav");
    let one = prepared(&rig.session, &float(), None);
    let two = prepared(&rig.session, &float(), None);
    let stop = stop_at(&mut rig.session, ExportStep::Write);

    start(&mut rig.session, one, &first);
    stop.wait_arrived();
    assert_eq!(
        rig.session.start_export(two, second.clone()).err(),
        Some(StartExportError::AlreadyRunning)
    );
    assert_eq!(
        rig.session.export_refusal(&float(), None),
        Some(ExportRefusal::AlreadyRunning)
    );

    stop.release();
    assert_eq!(wait_idle(&mut rig.session), vec![completed(&first, None)]);
    assert!(!second.exists());
}

#[test]
fn x5_a_cancelled_export_still_blocks_the_next() {
    let mut rig = Rig::new();
    rig.add_track(&[0.25; 100]);
    let dest = rig.tmp.path().join("out.wav");
    let one = prepared(&rig.session, &float(), None);
    let two = prepared(&rig.session, &float(), None);
    let stop = stop_at(&mut rig.session, ExportStep::Write);
    let id = start(&mut rig.session, one, &dest);
    stop.wait_arrived();

    rig.session.cancel_job(id);
    assert_eq!(
        rig.session.start_export(two, dest.clone()).err(),
        Some(StartExportError::AlreadyRunning)
    );
    stop.release();
    assert_eq!(
        rig.session.export_refusal(&float(), None),
        Some(ExportRefusal::AlreadyRunning),
        "結果を受け取る前"
    );

    assert_eq!(wait_idle(&mut rig.session), Vec::new());
    assert_eq!(rig.session.export_refusal(&float(), None), None);
    written(&mut rig.session, &float(), None, &dest);
}

// ---- X6: キャンセル ----

#[test]
fn x6_cancelling_leaves_nothing() {
    let cases = [
        ("音を作る途中", ExportStep::Render, 1),
        ("測る途中", ExportStep::Measure, 2),
        ("書く途中", ExportStep::Write, 2),
        ("ロックを取った後", ExportStep::Locked, 1),
    ];
    for (what, step, nth) in cases {
        let mut rig = Rig::new();
        rig.add_track(&noise(3, 0.3, 48_000));
        let dest = existing_dest(&rig.tmp);
        let (arrived, later) = wait_cancel_at(&mut rig.session, step, nth);
        let content = prepared(&rig.session, &int24(), None);
        let id = start(&mut rig.session, content, &dest);
        assert_arrived(&arrived);
        if step == ExportStep::Write {
            assert_eq!(
                file_names(dest.parent().unwrap()).len(),
                2,
                "一時ファイルに書いている"
            );
        }

        rig.session.cancel_job(id);

        assert_eq!(wait_idle(&mut rig.session), Vec::new(), "{what}");
        assert_untouched(&dest);
        assert_eq!(
            later.load(Ordering::SeqCst),
            0,
            "{what}: 次の区切りに進まない"
        );
    }

    // 置き換えの直前 (同期で止める)
    let (mut rig, script) = script_rig();
    rig.add_track(&noise(3, 0.3, 48_000));
    let dest = existing_dest(&rig.tmp);
    let stop = script.stop(Op::SyncAll, TEMP_PATTERN);
    let content = prepared(&rig.session, &int24(), None);
    let id = start(&mut rig.session, content, &dest);
    stop.wait_arrived();
    rig.session.cancel_job(id);
    stop.release();
    assert_eq!(wait_idle(&mut rig.session), Vec::new(), "置き換えの直前");
    assert_untouched(&dest);
    assert_eq!(script.count(Op::Rename, TEMP_PATTERN), 0, "置き換えない");

    // キャンセルの後の失敗は、失敗を返さない
    let (signal, stop) = StopSignal::new();
    let mut rig = fs_rig(FakeFs {
        rename: Some(Box::new(move |from, to| {
            if to.ends_with("out.wav") {
                signal.fire();
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            RealFileOps.rename(from, to)
        })),
        ..Default::default()
    });
    rig.add_track(&[0.25; 100]);
    let dest = existing_dest(&rig.tmp);
    let content = prepared(&rig.session, &int24(), None);
    let id = start(&mut rig.session, content, &dest);
    stop.wait_arrived();
    rig.session.cancel_job(id);
    stop.release();
    assert_eq!(
        wait_idle(&mut rig.session),
        Vec::new(),
        "キャンセルの後の失敗"
    );
    assert_untouched(&dest);
}

#[test]
fn x6_a_cancel_after_the_replacement_completes() {
    let (signal, stop) = StopSignal::new();
    let mut rig = fs_rig(FakeFs {
        rename: Some(Box::new(move |from, to| {
            RealFileOps.rename(from, to)?;
            if to.ends_with("out.wav") {
                signal.fire();
            }
            Ok(())
        })),
        ..Default::default()
    });
    rig.add_track(&[0.25; 100]);
    let dest = existing_dest(&rig.tmp);
    let content = prepared(&rig.session, &float(), None);
    let id = start(&mut rig.session, content, &dest);
    stop.wait_arrived();

    rig.session.cancel_job(id);
    stop.release();

    assert_eq!(wait_idle(&mut rig.session), vec![completed(&dest, None)]);
    assert_eq!(decode(&std::fs::read(&dest).unwrap()).1, vec![0.25; 200]);
}

// ---- X8: 使用中の音源 ----

#[test]
fn x8_a_source_file_is_refused() {
    let mut writer = Rig::new();
    let (lost, _) = writer.add_file("s0.wav", &wav_f32(1, 48000, &[0.1; 100]));
    let (opened, _) = writer.add_file("s1.wav", &wav_f32(1, 48000, &[0.2; 100]));
    writer.save(&writer.dir("m"));
    std::fs::remove_file(&lost).unwrap();
    let mut rig = Rig::new();
    rig.open(&writer.dir("m.voxproj"));
    apply(
        &mut rig.session,
        Command::SetMute {
            track: TrackId(1),
            on: true,
        },
    );
    let (added, _) = rig.add_file("c.wav", &wav_f32(1, 48000, &[0.3; 100]));
    let (undone, _) = rig.add_file("d.wav", &wav_f32(1, 48000, &[0.4; 100]));
    assert!(rig.session.undo());
    assert_eq!(rig.track_count(), 3, "前提: 4 本目は元に戻した");
    std::fs::create_dir_all(rig.tmp.path().join("sub")).unwrap();

    let cases = [
        ("音源の場所", added.clone()),
        ("大文字にした場所", rig.tmp.path().join("C.WAV")),
        (
            "`..` を通る場所",
            rig.tmp.path().join("sub").join("..").join("c.wav"),
        ),
        ("開いたプロジェクトの音源", opened),
        ("参照切れの音源の元の場所", lost),
        ("元に戻した音源", undone),
    ];
    for (what, dest) in cases {
        let before = std::fs::read(&dest).ok();
        let content = prepared(&rig.session, &float(), None);

        assert_eq!(
            rig.session.start_export(content, dest.clone()).err(),
            Some(StartExportError::SourceInUse),
            "{what}"
        );

        assert!(!rig.session.has_running_jobs(), "{what}: 始めない");
        assert_eq!(std::fs::read(&dest).ok(), before, "{what}: 変わらない");
    }
}

#[test]
fn x8_the_sources_of_the_content_stay_protected() {
    let mut rig = Rig::new();
    let wav = wav_f32(1, 48000, &[0.5; 100]);
    let (source, _) = rig.add_file("a.wav", &wav);
    let first = prepared(&rig.session, &float(), None);
    let second = prepared(&rig.session, &float(), None);
    assert!(rig.session.new_project());

    assert_eq!(
        rig.session.start_export(first, source.clone()).err(),
        Some(StartExportError::SourceInUse)
    );

    // 置き換えの直前の確認も、内容の音源を守る
    let files = rig.session.files_in_use().clone();
    rig.session.start_job(ExportJob::new(
        second,
        source.clone(),
        Arc::new(RealFileOps) as Arc<dyn FileOps>,
        files,
    ));
    assert_eq!(
        wait_idle(&mut rig.session),
        vec![failed(&source, ExportFailure::SourceInUse)]
    );
    assert!(std::fs::read(&source).unwrap() == wav, "変わらない");
}

#[test]
fn x8_a_file_loaded_during_the_export_is_not_replaced() {
    let old = wav_pcm16(1, 44100, &[1, 2, 3]);

    // 読み込みが、2 回目の確認の前に済んだ場合
    let (mut rig, script) = script_rig();
    rig.add_track(&[0.25; 100]);
    let dest = rig.tmp.write("out/out.wav", &old);
    let stop = script.stop(Op::SyncAll, TEMP_PATTERN);
    let content = prepared(&rig.session, &float(), None);
    start(&mut rig.session, content, &dest);
    stop.wait_arrived();
    rig.session.start_load(TrackRole::CoverVocal, dest.clone());
    let events = wait_events(&mut rig.session, 1);
    assert_eq!(events, vec![SessionEvent::TrackAdded(TrackId(2))]);
    stop.release();
    assert_eq!(
        wait_idle(&mut rig.session),
        vec![failed(&dest, ExportFailure::SourceInUse)]
    );
    assert!(std::fs::read(&dest).unwrap() == old, "変わらない");
    assert_eq!(
        file_names(dest.parent().unwrap()),
        vec!["out.wav".to_string()]
    );

    // 読み込みの途中の場合
    let (mut rig, script) = script_rig();
    rig.add_track(&[0.25; 100]);
    let dest = rig.tmp.write("out/out.wav", &old);
    let stop = script.stop(Op::SyncAll, TEMP_PATTERN);
    let content = prepared(&rig.session, &float(), None);
    start(&mut rig.session, content, &dest);
    stop.wait_arrived();
    let loading = script.stop_read_after("out.wav", 0);
    rig.session.start_load(TrackRole::CoverVocal, dest.clone());
    loading.wait_arrived();
    stop.release();
    let events = wait_events(&mut rig.session, 1);
    assert_eq!(events, vec![failed(&dest, ExportFailure::SourceInUse)]);
    assert!(std::fs::read(&dest).unwrap() == old, "変わらない");
    loading.release();
    wait_idle(&mut rig.session);
}

#[test]
fn a_held_file_is_refused_until_the_hold_is_dropped() {
    let mut rig = Rig::new();
    rig.add_track(&[0.25; 100]);
    let old = wav_pcm16(1, 44100, &[1, 2, 3]);
    let dest = rig.tmp.write("out/queued.wav", &old);
    let hold = rig.session.hold_source_file(&dest);
    let content = prepared(&rig.session, &float(), None);

    assert_eq!(
        rig.session.start_export(content, dest.clone()).err(),
        Some(StartExportError::SourceInUse)
    );
    assert!(std::fs::read(&dest).unwrap() == old, "変わらない");

    assert!(!rig.session.has_running_jobs(), "始めない");
    drop(hold);
    let content = prepared(&rig.session, &float(), None);
    start(&mut rig.session, content, &dest);
    assert_eq!(wait_idle(&mut rig.session), vec![completed(&dest, None)]);
}

// ---- X9: 断られた書き出し ----

#[test]
fn x9_refused_exports_create_no_file() {
    let mut rig = Rig::new();
    let folder = rig.tmp.path().join("out");
    std::fs::create_dir_all(&folder).unwrap();
    let empty = |what: &str| {
        assert_eq!(file_names(&folder), Vec::<String>::new(), "{what}");
    };

    assert_eq!(
        rig.session.prepare_export(&float(), None).err(),
        Some(ExportRefusal::NoAudibleTrack)
    );
    empty("音が出るトラックがない");

    let (source, _) = rig.add_file("out/a.wav", &wav_f32(1, 48000, &[0.25; 100]));
    std::fs::remove_file(&source).unwrap();
    assert_eq!(
        rig.session
            .prepare_export(&float(), Some((Seconds(1.0), Seconds(1.0))))
            .err(),
        Some(ExportRefusal::EmptyRange)
    );
    empty("範囲が空");
    let huge = ExportSettings {
        rate: RateChoice::Fixed(u32::MAX),
        format: ExportFormat::Float32,
        channels: ExportChannels::Stereo,
    };
    assert_eq!(
        rig.session.prepare_export(&huge, None).err(),
        Some(ExportRefusal::TooLarge)
    );
    empty("大きすぎる");

    let content = prepared(&rig.session, &float(), None);
    assert_eq!(
        rig.session.start_export(content, source).err(),
        Some(StartExportError::SourceInUse)
    );
    empty("使用中の音源");

    let content = prepared(&rig.session, &float(), None);
    let other = prepared(&rig.session, &float(), None);
    let stop = stop_at(&mut rig.session, ExportStep::Write);
    start(
        &mut rig.session,
        content,
        &rig.tmp.path().join("running.wav"),
    );
    stop.wait_arrived();
    assert_eq!(
        rig.session.start_export(other, folder.join("b.wav")).err(),
        Some(StartExportError::AlreadyRunning)
    );
    empty("書き出し中");
    stop.release();
    wait_idle(&mut rig.session);
}

// ---- X11: 失敗 ----

/// 範囲を曲の途中から選ぶ。
fn from_the_middle() -> Option<(Seconds, Seconds)> {
    Some((Seconds(0.5), Seconds(1.0)))
}

/// 版が、解析のデータのない編集を持つ。
fn without_analysis(rig: &mut EditRig) {
    push_tracks(rig, UNKNOWN_ANALYSIS, &[phrases_with(raise(3, 100.0))]);
}

fn missing_analysis(name: &str) -> ExportFailure {
    ExportFailure::MissingAnalysis {
        track_name: name.to_string(),
    }
}

#[test]
fn x11_each_cause_is_reported() {
    // 解析のデータがない
    let tmp = TempDir::new("export-job");
    let mut rig = marked(&tmp);
    let dest = existing_dest(&tmp);
    without_analysis(&mut rig);
    assert_eq!(
        export(&mut rig.loaded.session, &float(), from_the_middle(), &dest),
        vec![failed(&dest, missing_analysis("voice"))]
    );
    assert_untouched(&dest);
    push_tracks(&mut rig, UNKNOWN_ANALYSIS, &[phrases_with(|note| note)]);
    written(&mut rig.loaded.session, &float(), None, &dest);

    // 音を作れない。 位置は、範囲の始まりの 0.5 秒ではなく、曲の頭からの 0.38 秒
    let tmp = TempDir::new("export-job");
    let mut rig = marked(&tmp);
    let dest = existing_dest(&tmp);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(PanickingRenderer));
    crate::export_audio_tests::push(&mut rig, phrases_with(raise(3, 100.0)));
    assert_eq!(
        export(&mut rig.loaded.session, &float(), from_the_middle(), &dest),
        vec![failed(
            &dest,
            ExportFailure::RenderFailed {
                track_name: "voice".to_string(),
                at: Seconds(0.38),
            }
        )]
    );
    assert_untouched(&dest);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(PsolaRenderer));
    written(&mut rig.loaded.session, &float(), None, &dest);

    // 使用中の音源
    let old = wav_pcm16(1, 44100, &[1, 2, 3]);
    let (mut rig, script) = script_rig();
    rig.add_track(&[0.25; 100]);
    let dest = rig.tmp.write("out/out.wav", &old);
    let stop = script.stop(Op::SyncAll, TEMP_PATTERN);
    let content = prepared(&rig.session, &float(), None);
    start(&mut rig.session, content, &dest);
    stop.wait_arrived();
    rig.session.start_load(TrackRole::CoverVocal, dest.clone());
    wait_events(&mut rig.session, 1);
    stop.release();
    assert_eq!(
        wait_idle(&mut rig.session),
        vec![failed(&dest, ExportFailure::SourceInUse)]
    );
    assert!(std::fs::read(&dest).unwrap() == old);
    assert_eq!(
        file_names(dest.parent().unwrap()),
        vec!["out.wav".to_string()]
    );
    let other = rig.tmp.path().join("next.wav");
    written(&mut rig.session, &float(), None, &other);

    // 書き込めない、置き換えられない
    for (op, failure) in [
        (Op::CreateNew, ExportFailure::Write),
        (Op::SyncAll, ExportFailure::Write),
        (Op::Rename, ExportFailure::Replace),
    ] {
        let (mut rig, script) = script_rig();
        rig.add_track(&[0.25; 100]);
        let dest = existing_dest(&rig.tmp);
        script.fail(op, TEMP_PATTERN, io::ErrorKind::PermissionDenied, 1);
        assert_eq!(
            export(&mut rig.session, &float(), None, &dest),
            vec![failed(&dest, failure)],
            "{op:?}"
        );
        assert_untouched(&dest);
        written(&mut rig.session, &float(), None, &dest);
    }

    // そのほか: スレッドを作れない
    let mut rig = Rig::new();
    rig.add_track(&[0.25; 100]);
    let dest = existing_dest(&rig.tmp);
    let content = prepared(&rig.session, &float(), None);
    rig.session.job_host().fail_next_spawn();
    start(&mut rig.session, content, &dest);
    assert_eq!(
        wait_idle(&mut rig.session),
        vec![failed(&dest, ExportFailure::Other)]
    );
    assert_untouched(&dest);
    written(&mut rig.session, &float(), None, &dest);

    // そのほか: ジョブの panic
    let armed = Arc::new(AtomicUsize::new(1));
    let mut rig = fs_rig(FakeFs {
        rename: Some(Box::new(move |from, to| {
            if to.ends_with("out.wav") && armed.swap(0, Ordering::SeqCst) == 1 {
                panic!("置き換えでの panic (テスト)");
            }
            RealFileOps.rename(from, to)
        })),
        ..Default::default()
    });
    rig.add_track(&[0.25; 100]);
    let dest = existing_dest(&rig.tmp);
    assert_eq!(
        export(&mut rig.session, &float(), None, &dest),
        vec![failed(&dest, ExportFailure::Other)]
    );
    assert_untouched(&dest);
    written(&mut rig.session, &float(), None, &dest);
}

#[test]
fn x11_the_track_name_is_the_one_at_the_decision() {
    let changes: [(&str, Change); 3] = [
        ("名前の変更", |session| {
            apply(
                session,
                Command::SetName {
                    track: TrackId(1),
                    name: "renamed".to_string(),
                },
            )
        }),
        ("トラックの削除", |session| {
            apply(session, Command::RemoveTrack { track: TrackId(1) })
        }),
        ("新規プロジェクト", |session| {
            assert!(session.new_project())
        }),
    ];
    for (what, change) in changes {
        let tmp = TempDir::new("export-job");
        let mut rig = marked(&tmp);
        let dest = existing_dest(&tmp);
        without_analysis(&mut rig);
        let content = prepared(&rig.loaded.session, &float(), None);

        change(&mut rig.loaded.session);
        start(&mut rig.loaded.session, content, &dest);

        assert_eq!(
            wait_idle(&mut rig.loaded.session),
            vec![failed(&dest, missing_analysis("voice"))],
            "{what}"
        );
    }
}

#[test]
fn the_log_does_not_name_the_track() {
    let capture = Capture::start();
    let tmp = TempDir::new("export-job");
    let mut rig = marked(&tmp);
    apply(
        &mut rig.loaded.session,
        Command::SetName {
            track: TrackId(1),
            name: "secret-track".to_string(),
        },
    );
    let dest = existing_dest(&tmp);
    without_analysis(&mut rig);

    assert_eq!(
        export(&mut rig.loaded.session, &float(), None, &dest),
        vec![failed(&dest, missing_analysis("secret-track"))]
    );

    let failures = capture.lines("job failed");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("kind=export"), "{failures:?}");
    assert_eq!(capture.lines("secret-track"), Vec::<String>::new());
}

#[test]
fn the_log_gives_the_track_and_the_position() {
    let capture = Capture::start();

    // 解析のデータがない
    let tmp = TempDir::new("export-job");
    let mut rig = marked(&tmp);
    let dest = existing_dest(&tmp);
    without_analysis(&mut rig);
    export(&mut rig.loaded.session, &float(), None, &dest);

    // 音を作れない
    let tmp = TempDir::new("export-job");
    let mut rig = marked(&tmp);
    let dest = existing_dest(&tmp);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(PanickingRenderer));
    crate::export_audio_tests::push(&mut rig, phrases_with(raise(3, 100.0)));
    export(&mut rig.loaded.session, &float(), None, &dest);

    let lines = capture.lines("export audio not built");
    assert_eq!(lines.len(), 2, "{lines:?}");
    for line in &lines {
        assert!(line.contains("track=1"), "{line}");
        assert!(line.contains("at=0.38"), "{line}");
    }
}

// ---- X12: キャッシュの掃除と終了 ----

/// 使用量が確定するまで `poll` を繰り返す。
fn settle(session: &mut Session) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while session.cache_usage() == CacheUsage::Measuring {
        session.poll();
        assert!(Instant::now() < deadline, "使用量が確定しない");
        std::thread::yield_now();
    }
}

#[test]
fn x12_the_cache_cleanup_does_not_affect_the_export() {
    for stage in ["音を作る段", "一時ファイルを作るとき"] {
        let (mut rig, script) = script_rig();
        rig.add_track(&noise(3, 0.3, 48_000));
        let reference_dest = rig.tmp.path().join("reference.wav");
        let reference = written(&mut rig.session, &float(), None, &reference_dest);
        let before = rig.tmp.pcm_files();
        assert_eq!(before.len(), 1, "前提: {before:?}");
        let dest = rig.tmp.path().join("out.wav");
        let stop = if stage == "音を作る段" {
            stop_at(&mut rig.session, ExportStep::Render)
        } else {
            script.stop(Op::CreateNew, TEMP_PATTERN)
        };
        let content = prepared(&rig.session, &float(), None);
        start(&mut rig.session, content, &dest);
        stop.wait_arrived();

        assert!(rig.session.new_project());
        rig.session.poll();
        rig.session.wait_audio_idle();
        rig.session.set_cache_limit_bytes_for_test(1);
        settle(&mut rig.session);

        assert_eq!(
            rig.tmp.pcm_files(),
            before,
            "{stage}: 音源のデータが消えない"
        );
        stop.release();
        assert_eq!(
            wait_idle(&mut rig.session),
            vec![completed(&dest, None)],
            "{stage}"
        );
        assert!(
            std::fs::read(&dest).unwrap() == reference,
            "{stage}: 書いたファイル"
        );

        // 書き出しが手放した後は消える (残っていたのは、書き出しが使っていたため)
        rig.session.set_cache_limit_bytes_for_test(1);
        settle(&mut rig.session);
        assert_eq!(rig.tmp.pcm_files(), Vec::<String>::new(), "{stage}");
    }
}

#[test]
fn x12_quitting_cancels_and_cleans_up() {
    let mut rig = Rig::new();
    rig.add_track(&noise(3, 0.3, 48_000));
    let dest = existing_dest(&rig.tmp);
    let (arrived, _) = wait_cancel_at(&mut rig.session, ExportStep::Write, 2);
    let content = prepared(&rig.session, &float(), None);
    start(&mut rig.session, content, &dest);
    assert_arrived(&arrived);
    assert_eq!(
        file_names(dest.parent().unwrap()).len(),
        2,
        "一時ファイルに書いている"
    );

    rig.session.cancel_all_and_wait();

    assert_untouched(&dest);
}

// ---- X13: プロジェクトを変えない ----

#[test]
fn x13_the_project_is_unchanged() {
    let mut rig = Rig::new();
    rig.add_track(&noise(3, 0.3, 1_000));
    rig.set_volume(-3.0);
    let dir = rig.dir("p");
    let project = rig.dir("p.voxproj");
    let saved_files = || {
        (
            read_bytes(&project, "project.json"),
            read_bytes(&project, "history.bin"),
        )
    };
    rig.save(&dir);
    let before = saved_files();
    let dest = rig.tmp.path().join("out.wav");

    written(&mut rig.session, &int24(), None, &dest);

    assert!(saved_files() == before, "書き出しはファイルを変えない");
    rig.save(&dir);
    assert!(saved_files() == before, "保存し直しても同じ");

    // 保存していない変更がある状態
    rig.set_volume(-6.0);
    let state = (
        rig.session.current_version_id(),
        rig.session.is_dirty(),
        rig.session.can_undo(),
    );
    assert_eq!((state.1, state.2), (true, true), "前提");
    written(&mut rig.session, &int24(), None, &dest);
    assert_eq!(
        (
            rig.session.current_version_id(),
            rig.session.is_dirty(),
            rig.session.can_undo(),
        ),
        state
    );
    assert!(saved_files() == before);
}

// ---- ディザ ----

#[test]
fn the_dither_follows_the_frame_in_the_file() {
    let mut rig = Rig::new();
    // 0.3 は 16 bit でちょうど表せないので、どのサンプルにもディザが乗る
    rig.add_track(&[0.3; 9_600]);
    let settings = settings(ExportFormat::Int16 { dither: true }, ExportChannels::Stereo);
    let whole_dest = rig.tmp.path().join("whole.wav");
    let part_dest = rig.tmp.path().join("part.wav");

    let whole = decode(&written(&mut rig.session, &settings, None, &whole_dest)).1;
    let range = Some((Seconds(0.05), Seconds(0.15)));
    let part = decode(&written(&mut rig.session, &settings, range, &part_dest)).1;

    // 2 つ目の区切り (4096 フレーム) は、1 つ目と違う乱数
    assert!(whole[..8_192] != whole[8_192..16_384]);
    // 乱数は、曲ではなくファイルの中のフレームの番号で決まる
    assert_eq!(part.len(), 9_600, "4800 フレーム");
    assert_eq!(bits(&part), bits(&whole[..9_600]));
}

#[test]
fn the_dither_follows_the_frame_across_skipped_blocks() {
    let mut rig = Rig::new();
    rig.add_track(&noise(5, 0.3, 48_000));
    // 音源と違うレートで途中から書くので、範囲の前を捨てる区切りがある
    let settings_of = |format| ExportSettings {
        rate: RateChoice::Fixed(44100),
        format,
        channels: ExportChannels::Stereo,
    };
    let range = Some((Seconds(0.5), Seconds(0.75)));
    let float_dest = rig.tmp.path().join("float.wav");
    let int_dest = rig.tmp.path().join("int.wav");

    let floats = written(
        &mut rig.session,
        &settings_of(ExportFormat::Float32),
        range,
        &float_dest,
    );
    let ints = written(
        &mut rig.session,
        &settings_of(ExportFormat::Int16 { dither: true }),
        range,
        &int_dest,
    );

    // 同じ範囲を、番号 0 から 1 回で整数にする
    let floats = decode(&floats).1;
    assert_eq!(floats.len(), 22_050, "11025 フレーム (3 区切り)");
    let mut quantized = Vec::new();
    Quantizer::new(IntDepth::Bits16, 2, true).quantize(0, &floats, &mut quantized);
    let expected: Vec<f32> = quantized.iter().map(|&v| v as f32 / 32_768.0).collect();
    assert!(
        bits(&decode(&ints).1) == bits(&expected),
        "ディザの番号が違う"
    );
}

// ---- 測る範囲と、書き込みの失敗 ----

#[test]
fn a_loud_part_before_the_range_is_not_measured() {
    let mut rig = Rig::new();
    // 初めの 0.1 秒だけ、2 本の和が 1.5
    let mut samples = vec![0.75_f32; 4_800];
    samples.resize(9_600, 0.25);
    rig.add_track(&samples);
    rig.add_track(&samples);
    let whole_dest = rig.tmp.path().join("whole.wav");
    let part_dest = rig.tmp.path().join("part.wav");
    assert_eq!(
        export(&mut rig.session, &int24(), None, &whole_dest),
        vec![completed(&whole_dest, Some(36))],
        "前提: 全体では下げる"
    );

    let range = Some((Seconds(0.1), Seconds(0.2)));
    let part = written(&mut rig.session, &int24(), range, &part_dest);

    assert_eq!(decode(&part).1, vec![0.5; 9_600]);
}

#[test]
fn a_failure_in_the_middle_of_writing_is_reported() {
    let (mut rig, script) = script_rig();
    rig.add_track(&noise(3, 0.3, 48_000));
    let dest = existing_dest(&rig.tmp);
    let steps = record_steps(&mut rig.session);
    // 1 区切りは 32,768 バイト。 64 KiB ごとに出力に渡すので、2 回目 (4 区切り目) で失敗する
    script.fail_write_after(TEMP_PATTERN, 100_000, io::ErrorKind::StorageFull);

    assert_eq!(
        export(&mut rig.session, &float(), None, &dest),
        vec![failed(&dest, ExportFailure::Write)]
    );

    let writes = steps
        .lock()
        .expect("ロック")
        .iter()
        .filter(|(at, _)| *at == ExportStep::Write)
        .count();
    assert_eq!(writes, 4, "書いている途中で失敗する");
    assert_untouched(&dest);
    written(&mut rig.session, &float(), None, &dest);
}

// ---- 置き換えの間のロックと、後始末 ----

#[test]
fn no_load_starts_until_the_replacement_is_done() {
    let (signal, stop) = StopSignal::new();
    let mut rig = fs_rig(FakeFs {
        rename: Some(Box::new(move |from, to| {
            if to.ends_with("out.wav") {
                signal.fire();
            }
            RealFileOps.rename(from, to)
        })),
        ..Default::default()
    });
    rig.add_track(&[0.25; 100]);
    let dest = existing_dest(&rig.tmp);
    let content = prepared(&rig.session, &float(), None);
    start(&mut rig.session, content, &dest);
    stop.wait_arrived();

    let files = rig.session.files_in_use().clone();
    let path = dest.clone();
    let (sender, receiver) = bounded(1);
    let reader = std::thread::spawn(move || {
        let _reading = files.reading(&path);
        let _ = sender.send(());
    });
    assert_eq!(
        receiver.recv_timeout(BLOCKED_FOR),
        Err(RecvTimeoutError::Timeout),
        "置き換えの間は、読み込みの印を取れない"
    );
    stop.release();
    assert_eq!(receiver.recv_timeout(WAIT_LIMIT), Ok(()));
    reader.join().expect("終わる");
    assert_eq!(wait_idle(&mut rig.session), vec![completed(&dest, None)]);
}

#[test]
fn a_temporary_file_that_cannot_be_removed_is_logged() {
    let capture = Capture::start();
    let (mut rig, script) = script_rig();
    rig.add_track(&[0.25; 100]);
    let dest = existing_dest(&rig.tmp);
    script.fail(Op::Rename, TEMP_PATTERN, io::ErrorKind::PermissionDenied, 1);
    script.fail(
        Op::RemoveFile,
        TEMP_PATTERN,
        io::ErrorKind::PermissionDenied,
        1,
    );

    assert_eq!(
        export(&mut rig.session, &float(), None, &dest),
        vec![failed(&dest, ExportFailure::Replace)]
    );

    assert_eq!(capture.lines("export replace failed").len(), 1);
    let left = capture.lines("export temporary file not removed");
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].contains("utattemix-export-"), "{left:?}");
}

// ---- 範囲とレート ----

#[test]
fn a_range_at_another_rate_is_written() {
    let mut rig = Rig::new();
    rig.add_track(&noise(3, 0.3, 48_000));
    let settings = ExportSettings {
        rate: RateChoice::Fixed(44100),
        format: ExportFormat::Float32,
        channels: ExportChannels::Stereo,
    };
    let whole_dest = rig.tmp.path().join("whole.wav");
    let part_dest = rig.tmp.path().join("part.wav");

    let whole = decode(&written(&mut rig.session, &settings, None, &whole_dest)).1;
    let range = Some((Seconds(0.25), Seconds(0.75)));
    let part = decode(&written(&mut rig.session, &settings, range, &part_dest)).1;

    assert_eq!(whole.len(), 88_200);
    assert_eq!(part.len(), 44_100, "22050 フレーム");
    assert_eq!(bits(&part), bits(&whole[22_050..66_150]));
}
