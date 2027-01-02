//! 手で直した線の画面のテスト。 f069 の検証項目 M1〜M6 (位置は f070 で改めた) と、f070 の検証項目 L1〜L8
//! (feature doc `docs/superpowers/specs/2026-12-14-f070-manual-line-bottom.md`)。 f056 の白い三角の印の
//! テスト (`manual_mark.rs`) を置き換える。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音)。 1 px = 480 サンプル。 位置は右の領域の左上から測った px で書く。 中心 6000 セントの音符の本体は
//! y 33.5〜49.5。
//!
//! 線は、手で直した音符 (`Note::has_manual_edit` が真) の本体の下端の内側に引く、白 (`#FFFFFF`) の不透明度 0.6 (153) の、
//! 高さ 2 px の台形 (4 頂点の閉じた `PathShape`。 下の左右の角は本体の角の丸みの内側へ寄せる)。 選んでいない音符は本体の
//! 下端の 3 px 上から 1 px 上まで (1 px の枠線の下辺の上端に接する)、選んだ音符は 4 px 上から 2 px 上まで (2 px の青い枠の
//! 下辺の上端に接する)。 横は本体の左端から右端まで。 描く順は、塗り、線、輪郭、ピッチカーブ。
//! 線の位置の「y」は、右の領域の左上から測った px。 本体 (中心 6000 セント) は y 33.5〜49.5 なので、線は選んでいない
//! 音符で y 47〜49、選んだ音符で y 46〜48 (本体は画素の境に丸めるので y 34〜50)。

use egui::emath::GuiRounding as _;
use egui::epaint::{ColorMode, PathShape, PathStroke};
use egui::{Rect, Stroke, StrokeKind};
use vox_core::{
    Cents, Command, FrameCount, FrameOffset, NoteId, NoteMatchTarget, NoteScaleKind, OutputSpan,
    SourceFrame, TrackFrame,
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
    /// 線 (白の不透明度 0.6 で塗った、4 点の閉じた多角形) を、描いた順に `(切る範囲, 多角形)` で返す。 位置は画面の座標。
    fn line_shapes(&self) -> Vec<(Rect, PathShape)> {
        self.clipped_shapes()
            .into_iter()
            .filter_map(|(clip, shape)| match shape {
                Shape::Path(path)
                    if path.fill == line_color() && path.closed && path.points.len() == 4 =>
                {
                    Some((clip, path))
                }
                _ => None,
            })
            .collect()
    }

    /// 線の頂点の列 (左上、右上、右下、左下の順) を、右の領域の左上から測った px にしたもの。
    fn line_polygons(&self) -> Vec<Vec<Pos2>> {
        let origin = self.vocal_area().min.to_vec2();
        self.line_shapes()
            .iter()
            .map(|(_, path)| path.points.iter().map(|point| *point - origin).collect())
            .collect()
    }

    /// 線の頂点の外接矩形を、右の領域の左上から測った px にしたもの。
    fn line_rects(&self) -> Vec<Rect> {
        self.line_polygons()
            .iter()
            .map(|points| Rect::from_points(points))
            .collect()
    }

    /// 右の領域の左上から測った `left`〜`right` の x にある線の外接矩形。
    fn line_at(&self, left: f32, right: f32) -> Option<Rect> {
        self.line_rects()
            .into_iter()
            .find(|rect| near(rect.left(), left) && near(rect.right(), right))
    }

    /// 右の領域の左上から測った `left`〜`right` の x にある線の頂点の列 (左上、右上、右下、左下の順)。
    fn line_polygon_at(&self, left: f32, right: f32) -> Option<Vec<Pos2>> {
        self.line_polygons().into_iter().find(|points| {
            let rect = Rect::from_points(points);
            near(rect.left(), left) && near(rect.right(), right)
        })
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

/// 線の外接矩形が、右の領域の左上から測った `[left, top, right, bottom]` か。
fn is_rect(rect: Rect, left: f32, top: f32, right: f32, bottom: f32) -> bool {
    rect_near(
        rect,
        Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom)),
    )
}

/// 線の頂点 (左上、右上、右下、左下の順) の、上の 2 つの y が `top`、下の 2 つの y が `bottom` で、高さが 2 か。
fn assert_line_y(polygon: &[Pos2], top: f32, bottom: f32, what: &str) {
    assert_eq!(polygon.len(), 4, "{what}: 線は 4 頂点 {polygon:?}");
    assert!(
        near(polygon[0].y, top)
            && near(polygon[1].y, top)
            && near(polygon[2].y, bottom)
            && near(polygon[3].y, bottom),
        "{what}: 線の頂点 {polygon:?} の y は上が {top}、下が {bottom} のはず"
    );
    assert!(
        near(polygon[3].y - polygon[0].y, 2.0) && near(polygon[2].y - polygon[1].y, 2.0),
        "{what}: 線の高さは 2 px: {polygon:?}"
    );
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

/// 手で直した値の種類ごとの音符を並べた場面 (識別子 1 は手で直していない)。 x は 50 + 90 × (識別子 − 1)、幅 50 px。
/// 本体は y 33.5〜49.5。 解析のフレームの値を持たないので時間マップは恒等で、識別子 9・10 の開始位置・長さの手動値は
/// 位置に効かない (feature doc f117 の W8)。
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

/// 信頼度 1.0 の音符・信頼度の低い音符・信頼度 0.5 の音符・無音の音符を、手で直して並べた場面 (すべて中心 6000 セント。
/// 本体は y 33.5〜49.5)。 識別子 1 だけを選んでいる。
/// - 識別子 1: x 100〜200、信頼度 1.0、選んでいる
/// - 識別子 2: x 300〜350、信頼度 0.49 (薄い塗りと破線)
/// - 識別子 3: x 400〜500、信頼度 0.5 (破線なし)
/// - 識別子 4: x 600〜650、無音
fn styles_fixture(label: &str) -> Fixture {
    styles_fixture_selecting(label, &[1])
}

/// `styles_fixture` と同じ 4 つの音符の場面で、識別子 `selected_ids` の音符を選んだもの (空なら何も選ばない)。
fn styles_fixture_selecting(label: &str, selected_ids: &[u64]) -> Fixture {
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
    select_notes(&mut fixture, selected_ids);
    fixture
}

/// 識別子 `ids` の音符だけを選ぶ (空なら選択を外す)。
fn select_notes(fixture: &mut Fixture, ids: &[u64]) {
    let track = fixture.track_id(0);
    let ids: Vec<NoteId> = ids.iter().copied().map(NoteId).collect();
    fixture.set_note_selection(|notes| match ids.first() {
        Some(anchor) => notes.select_notes(track, ids.clone(), *anchor),
        None => notes.clear(),
    });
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
    // (識別子、左、右)。 識別子 9・10 は手で決めた値でなく、解決した後の位置 (元の位置)
    let expected = [
        (2, 140.0, 190.0),
        (3, 230.0, 280.0),
        (4, 320.0, 370.0),
        (5, 410.0, 460.0),
        (6, 500.0, 550.0),
        (7, 590.0, 640.0),
        (8, 680.0, 730.0),
        (9, 770.0, 820.0),
        (10, 860.0, 910.0),
    ];
    for (id, left, right) in expected {
        let line = fixture.line_at(left, right);
        assert!(
            line.is_some(),
            "識別子 {id} の線 ({left}〜{right}): {lines:?}"
        );
        if let Some(line) = line {
            assert!(
                is_rect(line, left, 47.0, right, 49.0),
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
    for (_, path) in &shapes {
        assert_eq!(
            path.fill,
            Color32::from_rgba_unmultiplied(255, 255, 255, 153)
        );
        assert_eq!(path.stroke, PathStroke::from(Stroke::NONE));
        assert!(path.closed);
        let height = Rect::from_points(&path.points).height();
        assert!(near(height, 2.0), "高さ 2 px: {:?}", path.points);
    }
}

#[test]
fn m1_resetting_pitch_removes_the_line() {
    let mut fixture = Fixture::vocal_fixture("m1-revert");
    assert!(fixture.line_rects().is_empty(), "手で直す前は線がない");

    // 音符 A を 1 半音 (19 px) 上へ動かす。 本体は y 14.5〜30.5。 動かした音符は選ばれるので、線は y 27〜29 (本体は画素の境に丸めて y 15〜31)
    fixture.drag(
        at(&fixture, A_BODY.0, A_BODY.1),
        at(&fixture, A_BODY.0, 22.5),
    );
    assert_eq!(
        fixture.selected_note_ids(),
        super::note_selection::ids(&[1]),
        "動かした音符は選ばれる"
    );
    let lines = fixture.line_rects();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        is_rect(lines[0], 100.0, 27.0, 200.0, 29.0),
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
        // 101% の位置は 100% の吸い付く範囲の中なので、Alt を押して確かめる
        fixture.click_with(pos, ALT);
        assert_eq!(
            fixture.modulation_of(1),
            expected,
            "「{MODULATION_LABEL}」{percent}%"
        );
        let lines = fixture.line_rects();
        assert_eq!(lines.len(), usize::from(has_line), "{percent}%: {lines:?}");
        if has_line {
            // 選んでいる音符 (y 33.5〜49.5) なので、線は下端の 4 px 上から 2 px 上まで
            assert!(
                is_rect(lines[0], 100.0, 46.0, 200.0, 48.0),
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
                is_rect(line, left, 47.0, right, 49.0),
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
        .position(|(_, shape)| matches!(shape, Shape::Path(path) if path.fill == line_color()));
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
fn m4_the_line_coexists_with_the_dashed_outline_only_below_confidence_0_5() {
    let fixture = styles_fixture("m4-dashed");
    let area = fixture.vocal_area();
    let origin = area.min.to_vec2();

    // 信頼度 0.49 の音符 (x 300〜350): 薄い塗りと、線と、破線 (1 px の実線の輪郭はない)
    let weak_line = fixture.line_at(300.0, 350.0);
    assert!(weak_line.is_some(), "{:?}", fixture.line_rects());
    let weak_line = weak_line.unwrap_or(Rect::NOTHING);
    assert!(
        is_rect(weak_line, 300.0, 47.0, 350.0, 49.0),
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
    // 線は破線より前 (輪郭は線の後に描く)
    let shapes = fixture.clipped_shapes();
    let line_index = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Path(path) if path.fill == line_color()
            && path.points.iter().any(|point| near(point.x - area.left(), 300.0)))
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
        is_rect(line.unwrap_or(Rect::NOTHING), 600.0, 47.0, 650.0, 49.0),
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
        matches!(shape, Shape::Path(path) if path.fill == line_color()
            && path.points.iter().any(|point| near(point.x - area.left(), 600.0)))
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

#[test]
fn m6_the_line_is_clipped_to_the_note_area_at_the_left_and_right_edges() {
    // 開始位置補正を −20 px (−9600) にして、音符はその分だけ後ろに置く。 右の音符を置くため、音源は 20 秒にする
    let mut fixture = Fixture::vocal_fixture_of_seconds("m6-edges", 20);
    let area = fixture.vocal_area();
    let width = area.width().floor();
    // 本体が左端の 20 px 外から 30 px まで (x −20〜30)、右端の 10 px 内側から 100 px 先まで (x W−10〜W+90)
    let mut left = note(1, 0, 24000, 6000.0, 1.0);
    left.center.manual = Some(Cents(6000.0));
    let right_start = (width as i64 - 10) * 480 + 9600;
    let mut right = note(2, right_start, 48000, 6000.0, 1.0);
    right.center.manual = Some(Cents(6000.0));
    fixture.install_analysis(vec![left, right], None);
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track,
        samples: FrameOffset(-9600),
    }));
    fixture.scroll_vocal_to(super::vocal_editor::SCROLL_NOTCHES);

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
            .any(|line| is_rect(*line, -20.0, 47.0, 30.0, 49.0)),
        "左にはみ出す線: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| is_rect(*line, width - 10.0, 47.0, width + 90.0, 49.0)),
        "右にはみ出す線: {lines:?}"
    );
}

// ---- f070: 線は下端の内側にある (L1〜L8) ----

/// 4 つの音符の場面 (`styles_fixture`) の、識別子ごとの x の範囲 (右の領域の左端から)。
const STYLE_SPANS: [(u64, f32, f32); 4] = [
    (1, 100.0, 200.0),
    (2, 300.0, 350.0),
    (3, 400.0, 500.0),
    (4, 600.0, 650.0),
];

/// x が `left`〜`right` で、輪郭だけ (塗りなし) の四角のうち、輪郭が `stroke` のものの、下端の y (右の領域の上端から)。
/// egui は四角を画素の境に丸めて描くので、丸めた下端を返す (領域の左上は整数の位置で、表示倍率は 1.0)。
fn outline_bottom(fixture: &Fixture, left: f32, right: f32, stroke: Stroke) -> Option<f32> {
    let area = fixture.vocal_area();
    fixture
        .rect_shapes()
        .into_iter()
        .find(|shape| {
            shape.fill == Color32::TRANSPARENT
                && shape.stroke == stroke
                && shape.stroke_kind == StrokeKind::Inside
                && near(shape.rect.left() - area.left(), left)
                && near(shape.rect.right() - area.left(), right)
        })
        .map(|shape| shape.rect.round_to_pixels(1.0).bottom() - area.top())
}

#[test]
fn l1_unselected_line_sits_on_the_1px_outline() {
    // 何も選ばない。 信頼度 1.0・0.5 (1 px の実線)・0.49 (破線)・無音 (灰色の 1 px の実線)
    let fixture = styles_fixture_selecting("l1", &[]);
    let origin = fixture.vocal_area().min.to_vec2();

    let polygons = fixture.line_polygons();
    assert_eq!(polygons.len(), 4, "{polygons:?}");
    for (id, left, right) in STYLE_SPANS {
        let polygon = fixture.line_polygon_at(left, right);
        assert!(polygon.is_some(), "識別子 {id} の線: {polygons:?}");
        let Some(polygon) = polygon else {
            continue;
        };
        // 本体 (y 33.5〜49.5。 画素の境に丸めて y 34〜50) の下端の 3 px 上 (y 47) から 1 px 上 (y 49) まで
        assert_line_y(&polygon, 47.0, 49.0, &format!("識別子 {id}"));
        let line_bottom = polygon[2].y;

        // 線の下端は、枠線の下辺の上端に一致する (重ならず、すき間もない)
        let outline_edge_top = match id {
            1 | 3 => outline_bottom(&fixture, left, right, Stroke::new(1.0, NOTE_ORANGE))
                .map(|bottom| bottom - 1.0),
            4 => outline_bottom(&fixture, left, right, Stroke::new(1.0, MUTED_GRAY))
                .map(|bottom| bottom - 1.0),
            // 破線は、本体の 0.5 px 内側 (y 49.0) を中心に太さ 1 px で引く。 egui は、横の線分の中心を画素の中心
            // (y 49.5) に丸めるので、下辺の上端は y 49.0
            _ => fixture
                .segments()
                .into_iter()
                .filter(|(points, stroke)| {
                    *stroke == Stroke::new(1.0, NOTE_ORANGE)
                        && is_in_body_x_and_y(points, origin, left, right)
                        && near(points[0].y - origin.y, 49.0)
                        && near(points[1].y - origin.y, 49.0)
                })
                .map(|(points, _)| ((points[0].y - origin.y - 0.5).round() + 0.5) - 0.5)
                .next(),
        };
        assert!(
            outline_edge_top.is_some_and(|top| near(top, line_bottom) && near(top, 49.0)),
            "識別子 {id}: 枠線の下辺の上端 {outline_edge_top:?} が線の下端 {line_bottom} に一致する"
        );
    }
}

#[test]
fn l2_selected_line_sits_on_the_2px_frame() {
    // 信頼度 1.0 (識別子 1)・0.49 (識別子 2)・無音 (識別子 4) を選ぶ
    let fixture = styles_fixture_selecting("l2", &[1, 2, 4]);
    let origin = fixture.vocal_area().min.to_vec2();

    for (id, left, right) in [STYLE_SPANS[0], STYLE_SPANS[1], STYLE_SPANS[3]] {
        let polygon = fixture.line_polygon_at(left, right);
        assert!(
            polygon.is_some(),
            "識別子 {id} の線: {:?}",
            fixture.line_polygons()
        );
        let Some(polygon) = polygon else {
            continue;
        };
        // 本体 (丸めて y 34〜50) の下端の 4 px 上 (y 46) から 2 px 上 (y 48) まで
        assert_line_y(&polygon, 46.0, 48.0, &format!("識別子 {id}"));

        // 2 px の青い枠 (内側) の下辺の上端 (y 48) に、線の下端が一致する
        let frame_bottom = outline_bottom(&fixture, left, right, Stroke::new(2.0, SELECTED_BLUE));
        assert!(
            frame_bottom.is_some_and(|bottom| near(bottom - 2.0, polygon[2].y)),
            "識別子 {id}: 青い枠の下辺の上端 {frame_bottom:?} が線の下端 {} に一致する",
            polygon[2].y
        );
        // 破線・灰色の輪郭・1 px の橙の輪郭は描かない
        let has_dash = fixture.segments().into_iter().any(|(points, stroke)| {
            stroke == Stroke::new(1.0, NOTE_ORANGE)
                && is_in_body_x_and_y(&points, origin, left, right)
        });
        assert!(!has_dash, "識別子 {id}: 破線がない");
        assert!(
            outline_bottom(&fixture, left, right, Stroke::new(1.0, MUTED_GRAY)).is_none(),
            "識別子 {id}: 灰色の輪郭がない"
        );
        assert!(
            outline_bottom(&fixture, left, right, Stroke::new(1.0, NOTE_ORANGE)).is_none(),
            "識別子 {id}: 1 px の輪郭がない"
        );
    }
}

#[test]
fn l3_selecting_moves_the_line_up_by_1px() {
    let mut fixture = styles_fixture_selecting("l3", &[]);
    let y_of = |fixture: &Fixture| -> (f32, f32) {
        let polygon = fixture.line_polygon_at(100.0, 200.0);
        assert!(polygon.is_some(), "{:?}", fixture.line_polygons());
        let polygon = polygon.unwrap_or_default();
        assert_eq!(polygon.len(), 4);
        (polygon[0].y, polygon[2].y)
    };
    // 選ぶ前: y 47〜49、選ぶと 1 px 上の y 46〜48、選択を外すと y 47〜49 に戻る。 高さは常に 2 (本体 y 33.5〜49.5 は y 34〜50 に丸まる)
    let (top, bottom) = y_of(&fixture);
    assert!(near(top, 47.0) && near(bottom, 49.0), "{top} {bottom}");
    select_notes(&mut fixture, &[1]);
    let (top, bottom) = y_of(&fixture);
    assert!(near(top, 46.0) && near(bottom, 48.0), "{top} {bottom}");
    select_notes(&mut fixture, &[]);
    let (top, bottom) = y_of(&fixture);
    assert!(near(top, 47.0) && near(bottom, 49.0), "{top} {bottom}");
}

#[test]
fn l3_the_line_follows_the_selection_while_a_range_is_being_dragged() {
    let mut fixture = styles_fixture_selecting("l3-drag", &[]);
    let line_y = |fixture: &Fixture| -> Option<f32> {
        fixture
            .line_polygon_at(100.0, 200.0)
            .map(|polygon| polygon[0].y)
    };
    // 何もない所を押して、音符 1 (x 100〜200・y 33.5〜49.5) にかかる四角へ動かす
    fixture.press_with(at(&fixture, 50.0, 5.0), NONE);
    fixture.move_to(at(&fixture, 250.0, 60.0));
    assert_eq!(fixture.band_shapes().len(), 1, "範囲の四角が出ている");
    // アプリでは、選択は範囲のドラッグを離したときに決まる。 ここでは、ドラッグの途中に別の経路 (`set_note_selection`)
    // で選択が変わったフレームを確かめる (音符 1 が選ばれた): 線は選んだ位置に動く
    select_notes(&mut fixture, &[1]);
    assert_eq!(fixture.band_shapes().len(), 1, "ドラッグは続いている");
    assert!(
        line_y(&fixture).is_some_and(|y| near(y, 46.0)),
        "選んだ位置 (y 46): {:?}",
        fixture.line_polygons()
    );
    // 離すと、範囲に入った音符 1 が選ばれ、線は選んだ位置のまま
    fixture.release_with(at(&fixture, 250.0, 60.0), NONE);
    fixture.harness.run();
    assert_eq!(
        fixture.selected_note_ids(),
        super::note_selection::ids(&[1])
    );
    assert!(
        line_y(&fixture).is_some_and(|y| near(y, 46.0)),
        "{:?}",
        fixture.line_polygons()
    );
}

#[test]
fn l4_no_line_in_the_upper_half() {
    // 選んでいる・信頼度の低い・無音の音符を含む場面と、何も選ばない場面
    for (label, selected) in [("l4-selected", &[1u64][..]), ("l4-none", &[][..])] {
        let fixture = styles_fixture_selecting(label, selected);
        let polygons = fixture.line_polygons();
        assert_eq!(
            polygons.len(),
            4,
            "{label}: 音符 1 つにつき 1 本: {polygons:?}"
        );
        for polygon in &polygons {
            // 本体 (y 33.5〜49.5) の縦の中央 (y 41.5) より下に、すべての頂点がある (f069 の位置 y 35.5〜37.5 でない)
            assert!(
                polygon.iter().all(|point| point.y > 41.5),
                "{label}: 線の頂点が本体の上半分にある: {polygon:?}"
            );
        }
    }
}

#[test]
fn l5_white_0_6_no_outline_full_width() {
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
    let mut fixture = Fixture::vocal_fixture("l5-width");
    fixture.install_analysis(notes, None);

    let origin = fixture.vocal_area().min.to_vec2();
    let shapes = fixture.line_shapes();
    assert_eq!(shapes.len(), 3, "{:?}", fixture.line_rects());
    for (left, right) in [(100.0, 101.0), (300.0, 400.0), (500.0, 800.0)] {
        let found = shapes.iter().find(|(_, path)| {
            path.points
                .iter()
                .any(|point| near(point.x - origin.x, left))
        });
        assert!(found.is_some(), "x {left}〜{right} の線");
        let Some((_, path)) = found else {
            continue;
        };
        // 色は白の不透明度 0.6、輪郭なし
        assert_eq!(
            path.fill,
            Color32::from_rgba_unmultiplied(255, 255, 255, 153)
        );
        assert_eq!(path.stroke, PathStroke::from(Stroke::NONE));
        // 上の 2 頂点の x が本体の左右の端に等しい。 下の 2 頂点は、本体の中 (幅 1 px では端に乗る)
        let points: Vec<Pos2> = path.points.iter().map(|point| *point - origin).collect();
        assert!(
            near(points[0].x, left) && near(points[1].x, right),
            "x {left}〜{right}: {points:?}"
        );
        assert!(
            points[2].x <= right + 1e-3 && points[3].x >= left - 1e-3 && points[3].x <= points[2].x,
            "x {left}〜{right}: 下の頂点が本体の中にある: {points:?}"
        );
        if right - left < 2.0 {
            assert!(
                near(points[2].x, right) && near(points[3].x, left),
                "幅 1 px は 4 点とも本体の端: {points:?}"
            );
        }
    }
}

#[test]
fn l6_order_fill_line_outline_curve_selected_and_not() {
    // 識別子 1 (1 px の輪郭)・2 (破線)・4 (無音の灰色) は選ばず、識別子 3 (信頼度 0.5) を選ぶ。
    // さらに、別の場面で識別子 1・2・4 を選んで (青い枠)、同じ順を確かめる
    for (label, selected) in [
        ("l6-unselected", &[3u64][..]),
        ("l6-selected", &[1, 2, 4][..]),
    ] {
        let fixture = styles_fixture_selecting(label, selected);
        let area = fixture.vocal_area();
        let origin = area.min.to_vec2();
        let shapes = fixture.clipped_shapes();
        let curve = shapes.iter().position(|(_, shape)| {
            matches!(shape, Shape::Path(path) if path.stroke.color == ColorMode::Solid(CURVE))
        });
        assert!(curve.is_some(), "{label}: ピッチカーブがある");
        let Some(curve) = curve else {
            continue;
        };
        for (id, left, right) in STYLE_SPANS {
            let in_x = |x: f32| near(x - area.left(), left);
            let fill_color = match id {
                2 => weak_note_fill(),
                4 => muted_fill(),
                _ => note_fill(),
            };
            let fill = shapes.iter().position(|(_, shape)| {
                matches!(shape, Shape::Rect(rect)
                    if rect.fill == fill_color && rect.stroke == Stroke::NONE && in_x(rect.rect.left()))
            });
            let line = shapes.iter().position(|(_, shape)| {
                matches!(shape, Shape::Path(path)
                    if path.fill == line_color() && path.points.iter().any(|point| in_x(point.x)))
            });
            // 輪郭: 選んだ音符は青い枠、無音は灰色、信頼度の低い音符は破線 (最初の線分)、それ以外は 1 px の橙
            let outline = shapes.iter().position(|(_, shape)| match shape {
                Shape::Rect(rect) => {
                    rect.fill == Color32::TRANSPARENT
                        && in_x(rect.rect.left())
                        && [
                            Stroke::new(2.0, SELECTED_BLUE),
                            Stroke::new(1.0, MUTED_GRAY),
                            Stroke::new(1.0, NOTE_ORANGE),
                        ]
                        .contains(&rect.stroke)
                }
                Shape::LineSegment { points, stroke } => {
                    *stroke == Stroke::new(1.0, NOTE_ORANGE)
                        && is_in_body_x_and_y(points, origin, left, right)
                }
                _ => false,
            });
            assert!(
                fill.is_some() && line.is_some() && outline.is_some(),
                "{label} 識別子 {id}: 塗り {fill:?}、線 {line:?}、輪郭 {outline:?}"
            );
            assert!(
                fill < line && line < outline && outline < Some(curve),
                "{label} 識別子 {id}: 塗り {fill:?} < 線 {line:?} < 輪郭 {outline:?} < カーブ {curve}"
            );
        }
    }
}

/// 中心 (セント) の音符の本体の上端が、右の領域の上端から `body_top` px になる中心 (セント)。 縦の表示位置 880 px、
/// 19 px/半音で、(10850 − c) ÷ 100 × 19 − 880 = `body_top` + 8 から求めた。
fn center_with_body_top_at(body_top: f64) -> f64 {
    let center_y = body_top + 8.0;
    10850.0 - (center_y + 880.0) / 19.0 * 100.0
}

#[test]
fn l7_line_hidden_exactly_at_the_note_area_edges() {
    let mut fixture = Fixture::vocal_fixture("l7-edges");
    let area = fixture.vocal_area();
    assert!(
        near(area.height(), 267.5),
        "音符の領域の高さ {}",
        area.height()
    );
    // (選んでいるか, 本体の上端の y (右の領域の上端から), 線の (上端, 下端) の y。 描かれないなら `None`, 場面)。
    // 本体は上端から 16 px で、線は、画素の境に丸めた本体の下端 B から、選んでいない音符は B − 3〜B − 1、選んだ音符は
    // B − 4〜B − 2。 B は x.5 を大きいほうへ丸める (領域の左上は整数の位置で、表示倍率は 1.0)。 丸めた線の端は整数で、
    // 領域の端 (下端は y 267.5、上端は y 0) と比べる。 本体の上端が x.5 の場面は、丸めの向きも確かめる。
    // 欄の側 (領域の下端) のちょうど接する場面は、表示倍率 1.0 では作れないので、表示倍率 2.0 のテスト
    // (`l7_line_touching_the_bottom_of_the_note_area_is_hidden_at_pixels_per_point_2`) で確かめる
    #[allow(clippy::type_complexity)]
    let cases: [(bool, f64, Option<(f32, f32)>, &str); 16] = [
        // 欄の上端の側 (音符の領域の下端は y 267.5)。 選んでいない音符: B = 270 で線の上端 y 267 (0.5 px かかる)
        (
            false,
            254.0,
            Some((267.0, 269.0)),
            "選んでいない: 線が領域の下端に 0.5 px かかる (B 270)",
        ),
        (
            false,
            253.5,
            Some((267.0, 269.0)),
            "選んでいない: 本体の上端 x.5 (B 269.5 → 270) で線が 0.5 px かかる",
        ),
        // B = 271 で線の上端 y 268 (領域の下端の外 = 欄の中)
        (
            false,
            255.0,
            None,
            "選んでいない: 線の上端が領域の下端の外 (B 271)",
        ),
        (
            false,
            254.5,
            None,
            "選んでいない: 本体の上端 x.5 (B 270.5 → 271) で線が領域の外",
        ),
        // 選んだ音符: B = 271 で線の上端 y 267 (0.5 px かかる)、B = 272 で線の上端 y 268
        (
            true,
            255.0,
            Some((267.0, 269.0)),
            "選んだ: 線が領域の下端に 0.5 px かかる (B 271)",
        ),
        (
            true,
            254.5,
            Some((267.0, 269.0)),
            "選んだ: 本体の上端 x.5 (B 270.5 → 271) で線が 0.5 px かかる",
        ),
        (
            true,
            256.0,
            None,
            "選んだ: 線の上端が領域の下端の外 (B 272)",
        ),
        (
            true,
            255.5,
            None,
            "選んだ: 本体の上端 x.5 (B 271.5 → 272) で線が領域の外",
        ),
        // 音符の領域の上端の側 (y 0)。 選んでいない音符: B = 1 で線の下端 y 0 (ちょうど接する)、B = 2 で線の下端 y 1
        (
            false,
            -15.0,
            None,
            "選んでいない: 線の下端が領域の上端にちょうど接する (B 1)",
        ),
        (
            false,
            -15.5,
            None,
            "選んでいない: 本体の上端 x.5 (B 0.5 → 1) で線の下端がちょうど接する",
        ),
        (
            false,
            -14.0,
            Some((-1.0, 1.0)),
            "選んでいない: 線が領域の上端に 1 px かかる (B 2)",
        ),
        (
            false,
            -14.5,
            Some((-1.0, 1.0)),
            "選んでいない: 本体の上端 x.5 (B 1.5 → 2) で線が 1 px かかる",
        ),
        // 選んだ音符: B = 2 で線の下端 y 0 (ちょうど接する)、B = 3 で線の下端 y 1
        (
            true,
            -14.0,
            None,
            "選んだ: 線の下端が領域の上端にちょうど接する (B 2)",
        ),
        (
            true,
            -14.5,
            None,
            "選んだ: 本体の上端 x.5 (B 1.5 → 2) で線の下端がちょうど接する",
        ),
        (
            true,
            -13.0,
            Some((-1.0, 1.0)),
            "選んだ: 線が領域の上端に 1 px かかる (B 3)",
        ),
        (
            true,
            -13.5,
            Some((-1.0, 1.0)),
            "選んだ: 本体の上端 x.5 (B 2.5 → 3) で線が 1 px かかる",
        ),
    ];
    for (selected, body_top, expected, what) in cases {
        let mut manual = note(1, 48000, 48000, 6000.0, 1.0);
        manual.center.manual = Some(Cents(center_with_body_top_at(body_top)));
        fixture.install_analysis(vec![manual], None);
        select_notes(&mut fixture, if selected { &[1] } else { &[] });

        // 本体の塗りは、線が描かれなくても描かれる
        let fills = fixture
            .rect_shapes()
            .into_iter()
            .filter(|shape| shape.fill == note_fill() && shape.stroke == Stroke::NONE)
            .count();
        assert_eq!(fills, 1, "{what}: 本体の塗りは描かれる");

        let shapes = fixture.line_shapes();
        assert_eq!(shapes.len(), usize::from(expected.is_some()), "{what}");
        if let (Some((top, bottom)), Some(polygon)) =
            (expected, fixture.line_polygons().into_iter().next())
        {
            assert_line_y(&polygon, top, bottom, what);
            let (clip, _) = &shapes[0];
            assert!(rect_near(*clip, area), "{what}: 切る範囲 {clip:?}");
        }
    }
}

#[test]
fn l8_line_stays_inside_the_rounded_corners() {
    // 角の丸みは 3 px。 本体 x 100〜200・y 33.5〜49.5 (丸めて y 34〜50) の左下の角の円は中心 (103, 47)、右下は (197, 47)
    for (label, selected) in [("l8-unselected", &[][..]), ("l8-selected", &[1u64][..])] {
        let fixture = styles_fixture_selecting(label, selected);
        let polygon = fixture.line_polygon_at(100.0, 200.0);
        assert!(polygon.is_some(), "{label}: {:?}", fixture.line_polygons());
        let Some(polygon) = polygon else {
            continue;
        };
        let (left_center, right_center, radius) =
            (Pos2::new(103.0, 47.0), Pos2::new(197.0, 47.0), 3.0);
        // 下の 2 頂点は、角の円の内側。 本体の端より内側にある
        assert!(
            polygon[3].distance(left_center) <= radius + 1e-4 && polygon[3].x > 100.0,
            "{label}: 左下の頂点 {:?}",
            polygon[3]
        );
        assert!(
            polygon[2].distance(right_center) <= radius + 1e-4 && polygon[2].x < 200.0,
            "{label}: 右下の頂点 {:?}",
            polygon[2]
        );
        // 上の 2 頂点は本体の左右の端に等しい。 角の円の中心の高さ (y 47) か、それより上 (本体の辺が直線の部分) にある
        assert!(
            near(polygon[0].x, 100.0) && near(polygon[1].x, 200.0),
            "{label}: {polygon:?}"
        );
        assert!(
            polygon[0].y <= left_center.y + 1e-4 && polygon[1].y <= right_center.y + 1e-4,
            "{label}: 上の頂点が角の弧の範囲にある: {polygon:?}"
        );
    }
}

#[test]
fn l9_line_is_aligned_to_the_pixel_boundaries_of_the_rounded_body() {
    // 本体の下端 (y 49.5) と、左右の端 (x 300.5・350.5) が x.5 になる場面。 egui は本体の塗りと輪郭を画素の境に丸める
    // ので、線は丸めた本体を基準にする (半分は大きいほうへ丸まる)。 表示倍率 1.0 で、領域の左上は整数の位置にある
    let mut half_x = note(2, 144_240, 24000, 6000.0, 1.0);
    half_x.center.manual = Some(Cents(6000.0));
    let mut whole_x = note(1, 48000, 48000, 6000.0, 1.0);
    whole_x.center.manual = Some(Cents(6000.0));
    for selected in [false, true] {
        let mut fixture = Fixture::vocal_fixture("l9-round");
        fixture.install_analysis(vec![whole_x.clone(), half_x.clone()], None);
        select_notes(&mut fixture, if selected { &[1, 2] } else { &[] });
        let area = fixture.vocal_area();
        assert_eq!(fixture.harness.ctx.pixels_per_point(), 1.0);
        assert_eq!(area.min.x.fract(), 0.0, "領域の左上の x は整数");
        assert_eq!(area.min.y.fract(), 0.0, "領域の左上の y は整数");

        // 丸めた本体の下端は y 50 (49.5 の半分は大きいほうへ)。 線の下端はそこから 1 px (選んだら 2 px) 上の整数
        let (top, bottom) = if selected { (46.0, 48.0) } else { (47.0, 49.0) };
        let polygons = fixture.line_polygons();
        assert_eq!(polygons.len(), 2, "{polygons:?}");
        // 本体 x 300.5〜350.5 は、x 301〜351 に丸まる。 本体 x 100〜200 は丸めても変わらない
        for (left, right) in [(301.0, 351.0), (100.0, 200.0)] {
            let polygon = fixture.line_polygon_at(left, right);
            assert!(polygon.is_some(), "x {left}〜{right}: {polygons:?}");
            if let Some(polygon) = polygon {
                assert_line_y(&polygon, top, bottom, &format!("選択 {selected}"));
                assert!(
                    near(polygon[0].x, left) && near(polygon[1].x, right),
                    "上の頂点が丸めた本体の左右の端: {polygon:?}"
                );
            }
        }
    }
}

#[test]
fn l7_line_touching_the_bottom_of_the_note_area_is_hidden_at_pixels_per_point_2() {
    // 表示倍率 1.0 では、線の端が整数に丸まり、領域の下端 (x.5) にちょうど置けない。 表示倍率 2.0 で、領域の下端が
    // 0.5 px 刻みの画素の境 (y 715) に乗る高さのウィンドウにする。 位置は、画面の座標 (領域の上端は y 568.75)
    let mut fixture = Fixture::vocal_fixture("l7-ppp2");
    fixture.harness.ctx.set_pixels_per_point(2.0);
    // 表示倍率を変えたあとの配置は、画面の大きさを 2 回入れて落ち着かせる (1 回目では領域の大きさが変わらない)
    for _ in 0..2 {
        fixture.harness.set_size(egui::vec2(1400.0, 800.0));
        fixture.harness.run();
    }
    // 領域の位置の literal は、下段の中身が 203.25 px の配置 (直す前の書体で、表示倍率を変えた直後の低い画面の列の高さから
    // 上段の 120 px を引いた下段 231.25 px の、見出しの行 28 px より下)。 下段は、それに今の見出しの行の 34 px を足した値
    fixture.prepare_lower_height(237.25);
    // 領域の下端はステータス表示の行の高さ (書体で変わる) で決まるので、その分だけウィンドウの高さを変える
    let height = 800.0 + 715.0 - fixture.vocal_area().bottom();
    for _ in 0..2 {
        fixture.harness.set_size(egui::vec2(1400.0, height));
        fixture.harness.run();
    }
    fixture.prepare_lower_height(237.25);
    let area = fixture.vocal_area();
    assert_eq!(fixture.harness.ctx.pixels_per_point(), 2.0);
    assert!(
        near(area.top(), 568.75) && near(area.bottom(), 715.0),
        "領域 {area:?}"
    );

    // (選んでいるか, 本体の上端の画面の y, 線の (上端, 下端) の画面の y。 描かれないなら `None`, 場面)。 本体は上端から 16 px。
    // 本体の下端 B は 0.5 px 刻みに丸まり、線は選んでいない音符で B − 3〜B − 1、選んだ音符で B − 4〜B − 2
    #[allow(clippy::type_complexity)]
    let cases: [(bool, f64, Option<(f32, f32)>, &str); 4] = [
        (
            false,
            702.0,
            None,
            "選んでいない: 線の上端が領域の下端 (y 715) にちょうど接する (B 718)",
        ),
        (
            false,
            701.5,
            Some((714.5, 716.5)),
            "選んでいない: 線が領域の下端に 0.5 px かかる (B 717.5)",
        ),
        (
            true,
            703.0,
            None,
            "選んだ: 線の上端が領域の下端にちょうど接する (B 719)",
        ),
        (
            true,
            702.5,
            Some((714.5, 716.5)),
            "選んだ: 線が領域の下端に 0.5 px かかる (B 718.5)",
        ),
    ];
    for (selected, body_top, expected, what) in cases {
        let mut manual = note(1, 48000, 48000, 6000.0, 1.0);
        manual.center.manual = Some(Cents(center_with_body_top_at(
            body_top - f64::from(area.top()),
        )));
        fixture.install_analysis(vec![manual], None);
        select_notes(&mut fixture, if selected { &[1] } else { &[] });

        // 本体の塗りは、線が描かれなくても描かれる
        let fills = fixture
            .rect_shapes()
            .into_iter()
            .filter(|shape| shape.fill == note_fill() && shape.stroke == Stroke::NONE)
            .count();
        assert_eq!(fills, 1, "{what}: 本体の塗りは描かれる");

        let shapes = fixture.line_shapes();
        assert_eq!(
            shapes.len(),
            usize::from(expected.is_some()),
            "{what}: {shapes:?}"
        );
        if let (Some((top, bottom)), Some((_, path))) = (expected, shapes.first()) {
            assert_line_y(&path.points, top, bottom, what);
        }
    }
}

// ---- BL3 (f063 から移した): 補正だけの音符には手で直した線がない ----

/// 識別子 1、x 100〜200、base 6000 セントで `auto` が 6100 セントの音符 (信頼度 1.0)。
fn auto_only_note() -> vox_core::Note {
    let mut auto_only = note(1, 48000, 48000, 6000.0, 1.0);
    auto_only.center.auto = Some(Cents(6100.0));
    auto_only
}

#[test]
fn bl3_auto_only_note_has_no_manual_mark_until_manual_is_added() {
    let mut fixture = Fixture::vocal_fixture("bl3");
    fixture.install_analysis(
        vec![auto_only_note()],
        Some(frames_with_loudness(|_| -30.0)),
    );
    // auto だけ: 手で直した線がない
    assert_eq!(fixture.line_rects(), Vec::<Rect>::new());

    // 同じ音符に manual を加えた版を入れる: 手で直した線が出る
    let mut with_manual = auto_only_note();
    with_manual.center.manual = Some(Cents(6100.0));
    fixture.install_analysis(vec![with_manual], Some(frames_with_loudness(|_| -30.0)));
    let rects = fixture.line_rects();
    assert_eq!(rects.len(), 1, "{rects:?}");
    assert!(near(rects[0].left(), 100.0), "{rects:?}");
}

#[test]
fn bl3_applying_a_manual_pitch_edit_adds_the_mark() {
    // 画面の操作に近い経路 (コマンド) でも同じ: auto の音符に手で音高を直すと、手で直した線が出る
    let mut fixture = Fixture::vocal_fixture("bl3-command");
    fixture.install_analysis(
        vec![auto_only_note()],
        Some(frames_with_loudness(|_| -30.0)),
    );
    assert_eq!(fixture.line_rects(), Vec::<Rect>::new());
    let track = fixture.track_id(0);
    let applied = fixture.session_mut().apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(1), Cents(6200.0))],
    });
    assert!(applied, "音高を手で直せた");
    fixture.harness.run();
    assert_eq!(fixture.line_rects().len(), 1);
}

// ---- 手の対応の行だけを持つ音符 (#502 の T4) ----

#[test]
fn t4_a_note_with_only_a_hand_match_has_no_manual_mark() {
    let mut fixture = Fixture::vocal_fixture("hand-match-mark");
    // 手の対応は、使うお手本がないと決められない
    let path = fixture.tmp.write("reference.wav", &silent_wav(10, &[]));
    fixture.start_load("オリジナルボーカル", &path);
    fixture.wait_jobs_and_reopen();
    // 識別子 1 は x 100〜200、2 は x 300〜350、3 は x 400〜500。 3 だけを手で直している
    let mut edited = note(3, 192_000, 48000, 6000.0, 1.0);
    edited.center.manual = Some(Cents(6000.0));
    let notes = vec![
        note(1, 48000, 48000, 6000.0, 1.0),
        note(2, 144_000, 24000, 6000.0, 1.0),
        edited,
    ];
    fixture.install_analysis(notes, Some(frames_with_loudness(|_| -30.0)));
    fixture.install_analysis_on(
        1,
        vec![note(1, 48000, 48000, 6000.0, 1.0)],
        Some(frames_with_loudness(|_| -30.0)),
    );

    // 1 は相手のある行、2 は「対応させない」の行
    let track = fixture.track_id(0);
    for (id, target) in [
        (1, NoteMatchTarget::Partners(vec![NoteId(1)])),
        (2, NoteMatchTarget::Unmatched),
    ] {
        let applied = fixture.session_mut().apply(Command::SetNoteMatches {
            track,
            notes: vec![NoteId(id)],
            target,
        });
        assert!(applied, "手の対応を決められた: {id}");
    }
    fixture.harness.run();
    assert_eq!(fixture.track_at(0).note_matches.rows().len(), 2, "前提");

    let lines = fixture.line_rects();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(fixture.line_at(400.0, 500.0).is_some(), "{lines:?}");
    for (x, expected) in [
        (150.0, "元の高さ C4"),
        (325.0, "元の高さ C4"),
        (450.0, "元の高さ C4 → C4\n手で直した音符"),
    ] {
        assert_eq!(fixture.hover_texts_at(x, 41.5), [expected], "x {x}");
    }
}
