//! 手で直した値の上書きの画面のテスト (feature doc `docs/superpowers/specs/2026-12-22-f143-overwrite-manual.md` の
//! 検証項目 F1〜F4、F7〜F9)。 「補正」メニューの項目、確認の画面、実行の結果の出る所。 消す値と残す値そのものは
//! `vox-core` のテスト (`overwrite_tests`) が確かめる。
//!
//! 場面は `app_tests/auto_correction.rs` (数と有効) と `app_tests/timing_correction.rs` (補正の値) と同じ。
//! 期待値は literal で書く。

use std::sync::Arc;

use egui::accesskit::{Role, Toggled};
use egui::{Key, Shape};
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::{BeatResolution, Command, Note, NoteId};

use super::auto_correction::{APPLY, Kind, Spec, plain, with_auto};
use super::project::{CONFIRM, accepts_close, make_project};
use super::time_map_view::quantized;
use super::timing_correction::{auto_of, quantize_of, with_tempo, without_tempo};
use super::timing_drag::{hand, note_of, timed, timing_of};
use super::timing_nudge::rows_below_name;
use super::vocal_editor::{RATE, note};
use super::*;

const ITEM: &str = "手で直した音符も補正する…";
const TITLE: &str = "手で直した音符も補正しますか？";
const EXPLANATION: &str = "手で直した音の高さ・カーブ・揺れ・ふらつき・開始位置・長さを消して、自動で補正し直します。無音、発音位置の修正、分割と結合はそのまま残ります。「元に戻す」で戻せます。";
const CONFIRM_OVERWRITE: &str = "消して補正する";
const CANCEL: &str = "キャンセル";
const APPLY_SELECTED: &str = "選択を補正";
const NO_TEMPO: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";

/// 確認の画面の中身の幅の上限。
const CONTENT_WIDTH: f32 = 440.0;

fn all_label(count: usize) -> String {
    format!("すべての音符（手で直した音符 {count} 個）")
}

fn selected_label(count: usize) -> String {
    format!("選んだ音符（手で直した音符 {count} 個）")
}

impl Fixture {
    /// 「補正」メニューを開いて、上書きの項目が有効かを読み、閉じる。
    #[track_caller]
    fn overwrite_item_enabled(&mut self) -> bool {
        self.click_menu("補正");
        let enabled = !self.item_disabled(ITEM);
        self.click_menu("補正");
        enabled
    }

    /// 「補正」メニューの上書きの項目を押す。
    #[track_caller]
    fn choose_overwrite(&mut self) {
        self.choose_menu_item("補正", ITEM);
    }

    /// メニューから確認の画面を開く。
    #[track_caller]
    pub(super) fn open_overwrite(&mut self) {
        self.choose_overwrite();
        assert!(self.overwrite_dialog_shown(), "確認の画面が開く");
    }

    fn overwrite_dialog_shown(&self) -> bool {
        self.has_label(TITLE)
    }

    /// 対象のラジオボタン `label` の (選ばれているか, 押せるか)。
    #[track_caller]
    fn target_state(&self, label: &str) -> (bool, bool) {
        let node = self
            .harness
            .query_by_role_and_label(Role::RadioButton, label);
        assert!(node.is_some(), "対象「{label}」がある");
        node.map_or((false, false), |node| {
            let access = node.accesskit_node();
            (
                access.toggled() == Some(Toggled::True),
                !access.is_disabled(),
            )
        })
    }

    /// 対象のラジオボタン `label` をポインターで押す。
    #[track_caller]
    fn choose_target(&mut self, label: &str) {
        let node = self
            .harness
            .query_by_role_and_label(Role::RadioButton, label);
        assert!(node.is_some(), "対象「{label}」がある");
        let center = node.map(|node| node.rect().center());
        if let Some(center) = center {
            self.click_at(center);
        }
        self.harness.run_steps(3);
    }

    /// `消して補正する` の (中心の位置, 押せるか)。
    #[track_caller]
    fn confirm_button(&self) -> (Pos2, bool) {
        let node = self.query_part(Role::Button, CONFIRM_OVERWRITE);
        assert!(node.is_some(), "「{CONFIRM_OVERWRITE}」がある");
        node.map_or((Pos2::ZERO, false), |node| {
            (node.rect().center(), !node.accesskit_node().is_disabled())
        })
    }

    /// `消して補正する` をポインターで押す。
    #[track_caller]
    fn press_overwrite(&mut self) {
        let (center, _) = self.confirm_button();
        self.click_at(center);
        self.harness.run_steps(3);
    }

    /// トラック 0 の音符の手の値 (中心音高, 開始位置と長さ)。
    #[track_caller]
    fn hand_of(&self, id: u64) -> (Option<f64>, Option<(i64, u64)>) {
        (
            note_of(self, id).center.manual.map(|cents| cents.0),
            timing_of(self, id),
        )
    }
}

// ---- F1: メニューの項目 ----

#[test]
fn f1_the_item_is_disabled_without_a_hand_value_and_enabled_with_one() {
    for (name, specs) in [
        ("無音だけ", plain(&[Kind::Muted])),
        (
            "発音位置の修正・分割と結合だけ",
            plain(&[Kind::BoundariesOnly]),
        ),
        ("補正の音高の値だけ", with_auto(&[Kind::Plain])),
        ("無音と補正の値", with_auto(&[Kind::Muted])),
    ] {
        let mut fixture = Fixture::correction_fixture("ow-f1-none", std::slice::from_ref(&specs));
        assert!(!fixture.overwrite_item_enabled(), "{name}");
        // 押しても何も起きない
        fixture.choose_overwrite();
        assert!(!fixture.overwrite_dialog_shown(), "{name}");

        let mut with_one: Vec<Spec> = specs;
        with_one.push((Kind::HandPitch, false));
        let mut fixture = Fixture::correction_fixture("ow-f1-one", &[with_one]);
        assert!(fixture.overwrite_item_enabled(), "{name}");
    }
}

#[test]
fn f1_a_timing_value_alone_is_disabled_when_automatic_and_enabled_when_by_hand() {
    let mut fixture = Fixture::correction_fixture("ow-f1-timing", &[plain(&[Kind::Plain])]);
    fixture.install_analysis(vec![quantized(timed(1, 1100, 1400), 50_400, 14_400)], None);
    assert!(!fixture.overwrite_item_enabled(), "自動の値だけ");

    let mut fixture =
        Fixture::correction_fixture("ow-f1-timing-hand", &[plain(&[Kind::TimingOnly])]);
    assert!(fixture.overwrite_item_enabled(), "手の値");
}

#[test]
fn f1_a_hand_note_only_on_a_vocal_that_is_not_shown_enables_the_item() {
    let mut fixture = Fixture::correction_fixture(
        "ow-f1-hidden",
        &[plain(&[Kind::Plain]), plain(&[Kind::HandPitch])],
    );
    let track = fixture.track_id(1);
    assert!(fixture.session_mut().apply(Command::SetVisible {
        track,
        visible: false
    }));
    fixture.harness.run();
    assert!(fixture.overwrite_item_enabled());
    fixture.open_overwrite();
    assert_eq!(fixture.target_state(&all_label(1)), (true, true));
}

#[test]
fn f1_nothing_opens_while_closing_or_during_a_transaction() {
    let mut fixture = Fixture::correction_fixture("ow-f1-blocked", &[plain(&[Kind::HandPitch])]);
    let ctx = fixture.harness.ctx.clone();
    fixture
        .harness
        .state_mut()
        .run_menu_overwrite_for_test(&ctx, true);
    fixture.harness.run();
    assert!(!fixture.overwrite_dialog_shown(), "閉じる処理の最中");

    assert!(fixture.session_mut().begin_transaction());
    assert!(!fixture.overwrite_item_enabled(), "トランザクションの最中");
    fixture
        .harness
        .state_mut()
        .run_menu_overwrite_for_test(&ctx, false);
    fixture.harness.run();
    assert!(!fixture.overwrite_dialog_shown(), "トランザクションの最中");
    fixture.session_mut().discard_transaction();

    // 対照: どちらでもなければ開く
    fixture
        .harness
        .state_mut()
        .run_menu_overwrite_for_test(&ctx, false);
    fixture.harness.run();
    assert!(fixture.overwrite_dialog_shown());
}

#[test]
fn f1_opening_commits_the_pending_input_first() {
    let mut fixture = Fixture::correction_fixture("ow-f1-pending", &[plain(&[Kind::HandPitch])]);
    fixture.click_row(0);
    fixture.show_detail();
    fixture.replace_text("音量", "-6");
    assert_eq!(fixture.volume(), 0.0, "前提: まだ確定していない");
    let history = fixture.history();
    let ctx = fixture.harness.ctx.clone();
    fixture
        .harness
        .state_mut()
        .run_menu_overwrite_for_test(&ctx, false);
    assert_eq!(fixture.volume(), -6.0);
    assert_eq!(fixture.history(), history + 1);
}

// ---- F2: 確認の画面の文と数 ----

#[test]
fn f2_the_dialog_shows_the_sentences_and_counts_every_vocal_and_the_selection() {
    let mut fixture = Fixture::correction_fixture(
        "ow-f2",
        &[
            plain(&[
                Kind::HandPitch,
                Kind::Curve,
                Kind::ModulationOnly,
                Kind::TimingOnly,
                Kind::Muted,
                Kind::BoundariesOnly,
                Kind::Plain,
            ]),
            // トラック 0 と同じ識別子の音符。 選んだ音符の数には入らない
            plain(&[Kind::HandPitch, Kind::HandPitch, Kind::Plain]),
        ],
    );
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2, 5, 7]);
    fixture.open_overwrite();

    assert!(fixture.has_label(TITLE));
    assert!(fixture.has_label(EXPLANATION));
    assert_eq!(fixture.target_state(&all_label(6)), (false, true));
    assert_eq!(fixture.target_state(&selected_label(2)), (true, true));
    assert!(fixture.confirm_button().1);
    assert!(fixture.has_button(CANCEL));

    // 題・説明・対象・ボタンの順に上から並ぶ
    let top = |label: &str| fixture.harness.get_by_label(label).rect().top();
    let tops = [
        top(TITLE),
        top(EXPLANATION),
        top(&all_label(6)),
        top(&selected_label(2)),
        top(CONFIRM_OVERWRITE),
    ];
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");

    // 長い説明は、中身の幅の上限で折り返す
    let explanation = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == EXPLANATION => Some(text.galley),
        _ => None,
    });
    assert!(explanation.is_some(), "説明を描いている");
    if let Some(galley) = explanation {
        assert!(!galley.elided);
        assert!(galley.rows.len() >= 2, "折り返す");
        assert!(galley.size().x <= CONTENT_WIDTH, "幅 {}", galley.size().x);
    }
}

// ---- F3: 始めに選ぶ対象 ----

#[test]
fn f3_the_selected_target_needs_a_selected_note_with_a_hand_value() {
    for (name, selected, count) in [
        ("選択なし", &[][..], 0),
        ("手で直していない音符と無音だけ", &[2, 3][..], 0),
        ("手で直した音符が 1 個", &[1, 2, 3][..], 1),
    ] {
        let mut fixture = Fixture::correction_fixture(
            "ow-f3",
            &[plain(&[Kind::HandPitch, Kind::Plain, Kind::Muted])],
        );
        fixture.show_detail();
        fixture.select_notes_of(0, selected);
        fixture.open_overwrite();
        let has = count > 0;
        assert_eq!(
            fixture.target_state(&selected_label(count)),
            (has, has),
            "{name}"
        );
        assert_eq!(fixture.target_state(&all_label(1)), (!has, true), "{name}");
        assert!(fixture.confirm_button().1, "{name}");
    }
}

// ---- F4: 閉じ方と、開いている間 ----

/// トラック 0 に手で直した音符が 2 つ (1・2) と手で直していない音符 (3)。 音符 1 を選んである。
fn selected_fixture(label: &str) -> Fixture {
    let mut fixture = Fixture::correction_fixture(
        label,
        &[plain(&[Kind::HandPitch, Kind::HandPitch, Kind::Plain])],
    );
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture
}

#[test]
fn f4_cancel_and_escape_change_nothing() {
    for escape in [false, true] {
        let mut fixture = selected_fixture("ow-f4-cancel");
        let document = Arc::clone(fixture.session().document());
        let history = fixture.history();
        fixture.open_overwrite();
        // 対象を選び替えただけでは、何も変わらない
        fixture.choose_target(&all_label(2));
        assert_eq!(fixture.target_state(&all_label(2)), (true, true));
        fixture.choose_target(&selected_label(1));
        assert_eq!(fixture.target_state(&selected_label(1)), (true, true));
        assert!(Arc::ptr_eq(&document, fixture.session().document()));

        if escape {
            fixture.harness.key_press(Key::Escape);
            fixture.harness.run();
        } else {
            fixture.click_button(CANCEL);
        }
        assert!(!fixture.overwrite_dialog_shown(), "{escape}");
        assert!(
            Arc::ptr_eq(&document, fixture.session().document()),
            "{escape}"
        );
        assert_eq!(fixture.history(), history, "{escape}");
        assert_eq!(fixture.app().correction_result_text(), None, "{escape}");
        // 閉じた後は、選んでいた音符はそのまま
        assert_eq!(
            fixture.selected_note_ids(),
            [NoteId(1)].into_iter().collect(),
            "{escape}"
        );
    }
}

#[test]
fn f4_a_click_on_the_backdrop_does_not_close() {
    let mut fixture = selected_fixture("ow-f4-backdrop");
    let document = Arc::clone(fixture.session().document());
    fixture.open_overwrite();
    let screen = fixture.harness.ctx.content_rect();
    fixture.click_at(screen.left_bottom() + vec2(5.0, -5.0));
    fixture.harness.run_steps(3);
    assert!(fixture.overwrite_dialog_shown());
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
}

#[test]
fn f4_other_operations_are_ignored_while_the_dialog_is_open() {
    let mut fixture = selected_fixture("ow-f4-blocked");
    // 「元に戻す」で戻る履歴を 1 つ作る
    let track = fixture.track_id(0);
    assert!(
        fixture
            .session_mut()
            .apply(Command::SetVolume { track, db: -6.0 })
    );
    fixture.harness.run();
    fixture.show_guide();
    fixture.open_overwrite();
    let document = Arc::clone(fixture.session().document());
    let history = fixture.history();

    fixture.ctrl_z();
    fixture.harness.key_press(Key::Delete);
    fixture.harness.run();
    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    assert!(!fixture.session().is_playing(), "Space");
    fixture.press_step(APPLY);
    fixture.click_menu("編集");
    assert!(
        fixture.menu_item("すべての音符を選択").is_none(),
        "メニュー"
    );

    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);
    assert!(fixture.overwrite_dialog_shown());

    // 対照: 閉じれば、Delete は選んだ音符を無音にし、Ctrl+Z は版を戻し、同じボタンが働く
    fixture.click_button(CANCEL);
    assert!(!note_of(&fixture, 1).muted, "前提");
    fixture.harness.key_press(Key::Delete);
    fixture.harness.run();
    assert!(note_of(&fixture, 1).muted, "Delete");
    assert_eq!(fixture.history(), history + 1, "Delete");
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *document, "Ctrl+Z");
    assert_eq!(fixture.history(), history, "Ctrl+Z");
    fixture.press_step(APPLY);
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn f4_the_export_window_does_not_respond_while_the_dialog_is_open() {
    let mut fixture = selected_fixture("ow-f4-export");
    fixture.open_export();
    let responds = |fixture: &Fixture| {
        ["書き出す…", "閉じる"].map(|label| !fixture.export_button_disabled(label))
    };
    assert_eq!(responds(&fixture), [true; 2], "確認の前");

    fixture.open_overwrite();
    assert_eq!(responds(&fixture), [false; 2], "確認の間");
    fixture.press_export_button("閉じる");
    assert_eq!(fixture.export_window_count(), 1);
    fixture.press_export_button("書き出す…");
    assert_eq!(fixture.dialog.export_calls(), 0, "確認の間は始めない");

    // 対照: 確認を閉じれば、同じ設定画面の同じボタンが働く
    fixture.click_button(CANCEL);
    assert_eq!(responds(&fixture), [true; 2], "確認の後");
    fixture.dialog.push_export(None);
    fixture.press_export_button("書き出す…");
    assert_eq!(fixture.dialog.export_calls(), 1);
}

#[test]
fn f4_the_counts_follow_the_document_and_an_emptied_target_stays_selected() {
    let mut fixture = selected_fixture("ow-f4-recount");
    fixture.open_overwrite();
    assert_eq!(fixture.target_state(&selected_label(1)), (true, true));
    assert_eq!(fixture.target_state(&all_label(2)), (false, true));

    // 解析の反映で、選んでいた音符がなくなる
    let mut replaced: Vec<Note> = (11..=13)
        .map(|id| note(id, id as i64 * 24_000, 12_000, 6040.0, 1.0))
        .collect();
    for made in &mut replaced {
        made.center.manual = Some(vox_core::Cents(6200.0));
    }
    fixture.install_analysis(replaced, None);
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());
    assert_eq!(fixture.target_state(&selected_label(0)), (true, false));
    assert_eq!(fixture.target_state(&all_label(3)), (false, true));
    assert!(!fixture.confirm_button().1);

    // 押せないボタンを押しても、何も起きない
    fixture.press_overwrite();
    assert!(fixture.overwrite_dialog_shown());
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
    assert_eq!(fixture.history(), history);

    // もう一方は選べる
    fixture.choose_target(&all_label(3));
    assert_eq!(fixture.target_state(&all_label(3)), (true, true));
    assert!(fixture.confirm_button().1);

    // どちらも 0 個なら、選んでいる対象のまま押せない
    fixture.install_analysis(vec![note(21, 48_000, 24_000, 6040.0, 1.0)], None);
    assert_eq!(fixture.target_state(&all_label(0)), (true, false));
    assert_eq!(fixture.target_state(&selected_label(0)), (false, false));
    assert!(!fixture.confirm_button().1);
}

/// ファイル操作を止められる `ScriptFs` を通し、手で直した音符を持つボーカルを読み込んだもの (未保存の変更がある)。
/// `make` は、起動の前に一時フォルダで行う準備。
pub(super) fn scripted_fixture(
    label: &str,
    make: impl FnOnce(&TempDir),
) -> (Fixture, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_config(label, |config, tmp| {
        config.fs = fs.clone();
        make(tmp);
    });
    fixture.load_wav("cover.wav", RATE, RATE as usize * 10);
    fixture.calibrate_default(Some(1000.0));
    let mut made = note(1, 48_000, 24_000, 6040.0, 1.0);
    made.center.manual = Some(vox_core::Cents(6200.0));
    fixture.install_analysis(vec![made], None);
    (fixture, fs)
}

#[test]
fn f4_a_new_project_waits_until_the_dialog_is_closed() {
    let (mut fixture, fs) = scripted_fixture("ow-f4-new-waits", |_| {});
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    let saved_dir = fixture.tmp.path().join("saved");
    fixture.dialog.push_save(Some(saved_dir));
    fixture.file_item("新規プロジェクト");
    fixture.click_button("保存する");
    stop.wait_arrived();
    fixture.harness.run();
    fixture.open_overwrite();

    stop.release();
    fixture.wait_saved();
    fixture.harness.run_steps(3);
    assert!(fixture.overwrite_dialog_shown(), "画面は閉じない");
    assert_eq!(fixture.track_count(), 1, "閉じるまで新規にしない");

    fixture.click_button(CANCEL);
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "閉じると新規になる");
    assert!(!fixture.overwrite_dialog_shown());
    assert_eq!(fixture.history(), 0);
}

#[test]
fn f4_closing_after_a_save_closes_the_dialog_and_changes_nothing() {
    let (mut fixture, fs) = scripted_fixture("ow-f4-closing", |_| {});
    let stop = fixture.guard(fs.stop(Op::CreateNew, "project.json.tmp"));
    let saved_dir = fixture.tmp.path().join("saved");
    fixture.dialog.push_save(Some(saved_dir));
    fixture.request_close();
    fixture.click_button("保存する");
    stop.wait_arrived();
    fixture.harness.run();
    fixture.open_overwrite();
    let document = Arc::clone(fixture.session().document());

    stop.release();
    fixture.wait_saved();
    fixture.harness.run_steps(5);
    assert!(!fixture.overwrite_dialog_shown());
    assert!(Arc::ptr_eq(&document, fixture.session().document()));
}

#[test]
fn f4_a_project_being_opened_waits_until_the_dialog_is_closed() {
    let mut other = PathBuf::new();
    let (mut fixture, fs) = scripted_fixture("ow-f4-hold", |tmp| {
        let a = tmp.write("a.wav", &l1_wav());
        other = make_project(tmp.path(), "other", &[&a], &[1.0]);
    });
    let stop = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.dialog.push_folder(Some(other));
    fixture.file_item("開く…");
    fixture.click_button("保存しない");
    stop.wait_arrived();
    fixture.harness.run();
    assert!(fixture.session().is_opening(), "前提");
    fixture.open_overwrite();

    stop.release();
    fixture.wait_jobs_and_reopen();
    fixture.harness.run_steps(3);
    assert!(fixture.overwrite_dialog_shown());
    assert_eq!(fixture.volume(), 0.0, "差し替えを待たせる");

    fixture.click_button(CANCEL);
    fixture.wait_reopen();
    assert_eq!(fixture.volume(), 1.0, "閉じると差し替わる");
}

#[test]
fn f4_a_close_request_is_cancelled_and_the_dialog_stays() {
    for saved in [false, true] {
        let mut fixture = selected_fixture("ow-f4-close");
        if saved {
            fixture.save_as("song");
            assert!(!fixture.session().is_dirty(), "前提");
        }
        fixture.open_overwrite();
        let commands = fixture.request_close();
        assert!(!accepts_close(&commands), "{saved}: {commands:?}");
        assert!(fixture.overwrite_dialog_shown(), "{saved}");
        assert!(!fixture.has_label(CONFIRM), "{saved}");
    }
}

// ---- F7・F8: 実行 ----

/// 120 BPM、16 分の線 (6000 フレームおき) の場面。 音符は 4 つで、どれも中心 6040 セント、線の 25 ms 手前から始まる。
/// 1 は音高を手で直し (6200)、2 は無音で音高も手で直し、3 は開始位置を手で直し (3150 ms)、4 は手の値がない。
pub(super) fn run_scene(label: &str) -> Fixture {
    let mut by_hand = note(1, 52_800, 14_400, 6040.0, 1.0);
    by_hand.center.manual = Some(vox_core::Cents(6200.0));
    let mut muted = note(2, 100_800, 14_400, 6040.0, 1.0);
    muted.muted = true;
    muted.center.manual = Some(vox_core::Cents(6100.0));
    let notes = vec![
        by_hand,
        muted,
        hand(note(3, 148_800, 14_400, 6040.0, 1.0), 3150, 300),
        note(4, 196_800, 14_400, 6040.0, 1.0),
    ];
    let mut fixture = with_tempo(
        label,
        notes,
        &[(1100, 1400), (2100, 2400), (3100, 3400), (4100, 4400)],
    );
    fixture.set_resolution(BeatResolution::Sixteenth);
    fixture
}

/// 「詳細」の補正率とタイミングの強さを置いてから、ガイドに戻る。
fn set_detail_values(fixture: &mut Fixture, percent: f64, timing: f64) {
    fixture.show_detail();
    fixture.set_percent(percent);
    let slider = fixture.side_node(Role::Slider, "タイミングの強さ");
    assert!(slider.is_some(), "タイミングの強さのスライダーがある");
    if let Some(slider) = slider {
        slider.set_value_accesskit(timing);
    }
    fixture.harness.run();
    assert_eq!(f64::from(fixture.app().timing_percent()), timing, "前提");
}

/// `document` の前後を、「元に戻す」と「やり直す」で行き来できることを確かめる。
#[track_caller]
fn assert_one_history_entry(fixture: &mut Fixture, before: &vox_core::Document, history: usize) {
    assert_eq!(fixture.history(), history + 1);
    let after = (**fixture.session().document()).clone();
    fixture.ctrl_z();
    assert!(**fixture.session().document() == *before, "元に戻す");
    fixture.edit_menu("やり直す");
    assert!(**fixture.session().document() == after, "やり直す");
}

#[test]
fn f8_all_notes_use_the_step_3_strengths_and_show_in_the_result_line() {
    let mut fixture = run_scene("ow-f8-all");
    set_detail_values(&mut fixture, 30.0, 100.0);
    // ステータス表示に文を出しておく (音符 4 は手の値がないので、開くときの対象は `すべての音符`)
    fixture.select_notes_of(0, &[4]);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(rows_below_name(&fixture).len(), 1, "前提");
    fixture.show_guide();
    // ①-3 は、音高 50%、タイミング 80%
    fixture.press_step("補正の強さ: 弱い");
    fixture.choose_timing("強い");
    let before = (**fixture.session().document()).clone();
    let history = fixture.history();

    fixture.open_overwrite();
    assert_eq!(fixture.target_state(&all_label(3)), (true, true));
    fixture.press_overwrite();

    assert!(!fixture.overwrite_dialog_shown());
    assert_eq!(
        [1, 2, 3, 4].map(|id| fixture.hand_of(id)),
        [(None, None); 4]
    );
    assert_eq!(
        [1, 2, 3, 4].map(|id| auto_of(&fixture, id)),
        [Some(6020.0); 4]
    );
    assert_eq!(
        [1, 2, 3, 4].map(|id| quantize_of(&fixture, id)),
        [
            Some((53_760, 14_400)),
            None,
            Some((149_760, 14_400)),
            Some((197_760, 14_400)),
        ]
    );
    assert!(note_of(&fixture, 2).muted, "無音は残る");
    // 手で直した音符の数は、消した後の版の無音の音符の 1 個だけ
    assert_eq!(
        fixture.step_sentences(),
        ["音の高さ 4 個、タイミング 3 個を補正しました"]
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 1 個の高さは、そのままです")
    );
    assert_eq!(rows_below_name(&fixture), [""; 0], "前の文は消える");
    assert_one_history_entry(&mut fixture, &before, history);
}

#[test]
fn f8_selected_notes_use_the_detail_values_and_show_in_the_status() {
    let mut fixture = run_scene("ow-f8-selected");
    // 結果の行を出しておく
    fixture.press_step(APPLY);
    let result = fixture.app().correction_result_text();
    assert!(result.is_some(), "前提");
    set_detail_values(&mut fixture, 30.0, 100.0);
    fixture.select_notes_of(0, &[1, 4]);
    let before = (**fixture.session().document()).clone();
    let unselected = [note_of(&fixture, 2), note_of(&fixture, 3)];
    let history = fixture.history();

    fixture.open_overwrite();
    assert_eq!(fixture.target_state(&selected_label(1)), (true, true));
    fixture.press_overwrite();

    assert!(!fixture.overwrite_dialog_shown());
    assert_eq!([1, 4].map(|id| fixture.hand_of(id)), [(None, None); 2]);
    // 音高 30% (6040 → 6028)、タイミング 100% (線ちょうど)
    assert_eq!([1, 4].map(|id| auto_of(&fixture, id)), [Some(6028.0); 2]);
    assert_eq!(
        [1, 4].map(|id| quantize_of(&fixture, id)),
        [Some((54_000, 14_400)), Some((198_000, 14_400))]
    );
    assert_eq!(
        [note_of(&fixture, 2), note_of(&fixture, 3)],
        unselected,
        "選んでいない音符は変わらない"
    );
    assert_eq!(
        rows_below_name(&fixture),
        ["2 個の音符のタイミングを補正しました"]
    );
    assert_eq!(fixture.app().correction_result_text(), result);
    assert_one_history_entry(&mut fixture, &before, history);
}

#[test]
fn s8_the_untouched_rate_overwrites_the_selected_notes_at_50_percent() {
    let mut fixture = run_scene("ow-s8");
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 4]);
    fixture.open_overwrite();
    assert_eq!(fixture.target_state(&selected_label(1)), (true, true));
    fixture.press_overwrite();

    // 起動時の 50% (6040 → 6020)
    assert_eq!([1, 4].map(|id| auto_of(&fixture, id)), [Some(6020.0); 2]);
}

// ---- F9: タイミングを補正しないとき ----

/// 開始位置の手の値と前の自動の値を持つ音符 1 つ (1100〜1400 ms、中心 6040 セント)。
fn timed_scene(label: &str, tempo: bool) -> Fixture {
    let made = quantized(
        hand(note(1, 52_800, 14_400, 6040.0, 1.0), 1150, 300),
        50_400,
        14_400,
    );
    let build = if tempo { with_tempo } else { without_tempo };
    let mut fixture = build(label, vec![made], &[(1100, 1400)]);
    fixture.set_resolution(BeatResolution::Sixteenth);
    assert_eq!(quantize_of(&fixture, 1), Some((50_400, 14_400)), "前提");
    assert!(fixture.hand_of(1).1.is_some(), "前提");
    fixture
}

/// (場面の名前, 選んだ音符か, テンポがあるか, 結果の行, ステータス表示)
type TimingOffCase = (
    &'static str,
    bool,
    bool,
    &'static [&'static str],
    &'static [&'static str],
);

#[test]
fn f9_without_a_timing_correction_only_the_pitch_is_corrected() {
    const ONE_PITCH: &str = "音の高さ 1 個を補正しました";
    let cases: [TimingOffCase; 4] = [
        ("しない・全体", false, true, &[ONE_PITCH], &[]),
        ("0%・選んだ音符", true, true, &[], &[]),
        (
            "テンポなし・全体",
            false,
            false,
            &[ONE_PITCH, NO_TEMPO],
            &[],
        ),
        ("テンポなし・選んだ音符", true, false, &[], &[NO_TEMPO]),
    ];
    for (name, selected, tempo, result, status) in cases {
        let mut fixture = timed_scene("ow-f9", tempo);
        if name == "しない・全体" {
            fixture.choose_timing("しない");
        }
        // 「詳細」の補正率は 30% (6040 → 6028)。 ①-3 は ふつう (80%。 → 6008)
        let timing = if name == "0%・選んだ音符" {
            0.0
        } else {
            50.0
        };
        set_detail_values(&mut fixture, 30.0, timing);
        if selected {
            fixture.select_notes_of(0, &[1]);
        }
        let history = fixture.history();
        fixture.open_overwrite();
        fixture.press_overwrite();

        assert_eq!(fixture.hand_of(1), (None, None), "{name}");
        assert_eq!(quantize_of(&fixture, 1), None, "{name}");
        let pitch = if selected { 6028.0 } else { 6008.0 };
        assert_eq!(auto_of(&fixture, 1), Some(pitch), "{name}");
        assert_eq!(fixture.history(), history + 1, "{name}");
        assert_eq!(rows_below_name(&fixture), status, "{name}");
        fixture.show_guide();
        assert_eq!(fixture.step_sentences(), result, "{name}");
    }
}
