//! 自分の音符が、お手本のどの音符に当たるかを決める。
//!
//! 手の対応を先に組にし、残りを手の対応の前後の区間に分けて、区間ごとに、順番を変えない組み合わせの
//! うち費用の合計が最も小さいものを選ぶ。

mod candidates;
mod chain;

use vox_model::{Cents, Seconds};

use candidates::candidates;
use chain::best_chain;

/// 対応を求める音符 1 つ。 start と end は出力時刻の秒。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteToMatch {
    pub start: Seconds,
    pub end: Seconds,
    pub center: Cents,
}

/// 自分の音符の対応の決め方。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MatchRule {
    /// 自動で決める。
    #[default]
    Automatic,
    /// 手の対応。 相手のお手本の音符の番号 (続き番号でなくてよい。 使えない音符の番号も含めてよい)。
    Manual(Vec<usize>),
    /// 対応させない。
    Excluded,
}

/// 自分の音符と、その対応の決め方。
#[derive(Debug, Clone, PartialEq)]
pub struct OwnNoteToMatch {
    pub note: NoteToMatch,
    pub rule: MatchRule,
}

/// 対応の組 1 つ。 own と reference は、渡した列での番号で、小さい順。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedGroup {
    pub own: Vec<usize>,
    pub reference: Vec<usize>,
    pub manual: bool,
}

/// 結果。 組は、最初の自分の音符の番号の順。 どの組にも入らない音符が「対応なし」。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NoteMatching {
    pub groups: Vec<MatchedGroup>,
}

/// 自分の音符とお手本の音符の対応を求める。
///
/// reference の `None` は、使えない音符 (使わない、隠れている)。 番号は、入力でも結果でも、`None` も
/// 数えた渡した列での位置とする。 使えない音符は、どの組にも入れず、自動の計算では、ないものとして扱う
/// (その前後の音符は隣り合うとみなし、まとめられる)。
///
/// 自動で結ぶのは、始まりの差が 400 ms 以内で、高さの差が 200 セント以内で、実際の時刻で重なる長さが
/// 短いほうの長さの 2 割以上の組だけである。
///
/// transpose_semitones は「自分の歌 − お手本」の半音。 高さの差はお手本に移調量を足して比べ、オクターブの
/// 倍数は除かない (足した後に 1 オクターブ違う音符は結ばない)。 None は移調量が「なし」で、高さの差を
/// 見ない。
///
/// 値が有限でない音符と、長さが 0 以下の音符は、手の対応のほかでは結ばず、またいでまとめない。
///
/// 手の対応の番号は、重なりと列の外の番号を除き、1 つも残らなければ「対応させない」とする。 順番の
/// 入れ替わりは、使えない相手も含めた最初と最後で直前に採った行と比べ、入れ替わる行は自動で決める。
/// 組には使える相手だけを入れる。 使える相手が 1 つもない行は「対応させない」と同じとするが、入れ替わりの
/// 判定には数える。 使えない相手を呼ぶ側で除くと、この判定と区間の分け方が変わるので、`None` のまま渡す。
///
/// 始まりの差の上限 (400 ms) の中にある音符の数が少ないこと (1 本の歌) を前提にする。 同じ時刻に
/// 大量の音符が重なる列では、時間が音符の数の 2 乗で延びる。
pub fn match_notes(
    own: &[OwnNoteToMatch],
    reference: &[Option<NoteToMatch>],
    transpose_semitones: Option<i32>,
) -> NoteMatching {
    // 自動で決める音符だけを Some にする。
    let mut automatic_own: Vec<Option<NoteToMatch>> = Vec::with_capacity(own.len());
    // 採った手の対応。 使える相手が 1 つもない行も、順番の比較のために入れる。
    let mut rows: Vec<ManualRow> = Vec::new();
    for (index, entry) in own.iter().enumerate() {
        let automatic = match &entry.rule {
            MatchRule::Automatic => true,
            MatchRule::Excluded => false,
            MatchRule::Manual(partners) => match ManualRow::new(index, partners, reference) {
                Some(row) if rows.last().is_none_or(|last| row.follows(last)) => {
                    rows.push(row);
                    false
                }
                Some(_) => true,
                None => false,
            },
        };
        automatic_own.push(with_valid_values(entry.note).filter(|_| automatic));
    }
    // 組を作り、区間を分けるのは、使える相手のある行だけ。
    rows.retain(|row| !row.partners.is_empty());

    // 使えない音符を詰めた列と、詰める前の番号。 値が有限でないか長さが 0 以下の音符は、詰めずに
    // 残して、まとまりを切る。
    let (numbers, packed): (Vec<usize>, Vec<Option<NoteToMatch>>) = reference
        .iter()
        .enumerate()
        .filter_map(|(number, note)| note.map(|note| (number, with_valid_values(note))))
        .unzip();

    let mut groups = manual_groups(&rows, reference.len());
    // 手の対応の間の区間を、別々に解く。 区間の端は、行の自分の音符と、行の相手の最初と最後。
    let mut own_from = 0;
    let mut reference_from = 0;
    let ends = rows
        .iter()
        .map(|row| (row.own, row.first, row.own + 1, row.last + 1))
        .chain([(own.len(), reference.len(), own.len(), reference.len())]);
    for (own_to, reference_to, next_own, next_reference) in ends {
        let own_segment = &automatic_own[own_from..own_to];
        let packed_from = numbers.partition_point(|&number| number < reference_from);
        let packed_to = numbers.partition_point(|&number| number < reference_to);
        // 前後の行の範囲が重なる区間は、空になる。
        let reference_segment = packed.get(packed_from..packed_to).unwrap_or_default();
        let found = candidates(own_segment, reference_segment, transpose_semitones);
        let best = best_chain(&found, own_segment.len(), reference_segment.len());
        groups.extend(best.into_iter().map(|candidate| {
            MatchedGroup {
                own: candidate.own.indices().map(|i| own_from + i).collect(),
                reference: candidate
                    .reference
                    .indices()
                    .map(|i| numbers[packed_from + i])
                    .collect(),
                manual: false,
            }
        }));
        own_from = next_own;
        reference_from = next_reference;
    }
    groups.sort_by_key(|group| group.own.first().copied());
    NoteMatching { groups }
}

/// 値が自動の計算に使える音符 (値が有限で、長さが正)。 使えない音符 (`None`) とは別の条件。
fn with_valid_values(note: NoteToMatch) -> Option<NoteToMatch> {
    let finite = note.start.0.is_finite() && note.end.0.is_finite() && note.center.0.is_finite();
    (finite && note.end.0 > note.start.0).then_some(note)
}

/// 採る手の対応 1 行。
struct ManualRow {
    own: usize,
    /// 使えない相手も含めた、最初と最後の相手。
    first: usize,
    last: usize,
    /// 使える相手。 小さい順で、重なりがない。
    partners: Vec<usize>,
}

impl ManualRow {
    /// 番号を整える。 列の中の番号が 1 つもなければ `None`。
    fn new(own: usize, partners: &[usize], reference: &[Option<NoteToMatch>]) -> Option<ManualRow> {
        let mut partners: Vec<usize> = partners
            .iter()
            .copied()
            .filter(|&partner| partner < reference.len())
            .collect();
        partners.sort_unstable();
        partners.dedup();
        let (first, last) = (*partners.first()?, *partners.last()?);
        partners.retain(|&partner| reference[partner].is_some());
        Some(ManualRow {
            own,
            first,
            last,
            partners,
        })
    }

    /// 前の行と順番が入れ替わらないか。
    fn follows(&self, previous: &ManualRow) -> bool {
        previous.first <= self.first && previous.last <= self.last
    }
}

/// 使える相手を 1 つでも共有する行を (ほかの行を介するものも) まとめて、組にする。
fn manual_groups(rows: &[ManualRow], reference_len: usize) -> Vec<MatchedGroup> {
    // 行の番号の union-find。 根は、まとまりの中で最も前の行。
    let mut parents: Vec<usize> = (0..rows.len()).collect();
    let root = |parents: &[usize], mut row: usize| {
        while parents[row] != row {
            row = parents[row];
        }
        row
    };
    let mut owners: Vec<Option<usize>> = vec![None; reference_len];
    for (row, manual) in rows.iter().enumerate() {
        for &partner in &manual.partners {
            if let Some(owner) = owners[partner] {
                let (a, b) = (root(&parents, owner), root(&parents, row));
                parents[a.max(b)] = a.min(b);
            }
            owners[partner] = Some(row);
        }
    }

    let mut groups: Vec<MatchedGroup> = Vec::new();
    // 根の行が入った組の番号。
    let mut group_of: Vec<usize> = vec![0; rows.len()];
    for (row, manual) in rows.iter().enumerate() {
        let top = root(&parents, row);
        if top == row {
            group_of[row] = groups.len();
            groups.push(MatchedGroup {
                own: Vec::new(),
                reference: Vec::new(),
                manual: true,
            });
        }
        let group = &mut groups[group_of[top]];
        group.own.push(manual.own);
        group.reference.extend_from_slice(&manual.partners);
    }
    for group in &mut groups {
        group.reference.sort_unstable();
        group.reference.dedup();
    }
    groups
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::candidates::Candidate;
    use super::*;

    /// (始まり, 終わり, 高さ) の音符。
    fn note(start: f64, end: f64, cents: f64) -> NoteToMatch {
        NoteToMatch {
            start: Seconds(start),
            end: Seconds(end),
            center: Cents(cents),
        }
    }

    /// 長さ 0.4 秒の音符の列。 引数は (始まり, 高さ)。
    fn notes(values: &[(f64, f64)]) -> Vec<NoteToMatch> {
        values
            .iter()
            .map(|&(start, cents)| note(start, start + 0.4, cents))
            .collect()
    }

    fn automatic(own: &[NoteToMatch]) -> Vec<OwnNoteToMatch> {
        own.iter()
            .map(|&note| OwnNoteToMatch {
                note,
                rule: MatchRule::Automatic,
            })
            .collect()
    }

    /// お手本の列を、すべて使える音符として渡す形にする。
    fn all_usable(notes: &[NoteToMatch]) -> Vec<Option<NoteToMatch>> {
        notes.iter().copied().map(Some).collect()
    }

    /// すべて自動で対応を求め、(自分の番号, お手本の番号) の列を返す。
    fn matched(
        own: &[NoteToMatch],
        reference: &[NoteToMatch],
        transpose: Option<i32>,
    ) -> Vec<(Vec<usize>, Vec<usize>)> {
        match_notes(&automatic(own), &all_usable(reference), transpose)
            .groups
            .into_iter()
            .map(|group| {
                assert!(!group.manual);
                (group.own, group.reference)
            })
            .collect()
    }

    type Pairs = Vec<(Vec<usize>, Vec<usize>)>;

    fn pairs(values: &[(&[usize], &[usize])]) -> Pairs {
        values
            .iter()
            .map(|&(own, reference)| (own.to_vec(), reference.to_vec()))
            .collect()
    }

    #[test]
    fn the_same_melody_matches_in_order() {
        let reference = notes(&[
            (10.0, 6000.0),
            (10.5, 6200.0),
            (11.0, 6400.0),
            (11.5, 6500.0),
            (12.0, 6400.0),
            (12.5, 6200.0),
        ]);
        let expected = pairs(&[
            (&[0], &[0]),
            (&[1], &[1]),
            (&[2], &[2]),
            (&[3], &[3]),
            (&[4], &[4]),
            (&[5], &[5]),
        ]);
        for shift in [0.0, -0.2, 0.2] {
            let own = notes(&[
                (10.03 + shift, 6020.0),
                (10.47 + shift, 6180.0),
                (11.03 + shift, 6420.0),
                (11.47 + shift, 6480.0),
                (12.03 + shift, 6420.0),
                (12.47 + shift, 6180.0),
            ]);
            assert_eq!(matched(&own, &reference, Some(0)), expected, "{shift}");
        }
    }

    #[test]
    fn notes_outside_the_limits_are_not_matched() {
        // (お手本の終わり, 自分の始まり, 自分の終わり, 自分の高さ, 移調量, 結ぶか)。
        // お手本は 10 秒から始まる、高さ 6000 の 1 個。
        type Row = (f64, f64, f64, f64, Option<i32>, bool);
        let rows: [Row; 17] = [
            // 始まりの差の上限 400 ms
            (11.0, 10.4, 11.4, 6000.0, Some(0), true),
            (11.0, 9.6, 10.6, 6000.0, Some(0), true),
            (11.0, 10.401, 11.401, 6000.0, Some(0), false),
            (11.0, 9.599, 10.599, 6000.0, Some(0), false),
            // 高さの差の上限 200 セント
            (10.4, 10.0, 10.4, 6200.0, Some(0), true),
            (10.4, 10.0, 10.4, 5800.0, Some(0), true),
            (10.4, 10.0, 10.4, 6201.0, Some(0), false),
            (10.4, 10.0, 10.4, 5799.0, Some(0), false),
            // 重なりの割合の下限 0.2
            (10.4, 10.32, 10.72, 6000.0, Some(0), true),
            (10.4, 9.68, 10.08, 6000.0, Some(0), true),
            (10.4, 10.321, 10.721, 6000.0, Some(0), false),
            (10.4, 9.679, 10.079, 6000.0, Some(0), false),
            // 重なりの割合は、短いほうの長さで見る
            (11.0, 10.1, 10.15, 6000.0, Some(0), true),
            // 移調量が「なし」では、始まりの差と重なりだけを見る
            (11.0, 10.4, 11.4, 9000.0, None, true),
            (11.0, 10.401, 11.401, 9000.0, None, false),
            (10.4, 10.32, 10.72, 9000.0, None, true),
            (10.4, 10.321, 10.721, 9000.0, None, false),
        ];
        for (reference_end, start, end, cents, transpose, joined) in rows {
            let expected = if joined {
                pairs(&[(&[0], &[0])])
            } else {
                pairs(&[])
            };
            let reference = [note(10.0, reference_end, 6000.0)];
            let own = [note(start, end, cents)];
            assert_eq!(
                matched(&own, &reference, transpose),
                expected,
                "{reference_end} {start} {end} {cents} {transpose:?}"
            );
        }
    }

    #[test]
    fn pitch_is_compared_after_transposing() {
        let reference = notes(&[(10.0, 6000.0)]);
        let rows: [(f64, Option<i32>, bool); 11] = [
            (5700.0, Some(-3), true),
            (5700.0, Some(0), false),
            (6300.0, Some(3), true),
            (6300.0, Some(0), false),
            // オクターブ違いは、始まりがそろい、ほかに候補がなくても結ばない
            (7200.0, Some(0), false),
            (4800.0, Some(0), false),
            (8400.0, Some(0), false),
            // 移調量がオクターブを含めば結ぶ
            (7200.0, Some(12), true),
            (4800.0, Some(-12), true),
            (6600.0, None, true),
            (7200.0, None, true),
        ];
        for (cents, transpose, joined) in rows {
            let expected = if joined {
                pairs(&[(&[0], &[0])])
            } else {
                pairs(&[])
            };
            let own = notes(&[(10.0, cents)]);
            assert_eq!(
                matched(&own, &reference, transpose),
                expected,
                "{cents} {transpose:?}"
            );
        }
    }

    #[test]
    fn extra_notes_stay_unmatched() {
        let longer = notes(&[(10.0, 6000.0), (10.5, 6900.0), (11.0, 6200.0)]);
        let shorter = notes(&[(10.0, 6000.0), (11.0, 6200.0)]);
        assert_eq!(
            matched(&longer, &shorter, Some(0)),
            pairs(&[(&[0], &[0]), (&[2], &[1])])
        );
        assert_eq!(
            matched(&shorter, &longer, Some(0)),
            pairs(&[(&[0], &[0]), (&[1], &[2])])
        );

        let melody = notes(&[(10.0, 6000.0)]);
        for cents in [6400.0, 6700.0] {
            let harmony = notes(&[(10.0, cents)]);
            assert_eq!(matched(&harmony, &melody, Some(0)), pairs(&[]), "{cents}");
        }

        assert_eq!(matched(&[], &[], Some(0)), pairs(&[]));
        assert_eq!(matched(&[], &melody, Some(0)), pairs(&[]));
        assert_eq!(matched(&melody, &[], Some(0)), pairs(&[]));
        assert_eq!(matched(&melody, &melody, Some(0)), pairs(&[(&[0], &[0])]));
    }

    /// 1 個の音符 single と列 parts を、両方の向きで対応させ、まとまる parts の番号を確かめる。
    fn assert_grouped(
        single: NoteToMatch,
        parts: &[NoteToMatch],
        transpose: Option<i32>,
        expected: &[usize],
    ) {
        assert_eq!(
            matched(&[single], parts, transpose),
            pairs(&[(&[0], expected)]),
            "single is own: {single:?} {parts:?}"
        );
        assert_eq!(
            matched(parts, &[single], transpose),
            pairs(&[(expected, &[0])]),
            "single is reference: {single:?} {parts:?}"
        );
    }

    #[test]
    fn split_notes_are_grouped() {
        let whole = note(10.0, 11.0, 6000.0);
        let part = |start: f64, end: f64| note(start, end, 6000.0);
        let some = Some(0);

        assert_grouped(whole, &[part(10.0, 10.4), part(10.45, 11.0)], some, &[0, 1]);
        assert_grouped(
            whole,
            &[
                part(10.0, 10.2),
                part(10.25, 10.45),
                part(10.5, 10.7),
                part(10.75, 11.0),
            ],
            some,
            &[0, 1, 2, 3],
        );
        assert_grouped(
            whole,
            &[
                part(10.0, 10.16),
                part(10.2, 10.36),
                part(10.4, 10.56),
                part(10.6, 10.76),
                part(10.8, 10.96),
            ],
            some,
            &[0, 1, 2, 3],
        );
        assert_grouped(whole, &[part(10.0, 10.4), part(10.5, 11.0)], some, &[0, 1]);
        assert_grouped(whole, &[part(10.0, 10.4), part(10.501, 11.0)], some, &[0]);

        let between = note(10.0, 11.0, 6035.0);
        assert_grouped(
            between,
            &[part(10.0, 10.4), note(10.45, 11.0, 6070.0)],
            some,
            &[0, 1],
        );
        assert_grouped(
            between,
            &[part(10.0, 10.4), note(10.45, 11.0, 6071.0)],
            some,
            &[0],
        );

        let halves = [part(10.0, 10.4), part(10.5, 10.9)];
        assert_grouped(part(10.0, 10.7), &halves, some, &[0, 1]);
        assert_grouped(part(10.0, 10.699), &halves, some, &[0]);
        // 始まりをそろえれば重なるが、実際の時刻では、後ろの音符の半分が重ならない。
        assert_grouped(whole, &[part(10.3, 10.7), part(10.75, 11.3)], some, &[0]);
        assert_grouped(
            whole,
            &[part(10.3, 10.7), part(10.75, 11.25)],
            some,
            &[0, 1],
        );
        assert_grouped(whole, &[part(10.3, 10.7), part(10.75, 11.251)], some, &[0]);

        // 平均の高さは 6017.5。
        let weighted = [part(10.0, 10.6), note(10.65, 10.85, 6070.0)];
        assert_grouped(note(10.0, 11.0, 5817.5), &weighted, some, &[0, 1]);
        assert_grouped(note(10.0, 11.0, 5817.4), &weighted, some, &[0]);
    }

    #[test]
    fn the_pitch_spread_is_checked_without_transposition() {
        let single = note(10.0, 11.0, 9000.0);
        let first = note(10.0, 10.4, 6000.0);
        assert_grouped(single, &[first, note(10.45, 11.0, 6070.0)], None, &[0, 1]);
        assert_grouped(single, &[first, note(10.45, 11.0, 6071.0)], None, &[0]);
    }

    #[test]
    fn each_extra_grouped_note_adds_to_the_cost() {
        // 自分の 2 個目の音符を分けて結ぶと、その組の費用は、始まりの差の 0.1 と高さの差の 0.16 に、
        // 重なりの分 (長さ 0.468 秒で 0.1397、0.4695 秒で 0.1403) を足した値になる。 まとめるほうは、
        // この音符を結ばない 0.3 と、2 個目の 0.1。 合わせた 0.4 を超えると、まとめるほうが安い。
        let reference = [note(10.0, 10.4, 6000.0), note(10.45, 11.0, 6000.0)];
        let own = |length: f64| {
            [
                note(10.0, 11.0, 6000.0),
                note(10.75, 10.75 + length, 6200.0),
            ]
        };
        assert_eq!(
            matched(&own(0.468), &reference, Some(0)),
            pairs(&[(&[0], &[0]), (&[1], &[1])])
        );
        assert_eq!(
            matched(&own(0.4695), &reference, Some(0)),
            pairs(&[(&[0], &[0, 1])])
        );
    }

    #[test]
    fn the_unmatched_cost_is_balanced() {
        // 自分 1 とお手本 0 だけを結ぶと、その費用は 0 で、残る 2 音を結ばない費用が 0.6。 2 組に分けた
        // 費用の合計は、自分 0 の終わりが 10.344 秒で 0.5995、10.342 秒で 0.601。
        let reference = [note(10.0, 10.4, 6000.0), note(10.3, 10.7, 6200.0)];
        let own = |end: f64| [note(9.7, end, 5800.0), note(10.0, 10.65, 6000.0)];
        assert_eq!(
            matched(&own(10.344), &reference, Some(0)),
            pairs(&[(&[0], &[0]), (&[1], &[1])])
        );
        assert_eq!(
            matched(&own(10.342), &reference, Some(0)),
            pairs(&[(&[1], &[0])])
        );
    }

    #[test]
    fn the_overlap_share_never_exceeds_one() {
        // 同じ時刻の 2 個をまとめると、重なりは短いほうの長さの 2 倍になる。 1 で止めないと、
        // まとめる組の費用が下がって、([0], [0, 1]) が選ばれる。
        let reference = [note(10.0, 10.4, 6000.0), note(10.0, 10.4, 6000.0)];
        let own = [note(10.0, 10.4, 6000.0), note(10.2, 10.6, 6100.0)];
        assert_eq!(
            matched(&own, &reference, Some(0)),
            pairs(&[(&[0], &[0]), (&[1], &[1])])
        );
    }

    #[test]
    fn the_gap_inside_a_group_is_not_counted_as_length() {
        // まとめた長さに 100 ms の間を入れると、重なりの割合が 0.8 に下がり、分けた 2 組になる。
        let reference = [note(10.0, 10.2, 6000.0), note(10.3, 10.5, 6000.0)];
        let own = [note(10.0, 11.0, 6000.0), note(10.21, 10.327, 6200.0)];
        assert_eq!(
            matched(&own, &reference, Some(0)),
            pairs(&[(&[0], &[0, 1])])
        );
    }

    #[test]
    fn repeated_notes_match_one_to_one() {
        let own = [note(10.0, 10.4, 6000.0), note(10.45, 10.85, 6000.0)];
        let reference = [note(10.02, 10.42, 6000.0), note(10.47, 10.87, 6000.0)];
        assert_eq!(
            matched(&own, &reference, Some(0)),
            pairs(&[(&[0], &[0]), (&[1], &[1])])
        );
    }

    #[test]
    fn groups_are_never_many_to_many() {
        let own = [note(10.0, 10.45, 6000.0), note(10.5, 11.0, 6000.0)];
        let reference = [
            note(10.0, 10.3, 6000.0),
            note(10.35, 10.65, 6000.0),
            note(10.7, 10.98, 6000.0),
        ];
        assert_eq!(
            matched(&own, &reference, Some(0)),
            pairs(&[(&[0], &[0]), (&[1], &[1, 2])])
        );
    }

    /// 始まりが 10 秒から 1 秒おきの、音階の列。
    fn scale(count: usize) -> Vec<NoteToMatch> {
        let values = [
            (10.0, 6000.0),
            (11.0, 6200.0),
            (12.0, 6400.0),
            (13.0, 6500.0),
            (14.0, 6700.0),
            (15.0, 6900.0),
            (16.0, 7100.0),
        ];
        notes(&values[..count])
    }

    /// 手の対応を付けて求め、(自分の番号, お手本の番号, 手の対応か) の列を返す。
    fn matched_with(
        own: &[NoteToMatch],
        reference: &[NoteToMatch],
        rules: &[(usize, MatchRule)],
    ) -> Groups {
        matched_marked(own, &all_usable(reference), rules)
    }

    /// 使えない音符 (None) を含むお手本で、`matched_with` と同じことをする。
    fn matched_marked(
        own: &[NoteToMatch],
        reference: &[Option<NoteToMatch>],
        rules: &[(usize, MatchRule)],
    ) -> Groups {
        let mut own = automatic(own);
        for (index, rule) in rules {
            own[*index].rule = rule.clone();
        }
        match_notes(&own, reference, Some(0))
            .groups
            .into_iter()
            .map(|group| (group.own, group.reference, group.manual))
            .collect()
    }

    fn manual(partners: &[usize]) -> MatchRule {
        MatchRule::Manual(partners.to_vec())
    }

    type Groups = Vec<(Vec<usize>, Vec<usize>, bool)>;

    fn groups(values: &[(&[usize], &[usize], bool)]) -> Groups {
        values
            .iter()
            .map(|&(own, reference, manual)| (own.to_vec(), reference.to_vec(), manual))
            .collect()
    }

    const HAND: bool = true;
    const AUTO: bool = false;

    #[test]
    fn manual_partners_are_kept() {
        assert_eq!(
            matched_with(&scale(5), &scale(5), &[(1, manual(&[2]))]),
            groups(&[
                (&[0], &[0], AUTO),
                (&[1], &[2], HAND),
                (&[3], &[3], AUTO),
                (&[4], &[4], AUTO),
            ])
        );
    }

    #[test]
    fn manual_partners_need_not_be_consecutive() {
        assert_eq!(
            matched_with(&scale(5), &scale(5), &[(1, manual(&[1, 3]))]),
            groups(&[
                (&[0], &[0], AUTO),
                (&[1], &[1, 3], HAND),
                (&[4], &[4], AUTO),
            ])
        );
    }

    #[test]
    fn manual_partners_ignore_the_limits() {
        let own = notes(&[(50.0, 9000.0)]);
        let reference = notes(&[(10.0, 6000.0)]);
        assert_eq!(
            matched_with(&own, &reference, &[(0, manual(&[0]))]),
            groups(&[(&[0], &[0], HAND)])
        );
    }

    #[test]
    fn a_manual_partner_is_not_extended() {
        let own = [note(10.0, 11.0, 6000.0)];
        let reference = [note(10.0, 10.4, 6000.0), note(10.45, 11.0, 6000.0)];
        assert_eq!(
            matched_with(&own, &reference, &[(0, manual(&[0]))]),
            groups(&[(&[0], &[0], HAND)])
        );
    }

    #[test]
    fn a_manual_match_does_not_change_beyond_another() {
        let before = matched_with(
            &scale(7),
            &scale(7),
            &[(1, manual(&[1])), (3, manual(&[3]))],
        );
        assert_eq!(
            before,
            groups(&[
                (&[0], &[0], AUTO),
                (&[1], &[1], HAND),
                (&[2], &[2], AUTO),
                (&[3], &[3], HAND),
                (&[4], &[4], AUTO),
                (&[5], &[5], AUTO),
                (&[6], &[6], AUTO),
            ])
        );
        let after = matched_with(
            &scale(7),
            &scale(7),
            &[(1, manual(&[0])), (3, manual(&[3]))],
        );
        assert_eq!(
            after,
            groups(&[
                (&[1], &[0], HAND),
                (&[2], &[2], AUTO),
                (&[3], &[3], HAND),
                (&[4], &[4], AUTO),
                (&[5], &[5], AUTO),
                (&[6], &[6], AUTO),
            ])
        );
    }

    #[test]
    fn automatic_matches_never_cross_a_manual_one() {
        let own = notes(&[(10.0, 6200.0), (10.6, 6000.0)]);
        let reference = notes(&[(10.3, 6000.0), (10.8, 6200.0)]);
        // 手の対応がなければ、自分 1 はお手本 0 と結べる所にある。
        assert_eq!(
            matched(&own[1..], &reference, Some(0)),
            pairs(&[(&[0], &[0])])
        );
        assert_eq!(
            matched_with(&own, &reference, &[(1, manual(&[1]))]),
            groups(&[(&[0], &[0], AUTO), (&[1], &[1], HAND)])
        );
        assert_eq!(
            matched_with(&own, &reference, &[(0, manual(&[1]))]),
            groups(&[(&[0], &[1], HAND)])
        );
    }

    #[test]
    fn manual_lists_are_cleaned() {
        assert_eq!(
            matched_with(&scale(3), &scale(3), &[(1, manual(&[1, 1, 9]))]),
            groups(&[(&[0], &[0], AUTO), (&[1], &[1], HAND), (&[2], &[2], AUTO),])
        );
        for partners in [&[9][..], &[]] {
            assert_eq!(
                matched_with(&scale(3), &scale(3), &[(1, manual(partners))]),
                groups(&[(&[0], &[0], AUTO), (&[2], &[2], AUTO)]),
                "{partners:?}"
            );
        }
    }

    #[test]
    fn an_excluded_note_lets_its_neighbor_match() {
        let own = [note(10.3, 10.56, 6000.0), note(10.45, 10.6, 6000.0)];
        let reference = [note(10.5, 10.6, 6000.0)];
        assert_eq!(
            matched_with(&own, &reference, &[]),
            groups(&[(&[1], &[0], AUTO)])
        );
        assert_eq!(
            matched_with(&own, &reference, &[(1, MatchRule::Excluded)]),
            groups(&[(&[0], &[0], AUTO)])
        );
    }

    #[test]
    fn notes_around_an_excluded_note_are_not_grouped() {
        let own = [
            note(10.0, 10.4, 6000.0),
            note(10.42, 10.46, 6000.0),
            note(10.48, 11.0, 6000.0),
        ];
        let reference = [note(10.0, 11.0, 6000.0)];
        assert_eq!(
            matched_with(&own, &reference, &[(1, MatchRule::Excluded)]),
            groups(&[(&[0], &[0], AUTO)])
        );
    }

    #[test]
    fn rows_with_a_common_partner_become_one_group() {
        let own = scale(2);
        let reference = scale(3);
        assert_eq!(
            matched_with(&own, &reference, &[(0, manual(&[0])), (1, manual(&[0]))]),
            groups(&[(&[0, 1], &[0], HAND)])
        );
        assert_eq!(
            matched_with(
                &own,
                &reference,
                &[(0, manual(&[0, 1])), (1, manual(&[1, 2]))]
            ),
            groups(&[(&[0, 1], &[0, 1, 2], HAND)])
        );
        assert_eq!(
            matched_with(&own, &reference, &[(0, manual(&[0, 1])), (1, manual(&[2]))]),
            groups(&[(&[0], &[0, 1], HAND), (&[1], &[2], HAND)])
        );
    }

    #[test]
    fn distant_rows_with_a_common_partner_become_one_group() {
        let reference: Vec<NoteToMatch> = (0..9)
            .map(|i| note(10.0 + f64::from(i), 10.4 + f64::from(i), 6000.0))
            .collect();
        assert_eq!(
            matched_with(
                &scale(3),
                &reference,
                &[
                    (0, manual(&[1, 5])),
                    (1, manual(&[3, 7])),
                    (2, manual(&[5, 8])),
                ]
            ),
            groups(&[(&[0, 2], &[1, 5, 8], HAND), (&[1], &[3, 7], HAND)])
        );
    }

    #[test]
    fn crossing_rows_become_automatic() {
        let own = notes(&[(10.0, 6000.0), (12.0, 6000.0)]);
        let reference = notes(&[
            (9.0, 6000.0),
            (10.0, 6000.0),
            (11.0, 6000.0),
            (12.0, 6000.0),
        ]);
        let rows = |first: &[usize], second: &[usize]| {
            matched_with(&own, &reference, &[(0, manual(first)), (1, manual(second))])
        };
        assert_eq!(
            rows(&[1], &[0]),
            groups(&[(&[0], &[1], HAND), (&[1], &[3], AUTO)])
        );
        assert_eq!(
            rows(&[1, 2], &[1, 3]),
            groups(&[(&[0, 1], &[1, 2, 3], HAND)])
        );
        assert_eq!(
            rows(&[0, 2], &[1, 2]),
            groups(&[(&[0, 1], &[0, 1, 2], HAND)])
        );
        assert_eq!(
            rows(&[0, 2], &[0, 1]),
            groups(&[(&[0], &[0, 2], HAND), (&[1], &[3], AUTO)])
        );
        assert_eq!(
            rows(&[1, 2], &[0, 2]),
            groups(&[(&[0], &[1, 2], HAND), (&[1], &[3], AUTO)])
        );
    }

    #[test]
    fn ties_are_settled_in_the_given_order() {
        let pair = [note(9.9, 10.3, 5960.0), note(10.1, 10.5, 6040.0)];
        let single = [note(10.0, 10.4, 6000.0)];
        assert_eq!(matched(&pair, &single, Some(0)), pairs(&[(&[0], &[0])]));
        assert_eq!(matched(&single, &pair, Some(0)), pairs(&[(&[0], &[0])]));

        // お手本 1 の高さが 6189.0625 なら、費用はどちらも 0.15125。 始まりの差が小さいほうを選ぶ。
        for (cents, partner) in [(6189.0625, 1), (6189.07, 0)] {
            let reference = [note(9.85, 10.265, 6000.0), note(10.0, 10.4, cents)];
            assert_eq!(
                matched(&single, &reference, Some(0)),
                pairs(&[(&[0], &[partner])]),
                "{cents}"
            );
        }
    }

    /// 自分 1 個とお手本 2 個を対応させ、相手のお手本の番号を確かめる。
    fn assert_partner(
        own: NoteToMatch,
        reference: [NoteToMatch; 2],
        transpose: Option<i32>,
        partner: usize,
    ) {
        assert_eq!(
            matched(&[own], &reference, transpose),
            pairs(&[(&[0], &[partner])]),
            "{reference:?}"
        );
    }

    #[test]
    fn the_cheaper_candidate_is_chosen() {
        // 始まりと高さ。 お手本 1 の費用は 0.1 (始まりの差 300 ms)。 お手本 0 の費用は、
        // 124 セントで 0.0992、126 セントで 0.1008。
        for (cents, partner) in [(6124.0, 0), (6126.0, 1)] {
            assert_partner(
                note(10.0, 11.0, 6000.0),
                [note(10.0, 10.25, cents), note(10.3, 10.6, 6000.0)],
                Some(0),
                partner,
            );
        }
        // 重なりと高さ。 お手本 0 の費用は 0.1333 (始まりの差 100 ms と、重なりの割合 2/3)。
        // お手本 1 の費用は、83 セントで 0.1331、84 セントで 0.1339。
        for (cents, partner) in [(6083.0, 1), (6084.0, 0)] {
            assert_partner(
                note(10.0, 10.6, 6000.0),
                [note(9.9, 10.2, 6000.0), note(10.2, 10.5, cents)],
                Some(0),
                partner,
            );
        }
    }

    #[test]
    fn only_the_pitch_term_is_dropped_without_transposition() {
        let own = note(10.0, 10.6, 6000.0);
        // 高さは見ない。 お手本 0 の費用は 0、お手本 1 の費用は 0.1 (始まりの差 300 ms)。
        assert_partner(
            own,
            [note(10.0, 10.25, 9000.0), note(10.3, 10.6, 6000.0)],
            None,
            0,
        );
        // 重なりは見る。 お手本 0 の費用は 0.1333 (始まりの差 100 ms と、重なりの割合 2/3)、
        // お手本 1 の費用は 0.0667 (始まりの差 200 ms)。
        assert_partner(
            own,
            [note(9.9, 10.2, 6000.0), note(10.2, 10.5, 9000.0)],
            None,
            1,
        );
        // 始まりの差は見る。 お手本 0 の費用は 0.1333、お手本 1 の費用は 0.1667 (始まりの差 350 ms と、
        // 重なりの割合 5/6)。
        assert_partner(
            own,
            [note(9.9, 10.2, 6000.0), note(10.35, 10.65, 6000.0)],
            None,
            0,
        );
    }

    #[test]
    fn each_extra_grouped_note_adds_to_the_cost_without_transposition() {
        // 自分 0 にお手本 2 個をまとめる得は 0.8。 2 組に分ける得の合計は 0.8924。 2 個目の 0.1 が
        // なければ、まとめる得が 0.9 になる。
        let reference = [note(10.0, 10.4, 6000.0), note(10.45, 11.0, 6000.0)];
        let own = [note(10.0, 11.0, 6000.0), note(10.8, 11.8, 9000.0)];
        assert_eq!(
            matched(&own, &reference, None),
            pairs(&[(&[0], &[0]), (&[1], &[1])])
        );
    }

    #[test]
    fn a_tiny_note_apart_is_not_matched() {
        // 長さ 1e-10 秒は、ns に丸めると 0 になる。 重なりがなければ結ばない。
        let tiny = [note(10.0, 10.0 + 1e-10, 6000.0)];
        let apart = [note(10.2, 10.6, 6000.0)];
        assert_eq!(matched(&tiny, &apart, Some(0)), pairs(&[]));
        assert_eq!(matched(&apart, &tiny, Some(0)), pairs(&[]));
    }

    #[test]
    fn notes_out_of_time_order_are_found() {
        let both = notes(&[(11.0, 6000.0), (10.0, 6400.0)]);
        assert_eq!(
            matched(&both, &both, Some(0)),
            pairs(&[(&[0], &[0]), (&[1], &[1])])
        );
    }

    #[test]
    fn notes_with_broken_values_are_not_matched() {
        let good = notes(&[(10.0, 6000.0), (11.0, 6200.0)]);
        let broken = [
            note(f64::NAN, 10.4, 6000.0),
            note(10.0, f64::INFINITY, 6000.0),
            note(10.0, 10.4, f64::NAN),
            note(10.0, 10.0, 6000.0),
            note(10.0, 9.9, 6000.0),
        ];
        for first in broken {
            let bad = [first, good[1]];
            assert_eq!(
                matched(&bad, &good, Some(0)),
                pairs(&[(&[1], &[1])]),
                "own {first:?}"
            );
            assert_eq!(
                matched(&good, &bad, Some(0)),
                pairs(&[(&[1], &[1])]),
                "reference {first:?}"
            );
            for (own, reference) in [(&bad[..], &good[..]), (&good[..], &bad[..])] {
                assert_eq!(
                    matched_with(own, reference, &[(0, manual(&[0]))]),
                    groups(&[(&[0], &[0], HAND), (&[1], &[1], AUTO)]),
                    "manual {first:?}"
                );
            }
        }
    }

    #[test]
    fn long_ties_do_not_slow_down() {
        let reference: Vec<NoteToMatch> = (0..1000)
            .map(|i| {
                let start = 0.5 * f64::from(i);
                note(start, start + 0.4, 6000.0)
            })
            .collect();
        let own: Vec<NoteToMatch> = (0..1000)
            .map(|i| {
                let start = 0.5 * f64::from(i) + 0.25;
                note(start, start + 0.4, 6000.0)
            })
            .collect();
        let expected: Pairs = (0..1000).map(|i| (vec![i], vec![i])).collect();
        assert_eq!(matched(&own, &reference, Some(0)), expected);
    }

    /// 始まりが 10 秒から 1 秒おきの、高さ 6000 のお手本 8 個。 unusable の番号は使えない音符にする。
    fn eight_with(unusable: &[usize]) -> Vec<Option<NoteToMatch>> {
        (0..8)
            .map(|i| {
                let start = 10.0 + i as f64;
                (!unusable.contains(&i)).then(|| note(start, start + 0.4, 6000.0))
            })
            .collect()
    }

    /// 長さ 0.4 秒、高さ 6000 の音符の列。 引数は始まり。
    fn level(starts: &[f64]) -> Vec<NoteToMatch> {
        starts
            .iter()
            .map(|&start| note(start, start + 0.4, 6000.0))
            .collect()
    }

    #[test]
    fn unusable_partners_keep_the_manual_rows() {
        let upper = [
            (&[0][..], &[0][..], AUTO),
            (&[1], &[1, 5], HAND),
            (&[3], &[3], HAND),
        ];
        // (自分の始まり, 1 の相手, 3 の相手, 使えない, 結果)
        type Row<'a> = (&'a [f64], &'a [usize], &'a [usize], &'a [usize], Groups);
        let rows: [Row<'_>; 6] = [
            (
                &[10.1, 11.0, 12.0, 13.0, 14.1],
                &[1, 2],
                &[1, 3],
                &[3],
                groups(&[
                    (&[0], &[0], AUTO),
                    (&[1, 3], &[1, 2], HAND),
                    (&[4], &[4], AUTO),
                ]),
            ),
            (
                &[10.1, 11.0, 12.0, 13.0, 14.1],
                &[1, 2],
                &[2, 3],
                &[2],
                groups(&[
                    (&[0], &[0], AUTO),
                    (&[1], &[1], HAND),
                    (&[3], &[3], HAND),
                    (&[4], &[4], AUTO),
                ]),
            ),
            (
                &[10.1, 11.0, 12.1, 13.0, 14.1],
                &[1, 5],
                &[3, 6],
                &[6],
                groups(&upper),
            ),
            (
                &[10.1, 11.0, 12.1, 13.0, 17.1],
                &[1, 5],
                &[3, 6],
                &[6],
                groups(&[upper[0], upper[1], upper[2], (&[4], &[7], AUTO)]),
            ),
            (
                &[10.1, 11.0, 13.0, 13.0, 16.1],
                &[1, 4],
                &[2, 5],
                &[1, 5],
                groups(&[
                    (&[0], &[0], AUTO),
                    (&[1], &[4], HAND),
                    (&[3], &[2], HAND),
                    (&[4], &[6], AUTO),
                ]),
            ),
            (
                &[13.1, 11.0, 13.0, 13.0, 13.1],
                &[1, 4],
                &[2, 5],
                &[1, 5],
                groups(&[(&[1], &[4], HAND), (&[3], &[2], HAND)]),
            ),
        ];
        for (starts, second, fourth, unusable, expected) in rows {
            let rules = [(1, manual(second)), (3, manual(fourth))];
            assert_eq!(
                matched_marked(&level(starts), &eight_with(unusable), &rules),
                expected,
                "{starts:?} {second:?} {fourth:?} {unusable:?}"
            );
        }
    }

    #[test]
    fn a_change_before_a_row_does_not_reach_beyond_it() {
        for second in [manual(&[1, 5]), manual(&[1, 2]), MatchRule::Automatic] {
            for (last_start, expected) in
                [(14.1, groups(&[])), (17.1, groups(&[(&[4], &[7], AUTO)]))]
            {
                let own = level(&[10.1, 11.0, 12.1, 13.0, last_start]);
                let rules = [(1, second.clone()), (3, manual(&[3, 6]))];
                let mut found = matched_marked(&own, &eight_with(&[6]), &rules);
                found.retain(|(own, _, _)| own.contains(&4));
                assert_eq!(found, expected, "{second:?} {last_start}");
            }
        }
    }

    #[test]
    fn a_row_keeps_its_range_when_partners_become_unusable() {
        let run = |last_start: f64, unusable: &[usize]| {
            matched_marked(
                &level(&[10.1, 12.0, last_start]),
                &eight_with(unusable),
                &[(1, manual(&[1, 3, 5]))],
            )
        };
        let rows: [(&[usize], &[usize]); 5] = [
            (&[], &[1, 3, 5]),
            (&[1], &[3, 5]),
            (&[3], &[1, 5]),
            (&[5], &[1, 3]),
            (&[1, 5], &[3]),
        ];
        for (unusable, partners) in rows {
            assert_eq!(
                run(16.1, unusable),
                groups(&[
                    (&[0], &[0], AUTO),
                    (&[1], partners, HAND),
                    (&[2], &[6], AUTO),
                ]),
                "{unusable:?}"
            );
        }
        assert_eq!(
            run(16.1, &[1, 3, 5]),
            groups(&[(&[0], &[0], AUTO), (&[2], &[6], AUTO)])
        );
        // お手本の 4 番 (14 秒) は行の範囲の中なので、自動では結ばない。
        let rows: [(&[usize], &[usize]); 3] = [(&[], &[1, 3, 5]), (&[5], &[1, 3]), (&[1, 5], &[3])];
        for (unusable, partners) in rows {
            assert_eq!(
                run(14.1, unusable),
                groups(&[(&[0], &[0], AUTO), (&[1], partners, HAND)]),
                "{unusable:?}"
            );
        }
    }

    #[test]
    fn a_row_without_usable_partners_does_not_split() {
        assert_eq!(
            matched_marked(
                &level(&[14.1, 13.0, 15.1]),
                &eight_with(&[3]),
                &[(1, manual(&[3]))]
            ),
            groups(&[(&[0], &[4], AUTO), (&[2], &[5], AUTO)])
        );
    }

    #[test]
    fn a_row_without_usable_partners_still_counts_for_the_order() {
        assert_eq!(
            matched_marked(
                &level(&[13.0, 14.0]),
                &eight_with(&[3]),
                &[(0, manual(&[3])), (1, manual(&[2]))]
            ),
            groups(&[(&[1], &[4], AUTO)])
        );
    }

    #[test]
    fn crossing_does_not_depend_on_usable_partners() {
        for unusable in [&[][..], &[1]] {
            assert_eq!(
                matched_marked(
                    &level(&[12.0, 13.0]),
                    &eight_with(unusable),
                    &[(0, manual(&[2])), (1, manual(&[1]))]
                ),
                groups(&[(&[0], &[2], HAND), (&[1], &[3], AUTO)]),
                "{unusable:?}"
            );
        }
        // 使える相手だけなら {1} と {2, 3} で順のとおりだが、使えない 4 番を含めると入れ替わっている。
        assert_eq!(
            matched_marked(
                &level(&[11.0, 15.0]),
                &eight_with(&[4]),
                &[(0, manual(&[1, 4])), (1, manual(&[2, 3]))]
            ),
            groups(&[(&[0], &[1], HAND), (&[1], &[5], AUTO)])
        );
    }

    #[test]
    fn unusable_notes_are_never_matched() {
        let own = level(&[10.0]);
        assert_eq!(matched_marked(&own, &[None], &[]), groups(&[]));
        assert_eq!(matched_marked(&own, &[None, None, None], &[]), groups(&[]));
    }

    #[test]
    fn notes_around_an_unusable_one_are_grouped() {
        let own = [note(10.0, 11.0, 6000.0)];
        let run = |middle: Option<NoteToMatch>, last_start: f64| {
            let reference = [
                Some(note(10.0, 10.4, 6000.0)),
                middle,
                Some(note(last_start, 11.0, 6000.0)),
            ];
            matched_marked(&own, &reference, &[])
        };
        let both = groups(&[(&[0], &[0, 2], AUTO)]);
        let first = groups(&[(&[0], &[0], AUTO)]);
        assert_eq!(run(None, 10.45), both);
        assert_eq!(run(None, 10.5), both);
        assert_eq!(run(None, 10.501), first);
        // 値が有限でない音符は、使えない音符と違い、まとまりを切る。
        assert_eq!(run(Some(note(10.41, 10.44, f64::NAN)), 10.45), first);
    }

    #[test]
    fn own_notes_around_a_row_without_usable_partners_are_not_grouped() {
        let own = [
            note(10.0, 10.4, 6000.0),
            note(10.42, 10.46, 6000.0),
            note(10.48, 11.0, 6000.0),
        ];
        let reference = [Some(note(10.0, 11.0, 6000.0)), None];
        assert_eq!(
            matched_marked(&own, &reference, &[(1, manual(&[1]))]),
            groups(&[(&[0], &[0], AUTO)])
        );
    }

    /// 決まった種の擬似乱数 (SplitMix64)。
    struct Random(u64);

    impl Random {
        /// `0..count` の値。
        fn below(&mut self, count: u64) -> u32 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) % count) as u32
        }

        /// 0〜6 個の音符。 始まりは 50 ms 刻み、高さは 50 セント刻み。 ときどき時刻の順が戻る。
        /// 同点が起きるように、隣の始まりの間は −50〜100 ms と詰める。
        fn notes(&mut self) -> Vec<NoteToMatch> {
            let mut step = 200;
            (0..self.below(7))
                .map(|_| {
                    step = step + self.below(4) - 1;
                    let start = f64::from(step) * 0.05;
                    let length = f64::from(1 + self.below(6)) * 0.05;
                    let cents = 6000.0 + f64::from(self.below(5)) * 50.0;
                    note(start, start + length, cents)
                })
                .collect()
        }
    }

    /// 順番を変えない組み合わせを、空のものも含めてすべて並べる。
    fn all_chains<'a>(
        candidates: &'a [Candidate],
        chain: &mut Vec<&'a Candidate>,
        found: &mut Vec<Vec<&'a Candidate>>,
    ) {
        found.push(chain.clone());
        for next in candidates {
            let follows = chain.last().is_none_or(|last| {
                next.own.start >= last.own.start + last.own.len
                    && next.reference.start >= last.reference.start + last.reference.len
            });
            if follows {
                chain.push(next);
                all_chains(candidates, chain, found);
                chain.pop();
            }
        }
    }

    /// 得の合計 (大)、組の数 (多)、始まりの差の合計 (小)。 Greater が良い。
    fn totals(chain: &[&Candidate]) -> (i64, usize, std::cmp::Reverse<i64>) {
        (
            chain.iter().map(|c| c.gain).sum(),
            chain.len(),
            std::cmp::Reverse(chain.iter().map(|c| c.start_difference_ns).sum()),
        )
    }

    /// 最初に違う番号が小さいほうが良い。 片方が尽きたら、続くほうが良い。
    fn earlier(a: &[usize], b: &[usize]) -> Ordering {
        for (x, y) in a.iter().zip(b) {
            if x != y {
                return y.cmp(x);
            }
        }
        a.len().cmp(&b.len())
    }

    fn own_indices(chain: &[&Candidate]) -> Vec<usize> {
        chain
            .iter()
            .flat_map(|c| c.own.start..c.own.start + c.own.len)
            .collect()
    }

    fn reference_indices(chain: &[&Candidate]) -> Vec<usize> {
        chain
            .iter()
            .flat_map(|c| c.reference.start..c.reference.start + c.reference.len)
            .collect()
    }

    /// 2 つの組み合わせを、同点の決まりの順に比べる。 Greater が良い。
    fn compare_chains(a: &[&Candidate], b: &[&Candidate]) -> Ordering {
        totals(a)
            .cmp(&totals(b))
            .then_with(|| earlier(&own_indices(a), &own_indices(b)))
            .then_with(|| earlier(&reference_indices(a), &reference_indices(b)))
            .then_with(|| {
                let lengths = |chain: &[&Candidate]| -> Vec<(usize, usize)> {
                    chain.iter().map(|c| (c.own.len, c.reference.len)).collect()
                };
                lengths(b).cmp(&lengths(a))
            })
    }

    #[test]
    fn the_chain_is_the_best_of_all_combinations() {
        let mut random = Random(501);
        let mut matched_inputs = 0;
        let mut tied_inputs = 0;
        let mut regrouped_inputs = 0;
        for round in 0..2000 {
            let own = random.notes();
            let reference = random.notes();
            let transpose = (round % 4 != 0).then_some(0);
            let all = candidates(&all_usable(&own), &all_usable(&reference), transpose);
            let mut chains = Vec::new();
            all_chains(&all, &mut Vec::new(), &mut chains);
            let best = chains
                .iter()
                .max_by(|a, b| compare_chains(a, b))
                .cloned()
                .unwrap_or_default();
            matched_inputs += usize::from(!best.is_empty());
            tied_inputs += usize::from(
                chains
                    .iter()
                    .filter(|chain| totals(chain) == totals(&best))
                    .count()
                    > 1,
            );

            regrouped_inputs += usize::from(
                chains
                    .iter()
                    .filter(|chain| {
                        totals(chain) == totals(&best)
                            && own_indices(chain) == own_indices(&best)
                            && reference_indices(chain) == reference_indices(&best)
                    })
                    .count()
                    > 1,
            );

            let expected: Pairs = best
                .iter()
                .map(|c| {
                    (
                        (c.own.start..c.own.start + c.own.len).collect(),
                        (c.reference.start..c.reference.start + c.reference.len).collect(),
                    )
                })
                .collect();
            let result = matched(&own, &reference, transpose);
            assert_eq!(result, expected, "round {round}: {own:?} {reference:?}");
            assert_eq!(result, matched(&own, &reference, transpose));
        }
        // 比べる相手が空ばかりだったり、同点が起きなかったりしないことを確かめる。
        assert!(matched_inputs > 1000, "matched: {matched_inputs}");
        assert!(tied_inputs > 50, "tied: {tied_inputs}");
        // 分け方だけが違う最良がある入力で、同点の最後の決まりを確かめる。
        assert!(regrouped_inputs >= 1, "regrouped: {regrouped_inputs}");
    }
}
