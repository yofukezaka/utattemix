//! ホバーの説明、押せない理由、キーの表記の画面のテスト (feature doc `2026-12-27-f199-hover-hints.md` の検証項目
//! H1・H2・H4・H12〜H15)。 期待値は feature doc の表の literal。

use egui::accesskit::Role;
use egui::{Key, Shape, vec2};
use vox_core::test_doubles::project_fs::{Op, ScriptFs};
use vox_core::{Command, NoteId};

use super::note_selection::at;
use super::project::{make_project, s14};
use super::time_map_view::voiced_at;
use super::vocal_editor::note;
use super::*;

const SNAP_TO_BEAT: &str = "音符を左右に動かすとき、拍の線に吸い付くようにします。";
const SNAP_UNIT: &str = "音符を手で動かすときに吸い付く線の細かさです。 自動補正には使いません。";
const EDIT_ONSETS: &str = "音符の始まりの位置がずれているとき、縦の線を動かして直します。";
const TIMING_STRENGTH: &str = "歌うタイミングを、どれだけ拍に近づけるかです。";
const BPM: &str = "曲の速さです。 押すと「テンポと拍子」の画面が開きます。";
const SPLIT_COMPARE: &str =
    "左から比較する音、右から補正後の音を流します。 「比較なし」のときは変わりません。";
const SAME_AS_SONG: &str = "画面の上で選んだ曲のキーを、このトラックにも使います。";
const RELINK: &str = "元の音源ファイルを選び直すと、また使えるようになります。";
const MISSING: &str = "音源が見つからないか、読み込めません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください。";
/// 説明の表の 9 行。
const DESCRIPTIONS: [&str; 9] = [
    SNAP_TO_BEAT,
    SNAP_UNIT,
    EDIT_ONSETS,
    TIMING_STRENGTH,
    BPM,
    SPLIT_COMPARE,
    SAME_AS_SONG,
    RELINK,
    MISSING,
];
/// 細かさの説明 (前からある文)。
const RESOLUTION: &str = "歌を合わせる拍の細かさです。自動では、曲全体の歌い方から決めます。3 連の曲では、8分3連か16分3連を選んでください。";

impl Fixture {
    /// ウィンドウの高さを `height` にして描き直す (右ペインの下の方の部品を、隠れないようにする)。
    pub(super) fn make_taller(&mut self, height: f32) {
        let size = vec2(self.size.x, height);
        self.harness.set_size(size);
        self.harness.run();
    }

    /// いま描いている 12 px の文 (吹き出しとメニューのショートカットの文字の大きさ)。
    fn small_texts(&self) -> Vec<String> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) if text.galley.job.sections[0].format.font_id.size == 12.0 => {
                    Some(text.galley.text().to_string())
                }
                _ => None,
            })
            .collect()
    }

    /// ポインターを外して前の吹き出しを消してから `pos` に置いて待ち、新しく出た 12 px の文を行に分けて返す。
    pub(super) fn tooltip_lines(&mut self, pos: Pos2) -> Vec<String> {
        self.harness.remove_cursor();
        self.harness.run_steps(30);
        let mut before = self.small_texts();
        self.hover_and_wait(pos);
        let mut added = Vec::new();
        for text in self.small_texts() {
            match before.iter().position(|old| *old == text) {
                Some(index) => {
                    before.remove(index);
                }
                None => added.extend(text.split('\n').map(String::from)),
            }
        }
        added
    }

    /// レーンに描いた、`prefix` で始まる文の数 (参照切れの種類の確認)。
    fn lane_text_count(&self, prefix: &str) -> usize {
        self.painted_texts()
            .iter()
            .filter(|text| text.starts_with(prefix))
            .count()
    }

    /// 役割が `role` で名前が `name` の部品の中心に置いたときの吹き出しの行。
    #[track_caller]
    pub(super) fn tooltip_of(&mut self, role: Role, name: &str) -> Vec<String> {
        let pos = self.part(role, name).rect().center();
        self.tooltip_lines(pos)
    }

    /// 選択の部品 (読み上げの名前が `name`) の吹き出しの行。
    #[track_caller]
    pub(super) fn tooltip_of_combo(&mut self, name: &str) -> Vec<String> {
        let pos = must(self.combo_node(name).map(|node| node.rect()), name).center();
        self.tooltip_lines(pos)
    }

    /// 描いている文に、説明の表の文が 1 つもないこと。
    #[track_caller]
    fn assert_no_description_is_painted(&self, what: &str) {
        let texts = self.painted_texts();
        for description in DESCRIPTIONS {
            assert!(
                !texts.iter().any(|text| text.contains(description)),
                "{what}: {description}"
            );
        }
    }

    /// 「詳細」のトラックのキーの選択の領域の中心。 ツールバーの同じ名前の選択は、右ペインの外にある。
    #[track_caller]
    fn detail_key_center(&self) -> Pos2 {
        let panel = must(self.app().layout().inspector, "inspector");
        let node = self
            .harness
            .query_all_by_role_and_label(Role::ComboBox, "キー")
            .find(|node| panel.contains(node.rect().center()))
            .map(|node| node.rect());
        must(node, "「詳細」のキーの選択").center()
    }

    /// 開いている選択の一覧の、項目 `name` の中心。
    #[track_caller]
    pub(super) fn choice_center(&self, name: &str) -> Pos2 {
        let node = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name))
            .map(|node| node.rect());
        must(node, name).center()
    }
}

/// 歌ってみたボーカルと解析のフレームがある場面で、「詳細」を開いてそのトラックを選ぶ。
fn detail_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.click_row(0);
    fixture.show_detail();
    fixture
}

// ---- H1: ポインターを重ねていないとき ----

#[test]
fn h1_no_description_is_painted_without_the_pointer() {
    let mut fixture = Fixture::new("hh-h1");
    fixture.harness.run_steps(30);
    fixture.assert_no_description_is_painted("起動直後");

    fixture.load_wav("cover.wav", 44100, 100);
    fixture.harness.remove_cursor();
    fixture.harness.run_steps(30);
    fixture.assert_no_description_is_painted("ボーカルを読み込んだ後");

    let mut fixture = detail_scene("hh-h1-detail");
    fixture.harness.remove_cursor();
    fixture.harness.run_steps(30);
    fixture.assert_no_description_is_painted("「詳細」");

    // 参照切れのトラックは、`再リンク` と `参照切れ` が見えるが、説明は重ねるまで出さない
    let (mut fixture, _a, _project) = s14("hh-h1-missing", None);
    fixture.show_detail();
    fixture.click_row(0);
    assert!(fixture.query_part(Role::Button, "再リンク").is_some());
    fixture.harness.remove_cursor();
    fixture.harness.run_steps(30);
    fixture.assert_no_description_is_painted("参照切れのトラックの「詳細」");
}

// ---- H2: 説明の表のすべての部品と場所 ----

#[test]
fn h2_the_detail_pane_parts_show_their_descriptions() {
    let mut fixture = detail_scene("hh-h2-detail");
    for (role, name, expected) in [
        (Role::CheckBox, "拍に合わせる", SNAP_TO_BEAT),
        (Role::Label, "合わせる単位", SNAP_UNIT),
        (Role::CheckBox, "発音位置を直す", EDIT_ONSETS),
        (Role::Label, "タイミングの強さ", TIMING_STRENGTH),
        (Role::Slider, "タイミングの強さ", TIMING_STRENGTH),
    ] {
        assert_eq!(
            fixture.tooltip_of(role, name),
            [expected],
            "{role:?} {name}"
        );
    }
    assert_eq!(fixture.tooltip_of_combo("合わせる単位"), [SNAP_UNIT]);
}

#[test]
fn h2_the_guide_parts_show_their_descriptions() {
    let mut fixture = Fixture::new("hh-h2-guide");
    // ①-3 と ①-4 が隠れないように、ウィンドウを高くする
    fixture.make_taller(1800.0);
    for (role, name, expected) in [
        (Role::CheckBox, "拍に合わせる", SNAP_TO_BEAT),
        (Role::Label, "合わせる単位", SNAP_UNIT),
        (Role::Label, "タイミングの強さ", TIMING_STRENGTH),
        (Role::Button, "タイミングの強さ: しない", TIMING_STRENGTH),
        (Role::Button, "タイミングの強さ: 弱い", TIMING_STRENGTH),
        (Role::Button, "タイミングの強さ: ふつう", TIMING_STRENGTH),
        (Role::Button, "タイミングの強さ: 強い", TIMING_STRENGTH),
    ] {
        assert_eq!(
            fixture.tooltip_of(role, name),
            [expected],
            "{role:?} {name}"
        );
    }
    assert_eq!(fixture.tooltip_of_combo("合わせる単位"), [SNAP_UNIT]);
}

#[test]
fn h2_the_bpm_button_explains_the_speed_and_the_time_signature_button_keeps_its_text() {
    let mut fixture = Fixture::new("hh-h2-tempo");
    assert_eq!(fixture.tooltip_of(Role::Button, "— BPM"), [BPM]);
    assert_eq!(fixture.tooltip_of(Role::Button, "4/4"), ["テンポと拍子"]);
}

#[test]
fn h2_side_by_side_is_explained_in_the_toolbar_and_the_play_menu() {
    let mut fixture = Fixture::new("hh-h2-split");
    assert_eq!(
        fixture.tooltip_of(Role::CheckBox, "左右で比較"),
        [SPLIT_COMPARE]
    );
    fixture.open_menu(&["再生"]);
    let item = must(
        fixture.menu_check("左右で比較").map(|node| node.rect()),
        "メニューの項目",
    );
    assert_eq!(fixture.tooltip_lines(item.center()), [SPLIT_COMPARE]);
}

#[test]
fn h2_same_as_song_is_explained_on_the_field_and_on_the_list_item() {
    let mut fixture = detail_scene("hh-h2-key");
    // キーの欄が、下に置いた「音符」と「自動補正」の欄に隠れないようにする
    fixture.make_taller(1400.0);
    let field = fixture.detail_key_center();
    assert_eq!(fixture.tooltip_lines(field), [SAME_AS_SONG], "欄");

    fixture.click_at(field);
    let same = fixture.choice_center("曲のキーと同じ");
    assert_eq!(fixture.tooltip_lines(same), [SAME_AS_SONG], "一覧の項目");
    let none = fixture.choice_center("キーなし");
    assert_eq!(fixture.tooltip_lines(none), Vec::<String>::new());
    fixture.click_at(none);

    // ほかのキーを選んでいる欄には出ない。 一覧の項目には出る
    assert_eq!(fixture.tooltip_lines(field), Vec::<String>::new(), "欄");
    fixture.click_at(field);
    let same = fixture.choice_center("曲のキーと同じ");
    assert_eq!(fixture.tooltip_lines(same), [SAME_AS_SONG], "一覧の項目");
}

#[test]
fn h2_the_relink_button_and_the_missing_label_are_explained() {
    let (mut fixture, _a, _project) = s14("hh-h2-relink", None);
    fixture.show_detail();
    fixture.click_row(0);
    assert_eq!(fixture.tooltip_of(Role::Button, "再リンク"), [RELINK]);
    assert_eq!(fixture.tooltip_of(Role::Label, "参照切れ"), [MISSING]);
}

#[test]
fn h3_edit_onsets_shows_no_description_while_disabled() {
    let mut fixture = Fixture::new("hh-h3");
    fixture.show_detail();
    fixture.load_wav("cover.wav", 44100, 100);
    fixture.click_row(0);
    let node = fixture.part(Role::CheckBox, "発音位置を直す");
    assert!(node.accesskit_node().is_disabled());
    // 説明ではなく、選べない理由 (まだ音符に分けていない) だけを出す
    assert_eq!(
        fixture.tooltip_of(Role::CheckBox, "発音位置を直す"),
        ["「解析」→「音符を解析し直す」で音符に分けると使えます。"]
    );
}

// ---- H4: 参照切れの 3 種類 ----

/// `参照切れ` の吹き出しが表の文で、`a` を `replacement` で再リンクすると文字が消え、同じ位置で出なくなること。
#[track_caller]
fn assert_missing_is_explained_until_relinked(fixture: &mut Fixture, replacement: &Path) {
    let pos = fixture.part(Role::Label, "参照切れ").rect().center();
    assert_eq!(fixture.tooltip_lines(pos), [MISSING]);
    fixture.show_detail();
    fixture.click_row(0);
    fixture.dialog.push(Some(replacement.to_path_buf()));
    fixture.click_button("再リンク");
    fixture.wait_jobs();
    assert!(fixture.query_part(Role::Label, "参照切れ").is_none());
    assert_eq!(fixture.tooltip_lines(pos), Vec::<String>::new());
}

#[test]
fn h4_a_source_that_is_not_found_is_explained_until_relinked() {
    let (mut fixture, _a, _project) = s14("hh-h4-notfound", None);
    let copy = fixture.tmp.write("a-copy.wav", &l1_wav());
    assert_missing_is_explained_until_relinked(&mut fixture, &copy);
}

#[test]
fn h4_a_source_with_other_content_is_explained_until_relinked() {
    let mut fixture = Fixture::new("hh-h4-mismatch");
    let a = fixture.write_a();
    let project = make_project(fixture.tmp.path(), "one", &[&a], &[]);
    let mut other = l1_wav();
    let len = other.len();
    other[len - 2..].copy_from_slice(&32766i16.to_le_bytes());
    std::fs::write(&a, other).unwrap();
    fixture.open_dir(&project);
    assert_eq!(
        fixture.lane_text_count("音源の内容が保存時と異なります: "),
        1
    );
    let copy = fixture.tmp.write("a-copy.wav", &l1_wav());
    assert_missing_is_explained_until_relinked(&mut fixture, &copy);
}

#[test]
fn h4_a_source_that_cannot_be_read_is_explained_until_relinked() {
    let fs = ScriptFs::new();
    fs.fail(
        Op::OpenRead,
        "a.wav",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    let mut fixture = Fixture::with_fs("hh-h4-unreadable", Arc::clone(&fs));
    let a = fixture.write_a();
    let project = make_project(fixture.tmp.path(), "one", &[&a], &[]);
    fixture.open_dir(&project);
    assert_eq!(fixture.lane_text_count("音源を読み込めません: "), 1);
    let copy = fixture.tmp.write("a-copy.wav", &l1_wav());
    assert_missing_is_explained_until_relinked(&mut fixture, &copy);
}

// ---- H12: 説明の側 ----

#[test]
fn h12_the_resolution_is_explained_only_on_the_select() {
    let mut fixture = detail_scene("hh-h12");
    assert_eq!(fixture.tooltip_of_combo("細かさ"), [RESOLUTION]);
    assert_eq!(
        fixture.tooltip_of(Role::Label, "細かさ"),
        Vec::<String>::new()
    );
}

// ---- H13・H14: ツールバー ----

#[test]
fn h13_the_toolbar_buttons_with_a_key_show_it_and_the_others_show_the_name() {
    let fake = FakeOutput::new(vec![super::audio::speakers()]);
    let mut fixture = Fixture::with_audio("hh-h13", &fake, None);
    fixture.load_numbered("カラオケ音源");

    assert_eq!(
        fixture.tooltip_of(Role::Button, "元に戻す"),
        ["元に戻す (Ctrl+Z)"]
    );
    for name in ["先頭へ", "停止", "ループ再生", "縮小", "全体を表示", "拡大"] {
        assert_eq!(fixture.tooltip_of(Role::Button, name), [name]);
    }
    assert_eq!(fixture.tooltip_of(Role::Button, "再生"), ["再生 (Space)"]);
    fixture.part(Role::Button, "再生").click();
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.tooltip_of(Role::Button, "一時停止"),
        ["一時停止 (Space)"]
    );
    fixture.part(Role::Button, "一時停止").click();
    fixture.harness.run_steps(3);
    assert_eq!(fixture.tooltip_of(Role::Button, "再生"), ["再生 (Space)"]);

    assert!(fixture.session_mut().undo());
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.tooltip_of(Role::Button, "やり直す"),
        ["やり直す (Ctrl+Y)"]
    );
}

#[test]
fn h14_a_disabled_undo_and_redo_show_the_key_and_the_reason_and_keep_their_names() {
    let mut fixture = Fixture::new("hh-h14");
    for (name, lines) in [
        (
            "元に戻す",
            ["元に戻す (Ctrl+Z)", "元に戻せる操作がありません。"],
        ),
        (
            "やり直す",
            ["やり直す (Ctrl+Y)", "やり直せる操作がありません。"],
        ),
    ] {
        assert_eq!(fixture.tooltip_of(Role::Button, name), lines, "{name}");
        // 吹き出しを出した後も、読み上げの名前は操作の名前だけ
        assert!(
            fixture
                .part(Role::Button, name)
                .accesskit_node()
                .is_disabled(),
            "{name}"
        );
    }
}

#[test]
fn h14_a_disabled_undo_and_redo_show_no_reason_during_a_transaction() {
    let mut fixture = Fixture::new("hh-h14-transaction");
    assert!(fixture.session_mut().begin_transaction());
    fixture.harness.run_steps(3);
    assert_eq!(
        fixture.tooltip_of(Role::Button, "元に戻す"),
        ["元に戻す (Ctrl+Z)"]
    );
    assert_eq!(
        fixture.tooltip_of(Role::Button, "やり直す"),
        ["やり直す (Ctrl+Y)"]
    );
    assert!(fixture.session().in_transaction());
}

// ---- H15: 音符のメニューのキー ----

/// 開いている音符のメニューの項目ごとに、(名前, 無効か, 項目の中の 12 px の文)。
fn note_menu_keys(fixture: &Fixture) -> Vec<(String, bool, Vec<String>)> {
    let shapes = fixture.shapes();
    fixture
        .popup_items()
        .into_iter()
        .map(|item| {
            let keys = shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Text(text)
                        if text.galley.job.sections[0].format.font_id.size == 12.0
                            && item.rect.contains(text.visual_bounding_rect().center()) =>
                    {
                        Some(text.galley.text().to_string())
                    }
                    _ => None,
                })
                .collect();
            (item.label, item.disabled, keys)
        })
        .collect()
}

#[test]
fn h15_only_split_merge_and_mute_show_their_keys_in_the_note_menu() {
    let mut fixture = Fixture::vocal_fixture("hh-h15");
    let track = fixture.track_id(0);
    // 開始の端の近くを右クリックすると「ここで分割」が、1 つだけ選ぶと「結合」が、無音の音符では「無音にする」が選べない
    assert!(fixture.session_mut().apply(Command::SetNotesMuted {
        track,
        notes: vec![NoteId(1)],
        muted: true,
    }));
    fixture.harness.run();
    let pos = at(&fixture, 100.1, 41.5);
    fixture.open_note_menu_at(pos);

    let items = note_menu_keys(&fixture);
    let actual: Vec<(&str, bool, Vec<&str>)> = items
        .iter()
        .map(|(label, disabled, keys)| {
            (
                label.as_str(),
                *disabled,
                keys.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("ここで分割", true, vec!["S"]),
            ("結合", true, vec!["J"]),
            ("後ろのつながった音符も選ぶ", true, vec![]),
            ("音高を元に戻す", true, vec![]),
            ("タイミングを元に戻す", true, vec![]),
            ("描いたカーブを消す", true, vec![]),
            ("無音にする", true, vec!["Delete"]),
            ("無音を解除", false, vec![]),
        ]
    );
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run_steps(3);

    // 選べるときも同じキーを出す
    assert!(fixture.session_mut().apply(Command::SetNotesMuted {
        track,
        notes: vec![NoteId(1)],
        muted: false,
    }));
    fixture.harness.run();
    let pos = at(&fixture, 150.0, 41.5);
    fixture.open_note_menu_at(pos);
    let items = note_menu_keys(&fixture);
    for (label, key) in [("ここで分割", "S"), ("無音にする", "Delete")] {
        assert!(
            items.contains(&(label.to_string(), false, vec![key.to_string()])),
            "{label}: {items:?}"
        );
    }
    fixture.harness.key_press(Key::Escape);
    fixture.harness.run_steps(3);

    // 「結合」が選べるとき (すき間なくつながった 2 つを選ぶ) も同じキーを出す
    fixture.install_analysis(
        vec![
            note(1, 48_000, 48_000, 6000.0, 1.0),
            note(2, 96_000, 48_000, 6000.0, 1.0),
        ],
        Some(voiced_at(&[(200, 600)])),
    );
    fixture.select_notes_of(0, &[1, 2]);
    let pos = at(&fixture, 150.0, 41.5);
    fixture.open_note_menu_at(pos);
    let items = note_menu_keys(&fixture);
    assert!(
        items.contains(&("結合".to_string(), false, vec!["J".to_string()])),
        "{items:?}"
    );
}
