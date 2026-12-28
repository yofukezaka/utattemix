//! 音符と解析と補正の部品の、押せない理由の画面のテスト (feature doc `2026-12-27-f199-hover-hints.md` の検証項目
//! H3・H5・H6・H8〜H10・H12 と、f198 の L12)。 期待値は feature doc の `### 理由の表` と `### 分割と結合の理由` の literal。

use std::sync::Arc;

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use vox_core::test_estimator::GatedEstimator;
use vox_core::{
    Cents, Command, CurveOverride, CurveSpan, FrameOffset, Note, Pyin, SourceFrame, SourceRange,
};
use vox_testkit::wav_f32;

use super::autosave::stopped_write_scene_with;
use super::guide::two_note_wav;
use super::note_selection::at;
use super::project::{make_project, s14};
use super::split_merge_mute::{short_scene, unmergeable_scene};
use super::time_map_view::{moved, quantized, scene, voiced_at};
use super::timing_drag::BODY_Y;
use super::timing_nudge::rows_below_name;
use super::vocal_alignment::{Gates, not_found};
use super::vocal_editor::{SCROLL_NOTCHES, note, note_a, note_b};
use super::*;

const NO_VOCAL: &str = "歌ってみたボーカルを読み込むと使えます";
const NO_KARAOKE: &str = "カラオケ音源を読み込むと使えます";
const MISSING: &str = "音源が見つからないか、読み込めません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください";
const KARAOKE_MISSING: &str = "カラオケ音源が見つからないか、読み込めません。 そのトラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください";
const ANALYZING: &str = "音符に分け終わると使えます";
const NOT_ANALYZED: &str = "「解析」→「音符を解析し直す」で音符に分けると使えます";
const NO_NOTES: &str = "このトラックには音符がありません";
const NO_SELECTION: &str = "音符を選ぶと使えます";
const NOT_LOADED: &str = "このトラックの解析の結果を読み込めていません。 「解析」→「音符を解析し直す」でやり直してください";
const SPLIT_IN_MENU: &str =
    "分けたい所にポインターを合わせて S を押すか、右クリックの「ここで分割」を使ってください";
const MERGE_NO_RUN: &str = "すき間なくつながった音符を 2 つ以上選ぶと結合できます";
const MERGE_REFUSED: &str = "後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます";
/// J を押したときのステータス表示の文 (ホバーと違い、最後の句点がある)。
const MERGE_REFUSED_STATUS: &str = "後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます。";
const MERGE_OTHER: &str = "この音符は結合できません";
const SPLIT_HERE: &str = "この位置では分割できません";
const ALREADY_MUTED: &str = "選んだ音符は、もう無音です";
const NOTHING_MUTED: &str = "選んだ音符に、無音のものがありません";
const NOTHING_TO_RESET: &str = "選んだ音符に、解析した値へ戻せるものがありません";
const NOTHING_CONNECTED: &str = "後ろに、まだ選んでいない、すき間なくつながった音符がありません";
const NOTHING_PITCH: &str = "選んだ音符の音の高さは、手で変えていません";
const NOTHING_TIMING: &str = "選んだ音符の開始位置と長さは、手で変えていません";
const NOTHING_CURVE: &str = "選んだ音符に、描いたカーブがありません";
const JUDGING: &str = "テンポとキーの判定が終わると使えます";
const SEARCHING: &str = "歌い出しの位置を探し終わると使えます";
const BEYOND_LIMIT: &str = "動かせる範囲を超えるため、選べません";
const NOTHING_MANUAL: &str = "消して補正できる、手で直した値がありません";
const NOTHING_TO_CLEAR: &str = "取り消せる補正がありません";
const NOTHING_TO_CLEAR_SELECTED: &str = "選んだ音符に、消せる補正がありません";

const MODULATION_HINT: &str =
    "ビブラートなどの速い音の高さの動きの量です。100% で元のまま、0% で動きがなくなります";
const DRIFT_HINT: &str =
    "音符の中でゆっくり上下する音の高さのずれの量です。100% で元のまま、0% でずれがなくなります";
const EDIT_ONSETS: &str = "音符の始まりの位置がずれているとき、縦の線を動かして直します";

/// (有効か, ホバーで出た行)。
pub(super) type Shown = (bool, Vec<String>);

/// 押せず、理由 `reason` の 1 行を出す。
pub(super) fn blocked(reason: &str) -> Shown {
    (false, vec![reason.to_string()])
}

/// 押せて、何も出さない。
pub(super) fn open() -> Shown {
    (true, Vec::new())
}

/// 押せず、何も出さない。
pub(super) fn silent() -> Shown {
    (false, Vec::new())
}

impl Fixture {
    /// 開いているメニューの項目 `item` の (有効か, ホバーの行)。
    #[track_caller]
    pub(super) fn item_shown(&mut self, item: &str) -> Shown {
        let node = self.menu_item(item).expect(item);
        let enabled = !node.accesskit_node().is_disabled();
        let pos = node.rect().center();
        (enabled, self.tooltip_lines(pos))
    }

    /// メニュー `menu` を開いて、項目 `item` の (有効か, ホバーの行) を読み、閉じる。
    #[track_caller]
    pub(super) fn menu_shown(&mut self, menu: &str, item: &str) -> Shown {
        self.open_menu(&[menu]);
        let shown = self.item_shown(item);
        self.click_menu(menu);
        shown
    }

    /// 右の領域の `x` を右クリックして音符のメニューを開き、項目 `item` の (有効か, ホバーの行) を読み、閉じる。
    #[track_caller]
    fn note_menu_shown(&mut self, x: f32, item: &str) -> Shown {
        self.open_note_menu_at(at(self, x, BODY_Y));
        let shown = self.item_shown(item);
        self.harness.key_press(Key::Escape);
        self.harness.run_steps(3);
        shown
    }

    /// 役割が `role` で名前が `name` の部品 (メニューバーを除く) の (有効か, ホバーの行)。
    #[track_caller]
    pub(super) fn part_shown(&mut self, role: Role, name: &str) -> Shown {
        let node = self.part(role, name);
        let enabled = !node.accesskit_node().is_disabled();
        let pos = node.rect().center();
        (enabled, self.tooltip_lines(pos))
    }

    /// ガイドの中の、役割が `role` で文言が `label` の部品の (有効か, ホバーの行)。
    #[track_caller]
    pub(super) fn guide_shown(&mut self, role: Role, label: &str) -> Shown {
        let (rect, disabled) = self.guide_part(role, label).expect(label);
        (!disabled, self.tooltip_lines(rect.center()))
    }

    /// 「詳細」の「音符」の欄の 2 つと、「自動補正」の欄の 2 つの部品の (有効か, ホバーの行)。 上から、揺れ、ふらつき、
    /// 「カーブを描く」、「発音位置を直す」、「選択中の音符を補正」、「選択中の音符の補正を消す」。
    #[track_caller]
    fn detail_shown(&mut self) -> [Shown; 6] {
        [
            self.part_shown(Role::Slider, "揺れ"),
            self.part_shown(Role::Slider, "ふらつき"),
            self.part_shown(Role::CheckBox, "カーブを描く"),
            self.part_shown(Role::CheckBox, "発音位置を直す"),
            self.part_shown(Role::Button, "選択中の音符を補正"),
            self.part_shown(Role::Button, "選択中の音符の補正を消す"),
        ]
    }

    /// 「編集」の、すべての音符を選択、音符を結合、音符を無音化、音符を解析値に戻すの (有効か, ホバーの行)。
    #[track_caller]
    fn edit_shown(&mut self) -> [Shown; 4] {
        [
            self.menu_shown("編集", "すべての音符を選択"),
            self.menu_shown("編集", "音符を結合"),
            self.menu_shown("編集", "音符を無音化"),
            self.menu_shown("編集", "音符を解析値に戻す"),
        ]
    }

    /// 「補正」の 3 項目の (有効か, ホバーの行)。
    #[track_caller]
    fn correction_shown(&mut self) -> [Shown; 3] {
        [
            self.menu_shown("補正", "ボーカルを自動補正"),
            self.menu_shown("補正", "手で直した音符も補正する…"),
            self.menu_shown("補正", "補正を取り消す"),
        ]
    }

    /// 「解析」の 3 項目の (有効か, ホバーの行)。 テンポとキー、歌い出しの位置、音符の順。
    #[track_caller]
    fn analysis_shown(&mut self) -> [Shown; 3] {
        [
            self.menu_shown("解析", "テンポとキーを解析し直す"),
            self.menu_shown("解析", "歌い出しの位置を解析し直す"),
            self.menu_shown("解析", "音符を解析し直す"),
        ]
    }

    /// ガイドの ①-3 の 2 つのボタンと ①-4 の揺れのスライダーの (有効か, ホバーの行)。
    #[track_caller]
    fn guide_correction_shown(&mut self) -> [Shown; 3] {
        [
            self.guide_shown(Role::Button, "補正する"),
            self.guide_shown(Role::Button, "補正を取り消す"),
            self.guide_shown(Role::Slider, "揺れ"),
        ]
    }

    /// `ids` の音符を、先頭のトラックの音符として選ぶ。
    #[track_caller]
    fn choose_on_first(&mut self, values: &[u64]) {
        self.select_notes_of(0, values);
    }

    /// 2 音の歌声を歌ってみたボーカルとして読み込む (自動の解析はしない)。
    fn load_two_notes(&mut self, name: &str) {
        let path = self.tmp.write(name, &two_note_wav());
        self.load(&path);
    }

    /// 「詳細」を開き、部品が隠れない高さにして、先頭の行を選ぶ。
    pub(super) fn open_detail_of_first(&mut self) {
        self.show_detail_with_room();
        if self.track_count() > 0 {
            self.click_row(0);
        }
    }

    /// ガイドを開き、手順 4 まで隠れない高さにする。
    pub(super) fn open_guide(&mut self) {
        self.show_guide();
        self.make_taller(1400.0);
    }
}

/// 音符 1・2 (48000..96000、96000..144000) が「くっついた」場面。 `first` を音符 1 にする。 解析のフレームがある。
fn connected_scene(label: &str, first: Note) -> Fixture {
    scene(
        label,
        vec![first, note(2, 96_000, 48_000, 6000.0, 1.0)],
        Some(voiced_at(&[(200, 600)])),
    )
}

/// 音符 1 (48000..96000)。 手の値はない。
fn plain_first() -> Note {
    note(1, 48_000, 48_000, 6000.0, 1.0)
}

/// 中心音高の手の値、開始位置と長さの手の値、描いたカーブを持ち、無音の音符 1。
fn edited_first() -> Note {
    let mut first = moved(plain_first(), 48_000, 48_000);
    // 解析値と同じ高さでも手の値になる (音符の表示位置は動かさない)
    first.center.manual = Some(Cents(6000.0));
    first.muted = true;
    let span = CurveSpan::new(vec![
        (SourceFrame(60_000), Cents(0.0)),
        (SourceFrame(70_000), Cents(-40.0)),
    ])
    .expect("2 点の区間");
    first.curve_override = CurveOverride::new(
        vec![span],
        SourceRange {
            start: SourceFrame(48_000),
            end: SourceFrame(96_000),
        },
    );
    assert!(first.curve_override.is_some());
    first
}

// ---- H5・H6: ボーカルがない ----

#[test]
fn h5_without_a_vocal_the_menus_ask_to_load_one() {
    let mut fixture = Fixture::new("dr-no-vocal-menu");

    for (index, shown) in fixture.edit_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(NO_VOCAL), "編集 {index}");
    }
    assert_eq!(
        fixture.menu_shown("編集", "音符を分割"),
        blocked(SPLIT_IN_MENU)
    );
    assert_eq!(
        fixture.analysis_shown(),
        [blocked(NO_KARAOKE), blocked(NO_VOCAL), blocked(NO_VOCAL)]
    );
    assert_eq!(
        fixture.correction_shown(),
        [
            blocked(NO_VOCAL),
            blocked(NO_VOCAL),
            blocked(NOTHING_TO_CLEAR)
        ]
    );
}

#[test]
fn h6_without_a_vocal_the_detail_and_guide_parts_ask_to_load_one() {
    // ボーカルがないときは、音符の選択もない。 先の「ボーカルなし」だけを出す
    let mut fixture = Fixture::new("dr-no-vocal-parts");
    fixture.open_detail_of_first();
    for (index, shown) in fixture.detail_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(NO_VOCAL), "詳細 {index}");
    }

    fixture.open_guide();
    assert_eq!(
        fixture.guide_correction_shown(),
        [
            blocked(NO_VOCAL),
            blocked(NOTHING_TO_CLEAR),
            blocked(NO_VOCAL)
        ]
    );
}

// ---- H5: 未解析 ----

#[test]
fn h5_an_unanalyzed_vocal_is_told_to_analyze_the_notes() {
    let mut fixture = Fixture::new("dr-unanalyzed");
    fixture.load_two_notes("vocal.wav");

    for (index, shown) in fixture.edit_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(NOT_ANALYZED), "編集 {index}");
    }
    assert_eq!(
        fixture.analysis_shown(),
        [blocked(NO_KARAOKE), blocked(NO_KARAOKE), open()]
    );
    assert_eq!(
        fixture.correction_shown(),
        [
            blocked(NOT_ANALYZED),
            blocked(NOT_ANALYZED),
            blocked(NOTHING_TO_CLEAR)
        ]
    );

    fixture.open_detail_of_first();
    for (index, shown) in fixture.detail_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(NOT_ANALYZED), "詳細 {index}");
    }

    fixture.open_guide();
    assert_eq!(
        fixture.guide_correction_shown(),
        [
            blocked(NOT_ANALYZED),
            blocked(NOTHING_TO_CLEAR),
            blocked(NOT_ANALYZED)
        ]
    );
    assert_eq!(fixture.guide_shown(Role::Button, "音符に分ける"), open());
}

// ---- H5・H6: 解析中 ----

#[test]
fn h6_while_the_notes_are_analyzed_and_nothing_is_selected_they_say_to_wait() {
    let (mut fixture, gate) = Fixture::with_gate("dr-analyzing", true);
    let path = fixture.tmp.write("vocal.wav", &two_note_wav());
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_started(&gate);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.track_count(), 1);

    for (index, shown) in fixture.edit_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(ANALYZING), "編集 {index}");
    }
    assert_eq!(
        fixture.menu_shown("解析", "音符を解析し直す"),
        blocked(ANALYZING)
    );
    assert_eq!(
        fixture.correction_shown(),
        [
            blocked(ANALYZING),
            blocked(ANALYZING),
            blocked(NOTHING_TO_CLEAR)
        ]
    );
    fixture.open_detail_of_first();
    for (index, shown) in fixture.detail_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(ANALYZING), "詳細 {index}");
    }
    fixture.open_guide();
    assert_eq!(
        fixture.guide_correction_shown(),
        [
            blocked(ANALYZING),
            blocked(NOTHING_TO_CLEAR),
            blocked(ANALYZING)
        ]
    );

    gate.release();
    fixture.wait_jobs();
}

#[test]
fn h5_reanalyzing_a_track_with_notes_blocks_only_the_reanalysis() {
    // 解析し直しの解析中は、音符の有無を問わない。 ほかの操作は、音符があるので解析中にならない
    let (mut fixture, gate) = Fixture::with_gate("dr-reanalyzing", false);
    fixture.load_two_notes("vocal.wav");
    fixture.install_analysis(vec![note_a(), note_b()], None);
    fixture.choose_notes();
    fixture.wait_started(&gate);
    fixture.harness.run_steps(3);

    assert_eq!(
        fixture.menu_shown("解析", "音符を解析し直す"),
        blocked(ANALYZING)
    );
    assert_eq!(fixture.menu_shown("編集", "すべての音符を選択"), open());
    assert_eq!(
        fixture.menu_shown("編集", "音符を無音化"),
        blocked(NO_SELECTION)
    );

    gate.release();
    fixture.wait_jobs();
}

// ---- H5: 音符がない ----

#[test]
fn h5_a_track_without_notes_says_so() {
    let mut fixture = Fixture::vocal_fixture_without_analysis("dr-no-notes");
    fixture.install_analysis(Vec::new(), Some(voiced_at(&[])));

    for (index, shown) in fixture.edit_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(NO_NOTES), "編集 {index}");
    }
    assert_eq!(fixture.menu_shown("解析", "音符を解析し直す"), open());
    assert_eq!(
        fixture.correction_shown(),
        [
            blocked(NO_NOTES),
            blocked(NO_NOTES),
            blocked(NOTHING_TO_CLEAR)
        ]
    );
    fixture.open_detail_of_first();
    for (index, shown) in fixture.detail_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(NO_NOTES), "詳細 {index}");
    }
    fixture.open_guide();
    assert_eq!(
        fixture.guide_correction_shown(),
        [
            blocked(NO_NOTES),
            blocked(NOTHING_TO_CLEAR),
            blocked(NO_NOTES)
        ]
    );
}

// ---- H5: 選択がない ----

#[test]
fn h5_without_a_selection_the_note_operations_ask_to_choose_notes() {
    let mut fixture = Fixture::vocal_fixture("dr-no-selection");

    assert_eq!(
        fixture.edit_shown(),
        [
            open(),
            blocked(NO_SELECTION),
            blocked(NO_SELECTION),
            blocked(NO_SELECTION)
        ]
    );
    assert_eq!(
        fixture.correction_shown(),
        [open(), blocked(NOTHING_MANUAL), blocked(NOTHING_TO_CLEAR)]
    );
    fixture.open_detail_of_first();
    assert_eq!(
        fixture.detail_shown(),
        [
            blocked(NO_SELECTION),
            blocked(NO_SELECTION),
            open(),
            (true, vec![EDIT_ONSETS.to_string()]),
            blocked(NO_SELECTION),
            blocked(NO_SELECTION),
        ]
    );
    fixture.open_guide();
    assert_eq!(
        fixture.guide_correction_shown(),
        [open(), blocked(NOTHING_TO_CLEAR), blocked(NO_SELECTION)]
    );
}

#[test]
fn h5_with_one_plain_note_selected_only_the_impossible_operations_give_a_reason() {
    let mut fixture = Fixture::vocal_fixture("dr-one-selected");
    fixture.choose_on_first(&[1]);

    assert_eq!(
        fixture.edit_shown(),
        [
            open(),
            blocked(MERGE_NO_RUN),
            open(),
            blocked(NOTHING_TO_RESET)
        ]
    );
    fixture.open_detail_of_first();
    assert_eq!(
        fixture.detail_shown(),
        [
            open(),
            open(),
            open(),
            (true, vec![EDIT_ONSETS.to_string()]),
            open(),
            blocked(NOTHING_TO_CLEAR_SELECTED),
        ]
    );
}

#[test]
fn h5_the_note_menu_gives_a_reason_for_each_disabled_item() {
    let mut fixture = Fixture::vocal_fixture("dr-note-menu");
    // 音符 1 の開始の端の近くを右クリックすると、分割できる位置がない
    let expected = [
        ("ここで分割", blocked(SPLIT_HERE)),
        ("結合", blocked(MERGE_NO_RUN)),
        ("後ろのつながった音符も選ぶ", blocked(NOTHING_CONNECTED)),
        ("音高を元に戻す", blocked(NOTHING_PITCH)),
        ("タイミングを元に戻す", blocked(NOTHING_TIMING)),
        ("描いたカーブを消す", blocked(NOTHING_CURVE)),
        ("無音にする", open()),
        ("無音を解除", blocked(NOTHING_MUTED)),
    ];
    for (item, shown) in expected {
        assert_eq!(fixture.note_menu_shown(100.2, item), shown, "{item}");
    }
}

#[test]
fn h5_the_reasons_disappear_when_the_items_become_available() {
    let mut fixture = connected_scene("dr-available", edited_first());
    fixture.choose_on_first(&[1]);
    let expected = [
        ("後ろのつながった音符も選ぶ", open()),
        ("音高を元に戻す", open()),
        ("タイミングを元に戻す", open()),
        ("描いたカーブを消す", open()),
        ("無音にする", blocked(ALREADY_MUTED)),
        ("無音を解除", open()),
    ];
    for (item, shown) in expected {
        assert_eq!(fixture.note_menu_shown(150.0, item), shown, "{item}");
    }
    assert_eq!(
        fixture.menu_shown("編集", "音符を無音化"),
        blocked(ALREADY_MUTED)
    );
    assert_eq!(fixture.menu_shown("編集", "音符を解析値に戻す"), open());
    assert_eq!(
        fixture.menu_shown("補正", "手で直した音符も補正する…"),
        open()
    );

    fixture.choose_on_first(&[1, 2]);
    assert_eq!(fixture.menu_shown("編集", "音符を結合"), open());
    assert_eq!(fixture.note_menu_shown(150.0, "結合"), open());
    assert_eq!(fixture.note_menu_shown(150.0, "無音にする"), open());
}

#[test]
fn h5_the_clear_parts_become_available_after_a_correction() {
    let mut fixture = Fixture::vocal_fixture("dr-corrected");
    fixture.choose_on_first(&[1]);
    fixture.choose_menu_item("補正", "ボーカルを自動補正");

    assert_eq!(fixture.menu_shown("補正", "補正を取り消す"), open());
    fixture.open_detail_of_first();
    fixture.choose_on_first(&[1]);
    assert_eq!(
        fixture.part_shown(Role::Button, "選択中の音符の補正を消す"),
        open()
    );
    fixture.open_guide();
    assert_eq!(fixture.guide_shown(Role::Button, "補正を取り消す"), open());
}

// ---- H9: 結合の理由の順 ----

/// 「編集」の「音符を結合」と音符のメニューの「結合」の (有効か, ホバーの行)。 どちらも同じであることを確かめて返す。
#[track_caller]
fn merge_shown(fixture: &mut Fixture, x: f32) -> Shown {
    let edit = fixture.menu_shown("編集", "音符を結合");
    let menu = fixture.note_menu_shown(x, "結合");
    assert_eq!(edit, menu, "「編集」と音符のメニュー");
    edit
}

/// J を押し、ステータス表示の、名前の下の行が増えていないことと、履歴が変わらないことを確かめる。
#[track_caller]
fn assert_j_shows_nothing(fixture: &mut Fixture) {
    let rows = rows_below_name(fixture);
    let history = fixture.history();
    fixture.press_key_in_one_frame(Modifiers::NONE, Key::J);
    fixture.harness.run();
    assert_eq!(rows_below_name(fixture), rows);
    assert_eq!(fixture.history(), history);
}

/// 音符 1 (48000..72000) と、`start` から始まる音符 2。
fn gap_scene(label: &str, start: i64) -> Fixture {
    scene(
        label,
        vec![
            note(1, 48_000, 24_000, 6000.0, 1.0),
            note(2, start, 24_000, 6000.0, 1.0),
        ],
        Some(voiced_at(&[(200, 420)])),
    )
}

#[test]
fn h9_one_selected_note_and_a_gap_of_one_frame_have_no_run_to_merge() {
    for (start, selected, shown) in [
        (72_000, &[1, 2][..], open()),
        (72_000, &[1][..], blocked(MERGE_NO_RUN)),
        (72_001, &[1, 2][..], blocked(MERGE_NO_RUN)),
    ] {
        let mut fixture = gap_scene("dr-gap", start);
        fixture.choose_on_first(selected);
        assert_eq!(
            merge_shown(&mut fixture, 110.0),
            shown,
            "{start} {selected:?}"
        );
        if !shown.0 {
            assert_j_shows_nothing(&mut fixture);
        }
    }
}

#[test]
fn h9_a_note_moved_by_hand_behind_gives_the_same_sentence_as_j() {
    let mut fixture = unmergeable_scene("dr-refused", 36_480);
    fixture.choose_on_first(&[1, 2]);

    assert_eq!(merge_shown(&mut fixture, 30.0), blocked(MERGE_REFUSED));
    let history = fixture.history();
    fixture.press_key_in_one_frame(Modifiers::NONE, Key::J);
    fixture.harness.run();
    assert!(rows_below_name(&fixture).contains(&MERGE_REFUSED_STATUS.to_string()));
    assert_eq!(fixture.history(), history);
}

#[test]
fn h9_another_cause_gives_the_last_sentence_and_j_shows_nothing() {
    // まとめた音符が最後の音符になり、曲の終わりとの間 (1 ms) では開始を保てない配置 (vox-core の U6 の 48 倍)
    let mut fixture = short_scene(
        "dr-other",
        33_648,
        vec![
            quantized(note(1, 4800, 14_400, 6000.0, 1.0), 4848, 14_400),
            note(2, 19_200, 14_400, 6000.0, 1.0),
        ],
    );
    fixture.choose_on_first(&[1, 2]);

    assert_eq!(merge_shown(&mut fixture, 20.0), blocked(MERGE_OTHER));
    assert_j_shows_nothing(&mut fixture);
}

#[test]
fn h9_a_track_not_loaded_blocks_the_merge_only_when_it_has_timing_values() {
    let plain = note(2, 96_000, 48_000, 6000.0, 1.0);
    // 値を持たないトラックは、読み込めていなくても結合できる
    let mut fixture = scene(
        "dr-not-loaded-plain",
        vec![plain_first(), plain.clone()],
        None,
    );
    fixture.choose_on_first(&[1, 2]);
    assert_eq!(merge_shown(&mut fixture, 150.0), open());
    fixture.choose_on_first(&[1]);
    assert_eq!(merge_shown(&mut fixture, 150.0), blocked(MERGE_NO_RUN));

    // 手の値か自動の値を持つと、結合できず、選択より先に理由を出す
    for (label, first) in [
        ("manual", moved(plain_first(), 48_000, 48_000)),
        ("quantize", quantized(plain_first(), 48_000, 48_000)),
    ] {
        let mut fixture = scene(label, vec![first, plain.clone()], None);
        fixture.choose_on_first(&[1, 2]);
        assert_eq!(
            merge_shown(&mut fixture, 150.0),
            blocked(NOT_LOADED),
            "{label}"
        );
        assert_j_shows_nothing(&mut fixture);
        fixture.set_note_selection(|notes| notes.clear());
        assert_eq!(
            fixture.menu_shown("編集", "音符を結合"),
            blocked(NOT_LOADED),
            "{label}: 選択なし"
        );
    }
}

// ---- H10: ここで分割 ----

#[test]
fn h10_the_split_reason_changes_at_the_boundary_and_s_shows_nothing() {
    // 音符 1 は x 100 (48000) から。 100.2 は 48096 で 48000 (音符の始まり) に、100.3 は 48144 で 48240 に丸まる
    let mut fixture = Fixture::vocal_fixture("dr-split-edge");
    assert_eq!(
        fixture.note_menu_shown(100.2, "ここで分割"),
        blocked(SPLIT_HERE)
    );
    assert_eq!(fixture.note_menu_shown(100.3, "ここで分割"), open());

    fixture.hover(at(&fixture, 100.2, BODY_Y));
    let rows = rows_below_name(&fixture);
    let history = fixture.history();
    fixture.press_key_in_one_frame(Modifiers::NONE, Key::S);
    fixture.harness.run();
    assert_eq!(rows_below_name(&fixture), rows);
    assert_eq!(fixture.history(), history);
}

#[test]
fn h10_a_track_not_loaded_says_so_on_split_here() {
    let mut fixture = scene("dr-split-not-loaded", vec![note_a(), note_b()], None);

    assert_eq!(
        fixture.note_menu_shown(150.0, "ここで分割"),
        blocked(NOT_LOADED)
    );
}

#[test]
fn h5_a_track_not_loaded_blocks_the_onset_edit() {
    let mut fixture = scene("dr-onset-not-loaded", vec![note_a(), note_b()], None);
    fixture.open_detail_of_first();

    assert_eq!(
        fixture.part_shown(Role::CheckBox, "発音位置を直す"),
        blocked(NOT_LOADED)
    );
    assert_eq!(fixture.part_shown(Role::CheckBox, "カーブを描く"), open());
    assert_eq!(fixture.menu_shown("編集", "すべての音符を選択"), open());
}

// ---- H6: 参照切れへの置き換え ----

#[test]
fn h6_a_missing_source_replaces_the_not_analyzed_sentence_until_relinked() {
    // s14: 2 本とも未解析のボーカルで、1 本目だけが参照切れ
    let (mut fixture, _a, _project) = s14("dr-s14", None);
    fixture.open_detail_of_first();

    for (index, shown) in fixture.edit_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(MISSING), "編集 {index}");
    }
    for (index, shown) in fixture.detail_shown().into_iter().enumerate() {
        assert_eq!(shown, blocked(MISSING), "詳細 {index}");
    }
    assert_eq!(
        fixture.menu_shown("解析", "音符を解析し直す"),
        blocked(MISSING)
    );
    // 全体にかける操作は、未解析のボーカルの一部だけが参照切れなら、未解析の文
    assert_eq!(
        fixture.correction_shown(),
        [
            blocked(NOT_ANALYZED),
            blocked(NOT_ANALYZED),
            blocked(NOTHING_TO_CLEAR)
        ]
    );
    // 参照切れでない 2 本目を選ぶと、未解析の文
    fixture.click_row(1);
    assert_eq!(
        fixture.menu_shown("編集", "すべての音符を選択"),
        blocked(NOT_ANALYZED)
    );

    fixture.click_row(0);
    let relinked = fixture.write_a();
    fixture.dialog.push(Some(relinked));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    assert_eq!(
        fixture.menu_shown("編集", "すべての音符を選択"),
        blocked(NOT_ANALYZED)
    );
}

#[test]
fn h6_when_every_unanalyzed_vocal_is_missing_the_whole_operations_say_so() {
    let mut fixture = Fixture::new("dr-both-missing");
    let a = fixture.write_a();
    let other = fixture.tmp.write("q.wav", &two_note_wav());
    let project = make_project(fixture.tmp.path(), "both", &[&a, &other], &[]);
    std::fs::remove_file(&a).unwrap();
    std::fs::remove_file(&other).unwrap();
    fixture.open_dir(&project);

    assert_eq!(
        fixture.correction_shown(),
        [
            blocked(MISSING),
            blocked(MISSING),
            blocked(NOTHING_TO_CLEAR)
        ]
    );
    fixture.open_guide();
    assert_eq!(
        fixture.guide_shown(Role::Button, "補正する"),
        blocked(MISSING)
    );
}

#[test]
fn h6_a_missing_source_replaces_the_not_loaded_sentence() {
    // 音符を右クリックできるように、音源は 10 秒にする (`s14` の音源は 4 フレームで、音符の幅がなくなる)
    let mut fixture = Fixture::new("dr-missing-not-loaded");
    let wav = wav_f32(1, 48_000, &vec![0.0; 480_000]);
    let source = fixture.tmp.write("long.wav", &wav);
    let project = make_project(fixture.tmp.path(), "long", &[&source], &[]);
    std::fs::remove_file(&source).unwrap();
    fixture.open_dir(&project);
    // 手の値を持つ音符があるトラックは、読み込めていないと結合できない
    fixture.install_analysis(vec![moved(note_a(), 48_000, 48_000), note_b()], None);
    // 共通の場面 (`scene`) と同じ下段の高さ、横の尺度、縦の表示位置にする
    fixture.open_detail_of_first();
    fixture.set_lower_height_for_scene();
    fixture.calibrate_default(Some(1000.0));
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture.choose_on_first(&[1, 2]);

    assert_eq!(
        fixture.part_shown(Role::CheckBox, "発音位置を直す"),
        blocked(MISSING)
    );
    assert_eq!(merge_shown(&mut fixture, 150.0), blocked(MISSING));
    assert_eq!(
        fixture.note_menu_shown(150.0, "ここで分割"),
        blocked(MISSING)
    );
    // 読み込めていなくても使える操作は、そのまま使える
    assert_eq!(fixture.menu_shown("編集", "すべての音符を選択"), open());

    // 再リンクすると、読み込めていないの文に戻る
    let relinked = fixture.tmp.write("long.wav", &wav);
    fixture.dialog.push(Some(relinked));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    assert_eq!(merge_shown(&mut fixture, 150.0), blocked(NOT_LOADED));
    assert_eq!(
        fixture.note_menu_shown(150.0, "ここで分割"),
        blocked(NOT_LOADED)
    );
}

#[test]
fn f198_l12_the_split_notes_button_says_why_until_the_source_is_relinked() {
    let (mut fixture, _a, _project) = s14("dr-l12", None);
    fixture.open_guide();
    fixture.click_row(0);
    assert_eq!(
        fixture.guide_shown(Role::Button, "音符に分ける"),
        blocked(MISSING)
    );

    fixture.show_detail_with_room();
    fixture.click_row(0);
    let relinked = fixture.write_a();
    fixture.dialog.push(Some(relinked));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    fixture.open_guide();
    assert_eq!(fixture.guide_shown(Role::Button, "音符に分ける"), open());
}

// ---- 選んでいない方のボーカル ----

#[test]
fn h6_the_other_vocal_does_not_decide_the_reason_of_the_chosen_one() {
    // 1 本目は音符があり、2 本目は未解析
    let mut fixture = Fixture::new("dr-other-vocal");
    fixture.load_two_notes("first.wav");
    fixture.load_two_notes("second.wav");
    fixture.install_analysis(vec![note_a(), note_b()], None);
    fixture.click_row(1);

    assert_eq!(
        fixture.menu_shown("編集", "すべての音符を選択"),
        blocked(NOT_ANALYZED)
    );
    assert_eq!(fixture.menu_shown("補正", "ボーカルを自動補正"), open());
}

#[test]
fn h6_the_whole_operations_say_analyzing_while_any_vocal_is_analyzed() {
    let (mut fixture, gate) = Fixture::with_gate("dr-one-analyzing", false);
    fixture.load_two_notes("first.wav");
    fixture.load_two_notes("second.wav");
    let second = fixture.track_id(1);
    assert!(fixture.session_mut().start_analysis(second).is_some());
    fixture.wait_started(&gate);
    fixture.harness.run_steps(3);
    fixture.click_row(0);

    // 選んでいる 1 本目は未解析。 全体にかける操作は、2 本目の解析中
    assert_eq!(
        fixture.menu_shown("編集", "すべての音符を選択"),
        blocked(NOT_ANALYZED)
    );
    assert_eq!(
        fixture.menu_shown("補正", "ボーカルを自動補正"),
        blocked(ANALYZING)
    );

    gate.release();
    fixture.wait_jobs();
}

#[test]
fn h6_an_unanalyzed_vocal_comes_before_a_vocal_without_notes() {
    let mut fixture = Fixture::new("dr-unanalyzed-and-empty");
    fixture.load_two_notes("first.wav");
    fixture.load_two_notes("second.wav");
    fixture.install_analysis(Vec::new(), None);

    assert_eq!(
        fixture.menu_shown("補正", "ボーカルを自動補正"),
        blocked(NOT_ANALYZED)
    );
}

// ---- H5: テンポとキー ----

#[test]
fn h5_a_missing_karaoke_blocks_the_judgement_and_the_search() {
    let (mut fixture, _gates) = Fixture::with_alignment("dr-karaoke-missing", false);
    fixture.add_backing(100);
    fixture.add_voice_unwaited("vocal.wav");
    fixture.open_guide();
    assert_eq!(
        fixture.guide_shown(Role::Button, "テンポとキーを判定する"),
        open()
    );
    let dir = fixture.save_as("karaoke");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);

    assert_eq!(
        fixture.guide_shown(Role::Button, "テンポとキーを判定する"),
        blocked(KARAOKE_MISSING)
    );
    assert_eq!(
        fixture.analysis_shown(),
        [blocked(KARAOKE_MISSING), blocked(KARAOKE_MISSING), open()]
    );
}

#[test]
fn h5_while_the_tempo_and_key_are_judged_the_judgement_says_to_wait() {
    let (mut fixture, gates) = Fixture::with_alignment("dr-judging", true);
    gates.judge.hold();
    fixture.add_backing(100);
    gates.judge.wait_entered(1);
    fixture.harness.run();

    assert_eq!(
        fixture.menu_shown("解析", "テンポとキーを解析し直す"),
        blocked(JUDGING)
    );
    gates.judge.release();
}

// ---- H5: 歌い出しの位置 ----

#[test]
fn h5_the_vocal_position_search_needs_an_analyzed_vocal() {
    let (mut fixture, _gates) = Fixture::with_alignment("dr-position-unanalyzed", false);
    fixture.add_backing(100);
    fixture.add_voice_unwaited("vocal.wav");
    assert_eq!(
        fixture.menu_shown("解析", "歌い出しの位置を解析し直す"),
        blocked(NOT_ANALYZED)
    );
}

#[test]
fn h6_a_missing_vocal_replaces_the_not_analyzed_sentence_on_the_search() {
    let (mut fixture, _gates) = Fixture::with_alignment("dr-position-missing", false);
    fixture.add_backing(100);
    fixture.add_voice_unwaited("vocal.wav");
    let dir = fixture.save_as("position");
    std::fs::remove_file(fixture.tmp.path().join("vocal.wav")).unwrap();
    fixture.open_dir(&dir);

    assert_eq!(
        fixture.menu_shown("解析", "歌い出しの位置を解析し直す"),
        blocked(MISSING)
    );
}

#[test]
fn h5_the_vocal_position_search_says_to_wait_for_the_analysis_and_the_search() {
    let estimator = GatedEstimator::new(Pyin::new());
    let (mut fixture, gates) =
        Fixture::with_alignment_estimator("dr-position-busy", true, Some(Arc::clone(&estimator)));
    fixture.add_backing(100);
    let vocal = fixture.add_voice_unwaited("vocal.wav");
    fixture.wait_started(&estimator);
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.menu_shown("解析", "歌い出しの位置を解析し直す"),
        blocked(ANALYZING)
    );

    estimator.release();
    fixture.wait_analysis(vocal);
    gates.aligner.wait_entered(1);
    fixture.harness.run();
    assert_eq!(
        fixture.menu_shown("解析", "歌い出しの位置を解析し直す"),
        blocked(SEARCHING)
    );

    fixture.finish_search(&gates, 0);
    assert_eq!(
        fixture.menu_shown("解析", "歌い出しの位置を解析し直す"),
        open()
    );
}

#[test]
fn h5_the_retry_button_explains_a_missing_karaoke() {
    let (mut fixture, gates): (Fixture, Gates) = Fixture::with_alignment("dr-retry", true);
    gates.aligner.set_result(not_found());
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    fixture.open_guide();
    assert_eq!(fixture.guide_shown(Role::Button, "もう一度試す"), open());

    let dir = fixture.save_as("retry");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);

    assert_eq!(
        fixture.guide_shown(Role::Button, "もう一度試す"),
        blocked(KARAOKE_MISSING)
    );
}

#[test]
fn h5_the_align_button_explains_a_missing_karaoke() {
    let (mut fixture, gates) = Fixture::with_alignment("dr-align", true);
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    // 今の位置が候補のどれでもなければ、試した結果があってもボタンが出る
    let vocal = fixture.track_id(1);
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track: vocal,
        samples: FrameOffset(2400),
    }));
    fixture.open_guide();
    // 位置を手で決めているので、押せるときはその説明が出る (f203)
    let kept_by_hand = "ボーカルの位置を手で決めているため、自動では動かしていません";
    assert_eq!(
        fixture.guide_shown(Role::Button, "歌い出しを合わせる"),
        (true, vec![kept_by_hand.to_string()])
    );

    let dir = fixture.save_as("align");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);

    assert_eq!(
        fixture.guide_shown(Role::Button, "歌い出しを合わせる"),
        blocked(KARAOKE_MISSING)
    );
}

#[test]
fn h5_a_candidate_beyond_the_limit_says_why() {
    let (mut fixture, gates) = Fixture::with_alignment("dr-limit", true);
    let karaoke = fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    fixture.open_guide();
    // カラオケを限度 (-3600 秒) まで動かすと、120 ms 前の候補だけが限度を超える
    assert!(fixture.session_mut().apply(Command::SetOffset {
        track: karaoke,
        samples: FrameOffset(-172_800_000),
    }));
    fixture.harness.run();

    assert_eq!(
        fixture.guide_shown(Role::Button, "120 ms 前"),
        blocked(BEYOND_LIMIT)
    );
    assert_eq!(fixture.guide_shown(Role::Button, "90 ms 後ろ"), open());
}

// ---- H8: 理由を出さないとき ----

/// 閉じる要求を出して、終了の待ちにする (止めた書き込みがある間は、画面全体が無効)。
fn request_close_and_wait(fixture: &mut Fixture) {
    fixture.push_close();
    fixture.harness.run_steps(3);
}

#[test]
fn h8_only_closing_gives_no_reason_but_another_cause_still_does() {
    let (mut fixture, stop) = stopped_write_scene_with("dr-closing", |fixture| {
        fixture.show_guide();
    });
    request_close_and_wait(&mut fixture);

    // 閉じる処理だけで押せないもの
    assert_eq!(fixture.guide_shown(Role::Button, "音符に分ける"), silent());
    // 閉じる処理のほかの条件でも押せないもの
    assert_eq!(
        fixture.guide_shown(Role::Button, "補正する"),
        blocked(NOT_ANALYZED)
    );
    stop.release();
}

#[test]
fn h8_only_closing_gives_no_reason_on_the_selection_buttons() {
    let (mut fixture, stop) = stopped_write_scene_with("dr-closing-selected", |fixture| {
        fixture.install_analysis(vec![note(1, 0, 4, 6000.0, 1.0)], None);
        fixture.show_detail_with_room();
        fixture.choose_on_first(&[1]);
    });
    request_close_and_wait(&mut fixture);

    assert_eq!(
        fixture.part_shown(Role::Button, "選択中の音符を補正"),
        silent()
    );
    assert_eq!(
        fixture.part_shown(Role::Button, "選択中の音符の補正を消す"),
        blocked(NOTHING_TO_CLEAR_SELECTED)
    );
    stop.release();
}

#[test]
fn h8_a_drag_gives_no_reason_on_the_overwrite_item() {
    let mut fixture = connected_scene("dr-drag", edited_first());
    assert_eq!(
        fixture.menu_shown("補正", "手で直した音符も補正する…"),
        open()
    );
    assert!(fixture.session_mut().begin_transaction());
    fixture.harness.run_steps(3);

    assert_eq!(
        fixture.menu_shown("補正", "手で直した音符も補正する…"),
        silent()
    );
    assert!(fixture.session().in_transaction());
}

// ---- H12: 名前のラベルとスライダー ----

#[test]
fn h12_a_disabled_slider_gives_the_reason_and_the_name_labels_keep_the_descriptions() {
    let mut fixture = Fixture::vocal_fixture("dr-names");
    fixture.open_detail_of_first();

    assert_eq!(fixture.part_shown(Role::Label, "揺れ").1, [MODULATION_HINT]);
    assert_eq!(fixture.part_shown(Role::Label, "ふらつき").1, [DRIFT_HINT]);
    assert_eq!(
        fixture.part_shown(Role::Slider, "揺れ"),
        blocked(NO_SELECTION)
    );

    fixture.open_guide();
    assert_eq!(
        fixture.guide_shown(Role::Label, "揺れ").1,
        Vec::<String>::new()
    );
    assert_eq!(
        fixture.guide_shown(Role::Slider, "揺れ"),
        blocked(NO_SELECTION)
    );
    fixture.choose_on_first(&[1]);
    assert_eq!(fixture.guide_shown(Role::Slider, "揺れ"), open());
}
