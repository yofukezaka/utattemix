//! f053 (音符の分割・結合・無音化) の画面の操作のテスト (feature doc の `### 分割の操作`・`### 結合の操作`・
//! `### 無音化の操作`、検証項目 SM2・SM6・SM7・SM11 と、実装計画の Review Focus 1・2・5)。 開始位置か長さを変えた音符の
//! 分割・結合 (`docs/superpowers/specs/2026-12-22-f120-timed-split-merge.md` の検証項目 M6〜M9) のテストは、末尾にある。
//!
//! 期待値は feature doc の literal。 場面は `app_tests/vocal_editor.rs` の共通の場面 (48000 Hz、拡大率 100 px/秒、
//! 解析のフレームのホップ 240) に、接する音符を足したもの。 音符は 3 つで、位置は右の領域の左上から測った px で書く。
//! - 識別子 1: 元音源 [48000, 72000) (x 100〜150)、中心 6000 セント (y 33.5〜49.5)。 識別子 2 と同じフレーズ
//! - 識別子 2: 元音源 [72000, 96000) (x 150〜200)、中心 6000 セント。 識別子 1 に接する
//! - 識別子 3: 元音源 [144000, 168000) (x 300〜350)、中心 6100 セント (y 14.5〜30.5)。 別のフレーズ

use egui::{Event, Key};
use vox_core::{AnalysisFrames, Cents, Command, FrameClass, Note, NoteId, VocalAnalysis};
use vox_testkit::wav_pcm16;

use super::note_selection::{at, ids};
use super::time_map_view::{bodies, moved, quantized, scene, voiced_at};
use super::timing_drag::{R2, R3, hand, timed, voiced};
use super::timing_menu::quantize_of;
use super::timing_nudge::rows_below_name;
use super::vocal_editor::{RATE, SCROLL_NOTCHES, note, note_fill};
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
fn sm2_s_splits_a_note_with_a_manual_timing_where_the_edges_are_kept() {
    // 開始位置・長さを手で変えた音符 (`timing.manual`) は、端の聞こえる位置を保てる位置なら分割できる。 2 つとも
    // 手で決めた音符になる。 x 125.4 は最も近い境 60240 で分ける
    let mut manual = n1();
    manual.timing.manual = Some(manual.timing.base);
    let mut fixture = Fixture::scene_with("sm2-manual", vec![vec![manual, n2()], vec![n3()]]);
    let history = fixture.history();
    fixture.hover(at(&fixture, 125.4, BODY_Y));
    fixture.press_key_in_one_frame(NONE, Key::S);
    assert_eq!(fixture.note_ids(), [1, 100, 2, 3]);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.manual_timing_of(1), Some((48000, 12240)));
    assert_eq!(fixture.manual_timing_of(100), Some((60240, 11760)));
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
// 同じ)。 右クリックした音符が選ばれていなければ、選択がその音符だけになる。 項目の並びは feature doc
// `2026-12-22-f122-timing-keys-and-menu.md` の `### 音符のメニュー` のとおり。

const SPLIT_LABEL: &str = "ここで分割";
const MERGE_LABEL: &str = "結合";
const SELECT_CONNECTED_LABEL: &str = "後ろのつながった音符も選ぶ";
const RESET_LABEL: &str = "音高を元に戻す";
const RESET_TIMING_LABEL: &str = "タイミングを元に戻す";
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
            SELECT_CONNECTED_LABEL,
            RESET_LABEL,
            RESET_TIMING_LABEL,
            CLEAR_CURVES_LABEL,
            MUTE_LABEL,
            UNMUTE_LABEL
        ]
    );
    assert_eq!(
        fixture.popup_separators(),
        [
            (MERGE_LABEL.to_string(), SELECT_CONNECTED_LABEL.to_string()),
            (SELECT_CONNECTED_LABEL.to_string(), RESET_LABEL.to_string()),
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

// ---- f120 (M6〜M9): 開始位置か長さを変えた音符の分割・結合 ----
//
// 場面は、音符の範囲がすべて有声の解析のフレームを使う。 識別子 1 は元音源 [48000, 72000) を +4800 (10 px) 動かして
// x 110〜160 に置く (`timing.manual` = (52800, 24000))。 画面の位置 x の出力時刻は 480x で、識別子 1 の中の元音源時刻は
// 480x − 4800。

fn moved_n1() -> Note {
    moved(n1(), 52800, 24000)
}

/// 音符 1・2・3 の範囲が有声の解析のフレーム (ホップ 240 のフレーム 200〜400 と 600〜700)。
fn timed_frames() -> AnalysisFrames {
    voiced_at(&[(200, 400), (600, 700)])
}

/// `phrases` と `timed_frames` の場面。
fn timed_scene(label: &str, phrases: Vec<Vec<Note>>) -> Fixture {
    let mut fixture = Fixture::vocal_fixture_without_analysis(label);
    let notes = phrases.iter().flatten().cloned().collect();
    fixture.install_analysis(notes, Some(timed_frames()));
    fixture.install_phrases(phrases);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

impl Fixture {
    /// 音符 `id` の手で決めた値 (開始, 長さ)。
    fn manual_timing_of(&self, id: u64) -> Option<(i64, u64)> {
        self.note(id)
            .timing
            .manual
            .map(|span| (span.start.0, span.len.0))
    }

    /// 表示対象の時間マップが置いた音符の (開始, 長さ)。 聞こえる位置。
    fn placed(&self) -> Vec<(i64, u64)> {
        let map = self.session().time_map(self.track_id(0));
        assert!(map.is_some(), "時間マップがある");
        map.map(|map| {
            map.notes()
                .iter()
                .map(|note| (note.span.start.0, note.span.len.0))
                .collect()
        })
        .unwrap_or_default()
    }

    /// 音符の本体の (左端, 右端) の列 (右の領域の左端からの px。 左から)。
    fn body_spans(&self) -> Vec<(i32, i32)> {
        bodies(self, note_fill())
            .iter()
            .map(|rect| (rect.left().round() as i32, rect.right().round() as i32))
            .collect()
    }
}

#[test]
fn m6_s_splits_a_moved_note_where_it_is_seen() {
    // x 135 = 出力時刻 64800 = 識別子 1 の中の元音源時刻 60000
    let split_by_s: fn(&mut Fixture) = |fixture| {
        fixture.hover(at(fixture, 135.0, BODY_Y));
        fixture.press_key_in_one_frame(NONE, Key::S);
    };
    let split_here: fn(&mut Fixture) = |fixture| {
        fixture.open_note_menu_at(at(fixture, 135.0, BODY_Y));
        assert!(!fixture.item_disabled(SPLIT_LABEL));
        fixture.press_note_menu_item(SPLIT_LABEL);
    };
    for (name, split) in [("s", split_by_s), ("menu", split_here)] {
        let mut fixture = timed_scene("m6-moved", vec![vec![moved_n1()], vec![n3()]]);
        assert_eq!(fixture.body_spans(), [(110, 160), (300, 350)], "{name}");
        let history = fixture.history();
        split(&mut fixture);

        assert_eq!(fixture.note_ids(), [1, 100, 3], "{name}");
        assert_eq!(fixture.src_of(1), (48000, 60000), "{name}");
        assert_eq!(fixture.src_of(100), (60000, 72000), "{name}");
        assert_eq!(fixture.manual_timing_of(1), Some((52800, 12000)), "{name}");
        assert_eq!(
            fixture.manual_timing_of(100),
            Some((64800, 12000)),
            "{name}"
        );
        // もとの音符の始まりと終わり、ほかの音符の端は変わらない
        assert_eq!(
            fixture.placed(),
            [(52800, 12000), (64800, 12000), (144_000, 24000)],
            "{name}"
        );
        assert_eq!(
            fixture.body_spans(),
            [(110, 135), (135, 160), (300, 350)],
            "{name}"
        );
        assert_eq!(fixture.history(), history + 1, "{name}");
        assert_eq!(fixture.selected_note_ids(), ids(&[1, 100]), "{name}");
        assert_eq!(fixture.anchor(), Some(NoteId(1)), "{name}");
    }
}

#[test]
fn m6_s_does_nothing_where_the_edges_cannot_be_kept() {
    // 識別子 1 を、長さ 24000 から 13200 に縮めて 52800 に置く (x 110〜137.5)。 出だし 2400 は伸び縮みせず、残りの
    // 21600 が半分の 10800 になる。 分けてできる音符は、最短の長さ (100 ms = 4800 と、元の長さの小さい方) を持つ。
    // そのため、分割できる位置 (識別子 1 の始まりからの長さ) は、出だしの中 (2400 まで) と、7200〜14400 である
    let phrases = || vec![vec![moved(n1(), 52800, 13200)], vec![n3()]];
    // 範囲の 1 つ外の境。 x 115.25 = 2640、x 119.75 = 6960、x 127.75 = 14640
    for x in [115.25, 119.75, 127.75] {
        let mut fixture = timed_scene("m6-outside", phrases());
        let before = Arc::clone(fixture.session().document());
        let history = fixture.history();
        fixture.hover(at(&fixture, x, BODY_Y));
        fixture.press_key_in_one_frame(NONE, Key::S);
        assert!(**fixture.session().document() == *before, "x {x}");
        assert_eq!(fixture.history(), history, "x {x}");

        fixture.open_note_menu_at(at(&fixture, x, BODY_Y));
        assert!(fixture.item_disabled(SPLIT_LABEL), "x {x}");
        fixture.press_note_menu_item(SPLIT_LABEL);
        assert!(**fixture.session().document() == *before, "x {x}");
        assert_eq!(fixture.history(), history, "x {x}");
    }
    // 範囲の端。 (x, 分ける元音源時刻, 前の音符の聞こえる長さ)
    for (x, boundary, front) in [
        (115.0, 50400, 2400),
        (120.0, 55200, 4800),
        (127.5, 62400, 8400),
    ] {
        let mut fixture = timed_scene("m6-end", phrases());
        fixture.hover(at(&fixture, x, BODY_Y));
        fixture.press_key_in_one_frame(NONE, Key::S);
        assert_eq!(fixture.note_ids(), [1, 100, 3], "x {x}");
        assert_eq!(fixture.src_of(1), (48000, boundary), "x {x}");
        assert_eq!(
            fixture.placed(),
            [
                (52800, front),
                (52800 + front as i64, 13200 - front),
                (144_000, 24000)
            ],
            "x {x}"
        );
    }
}

/// J、「編集」メニューの「音符を結合」、音符のメニューの「結合」の 3 つの結合の操作。 音符のメニューは `x` を
/// 右クリックして開く。
const MERGE_OPERATIONS: [&str; 3] = ["J", "音符を結合", "結合"];

impl Fixture {
    /// 結合の操作 `name` (`MERGE_OPERATIONS` の 1 つ) を行う。
    fn merge_by(&mut self, name: &str, x: f32) {
        match name {
            "J" => {
                self.press_key_in_one_frame(NONE, Key::J);
            }
            "音符を結合" => self.edit_menu("音符を結合"),
            _ => {
                self.open_note_menu_at(at(self, x, BODY_Y));
                self.press_note_menu_item(MERGE_LABEL);
            }
        }
    }
}

#[test]
fn m7_j_and_both_menus_merge_a_run_with_a_moved_note() {
    // 識別子 1 を動かすと、接する識別子 2 の始まりが 76800 に付いてくる。 まとめた音符は、聞こえる位置の
    // 52800〜96000 を値として持つ
    for name in MERGE_OPERATIONS {
        let mut fixture = timed_scene("m7-merge", vec![vec![moved_n1(), n2()], vec![n3()]]);
        assert_eq!(
            fixture.placed(),
            [(52800, 24000), (76800, 19200), (144_000, 24000)]
        );
        fixture.select(&[1, 2]);
        let history = fixture.history();
        fixture.merge_by(name, 135.0);
        assert_eq!(fixture.note_ids(), [1, 3], "{name}");
        assert_eq!(fixture.src_of(1), (48000, 96000), "{name}");
        assert_eq!(fixture.manual_timing_of(1), Some((52800, 43200)), "{name}");
        assert_eq!(
            fixture.placed(),
            [(52800, 43200), (144_000, 24000)],
            "{name}"
        );
        assert_eq!(fixture.history(), history + 1, "{name}");
        assert_eq!(fixture.selected_note_ids(), ids(&[1]), "{name}");
        assert_eq!(fixture.anchor(), Some(NoteId(1)), "{name}");
    }
}

/// 48000 Hz で、曲の長さが `len` フレームの場面。 `notes` は 1 つのフレーズ。 解析のフレームはホップ 48 で、音符の
/// 元音源の範囲が有声。
fn short_scene(label: &str, len: usize, notes: Vec<Note>) -> Fixture {
    let class: Vec<FrameClass> = (0..len as u64 / 48)
        .map(|frame| {
            let at = frame * 48;
            let in_note = notes
                .iter()
                .any(|note| note.src.start.0 <= at && at < note.src.end.0);
            if in_note {
                FrameClass::Voiced
            } else {
                FrameClass::Silence
            }
        })
        .collect();
    let voiced = |class: &FrameClass| *class == FrameClass::Voiced;
    let frames = AnalysisFrames::new(
        RATE,
        48,
        1,
        class
            .iter()
            .map(|class| voiced(class).then_some(Cents(6000.0)))
            .collect(),
        vec![None; class.len()],
        vec![0.5; class.len()],
        class
            .iter()
            .map(|class| if voiced(class) { -20.0 } else { -60.0 })
            .collect(),
        class,
    )
    .expect("列の長さがそろっている");
    let mut fixture = Fixture::new(label);
    fixture.load_wav("cover.wav", RATE, len);
    fixture.set_lower_height_for_scene();
    fixture.calibrate_default(Some(1000.0));
    fixture.install_analysis(notes.clone(), Some(frames));
    fixture.install_phrases(vec![notes]);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

/// 仕様の「結合できない配置」の例 (1000 Hz、曲の長さ 530) を、48000 Hz の 48 倍の値にした場面。 時間マップの数値は
/// ミリ秒で決まるので、位置は 48 倍になる。 音符は (12480, 17280)、(17280, 19200、値 (`middle`, 1920))、
/// (19200, 25440、値 (23040, 4800)) で、3 つ目は終わりの間が 0 の最後の音符。
fn unmergeable_scene(label: &str, middle: i64) -> Fixture {
    let notes = vec![
        note(1, 12480, 4800, 6000.0, 1.0),
        moved(note(2, 17280, 1920, 6000.0, 1.0), middle, 1920),
        moved(note(3, 19200, 6240, 6000.0, 1.0), 23040, 4800),
    ];
    short_scene(label, 25440, notes)
}

/// 遠ざかる音符 R (3 つ目) が、まとめる列 (1・2) から離れている場面。 1000 Hz の (310, 510)、(510, 550)、
/// (610, 711、値 (410, 151)) を 48 倍にしたもの。 `valued` が偽なら R は値を持たない。 `attached` なら、R に伸ばせない
/// 4 つ目 (711, 751) がくっつき、R は 2 つ目の列の先頭にもなれる。
fn apart_scene(label: &str, valued: bool, attached: bool) -> Fixture {
    let third = note(3, 29280, 4848, 6000.0, 1.0);
    let mut notes = vec![
        note(1, 14880, 9600, 6000.0, 1.0),
        note(2, 24480, 1920, 6000.0, 1.0),
        if valued {
            moved(third, 19680, 7248)
        } else {
            third
        },
    ];
    let mut len = 34128;
    if attached {
        notes.push(note(4, 34128, 1920, 6000.0, 1.0));
        len = 36048;
    }
    short_scene(label, len, notes)
}

impl Fixture {
    /// 結合の操作 `name` (`MERGE_OPERATIONS` の 1 つ) ができないことを確かめる。 J は何もせず、メニューの項目は
    /// 選べない。 どれも版と履歴が変わらない。 音符のメニューは `x` を右クリックして開く。
    #[track_caller]
    fn assert_merge_is_not_offered(&mut self, name: &str, x: f32, context: &str) {
        let before = Arc::clone(self.session().document());
        let history = self.history();
        match name {
            "J" => {
                self.press_key_in_one_frame(NONE, Key::J);
            }
            "音符を結合" => assert!(self.edit_item_is_disabled(name), "{context}"),
            _ => {
                self.open_note_menu_at(at(self, x, BODY_Y));
                assert!(self.item_disabled(MERGE_LABEL), "{context}");
                self.press_note_menu_item(MERGE_LABEL);
            }
        }
        assert!(**self.session().document() == *before, "{context} {name}");
        assert_eq!(self.history(), history, "{context} {name}");
    }
}

#[test]
fn m7_a_merge_that_would_push_a_note_behind_off_its_value_is_not_offered() {
    // 3 つ目は値の 23040 に置けず、もとの開始 19200 に近い位置にいる。 結合で場所が空くと 19200 まで戻り、値から
    // 遠ざかるので、結合できない。 2 つ目の値の開始が 36480 (仕様の例) のときは大きく、17281 のときは 1 フレーム
    // 遠ざかる
    for middle in [36480, 17281] {
        for name in MERGE_OPERATIONS {
            let mut fixture = unmergeable_scene("m7-unmergeable", middle);
            fixture.select(&[1, 2]);
            fixture.assert_merge_is_not_offered(name, 30.0, &middle.to_string());
        }
    }
    // 2 つ目の値の開始が 17280 なら 3 つ目は動かない (遠ざかる量が 0) ので、3 つの操作のどれでも結合できる
    for name in MERGE_OPERATIONS {
        let mut fixture = unmergeable_scene("m7-mergeable", 17280);
        assert_eq!(
            fixture.placed(),
            [(12480, 4800), (17280, 1920), (19200, 6240)]
        );
        fixture.select(&[1, 2]);
        fixture.merge_by(name, 30.0);
        assert_eq!(fixture.note_ids(), [1, 3], "{name}");
        assert_eq!(fixture.placed(), [(12480, 6720), (19200, 6240)], "{name}");
    }
}

#[test]
fn m7_a_merge_is_not_offered_when_the_leaving_note_is_selected_too() {
    // R (3 つ目) を選んでいても、結合できない。 (R に音符がくっつくか, 選ぶ音符)。
    // 前の場面の R はどの列にも入らず、後ろの場面の R は 4 つ目との列の先頭である
    let cases: [(bool, &[u64]); 2] = [(false, &[1, 2, 3]), (true, &[1, 2, 3, 4])];
    for (attached, selected) in cases {
        for name in MERGE_OPERATIONS {
            let context = format!("{selected:?}");
            let mut fixture = apart_scene("m7-selected", true, attached);
            let mut expected = vec![(14880, 9600), (24480, 1920), (26880, 7248)];
            if attached {
                expected.push((34128, 1920));
            }
            assert_eq!(fixture.placed(), expected, "{context}");
            fixture.select(selected);
            fixture.assert_merge_is_not_offered(name, 40.0, &context);

            // 同じ選択で、R の値がなければ結合できる
            let mut fixture = apart_scene("m7-selected-plain", false, attached);
            fixture.select(selected);
            fixture.merge_by(name, 40.0);
            assert_eq!(fixture.note_ids(), [1, 3], "{context} {name}");
        }
    }
}

#[test]
fn m8_undo_and_redo_restore_the_values_of_a_split_and_a_merge() {
    type Operation = fn(&mut Fixture);
    let split: Operation = |fixture| {
        fixture.hover(at(fixture, 135.0, BODY_Y));
        fixture.press_key_in_one_frame(NONE, Key::S);
    };
    let merge: Operation = |fixture| {
        fixture.select(&[1, 2]);
        fixture.press_key_in_one_frame(NONE, Key::J);
    };
    for (name, operation) in [("split", split), ("merge", merge)] {
        let mut fixture = timed_scene("m8-undo", vec![vec![moved_n1(), n2()], vec![n3()]]);
        let before = Arc::clone(fixture.session().document());
        let placed_before = fixture.placed();
        operation(&mut fixture);
        let after = Arc::clone(fixture.session().document());
        let placed_after = fixture.placed();
        assert!(*after != *before, "{name}: 操作で版が変わる");

        assert!(!fixture.press_key_in_one_frame(CTRL, Key::Z));
        assert!(**fixture.session().document() == *before, "{name}: Undo");
        assert_eq!(fixture.placed(), placed_before, "{name}: Undo");
        assert!(!fixture.press_key_in_one_frame(CTRL, Key::Y));
        assert!(**fixture.session().document() == *after, "{name}: Redo");
        assert_eq!(fixture.placed(), placed_after, "{name}: Redo");
    }
}

/// 解析のフレームの値を持たないハッシュを指すトラックの場面。 音符は識別子 1・2 と `third`。
fn frameless_scene(label: &str, third: Note) -> Fixture {
    let mut fixture = Fixture::vocal_fixture_without_analysis(label);
    fixture.install_analysis(vec![n1(), n2(), third.clone()], None);
    fixture.install_phrases(vec![vec![n1(), n2()], vec![third]]);
    fixture.scroll_vocal_to(SCROLL_NOTCHES);
    fixture
}

#[test]
fn m9_without_the_analysis_frames_a_track_with_a_moved_note_cannot_split_or_merge() {
    // 識別子 1・2 は接し、手で決めた値を持つのは識別子 3 だけ
    let mut fixture = frameless_scene("m9-moved", moved(n3(), 148_800, 24000));
    fixture.select(&[1, 2]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    assert!(fixture.edit_item_is_disabled("音符を結合"));
    fixture.press_key_in_one_frame(NONE, Key::J);
    fixture.hover(at(&fixture, 125.4, BODY_Y));
    fixture.press_key_in_one_frame(NONE, Key::S);
    fixture.open_note_menu_at(at(&fixture, 125.4, BODY_Y));
    assert!(fixture.item_disabled(SPLIT_LABEL));
    assert!(fixture.item_disabled(MERGE_LABEL));
    assert!(**fixture.session().document() == *before);
    assert_eq!(fixture.history(), history);

    // 手で決めた音符がなければ、結合は解析のフレームの値がなくても使え、値を書かない
    let mut fixture = frameless_scene("m9-plain", n3());
    fixture.select(&[1, 2]);
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert_eq!(fixture.note_ids(), [1, 3]);
    assert_eq!(fixture.src_of(1), (48000, 96000));
    assert_eq!(fixture.manual_timing_of(1), None);
}

#[test]
fn the_plan_is_kept_while_nothing_changes() {
    let mut fixture = timed_scene("plan-kept", vec![vec![moved_n1(), n2()], vec![n3()]]);
    fixture.select(&[1, 2]);
    assert_eq!(fixture.app().plan_builds(), (0, 0));
    fixture.open_note_menu_at(at(&fixture, 135.0, BODY_Y));
    fixture.harness.run_steps(5);
    assert_eq!(
        fixture.app().plan_builds(),
        (1, 1),
        "開いている間は作り直さない"
    );

    // 版が変わると作り直す
    fixture.mute_directly(&[3]);
    fixture.harness.run_steps(5);
    assert_eq!(fixture.app().plan_builds(), (2, 2));
    assert!(!fixture.item_disabled(MERGE_LABEL));

    // 元に戻して版が戻っても、覚えていた計画 (直前の版のもの) は使わない
    assert!(fixture.session_mut().undo());
    fixture.harness.run_steps(5);
    assert_eq!(fixture.app().plan_builds(), (3, 3));

    // 選んでいる音符が変わると、結合の計画だけを作り直す
    fixture.select(&[1, 2, 3]);
    fixture.harness.run_steps(5);
    assert_eq!(fixture.app().plan_builds(), (3, 4));
}

#[test]
fn a_plan_is_made_again_when_the_analysis_frames_arrive() {
    // 解析のフレームの値は、内容からハッシュが決まる。 別のセッションでハッシュを求め、値がまだないハッシュを指す版を作る
    let arriving = || voiced_at(&[(200, 400), (600, 720)]);
    let hash = Fixture::new("plan-frames-hash")
        .session_mut()
        .insert_analysis_frames(arriving());
    let mut fixture = timed_scene("plan-frames", vec![vec![moved_n1(), n2()], vec![n3()]]);
    let track = fixture.track_id(0);
    let analysis = fixture.track_at(0).analysis.clone();
    let document = fixture.session().document().with_track_analysis(
        track,
        analysis.map(|analysis| VocalAnalysis {
            frames: hash,
            ..analysis
        }),
    );
    fixture
        .session_mut()
        .push_version_for_test(document.expect("トラックがある"));
    fixture.harness.run();
    assert!(fixture.session().analysis_frames(&hash).is_none());

    fixture.select(&[1, 2]);
    fixture.open_note_menu_at(at(&fixture, 135.0, BODY_Y));
    assert!(
        fixture.item_disabled(MERGE_LABEL),
        "値がない間は結合できない"
    );
    assert_eq!(fixture.app().plan_builds().1, 1);

    assert_eq!(
        fixture.session_mut().insert_analysis_frames(arriving()),
        hash
    );
    fixture.harness.run_steps(5);
    assert!(!fixture.item_disabled(MERGE_LABEL), "値が入ると結合できる");
    assert_eq!(fixture.app().plan_builds().1, 2);
}

#[test]
fn a_plan_kept_for_one_track_is_not_used_for_another() {
    // 2 本の歌ってみたボーカルが、同じ識別子の接する音符を持つ。 版、音源の値、選んだ識別子は同じで、トラックだけが違う
    let mut fixture = Fixture::vocal_fixture_without_analysis("plan-track");
    fixture.load_wav("cover1.wav", RATE, RATE as usize * 10);
    fixture.install_analysis_on(0, vec![n1(), n2()], None);
    fixture.install_analysis_on(1, vec![n1(), n2()], None);
    let note_ids_on = |fixture: &Fixture, index: usize| -> Vec<u64> {
        fixture
            .track_at(index)
            .analysis
            .iter()
            .flat_map(|analysis| &analysis.phrases)
            .flat_map(|phrase| phrase.notes())
            .map(|note| note.id.0)
            .collect()
    };
    let select_on = |fixture: &mut Fixture, index: usize| {
        fixture.click_row(index);
        let track = fixture.track_id(index);
        fixture.set_note_selection(|notes| {
            notes.select_only(track, NoteId(1));
            notes.toggle(track, NoteId(2));
        });
    };

    // 先頭のトラックで結合の計画を作らせる (「編集」メニューを開く)
    select_on(&mut fixture, 0);
    assert!(!fixture.edit_item_is_disabled("音符を結合"));

    select_on(&mut fixture, 1);
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert_eq!(note_ids_on(&fixture, 1), [1]);
    assert_eq!(note_ids_on(&fixture, 0), [1, 2]);
}

// ---- f122 (K12): 結合できない理由の文 ----
//
// J はステータス表示の、プロジェクトの名前の行のすぐ下に出し、選べない結合の項目はポインターを重ねたときに出す。
// 場面は、上の `unmergeable_scene` (遠ざかる音符は、選んでいない 3 つ目) と `apart_scene`。

/// 結合できない理由の文 (feature doc `2026-12-22-f122-timing-keys-and-menu.md` の `### 結合できない理由の文`)。
const REFUSED: &str = "後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます。";

/// 結合の項目を持つ 2 つのメニュー。 項目の名前で区別する。
const MERGE_ITEMS: [&str; 2] = ["音符を結合", "結合"];

impl Fixture {
    /// J を 1 回押して離し、落ち着くまで描く。
    fn press_j(&mut self) {
        self.press_key_in_one_frame(NONE, Key::J);
        self.release_plain(Key::J);
    }

    /// 描いた文のうち、結合できない理由の文の数。
    fn refusals_painted(&self) -> usize {
        self.painted_texts()
            .iter()
            .filter(|text| *text == REFUSED)
            .count()
    }

    /// 結合の項目 `name` (`MERGE_ITEMS` の 1 つ) のあるメニューを開き、(項目に重ねる前, 重ねて待った後) の理由の文の数を
    /// 返す。 メニューは開いたままにする。 音符のメニューは `x` を右クリックして開く。
    #[track_caller]
    fn refusals_around_hover(&mut self, name: &str, x: f32) -> (usize, usize) {
        if name == "音符を結合" {
            self.click_menu("編集");
        } else {
            self.open_note_menu_at(at(self, x, BODY_Y));
        }
        for _ in 0..30 {
            self.harness.step();
        }
        let before = self.refusals_painted();
        let pos = self.menu_item(name).map(|item| item.rect().center());
        assert!(pos.is_some(), "「{name}」の項目がある");
        self.hover_and_wait(pos.unwrap_or_default());
        (before, self.refusals_painted())
    }
}

#[test]
fn k12_j_reports_why_the_run_cannot_be_merged() {
    // 3 つ目が値の位置から遠ざかる量が、大きいときと 1 フレームのとき
    for middle in [36480, 17281] {
        let mut fixture = unmergeable_scene("k12-j", middle);
        fixture.select(&[1, 2]);
        let before = Arc::clone(fixture.session().document());
        let history = fixture.history();
        fixture.press_j();
        assert_eq!(rows_below_name(&fixture), [REFUSED], "{middle}");
        assert!(
            Arc::ptr_eq(&before, fixture.session().document()),
            "{middle}: 版が変わらない"
        );
        assert_eq!(fixture.history(), history, "{middle}");
    }
    // 遠ざかる量が 0 なら結合でき、文は出ない
    let mut fixture = unmergeable_scene("k12-j-0", 17280);
    fixture.select(&[1, 2]);
    fixture.press_j();
    assert_eq!(fixture.note_ids(), [1, 3]);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn k12_j_replaces_the_arrow_reason_and_the_arrows_replace_it() {
    // この選択では、← / → はどちらも動かせず、理由 3 を出す
    let mut fixture = unmergeable_scene("k12-replace", 36480);
    fixture.select(&[1, 2]);
    let history = fixture.history();
    fixture.press_arrow(NONE, Key::ArrowRight, false);
    assert_eq!(rows_below_name(&fixture), [R3], "前提");
    fixture.press_j();
    assert_eq!(rows_below_name(&fixture), [REFUSED], "J で置き換わる");
    fixture.press_arrow(NONE, Key::ArrowLeft, false);
    assert_eq!(rows_below_name(&fixture), [R3], "← で置き換わる");
    assert_eq!(fixture.history(), history);
}

#[test]
fn k12_the_reason_of_j_goes_away_with_undo_and_a_selection_change() {
    let mut undo = unmergeable_scene("k12-undo", 36480);
    undo.mute_directly(&[3]);
    undo.select(&[1, 2]);
    undo.press_j();
    assert_eq!(rows_below_name(&undo), [REFUSED], "前提");
    undo.ctrl_z();
    assert_eq!(rows_below_name(&undo), [""; 0], "元に戻す");

    let mut selection = unmergeable_scene("k12-selection", 36480);
    selection.select(&[1, 2]);
    selection.press_j();
    assert_eq!(rows_below_name(&selection), [REFUSED], "前提");
    selection.select(&[1]);
    assert_eq!(rows_below_name(&selection), [""; 0], "選択の変更");
}

#[test]
fn k12_the_reason_of_j_goes_away_when_another_track_is_selected() {
    let mut fixture = unmergeable_scene("k12-track", 36480);
    let path = fixture
        .tmp
        .write("cover2.wav", &wav_pcm16(1, RATE, &[1000; 4800]));
    fixture.load(&path);
    fixture.click_row(0);
    fixture.select(&[1, 2]);
    fixture.press_j();
    assert_eq!(rows_below_name(&fixture), [REFUSED], "前提");
    fixture.click_row(1);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn k12_the_disabled_merge_items_show_the_reason_on_hover() {
    for middle in [36480, 17281] {
        for name in MERGE_ITEMS {
            let mut fixture = unmergeable_scene("k12-hover", middle);
            fixture.select(&[1, 2]);
            let before = Arc::clone(fixture.session().document());
            let history = fixture.history();
            let context = format!("{middle} {name}");
            assert_eq!(
                fixture.refusals_around_hover(name, 30.0),
                (0, 1),
                "{context}"
            );
            assert!(fixture.item_disabled(name), "{context}");
            // メニューはステータス表示に出さない
            assert_eq!(rows_below_name(&fixture), [""; 0], "{context}");
            assert!(
                Arc::ptr_eq(&before, fixture.session().document()),
                "{context}"
            );
            assert_eq!(fixture.history(), history, "{context}");
        }
    }
}

#[test]
fn k12_the_reason_is_shown_with_the_leaving_note_selected_or_no_hand_note_in_the_run() {
    // (R にくっつく音符があるか, 選ぶ音符)。 前の 2 つは遠ざかる R も選ぶ (どの列にも入らない場合と、別の列の先頭の場合)。
    // 3 つ目は R を選ばない。 どれも、まとめる列 (1・2) に手で決めた音符はない
    let cases: [(bool, &[u64]); 3] = [(false, &[1, 2, 3]), (true, &[1, 2, 3, 4]), (false, &[1, 2])];
    for (attached, selected) in cases {
        let context = format!("{selected:?}");
        let mut fixture = apart_scene("k12-apart-j", true, attached);
        fixture.select(selected);
        fixture.press_j();
        assert_eq!(rows_below_name(&fixture), [REFUSED], "{context}");

        for name in MERGE_ITEMS {
            let mut fixture = apart_scene("k12-apart-hover", true, attached);
            fixture.select(selected);
            assert_eq!(
                fixture.refusals_around_hover(name, 40.0),
                (0, 1),
                "{context} {name}"
            );
        }
    }
}

#[test]
fn k12_a_mergeable_selection_shows_nothing() {
    for name in MERGE_ITEMS {
        let mut fixture = unmergeable_scene("k12-mergeable", 17280);
        fixture.select(&[1, 2]);
        assert_eq!(fixture.refusals_around_hover(name, 30.0), (0, 0), "{name}");
        assert!(!fixture.item_disabled(name), "{name}: 前提");
    }
}

/// 識別子 1 (1000〜1040 ms) は手で決めた伸ばせない音符で、2 (1040〜1340 ms) が続く。 3 は 2 の終わりから
/// 1 フレーム空けて始まる。 2 を含む選択は、← / → で動かせず、理由 2 が出る。
fn after_unstretchable_with_gap(label: &str) -> Fixture {
    let mut third = timed(3, 1340, 1640);
    third.src.start.0 += 1;
    scene(
        label,
        vec![
            hand(timed(1, 1000, 1040), 1000, 40),
            timed(2, 1040, 1340),
            third,
        ],
        Some(voiced(&[(1000, 1640)])),
    )
}

#[test]
fn k12_without_a_run_nothing_is_shown_and_the_arrow_reason_stays() {
    // 1 つだけの選択と、間が 1 フレームの 2 つの選択
    let selections: [&[u64]; 2] = [&[2], &[2, 3]];
    for selected in selections {
        let context = format!("{selected:?}");
        let mut fixture = after_unstretchable_with_gap("k12-no-run-j");
        fixture.select_notes_of(0, selected);
        fixture.press_arrow(NONE, Key::ArrowRight, false);
        assert_eq!(rows_below_name(&fixture), [R2], "前提 {context}");
        fixture.press_j();
        assert_eq!(rows_below_name(&fixture), [R2], "J は変えない {context}");

        for name in MERGE_ITEMS {
            let mut fixture = after_unstretchable_with_gap("k12-no-run-hover");
            fixture.select_notes_of(0, selected);
            assert_eq!(
                fixture.refusals_around_hover(name, 120.0),
                (0, 0),
                "{context} {name}"
            );
            assert!(fixture.item_disabled(name), "{context} {name}: 前提");
        }
    }
}

#[test]
fn k12_without_the_analysis_frames_nothing_is_shown() {
    let third = || moved(n3(), 148_800, 24000);
    let mut fixture = frameless_scene("k12-no-frames-j", third());
    fixture.select(&[1, 2]);
    fixture.press_j();
    assert_eq!(rows_below_name(&fixture), [""; 0]);

    for name in MERGE_ITEMS {
        let mut fixture = frameless_scene("k12-no-frames-hover", third());
        fixture.select(&[1, 2]);
        assert_eq!(fixture.refusals_around_hover(name, 125.0), (0, 0), "{name}");
        assert!(fixture.item_disabled(name), "{name}: 前提");
    }
}

impl Fixture {
    /// 音符 `id` だけを選び、右の領域の x `x` (その音符の本体の上) の音符のメニューで「タイミングを元に戻す」を使う。
    fn reset_timing_by_menu(&mut self, id: u64, x: f32) {
        self.select(&[id]);
        self.open_note_menu_at(at(self, x, BODY_Y));
        assert_eq!(self.selected_note_ids(), ids(&[id]), "前提: {id} の上");
        self.press_note_menu_item(RESET_TIMING_LABEL);
        assert_eq!(self.manual_timing_of(id), None, "{id} の値が消える");
    }
}

#[test]
fn k12_resetting_the_timing_of_the_leaving_note_allows_the_merge() {
    for middle in [36480, 17281] {
        let mut fixture = unmergeable_scene("k12-reset", middle);
        fixture.select(&[1, 2]);
        fixture.press_j();
        assert_eq!(rows_below_name(&fixture), [REFUSED], "{middle}: 前提");
        // 3 は (430 ms, 100 ms) に置かれる (x 43〜53)
        fixture.reset_timing_by_menu(3, 48.0);
        fixture.select(&[1, 2]);
        fixture.press_j();
        assert_eq!(fixture.note_ids(), [1, 3], "{middle}");
        assert_eq!(rows_below_name(&fixture), [""; 0], "{middle}");
    }
}

/// 仕様の「結合できない配置」の 2 つ目の例 (1000 Hz、曲の長さ 340) を 48 倍にした場面。 音符は 1 (100〜200 ms)、
/// 2 (200〜300、手の値 (50, 100))、3 (300〜340、手の値 (300, 40)) で、曲の終わりとの間は 0。 聞こえる位置は順に
/// x 0.5〜10.5、10.5〜30、30〜34。
fn held_at_song_end_scene(label: &str) -> Fixture {
    let notes = vec![
        note(1, 4800, 4800, 6000.0, 1.0),
        moved(note(2, 9600, 4800, 6000.0, 1.0), 2400, 4800),
        moved(note(3, 14400, 1920, 6000.0, 1.0), 14400, 1920),
    ];
    short_scene(label, 16320, notes)
}

#[test]
fn k12_a_merged_note_held_at_the_song_end_is_refused_until_its_values_are_reset() {
    // 2 と 3 をまとめた音符は曲の終わりで終わるので終わりが動けず、書く値の開始 105 ms に置けない
    for name in MERGE_OPERATIONS {
        let mut fixture = held_at_song_end_scene("k12-held-refused");
        assert_eq!(
            fixture.placed(),
            [(240, 4800), (5040, 9360), (14400, 1920)],
            "前提"
        );
        fixture.select(&[2, 3]);
        fixture.assert_merge_is_not_offered(name, 20.0, name);
    }
    for name in MERGE_ITEMS {
        let mut fixture = held_at_song_end_scene("k12-held-hover");
        fixture.select(&[2, 3]);
        assert_eq!(fixture.refusals_around_hover(name, 20.0), (0, 1), "{name}");
    }

    let mut fixture = held_at_song_end_scene("k12-held-reset");
    fixture.select(&[2, 3]);
    fixture.press_j();
    assert_eq!(rows_below_name(&fixture), [REFUSED]);

    fixture.open_note_menu_at(at(&fixture, 20.0, BODY_Y));
    fixture.press_note_menu_item(RESET_TIMING_LABEL);
    assert_eq!(
        [2, 3].map(|id| fixture.manual_timing_of(id)),
        [None, None],
        "値が消える"
    );
    fixture.press_j();
    assert_eq!(fixture.note_ids(), [1, 2]);
    assert_eq!(fixture.manual_timing_of(2), None);
    assert_eq!(fixture.placed(), [(4800, 4800), (9600, 6720)]);
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

/// 離れた 2 つの列の場面 (48000 Hz、曲の長さ 930 ms)。 前の列は、手で決めた音符のない 1 (50〜150 ms) と 2 (150〜250)。
/// 後ろの列は `unmergeable_scene` の配置を 400 ms 後ろへ置いたもので、3 (660〜760) と 4 (760〜800、手の値の開始 1160)
/// をまとめると、後ろの 5 (800〜930、手の値 (880, 100)) が値の位置から遠ざかる。
fn one_hindered_run_of_two(label: &str) -> Fixture {
    let notes = vec![
        note(1, 2400, 4800, 6000.0, 1.0),
        note(2, 7200, 4800, 6000.0, 1.0),
        note(3, 31680, 4800, 6000.0, 1.0),
        moved(note(4, 36480, 1920, 6000.0, 1.0), 55680, 1920),
        moved(note(5, 38400, 6240, 6000.0, 1.0), 42240, 4800),
    ];
    short_scene(label, 44640, notes)
}

#[test]
fn k12_resetting_the_one_leaving_note_allows_the_merge_of_both_runs() {
    for name in MERGE_OPERATIONS {
        let mut fixture = one_hindered_run_of_two("k12-two-refused");
        fixture.select(&[1, 2, 3, 4]);
        fixture.assert_merge_is_not_offered(name, 70.0, name);
    }

    let mut fixture = one_hindered_run_of_two("k12-two-reset");
    fixture.select(&[1, 2, 3, 4]);
    fixture.press_j();
    assert_eq!(rows_below_name(&fixture), [REFUSED], "前提");

    // 5 は (830 ms, 100 ms) に置かれる (x 83〜93)
    fixture.reset_timing_by_menu(5, 88.0);
    fixture.select(&[1, 2, 3, 4]);
    fixture.press_j();
    assert_eq!(fixture.note_ids(), [1, 3, 5]);
    // 前の列は値を書かずに結合し、後ろの列は聞こえる位置の 660〜830 ms を値に持つ
    assert_eq!(fixture.manual_timing_of(1), None);
    assert_eq!(fixture.manual_timing_of(3), Some((31680, 8160)));
    assert_eq!(
        fixture.placed(),
        [(2400, 9600), (31680, 8160), (39840, 4800)]
    );
    assert_eq!(rows_below_name(&fixture), [""; 0]);
}

#[test]
fn a_refused_merge_plan_is_kept_too() {
    let mut fixture = unmergeable_scene("plan-kept-refused", 36480);
    fixture.select(&[1, 2]);
    fixture.open_note_menu_at(at(&fixture, 30.0, BODY_Y));
    fixture.harness.run_steps(5);
    assert!(fixture.item_disabled(MERGE_LABEL), "前提");
    assert_eq!(fixture.app().plan_builds().1, 1);
}

// ---- f138: 自動の値 (`timing.quantize`) を持つ音符の分割と結合 ----
//
// 場面は f120 のものと同じ解析のフレームを使う。 識別子 1 は、自動の値で +4800 (10 px) の x 110 から置く。
// 分割と結合の白い線は境界の印で出るので、時間の手の値 (`timing.manual`) がないことを確かめる。

fn quantized_n1() -> Note {
    quantized(n1(), 52800, 24000)
}

#[test]
fn f138_s_splits_a_quantized_note_in_one_step_without_manual_timings() {
    let mut fixture = timed_scene("f138-split", vec![vec![quantized_n1()], vec![n3()]]);
    assert_eq!(fixture.body_spans(), [(110, 160), (300, 350)]);
    let history = fixture.history();

    // x 135 = 出力時刻 64800 = 識別子 1 の中の元音源時刻 60000
    fixture.hover(at(&fixture, 135.0, BODY_Y));
    fixture.press_key_in_one_frame(NONE, Key::S);

    assert_eq!(fixture.note_ids(), [1, 100, 3]);
    assert_eq!(fixture.src_of(1), (48000, 60000));
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(quantize_of(&fixture, 1), Some((52800, 12000)));
    assert_eq!(quantize_of(&fixture, 100), Some((64800, 12000)));
    for id in [1, 100, 3] {
        assert_eq!(fixture.manual_timing_of(id), None, "音符 {id}");
    }
    assert_eq!(
        fixture.placed(),
        [(52800, 12000), (64800, 12000), (144_000, 24000)]
    );
}

#[test]
fn f138_j_and_both_menus_merge_quantized_notes_in_one_step_without_manual_timings() {
    for name in MERGE_OPERATIONS {
        // 識別子 2 は自動の値を持たず、始まりは 72000 のまま。 識別子 1 はそこまでに縮む
        let mut fixture = timed_scene("f138-merge", vec![vec![quantized_n1(), n2()], vec![n3()]]);
        assert_eq!(
            fixture.placed(),
            [(52800, 19200), (72000, 24000), (144_000, 24000)],
            "{name}"
        );
        fixture.select(&[1, 2]);
        let history = fixture.history();

        fixture.merge_by(name, 135.0);

        assert_eq!(fixture.note_ids(), [1, 3], "{name}");
        assert_eq!(fixture.history(), history + 1, "{name}");
        assert_eq!(quantize_of(&fixture, 1), Some((52800, 43200)), "{name}");
        assert_eq!(fixture.manual_timing_of(1), None, "{name}");
        assert_eq!(
            fixture.placed(),
            [(52800, 43200), (144_000, 24000)],
            "{name}"
        );
    }
}

#[test]
fn f138_quantized_notes_cannot_be_split_or_merged_without_the_analysis_frames() {
    // 解析のフレームを得られないとき (セッションが持たないハッシュ) は、S も J も何もせず、項目は選べない
    let mut fixture = Fixture::vocal_fixture("f138-no-frames");
    fixture.install_analysis(vec![quantized_n1(), n2(), n3()], None);
    fixture.select(&[1, 2]);
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();

    fixture.hover(at(&fixture, 125.0, BODY_Y));
    fixture.press_key_in_one_frame(NONE, Key::S);
    fixture.press_key_in_one_frame(NONE, Key::J);
    assert!(fixture.edit_item_is_disabled("音符を結合"));
    fixture.open_note_menu_at(at(&fixture, 125.0, BODY_Y));
    assert!(fixture.item_disabled(SPLIT_LABEL));
    assert!(fixture.item_disabled(MERGE_LABEL));

    assert!(**fixture.session().document() == *before);
    assert_eq!(fixture.history(), history);
}
