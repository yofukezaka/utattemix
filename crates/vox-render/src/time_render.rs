//! 時間を変えるレンダリング: フレーズの音を、時間マップのとおりに伸縮・移動しながら作る。

use std::sync::Arc;

use vox_dsp::{StretchInput, psola_stretch};
use vox_model::{
    AnalysisFrames, OutputSpan, Phrase, PitchMarks, SegmentKind, SourceRange, TimeMap, TimeSegment,
};

use crate::gap_render::{GapRenderInput, render_gap};
use crate::renderer::{
    blend, frame_index, frames_in_ms, mute_coefficient, muted_ranges, run_blend_weight, shift_at,
    voiced_runs,
};
use crate::time_plan::source_to_output;
use crate::{SourceSamples, TimeRenderParams, pitch_shift_curve_in};

/// 時間を変えるレンダリングの手法の名前と版。 キャッシュキーに入れる。
const TIME_METHOD: &str = "psola-time-1";

/// 時間を変えるレンダリングの手法。 ワーカープールのスレッドから呼べる。
pub trait TimeVoiceRenderer: Send + Sync {
    /// レンダリングの手法の名前と版。
    fn method(&self) -> &'static str;
    /// `input` をレンダリングする。
    fn render(&self, input: &TimeRenderInput<'_>) -> TimeRenderedSegment;
}

/// `TimeVoiceRenderer::render` の入力。
pub struct TimeRenderInput<'a> {
    /// 音源。
    pub source: &'a dyn SourceSamples,
    /// 範囲に含まれるフレーズ (元音源時刻の順)。 計画の `TimePlannedKind::TimeRender::phrases` と同じ。
    pub phrases: &'a [Arc<Phrase>],
    /// フレーズごとの目標のカーブを求める範囲 (今の候補の範囲)。 `phrases` と同じ順。 足りないフレーズは `range`。
    pub targets: &'a [SourceRange],
    /// トラック全体の時間マップ。 出力の位置と元音源の位置の対応は、これで決める。
    pub time_map: &'a TimeMap,
    /// 作る範囲の出力の位置 (開始位置補正を足す前)。 結果の長さはこの長さ。
    pub output: OutputSpan,
    /// `output` に対応する元音源時刻の範囲 (計画の要素の `source`)。 音は `output` と時間マップから作り、
    /// `range` は `targets` が足りないときの目標の範囲にだけ使う。
    pub range: SourceRange,
    /// 解析のフレームの値。
    pub frames: &'a AnalysisFrames,
    /// ピッチマーク。 両チャンネルで共通。
    pub pitch_marks: &'a PitchMarks,
    /// 数値。 つなぎの長さ `joint_ms` と、間を延ばすときの繰り返す長さを読む。
    pub params: &'a TimeRenderParams,
}

/// レンダリングの結果。
pub struct TimeRenderedSegment {
    /// 出力の位置。 `TimeRenderInput::output` と同じ。
    pub output: OutputSpan,
    /// インターリーブのサンプル。 長さは `output.len × チャンネル数` (確保できない長さのときは空)。
    pub samples: Vec<f32>,
}

/// PSOLA の、時間を変えるレンダラー。
pub struct PsolaTimeRenderer;

impl TimeVoiceRenderer for PsolaTimeRenderer {
    fn method(&self) -> &'static str {
        TIME_METHOD
    }

    fn render(&self, input: &TimeRenderInput<'_>) -> TimeRenderedSegment {
        render_time(input)
    }
}

/// `PsolaTimeRenderer::render` の本体。
///
/// 出力 (`input.output`) の位置を、時間マップの区分に沿って次の部分に分ける。
/// - 間を縮める・延ばす区分: `render_gap` で、区分の出力の長さの音を作る。 フレーズの中の間と、最後の音符の後ろの
///   短い間はここで作る。
/// - それ以外の連続した区分 (1:1 の区分と母音の伸縮の区分): 出力のサンプルごとに、時間マップが指す元音源の
///   位置を求める。 1:1 の区分では元のサンプルを整数フレームずらして写し、母音の伸縮の区分では位置が小数になる。
///   写した音を出力に置いた後、有声の区間 (連続した `Voiced` のフレーム) の中で、音高の変化量が 0 でない所と、
///   伸縮する所だけを、`psola_stretch` で作り直して置き換える。 音高の変化量が 0 で伸縮もない部分は、元のサンプルを
///   ずらして写したままで、ビット単位で同じになる。
///
/// 目標の音高の変化量は、フレーズごとに `pitch_shift_curve_in(フレーズ, フレーム, 目標の範囲)` で求め (今の候補の範囲で
/// 求めるので、のりしろを止めても変わらない)、出力のサンプルに当たる元音源の位置の値を使う。 作り直す部分は、
/// 有声の区間の端 (区間の始まりと終わり、または区分の端) から `joint_ms` の間、元のサンプルとのつなぎを入れる。
/// 作り直す部分の頭は、元の位置のマークに合わせて始めるので、音高の変化量が 0 から始まれば元の音とつながる。
/// 作り直した後ろは、いまは時間マップの位置の元のサンプルへ直接戻す (`psola_stretch` の持ち越す端数は使わない)。
///
/// 無音化した音符の範囲は、時間マップで出力の位置に写し、両端の `joint_ms` で 1 から 0 へ下げて上げる係数を掛ける。
///
/// 音源の外を指す位置は無音になる。 マークが使えない有声の区間は、`psola_stretch` が元のサンプルの補間を返す。
/// 出力の長さは常に `input.output.len` (確保できない長さのときは空)。 チャンネルごとに同じ処理をかける
/// (ピッチマーク・比・係数は共通)。 同じ入力からは、ビット単位で同じ結果を返す。 panic しない。
fn render_time(input: &TimeRenderInput<'_>) -> TimeRenderedSegment {
    debug_assert_eq!(
        input.source.sample_rate(),
        input.frames.sample_rate(),
        "時間を変えるレンダリング: 音源と解析のフレームの値のサンプルレートが違う"
    );
    debug_assert_eq!(
        input.source.sample_rate(),
        input.pitch_marks.sample_rate(),
        "時間を変えるレンダリング: 音源とピッチマークのサンプルレートが違う"
    );
    let channels = usize::from(input.source.channels());
    let out_len = frame_index(input.output.len.0);
    let mut samples = Vec::new();
    let empty = |output| TimeRenderedSegment {
        output,
        samples: Vec::new(),
    };
    let Some(total) = out_len.checked_mul(channels) else {
        return empty(input.output);
    };
    if total == 0 || samples.try_reserve_exact(total).is_err() {
        return empty(input.output);
    }
    samples.resize(total, 0.0);
    let interleaved = input.source.interleaved();
    let source_frames = frame_index(input.source.frames().0).min(interleaved.len() / channels);
    let block = Block {
        input,
        interleaved,
        channels,
        source_frames,
        hop: frame_index(u64::from(input.frames.hop())).max(1),
        joint: frames_in_ms(input.source.sample_rate(), u64::from(input.params.joint_ms)),
        out_len,
        curve: target_curve(input),
        runs: voiced_runs(input.frames.class()),
    };
    block.render(&mut samples);
    TimeRenderedSegment {
        output: input.output,
        samples,
    }
}

/// フレーズごとの目標のカーブ (解析のフレームごとのセント) の和。 どのフレームも、変化量が 0 でないのは 1 つの
/// フレーズだけ (音符の外のフレームは 0)。 `targets` が足りないフレーズは、`input.range` を目標の範囲にする。
fn target_curve(input: &TimeRenderInput<'_>) -> Vec<f64> {
    let mut curve = vec![0.0_f64; input.frames.len()];
    for (index, phrase) in input.phrases.iter().enumerate() {
        let target = input.targets.get(index).copied().unwrap_or(input.range);
        for (slot, value) in
            curve
                .iter_mut()
                .zip(pitch_shift_curve_in(phrase, input.frames, target))
        {
            *slot += value;
        }
    }
    curve
}

/// 1 回のレンダリングの間、変わらない値。 フレームの単位は音源のフレーム。
struct Block<'a> {
    input: &'a TimeRenderInput<'a>,
    interleaved: &'a [f32],
    channels: usize,
    /// 音源のフレーム数。
    source_frames: usize,
    /// 解析のフレームのホップ。
    hop: usize,
    /// つなぎの長さ (`joint_ms` のフレーム数)。
    joint: usize,
    /// 出力のフレーム数。
    out_len: usize,
    /// 目標のカーブ (解析のフレームごとのセント)。
    curve: Vec<f64>,
    /// 有声の区間 `(最初のフレーム, 最後のフレームの次)`。
    runs: Vec<(usize, usize)>,
}

/// 間でない区分が続く部分。 出力の位置 `first` から、出力のサンプルごとの元音源の位置が並ぶ。
#[derive(Default)]
struct Stretch {
    /// 出力 (ブロックの始まりから数える) の最初のサンプルの位置。
    first: usize,
    /// 出力のサンプルごとの元音源の位置 (単調に増える)。
    positions: Vec<f64>,
    /// 出力のサンプルごとに、位置が 1 サンプルずつ進む (1:1) 区分か。
    unit: Vec<bool>,
}

impl Block<'_> {
    /// 出力 `samples` (長さ `out_len × チャンネル数`) に、ブロックの全体を書く。
    fn render(&self, samples: &mut [f32]) {
        let segments = self.input.time_map.segments();
        let out_start = self.input.output.start.0;
        let out_end = out_start.saturating_add(to_i64(self.out_len as u64));
        let first = segments.partition_point(|segment| segment_output_end(segment) <= out_start);
        let mut stretch = Stretch::default();
        for segment in &segments[first..] {
            if segment.output.start.0 >= out_end {
                break;
            }
            // 区分のうち、出力に入る部分 `from..to` (出力の時刻)
            let from = segment.output.start.0.max(out_start);
            let to = segment_output_end(segment).min(out_end);
            if from >= to {
                continue;
            }
            // ブロックの始まりから数えた位置と、区分の始まりから数えた位置
            let (index, offset) = (
                to_index(from.saturating_sub(out_start)),
                to_index(from.saturating_sub(segment.output.start.0)),
            );
            let count = to_index(to.saturating_sub(from));
            match &segment.kind {
                SegmentKind::GapShrink | SegmentKind::GapExtend { .. } => {
                    self.flush(&mut stretch, samples);
                    self.render_gap_piece(segment, (index, offset, count), samples);
                }
                SegmentKind::Identity { .. } | SegmentKind::VowelStretch => {
                    // 前の部分と続かない (隙間がある) ときは、別の部分にする
                    if !stretch.positions.is_empty()
                        && stretch.first + stretch.positions.len() != index
                    {
                        self.flush(&mut stretch, samples);
                    }
                    if stretch.positions.is_empty() {
                        stretch.first = index;
                    }
                    push_positions(&mut stretch, segment, offset, count);
                }
            }
        }
        self.flush(&mut stretch, samples);
        self.mute(samples);
    }

    /// 間の区分 `segment` の `offset` から `count` サンプルを、出力の `index` から書く。
    fn render_gap_piece(
        &self,
        segment: &TimeSegment,
        (index, offset, count): (usize, usize, usize),
        samples: &mut [f32],
    ) {
        let material = match segment.kind {
            SegmentKind::GapExtend { material } => Some(material),
            _ => None,
        };
        let rendered = render_gap(&GapRenderInput {
            source: self.input.source,
            region: segment.source,
            material,
            output_len: segment.output.len.0,
            params: self.input.params,
        });
        let channels = self.channels;
        if let (Some(from), Some(to)) = (
            rendered.get(offset * channels..(offset + count) * channels),
            samples.get_mut(index * channels..(index + count) * channels),
        ) {
            to.copy_from_slice(from);
        }
    }

    /// 溜めた部分 `stretch` を書き出して、空にする。
    fn flush(&self, stretch: &mut Stretch, samples: &mut [f32]) {
        let current = std::mem::take(stretch);
        if !current.positions.is_empty() {
            self.render_stretch(&current, samples);
        }
    }

    /// 元音源の位置 `position` (小数) の、チャンネル `channel` のサンプル。 位置が整数なら元のサンプルそのまま、
    /// 小数なら両隣の線形補間。 音源の外は 0。
    fn sample_at(&self, position: f64, channel: usize) -> f32 {
        if !position.is_finite() || position < 0.0 {
            return 0.0;
        }
        let base = position.floor();
        let index = base as usize;
        if index >= self.source_frames {
            return 0.0;
        }
        let at = |frame: usize| self.interleaved[frame * self.channels + channel];
        let fraction = position - base;
        let first = at(index);
        if fraction == 0.0 {
            return first;
        }
        let next = if index + 1 < self.source_frames {
            at(index + 1)
        } else {
            first
        };
        (f64::from(first) + (f64::from(next) - f64::from(first)) * fraction) as f32
    }

    /// 間でない区分が続く部分を書く。 まず元のサンプルを写し、有声の区間の中の作り直す所だけを置き換える。
    fn render_stretch(&self, stretch: &Stretch, samples: &mut [f32]) {
        let channels = self.channels;
        for (index, &position) in stretch.positions.iter().enumerate() {
            for channel in 0..channels {
                samples[(stretch.first + index) * channels + channel] =
                    self.sample_at(position, channel);
            }
        }
        let positions = &stretch.positions;
        // 部分の最初の位置より後ろで終わる有声の区間から、部分の最後の位置より前で始まる区間まで
        let first = self.runs.partition_point(|&(_, after_last)| {
            (after_last.saturating_mul(self.hop).min(self.source_frames) as f64) <= positions[0]
        });
        for &run in &self.runs[first..] {
            let span_start = run.0.saturating_mul(self.hop);
            if span_start as f64 > positions[positions.len() - 1] {
                break;
            }
            self.render_run(run, stretch, samples);
        }
    }

    /// 有声の区間 `run` と重なる、部分の出力のサンプルのうち、作り直す所を置き換える。
    fn render_run(&self, run: (usize, usize), stretch: &Stretch, samples: &mut [f32]) {
        let (first, after_last) = run;
        let span_start = first.saturating_mul(self.hop);
        let span_end = after_last.saturating_mul(self.hop).min(self.source_frames);
        let positions = &stretch.positions;
        let low = positions.partition_point(|&position| position < span_start as f64);
        let high = positions.partition_point(|&position| position < span_end as f64);
        if span_start >= span_end || low >= high {
            return;
        }
        // 出力のサンプルごとの音高の変化量 (セント)。 区間の中のフレームだけで補間する
        let shifts: Vec<f64> = positions[low..high]
            .iter()
            .map(|&position| {
                shift_at(
                    &self.curve,
                    first,
                    after_last - 1,
                    self.hop,
                    position.floor() as usize,
                )
            })
            .collect();
        // 作り直す所: 音高の変化量が 0 でない、または 1 サンプルずつ進まない (伸縮する) サンプルの続き
        let mut rebuilt: Vec<(usize, usize)> = Vec::new();
        let mut index = low;
        while index < high {
            if stretch.unit[index] && shifts[index - low] == 0.0 {
                index += 1;
                continue;
            }
            let begin = index;
            while index < high && !(stretch.unit[index] && shifts[index - low] == 0.0) {
                index += 1;
            }
            rebuilt.push((begin, index));
        }
        if rebuilt.is_empty() {
            return;
        }
        let all_marks = self.input.pitch_marks.marks();
        let mark_low = all_marks.partition_point(|mark| frame_index(mark.0) < span_start);
        let mark_high = all_marks.partition_point(|mark| frame_index(mark.0) < span_end);
        let marks: Vec<usize> = all_marks[mark_low..mark_high]
            .iter()
            .map(|mark| frame_index(mark.0) - span_start)
            .collect();
        let signals: Vec<Vec<f32>> = (0..self.channels)
            .map(|channel| {
                (span_start..span_end)
                    .map(|frame| self.interleaved[frame * self.channels + channel])
                    .collect()
            })
            .collect();
        let ramp = self.joint.min((high - low) / 2);
        for (begin, end) in rebuilt {
            let source_positions: Vec<f64> = positions[begin..end]
                .iter()
                .map(|&position| position - span_start as f64)
                .collect();
            let ratios: Vec<f64> = shifts[begin - low..end - low]
                .iter()
                .map(|shift| (shift / 1200.0).exp2())
                .collect();
            for (channel, signal) in signals.iter().enumerate() {
                // 持ち越す端数は、区間の始まりの 0 から始め、終わりの端数 (`carry_out`) は使わない。 作り直した後ろは
                // 時間マップの位置の元のサンプルへ直接戻る
                let output = psola_stretch(&StretchInput {
                    signal,
                    marks: &marks,
                    source_positions: &source_positions,
                    ratios: &ratios,
                    carry_in: 0.0,
                });
                for (offset, &value) in output.samples.iter().enumerate() {
                    let weight = run_blend_weight(begin + offset - low, high - low, ramp);
                    let slot = (stretch.first + begin + offset) * self.channels + channel;
                    samples[slot] = blend(samples[slot], value, weight);
                }
            }
        }
    }

    /// 無音化した音符の範囲を、時間マップで出力の位置に写し、係数を掛ける。 接して並ぶ範囲は 1 つにまとめ、
    /// フェードは両端にだけ入れる。
    fn mute(&self, samples: &mut [f32]) {
        let segments = self.input.time_map.segments();
        let mut ranges: Vec<(i64, i64)> = self
            .input
            .phrases
            .iter()
            .flat_map(|phrase| muted_ranges(phrase))
            .map(|(start, end)| {
                (
                    source_to_output(segments, start as u64),
                    source_to_output(segments, end as u64),
                )
            })
            .collect();
        ranges.sort_unstable();
        let mut merged: Vec<(i64, i64)> = Vec::new();
        for (start, end) in ranges {
            match merged.last_mut() {
                Some(last) if last.1 >= start => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        let out_start = self.input.output.start.0;
        let out_end = out_start.saturating_add(to_i64(self.out_len as u64));
        for (start, end) in merged {
            let len = to_index(end.saturating_sub(start).max(0));
            for time in start.max(out_start)..end.min(out_end) {
                let coefficient =
                    mute_coefficient(to_index(time.saturating_sub(start)), len, self.joint);
                let base = to_index(time.saturating_sub(out_start)) * self.channels;
                for sample in &mut samples[base..base + self.channels] {
                    *sample = if coefficient <= 0.0 {
                        0.0
                    } else {
                        (f64::from(*sample) * coefficient) as f32
                    };
                }
            }
        }
    }
}

/// `segment` の `offset` から `count` サンプルの、出力のサンプルごとの元音源の位置を `stretch` に足す。
/// 出力と元音源の長さが同じ区分は 1 サンプルずつ進み (整数の位置)、違う区分は比で進む。
/// 区分の始まりの位置は元音源の始まり、終わりの次は元音源の終わりと等しく、区分の間で位置が連続する。
fn push_positions(stretch: &mut Stretch, segment: &TimeSegment, offset: usize, count: usize) {
    let source_len = segment.source.end.0.saturating_sub(segment.source.start.0);
    let out_len = segment.output.len.0;
    let unit = source_len == out_len;
    let start = segment.source.start.0;
    for step in offset..offset + count {
        stretch.positions.push(if unit {
            start.saturating_add(step as u64) as f64
        } else {
            start as f64 + step as f64 * source_len as f64 / out_len as f64
        });
        stretch.unit.push(unit);
    }
}

/// 区分の出力の終わり (出力の時刻)。
fn segment_output_end(segment: &TimeSegment) -> i64 {
    segment
        .output
        .start
        .0
        .saturating_add(to_i64(segment.output.len.0))
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn to_index(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vox_model::{
        AnalysisFrames, AnalysisHash, Cents, CurveOverride, CurveSpan, FrameClass, FrameCount,
        Note, NoteId, OutputSpan, Phrase, PitchMarks, SourceFrame, SourceHash, TimeMap,
        TimeMapInput, TimeMapParams, TrackFrame, resolve_time_map,
    };
    use vox_testkit::{formant_voice, noise, silence};

    use super::*;
    use crate::test_fixture::{HOP, PITCH, RATE, Samples, VecSource, note, range_of};
    use crate::{
        GapRenderInput, TimePlanInput, TimePlannedKind, TimePlannedSegment, plan_time_segments,
        render_gap,
    };

    /// 音源の部分。 範囲はサンプル。
    #[derive(Clone, Copy)]
    enum Part {
        /// 220 Hz の母音 (有声)。
        Voiced(usize, usize),
        /// 雑音 (無声子音)。
        Unvoiced(usize, usize),
        /// 母音 (有声) で、`burst` の範囲 (3 つ目と 4 つ目) だけ大きい (ほかは 1/10)。 音の位置の目印にする。
        Burst(usize, usize, usize, usize),
    }

    /// 組み立てた入力の一式。
    struct Scene {
        samples: Vec<f32>,
        frames: AnalysisFrames,
        marks: PitchMarks,
        time_map: TimeMap,
        plan: Vec<TimePlannedSegment>,
    }

    /// `parts` を置いた、長さ `total` の音源と、その解析のフレームの値・ピッチマーク・時間マップ・計画。
    /// 有声のフレームのドリフトは `drift` セント。 部分の始まりと終わりはホップの倍数にする。
    fn scene(total: usize, parts: &[Part], drift: f64, phrases: Vec<Arc<Phrase>>) -> Scene {
        let mut samples = silence(total);
        let mut marks = Vec::new();
        let mut class = vec![FrameClass::Silence; total / HOP];
        let mut loudness = vec![-60.0_f32; total / HOP];
        for part in parts {
            let (start, end, kind, burst) = match *part {
                Part::Voiced(start, end) => (start, end, FrameClass::Voiced, None),
                Part::Unvoiced(start, end) => (start, end, FrameClass::Unvoiced, None),
                Part::Burst(start, end, from, to) => {
                    (start, end, FrameClass::Voiced, Some((from, to)))
                }
            };
            if kind == FrameClass::Voiced {
                let gain = |index: usize| match burst {
                    Some((from, to)) if !(from..to).contains(&(start + index)) => 0.1,
                    _ => 1.0,
                };
                let vowel = formant_voice(RATE, end - start, |_| PITCH, gain);
                samples[start..end].copy_from_slice(&vowel.samples);
                marks.extend(
                    vowel
                        .cycle_starts
                        .iter()
                        .map(|cycle| SourceFrame((cycle + start) as u64)),
                );
            } else {
                samples[start..end].copy_from_slice(&noise(7, 0.05, end - start));
            }
            for frame in start / HOP..end / HOP {
                class[frame] = kind;
                loudness[frame] = if kind == FrameClass::Voiced {
                    -20.0
                } else {
                    -30.0
                };
            }
        }
        let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
        let frames = AnalysisFrames::new(
            RATE,
            HOP as u32,
            1,
            class
                .iter()
                .map(|class| voiced(class).then_some(Cents(PITCH)))
                .collect(),
            class
                .iter()
                .map(|class| voiced(class).then_some(Cents(drift)))
                .collect(),
            vec![0.5; class.len()],
            loudness,
            class,
        )
        .expect("解析のフレームの値");
        let marks = PitchMarks::new(SourceHash([1; 32]), AnalysisHash([2; 32]), RATE, 1, marks)
            .expect("狭義に増えるマーク");
        let map_params = TimeMapParams::default();
        let time_map = resolve_time_map(&TimeMapInput {
            phrases: &phrases,
            frames: Some(&frames),
            source_len: FrameCount(total as u64),
            sample_rate: RATE,
            params: &map_params,
        });
        let params = TimeRenderParams::default();
        let plan = plan_time_segments(&TimePlanInput {
            phrases: &phrases,
            time_map: &time_map,
            frames: Some(&frames),
            source_frames: FrameCount(total as u64),
            sample_rate: RATE,
            params: &params,
        });
        Scene {
            samples,
            frames,
            marks,
            time_map,
            plan,
        }
    }

    impl Scene {
        /// 計画の中の、時間を変えるレンダリングの要素。 ちょうど 1 つあること。
        fn block(&self) -> &TimePlannedSegment {
            let blocks: Vec<&TimePlannedSegment> = self
                .plan
                .iter()
                .filter(|element| matches!(element.kind, TimePlannedKind::TimeRender { .. }))
                .collect();
            assert_eq!(blocks.len(), 1, "{:?}", self.plan);
            blocks[0]
        }

        fn block_phrases(&self) -> Vec<Arc<Phrase>> {
            match &self.block().kind {
                TimePlannedKind::TimeRender { phrases, .. } => phrases.clone(),
                other => panic!("{other:?}"),
            }
        }

        fn block_targets(&self) -> Vec<SourceRange> {
            match &self.block().kind {
                TimePlannedKind::TimeRender { targets, .. } => targets.clone(),
                other => panic!("{other:?}"),
            }
        }

        fn mono(&self) -> VecSource {
            VecSource(self.samples.clone())
        }

        fn render_block(
            &self,
            source: &dyn SourceSamples,
            element: &TimePlannedSegment,
            marks: &PitchMarks,
        ) -> TimeRenderedSegment {
            let TimePlannedKind::TimeRender { phrases, targets } = &element.kind else {
                panic!("時間を変えるレンダリングの要素でない: {element:?}");
            };
            let params = TimeRenderParams::default();
            PsolaTimeRenderer.render(&TimeRenderInput {
                source,
                phrases,
                targets,
                time_map: &self.time_map,
                output: element.output,
                range: element.source,
                frames: &self.frames,
                pitch_marks: marks,
                params: &params,
            })
        }

        /// 計画のただ 1 つの時間を変えるレンダリングの要素を、モノラルの音源で作る。
        fn render(&self) -> TimeRenderedSegment {
            self.render_block(&self.mono(), self.block(), &self.marks)
        }
    }

    /// 音高の編集のための値 (中心音高の解析値 = F0) を持つ音符。 開始位置と長さの値 `manual` つき。
    fn timed_note(id: u64, start: u64, end: u64, manual: Option<(i64, u64)>) -> Note {
        let mut note = note(start, end);
        note.id = NoteId(id);
        note.center.base = Cents(PITCH);
        note.timing.manual = manual.map(|(start, len)| OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        });
        note
    }

    fn phrase_of(notes: Vec<Note>) -> Vec<Arc<Phrase>> {
        vec![Arc::new(Phrase::new(notes).expect("フレーズ"))]
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    fn span_of(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    /// 単調な正の値の周期 (サンプル数) を、自己相関から求める。 区間 `start..start + len` の信号と、`lag` 遅れた信号の
    /// 正規化した相関が、`around` の 0.8〜1.2 倍で最大の遅れを、放物線で補間する。
    fn period_of(samples: &[f32], start: usize, len: usize, around: f64) -> f64 {
        let low = (around * 0.8).floor() as usize;
        let high = (around * 1.2).ceil() as usize;
        assert!(start + len + high < samples.len(), "窓が出力の中にある");
        let correlation = |lag: usize| -> f64 {
            let (mut cross, mut left, mut right) = (0.0_f64, 0.0_f64, 0.0_f64);
            for index in start..start + len {
                let (x, y) = (f64::from(samples[index]), f64::from(samples[index + lag]));
                cross += x * y;
                left += x * x;
                right += y * y;
            }
            cross / (left * right).sqrt().max(1e-12)
        };
        let (mut best, mut best_value) = (low, f64::MIN);
        for lag in low..=high {
            let value = correlation(lag);
            if value > best_value {
                (best, best_value) = (lag, value);
            }
        }
        let (before, after) = (correlation(best - 1), correlation(best + 1));
        best as f64 + 0.5 * (before - after) / (before - 2.0 * best_value + after)
    }

    /// 音高 `cents` (MIDI ノート番号 × 100) の声の周期 (サンプル数)。
    fn period_at(cents: f64) -> f64 {
        f64::from(RATE) / (440.0 * ((cents - 6_900.0) / 1_200.0).exp2())
    }

    /// 測った周期の、音高 `cents` からのずれ (セント)。
    fn cents_off(period: f64, cents: f64) -> f64 {
        1_200.0 * (period_at(cents) / period).log2()
    }

    #[test]
    fn the_output_has_the_length_of_the_output_span() {
        let two_notes = phrase_of(vec![
            timed_note(1, 12_000, 24_000, Some((12_000, 15_000))),
            timed_note(2, 28_800, 40_800, None),
        ]);
        type Case = (&'static str, Vec<Part>, Vec<Arc<Phrase>>);
        let cases: Vec<Case> = vec![
            (
                "伸ばす",
                vec![Part::Voiced(9_600, 52_800)],
                phrase_of(vec![timed_note(1, 12_000, 36_000, Some((12_000, 30_000)))]),
            ),
            (
                "縮める",
                vec![Part::Voiced(9_600, 52_800)],
                phrase_of(vec![timed_note(1, 12_000, 36_000, Some((12_000, 16_800)))]),
            ),
            (
                "フレーズの中の間が縮む",
                vec![Part::Voiced(9_600, 24_000), Part::Voiced(28_800, 40_800)],
                two_notes,
            ),
        ];
        for (name, parts, phrases) in cases {
            let scene = scene(96_000, &parts, 0.0, phrases);
            let block = scene.block();
            let out = scene.render();
            assert_eq!(out.output, block.output, "{name}");
            assert_eq!(out.samples.len() as u64, block.output.len.0, "{name}");
            assert!(
                out.samples.iter().all(|sample| sample.is_finite()),
                "{name}"
            );
            assert!(out.samples.iter().any(|sample| *sample != 0.0), "{name}");
        }
    }

    #[test]
    fn unchanged_parts_are_shifted_source_samples() {
        // A (+200 セント) と B (編集なし) が接し、離れた C が 4800 後ろへ動いて伸びる。 1 つのフレーズ
        let mut a = timed_note(1, 12_000, 26_400, None);
        a.center.manual = Some(Cents(PITCH + 200.0));
        let b = timed_note(2, 26_400, 38_400, None);
        let c = timed_note(3, 48_000, 62_400, Some((52_800, 18_000)));
        let scene = scene(
            96_000,
            &[
                Part::Voiced(9_600, 39_840),
                Part::Unvoiced(46_800, 48_000),
                Part::Voiced(48_000, 62_400),
            ],
            0.0,
            phrase_of(vec![a, b, c]),
        );
        assert_eq!(scene.block().output, span_of(11_040, 60_000));
        let out = scene.render();
        assert_eq!(out.samples.len(), 60_000);
        // 出力の時刻 `from..to` が、元のサンプルを `shift` ずらしたものとビット単位で同じか
        let same = |from: usize, to: usize, shift: usize| {
            bits(&out.samples[from - 11_040..to - 11_040])
                == bits(&scene.samples[from - shift..to - shift])
        };
        // のりしろ (音符の前) は元のまま
        assert!(same(11_040, 12_000, 0));
        // A の +200 セントが B の中へ入るつなぎ (50 ms) の端 28800 は、端とその後ろが元のまま。 端の前は作り直す
        assert!(same(28_800, 29_041, 0), "端の 1 サンプル後");
        assert!(same(28_800, 28_801, 0), "端");
        assert!(same(28_800, 39_840, 0), "B と、続く有声の間のフレーム");
        assert!(
            !same(28_560, 28_800, 0),
            "端の前は作り直した声 (元のサンプルのままではない)"
        );
        assert!(
            !same(26_400, 26_401, 0) || !same(27_000, 27_100, 0),
            "A の音高の変化量が入る所は作り直す"
        );
        // 動いて伸びる C の、直前の子音 (1200) と出だし (2400) は、4800 ずらした元のサンプル
        assert!(same(51_600, 55_200, 4_800));
        // その直前の、元のサンプルを 4800 の間の後ろへ写す所まで
        assert!(!same(55_200, 56_000, 4_800), "伸ばす部分は作り直す");
    }

    /// V2 の音符。 中心音高の解析値は F0 より 100 セント低く、フレームのドリフトは 60 セント。 中心音高を +200 セント
    /// (F0 より) 上げ、揺れの倍率 0.5・ふらつきの倍率 0 にし、24000 から 30000 に +100 セントを描く。
    /// 目標は、描いた区間の外で 5700 + (5900 − 5600) + 60 × (0 − 1) + (5700 − 5600 − 60) × (0.5 − 1) = 5920 セント、
    /// 描いた区間の中で 5900 + 100 = 6000 セント。
    fn edited_first_note() -> Note {
        let mut note = timed_note(1, 12_000, 36_000, Some((12_000, 30_000)));
        note.center.base = Cents(PITCH - 100.0);
        note.center.manual = Some(Cents(PITCH + 200.0));
        note.modulation_scale.manual = Some(0.5);
        note.drift_scale.manual = Some(0.0);
        let points = vec![
            (SourceFrame(24_000), Cents(100.0)),
            (SourceFrame(30_000), Cents(100.0)),
        ];
        note.curve_override = Some(
            CurveOverride::new(
                vec![CurveSpan::new(points).expect("区間")],
                range_of(12_000, 36_000),
            )
            .expect("音符の中"),
        );
        note
    }

    /// 続く音符。 接していて、手で決めていない。 +100 セントの編集を持ち、伸ばす部分が縮む。
    fn edited_next_note(muted: bool) -> Note {
        let mut note = timed_note(2, 36_000, 45_000, None);
        note.center.manual = Some(Cents(PITCH + 100.0));
        note.muted = muted;
        note
    }

    fn v2_scene(muted: bool) -> Scene {
        scene(
            96_000,
            &[Part::Voiced(9_600, 52_800)],
            60.0,
            phrase_of(vec![edited_first_note(), edited_next_note(muted)]),
        )
    }

    #[test]
    fn edits_apply_together_with_the_stretch() {
        let scene = v2_scene(false);
        // 前提 (時間マップ): 1 つ目の音符は [12000, 40200)、母音の伸ばし部分 [14400, 36000) → [14400, 40200) (×1.194)。
        // 2 つ目は [40200, 45000)、出だしの後ろ [38400, 45000) → [42600, 45000) に縮む
        assert_eq!(scene.block().output, span_of(11_040, 34_920));
        let out = scene.render();
        assert_eq!(out.samples.len(), 34_920);
        let at = |time: usize| time - 11_040;
        let measure = |from: usize, len: usize, expected: f64| {
            let period = period_of(&out.samples, at(from), len, period_at(expected));
            cents_off(period, expected)
        };
        // 伸ばした音符の、描いた区間の外 (元音源時刻 16410〜20800 ごろ): 5920 セント
        let outside = measure(16_800, 5_000, 5_920.0);
        assert!(outside.abs() < 5.0, "{outside}");
        // 描いた区間の中 (元音源時刻 26000〜27900 ごろ): 6000 セント
        let drawn = measure(28_500, 1_900, 6_000.0);
        assert!(drawn.abs() < 5.0, "{drawn}");
        // 続く音符 (編集を持ち、縮む): 5800 セント。 終わりの前 50 ms (元音源時刻 42600 から) は +100 から 0 へ下げるつなぎなので、
        // その前の、出力の 42600 から 44127 の中で測る
        let next = measure(42_700, 1_200, 5_800.0);
        assert!(next.abs() < 5.0, "{next}");
    }

    #[test]
    fn muted_notes_follow_the_time_map_with_the_fade_in_the_output() {
        let plain = v2_scene(false);
        let muted = v2_scene(true);
        let (plain_out, muted_out) = (plain.render(), muted.render());
        assert_eq!(plain_out.samples.len(), 34_920);
        assert_eq!(muted_out.samples.len(), 34_920);
        // 2 つ目の音符 (縮む) の出力の位置は [40200, 45000)
        let note = muted
            .time_map
            .notes()
            .iter()
            .find(|note| note.id == NoteId(2))
            .expect("2 つ目の音符");
        assert_eq!(note.span, span_of(40_200, 4_800));
        let (from, to) = (40_200 - 11_040, 45_000 - 11_040);
        // 範囲の外は、無音化しない結果と同じ
        assert_eq!(
            bits(&muted_out.samples[..from]),
            bits(&plain_out.samples[..from])
        );
        assert_eq!(
            bits(&muted_out.samples[to..]),
            bits(&plain_out.samples[to..])
        );
        // 範囲の中: 両端 5 ms (240) は 1 から 0 へ下げて上げる係数。 その間は 0
        let mut tail_checked = 0;
        for offset in 0..4_800_usize {
            let edge = offset.min(4_799 - offset);
            let coefficient = if edge + 1 >= 240 {
                0.0
            } else {
                1.0 - (edge + 1) as f64 / 240.0
            };
            let expected = if coefficient == 0.0 {
                0.0
            } else {
                (f64::from(plain_out.samples[from + offset]) * coefficient) as f32
            };
            assert_eq!(
                muted_out.samples[from + offset].to_bits(),
                expected.to_bits(),
                "{offset}"
            );
            if coefficient == 0.0 {
                tail_checked += 1;
            }
        }
        assert_eq!(tail_checked, 4_800 - 2 * 239);
        assert!(
            plain_out.samples[from..to]
                .iter()
                .any(|sample| sample.abs() > 0.05)
        );
    }

    #[test]
    fn intra_phrase_gaps_follow_the_time_map() {
        let parts = [Part::Voiced(9_600, 24_000), Part::Voiced(28_800, 40_800)];
        for gap in [4_799_u64, 4_800] {
            let next_start = 24_000 + gap;
            let first = timed_note(1, 12_000, 24_000, Some((12_000, 15_000)));
            let second = timed_note(2, next_start, 40_800, None);
            // 100 ms 未満 (4799) の間は 1 つのフレーズの中、100 ms (4800) の間はフレーズの間
            let phrases = if gap == 4_799 {
                phrase_of(vec![first, second])
            } else {
                vec![
                    Arc::new(Phrase::new(vec![first]).unwrap()),
                    Arc::new(Phrase::new(vec![second]).unwrap()),
                ]
            };
            let scene = scene(96_000, &parts, 0.0, phrases);
            let gaps: Vec<_> = scene
                .time_map
                .segments()
                .iter()
                .filter(|segment| {
                    !matches!(segment.kind, vox_model::SegmentKind::Identity { .. })
                        && !matches!(segment.kind, vox_model::SegmentKind::VowelStretch)
                        && segment.source.start.0 >= 24_000
                        && segment.source.end.0 <= next_start
                })
                .collect();
            assert_eq!(gaps.len(), 1, "{gap}: {:?}", scene.time_map.segments());
            let segment = gaps[0];
            let gap_elements = scene
                .plan
                .iter()
                .filter(|element| matches!(element.kind, TimePlannedKind::Gap { .. }))
                .filter(|element| element.source == segment.source)
                .count();
            let block = scene
                .plan
                .iter()
                .find(|element| matches!(element.kind, TimePlannedKind::TimeRender { .. }))
                .expect("時間を変えるレンダリングの要素");
            let out = scene.render_block(&scene.mono(), block, &scene.marks);
            assert_eq!(out.samples.len() as u64, block.output.len.0, "{gap}");
            let from = segment.output.start.0 - block.output.start.0;
            let to = from + segment.output.len.0 as i64;
            if gap == 4_799 {
                // フレーズの中の間は、要素の中で、時間マップの長さで作る
                assert_eq!(gap_elements, 0, "{gap}");
                assert!(0 <= from && to <= block.output.len.0 as i64, "{gap}");
                // 1 つ目の音符が 24000 から 27000 まで伸び、直後の 240 は動かない。 2 つ目の音符の始まりは動かないので、
                // 縮める区分は 28799 − 27000 − 240 = 1559
                assert_eq!(segment.output.len.0, 1_559, "{gap}: 間は時間マップで縮む");
                let params = TimeRenderParams::default();
                let material = match &segment.kind {
                    vox_model::SegmentKind::GapExtend { material } => Some(*material),
                    _ => None,
                };
                let expected = render_gap(&GapRenderInput {
                    source: &scene.mono(),
                    region: segment.source,
                    material,
                    output_len: segment.output.len.0,
                    params: &params,
                });
                assert_eq!(
                    bits(&out.samples[from as usize..to as usize]),
                    bits(&expected),
                    "{gap}"
                );
            } else {
                // フレーズの間は、別の要素 (`Gap`) になり、時間を変えるレンダリングの範囲の外
                assert_eq!(gap_elements, 1, "{gap}");
                assert!(to <= 0 || from >= block.output.len.0 as i64, "{gap}");
            }
        }
    }

    /// 区間 `from..to` (出力の時刻) の二乗平均平方根。 ブロックは出力の 11040 から始まる。
    fn rms(samples: &[f32], from: usize, to: usize) -> f64 {
        let sum: f64 = samples[from - 11_040..to - 11_040]
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum();
        (sum / (to - from) as f64).sqrt()
    }

    #[test]
    fn stretched_sound_follows_the_source_positions_of_the_time_map() {
        // 伸ばす部分 [14400, 36000) → [14400, 42000) (×1.2778)。 元音源の 24000〜26400 だけ大きい母音は、
        // 出力の 26667〜29733 (14400 + (24000 − 14400) × 1.2778 から 14400 + (26400 − 14400) × 1.2778) に現れる
        let note = timed_note(1, 12_000, 36_000, Some((12_000, 30_000)));
        let scene = scene(
            96_000,
            &[Part::Burst(9_600, 52_800, 24_000, 26_400)],
            0.0,
            phrase_of(vec![note]),
        );
        assert_eq!(scene.block().output, span_of(11_040, 31_920));
        let out = scene.render();
        assert_eq!(out.samples.len(), 31_920);
        let burst = rms(&out.samples, 27_200, 29_200);
        assert!(burst > 0.1, "{burst}");
        let before = rms(&out.samples, 17_000, 24_000);
        let after = rms(&out.samples, 30_500, 36_000);
        assert!(before < burst / 4.0, "{before} {burst}");
        assert!(after < burst / 4.0, "{after} {burst}");
    }

    #[test]
    fn missing_marks_still_return_the_requested_length() {
        let scene = v2_scene(false);
        let block = scene.block();
        let source = scene.mono();
        let few = |marks: Vec<u64>| {
            PitchMarks::new(
                SourceHash([1; 32]),
                AnalysisHash([2; 32]),
                RATE,
                1,
                marks.into_iter().map(SourceFrame).collect(),
            )
            .expect("マーク")
        };
        // マークがない、1 つだけ、有声の区間の外にだけある
        for marks in [vec![], vec![20_000], vec![100, 200, 300]] {
            let out = scene.render_block(&source, block, &few(marks.clone()));
            assert_eq!(out.samples.len() as u64, block.output.len.0, "{marks:?}");
            assert!(
                out.samples.iter().all(|sample| sample.is_finite()),
                "{marks:?}"
            );
            assert!(
                out.samples.iter().any(|sample| sample.abs() > 0.05),
                "{marks:?}: 元の音の補間が入る"
            );
        }
    }

    #[test]
    fn out_of_range_ratios_still_render() {
        // 伸縮比 0.3 (縮む) と 3.0 (伸びる)。 0.5〜2 の外でも音を作る
        for (manual_len, low, high) in [(5_280_u64, 0.2, 0.5), (31_200, 2.5, 4.0)] {
            let note = timed_note(1, 12_000, 24_000, Some((12_000, manual_len)));
            let scene = scene(
                96_000,
                &[Part::Voiced(9_600, 24_000)],
                0.0,
                phrase_of(vec![note]),
            );
            let stretch = scene.time_map.notes()[0].stretch.expect("伸縮");
            assert!(
                stretch.out_of_range && low < stretch.ratio && stretch.ratio < high,
                "{manual_len}: {stretch:?}"
            );
            let block = scene.block();
            let out = scene.render();
            assert_eq!(out.samples.len() as u64, block.output.len.0, "{manual_len}");
            assert!(out.samples.iter().all(|sample| sample.is_finite()));
            let loud = out
                .samples
                .iter()
                .filter(|sample| sample.abs() > 0.05)
                .count();
            assert!(loud > 1_000, "{manual_len}: 音がある {loud}");
        }
    }

    #[test]
    fn stereo_channels_get_the_same_processing() {
        let scene = v2_scene(true);
        let block = scene.block();
        let mono = scene.render();
        assert_eq!(mono.samples.len() as u64, block.output.len.0);
        // 右チャンネルは左の半分 (2 のべきの倍率はビット単位で保たれる)
        let mut data = Vec::new();
        for sample in &scene.samples {
            data.push(*sample);
            data.push(*sample * 0.5);
        }
        let stereo = Samples { data, channels: 2 };
        let out = scene.render_block(&stereo, block, &scene.marks);
        assert_eq!(out.samples.len(), mono.samples.len() * 2);
        for (frame, expected) in mono.samples.iter().enumerate() {
            assert_eq!(
                out.samples[frame * 2].to_bits(),
                expected.to_bits(),
                "L {frame}"
            );
            assert_eq!(
                out.samples[frame * 2 + 1].to_bits(),
                (expected * 0.5).to_bits(),
                "R {frame}"
            );
        }
    }

    #[test]
    fn output_spans_outside_the_time_map_still_return_the_requested_length() {
        let scene = v2_scene(true);
        let source = scene.mono();
        let params = TimeRenderParams::default();
        // 曲の前、曲の始まりをまたぐ、曲の終わりをまたぐ、曲の後、長さ 0
        for (start, len) in [
            (-30_000_i64, 10_000_u64),
            (-5_000, 10_000),
            (92_000, 10_000),
            (200_000, 4_000),
            (40_000, 0),
        ] {
            let out = PsolaTimeRenderer.render(&TimeRenderInput {
                source: &source,
                phrases: &scene.block_phrases(),
                targets: &scene.block_targets(),
                time_map: &scene.time_map,
                output: span_of(start, len),
                range: range_of(0, 1),
                frames: &scene.frames,
                pitch_marks: &scene.marks,
                params: &params,
            });
            assert_eq!(out.output, span_of(start, len));
            assert_eq!(out.samples.len() as u64, len, "{start} {len}");
            assert!(out.samples.iter().all(|sample| sample.is_finite()));
        }
    }

    #[test]
    fn the_same_input_returns_the_same_samples() {
        let first = v2_scene(true).render();
        let second = v2_scene(true).render();
        assert_eq!(first.output, second.output);
        assert_eq!(bits(&first.samples), bits(&second.samples));
        assert!(first.samples.iter().any(|sample| sample.abs() > 0.05));
    }
}
