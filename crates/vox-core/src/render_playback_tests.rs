//! f048 (再生をセグメントの列にしてレンダリングする) の検証項目 S1〜S8、S12、S16 のテストと、f055 (ピッチカーブの
//! 描き直し) の検証項目 CD7・CD8・CD15 の再生のテスト。
//!
//! 3 つのフレーズ (それぞれ 2 音符の母音) を持つ歌ってみたボーカルを読み込み、テストが解析のフレームの値とピッチマークを
//! セッションに入れ、編集値を持つ版を `push_version_for_test` と `notify_playback_for_test` で作る。 出力は偽のデバイスの
//! コールバックで集め、元のサンプルと、`PsolaRenderer` を直接呼んだ結果とビット単位で比べる。
//! 期待値の範囲 (のりしろを含むレンダリングの範囲) は、`plan_segments` の規則から求めた literal。

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use vox_analysis::{AnalysisProgress, F0Estimator, PITCH_MARK_METHOD_VERSION, Pyin};
use vox_engine::{CompareRoute, PlaybackSegment, SegmentContent};
use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, CurveOverride, CurveSpan, FrameClass, FrameCount,
    FrameOffset, Layered, Note, NoteId, OutputSpan, Phrase, PitchMarks, PitchMarksHash,
    SourceFrame, SourceHash, SourceRange, TimingLayers, TrackFrame, VocalAnalysis,
};
use vox_render::{
    PhraseRenderInput, PsolaRenderer, RenderKey, RenderedSegment, SourceSamples, VoiceRenderer,
    target_pitch_curve,
};
use vox_testkit::{formant_voice, noise, wav_f32};

use crate::null_tests::{Loaded, Output, assert_bit_identical};
use crate::segment_planner::range_of;
use crate::test_support::{TempDir, WAIT_LIMIT, load_and_wait};
use crate::{
    Command, CompareTarget, NoteScaleKind, Session, SessionEvent, TrackRole, ViewSettings,
};

pub(crate) const RATE: u32 = 48_000;
const HOP: usize = 240;
pub(crate) const TOTAL: usize = 48_000;
/// 母音の音高 (220 Hz)。
pub(crate) const PITCH: f64 = 5_700.0;
/// 3 つの母音の `[start, end)`。 どれも `HOP` の倍数。
const VOWELS: [(usize, usize); 3] = [(4_800, 14_400), (19_200, 28_800), (33_600, 43_200)];
/// 各フレーズの音符 (識別子, 始まり, 終わり)。 母音を 2 つの音符に分ける。
pub(crate) const PHRASE_NOTES: [[(u64, u64, u64); 2]; 3] = [
    [(1, 4_800, 9_600), (2, 9_600, 14_400)],
    [(3, 19_200, 24_000), (4, 24_000, 28_800)],
    [(5, 33_600, 38_400), (6, 38_400, 43_200)],
];
/// フレーズ A のレンダリングの範囲 (前に隣がなく既定ののりしろ 960、後ろは隣まで 4800 の半分と 960 の小さい方で 960)。
pub(crate) const A_RANGE: SourceRange = span_of(3_840, 15_360);
/// フレーズ B のレンダリングの範囲 (前後とも隣まで 4800、のりしろは 960)。
pub(crate) const B_RANGE: SourceRange = span_of(18_240, 29_760);
/// フレーズ C のレンダリングの範囲 (前は隣まで 4800 でのりしろ 960、後ろは隣がなく既定の 960)。
pub(crate) const C_RANGE: SourceRange = span_of(32_640, 44_160);
/// レンダリング結果 1 つのバイト数 (A も B も C も 11520 フレーム、モノラルで 4 バイト)。
const RESULT_BYTES: usize = 46_080;

pub(crate) const fn span_of(start: u64, end: u64) -> SourceRange {
    SourceRange {
        start: SourceFrame(start),
        end: SourceFrame(end),
    }
}

// ---- 信号 ----

/// 雑音の中に 3 つの母音を置いた音源のサンプルと、母音のピッチマークの正解。
fn source_samples() -> (Vec<f32>, Vec<u64>) {
    let mut samples = noise(1, 0.2, TOTAL);
    let mut marks = Vec::new();
    for (start, end) in VOWELS {
        let vowel = formant_voice(RATE, end - start, |_| PITCH, |_| 1.0);
        samples[start..end].copy_from_slice(&vowel.samples);
        marks.extend(
            vowel
                .cycle_starts
                .iter()
                .map(|cycle| (cycle + start) as u64),
        );
    }
    (samples, marks)
}

/// 母音のフレームだけが有声の、解析のフレームの値。
fn analysis_frames() -> AnalysisFrames {
    analysis_frames_with(0.5)
}

/// `analysis_frames` と、信頼度だけが違う解析のフレームの値 (別の解析結果として扱われる)。
pub(crate) fn analysis_frames_with(confidence: f32) -> AnalysisFrames {
    analysis_frames_with_f0(confidence, |_| PITCH)
}

/// `analysis_frames` と、有声のフレーム `frame` の F0 が `f0_of(frame)` (セント) の解析のフレームの値。
fn analysis_frames_with_f0(confidence: f32, f0_of: impl Fn(usize) -> f64) -> AnalysisFrames {
    analysis_frames_with_f0_and_drift(confidence, f0_of, |_| 0.0)
}

/// `analysis_frames_with_f0` と、有声のフレーム `frame` のドリフトが `drift_of(frame)` (セント) の解析のフレームの値。
fn analysis_frames_with_f0_and_drift(
    confidence: f32,
    f0_of: impl Fn(usize) -> f64,
    drift_of: impl Fn(usize) -> f64,
) -> AnalysisFrames {
    let class: Vec<FrameClass> = (0..TOTAL / HOP)
        .map(|frame| {
            let start = frame * HOP;
            if VOWELS
                .iter()
                .any(|(from, to)| start >= *from && start + HOP <= *to)
            {
                FrameClass::Voiced
            } else {
                FrameClass::Unvoiced
            }
        })
        .collect();
    let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
    let len = class.len();
    AnalysisFrames::new(
        RATE,
        HOP as u32,
        1,
        class
            .iter()
            .enumerate()
            .map(|(frame, class)| voiced(class).then(|| Cents(f0_of(frame))))
            .collect(),
        class
            .iter()
            .enumerate()
            .map(|(frame, class)| voiced(class).then(|| Cents(drift_of(frame))))
            .collect(),
        vec![confidence; len],
        vec![-20.0; len],
        class,
    )
    .expect("解析のフレームの値")
}

pub(crate) fn note(id: u64, start: u64, end: u64) -> Note {
    Note {
        id: NoteId(id),
        src: span_of(start, end),
        center: Layered {
            base: Cents(PITCH),
            auto: None,
            manual: None,
        },
        modulation_scale: Layered {
            base: 1.0,
            auto: None,
            manual: None,
        },
        drift_scale: Layered {
            base: 1.0,
            auto: None,
            manual: None,
        },
        gain_db: Layered {
            base: 0.0,
            auto: None,
            manual: None,
        },
        confidence: 1.0,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(start as i64),
                len: FrameCount(end - start),
            },
            quantize: None,
            manual: None,
        },
        muted: false,
        curve_override: None,
        boundaries_edited: false,
        pitch_correction_held: false,
    }
}

/// 3 つのフレーズ。 すべての音符に `modify` を当てる。
pub(crate) fn phrases_with(modify: impl Fn(Note) -> Note) -> Vec<Arc<Phrase>> {
    PHRASE_NOTES
        .iter()
        .map(|notes| {
            let notes = notes
                .iter()
                .map(|&(id, start, end)| modify(note(id, start, end)))
                .collect();
            Arc::new(Phrase::new(notes).expect("順に並んだ音符"))
        })
        .collect()
}

/// 音符 `id` の中心音高の `manual` を、解析値より `cents` 高くする。
pub(crate) fn raise(id: u64, cents: f64) -> impl Fn(Note) -> Note {
    move |mut note| {
        if note.id == NoteId(id) {
            note.center.manual = Some(Cents(PITCH + cents));
        }
        note
    }
}

/// すべての音符の中心音高・揺れ・ドリフトの `manual` を、解析値と同じ値で持たせる。
pub(crate) fn equal_manuals(mut note: Note) -> Note {
    note.center.manual = Some(note.center.base);
    note.modulation_scale.manual = Some(note.modulation_scale.base);
    note.drift_scale.manual = Some(note.drift_scale.base);
    note
}

// ---- 治具 ----

/// `PsolaRenderer` を直接呼ぶための、メモリ上の音源。
pub(crate) struct VecSource(pub(crate) Vec<f32>);

// SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す。
// チャンネル数が 1 で、`frames()` が `Vec` の長さなので、長さは `frames() × channels()` になる。
unsafe impl SourceSamples for VecSource {
    fn interleaved(&self) -> &[f32] {
        &self.0
    }
    fn channels(&self) -> u16 {
        1
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn frames(&self) -> FrameCount {
        FrameCount(self.0.len() as u64)
    }
}

/// 呼ばれたスレッドの名前を記録し、`gate` があれば受け取るまで待ってから、`PsolaRenderer` で描く。
pub(crate) struct RecordingRenderer {
    names: Mutex<Vec<Option<String>>>,
    gate: Option<Receiver<()>>,
}

impl RecordingRenderer {
    pub(crate) fn gated() -> (Arc<RecordingRenderer>, Sender<()>) {
        let (sender, receiver) = crossbeam_channel::unbounded();
        let renderer = Arc::new(RecordingRenderer {
            names: Mutex::new(Vec::new()),
            gate: Some(receiver),
        });
        (renderer, sender)
    }

    pub(crate) fn names(&self) -> Vec<Option<String>> {
        self.names.lock().expect("ロック").clone()
    }
}

impl VoiceRenderer for RecordingRenderer {
    fn method(&self) -> &'static str {
        "recording-1"
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        self.names
            .lock()
            .expect("ロック")
            .push(std::thread::current().name().map(str::to_owned));
        if let Some(gate) = &self.gate {
            let _ = gate.recv_timeout(WAIT_LIMIT);
        }
        PsolaRenderer.render(input)
    }
}

/// 必ず panic するレンダラー。
pub(crate) struct PanickingRenderer;

impl VoiceRenderer for PanickingRenderer {
    fn method(&self) -> &'static str {
        "panicking-1"
    }

    fn render(&self, _input: &PhraseRenderInput<'_>) -> RenderedSegment {
        panic!("レンダラーの panic (テスト)");
    }
}

/// 3 つの母音を持つ歌ってみたボーカルを読み込んだセッション。 解析のフレームの値は入れてあり、ピッチマークと解析結果の
/// 版は、テストが入れる。
pub(crate) struct Rig {
    pub(crate) loaded: Loaded,
    pub(crate) source: SourceHash,
    pub(crate) analysis: AnalysisHash,
    pub(crate) samples: Vec<f32>,
    pub(crate) marks: Vec<u64>,
    /// セッションに入れた解析のフレームの値。
    pub(crate) frames: AnalysisFrames,
    /// `poll` が返した出来事 (読み込みの後のもの)。
    pub(crate) events: Vec<SessionEvent>,
}

impl Rig {
    pub(crate) fn new(tmp: &TempDir) -> Rig {
        Rig::with_frames(tmp, analysis_frames())
    }

    /// `new` と同じで、音源のファイルが 16 bit の `Rig`。 `samples` は、そのファイルを読み込んだ値。
    pub(crate) fn pcm16(tmp: &TempDir) -> Rig {
        let (samples, marks) = source_samples();
        let ints: Vec<i16> = samples
            .iter()
            .map(|sample| (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16)
            .collect();
        let samples = ints
            .iter()
            .map(|value| f32::from(*value) / 32_768.0)
            .collect();
        let wav = vox_testkit::wav_pcm16(1, RATE, &ints);
        Rig::with_source(tmp, analysis_frames(), samples, marks, &wav)
    }

    /// 解析のフレームの値が `frames` の `Rig`。
    fn with_frames(tmp: &TempDir, frames: AnalysisFrames) -> Rig {
        let (samples, marks) = source_samples();
        let wav = wav_f32(1, RATE, &samples);
        Rig::with_source(tmp, frames, samples, marks, &wav)
    }

    fn with_source(
        tmp: &TempDir,
        frames: AnalysisFrames,
        samples: Vec<f32>,
        marks: Vec<u64>,
        wav: &[u8],
    ) -> Rig {
        let path = tmp.write("voice.wav", wav);
        let mut loaded = Loaded::load_with(tmp, &path, TOTAL, None, false);
        let source = loaded.session.document().tracks()[0].source;
        let analysis = loaded.session.insert_analysis_frames(frames.clone());
        Rig {
            loaded,
            source,
            analysis,
            samples,
            marks,
            frames,
            events: Vec::new(),
        }
    }

    pub(crate) fn pitch_marks(&self) -> PitchMarks {
        PitchMarks::new(
            self.source,
            self.analysis,
            RATE,
            PITCH_MARK_METHOD_VERSION,
            self.marks.iter().map(|mark| SourceFrame(*mark)).collect(),
        )
        .expect("狭義に増えるマーク")
    }

    /// ピッチマークをセッションの保持の場所に入れる (再生には知らせない)。
    pub(crate) fn insert_marks(&mut self) {
        let marks = self.pitch_marks();
        self.loaded.session.insert_pitch_marks(marks);
    }

    /// ピッチマークだけを求めるジョブの完了と同じ経路でピッチマークを加える (再生に知らせる)。
    pub(crate) fn complete_marks(&mut self) {
        let marks = self.marks.iter().map(|mark| SourceFrame(*mark)).collect();
        self.loaded
            .session
            .complete_pitch_marks(self.source, self.analysis, RATE, marks);
    }

    /// トラックの解析結果を `phrases` にした新しい版を履歴に積み、再生に知らせる。
    pub(crate) fn show(&mut self, phrases: Vec<Arc<Phrase>>) {
        self.show_analysis(self.analysis, phrases);
    }

    /// トラックの解析結果を、解析のフレームの値 `analysis` と `phrases` にした新しい版を履歴に積み、再生に知らせる。
    pub(crate) fn show_analysis(&mut self, analysis: AnalysisHash, phrases: Vec<Arc<Phrase>>) {
        let session = &mut self.loaded.session;
        let old = Arc::clone(session.document());
        // 歌ってみたボーカルのすべてのトラックに、同じ解析結果を持たせる
        let mut new = (*old).clone();
        for track in old
            .tracks()
            .iter()
            .filter(|track| track.role == TrackRole::CoverVocal)
        {
            new = new
                .with_track_analysis(
                    track.id,
                    Some(VocalAnalysis {
                        frames: analysis,
                        phrases: phrases.clone(),
                        next_note_id: NoteId(100),
                    }),
                )
                .expect("トラックがある");
        }
        session.push_version_for_test(new.clone());
        session.notify_playback_for_test(&old, &new);
    }

    pub(crate) fn poll(&mut self) {
        let events = self.loaded.session.poll();
        self.events.extend(events);
    }

    /// `poll` を重ねて、少し待つ (起きてはならないことが、起きていないことを確かめる前に使う)。
    pub(crate) fn settle(&mut self) {
        for _ in 0..10 {
            self.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 門 `gate` を `count` 回開き (レンダラーを 1 回ずつ通し)、そのたびに、結果を受けて列を作り直す時間を与える。
    fn release_one_by_one(&mut self, gate: &Sender<()>, count: usize) {
        for _ in 0..count {
            gate.send(()).expect("レンダラーが待っている");
            for _ in 0..30 {
                self.poll();
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// `done` が真になるまで `poll` を重ねる。
    #[track_caller]
    pub(crate) fn wait_until(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.poll();
            if done(&self.loaded.session) {
                return;
            }
            assert!(Instant::now() < deadline, "{what} が終わらない");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// トラックの列の `Rendered` の要素の範囲が `ranges` になるまで待つ。
    #[track_caller]
    fn wait_rendered(&mut self, ranges: &[SourceRange]) {
        self.wait_until("レンダリング", |session| {
            rendered_ranges(&column(session)) == ranges
        });
    }

    pub(crate) fn column(&self) -> Arc<[PlaybackSegment]> {
        column(&self.loaded.session)
    }

    pub(crate) fn started(&self) -> u64 {
        self.loaded.session.render_jobs_started_for_test()
    }

    /// `PsolaRenderer` を直接呼んだ結果。
    pub(crate) fn direct(&self, phrase: &Phrase, range: SourceRange) -> RenderedSegment {
        PsolaRenderer.render(&PhraseRenderInput {
            source: &VecSource(self.samples.clone()),
            phrase,
            range,
            target: range,
            frames: &self.frames,
            pitch_marks: &self.pitch_marks(),
        })
    }

    /// フレーズ B (B_RANGE) を、`phrases` のとおりに `PsolaRenderer` で直接描いた結果に置き換えた元のサンプル。
    fn expected_b(&self, phrases: &[Arc<Phrase>]) -> Vec<f32> {
        let direct = self.direct(&phrases[1], B_RANGE);
        self.replaced(&[(B_RANGE, &direct.samples)])
    }

    /// 元のサンプルの `range` を、`rendered` に置き換えたもの。
    fn replaced(&self, replacements: &[(SourceRange, &[f32])]) -> Vec<f32> {
        let mut expected = self.samples.clone();
        for (range, rendered) in replacements {
            let (start, end) = (range.start.0 as usize, range.end.0 as usize);
            assert_eq!(rendered.len(), end - start, "レンダリング結果の長さ");
            expected[start..end].copy_from_slice(rendered);
        }
        expected
    }

    /// 先頭から `buffer` フレームずつ再生した出力を、`expected` と左右ともビット単位で比べる。
    #[track_caller]
    pub(crate) fn assert_plays(&mut self, buffer: usize, expected: &[f32], what: &str) {
        let out = self.loaded.play_from_the_start(buffer, 0);
        assert_output(&out, expected, what);
    }

    /// 出力が元のサンプルのまま。
    #[track_caller]
    fn assert_plays_the_source(&mut self, what: &str) {
        let source = self.samples.clone();
        self.assert_plays(100, &source, what);
    }
}

pub(crate) fn column(session: &Session) -> Arc<[PlaybackSegment]> {
    Arc::clone(&session.playback().snapshot().tracks[0].segments)
}

fn rendered_ranges(segments: &[PlaybackSegment]) -> Vec<SourceRange> {
    segments
        .iter()
        .filter(|segment| matches!(segment.content, SegmentContent::Rendered(_)))
        .map(range_of)
        .collect()
}

pub(crate) fn is_source(segment: &PlaybackSegment) -> bool {
    matches!(segment.content, SegmentContent::Source { .. })
}

#[track_caller]
fn assert_output(out: &Output, expected: &[f32], what: &str) {
    assert_bit_identical(&out.left, expected, &format!("{what} (左)"));
    assert_bit_identical(&out.right, expected, &format!("{what} (右)"));
}

/// `root` の下のすべてのファイルの相対パス (並べ替え済み)。
fn files_under(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.expect("エントリ").path();
            if path.is_dir() {
                walk(&path, root, found);
            } else {
                found.push(
                    path.strip_prefix(root)
                        .expect("root の下")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

// ---- S1 ----

/// 列が `[0, TOTAL)` を覆う `Source` の 1 要素で、入力の版番号が `version` であること。
#[track_caller]
pub(crate) fn assert_whole_source(session: &Session, index: usize, version: u64) {
    let track = &session.playback().snapshot().tracks[index];
    assert_eq!(track.segments.len(), 1, "トラック {index} の要素の数");
    assert_eq!(
        range_of(&track.segments[0]),
        span_of(0, TOTAL as u64),
        "トラック {index} の範囲"
    );
    assert!(
        is_source(&track.segments[0]),
        "トラック {index} は音源を参照する"
    );
    assert_eq!(track.input_version, version, "トラック {index} の版番号");
}

#[test]
fn s1_tracks_without_edits_have_one_whole_source_element() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);

    // 解析結果のないトラック
    assert_whole_source(&rig.loaded.session, 0, 1);

    // 解析結果を持つトラック (編集値なし。 解析のフレームの値もピッチマークもある)
    rig.insert_marks();
    rig.show(phrases_with(|note| note));
    assert_whole_source(&rig.loaded.session, 0, 1);
    assert_eq!(rig.started(), 0);

    // カラオケ
    let path = tmp.write("karaoke.wav", &wav_f32(1, RATE, &noise(7, 0.3, TOTAL)));
    load_and_wait(&mut rig.loaded.session, TrackRole::Karaoke, &path);
    assert_whole_source(&rig.loaded.session, 0, 1);
    assert_whole_source(&rig.loaded.session, 1, 2);
    assert_eq!(rig.started(), 0);
}

// ---- S2 ----

#[test]
fn s2_only_the_edited_phrase_is_rendered() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    let edited = phrases_with(raise(3, 100.0));
    rig.show(edited.clone());
    rig.wait_rendered(&[B_RANGE]);

    let direct = rig.direct(&edited[1], B_RANGE);
    assert_eq!(direct.range, B_RANGE);
    // 前提: レンダリングは元のサンプルと違う
    assert!(
        direct
            .samples
            .iter()
            .zip(&rig.samples[18_240..29_760])
            .any(|(rendered, source)| rendered.to_bits() != source.to_bits()),
        "レンダリング結果が元と同じ"
    );
    let expected = rig.replaced(&[(B_RANGE, &direct.samples)]);

    // 列は、音源 [0, 18240)、レンダリング [18240, 29760)、音源 [29760, 48000)
    let segments = rig.column();
    assert_eq!(segments.len(), 3);
    assert_eq!(range_of(&segments[0]), span_of(0, 18_240));
    assert!(is_source(&segments[0]));
    assert_eq!(range_of(&segments[1]), B_RANGE);
    assert!(matches!(segments[1].content, SegmentContent::Rendered(_)));
    assert_eq!(range_of(&segments[2]), span_of(29_760, 48_000));
    assert!(is_source(&segments[2]));
    // 列の中身が変わっても、入力の版番号は変わらない
    assert_eq!(
        rig.loaded.session.playback().snapshot().tracks[0].input_version,
        1
    );

    for buffer in [1, 100, 4096] {
        let out = rig.loaded.play_from_the_start(buffer, 0);
        let what = format!("バッファ {buffer}");
        assert_output(&out, &expected, &what);
        // のりしろの端の外側 (前後のフレーズと間) は元のサンプル、内側はレンダリング結果
        assert_bit_identical(&out.left[..18_240], &rig.samples[..18_240], &what);
        assert_bit_identical(&out.left[18_240..29_760], &direct.samples, &what);
        assert_bit_identical(&out.left[29_760..], &rig.samples[29_760..], &what);
    }
}

// ---- S3 ----

fn gain_manual(mut note: Note) -> Note {
    note.gain_db.manual = Some(-6.0);
    note
}

#[test]
fn s3_gain_only_does_not_render() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    rig.show(phrases_with(gain_manual));
    rig.settle();

    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("音量");
}

// ---- S4 ----

#[test]
fn s4_rendering_is_not_on_the_ui_or_callback_thread_and_adds_no_job_row() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    let (renderer, gate) = RecordingRenderer::gated();
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();
    rig.show(phrases_with(raise(3, 100.0)));

    // レンダリングの最中 (レンダラーが入った後、門が開くまで) も、`poll` は止まらず、ジョブの一覧に行がない
    rig.wait_until("レンダラーが呼ばれる", |_| {
        renderer.names().len() == 1
    });
    assert!(rig.loaded.session.jobs().is_empty());
    assert!(rig.loaded.session.running_job_kinds_for_test().is_empty());
    gate.send(()).expect("レンダラーが待っている");
    rig.wait_rendered(&[B_RANGE]);
    assert!(rig.loaded.session.jobs().is_empty());
    assert!(rig.events.is_empty());

    // コールバックはテストのスレッドで呼ぶ (`FakeOutput::callback`)
    let current = std::thread::current().name().map(str::to_owned);
    assert!(current.is_some(), "テストのスレッドには名前がある");
    let names = renderer.names();
    assert_eq!(names.len(), 1);
    for name in names {
        let name = name.expect("プールのスレッドには名前がある");
        assert!(name.starts_with("analysis-pool-"), "{name}");
        assert_ne!(Some(name), current);
    }
}

// ---- S7 ----

#[test]
fn s7_without_pitch_marks_the_source_plays_until_marks_arrive() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    let edited = phrases_with(raise(3, 100.0));
    rig.show(edited.clone());
    rig.settle();

    // ピッチマークがない間は、元のサンプルを鳴らし、ジョブを出さない
    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("ピッチマークの前");

    // ピッチマークが加わると、1 回レンダリングして、その結果を鳴らす
    rig.complete_marks();
    assert_eq!(rig.started(), 1);
    rig.wait_rendered(&[B_RANGE]);
    let direct = rig.direct(&edited[1], B_RANGE);
    let expected = rig.replaced(&[(B_RANGE, &direct.samples)]);
    rig.assert_plays(100, &expected, "ピッチマークの後");
    assert_eq!(rig.started(), 1);
    assert!(rig.events.is_empty());
}

#[test]
fn s7_a_failed_pitch_mark_pair_keeps_playing_the_source_without_any_notice() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded
        .session
        .record_pitch_marks_failure(rig.source, rig.analysis);
    rig.show(phrases_with(raise(3, 100.0)));
    rig.settle();

    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("失敗した組");
    assert!(rig.loaded.session.jobs().is_empty());
    assert!(rig.events.is_empty());
}

// ---- S8 ----

#[test]
fn s8_a_panicking_renderer_falls_back_to_the_source() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(PanickingRenderer));
    rig.insert_marks();
    rig.show(phrases_with(raise(3, 100.0)));
    rig.wait_until("失敗の結果", |session| {
        session.render_failures_for_test() == 1
    });

    // 失敗したフレーズは音源を鳴らし、同じ版の間は出し直さない
    rig.settle();
    assert_eq!(rig.started(), 1);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("失敗の後");
    assert!(rig.loaded.session.jobs().is_empty());
    assert!(rig.events.is_empty());
    assert_eq!(rig.started(), 1);

    // 版を変える (別の音符の音量を変える) と、同じキーのジョブを 1 回だけ出し直す
    rig.show(phrases_with(|note| gain_on_note(1, raise(3, 100.0)(note))));
    assert_eq!(rig.started(), 2);
    assert_eq!(rig.loaded.session.render_failures_for_test(), 0);
    rig.wait_until("2 回目の失敗の結果", |session| {
        session.render_failures_for_test() == 1
    });
    rig.settle();
    assert_eq!(rig.started(), 2);
    rig.assert_plays_the_source("2 回目の失敗の後");
    assert!(rig.events.is_empty());
}

/// 版が変わらない再リンクの完了は、失敗したジョブのキーを忘れない (同じキーのジョブを出し直さない)。
#[test]
fn a_relink_does_not_forget_a_failed_render() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(PanickingRenderer));
    rig.insert_marks();
    rig.show(phrases_with(raise(3, 100.0)));
    rig.wait_until("失敗の結果", |session| {
        session.render_failures_for_test() == 1
    });
    assert_eq!(rig.started(), 1);

    // 別のソースの再リンクが完了する (ドキュメントの版は同じ)
    rig.loaded
        .session
        .source_relinked_for_test(SourceHash([9; 32]));
    rig.settle();

    assert_eq!(rig.started(), 1);
    assert_eq!(rig.loaded.session.render_failures_for_test(), 1);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("再リンクの後");
    assert!(rig.events.is_empty());
}

fn gain_on_note(id: u64, mut note: Note) -> Note {
    if note.id == NoteId(id) {
        note.gain_db.manual = Some(-3.0);
    }
    note
}

/// 要求と合わない結果を返すレンダラーの、合わなさ方。
#[derive(Clone, Copy)]
enum Malformed {
    /// サンプルが要求の範囲より 1 フレーム少ない。
    OneFrameShort,
    /// サンプルが要求の範囲より 1 フレーム多い。
    OneFrameLong,
    /// サンプルの数は合うが、範囲が要求より 1 フレーム後ろにずれている。
    RangeShifted,
}

/// `PsolaRenderer` で描いた結果を、`Malformed` のとおりに崩して返すレンダラー。
struct MalformedRenderer(Malformed);

impl VoiceRenderer for MalformedRenderer {
    fn method(&self) -> &'static str {
        "malformed-1"
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        let mut rendered = PsolaRenderer.render(input);
        match self.0 {
            Malformed::OneFrameShort => {
                rendered.samples.pop();
            }
            Malformed::OneFrameLong => rendered.samples.push(0.0),
            Malformed::RangeShifted => {
                rendered.range = span_of(rendered.range.start.0 + 1, rendered.range.end.0 + 1);
            }
        }
        rendered
    }
}

/// 要求と合わない結果は、失敗と同じに扱う (音源を鳴らし、同じ版の間は出し直さず、キャッシュにも入れない)。
#[track_caller]
fn assert_malformed_result_is_a_failure(malformed: Malformed) {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded
        .session
        .set_voice_renderer_for_test(Arc::new(MalformedRenderer(malformed)));
    rig.insert_marks();
    rig.show(phrases_with(raise(3, 100.0)));
    // 結果を受けたら (失敗として扱うなら failed に、さもなければ列に入る)
    rig.wait_until("結果を受ける", |session| {
        session.render_failures_for_test() == 1 || !rendered_ranges(&column(session)).is_empty()
    });
    assert_eq!(rig.loaded.session.render_failures_for_test(), 1);

    rig.settle();
    assert_eq!(rig.started(), 1);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("合わない結果の後");

    // 版を変えると、同じキーのジョブを 1 回だけ出し直す (結果がキャッシュに入っていれば、出し直さない)
    rig.show(phrases_with(|note| gain_on_note(1, raise(3, 100.0)(note))));
    assert_eq!(rig.started(), 2);
    rig.wait_until("2 回目の結果", |session| {
        session.render_failures_for_test() == 1
    });
    rig.settle();
    assert_eq!(rig.started(), 2);
    rig.assert_plays_the_source("2 回目の合わない結果の後");
    assert!(rig.events.is_empty());
}

#[test]
fn a_result_one_frame_short_is_a_failure() {
    assert_malformed_result_is_a_failure(Malformed::OneFrameShort);
}

#[test]
fn a_result_one_frame_long_is_a_failure() {
    assert_malformed_result_is_a_failure(Malformed::OneFrameLong);
}

#[test]
fn a_result_for_another_range_is_a_failure() {
    assert_malformed_result_is_a_failure(Malformed::RangeShifted);
}

// ---- S16 ----

#[test]
fn s16_manual_equal_to_base_does_not_render() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();

    // 解析値と同じ値の `manual` だけを持つ音符のフレーズは、音源を鳴らし、ジョブを出さない
    rig.show(phrases_with(equal_manuals));
    rig.settle();
    assert_eq!(rig.started(), 0);
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("解析値と同じ値");

    // 1 音符の中心音高を解析値 + 100 にすると、そのフレーズだけがジョブになる
    let edited = phrases_with(|note| raise(3, 100.0)(equal_manuals(note)));
    rig.show(edited.clone());
    assert_eq!(rig.started(), 1);
    rig.wait_rendered(&[B_RANGE]);
    let direct = rig.direct(&edited[1], B_RANGE);
    let expected = rig.replaced(&[(B_RANGE, &direct.samples)]);
    rig.assert_plays(100, &expected, "1 音符を編集");
    let before = rig.column();

    // ほかの音符の `manual` (解析値と同じ値) の有無だけ違う版でも、同じ結果を使い、ジョブは 1 のまま
    rig.show(phrases_with(raise(3, 100.0)));
    rig.settle();
    assert_eq!(rig.started(), 1);
    assert!(Arc::ptr_eq(&before, &rig.column()), "列を使い回す");
    rig.assert_plays(100, &expected, "manual の有無だけが違う版");
}

// ---- キャッシュ ----

fn both_edited(note: Note) -> Note {
    raise(1, 100.0)(raise(3, 100.0)(note))
}

#[test]
fn two_edited_phrases_with_a_cache_for_one_settle() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded
        .session
        .set_render_cache_capacity_for_test(RESULT_BYTES);
    let (renderer, gate) = RecordingRenderer::gated();
    rig.loaded.session.set_voice_renderer_for_test(renderer);
    rig.insert_marks();
    let edited = phrases_with(both_edited);
    rig.show(edited.clone());
    // 結果を 1 つずつ、受けてから次を出す (2 つが同時に届いて、取りこぼしが隠れないように)
    rig.release_one_by_one(&gate, 2);
    rig.wait_rendered(&[A_RANGE, B_RANGE]);

    // `poll` と、ピッチマークが加わったときの作り直しを重ねても、ジョブは増えない
    for _ in 0..10 {
        rig.complete_marks();
        rig.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(rig.started(), 2);
    assert_eq!(rendered_ranges(&rig.column()), vec![A_RANGE, B_RANGE]);
    let a = rig.direct(&edited[0], A_RANGE);
    let b = rig.direct(&edited[1], B_RANGE);
    let expected = rig.replaced(&[(A_RANGE, &a.samples), (B_RANGE, &b.samples)]);
    rig.assert_plays(100, &expected, "2 つのレンダリング結果");
}

#[test]
fn an_oversized_result_plays_and_is_not_rendered_again() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded.session.set_render_cache_capacity_for_test(1_000);
    rig.insert_marks();
    let edited = phrases_with(raise(3, 100.0));
    rig.show(edited.clone());
    rig.wait_rendered(&[B_RANGE]);
    rig.settle();

    assert_eq!(rig.started(), 1);
    let direct = rig.direct(&edited[1], B_RANGE);
    let expected = rig.replaced(&[(B_RANGE, &direct.samples)]);
    rig.assert_plays(100, &expected, "上限より大きい結果");

    // 列にある間は、版が変わっても (音量を替えても) 出し直さない
    assert!(rig.loaded.session.apply(Command::SetVolume {
        track: rig.loaded.track,
        db: -6.0,
    }));
    rig.settle();
    assert_eq!(rig.started(), 1);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
}

#[test]
fn two_oversized_results_settle_without_rendering_again() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded.session.set_render_cache_capacity_for_test(1_000);
    let (renderer, gate) = RecordingRenderer::gated();
    rig.loaded.session.set_voice_renderer_for_test(renderer);
    rig.insert_marks();
    rig.show(phrases_with(both_edited));
    // 結果を 1 つずつ、受けてから次を出す。 キャッシュに入らない結果は、列にある間は鳴り続けなければならない
    rig.release_one_by_one(&gate, 2);
    rig.wait_rendered(&[A_RANGE, B_RANGE]);
    rig.settle();

    assert_eq!(rig.started(), 2);
    assert_eq!(rendered_ranges(&rig.column()), vec![A_RANGE, B_RANGE]);
}

#[test]
fn a_result_in_the_column_stays_recent_in_the_cache() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded
        .session
        .set_render_cache_capacity_for_test(2 * RESULT_BYTES);
    rig.insert_marks();
    let a_only = phrases_with(raise(1, 100.0));

    // A (最初に入れた)、次に C を入れる。 キャッシュは結果 2 つで満杯
    rig.show(a_only.clone());
    rig.wait_rendered(&[A_RANGE]);
    rig.show(phrases_with(|note| raise(5, 100.0)(raise(1, 100.0)(note))));
    rig.wait_rendered(&[A_RANGE, C_RANGE]);
    assert_eq!(rig.started(), 2);

    // C を列から外し、A だけを列に残して、A を使用中の結果から引き続ける (キャッシュからは引かない)
    rig.show(a_only.clone());
    for _ in 0..5 {
        rig.complete_marks();
        rig.poll();
    }
    assert_eq!(rig.started(), 2);
    assert_eq!(rendered_ranges(&rig.column()), vec![A_RANGE]);

    // B を入れると、列にない古い C が外れ、列にある A は残る
    rig.show(phrases_with(both_edited));
    rig.wait_rendered(&[A_RANGE, B_RANGE]);
    assert_eq!(rig.started(), 3);

    // A が列から消えて戻っても、キャッシュに当たって出し直さない
    rig.show(phrases_with(|note| note));
    assert!(rendered_ranges(&rig.column()).is_empty());
    rig.show(a_only);
    assert_eq!(rig.started(), 3);
    assert_eq!(rendered_ranges(&rig.column()), vec![A_RANGE]);
}

#[test]
fn tracks_sharing_a_result_get_the_same_rendered_view() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    // 同じ音源の歌ってみたボーカルをもう 1 本加える
    assert!(rig.loaded.session.apply(Command::AddTrack {
        role: TrackRole::CoverVocal,
        source: rig.source,
        name: "second".to_owned(),
    }));
    rig.show(phrases_with(raise(3, 100.0)));
    assert_eq!(rig.started(), 1, "同じキーのジョブは 1 つ");
    rig.wait_until("2 本のレンダリング", |session| {
        let tracks = &session.playback().snapshot().tracks;
        tracks.len() == 2
            && tracks
                .iter()
                .all(|track| rendered_ranges(&track.segments) == [B_RANGE])
    });

    let tracks = &rig.loaded.session.playback().snapshot().tracks;
    assert!(
        tracks[0].segments[1].same_content(&tracks[1].segments[1]),
        "同じ結果は 1 つの RenderedView を共有する"
    );
}

#[test]
fn s6_cache_hit_and_eviction() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded
        .session
        .set_render_cache_capacity_for_test(RESULT_BYTES);
    rig.insert_marks();
    let unedited = phrases_with(|note| note);
    let a_edited = phrases_with(raise(1, 100.0));
    let b_edited = phrases_with(raise(3, 100.0));
    rig.show(unedited);
    let files_before = files_under(tmp.path());

    // フレーズ A を編集 → レンダリング (1)
    rig.show(a_edited.clone());
    rig.wait_rendered(&[A_RANGE]);
    assert_eq!(rig.started(), 1);
    let a = rig.direct(&a_edited[0], A_RANGE);
    let expected_a = rig.replaced(&[(A_RANGE, &a.samples)]);
    rig.assert_plays(100, &expected_a, "A のレンダリング");
    let snapshot_with_a = Arc::clone(rig.loaded.session.playback().snapshot());

    // Undo → Redo で同じキー: キャッシュに当たり、出し直さない (すぐに結果の列になる)
    assert!(rig.loaded.session.undo());
    assert!(rendered_ranges(&rig.column()).is_empty());
    assert!(rig.loaded.session.redo());
    assert_eq!(rig.started(), 1);
    assert_eq!(rendered_ranges(&rig.column()), vec![A_RANGE]);

    // フレーズ B を編集 → (2)。 キャッシュは結果 1 つ分なので、A が外れる
    rig.show(b_edited.clone());
    rig.wait_rendered(&[B_RANGE]);
    assert_eq!(rig.started(), 2);
    let b = rig.direct(&b_edited[1], B_RANGE);
    let expected_b = rig.replaced(&[(B_RANGE, &b.samples)]);
    rig.assert_plays(100, &expected_b, "B のレンダリング");

    // 外れた A を持つスナップショットのコールバックは、鳴り続ける
    rig.loaded
        .session
        .engine_handle()
        .swap_snapshot(snapshot_with_a);
    rig.assert_plays(100, &expected_a, "外れた A を持つスナップショット");

    // A に戻すと、外れた結果をレンダリングし直す (3)
    rig.show(a_edited);
    rig.wait_rendered(&[A_RANGE]);
    assert_eq!(rig.started(), 3);
    rig.assert_plays(100, &expected_a, "A に戻した後");

    // アプリのキャッシュのフォルダ (一時フォルダの下) にレンダリング結果のファイルはできない
    assert_eq!(files_under(tmp.path()), files_before);
    assert!(rig.events.is_empty());
}

// ---- S5 ----

/// 音量 -20 dB の係数 (10 の -1 乗)。
const MINUS_20_DB: f32 = 0.1;

fn scaled(samples: &[f32], gain: f32) -> Vec<f32> {
    samples.iter().map(|sample| sample * gain).collect()
}

fn set_volume(rig: &mut Rig, db: f64) {
    assert!(rig.loaded.session.apply(Command::SetVolume {
        track: rig.loaded.track,
        db,
    }));
}

/// 前提: 2 つの出力がビット単位で違う (違わなければ、「直前の版のまま」を確かめられない)。
#[track_caller]
fn assert_differs(a: &[f32], b: &[f32]) {
    assert!(
        a.iter().zip(b).any(|(x, y)| x.to_bits() != y.to_bits()),
        "2 つの出力が同じ"
    );
}

/// 列が `[0, TOTAL)` を覆う `Source` の 1 要素。
#[track_caller]
fn assert_source_column(rig: &Rig) {
    let segments = rig.column();
    assert_eq!(segments.len(), 1, "要素の数");
    assert_eq!(range_of(&segments[0]), span_of(0, TOTAL as u64));
    assert!(is_source(&segments[0]), "音源を参照する");
}

#[test]
fn s5_the_previous_list_plays_until_rendering_finishes() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    // ジョブごとに門を持つ (版 1 から版 4 の順に、門 0 から門 3)。 完了の順を決めて確かめる
    let (renderer, gates) = SequencedRenderer::new(4, false);
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();

    // 版 1: レンダリングを終えて鳴らす
    let v1 = phrases_with(raise(3, 100.0));
    rig.show(v1.clone());
    gates[0].send(()).expect("レンダラーが待っている");
    rig.wait_rendered(&[B_RANGE]);
    let expected_v1 = rig.expected_b(&v1);
    rig.assert_plays(100, &expected_v1, "版 1");
    let column_v1 = rig.column();

    // 版 2: 門が閉じている間 (レンダリングが終わるまで) は、版 1 の列を鳴らす
    let v2 = phrases_with(raise(3, 200.0));
    let expected_v2 = rig.expected_b(&v2);
    assert_differs(&expected_v1, &expected_v2);
    rig.show(v2.clone());
    assert_eq!(rig.started(), 2);
    rig.wait_until("版 2 のレンダリングが始まる", |_| {
        renderer.entered() == 2
    });
    rig.settle();
    assert!(Arc::ptr_eq(&column_v1, &rig.column()), "直前の列のまま");
    rig.assert_plays(100, &expected_v1, "版 2 の待ち (バッファ 100)");
    rig.assert_plays(4096, &expected_v1, "版 2 の待ち (バッファ 4096)");

    // 待ちの間の音量の変更は、待たずに出力の大きさに反映される (-20 dB は 0.1 倍)
    set_volume(&mut rig, -20.0);
    assert!(Arc::ptr_eq(&column_v1, &rig.column()), "直前の列のまま");
    rig.assert_plays(
        100,
        &scaled(&expected_v1, MINUS_20_DB),
        "待ちの間の音量 -20 dB",
    );
    set_volume(&mut rig, 0.0);
    rig.assert_plays(100, &expected_v1, "待ちの間の音量を戻した後");

    // 終わると、版 2 の結果になる
    gates[1].send(()).expect("レンダラーが待っている");
    rig.wait_until("版 2 の結果", |session| {
        !Arc::ptr_eq(&column(session), &column_v1)
    });
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_v2, "版 2 の結果");
    assert_eq!(rig.started(), 2);
    let column_v2 = rig.column();

    // 版 3 のジョブが動いている間に版 4 にしても、版 4 のジョブは出さない。 版 3 の結果が届くと版 3 の出力に替わり、
    // 続けて版 4 のジョブが出て、その結果が届くと版 4 の出力になる
    let v3 = phrases_with(raise(3, 300.0));
    let v4 = phrases_with(raise(3, 400.0));
    let expected_v3 = rig.expected_b(&v3);
    let expected_v4 = rig.expected_b(&v4);
    assert_differs(&expected_v2, &expected_v3);
    assert_differs(&expected_v3, &expected_v4);
    rig.show(v3);
    assert_eq!(rig.started(), 3);
    rig.wait_until("版 3 のレンダリングが始まる", |_| {
        renderer.entered() == 3
    });
    rig.show(v4);
    assert_eq!(
        rig.started(),
        3,
        "版 3 のジョブが動いている間は、版 4 のジョブを出さない"
    );
    rig.settle();
    assert_eq!(renderer.entered(), 3);
    assert!(Arc::ptr_eq(&column_v2, &rig.column()), "直前の列のまま");
    rig.assert_plays(100, &expected_v2, "版 3・4 の待ち");

    // 版 3 の結果が届くと、フレーズ B は版 3 の出力に替わる
    gates[2].send(()).expect("レンダラーが待っている");
    rig.wait_until("版 3 の結果", |session| {
        !Arc::ptr_eq(&column(session), &column_v2)
    });
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_v3, "版 3 の結果");
    let column_v3 = rig.column();

    // 続けて版 4 のジョブが出る。 その結果が届くまでは、版 3 の列のまま
    assert_eq!(rig.started(), 4);
    rig.wait_until("版 4 のレンダリングが始まる", |_| {
        renderer.entered() == 4
    });
    rig.settle();
    assert!(Arc::ptr_eq(&column_v3, &rig.column()), "版 3 の列のまま");
    rig.assert_plays(100, &expected_v3, "版 4 の待ち");

    // 版 4 の結果が届くと、版 4 の結果になり、その後も変わらない
    gates[3].send(()).expect("レンダラーが待っている");
    rig.wait_until("版 4 の結果", |session| {
        !Arc::ptr_eq(&column(session), &column_v3)
    });
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_v4, "版 4 の結果");
    let column_v4 = rig.column();
    rig.settle();
    assert!(Arc::ptr_eq(&column_v4, &rig.column()), "版 4 の列のまま");
    rig.assert_plays(100, &expected_v4, "版 4 の結果の後");
    assert_eq!(rig.started(), 4);
    assert!(rig.events.is_empty());
}

#[test]
fn s5_a_track_without_a_previous_list_plays_the_source() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    // 結果をキャッシュに残さない (トラックを削除した後、結果を使い回せないように)
    rig.loaded.session.set_render_cache_capacity_for_test(1_000);
    let (renderer, gates) = SequencedRenderer::new(4, false);
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();

    // 読み込んだ直後に編集値を持たせた版: 終わるまで音源を鳴らし、終わると結果を鳴らす
    let edited = phrases_with(raise(3, 100.0));
    let expected = rig.expected_b(&edited);
    assert_differs(&expected, &rig.samples);
    rig.show(edited);
    rig.wait_until("レンダリングが始まる", |_| {
        renderer.entered() == 1
    });
    rig.settle();
    assert_whole_source(&rig.loaded.session, 0, 1);
    rig.assert_plays_the_source("読み込んだ直後の待ち");
    gates[0].send(()).expect("レンダラーが待っている");
    rig.wait_rendered(&[B_RANGE]);
    rig.assert_plays(100, &expected, "読み込んだ直後の結果");
    assert_eq!(rig.started(), 1);

    // トラックを削除して Undo で戻した直後: 直前の列がなく、結果も残っていないので、終わるまで音源を鳴らす
    assert!(rig.loaded.session.apply(Command::RemoveTrack {
        track: rig.loaded.track,
    }));
    assert!(rig.loaded.session.undo());
    assert_eq!(rig.started(), 2);
    rig.wait_until("レンダリングが始まる (2 回目)", |_| {
        renderer.entered() == 2
    });
    rig.settle();
    assert_source_column(&rig);
    rig.assert_plays_the_source("削除して戻した直後の待ち");
    gates[1].send(()).expect("レンダラーが待っている");
    rig.wait_rendered(&[B_RANGE]);
    rig.assert_plays(100, &expected, "削除して戻した後の結果");
    assert_eq!(rig.started(), 2);

    // Undo でトラックを加える前まで戻し、Redo で編集値を持つ版に戻した直後も、結果が残っていないので、終わるまで音源を鳴らす
    assert!(rig.loaded.session.undo());
    assert!(rig.loaded.session.undo());
    assert!(rig.loaded.session.redo());
    assert!(rig.loaded.session.redo());
    assert_eq!(rig.started(), 3);
    rig.wait_until("レンダリングが始まる (3 回目)", |_| {
        renderer.entered() == 3
    });
    rig.settle();
    assert_source_column(&rig);
    rig.assert_plays_the_source("Redo で戻した直後の待ち");
    gates[2].send(()).expect("レンダラーが待っている");
    rig.wait_rendered(&[B_RANGE]);
    rig.assert_plays(100, &expected, "Redo で戻した後の結果");
    assert_eq!(rig.started(), 3);
    assert!(rig.events.is_empty());
}

// ---- ワーカープールのスレッド数 ----

/// フレーズ A と B を同じ版で編集した後 (別のキーのジョブが 2 つ出る)、ジョブがレンダラーに入った数が `want` で
/// 落ち着くまで待つ。
fn show_two_phrases_and_wait(rig: &mut Rig, renderer: &SequencedRenderer, want: usize) {
    rig.show(phrases_with(both_edited));
    assert_eq!(rig.started(), 2);
    rig.wait_until("1 つ目のレンダリングが始まる", |_| {
        renderer.entered() >= 1
    });
    // 入れるなら、入るのを待つ。 入れないなら、少し待っても入らないことを確かめる
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline && renderer.entered() < want {
        rig.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn one_worker_thread_renders_one_job_at_a_time() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded.session.set_worker_threads_for_test(1);
    let (renderer, gates) = SequencedRenderer::new(2, false);
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();

    show_two_phrases_and_wait(&mut rig, &renderer, 2);
    // 1 つ目が門で止まっている間、2 つ目は始まらない
    assert_eq!(renderer.entered(), 1);

    // 1 つ目が終わると、2 つ目が始まる
    gates[0].send(()).expect("レンダラーが待っている");
    rig.wait_until("2 つ目のレンダリングが始まる", |_| {
        renderer.entered() == 2
    });
    gates[1].send(()).expect("レンダラーが待っている");
    rig.wait_rendered(&[A_RANGE, B_RANGE]);
}

#[test]
fn two_worker_threads_render_two_jobs_at_once() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.loaded.session.set_worker_threads_for_test(2);
    let (renderer, gates) = SequencedRenderer::new(2, false);
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();

    show_two_phrases_and_wait(&mut rig, &renderer, 2);
    // どちらの門も閉じたまま、2 つのジョブがレンダラーに入っている
    assert_eq!(renderer.entered(), 2);
    assert_eq!(renderer.finished(), 0);

    for gate in &gates {
        gate.send(()).expect("レンダラーが待っている");
    }
    rig.wait_rendered(&[A_RANGE, B_RANGE]);
}

// ---- S12 ----

/// 差し替えの前のジョブの結果であることを示す、本物ではないサンプルの値。
const STALE_SAMPLE: f32 = 0.25;

/// 呼ばれた順 (0 から) に、順番ごとの門を通ってから描くレンダラー。 `stale_first` なら、順番 0 (差し替えの前のジョブ)
/// だけ、本物ではない印 (`STALE_SAMPLE`) の結果を返す。 入った数と、描き終えた数を数える。
struct SequencedRenderer {
    entered: AtomicUsize,
    finished: AtomicUsize,
    gates: Vec<Receiver<()>>,
    stale_first: bool,
}

impl SequencedRenderer {
    /// `count` 個の門を持つレンダラーと、それぞれの門を開ける送り口。
    fn new(count: usize, stale_first: bool) -> (Arc<SequencedRenderer>, Vec<Sender<()>>) {
        let (senders, receivers): (Vec<_>, Vec<_>) = (0..count)
            .map(|_| crossbeam_channel::unbounded::<()>())
            .unzip();
        let renderer = Arc::new(SequencedRenderer {
            entered: AtomicUsize::new(0),
            finished: AtomicUsize::new(0),
            gates: receivers,
            stale_first,
        });
        (renderer, senders)
    }

    fn entered(&self) -> usize {
        self.entered.load(Ordering::SeqCst)
    }

    fn finished(&self) -> usize {
        self.finished.load(Ordering::SeqCst)
    }
}

impl VoiceRenderer for SequencedRenderer {
    fn method(&self) -> &'static str {
        "sequenced-1"
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        let index = self.entered.fetch_add(1, Ordering::SeqCst);
        if let Some(gate) = self.gates.get(index) {
            let _ = gate.recv_timeout(WAIT_LIMIT);
        }
        let rendered = if self.stale_first && index == 0 {
            let frames = (input.range.end.0 - input.range.start.0) as usize;
            RenderedSegment {
                range: input.range,
                samples: vec![STALE_SAMPLE; frames],
            }
        } else {
            PsolaRenderer.render(input)
        };
        self.finished.fetch_add(1, Ordering::SeqCst);
        rendered
    }
}

/// 編集値を持つフレーズ B のレンダリングを、門の前で止めた状態 (順番 0 のジョブが入っている)。
fn stalled_rig(tmp: &TempDir) -> (Rig, Arc<SequencedRenderer>, Vec<Sender<()>>) {
    let mut rig = Rig::new(tmp);
    // 差し替えの前のジョブと新しいジョブを同時にレンダラーへ入れるので、スレッド数を 2 に決める
    rig.loaded.session.set_worker_threads_for_test(2);
    let (renderer, gates) = SequencedRenderer::new(2, true);
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();
    rig.show(phrases_with(raise(3, 100.0)));
    rig.wait_until(
        "差し替えの前のレンダリングが始まる",
        |_| renderer.entered() == 1,
    );
    (rig, renderer, gates)
}

/// ドキュメントを差し替えた後 (同じ音源・同じ編集値のフレーズ B が、新しいドキュメントにもある) に、差し替えの前のジョブが
/// 終わっても、その結果が新しいドキュメントの列に使われず、新しいジョブの結果が使われること。
#[track_caller]
fn assert_stale_result_is_not_used(
    rig: &mut Rig,
    renderer: &SequencedRenderer,
    gates: &[Sender<()>],
) {
    // 新しいドキュメントのジョブ (順番 1) が、差し替えの前のジョブ (順番 0) とは別に出ている
    rig.wait_until(
        "新しいドキュメントのレンダリングが始まる",
        |_| renderer.entered() == 2,
    );
    assert_eq!(rig.started(), 2);

    // 差し替えの前のジョブだけを終わらせる: その結果は列に使われない (新しいジョブは待ちのまま)
    gates[0].send(()).expect("レンダラーが待っている");
    rig.wait_until(
        "差し替えの前のレンダリングが終わる",
        |_| renderer.finished() == 1,
    );
    rig.settle();
    assert_source_column(rig);
    rig.assert_plays_the_source("差し替えの前の結果が届いた後");

    // 新しいジョブが終わると、その結果 (本物の描画) になる。 差し替えの前の印の結果にならない
    gates[1].send(()).expect("レンダラーが待っている");
    rig.wait_rendered(&[B_RANGE]);
    let edited = phrases_with(raise(3, 100.0));
    let expected = rig.expected_b(&edited);
    assert_differs(&expected, &rig.samples);
    rig.assert_plays(100, &expected, "新しいジョブの結果");
    assert_eq!(rig.started(), 2);
}

#[test]
fn s12_results_from_before_a_new_project_are_not_used() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer, gates) = stalled_rig(&tmp);

    // 新規プロジェクトにして、同じ音源を読み込み直し、同じ編集値を持たせる
    assert!(rig.loaded.session.new_project());
    assert!(rig.loaded.session.document().tracks().is_empty());
    let path = tmp.path().join("voice.wav");
    load_and_wait(&mut rig.loaded.session, TrackRole::CoverVocal, &path);
    assert_eq!(rig.loaded.session.document().tracks()[0].source, rig.source);
    let analysis = rig.loaded.session.insert_analysis_frames(analysis_frames());
    assert_eq!(analysis, rig.analysis);
    rig.insert_marks();
    rig.show(phrases_with(raise(3, 100.0)));

    assert_stale_result_is_not_used(&mut rig, &renderer, &gates);
}

#[test]
fn s12_results_from_before_opening_another_project_are_not_used() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer, gates) = stalled_rig(&tmp);

    // 同じ編集値を持つ版を保存して開く (開いたドキュメントにも、同じキーのフレーズ B がある)
    let dir = tmp.path().join("s12.voxproj");
    assert!(rig.loaded.session.save_project(
        dir.clone(),
        ViewSettings::default(),
        tmp.path().to_path_buf(),
        false
    ));
    rig.wait_until("保存", |session| !session.is_saving());
    assert!(
        rig.events
            .contains(&SessionEvent::ProjectSaved { path: dir.clone() }),
        "保存できた"
    );
    assert!(rig.loaded.session.open_project(dir.clone()).is_some());
    rig.wait_until("開く", |session| !session.is_opening());
    assert!(
        rig.events.contains(&SessionEvent::ProjectOpened {
            path: dir,
            view: ViewSettings::default()
        }),
        "開けた"
    );

    assert_stale_result_is_not_used(&mut rig, &renderer, &gates);
}

// ---- f052: 編集中の再生の追従 (PM11・PM12・PM13・PM16) ----

/// 門 1 つ。 開けると、そのあと入るジョブも待たずに通る。
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

/// 入力のフレーズの最初の音符の中心音高の有効値と揺れの倍率の有効値ごとに門を持つレンダラー。 門は最初は閉じていて、
/// `open` で開ける。 門を選ぶ値は、ジョブがレンダラーに入った順にも、ジョブを出した版にもよらない。
/// 入った数と描き終えた数を、値ごとに数える。
struct PhraseGatedRenderer {
    gates: Mutex<HashMap<i64, Arc<Gate>>>,
    entered: Mutex<Vec<i64>>,
    finished: Mutex<Vec<i64>>,
}

/// 最初の音符の中心音高を、解析値より `raise` セント高くしたフレーズの、門を選ぶ値。
fn gate_key(raise: f64) -> i64 {
    (PITCH + raise).round() as i64
}

/// 揺れの倍率が 1% 違うときの、門を選ぶ値の差。 中心音高の違いと重ならない大きさ。
const SCALE_KEY_STEP: i64 = 100_000;

/// 最初の音符の中心音高の有効値が解析値のままで、揺れの倍率の有効値が `scale` のフレーズの、門を選ぶ値。
fn scale_gate_key(scale: f64) -> i64 {
    gate_key(0.0) + ((scale - 1.0) * 100.0).round() as i64 * SCALE_KEY_STEP
}

/// `note` の、門を選ぶ値。 揺れの倍率の有効値が 1.0 なら、中心音高の有効値だけで決まる (`gate_key` と同じ)。
fn gate_key_of(note: &Note) -> i64 {
    let scale = ((note.modulation_scale.effective() - 1.0) * 100.0).round() as i64;
    note.effective_center().0.round() as i64 + scale * SCALE_KEY_STEP
}

impl PhraseGatedRenderer {
    fn new() -> Arc<PhraseGatedRenderer> {
        Arc::new(PhraseGatedRenderer {
            gates: Mutex::new(HashMap::new()),
            entered: Mutex::new(Vec::new()),
            finished: Mutex::new(Vec::new()),
        })
    }

    fn gate(&self, key: i64) -> Arc<Gate> {
        let mut gates = self.gates.lock().expect("ロック");
        Arc::clone(gates.entry(key).or_insert_with(|| {
            Arc::new(Gate {
                open: Mutex::new(false),
                changed: Condvar::new(),
            })
        }))
    }

    /// `raise` の値の門を開ける。
    fn open(&self, raise: f64) {
        self.open_key(gate_key(raise));
    }

    /// 門を選ぶ値が `key` の門を開ける。
    fn open_key(&self, key: i64) {
        let gate = self.gate(key);
        *gate.open.lock().expect("ロック") = true;
        gate.changed.notify_all();
    }

    /// `raise` の値でレンダラーに入ったジョブの数。
    fn entered(&self, raise: f64) -> usize {
        self.entered_key(gate_key(raise))
    }

    /// 門を選ぶ値が `key` でレンダラーに入ったジョブの数。
    fn entered_key(&self, key: i64) -> usize {
        self.entered
            .lock()
            .expect("ロック")
            .iter()
            .filter(|entered| **entered == key)
            .count()
    }

    /// 門を選ぶ値が `key` で描き終えたジョブの数。
    fn finished_key(&self, key: i64) -> usize {
        self.finished
            .lock()
            .expect("ロック")
            .iter()
            .filter(|finished| **finished == key)
            .count()
    }
}

impl VoiceRenderer for PhraseGatedRenderer {
    fn method(&self) -> &'static str {
        "phrase-gated-1"
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        let key = gate_key_of(&input.phrase.notes()[0]);
        self.entered.lock().expect("ロック").push(key);
        let gate = self.gate(key);
        let open = gate.open.lock().expect("ロック");
        let _ = gate
            .changed
            .wait_timeout_while(open, WAIT_LIMIT, |open| !*open)
            .expect("ロック");
        let rendered = PsolaRenderer.render(input);
        self.finished.lock().expect("ロック").push(key);
        rendered
    }
}

/// 3 つのフレーズ。 C の最初の音符 (識別子 5) の始まりを B に近づけた配置 (B と C の間が 1000 フレーム)。
/// すべての音符に `modify` を当てる。
fn phrases_close(modify: impl Fn(Note) -> Note) -> Vec<Arc<Phrase>> {
    let notes: [[(u64, u64, u64); 2]; 3] = [
        PHRASE_NOTES[0],
        PHRASE_NOTES[1],
        [(5, 29_800, 38_400), (6, 38_400, 43_200)],
    ];
    notes
        .iter()
        .map(|notes| {
            let notes = notes
                .iter()
                .map(|&(id, start, end)| modify(note(id, start, end)))
                .collect();
            Arc::new(Phrase::new(notes).expect("順に並んだ音符"))
        })
        .collect()
}

/// `phrases_close` の配置の B と C のレンダリングの範囲 (B の後ろののりしろが 960 から 500 に縮み、C の前ののりしろが
/// 960 から 500 に縮んで B の終わりに接する)。
const B_CLOSE_RANGE: SourceRange = span_of(18_240, 29_300);
const C_CLOSE_RANGE: SourceRange = span_of(29_300, 44_160);

/// 音符の中心音高を `raises` (音符の識別子, 解析値より高くするセント) のとおりにする。
fn raise_notes(raises: Vec<(u64, f64)>) -> impl Fn(Note) -> Note {
    move |mut note| {
        if let Some((_, cents)) = raises.iter().find(|(id, _)| NoteId(*id) == note.id) {
            note.center.manual = Some(Cents(PITCH + cents));
        }
        note
    }
}

/// 列の要素が、隙間も重なりもなく `[0, TOTAL)` を覆うこと。
#[track_caller]
pub(crate) fn assert_tiles(segments: &[PlaybackSegment]) {
    let mut next = 0;
    for segment in segments {
        assert_eq!(segment.output_start(), next, "要素の間に隙間か重なりがある");
        assert!(segment.output_end() > next, "空の要素がある");
        next = segment.output_end();
    }
    assert_eq!(next, TOTAL as u64, "列が音源の終わりまで覆っていない");
}

impl Rig {
    /// `raise` の値で出したジョブが、門の前で止まってレンダラーに入っているまで待つ。
    #[track_caller]
    fn wait_inside(&mut self, renderer: &PhraseGatedRenderer, raise: f64) {
        self.wait_inside_key(renderer, gate_key(raise));
    }

    /// 門を選ぶ値が `key` のジョブが、門の前で止まってレンダラーに入っているまで待つ。
    #[track_caller]
    fn wait_inside_key(&mut self, renderer: &PhraseGatedRenderer, key: i64) {
        self.wait_until("ジョブがレンダラーに入る", |_| {
            renderer.entered_key(key) > renderer.finished_key(key)
        });
    }

    /// `raise` の値の門を開け、そのジョブの結果を受けて列を作り直すまで待つ (その後の列は、結果を反映し終えている)。
    #[track_caller]
    fn finish(&mut self, renderer: &PhraseGatedRenderer, raise: f64) {
        self.finish_key(renderer, gate_key(raise));
    }

    /// 門を選ぶ値が `key` の門を開け、そのジョブの結果を受けて列を作り直すまで待つ。
    #[track_caller]
    fn finish_key(&mut self, renderer: &PhraseGatedRenderer, key: i64) {
        self.wait_inside_key(renderer, key);
        let received = self.loaded.session.render_results_received_for_test();
        renderer.open_key(key);
        self.wait_until("門を開けたジョブの結果を受ける", |session| {
            session.render_results_received_for_test() > received
        });
    }

    /// 元のサンプルの、`parts` の (フレーズ, 範囲) を `PsolaRenderer` で直接描いた結果に置き換えたもの。
    fn expected_of(&self, parts: &[(&Phrase, SourceRange)]) -> Vec<f32> {
        let rendered: Vec<(SourceRange, Vec<f32>)> = parts
            .iter()
            .map(|(phrase, range)| (*range, self.direct(phrase, *range).samples))
            .collect();
        let replacements: Vec<(SourceRange, &[f32])> = rendered
            .iter()
            .map(|(range, samples)| (*range, samples.as_slice()))
            .collect();
        self.replaced(&replacements)
    }
}

/// 門を持つレンダラーを入れ、ピッチマークを入れて、解析結果のあるドキュメント (編集値なし) にした `Rig`。
fn gated_rig(tmp: &TempDir, threads: usize) -> (Rig, Arc<PhraseGatedRenderer>) {
    gated_rig_over(Rig::new(tmp), threads)
}

/// `gated_rig` と同じ。 ただし、使う `Rig` (解析のフレームの値) を指す。
fn gated_rig_over(mut rig: Rig, threads: usize) -> (Rig, Arc<PhraseGatedRenderer>) {
    rig.loaded.session.set_worker_threads_for_test(threads);
    let renderer = PhraseGatedRenderer::new();
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();
    rig.show(phrases_with(|note| note));
    (rig, renderer)
}

#[test]
fn pm12_versions_made_while_a_job_runs_do_not_start_jobs_for_that_phrase() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);
    let v1 = phrases_with(raise(3, 100.0));
    let v5 = phrases_with(raise(3, 500.0));
    let expected_v1 = rig.expected_b(&v1);
    let expected_v5 = rig.expected_b(&v5);
    assert_differs(&expected_v1, &expected_v5);

    // 版 1 のジョブが動いている間に、版 2〜5 にしても、そのフレーズのジョブは出さない
    rig.show(v1);
    assert_eq!(rig.started(), 1);
    rig.wait_inside(&renderer, 100.0);
    for cents in [200.0, 300.0, 400.0] {
        rig.show(phrases_with(raise(3, cents)));
    }
    rig.show(v5);
    rig.settle();
    assert_eq!(rig.started(), 1);
    rig.assert_plays_the_source("版 1 のジョブが動いている間");

    // 版 1 の結果が届くと、版 1 の出力になる。 続けて、最後の版 5 のジョブだけが出る
    rig.finish(&renderer, 100.0);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_v1, "版 1 の結果");
    assert_eq!(rig.started(), 2);
    rig.wait_inside(&renderer, 500.0);
    rig.assert_plays(100, &expected_v1, "版 5 のジョブが動いている間");

    // 版 5 の結果が届くと、版 5 の出力になる。 版 2〜4 のジョブは、出さなかった
    rig.finish(&renderer, 500.0);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_v5, "版 5 の結果");
    assert_eq!(rig.started(), 2);
    for cents in [200.0, 300.0, 400.0] {
        assert_eq!(
            renderer.entered(cents),
            0,
            "{cents} セントのジョブは出さない"
        );
    }
    assert!(rig.events.is_empty());
}

#[test]
fn pm12_returning_to_a_version_ready_from_cache_switches_at_once() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);
    let v1 = phrases_with(raise(3, 100.0));
    let expected_v1 = rig.expected_b(&v1);
    assert_differs(&expected_v1, &rig.samples);

    // 版 1 を終わらせて、キャッシュに入れる。 その後、編集のない版に戻して、音源の出力にする
    rig.show(v1);
    rig.finish(&renderer, 100.0);
    rig.assert_plays(100, &expected_v1, "版 1 の結果");
    rig.show(phrases_with(|note| note));
    rig.assert_plays_the_source("編集のない版");

    // 版 2 のジョブが動いている間に、版 1 と同じ内容の版にすると、すぐ版 1 の出力になる
    rig.show(phrases_with(raise(3, 200.0)));
    assert_eq!(rig.started(), 2);
    rig.wait_inside(&renderer, 200.0);
    rig.assert_plays_the_source("版 2 のジョブが動いている間");
    rig.show(phrases_with(raise(3, 100.0)));
    rig.poll();
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_v1, "版 1 と同じ内容に戻した直後");
    assert_eq!(rig.started(), 2);

    // その後に版 2 のジョブが終わっても、版 1 の出力のまま
    let column_v1 = rig.column();
    rig.finish(&renderer, 200.0);
    assert!(Arc::ptr_eq(&column_v1, &rig.column()), "版 1 の列のまま");
    rig.assert_plays(100, &expected_v1, "版 2 のジョブが終わった後");
    assert_eq!(rig.started(), 2);
}

#[test]
fn pm13_undo_to_a_rendered_version_while_a_newer_job_runs() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);
    let track = rig.loaded.track;
    let set_b = |cents: f64| Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(3), Cents(PITCH + cents))],
    };
    let expected_100 = rig.expected_b(&phrases_with(raise(3, 100.0)));
    let expected_200 = rig.expected_b(&phrases_with(raise(3, 200.0)));
    assert_differs(&expected_100, &expected_200);

    // +100 にして終わらせる。 もう一度 +200 にして、そのジョブを止める
    assert!(rig.loaded.session.apply(set_b(100.0)));
    rig.finish(&renderer, 100.0);
    rig.assert_plays(100, &expected_100, "+100 の結果");
    assert!(rig.loaded.session.apply(set_b(200.0)));
    rig.wait_inside(&renderer, 200.0);

    // Undo すると、+100 の出力に戻っている。 +200 のジョブが終わっても、替わらない
    assert!(rig.loaded.session.undo());
    rig.assert_plays(100, &expected_100, "Undo した直後");
    let column_100 = rig.column();
    rig.finish(&renderer, 200.0);
    assert!(Arc::ptr_eq(&column_100, &rig.column()), "+100 の列のまま");
    rig.assert_plays(100, &expected_100, "+200 のジョブが終わった後");

    // Redo すると、キャッシュにある +200 の出力になる (ジョブを出し直さない)
    assert!(rig.loaded.session.redo());
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_200, "Redo した直後");
    assert_eq!(rig.started(), 2);
}

#[test]
fn pm16_two_phrases_switch_in_the_order_their_jobs_finish() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);
    let edited = phrases_with(raise_notes(vec![(1, 100.0), (3, 200.0)]));
    let b_only = rig.expected_of(&[(&edited[1], B_RANGE)]);
    let both = rig.expected_of(&[(&edited[0], A_RANGE), (&edited[1], B_RANGE)]);
    assert_differs(&b_only, &both);

    // A と B を同じ版で変える。 B のジョブだけが終わると、B だけが新しい出力で、A は前の出力のまま
    rig.show(edited);
    assert_eq!(rig.started(), 2);
    rig.wait_inside(&renderer, 100.0);
    rig.finish(&renderer, 200.0);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    assert_tiles(&rig.column());
    rig.assert_plays(100, &b_only, "B のジョブだけが終わった後");

    // A のジョブが終わると、A も替わる
    rig.finish(&renderer, 100.0);
    assert_eq!(rendered_ranges(&rig.column()), vec![A_RANGE, B_RANGE]);
    assert_tiles(&rig.column());
    rig.assert_plays(100, &both, "A のジョブも終わった後");
    assert_eq!(rig.started(), 2);
}

#[test]
fn pm16_a_unit_whose_margin_shifted_switches_only_when_complete() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);

    // 前の版: B (+100) と C (+200) をレンダリングし終えた列 (B と C は離れている)
    let apart = phrases_with(raise_notes(vec![(3, 100.0), (5, 200.0)]));
    rig.show(apart.clone());
    rig.finish(&renderer, 100.0);
    rig.finish(&renderer, 200.0);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE, C_RANGE]);
    let column_apart = rig.column();
    let expected_apart = rig.expected_of(&[(&apart[1], B_RANGE), (&apart[2], C_RANGE)]);
    rig.assert_plays(100, &expected_apart, "B と C が離れた版");

    // B と C が近づいて、B の後ろと C の前ののりしろが縮む版 (B と C の範囲が両方ずれる)
    let close = phrases_close(raise_notes(vec![(3, 300.0), (5, 400.0)]));
    let expected_close = rig.expected_of(&[(&close[1], B_CLOSE_RANGE), (&close[2], C_CLOSE_RANGE)]);
    rig.show(close);
    assert_eq!(rig.started(), 4);
    rig.wait_inside(&renderer, 300.0);

    // C のジョブだけが終わっても、ずれた範囲 (B と C を含む範囲) がそろうまでは、前の列のまま
    rig.finish(&renderer, 400.0);
    assert!(Arc::ptr_eq(&column_apart, &rig.column()), "前の列のまま");
    assert_tiles(&rig.column());
    rig.assert_plays(100, &expected_apart, "C のジョブだけが終わった後");

    // B のジョブも終わると、一度に替わる
    rig.finish(&renderer, 300.0);
    assert_eq!(
        rendered_ranges(&rig.column()),
        vec![B_CLOSE_RANGE, C_CLOSE_RANGE]
    );
    assert_tiles(&rig.column());
    rig.assert_plays(100, &expected_close, "B と C のジョブが終わった後");
    assert_eq!(rig.started(), 4);
}

#[test]
fn pm16_a_unit_playing_a_newer_version_is_not_replaced_by_an_older_job() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);

    // 版 1: B (+100) と C (+200) をレンダリングし終えた列
    let apart = phrases_with(raise_notes(vec![(3, 100.0), (5, 200.0)]));
    rig.show(apart.clone());
    rig.finish(&renderer, 100.0);
    rig.finish(&renderer, 200.0);
    let column_apart = rig.column();
    let expected_apart = rig.expected_of(&[(&apart[1], B_RANGE), (&apart[2], C_RANGE)]);
    assert_eq!(rig.started(), 2);

    // 版 2: B と C が近づく (B と C を含む 1 つの単位になる)。 B (+300) と C (+400) のジョブが動く
    let close = phrases_close(raise_notes(vec![(3, 300.0), (5, 400.0)]));
    let expected_close = rig.expected_of(&[(&close[1], B_CLOSE_RANGE), (&close[2], C_CLOSE_RANGE)]);
    assert_differs(&expected_apart, &expected_close);
    rig.show(close);
    assert_eq!(rig.started(), 4);
    rig.wait_inside(&renderer, 300.0);
    rig.wait_inside(&renderer, 400.0);

    // 版 3: 版 1 の配置に戻し、B を +600 (版 2 のジョブが動いているので、そのジョブは出さない)、C を +200 (キャッシュにある)
    // にする。 C は版 3 の出力 (内容は版 1 と同じ) になるが、B は前のまま
    let back = phrases_with(raise_notes(vec![(3, 600.0), (5, 200.0)]));
    let expected_back = rig.expected_of(&[(&back[1], B_RANGE), (&back[2], C_RANGE)]);
    assert_differs(&expected_apart, &expected_back);
    rig.show(back);
    assert_eq!(
        rig.started(),
        4,
        "版 2 のジョブが動いている間は、B のジョブを出さない"
    );
    assert!(
        Arc::ptr_eq(&column_apart, &rig.column()),
        "列の中身は変わらない"
    );

    // 版 2 のジョブが終わっても、単位の中の C が版 3 なので、その単位は版 2 の出力に替えない
    rig.finish(&renderer, 300.0);
    assert!(Arc::ptr_eq(&column_apart, &rig.column()), "前の列のまま");
    assert_eq!(
        rig.started(),
        4,
        "版 2 の C のジョブが動いている間は、B のジョブを出さない"
    );
    rig.finish(&renderer, 400.0);
    assert!(Arc::ptr_eq(&column_apart, &rig.column()), "前の列のまま");
    assert_tiles(&rig.column());
    rig.assert_plays(100, &expected_apart, "版 2 のジョブが終わった後");
    assert_eq!(
        rig.started(),
        5,
        "版 2 のジョブがすべて終わると、版 3 の B のジョブが出る"
    );

    // 版 3 の B のジョブが終わると、B だけが替わる
    rig.finish(&renderer, 600.0);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE, C_RANGE]);
    assert_tiles(&rig.column());
    rig.assert_plays(100, &expected_back, "版 3 の B のジョブが終わった後");
    assert_eq!(rig.started(), 5);
}

#[test]
fn pm11_only_the_edited_phrase_differs_and_reset_restores_the_source() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    rig.show(phrases_with(|note| note));
    let track = rig.loaded.track;

    // B の音符を +100 にすると、B の区間はレンダリングの結果で、A と C の区間は元の音とビット単位で同じ
    assert!(rig.loaded.session.apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(3), Cents(PITCH + 100.0))],
    }));
    rig.wait_rendered(&[B_RANGE]);
    let expected = rig.expected_b(&phrases_with(raise(3, 100.0)));
    assert_differs(&expected, &rig.samples);
    rig.assert_plays(100, &expected, "B の音符を +100 にした後");

    // 元に戻すと、全体が元の音とビット単位で同じ
    assert!(rig.loaded.session.apply(Command::ResetNoteCenters {
        track,
        notes: vec![NoteId(3)],
    }));
    assert!(rendered_ranges(&rig.column()).is_empty());
    rig.assert_plays_the_source("音高を元に戻した後");
    assert_eq!(rig.started(), 1);
    assert!(rig.events.is_empty());
}

#[test]
fn pm16_a_placeholder_made_by_a_newer_version_is_not_replaced_by_an_older_job() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);
    let alpha = phrases_with(raise(3, 300.0));
    let expected_alpha = rig.expected_b(&alpha);
    assert_differs(&expected_alpha, &rig.samples);

    // 版 3: 解析結果 α で B (+300) を編集する。 そのジョブが動いている
    rig.show(alpha);
    assert_eq!(rig.started(), 1);
    rig.wait_inside(&renderer, 300.0);

    // 版 4: 解析結果を β に差し替える。 β のピッチマークがないので、B は音源を参照する置き場になる
    let beta = rig
        .loaded
        .session
        .insert_analysis_frames(analysis_frames_with(0.6));
    assert_ne!(beta, rig.analysis);
    rig.show_analysis(beta, phrases_with(raise(3, 400.0)));
    assert_eq!(rendered_ranges(&rig.column()), Vec::<SourceRange>::new());
    rig.assert_plays_the_source("β のピッチマークがない間");

    // β のピッチマークが届く (版は変わらない)。 α のジョブが動いているので、β のジョブは出ない
    let marks = rig.marks.iter().map(|mark| SourceFrame(*mark)).collect();
    rig.loaded
        .session
        .complete_pitch_marks(rig.source, beta, RATE, marks);
    assert_eq!(rig.started(), 1);

    // α のジョブが終わっても、β の置き場は α の出力に替えない。 続けて β のジョブが出る
    rig.finish(&renderer, 300.0);
    assert_eq!(rendered_ranges(&rig.column()), Vec::<SourceRange>::new());
    rig.assert_plays_the_source("α のジョブが終わった後");
    assert_eq!(rig.started(), 2);

    // β のジョブが終わると、同じ版の置き場は、その結果に替わる
    rig.finish(&renderer, 400.0);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    assert_tiles(&rig.column());
}

#[test]
fn jobs_for_different_sources_with_the_same_range_run_at_once() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);
    // 音源が違う 2 本目の歌ってみたボーカル (雑音の先頭だけ違う。 母音とピッチマークは同じ)
    let mut samples = rig.samples.clone();
    for sample in &mut samples[..1_000] {
        *sample += 0.01;
    }
    let path = tmp.write("voice-second.wav", &wav_f32(1, RATE, &samples));
    load_and_wait(&mut rig.loaded.session, TrackRole::CoverVocal, &path);
    let second = rig.loaded.session.document().tracks()[1].source;
    assert_ne!(second, rig.source);
    let marks = PitchMarks::new(
        second,
        rig.analysis,
        RATE,
        PITCH_MARK_METHOD_VERSION,
        rig.marks.iter().map(|mark| SourceFrame(*mark)).collect(),
    )
    .expect("狭義に増えるマーク");
    rig.loaded.session.insert_pitch_marks(marks);

    // 同じ版で、同じ範囲 (フレーズ B) を変える。 別の音源のジョブは、重なる範囲でも待ち合わず、同時にレンダラーに入る
    rig.show(phrases_with(raise(3, 100.0)));
    assert_eq!(rig.started(), 2);
    rig.wait_until("2 つのジョブがレンダラーに入る", |_| {
        renderer.entered(100.0) == 2
    });
    renderer.open(100.0);
    rig.wait_until("2 本のレンダリング", |session| {
        let tracks = &session.playback().snapshot().tracks;
        tracks.len() == 2
            && tracks
                .iter()
                .all(|track| rendered_ranges(&track.segments) == [B_RANGE])
    });
    assert_eq!(rig.started(), 2);
}

#[test]
fn pm13_an_older_job_does_not_bring_back_a_version_left_by_undo() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig(&tmp, 2);
    let track = rig.loaded.track;
    let set_b = |cents: f64| Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(3), Cents(PITCH + cents))],
    };
    let expected_100 = rig.expected_b(&phrases_with(raise(3, 100.0)));
    let expected_200 = rig.expected_b(&phrases_with(raise(3, 200.0)));
    let expected_300 = rig.expected_b(&phrases_with(raise(3, 300.0)));
    assert_differs(&expected_100, &expected_200);

    // +100 をキャッシュに入れる。 +200 のジョブを止めて、Undo する (+100 のまま)
    assert!(rig.loaded.session.apply(set_b(100.0)));
    rig.finish(&renderer, 100.0);
    assert!(rig.loaded.session.apply(set_b(200.0)));
    rig.wait_inside(&renderer, 200.0);
    assert!(rig.loaded.session.undo());
    rig.assert_plays(100, &expected_100, "Undo した直後");
    let column_100 = rig.column();

    // +300 にする。 +200 のジョブと重なるので、+300 のジョブは出ない
    assert!(rig.loaded.session.apply(set_b(300.0)));
    assert_eq!(rig.started(), 2);

    // +200 のジョブが終わっても、B は +100 の出力のまま。 続けて +300 のジョブが出て、終わると +300 の出力になる
    rig.finish(&renderer, 200.0);
    assert!(Arc::ptr_eq(&column_100, &rig.column()), "+100 の列のまま");
    rig.assert_plays(100, &expected_100, "+200 のジョブが終わった後");
    assert_eq!(rig.started(), 3);
    rig.finish(&renderer, 300.0);
    rig.assert_plays(100, &expected_300, "+300 のジョブが終わった後");
    assert_ne!(expected_200, expected_300);
}

// ---- f054: 揺れの倍率のドラッグの中の再生の追従 (VA8) ----

/// 有声のフレームの F0 が、解析値 (`PITCH`) の周りを ±50 セント、40 フレーム周期で揺れる解析のフレームの値。
/// ドリフトは 0 なので、モジュレーションの成分は F0 − `PITCH` になり、揺れの倍率で音が変わる。
fn wobbling_frames() -> AnalysisFrames {
    analysis_frames_with_f0(0.5, |frame| {
        PITCH + 50.0 * (2.0 * std::f64::consts::PI * frame as f64 / 40.0).sin()
    })
}

/// 音符 `id` の揺れの倍率の `manual` を `scale` にする。
fn modulate(id: u64, scale: f64) -> impl Fn(Note) -> Note {
    move |mut note| {
        if note.id == NoteId(id) {
            note.modulation_scale.manual = Some(scale);
        }
        note
    }
}

#[test]
fn va8_dragging_a_scale_replaces_the_phrase_each_time_a_job_finishes() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig_over(Rig::with_frames(&tmp, wobbling_frames()), 2);
    let track = rig.loaded.track;
    let set_scale = |scale: f64| Command::SetNoteScale {
        track,
        kind: NoteScaleKind::Modulation,
        notes: vec![NoteId(3)],
        scale,
    };
    // 門を選ぶ値: 倍率 1.5 は 5700 + 50 × 100000、1.8 は 5700 + 80 × 100000。 倍率 1.0 は 5700 (`gate_key(0.0)`)
    assert_eq!(scale_gate_key(1.0), gate_key(0.0));
    assert_eq!(scale_gate_key(1.5), 5_005_700);
    assert_eq!(scale_gate_key(1.8), 8_005_700);
    let expected_150 = rig.expected_b(&phrases_with(modulate(3, 1.5)));
    let expected_180 = rig.expected_b(&phrases_with(modulate(3, 1.8)));
    assert_differs(&expected_150, &expected_180);
    assert_differs(&expected_150, &rig.samples);
    assert_differs(&expected_180, &rig.samples);
    rig.assert_plays_the_source("ドラッグの前");

    // ドラッグを始めて 150% にする。 ジョブが動いている間は、音源のまま
    assert!(rig.loaded.session.begin_transaction());
    rig.loaded.session.update_transaction(set_scale(1.5));
    assert_eq!(rig.started(), 1);
    rig.wait_inside_key(&renderer, scale_gate_key(1.5));
    rig.assert_plays_the_source("150% のジョブが動いている間");

    // ジョブが終わると、離す前に 150% の出力に替わる
    rig.finish_key(&renderer, scale_gate_key(1.5));
    assert!(rig.loaded.session.in_transaction(), "まだ離していない");
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_150, "150% のジョブが終わった後");

    // 続けて 180% にする。 ジョブが動いている間は、150% の出力のまま
    rig.loaded.session.update_transaction(set_scale(1.8));
    assert_eq!(rig.started(), 2);
    rig.wait_inside_key(&renderer, scale_gate_key(1.8));
    rig.assert_plays(100, &expected_150, "180% のジョブが動いている間");

    // ジョブが終わると、離す前に 180% の出力に替わる
    rig.finish_key(&renderer, scale_gate_key(1.8));
    assert!(rig.loaded.session.in_transaction(), "まだ離していない");
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    rig.assert_plays(100, &expected_180, "180% のジョブが終わった後");

    // 離すと、180% の出力のまま (ジョブを出し直さない)
    assert!(rig.loaded.session.commit_transaction());
    rig.assert_plays(100, &expected_180, "離した後");
    assert_eq!(rig.started(), 2);
    assert!(rig.events.is_empty());
}

// ---- f055: 描いたカーブが再生の音に反映される (CD7・CD8・CD15) ----

/// 音符 `id` に、描いたカーブを持たせる。 `spans` は区間ごとの (元音源時刻, 有効な中心音高からの相対値) の列。
fn curved(id: u64, spans: Vec<Vec<(u64, f64)>>) -> impl Fn(Note) -> Note {
    move |mut note| {
        if note.id == NoteId(id) {
            let spans = spans
                .iter()
                .map(|points| {
                    CurveSpan::new(
                        points
                            .iter()
                            .map(|&(frame, relative)| (SourceFrame(frame), Cents(relative)))
                            .collect(),
                    )
                    .expect("点が 2 つ以上で、時刻が狭義に増える")
                })
                .collect();
            note.curve_override =
                Some(CurveOverride::new(spans, note.src).expect("区間が音符の中にある"));
        }
        note
    }
}

/// `from` から `to` まで (含む) の `HOP` ごとの時刻に、同じ値 `value` を置いた点の列。
fn flat_line<T: Copy>(from: u64, to: u64, value: T) -> Vec<(u64, T)> {
    (from..=to)
        .step_by(HOP)
        .map(|frame| (frame, value))
        .collect()
}

/// 音高の絶対値 (セント) の点の列を、`DrawNoteCurve` の `points` にする。
fn draw_points(line: &[(u64, f64)]) -> Vec<(SourceFrame, Cents)> {
    line.iter()
        .map(|&(frame, cents)| (SourceFrame(frame), Cents(cents)))
        .collect()
}

/// レンダリングの範囲を記録して、`PsolaRenderer` で描くレンダラー。 フレーズのジョブが出た回数を、範囲で数える。
struct RangeRecordingRenderer {
    ranges: Mutex<Vec<SourceRange>>,
}

impl RangeRecordingRenderer {
    fn new() -> Arc<RangeRecordingRenderer> {
        Arc::new(RangeRecordingRenderer {
            ranges: Mutex::new(Vec::new()),
        })
    }

    /// 範囲が `range` のジョブの数。
    fn jobs_for(&self, range: SourceRange) -> usize {
        self.ranges
            .lock()
            .expect("ロック")
            .iter()
            .filter(|recorded| **recorded == range)
            .count()
    }
}

impl VoiceRenderer for RangeRecordingRenderer {
    fn method(&self) -> &'static str {
        "range-recording-1"
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        self.ranges.lock().expect("ロック").push(input.range);
        PsolaRenderer.render(input)
    }
}

struct Quiet;

impl AnalysisProgress for Quiet {
    fn report(&self, _fraction: f64) {}
    fn is_cancelled(&self) -> bool {
        false
    }
}

/// `samples` を `Pyin` で測った、解析のフレーム (ホップ 240) ごとの F0 (セント)。 有声でないフレームは `None`。
pub(crate) fn measure_f0(samples: &[f32]) -> Vec<Option<f64>> {
    let track = Pyin::new()
        .estimate(samples, RATE, &Quiet)
        .expect("キャンセルしない");
    assert_eq!(track.hop().0, HOP as u64);
    track
        .frames()
        .iter()
        .map(|frame| frame.f0.map(|cents| cents.0))
        .collect()
}

/// 測定した F0 `measured` の、時刻が `center ± half` のフレームの、時刻が続く有声の測定点どうしの F0 の差の絶対値の最大
/// (セント) と、窓の中のフレームの数、そのうち有声のフレームの数を返す。 有声でないフレームは飛ばし、その前後の有声の値を
/// 比べる (段差をまたぐフレームを `Pyin` が有声と判定しなくても、段差の組を除かない)。
fn largest_f0_step(measured: &[Option<f64>], center: usize, half: usize) -> (f64, usize, usize) {
    let window: Vec<Option<f64>> = (0..measured.len())
        .filter(|frame| (frame * HOP).abs_diff(center) <= half)
        .map(|frame| measured[frame])
        .collect();
    let voiced: Vec<f64> = window.iter().copied().flatten().collect();
    let largest = voiced
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0_f64, f64::max);
    (largest, window.len(), voiced.len())
}

/// `center` の前後 30 ms (1440 サンプル。 13 フレーム) の F0 に段差がないことを確かめる: 時刻が続く有声の測定点どうしの差の
/// 最大が 200 セントより小さく、窓の中の 13 フレームがすべて有声と判定されている (段差は、`Pyin` が有声と判定しない
/// フレームを作りやすいので、有声でないフレームがあれば、差の最大が小さくても落とす)。
#[track_caller]
fn assert_no_f0_step(measured: &[Option<f64>], center: usize, what: &str) {
    let (largest, frames, voiced) = largest_f0_step(measured, center, 1_440);
    println!(
        "[{what}] 隣り合う有声の測定点の差の最大 {largest:.1} セント (窓 {frames} フレームのうち有声 {voiced})"
    );
    assert!(largest < 200.0, "{what}: F0 の差の最大 {largest} セント");
    assert_eq!(frames, 13, "{what}: 窓のフレームの数");
    assert_eq!(voiced, 13, "{what}: 窓の中の有声のフレームの数");
}

/// 測定した F0 `measured` の、時刻が `from..=to` の有声のフレームの中央値 (セント)。 有声のフレームが 5 つ未満なら panic する。
#[track_caller]
pub(crate) fn median_f0(measured: &[Option<f64>], from: usize, to: usize) -> f64 {
    let mut values: Vec<f64> = (0..measured.len())
        .filter(|frame| (from..=to).contains(&(frame * HOP)))
        .filter_map(|frame| measured[frame])
        .collect();
    assert!(
        values.len() >= 5,
        "有声のフレームが少ない: {}",
        values.len()
    );
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

impl Rig {
    /// 出したジョブがすべて結果を届けるまで待つ。 動いているジョブがあると、範囲の重なる新しいジョブは出ないので、
    /// ジョブの数を確かめる前に使う。 出したジョブの数は、待つたびに読み直す。
    #[track_caller]
    pub(crate) fn wait_jobs_finished(&mut self) {
        self.wait_until("ジョブの結果", |session| {
            session.render_results_received_for_test() >= session.render_jobs_started_for_test()
        });
    }
}

/// 解析結果のあるドキュメント (編集値なし) の `Rig`。 レンダラーは範囲を記録する。
fn recording_rig(tmp: &TempDir, phrases: Vec<Arc<Phrase>>) -> (Rig, Arc<RangeRecordingRenderer>) {
    let mut rig = Rig::new(tmp);
    let renderer = RangeRecordingRenderer::new();
    rig.loaded
        .session
        .set_voice_renderer_for_test(renderer.clone());
    rig.insert_marks();
    rig.show(phrases);
    (rig, renderer)
}

/// B の音符 (識別子 3、`[19200, 24000)`) の、描いたカーブの区間 (母音の中。 点は `HOP` の倍数)。
const DRAW_FROM: u64 = 19_920;
const DRAW_TO: u64 = 23_040;

#[test]
fn cd8_a_curve_only_phrase_renders_and_same_curves_reuse_the_result() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = recording_rig(&tmp, phrases_with(|note| note));
    let track = rig.loaded.track;
    // 描く値は、音符の中心音高 (`PITCH`) より 200 セントと 400 セント高い一定の値。 相対値で書いた期待値の版も作る
    let draw = |cents: f64| Command::DrawNoteCurve {
        track,
        note: NoteId(3),
        points: draw_points(&flat_line(DRAW_FROM, DRAW_TO, PITCH + cents)),
    };
    let expected_a = rig.expected_b(&phrases_with(curved(
        3,
        vec![flat_line(DRAW_FROM, DRAW_TO, 200.0)],
    )));
    let expected_b = rig.expected_b(&phrases_with(curved(
        3,
        vec![flat_line(DRAW_FROM, DRAW_TO, 400.0)],
    )));
    assert_differs(&expected_a, &expected_b);
    assert_differs(&expected_a, &rig.samples);
    assert_differs(&expected_b, &rig.samples);
    rig.assert_plays_the_source("描く前");
    assert_eq!(rig.started(), 0, "前提: ジョブはない");

    // 1. カーブ A を描くと、描いたカーブだけを持つフレーズがレンダリングされる
    assert!(rig.loaded.session.apply(draw(200.0)));
    assert_eq!(rig.started(), 1, "A を描くとジョブが出る");
    rig.wait_jobs_finished();
    rig.wait_rendered(&[B_RANGE]);
    rig.assert_plays(100, &expected_a, "A を描いた後");
    assert_eq!(renderer.jobs_for(B_RANGE), 1);

    // 2. カーブ B を描く。 キャッシュキーが違うので、ジョブが増える
    assert!(rig.loaded.session.apply(draw(400.0)));
    assert_eq!(rig.started(), 2, "B を描くとジョブが増える");
    rig.wait_jobs_finished();
    rig.assert_plays(100, &expected_b, "B を描いた後");
    assert_eq!(renderer.jobs_for(B_RANGE), 2);

    // 3. Undo で A に戻す。 A の結果はキャッシュにあるので、ジョブは増えない
    assert!(rig.loaded.session.undo());
    rig.settle();
    assert_eq!(rig.started(), 2, "A に戻してもジョブは増えない");
    rig.assert_plays(100, &expected_a, "A に戻した後");
    assert_eq!(renderer.jobs_for(B_RANGE), 2);
    assert!(rig.events.is_empty());
}

/// CD7 (再生の出力の部分): 描いた区間がフレーズの最後の音符の終わりまであり、その先も有声が続くとき、レンダリングの
/// 範囲の端の前後 30 ms で、再生の出力の F0 の隣り合う測定点の差が 200 セントより小さい。 足りない分のつなぎは、
/// 描いた区間の内側に入る (範囲の端に最も近い測定点が元の F0 にそろう)。
///
/// フレーズは、母音 A (`[4800, 14400)`) の前半の音符 (識別子 1、`[4800, 9600)`) だけを持つ。 後半の有声の区間は、
/// どのフレーズにもなく、音源のまま鳴る。 レンダリングの範囲は `[3840, 10560)` で、描いた区間の最後の点 (9360) から範囲の
/// 最後のサンプル (10559) まで 1199 サンプル (30 ms の 1440 サンプルより短い)。
#[test]
fn cd7_range_edge_has_no_step_in_playback() {
    const RANGE_END: usize = 10_560;
    let tmp = TempDir::new("render-playback");
    let first_half = |note: &Note| note.id == NoteId(1);
    let phrases: Vec<Arc<Phrase>> = phrases_with(|note| note)
        .iter()
        .enumerate()
        .map(|(index, phrase)| {
            if index == 0 {
                let notes = phrase.notes().iter().filter(|n| first_half(n)).cloned();
                Arc::new(Phrase::new(notes.collect()).expect("順に並んだ音符"))
            } else {
                Arc::clone(phrase)
            }
        })
        .collect();
    let (mut rig, _renderer) = recording_rig(&tmp, phrases);
    let track = rig.loaded.track;
    let drawn_from = 5_280;
    let drawn_to = 9_360;
    // 描く値は、中心音高より 300 セント高い一定の値
    assert!(rig.loaded.session.apply(Command::DrawNoteCurve {
        track,
        note: NoteId(1),
        points: draw_points(&flat_line(drawn_from, drawn_to, PITCH + 300.0)),
    }));
    assert_eq!(rig.started(), 1, "描くとジョブが出る");
    rig.wait_jobs_finished();
    let a_range = span_of(3_840, RANGE_END as u64);
    rig.wait_rendered(&[a_range]);
    let output = rig.loaded.play_from_the_start(100, 0);
    // 前提: 範囲の端の前後で、出力は元の音と、範囲の中で違い、範囲の外で同じ
    let rendered = &output.left[3_840..RANGE_END];
    assert!(
        rendered
            .iter()
            .zip(&rig.samples[3_840..RANGE_END])
            .any(|(a, b)| a.to_bits() != b.to_bits()),
        "範囲の中は、描いたカーブでレンダリングされている"
    );
    assert_bit_identical(
        &output.left[RANGE_END..],
        &rig.samples[RANGE_END..],
        "範囲の外は元の音",
    );
    let measured = measure_f0(&output.left);
    // 描いた区間の中 (つなぎの外) は、描いた値 (中心音高 + 300 セント) で鳴る
    let drawn_f0 = median_f0(&measured, 6_240, 8_400);
    println!(
        "[CD7 描いた区間] F0 の中央値 {drawn_f0:.1} (期待 {})",
        PITCH + 300.0
    );
    assert!(
        (drawn_f0 - (PITCH + 300.0)).abs() <= 15.0,
        "描いた区間の F0 の中央値 {drawn_f0}"
    );
    // 範囲の端の前後 30 ms で、F0 に段差がない
    assert_no_f0_step(&measured, RANGE_END, "CD7 範囲の端 (のりしろ 960)");
}

/// 4 つのフレーズ: A (音符 1・2)、母音 B を 2 つのフレーズに分けた前半 (音符 3、`[19200, 24000)`) と後半 (音符 4、
/// `[24000, 28800)`)、C (音符 5・6)。 前半と後半は接している。
fn phrases_with_split_b() -> Vec<Arc<Phrase>> {
    let whole = phrases_with(|note| note);
    let notes_of = |phrase: &Arc<Phrase>, id: u64| -> Vec<Note> {
        phrase
            .notes()
            .iter()
            .filter(|note| note.id == NoteId(id))
            .cloned()
            .collect()
    };
    let phrase_of = |notes: Vec<Note>| Arc::new(Phrase::new(notes).expect("順に並んだ音符"));
    vec![
        Arc::clone(&whole[0]),
        phrase_of(notes_of(&whole[1], 3)),
        phrase_of(notes_of(&whole[1], 4)),
        Arc::clone(&whole[2]),
    ]
}

/// 前半のフレーズ (音符 3) のレンダリングの範囲 (前は A まで 4800 でのりしろ 960、後ろは接しているのでのりしろなし)。
const FRONT_RANGE: SourceRange = span_of(18_240, 24_000);
/// 後半のフレーズ (音符 4) のレンダリングの範囲 (前は接しているのでのりしろなし、後ろは C まで 4800 でのりしろ 960)。
const BACK_RANGE: SourceRange = span_of(24_000, 29_760);
/// 前半と後半の境。
const SPLIT: usize = 24_000;

/// 音符 `note` に、中心音高より `relative` セント高い一定の値を `from..=to` で描く。
fn draw_flat(rig: &mut Rig, note: u64, from: u64, to: u64, relative: f64) {
    let track = rig.loaded.track;
    assert!(rig.loaded.session.apply(Command::DrawNoteCurve {
        track,
        note: NoteId(note),
        points: draw_points(&flat_line(from, to, PITCH + relative)),
    }));
}

/// CD15 (再生の出力の部分): 別のフレーズにある接する 2 つの音符を、それぞれ境まで 600 セント違う値で描いても、
/// 再生の出力で境の前後 30 ms の F0 に段差がない。 両側のレンダリングの範囲の端が、境でそろうため。
#[test]
fn cd15_cross_phrase_boundary_has_no_step() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = recording_rig(&tmp, phrases_with_split_b());
    // 前半の最後の点 (23760) まで +300、後半の最初の点 (24000) から -300
    draw_flat(&mut rig, 3, 20_160, 23_760, 300.0);
    assert_eq!(rig.started(), 1, "前半を描くとジョブが出る");
    rig.wait_jobs_finished();
    draw_flat(&mut rig, 4, 24_000, 27_600, -300.0);
    rig.wait_jobs_finished();
    rig.wait_rendered(&[FRONT_RANGE, BACK_RANGE]);
    assert_eq!(
        renderer.jobs_for(FRONT_RANGE),
        2,
        "前半は、点が取り除かれて作り直す"
    );
    assert_eq!(renderer.jobs_for(BACK_RANGE), 1);

    let output = rig.loaded.play_from_the_start(100, 0);
    // 前提: 境の前後は、どちらも描いたカーブでレンダリングされた音
    for range in [FRONT_RANGE, BACK_RANGE] {
        let (start, end) = (range.start.0 as usize, range.end.0 as usize);
        assert!(
            output.left[start..end]
                .iter()
                .zip(&rig.samples[start..end])
                .any(|(a, b)| a.to_bits() != b.to_bits()),
            "{range:?} はレンダリングされている"
        );
    }
    let measured = measure_f0(&output.left);
    // 前半は +300、後半は -300 (どちらもつなぎの外) で鳴る
    let front_f0 = median_f0(&measured, 20_640, 22_560);
    let back_f0 = median_f0(&measured, 25_920, 27_600);
    println!(
        "[CD15 前半] F0 の中央値 {front_f0:.1} (期待 {})",
        PITCH + 300.0
    );
    println!(
        "[CD15 後半] F0 の中央値 {back_f0:.1} (期待 {})",
        PITCH - 300.0
    );
    assert!(
        (front_f0 - (PITCH + 300.0)).abs() <= 15.0,
        "前半の F0 の中央値 {front_f0}"
    );
    assert!(
        (back_f0 - (PITCH - 300.0)).abs() <= 15.0,
        "後半の F0 の中央値 {back_f0}"
    );
    assert_no_f0_step(&measured, SPLIT, "CD15 別のフレーズの境");
}

/// CD7 (再生の出力の部分。 のりしろが 0 の範囲の端): 描いた区間がフレーズの最後の音符の終わりまであり、その先も有声が続き、
/// 範囲の端がのりしろなしで音符の終わりにあるとき、再生の出力の範囲の端の前後 30 ms で F0 に段差がない。
///
/// 前半のフレーズ (音符 3、範囲 `[18240, 24000)`) だけを、20160〜23760 で +300 セントに描く。 後半 (音符 4) は描かないので、
/// 24000 から先は音源のまま鳴る。 範囲の端の規則がなければ、24000 で +250 セント近い段差が出る。
#[test]
fn cd7_range_edge_without_margin_has_no_step_in_playback() {
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = recording_rig(&tmp, phrases_with_split_b());
    draw_flat(&mut rig, 3, 20_160, 23_760, 300.0);
    assert_eq!(rig.started(), 1, "描くとジョブが出る");
    rig.wait_jobs_finished();
    rig.wait_rendered(&[FRONT_RANGE]);
    assert_eq!(renderer.jobs_for(FRONT_RANGE), 1);
    assert_eq!(renderer.jobs_for(BACK_RANGE), 0);

    let output = rig.loaded.play_from_the_start(100, 0);
    // 前提: 範囲の中はレンダリングされ、範囲の外 (後半) は元の音とビット単位で同じ
    assert!(
        output.left[18_240..24_000]
            .iter()
            .zip(&rig.samples[18_240..24_000])
            .any(|(a, b)| a.to_bits() != b.to_bits()),
        "範囲の中は、描いたカーブでレンダリングされている"
    );
    assert_bit_identical(
        &output.left[24_000..],
        &rig.samples[24_000..],
        "範囲の外は元の音",
    );
    let measured = measure_f0(&output.left);
    let drawn_f0 = median_f0(&measured, 20_640, 22_560);
    println!(
        "[CD7 のりしろ 0 の描いた区間] F0 の中央値 {drawn_f0:.1} (期待 {})",
        PITCH + 300.0
    );
    assert!(
        (drawn_f0 - (PITCH + 300.0)).abs() <= 15.0,
        "描いた区間の F0 の中央値 {drawn_f0}"
    );
    assert_no_f0_step(&measured, SPLIT, "CD7 範囲の端 (のりしろ 0)");
}

/// CD15 (キャッシュの部分): 後半のフレーズの音符だけを描き直したとき、前半のフレーズのジョブは、前半の音符の点が
/// 取り除かれたときだけ出る。 点は、後半に描く区間の始まりの 30 ms 前から取り除かれる。
/// - 取り除かれる: 前半の音符に、境から 30 ms 以内の点がある。
/// - 取り除かれない: 前半の音符の点は、境から 30 ms より遠い。
///
/// どちらも、描き直す前に、前半のジョブの結果が届くまで待ってから基準を取る。
#[test]
fn cd15_previous_phrase_key_changes_only_when_its_points_are_removed() {
    for (name, front_last, front_job_expected) in [
        // 前半の最後の点は 23760 で、境 (24000) から 240 サンプル (5 ms) 手前
        ("境から 30 ms 以内に点がある", 23_760, 2),
        // 前半の最後の点は 22560 で、境からちょうど 1440 サンプル (30 ms) 手前。 後半の区間の始まりの 30 ms 前と同じ時刻で、
        // 取り除かれる (境の内側)
        ("境からちょうど 30 ms の点がある", 22_560, 2),
        // 前半の最後の点は 22320 で、境から 1680 サンプル (35 ms) 手前。 取り除かれない (境の外側。 22560 の 1 つ前の点)
        ("境から 30 ms 以内に点がない", 22_320, 1),
    ] {
        let tmp = TempDir::new("render-playback");
        let (mut rig, renderer) = recording_rig(&tmp, phrases_with_split_b());
        draw_flat(&mut rig, 3, 20_160, front_last, 300.0);
        rig.wait_jobs_finished();
        assert_eq!(renderer.jobs_for(FRONT_RANGE), 1, "{name}: 前提");
        assert_eq!(renderer.jobs_for(BACK_RANGE), 0, "{name}: 前提");
        let started = rig.started();

        // 後半の音符を描く
        draw_flat(&mut rig, 4, 24_000, 27_600, -300.0);
        rig.wait_jobs_finished();
        assert_eq!(
            renderer.jobs_for(BACK_RANGE),
            1,
            "{name}: 後半は、描くとジョブが出る"
        );
        assert_eq!(
            renderer.jobs_for(FRONT_RANGE),
            front_job_expected,
            "{name}: 前半のジョブの数"
        );
        assert_eq!(
            rig.started(),
            started + front_job_expected as u64,
            "{name}: ジョブの合計"
        );
        // どちらの場合も、境の前後に段差がない
        let output = rig.loaded.play_from_the_start(100, 0);
        let measured = measure_f0(&output.left);
        assert_no_f0_step(&measured, SPLIT, &format!("CD15 {name}"));
    }
}

// ---- f061: お手本なしのピッチ補正の再生とレンダリング (PC13・PC14・PC15・PC18) ----

/// 音符 (識別子 1〜6) ごとの中心音高の解析値。 どれも 100 の整数倍から外れていて、キーなしの補正率 1.0 の目標の音は
/// 5700、5800、5800、5700、5600、5600。 変化量 (目標 − 解析値) は -40、+40、+40、-40、-30、-40 セント。
const CORRECTION_BASES: [f64; 6] = [5_740.0, 5_760.0, 5_760.0, 5_740.0, 5_630.0, 5_640.0];
/// 補正率 1.0 の目標の音 (`CORRECTION_BASES` と同じ順)。
const CORRECTION_TARGETS: [f64; 6] = [5_700.0, 5_800.0, 5_800.0, 5_700.0, 5_600.0, 5_600.0];
/// 補正率 1.0 の変化量 (`CORRECTION_BASES` と同じ順)。
const CORRECTION_SHIFTS: [f64; 6] = [-40.0, 40.0, 40.0, -40.0, -30.0, -40.0];
/// 目標の音から決まる、フレーズ A・B・C の最初の音符の門を選ぶ値。
const GATE_A: i64 = 5_700;
const GATE_B: i64 = 5_800;
const GATE_C: i64 = 5_600;
/// f047 のつなぎの幅の上限 (50 ms) を、48 kHz のフレームで表した値。
const RAMP_FRAMES: u64 = 2_400;

fn base_of(id: NoteId) -> f64 {
    CORRECTION_BASES[id.0 as usize - 1]
}

/// 音符の中心音高の解析値を `CORRECTION_BASES` にする。
fn with_correction_base(mut note: Note) -> Note {
    note.center.base = Cents(base_of(note.id));
    note
}

/// 音符の中心音高の補正の値を、補正率 1.0 の目標の音にする (コマンドを使わずに、期待する版を作る)。
fn with_correction_target(note: Note) -> Note {
    let mut note = with_correction_base(note);
    note.center.auto = Some(Cents(CORRECTION_TARGETS[note.id.0 as usize - 1]));
    note
}

/// 解析のフレームの値。 有声のフレームの F0 は、音符の中心音高の解析値に、ビブラート (5.5 Hz、振れ幅 30 セント) と
/// ドリフト (0.8 Hz、振れ幅 20 セント) を足した値。 音符が変わると F0 の中心が変わる。
fn correction_frames() -> AnalysisFrames {
    let time_of = |frame: usize| (frame * HOP) as f64 / f64::from(RATE);
    let drift_of =
        move |frame: usize| 20.0 * (2.0 * std::f64::consts::PI * 0.8 * time_of(frame)).sin();
    let f0_of = move |frame: usize| {
        let position = (frame * HOP) as u64;
        let base = PHRASE_NOTES
            .iter()
            .flatten()
            .find(|(_, start, end)| (*start..*end).contains(&position))
            .map_or(PITCH, |(id, _, _)| base_of(NoteId(*id)));
        let vibrato = 30.0 * (2.0 * std::f64::consts::PI * 5.5 * time_of(frame)).sin();
        base + drift_of(frame) + vibrato
    };
    analysis_frames_with_f0_and_drift(0.5, f0_of, drift_of)
}

/// 補正の前の `Rig`。 3 つのフレーズの音符の解析値は `CORRECTION_BASES` で、補正の値も手の値もない。
fn correction_rig(tmp: &TempDir) -> Rig {
    let mut rig = Rig::with_frames(tmp, correction_frames());
    rig.insert_marks();
    rig.show(phrases_with(with_correction_base));
    rig
}

/// ドキュメントの歌ってみたボーカルのトラックのフレーズ。
fn document_phrases(rig: &Rig) -> Vec<Arc<Phrase>> {
    rig.loaded.session.document().tracks()[0]
        .analysis
        .as_ref()
        .expect("解析結果がある")
        .phrases
        .clone()
}

/// ドキュメントの音符を、識別子の順に並べたもの。
fn document_notes(rig: &Rig) -> Vec<Note> {
    document_phrases(rig)
        .iter()
        .flat_map(|phrase| phrase.notes().to_vec())
        .collect()
}

/// フレーズ A・B・C のレンダリングのキャッシュキー。 音源・解析・ピッチマークの値は固定とし、フレーズの音符だけで決まる。
fn render_keys(phrases: &[Arc<Phrase>]) -> Vec<RenderKey> {
    [A_RANGE, B_RANGE, C_RANGE]
        .iter()
        .zip(phrases)
        .map(|(range, phrase)| {
            RenderKey::new(
                SourceHash([1; 32]),
                AnalysisHash([2; 32]),
                PitchMarksHash([3; 32]),
                phrase,
                *range,
                RATE,
                "pc-key-test-1",
            )
        })
        .collect()
}

#[test]
fn pc13_correction_keeps_vibrato_and_drift_shape() {
    let tmp = TempDir::new("render-playback");
    let mut rig = correction_rig(&tmp);
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    // 前提: 揺れがある (音符 1 の F0 の幅が 40 セントを超える)
    let f0 = |frame: usize| rig.frames.f0()[frame].expect("有声").0;
    let spread = |frames: std::ops::Range<usize>| {
        let values: Vec<f64> = frames.map(f0).collect();
        values.iter().copied().fold(f64::MIN, f64::max)
            - values.iter().copied().fold(f64::MAX, f64::min)
    };
    assert!(spread(20..40) > 40.0, "ビブラートとドリフトがある");

    // 隣の音符との境から RAMP_FRAMES 以上離れたフレームを確かめる。 f047 のつなぎは、境の前後それぞれ RAMP_FRAMES の
    // 幅の線形な補間で、端 (境から RAMP_FRAMES ちょうど) の重みは 0 か 1 になる。 端のフレームは、その音符自身の変化量と
    // 等しい値になるので、確かめる範囲に含める (境からの距離が RAMP_FRAMES 以上)
    let mut checked = 0;
    for phrase in document_phrases(&rig) {
        let curve = target_pitch_curve(&phrase, &rig.frames);
        let boundary = phrase.notes()[1].src.start.0;
        for note in phrase.notes() {
            let shift = note.center.auto.expect("補正した").0 - note.center.base.0;
            assert_eq!(
                shift,
                CORRECTION_SHIFTS[note.id.0 as usize - 1],
                "音符 {}",
                note.id.0
            );
            for frame in (note.src.start.0 / HOP as u64)..(note.src.end.0 / HOP as u64) {
                let frame = frame as usize;
                if ((frame * HOP) as u64).abs_diff(boundary) < RAMP_FRAMES {
                    continue;
                }
                let target = curve[frame].expect("有声のフレーム").0;
                assert!(
                    (target - f0(frame) - shift).abs() <= 1e-6,
                    "音符 {} のフレーム {frame}: 目標 {target} F0 {} 変化量 {shift}",
                    note.id.0,
                    f0(frame)
                );
                checked += 1;
            }
        }
    }
    // 1 つの音符に 20 フレーム。 前の音符の 31..=39 の 9 フレームと、後ろの音符の 40..=49 の 10 フレームを除いて、
    // 1 つのフレーズで 11 + 10 = 21 フレーム、3 つのフレーズで 63 フレーム
    assert_eq!(checked, 63);

    // 前提: 境の前後のつなぎの中では、変化量は 2 つの音符の間を線形につなぐ (境から 5 フレーム後で -40 と +40 の 3/4 の点)
    let curve_a = target_pitch_curve(&document_phrases(&rig)[0], &rig.frames);
    let shift_at = |frame: usize| curve_a[frame].expect("有声").0 - f0(frame);
    assert!((shift_at(40) - 0.0).abs() <= 1e-6, "境の変化量");
    assert!(
        (shift_at(45) - 20.0).abs() <= 1e-6,
        "境から 5 フレーム後の変化量"
    );
}

#[test]
fn pc14_amount_0_and_clear_are_bit_identical() {
    let tmp = TempDir::new("render-playback");
    let mut rig = correction_rig(&tmp);
    rig.assert_plays_the_source("補正の前");

    // 補正率 0.0 では、すべての音符の補正の値が解析値と同じ値で、ジョブが出ず、出力は元の音とビット単位で同じ
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 0.0,
        timings: Vec::new()
    }));
    for note in document_notes(&rig) {
        assert_eq!(
            note.center.auto,
            Some(note.center.base),
            "音符 {}",
            note.id.0
        );
        assert!(!note.has_render_edit(), "音符 {}", note.id.0);
    }
    rig.settle();
    assert_eq!(rig.started(), 0);
    assert!(rendered_ranges(&rig.column()).is_empty());
    rig.assert_plays_the_source("補正率 0.0");

    // 補正率 1.0 では、補正の値が解析値と違う音符を含むフレーズがレンダリングされる
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    for note in document_notes(&rig) {
        assert_ne!(
            note.center.auto,
            Some(note.center.base),
            "音符 {}",
            note.id.0
        );
        assert!(note.has_render_edit(), "音符 {}", note.id.0);
    }
    assert_eq!(rig.started(), 3);
    rig.wait_jobs_finished();
    rig.wait_rendered(&[A_RANGE, B_RANGE, C_RANGE]);
    let targets = phrases_with(with_correction_target);
    let expected = rig.expected_of(&[
        (&targets[0], A_RANGE),
        (&targets[1], B_RANGE),
        (&targets[2], C_RANGE),
    ]);
    assert_differs(&expected, &rig.samples);
    rig.assert_plays(100, &expected, "補正率 1.0");
    let keys_full = render_keys(&document_phrases(&rig));

    // 補正を消すと、ジョブが出ず、出力は元の音とビット単位で同じ
    assert!(rig.loaded.session.apply(Command::ClearPitchCorrection));
    assert!(rendered_ranges(&rig.column()).is_empty());
    rig.assert_plays_the_source("補正を消した後");
    assert_eq!(rig.started(), 3);

    // 同じ版 (補正率 1.0) にかけ直すと、同じキャッシュキーで、キャッシュの結果がすぐ使われる (ジョブは出ない)
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    assert_eq!(render_keys(&document_phrases(&rig)), keys_full);
    rig.poll();
    assert_eq!(
        rendered_ranges(&rig.column()),
        vec![A_RANGE, B_RANGE, C_RANGE]
    );
    rig.assert_plays(100, &expected, "同じ版にかけ直した直後");
    assert_eq!(rig.started(), 3);

    // 補正の値が違う版 (補正率 0.5) は、3 つのフレーズとも別のキャッシュキーで、新しくジョブが出る
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 0.5,
        timings: Vec::new()
    }));
    let keys_half = render_keys(&document_phrases(&rig));
    for (index, (full, half)) in keys_full.iter().zip(&keys_half).enumerate() {
        assert_ne!(full, half, "フレーズ {index}");
    }
    assert_eq!(rig.started(), 6);
}

#[test]
fn pc15_apply_while_playing_switches_per_phrase() {
    // 「再生中」は、PM16 と同じく、再生のスナップショットに版を知らせる経路で確かめる。
    // 鳴っている途中の切り替え (クロスフェード) は、f049 のエンジンのテスト
    // (`vox-engine/src/engine/live_switch_tests.rs`) が受け持つ。
    let tmp = TempDir::new("render-playback");
    let (mut rig, renderer) = gated_rig_over(Rig::with_frames(&tmp, correction_frames()), 3);
    rig.show(phrases_with(with_correction_base));
    let targets = phrases_with(with_correction_target);
    let b_only = rig.expected_of(&[(&targets[1], B_RANGE)]);
    let a_and_b = rig.expected_of(&[(&targets[0], A_RANGE), (&targets[1], B_RANGE)]);
    let all = rig.expected_of(&[
        (&targets[0], A_RANGE),
        (&targets[1], B_RANGE),
        (&targets[2], C_RANGE),
    ]);
    assert_differs(&b_only, &rig.samples);
    assert_differs(&b_only, &a_and_b);
    assert_differs(&a_and_b, &all);

    // 3 つのフレーズを変える。 3 つのジョブがレンダラーに入って止まっている間は、元の音のまま
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    assert_eq!(rig.started(), 3);
    for key in [GATE_A, GATE_B, GATE_C] {
        rig.wait_inside_key(&renderer, key);
    }
    rig.assert_plays_the_source("3 つのジョブが動いている間");

    // 2 つ目のフレーズ (B) のジョブだけが終わると、B だけが補正後の出力で、A と C は補正前のまま
    rig.finish_key(&renderer, GATE_B);
    assert_eq!(rendered_ranges(&rig.column()), vec![B_RANGE]);
    assert_tiles(&rig.column());
    rig.assert_plays(100, &b_only, "B のジョブだけが終わった後");

    // A のジョブが終わると A も替わり、C はまだ補正前のまま
    rig.finish_key(&renderer, GATE_A);
    assert_eq!(rendered_ranges(&rig.column()), vec![A_RANGE, B_RANGE]);
    assert_tiles(&rig.column());
    rig.assert_plays(100, &a_and_b, "A のジョブも終わった後");

    // 残りの C のジョブが終わると、すべて補正後の出力になる
    rig.finish_key(&renderer, GATE_C);
    assert_eq!(
        rendered_ranges(&rig.column()),
        vec![A_RANGE, B_RANGE, C_RANGE]
    );
    assert_tiles(&rig.column());
    rig.assert_plays(100, &all, "すべてのジョブが終わった後");
    assert_eq!(rig.started(), 3);
}

#[test]
fn pc18_clear_keeps_manual_pitch_and_muted_output() {
    let tmp = TempDir::new("render-playback");
    let mut rig = correction_rig(&tmp);
    let track = rig.loaded.track;

    // 補正率 1.0 で補正した後に、A の 2 つの音符 (識別子 1・2) の音高を手で直し、B の 2 つの音符 (識別子 3・4) に
    // カーブを描き、C の音符 (識別子 5) を無音にする。 C の音符 6 は補正の値だけを持つ
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    rig.wait_jobs_finished();
    assert!(rig.loaded.session.apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(1), Cents(5_900.0)), (NoteId(2), Cents(5_650.0))],
    }));
    rig.wait_jobs_finished();
    for (note, from, to) in [(3, DRAW_FROM, DRAW_TO), (4, 24_720, 27_840)] {
        assert!(rig.loaded.session.apply(Command::DrawNoteCurve {
            track,
            note: NoteId(note),
            points: draw_points(&flat_line(from, to, 5_900.0)),
        }));
        rig.wait_jobs_finished();
    }
    assert!(rig.loaded.session.apply(Command::SetNotesMuted {
        track,
        notes: vec![NoteId(5)],
        muted: true,
    }));
    rig.wait_jobs_finished();
    rig.wait_rendered(&[A_RANGE, B_RANGE, C_RANGE]);
    let autos: Vec<Option<f64>> = document_notes(&rig)
        .iter()
        .map(|note| note.center.auto.map(|auto| auto.0))
        .collect();
    assert_eq!(
        autos,
        CORRECTION_TARGETS.map(Some).to_vec(),
        "前提: すべての音符が補正の値を持つ"
    );
    let keys_before = render_keys(&document_phrases(&rig));
    let before = rig.loaded.play_from_the_start(100, 0);
    let started = rig.started();

    // 補正を消す。 手で音高を直した音符 (1・2) のフレーズは変わらず、ジョブも出ない (`center.manual` が残る)。
    // 出るジョブは B と C の 2 つ (描いたカーブを持つ音符 3・4 と、無音の音符 5・6 の補正の値が消える。 f080)
    assert!(rig.loaded.session.apply(Command::ClearPitchCorrection));
    let autos: Vec<Option<f64>> = document_notes(&rig)
        .iter()
        .map(|note| note.center.auto.map(|auto| auto.0))
        .collect();
    assert_eq!(
        autos,
        vec![None; 6],
        "描いたカーブを持つ音符 (3・4) の補正の値も消える"
    );
    assert_eq!(rig.started(), started + 2, "B と C のジョブが出る");
    rig.wait_jobs_finished();
    assert_eq!(
        rendered_ranges(&rig.column()),
        vec![A_RANGE, B_RANGE, C_RANGE],
        "補正を消した後も、3 つのフレーズがレンダリングされている"
    );
    let keys_after = render_keys(&document_phrases(&rig));
    let after = rig.loaded.play_from_the_start(100, 0);

    // A のキャッシュキーは変わらず、出力 (B の前まで) はビット単位で同じ
    assert_eq!(keys_before[0], keys_after[0], "A のキャッシュキー");
    assert_ne!(
        keys_before[1], keys_after[1],
        "前提: B のキャッシュキーは変わる"
    );
    assert_ne!(
        keys_before[2], keys_after[2],
        "前提: C のキャッシュキーは変わる"
    );
    let b_start = B_RANGE.start.0 as usize;
    assert_differs(&before.left[..b_start], &rig.samples[..b_start]);
    assert_bit_identical(
        &after.left[..b_start],
        &before.left[..b_start],
        "A の出力 (左)",
    );
    assert_bit_identical(
        &after.right[..b_start],
        &before.right[..b_start],
        "A の出力 (右)",
    );
    // 前提: B の中の、描いたカーブを持つ音符の出力は、補正の値が消えると中心音高が解析値に戻るので変わる
    let b_end = C_RANGE.start.0 as usize;
    assert_differs(&before.left[b_start..b_end], &after.left[b_start..b_end]);
    // 前提: C の中の補正の値だけを持つ音符 6 の出力は、補正を消すと変わる
    assert_differs(&before.left[38_640..43_200], &after.left[38_640..43_200]);

    // 無音の音符 5 (`[33600, 38400)`) は、範囲の内側の両端の 5 ms (240 フレーム) を除いて、前も後も 0
    let (silent_from, silent_to) = (33_600 + 240, 38_400 - 240);
    assert!(
        rig.samples[silent_from..silent_to]
            .iter()
            .any(|sample| sample.abs() > 0.02),
        "前提: 元の音は、その範囲で無音ではない"
    );
    for (name, output) in [("前", &before), ("後", &after)] {
        for (channel, samples) in [("左", &output.left), ("右", &output.right)] {
            assert!(
                samples[silent_from..silent_to]
                    .iter()
                    .all(|sample| *sample == 0.0),
                "補正を消す{name}の無音の音符 ({channel}) が 0 ではない"
            );
        }
    }
}

// ---- f080: 手で直した音符は、補正をかけても取り消しても出力が変わらない (E1・E2) ----

/// E1 の音符 (識別子 1〜6) の、補正をかける時点の手で直した値 (描いたカーブを除く)。 `with_manual` が偽なら `center.manual` を
/// 持たない音符 (印が付く)、真ならすべて `center.manual` を持つ音符 (印は付かない)。 4 つの条件 (`center.manual`、描いたカーブ、
/// 倍率が 100% 以外、無音) が、そろって現れる。 描いたカーブは `draw_e1_curves` が描く。
/// - 偽: 1 描いたカーブ、2 揺れの倍率、3 ふらつきの倍率、4 無音、5 描いたカーブと無音、6 揺れとふらつきの倍率
/// - 真: 1 `center.manual` だけ、2 描いたカーブ、3 揺れの倍率、4 ふらつきの倍率、5 無音、6 無音と揺れの倍率
fn e1_hand_edit(with_manual: bool) -> impl Fn(Note) -> Note {
    move |note| {
        let mut note = with_correction_base(note);
        let id = note.id.0;
        if with_manual {
            note.center.manual = Some(Cents(note.center.base.0 + 150.0));
            match id {
                3 => note.modulation_scale.manual = Some(1.5),
                4 => note.drift_scale.manual = Some(0.5),
                5 => note.muted = true,
                6 => {
                    note.muted = true;
                    note.modulation_scale.manual = Some(1.5);
                }
                _ => {}
            }
        } else {
            match id {
                2 => note.modulation_scale.manual = Some(1.5),
                3 => note.drift_scale.manual = Some(0.5),
                4 => note.muted = true,
                5 => note.muted = true,
                6 => {
                    note.modulation_scale.manual = Some(1.5);
                    note.drift_scale.manual = Some(0.5);
                }
                _ => {}
            }
        }
        note
    }
}

/// `e1_hand_edit(with_manual)` の描いたカーブ (音符の範囲の中で、解析値より 200 セント高い一定の値)。
fn draw_e1_curves(rig: &mut Rig, with_manual: bool) {
    let notes: &[u64] = if with_manual { &[2] } else { &[1, 5] };
    for &id in notes {
        let &(_, start, end) = PHRASE_NOTES
            .iter()
            .flatten()
            .find(|(note, _, _)| *note == id)
            .expect("音符がある");
        let track = rig.loaded.track;
        assert!(rig.loaded.session.apply(Command::DrawNoteCurve {
            track,
            note: NoteId(id),
            points: draw_points(&flat_line(
                start + 240,
                end - 240,
                base_of(NoteId(id)) + 200.0
            )),
        }));
        rig.wait_jobs_finished();
    }
}

/// 音符ごとの有効な中心音高。
fn effective_centers(rig: &Rig) -> Vec<Cents> {
    document_notes(rig)
        .iter()
        .map(Note::effective_center)
        .collect()
}

/// すべての音符が手で直した音符のトラックで、補正をかける前・補正の後・取り消しの後の再生の出力 (隣の音符とのつなぎを含む。
/// トラックの全体) が左右ともビット単位で同じで、レンダリングのキャッシュキーも変わらず、ジョブも出ない。
fn assert_hand_edited_track_plays_the_same(with_manual: bool) {
    let name = if with_manual {
        "manual あり"
    } else {
        "manual なし"
    };
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::with_frames(&tmp, correction_frames());
    rig.insert_marks();
    rig.show(phrases_with(e1_hand_edit(with_manual)));
    draw_e1_curves(&mut rig, with_manual);
    rig.wait_jobs_finished();
    rig.wait_rendered(&[A_RANGE, B_RANGE, C_RANGE]);
    let notes = document_notes(&rig);
    assert!(
        notes.iter().all(Note::is_hand_edited),
        "{name}: 前提: すべての音符が手で直した音符"
    );
    assert!(
        notes.iter().all(|note| note.center.auto.is_none()),
        "{name}: 前提: 補正の値がない"
    );
    // 4 つの条件が、それぞれ 1 つ以上の音符に現れる
    assert!(notes.iter().any(|note| note.center.manual.is_some()) == with_manual);
    assert!(notes.iter().any(|note| note.curve_override.is_some()));
    assert!(
        notes
            .iter()
            .any(|note| note.modulation_scale.manual.is_some())
    );
    assert!(notes.iter().any(|note| note.muted));

    let centers = effective_centers(&rig);
    let manuals: Vec<_> = notes.iter().map(|note| note.center.manual).collect();
    let keys = render_keys(&document_phrases(&rig));
    let before = rig.loaded.play_from_the_start(100, 0);
    assert_differs(&before.left, &rig.samples);
    let started = rig.started();

    // 補正 (補正率 1.0)。 すべての音符に補正の値が書かれ、印は `center.manual` を持たない音符だけに付く
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    rig.settle();
    let applied = document_notes(&rig);
    for note in &applied {
        let index = note.id.0 as usize - 1;
        assert_eq!(
            note.center.auto,
            Some(Cents(CORRECTION_TARGETS[index])),
            "{name}: 音符 {} の補正の値",
            note.id.0
        );
        assert_eq!(
            note.pitch_correction_held, !with_manual,
            "{name}: 音符 {} の印",
            note.id.0
        );
        assert_eq!(note.center.manual, manuals[index], "{name}: 手で直した音高");
    }
    assert_eq!(
        effective_centers(&rig),
        centers,
        "{name}: 補正の後の中心音高"
    );
    assert_eq!(
        render_keys(&document_phrases(&rig)),
        keys,
        "{name}: 補正の後のキャッシュキー"
    );
    assert_eq!(rig.started(), started, "{name}: 補正でジョブは出ない");
    let after_apply = rig.loaded.play_from_the_start(100, 0);
    assert_bit_identical(
        &after_apply.left,
        &before.left,
        &format!("{name}: 補正の後 (左)"),
    );
    assert_bit_identical(
        &after_apply.right,
        &before.right,
        &format!("{name}: 補正の後 (右)"),
    );

    // 取り消し
    assert!(rig.loaded.session.apply(Command::ClearPitchCorrection));
    rig.settle();
    for note in document_notes(&rig) {
        let index = note.id.0 as usize - 1;
        assert_eq!(
            note.center.auto, None,
            "{name}: 音符 {} の補正の値",
            note.id.0
        );
        assert!(
            !note.pitch_correction_held,
            "{name}: 音符 {} の印",
            note.id.0
        );
        assert_eq!(note.center.manual, manuals[index], "{name}: 手で直した音高");
    }
    assert_eq!(
        effective_centers(&rig),
        centers,
        "{name}: 取り消しの後の中心音高"
    );
    assert_eq!(
        render_keys(&document_phrases(&rig)),
        keys,
        "{name}: 取り消しの後のキャッシュキー"
    );
    assert_eq!(rig.started(), started, "{name}: 取り消しでジョブは出ない");
    let after_clear = rig.loaded.play_from_the_start(100, 0);
    assert_bit_identical(
        &after_clear.left,
        &before.left,
        &format!("{name}: 取り消しの後 (左)"),
    );
    assert_bit_identical(
        &after_clear.right,
        &before.right,
        &format!("{name}: 取り消しの後 (右)"),
    );
}

#[test]
fn e1_hand_edited_notes_without_manual_play_the_same_through_apply_and_clear() {
    assert_hand_edited_track_plays_the_same(false);
}

#[test]
fn e1_hand_edited_notes_with_manual_play_the_same_through_apply_and_clear() {
    assert_hand_edited_track_plays_the_same(true);
}

#[test]
fn e2_notes_that_are_not_hand_edited_change_while_the_hand_edited_phrase_does_not() {
    // フレーズ A (音符 1・2) だけが手で直した音符 (1 は無音、2 は揺れの倍率)。 B と C (音符 3〜6) は手で直していない
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::with_frames(&tmp, correction_frames());
    rig.insert_marks();
    rig.show(phrases_with(|note| {
        let mut note = with_correction_base(note);
        match note.id.0 {
            1 => note.muted = true,
            2 => note.modulation_scale.manual = Some(1.5),
            _ => {}
        }
        note
    }));
    rig.wait_jobs_finished();
    rig.wait_rendered(&[A_RANGE]);
    let before = rig.loaded.play_from_the_start(100, 0);

    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    rig.wait_jobs_finished();
    rig.wait_rendered(&[A_RANGE, B_RANGE, C_RANGE]);
    let notes = document_notes(&rig);
    assert!(notes[..2].iter().all(|note| note.pitch_correction_held));
    assert!(notes[2..].iter().all(|note| !note.pitch_correction_held));
    assert!(notes[2..].iter().all(|note| note.center.auto.is_some()));
    let after = rig.loaded.play_from_the_start(100, 0);

    // A の範囲 (B の手前まで) は、左右ともビット単位で同じ。 B と C は補正で動く
    let b_start = B_RANGE.start.0 as usize;
    assert_bit_identical(
        &after.left[..b_start],
        &before.left[..b_start],
        "A の出力 (左)",
    );
    assert_bit_identical(
        &after.right[..b_start],
        &before.right[..b_start],
        "A の出力 (右)",
    );
    assert_differs(&before.left[b_start..], &after.left[b_start..]);
    assert_differs(&before.right[b_start..], &after.right[b_start..]);
    // B と C の出力は、補正の値の高さで直接描いた結果と同じ
    let targets = phrases_with(with_correction_target);
    let b_direct = rig.direct(&targets[1], B_RANGE);
    let c_direct = rig.direct(&targets[2], C_RANGE);
    let (b_from, b_to) = (B_RANGE.start.0 as usize, B_RANGE.end.0 as usize);
    let (c_from, c_to) = (C_RANGE.start.0 as usize, C_RANGE.end.0 as usize);
    assert_bit_identical(&after.left[b_from..b_to], &b_direct.samples, "B の出力");
    assert_bit_identical(&after.left[c_from..c_to], &c_direct.samples, "C の出力");
}

// ---- f078: 補正前の列は、編集を当てた区間でも音源のまま ----

#[test]
fn f078_the_uncorrected_stream_is_the_whole_source_even_where_notes_are_edited() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    let edited = phrases_with(raise(3, 100.0));
    rig.show(edited.clone());
    rig.wait_rendered(&[B_RANGE]);
    let direct = rig.direct(&edited[1], B_RANGE);
    let corrected = rig.replaced(&[(B_RANGE, &direct.samples)]);
    assert_ne!(corrected, rig.samples, "前提: 補正後は音源と違う");

    rig.loaded
        .session
        .set_compare_target(CompareTarget::Uncorrected);

    let track = Arc::clone(&rig.loaded.session.playback().snapshot().tracks[0].segments);
    assert_eq!(
        rendered_ranges(&track),
        vec![B_RANGE],
        "補正後の列は変わらない"
    );
    let snapshot = Arc::clone(rig.loaded.session.playback().snapshot());
    let vocal = &snapshot.tracks[0];
    assert_eq!(vocal.compare, CompareRoute::Overlay);
    assert_eq!(vocal.input_version, 1, "入力の版番号");
    let uncorrected = vocal.uncorrected.as_ref().expect("補正前の列");
    assert_eq!(uncorrected.len(), 1);
    assert_eq!(range_of(&uncorrected[0]), span_of(0, TOTAL as u64));
    assert!(is_source(&uncorrected[0]));

    // 出力は、補正後 + 音源のまま (ビット単位)
    let expected: Vec<f32> = corrected
        .iter()
        .zip(&rig.samples)
        .map(|(corrected, source)| corrected + source)
        .collect();
    rig.assert_plays(100, &expected, "補正後と補正前の和");
}

// ---- f086: 変わっていないフレーズのレンダリングのキーを使い回す (N5・N6・N7) ----

/// 3 つのフレーズのすべての音符に、手の値 (中心音高 +50 セント) を持たせたもの。 3 つとも `Render` の要素になる。
fn all_edited() -> Vec<Arc<Phrase>> {
    phrases_with(raise_notes(vec![
        (1, 50.0),
        (2, 50.0),
        (3, 50.0),
        (4, 50.0),
        (5, 50.0),
        (6, 50.0),
    ]))
}

/// 音符の列から作ったフレーズ。
fn phrase_of(notes: Vec<Note>) -> Arc<Phrase> {
    Arc::new(Phrase::new(notes).expect("順に並んだ音符"))
}

/// 呼び出したスレッドで `RenderKey::new` を再生の計画が呼んだ数。
pub(crate) fn key_builds() -> usize {
    crate::segment_planner::RENDER_KEY_BUILDS.with(std::cell::Cell::get)
}

impl Rig {
    /// ドキュメントの今の解析結果から、独立に作ったレンダリングのキー (`Render` の要素の順)。
    fn fresh_keys(&mut self) -> Vec<RenderKey> {
        let marks_hash = self.loaded.session.insert_pitch_marks(self.pitch_marks());
        let analysis = self.loaded.session.document().tracks()[0]
            .analysis
            .clone()
            .expect("解析結果がある");
        vox_render::plan_segments(&analysis.phrases, FrameCount(TOTAL as u64), RATE)
            .into_iter()
            .filter_map(|planned| match planned {
                vox_render::PlannedSegment::Render { phrase, range } => Some(RenderKey::new(
                    self.source,
                    analysis.frames,
                    marks_hash,
                    &phrase,
                    range,
                    RATE,
                    PsolaRenderer.method(),
                )),
                vox_render::PlannedSegment::Source(_) => None,
            })
            .collect()
    }

    /// 再生の計画が持っているキーが、独立に作ったキーと等しい。
    #[track_caller]
    fn assert_keys_fresh(&mut self, what: &str) {
        let planned = self
            .loaded
            .session
            .playback()
            .planned_keys(self.loaded.track);
        let fresh = self.fresh_keys();
        assert!(
            !fresh.is_empty(),
            "{what}: 前提: レンダリングする要素がある"
        );
        assert_eq!(planned, fresh, "{what}");
    }

    pub(crate) fn set_center(&mut self, note: u64, raise: f64) -> bool {
        let track = self.loaded.track;
        self.loaded.session.apply(Command::SetNoteCenters {
            track,
            centers: vec![(NoteId(note), Cents(PITCH + raise))],
        })
    }
}

fn marked_rig(tmp: &TempDir) -> Rig {
    marked_rig_with(Rig::new(tmp))
}

fn marked_rig_with(mut rig: Rig) -> Rig {
    rig.insert_marks();
    rig.show(all_edited());
    rig
}

#[test]
fn n5_reused_keys_equal_fresh_keys_after_a_note_value_change_and_undo_redo() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    rig.assert_keys_fresh("最初");

    assert!(rig.set_center(3, 150.0));
    rig.assert_keys_fresh("音符の音高の変更");
    assert!(rig.set_center(3, 200.0));
    rig.assert_keys_fresh("もう一度変更");
    assert!(rig.loaded.session.undo());
    rig.assert_keys_fresh("Undo");
    assert!(rig.loaded.session.undo());
    rig.assert_keys_fresh("もう一度 Undo");
    assert!(rig.loaded.session.redo());
    rig.assert_keys_fresh("Redo");
}

#[test]
fn n5_reused_keys_equal_fresh_keys_when_only_a_neighbour_moves_the_range() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    let before = document_phrases(&rig);
    // B の最初の音符の始まりを A に近づける。 A はそのまま (同じ `Arc`) で、レンダリングの範囲の後ろだけが縮む
    let moved = |note: &Note| {
        let mut moved = note.clone();
        if note.id == NoteId(3) {
            moved.src = span_of(15_000, 24_000);
        }
        moved
    };
    let neighbour = phrase_of(before[1].notes().iter().map(moved).collect());
    rig.show(vec![
        Arc::clone(&before[0]),
        neighbour,
        Arc::clone(&before[2]),
    ]);
    rig.assert_keys_fresh("隣の音符が動いた");
    let keys = rig.loaded.session.playback().planned_keys(rig.loaded.track);
    assert_ne!(
        keys[0],
        render_keys_of(&mut rig, &before)[0],
        "前提: A の範囲が変わった"
    );
}

/// 解析結果が `phrases` だったときの、独立に作ったキー。
fn render_keys_of(rig: &mut Rig, phrases: &[Arc<Phrase>]) -> Vec<RenderKey> {
    let marks_hash = rig.loaded.session.insert_pitch_marks(rig.pitch_marks());
    vox_render::plan_segments(phrases, FrameCount(TOTAL as u64), RATE)
        .into_iter()
        .filter_map(|planned| match planned {
            vox_render::PlannedSegment::Render { phrase, range } => Some(RenderKey::new(
                rig.source,
                rig.analysis,
                marks_hash,
                &phrase,
                range,
                RATE,
                PsolaRenderer.method(),
            )),
            vox_render::PlannedSegment::Source(_) => None,
        })
        .collect()
}

#[test]
fn n5_reused_keys_equal_fresh_keys_after_split_merge_and_phrase_boundary_changes() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    let track = rig.loaded.track;
    assert!(rig.loaded.session.apply(Command::SplitNote {
        track,
        note: NoteId(4),
        at: SourceFrame(26_400),
        timings: None,
        quantizes: None,
        settled: Vec::new(),
    }));
    rig.assert_keys_fresh("音符の分割");
    assert!(rig.loaded.session.apply(Command::MergeNotes {
        track,
        notes: vec![NoteId(4), NoteId(100)],
        timings: Vec::new(),
        quantizes: Vec::new(),
        settled: Vec::new(),
    }));
    rig.assert_keys_fresh("音符の結合");
    // フレーズの境が変わる: B を 2 つのフレーズに分ける (A と C は同じ `Arc`)
    let before = document_phrases(&rig);
    let notes = before[1].notes().to_vec();
    rig.show(vec![
        Arc::clone(&before[0]),
        phrase_of(vec![notes[0].clone()]),
        phrase_of(vec![notes[1].clone()]),
        Arc::clone(&before[2]),
    ]);
    rig.assert_keys_fresh("フレーズの分割");
    rig.show(before);
    rig.assert_keys_fresh("フレーズの結合");
}

#[test]
fn n5_reused_keys_equal_fresh_keys_when_pitch_marks_arrive() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    // ピッチマークがない間は、キーがない
    rig.show(all_edited());
    assert!(
        rig.loaded
            .session
            .playback()
            .planned_keys(rig.loaded.track)
            .is_empty()
    );
    rig.complete_marks();
    rig.assert_keys_fresh("ピッチマークが届いた");
    assert!(rig.set_center(3, 150.0));
    rig.assert_keys_fresh("届いた後の変更");
}

#[test]
fn n5_reused_keys_equal_fresh_keys_when_the_analysis_is_replaced() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    let phrases = document_phrases(&rig);
    // 同じフレーズ (同じ `Arc`) のまま、解析のフレームの値だけが別のものに替わる
    let replaced = rig
        .loaded
        .session
        .insert_analysis_frames(analysis_frames_with(0.7));
    let old = rig.analysis;
    rig.analysis = replaced;
    rig.insert_marks();
    rig.show_analysis(replaced, phrases.clone());
    rig.assert_keys_fresh("解析のフレームの値の置き換え");
    // 元の解析結果に戻す
    rig.analysis = old;
    rig.show_analysis(old, phrases);
    rig.assert_keys_fresh("解析のフレームの値を戻した");
}

/// 1 回の更新で再生の計画が `RenderKey::new` を呼んだ数。
pub(crate) fn builds_during(rig: &mut Rig, update: impl FnOnce(&mut Rig)) -> usize {
    let before = key_builds();
    update(rig);
    key_builds() - before
}

#[test]
fn n6_a_pitch_drag_update_builds_keys_only_for_the_changed_phrase() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    let track = rig.loaded.track;
    let drag = |raise: f64| Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(3), Cents(PITCH + raise))],
    };

    assert!(rig.loaded.session.begin_transaction());
    // 変わったフレーズは B の 1 つだけ
    assert_eq!(
        builds_during(&mut rig, |rig| rig
            .loaded
            .session
            .update_transaction(drag(150.0))),
        1
    );
    assert_eq!(
        builds_during(&mut rig, |rig| rig
            .loaded
            .session
            .update_transaction(drag(200.0))),
        1
    );
    // 同じ値への更新は、`apply_to` がドキュメントを変えない (`None` を返す) ので、`update_transaction` は仮の版を置き換えず、
    // 再生にも知らせない。 計画を作り直さず 0
    assert_eq!(
        builds_during(&mut rig, |rig| rig
            .loaded
            .session
            .update_transaction(drag(200.0))),
        0
    );
    assert!(rig.loaded.session.commit_transaction());
    rig.assert_keys_fresh("ドラッグの後");
}

#[test]
fn n6_a_slider_drag_update_builds_keys_only_for_the_changed_phrase() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    let track = rig.loaded.track;
    let scale = |scale: f64| Command::SetNoteScale {
        track,
        kind: NoteScaleKind::Drift,
        notes: vec![NoteId(5)],
        scale,
    };

    assert!(rig.loaded.session.begin_transaction());
    for value in [0.5, 0.25] {
        assert_eq!(
            builds_during(&mut rig, |rig| rig
                .loaded
                .session
                .update_transaction_from_base(scale(value))),
            1
        );
    }
    // 同じ値への更新は、仮の版が変わらない (`same_content` が真で置き換えない) ので、計画を作り直さず 0
    assert_eq!(
        builds_during(&mut rig, |rig| rig
            .loaded
            .session
            .update_transaction_from_base(scale(0.25))),
        0
    );
    rig.assert_keys_fresh("スライダーのドラッグの途中");
}

#[test]
fn n6_a_replan_without_a_changed_phrase_builds_no_keys() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    let track = rig.loaded.track;
    let set_volume = |db: f64| Command::SetVolume { track, db };

    assert!(rig.loaded.session.begin_transaction());
    // 前提: 使い回さない計画なら、音量の更新でも計画を作り直し、3 つのフレーズのキーをすべて作る
    rig.loaded.session.set_key_reuse_for_test(false);
    assert_eq!(
        builds_during(&mut rig, |rig| rig
            .loaded
            .session
            .update_transaction(set_volume(-3.0))),
        3
    );
    // 使い回す計画なら、仮の版は変わるが (計画は作り直される)、フレーズは変わらないのでキーは 0
    rig.loaded.session.set_key_reuse_for_test(true);
    assert_eq!(
        builds_during(&mut rig, |rig| rig
            .loaded
            .session
            .update_transaction(set_volume(-6.0))),
        0
    );
    assert_eq!(rig.loaded.session.document().tracks()[0].volume_db, -6.0);
    rig.assert_keys_fresh("音量の更新の後");
}

#[test]
fn n6_the_other_track_does_not_build_keys() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    assert!(rig.loaded.session.apply(Command::AddTrack {
        role: TrackRole::CoverVocal,
        source: rig.source,
        name: "second".to_owned(),
    }));
    rig.show(all_edited());

    // 2 本あるうち、1 本目だけの B が変わる。 キーを作るのは 1 本目の B の 1 回だけ
    assert_eq!(
        builds_during(&mut rig, |rig| assert!(rig.set_center(3, 150.0))),
        1
    );
}

#[test]
fn n6_a_phrase_whose_range_changed_builds_a_key_too() {
    let tmp = TempDir::new("render-playback");
    let mut rig = marked_rig(&tmp);
    let before = document_phrases(&rig);
    let moved = |note: &Note| {
        let mut moved = note.clone();
        if note.id == NoteId(3) {
            moved.src = span_of(15_000, 24_000);
        }
        moved
    };
    let neighbour = phrase_of(before[1].notes().iter().map(moved).collect());

    // 変わったフレーズ B (新しい `Arc`) と、範囲が変わった A (同じ `Arc`) の 2 つ。 C は変わらない
    let builds = builds_during(&mut rig, |rig| {
        rig.show(vec![
            Arc::clone(&before[0]),
            neighbour,
            Arc::clone(&before[2]),
        ]);
    });
    assert_eq!(builds, 2);
    rig.assert_keys_fresh("範囲が変わった");
}

/// 再生の出力 (左チャンネル) の列を、(ドラッグの前、音高のドラッグの後、スライダーのドラッグの後) の順に返す。
/// 途中で、ドラッグ 1 回が Undo 1 回で戻ること (スライダーの後の Undo は音高のドラッグの後の出力に、続く Undo は
/// ドラッグの前の出力に、ビット単位で戻ること) も確かめる。 `reuse` が偽なら、毎回キーを作り直す計画で行う。
fn dragged_outputs(tmp: &TempDir, reuse: bool) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    // 揺れのある F0 にして、揺れの倍率で音が変わるようにする
    let mut rig = marked_rig_with(Rig::with_frames(tmp, wobbling_frames()));
    rig.loaded.session.set_key_reuse_for_test(reuse);
    let track = rig.loaded.track;
    rig.wait_jobs_finished();
    let baseline = rig.loaded.play_from_the_start(100, 0).left;

    assert!(rig.loaded.session.begin_transaction());
    for raise in [150.0, 200.0, 250.0] {
        rig.loaded
            .session
            .update_transaction(Command::SetNoteCenters {
                track,
                centers: vec![(NoteId(3), Cents(PITCH + raise))],
            });
        rig.wait_jobs_finished();
    }
    assert!(rig.loaded.session.commit_transaction());
    let pitch_dragged = rig.loaded.play_from_the_start(100, 0).left;

    assert!(rig.loaded.session.begin_transaction());
    for scale in [0.5, 0.25] {
        rig.loaded
            .session
            .update_transaction_from_base(Command::SetNoteScale {
                track,
                kind: NoteScaleKind::Modulation,
                notes: vec![NoteId(5)],
                scale,
            });
        rig.wait_jobs_finished();
    }
    assert!(rig.loaded.session.commit_transaction());
    let slider_dragged = rig.loaded.play_from_the_start(100, 0).left;

    // 1 回のドラッグは 1 回の Undo で戻る
    assert!(rig.loaded.session.undo());
    rig.wait_jobs_finished();
    assert_bit_identical(
        &rig.loaded.play_from_the_start(100, 0).left,
        &pitch_dragged,
        "スライダーのドラッグを Undo",
    );
    assert!(rig.loaded.session.undo());
    rig.wait_jobs_finished();
    assert_bit_identical(
        &rig.loaded.play_from_the_start(100, 0).left,
        &baseline,
        "音高のドラッグを Undo",
    );
    (baseline, pitch_dragged, slider_dragged)
}

#[test]
fn n7_dragging_plays_the_same_with_and_without_reusing_keys() {
    let tmp_reuse = TempDir::new("render-playback");
    let tmp_rebuild = TempDir::new("render-playback");
    let reused = dragged_outputs(&tmp_reuse, true);
    let rebuilt = dragged_outputs(&tmp_rebuild, false);

    assert_ne!(reused.0, reused.1, "前提: ドラッグで音が変わる");
    assert_ne!(reused.1, reused.2, "前提: スライダーで音が変わる");
    assert_bit_identical(&reused.0, &rebuilt.0, "ドラッグの前");
    assert_bit_identical(&reused.1, &rebuilt.1, "音高のドラッグの後");
    assert_bit_identical(&reused.2, &rebuilt.2, "スライダーのドラッグの後");
}

// ---- f096: 開始位置補正は、再生とレンダリングの範囲 (`src`) を動かさない (T6) ----

/// フレーズ B の音符 3 を手で動かし (レンダリングする)、フレーズ C の音符 5・6 は手の値を解析値と同じにした (補正率 0% に
/// 当たる。 レンダリングしない) 3 つのフレーズ。 フレーズ A は編集がない。
fn edited_zero_percent_and_untouched() -> Vec<Arc<Phrase>> {
    phrases_with(|note| {
        let note = raise(3, 100.0)(note);
        if matches!(note.id, NoteId(5) | NoteId(6)) {
            equal_manuals(note)
        } else {
            note
        }
    })
}

/// `samples` がすべて 0 (符号は問わない)。
#[track_caller]
pub(crate) fn assert_silent(samples: &[f32], what: &str) {
    assert!(
        samples
            .iter()
            .all(|sample| sample.to_bits() & 0x7FFF_FFFF == 0),
        "{what}: 0 でないサンプルがある"
    );
}

/// 編集のある文書を表示し、レンダリングを待ったトラックの開始位置補正を `offset` フレームにした `Rig`。
fn offset_rig(tmp: &TempDir, offset: i64) -> Rig {
    let mut rig = Rig::new(tmp);
    rig.insert_marks();
    rig.show(edited_zero_percent_and_untouched());
    rig.wait_rendered(&[B_RANGE]);
    if offset != 0 {
        let track = rig.loaded.track;
        assert!(rig.loaded.session.apply(Command::SetOffset {
            track,
            samples: FrameOffset(offset),
        }));
        rig.wait_jobs_finished();
    }
    rig
}

/// 補正 0 の出力が `corrected` で、補正 1000 の出力が先頭の 1000 フレームの無音の後に同じものになること。
/// 編集していない部分と補正率 0% の部分は、元のサンプルとビット単位で同じ。
#[track_caller]
fn assert_playback_shifts_by_1000(zero: &mut Rig, shifted: &mut Rig, corrected: &[f32]) {
    for buffer in [100, 4_096] {
        // 補正後の流れだけ。 先頭の 1000 フレームは無音で、その後は補正 0 のトラックと同じ
        let reference = zero.loaded.play_from_the_start(buffer, 0);
        assert_output(&reference, corrected, "補正 0 の出力");
        let out = shifted.loaded.play_from_the_start(buffer, 1_000);
        assert_eq!(out.left.len(), TOTAL + 1_000);
        assert_silent(&out.left[..1_000], "先頭の無音 (左)");
        assert_silent(&out.right[..1_000], "先頭の無音 (右)");
        assert_bit_identical(&out.left[1_000..], corrected, "補正 1000 の出力 (左)");
        assert_bit_identical(&out.right[1_000..], corrected, "補正 1000 の出力 (右)");
        // 編集していない部分と補正率 0% の部分は、元のサンプルとビット単位で同じ
        for (from, to) in [(0, 18_240), (29_760, TOTAL)] {
            assert_bit_identical(
                &out.left[1_000 + from..1_000 + to],
                &zero.samples[from..to],
                "編集していない部分 (左)",
            );
            assert_bit_identical(
                &out.right[1_000 + from..1_000 + to],
                &zero.samples[from..to],
                "編集していない部分 (右)",
            );
        }
    }
}

#[test]
fn t6_an_offset_shifts_the_playback_and_keeps_the_rendered_range_and_samples() {
    let tmp_zero = TempDir::new("render-playback");
    let tmp_offset = TempDir::new("render-playback");
    let mut zero = offset_rig(&tmp_zero, 0);
    let mut shifted = offset_rig(&tmp_offset, 1_000);

    // 編集した部分の範囲は、補正 0 のトラックと同じ `src` の範囲 (literal)
    let expected_ranges = [
        span_of(0, 18_240),
        span_of(18_240, 29_760),
        span_of(29_760, 48_000),
    ];
    for (rig, what) in [(&zero, "補正 0"), (&shifted, "補正 1000")] {
        let ranges: Vec<SourceRange> = rig.column().iter().map(range_of).collect();
        assert_eq!(ranges, expected_ranges, "{what} の列の範囲");
        assert_eq!(
            rendered_ranges(&rig.column()),
            vec![B_RANGE],
            "{what} のレンダリングした範囲"
        );
    }
    // 補正の変更で、レンダリングし直さない
    assert_eq!(shifted.started(), zero.started(), "出したジョブの数");

    // 編集した部分は、直接描いた結果。 編集していない部分と補正率 0% の部分は、元の音
    let edited = edited_zero_percent_and_untouched();
    let direct = zero.direct(&edited[1], B_RANGE);
    assert_eq!(direct.range, B_RANGE);
    let corrected = zero.replaced(&[(B_RANGE, &direct.samples)]);
    assert_ne!(corrected, zero.samples, "前提: 編集した部分は元の音と違う");
    assert_eq!(corrected[..18_240], zero.samples[..18_240]);
    assert_eq!(corrected[29_760..], zero.samples[29_760..]);

    assert_playback_shifts_by_1000(&mut zero, &mut shifted, &corrected);

    // 補正前の流れを足した再生 (補正後 + 音源のまま) も、同じだけずれるだけ
    for rig in [&mut zero, &mut shifted] {
        rig.loaded
            .session
            .set_compare_target(CompareTarget::Uncorrected);
    }
    let both: Vec<f32> = corrected
        .iter()
        .zip(&zero.samples)
        .map(|(corrected, source)| corrected + source)
        .collect();
    assert_output(
        &zero.loaded.play_from_the_start(100, 0),
        &both,
        "補正 0 の補正後と補正前の和",
    );
    let out = shifted.loaded.play_from_the_start(100, 1_000);
    assert_silent(&out.left[..1_000], "補正前の流れを含む先頭の無音");
    assert_silent(&out.right[..1_000], "補正前の流れを含む先頭の無音 (右)");
    assert_bit_identical(
        &out.left[1_000..],
        &both,
        "補正 1000 の補正後と補正前の和 (左)",
    );
    assert_bit_identical(
        &out.right[1_000..],
        &both,
        "補正 1000 の補正後と補正前の和 (右)",
    );
}

/// 編集のない文書を表示し、開始位置補正を `offset` フレームにしてから、コマンドで音符を編集してレンダリングを待った `Rig`。
/// 編集の結果は `edited_zero_percent_and_untouched` と同じ中心音高になる。
fn offset_then_edit_rig(tmp: &TempDir, offset: i64) -> Rig {
    let mut rig = Rig::new(tmp);
    rig.insert_marks();
    rig.show(phrases_with(|note| note));
    let track = rig.loaded.track;
    if offset != 0 {
        assert!(rig.loaded.session.apply(Command::SetOffset {
            track,
            samples: FrameOffset(offset),
        }));
    }
    assert!(rig.loaded.session.apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(3), Cents(PITCH + 100.0))],
    }));
    // 解析値と同じ手の値 (補正率 0%)
    assert!(rig.loaded.session.apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(5), Cents(PITCH)), (NoteId(6), Cents(PITCH))],
    }));
    rig.wait_rendered(&[B_RANGE]);
    rig.wait_jobs_finished();
    rig
}

#[test]
fn t6_editing_after_an_offset_renders_and_plays_the_same_apart_from_the_offset() {
    let tmp_zero = TempDir::new("render-playback");
    let tmp_offset = TempDir::new("render-playback");
    let mut zero = offset_then_edit_rig(&tmp_zero, 0);
    let mut shifted = offset_then_edit_rig(&tmp_offset, 1_000);
    assert_eq!(
        shifted.loaded.session.document().tracks()[0].offset,
        FrameOffset(1_000)
    );

    let expected_ranges = [
        span_of(0, 18_240),
        span_of(18_240, 29_760),
        span_of(29_760, 48_000),
    ];
    for (rig, what) in [(&zero, "補正 0"), (&shifted, "補正 1000")] {
        let ranges: Vec<SourceRange> = rig.column().iter().map(range_of).collect();
        assert_eq!(ranges, expected_ranges, "{what} の列の範囲");
        assert_eq!(
            rendered_ranges(&rig.column()),
            vec![B_RANGE],
            "{what} のレンダリングした範囲"
        );
    }

    let direct = zero.direct(&edited_zero_percent_and_untouched()[1], B_RANGE);
    let corrected = zero.replaced(&[(B_RANGE, &direct.samples)]);
    assert_ne!(corrected, zero.samples, "前提: 編集した部分は元の音と違う");
    assert_playback_shifts_by_1000(&mut zero, &mut shifted, &corrected);
}

// ---- f095: 同じ中身のフレーズを履歴の中で 1 つにまとめる (`Rig` を使うため、この中の子モジュール) ----

#[path = "phrase_sharing_tests.rs"]
mod phrase_sharing_tests;

// ---- f168: 目標の高さを使う補正の、補正率 0% ----

/// 歌全体のずれと隣に従う音符のある歌 (P9)。 音源の中の 3 つのフレーズは、母音を 140 ms の音符 (解析値 5760) と 60 ms の
/// 音符 (解析値 5740) に分ける。 音源の終わりより後ろに、解析値が 5730 (+30 セント) の 200 ms の音符を 40 個置き、歌全体の
/// ずれを使う条件を満たす (音源の外の音符はレンダリングしない)。
fn offset_and_neighbor_phrases() -> Vec<Arc<Phrase>> {
    let with_base = |id: u64, start: u64, end: u64, base: f64| {
        let mut note = note(id, start, end);
        note.center.base = Cents(base);
        note
    };
    let phrase = |notes: Vec<Note>| Arc::new(Phrase::new(notes).expect("順に並んだ音符"));
    let mut phrases: Vec<Arc<Phrase>> = [(1, 4_800), (3, 19_200), (5, 33_600)]
        .into_iter()
        .map(|(id, start)| {
            phrase(vec![
                with_base(id, start, start + 6_720, 5_760.0),
                with_base(id + 1, start + 6_720, start + 9_600, 5_740.0),
            ])
        })
        .collect();
    phrases.push(phrase(
        (0..40)
            .map(|index| {
                let start = 96_000 + index * 9_600;
                with_base(10 + index, start, start + 9_600, 5_730.0)
            })
            .collect(),
    ));
    phrases
}

#[test]
fn p9_amount_0_keeps_the_original_audio() {
    let tmp = TempDir::new("render-playback");
    let mut rig = Rig::new(&tmp);
    rig.insert_marks();
    rig.show(offset_and_neighbor_phrases());

    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 0.0,
        timings: Vec::new()
    }));
    for note in document_notes(&rig) {
        assert_eq!(
            note.center.auto.map(|cents| cents.0.to_bits()),
            Some(note.center.base.0.to_bits()),
            "音符 {}",
            note.id.0
        );
    }
    rig.settle();
    assert_eq!(rig.started(), 0);
    rig.assert_plays_the_source("補正率 0.0");

    // 前提: この歌は、歌全体のずれと隣の音符が効く。 ずれがなければ音符 1 は 5800、単独で決めると音符 2 は 5700
    assert!(rig.loaded.session.apply(Command::ApplyPitchCorrection {
        amount: 1.0,
        timings: Vec::new()
    }));
    let notes = document_notes(&rig);
    assert_eq!(notes[0].center.auto, Some(Cents(5_700.0)));
    assert_eq!(notes[1].center.auto, Some(Cents(5_680.0)));
    // 値が変わると、音源の中の 3 つのフレーズのジョブが出る (ジョブが出ない経路ではないことを確かめる)
    assert_eq!(rig.started(), 3);
    rig.wait_jobs_finished();
}
