//! 時間マップの 1 段目。 自動の値だけで決まる配置 (P1) を求める (design doc `### 時間マップの 2 段`)。
//! `timing.manual` は読まない。 結果は保存せず、毎回求める。

use crate::OutputSpan;

use super::offsets::{OffsetRange, decide_offsets};
use super::resolve::{GapLimits, NoteLimits, Placement, to_u64};

/// 自動の値 (`quantizes`) だけで決まる配置。 `notes`・`gaps` は `PlacementSolver` のもの (`gaps` は音符 + 1)、
/// `quantizes` は `notes` と同じ順と件数。 計算量は音符の数に比例する。
///
/// 開始は、もとの開始と自動の値の開始の間で、限界 (最短の長さ、間の長さと G、曲の頭と終わり) を守るように決める。
/// 自動の値のない音符の開始は動かない。 重なる音符など、もとの配置が限界を満たさない壊れた入力では、panic せず、
/// 解がなければもとの配置を返す。
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "時間マップにつなぐ (#266 の Task 3) まで呼び出し元がない"
    )
)]
pub(crate) fn quantized_placements(
    notes: &[NoteLimits],
    gaps: &[GapLimits],
    source_len: u64,
    quantizes: &[Option<OutputSpan>],
) -> Vec<Placement> {
    // 件数が違うのは呼び出し側の誤り。
    debug_assert_eq!(gaps.len(), notes.len() + 1);
    debug_assert_eq!(quantizes.len(), notes.len());
    let count = notes.len();
    let total = i128::from(source_len);
    let src_start = |i: usize| i128::from(notes[i].src.start.0);
    let src_len = |i: usize| i128::from(notes[i].src.len().0);
    let fixed = OffsetRange { lo: 0, hi: 0 };

    // 動く量は、0 と「自動の値の開始 − もとの開始」の間。
    let targets: Vec<i128> = (0..count)
        .map(|i| quantizes[i].map_or(0, |value| i128::from(value.start.0) - src_start(i)))
        .collect();
    let mut own: Vec<OffsetRange> = targets
        .iter()
        .map(|&target| OffsetRange {
            lo: target.min(0),
            hi: target.max(0),
        })
        .collect();
    // 曲の頭。
    if let Some(first) = own.first_mut() {
        let head = gaps[0];
        let limit = if head.keeps_len() {
            fixed
        } else {
            OffsetRange {
                lo: i128::from(head.limit_len) - src_start(0),
                hi: i128::MAX,
            }
        };
        first.lo = first.lo.max(limit.lo);
        first.hi = first.hi.min(limit.hi);
    }
    // 曲の終わり。 最後の音符は、動くことでは縮めない。 終わりの間が 0 フレームなら終わりを固定する。
    if let Some(last) = own.last_mut() {
        let i = count - 1;
        let tail = gaps[count];
        if !tail.keeps_len() {
            let hi = total - i128::from(tail.limit_len) - src_len(i) - src_start(i);
            last.hi = last.hi.min(hi);
        } else if notes[i].stretchable {
            last.hi = last
                .hi
                .min(total - i128::from(notes[i].min_len) - src_start(i));
        } else {
            last.lo = last.lo.max(fixed.lo);
            last.hi = last.hi.min(fixed.hi);
        }
    }
    // 隣どうし: 次の開始 − 前の開始が、前の音符の最も短い長さと、間の最も短い長さの和以上。
    let steps: Vec<OffsetRange> = (1..count)
        .map(|next| {
            let previous = next - 1;
            let note = &notes[previous];
            let gap = &gaps[next];
            if gap.keeps_len() && !note.stretchable {
                return fixed;
            }
            let shortest = if note.stretchable {
                i128::from(note.min_len)
            } else {
                src_len(previous)
            };
            let distance = src_start(next) - src_start(previous);
            OffsetRange {
                lo: shortest + i128::from(gap.shortest_len()) - distance,
                hi: i128::MAX,
            }
        })
        .collect();

    let Some(offsets) = decide_offsets(&own, &steps, &targets) else {
        return (0..count)
            .map(|i| Placement {
                start: to_u64(src_start(i)),
                len: to_u64(src_len(i)),
            })
            .collect();
    };
    let starts: Vec<i128> = (0..count).map(|i| src_start(i) + offsets[i]).collect();

    // 終わり。
    (0..count)
        .map(|i| {
            let start = starts[i];
            let next = starts.get(i + 1).copied().unwrap_or(total);
            let gap = &gaps[i + 1];
            let len = if gap.keeps_len() {
                next - i128::from(gap.len) - start
            } else if notes[i].stretchable {
                let desired = quantizes[i].map_or(src_len(i), |value| i128::from(value.len.0));
                let room = next - i128::from(gap.limit_len) - start;
                desired.min(room).max(i128::from(notes[i].min_len))
            } else {
                src_len(i)
            };
            Placement {
                start: to_u64(start),
                len: to_u64(len),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::TimeMapInput;
    use super::super::fixture::*;
    use super::super::params::TimeMapParams;
    use super::super::resolve::PlacementSolver;
    use super::*;
    use crate::{AnalysisFrames, FrameCount, NoteId, SourceFrame, SourceRange, TrackFrame};

    /// (元の開始, 元の終わり, 自動の値の (開始, 長さ))。
    type Spec = (u64, u64, Option<(i64, u64)>);

    fn span(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    fn pairs(placements: &[Placement]) -> Vec<(u64, u64)> {
        placements.iter().map(|p| (p.start, p.len)).collect()
    }

    /// 配置の材料を解析のフレームから求めて、1 段目を解く。
    fn place_with(frames: &AnalysisFrames, spec: &[Spec], n: u64) -> Vec<(u64, u64)> {
        let notes = spec
            .iter()
            .enumerate()
            .map(|(i, &(start, end, _))| note(i as u64 + 1, start, end))
            .collect();
        let phrases = phrases(notes);
        let params = TimeMapParams::default();
        let solver = PlacementSolver::new(&TimeMapInput {
            phrases: &phrases,
            frames: Some(frames),
            source_len: FrameCount(n),
            sample_rate: SAMPLE_RATE,
            params: &params,
        })
        .expect("順に並んだ音符");
        let quantizes: Vec<Option<OutputSpan>> = spec
            .iter()
            .map(|&(_, _, value)| value.map(|(start, len)| span(start, len)))
            .collect();
        pairs(&quantized_placements(
            solver.notes(),
            solver.gaps(),
            n,
            &quantizes,
        ))
    }

    /// 音符の中が `Voiced`、間が `Silence` の標準のフレームで解く。
    fn place(spec: &[Spec], n: u64) -> Vec<(u64, u64)> {
        let ranges: Vec<(u64, u64)> = spec.iter().map(|&(start, end, _)| (start, end)).collect();
        place_with(&standard_frames(&ranges, n), spec, n)
    }

    #[test]
    fn values_within_limits_are_placed_as_they_are() {
        let spec = [
            (1000, 1300, Some((1050, 280))),
            (1600, 1900, None),
            (2200, 2500, Some((2100, 350))),
        ];
        assert_eq!(place(&spec, 3000), [(1050, 280), (1600, 300), (2100, 350)]);
    }

    #[test]
    fn a_long_gap_shrinks_down_to_its_limit() {
        // A [1000,1300)、B [1400,1700)。 間 100 の G は 10。
        let a = |start| {
            place(
                &[(1000, 1300, Some((start, 300))), (1400, 1700, None)],
                3000,
            )
        };
        assert_eq!(a(1090), [(1090, 300), (1400, 300)]);
        assert_eq!(a(1091), [(1091, 299), (1400, 300)]);
        let b = |start| {
            place(
                &[(1000, 1300, None), (1400, 1700, Some((start, 300)))],
                3000,
            )
        };
        assert_eq!(b(1310), [(1000, 300), (1310, 300)]);
        assert_eq!(b(1309), [(1000, 299), (1309, 300)]);
    }

    #[test]
    fn a_gap_up_to_the_short_max_keeps_its_len() {
        // 間 10 (上限ちょうど) は長さを保つので、A が伸び縮みする。 11 は長い間で、G の 10 まで縮み、延びる。
        let b = |b_src: u64, start| {
            place(
                &[(1000, 1300, None), (b_src, b_src + 300, Some((start, 300)))],
                3000,
            )
        };
        assert_eq!(b(1310, 1360), [(1000, 350), (1360, 300)]);
        assert_eq!(b(1310, 1260), [(1000, 250), (1260, 300)]);
        assert_eq!(b(1311, 1361), [(1000, 300), (1361, 300)]);
        assert_eq!(b(1311, 1261), [(1000, 251), (1261, 300)]);
    }

    #[test]
    fn neighbors_stop_at_their_min_len() {
        // 最短の長さは 100。 くっついた境と、短い間 10。
        for gap in [0u64, 10] {
            let b_src = 1300 + gap;
            let b = |start| {
                place(
                    &[(1000, 1300, None), (b_src, b_src + 300, Some((start, 300)))],
                    3000,
                )
            };
            let limit = 1100 + gap;
            let start = i64::try_from(limit).expect("小さい値");
            assert_eq!(b(start), [(1000, 100), (limit, 300)], "間 {gap}");
            assert_eq!(b(start - 1), [(1000, 100), (limit, 300)], "間 {gap}");
        }
        let a = |start| {
            place(
                &[(1000, 1300, Some((start, 300))), (1300, 1600, None)],
                3000,
            )
        };
        assert_eq!(a(1200), [(1200, 100), (1300, 300)]);
        assert_eq!(a(1201), [(1200, 100), (1300, 300)]);
    }

    #[test]
    fn notes_without_a_value_keep_their_starts() {
        // A と B はくっつき、B と C は短い間 10、C と D は長い間 90。
        let scene = |b: Option<(i64, u64)>, c: Option<(i64, u64)>| {
            place(
                &[
                    (1000, 1300, None),
                    (1300, 1600, b),
                    (1610, 1910, c),
                    (2000, 2300, None),
                ],
                3000,
            )
        };
        assert_eq!(
            scene(Some((1340, 300)), None),
            [(1000, 340), (1340, 260), (1610, 300), (2000, 300)]
        );
        assert_eq!(
            scene(Some((1260, 300)), None),
            [(1000, 260), (1260, 340), (1610, 300), (2000, 300)]
        );
        // 短い間の長さは変わらず、C と D の間は縮む。
        assert_eq!(
            scene(None, Some((1650, 300))),
            [(1000, 300), (1300, 340), (1650, 300), (2000, 300)]
        );
        // 前へ動かすと、C と D の間が延びる。
        assert_eq!(
            scene(None, Some((1560, 300))),
            [(1000, 300), (1300, 250), (1560, 300), (2000, 300)]
        );
    }

    #[test]
    fn head_gaps_of_zero_and_one_frame() {
        assert_eq!(place(&[(0, 300, Some((10, 300)))], 3000), [(0, 300)]);
        // 開始は動かなくても、値の長さは使う。
        assert_eq!(place(&[(0, 300, Some((10, 350)))], 3000), [(0, 350)]);
        // 1 フレームの間の G は 1。
        assert_eq!(place(&[(1, 301, Some((0, 300)))], 3000), [(1, 300)]);
        assert_eq!(place(&[(1, 301, Some((50, 300)))], 3000), [(50, 300)]);
        // G は 5。
        assert_eq!(place(&[(1000, 1300, Some((0, 300)))], 3000), [(5, 300)]);
    }

    #[test]
    fn tail_gaps_of_zero_and_one_frame() {
        // 終わりの間が 0 フレーム: 終わりを固定し、伸ばせる音符は最短の長さまで後ろへ動ける。
        let fixed = |start| place(&[(1600, 1900, Some((start, 300)))], 1900);
        assert_eq!(fixed(1550), [(1550, 350)]);
        assert_eq!(fixed(1650), [(1650, 250)]);
        assert_eq!(fixed(1800), [(1800, 100)]);
        assert_eq!(fixed(1801), [(1800, 100)]);
        // 1 フレーム: G は 1 で、最後の音符を縮めないので後ろへは動けない。
        let one = |start| place(&[(1600, 1900, Some((start, 300)))], 1901);
        assert_eq!(one(1601), [(1600, 300)]);
        assert_eq!(one(1590), [(1590, 300)]);
    }

    #[test]
    fn the_last_note_is_not_shortened_by_moving() {
        // 終わりの間の G は 10。
        let at = |start, len| place(&[(1600, 1900, Some((start, len)))], 3000);
        assert_eq!(at(2690, 300), [(2690, 300)]);
        assert_eq!(at(2691, 300), [(2690, 300)]);
        // 長さは、G になる長さまでと、最短の長さ以上。
        assert_eq!(at(2000, 1500), [(2000, 990)]);
        assert_eq!(at(1600, 10), [(1600, 100)]);
        assert_eq!(at(1600, 0), [(1600, 100)]);
    }

    #[test]
    fn unstretchable_notes_keep_their_len() {
        // 長さ 40 は出だしだけなので伸ばせない。
        assert_eq!(
            place(&[(1000, 1040, Some((1100, 500)))], 3000),
            [(1100, 40)]
        );
        // 長い間の手前: 間が G (10) になる所まで。
        let long = |start| place(&[(1000, 1040, Some((start, 40))), (1100, 1400, None)], 3000);
        assert_eq!(long(1050), [(1050, 40), (1100, 300)]);
        assert_eq!(long(1051), [(1050, 40), (1100, 300)]);
        // くっついた次の音符が動かなければ、伸ばせない音符も動けない。 同じ向きに動けば、同じ量だけ動く。
        let short = |next: Option<(i64, u64)>| {
            place(
                &[
                    (1000, 1300, None),
                    (1300, 1340, Some((1320, 40))),
                    (1340, 1640, next),
                ],
                3000,
            )
        };
        assert_eq!(short(None), [(1000, 300), (1300, 40), (1340, 300)]);
        assert_eq!(
            short(Some((1370, 300))),
            [(1000, 320), (1320, 40), (1360, 300)]
        );
    }

    #[test]
    fn without_values_every_note_stays_at_src() {
        // 最後の音符は音源の長さで切られる。
        let spec = [
            (0, 300, None),
            (300, 340, None),
            (350, 700, None),
            (900, 1200, None),
        ];
        assert_eq!(
            place(&spec, 1000),
            [(0, 300), (300, 40), (350, 350), (900, 100)]
        );
        assert_eq!(place(&[], 1000), []);
    }

    #[test]
    fn extreme_values_stay_inside_the_track() {
        let extremes = [
            (i64::MIN, 0),
            (i64::MIN, u64::MAX),
            (i64::MAX, 0),
            (i64::MAX, u64::MAX),
            (-1, 1),
            (3001, u64::MAX),
        ];
        for first in extremes {
            for second in extremes {
                let spec = [
                    (1000, 1300, Some(first)),
                    (1300, 1340, Some(second)),
                    (1350, 1650, Some(first)),
                    (2000, 2300, Some(second)),
                ];
                let placed = place(&spec, 3000);
                assert_eq!(placed.len(), 4, "{first:?} {second:?}");
                let mut cursor = 0;
                for (&(start, len), min) in placed.iter().zip([100, 40, 100, 100]) {
                    assert!(
                        start >= cursor && len >= min,
                        "{first:?} {second:?}: {placed:?}"
                    );
                    cursor = start + len;
                }
                assert!(cursor <= 3000, "{first:?} {second:?}: {placed:?}");
                assert_eq!(placed[1].1, 40, "{first:?} {second:?}: {placed:?}");
            }
        }
    }

    fn limits(start: u64, end: u64, min_len: u64, stretchable: bool) -> NoteLimits {
        NoteLimits {
            id: NoteId(1),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            min_len,
            stretchable,
        }
    }

    fn gap(len: u64, limit_len: u64, is_short: bool) -> GapLimits {
        GapLimits {
            len,
            limit_len,
            is_short,
        }
    }

    #[test]
    fn overlapping_and_huge_inputs_do_not_panic() {
        // 重なる音符 (壊れた入力) は、条件を満たす配置がないので `src` のまま。
        let notes = [limits(0, 10, 10, true), limits(5, 15, 10, true)];
        let gaps = [gap(0, 0, false); 3];
        let quantizes = [Some(span(3, 10)), None];
        assert_eq!(
            pairs(&quantized_placements(&notes, &gaps, 15, &quantizes)),
            [(0, 10), (5, 10)]
        );
        // 音源の長さが整数型の最大。
        let notes = [limits(u64::MAX - 100, u64::MAX - 50, 10, true)];
        let gaps = [gap(u64::MAX - 100, 0, false), gap(50, 1, false)];
        for value in [span(i64::MIN, u64::MAX), span(i64::MAX, 0)] {
            let placed = quantized_placements(&notes, &gaps, u64::MAX, &[Some(value)]);
            assert_eq!(placed.len(), 1);
            assert!(placed[0].len >= 10, "{placed:?}");
        }
    }

    /// 総当たりの音符の長さと、伸ばせる音符の最短の長さ。
    const SMALL_LEN: u64 = 5;
    const SMALL_MIN: u64 = 2;

    /// 総当たりの音符の間。 くっついた境、短い間、短い間より長い間 (G 2)。
    const BOUNDARIES: [GapLimits; 3] = [
        GapLimits {
            len: 0,
            limit_len: 0,
            is_short: false,
        },
        GapLimits {
            len: 2,
            limit_len: 1,
            is_short: true,
        },
        GapLimits {
            len: 5,
            limit_len: 2,
            is_short: false,
        },
    ];

    /// 長さ 5 の音符の小さい曲。 `head`・`tail` は頭と終わりの間の長さ (G も同じ)。 戻り値の最後は音源の長さ。
    fn small_song(
        stretchable: &[bool],
        boundaries: &[GapLimits],
        head: u64,
        tail: u64,
    ) -> (Vec<NoteLimits>, Vec<GapLimits>, u64) {
        let mut notes = Vec::new();
        let mut gaps = vec![gap(head, head, false)];
        let mut cursor = head;
        for (i, &stretchable) in stretchable.iter().enumerate() {
            if i > 0 {
                gaps.push(boundaries[i - 1]);
                cursor += boundaries[i - 1].len;
            }
            let min_len = if stretchable { SMALL_MIN } else { SMALL_LEN };
            notes.push(limits(cursor, cursor + SMALL_LEN, min_len, stretchable));
            cursor += SMALL_LEN;
        }
        gaps.push(gap(tail, tail, false));
        (notes, gaps, cursor + tail)
    }

    /// 参照の実装 (音符 3 個まで)。 開始の全候補を位置の条件で調べ、0 と狙いに最も近い値の間にある解から、
    /// 前の音符から順に狙いに近いものを選ぶ。 解がなければ `None`。
    fn reference(
        notes: &[NoteLimits],
        gaps: &[GapLimits],
        n: u64,
        quantizes: &[Option<OutputSpan>],
        solutions: &mut Vec<[i128; 3]>,
    ) -> Option<Vec<Placement>> {
        let count = notes.len();
        let total = i128::from(n);
        let src = |i: usize| i128::from(notes[i].src.start.0);
        let src_len = |i: usize| i128::from(notes[i].src.end.0 - notes[i].src.start.0);
        let keeps = |g: GapLimits| g.len == 0 || g.is_short;
        let mut targets = [0i128; 3];
        for (i, value) in quantizes.iter().enumerate() {
            targets[i] = value.map_or(0, |v| i128::from(v.start.0) - src(i));
        }
        let valid = |x: &[i128; 3]| {
            let start = |i: usize| src(i) + x[i];
            let head = gaps[0];
            if head.len == 0 && x[0] != 0 || head.len > 0 && start(0) < i128::from(head.limit_len) {
                return false;
            }
            (0..count).all(|i| {
                let g = gaps[i + 1];
                let min = i128::from(notes[i].min_len);
                if i + 1 < count && keeps(g) {
                    let room = start(i + 1) - start(i) - i128::from(g.len);
                    if notes[i].stretchable {
                        room >= min
                    } else {
                        room == src_len(i)
                    }
                } else if i + 1 < count {
                    let shortest = if notes[i].stretchable {
                        min
                    } else {
                        src_len(i)
                    };
                    start(i + 1) - start(i) - i128::from(g.limit_len) >= shortest
                } else if g.len == 0 {
                    let room = total - start(i);
                    if notes[i].stretchable {
                        room >= min
                    } else {
                        room == src_len(i)
                    }
                } else {
                    total - start(i) - i128::from(g.limit_len) >= src_len(i)
                }
            })
        };
        let bounds = |i: usize| (targets[i].min(0), targets[i].max(0));
        let (a, b, c) = (bounds(0), bounds(1), bounds(2));
        solutions.clear();
        for x0 in a.0..=a.1 {
            for x1 in b.0..=b.1 {
                for x2 in c.0..=c.1 {
                    let x = [x0, x1, x2];
                    if valid(&x) {
                        solutions.push(x);
                    }
                }
            }
        }
        let mut boxes = [(0i128, 0i128); 3];
        for (i, slot) in boxes.iter_mut().enumerate() {
            let nearest = |value: i128| {
                solutions
                    .iter()
                    .map(|x| x[i])
                    .min_by_key(|&v| (v - value).abs())
            };
            let (z, c) = (nearest(0)?, nearest(targets[i])?);
            *slot = (z.min(c), z.max(c));
        }
        let x = solutions
            .iter()
            .filter(|x| {
                x.iter()
                    .zip(&boxes)
                    .all(|(&v, &(lo, hi))| lo <= v && v <= hi)
            })
            .min_by_key(|x| {
                [
                    (x[0] - targets[0]).abs(),
                    (x[1] - targets[1]).abs(),
                    (x[2] - targets[2]).abs(),
                ]
            })?;
        let placements = (0..count)
            .map(|i| {
                let start = src(i) + x[i];
                let next = if i + 1 < count {
                    src(i + 1) + x[i + 1]
                } else {
                    total
                };
                let g = gaps[i + 1];
                let len = if keeps(g) {
                    next - i128::from(g.len) - start
                } else if notes[i].stretchable {
                    let desired = quantizes[i].map_or(src_len(i), |v| i128::from(v.len.0));
                    let room = next - i128::from(g.limit_len) - start;
                    desired.min(room).max(i128::from(notes[i].min_len))
                } else {
                    src_len(i)
                };
                Placement {
                    start: u64::try_from(start).expect("0 以上"),
                    len: u64::try_from(len).expect("0 以上"),
                }
            })
            .collect();
        Some(placements)
    }

    /// 1 つの場面で、参照の実装と一致し、限界を守り、動く量が 0 と値の間にあることを確かめる。
    fn check_case(
        notes: &[NoteLimits],
        gaps: &[GapLimits],
        n: u64,
        quantizes: &[Option<OutputSpan>],
        solutions: &mut Vec<[i128; 3]>,
    ) {
        let context = || format!("{notes:?} {gaps:?} n {n} {quantizes:?}");
        let placed = quantized_placements(notes, gaps, n, quantizes);
        let expected = reference(notes, gaps, n, quantizes, solutions);
        assert_eq!(Some(&placed), expected.as_ref(), "{}", context());
        let mut cursor = 0;
        for (i, p) in placed.iter().enumerate() {
            let before = gaps[i];
            let space = p.start.checked_sub(cursor);
            let kept = before.len == 0 || before.is_short;
            let ok = match space {
                Some(space) if i > 0 && kept => space == before.len,
                // 曲の頭の 0 フレームの間は `limit_len` も 0。
                Some(space) => space >= before.limit_len,
                None => false,
            };
            assert!(ok, "前の間: {placed:?} {}", context());
            assert!(p.len >= notes[i].min_len, "最短: {placed:?} {}", context());
            if !notes[i].stretchable {
                assert_eq!(p.len, SMALL_LEN, "伸ばせない: {}", context());
            }
            let src = notes[i].src.start.0 as i64;
            let moved = p.start as i64 - src;
            let wished = quantizes[i].map_or(0, |v| v.start.0 - src);
            assert!(
                wished.min(0) <= moved && moved <= wished.max(0),
                "動く量: {placed:?} {}",
                context()
            );
            cursor = p.start + p.len;
        }
        let tail = gaps[notes.len()];
        assert!(
            cursor <= n && n - cursor >= tail.limit_len,
            "終わりの間: {placed:?} {}",
            context()
        );
    }

    /// `radix` 進数で `digits` 桁の、すべての並び。
    fn every(radix: usize, digits: usize) -> impl Iterator<Item = Vec<usize>> {
        let count = radix.pow(u32::try_from(digits).expect("小さい数"));
        (0..count).map(move |code| {
            let mut code = code;
            (0..digits)
                .map(|_| {
                    let digit = code % radix;
                    code /= radix;
                    digit
                })
                .collect()
        })
    }

    /// 音符 `count` 個の小さい曲の総当たり。 動く量は -6..=6、値の長さは `lens` のどれか。 比べた数を返す。
    fn compare_small_songs(count: usize, lens: &[u64]) -> usize {
        let mut solutions = Vec::new();
        let mut compared = 0;
        for shape in every(2, count) {
            let stretchable: Vec<bool> = shape.iter().map(|&s| s == 0).collect();
            for boundary in every(BOUNDARIES.len(), count - 1) {
                let boundaries: Vec<GapLimits> = boundary.iter().map(|&b| BOUNDARIES[b]).collect();
                for (head, tail) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let (notes, gaps, n) = small_song(&stretchable, &boundaries, head, tail);
                    for value in every(13 * lens.len(), count) {
                        let quantizes: Vec<Option<OutputSpan>> = value
                            .iter()
                            .zip(&notes)
                            .map(|(&code, note)| {
                                let by = (code % 13) as i64 - 6;
                                Some(span(note.src.start.0 as i64 + by, lens[code / 13]))
                            })
                            .collect();
                        check_case(&notes, &gaps, n, &quantizes, &mut solutions);
                        compared += 1;
                    }
                }
            }
        }
        compared
    }

    #[test]
    fn small_songs_of_two_notes_match_the_reference() {
        assert_eq!(compare_small_songs(2, &[1, SMALL_LEN, 20]), 73_008);
    }

    #[test]
    fn small_songs_of_three_notes_match_the_reference() {
        assert_eq!(compare_small_songs(3, &[SMALL_LEN]), 632_736);
    }
}
