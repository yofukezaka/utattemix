//! f053 (音符の分割・結合・無音化) の画面の操作のテスト (feature doc の `### 分割の操作`・`### 結合の操作`・
//! `### 無音化の操作`、検証項目 SM2・SM6・SM7・SM11 と、実装計画の Review Focus 1・2・5)。
//!
//! 期待値は feature doc の literal。 場面は `app_tests/vocal_editor.rs` の共通の場面 (48000 Hz、拡大率 100 px/秒、
//! 解析のフレームのホップ 240) に、接する音符を足したもの。 音符は 3 つで、位置は右の領域の左上から測った px で書く。
//! - 識別子 1: 元音源 [48000, 72000) (x 100〜150)、中心 6000 セント (y 33.5〜49.5)。 識別子 2 と同じフレーズ
//! - 識別子 2: 元音源 [72000, 96000) (x 150〜200)、中心 6000 セント。 識別子 1 に接する
//! - 識別子 3: 元音源 [144000, 168000) (x 300〜350)、中心 6100 セント (y 14.5〜30.5)。 別のフレーズ

use egui::{Event, Key};
use vox_core::{Command, Note, NoteId};

use super::note_selection::{at, ids};
use super::vocal_editor::note;
use super::*;

/// 縦軸の半音 1 つの高さ (px)。
const PX_PER_SEMITONE: f32 = 19.0;
/// 識別子 1 の本体の中心の y。
const BODY_Y: f32 = 41.5;

fn n1() -> Note {
    note(1, 48000, 24000, 6000.0, 1.0)
}

fn n2() -> Note {
    note(2, 72000, 24000, 6000.0, 1.0)
}

fn n3() -> Note {
    note(3, 144_000, 24000, 6100.0, 1.0)
}

impl Fixture {
    /// 識別子 1・2 (接する。 同じフレーズ) と 3 (別のフレーズ) の場面。 解析のフレームを持つ。
    fn scene(label: &str) -> Fixture {
        Fixture::scene_with(label, vec![vec![n1(), n2()], vec![n3()]])
    }

    fn scene_with(label: &str, phrases: Vec<Vec<Note>>) -> Fixture {
        let mut fixture = Fixture::vocal_fixture(label);
        fixture.install_phrases(phrases);
        fixture
    }

    /// 表示対象のトラックの音符を、フレーズの順に並べたもの (今の版)。
    fn notes(&self) -> Vec<Note> {
        self.track_at(0)
            .analysis
            .as_ref()
            .map(|analysis| {
                analysis
                    .phrases
                    .iter()
                    .flat_map(|phrase| phrase.notes().iter().cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 表示対象のトラックの音符の数。
    pub(super) fn track_note_count(&self) -> usize {
        self.notes().len()
    }

    fn note_ids(&self) -> Vec<u64> {
        self.notes().iter().map(|note| note.id.0).collect()
    }

    fn note(&self, id: u64) -> Note {
        let notes = self.notes();
        let found = notes.iter().find(|note| note.id == NoteId(id));
        assert!(found.is_some(), "音符 {id} がある");
        found.cloned().unwrap_or_else(n1)
    }

    /// 音符 `id` の元音源の範囲 (開始, 終わり)。
    pub(super) fn src_of(&self, id: u64) -> (u64, u64) {
        let range = self.note(id).src;
        (range.start.0, range.end.0)
    }

    fn muted_ids(&self) -> Vec<u64> {
        self.notes()
            .iter()
            .filter(|note| note.muted)
            .map(|note| note.id.0)
            .collect()
    }

    /// `values` の音符を選ぶ (最後が起点)。
    fn select(&mut self, values: &[u64]) {
        let track = self.track_id(0);
        self.set_note_selection(|notes| {
            notes.select_only(track, NoteId(values[0]));
            for value in &values[1..] {
                notes.toggle(track, NoteId(*value));
            }
        });
    }

    /// 音符 `values` を、画面の操作を通さずに無音にする (履歴を 1 段積む)。
    fn mute_directly(&mut self, values: &[u64]) {
        let track = self.track_id(0);
        let applied = self.session_mut().apply(Command::SetNotesMuted {
            track,
            notes: values.iter().copied().map(NoteId).collect(),
            muted: true,
        });
        assert!(applied);
        self.harness.run();
    }

    /// `key` の押下 (修飾キーなし) を 1 フレームに入れて処理させ、そのあと落ち着くまで描く。 egui は、離していないキーの
    /// 次の押下を、繰り返しの押下 (`repeat`) として扱う。
    fn press_plain(&mut self, key: Key) {
        self.key_event(key, true);
    }

    /// `key` を離す (1 フレーム)。
    fn release_plain(&mut self, key: Key) {
        self.key_event(key, false);
    }

    fn key_event(&mut self, key: Key, pressed: bool) {
        self.frame_with(vec![Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: NONE,
        }]);
        self.harness.run();
    }

    /// 「編集」メニューを開いて、項目が無効かを読み、閉じる。
    fn edit_item_is_disabled(&mut self, item: &str) -> bool {
        self.click_menu("編集");
        let disabled = self.item_disabled(item);
        self.click_menu("編集");
        disabled
    }

    fn any_popup_open(&self) -> bool {
        egui::Popup::is_any_open(&self.harness.ctx)
    }
}

// ---- SM2: S で分割する ----

#[test]
fn sm2_s_splits_the_note_under_the_pointer_at_a_frame_boundary() {
    // x 125.4 = 1.254 秒 = 元音源 60192。 ホップ 240 の整数倍のうち最も近いのは 60240 (48 離れる。 60000 は 192 離れる)。
    // x 125.1 = 1.251 秒 = 60048。 最も近いのは 60000 (48 離れる)
    for (x, boundary) in [(125.4, 60240), (125.1, 60000)] {
        let mut fixture = Fixture::scene("sm2-split");
        assert_eq!(boundary % 240, 0);
        fixture.select(&[3]);
        let history = fixture.history();
        fixture.hover(at(&fixture, x, BODY_Y));
        assert!(
            !fixture.press_key_in_one_frame(NONE, Key::S),
            "S を消費する"
        );
        assert_eq!(fixture.note_ids(), [1, 100, 2, 3], "x {x}");
        assert_eq!(fixture.src_of(1), (48000, boundary), "x {x}");
        assert_eq!(fixture.src_of(100), (boundary, 72000), "x {x}");
        assert_eq!(fixture.src_of(2), (72000, 96000), "x {x}");
        assert_eq!(fixture.history(), history + 1, "x {x}");
        // 選択は分けた 2 つ。 起点は前の音符
        assert_eq!(fixture.selected_note_ids(), ids(&[1, 100]), "x {x}");
        assert_eq!(fixture.anchor(), Some(NoteId(1)), "x {x}");
    }
}

#[test]
fn sm2_s_splits_regardless_of_the_selection() {
    // 選んでいる音符がなくても、別の音符を選んでいても、ポインターの下の音符を分割する
    let mut fixture = Fixture::scene("sm2-no-selection");
    assert!(fixture.selected_note_ids().is_empty());
    fixture.hover(at(&fixture, 325.0, 22.5));
    fixture.press_key_in_one_frame(NONE, Key::S);
    // 識別子 3 は x 300〜350。 325 = 3.25 秒 = 156000 = 240 の 650 倍
    assert_eq!(fixture.src_of(3), (144_000, 156_000));
    assert_eq!(fixture.src_of(100), (156_000, 168_000));
    assert_eq!(fixture.selected_note_ids(), ids(&[3, 100]));
    assert_eq!(fixture.anchor(), Some(NoteId(3)));
}

#[test]
fn sm2_s_outside_a_note_body_or_at_an_edge_does_nothing() {
    // (x, y): 空いた場所、本体の下 (本体は y 33.5〜49.5)、左の端 (x 100.1 は 48048 で、最も近い境 48000 が音符の開始と同じ)、
    // 右の端 (x 149.9 は 71952 で、最も近い境 72000 が音符の終わりと同じ)、領域の外 (左の列の上)
    for (x, y) in [
        (20.0, 5.0),
        (125.0, 60.0),
        (100.1, BODY_Y),
        (149.9, BODY_Y),
        (-20.0, BODY_Y),
    ] {
        let mut fixture = Fixture::scene("sm2-nothing");
        let before = Arc::clone(fixture.session().document());
        let history = fixture.history();
        fixture.hover(at(&fixture, x, y));
        fixture.press_key_in_one_frame(NONE, Key::S);
        assert!(**fixture.session().document() == *before, "({x}, {y})");
        assert_eq!(fixture.history(), history, "({x}, {y})");
    }
}

#[test]
fn sm2_s_in_the_keys_column_does_nothing_even_over_a_note_that_extends_there() {
    // 拡大して表示開始を 1.2 秒にすると (200 px/秒)、識別子 1 (1.0〜1.5 秒) の本体は右の領域の左端の外 (x -40〜60) に
    // はみ出す。 左の列 (x -10 = 1.15 秒 = 55200 = 240 の 230 倍) の上では分割しない。 領域の中 (x 20 = 1.3 秒 = 62400) では分割する
    let mut fixture = Fixture::scene("sm2-keys-column");
    fixture.click_menu("表示");
    let zoom_in = fixture.menu_item("拡大");
    assert!(zoom_in.is_some(), "「拡大」の項目がある");
    if let Some(item) = zoom_in {
        item.click();
    }
    fixture.harness.run();
    fixture.harness.state_mut().set_view_start(Seconds(1.2));
    fixture.harness.run();
    let history = fixture.history();

    fixture.hover(at(&fixture, -10.0, BODY_Y));
    fixture.press_plain(Key::S);
    fixture.release_plain(Key::S);
    assert_eq!(fixture.note_ids(), [1, 2, 3]);
    assert_eq!(fixture.history(), history);

    fixture.hover(at(&fixture, 20.0, BODY_Y));
    fixture.press_plain(Key::S);
    assert_eq!(fixture.src_of(1), (48000, 62400));
    assert_eq!(fixture.history(), history + 1);
}

impl Fixture {
    /// 「設定」>「オーディオ設定…」のウィンドウを開く。
    fn open_floating_window(&mut self) {
        self.click_menu("設定");
        let item = self.menu_item("オーディオ設定…");
        assert!(item.is_some(), "「オーディオ設定…」の項目がある");
        if let Some(item) = item {
            item.click();
        }
        self.harness.run_steps(4);
        // ウィンドウは画面の中央 (上段の下端あたり) に開く。 見出しをつかんで、右の領域に重なるまで下へ動かす
        let area = self.vocal_area();
        let title = self.spot_under_a_floating_window_anywhere();
        let from = Pos2::new(title.x, title.y + 5.0);
        let to = Pos2::new(title.x, area.top() + 120.0);
        self.drag(from, to);
        self.harness.run_steps(4);
    }

    /// 画面のどこかで、浮いたウィンドウの一番上の端に近い位置 (見出しの上)。
    fn spot_under_a_floating_window_anywhere(&self) -> Pos2 {
        let screen = self.harness.ctx.content_rect();
        let mut y = screen.top();
        while y < screen.bottom() {
            let mut x = screen.left();
            while x < screen.right() {
                let pos = Pos2::new(x, y);
                if !crate::panels::is_base_layer_at(&self.harness.ctx, pos) {
                    return pos;
                }
                x += 5.0;
            }
            y += 5.0;
        }
        panic!("ウィンドウが開いている");
    }

    /// 右の領域の中で、浮いたウィンドウ (土台でない層) が重なっている位置。
    fn spot_under_a_floating_window(&self) -> Pos2 {
        let area = self.vocal_area();
        let mut found = None;
        let mut y = area.top();
        while y < area.bottom() && found.is_none() {
            let mut x = area.left();
            while x < area.right() && found.is_none() {
                let pos = Pos2::new(x, y);
                if !crate::panels::is_base_layer_at(&self.harness.ctx, pos) {
                    found = Some(pos);
                }
                x += 10.0;
            }
            y += 10.0;
        }
        assert!(found.is_some(), "右の領域にウィンドウが重なっている");
        found.unwrap_or(Pos2::ZERO)
    }

    /// `spot` (画面の位置) の下に本体がある、1 つの音符 (識別子 1。 幅 80 px) だけの場面。
    fn note_under(label: &str, spot: Pos2) -> Fixture {
        let mut fixture = Fixture::vocal_fixture(label);
        let area = fixture.vocal_area();
        // 100 px/秒、縦は表示位置 880 px、1 半音 19 px (10850 セントが範囲の上端)
        let center_frame = f64::from(spot.x - area.left()) / 100.0 * 48000.0;
        let start = ((center_frame - 19200.0) / 240.0).round() as i64 * 240;
        assert!(start >= 0, "音符の開始が 0 以上");
        let cents = 10850.0 - (f64::from(spot.y - area.top()) + 880.0) / 19.0 * 100.0;
        fixture.install_phrases(vec![vec![note(1, start, 38400, cents, 1.0)]]);
        fixture
    }
}

#[test]
fn sm2_s_over_a_floating_window_does_not_split_the_note_under_it() {
    let mut probe = Fixture::vocal_fixture("sm2-window-probe");
    probe.open_floating_window();
    let spot = probe.spot_under_a_floating_window();

    // ウィンドウがないとき、その位置の下の音符は S で分割できる (場面の確認)
    let mut fixture = Fixture::note_under("sm2-window-control", spot);
    fixture.hover(spot);
    fixture.press_plain(Key::S);
    assert_eq!(fixture.note_ids(), [1, 100], "ウィンドウがなければ分割する");

    // ウィンドウが重なっているとき、同じ位置で S を押しても、版も履歴も変わらない
    let mut fixture = Fixture::note_under("sm2-window", spot);
    fixture.open_floating_window();
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    fixture.hover(spot);
    fixture.press_plain(Key::S);
    assert!(**fixture.session().document() == *before);
    assert_eq!(fixture.history(), history);
}

#[test]
fn sm2_s_without_the_analysis_frames_does_nothing() {
    // 解析のフレームを得られないとき (セッションが持たないハッシュ) は、何もしない
    let mut fixture = Fixture::vocal_fixture("sm2-no-frames");
    fixture.install_analysis(vec![n1(), n2(), n3()], None);
    let history = fixture.history();
    fixture.hover(at(&fixture, 125.4, BODY_Y));
    fixture.press_key_in_one_frame(NONE, Key::S);
    assert_eq!(fixture.note_ids(), [1, 2, 3]);
    assert_eq!(fixture.history(), history);
}

#[test]
fn sm2_a_repeated_s_press_does_nothing() {
    let mut fixture = Fixture::scene("sm2-repeat");
    let history = fixture.history();
    // x 112 = 1.12 秒 = 53760 = 240 の 224 倍で分割する。 S を押したまま、ポインターを x 137 (= 65760) へ動かして
    // もう一度押す (離していないキーの押下は、繰り返しの押下)。 分割しない
    fixture.hover(at(&fixture, 112.0, BODY_Y));
    fixture.press_plain(Key::S);
    assert_eq!(fixture.note_ids(), [1, 100, 2, 3]);
    assert_eq!(fixture.history(), history + 1);
    fixture.hover(at(&fixture, 137.0, BODY_Y));
    fixture.press_plain(Key::S);
    assert_eq!(fixture.note_ids(), [1, 100, 2, 3]);
    assert_eq!(fixture.history(), history + 1);
    // 離してから押すと、分割する
    fixture.release_plain(Key::S);
    fixture.press_plain(Key::S);
    assert_eq!(fixture.note_ids(), [1, 100, 101, 2, 3]);
    assert_eq!(fixture.src_of(100), (53760, 65760));
    assert_eq!(fixture.src_of(101), (65760, 72000));
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn sm2_s_cannot_split_a_note_with_a_manual_timing() {
    // 開始位置・長さを手で変えた音符 (`timing.manual`) は分割できない (Command が拒む。 アプリは同じ判定を使う)
    let mut manual = n1();
    manual.timing.manual = Some(manual.timing.base);
    let mut fixture = Fixture::scene_with("sm2-manual", vec![vec![manual, n2()], vec![n3()]]);
    let history = fixture.history();
    fixture.hover(at(&fixture, 125.4, BODY_Y));
    fixture.press_key_in_one_frame(NONE, Key::S);
    assert_eq!(fixture.note_ids(), [1, 2, 3]);
    assert_eq!(fixture.history(), history);
}

// ---- SM6: J で結合する ----

#[test]
fn sm6_j_merges_two_adjacent_selected_notes() {
    let mut fixture = Fixture::scene("sm6-merge");
    fixture.select(&[1, 2]);
    let history = fixture.history();
    assert!(
        !fixture.press_key_in_one_frame(NONE, Key::J),
        "J を消費する"
    );
    assert_eq!(fixture.note_ids(), [1, 3]);
    assert_eq!(fixture.src_of(1), (48000, 96000));
    assert_eq!(fixture.history(), history + 1);
    // まとめた音符が選ばれている (消えた識別子は外れる)
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

#[test]
fn sm6_the_edit_menu_merges_like_j() {
    let mut fixture = Fixture::scene("sm6-menu");
    fixture.select(&[1, 2]);
    let history = fixture.history();
    assert!(!fixture.edit_item_is_disabled("音符を結合"));
    fixture.edit_menu("音符を結合");
    assert_eq!(fixture.note_ids(), [1, 3]);
    assert_eq!(fixture.src_of(1), (48000, 96000));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
}

#[test]
fn sm6_j_with_a_one_frame_gap_does_nothing() {
    // 識別子 2 を 1 フレームずらして、識別子 1 との間を 1 フレームにする
    let gapped = note(2, 72001, 24000, 6000.0, 1.0);
    let mut fixture = Fixture::scene_with("sm6-gap", vec![vec![n1(), gapped], vec![n3()]]);
    fixture.select(&[1, 2]);
    let history = fixture.history();
    assert!(
        fixture.edit_item_is_disabled("音符を結合"),
        "まとめられる列がないときは無効"
    );
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert_eq!(fixture.note_ids(), [1, 2, 3]);
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
}

#[test]
fn sm6_j_with_one_selected_note_or_none_does_nothing() {
    let mut fixture = Fixture::scene("sm6-single");
    let history = fixture.history();
    // 選んでいない: J を消費せず、「音符を結合」は無効
    assert!(fixture.press_key_in_one_frame(NONE, Key::J));
    assert!(fixture.edit_item_is_disabled("音符を結合"));
    fixture.select(&[1]);
    assert!(fixture.edit_item_is_disabled("音符を結合"));
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert_eq!(fixture.note_ids(), [1, 2, 3]);
    assert_eq!(fixture.history(), history);
    // 2 つ選ぶと有効になる
    fixture.select(&[1, 2]);
    assert!(!fixture.edit_item_is_disabled("音符を結合"));
}

#[test]
fn sm6_merge_without_an_anchor_keeps_no_anchor() {
    // Ctrl+A はすべての音符を選ぶが、起点は決めない。 結合の後も、起点は決めない
    let mut fixture = Fixture::scene("sm6-no-anchor");
    fixture.press_key_in_one_frame(CTRL, Key::A);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2, 3]));
    assert_eq!(fixture.anchor(), None);
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert_eq!(fixture.note_ids(), [1, 3]);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 3]));
    assert_eq!(fixture.anchor(), None);
}

#[test]
fn sm6_merge_keeps_the_merged_note_as_anchor() {
    // (選ぶ音符 (最後が起点), 結合の後の選択, 結合の後の起点)
    let cases: [(&[u64], &[u64], u64); 3] = [
        // 起点 (2) が消える: まとめた音符 (1) が起点
        (&[1, 2], &[1], 1),
        // 起点 (1) が先頭として残る
        (&[2, 1], &[1], 1),
        // 起点 (3) は結合に入らない: そのまま起点
        (&[1, 2, 3], &[1, 3], 3),
    ];
    for (selected, expected_ids, expected_anchor) in cases {
        let mut fixture = Fixture::scene("sm6-anchor");
        fixture.select(selected);
        fixture.press_key_in_one_frame(NONE, Key::J);
        assert_eq!(
            fixture.selected_note_ids(),
            ids(expected_ids),
            "{selected:?}"
        );
        assert_eq!(
            fixture.anchor(),
            Some(NoteId(expected_anchor)),
            "{selected:?}"
        );
    }
}

// ---- SM7: Delete で無音にする ----

#[test]
fn sm7_delete_mutes_the_selected_notes() {
    let mut fixture = Fixture::scene("sm7-mute");
    fixture.select(&[1, 3]);
    let history = fixture.history();
    assert!(
        !fixture.press_key_in_one_frame(NONE, Key::Delete),
        "Delete を消費する"
    );
    assert_eq!(fixture.muted_ids(), [1, 3]);
    assert_eq!(fixture.history(), history + 1);
    // 選択は変わらない。 音符は消えない
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 3]));
    assert_eq!(fixture.anchor(), Some(NoteId(3)));
    assert_eq!(fixture.note_ids(), [1, 2, 3]);
}

#[test]
fn sm7_the_edit_menu_mutes_like_delete() {
    let mut fixture = Fixture::scene("sm7-menu");
    fixture.select(&[1, 3]);
    let history = fixture.history();
    assert!(!fixture.edit_item_is_disabled("音符を無音化"));
    fixture.edit_menu("音符を無音化");
    assert_eq!(fixture.muted_ids(), [1, 3]);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 3]));
}

#[test]
fn sm7_delete_with_a_mix_of_muted_and_unmuted_notes_mutes_the_rest() {
    let mut fixture = Fixture::scene("sm7-mixed");
    fixture.mute_directly(&[1]);
    fixture.select(&[1, 2]);
    let history = fixture.history();
    assert!(
        !fixture.edit_item_is_disabled("音符を無音化"),
        "どれかが無音でなければ有効"
    );
    fixture.press_key_in_one_frame(NONE, Key::Delete);
    assert_eq!(fixture.muted_ids(), [1, 2]);
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn sm7_delete_when_all_are_muted_does_nothing() {
    let mut fixture = Fixture::scene("sm7-all-muted");
    fixture.mute_directly(&[1, 3]);
    fixture.select(&[1, 3]);
    let history = fixture.history();
    assert!(
        fixture.edit_item_is_disabled("音符を無音化"),
        "選んだ音符がすべて無音なら無効"
    );
    fixture.press_key_in_one_frame(NONE, Key::Delete);
    assert_eq!(fixture.muted_ids(), [1, 3]);
    assert_eq!(fixture.history(), history);
}

#[test]
fn sm7_delete_without_a_selection_does_nothing() {
    let mut fixture = Fixture::scene("sm7-none");
    let history = fixture.history();
    assert!(
        fixture.press_key_in_one_frame(NONE, Key::Delete),
        "選んでいなければ消費しない"
    );
    assert!(fixture.edit_item_is_disabled("音符を無音化"));
    assert!(fixture.muted_ids().is_empty());
    assert_eq!(fixture.history(), history);
}

// ---- SM11: アプリの Undo / Redo ----

#[test]
fn sm11_app_undo_redo_after_each_operation() {
    // 操作の前の版、後の版を覚え、Ctrl+Z で前に、Ctrl+Y で後に戻る。 履歴は 1 段ずつ動く
    type Operation = fn(&mut Fixture);
    let split: Operation = |fixture| {
        fixture.hover(at(fixture, 125.4, BODY_Y));
        fixture.press_key_in_one_frame(NONE, Key::S);
    };
    let merge: Operation = |fixture| {
        fixture.select(&[1, 2]);
        fixture.press_key_in_one_frame(NONE, Key::J);
    };
    let mute: Operation = |fixture| {
        fixture.select(&[1, 3]);
        fixture.press_key_in_one_frame(NONE, Key::Delete);
    };
    for (name, operation) in [("split", split), ("merge", merge), ("mute", mute)] {
        let mut fixture = Fixture::scene("sm11");
        let before = Arc::clone(fixture.session().document());
        let history = fixture.history();
        operation(&mut fixture);
        let after = Arc::clone(fixture.session().document());
        assert!(*after != *before, "{name}: 操作で版が変わる");
        assert_eq!(fixture.history(), history + 1, "{name}");

        assert!(!fixture.press_key_in_one_frame(CTRL, Key::Z));
        assert!(**fixture.session().document() == *before, "{name}: Undo");
        assert_eq!(fixture.history(), history, "{name}: Undo");
        // 選んでいる音符は、今の版にある音符だけ
        let present: Vec<u64> = fixture.note_ids();
        assert!(
            fixture
                .selected_note_ids()
                .iter()
                .all(|id| present.contains(&id.0)),
            "{name}: Undo の後の選択"
        );

        assert!(!fixture.press_key_in_one_frame(CTRL, Key::Y));
        assert!(**fixture.session().document() == *after, "{name}: Redo");
        assert_eq!(fixture.history(), history + 1, "{name}: Redo");
    }
}

// ---- Review Focus 1: ドラッグの最中は何もしない ----

#[test]
fn sm_keys_do_nothing_during_a_drag() {
    let mut fixture = Fixture::scene("sm-drag");
    fixture.select(&[1, 2]);
    let history = fixture.history();
    // 選んでいる識別子 1 の本体を押して、ちょうど半音ぶん (19 px) 上へ動かす。 本体は動き、ポインターは本体の上のまま
    let press = at(&fixture, 125.4, BODY_Y);
    fixture.press_with(press, NONE);
    let moved = at(&fixture, 125.4, BODY_Y - PX_PER_SEMITONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction(), "ドラッグの最中");
    let during = Arc::clone(fixture.session().document());

    for key in [Key::S, Key::J, Key::Delete] {
        fixture.press_key_in_one_frame(NONE, key);
        assert!(fixture.session().in_transaction(), "{key:?}");
        assert!(**fixture.session().document() == *during, "{key:?}");
        assert_eq!(fixture.history(), history, "{key:?}");
    }
    // メニューの項目と音符のメニューが呼ぶ操作も、同じに何もしない
    {
        let app = fixture.harness.state_mut();
        assert!(!app.split_note_at(moved));
        assert!(!app.merge_selected_notes());
        assert!(!app.set_selected_notes_muted(true));
        assert!(!app.set_selected_notes_muted(false));
    }
    assert!(**fixture.session().document() == *during);

    // 離すと、動かした 1 段だけが積まれる (溜めた操作が後から適用されることもない)
    fixture.release_with(moved, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.note_ids(), [1, 2, 3]);
    assert!(fixture.muted_ids().is_empty());
    assert_eq!(fixture.src_of(1), (48000, 72000));
    assert_eq!(fixture.src_of(2), (72000, 96000));
}

// ---- Review Focus 2: 開いているメニューには譲る ----

#[test]
fn sm_keys_yield_to_an_open_popup() {
    let mut fixture = Fixture::scene("sm-popup");
    fixture.select(&[1, 2]);
    // 選んでいる識別子 1 を右クリックすると、選択を変えずに音符のメニューが開く
    let pos = at(&fixture, 125.4, BODY_Y);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
    fixture.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
    fixture.harness.run();
    assert!(fixture.any_popup_open(), "音符のメニューが開いている");
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 2]));
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();

    for key in [Key::S, Key::J, Key::Delete] {
        // 消費せずに入力に残る (メニューの操作に使える)
        assert!(
            fixture.press_key_in_one_frame(NONE, key),
            "{key:?} は消費されない"
        );
        assert!(**fixture.session().document() == *before, "{key:?}");
        assert_eq!(fixture.history(), history, "{key:?}");
    }
}

// ---- Review Focus 5: 無音の音符も選ぶ・動かす・分割する・結合する ----

#[test]
fn sm_a_muted_note_can_be_split_merged_and_moved() {
    // 分割: 無音の識別子 1 を分割すると、2 つとも無音のまま
    let mut fixture = Fixture::scene("sm-muted-split");
    fixture.mute_directly(&[1]);
    fixture.hover(at(&fixture, 125.4, BODY_Y));
    fixture.press_key_in_one_frame(NONE, Key::S);
    assert_eq!(fixture.note_ids(), [1, 100, 2, 3]);
    assert_eq!(fixture.muted_ids(), [1, 100]);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 100]));

    // 結合: 無音の識別子 1 と、識別子 2 を結合すると、先頭 (無音) の値を引き継ぐ
    let mut fixture = Fixture::scene("sm-muted-merge");
    fixture.mute_directly(&[1]);
    fixture.select(&[1, 2]);
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert_eq!(fixture.note_ids(), [1, 3]);
    assert_eq!(fixture.muted_ids(), [1]);
    assert_eq!(fixture.src_of(1), (48000, 96000));

    // 動かす: 矢印キーで中心音高を動かせる (6000 から次の半音 6100)
    let mut fixture = Fixture::scene("sm-muted-move");
    fixture.mute_directly(&[1]);
    fixture.select(&[1]);
    let history = fixture.history();
    fixture.press_key_in_one_frame(NONE, Key::ArrowUp);
    assert_eq!(fixture.note(1).center.manual, Some(vox_core::Cents(6100.0)));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.muted_ids(), [1]);

    // 選ぶ: クリックで選べる
    let mut fixture = Fixture::scene("sm-muted-select");
    fixture.mute_directly(&[1]);
    fixture.click_with(at(&fixture, 125.4, BODY_Y), NONE);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
}

// ---- SM3・SM6・SM7・SM8: 音符のメニューの項目 ----
//
// 右クリックは、押して離す 2 つのフレームで送り、メニューの寸法を測るフレームを `run` で落ち着かせる (pitch_move.rs の PM8 と
// 同じ)。 右クリックした音符が選ばれていなければ、選択がその音符だけになる。 項目の並びは feature doc f052 の
// `### 右クリックメニュー` のとおり。

const SPLIT_LABEL: &str = "ここで分割";
const MERGE_LABEL: &str = "結合";
const RESET_LABEL: &str = "音高を元に戻す";
const CLEAR_CURVES_LABEL: &str = "描いたカーブを消す";
const MUTE_LABEL: &str = "無音にする";
const UNMUTE_LABEL: &str = "無音を解除";

impl Fixture {
    /// `pos` を右クリックして (押して離す)、落ち着くまで描く。
    pub(super) fn open_note_menu_at(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, true)]);
        self.frame_with(vec![pointer_moved(pos), secondary_button(pos, false)]);
        self.harness.run();
        assert!(self.any_popup_open(), "音符のメニューが開いている");
    }

    /// 開いている音符のメニューの項目 `label` を押して、落ち着くまで描く。
    pub(super) fn press_note_menu_item(&mut self, label: &str) {
        let item = self.menu_item(label);
        assert!(item.is_some(), "「{label}」の項目がある");
        if let Some(item) = item {
            item.click();
        }
        self.harness.run();
    }
}

#[test]
fn sm_note_menu_lists_the_f053_items_in_the_documented_order() {
    let mut fixture = Fixture::scene("sm-menu-order");
    fixture.select(&[1, 2]);
    fixture.open_note_menu_at(at(&fixture, 125.4, BODY_Y));
    assert_eq!(
        fixture.popup_labels(),
        [
            SPLIT_LABEL,
            MERGE_LABEL,
            RESET_LABEL,
            CLEAR_CURVES_LABEL,
            MUTE_LABEL,
            UNMUTE_LABEL
        ]
    );
    assert_eq!(
        fixture.popup_separators(),
        [
            (MERGE_LABEL.to_string(), RESET_LABEL.to_string()),
            (CLEAR_CURVES_LABEL.to_string(), MUTE_LABEL.to_string()),
        ]
    );
}

#[test]
fn sm3_split_here_splits_at_the_menu_position() {
    // x 125.4 = 1.254 秒 = 元音源 60192。 最も近い境は 60240 (S と同じ)
    let mut fixture = Fixture::scene("sm3-split-here");
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.4, BODY_Y));
    assert!(!fixture.item_disabled(SPLIT_LABEL), "分割できる位置は有効");
    fixture.press_note_menu_item(SPLIT_LABEL);

    assert_eq!(fixture.note_ids(), [1, 100, 2, 3]);
    assert_eq!(fixture.src_of(1), (48000, 60240));
    assert_eq!(fixture.src_of(100), (60240, 72000));
    assert_eq!(fixture.src_of(2), (72000, 96000));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 100]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
    assert!(!fixture.any_popup_open(), "押したらメニューが閉じる");

    // S と同じ結果
    let mut by_key = Fixture::scene("sm3-split-here-key");
    by_key.hover(at(&by_key, 125.4, BODY_Y));
    by_key.press_key_in_one_frame(NONE, Key::S);
    assert_eq!(fixture.notes(), by_key.notes());
    assert_eq!(fixture.selected_note_ids(), by_key.selected_note_ids());
    assert_eq!(fixture.anchor(), by_key.anchor());
}

#[test]
fn sm3_split_here_is_disabled_where_it_rounds_to_an_edge() {
    // 左の端 (x 100.1 = 48048 は最も近い境 48000 が音符の開始と同じ)、右の端 (x 149.9 = 71952 は 72000 が音符の終わりと同じ)
    for x in [100.1, 149.9] {
        let mut fixture = Fixture::scene("sm3-edge");
        let before = Arc::clone(fixture.session().document());
        let history = fixture.history();
        fixture.open_note_menu_at(at(&fixture, x, BODY_Y));
        assert!(fixture.item_disabled(SPLIT_LABEL), "x {x}");
        fixture.press_note_menu_item(SPLIT_LABEL);
        assert!(**fixture.session().document() == *before, "x {x}");
        assert_eq!(fixture.history(), history, "x {x}");
    }
    // 端から 1 つ内側の境に丸まる位置は有効。 x 100.7 = 48336 は、48240 が最も近い。 x 149.3 = 71664 は、71760 が最も近い
    // (71520 は 144、71760 は 96 離れる)
    for x in [100.7, 149.3] {
        let mut fixture = Fixture::scene("sm3-inside");
        fixture.open_note_menu_at(at(&fixture, x, BODY_Y));
        assert!(!fixture.item_disabled(SPLIT_LABEL), "x {x}");
    }
}

#[test]
fn sm3_split_here_uses_the_position_decided_when_the_menu_opened_after_a_horizontal_scroll() {
    // 先に 200 px/秒に拡大する (Ctrl+ホイール。 x = 0 の時刻 0 秒が固定点で、表示開始時刻は 0 秒のまま。 全体が表示幅に
    // 収まっていると、横にスクロールできない)。 音符 1 は x 200〜300 になる。 x 250.6 = 1.253 秒 = 60144 で、最も近い境は
    // 60240 (96 離れる。 60000 は 144)。 メニューを開いたあと、ポップアップの外 (空いた場所) で Shift+ホイールを回して
    // 時間の軸を動かす。 押すと、開いた時点の位置 (60240) で分かれる
    let mut fixture = Fixture::scene("sm3-scroll-x");
    let history = fixture.history();
    fixture.hover(at(&fixture, 0.0, 150.0));
    // 奥へ 4 段 = 2 倍 (1 段は 2^(1/4) 倍)
    fixture.lines(-4.0, CTRL);
    assert_eq!(fixture.app().viewport().pixels_per_second, 200.0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
    fixture.open_note_menu_at(at(&fixture, 250.6, BODY_Y));
    fixture.hover(at(&fixture, 500.0, 150.0));
    fixture.lines(1.0, SHIFT);
    assert!(
        fixture.app().viewport().start_sec > Seconds(0.0),
        "時間の軸が動いた"
    );
    assert!(fixture.any_popup_open(), "メニューは開いたまま");

    assert!(!fixture.item_disabled(SPLIT_LABEL));
    fixture.press_note_menu_item(SPLIT_LABEL);
    assert_eq!(fixture.note_ids(), [1, 100, 2, 3]);
    assert_eq!(fixture.src_of(1), (48000, 60240));
    assert_eq!(fixture.src_of(100), (60240, 72000));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.selected_note_ids(), ids(&[1, 100]));
}

#[test]
fn sm3_split_here_uses_the_position_decided_when_the_menu_opened_after_a_vertical_scroll() {
    // 縦にスクロールすると、開いた位置の下に音符がなくなる。 それでも、開いた時点の音符・位置で分かれる
    let mut fixture = Fixture::scene("sm3-scroll-y");
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.4, BODY_Y));
    let scroll = fixture.app().vocal_editor().axis.scroll_px();
    fixture.hover(at(&fixture, 500.0, 150.0));
    fixture.lines(1.0, NONE);
    assert_eq!(
        fixture.app().vocal_editor().axis.scroll_px(),
        scroll + 40.0,
        "音高の軸が動いた"
    );
    assert!(fixture.any_popup_open(), "メニューは開いたまま");

    assert!(!fixture.item_disabled(SPLIT_LABEL));
    fixture.press_note_menu_item(SPLIT_LABEL);
    assert_eq!(fixture.note_ids(), [1, 100, 2, 3]);
    assert_eq!(fixture.src_of(1), (48000, 60240));
    assert_eq!(fixture.src_of(100), (60240, 72000));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn sm3_split_here_after_reopening_the_menu_on_another_note_splits_at_the_new_position() {
    // 開いたまま別の音符 (識別子 3、x 325 = 3.25 秒 = 156000) を右クリックすると、そこで開き直す。 押すと新しい位置で分かれる
    let mut fixture = Fixture::scene("sm3-reopen");
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.4, BODY_Y));
    fixture.open_note_menu_at(at(&fixture, 325.0, 22.5));
    fixture.press_note_menu_item(SPLIT_LABEL);
    assert_eq!(fixture.note_ids(), [1, 2, 3, 100]);
    assert_eq!(fixture.src_of(1), (48000, 72000), "最初の音符は分かれない");
    assert_eq!(fixture.src_of(3), (144_000, 156_000));
    assert_eq!(fixture.src_of(100), (156_000, 168_000));
    assert_eq!(fixture.history(), history + 1);
}

#[test]
fn sm6_merge_item_is_enabled_only_for_a_mergeable_selection() {
    // (選ぶ音符, 結合が有効か)。 1 と 2 は接する。 3 は別のフレーズで、間に音符のない 2 と 3 は 48000 フレーム離れる
    for (selection, enabled) in [
        (vec![1, 2], true),
        (vec![1], false),
        (vec![1, 3], false),
        (vec![2, 3], false),
    ] {
        let mut fixture = Fixture::scene("sm6-item");
        fixture.select(&selection);
        // 選んだ音符のうち、音符 1 か 2 の上を右クリックする (選択を保つ)
        let x = if selection.contains(&1) { 125.0 } else { 175.0 };
        fixture.open_note_menu_at(at(&fixture, x, BODY_Y));
        assert_eq!(
            fixture.selected_note_ids(),
            selection.iter().map(|id| NoteId(*id)).collect(),
            "{selection:?}: 選択は変わらない"
        );
        assert_eq!(
            !fixture.item_disabled(MERGE_LABEL),
            enabled,
            "{selection:?}"
        );
    }
}

#[test]
fn sm6_merge_item_merges_and_pushes_one_step() {
    let mut fixture = Fixture::scene("sm6-item-click");
    fixture.select(&[1, 2]);
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    fixture.press_note_menu_item(MERGE_LABEL);
    assert_eq!(fixture.note_ids(), [1, 3]);
    assert_eq!(fixture.src_of(1), (48000, 96000));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.selected_note_ids(), ids(&[1]));
    assert_eq!(fixture.anchor(), Some(NoteId(1)));
}

#[test]
fn sm6_merge_item_with_a_one_frame_gap_is_disabled() {
    // 識別子 2 を 1 フレーム (240) ずらして、識別子 1 との間を 1 フレームにする
    let mut gapped = n2();
    gapped.src.start.0 += 240;
    let mut fixture = Fixture::scene_with("sm6-gap", vec![vec![n1(), gapped]]);
    fixture.select(&[1, 2]);
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(fixture.item_disabled(MERGE_LABEL));
}

#[test]
fn sm7_mute_item_is_enabled_only_when_a_selected_note_is_not_muted() {
    // 選んだ音符のうち無音でないものが 0 個 (1 だけが無音で、1 だけを選ぶ): 無効
    let mut fixture = Fixture::scene("sm7-item-0");
    fixture.mute_directly(&[1]);
    fixture.select(&[1]);
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(fixture.item_disabled(MUTE_LABEL), "0 個のとき無効");

    // 1 個 (1 は無音、2 は無音でない): 有効
    let mut fixture = Fixture::scene("sm7-item-1");
    fixture.mute_directly(&[1]);
    fixture.select(&[1, 2]);
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(!fixture.item_disabled(MUTE_LABEL), "1 個のとき有効");
}

#[test]
fn sm7_mute_item_mutes_the_selected_notes_and_pushes_one_step() {
    let mut fixture = Fixture::scene("sm7-item-click");
    fixture.mute_directly(&[1]);
    fixture.select(&[1, 2]);
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    fixture.press_note_menu_item(MUTE_LABEL);
    assert_eq!(fixture.muted_ids(), [1, 2]);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(
        fixture.selected_note_ids(),
        ids(&[1, 2]),
        "選択は変わらない"
    );
}

#[test]
fn sm8_unmute_item_clears_mute_and_pushes_one_step() {
    let mut fixture = Fixture::scene("sm8-unmute");
    fixture.mute_directly(&[1, 2, 3]);
    fixture.select(&[1, 2]);
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(!fixture.item_disabled(UNMUTE_LABEL));
    fixture.press_note_menu_item(UNMUTE_LABEL);
    assert_eq!(fixture.muted_ids(), [3], "選んでいない 3 は無音のまま");
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(
        fixture.selected_note_ids(),
        ids(&[1, 2]),
        "選択は変わらない"
    );

    // 1 回の Undo で戻る
    fixture.session_mut().undo();
    fixture.harness.run();
    assert_eq!(fixture.muted_ids(), [1, 2, 3]);
}

#[test]
fn sm8_unmute_item_is_disabled_when_none_is_muted() {
    // 選んだ音符のうち無音のものが 0 個 (3 だけが無音で、選んでいない): 無効
    let mut fixture = Fixture::scene("sm8-item-0");
    fixture.mute_directly(&[3]);
    fixture.select(&[1, 2]);
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(fixture.item_disabled(UNMUTE_LABEL), "0 個のとき無効");
    fixture.press_note_menu_item(UNMUTE_LABEL);
    assert_eq!(fixture.history(), history, "無効の項目は何もしない");

    // 1 個 (2 だけが無音): 有効
    let mut fixture = Fixture::scene("sm8-item-1");
    fixture.mute_directly(&[2]);
    fixture.select(&[1, 2]);
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(!fixture.item_disabled(UNMUTE_LABEL), "1 個のとき有効");
}

#[test]
fn sm6_a_disabled_merge_item_does_nothing() {
    let mut fixture = Fixture::scene("sm6-disabled-click");
    fixture.select(&[1]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(fixture.item_disabled(MERGE_LABEL));
    fixture.press_note_menu_item(MERGE_LABEL);
    assert!(**fixture.session().document() == *before);
    assert_eq!(fixture.history(), history);
}

#[test]
fn sm7_a_disabled_mute_item_does_nothing() {
    let mut fixture = Fixture::scene("sm7-disabled-click");
    fixture.mute_directly(&[1]);
    fixture.select(&[1]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(fixture.item_disabled(MUTE_LABEL));
    fixture.press_note_menu_item(MUTE_LABEL);
    assert!(**fixture.session().document() == *before);
    assert_eq!(fixture.history(), history);
}
