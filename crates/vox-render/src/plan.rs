//! セグメントの計画: トラックのどこを音源のまま参照し、どこをレンダリングするかを決める。

use std::sync::Arc;

use vox_model::{FrameCount, Note, Phrase, SourceFrame, SourceRange};

/// 計画の 1 区間。
#[derive(Debug, Clone, PartialEq)]
pub enum PlannedSegment {
    /// 音源をそのまま参照する範囲。
    Source(SourceRange),
    /// レンダリングするフレーズと、そのレンダリングの範囲 (のりしろを含む)。
    Render {
        phrase: Arc<Phrase>,
        range: SourceRange,
    },
}

/// `phrases` から、`[0, source_frames)` を隙間も重なりもなく覆う計画を作る。
///
/// 前提: `phrases` は元音源時刻の順で、隣り合うフレーズは重ならない (前のフレーズの最後の音符の
/// 終わり <= 次のフレーズの最初の音符の始まり)。 デバッグビルドでは `debug_assert!` で確かめる。
/// リリースビルドで前提が破られても panic せず、各範囲の始まりをそれまでの計画の終わり以上に
/// 保って、列が重ならないようにする。 範囲が空になるフレーズ (音符が音源の外にあるなど) は
/// 計画に入れない。
pub fn plan_segments(
    phrases: &[Arc<Phrase>],
    source_frames: FrameCount,
    sample_rate: u32,
) -> Vec<PlannedSegment> {
    debug_assert!(
        phrases.windows(2).all(|pair| {
            let previous_end = pair[0].notes().last().map(|note| note.src.end);
            let next_start = pair[1].notes().first().map(|note| note.src.start);
            previous_end <= next_start
        }),
        "plan_segments: フレーズが元音源時刻の順でないか、重なっている"
    );
    let total = source_frames.0;
    let mut segments = Vec::new();
    // ここまでを計画に入れた。 次の区間はここから始まる
    let mut cursor = 0u64;
    for (index, start, end) in render_ranges(phrases, source_frames, sample_rate) {
        if cursor < start {
            segments.push(PlannedSegment::Source(span(cursor, start)));
        }
        segments.push(PlannedSegment::Render {
            phrase: Arc::clone(&phrases[index]),
            range: span(start, end),
        });
        cursor = end;
    }
    if cursor < total {
        segments.push(PlannedSegment::Source(span(cursor, total)));
    }
    segments
}

/// 音を作り直す編集値 (`has_render_edit`) を持つ音符を含み、範囲が空でないすべてのフレーズの (番号, レンダリングの範囲)。 `plan_segments` が
/// `Render` にするフレーズと範囲の列と同じで、範囲の規則 (`candidate_range` と `cursor` の引き継ぎ) を共有する。
/// `plan_segments` と違い、前提 (フレーズが元音源時刻の順で重ならない) を `debug_assert!` で確かめない
/// (表示の経路で、デバッグビルドだけ panic させないため)。
pub fn phrase_render_ranges(
    phrases: &[Arc<Phrase>],
    source_frames: FrameCount,
    sample_rate: u32,
) -> Vec<(usize, SourceRange)> {
    render_ranges(phrases, source_frames, sample_rate)
        .map(|(index, start, end)| (index, span(start, end)))
        .collect()
}

/// 音を作り直す編集値 (`has_render_edit`) を持つ音符を含み、範囲が空でないフレーズの (番号, 始まり, 終わり) を順に返す。 `cursor` (それまでの
/// 計画の終わり) を引き継いで、範囲の始まりをそれ以上に保つ。
fn render_ranges(
    phrases: &[Arc<Phrase>],
    source_frames: FrameCount,
    sample_rate: u32,
) -> impl Iterator<Item = (usize, u64, u64)> + '_ {
    let mut cursor = 0u64;
    phrases
        .iter()
        .enumerate()
        .filter_map(move |(index, phrase)| {
            if !phrase.notes().iter().any(Note::has_render_edit) {
                return None;
            }
            let (start, end) = candidate_range(phrases, index, source_frames, sample_rate, cursor);
            if start >= end {
                return None;
            }
            cursor = end;
            Some((index, start, end))
        })
}

/// `phrases[index]` のレンダリングの範囲 (のりしろを含む)。 `plan_segments` が `Render` にする範囲と同じ値を返す。
/// `index` のフレーズが音を作り直す編集値を持つ音符を含まなくても、含むとみなして範囲を求める。 範囲が空になるときは空の範囲、
/// `index` が `phrases` の外のときは `[0, 0)` を返す。
pub fn phrase_render_range(
    phrases: &[Arc<Phrase>],
    index: usize,
    source_frames: FrameCount,
    sample_rate: u32,
) -> SourceRange {
    if index >= phrases.len() {
        return span(0, 0);
    }
    // `plan_segments` と同じく、音を作り直す編集値を持つ音符を含む前のフレーズの終わりまでを使い済みとして数える
    let cursor = render_ranges(phrases, source_frames, sample_rate)
        .take_while(|&(previous, _, _)| previous < index)
        .last()
        .map_or(0, |(_, _, end)| end);
    let (start, end) = candidate_range(phrases, index, source_frames, sample_rate, cursor);
    if start < end {
        span(start, end)
    } else {
        span(start, start)
    }
}

/// すべてのフレーズの `phrase_render_range` を、順に返す。 `phrase_render_range` を 1 つずつ求めるより速い。
/// 時間を変える計画が、各フレーズの目標の範囲 (今の候補の範囲) を得るのに使う。
pub(crate) fn candidate_ranges(
    phrases: &[Arc<Phrase>],
    source_frames: FrameCount,
    sample_rate: u32,
) -> Vec<SourceRange> {
    // `render_ranges` と同じく、音を作り直す編集値を持ち範囲が空でないフレーズの終わりだけを引き継ぐ
    let mut cursor = 0u64;
    phrases
        .iter()
        .enumerate()
        .map(|(index, phrase)| {
            let (start, end) = candidate_range(phrases, index, source_frames, sample_rate, cursor);
            if start >= end {
                return span(start, start);
            }
            if phrase.notes().iter().any(Note::has_render_edit) {
                cursor = end;
            }
            span(start, end)
        })
        .collect()
}

/// `phrases[index]` の範囲 `(start, end)` (のりしろを含む)。 `cursor` はそれまでの計画の終わりで、
/// 範囲の始まりはこれ以上に保つ。 範囲が空 (`start >= end`) のこともある。
pub(crate) fn candidate_range(
    phrases: &[Arc<Phrase>],
    index: usize,
    source_frames: FrameCount,
    sample_rate: u32,
    cursor: u64,
) -> (u64, u64) {
    let total = source_frames.0;
    let default_margin = u64::from(sample_rate) * 20 / 1000;
    let notes = phrases[index].notes();
    let first_start = notes.first().map_or(0, |note| note.src.start.0);
    let last_end = notes.last().map_or(0, |note| note.src.end.0);
    let previous_end = index
        .checked_sub(1)
        .and_then(|previous| phrases[previous].notes().last())
        .map(|note| note.src.end.0);
    let next_start = phrases
        .get(index + 1)
        .and_then(|next| next.notes().first())
        .map(|note| note.src.start.0);
    let margin_before = margin(
        default_margin,
        previous_end.map(|end| first_start.saturating_sub(end)),
    );
    let margin_after = margin(
        default_margin,
        next_start.map(|start| start.saturating_sub(last_end)),
    );
    let start = first_start
        .saturating_sub(margin_before)
        .min(total)
        .max(cursor);
    let end = last_end.saturating_add(margin_after).min(total);
    (start, end)
}

/// のりしろのフレーム数。 隣のフレーズまでの間 `gap` の半分と `default_margin` の小さい方。
/// 隣がなければ `default_margin`。
fn margin(default_margin: u64, gap: Option<u64>) -> u64 {
    gap.map_or(default_margin, |gap| default_margin.min(gap / 2))
}

fn span(start: u64, end: u64) -> SourceRange {
    SourceRange {
        start: SourceFrame(start),
        end: SourceFrame(end),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use vox_model::{
        Cents, FrameCount, Layered, Note, NoteId, OutputSpan, Phrase, SourceFrame, SourceRange,
        TimingLayers, TrackFrame,
    };

    use super::*;

    const RATE: u32 = 48_000;
    const TOTAL: u64 = 480_000;

    fn layered(base: f64) -> Layered<f64> {
        Layered {
            base,
            auto: None,
            manual: None,
        }
    }

    fn note(start: u64, end: u64) -> Note {
        Note {
            id: NoteId(1),
            src: range(start, end),
            center: Layered {
                base: Cents(6900.0),
                auto: None,
                manual: None,
            },
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 1.0,
            tags: BTreeSet::new(),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(start as i64),
                    len: FrameCount(end - start),
                },
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    fn edited(start: u64, end: u64) -> Note {
        let mut note = note(start, end);
        note.center.manual = Some(Cents(7000.0));
        note
    }

    fn phrase(notes: Vec<Note>) -> Arc<Phrase> {
        Arc::new(Phrase::new(notes).unwrap())
    }

    fn range(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    fn source(start: u64, end: u64) -> PlannedSegment {
        PlannedSegment::Source(range(start, end))
    }

    fn render(phrase: &Arc<Phrase>, start: u64, end: u64) -> PlannedSegment {
        PlannedSegment::Render {
            phrase: Arc::clone(phrase),
            range: range(start, end),
        }
    }

    fn plan(phrases: &[Arc<Phrase>]) -> Vec<PlannedSegment> {
        plan_segments(phrases, FrameCount(TOTAL), RATE)
    }

    /// 列が `[0, total)` を隙間も重なりもなく覆い、`Source` が隣り合わず、長さ 0 の区間がない。
    fn assert_tiles(segments: &[PlannedSegment], total: u64) {
        let mut cursor = 0;
        let mut previous_was_source = false;
        for segment in segments {
            let (is_source, segment_range) = match segment {
                PlannedSegment::Source(range) => (true, *range),
                PlannedSegment::Render { range, .. } => (false, *range),
            };
            assert_eq!(segment_range.start.0, cursor, "{segments:?}");
            assert!(segment_range.end.0 > segment_range.start.0, "{segments:?}");
            assert!(!(is_source && previous_was_source), "{segments:?}");
            cursor = segment_range.end.0;
            previous_was_source = is_source;
        }
        assert_eq!(cursor, total, "{segments:?}");
    }

    #[test]
    fn no_phrases_returns_one_source_range() {
        assert_eq!(plan(&[]), vec![source(0, TOTAL)]);
    }

    #[test]
    fn zero_length_source_returns_empty_plan() {
        assert_eq!(
            plan_segments(&[], FrameCount(0), RATE),
            Vec::<PlannedSegment>::new()
        );
    }

    #[test]
    fn phrases_without_render_edits_are_referenced_from_source() {
        let mut gain = note(100_000, 110_000);
        gain.gain_db.manual = Some(-6.0);
        let mut timing = note(120_000, 130_000);
        timing.timing.manual = Some(OutputSpan {
            start: TrackFrame(121_000),
            len: FrameCount(9_000),
        });
        let mut same_center = note(140_000, 150_000);
        same_center.center.manual = Some(Cents(6900.0));
        let mut same_modulation = note(160_000, 170_000);
        same_modulation.modulation_scale.manual = Some(1.0);
        let mut same_drift = note(180_000, 190_000);
        same_drift.drift_scale.manual = Some(1.0);
        let phrases: Vec<Arc<Phrase>> = [gain, timing, same_center, same_modulation, same_drift]
            .into_iter()
            .map(|note| phrase(vec![note]))
            .collect();
        assert_eq!(plan(&phrases), vec![source(0, TOTAL)]);
    }

    #[test]
    fn edited_phrase_gets_default_margin_on_both_sides() {
        let a = phrase(vec![edited(100_000, 110_000)]);
        assert_eq!(
            plan(std::slice::from_ref(&a)),
            vec![
                source(0, 99_040),
                render(&a, 99_040, 110_960),
                source(110_960, TOTAL)
            ]
        );
    }

    #[test]
    fn margin_after_edited_phrase_is_min_of_20ms_and_half_gap() {
        // (間のフレーム数, のりしろ, A のレンダリングの範囲の終わり, B のレンダリングの範囲の始まり)
        let cases: [(u64, u64, u64, u64); 5] = [
            (0, 0, 110_000, 110_000),
            (1872, 936, 110_936, 110_936),
            (1920, 960, 110_960, 110_960),
            (1968, 960, 110_960, 111_008),
            (4800, 960, 110_960, 113_840),
        ];
        for (gap, margin, a_end, b_start) in cases {
            assert_eq!(a_end, 110_000 + margin, "gap {gap}");
            let a = phrase(vec![edited(100_000, 110_000)]);
            let b_note_start = 110_000 + gap;
            let b_note_end = 120_000 + gap;

            // 隣が編集値を持たない
            let b_plain = phrase(vec![note(b_note_start, b_note_end)]);
            let segments = plan(&[Arc::clone(&a), Arc::clone(&b_plain)]);
            assert_eq!(
                segments,
                vec![
                    source(0, 99_040),
                    render(&a, 99_040, a_end),
                    source(a_end, TOTAL)
                ],
                "gap {gap}, margin {margin}"
            );
            assert_tiles(&segments, TOTAL);

            // 隣が編集値を持つ
            let b_edited = phrase(vec![edited(b_note_start, b_note_end)]);
            let segments = plan(&[Arc::clone(&a), Arc::clone(&b_edited)]);
            let mut expected = vec![source(0, 99_040), render(&a, 99_040, a_end)];
            if a_end < b_start {
                expected.push(source(a_end, b_start));
            }
            expected.push(render(&b_edited, b_start, b_note_end + 960));
            expected.push(source(b_note_end + 960, TOTAL));
            assert_eq!(segments, expected, "gap {gap}, margin {margin}");
            assert_tiles(&segments, TOTAL);
        }
    }

    #[test]
    fn margin_before_edited_phrase_is_min_of_20ms_and_half_gap() {
        // (間のフレーム数, A のレンダリングの範囲の始まり, 隣のレンダリングの範囲の終わり)。
        // A の音符の始まりは 200000。 隣の音符の終わりは 200000 - 間
        let cases: [(u64, u64, u64); 5] = [
            (0, 200_000, 200_000),
            (1872, 199_064, 199_064),
            (1920, 199_040, 199_040),
            (1968, 199_040, 198_992),
            (4800, 199_040, 196_160),
        ];
        for (gap, a_start, b_render_end) in cases {
            let b_note_end = 200_000 - gap;
            let b_note_start = b_note_end - 10_000;
            let a = phrase(vec![edited(200_000, 210_000)]);

            // 隣が編集値を持たない
            let b_plain = phrase(vec![note(b_note_start, b_note_end)]);
            let segments = plan(&[Arc::clone(&b_plain), Arc::clone(&a)]);
            assert_eq!(
                segments,
                vec![
                    source(0, a_start),
                    render(&a, a_start, 210_960),
                    source(210_960, TOTAL)
                ],
                "gap {gap}"
            );
            assert_tiles(&segments, TOTAL);

            // 隣が編集値を持つ
            let b_edited = phrase(vec![edited(b_note_start, b_note_end)]);
            let segments = plan(&[Arc::clone(&b_edited), Arc::clone(&a)]);
            let mut expected = vec![
                source(0, b_note_start - 960),
                render(&b_edited, b_note_start - 960, b_render_end),
            ];
            if b_render_end < a_start {
                expected.push(source(b_render_end, a_start));
            }
            expected.push(render(&a, a_start, 210_960));
            expected.push(source(210_960, TOTAL));
            assert_eq!(segments, expected, "gap {gap}");
            assert_tiles(&segments, TOTAL);
        }
    }

    #[test]
    fn margin_boundary_is_exact_around_20ms() {
        // のりしろが間の半分になる側と 20 ms になる側の境目を、1 フレーム刻みで確かめる
        for (gap, margin) in [(1918u64, 959u64), (1919, 959), (1920, 960), (1921, 960)] {
            let a = phrase(vec![edited(100_000, 110_000)]);
            let b = phrase(vec![note(110_000 + gap, 120_000 + gap)]);
            let segments = plan(&[Arc::clone(&a), b]);
            assert_eq!(
                segments[1],
                render(&a, 99_040, 110_000 + margin),
                "gap {gap}"
            );
        }
    }

    #[test]
    fn range_is_clamped_to_source_start_and_end() {
        let a = phrase(vec![edited(100, 5_000)]);
        assert_eq!(
            plan(std::slice::from_ref(&a)),
            vec![render(&a, 0, 5_960), source(5_960, TOTAL)]
        );
        let b = phrase(vec![edited(TOTAL - 5_000, TOTAL - 100)]);
        assert_eq!(
            plan(std::slice::from_ref(&b)),
            vec![source(0, TOTAL - 5_960), render(&b, TOTAL - 5_960, TOTAL)]
        );
        let whole = phrase(vec![edited(100, TOTAL - 100)]);
        assert_eq!(
            plan(std::slice::from_ref(&whole)),
            vec![render(&whole, 0, TOTAL)]
        );
    }

    #[test]
    fn default_margin_follows_sample_rate() {
        let a = phrase(vec![edited(100_000, 110_000)]);
        // 44100 Hz は 882 フレーム、11025 Hz は 220 フレーム (220.5 の切り捨て)
        assert_eq!(
            plan_segments(std::slice::from_ref(&a), FrameCount(TOTAL), 44_100),
            vec![
                source(0, 99_118),
                render(&a, 99_118, 110_882),
                source(110_882, TOTAL)
            ]
        );
        assert_eq!(
            plan_segments(std::slice::from_ref(&a), FrameCount(TOTAL), 11_025),
            vec![
                source(0, 99_780),
                render(&a, 99_780, 110_220),
                source(110_220, TOTAL)
            ]
        );
    }

    #[test]
    fn phrase_entirely_beyond_source_is_dropped() {
        // 音符が音源の外にあるフレーズは、範囲が空になるので計画に入れない
        let a = phrase(vec![edited(TOTAL + 1_000, TOTAL + 2_000)]);
        assert_eq!(plan(std::slice::from_ref(&a)), vec![source(0, TOTAL)]);
    }

    #[test]
    fn note_end_beyond_source_is_clamped() {
        let a = phrase(vec![edited(TOTAL - 5_000, TOTAL + 300)]);
        let segments = plan(std::slice::from_ref(&a));
        assert_eq!(
            segments,
            vec![source(0, TOTAL - 5_960), render(&a, TOTAL - 5_960, TOTAL)]
        );
        assert_tiles(&segments, TOTAL);
    }

    #[test]
    fn range_spans_first_to_last_note_of_phrase() {
        let a = phrase(vec![
            note(100_000, 101_000),
            edited(101_500, 102_000),
            note(104_000, 105_000),
        ]);
        assert_eq!(
            plan(std::slice::from_ref(&a)),
            vec![
                source(0, 99_040),
                render(&a, 99_040, 105_960),
                source(105_960, TOTAL)
            ]
        );
    }

    #[test]
    fn separated_edited_phrases_leave_one_merged_source_between() {
        let a = phrase(vec![edited(100_000, 110_000)]);
        let plain = phrase(vec![note(200_000, 210_000)]);
        let c = phrase(vec![edited(300_000, 310_000)]);
        let segments = plan(&[Arc::clone(&a), plain, Arc::clone(&c)]);
        assert_eq!(
            segments,
            vec![
                source(0, 99_040),
                render(&a, 99_040, 110_960),
                source(110_960, 299_040),
                render(&c, 299_040, 310_960),
                source(310_960, TOTAL)
            ]
        );
        assert_tiles(&segments, TOTAL);
    }

    #[test]
    fn muted_note_makes_render_phrase() {
        let mut muted = note(100_000, 110_000);
        muted.muted = true;
        let a = phrase(vec![muted]);
        assert_eq!(
            plan(std::slice::from_ref(&a)),
            vec![
                source(0, 99_040),
                render(&a, 99_040, 110_960),
                source(110_960, TOTAL)
            ]
        );
    }

    #[test]
    fn phrase_with_same_and_different_manual_values_is_rendered() {
        // R16: 同じ値の manual だけなら音源を参照し、違う値の manual を 1 つでも含めばレンダリングする
        let mut same = note(100_000, 101_000);
        same.center.manual = Some(Cents(6900.0));
        let only_same = phrase(vec![same.clone()]);
        assert_eq!(
            plan(std::slice::from_ref(&only_same)),
            vec![source(0, TOTAL)]
        );

        let mut different = note(102_000, 103_000);
        different.modulation_scale.manual = Some(0.5);
        let mixed = phrase(vec![same, different]);
        assert_eq!(
            plan(std::slice::from_ref(&mixed)),
            vec![
                source(0, 99_040),
                render(&mixed, 99_040, 103_960),
                source(103_960, TOTAL)
            ]
        );
    }

    #[test]
    fn plain_phrase_between_edited_phrases_is_not_covered_by_render_ranges() {
        // 間が 100 ms 未満の 3 つのフレーズ。 真ん中が編集値を持たない
        let a = phrase(vec![edited(100_000, 110_000)]);
        let plain = phrase(vec![note(111_000, 120_000)]);
        let c = phrase(vec![edited(121_000, 130_000)]);
        let segments = plan(&[Arc::clone(&a), Arc::clone(&plain), Arc::clone(&c)]);
        assert_eq!(
            segments,
            vec![
                source(0, 99_040),
                render(&a, 99_040, 110_500),
                source(110_500, 120_500),
                render(&c, 120_500, 130_960),
                source(130_960, TOTAL)
            ]
        );
        assert_tiles(&segments, TOTAL);
    }

    /// `plan_segments` が `Render` にする各フレーズについて、`phrase_render_range` が同じ範囲を返す。
    /// 返り値は確かめたフレーズの数。
    fn assert_ranges_match_plan(phrases: &[Arc<Phrase>]) -> usize {
        let segments = plan(phrases);
        let mut checked = 0;
        for segment in &segments {
            let PlannedSegment::Render {
                phrase: rendered,
                range: planned,
            } = segment
            else {
                continue;
            };
            let index = phrases
                .iter()
                .position(|candidate| Arc::ptr_eq(candidate, rendered))
                .unwrap();
            assert_eq!(
                phrase_render_range(phrases, index, FrameCount(TOTAL), RATE),
                *planned,
                "phrase {index}: {segments:?}"
            );
            checked += 1;
        }
        checked
    }

    #[test]
    fn phrase_render_range_matches_plan_segments() {
        // 隙間が 40 ms (1920) 未満: のりしろは隙間の半分
        let close = [
            phrase(vec![edited(100_000, 110_000)]),
            phrase(vec![edited(110_500, 120_000)]),
            phrase(vec![edited(121_001, 130_000)]),
        ];
        assert_eq!(assert_ranges_match_plan(&close), 3);
        // 隙間が 0 (接している)
        let touching = [
            phrase(vec![edited(100_000, 110_000)]),
            phrase(vec![edited(110_000, 120_000)]),
        ];
        assert_eq!(assert_ranges_match_plan(&touching), 2);
        // 編集したフレーズが続く。 間に編集していないフレーズがあるときと、音源の端に近いとき
        let consecutive = [
            phrase(vec![edited(100, 5_000)]),
            phrase(vec![edited(5_900, 20_000)]),
            phrase(vec![note(20_500, 30_000)]),
            phrase(vec![edited(31_000, 40_000)]),
            phrase(vec![edited(200_000, 210_000)]),
            phrase(vec![edited(479_000, 479_900)]),
        ];
        assert_eq!(assert_ranges_match_plan(&consecutive), 5);
    }

    #[test]
    fn phrase_render_range_of_an_unedited_phrase_and_of_a_missing_index() {
        let phrases = [
            phrase(vec![edited(100_000, 110_000)]),
            phrase(vec![note(111_000, 120_000)]),
        ];
        // 編集していないフレーズも、編集していたときの範囲を返す (表示が使う)
        assert_eq!(
            phrase_render_range(&phrases, 1, FrameCount(TOTAL), RATE),
            range(110_500, 120_960)
        );
        assert_eq!(
            phrase_render_range(&phrases, 2, FrameCount(TOTAL), RATE),
            range(0, 0)
        );
    }

    #[test]
    fn phrase_render_range_starts_after_the_end_of_the_previous_rendered_range() {
        // 重なったフレーズ (`plan_segments` はデバッグビルドで拒むが、この関数は拒まない)。
        // 前のフレーズの範囲は 99_040..110_000 (隙間 0 でのりしろ 0)。 後ろのフレーズの範囲の始まりは、
        // 自分の始まり (105_000) ではなく、前の範囲の終わり (110_000) に保たれる
        let phrases = [
            phrase(vec![edited(100_000, 110_000)]),
            phrase(vec![edited(105_000, 120_000)]),
        ];
        assert_eq!(
            phrase_render_range(&phrases, 1, FrameCount(TOTAL), RATE),
            range(110_000, 120_960)
        );
    }

    #[test]
    fn phrase_render_ranges_match_plan_segments() {
        // 各場合: (フレーズの列, 期待する (番号, 範囲))
        type Case = (Vec<Arc<Phrase>>, Vec<(usize, SourceRange)>);
        let cases: Vec<Case> = vec![
            // 先頭のフレーズ
            (
                vec![
                    phrase(vec![edited(100_000, 110_000)]),
                    phrase(vec![note(200_000, 210_000)]),
                ],
                vec![(0, range(99_040, 110_960))],
            ),
            // 末尾のフレーズ
            (
                vec![
                    phrase(vec![note(100_000, 110_000)]),
                    phrase(vec![edited(200_000, 210_000)]),
                ],
                vec![(1, range(199_040, 210_960))],
            ),
            // 範囲が音源の終わりで切られる
            (
                vec![phrase(vec![edited(TOTAL - 5_000, TOTAL - 100)])],
                vec![(0, range(TOTAL - 5_960, TOTAL))],
            ),
            // 範囲が空になるフレーズがある
            (
                vec![
                    phrase(vec![edited(100_000, 110_000)]),
                    phrase(vec![edited(TOTAL + 1_000, TOTAL + 2_000)]),
                ],
                vec![(0, range(99_040, 110_960))],
            ),
            // 音を作り直す編集値を持つ音符を含まないフレーズが間にある
            (
                vec![
                    phrase(vec![edited(100_000, 110_000)]),
                    phrase(vec![note(111_000, 120_000)]),
                    phrase(vec![edited(121_000, 130_000)]),
                ],
                vec![(0, range(99_040, 110_500)), (2, range(120_500, 130_960))],
            ),
        ];
        for (phrases, expected) in cases {
            let ranges = phrase_render_ranges(&phrases, FrameCount(TOTAL), RATE);
            assert_eq!(ranges, expected, "{phrases:?}");
            // `plan_segments` の `Render` の (フレーズ, 範囲) の列と同じ
            let planned: Vec<(usize, SourceRange)> = plan(&phrases)
                .iter()
                .filter_map(|segment| match segment {
                    PlannedSegment::Render { phrase, range } => {
                        let index = phrases
                            .iter()
                            .position(|candidate| Arc::ptr_eq(candidate, phrase))
                            .unwrap();
                        Some((index, *range))
                    }
                    PlannedSegment::Source(_) => None,
                })
                .collect();
            assert_eq!(ranges, planned, "{phrases:?}");
        }
    }

    #[test]
    fn candidate_ranges_match_phrase_render_range_for_every_phrase() {
        // 編集していないフレーズ、範囲が空のフレーズ、重なったフレーズ (前の範囲の終わりで始まりが保たれる) を含む
        let cases: Vec<Vec<Arc<Phrase>>> = vec![
            vec![
                phrase(vec![edited(100_000, 110_000)]),
                phrase(vec![note(111_000, 120_000)]),
                phrase(vec![edited(121_000, 130_000)]),
                phrase(vec![edited(TOTAL + 1_000, TOTAL + 2_000)]),
            ],
            vec![
                phrase(vec![edited(100_000, 110_000)]),
                phrase(vec![edited(105_000, 120_000)]),
            ],
        ];
        for phrases in cases {
            let ranges = candidate_ranges(&phrases, FrameCount(TOTAL), RATE);
            assert_eq!(ranges.len(), phrases.len());
            for (index, range) in ranges.iter().enumerate() {
                assert_eq!(
                    *range,
                    phrase_render_range(&phrases, index, FrameCount(TOTAL), RATE),
                    "phrase {index}"
                );
            }
        }
        // 重なったフレーズの 2 つ目は、前の範囲の終わり (110_000) から始まる
        let overlapping = [
            phrase(vec![edited(100_000, 110_000)]),
            phrase(vec![edited(105_000, 120_000)]),
        ];
        assert_eq!(
            candidate_ranges(&overlapping, FrameCount(TOTAL), RATE)[1],
            range(110_000, 120_960)
        );
    }

    #[test]
    fn phrase_render_ranges_keep_each_start_at_or_after_the_previous_end() {
        // 重なったフレーズ (`plan_segments` はデバッグビルドで拒むので、突き合わせない)。
        // 前の範囲は 99_040..110_000 (隙間 0 でのりしろ 0)。 後ろの範囲の始まりは自分の始まり
        // (105_000) ではなく、前の範囲の終わり (110_000) に保たれる
        let phrases = [
            phrase(vec![edited(100_000, 110_000)]),
            phrase(vec![edited(105_000, 120_000)]),
        ];
        assert_eq!(
            phrase_render_ranges(&phrases, FrameCount(TOTAL), RATE),
            vec![(0, range(99_040, 110_000)), (1, range(110_000, 120_960))]
        );
    }
}
