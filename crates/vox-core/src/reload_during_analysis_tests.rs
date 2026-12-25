//! 解析中の読み込み直し (f178) のテスト。 解析は音源の大きさ (最初のサンプル) ごとに止め、A は `voice(1, 1)`、
//! B は `voice(2, 2)`、C は `voice(3, 3)` とする。 止める解析は、中に入ってから次のジョブを始める。 同期は条件変数と
//! `poll` で取り、時間では待たない。 期待値は literal。

use vox_testkit::{SynthNote, note_sequence, wav_pcm16};

use crate::vocal_alignment_flow_tests::{Flow, assert_searched_once};
use crate::{JobId, JobKind, SessionEvent, TrackId, TrackRole};

// ---- 治具 ----

/// 48000 Hz のモノラル 16-bit の歌声の WAV。 `notes` 個 (3 個まで) の音符を持ち、最初のサンプルは `level`
/// (`LevelEstimator` が見分ける)。
fn voice(level: i16, notes: usize) -> Vec<u8> {
    const PITCHES: [f64; 3] = [6900.0, 7100.0, 6700.0];
    let sung: Vec<SynthNote> = PITCHES[..notes]
        .iter()
        .enumerate()
        .map(|(index, &cents)| {
            let start = 0.1 + 0.4 * index as f64;
            SynthNote {
                start,
                end: start + 0.3,
                cents,
            }
        })
        .collect();
    let mut samples: Vec<i16> = note_sequence(48000, 0.1 + 0.4 * notes as f64, &sung)
        .iter()
        .map(|&sample| (sample * 32767.0).round() as i16)
        .collect();
    samples[0] = level;
    wav_pcm16(1, 48000, &samples)
}

/// 止めるジョブ (解析と判定) が同時に 3 つになるので、コアの少ない環境でもワーカープールを 4 スレッドにする。
fn with_threads(mut fx: Flow) -> Flow {
    fx.session.set_worker_threads_for_test(4);
    fx
}

fn flow() -> Flow {
    with_threads(Flow::new())
}

/// `voice(level, notes)` を歌ってみたボーカルとして読み込む。 解析は待たない。
fn load_vocal(fx: &mut Flow, level: i16, notes: usize) -> TrackId {
    let name = format!("v{level}.wav");
    fx.load(TrackRole::CoverVocal, &name, &voice(level, notes))
        .expect("加わる")
}

/// `voice(level, notes)` を解析を止めて読み込み、解析が中に入るのを待つ。
fn held(fx: &mut Flow, level: i16, notes: usize) -> TrackId {
    fx.estimator.hold(level);
    let before = fx.estimator.entered(level);
    let id = load_vocal(fx, level, notes);
    fx.sync_analysis(level, before + 1);
    id
}

/// カラオケを読み込む。 `same_file` なら A と同じファイル。 判定は止めたまま、中に入るのを待つ。
fn load_karaoke(fx: &mut Flow, same_file: bool) -> TrackId {
    if !same_file {
        return fx.karaoke(100);
    }
    let id = fx
        .load(TrackRole::Karaoke, "same.wav", &voice(1, 1))
        .expect("加わる");
    fx.sync_judge();
    id
}

/// 動いている (キャンセルを要求していない) 解析のジョブ (始めた順)。
fn active(fx: &Flow) -> Vec<JobId> {
    fx.session.active_analyses_for_test()
}

/// 動いている解析のジョブが 1 つだけであることを確かめて返す。
fn only_active(fx: &Flow) -> JobId {
    let running = active(fx);
    assert_eq!(running.len(), 1, "動いている解析は 1 つ: {running:?}");
    running[0]
}

/// ステータス表示の解析の行 (始めた順。 キャンセルを要求して、止まるのを待っているものを含む)。
fn rows(session: &crate::Session) -> Vec<JobId> {
    session
        .jobs()
        .into_iter()
        .filter(|job| job.kind == JobKind::Analyze)
        .map(|job| job.id)
        .collect()
}

/// これまでに始めた解析の数。
fn started(fx: &Flow) -> usize {
    fx.session.started_job_count_for_test(JobKind::Analyze)
}

/// これまでに知らせた解析の失敗の数。
fn failures(fx: &Flow) -> usize {
    fx.events
        .iter()
        .filter(|event| matches!(event, SessionEvent::AnalysisFailed { .. }))
        .count()
}

/// 最後に commit した版のトラック `id` の音符の数。 解析結果がなければ `None`。
fn note_count(fx: &Flow, id: TrackId) -> Option<usize> {
    let document = fx.session.committed_document();
    let track = document.tracks().iter().find(|track| track.id == id);
    let analysis = track.expect("トラックがある").analysis.as_ref()?;
    Some(
        analysis
            .phrases
            .iter()
            .map(|phrase| phrase.notes().len())
            .sum(),
    )
}

/// トラック `id` の解析の見え方 (動いているか、進み具合、書き出しの「解析の途中」)。
fn shown(fx: &Flow, id: TrackId) -> (bool, Option<u8>, Vec<TrackId>) {
    (
        fx.session.analysis_running(id),
        fx.session.analysis_percent(id),
        fx.session.analyzing_export_tracks(),
    )
}

// ---- R1・R2: 新しいボーカルの解析がすぐに始まる ----

#[test]
fn r1_r2_the_new_vocal_is_analyzed_while_the_old_job_is_still_stopping() {
    let mut fx = flow();
    fx.estimator.ignore_cancel(1);
    let a = held(&mut fx, 1, 1);
    assert_eq!(a, TrackId(1));
    let job_a = only_active(&fx);
    assert!(fx.session.undo());

    fx.estimator.hold(2);
    let b = load_vocal(&mut fx, 2, 2);

    assert_eq!(b, TrackId(1));
    let job_b = only_active(&fx);
    assert_ne!(job_b, job_a);
    // A の行は、止まるまで残る
    assert_eq!(rows(&fx.session), vec![job_a, job_b]);
    fx.sync_analysis(2, 1);
    fx.release_analysis(2, b);
    assert_eq!(rows(&fx.session), vec![job_a]);
    assert_eq!(note_count(&fx, b), Some(2));
    assert_eq!(fx.session.history_len(), 2);

    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);

    assert_eq!(note_count(&fx, b), Some(2));
    assert_eq!(fx.session.history_len(), 2);
    assert_eq!(failures(&fx), 0);
}

#[test]
fn r2_a_cancelled_job_that_fails_is_not_reported() {
    let mut fx = flow();
    fx.estimator.ignore_cancel(1);
    held(&mut fx, 1, 1);
    assert!(fx.session.undo());
    let b = load_vocal(&mut fx, 2, 2);

    fx.estimator.fail(1);
    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);

    assert_eq!(failures(&fx), 0);
    assert_eq!(note_count(&fx, b), Some(2));
}

#[test]
fn r1_the_old_job_ending_before_the_new_track_is_added_changes_nothing() {
    let mut fx = flow();
    held(&mut fx, 1, 1);
    assert!(fx.session.undo());

    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);

    assert_eq!(fx.session.history_len(), 0);
    assert_eq!(failures(&fx), 0);
    let b = load_vocal(&mut fx, 2, 2);
    fx.wait_analyzed(b);
    assert_eq!(note_count(&fx, b), Some(2));
}

// ---- R3: 不要になった解析は、すべてキャンセルする ----

#[test]
fn r3_every_unreachable_job_is_cancelled() {
    let mut fx = flow();
    assert_eq!(held(&mut fx, 1, 1), TrackId(1));
    assert_eq!(held(&mut fx, 2, 2), TrackId(2));
    let old = active(&fx);
    assert_eq!(old.len(), 2);
    assert!(fx.session.undo());
    assert!(fx.session.undo());

    fx.estimator.hold(3);
    let c = load_vocal(&mut fx, 3, 3);

    assert_eq!(c, TrackId(1));
    let job_c = only_active(&fx);
    assert!(!old.contains(&job_c), "{old:?} {job_c:?}");
    fx.sync_analysis(3, 1);
    fx.wait_until("キャンセルした行が消えない", |session| {
        rows(session) == vec![job_c]
    });
    fx.release_analysis(3, c);
    assert_eq!(note_count(&fx, c), Some(3));
}

#[test]
fn r3_a_job_is_cancelled_after_a_karaoke_took_its_track_id() {
    for same_file in [false, true] {
        let mut fx = flow();
        held(&mut fx, 1, 1);
        let job_a = only_active(&fx);
        assert!(fx.session.undo());
        assert_eq!(load_karaoke(&mut fx, same_file), TrackId(1));
        // カラオケを加えただけでは、キャンセルしない
        assert_eq!(active(&fx), vec![job_a], "same_file: {same_file}");

        fx.estimator.hold(2);
        let b = load_vocal(&mut fx, 2, 2);

        assert_eq!(b, TrackId(2));
        let job_b = only_active(&fx);
        assert_ne!(job_b, job_a, "same_file: {same_file}");
        fx.sync_analysis(2, 1);
        fx.release_analysis(2, b);
        fx.wait_gone(JobKind::Analyze);
        assert_eq!(note_count(&fx, b), Some(2));
    }
}

// ---- R4: 今あるボーカルと、戻せるボーカルの解析は続ける ----

/// A の解析を止めた状態を作る方法。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kept {
    Present,
    Reanalysis,
    Removed,
}

#[test]
fn r4_jobs_of_present_and_restorable_vocals_go_on() {
    for kept in [Kept::Present, Kept::Reanalysis, Kept::Removed] {
        let mut fx = flow();
        if kept == Kept::Reanalysis {
            let a = load_vocal(&mut fx, 1, 1);
            fx.wait_analyzed(a);
            fx.estimator.hold(1);
            assert!(fx.session.start_analysis(a).is_some());
            fx.sync_analysis(1, 2);
        } else {
            let a = held(&mut fx, 1, 1);
            if kept == Kept::Removed {
                fx.remove(a);
            }
        }
        let job_a = only_active(&fx);
        let before = started(&fx);

        load_vocal(&mut fx, 2, 2);

        assert_eq!(started(&fx), before + 1, "{kept:?}");
        assert!(active(&fx).contains(&job_a), "{kept:?}");
        fx.estimator.release(1);
        fx.wait_gone(JobKind::Analyze);
    }
}

#[test]
fn r4_only_the_unreachable_job_is_cancelled_beside_a_removed_vocal() {
    let mut fx = flow();
    let a = held(&mut fx, 1, 1);
    let job_a = only_active(&fx);
    held(&mut fx, 3, 3);
    let job_c = active(&fx)[1];
    assert!(fx.session.undo());
    fx.remove(a);

    fx.estimator.hold(2);
    let b = load_vocal(&mut fx, 2, 2);

    let running = active(&fx);
    assert_eq!(running.len(), 2, "{running:?}");
    assert_eq!(running[0], job_a);
    assert!(
        !running.contains(&job_c),
        "C の解析が動いている: {running:?} {job_c:?}"
    );
    fx.sync_analysis(2, 1);
    fx.release_analysis(2, b);
    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);
    assert_eq!(note_count(&fx, b), Some(2));
}

#[test]
fn r4_the_same_file_on_two_tracks_is_told_apart() {
    let mut fx = flow();
    assert_eq!(held(&mut fx, 1, 1), TrackId(1));
    assert_eq!(held(&mut fx, 1, 1), TrackId(2));
    let both = active(&fx);
    assert_eq!(both.len(), 2);
    assert!(fx.session.undo());

    fx.estimator.hold(2);
    let b = load_vocal(&mut fx, 2, 2);

    assert_eq!(b, TrackId(2));
    let running = active(&fx);
    assert_eq!(running.len(), 2, "{running:?}");
    assert_eq!(running[0], both[0]);
    assert!(
        !running.contains(&both[1]),
        "2 本目の解析が動いている: {running:?} {both:?}"
    );
    fx.sync_analysis(2, 1);
    fx.release_analysis(2, b);
    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);
    assert_eq!(note_count(&fx, TrackId(1)), Some(1));
    assert_eq!(note_count(&fx, b), Some(2));
}

// ---- R5: 元に戻しただけなら続ける ----

#[test]
fn r5_undo_alone_keeps_the_job_and_redo_uses_its_result() {
    let mut fx = flow();
    let a = held(&mut fx, 1, 1);
    let job_a = only_active(&fx);

    assert!(fx.session.undo());

    assert_eq!(active(&fx), vec![job_a]);
    assert!(fx.session.redo());
    assert!(fx.session.analysis_running(a));
    fx.release_analysis(1, a);
    assert_eq!(note_count(&fx, a), Some(1));
    assert_eq!(started(&fx), 1);
}

#[test]
fn r5_loading_failing_or_cancelling_the_next_vocal_keeps_the_job() {
    let mut fx = flow();
    let a = held(&mut fx, 1, 1);
    let job_a = only_active(&fx);
    assert!(fx.session.undo());

    // B の読み込みを始めて、`poll` する前
    let path = fx.tmp.write("v2.wav", &voice(2, 2));
    let loading = fx.session.start_load(TrackRole::CoverVocal, path);
    assert_eq!(active(&fx), vec![job_a]);
    assert!(fx.session.can_redo());

    // その読み込みをキャンセルした後
    fx.session.cancel_job(loading);
    fx.wait_gone(JobKind::Load);
    assert_eq!(fx.session.history_len(), 0);
    assert_eq!(active(&fx), vec![job_a]);
    assert!(fx.session.can_redo());

    // 読めないファイルで失敗した後
    let broken = fx.load(TrackRole::CoverVocal, "broken.wav", b"not audio");
    assert_eq!(broken, None);
    assert!(
        fx.events
            .iter()
            .any(|event| matches!(event, SessionEvent::LoadFailed(_)))
    );
    assert_eq!(active(&fx), vec![job_a]);

    assert!(fx.session.redo());
    fx.release_analysis(1, a);
    assert_eq!(note_count(&fx, a), Some(1));
    assert_eq!(started(&fx), 1);
}

// ---- R6: 同じファイルなら、動いている解析を使う ----

#[test]
fn r6_reloading_the_same_content_uses_the_running_job() {
    let mut fx = flow();
    let a = held(&mut fx, 1, 1);
    let job_a = only_active(&fx);
    assert!(fx.session.undo());

    let again = fx.load(TrackRole::CoverVocal, "other-name.wav", &voice(1, 1));

    assert_eq!(again, Some(a));
    assert_eq!(active(&fx), vec![job_a]);
    assert_eq!(fx.session.start_analysis(a), None);
    assert_eq!(started(&fx), 1);
    fx.release_analysis(1, a);
    assert_eq!(note_count(&fx, a), Some(1));
    assert_eq!(started(&fx), 1);
}

#[test]
fn r6_reloading_two_vocals_in_order_uses_both_jobs() {
    let mut fx = flow();
    let a = held(&mut fx, 1, 1);
    let b = held(&mut fx, 2, 2);
    let both = active(&fx);
    assert_eq!(both.len(), 2);
    assert!(fx.session.undo());
    assert!(fx.session.undo());

    assert_eq!(load_vocal(&mut fx, 1, 1), a);
    assert_eq!(active(&fx), both);
    assert_eq!(load_vocal(&mut fx, 2, 2), b);
    assert_eq!(active(&fx), both);

    assert_eq!(started(&fx), 2);
    fx.estimator.release(1);
    fx.estimator.release(2);
    fx.wait_gone(JobKind::Analyze);
    assert_eq!(note_count(&fx, a), Some(1));
    assert_eq!(note_count(&fx, b), Some(2));
}

#[test]
fn r6_a_cancelled_job_is_not_reused() {
    let mut fx = flow();
    // キャンセルした A のジョブが、止まりきらない間に読み込み直す
    fx.estimator.ignore_cancel(1);
    held(&mut fx, 1, 1);
    let job_a = only_active(&fx);
    assert!(fx.session.undo());
    fx.estimator.hold(2);
    load_vocal(&mut fx, 2, 2);
    let job_b = only_active(&fx);
    assert_ne!(job_b, job_a);
    fx.sync_analysis(2, 1);
    assert!(fx.session.undo());

    let a = load_vocal(&mut fx, 1, 1);

    assert_eq!(a, TrackId(1));
    let job_again = only_active(&fx);
    assert!(
        job_again != job_a && job_again != job_b,
        "A の新しい解析がない: {job_a:?} {job_b:?} {job_again:?}"
    );
    fx.sync_analysis(1, 2);
    fx.estimator.release(2);
    fx.release_analysis(1, a);
    fx.wait_gone(JobKind::Analyze);
    assert_eq!(note_count(&fx, a), Some(1));
}

// ---- R7: 前のボーカルの解析は、ほかのトラックに出ない ----

#[test]
fn r7_a_vocal_with_the_same_track_id_does_not_show_the_old_job() {
    let mut fx = with_threads(Flow::with(|config| config.auto_analyze = false));
    fx.estimator.hold(1);
    let a = load_vocal(&mut fx, 1, 1);
    assert!(fx.session.start_analysis(a).is_some());
    fx.sync_analysis(1, 1);
    let job_a = only_active(&fx);
    assert_eq!(shown(&fx, a), (true, Some(0), vec![TrackId(1)]));
    assert!(!fx.session.can_start_analysis(a));
    assert!(fx.session.undo());

    let b = load_vocal(&mut fx, 2, 2);

    assert_eq!(b, a);
    assert_eq!(shown(&fx, b), (false, None, Vec::new()));
    assert!(fx.session.can_start_analysis(b));
    assert_eq!(active(&fx), vec![job_a]);
    assert!(fx.session.start_analysis(b).is_some());
    fx.wait_analyzed(b);
    assert_eq!(note_count(&fx, b), Some(2));
    fx.estimator.fail(1);
    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);
    assert_eq!(failures(&fx), 0);
    assert_eq!(note_count(&fx, b), Some(2));
}

#[test]
fn r7_a_karaoke_with_the_same_track_id_is_untouched_by_the_old_job() {
    for (same_file, fails) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("same_file: {same_file}, fails: {fails}");
        let mut fx = flow();
        held(&mut fx, 1, 1);
        assert!(fx.session.undo());
        let karaoke = load_karaoke(&mut fx, same_file);
        assert_eq!(karaoke, TrackId(1), "{case}");
        // 前の解析は出ない。 書き出しの「解析の途中」に出るのは、このカラオケ自身の判定のため
        assert!(fx.session.karaoke_analysis_percent().is_some(), "{case}");
        assert_eq!(
            shown(&fx, karaoke),
            (false, None, vec![TrackId(1)]),
            "{case}"
        );

        if fails {
            fx.estimator.fail(1);
        }
        fx.estimator.release(1);
        fx.wait_gone(JobKind::Analyze);

        assert_eq!(failures(&fx), 0, "{case}");
        assert_eq!(note_count(&fx, karaoke), None, "{case}");
        assert_eq!(fx.session.history_len(), 1, "{case}");
    }
}

#[test]
fn r7_the_failure_of_a_present_vocal_is_reported() {
    let mut fx = flow();
    held(&mut fx, 1, 1);

    fx.estimator.fail(1);
    fx.estimator.release(1);
    fx.wait_gone(JobKind::Analyze);

    assert_eq!(failures(&fx), 1);
}

// ---- R8: 歌い出しの位置も自動で合わせる ----

#[test]
fn r8_the_new_vocal_is_searched_once_after_its_analysis() {
    let mut fx = flow();
    fx.karaoke(100);
    fx.finish_judgement();
    assert!(fx.judged());
    fx.held_vocal(1);
    let job_a = only_active(&fx);
    assert!(fx.session.undo());

    fx.estimator.hold(2);
    let b = fx.vocal(2);

    assert_ne!(only_active(&fx), job_a);
    fx.sync_analysis(2, 1);
    assert!(fx.waiting(b));
    assert_eq!(fx.searches(), 0);
    fx.release_analysis(2, b);
    assert_searched_once(&mut fx, b);
}

// ---- R9: ドラッグの間に読み込みが終わる ----

#[test]
fn r9_a_load_finished_during_a_drag_takes_effect_on_release() {
    let mut fx = flow();
    held(&mut fx, 1, 1);
    let job_a = only_active(&fx);
    assert!(fx.session.undo());
    assert!(fx.session.begin_transaction());

    let during = fx.load(TrackRole::CoverVocal, "v2.wav", &voice(2, 2));

    assert_eq!(during, None);
    assert_eq!(active(&fx), vec![job_a]);
    assert_eq!(started(&fx), 1);
    fx.session.commit_transaction();
    let job_b = only_active(&fx);
    assert_ne!(job_b, job_a);
    fx.wait_gone(JobKind::Analyze);
    assert_eq!(note_count(&fx, TrackId(1)), Some(2));
}
