//! 時間の編集があるトラックの表示と当たり判定のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f117-time-map-view.md` の検証項目 W3〜W6・W8)。
//!
//! 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、音源 10 秒、拡大率 100 px/秒、縦軸 19 px/半音、縦の表示位置
//! 880 px)。 1 px = 480 サンプル。 解析のフレームはホップ 240 (1 フレーム = 0.5 px) で 2000 フレーム (10 秒)。 位置は右の領域の
//! 左上から測った px で書く。 中心 6000 セントの音符の本体は y 33.5〜49.5、中心 5900 セントの本体は y 52.5〜68.5。
//!
//! 期待値の時間マップの区分の境は、`docs/tech-spec.md` の `### 時間マップ（TimeMap）` の規則から手で求める。 48000 Hz の
//! 数値の組は、出だし 2400・残す母音 2400・直前の子音の上限 2400・つなぎ 240・短い間の上限 480 サンプル、静かさの幅 6 dB。
//! 場面ごとの求め方は、各テストのコメントに書く。

use std::ops::Range;

use egui::epaint::{ColorMode, RectShape};
use egui::{Key, Rect, Shape};
use vox_core::{
    AnalysisFrames, AutoPitchRecord, Cents, Command, FrameClass, FrameCount, FrameOffset, Note,
    OutputSpan, Seconds, TrackFrame, TrackId,
};

use super::note_selection::ids;
use super::vocal_editor::{
    RATE, SCROLL_NOTCHES, curve_paths, near, note, note_a, note_fill, note_rects, rect_near,
};
use super::*;

const HOP: u32 = 240;
const BAND_OUTLINE: Color32 = Color32::from_rgb(0x4A, 0x50, 0x62);
const MANUAL_LINE: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 153);
const GRAPH_ORANGE_ALPHA: u8 = 158;
const CHECK_GREEN: Color32 = Color32::from_rgb(0x5F, 0xD3, 0x8D);

/// 半透明の音符の塗り (`#B4BCCC` の不透明度 56)。
fn overlay_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0xB4, 0xBC, 0xCC, 56)
}

/// フレーム `i` の (分類, 声の大きさ dBFS, F0 セント) が `cell(i)` の解析のフレーム。 F0 は有声のフレームだけが持つ。
fn frames_of(cell: impl Fn(usize) -> (FrameClass, f32, f64)) -> AnalysisFrames {
    let cells: Vec<(FrameClass, f32, f64)> = (0..2000).map(cell).collect();
    let len = cells.len();
    AnalysisFrames::new(
        RATE,
        HOP,
        1,
        cells
            .iter()
            .map(|&(class, _, cents)| (class == FrameClass::Voiced).then_some(Cents(cents)))
            .collect(),
        vec![None; len],
        vec![0.5; len],
        cells.iter().map(|&(_, db, _)| db).collect(),
        cells.iter().map(|&(class, _, _)| class).collect(),
    )
    .expect("列の長さがそろっている")
}

/// `voiced` (始まり, 終わり) のフレームの範囲が有声 (−20 dBFS、6000 セント)、ほかは無音 (−60 dBFS) の解析のフレーム。
fn voiced_at(voiced: &[(usize, usize)]) -> AnalysisFrames {
    frames_of(|i| {
        if voiced.iter().any(|&(start, end)| (start..end).contains(&i)) {
            (FrameClass::Voiced, -20.0, 6000.0)
        } else {
            (FrameClass::Silence, -60.0, 0.0)
        }
    })
}

/// 開始位置と長さを手で決めた (`timing.manual`) 音符。
fn moved(mut made: Note, start: i64, len: u64) -> Note {
    made.timing.manual = Some(OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    });
    made
}

/// 共通の場面に、音符 (1 音符ずつのフレーズ) と解析のフレームを入れる。
fn scene(label: &str, notes: Vec<Note>, frames: Option<AnalysisFrames>) -> Fixture {
    let mut fixture = Fixture::vocal_fixture_without_analysis(label);
    fixture.install_analysis(notes, frames);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

/// くっついた 2 つの音符の場面。 音符 1 は 48000..96000、音符 2 は 96000..144000。 音符 1 を +4800 (10 px) 動かす。
///
/// 解決: 音符 1 は (52800, 48000) → x 110〜210。 音符 2 は手で決めていないので、終わりはもとの 144000 のまま、
/// くっついた開始が 100800 になる (長さ 43200) → x 210〜300。
fn attached_scene(label: &str) -> Fixture {
    scene(
        label,
        vec![
            moved(note(1, 48000, 48000, 6000.0, 1.0), 52800, 48000),
            note(2, 96000, 48000, 6000.0, 1.0),
        ],
        Some(voiced_at(&[(200, 600)])),
    )
}

/// 音符の本体 (塗りが `fill` の四角) の、右の領域の左上から測った四角を、左から順に返す。
fn bodies(fixture: &Fixture, fill: Color32) -> Vec<Rect> {
    let origin = fixture.vocal_area().min.to_vec2();
    let mut rects: Vec<Rect> = note_rects(fixture, fill)
        .iter()
        .map(|shape| shape.rect.translate(-origin))
        .collect();
    rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
    rects
}

/// 本体の四角の列が、`expected` の (左端, 右端, 上端) の列か。 高さは 16 px。
#[track_caller]
fn assert_bodies(fixture: &Fixture, fill: Color32, expected: &[(f32, f32, f32)]) {
    let actual = bodies(fixture, fill);
    let expected: Vec<Rect> = expected
        .iter()
        .map(|&(left, right, top)| {
            Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, top + 16.0))
        })
        .collect();
    assert!(
        actual.len() == expected.len()
            && actual.iter().zip(&expected).all(|(a, b)| rect_near(*a, *b)),
        "音符の本体 {actual:?} は {expected:?} のはず"
    );
}

/// 右の領域の左上から測った (x, y) をクリックした後の、選んでいる音符の識別子が `expected` か。
#[track_caller]
fn assert_click_selects(fixture: &mut Fixture, x: f32, y: f32, expected: &[u64]) {
    let pos = fixture.vocal_pos(x, y);
    fixture.click_at(pos);
    assert_eq!(fixture.selected_note_ids(), ids(expected), "({x}, {y})");
}

/// 右の領域の左上から測った (x, y) を右クリックして (押して離す)、落ち着くまで描く。
fn right_click(fixture: &mut Fixture, x: f32, y: f32) {
    let pos = fixture.vocal_pos(x, y);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
    fixture.harness.run();
}

/// 右の領域の左上から測った (x, y) へポインターを置いた後のホバーの文。
fn hover_at(fixture: &mut Fixture, x: f32, y: f32) -> Vec<String> {
    let pos = fixture.vocal_pos(x, y);
    fixture.hover(pos);
    fixture
        .painted_texts()
        .into_iter()
        .filter(|text| text.starts_with("元の高さ"))
        .collect()
}

/// 手で直した線 (4 点の多角形) の x の範囲を、右の領域の左端から測って返す。
fn manual_line_ranges(fixture: &Fixture) -> Vec<(f32, f32)> {
    let left = fixture.vocal_area().left();
    fixture
        .path_shapes()
        .iter()
        .filter(|path| path.fill == MANUAL_LINE && path.points.len() == 4)
        .map(|path| {
            let rect = Rect::from_points(&path.points);
            (rect.left() - left, rect.right() - left)
        })
        .collect()
}

/// ピッチカーブの折れ線ごとの、点の x (右の領域の左端から)。
fn curve_xs(fixture: &Fixture) -> Vec<Vec<f32>> {
    let left = fixture.vocal_area().left();
    curve_paths(fixture)
        .iter()
        .map(|path| path.points.iter().map(|point| point.x - left).collect())
        .collect()
}

#[track_caller]
fn assert_xs(actual: &[f32], expected: &[f32], what: &str) {
    assert!(
        actual.len() == expected.len() && actual.iter().zip(expected).all(|(a, b)| near(*a, *b)),
        "{what}: {actual:?} は {expected:?} のはず"
    );
}

/// 声の大きさのグラフの矩形 (橙) の (左端, 右端, 高さ)。 x は右の領域の左端から。 左から順。
fn graph_quads(fixture: &Fixture) -> Vec<(f32, f32, f32)> {
    let left = fixture.vocal_area().left();
    let orange = Color32::from_rgba_unmultiplied(0xFF, 0x9F, 0x45, GRAPH_ORANGE_ALPHA);
    let mut quads: Vec<(f32, f32, f32)> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Mesh(mesh) if mesh.vertices.iter().all(|vertex| vertex.color == orange) => {
                Some(mesh)
            }
            _ => None,
        })
        .flat_map(|mesh| {
            mesh.vertices
                .chunks(4)
                .map(|quad| {
                    let mut rect = Rect::NOTHING;
                    for vertex in quad {
                        rect.extend_with(vertex.pos);
                    }
                    (rect.left() - left, rect.right() - left, rect.height())
                })
                .collect::<Vec<_>>()
        })
        .collect();
    quads.sort_by(|a, b| a.0.total_cmp(&b.0));
    quads
}

/// 隙間なく続く同じ高さの矩形をつないだ、(左端, 右端, 高さ) の列。
fn graph_runs(fixture: &Fixture) -> Vec<(f32, f32, f32)> {
    let mut runs: Vec<(f32, f32, f32)> = Vec::new();
    for (left, right, height) in graph_quads(fixture) {
        match runs.last_mut() {
            Some(run) if near(run.1, left) && near(run.2, height) => run.1 = right,
            _ => runs.push((left, right, height)),
        }
    }
    runs
}

#[track_caller]
fn assert_runs(fixture: &Fixture, expected: &[(f32, f32, f32)]) {
    let actual = graph_runs(fixture);
    let same = |a: f32, b: f32| (a - b).abs() < 1e-2;
    assert!(
        actual.len() == expected.len()
            && actual
                .iter()
                .zip(expected)
                .all(|(a, b)| same(a.0, b.0) && same(a.1, b.1) && same(a.2, b.2)),
        "声の大きさのグラフ {actual:?} は {expected:?} のはず"
    );
}

/// 無声区間の帯の x の範囲 (右の領域の左端から)。
fn band_ranges(fixture: &Fixture) -> Vec<(f32, f32)> {
    let left = fixture.vocal_area().left();
    fixture
        .rect_shapes()
        .iter()
        .filter(|shape| shape.stroke.color == BAND_OUTLINE)
        .map(|shape: &RectShape| (shape.rect.left() - left, shape.rect.right() - left))
        .collect()
}

#[track_caller]
fn assert_ranges(actual: &[(f32, f32)], expected: &[(f32, f32)], what: &str) {
    assert!(
        actual.len() == expected.len()
            && actual
                .iter()
                .zip(expected)
                .all(|(a, b)| near(a.0, b.0) && near(a.1, b.1)),
        "{what}: {actual:?} は {expected:?} のはず"
    );
}

/// Ctrl+ホイールで奥へ `notches` 段 (4 段で 2 倍) 拡大して、表示の始まりを `start` 秒にする。
fn zoom_view(fixture: &mut Fixture, notches: f32, pixels_per_second: f64, start: f64) {
    let pos = fixture.vocal_pos(500.0, 100.0);
    fixture.hover(pos);
    fixture.lines(-notches, CTRL);
    fixture.harness.state_mut().set_view_start(Seconds(start));
    fixture.harness.run();
    assert_close(
        fixture.app().viewport().pixels_per_second,
        pixels_per_second,
        "横の拡大率",
    );
}

// ---- W3: 音符の本体と当たり判定 ----

#[test]
fn w3_a_moved_note_and_its_stretched_neighbor_are_drawn_and_hit_at_the_resolved_positions() {
    let mut fixture = attached_scene("w3-attached");
    assert_bodies(
        &fixture,
        note_fill(),
        &[(110.0, 210.0, 33.5), (210.0, 300.0, 33.5)],
    );
    // 手で直した線は、手で決めた音符 1 の本体の左端から右端まで
    assert_ranges(
        &manual_line_ranges(&fixture),
        &[(110.0, 210.0)],
        "手で直した線",
    );
    // 左端 110 と右端 300 の内側は当たり、外側は外れる。 もとの位置 (100〜110) は空いた場所
    assert_click_selects(&mut fixture, 109.5, 41.5, &[]);
    assert_click_selects(&mut fixture, 110.5, 41.5, &[1]);
    assert_click_selects(&mut fixture, 209.5, 41.5, &[1]);
    assert_click_selects(&mut fixture, 210.5, 41.5, &[2]);
    assert_click_selects(&mut fixture, 299.5, 41.5, &[2]);
    assert_click_selects(&mut fixture, 300.5, 41.5, &[]);
    // ホバーも同じ四角で当たる
    assert_eq!(hover_at(&mut fixture, 109.5, 41.5), Vec::<String>::new());
    assert_eq!(hover_at(&mut fixture, 110.5, 41.5), ["元の高さ C4"]);
    assert_eq!(hover_at(&mut fixture, 299.5, 41.5), ["元の高さ C4"]);
    assert_eq!(hover_at(&mut fixture, 300.5, 41.5), Vec::<String>::new());
    // 右クリックも同じ。 左端 110 と右端 300 の外は、何も選ばず、メニューも開かない
    for x in [109.5, 300.5] {
        right_click(&mut fixture, x, 41.5);
        assert_eq!(fixture.selected_note_ids(), ids(&[]), "{x}");
        assert!(!egui::Popup::is_any_open(&fixture.harness.ctx), "{x}");
    }
    // 205 はもとの位置では音符 2 (200 から) で、今は音符 1。 210.5 は音符 2 の左端の内側
    for (x, expected) in [(205.0, 1), (210.5, 2)] {
        right_click(&mut fixture, x, 41.5);
        assert_eq!(fixture.selected_note_ids(), ids(&[expected]), "{x}");
        assert!(egui::Popup::is_any_open(&fixture.harness.ctx), "{x}");
        fixture.press_key_in_one_frame(NONE, Key::Escape);
        assert!(!egui::Popup::is_any_open(&fixture.harness.ctx), "{x}");
    }
}

#[test]
fn w3_the_check_is_drawn_at_the_left_end_of_the_resolved_body() {
    // `attached_scene` の音符に自動補正の値を持たせる (時間の手の値だけの音符にも、チェックは付く)。 本体の左端は
    // 110 と 210 で、もとの位置の 100 と 200 ではない
    let corrected = |mut note: Note| {
        note.center.auto = Some(Cents(6000.0));
        note
    };
    let mut fixture = scene(
        "w3-check",
        vec![
            corrected(moved(note(1, 48000, 48000, 6000.0, 1.0), 52800, 48000)),
            corrected(note(2, 96000, 48000, 6000.0, 1.0)),
        ],
        Some(voiced_at(&[(200, 600)])),
    );
    fixture.set_record(Some(AutoPitchRecord {
        keys: [(TrackId(1), None)].into(),
        reanalyzed: false,
    }));
    let origin = fixture.vocal_area().min.to_vec2();
    let mut checks: Vec<Vec<Pos2>> = fixture
        .path_shapes()
        .iter()
        .filter(|path| {
            path.stroke.color == ColorMode::Solid(CHECK_GREEN)
                && !path.closed
                && path.points.len() == 3
        })
        .map(|path| path.points.iter().map(|point| *point - origin).collect())
        .collect();
    checks.sort_by(|a, b| a[0].x.total_cmp(&b[0].x));
    assert_eq!(checks.len(), 2, "{checks:?}");
    // チェックは、本体の左端から 3 px の位置から始まる 3 点
    for (points, left) in checks.iter().zip([110.0, 210.0]) {
        let expected = [(left + 3.0, 41.5), (left + 6.5, 45.0), (left + 12.0, 38.0)];
        for (point, (x, y)) in points.iter().zip(expected) {
            assert!(
                near(point.x, x) && near(point.y, y),
                "{points:?} は左端 {left} のチェックのはず"
            );
        }
    }
}

#[test]
fn w3_the_range_drag_selects_the_notes_at_the_resolved_positions() {
    let mut fixture = attached_scene("w3-range");
    // 空いた場所 (本体の下) から右上へ引く。 (四角の x の範囲, 選ばれる音符)
    for (left, right, expected) in [
        // もとの位置では音符 1 (100 から)、今は空いた場所
        (102.0, 108.0, &[][..]),
        // もとの位置では音符 2 (200 から)、今は音符 1 (210 まで)
        (202.0, 208.0, &[1][..]),
        (212.0, 218.0, &[2][..]),
    ] {
        let (from, to) = (
            fixture.vocal_pos(left, 70.0),
            fixture.vocal_pos(right, 40.0),
        );
        fixture.drag(from, to);
        assert_eq!(
            fixture.selected_note_ids(),
            ids(expected),
            "{left}..{right}"
        );
    }
}

#[test]
fn w3_a_note_that_hits_the_limit_is_drawn_and_hit_at_the_resolved_position_not_at_the_value() {
    // 音符 1 (48000..96000) を開始 192000 に動かす。 後ろの音符 2 (144000..192000) は手で決めていないので動かない。
    // 間 96000..144000 は全体が無音で、縮む限界は 240 (音符の直後) + 240 (最も静かな所に残すつなぎ) = 480。 音符 1 の
    // 終わりは 143520 まで。 開始は 143520 − 最短の長さ (出だし 2400 + 残す母音 2400) = 138720 まで → (138720, 4800)、x 289〜299。
    // 値のとおりなら x 400〜500
    let mut fixture = scene(
        "w3-limit",
        vec![
            moved(note(1, 48000, 48000, 6000.0, 1.0), 192_000, 48000),
            note(2, 144_000, 48000, 6000.0, 1.0),
        ],
        Some(voiced_at(&[(200, 400), (600, 800)])),
    );
    assert_bodies(
        &fixture,
        note_fill(),
        &[(289.0, 299.0, 33.5), (300.0, 400.0, 33.5)],
    );
    assert_click_selects(&mut fixture, 288.5, 41.5, &[]);
    assert_click_selects(&mut fixture, 289.5, 41.5, &[1]);
    assert_click_selects(&mut fixture, 298.5, 41.5, &[1]);
    assert_click_selects(&mut fixture, 299.5, 41.5, &[]);
    assert_click_selects(&mut fixture, 450.0, 41.5, &[]);
}

// ---- W4: カーブ、声の大きさのグラフ、無声区間の帯 ----

#[test]
fn w4_the_curve_graph_and_unvoiced_band_follow_a_stretched_vowel() {
    // 音符 48000..96000 (フレーム 200..400)。 中の 72000..76800 (300..320) は無声。 長さを 88800 にする。
    // 出だし 48000..50400 は 1:1、伸ばし部分 50400..72000 と 76800..96000 の合計 40800 が 81600 (2 倍) になり、
    // 無声の 4800 は 1:1。 区分の境 (元 → 出力 → x): 48000→48000→100、50400→50400→105、72000→93600→195、
    // 76800→98400→205、96000→136800→285
    let frames = frames_of(|i| match i {
        200..=209 => (FrameClass::Voiced, -30.0, 6000.0 + (i - 200) as f64),
        210..=299 => (FrameClass::Voiced, -20.0, 6000.0 + (i - 200) as f64),
        300..=319 => (FrameClass::Unvoiced, -40.0, 0.0),
        320..=399 => (FrameClass::Voiced, -10.0, 6000.0 + (i - 200) as f64),
        _ => (FrameClass::Silence, -60.0, 0.0),
    });
    let fixture = scene(
        "w4-vowel",
        vec![moved(note(1, 48000, 48000, 6000.0, 1.0), 48000, 88800)],
        Some(frames),
    );
    assert_bodies(&fixture, note_fill(), &[(100.0, 285.0, 33.5)]);
    // カーブ: フレーム 200〜299 は、出だし (200〜210) が 0.5 px ずつ、伸ばし部分が 1 px ずつ。 320〜399 は 1 px ずつ
    let first: Vec<f32> = (0..100u16)
        .map(|k| {
            if k <= 10 {
                100.0 + 0.5 * f32::from(k)
            } else {
                105.0 + f32::from(k - 10)
            }
        })
        .collect();
    let second: Vec<f32> = (0..80u16).map(|k| 205.0 + f32::from(k)).collect();
    let xs = curve_xs(&fixture);
    assert_eq!(xs.len(), 2, "無声の所で切れる");
    assert_xs(&xs[0], &first, "前のカーブ");
    assert_xs(&xs[1], &second, "後ろのカーブ");
    // グラフの高さは (dB + 60) ÷ 60 × 56: −30 → 28、−20 → 37.333、−40 → 18.667、−10 → 46.667
    assert_runs(
        &fixture,
        &[
            (100.0, 105.0, 28.0),
            (105.0, 195.0, 37.333),
            (195.0, 205.0, 18.667),
            (205.0, 285.0, 46.667),
        ],
    );
    assert_ranges(&band_ranges(&fixture), &[(195.0, 205.0)], "無声区間の帯");
}

/// 間を縮める場面の解析のフレーム。 音符 1 はフレーム 200..400、音符 2 は 600..800 (−20 dBFS)。 間 400..600 は、
/// 450..550 (108000..132000) だけが静か (−46 dBFS)、ほかは −30 dBFS。 `unvoiced` のフレームは無声で、ほかは有声
/// (間の分類は時間マップに効かないので、間にもカーブを描く)。
fn gap_frames(unvoiced: Range<usize>) -> AnalysisFrames {
    frames_of(|i| {
        let db = match i {
            200..=399 | 600..=799 => -20.0,
            450..=549 => -46.0,
            400..=599 => -30.0,
            _ => return (FrameClass::Silence, -60.0, 0.0),
        };
        if unvoiced.contains(&i) {
            (FrameClass::Unvoiced, db, 0.0)
        } else {
            (FrameClass::Voiced, db, 6000.0)
        }
    })
}

/// 音符 1 (48000..96000) を +12000 (25 px) 動かし、音符 2 (144000..192000) との間を縮める場面。
///
/// 解決: 音符 1 は (60000, 48000) → x 125〜225、音符 2 は動かない (x 300〜400)。 間 96000..144000 は、最も静かな所
/// 108000..132000 (24000) が 120000..132000 (12000) に縮む。 区分の境 (元 → 出力 → x): 96000→108000→225、
/// 108000→120000→250、132000→132000→275、144000→144000→300。
fn shrunk_gap_scene(label: &str, unvoiced: Range<usize>) -> Fixture {
    scene(
        label,
        vec![
            moved(note(1, 48000, 48000, 6000.0, 1.0), 60000, 48000),
            note(2, 144_000, 48000, 6000.0, 1.0),
        ],
        Some(gap_frames(unvoiced)),
    )
}

#[test]
fn w4_the_curve_graph_and_unvoiced_band_follow_a_shrunk_gap() {
    // 静かな所の中の 115200..124800 (フレーム 480..520) を無声にする。 縮んだ所では半分の幅になる
    let fixture = shrunk_gap_scene("w4-gap", 480..520);
    assert_bodies(
        &fixture,
        note_fill(),
        &[(125.0, 225.0, 33.5), (300.0, 400.0, 33.5)],
    );
    // 115200 → 120000 + 7200 ÷ 2 = 123600 → x 257.5、124800 → 128400 → x 267.5
    assert_ranges(&band_ranges(&fixture), &[(257.5, 267.5)], "無声区間の帯");
    let xs = curve_xs(&fixture);
    assert_eq!(xs.len(), 2, "無声の所で切れる");
    // 前のカーブはフレーム 200 (x 125) から 479 (114960 → 123480、x 257.25) まで、後ろは 520 (x 267.5) から
    // 799 (191760、x 399.5) まで
    let ends = |xs: &[f32]| [xs[0], xs[xs.len() - 1]];
    assert_xs(&ends(&xs[0]), &[125.0, 257.25], "前のカーブの両端");
    assert_xs(&ends(&xs[1]), &[267.5, 399.5], "後ろのカーブの両端");
    // 区分の境のフレーム (400、450、550) の点
    for (index, x) in [(0, 225.0), (0, 250.0), (1, 275.0)] {
        assert!(
            xs[index].iter().any(|actual| near(*actual, x)),
            "x {x} の点がある: {:?}",
            xs[index]
        );
    }
    // グラフの高さは −20 → 37.333、−30 → 28、−46 → 13.067
    assert_runs(
        &fixture,
        &[
            (125.0, 225.0, 37.333),
            (225.0, 250.0, 28.0),
            (250.0, 275.0, 13.067),
            (275.0, 300.0, 28.0),
            (300.0, 400.0, 37.333),
        ],
    );
}

// ---- W5: 半透明の音符 ----

#[test]
fn w5_an_overlay_uses_its_own_time_map_and_offset() {
    let mut fixture = Fixture::new("w5-overlay");
    for name in ["cover0.wav", "cover1.wav"] {
        fixture.load_wav(name, RATE, RATE as usize * 10);
    }
    fixture.calibrate_default(Some(1000.0));
    // 表示対象: 音符 A を +9600 (20 px) 動かす → x 120〜220
    fixture.install_analysis_on(
        0,
        vec![moved(note_a(), 57600, 48000)],
        Some(voiced_at(&[(200, 400)])),
    );
    // 半透明の音符のトラック: 音符 11 (96000..144000) を開始 288000 に動かし、後ろの音符 12 (192000..240000) は動かさない。
    // W3 の限界の場面と同じ規則で、音符 11 は (186720, 4800)。 開始位置補正 24000 を足して x 439〜449、音符 12 は
    // x 450〜550。 値のとおりなら音符 11 は x 650〜750
    fixture.install_analysis_on(
        1,
        vec![
            moved(note(11, 96000, 48000, 5900.0, 1.0), 288_000, 48000),
            note(12, 192_000, 48000, 5900.0, 1.0),
        ],
        Some(voiced_at(&[(400, 600), (800, 1000)])),
    );
    let overlay = fixture.track_id(1);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track: overlay,
        samples: FrameOffset(24000),
    }));
    fixture.harness.run();
    fixture.scroll_vocal_to(SCROLL_NOTCHES);

    assert_bodies(
        &fixture,
        overlay_fill(),
        &[(439.0, 449.0, 52.5), (450.0, 550.0, 52.5)],
    );
    // 表示対象の時間の編集と開始位置補正は、そのトラックだけに効く
    assert_bodies(&fixture, note_fill(), &[(120.0, 220.0, 33.5)]);

    // クリックも同じ四角で当たる。 値の位置 (650〜750) は空いた場所
    let pos = fixture.vocal_pos(700.0, 60.0);
    fixture.click_at(pos);
    assert_ne!(fixture.app().selected_track(), Some(overlay));
    let pos = fixture.vocal_pos(444.0, 60.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().selected_track(), Some(overlay));
}

// ---- W6: 伸び縮みした所だけが見えるとき ----

#[test]
fn w6_zoomed_into_a_stretched_vowel_the_curve_and_graph_reach_both_edges() {
    // 音符 48000..96000 の長さを 93600 にする: 出だし 2400 は 1:1、伸ばし部分 50400..96000 が 50400..141600 (2 倍)
    let mut fixture = scene(
        "w6-vowel",
        vec![moved(note(1, 48000, 48000, 6000.0, 1.0), 48000, 93600)],
        Some(voiced_at(&[(200, 400)])),
    );
    // 3200 px/秒で 2.0 秒から: 見えるのは出力 96000..111000 = 元 73200..80700。 前後 1 つを足したフレーム 304..=338 は、
    // 1 フレームが 32 px で x −32〜1056
    zoom_view(&mut fixture, 20.0, 3200.0, 2.0);
    let xs = curve_xs(&fixture);
    let expected: Vec<f32> = (0..35u16).map(|k| -32.0 + 32.0 * f32::from(k)).collect();
    assert_eq!(xs.len(), 1);
    assert_xs(&xs[0], &expected, "カーブ");
    // グラフは、領域に掛かるフレーム 305..=336 の 32 個。 右端の列は領域の外 8 px で止まる
    let quads = graph_quads(&fixture);
    assert_eq!(quads.len(), 32);
    assert_runs(&fixture, &[(0.0, 1008.0, 37.333)]);
}

#[test]
fn w6_zoomed_into_a_shrunk_gap_the_curve_and_graph_reach_both_edges() {
    let mut fixture = shrunk_gap_scene("w6-gap", 0..0);
    // 6400 px/秒で 2.551 秒から: 見えるのは出力 122448..129948 = 元 112896..127896 (縮めた間の中。 端はフレームの境に
    // 当たらない)。 前後 1 つを足したフレーム 469..=534 は、1 フレームが 16 px で x −22.4〜1017.6
    zoom_view(&mut fixture, 24.0, 6400.0, 2.551);
    let xs = curve_xs(&fixture);
    let expected: Vec<f32> = (0..66u16).map(|k| -22.4 + 16.0 * f32::from(k)).collect();
    assert_eq!(xs.len(), 1);
    assert_xs(&xs[0], &expected, "カーブ");
    // グラフは、領域に掛かるフレーム 470..=532 の 63 個 (x −6.4〜1001.6)
    let quads = graph_quads(&fixture);
    assert_eq!(quads.len(), 63);
    assert_runs(&fixture, &[(-6.4, 1001.6, 13.067)]);
}

// ---- W8: フレームの値がないトラックと、トランザクションの間 ----

#[test]
fn w8_without_analysis_frames_a_manual_note_stays_at_the_source_position() {
    let mut fixture = scene(
        "w8-noframes",
        vec![moved(note(1, 48000, 48000, 6000.0, 1.0), 52800, 48000)],
        None,
    );
    assert_bodies(&fixture, note_fill(), &[(100.0, 200.0, 33.5)]);
    assert_click_selects(&mut fixture, 200.5, 41.5, &[]);
    assert_click_selects(&mut fixture, 100.5, 41.5, &[1]);
}

#[test]
fn w8_a_transaction_keeps_the_resolved_positions() {
    let mut fixture = attached_scene("w8-transaction");
    // 音高のドラッグの間 (仮の版): 掴んだ音符 2 は 1 半音 (19 px) 上がり、横の位置は解決した後のまま
    let from = fixture.vocal_pos(250.0, 41.5);
    let to = fixture.vocal_pos(250.0, 22.5);
    fixture.press_with(from, NONE);
    fixture.move_to(to);
    fixture.move_to(to);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    assert_bodies(
        &fixture,
        note_fill(),
        &[(110.0, 210.0, 33.5), (210.0, 300.0, 14.5)],
    );
    fixture.release_with(to, NONE);
    fixture.harness.run();

    // 開始位置補正のドラッグの間: 解決した後の位置に、仮の版の補正 4800 (10 px) を足す
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().begin_transaction());
    fixture
        .session_mut()
        .update_transaction(Command::SetOffset {
            track,
            samples: FrameOffset(4800),
        });
    fixture.harness.run();
    assert_bodies(
        &fixture,
        note_fill(),
        &[(120.0, 220.0, 33.5), (220.0, 310.0, 14.5)],
    );
}
