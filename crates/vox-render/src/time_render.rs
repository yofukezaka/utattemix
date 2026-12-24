//! 時間を変えるレンダリング: フレーズの音を、時間マップのとおりに伸縮・移動しながら作る。

use std::sync::Arc;

use vox_dsp::{StretchInput, psola_stretch};
use vox_model::{
    AnalysisFrames, FrameClass, Note, OutputSpan, Phrase, PitchMarks, SegmentKind, SourceRange,
    TimeMap, TimeSegment,
};

use crate::gap_render::{GapRenderInput, render_gap};
use crate::renderer::{
    PhraseRenderInput, blend, frame_index, frames_in_ms, mute_coefficient, muted_ranges,
    render_psola, run_tail_extension, shift_at, voiced_runs,
};
use crate::time_plan::{joint_frames, source_to_output};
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
    /// `range` は `targets` が足りないときの目標の範囲と、次の音符が分からないときの次の音符の始まり
    /// (`next_start`) に使う。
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
///   つなぎ以下の間はここで作る。
/// - それ以外の連続した区分 (1:1 の区分と母音の伸縮の区分): 出力のサンプルごとに、時間マップが指す元音源の
///   位置を求める。 1:1 の区分では元のサンプルを整数フレームずらして写し、母音の伸縮の区分では位置が小数になる。
///   写した音を出力に置いた後、有声の区間 (連続した `Voiced` のフレーム) の中で、音高の変化量が 0 でない所と、
///   伸縮する所だけを、`psola_stretch` で作り直して置き換える。 音高の変化量が 0 で伸縮もない部分は、元のサンプルを
///   ずらして写したままで、ビット単位で同じになる。
///
/// **声の区間の終わりの信号**: `psola_stretch` に渡す元の信号は、有声の区間の中の音だけでなく、区間の終わりから最後のマークの
/// 間隔 (最後の 2 つのマークの差) の分だけ外まで延ばしたものにする (`run_tail_extension`。 `PsolaRenderer` と同じ長さ。
/// 音源の終わりより先は 0。 マークが 2 つ未満なら延ばさない。 マークは足さない)。 区間の中の音だけを渡すと、最後のマークの
/// 切り出しの右半分が区間の終わりで途中で切れて値が跳ぶため。 出力に書く範囲と、作り直した部分の端の 5 ms のつなぎは、
/// 延ばす前の区間で決める。
///
/// 目標の音高の変化量は、フレーズごとに `pitch_shift_curve_in(フレーズ, フレーム, 目標の範囲)` で求め (今の候補の範囲で
/// 求めるので、のりしろを止めても変わらない)、出力のサンプルに当たる元音源の位置の値を使う。
///
/// **周期の端数**: 作り直した部分の終わりの端数 (`psola_stretch` の `carry_out`) は、四捨五入したサンプル数だけ後ろの
/// 元のサンプルをずらして続け、次の作り直す部分の `carry_in` に渡す。 持ち越すのは、くっついた音符 (間が 0 フレームで
/// 続く音符の列。 フレーズをまたぐ) の中の、有声のフレームが続く間だけである。
/// 戻すのは、持ち越した声から時間マップの位置の音への、重みが二乗余弦のクロスフェード (`Window`) で、
/// - 途中で声が途切れたとき: 最初の有声でないフレームから、つなぎの長さで
/// - 音符の終わりに有声のまま達したとき: 後ろの間がつなぎの長さより長ければ音符の直後の部分 (つなぎの長さ) で、
///   つなぎ以下の間なら間の頭で (長さは、つなぎの長さと、出力での間の長さから直前の子音とみなす部分を
///   除いた長さの小さい方)
///
/// 範囲の終わりに達して戻す所がなければ (間が 0 フレームの端)、端数は捨て、作った声を隣の音へ直接つなぐ。
/// 作り直した部分 (`rebuild` の 1 回の呼び出しの範囲) の両端には、作り直した声から、端のすぐ外に実際に置く音を 1:1 で
/// 延ばしたものへの 5 ms のつなぎを入れる (範囲が短ければ、範囲の半分まで)。 `psola_stretch` は周期ごとの補正を最初の周期
/// からかけるので、端で元のサンプルとサンプル単位でずれることがあり、つなぎで継ぎ目を消す。 始まりは前の添字の元の
/// サンプルを持ち越した端数だけずらして続けた音へ線形で、終わりは後ろの元のサンプルを終わりの端数だけずらして手前へ
/// 延ばした音 (続く `Window` の頭とつながる) へ二乗余弦でつなぐ。 つなぎを入れないのは、作り直しがフレーズの境で分かれて
/// 声が続く端と、有声の区間が範囲の外へ続く端 (範囲の始まりや終わりで切れた所) である。
///
/// まとめた要素 (くっついたフレーズ) の中で、時間の編集がないフレーズのうち、端数が届かない所は `render_psola`
/// (今の経路) の結果を写す (音を作り直す編集がないフレーズは、元のサンプルをそのまま写す)。 端数が届く範囲は、前のフレーズから持ち越した端数が生じた作り直しの終わりから、端数が
/// 0 まで吸収された作り直しの終わり (吸収されなければ戻しきる位置) まで。 写すフレーズの中で生じた端数は、そのフレーズの
/// 終わりで捨てる (後ろは時間マップの位置で、戻すつなぎも置かない)。
///
/// 無音化した音符の範囲は、時間マップで出力の位置に写し、両端の 5 ms で 1 から 0 へ下げて上げる係数を掛ける。
///
/// 音源の外を指す位置は無音になる。 マークが使えない有声の区間は、`psola_stretch` が元のサンプルの補間を返す。
/// 出力の長さは常に `input.output.len` (確保できない長さのときは空)。 チャンネルごとに同じ処理をかける
/// (ピッチマーク・比・係数・端数は共通)。 同じ入力からは、ビット単位で同じ結果を返す。 panic しない。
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
    let notes = note_ranges(input.phrases, source_frames);
    let sample_rate = input.source.sample_rate();
    let block = Block {
        input,
        interleaved,
        channels,
        source_frames,
        hop: frame_index(u64::from(input.frames.hop())).max(1),
        joint: frame_index(joint_frames(sample_rate, input.params.joint_ms)),
        ramp: frames_in_ms(sample_rate, u64::from(input.params.joint_ms)),
        out_len,
        curve: target_curve(input),
        runs: voiced_runs(input.frames.class()),
        chains: chains_of(&notes),
        phrase_spans: phrase_spans(input.phrases, source_frames),
        notes,
    };
    block.render(&mut samples);
    TimeRenderedSegment {
        output: input.output,
        samples,
    }
}

/// 範囲に含まれるフレーズの音符の元音源の範囲 (音源の長さで切ったもの。 元音源時刻の順)。
fn note_ranges(phrases: &[Arc<Phrase>], source_frames: usize) -> Vec<(usize, usize)> {
    phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| {
            (
                frame_index(note.src.start.0).min(source_frames),
                frame_index(note.src.end.0).min(source_frames),
            )
        })
        .filter(|&(start, end)| start < end)
        .collect()
}

/// フレーズごとの、最初の音符の始まりと最後の音符の終わり (音源の長さで切ったもの。 元音源時刻の順。
/// 音符がないフレーズは含めない)。
fn phrase_spans(phrases: &[Arc<Phrase>], source_frames: usize) -> Vec<(usize, usize)> {
    phrases
        .iter()
        .filter_map(|phrase| Some((phrase.notes().first()?, phrase.notes().last()?)))
        .map(|(first, last)| {
            (
                frame_index(first.src.start.0).min(source_frames),
                frame_index(last.src.end.0).min(source_frames),
            )
        })
        .collect()
}

/// くっついた音符 (前の終わりと次の始まりが等しい) の列を 1 つの範囲にまとめた列。 フレーズの境をまたぐ。
fn chains_of(notes: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut chains: Vec<(usize, usize)> = Vec::new();
    for &(start, end) in notes {
        match chains.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => chains.push((start, end)),
        }
    }
    chains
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
    /// 戻すつなぎの長さ (`joint_ms` のフレーム数。 時間マップと計画と同じ四捨五入)。
    joint: usize,
    /// 作り直した声の有声の区間の始まりのつなぎと、無音化のフェードの長さ (`joint_ms` のフレーム数。
    /// 今の経路 (`psola-1`) と同じ切り捨て)。
    ramp: usize,
    /// 出力のフレーム数。
    out_len: usize,
    /// 目標のカーブ (解析のフレームごとのセント)。
    curve: Vec<f64>,
    /// 有声の区間 `(最初のフレーム, 最後のフレームの次)`。
    runs: Vec<(usize, usize)>,
    /// 範囲に含まれるフレーズの音符の元音源の範囲。
    notes: Vec<(usize, usize)>,
    /// くっついた音符の列 (端数を持ち越せる範囲)。
    chains: Vec<(usize, usize)>,
    /// フレーズごとの最初の音符の始まりと最後の音符の終わり (元音源の位置)。 まとめた要素の中で、前のフレーズから
    /// 端数が届くかと、今の経路の結果に置き換えるフレーズの中で生じた端数を捨てるかを、ここで確かめる。
    phrase_spans: Vec<(usize, usize)>,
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
    /// 最後のサンプルの次の元音源の位置 (最後の区分の元音源の範囲を、出力に入る分だけ進めた位置)。
    next: f64,
}

/// 端数を戻すつなぎ。 出力の `start` から `len` サンプルで、元のサンプルを `delay` ずらして続けた声から、時間マップの位置の
/// 音 (すでに出力に置いた音) へ、二乗余弦の重みで戻す。
struct Window {
    /// ブロックの始まりから数えた最初のサンプルの位置。
    start: usize,
    len: usize,
    /// `start` のサンプルに当たる、ずらす前の元音源の位置。 続くサンプルは 1 サンプルずつ進む。
    anchor: f64,
    /// 元のサンプルをずらすサンプル数 (後ろへ)。
    delay: i64,
}

/// 端数の持ち越しの記録。
#[derive(Default)]
struct CarryLog {
    windows: Vec<Window>,
    /// 端数が出力のサンプルに届いた範囲 `(始まり, 戻しきる位置)`。 始まりは、端数が生じた作り直しの終わり。
    reaches: Vec<(usize, usize)>,
}

/// くっついた音符の列の中の、有声の区間のサンプルの範囲。
struct Chain {
    /// 部分の中の添字の範囲。
    begin: usize,
    end: usize,
    /// 列の終わりより前に有声の区間が終わったか (途中で声が途切れた)。
    stopped: bool,
    /// 列の終わりの元音源の位置。
    chain_end: usize,
}

/// 有声の区間 1 つについて、部分の中で変わらない値。
struct RunContext {
    /// 区間の最初と最後の次の出力のサンプルの添字 (部分の中の添字)。
    low: usize,
    high: usize,
    /// 区間の始まりが本当の始まり (範囲の始まりで切れていない) か。
    real_start: bool,
    /// 区間の終わりが範囲の終わりで切れている (有声が範囲の外へ続く) か。
    cut_end: bool,
    /// `low..high` の音高の変化量 (セント)。
    shifts: Vec<f64>,
    /// 区間の中のピッチマーク (区間の始まりからの相対)。
    marks: Vec<usize>,
    /// チャンネルごとの区間の信号。 区間の終わりから最後のマークの間隔の分だけ外まで延ばした部分を含む
    /// (`run_tail_extension`。 長さは `span_start..` から区間の終わり + 延ばす長さまで。 音源の終わりより先は 0)。
    signals: Vec<Vec<f32>>,
    /// 区間の始まりの元音源の位置。
    span_start: usize,
}

impl RunContext {
    /// 部分の中の添字 `index` が作り直す所か (音高の変化量が 0 でない、または 1 サンプルずつ進まない)。
    fn is_rebuilt(&self, stretch: &Stretch, index: usize) -> bool {
        !(stretch.unit[index] && self.shifts[index - self.low] == 0.0)
    }

    /// 部分の中の添字 `begin..end` の作り直しの、始まりと終わりにつなぎを入れるか。 つなぎを入れないのは、
    /// - 前 (後ろ) の添字も作り直す所で、声が続く端 (作り直しがフレーズの境で分かれた所)
    /// - 有声の区間が範囲の外へ続く端 (範囲の始まりで切れた始まり、範囲の終わりで切れた終わり)
    ///
    /// `chain` は作り直しを含むくっついた音符の列。
    fn joints(
        &self,
        stretch: &Stretch,
        chain: &Chain,
        (begin, end): (usize, usize),
    ) -> (bool, bool) {
        let continues_before = begin > chain.begin && self.is_rebuilt(stretch, begin - 1);
        let continues_after = end < chain.end && self.is_rebuilt(stretch, end);
        let cut_before = begin == self.low && !self.real_start;
        let cut_after = end == self.high && self.cut_end;
        (
            !(continues_before || cut_before),
            !(continues_after || cut_after),
        )
    }
}

impl Block<'_> {
    /// 出力 `samples` (長さ `out_len × チャンネル数`) に、ブロックの全体を書く。
    fn render(&self, samples: &mut [f32]) {
        let segments = self.input.time_map.segments();
        let out_start = self.input.output.start.0;
        let out_end = out_start.saturating_add(to_i64(self.out_len as u64));
        let first = segments.partition_point(|segment| segment_output_end(segment) <= out_start);
        let mut stretch = Stretch::default();
        let mut log = CarryLog::default();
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
                    self.flush(&mut stretch, samples, &mut log);
                    self.render_gap_piece(segment, (index, offset, count), samples);
                }
                SegmentKind::Identity { .. } | SegmentKind::VowelStretch => {
                    // 前の部分と続かない (隙間がある) ときは、別の部分にする
                    if !stretch.positions.is_empty()
                        && stretch.first + stretch.positions.len() != index
                    {
                        self.flush(&mut stretch, samples, &mut log);
                    }
                    if stretch.positions.is_empty() {
                        stretch.first = index;
                    }
                    push_positions(&mut stretch, segment, offset, count);
                }
            }
        }
        self.flush(&mut stretch, samples, &mut log);
        self.apply_windows(&log.windows, samples);
        self.mute(samples);
        self.copy_unreached(samples, &log);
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
    fn flush(&self, stretch: &mut Stretch, samples: &mut [f32], log: &mut CarryLog) {
        let current = std::mem::take(stretch);
        if !current.positions.is_empty() {
            self.render_stretch(&current, samples, log);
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
    fn render_stretch(&self, stretch: &Stretch, samples: &mut [f32], log: &mut CarryLog) {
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
            self.render_run(run, stretch, samples, log);
        }
    }

    /// 有声の区間 `run` と重なる、部分の出力のサンプルのうち、作り直す所を置き換える。 端数は、くっついた音符の列
    /// (`chains`) ごとに、列の始まりの 0 から持ち越す。
    fn render_run(
        &self,
        run: (usize, usize),
        stretch: &Stretch,
        samples: &mut [f32],
        log: &mut CarryLog,
    ) {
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
        if shifts
            .iter()
            .zip(&stretch.unit[low..high])
            .all(|(&shift, &unit)| unit && shift == 0.0)
        {
            // 作り直す所がなければ、端数も生じない
            return;
        }
        let all_marks = self.input.pitch_marks.marks();
        let mark_low = all_marks.partition_point(|mark| frame_index(mark.0) < span_start);
        let mark_high = all_marks.partition_point(|mark| frame_index(mark.0) < span_end);
        let marks: Vec<usize> = all_marks[mark_low..mark_high]
            .iter()
            .map(|mark| frame_index(mark.0) - span_start)
            .collect();
        // PSOLA に渡す元の信号は、区間の終わりから最後のマークの間隔の分だけ外まで延ばす (音源の終わりより先は 0)。
        // 出力に書く範囲と、作り直した部分の端の 5 ms のつなぎは変わらない。
        let signal_end = span_end + run_tail_extension(&marks);
        let context = RunContext {
            low,
            high,
            // 部分の先頭で、区間が部分より前から続くときは、範囲の始まりで切れている (間の区分の隣は元の素材なので、
            // つなぎを入れる)
            real_start: low > 0 || stretch.first > 0 || positions[0] < (span_start + 1) as f64,
            cut_end: high == positions.len()
                && stretch.first + high == self.out_len
                && positions[high - 1] + 1.0 < span_end as f64,
            shifts,
            marks,
            signals: (0..self.channels)
                .map(|channel| {
                    (span_start..signal_end)
                        .map(|frame| {
                            if frame < self.source_frames {
                                self.interleaved[frame * self.channels + channel]
                            } else {
                                0.0
                            }
                        })
                        .collect()
                })
                .collect(),
            span_start,
        };
        for &(chain_start, chain_end) in &self.chains {
            let begin = positions
                .partition_point(|&position| position < chain_start as f64)
                .max(low);
            let chain_high = positions.partition_point(|&position| position < chain_end as f64);
            let end = chain_high.min(high);
            if begin < end {
                let chain = Chain {
                    begin,
                    end,
                    // 列の終わりより前に区間が終わる (途中で声が途切れる)
                    stopped: end == high && high < chain_high,
                    chain_end,
                };
                self.render_chain(&context, &chain, stretch, samples, log);
            }
        }
    }

    /// くっついた音符の列 `chain` の中の、有声の区間のサンプルを書く。 作り直す所と、元のサンプルを使う所を
    /// 順にたどり、端数を持ち越す。 終わりに端数が残れば、戻すつなぎを記録する。
    fn render_chain(
        &self,
        context: &RunContext,
        chain: &Chain,
        stretch: &Stretch,
        samples: &mut [f32],
        log: &mut CarryLog,
    ) {
        let positions = &stretch.positions;
        // 持ち越した端数 (元のサンプルを後ろへずらすサンプル数) と、端数が生じた位置
        let mut delay = 0_i64;
        let mut origin: Option<usize> = None;
        let mut index = chain.begin;
        while index < chain.end {
            let rebuilt = context.is_rebuilt(stretch, index);
            // 作り直す所と元のサンプルを使う所の切れ目と、フレーズの境で区切る (端数が前のフレーズから届くかと、
            // 置き換えるフレーズの終わりで端数を捨てるかを確かめるため)
            let mut end = index + 1;
            while end < chain.end
                && context.is_rebuilt(stretch, end) == rebuilt
                && !self.at_phrase_edge(positions, end)
            {
                end += 1;
            }
            if rebuilt {
                let delay_in = delay;
                let joints = context.joints(stretch, chain, (index, end));
                delay = self.rebuild(context, stretch, (index, end), (delay_in, joints), samples);
                match (delay_in, delay, origin) {
                    // 端数が 0 まで吸収された: 届いた範囲は、吸収した作り直しの終わりまで
                    (_, 0, Some(from)) if delay_in != 0 => {
                        log.reaches.push((from, stretch.first + end));
                        origin = None;
                    }
                    (_, 0, _) => origin = None,
                    (_, _, None) => origin = Some(stretch.first + end),
                    _ => {}
                }
            } else if delay != 0 {
                for position_index in index..end {
                    let position = positions[position_index] - delay as f64;
                    for channel in 0..self.channels {
                        samples[(stretch.first + position_index) * self.channels + channel] =
                            self.sample_at(position, channel);
                    }
                }
            }
            // 今の経路の結果に置き換えるフレーズの中で生じた端数は、そのフレーズの終わりで捨てる (置き換えた後の音と、
            // 後ろの音をつなぐため)。 後ろは時間マップの位置のまま、戻すつなぎも置かない
            if delay != 0 && self.ends_overwritten_phrase_with(stretch, end, origin) {
                delay = 0;
                origin = None;
            }
            index = end;
        }
        let (Some(origin), true) = (origin, delay != 0) else {
            return;
        };
        // 端数が残る。 戻すつなぎは、列の終わり (有声のまま達したとき) か、声が途切れた所から入れる
        let start = stretch.first + chain.end;
        let wanted = if chain.stopped {
            self.joint
        } else {
            self.tail_window(chain.chain_end)
        };
        let len = wanted.min(self.out_len.saturating_sub(start));
        if len > 0 {
            let anchor = positions.get(chain.end).copied().unwrap_or(stretch.next);
            log.windows.push(Window {
                start,
                len,
                anchor,
                delay,
            });
        }
        log.reaches.push((origin, start + len));
    }

    /// 部分の中の添字 `index` (1 以上) の手前が、フレーズの境 (最初の音符の始まりか最後の音符の終わり) か。
    /// 前のサンプルが境より前で、このサンプルが境以降のとき。
    fn at_phrase_edge(&self, positions: &[f64], index: usize) -> bool {
        self.phrase_spans.iter().any(|&(start, end)| {
            [start, end]
                .into_iter()
                .any(|edge| positions[index - 1] < edge as f64 && edge as f64 <= positions[index])
        })
    }

    /// 部分の中の添字 `end` の手前までで終わるフレーズのうち、今の経路の結果に置き換えるフレーズ (まとめた要素の中の、
    /// 時間の編集がないフレーズ) があって、持ち越している端数が生じた位置 `origin` (出力の添字) がそのフレーズの中にあるか。
    fn ends_overwritten_phrase_with(
        &self,
        stretch: &Stretch,
        end: usize,
        origin: Option<usize>,
    ) -> bool {
        let (Some(origin), Some(&last)) = (origin, stretch.positions.get(end.wrapping_sub(1)))
        else {
            return false;
        };
        let next = stretch.positions.get(end).copied().unwrap_or(stretch.next);
        self.phrase_spans.iter().any(|&(start, phrase_end)| {
            let phrase_end_position = phrase_end as f64;
            if !(last < phrase_end_position && phrase_end_position <= next)
                || !self.is_overwritten(start, phrase_end)
            {
                return false;
            }
            let first = stretch
                .positions
                .partition_point(|&position| position < start as f64);
            origin > stretch.first + first
        })
    }

    /// 部分の中の添字 `begin..end` を `psola_stretch` で作り直して置き換える。 持ち越した端数 `delay_in` から始め、
    /// 終わりの端数 (四捨五入したサンプル数) を返す。
    ///
    /// `joints` が真の端には、作り直した声の側から、端のすぐ外に実際に置く音を 1:1 で延ばしたものへのつなぎを入れる
    /// (長さは `ramp` と範囲の長さの半分の小さい方。 重みの形は `join_weights`)。 `psola_stretch` が置く位置は、周期ごとの
    /// 補正が最初の周期からかかるので、元のサンプルとサンプル単位でずれることがあり、つなぎなしでは端に継ぎ目ができる。
    /// - 始まり: 前の添字の元のサンプルを `delay_in` ずらして続けた音 (部分の先頭なら、先頭の位置から続けた音)
    /// - 終わり: 後ろの添字の元のサンプルを、終わりの端数 `delay_out` ずらして手前へ延ばした音
    fn rebuild(
        &self,
        context: &RunContext,
        stretch: &Stretch,
        (begin, end): (usize, usize),
        (delay_in, (join_start, join_end)): (i64, (bool, bool)),
        samples: &mut [f32],
    ) -> i64 {
        let positions = &stretch.positions;
        let source_positions: Vec<f64> = positions[begin..end]
            .iter()
            .map(|&position| position - context.span_start as f64)
            .collect();
        let ratios: Vec<f64> = context.shifts[begin - context.low..end - context.low]
            .iter()
            .map(|shift| (shift / 1200.0).exp2())
            .collect();
        let ramp = self.ramp.min((end - begin) / 2);
        let before = if begin == 0 {
            positions[0]
        } else {
            positions[begin - 1] + 1.0
        } - delay_in as f64;
        let next = positions.get(end).copied().unwrap_or(stretch.next);
        let mut delay_out = 0_i64;
        for (channel, signal) in context.signals.iter().enumerate() {
            let output = psola_stretch(&StretchInput {
                signal,
                marks: &context.marks,
                source_positions: &source_positions,
                ratios: &ratios,
                carry_in: delay_in as f64,
            });
            if channel == 0 {
                delay_out = round_delay(output.carry_out);
            }
            let len = output.samples.len();
            for (offset, &value) in output.samples.iter().enumerate() {
                let (from_start, from_end) =
                    join_weights(offset, len, ramp, (join_start, join_end));
                let slot = (stretch.first + begin + offset) * self.channels + channel;
                samples[slot] = if from_start >= 1.0 && from_end >= 1.0 {
                    value
                } else if from_start <= from_end {
                    let partner = self.sample_at(before + offset as f64, channel);
                    blend(partner, value, from_start)
                } else {
                    let partner =
                        self.sample_at(next - (len - offset) as f64 - delay_out as f64, channel);
                    blend(partner, value, from_end)
                };
            }
        }
        delay_out
    }

    /// 持ち越した端数を、時間マップの位置の音へ戻すつなぎを、出力に重ねる。 すべての部分を置いた後に行う。
    ///
    /// 時間マップの位置の音の重みは `0.5 − 0.5 cos(π (step + 1) / len)`。 声の続く所では 2 つの音の位相が違うので、両端の
    /// 傾きを 0 にして折れ目を作らない。 2 つの重みの和は常に 1 で、音量は上がらない。 分母を `len` にして、最後の
    /// サンプルで時間マップの位置に戻しきる (長さ 1 でも)。
    fn apply_windows(&self, windows: &[Window], samples: &mut [f32]) {
        for window in windows {
            for step in 0..window.len {
                let phase = std::f64::consts::PI * (step + 1) as f64 / window.len as f64;
                let weight = 0.5 - 0.5 * phase.cos();
                let position = window.anchor + step as f64 - window.delay as f64;
                let base = (window.start + step) * self.channels;
                for channel in 0..self.channels {
                    samples[base + channel] = blend(
                        self.sample_at(position, channel),
                        samples[base + channel],
                        weight,
                    );
                }
            }
        }
    }

    /// 音符の列の終わり `end` に有声のまま達したときの、戻すつなぎの長さ。 後ろの間がつなぎの長さより長ければ、音符の
    /// 直後の部分 (つなぎの長さ)。 つなぎ以下の間なら、つなぎの長さと、出力での間の長さから直前の子音と
    /// みなす部分を除いた長さの小さい方。 間が 0 フレームなら 0 (端数を捨てる)。
    /// 直前の子音とみなす部分 (間の半分まで) が時間マップのものと同じになるのは、時間マップの子音の上限
    /// (`consonant_max_ms`) が `joint_ms / 2` 以上のときだけ (`TimeRenderParams` は上限を持たない)。
    fn tail_window(&self, end: usize) -> usize {
        let (next_start, has_next) = self.next_start(end);
        let gap = next_start.saturating_sub(end);
        if gap == 0 {
            return 0;
        }
        if gap > self.joint {
            return self.joint;
        }
        let segments = self.input.time_map.segments();
        let output_gap = source_to_output(segments, next_start as u64)
            .saturating_sub(source_to_output(segments, end as u64));
        let consonant = if has_next {
            self.unvoiced_run_before(next_start, gap / 2)
        } else {
            0
        };
        self.joint
            .min(to_index(output_gap).saturating_sub(consonant))
    }

    /// 音符の終わり `end` の次の音符の始まりと、次の音符があるか。 範囲に含まれるフレーズの最後の音符の次は、
    /// 時間マップの音符の列から求める (見つからなければ、範囲の終わりを始まりとみなす)。 次の音符がなければ音源の終わり。
    fn next_start(&self, end: usize) -> (usize, bool) {
        let at = self.notes.partition_point(|&(start, _)| start < end);
        if let Some(&(start, _)) = self.notes.get(at) {
            return (start, true);
        }
        let unknown = (
            frame_index(self.input.range.end.0).min(self.source_frames),
            false,
        );
        let Some(last) = self
            .input
            .phrases
            .last()
            .and_then(|phrase| phrase.notes().last())
        else {
            return unknown;
        };
        let notes = self.input.time_map.notes();
        let Some(position) = notes.iter().position(|note| note.id == last.id) else {
            return unknown;
        };
        let Some(next) = notes.get(position + 1) else {
            return (self.source_frames, false);
        };
        // 次の音符の出だしは 1:1 の区分にあるので、出力の始まりから元音源の位置に戻せる
        let output_start = next.span.start.0;
        self.input
            .time_map
            .segments()
            .iter()
            .find(|segment| {
                segment.output.start.0 <= output_start && output_start < segment_output_end(segment)
            })
            .and_then(|segment| match segment.kind {
                SegmentKind::Identity { shift } => {
                    usize::try_from(output_start.saturating_sub(shift.0)).ok()
                }
                _ => None,
            })
            .map_or(unknown, |start| (start.min(self.source_frames), true))
    }

    /// `end` から前へ続く有声でない (`Unvoiced`) フレームの長さ (`cap` まで)。 時間マップの直前の子音とみなす部分と
    /// 同じになるのは、`cap` が時間マップの子音の上限 (`consonant_max_ms`) 以下のとき。 呼び出し側の `cap` は
    /// `gap / 2` (<= `joint_ms / 2`) なので、`consonant_max_ms >= joint_ms / 2` が前提。
    fn unvoiced_run_before(&self, end: usize, cap: usize) -> usize {
        let lower = end.saturating_sub(cap);
        let mut cursor = end;
        while cursor > lower {
            let index = (cursor - 1) / self.hop;
            if self.input.frames.class().get(index) != Some(&FrameClass::Unvoiced) {
                break;
            }
            cursor = lower.max(index * self.hop);
        }
        end - cursor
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
                    mute_coefficient(to_index(time.saturating_sub(start)), len, self.ramp);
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

    /// まとめた要素 (フレーズが 2 つ以上) の中の、時間の編集がないフレーズの音符のうち、端数が届かない所は、今の経路
    /// (`render_psola`。 今の候補の範囲) の結果を写す (音を作り直す編集がないフレーズは、元のサンプルをそのまま写す)。
    /// 端数が届く所は、前のフレーズから持ち越した声のまま
    /// (最初の有声でないフレームから戻すつなぎの終わりまで) とする。
    fn copy_unreached(&self, samples: &mut [f32], log: &CarryLog) {
        let out_start = self.input.output.start.0;
        for (index, phrase) in self.input.phrases.iter().enumerate() {
            let (Some(first), Some(last)) = (phrase.notes().first(), phrase.notes().last()) else {
                continue;
            };
            let start = frame_index(first.src.start.0).min(self.source_frames);
            let end = frame_index(last.src.end.0).min(self.source_frames);
            if start >= end || !self.is_overwritten(start, end) {
                continue;
            }
            // 時間の編集がないので、出力の位置は元音源の位置 − 範囲の始まりの出力の位置
            let phrase_from = to_i64(start as u64).saturating_sub(out_start);
            let phrase_to = to_i64(end as u64).saturating_sub(out_start);
            // フレーズの始まりより前から続く端数が、戻しきる位置まで
            let reach = log
                .reaches
                .iter()
                .map(|&(from, to)| (to_i64(from as u64), to_i64(to as u64)))
                .filter(|&(from, to)| from <= phrase_from && to > phrase_from)
                .map(|(_, to)| to)
                .max()
                .unwrap_or(phrase_from);
            let from = phrase_from.max(reach).max(0);
            let to = phrase_to.min(to_i64(self.out_len as u64));
            if from >= to {
                continue;
            }
            if !phrase.notes().iter().any(Note::has_render_edit) {
                // 音を作り直す編集がないので、端数が届かない所は元のサンプル (ずれ 0) をそのまま写す
                for output_index in to_index(from)..to_index(to) {
                    let position = to_index(to_i64(output_index as u64).saturating_add(out_start));
                    if let (Some(copied), Some(slot)) = (
                        self.interleaved
                            .get(position * self.channels..(position + 1) * self.channels),
                        samples.get_mut(
                            output_index * self.channels..(output_index + 1) * self.channels,
                        ),
                    ) {
                        slot.copy_from_slice(copied);
                    }
                }
                continue;
            }
            let target = self
                .input
                .targets
                .get(index)
                .copied()
                .unwrap_or(self.input.range);
            let rendered = render_psola(&PhraseRenderInput {
                source: self.input.source,
                phrase,
                range: target,
                target,
                frames: self.input.frames,
                pitch_marks: self.input.pitch_marks,
            });
            let rendered_start = frame_index(rendered.range.start.0);
            for output_index in to_index(from)..to_index(to) {
                let position = to_index(to_i64(output_index as u64).saturating_add(out_start));
                let Some(offset) = position.checked_sub(rendered_start) else {
                    continue;
                };
                if let (Some(copied), Some(slot)) = (
                    rendered
                        .samples
                        .get(offset * self.channels..(offset + 1) * self.channels),
                    samples
                        .get_mut(output_index * self.channels..(output_index + 1) * self.channels),
                ) {
                    slot.copy_from_slice(copied);
                }
            }
        }
    }

    /// 元音源の `start..end` のフレーズを、今の経路の結果に置き換える (端数が届かない所だけ) か。 まとめた要素
    /// (フレーズが 2 つ以上) の中で、区分がすべて 1:1 でずれ 0 のとき。
    fn is_overwritten(&self, start: usize, end: usize) -> bool {
        self.input.phrases.len() >= 2 && self.is_unchanged(start, end)
    }

    /// 元音源の `start..end` の区分が、すべて 1:1 でずれ 0 か。
    fn is_unchanged(&self, start: usize, end: usize) -> bool {
        is_unchanged_span(self.input.time_map.segments(), start as u64, end as u64)
    }
}

/// 元音源の `start..end` に重なる区分が、すべて 1:1 でずれ 0 か。 まとめた要素の中で、フレーズを今の経路の結果に
/// 置き換えるかの判定で、レンダラーとキャッシュキーが共有する。
pub(crate) fn is_unchanged_span(segments: &[TimeSegment], start: u64, end: u64) -> bool {
    let first = segments.partition_point(|segment| segment.source.end.0 <= start);
    segments[first..]
        .iter()
        .take_while(|segment| segment.source.start.0 < end)
        .all(|segment| matches!(segment.kind, SegmentKind::Identity { shift } if shift.0 == 0))
}

/// 作り直した部分の添字 `offset` (部分の長さは `len`) の、両端のつなぎでの作り直した声の重み (始まり, 終わり)。 `ramp` は
/// つなぎの長さ。 つなぎの外と、つなぎを入れない端は 1。
///
/// 端からの距離を `ramp` で割った値を x として、始まりは x (線形)、終わりは `0.5 − 0.5 cos(π x)` (二乗余弦)。 終わりは、
/// 母音を大きく縮めたり音高が動いていたりすると、作り直した声と相手の音が大きく違うので、両端の傾きを 0 にして折れ目を
/// 作らない。 相手の側の重みは 1 からの残りで、2 つの重みの和は常に 1。
fn join_weights(
    offset: usize,
    len: usize,
    ramp: usize,
    (join_start, join_end): (bool, bool),
) -> (f64, f64) {
    let linear = |distance: usize| {
        if ramp == 0 {
            0.0
        } else {
            (distance as f64 / ramp as f64).min(1.0)
        }
    };
    let from_start = if join_start { linear(offset) } else { 1.0 };
    let raised_cosine = |x: f64| {
        if x >= 1.0 {
            1.0
        } else {
            0.5 - 0.5 * (std::f64::consts::PI * x).cos()
        }
    };
    let from_end = if join_end {
        raised_cosine(linear(len - 1 - offset))
    } else {
        1.0
    };
    (from_start, from_end)
}

/// 端数 (サンプル数) を、後ろの元のサンプルをずらすサンプル数 (整数) にする。 有限でなければ 0。
fn round_delay(carry: f64) -> i64 {
    if carry.is_finite() {
        carry.round() as i64
    } else {
        0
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
    let position_at = |step: usize| {
        if unit {
            start.saturating_add(step as u64) as f64
        } else {
            start as f64 + step as f64 * source_len as f64 / out_len as f64
        }
    };
    for step in offset..offset + count {
        stretch.positions.push(position_at(step));
        stretch.unit.push(unit);
    }
    stretch.next = position_at(offset + count);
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
    use crate::test_fixture::{
        HOP, PITCH, RATE, Samples, VecSource, note, range_of, without_short_gaps,
    };
    use crate::{
        PsolaRenderer, TimePlanInput, TimePlannedKind, TimePlannedSegment, VoiceRenderer,
        plan_time_segments,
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
        /// 80 Hz の低い母音 (有声)。 半周期 (300 サンプル) がつなぎの長さ (240) より長い。
        Low(usize, usize),
    }

    /// 80 Hz の音高 (セント)。
    fn low_pitch() -> f64 {
        6_900.0 + 1_200.0 * (80.0_f64 / 440.0).log2()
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
        scene_with(total, parts, drift, phrases, &TimeMapParams::default())
    }

    /// `scene` と同じで、時間マップの数値の組を受ける。
    fn scene_with(
        total: usize,
        parts: &[Part],
        drift: f64,
        phrases: Vec<Arc<Phrase>>,
        map_params: &TimeMapParams,
    ) -> Scene {
        let mut samples = silence(total);
        let mut marks = Vec::new();
        let mut class = vec![FrameClass::Silence; total / HOP];
        let mut loudness = vec![-60.0_f32; total / HOP];
        for part in parts {
            let mut pitch = PITCH;
            let (start, end, kind, burst) = match *part {
                Part::Voiced(start, end) => (start, end, FrameClass::Voiced, None),
                Part::Unvoiced(start, end) => (start, end, FrameClass::Unvoiced, None),
                Part::Burst(start, end, from, to) => {
                    (start, end, FrameClass::Voiced, Some((from, to)))
                }
                Part::Low(start, end) => {
                    pitch = low_pitch();
                    (start, end, FrameClass::Voiced, None)
                }
            };
            if kind == FrameClass::Voiced {
                let gain = |index: usize| match burst {
                    Some((from, to)) if !(from..to).contains(&(start + index)) => 0.1,
                    _ => 1.0,
                };
                let vowel = formant_voice(RATE, end - start, |_| pitch, gain);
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
        let time_map = resolve_time_map(&TimeMapInput {
            phrases: &phrases,
            frames: Some(&frames),
            source_len: FrameCount(total as u64),
            sample_rate: RATE,
            params: map_params,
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
        // のりしろ (音符の前) と、作り直した範囲の先頭までの 12001 サンプルは元のまま (始まりのつなぎは、先頭
        // (12001) の重みが 0 なので、元のサンプルをそのまま返す)。 作り直した声は 12002 から。 12002 から 28799
        // まで (A の +200 セントと、B の中へ入るつなぎ 50 ms) は、どのサンプルも作り直した声
        assert!(same(11_040, 12_001, 0));
        assert!(
            (12_002..28_800).all(|time| !same(time, time + 1, 0)),
            "A の音高の変化量が入る所は作り直す"
        );
        // 28799 は、終わりのつなぎの重みが 0 なので、A から持ち越した端数だけずらした元のサンプル (ずれが 0 でない
        // ので、ずれ 0 の元のサンプルとは違う)。 端と後ろの B も、その端数だけ元のサンプルをずらしたもの
        assert!(!same(28_799, 28_800, 0), "端数だけずれた元のサンプル");
        let delay = find_delay(&out, &scene.samples, 28_800, &vec![0.0; 9_600], 0, 200, 0.0)
            .expect("B は元のサンプルを持ち越した端数だけずらしたもの");
        assert!(
            1 <= delay.abs() && delay.abs() <= 109,
            "半周期以内: {delay}"
        );
        // B の終わり (38400) から有声が続くので、直後の部分 (240 サンプル) で時間マップの位置へ戻す。 その後ろは元のまま
        let window = find_delay(
            &out,
            &scene.samples,
            38_400,
            &return_weights(240),
            0,
            200,
            1e-6,
        );
        assert_eq!(
            window,
            Some(delay),
            "戻すつなぎは、持ち越した端数のままの声から"
        );
        assert!(same(38_639, 39_840, 0), "戻した後は時間マップの位置");
        // 動いて伸びる C の、直前の子音 (1200) と出だし (2400) は、4800 ずらした元のサンプル
        assert!(same(51_600, 55_200, 4_800));
        // その直前の、元のサンプルを 4800 の間の後ろへ写す所まで
        assert!(!same(55_200, 56_000, 4_800), "伸ばす部分は作り直す");
    }

    /// V2 の音符。 中心音高の解析値は F0 より 100 セント低く、フレームのドリフトは 60 セント。 中心音高を +200 セント
    /// (F0 より) 上げ、揺れの倍率 0.5・ふらつきの倍率 0 にし、24000 から 30000 に +100 セントを描く。
    /// 目標は、描いた区間の外で 5700 + (5900 − 5600) + 60 × (0 − 1) + (5700 − 5600 − 60) × (0.5 − 1) = 5920 セント、
    /// 描いた区間の中で 5900 + 100 = 6000 セント。
    /// 値の長さ 28200 は、接して続く音符がちょうど最短の長さになり、ずれない長さ。
    fn edited_first_note() -> Note {
        let mut note = timed_note(1, 12_000, 36_000, Some((12_000, 28_200)));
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
                // 間の素材は無音なので、縮めた間も無音 (期待値は 0)。 両隣 (音符の直後の部分と、次の音符の直前) も無音で、
                // 間の両端が隣と連続する
                let (from, to) = (from as usize, to as usize);
                assert!(
                    out.samples[from - 1..=to]
                        .iter()
                        .all(|sample| *sample == 0.0),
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

    /// 元音源の位置 `position` のサンプル。 音源の外は 0。
    fn source_at(samples: &[f32], position: i64) -> f32 {
        usize::try_from(position)
            .ok()
            .and_then(|index| samples.get(index))
            .copied()
            .unwrap_or(0.0)
    }

    /// 出力の時刻 `time` のサンプル。
    fn output_at(out: &TimeRenderedSegment, time: i64) -> f32 {
        out.samples[usize::try_from(time - out.output.start.0).expect("出力の中")]
    }

    /// 戻すつなぎの重み: 長さ `len` の `step` 番目 (0 から) が `0.5 − 0.5 cos(π (step + 1) / len)`。 両端で傾きが 0 で、
    /// 最後のサンプルが 1 になる二乗余弦の値。
    fn return_weights(len: usize) -> Vec<f64> {
        (0..len)
            .map(|step| 0.5 - 0.5 * (std::f64::consts::PI * (step + 1) as f64 / len as f64).cos())
            .collect()
    }

    #[test]
    fn the_return_weights_are_a_raised_cosine_that_ends_at_one() {
        let weights = return_weights(4);
        let expected = [0.146_447, 0.5, 0.853_553, 1.0];
        assert_eq!(weights.len(), expected.len());
        for (weight, expected) in weights.iter().zip(expected) {
            assert!((weight - expected).abs() < 1e-6, "{weights:?}");
        }
        assert_eq!(weights[3], 1.0);
        assert_eq!(return_weights(1), vec![1.0]);
    }

    /// 出力の時刻 `from` から `weights.len()` サンプルが、`(1 − w) × 元[t − shift − delay] + w × 元[t − shift]` (誤差
    /// `tolerance` 以内) になる遅れ `delay` (サンプル数。 持ち越した端数を四捨五入したもの) を、0, 1, −1, 2, −2, …
    /// `limit` の順に探して、最初に合うものを返す。 `shift` は時間マップのずれ (出力 − 元音源)。
    /// 重みがすべて 0 なら、元のサンプルを `shift + delay` ずらしたものかを確かめる。
    fn find_delay(
        out: &TimeRenderedSegment,
        source: &[f32],
        from: i64,
        weights: &[f64],
        shift: i64,
        limit: i64,
        tolerance: f64,
    ) -> Option<i64> {
        std::iter::once(0)
            .chain((1..=limit).flat_map(|delay| [delay, -delay]))
            .find(|&delay| {
                weights.iter().enumerate().all(|(offset, &weight)| {
                    let time = from + offset as i64;
                    let actual = f64::from(output_at(out, time));
                    let shifted = f64::from(source_at(source, time - shift - delay));
                    let original = f64::from(source_at(source, time - shift));
                    (actual - (shifted + (original - shifted) * weight)).abs() <= tolerance
                })
            })
    }

    /// 出力の時刻 `from..to` が、元のサンプルを `shift` ずらしたものとビット単位で同じか。
    fn is_shifted_source(
        out: &TimeRenderedSegment,
        source: &[f32],
        from: i64,
        to: i64,
        shift: i64,
    ) -> bool {
        (from..to)
            .all(|time| output_at(out, time).to_bits() == source_at(source, time - shift).to_bits())
    }

    /// 1 つ目の音符 (12000 から 36000) を、長さ 24000 から 18000 に縮める。 端数 33 が残る。
    fn shrunk_note() -> Note {
        timed_note(1, 12_000, 36_000, Some((12_000, 18_000)))
    }

    #[test]
    fn the_carry_shifts_the_following_note_by_less_than_half_a_period() {
        // 1 つ目の音符を縮め、くっついた 2 つ目 (編集なし) へ有声が続く
        let notes = vec![shrunk_note(), timed_note(2, 36_000, 45_000, None)];
        let scene = scene(
            96_000,
            &[Part::Voiced(9_600, 52_800)],
            0.0,
            phrase_of(notes),
        );
        let second = scene.time_map.note(NoteId(2)).expect("2 つ目の音符");
        assert_eq!(second.span.start, TrackFrame(30_000));
        let out = scene.render();
        // 2 つ目の出だし (元音源 [36000, 38400) は、出力の [30000, 32400)。 ずれ −6000) は、元のサンプルを、1 つ目の
        // 作り直しの端数 (半周期 109.1 サンプル以内) だけ後ろへずらしたもの
        let delay = find_delay(
            &out,
            &scene.samples,
            30_000,
            &[0.0; 2_400],
            -6_000,
            200,
            0.0,
        )
        .expect("元のサンプルをずらしたもの");
        assert!(1 <= delay.abs() && delay.abs() <= 109, "{delay}");
    }

    #[test]
    fn the_end_of_a_rebuilt_part_joins_the_carried_voice() {
        // 1 つ目の音符を縮め、くっついた 2 つ目 (編集なし) へ有声が続く。 1 つ目の作り直した声は出力の 30000 で終わり、
        // 2 つ目は元のサンプルを端数だけずらして続ける
        let notes = vec![shrunk_note(), timed_note(2, 36_000, 45_000, None)];
        let scene = scene(
            96_000,
            &[Part::Voiced(9_600, 52_800)],
            0.0,
            phrase_of(notes),
        );
        let out = scene.render();
        let delay = find_delay(
            &out,
            &scene.samples,
            30_000,
            &[0.0; 2_400],
            -6_000,
            200,
            0.0,
        )
        .expect("元のサンプルをずらしたもの");
        // 作り直した声の最後のサンプル (出力の 29999) は、つなぎの重み 0。 2 つ目へ続く、ずらした元のサンプルそのもの
        assert_eq!(
            output_at(&out, 29_999).to_bits(),
            source_at(&scene.samples, 29_999 + 6_000 - delay).to_bits()
        );
        // 5 ms 手前 (つなぎの外) は、作り直した声のまま
        assert_ne!(
            output_at(&out, 29_700).to_bits(),
            source_at(&scene.samples, 29_700 + 6_000 - delay).to_bits()
        );
    }

    #[test]
    fn the_end_of_a_rebuilt_voice_joins_with_a_smooth_ramp() {
        // 長さ 1000 の作り直した部分の、両端の 240 サンプルのつなぎ
        let weights = |offset| join_weights(offset, 1_000, 240, (true, true));
        // 始まりの側は線形
        for (distance, expected) in [(0, 0.0), (60, 0.25), (120, 0.5), (180, 0.75), (240, 1.0)] {
            assert_eq!(weights(distance), (expected, 1.0), "始まりから {distance}");
        }
        // 終わりの側は二乗余弦 `0.5 − 0.5 cos(π x)` (x は端からの距離 / 240)
        for (distance, expected) in [
            (0, 0.0),
            (60, 0.146_446_6),
            (120, 0.5),
            (180, 0.853_553_4),
            (240, 1.0),
        ] {
            let (from_start, from_end) = weights(999 - distance);
            assert_eq!(from_start, 1.0, "終わりから {distance}");
            assert!(
                (from_end - expected).abs() < 1e-6,
                "終わりから {distance}: {from_end} (期待 {expected})"
            );
        }
        // 両端の値はちょうど 0 と 1 (1 は作り直した声、0 は相手の音をビット単位で写す)
        assert_eq!(weights(999), (1.0, 0.0));
        assert_eq!(weights(999 - 240), (1.0, 1.0));
        // つなぎを入れない端は 1
        assert_eq!(join_weights(0, 1_000, 240, (false, false)), (1.0, 1.0));
        assert_eq!(join_weights(999, 1_000, 240, (false, false)), (1.0, 1.0));
        // つなぎの長さが 0 なら、つなぎを入れる端は 0
        assert_eq!(join_weights(0, 1, 0, (true, true)), (0.0, 0.0));
    }

    #[test]
    fn the_start_of_a_stretch_inside_a_voiced_run_continues_the_source() {
        // 1 つ目の音符 (12000 から 36000) の出だし (2400 サンプル) は元のサンプルで、その後ろ (出力の 14400 から) を 8000 サンプル伸ばす。
        // 出力の 14400 は、作り直した声の始まりのつなぎの重み 0: 元のサンプルそのもの
        let scene = scene(
            96_000,
            &[Part::Voiced(9_600, 52_800)],
            0.0,
            phrase_of(vec![timed_note(1, 12_000, 36_000, Some((12_000, 32_000)))]),
        );
        let out = scene.render();
        assert!(is_shifted_source(&out, &scene.samples, 12_000, 14_401, 0));
    }

    #[test]
    fn the_carry_returns_to_the_time_map_after_the_voice_stops() {
        // 2 つ目の音符 (縮んだ 1 つ目にくっつく) の途中で声が途切れる。 元音源 [42000, 43200) は有声でない。
        // 出力では、[37636, 38836) (ずれ −4364)
        let notes = vec![shrunk_note(), timed_note(2, 36_000, 52_800, None)];
        let parts = [
            Part::Voiced(9_600, 42_000),
            Part::Unvoiced(42_000, 43_200),
            Part::Voiced(43_200, 52_800),
        ];
        let scene = scene(96_000, &parts, 0.0, phrase_of(notes));
        let unvoiced = scene
            .time_map
            .segments()
            .iter()
            .find(|segment| segment.source == range_of(42_000, 43_200))
            .expect("有声でない部分の区分");
        assert_eq!(unvoiced.output, span_of(37_636, 1_200));
        let out = scene.render();
        // 最初の有声でないフレーム (出力の 37636) から、240 サンプルで時間マップの位置へ戻す。 戻す前の声は、
        // 元のサンプルを端数 (83 サンプル) だけずらして続けたもの
        let delay = find_delay(
            &out,
            &scene.samples,
            37_636,
            &return_weights(240),
            -4_364,
            200,
            1e-6,
        )
        .expect("戻すつなぎ");
        assert!(1 <= delay.abs() && delay.abs() <= 109, "{delay}");
        // 戻した後 (有声でない部分の残り) は、時間マップの位置 (ビット単位)
        assert!(is_shifted_source(
            &out,
            &scene.samples,
            37_876,
            38_836,
            -4_364
        ));
        // 戻すつなぎの最後のサンプルも、時間マップの位置そのもの
        assert!(is_shifted_source(
            &out,
            &scene.samples,
            37_875,
            37_876,
            -4_364
        ));
    }

    /// 1 つ目の音符を縮め (端数を残し)、2 つ目 (元音源 [36000, 45000)) を同じ量 (6000) 前へずらす。 2 つ目の
    /// 音符の中のサンプルはすべて元のサンプルを写したもの。 3 つ目 (元音源の 45000 + `gap` から) は動かさない。
    fn shifted_then_gap(gap: u64) -> Scene {
        let notes = vec![
            shrunk_note(),
            timed_note(2, 36_000, 45_000, Some((30_000, 9_000))),
            timed_note(3, 45_000 + gap, 52_800, None),
        ];
        // 3 つ目が動かず、上限以下の間も延びるように、短い間なしの時間マップにする
        scene_with(
            96_000,
            &[Part::Voiced(9_600, 52_800)],
            0.0,
            phrase_of(notes),
            &without_short_gaps(),
        )
    }

    #[test]
    fn the_carry_returns_within_the_part_after_the_note() {
        // 有声のまま 2 つ目の音符の終わり (出力の 39000) に達し、後ろの間は 241 と 2400 サンプル (つなぎの長さ 240 より長い)。
        // 音符の直後の部分 [39000, 39240) で戻しきり、音符の中は戻すために変わらない
        for gap in [241_u64, 2_400] {
            let scene = shifted_then_gap(gap);
            let out = scene.render();
            // 2 つ目の音符の中は、出だしから終わりまで同じ端数でずらした元のサンプル
            let delay = find_delay(
                &out,
                &scene.samples,
                30_000,
                &[0.0; 9_000],
                -6_000,
                200,
                0.0,
            )
            .expect("音符の中は持ち越した端数のまま");
            assert!(1 <= delay.abs() && delay.abs() <= 109, "{gap}: {delay}");
            // 直後の部分で、時間マップの位置へ戻す
            let window = find_delay(
                &out,
                &scene.samples,
                39_000,
                &return_weights(240),
                -6_000,
                200,
                1e-6,
            );
            assert_eq!(window, Some(delay), "{gap}");
            // 戻しきった最後のサンプルは時間マップの位置そのもの。 3 つ目の音符は時間マップのとおり
            assert!(
                is_shifted_source(&out, &scene.samples, 39_239, 39_240, -6_000),
                "{gap}"
            );
            let third = 45_000 + gap as i64;
            assert!(
                is_shifted_source(&out, &scene.samples, third, third + 2_400, 0),
                "{gap}"
            );
        }
    }

    /// 1 つ目の音符を縮め (端数を残し)、`gap` サンプル後ろの 2 つ目 (元音源 [36000 + gap, 48000)) へ続く。
    /// `moves` なら、2 つ目を同じ量 (6000) 前へずらして間を変えない。 そうでなければ 2 つ目は動かず、間が延びる。
    fn joint_gap_scene(gap: u64, parts: &[Part], moves: bool) -> Scene {
        let start = 36_000 + gap;
        let manual = moves.then(|| (start as i64 - 6_000, 48_000 - start));
        let notes = vec![shrunk_note(), timed_note(2, start, 48_000, manual)];
        if moves {
            scene(96_000, parts, 0.0, phrase_of(notes))
        } else {
            // 2 つ目が動かない場合に間が延びるように、短い間なしの時間マップにする
            scene_with(96_000, parts, 0.0, phrase_of(notes), &without_short_gaps())
        }
    }

    #[test]
    fn the_carry_returns_within_a_joint_or_shorter_gap() {
        let silent = [Part::Voiced(9_600, 36_000), Part::Voiced(36_240, 52_800)];
        let voiced = [Part::Voiced(9_600, 52_800)];
        let noisy = [
            Part::Voiced(9_600, 36_000),
            Part::Unvoiced(36_000, 36_240),
            Part::Voiced(36_240, 52_800),
        ];
        // (名前, 間, 音源の部分, 2 つ目が動くか, 戻すつなぎの長さ)。 戻すつなぎは、つなぎの長さ 240 と、出力での間の長さから
        // 直前の子音とみなす部分 (間が有声でないフレームなら間の半分の 120) を除いた長さの小さい方
        let cases: [(&str, u64, &[Part], bool, usize); 5] = [
            (
                "240 サンプル・有声・間が変わらない",
                240,
                &voiced,
                true,
                240,
            ),
            (
                "239 サンプル・無音・間が変わらない",
                239,
                &silent,
                true,
                239,
            ),
            ("240 サンプル・無音・間が延びる", 240, &silent, false, 240),
            (
                "240 サンプル・有声でない・間が変わらない",
                240,
                &noisy,
                true,
                120,
            ),
            ("1 サンプル・有声・間が変わらない", 1, &voiced, true, 1),
        ];
        for (name, gap, parts, moves, len) in cases {
            let scene = joint_gap_scene(gap, parts, moves);
            let out = scene.render();
            // 1 つ目の音符の終わりは出力の 30000。 そこから `len` サンプルで、元のサンプルをずらして続けた声から、時間マップの
            // 位置 (間の素材は無音か、元のサンプルのまま) へ戻す。 1 サンプルのつなぎは重みが 1 で端数が見えない
            // (2 つ目の音符は間を挟むので端数を受けない) ので、音符の終わりの手前が時間マップの位置でない (作り直した声)
            // ことで、端数を持ち越していることを確かめる
            if len == 1 {
                assert!(
                    (29_900..30_000).any(|time| !is_shifted_source(
                        &out,
                        &scene.samples,
                        time,
                        time + 1,
                        -6_000
                    )),
                    "{name}"
                );
            } else {
                let delay = find_delay(
                    &out,
                    &scene.samples,
                    30_000,
                    &return_weights(len),
                    -6_000,
                    200,
                    1e-6,
                )
                .unwrap_or_else(|| panic!("{name}: 戻すつなぎ"));
                assert!(1 <= delay.abs() && delay.abs() <= 109, "{name}: {delay}");
            }
            let last = 30_000 + len as i64 - 1;
            assert!(
                is_shifted_source(&out, &scene.samples, last, last + 1, -6_000),
                "{name}"
            );
            // つなぎの後ろの、間の残り (直前の子音) は時間マップの位置
            let end = 30_000 + gap as i64;
            if moves {
                assert!(
                    is_shifted_source(&out, &scene.samples, last + 1, end, -6_000),
                    "{name}"
                );
                // 2 つ目の音符 (出だし 2400) は時間マップの位置
                assert!(
                    is_shifted_source(&out, &scene.samples, end, end + 2_400, -6_000),
                    "{name}"
                );
            } else {
                // 間が延びた分 (6000) だけ後ろ。 2 つ目の音符の始まりは動かない
                assert!(
                    is_shifted_source(&out, &scene.samples, 36_240, 38_640, 0),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn low_voice_returns_the_carry_within_the_joint() {
        // 80 Hz の声の半周期は 300 サンプルで、つなぎの長さ 240 より長い。 ずれは半周期以内の 1 つの値で、
        // 戻すつなぎの形は変わらない。 1 つ目の音符 (元音源 [12000, 36000)) を長さ 17000 に縮めると端数 −134 が残る。
        // 2 つ目の音符 (元音源 [36000, 45000)) は、出力の [29000, 38000) へ同じ量 (7000) だけ前へずれる
        let notes = vec![
            timed_note(1, 12_000, 36_000, Some((12_000, 17_000))),
            timed_note(2, 36_000, 45_000, Some((29_000, 9_000))),
        ];
        let scene = scene(96_000, &[Part::Low(9_600, 52_800)], 0.0, phrase_of(notes));
        let out = scene.render();
        assert!(out.samples.iter().all(|sample| sample.is_finite()));
        let delay = find_delay(
            &out,
            &scene.samples,
            29_000,
            &[0.0; 9_000],
            -7_000,
            300,
            0.0,
        )
        .expect("音符の中は持ち越した端数のまま");
        assert!(110 <= delay.abs() && delay.abs() <= 300, "{delay}");
        // 音符の直後の部分 (240 サンプル) で戻す
        let window = find_delay(
            &out,
            &scene.samples,
            38_000,
            &return_weights(240),
            -7_000,
            300,
            1e-6,
        );
        assert_eq!(window, Some(delay));
        assert!(is_shifted_source(
            &out,
            &scene.samples,
            38_239,
            38_240,
            -7_000
        ));
    }

    /// 1 つ目の音符を縮め、くっついた 2 つ目 (元音源 [36000, 52800)) を同じ量 (6000) だけ前へずらす。 2 つ目の
    /// 音符の中のサンプルはすべて元のサンプルを写したもの。 音源の長さは 52800 + 100 で、2 つ目の後ろの間は 100 サンプル
    /// (終わりの間は延びて曲の終わりに届き、出力で 6100 サンプルになる)。
    fn song_end_scene() -> Scene {
        let notes = vec![
            shrunk_note(),
            timed_note(2, 36_000, 52_800, Some((30_000, 16_800))),
        ];
        scene(
            52_900,
            &[Part::Voiced(9_600, 52_800)],
            0.0,
            phrase_of(notes),
        )
    }

    /// 1 つ目の音符を縮め、くっついた 2 つ目 (元音源 [36000, 52800)。 動かさず、縮んだ分を吸収する) が曲の終わりまで
    /// 続く。 音源の長さは 52800 (終わりの間が 0 サンプル)。
    fn song_end_without_gap_scene() -> Scene {
        let notes = vec![shrunk_note(), timed_note(2, 36_000, 52_800, None)];
        scene(
            52_800,
            &[Part::Voiced(9_600, 52_800)],
            0.0,
            phrase_of(notes),
        )
    }

    #[test]
    fn a_zero_margin_edge_connects_directly() {
        // 出力を、2 つ目の音符の終わり (出力の 46800) で切る。 戻す所 (音符の直後の部分) がなく、有声のまま端に達する。
        // 作った声を時間マップの位置へ戻さず、終わりまで端数のまま続けて、隣へ直接つなぐ。 2 つ目の音符の出力 [30000, 46800)
        // の最後のサンプルまで、元のサンプルを端数だけずらしたもの
        let scene = song_end_scene();
        let mut cut = scene.block().clone();
        cut.output.len = FrameCount(35_760);
        let out = scene.render_block(&scene.mono(), &cut, &scene.marks);
        assert_eq!(out.samples.len(), 35_760);
        let delay = find_delay(
            &out,
            &scene.samples,
            30_000,
            &vec![0.0; 16_800],
            -6_000,
            200,
            0.0,
        )
        .expect("終わりまで端数のまま");
        assert!(1 <= delay.abs() && delay.abs() <= 109, "{delay}");
    }

    #[test]
    fn the_end_of_the_song_drops_the_carry() {
        // 終わりの間が 0 サンプルのときは、長さを保ち、有限の値を返す (端数は戻す所がなく捨てる)
        let scene = song_end_without_gap_scene();
        assert_eq!(scene.block().output, span_of(11_040, 41_760));
        let out = scene.render();
        assert_eq!(out.samples.len(), 41_760);
        assert!(out.samples.iter().all(|sample| sample.is_finite()));
        // 100 サンプルの間 (ホップより短い) は、延びて出力の 6100 サンプルになり、残りが 240 以上なので、つなぎの長さ 240 で戻す
        let scene = song_end_scene();
        let out = scene.render();
        assert_eq!(out.samples.len() as u64, scene.block().output.len.0);
        assert!(out.samples.iter().all(|sample| sample.is_finite()));
        let delay = find_delay(
            &out,
            &scene.samples,
            30_000,
            &vec![0.0; 16_800],
            -6_000,
            200,
            0.0,
        )
        .expect("音符の中は端数のまま");
        assert!(1 <= delay.abs() && delay.abs() <= 109, "{delay}");
        let window = find_delay(
            &out,
            &scene.samples,
            46_800,
            &return_weights(240),
            -6_000,
            200,
            1e-6,
        );
        assert_eq!(window, Some(delay));
        // 出力を、音符の終わりの 100 サンプル後で切ると、残りの長さ 100 で戻しきる
        let mut cut = scene.block().clone();
        cut.output.len = FrameCount(35_760 + 100);
        let out = scene.render_block(&scene.mono(), &cut, &scene.marks);
        assert_eq!(out.samples.len(), 35_860);
        assert!(out.samples.iter().all(|sample| sample.is_finite()));
        let window = find_delay(
            &out,
            &scene.samples,
            46_800,
            &return_weights(100),
            -6_000,
            200,
            1e-6,
        );
        assert_eq!(window, Some(delay));
    }

    #[test]
    fn merged_elements_keep_unreached_notes_bitwise() {
        // フレーズ A (元音源 [12000, 36000)) を [14508, 36000) へ縮め (長さ 21492。 終わりの端数が 18 になる長さ)、
        // くっついたフレーズ B (元音源
        // [36000, 52800)。 前の音符は +100 セント) は時間の編集がなく、ずれ 0 で A と 1 つの要素にまとまる。
        // 有声は 44000 で途切れ、1200 サンプルの無声を挟んで 45200 から続く。 A から持ち越した端数は 44000 から
        // つなぎの長さ (240) で戻し、その後ろの B の音符は、B だけを今の経路で作った音とビット単位で同じ
        let mut a = timed_note(1, 12_000, 36_000, Some((14_508, 21_492)));
        a.center.manual = None;
        let mut b1 = timed_note(2, 36_000, 46_800, None);
        b1.center.manual = Some(Cents(PITCH + 100.0));
        let b2 = timed_note(3, 46_800, 52_800, None);
        let phrases = vec![
            Arc::new(Phrase::new(vec![a]).expect("フレーズ A")),
            Arc::new(Phrase::new(vec![b1, b2]).expect("フレーズ B")),
        ];
        let scene = scene(
            96_000,
            &[
                Part::Voiced(9_600, 44_000),
                Part::Unvoiced(44_000, 45_200),
                Part::Voiced(45_200, 52_800),
            ],
            0.0,
            phrases,
        );
        assert_eq!(scene.block_phrases().len(), 2, "{:?}", scene.plan);
        let block = scene.block();
        let out = scene.render();
        assert_eq!(out.samples.len() as u64, block.output.len.0);
        let origin = block.output.start.0;
        let phrase_b = scene.block_phrases()[1].clone();
        let target = scene.block_targets()[1];
        let source = scene.mono();
        let alone = PsolaRenderer.render(&PhraseRenderInput {
            source: &source,
            phrase: &phrase_b,
            range: target,
            target,
            frames: &scene.frames,
            pitch_marks: &scene.marks,
        });
        let alone_start = alone.range.start.0 as i64;
        let same = |time: i64| {
            let made = out.samples[(time - origin) as usize];
            let expected = alone.samples[(time - alone_start) as usize];
            made.to_bits() == expected.to_bits()
        };
        // 戻しきった後 (44000 + 240) から B の終わりまでは、B だけの結果と同じ
        let unreached: Vec<i64> = (44_240..52_800).filter(|&time| !same(time)).collect();
        assert!(
            unreached.is_empty(),
            "{} 個違う。 最初は {:?}",
            unreached.len(),
            unreached.first()
        );
        // A から持ち越した端数が届く所 (B の始まりから 44000 まで) は、B だけの結果とは違う (端数が 0 に丸まらない)
        assert!((36_000..44_000).any(|time| !same(time)));
    }

    #[test]
    fn merged_elements_keep_unreached_notes_without_edits_as_source_samples() {
        // 上のテストと同じ配置で、フレーズ B (元音源 [36000, 52800)) に音を作り直す編集も時間の編集もない。
        // A から持ち越した端数が戻しきった後 (44000 + 240) から B の終わりまでは、元のサンプルとビット単位で同じ
        let mut a = timed_note(1, 12_000, 36_000, Some((14_508, 21_492)));
        a.center.manual = None;
        let b1 = timed_note(2, 36_000, 46_800, None);
        let b2 = timed_note(3, 46_800, 52_800, None);
        let phrases = vec![
            Arc::new(Phrase::new(vec![a]).expect("フレーズ A")),
            Arc::new(Phrase::new(vec![b1, b2]).expect("フレーズ B")),
        ];
        let scene = scene(
            96_000,
            &[
                Part::Voiced(9_600, 44_000),
                Part::Unvoiced(44_000, 45_200),
                Part::Voiced(45_200, 52_800),
            ],
            0.0,
            phrases,
        );
        assert_eq!(scene.block_phrases().len(), 2, "{:?}", scene.plan);
        let out = scene.render();
        let origin = scene.block().output.start.0;
        let differing: Vec<i64> = (44_240..52_800)
            .filter(|&time| {
                out.samples[(time - origin) as usize].to_bits()
                    != scene.samples[time as usize].to_bits()
            })
            .collect();
        assert!(
            differing.is_empty(),
            "{} 個違う。 最初は {:?}",
            differing.len(),
            differing.first()
        );
    }

    #[test]
    fn joint_frames_rounds_to_the_nearest_sample() {
        // 時間マップの `lengths` と同じ四捨五入 (5 ms)
        assert_eq!(joint_frames(48_000, 5), 240);
        assert_eq!(joint_frames(44_100, 5), 221);
        assert_eq!(joint_frames(22_050, 5), 110);
        assert_eq!(joint_frames(48_000, 0), 0);
    }

    /// 出力の時刻 `from..to` の隣り合うサンプルの差の絶対値の最大 (段差)。
    fn max_step(out: &TimeRenderedSegment, from: i64, to: i64) -> f32 {
        (from..to)
            .map(|time| (output_at(out, time + 1) - output_at(out, time)).abs())
            .fold(0.0, f32::max)
    }

    /// フレーズ A (元音源 [12000, 36000) を [14508, 36000) へ縮める。 終わりの端数が 18) と、くっついたフレーズ B
    /// (`b_notes`。 元音源 [36000, ...)) を、まとめた要素にする。 声は 9600 から `voiced_end` まで続く。
    fn merged_scene(b_notes: Vec<Note>, voiced_end: usize) -> Scene {
        let a = timed_note(1, 12_000, 36_000, Some((14_508, 21_492)));
        let phrases = vec![
            Arc::new(Phrase::new(vec![a]).expect("フレーズ A")),
            Arc::new(Phrase::new(b_notes).expect("フレーズ B")),
        ];
        scene(96_000, &[Part::Voiced(9_600, voiced_end)], 0.0, phrases)
    }

    fn with_shift(mut note: Note, cents: f64) -> Note {
        note.center.manual = Some(Cents(PITCH + cents));
        note
    }

    /// B だけを今の経路で作った音 (出力の時刻 `time` のサンプル)。
    fn alone_at(scene: &Scene, time: i64) -> f32 {
        let phrase = scene.block_phrases()[1].clone();
        let target = scene.block_targets()[1];
        let alone = PsolaRenderer.render(&PhraseRenderInput {
            source: &scene.mono(),
            phrase: &phrase,
            range: target,
            target,
            frames: &scene.frames,
            pitch_marks: &scene.marks,
        });
        alone.samples[(time - alone.range.start.0 as i64) as usize]
    }

    #[test]
    fn a_carry_absorbed_in_the_next_phrase_keeps_its_reach() {
        // A の端数 (18) が B の頭へ届き、B の最初の音符の音高を変えた作り直し (長い) が 0 まで吸収する。 届いた範囲は
        // 吸収した作り直しの終わりまで。 B の頭は今の経路の結果でなく (端数が届いている)、A とのつなぎ目に段差がない
        // (段差は、B の中の普通の所の 1.5 倍以内)
        for cents in [10.0, 30.0, 50.0, 200.0, -50.0] {
            let b1 = with_shift(timed_note(2, 36_000, 50_400, None), cents);
            let b2 = timed_note(3, 50_400, 52_800, None);
            let scene = merged_scene(vec![b1, b2], 52_800);
            assert_eq!(scene.block_phrases().len(), 2, "{cents}");
            let out = scene.render();
            let typical = max_step(&out, 38_000, 40_000);
            let edge = max_step(&out, 35_990, 36_010);
            assert!(edge <= typical * 1.5, "{cents} セント: {edge} {typical}");
            let differs =
                (36_000..36_400).any(|time| output_at(&out, time) != alone_at(&scene, time));
            assert!(
                differs,
                "{cents} セント: 端数が届いた B の頭は今の経路と違う"
            );
        }
    }

    #[test]
    fn a_carry_born_in_an_overwritten_phrase_is_dropped_at_its_end() {
        // B (時間の編集がない) の中の作り直しで生じた端数は、B の終わりで捨てる。 B の音符は今の経路の結果に置き換わるので、
        // B の終わりの後ろ (音符の直後の部分) へ端数が流れると、終わりで音が飛ぶ。 段差は、後ろの普通の所の 1.5 倍以内
        for cents in [30.0, 100.0, -60.0] {
            let b1 = with_shift(timed_note(2, 36_000, 43_200, None), 10.0);
            let b2 = timed_note(3, 43_200, 49_200, None);
            let b3 = with_shift(timed_note(4, 49_200, 52_800, None), cents);
            let scene = merged_scene(vec![b1, b2, b3], 55_200);
            assert_eq!(scene.block_phrases().len(), 2, "{cents}");
            let out = scene.render();
            let typical = max_step(&out, 53_200, 53_700);
            let edge = max_step(&out, 52_795, 52_805);
            assert!(edge <= typical * 1.5, "{cents} セント: {edge} {typical}");
        }
    }

    #[test]
    fn the_carry_returns_in_a_silent_gap_that_starts_right_after_the_note() {
        // 2 つ目の音符 (元音源 [36000, 45120)。 出力の [30000, 39120)) の終わりから、3 つ目の音符 (元音源の 47520 から) まで
        // 2400 サンプルの無音が続く (最も静かな所が音符の直後から始まる)。 戻すつなぎは音符の直後の部分 [39120, 39360) で、
        // その後ろの間は無音 (3 つ目の音符は動かないので、間は延びて 47520 まで)
        let notes = vec![
            shrunk_note(),
            timed_note(2, 36_000, 45_120, Some((30_000, 9_120))),
            timed_note(3, 47_520, 52_800, None),
        ];
        let parts = [Part::Voiced(9_600, 45_120), Part::Voiced(47_520, 52_800)];
        // 間 2400 (50 ms)。 3 つ目が動かないように、短い間なしの時間マップにする
        let scene = scene_with(96_000, &parts, 0.0, phrase_of(notes), &without_short_gaps());
        let out = scene.render();
        let delay = find_delay(
            &out,
            &scene.samples,
            30_000,
            &[0.0; 9_120],
            -6_000,
            200,
            0.0,
        )
        .expect("音符の中は持ち越した端数のまま");
        assert!(1 <= delay.abs() && delay.abs() <= 109, "{delay}");
        let window = find_delay(
            &out,
            &scene.samples,
            39_120,
            &return_weights(240),
            -6_000,
            200,
            1e-6,
        );
        assert_eq!(window, Some(delay));
        // 戻しきった後は、無音の間 (出力の 39240 から 41400 の前まで。 3 つ目の音符の始まりの手前) が 0 のまま
        assert!((39_360..47_520).all(|time| output_at(&out, time) == 0.0));
    }

    #[test]
    fn a_pitch_only_note_after_the_voice_stops_does_not_receive_the_carry() {
        // 縮める 1 つ目の音符の声は 34800 で途切れ、有声でない部分が 2 つ目の音符 (元音源 [36000, 48000)。 音高だけ
        // 変える) の中の 36720 まで続く。 戻した後の 1 つ目のブロックは時間マップの位置のまま、2 つ目のブロックは端数を
        // 受けないので、2 つ目の頭の有声でない部分は時間マップの位置のまま
        let a = shrunk_note();
        let b = with_shift(timed_note(2, 36_000, 48_000, None), 100.0);
        let phrases = vec![
            Arc::new(Phrase::new(vec![a]).expect("フレーズ A")),
            Arc::new(Phrase::new(vec![b]).expect("フレーズ B")),
        ];
        let parts = [
            Part::Voiced(9_600, 34_800),
            Part::Unvoiced(34_800, 36_720),
            Part::Voiced(36_720, 52_800),
        ];
        let scene = scene(96_000, &parts, 0.0, phrases);
        let blocks: Vec<&TimePlannedSegment> = scene
            .plan
            .iter()
            .filter(|element| matches!(element.kind, TimePlannedKind::TimeRender { .. }))
            .collect();
        assert_eq!(blocks.len(), 2, "{:?}", scene.plan);
        for block in &blocks {
            let TimePlannedKind::TimeRender { phrases, .. } = &block.kind else {
                unreachable!();
            };
            assert_eq!(phrases.len(), 1);
        }
        let source = scene.mono();
        let first = scene.render_block(&source, blocks[0], &scene.marks);
        // 声が途切れた 34800 (出力の 28800) から 240 サンプルで戻した後、ブロックの終わり (出力の 30000) まで時間マップの位置
        assert!(
            (29_040..30_000).all(|time| output_at(&first, time).to_bits()
                == source_at(&scene.samples, time + 6_000).to_bits())
        );
        let second = scene.render_block(&source, blocks[1], &scene.marks);
        // 2 つ目の頭 (元音源 [36000, 36720)。 出力の [30000, 30720)) は有声でなく、端数を受けない
        assert!(
            (30_000..30_720).all(|time| output_at(&second, time).to_bits()
                == source_at(&scene.samples, time + 6_000).to_bits())
        );
    }
}
