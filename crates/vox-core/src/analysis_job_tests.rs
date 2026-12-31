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

use crate::analyze_job::{AnalysisFailure, AnalyzeJob};
use crate::project_tests::f030::{G, hash_of, name_of, rig_with_f_and_g};
use crate::project_tests::{
    Rig, RigOptions, device, missing_project, opened, project_events, saved,
};
use crate::recovery_tests::downgrade_to_v1;
use crate::test_estimator::GatedEstimator;
use crate::test_support::{TempDir, WAIT_LIMIT, config, l1_wav, load_track, wait_idle};
use crate::{
    Command, JobId, JobKind, Pyin, Session, SessionConfig, SessionEvent, TrackId, TrackRole,
};

/// 1 秒・48000 Hz の歌声の合成信号 (2 つの音符)。
pub(crate) fn voice_samples() -> Vec<f32> {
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
pub(crate) struct NoProgress;

impl AnalysisProgress for NoProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// `vocal.wav` (歌ってみたボーカル) を読み込んだセッションと、解析を止める推定器。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
pub(crate) struct Fixture {
    pub(crate) session: Session,
    pub(crate) gate: Arc<GatedEstimator>,
    fake: FakeOutput,
    tmp: TempDir,
    pub(crate) track: TrackId,
}

impl Fixture {
    pub(crate) fn new() -> Fixture {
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
    pub(crate) fn release_and_wait(&mut self) -> Vec<SessionEvent> {
        self.gate.release();
        wait_idle(&mut self.session)
    }

    pub(crate) fn track_analysis_is_some(&self) -> bool {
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
        TrackRole::CoverVocal,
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
            role: TrackRole::CoverVocal,
            track_name: "vocal".to_string(),
            failure: AnalysisFailure::SourceUnreadable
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
            role: TrackRole::CoverVocal,
            track_name: "vocal".to_string(),
            failure: AnalysisFailure::Internal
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

/// 失敗するジョブを 1 つ動かし、出来事を返す。 `with_pcm` は、このフィクスチャのトラックのソースの PCM を渡すか。
/// `with_pool` は、ワーカープールを渡すか。 `sample_rate` はジョブに渡すサンプルレート。
fn run_failing_job(
    fx: &mut Fixture,
    with_pcm: bool,
    with_pool: bool,
    sample_rate: u32,
) -> Vec<SessionEvent> {
    let source = fx.session.committed_document().tracks()[0].source;
    let pcm = if with_pcm {
        Some(fx.session.registry().pcm(&source).expect("PCM がある"))
    } else {
        None
    };
    let pool = if with_pool {
        Some(Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(1)
                .build()
                .expect("プールを作れる"),
        ))
    } else {
        None
    };
    let job = AnalyzeJob::new(
        fx.track,
        source,
        TrackRole::CoverVocal,
        "vocal".to_string(),
        PathBuf::from("vocal.wav"),
        sample_rate,
        1,
        pcm,
        pool,
        None,
    );
    fx.session.start_job(job);
    wait_idle(&mut fx.session)
}

#[test]
fn af1_failure_causes_follow_the_check_order() {
    let mut fx = Fixture::new();
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();
    let failed = |failure: AnalysisFailure| {
        vec![SessionEvent::AnalysisFailed {
            role: TrackRole::CoverVocal,
            track_name: "vocal".to_string(),
            failure,
        }]
    };

    // PCM がなければ、プールとサンプルレートによらず SourceUnreadable
    for with_pool in [true, false] {
        for sample_rate in [44100, 7999, 384_001] {
            assert_eq!(
                run_failing_job(&mut fx, false, with_pool, sample_rate),
                failed(AnalysisFailure::SourceUnreadable),
                "PCM なし・プール {with_pool}・{sample_rate} Hz"
            );
        }
    }
    // PCM があり、サンプルレートが範囲の外なら、プールによらず UnsupportedSampleRate
    for with_pool in [true, false] {
        assert_eq!(
            run_failing_job(&mut fx, true, with_pool, 7999),
            failed(AnalysisFailure::UnsupportedSampleRate { sample_rate: 7999 }),
            "PCM あり・プール {with_pool}・7999 Hz"
        );
        assert_eq!(
            run_failing_job(&mut fx, true, with_pool, 384_001),
            failed(AnalysisFailure::UnsupportedSampleRate {
                sample_rate: 384_001
            }),
            "PCM あり・プール {with_pool}・384001 Hz"
        );
    }
    // PCM があり、サンプルレートが範囲の内 (両端を含む) でプールがなければ、Internal
    for sample_rate in [8000, 384_000] {
        assert_eq!(
            run_failing_job(&mut fx, true, false, sample_rate),
            failed(AnalysisFailure::Internal),
            "PCM あり・プールなし・{sample_rate} Hz"
        );
    }

    // どの失敗でも、ドキュメントと履歴は変わらない
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
}

#[test]
fn af1_a_panic_in_the_body_is_internal() {
    let mut fx = Fixture::new();
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();
    fx.gate.set_panic(true);
    assert!(fx.session.start_analysis(fx.track).is_some());

    let events = wait_idle(&mut fx.session);

    assert_eq!(
        events,
        vec![SessionEvent::AnalysisFailed {
            role: TrackRole::CoverVocal,
            track_name: "vocal".to_string(),
            failure: AnalysisFailure::Internal
        }]
    );
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
}

#[test]
fn af1_a_panic_in_the_pitch_mark_stage_is_internal() {
    let mut fx = Fixture::new();
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();
    fx.session
        .set_pitch_mark_stage_hook_for_test(Some(Arc::new(|| {
            panic!("ピッチマークの段の panic (テスト)")
        })));
    assert!(fx.session.start_analysis(fx.track).is_some());
    fx.gate.release();

    let events = wait_idle(&mut fx.session);

    assert_eq!(
        events,
        vec![SessionEvent::AnalysisFailed {
            role: TrackRole::CoverVocal,
            track_name: "vocal".to_string(),
            failure: AnalysisFailure::Internal
        }]
    );
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
    assert!(!fx.track_analysis_is_some());
}

#[test]
fn af2_failing_to_spawn_the_job_thread_is_internal() {
    let mut fx = Fixture::new();
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();
    fx.session.job_host().fail_next_spawn();
    assert!(fx.session.start_analysis(fx.track).is_some());

    let events = wait_idle(&mut fx.session);

    assert_eq!(
        events,
        vec![SessionEvent::AnalysisFailed {
            role: TrackRole::CoverVocal,
            track_name: "vocal".to_string(),
            failure: AnalysisFailure::Internal
        }]
    );
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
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
fn analysis_percent_reads_the_running_job_of_the_track() {
    let mut fx = Fixture::new();
    // ジョブがないときは None
    assert_eq!(fx.session.analysis_percent(fx.track), None);

    // 始めた直後 (推定器で止めている間) は、ステータス表示の行と同じ値
    let id = fx.start_paused();
    let jobs = fx.session.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(fx.session.analysis_percent(fx.track), Some(jobs[0].percent));
    // 別のトラックは None
    assert_eq!(fx.session.analysis_percent(TrackId(99)), None);
    assert_eq!(fx.session.analysis_percent(TrackId(2)), None);

    // キャンセルを要求したジョブは None (`analysis_running` と同じ)
    fx.session.cancel_job(id);
    assert!(!fx.session.analysis_running(fx.track));
    assert_eq!(fx.session.analysis_percent(fx.track), None);
    fx.release_and_wait();
    assert_eq!(fx.session.analysis_percent(fx.track), None);
}

#[test]
fn analysis_percent_is_100_once_the_body_finished_and_none_after_the_result_is_taken() {
    let mut fx = Fixture::new();
    fx.gate.set_late(true);
    assert!(fx.session.start_analysis(fx.track).is_some());
    let deadline = Instant::now() + WAIT_LIMIT;
    while !fx.gate.inner_done() {
        assert!(Instant::now() < deadline, "推定器が推定を終えない");
        std::thread::yield_now();
    }
    // 終わり近くで止めている間は、行と同じ 79 以上 99 以下
    let percent = fx.session.analysis_percent(fx.track);
    assert!(
        percent.is_some_and(|p| (79..=99).contains(&p)),
        "{percent:?}"
    );
    assert_eq!(Some(fx.session.jobs()[0].percent), percent);

    // 本体が終わると、結果を受け取る前に 100 になる
    fx.gate.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while fx.session.analysis_percent(fx.track) != Some(100) {
        assert!(Instant::now() < deadline, "進捗が 100 にならない");
        std::thread::yield_now();
    }
    assert_eq!(fx.session.jobs()[0].percent, 100);

    // 結果を受け取った後は None
    wait_idle(&mut fx.session);
    assert_eq!(fx.session.analysis_percent(fx.track), None);
}

#[test]
fn start_analysis_refuses_a_missing_track_a_role_without_analysis_and_an_unreadable_source() {
    let mut fx = Fixture::new();
    // ドキュメントにないトラック
    assert_eq!(fx.session.start_analysis(TrackId(99)), None);
    assert!(!fx.session.can_start_analysis(TrackId(99)));
    assert!(!fx.session.analysis_running(TrackId(99)));
    // 解析結果を持てない役割 (カラオケ音源、オリジナル音源、オリジナルカラオケ)
    for (index, role) in [
        TrackRole::Karaoke,
        TrackRole::OriginalMix,
        TrackRole::OriginalKaraoke,
    ]
    .into_iter()
    .enumerate()
    {
        let path = fx.tmp.write(&format!("{index}.wav"), &l1_wav());
        fx.session.start_load(role, path);
        wait_idle(&mut fx.session);
        let id = TrackId(2 + index as u64);
        assert_eq!(fx.session.committed_document().tracks().len(), 2 + index);
        assert!(!fx.session.can_start_analysis(id), "{role:?}");
        assert_eq!(fx.session.start_analysis(id), None, "{role:?}");
    }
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

// ---- J1・J7・J8・J9・J17・J18: 自動の解析 ----

/// 1 秒・48000 Hz の、`voice_samples` と違う高さの歌声。
pub(crate) fn other_samples() -> Vec<f32> {
    note_sequence(
        48000,
        1.0,
        &[SynthNote {
            start: 0.2,
            end: 0.8,
            cents: 7300.0,
        }],
    )
}

/// 解析の結果の周波数フレームのハッシュ。 `Session` を通さず、同じ手順 (モノラルの PCM を `Pyin` で解析) で求める。
fn analysis_hash_of(samples: &[f32]) -> [u8; 32] {
    let output = analyze_vocal(samples, 48000, &Pyin::new(), &NoProgress)
        .expect("キャンセルしない解析は結果を返す");
    *blake3::hash(&encode_analysis_frames(&output.frames)).as_bytes()
}

/// 自動の解析を有効にして、解析を止める推定器を差し込んだ設定。
pub(crate) fn auto_config(
    tmp: &TempDir,
    gate: &Arc<GatedEstimator>,
    fake: &FakeOutput,
) -> SessionConfig {
    let mut session_config = config(tmp.cache_dir());
    session_config.output = Arc::new(fake.clone());
    session_config.auto_analyze = true;
    session_config.analysis_estimator = Some(gate.clone());
    session_config
}

/// 自動の解析を有効にして、解析を止める推定器を差し込んだ `Rig`。
pub(crate) fn auto_rig(gate: &Arc<GatedEstimator>) -> Rig {
    Rig::with(RigOptions {
        devices: Some(vec![device(&[48000])]),
        auto_analyze: true,
        analysis_estimator: Some(gate.clone()),
        ..RigOptions::default()
    })
}

/// 行の種類と、ジョブを始めた時点のトラックの名前だけ。
pub(crate) fn rows(session: &Session) -> Vec<(JobKind, String)> {
    session
        .jobs()
        .iter()
        .map(|job| (job.kind, job.file_name.clone()))
        .collect()
}

/// ボーカルの解析の行だけ。 カラオケの読み込みは、テンポとキーの判定のジョブを別に始める。
fn analysis_rows(session: &Session) -> Vec<(JobKind, String)> {
    let mut rows = rows(session);
    rows.retain(|(kind, _)| *kind == JobKind::Analyze);
    rows
}

pub(crate) fn wait_started(gate: &GatedEstimator) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while !gate.started() {
        assert!(Instant::now() < deadline, "推定器に入らない");
        std::thread::yield_now();
    }
}

/// 止めた推定器を放し、ジョブが終わるまで待つ。 その間の出来事を返す。
pub(crate) fn release_and_wait_idle(
    gate: &GatedEstimator,
    session: &mut Session,
) -> Vec<SessionEvent> {
    gate.release();
    wait_idle(session)
}

/// `voice_samples` のモノラルの WAV。
pub(crate) fn vocal_wav() -> Vec<u8> {
    wav_f32(1, 48000, &voice_samples())
}

/// 自動の解析を有効にして、解析を止める推定器を差し込んだ、トラックのないセッション。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
pub(crate) struct AutoFixture {
    pub(crate) session: Session,
    pub(crate) gate: Arc<GatedEstimator>,
    pub(crate) tmp: TempDir,
}

impl AutoFixture {
    pub(crate) fn new() -> AutoFixture {
        let tmp = TempDir::new("analysis-auto");
        let gate = GatedEstimator::new(Pyin::new());
        let fake = FakeOutput::new(vec![device(&[48000])]);
        let mut session = Session::new(auto_config(&tmp, &gate, &fake));
        session.wait_audio_idle();
        AutoFixture { session, gate, tmp }
    }

    /// `vocal.wav` (`voice_samples`) を読み込んで、そのトラックの解析が止まっている状態にする。
    fn with_vocal() -> AutoFixture {
        let mut fx = AutoFixture::new();
        let id = fx.load(TrackRole::CoverVocal, "vocal.wav", &vocal_wav());
        assert_eq!(id, TrackId(1));
        wait_started(&fx.gate);
        fx
    }

    /// `bytes` を `name` で書いて読み込み、`TrackAdded` を返すまで `poll` する。 解析は待たない。
    #[track_caller]
    pub(crate) fn load(&mut self, role: TrackRole, name: &str, bytes: &[u8]) -> TrackId {
        load_track(&mut self.session, &self.tmp, role, name, bytes)
    }

    pub(crate) fn release_and_wait(&mut self) -> Vec<SessionEvent> {
        release_and_wait_idle(&self.gate, &mut self.session)
    }

    /// 最後に commit した版の、トラックごとの「解析結果を持つか」。
    pub(crate) fn analyses(&self) -> Vec<bool> {
        self.session
            .committed_document()
            .tracks()
            .iter()
            .map(|track| track.analysis.is_some())
            .collect()
    }
}

#[test]
fn j1_each_cover_vocal_load_starts_its_own_analysis() {
    let mut fx = AutoFixture::new();
    assert_eq!(
        fx.load(TrackRole::CoverVocal, "vocal.wav", &vocal_wav()),
        TrackId(1)
    );
    assert_eq!(
        fx.load(
            TrackRole::CoverVocal,
            "second.wav",
            &wav_f32(1, 48000, &other_samples())
        ),
        TrackId(2)
    );
    wait_started(&fx.gate);

    assert_eq!(
        rows(&fx.session),
        vec![
            (JobKind::Analyze, "vocal".to_string()),
            (JobKind::Analyze, "second".to_string())
        ]
    );
    assert!(fx.session.analysis_running(TrackId(1)));
    assert!(fx.session.analysis_running(TrackId(2)));
    assert_eq!(fx.analyses(), vec![false, false]);

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.analyses(), vec![true, true]);
    // 読み込み 2 回と解析 2 回
    assert_eq!(fx.session.history_len(), 4);
    assert!(fx.session.jobs().is_empty());
}

#[test]
fn j1_a_karaoke_load_starts_no_analysis() {
    let mut fx = AutoFixture::new();
    assert_eq!(
        fx.load(TrackRole::Karaoke, "karaoke.wav", &l1_wav()),
        TrackId(1)
    );

    assert!(analysis_rows(&fx.session).is_empty());
    assert!(!fx.gate.started());
    assert_eq!(fx.session.history_len(), 1);

    // 歌ってみたボーカルは、同じセッションで 1 つだけ始める (カラオケのトラックは対象にならない)
    assert_eq!(
        fx.load(TrackRole::CoverVocal, "vocal.wav", &vocal_wav()),
        TrackId(2)
    );
    assert_eq!(
        analysis_rows(&fx.session),
        vec![(JobKind::Analyze, "vocal".to_string())]
    );
    assert!(!fx.session.analysis_running(TrackId(1)));
    assert!(fx.session.analysis_running(TrackId(2)));
    fx.release_and_wait();
    assert_eq!(fx.analyses(), vec![false, true]);
}

#[test]
fn j1_load_completed_during_a_transaction_starts_analysis_after_commit() {
    let mut fx = AutoFixture::new();
    assert!(fx.session.begin_transaction());
    let path = fx.tmp.write("vocal.wav", &vocal_wav());
    fx.session.start_load(TrackRole::CoverVocal, path);

    // 読み込みが終わっても、トラックの追加は commit まで保留され、解析も始めない
    let events = wait_idle(&mut fx.session);
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert!(fx.session.committed_document().tracks().is_empty());
    assert!(fx.session.jobs().is_empty());
    assert!(!fx.gate.started());

    // commit の後に、追加が適用されて解析が始まる
    assert!(!fx.session.commit_transaction());
    assert_eq!(fx.session.committed_document().tracks().len(), 1);
    assert_eq!(fx.session.history_len(), 1);
    assert_eq!(
        rows(&fx.session),
        vec![(JobKind::Analyze, "vocal".to_string())]
    );
    wait_started(&fx.gate);

    let events = fx.release_and_wait();

    assert_eq!(events, vec![SessionEvent::TrackAdded(TrackId(1))]);
    assert_eq!(fx.analyses(), vec![true]);
    assert_eq!(fx.session.history_len(), 2);
}

#[test]
fn j7_opening_a_v1_project_analyzes_and_a_v2_project_with_analysis_does_not() {
    // 版 1 のプロジェクト (解析結果を持たない): 開くと解析が始まり、完了で解析結果を持つ
    let mut writer = Rig::new();
    writer.add_file("vocal.wav", &vocal_wav());
    let v1 = writer.dir("v1.voxproj");
    assert_eq!(writer.save(&v1), vec![saved(&v1)]);
    downgrade_to_v1(&v1);
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);

    let events = reader.open(&v1);

    assert_eq!(project_events(&events), vec![opened(&v1)]);
    assert_eq!(
        rows(&reader.session),
        vec![(JobKind::Analyze, "vocal".to_string())]
    );
    assert!(reader.session.document().tracks()[0].analysis.is_none());
    let history_len = reader.session.history_len();
    wait_started(&gate);
    let events = release_and_wait_idle(&gate, &mut reader.session);
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert!(reader.session.document().tracks()[0].analysis.is_some());
    assert_eq!(reader.session.history_len(), history_len + 1);

    // 解析結果を持つ版 2 のプロジェクト: 始まらない
    let (mut writer, _) = rig_with_f_and_g(RigOptions::default());
    let v2 = writer.dir("v2.voxproj");
    assert_eq!(writer.save(&v2), vec![saved(&v2)]);
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);

    let events = reader.open(&v2);
    let events = [events, wait_idle(&mut reader.session)].concat();

    assert_eq!(project_events(&events), vec![opened(&v2)]);
    assert!(reader.session.jobs().is_empty());
    assert!(!gate.started());
    let analysis = reader.session.document().tracks()[0]
        .analysis
        .as_ref()
        .expect("開いた解析結果");
    assert_eq!(analysis.frames, hash_of(G));
}

#[test]
fn j7_a_missing_analysis_file_starts_analysis() {
    let (mut writer, _) = rig_with_f_and_g(RigOptions::default());
    let dir = writer.dir("song.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    // f030 の A9 (a): 現在の版の解析結果のファイルが欠けている
    std::fs::remove_file(dir.join("analysis").join(name_of(G))).unwrap();
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);

    let events = reader.open(&dir);

    assert_eq!(
        project_events(&events),
        vec![opened(&dir), SessionEvent::ProjectOpenedWithoutHistory]
    );
    assert!(reader.session.document().tracks()[0].analysis.is_none());
    assert_eq!(
        rows(&reader.session),
        vec![(JobKind::Analyze, "f030".to_string())]
    );
    wait_started(&gate);
    release_and_wait_idle(&gate, &mut reader.session);
    let analysis = reader.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果を反映する");
    assert!(reader.session.analysis_frames(&analysis.frames).is_some());
}

/// 参照切れのソース (`vocal.wav`) の歌ってみたボーカルを 1 つ持つプロジェクトを開いた状態にする。
/// `(書き手, 欠けたソースのハッシュ, `vocal.wav` と同じ内容のファイルのパス, 開いたセッション)`。
fn open_missing_vocal(gate: &Arc<GatedEstimator>) -> (Rig, vox_model::SourceHash, PathBuf, Rig) {
    let mut writer = Rig::new();
    let (path, _) = writer.add_file("vocal.wav", &vocal_wav());
    let hash = writer.session.document().tracks()[0].source;
    let dir = writer.dir("m.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    std::fs::remove_file(&path).unwrap();
    let mut reader = auto_rig(gate);
    let events = reader.open(&dir);
    assert_eq!(project_events(&events), vec![opened(&dir)]);
    let again = reader.tmp.write("again.wav", &vocal_wav());
    (writer, hash, again, reader)
}

#[test]
fn j8_a_missing_source_waits_for_relink() {
    let gate = GatedEstimator::new(Pyin::new());
    let (_writer, hash, again, mut reader) = open_missing_vocal(&gate);

    // 開いただけでは始まらない
    assert!(reader.session.missing_source(&hash).is_some());
    assert!(reader.session.jobs().is_empty());
    assert!(!gate.started());

    // 再リンクが完了すると始まる
    assert!(reader.session.start_relink(hash, again.clone()).is_some());
    let completed = SessionEvent::RelinkCompleted {
        hash,
        path: again.clone(),
    };
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while !events.contains(&completed) {
        events.extend(reader.session.poll());
        assert!(Instant::now() < deadline, "再リンクが終わらない");
        std::thread::yield_now();
    }
    assert!(reader.session.missing_source(&hash).is_none());
    assert_eq!(
        rows(&reader.session),
        vec![(JobKind::Analyze, "vocal".to_string())]
    );
    wait_started(&gate);
    release_and_wait_idle(&gate, &mut reader.session);
    assert!(reader.session.document().tracks()[0].analysis.is_some());
}

#[test]
fn j8_loading_the_same_file_again_relinks_and_analyzes_the_old_and_the_new_track() {
    let gate = GatedEstimator::new(Pyin::new());
    let (_writer, hash, again, mut reader) = open_missing_vocal(&gate);
    assert!(reader.session.jobs().is_empty());

    reader.session.start_load(TrackRole::CoverVocal, again);
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while !events.contains(&SessionEvent::TrackAdded(TrackId(2))) {
        events.extend(reader.session.poll());
        assert!(Instant::now() < deadline, "読み込みが終わらない");
        std::thread::yield_now();
    }

    // 参照切れが解消され、そのソースを使う解析結果のないトラックと、加えたトラックの両方を解析する
    assert!(reader.session.missing_source(&hash).is_none());
    assert_eq!(
        rows(&reader.session),
        vec![
            (JobKind::Analyze, "vocal".to_string()),
            (JobKind::Analyze, "again".to_string())
        ]
    );
    assert!(reader.session.analysis_running(TrackId(1)));
    assert!(reader.session.analysis_running(TrackId(2)));
    wait_started(&gate);
    release_and_wait_idle(&gate, &mut reader.session);
    assert!(
        reader
            .session
            .document()
            .tracks()
            .iter()
            .all(|track| track.analysis.is_some())
    );
}

#[test]
fn j8_relink_analyzes_only_the_tracks_that_use_the_relinked_source() {
    let mut writer = Rig::new();
    let (path, _) = writer.add_file("vocal.wav", &vocal_wav());
    writer.add_file("second.wav", &wav_f32(1, 48000, &other_samples()));
    let hash = writer.session.document().tracks()[0].source;
    let dir = writer.dir("m.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    std::fs::remove_file(&path).unwrap();
    let gate = GatedEstimator::new(Pyin::new());
    let mut reader = auto_rig(&gate);
    reader.open(&dir);
    // 参照切れでない 2 つ目のトラックの解析は、開いたときに始まる。 キャンセルして、解析結果のないトラックにしておく
    assert_eq!(
        rows(&reader.session),
        vec![(JobKind::Analyze, "second".to_string())]
    );
    let second = reader.session.jobs()[0].id;
    wait_started(&gate);
    reader.session.cancel_job(second);
    gate.release();
    assert_eq!(wait_idle(&mut reader.session), Vec::<SessionEvent>::new());
    assert!(reader.session.jobs().is_empty());
    assert!(reader.session.document().tracks()[1].analysis.is_none());

    // 1 つ目のトラックのソースの再リンクは、1 つ目のトラックだけを始める
    let again = reader.tmp.write("again.wav", &vocal_wav());
    assert!(reader.session.start_relink(hash, again.clone()).is_some());
    let completed = SessionEvent::RelinkCompleted {
        hash,
        path: again.clone(),
    };
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut events = Vec::new();
    while !events.contains(&completed) {
        events.extend(reader.session.poll());
        assert!(Instant::now() < deadline, "再リンクが終わらない");
        std::thread::yield_now();
    }
    wait_idle(&mut reader.session);
    let analyses: Vec<bool> = reader
        .session
        .document()
        .tracks()
        .iter()
        .map(|track| track.analysis.is_some())
        .collect();
    assert_eq!(analyses, vec![true, false]);
}

#[test]
fn j9_the_auto_trigger_does_not_start_a_second_job() {
    let mut fx = AutoFixture::with_vocal();
    let first = fx.session.jobs()[0].id;

    // 同じトラックの解析が動いている間に、自動の解析の時点が来ても始めない
    fx.session.auto_analyze_tracks(|_| true);
    assert_eq!(
        rows(&fx.session),
        vec![(JobKind::Analyze, "vocal".to_string())]
    );
    assert_eq!(fx.session.jobs()[0].id, first);

    // 同じファイルをもう一度読み込んでも、1 つ目のトラックの解析は 1 つのまま。 加えたトラックは別に始める
    assert_eq!(
        fx.load(TrackRole::CoverVocal, "again.wav", &vocal_wav()),
        TrackId(2)
    );
    assert_eq!(
        rows(&fx.session),
        vec![
            (JobKind::Analyze, "vocal".to_string()),
            (JobKind::Analyze, "again".to_string())
        ]
    );
    assert_eq!(fx.session.jobs()[0].id, first);

    let events = fx.release_and_wait();
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.analyses(), vec![true, true]);
    assert_eq!(fx.session.history_len(), 4);

    // 終わった後は、解析結果を持つトラックを始めない
    fx.session.auto_analyze_tracks(|_| true);
    assert!(fx.session.jobs().is_empty());
}

/// 解析が止まっている間に、同じ `TrackId` (1) の歌ってみたボーカルを持つ別のプロジェクト (信号 `samples`) を開き、
/// 開いたプロジェクトのトラックの解析だけが反映されることを確かめる。
fn open_another_project_during_analysis(samples: &[f32]) {
    let mut fx = AutoFixture::with_vocal();
    let old = fx.session.jobs()[0].id;
    let mut writer = Rig::new();
    writer.add_file("vocal.wav", &wav_f32(1, 48000, samples));
    let dir = writer.dir("b.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);

    assert!(fx.session.open_project(dir.clone()).is_some());
    let deadline = Instant::now() + WAIT_LIMIT;
    while fx.session.is_opening() {
        fx.session.poll();
        assert!(Instant::now() < deadline, "開くジョブが終わらない");
        std::thread::yield_now();
    }
    fx.session.poll();

    // 前のジョブはキャンセルされ、開いたプロジェクトのトラックの新しい解析が始まる
    assert!(fx.session.analysis_running(TrackId(1)));
    let new_rows: Vec<JobId> = fx
        .session
        .jobs()
        .iter()
        .filter(|job| job.kind == JobKind::Analyze && job.id != old)
        .map(|job| job.id)
        .collect();
    assert_eq!(new_rows.len(), 1, "新しい Analyze の行が 1 つ");
    assert!(
        fx.session.committed_document().tracks()[0]
            .analysis
            .is_none()
    );
    assert_eq!(fx.session.history_len(), 1);

    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert!(fx.session.jobs().is_empty());
    // 開いたプロジェクトの追加と、その解析の 2 つだけ (前のジョブの結果は反映されない)
    assert_eq!(fx.session.history_len(), 2);
    let analysis = fx.session.committed_document().tracks()[0]
        .analysis
        .clone()
        .expect("解析の結果を反映する");
    assert_eq!(analysis.frames.0, analysis_hash_of(samples));
}

#[test]
fn j17_opening_another_project_cancels_and_restarts_for_the_same_track_id_with_the_same_source() {
    open_another_project_during_analysis(&voice_samples());
}

#[test]
fn j17_opening_another_project_cancels_and_restarts_for_the_same_track_id_with_another_source() {
    // 前提: 2 つの信号の解析結果は違う (違わなければ、前のジョブの結果が反映されても気づけない)
    assert_ne!(
        analysis_hash_of(&voice_samples()),
        analysis_hash_of(&other_samples())
    );
    open_another_project_during_analysis(&other_samples());
}

#[test]
fn j17_new_project_cancels_and_drops_the_result() {
    let mut fx = AutoFixture::with_vocal();

    assert!(fx.session.new_project());
    assert!(!fx.session.analysis_running(TrackId(1)));
    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert!(fx.session.committed_document().tracks().is_empty());
    assert_eq!(fx.session.history_len(), 0);
    assert!(fx.session.jobs().is_empty());
}

#[test]
fn j11_reanalysis_with_a_kept_phrase_saves_and_opens() {
    use std::collections::BTreeSet;

    use vox_analysis::AnalyzedNote;
    use vox_model::{Cents, FrameCount, NoteId, OutputSpan, Phrase, SourceFrame, SourceRange};
    use vox_model::{TrackFrame, VocalAnalysis};

    use crate::project_tests::f030::{F, frames_of};
    use crate::test_support::example_analysis;

    fn analyzed(start: u64, end: u64) -> AnalyzedNote {
        AnalyzedNote {
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Cents(6900.0),
            confidence: 0.75,
            tags: BTreeSet::new(),
        }
    }

    let mut rig = Rig::new();
    let (_, track) = rig.add_file("j11.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    let source = rig.session.document().tracks()[0].source;

    // 版 0: 手で直していない音符 1 (4800..9600) と、手で直した短い音符 K (id 2、14400..15600、中心音高を手で 7000) の
    // 2 つのフレーズ (K の `src` と出力時刻だけ、見本の音符 2 から短くする)
    let template = example_analysis();
    let mut kept_note = template.phrases[1].notes()[0].clone();
    kept_note.src = SourceRange {
        start: SourceFrame(14400),
        end: SourceFrame(15600),
    };
    kept_note.timing.base = OutputSpan {
        start: TrackFrame(14400),
        len: FrameCount(1200),
    };
    kept_note.timing.manual = None;
    assert_eq!(kept_note.center.manual, Some(Cents(7000.0)));
    let kept = Phrase::new(vec![kept_note.clone()]).expect("音符が 1 つ");
    let base = (**rig.session.document()).clone();
    rig.session.insert_analysis_frames(frames_of(F));
    let version0 = base
        .with_track_analysis(
            track,
            Some(VocalAnalysis {
                frames: hash_of(F),
                phrases: vec![template.phrases[0].clone(), Arc::new(kept)],
                next_note_id: NoteId(3),
            }),
        )
        .expect("トラックがある");
    rig.session.reset_for_test(version0);

    // 新しい音符は K の直前 (10000..13400) と直後 (16600..20000)。 K との間は 1000 フレーム (100 ms 未満)、
    // 2 つの間は 3200 フレームで、K がなければ同じフレーズになる
    rig.session.insert_analysis_frames(frames_of(G));
    assert!(rig.session.apply(Command::ApplyAnalysis {
        track,
        source,
        frames: hash_of(G),
        notes: vec![analyzed(10000, 13400), analyzed(16600, 20000)],
    }));
    let before = rig.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("反映した");
    let starts_of = |analysis: &VocalAnalysis| -> Vec<Vec<u64>> {
        analysis
            .phrases
            .iter()
            .map(|phrase| phrase.notes().iter().map(|note| note.src.start.0).collect())
            .collect()
    };
    assert_eq!(
        starts_of(&before),
        [vec![10000], vec![14400], vec![16600]],
        "K は 1 つのフレーズのまま、前後の音符は別のフレーズ"
    );
    assert_eq!(before.phrases[1].notes(), [kept_note.clone()]);
    assert_eq!(before.frames, hash_of(G));

    let dir = rig.dir("j11.voxproj");
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);
    let mut reader = Rig::new();
    let events = reader.open(&dir);

    assert_eq!(project_events(&events), vec![opened(&dir)]);
    assert!(!reader.session.opened_without_history());
    let after = reader.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("開いたトラックに解析結果がある");
    assert_eq!(after, before);
    assert!(reader.session.analysis_frames(&hash_of(G)).is_some());
    let flat: Vec<u64> = after
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter().map(|note| note.src.start.0))
        .collect();
    assert_eq!(flat, [10000, 14400, 16600]);
    assert!(flat.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(after.phrases[1].notes(), [kept_note]);
}

/// `samples` の歌ってみたボーカルを読み込んで解析し (自動)、保存して別のセッションで開く。 開いたトラックの
/// 解析結果が保存前と等しく、解析のジョブが始まらず、解析のフレームを引けることを確かめて、解析結果と、開いた
/// セッションから引いた解析のフレームを返す。
fn round_trip(samples: &[f32]) -> (vox_model::VocalAnalysis, Arc<vox_model::AnalysisFrames>) {
    let mut writer = Rig::with(RigOptions {
        auto_analyze: true,
        ..RigOptions::default()
    });
    writer.add_file("edge.wav", &wav_f32(1, 48000, samples));
    let before = writer.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("読み込みの後に自動で解析する");
    let dir = writer.dir("edge.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);

    let mut reader = Rig::with(RigOptions {
        auto_analyze: true,
        ..RigOptions::default()
    });
    let events = reader.open(&dir);

    assert_eq!(project_events(&events), vec![opened(&dir)]);
    assert!(!reader.session.opened_without_history());
    assert!(reader.session.jobs().is_empty(), "解析し直さない");
    assert_eq!(
        reader.session.document().tracks()[0].analysis,
        Some(before.clone())
    );
    let frames = reader.session.analysis_frames(&before.frames);
    assert!(frames.is_some());
    (before, frames.unwrap())
}

#[test]
fn j18_edge_audio_round_trips_through_save_and_open() {
    // (a) 末尾まで有声で、フレーム数がホップ (240) の倍数でない
    let tail_voiced = vox_testkit::sine(48000, 220.0, 0.5, 48000 + 17);
    assert_ne!(tail_voiced.len() % 240, 0);
    let (analysis, frames) = round_trip(&tail_voiced);
    assert!(!analysis.phrases.is_empty());
    // 開いた後のフレームでも、末尾のフレームまで有声
    assert_eq!(frames.class().last(), Some(&vox_model::FrameClass::Voiced));

    // (b) 全サンプルが 0 (音符が 0 個)
    assert!(round_trip(&vec![0.0; 48000]).0.phrases.is_empty());

    // (c) 頭と末尾の 0.2 秒が 0
    let padded = note_sequence(
        48000,
        1.0,
        &[SynthNote {
            start: 0.2,
            end: 0.8,
            cents: 6900.0,
        }],
    );
    assert!(padded[..9600].iter().all(|sample| *sample == 0.0));
    assert!(padded[48000 - 9600..].iter().all(|sample| *sample == 0.0));
    assert!(!round_trip(&padded).0.phrases.is_empty());
}

// ---- f067 B1: 解析が作る音符の倍率の解析値 ----

#[test]
fn b1_analyzed_notes_have_unit_scale_bases() {
    use std::collections::BTreeSet;

    use vox_analysis::AnalyzedNote;
    use vox_model::{Cents, SourceFrame, SourceRange};

    use crate::project_tests::f030::{G, frames_of};

    // 自動の解析 (歌声の合成信号) が作る音符
    let mut auto = Rig::with(RigOptions {
        auto_analyze: true,
        ..RigOptions::default()
    });
    auto.add_file("b1-auto.wav", &wav_f32(1, 48000, &voice_samples()));
    let analysis = auto.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("読み込みの後に自動で解析する");

    // 解析の結果の反映 (`Command::ApplyAnalysis`) が作る音符
    let mut applied = Rig::new();
    let (_, track) = applied.add_file("b1-apply.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    let source = applied.session.document().tracks()[0].source;
    applied.session.insert_analysis_frames(frames_of(G));
    let note = |start: u64, end: u64| AnalyzedNote {
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Cents(6900.0),
        confidence: 0.75,
        tags: BTreeSet::new(),
    };
    assert!(applied.session.apply(Command::ApplyAnalysis {
        track,
        source,
        frames: hash_of(G),
        notes: vec![note(4800, 9600), note(14400, 19200)],
    }));
    let reflected = applied.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("反映した");

    for (label, analysis) in [("自動の解析", analysis), ("解析の結果の反映", reflected)]
    {
        let notes: Vec<_> = analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().to_vec())
            .collect();
        assert!(notes.len() >= 2, "{label}: 音符が 2 つ以上ある");
        for note in notes {
            assert_eq!(note.modulation_scale.base, 1.0, "{label}");
            assert_eq!(note.modulation_scale.manual, None, "{label}");
            assert_eq!(note.drift_scale.base, 1.0, "{label}");
            assert_eq!(note.drift_scale.manual, None, "{label}");
        }
    }
}
