//! 手で決めた、自分の音符とお手本の音符の対応の表。

use std::sync::Arc;

use crate::{NoteId, TrackId};

/// 手で決めた対応の 1 行。 `partners` が空なら「対応させない」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteMatch {
    pub note: NoteId,
    pub reference: TrackId,
    pub partners: Vec<NoteId>,
}

/// 手で決めた対応の表。 行は (音符, お手本) の順で、同じ組は高々 1 つ。 相手は音符の識別子が増える順。
///
/// トラックはドラッグの更新のたびに複製するので、行の列は `Arc` で共有する。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NoteMatches {
    rows: Arc<Vec<NoteMatch>>,
}

impl NoteMatches {
    /// 並べ替えて持つ。 同じ (音符, お手本) が 2 回あるか、相手が増える順でなければ `None`。
    pub fn new(mut rows: Vec<NoteMatch>) -> Option<NoteMatches> {
        rows.sort_by_key(row_key);
        let repeated = rows
            .windows(2)
            .any(|pair| row_key(&pair[0]) == row_key(&pair[1]));
        let ordered = rows
            .iter()
            .all(|row| row.partners.is_sorted_by(|left, right| left < right));
        (!repeated && ordered).then(|| NoteMatches {
            rows: Arc::new(rows),
        })
    }

    pub fn rows(&self) -> &[NoteMatch] {
        &self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// 相手の列。 行がなければ `None`、「対応させない」なら空。
    pub fn partners(&self, note: NoteId, reference: TrackId) -> Option<&[NoteId]> {
        let index = self.position(note, reference).ok()?;
        Some(&self.rows[index].partners)
    }

    /// 行を置いた表。 相手は並べ替えて重なりを除く。 今の行は置き換える。
    ///
    /// 行の列は、ほかの表と共有しているときだけ複製する。 続けて呼んでも、複製は初めの 1 回までになる。
    pub fn with(
        mut self,
        note: NoteId,
        reference: TrackId,
        mut partners: Vec<NoteId>,
    ) -> NoteMatches {
        partners.sort_unstable();
        partners.dedup();
        let row = NoteMatch {
            note,
            reference,
            partners,
        };
        let position = self.position(note, reference);
        let rows = Arc::make_mut(&mut self.rows);
        match position {
            Ok(index) => rows[index] = row,
            Err(index) => rows.insert(index, row),
        }
        self
    }

    /// 行を除いた表。 行がなければ同じ表。 行の列の複製は `with` と同じ。
    pub fn without(mut self, note: NoteId, reference: TrackId) -> NoteMatches {
        if let Ok(index) = self.position(note, reference) {
            Arc::make_mut(&mut self.rows).remove(index);
        }
        self
    }

    /// `keep` が真の行だけの表。 除く行がなければ同じ表。
    pub(crate) fn filtered(&self, keep: impl Fn(&NoteMatch) -> bool) -> NoteMatches {
        if self.rows.iter().all(&keep) {
            return self.clone();
        }
        NoteMatches {
            rows: Arc::new(self.rows.iter().filter(|row| keep(row)).cloned().collect()),
        }
    }

    /// (音符, お手本) の行の位置。 なければ、入れる位置。
    fn position(&self, note: NoteId, reference: TrackId) -> Result<usize, usize> {
        self.rows.binary_search_by_key(&(note, reference), row_key)
    }
}

/// 行の並びと、重なりを見る鍵。
fn row_key(row: &NoteMatch) -> (NoteId, TrackId) {
    (row.note, row.reference)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::fixtures;

    fn row(note: u64, reference: u64, partners: &[u64]) -> NoteMatch {
        NoteMatch {
            note: NoteId(note),
            reference: TrackId(reference),
            partners: partners.iter().copied().map(NoteId).collect(),
        }
    }

    #[test]
    fn rows_are_kept_in_note_and_reference_order() {
        let table = fixtures::expect_some(
            NoteMatches::new(vec![row(3, 2, &[7]), row(1, 4, &[]), row(1, 2, &[5])]),
            "表を作れる",
        );
        assert_eq!(
            table.rows(),
            [row(1, 2, &[5]), row(1, 4, &[]), row(3, 2, &[7])]
        );
        assert!(!table.is_empty());
        assert!(NoteMatches::default().is_empty());
        assert!(NoteMatches::default().rows().is_empty());
    }

    #[test]
    fn a_repeated_pair_or_partners_out_of_order_are_refused() {
        // 同じ組が 2 回 (間に別の組を挟んで並べ替えの後に隣り合うもの)
        assert_eq!(
            NoteMatches::new(vec![row(1, 2, &[5]), row(3, 2, &[]), row(1, 2, &[6])]),
            None
        );
        // 音符かお手本の片方が違えば、別の組
        for rows in [
            vec![row(1, 2, &[5]), row(1, 3, &[5])],
            vec![row(1, 2, &[5]), row(2, 2, &[5])],
        ] {
            assert!(NoteMatches::new(rows.clone()).is_some(), "{rows:?}");
        }
        for partners in [&[][..], &[5], &[2, 9]] {
            assert!(
                NoteMatches::new(vec![row(1, 2, partners)]).is_some(),
                "{partners:?}"
            );
        }
        for partners in [&[5, 5][..], &[9, 2]] {
            assert_eq!(
                NoteMatches::new(vec![row(1, 2, partners)]),
                None,
                "{partners:?}"
            );
        }
    }

    #[test]
    fn partners_are_sorted_and_deduplicated_when_set() {
        let empty = NoteMatches::default();
        let ids = |values: &[u64]| values.iter().copied().map(NoteId).collect::<Vec<_>>();

        let set = empty.clone().with(NoteId(1), TrackId(2), ids(&[9, 2, 9]));
        assert_eq!(
            set.partners(NoteId(1), TrackId(2)),
            Some(&[NoteId(2), NoteId(9)][..])
        );
        assert_eq!(set, empty.clone().with(NoteId(1), TrackId(2), ids(&[2, 9])));
        assert!(empty.rows().is_empty(), "元の表は変わらない");
        // 別の組の行はない
        assert_eq!(set.partners(NoteId(1), TrackId(3)), None);
        assert_eq!(set.partners(NoteId(2), TrackId(2)), None);

        // 後から入れた行も、順に並ぶ
        let two = set.clone().with(NoteId(1), TrackId(1), ids(&[4]));
        assert_eq!(two.rows(), [row(1, 1, &[4]), row(1, 2, &[2, 9])]);

        let unmatched = two.with(NoteId(1), TrackId(2), Vec::new());
        assert_eq!(unmatched.partners(NoteId(1), TrackId(2)), Some(&[][..]));
        assert_eq!(unmatched.rows(), [row(1, 1, &[4]), row(1, 2, &[])]);

        let removed = unmatched.clone().without(NoteId(1), TrackId(2));
        assert_eq!(removed.partners(NoteId(1), TrackId(2)), None);
        assert_eq!(removed.rows(), [row(1, 1, &[4])]);
        // ない行を除いても変わらない
        let kept = removed.clone();
        assert_eq!(removed.without(NoteId(9), TrackId(2)), kept);
    }

    #[test]
    fn a_table_that_is_not_shared_is_changed_without_copying_its_rows() {
        let partners = |id: u64| vec![NoteId(id)];
        let table = NoteMatches::default().with(NoteId(1), TrackId(2), partners(5));
        let table = table.with(NoteId(3), TrackId(2), partners(7));
        let buffer = table.rows().as_ptr();

        let replaced = table.with(NoteId(1), TrackId(2), partners(6));
        assert_eq!(replaced.rows(), [row(1, 2, &[6]), row(3, 2, &[7])]);
        assert_eq!(replaced.rows().as_ptr(), buffer, "置き換え");

        let removed = replaced.without(NoteId(3), TrackId(2));
        assert_eq!(removed.rows(), [row(1, 2, &[6])]);
        assert_eq!(removed.rows().as_ptr(), buffer, "除く");
    }

    #[test]
    fn a_shared_table_is_copied_only_when_a_row_changes() {
        let table = NoteMatches::default().with(NoteId(1), TrackId(2), vec![NoteId(5)]);

        let added = table.clone().with(NoteId(3), TrackId(2), vec![NoteId(7)]);
        assert_eq!(added.rows(), [row(1, 2, &[5]), row(3, 2, &[7])]);
        let removed = table.clone().without(NoteId(1), TrackId(2));
        assert!(removed.is_empty());
        assert_eq!(table.rows(), [row(1, 2, &[5])], "元の表は変わらない");

        // 行がなければ複製しない
        let same = table.clone().without(NoteId(9), TrackId(2));
        assert_eq!(same.rows().as_ptr(), table.rows().as_ptr());
    }
}
