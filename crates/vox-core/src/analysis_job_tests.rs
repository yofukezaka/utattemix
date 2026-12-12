//! 解析のジョブ (`AnalyzeJob`) とセッションの解析の API のテスト (feature doc f032 の J2〜J6、J9、J13、J14)。
//! 解析は `GatedEstimator` で止めて、止めている間のセッションの状態を読む。 同期は条件変数と `poll` で取り、
//! 時間では待たない。 期待値は literal。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use vox_analysis::{AnalysisProgress, analyze_vocal};
use vox_engine::FakeOutput;
use vox_io::encode_analysis_frames;
use vox_model::ViewSettings;
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use crate::analyze_job::AnalyzeJob;
use crate::project_tests::{Rig, RigOptions, device, missing_project};
use crate::test_estimator::GatedEstimator;
use crate::test_support::{TempDir, WAIT_LIMIT, config, l1_wav, wait_idle};
use crate::{Command, JobId, JobKind, Pyin, Session, SessionEvent, TrackId, TrackRole};

/// 1 秒・48000 Hz の歌声の合成信号 (2 つの音符)。
fn voice_samples() -> Vec<f32> {
    note_sequence(
        48000,
        1.0,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.5,
                end: 0.9,
                cents: 7100.0,
            },
        ],
    )
}

/// 進捗を無視する口。
struct NoProgress;

impl AnalysisProgress for NoProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// `vocal.wav` (歌ってみたボーカル) を読み込んだセッションと、解析を止める推定器。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
struct Fixture {
    session: Session,
    gate: Arc<GatedEstimator>,
    fake: FakeOutput,
    tmp: TempDir,
    track: TrackId,
}

impl Fixture {
    fn new() -> Fixture {
        let tmp = TempDir::new("analysis-job");
        let gate = GatedEstimator::new(Pyin::new());
        let fake = FakeOutput::new(vec![device(&[48000])]);
        let mut session_config = config(tmp.cache_dir());
        session_config.output = Arc::new(fake.clone());
        session_config.analysis_estimator = Some(gate.clone());
        let mut session = Session::new(session_config);
        session.wait_audio_idle();
        let path = tmp.write("vocal.wav", &wav_f32(1, 48000, &voice_samples()));
        session.start_load(TrackRole::CoverVocal, path);
        let events = wait_idle(&mut session);
        assert_eq!(events, vec![SessionEvent::TrackAdded(TrackId(1))]);
        session.wait_audio_idle();
        Fixture {
            session,
            gate,
            fake,
            tmp,
            track: TrackId(1),
        }
    }

    /// 解析を始め、推定器が止まるまで待つ。
    fn start_paused(&mut self) -> JobId {
        let id = self.session.start_analysis(self.track);
        assert!(id.is_some(), "解析を始められる");
        self.wait_started();
        id.unwrap()
    }

    fn wait_started(&self) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !self.gate.started() {
            assert!(Instant::now() < deadline, "推定器に入らない");
            std::thread::yield_now();
        }
    }

    /// 止めた推定器を放し、ジョブが終わるまで待つ。 その間の出来事を返す。
    fn release_and_wait(&mut self) -> Vec<SessionEvent> {
        self.gate.release();
        wait_idle(&mut self.session)
    }

    fn track_analysis_is_some(&self) -> bool {
        self.session.committed_document().tracks()[0]
            .analysis
            .is_some()
    }

    /// プロジェクトを保存して、「未保存の変更なし」にする。
    fn save(&mut self) {
        let dir = self.tmp.path().join("p.voxproj");
        let started = self.session.save_project(
            dir,
            ViewSettings::default(),
            self.tmp.path().to_path_buf(),
            false,
        );
        assert!(started);
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session.is_saving() {
            self.session.poll();
            assert!(Instant::now() < deadline, "保存が終わらない");
            std::thread::yield_now();
        }
        self.session.poll();
        assert!(!self.session.is_dirty());
    }
}

// ---- J2: 行の文と進捗 ----

#[test]
fn j2_row_text_progress_never_decreases_and_stays_below_100_until_done() {
    let mut fx = Fixture::new();
    let id = fx.start_paused();

    let jobs = fx.session.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id, id);
    assert_eq!(jobs[0].kind, JobKind::Analyze);
    assert_eq!(jobs[0].file_name, "vocal");
    assert!(jobs[0].percent <= 99, "止めている間は 99 以下: {jobs:?}");
    assert!(!fx.gate.reports().is_empty(), "進捗の報告が記録される");

    fx.gate.release();
    let mut last = jobs[0].percent;
    let mut seen = vec![last];
    let deadline = Instant::now() + WAIT_LIMIT;
    while fx.session.has_running_jobs() {
        if let Some(job) = fx.session.jobs().first() {
            assert!(
                job.percent >= last,
                "進捗が減った: {seen:?} → {}",
                job.percent
            );
            last = job.percent;
            seen.push(last);
        }
        fx.session.poll();
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    fx.session.poll();
    assert!(fx.session.jobs().is_empty(), "完了した poll の後は行がない");
    assert!(fx.track_analysis_is_some());
}

#[test]
fn j2_percent_is_99_or_less_late_in_the_run_and_exactly_100_once_the_body_finished() {
    let mut fx = Fixture::new();
    // 推定器の推定を終えた後 (進捗が全体の 8 割まで進んだ後) で止める
    fx.gate.set_late(true);
    assert!(fx.session.start_analysis(fx.track).is_some());
    let deadline = Instant::now() + WAIT_LIMIT;
    while !fx.gate.inner_done() {
        assert!(Instant::now() < deadline, "推定器が推定を終えない");
        std::thread::yield_now();
    }
    let jobs = fx.session.jobs();
    assert_eq!(jobs.len(), 1);
    assert!(
        (79..=99).contains(&jobs[0].percent),
        "終わり近くで止めている間は 79 以上 99 以下: {jobs:?}"
    );

    // 本体が終わると、`poll` が結果を受け取る前に、行は 100 になる (行はまだある)
    fx.gate.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let jobs = fx.session.jobs();
        assert_eq!(jobs.len(), 1, "poll するまで行は消えない");
        if jobs[0].percent == 100 {
            break;
        }
        assert!(jobs[0].percent <= 99, "{jobs:?}");
        assert!(Instant::now() < deadline, "進捗が 100 にならない");
        std::thread::yield_now();
    }
    assert!(!fx.track_analysis_is_some(), "poll するまで反映しない");
    wait_idle(&mut fx.session);
    assert!(fx.session.jobs().is_empty());
    assert!(fx.track_analysis_is_some());
}

// ---- J3: キャンセル ----

#[test]
fn j3_cancel_leaves_the_document_and_history_unchanged() {
    let mut fx = Fixture::new();
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();
    let id = fx.start_paused();

    fx.session.cancel_job(id);
    let events = wait_idle(&mut fx.session);

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
    assert!(!fx.track_analysis_is_some());
}

// ---- J4: 解析の最中の操作 ----

#[test]
fn j4_volume_change_play_load_and_save_continue_during_analysis() {
    let mut fx = Fixture::new();
    fx.start_paused();
    let history_len = fx.session.history_len();

    // 音量の変更
    assert!(fx.session.apply(Command::SetVolume {
        track: fx.track,
        db: -6.0
    }));
    assert_eq!(fx.session.history_len(), history_len + 1);

    // 再生
    fx.session.wait_audio_idle();
    fx.session.play();
    fx.fake.callback(1024).expect("ストリームを開いている");
    assert!(fx.session.playhead_frames() > 0);

    // 別の WAV の読み込み
    let other = fx.tmp.write("other.wav", &l1_wav());
    fx.session.start_load(TrackRole::CoverVocal, other);
    let mut events = Vec::new();
    let deadline = Instant::now() + WAIT_LIMIT;
    while !events.contains(&SessionEvent::TrackAdded(TrackId(2))) {
        events.extend(fx.session.poll());
        assert!(Instant::now() < deadline, "読み込みが終わらない");
        std::thread::yield_now();
    }

    // 保存
    let dir = fx.tmp.path().join("q.voxproj");
    assert!(fx.session.save_project(
        dir.clone(),
        ViewSettings::default(),
        fx.tmp.path().to_path_buf(),
        false
    ));
    let mut events = Vec::new();
    while !events.contains(&SessionEvent::ProjectSaved { path: dir.clone() }) {
        events.extend(fx.session.poll());
        assert!(Instant::now() < deadline, "保存が終わらない");
        std::thread::yield_now();
    }

    // 解析は止まったまま続き、放すと音量を変えたまま結果が入る
    assert!(fx.session.analysis_running(fx.track));
    fx.session.pause();
    fx.release_and_wait();
    let track = &fx.session.committed_document().tracks()[0];
    assert_eq!(track.volume_db, -6.0);
    assert!(track.analysis.is_some());
}

// ---- J5: 失敗 ----

#[test]
fn j5_unreadable_pcm_reports_the_failure_with_the_track_name() {
    let mut fx = Fixture::new();
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();
    let source = before.tracks()[0].source;
    let job = AnalyzeJob::new(
        fx.track,
        source,
        "vocal".to_string(),
        PathBuf::from("vocal.wav"),
        48000,
        1,
        None,
        None,
        None,
    );
    fx.session.start_job(job);

    let events = wait_idle(&mut fx.session);

    assert_eq!(
        events,
        vec![SessionEvent::AnalysisFailed {
            track_name: "vocal".to_string()
        }]
    );
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
}

#[test]
fn j5_a_panic_reports_the_failure_and_the_session_keeps_working() {
    let mut fx = Fixture::new();
    let history_len = fx.session.history_len();
    fx.gate.set_panic(true);
    assert!(fx.session.start_analysis(fx.track).is_some());

    let events = wait_idle(&mut fx.session);

    assert_eq!(
        events,
        vec![SessionEvent::AnalysisFailed {
            track_name: "vocal".to_string()
        }]
    );
    assert_eq!(fx.session.history_len(), history_len);
    assert!(!fx.track_analysis_is_some());
    assert!(fx.session.apply(Command::SetVolume {
        track: fx.track,
        db: -3.0
    }));
    assert_eq!(fx.session.history_len(), history_len + 1);
}

// ---- J6: 結果の反映 ----

#[test]
fn j6_result_is_one_history_entry_and_undo_redo_toggle_it() {
    let mut fx = Fixture::new();
    fx.save();
    let history_len = fx.session.history_len();
    fx.start_paused();
    assert!(!fx.session.is_dirty());

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len + 1);
    assert!(fx.session.is_dirty());
    assert!(fx.track_analysis_is_some());
    assert!(fx.session.undo());
    assert!(!fx.track_analysis_is_some());
    assert!(fx.session.redo());
    assert!(fx.track_analysis_is_some());
}

#[test]
fn j6_result_for_a_removed_track_is_dropped_silently() {
    let mut fx = Fixture::new();
    fx.start_paused();
    assert!(fx.session.apply(Command::RemoveTrack { track: fx.track }));
    let history_len = fx.session.history_len();

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len);
    assert!(fx.session.committed_document().tracks().is_empty());
}

#[test]
fn j6_result_for_an_undone_load_is_dropped_silently() {
    let mut fx = Fixture::new();
    fx.start_paused();
    assert!(fx.session.undo());
    assert_eq!(fx.session.history_len(), 0);

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), 0);
    // 履歴は積まれていないので、Redo でトラックが戻り、解析結果はない
    assert!(fx.session.can_redo());
    assert!(fx.session.redo());
    assert!(!fx.track_analysis_is_some());
}

#[test]
fn j6_failure_for_a_removed_track_is_dropped_silently() {
    let mut fx = Fixture::new();
    fx.gate.set_panic(true);
    fx.start_paused();
    assert!(fx.session.apply(Command::RemoveTrack { track: fx.track }));

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
}

#[test]
fn j6_result_during_a_transaction_lands_after_commit_as_its_own_entry() {
    let mut fx = Fixture::new();
    fx.start_paused();
    let history_len = fx.session.history_len();
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction(Command::SetVolume {
        track: fx.track,
        db: -6.0,
    });

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert!(fx.session.in_transaction());
    assert!(!fx.track_analysis_is_some());
    assert!(fx.session.document().tracks()[0].analysis.is_none());
    assert!(fx.session.commit_transaction());
    assert_eq!(fx.session.history_len(), history_len + 2);
    assert!(fx.track_analysis_is_some());
    assert_eq!(fx.session.committed_document().tracks()[0].volume_db, -6.0);
    // 1 回の Undo で解析結果がなく、音量は変えた値のまま
    assert!(fx.session.undo());
    assert!(!fx.track_analysis_is_some());
    assert_eq!(fx.session.committed_document().tracks()[0].volume_db, -6.0);
    // もう 1 回で音量が元に戻る
    assert!(fx.session.undo());
    assert_eq!(fx.session.committed_document().tracks()[0].volume_db, 0.0);
}

// ---- J9: 同じトラックの解析は 1 つだけ ----

#[test]
fn j9_a_second_analysis_of_the_same_track_does_not_start_while_running() {
    let mut fx = Fixture::new();
    assert!(fx.session.can_start_analysis(fx.track));
    assert!(!fx.session.analysis_running(fx.track));
    let id = fx.start_paused();

    assert!(fx.session.analysis_running(fx.track));
    assert!(!fx.session.can_start_analysis(fx.track));
    assert_eq!(fx.session.start_analysis(fx.track), None);
    assert_eq!(fx.session.jobs().len(), 1);

    // キャンセルを要求したジョブは、結果を受け取る前でも数えない
    fx.session.cancel_job(id);
    assert!(!fx.session.analysis_running(fx.track));
    assert!(fx.session.can_start_analysis(fx.track));
    let second = fx.session.start_analysis(fx.track);
    assert!(second.is_some());
    assert_ne!(second, Some(id));

    // 最初のジョブは捨てられ、2 つ目の結果だけが 1 件の履歴になる
    let history_len = fx.session.history_len();
    let events = fx.release_and_wait();
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len + 1);
    assert!(fx.track_analysis_is_some());

    // 終わった後は、動いておらず、もう一度始められる
    assert!(!fx.session.analysis_running(fx.track));
    assert!(fx.session.can_start_analysis(fx.track));
}

#[test]
fn start_analysis_refuses_a_missing_track_a_non_cover_vocal_and_an_unreadable_source() {
    let mut fx = Fixture::new();
    // ドキュメントにないトラック
    assert_eq!(fx.session.start_analysis(TrackId(99)), None);
    assert!(!fx.session.can_start_analysis(TrackId(99)));
    assert!(!fx.session.analysis_running(TrackId(99)));
    // カラオケ
    let karaoke = fx.tmp.write("karaoke.wav", &l1_wav());
    fx.session.start_load(TrackRole::Karaoke, karaoke);
    wait_idle(&mut fx.session);
    assert_eq!(fx.session.committed_document().tracks().len(), 2);
    assert!(!fx.session.can_start_analysis(TrackId(2)));
    assert_eq!(fx.session.start_analysis(TrackId(2)), None);
    assert!(fx.session.jobs().is_empty());

    // 参照切れのソース (a.wav) のトラックは解析しない。 もう 1 つのトラック (歌ってみたボーカル) は始められる
    let mut writer = Rig::new();
    let (a_path, hash) = missing_project(&mut writer);
    std::fs::remove_file(&a_path).unwrap();
    let mut rig = Rig::with(RigOptions::default());
    rig.open(&writer.dir("m.voxproj"));
    assert!(rig.session.missing_source(&hash).is_some());
    assert_eq!(rig.session.committed_document().tracks()[0].source, hash);
    assert!(!rig.session.can_start_analysis(TrackId(1)));
    assert_eq!(rig.session.start_analysis(TrackId(1)), None);
    assert!(rig.session.can_start_analysis(TrackId(2)));
}

#[test]
fn replacing_the_document_cancels_the_running_analysis_and_drops_its_result() {
    let mut fx = Fixture::new();
    fx.start_paused();

    assert!(fx.session.new_project());
    assert!(!fx.session.analysis_running(fx.track));
    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), 0);
    assert!(fx.session.committed_document().tracks().is_empty());
}

// ---- J13: ワーカープール ----

#[test]
fn j13_frames_run_on_pool_threads_and_loads_do_not_wait() {
    let mut fx = Fixture::new();
    fx.start_paused();

    let names = fx.gate.thread_names();
    assert!(!names.is_empty());
    assert!(
        names.iter().all(|name| name.starts_with("analysis-pool-")),
        "{names:?}"
    );

    // 解析が止まったまま、別の読み込みが完了する
    let other = fx.tmp.write("other.wav", &l1_wav());
    fx.session.start_load(TrackRole::CoverVocal, other);
    let mut events = Vec::new();
    let deadline = Instant::now() + WAIT_LIMIT;
    while !events.contains(&SessionEvent::TrackAdded(TrackId(2))) {
        events.extend(fx.session.poll());
        assert!(Instant::now() < deadline, "読み込みが終わらない");
        std::thread::yield_now();
    }
    assert!(fx.session.analysis_running(fx.track));
    fx.release_and_wait();
}

// ---- J14: ハッシュ ----

#[test]
fn j14_hash_matches_blake3_of_the_encoded_frames_and_frames_are_retrievable() {
    let mut fx = Fixture::new();
    fx.start_paused();
    fx.release_and_wait();

    // 同じ信号を、同じ手順 (モノラルの PCM を Pyin で解析) で別に解析した結果のハッシュ
    let expected = analyze_vocal(&voice_samples(), 48000, &Pyin::new(), &NoProgress)
        .expect("キャンセルしない解析は結果を返す");
    let expected_hash: [u8; 32] =
        *blake3::hash(&encode_analysis_frames(&expected.frames)).as_bytes();

    let track = &fx.session.committed_document().tracks()[0];
    let analysis = track.analysis.as_ref().expect("解析結果がある");
    assert_eq!(analysis.frames.0, expected_hash);
    let stored = fx.session.analysis_frames(&analysis.frames);
    assert!(stored.is_some());
    assert_eq!(
        *blake3::hash(&encode_analysis_frames(&stored.unwrap())).as_bytes(),
        expected_hash
    );
}
