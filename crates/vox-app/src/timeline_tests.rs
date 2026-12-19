//! 上段のタイムラインの波形の縦線 (`waveform_columns`) のテスト。
//! 拡大したときに読む量 (R1・R2) と、今の描き方との見た目の差 (V1〜V3) を確かめる (f085)。
//!
//! 今の描き方は `reference_waveform_columns` に凍結した写しで残し、比べる相手にする。
//! 期待値を本番の関数で計算しない。

use std::path::PathBuf;

use eframe::egui::Color32;
use vox_core::{Flow, LoadObserver, Stage};
use vox_core::{
    FrameCount, FrameOffset, PeakSource, Seconds, Source, SourceFrame, SourceHash, TrackTimebase,
    WaveformPeaks, select_level, visible_range,
};

use crate::time_axis::TimeAxis;
use crate::timeline::{Column, LaneSource, waveform_columns, waveform_columns_counted};

const RATE: u32 = 48_000;
/// 表示の幅 (px)。
const WIDTH: f64 = 1000.0;
/// 長い音源のフレーム数。 32 の倍数でも 256 の倍数でもない。
const LONG_FRAMES: usize = 700_001;

/// 1 px あたりのサンプル数 `samples_per_pixel` に対応する拡大率 (px/秒)。
fn pps(samples_per_pixel: f64) -> f64 {
    f64::from(RATE) / samples_per_pixel
}

struct Silent;

impl LoadObserver for Silent {
    fn progress(&self, _stage: Stage, _fraction: f64) -> Flow {
        Flow::Continue
    }
}

/// 疑似乱数 (線形合同法)。
fn next_random(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

/// 合成信号。 短い周期の正弦波に、ところどころ尖ったサンプルを足す。
/// チャンネルごとに周期と尖る位置が違うので、別のチャンネルの値が混ざると見つかる。
fn synthetic_samples(frames: usize, channels: usize) -> Vec<f32> {
    let mut samples = vec![0.0_f32; frames * channels];
    for channel in 0..channels {
        let period = 7.3 + 4.4 * channel as f64;
        let mut state = 12_345 + channel as u64 * 777;
        for frame in 0..frames {
            let mut value = 0.3 * (frame as f64 * std::f64::consts::TAU / period).sin() as f32;
            let random = next_random(&mut state);
            if random.is_multiple_of(37) {
                value = if random.is_multiple_of(2) { 0.9 } else { -0.9 }
                    * (0.5 + (random % 5) as f32 / 10.0);
            }
            samples[frame * channels + channel] = value;
        }
    }
    samples
}

/// 音源 1 つ分のデータ。
struct Fixture {
    source: Source,
    samples: Vec<f32>,
    peaks: WaveformPeaks,
}

impl Fixture {
    fn new(frames: usize, channels: u16) -> Self {
        let samples = synthetic_samples(frames, usize::from(channels));
        let peaks = WaveformPeaks::build(&samples, channels, &Silent).expect("キャンセルしない");
        Self {
            source: Source {
                hash: SourceHash([0; 32]),
                path: PathBuf::new(),
                sample_rate: RATE,
                channels,
                frames: FrameCount(frames as u64),
            },
            samples,
            peaks,
        }
    }

    fn lane(&self, offset: i64) -> LaneSource<'_> {
        LaneSource {
            source: &self.source,
            offset: FrameOffset(offset),
            samples: &self.samples,
            peaks: &self.peaks,
            color: Color32::WHITE,
        }
    }
}

/// 今の描き方 (f085 の前の `waveform_columns`) の凍結した写し。 読んだ数も返す。
/// 段は `select_level` で選ぶ。 本番の `waveform_columns` を直しても、これは直さない。
fn reference_waveform_columns_counted(
    vp: &TimeAxis,
    lane: &LaneSource<'_>,
    channel: usize,
) -> (Vec<Column>, usize) {
    let source = lane.source;
    let channels = usize::from(source.channels);
    let max_level = *lane.peaks.levels().end();
    let kind = select_level(source.sample_rate, vp.pixels_per_second, max_level);
    let timebase = TrackTimebase::new(source.sample_rate, lane.offset);
    let frame_time = |frame: u64| timebase.seconds_at_source(SourceFrame(frame));
    let range = visible_range(
        Seconds(vp.start_sec.0 - timebase.offset_seconds().0),
        vp.width_px,
        vp.pixels_per_second,
        source.sample_rate,
        source.frames,
        kind,
    );
    let mut reads = 0_usize;
    let mut columns: Vec<Column> = Vec::new();
    let mut add = |x: f64, min: f32, max: f32| {
        let column = x.floor();
        match columns.last_mut() {
            Some(last) if last.x == column => {
                last.min = last.min.min(min);
                last.max = last.max.max(max);
            }
            _ => columns.push(Column {
                x: column,
                min,
                max,
            }),
        }
    };
    match kind {
        PeakSource::Samples => {
            let mut previous: Option<f32> = None;
            for frame in range {
                reads += 1;
                let value = lane.samples[frame as usize * channels + channel];
                let x = vp.time_to_x(frame_time(frame));
                if let Some(prev) = previous {
                    add(x, prev.min(value), prev.max(value));
                }
                add(x, value, value);
                previous = Some(value);
            }
        }
        PeakSource::Level(level) => {
            for block in range {
                reads += 1;
                let (min, max) = lane.peaks.block(channel as u16, level, block);
                let x = vp.time_to_x(frame_time(block << level));
                add(x, min, max);
            }
        }
    }
    (columns, reads)
}

fn reference_waveform_columns(vp: &TimeAxis, lane: &LaneSource<'_>, channel: usize) -> Vec<Column> {
    reference_waveform_columns_counted(vp, lane, channel).0
}

/// 表示の中の列 (表示幅の左端の列から右端の列まで) か。 列の左端 x が 0 以上、表示幅未満。
fn is_inside(column: &Column, width_px: f64) -> bool {
    column.x >= 0.0 && column.x < width_px
}

/// 列 `x` と左右の隣の列 (表示の外の列を含む) の (最小, 最大) をまとめた範囲。 どれもなければ `None`。
fn neighborhood(columns: &[Column], x: f64) -> Option<(f32, f32)> {
    columns
        .iter()
        .filter(|column| (column.x - x).abs() <= 1.0)
        .map(|column| (column.min, column.max))
        .reduce(|(min, max), (lo, hi)| (min.min(lo), max.max(hi)))
}

/// 表示の中の列について、縦線を描く列 (x) の集合が同じで、各列の (最小, 最大) の範囲が
/// 相手の同じ列と左右の隣の列の範囲を合わせた範囲に収まる (両向き) ことを確かめる。
fn assert_within_one_column(new: &[Column], old: &[Column], width_px: f64, label: &str) {
    let new_xs: Vec<f64> = new
        .iter()
        .filter(|c| is_inside(c, width_px))
        .map(|c| c.x)
        .collect();
    let old_xs: Vec<f64> = old
        .iter()
        .filter(|c| is_inside(c, width_px))
        .map(|c| c.x)
        .collect();
    assert_eq!(new_xs, old_xs, "{label}: 縦線を描く列の集合");
    for column in new.iter().filter(|c| is_inside(c, width_px)) {
        let (lo, hi) = neighborhood(old, column.x).expect("同じ列が今の描き方にもある");
        assert!(
            lo <= column.min && column.max <= hi,
            "{label}: 新しい列 {} ({}, {}) が今の ±1 列 ({lo}, {hi}) に収まらない",
            column.x,
            column.min,
            column.max
        );
    }
    for column in old.iter().filter(|c| is_inside(c, width_px)) {
        let (lo, hi) = neighborhood(new, column.x).expect("同じ列が新しい描き方にもある");
        assert!(
            lo <= column.min && column.max <= hi,
            "{label}: 今の列 {} ({}, {}) が新しい ±1 列 ({lo}, {hi}) に収まらない",
            column.x,
            column.min,
            column.max
        );
    }
}

/// 表示の開始時刻の決め方。
#[derive(Debug, Clone, Copy)]
enum Anchor {
    /// 音源の先頭が表示の x = 300 に来る。
    SourceStart,
    /// 表示の開始が音源の先頭より前 (100 px 前)。
    BeforeSource,
    /// 表示の左端に音源の途中が来る。
    MidSource,
    /// 音源の終わりが表示の x = 600 に来る。
    SourceEnd,
}

/// 音源の先頭の出力時刻 (秒)。
fn source_start_sec(offset: i64) -> f64 {
    offset as f64 / f64::from(RATE)
}

fn viewport(
    anchor: Anchor,
    frames: usize,
    offset: i64,
    pixels_per_second: f64,
    width_px: f64,
    jitter_px: f64,
) -> TimeAxis {
    let start = source_start_sec(offset);
    let end = source_start_sec(offset + frames as i64);
    let px = |pixels: f64| pixels / pixels_per_second;
    let start_sec = match anchor {
        Anchor::SourceStart => start - px(300.0),
        Anchor::BeforeSource => start - px(100.0),
        Anchor::MidSource => start + 0.5 * (end - start) + 0.1234,
        Anchor::SourceEnd => end - px(600.0),
    } + px(jitter_px);
    TimeAxis {
        start_sec: Seconds(start_sec),
        pixels_per_second,
        width_px,
    }
}

const ANCHORS: [Anchor; 4] = [
    Anchor::SourceStart,
    Anchor::BeforeSource,
    Anchor::MidSource,
    Anchor::SourceEnd,
];
const OFFSETS: [i64; 3] = [5_001, 0, -7_001];

/// 見えている範囲を 1 px あたり `samples_per_pixel` サンプルにして、既定の開始位置で読む量を数える。
fn reads_per_column(samples_per_pixel: f64) -> (f64, f64) {
    let fixture = Fixture::new(LONG_FRAMES, 1);
    let lane = fixture.lane(0);
    let vp = viewport(
        Anchor::MidSource,
        LONG_FRAMES,
        0,
        pps(samples_per_pixel),
        WIDTH,
        0.0,
    );
    let (columns, reads) = waveform_columns_counted(&vp, &lane, 0);
    assert!(
        columns.len() > 900,
        "表示の中がほぼ埋まる: {}",
        columns.len()
    );
    let (_, old_reads) = reference_waveform_columns_counted(&vp, &lane, 0);
    (reads as f64 / WIDTH, old_reads as f64 / WIDTH)
}

#[test]
fn r1_reads_at_most_32_per_column_at_every_zoom() {
    // 256 の直下・256 ちょうど・32 の直上・32 ちょうど・32 の直下・1
    for samples_per_pixel in [255.99, 256.0, 32.01, 32.0, 31.99, 1.0] {
        let (per_column, _) = reads_per_column(samples_per_pixel);
        assert!(
            per_column <= 32.0,
            "s = {samples_per_pixel}: 列 1 つあたり {per_column}"
        );
    }
}

#[test]
fn r1_the_reference_reads_more_than_32_per_column_just_below_256() {
    // このテストが意味を持つ証拠: 今の描き方は 256 の直下で上限を超える
    let (_, old_per_column) = reads_per_column(255.99);
    assert!(old_per_column > 32.0, "今の描き方: {old_per_column}");
}

#[test]
fn r2_the_limit_holds_in_frames_whose_range_changes() {
    let fixture = Fixture::new(LONG_FRAMES, 1);
    let lane = fixture.lane(0);
    let base = viewport(Anchor::MidSource, LONG_FRAMES, 0, pps(255.99), WIDTH, 0.0);
    let mut scrolled = base;
    scrolled.start_sec = Seconds(base.start_sec.0 + 123.4 / base.pixels_per_second);
    let mut zoomed_in = base;
    zoomed_in.pixels_per_second = pps(100.5);
    let mut zoomed_in_more = base;
    zoomed_in_more.pixels_per_second = pps(33.0);
    let shifted_lane = fixture.lane(-9_999);
    // 範囲を変えないフレームの後に、横のスクロール、拡大率の変更、開始位置補正の変更
    let frames: [(&str, &TimeAxis, &LaneSource<'_>); 7] = [
        ("初回", &base, &lane),
        ("変えないフレーム", &base, &lane),
        ("スクロール", &scrolled, &lane),
        ("拡大率 1", &zoomed_in, &lane),
        ("拡大率 2", &zoomed_in_more, &lane),
        ("開始位置補正", &base, &shifted_lane),
        ("もとに戻す", &base, &lane),
    ];
    for (label, vp, lane) in frames {
        let (columns, reads) = waveform_columns_counted(vp, lane, 0);
        assert!(columns.len() > 900, "{label}: 表示の中が埋まる");
        let per_column = reads as f64 / WIDTH;
        assert!(per_column <= 32.0, "{label}: 列 1 つあたり {per_column}");
    }
}

#[test]
fn v1_columns_stay_within_one_column_of_the_reference_below_256_samples_per_pixel() {
    for channels in [1_u16, 2] {
        let fixture = Fixture::new(LONG_FRAMES, channels);
        for samples_per_pixel in [255.99, 128.0, 32.0, 31.99, 1.0] {
            for offset in OFFSETS {
                let lane = fixture.lane(offset);
                for anchor in ANCHORS {
                    for width in [WIDTH, 777.5] {
                        for jitter in [0.0, 0.37] {
                            let vp = viewport(
                                anchor,
                                LONG_FRAMES,
                                offset,
                                pps(samples_per_pixel),
                                width,
                                jitter,
                            );
                            for channel in 0..usize::from(channels) {
                                let new = waveform_columns(&vp, &lane, channel);
                                let old = reference_waveform_columns(&vp, &lane, channel);
                                assert!(!old.is_empty(), "比べる列がある");
                                assert_within_one_column(
                                    &new,
                                    &old,
                                    width,
                                    &format!(
                                        "ch {channel}/{channels} s {samples_per_pixel} offset {offset} {anchor:?} width {width} jitter {jitter}"
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn v1_the_two_channels_of_stereo_do_not_mix() {
    let fixture = Fixture::new(LONG_FRAMES, 2);
    let lane = fixture.lane(0);
    let vp = viewport(Anchor::MidSource, LONG_FRAMES, 0, pps(100.0), WIDTH, 0.0);
    let left = waveform_columns(&vp, &lane, 0);
    let right = waveform_columns(&vp, &lane, 1);
    assert_ne!(left, right);
    // チャンネル 1 の列は、チャンネル 1 だけのモノラルの音源の列と同じ
    let mono_samples: Vec<f32> = fixture.samples.iter().skip(1).step_by(2).copied().collect();
    let mono_peaks = WaveformPeaks::build(&mono_samples, 1, &Silent).expect("キャンセルしない");
    let mono_source = Source {
        channels: 1,
        ..fixture.source.clone()
    };
    let mono_lane = LaneSource {
        source: &mono_source,
        offset: FrameOffset(0),
        samples: &mono_samples,
        peaks: &mono_peaks,
        color: Color32::WHITE,
    };
    assert_eq!(right, waveform_columns(&vp, &mono_lane, 0));
}

#[test]
fn v1_a_source_shorter_than_one_block_or_empty_draws_without_panic() {
    for frames in [0_usize, 1, 10, 31, 32, 33, 100] {
        let fixture = Fixture::new(frames, 2);
        let lane = fixture.lane(0);
        for samples_per_pixel in [255.99, 100.0, 32.0, 31.99, 1.0] {
            let vp = TimeAxis {
                start_sec: Seconds(-0.002),
                pixels_per_second: pps(samples_per_pixel),
                width_px: WIDTH,
            };
            for channel in 0..2 {
                let new = waveform_columns(&vp, &lane, channel);
                let old = reference_waveform_columns(&vp, &lane, channel);
                assert_within_one_column(
                    &new,
                    &old,
                    WIDTH,
                    &format!("frames {frames} s {samples_per_pixel} ch {channel}"),
                );
                assert_eq!(new.is_empty(), frames == 0);
            }
        }
    }
}

#[test]
fn v1_the_last_block_shorter_than_32_covers_the_last_sample() {
    // 音源の長さが 32 の倍数でない: 最後のブロックの最大が最後のサンプル (尖り) を含む
    let frames = 32 * 40 + 7;
    let mut samples = vec![0.0_f32; frames];
    samples[frames - 1] = 0.75;
    samples[32 * 40 + 2] = -0.5;
    let peaks = WaveformPeaks::build(&samples, 1, &Silent).expect("キャンセルしない");
    let source = Source {
        hash: SourceHash([0; 32]),
        path: PathBuf::new(),
        sample_rate: RATE,
        channels: 1,
        frames: FrameCount(frames as u64),
    };
    let lane = LaneSource {
        source: &source,
        offset: FrameOffset(0),
        samples: &samples,
        peaks: &peaks,
        color: Color32::WHITE,
    };
    // 1 px あたり 100 サンプル。 音源の全体が表示に入る
    let vp = TimeAxis {
        start_sec: Seconds(0.0),
        pixels_per_second: pps(100.0),
        width_px: WIDTH,
    };
    let columns = waveform_columns(&vp, &lane, 0);
    let last = columns.last().expect("列がある");
    // 最後のサンプル (フレーム 1286) は x = 12 の列。 その列の最大が最後のサンプルの 0.75
    assert_eq!(last.x, 12.0);
    assert_eq!(last.max, 0.75);
    assert!(columns.iter().any(|c| c.min == -0.5));
}

#[test]
fn v2_columns_below_one_sample_per_pixel_are_exactly_the_reference() {
    // 1 の直上 (s = 1.01) と直下 (s = 0.99)
    for channels in [1_u16, 2] {
        let fixture = Fixture::new(LONG_FRAMES, channels);
        for samples_per_pixel in [1.01, 0.99, 0.25] {
            for offset in OFFSETS {
                let lane = fixture.lane(offset);
                for anchor in ANCHORS {
                    let vp = viewport(
                        anchor,
                        LONG_FRAMES,
                        offset,
                        pps(samples_per_pixel),
                        WIDTH,
                        0.37,
                    );
                    for channel in 0..usize::from(channels) {
                        let new = waveform_columns(&vp, &lane, channel);
                        let old = reference_waveform_columns(&vp, &lane, channel);
                        assert!(!old.is_empty());
                        assert_eq!(new, old, "s {samples_per_pixel} offset {offset} {anchor:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn v3_columns_from_256_samples_per_pixel_are_exactly_the_reference() {
    for channels in [1_u16, 2] {
        let fixture = Fixture::new(LONG_FRAMES, channels);
        for samples_per_pixel in [256.0, 256.5, 300.0, 1024.0, 5000.0] {
            for offset in OFFSETS {
                let lane = fixture.lane(offset);
                for anchor in ANCHORS {
                    let vp = viewport(
                        anchor,
                        LONG_FRAMES,
                        offset,
                        pps(samples_per_pixel),
                        WIDTH,
                        0.37,
                    );
                    for channel in 0..usize::from(channels) {
                        let new = waveform_columns(&vp, &lane, channel);
                        let old = reference_waveform_columns(&vp, &lane, channel);
                        assert!(!old.is_empty());
                        assert_eq!(new, old, "s {samples_per_pixel} offset {offset} {anchor:?}");
                    }
                }
            }
        }
    }
}
