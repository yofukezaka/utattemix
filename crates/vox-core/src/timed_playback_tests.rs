//! f116 (再生が時間マップを使う) の検証項目 E1〜E4 と、時間の編集がある計画のキー・目標の範囲・使い回しのテスト。
//!
//! `render_playback_tests` の `Rig` (3 つのフレーズを持つ歌ってみたボーカル) を使う。 期待値は `expected_timed` で、
//! `SegmentPlanner` を通さずに、時間マップ・計画・レンダラーを直接呼んで組み立てる。
//!
//! フレーズ A・B・C の音符 (識別子) は 1・2、3・4、5・6。 切り替え・待ち・失敗・保存 (E5〜E10) は `timed_switch_tests`。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vox_engine::{PlaybackSegment, SegmentContent};
use vox_model::{
    Cents, CurveOverride, CurveSpan, FrameCount, Note, NoteId, OutputSpan, Phrase, SourceFrame,
    TimeMap, TimeMapInput, TimeMapParams, TrackFrame, TrackRole, VocalAnalysis, resolve_time_map,
};
use vox_render::{
    GapRenderInput, PhraseRenderInput, PsolaRenderer, PsolaTimeRenderer, RenderKey,
    RenderedSegment, TimePlanInput, TimePlannedKind, TimePlannedSegment, TimeRenderInput,
    TimeRenderParams, TimeRenderedSegment, TimeVoiceRenderer, VoiceRenderer, plan_time_segments,
    render_gap,
};

use crate::Command;
use crate::null_tests::assert_bit_identical;
use crate::render_playback_tests::{
    B_RANGE, RATE, Rig, TOTAL, VecSource, assert_whole_source, builds_during, note, phrases_with,
    raise,
};
use crate::render_work::{ElementKey, Renderers};
use crate::test_support::TempDir;

// ---- 期待値と治具 ----

/// `phrases` の時間マップと計画。
pub(crate) fn direct_plan(
    rig: &Rig,
    phrases: &[Arc<Phrase>],
) -> (TimeMap, Vec<TimePlannedSegment>) {
    let total = FrameCount(TOTAL as u64);
    let time_map = resolve_time_map(&TimeMapInput {
        phrases,
        frames: Some(&rig.frames),
        source_len: total,
        sample_rate: RATE,
        params: &TimeMapParams::default(),
    });
    let plan = plan_time_segments(&TimePlanInput {
        phrases,
        time_map: &time_map,
        frames: Some(&rig.frames),
        source_frames: total,
        sample_rate: RATE,
        params: &TimeRenderParams::default(),
    });
    (time_map, plan)
}

/// `phrases` のトラックを鳴らした出力。
pub(crate) fn expected_timed(rig: &Rig, phrases: &[Arc<Phrase>]) -> Vec<f32> {
    let (time_map, plan) = direct_plan(rig, phrases);
    let source = VecSource(rig.samples.clone());
    let marks = rig.pitch_marks();
    let params = TimeRenderParams::default();
    let mut expected = Vec::with_capacity(TOTAL);
    for segment in &plan {
        let range = segment.source;
        let samples = match &segment.kind {
            TimePlannedKind::Source => {
                rig.samples[range.start.0 as usize..range.end.0 as usize].to_vec()
            }
            TimePlannedKind::Render { phrase, target } => {
                PsolaRenderer
                    .render(&PhraseRenderInput {
                        source: &source,
                        phrase,
                        range,
                        target: *target,
                        frames: &rig.frames,
                        pitch_marks: &marks,
                    })
                    .samples
            }
            TimePlannedKind::TimeRender { phrases, targets } => {
                PsolaTimeRenderer
                    .render(&TimeRenderInput {
                        source: &source,
                        phrases,
                        targets,
                        time_map: &time_map,
                        output: segment.output,
                        range,
                        frames: &rig.frames,
                        pitch_marks: &marks,
                        params: &params,
                    })
                    .samples
            }
            TimePlannedKind::Gap { region, material } => render_gap(&GapRenderInput {
                source: &source,
                region: *region,
                material: *material,
                output_len: segment.output.len.0,
                params: &params,
            }),
        };
        assert_eq!(
            usize::try_from(segment.output.start.0),
            Ok(expected.len()),
            "計画の要素は出力の順に隙間なく並ぶ"
        );
        assert_eq!(samples.len() as u64, segment.output.len.0, "要素の長さ");
        expected.extend(samples);
    }
    assert_eq!(expected.len(), TOTAL, "計画は出力の全体を覆う");
    expected
}

/// 音符の識別子ごとの (識別子, 開始の変化, 長さの変化) を `timing.manual` に入れる。
pub(crate) fn moved(phrase_notes: &[(u64, i64, i64)]) -> impl Fn(Note) -> Note + use<> {
    let changes = phrase_notes.to_vec();
    move |mut note| {
        if let Some(&(_, start, len)) = changes.iter().find(|change| NoteId(change.0) == note.id) {
            let base = note.timing.base;
            note.timing.manual = Some(OutputSpan {
                start: TrackFrame(base.start.0 + start),
                len: FrameCount(base.len.0.checked_add_signed(len).expect("長さは正")),
            });
        }
        note
    }
}

/// B を丸ごと `frames` だけ動かす。
pub(crate) fn moved_b(frames: i64) -> impl Fn(Note) -> Note + use<> {
    moved(&[(3, frames, 0), (4, frames, 0)])
}

/// すべての音符の `manual` を `src` と同じ値にする。
fn all_at_source() -> impl Fn(Note) -> Note + use<> {
    moved(&[1, 2, 3, 4, 5, 6].map(|id| (id, 0, 0)))
}

/// 音符 3 と 4 の境を `at` にする (音源は変えない)。
fn boundary_at(at: u64) -> impl Fn(Note) -> Note {
    move |before| match before.id {
        NoteId(3) => note(3, 19_200, at),
        NoteId(4) => note(4, at, 28_800),
        _ => before,
    }
}

pub(crate) fn marked(tmp: &TempDir) -> Rig {
    let mut rig = Rig::new(tmp);
    rig.insert_marks();
    rig
}

/// `phrases` の版にして、ジョブがすべて終わるまで待つ。
#[track_caller]
pub(crate) fn show_and_wait(rig: &mut Rig, phrases: Vec<Arc<Phrase>>) {
    rig.show(phrases);
    rig.wait_jobs_finished();
}

/// 先頭から再生した出力 (モノラルの音源なので左だけ)。
fn play(rig: &mut Rig) -> Vec<f32> {
    rig.loaded.play_from_the_start(100, 0).left
}

/// レンダラーを呼んだ数。
#[derive(Default)]
pub(crate) struct Calls {
    phrase: AtomicUsize,
    time: AtomicUsize,
    gap: AtomicUsize,
}

impl Calls {
    /// (フレーズ, 時間を変えるフレーズ, 間)。
    pub(crate) fn counts(&self) -> (u64, u64, u64) {
        let count = |calls: &AtomicUsize| calls.load(Ordering::SeqCst) as u64;
        (count(&self.phrase), count(&self.time), count(&self.gap))
    }
}

struct CountingVoice(Arc<Calls>);

impl VoiceRenderer for CountingVoice {
    fn method(&self) -> &'static str {
        PsolaRenderer.method()
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        self.0.phrase.fetch_add(1, Ordering::SeqCst);
        PsolaRenderer.render(input)
    }
}

struct CountingTime(Arc<Calls>);

impl TimeVoiceRenderer for CountingTime {
    fn method(&self) -> &'static str {
        PsolaTimeRenderer.method()
    }

    fn render(&self, input: &TimeRenderInput<'_>) -> TimeRenderedSegment {
        self.0.time.fetch_add(1, Ordering::SeqCst);
        PsolaTimeRenderer.render(input)
    }
}

/// 呼んだ数を数えるレンダラーに差し替える。
pub(crate) fn count_calls(rig: &mut Rig) -> Arc<Calls> {
    let calls = Arc::new(Calls::default());
    let gap = Arc::clone(&calls);
    rig.loaded.session.set_renderers_for_test(Renderers {
        voice: Arc::new(CountingVoice(Arc::clone(&calls))),
        time: Arc::new(CountingTime(Arc::clone(&calls))),
        gap: Arc::new(move |input: &GapRenderInput<'_>| {
            gap.gap.fetch_add(1, Ordering::SeqCst);
            render_gap(input)
        }),
    });
    calls
}

/// 列の要素を順に並べたサンプル (モノラル)。
pub(crate) fn column_audio(segments: &[PlaybackSegment]) -> Vec<f32> {
    let mut audio = vec![0.0; TOTAL];
    for segment in segments {
        let (samples, from) = match &segment.content {
            SegmentContent::Source {
                samples,
                source_start,
            } => (samples.interleaved(), source_start.0 as usize),
            SegmentContent::Rendered(samples) => (samples.interleaved(), 0),
        };
        let (start, end) = (
            segment.output_start() as usize,
            segment.output_end() as usize,
        );
        audio[start..end].copy_from_slice(&samples[from..from + (end - start)]);
    }
    audio
}

// ---- E1 ----

/// (何を変えたか, フレーズ, 解決した後に時間の編集があるか, 元の音と違うか, 確かめる解決した後の音符の (識別子, 開始, 長さ))。
type E1Case = (
    &'static str,
    Vec<Arc<Phrase>>,
    bool,
    bool,
    &'static [(u64, i64, u64)],
);

#[test]
fn e1_timed_playback_matches_the_direct_plan() {
    // 音符の最短の長さは出だし 50 ms と残す母音 50 ms の 4800 フレームで、テストの音符はちょうど 4800 フレームなので
    // 縮められない。 そのため、隣の音符を縮めることになる「音符 3 の長さ +480」と「音符 4 の開始 -480」は、時間マップが
    // 恒等のまま。 縮める余地がある側は、音符 3 と 4 の境をずらした 2 例で確かめる
    let cases: [E1Case; 11] = [
        ("B を +960", phrases_with(moved_b(960)), true, true, &[]),
        ("B を -960", phrases_with(moved_b(-960)), true, true, &[]),
        (
            "音符 3 の長さを +480 (最短の長さに当たって恒等)",
            phrases_with(moved(&[(3, 0, 480)])),
            false,
            false,
            &[],
        ),
        (
            "音符 4 の開始を -480 (最短の長さに当たって恒等)",
            phrases_with(moved(&[(4, -480, 0)])),
            false,
            false,
            &[],
        ),
        (
            "B を +960 と音符 3 の音高 +100 セント",
            phrases_with(|note| raise(3, 100.0)(moved_b(960)(note))),
            true,
            true,
            &[],
        ),
        (
            "音符 3 の長さ +480 と音符 5 の音高 -200 セント",
            phrases_with(|note| raise(5, -200.0)(moved(&[(3, 0, 480)])(note))),
            false,
            true,
            &[],
        ),
        (
            "音符 4 の長さを +480",
            phrases_with(moved(&[(4, 0, 480)])),
            true,
            true,
            &[],
        ),
        (
            "音符 3 と 4 の境を +480",
            phrases_with(moved(&[(3, 0, 480), (4, 480, -480)])),
            true,
            true,
            &[],
        ),
        (
            "音符 4 の長さ +480 と音符 5 の音高 -200 セント",
            phrases_with(|note| raise(5, -200.0)(moved(&[(4, 0, 480)])(note))),
            true,
            true,
            &[],
        ),
        (
            "境が 23520 で、音符 3 の長さを +480",
            phrases_with(|note| moved(&[(3, 0, 480)])(boundary_at(23_520)(note))),
            true,
            true,
            &[(3, 19_200, 4_800), (4, 24_000, 4_800)],
        ),
        (
            "境が 24480 で、音符 4 の開始を -480",
            phrases_with(|note| moved(&[(4, -480, 0)])(boundary_at(24_480)(note))),
            true,
            true,
            &[(3, 19_200, 4_800), (4, 24_000, 4_320)],
        ),
    ];
    for (what, phrases, time_edit, differs, resolved) in cases {
        let tmp = TempDir::new("timed-playback");
        let mut rig = marked(&tmp);
        let expected = expected_timed(&rig, &phrases);
        let time_map = direct_plan(&rig, &phrases).0;
        assert_eq!(
            time_map.has_time_edit(),
            time_edit,
            "{what}: 前提: 時間の編集"
        );
        for &(id, start, len) in resolved {
            let expected_span = OutputSpan {
                start: TrackFrame(start),
                len: FrameCount(len),
            };
            assert_eq!(
                time_map.note(NoteId(id)).map(|note| note.span),
                Some(expected_span),
                "{what}: 前提: 音符 {id} の解決した位置"
            );
        }
        assert_eq!(
            expected != rig.samples,
            differs,
            "{what}: 前提: 元の音と違う"
        );

        show_and_wait(&mut rig, phrases);

        rig.assert_plays(100, &expected, what);
    }
}

// ---- E2 ----

#[test]
fn e2_a_shifted_phrase_is_the_same_samples_and_only_gaps_render() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    let calls = count_calls(&mut rig);

    show_and_wait(&mut rig, phrases_with(moved_b(960)));

    let out = play(&mut rig);
    assert_bit_identical(&out[20_160..29_760], &rig.samples[19_200..28_800], "B");
    assert!(rig.started() > 0, "間のジョブを出す");
    // 出したジョブはすべて間で、フレーズのレンダラーは呼ばれない
    assert_eq!(calls.counts(), (0, 0, rig.started()));
}

// ---- E3 ----

#[test]
fn e3_equal_manuals_change_nothing_and_one_frame_does() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    let calls = count_calls(&mut rig);
    let source = rig.samples.clone();

    rig.show(phrases_with(all_at_source()));
    rig.settle();
    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays(100, &source, "manual が src と同じ");

    // 時間の編集がなければ、音高の編集のキーは今のキー
    let pitched = phrases_with(|note| raise(3, 100.0)(all_at_source()(note)));
    show_and_wait(&mut rig, pitched.clone());
    let marks_hash = rig.loaded.session.insert_pitch_marks(rig.pitch_marks());
    let key = RenderKey::new(
        rig.source,
        rig.analysis,
        marks_hash,
        &pitched[1],
        B_RANGE,
        RATE,
        PsolaRenderer.method(),
    );
    assert_eq!(
        rig.loaded
            .session
            .playback()
            .planned_element_keys(rig.loaded.track),
        vec![ElementKey::Phrase(key)]
    );
    assert_eq!(calls.counts(), (1, 0, 0));

    // 1 フレームの移動は、間のジョブになる
    show_and_wait(&mut rig, phrases_with(moved_b(1)));
    let out = play(&mut rig);
    assert_bit_identical(&out[19_201..28_801], &source[19_200..28_800], "B");
    let (phrase, time, gap) = calls.counts();
    assert_eq!((phrase, time), (1, 0));
    assert!(gap > 0, "間のジョブを出す");
}

#[test]
fn a_shifted_phrase_with_a_pitch_edit_keys_its_target() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    let phrases = phrases_with(|note| raise(3, 100.0)(moved_b(960)(note)));
    let (_, plan) = direct_plan(&rig, &phrases);
    let (range, target) = plan
        .iter()
        .find_map(|segment| match &segment.kind {
            TimePlannedKind::Render { target, .. } => Some((segment.source, *target)),
            _ => None,
        })
        .expect("前提: ずらしたフレーズを書き出す要素がある");
    assert_ne!(range, target, "前提: 書き出す範囲と目標の範囲が違う");

    show_and_wait(&mut rig, phrases.clone());

    let marks_hash = rig.loaded.session.insert_pitch_marks(rig.pitch_marks());
    let key = RenderKey::with_target(
        rig.source,
        rig.analysis,
        marks_hash,
        &phrases[1],
        range,
        target,
        RATE,
        PsolaRenderer.method(),
    );
    let planned = rig
        .loaded
        .session
        .playback()
        .planned_element_keys(rig.loaded.track);
    assert!(planned.contains(&ElementKey::Phrase(key)), "{planned:?}");
}

// ---- E4 ----

/// A と C の元音源の範囲。
const A_SRC: std::ops::Range<usize> = 4_800..14_400;
const C_SRC: std::ops::Range<usize> = 33_600..43_200;

#[test]
fn e4_a_far_phrase_does_not_change() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    let source = rig.samples.clone();
    let assert_b_moved = |out: &[f32]| {
        assert_bit_identical(
            &out[20_160..29_760],
            &source[19_200..28_800],
            "前提: B は動いている",
        );
    };

    show_and_wait(&mut rig, phrases_with(moved_b(960)));
    let out = play(&mut rig);
    assert_b_moved(&out);
    for range in [A_SRC, C_SRC] {
        assert_bit_identical(&out[range.clone()], &source[range], "A と C");
    }

    // A と C に音高の編集があるときは、時間の編集がないときと同じ
    let pitched = |note: Note| raise(1, 100.0)(raise(5, -200.0)(note));
    show_and_wait(&mut rig, phrases_with(pitched));
    let without = play(&mut rig);
    show_and_wait(&mut rig, phrases_with(|note| pitched(moved_b(960)(note))));
    let out = play(&mut rig);
    assert_b_moved(&out);
    for range in [A_SRC, C_SRC] {
        assert!(
            without[range.clone()] != source[range.clone()],
            "前提: 音高の編集が効く"
        );
        assert_bit_identical(&out[range.clone()], &without[range], "A と C (音高の編集)");
    }
}

#[test]
fn e4_a_neighbour_edit_does_not_reuse_an_old_time_key() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    let first = phrases_with(moved(&[(4, 0, 480)]));
    // B は同じ `Arc` のまま、C の音符 5 の開始を前へ動かして、B の後ろの間と B の音符 4 の解決した長さを変える
    let mut second = first.clone();
    second[2] = Arc::clone(&phrases_with(moved(&[(5, -1_920, 0)]))[2]);
    let spans_of_b = |rig: &Rig, phrases: &[Arc<Phrase>]| {
        let (time_map, _) = direct_plan(rig, phrases);
        [3, 4].map(|id| time_map.note(NoteId(id)).expect("音符").span)
    };
    assert_ne!(
        spans_of_b(&rig, &first),
        spans_of_b(&rig, &second),
        "前提: B の解決した位置が変わる"
    );
    let planned = |rig: &Rig| {
        rig.loaded
            .session
            .playback()
            .planned_element_keys(rig.loaded.track)
    };

    let expected = expected_timed(&rig, &first);
    show_and_wait(&mut rig, first);
    rig.assert_plays(100, &expected, "1 つ目の版");
    assert!(
        planned(&rig)
            .iter()
            .any(|key| matches!(key, ElementKey::Time(_))),
        "前提: 時間を変える要素がある"
    );

    let expected = expected_timed(&rig, &second);
    show_and_wait(&mut rig, second.clone());
    let reused = planned(&rig);
    rig.assert_plays(100, &expected, "2 つ目の版");
    assert!(
        direct_plan(&rig, &second).1.iter().any(|segment| matches!(
            &segment.kind,
            TimePlannedKind::TimeRender { phrases, .. } if Arc::ptr_eq(&phrases[0], &second[1])
        )),
        "前提: 2 つ目の版でも B は時間を変える要素"
    );

    rig.loaded.session.set_key_reuse_for_test(false);
    show_and_wait(&mut rig, second);
    assert_eq!(planned(&rig), reused);
}

// ---- 同じ音源の 2 トラック ----

impl Rig {
    /// 歌ってみたボーカルのトラックの順に、`phrases` の解析結果を持たせた版にする。
    fn show_each(&mut self, phrases: &[Vec<Arc<Phrase>>]) {
        let session = &mut self.loaded.session;
        let old = Arc::clone(session.document());
        let mut new = (*old).clone();
        for (track, phrases) in old
            .tracks()
            .iter()
            .filter(|track| track.role == TrackRole::CoverVocal)
            .zip(phrases)
        {
            new = new
                .with_track_analysis(
                    track.id,
                    Some(VocalAnalysis {
                        frames: self.analysis,
                        phrases: phrases.clone(),
                        next_note_id: NoteId(100),
                    }),
                )
                .expect("トラックがある");
        }
        session.push_version_for_test(new.clone());
        session.notify_playback_for_test(&old, &new);
    }
}

#[test]
fn two_tracks_of_one_source_keep_their_own_timing() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    assert!(rig.loaded.session.apply(Command::AddTrack {
        role: TrackRole::CoverVocal,
        source: rig.source,
        name: "second".to_owned(),
    }));
    let tracks = [
        phrases_with(moved_b(960)),
        phrases_with(moved(&[(4, 0, 480)])),
    ];

    rig.show_each(&tracks);
    rig.wait_jobs_finished();

    let snapshot = Arc::clone(rig.loaded.session.playback().snapshot());
    for (index, phrases) in tracks.iter().enumerate() {
        assert_bit_identical(
            &column_audio(&snapshot.tracks[index].segments),
            &expected_timed(&rig, phrases),
            &format!("トラック {index}"),
        );
    }
}

// ---- 時間を変える要素の目標の範囲 ----

#[test]
fn a_time_element_passes_its_targets() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    // 音符 4 の終わりの近くまで描く。 区間の端のつなぎは範囲の内側だけに入るので、目標の範囲で音が変わる
    let phrases = phrases_with(|note| {
        let mut note = moved(&[(4, 0, 480)])(note);
        if note.id == NoteId(4) {
            let points = CurveSpan::new(vec![
                (SourceFrame(26_400), Cents(300.0)),
                (SourceFrame(28_560), Cents(300.0)),
            ])
            .expect("2 点の区間");
            note.curve_override =
                Some(CurveOverride::new(vec![points], note.src).expect("音符の中"));
        }
        note
    });
    let (time_map, plan) = direct_plan(&rig, &phrases);
    let (segment, timed_phrases, targets) = plan
        .iter()
        .find_map(|segment| match &segment.kind {
            TimePlannedKind::TimeRender { phrases, targets } => Some((segment, phrases, targets)),
            _ => None,
        })
        .expect("時間を変える要素");
    assert_ne!(
        targets,
        &vec![segment.source],
        "前提: 目標の範囲は要素の範囲と違う"
    );
    let marks = rig.pitch_marks();
    let source = VecSource(rig.samples.clone());
    let render_toward = |targets: &[vox_model::SourceRange]| {
        PsolaTimeRenderer
            .render(&TimeRenderInput {
                source: &source,
                phrases: timed_phrases,
                targets,
                time_map: &time_map,
                output: segment.output,
                range: segment.source,
                frames: &rig.frames,
                pitch_marks: &marks,
                params: &TimeRenderParams::default(),
            })
            .samples
    };
    assert!(
        render_toward(targets) != render_toward(&[]),
        "前提: 目標の範囲で音が違う"
    );

    let expected = expected_timed(&rig, &phrases);
    show_and_wait(&mut rig, phrases);

    rig.assert_plays(100, &expected, "目標の範囲");
}

// ---- 音高のドラッグ ----

#[test]
fn a_pitch_drag_on_a_timed_track_reuses_the_map_and_other_keys() {
    let tmp = TempDir::new("timed-playback");
    let mut rig = marked(&tmp);
    show_and_wait(
        &mut rig,
        phrases_with(|note| raise(1, 100.0)(raise(5, 100.0)(moved(&[(4, 0, 480)])(note)))),
    );
    let track = rig.loaded.track;
    let time_map = |rig: &Rig| rig.loaded.session.time_map(track);
    let keys = |rig: &Rig| rig.loaded.session.playback().planned_element_keys(track);
    let map_before = time_map(&rig);
    assert!(map_before.is_some(), "時間マップを持つ");
    let keys_before = keys(&rig);

    let builds = builds_during(&mut rig, |rig| assert!(rig.set_center(5, 200.0)));
    rig.wait_jobs_finished();

    assert_eq!(builds, 1, "変わったフレーズ C のキーだけを作る");
    assert!(
        matches!((&map_before, &time_map(&rig)), (Some(before), Some(after)) if Arc::ptr_eq(before, after)),
        "時間マップを使い回す"
    );
    let keys_after = keys(&rig);
    let changed = keys_after
        .iter()
        .filter(|key| !keys_before.contains(key))
        .count();
    assert_eq!(changed, 1, "変わったキーは C の 1 つ");
    let phrases = rig.loaded.session.document().tracks()[0]
        .analysis
        .as_ref()
        .expect("解析結果")
        .phrases
        .clone();
    let expected = expected_timed(&rig, &phrases);
    rig.assert_plays(100, &expected, "ドラッグの後");
}
