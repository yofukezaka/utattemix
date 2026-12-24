//! 音符の始まり (発音位置) の縦線の形と当たり判定、線のドラッグの間に持つ値 (feature doc f123 の `### 縦線`)。
//! 出来事の処理は `note_select_tool.rs` が行う。 動かせる範囲と書く値は `OnsetPlan` だけから得て、ここでは計算しない。

use eframe::egui::{Pos2, Rangef, Rect};
use vox_core::{NoteId, OnsetPlan, OnsetStop, TrackId};

/// 線が、本体の上端と下端の外へ出る長さ (px)。
pub const ONSET_LINE_OVERHANG_PX: f32 = 8.0;
/// 線の太さ (px)。
pub const ONSET_LINE_WIDTH_PX: f32 = 2.0;
/// 線をつかめる範囲 (線の左右 px。 端を含む)。
pub const ONSET_GRAB_PX: f32 = 4.0;

/// 本体の四角 `body` (`note_body_rect`。 領域で切らない) の線の x と、縦の範囲。 x は本体の左端。
pub fn onset_line(body: Rect) -> (f32, Rangef) {
    (
        body.left(),
        Rangef::new(
            body.top() - ONSET_LINE_OVERHANG_PX,
            body.bottom() + ONSET_LINE_OVERHANG_PX,
        ),
    )
}

/// `pos` でつかめる縦線の音符。 `notes` は音符の本体の四角で、描く順 (後ろの要素が前面)。
/// つかめるのは、線の左右 `ONSET_GRAB_PX` まで (端を含む) で、縦は線の長さの中。 複数あれば横の距離が最も近い線、
/// 同じなら後ろの要素。
pub fn onset_line_at(notes: &[(NoteId, Rect)], pos: Pos2) -> Option<NoteId> {
    notes
        .iter()
        .rev()
        .filter_map(|(id, body)| {
            let (x, y) = onset_line(*body);
            let distance = (pos.x - x).abs();
            (distance <= ONSET_GRAB_PX && y.contains(pos.y)).then_some((*id, distance))
        })
        // 同じ距離では最初の要素 (逆順なので、後ろに描いたほう) が残る
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// 線のドラッグの間に持つ値。
pub struct OnsetDrag {
    /// 動かしているトラック。
    #[expect(
        dead_code,
        reason = "計画のコマンドがトラックを持つので、今は読む所がない"
    )]
    pub track: TrackId,
    /// 押した時点の版から 1 回作り、ドラッグが終わるまで使う計画。
    pub plan: OnsetPlan,
    /// 最後の出来事のポインターの位置。
    pub pointer: Pos2,
    /// 動かそうとした位置が許す範囲の外のとき、止まった理由。
    pub stop: Option<OnsetStop>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn the_line_is_at_the_left_edge_8_px_beyond_the_body() {
        let body = Rect::from_min_max(pos2(100.0, 33.5), pos2(200.0, 49.5));
        assert_eq!(onset_line(body), (100.0, Rangef::new(25.5, 57.5)));
    }

    /// 左端が x `left`、y 33.5〜49.5 の本体。 線は x `left`、y 25.5〜57.5。
    fn body(id: u64, left: f32) -> (NoteId, Rect) {
        (
            NoteId(id),
            Rect::from_min_max(pos2(left, 33.5), pos2(left + 50.0, 49.5)),
        )
    }

    #[test]
    fn the_grab_range_is_4_px_on_each_side_and_as_high_as_the_line() {
        let notes = [body(1, 100.0)];
        for (x, y, expected) in [
            (100.0, 41.5, Some(1)),
            (96.0, 41.5, Some(1)),
            (104.0, 41.5, Some(1)),
            (95.5, 41.5, None),
            (104.5, 41.5, None),
            (100.0, 25.5, Some(1)),
            (100.0, 57.5, Some(1)),
            (100.0, 25.0, None),
            (100.0, 58.0, None),
        ] {
            assert_eq!(
                onset_line_at(&notes, pos2(x, y)),
                expected.map(NoteId),
                "({x}, {y})"
            );
        }
        assert_eq!(onset_line_at(&[], pos2(100.0, 41.5)), None, "音符なし");
    }

    #[test]
    fn the_nearest_line_wins_and_a_tie_goes_to_the_one_drawn_last() {
        // 線は x 100 と 106
        let notes = [body(1, 100.0), body(2, 106.0)];
        for (x, expected) in [(102.0, 1), (104.0, 2), (103.0, 2)] {
            assert_eq!(
                onset_line_at(&notes, pos2(x, 41.5)),
                Some(NoteId(expected)),
                "x {x}"
            );
        }
        // 描く順が逆なら、中間は音符 1 (後ろの要素)
        let reversed = [notes[1], notes[0]];
        assert_eq!(onset_line_at(&reversed, pos2(103.0, 41.5)), Some(NoteId(1)));
    }
}
