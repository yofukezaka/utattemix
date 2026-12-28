//! 歌い出しの自動の探索と待ち (f135) のテスト。 判定・解析・探索は、止められる計算で順番を作る。 本物の計算は、
//! 読み込みの順ごとに 1 件ずつ使う。 同期は条件変数と `poll` で取り、時間では待たない。 期待値は literal。

use crate::PitchStrength;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use vox_analysis::{AnalyzedNote, F0Estimator, F0Track, Pyin};
use vox_model::{
    AnalysisFrames, Cents, FrameClass, FrameOffset, SourceFrame, SourceRange, TempoSection,
    TempoSections,
};
use vox_testkit::{
    AccompanimentSpec, HatDivision, SynthNote, accompaniment, note_sequence, wav_f32, wav_pcm16,
};

use crate::test_estimator::{GatedKaraokeAnalyzer, GatedVocalAligner};
use crate::test_support::{TempDir, WAIT_LIMIT, config, key_of, wait_idle};
use crate::vocal_alignment::{KaraokeState, VocalState, may_start};
use crate::{
    AlignmentPeak, AlignmentSearch, AnalysisProgress, Command, JobKind, KaraokeAnalyzer,
    KeyAnalysis, KeyCandidate, KeyMode, ReportOutcome, Seconds, Session, SessionConfig,
    SessionEvent, ShiftRange, TempoAnalysis, TrackId, TrackRole, VocalAligner,
};

// ---- 決めた結果 ----

fn found(best: f64) -> AlignmentSearch {
    AlignmentSearch::Found {
        best: AlignmentPeak {
            shift: Seconds(best),
            fit: 10.0,
        },
        others: Vec::new(),
    }
}

fn detected_tempo() -> TempoAnalysis {
    let sections = TempoSections::new(vec![TempoSection {
        start: None,
        bpm: 100.0,
        bar_start: Seconds(0.5),
        on_detected_beats: true,
    }]);
    TempoAnalysis::Detected(sections.expect("区切りの列を作れる"))
}

fn detected_keys() -> KeyAnalysis {
    let candidate = |tonic| KeyCandidate {
        key: key_of(tonic, KeyMode::Major),
        correlation: 0.9,
    };
    KeyAnalysis::Detected([candidate(0), candidate(7), candidate(5)])
}

// ---- 治具 ----

/// 音源の大きさ (最初のサンプル) ごとに、止める・失敗させる F0 推定器。 止まっている間も、キャンセルには応える
/// (`ignore_cancel` した大きさを除く)。 ほかは `Pyin` に任せる。
///
/// 解析は判定や探索と同じワーカープールで動く。 プールで待っているジョブは、別のジョブの並列の計算がスレッドを借りて
/// 始めることがあり、止まるジョブを借りると借りた側も進めなくなる。 そのため、治具は止めるジョブが中に入るのを待ってから
/// 次のジョブを始める。
#[derive(Default)]
pub(crate) struct LevelEstimator {
    gate: Mutex<LevelGate>,
    changed: Condvar,
}

#[derive(Default)]
struct LevelGate {
    held: HashSet<i16>,
    failing: HashSet<i16>,
    ignoring_cancel: HashSet<i16>,
    entered: HashMap<i16, usize>,
}

impl LevelEstimator {
    pub(crate) fn hold(&self, level: i16) {
        self.gate.lock().unwrap().held.insert(level);
    }

    pub(crate) fn release(&self, level: i16) {
        self.gate.lock().unwrap().held.remove(&level);
        self.changed.notify_all();
    }

    /// 大きさ `level` の音源は、止まっている間、キャンセルされても `release` まで返らない。
    pub(crate) fn ignore_cancel(&self, level: i16) {
        self.gate.lock().unwrap().ignoring_cancel.insert(level);
    }

    pub(crate) fn fail(&self, level: i16) {
        self.gate.lock().unwrap().failing.insert(level);
    }

    fn succeed(&self, level: i16) {
        self.gate.lock().unwrap().failing.remove(&level);
    }

    /// 大きさ `level` の音源の推定に入った回数。
    pub(crate) fn entered(&self, level: i16) -> usize {
        let gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        gate.entered.get(&level).copied().unwrap_or(0)
    }
}

impl F0Estimator for LevelEstimator {
    fn estimate(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track> {
        let level = (pcm[0] * 32768.0).round() as i16;
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        *gate.entered.entry(level).or_default() += 1;
        while gate.held.contains(&level) {
            if progress.is_cancelled() && !gate.ignoring_cancel.contains(&level) {
                return None;
            }
            assert!(Instant::now() < deadline, "止めた解析が放されない");
            gate = self
                .changed
                .wait_timeout(gate, Duration::from_millis(5))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let failing = gate.failing.contains(&level);
        drop(gate);
        assert!(!failing, "解析の失敗 (テスト)");
        Pyin::new().estimate(pcm, sample_rate, progress)
    }
}

/// `gate` が結果を返すところで、`fails` が真なら panic させる判定 (止まっている判定を、後から失敗させる)。
struct FailingJudge {
    gate: Arc<GatedKaraokeAnalyzer>,
    fails: Arc<AtomicBool>,
}

impl KaraokeAnalyzer for FailingJudge {
    fn analyze(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        tempo_progress: &dyn AnalysisProgress,
        key_progress: &dyn AnalysisProgress,
    ) -> Option<(TempoAnalysis, KeyAnalysis)> {
        let output = self
            .gate
            .analyze(pcm, sample_rate, tempo_progress, key_progress);
        assert!(!self.fails.load(Ordering::SeqCst), "判定の失敗 (テスト)");
        output
    }
}

/// 音符が 7 個のボーカルの探索だけ panic し、ほかは中の計算に任せる。
struct FailForSevenNotes(Arc<dyn VocalAligner + Send + Sync>);

impl VocalAligner for FailForSevenNotes {
    fn align(
        &self,
        karaoke_pcm: &[f32],
        sample_rate: u32,
        note_starts: &[Seconds],
        voiced_starts: &[Seconds],
        range: ShiftRange,
        progress: &dyn AnalysisProgress,
    ) -> Option<AlignmentSearch> {
        assert_ne!(note_starts.len(), 7, "探索の失敗 (テスト)");
        self.0.align(
            karaoke_pcm,
            sample_rate,
            note_starts,
            voiced_starts,
            range,
            progress,
        )
    }
}

/// 自動の解析を有効にし、判定と探索を止め、解析は音源ごとに止められるセッション。 探索の結果は 0.12 秒後ろ。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
pub(crate) struct Flow {
    pub(crate) session: Session,
    judge: Arc<GatedKaraokeAnalyzer>,
    judge_fails: Arc<AtomicBool>,
    aligner: Arc<GatedVocalAligner>,
    pub(crate) estimator: Arc<LevelEstimator>,
    pub(crate) events: Vec<SessionEvent>,
    pub(crate) tmp: TempDir,
}

impl Flow {
    pub(crate) fn new() -> Flow {
        Flow::with(|_| {})
    }

    pub(crate) fn with(edit: impl FnOnce(&mut SessionConfig)) -> Flow {
        Flow::in_dir(TempDir::new("vocal-alignment-flow"), edit)
    }

    fn in_dir(tmp: TempDir, edit: impl FnOnce(&mut SessionConfig)) -> Flow {
        let judge = GatedKaraokeAnalyzer::new(detected_tempo(), detected_keys());
        let judge_fails = Arc::new(AtomicBool::new(false));
        let aligner = GatedVocalAligner::new(found(0.12));
        let estimator = Arc::new(LevelEstimator::default());
        let mut session_config = config(tmp.path().join("cache"));
        session_config.auto_analyze = true;
        session_config.karaoke_analyzer = Some(Arc::new(FailingJudge {
            gate: judge.clone(),
            fails: judge_fails.clone(),
        }));
        session_config.vocal_aligner = Some(aligner.clone());
        session_config.analysis_estimator = Some(estimator.clone());
        edit(&mut session_config);
        let mut session = Session::new(session_config);
        session.wait_audio_idle();
        Flow {
            session,
            judge,
            judge_fails,
            aligner,
            estimator,
            events: Vec::new(),
            tmp,
        }
    }

    pub(crate) fn poll(&mut self) {
        let events = self.session.poll();
        self.events.extend(events);
    }

    /// `done` が真になるまで `poll` する。
    pub(crate) fn wait_until(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        self.poll();
        while !done(&self.session) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::yield_now();
            self.poll();
        }
    }

    /// 種類 `kind` のジョブがなくなるまで `poll` する。
    pub(crate) fn wait_gone(&mut self, kind: JobKind) {
        self.wait_until(&format!("{kind:?} が終わらない"), |session| {
            session.jobs().iter().all(|job| job.kind != kind)
        });
    }

    /// `bytes` を `name` で書いて読み込み、読み込みのジョブが終わるまで待つ。 返すのは、加わったトラック
    /// (トランザクションの最中なら `None`)。
    pub(crate) fn load(&mut self, role: TrackRole, name: &str, bytes: &[u8]) -> Option<TrackId> {
        let path = self.tmp.write(name, bytes);
        self.load_path(role, &path)
    }

    fn load_path(&mut self, role: TrackRole, path: &Path) -> Option<TrackId> {
        let before = self.events.len();
        self.session.start_load(role, path.to_path_buf());
        self.wait_gone(JobKind::Load);
        self.events[before..].iter().find_map(|event| match event {
            SessionEvent::TrackAdded(id) => Some(*id),
            _ => None,
        })
    }

    /// 48000 Hz のカラオケ (0.1 秒)。 `level` が違えば、音源が違う。
    pub(crate) fn karaoke(&mut self, level: i16) -> TrackId {
        let name = format!("karaoke{level}.wav");
        let id = self
            .load(
                TrackRole::Karaoke,
                &name,
                &wav_pcm16(1, 48000, &[level; 4800]),
            )
            .expect("加わる");
        self.sync_judge();
        id
    }

    /// 始めた判定が、すべて中に入るのを待つ。
    pub(crate) fn sync_judge(&self) {
        let started = self
            .session
            .started_job_count_for_test(JobKind::AnalyzeKaraoke);
        self.judge.wait_entered(started);
    }

    /// ユーザーの判定し直しを始める。
    fn start_judgement(&mut self) {
        assert!(self.session.start_karaoke_analysis().is_some());
        self.sync_judge();
    }

    /// 48000 Hz の 0.5 秒のボーカル。 解析を待たない。
    pub(crate) fn vocal(&mut self, level: i16) -> TrackId {
        let name = format!("v{level}.wav");
        self.load(
            TrackRole::CoverVocal,
            &name,
            &wav_pcm16(1, 48000, &[level; 24000]),
        )
        .expect("加わる")
    }

    /// ボーカルを読み込んで、解析が済むまで待つ。
    fn analyzed_vocal(&mut self, level: i16) -> TrackId {
        let id = self.vocal(level);
        self.wait_analyzed(id);
        id
    }

    /// 解析を止めたボーカルを読み込む。
    pub(crate) fn held_vocal(&mut self, level: i16) -> TrackId {
        self.estimator.hold(level);
        let before = self.estimator.entered(level);
        let id = self.vocal(level);
        self.sync_analysis(level, before + 1);
        id
    }

    /// 大きさ `level` の音源の解析が、`count` 回目に入るのを待つ。
    pub(crate) fn sync_analysis(&mut self, level: i16, count: usize) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.estimator.entered(level) < count {
            assert!(Instant::now() < deadline, "解析に入らない");
            std::thread::yield_now();
        }
    }

    /// 解析済みのボーカルの解析し直しを始めて、止める。
    fn reanalyze_held(&mut self, level: i16, id: TrackId) {
        self.estimator.hold(level);
        let before = self.estimator.entered(level);
        assert!(self.session.start_analysis(id).is_some());
        self.sync_analysis(level, before + 1);
    }

    pub(crate) fn wait_analyzed(&mut self, id: TrackId) {
        self.wait_until("解析が終わらない", |session| {
            !session.analysis_running(id)
        });
    }

    /// 解析を止めたボーカルの解析を放して、済むまで待つ。
    pub(crate) fn release_analysis(&mut self, level: i16, id: TrackId) {
        self.estimator.release(level);
        self.wait_analyzed(id);
    }

    /// 止めた判定を放して、ジョブが終わるまで待つ。 次の判定は、また止める。
    pub(crate) fn finish_judgement(&mut self) {
        self.judge.release();
        self.wait_gone(JobKind::AnalyzeKaraoke);
        self.judge.hold();
    }

    fn job_id(&self, kind: JobKind) -> crate::JobId {
        let found = self.session.jobs().into_iter().find(|job| job.kind == kind);
        found.expect("ジョブが動いている").id
    }

    fn cancel(&mut self, kind: JobKind) {
        let id = self.job_id(kind);
        self.session.cancel_job(id);
    }

    /// 探索を放して、すべてのジョブが終わるまで待つ。
    pub(crate) fn finish_searches(&mut self) {
        self.aligner.release();
        let events = wait_idle(&mut self.session);
        self.events.extend(events);
    }

    /// これまでに始めた探索の数。
    pub(crate) fn searches(&self) -> usize {
        self.session.started_job_count_for_test(JobKind::AlignVocal)
    }

    pub(crate) fn waiting(&self, id: TrackId) -> bool {
        self.session.vocal_alignment_waiting(id)
    }

    fn apply(&mut self, cmd: Command) {
        assert!(self.session.apply(cmd.clone()), "適用できる: {cmd:?}");
    }

    pub(crate) fn remove(&mut self, id: TrackId) {
        self.apply(Command::RemoveTrack { track: id });
    }

    fn set_offset(&mut self, id: TrackId, samples: i64) {
        self.apply(Command::SetOffset {
            track: id,
            samples: FrameOffset(samples),
        });
    }

    fn offset(&self, id: TrackId) -> i64 {
        let document = self.session.committed_document();
        let found = document.tracks().iter().find(|track| track.id == id);
        found.expect("トラックがある").offset.0
    }

    fn reports(&self) -> Vec<(TrackId, ReportOutcome)> {
        self.session
            .alignment_reports()
            .iter()
            .map(|report| (report.track, report.outcome))
            .collect()
    }

    pub(crate) fn judged(&self) -> bool {
        let document = self.session.committed_document();
        document
            .used_karaoke()
            .is_some_and(|track| document.analyzed_karaoke() == Some(track.id))
    }

    /// 解析済みのボーカルに、`count` 個の音符の解析結果を入れる (自動の解析の結果を置き換える)。
    fn give_notes(&mut self, id: TrackId, count: u64) {
        let source = self
            .session
            .committed_document()
            .tracks()
            .iter()
            .find(|track| track.id == id)
            .expect("トラックがある")
            .source;
        let frames = AnalysisFrames::new(
            48000,
            480,
            1,
            vec![Some(Cents(6000.0)); 50],
            vec![None; 50],
            vec![1.0; 50],
            vec![-20.0; 50],
            vec![FrameClass::Voiced; 50],
        )
        .expect("フレームの値を作れる");
        let frames = self.session.insert_analysis_frames(frames);
        let notes = (0..count)
            .map(|index| AnalyzedNote {
                src: SourceRange {
                    start: SourceFrame(index * 3000),
                    end: SourceFrame(index * 3000 + 2000),
                },
                center: Cents(6000.0),
                confidence: 1.0,
                tags: BTreeSet::new(),
            })
            .collect();
        self.apply(Command::ApplyAnalysis {
            track: id,
            source,
            frames,
            notes,
        });
    }

    /// 編集を `name.voxproj` に保存する。
    fn save(&mut self) -> std::path::PathBuf {
        let dir = self.tmp.path().join("song.voxproj");
        let base = self.tmp.path().to_path_buf();
        assert!(self.session.save_project(
            dir.clone(),
            crate::ViewSettings::default(),
            base,
            false
        ));
        self.wait_until("保存が終わらない", |session| !session.is_saving());
        dir
    }

    /// 保存して、別のキャッシュの新しいセッションで開き直す。 開く前に `edit` でフォルダを変えられる。 開いた後の
    /// 自動の解析が済むまで待つ。
    fn reopened(mut self, edit: impl FnOnce(&Path)) -> Flow {
        let dir = self.save();
        let Flow { session, tmp, .. } = self;
        drop(session);
        edit(tmp.path());
        let _ = std::fs::remove_dir_all(tmp.path().join("cache"));
        let mut fx = Flow::in_dir(tmp, |_| {});
        assert!(fx.session.open_project(dir).is_some());
        fx.wait_until("開けない", |session| !session.is_opening());
        fx.wait_gone(JobKind::Analyze);
        fx
    }
}

/// 判定の済んだカラオケと、解析の済んだボーカルを読み込んで、探索が止まっている状態。
fn searching() -> (Flow, TrackId, TrackId) {
    let mut fx = Flow::new();
    let karaoke = fx.karaoke(100);
    fx.finish_judgement();
    let vocal = fx.analyzed_vocal(1);
    assert_eq!(fx.searches(), 1);
    fx.aligner.wait_entered(1);
    (fx, karaoke, vocal)
}

/// 判定の済んだカラオケだけ。
fn judged_karaoke() -> (Flow, TrackId) {
    let mut fx = Flow::new();
    let karaoke = fx.karaoke(100);
    fx.finish_judgement();
    assert!(fx.judged());
    (fx, karaoke)
}

/// 探索が 1 回だけ始まり、結果がボーカルに反映される。
pub(crate) fn assert_searched_once(fx: &mut Flow, vocal: TrackId) {
    assert_eq!(fx.searches(), 1);
    assert!(!fx.waiting(vocal));
    fx.finish_searches();
    assert_eq!(fx.searches(), 1);
    assert_eq!(fx.offset(vocal), 5760);
    assert_eq!(
        fx.reports(),
        vec![(
            vocal,
            ReportOutcome::Moved {
                shift: Seconds(0.12)
            }
        )]
    );
}

/// 探索は始まらず、待ちでもない。
fn assert_never_searched(fx: &mut Flow, vocal: TrackId, searches: usize) {
    assert!(!fx.waiting(vocal));
    fx.finish_searches();
    assert_eq!(fx.searches(), searches);
}

// ---- R1・R2: どちらを先に読み込んでも、1 回だけ探す ----

#[test]
fn r1_karaoke_first_with_the_judgement_ending_before_the_analysis() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    let vocal = fx.held_vocal(1);
    assert!(fx.waiting(vocal));

    fx.finish_judgement();
    assert!(fx.waiting(vocal));
    assert_eq!(fx.searches(), 0);
    fx.release_analysis(1, vocal);

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r1_karaoke_first_with_the_analysis_ending_before_the_judgement() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    let vocal = fx.analyzed_vocal(1);
    assert!(fx.waiting(vocal));
    assert_eq!(fx.searches(), 0);

    fx.finish_judgement();

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r1_a_vocal_loaded_after_the_judgement_waits_for_its_analysis() {
    let (mut fx, _) = judged_karaoke();
    let vocal = fx.held_vocal(1);
    assert!(fx.waiting(vocal));
    assert_eq!(fx.searches(), 0);

    fx.release_analysis(1, vocal);

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r2_vocal_first_with_the_judgement_ending_before_the_analysis() {
    let mut fx = Flow::new();
    let vocal = fx.held_vocal(1);
    fx.karaoke(100);
    assert!(fx.waiting(vocal));

    fx.finish_judgement();
    assert_eq!(fx.searches(), 0);
    fx.release_analysis(1, vocal);

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r2_vocal_first_with_the_analysis_ending_before_the_judgement() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    fx.karaoke(100);
    assert!(fx.waiting(vocal));
    assert_eq!(fx.searches(), 0);

    fx.finish_judgement();

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r2_the_analyzed_vocals_are_searched_without_waiting_for_the_others() {
    let mut fx = Flow::new();
    let slow = fx.held_vocal(1);
    let ready = fx.analyzed_vocal(2);
    fx.karaoke(100);

    fx.finish_judgement();

    assert_eq!(fx.searches(), 1);
    assert!(fx.waiting(slow));
    assert!(!fx.waiting(ready));
    // 始めた探索が中に入ってから放す (`LevelEstimator` の説明)
    fx.aligner.wait_entered(1);
    fx.release_analysis(1, slow);
    assert_eq!(fx.searches(), 2);
}

#[test]
fn r2_every_analyzed_vocal_is_searched_when_the_judgement_ends() {
    let mut fx = Flow::new();
    let first = fx.analyzed_vocal(1);
    let second = fx.analyzed_vocal(2);
    fx.karaoke(100);

    fx.finish_judgement();

    assert_eq!(fx.searches(), 2);
    fx.finish_searches();
    assert_eq!(fx.offset(first), 5760);
    assert_eq!(fx.offset(second), 5760);
    assert_eq!(fx.reports().len(), 2);
}

// ---- 本物の計算 ----

/// ボーカルを歌わせる拍 (0 から)。 抜けを作って、拍をずらすと合わなくする。
const SUNG_BEATS: [u32; 24] = [
    2, 3, 5, 6, 8, 9, 11, 12, 13, 15, 16, 18, 19, 21, 22, 24, 25, 27, 28, 29, 31, 32, 34, 35,
];

/// 120 BPM の伴奏と、0.12 秒遅れて歌う合成のボーカル (16000 Hz) の WAV。
fn real_song_wavs() -> (Vec<u8>, Vec<u8>) {
    let beat = 0.5;
    let seconds = beat * 38.0;
    let mut spec = AccompanimentSpec::new(12000, seconds, 120.0);
    spec.hats = HatDivision::Quarters;
    let karaoke = accompaniment(&spec);
    let notes: Vec<SynthNote> = SUNG_BEATS
        .iter()
        .enumerate()
        .map(|(index, &position)| {
            let start = f64::from(position) * beat + 0.12;
            SynthNote {
                start,
                end: start + beat * 0.5,
                cents: 6000.0 + 200.0 * (index % 3) as f64,
            }
        })
        .collect();
    let vocal = note_sequence(16000, seconds, &notes);
    (wav_f32(1, 12000, &karaoke.pcm), wav_f32(1, 16000, &vocal))
}

fn real_flow() -> Flow {
    Flow::with(|session_config| {
        session_config.karaoke_analyzer = None;
        session_config.vocal_aligner = None;
        session_config.analysis_estimator = None;
    })
}

/// 本物の計算で、読み込みの順 (`karaoke_first`) ごとの最後の開始位置を返す。
fn real_final_offset(karaoke_first: bool) -> i64 {
    let (karaoke, vocal) = real_song_wavs();
    let mut fx = real_flow();
    let id = if karaoke_first {
        fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke);
        fx.load(TrackRole::CoverVocal, "v.wav", &vocal)
    } else {
        let id = fx.load(TrackRole::CoverVocal, "v.wav", &vocal);
        fx.load(TrackRole::Karaoke, "karaoke.wav", &karaoke);
        id
    };
    let id = id.expect("加わる");
    let events = wait_idle(&mut fx.session);
    assert!(
        events
            .iter()
            .all(|event| matches!(event, SessionEvent::TrackAdded(_))),
        "{events:?}"
    );
    assert_eq!(fx.searches(), 1);
    fx.offset(id)
}

#[test]
fn r1_the_real_analyses_move_the_vocal_with_the_karaoke_loaded_first() {
    let offset = real_final_offset(true);
    // 16000 Hz で、−120 ms ± 10 ms
    assert!((offset + 1920).abs() <= 160, "{offset}");
}

#[test]
fn r2_the_real_analyses_move_the_vocal_with_the_vocal_loaded_first() {
    let offset = real_final_offset(false);
    assert!((offset + 1920).abs() <= 160, "{offset}");
}

// ---- R3: いろいろなボーカルがある所にカラオケを読み込む ----

#[test]
fn r3_each_vocal_follows_its_own_state_when_the_karaoke_is_loaded() {
    let mut fx = Flow::with(|session_config| {
        let inner = session_config.vocal_aligner.take().expect("探索の計算");
        session_config.vocal_aligner = Some(Arc::new(FailForSevenNotes(inner)));
    });

    // 前のカラオケで試した結果があるボーカル。 手の印の有無の 2 つ
    let old_karaoke = fx.karaoke(100);
    fx.finish_judgement();
    let tried = fx.analyzed_vocal(1);
    let tried_and_marked = fx.analyzed_vocal(2);
    fx.finish_searches();
    assert_eq!(fx.searches(), 2);
    fx.set_offset(tried_and_marked, 4800);
    fx.remove(old_karaoke);
    // ほかの状態のボーカル
    let plain = fx.analyzed_vocal(3);
    let marked = fx.analyzed_vocal(4);
    fx.set_offset(marked, 4800);
    let corrected = fx.analyzed_vocal(5);
    fx.give_notes(corrected, 2);
    fx.apply(Command::SetKey {
        key: Some(key_of(0, KeyMode::Major)),
    });
    fx.apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new(),
    });
    let failing = fx.analyzed_vocal(6);
    fx.give_notes(failing, 7);
    fx.estimator.fail(7);
    let broken = fx.analyzed_vocal(7);
    let analyzing = fx.held_vocal(8);
    let tried_offsets = (fx.offset(tried), fx.offset(tried_and_marked));

    fx.karaoke(200);
    assert!(fx.waiting(plain) && fx.waiting(corrected) && fx.waiting(failing));
    assert!(fx.waiting(analyzing));
    for vocal in [tried, tried_and_marked, marked, broken] {
        assert!(!fx.waiting(vocal), "{vocal:?}");
    }
    fx.finish_judgement();

    // 解析が済んでいるのは、ふつう、補正済み、探索が失敗するもの
    assert_eq!(fx.searches(), 5);
    assert_eq!(fx.reports(), vec![(marked, ReportOutcome::KeptManual)]);
    fx.release_analysis(8, analyzing);
    assert_eq!(fx.searches(), 6);
    fx.finish_searches();

    assert_eq!(fx.offset(plain), 5760);
    assert_eq!(fx.offset(corrected), 5760);
    assert_eq!(fx.offset(analyzing), 5760);
    assert_eq!(fx.offset(marked), 4800);
    assert_eq!(fx.offset(failing), 0);
    assert_eq!(fx.offset(broken), 0);
    assert_eq!(
        (fx.offset(tried), fx.offset(tried_and_marked)),
        tried_offsets
    );
    let moved = ReportOutcome::Moved {
        shift: Seconds(0.12),
    };
    let mut reports = fx.reports();
    reports.sort_by_key(|(track, _)| *track);
    assert_eq!(
        reports,
        vec![
            (plain, moved),
            (marked, ReportOutcome::KeptManual),
            (corrected, moved),
            (failing, ReportOutcome::Failed),
            (analyzing, moved),
        ]
    );
}

#[test]
fn r3_a_vocal_with_a_missing_source_is_searched_when_it_is_analyzed() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    let mut fx = fx.reopened(|dir| std::fs::remove_file(dir.join("v1.wav")).expect("消せる"));
    assert!(!fx.waiting(vocal));

    fx.karaoke(100);
    assert!(fx.waiting(vocal));
    fx.finish_judgement();

    assert_searched_once(&mut fx, vocal);
}

// ---- R9: 手で決めた位置は自動で動かさない ----

#[test]
fn r9_moving_the_vocal_by_hand_while_waiting_takes_it_out() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    fx.karaoke(100);
    assert!(fx.waiting(vocal));

    fx.set_offset(vocal, 4800);
    assert!(!fx.waiting(vocal));
    fx.finish_judgement();

    assert_never_searched(&mut fx, vocal, 0);
    assert_eq!(fx.offset(vocal), 4800);
}

#[test]
fn r9_moving_the_karaoke_by_hand_takes_every_waiting_vocal_out() {
    let mut fx = Flow::new();
    let first = fx.analyzed_vocal(1);
    let second = fx.analyzed_vocal(2);
    let karaoke = fx.karaoke(100);
    assert!(fx.waiting(first) && fx.waiting(second));

    fx.set_offset(karaoke, 4800);
    assert!(!fx.waiting(first) && !fx.waiting(second));
    fx.finish_judgement();

    assert_never_searched(&mut fx, first, 0);
}

#[test]
fn r9_a_drag_of_the_vocal_over_the_end_of_the_judgement_takes_it_out() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    fx.karaoke(100);
    assert!(fx.session.begin_transaction());
    fx.session.update_transaction(Command::SetOffset {
        track: vocal,
        samples: FrameOffset(4800),
    });
    fx.finish_judgement();

    fx.session.commit_transaction();

    assert_never_searched(&mut fx, vocal, 0);
}

#[test]
fn r9_moving_the_vocal_during_the_automatic_search_drops_the_result() {
    let (mut fx, _, vocal) = searching();

    fx.set_offset(vocal, 4800);
    fx.finish_searches();

    assert_eq!(fx.offset(vocal), 4800);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert_eq!(fx.searches(), 1);
}

// ---- R11: 1 回で戻せ、また動かさない ----

#[test]
fn r11_one_undo_takes_back_the_automatic_move_and_it_does_not_move_again() {
    let (mut fx, _, vocal) = searching();
    let history_len = fx.session.history_len();
    fx.finish_searches();
    assert_eq!(fx.session.history_len(), history_len + 1);

    assert!(fx.session.undo());

    assert_eq!(fx.offset(vocal), 0);
    assert!(fx.judged(), "判定の反映は別の履歴");
    assert_never_searched(&mut fx, vocal, 1);
    assert!(fx.session.redo());
    assert_eq!(fx.offset(vocal), 5760);
    assert_eq!(fx.searches(), 1);
}

#[test]
fn r11_a_reopened_project_and_another_karaoke_do_not_move_the_vocal_again() {
    let (mut fx, _, vocal) = searching();
    fx.finish_searches();
    assert!(fx.session.undo());
    let mut fx = fx.reopened(|_| {});
    assert!(!fx.waiting(vocal));

    let karaoke = fx.session.committed_document().used_karaoke().unwrap().id;
    fx.remove(karaoke);
    let other = fx.karaoke(200);
    assert_ne!(other, karaoke);
    fx.finish_judgement();

    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert_never_searched(&mut fx, vocal, 0);
}

#[test]
fn r11_the_same_file_loaded_again_is_searched_again() {
    let (mut fx, _, vocal) = searching();
    fx.finish_searches();
    fx.remove(vocal);

    let again = fx.analyzed_vocal(1);
    assert_ne!(again, vocal);
    assert_eq!(fx.searches(), 2);

    // 追加を元に戻してから読み込み直すと、同じ番号になる
    fx.finish_searches();
    while fx.session.can_undo() && fx.session.committed_document().tracks().len() > 1 {
        assert!(fx.session.undo());
    }
    let third = fx.analyzed_vocal(1);
    assert_eq!(third, again);
    assert_eq!(fx.searches(), 3);
}

#[test]
fn r11_another_karaoke_after_undoing_the_load_is_not_searched() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    let karaoke = fx.karaoke(100);
    fx.finish_judgement();
    fx.finish_searches();
    assert_eq!(fx.offset(vocal), 5760);
    // 移動、判定、カラオケの読み込みを戻す
    for _ in 0..3 {
        assert!(fx.session.undo());
    }
    assert!(fx.session.committed_document().used_karaoke().is_none());

    let other = fx.karaoke(200);

    assert_eq!(other, karaoke);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert!(!fx.waiting(vocal));
    fx.finish_judgement();
    assert_never_searched(&mut fx, vocal, 1);
}

// ---- R14: 開いたプロジェクト ----

#[test]
fn r14_opening_a_project_searches_nothing_even_after_the_analysis() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    fx.finish_judgement();
    let vocal = fx.held_vocal(1);
    fx.cancel(JobKind::Analyze);
    fx.wait_gone(JobKind::Analyze);

    let fx = fx.reopened(|_| {});

    assert!(!fx.waiting(vocal));
    assert!(fx.session.can_start_vocal_alignment(vocal), "①-2 のボタン");
    assert_eq!(fx.searches(), 0);
}

#[test]
fn r14_the_first_karaoke_of_a_reopened_project_searches_the_untried_vocals() {
    let mut fx = Flow::new();
    let old_karaoke = fx.karaoke(100);
    fx.finish_judgement();
    let tried = fx.analyzed_vocal(1);
    fx.finish_searches();
    fx.remove(old_karaoke);
    let untried = fx.analyzed_vocal(2);
    let marked = fx.analyzed_vocal(3);
    fx.set_offset(marked, 4800);

    let mut fx = fx.reopened(|_| {});
    fx.karaoke(200);
    assert!(fx.waiting(untried));
    assert!(!fx.waiting(tried) && !fx.waiting(marked));
    fx.finish_judgement();

    assert_eq!(fx.searches(), 1);
    assert_eq!(fx.reports(), vec![(marked, ReportOutcome::KeptManual)]);
}

#[test]
fn r14_a_vocal_added_to_a_judged_project_is_searched() {
    let (fx, _) = judged_karaoke();
    let mut fx = fx.reopened(|_| {});

    let vocal = fx.analyzed_vocal(1);

    assert_searched_once(&mut fx, vocal);
}

/// 判定をキャンセルした、未判定のカラオケを持つプロジェクトを開き直す。
fn reopened_with_an_unjudged_karaoke() -> Flow {
    let mut fx = Flow::new();
    fx.karaoke(100);
    fx.cancel(JobKind::AnalyzeKaraoke);
    fx.wait_gone(JobKind::AnalyzeKaraoke);
    let fx = fx.reopened(|_| {});
    assert!(!fx.judged());
    fx
}

#[test]
fn r14_a_vocal_added_to_an_unjudged_project_is_not_searched() {
    let mut fx = reopened_with_an_unjudged_karaoke();

    let vocal = fx.held_vocal(1);
    assert!(!fx.waiting(vocal));
    fx.release_analysis(1, vocal);

    assert_never_searched(&mut fx, vocal, 0);
    assert!(fx.session.can_start_vocal_alignment(vocal), "①-2 のボタン");
}

#[test]
fn r14_a_vocal_added_after_a_judgement_that_found_nothing_is_searched() {
    let mut fx = reopened_with_an_unjudged_karaoke();
    fx.judge
        .set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
    fx.start_judgement();
    fx.finish_judgement();
    assert!(!fx.judged());

    let vocal = fx.analyzed_vocal(1);

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r14_a_vocal_added_to_a_project_with_a_missing_karaoke_is_not_searched() {
    let (fx, _) = judged_karaoke();
    let mut fx =
        fx.reopened(|dir| std::fs::remove_file(dir.join("karaoke100.wav")).expect("消せる"));

    fx.events.clear();
    let vocal = fx.analyzed_vocal(1);

    assert_never_searched(&mut fx, vocal, 0);
    assert_eq!(fx.events, vec![SessionEvent::TrackAdded(vocal)]);
}

// ---- R16: キャンセル・失敗・削除・差し替え・ドラッグ ----

#[test]
fn r16_cancelling_the_automatic_search_moves_nothing_and_is_not_restarted() {
    let (mut fx, _, vocal) = searching();

    fx.cancel(JobKind::AlignVocal);
    fx.finish_searches();

    assert_eq!(fx.offset(vocal), 0);
    assert_eq!(fx.session.vocal_alignment(vocal), None);
    assert_eq!(fx.reports(), Vec::new());
    assert!(!fx.waiting(vocal));
    assert_eq!(fx.searches(), 1);
    assert!(fx.session.can_start_vocal_alignment(vocal), "①-2 のボタン");
}

/// 判定の終わり方。
#[derive(Debug, Clone, Copy)]
enum End {
    Cancel,
    Fail,
}

/// 止まっている判定を `end` で終わらせる。
fn end_judgement(fx: &mut Flow, end: End) {
    match end {
        End::Cancel => {
            fx.cancel(JobKind::AnalyzeKaraoke);
            fx.wait_gone(JobKind::AnalyzeKaraoke);
        }
        End::Fail => {
            fx.judge_fails.store(true, Ordering::SeqCst);
            fx.finish_judgement();
            fx.judge_fails.store(false, Ordering::SeqCst);
        }
    }
}

#[test]
fn r16_a_judgement_that_does_not_end_takes_the_waiting_vocals_out() {
    for end in [End::Cancel, End::Fail] {
        for analysis_first in [false, true] {
            let mut fx = Flow::new();
            fx.karaoke(100);
            let vocal = fx.held_vocal(1);
            if analysis_first {
                fx.release_analysis(1, vocal);
            }

            end_judgement(&mut fx, end);
            assert!(!fx.waiting(vocal), "{end:?} {analysis_first}");
            fx.release_analysis(1, vocal);
            assert_never_searched(&mut fx, vocal, 0);
            assert!(fx.session.can_start_vocal_alignment(vocal), "①-2 のボタン");

            // その後に加えたボーカルも同じ
            let later = fx.analyzed_vocal(2);
            assert_never_searched(&mut fx, later, 0);
        }
    }
}

#[test]
fn r16_redoing_a_judgement_that_found_nothing_takes_the_waiting_vocal_out_when_it_stops() {
    for end in [End::Cancel, End::Fail] {
        let mut fx = Flow::new();
        fx.judge
            .set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
        fx.karaoke(100);
        fx.finish_judgement();
        assert!(!fx.judged());
        fx.start_judgement();
        let vocal = fx.held_vocal(1);
        assert!(fx.waiting(vocal), "{end:?}");

        end_judgement(&mut fx, end);

        assert!(!fx.waiting(vocal), "{end:?}");
        fx.release_analysis(1, vocal);
        assert_never_searched(&mut fx, vocal, 0);
    }
}

#[test]
fn r16_redoing_the_judgement_of_a_judged_karaoke_keeps_searching_when_it_stops() {
    for end in [End::Cancel, End::Fail] {
        let (mut fx, _) = judged_karaoke();
        fx.start_judgement();
        let vocal = fx.analyzed_vocal(1);
        assert!(fx.waiting(vocal), "{end:?}");
        assert_eq!(fx.searches(), 0, "{end:?}");

        end_judgement(&mut fx, end);

        assert_searched_once(&mut fx, vocal);
        // その後に加えたボーカルも探す
        let later = fx.analyzed_vocal(2);
        assert_eq!(fx.searches(), 2, "{end:?}");
        assert!(!fx.waiting(later), "{end:?}");
    }
}

#[test]
fn r16_an_analysis_ending_after_the_redo_of_a_judged_karaoke_stopped_is_searched() {
    for end in [End::Cancel, End::Fail] {
        let (mut fx, _) = judged_karaoke();
        fx.start_judgement();
        let vocal = fx.held_vocal(1);
        assert!(fx.waiting(vocal), "{end:?}");

        end_judgement(&mut fx, end);
        assert!(fx.waiting(vocal), "{end:?}");
        assert_eq!(fx.searches(), 0, "{end:?}");
        fx.release_analysis(1, vocal);

        assert_searched_once(&mut fx, vocal);
    }
}

#[test]
fn r16_an_analyzed_vocal_is_not_searched_when_the_redo_of_an_empty_judgement_stops() {
    for end in [End::Cancel, End::Fail] {
        let mut fx = Flow::new();
        fx.judge
            .set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
        fx.karaoke(100);
        fx.finish_judgement();
        fx.start_judgement();
        let vocal = fx.analyzed_vocal(1);
        assert!(fx.waiting(vocal), "{end:?}");

        end_judgement(&mut fx, end);

        assert!(!fx.waiting(vocal), "{end:?}");
        assert_never_searched(&mut fx, vocal, 0);
        assert!(fx.session.can_start_vocal_alignment(vocal), "①-2 のボタン");

        // その後に加えたボーカルも同じ
        let later = fx.analyzed_vocal(2);
        assert_never_searched(&mut fx, later, 0);
    }
}

#[test]
fn r16_a_karaoke_removed_during_the_redo_and_restored_is_searched() {
    let (mut fx, karaoke) = judged_karaoke();
    fx.start_judgement();
    let vocal = fx.analyzed_vocal(1);

    fx.remove(karaoke);
    assert!(fx.waiting(vocal));
    fx.finish_judgement();
    assert!(fx.waiting(vocal));
    assert_eq!(fx.searches(), 0);
    assert!(fx.session.undo());

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r16_removing_the_karaoke_for_an_unjudged_one_takes_the_waiting_vocal_out() {
    let (mut fx, karaoke) = judged_karaoke();
    // 2 つ目のカラオケは、判定しない
    fx.karaoke(200);
    let vocal = fx.held_vocal(1);
    assert!(fx.waiting(vocal));

    fx.remove(karaoke);

    assert!(!fx.waiting(vocal));
    fx.release_analysis(1, vocal);
    assert!(fx.session.undo());
    assert_never_searched(&mut fx, vocal, 0);
}

#[test]
fn r16_redoing_a_karaoke_load_whose_judgement_was_dropped_takes_the_waiting_vocal_out() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    fx.karaoke(100);
    assert!(fx.session.undo());
    assert!(fx.waiting(vocal), "カラオケがなければ待ちのまま");
    fx.finish_judgement();
    assert!(fx.waiting(vocal));

    assert!(fx.session.redo());

    assert_never_searched(&mut fx, vocal, 0);
}

#[test]
fn r16_analyzing_again_after_a_failed_or_cancelled_analysis_does_not_search() {
    for fail in [false, true] {
        for karaoke_first in [false, true] {
            let mut fx = Flow::new();
            if fail {
                fx.estimator.fail(1);
            }
            let vocal = if karaoke_first {
                fx.karaoke(100);
                fx.held_vocal(1)
            } else {
                let vocal = fx.held_vocal(1);
                fx.karaoke(100);
                vocal
            };
            assert!(fx.waiting(vocal), "{fail} {karaoke_first}");
            if fail {
                fx.release_analysis(1, vocal);
                fx.estimator.succeed(1);
            } else {
                fx.cancel(JobKind::Analyze);
                fx.estimator.release(1);
            }
            assert!(!fx.waiting(vocal), "{fail} {karaoke_first}");

            assert!(fx.session.start_analysis(vocal).is_some());
            fx.wait_gone(JobKind::Analyze);
            fx.finish_judgement();

            assert_never_searched(&mut fx, vocal, 0);
        }
    }
}

#[test]
fn r16_an_analysis_failed_before_the_karaoke_is_loaded_does_not_search() {
    let mut fx = Flow::new();
    fx.estimator.fail(1);
    let vocal = fx.analyzed_vocal(1);
    fx.estimator.succeed(1);
    fx.karaoke(100);
    assert!(!fx.waiting(vocal));

    assert!(fx.session.start_analysis(vocal).is_some());
    fx.wait_gone(JobKind::Analyze);
    fx.finish_judgement();

    assert_never_searched(&mut fx, vocal, 0);
}

#[test]
fn r16_cancelling_the_analysis_of_an_analyzed_vocal_keeps_it_waiting() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    let vocal = fx.analyzed_vocal(1);
    fx.reanalyze_held(1, vocal);
    fx.finish_judgement();
    assert!(fx.waiting(vocal), "解析し直しの間は始めない");
    assert_eq!(fx.searches(), 0);

    fx.cancel(JobKind::Analyze);

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r16_cancelling_the_analysis_again_after_the_judgement_is_pending_keeps_it_waiting() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    let vocal = fx.analyzed_vocal(1);
    fx.reanalyze_held(1, vocal);
    fx.cancel(JobKind::Analyze);
    assert!(fx.waiting(vocal));
    assert_eq!(fx.searches(), 0);

    fx.finish_judgement();

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r16_a_failed_analysis_again_of_an_analyzed_vocal_keeps_it_waiting() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    let vocal = fx.analyzed_vocal(1);
    fx.reanalyze_held(1, vocal);
    fx.finish_judgement();
    assert!(fx.waiting(vocal), "解析し直しの間は始めない");
    assert_eq!(fx.searches(), 0);

    fx.estimator.fail(1);
    fx.release_analysis(1, vocal);

    assert!(
        fx.events
            .iter()
            .any(|event| matches!(event, SessionEvent::AnalysisFailed { .. })),
        "解析し直しは失敗している"
    );
    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r16_a_waiting_vocal_that_is_removed_and_restored_does_not_wait_again() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    let vocal = fx.analyzed_vocal(1);
    assert!(fx.waiting(vocal));

    fx.remove(vocal);
    assert!(!fx.waiting(vocal));
    assert!(fx.session.undo());

    assert!(!fx.waiting(vocal));
    fx.finish_judgement();
    assert_never_searched(&mut fx, vocal, 0);
}

#[test]
fn r16_a_waiting_vocal_whose_load_is_undone_and_redone_does_not_wait_again() {
    let mut fx = Flow::new();
    fx.karaoke(100);
    let vocal = fx.held_vocal(1);
    assert!(fx.waiting(vocal));

    assert!(fx.session.undo());
    assert!(!fx.waiting(vocal));
    assert!(fx.session.redo());

    assert!(!fx.waiting(vocal));
    fx.release_analysis(1, vocal);
    fx.finish_judgement();
    assert_never_searched(&mut fx, vocal, 0);
}

#[test]
fn r16_removing_the_vocal_during_the_search_stores_nothing() {
    let (mut fx, _, vocal) = searching();
    let source = fx.session.committed_document().tracks()[1].source;

    fx.remove(vocal);
    fx.finish_searches();

    assert_eq!(fx.session.stored_vocal_alignment(vocal, source), None);
    assert_eq!(fx.reports(), Vec::new());
    assert!(!fx.waiting(vocal));
    assert_eq!(fx.searches(), 1);
}

#[test]
fn r16_undoing_the_karaoke_load_during_the_search_stores_nothing() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    fx.karaoke(100);
    fx.finish_judgement();
    assert_eq!(fx.searches(), 1);
    fx.aligner.wait_entered(1);
    let source = fx.session.committed_document().tracks()[0].source;
    // 判定の反映と、カラオケの追加を戻す
    assert!(fx.session.undo());
    assert!(fx.session.undo());
    assert!(fx.session.committed_document().used_karaoke().is_none());

    fx.finish_searches();

    assert_eq!(fx.session.stored_vocal_alignment(vocal, source), None);
    assert_eq!(fx.searches(), 1);
}

#[test]
fn r16_a_new_project_during_the_search_stores_nothing() {
    let (mut fx, _, vocal) = searching();

    assert!(fx.session.new_project());
    fx.finish_searches();

    assert_eq!(fx.reports(), Vec::new());
    assert!(!fx.waiting(vocal));
    assert_eq!(fx.searches(), 1);
}

#[test]
fn r16_a_new_project_forgets_the_waiting_vocals() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    fx.karaoke(100);
    assert!(fx.waiting(vocal));

    assert!(fx.session.new_project());

    assert!(!fx.waiting(vocal));
}

/// 探索の間にカラオケの読み込みを元に戻して、別のカラオケを読み込む。 前の探索の結果は 0.12 秒、後の探索は
/// 0.2 秒後ろ。 `search_first` なら、前の探索が新しい判定より先に終わる。
fn replace_the_karaoke_during_the_search(search_first: bool) {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    let karaoke = fx.karaoke(100);
    fx.finish_judgement();
    assert_eq!(fx.searches(), 1);
    fx.aligner.wait_entered(1);
    assert!(fx.session.undo());
    assert!(fx.session.undo());
    fx.aligner.set_result(found(0.2));

    let other = fx.karaoke(200);
    assert_eq!(other, karaoke);
    assert!(fx.waiting(vocal), "{search_first}");
    assert_eq!(fx.searches(), 1);

    if search_first {
        fx.aligner.release_call(0);
        fx.wait_gone(JobKind::AlignVocal);
        assert_eq!(fx.searches(), 1, "判定が済むまで始めない");
        fx.finish_judgement();
    } else {
        fx.finish_judgement();
        assert_eq!(fx.searches(), 1, "前の探索が終わるまで始めない");
        fx.aligner.release_call(0);
        fx.wait_until("2 つ目が始まらない", |session| {
            session.started_job_count_for_test(JobKind::AlignVocal) == 2
        });
    }
    assert_eq!(fx.searches(), 2, "{search_first}");
    assert_eq!(fx.offset(vocal), 0);
    fx.finish_searches();

    assert_eq!(fx.offset(vocal), 9600, "{search_first}");
    let result = fx.session.vocal_alignment(vocal).expect("結果が残る");
    assert_eq!(result.karaoke, other);
    assert_eq!(fx.searches(), 2);
}

#[test]
fn r16_the_search_for_the_new_karaoke_waits_for_the_judgement_after_the_old_search() {
    replace_the_karaoke_during_the_search(true);
}

#[test]
fn r16_the_search_for_the_new_karaoke_waits_for_the_old_search_after_the_judgement() {
    replace_the_karaoke_during_the_search(false);
}

#[test]
fn r16_a_judgement_ending_during_a_drag_searches_after_the_commit() {
    let mut fx = Flow::new();
    let vocal = fx.analyzed_vocal(1);
    fx.karaoke(100);
    assert!(fx.session.begin_transaction());
    fx.finish_judgement();
    assert_eq!(fx.searches(), 0, "ドラッグの間は始めない");

    fx.session.commit_transaction();

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r16_an_analysis_ending_during_a_drag_searches_after_the_commit() {
    let (mut fx, _) = judged_karaoke();
    let vocal = fx.held_vocal(1);
    assert!(fx.session.begin_transaction());
    fx.release_analysis(1, vocal);
    assert_eq!(fx.searches(), 0, "ドラッグの間は始めない");

    fx.session.commit_transaction();

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r16_a_karaoke_loaded_and_an_analysis_ending_during_a_drag_search_after_the_commit() {
    let mut fx = Flow::new();
    let vocal = fx.held_vocal(1);
    assert!(fx.session.begin_transaction());
    let path = fx
        .tmp
        .write("karaoke100.wav", &wav_pcm16(1, 48000, &[100; 4800]));
    // カラオケの追加が、解析の反映より先に保留される
    assert_eq!(fx.load_path(TrackRole::Karaoke, &path), None);
    fx.release_analysis(1, vocal);

    fx.session.commit_transaction();
    fx.sync_judge();
    assert!(fx.waiting(vocal));
    fx.finish_judgement();

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn r16_a_karaoke_load_held_in_a_drag_searches_the_vocal_being_analyzed_again() {
    let mut fx = Flow::new();
    let vocal = fx.held_vocal(1);
    // 解析をキャンセルして待ちから外してから、解析し直す
    fx.cancel(JobKind::Analyze);
    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);
    assert!(!fx.waiting(vocal));
    fx.reanalyze_held(1, vocal);

    assert!(fx.session.begin_transaction());
    let path = fx
        .tmp
        .write("karaoke100.wav", &wav_pcm16(1, 48000, &[100; 4800]));
    assert_eq!(fx.load_path(TrackRole::Karaoke, &path), None);
    // commit の時点でカラオケの追加が先に適用され、解析の反映はその後になる
    fx.release_analysis(1, vocal);
    fx.session.commit_transaction();
    fx.sync_judge();
    assert!(fx.waiting(vocal));
    fx.finish_judgement();

    assert_searched_once(&mut fx, vocal);
}

#[test]
fn may_start_needs_every_start_condition() {
    let vocal = VocalState {
        offset_by_hand: false,
        tried: false,
        analyzed: true,
        analyzing: false,
        searching: false,
    };
    let karaoke = KaraokeState {
        readable: true,
        judged: true,
        judging: false,
        ran: false,
    };
    let with = |change: fn(&mut VocalState, &mut KaraokeState)| {
        let (mut vocal, mut karaoke) = (vocal, karaoke);
        change(&mut vocal, &mut karaoke);
        may_start(vocal, Some(karaoke))
    };

    assert!(with(|_, _| {}));
    assert!(!with(|v, _| v.analyzed = false), "開始 2: 未解析");
    assert!(!with(|v, _| v.analyzing = true), "開始 2: 解析し直し中");
    assert!(!may_start(vocal, None), "開始 3: カラオケがない");
    assert!(!with(|_, k| k.readable = false), "開始 3: 参照切れ");
    assert!(!with(|_, k| k.judging = true), "開始 4: 判定中");
    assert!(!with(|_, k| k.judged = false), "開始 4: 未判定");
    assert!(with(|_, k| (k.judged, k.ran) = (false, true)));
    assert!(!with(|v, _| v.searching = true), "開始 5: 探索中");
}

#[test]
fn r16_a_search_ending_during_a_drag_is_applied_after_the_commit() {
    let (mut fx, _, vocal) = searching();
    assert!(fx.session.begin_transaction());
    fx.finish_searches();
    assert_eq!(fx.offset(vocal), 0);

    fx.session.commit_transaction();

    assert_eq!(fx.offset(vocal), 5760);
    assert_eq!(fx.searches(), 1);
}

// ---- 手の印の行 ----

/// 解析の済んだ、手の印のあるボーカル、解析を止めたボーカル、手の印のないボーカル。
fn marked_analyzing_and_plain() -> (Flow, TrackId, TrackId, TrackId) {
    let mut fx = Flow::new();
    let marked = fx.analyzed_vocal(1);
    fx.set_offset(marked, 4800);
    let plain = fx.analyzed_vocal(3);
    let analyzing = fx.held_vocal(2);
    fx.set_offset(analyzing, 4800);
    (fx, marked, analyzing, plain)
}

#[test]
fn the_kept_manual_row_is_told_when_the_judgement_of_the_load_ends() {
    let (mut fx, marked, _, _) = marked_analyzing_and_plain();
    fx.karaoke(100);
    assert_eq!(fx.reports(), Vec::new(), "判定の前は出ない");

    fx.finish_judgement();

    assert_eq!(fx.reports(), vec![(marked, ReportOutcome::KeptManual)]);
}

#[test]
fn the_kept_manual_row_is_told_even_when_nothing_was_detected() {
    let (mut fx, marked, _, _) = marked_analyzing_and_plain();
    fx.judge
        .set_result(TempoAnalysis::Undetectable, KeyAnalysis::Undetectable);
    fx.karaoke(100);

    fx.finish_judgement();

    assert_eq!(fx.reports(), vec![(marked, ReportOutcome::KeptManual)]);
}

#[test]
fn the_kept_manual_row_is_not_told_for_a_judgement_the_user_started() {
    let (mut fx, _, _, _) = marked_analyzing_and_plain();
    fx.karaoke(100);
    fx.cancel(JobKind::AnalyzeKaraoke);
    fx.wait_gone(JobKind::AnalyzeKaraoke);
    fx.start_judgement();

    fx.finish_judgement();

    assert_eq!(fx.reports(), Vec::new());
}

#[test]
fn the_kept_manual_row_is_not_told_for_a_cancelled_or_failed_judgement() {
    for end in [End::Cancel, End::Fail] {
        let (mut fx, _, _, _) = marked_analyzing_and_plain();
        fx.karaoke(100);

        end_judgement(&mut fx, end);

        assert_eq!(fx.reports(), Vec::new(), "{end:?}");
    }
}

#[test]
fn the_kept_manual_row_held_by_a_drag_is_told_after_the_reflection() {
    for edit in [false, true] {
        let (mut fx, marked, _, _) = marked_analyzing_and_plain();
        fx.karaoke(100);
        assert!(fx.session.begin_transaction());
        if edit {
            fx.session.update_transaction(Command::SetVolume {
                track: marked,
                db: -3.0,
            });
        }
        fx.finish_judgement();
        assert_eq!(fx.reports(), Vec::new(), "{edit}");

        fx.session.commit_transaction();

        assert_eq!(
            fx.reports(),
            vec![(marked, ReportOutcome::KeptManual)],
            "{edit}"
        );
    }
}

#[test]
fn the_kept_manual_row_is_dropped_when_the_karaoke_is_removed_in_the_drag() {
    let (mut fx, _, _, _) = marked_analyzing_and_plain();
    let karaoke = fx.karaoke(100);
    assert!(fx.session.begin_transaction());
    fx.finish_judgement();
    assert!(!fx.session.apply(Command::RemoveTrack { track: karaoke }));

    fx.session.commit_transaction();

    assert_eq!(fx.reports(), Vec::new());
}

#[test]
fn a_dropped_drag_forgets_the_held_kept_manual_row() {
    let (mut fx, _, _, _) = marked_analyzing_and_plain();
    fx.karaoke(100);
    assert!(fx.session.begin_transaction());
    fx.finish_judgement();

    fx.session.discard_transaction();
    assert!(fx.session.begin_transaction());
    fx.session.commit_transaction();

    assert_eq!(fx.reports(), Vec::new());
}

// ---- 手で始めた探索 ----

#[test]
fn a_user_search_of_a_waiting_vocal_takes_it_out_and_is_not_doubled() {
    for cancel in [false, true] {
        let mut fx = Flow::new();
        let vocal = fx.analyzed_vocal(1);
        fx.karaoke(100);
        assert!(fx.waiting(vocal));

        assert!(fx.session.start_vocal_alignment(vocal).is_some());
        assert!(!fx.waiting(vocal), "{cancel}");
        if cancel {
            fx.cancel(JobKind::AlignVocal);
            fx.wait_gone(JobKind::AlignVocal);
        }
        fx.finish_judgement();
        fx.finish_searches();

        assert_eq!(fx.searches(), 1, "{cancel}");
    }
}

// ---- 設定と終了 ----

#[test]
fn without_auto_analyze_no_vocal_waits() {
    let mut fx = Flow::with(|session_config| session_config.auto_analyze = false);
    let vocal = fx.vocal(1);
    // 解析を手で始め、追加を戻して読み込み直すと、同じ番号の解析が動いたままになる
    fx.reanalyze_held(1, vocal);
    assert!(fx.session.undo());
    let again = fx.vocal(1);
    assert_eq!(again, vocal);
    assert!(fx.session.analysis_running(again));

    assert!(!fx.waiting(again));
    fx.karaoke(100);
    assert!(!fx.waiting(again));
    assert_eq!(fx.searches(), 0);
}

#[test]
fn closing_the_app_starts_no_search() {
    let (mut fx, _) = judged_karaoke();
    fx.start_judgement();
    let vocal = fx.analyzed_vocal(1);
    assert!(fx.waiting(vocal));

    fx.session.cancel_all_and_wait();
    fx.poll();

    assert_eq!(fx.searches(), 0);
    assert!(!fx.waiting(vocal));
}
