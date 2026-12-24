//! テストの共通の組み立て: 音源、音符、フレーズ、解析のフレームの値、ピッチマーク。

use std::collections::BTreeSet;
use std::ops::Range;

use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, CurveOverride, CurveSpan, FrameClass, FrameCount, Layered,
    Note, NoteId, OutputSpan, Phrase, PitchMarks, SourceFrame, SourceHash, SourceRange,
    TimeMapParams, TimingLayers, TrackFrame,
};
use vox_testkit::{formant_voice, silence};

use crate::SourceSamples;

pub(crate) const RATE: u32 = 48_000;
pub(crate) const HOP: usize = 240;
/// 母音の音高 (220 Hz)。
pub(crate) const PITCH: f64 = 5_700.0;
/// 母音は 9600 から 52800 まで (フレーム 40 から 220)。 その前後は無音。
pub(crate) const TOTAL: usize = 64_320;

/// 短い間なし (上限 0) の時間マップの数値の組。 上限以下の間も、短い間より長い間の規則で伸び縮みする。
pub(crate) fn without_short_gaps() -> TimeMapParams {
    TimeMapParams {
        short_gap_max_ms: 0,
        ..TimeMapParams::default()
    }
}

/// モノラルの音源。
pub(crate) struct VecSource(pub(crate) Vec<f32>);

// SAFETY: `&self` からは `Vec` を変えられず、`interleaved` は毎回同じ `Vec` の中身を返す。
// チャンネル数 1 で、`frames()` は `Vec` の長さなので、長さは `frames() × channels()` になる。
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

/// 任意のチャンネル数の音源 (インターリーブ)。 長さは `channels` で割り切れること。
pub(crate) struct Samples {
    pub(crate) data: Vec<f32>,
    pub(crate) channels: u16,
}

// SAFETY: `&self` からは `Vec` を変えられず、`interleaved` は毎回同じ `Vec` の中身を返す。
// `frames()` は `len / channels` で、テストが渡す長さは `channels` で割り切れるので、長さは `frames() × channels()` になる。
unsafe impl SourceSamples for Samples {
    fn interleaved(&self) -> &[f32] {
        &self.data
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn frames(&self) -> FrameCount {
        FrameCount((self.data.len() / usize::from(self.channels)) as u64)
    }
}

pub(crate) struct Fixture {
    pub(crate) source: VecSource,
    pub(crate) frames: AnalysisFrames,
    pub(crate) marks: PitchMarks,
}

/// `frame_count` フレームの解析のフレームの値。 `voiced` の範囲のフレームが有声 (音高 `PITCH`)、
/// それ以外は無音。
pub(crate) fn voiced_frames(frame_count: usize, voiced: Range<usize>) -> AnalysisFrames {
    let class: Vec<FrameClass> = (0..frame_count)
        .map(|frame| {
            if voiced.contains(&frame) {
                FrameClass::Voiced
            } else {
                FrameClass::Silence
            }
        })
        .collect();
    let is_voiced = |class: &FrameClass| *class == FrameClass::Voiced;
    let f0 = class
        .iter()
        .map(|class| is_voiced(class).then_some(Cents(PITCH)))
        .collect();
    let drift = class
        .iter()
        .map(|class| is_voiced(class).then_some(Cents(0.0)))
        .collect();
    let len = class.len();
    AnalysisFrames::new(
        RATE,
        HOP as u32,
        1,
        f0,
        drift,
        vec![0.5; len],
        vec![-20.0; len],
        class,
    )
    .expect("解析のフレームの値")
}

/// `frame_count` フレームの解析のフレームの値。 全フレームを `base` (区別, 音量 dB) にして、`paints` の
/// フレームの範囲を順に上書きする。 有声のフレームの音高は `PITCH`。
pub(crate) fn painted_frames(
    frame_count: usize,
    base: (FrameClass, f32),
    paints: &[(Range<usize>, FrameClass, f32)],
) -> AnalysisFrames {
    let mut cells = vec![base; frame_count];
    for (frames, class, loudness) in paints {
        for cell in &mut cells[frames.start.min(frame_count)..frames.end.min(frame_count)] {
            *cell = (*class, *loudness);
        }
    }
    let class: Vec<FrameClass> = cells.iter().map(|cell| cell.0).collect();
    let f0 = class
        .iter()
        .map(|class| (*class == FrameClass::Voiced).then_some(Cents(PITCH)))
        .collect();
    let drift = class
        .iter()
        .map(|class| (*class == FrameClass::Voiced).then_some(Cents(0.0)))
        .collect();
    AnalysisFrames::new(
        RATE,
        HOP as u32,
        1,
        f0,
        drift,
        vec![0.5; frame_count],
        cells.iter().map(|cell| cell.1).collect(),
        class,
    )
    .expect("解析のフレームの値")
}

/// 母音 (220 Hz) を 9600 から 52800 に置いた、長さ `TOTAL` の音源と、その解析のフレームの値とピッチマーク。
pub(crate) fn fixture() -> Fixture {
    let vowel = formant_voice(RATE, 43_200, |_| PITCH, |_| 1.0);
    let mut samples = silence(9_600);
    samples.extend(&vowel.samples);
    samples.extend(silence(TOTAL - 52_800));
    assert_eq!(samples.len(), TOTAL);
    let frames = voiced_frames(TOTAL / HOP, 40..220);
    let marks = PitchMarks::new(
        SourceHash([1; 32]),
        AnalysisHash([2; 32]),
        RATE,
        1,
        vowel
            .cycle_starts
            .iter()
            .map(|start| SourceFrame((start + 9_600) as u64))
            .collect(),
    )
    .expect("狭義に増えるマーク");
    Fixture {
        source: VecSource(samples),
        frames,
        marks,
    }
}

pub(crate) fn range_of(start: u64, end: u64) -> SourceRange {
    SourceRange {
        start: SourceFrame(start),
        end: SourceFrame(end),
    }
}

/// 編集のない音符 (`src` と出力の位置が同じ、音高 6000 セント)。
pub(crate) fn note(start: u64, end: u64) -> Note {
    let layered = |base| Layered {
        base,
        auto: None,
        manual: None,
    };
    Note {
        id: NoteId(1),
        src: range_of(start, end),
        center: Layered {
            base: Cents(6000.0),
            auto: None,
            manual: None,
        },
        modulation_scale: layered(1.0),
        drift_scale: layered(1.0),
        gain_db: layered(0.0),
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

/// 200 セント上げた音符 1 つのフレーズ。
pub(crate) fn raised_phrase(start: u64, end: u64) -> Phrase {
    let mut note = note(start, end);
    note.center.base = Cents(PITCH);
    note.center.manual = Some(Cents(PITCH + 200.0));
    Phrase::new(vec![note]).expect("1 音符")
}

/// 音符 [10560, 52800) に、10800 から 14400 まで +200 セントの区間を描いたフレーズ。
/// 描いた区間の端のつなぎは、レンダリングの範囲の内側のフレームだけに入るので、範囲の始まりが
/// 10560 か 9600 かで目標のカーブが変わる。
pub(crate) fn drawn_phrase() -> Phrase {
    let mut note = note(10_560, 52_800);
    note.center.base = Cents(PITCH);
    let span = CurveSpan::new(vec![
        (SourceFrame(10_800), Cents(200.0)),
        (SourceFrame(14_400), Cents(200.0)),
    ])
    .expect("2 点以上で増加する区間");
    note.curve_override =
        Some(CurveOverride::new(vec![span], range_of(10_560, 52_800)).expect("音符の中"));
    Phrase::new(vec![note]).expect("1 音符")
}
