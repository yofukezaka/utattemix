//! 細切れの音符をまとめる規則。 分離した声 (お手本) は、雑音で音符が細かく切れるため。
//!
//! まとめるのは、次の 2 つ。 どちらも、中心音高の差が上限以下で、境目に発音位置の候補がないとき。
//!
//! - 短い音符が、前後の音符に接してはさまれている (3 つを 1 つにする。 比べるのは前後の音符)
//! - 2 つの音符が接しているか、隙間が短い (2 つを 1 つにする)

use vox_model::Cents;

use crate::expression::note_center;
use crate::segment::FrameRange;
use crate::stats::frames_within;

/// 発音位置の候補を見る、境目の前後の幅 (フレーム。 5 ms のフレームで 20 ms)。 候補の山は、有声の始まりから
/// 数フレームずれるため。
const ONSET_MARGIN_FRAMES: usize = 4;
/// `stop` を呼ぶ間隔 (見た位置の数)。
const STOP_INTERVAL: usize = 256;

/// 音符をまとめる条件。 どれも「ちょうど」を含む。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MergeRules {
    /// まとめる 2 つの音符の中心音高の差の上限 (セント)。 はさまれた音符では、前後の音符の差。
    pub max_pitch_difference_cents: f64,
    /// はさまれた音符の長さの上限 (ms)。
    pub max_sandwiched_ms: u64,
    /// 隙間の長さの上限 (ms)。
    pub max_gap_ms: u64,
    /// つながない発音位置の候補の強さの下限。 強さ 0 のフレームは、この値によらず候補ではない。
    pub min_onset_strength: f64,
}

impl Default for MergeRules {
    fn default() -> Self {
        Self {
            max_pitch_difference_cents: 50.0,
            max_sandwiched_ms: 60,
            max_gap_ms: 40,
            min_onset_strength: 0.5,
        }
    }
}

/// 音符 `previous` と、その後ろの音符 `next` の境目に、強さ `min_strength` 以上の発音位置の候補があるか。
///
/// 境目は、`previous` の最後のフレームの次から `next` の最初のフレームまで。 その前後 4 フレームも見る
/// (`onset` の端で切る)。 `onset` は、候補でないフレームが 0.0 の列。
pub(crate) fn has_onset_at_boundary(
    onset: &[f64],
    previous: FrameRange,
    next: FrameRange,
    min_strength: f64,
) -> bool {
    let start = (previous.last + 1).saturating_sub(ONSET_MARGIN_FRAMES);
    let end = (next.first + ONSET_MARGIN_FRAMES + 1).min(onset.len());
    onset.get(start..end).is_some_and(|window| {
        window
            .iter()
            .any(|&strength| strength > 0.0 && strength >= min_strength)
    })
}

/// 音符の範囲と、その中心音高 (セント)。
#[derive(Debug, Clone, Copy)]
struct Note {
    range: FrameRange,
    center: f64,
}

/// 細切れの音符の範囲をまとめる。
///
/// 前から順に、位置ごとに「短い音符をはさんだ 3 つ」「接する 2 つか、短い隙間の 2 つ」の順で見て、まとめる
/// ものがなくなるまで繰り返す。 まとめた音符の中心音高は、まとめた範囲の有声のフレームから求め直す。
///
/// `ranges` は時刻の順で重ならず、各範囲の最初と最後のフレームは有声であること。 返す範囲も同じ。 `onset` は
/// `f0` と同じ長さの、発音位置の候補の強さの列 (候補でなければ 0.0)。 `hop` は音源のサンプルレート
/// `sample_rate` で数えたフレームの間隔。
///
/// `stop` は最初と、見た位置が 256 増えるごとに呼ぶ。 `true` を返すと `None` を返す。
pub(crate) fn merge_fragments(
    ranges: &[FrameRange],
    f0: &[Option<Cents>],
    onset: &[f64],
    hop: usize,
    sample_rate: u32,
    rules: &MergeRules,
    stop: &mut dyn FnMut() -> bool,
) -> Option<Vec<FrameRange>> {
    if stop() {
        return None;
    }
    let note = |range: FrameRange| Note {
        range,
        center: note_center(&f0[range.first..=range.last], hop, sample_rate),
    };
    let max_sandwiched_frames = frames_within(rules.max_sandwiched_ms, hop, sample_rate);
    let max_gap_frames = frames_within(rules.max_gap_ms, hop, sample_rate);
    let can_join = |previous: &Note, next: &Note| {
        !has_onset_at_boundary(onset, previous.range, next.range, rules.min_onset_strength)
    };
    let is_close =
        |a: &Note, b: &Note| (a.center - b.center).abs() <= rules.max_pitch_difference_cents;
    let touches = |previous: &Note, next: &Note| previous.range.last + 1 == next.range.first;
    // `following` の先頭から、1 つにまとめる音符の数。
    let count_to_merge = |following: &[Note]| -> Option<usize> {
        if let [first, middle, last, ..] = following
            && touches(first, middle)
            && touches(middle, last)
            && middle.range.len() <= max_sandwiched_frames
            && is_close(first, last)
            && can_join(first, middle)
            && can_join(middle, last)
        {
            return Some(3);
        }
        let [first, second, ..] = following else {
            return None;
        };
        // 接する 2 つは、隙間 0 フレーム。
        let gap = second.range.first - first.range.last - 1;
        (gap <= max_gap_frames && is_close(first, second) && can_join(first, second)).then_some(2)
    };

    let mut notes: Vec<Note> = ranges.iter().map(|&range| note(range)).collect();
    let mut position = 0;
    let mut examined = 0_usize;
    while position + 1 < notes.len() {
        examined += 1;
        if examined.is_multiple_of(STOP_INTERVAL) && stop() {
            return None;
        }
        let Some(count) = count_to_merge(&notes[position..]) else {
            position += 1;
            continue;
        };
        let merged = note(FrameRange {
            first: notes[position].range.first,
            last: notes[position + count - 1].range.last,
        });
        notes.splice(position..position + count, [merged]);
        // まとめた音符は、2 つ前の位置から見る 3 つ組にも入る。
        position = position.saturating_sub(2);
    }
    Some(notes.into_iter().map(|note| note.range).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 48000 Hz で 5 ms のフレーム。
    const HOP: usize = 240;
    const SAMPLE_RATE: u32 = 48000;

    /// 音の並びの部品。 値は (セント, フレームの数)。
    #[derive(Debug, Clone, Copy)]
    enum Part {
        /// 1 つの音符。
        Note(f64, usize),
        /// 有声でないフレーム。
        Gap(usize),
        /// どの音符にも入らない有声のフレーム。
        Stray(f64, usize),
    }

    use Part::{Gap, Note, Stray};

    /// F0 と、音符の範囲と、候補のない発音位置の列。
    struct Song {
        f0: Vec<Option<Cents>>,
        ranges: Vec<FrameRange>,
        onset: Vec<f64>,
    }

    impl Song {
        fn new(parts: &[Part]) -> Self {
            let mut f0 = Vec::new();
            let mut ranges = Vec::new();
            for &part in parts {
                let first = f0.len();
                match part {
                    Note(cents, len) => {
                        f0.resize(first + len, Some(Cents(cents)));
                        ranges.push(FrameRange {
                            first,
                            last: first + len - 1,
                        });
                    }
                    Gap(len) => f0.resize(first + len, None),
                    Stray(cents, len) => f0.resize(first + len, Some(Cents(cents))),
                }
            }
            let onset = vec![0.0; f0.len()];
            Self { f0, ranges, onset }
        }

        /// フレーム `frame` に、強さ `strength` の候補を置く。
        fn with_onset(mut self, frame: usize, strength: f64) -> Self {
            self.onset[frame] = strength;
            self
        }

        fn merged_with(&self, rules: &MergeRules) -> Vec<(usize, usize)> {
            let merged = merge_fragments(
                &self.ranges,
                &self.f0,
                &self.onset,
                HOP,
                SAMPLE_RATE,
                rules,
                &mut || false,
            );
            assert!(merged.is_some(), "キャンセルしない");
            merged
                .into_iter()
                .flatten()
                .map(|range| (range.first, range.last))
                .collect()
        }

        fn merged(&self) -> Vec<(usize, usize)> {
            self.merged_with(&MergeRules::default())
        }
    }

    fn merged(parts: &[Part]) -> Vec<(usize, usize)> {
        Song::new(parts).merged()
    }

    #[test]
    fn touching_notes_merge_up_to_50_cents() {
        assert_eq!(merged(&[Note(6900.0, 40), Note(6950.0, 40)]), [(0, 79)]);
        assert_eq!(
            merged(&[Note(6900.0, 40), Note(6950.1, 40)]),
            [(0, 39), (40, 79)]
        );
    }

    #[test]
    fn a_sandwiched_note_merges_up_to_60_ms() {
        let sandwich = |middle: usize, last: f64| {
            merged(&[Note(6900.0, 40), Note(7100.0, middle), Note(last, 40)])
        };
        assert_eq!(sandwich(12, 6900.0), [(0, 91)]);
        assert_eq!(sandwich(13, 6900.0), [(0, 39), (40, 52), (53, 92)]);
        assert_eq!(sandwich(12, 6950.1), [(0, 39), (40, 51), (52, 91)]);
        assert_eq!(sandwich(12, 6950.0), [(0, 91)]);
    }

    #[test]
    fn a_sandwiched_note_must_touch_both_sides() {
        assert_eq!(
            merged(&[Note(6900.0, 40), Gap(1), Note(7100.0, 4), Note(6900.0, 40)]),
            [(0, 39), (41, 44), (45, 84)]
        );
        assert_eq!(
            merged(&[Note(6900.0, 40), Note(7100.0, 4), Gap(1), Note(6900.0, 40)]),
            [(0, 39), (40, 43), (45, 84)]
        );
    }

    #[test]
    fn a_gap_merges_up_to_40_ms() {
        let gapped = |gap: usize, last: f64| merged(&[Note(6900.0, 40), Gap(gap), Note(last, 40)]);
        assert_eq!(gapped(8, 6900.0), [(0, 87)]);
        assert_eq!(gapped(9, 6900.0), [(0, 39), (49, 88)]);
        assert_eq!(gapped(8, 6950.0), [(0, 87)]);
        assert_eq!(gapped(8, 6950.1), [(0, 39), (48, 87)]);
    }

    #[test]
    fn a_gap_with_voiced_frames_merges_the_same_way() {
        let gapped = |tail: usize| {
            merged(&[
                Note(6900.0, 40),
                Gap(3),
                Stray(7500.0, 3),
                Gap(tail),
                Note(6900.0, 40),
            ])
        };
        assert_eq!(gapped(2), [(0, 87)]);
        assert_eq!(gapped(3), [(0, 39), (49, 88)]);
    }

    #[test]
    fn an_onset_candidate_keeps_the_boundary() {
        let touching = [Note(6900.0, 40), Note(6900.0, 40)];
        let at = |strength: f64| Song::new(&touching).with_onset(40, strength).merged();
        assert_eq!(at(0.5), [(0, 39), (40, 79)]);
        assert_eq!(at(0.499), [(0, 79)]);

        let gapped = [Note(6900.0, 40), Gap(8), Note(6900.0, 40)];
        let at = |strength: f64| Song::new(&gapped).with_onset(44, strength).merged();
        assert_eq!(at(0.5), [(0, 39), (48, 87)]);
        assert_eq!(at(0.499), [(0, 87)]);

        // はさまれた音符は、2 つの境目 (40 と 52) のどちらの候補でもまとめない。
        let sandwiched = [Note(6900.0, 40), Note(7100.0, 12), Note(6900.0, 40)];
        for boundary in [40, 52] {
            let at = |strength: f64| {
                Song::new(&sandwiched)
                    .with_onset(boundary, strength)
                    .merged()
            };
            assert_eq!(at(0.5), [(0, 39), (40, 51), (52, 91)], "{boundary}");
            assert_eq!(at(0.499), [(0, 91)], "{boundary}");
        }
    }

    #[test]
    fn a_zero_strength_is_not_a_candidate() {
        let rules = MergeRules {
            min_onset_strength: 0.0,
            ..MergeRules::default()
        };
        let touching = Song::new(&[Note(6900.0, 40), Note(6900.0, 40)]);
        assert_eq!(touching.merged_with(&rules), [(0, 79)]);
        assert_eq!(
            touching.with_onset(40, 0.001).merged_with(&rules),
            [(0, 39), (40, 79)]
        );
    }

    #[test]
    fn the_onset_window_is_4_frames() {
        let touching = [Note(6900.0, 40), Note(6900.0, 40)];
        let at = |frame: usize| Song::new(&touching).with_onset(frame, 0.5).merged();
        assert_eq!(at(36), [(0, 39), (40, 79)]);
        assert_eq!(at(35), [(0, 79)]);
        assert_eq!(at(44), [(0, 39), (40, 79)]);
        assert_eq!(at(45), [(0, 79)]);

        // 隙間があるときは、前は隙間の最初のフレーム (40)、後ろは次の音符の最初 (48) から数える。
        let gapped = [Note(6900.0, 40), Gap(8), Note(6900.0, 40)];
        let at = |frame: usize| Song::new(&gapped).with_onset(frame, 0.5).merged();
        assert_eq!(at(36), [(0, 39), (48, 87)]);
        assert_eq!(at(35), [(0, 87)]);
        assert_eq!(at(52), [(0, 39), (48, 87)]);
        assert_eq!(at(53), [(0, 87)]);
    }

    #[test]
    fn the_onset_window_is_cut_at_the_ends_of_the_sequence() {
        let previous = FrameRange { first: 0, last: 0 };
        let next = FrameRange { first: 1, last: 2 };
        assert!(has_onset_at_boundary(&[0.5, 0.0, 0.0], previous, next, 0.5));
        assert!(has_onset_at_boundary(&[0.0, 0.0, 0.5], previous, next, 0.5));
        assert!(!has_onset_at_boundary(
            &[0.0, 0.0, 0.0],
            previous,
            next,
            0.5
        ));
    }

    #[test]
    fn many_fragments_become_one() {
        assert_eq!(merged(&[Note(6900.0, 10); 5]), [(0, 49)]);
        assert_eq!(
            merged(&[
                Note(6900.0, 40),
                Gap(8),
                Note(6900.0, 40),
                Note(7100.0, 12),
                Note(6900.0, 40),
                Note(6930.0, 40),
                Gap(4),
                Note(6910.0, 20),
            ]),
            [(0, 203)]
        );
    }

    #[test]
    fn the_sandwich_is_checked_before_the_pair() {
        // 先に 6900 と 6945 をまとめると中心音高が 6945 になり、6860 とつながらない。
        assert_eq!(
            merged(&[Note(6900.0, 10), Note(6945.0, 12), Note(6860.0, 40)]),
            [(0, 61)]
        );
    }

    #[test]
    fn a_later_merge_reopens_an_earlier_sandwich() {
        // 後ろの 2 つがまとまると中心音高が 6935 になり、2 つ前の 6900 からの 3 つ組が条件を満たす。
        assert_eq!(
            merged(&[
                Note(6900.0, 20),
                Note(7100.0, 4),
                Note(6970.0, 10),
                Note(6935.0, 40),
            ]),
            [(0, 73)]
        );
    }

    #[test]
    fn the_center_is_recomputed_before_the_next_comparison() {
        // まとめた 2 つの中心音高は 6940 で、6985 との差は 45。
        assert_eq!(
            merged(&[Note(6900.0, 10), Note(6940.0, 40), Note(6985.0, 40)]),
            [(0, 89)]
        );
        // まとめた 2 つの中心音高は 6900 で、6985 との差は 85。
        assert_eq!(
            merged(&[Note(6900.0, 40), Note(6940.0, 10), Note(6985.0, 40)]),
            [(0, 49), (50, 89)]
        );
    }

    #[test]
    fn empty_and_single_notes_are_kept() {
        assert_eq!(merged(&[]), []);
        assert_eq!(merged(&[Gap(3), Note(6900.0, 40), Gap(3)]), [(3, 42)]);
    }

    #[test]
    fn cancel_returns_none() {
        for parts in [&[][..], &[Note(6900.0, 40), Note(6900.0, 40)][..]] {
            let song = Song::new(parts);
            let merged = merge_fragments(
                &song.ranges,
                &song.f0,
                &song.onset,
                HOP,
                SAMPLE_RATE,
                &MergeRules::default(),
                &mut || true,
            );
            assert_eq!(merged, None);
        }
    }

    #[test]
    fn stop_is_asked_at_the_start_and_every_256_positions() {
        // 高さが交互で長いので、どれもまとまらない。 見る位置は 599 個。
        let parts: Vec<Part> = (0..600)
            .map(|i| Note(if i % 2 == 0 { 6900.0 } else { 7100.0 }, 20))
            .collect();
        let song = Song::new(&parts);
        // `answer` 回目の呼び出しでキャンセルする。
        let run = |answer: usize| {
            let mut calls = 0;
            let merged = merge_fragments(
                &song.ranges,
                &song.f0,
                &song.onset,
                HOP,
                SAMPLE_RATE,
                &MergeRules::default(),
                &mut || {
                    calls += 1;
                    calls == answer
                },
            );
            (calls, merged.map(|ranges| ranges.len()))
        };
        assert_eq!(run(0), (3, Some(600)));
        assert_eq!(run(2), (2, None));
        assert_eq!(run(3), (3, None));
    }
}
