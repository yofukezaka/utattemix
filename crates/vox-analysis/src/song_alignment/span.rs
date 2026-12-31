//! 続きが合う原曲の範囲と、その範囲で決める判定。

use std::ops::Range;

use super::chains::Chain;
use super::chroma::Chroma;
use super::tuning::{
    CHROMA_FRAME_SECONDS, PARTIAL_COVERAGE_RATIO, SAME_LENGTH_FRAMES, SPAN_REACH_FRAMES,
    SPAN_SNAP_FRAMES, SPAN_THRESHOLD_RATIO,
};
use super::windows::Window;

/// 続き `chain` が合う、原曲の音高クラスのフレームの範囲。 合う所がなければ空。
///
/// 道に沿ったフレームの内積から「平均の半分」を引いた値の、連続する和が最大の範囲とする。 平均は、
/// 続きの窓の範囲で取る。 探すのは続きの窓の前後 `SPAN_REACH_FRAMES` まで。 端が原曲の鳴っている端の
/// 近くなら、そこに合わせる。
pub(crate) fn matched_span(
    chain: &Chain,
    windows: &[Window],
    song: &Chroma,
    karaoke: &Chroma,
    rotation: usize,
) -> Range<usize> {
    let window_frames = chain.window_frames(windows);
    let first = window_frames.start.saturating_sub(SPAN_REACH_FRAMES);
    let end = (window_frames.end + SPAN_REACH_FRAMES).min(song.frames.len());
    let dots: Vec<f64> = (first..end)
        .map(|frame| {
            let seconds = (frame as f64 + 0.5) * CHROMA_FRAME_SECONDS;
            let position = chain.position_at(windows, seconds) / CHROMA_FRAME_SECONDS;
            // カラオケの外は 0。 負の位置は、切り捨てで 0 番のフレームにしない
            let other = (position >= 0.0)
                .then(|| karaoke.frames.get(position as usize))
                .flatten();
            other.map_or(0.0, |other| {
                (0..12)
                    .map(|c| f64::from(song.frames[frame][(c + 12 - rotation) % 12] * other[c]))
                    .sum()
            })
        })
        .collect();
    let inside = &dots[window_frames.start - first..window_frames.end - first];
    let mean = inside.iter().sum::<f64>() / inside.len() as f64;
    let found = largest_sum(dots.iter().map(|dot| dot - SPAN_THRESHOLD_RATIO * mean));
    if found.is_empty() {
        return 0..0;
    }
    snap_to_sound(found.start + first..found.end + first, song)
}

/// 連続する和が最大の範囲。 正の和がなければ空。 同じ和なら、先に終わるもの。
fn largest_sum(values: impl Iterator<Item = f64>) -> Range<usize> {
    let (mut best, mut best_sum) = (0..0, 0.0);
    let (mut start, mut sum) = (0, 0.0);
    for (index, value) in values.enumerate() {
        sum += value;
        if sum <= 0.0 {
            (start, sum) = (index + 1, 0.0);
        } else if sum > best_sum {
            (best, best_sum) = (start..index + 1, sum);
        }
    }
    best
}

/// 範囲の端が、原曲の鳴っている最初か最後のフレームの近くなら、そこに合わせる。
fn snap_to_sound(mut span: Range<usize>, song: &Chroma) -> Range<usize> {
    let sounding = |active: &bool| *active;
    if let Some(first) = song.active.iter().position(sounding)
        && span.start.abs_diff(first) <= SPAN_SNAP_FRAMES
    {
        span.start = first;
    }
    if let Some(last) = song.active.iter().rposition(sounding)
        && span.end.abs_diff(last + 1) <= SPAN_SNAP_FRAMES
    {
        span.end = last + 1;
    }
    span
}

/// 一番長い範囲の添字。 一番長いものとの差が `SAME_LENGTH_FRAMES` 以内の範囲は同じ長さとみなし、
/// 原曲で先のものを選ぶ。
fn choose_longest(spans: &[Range<usize>]) -> Option<usize> {
    let longest = spans.iter().map(ExactSizeIterator::len).max()?;
    spans
        .iter()
        .enumerate()
        .filter(|(_, span)| span.len() + SAME_LENGTH_FRAMES >= longest)
        .min_by_key(|(_, span)| span.start)
        .map(|(index, _)| index)
}

/// 合わない理由のない続き (`rejected` が偽) の中で、`choose_longest` が選ぶものの添字。 そういう続きが
/// なければ、すべての続きの中で選ぶ。
pub(crate) fn choose_chain(spans: &[Range<usize>], rejected: &[bool]) -> Option<usize> {
    let mut among: Vec<usize> = (0..spans.len()).filter(|&index| !rejected[index]).collect();
    if among.is_empty() {
        among = (0..spans.len()).collect();
    }
    let left: Vec<Range<usize>> = among.iter().map(|&index| spans[index].clone()).collect();
    choose_longest(&left).map(|index| among[index])
}

/// 範囲が、原曲かカラオケの鳴っている時間の一部だけか。
///
/// カラオケの範囲は、原曲の範囲の両端を道に沿って移したもの。
pub(crate) fn is_partial(
    chain: &Chain,
    span: &Range<usize>,
    windows: &[Window],
    song: &Chroma,
    karaoke: &Chroma,
) -> bool {
    let on_karaoke = |frame: usize| {
        let seconds = frame as f64 * CHROMA_FRAME_SECONDS;
        let position = chain.position_at(windows, seconds) / CHROMA_FRAME_SECONDS;
        // 負の値は 0 になる
        (position.round() as usize).min(karaoke.active.len())
    };
    covers_a_part(&song.active, span.clone())
        || covers_a_part(
            &karaoke.active,
            on_karaoke(span.start)..on_karaoke(span.end),
        )
}

/// 範囲の中の鳴っているフレームが、全体の `PARTIAL_COVERAGE_RATIO` に満たないか。
fn covers_a_part(active: &[bool], range: Range<usize>) -> bool {
    let count = |frames: &[bool]| frames.iter().filter(|active| **active).count();
    let inside = count(&active[range]) as f64;
    inside < PARTIAL_COVERAGE_RATIO * count(active) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song_alignment::windows::{Candidate, windows_of};

    /// 長さ 1 で平均 0 の、`class` と `class + 1` の列。 `class` が 2 つ違えば、内積は 0。
    fn pair(class: usize) -> [f32; 12] {
        let mut values = [0.0; 12];
        values[class % 12] = std::f32::consts::FRAC_1_SQRT_2;
        values[(class + 1) % 12] = -std::f32::consts::FRAC_1_SQRT_2;
        values
    }

    /// `pair(0)` との内積が `dot` になる、長さ 1 の列。
    fn mixed(dot: f32) -> [f32; 12] {
        let other = (1.0 - dot * dot).sqrt();
        std::array::from_fn(|c| dot * pair(0)[c] + other * pair(2)[c])
    }

    /// `(フレーム数、値)` を順に並べた列。 値が `None` なら無音。
    fn series(parts: &[(usize, Option<[f32; 12]>)]) -> Chroma {
        let mut chroma = Chroma::default();
        for &(count, value) in parts {
            chroma
                .frames
                .extend(std::iter::repeat_n(value.unwrap_or([0.0; 12]), count));
            chroma
                .active
                .extend(std::iter::repeat_n(value.is_some(), count));
        }
        chroma
    }

    /// 窓 `windows_used` が、ずれ `offset` 秒 (比は 1.0) の続き。
    fn chain(windows: &[Window], windows_used: Range<usize>, offset: f64) -> Chain {
        Chain {
            nodes: windows_used
                .map(|window| Candidate {
                    window,
                    position: windows[window].center + offset,
                    ratio: 1.0,
                    score: 0.8,
                })
                .collect(),
        }
    }

    /// 長さ `frames` の原曲で、窓 `windows_used` の続きの範囲。
    fn span_of(
        song: &Chroma,
        karaoke: &Chroma,
        windows_used: Range<usize>,
        offset: f64,
        rotation: usize,
    ) -> Range<usize> {
        let windows = windows_of(song.frames.len());
        let chain = chain(&windows, windows_used, offset);
        matched_span(&chain, &windows, song, karaoke, rotation)
    }

    #[test]
    fn the_span_ends_where_the_karaoke_stops_matching() {
        let song = series(&[(500, Some(pair(0)))]);
        let karaoke = series(&[(300, Some(pair(0))), (200, Some(pair(4)))]);
        // 続きの窓は、合う所だけのもの (0..300) と、合わない所まで伸びるもの (0..400)
        for windows_used in [0..3, 0..5] {
            let found = span_of(&song, &karaoke, windows_used.clone(), 0.0, 0);
            assert_eq!(found.start, 0, "{windows_used:?}");
            assert!(
                (290..=310).contains(&found.end),
                "{windows_used:?}: {found:?}"
            );
        }
    }

    #[test]
    fn a_frame_counts_when_its_dot_product_is_above_half_of_the_mean() {
        // 窓の範囲 (0..300) の平均は 1.0 で、境は 0.5
        let song = series(&[(400, Some(pair(0)))]);
        let end_with = |dot: f32| {
            let karaoke = series(&[(300, Some(pair(0))), (100, Some(mixed(dot)))]);
            span_of(&song, &karaoke, 0..3, 0.0, 0).end
        };
        assert_eq!(end_with(0.6), 400);
        assert_eq!(end_with(0.4), 300);
    }

    #[test]
    fn the_span_reaches_at_most_ten_seconds_beyond_the_windows_of_the_chain() {
        let song = series(&[(700, Some(pair(0)))]);
        let karaoke = song.clone();
        // 窓 4 から 5 は、200 から 450 のフレーム
        assert_eq!(span_of(&song, &karaoke, 4..6, 0.0, 0), 100..550);
    }

    #[test]
    fn a_silence_in_the_middle_does_not_split_the_span() {
        let parts = [(170, Some(pair(0))), (60, None), (170, Some(pair(0)))];
        let song = series(&parts);
        assert_eq!(span_of(&song, &song.clone(), 0..5, 0.0, 0), 0..400);
    }

    #[test]
    fn the_karaoke_frames_are_taken_along_the_path() {
        // カラオケの前に、原曲にない 37 フレーム
        let song = series(&[(400, Some(pair(0)))]);
        let karaoke = series(&[(37, None), (400, Some(pair(0))), (100, None)]);
        assert_eq!(span_of(&song, &karaoke, 0..5, 3.7, 0), 0..400);
        // 道がカラオケの外を指すフレームは合わない
        let karaoke = series(&[(400, Some(pair(0)))]);
        assert_eq!(span_of(&song, &karaoke, 0..5, -3.7, 0), 37..400);
        assert_eq!(span_of(&song, &karaoke, 0..5, 3.7, 0), 0..363);
    }

    #[test]
    fn the_rotation_is_applied_to_the_song_frames() {
        let song = series(&[(400, Some(pair(0)))]);
        let karaoke = series(&[(400, Some(pair(5)))]);
        assert_eq!(span_of(&song, &karaoke, 0..5, 0.0, 5), 0..400);
        assert_eq!(span_of(&song, &karaoke, 0..5, 0.0, 0), 0..0);
    }

    #[test]
    fn an_end_within_a_second_of_the_sounding_end_is_moved_to_it() {
        let song = series(&[(400, Some(pair(0)))]);
        let span_with = |skipped: usize| {
            let karaoke = series(&[
                (skipped, None),
                (400 - 2 * skipped, Some(pair(0))),
                (skipped, None),
            ]);
            span_of(&song, &karaoke, 0..5, 0.0, 0)
        };
        assert_eq!(span_with(10), 0..400);
        assert_eq!(span_with(11), 11..389);
        // 原曲の鳴り始めと鳴り終わりに合わせる
        let song = series(&[(20, None), (400, Some(pair(0))), (30, None)]);
        let karaoke = series(&[(25, None), (390, Some(pair(0))), (35, None)]);
        assert_eq!(span_of(&song, &karaoke, 0..5, 0.0, 0), 20..420);
    }

    #[test]
    fn a_span_within_ten_frames_of_the_longest_is_chosen_when_it_is_earlier() {
        assert_eq!(choose_longest(&[0..600, 1000..1611]), Some(1));
        assert_eq!(choose_longest(&[0..600, 1000..1610]), Some(0));
        assert_eq!(choose_longest(&[0..610, 1000..1600]), Some(0));
        // 原曲で先のものを選ぶ
        assert_eq!(choose_longest(&[1000..1610, 0..600]), Some(1));
        // 差は、一番長いものと比べる
        assert_eq!(choose_longest(&[0..600, 700..1310, 1400..2020]), Some(1));
        assert_eq!(choose_longest(&[]), None);
    }

    #[test]
    fn a_rejected_chain_is_passed_over_for_a_shorter_one() {
        let spans = [0..900, 1000..1400];
        assert_eq!(choose_chain(&spans, &[false, false]), Some(0));
        assert_eq!(choose_chain(&spans, &[true, false]), Some(1));
        // すべて合わなければ、一番長いもの
        assert_eq!(choose_chain(&spans, &[true, true]), Some(0));
        assert_eq!(choose_chain(&[], &[]), None);
    }

    #[test]
    fn the_chains_left_are_compared_as_the_longest_ones_are() {
        // 残りの中で、長さの差が 10 フレーム以内なら原曲で先のもの
        let spans = [1000..1610, 0..600, 0..900];
        assert_eq!(choose_chain(&spans, &[false, false, true]), Some(1));
    }

    /// 原曲の範囲 `span` の、ずれ `offset` 秒の続きが一部だけか。
    fn partial(song: &Chroma, karaoke: &Chroma, span: Range<usize>, offset: f64) -> bool {
        let windows = windows_of(song.frames.len());
        let chain = chain(&windows, 0..1, offset);
        is_partial(&chain, &span, &windows, song, karaoke)
    }

    #[test]
    fn a_span_with_less_than_ninety_percent_of_the_sounding_frames_is_partial() {
        let song = series(&[(1000, Some(pair(0))), (200, None)]);
        let karaoke = song.clone();
        assert!(!partial(&song, &karaoke, 0..900, 0.0));
        assert!(partial(&song, &karaoke, 0..899, 0.0));
    }

    #[test]
    fn either_the_song_or_the_karaoke_can_make_it_partial() {
        // 原曲だけが満たない (原曲は 899/1000、カラオケは 899/899)
        let song = series(&[(1000, Some(pair(0)))]);
        let karaoke = series(&[(899, Some(pair(0))), (101, None)]);
        assert!(partial(&song, &karaoke, 0..899, 0.0));
        // カラオケだけが満たない (原曲は 1000/1000、カラオケは 1000/1200)
        let karaoke = series(&[(1200, Some(pair(0)))]);
        assert!(partial(&song, &karaoke, 0..1000, 0.0));
        // 無音のフレームは数えない (カラオケは 1000/1000)
        let karaoke = series(&[(1000, Some(pair(0))), (200, None)]);
        assert!(!partial(&song, &karaoke, 0..1000, 0.0));
    }

    #[test]
    fn the_karaoke_frames_of_a_span_are_found_along_the_path() {
        // カラオケの前の 500 フレームは無音で、続きはずれ 50 秒
        let song = series(&[(1000, Some(pair(0)))]);
        let karaoke = series(&[(500, None), (1000, Some(pair(0)))]);
        assert!(!partial(&song, &karaoke, 0..1000, 50.0));
        // ずれがなければ、カラオケは半分だけ入る
        assert!(partial(&song, &karaoke, 0..1000, 0.0));
    }
}
