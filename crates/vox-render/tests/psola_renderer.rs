//! `PsolaRenderer` の結合テスト (R4・R5・R6・R8・R9・R10・R11)。 音質 (F0・包絡) は vox-core の回帰テストで確かめる。

use std::collections::BTreeSet;
use std::sync::Arc;

use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, FrameClass, FrameCount, Layered, Note, NoteId, OutputSpan,
    Phrase, PitchMarks, SourceFrame, SourceHash, SourceRange, TimingLayers, TrackFrame,
};
use vox_render::{
    PhraseRenderInput, PlannedSegment, PsolaRenderer, RenderedSegment, SourceSamples,
    VoiceRenderer, plan_segments,
};
use vox_testkit::{formant_voice, noise, silence};

const RATE: u32 = 48_000;
const HOP: usize = 240;
/// 母音 (有声の区間) の始まりと終わり。 フレーム 40 から 120。
const VOICED_START: u64 = 9_600;
const VOICED_END: u64 = 28_800;
const TOTAL: usize = 38_400;
/// 母音の音高 (220 Hz)。
const PITCH: f64 = 5_700.0;
/// 20 ms
const MARGIN: u64 = 960;
/// 標準のレンダリングの範囲。 母音の前後に 20 ms ののりしろ。
const WIDE: SourceRange = SourceRange {
    start: SourceFrame(VOICED_START - MARGIN),
    end: SourceFrame(VOICED_END + MARGIN),
};

struct VecSource {
    samples: Vec<f32>,
    channels: u16,
    rate: u32,
}

// SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す。
// `frames()` は `len / channels` で、`build_at` がチャンネルごとの波形を 1 フレームずつ交互に並べる
// (`フレーム数 × チャンネル数` 個) ので割り切れ、長さは `frames() × channels()` になる。
unsafe impl SourceSamples for VecSource {
    fn interleaved(&self) -> &[f32] {
        &self.samples
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn frames(&self) -> FrameCount {
        FrameCount((self.samples.len() / usize::from(self.channels)) as u64)
    }
}

struct Fixture {
    source: VecSource,
    frames: AnalysisFrames,
    marks: PitchMarks,
}

/// 0..20 無音、20..40 無声 (雑音)、40..120 有声、120..140 無声 (雑音)、140..160 無音のフレームの区別。
fn standard_class() -> Vec<FrameClass> {
    (0..TOTAL / HOP)
        .map(|frame| match frame {
            40..120 => FrameClass::Voiced,
            20..40 | 120..140 => FrameClass::Unvoiced,
            _ => FrameClass::Silence,
        })
        .collect()
}

/// 無音・雑音・母音・雑音・無音の並び。 母音のピッチマークの正解を一緒に返す。
fn standard_mono() -> (Vec<f32>, Vec<usize>) {
    let vowel = formant_voice(
        RATE,
        (VOICED_END - VOICED_START) as usize,
        |_| PITCH,
        |_| 1.0,
    );
    let mut samples = silence(4_800);
    samples.extend(noise(1, 0.2, 4_800));
    samples.extend(&vowel.samples);
    samples.extend(noise(2, 0.2, 4_800));
    samples.extend(silence(4_800));
    assert_eq!(samples.len(), TOTAL);
    let marks = vowel
        .cycle_starts
        .iter()
        .map(|start| start + VOICED_START as usize)
        .collect();
    (samples, marks)
}

fn build(channels: &[Vec<f32>], marks: &[usize], class: Vec<FrameClass>) -> Fixture {
    build_at(RATE, channels, marks, class)
}

fn build_at(rate: u32, channels: &[Vec<f32>], marks: &[usize], class: Vec<FrameClass>) -> Fixture {
    let frame_count = channels[0].len();
    let mut interleaved = Vec::with_capacity(frame_count * channels.len());
    for frame in 0..frame_count {
        for channel in channels {
            interleaved.push(channel[frame]);
        }
    }
    let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
    let f0 = class
        .iter()
        .map(|class| voiced(class).then_some(Cents(PITCH)))
        .collect();
    let drift = class
        .iter()
        .map(|class| voiced(class).then_some(Cents(0.0)))
        .collect();
    let len = class.len();
    let frames = AnalysisFrames::new(
        rate,
        HOP as u32,
        1,
        f0,
        drift,
        vec![0.5; len],
        vec![-20.0; len],
        class,
    )
    .expect("解析のフレームの値");
    let marks = PitchMarks::new(
        SourceHash([1; 32]),
        AnalysisHash([2; 32]),
        rate,
        1,
        marks.iter().map(|mark| SourceFrame(*mark as u64)).collect(),
    )
    .expect("狭義に増えるマーク");
    Fixture {
        source: VecSource {
            samples: interleaved,
            channels: channels.len() as u16,
            rate,
        },
        frames,
        marks,
    }
}

fn mono_fixture() -> Fixture {
    let (samples, marks) = standard_mono();
    build(&[samples], &marks, standard_class())
}

fn note(id: u64, start: u64, end: u64) -> Note {
    Note {
        id: NoteId(id),
        src: span(start, end),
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

/// 中心音高を `cents` だけ上げる。
fn raised(mut note: Note, cents: f64) -> Note {
    note.center.manual = Some(Cents(PITCH + cents));
    note
}

fn muted(mut note: Note) -> Note {
    note.muted = true;
    note
}

fn phrase(notes: Vec<Note>) -> Phrase {
    Phrase::new(notes).expect("順に並んだ音符")
}

/// 母音の全体を 1 つの音符にして、200 セント上げたフレーズ。
fn raised_phrase() -> Phrase {
    phrase(vec![raised(note(1, VOICED_START, VOICED_END), 200.0)])
}

fn span(start: u64, end: u64) -> SourceRange {
    SourceRange {
        start: SourceFrame(start),
        end: SourceFrame(end),
    }
}

fn render(fixture: &Fixture, phrase: &Phrase, range: SourceRange) -> RenderedSegment {
    PsolaRenderer.render(&PhraseRenderInput {
        source: &fixture.source,
        phrase,
        range,
        target: range,
        frames: &fixture.frames,
        pitch_marks: &fixture.marks,
    })
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// `range` の音源のサンプル (インターリーブ)。
fn source_slice(fixture: &Fixture, range: SourceRange) -> Vec<f32> {
    let channels = usize::from(fixture.source.channels);
    fixture.source.samples[range.start.0 as usize * channels..range.end.0 as usize * channels]
        .to_vec()
}

fn differing(left: &[f32], right: &[f32]) -> usize {
    left.iter()
        .zip(right)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count()
}

#[test]
fn the_method_name_carries_the_version() {
    assert_eq!(PsolaRenderer.method(), "psola-1");
}

/// R10: テスト用の `VoiceRenderer` を `PsolaRenderer` と同じ口で使える。
struct HalvingRenderer;

impl VoiceRenderer for HalvingRenderer {
    fn method(&self) -> &'static str {
        "halving-1"
    }
    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        let channels = usize::from(input.source.channels());
        let samples = input.source.interleaved()
            [input.range.start.0 as usize * channels..input.range.end.0 as usize * channels]
            .iter()
            .map(|sample| sample * 0.5)
            .collect();
        RenderedSegment {
            range: input.range,
            samples,
        }
    }
}

fn render_through(
    renderer: &dyn VoiceRenderer,
    fixture: &Fixture,
    phrase: &Phrase,
) -> (&'static str, RenderedSegment) {
    let input = PhraseRenderInput {
        source: &fixture.source,
        phrase,
        range: WIDE,
        target: WIDE,
        frames: &fixture.frames,
        pitch_marks: &fixture.marks,
    };
    (renderer.method(), renderer.render(&input))
}

#[test]
fn a_test_renderer_is_used_through_the_same_trait_object_as_psola() {
    let fixture = mono_fixture();
    let phrase = raised_phrase();
    let renderers: [&dyn VoiceRenderer; 2] = [&PsolaRenderer, &HalvingRenderer];
    let results: Vec<_> = renderers
        .iter()
        .map(|renderer| render_through(*renderer, &fixture, &phrase))
        .collect();
    assert_eq!(results[0].0, "psola-1");
    assert_eq!(results[1].0, "halving-1");
    for (_, segment) in &results {
        assert_eq!(segment.range, WIDE);
        assert_eq!(segment.samples.len(), 21_120);
    }
    let source = source_slice(&fixture, WIDE);
    assert_eq!(results[1].1.samples[1_000], source[1_000] * 0.5);
}

/// R5: 有声の区間から離れた無声・無音のサンプルは、元のサンプルとビット単位で同じ。
#[test]
fn unvoiced_and_silent_samples_stay_bit_identical() {
    let fixture = mono_fixture();
    // 無音 (0..4800) と雑音 (4800..9600、28800..33600) を含む範囲
    let range = span(4_800, 33_600);
    let rendered = render(&fixture, &raised_phrase(), range);
    let source = source_slice(&fixture, range);
    let offset = range.start.0 as usize;
    let mut checked = 0;
    for frame in range.start.0 as usize..range.end.0 as usize {
        // 有声の区間の外は、10 ms (480) より離れたところも近いところも元のまま
        if frame < VOICED_START as usize || frame >= VOICED_END as usize {
            assert_eq!(
                rendered.samples[frame - offset].to_bits(),
                source[frame - offset].to_bits(),
                "フレーム {frame}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 4_800 + 4_800);
    // 10 ms ちょうどの前後
    for frame in [9_119, 9_120, 9_121, 29_279, 29_280, 29_281] {
        assert_eq!(
            rendered.samples[frame - offset].to_bits(),
            source[frame - offset].to_bits(),
            "10 ms の境界 {frame}"
        );
    }
}

/// 有声の区間の中は PSOLA で変わる (R5 の対になる確認)。
#[test]
fn the_voiced_run_is_processed() {
    let fixture = mono_fixture();
    let rendered = render(&fixture, &raised_phrase(), WIDE);
    let source = source_slice(&fixture, WIDE);
    let offset = WIDE.start.0 as usize;
    let inside = VOICED_START as usize + 2_400 - offset..VOICED_END as usize - 2_400 - offset;
    let changed = differing(&rendered.samples[inside.clone()], &source[inside.clone()]);
    assert!(changed * 2 > inside.len(), "{changed} / {}", inside.len());
}

/// 200 セント上げる有声の区間の周期が、実際に短くなる (1200 セント上げて周期が半分)。
#[test]
fn raising_an_octave_halves_the_period() {
    let fixture = mono_fixture();
    let phrase = phrase(vec![raised(note(1, VOICED_START, VOICED_END), 1_200.0)]);
    let rendered = render(&fixture, &phrase, WIDE);
    let offset = WIDE.start.0 as usize;
    let start = VOICED_START as usize + 4_800 - offset;
    let window = &rendered.samples[start..start + 4_800];
    let correlation = |lag: usize| {
        let (mut product, mut left, mut right) = (0.0_f64, 0.0_f64, 0.0_f64);
        for index in 0..window.len() - lag {
            let (a, b) = (f64::from(window[index]), f64::from(window[index + lag]));
            product += a * b;
            left += a * a;
            right += b * b;
        }
        product / (left * right).sqrt()
    };
    let best = (50..160)
        .max_by(|a, b| correlation(*a).total_cmp(&correlation(*b)))
        .expect("ラグの候補");
    // 220 Hz の周期は 218.2 サンプル、440 Hz の周期は 109.1 サンプル
    assert!((108..=110).contains(&best), "最良のラグ {best}");
    assert!(correlation(best) > 0.9, "{}", correlation(best));
}

/// R4: 無音化した音符の内側の 5 ms の両端を除いて 0、両端で係数が線形、範囲の外は変わらない。
fn mute_case(length: u64) {
    let start = 15_000;
    let end = start + length;
    let build_phrase = |mute: bool| {
        let middle = note(2, start, end);
        phrase(vec![
            note(1, VOICED_START, start),
            if mute { muted(middle) } else { middle },
            note(3, end, VOICED_END),
        ])
    };
    let fixture = mono_fixture();
    let plain = render(&fixture, &build_phrase(false), WIDE);
    let silenced = render(&fixture, &build_phrase(true), WIDE);
    let offset = WIDE.start.0 as usize;
    assert_eq!(silenced.samples.len(), plain.samples.len());
    let ramp = 240.min(length as usize / 2);
    let mut sensitive = 0;
    for frame in WIDE.start.0 as usize..WIDE.end.0 as usize {
        let (muted_sample, plain_sample) = (
            silenced.samples[frame - offset],
            plain.samples[frame - offset],
        );
        if frame < start as usize || frame >= end as usize {
            assert_eq!(
                muted_sample.to_bits(),
                plain_sample.to_bits(),
                "範囲の外 {frame}"
            );
            continue;
        }
        let position = frame - start as usize;
        let edge = position.min(length as usize - 1 - position);
        // 端から ramp − 1 離れたサンプルまでが下げて上げる区間で、その最後のサンプルが 0
        if edge + 1 >= ramp {
            assert_eq!(muted_sample, 0.0, "内側 {frame}");
        } else {
            let coefficient = 1.0 - (edge + 1) as f64 / ramp as f64;
            let expected = f64::from(plain_sample) * coefficient;
            assert!(
                (f64::from(muted_sample) - expected).abs() < 1e-6,
                "{frame}: {muted_sample} {expected}"
            );
            if plain_sample.abs() > 0.02 {
                sensitive += 1;
            }
        }
    }
    assert!(sensitive > ramp / 2, "{sensitive}");
}

#[test]
fn a_muted_note_is_silent_between_5ms_ramps() {
    mute_case(1_000);
}

#[test]
fn a_muted_note_of_exactly_10ms_is_split_in_halves() {
    mute_case(480);
}

#[test]
fn a_muted_note_one_frame_over_10ms_has_one_silent_sample() {
    mute_case(481);
}

#[test]
fn a_muted_note_of_8ms_is_split_in_halves() {
    mute_case(384);
}

/// 長さ `length` の音符を無音化し、係数を literal の値で確かめる (`spots` は (音符の中の位置, 係数))。
fn assert_literal_mute_coefficients(length: u64, spots: &[(u64, f64)]) {
    let fixture = mono_fixture();
    let (start, end) = (15_000, 15_000 + length);
    let build_phrase = |mute: bool| {
        let middle = note(2, start, end);
        phrase(vec![
            note(1, VOICED_START, start),
            if mute { muted(middle) } else { middle },
            note(3, end, VOICED_END),
        ])
    };
    let plain = render(&fixture, &build_phrase(false), WIDE);
    let silenced = render(&fixture, &build_phrase(true), WIDE);
    let offset = WIDE.start.0 as usize;
    let mut sensitive = 0;
    for (position, coefficient) in spots {
        let index = (start + position) as usize - offset;
        let (plain_sample, muted_sample) = (plain.samples[index], silenced.samples[index]);
        let expected = f64::from(plain_sample) * coefficient;
        assert!(
            (f64::from(muted_sample) - expected).abs() < 1e-6,
            "長さ {length} の位置 {position}: {muted_sample} {expected}"
        );
        if *coefficient > 0.0 && plain_sample.abs() > 0.02 {
            sensitive += 1;
        }
    }
    assert!(sensitive >= 2, "{sensitive}");
}

#[test]
fn the_ramp_coefficients_of_a_muted_note_match_literal_values() {
    assert_literal_mute_coefficients(
        1_000,
        &[
            (0, 239.0 / 240.0),
            (1, 238.0 / 240.0),
            (120, 119.0 / 240.0),
            (238, 1.0 / 240.0),
            (239, 0.0),
            (500, 0.0),
            (760, 0.0),
            (761, 1.0 / 240.0),
            (879, 119.0 / 240.0),
            (998, 238.0 / 240.0),
            (999, 239.0 / 240.0),
        ],
    );
}

#[test]
fn the_ramp_coefficients_of_a_muted_note_of_10ms_and_8ms_match_literal_values() {
    assert_literal_mute_coefficients(
        480,
        &[
            (0, 239.0 / 240.0),
            (100, 139.0 / 240.0),
            (238, 1.0 / 240.0),
            (239, 0.0),
            (240, 0.0),
            (241, 1.0 / 240.0),
            (479, 239.0 / 240.0),
        ],
    );
    assert_literal_mute_coefficients(
        384,
        &[
            (0, 191.0 / 192.0),
            (96, 95.0 / 192.0),
            (190, 1.0 / 192.0),
            (191, 0.0),
            (192, 0.0),
            (193, 1.0 / 192.0),
            (383, 191.0 / 192.0),
        ],
    );
}

/// 無音化した音符の直前の無声 (雑音) は無音にならない。
#[test]
fn noise_before_a_muted_note_is_kept() {
    let fixture = mono_fixture();
    let phrase = phrase(vec![muted(note(1, VOICED_START, VOICED_END))]);
    let rendered = render(&fixture, &phrase, WIDE);
    let source = source_slice(&fixture, WIDE);
    let before = 0..MARGIN as usize;
    assert_eq!(
        bits(&rendered.samples[before.clone()]),
        bits(&source[before.clone()])
    );
    assert!(
        rendered.samples[before]
            .iter()
            .any(|sample| sample.abs() > 0.05)
    );
    let inside = MARGIN as usize + 240..MARGIN as usize + 19_200 - 240;
    assert!(rendered.samples[inside].iter().all(|sample| *sample == 0.0));
}

/// R6: 音量の `manual` は結果を変えない。
#[test]
fn a_gain_manual_does_not_change_the_render() {
    let fixture = mono_fixture();
    let without = render(&fixture, &raised_phrase(), WIDE);
    let mut with_gain = raised(note(1, VOICED_START, VOICED_END), 200.0);
    with_gain.gain_db.manual = Some(-6.0);
    let with = render(&fixture, &phrase(vec![with_gain]), WIDE);
    assert_eq!(bits(&with.samples), bits(&without.samples));
}

/// R8: 長さ、のりしろの端。
#[test]
fn the_output_covers_the_range_and_meets_the_source_at_the_margins() {
    let fixture = mono_fixture();
    let rendered = render(&fixture, &raised_phrase(), WIDE);
    let source = source_slice(&fixture, WIDE);
    assert_eq!(rendered.range, WIDE);
    assert_eq!(rendered.samples.len(), 21_120);
    assert_eq!(
        rendered.samples[0].to_bits(),
        source[0].to_bits(),
        "最初のサンプル"
    );
    let last = source.len() - 1;
    assert_eq!(
        rendered.samples[last].to_bits(),
        source[last].to_bits(),
        "最後のサンプル"
    );
}

/// 有声の区間の端のサンプルは、PSOLA の出力でなく元のサンプルと等しい (5 ms のつなぎが端で 0)。
#[test]
fn the_voiced_run_meets_the_source_at_both_ends() {
    let fixture = mono_fixture();
    let range = span(VOICED_START, VOICED_END);
    let rendered = render(&fixture, &raised_phrase(), range);
    let source = source_slice(&fixture, range);
    let last = source.len() - 1;
    assert_eq!(rendered.samples[0].to_bits(), source[0].to_bits());
    assert_eq!(rendered.samples[last].to_bits(), source[last].to_bits());
    // 端から離れると PSOLA の出力に移っている
    assert!(differing(&rendered.samples[240..2_400], &source[240..2_400]) > 1_000);
    assert!(
        differing(
            &rendered.samples[last - 2_400..last - 240],
            &source[last - 2_400..last - 240]
        ) > 1_000
    );
}

/// 有声の区間の端から 120 サンプル (5 ms の半分) の位置は、元のサンプルと PSOLA の出力の中点になる
/// (60 と 180 では 1/4 と 3/4)。 PSOLA の出力は `psola_shift` を直接呼んで得る。
#[test]
fn the_voiced_run_edge_blends_linearly_between_the_source_and_the_psola_output() {
    let (samples, marks) = standard_mono();
    let fixture = mono_fixture();
    let run = VOICED_START as usize..VOICED_END as usize;
    let signal = &samples[run.clone()];
    let relative: Vec<usize> = marks.iter().map(|mark| mark - run.start).collect();
    let ratios = vec![(200.0_f64 / 1200.0).exp2(); relative.len()];
    let mut shifted = vec![0.0_f32; signal.len()];
    vox_dsp::psola_shift(signal, &relative, &ratios, &mut shifted);
    let rendered = render(&fixture, &raised_phrase(), WIDE);
    let offset = WIDE.start.0 as usize;
    let last = signal.len() - 1;
    let mut sensitive = 0;
    for (distance, weight) in [(60, 0.25), (120, 0.5), (180, 0.75)] {
        for position in [distance, last - distance] {
            let (source, processed) = (f64::from(signal[position]), f64::from(shifted[position]));
            let expected = source + (processed - source) * weight;
            let actual = f64::from(rendered.samples[run.start + position - offset]);
            assert!(
                (actual - expected).abs() < 1e-6,
                "位置 {position}: {actual} {expected}"
            );
            if (processed - source).abs() > 0.01 {
                sensitive += 1;
            }
        }
    }
    assert!(sensitive >= 4, "{sensitive}");
}

/// 4800..33600 が有声の母音の音源 (無音・母音・無音)。 音符を置く 14400..24000 は母音の途中で、
/// 音符の後ろののりしろも有声の区間の中にある。 サンプルレートによらず、サンプル数と母音の音高は同じ。
fn long_voiced_fixture(rate: u32) -> Fixture {
    let vowel = formant_voice(rate, 28_800, |_| PITCH, |_| 1.0);
    let marks: Vec<usize> = vowel
        .cycle_starts
        .iter()
        .map(|start| start + 4_800)
        .collect();
    let mut samples = silence(4_800);
    samples.extend(&vowel.samples);
    samples.extend(silence(4_800));
    let class = (0..TOTAL / HOP)
        .map(|frame| {
            if (20..140).contains(&frame) {
                FrameClass::Voiced
            } else {
                FrameClass::Silence
            }
        })
        .collect();
    build_at(rate, &[samples], &marks, class)
}

/// 14400..24000 の 1 音符を `cents` だけ上げたフレーズ。
fn edited_note_phrase(cents: f64) -> Phrase {
    phrase(vec![raised(note(1, 14_400, 24_000), cents)])
}

/// 編集した音符の後ろののりしろの測定結果。
struct MarginReport {
    /// 20 ms ののりしろの音量を、2.5 ms ごとに元と比べた差 (dB) の絶対値の最大。
    loudness_db: f64,
    /// 範囲の最後のサンプルと次の元のサンプルの差を、元の隣り合うサンプルの差の最大で割った値。
    boundary_step: f64,
    /// 音符の終わりの 100 サンプル前から範囲の次のサンプルまでの、出力の隣り合うサンプルの差の最大を、
    /// 元の隣り合うサンプルの差の最大で割った値。
    largest_step: f64,
}

/// 実際の配置で、編集した音符 A (14400..24000) の後ろののりしろを測る。 フレーズは 100 ms 以上離れるので
/// (`group_phrases`)、5000 フレーム (サンプルレートによらず 100 ms 以上) 後ろに編集していない音符 B を置き、
/// `plan_segments` が決めた A のレンダリングの範囲 (前後 20 ms ののりしろ) でレンダリングする。
/// A の後ろののりしろも有声の区間の中にある。
fn measure_end_margin(rate: u32, cents: f64, gap: u64) -> MarginReport {
    let fixture = long_voiced_fixture(rate);
    let phrases = [
        Arc::new(edited_note_phrase(cents)),
        Arc::new(phrase(vec![note(2, 24_000 + gap, 24_000 + gap + 100)])),
    ];
    let start_margin = u64::from(rate) * 20 / 1000;
    let margin = start_margin.min(gap / 2);
    let mut planned = plan_segments(&phrases, FrameCount(TOTAL as u64), rate)
        .into_iter()
        .filter_map(|segment| match segment {
            PlannedSegment::Render { range, .. } => Some(range),
            PlannedSegment::Source(_) => None,
        });
    let range = planned.next().expect("A のレンダリングの範囲");
    assert_eq!(range, span(14_400 - start_margin, 24_000 + margin));
    assert_eq!(planned.next(), None);
    let rendered = render(&fixture, &phrases[0], range);
    let source = &fixture.source.samples;
    let offset = range.start.0 as usize;
    let note_end = 24_000 - offset;
    let rms = |samples: &[f32]| -> f64 {
        (samples
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum::<f64>()
            / samples.len() as f64)
            .sqrt()
    };
    let window = rate as usize * 25 / 10_000;
    let windows = margin as usize / window;
    assert!(windows >= 1, "のりしろが 2.5 ms 未満: {margin}");
    let loudness_db = (0..windows)
        .map(|index| {
            let from = note_end + index * window;
            let (processed, original) = (
                rms(&rendered.samples[from..from + window]),
                rms(&source[offset + from..offset + from + window]),
            );
            assert!(original > 0.01, "元の音が小さすぎる: {original}");
            (20.0 * (processed / original).log10()).abs()
        })
        .fold(0.0, f64::max);
    let largest_source_step = source[4_800..33_600]
        .windows(2)
        .map(|pair| f64::from(pair[1] - pair[0]).abs())
        .fold(0.0, f64::max);
    let last = f64::from(*rendered.samples.last().expect("空でない"));
    let next = f64::from(source[range.end.0 as usize]);
    let boundary_step = (last - next).abs() / largest_source_step;
    let mut joined: Vec<f64> = rendered.samples[note_end - 100..]
        .iter()
        .map(|sample| f64::from(*sample))
        .collect();
    joined.push(next);
    let largest_step = joined
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f64::max)
        / largest_source_step;
    MarginReport {
        loudness_db,
        boundary_step,
        largest_step,
    }
}

fn assert_end_margin_is_continuous(rate: u32, cents: f64, gap: u64) {
    let report = measure_end_margin(rate, cents, gap);
    assert!(
        report.loudness_db <= 1.0,
        "{rate} Hz {cents} セント: 音量 {} dB",
        report.loudness_db
    );
    assert!(
        report.boundary_step < 2.0,
        "{rate} Hz {cents} セント: 境目の段差 {} 倍",
        report.boundary_step
    );
    assert!(
        report.largest_step < 2.0,
        "{rate} Hz {cents} セント: のりしろの中の段差 {} 倍",
        report.largest_step
    );
}

/// 編集した音符の後ろ (音符の終わりから 3000〜6000 フレーム後) で、出力が元のサンプルから離れる大きさの最大値。
/// 位相を合わせ直していれば、その区間では元の信号と一致する (音符が 2 つあるフレーズで、間にのりしろがない)。
/// 合わせ直さないと、合成の位置が分析のマークからずれたまま、元の信号と同じ大きさ (0.3 前後) だけずれる。
fn deviation_long_after_an_edited_note(rate: u32, cents: f64) -> f32 {
    let fixture = long_voiced_fixture(rate);
    let phrase = phrase(vec![
        raised(note(1, 14_400, 24_000), cents),
        note(2, 31_000, 31_100),
    ]);
    let range = span(14_400, 31_100);
    let rendered = render(&fixture, &phrase, range);
    let source = source_slice(&fixture, range);
    (24_000 + 3_000 - 14_400..24_000 + 6_000 - 14_400)
        .map(|index| (rendered.samples[index] - source[index]).abs())
        .fold(0.0, f32::max)
}

/// I-1: 編集した音符の後ろののりしろ (20 ms) で、音量が元から ±1 dB 以内、境目と中の段差が元の隣り合うサンプルの差の
/// 最大の 2 倍未満 (位相が合っていれば、元とのクロスフェードで打ち消し合わない)。
#[test]
fn the_end_margin_after_an_edited_note_is_continuous_at_48000_hz() {
    for cents in [10.0, 25.0, 50.0, -200.0] {
        assert_end_margin_is_continuous(RATE, cents, 5_000);
    }
}

/// 44100 Hz でも、50 ms を 44100 Hz のサンプル数で数えて合わせ直しが働き、のりしろが同じ基準を満たす。
#[test]
fn the_end_margin_after_an_edited_note_is_continuous_at_44100_hz() {
    for cents in [25.0, -200.0] {
        assert_end_margin_is_continuous(44_100, cents, 5_000);
    }
}

/// 「音符を解析し直す」の後は、フレーズの間が 100 ms 未満になりうる。 隣の音符を 480 フレーム (10 ms) 後ろに置くと、
/// のりしろは 20 ms と間の半分の小さい方の 240 フレーム (5 ms) になり、2.5 ms ごとの 2 窓で測る。
#[test]
fn a_short_end_margin_of_5ms_after_an_edited_note_is_continuous() {
    for cents in [10.0, 25.0, -200.0] {
        assert_end_margin_is_continuous(RATE, cents, 480);
    }
}

/// 音符の後ろで出力が元の信号へ戻る。 合わせ直さない PSOLA では、どの移調量でも 0.3 前後 (元の信号の最大振幅) ずれ続ける。
#[test]
fn the_output_returns_to_the_source_after_an_edited_note() {
    for rate in [48_000, 44_100] {
        for cents in [10.0, 25.0, 50.0, -200.0] {
            let deviation = deviation_long_after_an_edited_note(rate, cents);
            assert!(deviation < 1e-4, "{rate} Hz {cents} セント: {deviation}");
        }
    }
}

/// 有声の区間の端のつなぎ (5 ms) は、解析のフレームの値のサンプルレートで数える。 比が一定の区間 (合わせ直しが働かない) で、
/// 端から 5 ms の何分の 1 かの位置の出力が、元のサンプルと PSOLA の出力の線形のつなぎになる。
#[test]
fn the_run_edge_ramp_follows_the_sample_rate() {
    // (サンプルレート, 5 ms のフレーム数, [(端からの位置, 重み)])
    let cases = [
        (44_100, 220, [(55, 0.25), (110, 0.5)]),
        (96_000, 480, [(120, 0.25), (240, 0.5)]),
        (11_025, 55, [(11, 0.2), (22, 0.4)]),
    ];
    for (rate, ramp, spots) in cases {
        let fixture = long_voiced_fixture(rate);
        let run = 4_800..33_600;
        let phrase = phrase(vec![raised(
            note(1, run.start as u64, run.end as u64),
            200.0,
        )]);
        let rendered = render(&fixture, &phrase, span(run.start as u64, run.end as u64));
        let marks: Vec<usize> = fixture
            .marks
            .marks()
            .iter()
            .map(|mark| mark.0 as usize - run.start)
            .filter(|&mark| mark < run.len())
            .collect();
        // レンダラーが PSOLA に渡す信号: 区間の終わりから、最後のマークの間隔 (最後の 2 つのマークの差) だけ外まで延ばす
        // (音源の終わりより先は 0)
        let extension = marks[marks.len() - 1] - marks[marks.len() - 2];
        let signal: Vec<f32> = (run.start..run.end + extension)
            .map(|frame| fixture.source.samples.get(frame).copied().unwrap_or(0.0))
            .collect();
        let ratios = vec![(200.0_f64 / 1200.0).exp2(); marks.len()];
        let mut shifted = vec![0.0_f32; signal.len()];
        vox_dsp::psola_shift_with_span(&signal, &marks, &ratios, 2_400, &mut shifted);
        let last = run.len() - 1;
        let mut sensitive = 0;
        for (distance, weight) in spots {
            for position in [distance, last - distance] {
                let (source, processed) =
                    (f64::from(signal[position]), f64::from(shifted[position]));
                let expected = source + (processed - source) * weight;
                let actual = f64::from(rendered.samples[position]);
                assert!(
                    (actual - expected).abs() < 1e-6,
                    "{rate} Hz 位置 {position}: {actual} {expected} (つなぎ {ramp})"
                );
                if (processed - source).abs() > 0.01 {
                    sensitive += 1;
                }
            }
        }
        assert!(sensitive >= 2, "{rate} Hz: {sensitive}");
    }
}

/// のりしろは音符の外だけに効き、音符の範囲はのりしろの有無で変わらない。 範囲の端が音符の中にあれば、その端も処理される。
#[test]
fn margins_do_not_change_the_samples_inside_the_notes() {
    let fixture = mono_fixture();
    let phrase = raised_phrase();
    let wide = render(&fixture, &phrase, WIDE);
    let tight = render(&fixture, &phrase, span(VOICED_START, VOICED_END));
    assert_eq!(tight.samples.len(), 19_200);
    assert_eq!(
        bits(&tight.samples),
        bits(&wide.samples[MARGIN as usize..MARGIN as usize + 19_200])
    );
}

/// Review Focus: 有声の区間が範囲の外まで続くとき、範囲の外のサンプルは出力に入らず、
/// 区間の全体を処理した結果の一部になる。
#[test]
fn a_voiced_run_continuing_past_the_range_is_processed_as_a_whole() {
    let fixture = mono_fixture();
    let phrase = raised_phrase();
    let whole = render(&fixture, &phrase, span(VOICED_START, VOICED_END));
    let narrow_range = span(12_000, 20_000);
    let narrow = render(&fixture, &phrase, narrow_range);
    assert_eq!(narrow.range, narrow_range);
    assert_eq!(narrow.samples.len(), 8_000);
    let from = (12_000 - VOICED_START) as usize;
    assert_eq!(
        bits(&narrow.samples),
        bits(&whole.samples[from..from + 8_000])
    );
    let source = source_slice(&fixture, narrow_range);
    assert!(
        differing(&narrow.samples[..100], &source[..100]) > 50,
        "範囲の端も処理される"
    );
}

/// R8: 編集していない音符も PSOLA を通る。 編集した音符との境の 50 ms のつなぎは、元のサンプルと違う。
#[test]
fn the_unedited_note_next_to_an_edited_one_is_processed() {
    let fixture = mono_fixture();
    let phrase = phrase(vec![
        raised(note(1, VOICED_START, 19_200), 200.0),
        note(2, 19_200, VOICED_END),
    ]);
    let rendered = render(&fixture, &phrase, WIDE);
    let source = source_slice(&fixture, WIDE);
    let offset = WIDE.start.0 as usize;
    let unedited = 19_200 - offset..VOICED_END as usize - offset;
    let changed = differing(
        &rendered.samples[unedited.clone()],
        &source[unedited.clone()],
    );
    assert!(changed > 0, "{changed}");
    // 長さと端は R8 のとおり
    assert_eq!(rendered.samples.len(), 21_120);
    assert_eq!(rendered.samples[0].to_bits(), source[0].to_bits());
}

/// R8: 同じ入力を 2 回と、スレッドの数 1・4 でレンダリングしても、結果がビット単位で同じ。
#[test]
fn the_result_is_bit_identical_across_runs_and_thread_counts() {
    let fixture = mono_fixture();
    let phrase = raised_phrase();
    let reference = render(&fixture, &phrase, WIDE);
    assert_eq!(
        bits(&render(&fixture, &phrase, WIDE).samples),
        bits(&reference.samples)
    );
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドプール");
        let result = pool.install(|| render(&fixture, &phrase, WIDE));
        assert_eq!(
            bits(&result.samples),
            bits(&reference.samples),
            "スレッド {threads}"
        );
    }
}

/// R9: 左右が同じステレオは、左右の結果がビット単位で同じで、モノラルの結果と同じ。
#[test]
fn identical_channels_give_identical_results() {
    let (samples, marks) = standard_mono();
    let stereo = build(
        &[samples.clone(), samples.clone()],
        &marks,
        standard_class(),
    );
    let mono = mono_fixture();
    let phrase = raised_phrase();
    let rendered = render(&stereo, &phrase, WIDE);
    let reference = render(&mono, &phrase, WIDE);
    assert_eq!(rendered.samples.len(), 2 * 21_120);
    for (index, sample) in reference.samples.iter().enumerate() {
        assert_eq!(rendered.samples[2 * index].to_bits(), sample.to_bits());
        assert_eq!(rendered.samples[2 * index + 1].to_bits(), sample.to_bits());
    }
}

/// R9: 左右が違う信号でも、両チャンネルに同じピッチマークと比を使う。 右が左の -0.5 倍なら、結果も -0.5 倍になる
/// (2 のべきの倍率は丸め誤差を足さない)。
#[test]
fn both_channels_use_the_same_marks() {
    let (left, marks) = standard_mono();
    let right: Vec<f32> = left.iter().map(|sample| sample * -0.5).collect();
    let stereo = build(&[left, right], &marks, standard_class());
    let rendered = render(&stereo, &raised_phrase(), WIDE);
    assert_eq!(rendered.samples.len(), 2 * 21_120);
    let mut moved = 0;
    for frame in 0..21_120 {
        let (left, right) = (rendered.samples[2 * frame], rendered.samples[2 * frame + 1]);
        assert_eq!(right, left * -0.5, "フレーム {frame}");
        if left != 0.0 {
            moved += 1;
        }
    }
    assert!(moved > 10_000, "{moved}");
}

/// R11: 有声のフレームが 0 個のフレーズは、範囲のサンプルが元とビット単位で同じ。
#[test]
fn a_phrase_without_voiced_frames_returns_the_source() {
    let (samples, marks) = standard_mono();
    let class = standard_class()
        .into_iter()
        .map(|class| match class {
            FrameClass::Voiced => FrameClass::Unvoiced,
            other => other,
        })
        .collect();
    let fixture = build(&[samples], &marks, class);
    let rendered = render(&fixture, &raised_phrase(), WIDE);
    assert_eq!(bits(&rendered.samples), bits(&source_slice(&fixture, WIDE)));
}

/// R11: 空のピッチマークや 1 つだけのピッチマークでも panic せず、元のサンプルを返す。
#[test]
fn too_few_pitch_marks_return_the_source() {
    let (samples, _) = standard_mono();
    for marks in [vec![], vec![12_000]] {
        let fixture = build(std::slice::from_ref(&samples), &marks, standard_class());
        let rendered = render(&fixture, &raised_phrase(), WIDE);
        assert_eq!(
            bits(&rendered.samples),
            bits(&source_slice(&fixture, WIDE)),
            "マーク {marks:?}"
        );
    }
}

/// 前提が破られた範囲 (音符を含まない、音符の始まりより後に始まる、空) でも panic しない。
#[test]
fn ranges_that_do_not_fit_the_notes_do_not_panic() {
    let fixture = mono_fixture();
    let phrase = raised_phrase();
    let source = &fixture.source.samples;
    // 音符の前だけ・後だけの範囲は、有声の区間にかからず、元のサンプルのまま
    for (start, end) in [(0, 5_000), (30_000, 38_400)] {
        let rendered = render(&fixture, &phrase, span(start, end));
        assert_eq!(
            bits(&rendered.samples),
            bits(&source[start as usize..end as usize])
        );
    }
    // 音符の途中から始まる、途中で終わる
    for (start, end) in [(12_000, 40_000.min(TOTAL as u64)), (0, 20_000)] {
        let rendered = render(&fixture, &phrase, span(start, end));
        assert_eq!(rendered.samples.len(), (end - start) as usize);
    }
    let empty = render(&fixture, &phrase, span(100, 100));
    assert!(empty.samples.is_empty());
    assert_eq!(empty.range, span(100, 100));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "PsolaRenderer")]
fn a_range_past_the_source_is_rejected_in_debug_builds() {
    let fixture = mono_fixture();
    render(&fixture, &raised_phrase(), span(0, TOTAL as u64 + 1));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "PsolaRenderer")]
fn a_sample_rate_mismatch_is_rejected_in_debug_builds() {
    let mut fixture = mono_fixture();
    let class = standard_class();
    let len = class.len();
    fixture.frames = AnalysisFrames::new(
        44_100,
        HOP as u32,
        1,
        vec![None; len],
        vec![None; len],
        vec![0.0; len],
        vec![-20.0; len],
        vec![FrameClass::Silence; len],
    )
    .expect("解析のフレームの値");
    render(&fixture, &raised_phrase(), WIDE);
}

#[cfg(not(debug_assertions))]
#[test]
fn a_range_past_the_source_is_clamped_in_release_builds() {
    let fixture = mono_fixture();
    let rendered = render(
        &fixture,
        &raised_phrase(),
        span(30_000, TOTAL as u64 + 5_000),
    );
    assert_eq!(rendered.range, span(30_000, TOTAL as u64));
    assert_eq!(rendered.samples.len(), TOTAL - 30_000);
}

/// 母音の F0 を、フレームごとに ±40 セント揺らし、ドリフトも付けた解析結果に差し替えたフィクスチャ。
/// 揺れの倍率とドリフトの倍率が目標の式に効くようにする (音源の波形は変えない)。
fn wobbling_fixture() -> Fixture {
    let mut fixture = mono_fixture();
    let class = standard_class();
    let voiced = |frame: usize| class[frame] == FrameClass::Voiced;
    let f0 = (0..class.len())
        .map(|frame| voiced(frame).then(|| Cents(PITCH + 40.0 * (frame as f64 * 0.7).sin())))
        .collect();
    let drift = (0..class.len())
        .map(|frame| voiced(frame).then(|| Cents(15.0 * (frame as f64 * 0.05).cos())))
        .collect();
    let len = class.len();
    fixture.frames = AnalysisFrames::new(
        RATE,
        HOP as u32,
        1,
        f0,
        drift,
        vec![0.5; len],
        vec![-20.0; len],
        class,
    )
    .expect("解析のフレームの値");
    fixture
}

/// `whole` の音符を `at` (音源のフレーム) で 2 つに分ける。 値は引き継ぎ、後ろの音符の識別子は
/// `new_id`、前後とも `boundaries_edited` を真にする。 `Note` を直接組み直す (vox-core の `SplitNote` は使えない)。
fn split_note(whole: &Note, at: u64, new_id: u64) -> [Note; 2] {
    let mut first = whole.clone();
    first.src.end = SourceFrame(at);
    first.timing.base.len = FrameCount(at - whole.src.start.0);
    first.boundaries_edited = true;
    let mut second = whole.clone();
    second.id = NoteId(new_id);
    second.src.start = SourceFrame(at);
    second.timing.base.start = TrackFrame(at as i64);
    second.timing.base.len = FrameCount(whole.src.end.0 - at);
    second.boundaries_edited = true;
    [first, second]
}

/// 母音の途中 (14400..24000) の 1 つの音符に `edit` を掛けたフレーズと、それを `at` で分けたフレーズのレンダリングが
/// `bits` で等しいことを確かめる。 分ける前のレンダリングが音源と違う (編集が効いている) ことも確かめる。
fn assert_split_keeps_the_render(fixture: &Fixture, edit: impl Fn(Note) -> Note, at: u64) {
    let whole_note = edit(note(1, EDITED_START, EDITED_END));
    let whole = render(fixture, &phrase(vec![whole_note.clone()]), WIDE);
    let split = render(
        fixture,
        &phrase(split_note(&whole_note, at, 2).to_vec()),
        WIDE,
    );
    assert_eq!(
        bits(&split.samples),
        bits(&whole.samples),
        "分ける位置 {at}"
    );
    assert!(
        differing(&whole.samples, &source_slice(fixture, WIDE)) > 1_000,
        "編集が効いていない"
    );
}

/// 分ける音符の範囲。 前後も有声の区間なので、音符の外側の端にもつなぎが入る。
const EDITED_START: u64 = 14_400;
const EDITED_END: u64 = 24_000;

/// 分ける位置。 片側が 100 ms 未満 (片側の半分が 50 ms 未満) になる位置 (前 40 ms、後ろ 37.5 ms) と、ちょうど真ん中 (100 ms ずつ) を含む。
const SPLIT_POINTS: [u64; 3] = [EDITED_START + 1_920, 19_200, EDITED_END - 1_800];

/// SM4: 中心音高の `manual` を持つ音符を分けても、レンダリングの結果が変わらない。
#[test]
fn sm4_splitting_a_note_with_a_manual_center_keeps_the_render_bit_identical() {
    let fixture = mono_fixture();
    for at in SPLIT_POINTS {
        assert_split_keeps_the_render(&fixture, |note| raised(note, 200.0), at);
    }
}

/// SM4: 揺れの倍率とドリフトの倍率を持つ音符を分けても、レンダリングの結果が変わらない。
#[test]
fn sm4_splitting_a_note_with_modulation_and_drift_scales_keeps_the_render_bit_identical() {
    let fixture = wobbling_fixture();
    for at in SPLIT_POINTS {
        assert_split_keeps_the_render(
            &fixture,
            |mut note| {
                note.modulation_scale.manual = Some(0.2);
                note.drift_scale.manual = Some(2.0);
                note
            },
            at,
        );
    }
}

/// SM4: 無音化した音符を分けても、レンダリングの結果が変わらない (無音の範囲は分ける前と同じ)。
#[test]
fn sm4_splitting_a_muted_note_keeps_the_render_bit_identical() {
    let fixture = mono_fixture();
    let build_phrase = |split: bool| {
        let middle = muted(note(2, 15_000, 17_400));
        let middle_notes = if split {
            split_note(&middle, 15_960, 5).to_vec()
        } else {
            vec![middle]
        };
        let mut notes = vec![raised(note(1, VOICED_START, 15_000), 200.0)];
        notes.extend(middle_notes);
        notes.push(raised(note(3, 17_400, VOICED_END), 200.0));
        phrase(notes)
    };
    let whole = render(&fixture, &build_phrase(false), WIDE);
    let split = render(&fixture, &build_phrase(true), WIDE);
    assert_eq!(bits(&split.samples), bits(&whole.samples));
    // 無音の範囲の内側は 0、外側は編集が効いている
    let offset = WIDE.start.0 as usize;
    assert!(
        whole.samples[15_240 - offset..17_160 - offset]
            .iter()
            .all(|sample| *sample == 0.0)
    );
    assert!(differing(&whole.samples, &source_slice(&fixture, WIDE)) > 1_000);
}

/// SM4: 編集値のない音符を分けても、レンダリングの結果が変わらない。 編集値のないフレーズは実際にはレンダリングされず
/// 音源のまま出るので (`has_render_edit`)、ここでは `PsolaRenderer` を直接呼んで分ける前と後を比べる。
/// (中心音高が解析値のままでも、PSOLA の出力は音源と 216 サンプルで違うため、音源そのものとの比較はしない。)
#[test]
fn sm4_splitting_an_unedited_note_keeps_the_render_bit_identical() {
    let fixture = mono_fixture();
    let whole_note = note(1, EDITED_START, EDITED_END);
    let whole = render(&fixture, &phrase(vec![whole_note.clone()]), WIDE);
    for at in SPLIT_POINTS {
        let split = render(
            &fixture,
            &phrase(split_note(&whole_note, at, 2).to_vec()),
            WIDE,
        );
        assert_eq!(
            bits(&split.samples),
            bits(&whole.samples),
            "分ける位置 {at}"
        );
    }
}

/// SM4: 編集した音符 A の隣の、編集値のない音符 B (100 ms 未満) を分けても、レンダリングの結果が変わらない。
/// A の終わりのつなぎの幅は、B 全体の長さで決まる。
#[test]
fn sm4_splitting_an_unedited_neighbour_keeps_the_edited_note_bit_identical() {
    let fixture = mono_fixture();
    let a = raised(note(1, EDITED_START, 18_000), 200.0);
    let b = note(2, 18_000, 19_920);
    let whole = render(&fixture, &phrase(vec![a.clone(), b.clone()]), WIDE);
    assert!(differing(&whole.samples, &source_slice(&fixture, WIDE)) > 1_000);
    for at in [18_960, 18_480, 19_440] {
        let [first, second] = split_note(&b, at, 3);
        let split = render(&fixture, &phrase(vec![a.clone(), first, second]), WIDE);
        assert_eq!(
            bits(&split.samples),
            bits(&whole.samples),
            "分ける位置 {at}"
        );
    }
}

/// SM10: 接する 2 つの無音の音符は 1 つの範囲で、間にフェードはなく、外側の両端だけに 5 ms のフェードが入る。
#[test]
fn sm10_adjacent_muted_notes_are_one_range() {
    let fixture = mono_fixture();
    let build_phrase = |mute: bool| {
        let (first, second) = (note(2, 15_000, 16_000), note(3, 16_000, 17_000));
        let (first, second) = if mute {
            (muted(first), muted(second))
        } else {
            (first, second)
        };
        phrase(vec![
            note(1, VOICED_START, 15_000),
            first,
            second,
            note(4, 17_000, VOICED_END),
        ])
    };
    let plain = render(&fixture, &build_phrase(false), WIDE);
    let silenced = render(&fixture, &build_phrase(true), WIDE);
    let offset = WIDE.start.0 as usize;
    // 間の境 (16000) の前後 2 サンプル
    for frame in [15_998, 15_999, 16_000, 16_001] {
        assert_eq!(silenced.samples[frame - offset], 0.0, "間 {frame}");
    }
    // 範囲 (15000..17000) の外側の両端だけが 5 ms のフェード。 (音符の中の位置, 係数)
    let mut sensitive = 0;
    for (position, coefficient) in [
        (0_usize, 239.0 / 240.0),
        (1, 238.0 / 240.0),
        (120, 119.0 / 240.0),
        (238, 1.0 / 240.0),
        (239, 0.0),
        (1_760, 0.0),
        (1_761, 1.0 / 240.0),
        (1_879, 119.0 / 240.0),
        (1_998, 238.0 / 240.0),
        (1_999, 239.0 / 240.0),
    ] {
        let index = 15_000 + position - offset;
        let (plain_sample, muted_sample) = (plain.samples[index], silenced.samples[index]);
        let expected = f64::from(plain_sample) * coefficient;
        assert!(
            (f64::from(muted_sample) - expected).abs() < 1e-6,
            "位置 {position}: {muted_sample} {expected}"
        );
        if coefficient > 0.0 && plain_sample.abs() > 0.02 {
            sensitive += 1;
        }
    }
    assert!(sensitive >= 4, "{sensitive}");
    // 範囲の外は変わらない
    for frame in (WIDE.start.0 as usize..15_000).chain(17_000..WIDE.end.0 as usize) {
        assert_eq!(
            silenced.samples[frame - offset].to_bits(),
            plain.samples[frame - offset].to_bits(),
            "範囲の外 {frame}"
        );
    }
}

/// SM10: 無音の音符の直前の無声のフレームは、元のサンプルのままである (無音の範囲は音符の範囲だけ)。
/// 接する 2 つの無音の音符の先頭でも同じ。
#[test]
fn sm10_the_frame_before_a_muted_note_is_kept() {
    let fixture = mono_fixture();
    let build_phrase = |mute: bool| {
        let (first, second) = (note(1, VOICED_START, 15_000), note(2, 15_000, VOICED_END));
        let (first, second) = if mute {
            (muted(first), muted(second))
        } else {
            (first, second)
        };
        phrase(vec![first, second])
    };
    let plain = render(&fixture, &build_phrase(false), WIDE);
    let silenced = render(&fixture, &build_phrase(true), WIDE);
    let source = source_slice(&fixture, WIDE);
    let offset = WIDE.start.0 as usize;
    // フレーム 39 (9360..9600) は無声 (雑音)
    let before = 9_360 - offset..VOICED_START as usize - offset;
    assert_eq!(
        bits(&silenced.samples[before.clone()]),
        bits(&source[before.clone()])
    );
    assert!(source[before].iter().any(|sample| sample.abs() > 0.05));
    // 音符の最初のサンプルから無音のフェードが入る
    let index = VOICED_START as usize - offset;
    let expected = f64::from(plain.samples[index]) * (239.0 / 240.0);
    assert!((f64::from(silenced.samples[index]) - expected).abs() < 1e-6);
    // 間 (15000) にはフェードがない
    let middle = 15_000 - offset;
    assert_eq!(silenced.samples[middle - 1], 0.0);
    assert_eq!(silenced.samples[middle], 0.0);
}
