//! 配置の材料。 design doc `### 言葉の定義` の値を、音符と間ごとに求める。

use crate::{AnalysisFrames, FrameClass, Note, SourceFrame, SourceRange};

use super::params::Lengths;
use super::voiced_consonant::voiced_consonant;

/// 音符の配置の材料。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NoteLayout {
    /// 元音源時刻の範囲 (音源の長さで切ったもの)。
    pub src: SourceRange,
    /// 出だしの終わり。
    pub onset_end: SourceFrame,
    /// 母音の伸ばし部分 (出だしより後ろの有声の続き)。
    pub voiced_parts: Vec<SourceRange>,
    /// 最短の長さ。
    pub min_len: u64,
    /// 残す母音の長さ (K)。 最短の長さを求めるときと同じ値で、伸ばし部分の数より短くしない。
    pub vowel_keep: u64,
    /// 後ろの境の有声の子音とみなす部分のうち、母音の伸ばし部分にある長さ (C)。 見つからなければ 0。
    /// 有声の子音は声の途切れをまたがないので、最後の伸ばし部分に収まる (C は最後の伸ばし部分の長さ以下)。
    pub voiced_consonant_len: u64,
}

impl NoteLayout {
    /// 伸ばし部分があるか。
    pub(crate) fn stretchable(&self) -> bool {
        !self.voiced_parts.is_empty()
    }

    /// 母音の伸ばし部分の、もとの長さの合計 (有声の子音を含む)。
    pub(crate) fn vowel_len(&self) -> u64 {
        self.voiced_parts
            .iter()
            .fold(0u64, |total, part| total.saturating_add(len_of(*part)))
    }
}

/// 間の配置の材料。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GapLayout {
    /// 間の範囲。 くっついていれば空。
    pub src: SourceRange,
    /// 音符の直後の部分。
    pub after_note: Option<SourceRange>,
    /// 直前の子音とみなす部分。
    pub consonant: Option<SourceRange>,
    /// 最も静かな所。
    pub quiet: Option<SourceRange>,
    /// 間から音符の直後の部分と直前の子音を除いた範囲。
    pub material: SourceRange,
    /// 間が縮む限界の長さ (G)。 短い間 (`is_short`) では使わない。
    pub limit_len: u64,
    /// 短い間 (音符どうしの、1 フレーム以上、上限以下の間) か。
    pub is_short: bool,
}

/// トラックの配置の材料。 `gaps.len() == notes.len() + 1` で、`gaps[i]` は `notes[i]` の前の間、
/// 最後は終わりの間。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TrackLayout {
    pub notes: Vec<NoteLayout>,
    pub gaps: Vec<GapLayout>,
}

/// -50 dBFS (`FrameClass::Silence` の閾値)。 これより小さい音量はすべてこの値とみなす。
const FLOOR_DB: f32 = -50.0;

fn range(start: u64, end: u64) -> SourceRange {
    SourceRange {
        start: SourceFrame(start),
        end: SourceFrame(end),
    }
}

fn len_of(range: SourceRange) -> u64 {
    range.end.0.saturating_sub(range.start.0)
}

/// 2 つの範囲が重なる長さ。
fn overlap_len(left: SourceRange, right: SourceRange) -> u64 {
    len_of(range(
        left.start.0.max(right.start.0),
        left.end.0.min(right.end.0),
    ))
}

/// フレーム `index` の区別と音量。 解析のフレームの列より後ろは `Silence`・-50 dB。
fn frame_at(frames: &AnalysisFrames, index: u64) -> (FrameClass, f32) {
    usize::try_from(index)
        .ok()
        .and_then(|i| Some((*frames.class().get(i)?, *frames.loudness_db().get(i)?)))
        .map_or((FrameClass::Silence, FLOOR_DB), |(class, db)| {
            (class, db.max(FLOOR_DB))
        })
}

/// フレームの境で切った 1 つの部分。 区別と音量はそのフレームの値。
#[derive(Debug, Clone, Copy)]
struct Piece {
    start: u64,
    end: u64,
    class: FrameClass,
    db: f32,
}

/// 範囲をフレームの境で切って順に返す。
#[derive(Clone)]
struct Pieces<'a> {
    frames: &'a AnalysisFrames,
    cursor: u64,
    end: u64,
}

fn pieces(frames: &AnalysisFrames, range: SourceRange) -> Pieces<'_> {
    Pieces {
        frames,
        cursor: range.start.0,
        end: range.end.0,
    }
}

impl Iterator for Pieces<'_> {
    type Item = Piece;

    fn next(&mut self) -> Option<Piece> {
        if self.cursor >= self.end {
            return None;
        }
        let hop = u64::from(self.frames.hop());
        let index = self.cursor / hop;
        let (class, db) = frame_at(self.frames, index);
        let frame_end = index.saturating_add(1).saturating_mul(hop);
        let piece = Piece {
            start: self.cursor,
            end: frame_end.min(self.end),
            class,
            db,
        };
        self.cursor = piece.end;
        Some(piece)
    }
}

/// 出だしより後ろの有声の続きと、有声でない部分の長さ。
fn voiced_parts(frames: &AnalysisFrames, range: SourceRange) -> (Vec<SourceRange>, u64) {
    let mut parts: Vec<SourceRange> = Vec::new();
    let mut unvoiced_len: u64 = 0;
    for piece in pieces(frames, range) {
        if piece.class == FrameClass::Voiced {
            match parts.last_mut() {
                Some(last) if last.end.0 == piece.start => last.end = SourceFrame(piece.end),
                _ => parts.push(self::range(piece.start, piece.end)),
            }
        } else {
            unvoiced_len = unvoiced_len.saturating_add(piece.end.saturating_sub(piece.start));
        }
    }
    (parts, unvoiced_len)
}

/// `end` から前へ続く `Unvoiced` の長さ (`cap` まで)。
fn unvoiced_run_before(frames: &AnalysisFrames, end: u64, cap: u64) -> u64 {
    let hop = u64::from(frames.hop());
    let lower = end.saturating_sub(cap);
    let mut cursor = end;
    while cursor > lower {
        let index = cursor.saturating_sub(1) / hop;
        if frame_at(frames, index).0 != FrameClass::Unvoiced {
            break;
        }
        cursor = lower.max(index.saturating_mul(hop));
    }
    end.saturating_sub(cursor)
}

/// 範囲の中で、音量が最小のフレームを含み、音量が「最小 + 幅」以下の続きのうち最も長いもの
/// (同じ長さなら前)。 範囲が空なら `None`。
fn quietest_region(
    frames: &AnalysisFrames,
    range: SourceRange,
    quiet_range_db: f32,
) -> Option<SourceRange> {
    // 負か NaN の幅は 0 とみなす (最小の音量のフレームがなくなり、最も静かな所が消えるのを防ぐ)。
    let quiet_range_db = if quiet_range_db >= 0.0 {
        quiet_range_db
    } else {
        0.0
    };
    let min = pieces(frames, range)
        .map(|piece| piece.db)
        .min_by(f32::total_cmp)?;
    let threshold = min + quiet_range_db;
    let mut best: Option<SourceRange> = None;
    // 続きの範囲と、最小の音量のフレームを含むか。
    let mut run: Option<(SourceRange, bool)> = None;
    let close = |run: &mut Option<(SourceRange, bool)>, best: &mut Option<SourceRange>| {
        if let Some((candidate, true)) = run.take()
            && best.is_none_or(|current| len_of(candidate) > len_of(current))
        {
            *best = Some(candidate);
        }
    };
    for piece in pieces(frames, range) {
        if piece.db <= threshold {
            let holds_min = piece.db == min;
            match run.as_mut() {
                Some((current, found)) => {
                    current.end = SourceFrame(piece.end);
                    *found |= holds_min;
                }
                None => run = Some((self::range(piece.start, piece.end), holds_min)),
            }
        } else {
            close(&mut run, &mut best);
        }
    }
    close(&mut run, &mut best);
    best
}

pub(super) fn layout_note(
    frames: &AnalysisFrames,
    src: SourceRange,
    lengths: &Lengths,
) -> NoteLayout {
    let len = len_of(src);
    let onset_len = lengths.onset.min(len);
    let onset_end = src.start.0.saturating_add(onset_len);
    let (voiced_parts, unvoiced_len) = voiced_parts(frames, range(onset_end, src.end.0));
    // 伸ばし部分の出力の長さは、どの部分も 1 以上にする。 残す母音の長さは、部分の数より短くしない。
    let vowel_keep = lengths
        .vowel_keep
        .max(u64::try_from(voiced_parts.len()).unwrap_or(u64::MAX));
    let min_len = len.min(
        onset_len
            .saturating_add(unvoiced_len)
            .saturating_add(vowel_keep),
    );
    NoteLayout {
        src,
        onset_end: SourceFrame(onset_end),
        voiced_parts,
        min_len,
        vowel_keep,
        voiced_consonant_len: 0,
    }
}

/// `gap` (`has_prev` は前に音符があるか、`has_next` は後ろに音符があるか) の配置の材料。
pub(super) fn layout_gap(
    frames: &AnalysisFrames,
    gap: SourceRange,
    has_prev: bool,
    has_next: bool,
    lengths: &Lengths,
) -> GapLayout {
    let gap_len = len_of(gap);
    // 前に音符がある、つなぎより長い間だけ、音符の直後の部分を置く。
    let after_len = if has_prev && gap_len > lengths.joint {
        lengths.joint
    } else {
        0
    };
    let after_note =
        (after_len > 0).then(|| range(gap.start.0, gap.start.0.saturating_add(after_len)));
    let consonant_len = if has_next {
        let cap = lengths
            .consonant_max
            .min(gap_len.saturating_sub(after_len) / 2);
        unvoiced_run_before(frames, gap.end.0, cap)
    } else {
        0
    };
    let consonant =
        (consonant_len > 0).then(|| range(gap.end.0.saturating_sub(consonant_len), gap.end.0));
    let material = range(
        gap.start.0.saturating_add(after_len),
        gap.end.0.saturating_sub(consonant_len),
    );
    let quiet = quietest_region(frames, material, lengths.quiet_range_db);
    // 最も静かな所は、つなぎの長さ (0 でも 1 フレーム) より短くしない。
    let removable = quiet.map_or(0, |quiet| {
        len_of(quiet).saturating_sub(lengths.joint.max(1))
    });
    GapLayout {
        src: gap,
        after_note,
        consonant,
        quiet,
        material,
        limit_len: gap_len.saturating_sub(removable),
        // 曲の頭と終わりの間は、短くても含まない。
        is_short: has_prev && has_next && (1..=lengths.short_gap_max).contains(&gap_len),
    }
}

/// 音符と間の配置の材料を求める。 `notes` は元音源時刻の順を想定するが、順が違っても panic しない
/// (重なる部分は間が空になる)。 音符の範囲は音源の長さで切る。
pub(crate) fn layout_track(
    notes: &[&Note],
    frames: &AnalysisFrames,
    source_len: u64,
    lengths: &Lengths,
) -> TrackLayout {
    let sources: Vec<SourceRange> = notes
        .iter()
        .map(|note| {
            let start = note.src.start.0.min(source_len);
            range(start, note.src.end.0.min(source_len).max(start))
        })
        .collect();
    let mut note_layouts: Vec<NoteLayout> = sources
        .iter()
        .map(|&src| layout_note(frames, src, lengths))
        .collect();
    // くっついた境だけで有声の子音を探し、前の音符の伸ばし部分にある長さを持たせる。
    for (previous, &next) in note_layouts.iter_mut().zip(sources.iter().skip(1)) {
        if previous.src.end == next.start
            && let Some(consonant) = voiced_consonant(frames, previous.src, next, lengths)
        {
            previous.voiced_consonant_len = previous
                .voiced_parts
                .iter()
                .map(|&part| overlap_len(part, consonant))
                .sum();
        }
    }
    let gaps = (0..=sources.len())
        .map(|index| {
            let start = index
                .checked_sub(1)
                .map_or(0, |previous| sources[previous].end.0);
            let end = sources
                .get(index)
                .map_or(source_len, |next| next.start.0)
                .max(start);
            layout_gap(
                frames,
                range(start, end),
                index > 0,
                index < sources.len(),
                lengths,
            )
        })
        .collect();
    TrackLayout {
        notes: note_layouts,
        gaps,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::super::params::{TimeMapParams, lengths};
    use super::*;

    const HOLD: (FrameClass, f32) = (FrameClass::Silence, -60.0);

    fn range(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// 長さ `n` のフレーム (ホップ 1)。 `base` で埋め、`paints` を順に上書きする。
    fn painted(
        n: u64,
        base: (FrameClass, f32),
        paints: &[(u64, u64, FrameClass, f32)],
    ) -> AnalysisFrames {
        let mut cells = vec![base; usize::try_from(n).unwrap_or(0)];
        for &(start, end, class, db) in paints {
            for cell in
                &mut cells[usize::try_from(start).unwrap_or(0)..usize::try_from(end).unwrap_or(0)]
            {
                *cell = (class, db);
            }
        }
        let runs: Vec<(u64, FrameClass, f32)> =
            cells.iter().map(|&(class, db)| (1, class, db)).collect();
        frames(&runs, 1)
    }

    fn layout_of(notes: &[(u64, u64)], frames: &AnalysisFrames, n: u64) -> TrackLayout {
        layout_with(notes, frames, n, &TimeMapParams::default())
    }

    fn layout_with(
        notes: &[(u64, u64)],
        frames: &AnalysisFrames,
        n: u64,
        params: &TimeMapParams,
    ) -> TrackLayout {
        let built: Vec<_> = notes
            .iter()
            .enumerate()
            .map(|(i, &(start, end))| note(i as u64 + 1, start, end))
            .collect();
        let refs: Vec<&Note> = built.iter().collect();
        let lengths = lengths(params, SAMPLE_RATE);
        layout_track(&refs, frames, n, &lengths)
    }

    /// 1 つの音符 [1000, 1000 + len) の区別を `runs` (出だしから順) にして、その音符の配置の材料を返す。
    fn single_note(len: u64, runs: &[(u64, FrameClass, f32)]) -> NoteLayout {
        let mut all = vec![(1000, FrameClass::Silence, -60.0)];
        all.extend_from_slice(runs);
        all.push((500, FrameClass::Silence, -60.0));
        let frames = frames(&all, 1);
        let layout = layout_of(&[(1000, 1000 + len)], &frames, 1500 + len);
        assert_eq!(layout.notes.len(), 1);
        layout.notes[0].clone()
    }

    #[test]
    fn onset_and_min_len_of_a_voiced_note() {
        let layout = single_note(300, &[(300, FrameClass::Voiced, -10.0)]);
        assert_eq!(layout.src, range(1000, 1300));
        assert_eq!(layout.onset_end, SourceFrame(1050));
        assert_eq!(layout.voiced_parts, vec![range(1050, 1300)]);
        assert_eq!(layout.min_len, 100);
        assert!(layout.stretchable());
    }

    #[test]
    fn short_notes_keep_their_length() {
        // 長さ 50 は出だしだけで伸ばせない。 51 から伸ばし部分ができる。
        let short = single_note(50, &[(50, FrameClass::Voiced, -10.0)]);
        assert!(short.voiced_parts.is_empty());
        assert!(!short.stretchable());
        assert_eq!(short.min_len, 50);
        let just_over = single_note(51, &[(51, FrameClass::Voiced, -10.0)]);
        assert_eq!(just_over.voiced_parts, vec![range(1050, 1051)]);
        assert_eq!(just_over.min_len, 51);
        for (len, min_len) in [(99, 99), (100, 100), (101, 100)] {
            let layout = single_note(len, &[(len, FrameClass::Voiced, -10.0)]);
            assert_eq!(layout.min_len, min_len, "長さ {len}");
            assert_eq!(layout.voiced_parts, vec![range(1050, 1000 + len)]);
        }
    }

    #[test]
    fn unvoiced_after_onset_counts_toward_min() {
        let layout = single_note(
            200,
            &[
                (50, FrameClass::Voiced, -10.0),
                (30, FrameClass::Unvoiced, -20.0),
                (100, FrameClass::Voiced, -10.0),
                (20, FrameClass::Unvoiced, -20.0),
            ],
        );
        assert_eq!(layout.voiced_parts, vec![range(1080, 1180)]);
        assert_eq!(layout.min_len, 150);
        // 出だしの後が全部 Unvoiced なら伸ばせない。
        let none = single_note(
            200,
            &[
                (50, FrameClass::Voiced, -10.0),
                (150, FrameClass::Unvoiced, -20.0),
            ],
        );
        assert!(none.voiced_parts.is_empty());
        assert_eq!(none.min_len, 200);
    }

    /// 出だしの後ろに「有声でない 1、有声 1」を `parts` 回続け、最後の有声に 100 の有声を足した音符の最短の長さ。
    fn min_len_with_alternating_parts(parts: u64) -> (usize, u64) {
        let mut runs = vec![(50, FrameClass::Voiced, -10.0)];
        for _ in 0..parts {
            runs.push((1, FrameClass::Unvoiced, -20.0));
            runs.push((1, FrameClass::Voiced, -10.0));
        }
        runs.push((100, FrameClass::Voiced, -10.0));
        let layout = single_note(50 + 2 * parts + 100, &runs);
        (layout.voiced_parts.len(), layout.min_len)
    }

    #[test]
    fn min_len_keeps_one_frame_for_each_vowel_part() {
        // 出だし 50、有声でない 150、有声の部分 150 (残す母音 50 より多い) で 350。
        assert_eq!(min_len_with_alternating_parts(150), (150, 350));
        // 部分の数が残す母音の長さ 50 以下なら、これまでどおり 50 + 有声でない + 50。
        assert_eq!(min_len_with_alternating_parts(49), (49, 149));
        assert_eq!(min_len_with_alternating_parts(50), (50, 150));
        // 部分の数が 50 を超えると、部分の数に変わる。
        assert_eq!(min_len_with_alternating_parts(51), (51, 152));
    }

    #[test]
    fn invalid_quiet_range_is_treated_as_zero() {
        // 静かさの幅が負か NaN でも、最も静かな所がなくならない (全部 Silence の間の全体が最も静かな所)。
        let analysis = standard_frames(&[(100, 200), (300, 400)], 500);
        let notes = [note(1, 100, 200), note(2, 300, 400)];
        let refs: Vec<&Note> = notes.iter().collect();
        for quiet_range_db in [-1.0f32, f32::NAN, f32::NEG_INFINITY] {
            let params = TimeMapParams {
                quiet_range_db,
                ..TimeMapParams::default()
            };
            let layout = layout_track(&refs, &analysis, 500, &lengths(&params, SAMPLE_RATE));
            // 音符の直後の部分 [200,205) の後ろ。
            assert_eq!(
                layout.gaps[1].quiet,
                Some(range(205, 300)),
                "幅 {quiet_range_db}"
            );
        }
    }

    #[test]
    fn joint_zero_still_leaves_one_frame_in_the_quiet_region() {
        // つなぎの長さ 0 でも、全部 Silence の間 100 は G が 1 以上 (最も静かな所が 0 まで縮まない)。
        let analysis = standard_frames(&[(100, 200), (300, 400)], 500);
        let notes = [note(1, 100, 200), note(2, 300, 400)];
        let refs: Vec<&Note> = notes.iter().collect();
        let params = TimeMapParams {
            joint_ms: 0,
            ..TimeMapParams::default()
        };
        let layout = layout_track(&refs, &analysis, 500, &lengths(&params, SAMPLE_RATE));
        let between = &layout.gaps[1];
        assert_eq!(between.src, range(200, 300));
        assert_eq!(between.after_note, None);
        assert_eq!(between.quiet, Some(range(200, 300)));
        assert_eq!(between.limit_len, 1);
        // 曲の頭と終わりの間も 1。
        assert_eq!(layout.gaps[0].limit_len, 1);
        assert_eq!(layout.gaps[2].limit_len, 1);
    }

    /// A [1000,1300) と、`next_start` から始まる B の間 (A の後ろ) の配置の材料。
    fn gap_after_a(next_start: u64, paints: &[(u64, u64, FrameClass, f32)]) -> GapLayout {
        let mut all = vec![(1000, 1300, FrameClass::Voiced, -10.0)];
        all.push((next_start, next_start + 300, FrameClass::Voiced, -10.0));
        all.extend_from_slice(paints);
        let frames = painted(next_start + 800, HOLD, &all);
        let layout = layout_of(
            &[(1000, 1300), (next_start, next_start + 300)],
            &frames,
            next_start + 800,
        );
        assert_eq!(layout.gaps.len(), 3);
        layout.gaps[1].clone()
    }

    #[test]
    fn consonant_is_capped() {
        // 最後の 70 が Unvoiced で、上限 50 に切られる。
        let gap = gap_after_a(1500, &[(1430, 1500, FrameClass::Unvoiced, -30.0)]);
        assert_eq!(gap.after_note, Some(range(1300, 1305)));
        assert_eq!(gap.consonant, Some(range(1450, 1500)));
        // 間が短く、上限が (60 − 5) / 2 = 27 に切られる。
        let short = gap_after_a(1360, &[(1320, 1360, FrameClass::Unvoiced, -30.0)]);
        assert_eq!(short.consonant, Some(range(1333, 1360)));
        // ちょうど上限の 50 と、1 だけ超える 51。
        let exact = gap_after_a(1500, &[(1450, 1500, FrameClass::Unvoiced, -30.0)]);
        assert_eq!(exact.consonant, Some(range(1450, 1500)));
        let over = gap_after_a(1500, &[(1449, 1500, FrameClass::Unvoiced, -30.0)]);
        assert_eq!(over.consonant, Some(range(1450, 1500)));
        // 上限より短い Unvoiced はその長さのまま。
        let under = gap_after_a(1500, &[(1451, 1500, FrameClass::Unvoiced, -30.0)]);
        assert_eq!(under.consonant, Some(range(1451, 1500)));
        // Unvoiced がなければ子音はない。
        let none = gap_after_a(1500, &[]);
        assert_eq!(none.consonant, None);
    }

    #[test]
    fn after_note_part_only_for_long_gaps_after_a_note() {
        // 間の長さ 5 はつなぎ以下の間。 音符の直後の部分を置かず、G はもとの長さ。
        let five = gap_after_a(1305, &[]);
        assert_eq!(five.src, range(1300, 1305));
        assert_eq!(five.after_note, None);
        assert_eq!(five.limit_len, 5);
        // 6 は置く。
        let six = gap_after_a(1306, &[]);
        assert_eq!(six.after_note, Some(range(1300, 1305)));
        assert_eq!(six.limit_len, 6);
        // 4 は置かない。
        let four = gap_after_a(1304, &[]);
        assert_eq!(four.after_note, None);
        assert_eq!(four.limit_len, 4);
        // 音符どうしの間 100 (全部 Silence)。
        let hundred = gap_after_a(1400, &[]);
        assert_eq!(hundred.after_note, Some(range(1300, 1305)));
        assert_eq!(hundred.quiet, Some(range(1305, 1400)));
        assert_eq!(hundred.material, range(1305, 1400));
        assert_eq!(hundred.limit_len, 10);
    }

    #[test]
    fn gaps_between_notes_up_to_the_limit_are_short() {
        // 上限の既定値は 10 フレーム (1000 Hz)。 0 フレーム (くっつく) は短い間でない。
        assert!(!gap_after_a(1300, &[]).is_short);
        assert!(gap_after_a(1301, &[]).is_short);
        assert!(gap_after_a(1310, &[]).is_short);
        assert!(!gap_after_a(1311, &[]).is_short);
    }

    #[test]
    fn no_voiced_consonant_across_a_gap() {
        // ホップ 5 の有声 [0,900)。 A [0,300) の終わりの手前の [235,300) に谷。
        let analysis = with_f0(
            &frames(&[(180, FrameClass::Voiced, -10.0)], 5),
            &[(47..60, 5900.0)],
        );
        // くっつく境では、A の伸ばし部分 [50,300) にある 65 を持つ。
        let touching = layout_of(&[(0, 300), (300, 600)], &analysis, 900);
        assert_eq!(touching.notes[0].voiced_consonant_len, 65);
        assert_eq!(touching.notes[0].vowel_keep, 50);
        assert_eq!(touching.notes[1].voiced_consonant_len, 0);
        // 1 フレームでも間があれば探さない。
        let gapped = layout_of(&[(0, 300), (301, 600)], &analysis, 900);
        assert_eq!(gapped.notes[0].voiced_consonant_len, 0);
    }

    #[test]
    fn head_and_tail_gaps_are_never_short() {
        // 曲の頭の間 [0,10) と終わりの間 [310,320)。 どちらも長さは上限ちょうど。
        let frames = standard_frames(&[(10, 310)], 320);
        let layout = layout_of(&[(10, 310)], &frames, 320);
        assert!(!layout.gaps[0].is_short);
        assert!(!layout.gaps[1].is_short);
    }

    #[test]
    fn a_zero_limit_makes_no_gap_short() {
        let params = TimeMapParams {
            short_gap_max_ms: 0,
            ..TimeMapParams::default()
        };
        let frames = standard_frames(&[(100, 200), (201, 300)], 400);
        let layout = layout_with(&[(100, 200), (201, 300)], &frames, 400, &params);
        assert_eq!(layout.gaps[1].src, range(200, 201));
        assert!(!layout.gaps[1].is_short);
    }

    #[test]
    fn head_and_tail_gaps() {
        let frames = standard_frames(&[(1000, 1300), (1600, 1900)], 3000);
        let layout = layout_of(&[(1000, 1300), (1600, 1900)], &frames, 3000);
        assert_eq!(layout.gaps.len(), 3);
        // 曲の頭の間には音符の直後の部分を置かない。 G は 5。
        let head = &layout.gaps[0];
        assert_eq!(head.src, range(0, 1000));
        assert_eq!(head.after_note, None);
        assert_eq!(head.consonant, None);
        assert_eq!(head.quiet, Some(range(0, 1000)));
        assert_eq!(head.limit_len, 5);
        // 終わりの間は音符の直後の部分を置き、G は 10。
        let tail = &layout.gaps[2];
        assert_eq!(tail.src, range(1900, 3000));
        assert_eq!(tail.after_note, Some(range(1900, 1905)));
        assert_eq!(tail.consonant, None);
        assert_eq!(tail.quiet, Some(range(1905, 3000)));
        assert_eq!(tail.limit_len, 10);
    }

    #[test]
    fn quietest_region() {
        // A [1000,1300) と B [1500,1800) の間 [1300,1500)。 直後の [1300,1305) は材料の外 (-80 でも数えない)。
        let paints = |extra: &[(u64, u64, FrameClass, f32)]| {
            let mut all = vec![
                (1300, 1305, FrameClass::Silence, -80.0),
                (1305, 1380, FrameClass::Silence, -20.0),
                (1380, 1420, FrameClass::Silence, -40.0),
                (1420, 1440, FrameClass::Silence, -20.0),
                (1440, 1500, FrameClass::Silence, -44.0),
            ];
            all.extend_from_slice(extra);
            all
        };
        let gap = gap_after_a(1500, &paints(&[]));
        assert_eq!(gap.quiet, Some(range(1440, 1500)));
        // 最小 -46、閾値 -40 ちょうどの [1380,1420) は最小のフレームを含まない。
        let deeper = gap_after_a(1500, &paints(&[(1440, 1500, FrameClass::Silence, -46.0)]));
        assert_eq!(deeper.quiet, Some(range(1440, 1500)));
        // -38.0 は最小 -44 + 6 ちょうどなので続きに含まれ、全体が 1 つの続きになる。
        let flat = |mid: f32| {
            vec![
                (1305, 1500, FrameClass::Silence, -44.0),
                (1400, 1401, FrameClass::Silence, mid),
            ]
        };
        assert_eq!(
            gap_after_a(1500, &flat(-38.0)).quiet,
            Some(range(1305, 1500))
        );
        // -37.9 は閾値の外。 [1305,1400) (95) と [1401,1500) (99) の長い方。
        assert_eq!(
            gap_after_a(1500, &flat(-37.9)).quiet,
            Some(range(1401, 1500))
        );
    }

    #[test]
    fn quietest_region_must_hold_the_minimum() {
        // [1305,1420) は閾値 (-46 + 6 = -40) ちょうどで長さ 115 だが、最小のフレームを含まない。
        // 最小を含む [1440,1500) (長さ 60) を選ぶ。
        let gap = gap_after_a(
            1500,
            &[
                (1305, 1420, FrameClass::Silence, -40.0),
                (1420, 1440, FrameClass::Silence, -20.0),
                (1440, 1500, FrameClass::Silence, -46.0),
            ],
        );
        assert_eq!(gap.quiet, Some(range(1440, 1500)));
    }

    #[test]
    fn quietest_ties_and_floor() {
        let base = |paints: &[(u64, u64, FrameClass, f32)]| {
            let mut all = vec![(1300, 1500, FrameClass::Silence, -30.0)];
            all.extend_from_slice(paints);
            gap_after_a(1500, &all).quiet
        };
        // 長さが同じなら前。
        assert_eq!(
            base(&[
                (1310, 1340, FrameClass::Silence, -60.0),
                (1360, 1390, FrameClass::Silence, -60.0),
            ]),
            Some(range(1310, 1340))
        );
        // 長さが違えば長い方。
        assert_eq!(
            base(&[
                (1310, 1340, FrameClass::Silence, -60.0),
                (1360, 1400, FrameClass::Silence, -60.0),
            ]),
            Some(range(1360, 1400))
        );
        // -50.0 ちょうどと -60 も同じ静かさで、長い方。
        assert_eq!(
            base(&[
                (1310, 1340, FrameClass::Silence, -50.0),
                (1360, 1400, FrameClass::Silence, -60.0),
            ]),
            Some(range(1360, 1400))
        );
        // -49.9 は -50 とは違う音量で、最小を含まない側になる (長くても選ばれない)。
        assert_eq!(
            base(&[
                (1310, 1340, FrameClass::Silence, -50.0),
                (1360, 1400, FrameClass::Silence, -49.9),
            ]),
            Some(range(1310, 1340))
        );
        // -70 と -55 はどちらも -50 とみなし、長い方。
        assert_eq!(
            base(&[
                (1310, 1340, FrameClass::Silence, -70.0),
                (1360, 1400, FrameClass::Silence, -55.0),
            ]),
            Some(range(1360, 1400))
        );
    }

    #[test]
    fn all_unvoiced_gap_still_has_a_quiet_region() {
        let gap = gap_after_a(1340, &[(1300, 1340, FrameClass::Unvoiced, -40.0)]);
        assert_eq!(gap.after_note, Some(range(1300, 1305)));
        assert_eq!(gap.consonant, Some(range(1323, 1340)));
        assert_eq!(gap.quiet, Some(range(1305, 1323)));
        assert_eq!(gap.material, range(1305, 1323));
    }

    #[test]
    fn frames_inside_a_hop() {
        // ホップ 10。 フレーム 100〜130 が Voiced なので元音源 [1000,1310) が Voiced。
        let runs = [
            (100, FrameClass::Silence, -60.0),
            (31, FrameClass::Voiced, -10.0),
            (69, FrameClass::Silence, -60.0),
        ];
        let frames = frames(&runs, 10);
        let note = note(1, 1005, 1305);
        let lengths = lengths(&TimeMapParams::default(), SAMPLE_RATE);
        let layout = layout_track(&[&note], &frames, 2000, &lengths);
        assert_eq!(layout.notes[0].src, range(1005, 1305));
        assert_eq!(layout.notes[0].onset_end, SourceFrame(1055));
        assert_eq!(layout.notes[0].voiced_parts, vec![range(1055, 1305)]);
        // A の後ろの間 [1305,2000)。 音符の直後の部分 [1305,1310) は Voiced のフレームの中にあり、
        // 材料は 1310 から。 最も静かな所はフレームの境 1310 から N まで。
        assert_eq!(layout.gaps[1].src, range(1305, 2000));
        assert_eq!(layout.gaps[1].after_note, Some(range(1305, 1310)));
        assert_eq!(layout.gaps[1].quiet, Some(range(1310, 2000)));
    }

    #[test]
    fn frames_past_the_analysis_are_silence() {
        // 音源は 3000 だが、フレームは 2000 個。 [2000,3000) は Silence・-50 とみなす。
        let frames = painted(2000, HOLD, &[(1000, 1300, FrameClass::Voiced, -10.0)]);
        let layout = layout_of(&[(1000, 1300), (1900, 2200)], &frames, 3000);
        // 音符 B の [2000,2200) は Voiced とみなさない。
        assert_eq!(layout.notes[1].voiced_parts, Vec::new());
        assert_eq!(layout.notes[1].min_len, 300);
        let tail = &layout.gaps[2];
        assert_eq!(tail.src, range(2200, 3000));
        assert_eq!(tail.quiet, Some(range(2205, 3000)));
        // 音符の後ろがすべて解析の外でも、終わりの間の最も静かな所は N まで届く。
        let frames = painted(1500, HOLD, &[(1000, 1300, FrameClass::Voiced, -10.0)]);
        let layout = layout_of(&[(1000, 1300)], &frames, 3000);
        assert_eq!(layout.gaps[1].quiet, Some(range(1305, 3000)));
    }

    #[test]
    fn empty_touching_and_out_of_order_notes_do_not_panic() {
        let frames = standard_frames(&[], 100);
        let empty = layout_of(&[], &frames, 100);
        assert!(empty.notes.is_empty());
        assert_eq!(empty.gaps.len(), 1);
        assert_eq!(empty.gaps[0].src, range(0, 100));
        assert_eq!(empty.gaps[0].after_note, None);
        assert_eq!(empty.gaps[0].limit_len, 5);
        // くっついた音符の間は空で、G は 0。
        let frames = standard_frames(&[(10, 40), (40, 70)], 100);
        let touching = layout_of(&[(10, 40), (40, 70)], &frames, 100);
        let gap = &touching.gaps[1];
        assert_eq!(gap.src, range(40, 40));
        assert_eq!(gap.after_note, None);
        assert_eq!(gap.consonant, None);
        assert_eq!(gap.quiet, None);
        assert_eq!(gap.limit_len, 0);
        // 重なる音符や、音源の長さを超える音符でも間の長さは負にならない。
        let overlapping = layout_of(&[(10, 60), (40, 150)], &frames, 100);
        assert_eq!(overlapping.gaps[1].src, range(60, 60));
        assert_eq!(overlapping.notes[1].src, range(40, 100));
        assert_eq!(overlapping.gaps[2].src, range(100, 100));
    }
}
