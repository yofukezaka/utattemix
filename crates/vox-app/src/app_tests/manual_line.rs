//! f069 (手で直した線) の画面のテスト (feature doc の `### 手で直した線`、検証項目 M1〜M6)。 f056 の白い三角の印の
//! テスト (`manual_mark.rs`) を置き換える。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音)。 1 px = 480 サンプル。 位置は右の領域の左上から測った px で書く。 中心 6000 セントの音符の本体は
//! y 33.5〜49.5。
//!
//! 線は、手で直した音符 (`Note::has_manual_edit` が真) の本体の上端から 2 px 下を上端とする、白 (`#FFFFFF`) の不透明度 0.6
//! (153) の、高さ 2 px の矩形。 横は本体の左端から右端まで。 描く順は、塗り、線、輪郭、ピッチカーブ。

use egui::epaint::{ColorMode, RectShape};
use egui::{Rect, Stroke, StrokeKind};
use vox_core::{
    Cents, Command, FrameCount, NoteId, NoteScaleKind, OutputSpan, SourceFrame, TrackFrame,
};

use super::note_selection::at;
use super::vocal_editor::{frames_with_loudness, near, note, note_fill, rect_near, weak_note_fill};
use super::*;

const MODULATION_LABEL: &str = "揺れ";
const RESET_LABEL: &str = "音高を元に戻す";
const SELECTED_BLUE: Color32 = Color32::from_rgb(0x5B, 0xB8, 0xFF);
const MUTED_GRAY: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
const NOTE_ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const CURVE: Color32 = Color32::from_rgb(0xFF, 0xE2, 0xC2);
/// 音符 A の本体の中心 (右の領域の左上から)。
const A_BODY: (f32, f32) = (150.0, 41.5);

/// 線の色 (白の不透明度 0.6。 255 × 0.6 = 153)。
fn line_color() -> Color32 {
    Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 153)
}

/// 無音の音符の塗り (`#8A8A8A` の不透明度 0.35。 255 × 0.35 = 89.25 → 89)。
fn muted_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0x8A, 0x8A, 0x8A, 89)
}

impl Fixture {
    /// 線 (白の不透明度 0.6 で塗った、輪郭のない矩形) を、描いた順に返す。 位置は画面の座標。
    fn line_shapes(&self) -> Vec<(Rect, RectShape)> {
        self.clipped_shapes()
            .into_iter()
            .filter_map(|(clip, shape)| match shape {
                Shape::Rect(rect) if rect.fill == line_color() && rect.stroke == Stroke::NONE => {
                    Some((clip, rect))
                }
                _ => None,
            })
            .collect()
    }

    /// 線の矩形を、右の領域の左上から測った px にしたもの。
    fn line_rects(&self) -> Vec<Rect> {
        let origin = self.vocal_area().min.to_vec2();
        self.line_shapes()
            .iter()
            .map(|(_, rect)| rect.rect.translate(-origin))
            .collect()
    }

    /// 右の領域の左上から測った `left`〜`right` の x にある線の矩形。
    fn line_at(&self, left: f32, right: f32) -> Option<Rect> {
        self.line_rects()
            .into_iter()
            .find(|rect| near(rect.left(), left) && near(rect.right(), right))
    }

    /// 右の領域 (音符の領域) に、閉じた 3 点の `Shape::Path` (三角形) があるか。 ほかの領域のアイコン (再生ボタンなど) は
    /// 三角形なので、右の領域に点を持つものに限る。
    fn has_triangle_in_vocal_area(&self) -> bool {
        let area = self.vocal_area();
        self.path_shapes().iter().any(|path| {
            path.closed
                && path.points.len() == 3
                && path.points.iter().any(|point| area.contains(*point))
        })
    }

    /// `pos` を右クリックして (押して離す)、落ち着くまで描く。
    fn right_click_at(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
        self.harness.run();
    }
}

/// 線の矩形が、右の領域の左上から測った `[left, top, right, bottom]` か。
fn is_rect(rect: Rect, left: f32, top: f32, right: f32, bottom: f32) -> bool {
    rect_near(
        rect,
        Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom)),
    )
}

/// 線分 `points` が、右の領域の左端から `left`〜`right` px の x と、本体 (y 33.5〜49.5) の中にあるか。
fn is_in_body_x_and_y(points: &[Pos2; 2], origin: egui::Vec2, left: f32, right: f32) -> bool {
    points.iter().all(|point| {
        let (x, y) = (point.x - origin.x, point.y - origin.y);
        (left - 1e-3..=right + 1e-3).contains(&x) && (33.5 - 1e-3..=49.5 + 1e-3).contains(&y)
    })
}

/// 元音源の `start_px` (px) から `width_px` (px) までの、中心 6000 セントの音符。
fn note_at_px(id: u64, start_px: u64, width_px: u64) -> vox_core::Note {
    note(id, (start_px * 480) as i64, width_px * 480, 6000.0, 1.0)
}

/// 手で直した値の種類ごとの音符を並べた場面 (識別子 1 は手で直していない)。 x は 50 + 90 × (識別子 − 1)、幅 50 px
/// (識別子 10 だけ長さの手動値で 25 px)。 本体は y 33.5〜49.5。
fn each_kind_fixture(label: &str) -> Fixture {
    let mut notes: Vec<vox_core::Note> = (1..=10u64)
        .map(|id| note(id, 24000 + 43200 * (id as i64 - 1), 24000, 6000.0, 1.0))
        .collect();
    let by_id = |notes: &mut Vec<vox_core::Note>, id: u64| -> usize {
        notes.iter().position(|note| note.id == NoteId(id)).unwrap()
    };
    let index = by_id(&mut notes, 2);
    notes[index].center.manual = Some(Cents(6000.0));
    let index = by_id(&mut notes, 3);
    notes[index].modulation_scale.manual = Some(1.5);
    let index = by_id(&mut notes, 4);
    notes[index].drift_scale.manual = Some(0.5);
    let index = by_id(&mut notes, 5);
    notes[index].gain_db.manual = Some(3.0);
    let index = by_id(&mut notes, 6);
    notes[index].muted = true;
    // 識別子 7 は、あとで描いたカーブを足す
    let index = by_id(&mut notes, 8);
    notes[index].boundaries_edited = true;
    // 識別子 9: 開始位置の手動値 (10 px 右へ)。 識別子 10: 長さの手動値 (25 px)
    let index = by_id(&mut notes, 9);
    notes[index].timing.manual = Some(OutputSpan {
        start: TrackFrame(24000 + 43200 * 8 + 4800),
        len: FrameCount(24000),
    });
    let index = by_id(&mut notes, 10);
    notes[index].timing.manual = Some(OutputSpan {
        start: TrackFrame(24000 + 43200 * 9),
        len: FrameCount(12000),
    });
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(notes, None);
    // 識別子 7: 描いたカーブ (元音源 24000 + 43200 × 6 = 283200 から 480 サンプルの区間)
    let track = fixture.track_id(0);
    let applied = fixture.session_mut().apply(Command::DrawNoteCurve {
        track,
        note: NoteId(7),
        points: vec![
            (SourceFrame(284_000), Cents(6050.0)),
            (SourceFrame(284_480), Cents(6050.0)),
        ],
    });
    assert!(applied, "描いたカーブを足せた");
    fixture.harness.run();
    fixture
}

/// 選んだ音符・信頼度の低い音符・信頼度 0.5 の音符・無音の音符を、手で直して並べた場面 (すべて中心 6000 セント。
/// 本体は y 33.5〜49.5)。
/// - 識別子 1: x 100〜200、信頼度 1.0、選んでいる
/// - 識別子 2: x 300〜350、信頼度 0.49 (薄い塗りと破線)
/// - 識別子 3: x 400〜500、信頼度 0.5 (破線なし)
/// - 識別子 4: x 600〜650、無音
fn styles_fixture(label: &str) -> Fixture {
    let mut selected = note(1, 48000, 48000, 6000.0, 1.0);
    selected.center.manual = Some(Cents(6000.0));
    let mut weak = note(2, 144_000, 24000, 6000.0, 0.49);
    weak.center.manual = Some(Cents(6000.0));
    let mut half = note(3, 192_000, 48000, 6000.0, 0.5);
    half.center.manual = Some(Cents(6000.0));
    let mut muted = note(4, 288_000, 24000, 6000.0, 1.0);
    muted.muted = true;
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(
        vec![selected, weak, half, muted],
        Some(frames_with_loudness(|_| -30.0)),
    );
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    fixture
}

// ---- M1: 手で直した音符だけに線がある ----

#[test]
fn m1_only_manually_edited_notes_have_the_line() {
    let fixture = each_kind_fixture("m1-each");

    // 手で直していない音符 (識別子 1。 x 50〜100) に線がない。 ほかの 9 つには 1 つずつ
    let lines = fixture.line_rects();
    assert_eq!(lines.len(), 9, "{lines:?}");
    assert!(
        fixture.line_at(50.0, 100.0).is_none(),
        "手で直していない音符に線がない: {lines:?}"
    );
    // (識別子、左、右)。 識別子 9 は 10 px 右へ、識別子 10 は幅 25 px
    let expected = [
        (2, 140.0, 190.0),
        (3, 230.0, 280.0),
        (4, 320.0, 370.0),
        (5, 410.0, 460.0),
        (6, 500.0, 550.0),
        (7, 590.0, 640.0),
        (8, 680.0, 730.0),
        (9, 780.0, 830.0),
        (10, 860.0, 885.0),
    ];
    for (id, left, right) in expected {
        let line = fixture.line_at(left, right);
        assert!(
            line.is_some(),
            "識別子 {id} の線 ({left}〜{right}): {lines:?}"
        );
        if let Some(line) = line {
            assert!(
                is_rect(line, left, 35.5, right, 37.5),
                "識別子 {id} の線 {line:?}"
            );
        }
    }
}

#[test]
fn m1_the_line_is_white_with_opacity_0_6_and_has_no_outline() {
    let fixture = each_kind_fixture("m1-color");
    let shapes = fixture.line_shapes();
    assert_eq!(shapes.len(), 9);
    for (_, rect) in &shapes {
        assert_eq!(
            rect.fill,
            Color32::from_rgba_unmultiplied(255, 255, 255, 153)
        );
        assert_eq!(rect.stroke, Stroke::NONE);
        assert!(near(rect.rect.height(), 2.0), "高さ 2 px: {:?}", rect.rect);
    }
}

#[test]
fn m1_resetting_pitch_removes_the_line() {
    let mut fixture = Fixture::vocal_fixture("m1-revert");
    assert!(fixture.line_rects().is_empty(), "手で直す前は線がない");

    // 音符 A を 1 半音 (19 px) 上へ動かす。 本体は y 14.5〜30.5
    fixture.drag(
        at(&fixture, A_BODY.0, A_BODY.1),
        at(&fixture, A_BODY.0, 22.5),
    );
    let lines = fixture.line_rects();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        is_rect(lines[0], 100.0, 16.5, 200.0, 18.5),
        "{:?}",
        lines[0]
    );

    // 音符のメニューの「音高を元に戻す」で、線が消える
    fixture.right_click_at(at(&fixture, 150.0, 22.5));
    let item = fixture.menu_item(RESET_LABEL);
    assert!(item.is_some(), "「{RESET_LABEL}」の項目がある");
    if let Some(item) = item {
        item.click();
    }
    fixture.harness.run();
    assert!(fixture.line_rects().is_empty(), "元に戻すと線が消える");
    assert!(
        fixture.session().document().tracks()[0]
            .analysis
            .as_ref()
            .is_some_and(|analysis| analysis
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .all(|note| !note.has_manual_edit()))
    );
}

#[test]
fn m1_scale_back_to_100_removes_the_line() {
    let mut fixture = Fixture::scale_fixture("m1-scale", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    assert!(fixture.line_rects().is_empty(), "手で直す前は線がない");

    for (percent, expected, has_line) in [
        (150.0, Some(1.5), true),
        (101.0, Some(1.01), true),
        (100.0, None, false),
    ] {
        let pos = fixture.scale_slider_at(NoteScaleKind::Modulation, percent);
        fixture.click_with(pos, NONE);
        assert_eq!(
            fixture.modulation_of(1),
            expected,
            "「{MODULATION_LABEL}」{percent}%"
        );
        let lines = fixture.line_rects();
        assert_eq!(lines.len(), usize::from(has_line), "{percent}%: {lines:?}");
        if has_line {
            assert!(
                is_rect(lines[0], 100.0, 35.5, 200.0, 37.5),
                "{:?}",
                lines[0]
            );
        }
    }
}

// ---- M2: 線は本体の幅いっぱい ----

#[test]
fn m2_the_line_spans_the_whole_body() {
    // 幅 1 px (x 100〜101)、100 px (x 300〜400)、300 px (x 500〜800) の、手で直した音符
    let widths = [(1u64, 100u64, 1u64), (2, 300, 100), (3, 500, 300)];
    let notes = widths
        .iter()
        .map(|(id, start, width)| {
            let mut manual = note_at_px(*id, *start, *width);
            manual.center.manual = Some(Cents(6000.0));
            manual
        })
        .collect();
    let mut fixture = Fixture::vocal_fixture("m2-width");
    fixture.install_analysis(notes, None);

    let lines = fixture.line_rects();
    assert_eq!(lines.len(), 3, "{lines:?}");
    for (left, right) in [(100.0, 101.0), (300.0, 400.0), (500.0, 800.0)] {
        let line = fixture.line_at(left, right);
        assert!(line.is_some(), "x {left}〜{right} の線: {lines:?}");
        if let Some(line) = line {
            assert!(
                is_rect(line, left, 35.5, right, 37.5),
                "x {left}〜{right}: {line:?}"
            );
        }
    }
}

// ---- M3: 描く順 ----

#[test]
fn m3_draw_order_is_fill_line_outline_curve() {
    let mut manual = note(1, 48000, 48000, 6000.0, 0.5);
    manual.center.manual = Some(Cents(6000.0));
    let mut fixture = Fixture::vocal_fixture("m3-order");
    fixture.install_analysis(vec![manual], Some(frames_with_loudness(|_| -30.0)));

    let shapes = fixture.clipped_shapes();
    let fill = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == note_fill() && rect.stroke == Stroke::NONE)
    });
    let line = shapes
        .iter()
        .position(|(_, shape)| matches!(shape, Shape::Rect(rect) if rect.fill == line_color()));
    let outline = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == Color32::TRANSPARENT && rect.stroke == Stroke::new(1.0, NOTE_ORANGE))
    });
    let curve = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Path(path)
            if path.stroke.color == ColorMode::Solid(CURVE))
    });
    assert!(
        fill.is_some() && line.is_some() && outline.is_some() && curve.is_some(),
        "塗り {fill:?}、線 {line:?}、輪郭 {outline:?}、カーブ {curve:?} がそろう"
    );
    assert!(
        fill < line && line < outline && outline < curve,
        "塗り {fill:?} < 線 {line:?} < 輪郭 {outline:?} < カーブ {curve:?}"
    );
}

// ---- M4: 青い枠・破線・無音と同時に出る ----

#[test]
fn m4_the_line_coexists_with_the_selection_frame() {
    let fixture = styles_fixture("m4-selected");
    let area = fixture.vocal_area();
    let origin = area.min.to_vec2();
    let shapes = fixture.clipped_shapes();

    // 選んだ音符 (x 100〜200): 通常の塗りと、線と、2 px の青い枠
    let line = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect) if rect.fill == line_color()
            && near(rect.rect.left() - area.left(), 100.0))
    });
    let frame = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == Color32::TRANSPARENT
                && rect.stroke == Stroke::new(2.0, SELECTED_BLUE))
    });
    assert!(
        line.is_some() && frame.is_some(),
        "線 {line:?}、青い枠 {frame:?}"
    );
    let (Some(line), Some(frame)) = (line, frame) else {
        return;
    };
    let (Shape::Rect(line_shape), Shape::Rect(frame_shape)) = (&shapes[line].1, &shapes[frame].1)
    else {
        panic!("線も枠も矩形");
    };
    assert_eq!(frame_shape.stroke_kind, StrokeKind::Inside);
    assert!(
        rect_near(
            frame_shape.rect.translate(-origin),
            Rect::from_min_max(Pos2::new(100.0, 33.5), Pos2::new(200.0, 49.5))
        ),
        "青い枠は本体の外周: {:?}",
        frame_shape.rect
    );
    // 枠の内側の上端 (本体の上端 + 2) 以下に、線の上端がある
    let inner_top = frame_shape.rect.top() + 2.0;
    assert!(
        line_shape.rect.top() >= inner_top - 1e-3,
        "線の上端 {} は枠の内側の上端 {inner_top} 以下",
        line_shape.rect.top()
    );
    assert!(line < frame, "青い枠 {frame} は線 {line} より後");
    let fill = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect) if rect.fill == note_fill()
            && rect.stroke == Stroke::NONE && near(rect.rect.left() - area.left(), 100.0))
    });
    assert!(
        fill.is_some_and(|fill| fill < line),
        "塗り {fill:?} は線 {line}"
    );
}

#[test]
fn m4_the_line_coexists_with_the_dashed_outline_only_below_confidence_0_5() {
    let fixture = styles_fixture("m4-dashed");
    let area = fixture.vocal_area();
    let origin = area.min.to_vec2();

    // 信頼度 0.49 の音符 (x 300〜350): 薄い塗りと、線と、破線 (1 px の実線の輪郭はない)
    let weak_line = fixture.line_at(300.0, 350.0);
    assert!(weak_line.is_some(), "{:?}", fixture.line_rects());
    let weak_line = weak_line.unwrap_or(Rect::NOTHING);
    assert!(
        is_rect(weak_line, 300.0, 35.5, 350.0, 37.5),
        "{weak_line:?}"
    );
    let weak_fills: Vec<_> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.fill == weak_note_fill())
        .collect();
    assert_eq!(weak_fills.len(), 1, "薄い塗りが 1 つ");
    assert_eq!(weak_fills[0].stroke, Stroke::NONE);
    let dashes: Vec<[Pos2; 2]> = fixture
        .segments()
        .into_iter()
        .filter(|(points, stroke)| {
            *stroke == Stroke::new(1.0, NOTE_ORANGE)
                && is_in_body_x_and_y(points, origin, 300.0, 350.0)
        })
        .map(|(points, _)| points)
        .collect();
    assert!(!dashes.is_empty(), "破線の輪郭がある");
    // 破線の上辺 (本体の上端の 0.5 px 内側。 y 34.0、太さ 1 px で y 33.5〜34.5) と、線 (上端 35.5) は重ならない
    let top_edge: Vec<_> = dashes
        .iter()
        .filter(|points| near(points[0].y - origin.y, 34.0) && near(points[1].y - origin.y, 34.0))
        .collect();
    assert!(!top_edge.is_empty(), "破線の上辺がある: {dashes:?}");
    assert!(
        top_edge
            .iter()
            .all(|points| points[0].y - origin.y + 0.5 <= weak_line.top() + 1e-3),
        "線の上端 {} は破線の上辺 (y 34.0 ± 0.5) の下: {top_edge:?}",
        weak_line.top()
    );
    // 線は破線より前 (輪郭は線の後に描く)
    let shapes = fixture.clipped_shapes();
    let line_index = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect) if rect.fill == line_color()
            && near(rect.rect.left() - area.left(), 300.0))
    });
    let first_dash = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::LineSegment { points, stroke }
            if *stroke == Stroke::new(1.0, NOTE_ORANGE)
                && is_in_body_x_and_y(points, origin, 300.0, 350.0))
    });
    assert!(
        line_index.is_some() && first_dash.is_some() && line_index < first_dash,
        "線 {line_index:?} < 破線 {first_dash:?}"
    );

    // 信頼度 0.5 の音符 (x 400〜500): 線と 1 px の実線の輪郭があり、破線はない
    assert!(
        fixture.line_at(400.0, 500.0).is_some(),
        "{:?}",
        fixture.line_rects()
    );
    let half_dashes = fixture.segments().into_iter().any(|(points, stroke)| {
        stroke == Stroke::new(1.0, NOTE_ORANGE) && is_in_body_x_and_y(&points, origin, 400.0, 500.0)
    });
    assert!(!half_dashes, "信頼度 0.5 の音符に破線がない");
    let half_outline = fixture.rect_shapes().into_iter().any(|shape| {
        shape.stroke == Stroke::new(1.0, NOTE_ORANGE)
            && near(shape.rect.left() - area.left(), 400.0)
            && near(shape.rect.right() - area.left(), 500.0)
    });
    assert!(half_outline, "信頼度 0.5 の音符に 1 px の輪郭がある");
}

#[test]
fn m4_the_line_coexists_with_the_muted_gray_fill_and_outline() {
    let fixture = styles_fixture("m4-muted");
    let area = fixture.vocal_area();

    // 無音の音符 (x 600〜650): 線と、灰色の塗り (輪郭なし)、灰色の 1 px の輪郭
    let line = fixture.line_at(600.0, 650.0);
    assert!(line.is_some(), "{:?}", fixture.line_rects());
    assert!(
        is_rect(line.unwrap_or(Rect::NOTHING), 600.0, 35.5, 650.0, 37.5),
        "{line:?}"
    );
    let fills: Vec<_> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.fill == muted_fill() && shape.stroke == Stroke::NONE)
        .collect();
    assert_eq!(fills.len(), 1, "灰色の塗りが 1 つ");
    assert!(near(fills[0].rect.left() - area.left(), 600.0));
    let outlines: Vec<_> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| {
            shape.fill == Color32::TRANSPARENT && shape.stroke == Stroke::new(1.0, MUTED_GRAY)
        })
        .collect();
    assert_eq!(outlines.len(), 1, "灰色の輪郭が 1 つ");
    assert_eq!(outlines[0].stroke_kind, StrokeKind::Inside);
    assert!(near(outlines[0].rect.left() - area.left(), 600.0));

    // 無音でない音符 (x 400〜500) の塗りは橙
    let orange_fills: Vec<_> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.fill == note_fill() && shape.stroke == Stroke::NONE)
        .map(|shape| shape.rect.left() - area.left())
        .collect();
    assert_eq!(
        orange_fills.len(),
        2,
        "信頼度 1.0 と 0.5 の音符: {orange_fills:?}"
    );
    assert!(orange_fills.iter().any(|left| near(*left, 400.0)));

    // 描く順は、塗り < 線 < 灰色の輪郭 (線は塗りの上、輪郭は線の上)
    let shapes = fixture.clipped_shapes();
    let fill_index = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect) if rect.fill == muted_fill()
            && rect.stroke == Stroke::NONE && near(rect.rect.left() - area.left(), 600.0))
    });
    let line_index = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect) if rect.fill == line_color()
            && near(rect.rect.left() - area.left(), 600.0))
    });
    let outline_index = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == Color32::TRANSPARENT && rect.stroke == Stroke::new(1.0, MUTED_GRAY)
                && near(rect.rect.left() - area.left(), 600.0))
    });
    assert!(
        matches!((fill_index, line_index, outline_index), (Some(fill), Some(line), Some(outline)) if fill < line && line < outline),
        "塗り {fill_index:?} < 線 {line_index:?} < 灰色の輪郭 {outline_index:?}"
    );
}

// ---- M5: 三角の印はどこにもない ----

#[test]
fn m5_no_triangle_anywhere() {
    // 手で直した値の種類ごとの場面
    let fixture = each_kind_fixture("m5-each");
    assert_eq!(fixture.line_rects().len(), 9, "手で直した音符がある場面");
    assert!(
        !fixture.has_triangle_in_vocal_area(),
        "{:?}",
        fixture.path_shapes()
    );
    // 選んだ音符・信頼度の低い音符・無音の音符を含む場面
    let fixture = styles_fixture("m5-styles");
    assert_eq!(fixture.line_rects().len(), 4, "手で直した音符がある場面");
    assert!(
        !fixture.has_triangle_in_vocal_area(),
        "{:?}",
        fixture.path_shapes()
    );
    // 倍率を手で直した場面
    let mut fixture = Fixture::scale_fixture("m5-scale", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    let pos = fixture.scale_slider_at(NoteScaleKind::Modulation, 150.0);
    fixture.click_with(pos, NONE);
    assert_eq!(fixture.line_rects().len(), 1, "手で直した音符がある場面");
    assert!(
        !fixture.has_triangle_in_vocal_area(),
        "{:?}",
        fixture.path_shapes()
    );
}

// ---- M6: 線は音符の領域で切る ----

/// 欄にはみ出す音符の中心 (セント)。 縦の表示位置 880 px、19 px/半音で、本体の上端が音符の領域の下端 (y 267.5) の
/// `top_offset` px 上になる値 ((10850 − c) ÷ 100 × 19 − 880 = 267.5 − `top_offset` + 8 から求めた)。
fn center_with_body_top_above_area_bottom(top_offset: f64) -> f64 {
    let center_y = 267.5 - top_offset + 8.0;
    10850.0 - (center_y + 880.0) / 19.0 * 100.0
}

#[test]
fn m6_the_line_is_clipped_to_the_note_area_at_the_left_and_right_edges() {
    let mut fixture = Fixture::vocal_fixture("m6-edges");
    let area = fixture.vocal_area();
    let width = area.width().floor();
    // 本体が左端の 20 px 外から 30 px まで (x −20〜30)、右端の 10 px 内側から 100 px 先まで (x W−10〜W+90)
    let mut left = note(1, -9600, 24000, 6000.0, 1.0);
    left.center.manual = Some(Cents(6000.0));
    let right_start = (width as i64 - 10) * 480;
    let mut right = note(2, right_start, 48000, 6000.0, 1.0);
    right.center.manual = Some(Cents(6000.0));
    fixture.install_analysis(vec![left, right], None);

    let shapes = fixture.line_shapes();
    assert_eq!(shapes.len(), 2, "{:?}", fixture.line_rects());
    for (clip, _) in &shapes {
        assert!(
            rect_near(*clip, area),
            "線の切る範囲 {clip:?} は音符の領域 {area:?}"
        );
    }
    // 線の位置と幅は、切らない本体から求める
    let lines = fixture.line_rects();
    assert!(
        lines
            .iter()
            .any(|line| is_rect(*line, -20.0, 35.5, 30.0, 37.5)),
        "左にはみ出す線: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| is_rect(*line, width - 10.0, 35.5, width + 90.0, 37.5)),
        "右にはみ出す線: {lines:?}"
    );
}

#[test]
fn m6_a_body_across_the_top_of_the_graph_has_the_line_only_inside_the_note_area() {
    let mut fixture = Fixture::vocal_fixture("m6-graph-top");
    let area = fixture.vocal_area();
    assert!(
        near(area.height(), 267.5),
        "音符の領域の高さ {}",
        area.height()
    );
    // 本体の上端が、音符の領域の下端 (y 267.5) の 8 px 上 (線 y 261.5〜263.5: 領域の中)、3 px 上 (線 y 266.5〜268.5:
    // 下端をまたぐ)、2.5 px 上 (線 y 267.0〜269.0: 下端を 0.5 px またぐ)、2 px 上 (線 y 267.5〜269.5: 線の上端が領域の
    // 下端にちょうど接する。 接するだけは重ならないので描かない)、1 px 上 (線 y 268.5〜270.5: 領域の外 = 欄の中。
    // 本体は領域にかかるので見える)
    let cases = [
        (8.0, true, "線が領域の中"),
        (3.0, true, "線が領域の下端をまたぐ"),
        (2.5, true, "線が領域の下端を 0.5 px またぐ"),
        (2.0, false, "線の上端が領域の下端にちょうど接する"),
        (1.0, false, "線が領域の下端の外 (欄の中)"),
    ];
    for (top_offset, drawn, what) in cases {
        let mut manual = note(1, 48000, 48000, 6000.0, 1.0);
        manual.center.manual = Some(Cents(center_with_body_top_above_area_bottom(top_offset)));
        fixture.install_analysis(vec![manual], None);
        let shapes = fixture.line_shapes();
        assert_eq!(
            shapes.len(),
            usize::from(drawn),
            "{what}: {top_offset} px 上"
        );
        if let Some((clip, _)) = shapes.first() {
            assert!(rect_near(*clip, area), "{what}: {clip:?}");
        }
    }
}
