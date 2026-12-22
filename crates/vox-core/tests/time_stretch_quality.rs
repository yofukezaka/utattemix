//! 時間伸縮 (`psola_stretch`) の音質テスト (f112 の検証項目 S1・S2・S3・S5)。
//!
//! 合成信号 (フォルマントを持つ母音) の中の 1 つの区間を `psola_stretch` で伸縮し、前後 100 ms の元の信号を
//! つないだ信号を、伸縮に使ったピッチマークに頼らない方法で測る (測定器は `common::quality`。
//! 測り方の詳細は `psola_quality.rs` のモジュールの文書)。 目標は合成信号の定義から求める。
//!
//! - F0: `Pyin` の F0 と、時間を伸ばした音高の曲線 (出力の時刻 t の音高 = 元の位置 `source_positions[t]` の音高
//!   + 移調量) の、伸縮した部分の端 50 ms を除いた範囲の誤差の中央値。
//! - 包絡: 倍音の振幅とスペクトル包絡の差 (全体の平均を除く)。 理想の復元の差を引いた上乗せで判定する。
//! - 継ぎ目: 伸縮した部分の前後の継ぎ目 (前は元の信号、後ろは `carry_out` を四捨五入したサンプル数だけ
//!   後ろへずらした元の信号) の前後 2 周期の 2 階差の絶対値の最大を、元の信号 (母音の中、端の 5 ms を除く) の
//!   2 階差の絶対値の最大と比べる。 位相が合わない継ぎ目は、波形の折れ曲がりが大きくなる。
//! - 移調の比: 製品では、移調した声が移調していない元のサンプルへ直接つながる所の比は常に 1 なので、比 ≠ 1 の条件は
//!   伸縮した部分の両端で 1 にして、内側で目標の比へ 40 ms で移る (`ratio_at`)。
//! - 各周期の端数のずれ: `cycle_ratios` の自己申告と、出力の波形の正規化自己相関で測った周期の、独立の 2 つで確かめる。

use std::f64::consts::PI;

use vox_dsp::{StretchInput, StretchOutput, psola_stretch};
use vox_testkit::{formant_voice, harmonic};

mod common;

use common::quality::{
    F0_LIMIT, RATE, Report, SEAM_LIMIT, cents_of, envelope_excess_limit, envelope_rms,
    f0_error_median, hz_of, ideal_envelope_rms, judged_frames, largest_of,
    largest_second_difference, measured_period, seam_ratio,
};

/// 伸縮した部分の前後につなぐ元の信号の長さ (100 ms)。
const CONTEXT: usize = 4_800;
/// 母音の始まりと終わりの上げ下げ (5 ms)。
const FADE: usize = 240;
/// 元の区間の始まり。 前の信号を `carry_in` だけ後ろへずらしても母音の中に収まるように、`CONTEXT` より後ろに置く。
/// 100・200・400 Hz の周期 (480・240・120) の倍数。
const START: usize = CONTEXT + 960;
/// 元の区間の後ろの余白。 `carry_out` (半周期以内) だけ後ろへずらした信号を `CONTEXT` 読むために足りる長さ。
const TAIL_SPARE: usize = 960;
/// 各周期の端数のずれの基準 (セント。 未満)。
const CYCLE_LIMIT_CENTS: f64 = 10.0;
/// 移調の比が 1 から目標へ移る (戻る) 長さ (40 ms。 50 ms 以下で、200 Hz の周期 240 の整数倍)。 製品では、移調した声が移調していない元のサンプルへ直接
/// つながる所の比は常に 1 なので、伸縮した部分の両端で比を 1 にして、内側で目標の比へ周波数の比で直線に移る。
/// 判定の範囲 (端 50 ms を除く) は、比が一定の部分に収まる。 40 ms にしたのは、`Pyin` が 50 ms で 1 オクターブ動く音を
/// 有声と判定せず、判定の最初のフレーム (移り終わりの 50 ms 後ろ) の窓が移る区間にかかるため。
const RAMP: usize = 1920;
/// 端数の独立の確認に使う窓の長さの下限 (40 ms)。 整数の位置に置く丸めの揺れ (1 周期あたり最大 1 サンプル) は
/// 平均が 0 なので、数十 ms で聞こえる音高を測る。
const MEASURE_WINDOW: f64 = 1_920.0;

/// 出力のサンプル位置 `position` の移調の比。 両端で 1、`RAMP` サンプルかけて `target` へ移り、内側は `target`。
fn ratio_at(position: f64, out_len: usize, target: f64) -> f64 {
    let last = (out_len - 1) as f64;
    let position = position.clamp(0.0, last);
    1.0 + (target - 1.0) * (position.min(last - position) / RAMP as f64).min(1.0)
}

fn ratio_profile(out_len: usize, target: f64) -> Vec<f64> {
    (0..out_len)
        .map(|index| ratio_at(index as f64, out_len, target))
        .collect()
}

/// 出力の周期の数 (比の積分 ÷ 元の周期)。 周波数の比 r の 1 サンプルは 1/周期 × r 周期。
/// 一定の比 `r` で `RAMP` かけて移るなら `((out_len − 2 RAMP) r + RAMP (1 + r)) / P`。
fn cycle_count(out_len: usize, target: f64, period: f64) -> f64 {
    ratio_profile(out_len, target).iter().sum::<f64>() / period
}

/// 合成する母音の音高の種類。
#[derive(Clone, Copy, Debug)]
enum Pitch {
    /// 一定の音高 (Hz)。
    Steady(f64),
    /// 220 Hz を中心にした、5.5 Hz・±50 セントのビブラート。
    Vibrato,
}

impl Pitch {
    /// 音源の時刻 `time` (サンプル。 小数でよい) の瞬時の音高 (セント)。
    fn cents(self, time: f64) -> f64 {
        match self {
            Pitch::Steady(hz) => cents_of(hz),
            Pitch::Vibrato => {
                cents_of(220.0) + 50.0 * (2.0 * PI * 5.5 * time / f64::from(RATE)).sin()
            }
        }
    }

    /// 信号の中心の音高 (Hz)。
    fn center_hz(self) -> f64 {
        match self {
            Pitch::Steady(hz) => hz,
            Pitch::Vibrato => 220.0,
        }
    }

    /// 中心の音高の周期 (サンプル)。
    fn period(self) -> f64 {
        f64::from(RATE) / self.center_hz()
    }

    /// 移調量 `shift` セントの理想の復元の差 (dB)。 ビブラートは、中心の −50〜+50 セントを 5 セント刻みにした
    /// 21 個の音高の最大。
    fn ideal_envelope_rms(self, shift: f64) -> f64 {
        match self {
            Pitch::Steady(hz) => ideal_envelope_rms(hz, shift),
            Pitch::Vibrato => (-10..=10)
                .map(|step| {
                    ideal_envelope_rms(hz_of(cents_of(220.0) + f64::from(step) * 5.0), shift)
                })
                .fold(0.0_f64, f64::max),
        }
    }
}

/// 母音の中の、伸縮する区間 `START..START + region_len`。
struct Source {
    pitch: Pitch,
    samples: Vec<f32>,
    /// 母音の中のピッチマークの正解。
    marks: Vec<usize>,
    region_len: usize,
}

impl Source {
    fn end(&self) -> usize {
        START + self.region_len
    }

    /// 元の信号の 2 階差の絶対値の最大 (母音の中、端の 5 ms を除く)。
    fn second_difference(&self) -> f32 {
        largest_second_difference(&self.samples[FADE..self.samples.len() - FADE])
    }
}

fn vowel_length(region_len: usize) -> usize {
    START + region_len + CONTEXT + TAIL_SPARE
}

fn fade(length: usize) -> impl Fn(usize) -> f64 {
    move |index| (index.min(length - index) as f64 / FADE as f64).min(1.0)
}

/// フォルマントを持つ母音 (`formant_voice`)。
fn source(pitch: Pitch, region_len: usize) -> Source {
    let length = vowel_length(region_len);
    let voice = formant_voice(RATE, length, |i| pitch.cents(i as f64), fade(length));
    let marks = match pitch {
        Pitch::Steady(hz) => {
            let period = (f64::from(RATE) / hz) as usize;
            (0..length).step_by(period).collect()
        }
        Pitch::Vibrato => crossing_marks(length, |i| pitch.cents(i as f64)),
    };
    Source {
        pitch,
        samples: voice.samples,
        marks,
        region_len,
    }
}

/// 合成の定義 (基本の位相の足し合わせ) から求めた、基本の位相が 2π の倍数になる時刻に最も近いサンプル。
/// `formant_voice` の `cycle_starts` は、位相が 2π の倍数を越えた最初のサンプル (真の時刻より最大 1 サンプル後ろ) で、
/// 周期の整数でない音では、最大 1 サンプルのずれが継ぎ目の 2 階差に大きく出る。 ピッチマークの正解は丸めて求める。
fn crossing_marks(length: usize, pitch_cents: impl Fn(usize) -> f64) -> Vec<usize> {
    let mut marks = vec![0];
    let mut phase = 0.0_f64;
    let mut turns = 1.0_f64;
    for i in 0..length {
        let next = phase + 2.0 * PI * hz_of(pitch_cents(i)) / f64::from(RATE);
        while next >= 2.0 * PI * turns {
            let fraction = (2.0 * PI * turns - phase) / (next - phase);
            marks.push((i as f64 + fraction).round() as usize);
            turns += 1.0;
        }
        phase = next;
    }
    marks.retain(|&mark| mark < length);
    marks
}

/// `psola_stretch` の出力のサンプルと `cycle_ratios`、`carry_out` がすべて有限であること。
fn assert_finite(label: &str, output: &StretchOutput) {
    assert!(
        output.samples.iter().all(|sample| sample.is_finite()),
        "[{label}] 出力に有限でない値がある"
    );
    assert!(
        output.cycle_ratios.iter().all(|ratio| ratio.is_finite()),
        "[{label}] cycle_ratios に有限でない値がある"
    );
    assert!(
        output.carry_out.is_finite(),
        "[{label}] carry_out が有限でない"
    );
}

/// 周期ごとの補正の絶対値の最大 (セント)。 NaN があれば NaN。
fn largest_correction_cents(output: &StretchOutput) -> f64 {
    largest_of(
        output
            .cycle_ratios
            .iter()
            .map(|ratio| (1200.0 * ratio.log2()).abs()),
    )
}

/// 伸縮した部分に、前後の元の信号をつないだ信号。
struct Joined {
    samples: Vec<f32>,
    out_len: usize,
    output: StretchOutput,
}

impl Joined {
    /// 前の継ぎ目 (伸縮した部分の始まり) の位置。
    fn front_seam(&self) -> usize {
        CONTEXT
    }

    /// 後ろの継ぎ目 (伸縮した部分の終わり) の位置。
    fn back_seam(&self) -> usize {
        CONTEXT + self.out_len
    }
}

/// 元の区間を `out_len` サンプルに、移調の比 `target_ratio` (両端は 1。 `ratio_at`) で伸縮し、前後をつなぐ。
///
/// - 前: 元の信号の `START` の前 `CONTEXT` サンプルを、`carry_in` を四捨五入したサンプル数だけ後ろへずらして続ける
///   (`carry_in` が 0 なら、そのままの元の信号)
/// - 後ろ: 元の信号の区間の終わりから `CONTEXT` サンプルを、`carry_out` を四捨五入したサンプル数だけ後ろへずらして続ける
fn stretch_joined(source: &Source, out_len: usize, target_ratio: f64, carry_in: f64) -> Joined {
    let ratio = out_len as f64 / source.region_len as f64;
    let positions: Vec<f64> = (0..out_len)
        .map(|i| START as f64 + i as f64 / ratio)
        .collect();
    let ratios = ratio_profile(out_len, target_ratio);
    let output = psola_stretch(&StretchInput {
        signal: &source.samples,
        marks: &source.marks,
        source_positions: &positions,
        ratios: &ratios,
        carry_in,
    });
    assert_finite("stretch_joined", &output);
    assert_eq!(output.samples.len(), out_len);
    let delay_in = carry_in.round() as usize;
    let delay_out = output.carry_out.round() as i64;
    let back = (source.end() as i64 - delay_out) as usize;
    let mut samples = source.samples[START - CONTEXT - delay_in..START - delay_in].to_vec();
    samples.extend_from_slice(&output.samples);
    samples.extend_from_slice(&source.samples[back..back + CONTEXT]);
    assert_eq!(samples.len(), CONTEXT + out_len + CONTEXT);
    Joined {
        samples,
        out_len,
        output,
    }
}

/// 条件 1 つ。
struct Case {
    label: String,
    pitch: Pitch,
    region_len: usize,
    out_len: usize,
    pitch_ratio: f64,
}

/// 判定の種類。
#[derive(Clone, Copy, PartialEq)]
enum Judge {
    /// f112 の基準。 包絡の基準の段は移調後の音高で決め、継ぎ目を測る。
    Plain,
    /// f159 の基準 (下げた声。 P5 (a)・(b))。 包絡の基準の段は元の音高で決め、音量の差を測る。 倍率で波形が大きくなるので、
    /// 継ぎ目 (元の信号の 2 階差との比) は測らない。
    Downshift,
}

/// 音量の差の基準 (dB)。
const VOLUME_LIMIT_DB: f64 = 1.5;

fn rms_of(samples: &[f32]) -> f64 {
    (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

/// 下げた声の音量の差 (dB)。 伸縮した部分の出力全体の RMS を、元の区間全体の RMS と比べる。 どちらも、元の音へつなぐ
/// 移調の比の移り (両端の `RAMP`) を除き、周期の整数倍の長さで測る。
fn volume_difference_db(source: &Source, joined: &Joined, pitch_ratio: f64) -> f64 {
    let out_period = source.pitch.period() / pitch_ratio;
    let available = joined.out_len - 2 * RAMP;
    let measured = ((available as f64 / out_period).floor() * out_period).round() as usize;
    assert!(measured > 0, "測る長さがない");
    let output = &joined.output.samples[RAMP..RAMP + measured];
    let period = source.pitch.period();
    let reference = ((source.region_len as f64 / period).floor() * period).round() as usize;
    20.0 * (rms_of(output) / rms_of(&source.samples[START..START + reference])).log10()
}

/// 周期の数 (`cycle_count`) が整数に最も近くなる出力の長さ (`approx` 以上、移調後の 2 周期の範囲)。
fn matching_out_len(approx: usize, pitch_ratio: f64, period: f64) -> usize {
    let distance = |out_len: usize| {
        let cycles = cycle_count(out_len, pitch_ratio, period);
        (cycles - cycles.round()).abs()
    };
    let range = (approx..approx + (2.0 * period / pitch_ratio).ceil() as usize).collect::<Vec<_>>();
    range
        .into_iter()
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .expect("探す範囲は空でない")
}

/// 周期の数の端数が 0.37 に最も近くなる出力の長さ (`approx` 以上、移調後の 2 周期の範囲)。
fn fraction_out_len(approx: usize, pitch_ratio: f64, period: f64) -> usize {
    let distance =
        |out_len: usize| (cycle_count(out_len, pitch_ratio, period).fract() - 0.37).abs();
    let range = (approx..approx + (2.0 * period / pitch_ratio).ceil() as usize).collect::<Vec<_>>();
    range
        .into_iter()
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .expect("探す範囲は空でない")
}

/// 伸縮した部分 (`out_len` サンプル) の目標の音高 (出力の時刻 → セント)。 時刻は前の `CONTEXT` を含む。
/// 出力の時刻 t の音高は、元の位置 `START + t × (元の長さ / 出力の長さ)` の音高 + 入力に渡した比の形 (`ratio_at`。
/// 移る区間を含む) の移調量。
fn target_of(case: &Case) -> impl Fn(f64) -> f64 + use<> {
    let (pitch, region_len) = (case.pitch, case.region_len as f64);
    let (out_len, target) = (case.out_len, case.pitch_ratio);
    move |time: f64| {
        let local = (time - CONTEXT as f64).clamp(0.0, out_len as f64 - 1.0);
        let shift = 1200.0 * ratio_at(local, out_len, target).log2();
        pitch.cents(START as f64 + local * region_len / out_len as f64) + shift
    }
}

/// 条件 `case` の F0 (`check_f0` のとき)・包絡を測る。 `Judge::Plain` は 2 つの継ぎ目も、`Judge::Downshift` は音量の差も測る。
fn check_case(report: &mut Report, case: &Case, check_f0: bool, judge: Judge) {
    let source = source(case.pitch, case.region_len);
    let joined = stretch_joined(&source, case.out_len, case.pitch_ratio, 0.0);
    let label = &case.label;
    println!(
        "[{label}] carry_out {:.3}, 周期の数 {}",
        joined.output.carry_out,
        joined.output.cycle_ratios.len()
    );
    let target = target_of(case);
    if check_f0 {
        let frames = judged_frames(joined.samples.len(), CONTEXT, CONTEXT + case.out_len);
        assert!(
            frames.len() >= 10,
            "[{label}] 判定のフレーム {}",
            frames.len()
        );
        let f0 = f0_error_median(&joined.samples, &target, &frames);
        report.check(
            &format!("[{label}] F0 の誤差の中央値"),
            f0,
            F0_LIMIT,
            "セント",
        );
    }
    let after = envelope_rms(&joined.samples, &target, CONTEXT, CONTEXT + case.out_len);
    let shift = 1200.0 * case.pitch_ratio.log2();
    report.check_excess(
        &format!("[{label}] 包絡"),
        after,
        case.pitch.ideal_envelope_rms(shift),
        envelope_limit(case, judge),
    );
    match judge {
        Judge::Plain => check_seams(report, &source, &joined, case),
        Judge::Downshift => check_volume(report, &source, &joined, case),
    }
}

/// 包絡の差の上乗せの基準。 `Plain` は移調後の音高の段、`Downshift` は元の音高の段。
fn envelope_limit(case: &Case, judge: Judge) -> f64 {
    let hz = match judge {
        Judge::Plain => case.pitch.center_hz() * case.pitch_ratio,
        Judge::Downshift => case.pitch.center_hz(),
    };
    envelope_excess_limit(hz)
}

/// 下げた声の音量の差が、基準 (1.5 dB) 以内であること。
fn check_volume(report: &mut Report, source: &Source, joined: &Joined, case: &Case) {
    let difference = volume_difference_db(source, joined, case.pitch_ratio);
    report.check(
        &format!("[{}] 音量の差の大きさ", case.label),
        difference.abs(),
        VOLUME_LIMIT_DB,
        "dB",
    );
}

/// 移調の比が 1 のとき、伸縮した部分全体の 2 階差の最大が、元の信号の 1.1 倍以下であること (区間の内側の
/// クリックを捕まえる)。 比 ≠ 1 の出力は、パルスの形が元と違うので当てない。
fn check_interior(report: &mut Report, source: &Source, joined: &Joined, label: &str) {
    let ratio = f64::from(largest_second_difference(&joined.output.samples))
        / f64::from(source.second_difference());
    report.check(
        &format!("[{label}] 伸縮した部分全体の 2 階差の最大 (元の信号の倍率)"),
        ratio,
        SEAM_LIMIT,
        "倍",
    );
}

/// 前後の継ぎ目の指標を、基準 (1.1 倍) と比べる。
fn check_seams(report: &mut Report, source: &Source, joined: &Joined, case: &Case) {
    // 継ぎ目の比は 1 なので、前後 2 周期は元の周期
    let half_width = (2.0 * source.pitch.period()).ceil() as usize;
    let original = source.second_difference();
    if case.pitch_ratio == 1.0 {
        check_interior(report, source, joined, &case.label);
    }
    for (name, seam) in [
        ("前の継ぎ目", joined.front_seam()),
        ("後ろの継ぎ目", joined.back_seam()),
    ] {
        report.check(
            &format!("[{}] {name} (元の信号の 2 階差の最大の倍率)", case.label),
            seam_ratio(&joined.samples, seam, half_width, original),
            SEAM_LIMIT,
            "倍",
        );
    }
}

/// 継ぎ目の指標の確かめ: 切らずにつないだ元の信号は 1 倍以下、半周期ずらしてつないだ信号は基準を超える。
/// 周期の測定の確かめ: 変換しない信号の周期を 1 セント以内で測れる。
#[test]
fn the_measurements_recover_the_truth_of_unconverted_signals() {
    for pitch in [
        Pitch::Steady(100.0),
        Pitch::Steady(200.0),
        Pitch::Steady(400.0),
        Pitch::Vibrato,
    ] {
        let source = source(pitch, 48_000);
        let half_width = (2.0 * pitch.period()).ceil() as usize;
        let original = source.second_difference();
        let smooth = seam_ratio(&source.samples, START, half_width, original);
        assert!(smooth <= 1.0 + 1e-6, "{pitch:?}: 切らない信号 {smooth}");
        let half_period = (pitch.period() / 2.0).round() as usize;
        let mut broken = source.samples[..START].to_vec();
        broken.extend_from_slice(&source.samples[START + half_period..]);
        let seam = seam_ratio(&broken, START, half_width, original);
        assert!(
            seam > SEAM_LIMIT * 2.0,
            "{pitch:?}: 半周期ずらした信号 {seam}"
        );
    }
    for (hz, period) in [
        (100.0, 480.0),
        (200.0, 240.0),
        (400.0, 120.0),
        (300.0, 160.0),
    ] {
        let samples = harmonic(RATE, hz, 10, 0.3, 24_000);
        let measured = measured_period(&samples, 2_400, period, (2.0 * period).round() as usize);
        let error = (1200.0 * (measured / period).log2()).abs();
        assert!(
            error < 1.0,
            "{hz} Hz: 周期 {measured} (正解 {period}) 誤差 {error} セント"
        );
    }
}

/// 測定の最大値は、NaN を無視せず NaN を返す (NaN の出力が判定を黙って通らない)。
#[test]
fn the_maximum_measurements_propagate_nan() {
    assert!(largest_of([1.0, f64::NAN, 0.5].into_iter()).is_nan());
    assert!(largest_of([f64::NAN, 1.0].into_iter()).is_nan());
    assert_eq!(largest_of([1.0, 3.0, 0.5].into_iter()), 3.0);
    assert!(largest_second_difference(&[0.0, 0.1, f32::NAN, 0.2, 0.3]).is_nan());
    assert!((largest_second_difference(&[0.0, 0.5, 0.0]) - 1.0).abs() < 1e-6);
}

/// S1: 一定の音高 (100・200・400 Hz) の 1.0 秒 (周期の整数倍) を比 0.5・1.0・2.0、100 ms を比 2.0 で伸縮し、
/// ビブラート (220 Hz) の 1.0 秒を比 0.5・2.0 で伸縮する。 F0 の誤差の中央値 5 セント以下、包絡の差の上乗せ
/// (100・200 Hz とビブラートは 1.5 dB、400 Hz は 5.5 dB) 以下、継ぎ目 1.1 倍以下。
#[test]
fn stretch_only_meets_the_limits() {
    let mut report = Report::default();
    for hz in [100.0, 200.0, 400.0] {
        for (region_len, ratio) in [(48_000, 0.5), (48_000, 1.0), (48_000, 2.0), (4_800, 2.0)] {
            let case = Case {
                label: format!("S1 {hz} Hz 元 {region_len} 比 {ratio}"),
                pitch: Pitch::Steady(hz),
                region_len,
                out_len: (region_len as f64 * ratio) as usize,
                pitch_ratio: 1.0,
            };
            check_case(&mut report, &case, true, Judge::Plain);
        }
    }
    for ratio in [0.5, 2.0] {
        let case = Case {
            label: format!("S1 ビブラート 比 {ratio}"),
            pitch: Pitch::Vibrato,
            region_len: 48_000,
            out_len: (48_000.0 * ratio) as usize,
            pitch_ratio: 1.0,
        };
        check_case(&mut report, &case, true, Judge::Plain);
    }
    report.finish();
}

/// S2: 200 Hz の 1.0 秒を、長さの比 0.5・2.0 × 移調の比 0.5・2.0 (−1200・+1200 セント) の 4 通りで伸縮する。
/// 移調の比は、伸縮した部分の両端で 1、内側で目標の比 (両端から 40 ms で周波数の比が直線に移る。 `ratio_at`)。
/// S1 と同じ 3 つの基準 (包絡の基準の段は移調後の音高で決める)。 目標の音高は、移る区間を含めて入力に渡した比の形から求める。
#[test]
fn stretch_with_shift_meets_the_limits() {
    let mut report = Report::default();
    for length_ratio in [0.5, 2.0] {
        for pitch_ratio in [0.5, 2.0] {
            let case = Case {
                label: format!("S2 200 Hz 長さ {length_ratio} 移調 {pitch_ratio}"),
                pitch: Pitch::Steady(200.0),
                region_len: 48_000,
                out_len: (48_000.0 * length_ratio) as usize,
                pitch_ratio,
            };
            // 周期が合う条件: 周期の数が整数 (比 2.0 は (out_len − 3840) / 120 + 24、比 0.5 は (out_len − 3840) / 480 + 12)
            let cycles = cycle_count(case.out_len, pitch_ratio, 240.0);
            assert!(
                (cycles - cycles.round()).abs() < 0.01,
                "[{}] 周期の数 {cycles}",
                case.label
            );
            check_case(&mut report, &case, true, Judge::Plain);
        }
    }
    report.finish();
}

/// S3: 出力の長さを、(移調後の) 周期の整数倍 + 0.37 周期にして伸縮する (200・400 Hz、長い区間 1.0 秒と短い区間
/// 100 ms、移調の比 1.0・1.5)。 各周期のずれが `cycle_ratios` でも、出力の波形の自己相関で測った周期でも
/// 10 セント未満 (自己相関は 40 ms 以上の窓を 1 周期ずつ進め、比が一定の部分のすべての周期を測る) で、
/// `carry_out` は半周期以内。 移調の比は S2 と同じ形 (両端で 1)。 `carry_out` を反映して後ろをつないだ信号が、包絡と継ぎ目の基準を
/// 満たす (F0 の中央値の基準は当てない)。
#[test]
fn fraction_meets_the_limits() {
    let mut report = Report::default();
    // 出力の長さ (周期の数が整数 + 0.37 になる長さ。 長い区間は元とほぼ同じ長さ、短い区間は 2 倍の長さで、
    // 比が一定の部分を確保する)。 周期の数が整数 + 0.37 であることは、下の `assert!` が比の積分で確かめる
    let lengths = [
        (200.0, 48_000_usize, 1.0, 48_089_usize),
        (200.0, 48_000, 1.5, 48_059),
        (200.0, 4_800, 1.0, 9_689),
        (200.0, 4_800, 1.5, 9_659),
        (400.0, 48_000, 1.0, 48_044),
        (400.0, 48_000, 1.5, 48_030),
        (400.0, 4_800, 1.0, 9_644),
        (400.0, 4_800, 1.5, 9_630),
    ];
    for (hz, region_len, pitch_ratio, out_len) in lengths {
        let period = f64::from(RATE) / hz;
        let out_period = period / pitch_ratio;
        let fraction = cycle_count(out_len, pitch_ratio, period).fract();
        assert!(
            (fraction - 0.37).abs() < 0.02,
            "出力 {out_len} の周期の端数 {fraction}"
        );
        let case = Case {
            label: format!("S3 {hz} Hz 元 {region_len} 出力 {out_len} 移調 {pitch_ratio}"),
            pitch: Pitch::Steady(hz),
            region_len,
            out_len,
            pitch_ratio,
        };
        check_fraction(&mut report, &case, period, out_period, Judge::Plain);
    }
    report.finish();
}

fn check_fraction(report: &mut Report, case: &Case, period: f64, out_period: f64, judge: Judge) {
    let label = &case.label;
    let Pitch::Steady(hz) = case.pitch else {
        unreachable!("S3 は一定の音高だけ")
    };
    // 独立の確認 (倍音 10 個の合成音の出力を自己相関で測る) と、自己申告 (`cycle_ratios`)
    let length = vowel_length(case.region_len);
    let tone = harmonic(RATE, hz, 10, 0.3, length);
    let marks: Vec<usize> = (0..length).step_by(period as usize).collect();
    let positions: Vec<f64> = (0..case.out_len)
        .map(|i| START as f64 + i as f64 * case.region_len as f64 / case.out_len as f64)
        .collect();
    let output = psola_stretch(&StretchInput {
        signal: &tone,
        marks: &marks,
        source_positions: &positions,
        ratios: &ratio_profile(case.out_len, case.pitch_ratio),
        carry_in: 0.0,
    });
    assert_finite(label, &output);
    let reported = largest_correction_cents(&output);
    report.check_below(
        &format!("[{label}] cycle_ratios の各周期のずれの最大"),
        reported,
        CYCLE_LIMIT_CENTS,
        "セント",
    );
    report.check(
        &format!(
            "[{label}] harmonic の carry_out (半周期 {} 以内)",
            period / 2.0
        ),
        output.carry_out.abs(),
        period / 2.0,
        "サンプル",
    );
    // 比が一定の部分 (`RAMP` から `out_len − RAMP`) のすべての周期を、40 ms 以上の窓を 1 周期ずつ進めて測る
    let step = out_period.round() as usize;
    let high = (out_period * 1.2).ceil() as usize;
    let deviations = |window: usize| -> Vec<f64> {
        (RAMP..=(case.out_len - RAMP).saturating_sub(window + high))
            .step_by(step)
            .map(|start| {
                (1200.0
                    * (measured_period(&output.samples, start, out_period, window) / out_period)
                        .log2())
                .abs()
            })
            .collect()
    };
    let window = ((MEASURE_WINDOW / out_period).ceil() * out_period).round() as usize;
    let measured = deviations(window);
    assert!(
        !measured.is_empty(),
        "[{label}] 自己相関で測った窓が 0 個 (窓 {window})"
    );
    let two_periods = deviations((2.0 * out_period).round() as usize);
    println!(
        "[{label}] 窓 {window} サンプルで {} 個、参考: 2 周期の窓の最大 {:.3} セント ({} 個)",
        measured.len(),
        largest_of(two_periods.iter().copied()),
        two_periods.len()
    );
    report.check_below(
        &format!("[{label}] 自己相関で測った周期のずれの最大 (窓 {window})"),
        largest_of(measured.iter().copied()),
        CYCLE_LIMIT_CENTS,
        "セント",
    );
    // 端数の吸収が実際に働いている (合成音の出力)
    check_absorption(report, &format!("{label} harmonic"), case, hz, &output);
    // 母音: `carry_out` を反映して後ろをつないだ信号の包絡と継ぎ目
    let source = source(case.pitch, case.region_len);
    let joined = stretch_joined(&source, case.out_len, case.pitch_ratio, 0.0);
    println!(
        "[{label}] 母音の carry_out {:.3}、周期の補正の最大 {:.3} セント",
        joined.output.carry_out,
        largest_correction_cents(&joined.output)
    );
    check_absorption(report, &format!("{label} 母音"), case, hz, &joined.output);
    report.check(
        &format!("[{label}] 母音の carry_out (半周期以内)"),
        joined.output.carry_out.abs(),
        period / 2.0,
        "サンプル",
    );
    let target = target_of(case);
    let after = envelope_rms(&joined.samples, &target, CONTEXT, CONTEXT + case.out_len);
    report.check_excess(
        &format!("[{label}] 包絡"),
        after,
        case.pitch
            .ideal_envelope_rms(1200.0 * case.pitch_ratio.log2()),
        envelope_limit(case, judge),
    );
    match judge {
        Judge::Plain => check_seams(report, &source, &joined, case),
        Judge::Downshift => check_volume(report, &source, &joined, case),
    }
}

/// 端数 (0.37 周期) の吸収が実際に働いていること。 吸収を外す (補正を常に 0 にする) と、`carry_out` が端数の
/// 0.37 周期 (200 Hz は 88.8 サンプル、400 Hz は 44.4 サンプル) 近くに残るので、下の条件を満たさない。
///
/// - 長い区間 (1.0 秒): 吸収しきって `carry_out` が 0
/// - 短い区間 (100 ms): `|carry_out|` が元の 0.37 周期より小さい。 吸収しきれない (`carry_out` ≠ 0) ときは、
///   補正が上限 (8 セント) まで使われている (7.9 セント以上)
fn check_absorption(
    report: &mut Report,
    label: &str,
    case: &Case,
    hz: f64,
    output: &StretchOutput,
) {
    if case.region_len >= 48_000 {
        report.check(
            &format!("[{label}] 長い区間の carry_out (0)"),
            output.carry_out.abs(),
            0.0,
            "サンプル",
        );
        return;
    }
    // 元の 0.37 周期。 `carry_out` は元のマークの半周期に収められるので、移調後の周期ではなく元の周期で測る
    let fraction_samples = 0.37 * f64::from(RATE) / hz;
    report.check_below(
        &format!("[{label}] 短い区間の carry_out (0.37 周期 {fraction_samples} サンプル未満)"),
        output.carry_out.abs(),
        fraction_samples,
        "サンプル",
    );
    if output.carry_out != 0.0 {
        let largest = largest_correction_cents(output);
        report.check(
            &format!("[{label}] 吸収しきれないときの補正の最大 (8 セント近く)"),
            // 7.9 セント以上であること: 上限との差が 0.1 セント以下
            8.0 - largest,
            0.1,
            "セント (8 − 補正)",
        );
    }
}

/// P5 (a): 時間と音高を両方変えた音符 (縮める・同じ長さ・伸ばす × 下げる量) で、周期が合う条件の基準を満たす。
/// F0 の誤差の中央値 5 セント以下 (P1。 目標が 55 Hz 以上のもの)、包絡の差の上乗せ (P3。 基準の段は元の音高で決める)、
/// 音量の差 1.5 dB 以内 (P4)。 元の音高 100・200・240・400 Hz (220 Hz の境の前後は 200・240 Hz)、下げる量は
/// 上乗せが一部だけ掛かる −100 セントと、全量になる −300 セントの前後 (−299・−300・−301)、−700・−1100・−1200 セント。 元の長さ 0.5 秒を、0.5・1・2 倍にする
/// (出力の長さは、周期の数が整数になる近くの値)。
#[test]
fn downshift_with_stretch_meets_the_limits_when_cycles_match() {
    let mut report = Report::default();
    for hz in [100.0, 200.0, 240.0, 400.0] {
        for shift in [-100.0_f64, -299.0, -300.0, -301.0, -700.0, -1100.0, -1200.0] {
            let pitch_ratio = (shift / 1200.0).exp2();
            for length_ratio in [0.5, 1.0, 2.0] {
                let region_len = 24_000;
                let period = f64::from(RATE) / hz;
                let out_len = matching_out_len(
                    (region_len as f64 * length_ratio) as usize,
                    pitch_ratio,
                    period,
                );
                let cycles = cycle_count(out_len, pitch_ratio, period);
                let case = Case {
                    label: format!("P5a {hz} Hz {shift:+} 長さ {length_ratio}"),
                    pitch: Pitch::Steady(hz),
                    region_len,
                    out_len,
                    pitch_ratio,
                };
                assert!(
                    (cycles - cycles.round()).abs() < 0.01,
                    "[{}] 周期の数 {cycles}",
                    case.label
                );
                check_case(
                    &mut report,
                    &case,
                    hz * pitch_ratio >= 55.0,
                    Judge::Downshift,
                );
            }
        }
    }
    report.finish();
}

/// P5 (b): ビブラート (220 Hz を中心とする、元の音高の段の境) の下げた声。 周期の数が整数にならない (端数が残る) ので、
/// F0 の誤差の中央値の基準は当てない。 端数の吸収が音高を最大 8 セント動かすためである (f112 の `### 品質テスト`
/// と同じ分け方)。 包絡の差の上乗せ・音量の差・周期ごとのずれ (10 セント未満) を測る。
#[test]
fn a_vibrato_downshift_with_stretch_meets_the_limits() {
    let mut report = Report::default();
    for shift in [-100.0_f64, -300.0, -700.0, -1200.0] {
        let pitch_ratio = (shift / 1200.0).exp2();
        for length_ratio in [0.5, 1.0, 2.0] {
            let case = Case {
                label: format!("P5b ビブラート {shift:+} 長さ {length_ratio}"),
                pitch: Pitch::Vibrato,
                region_len: 24_000,
                out_len: (24_000.0 * length_ratio) as usize,
                pitch_ratio,
            };
            check_case(&mut report, &case, false, Judge::Downshift);
            let joined = stretch_joined(
                &source(case.pitch, case.region_len),
                case.out_len,
                pitch_ratio,
                0.0,
            );
            report.check_below(
                &format!("[{}] cycle_ratios の各周期のずれの最大", case.label),
                largest_correction_cents(&joined.output),
                CYCLE_LIMIT_CENTS,
                "セント",
            );
        }
    }
    report.finish();
}

/// ビブラートの下げた声で、端数の吸収の補正の最大 (セント) が最も小さくなる出力の長さ (`approx` から移調後の
/// 4 周期の範囲を探す) と、そのときの補正の最大。
fn least_absorbed_out_len(source: &Source, approx: usize, pitch_ratio: f64) -> (usize, f64) {
    let range = approx..approx + (4.0 * source.pitch.period() / pitch_ratio).ceil() as usize;
    range
        .map(|out_len| {
            let joined = stretch_joined(source, out_len, pitch_ratio, 0.0);
            (out_len, largest_correction_cents(&joined.output))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("探す範囲は空でない")
}

/// P5 (b) のビブラートの裏付け: 端数の吸収の補正の最大をほぼ 0 (1 セント未満) にする長さでは、F0 の誤差の中央値が
/// 5 セント以下になる。 吸収が、`a_vibrato_downshift_with_stretch_meets_the_limits` で F0 の基準を当てない理由であること
/// の確かめ。 長さは `24000 × 長さの比` から移調後の周期の 4 つ分の範囲で探す。
///
/// 吸収があるとき (長さ `24000 × 長さの比`) の補正の最大 (セント) と F0 の誤差の中央値 (セント)、吸収がないとき
/// (探した長さ) の F0 の誤差の中央値 (セント):
///
/// | 移調 | 長さの比 | 補正の最大 | F0 (吸収あり) | 探した長さ | F0 (吸収なし) |
/// | --- | --- | --- | --- | --- | --- |
/// | −300 | 0.5 | 8.000 | 9.636 | 12103 | 3.310 |
/// | −300 | 1 | 2.149 | 2.162 | 24031 | 1.134 |
/// | −300 | 2 | 4.280 | 3.934 | 48141 | 0.995 |
/// | −700 | 0.5 | 8.000 | 6.949 | 12151 | 4.502 |
/// | −700 | 1 | 5.881 | 6.481 | 24225 | 1.866 |
/// | −700 | 2 | 2.799 | 2.643 | 48080 | 1.168 |
/// | −1200 | 0.5 | 7.971 | 9.715 | 12073 | 3.803 |
/// | −1200 | 1 | 8.000 | 9.050 | 24287 | 3.421 |
/// | −1200 | 2 | 6.003 | 5.811 | 48275 | 1.406 |
///
/// 補正の上限は 8 セントだが、F0 の誤差の中央値が 9.7 セントになるのは、吸収がなくても残る誤差 (上の表で 1〜4.5 セント。
/// ビブラートを `Pyin` で測る誤差と、整数の位置に置く丸めの揺れ) に、吸収の偏り (最大 8 セント) が重なるため。
///
/// 浅い下げ方の −100 セントも、同じ基準で確かめる (上の表の外)。 吸収があるときの補正の最大は長さの比 0.5・1・2 の順に 8.000・5.037・1.964 セント、
/// 吸収がないときの F0 の誤差の中央値は、探した長さ 12147・24160・48175 で 3.579・1.171・1.288 セント。
#[test]
fn a_vibrato_downshift_without_absorption_meets_the_f0_limit() {
    let mut report = Report::default();
    for shift in [-100.0_f64, -300.0, -700.0, -1200.0] {
        let pitch_ratio = (shift / 1200.0).exp2();
        for length_ratio in [0.5, 1.0, 2.0] {
            let source = source(Pitch::Vibrato, 24_000);
            let approx = (24_000.0 * length_ratio) as usize;
            let (out_len, correction) = least_absorbed_out_len(&source, approx, pitch_ratio);
            let case = Case {
                label: format!("P5b ビブラート 吸収なし {shift:+} 長さ {length_ratio}"),
                pitch: Pitch::Vibrato,
                region_len: 24_000,
                out_len,
                pitch_ratio,
            };
            report.check_below(
                &format!("[{}] 補正の最大 (長さ {out_len})", case.label),
                correction,
                1.0,
                "セント",
            );
            let joined = stretch_joined(&source, out_len, pitch_ratio, 0.0);
            let frames = judged_frames(joined.samples.len(), CONTEXT, CONTEXT + out_len);
            report.check(
                &format!("[{}] F0 の誤差の中央値", case.label),
                f0_error_median(&joined.samples, &target_of(&case), &frames),
                F0_LIMIT,
                "セント",
            );
        }
    }
    report.finish();
}

/// P5 (b): 時間と音高を両方変えた音符で、端数が残る条件 (周期の数が整数 + 0.37) の基準を満たす。 包絡の差の上乗せ
/// (基準の段は元の音高で決める) と音量の差 1.5 dB 以内、どの周期の端数の吸収によるずれも 10 セント未満
/// (`cycle_ratios` と、出力の自己相関の独立の測定)。 F0 の誤差の中央値の基準は当てない。 元の音高 200・240・400 Hz、
/// 下げる量 −100・−300・−700・−1200 セント、長い区間 1.0 秒 (ほぼ同じ長さと縮める長さ 0.875 倍。 0.5 倍は 200 Hz の −700・−1200 セントと 240 Hz の −1200 セント、0.75 倍は 200 Hz の −1200 セントで、端数を吸収しきれない) と短い区間 100 ms。
#[test]
fn downshift_with_stretch_meets_the_limits_when_a_fraction_remains() {
    let mut report = Report::default();
    for hz in [200.0, 240.0, 400.0] {
        for shift in [-100.0_f64, -300.0, -700.0, -1200.0] {
            let pitch_ratio = (shift / 1200.0).exp2();
            let period = f64::from(RATE) / hz;
            // 長い区間 (伸ばす・縮める) と短い区間 (伸ばす)
            for (region_len, approx) in [
                (48_000_usize, 48_000_usize),
                (48_000, 42_000),
                (4_800, 9_600),
            ] {
                let out_len = fraction_out_len(approx, pitch_ratio, period);
                let fraction = cycle_count(out_len, pitch_ratio, period).fract();
                assert!(
                    (fraction - 0.37).abs() < 0.02,
                    "出力 {out_len} の周期の端数 {fraction}"
                );
                let case = Case {
                    label: format!("P5b {hz} Hz 元 {region_len} 出力 {out_len} {shift:+}"),
                    pitch: Pitch::Steady(hz),
                    region_len,
                    out_len,
                    pitch_ratio,
                };
                check_fraction(
                    &mut report,
                    &case,
                    period,
                    period / pitch_ratio,
                    Judge::Downshift,
                );
            }
        }
    }
    report.finish();
}

/// S5: 前の元の信号を `carry_in = 60` サンプル後ろへずらして続けた信号の後ろに、`carry_in = 60` で伸縮した部分を
/// つなぐと、始まりの継ぎ目が 1.1 倍以下で、`|carry_out|` が半周期以内。 `carry_in` が半周期ちょうど (400 Hz) の
/// 条件と、ビブラートを含む。
#[test]
fn carried_start_meets_the_seam_limit() {
    let mut report = Report::default();
    let conditions = [
        (Pitch::Steady(200.0), 0.5),
        (Pitch::Steady(200.0), 1.0),
        (Pitch::Steady(200.0), 2.0),
        (Pitch::Steady(100.0), 1.0),
        (Pitch::Steady(400.0), 1.0),
        (Pitch::Vibrato, 1.0),
        (Pitch::Vibrato, 2.0),
    ];
    for (pitch, length_ratio) in conditions {
        let label = format!("S5 {pitch:?} 長さ {length_ratio}");
        let source = source(pitch, 48_000);
        let out_len = (48_000.0 * length_ratio) as usize;
        let joined = stretch_joined(&source, out_len, 1.0, 60.0);
        let half_width = (2.0 * pitch.period()).ceil() as usize;
        check_interior(&mut report, &source, &joined, &label);
        report.check(
            &format!("[{label}] 始まりの継ぎ目 (元の信号の 2 階差の最大の倍率)"),
            seam_ratio(
                &joined.samples,
                joined.front_seam(),
                half_width,
                source.second_difference(),
            ),
            SEAM_LIMIT,
            "倍",
        );
        report.check(
            &format!("[{label}] carry_out (半周期 {} 以内)", pitch.period() / 2.0),
            joined.output.carry_out.abs(),
            pitch.period() / 2.0,
            "サンプル",
        );
    }
    report.finish();
}
