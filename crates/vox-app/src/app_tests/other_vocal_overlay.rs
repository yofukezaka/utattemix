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
use egui::{CornerRadius, Event, Key, Modifiers, Rect, Stroke, StrokeKind};
use vox_core::{
    AutoPitchRecord, Cents, Command, FrameOffset, NoteId, TrackCorrection, TrackId, TrackRole,
};

use super::note_selection::ids;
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

/// 揺れの倍率を 150% にした (手で直した) 音符。 基準 `base`、補正の値 `auto`、補正の保留の印 `held`。
fn modulated_note(id: u64, start: i64, base: f64, auto: f64, held: bool) -> vox_core::Note {
    let mut made = note(id, start, 48000, base, 1.0);
    made.modulation_scale.manual = Some(1.5);
    made.center.auto = Some(Cents(auto));
    made.pitch_correction_held = held;
    made
}

#[test]
fn o1_an_overlay_of_a_held_note_is_drawn_at_the_analyzed_pitch() {
    // 基準 5900 セント、補正の値 6100 セントの、揺れを直した音符。 印があれば補正の値を無視して基準の 5900 セント (本体は
    // y 52.5〜68.5)、印がなければ補正の値の 6100 セント (本体は y 14.5〜30.5) に描く
    for (held, top, bottom) in [(true, 52.5, 68.5), (false, 14.5, 30.5)] {
        let mut fixture = load_covers("o1-held", 2);
        fixture.install_analysis_on(0, vec![note_a()], None);
        fixture.install_analysis_on(
            1,
            vec![modulated_note(11, 96000, 5900.0, 6100.0, held)],
            None,
        );
        fixture.scroll_vocal_to(SCROLL_NOTCHES);
        let fills = fixture.overlay_fills();
        assert_eq!(fills.len(), 1, "印 {held}");
        let expected = fixture.area_rect(200.0, top, 300.0, bottom);
        assert!(
            rect_near(fills[0].rect, expected),
            "印 {held}: {:?} は {expected:?} のはず",
            fills[0].rect
        );
    }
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

    // A をソロにすると B は鳴らないが、B は描く
    let mut fixture = two_covers("o1-solo");
    let a = fixture.track_id(0);
    assert!(
        fixture
            .session_mut()
            .apply(Command::SetSolo { track: a, on: true })
    );
    fixture.harness.run();
    assert!(fixture.track_at(0).solo);
    assert!(!fixture.track_at(1).solo);
    assert_eq!(fixture.overlay_fills().len(), 1, "ソロで鳴らなくても描く");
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
    fixture.wait_jobs_and_reopen();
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
    fixture.wait_jobs_and_reopen();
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
    // A (表示対象): 補正の済み (`center.auto` を持つ) で目標の高さに合った音符 1 つ (x 100〜200)。 チェックが出る
    let mut target = note(1, 48000, 48000, 6000.0, 1.0);
    target.center.auto = Some(Cents(6000.0));
    fixture.install_analysis_on(0, vec![target], None);
    // B: 手で直した値・信頼度の低さ・無音を持つ音符と、目標の高さに合った音符 (x 500〜600)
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
        tracks: [(
            TrackId(1),
            TrackCorrection {
                key: None,
                timing: None,
            },
        )]
        .into(),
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
    // チェック: A の音符の左端 (x 100) の 1 つだけ。 B の音符 (x 500〜600、目標の高さに合う) にはない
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

// ---- P1・P2・O3: 半透明の音符のクリックでトラックを切り替える ----

/// 歌ってみたボーカルが 2 本の場面 (`two_covers`) で、トラック一覧の先頭の行 (A) を選ぶ。 縦の表示位置は `SCROLL_NOTCHES` 段。
pub(super) fn two_covers_with_first_selected(label: &str) -> Fixture {
    let mut fixture = two_covers(label);
    fixture.click_row(0);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    fixture
}

impl Fixture {
    /// 最初の半透明の音符の本体の中心 (画面の座標)。
    pub(super) fn first_overlay_center(&self) -> Pos2 {
        let fills = self.overlay_fills();
        assert!(!fills.is_empty(), "半透明の音符がある");
        fills[0].rect.center()
    }

    /// `index` 番目のトラックの音符 `id`。
    fn note_in_track(&self, index: usize, id: u64) -> vox_core::Note {
        let track = self.track_at(index);
        let found = track.analysis.as_ref().and_then(|analysis| {
            analysis
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .find(|note| note.id == NoteId(id))
                .cloned()
        });
        assert!(found.is_some(), "トラック {index} に音符 {id} がある");
        found.unwrap_or_else(note_a)
    }

    /// 今の版のドキュメント。
    fn document_now(&self) -> Arc<vox_core::Document> {
        Arc::clone(self.session().document())
    }

    /// `key` を離す (1 フレーム)。 離さないキーの次の押下は、egui が繰り返しの押下として扱う。
    fn release_key(&mut self, key: Key) {
        self.frame_with(vec![Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: NONE,
        }]);
        self.harness.run();
    }

    /// 先頭の行を選び直し、縦の表示位置を `SCROLL_NOTCHES` 段にそろえる (拡大率はそのまま)。
    fn reselect_first(&mut self) {
        self.click_row(0);
        self.scroll_vocal_to(SCROLL_NOTCHES);
        assert_eq!(self.app().selected_track(), Some(self.track_id(0)));
    }
}

#[test]
fn p1_clicking_an_overlay_note_selects_its_track_and_keeps_the_view() {
    // 修飾キーなし・3 px 動かして離す・Shift・Ctrl・Ctrl+Shift のどれも、同じ結果
    let cases: [(&str, Modifiers, f32); 5] = [
        ("p1-plain", NONE, 0.0),
        ("p1-moved", NONE, 3.0),
        ("p1-shift", SHIFT, 0.0),
        ("p1-ctrl", CTRL, 0.0),
        ("p1-ctrl-shift", CTRL_SHIFT, 0.0),
    ];
    for (label, mods, move_px) in cases {
        let mut fixture = two_covers_with_first_selected(label);
        // 縦の拡大率を変えておく (19 px/半音 → 29.6875 px/半音)
        fixture
            .harness
            .state_mut()
            .vocal_editor_mut()
            .axis
            .zoom_by_notches_at(50.0, -2);
        fixture.harness.run();
        let (a, b) = (fixture.track_id(0), fixture.track_id(1));
        fixture.set_note_selection(|notes| notes.select_only(a, NoteId(1)));
        assert_eq!(fixture.selected_note_ids(), ids(&[1]));
        let axis_before = fixture.app().vocal_editor().axis;
        assert_eq!(axis_before.px_per_semitone(), 29.6875);
        let document_before = fixture.document_now();
        let history = fixture.history();

        let press = fixture.first_overlay_center();
        let release = Pos2::new(press.x + move_px, press.y);
        fixture.press_with(press, mods);
        fixture.move_to(release);
        fixture.release_with(release, mods);
        fixture.harness.run();

        let what = label;
        assert_eq!(fixture.app().selected_track(), Some(b), "{what}");
        assert_eq!(
            fixture.app().selection_state().notes.target(),
            Some(b),
            "{what}"
        );
        // トラック一覧で選んだときと同じく、前のトラックの音符の選択は残らない
        assert_eq!(fixture.selected_note_ids(), ids(&[]), "{what}");
        assert_eq!(fixture.anchor(), None, "{what}");
        // 縦のスクロール量と拡大率 (と表示の高さ) は変わらない
        assert_eq!(fixture.app().vocal_editor().axis, axis_before, "{what}");
        // 選ぶだけの操作は、ドキュメントも履歴も変えない
        assert!(
            *fixture.document_now() == *document_before,
            "{what}: ドキュメント"
        );
        assert_eq!(fixture.history(), history, "{what}");
        // 前の表示対象 (A) の音符が半透明になる (x 100〜200)
        assert_eq!(fixture.overlay_x_ranges(), vec![(100.0, 200.0)], "{what}");
        assert_eq!(fixture.overlay_outlines().len(), 1, "{what}");
        // B の音符は表示対象の音符として描かれる (x 250〜350)
        let targets = super::vocal_editor::note_rects(&fixture, note_fill());
        assert_eq!(targets.len(), 1, "{what}");
        assert!(
            near(targets[0].rect.left() - fixture.vocal_area().left(), 250.0),
            "{what}"
        );
    }
}

#[test]
fn p1_after_switching_the_tracks_note_can_be_dragged_without_moving_the_view() {
    let mut fixture = two_covers_with_first_selected("p1-then-drag");
    fixture
        .harness
        .state_mut()
        .vocal_editor_mut()
        .axis
        .zoom_by_notches_at(50.0, -2);
    fixture.harness.run();
    let axis_before = fixture.app().vocal_editor().axis;
    let click = fixture.first_overlay_center();
    fixture.click_with(click, NONE);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert_eq!(fixture.app().vocal_editor().axis, axis_before);
    // 次のフレームも置き直さない (`prepare` が次のフレームで置き直す場合を含む)
    fixture.harness.run_steps(3);
    assert_eq!(fixture.app().vocal_editor().axis, axis_before);

    // B の音符 (中心 5900 セント) を、1 半音 (29.6875 px) 上へドラッグ → 半音に合わせて 6000 セント
    assert_eq!(fixture.note_in_track(1, 11).effective_center().0, 5900.0);
    let history = fixture.history();
    let body = super::vocal_editor::note_rects(&fixture, note_fill());
    assert_eq!(body.len(), 1);
    let press = body[0].rect.center();
    let to = Pos2::new(press.x, press.y - 29.6875);
    fixture.press_with(press, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.note_in_track(1, 11).effective_center().0, 6000.0);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.selected_note_ids(), ids(&[11]));
    assert_eq!(fixture.app().vocal_editor().axis, axis_before);
    // A の音符は変わらない
    assert_eq!(fixture.note_in_track(0, 1).effective_center().0, 6000.0);
}

/// 歌ってみたボーカルが 2 本の場面で、B の開始位置補正を 0 にして B の音符を x 200〜300 (中心 5900 セント、y 52.5〜68.5) にする。
/// A の音符は x 100〜200 (y 33.5〜49.5)。 先頭の行 (A) を選んである。
fn two_covers_side_by_side(label: &str) -> Fixture {
    let mut fixture = two_covers(label);
    set_offset(&mut fixture, 1, 0);
    fixture.click_row(0);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(fixture.overlay_x_ranges(), vec![(200.0, 300.0)]);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    fixture
}

#[test]
fn p1_a_drag_of_four_pixels_or_more_from_an_overlay_is_a_range_drag_and_keeps_the_track() {
    // 押す位置 (202, 53) は B の本体の中 (x 200〜300、y 52.5〜68.5)。 A の本体 (x 100〜200、y 33.5〜49.5) の外
    // (左へ 4 px・上へ 4 px = 距離 5.66 で、四角 x 198〜202・y 49〜53 は A の本体にかかる)
    let mut fixture = two_covers_side_by_side("p1-drag");
    let document_before = fixture.document_now();
    let history = fixture.history();
    let press = fixture.vocal_pos(202.0, 53.0);
    let to = fixture.vocal_pos(198.0, 49.0);
    fixture.press_with(press, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(
        fixture.app().selected_track(),
        Some(fixture.track_id(0)),
        "トラックは変わらない"
    );
    assert_eq!(fixture.selected_note_ids(), ids(&[1]), "A の音符が選ばれる");
    assert!(*fixture.document_now() == *document_before);
    assert_eq!(fixture.history(), history);

    // 左へ 4 px ちょうど (距離 4): ドラッグ。 四角 (高さ 0) は A にかからず、トラックは変わらない
    let mut fixture = two_covers_side_by_side("p1-drag-4px");
    let (press, to) = (
        fixture.vocal_pos(202.0, 53.0),
        fixture.vocal_pos(198.0, 53.0),
    );
    fixture.press_with(press, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));

    // 左へ 3 px (距離 3): クリック。 トラックが B になる
    let mut fixture = two_covers_side_by_side("p1-click-3px");
    let (press, to) = (
        fixture.vocal_pos(202.0, 53.0),
        fixture.vocal_pos(199.0, 53.0),
    );
    fixture.press_with(press, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
}

#[test]
fn p1_a_track_removed_between_press_and_release_is_not_selected() {
    let mut fixture = two_covers_with_first_selected("p1-removed");
    let a = fixture.track_id(0);
    let b = fixture.track_id(1);
    let press = fixture.first_overlay_center();
    fixture.press_with(press, NONE);
    // 離す前に B が消える
    assert!(
        fixture
            .session_mut()
            .apply(Command::RemoveTrack { track: b })
    );
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 1);
    fixture.release_with(press, NONE);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.app().selected_track(), Some(a));
    assert_eq!(fixture.track_count(), 1);
}

#[test]
fn p1_a_track_hidden_between_press_and_release_is_not_selected() {
    let mut fixture = two_covers_with_first_selected("p1-hidden-between");
    let (a, b) = (fixture.track_id(0), fixture.track_id(1));
    let press = fixture.first_overlay_center();
    fixture.press_with(press, NONE);
    // 離す前に B が非表示になる (半透明の音符でなくなる。 トラックは残る)
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track: b,
        visible: false,
    }));
    fixture.harness.run();
    assert_eq!(fixture.track_count(), 2);
    fixture.release_with(press, NONE);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.app().selected_track(), Some(a));
}

#[test]
fn p1_a_track_hidden_in_the_previous_frame_is_neither_drawn_nor_hit() {
    let mut fixture = two_covers_with_first_selected("p1-hidden");
    let (a, b) = (fixture.track_id(0), fixture.track_id(1));
    let pos = fixture.first_overlay_center();
    fixture.set_note_selection(|notes| notes.select_only(a, NoteId(1)));
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track: b,
        visible: false,
    }));
    fixture.frame_with(vec![]);
    assert_eq!(fixture.overlay_fills().len(), 0, "描かれない");
    // 同じ位置のクリックは空いた場所のクリック (選択の解除)。 トラックは変わらない
    fixture.click_with(pos, NONE);
    assert_eq!(fixture.app().selected_track(), Some(a));
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
}

#[test]
fn p1_a_click_on_the_overlay_does_not_touch_the_target_notes_outside_it() {
    // 表示対象の音符 (A) の本体のクリックは今までどおり。 トラックは変わらず、A の音符が選ばれる
    let mut fixture = two_covers_with_first_selected("p1-target-click");
    let press = fixture.vocal_pos(150.0, 41.5);
    fixture.click_with(press, NONE);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

#[test]
fn p2_the_target_note_wins_where_it_overlaps_an_overlay() {
    // A (x 100〜200) と B (x 150〜250) は同じ高さ (中心 6000 セント、y 33.5〜49.5) で x 150〜200 が重なる
    let mut fixture = load_covers("p2-target", 2);
    fixture.install_analysis_on(0, vec![note_a()], None);
    fixture.install_analysis_on(1, vec![note(11, 72000, 48000, 6000.0, 1.0)], None);
    fixture.reselect_first();
    assert_eq!(fixture.overlay_x_ranges(), vec![(150.0, 250.0)]);
    let (a, b) = (fixture.track_id(0), fixture.track_id(1));
    // (x, 期待する表示対象のトラック, 期待する選択)
    let cases: [(f32, TrackId, &[u64]); 5] = [
        (125.0, a, &[1]),
        (175.0, a, &[1]),
        (199.0, a, &[1]),
        (201.0, b, &[]),
        (249.0, b, &[]),
    ];
    for (x, expected_track, expected_notes) in cases {
        fixture.set_note_selection(|notes| notes.clear());
        let pos = fixture.vocal_pos(x, 41.5);
        fixture.click_with(pos, NONE);
        assert_eq!(
            fixture.app().selected_track(),
            Some(expected_track),
            "x {x}"
        );
        assert_eq!(fixture.selected_note_ids(), ids(expected_notes), "x {x}");
        fixture.reselect_first();
    }
}

#[test]
fn p2_the_front_overlay_wins_where_overlays_overlap() {
    // 歌ってみたボーカルが 3 本。 A が表示対象、B は x 250〜350、C は x 300〜400 (同じ高さ)。 後のトラック (C) が前面
    let mut fixture = load_covers("p2-front", 3);
    fixture.install_analysis_on(0, vec![note_a()], None);
    fixture.install_analysis_on(1, vec![note(11, 96000, 48000, 5900.0, 1.0)], None);
    fixture.install_analysis_on(2, vec![note(21, 144_000, 48000, 5900.0, 1.0)], None);
    set_offset(&mut fixture, 1, 24000);
    fixture.reselect_first();
    assert_eq!(
        fixture.overlay_x_ranges(),
        vec![(250.0, 350.0), (300.0, 400.0)]
    );
    let (b, c) = (fixture.track_id(1), fixture.track_id(2));
    for (x, expected) in [
        (251.0, b),
        (299.0, b),
        (301.0, c),
        (349.0, c),
        (351.0, c),
        (399.0, c),
    ] {
        let pos = fixture.vocal_pos(x, 60.5);
        fixture.click_with(pos, NONE);
        assert_eq!(fixture.app().selected_track(), Some(expected), "x {x}");
        fixture.reselect_first();
    }
    // 外 (B の 1 px 左と C の 1 px 右) は空いた場所のクリックで、トラックは変わらない
    for x in [249.0, 401.0] {
        let pos = fixture.vocal_pos(x, 60.5);
        fixture.click_with(pos, NONE);
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.track_id(0)),
            "x {x}"
        );
    }
}

#[test]
fn o3_overlay_notes_are_not_editable() {
    let mut fixture = two_covers_with_first_selected("o3");
    let b_before = fixture.track_at(1);
    let document_before = fixture.document_now();
    let history = fixture.history();
    let a = fixture.track_id(0);
    let on_b = fixture.first_overlay_center();

    // すべて選択 (Ctrl+A): A の音符だけ。 B の音符 (識別子 11) は入らない
    assert!(
        !fixture.press_key_in_one_frame(CTRL, Key::A),
        "Ctrl+A を消費する"
    );
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.app().selection_state().notes.target(), Some(a));
    // 結合 (J): A の音符は 1 つだけなので何もしない。 B の音符は結合の対象にならない
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert!(*fixture.document_now() == *document_before);

    // 範囲のドラッグ (B の音符だけにかかる四角): 何も選ばれない (置き換え)
    fixture.set_note_selection(|notes| notes.select_only(a, NoteId(1)));
    let from = fixture.vocal_pos(400.0, 100.0);
    let to = fixture.vocal_pos(300.0, 60.0);
    fixture.press_with(from, NONE);
    fixture.move_to(to);
    fixture.release_with(to, NONE);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.app().selected_track(), Some(a));
    // Ctrl つきでも、B の音符は加わらない
    fixture.press_with(from, CTRL);
    fixture.move_to(to);
    fixture.release_with(to, CTRL);
    fixture.harness.run();
    assert_eq!(fixture.selected_note_ids(), ids(&[]));

    // 分割 (S) は、ポインターの下が B の音符でも何もしない
    fixture.hover(on_b);
    fixture.press_key_in_one_frame(NONE, Key::S);
    fixture.release_key(Key::S);
    // 矢印キーと Delete は、選んでいる音符がなければ何もしない
    fixture.set_note_selection(|notes| notes.clear());
    for key in [Key::ArrowUp, Key::ArrowDown, Key::Delete] {
        fixture.press_key_in_one_frame(NONE, key);
        fixture.release_key(key);
    }
    assert!(*fixture.document_now() == *document_before);
    assert_eq!(fixture.history(), history);

    // 右クリックは空いた場所と同じ: メニューを開かず、選択も変えない
    fixture.set_note_selection(|notes| notes.select_only(a, NoteId(1)));
    fixture.frame_with(vec![pointer_moved(on_b), secondary_button(on_b, true)]);
    fixture.frame_with(vec![pointer_moved(on_b), secondary_button(on_b, false)]);
    fixture.harness.run();
    assert!(!egui::Popup::is_any_open(&fixture.harness.ctx));
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.app().selected_track(), Some(a));
    assert!(*fixture.document_now() == *document_before);

    // A の音符を選んだ Delete・矢印キーは、A の音符だけを変える。 B のトラックは変わらない
    fixture.press_key_in_one_frame(NONE, Key::ArrowUp);
    fixture.release_key(Key::ArrowUp);
    assert_ne!(fixture.note_in_track(0, 1).effective_center().0, 6000.0);
    fixture.press_key_in_one_frame(NONE, Key::Delete);
    assert!(fixture.note_in_track(0, 1).muted);
    assert!(
        *fixture.track_at(1) == *b_before,
        "B のトラックは変わらない"
    );
}

#[test]
fn o3_the_edge_of_an_overlay_body_is_inside_and_one_pixel_outside_is_an_empty_click() {
    let mut fixture = two_covers_with_first_selected("o3-edge");
    let a = fixture.track_id(0);
    let rect = fixture.overlay_fills()[0].rect;
    let y = rect.center().y;
    // 外 (左の 1 px 外): 空いた場所のクリックで、選択を解除する。 トラックは変わらない
    fixture.set_note_selection(|notes| notes.select_only(a, NoteId(1)));
    fixture.click_with(Pos2::new(rect.left() - 1.0, y), NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[]));
    assert_eq!(fixture.app().selected_track(), Some(a));
    // 内 (左の 1 px 内): トラックを選ぶ
    fixture.click_with(Pos2::new(rect.left() + 1.0, y), NONE);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
}

#[test]
fn o3_a_middle_click_on_an_overlay_seeks_like_an_empty_place() {
    let mut fixture = two_covers_with_first_selected("o3-middle");
    let a = fixture.track_id(0);
    let pos = fixture.first_overlay_center();
    let middle = |pos: Pos2, pressed: bool| Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    };
    fixture.frame_with(vec![pointer_moved(pos), middle(pos, true)]);
    fixture.frame_with(vec![pointer_moved(pos), middle(pos, false)]);
    fixture.harness.run_steps(3);
    // x 300 = 3.0 秒。 トラックは変わらない
    assert!(near(fixture.app().playhead().0 as f32, 3.0));
    assert_eq!(fixture.app().selected_track(), Some(a));
}

// ---- B1・B2: 音高のドラッグ中の鍵盤の枠 ----
//
// 枠は左の列 (`keys`) の幅いっぱい、高さ 16 px、線 2 px の `#5BB8FF` (`StrokeKind::Inside`、角の丸みなし、塗りなし)。
// 位置は左の列の上端から測った y で書く。 中心 6000 セントの枠は y 33.5〜49.5、6100 セントは 14.5〜30.5、5900 セントは 52.5〜68.5。

/// 枠の線 (太さ 2 px、`#5BB8FF`)。
fn key_frame_stroke() -> Stroke {
    Stroke::new(2.0, SELECTED_BLUE)
}

impl Fixture {
    /// 左の列の四角。 上端は右の領域と同じ。
    fn keys_rect(&self) -> Rect {
        let keys = must(self.app().layout().vocal_editor_keys, "vocal_editor_keys");
        assert_eq!(keys.top(), self.vocal_area().top());
        keys
    }

    /// 左の列の幅いっぱいの、上端から測った `[top, bottom]` の四角。
    fn keys_span(&self, top: f32, bottom: f32) -> Rect {
        let keys = self.keys_rect();
        Rect::from_min_max(
            Pos2::new(keys.left(), keys.top() + top),
            Pos2::new(keys.right(), keys.top() + bottom),
        )
    }

    /// 鍵盤の枠 (左の列の幅いっぱいで、塗りがなく、枠の線を持つ四角) を、描いた順に返す。
    pub(super) fn key_frames(&self) -> Vec<RectShape> {
        let keys = self.keys_rect();
        self.rect_shapes()
            .into_iter()
            .filter(|shape| {
                shape.fill == Color32::TRANSPARENT
                    && shape.stroke == key_frame_stroke()
                    && shape.rect.left() == keys.left()
                    && shape.rect.right() == keys.right()
            })
            .collect()
    }

    /// 枠が 1 つで、`top`〜`bottom` の位置にあることを確かめる。
    fn assert_one_key_frame(&self, top: f32, bottom: f32, label: &str) {
        let frames = self.key_frames();
        assert_eq!(frames.len(), 1, "{label}: 枠は 1 つ");
        let expected = self.keys_span(top, bottom);
        assert!(
            rect_near(frames[0].rect, expected),
            "{label}: {:?} は {expected:?} のはず",
            frames[0].rect
        );
        assert_eq!(frames[0].corner_radius, CornerRadius::ZERO);
        assert_eq!(frames[0].stroke_kind, StrokeKind::Inside);
        assert_eq!(frames[0].stroke, key_frame_stroke());
        assert_eq!(frames[0].fill, Color32::TRANSPARENT);
    }
}

/// 歌ってみたボーカルが 2 本で、表示対象 (A) が 2 つの音符を持つ場面。 音符 1 は x 100〜200 (中心 6000 セント、y 33.5〜49.5)、
/// 音符 2 は x 300〜400 (中心 5900 セント、y 52.5〜68.5)。 B の音符は x 250〜350、y 52.5〜68.5。 先頭の行 (A) を選んである。
fn two_covers_with_two_target_notes(label: &str) -> Fixture {
    two_covers_with_two_target_notes_and_frames(label, None)
}

/// `two_covers_with_two_target_notes` で、A に解析のフレームを持たせる (「カーブを描く」の場面)。
fn two_covers_with_two_target_notes_and_frames(
    label: &str,
    frames: Option<vox_core::AnalysisFrames>,
) -> Fixture {
    let mut fixture = load_covers(label, 2);
    fixture.install_analysis_on(
        0,
        vec![note_a(), note(2, 144000, 48000, 5900.0, 1.0)],
        frames,
    );
    fixture.install_analysis_on(1, vec![note(11, 96000, 48000, 5900.0, 1.0)], None);
    set_offset(&mut fixture, 1, 24000);
    fixture.click_row(0);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    fixture
}

#[test]
fn b1_pitch_drag_draws_a_key_frame_from_the_threshold_and_it_follows_the_note() {
    let mut fixture = two_covers_with_two_target_notes("b1-follow");
    assert_eq!(fixture.key_frames().len(), 0, "ドラッグの前");
    let press = fixture.vocal_pos(150.0, 41.5);
    fixture.press_with(press, NONE);
    assert_eq!(fixture.key_frames().len(), 0, "押しただけ");
    // 3 px 上: 閾値の手前 (枠なし)。 4 px 上: 閾値 (枠あり。 半音に合わせるので音符はまだ 6000 セント)
    fixture.move_to(fixture.vocal_pos(150.0, 38.5));
    assert_eq!(fixture.key_frames().len(), 0, "3 px 動かした");
    fixture.move_to(fixture.vocal_pos(150.0, 37.5));
    fixture.assert_one_key_frame(33.5, 49.5, "4 px 動かした");

    // 19 px (1 半音) 上: 半音に合わせて 6100 セント (中心 y 22.5)
    fixture.move_to(fixture.vocal_pos(150.0, 22.5));
    fixture.assert_one_key_frame(14.5, 30.5, "1 半音上 (半音に合わせる)");
    // 半音に合わせるが ON のとき、半半音 (9.5 px) 上は、近い半音 (6000 セント か 6100 セント) に合う。 12 px 上は 6100 セント
    fixture.move_to(fixture.vocal_pos(150.0, 29.5));
    fixture.assert_one_key_frame(14.5, 30.5, "12 px 上 (半音に合わせる)");

    // 離す → 消える。 音符は 6100 セント
    fixture.release_with(fixture.vocal_pos(150.0, 29.5), NONE);
    fixture.harness.run();
    assert_eq!(fixture.key_frames().len(), 0, "離した後");
    assert_eq!(fixture.note_in_track(0, 1).effective_center().0, 6100.0);
}

#[test]
fn b1_the_key_frame_of_a_held_note_sits_at_the_analyzed_pitch() {
    // 表示対象 (A) の音符 1 は基準 6000 セント、補正の値 6100 セントで、印がある (揺れを直した音符)。 本体は印があるので
    // 基準の 6000 セントの y 33.5〜49.5 にあり、押して 4 px 動かしたときの枠も同じ位置 (補正の値の 6100 セントの
    // y 14.5〜30.5 ではない)
    let mut fixture = load_covers("b1-held", 2);
    fixture.install_analysis_on(
        0,
        vec![modulated_note(1, 48000, 6000.0, 6100.0, true)],
        None,
    );
    fixture.install_analysis_on(1, vec![note(11, 96000, 48000, 5900.0, 1.0)], None);
    fixture.click_row(0);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.press_with(fixture.vocal_pos(150.0, 41.5), NONE);
    fixture.move_to(fixture.vocal_pos(150.0, 37.5));
    fixture.assert_one_key_frame(33.5, 49.5, "印のある音符を 4 px 動かした");
    fixture.release_with(fixture.vocal_pos(150.0, 37.5), NONE);
    fixture.harness.run();
}

#[test]
fn b1_the_key_frame_moves_continuously_when_snapping_is_off() {
    let mut fixture = two_covers_with_two_target_notes("b1-free");
    fixture
        .harness
        .state_mut()
        .vocal_editor_mut()
        .snap_to_semitone = false;
    fixture.harness.run();
    let press = fixture.vocal_pos(150.0, 41.5);
    fixture.press_with(press, NONE);
    // 4 px 上: 連続なので、その分だけ動く (中心 y 37.5)
    fixture.move_to(fixture.vocal_pos(150.0, 37.5));
    fixture.assert_one_key_frame(29.5, 45.5, "4 px 上 (連続)");
    // 9.5 px 上: 中心 y 32
    fixture.move_to(fixture.vocal_pos(150.0, 32.0));
    fixture.assert_one_key_frame(24.0, 40.0, "9.5 px 上 (連続)");
    fixture.release_with(fixture.vocal_pos(150.0, 32.0), NONE);
    fixture.harness.run();
    assert_eq!(fixture.key_frames().len(), 0);
}

#[test]
fn b1_dragging_two_selected_notes_draws_one_frame_for_the_grabbed_note() {
    let mut fixture = two_covers_with_two_target_notes("b1-two");
    // 音符 1 を押して、Ctrl で音符 2 を足す → 2 つ選んだ
    fixture.click_with(fixture.vocal_pos(150.0, 41.5), NONE);
    fixture.click_with(fixture.vocal_pos(380.0, 60.5), CTRL);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));

    // 音符 2 (5900 セント、y 60.5 が中心) を掴んで 19 px 上へ: 音符 2 は 6000 セント (枠は y 33.5〜49.5)、音符 1 は 6100 セント
    fixture.press_with(fixture.vocal_pos(380.0, 60.5), NONE);
    fixture.move_to(fixture.vocal_pos(380.0, 41.5));
    fixture.assert_one_key_frame(33.5, 49.5, "音符 2 を掴んだ");
    assert_eq!(fixture.note_in_track(0, 1).effective_center().0, 6100.0);
    assert_eq!(fixture.note_in_track(0, 2).effective_center().0, 6000.0);
    fixture.release_with(fixture.vocal_pos(380.0, 41.5), NONE);
    fixture.harness.run();
    assert_eq!(fixture.key_frames().len(), 0);
}

#[test]
fn b1_the_frame_is_gone_when_the_drag_is_cancelled_and_escape_does_not_cancel_it() {
    let mut fixture = two_covers_with_two_target_notes("b1-cancel");
    let press = fixture.vocal_pos(150.0, 41.5);
    fixture.press_with(press, NONE);
    fixture.move_to(fixture.vocal_pos(150.0, 22.5));
    assert!(fixture.session().in_transaction());
    fixture.assert_one_key_frame(14.5, 30.5, "ドラッグ中");

    // Esc は音符の選択の解除で、音高のドラッグの取り消しではない。 ドラッグは続き、枠も残る
    fixture.press_key_in_one_frame(NONE, Key::Escape);
    assert!(fixture.session().in_transaction(), "Esc では取り消されない");
    fixture.assert_one_key_frame(14.5, 30.5, "Esc の後");

    // ウィンドウが外れる (離すイベントなしでドラッグが終わる) と、同じフレームで消える
    fixture.harness.event(Event::WindowFocused(false));
    fixture.harness.step();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.key_frames().len(), 0, "取り消した同じフレーム");
}

#[test]
fn b2_other_operations_draw_no_key_frame() {
    // 矢印キーの音高の変更
    let mut fixture = two_covers_with_two_target_notes("b2-arrow");
    fixture.click_with(fixture.vocal_pos(150.0, 41.5), NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    fixture.press_key_in_one_frame(NONE, Key::ArrowUp);
    assert_eq!(fixture.note_in_track(0, 1).effective_center().0, 6100.0);
    assert_eq!(fixture.key_frames().len(), 0, "矢印キー");
    fixture.release_key(Key::ArrowUp);
    assert_eq!(fixture.key_frames().len(), 0);

    // 「カーブを描く」ON のドラッグ (音符の上から 20 px 上へ)
    let mut fixture = two_covers_with_two_target_notes_and_frames(
        "b2-draw",
        Some(super::curve_draw::frames_voiced_in_a()),
    );
    fixture.show_detail();
    fixture.harness.state_mut().vocal_editor_mut().draw_curve = true;
    fixture.harness.run();
    fixture.press_with(fixture.vocal_pos(150.0, 41.5), NONE);
    fixture.move_to(fixture.vocal_pos(160.0, 41.5));
    fixture.move_to(fixture.vocal_pos(170.0, 21.5));
    assert!(fixture.session().in_transaction(), "カーブを描いている");
    assert_eq!(fixture.key_frames().len(), 0, "カーブを描く");
    fixture.release_with(fixture.vocal_pos(170.0, 21.5), NONE);
    fixture.harness.run();
    assert_eq!(fixture.key_frames().len(), 0);

    // 空いた場所からの範囲のドラッグ
    let mut fixture = two_covers_with_two_target_notes("b2-band");
    fixture.press_with(fixture.vocal_pos(600.0, 100.0), NONE);
    fixture.move_to(fixture.vocal_pos(650.0, 150.0));
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.key_frames().len(), 0, "範囲のドラッグ");
    fixture.release_with(fixture.vocal_pos(650.0, 150.0), NONE);
    fixture.harness.run();
    assert_eq!(fixture.key_frames().len(), 0);

    // 半透明の音符 (B) からの範囲のドラッグ
    let mut fixture = two_covers_with_two_target_notes("b2-overlay");
    fixture.press_with(fixture.vocal_pos(270.0, 60.5), NONE);
    fixture.move_to(fixture.vocal_pos(270.0, 80.5));
    assert_eq!(fixture.key_frames().len(), 0, "半透明の音符からのドラッグ");
    fixture.release_with(fixture.vocal_pos(270.0, 80.5), NONE);
    fixture.harness.run();
    assert_eq!(fixture.key_frames().len(), 0);
}
