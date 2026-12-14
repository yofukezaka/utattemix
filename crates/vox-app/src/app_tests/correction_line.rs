//! 補正で動いた音符の元の位置の線の画面のテスト。 f063 の検証項目 BL1〜BL3 (feature doc
//! `docs/superpowers/specs/2026-12-12-f063-correction-display.md`)。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音、縦の表示位置 880 px)。 1 px = 480 サンプル。 位置は右の領域の左上から測った px で書く。
//! 中心 6000 セントの音符の本体は y 33.5〜49.5 (中心 y 41.5)、中心 6100 セントは y 14.5〜30.5 (中心 y 22.5)、
//! 中心 5800 セントは y 71.5〜87.5 (中心 y 79.5)。
//!
//! 線は、`center.manual` がなく、`center.auto` が `center.base` と違う音符に描く、淡い灰青 `#C8CCD6` の不透明度 0.5 の
//! 1 px の実線 (`Shape::LineSegment`)。 高さは `center.base` の位置 (画素の中心に合わせる)、横は本体と同じ範囲。
//! 描く順は、音符 (塗り、手で直した印、輪郭)、元の位置の線、ピッチカーブ。

use egui::epaint::{ColorMode, PathShape};
use egui::{Rect, Stroke, StrokeKind};
use vox_core::{Cents, Command, NoteId};

use super::note_selection::{at, ids};
use super::vocal_editor::{
    frames_with_loudness, near, note, note_fill, note_rects, weak_note_fill,
};
use super::*;
use crate::vocal_editor_view::{ORIGINAL_POSITION_COLOR, ORIGINAL_POSITION_WIDTH};

const NOTE_ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const CURVE: Color32 = Color32::from_rgb(0xFF, 0xE2, 0xC2);
const MUTED_GRAY: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
const SELECTED_BLUE: Color32 = Color32::from_rgb(0x5B, 0xB8, 0xFF);
/// 中心 6000 セントの位置 (右の領域の上端から。 縦の表示位置 880 px・19 px/半音)。
const BASE_Y: f32 = 41.5;

/// 識別子 `id`、出力の `start` から `len` フレームの、`base` 6000 セント・`auto` が `auto` セントの音符 (信頼度 1.0)。
fn moved(id: u64, start: i64, len: u64, auto: f64) -> vox_core::Note {
    let mut moved = note(id, start, len, 6000.0, 1.0);
    moved.center.auto = Some(Cents(auto));
    moved
}

/// `notes` と、声の大きさがすべて −30 dBFS の解析のフレームを入れた共通の場面。
fn scene(label: &str, notes: Vec<vox_core::Note>) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(notes, Some(frames_with_loudness(|_| -30.0)));
    fixture
}

/// 手で直した印の色 (白の不透明度 0.6。 255 × 0.6 = 153)。
fn mark_color() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 153)
}

impl Fixture {
    /// 元の位置の線の色・太さの水平線が、右の領域の上端から `y`、左端から `left`〜`right` px にあるか。
    fn has_original_line(&self, y: f32, left: f32, right: f32) -> bool {
        let area = self.vocal_area();
        self.has_horizontal_line(
            ORIGINAL_POSITION_COLOR,
            ORIGINAL_POSITION_WIDTH,
            area.top() + y,
            area.left() + left,
            area.left() + right,
        )
    }

    /// 元の位置の線の色の線分 (画面の座標)。 失敗のメッセージに使う。
    fn original_lines(&self) -> Vec<([Pos2; 2], f32)> {
        self.segments()
            .into_iter()
            .filter(|(_, stroke)| stroke.color == ORIGINAL_POSITION_COLOR)
            .map(|(points, stroke)| (points, stroke.width))
            .collect()
    }

    /// 元の位置の線の色の線分の数 (太さ・位置は問わない)。
    fn original_line_count(&self) -> usize {
        self.segments()
            .iter()
            .filter(|(_, stroke)| stroke.color == ORIGINAL_POSITION_COLOR)
            .count()
    }

    /// 手で直した印 (白の不透明度 0.6 の、4 頂点の閉じた多角形) の左端の x (右の領域の左端から)。
    fn mark_lefts(&self) -> Vec<f32> {
        let origin = self.vocal_area().min;
        self.path_shapes()
            .iter()
            .filter(|path: &&PathShape| {
                path.fill == mark_color() && path.closed && path.points.len() == 4
            })
            .map(|path| {
                path.points
                    .iter()
                    .map(|point| point.x - origin.x)
                    .fold(f32::INFINITY, f32::min)
            })
            .collect()
    }

    /// 音符 `id` だけを選ぶ。
    fn select_only_note(&mut self, id: u64) {
        let track = self.track_id(0);
        self.set_note_selection(|notes| notes.select_only(track, NoteId(id)));
    }
}

// ---- BL1: 補正で動いた音符にだけ、元の位置の線がある ----

#[test]
fn bl1_only_notes_moved_by_correction_have_the_line() {
    // 識別子 1 (x 100〜150): auto なし。 識別子 2 (x 200〜250): auto == base。 識別子 3 (x 300〜350): auto = base + 100。
    // 識別子 4 (x 400〜450): auto = base + 100 と manual (補正の後に手で動かした)
    let none = note(1, 48000, 24000, 6000.0, 1.0);
    let same = moved(2, 96000, 24000, 6000.0);
    let shifted = moved(3, 144_000, 24000, 6100.0);
    let mut edited = moved(4, 192_000, 24000, 6100.0);
    edited.center.manual = Some(Cents(6200.0));
    let fixture = scene("bl1", vec![none, same, shifted, edited]);

    // 識別子 3 だけに、中心 6000 セントの位置 (y 41.5) に、本体と同じ x の範囲の線がある
    assert!(
        fixture.has_original_line(BASE_Y, 300.0, 350.0),
        "識別子 3 の線: {:?}",
        fixture.original_lines()
    );
    assert_eq!(fixture.original_line_count(), 1);
    // ほかの 3 つの音符の範囲には、その高さに線がない
    for (id, left, right) in [(1, 100.0, 150.0), (2, 200.0, 250.0), (4, 400.0, 450.0)] {
        assert!(
            !fixture.has_original_line(BASE_Y, left, right),
            "識別子 {id} に線がない"
        );
    }
    // 識別子 3 の線は、本体 (中心 6100 セント。 y 14.5〜30.5) とは別の位置にある
    let area = fixture.vocal_area();
    let bodies = note_rects(&fixture, note_fill());
    assert_eq!(bodies.len(), 4, "信頼度 1.0 の音符の塗りは 4 つ");
    assert!(
        bodies
            .iter()
            .any(|body| near(body.rect.left() - area.left(), 300.0)
                && near(body.rect.top() - area.top(), 14.5)
                && near(body.rect.bottom() - area.top(), 30.5)),
        "識別子 3 の本体は auto の位置にある"
    );
}

#[test]
fn bl1_the_line_is_a_one_px_solid_line_with_the_light_gray_blue_color() {
    let fixture = scene("bl1-style", vec![moved(1, 48000, 48000, 6100.0)]);
    let found: Vec<([Pos2; 2], Stroke)> = fixture
        .segments()
        .into_iter()
        .filter(|(_, stroke)| stroke.color == ORIGINAL_POSITION_COLOR)
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].1.width, 1.0);
    // `#C8CCD6` の不透明度 0.5 (255 × 0.5 = 127.5 → 128)
    assert_eq!(
        ORIGINAL_POSITION_COLOR,
        Color32::from_rgba_unmultiplied(0xC8, 0xCC, 0xD6, 0x80)
    );
    assert_eq!(ORIGINAL_POSITION_WIDTH, 1.0);
}

// ---- BL2: 見た目の区別、描く順 ----

#[test]
fn bl2_the_line_color_differs_from_the_note_curve_mark_and_band_colors() {
    // 音符の橙、ピッチカーブの薄い橙、無音の灰色、選択の青、手で直した印の白、無声区間の帯の灰青 (`#6B7285`・`#4A5062`)、
    // 声の大きさのグラフ (音符の橙・無音の灰色) と、literal の色で比べる
    let others = [
        Color32::from_rgb(0xFF, 0x9F, 0x45),
        Color32::from_rgb(0xFF, 0xE2, 0xC2),
        Color32::from_rgb(0x8A, 0x8A, 0x8A),
        Color32::from_rgb(0x5B, 0xB8, 0xFF),
        Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 153),
        Color32::from_rgb(0x6B, 0x72, 0x85),
        Color32::from_rgb(0x4A, 0x50, 0x62),
        Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 158),
        Color32::from_rgba_unmultiplied(0x8A, 0x8A, 0x8A, 158),
    ];
    for other in others {
        assert_ne!(ORIGINAL_POSITION_COLOR, other);
    }
    // 太さも、ピッチカーブ (1.25 px) と違う
    assert_ne!(ORIGINAL_POSITION_WIDTH, 1.25);
}

#[test]
fn bl2_line_is_drawn_above_the_body_and_below_the_curve() {
    // 補正量が小さい (20 セント。 本体は y 29.7〜45.7) ので、線 (y 41.5) が本体の中に入る
    let fixture = scene("bl2-order", vec![moved(1, 48000, 48000, 6020.0)]);
    assert!(fixture.has_original_line(BASE_Y, 100.0, 200.0));

    let shapes = fixture.clipped_shapes();
    let fill = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == note_fill() && rect.stroke == Stroke::NONE)
    });
    let outline = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == Color32::TRANSPARENT && rect.stroke == Stroke::new(1.0, NOTE_ORANGE))
    });
    let line = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::LineSegment { stroke, .. } if stroke.color == ORIGINAL_POSITION_COLOR)
    });
    let curve = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Path(path) if path.stroke.color == ColorMode::Solid(CURVE))
    });
    assert!(
        fill.is_some() && outline.is_some() && line.is_some() && curve.is_some(),
        "塗り {fill:?}、輪郭 {outline:?}、線 {line:?}、カーブ {curve:?} がそろう"
    );
    assert!(
        fill < line && outline < line && line < curve,
        "塗り {fill:?} < 線 {line:?}、輪郭 {outline:?} < 線 {line:?} < カーブ {curve:?}"
    );
}

#[test]
fn bl2_line_is_clipped_to_the_note_area() {
    // 本体が左端の 20 px 外から 30 px まで (x −20〜30)。 線の横は本体と同じ範囲で、音符の領域で切る
    let fixture = scene("bl2-clip", vec![moved(1, -9600, 24000, 6100.0)]);
    let area = fixture.vocal_area();
    assert!(fixture.has_original_line(BASE_Y, -20.0, 30.0));
    let clips: Vec<Rect> = fixture
        .clipped_shapes()
        .into_iter()
        .filter(|(_, shape)| {
            matches!(shape, Shape::LineSegment { stroke, .. } if stroke.color == ORIGINAL_POSITION_COLOR)
        })
        .map(|(clip, _)| clip)
        .collect();
    assert_eq!(clips, vec![area]);

    // 領域の右の外 (x が領域の幅より先) の音符には、線を描かない
    let width = area.width().floor();
    let start = (width as i64 + 10) * 480;
    let fixture = scene("bl2-clip-right", vec![moved(1, start, 24000, 6100.0)]);
    assert_eq!(fixture.original_line_count(), 0);
}

#[test]
fn bl2_line_is_hidden_exactly_when_the_body_only_touches_the_note_area_horizontally() {
    let area = scene("bl2-edge-h", vec![]).vocal_area();
    let width = area.width().floor();
    // 左端: 本体の右端が x 0 にちょうど接する (x −50〜0) と描かない。 1 px かかる (x −49〜1) と、線も x −49〜1 で描く
    let touching = scene("bl2-edge-left-touch", vec![moved(1, -24000, 24000, 6100.0)]);
    assert_eq!(touching.original_line_count(), 0, "左端に接するだけ");
    let overlapping = scene("bl2-edge-left-1px", vec![moved(1, -23520, 24000, 6100.0)]);
    assert!(
        overlapping.has_original_line(BASE_Y, -49.0, 1.0),
        "左端に 1 px かかる: {:?}",
        overlapping.original_lines()
    );
    assert_eq!(overlapping.original_line_count(), 1);
    // 右端: 本体の左端が領域の右端にちょうど接する (x W〜W+50) と描かない。 1 px かかる (x W−1〜W+49) と、線も同じ範囲で描く
    let start = width as i64 * 480;
    let touching = scene("bl2-edge-right-touch", vec![moved(1, start, 24000, 6100.0)]);
    assert_eq!(touching.original_line_count(), 0, "右端に接するだけ");
    let overlapping = scene(
        "bl2-edge-right-1px",
        vec![moved(1, start - 480, 24000, 6100.0)],
    );
    assert!(
        overlapping.has_original_line(BASE_Y, width - 1.0, width + 49.0),
        "右端に 1 px かかる: {:?}",
        overlapping.original_lines()
    );
    assert_eq!(overlapping.original_line_count(), 1);
}

/// `base` が、縦の表示位置 880 px・19 px/半音で、右の領域の上端から `y` px になる中心 (セント)。
fn base_cents_at_y(y: f64) -> f64 {
    10850.0 - (y + 880.0) / 19.0 * 100.0
}

#[test]
fn bl2_line_is_hidden_exactly_when_it_only_touches_the_note_area_vertically() {
    // 線は 1 px で、y を中心に y ± 0.5 を覆う (y は画素の中心)。 領域の高さは 267.5。
    // (y, 描くか): 上端 (y 0) に接する (y −0.5。 覆う範囲 −1〜0) と描かない。 0.5 px 内側 (y 0.5。 覆う範囲 0〜1) は描く。
    // 下端 (y 267.5) より 0.5 px 内側に上端がある (y 267.5。 覆う範囲 267〜268) は描く。 上端が下端の外 (y 268.5) は描かない
    let cases = [
        (-0.5, false, "線が領域の上端に接する"),
        (0.5, true, "線が領域の上端の 0.5 px 内側から始まる"),
        (267.5, true, "線が領域の下端に 0.5 px かかる"),
        (268.5, false, "線が領域の下端の外"),
    ];
    for (y, drawn, what) in cases {
        let mut moved_note = moved(1, 48000, 48000, 6100.0);
        moved_note.center.base = Cents(base_cents_at_y(f64::from(y)));
        moved_note.center.auto = Some(Cents(base_cents_at_y(f64::from(y)) + 100.0));
        let fixture = scene("bl2-edge-v", vec![moved_note]);
        assert_eq!(
            fixture.has_original_line(y, 100.0, 200.0),
            drawn,
            "{what}: {:?}",
            fixture.original_lines()
        );
        assert_eq!(fixture.original_line_count(), usize::from(drawn), "{what}");
    }
}

#[test]
fn bl2_line_ends_are_aligned_to_the_pixels_like_the_manual_line() {
    // 本体の x が 100.5〜200.5 (開始 240 フレーム = 0.5 px) の音符。 egui は本体を画素の境に丸める (半分は大きいほうへ。
    // 領域の左上は整数の位置で、表示倍率は 1.0) ので、線の両端も x 101〜201 になる (手で直した線と同じ)
    let fixture = scene("bl2-pixels", vec![moved(1, 48240, 48000, 6100.0)]);
    assert_eq!(fixture.harness.ctx.pixels_per_point(), 1.0);
    assert_eq!(fixture.vocal_area().left().fract(), 0.0, "領域の左端は整数");
    assert!(
        fixture.has_original_line(BASE_Y, 101.0, 201.0),
        "{:?}",
        fixture.original_lines()
    );
}

#[test]
fn bl2_line_coexists_with_muted_selected_weak_and_manual_mark() {
    // 4 つとも base 6000、auto 6100、manual なし。 本体は y 14.5〜30.5、線は y 41.5
    // 識別子 1 (x 100〜200): 無音。 識別子 2 (x 300〜350): 選ぶ。 識別子 3 (x 400〜450): 信頼度 0.49。
    // 識別子 4 (x 500〜550): 揺れの倍率だけを手で直した
    let mut muted = moved(1, 48000, 48000, 6100.0);
    muted.muted = true;
    let selected = moved(2, 144_000, 24000, 6100.0);
    let mut weak = moved(3, 192_000, 24000, 6100.0);
    weak.confidence = 0.49;
    let mut modulated = moved(4, 240_000, 24000, 6100.0);
    modulated.modulation_scale.manual = Some(1.5);
    let mut fixture = scene("bl2-coexist", vec![muted, selected, weak, modulated]);
    fixture.select_only_note(2);
    let area = fixture.vocal_area();

    // 線は 4 つの音符すべてにある
    for (id, left, right) in [
        (1, 100.0, 200.0),
        (2, 300.0, 350.0),
        (3, 400.0, 450.0),
        (4, 500.0, 550.0),
    ] {
        assert!(
            fixture.has_original_line(BASE_Y, left, right),
            "識別子 {id} の線: {:?}",
            fixture.original_lines()
        );
    }
    assert_eq!(fixture.original_line_count(), 4);

    let rects = fixture.rect_shapes();
    let rect_at = |left: f32, matches: &dyn Fn(&egui::epaint::RectShape) -> bool| {
        rects
            .iter()
            .any(|shape| near(shape.rect.left() - area.left(), left) && matches(shape))
    };
    // 無音の音符: 灰色の塗り (`#8A8A8A` の不透明度 0.35 = 89)
    assert!(
        rect_at(100.0, &|shape| shape.fill
            == Color32::from_rgba_unmultiplied(0x8A, 0x8A, 0x8A, 89)),
        "無音の灰色の塗り"
    );
    assert!(
        rect_at(100.0, &|shape| shape.stroke == Stroke::new(1.0, MUTED_GRAY)),
        "無音の灰色の輪郭"
    );
    // 選んだ音符: 青い 2 px の輪郭
    assert!(
        rect_at(300.0, &|shape| shape.stroke
            == Stroke::new(2.0, SELECTED_BLUE)
            && shape.stroke_kind == StrokeKind::Inside),
        "選んだ音符の青い枠"
    );
    // 信頼度の低い音符: 薄い塗りと破線 (橙の 1 px の線分)
    assert!(
        rect_at(400.0, &|shape| shape.fill == weak_note_fill()),
        "信頼度の低い音符の薄い塗り"
    );
    let dashes = fixture
        .segments()
        .into_iter()
        .filter(|(points, stroke)| {
            *stroke == Stroke::new(1.0, NOTE_ORANGE)
                && points.iter().all(|point| {
                    let (x, y) = (point.x - area.left(), point.y - area.top());
                    (400.0 - 1e-3..=450.0 + 1e-3).contains(&x)
                        && (14.5 - 1e-3..=30.5 + 1e-3).contains(&y)
                })
        })
        .count();
    assert!(dashes > 0, "破線の輪郭がある");
    // 手で直した印: 無音の音符 (識別子 1) と、揺れの倍率を直した音符 (識別子 4) だけにある
    let marks = fixture.mark_lefts();
    assert!(marks.iter().any(|left| near(*left, 100.0)), "{marks:?}");
    assert!(marks.iter().any(|left| near(*left, 500.0)), "{marks:?}");
    assert!(
        !marks
            .iter()
            .any(|left| near(*left, 300.0) || near(*left, 400.0)),
        "選んだだけ・信頼度が低いだけの音符には印がない: {marks:?}"
    );
}

#[test]
fn bl2_pressing_the_line_outside_the_body_is_an_empty_click() {
    // 本体は y 71.5〜87.5 (auto 5800 セント = 2 半音下)、線は y 41.5 で本体の外。 x は本体の範囲 (100〜200) の中
    let mut fixture = scene("bl2-click", vec![moved(1, 48000, 48000, 5800.0)]);
    assert!(fixture.has_original_line(BASE_Y, 100.0, 200.0));
    let document = Arc::clone(fixture.session().document());

    // 音符を選んでおき、線の上を押すと、選択が空になる (空いた場所の操作)。 ドキュメントは変わらない
    fixture.select_only_note(1);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    let line_pos = at(&fixture, 150.0, BASE_Y);
    fixture.click_with(line_pos, NONE);
    assert_eq!(
        fixture.selected_note_ids(),
        ids(&[]),
        "線の上を押すと空になる"
    );
    assert!(
        Arc::ptr_eq(fixture.session().document(), &document),
        "ドキュメントが変わらない"
    );

    // 同じ x で、本体の中を押すと、その音符が選ばれる
    fixture.click_with(at(&fixture, 150.0, 79.5), NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "本体の中心");

    // 本体の上端 (y 71.5) と下端 (y 87.5) の、内側 1 px は本体、外側 1 px は空いた場所
    for (y, inside) in [(72.5, true), (70.5, false), (86.5, true), (88.5, false)] {
        fixture.set_note_selection(|notes| notes.clear());
        if !inside {
            fixture.select_only_note(1);
        }
        fixture.click_with(at(&fixture, 150.0, y), NONE);
        let expected = if inside { ids(&[1]) } else { ids(&[]) };
        assert_eq!(fixture.selected_note_ids(), expected, "y {y}");
    }
    assert!(
        Arc::ptr_eq(fixture.session().document(), &document),
        "押しただけではドキュメントが変わらない"
    );
}

#[test]
fn bl2_line_follows_the_vertical_zoom_with_the_base_pitch_position() {
    // 縦の拡大・縮小は、y = 0 の音高 (10850 − 880 ÷ 19 × 100 = 6218.42 セント) を固定点にする。
    // y(6000 セント) = (10850 − 6000) ÷ 100 × 拡大率 − 表示の位置。 画素の中心 (x.5) に合わせる
    // (拡大率 8 → 17.47 → 17.5、拡大率 48 → 104.84 → 104.5)
    for (per_semitone, expected_y) in [(8.0, 17.5), (48.0, 104.5)] {
        let mut fixture = scene("bl2-vzoom", vec![moved(1, 48000, 48000, 6100.0)]);
        assert_eq!(fixture.vocal_area().top().fract(), 0.0, "領域の上端は整数");
        fixture.zoom_vocal_to(per_semitone);
        assert!(
            fixture.has_original_line(expected_y, 100.0, 200.0),
            "拡大率 {per_semitone}: {:?}",
            fixture.original_lines()
        );
        // 本体 (auto 6100 セント) は、線より 1 半音 (拡大率の px) 上にある
        let area = fixture.vocal_area();
        let bodies = note_rects(&fixture, note_fill());
        assert_eq!(bodies.len(), 1);
        let body_center = bodies[0].rect.center().y - area.top();
        assert!(
            (body_center + per_semitone as f32 - expected_y).abs() <= 0.5 + 1e-3,
            "拡大率 {per_semitone}: 本体の中心 y {body_center}"
        );
    }
}

#[test]
fn bl2_line_follows_horizontal_zoom_and_scroll() {
    let mut fixture = scene("bl2-hzoom", vec![moved(1, 48000, 48000, 6100.0)]);
    assert!(fixture.has_original_line(BASE_Y, 100.0, 200.0));

    // 横の拡大 (Ctrl+ホイール。 x = 100 の時刻 1.0 秒を固定点): 200 px/秒、表示開始時刻 0.5 秒。 1.0 秒 → 100、2.0 秒 → 300
    let pos = fixture.lanes_pos(100.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-1.0, CTRL);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert!(fixture.has_original_line(BASE_Y, 100.0, 300.0));

    // 横のスクロール (Shift+ホイール): 表示開始時刻 1.0 秒。 1.0 秒 → 0、2.0 秒 → 200
    fixture.lines(1.0, SHIFT);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(1.0));
    assert!(fixture.has_original_line(BASE_Y, 0.0, 200.0));

    // 縦のスクロール (縦の表示位置 800 px): y(6000 セント) = 921.5 − 800 = 121.5
    fixture.scroll_vocal_to(20);
    assert!(
        fixture.has_original_line(121.5, 0.0, 200.0),
        "{:?}",
        fixture.original_lines()
    );
    // 縦の表示位置 1200 px: y = 921.5 − 1200 = −278.5 は領域の上の外。 描かない
    fixture.scroll_vocal_to(30);
    assert_eq!(fixture.original_line_count(), 0);
}

// ---- BL3: 補正だけの音符には手で直した印がない ----

#[test]
fn bl3_auto_only_note_has_no_manual_mark_until_manual_is_added() {
    let mut fixture = scene("bl3", vec![moved(1, 48000, 48000, 6100.0)]);
    // auto だけ: 印がなく、線がある
    assert_eq!(fixture.mark_lefts(), Vec::<f32>::new());
    assert!(fixture.has_original_line(BASE_Y, 100.0, 200.0));

    // 同じ音符に manual を加えた版を入れる: 印が出て、線が消える
    let mut with_manual = moved(1, 48000, 48000, 6100.0);
    with_manual.center.manual = Some(Cents(6100.0));
    fixture.install_analysis(vec![with_manual], Some(frames_with_loudness(|_| -30.0)));
    let marks = fixture.mark_lefts();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert!(near(marks[0], 100.0), "{marks:?}");
    assert_eq!(
        fixture.original_line_count(),
        0,
        "manual を持つ音符に線がない"
    );
}

#[test]
fn bl3_applying_a_manual_pitch_edit_replaces_the_line_with_the_mark() {
    // 画面の操作に近い経路 (コマンド) でも同じ: auto の音符に手で音高を直すと、印が出て、線が消える
    let mut fixture = scene("bl3-command", vec![moved(1, 48000, 48000, 6100.0)]);
    assert!(fixture.has_original_line(BASE_Y, 100.0, 200.0));
    let track = fixture.track_id(0);
    let applied = fixture.session_mut().apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(1), Cents(6200.0))],
    });
    assert!(applied, "音高を手で直せた");
    fixture.harness.run();
    assert_eq!(fixture.original_line_count(), 0);
    assert_eq!(fixture.mark_lefts().len(), 1);
}
