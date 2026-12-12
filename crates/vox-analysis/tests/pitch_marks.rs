//! f046 のピッチマーク `estimate_pitch_marks` の検証 (P1〜P4): 精度の目標、有声の区間の端、キャンセル、
//! スレッドの数によらない結果。

mod common;

use common::RecordingProgress;
use vox_analysis::{
    AnalysisProgress, PITCH_MARK_METHOD_VERSION, Pyin, analyze_vocal, estimate_pitch_marks,
};
use vox_model::{AnalysisFrames, Cents, FrameClass};
use vox_testkit::{
    SynthNote, glide_cents, harmonic, noise, note_sequence, pulse_train, silence, vibrato_cents,
    voice,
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
    let mut pcm = vec![0.0_f32; 2400];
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
    // 上の端 (1081) は範囲の中。 外 (1082) は範囲の外で、範囲の中の最大 (1000) が選ばれる。
    assert_eq!(
        marks(&[(481, 1.0), (1000, 0.5), (1081, 1.0)]),
        vec![481, 1081]
    );
    assert_eq!(
        marks(&[(481, 1.0), (1000, 0.5), (1082, 1.0)]),
        vec![481, 1000]
    );
    // 区間の終わり (1440) をまたぐ範囲 (最初のマーク 900 の予測は 1380。 範囲は 1260 以上 1500 以下で、
    // 区間の中は 1439 まで): 1440 のパルスは選ばれず、1439 のパルスは選ばれる。
    assert_eq!(
        marks(&[(900, 1.0), (1300, 0.5), (1440, 1.0)]),
        vec![900, 1300]
    );
    assert_eq!(
        marks(&[(900, 1.0), (1300, 0.5), (1439, 1.0)]),
        vec![900, 1439]
    );
    // 下の端 (841) は範囲の中。 外 (840) は範囲の外で、範囲の中の最大 (900) が選ばれる。
    assert_eq!(
        marks(&[(481, 1.0), (841, 1.0), (900, 0.5)]),
        vec![481, 841, 1201]
    );
    assert_eq!(
        marks(&[(481, 1.0), (840, 1.0), (900, 0.5)]),
        vec![481, 900, 1260]
    );
}

#[test]
fn equal_values_take_the_first_position() {
    // 無音の PCM では、探す範囲の先頭が選ばれる: 480 から 480 未満、以後は予測 ± 120 の範囲の先頭。
    assert_eq!(
        marks_of(&vec![0.0_f32; 2400], &run_480_to_1440()),
        vec![480, 840, 1200]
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
fn the_method_version_is_1() {
    assert_eq!(PITCH_MARK_METHOD_VERSION, 1);
}
