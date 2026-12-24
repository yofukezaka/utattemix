//! 上段のタイムラインの波形の縦線 (`waveform_columns`) のテスト。
//! 拡大したときに読む量 (R1・R2) と、今の描き方との見た目の差 (V1〜V3) を確かめる (f085)。
//!
//! 今の描き方は `reference_waveform_columns` に凍結した写しで残し、比べる相手にする。
//! 期待値を本番の関数で計算しない。
//!
//! 表示の幅が狭いときの読む量と見た目 (N1〜N4) は、f099 の前の実装の凍結した写し
//! `previous_waveform_columns_counted` と、`reference_waveform_columns` を比べる相手にして確かめる。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::Color32;
use vox_core::{
    AnalysisFrames, Cents, FrameClass, FrameCount, FrameOffset, Layered, Note, NoteId, OutputSpan,
    PeakSource, Phrase, Seconds, Source, SourceFrame, SourceHash, SourceRange, TimeMap,
    TimeMapInput, TimeMapParams, TimingLayers, TrackFrame, TrackTimebase, WaveformPeaks,
    ZOOMED_LEVEL, resolve_time_map, select_level, select_zoomed_source, visible_range,
};
use vox_core::{Flow, LoadObserver, Stage};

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
            time_map: None,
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
        time_map: None,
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
        time_map: None,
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

/// f099 の前の `waveform_columns_counted` (b7bbac4) を凍結した写し。 読んだ数も返す。
/// 本番の `waveform_columns_counted` を直しても、これは直さない。 N4 で、幅 1 px を超えるとき
/// と幅 1 px で段 5 でない経路の列が、f099 の前とまったく同じであることを確かめる相手にする。
/// 中で使う `fill_empty_columns` も、写しの中の `previous_fill_empty_columns` に写す。
fn previous_waveform_columns_counted(
    vp: &TimeAxis,
    lane: &LaneSource<'_>,
    channel: usize,
) -> (Vec<Column>, usize) {
    let source = lane.source;
    let channels = usize::from(source.channels);
    let max_level = *lane.peaks.levels().end();
    let kind = select_zoomed_source(source.sample_rate, vp.pixels_per_second, max_level);
    let timebase = TrackTimebase::new(source.sample_rate, lane.offset);
    let frame_time = |frame: u64| timebase.seconds_at_source(SourceFrame(frame));
    let samples = visible_range(
        Seconds(vp.start_sec.0 - timebase.offset_seconds().0),
        vp.width_px,
        vp.pixels_per_second,
        source.sample_rate,
        source.frames,
        PeakSource::Samples,
    );
    let range = match kind {
        PeakSource::Samples => samples.clone(),
        PeakSource::Level(_) if samples.is_empty() => samples.start..samples.start,
        PeakSource::Level(level) => (samples.start >> level)..(((samples.end - 1) >> level) + 1),
    };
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
    let mut reads = 0_usize;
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
        PeakSource::Level(ZOOMED_LEVEL) => {
            let last_x = vp.time_to_x(frame_time(samples.end.saturating_sub(1)));
            let mut last: Option<(f32, f32)> = None;
            for block in range {
                let first_frame = block << ZOOMED_LEVEL;
                let (min, max) = if (block + 1) << ZOOMED_LEVEL > samples.end {
                    let frames = first_frame.max(samples.start)..samples.end;
                    reads += frames.clone().count();
                    frames
                        .map(|frame| lane.samples[frame as usize * channels + channel])
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), value| {
                            (min.min(value), max.max(value))
                        })
                } else {
                    reads += 1;
                    lane.peaks.block(channel as u16, ZOOMED_LEVEL, block)
                };
                add(vp.time_to_x(frame_time(first_frame)), min, max);
                last = Some((min, max));
            }
            if let Some((min, max)) = last {
                add(last_x, min, max);
            }
            previous_fill_empty_columns(&mut columns);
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

/// f099 の前の `fill_empty_columns` (b7bbac4) の凍結した写し。 隣り合う 2 つの列の間が空いているとき、
/// 空いた列を前の列の値で埋める。
fn previous_fill_empty_columns(columns: &mut Vec<Column>) {
    let mut filled: Vec<Column> = Vec::with_capacity(columns.len());
    for column in columns.iter() {
        if let Some(previous) = filled.last().copied() {
            let mut x = previous.x + 1.0;
            while x < column.x {
                filled.push(Column { x, ..previous });
                x += 1.0;
            }
        }
        filled.push(*column);
    }
    *columns = filled;
}

/// 表示の開始を決める位置。 f099 のテストで、表示の幅に合わせて音源の先頭・終わりを置く。
#[derive(Debug, Clone, Copy)]
enum Place {
    /// 音源の途中。
    Mid,
    /// 音源の先頭が表示の幅の `fraction` (0〜1) の位置に来る。 表示の開始は音源の先頭より前。
    SourceStartAt(f64),
    /// 音源の終わりが表示の幅の `fraction` (0〜1) の位置に来る。
    SourceEndAt(f64),
}

/// 表示の開始時刻を `place` で決め、そこから `shift_samples` サンプルだけ後ろにずらした表示。
/// ずらす量を 1 サンプルずつ変えて、ブロックの境と表示の端の関係をすべて通る。
fn placed_viewport(
    place: Place,
    frames: usize,
    offset: i64,
    pixels_per_second: f64,
    width_px: f64,
    shift_samples: u32,
) -> TimeAxis {
    let start = source_start_sec(offset);
    let end = source_start_sec(offset + frames as i64);
    let view_sec = width_px / pixels_per_second;
    let base = match place {
        Place::Mid => start + 0.5 * (end - start) + 0.1234,
        Place::SourceStartAt(fraction) => start - fraction * view_sec,
        Place::SourceEndAt(fraction) => end - fraction * view_sec,
    };
    TimeAxis {
        start_sec: Seconds(base + f64::from(shift_samples) / f64::from(RATE)),
        pixels_per_second,
        width_px,
    }
}

/// 1 px の直上の表示の幅 (表示の中の列が 2 つになる最小の幅)。
fn just_above_one_pixel() -> f64 {
    f64::from_bits(1.0_f64.to_bits() + 1)
}

/// 開始位置を 1 サンプルずつ 64 通りずらす。 右のブロックの見えているサンプルは 0〜31 のすべてを通る。
const SHIFTS: std::ops::Range<u32> = 0..64;

const NARROW_PLACES: [Place; 6] = [
    Place::Mid,
    Place::SourceStartAt(0.3),
    Place::SourceStartAt(0.95),
    Place::SourceEndAt(0.6),
    Place::SourceEndAt(0.05),
    Place::SourceEndAt(0.5),
];

#[test]
fn n1_width_one_pixel_reads_at_most_32_per_lane_channel() {
    let fixture = Fixture::new(LONG_FRAMES, 1);
    let lane = fixture.lane(0);
    // 32 ちょうど・32 の直上・256 の直下
    for samples_per_pixel in [32.0, 32.000_001, 255.9] {
        for place in NARROW_PLACES {
            for shift in SHIFTS {
                let vp = placed_viewport(place, LONG_FRAMES, 0, pps(samples_per_pixel), 1.0, shift);
                let (_, reads) = waveform_columns_counted(&vp, &lane, 0);
                assert!(
                    reads <= 32,
                    "s {samples_per_pixel} {place:?} shift {shift}: 読んだ数 {reads}"
                );
            }
        }
    }
}

#[test]
fn n1_the_previous_implementation_reads_more_than_32_at_width_one_pixel() {
    // このテストが意味を持つ証拠: f099 の前の実装は、幅 1 px で 32 を超える開始位置がある
    let fixture = Fixture::new(LONG_FRAMES, 1);
    let lane = fixture.lane(0);
    let max_reads = SHIFTS
        .map(|shift| {
            let vp = placed_viewport(Place::Mid, LONG_FRAMES, 0, pps(255.9), 1.0, shift);
            previous_waveform_columns_counted(&vp, &lane, 0).1
        })
        .max()
        .expect("開始位置がある");
    assert!(max_reads > 32, "f099 の前の実装: {max_reads}");
}

#[test]
fn n2_widths_above_one_pixel_read_at_most_32_per_column() {
    let fixture = Fixture::new(LONG_FRAMES, 1);
    let lane = fixture.lane(0);
    for width in [just_above_one_pixel(), 1.5, 2.0] {
        // 256 の直下 (段 5) と 32 の直下 (サンプルを直接読む)
        for samples_per_pixel in [255.9, 31.9] {
            for place in NARROW_PLACES {
                for shift in SHIFTS {
                    let vp = placed_viewport(
                        place,
                        LONG_FRAMES,
                        0,
                        pps(samples_per_pixel),
                        width,
                        shift,
                    );
                    let (_, reads) = waveform_columns_counted(&vp, &lane, 0);
                    let per_column = reads as f64 / width.ceil();
                    assert!(
                        per_column <= 32.0,
                        "width {width} s {samples_per_pixel} {place:?} shift {shift}: 列 1 つあたり {per_column}"
                    );
                }
            }
        }
    }
}

#[test]
fn n3_width_one_pixel_stays_within_one_column_of_the_reference() {
    // 音源の終わりの最後のブロックが 1 サンプルのもの (700_001) と、17 サンプルのもの
    let mut compared = 0_usize;
    for frames in [LONG_FRAMES, 700_017] {
        for channels in [1_u16, 2] {
            let fixture = Fixture::new(frames, channels);
            for samples_per_pixel in [255.9, 32.0] {
                for offset in [1_000_i64, 0, -1_000] {
                    let lane = fixture.lane(offset);
                    for place in NARROW_PLACES {
                        for shift in SHIFTS {
                            let vp = placed_viewport(
                                place,
                                frames,
                                offset,
                                pps(samples_per_pixel),
                                1.0,
                                shift,
                            );
                            let timebase = TrackTimebase::new(RATE, lane.offset);
                            let visible = visible_range(
                                Seconds(vp.start_sec.0 - timebase.offset_seconds().0),
                                vp.width_px,
                                vp.pixels_per_second,
                                RATE,
                                fixture.source.frames,
                                PeakSource::Samples,
                            );
                            for channel in 0..usize::from(channels) {
                                let label = format!(
                                    "frames {frames} ch {channel}/{channels} s {samples_per_pixel} offset {offset} {place:?} shift {shift}"
                                );
                                let new = waveform_columns(&vp, &lane, channel);
                                let old = reference_waveform_columns(&vp, &lane, channel);
                                compared += usize::from(!old.is_empty());
                                assert_within_one_column(&new, &old, 1.0, &label);
                                // 表示の外の列 (−1 と 1) の値で、表示の中の列 0 が埋まらない:
                                // 列 0 の値は、見えているサンプルの最小と最大に収まる
                                let (visible_min, visible_max) = visible
                                    .clone()
                                    .map(|frame| {
                                        fixture.samples
                                            [frame as usize * usize::from(channels) + channel]
                                    })
                                    .fold(
                                        (f32::INFINITY, f32::NEG_INFINITY),
                                        |(min, max), value| (min.min(value), max.max(value)),
                                    );
                                for column in new.iter().filter(|c| is_inside(c, 1.0)) {
                                    assert!(
                                        visible_min <= column.min && column.max <= visible_max,
                                        "{label}: 列 0 ({}, {}) が見えているサンプルの範囲 ({visible_min}, {visible_max}) の外",
                                        column.min,
                                        column.max
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // 表示の中に見えているサンプルがない開始位置 (音源の終わりの後) は少数で、ほとんどは比べている
    assert!(compared > 10_000, "比べた組が少ない: {compared}");
}

#[test]
fn n4_everything_but_width_one_pixel_on_stage_5_is_exactly_the_previous_implementation() {
    let fixture = Fixture::new(LONG_FRAMES, 2);
    // (表示の幅, 1 px あたりのサンプル数)。 幅 1 px の直上・2・777.5・1000 で 32 の前後と 256 の直下、
    // 幅 1 px で 32 の直下と 256 ちょうど (段 5 でない経路)
    let mut cases: Vec<(f64, f64)> = Vec::new();
    for width in [just_above_one_pixel(), 2.0, 777.5, 1000.0] {
        for samples_per_pixel in [31.9, 32.0, 32.1, 255.9] {
            cases.push((width, samples_per_pixel));
        }
    }
    cases.push((1.0, 31.9));
    cases.push((1.0, 256.0));
    for (width, samples_per_pixel) in cases {
        for offset in [1_000_i64, 0, -1_000] {
            let lane = fixture.lane(offset);
            for place in NARROW_PLACES {
                for shift in [0_u32, 7, 31] {
                    let vp = placed_viewport(
                        place,
                        LONG_FRAMES,
                        offset,
                        pps(samples_per_pixel),
                        width,
                        shift,
                    );
                    for channel in 0..2 {
                        let new = waveform_columns_counted(&vp, &lane, channel);
                        let old = previous_waveform_columns_counted(&vp, &lane, channel);
                        assert_eq!(
                            new, old,
                            "width {width} s {samples_per_pixel} offset {offset} {place:?} shift {shift} ch {channel}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn n3_a_single_visible_sample_just_after_the_view_start_has_no_column_inside() {
    // 表示の開始が、音源の最後のサンプルの直後 (1e-6 サンプル未満) にある: `visible_range` はそのサンプルを
    // 見えている扱いにするが、その x はわずかに負で、今の描き方では表示の外の列 −1 に入る。
    // 700_001 は最後のブロックが 1 サンプル (32 の倍数の位置)、700_017 は最後のブロックが 17 サンプル
    for frames in [LONG_FRAMES, 700_017] {
        let fixture = Fixture::new(frames, 1);
        let lane = fixture.lane(0);
        let base = (frames - 1) as f64 / f64::from(RATE);
        for delta in [0.0, 1e-13, 1e-12, 1e-11] {
            let vp = TimeAxis {
                start_sec: Seconds(base + delta),
                pixels_per_second: pps(32.0),
                width_px: 1.0,
            };
            let label = format!("frames {frames} delta {delta:e}");
            let new = waveform_columns(&vp, &lane, 0);
            let old = reference_waveform_columns(&vp, &lane, 0);
            let previous = previous_waveform_columns_counted(&vp, &lane, 0).0;
            assert!(!old.is_empty(), "{label}: 比べる列がある");
            assert_within_one_column(&new, &old, 1.0, &label);
            assert_within_one_column(&new, &previous, 1.0, &label);
        }
    }
}

// ---- 時間の編集があるレーンの波形 (#245。 検証項目 X2〜X4) ----
//
// 時間マップは `resolve_time_map` で作る。 区分の境は、`docs/tech-spec.md` の `### 時間マップ（TimeMap）` の規則から手で
// 求めた値を、テストの前提として確かめる。 比べる相手は、サンプルを 1 つずつ写して列にまとめる素朴な計算
// (`naive_timed_columns`) と、凍結した今の描き方である。

/// 時間の編集の場面の音源のフレーム数 (48000 Hz で 10 秒)。
const MAP_FRAMES: usize = 480_000;
/// 解析のフレームのホップ。
const HOP: usize = 240;
/// 1 px あたりのサンプル数。 直接読む段 (32 未満)、段 5 (32 以上 256 未満)、段 8 以上の境と、その中ほど。
const TIMED_ZOOMS: [f64; 8] = [0.75, 1.0, 31.9, 32.0, 255.9, 256.0, 4096.0, 96000.0];

/// 音符 (開始位置と長さの元の値は `src` と同じ)。 `manual` は手で決めた (開始, 長さ)。
fn timed_note(id: u64, start: u64, len: u64, manual: Option<(i64, u64)>) -> Note {
    let span = |start: i64, len: u64| OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    };
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(start + len),
        },
        center: Layered {
            base: Cents(6000.0),
            auto: None,
            manual: None,
        },
        modulation_scale: Layered {
            base: 1.0,
            auto: None,
            manual: None,
        },
        drift_scale: Layered {
            base: 1.0,
            auto: None,
            manual: None,
        },
        gain_db: Layered {
            base: 0.0,
            auto: None,
            manual: None,
        },
        confidence: 1.0,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: span(start as i64, len),
            quantize: None,
            manual: manual.map(|(start, len)| span(start, len)),
        },
        muted: false,
        boundaries_edited: false,
        curve_override: None,
        pitch_correction_held: false,
    }
}

/// 音符 1 (48000..96000) と音符 2 (144000..192000) が有声 (−20 dBFS)、間 96000..144000 は −30 dBFS で、108000..132000
/// だけが静か (−46 dBFS)、ほかは無音 (−60 dBFS) の、`source_len` サンプルの音源の時間マップ。
fn map_of(source_len: usize, first: (i64, u64), second: (i64, u64)) -> Arc<TimeMap> {
    map_with(source_len, first, second, |frame| match frame {
        200..=399 | 600..=799 => (FrameClass::Voiced, -20.0),
        450..=549 => (FrameClass::Voiced, -46.0),
        400..=599 => (FrameClass::Voiced, -30.0),
        _ => (FrameClass::Silence, -60.0),
    })
}

/// 音符 1 (48000..96000) と音符 2 (144000..192000) を開始位置と長さ `first`・`second` にし、解析のフレーム `i` の
/// (分類, 声の大きさ dBFS) を `cell(i)` にした時間マップ。
fn map_with(
    source_len: usize,
    first: (i64, u64),
    second: (i64, u64),
    cell: impl Fn(usize) -> (FrameClass, f32),
) -> Arc<TimeMap> {
    let cells: Vec<(FrameClass, f32)> = (0..source_len / HOP).map(cell).collect();
    let len = cells.len();
    let frames = AnalysisFrames::new(
        RATE,
        HOP as u32,
        1,
        cells
            .iter()
            .map(|&(class, _)| (class == FrameClass::Voiced).then_some(Cents(6000.0)))
            .collect(),
        vec![None; len],
        vec![0.5; len],
        cells.iter().map(|&(_, db)| db).collect(),
        cells.iter().map(|&(class, _)| class).collect(),
    )
    .expect("列の長さがそろっている");
    let phrases: Vec<Arc<Phrase>> = [
        timed_note(1, 48000, 48000, Some(first)),
        timed_note(2, 144_000, 48000, Some(second)),
    ]
    .into_iter()
    .map(|note| Arc::new(Phrase::new(vec![note]).expect("音符 1 つのフレーズ")))
    .collect();
    Arc::new(resolve_time_map(&TimeMapInput {
        phrases: &phrases,
        frames: Some(&frames),
        source_len: FrameCount(source_len as u64),
        sample_rate: RATE,
        params: &TimeMapParams::default(),
    }))
}

/// 音符 1 を +12000 動かした場面。 区分の境 (元 → 出力): 48000 → 60000、96000 → 108000、108000 → 120000、
/// 132000 → 132000 (間の静かな所が半分に縮む)。 音符 2 (144000..192000) は動かない。
fn moved_map(source_len: usize) -> Arc<TimeMap> {
    let map = map_of(source_len, (60000, 48000), (144_000, 48000));
    for (source, output) in [
        (48000.0, 60000.0),
        (96000.0, 108_000.0),
        (108_000.0, 120_000.0),
        (132_000.0, 132_000.0),
        (144_000.0, 144_000.0),
        (192_000.0, 192_000.0),
    ] {
        assert_eq!(map.output_at(source), output, "前提: 元 {source}");
    }
    map
}

/// `moved_map` に加え、音符 2 の長さを 93600 にした場面。 出だし 144000..146400 は 1:1 で、伸ばし部分
/// 146400..192000 が 146400..237600 (2 倍) になる。
fn stretched_map(source_len: usize) -> Arc<TimeMap> {
    let map = map_of(source_len, (60000, 48000), (144_000, 93600));
    for (source, output) in [
        (96000.0, 108_000.0),
        (108_000.0, 120_000.0),
        (132_000.0, 132_000.0),
        (146_400.0, 146_400.0),
        (192_000.0, 237_600.0),
    ] {
        assert_eq!(map.output_at(source), output, "前提: 元 {source}");
    }
    map
}

/// 音符 1 と 2 の間 96000..144000 (1 秒) が全体に無音の場面。 音符 1 を +47520 動かすと、間は下限の 480 サンプル
/// (音符の直後の 240 とつなぎの 240) まで縮む。 音符 2 の長さは `second_len`。
fn closed_gap_map(second_len: u64) -> Arc<TimeMap> {
    let map = map_with(
        MAP_FRAMES,
        (95520, 48000),
        (144_000, second_len),
        |frame| match frame {
            200..=399 | 600..=799 => (FrameClass::Voiced, -20.0),
            _ => (FrameClass::Silence, -60.0),
        },
    );
    for (source, output) in [
        (48000.0, 95520.0),
        (96000.0, 143_520.0),
        (144_000.0, 144_000.0),
        (146_400.0, 146_400.0),
    ] {
        assert_eq!(map.output_at(source), output, "前提: 元 {source}");
    }
    map
}

/// `range` のサンプルだけが大きな音 (±0.9 が交互) で、ほかは 0 のモノラルの音源。
fn loud_fixture(range: std::ops::Range<usize>) -> Fixture {
    let mut fixture = Fixture::new(MAP_FRAMES, 1);
    fixture.samples.fill(0.0);
    for frame in range {
        fixture.samples[frame] = if frame % 2 == 0 { 0.9 } else { -0.9 };
    }
    fixture.peaks = WaveformPeaks::build(&fixture.samples, 1, &Silent).expect("キャンセルしない");
    fixture
}

/// 大きな音の縦線がある列の x。
fn loud_columns(columns: &[Column]) -> Vec<f64> {
    columns
        .iter()
        .filter(|column| column.max > 0.5 || column.min < -0.5)
        .map(|column| column.x)
        .collect()
}

/// 端の位置と列の区切りの関係を変えて確かめる拡大率 (サンプル/px) と、表示をずらす量 (サンプル)。
const EDGE_ZOOMS: [f64; 5] = [1.0, 30.0, 100.0, 480.0, 960.0];
const EDGE_SHIFTS: [f64; 5] = [0.0, 7.0, 100.0, 201.0, 333.0];

/// 出力時刻 `output` の x。
fn x_of_output(vp: &TimeAxis, output: f64) -> f64 {
    snapped(vp.time_to_x(Seconds(output / f64::from(RATE))))
}

/// 元の `start` から大きな音が始まるとき、その位置より前の列に大きな音の縦線がない。 線をつなぐ 1 サンプルの分として、
/// 直前の 1 列と、1 つ前のサンプルの列からは許す。
fn assert_no_early_sound(map: &Arc<TimeMap>, start: usize, end: usize, name: &str) {
    let fixture = loud_fixture(start..end);
    let lane = timed_lane(&fixture, 0, map);
    let start_output = map.output_at(start as f64);
    for samples_per_pixel in EDGE_ZOOMS {
        for shift in EDGE_SHIFTS {
            let vp = view_at(start_output + shift, 0, samples_per_pixel, WIDTH);
            let loud = loud_columns(&waveform_columns(&vp, &lane, 0));
            let label = format!("{name} s {samples_per_pixel} shift {shift}");
            assert!(!loud.is_empty(), "{label}: 大きな音がある");
            let earliest = (x_of_output(&vp, start_output).floor() - 1.0)
                .min(x_of_output(&vp, map.output_at((start - 1) as f64)).floor());
            assert!(
                loud[0] >= earliest,
                "{label}: 列 {} に大きな音がある (早くて列 {earliest})",
                loud[0]
            );
        }
    }
}

#[test]
fn x3_a_loud_note_does_not_show_before_its_start_after_a_closed_gap() {
    let map = closed_gap_map(48000);
    // 縮めた間の後ろは 1:1。 大きな音が始まる位置を変える。 143770 は縮めた所のすぐ後ろで 32 の倍数でない位置、
    // ほかは音符 2 の始まり (144000) とその後ろ
    for start in [143_770, 144_000, 144_013, 146_400, 148_800, 160_000] {
        let name = format!("縮めた間の後ろ start {start}");
        assert_no_early_sound(&map, start, 192_000, &name);
    }
}

#[test]
fn x3_a_stretched_vowel_does_not_show_before_its_start() {
    // 音符 2 の出だし 144000..146400 は 1:1 で、伸ばし部分が 6 倍になる。 大きな音は伸ばし部分だけ
    let map = closed_gap_map(2400 + 45600 * 6);
    assert_eq!(map.output_at(192_000.0), 420_000.0, "前提");
    assert_no_early_sound(&map, 146_400, 192_000, "伸ばした母音の手前");
}

#[test]
fn x3_a_loud_note_does_not_linger_after_its_end_before_a_closed_gap() {
    let map = closed_gap_map(48000);
    let fixture = loud_fixture(48000..96000);
    let lane = timed_lane(&fixture, 0, &map);
    let end_output = map.output_at(96000.0);
    for samples_per_pixel in EDGE_ZOOMS {
        for shift in EDGE_SHIFTS {
            let vp = view_at(end_output + shift, 0, samples_per_pixel, WIDTH);
            let loud = loud_columns(&waveform_columns(&vp, &lane, 0));
            let label = format!("s {samples_per_pixel} shift {shift}");
            let latest = x_of_output(&vp, end_output).floor() + 1.0;
            let last = loud.last().expect("大きな音がある");
            assert!(
                *last <= latest,
                "{label}: 列 {last} に大きな音がある (遅くて列 {latest})"
            );
        }
    }
}

/// 時間マップを持つレーン。
fn timed_lane<'a>(fixture: &'a Fixture, offset: i64, map: &Arc<TimeMap>) -> LaneSource<'a> {
    LaneSource {
        time_map: Some(Arc::clone(map)),
        ..fixture.lane(offset)
    }
}

/// 出力時刻 `output` (開始位置補正を足す前のフレーム) が、表示幅の中央の少し右に来る表示。
fn view_at(output: f64, offset: i64, samples_per_pixel: f64, width_px: f64) -> TimeAxis {
    let pixels_per_second = pps(samples_per_pixel);
    TimeAxis {
        start_sec: Seconds(
            (output + offset as f64) / f64::from(RATE)
                - (width_px / 2.0 + 0.37) / pixels_per_second,
        ),
        pixels_per_second,
        width_px,
    }
}

/// 整数との差が 1e-6 未満なら、その整数とみなす。
fn snapped(value: f64) -> f64 {
    if (value - value.round()).abs() < 1e-6 {
        value.round()
    } else {
        value
    }
}

/// 音源の 0 から N までのサンプル位置を、1 つずつ時間マップで写した出力時刻。
fn mapped_outputs(map: &TimeMap, frames: u64) -> Vec<f64> {
    (0..=frames)
        .map(|source| map.output_at(source as f64))
        .collect()
}

/// サンプルを 1 つずつ時間マップで写して (`outputs` は `mapped_outputs`) 列にまとめる素朴な計算。 サンプルを線で結んだ形にする: サンプル k と k + 1 の値を、
/// k を写した位置の列から k + 1 を写した位置の列までのすべてに持たせる。 最後のサンプルの値は、音源の終わり (N) を写した
/// 位置の手前の列まで持たせる。
fn naive_timed_columns(
    vp: &TimeAxis,
    lane: &LaneSource<'_>,
    outputs: &[f64],
    channel: usize,
) -> Vec<Column> {
    let channels = usize::from(lane.source.channels);
    let frames = lane.source.frames.0;
    let x_at = |output: f64| {
        let seconds = (output + lane.offset.0 as f64) / f64::from(RATE);
        snapped(vp.time_to_x(Seconds(seconds)))
    };
    let x_of = |source: u64| x_at(outputs[source as usize]);
    let value_of = |frame: u64| lane.samples[frame as usize * channels + channel];
    let mut columns: BTreeMap<i64, (f32, f32)> = BTreeMap::new();
    let mut add = |x: i64, value: f32| {
        let entry = columns.entry(x).or_insert((value, value));
        *entry = (entry.0.min(value), entry.1.max(value));
    };
    // 表示の中と、そのすぐ外の列だけを作る
    let limit = vp.width_px.ceil() as i64 + 3;
    // 表示より前のサンプルは飛ばす
    let begin = (outputs.partition_point(|&output| x_at(output) < -4.0) as u64).saturating_sub(1);
    let mut x0 = x_of(begin);
    for frame in begin..frames {
        if x0 > limit as f64 {
            break;
        }
        let x1 = x_of(frame + 1);
        let next = (frame + 1 < frames).then(|| value_of(frame + 1));
        let first = x0.floor() as i64;
        let last = match next {
            Some(_) => x1.floor() as i64,
            None => (x1.ceil() as i64 - 1).max(first),
        };
        for x in first.max(-3)..=last.min(limit) {
            add(x, value_of(frame));
            if let Some(next) = next {
                add(x, next);
            }
        }
        x0 = x1;
    }
    columns
        .into_iter()
        .map(|(x, (min, max))| Column {
            x: x as f64,
            min,
            max,
        })
        .collect()
}

/// 列を 1 つ左へずらす (表示の左端の列を、比べる範囲の外にする)。
fn shifted_left(columns: &[Column]) -> Vec<Column> {
    columns
        .iter()
        .map(|&column| Column {
            x: column.x - 1.0,
            ..column
        })
        .collect()
}

/// 列の x が、左端から右端まで 1 ずつ増える (すき間も重なりもない)。
#[track_caller]
fn assert_consecutive(columns: &[Column], label: &str) {
    for pair in columns.windows(2) {
        assert_eq!(pair[1].x, pair[0].x + 1.0, "{label}: 列が 1 つずつ並ぶ");
    }
}

#[test]
fn x4_timed_columns_stay_within_one_column_of_the_sample_by_sample_mapping() {
    for channels in [1_u16, 2] {
        let fixture = Fixture::new(MAP_FRAMES, channels);
        let map = stretched_map(MAP_FRAMES);
        let outputs = mapped_outputs(&map, MAP_FRAMES as u64);
        for samples_per_pixel in TIMED_ZOOMS {
            // 曲の頭と終わり、区分の境
            for anchor in [
                0.0, 60000.0, 108_000.0, 120_000.0, 132_000.0, 146_400.0, 237_600.0, 480_000.0,
            ] {
                for offset in [-24000_i64, 0, 24000] {
                    let lane = timed_lane(&fixture, offset, &map);
                    let vp = view_at(anchor, offset, samples_per_pixel, WIDTH);
                    for channel in 0..usize::from(channels) {
                        let label = format!(
                            "ch {channel}/{channels} s {samples_per_pixel} anchor {anchor} offset {offset}"
                        );
                        let (new, reads) = waveform_columns_counted(&vp, &lane, channel);
                        let naive = naive_timed_columns(&vp, &lane, &outputs, channel);
                        // 表示の両端の列は除く。 素朴な計算は表示の外のサンプルと線で結ぶが、本番は表示の外の列を作らない
                        assert_within_one_column(
                            &shifted_left(&new),
                            &shifted_left(&naive),
                            WIDTH - 2.0,
                            &label,
                        );
                        assert_consecutive(&new, &label);
                        assert!(reads <= draw_limit(WIDTH), "{label}: 読んだ数 {reads}");
                    }
                }
            }
        }
    }
}

/// 1 回の描画で 1 チャンネルが読む数の上限。
fn draw_limit(width_px: f64) -> usize {
    width_px.ceil() as usize * 33 + 64
}

#[test]
fn x4_one_timed_column_reads_at_most_96() {
    let fixture = Fixture::new(MAP_FRAMES, 1);
    for (name, map) in [
        ("伸ばした母音", stretched_map(MAP_FRAMES)),
        ("詰めた間", closed_gap_map(48000)),
    ] {
        let lane = timed_lane(&fixture, 0, &map);
        for samples_per_pixel in TIMED_ZOOMS {
            for anchor in [
                0.0, 60000.0, 120_000.0, 143_600.0, 146_400.0, 237_600.0, 480_000.0,
            ] {
                // 列を 1 つだけ描く表示 (前の列がない)
                for step in -40..40 {
                    let mut vp = view_at(anchor, 0, samples_per_pixel, 1.0);
                    vp.start_sec = Seconds(vp.start_sec.0 + f64::from(step) / vp.pixels_per_second);
                    let (columns, reads) = waveform_columns_counted(&vp, &lane, 0);
                    assert!(columns.len() <= 1);
                    assert!(
                        reads <= 96,
                        "{name} s {samples_per_pixel} anchor {anchor} step {step}: 読んだ数 {reads}"
                    );
                }
                let vp = view_at(anchor, 0, samples_per_pixel, WIDTH);
                let (_, reads) = waveform_columns_counted(&vp, &lane, 0);
                assert!(
                    reads <= draw_limit(WIDTH),
                    "{name} s {samples_per_pixel} anchor {anchor}: 読んだ数 {reads}"
                );
            }
        }
    }
}

#[test]
fn x4_reads_do_not_grow_with_the_length_of_the_source() {
    let short = Fixture::new(MAP_FRAMES, 1);
    let long = Fixture::new(MAP_FRAMES * 10, 1);
    let short_map = stretched_map(MAP_FRAMES);
    let long_map = stretched_map(MAP_FRAMES * 10);
    let short_lane = timed_lane(&short, 0, &short_map);
    let long_lane = timed_lane(&long, 0, &long_map);
    // 幅 100 px の表示がどちらの音源でも同じ区分の中に収まる拡大率と位置
    for samples_per_pixel in [0.75, 1.0, 31.9, 32.0, 255.9] {
        for anchor in [60000.0, 108_000.0, 120_000.0, 146_400.0] {
            let vp = view_at(anchor, 0, samples_per_pixel, 100.0);
            let (short_columns, short_reads) = waveform_columns_counted(&vp, &short_lane, 0);
            let (long_columns, long_reads) = waveform_columns_counted(&vp, &long_lane, 0);
            assert_eq!(
                (long_columns, long_reads),
                (short_columns, short_reads),
                "s {samples_per_pixel} anchor {anchor}"
            );
        }
    }
    // 全体を表示の幅に収める拡大率でも、読む数は表示の幅で抑えられる
    for (lane, frames) in [(&short_lane, MAP_FRAMES), (&long_lane, MAP_FRAMES * 10)] {
        let vp = view_at(frames as f64 / 2.0, 0, frames as f64 / WIDTH, WIDTH);
        let (columns, reads) = waveform_columns_counted(&vp, lane, 0);
        assert!(columns.len() >= 999, "長さ {frames}: {}", columns.len());
        assert!(
            reads <= draw_limit(WIDTH),
            "長さ {frames}: 読んだ数 {reads}"
        );
    }
}

/// 無音の中に、`peaks` の (サンプル番号, 値) の 1 サンプルの山だけがあるモノラルの音源。
fn peaked_fixture(peaks: &[(usize, f32)]) -> Fixture {
    let mut fixture = Fixture::new(MAP_FRAMES, 1);
    fixture.samples.fill(0.0);
    for &(frame, value) in peaks {
        fixture.samples[frame] = value;
    }
    fixture.peaks = WaveformPeaks::build(&fixture.samples, 1, &Silent).expect("キャンセルしない");
    fixture
}

/// 値が `value` の山を含む列の x。
fn columns_with(columns: &[Column], value: f32) -> Vec<f64> {
    columns
        .iter()
        .filter(|column| {
            if value > 0.0 {
                column.max == value
            } else {
                column.min == value
            }
        })
        .map(|column| column.x)
        .collect()
}

#[test]
fn x3_a_single_sample_in_a_shrunk_gap_and_a_stretched_vowel_is_drawn_in_the_expected_column() {
    // 元 114000 は縮む間の中 (出力 120000 + 6000 ÷ 2 = 123000)、元 170000 は伸ばした母音の中
    // (出力 146400 + 23600 × 2 = 193600)
    let fixture = peaked_fixture(&[(114_000, 0.5), (170_000, -0.75)]);
    let map = stretched_map(MAP_FRAMES);
    let lane = timed_lane(&fixture, 0, &map);
    // サンプルを直接読む拡大率 (16 サンプル/px)。 山の出力時刻が x = 100.5 に来る表示
    for (output, value) in [(123_000.0, 0.5), (193_600.0, -0.75)] {
        let vp = TimeAxis {
            start_sec: Seconds((output - 16.0 * 100.5) / f64::from(RATE)),
            pixels_per_second: pps(16.0),
            width_px: 400.0,
        };
        let columns = waveform_columns(&vp, &lane, 0);
        assert_eq!(columns_with(&columns, value), [100.0], "出力 {output}");
        assert_eq!(columns.len(), 400, "出力 {output}");
        assert_eq!(columns[0].x, 0.0);
        assert_consecutive(&columns, "s 16");
    }
    // 700 サンプル/px。 区分の境 (出力 120000 → x 171.43、132000 → 188.57、146400 → 209.14) が列の途中に来る。
    // 縮む間は 1 px が元の 1400 サンプルなので 1024 の段で、114000 のブロックの先頭 113664 は出力 122832 → x 175.47。
    // 伸ばした母音は 350 サンプルなので 256 の段で、170000 のブロックの先頭 169984 は出力 193568 → x 276.53
    let vp = TimeAxis {
        start_sec: Seconds(0.0),
        pixels_per_second: pps(700.0),
        width_px: 400.0,
    };
    let columns = waveform_columns(&vp, &lane, 0);
    assert_eq!(columns_with(&columns, 0.5), [175.0]);
    assert_eq!(columns_with(&columns, -0.75), [276.0]);
    assert_eq!(columns.len(), 400);
    assert_eq!(columns[0].x, 0.0);
    assert_consecutive(&columns, "s 700");
}

#[test]
fn x4_no_single_sample_is_lost_between_columns_read_at_different_levels() {
    let map = stretched_map(MAP_FRAMES);
    for samples_per_pixel in [31.9, 32.0, 32.1, 255.9, 256.0, 300.0, 1100.0, 4096.0] {
        // 1 サンプルの山を、隣の列の範囲 (縮む間では 1 列が 2 倍のサンプル) に 2 つ入らない間隔で置く。 値は山ごとに違うので、
        // 隣の別の山の値で通ることがない (値は後ろの山ほど大きく、後ろの山は 3 列より離れている)
        let spacing = (7.0 * samples_per_pixel) as usize + 1009;
        for phase in [500, 500 + spacing / 3, 500 + 2 * spacing / 3] {
            let peaks: Vec<(usize, f32)> = (0..(MAP_FRAMES - phase).div_ceil(spacing))
                .map(|index| (index * spacing + phase, 0.25 + index as f32 / 1024.0))
                .collect();
            let fixture = peaked_fixture(&peaks);
            let lane = timed_lane(&fixture, 0, &map);
            for anchor in [60000.0, 120_000.0, 132_000.0, 146_400.0, 237_600.0] {
                for shift in [0.0, 7.0, 100.0, 201.0] {
                    let vp = view_at(anchor + shift, 0, samples_per_pixel, WIDTH);
                    let columns = waveform_columns(&vp, &lane, 0);
                    for &(frame, value) in &peaks {
                        let seconds = map.output_at(frame as f64) / f64::from(RATE);
                        let x = vp.time_to_x(Seconds(seconds)).floor();
                        if !(1.0..WIDTH - 1.0).contains(&x) {
                            continue;
                        }
                        assert!(
                            columns.iter().any(|column| {
                                (column.x - x).abs() <= 1.0 && column.max >= value
                            }),
                            "s {samples_per_pixel} phase {phase} anchor {anchor} shift {shift}: 元 {frame} の山が列 {x} の前後にない"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn x2_one_to_one_sections_move_by_the_shift_of_the_time_map() {
    let fixture = Fixture::new(MAP_FRAMES, 1);
    let map = moved_map(MAP_FRAMES);
    // (出力の範囲, 時間マップのずれ)。 1 つ目は動いた音符 1、2 つ目は離れた音符 2 (ずれ 0)
    let sections = [(60000.0, 120_000.0, 12000_i64), (132_000.0, 192_000.0, 0)];
    let mut compared = 0_usize;
    for samples_per_pixel in TIMED_ZOOMS {
        for base in [-24000_i64, 0, 24000] {
            for (start, end, shift) in sections {
                let lane = timed_lane(&fixture, base, &map);
                let shifted = fixture.lane(base + shift);
                for anchor in [start, f64::midpoint(start, end), end] {
                    let vp = view_at(anchor, base, samples_per_pixel, WIDTH);
                    let x_of = |output: f64| {
                        vp.time_to_x(Seconds((output + base as f64) / f64::from(RATE)))
                    };
                    // 区分の中の列。 両隣の列も区分の中。 表示の両端の列は、今の描き方が表示の外のサンプルと結ばないので除く
                    let range = (x_of(start).ceil() + 1.0).max(1.0)
                        ..(x_of(end).floor() - 1.0).min(WIDTH - 1.0);
                    let inside =
                        |column: &&Column| range.contains(&column.x) && is_inside(column, WIDTH);
                    let new = waveform_columns(&vp, &lane, 0);
                    let old = reference_waveform_columns(&vp, &shifted, 0);
                    let label =
                        format!("s {samples_per_pixel} base {base} shift {shift} anchor {anchor}");
                    let new_xs: Vec<f64> = new.iter().filter(inside).map(|c| c.x).collect();
                    let old_xs: Vec<f64> = old.iter().filter(inside).map(|c| c.x).collect();
                    if samples_per_pixel >= 1.0 {
                        assert_eq!(new_xs, old_xs, "{label}: 縦線を描く列の集合");
                    } else {
                        // 1 px に 1 サンプルが入らないと、今の描き方にはサンプルのない列がある
                        assert!(
                            old_xs.iter().all(|x| new_xs.contains(x)),
                            "{label}: 今の描き方の列がすべてある"
                        );
                    }
                    for (mine, theirs, side) in [(&new, &old, "新"), (&old, &new, "今")] {
                        for column in mine.iter().filter(inside) {
                            let (lo, hi) =
                                neighborhood(theirs, column.x).expect("隣までの列がある");
                            assert!(
                                lo <= column.min && column.max <= hi,
                                "{label}: {side}の列 {} ({}, {}) が相手の ±1 列 ({lo}, {hi}) に収まらない",
                                column.x,
                                column.min,
                                column.max
                            );
                        }
                    }
                    compared += new_xs.len();
                }
            }
        }
    }
    assert!(compared > 50_000, "比べた列が少ない: {compared}");
}

// ---- 端の場合 (Review Focus) ----

#[test]
fn a_timed_lane_has_no_column_outside_the_source() {
    let fixture = Fixture::new(MAP_FRAMES, 1);
    let map = stretched_map(MAP_FRAMES);
    // 100 サンプル/px (480 px/秒)。 表示の開始は 0 秒
    let vp = TimeAxis {
        start_sec: Seconds(0.0),
        pixels_per_second: pps(100.0),
        width_px: WIDTH,
    };
    // 曲の頭が表示の左端より前 (開始位置補正が負): 左端の列から並ぶ
    let columns = waveform_columns(&vp, &timed_lane(&fixture, -24000, &map), 0);
    assert_eq!(columns.first().map(|c| c.x), Some(0.0));
    assert_eq!(columns.len(), 1000);
    assert_consecutive(&columns, "負の補正");
    // 曲の頭が表示の途中 (開始位置補正が正): 頭の列 240 より前に列がない
    let columns = waveform_columns(&vp, &timed_lane(&fixture, 24000, &map), 0);
    assert_eq!(columns.first().map(|c| c.x), Some(240.0));
    assert_eq!(columns.len(), 760);
    // 音源の終わりが表示の途中: 開始位置補正 −430000 で、終わりの出力時刻 480000 は x = 500
    let columns = waveform_columns(&vp, &timed_lane(&fixture, -430_000, &map), 0);
    assert_eq!(columns.last().map(|c| c.x), Some(499.0));
    assert_eq!(columns.len(), 500);
    // 音源の終わりより後ろだけの表示
    let columns = waveform_columns(&vp, &timed_lane(&fixture, -600_000, &map), 0);
    assert!(columns.is_empty());
}

#[test]
fn a_zoomed_in_stretched_vowel_has_no_gap() {
    let fixture = Fixture::new(MAP_FRAMES, 1);
    let map = stretched_map(MAP_FRAMES);
    let lane = timed_lane(&fixture, 0, &map);
    // 0.75 サンプル/px (サンプルは伸びた母音で 2.67 px おき)
    let vp = view_at(170_000.0, 0, 0.75, WIDTH);
    let columns = waveform_columns(&vp, &lane, 0);
    assert_eq!(columns.len(), 1000);
    assert_eq!(columns[0].x, 0.0);
    assert_consecutive(&columns, "s 0.75");
    // 隣り合う列の範囲は重なる (線がつながる)
    for pair in columns.windows(2) {
        assert!(
            pair[0].min <= pair[1].max && pair[1].min <= pair[0].max,
            "列 {} と {} がつながらない",
            pair[0].x,
            pair[1].x
        );
    }
}

#[test]
fn a_timed_lane_with_a_tiny_or_empty_source_draws_without_panic() {
    // 時間マップは長い音源のもの。 読む位置は音源の長さに収める
    let map = stretched_map(MAP_FRAMES);
    for frames in [0_usize, 1, 2, 10, 31, 32, 100] {
        let fixture = Fixture::new(frames, 2);
        let lane = timed_lane(&fixture, 0, &map);
        for samples_per_pixel in TIMED_ZOOMS {
            let vp = view_at(0.0, 0, samples_per_pixel, WIDTH);
            for channel in 0..2 {
                let columns = waveform_columns(&vp, &lane, channel);
                assert_eq!(
                    columns.is_empty(),
                    frames == 0,
                    "frames {frames} s {samples_per_pixel}"
                );
            }
        }
    }
}
