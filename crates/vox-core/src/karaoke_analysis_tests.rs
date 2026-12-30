//! カラオケのテンポとキーの判定のジョブ (`KaraokeAnalysisJob`) と反映のテスト (feature doc f134 の J1〜J8、J10〜J13)。
//! 状態の場面は、`GatedKaraokeAnalyzer` で計算を止め、決めた結果を返して確かめる。 音からの判定は、本物の計算を使う。
//! 同期は条件変数と `poll` で取り、時間では待たない。 期待値は literal。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use vox_model::{
    AutoPitchRecord, KeyChoice, SourceHash, TempoOrigin, TempoSection, TempoSections,
    TrackCorrection, TrackKey,
};
use vox_testkit::{AccompanimentSpec, accompaniment, wav_f32, wav_pcm16};

use crate::analyze_job::AnalysisFailure;
use crate::karaoke_analysis_job::{KaraokeAnalysisJob, KaraokeAnalysisRun};
use crate::project_tests::{Rig, RigOptions, device, opened, project_events, saved};
use crate::recovery_tests::downgrade_to_v1;
use crate::test_estimator::GatedKaraokeAnalyzer;
use crate::test_support::{
    TempDir, WAIT_LIMIT, config, example_analysis, key_of, load_and_wait, load_track, wait_idle,
};
use crate::{
    Command, JobKind, KaraokeAnalyzer, KeyAnalysis, KeyCandidate, KeyMode, MusicalKey, Seconds,
    Session, SessionConfig, SessionEvent, TempoAnalysis, TrackId, TrackRole,
};

// ---- 決めた結果 ----

/// BPM `bpm` の区切り 1 つの判定結果。
fn sections_of(bpm: f64) -> TempoSections {
    let sections = TempoSections::new(vec![TempoSection {
        start: None,
        bpm,
        bar_start: Seconds(0.5),
        on_detected_beats: true,
    }]);
    sections.expect("区切りの列を作れる")
}

fn tempo_of(bpm: f64) -> TempoAnalysis {
    TempoAnalysis::Detected(sections_of(bpm))
}

/// 主音 `tonic` の長調、`tonic + 9` の短調、`tonic + 7` の長調の 3 つの候補。
fn candidates(tonic: u8) -> [MusicalKey; 3] {
    [
        key_of(tonic, KeyMode::Major),
        key_of((tonic + 9) % 12, KeyMode::Minor),
        key_of((tonic + 7) % 12, KeyMode::Major),
    ]
}

fn keys_of(tonic: u8) -> KeyAnalysis {
    let [first, second, third] = candidates(tonic);
    let candidate = |key, correlation| KeyCandidate { key, correlation };
    KeyAnalysis::Detected([
        candidate(first, 0.9),
        candidate(second, 0.8),
        candidate(third, 0.7),
    ])
}

/// BPM 100 と C の候補を返す、止めている判定。
fn gate() -> Arc<GatedKaraokeAnalyzer> {
    GatedKaraokeAnalyzer::new(tempo_of(100.0), keys_of(0))
}

// ---- 治具 ----

/// 違う値は違う音源になる、短いカラオケの WAV。
fn karaoke_wav(value: i16) -> Vec<u8> {
    wav_pcm16(1, 48000, &[value; 4800])
}

/// 自動の解析を有効にして、判定を止める計算を差し込んだ、トラックのないセッション。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
struct Fixture {
    session: Session,
    gate: Arc<GatedKaraokeAnalyzer>,
    tmp: TempDir,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::with(|_| {})
    }

    fn with(edit: impl FnOnce(&mut SessionConfig)) -> Fixture {
        let tmp = TempDir::new("karaoke-analysis");
        let gate = gate();
        let mut session_config = config(tmp.cache_dir());
        session_config.auto_analyze = true;
        session_config.karaoke_analyzer = Some(gate.clone());
        edit(&mut session_config);
        let mut session = Session::new(session_config);
        session.wait_audio_idle();
        Fixture { session, gate, tmp }
    }

    /// `bytes` を `name` で書いて読み込み、`TrackAdded` を返すまで `poll` する。 判定は待たない。
    #[track_caller]
    fn load(&mut self, role: TrackRole, name: &str, bytes: &[u8]) -> TrackId {
        load_track(&mut self.session, &self.tmp, role, name, bytes)
    }

    /// `karaoke.wav` を読み込んで、そのカラオケの判定が止まっている状態にする。
    fn with_running() -> Fixture {
        let mut fx = Fixture::new();
        let id = fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
        assert_eq!(id, TrackId(1));
        assert_eq!(rows(&fx.session), vec![karaoke_row("karaoke")]);
        fx.gate.wait_entered(1);
        fx
    }

    /// 判定を放して、ジョブが終わるまで待つ。 その間の出来事を返す。
    fn release_and_wait(&mut self) -> Vec<SessionEvent> {
        self.gate.release();
        wait_idle(&mut self.session)
    }

    fn detected_tempo(&self) -> Option<TempoSections> {
        detected_tempo(&self.session)
    }

    fn detected_keys(&self) -> Option<[MusicalKey; 3]> {
        self.session.committed_document().song_key().detected
    }

    fn analyzed_karaoke(&self) -> Option<TrackId> {
        self.session.committed_document().analyzed_karaoke()
    }

    fn remove(&mut self, id: TrackId) {
        assert!(self.session.apply(Command::RemoveTrack { track: id }));
    }
}

fn detected_tempo(session: &Session) -> Option<TempoSections> {
    session.committed_document().tempo().layers.detected.clone()
}

/// 行の種類と、ジョブを始めた時点のトラックの名前だけ。
fn rows(session: &Session) -> Vec<(JobKind, String)> {
    session
        .jobs()
        .iter()
        .map(|job| (job.kind, job.file_name.clone()))
        .collect()
}

fn karaoke_row(name: &str) -> (JobKind, String) {
    (JobKind::AnalyzeKaraoke, name.to_string())
}

fn started(session: &Session) -> usize {
    session.started_job_count_for_test(JobKind::AnalyzeKaraoke)
}

/// 120 BPM、C・G・Am・F の和音の合成の伴奏 (12000 Hz、`seconds` 秒) の WAV。
fn accompaniment_wav(seconds: f64) -> Vec<u8> {
    let mut spec = AccompanimentSpec::new(12000, seconds, 120.0);
    // 打楽器の成分 (スネアの 330 Hz など) が和音より大きいと E を含むキーに寄るので、和音を大きくする
    spec.chord_gain = 3.0;
    let made = accompaniment(&spec);
    wav_f32(1, 12000, &made.pcm)
}

/// 本物の計算を使う、トラックのないセッション。
fn real_fixture() -> Fixture {
    Fixture::with(|session_config| session_config.karaoke_analyzer = None)
}

// ---- J1: 読み込みでの判定 ----

#[test]
fn j1_loading_a_karaoke_runs_one_real_analysis_and_reflects_it() {
    let mut fx = real_fixture();

    fx.load(TrackRole::Karaoke, "karaoke.wav", &accompaniment_wav(20.0));
    assert_eq!(started(&fx.session), 1);
    let events = wait_idle(&mut fx.session);

    assert_eq!(events, Vec::<SessionEvent>::new());
    let tempo = fx.detected_tempo().expect("テンポを判定できる");
    assert_eq!(tempo.as_slice().len(), 1);
    let bpm = tempo.as_slice()[0].bpm;
    assert!((bpm - 120.0).abs() <= 0.5, "BPM: {bpm}");
    let keys = fx.detected_keys().expect("キーを判定できる");
    assert_eq!(keys[0], key_of(0, KeyMode::Major));
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(1)));
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Detected)
    );
}

#[test]
fn j1_cancelling_the_real_analysis_leaves_the_document_and_history_unchanged() {
    let mut fx = real_fixture();
    fx.load(TrackRole::Karaoke, "karaoke.wav", &accompaniment_wav(60.0));
    let jobs = fx.session.jobs();
    assert_eq!(rows(&fx.session), vec![karaoke_row("karaoke")]);
    // 計算が進み始めるまで待つ (`poll` しないので、結果は反映されない)
    let deadline = Instant::now() + WAIT_LIMIT;
    while fx.session.karaoke_analysis_percent() == Some(0) {
        assert!(Instant::now() < deadline, "判定の計算が進まない");
        std::thread::yield_now();
    }
    let percent = fx.session.karaoke_analysis_percent();
    assert!(
        percent.is_some_and(|percent| (1..=99).contains(&percent)),
        "計算の途中でキャンセルする: {percent:?}"
    );
    let before = Arc::clone(fx.session.committed_document());
    let history_len = fx.session.history_len();

    fx.session.cancel_job(jobs[0].id);
    assert_eq!(fx.session.karaoke_analysis_percent(), None);
    let events = wait_idle(&mut fx.session);

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len);
    assert!(Arc::ptr_eq(fx.session.committed_document(), &before));
    assert_eq!(fx.session.karaoke_analysis_run(), None);
}

#[test]
fn j1_no_analysis_starts_on_load_when_auto_analyze_is_off() {
    let mut fx = Fixture::with(|session_config| session_config.auto_analyze = false);

    fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));

    assert_eq!(started(&fx.session), 0);
    assert!(fx.session.jobs().is_empty());
    // 手では始められる
    assert!(fx.session.start_karaoke_analysis().is_some());
    assert_eq!(rows(&fx.session), vec![karaoke_row("karaoke")]);
}

#[test]
fn j1_only_a_karaoke_load_starts_it_and_a_load_in_a_transaction_starts_it_after_commit() {
    let mut fx = Fixture::new();
    fx.load(TrackRole::CoverVocal, "vocal.wav", &karaoke_wav(1));
    assert_eq!(started(&fx.session), 0);
    wait_idle(&mut fx.session);

    assert!(fx.session.begin_transaction());
    let path = fx.tmp.write("karaoke.wav", &karaoke_wav(100));
    fx.session.start_load(TrackRole::Karaoke, path);
    wait_idle(&mut fx.session);
    assert_eq!(started(&fx.session), 0);
    fx.session.commit_transaction();

    assert_eq!(rows(&fx.session), vec![karaoke_row("karaoke")]);
}

#[test]
fn an_original_karaoke_starts_nothing_and_a_karaoke_loaded_later_is_analyzed() {
    let mut fx = Fixture::new();
    // 歌ってみたボーカルは、カラオケが加わるまで歌い出しの探索を待つ
    fx.load(TrackRole::CoverVocal, "vocal.wav", &karaoke_wav(1));
    wait_idle(&mut fx.session);
    let counts = |session: &Session| {
        [
            JobKind::Analyze,
            JobKind::AnalyzeKaraoke,
            JobKind::AlignVocal,
        ]
        .map(|kind| session.started_job_count_for_test(kind))
    };
    assert_eq!(counts(&fx.session), [1, 0, 0]);

    fx.load(TrackRole::OriginalKaraoke, "original.wav", &karaoke_wav(2));
    wait_idle(&mut fx.session);
    assert_eq!(counts(&fx.session), [1, 0, 0]);
    assert!(fx.session.committed_document().used_karaoke().is_none());
    assert!(!fx.session.can_start_karaoke_analysis());

    fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
    assert_eq!(rows(&fx.session), vec![karaoke_row("karaoke")]);
    // 待っていた歌い出しの探索は、カラオケ音源が加わると始まる
    fx.release_and_wait();
    assert_eq!(counts(&fx.session), [1, 1, 1]);
}

// ---- J2: 進み具合と、判定中の操作 ----

#[test]
fn j2_percent_is_0_before_any_report_matches_the_row_and_stays_below_100() {
    let mut fx = Fixture::with_running();
    assert_eq!(fx.session.karaoke_analysis_percent(), Some(0));
    assert_eq!(fx.session.jobs()[0].percent, 0);

    // テンポの段の半分 (重み 0.85 の半分を切り捨てる)
    fx.gate.report(0.5, 0.0);
    assert_eq!(fx.session.karaoke_analysis_percent(), Some(42));
    assert_eq!(fx.session.jobs()[0].percent, 42);

    // 両方の段が終わる直前まで 99 以下
    fx.gate.report(1.0, 0.999);
    let late = fx.session.karaoke_analysis_percent();
    assert_eq!(late, Some(fx.session.jobs()[0].percent));
    assert!(
        late.is_some_and(|percent| percent > 42 && percent <= 99),
        "終わる直前: {late:?}"
    );

    fx.release_and_wait();
    assert_eq!(fx.session.karaoke_analysis_percent(), None);
    assert!(fx.session.jobs().is_empty());
}

#[test]
fn j2_editing_and_playback_work_during_the_analysis() {
    let mut fx = Fixture::with_running();
    let history_len = fx.session.history_len();

    assert!(fx.session.apply(Command::SetVolume {
        track: TrackId(1),
        db: -6.0
    }));
    assert_eq!(fx.session.history_len(), history_len + 1);
    fx.session.wait_audio_idle();
    fx.session.play();
    assert!(fx.session.is_playing());
    assert_eq!(fx.session.karaoke_analysis_percent(), Some(0));

    fx.session.pause();
    fx.release_and_wait();
    assert_eq!(fx.session.committed_document().tracks()[0].volume_db, -6.0);
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
}

// ---- J3・J4: 使うカラオケ ----

#[test]
fn j3_a_second_karaoke_does_not_start_and_removing_the_first_keeps_the_values() {
    let mut fx = Fixture::with_running();
    fx.release_and_wait();

    fx.load(TrackRole::Karaoke, "second.wav", &karaoke_wav(200));
    assert_eq!(started(&fx.session), 1);
    assert!(fx.session.jobs().is_empty());

    fx.remove(TrackId(1));

    assert_eq!(started(&fx.session), 1);
    assert!(fx.session.jobs().is_empty());
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
    assert_eq!(fx.detected_keys(), Some(candidates(0)));
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(1)));
}

#[test]
fn j4_the_remaining_karaoke_is_analyzed_by_hand_and_a_load_after_removing_all_starts_it() {
    let mut fx = Fixture::with_running();
    fx.release_and_wait();
    fx.load(TrackRole::Karaoke, "second.wav", &karaoke_wav(200));
    fx.remove(TrackId(1));
    fx.gate.set_result(tempo_of(150.0), keys_of(2));

    assert!(fx.session.can_start_karaoke_analysis());
    assert!(fx.session.start_karaoke_analysis().is_some());
    assert_eq!(rows(&fx.session), vec![karaoke_row("second")]);
    wait_idle(&mut fx.session);
    assert_eq!(fx.detected_tempo(), Some(sections_of(150.0)));
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(2)));

    fx.remove(TrackId(2));
    fx.load(TrackRole::Karaoke, "third.wav", &karaoke_wav(300));
    assert_eq!(started(&fx.session), 3);
    wait_idle(&mut fx.session);
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(3)));
}

// ---- J5: 反映と履歴 ----

#[test]
fn j5_the_reflection_is_one_history_entry_and_one_undo_takes_it_all_back() {
    let mut fx = Fixture::with_running();
    let history_len = fx.session.history_len();

    fx.release_and_wait();

    assert_eq!(fx.session.history_len(), history_len + 1);
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
    assert_eq!(fx.detected_keys(), Some(candidates(0)));
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(1)));
    assert!(fx.session.undo());
    assert_eq!(fx.detected_tempo(), None);
    assert_eq!(fx.detected_keys(), None);
    assert_eq!(fx.analyzed_karaoke(), None);
    assert_eq!(fx.session.committed_document().tracks().len(), 1);
}

#[test]
fn j5_the_same_result_again_adds_no_history_and_still_counts_as_a_run() {
    let mut fx = Fixture::with_running();
    fx.release_and_wait();
    let history_len = fx.session.history_len();

    assert!(fx.session.start_karaoke_analysis().is_some());
    wait_idle(&mut fx.session);

    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Detected)
    );
}

#[test]
fn j5_loading_the_same_file_again_after_removing_it_reflects_even_with_the_same_values() {
    let mut fx = Fixture::with_running();
    fx.release_and_wait();
    fx.remove(TrackId(1));
    let history_len = fx.session.history_len();

    let id = fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
    wait_idle(&mut fx.session);

    assert_eq!(id, TrackId(2));
    // 読み込みと反映の 2 つ
    assert_eq!(fx.session.history_len(), history_len + 2);
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(2)));
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
}

// ---- J6: 手の値 ----

#[test]
fn j6_manual_values_set_during_the_analysis_stay_and_reset_brings_the_new_detected_values() {
    let mut fx = Fixture::with_running();
    assert!(fx.session.apply(Command::SetTempoBpm {
        at: Seconds(0.0),
        bpm: 90.0,
        keep_beats: false,
    }));
    assert!(fx.session.apply(Command::SetKey {
        key: Some(key_of(5, KeyMode::Major)),
    }));
    let manual_tempo = fx
        .session
        .committed_document()
        .tempo()
        .layers
        .manual
        .clone();
    assert!(manual_tempo.is_some());

    fx.release_and_wait();

    let effective = |session: &Session| {
        let document = session.committed_document();
        (document.tempo().layers.effective().cloned(), document.key())
    };
    assert_eq!(
        effective(&fx.session),
        (manual_tempo.clone(), Some(key_of(5, KeyMode::Major)))
    );
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
    assert_eq!(fx.detected_keys(), Some(candidates(0)));

    // やり直しの後も、有効な値は変わらない
    fx.gate.set_result(tempo_of(150.0), keys_of(2));
    assert!(fx.session.start_karaoke_analysis().is_some());
    wait_idle(&mut fx.session);
    assert_eq!(
        effective(&fx.session),
        (manual_tempo, Some(key_of(5, KeyMode::Major)))
    );

    assert!(fx.session.apply(Command::ResetTempo));
    assert!(fx.session.apply(Command::ResetKey));
    assert_eq!(
        effective(&fx.session),
        (Some(sections_of(150.0)), Some(key_of(2, KeyMode::Major)))
    );
}

// ---- J7: 判定がトラックを変えない ----

#[test]
fn j7_the_reflection_changes_no_note_correction_record_or_track_key() {
    let mut fx = Fixture::with_running();
    let base = Arc::clone(fx.session.committed_document());
    let source = base.tracks()[0].source;
    let with_vocals = base
        .with_track_added(TrackRole::CoverVocal, source, "own".to_string())
        .with_track_added(TrackRole::CoverVocal, source, "same".to_string());
    let mut own = (*with_vocals.tracks()[1]).clone();
    own.analysis = Some(example_analysis());
    own.key = TrackKey::Own(KeyChoice::Key(key_of(4, KeyMode::Minor)));
    let mut same = (*with_vocals.tracks()[2]).clone();
    same.analysis = Some(example_analysis());
    let record = AutoPitchRecord {
        tracks: [(own.id, Some(key_of(4, KeyMode::Minor))), (same.id, None)]
            .map(|(id, key)| (id, TrackCorrection { key, timing: None }))
            .into_iter()
            .collect(),
        reanalyzed: false,
    };
    let document = with_vocals
        .with_track_replaced(own)
        .and_then(|document| document.with_track_replaced(same))
        .expect("トラックを置き換えられる")
        .with_auto_pitch(Some(record.clone()));
    fx.session.reset_for_test(document);
    let before = Arc::clone(fx.session.committed_document());

    fx.release_and_wait();

    let after = fx.session.committed_document();
    assert_eq!(after.key(), Some(key_of(0, KeyMode::Major)), "判定が入る");
    assert_eq!(after.tracks(), before.tracks());
    assert_eq!(after.auto_pitch(), Some(&record));
}

// ---- J8: 判定できないとき ----

/// 判定できないほうを指定して、最初の判定を最後まで動かす。
fn run_first(tempo: TempoAnalysis, key: KeyAnalysis) -> (Fixture, usize, Vec<SessionEvent>) {
    let mut fx = Fixture::new();
    fx.gate.set_result(tempo, key);
    fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
    assert_eq!(rows(&fx.session), vec![karaoke_row("karaoke")]);
    let history_len = fx.session.history_len();
    let events = fx.release_and_wait();
    (fx, history_len, events)
}

#[test]
fn j8_only_the_detected_part_is_reflected() {
    let (fx, history_len, events) = run_first(tempo_of(100.0), KeyAnalysis::Undetectable);
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len + 1);
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
    assert_eq!(fx.detected_keys(), None);
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Detected)
    );

    let (fx, history_len, events) = run_first(TempoAnalysis::Undetectable, keys_of(0));
    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len + 1);
    assert_eq!(fx.detected_tempo(), None);
    assert_eq!(fx.detected_keys(), Some(candidates(0)));
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Detected)
    );
}

#[test]
fn j8_nothing_detected_without_previous_values_adds_no_history_and_is_undetectable() {
    let (fx, history_len, events) =
        run_first(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(fx.analyzed_karaoke(), None);
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Undetectable)
    );
}

#[test]
fn j8_nothing_detected_erases_the_previous_karaoke_values_and_keeps_manual_ones() {
    let mut fx = Fixture::with_running();
    fx.release_and_wait();
    assert!(fx.session.apply(Command::SetKey {
        key: Some(key_of(5, KeyMode::Major)),
    }));
    fx.remove(TrackId(1));
    fx.gate
        .set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
    let history_len = fx.session.history_len();

    fx.load(TrackRole::Karaoke, "second.wav", &karaoke_wav(200));
    let events = wait_idle(&mut fx.session);

    assert_eq!(events, Vec::<SessionEvent>::new());
    // 読み込みと、判定値を消す反映
    assert_eq!(fx.session.history_len(), history_len + 2);
    assert_eq!(fx.detected_tempo(), None);
    assert_eq!(fx.detected_keys(), None);
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(2)));
    assert_eq!(
        fx.session.committed_document().key(),
        Some(key_of(5, KeyMode::Major))
    );
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Undetectable)
    );
}

// ---- J10・J11: 手で始められる条件 ----

#[test]
fn j10_without_a_karaoke_or_while_running_the_analysis_cannot_start() {
    let mut fx = Fixture::new();
    assert!(!fx.session.can_start_karaoke_analysis());
    assert!(fx.session.start_karaoke_analysis().is_none());
    fx.load(TrackRole::CoverVocal, "vocal.wav", &karaoke_wav(1));
    wait_idle(&mut fx.session);
    assert!(!fx.session.can_start_karaoke_analysis());
    assert!(fx.session.start_karaoke_analysis().is_none());

    fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
    assert_eq!(rows(&fx.session), vec![karaoke_row("karaoke")]);
    assert!(!fx.session.can_start_karaoke_analysis());
    assert!(fx.session.start_karaoke_analysis().is_none());
    assert_eq!(started(&fx.session), 1);

    // キャンセルを要求した判定は、動いているものに数えない
    let id = fx.session.jobs()[0].id;
    fx.session.cancel_job(id);
    assert_eq!(fx.session.karaoke_analysis_percent(), None);
    assert!(fx.session.can_start_karaoke_analysis());
    assert!(fx.session.start_karaoke_analysis().is_some());
    assert_eq!(started(&fx.session), 2);
}

/// カラオケを 1 つ持つプロジェクトを、判定せずに保存した書き手と、フォルダと音源の場所。
fn saved_karaoke_project() -> (Rig, PathBuf, PathBuf) {
    let mut writer = Rig::new();
    let path = writer.tmp.write("karaoke.wav", &karaoke_wav(100));
    load_and_wait(&mut writer.session, TrackRole::Karaoke, &path);
    let dir = writer.dir("k.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    (writer, dir, path)
}

/// 自動の解析を有効にして、判定を止める計算を差し込んだ `Rig`。
fn gated_rig(gate: &Arc<GatedKaraokeAnalyzer>) -> Rig {
    Rig::with(RigOptions {
        devices: Some(vec![device(&[48000])]),
        auto_analyze: true,
        karaoke_analyzer: Some(gate.clone()),
        ..RigOptions::default()
    })
}

fn open_without_starting(dir: &Path, gate: &Arc<GatedKaraokeAnalyzer>) -> Rig {
    let mut reader = gated_rig(gate);
    let events = reader.open(dir);
    assert_eq!(project_events(&events), vec![opened(dir)]);
    assert_eq!(started(&reader.session), 0);
    assert!(reader.session.jobs().is_empty());
    reader
}

#[test]
fn j11_opening_a_project_does_not_start_the_analysis_but_it_can_be_started_by_hand() {
    let (_writer, dir, _) = saved_karaoke_project();
    let gate = gate();
    let mut reader = open_without_starting(&dir, &gate);

    assert!(reader.session.can_start_karaoke_analysis());
    assert!(reader.session.start_karaoke_analysis().is_some());
    gate.release();
    wait_idle(&mut reader.session);
    assert_eq!(detected_tempo(&reader.session), Some(sections_of(100.0)));
}

#[test]
fn j11_opening_an_older_version_of_a_project_does_not_start_the_analysis() {
    let (_writer, dir, _) = saved_karaoke_project();
    downgrade_to_v1(&dir);
    let gate = gate();
    let reader = open_without_starting(&dir, &gate);

    assert!(reader.session.can_start_karaoke_analysis());
}

#[test]
fn j11_a_missing_source_cannot_be_analyzed_and_relinking_does_not_start_it() {
    let (_writer, dir, path) = saved_karaoke_project();
    std::fs::remove_file(&path).unwrap();
    let gate = gate();
    let mut reader = open_without_starting(&dir, &gate);
    let hash = reader.session.document().tracks()[0].source;
    assert!(reader.session.missing_source(&hash).is_some());
    assert!(!reader.session.can_start_karaoke_analysis());
    assert!(reader.session.start_karaoke_analysis().is_none());

    let again = reader.tmp.write("again.wav", &karaoke_wav(100));
    assert!(reader.session.start_relink(hash, again).is_some());
    wait_idle(&mut reader.session);

    assert!(reader.session.missing_source(&hash).is_none());
    assert_eq!(started(&reader.session), 0);
    assert!(reader.session.can_start_karaoke_analysis());
}

// ---- J12: 捨てる場合 ----

#[test]
fn j12_a_result_for_a_removed_karaoke_is_dropped_and_not_counted_as_a_run() {
    let mut fx = Fixture::with_running();
    fx.remove(TrackId(1));
    let history_len = fx.session.history_len();

    fx.release_and_wait();

    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(fx.detected_tempo(), None);
    assert!(fx.session.undo(), "削除を戻す");
    assert_eq!(fx.session.karaoke_analysis_run(), None);
}

#[test]
fn j12_a_result_for_an_undone_load_is_dropped() {
    let mut fx = Fixture::with_running();
    assert!(fx.session.undo());

    fx.release_and_wait();

    assert_eq!(fx.session.history_len(), 0);
    assert!(fx.session.redo(), "読み込みをやり直す");
    assert_eq!(fx.detected_tempo(), None);
    assert_eq!(fx.session.karaoke_analysis_run(), None);
    // やり直しでは判定を始めない
    assert_eq!(started(&fx.session), 1);
}

#[test]
fn j12_replacing_the_document_cancels_the_analysis_and_drops_its_result() {
    let mut fx = Fixture::with_running();

    assert!(fx.session.new_project());
    fx.gate.wait_cancelled(1);
    let events = fx.release_and_wait();

    assert_eq!(events, Vec::<SessionEvent>::new());
    assert_eq!(fx.session.history_len(), 0);
    assert_eq!(fx.detected_tempo(), None);
}

#[test]
fn j12_another_file_with_the_same_track_id_cancels_the_old_job_and_only_its_result_lands() {
    let mut fx = Fixture::with_running();
    assert!(fx.session.undo());
    fx.gate.set_result(tempo_of(150.0), keys_of(2));

    let id = fx.load(TrackRole::Karaoke, "second.wav", &karaoke_wav(200));

    assert_eq!(id, TrackId(1));
    assert_eq!(started(&fx.session), 2);
    fx.gate.wait_cancelled(1);
    fx.gate.wait_entered(2);
    fx.release_and_wait();
    assert_eq!(fx.detected_tempo(), Some(sections_of(150.0)));
    assert_eq!(fx.detected_keys(), Some(candidates(2)));
    // 読み込みと反映
    assert_eq!(fx.session.history_len(), 2);
}

#[test]
fn j12_a_result_for_another_source_with_the_same_track_id_is_dropped_on_completion() {
    // 自動で始めないので、前のジョブはキャンセルされない。 結果を捨てるのは、完了のときの音源の照合だけになる
    let mut fx = Fixture::with(|session_config| session_config.auto_analyze = false);
    fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
    assert!(fx.session.start_karaoke_analysis().is_some());
    fx.gate.wait_entered(1);
    assert!(fx.session.undo());
    let id = fx.load(TrackRole::Karaoke, "second.wav", &karaoke_wav(200));
    assert_eq!(id, TrackId(1));
    let history_len = fx.session.history_len();

    fx.release_and_wait();

    assert_eq!(fx.gate.cancelled(), 0);
    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(fx.detected_tempo(), None);
    assert_eq!(fx.detected_keys(), None);
    assert_eq!(fx.session.karaoke_analysis_run(), None);
    // 前のカラオケの組にも、覚えは付いていない
    assert!(fx.session.undo());
    let id = fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
    assert_eq!(id, TrackId(1));
    assert_eq!(fx.session.karaoke_analysis_run(), None);
}

#[test]
fn j12_a_result_is_dropped_when_undoing_a_removal_changes_the_used_karaoke() {
    let mut fx = Fixture::with_running();
    fx.release_and_wait();
    fx.load(TrackRole::Karaoke, "second.wav", &karaoke_wav(200));
    fx.remove(TrackId(1));
    fx.gate.hold();
    fx.gate.set_result(tempo_of(150.0), keys_of(2));
    assert!(fx.session.start_karaoke_analysis().is_some());
    fx.gate.wait_entered(2);
    assert!(fx.session.undo(), "1 つ目の削除を戻す");
    assert_eq!(fx.session.karaoke_analysis_percent(), None);
    let history_len = fx.session.history_len();

    fx.release_and_wait();

    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
    assert_eq!(fx.analyzed_karaoke(), Some(TrackId(1)));
}

#[test]
fn j12_a_result_during_a_transaction_lands_after_commit_as_its_own_entry() {
    let mut fx = Fixture::with_running();
    let history_len = fx.session.history_len();
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction(Command::SetVolume {
        track: TrackId(1),
        db: -6.0,
    });

    fx.release_and_wait();
    assert_eq!(fx.session.history_len(), history_len);
    assert_eq!(fx.detected_tempo(), None);
    assert!(fx.session.commit_transaction());

    assert_eq!(fx.session.history_len(), history_len + 2);
    assert_eq!(fx.detected_tempo(), Some(sections_of(100.0)));
    assert!(fx.session.undo());
    assert_eq!(fx.detected_tempo(), None);
    assert_eq!(fx.session.committed_document().tracks()[0].volume_db, -6.0);
}

// ---- J13: 失敗 ----

fn failed(failure: AnalysisFailure) -> SessionEvent {
    SessionEvent::KaraokeAnalysisFailed {
        track_name: "karaoke".to_string(),
        failure,
    }
}

/// カラオケを読み込んだ (判定は自動で始めない) セッション。
fn idle_karaoke() -> Fixture {
    let mut fx = Fixture::with(|session_config| session_config.auto_analyze = false);
    fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke_wav(100));
    fx
}

/// 失敗の後、ドキュメントと履歴が変わらず、最後まで動いたことに数えないことを確かめる。
fn assert_unchanged_after_failure(fx: &Fixture, events: &[SessionEvent], failure: AnalysisFailure) {
    assert_eq!(events, [failed(failure)]);
    assert_eq!(fx.session.history_len(), 1);
    assert_eq!(fx.detected_tempo(), None);
    assert_eq!(fx.detected_keys(), None);
    assert_eq!(fx.analyzed_karaoke(), None);
    assert_eq!(fx.session.karaoke_analysis_run(), None);
}

/// ジョブを、与えた材料で直接動かす。 `analyzer` が `None` なら本物の計算。
fn run_job(
    fx: &mut Fixture,
    with_pcm: bool,
    with_pool: bool,
    sample_rate: u32,
    analyzer: Option<Arc<GatedKaraokeAnalyzer>>,
) -> Vec<SessionEvent> {
    let source: SourceHash = fx.session.committed_document().tracks()[0].source;
    let pcm = with_pcm.then(|| fx.session.registry().pcm(&source).expect("PCM がある"));
    let pool = with_pool.then(|| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build();
        Arc::new(pool.expect("プールを作れる"))
    });
    let job = KaraokeAnalysisJob::new(
        TrackId(1),
        source,
        "karaoke".to_string(),
        PathBuf::from("karaoke.wav"),
        sample_rate,
        1,
        pcm,
        pool,
        analyzer.map(|gate| gate as Arc<dyn KaraokeAnalyzer + Send + Sync>),
    );
    fx.session.start_job(job);
    wait_idle(&mut fx.session)
}

#[test]
fn j13_sample_rates_outside_the_range_fail_and_the_ends_of_the_range_do_not() {
    // 読み込みは範囲の外のサンプルレートを受けないので、ジョブに直接渡す
    for sample_rate in [7999, 384_001] {
        let mut fx = idle_karaoke();
        let events = run_job(&mut fx, true, true, sample_rate, None);
        assert_unchanged_after_failure(
            &fx,
            &events,
            AnalysisFailure::UnsupportedSampleRate { sample_rate },
        );
    }
    for sample_rate in [8000, 384_000] {
        let mut fx = idle_karaoke();
        let events = run_job(&mut fx, true, true, sample_rate, None);
        assert_eq!(events, Vec::<SessionEvent>::new(), "{sample_rate} Hz");
        // 短い音なので、判定できない (失敗ではない)
        assert_eq!(
            fx.session.karaoke_analysis_run(),
            Some(KaraokeAnalysisRun::Undetectable),
            "{sample_rate} Hz"
        );
    }
}

#[test]
fn j13_unreadable_pcm_is_reported() {
    let mut fx = idle_karaoke();

    // PCM がなければ、サンプルレートとプールによらず SourceUnreadable
    let events = run_job(&mut fx, false, false, 7999, None);

    assert_unchanged_after_failure(&fx, &events, AnalysisFailure::SourceUnreadable);
}

#[test]
fn j13_a_missing_pool_is_internal() {
    let mut fx = idle_karaoke();

    let events = run_job(&mut fx, true, false, 48000, None);

    assert_unchanged_after_failure(&fx, &events, AnalysisFailure::Internal);
}

#[test]
fn j13_a_panic_in_the_analyzer_is_internal() {
    let mut fx = idle_karaoke();
    fx.gate.set_panic(true);
    assert!(fx.session.start_karaoke_analysis().is_some());

    let events = wait_idle(&mut fx.session);

    assert_unchanged_after_failure(&fx, &events, AnalysisFailure::Internal);
}

#[test]
fn j13_failing_to_spawn_the_job_thread_is_internal() {
    let mut fx = idle_karaoke();
    fx.session.job_host().fail_next_spawn();
    assert!(fx.session.start_karaoke_analysis().is_some());

    let events = wait_idle(&mut fx.session);

    assert_unchanged_after_failure(&fx, &events, AnalysisFailure::Internal);
}

#[test]
fn j13_a_failure_for_a_removed_karaoke_is_dropped_silently() {
    let mut fx = idle_karaoke();
    fx.gate.set_panic(true);
    assert!(fx.session.start_karaoke_analysis().is_some());
    fx.remove(TrackId(1));

    assert_eq!(wait_idle(&mut fx.session), Vec::<SessionEvent>::new());
}

// ---- 最後まで動いたことの覚えの消し方 ----

#[test]
fn a_new_start_forgets_the_run_until_it_finishes() {
    let mut fx = Fixture::with_running();
    fx.release_and_wait();
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Detected)
    );
    fx.gate.hold();

    assert!(fx.session.start_karaoke_analysis().is_some());

    assert_eq!(fx.session.karaoke_analysis_run(), None);
    fx.release_and_wait();
    assert_eq!(
        fx.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Detected)
    );
}

#[test]
fn opening_a_project_forgets_the_run() {
    let gate = gate();
    gate.release();
    let mut rig = gated_rig(&gate);
    let path = rig.tmp.write("karaoke.wav", &karaoke_wav(100));
    load_and_wait(&mut rig.session, TrackRole::Karaoke, &path);
    assert_eq!(
        rig.session.karaoke_analysis_run(),
        Some(KaraokeAnalysisRun::Detected)
    );
    let dir = rig.dir("k.voxproj");
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);

    let events = rig.open(&dir);

    assert_eq!(project_events(&events), vec![opened(&dir)]);
    assert_eq!(rig.session.document().tracks()[0].id, TrackId(1));
    assert_eq!(rig.session.karaoke_analysis_run(), None);
    assert_eq!(
        rig.session.document().tempo().origin,
        TempoOrigin::Track(TrackId(1))
    );
}

// ---- 短い音 (本物の計算) ----

#[test]
fn two_seconds_of_audio_and_thirty_seconds_of_silence_are_undetectable() {
    let silence = wav_pcm16(1, 12000, &vec![0; 30 * 12000]);
    for bytes in [accompaniment_wav(2.0), silence] {
        let mut fx = real_fixture();
        fx.load(TrackRole::Karaoke, "karaoke.wav", &bytes);
        let events = wait_idle(&mut fx.session);

        assert_eq!(events, Vec::<SessionEvent>::new());
        assert_eq!(fx.session.history_len(), 1);
        assert_eq!(
            fx.session.karaoke_analysis_run(),
            Some(KaraokeAnalysisRun::Undetectable)
        );
    }
}
