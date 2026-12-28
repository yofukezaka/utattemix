//! 音符と解析と補正のほかの部品の、押せない理由の画面のテスト (feature doc `2026-12-27-f199-hover-hints.md` の検証項目
//! H3・H5〜H8・H11・H14)。 期待値は feature doc の `### 理由の表` の literal (最後の句点は f203 で外した)。

use std::sync::Arc;

use egui::accesskit::Role;
use egui::vec2;
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::{Command, Seconds};

use super::autosave::stopped_write_scene_with;
use super::disabled_reasons_notes::{Shown, blocked, open, silent};
use super::edit_during_save::{Entrance, saved_scene};
use super::loop_range::one_second_fixture;
use super::project::s14;
use super::*;

const NOT_YET: &str = "今後のバージョンで使えるようになります";
const NOTHING_TO_UNDO: &str = "元に戻せる操作がありません";
const NOTHING_TO_REDO: &str = "やり直せる操作がありません";
const SAVING: &str = "保存が終わると使えます";
const OPENING: &str = "プロジェクトを開き終わると使えます";
const NOTHING_TO_CLEAR_RECENT: &str = "消せる項目がありません";
const NO_TRACK: &str = "トラックを選ぶと使えます";
const NO_RANGE: &str = "タイムラインをドラッグして範囲を選ぶと使えます";
const SHORT_RANGE: &str = "曲の中で 0.1 秒以上選んでください";
const NO_LOOP_RANGE: &str = "ループ範囲がありません";
const RELINKING: &str = "ファイルを確かめ終わると使えます";
const RELINK_HINT: &str = "元の音源ファイルを選び直すと、また使えるようになります";
const NO_TEMPO: &str = "BPM を入力すると使えます";
const BPM_OUT_OF_RANGE: &str = "BPM が 20〜400 の外になるため、使えません";
const SECTION_HERE: &str = "この位置では、もうテンポが切り替わっています";
const FIRST_SECTION: &str = "最初のテンポは削除できません";
const NO_DETECTED: &str = "自動で判定した値がありません";
const STILL_DETECTED: &str = "自動で判定した値のままです";
const NO_TARGET: &str = "対象の音符がありません";
const NO_SELECTION_RANGE: &str = "タイムラインで、曲の中の範囲を選ぶと使えます";
const NO_LOOP_IN_SONG: &str = "曲の中にループ範囲を決めると使えます";

const HALF: &str = "半分にする";
const DOUBLE: &str = "2 倍にする";
const BAR_START: &str = "再生位置を小節の頭にする";
const ADD_SECTION: &str = "再生位置からテンポを変える";
const REMOVE_SECTION: &str = "この区切りを削除する";
const RESET: &str = "自動判定の値に戻す";
const TEMPO_BUTTONS: [&str; 6] = [HALF, DOUBLE, BAR_START, ADD_SECTION, REMOVE_SECTION, RESET];

impl Fixture {
    /// サブメニューを開いて、項目 `item` の (有効か, ホバーの行) を読み、メニューを閉じる。
    #[track_caller]
    fn submenu_shown(&mut self, path: &[&str], item: &str) -> Shown {
        self.open_menu(path);
        let shown = self.item_shown(item);
        self.click_menu(path[0]);
        shown
    }

    /// 「テンポと拍子」の 6 つのボタンの (有効か, ホバーの行)。 画面は開いておく。
    #[track_caller]
    fn tempo_shown(&mut self) -> [Shown; 6] {
        TEMPO_BUTTONS.map(|name| self.part_shown(Role::Button, name))
    }

    /// 書き出しの画面の範囲の一覧で、名前が `prefix` で始まる項目の (有効か, ホバーの行)。 一覧は閉じる。
    #[track_caller]
    fn export_range_shown(&mut self, prefix: &str) -> Shown {
        self.combo_choices("範囲");
        let found = self
            .popup_choices()
            .into_iter()
            .find(|node| {
                node.accesskit_node()
                    .label()
                    .is_some_and(|label| label.starts_with(prefix))
            })
            .map(|node| (!node.accesskit_node().is_disabled(), node.rect().center()));
        assert!(found.is_some(), "範囲の一覧に「{prefix}」がある");
        let (enabled, pos) = found.unwrap_or((false, Pos2::ZERO));
        let lines = self.tooltip_lines(pos);
        self.harness.key_press(egui::Key::Escape);
        self.harness.run_steps(3);
        (enabled, lines)
    }

    /// ツールバーの比較対象の一覧の、項目 `name` の (有効か, ホバーの行)。 一覧は閉じる。
    #[track_caller]
    fn compare_choice_shown(&mut self, name: &str) -> Shown {
        self.combo_choices("比較対象");
        let enabled = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name))
            .map(|node| !node.accesskit_node().is_disabled());
        assert!(enabled.is_some(), "比較対象の一覧に「{name}」がある");
        let pos = self.choice_center(name);
        let lines = self.tooltip_lines(pos);
        self.harness.key_press(egui::Key::Escape);
        self.harness.run_steps(3);
        (enabled.unwrap_or(false), lines)
    }
}

// ---- H14・H5: 「編集」の元に戻す・やり直す ----

#[test]
fn h14_the_edit_menu_undo_and_redo_give_only_the_reason() {
    let mut fixture = Fixture::new("dr-rest-history");
    assert_eq!(
        fixture.menu_shown("編集", "元に戻す"),
        blocked(NOTHING_TO_UNDO)
    );
    assert_eq!(
        fixture.menu_shown("編集", "やり直す"),
        blocked(NOTHING_TO_REDO)
    );

    fixture.load_wav("cover.wav", 44100, 100);
    assert_eq!(fixture.menu_shown("編集", "元に戻す"), open());
    assert_eq!(
        fixture.menu_shown("編集", "やり直す"),
        blocked(NOTHING_TO_REDO)
    );

    assert!(fixture.session_mut().undo());
    fixture.harness.run();
    assert_eq!(
        fixture.menu_shown("編集", "元に戻す"),
        blocked(NOTHING_TO_UNDO)
    );
    assert_eq!(fixture.menu_shown("編集", "やり直す"), open());
}

#[test]
fn h8_the_edit_menu_history_gives_no_reason_during_a_transaction() {
    let mut fixture = Fixture::new("dr-rest-history-drag");
    assert!(fixture.session_mut().begin_transaction());
    fixture.harness.run_steps(3);
    assert_eq!(fixture.menu_shown("編集", "元に戻す"), silent());
    assert_eq!(fixture.menu_shown("編集", "やり直す"), silent());
    assert!(fixture.session().in_transaction());
}

// ---- H7: まだない機能 ----

#[test]
fn h7_every_feature_not_yet_available_says_the_same_sentence() {
    let mut fixture = Fixture::new("dr-rest-not-yet");
    fixture.make_taller(1400.0);

    assert_eq!(fixture.compare_choice_shown("オリジナル"), blocked(NOT_YET));
    for name in ["比較なし", "補正前"] {
        assert_eq!(fixture.compare_choice_shown(name), open(), "{name}");
    }

    fixture.open_menu(&["再生", "比較して聴く"]);
    let radio = fixture.menu_radio("オリジナル").map(|node| {
        let access = node.accesskit_node();
        (!access.is_disabled(), node.rect().center())
    });
    let (enabled, pos) = radio.expect("「オリジナル」のラジオの項目");
    assert_eq!((enabled, fixture.tooltip_lines(pos)), blocked(NOT_YET));
    fixture.click_menu("再生");

    fixture.open_menu(&["表示"]);
    let check = fixture.menu_check("お手本のピッチ").map(|node| {
        let access = node.accesskit_node();
        (!access.is_disabled(), node.rect().center())
    });
    let (enabled, pos) = check.expect("「お手本のピッチ」の項目");
    assert_eq!((enabled, fixture.tooltip_lines(pos)), blocked(NOT_YET));
    fixture.click_menu("表示");

    fixture.open_guide();
    for (heading, titles) in [
        (
            "▸ ② もっと補正",
            &["オリジナル音源を読み込む", "オリジナル基準で補正"][..],
        ),
        (
            "▸ ③ MIX",
            &[
                "声の大きさをそろえる",
                "気になるところの音量を手で直す",
                "エフェクトをかける",
                "バランスと音圧を整える",
            ][..],
        ),
    ] {
        fixture.click_button(heading);
        for title in titles {
            assert_eq!(
                fixture.guide_shown(Role::Label, title),
                blocked(NOT_YET),
                "{title}"
            );
        }
    }
}

#[test]
fn h7_an_elided_unavailable_step_title_shows_the_whole_title_and_then_the_reason() {
    const LONG: &str = "気になるところの音量を手で直す";
    let mut fixture = Fixture::new("dr-rest-elided");
    fixture.click_button("▸ ③ MIX");
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));

    assert_eq!(
        fixture.guide_shown(Role::Label, LONG),
        (false, vec![LONG.to_string(), NOT_YET.to_string()])
    );
    // 省いていない題は、理由だけ
    assert_eq!(
        fixture.guide_shown(Role::Label, "エフェクトをかける"),
        blocked(NOT_YET)
    );
}

// ---- H5・H6: 「ファイル」 ----

/// 「ファイル」の 4 項目 (新規プロジェクト、開く…、保存、名前を付けて保存…) と、「最近使ったプロジェクト」の項目
/// `other.voxproj` の (有効か, ホバーの行)。
#[track_caller]
fn file_shown(fixture: &mut Fixture) -> [Shown; 5] {
    [
        fixture.menu_shown("ファイル", "新規プロジェクト"),
        fixture.menu_shown("ファイル", "開く…"),
        fixture.menu_shown("ファイル", "保存"),
        fixture.menu_shown("ファイル", "名前を付けて保存…"),
        fixture.submenu_shown(&["ファイル", "最近使ったプロジェクト"], "other.voxproj"),
    ]
}

#[test]
fn h5_the_file_items_wait_for_the_save() {
    let (mut fixture, fs) = saved_scene("dr-rest-saving");
    for (index, shown) in file_shown(&mut fixture).into_iter().enumerate() {
        assert_eq!(shown, open(), "{index}");
    }

    let save = fixture.start_plain_save(&fs);
    for (index, shown) in file_shown(&mut fixture).into_iter().enumerate() {
        assert_eq!(shown, blocked(SAVING), "{index}");
    }
    // 「一覧をすべて消す」は保存の最中も押せる
    assert_eq!(
        fixture.submenu_shown(&["ファイル", "最近使ったプロジェクト"], "一覧をすべて消す"),
        open()
    );

    fixture.finish_save(&save);
    for (index, shown) in file_shown(&mut fixture).into_iter().enumerate() {
        assert_eq!(shown, open(), "{index}");
    }
}

#[test]
fn h6_saving_comes_before_opening_on_the_file_items() {
    let (mut fixture, fs) = saved_scene("dr-rest-opening");
    let opening = fixture.guard(fs.stop(Op::OpenRead, "a.wav"));
    fixture.choose_entrance(Entrance::Open);
    fixture.click_button("保存しない");
    opening.wait_arrived();
    fixture.harness.run();

    // 開いている途中だけ: 保存の 2 項目は押せる
    assert_eq!(
        file_shown(&mut fixture),
        [
            blocked(OPENING),
            blocked(OPENING),
            open(),
            open(),
            blocked(OPENING)
        ]
    );

    let save = fixture.start_plain_save(&fs);
    for (index, shown) in file_shown(&mut fixture).into_iter().enumerate() {
        assert_eq!(shown, blocked(SAVING), "{index}");
    }

    save.release();
    opening.release();
    fixture.wait_saved();
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.menu_shown("ファイル", "開く…"), open());
}

#[test]
fn h8_the_empty_recent_placeholder_is_silent_and_clear_says_there_is_nothing() {
    let mut fixture = Fixture::new("dr-rest-recent");
    let path: &[&str] = &["ファイル", "最近使ったプロジェクト"];
    assert_eq!(
        fixture.submenu_shown(path, "最近使ったプロジェクトはありません"),
        silent()
    );
    assert_eq!(
        fixture.submenu_shown(path, "一覧をすべて消す"),
        blocked(NOTHING_TO_CLEAR_RECENT)
    );

    fixture.load_a();
    fixture.save_as("song");
    assert_eq!(fixture.submenu_shown(path, "一覧をすべて消す"), open());
}

// ---- H8: 「ヘルプ」 ----

#[test]
fn h8_the_unavailable_help_items_give_no_reason() {
    let mut fixture = Fixture::new("dr-rest-help");
    for item in ["使い方", "ショートカット一覧", "バージョン情報"] {
        assert_eq!(fixture.menu_shown("ヘルプ", item), silent(), "{item}");
    }
}

// ---- H5: 「トラック」「再生」 ----

#[test]
fn h5_deleting_a_track_needs_a_selected_track() {
    let mut fixture = Fixture::new("dr-rest-delete");
    assert_eq!(
        fixture.menu_shown("トラック", "トラックを削除"),
        blocked(NO_TRACK)
    );
    fixture.load_wav("cover.wav", 44100, 100);
    fixture.click_row(0);
    assert_eq!(fixture.menu_shown("トラック", "トラックを削除"), open());
}

#[test]
fn h11_the_loop_selection_item_needs_a_tenth_of_a_second_inside_the_song() {
    const ITEM: &str = "選択範囲をループ範囲にする";
    // 曲は 1 秒
    let mut fixture = one_second_fixture("dr-rest-loop-selection");
    assert_eq!(fixture.menu_shown("再生", ITEM), blocked(NO_RANGE));

    for (start, end, expected) in [
        (0.2, 0.299, blocked(SHORT_RANGE)),
        (0.2, 0.3, open()),
        // 曲の終わりをまたぐ範囲は、切った後の長さで見る
        (0.901, 2.0, blocked(SHORT_RANGE)),
        (0.9, 2.0, open()),
    ] {
        fixture.select_range(start, end);
        assert_eq!(fixture.menu_shown("再生", ITEM), expected, "{start}〜{end}");
    }
}

#[test]
fn h5_clearing_the_loop_range_needs_a_loop_range() {
    let mut fixture = one_second_fixture("dr-rest-loop-clear");
    assert_eq!(
        fixture.menu_shown("再生", "ループ範囲を消す"),
        blocked(NO_LOOP_RANGE)
    );
    fixture.put_loop_range(0.2, 0.8);
    assert_eq!(fixture.menu_shown("再生", "ループ範囲を消す"), open());
}

// ---- H3: 「再リンク」 ----

#[test]
fn h3_relink_explains_when_enabled_and_says_why_while_checking_the_file() {
    let fs = ScriptFs::new();
    let (mut fixture, _a, _project) = s14("dr-rest-relink", Some(Arc::clone(&fs)));
    fixture.show_detail();
    fixture.click_row(0);
    let copy = fixture.tmp.write("a-copy.wav", &l1_wav());
    let explained = (true, vec![RELINK_HINT.to_string()]);
    assert_eq!(fixture.part_shown(Role::Button, "再リンク"), explained);

    let stop = fixture.guard(fs.stop(Op::OpenRead, "a-copy.wav"));
    fixture.dialog.push(Some(copy));
    fixture.click_button("再リンク");
    stop.wait_arrived();
    fixture.harness.run();
    assert_eq!(
        fixture.part_shown(Role::Button, "再リンク"),
        blocked(RELINKING)
    );

    fixture.click_button("キャンセル");
    stop.release();
    fixture.wait_jobs();
    assert_eq!(fixture.part_shown(Role::Button, "再リンク"), explained);
}

// ---- H5・H6・H11: 「テンポと拍子」 ----

#[test]
fn h6_without_a_tempo_the_tempo_buttons_ask_to_enter_the_bpm_first() {
    let mut fixture = Fixture::new("dr-rest-no-tempo");
    fixture.load_silent_karaoke(20);
    fixture.open_tempo_window("— BPM");
    assert_eq!(
        fixture.tempo_shown(),
        [
            blocked(NO_TEMPO),
            blocked(NO_TEMPO),
            blocked(NO_TEMPO),
            blocked(NO_TEMPO),
            blocked(NO_TEMPO),
            blocked(NO_DETECTED),
        ]
    );
}

#[test]
fn h5_the_tempo_buttons_say_why_for_the_section_at_the_playhead() {
    let mut fixture = Fixture::new("dr-rest-sections");
    fixture.load_silent_karaoke(20);
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    assert_eq!(
        fixture.tempo_shown(),
        [
            open(),
            open(),
            open(),
            open(),
            blocked(FIRST_SECTION),
            blocked(NO_DETECTED),
        ]
    );

    fixture.apply_tempo(Command::AddTempoSection { at: Seconds(8.0) });
    fixture.seek_to(8.0);
    assert_eq!(
        fixture.part_shown(Role::Button, ADD_SECTION),
        blocked(SECTION_HERE)
    );
    assert_eq!(fixture.part_shown(Role::Button, REMOVE_SECTION), open());
    fixture.seek_to(9.0);
    assert_eq!(fixture.part_shown(Role::Button, ADD_SECTION), open());
}

#[test]
fn h5_the_reset_button_needs_a_detected_value_and_a_change_by_hand() {
    let mut fixture = Fixture::new("dr-rest-reset");
    fixture.load_silent_karaoke(20);
    fixture.detect_sections(&[(None, 120.0, 0.0)], false);
    fixture.open_tempo_window("120 BPM 推定");
    assert_eq!(
        fixture.part_shown(Role::Button, RESET),
        blocked(STILL_DETECTED)
    );
    fixture.set_bpm(0.0, 100.0);
    assert_eq!(fixture.part_shown(Role::Button, RESET), open());
}

#[test]
fn h11_half_and_double_stop_at_the_ends_of_the_bpm_range() {
    let mut fixture = Fixture::new("dr-rest-bpm-range");
    fixture.set_bpm(0.0, 120.0);
    fixture.open_tempo_window("120 BPM");
    for (bpm, half, double) in [
        (40.0, open(), open()),
        (39.99, blocked(BPM_OUT_OF_RANGE), open()),
        (200.0, open(), open()),
        (200.01, open(), blocked(BPM_OUT_OF_RANGE)),
    ] {
        fixture.set_bpm(0.0, bpm);
        assert_eq!(fixture.part_shown(Role::Button, HALF), half, "{bpm}");
        assert_eq!(fixture.part_shown(Role::Button, DOUBLE), double, "{bpm}");
    }
}

#[test]
fn h8_only_closing_gives_no_reason_in_the_tempo_window() {
    let (mut fixture, stop) = stopped_write_scene_with("dr-rest-closing", |fixture| {
        fixture.set_bpm(0.0, 120.0);
        fixture.open_tempo_window("120 BPM");
    });
    fixture.push_close();
    fixture.harness.run_steps(3);

    // 閉じる処理だけで押せないもの
    assert_eq!(fixture.part_shown(Role::Button, HALF), silent());
    // 閉じる処理のほかの条件でも押せないもの
    assert_eq!(
        fixture.part_shown(Role::Button, REMOVE_SECTION),
        blocked(FIRST_SECTION)
    );
    stop.release();
}

// ---- H5: 手で直した音符も補正する画面 ----

#[test]
fn h5_the_overwrite_dialog_says_there_are_no_target_notes() {
    const SELECTED_NONE: &str = "選んだ音符（手で直した音符 0 個）";
    const ALL_ONE: &str = "すべての音符（手で直した音符 1 個）";
    const ALL_NONE: &str = "すべての音符（手で直した音符 0 個）";
    const CONFIRM_BUTTON: &str = "消して補正する";
    let (mut fixture, _fs) = super::overwrite_manual::scripted_fixture("dr-rest-overwrite", |_| {});
    fixture.open_overwrite();

    assert_eq!(
        fixture.part_shown(Role::RadioButton, SELECTED_NONE),
        blocked(NO_TARGET)
    );
    assert_eq!(fixture.part_shown(Role::RadioButton, ALL_ONE), open());
    assert_eq!(fixture.part_shown(Role::Button, CONFIRM_BUTTON), open());

    // 開いている間に対象がなくなる
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.part_shown(Role::RadioButton, ALL_NONE),
        blocked(NO_TARGET)
    );
    assert_eq!(
        fixture.part_shown(Role::Button, CONFIRM_BUTTON),
        blocked(NO_TARGET)
    );
}

// ---- H5・H11: 書き出しの画面 ----

#[test]
fn h11_the_export_ranges_need_a_range_that_starts_before_the_end_of_the_song() {
    // 曲は 48000 Hz で 1 秒。 最後のフレームは 47999 / 48000 秒から始まる
    let last_frame = 47999.0 / 48000.0;
    let mut fixture = Fixture::new("dr-rest-export");
    fixture.load_and_select("cover.wav", 48000, 48000);
    fixture.open_export();
    assert_eq!(
        fixture.export_range_shown("選択範囲"),
        blocked(NO_SELECTION_RANGE)
    );
    assert_eq!(
        fixture.export_range_shown("ループ範囲"),
        blocked(NO_LOOP_IN_SONG)
    );

    for (start, selection, looped) in [
        (last_frame, open(), open()),
        (1.0, blocked(NO_SELECTION_RANGE), blocked(NO_LOOP_IN_SONG)),
    ] {
        fixture.select_range(start, 1.5);
        fixture.put_loop_range(start, 1.5);
        assert_eq!(fixture.export_range_shown("選択範囲"), selection, "{start}");
        assert_eq!(fixture.export_range_shown("ループ範囲"), looped, "{start}");
    }
}

#[test]
fn h8_the_export_button_gives_no_reason_and_the_float_dither_gives_its_reason() {
    // トラックがないので書き出せない。 理由は画面に出ている
    let mut fixture = Fixture::new("dr-rest-export-silent");
    fixture.open_export();
    assert_eq!(fixture.part_shown(Role::Button, "書き出す…"), silent());

    fixture.choose_export("ビット深度", "32 bit float");
    assert_eq!(
        fixture.part_shown(Role::CheckBox, "小さな音のざらつきを抑える（ディザ）"),
        blocked("32 bit float では必要ありません")
    );
}
