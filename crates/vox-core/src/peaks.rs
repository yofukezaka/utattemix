//! 波形ピークの多段ピラミッドと、描画のための段の選択・表示範囲の計算。
//!
//! 段 k (8 以上) のブロック i は、サンプル i × 2^k 以上 (i + 1) × 2^k 未満の範囲。
//! 段は、ブロックが 1 つになる段まで作る。
//! これとは別に、拡大した波形の描画のために段 5 (32 サンプルのブロック) を 1 つだけ持つ。

use std::ops::{Range, RangeInclusive};

use vox_io::{Flow, LoadObserver, Stage};
use vox_model::{FrameCount, Seconds};

/// 作る最小の段。 ブロックは 2^8 = 256 サンプル。
const MIN_LEVEL: u32 = 8;

/// 選ぶ段の最大。 2^1023 は f64 で有限に表せる最大の 2 の累乗なので、
/// 1 px あたりのサンプル数が有限なら、段はこれを超えない。
const MAX_FINITE_LEVEL: u32 = 1023;

/// 拡大した波形の描画のために別に持つ段。 ブロックは 2^5 = 32 サンプル。
/// 段 8 以上とは別に持ち、`levels()` には含めない。
pub const ZOOMED_LEVEL: u32 = 5;

/// 進捗を通知する間隔のブロック数 (256 ブロック = 65536 フレームごと)。
const BLOCKS_PER_NOTIFICATION: usize = 256;

/// 波形ピーク。 チャンネルごと・段 k (8 以上) ごとに、ブロックの (最小, 最大) を持つ。
/// 段 5 (`ZOOMED_LEVEL`) は `levels()` に含めず、`block` で読める。
#[derive(Debug, Clone, PartialEq)]
pub struct WaveformPeaks {
    /// `channels[c][k - MIN_LEVEL][i]` が、チャンネル c の段 k のブロック i の (最小, 最大)。
    channels: Vec<Vec<Vec<(f32, f32)>>>,
    /// 作った段の数。 フレーム数が 0 なら 0。
    level_count: u32,
    /// `zoomed[c][i]` が、チャンネル c の段 5 (`ZOOMED_LEVEL`) のブロック i の (最小, 最大)。
    zoomed: Vec<Vec<(f32, f32)>>,
}

impl WaveformPeaks {
    /// インターリーブされた `samples` から多段ピラミッドを作る。
    ///
    /// 段 8 を作る間、`obs` に `Stage::Peaks` の進捗 (処理済みフレーム ÷ 全フレーム) を通知し、
    /// すべての段を作り終えたあとに 1.0 を通知する。 通知が `Flow::Cancel` を返したら `None` を返す。
    /// `channels` が 0 のときは何も作らない (空のピーク)。
    pub fn build(samples: &[f32], channels: u16, obs: &dyn LoadObserver) -> Option<WaveformPeaks> {
        let channel_count = usize::from(channels);
        if channel_count == 0 {
            return Some(WaveformPeaks {
                channels: Vec::new(),
                level_count: 0,
                zoomed: Vec::new(),
            });
        }
        let frames = samples.len() / channel_count;
        let block_size = 1_usize << MIN_LEVEL;
        let zoomed_size = 1_usize << ZOOMED_LEVEL;
        let block_count = frames.div_ceil(block_size);

        // 容量はちょうど最終的な長さにする (`zoomed_bytes` が実際のヒープの量になる)
        let zoomed_count = frames.div_ceil(zoomed_size);
        let mut zoomed: Vec<Vec<(f32, f32)>> = (0..channel_count)
            .map(|_| Vec::with_capacity(zoomed_count))
            .collect();
        let mut base: Vec<Vec<(f32, f32)>> = (0..channel_count)
            .map(|_| Vec::with_capacity(block_count))
            .collect();
        for block in 0..block_count {
            let first = block * block_size;
            let last = (first + block_size).min(frames);
            // 段 5 のブロックを作り、段 8 のブロックはその最小・最大をまとめて作る
            for (channel, (zoomed_blocks, base_blocks)) in
                zoomed.iter_mut().zip(base.iter_mut()).enumerate()
            {
                let zoomed_start = zoomed_blocks.len();
                for zoomed_first in (first..last).step_by(zoomed_size) {
                    let zoomed_last = (zoomed_first + zoomed_size).min(last);
                    zoomed_blocks.push(min_max(
                        samples[zoomed_first * channel_count..zoomed_last * channel_count]
                            .iter()
                            .skip(channel)
                            .step_by(channel_count)
                            .copied(),
                    ));
                }
                base_blocks.push(merge_min_max(&zoomed_blocks[zoomed_start..]));
            }
            if (block + 1) % BLOCKS_PER_NOTIFICATION == 0 && last < frames {
                let fraction = last as f64 / frames as f64;
                if obs.progress(Stage::Peaks, fraction) == Flow::Cancel {
                    return None;
                }
            }
        }

        let per_channel: Vec<Vec<Vec<(f32, f32)>>> = base.into_iter().map(build_levels).collect();
        // 上の段まで作り終えてから 1.0 を通知する (ジョブの 100% は最後の処理が終わったときだけ)
        if obs.progress(Stage::Peaks, 1.0) == Flow::Cancel {
            return None;
        }
        let level_count = per_channel.first().map_or(0, |levels| levels.len()) as u32;
        Some(WaveformPeaks {
            channels: per_channel,
            level_count,
            zoomed,
        })
    }

    /// 段 5 のメモリの大きさ (バイト)。 確保した容量で数える (容量はブロック数と同じ)。
    pub fn zoomed_bytes(&self) -> usize {
        self.zoomed
            .iter()
            .map(|blocks| blocks.capacity() * std::mem::size_of::<(f32, f32)>())
            .sum()
    }

    /// 作った段の範囲。 フレーム数が 0 なら空の範囲。
    pub fn levels(&self) -> RangeInclusive<u32> {
        MIN_LEVEL..=(MIN_LEVEL + self.level_count - 1)
    }

    /// チャンネル `channel` の段 `level` のブロック `index` の (最小, 最大)。
    ///
    /// # Panics
    ///
    /// チャンネル・段・ブロックが存在しないときは panic する。
    /// 段 5 (`ZOOMED_LEVEL`) は、フレーム数が 1 以上でチャンネル数が 1 以上のときに存在する。
    /// `levels()` と `visible_range` が返す範囲の中なら存在する。
    pub fn block(&self, channel: u16, level: u32, index: u64) -> (f32, f32) {
        let index = usize::try_from(index).expect("ブロックの添字が大きすぎる");
        if level == ZOOMED_LEVEL {
            return self.zoomed[usize::from(channel)][index];
        }
        self.channels[usize::from(channel)][(level - MIN_LEVEL) as usize][index]
    }
}

/// 段 8 のブロックから、ブロックが 1 つになる段まで上の段を作る (段 8 を含む)。
fn build_levels(base: Vec<(f32, f32)>) -> Vec<Vec<(f32, f32)>> {
    if base.is_empty() {
        return Vec::new();
    }
    let mut levels = vec![base];
    while levels.last().is_some_and(|level| level.len() > 1) {
        let below = levels.last().expect("ループの条件で存在する");
        let next: Vec<(f32, f32)> = below.chunks(2).map(merge_min_max).collect();
        levels.push(next);
    }
    levels
}

/// 複数のブロックの (最小, 最大) をまとめる。
fn merge_min_max(blocks: &[(f32, f32)]) -> (f32, f32) {
    blocks.iter().fold(
        (f32::INFINITY, f32::NEG_INFINITY),
        |(min, max), &(lo, hi)| (min.min(lo), max.max(hi)),
    )
}

fn min_max(values: impl Iterator<Item = f32>) -> (f32, f32) {
    values.fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), value| {
        (min.min(value), max.max(value))
    })
}

/// 描画で読むもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeakSource {
    /// メモリマップしたサンプルを直接読む。
    Samples,
    /// 段 k のブロックを読む。
    Level(u32),
}

/// 拡大率 `pixels_per_second` (px/秒) から、描画で読むものを選ぶ。
///
/// 1 px あたりのサンプル数 s = `sample_rate` ÷ `pixels_per_second` が 256 未満なら `Samples`。
/// そうでなければ 2^k ≤ s を満たす最大の k の段で、`max_level` と 1023 の小さいほうを上限とする
/// (s が無限大のときも、その上限の段で打ち切る)。
/// 拡大率が正の有限値でないとき、`max_level` が 8 未満 (段がない) のときは `Samples`。
pub fn select_level(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> PeakSource {
    match samples_per_pixel(sample_rate, pixels_per_second, max_level) {
        None => PeakSource::Samples,
        Some(samples_per_pixel) => level_for(samples_per_pixel, max_level),
    }
}

/// 拡大した波形の描画で読むものを選ぶ。 `select_level` に段 5 を加えたもの。
///
/// 1 px あたりのサンプル数 s が 32 以上 256 未満なら `Level(5)`。
/// それ以外は `select_level` と同じ (拡大率が正の有限値でない、`max_level` が 8 未満なら `Samples`)。
pub fn select_zoomed_source(
    sample_rate: u32,
    pixels_per_second: f64,
    max_level: u32,
) -> PeakSource {
    let Some(samples_per_pixel) = samples_per_pixel(sample_rate, pixels_per_second, max_level)
    else {
        return PeakSource::Samples;
    };
    if samples_per_pixel >= f64::from(1_u32 << ZOOMED_LEVEL)
        && samples_per_pixel < f64::from(1_u32 << MIN_LEVEL)
    {
        return PeakSource::Level(ZOOMED_LEVEL);
    }
    level_for(samples_per_pixel, max_level)
}

/// 1 px あたりのサンプル数 s = `sample_rate` ÷ `pixels_per_second`。
/// 拡大率が正の有限値でないとき、`max_level` が 8 未満 (段がない) のときは `None`。
/// 段を選ぶ前の確認は、ここだけに書く。
fn samples_per_pixel(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> Option<f64> {
    if !(pixels_per_second.is_finite() && pixels_per_second > 0.0) || max_level < MIN_LEVEL {
        return None;
    }
    Some(f64::from(sample_rate) / pixels_per_second)
}

/// 1 px あたりのサンプル数 s から、描画で読むものを選ぶ。 `samples_per_pixel` が `Some` を返した
/// 入力だけを渡す。 s が 256 未満なら `Samples`、そうでなければ 2^k ≤ s を満たす最大の k の段
/// (`max_level` と 1023 の小さいほうが上限。 s が無限大のときもそこで打ち切る)。
fn level_for(samples_per_pixel: f64, max_level: u32) -> PeakSource {
    if samples_per_pixel < f64::from(1_u32 << MIN_LEVEL) {
        return PeakSource::Samples;
    }
    let max_level = max_level.min(MAX_FINITE_LEVEL);
    let mut level = MIN_LEVEL;
    while level < max_level && 2_f64.powi(level as i32 + 1) <= samples_per_pixel {
        level += 1;
    }
    PeakSource::Level(level)
}

/// 表示範囲のサンプル (`Samples`) またはブロック (`Level`) の添字の範囲。
///
/// 表示範囲は時刻の半開区間 [`start_sec`, `start_sec` + `width_px` ÷ `pixels_per_second`)。
/// この区間のサンプル (サンプル n の時刻は n ÷ `sample_rate`) を 1 つ以上含むものを返し、
/// 区間の終わりの時刻ちょうどのサンプルだけを含むブロックは含めない。
/// 範囲は音源の長さ `frames` (フレーム数) で切り詰める。 含むものがなければ空の範囲。
pub fn visible_range(
    start_sec: Seconds,
    width_px: f64,
    pixels_per_second: f64,
    sample_rate: u32,
    frames: FrameCount,
    source: PeakSource,
) -> Range<u64> {
    let rate = f64::from(sample_rate);
    let end_sec = start_sec.0 + width_px / pixels_per_second;
    let first = ceil_sample(start_sec.0 * rate, frames.0);
    let end = ceil_sample(end_sec * rate, frames.0).max(first);
    if first >= end {
        return first..first;
    }
    match source {
        PeakSource::Samples => first..end,
        PeakSource::Level(level) => (first >> level)..(((end - 1) >> level) + 1),
    }
}

/// サンプル位置 (小数) 以上で最小のサンプル番号を、0 以上 `frames` 以下に収めて返す。
/// 浮動小数点の誤差 (0.1 秒 × 48000 が 4800.000000000001 になるなど) で 1 つずれないよう、
/// 整数との差が 1e-6 未満ならその整数とみなす。
fn ceil_sample(position: f64, frames: u64) -> u64 {
    if position.is_nan() || position <= 0.0 {
        return 0;
    }
    if position >= frames as f64 {
        return frames;
    }
    let nearest = position.round();
    let snapped = if (position - nearest).abs() < 1e-6 {
        nearest
    } else {
        position.ceil()
    };
    (snapped as u64).min(frames)
}
