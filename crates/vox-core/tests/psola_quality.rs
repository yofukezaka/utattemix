//! PSOLA の音質の回帰テスト (R1・R2・R3・R8 の音質・R9 の F0・R17)。
//!
//! 合成信号 (フォルマントを持つ母音) を `PsolaRenderer` で変換し、変換後の音の F0 と倍音の振幅を、
//! 変換に使ったピッチマークに頼らない方法で測って、目標のピッチカーブと合成に使ったスペクトル包絡と比べる。
//!
//! - F0: `Pyin` (vox-analysis) で測る。
//! - 倍音の振幅: 目標の周期の 4 倍の長さの Hann 窓で切り出し、このファイルの中の直接の DFT (Goertzel) で、
//!   目標の F0 の k 倍の ±F0/2 を 1 Hz 刻みで評価した最大を取る。
//!
//! 測定器の確かめ (`the_measurement_recovers_the_truth_of_unconverted_signals`) を最初に置く。 変換しない元の
//! 信号を同じ方法で測り、F0 の誤差の中央値が 1 セント以下、包絡の差が 0.5 dB 以下であることを確かめる。
//!
//! # Pyin の時刻の取り方
//!
//! `F0Track` の文書は、フレーム i を元音源時刻 `i × hop` に当たると書く。 `Pyin` の F0 は、
//! そのフレームが切り出す区間 (`crates/vox-analysis/src/pyin/mod.rs` の `PyinFrameAnalyzer::analyze`) の
//! 差分関数 `d(τ) = Σ_{j<W} (x[s + j] − x[s + j + τ])²` から求める。 `s = i × hop − PYIN_LEAD`
//! (`PYIN_LEAD` は区間の始まりがフレームの時刻より前に出るサンプル数)、`W = tau_max = ceil(sample_rate / 55)`。
//! `x[s + j]` と `x[s + j + τ]` の組が周期 τ を支持するので、F0 は時刻 `s + j + τ / 2` (j は 0 から W − 1) の
//! 音高の平均を表し、その中心は `s + (W + τ) / 2`、幅は W である。
//! 220 Hz (τ ≈ 218) では中心が `i × hop` より約 0.4 ms 早い。 中心のずれは小さいが、F0 は幅 W (約 18 ms) の
//! 平均になるので、瞬時の音高とは今も差がある (220 Hz のビブラートを `i × hop` の瞬時の音高と比べると、中央値で
//! 約 0.9 セント)。 そこで、Pyin の F0 と比べる正解と目標は、この区間の中の平均の音高にする
//! (`expected_pyin_cents`)。
//!
//! ただし 120 Hz より低い音では、`Pyin` はビタビの後に、F0 をさらに (T − 1/120 秒) ÷ 2 だけ前の時刻の値に
//! 置き換える (T はそのフレームの周期。 `crates/vox-analysis/src/pyin/low_pitch.rs`)。 `expected_pyin_cents` は
//! この補正を含めない。 一定の音高は補正で値が変わらないので、影響するのは、120 Hz より低く音高が動く
//! `cd6_drawn_span_meets_the_f0_limit` の 100 Hz の場合だけで、その場合も基準の 5 セントに収まる。
//!
//! 一方、レンダラーに渡す `AnalysisFrames` の F0 は、`F0Track` の文書と `pitch_shift_curve` の前提どおり、
//! サンプル `i × hop` の瞬時の音高にする (フレームの時刻が `i × hop` だと仮定した変化量を、同じ時刻の音に
//! 掛けるため。 `Pyin` の値は区間の平均で、中心の時刻も音高によって少しずれるので、それを渡すと、倍率 0 の
//! 揺れの除去にその差の分の揺れが残る)。

use std::collections::BTreeSet;
use std::f64::consts::PI;

use vox_model::{
    AnalysisFrames, AnalysisHash, Cents, CurveOverride, CurveSpan, FrameClass, FrameCount, Layered,
    Note, NoteId, OutputSpan, Phrase, PitchMarks, SourceFrame, SourceHash, SourceRange,
    TimingLayers, TrackFrame,
};
use vox_render::{
    PhraseRenderInput, PsolaRenderer, SourceSamples, VoiceRenderer, target_pitch_curve,
    target_pitch_curve_in,
};
use vox_testkit::formant_voice;

mod common;

use common::quality::{
    EDGE, F0_LIMIT, HOP, RATE, Report, cents_of, envelope_excess_limit, envelope_rms,
    expected_pyin_cents, f0_error_median, hz_of, ideal_envelope_rms, largest_second_difference,
    lowering_gain, measure_f0,
};

/// 母音の前後の無音 (0.1 秒)。
const LEAD: usize = 4_800;
/// 母音の長さ (1.0 秒)。
const VOWEL_LEN: usize = 48_000;
const TOTAL: usize = LEAD + VOWEL_LEN + LEAD;
const VOWEL_END: usize = LEAD + VOWEL_LEN;
/// 母音の始まりと終わりの上げ下げ (5 ms)。
const FADE: usize = 240;
/// レンダリングの範囲が音符の外へ広がる長さ (のりしろ。 20 ms)。
const MARGIN: usize = 960;
/// 有声の区間の端のつなぎの長さ (5 ms)。
const FRAMES_5_MS: usize = 240;
const SHIFTS: [f64; 8] = [-400.0, -200.0, -100.0, -50.0, 50.0, 100.0, 200.0, 400.0];

/// 合成する母音の音高の種類。
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// 一定の音高 (Hz)。
    Steady(f64),
    /// 220 Hz を中心にした、5.5 Hz・±50 セントのビブラート。
    Vibrato,
    /// ビブラートに、1 秒で +60 セントの直線のドリフトを足したもの。
    VibratoDrift,
}

impl Kind {
    /// 時刻 `time` (音源のサンプル。 小数でよい) の瞬時の音高 (セント)。
    fn pitch(self, time: f64) -> f64 {
        let local = time - LEAD as f64;
        let vibrato = 50.0 * (2.0 * PI * 5.5 * local / f64::from(RATE)).sin();
        match self {
            Kind::Steady(hz) => cents_of(hz),
            Kind::Vibrato => cents_of(220.0) + vibrato,
            Kind::VibratoDrift => cents_of(220.0) + 60.0 * local / f64::from(RATE) + vibrato,
        }
    }

    /// 音符の中心音高の解析値 (母音の全体の平均の音高)。
    fn center(self) -> f64 {
        match self {
            Kind::Steady(hz) => cents_of(hz),
            Kind::Vibrato => cents_of(220.0),
            Kind::VibratoDrift => cents_of(220.0) + 30.0,
        }
    }

    /// 信号の中心の音高 (Hz)。 包絡の基準の段を決める。 一定の音高はその音高そのもの (セントを経由しない)。
    fn center_hz(self) -> f64 {
        match self {
            Kind::Steady(hz) => hz,
            Kind::Vibrato => 220.0,
            Kind::VibratoDrift => unreachable!("包絡の判定に使わない"),
        }
    }

    /// 時刻 `time` のドリフト (中心音高からの直線の分)。
    fn drift(self, time: f64) -> f64 {
        match self {
            Kind::VibratoDrift => 60.0 * (time - LEAD as f64) / f64::from(RATE) - 30.0,
            _ => 0.0,
        }
    }
}

/// 始まりと終わりの 5 ms を線形に上げ下げする振幅。
fn fade(index: usize) -> f64 {
    (index.min(VOWEL_LEN - index) as f64 / FADE as f64).min(1.0)
}

struct Vowel {
    samples: Vec<f32>,
    /// 母音の中のピッチマークの正解 (音源の時刻)。
    marks: Vec<usize>,
}

/// 母音 1 つ (前後に無音)。
fn vowel(kind: Kind) -> Vowel {
    let voice = formant_voice(RATE, VOWEL_LEN, |i| kind.pitch((LEAD + i) as f64), fade);
    let mut samples = vec![0.0_f32; LEAD];
    samples.extend(&voice.samples);
    samples.extend(vec![0.0_f32; LEAD]);
    assert_eq!(samples.len(), TOTAL);
    Vowel {
        samples,
        marks: voice
            .cycle_starts
            .iter()
            .map(|start| start + LEAD)
            .collect(),
    }
}

/// 右のチャンネル用: 左と同じ音高の列で、各倍音の位相を 90 度ずらし、倍音の振幅を 1/k にした信号。
fn quadrature_vowel(kind: Kind) -> Vec<f32> {
    let limit = 0.9 * f64::from(RATE) / 2.0;
    let mut phase = 0.0_f64;
    let mut raw = vec![0.0_f64; TOTAL];
    for i in 0..VOWEL_LEN {
        let frequency = hz_of(kind.pitch((LEAD + i) as f64));
        let mut sum = 0.0;
        let mut k = 1.0_f64;
        while k * frequency <= limit {
            sum += (k * phase + PI / 2.0).sin() / k;
            k += 1.0;
        }
        raw[LEAD + i] = sum * fade(i);
        phase += 2.0 * PI * frequency / f64::from(RATE);
    }
    let largest = raw.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    raw.iter().map(|x| (x * 0.3 / largest) as f32).collect()
}

struct VecSource {
    samples: Vec<f32>,
    channels: u16,
}

// SAFETY: `&self` からは `Vec` を変えられず (内部可変性を持たない)、`interleaved` は毎回同じ `Vec` の中身を返す。
// `frames()` は `len / channels` で、`fixture` がチャンネルごとの波形を 1 フレームずつ交互に並べる
// (`TOTAL × チャンネル数` 個) ので割り切れ、長さは `frames() × channels()` になる。
unsafe impl SourceSamples for VecSource {
    fn interleaved(&self) -> &[f32] {
        &self.samples
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn frames(&self) -> FrameCount {
        FrameCount((self.samples.len() / usize::from(self.channels)) as u64)
    }
}

/// 母音の 1 つ以上のチャンネルと、レンダラーに渡す解析の値とピッチマーク。
struct Fixture {
    kind: Kind,
    channels: Vec<Vec<f32>>,
    source: VecSource,
    frames: AnalysisFrames,
    marks: PitchMarks,
}

fn fixture(kind: Kind, channels: Vec<Vec<f32>>, marks: &[usize]) -> Fixture {
    fixture_with_run(kind, channels, marks, LEAD..VOWEL_END)
}

/// `fixture` の、有声と判定する範囲 `voiced` (音源のサンプル) を指定する版。 音源の長さは `channels` の長さで決まる
/// (`HOP` で割り切れること)。
fn fixture_with_run(
    kind: Kind,
    channels: Vec<Vec<f32>>,
    marks: &[usize],
    voiced: std::ops::Range<usize>,
) -> Fixture {
    let total = channels[0].len();
    let mut interleaved = Vec::with_capacity(total * channels.len());
    for i in 0..total {
        for channel in &channels {
            interleaved.push(channel[i]);
        }
    }
    let count = total / HOP;
    let is_voiced = |i: usize| voiced.contains(&(i * HOP));
    let class: Vec<FrameClass> = (0..count)
        .map(|i| {
            if is_voiced(i) {
                FrameClass::Voiced
            } else {
                FrameClass::Silence
            }
        })
        .collect();
    let f0 = (0..count)
        .map(|i| is_voiced(i).then(|| Cents(kind.pitch((i * HOP) as f64))))
        .collect();
    let drift = (0..count)
        .map(|i| is_voiced(i).then(|| Cents(kind.drift((i * HOP) as f64))))
        .collect();
    let frames = AnalysisFrames::new(
        RATE,
        HOP as u32,
        1,
        f0,
        drift,
        vec![0.5; count],
        vec![-20.0; count],
        class,
    )
    .expect("解析のフレームの値");
    let pitch_marks = PitchMarks::new(
        SourceHash([1; 32]),
        AnalysisHash([2; 32]),
        RATE,
        1,
        marks.iter().map(|mark| SourceFrame(*mark as u64)).collect(),
    )
    .expect("狭義に増えるマーク");
    Fixture {
        kind,
        source: VecSource {
            samples: interleaved,
            channels: channels.len() as u16,
        },
        channels,
        frames,
        marks: pitch_marks,
    }
}

fn mono_fixture(kind: Kind) -> Fixture {
    let voice = vowel(kind);
    fixture(kind, vec![voice.samples], &voice.marks)
}

fn range(start: usize, end: usize) -> SourceRange {
    SourceRange {
        start: SourceFrame(start as u64),
        end: SourceFrame(end as u64),
    }
}

/// 母音を `start..end` の音符にする。 中心音高の解析値は `kind.center()`。
fn note(kind: Kind, id: u64, start: usize, end: usize) -> Note {
    Note {
        id: NoteId(id),
        src: range(start, end),
        center: Layered {
            base: Cents(kind.center()),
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
                len: FrameCount((end - start) as u64),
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

/// 中心音高の `manual` を、解析値 + `shift` セントにする。
fn shifted(mut note: Note, shift: f64) -> Note {
    note.center.manual = Some(Cents(note.center.base.0 + shift));
    note
}

fn scaled(mut note: Note, modulation: f64, drift: f64) -> Note {
    note.modulation_scale.manual = Some(modulation);
    note.drift_scale.manual = Some(drift);
    note
}

fn phrase(notes: Vec<Note>) -> Phrase {
    Phrase::new(notes).expect("順に並んだ音符")
}

/// 母音の全体を 1 つの音符にして、`shift` セント動かしたフレーズ。
fn vowel_phrase(kind: Kind, shift: f64) -> Phrase {
    phrase(vec![shifted(note(kind, 1, LEAD, VOWEL_END), shift)])
}

/// `phrase` を、母音の前後に 20 ms のりしろを足した範囲でレンダリングして、音源の残りは元のままつないだ
/// 全体 (チャンネルごと) を返す。
fn render(fixture: &Fixture, phrase: &Phrase) -> Vec<Vec<f32>> {
    let range = range(LEAD - MARGIN, VOWEL_END + MARGIN);
    let rendered = PsolaRenderer.render(&PhraseRenderInput {
        source: &fixture.source,
        phrase,
        range,
        target: range,
        frames: &fixture.frames,
        pitch_marks: &fixture.marks,
    });
    assert_eq!(rendered.range, range);
    let count = fixture.channels.len();
    let mut output = fixture.channels.clone();
    for (offset, frame) in (LEAD - MARGIN..VOWEL_END + MARGIN).enumerate() {
        for (channel, samples) in output.iter_mut().enumerate() {
            samples[frame] = rendered.samples[offset * count + channel];
        }
    }
    output
}

/// 目標のピッチカーブ (解析のフレームごと) を、フレームの間は線形に補間した時刻 → セントの関数にする。
fn interpolated(curve: Vec<Option<Cents>>) -> impl Fn(f64) -> f64 {
    move |time: f64| {
        let position = (time / HOP as f64).max(0.0);
        let low = (position.floor() as usize).min(curve.len() - 1);
        let high = (low + 1).min(curve.len() - 1);
        let fraction = position - position.floor();
        match (curve[low], curve[high]) {
            (Some(a), Some(b)) => a.0 + (b.0 - a.0) * fraction,
            (Some(a), None) => a.0,
            (None, Some(b)) => b.0,
            (None, None) => panic!("有声でないフレームの目標: 時刻 {time}"),
        }
    }
}

/// 判定の対象の解析のフレーム (始まりが `start + 50 ms` 以上、`end − 50 ms` 以下)。
fn judged_frames(start: usize, end: usize) -> Vec<usize> {
    common::quality::judged_frames(TOTAL, start, end)
}

/// 母音の理想の復元の差 (dB)。 ビブラートは、中心の音高の −50 セントから +50 セントを 5 セント刻みにした
/// 21 個の音高のそれぞれの理想の復元の差の最大。
fn ideal_envelope_rms_of(kind: Kind, shift: f64) -> f64 {
    match kind {
        Kind::Steady(hz) => ideal_envelope_rms(hz, shift),
        Kind::VibratoDrift => unreachable!("包絡の判定に使わない"),
        Kind::Vibrato => (-10..=10)
            .map(|step| {
                let hz = hz_of(cents_of(kind.center_hz()) + f64::from(step) * 5.0);
                ideal_envelope_rms(hz, shift)
            })
            .fold(0.0_f64, f64::max),
    }
}

/// 理想の復元の差: 移調量 0 で 0、2026-12-13 の調べの値と合う。
#[test]
fn the_ideal_restoration_matches_the_recorded_values() {
    for hz in [100.0, 220.0, 400.0] {
        let zero = ideal_envelope_rms(hz, 0.0);
        assert!(zero <= 1e-9, "{hz} Hz 移調量 0: {zero}");
    }
    for (hz, shift, expected) in [
        (400.0, -100.0, 2.77),
        (220.0, 100.0, 1.43),
        (100.0, -400.0, 0.22),
    ] {
        let value = ideal_envelope_rms(hz, shift);
        assert!(
            (value - expected).abs() <= 0.01,
            "{hz} Hz {shift:+} セント: {value} (期待 {expected})"
        );
    }
}

/// ビブラートの理想の復元の差は、中心 220 Hz の −50〜+50 セントを 5 セント刻みにした 21 個の音高の最大で、
/// 220 Hz の値以上。
#[test]
fn the_vibrato_ideal_restoration_is_the_maximum_over_21_pitches() {
    for shift in [-100.0, 100.0, 400.0] {
        let expected = (-10..=10)
            .map(|step| {
                let hz = 220.0 * (f64::from(step) * 5.0 / 1200.0).exp2();
                ideal_envelope_rms(hz, shift)
            })
            .fold(f64::MIN, f64::max);
        let value = ideal_envelope_rms_of(Kind::Vibrato, shift);
        assert!(
            (value - expected).abs() <= 1e-12,
            "移調 {shift:+}: {value} != {expected}"
        );
        let center = ideal_envelope_rms(220.0, shift);
        assert!(value >= center, "移調 {shift:+}: {value} < {center}");
    }
}

/// 上乗せの基準の段の境: 220 Hz は低い段、220 Hz より上は高い段、400 Hz は高い段。
#[test]
fn the_excess_limit_steps_at_220_hz() {
    assert_eq!(envelope_excess_limit(100.0), 1.5);
    assert_eq!(envelope_excess_limit(220.0), 1.5);
    assert_eq!(envelope_excess_limit(220.001), 5.5);
    assert_eq!(envelope_excess_limit(400.0), 5.5);
}

/// 測定器の確かめ: 変換しない元の信号を同じ方法で測り、F0 の誤差の中央値が 1 セント以下、包絡の差が
/// 0.5 dB 以下であること。 これを満たさない測り方では PSOLA の合否を判定できない。
#[test]
fn the_measurement_recovers_the_truth_of_unconverted_signals() {
    let mut report = Report::default();
    for (name, kind) in [
        ("100 Hz", Kind::Steady(100.0)),
        ("220 Hz", Kind::Steady(220.0)),
        ("400 Hz", Kind::Steady(400.0)),
        ("ビブラート", Kind::Vibrato),
        ("ドリフト", Kind::VibratoDrift),
    ] {
        let voice = vowel(kind);
        let pitch = |time: f64| kind.pitch(time);
        let frames = judged_frames(LEAD, VOWEL_END);
        let f0 = f0_error_median(&voice.samples, &pitch, &frames);
        report.check(
            &format!("[測定器 {name}] F0 の誤差の中央値"),
            f0,
            1.0,
            "セント",
        );
        let envelope = envelope_rms(&voice.samples, &pitch, LEAD, VOWEL_END);
        report.check(&format!("[測定器 {name}] 包絡の差"), envelope, 0.5, "dB");
    }
    report.finish();
}

/// 変換後の音の目標の音高 (時刻 → セント)。 `target_pitch_curve` を、フレームの間は線形に補間する。
fn target_of(fixture: &Fixture, phrase: &Phrase) -> impl Fn(f64) -> f64 {
    interpolated(target_pitch_curve(phrase, &fixture.frames))
}

/// 母音の全体を `shift` セント動かして変換し、判定の対象の F0 の誤差の中央値 (セント) と包絡の差 (dB) を返す。
/// 判定の対象のフレームで、目標のピッチカーブが `F0 + shift` であることも確かめる。
fn convert_and_measure(
    fixture: &Fixture,
    shift: f64,
    channel: usize,
    envelope: bool,
) -> (f64, f64) {
    let phrase = vowel_phrase(fixture.kind, shift);
    let curve = target_pitch_curve(&phrase, &fixture.frames);
    let frames = judged_frames(LEAD, VOWEL_END);
    for &frame in &frames {
        let expected = fixture.frames.f0()[frame].expect("有声").0 + shift;
        let actual = curve[frame].expect("有声").0;
        assert!(
            (actual - expected).abs() < 1e-9,
            "フレーム {frame}: {actual} != {expected}"
        );
    }
    let target = interpolated(curve);
    let output = render(fixture, &phrase);
    let f0 = f0_error_median(&output[channel], &target, &frames);
    let envelope = if envelope {
        envelope_rms(&output[channel], &target, LEAD, VOWEL_END)
    } else {
        0.0
    };
    (f0, envelope)
}

fn check_all_shifts(report: &mut Report, name: &str, fixture: &Fixture) {
    for shift in SHIFTS {
        let (f0, envelope) = convert_and_measure(fixture, shift, 0, true);
        let label = format!("[{name} {shift:+}]");
        report.check(
            &format!("{label} F0 の誤差の中央値"),
            f0,
            F0_LIMIT,
            "セント",
        );
        report.check_excess(
            &format!("{label} 包絡"),
            envelope,
            ideal_envelope_rms_of(fixture.kind, shift),
            envelope_excess_limit(fixture.kind.center_hz()),
        );
    }
}

/// R1: 一定の音高の母音 (100・220・400 Hz) で、8 通りの移調量のそれぞれが F0 の基準と、包絡の差の上乗せ
/// (変換後の差 − 理想の復元の差。 220 Hz 以下は 1.5 dB、220 Hz より上は 5.5 dB) の基準を満たす。
#[test]
fn steady_vowels_meet_the_f0_and_envelope_limits_for_all_shifts() {
    let mut report = Report::default();
    for hz in [100.0, 220.0, 400.0] {
        check_all_shifts(
            &mut report,
            &format!("R1 {hz} Hz"),
            &mono_fixture(Kind::Steady(hz)),
        );
    }
    report.finish();
}

/// R2: ビブラートの母音で R1 と同じ (目標のピッチカーブはビブラートを保つ)。
#[test]
fn a_vibrato_vowel_meets_the_f0_and_envelope_limits_for_all_shifts() {
    let mut report = Report::default();
    check_all_shifts(&mut report, "R2 ビブラート", &mono_fixture(Kind::Vibrato));
    report.finish();
}

/// R3: ビブラートとドリフトを持つ母音を、揺れの倍率とドリフトの倍率をそれぞれ 0・0.5・1・2 にして
/// `PsolaRenderer` で直接レンダリングし (`plan_segments` を通さない)、目標との差の中央値が 5 セント以下。
/// 倍率 0 の目標には揺れ (またはドリフト) がないので、この基準は揺れ (またはドリフト) が残らないことを表す。
/// 中心音高の `manual` (+100) と倍率を同時に持つ音符でも同じ。
#[test]
fn modulation_and_drift_scales_follow_the_target() {
    let fixture = mono_fixture(Kind::VibratoDrift);
    let frames = judged_frames(LEAD, VOWEL_END);
    let mut report = Report::default();
    let scales = [0.0, 0.5, 1.0, 2.0];
    let combinations: Vec<(f64, f64)> = scales
        .iter()
        .map(|&scale| (scale, 1.0))
        .chain(scales.iter().map(|&scale| (1.0, scale)))
        .chain([(0.0, 0.0), (2.0, 2.0)])
        .collect();
    for shift in [0.0, 100.0] {
        for &(modulation, drift) in &combinations {
            let edited = scaled(note(fixture.kind, 1, LEAD, VOWEL_END), modulation, drift);
            let phrase = phrase(vec![shifted(edited, shift)]);
            let target = target_of(&fixture, &phrase);
            let output = render(&fixture, &phrase);
            let f0 = f0_error_median(&output[0], &target, &frames);
            report.check(
                &format!(
                    "[R3 揺れ {modulation} ドリフト {drift} 移調 {shift:+}] F0 と目標の差の中央値"
                ),
                f0,
                F0_LIMIT,
                "セント",
            );
        }
    }
    report.finish();
}

/// VA6 (f054): 揺れの倍率 0 の音符と、ドリフトの倍率 0 の音符を `PsolaRenderer` で直接レンダリングし、変換後の F0 が、
/// その成分を持たない目標に 5 セント以内で従う。 目標自体にも、その成分がない。
///
/// 成分を持たない目標は、合成の定義から書く。 `Kind::VibratoDrift` の音高は、中心音高 (220 Hz の音高 + 30 セント) +
/// ドリフト (1 秒で 60 セントの直線、中心は 0) + モジュレーション (±50 セントのビブラート) である。
/// - 揺れなし: 220 Hz の音高 + 1 秒で 60 セントの直線 (中心音高 + ドリフト)
/// - ドリフトなし: 220 Hz の音高 + 30 セント + ビブラート (中心音高 + モジュレーション)
#[test]
fn va6_zero_scale_leaves_no_modulation_or_drift() {
    let fixture = mono_fixture(Kind::VibratoDrift);
    let frames = judged_frames(LEAD, VOWEL_END);
    let local = |time: f64| time - LEAD as f64;
    let without_modulation = |time: f64| cents_of(220.0) + 60.0 * local(time) / f64::from(RATE);
    let without_drift = |time: f64| {
        cents_of(220.0) + 30.0 + 50.0 * (2.0 * PI * 5.5 * local(time) / f64::from(RATE)).sin()
    };
    let mut report = Report::default();
    check_zero_scale(
        &mut report,
        &fixture,
        &frames,
        "揺れ 0",
        (0.0, 1.0),
        &without_modulation,
    );
    check_zero_scale(
        &mut report,
        &fixture,
        &frames,
        "ドリフト 0",
        (1.0, 0.0),
        &without_drift,
    );
    report.finish();
}

/// VA6 の 1 つの場合。 揺れとドリフトの倍率を `scales` (揺れ, ドリフト) にした音符の、目標の音高が `expected` (時刻 →
/// セント) と等しく、変換後の F0 が `expected` に従うこと。
fn check_zero_scale(
    report: &mut Report,
    fixture: &Fixture,
    frames: &[usize],
    name: &str,
    scales: (f64, f64),
    expected: &dyn Fn(f64) -> f64,
) {
    let edited = scaled(note(fixture.kind, 1, LEAD, VOWEL_END), scales.0, scales.1);
    let phrase = phrase(vec![edited]);
    // 目標の音高に、除いた成分が残っていない: 有声のどのフレームでも、目標 − 期待する音高 = 0
    let curve = target_pitch_curve(&phrase, &fixture.frames);
    let voiced: Vec<usize> = (0..curve.len()).filter(|&i| curve[i].is_some()).collect();
    assert!(
        voiced.len() > frames.len(),
        "有声のフレームは判定の対象より多い"
    );
    for &frame in &voiced {
        let actual = curve[frame].expect("有声").0;
        let wanted = expected((frame * HOP) as f64);
        assert!(
            (actual - wanted).abs() < 1e-9,
            "[VA6 {name}] フレーム {frame}: 目標 {actual} != {wanted}"
        );
    }
    // 変換後の F0 が、その目標に従う
    let output = render(fixture, &phrase);
    let f0 = f0_error_median(&output[0], expected, frames);
    report.check(
        &format!("[VA6 {name}] F0 と成分を持たない目標の差の中央値"),
        f0,
        F0_LIMIT,
        "セント",
    );
}

/// 2 つの音符 (前半は編集しない、後半は +200 セント) を並べたフレーズ。
fn two_note_phrase(kind: Kind, middle: usize) -> Phrase {
    phrase(vec![
        note(kind, 1, LEAD, middle),
        shifted(note(kind, 2, middle, VOWEL_END), 200.0),
    ])
}

/// R8 (音質): 2 音符のうち 1 つだけ +200 のフレーズで、編集していない音符の範囲の F0 の誤差 (目標は元の F0) と
/// 包絡の差の上乗せが、その音高の段の基準 (5 セント・220 Hz は 1.5 dB) を満たす。
#[test]
fn the_unedited_note_of_an_edited_phrase_keeps_its_pitch_and_envelope() {
    let kind = Kind::Steady(220.0);
    let fixture = mono_fixture(kind);
    let middle = LEAD + VOWEL_LEN / 2;
    let output = render(&fixture, &two_note_phrase(kind, middle));
    let original = |time: f64| kind.pitch(time);
    let frames = judged_frames(LEAD, middle);
    let mut report = Report::default();
    report.check(
        "[R8 編集していない音符] F0 の誤差の中央値",
        f0_error_median(&output[0], &original, &frames),
        F0_LIMIT,
        "セント",
    );
    // 編集していない音符は移調量 0 なので、理想の復元の差は 0 で、上乗せは変換後の差そのもの
    report.check_excess(
        "[R8 編集していない音符] 包絡",
        envelope_rms(&output[0], &original, LEAD, middle),
        ideal_envelope_rms_of(kind, 0.0),
        envelope_excess_limit(kind.center_hz()),
    );
    report.finish();
}

/// R9 (F0): 左右が違う信号のステレオで、両チャンネルを同じピッチマーク (左の `cycle_starts`) で処理しても、
/// 左右とも R1 の F0 の基準を満たす。 右は、左と同じ音高の列で、各倍音の位相を 90 度ずらし、振幅を 1/k にした信号。
#[test]
fn both_channels_of_a_stereo_source_meet_the_f0_limit() {
    let kind = Kind::Steady(220.0);
    let left = vowel(kind);
    let right = quadrature_vowel(kind);
    assert_ne!(left.samples, right);
    let fixture = fixture(kind, vec![left.samples, right], &left.marks);
    let mut report = Report::default();
    for shift in SHIFTS {
        for (channel, name) in [(0, "左"), (1, "右")] {
            let (f0, _) = convert_and_measure(&fixture, shift, channel, false);
            report.check(
                &format!("[R9 {name} {shift:+}] F0 の誤差の中央値"),
                f0,
                F0_LIMIT,
                "セント",
            );
        }
    }
    report.finish();
}

/// R17: 同じ有声の区間で隣り合う 2 音符 (後ろだけ +200) をレンダリングすると、境界の前後 50 ms の中で隣り合う
/// 解析のフレームの変換後の F0 の差が 200 セントより小さく (段差がない)、50 ms より離れたフレームでは目標との
/// 差が 5 セント以下。
#[test]
fn a_boundary_between_notes_has_no_pitch_step() {
    let kind = Kind::Steady(220.0);
    let fixture = mono_fixture(kind);
    let middle = LEAD + VOWEL_LEN / 2;
    let phrase = two_note_phrase(kind, middle);
    let target = target_of(&fixture, &phrase);
    let output = render(&fixture, &phrase);
    let measured = measure_f0(&output[0]);
    let near = |frame: usize| (frame * HOP).abs_diff(middle) <= EDGE;
    let mut largest_step = 0.0_f64;
    for frame in (0..measured.len() - 1).filter(|&frame| near(frame) && near(frame + 1)) {
        let (a, b) = (
            measured[frame].expect("有声"),
            measured[frame + 1].expect("有声"),
        );
        largest_step = largest_step.max((b - a).abs());
    }
    let mut largest_error = 0.0_f64;
    for frame in judged_frames(LEAD, VOWEL_END) {
        if (frame * HOP).abs_diff(middle) > EDGE {
            let value = measured[frame].expect("有声");
            largest_error = largest_error.max((value - expected_pyin_cents(&target, frame)).abs());
        }
    }
    let mut report = Report::default();
    // 段差の基準は 200 セント未満。 「以下」で見るために、1 セント引く
    report.check(
        "[R17 境界の前後 50 ms の隣り合うフレームの差の最大]",
        largest_step,
        199.0,
        "セント",
    );
    report.check(
        "[R17 境界から離れたフレームの目標との差の最大]",
        largest_error,
        F0_LIMIT,
        "セント",
    );
    report.finish();
}

/// 描いたカーブの区間の始まりと終わり (母音の始まりの 0.25 秒後から 0.75 秒後。 どちらも `HOP` の倍数)。
const DRAWN_START: usize = LEAD + 12_000;
const DRAWN_END: usize = LEAD + 36_000;
/// 描いた区間の両端のつなぎの長さ (30 ms)。
const DRAWN_EDGE: usize = 1_440;

/// 描いた区間の点 (元音源時刻, 有効な中心音高からの相対値)。 `HOP` ごとに、+100 セントを中心にした
/// ±100 セント・周期 0.5 秒の正弦波を置く。 区間の中で音高が動くので、音高が動く音を測れることも確かめる。
fn drawn_points() -> Vec<(SourceFrame, Cents)> {
    (DRAWN_START..=DRAWN_END)
        .step_by(HOP)
        .map(|time| {
            let local = (time - DRAWN_START) as f64 / f64::from(RATE);
            (
                SourceFrame(time as u64),
                Cents(100.0 + 100.0 * (2.0 * PI * 2.0 * local).sin()),
            )
        })
        .collect()
}

/// 描いた区間の中の音高 (セント): 中心音高の有効値 `center` + 点の間を線形に補間した相対値。
fn drawn_pitch(center: f64, time: f64) -> f64 {
    let points = drawn_points();
    let index = points
        .partition_point(|(frame, _)| frame.0 as f64 <= time)
        .clamp(1, points.len() - 1);
    let ((from_time, from), (to_time, to)) = (points[index - 1], points[index]);
    let ratio = (time - from_time.0 as f64) / (to_time.0 - from_time.0) as f64;
    center + from.0 + (to.0 - from.0) * ratio
}

/// CD6 (f055): 描いたカーブを持つ音符を `PsolaRenderer` で直接レンダリングすると、描いた区間の中 (両端から 30 ms を除く)
/// で、変換後の F0 と描いた値の差の絶対値の中央値が 5 セント以下 (R1 と同じ測り方)。 目標の音高も、描いた値
/// (中心音高の有効値 + 相対値) に 1e-9 セント以内で等しい。
///
/// 描いた区間は元の音高 (一定、またはビブラート) と違う音高を持つ。 中心音高に手で直した値がある音符 (+100) でも、
/// 描いた値は有効な中心音高からの相対値になる。
#[test]
fn cd6_drawn_span_meets_the_f0_limit() {
    let mut report = Report::default();
    for (name, kind, shift) in [
        ("100 Hz", Kind::Steady(100.0), 0.0),
        ("220 Hz", Kind::Steady(220.0), 0.0),
        ("400 Hz", Kind::Steady(400.0), 0.0),
        ("ビブラート", Kind::Vibrato, 0.0),
        ("ビブラート 中心 +100", Kind::Vibrato, 100.0),
    ] {
        let fixture = mono_fixture(kind);
        let mut drawn = shifted(note(kind, 1, LEAD, VOWEL_END), shift);
        let span = CurveSpan::new(drawn_points()).expect("点が 2 つ以上で、時刻が狭義に増える");
        drawn.curve_override =
            Some(CurveOverride::new(vec![span], drawn.src).expect("区間が音符の中にある"));
        let center = kind.center() + shift;
        let phrase = phrase(vec![drawn]);
        let frames: Vec<usize> = (0..TOTAL / HOP)
            .filter(|i| (DRAWN_START + DRAWN_EDGE..=DRAWN_END - DRAWN_EDGE).contains(&(i * HOP)))
            .collect();
        assert_eq!(frames.len(), 89, "判定のフレームの数");
        // 目標の音高が、描いた値 (リテラルの式) になる
        let curve = target_pitch_curve_in(
            &phrase,
            &fixture.frames,
            range(LEAD - MARGIN, VOWEL_END + MARGIN),
        );
        for &frame in &frames {
            let expected = drawn_pitch(center, (frame * HOP) as f64);
            let actual = curve[frame].expect("有声").0;
            assert!(
                (actual - expected).abs() < 1e-9,
                "[{name}] フレーム {frame}: 目標 {actual} != 描いた値 {expected}"
            );
        }
        // 変換後の F0 が、その目標に従う。 期待値は、元の音高と描いた区間をつないだリテラルの式
        let pitch = |time: f64| {
            if (DRAWN_START as f64..=DRAWN_END as f64).contains(&time) {
                drawn_pitch(center, time)
            } else {
                kind.pitch(time) + shift
            }
        };
        let output = render(&fixture, &phrase);
        let f0 = f0_error_median(&output[0], &pitch, &frames);
        report.check(
            &format!("[CD6 {name}] F0 と描いた値の差の中央値"),
            f0,
            F0_LIMIT,
            "セント",
        );
    }
    report.finish();
}

/// 下げる量 (セント)。 上乗せが全量になる −300 の前後 (−299・−301) と、−1200 の手前 (−1199) を含む。
const DOWN_SHIFTS: [f64; 10] = [
    -100.0, -299.0, -300.0, -301.0, -600.0, -700.0, -1100.0, -1150.0, -1199.0, -1200.0,
];

/// `samples` の RMS。
fn rms_of(samples: &[f32]) -> f64 {
    (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

/// 出力の RMS を、元の声の同じ範囲の RMS と比べた dB。
fn volume_difference_db(output: &[f32], source: &[f32], range: std::ops::Range<usize>) -> f64 {
    20.0 * (rms_of(&output[range.clone()]) / rms_of(&source[range])).log10()
}

/// P1: 下げた声の F0 の誤差の中央値が 5 セント以下。 一定の音高 (150・220・300・400 Hz) とビブラートで、
/// 0 セントより下から −1200 セントちょうどまで (目標が 55 Hz 以上に収まる音高を選ぶ)。
#[test]
fn downshift_f0_error_median_is_within_5_cents() {
    let mut report = Report::default();
    for (name, kind) in [
        ("150 Hz", Kind::Steady(150.0)),
        ("220 Hz", Kind::Steady(220.0)),
        ("300 Hz", Kind::Steady(300.0)),
        ("400 Hz", Kind::Steady(400.0)),
        ("ビブラート", Kind::Vibrato),
    ] {
        let fixture = mono_fixture(kind);
        for shift in DOWN_SHIFTS {
            let (f0, _) = convert_and_measure(&fixture, shift, 0, false);
            report.check(
                &format!("[P1 {name} {shift:+}] F0 の誤差の中央値"),
                f0,
                F0_LIMIT,
                "セント",
            );
        }
    }
    report.finish();
}

/// `samples` の中の、`start..end` の範囲の目標の周期 (遅れ) の前後 2% の自己相関の最大と、もとの周期の前後 2% の
/// 自己相関の最大の差。
fn period_correlation_gap(
    samples: &[f32],
    start: usize,
    end: usize,
    target_period: f64,
    original_period: f64,
) -> (f64, f64) {
    let best = |period: f64| {
        let low = (period * 0.98).floor() as usize;
        let high = (period * 1.02).ceil() as usize;
        (low..=high)
            .map(|lag| {
                let (mut cross, mut left, mut right) = (0.0_f64, 0.0_f64, 0.0_f64);
                for n in start..end {
                    let (a, b) = (f64::from(samples[n]), f64::from(samples[n + lag]));
                    cross += a * b;
                    left += a * a;
                    right += b * b;
                }
                cross / (left * right).sqrt().max(1e-12)
            })
            .fold(f64::MIN, f64::max)
    };
    (best(target_period), best(original_period))
}

/// P2: F0 を測れないほど低い目標 (55 Hz 未満になる、100 Hz の −1100 セント以下など) でも、変換後の信号の自己相関が、
/// もとの周期より目標の周期で明らかに高い (差が 0.2 以上)。
#[test]
fn very_low_targets_correlate_with_the_target_period() {
    let mut report = Report::default();
    for (hz, shift) in [
        (80.0, -700.0),
        (80.0, -1200.0),
        (100.0, -1100.0),
        (100.0, -1150.0),
        (100.0, -1199.0),
        (100.0, -1200.0),
        (120.0, -1200.0),
        (150.0, -1200.0),
    ] {
        let fixture = mono_fixture(Kind::Steady(hz));
        let output = render(&fixture, &vowel_phrase(fixture.kind, shift));
        let target_hz = hz * (shift / 1200.0).exp2();
        let target_period = f64::from(RATE) / target_hz;
        let original_period = f64::from(RATE) / hz;
        // 目標の周期の 1.02 倍まで読めるように、範囲の終わりを手前に取る
        let (start, end) = (
            LEAD + EDGE,
            VOWEL_END - EDGE - (target_period * 1.02).ceil() as usize,
        );
        let (at_target, at_original) =
            period_correlation_gap(&output[0], start, end, target_period, original_period);
        println!(
            "[P2 {hz} Hz {shift:+}] 目標 {target_hz:.1} Hz: 目標の周期 {at_target:.3}, もとの周期 {at_original:.3}"
        );
        report.check(
            &format!("[P2 {hz} Hz {shift:+}] もとの周期の自己相関 − 目標の周期の自己相関 (基準は −0.2 以下)"),
            at_original - at_target,
            -0.2,
            "",
        );
    }
    report.finish();
}

/// P3: 下げた声の包絡の差の上乗せが、220 Hz 以下とビブラートで 1.5 dB 以内、それより上で 5.5 dB 以内。
/// 元の音高は 100〜400 Hz で、220 Hz の境の前後 (220・230 Hz) を含む。
#[test]
fn downshift_envelope_difference_is_within_limits() {
    let mut report = Report::default();
    for (name, kind) in [
        ("100 Hz", Kind::Steady(100.0)),
        ("150 Hz", Kind::Steady(150.0)),
        ("220 Hz", Kind::Steady(220.0)),
        ("230 Hz", Kind::Steady(230.0)),
        ("300 Hz", Kind::Steady(300.0)),
        ("400 Hz", Kind::Steady(400.0)),
        ("ビブラート", Kind::Vibrato),
    ] {
        let fixture = mono_fixture(kind);
        for shift in DOWN_SHIFTS {
            let phrase = vowel_phrase(kind, shift);
            let target = target_of(&fixture, &phrase);
            let output = render(&fixture, &phrase);
            let envelope = envelope_rms(&output[0], &target, LEAD, VOWEL_END);
            report.check_excess(
                &format!("[P3 {name} {shift:+}] 包絡"),
                envelope,
                ideal_envelope_rms_of(kind, shift),
                envelope_excess_limit(kind.center_hz()),
            );
        }
    }
    report.finish();
}

/// P4: 下げた声の音量 (RMS を、元の声の同じ範囲と比べた dB) が、小さくなる側も大きくなる側も 1.5 dB 以内。
/// 元の音高は 80〜720 Hz と、ビブラート (220 Hz)。
#[test]
fn downshift_volume_difference_is_within_1_5_db() {
    let mut report = Report::default();
    let mut kinds: Vec<(String, Kind)> =
        [80.0, 100.0, 150.0, 200.0, 220.0, 230.0, 300.0, 400.0, 720.0]
            .iter()
            .map(|&hz| (format!("{hz} Hz"), Kind::Steady(hz)))
            .collect();
    kinds.push(("ビブラート".to_string(), Kind::Vibrato));
    for (name, kind) in kinds {
        let fixture = mono_fixture(kind);
        for shift in DOWN_SHIFTS {
            let output = render(&fixture, &vowel_phrase(kind, shift));
            let difference = volume_difference_db(
                &output[0],
                &fixture.channels[0],
                LEAD + EDGE..VOWEL_END - EDGE,
            );
            report.check(
                &format!("[P4 {name} {shift:+}] 音量の差の大きさ"),
                difference.abs(),
                1.5,
                "dB",
            );
        }
    }
    report.finish();
}

/// 有声の区間の外へも声が続く、一定の `hz` の母音 (振幅の上げ下げなし) と、製品のピッチマークの置き方に従うマーク。
/// 戻り値は (フィクスチャ, 最初のマーク m0, 次のマーク m1)。
///
/// `estimate_pitch_marks` は、最初のマークを区間の始まり a から 1 周期 `[a, a + T)` の正の山に置き、次のマーク以降を
/// 予測の位置 (1 周期後) の前後 T/4 の中で選ぶ。 ここでは、声の位相を `phase` (周期に対する割合) だけずらして m0 の
/// a からの距離を変え、`m1 − m0` を `gap × T` (0.75〜1) に取る。 m1 より後ろは 1 周期おき。
/// 最初の切り出しの窓が届き始める位置は `r = 2 m0 − m1`。
fn product_fixture(hz: f64, phase: f64, gap: f64) -> (Fixture, usize, usize) {
    let kind = Kind::Steady(hz);
    let period = f64::from(RATE) / hz;
    let shift = (phase * period).round() as usize;
    let voice = formant_voice(RATE, TOTAL + shift, |_| cents_of(hz), |_| 1.0);
    let samples = voice.samples[shift..].to_vec();
    let rounded = period.round() as usize;
    let m0 = (LEAD..LEAD + rounded).fold(LEAD, |best, index| {
        if samples[index] > samples[best] {
            index
        } else {
            best
        }
    });
    let m1 = m0 + (gap * period).round() as usize;
    let mut marks = vec![m0, m1];
    let mut step = 1.0;
    while (m1 as f64 + step * period) < (TOTAL - 1) as f64 {
        marks.push(m1 + (step * period).round() as usize);
        step += 1.0;
    }
    (fixture(kind, vec![samples], &marks), m0, m1)
}

/// 有声の区間の始まり `edge` の 2 階差の比 (f159 の `## 検証項目`)。 端の前後 20 ms (`edge ± 960`) の出力の 2 階差の
/// 最大を、次の 2 つの大きいほうで割る。
/// - 端から 100〜200 ms 後ろの、作り直した声の 2 階差の最大
/// - 端の前後 20 ms の元の声の 2 階差の最大 × `gain` (倍率)
fn start_step_ratio(output: &[f32], source: &[f32], edge: usize, gain: f64) -> f64 {
    let around = edge - 960..edge + 960;
    let numerator = f64::from(largest_second_difference(&output[around.clone()]));
    let rebuilt = f64::from(largest_second_difference(
        &output[edge + 4_800..edge + 9_600],
    ));
    let original = f64::from(largest_second_difference(&source[around])) * gain;
    numerator / rebuilt.max(original)
}

/// P9 (c) (`PsolaRenderer` を通した出力): 下げた声の有声の区間の始まりで、2 階差の比が 1.2 以下 (`start_step_ratio`)。
/// 終わりは Task 3 (レンダラーが渡す信号を延ばす) の P16・P17 で確かめる。 20 ms の窓の RMS の比較は使わない
/// (低い声を大きく下げると、窓に 1 周期ほどしか入らず、段差がなくても値が大きく変わる)。
///
/// ピッチマークは製品の置き方 (`product_fixture`): 最初のマークは区間の始まりから 1 周期以内の山、次のマークとの間隔は
/// 周期の 0.75・0.875・1 倍。 元の音高は 220・100・55 Hz、移調量は下げる 5 通り。 声の位相 8 通りで、最初のマークまでの
/// 距離が、最初の間隔より短い場合と長い場合の両方になる。 合成音は 1 秒あるので、端から 100〜200 ms の範囲は区間の中に
/// 取れる。
#[test]
fn a_lowered_run_has_no_step_at_its_start() {
    const LIMIT: f64 = 1.2;
    let mut report = Report::default();
    let mut nearer = 0;
    let mut farther = 0;
    for hz in [220.0, 100.0, 55.0] {
        for phase_step in 0..8 {
            for gap in [0.75, 0.875, 1.0] {
                let (fixture, m0, m1) = product_fixture(hz, f64::from(phase_step) / 8.0, gap);
                if m0 - LEAD < m1 - m0 {
                    nearer += 1;
                } else {
                    farther += 1;
                }
                for shift in [-100.0, -300.0, -700.0, -1100.0, -1200.0] {
                    let output = render(&fixture, &vowel_phrase(fixture.kind, shift));
                    let ratio = start_step_ratio(
                        &output[0],
                        &fixture.channels[0],
                        LEAD,
                        lowering_gain(shift),
                    );
                    report.check(
                        &format!(
                            "[P9 (c) {hz} Hz 位相 {phase_step}/8 gap {gap} (m0 = a + {}) {shift:+}] 始まりの 2 階差の比",
                            m0 - LEAD
                        ),
                        ratio,
                        LIMIT,
                        "倍",
                    );
                }
            }
        }
    }
    assert!(
        nearer > 0 && farther > 0,
        "最初のマークまでの距離が最初の間隔より短い場合 ({nearer}) と長い場合 ({farther}) の両方がある"
    );
    report.finish();
}

/// 音源の `range` を `PsolaRenderer` で処理した出力 (`range` と同じ長さ。 チャンネルは 1 つ)。
fn render_samples(fixture: &Fixture, phrase: &Phrase, range: SourceRange) -> Vec<f32> {
    let rendered = PsolaRenderer.render(&PhraseRenderInput {
        source: &fixture.source,
        phrase,
        range,
        target: range,
        frames: &fixture.frames,
        pitch_marks: &fixture.marks,
    });
    assert_eq!(rendered.range, range);
    rendered.samples
}

/// P16 (a): 声の区間の終わり (`PsolaRenderer` を通す)。 出力が、「端のない声」に、終わりと同じ 5 ms のつなぎを掛けた音と、
/// 元の声の山の 0.001 倍以内の差で一致する。
///
/// 端のない声は、同じ入力 (音源もマークも同じ) の、有声の区間と音符を後ろへ 50 ms 延ばした (後ろも声と判定させた) レンダラーの
/// 出力。 つなぎを掛けた音は、元のサンプルとの線形のつなぎ (区間の終わりの 5 ms で、終わりで元のサンプル、5 ms 内側で 1) で
/// 作る。 入力は、区間の後ろが声でないと判定され、元の信号は同じ声のまま続くもの。 周期がサンプル数で割り切れる音高 (48000 Hz で
/// 200 Hz と 100 Hz) を使う (割り切れないと、最後の間隔の丸めで 1 サンプルずれる)。 移調量は −1200・−700・+700 セント。
/// 声の位相 8 通りで、最後のマークから区間の終わりまでの距離を変える。 区間の始まりのつなぎは入らない終わりの 100 ms
/// (`VOWEL_END − 4800..VOWEL_END`) を比べる。
#[test]
fn the_run_end_matches_the_endless_voice() {
    const LIMIT: f64 = 0.001;
    const EXTRA: usize = 2_400;
    const COMPARED: usize = 4_800;
    let run_len = VOWEL_END - LEAD;
    let ramp = run_len / 2;
    let ramp = ramp.min(FRAMES_5_MS);
    let mut report = Report::default();
    for hz in [200.0, 100.0] {
        for phase_step in 0..8 {
            let phase = f64::from(phase_step) / 8.0;
            let (finite, ..) = product_fixture(hz, phase, 1.0);
            let marks: Vec<usize> = finite
                .marks
                .marks()
                .iter()
                .map(|mark| mark.0 as usize)
                .collect();
            let endless = fixture_with_run(
                finite.kind,
                finite.channels.clone(),
                &marks,
                LEAD..VOWEL_END + EXTRA,
            );
            let peak = finite.channels[0][LEAD..VOWEL_END]
                .iter()
                .fold(0.0_f64, |largest, sample| {
                    largest.max(f64::from(sample.abs()))
                });
            for shift in [-1_200.0, -700.0, 700.0] {
                let output = render(&finite, &vowel_phrase(finite.kind, shift));
                let long_phrase = phrase(vec![shifted(
                    note(finite.kind, 1, LEAD, VOWEL_END + EXTRA),
                    shift,
                )]);
                let reference = render_samples(
                    &endless,
                    &long_phrase,
                    range(LEAD - MARGIN, VOWEL_END + EXTRA + MARGIN),
                );
                let mut largest = 0.0_f64;
                for frame in VOWEL_END - COMPARED..VOWEL_END {
                    let position = frame - LEAD;
                    let edge = position.min(run_len - 1 - position);
                    let weight = (edge as f64 / ramp as f64).min(1.0);
                    let source = f64::from(finite.channels[0][frame]);
                    let processed = f64::from(reference[frame - (LEAD - MARGIN)]);
                    let expected = source + (processed - source) * weight;
                    largest = largest.max((f64::from(output[0][frame]) - expected).abs());
                }
                report.check(
                    &format!("[P16 (a) {hz} Hz 位相 {phase_step}/8 {shift:+}] 端のない声との差 (山に対する倍率)"),
                    largest / peak,
                    LIMIT,
                    "倍",
                );
            }
        }
    }
    report.finish();
}

/// P16 (b): 音源がちょうど声の区間の終わりで終わる入力 (有声と判定する範囲も、音源の終わりまで) で、`PsolaRenderer` が panic せず、
/// 範囲と同じ長さの有限の値を返す。 音源の終わりより先は 0 として扱う。
#[test]
fn a_source_that_ends_at_the_run_end_renders_finite_values() {
    for hz in [200.0, 100.0, 55.0, 220.0] {
        for phase_step in 0..4 {
            let (full, ..) = product_fixture(hz, f64::from(phase_step) / 4.0, 1.0);
            let marks: Vec<usize> = full
                .marks
                .marks()
                .iter()
                .map(|mark| mark.0 as usize)
                .filter(|&mark| mark < VOWEL_END)
                .collect();
            let cut = fixture_with_run(
                full.kind,
                vec![full.channels[0][..VOWEL_END].to_vec()],
                &marks,
                LEAD..VOWEL_END,
            );
            for shift in [-1_200.0, -700.0, 0.0, 700.0] {
                let target = range(LEAD - MARGIN, VOWEL_END);
                let samples = render_samples(&cut, &vowel_phrase(cut.kind, shift), target);
                assert_eq!(
                    samples.len(),
                    VOWEL_END - (LEAD - MARGIN),
                    "{hz} Hz {shift:+}"
                );
                assert!(
                    samples.iter().all(|sample| sample.is_finite()),
                    "{hz} Hz 位相 {phase_step}/4 {shift:+}: 出力は有限の値"
                );
            }
        }
    }
}

/// 前後の RMS を比べる窓の長さ: 220 Hz の周期 (218.18 サンプル) の 4 倍 (873 サンプル、約 18 ms)。 20 ms (960 サンプル) では周期の
/// 4.4 倍で、窓に入る周期の端数だけで RMS が 0.8 dB 動く (声のパルスが窓の端にかかるため。 段差がなくても基準 0.5 dB を超える)。
const CROSSING_WINDOW: usize = 873;

/// 比 1 をまたぐ位置 `at` の、前後 `CROSSING_WINDOW` の RMS の差 (dB。 後ろ − 前) と、2 階差の最大の比 (f159 の P7)。
/// 2 階差の比は、前後 20 ms の出力の 2 階差の最大を、そのさらに外側 100 ms (`at − 4800..at − 960` と `at + 960..at + 4800`) の
/// 通常部の 2 階差の最大で割ったもの。
fn crossing_measure(output: &[f32], at: usize) -> (f64, f64) {
    let step = 20.0
        * (rms_of(&output[at..at + CROSSING_WINDOW]) / rms_of(&output[at - CROSSING_WINDOW..at]))
            .log10();
    let around = f64::from(largest_second_difference(&output[at - 960..at + 960]));
    let normal = f64::from(largest_second_difference(&output[at - 4_800..at - 960])).max(
        f64::from(largest_second_difference(&output[at + 960..at + 4_800])),
    );
    (step, around / normal)
}

/// 描いたカーブが 0 をまたぐ点 (`DRAWN_START` から 0.125 秒ごと。 4 Hz・±100 セントの正弦波を、`HOP` ごとの点で置く)。
fn crossing_points() -> Vec<(SourceFrame, Cents)> {
    (DRAWN_START..=DRAWN_END)
        .step_by(HOP)
        .map(|time| {
            let local = (time - DRAWN_START) as f64 / f64::from(RATE);
            (
                SourceFrame(time as u64),
                Cents(100.0 * (2.0 * PI * 4.0 * local).sin()),
            )
        })
        .collect()
}

/// P7: 移調量が 0 をまたいで連続に変わる所で、音量の段差と波形の突出が出ない。 前後の RMS の差 (周期の 4 倍の窓) が 0.5 dB 以下で、
/// 2 階差の最大が通常部の 1.1 倍以下 (`crossing_measure`)。 倍率は、比が 1 の前後で連続でなければならない (比が 1 未満で
/// 上乗せが全量になる倍率だと、0 をまたぐ所で約 1 dB の段差ができる)。 次の 3 つで確かめる。
/// - 揺れの倍率: ビブラート (220 Hz を中心に ±50 セント、5.5 Hz) を、倍率 0 (揺れを消す) と 0.5 倍にする。 移調量がビブラートの
///   ゼロ点ごと (半周期おき) に 0 をまたぐ。 倍率が 1 を超えると、出力の音高が ±75 セント以上揺れ、窓に入る周期の端数だけで RMS が
///   0.9 dB まで動く (倍率を掛けない上げる側でも同じ) ので、この判定には使わない
/// - 描いたカーブ: 220 Hz の一定の音高に、4 Hz・±100 セントの正弦波を描く。 0.125 秒ごとに 0 をまたぐ
/// - 音符の境目のつなぎ: 前半 −30 セント・後半 +30 セントの 2 つの音符。 境目で 0 をまたぐ。 (上げる側の音量の低下は
///   この feature の範囲外なので、0 に近い小さな移調量で見る)
#[test]
fn no_step_where_the_shift_crosses_zero() {
    const STEP_LIMIT_DB: f64 = 0.5;
    const BEND_LIMIT: f64 = 1.1;
    let mut report = Report::default();
    let mut conditions: Vec<(String, Fixture, Phrase, Vec<usize>)> = Vec::new();
    // 揺れの倍率: ビブラートのゼロ点 (母音の始まりから 48000 × k / 11 サンプル。 k = 2..=9。 両端から離れた所)
    for scale in [0.0, 0.5] {
        let fixture = mono_fixture(Kind::Vibrato);
        let phrase = phrase(vec![scaled(
            note(fixture.kind, 1, LEAD, VOWEL_END),
            scale,
            1.0,
        )]);
        let crossings = (2..=9)
            .map(|k| LEAD + (VOWEL_LEN as f64 * f64::from(k) / 11.0).round() as usize)
            .collect();
        conditions.push((format!("揺れの倍率 {scale}"), fixture, phrase, crossings));
    }
    // 描いたカーブ
    {
        let fixture = mono_fixture(Kind::Steady(220.0));
        let mut drawn = note(fixture.kind, 1, LEAD, VOWEL_END);
        let span = CurveSpan::new(crossing_points()).expect("点が 2 つ以上で、時刻が狭義に増える");
        drawn.curve_override =
            Some(CurveOverride::new(vec![span], drawn.src).expect("区間が音符の中にある"));
        let crossings = (1..=3).map(|k| DRAWN_START + 6_000 * k).collect();
        conditions.push((
            "描いたカーブ".to_string(),
            fixture,
            phrase(vec![drawn]),
            crossings,
        ));
    }
    // 音符の境目のつなぎ
    for (before, after) in [(-30.0, 30.0), (-50.0, 50.0)] {
        let fixture = mono_fixture(Kind::Steady(220.0));
        let middle = LEAD + VOWEL_LEN / 2;
        let phrase = phrase(vec![
            shifted(note(fixture.kind, 1, LEAD, middle), before),
            shifted(note(fixture.kind, 2, middle, VOWEL_END), after),
        ]);
        conditions.push((
            format!("境目 {before:+} と {after:+}"),
            fixture,
            phrase,
            vec![middle],
        ));
    }
    for (name, fixture, phrase, crossings) in &conditions {
        let output = render(fixture, phrase);
        for &at in crossings {
            let (step, bend) = crossing_measure(&output[0], at);
            println!("P7 {name} [{at}] RMS の差 {step:+.3} dB, 2 階差の比 {bend:.3}");
            report.check(
                &format!("[P7 {name} {at}] 前後の RMS の差の大きさ"),
                step.abs(),
                STEP_LIMIT_DB,
                "dB",
            );
            report.check(
                &format!("[P7 {name} {at}] 前後 20 ms の 2 階差の最大 / 通常部"),
                bend,
                BEND_LIMIT,
                "倍",
            );
        }
    }
    report.finish();
}

/// P9 (b) (`PsolaRenderer` を通した出力): 左右で大きさの違うステレオ (右 = 左の 0.3 倍) の下げた声と上げた声で、左右の比が
/// 保たれる (左右に同じ割る数と倍率を使う)。 音源の外の無声の部分も、左右の比が保たれる。
#[test]
fn stereo_channels_keep_their_ratio_when_lowered() {
    let mono = mono_fixture(Kind::Steady(220.0));
    let left = mono.channels[0].clone();
    let right: Vec<f32> = left.iter().map(|x| 0.3 * x).collect();
    let marks: Vec<usize> = mono.marks.marks().iter().map(|m| m.0 as usize).collect();
    let fixture = fixture(mono.kind, vec![left, right], &marks);
    for shift in [-1_200.0, -700.0, -100.0, 200.0] {
        let output = render(&fixture, &vowel_phrase(fixture.kind, shift));
        let changed = output[0]
            .iter()
            .zip(&fixture.channels[0])
            .filter(|(out, source)| (*out - *source).abs() > 0.01)
            .count();
        assert!(changed > 10_000, "{shift:+}: 声が変わっている ({changed})");
        for (index, (l, r)) in output[0].iter().zip(&output[1]).enumerate() {
            assert!((0.3 * l - r).abs() <= 1e-6, "{shift:+} [{index}]: {l} {r}");
        }
    }
}
