//! 補正の結果の表示の画面のテスト。 f072 の検証項目 C1 (元の位置の線をやめた) と K1〜K5 (緑のチェック)
//! (feature doc `docs/superpowers/specs/2026-12-15-f072-correction-result-display.md`)。 チェックがトラックのキーに
//! 従うことは、f129 の検証項目 A5。 チェックを補正と同じ目標の高さで付けることは、f168 の検証項目 P11〜P14
//! (feature doc `docs/superpowers/specs/2026-12-23-f168-pitch-target.md`)。
//!
//! 期待値は feature doc と実装計画の literal。 共通の場面は `app_tests/vocal_editor.rs` と同じ (48000 Hz、拡大率 100 px/秒、
//! 縦軸 19 px/半音、縦の表示位置 880 px)。 1 px = 480 サンプル。 位置は右の領域の左上から測った px で書く。
//! 中心 6000 セントの音符の本体は y 33.5〜49.5 (中心 y 41.5)。
//!
//! チェックは、色 `#5FD38D` の開いた 3 点の `Shape::Path` (線の太さ 2 px)。 点は、本体の左端 L・縦の中央 C から
//! `(L+3, C)`、`(L+6.5, C+3.5)`、`(L+12, C−3.5)`。 本体の範囲で切る。

use egui::epaint::{ColorMode, PathShape, RectShape};
use egui::{CornerRadius, Rect, Stroke};
use vox_core::PitchStrength;
use vox_core::{
    AutoPitchRecord, Cents, Command, FrameCount, KeyChoice, KeyMode, MusicalKey, NoteId,
    OutputSpan, SourceFrame, TrackCorrection, TrackId, TrackKey,
};

use super::fonts_layout::report_missing_app_fonts;
use super::note_selection::{at, ids};
use super::vocal_editor::{RATE, SCROLL_NOTCHES, frames_with_loudness, near, note};
use super::*;
use crate::auto_correction::notices;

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
        tracks: [(
            TrackId(1),
            TrackCorrection {
                key: None,
                timing: None,
            },
        )]
        .into(),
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

// ---- K1: 目標の高さに合ったチェック ----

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
    // ドキュメントのキー C major。 識別子 1 (x 100〜150): base・auto 6200 (D4。 キーの音)。 識別子 2 (x 200〜212): base・auto
    // 6100 (C#4。 外れる。 120 ms で 150 ms 未満なので、目標はキーの音の 6200)
    let mut fixture = scene(
        "k1-key",
        vec![
            based(1, 100, 50, 6200.0, Some(6200.0)),
            based(2, 200, 12, 6100.0, Some(6100.0)),
        ],
        true,
    );
    fixture.set_key(MusicalKey::new(0, KeyMode::Major));
    assert_lefts(&fixture.check_note_lefts(), &[100.0], "C major");

    // キーなしに戻すと、どちらも目標の高さに合う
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
    // 2: auto なし (base 6000)。 3: base・auto 6100 (補正済み。 目標の高さの上なので、チェックあり)
    notes[index(2)].center.auto = None;
    notes[index(3)].center.base = Cents(6100.0);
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
    let some = based(2, 200, 50, 6100.0, Some(6100.0));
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
    // 識別子 1: base 6040 (手で直していない音符)。 識別子 2: 描いたカーブを持つ音符で、補正の値 6000 を持つ (前の補正の後に
    // 手を入れた音符。 取り消しでも補正の値は消えるが、かけ直しで固定した高さの `center.manual` は残る)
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

    // 補正をかける: 識別子 1 は 6000 に動く。 識別子 3 も補正の値 6000 を持つ。 描いたカーブの音符 (手で直した) は出ない。
    // 識別子 2 は直前の高さ 6000 を `center.manual` に固定して新しい補正の値を書く
    assert!(fixture.session_mut().apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new()
    }));
    fixture.harness.run();
    assert_lefts(&fixture.check_note_lefts(), &[100.0, 300.0], "補正の後");

    // 取り消し: 記録が消えるのでチェックなし。 描いたカーブの音符の補正の値も消え、固定した `center.manual` は残る
    assert!(fixture.session_mut().apply(Command::ClearPitchCorrection));
    fixture.harness.run();
    assert_eq!(fixture.check_count(), 0, "取り消しの後");
    let after_clear: Vec<_> = fixture
        .track_at(0)
        .analysis
        .iter()
        .flat_map(|analysis| analysis.phrases.iter())
        .flat_map(|phrase| phrase.notes().iter())
        .map(|note| (note.id.0, note.center.auto, note.center.manual))
        .collect();
    assert_eq!(
        after_clear,
        vec![
            (1, None, None),
            (2, None, Some(Cents(6000.0))),
            (3, None, None)
        ],
        "描いたカーブの音符の補正の値も消え、固定した高さは残る"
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

// ---- f129: 表示対象のトラックの有効なキー ----

#[test]
fn f129_the_check_follows_the_effective_key_of_the_target_track() {
    // 6200 は C 長調だけに、6100 は Db 長調だけに含まれる。 表示対象 (先頭) は x 100 と 200、2 本目は x 300 と 400。
    // 解析値は補正の値と同じ。 どの音符も 120 ms (150 ms 未満) なので、キーにない半音は目標にならない
    let mut fixture = two_track_scene(
        "f129-check",
        vec![
            based(1, 100, 12, 6200.0, Some(6200.0)),
            based(2, 200, 12, 6100.0, Some(6100.0)),
        ],
        vec![
            based(1, 300, 12, 6200.0, Some(6200.0)),
            based(2, 400, 12, 6100.0, Some(6100.0)),
        ],
    );
    for (index, tonic) in [(0, 0), (1, 1)] {
        let track = fixture.track_id(index);
        let key = TrackKey::Own(KeyChoice::from(MusicalKey::new(tonic, KeyMode::Major)));
        assert!(
            fixture
                .session_mut()
                .apply(Command::SetTrackKey { track, key })
        );
    }
    fixture.harness.run();
    assert_lefts(
        &fixture.check_note_lefts(),
        &[100.0],
        "トラック 0 の C 長調。 重ねた音符には付かない",
    );

    fixture.click_row(1);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert_lefts(
        &fixture.check_note_lefts(),
        &[400.0],
        "トラック 1 の Db 長調。 重ねた音符には付かない",
    );
}

// ---- P11〜P14: 目標の高さでのチェック ----

/// C 長調。
fn c_major() -> Option<MusicalKey> {
    MusicalKey::new(0, KeyMode::Major)
}

impl Fixture {
    /// `index` 番目のトラックの音符の補正の値 (音符の順)。
    fn auto_values(&self, index: usize) -> Vec<Option<f64>> {
        self.track_at(index)
            .analysis
            .iter()
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes().iter())
            .map(|note| note.center.auto.map(|cents| cents.0))
            .collect()
    }

    /// 全体の補正を 100% でかける。
    fn apply_full_correction(&mut self) {
        assert!(self.session_mut().apply(Command::ApplyPitchCorrection {
            pitch: PitchStrength::Amount(1.0),
            timings: Vec::new()
        }));
        self.harness.run();
    }
}

#[test]
fn p11_every_unedited_note_is_checked_after_a_full_correction() {
    // C 長調。 1: 6030 → C4 (6000)。 2: 6110 は、キーにない C#4 (6100) に寄せる (差 10)。 3: 5730 → A3 (5700)。
    // 4: 100 ms の音符で、3 の 20 ms 後に続くので、3 と同じだけ (-30) 動いて 5545 (半音の上にいない)。
    // 5: 手で直した音符 (手の値は目標の高さと同じ)。 2 本目のトラックは表示対象でない
    let mut manual = based(5, 340, 40, 6030.0, None);
    manual.center.manual = Some(Cents(6000.0));
    let mut fixture = two_track_scene(
        "p11",
        vec![
            based(1, 20, 40, 6030.0, None),
            based(2, 100, 40, 6110.0, None),
            based(3, 200, 40, 5730.0, None),
            based(4, 242, 10, 5575.0, None),
            manual,
        ],
        vec![based(1, 400, 40, 6030.0, None)],
    );
    fixture.set_record(None);
    fixture.set_key(c_major());
    assert_eq!(fixture.check_count(), 0, "補正の前");

    fixture.apply_full_correction();
    assert_eq!(
        fixture.auto_values(0),
        [6000.0, 6100.0, 5700.0, 5545.0, 6000.0].map(Some)
    );
    assert_eq!(fixture.auto_values(1), [Some(6000.0)]);
    assert_lefts(
        &fixture.check_note_lefts(),
        &[20.0, 100.0, 200.0, 242.0],
        "100% の直後",
    );
}

#[test]
fn p11_the_check_uses_the_sample_rate_of_the_source() {
    // 2 の音符 (4800 フレーム) は、48000 Hz では 100 ms ちょうどで隣に従い (5545)、44100 Hz では約 108.8 ms で単独で
    // 決まる (5600)
    for (rate, follower) in [(44_100, 5600.0), (48_000, 5545.0)] {
        let mut fixture = Fixture::new(&format!("p11-rate-{rate}"));
        fixture.load_wav("cover.wav", rate, rate as usize * 10);
        fixture.calibrate_default(Some(1000.0));
        fixture.install_analysis(
            vec![
                note(1, 9_600, 19_200, 5730.0, 1.0),
                note(2, 28_800, 4_800, 5575.0, 1.0),
            ],
            None,
        );
        fixture.scroll_vocal_to(SCROLL_NOTCHES);

        fixture.apply_full_correction();
        assert_eq!(
            fixture.auto_values(0),
            [Some(5700.0), Some(follower)],
            "{rate} Hz"
        );
        assert_eq!(fixture.check_count(), 2, "{rate} Hz");
    }
}

#[test]
fn p12_the_checks_follow_the_current_key() {
    // 1〜40: 150 ms の音符 (解析値 5345 = F3 + 45)。 歌全体のずれは、C 長調では +45 (目標は F3 の 5300)、D 長調では向きが
    // 変わって -55 (目標は F#3 の 5400)。 41: 120 ms の音符 (解析値 5745)。 目標は、C 長調では 5700、D 長調では 5900
    let mut notes: Vec<_> = (1..=40u64)
        .map(|id| based(id, 20 + 16 * (id as i64 - 1), 15, 5345.0, None))
        .collect();
    notes.push(based(41, 660, 12, 5745.0, None));
    let mut fixture = scene("p12", notes, false);
    fixture.set_key(c_major());
    fixture.apply_full_correction();
    let corrected_values = fixture.auto_values(0);
    let mut expected_values = vec![Some(5300.0); 40];
    expected_values.push(Some(5700.0));
    assert_eq!(corrected_values, expected_values);
    assert_eq!(fixture.check_count(), 41, "C 長調");

    fixture.set_key(MusicalKey::new(2, KeyMode::Major));
    assert_eq!(fixture.check_count(), 0, "D 長調");
    assert_eq!(fixture.auto_values(0), corrected_values, "値は変わらない");

    fixture.set_key(c_major());
    assert_eq!(fixture.check_count(), 41, "C 長調に戻す");
}

#[test]
fn p13_uncorrected_notes_are_checked_by_their_analyzed_center() {
    // C 長調。 1 だけを補正する。 2〜7 は補正の値がなく、解析値と目標の高さの差で決まる。 目標は、2・3・6・7 が、
    // キーにない C#4 (6100)、4・5 が B3 (5900)。 差は、2・4・6 が 5 セントちょうど、3・5・7 が 5.1 セント
    let bases = [6030.0, 6105.0, 6105.1, 5895.0, 5894.9, 6095.0, 6094.9];
    let notes = bases
        .iter()
        .zip(1u64..)
        .map(|(&base, id)| based(id, 20 + 80 * (id as i64 - 1), 40, base, None))
        .collect();
    let mut fixture = scene("p13", notes, false);
    fixture.set_key(c_major());
    let track = fixture.track_id(0);
    assert!(
        fixture
            .session_mut()
            .apply(Command::ApplyPitchCorrectionToNotes {
                track,
                notes: ids(&[1]),
                amount: 1.0,
                timing: None
            })
    );
    fixture.harness.run();
    assert_eq!(
        fixture.auto_values(0),
        [Some(6000.0), None, None, None, None, None, None]
    );
    assert_lefts(
        &fixture.check_note_lefts(),
        &[20.0, 100.0, 260.0, 420.0],
        "解析値と目標の高さの差が 5 セント以内の音符",
    );
}

#[test]
fn p14_old_corrections_lose_the_check_without_a_notice() {
    // 前の規則 (音符ごとに、解析値に最も近いキーの音) で補正した値を持つ版。 2 の目標は、今はキーにない C#4 (6100)、
    // 4 の目標は、今は 3 に従う 5545
    let notes = vec![
        based(1, 20, 40, 6030.0, Some(6000.0)),
        based(2, 100, 40, 6110.0, Some(6200.0)),
        based(3, 200, 40, 5730.0, Some(5700.0)),
        based(4, 242, 10, 5575.0, Some(5500.0)),
    ];
    let mut fixture = scene("p14", notes, false);
    fixture.set_key(c_major());
    fixture.set_record(Some(AutoPitchRecord {
        tracks: [(
            TrackId(1),
            TrackCorrection {
                key: c_major(),
                timing: None,
            },
        )]
        .into(),
        reanalyzed: false,
    }));
    assert_lefts(&fixture.check_note_lefts(), &[20.0, 200.0], "かけ直しの前");
    assert_eq!(
        notices(
            fixture.session().document(),
            fixture.session().timing_is_off_the_lines()
        ),
        Vec::<&str>::new(),
        "知らせは出ない"
    );
    assert_eq!(
        fixture.auto_values(0),
        [6000.0, 6200.0, 5700.0, 5500.0].map(Some),
        "開いただけでは値は変わらない"
    );

    fixture.apply_full_correction();
    assert_eq!(
        fixture.auto_values(0),
        [6000.0, 6100.0, 5700.0, 5545.0].map(Some)
    );
    assert_lefts(
        &fixture.check_note_lefts(),
        &[20.0, 100.0, 200.0, 242.0],
        "かけ直しの後",
    );

    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_lefts(&fixture.check_note_lefts(), &[20.0, 200.0], "Undo");
}

// ---- H: ホバーの文 ----
//
// 文は、`painted_texts` のうち `元の高さ` で始まるもの。 中心 c セントの音符の本体の中央 y は 41.5 + (6000 − c) × 0.19
// (19 px/半音)。 5970 は 47.2、6005 は 40.55、6050 は 32.0、6100 は 22.5、6200 は 3.5。

/// 文の先頭。
const HOVER_TEXT_HEAD: &str = "元の高さ";

/// 識別子 `id`、左端 `left` px・幅 `width` px で、`base` と `auto` を持つ音符。
fn based(id: u64, left: i64, width: u64, base: f64, auto: Option<f64>) -> vox_core::Note {
    let mut based = corrected(id, left, width, auto);
    based.center.base = Cents(base);
    based
}

impl Fixture {
    /// いま描いている文 (`元の高さ` で始まるもの)。
    fn hover_texts(&self) -> Vec<String> {
        self.painted_texts()
            .into_iter()
            .filter(|text| text.starts_with(HOVER_TEXT_HEAD))
            .collect()
    }

    /// 右の領域の左上から測った (x, y) へポインターを置いたあとの文。
    pub(super) fn hover_texts_at(&mut self, x: f32, y: f32) -> Vec<String> {
        let pos = self.vocal_pos(x, y);
        self.hover(pos);
        self.hover_texts()
    }
}

#[test]
fn h0_before_correction_the_text_has_only_the_original_pitch() {
    // 記録なし: base 5970 → ずれあり、base 6000 → ずれなし
    let mut fixture = scene(
        "h0",
        vec![
            based(1, 100, 50, 5970.0, None),
            based(2, 300, 50, 6000.0, None),
        ],
        false,
    );
    assert_eq!(fixture.hover_texts_at(125.0, 47.2), ["元の高さ C4 -0.3"]);
    assert_eq!(fixture.hover_texts_at(325.0, 41.5), ["元の高さ C4"]);

    // 記録あり・表示対象のトラックに auto なし (ほかのトラックにだけ auto) でも、矢印なし
    let mut fixture = two_track_scene(
        "h0-other-track",
        vec![based(1, 100, 50, 5970.0, None)],
        vec![corrected(1, 200, 50, Some(6000.0))],
    );
    assert_eq!(fixture.hover_texts_at(125.0, 47.2), ["元の高さ C4 -0.3"]);
}

#[test]
fn h1_text_appears_only_inside_the_body_without_buttons() {
    // 本体 x 100〜150・y 33.5〜49.5
    let mut fixture = scene("h1-body", vec![corrected(1, 100, 50, None)], false);
    for (x, y) in [(100.0, 41.5), (150.0, 41.5), (125.0, 33.5), (125.0, 49.5)] {
        assert_eq!(fixture.hover_texts_at(x, y), ["元の高さ C4"], "({x}, {y})");
    }
    for (x, y) in [(99.0, 41.5), (151.0, 41.5), (125.0, 32.5), (125.0, 50.5)] {
        assert_eq!(
            fixture.hover_texts_at(x, y),
            Vec::<String>::new(),
            "({x}, {y})"
        );
    }

    // 本体の上で左ボタンを押している間は出ない。 離すと出る
    let pos = fixture.vocal_pos(125.0, 41.5);
    fixture.press_with(pos, NONE);
    fixture.harness.run();
    assert_eq!(fixture.hover_texts(), Vec::<String>::new(), "押している間");
    fixture.release_with(pos, NONE);
    fixture.harness.run();
    assert_eq!(fixture.hover_texts(), ["元の高さ C4"], "離したあと");
}

#[test]
fn h1_text_form_follows_the_correction_state() {
    // 識別子 1: base 5970。 補正の前の本体は y 39.2〜55.2、補正のあと (6000) は y 33.5〜49.5。 y 44 は両方の中
    let mut fixture = scene("h1-form", vec![based(1, 100, 50, 5970.0, None)], false);
    let track = fixture.track_id(0);
    assert_eq!(fixture.hover_texts_at(125.0, 44.0), ["元の高さ C4 -0.3"]);

    assert!(fixture.session_mut().apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new()
    }));
    fixture.harness.run();
    assert_eq!(fixture.hover_texts(), ["元の高さ C4 -0.3 → C4"], "補正の後");

    assert!(fixture.session_mut().apply(Command::ClearPitchCorrection));
    fixture.harness.run();
    assert_eq!(fixture.hover_texts(), ["元の高さ C4 -0.3"], "取り消しの後");
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts(),
        ["元の高さ C4 -0.3 → C4"],
        "取り消しを Undo"
    );
    assert!(fixture.session_mut().redo());
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts(),
        ["元の高さ C4 -0.3"],
        "取り消しを Redo"
    );

    // 補正そのものを Undo して補正の前の版に戻すと、矢印が消える
    assert!(fixture.session_mut().undo());
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts(),
        ["元の高さ C4 -0.3"],
        "補正そのものを Undo"
    );
    assert!(fixture.session_mut().redo());
    assert!(fixture.session_mut().redo());
    fixture.harness.run();

    // 補正の後に、全音符へ手で直した値を置いても、矢印が出る (本体は 6200 の位置 y −4.5〜11.5)
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert!(fixture.session_mut().apply(Command::SetNoteCenters {
        track,
        centers: vec![(NoteId(1), Cents(6200.0))],
    }));
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts_at(125.0, 3.5),
        ["元の高さ C4 -0.3 → D4\n手で直した音符"],
        "手で直した後"
    );

    // 「選択の補正を消す」で、表示対象のトラックの auto が 0 になったら、矢印なし
    let mut fixture = scene(
        "h1-clear-notes",
        vec![based(1, 100, 50, 5970.0, None)],
        false,
    );
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new()
    }));
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts_at(125.0, 44.0),
        ["元の高さ C4 -0.3 → C4"]
    );
    assert!(
        fixture
            .session_mut()
            .apply(Command::ClearPitchCorrectionOfNotes {
                track,
                notes: [NoteId(1)].into_iter().collect(),
                quantizes: Vec::new()
            })
    );
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts(),
        ["元の高さ C4 -0.3"],
        "auto が 0 の後"
    );
}

#[test]
fn h2_deviation_and_original_name_on_screen() {
    // 識別子 1・2・3 の中央 y は 6005.0 → 40.55、6004.9 → 40.569、6050.0 → 32.0。 左端は 100・300・500
    let mut fixture = scene(
        "h2",
        vec![
            based(1, 100, 50, 6005.0, None),
            based(2, 300, 50, 6004.9, None),
            based(3, 500, 50, 6050.0, None),
        ],
        false,
    );
    assert_eq!(fixture.hover_texts_at(125.0, 40.55), ["元の高さ C4 +0.1"]);
    assert_eq!(fixture.hover_texts_at(325.0, 40.57), ["元の高さ C4"]);
    assert_eq!(fixture.hover_texts_at(525.0, 32.0), ["元の高さ C#4 -0.5"]);
}

#[test]
fn h3_corrected_name_uses_the_effective_center() {
    // 識別子 1: base 5970・auto 5900 (本体の中央 y 60.5)。 2: base 6000・auto 6000 (41.5)。 3: manual 6200 (3.5)
    let mut manual = based(3, 500, 50, 5970.0, Some(5900.0));
    manual.center.manual = Some(Cents(6200.0));
    let mut fixture = scene(
        "h3",
        vec![
            based(1, 100, 50, 5970.0, Some(5900.0)),
            based(2, 300, 50, 6000.0, Some(6000.0)),
            manual,
        ],
        true,
    );
    assert_eq!(
        fixture.hover_texts_at(125.0, 60.5),
        ["元の高さ C4 -0.3 → B3"]
    );
    assert_eq!(fixture.hover_texts_at(325.0, 41.5), ["元の高さ C4 → C4"]);
    assert_eq!(
        fixture.hover_texts_at(525.0, 3.5),
        ["元の高さ C4 -0.3 → D4\n手で直した音符"]
    );
}

#[test]
fn h4_black_keys_use_sharps() {
    // 補正の前: base 6100 (C#4。 本体の中央 y 22.5)
    let mut fixture = scene("h4", vec![based(1, 100, 50, 6100.0, None)], false);
    let mut texts = fixture.hover_texts_at(125.0, 22.5);
    assert_eq!(texts, ["元の高さ C#4"]);

    // 補正の後: base = auto の 6100 (C#4)、5800 (A#3。 中央 y 79.5)、5600 (G#3。 中央 y 117.5)
    let mut fixture = scene(
        "h4-applied",
        vec![
            based(1, 100, 50, 6100.0, Some(6100.0)),
            based(2, 300, 50, 5800.0, Some(5800.0)),
            based(3, 500, 50, 5600.0, Some(5600.0)),
        ],
        true,
    );
    texts.extend(fixture.hover_texts_at(125.0, 22.5));
    texts.extend(fixture.hover_texts_at(325.0, 79.5));
    texts.extend(fixture.hover_texts_at(525.0, 117.5));
    assert_eq!(
        texts,
        [
            "元の高さ C#4",
            "元の高さ C#4 → C#4",
            "元の高さ A#3 → A#3",
            "元の高さ G#3 → G#3"
        ]
    );
    for text in &texts {
        assert!(!text.contains('♭') && !text.contains('b'), "{text}");
    }
}

#[test]
fn h5_only_the_target_track_notes_show_text_and_the_front_note_wins() {
    // 表示対象でない 2 本目の音符 (x 200〜250) の上は、文なし。 表示対象の音符 (x 100〜150) の上は、文あり
    let mut fixture = two_track_scene(
        "h5-other",
        vec![corrected(1, 100, 50, None)],
        vec![corrected(1, 200, 50, None)],
    );
    assert_eq!(
        fixture.hover_texts_at(225.0, 41.5),
        Vec::<String>::new(),
        "表示対象でないトラック"
    );
    assert_eq!(fixture.hover_texts_at(125.0, 41.5), ["元の高さ C4"]);

    // 本体が重なる 2 音符 (識別子 1 base 5970 が先、識別子 2 base 6000 が後。 本体の y は 39.2〜55.2 と 33.5〜49.5)。
    // 重なりの位置 (y 44) は、後に描いた識別子 2 の文だけ
    let mut fixture = scene(
        "h5-front",
        vec![
            based(1, 100, 50, 5970.0, None),
            based(2, 100, 50, 6000.0, None),
        ],
        false,
    );
    assert_eq!(fixture.hover_texts_at(125.0, 44.0), ["元の高さ C4"]);
    // 識別子 2 の外 (y 52) は識別子 1 だけ
    assert_eq!(fixture.hover_texts_at(125.0, 52.0), ["元の高さ C4 -0.3"]);
}

#[test]
fn h5_no_text_over_the_note_menu() {
    // 音符の上 (125, 41.5) を右クリックして、メニューを開く。 メニューの項目の上 (本体と重なる (135, 45)) では、文なし
    let mut fixture = scene("h5-menu", vec![corrected(1, 100, 50, None)], false);
    assert_eq!(
        fixture.hover_texts_at(135.0, 45.0),
        ["元の高さ C4"],
        "メニューがなければ出る"
    );
    let pos = fixture.vocal_pos(125.0, 41.5);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
    fixture.harness.run();
    assert!(
        egui::Popup::is_any_open(&fixture.harness.ctx),
        "メニューが開いた"
    );
    assert_eq!(
        fixture.hover_texts_at(135.0, 45.0),
        Vec::<String>::new(),
        "メニューの上"
    );
}

#[test]
fn h5_no_text_when_the_pointer_is_outside_the_area_over_the_body() {
    // 本体が右の領域の左端の外まで伸びた音符 (x −30〜50)。 左の列 (領域の外。 本体の四角の中) では、文なし
    let mut fixture = scene("h5-outside", vec![corrected(1, -30, 80, None)], false);
    assert_eq!(
        fixture.hover_texts_at(10.0, 41.5),
        ["元の高さ C4"],
        "領域の中の本体"
    );
    assert_eq!(
        fixture.hover_texts_at(-10.0, 41.5),
        Vec::<String>::new(),
        "左の列"
    );
}

#[test]
fn h_text_box_sits_at_the_pointer_offset_with_the_fixed_padding_font_and_colors() {
    let mut fixture = scene("h-box", vec![corrected(1, 100, 50, None)], false);
    assert_eq!(fixture.hover_texts_at(125.0, 41.5), ["元の高さ C4"]);
    let pointer = fixture.vocal_pos(125.0, 41.5);
    let visuals = fixture.harness.ctx.global_style().visuals.clone();

    // 背景: 左上はポインター + (14, 18)。 角の丸みは 4 px、塗りと枠は `window_fill`・`window_stroke`
    let boxes: Vec<RectShape> = fixture
        .rect_shapes()
        .into_iter()
        .filter(|rect| {
            rect.fill == visuals.window_fill
                && near(rect.rect.min.x, pointer.x + 14.0)
                && near(rect.rect.min.y, pointer.y + 18.0)
        })
        .collect();
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    let background = &boxes[0];
    assert_eq!(background.corner_radius, CornerRadius::same(4));
    assert_eq!(background.stroke, visuals.window_stroke);

    // 文字: 背景の左上から (6, 4)、`FontId::proportional(13.0)`、`text_color()`。 背景の大きさは文字の大きさ + (12, 8)
    let texts: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text().starts_with(HOVER_TEXT_HEAD) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(texts.len(), 1);
    let text = &texts[0];
    assert!(
        near(text.pos.x, background.rect.min.x + 6.0)
            && near(text.pos.y, background.rect.min.y + 4.0),
        "{:?} {:?}",
        text.pos,
        background.rect
    );
    assert!(near(background.rect.width(), text.galley.size().x + 12.0));
    assert!(near(background.rect.height(), text.galley.size().y + 8.0));
    assert_eq!(text.fallback_color, visuals.text_color());
    assert_eq!(
        text.galley.job.sections[0].format.font_id,
        egui::FontId::proportional(13.0)
    );

    // 一番手前 (ほかの図形のあと) に描く
    let shapes = fixture.shapes();
    assert!(
        matches!(&shapes[shapes.len() - 1], Shape::Text(last) if last.galley.text() == "元の高さ C4"),
        "最後の図形が文"
    );
    assert!(
        matches!(&shapes[shapes.len() - 2], Shape::Rect(last) if last.rect == background.rect),
        "最後から 2 番目が背景"
    );
}

#[test]
fn h_text_box_stays_inside_the_window_near_the_bottom_edge() {
    report_missing_app_fonts("h_text_box_stays_inside_the_window_near_the_bottom_edge");
    // 声の大きさの欄を隠して、右の領域を下端まで使う。 本体の中央が領域の下端の 2 px 上になる音符
    // (中央 y = 領域の高さ − 2。 中心 = 6000 − (y − 41.5) ÷ 19 × 100)
    let mut fixture = Fixture::vocal_fixture_without_analysis("h-bottom");
    fixture.hide_loudness_graph();
    let area_height = fixture.vocal_area().height();
    let y = area_height - 2.0;
    let center = 6000.0 - f64::from(y - 41.5) / 19.0 * 100.0;
    fixture.install_analysis(vec![based(1, 900, 50, center, None)], None);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    let pos = fixture.vocal_pos(925.0, y);
    let window = fixture.harness.ctx.content_rect();
    // 下端の近く: 位置をずらさなければ、文の背景 (高さ 21 px 前後) は下端を超える
    assert!(pos.y + 18.0 + 20.0 > window.bottom(), "{pos:?} {window:?}");
    fixture.hover(pos);
    let texts: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if text.galley.text().starts_with(HOVER_TEXT_HEAD) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(texts.len(), 1);
    let bounds = texts[0].visual_bounding_rect();
    assert!(
        window.contains_rect(bounds),
        "{bounds:?} は {window:?} の中"
    );
    // 背景も収まる。 文の背景は、文を含む塗りのうち、最後に描いたもの
    let background = fixture
        .rect_shapes()
        .into_iter()
        .rev()
        .find(|rect| rect.rect.contains_rect(bounds) && rect.fill != Color32::TRANSPARENT);
    assert!(
        background
            .as_ref()
            .is_some_and(|rect| window.contains_rect(rect.rect))
    );
    // ずらさないときの背景の上端は、位置の 18 px 下。 字の形の上端は書体で変わるので、背景の上端で確かめる
    assert!(
        background.is_some_and(|rect| rect.rect.top() < pos.y + 18.0),
        "上へずらしている"
    );
}

#[test]
fn e3_a_held_note_is_drawn_and_named_at_its_analyzed_pitch() {
    // 識別子 1: base 5970・auto 5900 の印のある音符 (無音)。 有効な中心音高は base の 5970 で、本体の中央 y は 47.2。
    // 印がなければ auto の 5900 (y 60.5) で、文は `→ B3` になる
    let mut held = based(1, 100, 50, 5970.0, Some(5900.0));
    held.muted = true;
    held.pitch_correction_held = true;
    let mut fixture = scene("e3", vec![held], true);
    assert_eq!(
        fixture.hover_texts_at(125.0, 47.2),
        ["元の高さ C4 -0.3 → C4 -0.3\n手で直した音符"]
    );

    // 印のない同じ音符 (無音): 有効な中心音高は補正の値の 5900 で、本体の中央 y は 60.5、文は `→ B3`
    let mut unheld = based(1, 100, 50, 5970.0, Some(5900.0));
    unheld.muted = true;
    let mut fixture = scene("e3-unheld", vec![unheld], true);
    assert_eq!(
        fixture.hover_texts_at(125.0, 60.5),
        ["元の高さ C4 -0.3 → B3\n手で直した音符"]
    );
}

#[test]
fn s1_the_first_correction_of_only_hand_edited_notes_shows_the_arrow_and_no_check() {
    // 手で直した音符だけのトラック (識別子 1: 無音、2: 手で音高を直した音符)。 補正の記録も補正の値もない
    let mut muted = based(1, 100, 50, 5970.0, None);
    muted.muted = true;
    let mut manual = based(2, 300, 50, 5970.0, None);
    manual.center.manual = Some(Cents(6200.0));
    let mut fixture = scene("s1", vec![muted, manual], false);
    assert_eq!(
        fixture.hover_texts_at(125.0, 47.2),
        ["元の高さ C4 -0.3\n手で直した音符"],
        "補正の前は `→` 以降がない"
    );
    assert_eq!(fixture.check_count(), 0);

    // 初めて補正する: 補正の値と記録が書かれる。 無音の音符は印が付き (有効な中心音高は解析値の 5970 のまま、
    // `→ C4 -0.3`)、手で音高を直した音符は 6200 のまま (`→ D4`)。 どの音符にもチェックは付かない (手で直した音符のため)
    assert!(fixture.session_mut().apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new()
    }));
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts_at(125.0, 47.2),
        ["元の高さ C4 -0.3 → C4 -0.3\n手で直した音符"]
    );
    assert_eq!(
        fixture.hover_texts_at(325.0, 3.5),
        ["元の高さ C4 -0.3 → D4\n手で直した音符"]
    );
    assert_eq!(fixture.check_count(), 0, "チェックはどの音符にも付かない");
}

// ---- f201: 手で決めた高さと、手で直した音符の行 ----

#[test]
fn f201_e4_before_correction_only_a_hand_decided_pitch_adds_the_arrow() {
    // 識別子 1: 解析値と同じ 5970 を手で決めた音符。 2: 手で決めた高さのない音符。 どちらも本体の中央 y は 47.2
    let mut same = based(1, 100, 50, 5970.0, None);
    same.center.manual = Some(Cents(5970.0));
    let mut fixture = scene(
        "f201-e4",
        vec![same, based(2, 300, 50, 5970.0, None)],
        false,
    );
    assert_eq!(
        fixture.hover_texts_at(125.0, 47.2),
        ["元の高さ C4 -0.3 → C4 -0.3\n手で直した音符"]
    );
    assert_eq!(fixture.hover_texts_at(325.0, 47.2), ["元の高さ C4 -0.3"]);
}

#[test]
fn f201_e5_after_clearing_the_correction_only_a_hand_decided_pitch_keeps_the_arrow() {
    // 識別子 1: 手で 6200 にした音符 (中央 y 3.5)。 2: 無音の音符 (47.2)
    let mut manual = based(1, 100, 50, 5970.0, None);
    manual.center.manual = Some(Cents(6200.0));
    let mut muted = based(2, 300, 50, 5970.0, None);
    muted.muted = true;
    let mut fixture = scene("f201-e5", vec![manual, muted], false);
    assert!(fixture.session_mut().apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new()
    }));
    fixture.harness.run();
    assert!(fixture.session_mut().apply(Command::ClearPitchCorrection));
    fixture.harness.run();
    assert_eq!(
        fixture.hover_texts_at(125.0, 3.5),
        ["元の高さ C4 -0.3 → D4\n手で直した音符"]
    );
    assert_eq!(
        fixture.hover_texts_at(325.0, 47.2),
        ["元の高さ C4 -0.3\n手で直した音符"]
    );
}
