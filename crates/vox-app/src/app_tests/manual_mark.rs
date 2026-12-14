//! f056 (手で直した印) の画面のテスト (feature doc の `### 手で直した印`、検証項目 DG4 と、実装計画の Review Focus 4)。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音)。 1 px = 480 サンプル。 位置は右の領域の左上から測った px で書く。 中心 6000 セントの音符の本体は
//! y 33.5〜49.5。
//!
//! 印は、手で直した音符 (`Note::has_manual_edit` が真) の本体の左上の、白 (`#FFFFFF`) の直角三角形。 頂点は
//! `(left+2, top+2)`、`(left+2+L, top+2)`、`(left+2, top+2+L)`。 `L = min(7, 本体の幅 − 4)` で、`L < 2` なら描かない。

use egui::epaint::{PathShape, PathStroke};
use egui::{Rect, Stroke, StrokeKind};
use vox_core::{
    Cents, Command, FrameCount, NoteId, NoteScaleKind, OutputSpan, SourceFrame, TrackFrame,
};

use super::note_selection::at;
use super::vocal_editor::{near, note, note_fill, note_rects};
use super::*;

const WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
const MODULATION_LABEL: &str = "揺れ";
const RESET_LABEL: &str = "音高を元に戻す";
const SELECTED_BLUE: Color32 = Color32::from_rgb(0x5B, 0xB8, 0xFF);
const MUTED_GRAY: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
const NOTE_ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
/// 音符 A の本体の中心 (右の領域の左上から)。
const A_BODY: (f32, f32) = (150.0, 41.5);

impl Fixture {
    /// 印 (白で塗った 3 点の `Shape::Path`) を、描いた順に返す。 ピッチカーブの `PathShape` (線だけで塗りはない) とは、
    /// 塗りの色と点の数で区別する。
    fn mark_paths(&self) -> Vec<PathShape> {
        self.path_shapes()
            .into_iter()
            .filter(|path| path.fill == WHITE && path.points.len() == 3)
            .collect()
    }

    /// 印の頂点を、右の領域の左上から測った (x, y) の 3 点にしたもの。
    fn mark_vertices(&self) -> Vec<[(f32, f32); 3]> {
        let area = self.vocal_area();
        self.mark_paths()
            .iter()
            .map(|path| {
                let point = |index: usize| {
                    (
                        path.points[index].x - area.left(),
                        path.points[index].y - area.top(),
                    )
                };
                [point(0), point(1), point(2)]
            })
            .collect()
    }

    /// `pos` を右クリックして (押して離す)、落ち着くまで描く。
    fn right_click_at(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
        self.harness.run();
    }
}

/// 頂点が `left`・`top` (本体の左上) から `size` の直角三角形か。
fn is_mark_at(vertices: &[(f32, f32); 3], left: f32, top: f32, size: f32) -> bool {
    let [first, second, third] = vertices;
    near(first.0, left + 2.0)
        && near(first.1, top + 2.0)
        && near(second.0, left + 2.0 + size)
        && near(second.1, top + 2.0)
        && near(third.0, left + 2.0)
        && near(third.1, top + 2.0 + size)
}

/// 元音源の `start_px` (px) から `width_px` (px) までの、中心 6000 セントの音符。
fn note_at_px(id: u64, start_px: u64, width_px: u64) -> vox_core::Note {
    note(id, (start_px * 480) as i64, width_px * 480, 6000.0, 1.0)
}

// ---- DG4: 手で直した音符だけに印がある ----

#[test]
fn dg4_only_manually_edited_notes_have_the_mark() {
    // 10 個の音符。 x は 50 + 90 × (識別子 − 1)、幅 50 px (識別子 10 だけ長さの手動値で 25 px)。 本体は y 33.5〜49.5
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
    let mut fixture = Fixture::vocal_fixture("dg4-each");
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

    // 手で直していない音符 (識別子 1) に印がない。 ほかの 9 つには左の x の順に 1 つずつ
    let marks = fixture.mark_vertices();
    assert_eq!(marks.len(), 9, "{marks:?}");
    let expected_left = |id: u64| -> f32 {
        match id {
            9 => 50.0 + 90.0 * 8.0 + 10.0,
            _ => 50.0 + 90.0 * (id as f32 - 1.0),
        }
    };
    let mut lefts = marks.iter().map(|mark| mark[0].0 - 2.0).collect::<Vec<_>>();
    lefts.sort_by(f32::total_cmp);
    for (id, mark) in (2..=10u64).zip(&marks) {
        // 本体の幅 50 px (識別子 10 は 25 px) なので、L は 7 (25 px のときも min(7, 21) = 7)
        assert!(
            is_mark_at(mark, expected_left(id), 33.5, 7.0),
            "識別子 {id} の印 {mark:?}"
        );
    }
    assert!(
        lefts.iter().all(|left| !near(*left, 50.0)),
        "手で直していない音符 (x 50) に印がない: {lefts:?}"
    );
}

#[test]
fn dg4_the_mark_is_seen_together_with_other_styles() {
    // 信頼度の低い音符 (識別子 1。 x 100〜200。 破線)、選んだ音符 (識別子 2。 x 300〜350)、無音の音符 (識別子 3。
    // x 500〜550。 灰色の塗り)。 3 つとも手で直している (中心音高の手動値)
    let mut weak = note(1, 48000, 48000, 6000.0, 0.4);
    weak.center.manual = Some(Cents(6000.0));
    let mut selected = note(2, 144_000, 24000, 6000.0, 1.0);
    selected.center.manual = Some(Cents(6000.0));
    let mut muted = note(3, 240_000, 24000, 6000.0, 1.0);
    muted.muted = true;
    let mut fixture = Fixture::vocal_fixture("dg4-styles");
    fixture.install_analysis(vec![weak, selected, muted], None);
    let track = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(2)));
    let area = fixture.vocal_area();

    // 3 つの印
    let marks = fixture.mark_vertices();
    assert_eq!(marks.len(), 3, "{marks:?}");
    assert!(is_mark_at(&marks[0], 100.0, 33.5, 7.0), "{:?}", marks[0]);
    assert!(is_mark_at(&marks[1], 300.0, 33.5, 7.0), "{:?}", marks[1]);
    assert!(is_mark_at(&marks[2], 500.0, 33.5, 7.0), "{:?}", marks[2]);

    // 信頼度の低い音符: 薄い塗りと破線の輪郭が、印と同時にある
    let weak_fill = Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, 51);
    let weak_bodies = note_rects(&fixture, weak_fill);
    assert_eq!(weak_bodies.len(), 1);
    assert!(near(weak_bodies[0].rect.left() - area.left(), 100.0));
    assert_eq!(weak_bodies[0].stroke, Stroke::NONE);
    let dashes: Vec<usize> = fixture
        .shapes()
        .iter()
        .enumerate()
        .filter_map(|(index, shape)| match shape {
            Shape::LineSegment { points, stroke }
                if *stroke == Stroke::new(1.0, NOTE_ORANGE)
                    && points[0].x - area.left() >= 100.0 - 1e-3
                    && points[1].x - area.left() <= 200.0 + 1e-3 =>
            {
                Some(index)
            }
            _ => None,
        })
        .collect();
    assert!(!dashes.is_empty(), "破線の輪郭がある");

    // 選んだ音符: 通常の塗りと 2 px の選択色の輪郭。 印は輪郭 (内側 2 px) の内側に収まる
    let selected_bodies = note_rects(&fixture, note_fill());
    assert_eq!(selected_bodies.len(), 1);
    assert_eq!(selected_bodies[0].stroke, Stroke::new(2.0, SELECTED_BLUE));
    assert_eq!(selected_bodies[0].stroke_kind, StrokeKind::Inside);
    let inner = selected_bodies[0].rect.shrink(2.0);
    let mark = &marks[1];
    assert!(
        mark.iter().all(|(x, y)| {
            *x >= inner.left() - area.left() - 1e-3 && *y >= inner.top() - area.top() - 1e-3
        }),
        "印は選択の輪郭の内側にある: {mark:?} と {inner:?}"
    );

    // 無音の音符: 灰色の塗りと灰色の輪郭
    let muted_fill = Color32::from_rgba_unmultiplied(0x8A, 0x8A, 0x8A, 89);
    let muted_bodies = note_rects(&fixture, muted_fill);
    assert_eq!(muted_bodies.len(), 1);
    assert_eq!(muted_bodies[0].stroke, Stroke::new(1.0, MUTED_GRAY));

    // 印は本体と輪郭のあとに描く
    let shapes = fixture.shapes();
    let first_mark = shapes.iter().position(
        |shape| matches!(shape, Shape::Path(path) if path.fill == WHITE && path.points.len() == 3),
    );
    let last_body = shapes.iter().rposition(|shape| match shape {
        Shape::Rect(rect) => [weak_fill, note_fill(), muted_fill].contains(&rect.fill),
        _ => false,
    });
    let last_dash = dashes.last().copied();
    assert!(first_mark.is_some() && last_body.is_some());
    assert!(
        first_mark > last_body && first_mark > last_dash,
        "印 {first_mark:?} は本体 {last_body:?} と破線 {last_dash:?} のあと"
    );
}

#[test]
fn dg4_reverting_the_pitch_removes_the_mark() {
    let mut fixture = Fixture::vocal_fixture("dg4-revert");
    assert!(fixture.mark_paths().is_empty(), "手で直す前は印がない");

    // 音符 A を 1 半音 (19 px) 上へ動かす。 本体は y 14.5〜30.5
    fixture.drag(
        at(&fixture, A_BODY.0, A_BODY.1),
        at(&fixture, A_BODY.0, 22.5),
    );
    let marks = fixture.mark_vertices();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert!(is_mark_at(&marks[0], 100.0, 14.5, 7.0), "{:?}", marks[0]);

    // 音符のメニューの「音高を元に戻す」で、印が消える
    fixture.right_click_at(at(&fixture, 150.0, 22.5));
    let item = fixture.menu_item(RESET_LABEL);
    assert!(item.is_some(), "「{RESET_LABEL}」の項目がある");
    if let Some(item) = item {
        item.click();
    }
    fixture.harness.run();
    assert!(fixture.mark_paths().is_empty(), "元に戻すと印が消える");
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
fn dg4_setting_the_scale_back_to_100_removes_the_mark() {
    let mut fixture = Fixture::scale_fixture("dg4-scale", &[]);
    fixture.select_notes_for_scale(&[1], Some(1));
    assert!(fixture.mark_paths().is_empty(), "手で直す前は印がない");

    for (percent, expected, marked) in [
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
        let marks = fixture.mark_vertices();
        assert_eq!(marks.len(), usize::from(marked), "{percent}%: {marks:?}");
        if marked {
            assert!(is_mark_at(&marks[0], 100.0, 33.5, 7.0), "{:?}", marks[0]);
        }
    }
}

#[test]
fn dg4_a_narrow_note_has_no_mark() {
    // 幅 12・11・10・6・5・1 px の音符 (識別子 1〜6。 x は 100 ずつ。 どれも手動の中心音高を持つ)。
    // L = min(7, 幅 − 4): 12 → 7、11 → 7 (7 の境)、10 → 6、6 → 2 (描く最小)、5 → 1 (描かない)、1 → −3 (描かない)
    let widths = [12u64, 11, 10, 6, 5, 1];
    let notes = widths
        .iter()
        .enumerate()
        .map(|(index, width)| {
            let mut narrow = note_at_px(index as u64 + 1, 100 * (index as u64 + 1), *width);
            narrow.center.manual = Some(Cents(6000.0));
            narrow
        })
        .collect();
    let mut fixture = Fixture::vocal_fixture("dg4-narrow");
    fixture.install_analysis(notes, None);

    let marks = fixture.mark_vertices();
    assert_eq!(marks.len(), 4, "幅 6 px までは描く: {marks:?}");
    for (mark, (left, size)) in
        marks
            .iter()
            .zip([(100.0, 7.0), (200.0, 7.0), (300.0, 6.0), (400.0, 2.0)])
    {
        assert!(is_mark_at(mark, left, 33.5, size), "x {left}: {mark:?}");
    }
    // 幅 5 px・1 px の音符の本体は描かれている (印だけがない)
    let area = fixture.vocal_area();
    let bodies: Vec<Rect> = note_rects(&fixture, note_fill())
        .iter()
        .map(|shape| shape.rect)
        .collect();
    assert_eq!(bodies.len(), 6, "{bodies:?}");
    assert!(
        bodies
            .iter()
            .any(|rect| near(rect.left() - area.left(), 500.0) && near(rect.width(), 5.0))
    );
}

#[test]
fn dg4_the_mark_is_a_closed_triangle_without_an_outline() {
    let mut manual = note_at_px(1, 100, 50);
    manual.center.manual = Some(Cents(6000.0));
    let mut fixture = Fixture::vocal_fixture("dg4-shape");
    fixture.install_analysis(vec![manual], None);
    let paths = fixture.mark_paths();
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(paths[0].stroke, PathStroke::NONE, "印に輪郭はない");
    assert!(paths[0].closed, "印は閉じた図形");
    assert_eq!(paths[0].fill, WHITE);
}

/// 印の頂点 (右の領域の左上から測った px の (x, y) の 3 点)。
type MarkVertices = [(f32, f32); 3];

/// 本体が右の領域の左端から `left_samples` (出力のフレーム。 480 サンプル = 1 px)、幅 `width_samples` の、手で直した音符を
/// 1 つだけ置いたときの印の頂点 (右の領域の左上から測った px)。
fn mark_of_note_at(
    fixture: &mut Fixture,
    left_samples: i64,
    width_samples: u64,
) -> Vec<MarkVertices> {
    let mut manual = note(1, left_samples, width_samples, 6000.0, 1.0);
    manual.center.manual = Some(Cents(6000.0));
    fixture.install_analysis(vec![manual], None);
    fixture.mark_vertices()
}

#[test]
fn dg4_the_mark_is_placed_by_the_uncut_body_at_the_left_edge_of_the_area() {
    let mut fixture = Fixture::vocal_fixture("dg4-left-edge");
    // 本体の左端が領域の左端の 8 px 外 (音符の本体を切る位置の境) と、その 0.5 px 内側。 本体は y 33.5〜。
    // 印は切らない本体から求める: 左端 −8 → 頂点の x は −6、1。 左端 −8.5 → −6.5、0.5 (切った本体の −8 からではない)
    let cases: [(i64, u64, Option<MarkVertices>); 5] = [
        // 左端 −9 px: 印の右端が領域の左端に接するだけで、見える部分がない
        (-4320, 48000, None),
        // 左端 −8.5 px
        (
            -4080,
            48000,
            Some([(-6.5, 35.5), (0.5, 35.5), (-6.5, 42.5)]),
        ),
        // 左端 −8 px
        (
            -3840,
            48000,
            Some([(-6.0, 35.5), (1.0, 35.5), (-6.0, 42.5)]),
        ),
        // 左端 −8.25 px、幅 10.5 px: L = min(7, 10.5 − 4) = 6.5 (切った本体の幅 10.25 からの 6.25 ではない)
        (
            -3960,
            5040,
            Some([(-6.25, 35.5), (0.25, 35.5), (-6.25, 42.0)]),
        ),
        // 左端 −12 px: 本体は領域に入るが、印は領域の外
        (-5760, 48000, None),
    ];
    for (left, width, expected) in cases {
        let marks = mark_of_note_at(&mut fixture, left, width);
        let body = note_rects(&fixture, note_fill());
        assert_eq!(body.len(), 1, "本体は描かれる: 左端 {left} サンプル");
        match expected {
            None => assert!(
                marks.is_empty(),
                "左端 {left} サンプル: 印は描かない: {marks:?}"
            ),
            Some(vertices) => {
                assert_eq!(marks.len(), 1, "左端 {left} サンプル: {marks:?}");
                for (actual, expected) in marks[0].iter().zip(vertices) {
                    assert!(
                        near(actual.0, expected.0) && near(actual.1, expected.1),
                        "左端 {left} サンプル: 頂点 {actual:?} は {expected:?} のはず ({:?})",
                        marks[0]
                    );
                }
            }
        }
    }
}

#[test]
fn dg4_a_note_at_the_right_edge_of_the_area_has_no_mark_outside_it() {
    let mut fixture = Fixture::vocal_fixture("dg4-right-edge");
    let width = fixture.vocal_area().width();
    // 本体の左端が領域の右端の 1 px 内側 (整数 px) では、印の左端 (本体の左端 + 2 px) は領域の外
    let left_px = width.floor() as i64 - 1;
    let marks = mark_of_note_at(&mut fixture, left_px * 480, 48000);
    assert_eq!(note_rects(&fixture, note_fill()).len(), 1, "本体は描かれる");
    assert!(marks.is_empty(), "印は描かない: {marks:?}");
    // 本体の左端が領域の右端の 3 px 内側では、印の左端 (1 px 内側) は領域の中
    let marks = mark_of_note_at(&mut fixture, (left_px - 2) * 480, 48000);
    assert_eq!(marks.len(), 1, "{marks:?}");
}
