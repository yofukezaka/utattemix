//! 読み込みの手がかりの画面のテスト (feature doc `docs/superpowers/specs/2026-12-27-f198-loading-hints.md` の
//! 検証項目 L1〜L11)。 ①-2 の `音符に分ける`、ファイル選択の題、ファイルを重ねている間の文を確かめる。
//!
//! 期待値は feature doc の literal。 重ねたファイルは `RawInput::hovered_files` に積む。

use std::path::{Path, PathBuf};

use egui::HoveredFile;
use egui::accesskit::Role;
use vox_core::{Note, TrackId, TrackRole};

use super::autosave::{recovery_scene, stopped_write_scene};
use super::guide::{must_part, one_note_wav, two_note_wav};
use super::project::{CONFIRM, s14};
use super::*;

const BUTTON: &str = "音符に分ける";
const ADD: &str = "＋ 追加";
const LOAD: &str = "読み込む…";
const STEP_TITLE: &str = "歌ってみたボーカルを読み込む";
const NOT_YET: &str = "まだ音符に分けていません";
const HINT: &str = "歌ってみたボーカルとして読み込みます";
const COVER_TITLE: &str = "歌ってみたボーカルのファイルを選ぶ";
const KARAOKE_TITLE: &str = "カラオケ音源のファイルを選ぶ";
const OTHER_TITLE: &str = "音声ファイルを選ぶ";
/// 橙の主要なボタンの塗り。
const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);

impl Fixture {
    /// ①-2 の `音符に分ける` の (位置、無効か)。 なければ `None`。
    fn notes_button(&self) -> Option<(egui::Rect, bool)> {
        self.guide_step_part(1, Role::Button, BUTTON)
    }

    /// ①-2 の `音符に分ける` を押せるか (なければ `None`)。
    fn notes_button_enabled(&self) -> Option<bool> {
        self.notes_button().map(|(_, disabled)| !disabled)
    }

    /// ①-2 のラベル (上から順)。
    fn cover_step_labels(&self) -> Vec<String> {
        self.guide_step_nodes(1)
            .into_iter()
            .filter(|(role, _, _, _)| *role == Role::Label)
            .map(|(_, text, _, _)| text)
            .collect()
    }

    /// 歌声の WAV を `name` で書いて、歌ってみたボーカルとして読み込む。
    fn load_vocal_wav(&mut self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.tmp.write(name, bytes);
        self.load(&path);
        path
    }

    /// 画面に出ている、重ねている間の文の数。
    fn hint_count(&self) -> usize {
        self.harness.query_all_by_label(HINT).count()
    }

    /// `paths` をウィンドウに重ねた状態にする (空なら、離したか外へ出た状態)。 重ねている間は egui が描画を要求し続けるので、
    /// 重ねた後は `Harness::run` を使う操作をせず、回数を決めて描画する。
    fn hover_files(&mut self, paths: &[&Path]) {
        self.harness.input_mut().hovered_files = paths
            .iter()
            .map(|path| HoveredFile {
                path: Some(path.to_path_buf()),
                ..Default::default()
            })
            .collect();
        self.harness.run_steps(3);
    }

    /// 文の中心。
    fn hint_center(&self) -> Pos2 {
        self.harness.get_by_label(HINT).rect().center()
    }

    /// 重ねている間の文のほかの、読み上げのノード (役割、文言、位置)。
    fn parts_other_than_the_hint(&self) -> Vec<(Role, String, egui::Rect)> {
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().bounding_box().is_some())
            .filter_map(|node| {
                let text = node_text(&node)?;
                (text != HINT).then(|| (node.accesskit_node().role(), text, node.rect()))
            })
            .collect()
    }
}

// ---- L1: 出るときと出ないとき ----

#[test]
fn l1_the_notes_button_shows_only_while_not_analyzed_and_not_analyzing() {
    let (mut fixture, gate) = Fixture::with_gate("lh-l1", false);
    assert_eq!(
        fixture.guide_part(Role::Button, BUTTON),
        None,
        "ボーカルなし"
    );

    fixture.load_vocal_wav("vocal.wav", &two_note_wav());
    assert_eq!(fixture.notes_button_enabled(), Some(true), "読み込んだ直後");
    assert!(fixture.guide_step_part(1, Role::Button, ADD).is_some());

    fixture.click_button(BUTTON);
    fixture.wait_started(&gate);
    assert_eq!(fixture.notes_button(), None, "解析中");
    assert!(fixture.guide_step_part(1, Role::Button, ADD).is_some());
    assert!(
        fixture
            .cover_step_labels()
            .contains(&"音符に分けています… 0%".to_string())
    );

    fixture.click_button("キャンセル");
    fixture.wait_jobs();
    assert_eq!(
        fixture.notes_button_enabled(),
        Some(true),
        "キャンセルした後は、また出る"
    );
    assert!(fixture.guide_step_part(1, Role::Button, ADD).is_some());

    // もう一度押して、最後まで解析する
    gate.release();
    fixture.click_button(BUTTON);
    fixture.wait_jobs();
    assert_eq!(fixture.notes_button(), None, "解析済み");
    assert!(
        fixture
            .cover_step_labels()
            .contains(&"音符に分けました（2 個）".to_string())
    );
    assert!(fixture.guide_step_part(1, Role::Button, ADD).is_some());
}

// ---- L2: 表示対象の 1 本だけ ----

/// 未解析のボーカルを 2 本読み込み、下の行を選ぶ。 (下の行のトラック, 上の行のトラック) を返す。
fn two_vocals_with_the_bottom_row_selected(fixture: &mut Fixture) -> (TrackId, TrackId) {
    fixture.load_vocal_wav("first.wav", &two_note_wav());
    fixture.load_vocal_wav("second.wav", &one_note_wav());
    fixture.click_row(1);
    let selected = fixture.app().selected_track().expect("行を選んだ");
    let other = fixture
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.id)
        .find(|id| *id != selected)
        .expect("もう 1 本ある");
    assert_ne!(
        crate::vocal_editor::vocal_editor_target(None, fixture.session().document()),
        Some(selected),
        "選んでいない場合の表示対象ではないトラックを選んでいる"
    );
    (selected, other)
}

fn notes_of(fixture: &Fixture, track: TrackId) -> Option<Vec<Note>> {
    fixture.analysis_of(track).map(|analysis| {
        analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().iter().cloned())
            .collect()
    })
}

#[test]
fn l2_the_button_analyzes_only_the_shown_track_like_the_menu() {
    let mut fixture = Fixture::new("lh-l2");
    let (selected, other) = two_vocals_with_the_bottom_row_selected(&mut fixture);
    fixture.click_button(BUTTON);
    fixture.wait_jobs();

    let mut expected = Fixture::new("lh-l2-menu");
    let (menu_selected, _) = two_vocals_with_the_bottom_row_selected(&mut expected);
    expected.choose_notes();
    expected.wait_jobs();
    let expected_notes = notes_of(&expected, menu_selected);
    assert!(
        expected_notes
            .as_ref()
            .is_some_and(|notes| !notes.is_empty())
    );

    assert_eq!(notes_of(&fixture, selected), expected_notes);
    assert_eq!(notes_of(&fixture, other), None, "選んでいないトラック");
}

// ---- L3: 置き場所と見た目 ----

/// 2 つの矩形が、ほぼ同じか (塗りの矩形と部品の矩形は画素に丸めて比べる)。
fn near(a: egui::Rect, b: egui::Rect) -> bool {
    (a.min - b.min).abs().max_elem() < 1.0 && (a.max - b.max).abs().max_elem() < 1.0
}

#[track_caller]
fn assert_placed_below_the_row(fixture: &Fixture, what: &str) {
    let (title, _) = must_part(fixture.guide_part(Role::Label, STEP_TITLE));
    let (add, _) = must_part(fixture.guide_step_part(1, Role::Button, ADD));
    let (sentence, _) = must_part(fixture.guide_step_part(1, Role::Label, NOT_YET));
    let (button, _) = must_part(fixture.notes_button());
    assert_close(f64::from(button.left()), f64::from(title.left()), what);
    // 文が折り返して行が `＋ 追加` より高いときは、行の下端から 6 px
    assert_close(
        f64::from(button.top() - add.bottom().max(sentence.bottom())),
        6.0,
        &format!(
            "{what}: 行の下端から 6 px 下 (`＋ 追加` {add:?}、文 {sentence:?}、ボタン {button:?})"
        ),
    );
    let guide = fixture.guide_area();
    assert!(
        button.right() <= guide.right() && guide.contains_rect(button),
        "{what}: {button:?} はガイド {guide:?} の内側"
    );
    let fills: Vec<Color32> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if near(shape.rect, button) && shape.fill.a() > 0 => {
                Some(shape.fill)
            }
            _ => None,
        })
        .collect();
    assert!(!fills.is_empty(), "{what}: ボタンの塗りがある");
    assert!(!fills.contains(&ORANGE), "{what}: 橙でない {fills:?}");
    // 説明の文は増えない
    assert_eq!(
        fixture.cover_step_labels(),
        [
            STEP_TITLE,
            NOT_YET,
            "カラオケ音源を読み込むと、歌い出しを自動で合わせます"
        ],
        "{what}: 文"
    );
}

#[test]
fn l3_the_button_sits_below_the_sentence_row_and_is_not_orange() {
    let mut fixture = Fixture::new("lh-l3");
    fixture.load_vocal_wav("vocal.wav", &two_note_wav());
    assert_placed_below_the_row(&fixture, "既定の幅");

    fixture.narrow_side_pane();
    assert_placed_below_the_row(&fixture, "最小の幅");
}

// ---- L4: 参照切れ ----

#[test]
fn l4_the_button_is_disabled_while_the_source_is_missing_until_relinked() {
    let mut fixture = Fixture::new("lh-l4");
    let bytes = two_note_wav();
    let path = fixture.load_vocal_wav("vocal.wav", &bytes);
    let dir = fixture.save_as("unanalyzed");

    std::fs::remove_file(&path).unwrap();
    fixture.open_dir(&dir);
    let hash = fixture.session().document().tracks()[0].source;
    assert!(
        fixture.session().missing_source(&hash).is_some(),
        "参照切れ"
    );
    assert_eq!(fixture.notes_button_enabled(), Some(false), "参照切れ");
    let (button, _) = must_part(fixture.notes_button());
    fixture.click_at(button.center());
    assert!(fixture.session().jobs().is_empty());

    let copy = fixture.tmp.write("vocal-copy.wav", &bytes);
    fixture.show_detail();
    fixture.click_row(0);
    fixture.dialog.push(Some(copy));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    fixture.click_button("ガイド");
    assert!(fixture.session().missing_source(&hash).is_none());
    assert_eq!(fixture.notes_button_enabled(), Some(true), "再リンクの後");
}

// ---- L5: 閉じる処理の最中 ----

#[test]
fn l5_the_button_is_disabled_while_the_shutdown_waits() {
    let (mut fixture, stop) = stopped_write_scene("lh-l5");
    assert_eq!(fixture.notes_button_enabled(), Some(true), "閉じる前");

    fixture.push_close();
    fixture.harness.step();
    fixture.harness.run_steps(2);
    assert_eq!(fixture.notes_button_enabled(), Some(false), "終了の待ち");
    let (button, _) = must_part(fixture.notes_button());
    fixture.click_at(button.center());
    assert!(fixture.session().jobs().is_empty());
    assert!(
        fixture.session().autosave_in_flight(),
        "終了の待ちのままである"
    );
    stop.release();
}

#[test]
fn l5_a_press_in_the_frame_of_the_close_request_does_not_start() {
    let mut fixture = Fixture::new("lh-l5-frame");
    fixture.load_vocal_wav("vocal.wav", &two_note_wav());
    // 未保存の変更があると確認のダイアログが出るので、保存してから閉じる
    fixture.save_as("saved");
    let pos = must_part(fixture.notes_button()).0.center();
    fixture.frame_with(vec![pointer_moved(pos)]);
    fixture.frame_with(vec![primary_button(pos, true)]);
    fixture.push_close();
    fixture.frame_with(vec![primary_button(pos, false)]);

    assert!(fixture.session().jobs().is_empty());
    assert!(!fixture.session().has_running_jobs());
}

// ---- L6・L7: ファイル選択の題 ----

#[test]
fn l6_the_cover_vocal_and_karaoke_titles_are_the_same_from_the_guide_and_the_menu() {
    let mut fixture = Fixture::new("lh-l6");
    for step in [0, 1] {
        let (button, _) = must_part(fixture.guide_step_part(step, Role::Button, LOAD));
        fixture.click_at(button.center());
    }
    fixture.menu_load("カラオケ音源");
    fixture.menu_load("歌ってみたボーカル");
    // 読み込んでから `＋ 追加` を押す
    fixture.load_vocal_wav("vocal.wav", &two_note_wav());
    fixture.click_button(ADD);

    assert_eq!(
        fixture.dialog.audio_titles(),
        [
            KARAOKE_TITLE,
            COVER_TITLE,
            KARAOKE_TITLE,
            COVER_TITLE,
            COVER_TITLE,
            COVER_TITLE
        ]
    );
}

#[test]
fn l7_the_original_and_relink_titles_do_not_change() {
    let mut fixture = Fixture::new("lh-l7");
    fixture.menu_load("オリジナル音源");
    fixture.menu_load("オリジナルボーカル");
    assert_eq!(fixture.dialog.audio_titles(), [OTHER_TITLE, OTHER_TITLE]);

    let (mut relink, _, _) = s14("lh-l7-relink", None);
    relink.show_detail();
    relink.click_row(0);
    relink.click_button("再リンク");
    assert_eq!(relink.dialog.audio_titles(), [OTHER_TITLE]);
}

// ---- L8・L9: 重ねている間の文 ----

#[test]
fn l8_one_hint_is_shown_at_the_center_only_while_files_hover() {
    let mut fixture = Fixture::new("lh-l8");
    let a = fixture.tmp.write("a.wav", &l1_wav());
    let b = fixture.tmp.write("b.wav", &l1_wav());
    assert_eq!(fixture.hint_count(), 0, "重ねる前");

    fixture.hover_files(&[&a]);
    assert_eq!(fixture.hint_count(), 1, "1 個");
    let screen = fixture.harness.ctx.content_rect().center();
    let center = fixture.hint_center();
    assert!(
        (center - screen).abs().max_elem() <= 1.0,
        "中心 {center:?} はウィンドウの中心 {screen:?}"
    );

    fixture.hover_files(&[&a, &b]);
    assert_eq!(fixture.hint_count(), 1, "2 個");

    // 外へ出た (ドロップなしで空になる)
    fixture.hover_files(&[]);
    assert_eq!(fixture.hint_count(), 0, "外へ出た");
    assert!(fixture.session().jobs().is_empty());
    assert_eq!(fixture.track_count(), 0);
}

#[test]
fn l9_the_hint_does_not_depend_on_the_kind_of_the_files() {
    let mut fixture = Fixture::new("lh-l9");
    let text = fixture.tmp.write("notes.txt", b"hello");
    let folder = fixture.tmp.path().to_path_buf();
    for (path, what) in [(text, "音声でないファイル"), (folder, "フォルダ")] {
        fixture.hover_files(&[&path]);
        assert_eq!(fixture.hint_count(), 1, "{what}");
        fixture.hover_files(&[]);
        assert_eq!(fixture.hint_count(), 0, "{what}: 外へ出た");
    }
}

// ---- L10: ほかの部品と読み込みは変わらない ----

#[test]
fn l10_the_hint_moves_no_part_and_takes_no_input() {
    let mut fixture = Fixture::new("lh-l10");
    fixture.load_long_tracks(2);
    let dropped = fixture.tmp.write("dropped.wav", &l1_wav());
    let before = fixture.parts_other_than_the_hint();
    fixture.hover_files(&[&dropped]);
    assert_eq!(fixture.hint_count(), 1);
    assert_eq!(fixture.parts_other_than_the_hint(), before);

    // 文の真下のレーンを押すと、再生位置が動く (文は入力を受けない)
    let center = fixture.hint_center();
    let lanes = must(fixture.app().layout().lanes, "lanes");
    assert!(lanes.contains(center), "文の中心はレーンの上");
    assert_eq!(fixture.session().playhead_seconds(), Seconds(0.0));
    fixture.harness.hover_at(center);
    fixture.harness.drag_at(center);
    fixture.harness.drop_at(center);
    fixture.harness.run_steps(3);
    let playhead = fixture.session().playhead_seconds().0;
    assert!(
        (playhead - 4.92).abs() < 0.01,
        "押した位置へ動く: {playhead}"
    );

    // 離したファイルは、歌ってみたボーカルになる
    fixture.hover_files(&[]);
    fixture.drop_files(&[&dropped], None);
    fixture.wait_jobs_and_reopen();
    let tracks = fixture.session().document().tracks();
    assert_eq!(tracks.len(), 3);
    assert_eq!(tracks[2].name, "dropped");
    assert_eq!(tracks[2].role, TrackRole::CoverVocal);
}

// ---- L11: 出さないときと、出すとき ----

#[test]
fn l11_the_hint_disappears_while_a_confirmation_is_open() {
    let mut fixture = Fixture::new("lh-l11-confirm");
    let path = fixture.load_vocal_wav("a.wav", &l1_wav());
    fixture.hover_files(&[&path]);
    assert_eq!(fixture.hint_count(), 1, "確認の画面の前");

    fixture.push_close();
    fixture.harness.step();
    assert_eq!(fixture.hint_count(), 0, "確認の画面が開いた描画");
    fixture.harness.run_steps(3);
    assert!(fixture.has_label(CONFIRM));
    assert_eq!(fixture.hint_count(), 0, "確認の画面");

    fixture.press("キャンセル");
    assert_eq!(fixture.hint_count(), 1, "確認の画面を閉じた後");
}

#[test]
fn l11_the_hint_is_not_shown_while_the_recovery_proposal_is_open() {
    let mut fixture = recovery_scene("lh-l11-recovery", Vec::new());
    let path = fixture.tmp.write("b.wav", &l1_wav());
    assert!(fixture.proposal_shown());
    fixture.hover_files(&[&path]);
    assert_eq!(fixture.hint_count(), 0, "復旧の提案の間");

    // 残ったセッションを消すワーカーの間は描画の要求が続くので、回数を決めて進める
    fixture.press("破棄する");
    assert!(!fixture.proposal_shown());
    assert_eq!(fixture.hint_count(), 1, "提案を閉じた後");
}

#[test]
fn l11_the_hint_is_not_shown_while_the_shutdown_waits() {
    let (mut fixture, stop) = stopped_write_scene("lh-l11-shutdown");
    let path = fixture.tmp.write("b.wav", &l1_wav());
    fixture.hover_files(&[&path]);
    assert_eq!(fixture.hint_count(), 1, "閉じる前");

    fixture.push_close();
    fixture.harness.step();
    assert_eq!(fixture.hint_count(), 0, "閉じる要求の描画");
    fixture.harness.run_steps(3);
    assert_eq!(fixture.hint_count(), 0, "終了の待ち");
    assert!(fixture.session().autosave_in_flight());
    stop.release();
}

#[test]
fn l11_the_hint_is_shown_while_a_window_that_is_not_modal_is_open() {
    // 「エラー」
    let mut error = Fixture::new("lh-l11-error");
    let path = error.tmp.write("broken.wav", b"not audio");
    error.start_load("歌ってみたボーカル", &path);
    error.wait_jobs_and_reopen();
    assert!(!error.error_messages().is_empty());
    error.hover_files(&[&path]);
    assert_eq!(error.hint_count(), 1, "エラー");

    // 書き出しの設定
    let mut export = Fixture::new("lh-l11-export");
    let path = export.load_vocal_wav("a.wav", &l1_wav());
    export.open_export();
    assert_eq!(export.export_window_count(), 1);
    export.hover_files(&[&path]);
    assert_eq!(export.hint_count(), 1, "書き出しの設定");

    // 「テンポと拍子」
    let mut tempo = Fixture::new("lh-l11-tempo");
    let path = tempo.load_vocal_wav("a.wav", &l1_wav());
    tempo.open_tempo_window("— BPM");
    tempo.hover_files(&[&path]);
    assert_eq!(tempo.hint_count(), 1, "テンポと拍子");
}
