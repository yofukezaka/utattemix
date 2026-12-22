//! 波形ピークの多段ピラミッドと、段の選択・表示範囲の計算のテスト (feature doc の W1〜W8)。

use std::sync::Mutex;
use std::time::{Duration, Instant};

use vox_io::{Flow, LoadObserver, Stage};
use vox_model::{FrameCount, Seconds};

use crate::peaks::{
    PeakSource, WaveformPeaks, ZOOMED_LEVEL, select_level, select_zoomed_source, visible_range,
};

/// 進捗を記録するだけの受け手。 `cancel_from` 以上の割合で `Cancel` を返す。
struct Recorder {
    calls: Mutex<Vec<(Stage, f64)>>,
    cancel_from: f64,
}

impl Recorder {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            cancel_from: f64::INFINITY,
        }
    }

    fn cancelling_from(cancel_from: f64) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            cancel_from,
        }
    }
}

impl LoadObserver for Recorder {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        self.calls.lock().unwrap().push((stage, fraction));
        if fraction >= self.cancel_from {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

fn build_mono(samples: &[f32]) -> WaveformPeaks {
    WaveformPeaks::build(samples, 1, &Recorder::new()).expect("キャンセルしていない")
}

#[test]
fn w1_pyramid_of_512_mono_samples() {
    let mut samples = vec![0.0_f32; 512];
    samples[7] = 0.9;
    samples[300] = -0.8;
    let peaks = build_mono(&samples);
    assert_eq!(peaks.levels(), 8..=9);
    assert_eq!(peaks.block(0, 8, 0), (0.0, 0.9));
    assert_eq!(peaks.block(0, 8, 1), (-0.8, 0.0));
    assert_eq!(peaks.block(0, 9, 0), (-0.8, 0.9));
}

#[test]
fn w1_levels_stop_at_the_level_with_a_single_block() {
    // 256 フレームは段 8 のブロックが 1 つなので段 8 だけ。 257 フレームで段 9 が増える
    assert_eq!(build_mono(&vec![0.0; 256]).levels(), 8..=8);
    assert_eq!(build_mono(&vec![0.0; 257]).levels(), 8..=9);
    // 512 フレームは段 9 でブロックが 1 つ。 513 フレームで段 10 が増える
    assert_eq!(build_mono(&vec![0.0; 512]).levels(), 8..=9);
    assert_eq!(build_mono(&vec![0.0; 513]).levels(), 8..=10);
}

#[test]
fn w1_empty_input_has_no_levels() {
    assert!(build_mono(&[]).levels().is_empty());
}

#[test]
fn w1_stereo_channels_are_deinterleaved() {
    // 左は 0.5 と -0.25、右は 0.1 と -0.75 を交互に持つ 300 フレーム
    let mut samples = Vec::new();
    for frame in 0..300 {
        if frame == 10 {
            samples.extend([0.5, 0.1]);
        } else if frame == 280 {
            samples.extend([-0.25, -0.75]);
        } else {
            samples.extend([0.0, 0.0]);
        }
    }
    let peaks = WaveformPeaks::build(&samples, 2, &Recorder::new()).unwrap();
    assert_eq!(peaks.block(0, 8, 0), (0.0, 0.5));
    assert_eq!(peaks.block(1, 8, 0), (0.0, 0.1));
    assert_eq!(peaks.block(0, 8, 1), (-0.25, 0.0));
    assert_eq!(peaks.block(1, 8, 1), (-0.75, 0.0));
    assert_eq!(peaks.block(0, 9, 0), (-0.25, 0.5));
    assert_eq!(peaks.block(1, 9, 0), (-0.75, 0.1));
}

#[test]
fn w1_block_boundary_samples_belong_to_the_right_block() {
    // サンプル 255 はブロック 0、サンプル 256 はブロック 1 に入る
    let mut samples = vec![0.0_f32; 512];
    samples[255] = 0.7;
    samples[256] = -0.6;
    let peaks = build_mono(&samples);
    assert_eq!(peaks.block(0, 8, 0), (0.0, 0.7));
    assert_eq!(peaks.block(0, 8, 1), (-0.6, 0.0));
}

#[test]
fn w1_build_reports_progress_reaching_one() {
    let observer = Recorder::new();
    let samples = vec![0.0_f32; 200_000];
    WaveformPeaks::build(&samples, 1, &observer).unwrap();
    let calls = observer.calls.lock().unwrap();
    assert!(calls.len() >= 2, "途中の通知がある: {}", calls.len());
    assert!(calls.iter().all(|(stage, _)| *stage == Stage::Peaks));
    assert!(calls.windows(2).all(|pair| pair[0].1 <= pair[1].1));
    assert!(
        calls
            .iter()
            .all(|(_, fraction)| (0.0..=1.0).contains(fraction))
    );
    assert_eq!(calls.last().unwrap().1, 1.0);
}

#[test]
fn w1_build_notifies_completion_even_for_short_input() {
    let observer = Recorder::new();
    WaveformPeaks::build(&[0.0; 10], 1, &observer).unwrap();
    let calls = observer.calls.lock().unwrap();
    assert_eq!(calls.last().unwrap(), &(Stage::Peaks, 1.0));
}

#[test]
fn w1_build_returns_none_when_cancelled_midway() {
    // 最初の通知 (割合 0 より大きい) で止める
    let observer = Recorder::cancelling_from(f64::MIN_POSITIVE);
    let samples = vec![0.0_f32; 200_000];
    assert!(WaveformPeaks::build(&samples, 1, &observer).is_none());
    // 止めたのは最後の通知 (割合 1.0) より前で、通知は止めた時点で終わる
    let calls = observer.calls.lock().unwrap();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].1 < 1.0, "{calls:?}");
}

#[test]
fn w1_build_returns_none_when_cancelled_at_the_last_notification() {
    let observer = Recorder::cancelling_from(1.0);
    assert!(WaveformPeaks::build(&[0.0; 10], 1, &observer).is_none());
}

#[test]
fn w2_level_selection_at_256_samples_per_pixel() {
    // s = 48000 ÷ 187.5 = 256 は段 8、拡大率 188 (s ≈ 255.3) はサンプルを直接読む
    assert_eq!(select_level(48000, 187.5, 25), PeakSource::Level(8));
    assert_eq!(select_level(48000, 188.0, 25), PeakSource::Samples);
}

#[test]
fn w3_level_selection_at_512_samples_per_pixel() {
    // s = 48000 ÷ 93.75 = 512 は段 9、拡大率 94 (s ≈ 510.6) は段 8
    assert_eq!(select_level(48000, 93.75, 25), PeakSource::Level(9));
    assert_eq!(select_level(48000, 94.0, 25), PeakSource::Level(8));
}

#[test]
fn w3_level_selection_is_capped_at_the_maximum_level() {
    // s = 96000 (2^16 ≤ s < 2^17)
    assert_eq!(select_level(48000, 0.5, 22), PeakSource::Level(16));
    assert_eq!(select_level(48000, 0.5, 16), PeakSource::Level(16));
    assert_eq!(select_level(48000, 0.5, 15), PeakSource::Level(15));
    // 2^17 = 131072 ちょうどは段 17
    assert_eq!(select_level(131072, 1.0, 25), PeakSource::Level(17));
    assert_eq!(select_level(131071, 1.0, 25), PeakSource::Level(16));
}

#[test]
fn w3_level_selection_without_levels_reads_samples() {
    // 空のトラックは段を持たない (levels() が空) ので、段の上限は 7 以下になりうる
    assert_eq!(select_level(48000, 0.5, 7), PeakSource::Samples);
}

#[test]
fn w3_level_selection_ignores_invalid_zoom() {
    assert_eq!(select_level(48000, 0.0, 25), PeakSource::Samples);
    assert_eq!(select_level(48000, -1.0, 25), PeakSource::Samples);
    assert_eq!(select_level(48000, f64::NAN, 25), PeakSource::Samples);
}

const FRAMES_1_MIN: u64 = 2_880_000;
const FRAMES_10_MIN: u64 = 28_800_000;
/// 2^22 = 4194304 ≥ 2880000 > 2^21。 ブロックが 1 つになる段
const MAX_LEVEL_1_MIN: u32 = 22;
/// 2^25 = 33554432 ≥ 28800000 > 2^24
const MAX_LEVEL_10_MIN: u32 = 25;

#[test]
fn w4_blocks_read_do_not_depend_on_track_length() {
    for (frames, max_level) in [
        (FRAMES_1_MIN, MAX_LEVEL_1_MIN),
        (FRAMES_10_MIN, MAX_LEVEL_10_MIN),
    ] {
        let source = select_level(48000, 100.0, max_level);
        assert_eq!(source, PeakSource::Level(8));
        let range = visible_range(
            Seconds(0.0),
            1000.0,
            100.0,
            48000,
            FrameCount(frames),
            source,
        );
        assert_eq!(range, 0..1875);
    }
}

#[test]
fn w4_end_boundary_is_half_open() {
    // 終わりの時刻 10.0 ちょうどのサンプル 480000 だけを含むブロック 1875 は読まない
    let exact = visible_range(
        Seconds(0.0),
        1000.0,
        100.0,
        48000,
        FrameCount(FRAMES_1_MIN),
        PeakSource::Level(8),
    );
    assert_eq!(exact, 0..1875);
    // 終わりが 10.00001 秒 (サンプル 480000.48) なら、サンプル 480000 を含むのでブロック 1875 も読む
    let over = visible_range(
        Seconds(0.0),
        1000.001,
        100.0,
        48000,
        FrameCount(FRAMES_1_MIN),
        PeakSource::Level(8),
    );
    assert_eq!(over, 0..1876);
    // 終わりが 9.99999 秒なら最後のサンプルは 479999 で、ブロック 1874 まで
    let under = visible_range(
        Seconds(0.0),
        999.999,
        100.0,
        48000,
        FrameCount(FRAMES_1_MIN),
        PeakSource::Level(8),
    );
    assert_eq!(under, 0..1875);
}

#[test]
fn w4_start_boundary_is_inclusive() {
    // 開始 255/48000 秒の最初のサンプルは 255 (ブロック 0)、256/48000 秒なら 256 (ブロック 1)
    let in_block_0 = visible_range(
        Seconds(255.0 / 48000.0),
        1000.0,
        100.0,
        48000,
        FrameCount(FRAMES_1_MIN),
        PeakSource::Level(8),
    );
    assert_eq!(in_block_0.start, 0);
    let in_block_1 = visible_range(
        Seconds(256.0 / 48000.0),
        1000.0,
        100.0,
        48000,
        FrameCount(FRAMES_1_MIN),
        PeakSource::Level(8),
    );
    assert_eq!(in_block_1.start, 1);
    // 開始が 255.5/48000 秒なら最初のサンプルは 256 (ブロック 1)
    let between = visible_range(
        Seconds(255.5 / 48000.0),
        1000.0,
        100.0,
        48000,
        FrameCount(FRAMES_1_MIN),
        PeakSource::Level(8),
    );
    assert_eq!(between.start, 1);
}

#[test]
fn w4_float_rounding_does_not_shift_the_first_sample() {
    // 0.1 × 48000 は浮動小数点で 4800.000000000001 になるが、最初のサンプルは 4800
    let range = visible_range(
        Seconds(0.1),
        1.0,
        1.0,
        48000,
        FrameCount(FRAMES_1_MIN),
        PeakSource::Samples,
    );
    assert_eq!(range.start, 4800);
    assert_eq!(range.end, 52800);
}

#[test]
fn w5_zoomed_out_reads_few_blocks() {
    for (frames, max_level, upper) in [
        (FRAMES_1_MIN, MAX_LEVEL_1_MIN, 44),
        (FRAMES_10_MIN, MAX_LEVEL_10_MIN, 440),
    ] {
        let source = select_level(48000, 0.5, max_level);
        assert_eq!(source, PeakSource::Level(16));
        let range = visible_range(Seconds(0.0), 1000.0, 0.5, 48000, FrameCount(frames), source);
        let count = range.end - range.start;
        assert!(count <= upper, "{count} <= {upper}");
        assert!(count <= 2002, "{count} <= 2002");
        assert_eq!(range.start, 0);
    }
}

#[test]
fn w6_samples_read_when_zoomed_in_far() {
    // 拡大率 65536 は s = 48000 ÷ 65536 < 256 なのでサンプルを直接読む
    let source = select_level(48000, 65536.0, MAX_LEVEL_10_MIN);
    assert_eq!(source, PeakSource::Samples);
    let range = visible_range(
        Seconds(300.0),
        1000.0,
        65536.0,
        48000,
        FrameCount(FRAMES_10_MIN),
        source,
    );
    let count = range.end - range.start;
    assert!((733..=734).contains(&count), "{count}");
    assert_eq!(range.start, 14_400_000);
}

#[test]
fn w7_level_is_capped_for_a_short_track() {
    // 1000 フレームは段 8、9、10 を作る
    let peaks = build_mono(&vec![0.0; 1000]);
    assert_eq!(peaks.levels(), 8..=10);
    assert_eq!(
        select_level(48000, 0.5, *peaks.levels().end()),
        PeakSource::Level(10)
    );
}

#[test]
fn w7_visible_range_is_clamped_to_the_track() {
    // 表示範囲が音源の終わりを越えても、存在するブロックだけを返す (1000 フレーム = ブロック 0〜3)
    let range = visible_range(
        Seconds(0.0),
        1000.0,
        0.5,
        48000,
        FrameCount(1000),
        PeakSource::Level(8),
    );
    assert_eq!(range, 0..4);
    let samples = visible_range(
        Seconds(0.0),
        1000.0,
        0.5,
        48000,
        FrameCount(1000),
        PeakSource::Samples,
    );
    assert_eq!(samples, 0..1000);
    // 表示範囲が音源の後ろだけなら空
    let beyond = visible_range(
        Seconds(10.0),
        1000.0,
        100.0,
        48000,
        FrameCount(1000),
        PeakSource::Level(8),
    );
    assert!(beyond.is_empty());
    // 負の開始時刻は 0 から数える。 [-1.0, 1.0) 秒は 0 秒以上のサンプルすべて
    let negative = visible_range(
        Seconds(-1.0),
        200.0,
        100.0,
        48000,
        FrameCount(1000),
        PeakSource::Samples,
    );
    assert_eq!(negative, 0..1000);
    // [-1.0, 0.0) 秒はサンプルを含まないので空
    let before = visible_range(
        Seconds(-1.0),
        100.0,
        100.0,
        48000,
        FrameCount(1000),
        PeakSource::Samples,
    );
    assert!(before.is_empty());
    // 幅が 0 なら空
    let zero = visible_range(
        Seconds(0.0),
        0.0,
        100.0,
        48000,
        FrameCount(1000),
        PeakSource::Level(8),
    );
    assert!(zero.is_empty());
}

#[test]
fn w8_tail_block_uses_only_existing_samples() {
    // サンプル 0〜255 が 0.5、256〜299 が 0.25
    let mut samples = vec![0.5_f32; 256];
    samples.extend(vec![0.25_f32; 44]);
    let peaks = build_mono(&samples);
    assert_eq!(peaks.levels(), 8..=9);
    assert_eq!(peaks.block(0, 8, 1), (0.25, 0.25));
    assert_eq!(peaks.block(0, 9, 0), (0.25, 0.5));
}

/// 段 5 の検証用の合成信号。 チャンネルごとに別の値になる。
fn synthetic_stereo(frames: usize) -> Vec<f32> {
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let left = ((frame * 37 % 101) as f32 - 50.0) / 100.0;
        let right = ((frame * 53 % 89) as f32 - 44.0) / 100.0 + 0.5;
        samples.extend([left, right]);
    }
    samples
}

fn channel_samples(samples: &[f32], channels: usize, channel: usize) -> Vec<f32> {
    samples
        .iter()
        .skip(channel)
        .step_by(channels)
        .copied()
        .collect()
}

fn direct_min_max(values: &[f32]) -> (f32, f32) {
    values
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), &value| {
            (min.min(value), max.max(value))
        })
}

#[test]
fn zoomed_level_blocks_match_direct_min_max_per_channel() {
    // 100 フレーム = 段 5 のブロック 4 つ (最後は 4 サンプル)
    let samples = synthetic_stereo(100);
    let peaks = WaveformPeaks::build(&samples, 2, &Recorder::new()).unwrap();
    assert_eq!(ZOOMED_LEVEL, 5);
    for channel in 0..2_usize {
        let values = channel_samples(&samples, 2, channel);
        for index in 0..4_usize {
            let first = index * 32;
            let last = (first + 32).min(100);
            assert_eq!(
                peaks.block(channel as u16, ZOOMED_LEVEL, index as u64),
                direct_min_max(&values[first..last]),
                "channel {channel} block {index}"
            );
        }
    }
    // チャンネル 0 と 1 は値が違う (混ざっていない)
    assert_ne!(
        peaks.block(0, ZOOMED_LEVEL, 0),
        peaks.block(1, ZOOMED_LEVEL, 0)
    );
    // 最後のブロックはサンプル 96〜99 だけ
    let right = channel_samples(&samples, 2, 1);
    assert_eq!(
        peaks.block(1, ZOOMED_LEVEL, 3),
        direct_min_max(&right[96..100])
    );
}

#[test]
fn zoomed_level_covers_a_multi_block_track() {
    // 段 8 の 2 ブロック + 端数 (700 フレーム)。 段 5 は 22 ブロック
    let samples = synthetic_stereo(700);
    let peaks = WaveformPeaks::build(&samples, 2, &Recorder::new()).unwrap();
    for channel in 0..2_usize {
        let values = channel_samples(&samples, 2, channel);
        for index in 0..22_usize {
            let first = index * 32;
            let last = (first + 32).min(700);
            assert_eq!(
                peaks.block(channel as u16, ZOOMED_LEVEL, index as u64),
                direct_min_max(&values[first..last]),
            );
        }
    }
}

#[test]
fn levels_8_and_above_equal_the_direct_values() {
    let samples = synthetic_stereo(2000);
    let peaks = WaveformPeaks::build(&samples, 2, &Recorder::new()).unwrap();
    // 2000 フレームは段 8 (8 ブロック) から段 11 (1 ブロック) まで
    assert_eq!(peaks.levels(), 8..=11);
    for channel in 0..2_usize {
        let values = channel_samples(&samples, 2, channel);
        for level in peaks.levels() {
            let size = 1_usize << level;
            for index in 0..2000_usize.div_ceil(size) {
                let first = index * size;
                let last = (first + size).min(2000);
                assert_eq!(
                    peaks.block(channel as u16, level, index as u64),
                    direct_min_max(&values[first..last]),
                    "channel {channel} level {level} block {index}"
                );
            }
        }
    }
}

#[test]
fn build_progress_sequence_is_unchanged() {
    // 200000 フレームは段 8 のブロックが 782 個。 256 ブロックごと (最後のブロックの前) に通知する
    let observer = Recorder::new();
    WaveformPeaks::build(&vec![0.0_f32; 200_000], 1, &observer).unwrap();
    let expected = vec![
        (Stage::Peaks, 65_536.0 / 200_000.0),
        (Stage::Peaks, 131_072.0 / 200_000.0),
        (Stage::Peaks, 196_608.0 / 200_000.0),
        (Stage::Peaks, 1.0),
    ];
    assert_eq!(*observer.calls.lock().unwrap(), expected);
}

#[test]
fn zoomed_level_is_empty_or_single_block_for_tiny_tracks() {
    let empty = build_mono(&[]);
    assert_eq!(empty.zoomed_bytes(), 0);
    for frames in [1_usize, 31, 32] {
        let samples: Vec<f32> = (0..frames).map(|frame| frame as f32 / 100.0).collect();
        let peaks = build_mono(&samples);
        assert_eq!(peaks.zoomed_bytes(), 8, "frames {frames}");
        assert_eq!(
            peaks.block(0, ZOOMED_LEVEL, 0),
            (0.0, (frames - 1) as f32 / 100.0)
        );
    }
    assert_eq!(build_mono(&[0.0; 33]).zoomed_bytes(), 16);
}

#[test]
fn zoomed_bytes_is_one_sixteenth_of_the_pcm() {
    // チャンネルごとに ceil(frames / 32) ブロック × 8 バイト
    let frames = 6400;
    let samples = vec![0.0_f32; frames * 2];
    let peaks = WaveformPeaks::build(&samples, 2, &Recorder::new()).unwrap();
    assert_eq!(peaks.zoomed_bytes(), 2 * 200 * 8);
    let pcm_bytes = frames * 2 * 4;
    assert_eq!(peaks.zoomed_bytes() * 16, pcm_bytes);
    // 10 分・48 kHz・ステレオ。 式で計算する (メモリを使わない)
    let frames_10_min = FRAMES_10_MIN as usize;
    let zoomed_10_min = 2 * frames_10_min.div_ceil(32) * 8;
    let pcm_10_min = frames_10_min * 2 * 4;
    assert!(zoomed_10_min * 8 <= pcm_10_min);
    assert_eq!(zoomed_10_min, 14_400_000);
    assert_eq!(pcm_10_min, 230_400_000);
}

#[test]
fn zoomed_level_build_is_cancellable() {
    let observer = Recorder::cancelling_from(f64::MIN_POSITIVE);
    assert!(WaveformPeaks::build(&vec![0.0_f32; 200_000], 1, &observer).is_none());
}

#[test]
fn zoomed_source_boundaries_at_48khz() {
    // s = 256 ちょうどは段 8、直下 (188 px/秒、s ≈ 255.3) は段 5
    assert_eq!(select_zoomed_source(48000, 187.5, 25), PeakSource::Level(8));
    assert_eq!(select_zoomed_source(48000, 188.0, 25), PeakSource::Level(5));
    // s = 32 ちょうど (1500 px/秒) は段 5、直下 (1501 px/秒) と s = 1、s < 1 は Samples
    assert_eq!(
        select_zoomed_source(48000, 1500.0, 25),
        PeakSource::Level(5)
    );
    assert_eq!(select_zoomed_source(48000, 1501.0, 25), PeakSource::Samples);
    assert_eq!(
        select_zoomed_source(48000, 48000.0, 25),
        PeakSource::Samples
    );
    assert_eq!(
        select_zoomed_source(48000, 96000.0, 25),
        PeakSource::Samples
    );
}

#[test]
fn zoomed_source_ignores_invalid_input() {
    for pixels_per_second in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            select_zoomed_source(48000, pixels_per_second, 25),
            PeakSource::Samples,
            "{pixels_per_second}"
        );
    }
    // 段を持たない (max_level が 8 未満) ときは、s が 32 以上 256 未満でも Samples
    assert_eq!(select_zoomed_source(48000, 1000.0, 7), PeakSource::Samples);
}

#[test]
fn zoomed_source_equals_select_level_from_256_samples_per_pixel() {
    // 期待値は select_level の既存のテスト (w2、w3) と 1 px あたりのサンプル数の計算から求めた literal
    for (sample_rate, pixels_per_second, max_level, expected) in [
        (48000, 187.5, 25, PeakSource::Level(8)),
        (48000, 93.75, 25, PeakSource::Level(9)),
        (48000, 94.0, 25, PeakSource::Level(8)),
        (48000, 0.5, 22, PeakSource::Level(16)),
        (48000, 0.5, 15, PeakSource::Level(15)),
        (131072, 1.0, 25, PeakSource::Level(17)),
        (131071, 1.0, 25, PeakSource::Level(16)),
        // s = 441 は 2^8 以上 2^9 未満
        (44100, 100.0, 25, PeakSource::Level(8)),
    ] {
        assert_eq!(
            select_zoomed_source(sample_rate, pixels_per_second, max_level),
            expected,
            "{sample_rate} {pixels_per_second} {max_level}"
        );
    }
}

#[test]
fn nan_samples_are_ignored_and_all_nan_blocks_stay_empty() {
    // 300 フレームのモノラル。 段 5 のブロックは 10 個 (サンプル 0..32、32..64、...、288..300)
    let mut samples = vec![0.0_f32; 300];
    // ブロック 0 (0..32) はすべて NaN
    samples[..32].fill(f32::NAN);
    // ブロック 1 (32..64) は 0.25 を基本に、NaN と -0.5 を含む
    samples[32..64].fill(0.25);
    samples[40] = f32::NAN;
    samples[50] = -0.5;
    // サンプル 256..300 (段 5 のブロック 8、9) はすべて NaN
    samples[256..].fill(f32::NAN);
    let peaks = build_mono(&samples);
    let empty = (f32::INFINITY, f32::NEG_INFINITY);
    assert_eq!(peaks.block(0, ZOOMED_LEVEL, 0), empty);
    assert_eq!(peaks.block(0, ZOOMED_LEVEL, 1), (-0.5, 0.25));
    assert_eq!(peaks.block(0, ZOOMED_LEVEL, 2), (0.0, 0.0));
    assert_eq!(peaks.block(0, ZOOMED_LEVEL, 8), empty);
    assert_eq!(peaks.block(0, ZOOMED_LEVEL, 9), empty);
    // 段 8: ブロック 0 は NaN のブロックを無視してまとめ、ブロック 1 は全部 NaN
    assert_eq!(peaks.block(0, 8, 0), (-0.5, 0.25));
    assert_eq!(peaks.block(0, 8, 1), empty);
    // 段 9: 全部 NaN のブロックは結果に影響しない
    assert_eq!(peaks.block(0, 9, 0), (-0.5, 0.25));
}

/// f098 の前の実装を凍結した比べる相手 (`select_level`)。 段の最小は 8。
fn reference_select_level(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> PeakSource {
    const MIN_LEVEL: u32 = 8;
    if !(pixels_per_second.is_finite() && pixels_per_second > 0.0) || max_level < MIN_LEVEL {
        return PeakSource::Samples;
    }
    let samples_per_pixel = f64::from(sample_rate) / pixels_per_second;
    if samples_per_pixel < f64::from(1_u32 << MIN_LEVEL) {
        return PeakSource::Samples;
    }
    let mut level = MIN_LEVEL;
    while level < max_level && 2_f64.powi(level as i32 + 1) <= samples_per_pixel {
        level += 1;
    }
    PeakSource::Level(level)
}

/// f098 の前の実装を凍結した比べる相手 (`select_zoomed_source`)。
fn reference_select_zoomed_source(
    sample_rate: u32,
    pixels_per_second: f64,
    max_level: u32,
) -> PeakSource {
    const MIN_LEVEL: u32 = 8;
    const ZOOMED_LEVEL: u32 = 5;
    if !(pixels_per_second.is_finite() && pixels_per_second > 0.0) || max_level < MIN_LEVEL {
        return PeakSource::Samples;
    }
    let samples_per_pixel = f64::from(sample_rate) / pixels_per_second;
    if samples_per_pixel >= f64::from(1_u32 << ZOOMED_LEVEL)
        && samples_per_pixel < f64::from(1_u32 << MIN_LEVEL)
    {
        return PeakSource::Level(ZOOMED_LEVEL);
    }
    reference_select_level(sample_rate, pixels_per_second, max_level)
}

#[test]
fn d2_selection_matches_the_previous_implementation_for_every_input() {
    let mut checked = 0_usize;
    let mut compared_with_literal = 0_usize;
    for sample_rate in [44100_u32, 48000, 1] {
        let mut zoom_factors = vec![
            0.0,
            -1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MIN_POSITIVE,
            f64::MAX,
        ];
        // 1 px あたりのサンプル数 s が境界とその隣になる拡大率 (1 ulp 上と下を含む)
        for samples_per_pixel in [
            31.0,
            32.0,
            33.0,
            255.0,
            256.0,
            257.0,
            512.0,
            1024.0,
            1_048_576.0,
        ] {
            let exact = f64::from(sample_rate) / samples_per_pixel;
            zoom_factors.extend([exact.next_down(), exact, exact.next_up()]);
        }
        for pixels_per_second in zoom_factors {
            for max_level in [0_u32, 7, 8, 9, 12, 1023, 1024, u32::MAX] {
                // 拡大率が正の有限値で s が無限大 (MIN_POSITIVE) かつ max_level が 1024 以上の組は、
                // 比べる相手が段 1023 を超えて数え続ける (max_level が大きいと panic する) ため、
                // literal と比べる。 sample_rate が 1 のときは拡大率が f64::MIN_POSITIVE でも
                // s が有限なので、この組に入らない
                if max_level >= 1024
                    && pixels_per_second.is_finite()
                    && pixels_per_second > 0.0
                    && (f64::from(sample_rate) / pixels_per_second).is_infinite()
                {
                    assert_eq!(
                        select_level(sample_rate, pixels_per_second, max_level),
                        PeakSource::Level(1023),
                        "select_level {sample_rate} {pixels_per_second} {max_level}"
                    );
                    assert_eq!(
                        select_zoomed_source(sample_rate, pixels_per_second, max_level),
                        PeakSource::Level(1023),
                        "select_zoomed_source {sample_rate} {pixels_per_second} {max_level}"
                    );
                    compared_with_literal += 1;
                } else {
                    assert_eq!(
                        select_level(sample_rate, pixels_per_second, max_level),
                        reference_select_level(sample_rate, pixels_per_second, max_level),
                        "select_level {sample_rate} {pixels_per_second} {max_level}"
                    );
                    assert_eq!(
                        select_zoomed_source(sample_rate, pixels_per_second, max_level),
                        reference_select_zoomed_source(sample_rate, pixels_per_second, max_level),
                        "select_zoomed_source {sample_rate} {pixels_per_second} {max_level}"
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 3 * (7 + 9 * 3) * 8);
    // sample_rate が 44100 と 48000 の MIN_POSITIVE で、max_level が 1024 と u32::MAX の組
    assert_eq!(compared_with_literal, 4);
}

/// 1 秒以内に返ることを確かめて、`select_level` と `select_zoomed_source` の戻り値を返す。
fn timed_selections(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> [PeakSource; 2] {
    [select_level, select_zoomed_source].map(|select| {
        let started = Instant::now();
        let source = select(sample_rate, pixels_per_second, max_level);
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "{sample_rate} {pixels_per_second} {max_level}: {elapsed:?}"
        );
        source
    })
}

#[test]
fn infinite_samples_per_pixel_stops_at_level_1023() {
    for sample_rate in [44100_u32, 48000] {
        // s は f64 の最大値を超えて無限大になる
        assert!((f64::from(sample_rate) / f64::MIN_POSITIVE).is_infinite());
        for (max_level, expected) in [
            (0_u32, PeakSource::Samples),
            (7, PeakSource::Samples),
            (8, PeakSource::Level(8)),
            (1022, PeakSource::Level(1022)),
            (1023, PeakSource::Level(1023)),
            (1024, PeakSource::Level(1023)),
            (2_147_483_647, PeakSource::Level(1023)),
            (2_147_483_648, PeakSource::Level(1023)),
            (u32::MAX, PeakSource::Level(1023)),
        ] {
            assert_eq!(
                timed_selections(sample_rate, f64::MIN_POSITIVE, max_level),
                [expected; 2],
                "{sample_rate} {max_level}"
            );
        }
    }
}

#[test]
fn finite_samples_per_pixel_near_the_f64_limit_is_unchanged() {
    // 拡大率が f64::MIN_POSITIVE でも、sample_rate が 1 なら s は 2^1022 で有限
    let mut cases = vec![(1_u32, f64::MIN_POSITIVE, 1022_u32)];
    for sample_rate in [44100_u32, 48000] {
        // s がちょうど 2^1023 になる拡大率。 割り算は正確
        let at_1023 = f64::from(sample_rate) / 2_f64.powi(1023);
        assert_eq!(f64::from(sample_rate) / at_1023, 2_f64.powi(1023));
        // s が 2^1024 で無限大になる拡大率。 1 ulp 上では s が f64 の最大値になる
        let overflowing = at_1023 / 2.0;
        assert!((f64::from(sample_rate) / overflowing).is_infinite());
        assert_eq!(f64::from(sample_rate) / overflowing.next_up(), f64::MAX);
        cases.extend([
            (sample_rate, at_1023.next_up(), 1022),
            (sample_rate, at_1023, 1023),
            (sample_rate, at_1023.next_down(), 1023),
            (sample_rate, overflowing.next_up(), 1023),
        ]);
    }
    for (sample_rate, pixels_per_second, expected_level) in cases {
        for (max_level, expected) in [
            (7_u32, PeakSource::Samples),
            (8, PeakSource::Level(8)),
            (1021, PeakSource::Level(1021)),
            (1023, PeakSource::Level(expected_level)),
            (1024, PeakSource::Level(expected_level)),
            (u32::MAX, PeakSource::Level(expected_level)),
        ] {
            let message = format!("{sample_rate} {pixels_per_second} {max_level}");
            assert_eq!(
                select_level(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
            assert_eq!(
                select_zoomed_source(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
            assert_eq!(
                reference_select_level(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
            assert_eq!(
                reference_select_zoomed_source(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
        }
    }
}

#[test]
fn invalid_zoom_reads_samples_even_with_the_largest_max_level() {
    for pixels_per_second in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            timed_selections(48000, pixels_per_second, u32::MAX),
            [PeakSource::Samples; 2],
            "{pixels_per_second}"
        );
    }
}
