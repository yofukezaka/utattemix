//! 補正の結果の表示の画面のテスト。 f072 の検証項目 C1 (元の位置の線をやめた) と K1〜K5 (半音に合った音符のチェック)
//! (feature doc `docs/superpowers/specs/2026-12-15-f072-correction-result-display.md`)。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音、縦の表示位置 880 px)。 1 px = 480 サンプル。 位置は右の領域の左上から測った px で書く。
//! 中心 6000 セントの音符の本体は y 33.5〜49.5 (中心 y 41.5)。
//!
//! チェックは、色 `#5FD38D` の開いた 3 点の `Shape::Path` (線の太さ 2 px)。 点は、本体の左端 L・縦の中央 C から
//! `(L+3, C)`、`(L+6.5, C+3.5)`、`(L+12, C−3.5)`。 本体の範囲で切る。

use egui::epaint::{ColorMode, PathShape};
use egui::{Rect, Stroke};
use vox_core::{
    AutoPitchRecord, Cents, Command, FrameCount, KeyMode, MusicalKey, NoteId, OutputSpan,
    SourceFrame,
};

use super::note_selection::{at, ids};
use super::vocal_editor::{RATE, SCROLL_NOTCHES, frames_with_loudness, near, note};
use super::*;

/// チェックの色 (`theme::DONE_GREEN`)。
const CHECK_GREEN: Color32 = Color32::from_rgb(0x5F, 0xD3, 0x8D);
/// f063 の元の位置の線の色 (`#C8CCD6` の不透明度 0.5 = 128)。 いまは描かない。
const OLD_LINE_COLOR: Color32 = Color32::from_rgba_unmultiplied_const(0xC8, 0xCC, 0xD6, 0x80);
/// 手で直した線の色 (白の不透明度 0.6 = 153)。
const MANUAL_LINE_COLOR: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 153);

/// 識別子 `id`、左端 `left` px・幅 `width` px (開始 `left` × 480 サンプル)、`base` が 6000 セントで `auto` が `auto` の音符。
fn corrected(id: u64, left: i64, width: u64, auto: Option<f64>) -> vox_core::Note {
    let mut corrected = note(id, left * 480, width * 480, 6000.0, 1.0);
    corrected.center.auto = auto.map(Cents);
    corrected
}

/// 補正の記録 (キーなし)。
fn record() -> Option<AutoPitchRecord> {
    Some(AutoPitchRecord {
        key: None,
        reanalyzed: false,
    })
}

/// `notes` を置いた共通の場面。 `with_record` が真なら補正の記録も置く。
fn scene(label: &str, notes: Vec<vox_core::Note>, with_record: bool) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.install_analysis(notes, Some(frames_with_loudness(|_| -30.0)));
    if with_record {
        fixture.set_record(record());
    }
    fixture
}

/// 歌ってみたボーカルを 2 本置いた場面 (表示対象は先頭のトラック)。 補正の記録を置く。
fn two_track_scene(
    label: &str,
    first: Vec<vox_core::Note>,
    second: Vec<vox_core::Note>,
) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_wav("cover0.wav", RATE, RATE as usize * 10);
    fixture.load_wav("cover1.wav", RATE, RATE as usize * 10);
    fixture.calibrate_default(Some(1000.0));
    fixture.install_analysis_on(0, first, None);
    fixture.install_analysis_on(1, second, None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.set_record(record());
    fixture
}

impl Fixture {
    /// チェック (色 `#5FD38D` の開いた 3 点の `Shape::Path`) を、描いた順に `(切る範囲, 図形)` で返す。 画面の座標。
    fn check_shapes(&self) -> Vec<(Rect, PathShape)> {
        self.clipped_shapes()
            .into_iter()
            .filter_map(|(clip, shape)| match shape {
                Shape::Path(path)
                    if path.stroke.color == ColorMode::Solid(CHECK_GREEN)
                        && !path.closed
                        && path.points.len() == 3 =>
                {
                    Some((clip, path))
                }
                _ => None,
            })
            .collect()
    }

    /// チェックの 3 点を、右の領域の左上から測った px にしたもの。 x の小さい順。
    fn check_points(&self) -> Vec<Vec<Pos2>> {
        let origin = self.vocal_area().min.to_vec2();
        let mut found: Vec<Vec<Pos2>> = self
            .check_shapes()
            .iter()
            .map(|(_, path)| path.points.iter().map(|point| *point - origin).collect())
            .collect();
        found.sort_by(|a, b| a[0].x.total_cmp(&b[0].x));
        found
    }

    /// チェックの数。
    fn check_count(&self) -> usize {
        self.check_shapes().len()
    }

    /// チェックを持つ音符の本体の左端 (チェックの左端の点の x − 3)。 右の領域の左端から。 小さい順。
    fn check_note_lefts(&self) -> Vec<f32> {
        self.check_points()
            .iter()
            .map(|points| points[0].x - 3.0)
            .collect()
    }

    /// 元の位置の線の色の線分の数。
    fn old_line_count(&self) -> usize {
        self.segments()
            .iter()
            .filter(|(_, stroke)| stroke.color == OLD_LINE_COLOR)
            .count()
    }

    /// 手で直した線 (白の不透明度 0.6 の、4 頂点の閉じた多角形) の数。
    fn manual_line_count(&self) -> usize {
        self.path_shapes()
            .iter()
            .filter(|path| path.fill == MANUAL_LINE_COLOR && path.closed && path.points.len() == 4)
            .count()
    }

    /// 音符 `id` だけを選ぶ (先頭のトラック)。
    fn select_only_note(&mut self, id: u64) {
        let track = self.track_id(0);
        self.set_note_selection(|notes| notes.select_only(track, NoteId(id)));
    }
}

fn assert_lefts(actual: &[f32], expected: &[f32], what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}: {actual:?}");
    for (a, e) in actual.iter().zip(expected) {
        assert!(near(*a, *e), "{what}: {actual:?} は {expected:?} のはず");
    }
}

// ---- C1: 元の位置の線をやめた ----

#[test]
fn c1_no_original_position_line_is_drawn() {
    // 識別子 1: base 6000・auto 6100 (f063 で線があった音符)。 2: 選ぶ。 3: 無音。 4: 信頼度 0.2。 x は 100・200・300・400、幅 50
    let plain = corrected(1, 100, 50, Some(6100.0));
    let selected = corrected(2, 200, 50, Some(6100.0));
    let mut muted = corrected(3, 300, 50, Some(6100.0));
    muted.muted = true;
    let mut weak = corrected(4, 400, 50, Some(6100.0));
    weak.confidence = 0.2;
    let mut fixture = scene("c1", vec![plain, selected, muted, weak], true);
    fixture.select_only_note(2);
    assert_eq!(fixture.old_line_count(), 0, "元の位置の線がない");

    // auto == base の音符の版でも 0 本
    let same = corrected(1, 100, 50, Some(6000.0));
    let fixture = scene("c1-same", vec![same], true);
    assert_eq!(fixture.old_line_count(), 0);
}

// ---- K1: 半音に合ったチェック ----

#[test]
fn k1_check_is_drawn_within_5_cents_without_key() {
    // 識別子 1 (x 100〜150): auto 6005.0 (5 セントちょうど)。 識別子 2 (x 200〜250): auto 6005.1
    let near_enough = corrected(1, 100, 50, Some(6005.0));
    let too_far = corrected(2, 200, 50, Some(6005.1));
    let fixture = scene("k1-5", vec![near_enough, too_far], true);
    assert_eq!(fixture.check_count(), 1);
    assert_lefts(&fixture.check_note_lefts(), &[100.0], "識別子 1 の側");
    let area = fixture.vocal_area();
    let shape = &fixture.check_shapes()[0].1;
    assert!(
        near(shape.points[0].x, area.left() + 103.0),
        "{:?}",
        shape.points
    );

    // 下側も同じ (5 セント下はあり、5.1 セント下はなし)
    let below = corrected(1, 100, 50, Some(5995.0));
    let too_low = corrected(2, 200, 50, Some(5994.9));
    let fixture = scene("k1-5-below", vec![below, too_low], true);
    assert_lefts(&fixture.check_note_lefts(), &[100.0], "下側");
}

#[test]
fn k1_check_has_the_shape_of_three_points_and_a_two_px_stroke() {
    let fixture = scene("k1-shape", vec![corrected(1, 100, 50, Some(6000.0))], true);
    let points = fixture.check_points();
    assert_eq!(points.len(), 1);
    let expected = [(103.0, 41.5), (106.5, 45.0), (112.0, 38.0)];
    for (point, (x, y)) in points[0].iter().zip(expected) {
        assert!(
            (point.x - x).abs() < 0.01 && (point.y - y).abs() < 0.01,
            "{:?} は ({x}, {y}) のはず",
            points[0]
        );
    }
    let stroke = fixture.check_shapes()[0].1.stroke.clone();
    assert_eq!(stroke.width, 2.0);
    assert_eq!(stroke.color, ColorMode::Solid(CHECK_GREEN));
}

#[test]
fn k1_with_key_only_scale_notes_get_the_check() {
    // ドキュメントのキー C major。 識別子 1 (x 100〜150): auto 6200 (D4。 キーの音)。 識別子 2 (x 200〜250): auto 6100 (C#4。 外れる)
    let mut fixture = scene(
        "k1-key",
        vec![
            corrected(1, 100, 50, Some(6200.0)),
            corrected(2, 200, 50, Some(6100.0)),
        ],
        true,
    );
    fixture.set_key(MusicalKey::new(0, KeyMode::Major));
    assert_lefts(&fixture.check_note_lefts(), &[100.0], "C major");

    // キーなしに戻すと、どちらも半音に合う
    fixture.set_key(None);
    assert_lefts(&fixture.check_note_lefts(), &[100.0, 200.0], "キーなし");
}

// ---- K2: 手で直した音符・補正のない音符 ----

/// 左端 20 + 80 × (識別子 − 1) px、幅 40 px の、中心 6000 セントの音符 (auto 6000)。
fn row_note(id: u64) -> vox_core::Note {
    corrected(id, 20 + 80 * (id as i64 - 1), 40, Some(6000.0))
}

fn row_left(id: u64) -> f32 {
    20.0 + 80.0 * (id as f32 - 1.0)
}

#[test]
fn k2_unmoved_notes_get_the_check_and_hand_edited_notes_do_not() {
    let mut notes: Vec<vox_core::Note> = (1..=10u64).map(row_note).collect();
    let index = |id: u64| id as usize - 1;
    // 2: auto なし (base 6000)。 3: auto 6100 (補正済み。 半音の上なので、チェックあり)
    notes[index(2)].center.auto = None;
    notes[index(3)].center.auto = Some(Cents(6100.0));
    // 4: manual 6000。 5: 無音。 6: 揺れ 50%。 7: 揺れ 100%
    notes[index(4)].center.manual = Some(Cents(6000.0));
    notes[index(5)].muted = true;
    notes[index(6)].modulation_scale.manual = Some(0.5);
    notes[index(7)].modulation_scale.manual = Some(1.0);
    // 8: 開始位置・長さの手動値だけ。 9: 境界の印だけ。 10: 音量の手動値だけ
    let span = notes[index(8)].timing.base;
    notes[index(8)].timing.manual = Some(OutputSpan {
        start: span.start,
        len: FrameCount(span.len.0),
    });
    notes[index(9)].boundaries_edited = true;
    notes[index(10)].gain_db.manual = Some(3.0);

    let fixture = scene("k2", notes, true);
    // 1・2・3・7・8・9・10 にあり、4・5・6 にない
    let expected: Vec<f32> = [1, 2, 3, 7, 8, 9, 10].into_iter().map(row_left).collect();
    assert_lefts(&fixture.check_note_lefts(), &expected, "チェックのある音符");
    // 識別子 8 は、手で直した線 (開始位置の手動値) も 1 本ある。 ほかに手で直した線を持つのは 4・5・6・7(揺れ 1.0 は
    // `manual` が `Some`)・9・10 の 6 本
    assert_eq!(fixture.manual_line_count(), 7);
}

#[test]
fn k2_an_unanalysed_note_in_a_track_with_auto_notes_gets_the_check_by_its_base() {
    // auto を持つ音符 (識別子 2) がトラックにあるので済みは真。 auto のない識別子 1 は base 6000 で判定する (あり)。
    // base 6040 の識別子 3 は auto なしで、5 セントを超えるので、なし
    let none = corrected(1, 100, 50, None);
    let some = corrected(2, 200, 50, Some(6100.0));
    let mut off = corrected(3, 300, 50, None);
    off.center.base = Cents(6040.0);
    let fixture = scene("k2-base", vec![none, some, off], true);
    assert_lefts(&fixture.check_note_lefts(), &[100.0, 200.0], "base で判定");
}

// ---- K3: 補正の済みの判定 ----

#[test]
fn k3_no_check_without_correction_applied() {
    // 記録なし・auto 6000 の音符
    let fixture = scene(
        "k3-no-record",
        vec![corrected(1, 100, 50, Some(6000.0))],
        false,
    );
    assert_eq!(fixture.check_count(), 0);

    // 記録あり・表示対象のトラックに auto なし (2 本目のトラックにだけ auto)
    let fixture = two_track_scene(
        "k3-other-track",
        vec![corrected(1, 100, 50, None)],
        vec![corrected(1, 200, 50, Some(6000.0))],
    );
    assert_eq!(fixture.check_count(), 0);

    // 記録あり・auto のある音符が 1 つ以上あれば、描く
    let fixture = scene(
        "k3-with-auto",
        vec![corrected(1, 100, 50, Some(6000.0))],
        true,
    );
    assert_eq!(fixture.check_count(), 1);
}

#[test]
fn k3_a_hand_edited_note_does_not_remove_the_check_of_the_others() {
    let mut edited = corrected(1, 100, 50, Some(6000.0));
    edited.center.manual = Some(Cents(6000.0));
    let other = corrected(2, 200, 50, Some(6000.0));
    let fixture = scene("k3-hand", vec![edited, other], true);
    assert_lefts(&fixture.check_note_lefts(), &[200.0], "手で直していない側");
}

#[test]
fn k3_check_disappears_after_clear_and_undo() {
    // 識別子 1: base 6040 (補正の対象)。 識別子 2: 描いたカーブを持つ音符で、補正の値 6000 を持つ (取り消しで残る)
    let plain = {
        let mut plain = corrected(1, 100, 50, None);
        plain.center.base = Cents(6040.0);
        plain
    };
    let curve = corrected(2, 200, 50, Some(6000.0));
    // 識別子 3: 手で直しておらず、補正の値なしで base 6000 (差 0)。 補正の記録がなければ、チェックを付けない
    let exact = corrected(3, 300, 50, None);
    let mut fixture = scene("k3-clear", vec![plain, curve, exact], false);
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::DrawNoteCurve {
        track,
        note: NoteId(2),
        points: vec![
            (SourceFrame(96_000 + 1000), Cents(6020.0)),
            (SourceFrame(96_000 + 2000), Cents(6030.0)),
        ],
    }));
    fixture.harness.run();
    assert_eq!(fixture.check_count(), 0, "補正の前");

    // 補正をかける: 識別子 1 は 6000 に動く。 識別子 3 も補正の値 6000 を持つ。 描いたカーブの音符 (手で直した) は出ない
    assert!(
        fixture
            .session_mut()
            .apply(Command::ApplyPitchCorrection { amount: 1.0 })
    );
    fixture.harness.run();
    assert_lefts(&fixture.check_note_lefts(), &[100.0, 300.0], "補正の後");

    // 取り消し: 記録が消えるのでチェックなし。 描いたカーブの音符の auto は残る
    assert!(fixture.session_mut().apply(Command::ClearPitchCorrection));
    fixture.harness.run();
    assert_eq!(fixture.check_count(), 0, "取り消しの後");
    assert!(
        fixture
            .track_at(0)
            .analysis
            .iter()
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes().iter())
            .any(|note| note.id == NoteId(2) && note.center.auto.is_some()),
        "描いたカーブの音符の補正の値は残る"
    );

    // Undo: 取り消しの前 (あり)。 もう一度 Undo: 補正の前 (なし)。 Redo: あり
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_lefts(&fixture.check_note_lefts(), &[100.0, 300.0], "Undo 1 回");
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(fixture.check_count(), 0, "Undo 2 回");
    assert!(fixture.session_mut().redo());
    fixture.harness.run();
    assert_lefts(&fixture.check_note_lefts(), &[100.0, 300.0], "Redo");
}

// ---- K4: 切り方、選択・信頼度の低さ、当たり判定 ----

#[test]
fn k4_check_is_clipped_to_the_body_and_drawn_on_selected_and_weak_notes() {
    // 識別子 1 (x 100〜150)、2 (x 200〜250。 選ぶ)、3 (x 300〜350。 信頼度 0.2)
    let plain = corrected(1, 100, 50, Some(6000.0));
    let selected = corrected(2, 200, 50, Some(6000.0));
    let mut weak = corrected(3, 300, 50, Some(6000.0));
    weak.confidence = 0.2;
    let mut fixture = scene("k4", vec![plain, selected, weak], true);
    fixture.select_only_note(2);
    assert_lefts(
        &fixture.check_note_lefts(),
        &[100.0, 200.0, 300.0],
        "選んだ音符・信頼度の低い音符にもある",
    );
    let area = fixture.vocal_area();
    let mut clips: Vec<Rect> = fixture
        .check_shapes()
        .into_iter()
        .map(|(clip, _)| clip)
        .collect();
    clips.sort_by(|a, b| a.left().total_cmp(&b.left()));
    for (clip, left) in clips.iter().zip([100.0, 200.0, 300.0]) {
        let body = Rect::from_min_max(
            Pos2::new(area.left() + left, area.top() + 33.5),
            Pos2::new(area.left() + left + 50.0, area.top() + 49.5),
        );
        assert!(
            body.expand(1e-3).contains_rect(*clip),
            "切る範囲 {clip:?} は本体 {body:?} に含まれる"
        );
    }

    // 幅 1 px の音符 (len 480): 図形があり、切る範囲の幅は 1 px 以下
    let thin = scene("k4-thin", vec![corrected(1, 100, 1, Some(6000.0))], true);
    let shapes = thin.check_shapes();
    assert_eq!(shapes.len(), 1, "幅 1 px の音符にもチェックの図形がある");
    assert!(shapes[0].0.width() <= 1.0 + 1e-3, "{:?}", shapes[0].0);
}

#[test]
fn k4_check_is_drawn_after_the_outline() {
    let fixture = scene("k4-order", vec![corrected(1, 100, 50, Some(6000.0))], true);
    let shapes = fixture.clipped_shapes();
    let outline = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Rect(rect)
            if rect.fill == Color32::TRANSPARENT
                && rect.stroke == Stroke::new(1.0, Color32::from_rgb(0xFF, 0x9F, 0x45)))
    });
    let check = shapes.iter().position(|(_, shape)| {
        matches!(shape, Shape::Path(path) if path.stroke.color == ColorMode::Solid(CHECK_GREEN))
    });
    assert!(
        outline.is_some() && check.is_some(),
        "{outline:?} {check:?}"
    );
    assert!(
        outline < check,
        "輪郭 {outline:?} のあとにチェック {check:?}"
    );
}

#[test]
fn k4_pressing_the_check_selects_the_note() {
    let mut fixture = scene(
        "k4-press",
        vec![
            corrected(1, 100, 50, Some(6000.0)),
            corrected(2, 200, 50, Some(6000.0)),
        ],
        true,
    );
    assert_eq!(fixture.check_count(), 2, "チェックがある");
    fixture.click_with(at(&fixture, 106.5, 41.5), NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

// ---- K5: 表示対象でないトラック ----

#[test]
fn k5_other_vocal_tracks_get_no_check() {
    // 表示対象 (先頭) の音符は x 100 と 300、2 本目の音符は x 200 と 400 (どちらも auto 6000)
    let fixture = two_track_scene(
        "k5",
        vec![
            corrected(1, 100, 50, Some(6000.0)),
            corrected(2, 300, 50, Some(6000.0)),
        ],
        vec![
            corrected(1, 200, 50, Some(6000.0)),
            corrected(2, 400, 50, Some(6000.0)),
        ],
    );
    assert_lefts(
        &fixture.check_note_lefts(),
        &[100.0, 300.0],
        "表示対象のトラックの音符の数だけ",
    );
}
