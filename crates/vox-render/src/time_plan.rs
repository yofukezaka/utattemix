//! 時間を変える計画: 時間マップとフレーズから、出力時刻の [0, N) を覆う要素の列を作る。

use std::sync::Arc;

use vox_model::{
    AnalysisFrames, FrameClass, FrameCount, Note, OutputSpan, Phrase, SegmentKind, SourceFrame,
    SourceRange, TimeMap, TimeSegment, TrackFrame,
};

use crate::plan::{PlannedSegment, candidate_range, candidate_ranges, plan_segments};

/// 時間を変えるレンダリングの数値。 出力に効く値はここの 1 か所に置き、関数は引数で受ける
/// (f114 で候補を比べるため)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeRenderParams {
    /// つなぎの長さ (ミリ秒)。
    pub joint_ms: u32,
    /// 間を延ばすときに繰り返す長さの下限 (ミリ秒)。
    pub repeat_min_ms: u32,
    /// 間を延ばすときに繰り返す長さの上限 (ミリ秒)。
    pub repeat_max_ms: u32,
}

impl Default for TimeRenderParams {
    fn default() -> Self {
        Self {
            joint_ms: 5,
            repeat_min_ms: 20,
            repeat_max_ms: 50,
        }
    }
}

/// `plan_time_segments` の入力。
pub struct TimePlanInput<'a> {
    /// トラックの全フレーズ。 元音源時刻の順で、隣り合うフレーズは重ならない。
    pub phrases: &'a [Arc<Phrase>],
    /// `resolve_time_map` で求めた時間マップ。
    pub time_map: &'a TimeMap,
    /// 解析のフレームの値。
    pub frames: Option<&'a AnalysisFrames>,
    /// 音源の長さ (N)。
    pub source_frames: FrameCount,
    /// 音源のサンプルレート (Hz)。
    pub sample_rate: u32,
    /// 時間を変えるレンダリングの数値。 計画は `joint_ms` だけを読む (音符の直後の部分とつなぎ以下の間の長さ)。
    /// `repeat_min_ms` と `repeat_max_ms` は、間を作るレンダリングが使う。 `joint_ms` が時間マップの
    /// `TimeMapParams::joint_ms` より大きいときも、要素の終わりは間の伸び縮みする所の始まりで止める。
    pub params: &'a TimeRenderParams,
}

/// 計画の 1 要素の種類。
#[derive(Debug, Clone, PartialEq)]
pub enum TimePlannedKind {
    /// 音源をそのまま (ずれつきで) 参照する。 元音源の始まりは `TimePlannedSegment::source.start`。
    Source,
    /// 今の `psola-1` の経路。 目標のカーブは `target`、書き出す範囲は `TimePlannedSegment::source`。
    Render {
        phrase: Arc<Phrase>,
        target: SourceRange,
    },
    /// 時間を変えるレンダリング。 `targets` はフレーズごとの今の候補の範囲。
    TimeRender {
        phrases: Vec<Arc<Phrase>>,
        targets: Vec<SourceRange>,
    },
    /// フレーズの間の、時間マップの「縮める」「延ばす」の区分 1 つ。 `region` はその区分の元音源時刻の範囲で、
    /// 要素の `source` と同じ。 `material` は延ばす区分だけが持つ、素材を広げてよい範囲 (`region` を含む)。
    Gap {
        region: SourceRange,
        material: Option<SourceRange>,
    },
}

/// 計画の 1 要素。
#[derive(Debug, Clone, PartialEq)]
pub struct TimePlannedSegment {
    /// 開始位置補正を足す前の出力時刻での位置。
    pub output: OutputSpan,
    /// 対応する元音源時刻の範囲。
    pub source: SourceRange,
    /// 要素の種類。 どの種類でも、出力の長さは `output.len`。 `Source` と `Render` は `source` と同じ長さ、
    /// `TimeRender` と `Gap` は時間マップの区分で変わる長さになる。
    pub kind: TimePlannedKind,
}

/// 出力時刻の [0, N) を隙間も重なりもなく覆う要素の列を、出力時刻の順に作る。
///
/// 時間の編集がないとき (`TimeMap::has_time_edit` が偽のとき、または解析のフレームの値がないとき) は、
/// `plan_segments` と同じ範囲・同じ中身の列を返す。 `Source` と `Render` は、出力の位置が元音源時刻の範囲と同じで、
/// `Render` の目標の範囲 `target` は書き出す範囲 `source` と同じ。
///
/// 時間の編集があるときは、フレーズごとに時間マップの区分を見て、次の要素にする。
/// - 範囲の区分が 1:1 でずれ 0 だけのフレーズ: 今の経路。 音を作り直す編集があれば `Render`、なければ `Source`
/// - 範囲の区分が 1:1 で同じずれだけのフレーズ (丸ごとずれる): 編集がなければ、ずれつきの `Source`。 あれば `Render`
///   (出力 = 書き出す範囲 + ずれ、`target` = 今の候補の範囲)
/// - それ以外 (伸縮や、フレーズの中の間の伸縮を含む): `TimeRender`。 範囲は、最後の音符の直後の部分を必ず含む。
///   後ろがつなぎ以下の間なら、間の全体を含む。 端数が境を越えうるくっついたフレーズは 1 つにまとめる
/// - 間の縮める・延ばす区分 (`TimeRender` に含めたつなぎ以下の間を除く): `Gap`
/// - 残りの 1:1 の部分: ずれつきの `Source`
///
/// `Render` の範囲は、今の候補の範囲の内側に収める。 間の縮める・延ばす区分と、隣の `TimeRender` に含めた部分の
/// 手前で止めるので、のりしろは 0 になりうる。 `TimeRender` の始まりも同じに止めるが、終わりは今の候補の範囲を
/// 越えて、音符の直後の部分か、後ろがつなぎ以下の間ならその間の全体まで広がりうる。
///
/// 要素の出力の位置は、元音源時刻の範囲の両端を時間マップで写した位置で決める。 要素は元音源時刻の順に作るので、
/// 出力時刻の [0, N) を隙間も重なりもなく覆う。
///
/// 前提と、前提が破られたときの扱いは `plan_segments` と同じ。 panic しない。
pub fn plan_time_segments(input: &TimePlanInput<'_>) -> Vec<TimePlannedSegment> {
    match input.frames {
        Some(frames) if input.time_map.has_time_edit() => Planner::new(input, frames).plan(),
        _ => plan_without_time_edits(input),
    }
}

/// 時間の編集がないときの計画。 `plan_segments` の結果をそのまま写す。
fn plan_without_time_edits(input: &TimePlanInput<'_>) -> Vec<TimePlannedSegment> {
    plan_segments(input.phrases, input.source_frames, input.sample_rate)
        .into_iter()
        .map(|segment| match segment {
            PlannedSegment::Source(range) => TimePlannedSegment {
                output: identity_span(range),
                source: range,
                kind: TimePlannedKind::Source,
            },
            PlannedSegment::Render { phrase, range } => TimePlannedSegment {
                output: identity_span(range),
                source: range,
                kind: TimePlannedKind::Render {
                    phrase,
                    target: range,
                },
            },
        })
        .collect()
}

/// つなぎの長さ (サンプル数)。 時間マップの `lengths` と同じ換算 (四捨五入) で、計画と時間を変えるレンダリングが
/// 音符の直後の部分と戻すつなぎの長さをそろえるのに使う。
pub(crate) fn joint_frames(sample_rate: u32, joint_ms: u32) -> u64 {
    (u64::from(joint_ms) * u64::from(sample_rate) + 500) / 1000
}

/// 元音源時刻の範囲と同じ位置・長さの出力の範囲。
fn identity_span(range: SourceRange) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(i64::try_from(range.start.0).unwrap_or(i64::MAX)),
        len: FrameCount(range.end.0.saturating_sub(range.start.0)),
    }
}

fn source_range(start: u64, end: u64) -> SourceRange {
    SourceRange {
        start: SourceFrame(start),
        end: SourceFrame(end),
    }
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// フレーズの範囲に対する時間マップの変化の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhraseChange {
    /// 範囲の区分が 1:1 でずれ 0 だけ。
    Unchanged,
    /// 範囲の区分が 1:1 で、ずれが 0 以外の同じ値だけ (丸ごとずれる)。
    Shifted,
    /// 伸縮を含むか、中でずれが変わる。
    Timed,
}

/// 音源の中にあるフレーズ 1 つの範囲 (最初の音符の始まりから最後の音符の終わりまで) と、その変化の種類。
struct PhraseSpan {
    /// `TimePlanInput::phrases` の中の番号。
    index: usize,
    start: u64,
    end: u64,
    change: PhraseChange,
    /// 音を作り直す編集値を持つ音符を含むか。
    render_edit: bool,
}

/// 元音源時刻の範囲に置く、フレーズのレンダリングの要素。
struct Block {
    start: u64,
    end: u64,
    /// 含むフレーズの `TimePlanInput::phrases` の中の番号。 2 つ以上なら `TimeRender`。
    phrases: Vec<usize>,
    /// 1 つのフレーズで、時間の編集がないか丸ごとのずれなら `Render`、それ以外は `TimeRender`。
    time_render: bool,
}

struct Planner<'a> {
    phrases: &'a [Arc<Phrase>],
    segments: &'a [TimeSegment],
    frames: &'a AnalysisFrames,
    sample_rate: u32,
    total: u64,
    /// つなぎの長さ (サンプル数)。 音符の直後の部分と、つなぎ以下の間の上限。
    joint: u64,
    /// フレーズごとの目標の範囲 (今の候補の範囲)。
    targets: Vec<SourceRange>,
    /// 全フレーズの音符の元音源の範囲 (音源の長さで切ったもの。 フレーズの順)。
    notes: Vec<(u64, u64)>,
}

impl<'a> Planner<'a> {
    fn new(input: &TimePlanInput<'a>, frames: &'a AnalysisFrames) -> Self {
        let total = input.source_frames.0;
        let joint = joint_frames(input.sample_rate, input.params.joint_ms);
        let notes = input
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .map(|note| (note.src.start.0.min(total), note.src.end.0.min(total)))
            .collect();
        Planner {
            phrases: input.phrases,
            segments: input.time_map.segments(),
            frames,
            sample_rate: input.sample_rate,
            total,
            joint,
            targets: candidate_ranges(input.phrases, input.source_frames, input.sample_rate),
            notes,
        }
    }

    fn plan(&self) -> Vec<TimePlannedSegment> {
        let spans = self.phrase_spans();
        let mut plan = Vec::new();
        // ここまでを計画に入れた。 間は、時間マップの区分から作る
        let mut cursor = 0;
        for block in self.blocks(&spans) {
            self.fill(cursor, block.start, &mut plan);
            plan.push(self.block_segment(&block));
            cursor = block.end;
        }
        self.fill(cursor, self.total, &mut plan);
        plan
    }

    /// 元音源時刻の `start` から `end` まで重なる区分。
    fn overlapping(&self, start: u64, end: u64) -> impl Iterator<Item = &'a TimeSegment> {
        let first = self.segments.partition_point(|s| s.source.end.0 <= start);
        self.segments[first..]
            .iter()
            .take_while(move |segment| segment.source.start.0 < end)
    }

    /// 元音源時刻 `position` が写る出力時刻 (`source_to_output`)。
    fn map(&self, position: u64) -> i64 {
        source_to_output(self.segments, position)
    }

    /// 元音源時刻の範囲 `[start, end)` が写る出力時刻の範囲。
    fn output_span(&self, start: u64, end: u64) -> OutputSpan {
        let output_start = self.map(start);
        let output_end = self.map(end);
        OutputSpan {
            start: TrackFrame(output_start),
            len: FrameCount(u64::try_from(output_end.saturating_sub(output_start)).unwrap_or(0)),
        }
    }

    fn phrase_spans(&self) -> Vec<PhraseSpan> {
        self.phrases
            .iter()
            .enumerate()
            .filter_map(|(index, phrase)| {
                let start = phrase.notes().first()?.src.start.0.min(self.total);
                let end = phrase.notes().last()?.src.end.0.min(self.total);
                (start < end).then(|| PhraseSpan {
                    index,
                    start,
                    end,
                    change: self.change_of(start, end),
                    render_edit: phrase.notes().iter().any(Note::has_render_edit),
                })
            })
            .collect()
    }

    fn change_of(&self, start: u64, end: u64) -> PhraseChange {
        let mut shift = None;
        for segment in self.overlapping(start, end) {
            let SegmentKind::Identity { shift: current } = segment.kind else {
                return PhraseChange::Timed;
            };
            match shift {
                None => shift = Some(current.0),
                Some(first) if first != current.0 => return PhraseChange::Timed,
                Some(_) => {}
            }
        }
        match shift {
            Some(shift) if shift != 0 => PhraseChange::Shifted,
            _ => PhraseChange::Unchanged,
        }
    }

    /// 端数が `boundary` (くっついたフレーズの境) を越えうるか。 境より前に母音を伸縮した所があり、その終わりから
    /// 境まで、有声でないフレームも、音符どうしの間もないとき。 伸縮した所は、境に最も近いものだけを見ればよい
    /// (遠い所から境までは、近い所から境までを含む)。
    fn carry_crosses(&self, boundary: u64) -> bool {
        let before = self
            .segments
            .partition_point(|s| s.source.end.0 <= boundary);
        let Some(stretch) = self.segments[..before]
            .iter()
            .rev()
            .find(|segment| matches!(segment.kind, SegmentKind::VowelStretch))
        else {
            return false;
        };
        let from = stretch.source.end.0;
        if from >= boundary {
            return true;
        }
        let hop = u64::from(self.frames.hop()).max(1);
        let classes = self.frames.class();
        let all_voiced = (from / hop..=(boundary - 1) / hop).all(|frame| {
            usize::try_from(frame)
                .ok()
                .and_then(|frame| classes.get(frame))
                == Some(&FrameClass::Voiced)
        });
        // 間 (`from` と `boundary` の間に重なる音符どうしの間) がない
        let touching = self
            .notes
            .windows(2)
            .all(|pair| !(pair[0].1 < pair[1].0 && pair[1].0 > from && pair[0].1 < boundary));
        all_voiced && touching
    }

    /// 端数が境を越えうる、くっついたフレーズを 1 つにまとめた範囲 (`spans` の番号の範囲) の列。
    fn groups(&self, spans: &[PhraseSpan]) -> Vec<std::ops::Range<usize>> {
        let mut groups = Vec::new();
        let mut begin = 0;
        for next in 1..spans.len() {
            let touching = spans[next - 1].end == spans[next].start;
            if !(touching && self.carry_crosses(spans[next].start)) {
                groups.push(begin..next);
                begin = next;
            }
        }
        if begin < spans.len() {
            groups.push(begin..spans.len());
        }
        groups
    }

    /// `position` 以前に終わる、間の縮める・延ばす区分の終わりのうち最も後ろ。 なければ 0。
    fn gap_resize_end_before(&self, position: u64) -> u64 {
        let before = self
            .segments
            .partition_point(|s| s.source.end.0 <= position);
        self.segments[..before]
            .iter()
            .rev()
            .find(|segment| is_gap_resize(segment))
            .map_or(0, |segment| segment.source.end.0)
    }

    /// `position` 以後に始まる、間の縮める・延ばす区分の始まりのうち最も前。 なければ音源の終わり。
    fn gap_resize_start_after(&self, position: u64) -> u64 {
        let before = self
            .segments
            .partition_point(|s| s.source.start.0 < position);
        self.segments[before..]
            .iter()
            .find(|segment| is_gap_resize(segment))
            .map_or(self.total, |segment| segment.source.start.0)
    }

    /// `phrases[index]` の次のフレーズの最初の音符の始まり。 次がなければ音源の終わり。
    fn next_start(&self, index: usize, end: u64) -> u64 {
        self.phrases
            .get(index + 1)
            .and_then(|next| next.notes().first())
            .map_or(self.total, |note| note.src.start.0.min(self.total))
            .max(end)
    }

    /// フレーズのレンダリングの要素の範囲と中身。 のりしろは、今の候補の範囲の内側で、間の縮める・延ばす区分と、
    /// 前の要素の終わりの手前で止める。
    fn blocks(&self, spans: &[PhraseSpan]) -> Vec<Block> {
        let mut blocks = Vec::new();
        // 前の要素の終わり
        let mut previous_end = 0;
        for group in self.groups(spans) {
            let first = &spans[group.start];
            let last = &spans[group.end - 1];
            let time_render = group.len() > 1 || first.change == PhraseChange::Timed;
            if !time_render && !first.render_edit {
                continue;
            }
            let (nominal_start, _) = candidate_range(
                self.phrases,
                first.index,
                FrameCount(self.total),
                self.sample_rate,
                0,
            );
            let (_, nominal_end) = candidate_range(
                self.phrases,
                last.index,
                FrameCount(self.total),
                self.sample_rate,
                0,
            );
            let start = nominal_start
                .max(self.gap_resize_end_before(first.start))
                .max(previous_end);
            let next_start = self.next_start(last.index, last.end);
            let stopped_end = nominal_end
                .min(self.gap_resize_start_after(last.end))
                .max(last.end);
            let end = if !time_render {
                stopped_end
            } else if next_start - last.end <= self.joint {
                // 後ろの間がなければ音符の終わり。 つなぎ以下の間なら、間の全体
                next_start
            } else {
                // 音符の直後の部分は必ず含める。 ただし、時間マップのつなぎより長いときも、間の伸び縮みする所の
                // 始まりより後ろへは進めない (間の区分の途中で切れないように)
                let after_note = last.end.saturating_add(self.joint);
                stopped_end.max(after_note.min(self.gap_resize_start_after(last.end)))
            }
            .min(self.total);
            if start >= end {
                continue;
            }
            previous_end = end;
            blocks.push(Block {
                start,
                end,
                phrases: group.map(|position| spans[position].index).collect(),
                time_render,
            });
        }
        blocks
    }

    fn block_segment(&self, block: &Block) -> TimePlannedSegment {
        let targets: Vec<SourceRange> = block
            .phrases
            .iter()
            .map(|&index| self.targets[index])
            .collect();
        let kind = if block.time_render {
            TimePlannedKind::TimeRender {
                phrases: block
                    .phrases
                    .iter()
                    .map(|&index| Arc::clone(&self.phrases[index]))
                    .collect(),
                targets,
            }
        } else {
            TimePlannedKind::Render {
                phrase: Arc::clone(&self.phrases[block.phrases[0]]),
                target: targets[0],
            }
        };
        TimePlannedSegment {
            output: self.output_span(block.start, block.end),
            source: source_range(block.start, block.end),
            kind,
        }
    }

    /// フレーズのレンダリングの要素の間 `[from, to)` を、時間マップの区分で埋める。 1:1 の区分は `Source`、
    /// 縮める・延ばす区分は `Gap`。
    fn fill(&self, from: u64, to: u64, plan: &mut Vec<TimePlannedSegment>) {
        for segment in self.overlapping(from, to) {
            let start = segment.source.start.0.max(from);
            let end = segment.source.end.0.min(to);
            let output = self.output_span(start, end);
            if start >= end || output.len.0 == 0 {
                continue;
            }
            let kind = match segment.kind {
                SegmentKind::Identity { .. } => TimePlannedKind::Source,
                SegmentKind::GapExtend { material } => TimePlannedKind::Gap {
                    region: source_range(start, end),
                    material: Some(material),
                },
                // 時間マップは母音の伸縮の区分を間の外にしか作らないので、`VowelStretch` はここへ来ない。 壊れた入力で
                // 来たときは、出力の長さを保つ代わりの扱いとして、素材のない間にする
                SegmentKind::GapShrink | SegmentKind::VowelStretch => TimePlannedKind::Gap {
                    region: source_range(start, end),
                    material: None,
                },
            };
            plan.push(TimePlannedSegment {
                output,
                source: source_range(start, end),
                kind,
            });
        }
    }
}

/// 元音源時刻 `position` が写る出力時刻。 区分の境では、後ろの区分の始まり (前の区分の終わりと同じ)。
/// 1:1 の区分の中は 1:1 で、それ以外の区分の中は比で写す (計画は区分の境でしか呼ばない)。
/// 最後の区分より後ろは、最後の区分の終わり。 区分がなければ `position` のまま。
pub(crate) fn source_to_output(segments: &[TimeSegment], position: u64) -> i64 {
    let index = segments.partition_point(|s| s.source.end.0 <= position);
    let Some(segment) = segments.get(index) else {
        return segments.last().map_or(to_i64(position), |last| {
            last.output
                .start
                .0
                .saturating_add(to_i64(last.output.len.0))
        });
    };
    if position <= segment.source.start.0 {
        return segment.output.start.0;
    }
    let offset = position - segment.source.start.0;
    let moved = match segment.kind {
        SegmentKind::Identity { .. } => offset,
        _ => {
            let source_len = segment.source.end.0.saturating_sub(segment.source.start.0);
            let scaled = u128::from(offset) * u128::from(segment.output.len.0)
                / u128::from(source_len.max(1));
            u64::try_from(scaled).unwrap_or(u64::MAX)
        }
    };
    segment.output.start.0.saturating_add(to_i64(moved))
}

fn is_gap_resize(segment: &TimeSegment) -> bool {
    matches!(
        segment.kind,
        SegmentKind::GapShrink | SegmentKind::GapExtend { .. }
    )
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use vox_model::{
        Cents, FrameClass, Note, NoteId, SegmentKind, TimeMapInput, TimeMapParams, resolve_time_map,
    };

    use super::*;
    use crate::test_fixture::{
        RATE, note, painted_frames, range_of, voiced_frames, without_short_gaps,
    };

    /// トラックの長さ (サンプル数)。 240 サンプルのフレーム 2000 個分。
    const TRACK_LEN: u64 = 480_000;

    /// 音を作り直す編集のある・ない・ある、の順の 3 フレーズ。 `manual` を `with_manual` で全音符に付ける。
    fn track(with_manual: impl Fn(u64, u64) -> Option<OutputSpan>) -> Vec<Arc<Phrase>> {
        let build = |id, start, end, edited: bool| {
            let mut note = note(start, end);
            note.id = NoteId(id);
            if edited {
                note.center.manual = Some(Cents(6100.0));
            }
            note.timing.manual = with_manual(start, end);
            Arc::new(Phrase::new(vec![note]).unwrap())
        };
        vec![
            build(1, 100_000, 110_000, true),
            build(2, 200_000, 210_000, false),
            build(3, 300_000, 310_000, true),
        ]
    }

    /// (名前, フレーズ, 解析のフレームの値)
    type Case<'a> = (&'a str, Vec<Arc<Phrase>>, Option<&'a AnalysisFrames>);

    fn span_of(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    fn resolved(
        phrases: &[Arc<Phrase>],
        frames: Option<&AnalysisFrames>,
        source_len: u64,
    ) -> TimeMap {
        resolved_with(phrases, frames, source_len, &TimeMapParams::default())
    }

    /// `resolved` と同じで、時間マップの数値の組を受ける。
    fn resolved_with(
        phrases: &[Arc<Phrase>],
        frames: Option<&AnalysisFrames>,
        source_len: u64,
        map_params: &TimeMapParams,
    ) -> TimeMap {
        resolve_time_map(&TimeMapInput {
            phrases,
            frames,
            source_len: FrameCount(source_len),
            sample_rate: RATE,
            params: map_params,
        })
    }

    fn plan_with_map(
        phrases: &[Arc<Phrase>],
        time_map: &TimeMap,
        frames: Option<&AnalysisFrames>,
        source_len: u64,
    ) -> Vec<TimePlannedSegment> {
        let params = TimeRenderParams::default();
        plan_time_segments(&TimePlanInput {
            phrases,
            time_map,
            frames,
            source_frames: FrameCount(source_len),
            sample_rate: RATE,
            params: &params,
        })
    }

    fn time_plan(
        phrases: &[Arc<Phrase>],
        frames: Option<&AnalysisFrames>,
        source_len: u64,
    ) -> Vec<TimePlannedSegment> {
        let time_map = resolved(phrases, frames, source_len);
        assert!(!time_map.has_time_edit(), "時間の編集がない入力");
        plan_with_map(phrases, &time_map, frames, source_len)
    }

    /// 時間の編集がある入力の計画と、その時間マップ。 計画が出力時刻の [0, TRACK_LEN) を覆うことは確かめてある。
    fn edited_plan(
        phrases: &[Arc<Phrase>],
        frames: &AnalysisFrames,
    ) -> (Vec<TimePlannedSegment>, TimeMap) {
        edited_plan_with(phrases, frames, &TimeMapParams::default())
    }

    /// `edited_plan` と同じで、時間マップの数値の組を受ける。
    fn edited_plan_with(
        phrases: &[Arc<Phrase>],
        frames: &AnalysisFrames,
        map_params: &TimeMapParams,
    ) -> (Vec<TimePlannedSegment>, TimeMap) {
        let time_map = resolved_with(phrases, Some(frames), TRACK_LEN, map_params);
        assert!(time_map.has_time_edit(), "時間の編集がある入力");
        let plan = plan_with_map(phrases, &time_map, Some(frames), TRACK_LEN);
        assert_tiles_output(&plan, TRACK_LEN);
        (plan, time_map)
    }

    /// 列が出力時刻の順に [0, total) を隙間も重なりもなく覆う。 音源の長さも `total` とする。
    /// 要素の元音源の範囲 `source` は、空でなく音源の中にあり、`Source` と `Render` では出力の長さと同じ長さで、
    /// `Gap` では `region` と同じである。 元音源時刻は要素の間で飛んだり重なったりしてよい (ずれのある列) ので、
    /// 要素の間の元音源時刻の順や隙間は確かめない。
    fn assert_tiles_output(plan: &[TimePlannedSegment], total: u64) {
        let mut cursor = 0i64;
        for segment in plan {
            assert_eq!(segment.output.start.0, cursor, "{plan:?}");
            assert!(segment.output.len.0 > 0, "{plan:?}");
            assert!(segment.source.start.0 < segment.source.end.0, "{plan:?}");
            assert!(segment.source.end.0 <= total, "{plan:?}");
            match &segment.kind {
                TimePlannedKind::Source | TimePlannedKind::Render { .. } => assert_eq!(
                    segment.source.end.0 - segment.source.start.0,
                    segment.output.len.0,
                    "{plan:?}"
                ),
                TimePlannedKind::Gap { region, material } => {
                    assert_eq!(segment.source, *region, "{plan:?}");
                    if let Some(material) = material {
                        assert!(
                            material.start.0 <= region.start.0 && region.end.0 <= material.end.0,
                            "{plan:?}"
                        );
                        assert!(material.end.0 <= total, "{plan:?}");
                    }
                }
                TimePlannedKind::TimeRender { .. } => {}
            }
            cursor += i64::try_from(segment.output.len.0).unwrap();
        }
        assert_eq!(cursor, i64::try_from(total).unwrap(), "{plan:?}");
    }

    fn kind_name(kind: &TimePlannedKind) -> &'static str {
        match kind {
            TimePlannedKind::Source => "source",
            TimePlannedKind::Render { .. } => "render",
            TimePlannedKind::TimeRender { .. } => "time_render",
            TimePlannedKind::Gap { .. } => "gap",
        }
    }

    /// (種類, 元音源の始まり, 元音源の終わり, 出力の始まり, 出力の長さ)
    type Row = (&'static str, u64, u64, i64, u64);

    fn rows(plan: &[TimePlannedSegment]) -> Vec<Row> {
        plan.iter()
            .map(|segment| {
                (
                    kind_name(&segment.kind),
                    segment.source.start.0,
                    segment.source.end.0,
                    segment.output.start.0,
                    segment.output.len.0,
                )
            })
            .collect()
    }

    /// 無音 (-60 dB) の中に、`voiced` のフレームの範囲だけ有声 (-10 dB) の、2000 フレームの解析のフレームの値。
    fn voice_frames(voiced: impl IntoIterator<Item = Range<usize>>) -> AnalysisFrames {
        let paints: Vec<(Range<usize>, FrameClass, f32)> = voiced
            .into_iter()
            .map(|frames| (frames, FrameClass::Voiced, -10.0))
            .collect();
        painted_frames(2_000, (FrameClass::Silence, -60.0), &paints)
    }

    /// 開始位置・長さの値 `manual` と、音高の編集 `edited` を持つ音符。
    fn timed_note(id: u64, start: u64, end: u64, manual: Option<(i64, u64)>, edited: bool) -> Note {
        let mut note = note(start, end);
        note.id = NoteId(id);
        if edited {
            note.center.manual = Some(Cents(6100.0));
        }
        note.timing.manual = manual.map(|(start, len)| span_of(start, len));
        note
    }

    fn phrase_of(notes: Vec<Note>) -> Arc<Phrase> {
        Arc::new(Phrase::new(notes).unwrap())
    }

    /// 要素が元音源の範囲を持つこと (V8・V10。 brief の `segments_keep_their_source_range` の代わり) を、
    /// 時間マップの区分だけを根拠にして確かめる。 要素の元音源の範囲と出力の位置が、区分と対応する。
    /// `Source` と `Render` は 1 つの 1:1 の区分の中にあり、出力の始まりが範囲の始まり + ずれ。 `Gap` は縮める・
    /// 延ばす区分と範囲も出力も素材も同じ。 `TimeRender` は出力の始まりと終わりが、範囲の両端が写る位置と同じ。
    fn assert_matches_time_map(plan: &[TimePlannedSegment], time_map: &TimeMap) {
        let at = |position: u64| -> i64 {
            let Some(segment) = time_map.segments().iter().find(|segment| {
                segment.source.start.0 <= position && position < segment.source.end.0
            }) else {
                return i64::try_from(TRACK_LEN).unwrap();
            };
            match segment.kind {
                SegmentKind::Identity { shift } => i64::try_from(position).unwrap() + shift.0,
                _ => {
                    assert_eq!(position, segment.source.start.0, "区分の境でない位置");
                    segment.output.start.0
                }
            }
        };
        for element in plan {
            let overlapping: Vec<&vox_model::TimeSegment> = time_map
                .segments()
                .iter()
                .filter(|segment| {
                    segment.source.start.0 < element.source.end.0
                        && element.source.start.0 < segment.source.end.0
                })
                .collect();
            assert!(!overlapping.is_empty(), "{element:?}");
            match &element.kind {
                TimePlannedKind::Source | TimePlannedKind::Render { .. } => {
                    assert_eq!(overlapping.len(), 1, "{element:?}: {overlapping:?}");
                    let SegmentKind::Identity { shift } = overlapping[0].kind else {
                        panic!("{element:?}: 1:1 の区分でない {overlapping:?}");
                    };
                    assert_eq!(
                        element.output.start.0,
                        i64::try_from(element.source.start.0).unwrap() + shift.0,
                        "{element:?}"
                    );
                }
                TimePlannedKind::Gap { region, material } => {
                    assert_eq!(overlapping.len(), 1, "{element:?}: {overlapping:?}");
                    assert_eq!(overlapping[0].source, *region, "{element:?}");
                    assert_eq!(overlapping[0].output, element.output, "{element:?}");
                    match overlapping[0].kind {
                        SegmentKind::GapExtend { material: expected } => {
                            assert_eq!(*material, Some(expected), "{element:?}");
                        }
                        SegmentKind::GapShrink => assert_eq!(*material, None, "{element:?}"),
                        _ => panic!("{element:?}: 間の区分でない {overlapping:?}"),
                    }
                }
                TimePlannedKind::TimeRender { .. } => {
                    assert_eq!(
                        element.output.start.0,
                        at(element.source.start.0),
                        "{element:?}"
                    );
                    assert_eq!(
                        element.output.start.0 + i64::try_from(element.output.len.0).unwrap(),
                        at(element.source.end.0),
                        "{element:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn default_params_hold_the_numbers_of_the_design() {
        let params = TimeRenderParams::default();
        assert_eq!(params.joint_ms, 5);
        assert_eq!(params.repeat_min_ms, 20);
        assert_eq!(params.repeat_max_ms, 50);
    }

    #[test]
    fn without_time_edits_the_plan_matches_plan_segments() {
        let frames = voiced_frames(2_000, 400..450);
        // `manual` がない、`manual` が `src` と同じ、解析のフレームの値がない (`manual` は `src` と違う)
        let cases: [Case; 3] = [
            ("manual なし", track(|_, _| None), Some(&frames)),
            (
                "manual が src と同じ",
                track(|start, end| Some(span_of(start as i64, end - start))),
                Some(&frames),
            ),
            (
                "フレームの値なし",
                track(|start, end| Some(span_of(start as i64 + 1_000, end - start))),
                None,
            ),
        ];
        for (name, phrases, frames) in cases {
            let expected = plan_segments(&phrases, FrameCount(TRACK_LEN), RATE);
            let plan = time_plan(&phrases, frames, TRACK_LEN);
            assert_eq!(plan.len(), expected.len(), "{name}: {plan:?}");
            assert!(plan.len() >= 5, "{name}: 3 フレーズと、その前後の音源");
            for (planned, expected) in plan.iter().zip(&expected) {
                match expected {
                    PlannedSegment::Source(range) => {
                        assert_eq!(planned.kind, TimePlannedKind::Source, "{name}");
                        assert_eq!(planned.source, *range, "{name}");
                    }
                    PlannedSegment::Render { phrase, range } => {
                        assert_eq!(
                            planned.kind,
                            TimePlannedKind::Render {
                                phrase: Arc::clone(phrase),
                                target: *range,
                            },
                            "{name}"
                        );
                        assert_eq!(planned.source, *range, "{name}");
                    }
                }
                assert_eq!(
                    planned.output,
                    span_of(
                        planned.source.start.0 as i64,
                        planned.source.end.0 - planned.source.start.0
                    ),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn the_plan_tiles_the_output() {
        let frames = voiced_frames(2_000, 400..450);
        let phrases = track(|_, _| None);
        let plan = time_plan(&phrases, Some(&frames), TRACK_LEN);
        assert_tiles_output(&plan, TRACK_LEN);
        // 編集のない中央のフレーズは、前後の `Render` の間で 1 つの `Source` になる。 範囲は `plan_segments` に頼らず
        // literal で固定する (のりしろ 20 ms = 960 サンプル)
        assert_eq!(
            rows(&plan),
            vec![
                ("source", 0, 99_040, 0, 99_040),
                ("render", 99_040, 110_960, 99_040, 11_920),
                ("source", 110_960, 299_040, 110_960, 188_080),
                ("render", 299_040, 310_960, 299_040, 11_920),
                ("source", 310_960, 480_000, 310_960, 169_040),
            ],
            "{plan:?}"
        );
        // `Render` の目標の範囲は、書き出す範囲と同じ
        for segment in &plan {
            if let TimePlannedKind::Render { target, .. } = &segment.kind {
                assert_eq!(*target, segment.source);
            }
        }
    }

    #[test]
    fn an_empty_track_is_one_source_element_and_a_zero_length_source_is_empty() {
        let plan = time_plan(&[], None, TRACK_LEN);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].kind, TimePlannedKind::Source);
        assert_eq!(plan[0].source, range_of(0, TRACK_LEN));
        assert_eq!(plan[0].output, span_of(0, TRACK_LEN));
        assert_tiles_output(&plan, TRACK_LEN);
        assert!(time_plan(&[], None, 0).is_empty());
    }

    /// 1 つのフレーズ [96000, 108000) を 30 ms (1440) 後ろへ動かす。 前の間が延び、後ろの間が縮む。
    fn shifted_phrase(edited: bool) -> Vec<Arc<Phrase>> {
        vec![phrase_of(vec![timed_note(
            1,
            96_000,
            108_000,
            Some((97_440, 12_000)),
            edited,
        )])]
    }

    #[test]
    fn a_whole_phrase_shift_without_edits_is_a_shifted_source_and_a_gap() {
        let frames = voice_frames(std::iter::once(400..450));
        let phrases = shifted_phrase(false);
        let (plan, time_map) = edited_plan(&phrases, &frames);
        // フレーズは音源のまま (元の位置から、出力は +1440)。 音符の直後の部分 (240) も同じずれで続く。
        // 作るのは前の間 (延びる) と後ろの間 (縮む) だけ
        assert_eq!(
            rows(&plan),
            vec![
                ("gap", 0, 96_000, 0, 97_440),
                ("source", 96_000, 108_240, 97_440, 12_240),
                ("gap", 108_240, 480_000, 109_680, 370_320),
            ],
            "{plan:?}"
        );
        assert_eq!(
            plan[0].kind,
            TimePlannedKind::Gap {
                region: range_of(0, 96_000),
                material: Some(range_of(0, 96_000)),
            }
        );
        assert_eq!(
            plan[2].kind,
            TimePlannedKind::Gap {
                region: range_of(108_240, 480_000),
                material: None,
            }
        );
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn a_whole_phrase_shift_with_edits_is_a_shifted_render() {
        let frames = voice_frames(std::iter::once(400..450));
        let phrases = shifted_phrase(true);
        let (plan, time_map) = edited_plan(&phrases, &frames);
        // のりしろは、前の間の延びる所 (間の全体) と後ろの間の縮む所 (音符の直後の部分の後ろ) の手前で止まる。
        // 出力は書き出す範囲 + ずれ。 目標は今の候補の範囲 (のりしろ 960)
        assert_eq!(
            rows(&plan),
            vec![
                ("gap", 0, 96_000, 0, 97_440),
                ("render", 96_000, 108_240, 97_440, 12_240),
                ("gap", 108_240, 480_000, 109_680, 370_320),
            ],
            "{plan:?}"
        );
        assert_eq!(
            plan[1].kind,
            TimePlannedKind::Render {
                phrase: Arc::clone(&phrases[0]),
                target: range_of(95_040, 108_960),
            }
        );
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn a_stretch_makes_a_time_render() {
        let frames = voice_frames(std::iter::once(400..450));
        // 母音を 1.25 倍に伸ばす (音符の長さ 12000 → 14400)
        let phrases = vec![phrase_of(vec![timed_note(
            1,
            96_000,
            108_000,
            Some((96_000, 14_400)),
            false,
        )])];
        let (plan, time_map) = edited_plan(&phrases, &frames);
        assert_eq!(
            rows(&plan),
            vec![
                ("source", 0, 95_040, 0, 95_040),
                ("time_render", 95_040, 108_240, 95_040, 15_600),
                ("gap", 108_240, 480_000, 110_640, 369_360),
            ],
            "{plan:?}"
        );
        assert_eq!(
            plan[1].kind,
            TimePlannedKind::TimeRender {
                phrases: vec![Arc::clone(&phrases[0])],
                targets: vec![range_of(95_040, 108_960)],
            }
        );
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn a_time_render_includes_the_part_after_the_last_note() {
        // 1 つ目のフレーズ [96000, 108000) を縮める (12000 → 9600)。 2 つ目のフレーズは動かない。 間は 2400 延びる。
        // 間が 240 以下 (つなぎ以下の間) なら間の全体を含め、241 以上なら音符の直後の部分 (240) までを含む。
        // (間, 時間を変えるレンダリングの範囲の終わり, 間の要素の元音源の範囲)
        type GapCase = (u64, u64, Option<(u64, u64)>);
        let cases: [GapCase; 5] = [
            (239, 108_239, None),
            (240, 108_240, None),
            (241, 108_240, Some((108_240, 108_241))),
            (2_400, 108_240, Some((108_240, 110_400))),
            (6_000, 108_240, Some((108_240, 114_000))),
        ];
        for (gap, render_end, gap_range) in cases {
            let second = 108_000 + gap;
            let phrases = vec![
                phrase_of(vec![timed_note(
                    1,
                    96_000,
                    108_000,
                    Some((96_000, 9_600)),
                    false,
                )]),
                phrase_of(vec![timed_note(2, second, second + 12_000, None, false)]),
            ];
            let second_frame = usize::try_from(second / 240).unwrap();
            let frames = voice_frames([400..450, second_frame..second_frame + 50]);
            // 上限以下の間も延びるように、短い間なしの時間マップにする
            let (plan, time_map) = edited_plan_with(&phrases, &frames, &without_short_gaps());
            assert!(plan.len() >= 3, "間 {gap}: {plan:?}");
            let render = &plan[1];
            assert!(
                matches!(render.kind, TimePlannedKind::TimeRender { .. }),
                "間 {gap}: {plan:?}"
            );
            assert_eq!(
                render.source,
                range_of(95_040, render_end),
                "間 {gap}: {plan:?}"
            );
            match gap_range {
                None => {
                    // 間の全体が含まれるので間の要素はなく、次はフレーズの音源の参照。 出力は次のフレーズの始まりまで
                    assert_eq!(plan.len(), 3, "間 {gap}: {plan:?}");
                    assert_eq!(plan[2].kind, TimePlannedKind::Source, "間 {gap}");
                    assert_eq!(plan[2].source.start.0, second, "間 {gap}");
                    assert_eq!(
                        render.output.start.0 + render.output.len.0 as i64,
                        second as i64,
                        "間 {gap}"
                    );
                }
                Some((start, end)) => {
                    assert_eq!(plan.len(), 4, "間 {gap}: {plan:?}");
                    assert!(
                        matches!(plan[2].kind, TimePlannedKind::Gap { .. }),
                        "間 {gap}: {plan:?}"
                    );
                    assert_eq!(plan[2].source, range_of(start, end), "間 {gap}");
                    // 音符の直後の部分 (240) の出力は、2400 縮んだ 105600 から 105840 まで
                    assert_eq!(
                        render.output.start.0 + render.output.len.0 as i64,
                        105_840,
                        "間 {gap}"
                    );
                }
            }
            assert_matches_time_map(&plan, &time_map);
        }
    }

    #[test]
    fn a_larger_render_joint_does_not_cut_a_resizing_gap_in_the_middle() {
        // レンダラー側のつなぎ (10 ms = 480) を時間マップのつなぎ (5 ms = 240) より大きくしても、要素の終わりは
        // 間の伸び縮みする所の始まり (108240) で止まり、間の区分の途中で切れない
        let phrases = vec![
            phrase_of(vec![timed_note(
                1,
                96_000,
                108_000,
                Some((96_000, 9_600)),
                false,
            )]),
            phrase_of(vec![timed_note(2, 114_000, 126_000, None, false)]),
        ];
        let frames = voice_frames([400..450, 475..525]);
        let time_map = resolved(&phrases, Some(&frames), TRACK_LEN);
        let params = TimeRenderParams {
            joint_ms: 10,
            ..TimeRenderParams::default()
        };
        let plan = plan_time_segments(&TimePlanInput {
            phrases: &phrases,
            time_map: &time_map,
            frames: Some(&frames),
            source_frames: FrameCount(TRACK_LEN),
            sample_rate: RATE,
            params: &params,
        });
        assert_tiles_output(&plan, TRACK_LEN);
        let render = &plan[1];
        assert!(
            matches!(render.kind, TimePlannedKind::TimeRender { .. }),
            "{plan:?}"
        );
        assert_eq!(render.source, range_of(95_040, 108_240), "{plan:?}");
        assert!(
            matches!(plan[2].kind, TimePlannedKind::Gap { .. }),
            "{plan:?}"
        );
        assert_eq!(plan[2].source.start.0, 108_240, "{plan:?}");
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn a_time_render_at_the_end_of_the_song_includes_the_joint_or_shorter_end_gap() {
        // 最後の音符 [468000, 479900) を縮める。 終わりの間 (100) はつなぎ以下の間なので、音源の終わりまで含める
        let phrases = vec![phrase_of(vec![timed_note(
            1,
            468_000,
            479_900,
            Some((468_000, 9_500)),
            false,
        )])];
        let frames = voice_frames(std::iter::once(1_950..1_999));
        let (plan, time_map) = edited_plan(&phrases, &frames);
        let last = plan.last().unwrap();
        assert!(
            matches!(last.kind, TimePlannedKind::TimeRender { .. }),
            "{plan:?}"
        );
        assert_eq!(last.source.end.0, TRACK_LEN, "{plan:?}");
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn margins_stop_before_the_stretching_part_of_a_gap() {
        // 間 (1 つ目の終わりから 2 つ目の始まりまで) の最初の 4 フレーム (-20 dB) は静かでない。 間の伸び縮みする所
        // (最も静かな所) は 108960 から。 1 つ目の終わりを 1 サンプルずつ動かして、のりしろ 960 との位置を両側で確かめる。
        // 2 つ目は 1440 後ろへ動き、間が 1440 延びる
        let paints = [
            (400..450, FrameClass::Voiced, -10.0),
            (450..454, FrameClass::Silence, -20.0),
            (475..525, FrameClass::Voiced, -10.0),
        ];
        let frames = painted_frames(2_000, (FrameClass::Silence, -60.0), &paints);
        // (1 つ目の終わり, 1 つ目の要素の終わり)
        let cases: [(u64, u64); 3] = [
            // のりしろ 960 が、伸び縮みする所の始まり (108960) の 1 サンプル手前で終わる
            (107_999, 108_959),
            // のりしろの終わりが伸び縮みする所の始まりと同じ
            (108_000, 108_960),
            // のりしろが 1 サンプル重なるので、手前で止まる (959)
            (108_001, 108_960),
        ];
        for (first_end, render_end) in cases {
            let phrases = vec![
                phrase_of(vec![timed_note(1, 96_000, first_end, None, true)]),
                phrase_of(vec![timed_note(
                    2,
                    114_000,
                    126_000,
                    Some((115_440, 12_000)),
                    true,
                )]),
            ];
            let (plan, time_map) = edited_plan(&phrases, &frames);
            let mut expected = vec![
                ("source", 0, 95_040, 0, 95_040),
                ("render", 95_040, render_end, 95_040, render_end - 95_040),
            ];
            if render_end < 108_960 {
                expected.push((
                    "source",
                    render_end,
                    108_960,
                    render_end as i64,
                    108_960 - render_end,
                ));
            }
            // 間の延びる所。 2 つ目の出力の始まり (115440) まで
            expected.push(("gap", 108_960, 114_000, 108_960, 6_480));
            // 2 つ目のフレーズは、のりしろが 0 (前の間の延びる所の終わりが音符の始まり)。 終わりは縮む所の手前
            expected.push(("render", 114_000, 126_240, 115_440, 12_240));
            expected.push(("gap", 126_240, 480_000, 127_680, 352_320));
            assert_eq!(rows(&plan), expected, "終わり {first_end}: {plan:?}");
            let kinds: Vec<&TimePlannedKind> = plan
                .iter()
                .filter(|segment| matches!(segment.kind, TimePlannedKind::Render { .. }))
                .map(|segment| &segment.kind)
                .collect();
            assert_eq!(
                kinds,
                vec![
                    &TimePlannedKind::Render {
                        phrase: Arc::clone(&phrases[0]),
                        target: range_of(95_040, first_end + 960),
                    },
                    &TimePlannedKind::Render {
                        phrase: Arc::clone(&phrases[1]),
                        target: range_of(113_040, 126_960),
                    },
                ],
                "終わり {first_end}"
            );
            assert_matches_time_map(&plan, &time_map);
        }
    }

    #[test]
    fn margins_stop_at_the_part_after_the_last_note_of_a_time_render() {
        // 1 つ目のフレーズの母音を 2400 伸ばし、2 つ目のフレーズも同じ量だけ後ろへ動かす。 間は変わらない (伸び縮みしない)。
        // 1 つ目は時間を変えるレンダリング (音符の直後の部分 240 を含む) で、2 つ目は編集値を持つ丸ごとのずれ。
        // (間, 2 つ目の `Render` の始まり)
        // 間 300 (> 240): 2 つ目ののりしろ 150 が音符の直後の部分と重なるので、音符の直後の部分の終わりで止まる。
        // 間 200 (<= 240): つなぎ以下の間の全体が 1 つ目に含まれるので、のりしろは 0
        let cases: [(u64, u64); 2] = [(300, 108_240), (200, 108_200)];
        for (gap, render_start) in cases {
            let second = 108_000 + gap;
            let phrases = vec![
                phrase_of(vec![timed_note(
                    1,
                    96_000,
                    108_000,
                    Some((96_000, 14_400)),
                    false,
                )]),
                phrase_of(vec![timed_note(
                    2,
                    second,
                    second + 12_000,
                    Some((second as i64 + 2_400, 12_000)),
                    true,
                )]),
            ];
            let second_frame = usize::try_from(second / 240).unwrap();
            let frames = voice_frames([400..450, second_frame..second_frame + 50]);
            let (plan, time_map) = edited_plan(&phrases, &frames);
            let names: Vec<&str> = plan.iter().map(|s| kind_name(&s.kind)).collect();
            assert_eq!(
                names,
                ["source", "time_render", "render", "gap"],
                "間 {gap}: {plan:?}"
            );
            assert_eq!(plan[1].source, range_of(95_040, render_start), "間 {gap}");
            assert_eq!(plan[2].source.start.0, render_start, "間 {gap}");
            assert_eq!(
                plan[2].output.start.0,
                render_start as i64 + 2_400,
                "間 {gap}"
            );
            // 2 つ目の目標は今の候補の範囲 (のりしろ = 間の半分)
            let TimePlannedKind::Render { target, .. } = &plan[2].kind else {
                panic!("{plan:?}")
            };
            assert_eq!(target.start.0, second - gap / 2, "間 {gap}");
            assert_matches_time_map(&plan, &time_map);
        }
    }

    /// くっついた 3 つのフレーズ P1 [96000, 108000)・P2 [108000, 120000)・P3 [120000, 132000)。 P1 の長さの値
    /// `p1_len` と P2 の `manual` を付ける。 フレーム 400 から 550 まで有声で、`unvoiced` のフレームだけ有声でない。
    fn touching_phrases(
        p1_len: u64,
        p2_manual: Option<(i64, u64)>,
        unvoiced: Option<Range<usize>>,
    ) -> (Vec<Arc<Phrase>>, AnalysisFrames) {
        let phrases = vec![
            phrase_of(vec![timed_note(
                1,
                96_000,
                108_000,
                Some((96_000, p1_len)),
                false,
            )]),
            phrase_of(vec![timed_note(2, 108_000, 120_000, p2_manual, false)]),
            phrase_of(vec![timed_note(3, 120_000, 132_000, None, false)]),
        ];
        let mut paints = vec![(400..550, FrameClass::Voiced, -10.0)];
        if let Some(frames) = unvoiced {
            paints.push((frames, FrameClass::Unvoiced, -30.0));
        }
        let frames = painted_frames(2_000, (FrameClass::Silence, -60.0), &paints);
        (phrases, frames)
    }

    /// 時間を変えるレンダリングの要素の (フレーズの数, 元音源の始まり, 元音源の終わり)。
    fn time_renders(plan: &[TimePlannedSegment]) -> Vec<(usize, u64, u64)> {
        plan.iter()
            .filter_map(|segment| match &segment.kind {
                TimePlannedKind::TimeRender { phrases, targets } => {
                    assert_eq!(phrases.len(), targets.len());
                    Some((phrases.len(), segment.source.start.0, segment.source.end.0))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn adjacent_phrases_merge_only_when_the_carry_can_cross() {
        // 1. P1 を伸ばし (+2400)、P2 が縮む (くっついた、手で決めていない音符)。 境ごとに、前の母音を伸縮した所から
        //    境まで有声が続く。 3 つが 1 つになる (P3 は時間の編集がないが、端数が届きうる)
        let (phrases, frames) = touching_phrases(14_400, None, None);
        let (plan, time_map) = edited_plan(&phrases, &frames);
        assert_eq!(time_renders(&plan), vec![(3, 95_040, 132_960)], "{plan:?}");
        assert_matches_time_map(&plan, &time_map);

        // 2. P2 が伸縮せず丸ごと後ろへずれるだけ (P1 の伸縮の後ろで有声が続く) でも、挟まる P2 を含めて 3 つが 1 つ
        let (phrases, frames) = touching_phrases(14_400, Some((110_400, 12_000)), None);
        let (plan, time_map) = edited_plan(&phrases, &frames);
        assert_eq!(time_renders(&plan), vec![(3, 95_040, 132_960)], "{plan:?}");
        assert_matches_time_map(&plan, &time_map);

        // 3. P2 の途中に有声でないフレーム (460) がある。 P1|P2 の境は、伸縮した所から境まで有声が続くのでまとめる。
        //    P2|P3 の境は、伸縮した所 (P1) から境までに有声でないフレームがあるので、まとめない
        let (phrases, frames) = touching_phrases(14_400, Some((110_400, 12_000)), Some(460..461));
        let (plan, time_map) = edited_plan(&phrases, &frames);
        assert_eq!(
            time_renders(&plan),
            vec![(2, 95_040, 120_000), (1, 120_000, 132_960)],
            "{plan:?}"
        );
        assert_matches_time_map(&plan, &time_map);

        // 4. P1 の終わりに有声でないフレーム (449) がある。 伸縮した所の後ろ、境の前に有声でないフレームがあるので、
        //    P1|P2 の境はまとめない。 縮んだ P2 と P3 は、P2 自身が伸縮した所を持つので 1 つにまとめる
        let (phrases, frames) = touching_phrases(14_400, None, Some(449..450));
        let (plan, time_map) = edited_plan(&phrases, &frames);
        assert_eq!(
            time_renders(&plan),
            vec![(1, 95_040, 108_000), (2, 108_000, 132_960)],
            "{plan:?}"
        );
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn a_time_render_starts_after_the_stretching_part_of_the_gap_before_it() {
        // フレーズ [96000, 108000) を 1440 後ろへ動かして、母音を伸ばす (長さ 14400)。 前の間 (曲の頭の間の全体) は
        // 延びる所なので、時間を変えるレンダリングはのりしろ 0 で、音符の始まりから始まる
        let frames = voice_frames(std::iter::once(400..450));
        let phrases = vec![phrase_of(vec![timed_note(
            1,
            96_000,
            108_000,
            Some((97_440, 14_400)),
            false,
        )])];
        let (plan, time_map) = edited_plan(&phrases, &frames);
        assert_eq!(
            rows(&plan),
            vec![
                ("gap", 0, 96_000, 0, 97_440),
                ("time_render", 96_000, 108_240, 97_440, 14_640),
                ("gap", 108_240, 480_000, 112_080, 367_920),
            ],
            "{plan:?}"
        );
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn a_stretched_gap_inside_a_phrase_makes_a_time_render() {
        // 1 つのフレーズの 2 つ目の音符を 1440 後ろへ動かす。 フレーズの中の間 (3000) が延びる。
        // フレーズの中の間の伸縮は時間を変えるレンダリングの中で行うので、間の要素は作らない
        let frames = voice_frames([400..450, 462..512]);
        let phrases = vec![phrase_of(vec![
            timed_note(1, 96_000, 108_000, None, false),
            timed_note(2, 111_000, 123_000, Some((112_440, 12_000)), false),
        ])];
        let (plan, time_map) = edited_plan(&phrases, &frames);
        assert_eq!(
            rows(&plan),
            vec![
                ("source", 0, 95_040, 0, 95_040),
                ("time_render", 95_040, 123_240, 95_040, 29_640),
                ("gap", 123_240, 480_000, 124_680, 355_320),
            ],
            "{plan:?}"
        );
        assert_matches_time_map(&plan, &time_map);
    }

    #[test]
    fn notes_beyond_the_end_of_the_source_do_not_break_the_plan() {
        // 1 つ目のフレーズを伸ばし、2 つ目のフレーズの終わりは音源の外 (音源の終わりで切る)
        let frames = voice_frames([400..450, 1_950..2_000]);
        let phrases = vec![
            phrase_of(vec![timed_note(
                1,
                96_000,
                108_000,
                Some((96_000, 14_400)),
                false,
            )]),
            phrase_of(vec![timed_note(2, 468_000, 481_000, None, true)]),
        ];
        let (plan, _) = edited_plan(&phrases, &frames);
        let last = plan.last().unwrap();
        assert_eq!(last.source.end.0, TRACK_LEN, "{plan:?}");
        assert!(
            matches!(last.kind, TimePlannedKind::Render { .. }),
            "{plan:?}"
        );
    }

    #[test]
    fn a_voiced_gap_between_notes_stops_the_carry_before_a_touching_boundary() {
        // P1 [96000, 108000) を伸ばし (+2400)、P2 [108000 + 間, 120000 + 間) を同じ量だけ後ろへ動かす (間は変わらない)。
        // P3 は P2 にくっつき、縮む。 フレームは全部有声。 P2|P3 の境は、伸縮した所 (P1) から境まで有声のフレームが
        // 続くが、途中の P1 と P2 の間 (間 0 を除く) があるとまとめない。 間 1 は 1 フレーム、240 はつなぎの長さ、
        // 241 はその 1 フレーム後
        // (間, 時間を変えるレンダリングの (フレーズの数, 元音源の始まり, 終わり) の列)
        type GapCase = (u64, Vec<(usize, u64, u64)>);
        let cases: [GapCase; 4] = [
            (0, vec![(3, 95_040, 132_960)]),
            (1, vec![(1, 95_040, 108_001), (1, 120_001, 132_961)]),
            (240, vec![(1, 95_040, 108_240), (1, 120_240, 133_200)]),
            (241, vec![(1, 95_040, 108_240), (1, 120_241, 133_201)]),
        ];
        for (gap, expected) in cases {
            let phrases = vec![
                phrase_of(vec![timed_note(
                    1,
                    96_000,
                    108_000,
                    Some((96_000, 14_400)),
                    false,
                )]),
                phrase_of(vec![timed_note(
                    2,
                    108_000 + gap,
                    120_000 + gap,
                    Some((110_400 + gap as i64, 12_000)),
                    false,
                )]),
                phrase_of(vec![timed_note(
                    3,
                    120_000 + gap,
                    132_000 + gap,
                    None,
                    false,
                )]),
            ];
            let frames = voice_frames(std::iter::once(400..560));
            let (plan, time_map) = edited_plan(&phrases, &frames);
            assert_eq!(time_renders(&plan), expected, "間 {gap}: {plan:?}");
            assert_matches_time_map(&plan, &time_map);
        }
    }

    #[test]
    fn margins_stop_at_the_stretching_part_when_the_margin_is_half_the_gap() {
        // 1 つ目の終わりと 2 つ目の始まりの間 `gap` が 1919 (のりしろは間の半分 959) と 1921 (のりしろは 20 ms の 960)。
        // 間の伸び縮みする所は 108960 から (最初の 4 フレームは静かでない)。 のりしろの終わりがそこの前・同じ・後ろに
        // なる 4 つの場合を確かめる。 2 つ目は 1440 後ろへ動き、間が 1440 延びる
        let paints = [
            (400..450, FrameClass::Voiced, -10.0),
            (450..454, FrameClass::Silence, -20.0),
            // 2 つ目の音符を含むフレーム 457 は間にも掛かるので、静かにして、伸び縮みする所を音符の始まりまで続ける
            (457..507, FrameClass::Voiced, -60.0),
        ];
        let frames = painted_frames(2_000, (FrameClass::Silence, -60.0), &paints);
        // (1 つ目の終わり, 間, 1 つ目ののりしろの終わり = 目標の範囲の終わり, 1 つ目の要素の終わり, 間の要素の出力の長さ)
        type MarginCase = (u64, u64, u64, u64, u64);
        let cases: [MarginCase; 4] = [
            // 間の半分 (959) が、伸び縮みする所の始まりの 1 サンプル手前で終わる。 止めない
            (108_000, 1_919, 108_959, 108_959, 2_399),
            // 20 ms (960) が、始まりと同じで終わる
            (108_000, 1_921, 108_960, 108_960, 2_401),
            // 間の半分 (959) が、始まりと同じで終わる
            (108_001, 1_919, 108_960, 108_960, 2_400),
            // 20 ms (960) が 1 サンプル重なるので、手前で止まる
            (108_001, 1_921, 108_961, 108_960, 2_402),
        ];
        for (first_end, gap, target_end, render_end, gap_len) in cases {
            let second = first_end + gap;
            let phrases = vec![
                phrase_of(vec![timed_note(1, 96_000, first_end, None, true)]),
                phrase_of(vec![timed_note(
                    2,
                    second,
                    second + 12_000,
                    Some((second as i64 + 1_440, 12_000)),
                    true,
                )]),
            ];
            // 間 (約 40 ms) を短い間の上限の値によらず延ばすために、短い間なしの時間マップにする
            let (plan, time_map) = edited_plan_with(&phrases, &frames, &without_short_gaps());
            let mut expected = vec![
                ("source", 0, 95_040, 0, 95_040),
                ("render", 95_040, render_end, 95_040, render_end - 95_040),
            ];
            if render_end < 108_960 {
                expected.push((
                    "source",
                    render_end,
                    108_960,
                    render_end as i64,
                    108_960 - render_end,
                ));
            }
            expected.push(("gap", 108_960, second, 108_960, gap_len));
            expected.push((
                "render",
                second,
                second + 12_240,
                second as i64 + 1_440,
                12_240,
            ));
            let tail_start = second as i64 + 1_440 + 12_240;
            expected.push((
                "gap",
                second + 12_240,
                480_000,
                tail_start,
                480_000 - tail_start as u64,
            ));
            assert_eq!(
                rows(&plan),
                expected,
                "終わり {first_end} 間 {gap}: {plan:?}"
            );
            let TimePlannedKind::Render { target, .. } = &plan[1].kind else {
                panic!("{plan:?}")
            };
            assert_eq!(
                *target,
                range_of(95_040, target_end),
                "終わり {first_end} 間 {gap}"
            );
            assert_matches_time_map(&plan, &time_map);
        }
    }

    #[test]
    fn phrases_with_a_gap_are_not_merged_even_when_the_gap_is_joint_or_shorter_and_voiced() {
        // P1 [96000, 108000) を縮める。 間 (1・240 サンプル。 有声のフレームを含む) の後ろに、編集値を持つ P2。
        // 間があるフレーズどうしはつなぎ以下の間でもまとめず、P2 は別の要素 (`Render`)。 P1 の要素は間の全体を含む
        for gap in [1u64, 240] {
            let second = 108_000 + gap;
            let phrases = vec![
                phrase_of(vec![timed_note(
                    1,
                    96_000,
                    108_000,
                    Some((96_000, 9_600)),
                    false,
                )]),
                phrase_of(vec![timed_note(2, second, second + 12_000, None, true)]),
            ];
            // 間のフレーム 450 も有声
            let frames = voice_frames(std::iter::once(400..470));
            // 2 つ目が動かず、上限以下の間が延びるように、短い間なしの時間マップにする
            let (plan, time_map) = edited_plan_with(&phrases, &frames, &without_short_gaps());
            assert_eq!(
                time_renders(&plan),
                vec![(1, 95_040, second)],
                "間 {gap}: {plan:?}"
            );
            let render = plan
                .iter()
                .find(|segment| matches!(segment.kind, TimePlannedKind::Render { .. }))
                .unwrap();
            // P2 のりしろは 0 (間の全体が P1 の要素に含まれる)。 P2 は今の経路で、時間の編集がない
            assert_eq!(render.source.start.0, second, "間 {gap}");
            assert_eq!(render.output.start.0, second as i64, "間 {gap}");
            assert_matches_time_map(&plan, &time_map);
        }
    }
}
