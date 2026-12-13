//! f046 のピッチマーク `estimate_pitch_marks` の検証 (P1〜P4): 精度の目標、有声の区間の端、キャンセル、
//! スレッドの数によらない結果。

mod common;

use common::RecordingProgress;
use vox_analysis::{
    AnalysisProgress, PITCH_MARK_METHOD_VERSION, Pyin, analyze_vocal, estimate_pitch_marks,
};
use vox_model::{AnalysisFrames, Cents, FrameClass};
use vox_testkit::{
    SynthNote, glide_cents, harmonic, noise, note_sequence, pulse_train, silence, two_peak_wave,
    vibrato_cents, voice,
};

const SAMPLE_RATE: u32 = 48000;
/// 48000 Hz の pYIN のホップ (`sample_rate / 200`)。
const HOP: usize = 240;
/// 判定対象から除く、有声の区間の始まりと終わりからの幅 (50 ms)。
const MARGIN: usize = 2400;

/// 周波数 (Hz) の音高 (セント)。
fn cents_of(frequency: f64) -> f64 {
    6900.0 + 1200.0 * (frequency / 440.0).log2()
}

/// 音高 (セント) の周期 (サンプル数。 小数)。
fn true_period(cents: f64) -> f64 {
    48000.0 / (440.0 * 2f64.powf((cents - 6900.0) / 1200.0))
}

/// フレームごとの F0 (`None` は有声でない) から解析のフレームの値を組む。 有声のフレームは確率 1.0。
fn frames_of(f0: &[Option<f64>]) -> AnalysisFrames {
    let frames = AnalysisFrames::new(
        SAMPLE_RATE,
        HOP as u32,
        1,
        f0.iter().map(|value| value.map(Cents)).collect(),
        vec![None; f0.len()],
        f0.iter()
            .map(|value| if value.is_some() { 1.0 } else { 0.0 })
            .collect(),
        vec![-20.0; f0.len()],
        f0.iter()
            .map(|value| {
                if value.is_some() {
                    FrameClass::Voiced
                } else {
                    FrameClass::Unvoiced
                }
            })
            .collect(),
    );
    assert!(frames.is_some(), "値の範囲を満たす");
    frames.expect("値の範囲を満たす")
}

/// 全フレーム有声で、F0 が `cents_at(フレームの番号)` の解析のフレームの値。
fn voiced_frames(frame_count: usize, cents_at: impl Fn(usize) -> f64) -> AnalysisFrames {
    let f0: Vec<Option<f64>> = (0..frame_count).map(|i| Some(cents_at(i))).collect();
    frames_of(&f0)
}

fn marks_of(pcm: &[f32], frames: &AnalysisFrames) -> Vec<u64> {
    let result = estimate_pitch_marks(pcm, SAMPLE_RATE, frames, &RecordingProgress::new());
    assert!(result.is_some(), "キャンセルされない求め方は結果を返す");
    result
        .expect("キャンセルされない求め方は結果を返す")
        .iter()
        .map(|mark| mark.0)
        .collect()
}

/// 判定対象 (`MARGIN` 以上 `len - MARGIN` 未満) の中の、隣り合う 2 つのマークの組。
fn judged_pairs(marks: &[u64], len: usize) -> Vec<(u64, u64)> {
    let range = MARGIN as u64..(len - MARGIN) as u64;
    marks
        .windows(2)
        .filter(|pair| range.contains(&pair[0]) && range.contains(&pair[1]))
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

#[test]
fn p1_constant_harmonic_tones_keep_95_percent_of_intervals_within_2_percent() {
    // (周波数 (Hz)、真の周期 (サンプル))。
    let tones = [
        (100.0, 480.0),
        (220.0, 218.181_818_181_818_2),
        (440.0, 109.090_909_090_909_1),
        (1000.0, 48.0),
    ];
    for (frequency, period) in tones {
        let pcm = harmonic(SAMPLE_RATE, frequency, 8, 0.3, 48000);
        let frames = voiced_frames(200, |_| cents_of(frequency));
        let marks = marks_of(&pcm, &frames);
        let pairs = judged_pairs(&marks, pcm.len());
        assert!(pairs.len() >= 50, "{frequency} Hz: 判定対象の間隔が少ない");
        let good = pairs
            .iter()
            .filter(|(a, b)| ((b - a) as f64 - period).abs() / period <= 0.02)
            .count();
        let ratio = good as f64 / pairs.len() as f64;
        assert!(
            ratio >= 0.95,
            "{frequency} Hz: 2% 以内の間隔の割合 {ratio} ({good}/{})",
            pairs.len()
        );
    }
}

#[test]
fn p2_glide_and_vibrato_keep_95_percent_of_intervals_within_3_percent() {
    let glide_pcm = voice(
        SAMPLE_RATE,
        48000,
        8,
        |i| glide_cents(220.0, 440.0, 48000, i),
        |_| 0.3,
    );
    let glide_frames = voiced_frames(200, |frame| glide_cents(220.0, 440.0, 48000, frame * HOP));
    let vibrato_pcm = voice(
        SAMPLE_RATE,
        48000,
        8,
        |i| vibrato_cents(48000, 330.0, 50.0, 5.5, i),
        |_| 0.3,
    );
    let vibrato_frames = voiced_frames(200, |frame| {
        vibrato_cents(48000, 330.0, 50.0, 5.5, frame * HOP)
    });
    type CentsAt = fn(usize) -> f64;
    let glide_at: CentsAt = |i| glide_cents(220.0, 440.0, 48000, i);
    let vibrato_at: CentsAt = |i| vibrato_cents(48000, 330.0, 50.0, 5.5, i);
    let cases: [(&str, &[f32], &AnalysisFrames, CentsAt); 2] = [
        ("glide", &glide_pcm, &glide_frames, glide_at),
        ("vibrato", &vibrato_pcm, &vibrato_frames, vibrato_at),
    ];
    for (label, pcm, frames, cents_at) in cases {
        let marks = marks_of(pcm, frames);
        let pairs = judged_pairs(&marks, pcm.len());
        assert!(pairs.len() >= 100, "{label}: 判定対象の間隔が少ない");
        let good = pairs
            .iter()
            .filter(|(a, b)| {
                let period = true_period(cents_at(*a as usize));
                ((b - a) as f64 - period).abs() / period <= 0.03
            })
            .count();
        let ratio = good as f64 / pairs.len() as f64;
        assert!(
            ratio >= 0.95,
            "{label}: 3% 以内の間隔の割合 {ratio} ({good}/{})",
            pairs.len()
        );
    }
}

#[test]
fn p3_pulse_train_marks_are_aligned_within_5_percent_of_the_period() {
    // (パルスの間隔 (サンプル)、差の幅の上限 = 周期の 5%)。
    for (period, limit) in [(480_usize, 24.0), (48, 2.4)] {
        let pcm = pulse_train(period, 1.0, 48000);
        let frequency = 48000.0 / period as f64;
        let frames = voiced_frames(200, |_| cents_of(frequency));
        let marks = marks_of(&pcm, &frames);
        let judged: Vec<i64> = marks
            .iter()
            .filter(|mark| (MARGIN as u64..(48000 - MARGIN) as u64).contains(mark))
            .map(|mark| {
                // 最寄りのパルスとの符号つきの差。
                let remainder = (*mark as i64).rem_euclid(period as i64);
                if remainder * 2 > period as i64 {
                    remainder - period as i64
                } else {
                    remainder
                }
            })
            .collect();
        assert!(
            judged.len() >= 50,
            "周期 {period}: 判定対象のマークが少ない"
        );
        let spread =
            judged.iter().max().copied().unwrap_or(0) - judged.iter().min().copied().unwrap_or(0);
        assert!(
            spread as f64 <= limit,
            "周期 {period}: 差の幅 {spread} が上限 {limit} を超える"
        );
    }
}

#[test]
fn marks_follow_the_feature_when_the_f0_period_is_off_by_1_percent() {
    // パルスは 480 おき。 F0 は周期 485 (約 1% 長い) に当たる値。 予測だけで置くと 1 周期ごとに 5 サンプルずれるが、
    // 範囲の中の最大値を探すので、判定対象のマークはパルスにそろう (P3 と同じ判定。 差の幅は 24 以下)。
    let pcm = pulse_train(480, 1.0, 48000);
    let frames = voiced_frames(200, |_| cents_of(48000.0 / 485.0));
    let marks = marks_of(&pcm, &frames);
    let judged: Vec<u64> = marks
        .iter()
        .copied()
        .filter(|mark| (MARGIN as u64..(48000 - MARGIN) as u64).contains(mark))
        .collect();
    assert!(
        judged.len() >= 80,
        "判定対象のマークが少ない: {}",
        judged.len()
    );
    // 最寄りのパルスとの符号つきの差。
    let offsets: Vec<i64> = judged
        .iter()
        .map(|mark| {
            let remainder = (*mark as i64).rem_euclid(480);
            if remainder * 2 > 480 {
                remainder - 480
            } else {
                remainder
            }
        })
        .collect();
    let spread =
        offsets.iter().max().copied().unwrap_or(0) - offsets.iter().min().copied().unwrap_or(0);
    assert!(spread <= 24, "差の幅 {spread} が 24 を超える");
}

#[test]
fn p4_marks_stay_inside_voiced_runs_and_increase() {
    let pcm = note_sequence(
        SAMPLE_RATE,
        1.2,
        &[
            SynthNote {
                start: 0.2,
                end: 0.5,
                cents: 6900.0,
            },
            SynthNote {
                start: 0.7,
                end: 1.0,
                cents: 7200.0,
            },
        ],
    );
    // 有声の区間: フレーム 40..=99 (6900) とフレーム 140..=199 (7200)。
    let f0: Vec<Option<f64>> = (0..240)
        .map(|frame| match frame {
            40..=99 => Some(6900.0),
            140..=199 => Some(7200.0),
            _ => None,
        })
        .collect();
    let marks = marks_of(&pcm, &frames_of(&f0));
    assert!(
        marks.windows(2).all(|pair| pair[0] < pair[1]),
        "狭義に増える"
    );
    assert!(
        marks.iter().all(|mark| *mark < 57600),
        "音源の長さより小さい"
    );
    let first_run = marks
        .iter()
        .filter(|mark| (9600..24000).contains(*mark))
        .count();
    let second_run = marks
        .iter()
        .filter(|mark| (33600..48000).contains(*mark))
        .count();
    assert!(
        first_run >= 20,
        "1 つ目の有声の区間にマークがある: {first_run}"
    );
    assert!(
        second_run >= 20,
        "2 つ目の有声の区間にマークがある: {second_run}"
    );
    assert_eq!(
        first_run + second_run,
        marks.len(),
        "マークは有声の区間の中だけにある"
    );
}

/// 長さ `len` で、`positions` に 1.0 のパルスを置いた PCM。
fn pulses_at(positions: &[usize], len: usize) -> Vec<f32> {
    let mut pcm = vec![0.0_f32; len];
    for position in positions {
        pcm[*position] = 1.0;
    }
    pcm
}

/// フレーム 2..=5 (元音源時刻 480 以上 1440 未満) だけが有声で 100 Hz (周期 480) の、10 フレームの
/// 解析のフレームの値。
fn run_480_to_1440() -> AnalysisFrames {
    let f0: Vec<Option<f64>> = (0..10)
        .map(|frame| (2..=5).contains(&frame).then(|| cents_of(100.0)))
        .collect();
    frames_of(&f0)
}

#[test]
fn p4_a_mark_sits_at_the_run_start_and_not_at_the_run_end() {
    // 始まり (480) には置き、終わり (1440) には置かない。
    let pcm = pulses_at(&[480, 960, 1440], 2400);
    assert_eq!(marks_of(&pcm, &run_480_to_1440()), vec![480, 960]);
}

#[test]
fn p4_a_mark_sits_at_the_last_sample_of_the_run_and_not_before_the_start() {
    // 始まりの 1 つ前 (479) には置かず、終わりの 1 つ前 (1439) には置く。
    let pcm = pulses_at(&[479, 959, 1439], 2400);
    assert_eq!(marks_of(&pcm, &run_480_to_1440()), vec![959, 1439]);
}

/// (位置, 高さ) のパルスを置いた、長さ 2400 の PCM。
fn weighted_pulses(pulses: &[(usize, f32)]) -> Vec<f32> {
    weighted_pulses_of(2400, pulses)
}

/// (位置, 高さ) のパルスを置いた、長さ `len` の PCM。
fn weighted_pulses_of(len: usize, pulses: &[(usize, f32)]) -> Vec<f32> {
    let mut pcm = vec![0.0_f32; len];
    for (position, height) in pulses {
        pcm[*position] = *height;
    }
    pcm
}

#[test]
fn the_search_range_is_a_quarter_period_on_each_side_of_the_prediction() {
    // 周期 480 で、最初のマークは 481。 次の予測は 961 で、範囲は 841 以上 1081 以下 (±120)。
    let frames = run_480_to_1440();
    let marks = |pulses: &[(usize, f32)]| marks_of(&weighted_pulses(pulses), &frames);
    // 直前の窓 [481, 961) は 481 (1.0) だけ (エネルギー 1.0)。 上の端 (1081) は範囲の中で、窓 [1081, 1561) は
    // 1081 (1.0) だけなので、相関は 1.0 / √(1.0 × 1.0) = 1.0。 1000 の窓 [1000, 1480) は 1000 (0.5) と 1081 (1.0) で、
    // 相関は 0.5 / √1.25 = 0.447。 よって 1081 が選ばれる。
    // 外 (1082) は範囲の外 (相関は 1.0 だが候補にならない): 範囲の中で相関が最大なのは 1000 (窓 [1000, 1480) は
    // 1000 (0.5) と 1082 (1.0) で、相関は 0.5 / √1.25 = 0.447。 範囲の中のほかの窓は 481 とそろうパルスがなく 0)。
    assert_eq!(
        marks(&[(481, 1.0), (1000, 0.5), (1081, 1.0)]),
        vec![481, 1081]
    );
    assert_eq!(
        marks(&[(481, 1.0), (1000, 0.5), (1082, 1.0)]),
        vec![481, 1000]
    );
    // 区間の終わり (1440) をまたぐ範囲 (最初のマーク 900 の予測は 1380。 範囲は 1260 以上 1500 以下で、
    // 区間の中は 1439 まで)。 直前の窓 [900, 1380) は 900 (1.0) と 1300 (0.5) で、エネルギーは 1.25。
    // 1440 の窓は 1440 (1.0) だけで、相関は 1.0 / √1.25 = 0.894 だが、区間の外なので選ばれず、1300 (窓 [1300, 1780)
    // は 1300 (0.5) と 1440 (1.0)。 相関は 1.0 × 0.5 / √(1.25 × 1.25) = 0.4) が選ばれる。
    // 1439 の窓 [1439, 1919) は 1439 (1.0) だけで、相関は 1.0 / √1.25 = 0.894 > 0.4 なので、区間の最後のサンプル
    // 1439 が選ばれる。
    assert_eq!(
        marks(&[(900, 1.0), (1300, 0.5), (1440, 1.0)]),
        vec![900, 1300]
    );
    assert_eq!(
        marks(&[(900, 1.0), (1300, 0.5), (1439, 1.0)]),
        vec![900, 1439]
    );
    // 下の端 (841) の境界は `m4f_the_low_end_of_the_range_is_taken_and_one_below_is_not` で確かめる。 ここでは
    // 相関が山の高さの順と違うことを確かめる。 直前の窓 [481, 961) には 481 (1.0)、841 か 840 (1.0)、
    // 900 (0.5) があり、エネルギーは 2.25。 範囲の中で相関が最大なのは、どちらも 900 (窓 [900, 1380) は 900 の
    // 0.5 だけで、相関は 0.5 × 1.0 / √(2.25 × 0.25) = 0.667)。 841 の相関は 1.0 / √(2.25 × 1.25) = 0.596 で、
    // 900 より小さい (山の高さは 841 のほうが高いが、相関は 900 のほうが高い)。 次は予測 1380 (1260 以上の窓には
    // パルスがなく、相関は 0)。
    assert_eq!(
        marks(&[(481, 1.0), (841, 1.0), (900, 0.5)]),
        vec![481, 900, 1380]
    );
    assert_eq!(
        marks(&[(481, 1.0), (840, 1.0), (900, 0.5)]),
        vec![481, 900, 1380]
    );
}

#[test]
fn silence_places_the_later_marks_at_the_prediction() {
    // 無音の PCM では、最初のマークは同じ値の先頭 (480)。 次は相関がすべて 0 なので予測 960 に置く。 その次の予測
    // 1440 は区間の終わり。
    assert_eq!(
        marks_of(&vec![0.0_f32; 2400], &run_480_to_1440()),
        vec![480, 960]
    );
}

#[test]
fn p4_a_run_of_one_frame_shorter_than_a_period_has_one_mark_inside_it() {
    // フレーム 10 だけが有声 (2400 以上 2640 未満)。 100 Hz の周期 480 より短い。
    let f0: Vec<Option<f64>> = (0..20)
        .map(|frame| (frame == 10).then(|| cents_of(100.0)))
        .collect();
    let pcm = harmonic(SAMPLE_RATE, 100.0, 8, 0.3, 4800);
    let marks = marks_of(&pcm, &frames_of(&f0));
    assert_eq!(marks.len(), 1);
    assert!((2400..2640).contains(&marks[0]), "区間の中: {}", marks[0]);
}

#[test]
fn p4_marks_increase_across_a_one_octave_jump_inside_a_run() {
    // 1 秒の途中 (24000 サンプル) で 220 Hz から 440 Hz へ、また 440 Hz から 220 Hz へ跳ぶ。
    for (before, after) in [(220.0, 440.0), (440.0, 220.0)] {
        let pcm = voice(
            SAMPLE_RATE,
            48000,
            8,
            |i| cents_of(if i < 24000 { before } else { after }),
            |_| 0.3,
        );
        let frames = voiced_frames(200, |frame| {
            cents_of(if frame < 100 { before } else { after })
        });
        let marks = marks_of(&pcm, &frames);
        assert!(marks.len() >= 100, "{before}→{after}: マークが少ない");
        assert!(
            marks.windows(2).all(|pair| pair[0] < pair[1]),
            "{before}→{after}: 狭義に増える"
        );
        assert!(marks.iter().all(|mark| *mark < 48000));
    }
}

#[test]
fn p4_the_last_mark_is_below_the_source_length_when_it_ends_inside_a_frame() {
    // 48100 サンプル = 200 フレーム + 100 サンプル。 フレーム 200 の終わり (48240) は音源の外。
    let frames = voiced_frames(201, |_| cents_of(100.0));
    // パルスを 99 + 480k に置くと、最後のパルス (48099) が音源の最後のサンプルになる。
    let positions: Vec<usize> = (0..=100).map(|k| 99 + 480 * k).collect();
    let pcm = pulses_at(&positions, 48100);
    let marks = marks_of(&pcm, &frames);
    assert_eq!(marks.len(), 101);
    assert_eq!(marks.first(), Some(&99));
    assert_eq!(marks.last(), Some(&48099));
    // 倍音の音でも、最後のマークは音源の長さより小さい。
    let tone = harmonic(SAMPLE_RATE, 220.0, 8, 0.3, 48100);
    let tone_frames = voiced_frames(201, |_| cents_of(220.0));
    let tone_marks = marks_of(&tone, &tone_frames);
    assert!(tone_marks.last().is_some_and(|mark| *mark < 48100));
}

#[test]
fn p4_noise_and_silence_give_no_marks() {
    let analyze = |pcm: &[f32]| {
        let output = analyze_vocal(pcm, SAMPLE_RATE, &Pyin::new(), &RecordingProgress::new());
        assert!(output.is_some(), "キャンセルされない解析は結果を返す");
        output.expect("キャンセルされない解析は結果を返す").frames
    };
    let noise_pcm = noise(7, 0.3, 48000);
    assert_eq!(
        marks_of(&noise_pcm, &analyze(&noise_pcm)),
        Vec::<u64>::new()
    );
    let silence_pcm = silence(48000);
    assert_eq!(
        marks_of(&silence_pcm, &analyze(&silence_pcm)),
        Vec::<u64>::new()
    );
    // 境界の他方: 倍音の音の解析のフレームの値では、マークが 1 個以上ある。
    let tone = harmonic(SAMPLE_RATE, 220.0, 8, 0.3, 48000);
    assert!(!marks_of(&tone, &analyze(&tone)).is_empty());
}

#[test]
fn p4_results_are_bit_identical_across_thread_counts() {
    let pcm = voice(
        SAMPLE_RATE,
        48000,
        8,
        |i| glide_cents(220.0, 440.0, 48000, i),
        |_| 0.3,
    );
    let frames = voiced_frames(200, |frame| glide_cents(220.0, 440.0, 48000, frame * HOP));
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドのプールを作れる");
        pool.install(|| marks_of(&pcm, &frames))
    };
    let single = run(1);
    assert!(single.len() >= 100, "比べる結果が空でない");
    assert_eq!(single, run(4));
}

#[test]
fn a_cancelled_estimate_returns_none() {
    let pcm = harmonic(SAMPLE_RATE, 220.0, 8, 0.3, 48000);
    let frames = voiced_frames(200, |_| cents_of(220.0));
    let result = estimate_pitch_marks(
        &pcm,
        SAMPLE_RATE,
        &frames,
        &RecordingProgress::cancelled_from_start(),
    );
    assert_eq!(result, None);
}

#[test]
fn a_cancel_requested_while_running_returns_none() {
    // 有声の区間が 2 つ。 最初の報告の後にキャンセルされる。
    let pcm = harmonic(SAMPLE_RATE, 220.0, 8, 0.3, 4800);
    let f0: Vec<Option<f64>> = (0..20)
        .map(|frame| (frame % 10 < 5).then(|| cents_of(220.0)))
        .collect();
    let progress = RecordingProgress::cancel_after_reports(2);
    let result = estimate_pitch_marks(&pcm, SAMPLE_RATE, &frames_of(&f0), &progress);
    assert_eq!(result, None);
}

#[test]
fn a_cancel_requested_after_the_last_run_returns_none() {
    // 有声の区間が 1 つ。 報告は最初の 0.0 と区間の後の 1 つで 2 回になり、最後の確かめでキャンセルが見つかる。
    let pcm = harmonic(SAMPLE_RATE, 220.0, 8, 0.3, 4800);
    let f0: Vec<Option<f64>> = (0..20)
        .map(|frame| (frame < 10).then(|| cents_of(220.0)))
        .collect();
    let progress = RecordingProgress::cancel_after_reports(2);
    let result = estimate_pitch_marks(&pcm, SAMPLE_RATE, &frames_of(&f0), &progress);
    assert_eq!(result, None);
    assert_eq!(progress.reports(), vec![0.0, 1.0]);
}

#[test]
fn progress_reports_never_decrease_and_end_at_1() {
    let pcm = harmonic(SAMPLE_RATE, 220.0, 8, 0.3, 4800);
    let f0: Vec<Option<f64>> = (0..20)
        .map(|frame| (frame % 10 < 5).then(|| cents_of(220.0)))
        .collect();
    let progress = RecordingProgress::new();
    let result = estimate_pitch_marks(&pcm, SAMPLE_RATE, &frames_of(&f0), &progress);
    assert!(result.is_some());
    let reports = progress.reports();
    assert!(reports.len() >= 2, "報告がある: {reports:?}");
    assert!(reports.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(reports.iter().all(|value| (0.0..=1.0).contains(value)));
    assert_eq!(reports.last(), Some(&1.0));
    assert!(!progress.is_cancelled());
}

#[test]
fn an_empty_input_gives_no_marks() {
    let frames = frames_of(&[]);
    assert_eq!(marks_of(&[], &frames), Vec::<u64>::new());
}

#[test]
fn the_method_version_is_2() {
    assert_eq!(PITCH_MARK_METHOD_VERSION, 2);
}

// ---- f066: 2 つ目以降のマークを直前の 1 周期との正規化相関で置く (M1〜M4) ----

/// 結果のマークが、有声の区間 (`runs` の (始まり, 終わりの外)) の中にだけあり、狭義に増え、`len` より小さいことを
/// 確かめて、マークを返す。
fn checked_marks(pcm: &[f32], frames: &AnalysisFrames, runs: &[(usize, usize)]) -> Vec<u64> {
    let marks = marks_of(pcm, frames);
    assert!(
        marks.windows(2).all(|pair| pair[0] < pair[1]),
        "狭義に増える: {marks:?}"
    );
    assert!(
        marks.iter().all(|mark| *mark < pcm.len() as u64),
        "音源の長さより小さい: {marks:?}"
    );
    assert!(
        marks.iter().all(|mark| runs
            .iter()
            .any(|(start, end)| (*start as u64..*end as u64).contains(mark))),
        "有声の区間の中だけにある: {marks:?}"
    );
    marks
}

/// 2 つの山の波形 (全フレーム有声、F0 は平均の音高) の、判定対象のすべての隣り合うマークの間隔が、その間の真の周期との
/// 差が周期の 5% 以下であることを確かめる。
fn assert_two_peak_intervals_within_5_percent(frequency: f64, jitter: f64, seed: u64) {
    let wave = two_peak_wave(SAMPLE_RATE, frequency, jitter, seed, 96000);
    let frames = voiced_frames(400, |_| cents_of(frequency));
    let marks = checked_marks(&wave.pcm, &frames, &[(0, 96000)]);
    let pairs = judged_pairs(&marks, wave.pcm.len());
    assert!(!pairs.is_empty(), "{frequency} Hz: 判定対象の間隔がある");
    for (first, second) in pairs {
        let period = wave.period_from(first as usize);
        assert!(
            period.is_some(),
            "{frequency} Hz: マーク {first} から 1 周期進む"
        );
        let period = period.unwrap_or(f64::NAN);
        let interval = (second - first) as f64;
        assert!(
            (interval - period).abs() / period <= 0.05,
            "{frequency} Hz (揺らぎ {jitter}): マーク {first} から {second} の間隔 {interval} が真の周期 {period} と 5% を超えて違う"
        );
    }
}

#[test]
fn m1_two_peak_constant_tones_keep_every_interval_within_5_percent() {
    for frequency in [100.0, 220.0, 440.0, 600.0] {
        assert_two_peak_intervals_within_5_percent(frequency, 0.0, 7);
    }
}

#[test]
fn m2_two_peak_tones_with_2_percent_jitter_keep_every_interval_within_5_percent() {
    for frequency in [100.0, 220.0, 440.0, 600.0] {
        assert_two_peak_intervals_within_5_percent(frequency, 0.02, 7);
    }
}

/// フレーム `frames_voiced` (番号の範囲) だけが有声で 100 Hz (周期 480) の、`frame_count` フレームの解析のフレームの値。
fn voiced_100hz_frames(
    frame_count: usize,
    frames_voiced: std::ops::RangeInclusive<usize>,
) -> AnalysisFrames {
    let f0: Vec<Option<f64>> = (0..frame_count)
        .map(|frame| frames_voiced.contains(&frame).then(|| cents_of(100.0)))
        .collect();
    frames_of(&f0)
}

#[test]
fn m3_the_first_mark_takes_the_last_sample_of_the_first_period_and_not_the_next() {
    // 最初の範囲は [480, 960)。 959 (0.5) は範囲の最後のサンプル、960 (1.0) は範囲のすぐ外。 最初のマークは 959。
    // 次は、予測 1439 の範囲 (1319 以上 1439 以下) のどの窓にもパルスがなく、相関は 0 なので 1439。
    let pcm = weighted_pulses(&[(959, 0.5), (960, 1.0)]);
    let marks = checked_marks(&pcm, &run_480_to_1440(), &[(480, 1440)]);
    assert_eq!(marks.first(), Some(&959));
    assert_eq!(marks, vec![959, 1439]);
}

#[test]
fn m3_equal_maxima_in_the_first_period_take_the_first() {
    // 同じ高さ 1.0 の 500 と 700 では 500。 次は、予測 980 の範囲 (860 以上 1100 以下) のどの窓 [c, c + 480) にも
    // パルスがなく、相関は 0 なので 980。
    let pcm = weighted_pulses(&[(500, 1.0), (700, 1.0)]);
    let marks = checked_marks(&pcm, &run_480_to_1440(), &[(480, 1440)]);
    assert_eq!(marks.first(), Some(&500));
    assert_eq!(marks, vec![500, 980]);
}

#[test]
fn m3_a_run_shorter_than_a_period_takes_the_maximum_inside_the_run() {
    // フレーム 10 だけ有声 (2400 以上 2640 未満)。 a + T = 2880 は b = 2640 より後なので、範囲は [2400, 2640)。
    // 2700 (1.0) は区間の外なので、区間の中の最大 2500 (0.5) に置く。
    let frames = voiced_100hz_frames(20, 10..=10);
    let pcm = weighted_pulses_of(4800, &[(2500, 0.5), (2700, 1.0)]);
    assert_eq!(checked_marks(&pcm, &frames, &[(2400, 2640)]), vec![2500]);
    // 区間がちょうど 1 周期 (フレーム 10 と 11。 b = 2880 = a + T) なら、範囲は [2400, 2880) で、最後のサンプル
    // 2879 (0.5) は範囲の中、2880 (1.0) は外。
    let frames = voiced_100hz_frames(20, 10..=11);
    let pcm = weighted_pulses_of(4800, &[(2879, 0.5), (2880, 1.0)]);
    let marks = checked_marks(&pcm, &frames, &[(2400, 2880)]);
    assert_eq!(marks.first(), Some(&2879));
    assert_eq!(marks, vec![2879]);
}

/// `run_480_to_1440` の区間で、`pulses` を置いた PCM のマーク (有声の区間の中だけにあり、狭義に増えることも確かめる)。
fn run_marks(pulses: &[(usize, f32)]) -> Vec<u64> {
    checked_marks(&weighted_pulses(pulses), &run_480_to_1440(), &[(480, 1440)])
}

#[test]
fn m4a_the_mark_goes_to_the_best_correlation_and_not_to_the_highest_peak() {
    // 最初のマークは 481。 次は予測 961 で、範囲は 841 以上 1081 以下。 直前の窓 [481, 961) には 481 (1.0) と
    // 581 (0.9) があり、エネルギーは 1.81。 961 の窓 [961, 1441) には 961 (0.9) と 1061 (1.0) があり、間隔 100 が
    // そろうので、相関は (1.0 × 0.9 + 0.9 × 1.0) / 1.81 = 0.995。 いちばん高い山 1061 の窓は 1061 だけで、相関は
    // 1.0 / √1.81 = 0.743。 相関が最大の 961 に置く (山の高さが最大の 1061 には置かない)。
    assert_eq!(
        run_marks(&[(481, 1.0), (581, 0.9), (961, 0.9), (1061, 1.0)]),
        vec![481, 961]
    );
}

#[test]
fn m4b_equal_correlations_take_the_first_candidate() {
    // 直前の窓 [481, 961) は 481 (1.0) だけ。 1000 の窓 [1000, 1480) は 1000 (1.5) と 1020 (3.0) で、相関は
    // 1.5 / √11.25 = 0.447。 1020 の窓 [1020, 1500) は 1020 (3.0) と 1490 (6.0) で、相関は 3.0 / √45 = 0.447。
    // 45 = 4 × 11.25 なので 2 つの相関はビット単位で等しく、先頭の 1000 を採る。
    assert_eq!(
        run_marks(&[(481, 1.0), (1000, 1.5), (1020, 3.0), (1490, 6.0)]),
        vec![481, 1000]
    );
}

#[test]
fn m4c_a_silent_range_places_the_mark_at_the_prediction() {
    // 範囲 [841, 1081] のどの窓 [c, c + 480) にもパルスがなく、相関は 0 (最大が 0 以下) なので、予測 961 に置く。
    assert_eq!(run_marks(&[(481, 1.0)]), vec![481, 961]);
}

#[test]
fn m4c_a_tiny_positive_correlation_is_taken() {
    // 1050 (0.01) の窓は 1050 の 0.01 だけで、相関は 1.0 × 0.01 / √(1.0 × 0.0001) = 1.0 (0 より大きい) なので採る。
    assert_eq!(run_marks(&[(481, 1.0), (1050, 0.01)]), vec![481, 1050]);
}

#[test]
fn m4c_all_negative_correlations_place_the_mark_at_the_prediction() {
    // 841 以上 1081 以下のすべてが −0.5。 直前の窓 [481, 961) は 481 (1.0) と 841〜960 の −0.5 (120 サンプル) で、
    // エネルギーは 1 + 120 × 0.25 = 31。 候補 c (841 以上 1081 以下) の窓で、直前の窓の 841〜960 (位置 360 以上) に
    // 対応するサンプルは c + 360 以上 (1201 以上) で 0 なので、分子は位置 0 の 1.0 × (−0.5) = −0.5 だけで、
    // どの候補の相関も負 (−0.5 / √(31 × エネルギー))。 最大が 0 以下なので、予測 961 に置く (範囲の先頭の 841 には
    // 置かない)。
    let pulses: Vec<(usize, f32)> = std::iter::once((481, 1.0))
        .chain((841..=1081).map(|position| (position, -0.5)))
        .collect();
    assert_eq!(run_marks(&pulses), vec![481, 961]);
}

#[test]
fn m4f_the_low_end_of_the_range_is_taken_and_one_below_is_not() {
    // 直前の窓 [481, 961) は 481 と 482 と 840 と 841 (どれも 1.0) で、エネルギーは 4。 範囲は 841 以上 1081 以下。
    // 840 の窓 [840, 1320) は 840 と 841 で、相関は 2 / √(4 × 2) = 0.707 だが、範囲の外。 841 の窓 [841, 1321) は
    // 841 だけで、相関は 1 / √(4 × 1) = 0.5 で、範囲の中の最大 (ほかの窓にはパルスがない)。 次は予測 1321 (窓にパルスがなく、
    // 相関は 0)。
    assert_eq!(
        run_marks(&[(481, 1.0), (482, 1.0), (840, 1.0), (841, 1.0)]),
        vec![481, 841, 1321]
    );
}

#[test]
fn m4f_the_high_end_of_the_range_is_taken_and_one_above_is_not() {
    // 直前の窓 [481, 961) は 481 と 482 (1.0) で、エネルギーは 2。 範囲は 841 以上 1081 以下。 1082 の窓 [1082, 1562) は
    // 1082 と 1083 で、相関は 2 / √(2 × 2) = 1.0 だが、範囲の外。 1081 の窓 [1081, 1561) は 1082 (位置 1) と 1083
    // (位置 2) で、482 (位置 1) だけがそろい、相関は 1 / √(2 × 2) = 0.5 で、範囲の中の最大。
    assert_eq!(
        run_marks(&[(481, 1.0), (482, 1.0), (1082, 1.0), (1083, 1.0)]),
        vec![481, 1081]
    );
}

#[test]
fn m4f_the_last_sample_of_the_run_is_taken_and_the_run_end_is_not() {
    // 最初のマークは 900 (900 と 901 は同じ値で先頭)。 予測 1380 で、範囲は 1260 以上 1439 以下 (区間の中)。
    // 直前の窓 [900, 1380) は 900 と 901 で、エネルギーは 2。 1440 の窓は 1440 と 1441 で、相関は 1.0 だが区間の外。
    // 1439 の窓 [1439, 1919) は 1440 (位置 1) と 1441 (位置 2) で、901 (位置 1) だけがそろい、相関は 0.5。
    assert_eq!(
        run_marks(&[(900, 1.0), (901, 1.0), (1440, 1.0), (1441, 1.0)]),
        vec![900, 1439]
    );
}

/// フレーム 2 から 9 が有声で 100 Hz (周期 480) の、10 フレームの解析のフレームの値 (区間は PCM の終わり 2400 まで続く)。
fn run_480_to_the_end() -> AnalysisFrames {
    voiced_100hz_frames(10, 2..=9)
}

fn end_run_marks(pulses: &[(usize, f32)]) -> Vec<u64> {
    checked_marks(
        &weighted_pulses(pulses),
        &run_480_to_the_end(),
        &[(480, 2400)],
    )
}

#[test]
fn m4d_candidates_are_narrowed_to_windows_inside_the_pcm() {
    // 最初のマークは 959 (範囲 [480, 960) のただ 1 つのパルス)。 次は 1439 (予測。 窓 [959, 1439) の 959 と
    // そろう 1439 の相関は 1 / √2 = 0.707)。 その次は p = 1439、q = 1919、e = 2400 − 480 − 1919 = 1 で、候補は
    // 1918 以上 1920 以下 (c + 480 が PCM の長さ 2400 以下)。 1918 と 1919 の窓にはそろうパルスがなく相関は 0。
    // 1920 の窓 [1920, 2400) は 1920 (0.5) と 1921 (1.0) で、相関は 0.5 / √(2 × 1.25) = 0.316 なので 1920 を採る。
    // 絞らなければ、1917 (窓 [1917, 2397) の 1917、1920、1921 で、相関は 1 / √(2 × 2.25) = 0.471) か、窓が PCM の外に
    // はみ出す 1921 (c + 480 = 2401) を採りうる。
    assert_eq!(
        end_run_marks(&[
            (959, 1.0),
            (1439, 1.0),
            (1917, 1.0),
            (1920, 0.5),
            (1921, 1.0)
        ]),
        vec![959, 1439, 1920]
    );
}

#[test]
fn m4d_e_of_0_places_the_only_candidate() {
    // p = 1440、q = 1920、e = 2400 − 480 − 1920 = 0 で、候補は 1920 だけ (窓 [1920, 2400) にパルスはなく、相関は 0 なので
    // 予測 1920 に置く)。 1919 (2.0) は候補ではない。 そこまでは 480、960、1440 のパルスにそろう (相関 1、1、1 / √5)。
    assert_eq!(
        end_run_marks(&[(480, 1.0), (960, 1.0), (1440, 1.0), (1919, 2.0)]),
        vec![480, 960, 1440, 1920]
    );
}

#[test]
fn m4d_a_negative_e_places_the_mark_at_the_prediction() {
    // p = 1441、q = 1921、e = 2400 − 480 − 1921 = −1 (q の窓 [1921, 2401) が PCM の外にはみ出す)。 panic せず、
    // 予測 1921 に置く。 1900 (2.0) には置かない。
    assert_eq!(
        end_run_marks(&[(481, 1.0), (961, 1.0), (1441, 1.0), (1900, 2.0)]),
        vec![481, 961, 1441, 1921]
    );
}

#[test]
fn m4e_non_finite_samples_count_as_zero() {
    // 961 の窓 [961, 1441) は 961 (1.0) と、0 として扱う NaN (970)、+∞ (1000)、−∞ (1100)。 相関は 1.0 で、
    // 結果は [481, 961] (NaN で最大の選び方が崩れない)。
    assert_eq!(
        run_marks(&[
            (481, 1.0),
            (961, 1.0),
            (970, f32::NAN),
            (1000, f32::INFINITY),
            (1100, f32::NEG_INFINITY),
        ]),
        vec![481, 961]
    );
}

#[test]
fn m4e_a_non_finite_sample_in_the_windows_does_not_hide_the_best_candidate() {
    // 直前の窓 [481, 961) は 481 (1.0) だけ。 1000 (1.0) の窓 [1000, 1480) は、0 として扱う 1100 の有限でないサンプルを
    // 含むので、エネルギーは 1.0、相関は 1.0 / √(1.0 × 1.0) = 1.0。 範囲 [841, 1081] のどの候補の窓にも 1100 が入る
    // (c ≤ 1081 ≤ 1100 < c + 480)。 0 として扱わないと、エネルギーが NaN か ∞ になって相関が比べられず、予測 961 に
    // 落ちる。 よって結果は [481, 1000]。
    for non_finite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            run_marks(&[(481, 1.0), (1000, 1.0), (1100, non_finite)]),
            vec![481, 1000],
            "{non_finite}"
        );
    }
}

#[test]
fn m4d_the_low_end_of_the_narrowed_candidates_is_taken() {
    // 最初のマークは 959、次は 1439 (窓 [959, 1439) の 959 とそろう。 相関は 1 / √2 = 0.707)。 p = 1439、q = 1919、
    // e = 2400 − 480 − 1919 = 1 で、候補は 1918 以上 1920 以下。 直前の窓 [1439, 1919) は 1439 と 1918 で、エネルギーは 2。
    // 1918 の窓 [1918, 2398) は 1918 (1.0) だけで、相関は 1 / √(2 × 1) = 0.707。 1919 と 1920 の窓にはパルスがなく
    // 相関は 0。 よって下端の 1918 を採る。 その次の予測 2398 は e = 2400 − 480 − 2398 = −478 < 0 なので、予測に置く。
    assert_eq!(
        end_run_marks(&[(959, 1.0), (1439, 1.0), (1918, 1.0)]),
        vec![959, 1439, 1918, 2398]
    );
}
