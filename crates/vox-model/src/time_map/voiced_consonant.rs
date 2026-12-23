//! くっついた境の手前の、有声の子音とみなす部分を見つける。 見つけ方は design doc
//! (`docs/superpowers/specs/2026-12-23-voiced-consonant-design.md`) の `### 見つけ方`。
//! 範囲と長さは解析のフレームの番号で数え、フレームの間隔は 5 ms とみなす。

use std::ops::Range;

use crate::{AnalysisFrames, SourceFrame, SourceRange};

use super::params::Lengths;

/// 解析のフレームの間隔とみなす長さ (ミリ秒)。
pub(crate) const NOMINAL_FRAME_MS: u32 = 5;

/// 最低点を探す範囲の、境目より前のフレーム数 (60 ms)。
const SEARCH_BEFORE: u64 = 12;
/// 最低点を探す範囲の、境目より後のフレーム数 (25 ms)。
const SEARCH_AFTER: u64 = 5;
/// 前の音符の始まりから除くフレーム数 (40 ms)。 始まりもこれより前にしない。
const PREVIOUS_START_GUARD: u64 = 8;
/// 後ろの音符の終わりから除くフレーム数 (10 ms)。
const NEXT_END_GUARD: u64 = 2;
/// 前の高さを求める窓のフレーム数 (70 ms)。
const FRONT_WINDOW: u64 = 14;
/// 後ろの高さを求める窓のフレーム数 (最低点の次のフレームから、75 ms の手前まで)。
const BACK_WINDOW: u64 = 14;
/// 長さの下限のフレーム数 (15 ms)。
const MIN_LENGTH: u64 = 3;
/// 深さの下限 (セント。 ちょうどは子音とみなす)。
const MIN_DEPTH_CENTS: f64 = 40.0;
/// 戻ったとみなす高さを、前後の低い方の高さから下げる量の、深さに対する割合。
const RECOVERY_RATIO: f64 = 0.25;

/// くっついた境 (`previous.end == next.start`。 呼ぶ側が保証する) の手前の、有声の子音とみなす部分。
/// 返す範囲は [始まり, `previous.end`) で、空にならず、`lengths.voiced_consonant_max` より長くない。
/// 見つからなければ `None`。
#[cfg_attr(not(test), expect(dead_code))]
pub(crate) fn voiced_consonant(
    frames: &AnalysisFrames,
    previous: SourceRange,
    next: SourceRange,
    lengths: &Lengths,
) -> Option<SourceRange> {
    let hop = u64::from(frames.hop());
    // 位置を、最も近いフレームの境の番号にする (中間は後ろ)。
    let nearest = |position: SourceFrame| position.0.saturating_add(hop / 2) / hop;
    let previous_start = nearest(previous.start);
    let boundary = nearest(previous.end);
    let next_end = nearest(next.end);
    let earliest = previous_start.saturating_add(PREVIOUS_START_GUARD);

    let search = boundary.saturating_sub(SEARCH_BEFORE).max(earliest)
        ..boundary
            .saturating_add(SEARCH_AFTER)
            .min(next_end.saturating_sub(NEXT_END_GUARD));
    // `min_by` は同じ高さのうち前のものを返す。
    let (lowest, low) = voiced_cents(frames, search).min_by(|a, b| a.1.total_cmp(&b.1))?;

    let front = highest(
        frames,
        lowest.saturating_sub(FRONT_WINDOW).max(previous_start)..lowest,
    )?;
    let back = highest(
        frames,
        lowest + 1..lowest.saturating_add(BACK_WINDOW + 1).min(next_end),
    )?;
    let lower_side = front.min(back);
    let depth = lower_side - low;
    if depth < MIN_DEPTH_CENTS {
        return None;
    }
    let recovered = lower_side - RECOVERY_RATIO * depth;

    // 始まりをこれより前にしないフレーム。 最低点がこれより前なら、ここが始まりになる。
    let limit = boundary
        .saturating_sub(lengths.voiced_consonant_max_frames)
        .max(earliest);
    let start_frame = (limit..lowest)
        .rev()
        .find(|&index| cents_at(frames, index).is_none_or(|cents| cents >= recovered))
        .map_or(limit, |index| index + 1);
    if boundary.saturating_sub(start_frame) < MIN_LENGTH {
        return None;
    }
    // 始まりか最低点から境目までに、声の途切れがないこと。
    if (start_frame.min(lowest)..boundary).any(|index| cents_at(frames, index).is_none()) {
        return None;
    }

    // 境目がフレームの途中にあるときも、実際の境目から上限より前へは出ない。
    let start = start_frame
        .saturating_mul(hop)
        .max(previous.end.0.saturating_sub(lengths.voiced_consonant_max));
    (start < previous.end.0).then_some(SourceRange {
        start: SourceFrame(start),
        end: previous.end,
    })
}

/// フレーム `index` の F0 (セント)。 有声でないフレームと、解析のフレームの列より後ろは `None`。
fn cents_at(frames: &AnalysisFrames, index: u64) -> Option<f64> {
    let index = usize::try_from(index).ok()?;
    frames.f0().get(index)?.map(|cents| cents.0)
}

/// 番号の範囲の中の、有声のフレームの (番号, F0)。
fn voiced_cents(
    frames: &AnalysisFrames,
    range: Range<u64>,
) -> impl Iterator<Item = (u64, f64)> + '_ {
    let end = range.end.min(frames.len() as u64);
    (range.start..end).filter_map(|index| Some((index, cents_at(frames, index)?)))
}

/// 番号の範囲の中の、有声のフレームの最も高い F0。
fn highest(frames: &AnalysisFrames, range: Range<u64>) -> Option<f64> {
    voiced_cents(frames, range)
        .map(|(_, cents)| cents)
        .max_by(f64::total_cmp)
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::super::fixture::{SAMPLE_RATE, frames, with_f0};
    use super::super::params::{TimeMapParams, lengths};
    use super::*;
    use crate::{Cents, FrameClass, SourceFrame};

    /// 前の音符がフレーム [0, 60)、後ろの音符が [60, 120) (ホップ 5)。
    const PREVIOUS: (u64, u64) = (0, 300);
    const NEXT: (u64, u64) = (300, 600);

    fn range(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    /// ホップ 5 の有声 120 フレーム (F0 6000) の F0 を書き換えたもの。
    fn painted(paints: &[(Range<usize>, f64)]) -> AnalysisFrames {
        with_f0(&frames(&[(120, FrameClass::Voiced, -10.0)], 5), paints)
    }

    /// `painted` と同じで、`hole` のフレームを無声にする。
    fn painted_with_hole(hole: Range<usize>, paints: &[(Range<usize>, f64)]) -> AnalysisFrames {
        let runs = [
            (hole.start as u64, FrameClass::Voiced, -10.0),
            (hole.len() as u64, FrameClass::Unvoiced, -20.0),
            (120 - hole.end as u64, FrameClass::Voiced, -10.0),
        ];
        with_f0(&frames(&runs, 5), paints)
    }

    fn find_with(
        analysis: &AnalysisFrames,
        previous: (u64, u64),
        next: (u64, u64),
        max_ms: u32,
    ) -> Option<SourceRange> {
        let params = TimeMapParams {
            voiced_consonant_max_ms: max_ms,
            ..TimeMapParams::default()
        };
        voiced_consonant(
            analysis,
            range(previous.0, previous.1),
            range(next.0, next.1),
            &lengths(&params, analysis.sample_rate()),
        )
    }

    fn find_between(
        analysis: &AnalysisFrames,
        previous: (u64, u64),
        next: (u64, u64),
    ) -> Option<SourceRange> {
        find_with(analysis, previous, next, 80)
    }

    fn find(analysis: &AnalysisFrames) -> Option<SourceRange> {
        find_between(analysis, PREVIOUS, NEXT)
    }

    fn found(start: u64, end: u64) -> Option<SourceRange> {
        Some(range(start, end))
    }

    #[test]
    fn finds_the_dip_before_a_touching_note() {
        assert_eq!(find(&painted(&[(52..60, 5900.0)])), found(260, 300));
        // 谷が境目の後ろまで続く。
        assert_eq!(find(&painted(&[(52..63, 5900.0)])), found(260, 300));
        // 最低点だけが境目の後ろ。
        assert_eq!(
            find(&painted(&[(52..62, 5900.0), (62..63, 5890.0)])),
            found(260, 300)
        );
    }

    #[test]
    fn depth_boundary() {
        assert_eq!(find(&painted(&[(52..60, 5960.0)])), found(260, 300));
        assert_eq!(find(&painted(&[(52..60, 5960.5)])), None);
        // 深さは、前の高さと後ろの高さの低い方から測る。
        for side in [0..52, 60..120] {
            let shallow = painted(&[(side.clone(), 5939.0), (52..60, 5900.0)]);
            assert_eq!(find(&shallow), None, "{side:?}");
            let deep = painted(&[(side.clone(), 5940.0), (52..60, 5900.0)]);
            assert_eq!(find(&deep), found(260, 300), "{side:?}");
        }
    }

    #[test]
    fn length_boundary() {
        assert_eq!(find(&painted(&[(57..60, 5900.0)])), found(285, 300));
        assert_eq!(find(&painted(&[(58..60, 5900.0)])), None);
    }

    #[test]
    fn search_range_boundary() {
        // 境目の 60 ms 前 (フレーム 48) から。
        let shallow = (56..60, 5950.0);
        assert_eq!(
            find(&painted(&[(48..49, 5850.0), shallow.clone()])),
            found(240, 300)
        );
        assert_eq!(
            find(&painted(&[(47..48, 5850.0), shallow.clone()])),
            found(280, 300)
        );
        // 境目の 25 ms 後の手前 (フレーム 64) まで。 選ばれると境目より後ろから始まるので見つからない。
        assert_eq!(find(&painted(&[(64..65, 5850.0), shallow.clone()])), None);
        assert_eq!(
            find(&painted(&[(65..66, 5850.0), shallow.clone()])),
            found(280, 300)
        );
        // 前の音符の始まりから 40 ms (フレーム 8) より前は除く。
        let short = (0, 90);
        let after = (90, 600);
        let near_end = (14..18, 5950.0);
        assert_eq!(
            find_between(&painted(&[(8..9, 5850.0), near_end.clone()]), short, after),
            found(40, 90)
        );
        assert_eq!(
            find_between(&painted(&[(7..8, 5850.0), near_end.clone()]), short, after),
            found(70, 90)
        );
        // 後ろの音符の終わり (フレーム 65) の 10 ms 前以降は除く。
        let short_next = (300, 325);
        assert_eq!(
            find_between(
                &painted(&[(62..63, 5850.0), shallow.clone()]),
                PREVIOUS,
                short_next
            ),
            None
        );
        assert_eq!(
            find_between(
                &painted(&[(63..64, 5850.0), shallow.clone()]),
                PREVIOUS,
                short_next
            ),
            found(280, 300)
        );
    }

    #[test]
    fn window_boundary() {
        // 前の高さになる唯一の高いフレームが m − 14 にあれば窓の中、m − 15 なら外。
        let inside = painted(&[(0..52, 5930.0), (38..39, 6000.0), (52..60, 5900.0)]);
        assert_eq!(find(&inside), found(220, 300));
        let outside = painted(&[(0..52, 5930.0), (37..38, 6000.0), (52..60, 5900.0)]);
        assert_eq!(find(&outside), None);
        // 後ろは m + 14 が中、m + 15 が外。
        let inside = painted(&[(52..53, 5900.0), (53..120, 5930.0), (66..67, 6000.0)]);
        assert_eq!(find(&inside), found(260, 300));
        let outside = painted(&[(52..53, 5900.0), (53..120, 5930.0), (67..68, 6000.0)]);
        assert_eq!(find(&outside), None);
    }

    #[test]
    fn windows_are_cut_at_the_notes() {
        // 前の音符の始まり (フレーム 20) より前の高いフレームは数えない。
        let before = painted(&[(20..38, 5930.0), (30..31, 5900.0)]);
        assert_eq!(find_between(&before, (100, 190), (190, 600)), None);
        assert_eq!(find_between(&before, (0, 190), (190, 600)), found(110, 190));
        // 後ろの音符の終わり (フレーム 65) より後ろの高いフレームは数えない。
        let after = painted(&[(52..53, 5900.0), (53..65, 5930.0)]);
        assert_eq!(find_between(&after, PREVIOUS, (300, 325)), None);
        assert_eq!(find(&after), found(260, 300));
    }

    #[test]
    fn steps_and_falls_are_not_consonants() {
        // 上がるだけの段差。
        assert_eq!(find(&painted(&[(0..60, 5800.0)])), None);
        // 下がるだけの段差。
        assert_eq!(find(&painted(&[(60..120, 5800.0)])), None);
        // 下がらない境。
        assert_eq!(find(&painted(&[])), None);
        // 下がったまま戻らない境。
        assert_eq!(find(&painted(&[(52..120, 5900.0)])), None);
    }

    #[test]
    fn start_is_after_the_recovered_frame() {
        // 戻ったとみなす高さは 6000 − 0.25 × 100 = 5975。
        assert_eq!(
            find(&painted(&[(51..52, 5975.0), (52..60, 5900.0)])),
            found(260, 300)
        );
        assert_eq!(
            find(&painted(&[(51..52, 5974.5), (52..60, 5900.0)])),
            found(255, 300)
        );
    }

    #[test]
    fn start_stops_at_the_limit() {
        // 上限 80 ms は 16 フレーム (始まりは早くてもフレーム 44)。
        assert_eq!(find(&painted(&[(40..60, 5900.0)])), found(220, 300));
        assert_eq!(find(&painted(&[(44..60, 5900.0)])), found(220, 300));
        assert_eq!(find(&painted(&[(45..60, 5900.0)])), found(225, 300));
    }

    #[test]
    fn start_stops_40_ms_after_the_previous_start() {
        let analysis = painted(&[(22..38, 5900.0)]);
        assert_eq!(
            find_between(&analysis, (100, 190), (190, 600)),
            found(140, 190)
        );
    }

    #[test]
    fn first_of_equal_lowest_frames() {
        let analysis = painted(&[(50..53, 5900.0), (56..60, 5900.0)]);
        assert_eq!(find(&analysis), found(250, 300));
    }

    #[test]
    fn edges_inside_a_frame() {
        // 境目は最も近いフレームの境に寄せる。 302 はフレーム 60、303 は 61。
        let three = painted(&[(57..60, 5900.0)]);
        let two = painted(&[(58..60, 5900.0)]);
        assert_eq!(find_between(&three, (0, 302), (302, 600)), found(285, 302));
        assert_eq!(find_between(&two, (0, 302), (302, 600)), None);
        assert_eq!(find_between(&two, (0, 303), (303, 600)), found(290, 303));
        // ホップ 4 でちょうど中間の 242 は、後ろのフレーム 61 に寄る。
        let hop_4 = with_f0(
            &frames(&[(120, FrameClass::Voiced, -10.0)], 4),
            &[(58..60, 5900.0)],
        );
        assert_eq!(find_between(&hop_4, (0, 242), (242, 480)), found(232, 242));
        // 前の音符の始まりも寄せる。 102 はフレーム 20、103 は 21。
        let long = painted(&[(22..38, 5900.0)]);
        assert_eq!(find_between(&long, (102, 190), (190, 600)), found(140, 190));
        assert_eq!(find_between(&long, (103, 190), (190, 600)), found(145, 190));
        // 後ろの音符の終わりも寄せる。 322 はフレーム 64、323 は 65。
        let end = painted(&[(62..63, 5850.0), (56..60, 5950.0)]);
        assert_eq!(find_between(&end, PREVIOUS, (300, 322)), found(280, 300));
        assert_eq!(find_between(&end, PREVIOUS, (300, 323)), None);
        // 寄せた結果 80 ms を超えるときは、実際の境目から 80 ms 前まで。
        let limited = painted(&[(40..60, 5900.0)]);
        assert_eq!(
            find_between(&limited, (0, 302), (302, 600)),
            found(222, 302)
        );
    }

    /// サンプルレートとホップを指定した有声 120 フレーム (F0 6000) の F0 を書き換えたもの。
    fn painted_at(sample_rate: u32, hop: u32, paints: &[(Range<usize>, f64)]) -> AnalysisFrames {
        let built = AnalysisFrames::new(
            sample_rate,
            hop,
            1,
            vec![Some(Cents(6000.0)); 120],
            vec![None; 120],
            vec![1.0; 120],
            vec![-10.0; 120],
            vec![FrameClass::Voiced; 120],
        );
        assert!(built.is_some(), "解析のフレームが不正");
        with_f0(&built.unwrap(), paints)
    }

    #[test]
    fn both_sample_rates() {
        for (sample_rate, hop, start, boundary, end) in [
            (48000, 240, 13680, 14400, 28800),
            (44100, 220, 12540, 13200, 26400),
        ] {
            let three = painted_at(sample_rate, hop, &[(57..60, 5900.0)]);
            assert_eq!(
                find_between(&three, (0, boundary), (boundary, end)),
                found(start, boundary),
                "{sample_rate} Hz"
            );
            let two = painted_at(sample_rate, hop, &[(58..60, 5900.0)]);
            assert_eq!(
                find_between(&two, (0, boundary), (boundary, end)),
                None,
                "{sample_rate} Hz"
            );
        }
    }

    #[test]
    fn unvoiced_frames() {
        let low_at_55 = [(52..60, 5900.0), (55..56, 5890.0)];
        // 最低点の直前の途切れは、その次から。
        assert_eq!(
            find(&painted_with_hole(54..55, &low_at_55)),
            found(275, 300)
        );
        let dip = [(52..60, 5900.0)];
        // 最低点と境目の間の途切れ。
        assert_eq!(find(&painted_with_hole(53..54, &dip)), None);
        assert_eq!(find(&painted_with_hole(59..60, &dip)), None);
        // 始まりの直前の途切れは、始まりを変えない。
        assert_eq!(find(&painted_with_hole(51..52, &dip)), found(260, 300));
        // 探す範囲、前の窓、後ろの窓のどれかに有声のフレームがない。
        assert_eq!(find(&painted_with_hole(48..65, &dip)), None);
        assert_eq!(find(&painted_with_hole(38..52, &dip)), None);
        assert_eq!(find(&painted_with_hole(60..74, &[(59..60, 5900.0)])), None);
    }

    #[test]
    fn limit_below_the_minimum_finds_nothing() {
        let analysis = painted(&[(52..60, 5900.0)]);
        assert_eq!(find_with(&analysis, PREVIOUS, NEXT, 0), None);
        assert_eq!(find_with(&analysis, PREVIOUS, NEXT, 14), None);
        assert_eq!(find_with(&analysis, PREVIOUS, NEXT, 15), found(285, 300));
        // 最低点が上限より前でも、最低点と境目の間の途切れがあれば見つからない。
        let holed = painted_with_hole(54..55, &[(52..60, 5900.0)]);
        assert_eq!(find_with(&holed, PREVIOUS, NEXT, 15), None);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let dip = painted(&[(52..60, 5900.0)]);
        // フレームが 0 個。
        assert_eq!(find(&frames(&[], 5)), None);
        // 空の音符と 1 フレームの音符。
        assert_eq!(find_between(&dip, (300, 300), NEXT), None);
        assert_eq!(find_between(&dip, PREVIOUS, (300, 300)), None);
        assert_eq!(find_between(&dip, (0, 5), (5, 600)), None);
        // 1 フレームの後ろの音符は後ろの窓に入る。 そのフレームで戻れば見つかり、戻らなければ見つからない。
        assert_eq!(find_between(&dip, PREVIOUS, (300, 305)), found(260, 300));
        let falling = painted(&[(52..61, 5900.0)]);
        assert_eq!(find_between(&falling, PREVIOUS, (300, 305)), None);
        // フレームの列より後ろの音符。
        assert_eq!(find_between(&dip, (1000, 1300), (1300, 1600)), None);
        let cut = with_f0(
            &frames(&[(58, FrameClass::Voiced, -10.0)], 5),
            &[(52..55, 5900.0)],
        );
        assert_eq!(find(&cut), None);
        // 上限が最大。 80 ms を超える谷はそのまま、始まりは前の音符の始まりから 40 ms で止まる。
        let long = painted(&[(36..60, 5900.0)]);
        assert_eq!(find_with(&long, PREVIOUS, NEXT, u32::MAX), found(180, 300));
        let early = painted(&[(3..18, 5900.0)]);
        assert_eq!(
            find_with(&early, (0, 90), (90, 600), u32::MAX),
            found(40, 90)
        );
        // ホップが音源より長い。
        let wide = frames(&[(1, FrameClass::Voiced, -10.0)], 1_000_000);
        assert_eq!(find_with(&wide, PREVIOUS, NEXT, u32::MAX), None);
        // 位置が最大の近く。
        let fine = frames(&[(120, FrameClass::Voiced, -10.0)], 1);
        let max = u64::MAX;
        for analysis in [&fine, &dip] {
            assert_eq!(
                find_with(analysis, (max - 10, max - 5), (max - 5, max), u32::MAX),
                None
            );
            assert_eq!(find_with(analysis, (0, max), (max, max), u32::MAX), None);
        }
        // サンプルレート 1000 のフレームで確かめた。
        assert_eq!(fine.sample_rate(), SAMPLE_RATE);
    }
}
