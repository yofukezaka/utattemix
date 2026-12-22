//! フレーズのレンダリング: `VoiceRenderer` と、その唯一の実装の `PsolaRenderer`。

use vox_dsp::psola_shift_with_span;
use vox_model::{AnalysisFrames, FrameClass, Phrase, PitchMarks, SourceFrame, SourceRange};

use crate::{SourceSamples, pitch_shift_curve_in};

/// 1 つのフレーズのセグメントをレンダリングする手法。 ワーカープールのスレッドから呼べる。
pub trait VoiceRenderer: Send + Sync {
    /// レンダリングの手法の名前と版 (f048 がキャッシュキーに入れる)。
    fn method(&self) -> &'static str;
    /// `input` をレンダリングする。
    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment;
}

/// レンダリングの入力。
pub struct PhraseRenderInput<'a> {
    pub source: &'a dyn SourceSamples,
    pub phrase: &'a Phrase,
    pub range: SourceRange,
    pub frames: &'a AnalysisFrames,
    pub pitch_marks: &'a PitchMarks,
}

/// レンダリングの結果。
pub struct RenderedSegment {
    pub range: SourceRange,
    pub samples: Vec<f32>,
}

/// レンダリングの手法の名前と版。
const METHOD: &str = "psola-1";

/// 有声の区間の端のつなぎと、無音化のつなぎの長さの上限 (ミリ秒)。
const RAMP_MS: u64 = 5;

/// PSOLA が、編集した範囲の後で合成の位置を分析のマークへ合わせ直すのに使う長さ (ミリ秒)。
/// 音符の境界のつなぎ (`pitch_shift_curve` の 50 ms) と同じ。
const ALIGN_MS: u64 = 50;

/// PSOLA のレンダラー。
///
/// 手順:
/// 1. 出力を範囲の元のサンプルで初期化する。
/// 2. 範囲と重なる有声の区間 (連続した `Voiced` のフレーム。 `[i × hop, (j + 1) × hop)` を音源の長さで切ったもの)
///    ごとに、区間の全体 (範囲の外にはみ出す部分も含む) をチャンネルごとに `psola_shift_with_span` で処理する。
///    ピッチマークは両チャンネルで共通。 マークごとの比は、区間の中のフレームだけで `pitch_shift_curve` を
///    線形補間する (区間の外のフレームは使わず、区間の端のフレームの値で延長する)。
/// 3. 区間の両端の `min(5 ms, 区間の長さ / 2)` で、元のサンプルと PSOLA の出力を線形につなぎ、範囲と重なる
///    部分を出力に書く。 有声の区間の外のサンプルは元のまま。
/// 4. 無音化した音符の範囲に、始まりと終わりの `min(5 ms, 長さ / 2)` で 1 から 0 へ線形に下げて上げる
///    係数を掛ける (その間は 0)。
/// 5. のりしろ (範囲の始まりから最初の音符の始まりまで、最後の音符の終わりから範囲の終わりまで) で、
///    元のサンプルとレンダリング結果を線形にクロスフェードする (範囲の端で元 100%)。
///
/// スレッドを使わない。 同じ入力から、ビット単位で同じ結果を返す。
///
/// 前提 (音源・解析のフレームの値・ピッチマークのサンプルレートが同じで、範囲が音源に収まる) は
/// デバッグビルドで `debug_assert!` で確かめる。 リリースビルドで破られても panic せず、範囲を
/// `[0, 音源のフレーム数)` に切り詰め、音源の外のマークとフレームは使わない。 範囲が音符を含まない、
/// 範囲の始まりが最初の音符の始まりより後ろにある場合も panic しない (のりしろは 0 として扱う)。
pub struct PsolaRenderer;

impl VoiceRenderer for PsolaRenderer {
    fn method(&self) -> &'static str {
        METHOD
    }

    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment {
        render_psola(input, input.range)
    }
}

/// `PsolaRenderer::render` の本体。 目標のピッチカーブを求める範囲 `target` と、書き出す範囲 `input.range` を分ける。
/// のりしろを短く止めて書き出すときに、`target` に止める前の範囲を渡すと、音符の中のサンプルは
/// 止める前の範囲で作った結果と同じになる。 のりしろのクロスフェードは `input.range` の端から最初の音符の始まり
/// までの長さでかける。 `target` が `input.range` と同じなら、`PsolaRenderer::render` と同じ結果を返す。
pub(crate) fn render_psola(input: &PhraseRenderInput<'_>, target: SourceRange) -> RenderedSegment {
    let source = input.source;
    debug_assert_eq!(
        source.sample_rate(),
        input.frames.sample_rate(),
        "PsolaRenderer: 音源と解析のフレームの値のサンプルレートが違う"
    );
    debug_assert_eq!(
        source.sample_rate(),
        input.pitch_marks.sample_rate(),
        "PsolaRenderer: 音源とピッチマークのサンプルレートが違う"
    );
    debug_assert!(
        input.range.end.0 <= source.frames().0,
        "PsolaRenderer: レンダリングの範囲が音源の外にある"
    );
    let channels = usize::from(source.channels()).max(1);
    let interleaved = source.interleaved();
    let total = frame_index(source.frames().0).min(interleaved.len() / channels);
    let end = frame_index(input.range.end.0).min(total);
    let start = frame_index(input.range.start.0).min(end);
    let context = Context::new(
        interleaved,
        channels,
        (start, end),
        total,
        input.frames.sample_rate(),
    );
    let mut samples = interleaved[start * channels..end * channels].to_vec();
    let curve = pitch_shift_curve_in(input.phrase, input.frames, target);
    for (first, after_last) in voiced_runs(input.frames.class()) {
        context.render_run(input, &curve, first, after_last, &mut samples);
    }
    context.mute(input.phrase, &mut samples);
    context.crossfade_margins(input.phrase, &mut samples);
    RenderedSegment {
        range: SourceRange {
            start: SourceFrame(start as u64),
            end: SourceFrame(end as u64),
        },
        samples,
    }
}

/// 1 回のレンダリングの間、変わらない値。 フレームの単位は音源のフレーム。
struct Context<'a> {
    interleaved: &'a [f32],
    channels: usize,
    /// 出力の範囲 (音源に切り詰めた後)。
    start: usize,
    end: usize,
    /// 音源のフレーム数。
    total: usize,
    /// 5 ms のフレーム数。
    ramp_max: usize,
    /// 位相の合わせ直しに使う 50 ms のフレーム数。
    align_span: usize,
}

impl<'a> Context<'a> {
    /// `start..end` (音源に切り詰めた出力の範囲) と `sample_rate` から、5 ms と 50 ms のフレーム数を決める。
    fn new(
        interleaved: &'a [f32],
        channels: usize,
        (start, end): (usize, usize),
        total: usize,
        sample_rate: u32,
    ) -> Context<'a> {
        Context {
            interleaved,
            channels,
            start,
            end,
            total,
            ramp_max: frames_in_ms(sample_rate, RAMP_MS),
            align_span: frames_in_ms(sample_rate, ALIGN_MS),
        }
    }
}

impl Context<'_> {
    /// 有声の区間 (解析のフレーム `first..after_last`) を PSOLA で処理し、範囲と重なる部分を `samples` に書く。
    fn render_run(
        &self,
        input: &PhraseRenderInput<'_>,
        curve: &[f64],
        first: usize,
        after_last: usize,
        samples: &mut [f32],
    ) {
        let hop = frame_index(u64::from(input.frames.hop())).max(1);
        let span_start = first.saturating_mul(hop);
        let span_end = after_last.saturating_mul(hop).min(self.total);
        if span_start >= span_end || span_end <= self.start || span_start >= self.end {
            return;
        }
        let len = span_end - span_start;
        let all_marks = input.pitch_marks.marks();
        let low = all_marks.partition_point(|mark| frame_index(mark.0) < span_start);
        let high = all_marks.partition_point(|mark| frame_index(mark.0) < span_end);
        let marks: Vec<usize> = all_marks[low..high]
            .iter()
            .map(|mark| frame_index(mark.0) - span_start)
            .collect();
        let ratios: Vec<f64> = marks
            .iter()
            .map(|mark| {
                let shift = shift_at(curve, first, after_last - 1, hop, span_start + mark);
                (shift / 1200.0).exp2()
            })
            .collect();
        let ramp = self.ramp_max.min(len / 2);
        let written = span_start.max(self.start)..span_end.min(self.end);
        let mut signal = vec![0.0_f32; len];
        let mut shifted = vec![0.0_f32; len];
        for channel in 0..self.channels {
            for (position, slot) in signal.iter_mut().enumerate() {
                *slot = self.interleaved[(span_start + position) * self.channels + channel];
            }
            psola_shift_with_span(&signal, &marks, &ratios, self.align_span, &mut shifted);
            for frame in written.clone() {
                let position = frame - span_start;
                let weight = run_blend_weight(position, len, ramp);
                samples[(frame - self.start) * self.channels + channel] =
                    blend(signal[position], shifted[position], weight);
            }
        }
    }

    /// 無音化した音符の範囲 (範囲と重なる部分) に係数を掛ける。 接して並ぶ無音化した音符の列は
    /// 1 つの範囲として扱い、フェードは範囲の両端にだけ入れる (間の音符の境界にはフェードを入れない)。
    fn mute(&self, phrase: &Phrase, samples: &mut [f32]) {
        for (range_start, range_end) in muted_ranges(phrase) {
            let len = range_end.saturating_sub(range_start);
            for frame in range_start.max(self.start)..range_end.min(self.end) {
                let coefficient = mute_coefficient(frame - range_start, len, self.ramp_max);
                let base = (frame - self.start) * self.channels;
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

    /// のりしろで、元のサンプルとレンダリング結果を線形にクロスフェードする。
    fn crossfade_margins(&self, phrase: &Phrase, samples: &mut [f32]) {
        let (Some(first), Some(last)) = (phrase.notes().first(), phrase.notes().last()) else {
            return;
        };
        let first_start = frame_index(first.src.start.0);
        let last_end = frame_index(last.src.end.0);
        let margin_before = first_start.saturating_sub(self.start) as u64;
        let margin_after = self.end.saturating_sub(last_end) as u64;
        for frame in self.start..self.end {
            let weight = if frame < first_start {
                margin_weight((frame - self.start) as u64, margin_before)
            } else if frame >= last_end {
                margin_weight((self.end - 1 - frame) as u64, margin_after)
            } else {
                continue;
            };
            let base = (frame - self.start) * self.channels;
            for channel in 0..self.channels {
                let original = self.interleaved[frame * self.channels + channel];
                samples[base + channel] = blend(original, samples[base + channel], weight);
            }
        }
    }
}

/// 無音化した音符の範囲 `(始まり, 終わり)` (音源のフレーム)。 前の `src.end` が次の `src.start` に等しい
/// 無音化した音符の列は、1 つの範囲にまとめる。
pub(crate) fn muted_ranges(phrase: &Phrase) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut previous_end: Option<u64> = None;
    for note in phrase.notes() {
        if !note.muted {
            previous_end = None;
            continue;
        }
        let end = frame_index(note.src.end.0);
        match (ranges.last_mut(), previous_end) {
            (Some(range), Some(previous_end)) if previous_end == note.src.start.0 => {
                range.1 = end;
            }
            _ => ranges.push((frame_index(note.src.start.0), end)),
        }
        previous_end = Some(note.src.end.0);
    }
    ranges
}

/// 連続した `Voiced` のフレームの区間を `(最初のフレーム, 最後のフレームの次)` で返す。
pub(crate) fn voiced_runs(class: &[FrameClass]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < class.len() {
        if class[index] != FrameClass::Voiced {
            index += 1;
            continue;
        }
        let first = index;
        while index < class.len() && class[index] == FrameClass::Voiced {
            index += 1;
        }
        runs.push((first, index));
    }
    runs
}

/// 時刻 `time` (音源のフレーム) の変化量 (セント)。 解析のフレーム `first..=last` だけを使って、
/// フレームの時刻 `i × hop` の間を線形に補間する。 区間の外は端のフレームの値で延長する。
pub(crate) fn shift_at(curve: &[f64], first: usize, last: usize, hop: usize, time: usize) -> f64 {
    let (Some(&head), Some(&tail)) = (curve.get(first), curve.get(last)) else {
        return 0.0;
    };
    let index = time / hop;
    if index < first {
        return head;
    }
    if index >= last {
        return tail;
    }
    let from = curve[index];
    let to = curve[index + 1];
    let fraction = (time - index * hop) as f64 / hop as f64;
    from + (to - from) * fraction
}

/// `original` から `processed` への線形のつなぎ。 重みが 0 なら `original`、1 なら `processed` そのもの。
pub(crate) fn blend(original: f32, processed: f32, weight: f64) -> f32 {
    if weight <= 0.0 {
        original
    } else if weight >= 1.0 {
        processed
    } else {
        let original = f64::from(original);
        (original + (f64::from(processed) - original) * weight) as f32
    }
}

/// `milliseconds` ミリ秒のフレーム数 (切り捨て)。
pub(crate) fn frames_in_ms(sample_rate: u32, milliseconds: u64) -> usize {
    frame_index(u64::from(sample_rate) * milliseconds / 1000)
}

pub(crate) fn frame_index(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// 有声の区間の端のつなぎで、PSOLA の出力に掛ける重み。 区間の長さ `len`、区間の中の位置 `position`、
/// つなぎの長さ `ramp` から、端で 0 (元のサンプル)、端から `ramp` 以上内側で 1 の線形の値を返す。
/// つなぎが 0 なら 0 (元のサンプル)。
pub(crate) fn run_blend_weight(position: usize, len: usize, ramp: usize) -> f64 {
    if ramp == 0 || position >= len {
        return 0.0;
    }
    let edge = position.min(len - 1 - position);
    (edge as f64 / ramp as f64).min(1.0)
}

/// 無音化の係数。 範囲の長さ `len`、範囲の中の位置 `position`、つなぎの長さの上限 `ramp_max` から、
/// 始まりと終わりの `ramp = min(ramp_max, len / 2)` で 1 から 0 へ線形に下げて上げ、その間は 0 を返す。
/// 端からの距離 `edge` (端のサンプルが 0) のサンプルは `1 − (edge + 1) / ramp`。 端のサンプルが
/// `1 − 1/ramp`、端から `ramp − 1` 離れたサンプルが 0 になるので、範囲が 10 ms 以下でも真ん中が 0 になる。
/// つなぎが 0 (範囲が 1 サンプル以下) なら 0。
pub(crate) fn mute_coefficient(position: usize, len: usize, ramp_max: usize) -> f64 {
    let ramp = ramp_max.min(len / 2);
    if ramp == 0 || position >= len {
        return 0.0;
    }
    let edge = position.min(len - 1 - position);
    (1.0 - (edge + 1) as f64 / ramp as f64).max(0.0)
}

/// のりしろのクロスフェードで、レンダリング結果に掛ける重み。 範囲の端からの距離 `distance` (端のサンプルが 0)、
/// のりしろの長さ `margin` から、線形の値を返す。 のりしろが 0 なら 1。
pub(crate) fn margin_weight(distance: u64, margin: u64) -> f64 {
    if margin == 0 {
        return 1.0;
    }
    (distance as f64 / margin as f64).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-12
    }

    #[test]
    fn the_context_derives_the_ramp_and_the_alignment_span_from_the_sample_rate() {
        let original = [0.0_f32; 4];
        for (rate, ramp, span) in [
            (48_000, 240, 2_400),
            (44_100, 220, 2_205),
            (11_025, 55, 551),
            (96_000, 480, 4_800),
        ] {
            let context = Context::new(&original, 1, (0, 4), 4, rate);
            assert_eq!(context.ramp_max, ramp, "{rate} Hz");
            assert_eq!(context.align_span, span, "{rate} Hz");
        }
    }

    #[test]
    fn frames_in_ms_follows_the_sample_rate() {
        assert_eq!(frames_in_ms(48_000, 50), 2_400);
        assert_eq!(frames_in_ms(48_000, 5), 240);
        assert_eq!(frames_in_ms(44_100, 50), 2_205);
        assert_eq!(frames_in_ms(44_100, 5), 220);
        assert_eq!(frames_in_ms(8_000, 50), 400);
        assert_eq!(frames_in_ms(0, 50), 0);
    }

    #[test]
    fn run_blend_weight_rises_linearly_from_both_ends() {
        // 長さ 1000、つなぎ 240
        assert!(close(run_blend_weight(0, 1000, 240), 0.0));
        assert!(close(run_blend_weight(120, 1000, 240), 0.5));
        assert!(close(run_blend_weight(239, 1000, 240), 239.0 / 240.0));
        assert!(close(run_blend_weight(240, 1000, 240), 1.0));
        assert!(close(run_blend_weight(500, 1000, 240), 1.0));
        assert!(close(run_blend_weight(759, 1000, 240), 1.0));
        assert!(close(run_blend_weight(760, 1000, 240), 239.0 / 240.0));
        assert!(close(run_blend_weight(879, 1000, 240), 0.5));
        assert!(close(run_blend_weight(999, 1000, 240), 0.0));
    }

    #[test]
    fn run_blend_weight_is_zero_when_there_is_no_ramp() {
        assert!(close(run_blend_weight(0, 1, 0), 0.0));
        assert!(close(run_blend_weight(0, 0, 0), 0.0));
    }

    #[test]
    fn mute_coefficient_reaches_zero_at_the_last_sample_of_each_ramp() {
        // 長さ 1000、つなぎの上限 240。 端のサンプルは 239/240、端から 239 離れたサンプルが 0
        assert!(close(mute_coefficient(0, 1000, 240), 239.0 / 240.0));
        assert!(close(mute_coefficient(1, 1000, 240), 238.0 / 240.0));
        assert!(close(mute_coefficient(120, 1000, 240), 119.0 / 240.0));
        assert!(close(mute_coefficient(238, 1000, 240), 1.0 / 240.0));
        assert!(close(mute_coefficient(239, 1000, 240), 0.0));
        assert!(close(mute_coefficient(240, 1000, 240), 0.0));
        assert!(close(mute_coefficient(500, 1000, 240), 0.0));
        assert!(close(mute_coefficient(759, 1000, 240), 0.0));
        assert!(close(mute_coefficient(760, 1000, 240), 0.0));
        assert!(close(mute_coefficient(761, 1000, 240), 1.0 / 240.0));
        assert!(close(mute_coefficient(879, 1000, 240), 119.0 / 240.0));
        assert!(close(mute_coefficient(998, 1000, 240), 238.0 / 240.0));
        assert!(close(mute_coefficient(999, 1000, 240), 239.0 / 240.0));
    }

    #[test]
    fn mute_coefficient_splits_a_short_range_into_halves_with_zeros_in_the_middle() {
        // 10 ms ちょうど (480): 半分ずつ。 真ん中の 2 サンプルが 0
        assert!(close(mute_coefficient(0, 480, 240), 239.0 / 240.0));
        assert!(close(mute_coefficient(238, 480, 240), 1.0 / 240.0));
        assert!(close(mute_coefficient(239, 480, 240), 0.0));
        assert!(close(mute_coefficient(240, 480, 240), 0.0));
        assert!(close(mute_coefficient(241, 480, 240), 1.0 / 240.0));
        assert!(close(mute_coefficient(479, 480, 240), 239.0 / 240.0));
        // 10 ms を 1 フレーム超える (481): 真ん中の 3 サンプルが 0
        assert!(close(mute_coefficient(238, 481, 240), 1.0 / 240.0));
        assert!(close(mute_coefficient(239, 481, 240), 0.0));
        assert!(close(mute_coefficient(240, 481, 240), 0.0));
        assert!(close(mute_coefficient(241, 481, 240), 0.0));
        assert!(close(mute_coefficient(242, 481, 240), 1.0 / 240.0));
        // 8 ms (384): 半分の 192 ずつ
        assert!(close(mute_coefficient(0, 384, 240), 191.0 / 192.0));
        assert!(close(mute_coefficient(190, 384, 240), 1.0 / 192.0));
        assert!(close(mute_coefficient(191, 384, 240), 0.0));
        assert!(close(mute_coefficient(192, 384, 240), 0.0));
        assert!(close(mute_coefficient(193, 384, 240), 1.0 / 192.0));
        assert!(close(mute_coefficient(383, 384, 240), 191.0 / 192.0));
    }

    #[test]
    fn mute_coefficient_is_zero_for_ranges_of_one_to_three_samples() {
        for len in 0..=3 {
            for position in 0..len {
                assert!(
                    close(mute_coefficient(position, len, 240), 0.0),
                    "{len} {position}"
                );
            }
        }
        // 長さ 4 はつなぎ 2: 端が 1/2、その内側が 0
        assert!(close(mute_coefficient(0, 4, 240), 0.5));
        assert!(close(mute_coefficient(1, 4, 240), 0.0));
        assert!(close(mute_coefficient(2, 4, 240), 0.0));
        assert!(close(mute_coefficient(3, 4, 240), 0.5));
    }

    #[test]
    fn shift_at_interpolates_only_between_the_frames_of_the_run() {
        // フレーム 0 と 4 は有声の区間の外 (値 -1000 は使わない)。 区間はフレーム 1 から 3
        let curve = [-1000.0, 100.0, 200.0, 400.0, -1000.0];
        let at = |time| shift_at(&curve, 1, 3, 240, time);
        // 区間の始まりのフレームの時刻の前は、始まりのフレームの値
        assert!(close(at(0), 100.0));
        assert!(close(at(239), 100.0));
        // フレームの時刻の間は線形
        assert!(close(at(240), 100.0));
        assert!(close(at(300), 125.0));
        assert!(close(at(360), 150.0));
        assert!(close(at(480), 200.0));
        assert!(close(at(600), 300.0));
        assert!(close(at(719), 400.0 - 200.0 / 240.0));
        // 最後のフレームの時刻以降は、最後のフレームの値 (区間の外のフレームへ向かわない)
        assert!(close(at(720), 400.0));
        assert!(close(at(840), 400.0));
        assert!(close(at(5_000), 400.0));
    }

    #[test]
    fn shift_at_returns_zero_for_frames_outside_the_curve() {
        assert!(close(shift_at(&[1.0, 2.0], 5, 6, 240, 100), 0.0));
        assert!(close(shift_at(&[], 0, 0, 240, 0), 0.0));
    }

    fn test_note(start: u64, end: u64) -> vox_model::Note {
        use vox_model::{
            Cents, FrameCount, Layered, Note, NoteId, OutputSpan, TimingLayers, TrackFrame,
        };
        let layered = |base| Layered {
            base,
            auto: None,
            manual: None,
        };
        Note {
            id: NoteId(1),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            center: Layered {
                base: Cents(6000.0),
                auto: None,
                manual: None,
            },
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 1.0,
            tags: std::collections::BTreeSet::new(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(end - start),
                },
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    /// 元のサンプルがすべて 0、レンダリング結果がすべて 1 のとき、のりしろの結果はそのまま重みになる。
    fn crossfaded(range: (usize, usize), note: (u64, u64)) -> Vec<f32> {
        let original = vec![0.0_f32; 3_000];
        let context = Context::new(&original, 1, range, 3_000, 48_000);
        let phrase = Phrase::new(vec![test_note(note.0, note.1)]).expect("1 音符");
        let mut samples = vec![1.0_f32; range.1 - range.0];
        context.crossfade_margins(&phrase, &mut samples);
        samples
    }

    #[test]
    fn crossfade_margins_ramps_in_before_the_first_note() {
        // 範囲 1000..2000、音符 1200..1700。 前ののりしろは 200 フレーム、後ろは 300 フレーム
        let samples = crossfaded((1_000, 2_000), (1_200, 1_700));
        assert_eq!(samples[0], 0.0);
        assert!((samples[1] - 1.0 / 200.0).abs() < 1e-6);
        assert!((samples[100] - 0.5).abs() < 1e-6);
        assert!((samples[199] - 199.0 / 200.0).abs() < 1e-6);
        // 音符の始まりから終わりまでは手を付けない
        assert_eq!(samples[200], 1.0);
        assert_eq!(samples[500], 1.0);
        assert_eq!(samples[699], 1.0);
    }

    #[test]
    fn crossfade_margins_ramps_out_after_the_last_note() {
        let samples = crossfaded((1_000, 2_000), (1_200, 1_700));
        // 音符の終わり (範囲の 700) から範囲の終わりまで。 最後のサンプルが元の音
        assert!((samples[700] - 299.0 / 300.0).abs() < 1e-6);
        assert!((samples[850] - 149.0 / 300.0).abs() < 1e-6);
        assert!((samples[998] - 1.0 / 300.0).abs() < 1e-6);
        assert_eq!(samples[999], 0.0);
    }

    #[test]
    fn crossfade_margins_does_nothing_on_a_side_without_margin() {
        // 範囲の始まりが音符の始まりと同じ、または後ろにあれば、前ののりしろはない
        for start in [1_200, 1_300] {
            let samples = crossfaded((start, 2_000), (1_200, 1_800));
            assert_eq!(samples[0], 1.0, "{start}");
            assert_eq!(samples[1_799 - start], 1.0);
        }
        // 範囲の終わりが音符の終わり以前なら、後ろののりしろはない
        for end in [1_800, 1_700] {
            let samples = crossfaded((1_000, end), (1_200, 1_800));
            assert_eq!(*samples.last().expect("空でない"), 1.0, "{end}");
        }
    }

    #[test]
    fn margin_weight_rises_linearly_from_the_range_edge() {
        assert!(close(margin_weight(0, 960), 0.0));
        assert!(close(margin_weight(480, 960), 0.5));
        assert!(close(margin_weight(959, 960), 959.0 / 960.0));
        assert!(close(margin_weight(0, 0), 1.0));
    }
    use vox_model::{AnalysisHash, Cents, FrameCount, SourceHash};
    use vox_testkit::{formant_voice, silence};

    const RATE: u32 = 48_000;
    const HOP: usize = 240;
    /// 母音の音高 (220 Hz)。
    const PITCH: f64 = 5_700.0;
    /// 母音は 9600 から 52800 まで (フレーム 40 から 220)。 その前後は無音。
    const TOTAL: usize = 64_320;

    struct VecSource(Vec<f32>);

    // SAFETY: `&self` からは `Vec` を変えられず、`interleaved` は毎回同じ `Vec` の中身を返す。
    // チャンネル数 1 で、`frames()` は `Vec` の長さなので、長さは `frames() × channels()` になる。
    unsafe impl SourceSamples for VecSource {
        fn interleaved(&self) -> &[f32] {
            &self.0
        }
        fn channels(&self) -> u16 {
            1
        }
        fn sample_rate(&self) -> u32 {
            RATE
        }
        fn frames(&self) -> FrameCount {
            FrameCount(self.0.len() as u64)
        }
    }

    struct Fixture {
        source: VecSource,
        frames: AnalysisFrames,
        marks: PitchMarks,
    }

    fn fixture() -> Fixture {
        let vowel = formant_voice(RATE, 43_200, |_| PITCH, |_| 1.0);
        let mut samples = silence(9_600);
        samples.extend(&vowel.samples);
        samples.extend(silence(TOTAL - 52_800));
        assert_eq!(samples.len(), TOTAL);
        let class: Vec<FrameClass> = (0..TOTAL / HOP)
            .map(|frame| {
                if (40..220).contains(&frame) {
                    FrameClass::Voiced
                } else {
                    FrameClass::Silence
                }
            })
            .collect();
        let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
        let f0 = class
            .iter()
            .map(|class| voiced(class).then_some(Cents(PITCH)))
            .collect();
        let drift = class
            .iter()
            .map(|class| voiced(class).then_some(Cents(0.0)))
            .collect();
        let len = class.len();
        let frames = AnalysisFrames::new(
            RATE,
            HOP as u32,
            1,
            f0,
            drift,
            vec![0.5; len],
            vec![-20.0; len],
            class,
        )
        .expect("解析のフレームの値");
        let marks = PitchMarks::new(
            SourceHash([1; 32]),
            AnalysisHash([2; 32]),
            RATE,
            1,
            vowel
                .cycle_starts
                .iter()
                .map(|start| SourceFrame((start + 9_600) as u64))
                .collect(),
        )
        .expect("狭義に増えるマーク");
        Fixture {
            source: VecSource(samples),
            frames,
            marks,
        }
    }

    /// 200 セント上げた音符 1 つのフレーズ。
    fn raised_phrase(start: u64, end: u64) -> Phrase {
        let mut note = test_note(start, end);
        note.center.base = Cents(PITCH);
        note.center.manual = Some(Cents(PITCH + 200.0));
        Phrase::new(vec![note]).expect("1 音符")
    }

    /// 音符 [10560, 52800) に、10800 から 14400 まで +200 セントの区間を描いたフレーズ。
    /// 描いた区間の端のつなぎは、レンダリングの範囲の内側のフレームだけに入るので、範囲の始まりが
    /// 10560 か 9600 かで目標のカーブが変わる。
    fn drawn_phrase() -> Phrase {
        use vox_model::{CurveOverride, CurveSpan};
        let mut note = test_note(10_560, 52_800);
        note.center.base = Cents(PITCH);
        let span = CurveSpan::new(vec![
            (SourceFrame(10_800), Cents(200.0)),
            (SourceFrame(14_400), Cents(200.0)),
        ])
        .expect("2 点以上で増加する区間");
        note.curve_override =
            Some(CurveOverride::new(vec![span], range_of(10_560, 52_800)).expect("音符の中"));
        Phrase::new(vec![note]).expect("1 音符")
    }

    fn range_of(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    fn render_with<'a>(
        fixture: &'a Fixture,
        phrase: &'a Phrase,
        range: SourceRange,
    ) -> PhraseRenderInput<'a> {
        PhraseRenderInput {
            source: &fixture.source,
            phrase,
            range,
            frames: &fixture.frames,
            pitch_marks: &fixture.marks,
        }
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    #[test]
    fn render_psola_with_the_same_target_matches_render() {
        let fixture = fixture();
        let phrase = raised_phrase(10_560, 52_800);
        let range = range_of(9_600, 62_400);
        let input = render_with(&fixture, &phrase, range);
        let direct = render_psola(&input, range);
        let through_trait = PsolaRenderer.render(&input);
        assert_eq!(direct.range, range);
        assert_eq!(direct.samples.len(), 52_800);
        assert!(
            bits(&direct.samples) == bits(&through_trait.samples),
            "render_psola(input, input.range) と render がビット単位で同じ"
        );
        assert_eq!(direct.range, through_trait.range);
    }

    #[test]
    fn render_psola_writes_only_the_range_and_keeps_the_target_curve() {
        let fixture = fixture();
        let phrase = drawn_phrase();
        let target = range_of(9_600, 62_400);
        // 前ののりしろを 960 から 0 に止めた書き出す範囲
        let narrow = range_of(10_560, 62_400);
        let full = render_psola(&render_with(&fixture, &phrase, target), target);
        let stopped = render_psola(&render_with(&fixture, &phrase, narrow), target);
        assert_eq!(stopped.range, narrow);
        assert_eq!(stopped.samples.len(), 51_840);
        assert!(
            bits(&stopped.samples[..52_800 - 10_560])
                == bits(&full.samples[10_560 - 9_600..52_800 - 9_600]),
            "音符の範囲のサンプルは目標の範囲で作った結果と同じ"
        );
        // 目標を書き出す範囲と同じにすると、目標のカーブが変わって音符の中のサンプルも変わる
        let own = render_psola(&render_with(&fixture, &phrase, narrow), narrow);
        assert!(
            bits(&own.samples[..52_800 - 10_560]) != bits(&stopped.samples[..52_800 - 10_560]),
            "目標の範囲がカーブに効いている"
        );
    }

    #[test]
    fn a_stopped_margin_fades_over_the_shortened_margin() {
        let fixture = fixture();
        let phrase = drawn_phrase();
        let target = range_of(9_600, 62_400);
        let original = fixture.source.interleaved();
        // 前ののりしろを 480 に止めた結果 (A)、960 の結果 (B)、0 の結果 (C)。 目標は同じ
        let a = render_psola(
            &render_with(&fixture, &phrase, range_of(10_080, 62_400)),
            target,
        );
        let b = render_psola(&render_with(&fixture, &phrase, target), target);
        let c = render_psola(
            &render_with(&fixture, &phrase, range_of(10_560, 62_400)),
            target,
        );
        assert_eq!(a.samples[0].to_bits(), original[10_080].to_bits());
        assert_eq!(a.samples[480].to_bits(), c.samples[0].to_bits());
        // B の重みは (位置 - 9600) / 960。 そこからレンダリング結果を戻し、A の重み (位置 - 10080) / 480 で作り直す
        let mut changed = 0;
        for position in [10_200_usize, 10_320, 10_440, 10_559] {
            let before = f64::from(original[position]);
            let blended_960 = f64::from(b.samples[position - 9_600]);
            let rendered = before + (blended_960 - before) / ((position - 9_600) as f64 / 960.0);
            let expected = before + (rendered - before) * ((position - 10_080) as f64 / 480.0);
            let actual = f64::from(a.samples[position - 10_080]);
            assert!(
                (actual - expected).abs() < 1e-5,
                "{position}: {actual} {expected}"
            );
            if (rendered - before).abs() > 1e-3 {
                changed += 1;
            }
        }
        assert!(changed >= 3, "レンダリング結果が元と違う位置で確かめている");
    }

    /// FNV-1a (64 ビット) で、サンプルのビット列をまとめた値にする。
    fn checksum(samples: &[f32]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for sample in samples {
            for byte in sample.to_bits().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        hash
    }

    #[test]
    fn the_render_output_matches_the_checksum_recorded_before_the_split() {
        let fixture = fixture();
        let phrase = raised_phrase(10_560, 52_800);
        let range = range_of(9_600, 62_400);
        let rendered = PsolaRenderer.render(&render_with(&fixture, &phrase, range));
        // 分け直す前の `PsolaRenderer::render` の出力から求めた値
        assert_eq!(checksum(&rendered.samples), 730_439_500_922_775_143);
    }
}
