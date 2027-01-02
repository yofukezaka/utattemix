//! 分離の反映から始めるお手本の解析 (#493、feature doc f229) の T1〜T4。 分離は `FakeSeparator`、解析は
//! `GatedEstimator` で止める。 同期は止める口と `poll` で取り、時間では待たない。 期待値は literal。

use std::sync::Arc;
use std::time::Instant;

use vox_model::{NoteId, NoteMatch, Phrase, SourceHash, TrackId};
use vox_testkit::{SynthNote, note_sequence, wav_f32};

use crate::analysis_job_tests::{release_and_wait_idle, rows, wait_started};
use crate::analyze_job::AnalysisFailure;
use crate::separation_job_tests::{GPU_BYTES, Harness, remove_files_named, rig_with_separator};
use crate::test_doubles::separation::FakeSeparator;
use crate::test_estimator::GatedEstimator;
use crate::test_support::{WAIT_LIMIT, load_track, wait_idle};
use crate::{
    Cents, Command, JobKind, NoteMatchTarget, Pyin, Session, SessionConfig, SessionEvent,
    TrackRole, VocalAnalysis,
};

use vox_io::source_files::source_file_name;

// ---- 治具 ----

const VOCAL_ROW: &str = "song（ボーカル）";

/// 1 回目の分離のボーカルの音符の高さ (セント)。
const FIRST: [f64; 2] = [6000.0, 6400.0];
/// 2 回目の分離のボーカルの音符の高さ。
const SECOND: [f64; 2] = [6700.0, 7100.0];

/// 44100 Hz の 2 つの音符。 間が 0.3 秒あるので、別のフレーズになる。
fn voice(cents: [f64; 2]) -> Vec<f32> {
    note_sequence(
        44100,
        1.3,
        &[
            SynthNote {
                start: 0.1,
                end: 0.5,
                cents: cents[0],
            },
            SynthNote {
                start: 0.8,
                end: 1.2,
                cents: cents[1],
            },
        ],
    )
}

/// 解析を止める推定器を差し込んだ、オリジナル音源 `song.wav` のある `Harness`。 分離のボーカルは `FIRST` の声。
struct Fixture {
    h: Harness,
    gate: Arc<GatedEstimator>,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::with_automatic_analysis(true)
    }

    fn with_automatic_analysis(auto_analyze: bool) -> Fixture {
        let separator = FakeSeparator::with_gpu(GPU_BYTES);
        separator.set_vocals(voice(FIRST));
        let gate = GatedEstimator::new(Pyin::new());
        let estimator = gate.clone();
        let h = Harness::configured(separator, |config: &mut SessionConfig| {
            config.auto_analyze = auto_analyze;
            config.analysis_estimator = Some(estimator);
        });
        Fixture { h, gate }
    }

    fn session(&mut self) -> &mut Session {
        self.h.session()
    }

    /// 分離して、結果が反映されるまで `poll` する。 解析は待たない。
    #[track_caller]
    fn separate(&mut self) -> Vec<SessionEvent> {
        self.h.start();
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut events = Vec::new();
        while self.session().separation_status().is_some() {
            events.extend(self.session().poll());
            assert!(Instant::now() < deadline, "分離が終わらない");
            std::thread::yield_now();
        }
        events
    }

    /// 止めた推定器を放し、ジョブが終わるまで待つ。
    fn release(&mut self) -> Vec<SessionEvent> {
        release_and_wait_idle(&self.gate, self.h.session())
    }

    /// `FIRST` の声で分離して、解析まで終える。
    #[track_caller]
    fn separate_and_analyze(&mut self) {
        assert_eq!(self.separate(), []);
        assert_eq!(self.release(), []);
    }

    /// 推定器を止めて、`SECOND` の声で分離し直す。 解析は待たない。
    #[track_caller]
    fn separate_again(&mut self) {
        self.gate.hold();
        self.h.separator.set_vocals(voice(SECOND));
        assert_eq!(self.separate(), []);
    }

    fn id_of(&mut self, index: usize) -> TrackId {
        self.session().committed_document().tracks()[index].id
    }

    fn source_of(&mut self, index: usize) -> SourceHash {
        self.session().committed_document().tracks()[index].source
    }

    fn started(&mut self) -> usize {
        self.session().started_job_count_for_test(JobKind::Analyze)
    }

    #[track_caller]
    fn wait_delivered(&mut self, count: usize) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session().delivered_job_count_for_test() < count {
            assert!(Instant::now() < deadline, "結果が {count} 件に届かない");
            std::thread::yield_now();
        }
    }
}

/// 最後に commit した版の、`index` 番目のトラックの解析結果。
fn analysis_of(session: &Session, index: usize) -> Option<VocalAnalysis> {
    session.committed_document().tracks()[index]
        .analysis
        .clone()
}

/// 最後に commit した版の、`index` 番目のトラックの、あるはずの解析結果。
#[track_caller]
fn analyzed(session: &Session, index: usize) -> VocalAnalysis {
    let analysis = analysis_of(session, index);
    assert!(analysis.is_some(), "解析結果がある");
    analysis.unwrap()
}

/// 最後に commit した版の、`index` 番目のトラックの音符の高さが、それぞれ `expected` の ± 20 セントにある。
#[track_caller]
fn assert_pitches(session: &Session, index: usize, expected: &[f64]) {
    let analysis = analyzed(session, index);
    let found: Vec<f64> = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| note.center.base.0)
        .collect();
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for (found_cents, expected_cents) in found.iter().zip(expected) {
        assert!((found_cents - expected_cents).abs() <= 20.0, "{found:?}");
    }
}

/// 最後に commit した版の、`index` 番目のトラックの手の対応の行。
fn rows_of(session: &Session, index: usize) -> Vec<NoteMatch> {
    session.committed_document().tracks()[index]
        .note_matches
        .rows()
        .to_vec()
}

fn analyze_row(name: &str) -> (JobKind, String) {
    (JobKind::Analyze, name.to_string())
}

// ---- T1: 分離の後に始める ----

#[test]
fn t1_the_analysis_starts_after_the_separation_without_a_cover_vocal() {
    let mut fx = Fixture::new();
    let history = fx.session().history_len();

    assert_eq!(fx.separate(), []);

    assert_eq!(rows(fx.session()), [analyze_row(VOCAL_ROW)]);
    assert_eq!(fx.session().history_len(), history + 1);
    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &FIRST);
    assert_eq!(fx.session().history_len(), history + 2);
}

#[test]
fn t1_a_separation_that_ends_during_a_drag_starts_the_analysis_after_the_commit() {
    let mut fx = Fixture::new();
    let hold = fx.h.separator.hold_separation_at(0.5);
    fx.h.start();
    hold.wait_arrived();
    let track = fx.h.original;
    assert!(fx.session().begin_transaction());
    fx.session()
        .update_transaction(Command::SetVolume { track, db: -6.0 });
    hold.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while fx
        .session()
        .running_job_kinds_for_test()
        .contains(&JobKind::SeparateVocals)
    {
        fx.session().poll();
        assert!(Instant::now() < deadline, "分離が終わらない");
        std::thread::yield_now();
    }
    assert_eq!(fx.started(), 0);

    assert!(fx.session().commit_transaction());

    assert_eq!(fx.started(), 1);
    assert_eq!(rows(fx.session()), [analyze_row(VOCAL_ROW)]);
    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &FIRST);
}

#[test]
fn t1_nothing_starts_when_the_automatic_analysis_is_off() {
    let mut fx = Fixture::with_automatic_analysis(false);
    fx.gate.release();

    assert_eq!(fx.separate(), []);

    assert_eq!(fx.session().document().tracks().len(), 3);
    assert_eq!(fx.started(), 0);
}

#[test]
fn the_old_analysis_is_cancelled_even_when_the_automatic_analysis_is_off() {
    let mut fx = Fixture::with_automatic_analysis(false);
    assert_eq!(fx.separate(), []);
    let vocal = fx.id_of(1);
    assert!(fx.session().start_analysis(vocal).is_some());
    wait_started(&fx.gate);

    fx.h.separator.set_vocals(voice(SECOND));
    assert_eq!(fx.separate(), []);

    assert_eq!(fx.session().active_analyses_for_test(), []);
    assert_eq!(fx.started(), 1);
    assert_eq!(fx.release(), []);
    assert_eq!(analysis_of(fx.session(), 1), None);
}

// ---- T2: 元に戻す ----

#[test]
fn t2_the_first_undo_removes_the_notes_and_the_second_the_tracks() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    assert_eq!(fx.started(), 1);

    assert!(fx.session().undo());
    assert_eq!(fx.session().document().tracks().len(), 3);
    assert_eq!(analysis_of(fx.session(), 1), None);
    assert_eq!(fx.started(), 1);

    assert!(fx.session().undo());
    assert_eq!(fx.session().document().tracks().len(), 1);
    assert_eq!(fx.started(), 1);

    assert!(fx.session().redo());
    assert_eq!(fx.session().document().tracks().len(), 3);
    assert_eq!(analysis_of(fx.session(), 1), None);
    assert!(fx.session().redo());
    assert_pitches(fx.session(), 1, &FIRST);
    assert_eq!(fx.started(), 1);
}

// ---- T3: 分離し直す ----

#[test]
fn t3_separating_again_keeps_the_old_notes_until_the_new_result() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    // 1 つ目のフレーズの音符を手で直した版にする (お手本の音符を直すコマンドはまだない)
    let vocal = fx.id_of(1);
    let mut analysis = analyzed(fx.session(), 1);
    assert_eq!(analysis.phrases.len(), 2);
    let mut notes = analysis.phrases[0].notes().to_vec();
    notes[0].center.manual = Some(Cents(6100.0));
    analysis.phrases[0] = Arc::new(Phrase::new(notes).expect("フレーズを作れる"));
    let edited = fx
        .session()
        .committed_document()
        .with_track_analysis(vocal, Some(analysis.clone()))
        .expect("解析結果を替えられる");
    fx.session().push_version_for_test(edited);

    fx.separate_again();

    assert_eq!(analysis_of(fx.session(), 1), Some(analysis.clone()));
    assert_eq!(fx.release(), []);
    let after = analyzed(fx.session(), 1);
    assert_eq!(after.phrases.len(), 2);
    assert_eq!(after.phrases[0], analysis.phrases[0]);
    assert_pitches(fx.session(), 1, &[6000.0, 7100.0]);
}

#[test]
fn t3_separating_again_keeps_the_matched_note_of_the_reference_and_the_row() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    load_track(
        &mut fx.h.auto.rig.session,
        &fx.h.auto.rig.tmp,
        TrackRole::CoverVocal,
        "cover.wav",
        &wav_f32(1, 44100, &voice([5500.0, 5900.0])),
    );
    assert_eq!(wait_idle(fx.session()), []);
    let (reference, cover) = (fx.id_of(1), fx.id_of(3));
    let old = analyzed(fx.session(), 1);
    assert_eq!(old.phrases.len(), 2);
    assert!(fx.session().apply(Command::SetNoteMatches {
        track: cover,
        notes: vec![NoteId(1)],
        target: NoteMatchTarget::Partners(vec![NoteId(1)]),
    }));
    let row = [NoteMatch {
        note: NoteId(1),
        reference,
        partners: vec![NoteId(1)],
    }];

    fx.separate_again();

    assert_eq!(rows_of(fx.session(), 3), row);
    assert_eq!(fx.release(), []);
    let after = analyzed(fx.session(), 1);
    assert_eq!(after.phrases.len(), 2);
    assert_eq!(after.phrases[0], old.phrases[0]);
    assert_pitches(fx.session(), 1, &[6000.0, 7100.0]);
    assert_eq!(rows_of(fx.session(), 3), row);
}

#[test]
fn t3_every_replaced_track_is_analyzed_and_a_prepared_one_is_not() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    // 前の結果の音源をもう 1 本と、別に用意した 1 本
    let source = fx.source_of(1);
    let path = fx.session().registry().get(&source).unwrap().path.clone();
    let vocals = std::fs::read(path).unwrap();
    let prepared = wav_f32(1, 44100, &voice([5500.0, 5900.0]));
    for (name, bytes) in [("copy.wav", &vocals), ("prepared.wav", &prepared)] {
        load_track(
            &mut fx.h.auto.rig.session,
            &fx.h.auto.rig.tmp,
            TrackRole::OriginalVocal,
            name,
            bytes,
        );
        assert_eq!(wait_idle(fx.session()), []);
    }
    assert_eq!(fx.source_of(3), source);
    let prepared_analysis = analysis_of(fx.session(), 4);
    assert!(prepared_analysis.is_some());
    let started = fx.started();

    fx.separate_again();

    assert_eq!(
        rows(fx.session()),
        [analyze_row(VOCAL_ROW), analyze_row("copy")]
    );
    assert_eq!(fx.started(), started + 2);
    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &SECOND);
    assert_pitches(fx.session(), 3, &SECOND);
    assert_eq!(analysis_of(fx.session(), 4), prepared_analysis);
}

// ---- T4: 前の解析と新しい解析 ----

#[test]
fn t4_the_analysis_of_the_replaced_source_is_dropped() {
    // 1 回目の解析を止めたまま、2 回目の分離が終わる
    let mut fx = Fixture::new();
    assert_eq!(fx.separate(), []);
    wait_started(&fx.gate);
    let first = fx.session().active_analyses_for_test();
    assert_eq!(first.len(), 1);

    fx.h.separator.set_vocals(voice(SECOND));
    assert_eq!(fx.separate(), []);

    let second = fx.session().active_analyses_for_test();
    assert_eq!(second.len(), 1);
    assert_ne!(second, first);
    let vocal = fx.id_of(1);
    assert!(fx.session().analysis_running(vocal));
    let history = fx.session().history_len();
    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &SECOND);
    assert_eq!(fx.session().history_len(), history + 1);
}

#[test]
fn t4_a_delivered_result_of_the_replaced_source_is_dropped() {
    // 1 回目の解析の結果は、分離の結果より後に届く。 どちらも `poll` していないうちに両方が届いた状態を作る
    let mut fx = Fixture::new();
    fx.gate.set_late(true);
    assert_eq!(fx.separate(), []);
    let deadline = Instant::now() + WAIT_LIMIT;
    while !fx.gate.inner_done() {
        assert!(Instant::now() < deadline, "推定器が推定を終えない");
        std::thread::yield_now();
    }
    fx.h.separator.set_vocals(voice(SECOND));
    fx.h.start();
    fx.wait_delivered(1);
    fx.gate.release();
    fx.wait_delivered(2);
    fx.gate.set_late(false);
    fx.gate.hold();
    let history = fx.session().history_len();

    assert_eq!(fx.session().poll(), []);

    assert_eq!(fx.session().history_len(), history + 1);
    assert_eq!(analysis_of(fx.session(), 1), None);
    assert_eq!(fx.session().active_analyses_for_test().len(), 1);
    let vocal = fx.id_of(1);
    assert!(fx.session().analysis_running(vocal));
    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &SECOND);
    assert_eq!(fx.session().history_len(), history + 2);
}

#[test]
fn t4_undo_during_the_new_analysis_keeps_it_and_redo_before_the_end_applies_it() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    fx.separate_again();
    assert_eq!(fx.started(), 2);

    assert!(fx.session().undo());
    assert_eq!(fx.session().active_analyses_for_test().len(), 1);
    assert!(fx.session().redo());

    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &SECOND);
}

#[test]
fn t4_ending_while_undone_drops_it_and_redo_leaves_the_new_source_with_the_old_notes() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    let old_source = fx.source_of(1);
    let old = analysis_of(fx.session(), 1);
    fx.separate_again();
    let new_source = fx.source_of(1);
    assert_ne!(new_source, old_source);
    assert_eq!(fx.started(), 2);

    assert!(fx.session().undo());
    assert_eq!(fx.release(), []);
    assert_eq!(fx.source_of(1), old_source);
    assert_eq!(analysis_of(fx.session(), 1), old);

    assert!(fx.session().redo());
    assert_eq!(fx.source_of(1), new_source);
    assert_eq!(analysis_of(fx.session(), 1), old);
    let vocal = fx.id_of(1);
    assert!(fx.session().can_start_analysis(vocal));
    assert!(fx.session().start_analysis(vocal).is_some());
    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &SECOND);
}

#[test]
fn t4_an_edit_after_undo_drops_the_new_result() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    let old_source = fx.source_of(1);
    let old = analysis_of(fx.session(), 1);
    fx.separate_again();
    assert_eq!(fx.started(), 2);

    assert!(fx.session().undo());
    let track = fx.id_of(1);
    assert!(fx.session().apply(Command::SetName {
        track,
        name: "renamed".to_string(),
    }));

    assert_eq!(fx.release(), []);
    assert_eq!(fx.source_of(1), old_source);
    assert_eq!(analysis_of(fx.session(), 1), old);
    assert!(!fx.session().can_redo());
}

#[test]
fn t4_a_cancelled_or_failed_new_analysis_keeps_the_old_notes() {
    for failed in [false, true] {
        let mut fx = Fixture::new();
        fx.separate_and_analyze();
        let old = analysis_of(fx.session(), 1);
        fx.gate.hold();
        fx.gate.set_panic(failed);
        fx.h.separator.set_vocals(voice(SECOND));
        let mut events = fx.separate();
        if !failed {
            let jobs = fx.session().jobs();
            assert_eq!(jobs.len(), 1);
            assert_eq!(jobs[0].kind, JobKind::Analyze);
            fx.session().cancel_job(jobs[0].id);
        }
        events.extend(wait_idle(fx.session()));

        let expected = if failed {
            vec![SessionEvent::AnalysisFailed {
                role: TrackRole::OriginalVocal,
                track_name: VOCAL_ROW.to_string(),
                failure: AnalysisFailure::Internal,
            }]
        } else {
            Vec::new()
        };
        assert_eq!(events, expected, "{failed}");
        assert_eq!(analysis_of(fx.session(), 1), old, "{failed}");

        fx.gate.set_panic(false);
        let vocal = fx.id_of(1);
        assert!(fx.session().start_analysis(vocal).is_some(), "{failed}");
        assert_eq!(fx.release(), [], "{failed}");
        assert_pitches(fx.session(), 1, &SECOND);
    }
}

#[test]
fn t4_the_same_result_starts_only_an_unanalyzed_track() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    assert_eq!(fx.started(), 1);

    // 解析済み
    fx.separate_and_analyze();
    assert_eq!(fx.started(), 1);

    // 未解析に戻してから
    assert!(fx.session().undo());
    assert_eq!(analysis_of(fx.session(), 1), None);
    fx.separate_and_analyze();
    assert_eq!(fx.started(), 2);
    assert_pitches(fx.session(), 1, &FIRST);

    // 参照切れにした結果を直す。 解析済みと未解析の両方
    for was_analyzed in [true, false] {
        let mut fx = Fixture::new();
        fx.separate_and_analyze();
        if !was_analyzed {
            assert!(fx.session().undo());
        }
        fx.h.auto.rig.save(&fx.h.auto.rig.dir("m"));
        let project = fx.h.auto.rig.dir("m.voxproj");
        let results: Vec<SourceHash> = [1, 2].map(|index| fx.source_of(index)).to_vec();
        assert!(fx.session().new_project());
        for hash in &results {
            remove_files_named(fx.h.auto.rig.tmp.path(), &source_file_name(hash));
        }
        fx.h.auto.rig.open(&project);
        for hash in &results {
            assert!(fx.session().registry().missing(hash).is_some());
        }
        let started = fx.started();

        fx.separate_and_analyze();

        assert_eq!(
            fx.started(),
            started + usize::from(!was_analyzed),
            "{was_analyzed}"
        );
        assert_pitches(fx.session(), 1, &FIRST);
    }
}

// ---- 動いている解析と、保存 ----

#[test]
fn separating_again_after_undo_joins_the_running_analysis() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    fx.separate_again();
    assert_eq!(fx.started(), 2);
    assert!(fx.session().undo());

    assert_eq!(fx.separate(), []);

    assert_eq!(fx.started(), 2);
    assert_eq!(fx.session().active_analyses_for_test().len(), 1);
    assert_eq!(fx.release(), []);
    assert_pitches(fx.session(), 1, &SECOND);
}

#[test]
fn the_new_source_and_the_old_notes_can_be_saved_and_reopened() {
    let mut fx = Fixture::new();
    fx.separate_and_analyze();
    let old = analysis_of(fx.session(), 1);
    fx.separate_again();
    assert_eq!(fx.started(), 2);
    let new_source = fx.source_of(1);
    fx.h.auto.rig.save(&fx.h.auto.rig.dir("m"));
    let project = fx.h.auto.rig.dir("m.voxproj");

    let gate = GatedEstimator::new(Pyin::new());
    let mut other = rig_with_separator(&fx.h.separator, |config| {
        config.auto_analyze = true;
        config.analysis_estimator = Some(gate.clone());
    });
    other.open(&project);

    assert_eq!(other.session.document().tracks()[1].source, new_source);
    assert_eq!(analysis_of(&other.session, 1), old);
    assert_eq!(
        other.session.started_job_count_for_test(JobKind::Analyze),
        0
    );
}
