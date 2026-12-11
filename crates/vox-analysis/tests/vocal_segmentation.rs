//! f028 の音符分割 (N1〜N4、N6、N11 (1)、N14): 合成の音符の列を `Pyin` で解析して、音符の数・境界・中心音高が
//! 精度の目標を満たすこと。 閾値の境界は決まった F0 を返す推定器 (`ScriptedEstimator`) で確かめる。

mod common;

use std::f64::consts::PI;

use common::{RecordingProgress, ScriptedEstimator, assert_output_invariants, matches_truth};
use vox_analysis::{F0Estimator, F0Frame, Pyin, VocalAnalysisOutput, analyze_vocal};
use vox_model::{Cents, FrameClass};
use vox_testkit::{SynthNote, noise, note_sequence, voice};

const SAMPLE_RATE: u32 = 48000;
/// 48000 Hz の pYIN のホップ (`sample_rate / 200`)。
const HOP: usize = 240;

type Truth = Vec<(f64, f64, f64)>;

fn analyze(pcm: &[f32], estimator: &dyn F0Estimator) -> VocalAnalysisOutput {
    let result = analyze_vocal(pcm, SAMPLE_RATE, estimator, &RecordingProgress::new());
    assert!(result.is_some(), "キャンセルされない解析は結果を返す");
    result.expect("キャンセルされない解析は結果を返す")
}

fn pyin_analyze(pcm: &[f32]) -> VocalAnalysisOutput {
    analyze(pcm, &Pyin::new())
}

/// 測った誤差を表示する (報告用。 `cargo test -- --nocapture` で見える)。
fn print_errors(name: &str, output: &VocalAnalysisOutput, truth: &Truth) {
    let rate = f64::from(SAMPLE_RATE);
    for (index, note) in output.notes.iter().enumerate() {
        let start = note.src.start.0 as f64 / rate;
        let end = note.src.end.0 as f64 / rate;
        match truth.get(index) {
            Some(want) => println!(
                "{name} note {index}: start {start:.4} s ({:+.1} ms)、end {end:.4} s ({:+.1} ms)、center {:.1} ({:+.1} cent)",
                (start - want.0) * 1000.0,
                (end - want.1) * 1000.0,
                note.center.0,
                note.center.0 - want.2,
            ),
            None => println!("{name} note {index}: 正解にない音符 {start:.4}-{end:.4} s"),
        }
    }
    println!(
        "{name}: 音符 {} 個 (正解 {} 個)",
        output.notes.len(),
        truth.len()
    );
}

fn assert_meets_truth(name: &str, output: &VocalAnalysisOutput, truth: &Truth, pcm_len: usize) {
    print_errors(name, output, truth);
    assert_output_invariants(output, pcm_len);
    let result = matches_truth(output, truth, SAMPLE_RATE);
    assert!(result.is_ok(), "{name}: {result:?}");
}

/// 時刻 `t` (秒) の振幅の包絡。 `start` 以上 `end` 未満で 1.0、両端に 5 ms の余弦の上げ下げ。
fn gate(t: f64, start: f64, end: f64) -> f64 {
    if t < start || t >= end {
        return 0.0;
    }
    let fade = |x: f64| 0.5 * (1.0 - (PI * x.clamp(0.0, 1.0)).cos());
    fade((t - start) / 0.005) * fade((end - t) / 0.005)
}

fn seconds(i: usize) -> f64 {
    i as f64 / f64::from(SAMPLE_RATE)
}

fn synth(start: f64, end: f64, cents: f64) -> SynthNote {
    SynthNote { start, end, cents }
}

/// (a) 無音で区切った音符。
fn sequence_a() -> (Vec<f32>, Truth) {
    let pcm = note_sequence(
        SAMPLE_RATE,
        1.80,
        &[
            synth(0.10, 0.50, 6900.0),
            synth(0.60, 1.00, 7200.0),
            synth(1.10, 1.60, 6700.0),
        ],
    );
    let truth = vec![
        (0.10, 0.50, 6900.0),
        (0.60, 1.00, 7200.0),
        (1.10, 1.60, 6700.0),
    ];
    (pcm, truth)
}

/// (b) レガート。
fn sequence_b() -> (Vec<f32>, Truth) {
    let pcm = note_sequence(
        SAMPLE_RATE,
        1.50,
        &[
            synth(0.10, 0.50, 6900.0),
            synth(0.50, 0.90, 7100.0),
            synth(0.90, 1.30, 6600.0),
        ],
    );
    let truth = vec![
        (0.10, 0.50, 6900.0),
        (0.50, 0.90, 7100.0),
        (0.90, 1.30, 6600.0),
    ];
    (pcm, truth)
}

/// (c) 6900 の音を 0.10-0.90 s に置く。 `reattack` なら、振幅を 0.48-0.50 s で 0.3 から 0.03 へ直線で下げ、
/// 0.50-0.505 s で 0.3 へ戻す。
fn sequence_c(reattack: bool) -> (Vec<f32>, Truth) {
    let mut pcm = note_sequence(SAMPLE_RATE, 1.0, &[synth(0.10, 0.90, 6900.0)]);
    if reattack {
        for (i, sample) in pcm.iter_mut().enumerate() {
            let t = seconds(i);
            let gain = if (0.48..0.50).contains(&t) {
                1.0 - 0.9 * (t - 0.48) / 0.02
            } else if (0.50..0.505).contains(&t) {
                0.1 + 0.9 * (t - 0.50) / 0.005
            } else {
                1.0
            };
            // 0.50-0.505 s の上がり始めは 0.1 倍、下がり終わりも 0.1 倍。
            *sample = (f64::from(*sample) * gain) as f32;
        }
    }
    let truth = if reattack {
        vec![(0.10, 0.50, 6900.0), (0.50, 0.90, 6900.0)]
    } else {
        vec![(0.10, 0.90, 6900.0)]
    };
    (pcm, truth)
}

/// (d) 音符と音符の間にブレス (白色雑音 0.55-0.70 s)。
fn sequence_d() -> (Vec<f32>, Truth) {
    let mut pcm = note_sequence(
        SAMPLE_RATE,
        1.30,
        &[synth(0.10, 0.50, 6900.0), synth(0.75, 1.15, 7100.0)],
    );
    let breath = noise(7, 0.05, 7200);
    for (offset, sample) in breath.iter().enumerate() {
        pcm[26400 + offset] += *sample;
    }
    let truth = vec![(0.10, 0.50, 6900.0), (0.75, 1.15, 7100.0)];
    (pcm, truth)
}

/// (e) の前半: 0.10-0.90 s に、中心 6900、5.5 Hz、振れ幅 100 セント (山と谷の差) のビブラートの音。
fn vibrato_note(total_seconds: f64) -> Vec<f32> {
    voice(
        SAMPLE_RATE,
        (total_seconds * f64::from(SAMPLE_RATE)) as usize,
        8,
        |i| 6900.0 + 50.0 * (2.0 * PI * 5.5 * (seconds(i) - 0.10)).sin(),
        |i| 0.3 * gate(seconds(i), 0.10, 0.90),
    )
}

/// (e) ビブラートの音と、1.00-1.60 s に 6900 から 7100 へ 120 ms で直線に上がって 7100 を保つ音。
fn sequence_e() -> (Vec<f32>, Truth) {
    let len = (1.7 * f64::from(SAMPLE_RATE)) as usize;
    let pcm = voice(
        SAMPLE_RATE,
        len,
        8,
        |i| {
            let t = seconds(i);
            if t < 0.95 {
                6900.0 + 50.0 * (2.0 * PI * 5.5 * (t - 0.10)).sin()
            } else {
                6900.0 + 200.0 * ((t - 1.00) / 0.12).clamp(0.0, 1.0)
            }
        },
        |i| {
            let t = seconds(i);
            0.3 * gate(t, 0.10, 0.90).max(gate(t, 1.00, 1.60))
        },
    );
    let truth = vec![(0.10, 0.90, 6900.0), (1.00, 1.60, 7100.0)];
    (pcm, truth)
}

#[test]
fn n1_silence_separated_notes_meet_targets() {
    let (pcm, truth) = sequence_a();
    let output = pyin_analyze(&pcm);
    assert_meets_truth("(a)", &output, &truth, pcm.len());
}

#[test]
fn n1_legato_notes_meet_targets() {
    let (pcm, truth) = sequence_b();
    let output = pyin_analyze(&pcm);
    assert_meets_truth("(b)", &output, &truth, pcm.len());
}

#[test]
fn n2_same_pitch_with_reattack_splits_in_two() {
    let (pcm, truth) = sequence_c(true);
    let output = pyin_analyze(&pcm);
    assert_meets_truth("(c) reattack", &output, &truth, pcm.len());
}

#[test]
fn n2_same_pitch_without_reattack_is_one_note() {
    let (pcm, truth) = sequence_c(false);
    let output = pyin_analyze(&pcm);
    assert_meets_truth("(c) steady", &output, &truth, pcm.len());
}

#[test]
fn n3_breath_noise_is_unvoiced_and_in_no_note() {
    let (pcm, truth) = sequence_d();
    let output = pyin_analyze(&pcm);
    assert_meets_truth("(d)", &output, &truth, pcm.len());
    // 雑音の区間の端から 20 ms を除くフレームが Unvoiced。
    let frames = &output.frames;
    let mut checked = 0;
    for i in 0..frames.len() {
        let t = seconds(i * HOP);
        if (0.57..=0.68).contains(&t) {
            assert_eq!(frames.class()[i], FrameClass::Unvoiced, "フレーム {i}");
            checked += 1;
        }
    }
    assert!(checked > 20, "確かめたフレームが少ない: {checked}");
    // どの音符も 0.55-0.70 s と重ならない。
    let (from, to) = (0.55 * f64::from(SAMPLE_RATE), 0.70 * f64::from(SAMPLE_RATE));
    for note in &output.notes {
        let (start, end) = (note.src.start.0 as f64, note.src.end.0 as f64);
        assert!(
            end <= from || start >= to,
            "音符 {start}..{end} が雑音と重なる"
        );
    }
}

#[test]
fn vibrato_note_is_not_split() {
    let pcm = vibrato_note(1.0);
    let output = pyin_analyze(&pcm);
    let truth = vec![(0.10, 0.90, 6900.0)];
    assert_meets_truth("(e) vibrato", &output, &truth, pcm.len());
}

#[test]
fn n4_vibrato_and_scoop_meet_targets() {
    let (pcm, truth) = sequence_e();
    let output = pyin_analyze(&pcm);
    assert_meets_truth("(e)", &output, &truth, pcm.len());
}

/// 0.10-0.90 s の音。 0.10 s の 7300 セントから、150 ms で 7000 へ直線で下がって (下がって入る)、7000 を保つ。
fn sequence_descent() -> (Vec<f32>, Truth) {
    let len = (1.0 * f64::from(SAMPLE_RATE)) as usize;
    let pcm = voice(
        SAMPLE_RATE,
        len,
        8,
        |i| 7300.0 - 300.0 * ((seconds(i) - 0.10) / 0.15).clamp(0.0, 1.0),
        |i| 0.3 * gate(seconds(i), 0.10, 0.90),
    );
    (pcm, vec![(0.10, 0.90, 7000.0)])
}

#[test]
fn a_note_entered_by_a_downward_glide_is_one_note() {
    let (pcm, truth) = sequence_descent();
    let output = pyin_analyze(&pcm);
    assert_meets_truth("(descent)", &output, &truth, pcm.len());
}

#[test]
fn n6_no_note_contains_a_non_voiced_frame() {
    let inputs = [
        ("(a)", sequence_a().0),
        ("(b)", sequence_b().0),
        ("(c) reattack", sequence_c(true).0),
        ("(c) steady", sequence_c(false).0),
        ("(d)", sequence_d().0),
        ("(e)", sequence_e().0),
    ];
    for (name, pcm) in &inputs {
        let output = pyin_analyze(pcm);
        assert!(!output.notes.is_empty(), "{name}: 音符がある");
        for note in &output.notes {
            let first = note.src.start.0 as usize / HOP;
            let last_exclusive = (note.src.end.0 as usize).div_ceil(HOP);
            for i in first..last_exclusive {
                assert_eq!(
                    output.frames.class()[i],
                    FrameClass::Voiced,
                    "{name}: フレーム {i}"
                );
            }
        }
    }
}

fn scripted(voiced: impl Fn(usize) -> Option<f64>, frame_count: usize) -> ScriptedEstimator {
    ScriptedEstimator {
        hop: HOP as u64,
        frames: (0..frame_count)
            .map(|i| F0Frame {
                f0: voiced(i).map(Cents),
                voiced_probability: if voiced(i).is_some() { 1.0 } else { 0.0 },
            })
            .collect(),
    }
}

#[test]
fn n14_note_ends_never_exceed_the_pcm() {
    // PCM の長さがホップの倍数 (48000 = 200 × 240): フレーム 200 個がすべて有声 → 最後の音符の終わりは 48000。
    let estimator = scripted(|_| Some(6900.0), 200);
    let pcm = vec![0.0_f32; 48000];
    let output = analyze(&pcm, &estimator);
    assert_output_invariants(&output, pcm.len());
    assert_eq!(output.notes.len(), 1);
    assert_eq!(output.notes[0].src.start.0, 0);
    assert_eq!(output.notes[0].src.end.0, 48000);

    // 倍数でない (48100): フレーム 201 個がすべて有声。 (200 + 1) × 240 = 48240 > 48100 なので 48100。
    let estimator = scripted(|_| Some(6900.0), 201);
    let pcm = vec![0.0_f32; 48100];
    let output = analyze(&pcm, &estimator);
    assert_output_invariants(&output, pcm.len());
    assert_eq!(output.notes.len(), 1);
    assert_eq!(output.notes[0].src.end.0, 48100);

    // 末尾の手前で終わる音符 (フレーム 0-99 だけ有声): 終わりは (99 + 1) × 240 = 24000。
    let estimator = scripted(|i| (i < 100).then_some(6900.0), 200);
    let pcm = vec![0.0_f32; 48000];
    let output = analyze(&pcm, &estimator);
    assert_output_invariants(&output, pcm.len());
    assert_eq!(output.notes.len(), 1);
    assert_eq!(output.notes[0].src.end.0, 24000);

    // 倍数でない PCM でも、末尾の手前で終わる音符の終わりはフレームの境界。
    let estimator = scripted(|i| (i < 100).then_some(6900.0), 201);
    let pcm = vec![0.0_f32; 48100];
    let output = analyze(&pcm, &estimator);
    assert_output_invariants(&output, pcm.len());
    assert_eq!(output.notes[0].src.end.0, 24000);

    // pYIN で末尾まで有声の 1.0 s の音 (PCM は 48000 と 48100)。
    for len in [48000_usize, 48100] {
        let pcm = voice(SAMPLE_RATE, len, 8, |_| 6900.0, |_| 0.3);
        let output = pyin_analyze(&pcm);
        assert_output_invariants(&output, pcm.len());
        let last = output.notes.last();
        assert!(last.is_some(), "PCM {len}: 音符がある");
        let end = last.map_or(0, |note| note.src.end.0);
        assert!(end <= len as u64, "PCM {len}: 終わり {end}");
        assert!(
            end > len as u64 - 2400,
            "PCM {len}: 末尾の近くで終わる: {end}"
        );
    }
}

#[test]
fn n11_scripted_f0_becomes_the_notes() {
    // フレーム 10-59 を 6900、60-109 を 7200、ほかを無声。
    let estimator = scripted(
        |i| match i {
            10..=59 => Some(6900.0),
            60..=109 => Some(7200.0),
            _ => None,
        },
        125,
    );
    // PCM は一定の振幅の直流 (推定器は PCM を使わない。 音量が一定なので、境界の音量の上昇は 0)。
    // 前半 (250 ms で平ら) は、しゃくりの結合 (音符自身が 30 セント以上上がる) の対象ではない。
    let pcm = vec![0.1_f32; 30000];
    let output = analyze(&pcm, &estimator);
    assert_output_invariants(&output, pcm.len());
    let found: Vec<(u64, u64, f64)> = output
        .notes
        .iter()
        .map(|note| (note.src.start.0, note.src.end.0, note.center.0))
        .collect();
    assert_eq!(
        found,
        vec![(2400, 14400, 6900.0), (14400, 26400, 7200.0)],
        "音符"
    );
}

#[test]
fn n11_progress_reports_every_stage_boundary_and_each_stage_can_be_cancelled() {
    let estimator = scripted(
        |i| match i {
            10..=59 => Some(6900.0),
            60..=109 => Some(7200.0),
            _ => None,
        },
        125,
    );
    let pcm = vec![0.0_f32; 30000];
    // 段の境界: F0 推定 0.80、音量 0.82、発音の強さ 0.90、HMM 0.95、最後に 1.0。
    let progress = RecordingProgress::new();
    assert!(analyze_vocal(&pcm, SAMPLE_RATE, &estimator, &progress).is_some());
    let reports = progress.reports();
    let position = |value: f64| reports.iter().position(|report| *report == value);
    let boundaries = [0.8, 0.82, 0.9, 0.95, 1.0].map(position);
    assert!(
        boundaries.iter().all(Option::is_some),
        "段の境界の報告がある: {reports:?}"
    );
    assert!(
        boundaries.windows(2).all(|pair| pair[0] < pair[1]),
        "段の順に報告する: {reports:?}"
    );
    assert!(reports.windows(2).all(|pair| pair[0] <= pair[1]));
    // 発音の強さの段・HMM の段・分解の段の前でも取り消せる (取り消しの要求を見たら、その段に進まない)。
    for (limit, stage) in [(0.82, "発音の強さ"), (0.9, "HMM"), (0.95, "分解")] {
        let progress = RecordingProgress::cancel_at_fraction(limit);
        let result = analyze_vocal(&pcm, SAMPLE_RATE, &estimator, &progress);
        assert_eq!(result, None, "{stage} の前で取り消す");
        assert_eq!(
            progress.reports().last(),
            Some(&limit),
            "{stage}: その先に進まない"
        );
    }
}
