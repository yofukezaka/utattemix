//! 区分の列と母音の伸縮比。 feature doc `### 区分`。
//!
//! 出力時刻は、元音源時刻の順に区分を並べながら数える。 音符の中は、出だしと有声でない部分を 1:1 に、
//! 有声の伸ばし部分を新しい長さに写す。 ただし、後ろの境の有声の子音は、伸ばし部分でも 1:1 に写す。
//! 間は、最も静かな所だけが長さを変え、その前は前の音符、その後ろは次の音符と同じずれの 1:1 になる。
//! ずれが同じ 1:1 の区分は 1 つにまとめる。

use crate::{FrameCount, FrameOffset, OutputSpan, SourceFrame, SourceRange, TrackFrame};

use super::layout::{GapLayout, NoteLayout, TrackLayout};
use super::resolve::Placement;
use super::{SegmentKind, TimeSegment, VowelStretch};

fn range(start: u64, end: u64) -> SourceRange {
    SourceRange {
        start: SourceFrame(start),
        end: SourceFrame(end),
    }
}

fn len_of(range: SourceRange) -> u64 {
    range.end.0.saturating_sub(range.start.0)
}

/// 長さが変わるときの区分の種類。
#[derive(Clone, Copy)]
enum Resize {
    /// 母音の伸縮。
    Vowel,
    /// 間の最も静かな所。 `material` は素材を広げてよい範囲。
    Gap { material: SourceRange },
}

/// 区分を元音源時刻の順に積む。 出力時刻は積んだ長さの合計で決まる。
#[derive(Default)]
struct Builder {
    segments: Vec<TimeSegment>,
    /// 次の区分の元音源時刻の始まり。 これより前から始まる範囲は、重なる部分を落とす。
    source_cursor: u64,
    /// 次の区分の出力時刻の始まり。
    output_cursor: u64,
}

impl Builder {
    /// 範囲から、すでに積んだ部分を除く。 空なら `None`。
    fn clip(&self, range: SourceRange) -> Option<SourceRange> {
        let start = range.start.0.max(self.source_cursor);
        (start < range.end.0).then(|| self::range(start, range.end.0))
    }

    fn push(&mut self, source: SourceRange, output_len: u64, kind: SegmentKind) {
        self.segments.push(TimeSegment {
            source,
            output: OutputSpan {
                start: TrackFrame(i64::try_from(self.output_cursor).unwrap_or(i64::MAX)),
                len: FrameCount(output_len),
            },
            kind,
        });
        self.source_cursor = source.end.0;
        self.output_cursor = self.output_cursor.saturating_add(output_len);
    }

    /// 1:1 の区分。 ずれは、積んだ出力の長さと範囲の始まりの差。 ずれが同じ隣の 1:1 の区分とまとめる。
    fn identity(&mut self, source: SourceRange) {
        let Some(source) = self.clip(source) else {
            return;
        };
        let shift = i128::from(self.output_cursor) - i128::from(source.start.0);
        let shift = FrameOffset(i64::try_from(shift).unwrap_or(if shift < 0 {
            i64::MIN
        } else {
            i64::MAX
        }));
        let len = len_of(source);
        if let Some(last) = self.segments.last_mut()
            && last.kind == (SegmentKind::Identity { shift })
            && last.source.end == source.start
        {
            last.source.end = source.end;
            last.output.len = FrameCount(last.output.len.0.saturating_add(len));
            self.source_cursor = source.end.0;
            self.output_cursor = self.output_cursor.saturating_add(len);
        } else {
            self.push(source, len, SegmentKind::Identity { shift });
        }
    }

    /// 出力の長さが `new_len` になる区分。 長さが変わらなければ 1:1 の区分にする。
    fn resized(&mut self, source: SourceRange, new_len: u64, resize: Resize) {
        let Some(source) = self.clip(source) else {
            return;
        };
        let kind = match (new_len.cmp(&len_of(source)), resize) {
            (std::cmp::Ordering::Equal, _) => return self.identity(source),
            (_, Resize::Vowel) => SegmentKind::VowelStretch,
            (std::cmp::Ordering::Less, Resize::Gap { .. }) => SegmentKind::GapShrink,
            (std::cmp::Ordering::Greater, Resize::Gap { material }) => {
                SegmentKind::GapExtend { material }
            }
        };
        self.push(source, new_len, kind);
    }
}

/// 母音の伸ばし部分の、もとの合計と、解決した長さのときの新しい合計。
fn vowel_totals(note: &NoteLayout, placement: &Placement) -> (u64, u64) {
    let old_total = note
        .voiced_parts
        .iter()
        .fold(0u64, |total, part| total.saturating_add(len_of(*part)));
    // 伸ばし部分以外 (出だしと有声でない部分) は長さが変わらない。
    let fixed = len_of(note.src).saturating_sub(old_total);
    (old_total, placement.len.saturating_sub(fixed))
}

fn push_note(builder: &mut Builder, note: &NoteLayout, placement: &Placement) {
    builder.identity(range(note.src.start.0, note.onset_end.0));
    let (old_total, new_total) = vowel_totals(note, placement);
    // 1:1 で写す長さ (P)。 子音の全体を 1:1 にすることより、母音を K 残すことを優先する。
    let kept = note
        .voiced_consonant_len
        .min(old_total.min(new_total).saturating_sub(note.vowel_keep));
    // 有声の子音は最後の伸ばし部分に収まる (`NoteLayout::voiced_consonant_len`) ので、P は最後の部分だけから除ける。
    debug_assert!(
        note.voiced_consonant_len <= note.voiced_parts.last().map_or(0, |last| len_of(*last))
    );
    // 最後の伸ばし部分の終わりの側を P だけ除く。 除いた所は、下の 1:1 の区分に含まれる。
    let mut parts = note.voiced_parts.clone();
    if let Some(last) = parts.last_mut() {
        last.end = SourceFrame(last.end.0.saturating_sub(kept));
    }
    parts.pop_if(|last| len_of(*last) == 0);
    let new_lens = distribute_vowel(&parts, new_total.saturating_sub(kept));
    let mut cursor = note.onset_end.0;
    for (part, new_len) in parts.iter().zip(new_lens) {
        builder.identity(range(cursor, part.start.0));
        builder.resized(*part, new_len, Resize::Vowel);
        cursor = part.end.0;
    }
    builder.identity(range(cursor, note.src.end.0));
}

/// 間。 `target_end` は次の音符の出力の開始位置 (最後の間は音源の長さ)。 最も静かな所の長さは、
/// 積んだ出力が `target_end` に届くように決める。 その前は前の音符、その後ろは次の音符と同じずれになる。
fn push_gap(builder: &mut Builder, gap: &GapLayout, target_end: u64) {
    let resize = Resize::Gap {
        material: gap.material,
    };
    let Some(quiet) = gap.quiet else {
        // 静かな所がない (素材が空) 間は、全体を 1 つの区分にする。
        let new_len = target_end.saturating_sub(builder.output_cursor);
        builder.resized(gap.src, new_len, resize);
        return;
    };
    builder.identity(range(gap.src.start.0, quiet.start.0));
    let after_quiet = len_of(range(quiet.end.0, gap.src.end.0));
    let new_len = target_end
        .saturating_sub(builder.output_cursor)
        .saturating_sub(after_quiet);
    builder.resized(quiet, new_len, resize);
    builder.identity(range(quiet.end.0, gap.src.end.0));
}

/// 区分の列を作る。 `placements` は `layout.notes` と同じ順。
pub(crate) fn build_segments(
    layout: &TrackLayout,
    placements: &[Placement],
    source_len: u64,
) -> Vec<TimeSegment> {
    debug_assert_eq!(layout.notes.len(), placements.len());
    debug_assert_eq!(layout.gaps.len(), layout.notes.len() + 1);
    let count = layout.notes.len().min(placements.len());
    let mut builder = Builder::default();
    for (index, (note, placement)) in layout.notes.iter().zip(placements).enumerate() {
        push_gap(&mut builder, &layout.gaps[index], placement.start);
        push_note(&mut builder, note, placement);
    }
    if let Some(last_gap) = layout.gaps.get(count) {
        push_gap(&mut builder, last_gap, source_len);
    }
    builder.segments
}

/// 母音の伸ばし部分 `parts` に、新しい合計 `new_total` を配る。 各部分は `長さ × new_total / 合計` の
/// 切り捨てで、余りは最後の部分に足す。 出力の長さが 0 の区分を作らないため、0 になった部分には 1 を
/// 配り、その分を最も長い部分 (同じ長さなら前) から引く。 余りを先に足すので、`new_total` が部分の数以上
/// なら、どの部分も 1 以上になる。 音符の最短の長さが部分の数以上の母音を残すので (`layout.rs`)、解決した
/// 音符では必ずこの条件になる。 部分の数より小さい合計は配りきれず 0 の部分が残るが、panic しない。
pub(crate) fn distribute_vowel(parts: &[SourceRange], new_total: u64) -> Vec<u64> {
    let total: u128 = parts.iter().map(|part| u128::from(len_of(*part))).sum();
    let mut lens: Vec<u64> = parts
        .iter()
        .map(|part| {
            if total == 0 {
                return 0;
            }
            let share = u128::from(len_of(*part)) * u128::from(new_total) / total;
            u64::try_from(share).unwrap_or(u64::MAX)
        })
        .collect();
    let given: u64 = lens.iter().fold(0u64, |sum, len| sum.saturating_add(*len));
    if let Some(last) = lens.last_mut() {
        *last = last.saturating_add(new_total.saturating_sub(given));
    }
    for index in 0..lens.len() {
        if lens[index] != 0 {
            continue;
        }
        // 2 以上の部分だけが 1 を譲れる。 長さが同じなら前の部分から。
        let donor = lens
            .iter()
            .enumerate()
            .filter(|&(_, len)| *len > 1)
            .max_by(|(left_index, left), (right_index, right)| {
                left.cmp(right).then(right_index.cmp(left_index))
            })
            .map(|(donor_index, _)| donor_index);
        if let Some(donor_index) = donor {
            lens[donor_index] -= 1;
            lens[index] = 1;
        }
    }
    lens
}

/// 音符の母音の伸縮比と、判定の範囲を外れたか。 伸ばせない音符は `None`。 `min` と `max` ちょうどは
/// 範囲の中。
pub(crate) fn stretch_of(
    note: &NoteLayout,
    placement: &Placement,
    min: f64,
    max: f64,
) -> Option<VowelStretch> {
    let (old_total, new_total) = vowel_totals(note, placement);
    if old_total == 0 {
        return None;
    }
    let ratio = new_total as f64 / old_total as f64;
    Some(VowelStretch {
        ratio,
        out_of_range: !(min..=max).contains(&ratio),
    })
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::super::fixture::*;
    use super::super::{SegmentKind, TimeMap, TimeMapInput, TimeMapParams, resolve_time_map};
    use super::*;
    use crate::{
        AnalysisFrames, FrameClass, FrameCount, FrameOffset, NoteId, OutputSpan, SourceFrame,
        TrackFrame,
    };

    fn range(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    fn span(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    /// 元音源時刻 [start, end) を `shift` だけずらして 1:1 で写す区分。
    fn identity_seg(start: u64, end: u64, shift: i64) -> TimeSegment {
        TimeSegment {
            source: range(start, end),
            output: span(i64::try_from(start).unwrap() + shift, end - start),
            kind: SegmentKind::Identity {
                shift: FrameOffset(shift),
            },
        }
    }

    fn seg(
        (start, end): (u64, u64),
        (out_start, out_len): (i64, u64),
        kind: SegmentKind,
    ) -> TimeSegment {
        TimeSegment {
            source: range(start, end),
            output: span(out_start, out_len),
            kind,
        }
    }

    fn extend(material: (u64, u64)) -> SegmentKind {
        SegmentKind::GapExtend {
            material: range(material.0, material.1),
        }
    }

    /// 元音源時刻 `at` を含む区分。
    fn segment_at(map: &TimeMap, at: u64) -> &TimeSegment {
        map.segments()
            .iter()
            .find(|segment| segment.source.start.0 <= at && at < segment.source.end.0)
            .unwrap_or_else(|| panic!("{at} を含む区分がない: {:?}", map.segments()))
    }

    /// 区分が元音源時刻と出力時刻の両方の [0, n) を隙間も重なりもなく覆う。
    fn assert_covers(map: &TimeMap, n: u64) {
        let mut source_cursor = 0;
        let mut output_cursor = 0;
        for segment in map.segments() {
            assert_eq!(
                segment.source.start.0,
                source_cursor,
                "{:?}",
                map.segments()
            );
            assert_eq!(
                segment.output.start.0,
                i64::try_from(output_cursor).unwrap(),
                "{:?}",
                map.segments()
            );
            source_cursor = segment.source.end.0;
            output_cursor += segment.output.len.0;
        }
        assert_eq!(source_cursor, n);
        assert_eq!(output_cursor, n);
    }

    fn parts(lens: &[u64]) -> Vec<SourceRange> {
        let mut cursor = 0;
        lens.iter()
            .map(|len| {
                let part = range(cursor, cursor + len);
                cursor += len + 7;
                part
            })
            .collect()
    }

    #[test]
    fn distribute_vowel_by_ratio() {
        let two = parts(&[60, 40]);
        assert_eq!(distribute_vowel(&two, 100), vec![60, 40]);
        assert_eq!(distribute_vowel(&two, 150), vec![90, 60]);
        // 切り捨てた余りは最後の部分に足す。
        assert_eq!(distribute_vowel(&two, 107), vec![64, 43]);
        assert_eq!(distribute_vowel(&two, 50), vec![30, 20]);
        assert_eq!(distribute_vowel(&two, 0), vec![0, 0]);
    }

    #[test]
    fn distribute_vowel_gives_at_least_one_to_each_part() {
        // 1 と 99 を 50 に配ると、切り捨ての 0 と 49 に余り 1 を最後に足して [0, 50]。 0 の部分に 1 を配り、
        // 最も長い部分から 1 引いて [1, 49]。
        assert_eq!(distribute_vowel(&parts(&[1, 99]), 50), vec![1, 49]);
        // 合計が部分の数ちょうどなら、すべて 1。
        assert_eq!(distribute_vowel(&parts(&[1, 1, 98]), 3), vec![1, 1, 1]);
        // 0 になる部分が複数あっても、最も長い部分から 1 ずつ引く。 [40,1,1,40] → 20 は、切り捨ての
        // [9,0,0,9] に余り 2 を足して [9,0,0,11] とし、最も長い最後の部分から 1 を 2 回引く (11 → 9 になって
        // 前の部分と並ぶ)。
        assert_eq!(
            distribute_vowel(&parts(&[40, 1, 1, 40]), 20),
            vec![9, 1, 1, 9]
        );
        // 最も長い部分が同じ長さなら前の部分から引く。 [1,50,50,1] → 10 は、切り捨ての [0,4,4,0] に余り 2 を
        // 足して [0,4,4,2] とし、先頭の 0 に 1 を配って、同じ長さ 4 の前の部分 (2 番目) から引く。
        assert_eq!(
            distribute_vowel(&parts(&[1, 50, 50, 1]), 10),
            vec![1, 3, 4, 2]
        );
        // 部分の数より小さい合計は配れない。 panic せず、切り捨ての [0,0] に余り 1 を足した [0,1] のまま
        // (引ける部分がない)。
        assert_eq!(distribute_vowel(&parts(&[1, 99]), 1), vec![0, 1]);
    }

    #[test]
    fn distribute_vowel_gives_the_remainder_to_the_last_part() {
        // 31 を 10・10・10 に配ると、各部分は 31 / 3 = 10.33 の切り捨て 10、余り 1 が最後に付く。
        assert_eq!(
            distribute_vowel(&parts(&[10, 10, 10]), 31),
            vec![10, 10, 11]
        );
        // 1 つの部分は新しい合計をすべて受け取る。
        assert_eq!(distribute_vowel(&parts(&[25]), 77), vec![77]);
        assert_eq!(distribute_vowel(&[], 77), Vec::<u64>::new());
        // 巨大な値でも overflow しない。 合計は新しい合計と一致する。
        let half = u64::MAX / 2;
        let huge = distribute_vowel(&[range(0, half), range(half, half * 2)], u64::MAX);
        assert_eq!(
            huge.iter().map(|&len| u128::from(len)).sum::<u128>(),
            u128::from(u64::MAX)
        );
        assert_eq!(huge[0], u64::MAX / 2);
    }

    /// T10 の A・B・C・E。 A [1000,1300)、B [1300,1600)、C [1600,1900)、E [2500,2800)。
    fn glued_scene(b_manual: (i64, u64)) -> (Vec<crate::Note>, AnalysisFrames) {
        let frames = standard_frames(&[(1000, 1900), (2500, 2800)], 3000);
        let notes = vec![
            note(1, 1000, 1300),
            with_manual(note(2, 1300, 1600), b_manual.0, b_manual.1),
            note(3, 1600, 1900),
            note(4, 2500, 2800),
        ];
        (notes, frames)
    }

    #[test]
    fn onsets_are_identity() {
        let (notes, frames) = glued_scene((1400, 300));
        let map = resolve_default(notes, Some(&frames), 3000);
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1050, 0),
                seg((1050, 1300), (1050, 350), SegmentKind::VowelStretch),
                identity_seg(1300, 1650, 100),
                seg((1650, 1900), (1750, 150), SegmentKind::VowelStretch),
                identity_seg(1900, 3000, 0),
            ]
        );
        assert_covers(&map, 3000);
        // 出だしの終わりの前後。 A の出だしは 1049 まで、C の出だしは 1649 まで。
        assert_eq!(
            segment_at(&map, 1049).kind,
            SegmentKind::Identity {
                shift: FrameOffset(0)
            }
        );
        assert_eq!(segment_at(&map, 1050).kind, SegmentKind::VowelStretch);
        assert_eq!(
            segment_at(&map, 1649).kind,
            SegmentKind::Identity {
                shift: FrameOffset(100)
            }
        );
        assert_eq!(segment_at(&map, 1650).kind, SegmentKind::VowelStretch);
    }

    #[test]
    fn split_notes_keep_their_own_onsets() {
        // 1 つの音符を分けた後ろの音符 (A [1000,1400) と B [1400,1800)) も、B の出だしは 1:1。
        let frames = standard_frames(&[(1000, 1800)], 3000);
        let map = resolve_default(
            vec![
                note(1, 1000, 1400),
                with_manual(note(2, 1400, 1800), 1500, 400),
            ],
            Some(&frames),
            3000,
        );
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1050, 0),
                seg((1050, 1400), (1050, 450), SegmentKind::VowelStretch),
                identity_seg(1400, 1805, 100),
                seg((1805, 3000), (1905, 1095), SegmentKind::GapShrink),
            ]
        );
        assert_covers(&map, 3000);
    }

    #[test]
    fn multiple_vowel_parts_share_the_new_total_and_unvoiced_stays_identity() {
        // A [1000,1300) は出だしの後ろに有声 [1050,1150)、有声でない [1150,1200)、有声 [1200,1300)。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (150, FrameClass::Voiced, -10.0),
                (50, FrameClass::Unvoiced, -10.0),
                (400, FrameClass::Voiced, -10.0),
                (1400, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let map = resolve_default(
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1300, 1600), 1400, 300),
            ],
            Some(&frames),
            3000,
        );
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1050, 0),
                seg((1050, 1150), (1050, 150), SegmentKind::VowelStretch),
                identity_seg(1150, 1200, 50),
                seg((1200, 1300), (1250, 150), SegmentKind::VowelStretch),
                identity_seg(1300, 1605, 100),
                seg((1605, 3000), (1705, 1295), SegmentKind::GapShrink),
            ]
        );
        assert_covers(&map, 3000);
        // 2 つの部分 (合計 200) が 300 になる。
        let stretch = map.notes()[0].stretch;
        assert_eq!(
            stretch.map(|s| (s.ratio, s.out_of_range)),
            Some((1.5, false))
        );
    }

    #[test]
    fn consonant_moves_with_the_next_note() {
        // A [1000,1300)、間 [1300,1500) の最後の 70 が Unvoiced、B [1500,1800)、C [1900,2200)。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (300, FrameClass::Voiced, -10.0),
                (130, FrameClass::Silence, -60.0),
                (70, FrameClass::Unvoiced, -60.0),
                (300, FrameClass::Voiced, -10.0),
                (100, FrameClass::Silence, -60.0),
                (300, FrameClass::Voiced, -10.0),
                (800, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let map = resolve_default(
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1500, 1800), 1550, 300),
                note(3, 1900, 2200),
            ],
            Some(&frames),
            3000,
        );
        // 子音とみなす部分は上限 50 までで [1450,1500)。 B と同じずれ 50 になる。
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1305, 0),
                seg((1305, 1450), (1305, 195), extend((1305, 1450))),
                identity_seg(1450, 1805, 50),
                seg((1805, 1900), (1855, 45), SegmentKind::GapShrink),
                identity_seg(1900, 3000, 0),
            ]
        );
        assert_covers(&map, 3000);
        // 子音の部分と、上限を超えた Unvoiced の始め [1430,1450) の扱い。
        assert_eq!(
            segment_at(&map, 1449).kind,
            SegmentKind::GapExtend {
                material: range(1305, 1450)
            }
        );
        assert_eq!(
            segment_at(&map, 1450).kind,
            SegmentKind::Identity {
                shift: FrameOffset(50)
            }
        );
    }

    #[test]
    fn quiet_region_is_the_gap_segment() {
        // A [1000,1300)、間 [1300,1400)、B [1400,1700)。 間は全部 Silence。
        let frames = standard_frames(&[(1000, 1300), (1400, 1700)], 3000);
        let notes = |b_manual: (i64, u64)| {
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1400, 1700), b_manual.0, b_manual.1),
            ]
        };
        let map = resolve_default(notes((1350, 300)), Some(&frames), 3000);
        // 音符の直後の部分 [1300,1305) は A と同じずれ 0、間の残りが縮む。
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1305, 0),
                seg((1305, 1400), (1305, 45), SegmentKind::GapShrink),
                identity_seg(1400, 1705, -50),
                seg((1705, 3000), (1655, 1345), extend((1705, 3000))),
            ]
        );
        assert_covers(&map, 3000);
        // 伸ばす向きも、間の全体ではなく最も静かな所だけが延びる。
        let map = resolve_default(notes((1450, 300)), Some(&frames), 3000);
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1305, 0),
                seg((1305, 1400), (1305, 145), extend((1305, 1400))),
                identity_seg(1400, 1705, 50),
                seg((1705, 3000), (1755, 1245), SegmentKind::GapShrink),
            ]
        );
        assert_covers(&map, 3000);
    }

    #[test]
    fn joint_or_shorter_gap_is_extended_as_a_whole() {
        // 間 5 (つなぎの長さ) は音符の直後の部分を置かず、間の全体が延びる。 上限 0 (短い間なし) にする。
        let params = TimeMapParams {
            short_gap_max_ms: 0,
            ..TimeMapParams::default()
        };
        let frames = standard_frames(&[(1000, 1300), (1305, 1605)], 3000);
        let map = resolve_with(
            vec![vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1305, 1605), 1405, 300),
            ]],
            Some(&frames),
            3000,
            &params,
        );
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1300, 0),
                seg((1300, 1305), (1300, 105), extend((1300, 1305))),
                identity_seg(1305, 1610, 100),
                seg((1610, 3000), (1710, 1290), SegmentKind::GapShrink),
            ]
        );
        assert_covers(&map, 3000);
    }

    /// A [1000,1300)、B [1300+g,1600+g)、C [1600+2g,1900+2g) (間はどちらも g)。 B を (1400+g, 300) にする。
    fn evenly_gapped_scene(g: u64) -> (Vec<crate::Note>, AnalysisFrames) {
        let frames = standard_frames(
            &[
                (1000, 1300),
                (1300 + g, 1600 + g),
                (1600 + 2 * g, 1900 + 2 * g),
            ],
            3000,
        );
        let notes = vec![
            note(1, 1000, 1300),
            with_manual(
                note(2, 1300 + g, 1600 + g),
                1400 + i64::try_from(g).unwrap(),
                300,
            ),
            note(3, 1600 + 2 * g, 1900 + 2 * g),
        ];
        (notes, frames)
    }

    #[test]
    fn short_gaps_stay_identity() {
        // (間, 後ろの 3 つの区分)。 前の 2 つは間の長さによらない。
        let cases = [
            (
                5,
                identity_seg(1300, 1660, 100),
                seg((1660, 1910), (1760, 150), SegmentKind::VowelStretch),
                identity_seg(1910, 3000, 0),
            ),
            (
                6,
                identity_seg(1300, 1662, 100),
                seg((1662, 1912), (1762, 150), SegmentKind::VowelStretch),
                identity_seg(1912, 3000, 0),
            ),
            (
                10,
                identity_seg(1300, 1670, 100),
                seg((1670, 1920), (1770, 150), SegmentKind::VowelStretch),
                identity_seg(1920, 3000, 0),
            ),
        ];
        for (g, moved, shrunk, rest) in cases {
            let (notes, frames) = evenly_gapped_scene(g);
            let map = resolve_default(notes, Some(&frames), 3000);
            assert_eq!(
                map.segments(),
                &[
                    identity_seg(0, 1050, 0),
                    seg((1050, 1300), (1050, 350), SegmentKind::VowelStretch),
                    moved,
                    shrunk,
                    rest,
                ],
                "間 {g}"
            );
            assert_covers(&map, 3000);
        }
    }

    /// (開始位置, 長さ, 開始位置の印, 長さの印)。
    fn outs(map: &TimeMap) -> Vec<(i64, u64, bool, bool)> {
        map.notes()
            .iter()
            .map(|n| (n.span.start.0, n.span.len.0, n.start_differs, n.len_differs))
            .collect()
    }

    #[test]
    fn the_short_gap_limit_sets_the_boundary() {
        /// (上限 (ミリ秒), 間, [A, B, C] の結果)。
        type Case = (u32, u64, [(i64, u64, bool, bool); 3]);
        let cases: [Case; 7] = [
            (
                3,
                3,
                [
                    (1000, 400, false, false),
                    (1403, 300, false, false),
                    (1706, 200, false, false),
                ],
            ),
            // つなぎの長さ 5 より小さい上限。 4 は短い間より長い。
            (
                3,
                4,
                [
                    (1000, 300, false, false),
                    (1404, 200, false, true),
                    (1608, 300, false, false),
                ],
            ),
            (
                10,
                10,
                [
                    (1000, 400, false, false),
                    (1410, 300, false, false),
                    (1720, 200, false, false),
                ],
            ),
            (
                10,
                11,
                [
                    (1000, 300, false, false),
                    (1411, 201, false, true),
                    (1622, 300, false, false),
                ],
            ),
            (
                50,
                50,
                [
                    (1000, 400, false, false),
                    (1450, 300, false, false),
                    (1800, 200, false, false),
                ],
            ),
            (
                50,
                51,
                [
                    (1000, 300, false, false),
                    (1451, 241, false, true),
                    (1702, 300, false, false),
                ],
            ),
            (
                0,
                1,
                [
                    (1000, 300, false, false),
                    (1401, 200, false, true),
                    (1602, 300, false, false),
                ],
            ),
        ];
        for (limit, g, expected) in cases {
            let (notes, frames) = evenly_gapped_scene(g);
            let params = TimeMapParams {
                short_gap_max_ms: limit,
                ..TimeMapParams::default()
            };
            let map = resolve_with(vec![notes], Some(&frames), 3000, &params);
            assert_eq!(outs(&map), expected.to_vec(), "上限 {limit}、間 {g}");
            assert_covers(&map, 3000);
        }
    }

    #[test]
    fn the_short_gap_limit_is_converted_with_the_sample_rate() {
        // 22050 Hz の 10 ms は 221 フレーム。
        let a_span = |g: u64| {
            let frames = standard_frames(&[(10000, 20000), (20000 + g, 30000 + g)], 60000);
            let phrases = phrases(vec![
                note(1, 10000, 20000),
                with_manual(
                    note(2, 20000 + g, 30000 + g),
                    22000 + i64::try_from(g).unwrap(),
                    10000,
                ),
            ]);
            let params = TimeMapParams {
                short_gap_max_ms: 10,
                ..TimeMapParams::default()
            };
            let map = resolve_time_map(&TimeMapInput {
                phrases: &phrases,
                frames: Some(&frames),
                source_len: FrameCount(60000),
                sample_rate: 22050,
                params: &params,
            });
            assert_covers(&map, 60000);
            map.notes()[0].span
        };
        assert_eq!(a_span(221), span(10000, 12000));
        assert_eq!(a_span(222), span(10000, 10000));
    }

    #[test]
    fn very_short_vowel_part_keeps_a_non_empty_segment() {
        // A [1000,1202) の出だしの後ろは、有声 [1050,1051) (長さ 1)、有声でない [1051,1052)、有声
        // [1052,1151) (長さ 99)、有声でない [1151,1202)。 最短の長さは 50 + 52 + 50 = 152 で、B (くっつく)
        // を 1152 へ動かすと A は最短まで縮み、伸ばし部分の合計 100 は 50 になる。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (51, FrameClass::Voiced, -10.0),
                (1, FrameClass::Unvoiced, -10.0),
                (99, FrameClass::Voiced, -10.0),
                (51, FrameClass::Unvoiced, -10.0),
                (300, FrameClass::Voiced, -10.0),
                (1498, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let map = resolve_default(
            vec![
                note(1, 1000, 1202),
                with_manual(note(2, 1202, 1502), 1152, 300),
            ],
            Some(&frames),
            3000,
        );
        // 長さ 1 の部分は 0 に切り捨てられず 1 になる (もとと同じなので 1:1)。 99 の部分が 49 になる。
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 1052, 0),
                seg((1052, 1151), (1052, 49), SegmentKind::VowelStretch),
                identity_seg(1151, 1507, -50),
                seg((1507, 3000), (1457, 1543), extend((1507, 3000))),
            ]
        );
        assert_covers(&map, 3000);
        assert!(map.segments().iter().all(|s| s.output.len.0 >= 1));
        let stretch = map.notes()[0].stretch;
        assert_eq!(
            stretch.map(|s| (s.ratio, s.out_of_range)),
            Some((0.5, false))
        );
    }

    #[test]
    fn many_vowel_parts_keep_every_segment_non_empty_at_the_min_len() {
        // A [1000,1500): 出だし 50 の後ろに「有声でない 1、有声 1」が 150 回、最後の有声に 150 を足す。
        // 有声の部分が 150 あるので最短の長さは 50 + 150 + 150 = 350。 B (くっつく) を 1250 へ動かすと
        // A は 350 まで縮み、その長さのまま開始が 900 へ動く。
        let mut runs = vec![
            (1000, FrameClass::Silence, -60.0),
            (50, FrameClass::Voiced, -10.0),
        ];
        for _ in 0..150 {
            runs.push((1, FrameClass::Unvoiced, -20.0));
            runs.push((1, FrameClass::Voiced, -10.0));
        }
        runs.push((150, FrameClass::Voiced, -10.0));
        runs.push((300, FrameClass::Voiced, -10.0));
        runs.push((1200, FrameClass::Silence, -60.0));
        let frames = frames(&runs, 1);
        let map = resolve_default(
            vec![
                note(1, 1000, 1500),
                with_manual(note(2, 1500, 1800), 1250, 300),
            ],
            Some(&frames),
            3000,
        );
        assert_eq!(map.notes()[0].span, span(900, 350));
        assert_eq!(map.notes()[1].span, span(1250, 300));
        assert!(!map.notes()[1].start_differs);
        assert_covers(&map, 3000);
        assert!(
            map.segments().iter().all(|s| s.output.len.0 >= 1),
            "{:?}",
            map.segments()
        );
        let stretch = map.notes()[0].stretch.expect("A は伸ばせる");
        assert_eq!((stretch.ratio, stretch.out_of_range), (0.5, false));
    }

    /// T13 の A [1000,1300)・B [1300,1600) (くっつく)。 後ろは終わりの間。
    fn ratio_of_a(b_manual: (i64, u64)) -> (f64, bool) {
        let frames = standard_frames(&[(1000, 1600)], 3000);
        let map = resolve_default(
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1300, 1600), b_manual.0, b_manual.1),
            ],
            Some(&frames),
            3000,
        );
        assert_covers(&map, 3000);
        let stretch = map.notes()[0].stretch.expect("A は伸ばせる");
        (stretch.ratio, stretch.out_of_range)
    }

    #[test]
    fn stretch_ratio_and_range() {
        // 伸ばし部分は A の [1050,1300) の 250。 B が 1550 なら 500、1551 なら 501。
        assert_eq!(ratio_of_a((1550, 300)), (2.0, false));
        assert_eq!(ratio_of_a((1551, 300)), (2.004, true));
        // 縮める側の端。 B が 1175 なら 125、1174 なら 124。
        assert_eq!(ratio_of_a((1175, 300)), (0.5, false));
        assert_eq!(ratio_of_a((1174, 300)), (0.496, true));
    }

    #[test]
    fn stretch_ratio_is_one_for_unchanged_length_and_none_when_not_stretchable() {
        // A (1000-1300)・B (1300-1600) がくっつく。 B を動かすと B は長さ不変で伸縮比 1.0。
        // D [2000,2300) は有声の部分がなく、伸ばせない。
        let frames = frames(
            &[
                (1000, FrameClass::Silence, -60.0),
                (600, FrameClass::Voiced, -10.0),
                (400, FrameClass::Silence, -60.0),
                (300, FrameClass::Unvoiced, -10.0),
                (700, FrameClass::Silence, -60.0),
            ],
            1,
        );
        let map = resolve_default(
            vec![
                note(1, 1000, 1300),
                with_manual(note(2, 1300, 1600), 1400, 300),
                note(3, 2000, 2300),
            ],
            Some(&frames),
            3000,
        );
        let ratios: Vec<Option<(f64, bool)>> = map
            .notes()
            .iter()
            .map(|n| n.stretch.map(|s| (s.ratio, s.out_of_range)))
            .collect();
        assert_eq!(ratios, vec![Some((1.4, false)), Some((1.0, false)), None]);
        assert_eq!(map.note(NoteId(3)).and_then(|n| n.stretch), None);
    }

    /// 有声の子音の基準の場面のフレーム。 1000 Hz・ホップ 5、有声 (F0 6000) [0, 900)・無音 [900, 1200)。
    /// `dips` のフレームを 5900 にする。
    fn dipped_frames(dips: &[Range<usize>]) -> AnalysisFrames {
        let base = frames(
            &[
                (180, FrameClass::Voiced, -10.0),
                (60, FrameClass::Silence, -60.0),
            ],
            5,
        );
        let paints: Vec<_> = dips.iter().map(|dip| (dip.clone(), 5900.0)).collect();
        with_f0(&base, &paints)
    }

    /// A と B の境の手前の谷。 [235, 300) (65 ms)。
    const DIP_BEFORE_B: Range<usize> = 47..60;

    /// B と C の境の手前の谷。 [535, 600)。
    const DIP_BEFORE_C: Range<usize> = 107..120;

    /// A [0,300)・B [300,600)・C [600,900) (くっつく)。 B は手で決めた音符。
    fn abc(b_manual: (i64, u64)) -> Vec<crate::Note> {
        vec![
            note(1, 0, 300),
            with_manual(note(2, 300, 600), b_manual.0, b_manual.1),
            note(3, 600, 900),
        ]
    }

    fn stretch(source: (u64, u64), output: (i64, u64)) -> TimeSegment {
        seg(source, output, SegmentKind::VowelStretch)
    }

    #[test]
    fn voiced_consonant_moves_with_the_next_note() {
        let analysis = dipped_frames(&[DIP_BEFORE_B]);
        // B を +40。 A の母音の残り [50,235) だけが伸び、子音 [235,300) から B の出だしまで一続き。
        let later = [
            identity_seg(0, 50, 0),
            stretch((50, 235), (50, 225)),
            identity_seg(235, 650, 40),
            stretch((650, 900), (690, 210)),
            identity_seg(900, 1200, 0),
        ];
        let map = resolve_default(abc((340, 300)), Some(&analysis), 1200);
        assert_eq!(map.segments(), &later);
        assert_covers(&map, 1200);
        // B を −40。
        let map = resolve_default(abc((260, 300)), Some(&analysis), 1200);
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 50, 0),
                stretch((50, 235), (50, 145)),
                identity_seg(235, 650, -40),
                stretch((650, 900), (610, 290)),
                identity_seg(900, 1200, 0),
            ]
        );
        assert_covers(&map, 1200);
        // B の長さだけを +30 して、B–C の境に谷を置く。 B の母音の残りだけが伸び、子音は C と同じずれ。
        let map = resolve_default(abc((300, 330)), Some(&dipped_frames(&[DIP_BEFORE_C])), 1200);
        assert_eq!(
            map.segments(),
            &[
                identity_seg(0, 350, 0),
                stretch((350, 535), (350, 215)),
                identity_seg(535, 650, 30),
                stretch((650, 900), (680, 220)),
                identity_seg(900, 1200, 0),
            ]
        );
        assert_covers(&map, 1200);
        // A と B の両方が手で決めた音符の組。
        let mut both = abc((340, 300));
        both[0] = with_manual(both[0].clone(), 0, 300);
        let map = resolve_default(both, Some(&analysis), 1200);
        assert_eq!(map.segments(), &later);
        // フレーズの境をまたぐくっついた境。
        let mut notes = abc((340, 300));
        let rest = notes.split_off(1);
        let map = resolve_in_phrases(vec![notes, rest], Some(&analysis), 1200);
        assert_eq!(map.segments(), &later);
    }

    #[test]
    fn the_segment_boundary_is_the_consonant_start() {
        let map = resolve_default(abc((340, 300)), Some(&dipped_frames(&[DIP_BEFORE_B])), 1200);
        assert_eq!(segment_at(&map, 234).kind, SegmentKind::VowelStretch);
        assert_eq!(
            segment_at(&map, 235).kind,
            SegmentKind::Identity {
                shift: FrameOffset(40)
            }
        );
        // 子音 [40,120) の始まりが A [0,120) の出だし [0,50) の中にある。 数えるのは出だしの後ろの 70 だけ。
        let analysis = with_f0(
            &frames(
                &[
                    (84, FrameClass::Voiced, -10.0),
                    (36, FrameClass::Silence, -60.0),
                ],
                5,
            ),
            &[(8..24, 5900.0)],
        );
        let notes = vec![note(1, 0, 120), with_manual(note(2, 120, 420), 160, 300)];
        let params = TimeMapParams::default();
        let layout = super::super::layout::layout_track(
            &notes.iter().collect::<Vec<_>>(),
            &analysis,
            600,
            &super::super::params::lengths(&params, SAMPLE_RATE),
        );
        assert_eq!(layout.notes[0].voiced_consonant_len, 70);
        // S = 70、T = 110。 母音を 50 残すので、1:1 は [100,120) の 20。
        let map = resolve_default(notes, Some(&analysis), 600);
        assert_eq!(map.segments()[1], stretch((50, 100), (50, 90)));
        assert_eq!(segment_at(&map, 99).kind, SegmentKind::VowelStretch);
        assert_eq!(
            segment_at(&map, 100).kind,
            SegmentKind::Identity {
                shift: FrameOffset(40)
            }
        );
    }

    /// 出だし [0, 50)・伸ばし部分 `parts`・有声の子音の長さ `c`・残す母音 50 の音符 [0, `src_end`) を、
    /// 開始 0・長さ `new_len` に置いたときの区分。
    fn note_segments(parts: &[(u64, u64)], src_end: u64, c: u64, new_len: u64) -> Vec<TimeSegment> {
        let note = NoteLayout {
            src: range(0, src_end),
            onset_end: SourceFrame(50),
            voiced_parts: parts
                .iter()
                .map(|&(start, end)| range(start, end))
                .collect(),
            min_len: 100,
            vowel_keep: 50,
            voiced_consonant_len: c,
        };
        let mut builder = Builder::default();
        push_note(
            &mut builder,
            &note,
            &Placement {
                start: 0,
                len: new_len,
            },
        );
        builder.segments
    }

    #[test]
    fn short_notes_keep_the_vowel_first() {
        // design doc の `### 1:1 で写す長さ` の表。 S = 200、C = 65、T = 240 は P = 65。
        assert_eq!(
            note_segments(&[(50, 250)], 250, 65, 290),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 185), (50, 175)),
                identity_seg(185, 250, 40),
            ]
        );
        // S = 100、C = 65、T = 140 は P = 50。
        assert_eq!(
            note_segments(&[(50, 150)], 150, 65, 190),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 100), (50, 90)),
                identity_seg(100, 150, 40),
            ]
        );
        // S = 100、C = 65、T = 70 は P = 20。
        assert_eq!(
            note_segments(&[(50, 150)], 150, 65, 120),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 130), (50, 50)),
                identity_seg(130, 150, -30),
            ]
        );
        // S = 50 (長さ 100 の音符) は、C と T がどれでも P = 0。
        for c in [0, 30, 50] {
            for t in [30, 80] {
                assert_eq!(
                    note_segments(&[(50, 100)], 100, c, 50 + t),
                    vec![identity_seg(0, 50, 0), stretch((50, 100), (50, t))],
                    "C {c}、T {t}"
                );
            }
        }
    }

    #[test]
    fn one_to_one_length_boundaries() {
        // S = 200、C = 65。 (T, P)。 min(S, T) − 50 が −1・0・1、C の 1 つ手前・ちょうど・1 つ先。
        for (t, p) in [(49, 0), (50, 0), (51, 1), (114, 64), (115, 65), (116, 65)] {
            let shift = i64::try_from(t).unwrap() - 200;
            let expected = if p == 0 {
                vec![identity_seg(0, 50, 0), stretch((50, 250), (50, t))]
            } else {
                vec![
                    identity_seg(0, 50, 0),
                    stretch((50, 250 - p), (50, t - p)),
                    identity_seg(250 - p, 250, shift),
                ]
            };
            assert_eq!(
                note_segments(&[(50, 250)], 250, 65, 50 + t),
                expected,
                "T {t}"
            );
        }
        // S が残す母音の長さ 50 の前後 (C = 40、T = S + 100)。
        assert_eq!(
            note_segments(&[(50, 99)], 99, 40, 199),
            vec![identity_seg(0, 50, 0), stretch((50, 99), (50, 149))]
        );
        assert_eq!(
            note_segments(&[(50, 100)], 100, 40, 200),
            vec![identity_seg(0, 50, 0), stretch((50, 100), (50, 150))]
        );
        assert_eq!(
            note_segments(&[(50, 101)], 101, 40, 201),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 100), (50, 150)),
                identity_seg(100, 101, 100),
            ]
        );
        // T を最短の 50 から S + 100 まで 1 ずつ変える。
        for (s, c) in [(200u64, 65u64), (100, 65), (120, 80), (51, 30)] {
            let mut previous = None;
            let mut longest = 0;
            for t in (50..=s + 100).filter(|&t| t != s) {
                let segments = note_segments(&[(50, 50 + s)], 50 + s, c, 50 + t);
                let last = segments.last().unwrap();
                let tail =
                    matches!(last.kind, SegmentKind::Identity { .. }) && last.source.start.0 >= 50;
                let p = if tail { len_of(last.source) } else { 0 };
                if let Some(previous) = previous {
                    assert!(
                        p.abs_diff(previous) <= 1,
                        "S {s}、C {c}、T {t}: {previous} → {p}"
                    );
                }
                if p > 0 {
                    let rest = &segments[1];
                    assert!(
                        len_of(rest.source) >= 50 && rest.output.len.0 >= 50,
                        "S {s}、C {c}、T {t}: {segments:?}"
                    );
                }
                previous = Some(p);
                longest = longest.max(p);
            }
            // P は C か S − 50 まで伸びる。
            assert_eq!(longest, c.min(s - 50), "S {s}、C {c}");
        }
    }

    #[test]
    fn the_tail_of_the_last_vowel_part_is_one_to_one() {
        // 伸ばし部分 [50,150)・[160,200) (間の [150,160) は無声)。 S = 140。
        // P が最後の部分の全体 (C = 40、T = 180)。 残りの部分は 1 つになる。
        assert_eq!(
            note_segments(&[(50, 150), (160, 200)], 200, 40, 240),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 150), (50, 140)),
                identity_seg(150, 200, 40),
            ]
        );
        // 縮める向き (C = 40、T = 90 で P = 40)。
        assert_eq!(
            note_segments(&[(50, 150), (160, 200)], 200, 40, 150),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 150), (50, 50)),
                identity_seg(150, 200, -50),
            ]
        );
        // P が最後の部分の一部 (C = 20、T = 260)。 残りの [100, 20] は同じ比 2 で伸びる。
        assert_eq!(
            note_segments(&[(50, 150), (160, 200)], 200, 20, 320),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 150), (50, 200)),
                identity_seg(150, 160, 100),
                stretch((160, 180), (260, 40)),
                identity_seg(180, 200, 120),
            ]
        );
        // 母音を残す分で P が 20 に切られる (C = 40、T = 70)。
        assert_eq!(
            note_segments(&[(50, 150), (160, 200)], 200, 40, 130),
            vec![
                identity_seg(0, 50, 0),
                stretch((50, 150), (50, 41)),
                identity_seg(150, 160, -59),
                stretch((160, 180), (101, 9)),
                identity_seg(180, 200, -70),
            ]
        );
    }

    #[test]
    fn a_boundary_inside_a_frame_keeps_one_segment() {
        // A [0,302)・B [302,602)。 境目はフレーム 60 ([300,305)) の途中。
        let notes = || vec![note(1, 0, 302), with_manual(note(2, 302, 602), 342, 300)];
        // フレーム 60 が有声。
        let voiced = dipped_frames(&[DIP_BEFORE_B]);
        // フレーム 60 が無声。
        let unvoiced = with_f0(
            &frames(
                &[
                    (60, FrameClass::Voiced, -10.0),
                    (1, FrameClass::Unvoiced, -20.0),
                    (119, FrameClass::Voiced, -10.0),
                    (60, FrameClass::Silence, -60.0),
                ],
                5,
            ),
            &[(DIP_BEFORE_B, 5900.0)],
        );
        for analysis in [voiced, unvoiced] {
            let map = resolve_default(notes(), Some(&analysis), 1200);
            assert_eq!(map.segments()[1], stretch((50, 235), (50, 225)));
            let tail = &map.segments()[2];
            assert_eq!(tail.source.start, SourceFrame(235));
            assert_eq!(
                tail.kind,
                SegmentKind::Identity {
                    shift: FrameOffset(40)
                }
            );
            // B の出だし [302,352) の終わりまで一続き。
            assert!(tail.source.end.0 >= 352, "{:?}", map.segments());
            assert_covers(&map, 1200);
        }
    }

    #[test]
    fn moving_both_notes_keeps_the_segments() {
        // 曲の頭の間 [0,100) の後ろの A [100,400)・B [400,700)。 谷は A の終わりの手前の [335,400)。
        let analysis = with_f0(
            &frames(
                &[
                    (20, FrameClass::Silence, -60.0),
                    (120, FrameClass::Voiced, -10.0),
                    (100, FrameClass::Silence, -60.0),
                ],
                5,
            ),
            &[(67..80, 5900.0)],
        );
        let both = || {
            vec![
                with_manual(note(1, 100, 400), 140, 300),
                with_manual(note(2, 400, 700), 440, 300),
            ]
        };
        let only_b = || vec![note(1, 100, 400), with_manual(note(2, 400, 700), 440, 300)];
        let limit_zero = TimeMapParams {
            voiced_consonant_max_ms: 0,
            ..TimeMapParams::default()
        };
        let resolve = |notes: Vec<crate::Note>, params: &TimeMapParams| {
            resolve_with(vec![notes], Some(&analysis), 1200, params)
        };
        // B だけを動かすと子音が 1:1 になる (この場面には子音がある)。
        assert_ne!(
            resolve(only_b(), &TimeMapParams::default()).segments(),
            resolve(only_b(), &limit_zero).segments()
        );
        // A と B を同じ量だけ動かすと、上限 0 と同じ区分になる。
        let map = resolve(both(), &TimeMapParams::default());
        assert_eq!(map.note(NoteId(1)).map(|n| n.span), Some(span(140, 300)));
        assert_eq!(map.note(NoteId(2)).map(|n| n.span), Some(span(440, 300)));
        assert_eq!(map.segments(), resolve(both(), &limit_zero).segments());
    }

    #[test]
    fn identity_map_has_no_stretch() {
        let frames = standard_frames(&[(1000, 1300)], 3000);
        let map = resolve_default(vec![note(1, 1000, 1300)], Some(&frames), 3000);
        assert_eq!(map.notes()[0].stretch, None);
        let map = resolve_default(
            vec![with_manual(note(1, 1000, 1300), 1100, 300)],
            None,
            3000,
        );
        assert_eq!(map.notes()[0].stretch, None);
    }

    #[test]
    fn same_move_is_one_identity() {
        // A・B・C (くっつく) を全部 +100 動かす。
        let frames = standard_frames(&[(1000, 1900)], 3000);
        let map = resolve_default(
            vec![
                with_manual(note(1, 1000, 1300), 1100, 300),
                with_manual(note(2, 1300, 1600), 1400, 300),
                with_manual(note(3, 1600, 1900), 1700, 300),
            ],
            Some(&frames),
            3000,
        );
        assert_eq!(
            map.segments(),
            &[
                seg((0, 1000), (0, 1100), extend((0, 1000))),
                identity_seg(1000, 1905, 100),
                seg((1905, 3000), (2005, 995), SegmentKind::GapShrink),
            ]
        );
        assert_covers(&map, 3000);
        assert!(map.has_time_edit());
        assert!(map.has_time_edit_in(range(1000, 1900)));
        assert!(map.has_time_edit_in(range(2000, 2500)));
        assert!(map.has_time_edit_in(range(0, 10)));
    }

    #[test]
    fn has_time_edit_in_ignores_identity_ranges() {
        let (notes, frames) = glued_scene((1400, 300));
        let map = resolve_default(notes, Some(&frames), 3000);
        assert!(map.has_time_edit());
        // 動かない頭と、C の後ろ (E を含む) は編集なし。 母音の伸縮の区分には 1 フレームでも重なれば真。
        assert!(!map.has_time_edit_in(range(0, 1050)));
        assert!(map.has_time_edit_in(range(0, 1051)));
        assert!(map.has_time_edit_in(range(1049, 1051)));
        assert!(map.has_time_edit_in(range(1300, 1301)));
        assert!(!map.has_time_edit_in(range(1900, 3000)));
        assert!(map.has_time_edit_in(range(1899, 3000)));
    }

    #[test]
    fn segments_cover_when_note_edges_are_inside_a_frame() {
        // ホップ 10。 音符 [1005,1305)・[1305,1605) の端はフレーム [1000,1010) と [1300,1310) の途中。
        let analysis = frames(
            &[
                (101, FrameClass::Silence, -60.0),
                (60, FrameClass::Voiced, -10.0),
                (139, FrameClass::Silence, -60.0),
            ],
            10,
        );
        let boundaries = |map: &TimeMap| -> Vec<u64> {
            map.segments()
                .iter()
                .flat_map(|s| [s.source.start.0, s.source.end.0])
                .collect()
        };
        // B だけ +50: A の母音の伸縮が 1305 で終わる。
        let map = resolve_default(
            vec![
                note(1, 1005, 1305),
                with_manual(note(2, 1305, 1605), 1355, 300),
            ],
            Some(&analysis),
            3000,
        );
        assert_covers(&map, 3000);
        assert!(boundaries(&map).contains(&1305), "{:?}", map.segments());
        assert_eq!(segment_at(&map, 1304).kind, SegmentKind::VowelStretch);
        assert_eq!(
            segment_at(&map, 1305).kind,
            SegmentKind::Identity {
                shift: FrameOffset(50)
            }
        );
        // A・B を両方 +50: 頭の間の最も静かな所が音符の端 1005 で終わる。
        let map = resolve_default(
            vec![
                with_manual(note(1, 1005, 1305), 1055, 300),
                with_manual(note(2, 1305, 1605), 1355, 300),
            ],
            Some(&analysis),
            3000,
        );
        assert_covers(&map, 3000);
        assert!(boundaries(&map).contains(&1005), "{:?}", map.segments());
        assert_eq!(
            segment_at(&map, 1004).kind,
            SegmentKind::GapExtend {
                material: range(0, 1005)
            }
        );
        assert_eq!(
            segment_at(&map, 1005).kind,
            SegmentKind::Identity {
                shift: FrameOffset(50)
            }
        );
    }
}
