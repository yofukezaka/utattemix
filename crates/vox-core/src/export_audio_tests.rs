//! f144 (書き出しの音を作る計算) の、内容の写し取りと足りない音を作る処理のテスト (検証項目 M8・M9・M12 の用意)。
//!
//! `render_playback_tests` の `Rig` (3 つのフレーズを持つ歌ってみたボーカル) を使う。 版は、再生に知らせずに履歴に積むか
//! (`push`。 レンダリングが 1 つも済んでいない版になる)、`show` で再生に知らせる。 列の音は `column_audio` で並べて比べる。
//! 時間に頼るテスト (中止、プールの半分) は、門と通知で順を決め、時間は上限にだけ使う。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use vox_analysis::{AnalysisProgress, estimate_pitch_marks};
use vox_engine::{CompareRoute, TrackMix};
use vox_model::{
    AnalysisHash, FrameCount, FrameOffset, NoteId, Phrase, PitchMarks, Seconds, TrackId, TrackRole,
    VocalAnalysis,
};
use vox_render::{PhraseRenderInput, PsolaRenderer, RenderedSegment, VoiceRenderer};
use vox_testkit::{noise, wav_f32, wav_pcm16};

use crate::export_audio::{
    ExportAudio, ExportAudioError, ExportContent, MarkingError, MissingExportSources, run_in_pool,
    song_end,
};
use crate::null_tests::assert_bit_identical;
use crate::plan_elements::{PlanElement, PlanKind};
use crate::project_tests;
use crate::render_playback_tests::{
    PanickingRenderer, RATE, RecordingRenderer, Rig, analysis_frames_with, phrases_with, raise,
};
use crate::render_work::ElementKey;
use crate::test_support::{Capture, TempDir, WAIT_LIMIT, l1_wav, load_and_wait};
use crate::timed_playback_tests::{
    column_audio, count_calls, expected_timed, marked, moved_b, quantized, show_and_wait,
};
use crate::worker_pool::WorkerPool;
use crate::{Command, Session};

// ---- 治具 ----

/// 進み具合を記録し、中止を求められる進捗の口。
#[derive(Clone, Default)]
struct Recorder(Arc<RecorderState>);

#[derive(Default)]
struct RecorderState {
    reports: Mutex<Vec<f64>>,
    cancel: AtomicBool,
    /// 中止を確かめられた回数。
    polls: AtomicUsize,
}

impl Recorder {
    fn reports(&self) -> Vec<f64> {
        self.0.reports.lock().expect("ロック").clone()
    }

    fn cancel(&self) {
        self.0.cancel.store(true, Ordering::SeqCst);
    }

    fn polls(&self) -> usize {
        self.0.polls.load(Ordering::SeqCst)
    }
}

impl AnalysisProgress for Recorder {
    fn report(&self, fraction: f64) {
        self.0.reports.lock().expect("ロック").push(fraction);
    }

    fn is_cancelled(&self) -> bool {
        self.0.polls.fetch_add(1, Ordering::SeqCst);
        self.0.cancel.load(Ordering::SeqCst)
    }
}

/// 最初の `allowed` 回の確かめの後は、中止を求めている進捗の口。
struct CancelAfter {
    allowed: usize,
    polls: AtomicUsize,
}

impl AnalysisProgress for CancelAfter {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::SeqCst) >= self.allowed
    }
}

/// 3 種のうち、フレーズの要素で必ず panic し、呼ばれた数を数えるレンダラー。
#[derive(Default)]
struct CountingPanic(AtomicUsize);

impl VoiceRenderer for CountingPanic {
    fn method(&self) -> &'static str {
        "counting-panic-1"
    }

    fn render(&self, _input: &PhraseRenderInput<'_>) -> RenderedSegment {
        self.0.fetch_add(1, Ordering::SeqCst);
        panic!("レンダラーの panic (テスト)");
    }
}

/// `done` が真になるまで待つ (上限は `limit`)。
#[track_caller]
fn wait_for(what: &str, limit: Duration, done: impl Fn() -> bool) {
    let deadline = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < deadline, "{what} にならない");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// トラックごとの解析結果を `analysis` と `phrases_of(番号)` にした版を、再生に知らせずに履歴に積む。
pub(crate) fn push_tracks(rig: &mut Rig, analysis: AnalysisHash, per_track: &[Vec<Arc<Phrase>>]) {
    let session = &mut rig.loaded.session;
    let old = Arc::clone(session.committed_document());
    let mut new = (*old).clone();
    let covers = old
        .tracks()
        .iter()
        .filter(|track| track.role == TrackRole::CoverVocal);
    for (index, track) in covers.enumerate() {
        new = new
            .with_track_analysis(
                track.id,
                Some(VocalAnalysis {
                    frames: analysis,
                    phrases: per_track[index.min(per_track.len() - 1)].clone(),
                    next_note_id: NoteId(100),
                }),
            )
            .expect("トラックがある");
    }
    session.push_version_for_test(new);
}

/// すべての歌ってみたボーカルの解析結果を `phrases` にした版を、再生に知らせずに履歴に積む。
pub(crate) fn push(rig: &mut Rig, phrases: Vec<Arc<Phrase>>) {
    push_tracks(rig, rig.analysis, &[phrases]);
}

#[track_caller]
pub(crate) fn content_of(session: &Session) -> ExportContent {
    let content = session.export_content();
    assert_eq!(content.as_ref().err(), None, "内容を写し取れる");
    content.expect("内容")
}

#[track_caller]
pub(crate) fn render(content: ExportContent) -> ExportAudio {
    let audio = content.render(&Recorder::default());
    assert_eq!(audio.as_ref().err(), None, "書き出しの列を作れる");
    match audio {
        Ok(audio) => audio,
        Err(error) => unreachable!("直前で確かめた: {error:?}"),
    }
}

/// `count` 本の列のうち、`index` 番目の音。
#[track_caller]
fn column_of(audio: &ExportAudio, index: usize, count: usize) -> Vec<f32> {
    assert_eq!(audio.tracks.len(), count, "列の数");
    column_audio(&audio.tracks[index].segments)
}

/// 計画のレンダリングの要素のキー (並びの順)。
fn keys_of(plans: &[Option<Vec<PlanElement>>]) -> Vec<ElementKey> {
    plans
        .iter()
        .flatten()
        .flatten()
        .filter_map(|element| match &element.kind {
            PlanKind::Render { key, .. } => Some(ElementKey::clone(key)),
            _ => None,
        })
        .collect()
}

/// 別のスレッドで作り、結果 (列は捨てる) を返す口。
fn render_in_thread(
    content: ExportContent,
    recorder: Recorder,
) -> Receiver<Result<(), ExportAudioError>> {
    let (sender, receiver) = crossbeam_channel::unbounded();
    std::thread::spawn(move || {
        let result = content.render(&recorder).map(|_| ());
        let _ = sender.send(result);
    });
    receiver
}

/// 同じ音源の 2 本目の歌ってみたボーカルを読み込む。
fn add_second_cover(tmp: &TempDir, rig: &mut Rig) -> TrackId {
    load_and_wait(
        &mut rig.loaded.session,
        TrackRole::CoverVocal,
        &tmp.path().join("voice.wav"),
    );
    let tracks = rig.loaded.session.document().tracks();
    assert_eq!(tracks.len(), 2, "前提: 2 本");
    tracks[1].id
}

// ---- 計画 ----

#[test]
fn the_export_plan_has_the_keys_of_the_playback() {
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    let phrases = phrases_with(|note| raise(1, 100.0)(moved_b(1_200)(note)));
    rig.show(phrases);

    let mut content = content_of(&rig.loaded.session);
    let plans = content.plan(&Recorder::default());
    assert_eq!(plans.as_ref().err(), None);
    let keys = keys_of(&plans.unwrap_or_default());

    let playing = rig
        .loaded
        .session
        .playback()
        .planned_element_keys(rig.loaded.track);
    assert!(playing.len() >= 2, "前提: レンダリングの要素が複数");
    assert_eq!(keys.len(), playing.len(), "キーの数");
    assert!(keys == playing, "キーの並びが再生と同じ");
}

// ---- M8 ----

#[test]
fn m8_the_audio_is_the_same_with_and_without_finished_renders() {
    let phrases = phrases_with(|note| raise(1, 100.0)(moved_b(1_200)(note)));

    // すべてのジョブが終わった後
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    let calls = count_calls(&mut rig);
    show_and_wait(&mut rig, phrases.clone());
    let expected = expected_timed(&rig, &phrases);
    assert!(expected != rig.samples, "前提: 元の音と違う");
    let before = calls.counts();
    assert!(before.0 > 0, "前提: フレーズをレンダリングした");
    let content = content_of(&rig.loaded.session);
    assert_eq!(content.audible_tracks(), 1);
    let finished = column_of(&render(content), 0, 1);
    assert_eq!(calls.counts(), before, "レンダラーを呼ばない");
    assert_bit_identical(&finished, &expected, "ジョブが終わった後");

    // 1 つも終わっていないとき
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    let (renderer, gate) = RecordingRenderer::gated();
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.show(phrases);
    let content = content_of(&rig.loaded.session);
    assert!(content.finished.is_empty(), "前提: 結果がない");
    // 門を閉じ直せないので、捨てて開けたままにする
    drop(gate);
    let unfinished = column_of(&render(content), 0, 1);
    assert_bit_identical(&unfinished, &expected, "1 つも終わっていないとき");
    assert_bit_identical(&unfinished, &finished, "2 つの版");
}

#[test]
fn m8_missing_pitch_marks_are_estimated() {
    let phrases = phrases_with(raise(3, 100.0));

    // ピッチマークを入れない版
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    push(&mut rig, phrases.clone());
    let made = column_of(&render(content_of(&rig.loaded.session)), 0, 1);
    assert!(made != rig.samples, "前提: 元の音と違う");
    assert!(
        rig.loaded
            .session
            .pitch_marks(&rig.source, &rig.analysis)
            .is_none(),
        "セッションのピッチマークは増えない"
    );

    // 同じ音源と解析のピッチマークを求めて入れたセッション
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    let marks = estimate_pitch_marks(&rig.samples, RATE, &rig.frames, &Recorder::default())
        .expect("中止しない");
    let marks = PitchMarks::new(rig.source, rig.analysis, RATE, 1, marks).expect("狭義に増える");
    rig.loaded.session.insert_pitch_marks(marks);
    push(&mut rig, phrases);
    let expected = column_of(&render(content_of(&rig.loaded.session)), 0, 1);
    assert_bit_identical(&made, &expected, "ピッチマークを求めた列");
}

#[test]
fn m8_evicted_results_do_not_change_the_audio() {
    let phrases = phrases_with(raise(3, 100.0));

    // LRU にある結果: 写し取った後に追い出す
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    let calls = count_calls(&mut rig);
    show_and_wait(&mut rig, phrases.clone());
    // 再生が別の版に移った後は、結果は LRU にだけある
    show_and_wait(&mut rig, phrases_with(|note| note));
    push(&mut rig, phrases.clone());
    let expected = expected_timed(&rig, &phrases);
    let content = content_of(&rig.loaded.session);
    rig.loaded.session.set_render_cache_capacity_for_test(0);
    let made = column_of(&render(content), 0, 1);
    assert_bit_identical(&made, &expected, "LRU の結果");
    assert_eq!(calls.counts().0, 1, "写し取った結果を使う");

    // 使用中の結果: キャッシュに入らない
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    let calls = count_calls(&mut rig);
    rig.loaded.session.set_render_cache_capacity_for_test(0);
    show_and_wait(&mut rig, phrases.clone());
    let content = content_of(&rig.loaded.session);
    let made = column_of(&render(content), 0, 1);
    assert_bit_identical(&made, &expected, "使用中の結果");
    assert_eq!(calls.counts().0, 1, "使用中の結果を使う");
}

#[test]
fn unused_finished_results_are_released_after_planning() {
    /// 0.2 以上の報告 (計画の後) のたびに、`weak` の指す結果が残っているかを記録する。
    struct Watch {
        weak: std::sync::Weak<RenderedSegment>,
        alive: Mutex<Vec<bool>>,
    }
    impl AnalysisProgress for Watch {
        fn report(&self, fraction: f64) {
            if fraction >= 0.2 {
                self.alive
                    .lock()
                    .expect("ロック")
                    .push(self.weak.upgrade().is_some());
            }
        }

        fn is_cancelled(&self) -> bool {
            false
        }
    }

    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    show_and_wait(&mut rig, phrases_with(raise(3, 200.0)));
    show_and_wait(&mut rig, phrases_with(raise(3, 100.0)));
    let mut content = content_of(&rig.loaded.session);
    assert_eq!(content.finished.len(), 2, "使う結果と使わない結果");
    let plans = content.plan(&Recorder::default()).unwrap_or_default();
    let used = keys_of(&plans);
    let unused: Vec<_> = content
        .finished
        .iter()
        .filter(|(key, _)| !used.contains(key))
        .map(|(_, result)| Arc::downgrade(result))
        .collect();
    assert_eq!(unused.len(), 1, "前提: 使わない結果は 1 つ");
    rig.loaded.session.set_render_cache_capacity_for_test(0);
    let watch = Watch {
        weak: unused[0].clone(),
        alive: Mutex::new(Vec::new()),
    };
    assert!(watch.weak.upgrade().is_some(), "前提: 内容が持っている");

    let audio = content.render(&watch);

    assert!(audio.is_ok());
    let alive = watch.alive.lock().expect("ロック").clone();
    assert!(!alive.is_empty(), "計画の後の報告がある");
    assert!(alive.iter().all(|alive| !alive), "{alive:?}");
}

// ---- M9 ----

/// 保持していない解析のフレームの値のハッシュ。
pub(crate) const UNKNOWN_ANALYSIS: AnalysisHash = AnalysisHash([9; 32]);

#[test]
fn m9_an_edit_without_analysis_frames_fails() {
    let cases: [(&str, Vec<Arc<Phrase>>, i64, f64); 7] = [
        ("音高", phrases_with(raise(3, 100.0)), 0, 0.38),
        ("音高、+48000", phrases_with(raise(3, 100.0)), 48_000, 1.38),
        ("音高、-24000", phrases_with(raise(3, 100.0)), -24_000, 0.0),
        ("時間", phrases_with(moved_b(960)), 0, 0.0),
        ("時間、+48000", phrases_with(moved_b(960)), 48_000, 1.0),
        ("時間、-24000", phrases_with(moved_b(960)), -24_000, 0.0),
        (
            "自動の値",
            phrases_with(quantized(&[(3, 960, 0), (4, 960, 0)])),
            0,
            0.0,
        ),
    ];
    for (what, phrases, offset, at) in cases {
        let tmp = TempDir::new("export-audio");
        let mut rig = marked(&tmp);
        push_tracks(&mut rig, UNKNOWN_ANALYSIS, &[phrases]);
        let track = rig.loaded.track;
        rig.loaded.session.apply(Command::SetOffset {
            track,
            samples: FrameOffset(offset),
        });

        let result = content_of(&rig.loaded.session).render(&Recorder::default());

        assert_eq!(
            result.err(),
            Some(ExportAudioError::MissingAnalysis {
                track,
                name: "voice".to_string(),
                at: Seconds(at),
            }),
            "{what}"
        );
    }
}

#[test]
fn m9_the_first_missing_analysis_is_in_track_order() {
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    add_second_cover(&tmp, &mut rig);
    // 1 本目は後ろのフレーズ C (始まり 32640)、2 本目は前のフレーズ A に編集がある
    push_tracks(
        &mut rig,
        UNKNOWN_ANALYSIS,
        &[phrases_with(raise(5, 100.0)), phrases_with(raise(1, 100.0))],
    );

    let result = content_of(&rig.loaded.session).render(&Recorder::default());

    assert_eq!(
        result.err(),
        Some(ExportAudioError::MissingAnalysis {
            track: rig.loaded.track,
            name: "voice".to_string(),
            at: Seconds(0.68),
        })
    );
}

#[test]
fn m9_no_edit_without_analysis_frames_succeeds() {
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    push_tracks(&mut rig, UNKNOWN_ANALYSIS, &[phrases_with(|note| note)]);

    let column = column_of(&render(content_of(&rig.loaded.session)), 0, 1);

    assert_bit_identical(&column, &rig.samples, "音源のまま");
}

#[test]
fn m9_a_failed_render_reports_the_track_and_position() {
    let capture = Capture::start();
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(PanickingRenderer));
    push(&mut rig, phrases_with(raise(3, 100.0)));

    let result = content_of(&rig.loaded.session).render(&Recorder::default());

    assert_eq!(
        result.err(),
        Some(ExportAudioError::RenderFailed {
            track: rig.loaded.track,
            name: "voice".to_string(),
            at: Seconds(0.38),
        })
    );
    let lines = capture.lines("export render failed");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("WARN"), "{lines:?}");
    assert!(
        lines[0].contains("レンダラーの panic (テスト)"),
        "{lines:?}"
    );
    assert!(
        !lines[0].contains("voice"),
        "トラックの名前は書かない: {lines:?}"
    );
}

#[test]
fn a_failed_render_stops_the_rest() {
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    rig.loaded.session.set_worker_threads_for_test(1);
    let renderer = Arc::new(CountingPanic::default());
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    push(
        &mut rig,
        phrases_with(|note| raise(1, 100.0)(raise(3, 100.0)(note))),
    );

    let result = content_of(&rig.loaded.session).render(&Recorder::default());

    assert_eq!(
        result.err(),
        Some(ExportAudioError::RenderFailed {
            track: rig.loaded.track,
            name: "voice".to_string(),
            at: Seconds(0.08),
        })
    );
    assert_eq!(renderer.0.load(Ordering::SeqCst), 1, "残りは出さない");
}

// panic の元は `estimate_pitch_marks` の `debug_assert_eq!` で、release では起きない。 本番のコードを変えずに、
// ビルドの種類によらず計算を panic させる入力がないので、デバッグビルドでだけ確かめる
#[cfg(debug_assertions)]
#[test]
fn a_panic_while_marking_the_pitch_is_a_render_failure() {
    use vox_model::{AnalysisFrames, Cents, FrameClass};

    use crate::render_playback_tests::{PITCH, TOTAL};

    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    // 音源 (48000 Hz) と違うサンプルレートの解析のフレームの値は、ピッチマークの計算の表明に当たる
    let count = TOTAL / 240;
    let frames = AnalysisFrames::new(
        44_100,
        240,
        1,
        vec![Some(Cents(PITCH)); count],
        vec![Some(Cents(0.0)); count],
        vec![0.5; count],
        vec![-20.0; count],
        vec![FrameClass::Voiced; count],
    )
    .expect("解析のフレームの値");
    let analysis = rig.loaded.session.insert_analysis_frames(frames);
    push_tracks(&mut rig, analysis, &[phrases_with(raise(3, 100.0))]);

    let result = content_of(&rig.loaded.session).render(&Recorder::default());

    assert_eq!(
        result.err(),
        Some(ExportAudioError::RenderFailed {
            track: rig.loaded.track,
            name: "voice".to_string(),
            at: Seconds(0.38),
        })
    );
}

#[test]
fn an_unavailable_pool_is_a_render_failure() {
    for marks in [true, false] {
        let tmp = TempDir::new("export-audio");
        let mut rig = Rig::new(&tmp);
        if marks {
            rig.insert_marks();
        }
        push(&mut rig, phrases_with(raise(3, 100.0)));
        let mut content = content_of(&rig.loaded.session);
        content.pool = WorkerPool::unavailable();

        let result = content.render(&Recorder::default());

        assert_eq!(
            result.err(),
            Some(ExportAudioError::RenderFailed {
                track: rig.loaded.track,
                name: "voice".to_string(),
                at: Seconds(0.38),
            }),
            "ピッチマーク {marks}"
        );
    }
}

// ---- 同じ音源の 2 トラック ----

#[test]
fn tracks_of_one_source_share_equal_elements_only() {
    let first = phrases_with(raise(3, 100.0));
    let second = phrases_with(raise(3, 200.0));
    for (what, per_track, renders) in [
        ("同じ編集", [first.clone(), first.clone()], 1),
        ("違う編集", [first.clone(), second.clone()], 2),
    ] {
        let tmp = TempDir::new("export-audio");
        let mut rig = marked(&tmp);
        add_second_cover(&tmp, &mut rig);
        let calls = count_calls(&mut rig);
        let analysis = rig.analysis;
        push_tracks(&mut rig, analysis, &per_track);

        let audio = render(content_of(&rig.loaded.session));

        assert_eq!(calls.counts(), (renders, 0, 0), "{what}");
        for (index, phrases) in per_track.iter().enumerate() {
            let column = column_of(&audio, index, 2);
            let expected = expected_timed(&rig, phrases);
            assert_bit_identical(&column, &expected, &format!("{what} {index}"));
        }
    }
}

#[test]
fn one_source_is_marked_once() {
    let reports_of = |tracks: usize| {
        let tmp = TempDir::new("export-audio");
        let mut rig = Rig::new(&tmp);
        rig.loaded.session.set_worker_threads_for_test(1);
        if tracks == 2 {
            add_second_cover(&tmp, &mut rig);
        }
        push(&mut rig, phrases_with(raise(3, 100.0)));
        let content = content_of(&rig.loaded.session);
        assert_eq!(content.audible_tracks(), tracks);
        let recorder = Recorder::default();
        assert!(content.render(&recorder).is_ok());
        recorder.reports()
    };

    let one = reports_of(1);
    let two = reports_of(2);

    assert!(one.len() > 3, "{one:?}");
    assert_eq!(two, one);
}

// ---- M12 ----

#[test]
fn m12_cancel_returns_while_a_render_is_running() {
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    let (renderer, gate) = RecordingRenderer::gated();
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    push(&mut rig, phrases_with(raise(3, 100.0)));
    let recorder = Recorder::default();
    let done = render_in_thread(content_of(&rig.loaded.session), recorder.clone());
    wait_for("レンダラーが動く", Duration::from_secs(10), || {
        renderer.names().len() == 1
    });

    recorder.cancel();

    // 門は開けない
    assert_eq!(
        done.recv_timeout(Duration::from_secs(1)),
        Ok(Err(ExportAudioError::Cancelled))
    );
    drop(gate);
}

#[test]
fn m12_cancel_returns_while_waiting_for_the_pitch_marks() {
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    rig.loaded.session.set_worker_threads_for_test(1);
    push(&mut rig, phrases_with(raise(3, 100.0)));
    let content = content_of(&rig.loaded.session);
    // プールの 1 本のスレッドをふさぎ、ピッチマークの計算を始められなくする
    let (entered_sender, entered) = crossbeam_channel::unbounded();
    let (release, released) = crossbeam_channel::unbounded::<()>();
    content.pool.get().expect("プール").spawn(move || {
        let _ = entered_sender.send(());
        let _ = released.recv_timeout(WAIT_LIMIT);
    });
    assert_eq!(entered.recv_timeout(WAIT_LIMIT), Ok(()));
    let recorder = Recorder::default();
    let done = render_in_thread(content, recorder.clone());
    // 中止を繰り返し確かめているのは、結果を待っている間だけ
    wait_for("結果を待つ", Duration::from_secs(10), || {
        recorder.polls() >= 5
    });

    recorder.cancel();

    assert_eq!(
        done.recv_timeout(Duration::from_secs(1)),
        Ok(Err(ExportAudioError::Cancelled))
    );
    drop(release);
}

#[test]
fn m12_a_cancel_before_planning_stops_without_rendering() {
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    let calls = count_calls(&mut rig);
    for phrases in [phrases_with(|note| note), phrases_with(raise(3, 100.0))] {
        push(&mut rig, phrases);
        let recorder = Recorder::default();
        recorder.cancel();

        let result = content_of(&rig.loaded.session).render(&recorder);

        assert_eq!(result.err(), Some(ExportAudioError::Cancelled));
    }
    assert_eq!(calls.counts(), (0, 0, 0));
}

#[test]
fn m12_a_cancel_is_checked_before_marking_the_pitch() {
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    push(&mut rig, phrases_with(raise(3, 100.0)));
    let mut content = content_of(&rig.loaded.session);
    // 中止を確かめずにピッチマークを求めに進めば、プールがないので失敗になる
    content.pool = WorkerPool::unavailable();
    // 1 回目の計画は、トラックごとに 1 回だけ確かめる
    let progress = CancelAfter {
        allowed: 1,
        polls: AtomicUsize::new(0),
    };

    let result = content.render(&progress);

    assert_eq!(result.err(), Some(ExportAudioError::Cancelled));
}

#[test]
fn m12_a_cancel_stops_the_computation_in_the_pool() {
    let pool = WorkerPool::with_threads(1).get().expect("プール");
    let recorder = Recorder::default();
    let (entered_sender, entered) = crossbeam_channel::unbounded();
    let (stopped_sender, stopped) = crossbeam_channel::unbounded();
    let canceller = {
        let recorder = recorder.clone();
        std::thread::spawn(move || {
            let entered = entered.recv_timeout(WAIT_LIMIT);
            recorder.cancel();
            entered
        })
    };

    // 中止が伝わるまで (上限は 5 秒) 回り、伝わったかを知らせる計算
    let result = run_in_pool(
        &pool,
        &recorder,
        |_| {},
        move |inner: &dyn AnalysisProgress| {
            let _ = entered_sender.send(());
            let deadline = Instant::now() + Duration::from_secs(5);
            while !inner.is_cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = stopped_sender.send(inner.is_cancelled());
            None
        },
    );

    assert_eq!(result, Err(MarkingError::Cancelled));
    assert_eq!(
        canceller.join().expect("中止する側"),
        Ok(()),
        "計算が始まった"
    );
    assert_eq!(
        stopped.recv_timeout(WAIT_LIMIT),
        Ok(true),
        "計算の側に中止が伝わる"
    );
}

/// 報告が 0.0 以上 1.0 以下で減らず、最後が 1.0。
#[track_caller]
fn assert_progress(reports: &[f64]) {
    assert!(
        reports.iter().all(|value| (0.0..=1.0).contains(value)),
        "{reports:?}"
    );
    assert!(
        reports.windows(2).all(|pair| pair[0] <= pair[1]),
        "{reports:?}"
    );
    assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
}

#[test]
fn m12_progress_never_goes_back() {
    let phrases = phrases_with(|note| raise(1, 100.0)(raise(3, 100.0)(note)));

    // ピッチマークがある: 同じ長さの 2 つの要素を順に作る
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    rig.loaded.session.set_worker_threads_for_test(1);
    push(&mut rig, phrases.clone());
    let recorder = Recorder::default();
    assert!(content_of(&rig.loaded.session).render(&recorder).is_ok());
    let mut reports = recorder.reports();
    assert_progress(&reports);
    reports.dedup();
    let expected = [0.0, 0.2, 0.6, 1.0];
    assert!(
        reports.len() == expected.len()
            && reports
                .iter()
                .zip(expected)
                .all(|(value, expected)| (value - expected).abs() < 1e-9),
        "{reports:?}"
    );

    // ピッチマークを求める
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    rig.loaded.session.set_worker_threads_for_test(1);
    push(&mut rig, phrases);
    let recorder = Recorder::default();
    assert!(content_of(&rig.loaded.session).render(&recorder).is_ok());
    let reports = recorder.reports();
    assert_progress(&reports);
    assert!(
        reports.iter().any(|value| *value > 0.0 && *value < 0.2),
        "ピッチマークの途中: {reports:?}"
    );
    assert!(
        reports.iter().any(|value| (*value - 0.6).abs() < 1e-9),
        "レンダリングの途中: {reports:?}"
    );
}

#[test]
fn m12_progress_never_goes_back_with_three_pitch_mark_pairs() {
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    rig.loaded.session.set_worker_threads_for_test(1);
    for _ in 0..2 {
        load_and_wait(
            &mut rig.loaded.session,
            TrackRole::CoverVocal,
            &tmp.path().join("voice.wav"),
        );
    }
    // 解析の違う 3 本は、(音源, 解析) の組が 3 つになる
    let analyses = [
        rig.analysis,
        rig.loaded
            .session
            .insert_analysis_frames(analysis_frames_with(0.6)),
        rig.loaded
            .session
            .insert_analysis_frames(analysis_frames_with(0.7)),
    ];
    let session = &mut rig.loaded.session;
    let mut new = (**session.committed_document()).clone();
    let tracks: Vec<TrackId> = new.tracks().iter().map(|track| track.id).collect();
    assert_eq!(tracks.len(), 3, "前提: 3 本");
    for (track, analysis) in tracks.into_iter().zip(analyses) {
        new = new
            .with_track_analysis(
                track,
                Some(VocalAnalysis {
                    frames: analysis,
                    phrases: phrases_with(raise(3, 100.0)),
                    next_note_id: NoteId(100),
                }),
            )
            .expect("トラックがある");
    }
    session.push_version_for_test(new);
    let recorder = Recorder::default();

    assert!(content_of(&rig.loaded.session).render(&recorder).is_ok());

    assert_progress(&recorder.reports());
}

// ---- 写し取り ----

#[test]
fn missing_sources_are_returned() {
    let mut writer = project_tests::Rig::new();
    let (first, first_id) = writer.add_file("a.wav", &l1_wav());
    let (muted, muted_id) = writer.add_file("b.wav", &wav_pcm16(1, 44_100, &[1, 2]));
    let (third, third_id) = writer.add_file("c.wav", &wav_pcm16(1, 44_100, &[3, 4]));
    writer.add_track(&[0.25]);
    assert!(writer.session.apply(Command::SetMute {
        track: muted_id,
        on: true
    }));
    writer.save(&writer.dir("m"));
    for path in [first, muted, third] {
        std::fs::remove_file(path).expect("削除できる");
    }
    let mut rig = project_tests::Rig::new();
    rig.open(&writer.dir("m.voxproj"));
    assert_eq!(rig.track_count(), 4, "前提: 開けた");

    assert_eq!(
        rig.session.export_content().err(),
        Some(MissingExportSources(vec![first_id, third_id]))
    );

    // ミュートの参照切れは妨げず、曲の終わりにも数えない
    for track in [first_id, third_id] {
        assert!(rig.session.apply(Command::SetMute { track, on: true }));
    }
    let content = content_of(&rig.session);
    assert_eq!(content.audible_tracks(), 1);
    // 残る 4 本目は 1 フレーム。 参照切れ (4 フレームと 2 フレーム) を数えれば、これより後ろになる
    let end = song_end(
        rig.session.committed_document().tracks(),
        rig.session.registry(),
        48_000,
    );
    assert_eq!(end, 1);
}

#[test]
fn silent_tracks_are_not_rendered_but_count_toward_the_song_end() {
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    let path = tmp.write("karaoke.wav", &wav_f32(1, RATE, &noise(7, 0.3, 1_000)));
    load_and_wait(&mut rig.loaded.session, TrackRole::Karaoke, &path);
    let karaoke = rig.loaded.session.document().tracks()[1].id;
    assert!(rig.loaded.session.apply(Command::SetMute {
        track: karaoke,
        on: true
    }));
    assert!(rig.loaded.session.apply(Command::SetOffset {
        track: karaoke,
        samples: FrameOffset(-700),
    }));

    let content = content_of(&rig.loaded.session);

    assert_eq!(content.audible_tracks(), 1);
    // 音が出るトラックを、音が出ないトラックより前で終わらせる。 曲の終わりは、1000 フレーム − 700
    let voice = rig.loaded.track;
    assert!(rig.loaded.session.apply(Command::SetOffset {
        track: voice,
        samples: FrameOffset(-47_900),
    }));
    let session = &rig.loaded.session;
    assert_eq!(
        song_end(
            session.committed_document().tracks(),
            session.registry(),
            RATE
        ),
        300
    );
}

#[test]
fn the_column_carries_the_track_settings() {
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    let track = rig.loaded.track;
    for command in [
        Command::SetVolume { track, db: -3.0 },
        Command::SetPan { track, pan: 0.5 },
        Command::SetFadeIn {
            track,
            samples: 2_000,
        },
        Command::SetFadeOut {
            track,
            samples: 3_000,
        },
        Command::SetOffset {
            track,
            samples: FrameOffset(-700),
        },
    ] {
        assert!(rig.loaded.session.apply(command));
    }

    let audio = render(content_of(&rig.loaded.session));

    assert_eq!(audio.tracks.len(), 1);
    let column = &audio.tracks[0];
    assert_eq!(column.track, track);
    assert_eq!(
        column.mix,
        TrackMix::new(
            -3.0,
            0.5,
            true,
            FrameCount(2_000),
            FrameCount(3_000),
            FrameOffset(-700)
        )
    );
    assert!(column.uncorrected.is_none());
    assert_eq!(column.compare, CompareRoute::Off);
    assert_bit_identical(&column_audio(&column.segments), &rig.samples, "音源のまま");
}

#[test]
fn the_export_uses_the_committed_version_during_a_drag() {
    let tmp = TempDir::new("export-audio");
    let mut rig = Rig::new(&tmp);
    let track = rig.loaded.track;
    assert!(rig.loaded.session.begin_transaction());
    rig.loaded
        .session
        .update_transaction(Command::SetVolume { track, db: -6.0 });
    assert_eq!(
        rig.loaded.session.document().tracks()[0].volume_db,
        -6.0,
        "前提: 仮の版"
    );

    let audio = render(content_of(&rig.loaded.session));

    assert_eq!(audio.tracks.len(), 1);
    assert_eq!(audio.tracks[0].mix, TrackMix::UNITY);
}

// ---- プール ----

#[test]
fn the_export_uses_at_most_half_of_the_pool() {
    let tmp = TempDir::new("export-audio");
    let mut rig = marked(&tmp);
    rig.loaded.session.set_worker_threads_for_test(2);
    let (renderer, gate) = RecordingRenderer::gated();
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    push(
        &mut rig,
        phrases_with(|note| raise(1, 100.0)(raise(3, 100.0)(note))),
    );
    let content = content_of(&rig.loaded.session);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(PsolaRenderer));
    let done = render_in_thread(content, Recorder::default());
    wait_for(
        "書き出しのレンダラーが動く",
        Duration::from_secs(10),
        || !renderer.names().is_empty(),
    );

    // 再生のジョブは、書き出しのレンダリングが動いている間に終わる
    rig.show(phrases_with(raise(5, 100.0)));
    assert_eq!(rig.started(), 1);
    let deadline = Instant::now() + Duration::from_secs(10);
    while rig.loaded.session.render_results_received_for_test() == 0 {
        assert!(Instant::now() < deadline, "再生のジョブが終わらない");
        rig.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(renderer.names().len(), 1, "書き出しが同時に出すのは 1 つ");

    drop(gate);
    assert_eq!(done.recv_timeout(WAIT_LIMIT), Ok(Ok(())));
    assert_eq!(renderer.names().len(), 2);
}

#[test]
fn the_content_can_move_to_another_thread() {
    fn assert_send<T: Send>() {}
    assert_send::<ExportContent>();
    assert_send::<ExportAudio>();
}
