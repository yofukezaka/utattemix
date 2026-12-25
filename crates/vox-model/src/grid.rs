//! 小節と拍の格子と、細かさの線と合わせる単位の線。
//!
//! 拍は「小節の頭の時刻 + 番号 × 拍の長さ」で、区切りごとに番号の範囲として持つ。 範囲の端は二分探索で求めるので、
//! 作る手間は区切りの数に比例し、問い合わせの手間は区切りの数と返す数に比例する。 時刻の計算は起点からの秒で行う。
//!
//! 細かさの線と合わせる単位の線は、拍の長さを 1 つの線の間隔に置き換えたもので、範囲の決め方は拍と同じ。
//!
//! 4 分音符の長さは 1 ms 以上 1e12 秒以下に収める。 `quarter_at`・`beat_seconds`・`bar_seconds` は収めた長さを返し、
//! `bpm_at` は区切りの BPM をそのまま返す。

use std::ops::Range;

use crate::{SAME_TIME_SECONDS, Seconds, TempoSections, TimeSignature};

/// 格子の 4 分音符の長さの下限 (秒)。 極端に大きい BPM でも、線の数が範囲の長さに比例する数に収まる。
const MIN_QUARTER_SECONDS: f64 = 1e-3;
/// 格子の 4 分音符の長さの上限 (秒)。 極端に小さい BPM でも、長さが有限になる。
const MAX_QUARTER_SECONDS: f64 = 1e12;

/// 格子の 1 つの拍。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridBeat {
    /// 出力時刻。
    pub at: Seconds,
    /// 小節番号。 小節 1 より前は `None`。
    pub bar: Option<u32>,
    /// 小節の中の順番。 1 が小節の頭。
    pub beat: u32,
}

/// 格子の中の位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPosition {
    /// 小節番号。 小節 1 より前は `None`。
    pub bar: Option<u32>,
    /// 小節の中の順番。 1 が小節の頭。
    pub beat: u32,
}

/// 細かさ。 合わせる線の間隔を決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BeatResolution {
    /// 線は 16 分と同じ。
    #[default]
    Auto,
    Quarter,
    Eighth,
    EighthTriplet,
    Sixteenth,
    SixteenthTriplet,
}

impl BeatResolution {
    /// 選べる細かさのすべて (表示する順)。
    pub const ALL: [BeatResolution; 6] = [
        BeatResolution::Auto,
        BeatResolution::Quarter,
        BeatResolution::Eighth,
        BeatResolution::EighthTriplet,
        BeatResolution::Sixteenth,
        BeatResolution::SixteenthTriplet,
    ];

    /// 4 分音符 1 つの中の線の数。
    pub fn lines_per_quarter(self) -> u32 {
        match self {
            BeatResolution::Quarter => 1,
            BeatResolution::Eighth => 2,
            BeatResolution::EighthTriplet => 3,
            BeatResolution::Auto | BeatResolution::Sixteenth => 4,
            BeatResolution::SixteenthTriplet => 6,
        }
    }
}

/// 合わせる単位。 手のドラッグが吸い付く線の、最も細かい単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnapUnit {
    Quarter,
    Eighth,
    EighthTriplet,
    #[default]
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
}

impl SnapUnit {
    /// 選べる単位のすべて (表示する順)。
    pub const ALL: [SnapUnit; 6] = [
        SnapUnit::Quarter,
        SnapUnit::Eighth,
        SnapUnit::EighthTriplet,
        SnapUnit::Sixteenth,
        SnapUnit::SixteenthTriplet,
        SnapUnit::ThirtySecond,
    ];

    /// 4 分音符 1 つの中の線の数。
    pub fn lines_per_quarter(self) -> u32 {
        match self {
            SnapUnit::Quarter => 1,
            SnapUnit::Eighth => 2,
            SnapUnit::EighthTriplet => 3,
            SnapUnit::Sixteenth => 4,
            SnapUnit::SixteenthTriplet => 6,
            SnapUnit::ThirtySecond => 8,
        }
    }
}

/// 細かさの線か、合わせる単位の線の 1 本。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolutionLine {
    /// 出力時刻。
    pub at: Seconds,
    /// 線が属する区切りの番号。
    pub section: usize,
    /// 区切りの中の線の番号。 区切りの `bar_start` の線が 0 で、前は負。
    pub index: i64,
}

/// 細かさを決めた線の列。 時刻は出力時刻で答える。
#[derive(Debug, Clone)]
pub struct ResolutionLines {
    /// 区切りの順。 拍の代わりに線を持つ。
    sections: Vec<SectionBeats>,
    /// 起点の出力時刻の秒。
    origin: f64,
}

impl ResolutionLines {
    /// `range.start <= at < range.end` の線を、早い順に返す。
    pub fn lines_in(&self, range: Range<Seconds>) -> Vec<ResolutionLine> {
        self.sections
            .iter()
            .enumerate()
            .flat_map(|(section, lines)| {
                lines
                    .indices_in(self.origin, range.clone())
                    .map(move |index| self.line(section, index))
            })
            .collect()
    }

    /// `at` 以前の最後の `each_side` 本と、`at` より後ろの最初の `each_side` 本を、早い順に返す。
    /// 片側の線が足りなければ、ある分だけを返す。
    pub fn around(&self, at: Seconds, each_side: usize) -> Vec<ResolutionLine> {
        // 区切りごとの、`at` より後ろの最初の線の番号。 時刻の窓は広げず、番号から必要な本数だけ取る
        let splits: Vec<i64> = self
            .sections
            .iter()
            .map(|lines| {
                first_index(|index| lines.output_time(self.origin, index) > at.0)
                    .clamp(lines.first, lines.end)
            })
            .collect();
        let mut found = Vec::new();
        for (section, (lines, &split)) in self.sections.iter().zip(&splits).enumerate().rev() {
            let missing = each_side - found.len();
            found.extend(
                (lines.first..split)
                    .rev()
                    .take(missing)
                    .map(|index| self.line(section, index)),
            );
        }
        found.reverse();
        let before = found.len();
        for (section, (lines, &split)) in self.sections.iter().zip(&splits).enumerate() {
            let missing = each_side - (found.len() - before);
            found.extend(
                (split..lines.end)
                    .take(missing)
                    .map(|index| self.line(section, index)),
            );
        }
        found
    }

    fn line(&self, section: usize, index: i64) -> ResolutionLine {
        ResolutionLine {
            at: Seconds(self.sections[section].output_time(self.origin, index)),
            section,
            index,
        }
    }
}

/// 1 つの区切りの拍。 番号 0 が `bar_start` の拍。
/// 細かさの線では、拍を線と読み替える。
#[derive(Debug, Clone)]
struct SectionBeats {
    /// 起点からの秒。
    bar_start: f64,
    /// 1 拍の長さ (秒)。
    length: f64,
    /// 格子に入る拍の番号の範囲 `[first, end)`。
    first: i64,
    end: i64,
    /// 小節番号は、区切りの中の小節の番号 (`bar_start` の小節が 0) にこれを足したもの。
    shift: i128,
}

impl SectionBeats {
    /// 拍 `index` の起点からの秒。 番号について単調に増える。
    fn time(&self, index: i64) -> f64 {
        self.bar_start + index as f64 * self.length
    }

    /// 拍 `index` の出力時刻の秒。 `origin` は起点の出力時刻の秒。
    fn output_time(&self, origin: f64, index: i64) -> f64 {
        origin + self.time(index)
    }

    /// 区切りの拍のうち、出力時刻が `range` の中にあるものの番号。
    fn indices_in(&self, origin: f64, range: Range<Seconds>) -> Range<i64> {
        // 端が NaN の範囲も空になる
        if range.is_empty() {
            return 0..0;
        }
        let first_at = |time: Seconds| {
            first_index(|index| self.output_time(origin, index) >= time.0)
                .clamp(self.first, self.end)
        };
        first_at(range.start)..first_at(range.end)
    }
}

/// 小節と拍の格子。 時刻は出力時刻で答える。
#[derive(Debug, Clone)]
pub struct Grid {
    sections: TempoSections,
    /// `sections` と同じ順。
    beats: Vec<SectionBeats>,
    /// 起点の出力時刻の秒。
    origin: f64,
    beats_per_bar: i64,
}

impl Grid {
    /// 区切りの列、起点の出力時刻、拍子から作る。
    pub fn new(sections: &TempoSections, origin: Seconds, time_signature: TimeSignature) -> Grid {
        let beats_per_bar = i64::from(time_signature.beats_per_bar());
        let beat_note = f64::from(time_signature.beat_note());
        let mut beats = section_beats(sections, |quarter| quarter * 4.0 / beat_note);
        number_bars(&mut beats, sections, beats_per_bar);
        Grid {
            sections: sections.clone(),
            beats,
            origin: origin.0,
            beats_per_bar,
        }
    }

    /// 細かさ `resolution` の線の列。 線は区切りの `bar_start` から 4 分音符の長さで数え、拍子によらない。
    pub fn resolution_lines(&self, resolution: BeatResolution) -> ResolutionLines {
        self.lines_of(resolution.lines_per_quarter())
    }

    /// 4 分音符 1 つの中に `per_quarter` 本の線がある線の列。
    fn lines_of(&self, per_quarter: u32) -> ResolutionLines {
        let per_quarter = f64::from(per_quarter);
        ResolutionLines {
            sections: section_beats(&self.sections, |quarter| quarter / per_quarter),
            origin: self.origin,
        }
    }

    /// `range.start <= at < range.end` の細かさの線を、早い順に返す。
    pub fn lines_in(
        &self,
        range: Range<Seconds>,
        resolution: BeatResolution,
    ) -> Vec<ResolutionLine> {
        self.resolution_lines(resolution).lines_in(range)
    }

    /// `range.start <= at < range.end` の合わせる単位の線を、早い順に返す。
    pub fn snap_lines_in(&self, range: Range<Seconds>, unit: SnapUnit) -> Vec<ResolutionLine> {
        self.lines_of(unit.lines_per_quarter()).lines_in(range)
    }

    /// `range.start <= at < range.end` の拍を、時刻の順に返す。
    pub fn beats_in(&self, range: Range<Seconds>) -> Vec<GridBeat> {
        (0..self.section_count())
            .flat_map(|section| self.section_beats_in(section, range.clone()))
            .collect()
    }

    /// 出力時刻 `at` 以前の最後の拍の、小節番号と拍の番号。
    pub fn position_at(&self, at: Seconds) -> GridPosition {
        let limit = at.0 - self.origin + SAME_TIME_SECONDS;
        for section in self.beats.iter().rev() {
            let after = first_index(|index| section.time(index) > limit).min(section.end);
            if after > section.first {
                let found = self.beat(section, after - 1);
                return GridPosition {
                    bar: found.bar,
                    beat: found.beat,
                };
            }
        }
        // 時刻がどの拍よりも前になるのは、値が大きすぎて拍の時刻を表せないときだけ
        GridPosition { bar: None, beat: 1 }
    }

    /// 出力時刻 `at` の区切りの、4 分音符の長さ (収めた長さ)。
    pub fn quarter_at(&self, at: Seconds) -> Seconds {
        Seconds(quarter_seconds(self.bpm_at(at)))
    }

    /// 出力時刻 `at` の区切りの BPM (収める前の値)。
    pub fn bpm_at(&self, at: Seconds) -> f64 {
        self.sections.as_slice()[self.section_at(at)].bpm
    }

    /// 出力時刻 `at` の区切りの番号。 始まりの 1 µs 前から含む。
    pub fn section_at(&self, at: Seconds) -> usize {
        self.sections.index_at(Seconds(at.0 - self.origin))
    }

    /// 画面に出す、区切り `section` の最初の小節の番号。 最初の区切りは 1。 区切りに小節の頭がなければ、区切りの
    /// 始まりの位置の番号。 番号がなければ 1。 `section` は `section_count()` 未満。
    pub fn section_first_bar(&self, section: usize) -> u32 {
        // 始まりを持たないのは最初の区切りだけ
        let Some(start) = self.sections.as_slice()[section].start else {
            return 1;
        };
        let beats = &self.beats[section];
        let head = bar_at_or_after(beats.first, self.beats_per_bar);
        let bar = if head < bar_at_or_after(beats.end, self.beats_per_bar) {
            // `end` より前の小節の頭は、区切りの拍の範囲の中にある
            self.beat(beats, head * self.beats_per_bar).bar
        } else {
            self.position_at(Seconds(self.origin + start.0)).bar
        };
        bar.unwrap_or(1)
    }

    /// 区切りの数。 `section` を受け取る関数には、この数より小さい値を渡す。
    pub fn section_count(&self) -> usize {
        self.beats.len()
    }

    /// 区切り `section` の 1 拍の長さ (秒。 収めた長さ)。 `section` は `section_count()` 未満。
    pub fn beat_seconds(&self, section: usize) -> f64 {
        self.beats[section].length
    }

    /// 区切り `section` の 1 小節の長さ (秒。 収めた長さ)。 `section` は `section_count()` 未満。
    pub fn bar_seconds(&self, section: usize) -> f64 {
        self.beats[section].length * self.beats_per_bar as f64
    }

    /// 区切り `section` の拍のうち、`range.start <= at < range.end` のもの。 `section` は `section_count()` 未満。
    pub fn section_beats_in(&self, section: usize, range: Range<Seconds>) -> Vec<GridBeat> {
        let section = &self.beats[section];
        section
            .indices_in(self.origin, range)
            .map(|index| self.beat(section, index))
            .collect()
    }

    /// 区切り `section` の小節の頭のうち、`range` の中で、小節番号 1 から `every` 小節おきのもの。
    /// 番号のない側も、小節 1 から同じ間隔で前へ数える。 `section` は `section_count()` 未満。
    pub fn section_bars_in(
        &self,
        section: usize,
        range: Range<Seconds>,
        every: u64,
    ) -> Vec<GridBeat> {
        let section = &self.beats[section];
        let indices = section.indices_in(self.origin, range);
        let every = i128::from(every.max(1));
        let first_bar = i128::from(bar_at_or_after(indices.start, self.beats_per_bar));
        let end_bar = i128::from(bar_at_or_after(indices.end, self.beats_per_bar));
        // 番号 - 1 が `every` の倍数になる、最初の小節へとぶ
        let mut bar = first_bar + (1 - first_bar - section.shift).rem_euclid(every);
        let mut heads = Vec::new();
        while bar < end_bar {
            // `end_bar` より前の小節の頭の番号は、`indices` の中にある
            heads.push(self.beat(section, (bar * i128::from(self.beats_per_bar)) as i64));
            bar += every;
        }
        heads
    }

    fn beat(&self, section: &SectionBeats, index: i64) -> GridBeat {
        let number = i128::from(index.div_euclid(self.beats_per_bar)) + section.shift;
        GridBeat {
            at: Seconds(section.output_time(self.origin, index)),
            bar: (number >= 1).then(|| u32::try_from(number).unwrap_or(u32::MAX)),
            beat: index.rem_euclid(self.beats_per_bar) as u32 + 1,
        }
    }
}

/// 4 分音符の長さ (秒)。
fn quarter_seconds(bpm: f64) -> f64 {
    (60.0 / bpm).clamp(MIN_QUARTER_SECONDS, MAX_QUARTER_SECONDS)
}

/// `holds` が番号の順に偽から真へ 1 回だけ変わるとき、最初に真になる番号。 真にならなければ `i64::MAX`。
fn first_index(holds: impl Fn(i64) -> bool) -> i64 {
    let (mut low, mut high) = (i64::MIN, i64::MAX);
    while low < high {
        let middle = ((i128::from(low) + i128::from(high)) >> 1) as i64;
        if holds(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

/// 拍 `index` 以降の最初の小節の頭がある、区切りの中の小節の番号。
fn bar_at_or_after(index: i64, beats_per_bar: i64) -> i64 {
    index.div_euclid(beats_per_bar) + i64::from(index.rem_euclid(beats_per_bar) != 0)
}

/// 区切りごとの拍。 1 拍の長さは、区切りの 4 分音符の長さ (秒) を `length` に渡して決める。
fn section_beats(sections: &TempoSections, length: impl Fn(f64) -> f64) -> Vec<SectionBeats> {
    let mut beats: Vec<SectionBeats> = sections
        .as_slice()
        .iter()
        .map(|section| SectionBeats {
            bar_start: section.bar_start.0,
            length: length(quarter_seconds(section.bpm)),
            first: i64::MIN,
            end: i64::MAX,
            shift: 0,
        })
        .collect();
    choose_beats(&mut beats, sections);
    beats
}

/// 区切りごとに、格子に入る拍の範囲を決める。 後ろの区切りから順に、区切りの範囲の拍のうち、後ろに残っている
/// 最初の拍まで半拍未満のものを除く。 細かさの線では、拍を線と読み替え、線の間隔の半分未満のものを除く。
fn choose_beats(beats: &mut [SectionBeats], sections: &TempoSections) {
    let mut next_start = None;
    let mut next_first_time = None;
    for (section, source) in beats.iter_mut().zip(sections.as_slice()).rev() {
        // 区切りの範囲は、両端とも 1 µs 前までを同じ時刻とみなす
        let index_from = |section: &SectionBeats, time: Seconds| {
            first_index(|index| section.time(index) >= time.0 - SAME_TIME_SECONDS)
        };
        if let Some(start) = source.start {
            section.first = index_from(section, start);
        }
        if let Some(start) = next_start {
            section.end = index_from(section, start);
        }
        if let Some(next) = next_first_time {
            let shortest = section.length / 2.0 - SAME_TIME_SECONDS;
            let too_close = first_index(|index| next - section.time(index) < shortest);
            section.end = section.end.min(too_close);
        }
        section.end = section.end.max(section.first);
        // 残る拍がない区切りは飛ばし、その先の最初の拍と比べる
        if section.first < section.end {
            next_first_time = Some(section.time(section.first));
        }
        next_start = source.start;
    }
}

/// 残った小節の頭を通しで数え、起点を含む区切りの半拍前以降で最初のものを 1 にする。
fn number_bars(beats: &mut [SectionBeats], sections: &TempoSections, beats_per_bar: i64) {
    // まず、並びの順に通しの番号を振る
    let mut next_number = None;
    for section in beats
        .iter_mut()
        .filter(|section| section.first < section.end)
    {
        let first_bar = i128::from(bar_at_or_after(section.first, beats_per_bar));
        let end_bar = i128::from(bar_at_or_after(section.end, beats_per_bar));
        section.shift = next_number.map_or(0, |next| next - first_bar);
        next_number = Some(end_bar + section.shift);
    }
    let half_beat = beats[sections.index_at(Seconds(0.0))].length / 2.0;
    let threshold = -half_beat - SAME_TIME_SECONDS;
    let number_one = beats.iter().find_map(|section| {
        let from = first_index(|index| section.time(index) >= threshold).max(section.first);
        let bar = bar_at_or_after(from, beats_per_bar);
        (bar < bar_at_or_after(section.end, beats_per_bar)).then(|| i128::from(bar) + section.shift)
    });
    if let Some(number_one) = number_one {
        for section in beats {
            section.shift += 1 - number_one;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TempoSection;
    use crate::analysis::fixtures;

    /// 1/48000 秒。
    const FRAME: f64 = 1.0 / 48000.0;

    /// 拍の (出力時刻の秒, 小節番号, 拍の番号)。
    type Expected = (f64, Option<u32>, u32);

    fn section(start: Option<f64>, bpm: f64, bar_start: f64) -> TempoSection {
        TempoSection {
            start: start.map(Seconds),
            bpm,
            bar_start: Seconds(bar_start),
            on_detected_beats: false,
        }
    }

    fn sections(list: &[TempoSection]) -> TempoSections {
        fixtures::expect_some(TempoSections::new(list.to_vec()), "区切りの条件を満たす")
    }

    fn grid_with(list: &[TempoSection], origin: f64, time_signature: TimeSignature) -> Grid {
        Grid::new(&sections(list), Seconds(origin), time_signature)
    }

    /// 起点 0 秒、4/4 の格子。
    fn grid(list: &[TempoSection]) -> Grid {
        grid_with(list, 0.0, TimeSignature::FourFour)
    }

    fn range(start: f64, end: f64) -> Range<Seconds> {
        Seconds(start)..Seconds(end)
    }

    fn position(bar: Option<u32>, beat: u32) -> GridPosition {
        GridPosition { bar, beat }
    }

    #[track_caller]
    fn assert_beats(actual: &[GridBeat], expected: &[Expected]) {
        let listed: Vec<Expected> = actual
            .iter()
            .map(|beat| (beat.at.0, beat.bar, beat.beat))
            .collect();
        let same = listed.len() == expected.len()
            && listed
                .iter()
                .zip(expected)
                .all(|(a, e)| (a.0 - e.0).abs() < 1e-9 && a.1 == e.1 && a.2 == e.2);
        assert!(same, "actual   {listed:?}\nexpected {expected:?}");
    }

    /// 範囲の拍の列を確かめ、各拍の時刻と、次の拍の 1 フレーム前の `position_at` が、その拍と一致することを確かめる。
    #[track_caller]
    fn assert_grid(grid: &Grid, start: f64, end: f64, expected: &[Expected]) {
        let beats = grid.beats_in(range(start, end));
        assert_beats(&beats, expected);
        for (index, beat) in beats.iter().enumerate() {
            let here = position(beat.bar, beat.beat);
            assert_eq!(grid.position_at(beat.at), here, "at {}", beat.at.0);
            if let Some(next) = beats.get(index + 1) {
                let before = Seconds(next.at.0 - FRAME);
                assert_eq!(grid.position_at(before), here, "before {}", next.at.0);
            }
        }
    }

    /// 線の (出力時刻の秒, 区切り, 番号)。
    type ExpectedLine = (f64, usize, i64);

    #[track_caller]
    fn assert_lines(actual: &[ResolutionLine], expected: &[ExpectedLine]) {
        let listed: Vec<ExpectedLine> = actual
            .iter()
            .map(|line| (line.at.0, line.section, line.index))
            .collect();
        let same = listed.len() == expected.len()
            && listed
                .iter()
                .zip(expected)
                .all(|(a, e)| (a.0 - e.0).abs() < 1e-9 && a.1 == e.1 && a.2 == e.2);
        assert!(same, "actual   {listed:?}\nexpected {expected:?}");
    }

    #[test]
    fn h1_the_resolutions_and_their_lines_per_quarter() {
        assert_eq!(
            BeatResolution::ALL,
            [
                BeatResolution::Auto,
                BeatResolution::Quarter,
                BeatResolution::Eighth,
                BeatResolution::EighthTriplet,
                BeatResolution::Sixteenth,
                BeatResolution::SixteenthTriplet,
            ]
        );
        assert_eq!(
            BeatResolution::ALL.map(BeatResolution::lines_per_quarter),
            [4, 1, 2, 3, 4, 6]
        );
        assert_eq!(BeatResolution::default(), BeatResolution::Auto);
    }

    #[test]
    fn h1_every_time_signature_and_resolution_has_evenly_spaced_lines() {
        let cases: [(BeatResolution, &[f64]); 5] = [
            (BeatResolution::Quarter, &[0.0, 0.5]),
            (BeatResolution::Eighth, &[0.0, 0.25, 0.5, 0.75]),
            (
                BeatResolution::EighthTriplet,
                &[0.0, 1.0 / 6.0, 2.0 / 6.0, 3.0 / 6.0, 4.0 / 6.0, 5.0 / 6.0],
            ),
            (
                BeatResolution::Sixteenth,
                &[0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875],
            ),
            (
                BeatResolution::SixteenthTriplet,
                &[
                    0.0,
                    1.0 / 12.0,
                    2.0 / 12.0,
                    3.0 / 12.0,
                    4.0 / 12.0,
                    5.0 / 12.0,
                    6.0 / 12.0,
                    7.0 / 12.0,
                    8.0 / 12.0,
                    9.0 / 12.0,
                    10.0 / 12.0,
                    11.0 / 12.0,
                ],
            ),
        ];
        for time_signature in TimeSignature::ALL {
            let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, time_signature);
            for (resolution, times) in cases {
                let expected: Vec<ExpectedLine> = times
                    .iter()
                    .zip(0..)
                    .map(|(&at, index)| (at, 0, index))
                    .collect();
                assert_lines(&grid.lines_in(range(0.0, 1.0), resolution), &expected);
            }
            assert_eq!(
                grid.lines_in(range(0.0, 1.0), BeatResolution::Auto),
                grid.lines_in(range(0.0, 1.0), BeatResolution::Sixteenth)
            );
        }
    }

    #[test]
    fn h1_the_bar_heads_are_always_lines() {
        // (拍子, 2 小節目と 3 小節目の頭の秒)
        for (time_signature, heads) in [
            (TimeSignature::TwoFour, [1.0, 2.0]),
            (TimeSignature::ThreeFour, [1.5, 3.0]),
            (TimeSignature::FourFour, [2.0, 4.0]),
            (TimeSignature::FiveFour, [2.5, 5.0]),
            (TimeSignature::SixEight, [1.5, 3.0]),
        ] {
            let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, time_signature);
            for resolution in BeatResolution::ALL {
                for head in heads {
                    let times: Vec<f64> = grid
                        .lines_in(range(head - 0.01, head + 0.01), resolution)
                        .iter()
                        .map(|line| line.at.0)
                        .collect();
                    assert!(
                        times.len() == 1 && (times[0] - head).abs() < 1e-9,
                        "{time_signature:?} {resolution:?} {head}: {times:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn h1_the_line_range_includes_its_start_and_excludes_its_end() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        let lines = |start: f64, end: f64| grid.lines_in(range(start, end), BeatResolution::Eighth);
        assert_lines(&lines(0.25, 0.75), &[(0.25, 0, 1), (0.5, 0, 2)]);
        assert_lines(
            &lines(0.25 + 1e-9, 0.75 + 1e-9),
            &[(0.5, 0, 2), (0.75, 0, 3)],
        );
        assert_lines(&lines(0.5, 0.5), &[]);
        assert_lines(&lines(0.75, 0.25), &[]);
    }

    #[test]
    fn u1_the_snap_units_and_their_lines_per_quarter() {
        assert_eq!(
            SnapUnit::ALL,
            [
                SnapUnit::Quarter,
                SnapUnit::Eighth,
                SnapUnit::EighthTriplet,
                SnapUnit::Sixteenth,
                SnapUnit::SixteenthTriplet,
                SnapUnit::ThirtySecond,
            ]
        );
        assert_eq!(
            SnapUnit::ALL.map(SnapUnit::lines_per_quarter),
            [1, 2, 3, 4, 6, 8]
        );
        assert_eq!(SnapUnit::default(), SnapUnit::Sixteenth);
    }

    #[test]
    fn u1_the_32nd_lines_are_every_16th_of_a_second_at_120_bpm() {
        for time_signature in TimeSignature::ALL {
            let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, time_signature);
            assert_lines(
                &grid.snap_lines_in(range(0.0, 0.25), SnapUnit::ThirtySecond),
                &[(0.0, 0, 0), (0.0625, 0, 1), (0.125, 0, 2), (0.1875, 0, 3)],
            );
        }
    }

    #[test]
    fn u1_the_bar_heads_are_always_32nd_lines() {
        // (拍子, 2 小節目と 3 小節目の頭の秒)
        for (time_signature, heads) in [
            (TimeSignature::TwoFour, [1.0, 2.0]),
            (TimeSignature::ThreeFour, [1.5, 3.0]),
            (TimeSignature::FourFour, [2.0, 4.0]),
            (TimeSignature::FiveFour, [2.5, 5.0]),
            (TimeSignature::SixEight, [1.5, 3.0]),
        ] {
            let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, time_signature);
            for head in heads {
                let times: Vec<f64> = grid
                    .snap_lines_in(range(head - 0.01, head + 0.01), SnapUnit::ThirtySecond)
                    .iter()
                    .map(|line| line.at.0)
                    .collect();
                assert!(
                    times.len() == 1 && (times[0] - head).abs() < 1e-9,
                    "{time_signature:?} {head}: {times:?}"
                );
            }
        }
    }

    #[test]
    fn u1_a_32nd_line_half_an_interval_before_the_next_section_stays() {
        let lines = |bar_start: f64| {
            grid(&[
                section(None, 120.0, 0.0),
                section(Some(2.01), 120.0, bar_start),
            ])
            .snap_lines_in(range(1.9, 2.05), SnapUnit::ThirtySecond)
        };
        // 32 分の線の間隔は 0.0625 秒で、半分は 0.03125 秒
        assert_lines(
            &lines(2.03125),
            &[(1.9375, 0, 31), (2.0, 0, 32), (2.03125, 1, 0)],
        );
        assert_lines(&lines(2.031), &[(1.9375, 0, 31), (2.031, 1, 0)]);
    }

    #[test]
    fn u1_the_other_units_have_the_same_lines_as_the_resolutions() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        let cases: [(SnapUnit, &[f64]); 5] = [
            (SnapUnit::Quarter, &[0.0, 0.5]),
            (SnapUnit::Eighth, &[0.0, 0.25, 0.5, 0.75]),
            (
                SnapUnit::EighthTriplet,
                &[0.0, 1.0 / 6.0, 2.0 / 6.0, 3.0 / 6.0, 4.0 / 6.0, 5.0 / 6.0],
            ),
            (
                SnapUnit::Sixteenth,
                &[0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875],
            ),
            (
                SnapUnit::SixteenthTriplet,
                &[
                    0.0,
                    1.0 / 12.0,
                    2.0 / 12.0,
                    3.0 / 12.0,
                    4.0 / 12.0,
                    5.0 / 12.0,
                    6.0 / 12.0,
                    7.0 / 12.0,
                    8.0 / 12.0,
                    9.0 / 12.0,
                    10.0 / 12.0,
                    11.0 / 12.0,
                ],
            ),
        ];
        for (unit, times) in cases {
            let expected: Vec<ExpectedLine> = times
                .iter()
                .zip(0..)
                .map(|(&at, index)| (at, 0, index))
                .collect();
            assert_lines(&grid.snap_lines_in(range(0.0, 1.0), unit), &expected);
        }
    }

    #[test]
    fn h2_each_section_has_lines_from_its_own_bpm_and_bar_start() {
        assert_lines(
            &grid(&b3_sections()).lines_in(range(8.0, 10.5), BeatResolution::Eighth),
            &[
                (8.0, 0, 32),
                (8.25, 0, 33),
                (8.5, 0, 34),
                (8.75, 0, 35),
                (9.0, 1, 0),
                (9.5, 1, 1),
                (10.0, 1, 2),
            ],
        );
        // 小節の頭が区切りの始まりより後ろなら、その前の線の番号は負
        let later_head = grid(&[section(None, 120.0, 0.0), section(Some(9.0), 60.0, 10.25)]);
        assert_lines(
            &later_head.lines_in(range(8.75, 10.5), BeatResolution::Eighth),
            &[(8.75, 0, 35), (9.25, 1, -2), (9.75, 1, -1), (10.25, 1, 0)],
        );
    }

    #[test]
    fn h2_a_line_half_an_interval_before_the_next_section_stays() {
        let lines = |resolution: BeatResolution, start: f64, from: f64, to: f64| {
            grid(&[section(None, 120.0, 0.0), section(Some(start), 60.0, start)])
                .lines_in(range(from, to), resolution)
        };
        // 4 分の線の間隔は 0.5 秒で、半分は 0.25 秒
        assert_lines(
            &lines(BeatResolution::Quarter, 9.25, 8.5, 9.5),
            &[(8.5, 0, 17), (9.0, 0, 18), (9.25, 1, 0)],
        );
        assert_lines(
            &lines(BeatResolution::Quarter, 9.25 - FRAME, 8.5, 9.5),
            &[(8.5, 0, 17), (9.25 - FRAME, 1, 0)],
        );
        // 16 分の線の間隔は 0.125 秒で、半分は 0.0625 秒
        assert_lines(
            &lines(BeatResolution::Sixteenth, 9.0625, 8.875, 9.1),
            &[(8.875, 0, 71), (9.0, 0, 72), (9.0625, 1, 0)],
        );
        assert_lines(
            &lines(BeatResolution::Sixteenth, 9.0625 - FRAME, 8.875, 9.1),
            &[(8.875, 0, 71), (9.0625 - FRAME, 1, 0)],
        );
    }

    #[test]
    fn h2_the_first_section_has_lines_before_its_bar_start() {
        assert_lines(
            &grid(&[section(None, 120.0, 4.0)]).lines_in(range(-1.0, 1.0), BeatResolution::Quarter),
            &[(-1.0, 0, -10), (-0.5, 0, -9), (0.0, 0, -8), (0.5, 0, -7)],
        );
    }

    #[test]
    fn h2_around_takes_lines_from_both_sides_of_a_section_start() {
        let lines = grid(&b3_sections()).resolution_lines(BeatResolution::Eighth);
        assert_lines(
            &lines.around(Seconds(9.0 - FRAME), 4),
            &[
                (8.0, 0, 32),
                (8.25, 0, 33),
                (8.5, 0, 34),
                (8.75, 0, 35),
                (9.0, 1, 0),
                (9.5, 1, 1),
                (10.0, 1, 2),
                (10.5, 1, 3),
            ],
        );
        for at in [9.0, 9.0 + FRAME] {
            assert_lines(
                &lines.around(Seconds(at), 4),
                &[
                    (8.25, 0, 33),
                    (8.5, 0, 34),
                    (8.75, 0, 35),
                    (9.0, 1, 0),
                    (9.5, 1, 1),
                    (10.0, 1, 2),
                    (10.5, 1, 3),
                    (11.0, 1, 4),
                ],
            );
        }
        // 時刻ちょうどの線は、前の側
        assert_lines(
            &lines.around(Seconds(8.75), 1),
            &[(8.75, 0, 35), (9.0, 1, 0)],
        );
        assert_lines(&lines.around(Seconds(9.0), 0), &[]);
        // 時刻は出力時刻
        let moved = grid_with(&b3_sections(), 10.0, TimeSignature::FourFour)
            .resolution_lines(BeatResolution::Eighth);
        assert_lines(
            &moved.around(Seconds(19.0), 1),
            &[(19.0, 1, 0), (19.5, 1, 1)],
        );
    }

    #[test]
    fn h2_around_passes_over_sections_without_lines() {
        // 6 BPM の 2 つの区切りの 4 分の線は 9.0 と 19.0 で、どちらの範囲にもない
        let lines = grid(&[
            section(None, 120.0, 0.0),
            section(Some(9.1), 6.0, 9.0),
            section(Some(9.2), 6.0, 9.0),
            section(Some(9.3), 120.0, 9.3),
        ])
        .resolution_lines(BeatResolution::Quarter);
        assert_lines(&lines.lines_in(range(9.1, 9.3)), &[]);
        assert_lines(
            &lines.around(Seconds(9.15), 4),
            &[
                (7.5, 0, 15),
                (8.0, 0, 16),
                (8.5, 0, 17),
                (9.0, 0, 18),
                (9.3, 3, 0),
                (9.8, 3, 1),
                (10.3, 3, 2),
                (10.8, 3, 3),
            ],
        );
        assert_lines(
            &lines.around(Seconds(8.6), 4),
            &[
                (7.0, 0, 14),
                (7.5, 0, 15),
                (8.0, 0, 16),
                (8.5, 0, 17),
                (9.0, 0, 18),
                (9.3, 3, 0),
                (9.8, 3, 1),
                (10.3, 3, 2),
            ],
        );
        assert_lines(
            &lines.around(Seconds(9.5), 4),
            &[
                (8.0, 0, 16),
                (8.5, 0, 17),
                (9.0, 0, 18),
                (9.3, 3, 0),
                (9.8, 3, 1),
                (10.3, 3, 2),
                (10.8, 3, 3),
                (11.3, 3, 4),
            ],
        );
    }

    #[test]
    fn h2_around_answers_at_once_next_to_an_extreme_bpm() {
        let fast_then_slow = grid(&[section(None, 1e300, 0.0), section(Some(9.0), 1e-300, 9.0)]);
        let slow_then_fast = grid(&[section(None, 1e-300, 0.0), section(Some(9.0), 1e300, 9.0)]);
        // 4 分の線の間隔は、収めた 1 ms と 1e12 秒
        assert_lines(
            &fast_then_slow
                .resolution_lines(BeatResolution::Quarter)
                .around(Seconds(9.0), 4),
            &[
                (8.997, 0, 8997),
                (8.998, 0, 8998),
                (8.999, 0, 8999),
                (9.0, 1, 0),
                (1_000_000_000_009.0, 1, 1),
                (2_000_000_000_009.0, 1, 2),
                (3_000_000_000_009.0, 1, 3),
                (4_000_000_000_009.0, 1, 4),
            ],
        );
        assert_lines(
            &slow_then_fast
                .resolution_lines(BeatResolution::Quarter)
                .around(Seconds(9.0), 4),
            &[
                (-3_000_000_000_000.0, 0, -3),
                (-2_000_000_000_000.0, 0, -2),
                (-1_000_000_000_000.0, 0, -1),
                (9.0, 1, 0),
                (9.001, 1, 1),
                (9.002, 1, 2),
                (9.003, 1, 3),
                (9.004, 1, 4),
            ],
        );
        for grid in [fast_then_slow, slow_then_fast] {
            for resolution in BeatResolution::ALL {
                let lines = grid.resolution_lines(resolution);
                for at in [0.0, 9.0 - FRAME, 9.0, 100.0] {
                    let around = lines.around(Seconds(at), 4);
                    assert_eq!(around.len(), 8, "{resolution:?} {at}");
                    assert!(
                        around.windows(2).all(|pair| pair[0].at <= pair[1].at),
                        "{resolution:?} {at}: {around:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn time_signature_beats_per_bar_and_beat_note() {
        assert_eq!(
            TimeSignature::ALL.map(TimeSignature::beats_per_bar),
            [2, 3, 4, 5, 6]
        );
        assert_eq!(
            TimeSignature::ALL.map(TimeSignature::beat_note),
            [4, 4, 4, 4, 8]
        );
    }

    #[test]
    fn index_at_takes_the_start_and_the_microsecond_before_it() {
        let list = sections(&[
            section(None, 120.0, 0.0),
            section(Some(9.0), 60.0, 9.0),
            section(Some(20.0), 90.0, 20.0),
        ]);
        assert_eq!(list.index_at(Seconds(-100.0)), 0);
        assert_eq!(list.index_at(Seconds(9.0 - 2e-6)), 0);
        assert_eq!(list.index_at(Seconds(9.0 - 5e-7)), 1);
        assert_eq!(list.index_at(Seconds(9.0)), 1);
        assert_eq!(list.index_at(Seconds(20.0)), 2);
        assert_eq!(list.index_at(Seconds(1000.0)), 2);
    }

    #[test]
    fn b1_two_four() {
        let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, TimeSignature::TwoFour);
        assert_grid(
            &grid,
            0.0,
            3.0,
            &[
                (0.0, Some(1), 1),
                (0.5, Some(1), 2),
                (1.0, Some(2), 1),
                (1.5, Some(2), 2),
                (2.0, Some(3), 1),
                (2.5, Some(3), 2),
            ],
        );
        assert_eq!(grid.beat_seconds(0), 0.5);
        assert_eq!(grid.bar_seconds(0), 1.0);
        assert_eq!(grid.quarter_at(Seconds(1.2)), Seconds(0.5));
    }

    #[test]
    fn b1_three_four() {
        let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, TimeSignature::ThreeFour);
        assert_grid(
            &grid,
            0.0,
            3.0,
            &[
                (0.0, Some(1), 1),
                (0.5, Some(1), 2),
                (1.0, Some(1), 3),
                (1.5, Some(2), 1),
                (2.0, Some(2), 2),
                (2.5, Some(2), 3),
            ],
        );
        assert_eq!(grid.beat_seconds(0), 0.5);
        assert_eq!(grid.bar_seconds(0), 1.5);
        assert_eq!(grid.quarter_at(Seconds(1.2)), Seconds(0.5));
    }

    #[test]
    fn b1_four_four() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        assert_grid(
            &grid,
            0.0,
            3.0,
            &[
                (0.0, Some(1), 1),
                (0.5, Some(1), 2),
                (1.0, Some(1), 3),
                (1.5, Some(1), 4),
                (2.0, Some(2), 1),
                (2.5, Some(2), 2),
            ],
        );
        assert_eq!(grid.beat_seconds(0), 0.5);
        assert_eq!(grid.bar_seconds(0), 2.0);
        assert_eq!(grid.quarter_at(Seconds(1.2)), Seconds(0.5));
        assert_eq!(grid.bpm_at(Seconds(1.2)), 120.0);
    }

    #[test]
    fn b1_five_four() {
        let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, TimeSignature::FiveFour);
        assert_grid(
            &grid,
            0.0,
            3.0,
            &[
                (0.0, Some(1), 1),
                (0.5, Some(1), 2),
                (1.0, Some(1), 3),
                (1.5, Some(1), 4),
                (2.0, Some(1), 5),
                (2.5, Some(2), 1),
            ],
        );
        assert_eq!(grid.beat_seconds(0), 0.5);
        assert_eq!(grid.bar_seconds(0), 2.5);
        assert_eq!(grid.quarter_at(Seconds(1.2)), Seconds(0.5));
    }

    #[test]
    fn b1_six_eight_has_six_eighth_notes_in_a_bar() {
        let grid = grid_with(&[section(None, 120.0, 0.0)], 0.0, TimeSignature::SixEight);
        assert_grid(
            &grid,
            0.0,
            3.0,
            &[
                (0.0, Some(1), 1),
                (0.25, Some(1), 2),
                (0.5, Some(1), 3),
                (0.75, Some(1), 4),
                (1.0, Some(1), 5),
                (1.25, Some(1), 6),
                (1.5, Some(2), 1),
                (1.75, Some(2), 2),
                (2.0, Some(2), 3),
                (2.25, Some(2), 4),
                (2.5, Some(2), 5),
                (2.75, Some(2), 6),
            ],
        );
        assert_eq!(grid.beat_seconds(0), 0.25);
        assert_eq!(grid.bar_seconds(0), 1.5);
        assert_eq!(grid.quarter_at(Seconds(1.2)), Seconds(0.5));
    }

    #[test]
    fn b1_the_quarter_note_of_90_bpm_is_two_thirds_of_a_second() {
        let grid = grid(&[section(None, 90.0, 0.0)]);
        let quarter = grid.quarter_at(Seconds(0.0)).0;
        assert!((quarter - 2.0 / 3.0).abs() < 1e-12, "{quarter}");
    }

    #[test]
    fn the_range_includes_its_start_and_excludes_its_end() {
        let grid = grid(&[section(None, 120.0, 0.0)]);
        assert_beats(
            &grid.beats_in(range(0.5, 1.5)),
            &[(0.5, Some(1), 2), (1.0, Some(1), 3)],
        );
        assert_beats(
            &grid.beats_in(range(0.5 + 1e-9, 1.5 + 1e-9)),
            &[(1.0, Some(1), 3), (1.5, Some(1), 4)],
        );
        assert_beats(&grid.beats_in(range(1.0, 1.0)), &[]);
        assert_beats(&grid.beats_in(range(2.0, 1.0)), &[]);
    }

    #[test]
    fn b2_the_bar_head_half_a_beat_before_the_origin_is_bar_one() {
        let grid = grid(&[section(None, 120.0, -0.25)]);
        assert_grid(
            &grid,
            -2.0,
            2.5,
            &[
                (-1.75, None, 2),
                (-1.25, None, 3),
                (-0.75, None, 4),
                (-0.25, Some(1), 1),
                (0.25, Some(1), 2),
                (0.75, Some(1), 3),
                (1.25, Some(1), 4),
                (1.75, Some(2), 1),
                (2.25, Some(2), 2),
            ],
        );
        assert_eq!(grid.position_at(Seconds(-2.25)), position(None, 1));
    }

    #[test]
    fn b2_a_bar_head_further_before_the_origin_has_no_number() {
        let grid = grid(&[section(None, 120.0, -0.26)]);
        assert_grid(
            &grid,
            -1.0,
            3.0,
            &[
                (-0.76, None, 4),
                (-0.26, None, 1),
                (0.24, None, 2),
                (0.74, None, 3),
                (1.24, None, 4),
                (1.74, Some(1), 1),
                (2.24, Some(1), 2),
                (2.74, Some(1), 3),
            ],
        );
    }

    #[test]
    fn b2_the_half_beat_before_the_origin_allows_one_microsecond() {
        let within = grid(&[section(None, 120.0, -0.250_000_5)]);
        assert_eq!(within.position_at(Seconds(-0.25)), position(Some(1), 1));
        let beyond = grid(&[section(None, 120.0, -0.250_002)]);
        assert_eq!(beyond.position_at(Seconds(-0.25)), position(None, 1));
        // 6/8 の拍は 8 分音符
        let eighth = |bar_start| {
            grid_with(
                &[section(None, 120.0, bar_start)],
                0.0,
                TimeSignature::SixEight,
            )
        };
        assert_eq!(
            eighth(-0.125).position_at(Seconds(-0.125)),
            position(Some(1), 1)
        );
        assert_eq!(
            eighth(-0.126).position_at(Seconds(-0.126)),
            position(None, 1)
        );
    }

    #[test]
    fn b2_the_numbers_count_from_the_origin() {
        let at_the_edge = grid_with(
            &[section(None, 120.0, -0.25)],
            10.0,
            TimeSignature::FourFour,
        );
        assert_grid(
            &at_the_edge,
            9.0,
            10.5,
            &[(9.25, None, 4), (9.75, Some(1), 1), (10.25, Some(1), 2)],
        );
        let before = grid_with(
            &[section(None, 120.0, -0.26)],
            10.0,
            TimeSignature::FourFour,
        );
        assert_eq!(before.position_at(Seconds(9.74)), position(None, 1));
        assert_eq!(before.position_at(Seconds(11.74)), position(Some(1), 1));
    }

    #[test]
    fn b2_the_half_beat_is_that_of_the_section_at_the_origin() {
        // 起点を含むのは 2 つ目の区切り (60 BPM、半拍 0.5 秒)。 -0.4 の小節の頭は 1 つ目の区切り (半拍 0.25 秒) にある
        let grid = grid(&[section(None, 120.0, -0.4), section(Some(-0.1), 60.0, 2.0)]);
        assert_grid(
            &grid,
            -1.0,
            3.0,
            &[
                (-0.9, None, 4),
                (-0.4, Some(1), 1),
                (0.0, Some(1), 3),
                (1.0, Some(1), 4),
                (2.0, Some(2), 1),
            ],
        );
    }

    fn b3_sections() -> [TempoSection; 2] {
        [section(None, 120.0, 0.0), section(Some(9.0), 60.0, 9.0)]
    }

    #[test]
    fn b3_the_numbers_run_across_the_sections() {
        let grid = grid(&b3_sections());
        assert_grid(
            &grid,
            0.0,
            20.0,
            &[
                (0.0, Some(1), 1),
                (0.5, Some(1), 2),
                (1.0, Some(1), 3),
                (1.5, Some(1), 4),
                (2.0, Some(2), 1),
                (2.5, Some(2), 2),
                (3.0, Some(2), 3),
                (3.5, Some(2), 4),
                (4.0, Some(3), 1),
                (4.5, Some(3), 2),
                (5.0, Some(3), 3),
                (5.5, Some(3), 4),
                (6.0, Some(4), 1),
                (6.5, Some(4), 2),
                (7.0, Some(4), 3),
                (7.5, Some(4), 4),
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.0, Some(6), 1),
                (10.0, Some(6), 2),
                (11.0, Some(6), 3),
                (12.0, Some(6), 4),
                (13.0, Some(7), 1),
                (14.0, Some(7), 2),
                (15.0, Some(7), 3),
                (16.0, Some(7), 4),
                (17.0, Some(8), 1),
                (18.0, Some(8), 2),
                (19.0, Some(8), 3),
            ],
        );
    }

    #[test]
    fn b3_the_position_and_the_quarter_note_change_at_the_section_start() {
        let grid = grid(&b3_sections());
        let before = Seconds(9.0 - FRAME);
        assert_eq!(grid.position_at(Seconds(9.0)), position(Some(6), 1));
        assert_eq!(grid.position_at(before), position(Some(5), 2));
        assert_eq!(grid.quarter_at(Seconds(9.0)), Seconds(1.0));
        assert_eq!(grid.quarter_at(before), Seconds(0.5));
        assert_eq!(grid.bpm_at(Seconds(9.0)), 60.0);
        assert_eq!(grid.bpm_at(before), 120.0);
        // 起点が 10 秒なら、どれも 10 秒後ろ
        let moved = grid_with(&b3_sections(), 10.0, TimeSignature::FourFour);
        assert_eq!(moved.position_at(Seconds(19.0)), position(Some(6), 1));
        assert_eq!(
            moved.position_at(Seconds(19.0 - FRAME)),
            position(Some(5), 2)
        );
        assert_eq!(moved.quarter_at(Seconds(19.0)), Seconds(1.0));
        assert_eq!(moved.quarter_at(Seconds(19.0 - FRAME)), Seconds(0.5));
        assert_eq!(moved.bpm_at(Seconds(19.0 - FRAME)), 120.0);
    }

    #[test]
    fn b3_each_section_answers_for_its_own_beats() {
        let grid = grid(&b3_sections());
        assert_eq!(grid.section_count(), 2);
        assert_eq!(grid.beat_seconds(1), 1.0);
        assert_eq!(grid.bar_seconds(1), 4.0);
        assert_beats(
            &grid.section_beats_in(0, range(8.0, 11.0)),
            &[(8.0, Some(5), 1), (8.5, Some(5), 2)],
        );
        assert_beats(
            &grid.section_beats_in(1, range(8.0, 11.0)),
            &[(9.0, Some(6), 1), (10.0, Some(6), 2)],
        );
    }

    #[test]
    fn b3_a_beat_half_a_beat_before_the_next_section_stays() {
        let at = |start: f64| grid(&[section(None, 120.0, 0.0), section(Some(start), 60.0, start)]);
        assert_grid(
            &at(9.25),
            8.0,
            10.0,
            &[
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.0, Some(5), 3),
                (9.25, Some(6), 1),
            ],
        );
        assert_grid(
            &at(9.2499),
            8.0,
            10.0,
            &[(8.0, Some(5), 1), (8.5, Some(5), 2), (9.2499, Some(6), 1)],
        );
        // 1 µs の幅の中は、ちょうど半拍とみなす
        assert_grid(
            &at(9.249_999_5),
            8.0,
            10.0,
            &[
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.0, Some(5), 3),
                (9.249_999_5, Some(6), 1),
            ],
        );
    }

    #[test]
    fn b3_the_section_range_allows_one_microsecond_at_the_start() {
        let at = |start: f64| grid(&[section(None, 120.0, 0.0), section(Some(start), 60.0, 9.0)]);
        // 9.0 の拍は、始まりの 0.5 µs 前なら次の区切りのもの
        assert_grid(
            &at(9.000_000_5),
            8.0,
            10.0,
            &[(8.0, Some(5), 1), (8.5, Some(5), 2), (9.0, Some(6), 1)],
        );
        // 2 µs 前なら前の区切りのもの
        assert_grid(
            &at(9.000_002),
            8.0,
            11.0,
            &[
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.0, Some(5), 3),
                (10.0, Some(5), 2),
            ],
        );
    }

    #[test]
    fn b3_a_section_whose_beats_are_all_dropped_is_skipped() {
        // 6 BPM の区切りの拍は 9.1 の 1 つで、次の区切りに近すぎる
        let grid = grid(&[
            section(None, 120.0, 0.0),
            section(Some(9.1), 6.0, 9.1),
            section(Some(9.2), 120.0, 9.2),
        ]);
        assert_grid(
            &grid,
            8.0,
            11.5,
            &[
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.2, Some(6), 1),
                (9.7, Some(6), 2),
                (10.2, Some(6), 3),
                (10.7, Some(6), 4),
                (11.2, Some(7), 1),
            ],
        );
    }

    #[test]
    fn b3_a_section_with_no_beats_in_its_range_is_skipped() {
        // 6 BPM の区切りの拍は 9.0 と 19.0 で、範囲 [9.1, 9.2) にはない。 9.0 の拍は、その先の 9.2 の拍と比べて除く
        let grid = grid(&[
            section(None, 120.0, 0.0),
            section(Some(9.1), 6.0, 9.0),
            section(Some(9.2), 120.0, 9.2),
        ]);
        assert_grid(
            &grid,
            8.0,
            10.0,
            &[
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.2, Some(6), 1),
                (9.7, Some(6), 2),
            ],
        );
    }

    #[test]
    fn b3_a_section_starting_in_the_middle_of_a_bar_keeps_the_number() {
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(9.0), 60.0, 10.0)]);
        assert_grid(
            &grid,
            8.0,
            15.0,
            &[
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.0, Some(5), 4),
                (10.0, Some(6), 1),
                (11.0, Some(6), 2),
                (12.0, Some(6), 3),
                (13.0, Some(6), 4),
                (14.0, Some(7), 1),
            ],
        );
    }

    #[test]
    fn b3_a_section_without_a_bar_head_keeps_the_number() {
        let grid = grid(&[
            section(None, 120.0, 0.0),
            section(Some(9.0), 60.0, 10.0),
            section(Some(9.5), 120.0, 9.5),
        ]);
        assert_grid(
            &grid,
            8.0,
            10.5,
            &[
                (8.0, Some(5), 1),
                (8.5, Some(5), 2),
                (9.0, Some(5), 4),
                (9.5, Some(6), 1),
                (10.0, Some(6), 2),
            ],
        );
    }

    #[test]
    fn w2_the_first_section_is_labelled_bar_1() {
        // 起点より後ろの小節の頭 4.0 秒は小節 3 だが、最初の区切りの番号は 1
        let grid = grid(&[section(None, 120.0, 4.0)]);
        assert_eq!(grid.section_first_bar(0), 1);
    }

    #[test]
    fn w2_a_section_is_labelled_with_its_first_bar() {
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(8.0), 60.0, 8.0)]);
        assert_eq!(grid.section_at(Seconds(8.0)), 1);
        assert_eq!(grid.section_at(Seconds(8.0 - FRAME)), 0);
        // 1 小節 2 秒で 0 秒が小節 1 なので、8 秒は 1 + 8 / 2 = 小節 5
        assert_eq!(grid.section_first_bar(1), 5);
    }

    #[test]
    fn w2_a_section_is_labelled_with_its_first_bar_in_three_four() {
        let list = [section(None, 120.0, 0.0), section(Some(9.0), 60.0, 0.0)];
        let grid = grid_with(&list, 0.0, TimeSignature::ThreeFour);
        // 3/4 の 1 小節は 120 BPM で 1.5 秒なので、9 秒の小節の頭は 1 + 9 / 1.5 = 小節 7
        assert_eq!(grid.section_first_bar(1), 7);
    }

    #[test]
    fn w2_a_section_starting_inside_a_bar_uses_the_next_bar_head() {
        let grid = grid(&[section(None, 120.0, 0.0), section(Some(8.0), 60.0, 10.0)]);
        // 前の区切りの小節の頭は 0, 2, 4, 6 秒の小節 1〜4 なので、次の区切りの最初の小節の頭 10 秒は小節 5
        assert_beats(
            &grid.section_beats_in(1, range(10.0, 10.5)),
            &[(10.0, Some(5), 1)],
        );
        assert_eq!(grid.section_first_bar(1), 5);
    }

    #[test]
    fn w2_a_section_without_a_bar_head_uses_the_bar_at_its_start() {
        let list = [
            section(None, 120.0, 0.0),
            section(Some(9.0), 120.0, 8.5),
            section(Some(9.5), 120.0, 9.5),
        ];
        let at_zero = grid(&list);
        assert_beats(&at_zero.section_bars_in(1, range(0.0, 20.0), 1), &[]);
        // 1 小節 2 秒で 0 秒が小節 1 なので、小節 5 の頭は 8 秒で、9.0 秒はその小節の中
        assert_eq!(at_zero.section_first_bar(1), 5);
        // 番号は起点から数えるので、起点を 10 秒にしても同じ
        let moved = grid_with(&list, 10.0, TimeSignature::FourFour);
        assert_eq!(moved.section_first_bar(1), 5);
    }

    #[test]
    fn w2_a_section_without_any_number_is_labelled_bar_1() {
        let grid = grid(&[
            section(None, 120.0, -20.0),
            section(Some(-10.0), 120.0, -9.0),
            section(Some(-9.5), 120.0, 0.0),
        ]);
        assert_beats(&grid.section_bars_in(1, range(-20.0, 0.0), 1), &[]);
        assert_eq!(grid.position_at(Seconds(-10.0)).bar, None);
        // 始まりの位置が小節 1 より前で番号がないので、1
        assert_eq!(grid.section_first_bar(1), 1);
    }

    #[test]
    fn w2_a_section_whose_first_bar_head_has_no_number_is_labelled_bar_1() {
        let grid = grid(&[
            section(None, 120.0, -20.0),
            section(Some(-10.0), 120.0, -10.0),
            section(Some(-9.5), 120.0, 0.0),
        ]);
        // 0 秒が小節 1 なので、-10 秒の小節の頭は小節 1 より前で番号がない
        assert_beats(
            &grid.section_bars_in(1, range(-20.0, 0.0), 1),
            &[(-10.0, None, 1)],
        );
        assert_eq!(grid.section_first_bar(1), 1);
    }

    #[test]
    fn every_second_and_fourth_bar_count_from_bar_one_in_both_directions() {
        // 小節の頭は …、-7、-5、-3、-1 (番号なし)、1 (小節 1)、3、5、…
        let grid = grid(&[section(None, 120.0, 5.0)]);
        assert_beats(
            &grid.section_bars_in(0, range(-7.0, 15.0), 1),
            &[
                (-7.0, None, 1),
                (-5.0, None, 1),
                (-3.0, None, 1),
                (-1.0, None, 1),
                (1.0, Some(1), 1),
                (3.0, Some(2), 1),
                (5.0, Some(3), 1),
                (7.0, Some(4), 1),
                (9.0, Some(5), 1),
                (11.0, Some(6), 1),
                (13.0, Some(7), 1),
            ],
        );
        assert_beats(
            &grid.section_bars_in(0, range(-7.0, 15.0), 2),
            &[
                (-7.0, None, 1),
                (-3.0, None, 1),
                (1.0, Some(1), 1),
                (5.0, Some(3), 1),
                (9.0, Some(5), 1),
                (13.0, Some(7), 1),
            ],
        );
        assert_beats(
            &grid.section_bars_in(0, range(-7.0, 15.0), 4),
            &[(-7.0, None, 1), (1.0, Some(1), 1), (9.0, Some(5), 1)],
        );
        // 範囲の始まりは含み、終わりは含まない
        assert_beats(
            &grid.section_bars_in(0, range(1.0, 9.0), 4),
            &[(1.0, Some(1), 1)],
        );
        assert_beats(
            &grid.section_bars_in(0, range(1.0 + 1e-9, 9.0 + 1e-9), 4),
            &[(9.0, Some(5), 1)],
        );
    }

    #[test]
    fn every_counts_the_numbers_across_the_sections() {
        let grid = grid(&b3_sections());
        assert_beats(
            &grid.section_bars_in(0, range(0.0, 20.0), 2),
            &[(0.0, Some(1), 1), (4.0, Some(3), 1), (8.0, Some(5), 1)],
        );
        assert_beats(
            &grid.section_bars_in(1, range(0.0, 25.0), 2),
            &[(13.0, Some(7), 1), (21.0, Some(9), 1)],
        );
    }

    #[test]
    fn extreme_bpm_answers_at_once_with_a_bounded_number_of_lines() {
        let fast = grid(&[section(None, 1e300, 0.0)]);
        assert_beats(
            &fast.section_bars_in(0, range(0.0, 1.0), 1 << 40),
            &[(0.0, Some(1), 1)],
        );
        assert!(fast.beats_in(range(0.0, 1.0)).len() <= 1000);
        assert!(fast.section_bars_in(0, range(0.0, 1.0), 1).len() <= 1000);
        assert_eq!(fast.position_at(Seconds(0.0)), position(Some(1), 1));

        let slow = grid(&[section(None, f64::MIN_POSITIVE, 0.0)]);
        assert_beats(
            &slow.section_bars_in(0, range(0.0, 1.0), 1 << 40),
            &[(0.0, Some(1), 1)],
        );
        assert!(slow.beat_seconds(0).is_finite() && slow.bar_seconds(0).is_finite());
        assert_eq!(slow.position_at(Seconds(0.0)), position(Some(1), 1));
    }

    #[test]
    fn the_quarter_note_is_kept_within_1_ms_and_1e12_seconds() {
        let quarter = |bpm: f64| grid(&[section(None, bpm, 0.0)]).beat_seconds(0);
        assert!((quarter(400.0) - 0.15).abs() < 1e-12, "{}", quarter(400.0));
        assert!((quarter(20.0) - 3.0).abs() < 1e-12, "{}", quarter(20.0));
        // 下限の 1 ms。 60000 BPM がちょうどで、それより速ければ 1 ms のまま
        let just_slower = quarter(59999.0);
        assert!(
            (just_slower - 0.001_000_016_666_944_449).abs() < 1e-15,
            "{just_slower}"
        );
        assert_eq!(quarter(60000.0), 0.001);
        assert_eq!(quarter(60001.0), 0.001);
        // 上限の 1e12 秒
        let just_faster = quarter(1e-10);
        assert!((just_faster - 6e11).abs() < 1.0, "{just_faster}");
        assert_eq!(quarter(5e-11), 1e12);
    }

    #[test]
    fn extreme_times_and_bar_starts_do_not_panic() {
        let plain = grid(&[section(None, 120.0, 0.0)]);
        // 番号は u32 の上限で止まる
        assert_eq!(plain.position_at(Seconds(1e18)).bar, Some(u32::MAX));
        assert_eq!(plain.position_at(Seconds(-1e18)).bar, None);
        for at in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300] {
            let _ = plain.position_at(Seconds(at));
        }
        for bar_start in [1e300, -1e300] {
            let far = grid(&[section(None, 120.0, bar_start)]);
            let _ = far.position_at(Seconds(0.0));
            assert_beats(&far.section_bars_in(0, range(0.0, 1.0), 1 << 40), &[]);
            assert_beats(&far.beats_in(range(0.0, 1.0)), &[]);
        }
        let mixed = grid(&[
            section(None, f64::MIN_POSITIVE, 1e300),
            section(Some(0.5), 1e300, -1e300),
            section(Some(1e300), 120.0, 1e300),
        ]);
        let _ = mixed.position_at(Seconds(0.0));
        let _ = mixed.position_at(Seconds(0.75));
        for index in 0..mixed.section_count() {
            let _ = mixed.section_bars_in(index, range(0.0, 1.0), u64::MAX);
        }
    }
}
