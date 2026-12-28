//! ガイドの ①-1 と ①-2 の状態の文とホバーの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-28-f203-reduce-explanations.md` の検証項目 J2・J4・J7・J8・J9)。
//!
//! 期待値は feature doc の literal。 ①-1 の状態の文は `karaoke_analysis`、歌い出しの行は `vocal_alignment` が確かめる。

use egui::accesskit::Role;
use egui_kittest::Harness;
use vox_core::{Command, FrameOffset, TrackId, VocalPosition, VocalPositionKind};
use vox_testkit::wav_pcm16;

use super::autosave::stopped_write_scene;
use super::fonts_layout::{SCALES, report_missing_app_fonts};
use super::guide::{must_part, two_note_wav};
use super::rhea_layout::{GuideScene, guide_screen, painted_text, set_guide_width};
use super::vocal_alignment::{Gates, not_found};
use super::*;
use crate::availability::Availability;
use crate::guide::{AlignmentAction, AlignmentHead, AlignmentRow, KaraokeStep};
use crate::test_shapes::small_texts;

const LOAD: &str = "読み込む…";
const ADD: &str = "＋ 追加";
const ALIGN: &str = "歌い出しを合わせる";
const RETRY: &str = "もう一度試す";
const ANALYZE: &str = "テンポとキーを判定する";
/// 丸めで許す幅 (px)。
const PIXEL_ROUNDING: f32 = 0.5;

const LOAD_HINT: &str = "カラオケ音源がなくても、次の手順へ進めます。 あると、テンポとキーを判定し、歌い出しを自動で合わせます";
const KEPT_BY_HAND_HINT: &str = "ボーカルの位置を手で決めているため、自動では動かしていません";
const KARAOKE_MISSING: &str = "カラオケ音源が見つからないか、読み込めません。 そのトラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください";

impl Fixture {
    /// ① の手順 `step` の `label` のボタンに重ねたときの吹き出しの行。
    #[track_caller]
    fn step_button_hover(&mut self, step: usize, label: &str) -> Vec<String> {
        let (rect, _) = must_part(self.guide_step_part(step, Role::Button, label));
        self.tooltip_lines(rect.center())
    }

    #[track_caller]
    fn move_track(&mut self, track: TrackId, samples: i64) {
        assert!(self.session_mut().apply(Command::SetOffset {
            track,
            samples: FrameOffset(samples),
        }));
        self.harness.run();
    }
}

// ---- J2: ①-1 の `読み込む…` のホバー ----

#[test]
fn j2_the_karaoke_load_button_hovers_the_same_sentence_before_and_after_loading() {
    let mut fixture = Fixture::new("gs-j2");
    assert_eq!(
        fixture.step_button_hover(0, LOAD),
        [LOAD_HINT],
        "読み込む前"
    );

    let path = fixture
        .tmp
        .write("karaoke.wav", &wav_pcm16(1, 48000, &[100; 4800]));
    fixture.start_load("カラオケ音源", &path);
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(
        fixture.step_button_hover(0, LOAD),
        [LOAD_HINT],
        "読み込んだ後"
    );
}

#[test]
fn j2_the_karaoke_load_button_has_no_hover_while_closing() {
    let (mut fixture, stop) = stopped_write_scene("gs-j2-closing");
    assert_eq!(fixture.step_button_hover(0, LOAD), [LOAD_HINT], "閉じる前");

    fixture.push_close();
    fixture.harness.step();
    fixture.harness.run_steps(2);
    let (_, disabled) = must_part(fixture.guide_step_part(0, Role::Button, LOAD));
    assert!(disabled, "終了の待ちでは押せない");
    assert_eq!(fixture.step_button_hover(0, LOAD), Vec::<String>::new());
    stop.release();
}

#[test]
fn j2_the_cover_vocal_load_buttons_have_no_hover() {
    let mut fixture = Fixture::new("gs-j2-cover");
    assert_eq!(fixture.step_button_hover(1, LOAD), Vec::<String>::new());

    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);
    assert_eq!(fixture.step_button_hover(1, ADD), Vec::<String>::new());
}

// ---- J7: 出すもののない状態は、余白を残さない ----

/// ① の手順 `step` の次の手順の行の上端と、手順 `step` の `button` の下端の差。
#[track_caller]
fn gap_below(fixture: &Fixture, step: usize, button: &str) -> f32 {
    let (button, _) = must_part(fixture.guide_step_part(step, Role::Button, button));
    let next = fixture.guide_circle_centers()[step + 1];
    next.y - 14.0 - button.bottom()
}

#[test]
fn j7_no_space_remains_below_the_buttons_without_anything_to_show() {
    let mut fixture = Fixture::new("gs-j7");
    assert_close(f64::from(gap_below(&fixture, 0, LOAD)), 0.0, "①-1");
    assert_close(f64::from(gap_below(&fixture, 1, LOAD)), 0.0, "①-2");

    // カラオケがなくボーカルが解析済みなら、歌い出しの行はなく、`音符数` の行の下の 8 px で次の手順になる
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.load(&path);
    fixture.choose_notes();
    fixture.wait_jobs();
    let (sentence, _) = must_part(fixture.guide_part(Role::Label, "音符数 2"));
    let next = fixture.guide_circle_centers();
    // ①-2 は済みの印になるので、丸は ①-1・①-3・①-4 の 3 つ
    assert_close(
        f64::from(next[1].y - 14.0 - sentence.bottom()),
        8.0,
        "`音符数` の下",
    );
}

// ---- J9: `歌い出しを合わせる` のホバー ----

/// カラオケと解析済みのボーカルがあり、歌い出しを試していない状態。
#[track_caller]
fn untried(label: &str) -> (Fixture, Gates, TrackId) {
    let (mut fixture, gates) = Fixture::with_alignment(label, false);
    fixture.add_backing(100);
    let vocal = fixture.add_voice_unwaited("vocal.wav");
    assert!(fixture.session_mut().start_analysis(vocal).is_some());
    fixture.wait_analysis(vocal);
    fixture.wait_jobs();
    (fixture, gates, vocal)
}

#[test]
fn j9_the_align_button_of_an_untried_vocal_hovers_only_when_kept_by_hand() {
    let (mut fixture, _gates, vocal) = untried("gs-j9-untried");
    assert_eq!(
        fixture.step_button_hover(1, ALIGN),
        Vec::<String>::new(),
        "手で決めていない"
    );

    fixture.move_track(vocal, 4800);
    assert_eq!(
        fixture.step_button_hover(1, ALIGN),
        [KEPT_BY_HAND_HINT],
        "手で決めた"
    );
}

/// 自動で 120 ms 前へ動いたボーカルがある状態。
#[track_caller]
fn auto_aligned(label: &str) -> (Fixture, Gates, TrackId) {
    let (mut fixture, gates) = Fixture::with_alignment(label, true);
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    (fixture, gates, vocal)
}

#[test]
fn j9_the_align_button_of_a_position_that_matches_no_candidate_hovers_the_kept_by_hand_sentence() {
    // 手で動かして候補のどれでもなくなった位置
    let (mut fixture, _gates, vocal) = auto_aligned("gs-j9-mismatch");
    fixture.move_track(vocal, 2400);
    assert_eq!(fixture.step_button_hover(1, ALIGN), [KEPT_BY_HAND_HINT]);
}

#[test]
fn j9_the_align_button_of_a_mismatched_position_without_the_hand_mark_has_no_hover() {
    // 自動で動いた後にもう一度探して 2 回戻すと、手の印がないまま、どの候補でもない位置になる
    let (mut fixture, gates, vocal) = auto_aligned("gs-j9-unmarked");
    assert!(fixture.session_mut().start_vocal_alignment(vocal).is_some());
    fixture.finish_search(&gates, 1);
    assert!(fixture.session_mut().undo());
    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert!(
        fixture
            .guide_step_part(1, Role::Button, "元の位置")
            .is_some(),
        "候補がある"
    );
    assert_eq!(fixture.step_button_hover(1, ALIGN), Vec::<String>::new());
}

#[test]
fn j9_a_disabled_align_button_hovers_only_the_reason() {
    let (mut fixture, _gates, vocal) = auto_aligned("gs-j9-disabled");
    fixture.move_track(vocal, 2400);
    let dir = fixture.save_as("gs-j9-disabled");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);
    let (_, disabled) = must_part(fixture.guide_step_part(1, Role::Button, ALIGN));
    assert!(disabled, "参照切れでは押せない");
    assert_eq!(fixture.step_button_hover(1, ALIGN), [KARAOKE_MISSING]);
}

#[test]
fn j9_the_retry_button_has_no_hover_even_when_kept_by_hand() {
    let (mut fixture, gates) = Fixture::with_alignment("gs-j9-retry", true);
    gates.aligner.set_result(not_found());
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    fixture.move_track(vocal, 4800);
    assert_eq!(fixture.step_button_hover(1, RETRY), Vec::<String>::new());
}

// ---- 部品を直接描く画面 ----

/// 部品の中央を押して離す。
fn press_at<State>(harness: &mut Harness<'_, State>, pos: Pos2) {
    harness.hover_at(pos);
    harness.drag_at(pos);
    harness.drop_at(pos);
    harness.run_steps(3);
}

/// 役割がボタンで名前が `label` の部品の矩形。
#[track_caller]
fn button_of<State>(harness: &Harness<'_, State>, label: &str) -> egui::Rect {
    let found: Vec<egui::Rect> = harness
        .query_all_by_role_and_label(Role::Button, label)
        .map(|node| node.rect())
        .collect();
    assert_eq!(found.len(), 1, "「{label}」のボタンが 1 つ: {found:?}");
    found[0]
}

/// `pos` に重ねたときに増える、12 px の文。
fn hover_lines<State>(harness: &mut Harness<'_, State>, pos: Pos2) -> Vec<String> {
    harness.remove_cursor();
    harness.run_steps(30);
    let mut before = small_texts(harness);
    harness.hover_at(pos);
    for _ in 0..30 {
        harness.step();
    }
    let mut added = Vec::new();
    for text in small_texts(harness) {
        match before.iter().position(|old| *old == text) {
            Some(index) => {
                before.remove(index);
            }
            None => added.push(text),
        }
    }
    added
}

// ---- J4: `テンポとキーを判定する` の折り返し ----

#[test]
fn j4_the_analyze_button_wraps_only_when_it_does_not_fit_in_one_row() {
    report_missing_app_fonts("j4_the_analyze_button_wraps_only_when_it_does_not_fit_in_one_row");
    for pixels_per_point in SCALES {
        let scene = GuideScene {
            karaoke: KaraokeStep::NotAnalyzed,
            ..GuideScene::default()
        };
        let mut harness = guide_screen(pixels_per_point, 480.0, scene);
        let text = painted_text(&harness, ANALYZE);
        assert_eq!(text.galley.rows.len(), 1, "広ければ 1 行");
        // 文字の右端、ボタンの右の余白 12 px、右ペインの右の余白 8 px
        let exact = text.pos.x + text.galley.rect.right() + 12.0 + 8.0;
        for (width, rows) in [(exact + 1.0, 1), (exact - 2.0, 2)] {
            let what = format!("表示倍率 {pixels_per_point}、幅 {width}");
            set_guide_width(&mut harness, width);
            let text = painted_text(&harness, ANALYZE);
            assert_eq!(text.galley.rows.len(), rows, "{what}");
            assert!(!text.galley.elided, "{what}: 省かない");
            let joined: String = text.galley.rows.iter().map(|row| row.text()).collect();
            assert_eq!(joined, ANALYZE, "{what}: 全文");
            let button = button_of(&harness, ANALYZE);
            assert!(
                button.right() <= width - 8.0 + PIXEL_ROUNDING,
                "{what}: ボタン {button:?} は右の余白の内側"
            );
            assert!(
                text.visual_bounding_rect().right() <= button.right() - 12.0 + PIXEL_ROUNDING,
                "{what}: 文字はボタン {button:?} の内側"
            );
            let next = harness.get_by_label("歌ってみたボーカルを読み込む").rect();
            assert!(button.bottom() <= next.top(), "{what}: 次の手順の題の上");
            harness.state().pressed.borrow_mut().clear();
            press_at(&mut harness, button.center());
            assert_eq!(*harness.state().pressed.borrow(), ["analyze"], "{what}");
        }
    }
}

// ---- J8: `歌い出し` と候補の行 ----

fn candidate(kind: VocalPositionKind, shift: f64, offset: i64, current: bool) -> VocalPosition {
    VocalPosition {
        kind,
        shift: Seconds(shift),
        offset: FrameOffset(offset),
        selectable: true,
        current,
    }
}

#[test]
fn j8_the_name_and_the_candidates_share_a_line_and_wrap_when_they_do_not_fit() {
    report_missing_app_fonts(
        "j8_the_name_and_the_candidates_share_a_line_and_wrap_when_they_do_not_fit",
    );
    for pixels_per_point in SCALES {
        let scene = GuideScene {
            alignment: Some(AlignmentRow {
                head: Some(AlignmentHead::Name),
                positions: vec![
                    candidate(VocalPositionKind::Original, 0.0, 0, false),
                    candidate(VocalPositionKind::Best, -0.12, -5760, false),
                ],
                button: None,
                kept_by_hand: false,
            }),
            ..GuideScene::default()
        };
        let mut harness = guide_screen(pixels_per_point, 480.0, scene);
        let name = harness.query_by_label("歌い出し").map(|node| node.rect());
        let name = must(name, "歌い出し");
        let original = button_of(&harness, "元の位置");
        let best = button_of(&harness, "120 ms 前");
        for rect in [original, best] {
            assert!(
                (rect.center().y - name.center().y).abs() < 1.0,
                "表示倍率 {pixels_per_point}: {rect:?} は名前 {name:?} と同じ行"
            );
        }
        assert!(name.right() <= original.left() && original.right() <= best.left());

        // 最後の候補の右端、右の余白 8 px
        let exact = best.right() + 8.0;
        for (width, wraps) in [(exact + 1.0, false), (exact - 2.0, true)] {
            let what = format!("表示倍率 {pixels_per_point}、幅 {width}");
            set_guide_width(&mut harness, width);
            let original = button_of(&harness, "元の位置");
            let best = button_of(&harness, "120 ms 前");
            assert_eq!(
                best.top() >= original.bottom() - PIXEL_ROUNDING,
                wraps,
                "{what}: {original:?} {best:?}"
            );
            for rect in [original, best] {
                assert!(
                    rect.right() <= width - 8.0 + PIXEL_ROUNDING,
                    "{what}: {rect:?} は右の余白の内側"
                );
            }
            harness.state().pressed.borrow_mut().clear();
            press_at(&mut harness, original.center());
            press_at(&mut harness, best.center());
            assert_eq!(
                *harness.state().pressed.borrow(),
                ["position", "position"],
                "{what}: どちらも押せる"
            );
        }
    }
}

// ---- J9: ボタンの出る 2 つの状態 × 手で決めているか × 押せるか ----

#[test]
fn j9_every_combination_of_state_hand_mark_and_availability_hovers_as_decided() {
    const REASON: &str = "押せない理由";
    let states = [
        ("結果がない", None, Vec::new()),
        (
            "今の位置がどの候補でもない",
            Some(AlignmentHead::Name),
            vec![candidate(VocalPositionKind::Original, 0.0, 0, false)],
        ),
    ];
    for (state, head, positions) in states {
        for kept_by_hand in [false, true] {
            for enabled in [false, true] {
                let what = format!("{state}、手の印 {kept_by_hand}、押せる {enabled}");
                let scene = GuideScene {
                    alignment: Some(AlignmentRow {
                        head: head.clone(),
                        positions: positions.clone(),
                        button: Some(AlignmentAction::Align),
                        kept_by_hand,
                    }),
                    alignment_availability: Availability::when(enabled, || Some(REASON)),
                    ..GuideScene::default()
                };
                let mut harness = guide_screen(1.0, 280.0, scene);
                let button = button_of(&harness, ALIGN);
                let expected: &[&str] = match (enabled, kept_by_hand) {
                    (false, _) => &[REASON],
                    (true, true) => &[KEPT_BY_HAND_HINT],
                    (true, false) => &[],
                };
                assert_eq!(
                    hover_lines(&mut harness, button.center()),
                    expected,
                    "{what}"
                );
            }
        }
    }
}
