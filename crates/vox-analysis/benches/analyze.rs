//! 解析の時間を測るベンチマーク (10 分の合成ボーカルの `analyze_vocal` と `Pyin::estimate`)。
//!
//! 手元で `cargo bench -p vox-analysis --bench analyze` として実行する。 CI では実行しない (ADR 0025)。
//! 入力は測る範囲の外で 1 回だけ作る。 公開の API だけを使い、本番のコードは変えない。
//! スレッドの数は、rayon のスレッドプールを作って `install` で切り替える (「既定」は rayon の既定のプール)。

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use vox_analysis::{AnalysisProgress, F0Estimator, Pyin, analyze_vocal};
use vox_testkit::{noise, voice};

/// ベンチマークの入力のサンプルレート。
const SAMPLE_RATE: u32 = 48_000;

/// 入力の長さ (秒)。 10 分。
const TOTAL_SECONDS: usize = 600;

/// 音符の始まりと終わりの上げ下げの長さ (秒)。
const FADE_SECONDS: f64 = 0.005;

/// 音符の振幅。
const NOTE_AMPLITUDE: f64 = 0.3;

/// ブレスの雑音の長さ (秒) と振幅。
const BREATH_SECONDS: f64 = 0.15;
const BREATH_AMPLITUDE: f64 = 0.05;

/// 進捗を無視して、キャンセルしない受け手。
struct Silent;

impl AnalysisProgress for Silent {
    fn report(&self, _fraction: f64) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// 決定的な擬似乱数 (SplitMix64)。 `[0, 1)` の値を返す。
struct Lcg(u64);

impl Lcg {
    fn next_unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 40) as f64 / 16_777_216.0
    }
}

/// 音符 1 つの音高の動き。
#[derive(Clone, Copy)]
enum Motion {
    /// 一定の音高。
    Flat,
    /// 5.5 Hz・振れ幅 100 セントのビブラート。
    Vibrato,
    /// 前の音高から 0.1 秒で上がるグライド。
    GlideIn { from_cents: f64 },
}

/// 10 分・48000 Hz・モノラルの合成ボーカル。
///
/// 長さ 0.3〜0.8 秒の音符を並べる。 音符の 1/4 はビブラート、1/4 は前の音高からのグライドで始まり、
/// 残りは一定の音高。 音高は 6000〜7800 セントの 100 セントおき。 4 音符ごとに 0.15 秒のブレスの雑音が入る。
/// 同じ入力が毎回できる (乱数の種は固定)。
fn synthetic_vocal() -> Vec<f32> {
    let total_frames = SAMPLE_RATE as usize * TOTAL_SECONDS;
    let mut pcm: Vec<f32> = Vec::with_capacity(total_frames + SAMPLE_RATE as usize);
    let mut rng = Lcg(2026_1212);
    let mut previous_cents = 6900.0;
    let mut index = 0_u64;
    while pcm.len() < total_frames {
        let seconds = 0.3 + 0.5 * rng.next_unit();
        let cents = 6000.0 + 100.0 * (rng.next_unit() * 19.0).floor();
        let motion = match (rng.next_unit() * 4.0) as u32 {
            0 => Motion::Vibrato,
            1 => Motion::GlideIn {
                from_cents: previous_cents,
            },
            _ => Motion::Flat,
        };
        pcm.extend(render_note(seconds, cents, motion));
        previous_cents = cents;
        index += 1;
        if index.is_multiple_of(4) {
            let frames = (BREATH_SECONDS * f64::from(SAMPLE_RATE)) as usize;
            pcm.extend(noise(index, BREATH_AMPLITUDE, frames));
        }
    }
    pcm.truncate(total_frames);
    pcm
}

/// 音符 1 つの波形 (8 倍音。 始まりと終わりに 5 ms の直線の上げ下げ)。
fn render_note(seconds: f64, cents: f64, motion: Motion) -> Vec<f32> {
    let rate = f64::from(SAMPLE_RATE);
    let frames = (seconds * rate) as usize;
    let fade_frames = (FADE_SECONDS * rate) as usize;
    let pitch = move |i: usize| {
        let t = i as f64 / rate;
        match motion {
            Motion::Flat => cents,
            Motion::Vibrato => cents + 50.0 * (2.0 * std::f64::consts::PI * 5.5 * t).sin(),
            Motion::GlideIn { from_cents } => {
                let progress = (t / 0.1).min(1.0);
                from_cents + (cents - from_cents) * progress
            }
        }
    };
    let amplitude = move |i: usize| {
        let fade_in = (i as f64 / fade_frames as f64).min(1.0);
        let fade_out = ((frames - 1 - i) as f64 / fade_frames as f64).min(1.0);
        NOTE_AMPLITUDE * fade_in.min(fade_out)
    };
    voice(SAMPLE_RATE, frames, 8, pitch, amplitude)
}

/// 1 スレッドの rayon のプール。
fn single_thread_pool() -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("スレッドプールを作れる")
}

/// 解析の時間: `analyze_vocal` (既定のスレッドの数と 1 スレッド) と `Pyin::estimate` (同じ 2 通り)。
fn bench_analyze(c: &mut Criterion) {
    let pcm = synthetic_vocal();
    let pyin = Pyin::new();
    let single = single_thread_pool();

    // 測る前に 1 回だけ、入力が音符を持つ解析になっていることを確かめて、規模を標準エラーに出す
    let output = analyze_vocal(&pcm, SAMPLE_RATE, &pyin, &Silent).expect("キャンセルしない");
    assert!(!output.notes.is_empty(), "合成ボーカルから音符が得られる");
    eprintln!(
        "入力: {} サンプル、解析のフレーム {}、音符 {}、既定のスレッドの数 {}",
        pcm.len(),
        output.frames.len(),
        output.notes.len(),
        rayon::current_num_threads()
    );

    let mut group = c.benchmark_group("analyze");
    group.sample_size(10);
    group.bench_function("analyze_vocal_default_threads_48k_10min", |b| {
        b.iter(|| analyze_vocal(black_box(&pcm), SAMPLE_RATE, &pyin, &Silent).expect("解析できる"));
    });
    group.bench_function("analyze_vocal_1_thread_48k_10min", |b| {
        b.iter(|| {
            single.install(|| {
                analyze_vocal(black_box(&pcm), SAMPLE_RATE, &pyin, &Silent).expect("解析できる")
            })
        });
    });
    group.bench_function("pyin_estimate_default_threads_48k_10min", |b| {
        b.iter(|| {
            pyin.estimate(black_box(&pcm), SAMPLE_RATE, &Silent)
                .expect("推定できる")
        });
    });
    group.bench_function("pyin_estimate_1_thread_48k_10min", |b| {
        b.iter(|| {
            single.install(|| {
                pyin.estimate(black_box(&pcm), SAMPLE_RATE, &Silent)
                    .expect("推定できる")
            })
        });
    });
    group.finish();
}

criterion_group!(benches, bench_analyze);
criterion_main!(benches);
