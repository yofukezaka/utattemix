//! PSOLA と時間伸縮の品質テストが共有する測定器。
//!
//! 変換後の音の F0 は `Pyin` (vox-analysis) で、倍音の振幅は直接の DFT (Goertzel) で、変換に使ったピッチマークに
//! 頼らずに測る。 目標の音高と包絡は、合成信号の定義 (`formant_voice`・`formant_envelope_db`) から求める。
//! 詳しい測り方は `psola_quality.rs` のモジュールの文書を参照。

use std::f64::consts::PI;

use rayon::prelude::*;
use vox_analysis::{AnalysisProgress, F0Estimator, Pyin};
use vox_testkit::formant_envelope_db;

pub const RATE: u32 = 48_000;
pub const HOP: usize = 240;

/// 判定の対象から除く、音符の端の長さ (50 ms)。
pub const EDGE: usize = 2_400;

/// 倍音の振幅を測る時刻の間隔 (10 ms)。
pub const ENVELOPE_STEP: usize = 480;
/// 倍音を測る上限 (Hz)。
pub const ENVELOPE_LIMIT_HZ: f64 = 5_000.0;
/// `Pyin` の積分の長さ `W = ceil(sample_rate / 55)`。
pub const PYIN_WINDOW: f64 = 873.0;
/// `Pyin` が切り出す区間の始まりが、フレームの時刻 `i × hop` より前に出るサンプル数 (48000 Hz)。
pub const PYIN_LEAD: f64 = 563.0;

pub fn cents_of(hz: f64) -> f64 {
    6900.0 + 1200.0 * (hz / 440.0).log2()
}

pub fn hz_of(cents: f64) -> f64 {
    440.0 * ((cents - 6900.0) / 1200.0).exp2()
}

pub struct Quiet;

impl AnalysisProgress for Quiet {
    fn report(&self, _fraction: f64) {}
    fn is_cancelled(&self) -> bool {
        false
    }
}

/// `Pyin` で測った、解析のフレームごとの F0 (セント)。 有声でないフレームは `None`。
pub fn measure_f0(samples: &[f32]) -> Vec<Option<f64>> {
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

/// 解析のフレーム `frame` の `Pyin` の F0 が表す音高。 `pitch` (時刻 → セント) を、`Pyin` が F0 に使う区間
/// (幅 W、中心 `i × hop − PYIN_LEAD + (W + τ) / 2`) で平均した値。 モジュールの文書を参照。
///
/// 120 Hz より低い音で `Pyin` がさらに (T − 1/120 秒) ÷ 2 だけ前の時刻の値に置き換える補正は含めない。
/// 影響するのは `cd6_drawn_span_meets_the_f0_limit` の 100 Hz の場合だけで、基準の 5 セントに収まる
/// (一定の音高は補正で値が変わらない)。
pub fn expected_pyin_cents(pitch: &dyn Fn(f64) -> f64, frame: usize) -> f64 {
    let at = (frame * HOP) as f64;
    let period = f64::from(RATE) / hz_of(pitch(at));
    let center = at - PYIN_LEAD + (PYIN_WINDOW + period) / 2.0;
    let steps = 36;
    (0..steps)
        .map(|step| pitch(center + PYIN_WINDOW * ((step as f64 + 0.5) / f64::from(steps) - 0.5)))
        .sum::<f64>()
        / f64::from(steps)
}

pub fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 1 {
        values[middle]
    } else {
        (values[middle - 1] + values[middle]) / 2.0
    }
}

/// 判定の対象のフレームの、`|Pyin の F0 − 正解|` の中央値 (セント)。 判定のフレームが 1 つでも有声と
/// 判定されなければ panic する。
pub fn f0_error_median(samples: &[f32], pitch: &dyn Fn(f64) -> f64, frames: &[usize]) -> f64 {
    let measured = measure_f0(samples);
    let errors = frames
        .iter()
        .map(|&frame| {
            let value = measured[frame].unwrap_or_else(|| panic!("フレーム {frame} が有声でない"));
            (value - expected_pyin_cents(pitch, frame)).abs()
        })
        .collect();
    median(errors)
}

/// 周波数 `hz` の成分の `windowed` の DFT の大きさの 2 乗 (Goertzel)。
pub fn goertzel_power(windowed: &[f64], hz: f64) -> f64 {
    let coefficient = 2.0 * (2.0 * PI * hz / f64::from(RATE)).cos();
    let (mut s1, mut s2) = (0.0_f64, 0.0_f64);
    for &x in windowed {
        let s0 = x + coefficient * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    s1 * s1 + s2 * s2 - coefficient * s1 * s2
}

/// 時刻 `time` を中心に、基本周波数 `hz` の周期の 4 倍の Hann 窓で切り出した各倍音 (5 kHz 以下) の
/// 振幅 (dB) と、その周波数の合成の包絡 (dB) の差。 倍音 k の振幅は、k × `hz` の ±`hz` / 2 を 1 Hz 刻みで
/// 評価した DFT の最大。
pub fn envelope_differences(samples: &[f32], time: usize, hz: f64) -> Vec<f64> {
    let length = (4.0 * f64::from(RATE) / hz).round() as usize;
    let first = time - length / 2;
    let window: Vec<f64> = (0..length)
        .map(|n| 0.5 * (1.0 - (2.0 * PI * n as f64 / (length - 1) as f64).cos()))
        .collect();
    let windowed: Vec<f64> = window
        .iter()
        .enumerate()
        .map(|(n, w)| w * f64::from(samples[first + n]))
        .collect();
    let window_sum: f64 = window.iter().sum();
    let mut differences = Vec::new();
    let mut k = 1.0_f64;
    while k * hz <= ENVELOPE_LIMIT_HZ {
        let low = k * hz - hz / 2.0;
        let mut best = 0.0_f64;
        let mut candidate = low;
        while candidate <= k * hz + hz / 2.0 {
            best = best.max(goertzel_power(&windowed, candidate));
            candidate += 1.0;
        }
        let amplitude = 2.0 * best.sqrt() / window_sum;
        differences.push(20.0 * (amplitude + 1e-12).log10() - formant_envelope_db(k * hz));
        k += 1.0;
    }
    differences
}

/// 判定の範囲 `start + 50 ms` から `end − 50 ms` を 10 ms ごとに測った、スペクトル包絡の差 (dB。
/// 振幅と包絡の差から全体の平均を引いた値の二乗平均の平方根)。 `pitch` は目標の音高 (時刻 → セント)。
pub fn envelope_rms(samples: &[f32], pitch: &dyn Fn(f64) -> f64, start: usize, end: usize) -> f64 {
    let targets: Vec<(usize, f64)> = (start + EDGE..=end - EDGE)
        .step_by(ENVELOPE_STEP)
        .map(|time| (time, hz_of(pitch(time as f64))))
        .collect();
    let differences: Vec<f64> = targets
        .par_iter()
        .map(|&(time, hz)| envelope_differences(samples, time, hz))
        .collect::<Vec<_>>()
        .into_iter()
        .flatten()
        .collect();
    let mean = differences.iter().sum::<f64>() / differences.len() as f64;
    (differences.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / differences.len() as f64).sqrt()
}

/// 理想の復元の差 (dB): 元の信号の倍音の振幅を、周波数で (dB の線形に) 補間して目標の倍音の位置の値を作ったとき
/// の、合成に使った包絡の式との差から平均を除いた二乗平均の平方根。 `PsolaRenderer` を使わず、
/// `formant_envelope_db` と倍音の位置だけから求める。
///
/// - 元の倍音: 音高 `pitch_hz` の整数倍を、20 kHz を超える最初のものまで。 値は包絡の式のその周波数の dB
/// - 目標の倍音: 移調後の音高 `pitch_hz × 2^(shift_cents / 1200)` の整数倍のうち 5 kHz 以下のもの
/// - 目標の倍音が元の最低次の倍音より低いときは、最低次の倍音の値を使う
pub fn ideal_envelope_rms(pitch_hz: f64, shift_cents: f64) -> f64 {
    let source_dbs: Vec<f64> = (1..)
        .map(|k| f64::from(k) * pitch_hz)
        .scan(false, |done, hz| {
            if *done {
                return None;
            }
            *done = hz > 20_000.0;
            Some(formant_envelope_db(hz))
        })
        .collect();
    let target_hz = pitch_hz * (shift_cents / 1200.0).exp2();
    let differences: Vec<f64> = (1..)
        .map(|k| f64::from(k) * target_hz)
        .take_while(|&hz| hz <= ENVELOPE_LIMIT_HZ)
        .map(|hz| {
            // 元の倍音の番号の位置 (1 が最低次)
            let position = hz / pitch_hz;
            let restored = if position <= 1.0 {
                source_dbs[0]
            } else {
                // 位置を挟む元の倍音 `lower` と `lower + 1` (番号は 1 から) の dB の線形補間
                let lower = (position.floor() as usize).min(source_dbs.len() - 1);
                let (a, b) = (source_dbs[lower - 1], source_dbs[lower]);
                a + (b - a) * (position - lower as f64)
            };
            restored - formant_envelope_db(hz)
        })
        .collect();
    let mean = differences.iter().sum::<f64>() / differences.len() as f64;
    (differences.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / differences.len() as f64).sqrt()
}

/// 包絡の差の上乗せの基準 (dB)。 信号の中心の音高が 220 Hz 以下 (ビブラートを含む) の低い段は 1.5、
/// 220 Hz より上 (400 Hz まで) の高い段は 5.5。
pub fn envelope_excess_limit(center_hz: f64) -> f64 {
    if center_hz <= 220.0 { 1.5 } else { 5.5 }
}

pub const F0_LIMIT: f64 = 5.0;

/// 下げるときの倍率 (f159 の `### 計算`): `1 / √比 × 10^(x / 20)`、`x = 1 dB × min(下げる量 / 300 セント, 1)`。
/// 移調量 `shift` (セント) が 0 以上 (比が 1 以上) なら 1。 vox-dsp の `downshift_gain` は crate の外から呼べないので、
/// 式をここに書く。
pub fn lowering_gain(shift: f64) -> f64 {
    if shift >= 0.0 {
        return 1.0;
    }
    let ratio = (shift / 1200.0).exp2();
    let extra_db = (-shift / 300.0).min(1.0);
    10f64.powf(extra_db / 20.0) / ratio.sqrt()
}

/// 継ぎ目の指標の基準 (元の信号の 2 階差の最大に対する倍率)。
pub const SEAM_LIMIT: f64 = 1.1;

/// 失敗を集めておいて最後にまとめて落とす (移調量ごとの実測値を 1 回の実行で見るため)。
#[derive(Default)]
pub struct Report {
    failures: Vec<String>,
}

impl Report {
    pub fn check(&mut self, label: &str, value: f64, limit: f64, unit: &str) {
        let verdict = if value <= limit { "ok" } else { "FAIL" };
        println!("{label}: {value:.3} {unit} (基準 {limit}) {verdict}");
        if value > limit || value.is_nan() {
            self.failures
                .push(format!("{label}: {value:.3} {unit} > {limit}"));
        }
    }

    /// `value` が `limit` 未満であること (基準が「未満」のもの)。
    pub fn check_below(&mut self, label: &str, value: f64, limit: f64, unit: &str) {
        let verdict = if value < limit { "ok" } else { "FAIL" };
        println!("{label}: {value:.3} {unit} (基準 {limit} 未満) {verdict}");
        if value >= limit || value.is_nan() {
            self.failures
                .push(format!("{label}: {value:.3} {unit} >= {limit}"));
        }
    }

    /// 包絡の差の上乗せ (変換後の差 − 理想の復元の差) を `limit` と比べる。 3 つの値をすべて出す。
    pub fn check_excess(&mut self, label: &str, after: f64, ideal: f64, limit: f64) {
        let excess = after - ideal;
        let verdict = if excess <= limit { "ok" } else { "FAIL" };
        println!(
            "{label}: 変換後の差 {after:.3} dB, 理想の復元の差 {ideal:.3} dB, 上乗せ {excess:.3} dB (基準 {limit}) {verdict}"
        );
        if excess > limit || excess.is_nan() {
            self.failures
                .push(format!("{label}: 上乗せ {excess:.3} dB > {limit}"));
        }
    }

    pub fn finish(self) {
        assert!(
            self.failures.is_empty(),
            "基準を満たさない測定: {:#?}",
            self.failures
        );
    }
}

/// 判定の対象の解析のフレーム (始まりが `start + 50 ms` 以上、`end − 50 ms` 以下)。 `total` は信号の長さ。
pub fn judged_frames(total: usize, start: usize, end: usize) -> Vec<usize> {
    (0..total / HOP)
        .filter(|i| (start + EDGE..=end - EDGE).contains(&(i * HOP)))
        .collect()
}

/// 値の最大。 NaN が 1 つでもあれば NaN (`f64::max` は NaN を無視するので、判定が黙って通るのを防ぐ)。
pub fn largest_of(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(0.0_f64, |largest, value| {
        if largest.is_nan() || value.is_nan() {
            f64::NAN
        } else {
            largest.max(value)
        }
    })
}

/// 2 階差の絶対値の最大。 NaN があれば NaN。
pub fn largest_second_difference(samples: &[f32]) -> f32 {
    largest_of(
        samples
            .windows(3)
            .map(|w| f64::from((w[2] - 2.0 * w[1] + w[0]).abs())),
    ) as f32
}

/// 継ぎ目 `seam` の前後 `half_width` サンプルの 2 階差の絶対値の最大が、元の信号の何倍か。
pub fn seam_ratio(samples: &[f32], seam: usize, half_width: usize, original: f32) -> f64 {
    let peak = largest_second_difference(&samples[seam - half_width..seam + half_width]);
    f64::from(peak) / f64::from(original)
}

/// `samples[start..]` の `nominal` サンプル付近の周期 (サンプル。 小数)。 長さ `window` の窓の正規化自己相関の
/// ピークを、放物線で補間して求める。
pub fn measured_period(samples: &[f32], start: usize, nominal: f64, window: usize) -> f64 {
    let correlation = |lag: usize| -> f64 {
        let (mut cross, mut left, mut right) = (0.0_f64, 0.0_f64, 0.0_f64);
        for n in start..start + window {
            let (a, b) = (f64::from(samples[n]), f64::from(samples[n + lag]));
            cross += a * b;
            left += a * a;
            right += b * b;
        }
        cross / (left * right).sqrt().max(1e-12)
    };
    let low = (nominal * 0.8).floor() as usize;
    let high = (nominal * 1.2).ceil() as usize;
    let best = (low..=high)
        .max_by(|&a, &b| correlation(a).total_cmp(&correlation(b)))
        .expect("探す範囲は空でない");
    let (before, peak, after) = (
        correlation(best - 1),
        correlation(best),
        correlation(best + 1),
    );
    let curvature = before - 2.0 * peak + after;
    let offset = if curvature < 0.0 {
        0.5 * (before - after) / curvature
    } else {
        0.0
    };
    best as f64 + offset
}
