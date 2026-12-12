//! f028 の表現の分解・タグ・信頼度 (N4、N7〜N10、N15): 中心音高・ドリフト・モジュレーションへの分解と、
//! ビブラート・しゃくり・フォールのタグの境界。 閾値の境界は決まった F0 を返す推定器 (`ScriptedEstimator`) で
//! 確かめ、pYIN の誤差を入れない。 pYIN を通すのは N4 と N15 の (a) だけ。

mod common;

use std::f64::consts::PI;
use std::ops::Range;

use common::{
    ScriptedEstimator, assert_output_invariants, matches_truth, sequence_a, sequence_b, sequence_c,
    sequence_d, sequence_e,
};
use vox_analysis::{
    AnalysisProgress, AnalyzedNote, F0Estimator, F0Frame, Pyin, VocalAnalysisOutput, analyze_vocal,
    modulation,
};
use vox_model::{Cents, ExpressionTag};
use vox_testkit::{SynthNote, note_sequence};

const SAMPLE_RATE: u32 = 48000;
/// 48000 Hz のホップ (`sample_rate / 200`)。 1 フレームは 5 ms。
const HOP: usize = 240;
/// ホップの秒数。
const HOP_SECONDS: f64 = 0.005;
/// 音符の前後に置く無声のフレームの数。
const LEAD: usize = 10;

struct SilentProgress;

impl AnalysisProgress for SilentProgress {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

fn analyze(pcm: &[f32], estimator: &dyn F0Estimator) -> VocalAnalysisOutput {
    let result = analyze_vocal(pcm, SAMPLE_RATE, estimator, &SilentProgress);
    assert!(result.is_some(), "キャンセルされない解析は結果を返す");
    result.expect("キャンセルされない解析は結果を返す")
}

/// F0 の列 `f0` (フレームごとのセント) を、前後を無声にした 1 つの音符として返す推定器。
/// 有声確率は `probability(i)` (i は音符の中のフレームの番号)。
fn note_estimator(f0: &[f64], probability: impl Fn(usize) -> f64) -> ScriptedEstimator {
    let unvoiced = F0Frame {
        f0: None,
        voiced_probability: 0.0,
    };
    let mut frames = vec![unvoiced; LEAD];
    frames.extend(f0.iter().enumerate().map(|(i, cents)| F0Frame {
        f0: Some(Cents(*cents)),
        voiced_probability: probability(i),
    }));
    frames.extend(vec![unvoiced; LEAD]);
    ScriptedEstimator {
        hop: HOP as u64,
        frames,
    }
}

/// F0 の列を、有声確率 0.9 の 1 つの音符として解析する。 `ScriptedEstimator` は PCM を使わないので、PCM は 0。
fn analyze_note(f0: &[f64]) -> (VocalAnalysisOutput, usize) {
    let estimator = note_estimator(f0, |_| 0.9);
    let pcm = vec![0.0_f32; estimator.frames.len() * HOP];
    let output = analyze(&pcm, &estimator);
    assert_output_invariants(&output, pcm.len());
    (output, pcm.len())
}

/// 音符が 1 つだけのとき、その音符。
fn only_note(output: &VocalAnalysisOutput) -> &AnalyzedNote {
    assert_eq!(output.notes.len(), 1, "音符は 1 つ: {:?}", output.notes);
    &output.notes[0]
}

/// 音符のフレームの番号の範囲。
fn frame_range(note: &AnalyzedNote) -> Range<usize> {
    note.src.start.0 as usize / HOP..(note.src.end.0 as usize).div_ceil(HOP)
}

fn has(note: &AnalyzedNote, tag: ExpressionTag) -> bool {
    note.tags.contains(&tag)
}

/// 音符の長さ `len` フレームで、フレーム `k` の F0 が `f(k)` の列。
fn frames_of(len: usize, f: impl Fn(usize) -> f64) -> Vec<f64> {
    (0..len).map(f).collect()
}

/// 中心 6900 の正弦 (振れ幅 `swing` は山と谷の差)。 音符の最初のフレームの位相は `phase` (周期の何倍か)。
fn sine_cents_with_phase(k: usize, hz: f64, swing: f64, phase: f64) -> f64 {
    6900.0 + swing / 2.0 * (2.0 * PI * (hz * k as f64 * HOP_SECONDS + phase)).sin()
}

/// 位相 0 (音符の最初のフレームが中心線) の正弦。
fn sine_cents(k: usize, hz: f64, swing: f64) -> f64 {
    sine_cents_with_phase(k, hz, swing, 0.0)
}

#[test]
fn n7_vibrato_goes_to_modulation_and_slow_sway_to_drift() {
    // 1.2 s = 240 フレーム。 5.5 Hz は 6.6 周期で、中心音高 (中央値) は端数の 0.6 周期の分だけ偏る (ドリフトがその偏りを
    // 追う)。 位相 0 では偏りが 5.08 セントになり限界の 5.0 を超えるので、端数の 0.6 周期が正負で釣り合う位相 0.2
    // (山の手前から始まり、谷の手前で終わる) にする。
    let vibrato = frames_of(240, |k| sine_cents_with_phase(k, 5.5, 100.0, 0.2));
    let sway = frames_of(240, |k| sine_cents(k, 1.0, 100.0));
    for (name, f0) in [("5.5 Hz", &vibrato), ("1 Hz", &sway)] {
        let (output, _) = analyze_note(f0);
        let note = only_note(&output);
        let range = frame_range(note);
        assert_eq!(range.len(), 240, "{name}: 音符のフレーム");
        for frame in range.clone() {
            let drift = output.frames.drift()[frame]
                .expect("音符のフレームはドリフトを持つ")
                .0;
            let modulation = modulation(&output.frames, note, frame)
                .expect("音符のフレームはモジュレーションを持つ")
                .0;
            let f0 = output.frames.f0()[frame].expect("有声のフレーム").0;
            assert!(
                (note.center.0 + drift + modulation - f0).abs() <= 1e-9,
                "{name}: フレーム {frame}: 中心音高 + ドリフト + モジュレーションが F0 と違う"
            );
        }
        // 端から 0.2 s (40 フレーム) を除く。
        for frame in range.start + 40..range.end - 40 {
            let drift = output.frames.drift()[frame].expect("ドリフトがある").0;
            let f0 = output.frames.f0()[frame].expect("有声のフレーム").0;
            if name == "5.5 Hz" {
                // 端の傾きを延ばした直線で埋めるので、端から 0.2 s のフレームでも小さい (測った値は 0.96)。
                // 奇の折り返し 60 フレームのときは 5.64 で、限界を 6.5 にしていた。
                assert!(
                    drift.abs() < 2.0,
                    "{name}: フレーム {frame}: |ドリフト| {drift}"
                );
                // 中心音高 + ドリフトは、揺れの中心の 6900 から 1.5 セント未満 (測った値は 0.61)。
                assert!(
                    (note.center.0 + drift - 6900.0).abs() < 1.5,
                    "{name}: フレーム {frame}: 中心音高 {} + ドリフト {drift}",
                    note.center.0
                );
            } else {
                let sway = f0 - note.center.0;
                assert!(
                    (drift - sway).abs() <= 5.0,
                    "{name}: フレーム {frame}: ドリフト {drift}、F0 - 中心音高 {sway}"
                );
            }
        }
    }
}

#[test]
fn n8_vibrato_tag_boundaries() {
    // 1.0 s = 200 フレームの音符。
    let tagged = |f0: &[f64]| {
        let (output, _) = analyze_note(f0);
        has(only_note(&output), ExpressionTag::Vibrato)
    };
    let sine = |hz: f64, swing: f64| frames_of(200, |k| sine_cents(k, hz, swing));
    // 振れ幅 (5.5 Hz): 32 → 付く、28 → 付かない。
    assert!(tagged(&sine(5.5, 32.0)), "5.5 Hz・振れ幅 32");
    assert!(!tagged(&sine(5.5, 28.0)), "5.5 Hz・振れ幅 28");
    // 周期 (振れ幅 100): 4.0 Hz・8.0 Hz → 付く、3.5 Hz・9.0 Hz → 付かない。
    assert!(tagged(&sine(4.0, 100.0)), "4.0 Hz");
    assert!(tagged(&sine(8.0, 100.0)), "8.0 Hz");
    assert!(!tagged(&sine(3.5, 100.0)), "3.5 Hz");
    assert!(!tagged(&sine(9.0, 100.0)), "9.0 Hz");
    // 一定の音高。
    assert!(!tagged(&frames_of(200, |_| 6900.0)), "一定の音高");
    // 一定の音高の中に、5.5 Hz・振れ幅 100 の揺れを中心線から n 周期だけ入れる (フレーム 50 から)。
    let burst = |cycles: f64| {
        frames_of(300, |k| {
            let t = (k as f64 - 50.0) * HOP_SECONDS;
            if (0.0..=cycles / 5.5).contains(&t) {
                6900.0 + 50.0 * (2.0 * PI * 5.5 * t).sin()
            } else {
                6900.0
            }
        })
    };
    assert!(tagged(&burst(3.0)), "3 周期");
    assert!(!tagged(&burst(2.0)), "2 周期");
}

/// 中心 7000 で 1.0 s (200 フレーム) の音符。 `head(k)` は先頭のフレームを、`tail(j)` は最後から数えて j 番目
/// (最後のフレームが 0) のフレームを上書きする (`None` なら 7000)。
fn scoop_fall_note(
    head: impl Fn(usize) -> Option<f64>,
    tail: impl Fn(usize) -> Option<f64>,
) -> Vec<f64> {
    let len = 200;
    frames_of(len, |k| {
        head(k).or_else(|| tail(len - 1 - k)).unwrap_or(7000.0)
    })
}

/// F0 の列を解析し、音符の数が `note_count` で、最初の音符の中心音高が 7000 であることを確かめて、
/// (しゃくり、フォール) のタグがどれかの音符に付いたかを返す。
fn tags_of(f0: &[f64], note_count: usize) -> (bool, bool) {
    let (output, _) = analyze_note(f0);
    assert_eq!(
        output.notes.len(),
        note_count,
        "音符の数: {:?}",
        output.notes
    );
    assert_eq!(
        output.notes[0].center.0, 7000.0,
        "中心音高は安定した部分の 7000"
    );
    let any = |tag| output.notes.iter().any(|note| has(note, tag));
    (any(ExpressionTag::Scoop), any(ExpressionTag::Fall))
}

#[test]
fn n9_scoop_and_fall_tag_boundaries() {
    let no_tail = |_: usize| None;
    let no_head = |_: usize| None;
    // しゃくり: 最初のフレームが 6950 で、100 ms (20 フレーム) で 7000 へ直線。
    let scoop = |first: f64| {
        scoop_fall_note(
            move |k| (k < 20).then(|| first + (7000.0 - first) * k as f64 / 20.0),
            no_tail,
        )
    };
    assert_eq!(tags_of(&scoop(6950.0), 1), (true, false), "最初が 6950");
    assert_eq!(tags_of(&scoop(6951.0), 1), (false, false), "最初が 6951");
    // 6900 から直線で上がり、フレーム 50 (250 ms) で 6980 に達し、その後 7000。
    let reach_at = |frame: usize, reach: f64| {
        scoop_fall_note(
            move |k| (k <= frame).then(|| 6900.0 + (reach - 6900.0) * k as f64 / frame as f64),
            no_tail,
        )
    };
    assert_eq!(
        tags_of(&reach_at(50, 6980.0), 1),
        (true, false),
        "250 ms で 6980"
    );
    assert_eq!(
        tags_of(&reach_at(51, 6980.0), 1),
        (false, false),
        "255 ms で 6980"
    );
    // 6900 から 6979 までしか上がらず (フレーム 51 で 6979)、フレーム 52 (260 ms) で 7000 に跳ぶ。
    assert_eq!(
        tags_of(&reach_at(51, 6979.0), 1),
        (false, false),
        "260 ms で 7000 に跳ぶ"
    );

    // フォール: 最後の 200 ms (40 フレーム) で 7000 から終わりの値へ直線。
    let fall = |last: f64| {
        scoop_fall_note(no_head, move |j| {
            (j <= 40).then(|| last + (7000.0 - last) * j as f64 / 40.0)
        })
    };
    assert_eq!(tags_of(&fall(6900.0), 1), (false, true), "終わりが 6900");
    // 終わりが 6901 (中心音高 − 99) の尾も、音符分割のフォールの結合 (音符の最後が中央値 − 50 以下) で 1 つの音符に
    // 含まれ、タグの閾値 (中心音高 − 100 以下) を満たさないのでフォールは付かない。
    assert_eq!(tags_of(&fall(6901.0), 1), (false, false), "終わりが 6901");
    // 7000 を最後に取るのが、最後のフレームの n フレーム前。 その次のフレームは 6979、そこから終わりの 6900 へ直線。
    let last_high = |frames_before_end: usize| {
        scoop_fall_note(no_head, move |j| {
            (j <= frames_before_end).then(|| {
                if j == frames_before_end {
                    7000.0
                } else {
                    6900.0 + 79.0 * j as f64 / (frames_before_end - 1) as f64
                }
            })
        })
    };
    assert_eq!(
        tags_of(&last_high(60), 1),
        (false, true),
        "7000 を最後に取るのが 300 ms 前"
    );
    assert_eq!(
        tags_of(&last_high(61), 1),
        (false, false),
        "7000 を最後に取るのが 305 ms 前"
    );
}

#[test]
fn drift_at_the_note_end_follows_a_fall_instead_of_leaking_into_modulation() {
    // 7000 を保ち、最後の 200 ms (40 フレーム) で 100 セント下がって終わる 1.0 s の音符。 最後のフレームで
    // ドリフトが「F0 − 中心音高」を 10 セント以内で追う (折り返しが短いと、ドリフトが追えず -56 セント付近になり、
    // 差がモジュレーションに漏れる)。
    let f0 = frames_of(200, |k| 7000.0 - 100.0 * (k as f64 - 160.0).max(0.0) / 39.0);
    let (output, _) = analyze_note(&f0);
    let note = only_note(&output);
    assert_eq!(note.center.0, 7000.0);
    let last = frame_range(note).end - 1;
    let drift = output.frames.drift()[last]
        .expect("音符のフレームはドリフトを持つ")
        .0;
    let swing = output.frames.f0()[last].expect("有声のフレーム").0 - note.center.0;
    assert!(
        (drift - swing).abs() <= 10.0,
        "最後のフレーム: ドリフト {drift}、F0 - 中心音高 {swing}"
    );
}

#[test]
fn n10_confidence_is_the_mean_voiced_probability() {
    // 有声確率を 0.5、0.7、0.9 と繰り返す (100 フレーム)。
    let f0 = vec![6900.0; 100];
    let estimator = note_estimator(&f0, |i| [0.5, 0.7, 0.9][i % 3]);
    let pcm = vec![0.0_f32; estimator.frames.len() * HOP];
    let output = analyze(&pcm, &estimator);
    assert_output_invariants(&output, pcm.len());
    let note = only_note(&output);
    let stored = output.frames.voiced_probability();
    let range = frame_range(note);
    assert_eq!(range, LEAD..LEAD + 100);
    let mut sum = 0.0_f64;
    for frame in range {
        sum += f64::from(stored[frame]);
    }
    assert_eq!(note.confidence, sum / 100.0, "保存した f32 の平均");
    // 0.5 が 34 個、0.7 と 0.9 が 33 個ずつ: (17 + 23.1 + 29.7) / 100 = 0.698。
    assert!(
        (note.confidence - 0.698).abs() < 1e-6,
        "{}",
        note.confidence
    );
    assert!((0.0..=1.0).contains(&note.confidence));
}

fn sequence_a_with_silence() -> Vec<f32> {
    let note = |start: f64, end: f64, cents: f64| SynthNote { start, end, cents };
    let body = note_sequence(
        SAMPLE_RATE,
        1.80,
        &[
            note(0.10, 0.50, 6900.0),
            note(0.60, 1.00, 7200.0),
            note(1.10, 1.60, 6700.0),
        ],
    );
    let silence = vec![0.0_f32; (0.3 * f64::from(SAMPLE_RATE)) as usize];
    let mut pcm = silence.clone();
    pcm.extend(body);
    pcm.extend(silence);
    pcm
}

fn assert_values_in_range(name: &str, output: &VocalAnalysisOutput, pcm_len: usize) {
    assert_output_invariants(output, pcm_len);
    assert!(!output.notes.is_empty(), "{name}: 音符が 1 つ以上ある");
    for note in &output.notes {
        assert!(note.center.0.is_finite(), "{name}: 中心音高が有限");
        assert!((0.0..=1.0).contains(&note.confidence), "{name}: 信頼度");
        for frame in frame_range(note) {
            let drift = output.frames.drift()[frame].expect("音符のフレームはドリフトを持つ");
            assert!(
                drift.0.is_finite(),
                "{name}: フレーム {frame} のドリフトが有限"
            );
        }
    }
}

#[test]
fn n15_values_stay_in_range() {
    // 頭と末尾 0.3 s がデジタル無音の (a) (pYIN)。
    let pcm = sequence_a_with_silence();
    let output = analyze(&pcm, &Pyin::new());
    assert_values_in_range("(a) の頭と末尾が無音", &output, pcm.len());
    assert_eq!(output.notes.len(), 3, "(a) の音符は 3 つ");

    // MIN_NOTE_FRAMES ちょうど (ceil(0.030 × 48000 / 240) = 6) の有声の短い音符。
    let (output, pcm_len) = analyze_note(&[6900.0; 6]);
    assert_values_in_range("MIN_NOTE_FRAMES", &output, pcm_len);
    assert_eq!(frame_range(only_note(&output)), LEAD..LEAD + 6);

    // しゃくりとフォールだけの 0.1 s (20 フレーム) の音符: 6900 から 7000 へ 10 フレームで上がり、6900 へ下がる。
    let f0 = frames_of(20, |k| {
        let step = if k < 10 { k } else { 19 - k };
        6900.0 + 100.0 * step as f64 / 9.0
    });
    let (output, pcm_len) = analyze_note(&f0);
    assert_values_in_range("しゃくりとフォールだけ", &output, pcm_len);
}

#[test]
fn n4_vibrato_and_scoop_notes_meet_targets() {
    let pcm = sequence_e().0;
    let output = analyze(&pcm, &Pyin::new());
    assert_output_invariants(&output, pcm.len());
    let truth = vec![(0.10, 0.90, 6900.0), (1.00, 1.60, 7100.0)];
    let result = matches_truth(&output, &truth, SAMPLE_RATE);
    assert!(result.is_ok(), "(e): {result:?}");
    assert_eq!(output.notes.len(), 2);
    assert!(
        has(&output.notes[0], ExpressionTag::Vibrato),
        "1 つ目: ビブラート"
    );
    assert!(
        has(&output.notes[1], ExpressionTag::Scoop),
        "2 つ目: しゃくり"
    );
    println!(
        "(e) center errors: {:+.2} cent、{:+.2} cent。 tags: {:?}、{:?}",
        output.notes[0].center.0 - 6900.0,
        output.notes[1].center.0 - 7100.0,
        output.notes[0].tags,
        output.notes[1].tags
    );
}

/// 音符のすべてのフレームで、中心音高 + ドリフト + モジュレーションが F0 と 1e-9 以内で一致する。
fn assert_f0_is_recomposed(name: &str, output: &VocalAnalysisOutput) {
    for note in &output.notes {
        for frame in frame_range(note) {
            let drift = output.frames.drift()[frame]
                .expect("音符のフレームはドリフトを持つ")
                .0;
            let modulation = modulation(&output.frames, note, frame)
                .expect("音符のフレームはモジュレーションを持つ")
                .0;
            let f0 = output.frames.f0()[frame].expect("有声のフレーム").0;
            assert!(
                (note.center.0 + drift + modulation - f0).abs() <= 1e-9,
                "{name}: フレーム {frame}: 中心音高 + ドリフト + モジュレーションが F0 と違う"
            );
        }
    }
}

/// 中心 7000 の 5.5 Hz・振れ幅 `2 amp` (山と谷の差) の揺れ。 最初のフレームの位相は `phase` (周期の何倍か)。
fn vibrato_frames(len: usize, amp: f64, phase: f64) -> Vec<f64> {
    frames_of(len, |k| {
        7000.0 + amp * (2.0 * PI * (5.5 * k as f64 * HOP_SECONDS + phase)).sin()
    })
}

/// `vibrato_frames` に、しゃくり (最初の 40 フレームで 7000 − 150 から直線で上がる) と、フォール
/// (最後の 51 フレームで 0 から −200 へ直線で下がる) を足した列。
fn scoop_vibrato_fall_frames(len: usize, amp: f64, phase: f64) -> Vec<f64> {
    let fall_start = len - 51;
    let vibrato = vibrato_frames(len, amp, phase);
    frames_of(len, |k| {
        let scoop = if k < 40 {
            -150.0 * (1.0 - k as f64 / 40.0)
        } else {
            0.0
        };
        let fall = if k >= fall_start {
            -200.0 * (k - fall_start) as f64 / 50.0
        } else {
            0.0
        };
        vibrato[k] + scoop + fall
    })
}

#[test]
fn d4_every_frame_keeps_center_plus_drift_plus_modulation_equal_to_f0() {
    // f028 の列 (a)〜(e) を pYIN で解析した結果。
    let sequences = [
        ("(a) 頭と末尾が無音", sequence_a_with_silence()),
        ("(a)", sequence_a().0),
        ("(b)", sequence_b().0),
        ("(c) 再アタックあり", sequence_c(true).0),
        ("(c) 再アタックなし", sequence_c(false).0),
        ("(d)", sequence_d().0),
        ("(e)", sequence_e().0),
    ];
    for (name, pcm) in sequences {
        let output = analyze(&pcm, &Pyin::new());
        assert_output_invariants(&output, pcm.len());
        assert!(!output.notes.is_empty(), "{name}: 音符が 1 つ以上ある");
        assert_f0_is_recomposed(name, &output);
    }
    // 区間ごとのドリフトの検証項目 (D1・D3・D5・D6・D10) の音符。
    let mut notes: Vec<(String, Vec<f64>)> = vec![
        (
            "d1 ビブラートあり".into(),
            scoop_vibrato_fall_frames(240, 50.0, 0.0),
        ),
        (
            "d1 ビブラートなし".into(),
            scoop_vibrato_fall_frames(240, 0.0, 0.0),
        ),
        ("d6 山と山".into(), vibrato_frames(183, 50.0, 0.25)),
        ("d6 山で始まる".into(), vibrato_frames(201, 50.0, 0.25)),
        ("d6 先頭の浅い谷".into(), vibrato_frames(201, 15.0, 0.75)),
        ("d6 末尾の浅い谷".into(), vibrato_frames(201, 45.0, 0.25)),
        ("d10 先頭の深い谷".into(), vibrato_frames(201, 50.0, 0.75)),
        ("d10 末尾の深い谷".into(), vibrato_frames(201, 60.0, 0.25)),
        ("d10 先頭 A = 20".into(), vibrato_frames(201, 20.0, 0.75)),
        ("d10 先頭 A = 25".into(), vibrato_frames(201, 25.0, 0.75)),
        ("d10 末尾 A = 50".into(), vibrato_frames(201, 50.0, 0.25)),
        ("d10 末尾 A = 55".into(), vibrato_frames(201, 55.0, 0.25)),
    ];
    for i in 0..48 {
        notes.push((
            format!("d3・d5 位相 {i}/48"),
            scoop_vibrato_fall_frames(240, 50.0, f64::from(i) / 48.0),
        ));
    }
    for (name, f0) in notes {
        let (output, _) = analyze_note(&f0);
        assert!(!output.notes.is_empty(), "{name}: 音符が 1 つ以上ある");
        assert_f0_is_recomposed(&name, &output);
    }
}

#[test]
fn d4_the_center_is_the_median_of_the_stable_part() {
    // しゃくり・フォール付きで、ビブラートなし: 安定した部分 (フレーム 35〜201) の 167 個の中央値は 7000
    // (7000 より低いのは、しゃくりの 5 個とフォールの 12 個だけで、残りの 150 個は 7000 ちょうど)。
    let (output, _) = analyze_note(&scoop_vibrato_fall_frames(240, 0.0, 0.0));
    let note = only_note(&output);
    assert_eq!(frame_range(note), LEAD..LEAD + 240);
    assert_eq!(note.center.0, 7000.0);
    // ビブラートあり (位相 0): 安定した部分 (フレーム 34〜202) の 169 個の中央値は、信号から手で求めた値。
    let (output, _) = analyze_note(&scoop_vibrato_fall_frames(240, 50.0, 0.0));
    let note = only_note(&output);
    assert_eq!(frame_range(note), LEAD..LEAD + 240);
    assert!(
        (note.center.0 - 7002.355322535482).abs() < 1e-6,
        "{}",
        note.center.0
    );
}
