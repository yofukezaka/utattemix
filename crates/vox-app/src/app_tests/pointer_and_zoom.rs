//! 横ホイールのスクロールと、Ctrl+ホイールの無段階の横の拡大・縮小の画面のテスト (feature doc f074 の
//! `### 横ホイール`、`### 横の拡大・縮小`、検証項目 W1・W2・Z1〜Z3)。
//!
//! 期待値は手で計算した literal。 長さ 20 秒のトラックを表示幅 1000 px、拡大率 100 px/秒で見ると、
//! 表示している時間は 10 秒で、横の 1 段は 1 秒 (表示している時間の 10%)。 表示開始時刻の上限は 10 秒。

// 番号付きの音源の信号の値 (例: 0.3662261962890625) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use egui::accesskit::Role;
use vox_core::Command;

use super::audio::{read_left, speakers};
use super::note_selection::at;
use super::*;
use crate::vocal_editor::vocal_editor_target;

/// 拡大率の許容差。 `2^(1/4)` などの無理数の倍率の期待値は、倍精度の最後の桁を丸めた値。
const SCALE_EPSILON: f64 = 1e-9;

#[track_caller]
fn assert_near(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < SCALE_EPSILON,
        "{what}: {actual} は {expected} のはず"
    );
}

impl Fixture {
    /// 20 秒のトラックを `count` 個読み込み、表示幅 1000 px にそろえる。
    fn long_scene(label: &str, count: usize) -> Fixture {
        let mut fixture = Fixture::new(label);
        fixture.load_long_tracks(count);
        fixture.calibrate_default(Some(1000.0));
        fixture
    }

    fn view_start(&self) -> f64 {
        self.app().viewport().start_sec.0
    }

    fn scale(&self) -> f64 {
        self.app().viewport().pixels_per_second
    }

    /// 横ホイールのイベント (ピクセル単位。 `horizontal` は egui の水平成分で、負が後ろの時刻へ)。 縦の成分は 0。
    fn horizontal_pixels(&mut self, horizontal: f32, mods: Modifiers) {
        self.wheel(MouseWheelUnit::Point, 0.0, horizontal, mods);
    }

    /// 浮いたウィンドウ (「設定」>「キャッシュ設定」) を開き、その中心の位置を返す。
    fn open_cache_window_center(&mut self) -> Pos2 {
        self.click_label("設定");
        self.press("キャッシュ設定…");
        let window = self
            .harness
            .root()
            .children_recursive()
            .find(|node| {
                let access = node.accesskit_node();
                access.role() == Role::Window
                    && access.parent().is_some()
                    && access.label().as_deref() == Some("キャッシュ設定")
            })
            .map(|node| node.rect());
        must(window, "キャッシュ設定ウィンドウ").center()
    }
}

/// 横ホイールを受ける領域の位置。 `(名前, 位置)`。
fn horizontal_targets(fixture: &Fixture) -> Vec<(&'static str, Pos2)> {
    let layout = fixture.app().layout();
    let area = must(layout.vocal_editor_area, "vocal_editor_area");
    vec![
        ("レーン", fixture.lanes_pos(250.0, 10.0)),
        ("時間ルーラー", fixture.ruler_pos(250.0)),
        (
            "トラック一覧",
            must(layout.track_list, "track_list").center(),
        ),
        ("音符の領域", area.center()),
        (
            "ボーカル編集の左の列",
            must(layout.vocal_editor_keys, "vocal_editor_keys").center(),
        ),
        (
            "声の大きさの欄",
            must(layout.loudness_graph, "loudness_graph").center(),
        ),
        (
            "声の大きさの左の列",
            must(layout.loudness_graph_keys, "loudness_graph_keys").center(),
        ),
    ]
}

#[test]
fn w1_horizontal_wheel_scrolls_on_list_timeline_and_vocal_editor() {
    let names: Vec<&str> = {
        let fixture = Fixture::long_scene("pz-w1-names", 1);
        horizontal_targets(&fixture)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    for (index, name) in names.into_iter().enumerate() {
        let mut fixture = Fixture::long_scene("pz-w1", 1);
        let pos = horizontal_targets(&fixture)[index].1;
        fixture.hover(pos);
        // 右へ傾ける (egui の水平成分が負) と、後ろの時刻が見える。 1 段は表示している時間の 10% = 1 秒
        fixture.horizontal_pixels(-40.0, NONE);
        assert_eq!(fixture.view_start(), 1.0, "{name}: 後ろへ 1 段");
        assert_eq!(fixture.scale(), 100.0, "{name}: 拡大率は変わらない");
        assert_eq!(fixture.app().vertical_scroll(), 0.0, "{name}: 縦は動かない");
        // 左へ傾ける (正) と前へ
        fixture.horizontal_pixels(40.0, NONE);
        assert_eq!(fixture.view_start(), 0.0, "{name}: 前へ 1 段");
        // 1 段に満たない動きは端数として持ち越し、足して 1 段になると動く (39 px では動かない)
        fixture.horizontal_pixels(-39.0, NONE);
        assert_eq!(fixture.view_start(), 0.0, "{name}: 39 px では動かない");
        fixture.horizontal_pixels(-1.0, NONE);
        assert_eq!(fixture.view_start(), 1.0, "{name}: 合わせて 40 px で 1 段");
    }
}

#[test]
fn w1_horizontal_wheel_in_lines_moves_by_the_same_step() {
    let mut fixture = Fixture::long_scene("pz-w1-lines", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.wheel(MouseWheelUnit::Line, 0.0, -2.0, NONE);
    assert_eq!(fixture.view_start(), 2.0);
    // 行単位の端数 (0.5 行) は持ち越す
    fixture.wheel(MouseWheelUnit::Line, 0.0, 0.5, NONE);
    assert_eq!(fixture.view_start(), 2.0);
    fixture.wheel(MouseWheelUnit::Line, 0.0, 0.5, NONE);
    assert_eq!(fixture.view_start(), 1.0);
    // ページ単位は 1 段 (行単位と同じ)
    fixture.wheel(MouseWheelUnit::Page, 0.0, -1.0, NONE);
    assert_eq!(fixture.view_start(), 2.0);
}

#[test]
fn w1_horizontal_wheel_ignores_the_modifier_keys() {
    let mut fixture = Fixture::long_scene("pz-w1-mods", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    let mut expected = 0.0;
    for mods in [SHIFT, CTRL, ALT, CTRL_SHIFT] {
        fixture.horizontal_pixels(-40.0, mods);
        expected += 1.0;
        assert_eq!(fixture.view_start(), expected, "{mods:?}");
        assert_eq!(fixture.scale(), 100.0, "{mods:?}: 拡大率は変わらない");
        assert_eq!(fixture.app().vertical_scroll(), 0.0, "{mods:?}");
    }
}

#[test]
fn w1_horizontal_wheel_stops_at_both_ends_without_storing_the_overshoot() {
    let mut fixture = Fixture::long_scene("pz-w1-ends", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    // 表示開始時刻 0 で前へ: 0 のまま
    fixture.horizontal_pixels(40.0, NONE);
    assert_eq!(fixture.view_start(), 0.0);
    // 続けて後ろへ 1 段: 前へ回した分は溜まらず、1 段だけ動く
    fixture.horizontal_pixels(-40.0, NONE);
    assert_eq!(fixture.view_start(), 1.0);

    // 上限 (20 − 10 = 10 秒) まで行き、さらに後ろへ: 上限のまま
    fixture.horizontal_pixels(-360.0, NONE);
    assert_eq!(fixture.view_start(), 10.0);
    fixture.horizontal_pixels(-40.0, NONE);
    assert_eq!(fixture.view_start(), 10.0);
    // 上限で止まった後に逆へ 1 段回すと、1 段分だけ戻る
    fixture.horizontal_pixels(40.0, NONE);
    assert_eq!(fixture.view_start(), 9.0);
}

#[test]
fn w2_horizontal_wheel_is_ignored_over_toolbar_menu_status_and_windows() {
    let mut fixture = Fixture::long_scene("pz-w2", 1);
    let layout = fixture.app().layout();
    let toolbar = must(layout.toolbar, "toolbar");
    let status = must(layout.status, "status");
    let menu = Pos2::new(toolbar.center().x, toolbar.top() - 4.0);
    for pos in [toolbar.center(), status.center(), menu] {
        fixture.hover(pos);
        fixture.horizontal_pixels(-40.0, NONE);
        fixture.horizontal_pixels(40.0, SHIFT);
        assert_eq!(fixture.view_start(), 0.0, "{pos:?}");
        assert_eq!(fixture.app().vertical_scroll(), 0.0, "{pos:?}");
    }

    // 浮いたウィンドウの上
    let center = fixture.open_cache_window_center();
    fixture.hover(center);
    fixture.horizontal_pixels(-40.0, NONE);
    assert_eq!(fixture.view_start(), 0.0, "浮いたウィンドウの上");
    assert_eq!(fixture.scale(), 100.0);
}

#[test]
fn w2_an_event_with_both_components_scrolls_both_axes_one_step() {
    let mut fixture = Fixture::long_scene("pz-w2-both", 10);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    // 手前 40 px の縦と、後ろへ 40 px の横
    fixture.wheel(MouseWheelUnit::Point, 40.0, -40.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 40.0);
    assert_eq!(fixture.view_start(), 1.0);
    assert_eq!(fixture.scale(), 100.0);
}

#[test]
fn z1_ctrl_wheel_zooms_by_a_quarter_octave_per_notch() {
    // 奥へ 1 段: 2^(1/4) 倍。 ポインターの x (250 px) の時刻 2.5 秒が同じ x に残る
    let mut a = Fixture::long_scene("pz-z1a", 1);
    let pos = a.lanes_pos(250.0, 10.0);
    a.hover(pos);
    a.lines(-1.0, CTRL);
    assert_near(a.scale(), 118.9207115002721, "1 段の拡大率");
    assert_near(a.view_start(), 0.3977589618657138, "1 段の表示開始時刻");

    // 奥へ 4 段: ちょうど 2 倍
    let mut b = Fixture::long_scene("pz-z1b", 1);
    let pos = b.lanes_pos(250.0, 10.0);
    b.hover(pos);
    b.lines(-4.0, CTRL);
    assert_near(b.scale(), 200.0, "4 段の拡大率");
    assert_near(b.view_start(), 1.25, "4 段の表示開始時刻");

    // 奥へ 20 px (半段): 2^(1/8) 倍。 端数を持ち越さず、その場で拡大する
    let mut c = Fixture::long_scene("pz-z1c", 1);
    let pos = c.lanes_pos(250.0, 10.0);
    c.hover(pos);
    c.pixels(-20.0, CTRL);
    assert_near(c.scale(), 109.05077326652577, "半段の拡大率");
    assert_near(c.view_start(), 0.20748989198832213, "半段の表示開始時刻");
    // 縦の成分が 0 のイベントは何もしない
    c.wheel(MouseWheelUnit::Point, 0.0, 0.0, CTRL);
    assert_near(c.scale(), 109.05077326652577, "縦 0 の拡大率");
    assert_near(c.view_start(), 0.20748989198832213, "縦 0 の表示開始時刻");

    // 手前へ 1 段: 2^(-1/4) 倍に縮小
    let mut d = Fixture::long_scene("pz-z1d", 1);
    let pos = d.lanes_pos(250.0, 10.0);
    d.hover(pos);
    d.lines(1.0, CTRL);
    assert_near(d.scale(), 84.08964152537145, "縮小の拡大率");
    assert_near(d.view_start(), 0.0, "縮小の表示開始時刻");
}

#[test]
fn z1_ctrl_wheel_carries_no_fraction_between_events() {
    let mut fixture = Fixture::long_scene("pz-z1-frac", 1);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    // 10 px を 2 回: 1 回ごとに 2^(1/16) 倍。 端数を溜めて 20 px 分を一度に使うことはしない
    fixture.pixels(-10.0, CTRL);
    assert_near(fixture.scale(), 100.0 * 2f64.powf(0.0625), "1 回目");
    fixture.pixels(-10.0, CTRL);
    assert_near(fixture.scale(), 109.05077326652577, "2 回目 (2^(1/8) 倍)");
}

#[test]
fn z2_ctrl_wheel_stops_at_the_limits() {
    // 上限: 100 → 51200 (拡大 9 回) の後、奥へ 2 段 (2^(1/2) 倍) で 65536 に止まる
    let mut upper = Fixture::long_scene("pz-z2-upper", 1);
    for _ in 0..9 {
        upper.click_button("拡大");
    }
    assert_eq!(upper.scale(), 51200.0);
    let pos = upper.lanes_pos(250.0, 10.0);
    upper.hover(pos);
    upper.lines(-2.0, CTRL);
    assert_eq!(upper.scale(), 65536.0);
    // ちょうど上限のときに、さらに回しても、拡大率も表示開始時刻も変わらない
    let start = upper.view_start();
    upper.lines(-1.0, CTRL);
    assert_eq!(upper.scale(), 65536.0);
    assert_eq!(upper.view_start(), start);
    // 手前へ 1 段 (縮小) は止まらずに動く
    upper.lines(1.0, CTRL);
    assert_near(upper.scale(), 55108.98747006743, "上限からの縮小");

    // 下限: 100 → 0.5 (縮小 8 回) の後、手前へ 1 段でも 0.5 のまま
    let mut lower = Fixture::long_scene("pz-z2-lower", 1);
    for _ in 0..8 {
        lower.click_button("縮小");
    }
    assert_eq!(lower.scale(), 0.5);
    let pos = lower.lanes_pos(250.0, 10.0);
    lower.hover(pos);
    let start = lower.view_start();
    lower.lines(1.0, CTRL);
    assert_eq!(lower.scale(), 0.5);
    assert_eq!(lower.view_start(), start);
    // 奥へ 1 段 (拡大) は止まらずに動く
    lower.lines(-1.0, CTRL);
    assert_near(lower.scale(), 0.5946035575013605, "下限からの拡大");
}

#[test]
fn z2_ctrl_wheel_zooms_the_same_way_on_the_vocal_editor() {
    // 音符の領域の上: ポインターの x (250 px) を固定点にする
    let mut area = Fixture::long_scene("pz-z2-area", 1);
    let rect = must(area.app().layout().vocal_editor_area, "vocal_editor_area");
    area.hover(Pos2::new(rect.left() + 250.0, rect.center().y));
    area.lines(-1.0, CTRL);
    assert_near(area.scale(), 118.9207115002721, "音符の領域の拡大率");
    assert_near(
        area.view_start(),
        0.3977589618657138,
        "音符の領域の表示開始時刻",
    );
    assert_eq!(area.app().vertical_scroll(), 0.0);

    // 左の列の上: 表示幅の中央 (500 px) を固定点にする
    let mut keys = Fixture::long_scene("pz-z2-keys", 1);
    let rect = must(keys.app().layout().vocal_editor_keys, "vocal_editor_keys");
    keys.hover(rect.center());
    keys.lines(-1.0, CTRL);
    assert_near(keys.scale(), 118.9207115002721, "左の列の拡大率");
    assert_near(
        keys.view_start(),
        0.7955179237314276,
        "左の列の表示開始時刻",
    );
}

#[test]
fn z3_buttons_and_menu_keep_doubling_and_non_power_of_two_is_saved() {
    let mut fixture = Fixture::long_scene("pz-z3", 1);
    // ボタン: 1 回で 2 倍・1/2 倍
    fixture.click_button("拡大");
    assert_eq!(fixture.scale(), 200.0);
    fixture.click_button("縮小");
    assert_eq!(fixture.scale(), 100.0);
    // 「表示」メニューの「拡大」「縮小」も同じ
    fixture.open_menu(&["表示", "拡大"]);
    assert_eq!(fixture.scale(), 200.0);
    fixture.open_menu(&["表示", "縮小"]);
    assert_eq!(fixture.scale(), 100.0);

    // Ctrl+ホイールで 2 の累乗でない拡大率にしてから保存・開き直すと、同じ拡大率 (f64 の `==`) になる
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(-1.0, CTRL);
    let scale = fixture.scale();
    assert_near(scale, 118.9207115002721, "保存前の拡大率");
    let song = fixture.save_as("zoom");
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.scale(), 100.0);
    fixture.open_dir(&song);
    assert!(
        fixture.scale() == scale,
        "{} は {scale} のはず",
        fixture.scale()
    );
    // ボタンの 2 倍刻みは、2 の累乗でない拡大率からも 2 倍
    fixture.click_button("拡大");
    assert_near(fixture.scale(), scale * 2.0, "開き直した後の拡大");
}

// ---- 中クリック (M1〜M3)・波形欄のクリック (S1・S2) ----
//
// 共通の場面は、拡大率 100 px/秒・表示幅 1000 px・表示開始時刻 0 のタイムライン。 x px の位置は x ÷ 100 秒。
// ボーカル編集は `vocal_fixture` (10 秒のトラック、音符 A は右の領域の x 100〜200・y 33.5〜49.5)。

/// 中ボタンのイベント (修飾キーなし)。
fn middle_button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Fixture {
    /// `pos` で中ボタンを押す (1 フレーム)。
    fn middle_press(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), middle_button(pos, true)]);
    }

    /// `pos` で中ボタンを離す (1 フレーム)。
    fn middle_release(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), middle_button(pos, false)]);
    }

    /// `pos` で中ボタンを押し、`delta` だけ動かして離し、落ち着くまで描く。
    fn middle_click_moving(&mut self, pos: Pos2, delta: egui::Vec2) {
        self.middle_press(pos);
        if delta != egui::Vec2::ZERO {
            self.frame_with(vec![pointer_moved(pos + delta)]);
        }
        self.middle_release(pos + delta);
        self.harness.run_steps(3);
    }

    /// `pos` で中ボタンをクリックする (動かさない)。
    fn middle_click(&mut self, pos: Pos2) {
        self.middle_click_moving(pos, egui::Vec2::ZERO);
    }

    /// 時間ルーラーを `x` でクリックして、再生位置を `x ÷ 100` 秒に置く。
    fn put_playhead_at(&mut self, x: f32) {
        let pos = self.ruler_pos(x);
        self.click_at(pos);
        assert_near(
            self.app().playhead().0,
            f64::from(x) / 100.0,
            "置いた再生位置",
        );
    }

    fn playhead_sec(&self) -> f64 {
        self.app().playhead().0
    }
}

/// ドキュメントと履歴の状態 (版の同一性、履歴の件数、Undo・Redo の可否)。
fn document_state(fixture: &Fixture) -> (usize, bool, bool, *const vox_core::Document) {
    let session = fixture.session();
    (
        session.history_len(),
        session.can_undo(),
        session.can_redo(),
        Arc::as_ptr(session.document()),
    )
}

#[test]
fn m1_middle_click_seeks_on_ruler_lanes_and_empty_vocal_editor() {
    let mut fixture = Fixture::vocal_fixture("pz-m1");
    fixture.click_row(0);
    // 音符 A を選び、範囲選択を作る。 中クリックは、これらを変えない
    let note_a_center = at(&fixture, 150.0, 41.5);
    fixture.click_at(note_a_center);
    assert_eq!(
        fixture.selected_note_ids(),
        super::note_selection::ids(&[1])
    );
    let track = fixture.track_id(0);
    let state = document_state(&fixture);

    let places = [
        ("時間ルーラー", fixture.ruler_pos(500.0), 5.0),
        ("レーン", fixture.lanes_pos(300.0, 40.0), 3.0),
        ("レーンのない下の部分", fixture.lanes_pos(700.0, 200.0), 7.0),
        ("ボーカル編集の空いた場所", at(&fixture, 600.0, 100.0), 6.0),
    ];
    assert!(fixture.app().layout().over_note_area(places[3].1));
    for (name, pos, expected) in places {
        select_1_to_3(&mut fixture);
        // 3 px 動かして離す: 押した位置の時刻へ移り、範囲選択が消える
        fixture.middle_click_moving(pos, vec2(3.0, 0.0));
        assert_near(fixture.playhead_sec(), expected, name);
        assert_eq!(fixture.app().selection(), None, "{name}: 範囲選択が消える");
        assert_eq!(fixture.app().selected_track(), Some(track), "{name}");
        assert_eq!(
            fixture.selected_note_ids(),
            super::note_selection::ids(&[1]),
            "{name}: 音符の選択は変わらない"
        );
        assert_eq!(
            document_state(&fixture),
            state,
            "{name}: ドキュメントと履歴"
        );
    }

    // 4 px 動かして離す (水平・垂直・斜め): 何も起こらない
    let moves = [
        ("水平 4 px", vec2(4.0, 0.0)),
        ("垂直 4 px", vec2(0.0, 4.0)),
        ("斜め (3, 3) = 約 4.24 px", vec2(3.0, 3.0)),
    ];
    for (name, pos, _) in places {
        for (what, delta) in moves {
            fixture.put_playhead_at(900.0);
            select_1_to_3(&mut fixture);
            fixture.middle_click_moving(pos, delta);
            assert_near(fixture.playhead_sec(), 9.0, &format!("{name} {what}"));
            assert_eq!(
                fixture.app().selection(),
                Some((Seconds(1.0), Seconds(3.0))),
                "{name} {what}: 範囲選択は消えない"
            );
        }
    }
    assert_eq!(fixture.app().selected_track(), Some(track));
    assert_eq!(document_state(&fixture), state);

    // 動きが 4 px 未満の境目: (2.5, 2.5) は約 3.54 px でクリック
    fixture.middle_click_moving(fixture.ruler_pos(500.0), vec2(2.5, 2.5));
    assert_near(fixture.playhead_sec(), 5.0, "約 3.54 px");
}

#[test]
fn m1_middle_press_that_strays_four_px_or_more_is_not_a_click_even_if_it_returns() {
    let mut fixture = Fixture::vocal_fixture("pz-m1-stray");
    let pos = fixture.ruler_pos(500.0);
    // 押している間に 10 px 離れ、押した位置へ戻して離す: クリックでなく、再生位置は変わらない
    fixture.put_playhead_at(900.0);
    fixture.middle_press(pos);
    fixture.frame_with(vec![pointer_moved(pos + vec2(10.0, 0.0))]);
    fixture.middle_release(pos);
    fixture.harness.run_steps(3);
    assert_near(fixture.playhead_sec(), 9.0, "10 px 離れて戻した");

    // 境目: 3 px 離れて戻して離すと、クリックで押した位置の時刻へ移る
    fixture.middle_press(pos);
    fixture.frame_with(vec![pointer_moved(pos + vec2(3.0, 0.0))]);
    fixture.middle_release(pos);
    fixture.harness.run_steps(3);
    assert_near(fixture.playhead_sec(), 5.0, "3 px 離れて戻した");

    // 4 px 離れて戻して離すと、クリックでない
    fixture.put_playhead_at(900.0);
    fixture.middle_press(pos);
    fixture.frame_with(vec![pointer_moved(pos + vec2(4.0, 0.0))]);
    fixture.middle_release(pos);
    fixture.harness.run_steps(3);
    assert_near(fixture.playhead_sec(), 9.0, "4 px 離れて戻した");
}

#[test]
fn m1_middle_click_keeps_playing_from_the_new_position() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("pz-m1-play", &fake, None);
    fixture.load_numbered("カラオケ音源");
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    let pos = fixture.ruler_pos(50.0);
    fixture.middle_click(pos);
    // 中クリックした 0.5 秒 (フレーム 24000) から続ける
    assert_eq!(read_left(&fake, 256)[0], 0.3662261962890625);
    assert!(fixture.session().is_playing());
    assert_eq!(fixture.app().selection(), None);
}

#[test]
fn m2_middle_click_is_ignored_on_other_places() {
    let mut fixture = Fixture::vocal_fixture("pz-m2");
    fixture.put_playhead_at(500.0);
    let layout = fixture.app().layout();
    let ignored = [
        ("スクロールバー", fixture.scrollbar_pos(100.0)),
        (
            "拡大・縮小のボタン",
            must(layout.zoom_buttons, "zoom_buttons").center(),
        ),
        (
            "トラック一覧",
            must(layout.track_list, "track_list").center(),
        ),
        (
            "ボーカル編集の左の列",
            must(layout.vocal_editor_keys, "vocal_editor_keys").center(),
        ),
        (
            "声の大きさの欄",
            must(layout.loudness_graph, "loudness_graph").center(),
        ),
        (
            "声の大きさの左の列",
            must(layout.loudness_graph_keys, "loudness_graph_keys").center(),
        ),
        // 音符 A の本体 (x 100〜200・y 33.5〜49.5) の端の 1 px 内側
        ("音符の左端の内側", at(&fixture, 101.0, 41.5)),
        ("音符の右端の内側", at(&fixture, 199.0, 41.5)),
        ("音符の上端の内側", at(&fixture, 150.0, 34.5)),
        ("音符の下端の内側", at(&fixture, 150.0, 48.5)),
        ("音符の中心", at(&fixture, 150.0, 41.5)),
    ];
    for (name, pos) in ignored {
        fixture.middle_click(pos);
        assert_near(fixture.playhead_sec(), 5.0, name);
    }

    // パネルの境界の上: 右ペインの境界とトラック一覧の境界は、ルーラーの左右の端の線の上で重なる
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let ruler_y = must(fixture.app().layout().ruler, "ruler").center().y;
    let on_side_border = Pos2::new(timeline.right(), ruler_y);
    let on_list_border = Pos2::new(timeline.left(), ruler_y);
    let layout = fixture.app().layout();
    assert!(
        layout
            .side_pane_handle
            .is_some_and(|handle| handle.contains(on_side_border))
    );
    assert!(
        layout
            .resize_handle
            .is_some_and(|handle| handle.contains(on_list_border))
    );
    for (name, pos) in [
        ("右ペインの境界", on_side_border),
        ("トラック一覧の境界", on_list_border),
    ] {
        fixture.middle_click(pos);
        assert_near(fixture.playhead_sec(), 5.0, name);
    }

    // 音符の外側 1 px、境界の 1 px 内側では移る
    let moving = [
        ("音符の左端の外側", at(&fixture, 99.0, 41.5), 0.99),
        ("音符の右端の外側", at(&fixture, 201.0, 41.5), 2.01),
        ("音符の上端の外側", at(&fixture, 150.0, 32.5), 1.5),
        ("音符の下端の外側", at(&fixture, 150.0, 50.5), 1.5),
        (
            "右ペインの境界の 1 px 内側",
            Pos2::new(timeline.right() - 1.0, ruler_y),
            9.99,
        ),
        (
            "トラック一覧の境界の 1 px 内側",
            Pos2::new(timeline.left() + 1.0, ruler_y),
            0.01,
        ),
    ];
    for (name, pos, expected) in moving {
        fixture.put_playhead_at(500.0);
        fixture.middle_click(pos);
        assert_near(fixture.playhead_sec(), expected, name);
    }
}

#[test]
fn m2_middle_click_is_ignored_over_a_floating_window() {
    let mut fixture = Fixture::vocal_fixture("pz-m2-window");
    fixture.put_playhead_at(500.0);
    let center = fixture.open_cache_window_center();
    // ウィンドウの下には、中クリックが効く場所 (レーンか音符の領域) がある
    let rects =
        crate::timeline::TimelineRects::new(must(fixture.app().layout().timeline, "timeline"));
    assert!(
        rects.region_at(center).is_some() || fixture.app().layout().over_note_area(center),
        "ウィンドウの中心 {center:?} は、効く場所の上にある"
    );
    fixture.middle_click(center);
    assert_near(fixture.playhead_sec(), 5.0, "浮いたウィンドウの上");
}

#[test]
fn m2_middle_click_is_ignored_while_the_left_button_is_held_or_was_used() {
    let mut fixture = Fixture::vocal_fixture("pz-m2-left");
    fixture.put_playhead_at(500.0);
    let status = must(fixture.app().layout().status, "status").center();
    let lanes = fixture.lanes_pos(300.0, 40.0);

    // 左ボタンを押している間の中クリック
    fixture.frame_with(vec![pointer_moved(status), primary_button(status, true)]);
    fixture.middle_click(lanes);
    fixture.frame_with(vec![primary_button(status, false)]);
    fixture.harness.run_steps(3);
    assert_near(fixture.playhead_sec(), 5.0, "左ボタンを押している間");

    // 左ボタンを離した後は効く (押した記憶が残らない)
    fixture.middle_click(lanes);
    assert_near(fixture.playhead_sec(), 3.0, "左ボタンを離した後");

    // 中を押した後に左を押して離し、そのあと中を離す: 中クリックとして扱わない
    fixture.put_playhead_at(500.0);
    fixture.middle_press(lanes);
    fixture.frame_with(vec![pointer_moved(status), primary_button(status, true)]);
    fixture.frame_with(vec![primary_button(status, false)]);
    fixture.middle_release(lanes);
    fixture.harness.run_steps(3);
    assert_near(
        fixture.playhead_sec(),
        5.0,
        "中を押した後に左の操作が挟まった",
    );

    // ウィンドウがフォーカスを失うと、中ボタンの押下を忘れる
    fixture.middle_press(lanes);
    fixture.frame_with(vec![Event::WindowFocused(false)]);
    fixture.middle_release(lanes);
    fixture.harness.run_steps(3);
    assert_near(
        fixture.playhead_sec(),
        5.0,
        "フォーカスを失った後の中ボタンの離し",
    );
}

#[test]
fn m2_press_and_release_in_different_places_use_the_press_position() {
    let mut fixture = Fixture::vocal_fixture("pz-m2-split");
    fixture.put_playhead_at(500.0);
    // ルーラーの左端の 1 px 内側で押し、3 px 左 (トラック一覧の上) で離す: 押した位置の時刻へ移る
    let press = fixture.ruler_pos(1.0);
    fixture.middle_click_moving(press, vec2(-3.0, 0.0));
    assert_near(fixture.playhead_sec(), 0.01, "押した位置の時刻");
    // トラック一覧の上で押して、ルーラーの上で離す: 押した位置が効かない場所なので何も起こらない
    fixture.put_playhead_at(500.0);
    let list = must(fixture.app().layout().track_list, "track_list");
    let press = Pos2::new(list.right() - 20.0, fixture.ruler_pos(0.0).y);
    fixture.middle_click_moving(press, vec2(3.0, 0.0));
    assert_near(fixture.playhead_sec(), 5.0, "効かない場所で押した");
}

#[test]
fn m3_left_click_and_drag_are_unchanged() {
    let mut fixture = Fixture::vocal_fixture("pz-m3");
    let history = fixture.history();

    // 時間ルーラーのクリック: 再生位置が移り、範囲選択が消える
    select_1_to_3(&mut fixture);
    let pos = fixture.ruler_pos(500.0);
    fixture.click_at(pos);
    assert_near(fixture.playhead_sec(), 5.0, "ルーラーのクリック");
    assert_eq!(fixture.app().selection(), None);
    assert_eq!(fixture.app().selected_track(), None);

    // 時間ルーラーのドラッグ: 範囲選択ができ、再生位置は変わらない
    select_1_to_3(&mut fixture);
    assert_near(fixture.playhead_sec(), 5.0, "ルーラーのドラッグ");

    // ボーカル編集の空いた場所の左クリック: 音符の選択が解除される。 トラックの選択は変わらない
    let note_a_center = at(&fixture, 150.0, 41.5);
    fixture.click_at(note_a_center);
    assert_eq!(
        fixture.selected_note_ids(),
        super::note_selection::ids(&[1])
    );
    assert_eq!(fixture.app().selected_track(), None);
    let empty = at(&fixture, 600.0, 100.0);
    fixture.click_at(empty);
    assert_eq!(fixture.selected_note_ids(), super::note_selection::ids(&[]));
    assert_eq!(fixture.app().selected_track(), None);
    assert_eq!(fixture.history(), history);

    // レーンのドラッグ: 開始位置補正が変わる (200 px = 2 秒 = 96000 サンプル)。 トラックは選ばない
    let (from, to) = (
        fixture.lanes_pos(100.0, 40.0),
        fixture.lanes_pos(300.0, 40.0),
    );
    fixture.drag(from, to);
    assert_eq!(fixture.track_at(0).offset.0, 96000);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.app().selected_track(), None);
    assert_near(
        fixture.playhead_sec(),
        5.0,
        "レーンのドラッグは再生位置を変えない",
    );
}

/// 20 秒のトラック `a` と `b` を読み込み、右ペインを「詳細」にして、表示幅 1000 px にそろえる。
fn two_track_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.show_detail();
    for name in ["a.wav", "b.wav"] {
        let path = fixture.tmp.write(name, &silent_wav(20, &[]));
        fixture.load(&path);
    }
    fixture.calibrate_default(Some(1000.0));
    assert_eq!(fixture.track_count(), 2);
    fixture
}

#[test]
fn s1_left_click_on_a_lane_selects_the_track() {
    let mut fixture = two_track_scene("pz-s1");
    let (first, second) = (fixture.track_id(0), fixture.track_id(1));
    assert_eq!(fixture.app().selected_track(), None);

    // 2 本目のレーン (上端から 80〜160 px) をクリック: 2 本目が選ばれ、再生位置も押した位置へ移る
    let pos = fixture.lane_pos(300.0, 1);
    fixture.click_at(pos);
    assert_eq!(fixture.app().selected_track(), Some(second));
    assert!(fixture.app().track_row_highlighted(second));
    assert!(!fixture.app().track_row_highlighted(first));
    assert_eq!(fixture.field_value("名前"), "b");
    assert_eq!(
        vocal_editor_target(fixture.app().selected_track(), fixture.session().document()),
        Some(second)
    );
    assert_near(fixture.playhead_sec(), 3.0, "再生位置");

    // 1 本目のレーンをクリック: 1 本目が選ばれる
    let pos = fixture.lane_pos(600.0, 0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().selected_track(), Some(first));
    assert!(fixture.app().track_row_highlighted(first));
    assert!(!fixture.app().track_row_highlighted(second));
    assert_eq!(fixture.field_value("名前"), "a");
    assert_near(fixture.playhead_sec(), 6.0, "再生位置");

    // 修飾キーは見ない (Shift を押したままでも選ぶ)
    fixture.click_row(0);
    let pos = fixture.lane_pos(200.0, 1);
    fixture.press_with(pos, SHIFT);
    fixture.release_with(pos, SHIFT);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.app().selected_track(), Some(second));
}

#[test]
fn s1_a_hidden_tracks_lane_also_selects_the_track() {
    let mut fixture = two_track_scene("pz-s1-hidden");
    let second = fixture.track_id(1);
    fixture.session_mut().apply(Command::SetVisible {
        track: second,
        visible: false,
    });
    fixture.harness.run();
    assert!(!fixture.track_at(1).visible);
    let pos = fixture.lane_pos(200.0, 1);
    fixture.click_at(pos);
    assert_eq!(fixture.app().selected_track(), Some(second));
    assert_near(fixture.playhead_sec(), 2.0, "再生位置");
}

#[test]
fn s1_the_last_lanes_bottom_edge_selects_inside_and_not_outside() {
    let mut fixture = two_track_scene("pz-s1-edge");
    let (first, second) = (fixture.track_id(0), fixture.track_id(1));
    // 最後のレーン (2 本目) は上端から 80〜160 px。 159 px は内側
    fixture.click_row(0);
    let pos = fixture.lanes_pos(400.0, 159.0);
    fixture.click_at(pos);
    assert_eq!(fixture.app().selected_track(), Some(second), "159 px");

    // 160 px と 161 px はレーンのない部分: 選ばない。 再生位置は移る
    for (dy, x) in [(160.0, 500.0), (161.0, 600.0)] {
        fixture.click_row(0);
        let pos = fixture.lanes_pos(x, dy);
        fixture.click_at(pos);
        assert_eq!(fixture.app().selected_track(), Some(first), "{dy} px");
        assert_near(fixture.playhead_sec(), f64::from(x) / 100.0, "再生位置");
    }
}

#[test]
fn s1_a_pending_input_is_committed_to_the_track_that_was_selected() {
    let mut fixture = two_track_scene("pz-s1-pending");
    fixture.click_row(0);
    let history = fixture.history();
    fixture.replace_text("名前", "bc");
    let pos = fixture.lane_pos(300.0, 1);
    fixture.click_at(pos);
    assert_eq!(fixture.track_at(0).name, "bc");
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.track_at(1).name, "b");
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    assert_eq!(fixture.field_value("名前"), "b");
}

#[test]
fn s1_a_lane_click_refits_the_vocal_editor_like_a_row_click() {
    // 2 本目だけが高い音 (7200 セント) の音符を持つ。 まだ音符に合わせていない間の切り替えなので、縦の表示位置がその音域へ合う
    fn scene(label: &str) -> Fixture {
        let mut fixture = two_track_scene(label);
        let high = super::vocal_editor::note(1, 48000, 48000, 7200.0, 0.5);
        fixture.install_analysis_on(1, vec![high], None);
        fixture
    }
    let mut by_row = scene("pz-s1-refit-row");
    let before = by_row.app().vocal_editor().axis;
    by_row.click_row(1);
    let after_row = by_row.app().vocal_editor().axis;
    assert_ne!(after_row, before, "行のクリックで縦の表示位置が変わる");

    let mut by_lane = scene("pz-s1-refit-lane");
    let pos = by_lane.lane_pos(300.0, 1);
    by_lane.click_at(pos);
    assert_eq!(by_lane.app().vocal_editor().axis, after_row);
}

#[test]
fn s1_a_track_removed_between_press_and_release_is_not_selected() {
    let mut fixture = two_track_scene("pz-s1-undo");
    let first = fixture.track_id(0);
    fixture.click_row(0);
    // 2 本目のレーンを押し、離す前に Undo で 2 本目 (最後に読み込んだトラック) を消す
    let pos = fixture.lane_pos(300.0, 1);
    fixture.press_with(pos, NONE);
    fixture.ctrl_z();
    assert_eq!(fixture.track_count(), 1);
    fixture.release_with(pos, NONE);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.app().selected_track(), Some(first));
    assert_eq!(fixture.track_count(), 1);
}

#[test]
fn s2_lane_drag_empty_area_and_ruler_clicks_keep_the_selection() {
    let mut fixture = two_track_scene("pz-s2");
    let (first, second) = (fixture.track_id(0), fixture.track_id(1));
    fixture.click_row(0);

    // 水平に 4 px 動かすドラッグ: 選択は変わらず、開始位置補正が変わる (4 px = 0.04 秒 = 320 サンプル。 8000 Hz)
    let from = fixture.lane_pos(300.0, 1);
    let to = Pos2::new(from.x + 4.0, from.y);
    fixture.drag(from, to);
    assert_eq!(fixture.app().selected_track(), Some(first));
    assert_eq!(fixture.track_at(1).offset.0, 320);

    // 3 px 動かして離す: クリックなので、2 本目を選ぶ。 開始位置補正は変わらない
    fixture.click_row(0);
    let to = Pos2::new(from.x + 3.0, from.y);
    fixture.drag(from, to);
    assert_eq!(fixture.app().selected_track(), Some(second));
    assert_eq!(fixture.track_at(1).offset.0, 320);

    // レーンのない下の部分のクリックと、時間ルーラーのクリック: 選択は変わらない
    fixture.click_row(0);
    let below = fixture.lanes_pos(500.0, 200.0);
    fixture.click_at(below);
    assert_eq!(fixture.app().selected_track(), Some(first));
    assert_near(fixture.playhead_sec(), 5.0, "下の部分のクリック");
    let ruler = fixture.ruler_pos(800.0);
    fixture.click_at(ruler);
    assert_eq!(fixture.app().selected_track(), Some(first));
    assert_near(fixture.playhead_sec(), 8.0, "ルーラーのクリック");
}
