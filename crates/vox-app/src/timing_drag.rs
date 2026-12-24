//! 音符の本体と右端の左右のドラッグ (開始位置と長さの変更。 feature doc
//! `docs/superpowers/specs/2026-12-22-f121-timing-drag.md`) の、右端の当たり判定と、ドラッグの間に持つ値。
//! 出来事の処理は `note_select_tool.rs` が行う。 動かせる量と書く値は `TimingPlan` だけから得て、ここでは計算しない。

use eframe::egui::{Pos2, Rect};
use vox_core::{NoteId, TimingPlan};

/// 右端を押したことにする範囲の幅の上限 (本体の右端の線から内側へ px)。
pub const RIGHT_EDGE_WIDTH_PX: f32 = 6.0;

/// `pos` が音符の右端にあれば、その音符。 `notes` は音符の本体の四角で、描く順 (後ろの要素が前面)。 縦は本体と同じ範囲。
///
/// `pos` を (端を含めて) 含む最後の四角で決める。 右端の範囲は、右端の線から内側へ `RIGHT_EDGE_WIDTH_PX` (本体の幅の
/// 3 分の 1 の方が小さければその幅)。 ただし、その四角の左端の線の上で、そこが `pos` を含む別の四角の右端でもあるときは、
/// その別の音符 (つながった境目は、前の音符の右端)。
pub fn right_edge_at(notes: &[(NoteId, Rect)], pos: Pos2) -> Option<NoteId> {
    let containing = || notes.iter().rev().filter(|(_, rect)| rect.contains(pos));
    let (front_id, front) = containing().next()?;
    if pos.x == front.left()
        && let Some((previous, _)) = containing().find(|(_, rect)| rect.right() == front.left())
    {
        return Some(*previous);
    }
    let width = RIGHT_EDGE_WIDTH_PX.min(front.width() / 3.0);
    (pos.x >= front.right() - width).then_some(*front_id)
}

/// 左右のドラッグの間に持つ値。
pub struct TimingDrag {
    /// 押した時点の版から 1 回作り、ドラッグが終わるまで使う計画。
    pub plan: TimingPlan,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(id: u64, left: f32, right: f32, top: f32) -> (NoteId, Rect) {
        (
            NoteId(id),
            Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, top + 16.0)),
        )
    }

    #[test]
    fn d4_the_right_edge_is_6_px_inside_the_right_line() {
        // 幅 30 px。 6 px (幅の 3 分の 1 の 10 px より小さい) が右端
        let notes = [rect(1, 100.0, 130.0, 10.0)];
        for (x, expected) in [(130.0, Some(1)), (124.0, Some(1)), (123.5, None)] {
            assert_eq!(
                right_edge_at(&notes, Pos2::new(x, 18.0)),
                expected.map(NoteId),
                "x {x}"
            );
        }
        assert_eq!(right_edge_at(&notes, Pos2::new(130.5, 18.0)), None, "外");
    }

    #[test]
    fn d4_the_right_edge_of_a_narrow_note_is_a_third_of_its_width() {
        // 幅 12 px の 3 分の 1 は 4 px
        let notes = [rect(1, 200.0, 212.0, 10.0)];
        for (x, expected) in [(212.0, Some(1)), (208.0, Some(1)), (207.5, None)] {
            assert_eq!(
                right_edge_at(&notes, Pos2::new(x, 18.0)),
                expected.map(NoteId),
                "x {x}"
            );
        }
    }

    #[test]
    fn d4_the_right_edge_covers_the_same_height_as_the_body() {
        let notes = [rect(1, 100.0, 130.0, 10.0)];
        for (y, expected) in [(10.0, Some(1)), (26.0, Some(1)), (9.5, None), (26.5, None)] {
            assert_eq!(
                right_edge_at(&notes, Pos2::new(128.0, y)),
                expected.map(NoteId),
                "y {y}"
            );
        }
    }

    #[test]
    fn d4_the_boundary_line_of_attached_notes_is_the_right_edge_of_the_previous_one() {
        let notes = [rect(1, 100.0, 130.0, 10.0), rect(2, 130.0, 160.0, 10.0)];
        assert_eq!(
            right_edge_at(&notes, Pos2::new(130.0, 18.0)),
            Some(NoteId(1))
        );
        assert_eq!(right_edge_at(&notes, Pos2::new(130.5, 18.0)), None);
        assert_eq!(
            right_edge_at(&notes, Pos2::new(160.0, 18.0)),
            Some(NoteId(2))
        );
    }

    #[test]
    fn d4_a_boundary_between_different_pitches_is_decided_by_the_rect_under_the_pointer() {
        // 前の音符は y 10〜26、後ろの音符は y 40〜56。 境の x = 130
        let notes = [rect(1, 100.0, 130.0, 10.0), rect(2, 130.0, 160.0, 40.0)];
        // 後ろの音符だけが含む位置は、後ろの音符の左端 (右端でない)
        assert_eq!(right_edge_at(&notes, Pos2::new(130.0, 48.0)), None);
        // 前の音符だけが含む位置は、前の音符の右端
        assert_eq!(
            right_edge_at(&notes, Pos2::new(130.0, 18.0)),
            Some(NoteId(1))
        );
    }

    #[test]
    fn d4_overlapping_notes_are_decided_by_the_one_drawn_last() {
        let notes = [rect(1, 100.0, 130.0, 10.0), rect(2, 125.0, 155.0, 10.0)];
        // 前の音符の右端の範囲でも、後ろに描いた音符の本体なら右端でない
        assert_eq!(right_edge_at(&notes, Pos2::new(128.0, 18.0)), None);
        assert_eq!(
            right_edge_at(&notes, Pos2::new(152.0, 18.0)),
            Some(NoteId(2))
        );
    }
}
