//! トラック一覧の音量の吹き出し。 音量スライダーを押している間と、枠のあるスライダーで ← / → を押してから
//! `KEY_SHOW_SEC` 秒の間、今の音量をつまみの下 (ウィンドウの下に入らなければ部品の上) に、ツールチップの見た目で
//! 最前面に描く。 押す操作は受けない。

use eframe::egui::{self, FontId, Frame, Id, LayerId, Order, Pos2, Rect, Vec2, pos2};

use crate::inspector::ratio_of_volume;
use crate::number_input::format_volume;
use crate::slider::{SliderLayout, knob_x};
use crate::theme;

/// ← / → を押してから、吹き出しを出している時間 (秒)。
pub(crate) const KEY_SHOW_SEC: f64 = 1.0;
/// 吹き出しと、スライダーの部品の間 (px)。
const GAP: f32 = 2.0;

/// 音量 `db` の吹き出しを、`slider` のつまみの位置に描く。 `part` はスライダーの部品の全体。
pub(crate) fn paint(ctx: &egui::Context, slider: &SliderLayout, part: Rect, db: f64) {
    let style = ctx.global_style();
    let frame = Frame::popup(&style);
    let painter = ctx.layer_painter(LayerId::new(
        Order::Tooltip,
        Id::unique("track_volume_text"),
    ));
    let color = style.visuals.text_color();
    let galley = painter.layout_no_wrap(
        format!("{} dB", format_volume(db)),
        FontId::proportional(theme::SMALL_TEXT_SIZE),
        color,
    );
    let margin = frame.total_margin();
    let size = galley.size() + margin.sum();
    let knob = knob_x(slider.x0, slider.x1, ratio_of_volume(db));
    let origin = origin(knob, part, size, ctx.content_rect());
    let content = Rect::from_min_size(origin + margin.left_top(), galley.size());
    painter.add(frame.paint(content));
    painter.galley(content.min, galley, color);
}

/// 大きさ `size` の吹き出しの左上。 横は中央を `knob_x` にしてウィンドウ (`screen`) の中に寄せる。 縦は部品 `part` の
/// 下に出し、ウィンドウの下に入らなければ上に出す。
fn origin(knob_x: f32, part: Rect, size: Vec2, screen: Rect) -> Pos2 {
    let below = part.bottom() + GAP;
    let top = if below + size.y <= screen.bottom() {
        below
    } else {
        part.top() - GAP - size.y
    };
    let left = (knob_x - size.x / 2.0)
        .min(screen.right() - size.x)
        .max(screen.left());
    pos2(left, top)
}

#[cfg(test)]
mod tests {
    use eframe::egui::vec2;

    use super::*;

    /// 800×600 のウィンドウ。
    fn screen() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0))
    }

    /// 上端が `top` の、高さ 24 px のスライダーの部品。
    fn part(top: f32) -> Rect {
        Rect::from_min_size(pos2(12.0, top), vec2(178.0, 24.0))
    }

    #[test]
    fn t8_the_balloon_is_2px_below_the_part_and_centered_on_the_knob() {
        let origin = origin(100.0, part(200.0), vec2(60.0, 30.0), screen());
        assert_eq!(origin, pos2(70.0, 226.0));
    }

    #[test]
    fn t8_the_balloon_goes_above_the_part_when_it_does_not_fit_below() {
        // 部品の下端が 568 なら下端は 600 でちょうど入り、569 なら 1 px 足りない
        let size = vec2(60.0, 30.0);
        assert_eq!(
            origin(100.0, part(544.0), size, screen()),
            pos2(70.0, 570.0)
        );
        // 上に出すときは、下端を部品の上端から 2 px 上にする
        assert_eq!(
            origin(100.0, part(545.0), size, screen()),
            pos2(70.0, 513.0)
        );
    }

    #[test]
    fn t8_the_balloon_stays_within_the_left_and_right_edges_of_the_window() {
        let size = vec2(60.0, 30.0);
        for (knob_x, left) in [
            (31.0, 1.0),
            (30.0, 0.0),
            (29.0, 0.0),
            (769.0, 739.0),
            (770.0, 740.0),
            (771.0, 740.0),
        ] {
            assert_eq!(
                origin(knob_x, part(200.0), size, screen()),
                pos2(left, 226.0),
                "つまみ {knob_x}"
            );
        }
    }
}
