//! 音符の本体と右端の左右のドラッグ (開始位置と長さの変更。 feature doc
//! `docs/superpowers/specs/2026-12-22-f121-timing-drag.md`) の、右端の当たり判定と、ドラッグの間に持つ値。
//! ポインターの近くの文 (量、止まった理由、警告) もここで組み立てる。
//! 出来事の処理は `note_select_tool.rs` が行う。 動かせる量と書く値は `TimingPlan` だけから得て、ここでは計算しない。

use std::sync::Arc;

use eframe::egui::{Pos2, Rect};
use vox_core::{Grid, NoteId, Seconds, TimeMap, TimingEdit, TimingPlan, TimingStop, TrackId};

use crate::beat_snap::SnapEdge;
use crate::correction_result::STRETCH_WARNING_TEXT;
use crate::messages::timing_stop_message;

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
    /// 動かしているトラック。
    pub track: TrackId,
    /// 本体 (開始位置) か右端 (長さ) か。
    pub edit: TimingEdit,
    /// 選んでいる音符。
    pub selected: Vec<NoteId>,
    /// 押した時点の版から 1 回作り、ドラッグが終わるまで使う計画。
    pub plan: TimingPlan,
    /// 押した時点の版の時間マップ。
    pub base_map: Arc<TimeMap>,
    /// 押した時点の小節と拍の格子。 テンポがなければ `None` (吸い付かない)。
    pub grid: Option<Grid>,
    /// つかんだ端 (本体は開始、右端は終わり) の、押した時点の聞こえる位置。
    pub edge: SnapEdge,
    /// 最後の出来事のポインターの位置。
    pub pointer: Pos2,
    /// 範囲に収めた後の量 (音源のレートのフレーム数)。 線に吸い付いたときは、その線に合わせる量。
    pub delta: i64,
    /// 動かそうとした量 (吸い付く前) が範囲の外のとき、止まった原因。
    pub stop: Option<TimingStop>,
    /// 最後に当てた「吸い付くか」(「拍に合わせる」の設定と、Alt で逆にしたもの)。
    pub snapping: bool,
    /// 吸い付いている線の出力時刻。 吸い付いていなければ `None`。
    pub snap_line: Option<Seconds>,
}

/// 量の文。 整数のミリ秒に四捨五入して `+35 ms`・`-35 ms`・`0 ms` の形にする。
pub fn amount_text(delta: i64, sample_rate: u32) -> String {
    let ms = (delta as f64 * 1000.0 / f64::from(sample_rate)).round() as i64;
    let sign = if ms > 0 { "+" } else { "" };
    format!("{sign}{ms} ms")
}

/// 伸び縮みの警告を出すか。 今の時間マップ `now` で伸縮比が判定の範囲を外れた音符が、選んだ音符か、押した時点から
/// 位置か長さが変わった音符の中にあれば真。 動かしていない離れた音符が前から外れていても偽。
pub fn has_stretch_warning(drag: &TimingDrag, now: &TimeMap) -> bool {
    now.notes()
        .iter()
        .filter(|note| note.stretch.is_some_and(|stretch| stretch.out_of_range))
        .any(|note| {
            drag.selected.contains(&note.id)
                || drag
                    .base_map
                    .note(note.id)
                    .is_none_or(|before| before.span != note.span)
        })
}

/// ポインターの近くの文。 量、止まった理由、警告の順に、あるものだけを改行でつなぐ。
pub fn drag_text(drag: &TimingDrag, now: &TimeMap, sample_rate: u32) -> String {
    let mut text = amount_text(drag.delta, sample_rate);
    let reason = drag.stop.map(timing_stop_message);
    let warning = has_stretch_warning(drag, now).then_some(STRETCH_WARNING_TEXT);
    for line in [reason, warning].into_iter().flatten() {
        text.push('\n');
        text.push_str(line);
    }
    text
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
    fn d11_the_amount_is_signed_whole_milliseconds_rounded_to_nearest() {
        // 48000 Hz の 1 ms は 48 フレーム。 23 フレームは 0.48 ms、24 フレームは 0.5 ms
        for (delta, expected) in [
            (1680, "+35 ms"),
            (-1680, "-35 ms"),
            (0, "0 ms"),
            (23, "0 ms"),
            (24, "+1 ms"),
            (-23, "0 ms"),
            (-24, "-1 ms"),
        ] {
            assert_eq!(amount_text(delta, 48_000), expected, "{delta}");
        }
        // 44100 Hz の 22 フレームは 0.499 ms、23 フレームは 0.522 ms
        assert_eq!(amount_text(22, 44_100), "0 ms");
        assert_eq!(amount_text(23, 44_100), "+1 ms");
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
