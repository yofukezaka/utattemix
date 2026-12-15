//! ほかの歌ってみたボーカルの半透明の音符のテスト。 f075 の検証項目 O1・O2 と R1
//! (feature doc `docs/superpowers/specs/2026-12-15-f075-other-vocal-overlay.md`)。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音、縦の表示位置 880 px)。 1 px = 480 サンプル。 位置は右の領域の左上から測った px で書く。
//! 中心 6000 セントの音符の本体は y 33.5〜49.5、中心 5900 セントの本体は y 52.5〜68.5。
//!
//! 半透明の音符は、塗り (輪郭なし) `#B4BCCC` の不透明度 56 と、その上に 1 px の輪郭 (`StrokeKind::Inside`) `#B4BCCC` の
//! 不透明度 110 の 2 つの `RectShape` (角の丸み 3)。 段の背景と無声区間の帯のあと、表示対象の音符より前に描く。

use egui::epaint::{ColorMode, PathShape, RectShape};
use egui::{CornerRadius, Rect, Stroke, StrokeKind};
use vox_core::{AutoPitchRecord, Cents, Command, FrameOffset, NoteId, TrackRole};

use super::vocal_editor::{
    RATE, SCROLL_NOTCHES, frames_with_loudness, near, note, note_a, note_fill, rect_near,
    weak_note_fill,
};
use super::*;

/// 半透明の音符の塗り (`#B4BCCC` の不透明度 56)。
fn overlay_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0xB4, 0xBC, 0xCC, 56)
}

/// 半透明の音符の輪郭 (`#B4BCCC` の不透明度 110、太さ 1 px)。
fn overlay_outline() -> Stroke {
    Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xB4, 0xBC, 0xCC, 110))
}

const NOTE_ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const MUTED_GRAY: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);
const SELECTED_BLUE: Color32 = Color32::from_rgb(0x5B, 0xB8, 0xFF);
const CHECK_GREEN: Color32 = Color32::from_rgb(0x5F, 0xD3, 0x8D);
const CURVE: Color32 = Color32::from_rgb(0xFF, 0xE2, 0xC2);
const MANUAL_LINE: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 153);

/// 歌ってみたボーカルを `count` 本読み込み、表示幅 1000 px にそろえる。 解析結果はなし。
fn load_covers(label: &str, count: usize) -> Fixture {
    let mut fixture = Fixture::new(label);
    for index in 0..count {
        fixture.load_wav(&format!("cover{index}.wav"), RATE, RATE as usize * 10);
    }
    fixture.calibrate_default(Some(1000.0));
    fixture
}

/// 開始位置補正を `samples` にする。
fn set_offset(fixture: &mut Fixture, index: usize, samples: i64) {
    let track = fixture.track_id(index);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track,
        samples: FrameOffset(samples),
    }));
    fixture.harness.run();
}

/// 歌ってみたボーカルが 2 本の場面。 表示対象は先頭 (音符 A は 1.0〜2.0 秒、x 100〜200、中心 6000 セント)。 2 本目 (B) は
/// 解析結果を持ち、音符は 2.0〜3.0 秒に中心 5900 セントで、開始位置補正が 24000 (0.5 秒 = 50 px) なので x 250〜350、y 52.5〜68.5。
fn two_covers(label: &str) -> Fixture {
    let mut fixture = load_covers(label, 2);
    fixture.install_analysis_on(0, vec![note_a()], None);
    fixture.install_analysis_on(1, vec![note(11, 96000, 48000, 5900.0, 1.0)], None);
    set_offset(&mut fixture, 1, 24000);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

impl Fixture {
    /// 半透明の音符の塗りの四角を、描いた順に返す。
    fn overlay_fills(&self) -> Vec<RectShape> {
        self.rect_shapes()
            .into_iter()
            .filter(|shape| shape.fill == overlay_fill())
            .collect()
    }

    /// 半透明の音符の輪郭 (塗りのない四角) を、描いた順に返す。
    fn overlay_outlines(&self) -> Vec<RectShape> {
        self.rect_shapes()
            .into_iter()
            .filter(|shape| shape.fill == Color32::TRANSPARENT && shape.stroke == overlay_outline())
            .collect()
    }

    /// 半透明の音符の塗りの x の範囲を、右の領域の左端から測った px で返す。 描いた順。
    fn overlay_x_ranges(&self) -> Vec<(f32, f32)> {
        let left = self.vocal_area().left();
        self.overlay_fills()
            .iter()
            .map(|shape| (shape.rect.left() - left, shape.rect.right() - left))
            .collect()
    }

    /// 右の領域の左上から測った `[left, top, right, bottom]` の四角。
    fn area_rect(&self, left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        let origin = self.vocal_area().min;
        Rect::from_min_max(
            Pos2::new(origin.x + left, origin.y + top),
            Pos2::new(origin.x + right, origin.y + bottom),
        )
    }
}

// ---- O1: 位置と色 ----

#[test]
fn o1_other_cover_vocal_notes_are_drawn_translucent() {
    let fixture = two_covers("o1-basic");
    let fills = fixture.overlay_fills();
    assert_eq!(fills.len(), 1, "B の音符の塗りが 1 つ");
    let expected = fixture.area_rect(250.0, 52.5, 350.0, 68.5);
    assert!(
        rect_near(fills[0].rect, expected),
        "{:?} は {expected:?} のはず",
        fills[0].rect
    );
    assert_eq!(fills[0].corner_radius, CornerRadius::same(3));
    assert_eq!(fills[0].stroke, Stroke::NONE, "塗りには輪郭を付けない");

    let outlines = fixture.overlay_outlines();
    assert_eq!(outlines.len(), 1, "B の音符の輪郭が 1 つ");
    assert!(rect_near(outlines[0].rect, expected));
    assert_eq!(outlines[0].stroke, overlay_outline());
    assert_eq!(outlines[0].stroke_kind, StrokeKind::Inside);
    assert_eq!(outlines[0].corner_radius, CornerRadius::same(3));

    // 表示対象 (A) の音符は今までどおりの色と位置
    let a = super::vocal_editor::note_rects(&fixture, note_fill());
    assert_eq!(a.len(), 1);
    assert!(rect_near(
        a[0].rect,
        fixture.area_rect(100.0, 33.5, 200.0, 49.5)
    ));
}

#[test]
fn o1_an_overlay_uses_its_own_tracks_offset_and_not_the_targets() {
    let mut fixture = two_covers("o1-offset");
    assert_eq!(fixture.overlay_x_ranges(), vec![(250.0, 350.0)]);

    // B の開始位置補正の値が違うと、位置も違う (0 → 200〜300、−24000 → 150〜250)
    set_offset(&mut fixture, 1, 0);
    assert_eq!(fixture.overlay_x_ranges(), vec![(200.0, 300.0)]);
    set_offset(&mut fixture, 1, -24000);
    assert_eq!(fixture.overlay_x_ranges(), vec![(150.0, 250.0)]);
    set_offset(&mut fixture, 1, 24000);
    assert_eq!(fixture.overlay_x_ranges(), vec![(250.0, 350.0)]);

    // 表示対象 (A) の開始位置補正を変えても、B の位置は動かない (A は動く)
    set_offset(&mut fixture, 0, 48000);
    assert_eq!(fixture.overlay_x_ranges(), vec![(250.0, 350.0)]);
    let a = super::vocal_editor::note_rects(&fixture, note_fill());
    assert_eq!(a.len(), 1);
    assert!(rect_near(
        a[0].rect,
        fixture.area_rect(200.0, 33.5, 300.0, 49.5)
    ));
}

#[test]
fn o1_an_overlay_is_drawn_at_the_effective_center_pitch() {
    let mut fixture = load_covers("o1-center", 2);
    fixture.install_analysis_on(0, vec![note_a()], None);
    // 基準 5900 セント、自動 6000 セント、手で 6100 セント: 有効な値は手で直した 6100 セント (中心 y 22.5、本体は y 14.5〜30.5)
    let mut moved = note(11, 96000, 48000, 5900.0, 1.0);
    moved.center.auto = Some(Cents(6000.0));
    moved.center.manual = Some(Cents(6100.0));
    fixture.install_analysis_on(1, vec![moved], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let fills = fixture.overlay_fills();
    assert_eq!(fills.len(), 1);
    assert!(rect_near(
        fills[0].rect,
        fixture.area_rect(200.0, 14.5, 300.0, 30.5)
    ));
}

// ---- O1: 描かないトラック ----

#[test]
fn o1_a_hidden_track_is_not_drawn_from_the_next_frame_and_is_drawn_again_when_shown() {
    let mut fixture = two_covers("o1-hidden");
    let track = fixture.track_id(1);
    assert_eq!(fixture.overlay_fills().len(), 1);

    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: false,
    }));
    fixture.frame_with(vec![]);
    assert!(!fixture.track_at(1).visible);
    assert_eq!(fixture.overlay_fills().len(), 0, "非表示にした次のフレーム");
    assert_eq!(fixture.overlay_outlines().len(), 0);

    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: true,
    }));
    fixture.frame_with(vec![]);
    assert_eq!(fixture.overlay_fills().len(), 1, "表示に戻した次のフレーム");
    assert_eq!(fixture.overlay_outlines().len(), 1);
}

#[test]
fn o1_muted_and_soloed_tracks_are_still_drawn() {
    let mut fixture = two_covers("o1-mute");
    let track = fixture.track_id(1);
    assert!(
        fixture
            .session_mut()
            .apply(Command::SetMute { track, on: true })
    );
    fixture.harness.run();
    assert!(fixture.track_at(1).mute);
    assert_eq!(fixture.overlay_fills().len(), 1, "ミュートしても描く");
}

#[test]
fn o1_tracks_without_an_analysis_or_with_another_role_are_not_drawn() {
    let mut fixture = two_covers("o1-others");
    // 解析結果のない歌ってみたボーカル (3 本目)
    fixture.load_wav("cover2.wav", RATE, RATE as usize * 10);
    assert!(fixture.track_at(2).analysis.is_none());
    // カラオケ音源 (4 本目)。 解析結果を置いても描かない
    let path = fixture.tmp.write(
        "karaoke.wav",
        &vox_testkit::wav_pcm16(1, RATE, &vec![1000i16; RATE as usize * 10]),
    );
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs();
    assert_eq!(fixture.track_at(3).role, TrackRole::Karaoke);
    fixture.install_analysis_on(3, vec![note(21, 0, 48000, 6000.0, 1.0)], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(
        fixture.overlay_x_ranges(),
        vec![(250.0, 350.0)],
        "B だけ。 3 本目 (解析結果なし) と 4 本目 (カラオケ音源) は描かない"
    );
    assert_eq!(fixture.overlay_outlines().len(), 1);
}

#[test]
fn r1_a_single_cover_vocal_draws_no_overlay() {
    let mut fixture = load_covers("r1-single", 1);
    fixture.install_analysis(vec![note_a()], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(fixture.overlay_fills().len(), 0);
    assert_eq!(fixture.overlay_outlines().len(), 0);
    assert_eq!(
        super::vocal_editor::note_rects(&fixture, note_fill()).len(),
        1
    );
}

#[test]
fn r1_the_only_difference_from_a_hidden_track_is_the_overlay_fill_and_outline() {
    let mut fixture = two_covers("r1-diff");
    let track = fixture.track_id(1);
    let area = fixture.vocal_area();
    let in_area = |fixture: &Fixture| -> Vec<Shape> {
        fixture
            .clipped_shapes()
            .into_iter()
            .filter(|(clip, _)| *clip == area)
            .map(|(_, shape)| shape)
            .collect()
    };
    let shown = in_area(&fixture);
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: false,
    }));
    fixture.frame_with(vec![]);
    let hidden = in_area(&fixture);
    assert!(!hidden.is_empty());
    assert_eq!(shown.len(), hidden.len() + 2, "塗りと輪郭の 2 つだけ増える");
    let without_overlay: Vec<Shape> = shown
        .into_iter()
        .filter(|shape| {
            !matches!(shape, Shape::Rect(rect)
                if rect.fill == overlay_fill() || rect.stroke == overlay_outline())
        })
        .collect();
    assert_eq!(without_overlay, hidden, "ほかの図形の数と並びは同じ");
}

// ---- O1: ミキサー・表示対象なし ----

#[test]
fn o1_the_mixer_tab_and_no_cover_vocal_draw_nothing() {
    let mut fixture = two_covers("o1-mixer");
    assert_eq!(fixture.overlay_fills().len(), 1);
    fixture.click_button("ミキサー");
    assert_eq!(fixture.overlay_fills().len(), 0, "下段がミキサー");
    assert_eq!(fixture.overlay_outlines().len(), 0);

    // 歌ってみたボーカルがない (カラオケ音源だけ。 解析結果を置いても表示対象がないので描かない)
    let mut fixture = Fixture::new("o1-no-target");
    let path = fixture.tmp.write(
        "karaoke.wav",
        &vox_testkit::wav_pcm16(1, RATE, &vec![1000i16; RATE as usize * 10]),
    );
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs();
    fixture.calibrate_default(Some(1000.0));
    fixture.install_analysis_on(0, vec![note_a()], None);
    assert_eq!(fixture.overlay_fills().len(), 0);
    assert_eq!(fixture.overlay_outlines().len(), 0);
}

// ---- O2: 奥に描く・飾りを付けない ----

/// 描いた図形の中の、`predicate` を満たす最初の図形の位置。 なければ `usize::MAX`。
fn first_index(shapes: &[Shape], predicate: impl Fn(&Shape) -> bool) -> usize {
    shapes.iter().position(predicate).unwrap_or(usize::MAX)
}

/// 描いた図形の中の、`predicate` を満たす最後の図形の位置。 なければ `None`。
fn last_index(shapes: &[Shape], predicate: impl Fn(&Shape) -> bool) -> Option<usize> {
    shapes.iter().rposition(predicate)
}

#[test]
fn o2_overlays_are_behind_the_targets_notes() {
    // B の音符を A の音符 (x 100〜200、中心 6000 セント) と同じ位置に置く
    let mut fixture = load_covers("o2-order", 2);
    fixture.install_analysis_on(0, vec![note_a()], None);
    fixture.install_analysis_on(1, vec![note(11, 48000, 48000, 6000.0, 1.0)], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let shapes = fixture.shapes();
    let is_overlay = |shape: &Shape| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == overlay_fill() || rect.stroke == overlay_outline())
    };
    let overlay_count = shapes.iter().filter(|shape| is_overlay(shape)).count();
    assert_eq!(overlay_count, 2, "半透明の音符の塗りと輪郭");
    let overlay_last = last_index(&shapes, is_overlay).unwrap_or(usize::MAX);
    let a_fill = first_index(
        &shapes,
        |shape| matches!(shape, Shape::Rect(rect) if rect.fill == note_fill()),
    );
    let a_outline = first_index(&shapes, |shape| {
        matches!(shape, Shape::Rect(rect) if rect.fill == Color32::TRANSPARENT
            && rect.stroke == Stroke::new(1.0, NOTE_ORANGE))
    });
    assert!(a_fill < shapes.len(), "A の塗りがある");
    assert!(a_outline < shapes.len(), "A の輪郭がある");
    assert!(
        overlay_last < a_fill,
        "半透明の音符の図形はすべて A の塗りより前"
    );
    assert!(overlay_last < a_outline, "A の輪郭より前");
    // 段の背景のあと (半透明の音符は段の背景を隠さない)
    let first_overlay = first_index(&shapes, is_overlay);
    let last_row = last_index(
        &shapes,
        |shape| matches!(shape, Shape::Rect(rect) if rect.fill == Color32::from_rgb(0x19, 0x1C, 0x22)),
    );
    assert!(
        last_row.is_some_and(|row| row < first_overlay),
        "段の背景のあとに描く: 段 {last_row:?}、半透明 {first_overlay}"
    );
}

#[test]
fn o2_overlays_follow_the_display_order() {
    // 歌ってみたボーカルが 3 本 (A が表示対象、B は x 250〜350、D は x 400〜500)。 後のトラックが前面 (後に描く)
    let mut fixture = load_covers("o2-multi", 3);
    fixture.install_analysis_on(0, vec![note_a()], None);
    fixture.install_analysis_on(1, vec![note(11, 96000, 48000, 5900.0, 1.0)], None);
    fixture.install_analysis_on(2, vec![note(21, 192_000, 48000, 5900.0, 1.0)], None);
    set_offset(&mut fixture, 1, 24000);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(
        fixture.overlay_x_ranges(),
        vec![(250.0, 350.0), (400.0, 500.0)]
    );
}

#[test]
fn o2_an_overlay_has_no_decorations() {
    let mut fixture = load_covers("o2-bare", 2);
    // A (表示対象): 補正の済み (`center.auto` を持つ) で半音に合った音符 1 つ (x 100〜200)。 チェックが出る
    let mut target = note(1, 48000, 48000, 6000.0, 1.0);
    target.center.auto = Some(Cents(6000.0));
    fixture.install_analysis_on(0, vec![target], None);
    // B: 手で直した値・信頼度の低さ・無音を持つ音符と、半音に合った音符 (x 500〜600)
    let mut manual = note(1, 48000, 48000, 6000.0, 0.3);
    manual.center.manual = Some(Cents(6000.0));
    let mut muted = note(2, 144_000, 24000, 6000.0, 1.0);
    muted.muted = true;
    let mut aligned = note(3, 240_000, 48000, 5900.0, 1.0);
    aligned.center.auto = Some(Cents(5900.0));
    fixture.install_analysis_on(
        1,
        vec![manual, muted, aligned],
        Some(frames_with_loudness(|_| -30.0)),
    );
    fixture.set_record(Some(AutoPitchRecord {
        key: None,
        reanalyzed: false,
    }));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    // A の音符 (識別子 1) を選ぶ。 B にも識別子 1 の音符がある
    let first = fixture.track_id(0);
    fixture.set_note_selection(|notes| notes.select_only(first, NoteId(1)));

    // 半透明の音符は 3 つ (B の 3 つの音符)
    assert_eq!(fixture.overlay_fills().len(), 3);
    assert_eq!(fixture.overlay_outlines().len(), 3);
    // 手で直した線 (白の不透明度 153 の 4 点の閉じた多角形): なし (A は手で直していない)
    let lines: Vec<PathShape> = fixture
        .path_shapes()
        .into_iter()
        .filter(|path| path.fill == MANUAL_LINE && path.closed && path.points.len() == 4)
        .collect();
    assert_eq!(lines.len(), 0, "手で直した線");
    // 選択の枠 (2 px の青い輪郭): A の音符の 1 つだけ
    let frames: Vec<RectShape> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|shape| shape.stroke == Stroke::new(2.0, SELECTED_BLUE))
        .collect();
    assert_eq!(frames.len(), 1, "選択の枠は A の音符の 1 つだけ");
    assert!(rect_near(
        frames[0].rect,
        fixture.area_rect(100.0, 33.5, 200.0, 49.5)
    ));
    // 破線 (B の信頼度の低い音符は破線にならない) と、無音の灰色・信頼度の低い塗り
    let area = fixture.vocal_area();
    let dashes = fixture
        .segments()
        .into_iter()
        .filter(|(points, stroke)| {
            (stroke.color == NOTE_ORANGE || stroke.color == MUTED_GRAY)
                && points.iter().all(|point| area.contains(*point))
        })
        .count();
    assert_eq!(dashes, 0, "破線");
    assert_eq!(
        super::vocal_editor::note_rects(&fixture, weak_note_fill()).len(),
        0
    );
    assert_eq!(
        super::vocal_editor::note_rects(
            &fixture,
            Color32::from_rgba_unmultiplied(0x8A, 0x8A, 0x8A, 89)
        )
        .len(),
        0,
        "無音の灰色の塗り"
    );
    assert!(
        fixture
            .rect_shapes()
            .iter()
            .all(|shape| shape.stroke != Stroke::new(1.0, MUTED_GRAY)),
        "無音の灰色の輪郭"
    );
    // チェック: A の音符の左端 (x 100) の 1 つだけ。 B の音符 (x 500〜600、半音に合う) にはない
    let origin = fixture.vocal_area().left();
    let checks: Vec<f32> = fixture
        .path_shapes()
        .into_iter()
        .filter(|path| path.stroke.color == ColorMode::Solid(CHECK_GREEN) && !path.closed)
        .map(|path| path.points[0].x - origin - 3.0)
        .collect();
    assert_eq!(
        checks.len(),
        1,
        "チェックは A の音符の 1 つだけ: {checks:?}"
    );
    assert!(near(checks[0], 100.0));
    // ピッチカーブ: B の解析のフレームがあっても描かない (A はフレームを持たない)
    let curves = fixture
        .path_shapes()
        .into_iter()
        .filter(|path| path.stroke.color == ColorMode::Solid(CURVE))
        .count();
    assert_eq!(curves, 0, "ピッチカーブ");
}
