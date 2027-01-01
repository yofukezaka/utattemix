//! テストで共通に使う、描いた図形を集める補助。

use eframe::egui::epaint::TextShape;
use eframe::egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, pos2, vec2};
use egui_kittest::Harness;

/// 直近の描画の図形を、入れ子 (`Shape::Vec`) をほどいて描いた順に並べる。
pub(crate) fn painted_shapes<State>(harness: &Harness<'_, State>) -> Vec<Shape> {
    fn flatten(shape: &Shape, out: &mut Vec<Shape>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|inner| flatten(inner, out)),
            other => out.push(other.clone()),
        }
    }
    let mut out = Vec::new();
    for clipped in &harness.output().shapes {
        flatten(&clipped.shape, &mut out);
    }
    out
}

/// 押したまま部品の状態を変えるテストで使う。 egui は 0.8 秒を超える押下をクリックの候補から外し、押下の色も消える。
/// テストは 1 描画を 0.25 秒で進めるので、上限を外す。
pub(crate) fn keep_long_presses(ctx: &eframe::egui::Context) {
    ctx.options_mut(|options| options.input_options.max_click_duration = f64::INFINITY);
}

/// 描いた文字の (大きさ, 色)。 色は、書式の色が `PLACEHOLDER` なら `fallback_color` で、`override_text_color` が
/// あればそれにする。
pub(crate) fn text_style(shape: &TextShape) -> (f32, Color32) {
    let format = &shape.galley.job.sections[0].format;
    let color = if format.color == Color32::PLACEHOLDER {
        shape.fallback_color
    } else {
        format.color
    };
    (
        format.font_id.size,
        shape.override_text_color.unwrap_or(color),
    )
}

/// 直近の描画の、文が `text` のものの `text_style`。 描いた順に並べる。
pub(crate) fn text_styles<State>(harness: &Harness<'_, State>, text: &str) -> Vec<(f32, Color32)> {
    painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(shape) if shape.galley.text() == text => Some(text_style(&shape)),
            _ => None,
        })
        .collect()
}

/// 直近の描画の、12 px の文 (吹き出しとメニューのショートカットの文字の大きさ)。 描いた順に並べる。
pub(crate) fn small_texts<State>(harness: &Harness<'_, State>) -> Vec<String> {
    painted_shapes(harness)
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.job.sections[0].format.font_id.size == 12.0 => {
                Some(text.galley.text().to_string())
            }
            _ => None,
        })
        .collect()
}

/// 同じ四角とみなすか (四隅の差が 0.1 px 未満)。
pub(crate) fn near(a: Rect, b: Rect) -> bool {
    (a.min - b.min).length() < 0.1 && (a.max - b.max).length() < 0.1
}

/// `rect` に描いた四角 (部品の背景など) の (塗り, 角)。
pub(crate) fn corners_at(shapes: &[Shape], rect: Rect) -> Vec<(Color32, CornerRadius)> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if near(shape.rect, rect) => Some((shape.fill, shape.corner_radius)),
            _ => None,
        })
        .collect()
}

/// スライダーの描画の色。 期待値は design doc の literal。
#[derive(Debug, Clone, Copy)]
pub(crate) struct SliderColors {
    /// 溝の残りと、パンの中央の印。
    rail: Color32,
    fill: Color32,
    knob: Color32,
    ring: Color32,
    shadow: Color32,
}

pub(crate) const SLIDER_ENABLED: SliderColors = SliderColors {
    rail: Color32::from_rgb(0x3A, 0x40, 0x50),
    fill: Color32::from_rgb(0xFF, 0x9F, 0x45),
    knob: Color32::WHITE,
    ring: Color32::from_black_alpha(26),
    shadow: Color32::from_black_alpha(90),
};

/// 無効のときの色 (`SLIDER_ENABLED` を不透明度 0.5 にした色)。
pub(crate) const SLIDER_DISABLED: SliderColors = SliderColors {
    rail: Color32::from_rgba_premultiplied(29, 32, 40, 128),
    fill: Color32::from_rgba_premultiplied(128, 80, 35, 128),
    knob: Color32::from_rgba_premultiplied(128, 128, 128, 128),
    ring: Color32::from_black_alpha(13),
    shadow: Color32::from_black_alpha(45),
};

/// 描いた四角のうち、照合する項目。
#[derive(Debug)]
struct Painted {
    rect: Rect,
    fill: Color32,
    corner: u8,
    blur: f32,
    stroke: Stroke,
}

/// `rect` のスライダーが、`ratio` の位置に、溝とつまみで描かれていること。 `rect` の中に見える四角と円と線が、
/// 溝 (高さ 4)、左端からつまみの中心までの塗り、影、つまみ (直径 16) だけであること。 `center_mark` はパンの中央の印、
/// `focus_frame` は内側の 1 px の白い枠があること。 つまみの中心を返す。
#[track_caller]
pub(crate) fn assert_slider_look(
    shapes: &[Shape],
    rect: Rect,
    ratio: f32,
    colors: SliderColors,
    center_mark: bool,
    focus_frame: bool,
    what: &str,
) -> Pos2 {
    let y = rect.center().y;
    let knob = pos2(rect.left() + 8.0 + (rect.width() - 16.0) * ratio, y);
    let area = rect.expand(1.0);

    let painted: Vec<Painted> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape)
                if area.contains_rect(shape.rect)
                    && (shape.fill.a() > 0 || shape.stroke.color.a() > 0) =>
            {
                Some(Painted {
                    rect: shape.rect,
                    fill: shape.fill,
                    corner: shape.corner_radius.nw,
                    blur: shape.blur_width,
                    stroke: if shape.stroke.color.a() > 0 {
                        shape.stroke
                    } else {
                        Stroke::NONE
                    },
                })
            }
            _ => None,
        })
        .collect();
    let rail = |right: f32, fill: Color32| Painted {
        rect: Rect::from_min_max(pos2(rect.left(), y - 2.0), pos2(right, y + 2.0)),
        fill,
        corner: 2,
        blur: 0.0,
        stroke: Stroke::NONE,
    };
    let mut expected = vec![
        rail(rect.right(), colors.rail),
        rail(knob.x, colors.fill),
        Painted {
            rect: Rect::from_center_size(knob + vec2(0.0, 2.0), vec2(16.0, 16.0)),
            fill: colors.shadow,
            corner: 8,
            blur: 5.0,
            stroke: Stroke::NONE,
        },
    ];
    if focus_frame {
        expected.push(Painted {
            rect,
            fill: Color32::TRANSPARENT,
            corner: 12,
            blur: 0.0,
            stroke: Stroke::new(1.0, Color32::WHITE),
        });
    }
    assert_eq!(painted.len(), expected.len(), "{what}: 四角 {painted:?}");
    for (actual, expected) in painted.iter().zip(&expected) {
        assert!(
            near(actual.rect, expected.rect)
                && actual.fill == expected.fill
                && actual.corner == expected.corner
                && actual.blur == expected.blur
                && actual.stroke == expected.stroke,
            "{what}: {actual:?} は {expected:?} のはず"
        );
    }

    let circles: Vec<(Pos2, f32, Color32, Stroke)> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Circle(circle)
                if rect.contains(circle.center)
                    && (circle.fill.a() > 0 || circle.stroke.color.a() > 0) =>
            {
                Some((circle.center, circle.radius, circle.fill, circle.stroke))
            }
            _ => None,
        })
        .collect();
    assert_eq!(circles.len(), 1, "{what}: 円 {circles:?}");
    let (center, radius, fill, stroke) = circles[0];
    assert!(
        (center - knob).length() < 0.1,
        "{what}: {center:?} {knob:?}"
    );
    assert_eq!(
        (radius, fill, stroke),
        (8.0, colors.knob, Stroke::new(1.0, colors.ring)),
        "{what}: つまみ"
    );

    let lines: Vec<([Pos2; 2], Stroke)> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::LineSegment { points, stroke }
                if area.contains(points[0]) && area.contains(points[1]) && stroke.color.a() > 0 =>
            {
                Some((*points, *stroke))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        lines.len(),
        usize::from(center_mark),
        "{what}: 線 {lines:?}"
    );
    if let Some((points, stroke)) = lines.first() {
        let x = rect.center().x;
        assert!(
            (points[0] - pos2(x, y - 6.0)).length() < 0.1
                && (points[1] - pos2(x, y + 6.0)).length() < 0.1,
            "{what}: 中央の印 {points:?}"
        );
        assert_eq!(*stroke, Stroke::new(1.0, colors.rail), "{what}: 中央の印");
    }
    knob
}

/// `knob` を中心にしたつまみと影が、描いた painter の切り抜きの中にあること (影は左右に 13 px、下に 15 px まで)。
#[track_caller]
pub(crate) fn assert_knob_not_clipped(clipped: &[(Rect, Shape)], knob: Pos2, what: &str) {
    let needed = Rect::from_min_max(knob + vec2(-13.0, -8.5), knob + vec2(13.0, 15.0));
    let clips: Vec<Rect> = clipped
        .iter()
        .filter_map(|(clip, shape)| match shape {
            Shape::Circle(circle) if (circle.center - knob).length() < 0.1 => Some(*clip),
            Shape::Rect(shape)
                if shape.blur_width > 0.0
                    && (shape.rect.center() - knob - vec2(0.0, 2.0)).length() < 0.1 =>
            {
                Some(*clip)
            }
            _ => None,
        })
        .collect();
    assert_eq!(clips.len(), 2, "{what}: つまみと影がある");
    for clip in clips {
        assert!(clip.contains_rect(needed), "{what}: {clip:?} {needed:?}");
    }
}
