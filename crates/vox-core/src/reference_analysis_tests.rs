//! オリジナルボーカルの解析のジョブ (#492、feature doc f228) の T1〜T4・T7・T9・T11。 解析は `GatedEstimator` で止めて、
//! 同期は条件変数と `poll` で取り、時間では待たない。 期待値は literal。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use vox_analysis::{
    PITCH_MARK_METHOD_VERSION, VocalAnalysisOutput, analyze_reference_vocal, analyze_vocal,
    estimate_pitch_marks,
};
use vox_engine::FakeOutput;
use vox_io::encode_analysis_frames;
use vox_model::{Phrase, PitchMarks, SourceFrame, SourceRange};
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use crate::analysis_job_tests::{
    AutoFixture, NoProgress, auto_config, auto_rig, other_samples, release_and_wait_idle, rows,
    vocal_wav, voice_samples, wait_started,
};
use crate::analysis_result::base_timing;
use crate::analyze_job::{AnalysisFailure, AnalyzeJob};
use crate::autosave_tests::{AutosaveRig, s};
use crate::project_tests::{Rig, RigOptions, device, opened, project_events, rewrite_json, saved};
use crate::recovery_tests::{App, Writer, recovered, recovery_events};
use crate::test_doubles::autosave_fs::ScriptAutosaveFs;
use crate::test_estimator::GatedEstimator;
use crate::test_support::{
    TempDir, WAIT_LIMIT, config, l1_wav, load_and_wait, load_track, wait_idle,
};
use crate::{
    Cents, Command, ExistingDest, ExportChannels, ExportFormat, ExportSettings, FrameCount,
    JobKind, NoteId, OutputSpan, PitchCorrectionCounts, PitchStrength, Pyin, RateChoice, Seconds,
    Session, SessionEvent, TrackFrame, TrackId, TrackRole, VocalAnalysis, pitch_correction_counts,
};

const ORIGINAL: TrackRole = TrackRole::OriginalVocal;

// ---- 補助 ----

/// チャンネルを交互に並べる。
fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
    assert_eq!(left.len(), right.len());
    left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect()
}

/// 左右で違うステレオ。 左は `voice_samples`、右はそれに別の高さの音を足したもの (中央を残す「弱」の結果と、左右の平均の
/// 解析の結果が違う)。
fn stereo_samples() -> Vec<f32> {
    let left = voice_samples();
    let right: Vec<f32> = left
        .iter()
        .zip(other_samples())
        .map(|(a, b)| (a + b) * 0.5)
        .collect();
    interleave(&left, &right)
}

/// チャンネルを交互に並べたステレオの、左右の平均。 期待値が本番のモノラル化の誤りに追随しないように、ここで書く。
fn mean_of_left_and_right(stereo: &[f32]) -> Vec<f32> {
    let (frames, _) = stereo.as_chunks::<2>();
    frames.iter().map(|[l, r]| (l + r) * 0.5).collect()
}

fn frames_hash(output: &VocalAnalysisOutput) -> [u8; 32] {
    *blake3::hash(&encode_analysis_frames(&output.frames)).as_bytes()
}

/// 最後に commit した版の、`index` 番目のトラックの解析結果。
#[track_caller]
fn analysis_of(session: &Session, index: usize) -> VocalAnalysis {
    let analysis = session.committed_document().tracks()[index]
        .analysis
        .clone();
    assert!(analysis.is_some(), "解析結果がある");
    analysis.unwrap()
}

/// `index` 番目のトラックの解析結果のフレームの値の、手法の版とハッシュ。
#[track_caller]
fn stored_frames(session: &Session, index: usize) -> (u32, [u8; 32]) {
    let analysis = analysis_of(session, index);
    let frames = session
        .analysis_frames(&analysis.frames)
        .expect("フレームの値を持つ");
    (
        frames.method_version(),
        *blake3::hash(&encode_analysis_frames(&frames)).as_bytes(),
    )
}

/// 音符の元音源の範囲と中心音高 (解析値)。
fn note_values(analysis: &VocalAnalysis) -> Vec<(SourceRange, Cents)> {
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| (note.src, note.center.base))
        .collect()
}

fn output_values(output: &VocalAnalysisOutput) -> Vec<(SourceRange, Cents)> {
    output
        .notes
        .iter()
        .map(|note| (note.src, note.center))
        .collect()
}

fn analyze_jobs_started(session: &Session) -> usize {
    session.started_job_count_for_test(JobKind::Analyze)
}

// ---- T1: 読み込みで始める ----

#[test]
fn t1_loading_only_an_original_vocal_starts_the_analysis_and_adds_notes() {
    let mut fx = AutoFixture::new();

    let id = fx.load(ORIGINAL, "original.wav", &vocal_wav());

    assert_eq!(
        rows(&fx.session),
        vec![(JobKind::Analyze, "original".to_string())]
    );
    assert!(fx.session.analysis_running(id));
    assert!(fx.session.analysis_percent(id).is_some());
    assert!(!fx.session.can_start_analysis(id));
    let events = fx.release_and_wait();
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.analyses(), vec![true]);
    assert!(!note_values(&analysis_of(&fx.session, 0)).is_empty());
    // 読み込みと解析の 2 つ
    assert_eq!(fx.session.history_len(), 2);
}

#[test]
fn t1_the_original_mix_and_the_original_karaoke_start_no_analysis() {
    let mut fx = AutoFixture::new();

    let mix = fx.load(TrackRole::OriginalMix, "mix.wav", &vocal_wav());
    let karaoke = fx.load(TrackRole::OriginalKaraoke, "karaoke.wav", &vocal_wav());

    assert_eq!(analyze_jobs_started(&fx.session), 0);
    for id in [mix, karaoke] {
        assert!(!fx.session.can_start_analysis(id), "{id:?}");
        assert_eq!(fx.session.start_analysis(id), None, "{id:?}");
    }
    wait_idle(&mut fx.session);
    assert!(!fx.gate.started());
    assert_eq!(fx.analyses(), vec![false, false]);
}

#[test]
fn t1_two_original_vocals_are_both_analyzed() {
    let mut fx = AutoFixture::new();
    let first = fx.load(ORIGINAL, "first.wav", &vocal_wav());
    let second = fx.load(ORIGINAL, "second.wav", &wav_f32(1, 48000, &other_samples()));

    assert_eq!(
        rows(&fx.session),
        vec![
            (JobKind::Analyze, "first".to_string()),
            (JobKind::Analyze, "second".to_string())
        ]
    );
    assert!(fx.session.analysis_running(first));
    assert!(fx.session.analysis_running(second));
    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());
    assert_eq!(fx.analyses(), vec![true, true]);
}

#[test]
fn t1_a_stereo_original_vocal_gets_the_reference_result_of_the_interleaved_pcm() {
    let stereo = stereo_samples();
    let expected = analyze_reference_vocal(&stereo, 2, 48000, &Pyin::new(), &NoProgress)
        .expect("キャンセルしない解析は結果を返す");
    // 前提: 左右の平均をモノラルとして渡した結果とは違う
    let averaged = analyze_reference_vocal(
        &mean_of_left_and_right(&stereo),
        1,
        48000,
        &Pyin::new(),
        &NoProgress,
    )
    .expect("キャンセルしない解析は結果を返す");
    assert_ne!(frames_hash(&expected), frames_hash(&averaged));
    let mut fx = AutoFixture::new();
    fx.load(ORIGINAL, "stereo.wav", &wav_f32(2, 48000, &stereo));

    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());

    assert_eq!(
        stored_frames(&fx.session, 0),
        (1_000_001, frames_hash(&expected))
    );
    assert_eq!(
        note_values(&analysis_of(&fx.session, 0)),
        output_values(&expected)
    );
}

#[test]
fn t1_the_same_file_in_both_roles_gets_the_method_of_each_role() {
    let stereo = stereo_samples();
    let reference = analyze_reference_vocal(&stereo, 2, 48000, &Pyin::new(), &NoProgress)
        .expect("キャンセルしない解析は結果を返す");
    let cover = analyze_vocal(
        &mean_of_left_and_right(&stereo),
        48000,
        &Pyin::new(),
        &NoProgress,
    )
    .expect("キャンセルしない解析は結果を返す");
    let mut fx = AutoFixture::new();
    let bytes = wav_f32(2, 48000, &stereo);
    fx.load(ORIGINAL, "original.wav", &bytes);
    fx.load(TrackRole::CoverVocal, "cover.wav", &bytes);
    assert_eq!(
        rows(&fx.session),
        vec![
            (JobKind::Analyze, "original".to_string()),
            (JobKind::Analyze, "cover".to_string())
        ]
    );

    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());

    assert_eq!(
        stored_frames(&fx.session, 0),
        (1_000_001, frames_hash(&reference))
    );
    assert_eq!(stored_frames(&fx.session, 1), (1, frames_hash(&cover)));
    assert_eq!(
        note_values(&analysis_of(&fx.session, 1)),
        output_values(&cover)
    );
}

#[test]
fn t1_a_sample_rate_of_7999_hz_fails_and_8000_hz_succeeds() {
    // 7999 Hz は読み込みが拒むので、ジョブを直に作って渡す
    let tmp = TempDir::new("reference-rate");
    let mut session = Session::new(config(tmp.cache_dir()));
    let id = load_track(&mut session, &tmp, ORIGINAL, "vocal.wav", &vocal_wav());
    let source = session.committed_document().tracks()[0].source;
    let pcm = session.registry().pcm(&source).expect("PCM がある");
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("プールを作れる");
    session.start_job(AnalyzeJob::new(
        id,
        source,
        ORIGINAL,
        "vocal".to_string(),
        PathBuf::from("vocal.wav"),
        7999,
        1,
        Some(pcm),
        Some(Arc::new(pool)),
        None,
    ));

    assert_eq!(
        wait_idle(&mut session),
        vec![SessionEvent::AnalysisFailed {
            role: ORIGINAL,
            track_name: "vocal".to_string(),
            failure: AnalysisFailure::UnsupportedSampleRate { sample_rate: 7999 },
        }]
    );
    assert!(session.committed_document().tracks()[0].analysis.is_none());

    // 8000 Hz の音源は、読み込みから解析まで通る
    let voice = note_sequence(
        8000,
        1.0,
        &[SynthNote {
            start: 0.1,
            end: 0.9,
            cents: 6900.0,
        }],
    );
    let mut fx = AutoFixture::new();
    fx.gate.release();
    let path = fx.tmp.write("rate.wav", &wav_f32(1, 8000, &voice));
    fx.session.start_load(ORIGINAL, path);
    assert_eq!(
        wait_idle(&mut fx.session),
        vec![SessionEvent::TrackAdded(TrackId(1))]
    );
    assert_eq!(fx.analyses(), vec![true]);
    assert!(!note_values(&analysis_of(&fx.session, 0)).is_empty());
}

#[test]
fn t1_a_failure_of_an_original_vocal_is_reported_with_its_role() {
    let mut fx = AutoFixture::new();
    fx.gate.set_panic(true);
    let path = fx.tmp.write("original.wav", &vocal_wav());
    fx.session.start_load(ORIGINAL, path);

    let events = wait_idle(&mut fx.session);

    assert_eq!(
        events,
        vec![
            SessionEvent::TrackAdded(TrackId(1)),
            SessionEvent::AnalysisFailed {
                role: ORIGINAL,
                track_name: "original".to_string(),
                failure: AnalysisFailure::Internal,
            }
        ]
    );
    assert_eq!(fx.analyses(), vec![false]);
    assert_eq!(fx.session.history_len(), 1);
}

// ---- T2: 開く、復旧、再リンク ----

/// 自動の解析を切ったセッションで、未解析のオリジナルボーカル (`original.wav`) を持つプロジェクトを保存する。
/// `(書き手, 音源の場所, プロジェクトのフォルダ)`。
fn saved_unanalyzed_original() -> (Rig, PathBuf, PathBuf) {
    let mut writer = Rig::new();
    let path = writer.tmp.write("original.wav", &vocal_wav());
    load_and_wait(&mut writer.session, ORIGINAL, &path);
    let dir = writer.dir("u.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    (writer, path, dir)
}

/// 自動の解析を有効にしたセッションで、解析済みのオリジナルボーカル (`original.wav` の名前で `bytes`) を持つプロジェクトを
/// 保存する。 `(書き手, 音源の場所, プロジェクトのフォルダ)`。
fn saved_analyzed(role: TrackRole, bytes: &[u8]) -> (Rig, PathBuf, PathBuf) {
    let gate = GatedEstimator::new(Pyin::new());
    gate.release();
    let mut writer = auto_rig(&gate);
    let path = writer.tmp.write("original.wav", bytes);
    load_and_wait(&mut writer.session, role, &path);
    assert!(
        writer.session.committed_document().tracks()[0]
            .analysis
            .is_some(),
        "解析済みにして保存する"
    );
    let dir = writer.dir("a.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    (writer, path, dir)
}

/// `hash` の再リンクを始め、完了の出来事が出るまで `poll` する。
fn relink_and_wait(session: &mut Session, hash: crate::SourceHash, path: &Path) {
    assert!(session.start_relink(hash, path.to_path_buf()).is_some());
    let completed = SessionEvent::RelinkCompleted {
        hash,
        path: path.to_path_buf(),
    };
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while !events.contains(&completed) {
        events.extend(session.poll());
        assert!(Instant::now() < deadline, "再リンクが終わらない");
        std::thread::yield_now();
    }
}

#[test]
fn t2_opening_a_project_with_an_unanalyzed_original_vocal_starts_the_analysis() {
    let (_writer, _, dir) = saved_unanalyzed_original();
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);

    let events = reader.open(&dir);

    assert_eq!(project_events(&events), vec![opened(&dir)]);
    assert_eq!(
        rows(&reader.session),
        vec![(JobKind::Analyze, "original".to_string())]
    );
    assert!(!reader.session.is_dirty());
    wait_started(&gate);
    assert_eq!(
        release_and_wait_idle(&gate, &mut reader.session),
        Vec::<SessionEvent>::new()
    );
    assert!(!note_values(&analysis_of(&reader.session, 0)).is_empty());
    assert!(reader.session.is_dirty());
}

#[test]
fn t2_recovering_a_session_with_an_unanalyzed_original_vocal_starts_the_analysis() {
    let base = TempDir::new("reference-recovery");
    let mut rig = AutosaveRig::new();
    let path = rig.rig.tmp.write("original.wav", &vocal_wav());
    load_and_wait(&mut rig.rig.session, ORIGINAL, &path);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer::from_rig(rig);
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let gate = GatedEstimator::new(Pyin::new());
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            analysis_estimator: Some(gate.clone()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    let events = app.settle();

    assert_eq!(recovery_events(&events), vec![recovered(None)]);
    assert_eq!(
        rows(app.session()),
        vec![(JobKind::Analyze, "original".to_string())]
    );
    wait_started(&gate);
    release_and_wait_idle(&gate, app.session());
    assert!(!note_values(&analysis_of(app.session(), 0)).is_empty());
}

#[test]
fn t2_relinking_a_missing_original_vocal_starts_the_analysis() {
    let (_writer, path, dir) = saved_unanalyzed_original();
    std::fs::remove_file(&path).unwrap();
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);
    reader.open(&dir);
    let hash = reader.session.document().tracks()[0].source;
    // 参照切れの間は始めない
    assert!(reader.session.missing_source(&hash).is_some());
    assert_eq!(analyze_jobs_started(&reader.session), 0);
    assert!(!reader.session.can_start_analysis(TrackId(1)));
    let again = reader.tmp.write("again.wav", &vocal_wav());

    relink_and_wait(&mut reader.session, hash, &again);

    assert_eq!(
        rows(&reader.session),
        vec![(JobKind::Analyze, "original".to_string())]
    );
    wait_started(&gate);
    release_and_wait_idle(&gate, &mut reader.session);
    assert!(!note_values(&analysis_of(&reader.session, 0)).is_empty());
}

#[test]
fn t2_an_analyzed_original_vocal_starts_nothing_when_opened_or_relinked() {
    let (_writer, path, dir) = saved_analyzed(ORIGINAL, &vocal_wav());
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);
    reader.open(&dir);
    assert_eq!(analyze_jobs_started(&reader.session), 0);
    assert!(!gate.started());
    let analysis = analysis_of(&reader.session, 0);

    std::fs::remove_file(&path).unwrap();
    let mut reader = auto_rig(&gate);
    reader.open(&dir);
    let hash = reader.session.document().tracks()[0].source;
    let again = reader.tmp.write("again.wav", &vocal_wav());
    relink_and_wait(&mut reader.session, hash, &again);

    assert_eq!(analyze_jobs_started(&reader.session), 0);
    assert!(!gate.started());
    assert_eq!(analysis_of(&reader.session, 0), analysis);
}

#[test]
fn t2_undo_and_redo_do_not_start_the_analysis() {
    let mut fx = AutoFixture::new();
    fx.load(ORIGINAL, "original.wav", &vocal_wav());
    fx.release_and_wait();
    assert_eq!(fx.analyses(), vec![true]);

    // 解析を取り消した後と、やり直した後
    assert!(fx.session.undo());
    assert_eq!(fx.analyses(), vec![false]);
    assert!(fx.session.redo());
    assert!(fx.session.undo());
    // トラックの追加を取り消して、やり直した後 (未解析のトラックが戻る)
    assert!(fx.session.undo());
    assert!(fx.session.redo());

    assert_eq!(fx.analyses(), vec![false]);
    assert_eq!(analyze_jobs_started(&fx.session), 1);
    assert!(fx.session.jobs().is_empty());
}

#[test]
fn t2_a_deleted_analysis_file_starts_the_analysis_of_the_original_vocal_again() {
    let (_writer, _, dir) = saved_analyzed(ORIGINAL, &vocal_wav());
    let files: Vec<_> = std::fs::read_dir(dir.join("analysis"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "解析のフレームの値のファイルだけ");
    std::fs::remove_file(&files[0]).unwrap();
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);

    reader.open(&dir);

    assert!(reader.session.document().tracks()[0].analysis.is_none());
    assert_eq!(
        rows(&reader.session),
        vec![(JobKind::Analyze, "original".to_string())]
    );
    wait_started(&gate);
    release_and_wait_idle(&gate, &mut reader.session);
    assert!(!note_values(&analysis_of(&reader.session, 0)).is_empty());
}

// ---- T3: 進み具合とキャンセル ----

#[test]
fn t3_editing_playback_saving_loading_and_export_continue_while_the_row_shows_progress() {
    let tmp = TempDir::new("reference-progress");
    let gate = GatedEstimator::new(Pyin::new());
    let fake = FakeOutput::new(vec![device(&[48000])]);
    let mut session = Session::new(auto_config(&tmp, &gate, &fake));
    session.wait_audio_idle();
    let id = load_track(&mut session, &tmp, ORIGINAL, "original.wav", &vocal_wav());
    assert!(session.analysis_running(id));
    wait_started(&gate);
    let jobs = session.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].kind, JobKind::Analyze);
    assert_eq!(jobs[0].file_name, "original");
    // 段は 1 つで、前処理 (全体の 1 割) が終わって推定器に入ったところ
    assert_eq!(jobs[0].percent, 10);

    // 別の読み込み
    load_track(
        &mut session,
        &tmp,
        TrackRole::Karaoke,
        "karaoke.wav",
        &l1_wav(),
    );
    // 編集
    assert!(session.apply(Command::SetVolume {
        track: id,
        db: -6.0
    }));
    // 再生
    session.wait_audio_idle();
    session.play();
    fake.callback(1024).expect("ストリームを開いている");
    assert!(session.playhead_frames() > 0);
    session.pause();
    // 保存
    let dir = tmp.path().join("p.voxproj");
    assert!(session.save_project(
        dir.clone(),
        crate::ViewSettings::default(),
        tmp.path().to_path_buf(),
        false
    ));
    // 書き出し
    let settings = ExportSettings {
        rate: RateChoice::Fixed(48000),
        format: ExportFormat::Float32,
        channels: ExportChannels::Stereo,
    };
    let prepared = session
        .prepare_export(&settings, None)
        .expect("内容を決められる");
    let dest = tmp.path().join("out.wav");
    assert!(
        session
            .start_export(prepared, dest.clone(), ExistingDest::Overwrite)
            .is_ok()
    );
    let mut events = Vec::new();
    let deadline = Instant::now() + WAIT_LIMIT;
    while !(events.contains(&SessionEvent::ProjectSaved { path: dir.clone() })
        && events.iter().any(
            |event| matches!(event, SessionEvent::ExportCompleted { path, .. } if *path == dest),
        ))
    {
        events.extend(session.poll());
        assert!(
            Instant::now() < deadline,
            "保存と書き出しが終わらない: {events:?}"
        );
        std::thread::yield_now();
    }

    // 解析は止まったまま。 放すと、進み具合は減らずに終わり、行が消える
    assert!(session.analysis_running(id));
    let mut last = session.analysis_percent(id).expect("解析中");
    assert!(last <= 99);
    gate.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while session.analysis_running(id) {
        if let Some(percent) = session.analysis_percent(id) {
            assert!(percent >= last, "進捗が減った: {last} → {percent}");
            last = percent;
        }
        session.poll();
        assert!(Instant::now() < deadline, "解析が終わらない");
        std::thread::yield_now();
    }
    assert!(
        !session
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Analyze)
    );
    assert!(session.committed_document().tracks()[0].analysis.is_some());
}

#[test]
fn t3_cancelling_leaves_everything_and_the_analysis_can_start_again() {
    let mut fx = AutoFixture::new();
    let id = fx.load(ORIGINAL, "original.wav", &vocal_wav());
    assert!(fx.session.analysis_running(id));
    wait_started(&fx.gate);
    let job = fx.session.jobs()[0].id;
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();

    fx.session.cancel_job(job);
    let events = wait_idle(&mut fx.session);

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
    assert!(fx.session.can_start_analysis(id));
    assert!(fx.session.start_analysis(id).is_some());
    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());
    assert_eq!(fx.analyses(), vec![true]);
}

// ---- T4: 結果の反映 ----

#[test]
fn t4_one_undo_removes_only_the_result_and_the_next_removes_the_track() {
    let mut fx = AutoFixture::new();
    fx.load(ORIGINAL, "original.wav", &vocal_wav());
    fx.release_and_wait();

    assert!(fx.session.undo());
    assert_eq!(fx.analyses(), vec![false]);
    assert!(fx.session.undo());
    assert!(fx.session.committed_document().tracks().is_empty());
}

#[test]
fn t4_a_result_that_finishes_during_a_transaction_lands_after_commit_as_its_own_entry() {
    let mut fx = AutoFixture::new();
    let id = fx.load(ORIGINAL, "original.wav", &vocal_wav());
    assert!(fx.session.analysis_running(id));
    wait_started(&fx.gate);
    let history_len = fx.session.history_len();
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction(Command::SetVolume {
        track: id,
        db: -6.0,
    });

    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());

    assert_eq!(fx.analyses(), vec![false]);
    assert!(fx.session.commit_transaction());
    assert_eq!(fx.session.history_len(), history_len + 2);
    assert_eq!(fx.analyses(), vec![true]);
    assert!(fx.session.undo());
    assert_eq!(fx.analyses(), vec![false]);
    assert_eq!(fx.session.committed_document().tracks()[0].volume_db, -6.0);
}

#[test]
fn t4_a_result_for_a_removed_track_is_dropped() {
    let mut fx = AutoFixture::new();
    let id = fx.load(ORIGINAL, "original.wav", &vocal_wav());
    assert!(fx.session.analysis_running(id));
    wait_started(&fx.gate);
    assert!(fx.session.apply(Command::RemoveTrack { track: id }));
    let history_len = fx.session.history_len();

    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());

    assert_eq!(fx.session.history_len(), history_len);
    assert!(fx.session.committed_document().tracks().is_empty());
}

#[test]
fn t4_replacing_the_project_cancels_the_analysis_of_the_original_vocal() {
    let mut fx = AutoFixture::new();
    fx.load(ORIGINAL, "original.wav", &vocal_wav());
    assert_eq!(fx.session.active_analyses_for_test().len(), 1);
    wait_started(&fx.gate);

    assert!(fx.session.new_project());

    assert!(fx.session.active_analyses_for_test().is_empty());
    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());
    assert!(fx.session.committed_document().tracks().is_empty());
    assert_eq!(fx.session.history_len(), 0);
}

#[test]
fn t4_a_result_is_not_applied_to_a_cover_vocal_that_reuses_the_id() {
    let tmp = TempDir::new("reference-reuse");
    let gate = GatedEstimator::new(Pyin::new());
    let mut session_config = config(tmp.cache_dir());
    session_config.analysis_estimator = Some(gate.clone());
    let mut session = Session::new(session_config);
    let id = load_track(&mut session, &tmp, ORIGINAL, "vocal.wav", &vocal_wav());
    assert_eq!(id, TrackId(1));
    let source = session.committed_document().tracks()[0].source;
    assert!(session.start_analysis(id).is_some(), "手で始める");
    wait_started(&gate);

    assert!(session.undo());
    assert_eq!(session.active_analyses_for_test().len(), 1);
    let cover = load_track(
        &mut session,
        &tmp,
        TrackRole::CoverVocal,
        "vocal.wav",
        &vocal_wav(),
    );
    assert_eq!(cover, id, "識別子が同じ");
    assert_eq!(session.committed_document().tracks()[0].source, source);
    assert!(!session.analysis_running(cover));
    assert_eq!(session.analysis_percent(cover), None);
    assert!(session.can_start_analysis(cover));

    let events = release_and_wait_idle(&gate, &mut session);

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert!(session.committed_document().tracks()[0].analysis.is_none());
    assert_eq!(session.history_len(), 1);
}

#[test]
fn t4_a_failure_is_not_reported_for_a_cover_vocal_that_reuses_the_id() {
    let tmp = TempDir::new("reference-reuse-failure");
    let mut session = Session::new(config(tmp.cache_dir()));
    let id = load_track(
        &mut session,
        &tmp,
        TrackRole::CoverVocal,
        "vocal.wav",
        &vocal_wav(),
    );
    let source = session.committed_document().tracks()[0].source;
    // 同じ識別子と音源の、オリジナルボーカルの解析が失敗する
    let job = AnalyzeJob::new(
        id,
        source,
        ORIGINAL,
        "vocal".to_string(),
        PathBuf::from("vocal.wav"),
        48000,
        1,
        None,
        None,
        None,
    );
    session.start_job(job);

    assert_eq!(wait_idle(&mut session), Vec::<SessionEvent>::new());
}

#[test]
fn t4_loading_a_cover_vocal_during_the_analysis_keeps_both_running() {
    let mut fx = AutoFixture::new();
    let original = fx.load(ORIGINAL, "original.wav", &vocal_wav());
    assert!(fx.session.analysis_running(original));
    wait_started(&fx.gate);

    let cover = fx.load(
        TrackRole::CoverVocal,
        "cover.wav",
        &wav_f32(1, 48000, &other_samples()),
    );

    assert!(fx.session.analysis_running(original));
    assert!(fx.session.analysis_running(cover));
    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());
    assert_eq!(fx.analyses(), vec![true, true]);
}

#[test]
fn t4_loading_another_original_vocal_after_undo_cancels_the_previous_analysis() {
    let mut fx = AutoFixture::new();
    fx.load(ORIGINAL, "original.wav", &vocal_wav());
    assert_eq!(fx.session.active_analyses_for_test().len(), 1);
    wait_started(&fx.gate);
    let first = fx.session.active_analyses_for_test();
    assert_eq!(first.len(), 1);
    assert!(fx.session.undo());
    assert_eq!(fx.session.active_analyses_for_test(), first);

    fx.load(ORIGINAL, "other.wav", &wav_f32(1, 48000, &other_samples()));

    let active = fx.session.active_analyses_for_test();
    assert_eq!(active.len(), 1);
    assert_ne!(active, first);
    assert_eq!(fx.release_and_wait(), Vec::<SessionEvent>::new());
    assert_eq!(fx.analyses(), vec![true]);
}

// ---- T7: ほかの機能の対象にしない ----

/// 解析結果の音符を手で直したもの: 1 つ目の高さと開始位置を手で決め、2 つ目を無音にする。
fn hand_edited(analysis: &VocalAnalysis) -> VocalAnalysis {
    let mut index = 0;
    let phrases = analysis
        .phrases
        .iter()
        .map(|phrase| {
            let notes = phrase
                .notes()
                .iter()
                .cloned()
                .map(|mut note| {
                    if index == 0 {
                        note.center.manual = Some(Cents(7600.0));
                        note.timing.manual = Some(OutputSpan {
                            start: TrackFrame(note.timing.base.start.0 + 2400),
                            len: FrameCount(note.timing.base.len.0 - 2400),
                        });
                    } else if index == 1 {
                        note.muted = true;
                    }
                    index += 1;
                    note
                })
                .collect();
            Arc::new(Phrase::new(notes).expect("元音源の範囲は変えない"))
        })
        .collect();
    assert!(index >= 2, "前提: 音符が 2 つ以上");
    VocalAnalysis {
        phrases,
        ..analysis.clone()
    }
}

/// `index` 番目のトラックの解析結果のピッチマークを `samples` から求めて、保持の場所に加える。
fn insert_marks(session: &mut Session, index: usize, samples: &[f32]) {
    let source = session.committed_document().tracks()[index].source;
    let analysis = analysis_of(session, index);
    let frames = session
        .analysis_frames(&analysis.frames)
        .expect("フレームの値を持つ");
    let marks =
        estimate_pitch_marks(samples, 48000, &frames, &NoProgress).expect("キャンセルしない");
    let marks = PitchMarks::new(
        source,
        analysis.frames,
        48000,
        PITCH_MARK_METHOD_VERSION,
        marks,
    )
    .expect("狭義に増える列");
    session.insert_pitch_marks(marks);
}

/// 手で直した解析結果を持つオリジナルボーカル (ソロ) と、カラオケを持つプロジェクトを、解析の前と後で保存したもの。
/// 自動の解析は切る。 `(書き手, 前のフォルダ, 後のフォルダ)`。
fn saved_without_and_with_analysis() -> (Rig, PathBuf, PathBuf) {
    let gate = GatedEstimator::new(Pyin::new());
    gate.release();
    let mut writer = Rig::with(RigOptions {
        devices: Some(vec![device(&[48000])]),
        analysis_estimator: Some(gate),
        ..RigOptions::default()
    });
    let karaoke = writer
        .tmp
        .write("karaoke.wav", &wav_f32(1, 48000, &vec![0.125; 48000]));
    load_and_wait(&mut writer.session, TrackRole::Karaoke, &karaoke);
    let path = writer.tmp.write("original.wav", &vocal_wav());
    load_and_wait(&mut writer.session, ORIGINAL, &path);
    let original = TrackId(2);
    assert!(writer.session.apply(Command::SetMute {
        track: original,
        on: false
    }));
    assert!(writer.session.apply(Command::SetSolo {
        track: original,
        on: true
    }));
    let plain = writer.dir("plain.voxproj");
    assert_eq!(writer.save(&plain), vec![saved(&plain)]);

    assert!(writer.session.start_analysis(original).is_some());
    wait_idle(&mut writer.session);
    let analysis = hand_edited(&analysis_of(&writer.session, 1));
    let edited = writer
        .session
        .committed_document()
        .with_track_analysis(original, Some(analysis))
        .expect("トラックがある");
    writer.session.push_version_for_test(edited);
    // ピッチマークがあると手の値で音を作れるので、役割の確かめだけが音を守る状態にする (ジョブは求めないので直に加える)
    insert_marks(&mut writer.session, 1, &voice_samples());
    let with = writer.dir("with.voxproj");
    assert_eq!(writer.save(&with), vec![saved(&with)]);
    (writer, plain, with)
}

/// 開いて、レンダリングを待ち、先頭から再生した左の出力 (`frames` フレーム)。
fn open_and_play(dir: &Path, frames: usize) -> (Rig, Vec<f32>) {
    let mut rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[48000])]),
        ..RigOptions::default()
    });
    rig.open(dir);
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig.session.render_results_received_for_test()
        < rig.session.render_jobs_started_for_test()
    {
        rig.session.poll();
        assert!(Instant::now() < deadline, "レンダリングが終わらない");
        std::thread::yield_now();
    }
    rig.session.wait_audio_idle();
    rig.session.seek(Seconds(0.0));
    rig.fake.callback(0).expect("ストリームを開いている");
    rig.session.play();
    let mut left = Vec::with_capacity(frames + 512);
    while left.len() < frames {
        left.extend(rig.read(512).0);
    }
    left.truncate(frames);
    rig.session.pause();
    (rig, left)
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

#[test]
fn t7_a_hand_edited_result_of_an_original_vocal_changes_nothing_else() {
    let (_writer, plain, with) = saved_without_and_with_analysis();
    let voice = voice_samples();
    let (without_rig, without_out) = open_and_play(&plain, voice.len());
    let (mut rig, out) = open_and_play(&with, voice.len());
    let original = TrackId(2);
    assert!(analysis_of(&rig.session, 1).phrases[0].notes()[0].has_manual_edit());
    assert!(has_marks(&rig.session, 1), "前提: ピッチマークがある");

    // 再生は元の音とビット単位で同じ
    assert_eq!(bits(&out), bits(&voice));
    assert_eq!(bits(&without_out), bits(&voice));
    // 書き出しの音も同じ (書き出しはオリジナルを除くので、カラオケだけが出る)
    let exported = |rig: &Rig| {
        let audio =
            crate::export_audio_tests::render(crate::export_audio_tests::content_of(&rig.session));
        assert_eq!(audio.tracks.len(), 1, "カラオケだけ");
        bits(&crate::timed_playback_tests::column_audio(
            &audio.tracks[0].segments,
        ))
    };
    assert_eq!(exported(&rig), exported(&without_rig));
    // 補正の数
    assert_eq!(
        pitch_correction_counts(rig.session.committed_document()),
        PitchCorrectionCounts::default()
    );
    // 今ある音符のコマンド
    let note: NoteId = analysis_of(&rig.session, 1).phrases[0].notes()[0].id;
    let before = Arc::clone(rig.session.committed_document());
    assert!(!rig.session.apply(Command::SetNoteCenters {
        track: original,
        centers: vec![(note, Cents(6000.0))],
    }));
    // 分ける相手は、手の開始位置がなく、歌ってみたボーカルなら分けられる 2 つ目の音符
    let second = analysis_of(&rig.session, 1)
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .nth(1)
        .expect("音符が 2 つ以上")
        .clone();
    let at = SourceFrame(33600);
    assert!(second.timing.manual.is_none() && second.timing.quantize.is_none());
    assert!(
        second.src.start < at && at < second.src.end,
        "前提: 分ける時刻が音符の中にある: {:?}",
        second.src
    );
    assert!(!rig.session.apply(Command::SplitNote {
        track: original,
        note: second.id,
        at,
        timings: None,
        quantizes: None,
        settled: Vec::new(),
    }));
    assert!(!rig.session.apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new(),
    }));
    assert!(Arc::ptr_eq(rig.session.committed_document(), &before));
    // 歌い出しの探索
    assert!(rig.session.committed_document().used_karaoke().is_some());
    assert!(!rig.session.can_start_vocal_alignment(original));
    assert_eq!(rig.session.start_vocal_alignment(original), None);
    // 使うテンポとキー
    assert_eq!(
        rig.session.committed_document().tempo(),
        without_rig.session.committed_document().tempo()
    );
    assert_eq!(
        rig.session.committed_document().key(),
        without_rig.session.committed_document().key()
    );
}

/// `session` の `index` 番目のトラックの解析結果に、ピッチマークがあるか。
fn has_marks(session: &Session, index: usize) -> bool {
    let track = &session.committed_document().tracks()[index];
    let analysis = analysis_of(session, index);
    session
        .pitch_marks(&track.source, &analysis.frames)
        .is_some()
}

#[test]
fn t7_no_pitch_marks_are_estimated_for_an_original_vocal() {
    let marks_jobs = |session: &Session| session.started_job_count_for_test(JobKind::PitchMarks);
    // 解析の後
    let (writer, path, dir) = saved_analyzed(ORIGINAL, &vocal_wav());
    assert!(!has_marks(&writer.session, 0));
    assert_eq!(marks_jobs(&writer.session), 0);
    // 開いた後
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);
    reader.open(&dir);
    wait_idle(&mut reader.session);
    assert!(!has_marks(&reader.session, 0));
    assert_eq!(marks_jobs(&reader.session), 0);
    // 再リンクの後
    std::fs::remove_file(&path).unwrap();
    let mut reader = auto_rig(&gate);
    reader.open(&dir);
    let hash = reader.session.document().tracks()[0].source;
    let again = reader.tmp.write("again.wav", &vocal_wav());
    relink_and_wait(&mut reader.session, hash, &again);
    wait_idle(&mut reader.session);
    assert!(!has_marks(&reader.session, 0));
    assert_eq!(marks_jobs(&reader.session), 0);
}

#[test]
fn t7_opening_a_cover_vocal_project_without_pitch_marks_still_estimates_them() {
    let (_writer, _, dir) = saved_analyzed(TrackRole::CoverVocal, &vocal_wav());
    rewrite_json(&dir, "project.json", |project| {
        project["pitch_marks"] = json!([]);
    });
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);

    reader.open(&dir);
    wait_idle(&mut reader.session);

    assert_eq!(
        reader
            .session
            .started_job_count_for_test(JobKind::PitchMarks),
        1
    );
    assert!(has_marks(&reader.session, 0));
}

// ---- T9: 保存して戻す ----

/// 開いた直後の解析結果とフレームの値が `analysis` と `frames` で、解析のジョブが始まらず、「元に戻す」で未解析の版、
/// 「やり直す」で同じ値に戻ることを確かめる。
fn assert_restored(session: &mut Session, analysis: &VocalAnalysis, frames: (u32, [u8; 32])) {
    assert_eq!(analyze_jobs_started(session), 0);
    assert_eq!(analysis_of(session, 0), *analysis);
    assert_eq!(stored_frames(session, 0), frames);
    assert!(session.undo());
    assert_eq!(session.committed_document().tracks()[0].analysis, None);
    assert!(session.redo());
    assert_eq!(analysis_of(session, 0), *analysis);
    assert_eq!(stored_frames(session, 0), frames);
    assert_eq!(analyze_jobs_started(session), 0);
}

#[test]
fn t9_saving_and_opening_restores_the_result_of_an_original_vocal_without_a_new_job() {
    let (writer, _, dir) = saved_analyzed(ORIGINAL, &vocal_wav());
    let analysis = analysis_of(&writer.session, 0);
    let frames = stored_frames(&writer.session, 0);
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);

    reader.open(&dir);

    assert_restored(&mut reader.session, &analysis, frames);
    assert!(!gate.started());
}

#[test]
fn t9_recovery_restores_the_result_of_an_original_vocal_without_a_new_job() {
    let base = TempDir::new("reference-recovery");
    let gate = GatedEstimator::new(Pyin::new());
    gate.release();
    let mut rig = AutosaveRig::start(auto_rig(&gate), ScriptAutosaveFs::new(), 0, "autosave");
    let path = rig.rig.tmp.write("original.wav", &vocal_wav());
    load_and_wait(&mut rig.rig.session, ORIGINAL, &path);
    let analysis = analysis_of(&rig.rig.session, 0);
    let frames = stored_frames(&rig.rig.session, 0);
    rig.tick_at(s(60));
    assert_eq!(rig.count(), 1);
    let mut writer = Writer::from_rig(rig);
    writer.leftover(&base.path().join("autosave"), "1000-42", 1000, None);
    let unused = GatedEstimator::new(Pyin::new());
    let mut app = App::start_with(
        base,
        vec![writer],
        ScriptAutosaveFs::new(),
        RigOptions {
            auto_analyze: true,
            analysis_estimator: Some(unused.clone()),
            ..RigOptions::default()
        },
    );
    let leftover = app.only();

    app.recover(&leftover);
    app.settle();

    assert_restored(app.session(), &analysis, frames);
    assert!(!unused.started());
}

// ---- T11: 手で直した所を残す ----

/// 3 つの離れた音符 (間は 0.6 秒) の歌声。
fn three_phrase_wav() -> Vec<u8> {
    let note = |start, end, cents| SynthNote { start, end, cents };
    wav_f32(
        1,
        48000,
        &note_sequence(
            48000,
            3.0,
            &[
                note(0.2, 0.6, 6900.0),
                note(1.2, 1.6, 7100.0),
                note(2.2, 2.6, 7300.0),
            ],
        ),
    )
}

fn all_ids(analysis: &VocalAnalysis) -> Vec<NoteId> {
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| note.id)
        .collect()
}

/// 真ん中のフレーズの音符 1 つを `edit` で直して保存して開き直し、同じであることを確かめた後、解析し直す。
/// 真ん中のフレーズが残り、前後のフレーズの音符が新しい識別子で重ならずに入る。
/// `edit` には、真ん中のフレーズの最初の音符、前のフレーズの終わり、後ろのフレーズの始まりを渡す。
fn assert_the_edited_phrase_survives(edit: impl Fn(&mut crate::Note, SourceFrame, SourceFrame)) {
    let (mut writer, _, dir) = saved_analyzed(ORIGINAL, &three_phrase_wav());
    let analysis = analysis_of(&writer.session, 0);
    assert_eq!(analysis.phrases.len(), 3, "前提: 3 つのフレーズ");
    let previous_end = analysis.phrases[0].notes().last().unwrap().src.end;
    let next_start = analysis.phrases[2].notes()[0].src.start;
    let mut notes = analysis.phrases[1].notes().to_vec();
    edit(&mut notes[0], previous_end, next_start);
    let kept = Phrase::new(notes).expect("音符の順は変えない");
    let mut edited = analysis.clone();
    edited.phrases[1] = Arc::new(kept.clone());
    let document = writer
        .session
        .committed_document()
        .with_track_analysis(TrackId(1), Some(edited.clone()))
        .expect("トラックがある");
    writer.session.push_version_for_test(document);
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);

    let gate = GatedEstimator::new(Pyin::new());
    gate.release();
    let mut reader = auto_rig(&gate);
    reader.open(&dir);
    wait_idle(&mut reader.session);
    assert_eq!(analysis_of(&reader.session, 0), edited);
    assert_eq!(analyze_jobs_started(&reader.session), 0);

    assert!(reader.session.start_analysis(TrackId(1)).is_some());
    assert_eq!(wait_idle(&mut reader.session), Vec::<SessionEvent>::new());

    let merged = analysis_of(&reader.session, 0);
    assert_eq!(merged.phrases.len(), 3);
    assert_eq!(*merged.phrases[1], kept);
    let old = all_ids(&edited);
    for index in [0, 2] {
        let phrase = &merged.phrases[index];
        assert!(!phrase.notes().is_empty());
        for note in phrase.notes() {
            assert!(!old.contains(&note.id), "新しい識別子: {:?}", note.id);
        }
    }
    let kept_start = kept.notes()[0].src.start;
    let kept_end = kept.notes().last().unwrap().src.end;
    let before = merged.phrases[0].notes().last().unwrap().src;
    let after = merged.phrases[2].notes()[0].src;
    assert_eq!(before.end, previous_end);
    assert!(before.end <= kept_start);
    assert_eq!(after.start, next_start);
    assert!(kept_end <= after.start);
}

#[test]
fn t11_a_hand_set_center_survives_saving_and_reanalysis() {
    assert_the_edited_phrase_survives(|note, _, _| note.center.manual = Some(Cents(7600.0)));
}

#[test]
fn t11_a_muted_note_survives_saving_and_reanalysis() {
    assert_the_edited_phrase_survives(|note, _, _| note.muted = true);
}

#[test]
fn t11_the_notes_touching_both_ends_of_the_kept_phrase_are_kept() {
    // 残すフレーズの範囲を、前の音符の終わりから後ろの音符の始まりまでに広げる (接するだけで重ならない)
    assert_the_edited_phrase_survives(|note, previous_end, next_start| {
        note.src = SourceRange {
            start: previous_end,
            end: next_start,
        };
        note.timing.base = base_timing(note.src);
        note.center.manual = Some(Cents(7600.0));
    });
}
